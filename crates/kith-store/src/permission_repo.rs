//! Persistence for allow/ask/deny rules.

use crate::StoreError;
use kith_protocol::ids::{ProjectId, RuleId, SessionId};
use kith_protocol::permission::{Effect, PermissionRule, RuleScope};
use rusqlite::{Connection, OptionalExtension, params};

pub struct NewPermissionRule<'a> {
    pub id: &'a RuleId,
    pub scope: RuleScope,
    pub owner_id: Option<&'a str>,
    pub effect: Effect,
    pub action: &'a str,
    pub resource: &'a str,
    pub origin: &'a str,
    pub created_at: i64,
}

pub struct PermissionRuleRepository<'a> {
    conn: &'a Connection,
}

impl<'a> PermissionRuleRepository<'a> {
    pub fn new(conn: &'a Connection) -> Self {
        Self { conn }
    }

    pub fn insert(&self, rule: NewPermissionRule<'_>) -> Result<PermissionRule, StoreError> {
        match (rule.scope, rule.owner_id) {
            (RuleScope::Global, None) | (RuleScope::Project | RuleScope::Session, Some(_)) => {}
            _ => return Err(StoreError::Invalid("rule scope and owner do not match".into())),
        }
        let scope = scope_name(rule.scope);
        let effect = effect_name(rule.effect);
        self.conn.execute(
            "DELETE FROM permission_rules WHERE scope = ?1 AND owner_id IS ?2 AND effect = ?3 AND action = ?4 AND resource = ?5",
            params![scope, rule.owner_id, effect, rule.action, rule.resource],
        )?;
        let position: i64 = self.conn.query_row(
            "SELECT COALESCE(MAX(position) + 1, 0) FROM permission_rules WHERE scope = ?1 AND owner_id IS ?2",
            params![scope, rule.owner_id],
            |row| row.get(0),
        )?;
        self.conn.execute(
            "INSERT INTO permission_rules (id, scope, owner_id, effect, action, resource, position, origin, created_at) VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9)",
            params![rule.id.as_str(), scope, rule.owner_id, effect, rule.action, rule.resource, position, rule.origin, rule.created_at],
        )?;
        Ok(PermissionRule {
            id: rule.id.clone(),
            scope: rule.scope,
            owner_id: rule.owner_id.map(str::to_owned),
            effect: rule.effect,
            action: rule.action.to_owned(),
            resource: rule.resource.to_owned(),
            origin: rule.origin.to_owned(),
            created_at: rule.created_at,
        })
    }

    pub fn get(&self, id: &RuleId) -> Result<Option<PermissionRule>, StoreError> {
        self.conn.query_row(SELECT_RULE, [id.as_str()], row_to_rule).optional().map_err(Into::into)
    }

    pub fn list_all(&self) -> Result<Vec<PermissionRule>, StoreError> {
        let mut statement = self.conn.prepare(
            "SELECT id, scope, owner_id, effect, action, resource, origin, created_at FROM permission_rules ORDER BY created_at, position, id",
        )?;
        let rows = statement.query_map([], row_to_rule)?;
        rows.collect::<Result<Vec<_>, _>>().map_err(Into::into)
    }

    /// Rules that apply to a session, lowest layer first.
    pub fn list_for_session(
        &self,
        project: &ProjectId,
        session: &SessionId,
    ) -> Result<Vec<PermissionRule>, StoreError> {
        let mut statement = self.conn.prepare(
            "SELECT id, scope, owner_id, effect, action, resource, origin, created_at FROM permission_rules WHERE scope = 'global' OR (scope = 'project' AND owner_id = ?1) OR (scope = 'session' AND owner_id = ?2) ORDER BY CASE scope WHEN 'global' THEN 0 WHEN 'project' THEN 1 ELSE 2 END, position, created_at, id",
        )?;
        let rows = statement.query_map(params![project.as_str(), session.as_str()], row_to_rule)?;
        rows.collect::<Result<Vec<_>, _>>().map_err(Into::into)
    }

    /// Returns `true` when a rule was deleted.
    pub fn delete(&self, id: &RuleId) -> Result<bool, StoreError> {
        Ok(self.conn.execute("DELETE FROM permission_rules WHERE id = ?1", [id.as_str()])? > 0)
    }
}

const SELECT_RULE: &str =
    "SELECT id, scope, owner_id, effect, action, resource, origin, created_at FROM permission_rules WHERE id = ?1";

fn scope_name(scope: RuleScope) -> &'static str {
    match scope {
        RuleScope::Global => "global",
        RuleScope::Project => "project",
        RuleScope::Session => "session",
    }
}

fn effect_name(effect: Effect) -> &'static str {
    match effect {
        Effect::Allow => "allow",
        Effect::Ask => "ask",
        Effect::Deny => "deny",
    }
}

fn parse<T: serde::de::DeserializeOwned>(value: String, column: usize) -> rusqlite::Result<T> {
    serde_json::from_value(serde_json::Value::String(value)).map_err(|error| {
        rusqlite::Error::FromSqlConversionFailure(column, rusqlite::types::Type::Text, Box::new(error))
    })
}

fn row_to_rule(row: &rusqlite::Row<'_>) -> rusqlite::Result<PermissionRule> {
    Ok(PermissionRule {
        id: RuleId::new(row.get::<_, String>(0)?),
        scope: parse(row.get(1)?, 1)?,
        owner_id: row.get(2)?,
        effect: parse(row.get(3)?, 3)?,
        action: row.get(4)?,
        resource: row.get(5)?,
        origin: row.get(6)?,
        created_at: row.get(7)?,
    })
}
