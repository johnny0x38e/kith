-- Timestamps are Unix milliseconds.

-- A unique root_path groups sessions under one project. last_used_at tracks recency.
-- pinned_at marks pinned projects and orders them most recently pinned first.
-- NULL sandbox_override and use_global_memory inherit the corresponding global settings.
-- memory_enabled controls the project memory layer independently of global memory.
CREATE TABLE projects (
  id                TEXT PRIMARY KEY,
  root_path         TEXT NOT NULL UNIQUE,
  name              TEXT NOT NULL,
  sandbox_override  TEXT CHECK (sandbox_override IS NULL OR sandbox_override IN ('on', 'off')),
  memory_enabled    INTEGER NOT NULL DEFAULT 1 CHECK (memory_enabled IN (0, 1)),
  use_global_memory TEXT CHECK (use_global_memory IS NULL OR use_global_memory IN ('on', 'off')),
  pinned_at         INTEGER,
  created_at        INTEGER NOT NULL,
  last_used_at      INTEGER NOT NULL
);

-- A session can run without a project. cwd records its working directory.
-- Archiving sets archived_at, clears pinned_at, and keeps the conversation available for later use.
-- pinned_at marks pinned top-level sessions and orders them most recently pinned first.
-- config stores Config as JSON. permission_mode controls tool approval.
-- leaf_entry_id selects the active branch. last_event_seq tracks the separate event stream.
CREATE TABLE sessions (
  id                TEXT PRIMARY KEY,
  project_id        TEXT REFERENCES projects(id),
  parent_session_id TEXT REFERENCES sessions(id) ON DELETE CASCADE,
  subagent          TEXT,
  title             TEXT,
  archived_at       INTEGER,
  pinned_at         INTEGER,
  cwd               TEXT,
  provider          TEXT,
  model             TEXT,
  permission_mode   TEXT NOT NULL DEFAULT 'auto',
  -- Effective memory layers at session start. Later switch changes apply to new sessions.
  memory_project    INTEGER NOT NULL DEFAULT 1 CHECK (memory_project IN (0, 1)),
  memory_global     INTEGER NOT NULL DEFAULT 1 CHECK (memory_global IN (0, 1)),
  config            TEXT NOT NULL DEFAULT '{}',
  leaf_entry_id     TEXT,
  last_event_seq    INTEGER NOT NULL DEFAULT 0,
  status            TEXT NOT NULL DEFAULT 'idle' CHECK (status IN ('idle','running','waiting_permission','interrupted','error')),
  created_at        INTEGER NOT NULL,
  updated_at        INTEGER NOT NULL
);
-- List recently updated sessions within a project.
CREATE INDEX sessions_project ON sessions(project_id, updated_at DESC);

-- Conversation history forms a tree. A root has no parent. Following parent_id from
-- the selected leaf reconstructs the active branch, even when other branches are newer.
-- seq orders appends across the session. kind determines how to decode the JSON payload.
CREATE TABLE entries (
  id         TEXT PRIMARY KEY,
  session_id TEXT NOT NULL REFERENCES sessions(id) ON DELETE CASCADE,
  parent_id  TEXT REFERENCES entries(id),
  seq        INTEGER NOT NULL,
  kind       TEXT NOT NULL CHECK (kind IN ('message','compaction','mode_change','model_change','note')),
  payload    TEXT NOT NULL,
  created_at INTEGER NOT NULL,
  UNIQUE (session_id, seq)
);
-- Find the branches that continue from a given entry.
CREATE INDEX entries_parent ON entries(parent_id);

-- Durable events for SSE replay after a disconnect. The client resumes after its
-- last event seq within this session. Transient streaming deltas are omitted.
-- ts records the event time and payload holds the serialized event.
CREATE TABLE session_events (
  session_id TEXT NOT NULL REFERENCES sessions(id) ON DELETE CASCADE,
  seq        INTEGER NOT NULL,
  ts         INTEGER NOT NULL,
  payload    TEXT NOT NULL,
  PRIMARY KEY (session_id, seq)
);

-- Pending input survives daemon restarts. Drain all steer messages together and
-- take follow_up messages one at a time. images holds a JSON array of attachments.
-- Editing a message or changing its kind preserves its id and relative queue order.
CREATE TABLE session_queue (
  id         INTEGER PRIMARY KEY AUTOINCREMENT,
  session_id TEXT NOT NULL REFERENCES sessions(id) ON DELETE CASCADE,
  kind       TEXT NOT NULL CHECK (kind IN ('steer','follow_up')),
  text       TEXT NOT NULL,
  images     TEXT NOT NULL DEFAULT '[]',
  created_at INTEGER NOT NULL
);
-- Read each queue in FIFO order without scanning the other kind.
CREATE INDEX session_queue_lookup ON session_queue(session_id, kind, id);

