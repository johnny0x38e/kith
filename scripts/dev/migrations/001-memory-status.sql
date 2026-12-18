.print Apply 001-memory-status
INSERT INTO guard SELECT group_concat(name, ',') =
'id,scope,project_id,content,tags,source,status,source_session_id,source_entry_id,source_note,confirmed_at,created_at,updated_at'
FROM (SELECT name FROM pragma_table_info('memories') ORDER BY cid);
INSERT INTO guard SELECT count(*)=0 FROM sqlite_master
WHERE tbl_name='memories' AND type IN ('index','trigger')
AND name NOT IN ('sqlite_autoindex_memories_1','memories_lookup','memories_fts_ai','memories_fts_ad','memories_fts_au');
INSERT INTO guard SELECT count(*)=0 FROM sqlite_master AS s, pragma_foreign_key_list(s.name) AS f
WHERE s.type='table' AND f."table"='memories';

CREATE TEMP TABLE saved AS
SELECT rowid AS rid,id,scope,project_id,content,tags,source,
       CASE WHEN status='pending_review' THEN 'archived' ELSE status END AS status,
       source_session_id,source_entry_id,source_note,created_at,updated_at
FROM memories;
DROP TABLE memories_fts;
DROP TABLE memories;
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

INSERT INTO memories(rowid,id,scope,project_id,content,tags,source,status,
                     source_session_id,source_entry_id,source_note,created_at,updated_at)
SELECT * FROM saved;
INSERT INTO guard SELECT (SELECT count(*) FROM saved)=(SELECT count(*) FROM memories);
INSERT INTO guard SELECT NOT EXISTS(SELECT * FROM saved EXCEPT SELECT rowid,* FROM memories);
INSERT INTO memories_fts(memories_fts,rank) VALUES('integrity-check',1);
DROP TABLE saved;
SELECT status,count(*) FROM memories GROUP BY status;
