-- Kith schema v1 (draft, pre-release: edited in place until the first tagged release; after that
-- migrations are append-only). SQLite, WAL mode, foreign keys ON. Timestamps are unix millis.
--
-- Tenancy: workspaces -> users -> profiles (docs/data-model.md).
--  * Every domain row carries workspace_id; user-owned rows also carry user_id (and profile_id where
--    relevant), and *composite foreign keys* make a cross-tenant / cross-user row impossible at the
--    database level, not just in the repository layer (a session of user A can never point at a
--    profile of user B).
--  * Soft deletes for users (disabled_at) and profiles (archived_at): audit rows must stay meaningful.
--  * Audit streams (tool_calls, audit_log, usage_records) intentionally have NO foreign keys and are
--    protected by triggers, so they outlive the rows they describe and cannot be rewritten.

CREATE TABLE workspaces (
  id            TEXT PRIMARY KEY,
  kind          TEXT NOT NULL CHECK (kind IN ('personal','household','team')),
  name          TEXT NOT NULL,
  settings_json TEXT NOT NULL DEFAULT '{}',   -- WorkspaceSettings (admin-only; includes default_locale)
  created_at    INTEGER NOT NULL
);

CREATE TABLE users (
  id            TEXT PRIMARY KEY,
  workspace_id  TEXT NOT NULL REFERENCES workspaces(id) ON DELETE CASCADE,
  display_name  TEXT NOT NULL,
  role          TEXT NOT NULL CHECK (role IN ('admin','member')),
  locale        TEXT CHECK (locale IN ('en','zh-CN')),   -- preference; NULL = workspace default (see kith_protocol::locale)
  disabled_at   INTEGER,
  created_at    INTEGER NOT NULL,
  UNIQUE (workspace_id, id)                    -- parent key for composite FKs below
);
CREATE INDEX users_ws ON users(workspace_id);

-- A workspace always keeps at least one active admin.
CREATE TRIGGER users_keep_one_admin_update BEFORE UPDATE OF role, disabled_at ON users
WHEN OLD.role = 'admin' AND OLD.disabled_at IS NULL AND (NEW.role <> 'admin' OR NEW.disabled_at IS NOT NULL)
 AND (SELECT count(*) FROM users WHERE workspace_id = OLD.workspace_id AND role = 'admin' AND disabled_at IS NULL AND id <> OLD.id) = 0
BEGIN SELECT RAISE(ABORT, 'workspace must keep at least one active admin'); END;

CREATE TRIGGER users_keep_one_admin_delete BEFORE DELETE ON users
WHEN OLD.role = 'admin' AND OLD.disabled_at IS NULL
 AND (SELECT count(*) FROM workspaces WHERE id = OLD.workspace_id) > 0
 AND (SELECT count(*) FROM users WHERE workspace_id = OLD.workspace_id AND role = 'admin' AND disabled_at IS NULL AND id <> OLD.id) = 0
BEGIN SELECT RAISE(ABORT, 'workspace must keep at least one active admin'); END;

-- Personal workspaces have exactly one user, and that user must be an admin. Enforced here so a
-- raw SQL insert cannot add a second person or a member role. Kind may only move personal →
-- household (no downgrade, no skip to team).
CREATE TRIGGER users_personal_no_second BEFORE INSERT ON users
WHEN (SELECT kind FROM workspaces WHERE id = NEW.workspace_id) = 'personal'
 AND (SELECT count(*) FROM users WHERE workspace_id = NEW.workspace_id) > 0
BEGIN SELECT RAISE(ABORT, 'a personal workspace has exactly one user'); END;

CREATE TRIGGER users_personal_admin_only_insert BEFORE INSERT ON users
WHEN (SELECT kind FROM workspaces WHERE id = NEW.workspace_id) = 'personal'
 AND NEW.role <> 'admin'
BEGIN SELECT RAISE(ABORT, 'a personal workspace user must be an admin'); END;

