-- Single-owner schema. Timestamps are Unix milliseconds.

CREATE TABLE projects (
  id                TEXT PRIMARY KEY,
  root_path         TEXT NOT NULL UNIQUE,
  name              TEXT NOT NULL,
  default_work_mode TEXT NOT NULL DEFAULT 'coding' CHECK (default_work_mode IN ('coding','office')),
  sandbox_override  TEXT CHECK (sandbox_override IS NULL OR sandbox_override IN ('on', 'off')),
  memory_enabled    INTEGER NOT NULL DEFAULT 1 CHECK (memory_enabled IN (0, 1)),
  use_global_memory TEXT CHECK (use_global_memory IS NULL OR use_global_memory IN ('on', 'off')),
  created_at        INTEGER NOT NULL,
  last_used_at      INTEGER NOT NULL
);

CREATE TABLE sessions (
  id                TEXT PRIMARY KEY,
  project_id        TEXT NOT NULL REFERENCES projects(id),
  parent_session_id TEXT REFERENCES sessions(id) ON DELETE CASCADE,
  subagent          TEXT,
  title             TEXT,
  archived_at       INTEGER,
  cwd               TEXT,
  provider          TEXT,
  model             TEXT,
  permission_mode   TEXT NOT NULL DEFAULT 'auto',
  work_mode         TEXT NOT NULL DEFAULT 'coding' CHECK (work_mode IN ('coding','office')),
  -- Effective memory layers at session start. Later switch changes apply to new sessions.
  memory_project    INTEGER NOT NULL DEFAULT 1 CHECK (memory_project IN (0, 1)),
  memory_global     INTEGER NOT NULL DEFAULT 1 CHECK (memory_global IN (0, 1)),
  owner_config      TEXT NOT NULL DEFAULT '{}',
  leaf_entry_id     TEXT,
  last_event_seq    INTEGER NOT NULL DEFAULT 0,
  status            TEXT NOT NULL DEFAULT 'idle' CHECK (status IN ('idle','running','waiting_permission','interrupted','error')),
  created_at        INTEGER NOT NULL,
  updated_at        INTEGER NOT NULL
);
CREATE INDEX sessions_project ON sessions(project_id, updated_at DESC);

CREATE TABLE entries (
  id         TEXT PRIMARY KEY,
  session_id TEXT NOT NULL REFERENCES sessions(id) ON DELETE CASCADE,
  parent_id  TEXT REFERENCES entries(id),
  seq        INTEGER NOT NULL,
  kind       TEXT NOT NULL CHECK (kind IN ('message','compaction','mode_change','work_mode_change','model_change','note')),
  payload    TEXT NOT NULL,
  created_at INTEGER NOT NULL,
  UNIQUE (session_id, seq)
);
CREATE INDEX entries_parent ON entries(parent_id);

CREATE TABLE session_events (
  session_id TEXT NOT NULL REFERENCES sessions(id) ON DELETE CASCADE,
  seq        INTEGER NOT NULL,
  ts         INTEGER NOT NULL,
  payload    TEXT NOT NULL,
  PRIMARY KEY (session_id, seq)
);

CREATE TABLE session_queue (
  id         INTEGER PRIMARY KEY AUTOINCREMENT,
  session_id TEXT NOT NULL REFERENCES sessions(id) ON DELETE CASCADE,
  kind       TEXT NOT NULL CHECK (kind IN ('steer','follow_up')),
  text       TEXT NOT NULL,
  images     TEXT NOT NULL DEFAULT '[]',
  created_at INTEGER NOT NULL
);
CREATE INDEX session_queue_lookup ON session_queue(session_id, kind, id);

-- owner_id is NULL for global rules and identifies a project or session otherwise.
CREATE TABLE permission_rules (
  id         TEXT PRIMARY KEY,
  scope      TEXT NOT NULL CHECK (scope IN ('global','project','session')),
  owner_id   TEXT,
  effect     TEXT NOT NULL CHECK (effect IN ('allow','ask','deny')),
  action     TEXT NOT NULL,
  resource   TEXT NOT NULL,
  position   INTEGER NOT NULL DEFAULT 0,
  origin     TEXT NOT NULL DEFAULT 'user',
  created_at INTEGER NOT NULL,
  CHECK ((scope = 'global' AND owner_id IS NULL) OR (scope IN ('project','session') AND owner_id IS NOT NULL))
);
CREATE INDEX rules_owner ON permission_rules(scope, owner_id);