-- Match action and resource against rules from global, project and session scopes, in that order.
-- position orders rules within one scope and scope_id. origin records how the rule was added.
-- effect grants access, requests approval or denies access.
-- scope_id is NULL for global rules and identifies a project or session otherwise.
CREATE TABLE permission_rules (
  id         TEXT PRIMARY KEY,
  scope      TEXT NOT NULL CHECK (scope IN ('global','project','session')),
  scope_id   TEXT,
  effect     TEXT NOT NULL CHECK (effect IN ('allow','ask','deny')),
  action     TEXT NOT NULL,
  resource   TEXT NOT NULL,
  position   INTEGER NOT NULL DEFAULT 0,
  origin     TEXT NOT NULL DEFAULT 'user',
  created_at INTEGER NOT NULL,
  CHECK ((scope = 'global' AND scope_id IS NULL) OR (scope IN ('project','session') AND scope_id IS NOT NULL))
);
-- Load the rule sets applicable to the current project and session.
CREATE INDEX rules_scope ON permission_rules(scope, scope_id);

-- Audit every tool request, including denials. seq orders records, id identifies the
-- audit row and tool_call_id links it to the model request. Session and project IDs
-- have no foreign keys so deleting either cannot erase the audit trail.
-- action, resource and risk describe the request. decision and decided_by record
-- the authorization outcome independently of execution status and output_summary.
-- Recovery marks unfinished calls as abandoned.
-- Tool calls may be completed once; historical records outlive their session and project.
CREATE TABLE tool_calls (
  seq            INTEGER PRIMARY KEY AUTOINCREMENT,
  id             TEXT NOT NULL UNIQUE,
  project_id     TEXT,
  session_id     TEXT NOT NULL,
  subagent       TEXT,
  tool_call_id   TEXT NOT NULL,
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
-- Read a session audit trail in execution order.
CREATE INDEX tool_calls_session ON tool_calls(session_id, seq);
-- Page through the latest tool requests for a project.
CREATE INDEX tool_calls_project ON tool_calls(project_id, seq DESC);
-- Preserve the audit trail even when a caller deletes rows directly.
CREATE TRIGGER tool_calls_no_delete BEFORE DELETE ON tool_calls
BEGIN SELECT RAISE(ABORT, 'tool_calls is append-only'); END;
-- Only a started call can finish. Freeze the request and authorization fields
-- throughout that transition, then reject all further updates.
CREATE TRIGGER tool_calls_complete_once BEFORE UPDATE ON tool_calls
WHEN OLD.status <> 'started' OR NEW.status = 'started'
  OR NEW.seq IS NOT OLD.seq OR NEW.id IS NOT OLD.id OR NEW.project_id IS NOT OLD.project_id
  OR NEW.session_id IS NOT OLD.session_id OR NEW.subagent IS NOT OLD.subagent
  OR NEW.tool_call_id IS NOT OLD.tool_call_id OR NEW.tool IS NOT OLD.tool OR NEW.action IS NOT OLD.action
  OR NEW.resource IS NOT OLD.resource OR NEW.risk IS NOT OLD.risk OR NEW.summary IS NOT OLD.summary
  OR NEW.decision IS NOT OLD.decision OR NEW.decided_by IS NOT OLD.decided_by OR NEW.started_at IS NOT OLD.started_at
BEGIN SELECT RAISE(ABORT, 'tool_calls: finished rows are immutable and identity columns cannot change'); END;

-- Model usage history retains session and project IDs after deletion. cost is in USD.
-- Keep cache reads, cache writes and reasoning tokens separate for usage reports.
CREATE TABLE usage_records (
  seq               INTEGER PRIMARY KEY AUTOINCREMENT,
  project_id        TEXT,
  session_id        TEXT NOT NULL,
  model             TEXT NOT NULL,
  input_tokens      INTEGER NOT NULL,
  output_tokens     INTEGER NOT NULL,
  cache_read_tokens  INTEGER NOT NULL DEFAULT 0,
  cache_write_tokens INTEGER NOT NULL DEFAULT 0,
  reasoning_tokens  INTEGER NOT NULL DEFAULT 0,
  cost              REAL NOT NULL DEFAULT 0,
  created_at        INTEGER NOT NULL
);
-- Sum usage for a project since the start of a reporting period.
CREATE INDEX usage_project_time ON usage_records(project_id, created_at);
-- Reject edits to recorded usage so historical totals cannot be revised in place.
CREATE TRIGGER usage_no_update BEFORE UPDATE ON usage_records
BEGIN SELECT RAISE(ABORT, 'usage_records is append-only'); END;

-- Global memories have no project. Project memories are deleted with their project.
-- tags is a JSON array of strings. source distinguishes manual, agent and imported
-- content. Optional source IDs and notes preserve provenance after a session is deleted.
-- Archiving keeps the text and tags available for review.
CREATE TABLE memories (
  id                TEXT PRIMARY KEY,
  scope             TEXT NOT NULL CHECK (scope IN ('global','project')),
  project_id        TEXT REFERENCES projects(id) ON DELETE CASCADE,
  content           TEXT NOT NULL,
  tags              TEXT NOT NULL DEFAULT '[]',
  source            TEXT NOT NULL DEFAULT 'agent' CHECK (source IN ('user','agent','import')),
  status            TEXT NOT NULL DEFAULT 'active' CHECK (status IN ('active','archived')),
  source_session_id TEXT,
  source_entry_id   TEXT,
  source_note       TEXT,
  created_at        INTEGER NOT NULL,
  updated_at        INTEGER NOT NULL,
  CHECK ((scope = 'global' AND project_id IS NULL) OR (scope = 'project' AND project_id IS NOT NULL))
);
-- Select active or archived memories from a single memory layer.
CREATE INDEX memories_lookup ON memories(scope, project_id, status);
-- FTS5 reads content and tags from memories by SQLite rowid. Trigrams support
-- substring searches. Both statuses are indexed, so queries filter status on memories.
CREATE VIRTUAL TABLE memories_fts USING fts5(content, tags, content='memories', content_rowid='rowid', tokenize='trigram');
-- Index the new row under the same rowid as its source.
CREATE TRIGGER memories_fts_ai AFTER INSERT ON memories BEGIN
  INSERT INTO memories_fts(rowid, content, tags) VALUES (new.rowid, new.content, new.tags);
END;
-- FTS5 needs the original text and tags to remove the deleted row from its index.
CREATE TRIGGER memories_fts_ad AFTER DELETE ON memories BEGIN
  INSERT INTO memories_fts(memories_fts, rowid, content, tags) VALUES ('delete', old.rowid, old.content, old.tags);
END;
-- Replace old terms only when indexed fields are written. Archiving alone requires no reindexing.
CREATE TRIGGER memories_fts_au AFTER UPDATE OF content, tags ON memories BEGIN
  INSERT INTO memories_fts(memories_fts, rowid, content, tags) VALUES ('delete', old.rowid, old.content, old.tags);
  INSERT INTO memories_fts(rowid, content, tags) VALUES (new.rowid, new.content, new.tags);
END;

-- Installed plugin metadata and global settings. manifest_json stores the manifest,
-- granted_caps lists approved capabilities as JSON and config_json holds plugin settings.
CREATE TABLE plugins (
  id            TEXT PRIMARY KEY,
  version       TEXT NOT NULL,
  manifest_json TEXT NOT NULL,
  granted_caps  TEXT NOT NULL DEFAULT '[]',
  -- NULL means no global override (the plugin stays off); 0/1 is the global override (K-158).
  enabled       INTEGER CHECK (enabled IN (0,1)),
  config_json   TEXT NOT NULL DEFAULT '{}',
  installed_at  INTEGER NOT NULL
);

-- Deleting the project or uninstalling the plugin clears its project-specific setting.
-- A row exists only while a project override is set (K-158); effective = project ?? global ?? off.
CREATE TABLE project_plugin_overrides (
  project_id TEXT NOT NULL REFERENCES projects(id) ON DELETE CASCADE,
  plugin_id  TEXT NOT NULL REFERENCES plugins(id) ON DELETE CASCADE,
  enabled    INTEGER NOT NULL CHECK (enabled IN (0,1)),
  PRIMARY KEY (project_id, plugin_id)
);

-- Skill toggle overrides. A NULL project_id is the global scope. Rows exist only while an
-- override is set, so removing a row follows the default layer again.
CREATE TABLE skill_overrides (
  project_id TEXT REFERENCES projects(id) ON DELETE CASCADE,
  name       TEXT NOT NULL,
  enabled    INTEGER NOT NULL CHECK (enabled IN (0,1)),
  UNIQUE (project_id, name)
);

-- Private binary values keyed by plugin and key. Removing a plugins row does
-- not automatically remove these values.
CREATE TABLE plugin_kv (
  plugin_id TEXT NOT NULL,
  key       TEXT NOT NULL,
  value     BLOB NOT NULL,
  PRIMARY KEY (plugin_id, key)
);

-- The owner password uses the fixed id "owner-password". Each device token has
-- its own id and optional label. Store only the secret hash.
-- NULL last_used_at means no recorded use. NULL expires_at means no expiry.
-- Revocation sets revoked_at without deleting the credential.
CREATE TABLE credentials (
  id           TEXT PRIMARY KEY,
  kind         TEXT NOT NULL CHECK (kind IN ('password','device')),
  secret_hash  TEXT NOT NULL,
  label        TEXT,
  last_used_at INTEGER,
  expires_at   INTEGER,
  revoked_at   INTEGER,
  created_at   INTEGER NOT NULL
);

-- A checkpoint groups file changes for a session turn. entry_id links to the
-- conversation when available and prompt_preview identifies the turn in the UI.
-- seq orders rollback across turns. Restored checkpoints are excluded from later restores.
CREATE TABLE checkpoints (
  seq            INTEGER PRIMARY KEY AUTOINCREMENT,
  id             TEXT NOT NULL UNIQUE,
  session_id     TEXT NOT NULL REFERENCES sessions(id) ON DELETE CASCADE,
  turn           INTEGER NOT NULL,
  entry_id       TEXT,
  prompt_preview TEXT NOT NULL DEFAULT '',
  created_at     INTEGER NOT NULL,
  restored_at    INTEGER
);
-- Find unrestored checkpoints for one session, newest first.
CREATE INDEX checkpoints_session ON checkpoints(session_id, restored_at, seq DESC);

-- Keep the first snapshot of each path in a turn. Repeated writes update only
-- after_hash, the SHA-256 of the latest readable result, used to detect external edits.
-- If existed is false, rollback removes the new file. If too_large is true, the
-- original bytes were omitted and rollback is blocked. Both cases lack before_content.
CREATE TABLE checkpoint_files (
  checkpoint_id  TEXT NOT NULL REFERENCES checkpoints(id) ON DELETE CASCADE,
  path           TEXT NOT NULL,
  existed        INTEGER NOT NULL CHECK (existed IN (0,1)),
  too_large      INTEGER NOT NULL DEFAULT 0 CHECK (too_large IN (0,1)),
  before_content BLOB,
  after_hash     TEXT,
  PRIMARY KEY (checkpoint_id, path)
);

-- Artifacts generated across sessions (files written by edit/write, shell or plugin outputs,
-- and links produced in assistant messages). Deleting a session removes its artifacts;
-- clearing a project keeps session rows intact with project_id set to NULL.
CREATE TABLE artifacts (
  seq            INTEGER PRIMARY KEY AUTOINCREMENT,
  id             TEXT NOT NULL UNIQUE,
  session_id     TEXT NOT NULL REFERENCES sessions(id) ON DELETE CASCADE,
  project_id     TEXT REFERENCES projects(id) ON DELETE SET NULL,
  kind           TEXT NOT NULL CHECK (kind IN ('image','document','media','code','link','other')),
  source         TEXT NOT NULL CHECK (source IN ('write','shell','plugin','message')),
  target         TEXT NOT NULL,
  title          TEXT NOT NULL,
  absolute_path  TEXT,
  tool_call_id   TEXT,
  entry_id       TEXT,
  size_bytes     INTEGER,
  created_at     INTEGER NOT NULL,
  updated_at     INTEGER NOT NULL,
  UNIQUE (session_id, kind, target)
);
CREATE INDEX artifacts_created ON artifacts(updated_at DESC, seq DESC);
CREATE INDEX artifacts_session ON artifacts(session_id, updated_at DESC, seq DESC);
CREATE INDEX artifacts_project ON artifacts(project_id, updated_at DESC, seq DESC);

-- Completed turn comparisons are separate from rewind checkpoints.
CREATE TABLE turn_file_results (
  session_id TEXT NOT NULL REFERENCES sessions(id) ON DELETE CASCADE,
  turn       INTEGER NOT NULL,
  complete   INTEGER NOT NULL CHECK (complete IN (0,1)),
  duration_ms INTEGER NOT NULL,
  model_ms INTEGER NOT NULL,
  output_tokens INTEGER,
  prompt_entry TEXT,
  PRIMARY KEY (session_id, turn)
);
CREATE TABLE turn_file_changes (
  session_id TEXT NOT NULL,
  turn       INTEGER NOT NULL,
  path       TEXT NOT NULL,
  before_content BLOB,
  after_content  BLOB,
  additions INTEGER,
  deletions INTEGER,
  PRIMARY KEY (session_id, turn, path),
  FOREIGN KEY (session_id, turn) REFERENCES turn_file_results(session_id, turn) ON DELETE CASCADE
);

-- Applied migration names. The initial migration records 0 for applied_at.
-- Pre-release builds can share a version despite differences in schema.
CREATE TABLE schema_migrations (version TEXT PRIMARY KEY, applied_at INTEGER NOT NULL);