CREATE TRIGGER users_personal_admin_only_update BEFORE UPDATE OF role ON users
WHEN (SELECT kind FROM workspaces WHERE id = NEW.workspace_id) = 'personal'
 AND NEW.role <> 'admin'
BEGIN SELECT RAISE(ABORT, 'a personal workspace user must be an admin'); END;

CREATE TRIGGER workspaces_kind_upgrade_only BEFORE UPDATE OF kind ON workspaces
WHEN NOT (OLD.kind = NEW.kind OR (OLD.kind = 'personal' AND NEW.kind = 'household'))
BEGIN SELECT RAISE(ABORT, 'workspace kind can only be upgraded from personal to household'); END;

-- Profiles belong to exactly one user. Config is TOML text (the same format as the on-disk mirror
-- data/users/<user>/profiles/<profile>/config.toml); see docs/data-model.md §4 for the source-of-truth rule.
CREATE TABLE profiles (
  id             TEXT PRIMARY KEY,
  workspace_id   TEXT NOT NULL,
  user_id        TEXT NOT NULL,
  name           TEXT NOT NULL,
  template_id    TEXT,                          -- informational; templates are copied, never linked
  locked         INTEGER NOT NULL DEFAULT 0 CHECK (locked IN (0,1)),   -- admin-only flag: owner cannot edit
  config_toml    TEXT NOT NULL,                 -- ProfileConfig
  config_version INTEGER NOT NULL DEFAULT 1,    -- bumped on every config change (optimistic concurrency)
  archived_at    INTEGER,
  created_at     INTEGER NOT NULL,
  updated_at     INTEGER NOT NULL,
  FOREIGN KEY (workspace_id, user_id) REFERENCES users(workspace_id, id) ON DELETE CASCADE,
  UNIQUE (workspace_id, user_id, id),           -- parent key for composite FKs below
  UNIQUE (user_id, name)
);

-- Authentication material. `kind`: password | api_token | device | passkey (later).
CREATE TABLE credentials (
  id            TEXT PRIMARY KEY,
  user_id       TEXT NOT NULL REFERENCES users(id) ON DELETE CASCADE,
  kind          TEXT NOT NULL,
  secret_hash   TEXT NOT NULL,                -- argon2id for passwords, sha256 for tokens
  label         TEXT,
  last_used_at  INTEGER,
  expires_at    INTEGER,
  revoked_at    INTEGER,
  created_at    INTEGER NOT NULL
);

CREATE TABLE sessions (
  id                 TEXT PRIMARY KEY,
  workspace_id       TEXT NOT NULL REFERENCES workspaces(id) ON DELETE CASCADE,
  user_id            TEXT NOT NULL,
  profile_id         TEXT NOT NULL,
  parent_session_id  TEXT REFERENCES sessions(id),   -- subagent child sessions (same owner; checked in the repo layer)
  subagent           TEXT,
  title              TEXT,
  cwd                TEXT,
  model              TEXT,
  permission_mode    TEXT NOT NULL DEFAULT 'manual',
  leaf_entry_id      TEXT,                           -- active branch tip (Pi-style tree)
  last_event_seq     INTEGER NOT NULL DEFAULT 0,     -- highest durable SSE event seq allocated for this session
  status             TEXT NOT NULL DEFAULT 'idle' CHECK (status IN ('idle','running','waiting_permission','interrupted','error')),
  created_at         INTEGER NOT NULL,
  updated_at         INTEGER NOT NULL,
  -- the profile must belong to this user in this workspace
  FOREIGN KEY (workspace_id, user_id, profile_id) REFERENCES profiles(workspace_id, user_id, id)
);
CREATE INDEX sessions_owner ON sessions(workspace_id, user_id, updated_at DESC);

