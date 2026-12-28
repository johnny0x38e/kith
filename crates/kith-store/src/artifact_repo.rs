//! SQLite repository for generated session artifacts (K-212).

use crate::StoreError;
use kith_protocol::artifact::{Artifact, ArtifactKind, ArtifactSource};
use kith_protocol::ids::{ArtifactId, EntryId, ProjectId, SessionId, ToolCallId};
use rusqlite::{Connection, OptionalExtension, Row, params};

#[derive(Debug, Clone)]
pub struct NewArtifact {
    pub id: ArtifactId,
    pub session_id: SessionId,
    pub project_id: Option<ProjectId>,
    pub kind: ArtifactKind,
    pub source: ArtifactSource,
    pub target: String,
    pub title: String,
    pub absolute_path: Option<String>,
    pub tool_call_id: Option<ToolCallId>,
    pub entry_id: Option<EntryId>,
    pub size_bytes: Option<u64>,
    pub created_at: i64,
    pub updated_at: i64,
}

pub struct ArtifactRepository<'a> {
    conn: &'a Connection,
}

impl<'a> ArtifactRepository<'a> {
    pub fn new(conn: &'a Connection) -> Self {
        Self { conn }
    }

    /// Insert an artifact or update an existing one with the same `(session_id, kind, target)`.
    /// Returns the canonical stored record (preserving original `id` and `created_at`).
    pub fn upsert(&self, item: &NewArtifact) -> Result<Artifact, StoreError> {
        let size_bytes = item.size_bytes.and_then(|n| i64::try_from(n).ok());
        self.conn.execute(
            "INSERT INTO artifacts(
                id, session_id, project_id, kind, source, target, title,
                absolute_path, tool_call_id, entry_id, size_bytes, created_at, updated_at
             )
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13)
             ON CONFLICT(session_id, kind, target) DO UPDATE SET
                project_id = COALESCE(excluded.project_id, artifacts.project_id),
                source = excluded.source,
                title = excluded.title,
                absolute_path = COALESCE(excluded.absolute_path, artifacts.absolute_path),
                tool_call_id = excluded.tool_call_id,
                entry_id = COALESCE(excluded.entry_id, artifacts.entry_id),
                size_bytes = COALESCE(excluded.size_bytes, artifacts.size_bytes),
                updated_at = MAX(artifacts.updated_at, excluded.updated_at)",
            params![
                item.id.as_str(),
                item.session_id.as_str(),
                item.project_id.as_ref().map(ProjectId::as_str),
                item.kind.as_str(),
                item.source.as_str(),
                item.target.as_str(),
                item.title.as_str(),
                item.absolute_path.as_deref(),
                item.tool_call_id.as_ref().map(ToolCallId::as_str),
                item.entry_id.as_ref().map(EntryId::as_str),
                size_bytes,
                item.created_at,
                item.updated_at,
            ],
        )?;
        self.get_by_key(&item.session_id, item.kind, &item.target)?.ok_or_else(|| StoreError::NotFound("artifact"))
    }

    pub fn get(&self, id: &ArtifactId) -> Result<Option<Artifact>, StoreError> {
        let mut stmt = self.conn.prepare(
            "SELECT id, session_id, project_id, kind, source, target, title,
                    absolute_path, tool_call_id, entry_id, size_bytes, created_at, updated_at
             FROM artifacts
             WHERE id = ?1",
        )?;
        stmt.query_row([id.as_str()], row_to_artifact).optional().map_err(StoreError::from)
    }

    fn get_by_key(
        &self,
        session_id: &SessionId,
        kind: ArtifactKind,
        target: &str,
    ) -> Result<Option<Artifact>, StoreError> {
        let mut stmt = self.conn.prepare(
            "SELECT id, session_id, project_id, kind, source, target, title,
                    absolute_path, tool_call_id, entry_id, size_bytes, created_at, updated_at
             FROM artifacts
             WHERE session_id = ?1 AND kind = ?2 AND target = ?3",
        )?;
        stmt.query_row(params![session_id.as_str(), kind.as_str(), target], row_to_artifact)
            .optional()
            .map_err(StoreError::from)
    }

    pub fn list(
        &self,
        session_id: Option<&SessionId>,
        project_id: Option<&ProjectId>,
        kind: Option<ArtifactKind>,
        limit: usize,
    ) -> Result<Vec<Artifact>, StoreError> {
        let limit = i64::try_from(limit.clamp(1, 1000)).unwrap_or(200);
        let mut sql = String::from(
            "SELECT id, session_id, project_id, kind, source, target, title,
                    absolute_path, tool_call_id, entry_id, size_bytes, created_at, updated_at
             FROM artifacts
             WHERE 1 = 1",
        );
        let mut args: Vec<Box<dyn rusqlite::ToSql>> = Vec::new();
        if let Some(sid) = session_id {
            sql.push_str(" AND session_id = ?");
            args.push(Box::new(sid.as_str().to_owned()));
        }
        if let Some(pid) = project_id {
            sql.push_str(" AND project_id = ?");
            args.push(Box::new(pid.as_str().to_owned()));
        }
        if let Some(k) = kind {
            sql.push_str(" AND kind = ?");
            args.push(Box::new(k.as_str().to_owned()));
        }
        sql.push_str(" ORDER BY updated_at DESC, seq DESC LIMIT ?");
        args.push(Box::new(limit));

        let mut stmt = self.conn.prepare(&sql)?;
        let param_refs: Vec<&dyn rusqlite::ToSql> = args.iter().map(|a| a.as_ref()).collect();
        let rows = stmt.query_map(param_refs.as_slice(), row_to_artifact)?;
        rows.collect::<Result<Vec<_>, _>>().map_err(StoreError::from)
    }
}