-- Tool calls may be completed once; historical records outlive their session and project.
CREATE TABLE tool_calls (
  seq            INTEGER PRIMARY KEY AUTOINCREMENT,
  id             TEXT NOT NULL UNIQUE,
  project_id     TEXT NOT NULL,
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
CREATE INDEX tool_calls_session ON tool_calls(session_id, seq);
CREATE INDEX tool_calls_project ON tool_calls(project_id, seq DESC);
CREATE TRIGGER tool_calls_no_delete BEFORE DELETE ON tool_calls
BEGIN SELECT RAISE(ABORT, 'tool_calls is append-only'); END;
CREATE TRIGGER tool_calls_complete_once BEFORE UPDATE ON tool_calls
WHEN OLD.status <> 'started' OR NEW.status = 'started'
  OR NEW.seq IS NOT OLD.seq OR NEW.id IS NOT OLD.id OR NEW.project_id IS NOT OLD.project_id
  OR NEW.session_id IS NOT OLD.session_id OR NEW.subagent IS NOT OLD.subagent
  OR NEW.tool_call_id IS NOT OLD.tool_call_id OR NEW.tool IS NOT OLD.tool OR NEW.action IS NOT OLD.action
  OR NEW.resource IS NOT OLD.resource OR NEW.risk IS NOT OLD.risk OR NEW.summary IS NOT OLD.summary
  OR NEW.decision IS NOT OLD.decision OR NEW.decided_by IS NOT OLD.decided_by OR NEW.started_at IS NOT OLD.started_at
BEGIN SELECT RAISE(ABORT, 'tool_calls: finished rows are immutable and identity columns cannot change'); END;

CREATE TABLE usage_records (
  seq               INTEGER PRIMARY KEY AUTOINCREMENT,
  project_id        TEXT NOT NULL,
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
CREATE INDEX usage_project_time ON usage_records(project_id, created_at);
CREATE TRIGGER usage_no_update BEFORE UPDATE ON usage_records
BEGIN SELECT RAISE(ABORT, 'usage_records is append-only'); END;

CREATE TABLE memories (
  id                TEXT PRIMARY KEY,
  scope             TEXT NOT NULL CHECK (scope IN ('global','project')),
  project_id        TEXT REFERENCES projects(id) ON DELETE CASCADE,
  content           TEXT NOT NULL,
  tags              TEXT NOT NULL DEFAULT '[]',
  source            TEXT NOT NULL DEFAULT 'agent' CHECK (source IN ('user','agent','import')),
  status            TEXT NOT NULL DEFAULT 'pending_review' CHECK (status IN ('active','pending_review','archived')),
  source_session_id TEXT,
  source_entry_id   TEXT,
  source_note       TEXT,
  confirmed_at      INTEGER,
  created_at        INTEGER NOT NULL,
  updated_at        INTEGER NOT NULL,
  CHECK ((scope = 'global' AND project_id IS NULL) OR (scope = 'project' AND project_id IS NOT NULL))
);
CREATE INDEX memories_lookup ON memories(scope, project_id, status);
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

CREATE TABLE plugins (
  id            TEXT PRIMARY KEY,
  version       TEXT NOT NULL,
  manifest_json TEXT NOT NULL,
  granted_caps  TEXT NOT NULL DEFAULT '[]',
  -- NULL follows the work-mode default; 0/1 is the global override (K-158).
  enabled       INTEGER CHECK (enabled IN (0,1)),
  config_json   TEXT NOT NULL DEFAULT '{}',
  installed_at  INTEGER NOT NULL
);

-- A row exists only while a project override is set (K-158); effective = project ?? global ?? mode default.
CREATE TABLE project_plugin_overrides (
  project_id TEXT NOT NULL REFERENCES projects(id) ON DELETE CASCADE,
  plugin_id  TEXT NOT NULL REFERENCES plugins(id) ON DELETE CASCADE,
  enabled    INTEGER NOT NULL CHECK (enabled IN (0,1)),
  PRIMARY KEY (project_id, plugin_id)
);

CREATE TABLE plugin_kv (
  plugin_id TEXT NOT NULL,
  key       TEXT NOT NULL,
  value     BLOB NOT NULL,
  PRIMARY KEY (plugin_id, key)
);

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
CREATE INDEX checkpoints_session ON checkpoints(session_id, restored_at, seq DESC);

CREATE TABLE checkpoint_files (
  checkpoint_id  TEXT NOT NULL REFERENCES checkpoints(id) ON DELETE CASCADE,
  path           TEXT NOT NULL,
  existed        INTEGER NOT NULL CHECK (existed IN (0,1)),
  too_large      INTEGER NOT NULL DEFAULT 0 CHECK (too_large IN (0,1)),
  before_content BLOB,
  after_hash     TEXT,
  PRIMARY KEY (checkpoint_id, path)
);

CREATE TABLE schema_migrations (version TEXT PRIMARY KEY, applied_at INTEGER NOT NULL);
