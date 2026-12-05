-- Hestor schema v1 (draft). SQLite, WAL mode, foreign keys ON. Timestamps are unix millis.
-- Tenancy: workspaces -> users -> profiles. Every domain row carries workspace_id so isolation is a
-- single predicate (`workspace_id = :ws`) enforced in the store layer.

CREATE TABLE workspaces (
  id            TEXT PRIMARY KEY,
  kind          TEXT NOT NULL CHECK (kind IN ('household','team')),
  name          TEXT NOT NULL,
  settings_json TEXT NOT NULL DEFAULT '{}',
  created_at    INTEGER NOT NULL
);

CREATE TABLE users (
  id            TEXT PRIMARY KEY,
  workspace_id  TEXT NOT NULL REFERENCES workspaces(id) ON DELETE CASCADE,
  display_name  TEXT NOT NULL,
  role          TEXT NOT NULL CHECK (role IN ('owner','admin','member','restricted')),
  disabled_at   INTEGER,
  created_at    INTEGER NOT NULL
);
CREATE INDEX users_ws ON users(workspace_id);

CREATE TABLE profiles (
  id            TEXT PRIMARY KEY,
  workspace_id  TEXT NOT NULL REFERENCES workspaces(id) ON DELETE CASCADE,
  user_id       TEXT NOT NULL REFERENCES users(id) ON DELETE CASCADE,
  name          TEXT NOT NULL,
  default_model TEXT,
  system_prompt TEXT,
  settings_json TEXT NOT NULL DEFAULT '{}',   -- enabled plugins, default permission mode, ...
  created_at    INTEGER NOT NULL,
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
  user_id            TEXT NOT NULL REFERENCES users(id),
  profile_id         TEXT NOT NULL REFERENCES profiles(id),
  parent_session_id  TEXT REFERENCES sessions(id),   -- subagent child sessions
  subagent           TEXT,
  title              TEXT,
  cwd                TEXT,
  model              TEXT,
  permission_mode    TEXT NOT NULL DEFAULT 'manual',
  leaf_entry_id      TEXT,                           -- active branch tip (Pi-style tree)
  status             TEXT NOT NULL DEFAULT 'idle' CHECK (status IN ('idle','running','waiting_permission','error')),
  created_at         INTEGER NOT NULL,
  updated_at         INTEGER NOT NULL
);
CREATE INDEX sessions_owner ON sessions(workspace_id, user_id, updated_at DESC);

-- Append-only conversation tree. Branching = new row with an older parent_id; compaction = a row of
-- kind 'compaction' (older rows stay for audit/undo, they just stop being sent to the model).
CREATE TABLE entries (
  id          TEXT PRIMARY KEY,
  session_id  TEXT NOT NULL REFERENCES sessions(id) ON DELETE CASCADE,
  parent_id   TEXT REFERENCES entries(id),
  seq         INTEGER NOT NULL,                      -- per-session gapless; doubles as SSE event id
  kind        TEXT NOT NULL CHECK (kind IN ('message','compaction','mode_change','model_change','note')),
  payload     TEXT NOT NULL,                         -- JSON (hestor-protocol types)
  created_at  INTEGER NOT NULL,
  UNIQUE (session_id, seq)
);
CREATE INDEX entries_parent ON entries(parent_id);

-- Permission rules, layered. owner_id = workspace_id | user_id | profile_id | session_id by scope.
CREATE TABLE permission_rules (
  id            TEXT PRIMARY KEY,
  workspace_id  TEXT NOT NULL REFERENCES workspaces(id) ON DELETE CASCADE,
  scope         TEXT NOT NULL CHECK (scope IN ('workspace','user','profile','session')),
  owner_id      TEXT NOT NULL,
  effect        TEXT NOT NULL CHECK (effect IN ('allow','ask','deny')),
  action        TEXT NOT NULL,                       -- glob, e.g. fs.write
  resource      TEXT NOT NULL,                       -- glob, e.g. /home/me/proj/**
  position      INTEGER NOT NULL DEFAULT 0,          -- order within a layer; later wins
  created_by    TEXT REFERENCES users(id),
  created_at    INTEGER NOT NULL
);
CREATE INDEX rules_owner ON permission_rules(workspace_id, scope, owner_id);

-- Every permission decision (who/what/why). Required for team mode, cheap for household.
CREATE TABLE audit_log (
  id            INTEGER PRIMARY KEY AUTOINCREMENT,
  workspace_id  TEXT NOT NULL,
  user_id       TEXT,
  session_id    TEXT,
  tool          TEXT,
  action        TEXT,
  resource      TEXT,
  risk          TEXT,
  decision      TEXT NOT NULL,                       -- allow | deny
  decided_by    TEXT NOT NULL,                       -- rule | mode | classifier | human
  detail        TEXT,
  created_at    INTEGER NOT NULL
);
CREATE INDEX audit_ws_time ON audit_log(workspace_id, created_at DESC);

-- Three-layer memory (used by the memory plugin; table lives in core DB for transactional simplicity).
CREATE TABLE memories (
  id            TEXT PRIMARY KEY,
  workspace_id  TEXT NOT NULL REFERENCES workspaces(id) ON DELETE CASCADE,
  scope         TEXT NOT NULL CHECK (scope IN ('workspace','user','profile')),
  user_id       TEXT REFERENCES users(id) ON DELETE CASCADE,      -- NULL for workspace scope
  profile_id    TEXT REFERENCES profiles(id) ON DELETE CASCADE,   -- NOT NULL only for profile scope
  content       TEXT NOT NULL,
  tags          TEXT NOT NULL DEFAULT '[]',
  source        TEXT NOT NULL DEFAULT 'agent' CHECK (source IN ('user','agent','import')),
  status        TEXT NOT NULL DEFAULT 'active' CHECK (status IN ('active','pending_review','archived')),
  created_at    INTEGER NOT NULL,
  updated_at    INTEGER NOT NULL,
  CHECK ((scope = 'workspace' AND user_id IS NULL AND profile_id IS NULL)
      OR (scope = 'user'      AND user_id IS NOT NULL AND profile_id IS NULL)
      OR (scope = 'profile'   AND user_id IS NOT NULL AND profile_id IS NOT NULL))
);
CREATE INDEX memories_lookup ON memories(workspace_id, scope, user_id, profile_id, status);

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

CREATE TABLE plugin_enablement (
  workspace_id  TEXT NOT NULL,
  plugin_id     TEXT NOT NULL,
  scope         TEXT NOT NULL CHECK (scope IN ('workspace','user','profile')),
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

-- Scheduled tasks are owned by the scheduler plugin; it keeps its state in its own namespace of
-- plugin_kv or a plugin-owned table created by a plugin migration (not part of core schema).

CREATE TABLE schema_migrations (version TEXT PRIMARY KEY, applied_at INTEGER NOT NULL);