fn row_to_artifact(row: &Row<'_>) -> rusqlite::Result<Artifact> {
    let id: String = row.get(0)?;
    let session_id: String = row.get(1)?;
    let project_id: Option<String> = row.get(2)?;
    let kind_str: String = row.get(3)?;
    let source_str: String = row.get(4)?;
    let target: String = row.get(5)?;
    let title: String = row.get(6)?;
    let absolute_path: Option<String> = row.get(7)?;
    let tool_call_id: Option<String> = row.get(8)?;
    let entry_id: Option<String> = row.get(9)?;
    let size_bytes: Option<i64> = row.get(10)?;
    let created_at: i64 = row.get(11)?;
    let updated_at: i64 = row.get(12)?;

    let kind = kind_str.parse().map_err(|err: String| {
        rusqlite::Error::FromSqlConversionFailure(3, rusqlite::types::Type::Text, Box::new(std::io::Error::other(err)))
    })?;
    let source = source_str.parse().map_err(|err: String| {
        rusqlite::Error::FromSqlConversionFailure(4, rusqlite::types::Type::Text, Box::new(std::io::Error::other(err)))
    })?;

    Ok(Artifact {
        id: ArtifactId::new(id),
        session_id: SessionId::new(session_id),
        project_id: project_id.map(ProjectId::new),
        kind,
        source,
        target,
        title,
        absolute_path,
        tool_call_id: tool_call_id.map(ToolCallId::new),
        entry_id: entry_id.map(EntryId::new),
        size_bytes: size_bytes.and_then(|n| u64::try_from(n).ok()),
        created_at,
        updated_at,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn setup() -> Connection {
        let conn = Connection::open_in_memory().unwrap();
        conn.pragma_update(None, "foreign_keys", "ON").unwrap();
        conn.execute_batch(include_str!("../migrations/0001_init.sql")).unwrap();
        conn.execute_batch(
            "INSERT INTO projects(id,root_path,name,created_at,last_used_at) VALUES ('p1','/repo1','repo1',0,0);
             INSERT INTO projects(id,root_path,name,created_at,last_used_at) VALUES ('p2','/repo2','repo2',0,0);
             INSERT INTO sessions(id,project_id,created_at,updated_at) VALUES ('s1','p1',0,0);
             INSERT INTO sessions(id,project_id,created_at,updated_at) VALUES ('s2','p2',0,0);",
        )
        .unwrap();
        conn
    }

    #[test]
    fn upsert_preserves_id_and_created_at_while_updating_metadata() {
        let conn = setup();
        let repo = ArtifactRepository::new(&conn);
        let first = repo
            .upsert(&NewArtifact {
                id: ArtifactId::new("art_1"),
                session_id: SessionId::new("s1"),
                project_id: Some(ProjectId::new("p1")),
                kind: ArtifactKind::Document,
                source: ArtifactSource::Write,
                target: "report.md".into(),
                title: "report.md".into(),
                absolute_path: Some("/repo1/report.md".into()),
                tool_call_id: Some(ToolCallId::new("call_1")),
                entry_id: None,
                size_bytes: Some(100),
                created_at: 1000,
                updated_at: 1000,
            })
            .unwrap();
        assert_eq!(first.id.as_str(), "art_1");
        assert_eq!(first.created_at, 1000);

        let second = repo
            .upsert(&NewArtifact {
                id: ArtifactId::new("art_2"),
                session_id: SessionId::new("s1"),
                project_id: Some(ProjectId::new("p1")),
                kind: ArtifactKind::Document,
                source: ArtifactSource::Shell,
                target: "report.md".into(),
                title: "report.md".into(),
                absolute_path: Some("/repo1/report.md".into()),
                tool_call_id: Some(ToolCallId::new("call_2")),
                entry_id: None,
                size_bytes: Some(250),
                created_at: 2000,
                updated_at: 2000,
            })
            .unwrap();
        assert_eq!(second.id.as_str(), "art_1");
        assert_eq!(second.created_at, 1000);
        assert_eq!(second.updated_at, 2000);
        assert_eq!(second.size_bytes, Some(250));
        assert_eq!(second.source, ArtifactSource::Shell);
        assert_eq!(second.tool_call_id, Some(ToolCallId::new("call_2")));
    }

    #[test]
    fn list_filters_by_session_project_and_kind_and_orders_newest_first() {
        let conn = setup();
        let repo = ArtifactRepository::new(&conn);
        for (id, sid, pid, kind, target, ts) in [
            ("a1", "s1", Some("p1"), ArtifactKind::Image, "out.png", 100),
            ("a2", "s1", Some("p1"), ArtifactKind::Link, "https://example.com", 300),
            ("a3", "s2", Some("p2"), ArtifactKind::Image, "shot.png", 200),
        ] {
            repo.upsert(&NewArtifact {
                id: ArtifactId::new(id),
                session_id: SessionId::new(sid),
                project_id: pid.map(ProjectId::new),
                kind,
                source: ArtifactSource::Shell,
                target: target.into(),
                title: target.into(),
                absolute_path: None,
                tool_call_id: None,
                entry_id: None,
                size_bytes: None,
                created_at: ts,
                updated_at: ts,
            })
            .unwrap();
        }

        let all = repo.list(None, None, None, 50).unwrap();
        assert_eq!(all.iter().map(|a| a.id.as_str()).collect::<Vec<_>>(), vec!["a2", "a3", "a1"]);

        let s1 = repo.list(Some(&SessionId::new("s1")), None, None, 50).unwrap();
        assert_eq!(s1.iter().map(|a| a.id.as_str()).collect::<Vec<_>>(), vec!["a2", "a1"]);

        let p2 = repo.list(None, Some(&ProjectId::new("p2")), None, 50).unwrap();
        assert_eq!(p2.iter().map(|a| a.id.as_str()).collect::<Vec<_>>(), vec!["a3"]);

        let images = repo.list(None, None, Some(ArtifactKind::Image), 50).unwrap();
        assert_eq!(images.iter().map(|a| a.id.as_str()).collect::<Vec<_>>(), vec!["a3", "a1"]);
    }
}