-- Append-only conversation tree. Branching = new row with an older parent_id; compaction = a row of
-- kind 'compaction' (older rows stay for audit/undo, they just stop being sent to the model).
-- Session text stays in SQLite; data/users/<user>/profiles/<profile>/sessions/<session>/ only holds
-- spill-over blobs (large tool output, attachments) referenced from entry payloads.
CREATE TABLE entries (
  id          TEXT PRIMARY KEY,
  session_id  TEXT NOT NULL REFERENCES sessions(id) ON DELETE CASCADE,
  parent_id   TEXT REFERENCES entries(id),
  seq         INTEGER NOT NULL,                      -- per-session gapless state sequence (separate from SSE event seq)
  kind        TEXT NOT NULL CHECK (kind IN ('message','compaction','mode_change','model_change','note')),
  payload     TEXT NOT NULL,                         -- JSON (kith-protocol types)
  created_at  INTEGER NOT NULL,
  UNIQUE (session_id, seq)
);
CREATE INDEX entries_parent ON entries(parent_id);

-- Durable session event log for SSE `Last-Event-ID` replay (L5). Ephemeral events (`ItemDelta`)
-- consume a per-session event `seq` in live broadcasts without being inserted here.
CREATE TABLE session_events (
  session_id  TEXT NOT NULL REFERENCES sessions(id) ON DELETE CASCADE,
  seq         INTEGER NOT NULL,
  ts          INTEGER NOT NULL,
  payload     TEXT NOT NULL,                         -- JSON (kith_protocol::event::AgentEvent)
  PRIMARY KEY (session_id, seq)
);

-- Persistent per-session steer & follow-up queues (L4): survives kithd restarts.
CREATE TABLE session_queue (
  id          INTEGER PRIMARY KEY AUTOINCREMENT,
  session_id  TEXT NOT NULL REFERENCES sessions(id) ON DELETE CASCADE,
  kind        TEXT NOT NULL CHECK (kind IN ('steer','follow_up')),
  text        TEXT NOT NULL,
  created_at  INTEGER NOT NULL
);
CREATE INDEX session_queue_lookup ON session_queue(session_id, kind, id);

-- Permission rules, layered. owner_id = workspace_id | user_id | profile_id | session_id by scope
-- (polymorphic, so no FK; the repo layer validates ownership). Workspace-scope rows: admin-only writes.
-- Profile config.toml deliberately holds only the baseline *mode*, never rules, so rules have a single home.
CREATE TABLE permission_rules (
  id            TEXT PRIMARY KEY,
  workspace_id  TEXT NOT NULL REFERENCES workspaces(id) ON DELETE CASCADE,
  scope         TEXT NOT NULL CHECK (scope IN ('workspace','user','profile','session')),
  owner_id      TEXT NOT NULL,
  effect        TEXT NOT NULL CHECK (effect IN ('allow','ask','deny')),
  action        TEXT NOT NULL,                       -- glob, e.g. fs.write
  resource      TEXT NOT NULL,                       -- glob, e.g. /home/me/proj/**
  position      INTEGER NOT NULL DEFAULT 0,          -- order within a layer; later wins
  origin        TEXT NOT NULL DEFAULT 'user' CHECK (origin IN ('user','admin','template','isolation')),
  created_by    TEXT REFERENCES users(id),
  created_at    INTEGER NOT NULL
);
CREATE INDEX rules_owner ON permission_rules(workspace_id, scope, owner_id);

-- ---------------------------------------------------------------------------------------------
-- Audit stream 1: one row per tool call (who / which profile / what / outcome). Inserted with
-- status 'started' BEFORE the tool runs, completed exactly once afterwards. Never deleted.
-- ---------------------------------------------------------------------------------------------
CREATE TABLE tool_calls (
  seq            INTEGER PRIMARY KEY AUTOINCREMENT,
  id             TEXT NOT NULL UNIQUE,
  workspace_id   TEXT NOT NULL,
  user_id        TEXT NOT NULL,
  profile_id     TEXT NOT NULL,
  session_id     TEXT NOT NULL,
  subagent       TEXT,
  tool_call_id   TEXT NOT NULL,                      -- model-issued id
  tool           TEXT NOT NULL,
  action         TEXT NOT NULL,
  resource       TEXT NOT NULL,
  risk           TEXT NOT NULL CHECK (risk IN ('read_only','local_write','exec','critical')),
  summary        TEXT NOT NULL,
  decision       TEXT NOT NULL CHECK (decision IN ('allow','deny')),
  decided_by     TEXT NOT NULL CHECK (decided_by IN ('rule','mode','classifier','human')),
  started_at     INTEGER NOT NULL,
  status         TEXT NOT NULL DEFAULT 'started' CHECK (status IN ('started','ok','error','denied','interrupted','abandoned')),
  finished_at    INTEGER,
  output_summary TEXT
);
CREATE INDEX tool_calls_user ON tool_calls(workspace_id, user_id, seq DESC);
CREATE INDEX tool_calls_session ON tool_calls(session_id, seq);

CREATE TRIGGER tool_calls_no_delete BEFORE DELETE ON tool_calls
BEGIN SELECT RAISE(ABORT, 'tool_calls is append-only'); END;

CREATE TRIGGER tool_calls_complete_once BEFORE UPDATE ON tool_calls
WHEN OLD.status <> 'started'
  OR NEW.seq <> OLD.seq OR NEW.id <> OLD.id OR NEW.workspace_id <> OLD.workspace_id OR NEW.user_id <> OLD.user_id
  OR NEW.profile_id <> OLD.profile_id OR NEW.session_id <> OLD.session_id OR NEW.tool_call_id <> OLD.tool_call_id
  OR NEW.tool <> OLD.tool OR NEW.action <> OLD.action OR NEW.resource <> OLD.resource OR NEW.risk <> OLD.risk
  OR NEW.summary <> OLD.summary OR NEW.decision <> OLD.decision OR NEW.decided_by <> OLD.decided_by
  OR NEW.started_at <> OLD.started_at OR IFNULL(NEW.subagent,'') <> IFNULL(OLD.subagent,'')
BEGIN SELECT RAISE(ABORT, 'tool_calls: finished rows are immutable and identity columns cannot change'); END;

-- Audit stream 2: administrative / security events (see kith_protocol::audit::events).
CREATE TABLE audit_log (
  seq              INTEGER PRIMARY KEY AUTOINCREMENT,
  workspace_id     TEXT NOT NULL,
  actor_user_id    TEXT,                             -- NULL = system
  actor_profile_id TEXT,
  event            TEXT NOT NULL,                    -- e.g. 'user.create', 'scheduled_task.update'
  target_type      TEXT,
  target_id        TEXT,
  detail_json      TEXT NOT NULL DEFAULT '{}',
  created_at       INTEGER NOT NULL
);
CREATE INDEX audit_ws_time ON audit_log(workspace_id, seq DESC);
CREATE TRIGGER audit_log_no_update BEFORE UPDATE ON audit_log BEGIN SELECT RAISE(ABORT, 'audit_log is append-only'); END;
CREATE TRIGGER audit_log_no_delete BEFORE DELETE ON audit_log BEGIN SELECT RAISE(ABORT, 'audit_log is append-only'); END;

-- Per-person usage (statistics only; billing is out of scope). One row per model response.
CREATE TABLE usage_records (
  seq              INTEGER PRIMARY KEY AUTOINCREMENT,
  workspace_id     TEXT NOT NULL,
  user_id          TEXT NOT NULL,
  profile_id       TEXT NOT NULL,
  session_id       TEXT NOT NULL,
  model            TEXT NOT NULL,                    -- provider/model
  input_tokens     INTEGER NOT NULL,                 -- includes cache_read_tokens
  output_tokens    INTEGER NOT NULL,                 -- includes reasoning_tokens
  cache_read_tokens INTEGER NOT NULL DEFAULT 0,
  reasoning_tokens INTEGER NOT NULL DEFAULT 0,
  created_at       INTEGER NOT NULL
);
CREATE INDEX usage_user_time ON usage_records(workspace_id, user_id, created_at);
CREATE TRIGGER usage_no_update BEFORE UPDATE ON usage_records BEGIN SELECT RAISE(ABORT, 'usage_records is append-only'); END;

-- ---------------------------------------------------------------------------------------------
-- Three-layer memory (used by the memory plugin; the table lives in the core DB for transactions).
--  workspace: shared by all users; written explicitly, CONFIRMED by a user, source always recorded.
--  user:      private to one user, shared by that user's profiles.
--  profile:   private to one profile.
-- Files under data/**/memory/ are only attachments / human-readable exports, never the source of truth.
-- ---------------------------------------------------------------------------------------------
CREATE TABLE memories (
  id                  TEXT PRIMARY KEY,
  workspace_id        TEXT NOT NULL REFERENCES workspaces(id) ON DELETE CASCADE,
  scope               TEXT NOT NULL CHECK (scope IN ('workspace','user','profile')),
  user_id             TEXT,                          -- NULL for workspace scope
  profile_id          TEXT,                          -- NOT NULL only for profile scope
  content             TEXT NOT NULL,
  tags                TEXT NOT NULL DEFAULT '[]',
  source              TEXT NOT NULL DEFAULT 'agent' CHECK (source IN ('user','agent','import')),
  status              TEXT NOT NULL DEFAULT 'pending_review' CHECK (status IN ('active','pending_review','archived')),
  -- provenance: who/where it came from (always recorded)
  created_by_user_id    TEXT NOT NULL,
  created_by_profile_id TEXT NOT NULL,
  source_session_id   TEXT,
  source_entry_id     TEXT,
  source_note         TEXT,
  -- confirmation: required before a workspace memory can be active
  confirmed_by_user_id TEXT,
  confirmed_at         INTEGER,
  created_at          INTEGER NOT NULL,
  updated_at          INTEGER NOT NULL,
  CHECK ((scope = 'workspace' AND user_id IS NULL AND profile_id IS NULL)
      OR (scope = 'user'      AND user_id IS NOT NULL AND profile_id IS NULL)
      OR (scope = 'profile'   AND user_id IS NOT NULL AND profile_id IS NOT NULL)),
  -- nobody writes into another user's private memory
  CHECK (scope = 'workspace' OR created_by_user_id = user_id),
  -- shared memory only becomes active through an explicit user confirmation
  CHECK (scope <> 'workspace' OR status <> 'active' OR (confirmed_by_user_id IS NOT NULL AND confirmed_at IS NOT NULL)),
  FOREIGN KEY (workspace_id, user_id) REFERENCES users(workspace_id, id) ON DELETE CASCADE,
  FOREIGN KEY (workspace_id, user_id, profile_id) REFERENCES profiles(workspace_id, user_id, id) ON DELETE CASCADE,
  FOREIGN KEY (workspace_id, created_by_user_id) REFERENCES users(workspace_id, id),
  FOREIGN KEY (workspace_id, confirmed_by_user_id) REFERENCES users(workspace_id, id)
);
CREATE INDEX memories_lookup ON memories(workspace_id, scope, user_id, profile_id, status);

-- On-demand retrieval (memory is searched per query, never dumped into the prompt). Trigram
-- tokenizer so Chinese text works without a segmenter; queries shorter than 3 characters match nothing.
CREATE VIRTUAL TABLE memories_fts USING fts5(content, tags, content='memories', content_rowid='rowid', tokenize='trigram');
CREATE TRIGGER memories_fts_ai AFTER INSERT ON memories BEGIN
  INSERT INTO memories_fts(rowid, content, tags) VALUES (new.rowid, new.content, new.tags);
END;
CREATE TRIGGER memories_fts_ad AFTER DELETE ON memories BEGIN
  INSERT INTO memories_fts(memories_fts, rowid, content, tags) VALUES ('delete', old.rowid, old.content, old.tags);
END;
CREATE TRIGGER memories_fts_au AFTER UPDATE OF content, tags ON memories BEGIN
  INSERT INTO memories_fts(memories_fts, rowid, content, tags) VALUES ('delete', old.rowid, old.content, old.tags);
  INSERT INTO memories_fts(rowid, content, tags) VALUES (new.rowid, new.content, new.tags);
END;

-- Scheduled tasks: core table (not plugin_kv) because ownership, admin-only edits and isolation must
-- be enforced by the schema. A task belongs to ONE profile and runs as that user/profile.
CREATE TABLE scheduled_tasks (
  id              TEXT PRIMARY KEY,
  workspace_id    TEXT NOT NULL,
  user_id         TEXT NOT NULL,
  profile_id      TEXT NOT NULL,
  name            TEXT NOT NULL,
  prompt          TEXT NOT NULL,
  schedule_json   TEXT NOT NULL,                     -- kith_protocol::schedule::Schedule
  enabled         INTEGER NOT NULL DEFAULT 1 CHECK (enabled IN (0,1)),
  permission_mode TEXT NOT NULL DEFAULT 'dont_ask',  -- headless: cannot ask a human
  updated_by      TEXT NOT NULL,                     -- admin user id
  next_run_at     INTEGER,
  last_run_at     INTEGER,
  created_at      INTEGER NOT NULL,
  updated_at      INTEGER NOT NULL,
  FOREIGN KEY (workspace_id, user_id, profile_id) REFERENCES profiles(workspace_id, user_id, id) ON DELETE CASCADE,
  FOREIGN KEY (workspace_id, updated_by) REFERENCES users(workspace_id, id)
);
CREATE INDEX scheduled_due ON scheduled_tasks(enabled, next_run_at);

-- Installed plugins and where they are enabled (workspace default, optionally narrowed per user/profile).
CREATE TABLE plugins (
  id               TEXT NOT NULL,
  workspace_id     TEXT NOT NULL REFERENCES workspaces(id) ON DELETE CASCADE,
  version          TEXT NOT NULL,
  manifest_json    TEXT NOT NULL,
  granted_caps     TEXT NOT NULL DEFAULT '[]',       -- JSON array of Capability granted by an admin
  installed_at     INTEGER NOT NULL,
  PRIMARY KEY (workspace_id, id)
);

-- Admin-controlled availability only: 'workspace' = plugin usable in this workspace, 'user' = admin
-- narrows it for one user. Per-profile on/off lives in the profile's config.toml (allow-list), so there
-- is one place per decision. Effective = workspace AND NOT user-disabled AND profile-enabled.
CREATE TABLE plugin_enablement (
  workspace_id  TEXT NOT NULL,
  plugin_id     TEXT NOT NULL,
  scope         TEXT NOT NULL CHECK (scope IN ('workspace','user')),
  owner_id      TEXT NOT NULL,
  enabled       INTEGER NOT NULL DEFAULT 1,
  config_json   TEXT NOT NULL DEFAULT '{}',
  PRIMARY KEY (workspace_id, plugin_id, scope, owner_id),
  FOREIGN KEY (workspace_id, plugin_id) REFERENCES plugins(workspace_id, id) ON DELETE CASCADE
);

CREATE TABLE plugin_kv (
  workspace_id  TEXT NOT NULL,
  plugin_id     TEXT NOT NULL,
  key           TEXT NOT NULL,
  value         BLOB NOT NULL,
  PRIMARY KEY (workspace_id, plugin_id, key)
);

CREATE TABLE schema_migrations (version TEXT PRIMARY KEY, applied_at INTEGER NOT NULL);
