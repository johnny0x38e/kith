//! Repositories for the tenancy model. **Every method that touches user-visible data takes a
//! `&Principal`** and scopes its SQL by `workspace_id` (+ `user_id` for private rows), so a missing
//! tenant filter shows up as a missing argument at the call site (docs §13). Authorization decisions
//! come from [`kith_protocol::authz`]; the schema's composite foreign keys / CHECKs / triggers are
//! the second line of defence.

use crate::{Store, StoreError, layout::DataLayout};
use kith_protocol::audit::{AuditDecision, ToolCallRecord, ToolCallStatus, events};
use kith_protocol::authz::{Action, authorize};
use kith_protocol::event::{ResolvedBy, Usage};
use kith_protocol::ids::{ProfileId, SessionId, ToolCallId, UserId, WorkspaceId};
use kith_protocol::locale::{LocaleSources, normalize_locale, resolve_content_locale, resolve_ui_locale};
use kith_protocol::memory::{MemoryProvenance, MemoryRecord, MemoryScope, MemorySource, MemoryStatus};
use kith_protocol::model::{Principal, Profile, Role, User, Workspace, WorkspaceKind, WorkspaceSettings};
use kith_protocol::permission::{Effect, PermissionMode, Risk};
use kith_protocol::profile::{ProfileConfig, ProfileTemplate};
use kith_protocol::schedule::{Schedule, ScheduledTask};
use rusqlite::{OptionalExtension, Row, params};
use serde_json::json;

type Result<T> = std::result::Result<T, StoreError>;

fn effect_str(e: Effect) -> &'static str {
    match e {
        Effect::Allow => "allow",
        Effect::Ask => "ask",
        Effect::Deny => "deny",
    }
}

fn role_str(r: Role) -> &'static str {
    match r {
        Role::Admin => "admin",
        Role::Member => "member",
    }
}

fn parse_role(s: &str) -> Role {
    if s == "admin" { Role::Admin } else { Role::Member }
}

fn json_enum<T: serde::Serialize>(v: &T) -> String {
    serde_json::to_value(v).ok().and_then(|v| v.as_str().map(str::to_owned)).unwrap_or_default()
}

fn from_json_enum<T: serde::de::DeserializeOwned>(s: &str) -> Result<T> {
    serde_json::from_value(serde_json::Value::String(s.to_string()))
        .map_err(|e| StoreError::Invalid(format!("bad stored enum {s:?}: {e}")))
}

/// Only shipped locales may be stored (normalised form).
fn checked_locale(tag: &str) -> Result<&'static str> {
    normalize_locale(tag).ok_or_else(|| {
        StoreError::Invalid(format!(
            "unsupported locale {tag:?} (supported: {:?})",
            kith_protocol::locale::SUPPORTED_LOCALES
        ))
    })
}

pub fn parse_profile_config(text: &str) -> Result<ProfileConfig> {
    let cfg: ProfileConfig = toml::from_str(text).map_err(|e| StoreError::Invalid(format!("config.toml: {e}")))?;
    if let Some(l) = &cfg.locale {
        checked_locale(l)?;
    }
    Ok(cfg)
}

pub fn render_profile_config(cfg: &ProfileConfig) -> Result<String> {
    if let Some(l) = &cfg.locale {
        checked_locale(l)?;
    }
    toml::to_string_pretty(cfg).map_err(|e| StoreError::Invalid(format!("config.toml: {e}")))
}

/// `(id, workspace_id, user_id, name, template_id, locked, config_toml, config_version)`.
type ProfileRow = (String, String, String, String, Option<String>, bool, String, u32);
/// `(event, actor_user_id, target_type, target_id)`.
type AuditEventRow = (String, Option<String>, String, Option<String>);

impl Store {
    // ---- audit helper ---------------------------------------------------------------------------

    #[expect(clippy::too_many_arguments)]
    fn audit(
        &self,
        p: Option<&Principal>,
        ws: &WorkspaceId,
        event: &str,
        target_type: &str,
        target_id: &str,
        detail: serde_json::Value,
        now: i64,
    ) -> Result<()> {
        self.conn.execute(
            "INSERT INTO audit_log(workspace_id, actor_user_id, actor_profile_id, event, target_type, target_id, detail_json, created_at) VALUES (?1,?2,?3,?4,?5,?6,?7,?8)",
            params![ws.as_str(), p.map(|p| p.user_id.as_str()), p.map(|p| p.profile_id.as_str()), event, target_type, target_id, detail.to_string(), now],
        )?;
        Ok(())
    }

    // ---- workspace / users ----------------------------------------------------------------------

    /// First-run setup (no principal exists yet): create the workspace and its first admin.
    /// Callers should pass [`WorkspaceKind::DEFAULT`] (`personal`) unless the user picked another kind.
    #[expect(clippy::too_many_arguments)]
    pub fn create_workspace_with_admin(
        &self,
        id: &WorkspaceId,
        kind: WorkspaceKind,
        name: &str,
        default_locale: &str,
        admin_id: &UserId,
        admin_name: &str,
        now: i64,
    ) -> Result<(Workspace, User)> {
        let mut settings = WorkspaceSettings::defaults_for(kind);
        settings.default_locale = checked_locale(default_locale)?.to_string();
        let tx = self.conn.unchecked_transaction()?;
        tx.execute(
            "INSERT INTO workspaces(id, kind, name, settings_json, created_at) VALUES (?1,?2,?3,?4,?5)",
            params![
                id.as_str(),
                json_enum(&kind),
                name,
                serde_json::to_string(&settings).map_err(|e| StoreError::Invalid(e.to_string()))?,
                now
            ],
        )?;
        tx.execute(
            "INSERT INTO users(id, workspace_id, display_name, role, created_at) VALUES (?1,?2,?3,'admin',?4)",
            params![admin_id.as_str(), id.as_str(), admin_name, now],
        )?;
        tx.commit()?;
        let ws = Workspace { id: id.clone(), kind, name: name.into(), settings };
        let user = User {
            id: admin_id.clone(),
            workspace_id: id.clone(),
            display_name: admin_name.into(),
            role: Role::Admin,
            locale: None,
            disabled_at: None,
        };
        Ok((ws, user))
    }

    /// Bootstrap the default local `personal` workspace, admin user, and `daily_assistant` profile
    /// on first run, or return the existing active admin [`Principal`] if already initialized.
    pub fn ensure_personal_principal(&self, now: i64) -> Result<Principal> {
        let existing: Option<(String, String, String)> = self
            .conn
            .query_row(
                "SELECT w.id, u.id, p.id
                 FROM workspaces w
                 JOIN users u ON u.workspace_id = w.id AND u.role = 'admin' AND u.disabled_at IS NULL
                 JOIN profiles p ON p.workspace_id = w.id AND p.user_id = u.id AND p.archived_at IS NULL
                 ORDER BY CASE WHEN p.id = 'default' THEN 0 ELSE 1 END, w.created_at, u.created_at, p.created_at
                 LIMIT 1",
                [],
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
            )
            .optional()?;
        if let Some((ws, uid, pid)) = existing {
            return self.principal(&WorkspaceId::new(ws), &UserId::new(uid), &ProfileId::new(pid));
        }

        let ws = WorkspaceId::new("default");
        let uid = UserId::new("local");
        let pid = ProfileId::new("default");
        self.create_workspace_with_admin(&ws, WorkspaceKind::Personal, "Personal", "en", &uid, "Local User", now)?;
        let boot = Principal {
            workspace_id: ws.clone(),
            user_id: uid.clone(),
            profile_id: ProfileId::new("boot"),
            role: Role::Admin,
        };
        let tpl = kith_protocol::profile::template_by_id(kith_protocol::profile::TEMPLATE_DAILY).ok_or_else(|| {
            StoreError::Invalid(format!("missing builtin template `{}`", kith_protocol::profile::TEMPLATE_DAILY))
        })?;
        self.create_profile(&boot, &uid, &pid, "Default", &tpl, now)?;
        self.principal(&ws, &uid, &pid)
    }

    pub fn get_workspace(&self, p: &Principal) -> Result<Workspace> {
        self.conn
            .query_row(
                "SELECT id, kind, name, settings_json FROM workspaces WHERE id = ?1",
                [p.workspace_id.as_str()],
                |r| {
                    Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?, r.get::<_, String>(2)?, r.get::<_, String>(3)?))
                },
            )
            .optional()?
            .map(|(id, kind, name, settings)| {
                Ok::<_, StoreError>(Workspace {
                    id: WorkspaceId::new(id),
                    kind: from_json_enum(&kind)?,
                    name,
                    settings: serde_json::from_str(&settings).map_err(|e| StoreError::Invalid(e.to_string()))?,
                })
            })
            .transpose()?
            .ok_or(StoreError::NotFound("workspace"))
    }

    pub fn update_workspace_settings(&self, p: &Principal, settings: &WorkspaceSettings, now: i64) -> Result<()> {
        authorize(p, &Action::ManageWorkspace)?;
        checked_locale(&settings.default_locale)?;
        let text = serde_json::to_string(settings).map_err(|e| StoreError::Invalid(e.to_string()))?;
        self.conn.execute(
            "UPDATE workspaces SET settings_json = ?2 WHERE id = ?1",
            params![p.workspace_id.as_str(), text],
        )?;
        self.audit(
            Some(p),
            &p.workspace_id,
            events::WORKSPACE_SETTINGS_UPDATE,
            "workspace",
            p.workspace_id.as_str(),
            json!({"settings": settings}),
            now,
        )
    }

    /// In-place kind change (currently only `personal → household`). Admin-only, no data migration,
    /// settings (including shared-memory confirmation) are left as they are. There is no downgrade
    /// and no skip to `team`.
    pub fn upgrade_workspace_kind(&self, p: &Principal, to: WorkspaceKind, now: i64) -> Result<Workspace> {
        authorize(p, &Action::UpgradeWorkspaceKind)?;
        let ws = self.get_workspace(p)?;
        if !ws.kind.can_upgrade_to(to) {
            return Err(StoreError::Invalid(format!(
                "cannot upgrade a {} workspace to {}",
                json_enum(&ws.kind),
                json_enum(&to)
            )));
        }
        self.conn.execute(
            "UPDATE workspaces SET kind = ?2 WHERE id = ?1",
            params![p.workspace_id.as_str(), json_enum(&to)],
        )?;
        self.audit(
            Some(p),
            &p.workspace_id,
            events::WORKSPACE_KIND_UPGRADE,
            "workspace",
            p.workspace_id.as_str(),
            json!({"from": ws.kind, "to": to}),
            now,
        )?;
        self.get_workspace(p)
    }

    pub fn create_user(&self, p: &Principal, id: &UserId, display_name: &str, role: Role, now: i64) -> Result<User> {
        authorize(p, &Action::ManageUsers)?;
        let kind = self.get_workspace(p)?.kind;
        if !kind.allows_multiple_users() {
            return Err(StoreError::Invalid("a personal workspace has exactly one user".into()));
        }
        if role == Role::Member && !kind.allows_member_role() {
            return Err(StoreError::Invalid("a personal workspace user must be an admin".into()));
        }
        self.conn.execute(
            "INSERT INTO users(id, workspace_id, display_name, role, created_at) VALUES (?1,?2,?3,?4,?5)",
            params![id.as_str(), p.workspace_id.as_str(), display_name, role_str(role), now],
        )?;
        self.audit(Some(p), &p.workspace_id, events::USER_CREATE, "user", id.as_str(), json!({"role": role}), now)?;
        Ok(User {
            id: id.clone(),
            workspace_id: p.workspace_id.clone(),
            display_name: display_name.into(),
            role,
            locale: None,
            disabled_at: None,
        })
    }

    pub fn set_user_role(&self, p: &Principal, user: &UserId, role: Role, now: i64) -> Result<()> {
        authorize(p, &Action::ManageUsers)?;
        let kind = self.get_workspace(p)?.kind;
        if role == Role::Member && !kind.allows_member_role() {
            return Err(StoreError::Invalid("a personal workspace user must be an admin".into()));
        }
        let n = self.conn.execute(
            "UPDATE users SET role = ?3 WHERE workspace_id = ?1 AND id = ?2",
            params![p.workspace_id.as_str(), user.as_str(), role_str(role)],
        )?;
        if n == 0 {
            return Err(StoreError::NotFound("user"));
        }
        self.audit(
            Some(p),
            &p.workspace_id,
            events::USER_ROLE_CHANGE,
            "user",
            user.as_str(),
            json!({"role": role}),
            now,
        )
    }

    /// Set (or clear with `None`) a user's preferred locale. The user themself or an admin.
    pub fn set_user_locale(&self, p: &Principal, user: &UserId, locale: Option<&str>, now: i64) -> Result<()> {
        authorize(p, &Action::EditUserPrefs { owner: user })?;
        let loc = locale.map(checked_locale).transpose()?;
        let n = self.conn.execute(
            "UPDATE users SET locale = ?3 WHERE workspace_id = ?1 AND id = ?2",
            params![p.workspace_id.as_str(), user.as_str(), loc],
        )?;
        if n == 0 {
            return Err(StoreError::NotFound("user"));
        }
        self.audit(
            Some(p),
            &p.workspace_id,
            events::USER_PREFS_UPDATE,
            "user",
            user.as_str(),
            json!({"locale": loc}),
            now,
        )
    }

    /// Resolve the (UI, content) locales for a request made by `p`. `requested` is an explicit
    /// per-request choice (`--lang`, `Accept-Language`). See `kith_protocol::locale`.
    pub fn resolve_locales(&self, p: &Principal, requested: Option<&str>) -> Result<(&'static str, &'static str)> {
        let ws = self.get_workspace(p)?;
        let user_locale: Option<String> = self.conn.query_row(
            "SELECT locale FROM users WHERE workspace_id = ?1 AND id = ?2",
            params![p.workspace_id.as_str(), p.user_id.as_str()],
            |r| r.get(0),
        )?;
        let profile = self.get_profile(p, &p.profile_id)?;
        let src = LocaleSources {
            requested,
            profile: profile.config.locale.as_deref(),
            user: user_locale.as_deref(),
            workspace: Some(ws.settings.default_locale.as_str()),
        };
        Ok((resolve_ui_locale(&src), resolve_content_locale(&src)))
    }

    pub fn disable_user(&self, p: &Principal, user: &UserId, now: i64) -> Result<()> {
        authorize(p, &Action::ManageUsers)?;
        let n = self.conn.execute(
            "UPDATE users SET disabled_at = ?3 WHERE workspace_id = ?1 AND id = ?2 AND disabled_at IS NULL",
            params![p.workspace_id.as_str(), user.as_str(), now],
        )?;
        if n == 0 {
            return Err(StoreError::NotFound("active user"));
        }
        self.audit(Some(p), &p.workspace_id, events::USER_DISABLE, "user", user.as_str(), json!({}), now)
    }

    pub fn list_users(&self, p: &Principal) -> Result<Vec<User>> {
        let mut st = self
            .conn
            .prepare("SELECT id, display_name, role, locale, disabled_at FROM users WHERE workspace_id = ?1 ORDER BY created_at, id")?;
        let rows = st.query_map([p.workspace_id.as_str()], |r| {
            Ok((
                r.get::<_, String>(0)?,
                r.get::<_, String>(1)?,
                r.get::<_, String>(2)?,
                r.get::<_, Option<String>>(3)?,
                r.get::<_, Option<i64>>(4)?,
            ))
        })?;
        rows.map(|r| {
            let (id, display_name, role, locale, disabled_at) = r?;
            Ok(User {
                id: UserId::new(id),
                workspace_id: p.workspace_id.clone(),
                display_name,
                role: parse_role(&role),
                locale,
                disabled_at,
            })
        })
        .collect()
    }

    /// Resolve an authenticated (workspace, user, profile) triple into a [`Principal`]. Fails unless the
    /// user is active in that workspace and the profile belongs to that user and is not archived.
    pub fn principal(&self, ws: &WorkspaceId, user: &UserId, profile: &ProfileId) -> Result<Principal> {
        let role: Option<String> = self
            .conn
            .query_row(
                "SELECT u.role FROM users u JOIN profiles p ON p.workspace_id = u.workspace_id AND p.user_id = u.id
                 WHERE u.workspace_id = ?1 AND u.id = ?2 AND p.id = ?3 AND u.disabled_at IS NULL AND p.archived_at IS NULL",
                params![ws.as_str(), user.as_str(), profile.as_str()],
                |r| r.get(0),
            )
            .optional()?;
        let role = role.ok_or(StoreError::NotFound("active user/profile"))?;
        Ok(Principal {
            workspace_id: ws.clone(),
            user_id: user.clone(),
            profile_id: profile.clone(),
            role: parse_role(&role),
        })
    }

    // ---- profiles -------------------------------------------------------------------------------

    fn profile_from_row(r: &Row<'_>) -> rusqlite::Result<ProfileRow> {
        Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?, r.get::<_, i64>(5)? != 0, r.get(6)?, r.get(7)?))
    }

    const PROFILE_COLS: &'static str =
        "id, workspace_id, user_id, name, template_id, locked, config_toml, config_version";

    fn build_profile(t: (String, String, String, String, Option<String>, bool, String, u32)) -> Result<Profile> {
        Ok(Profile {
            id: ProfileId::new(t.0),
            workspace_id: WorkspaceId::new(t.1),
            user_id: UserId::new(t.2),
            name: t.3,
            template_id: t.4,
            locked: t.5,
            config: parse_profile_config(&t.6)?,
            config_version: t.7,
        })
    }

    /// Create a profile for `owner` from a template (config copied, template rules materialised as
    /// profile-scope permission rules). Members create their own; admins may create for anyone.
    pub fn create_profile(
        &self,
        p: &Principal,
        owner: &UserId,
        id: &ProfileId,
        name: &str,
        template: &ProfileTemplate,
        now: i64,
    ) -> Result<Profile> {
        authorize(p, &Action::CreateProfile { owner })?;
        let cfg_text = render_profile_config(&template.config)?;
        let tx = self.conn.unchecked_transaction()?;
        tx.execute(
            "INSERT INTO profiles(id, workspace_id, user_id, name, template_id, locked, config_toml, config_version, created_at, updated_at) VALUES (?1,?2,?3,?4,?5,?6,?7,1,?8,?8)",
            params![id.as_str(), p.workspace_id.as_str(), owner.as_str(), name, template.id, template.locked as i64, cfg_text, now],
        )?;
        for (i, rule) in template.rules.iter().enumerate() {
            tx.execute(
                "INSERT INTO permission_rules(id, workspace_id, scope, owner_id, effect, action, resource, position, origin, created_by, created_at) VALUES (?1,?2,'profile',?3,?4,?5,?6,?7,'template',?8,?9)",
                params![format!("{}-tpl-{i}", id.as_str()), p.workspace_id.as_str(), id.as_str(), effect_str(rule.effect), rule.action, rule.resource, i as i64, p.user_id.as_str(), now],
            )?;
        }
        tx.commit()?;
        self.audit(
            Some(p),
            &p.workspace_id,
            events::PROFILE_CREATE,
            "profile",
            id.as_str(),
            json!({"owner": owner, "template": template.id}),
            now,
        )?;
        self.get_profile(p, id)
    }

    /// A profile is visible to its owner and (config only) to admins; anyone else gets `NotFound`.
    pub fn get_profile(&self, p: &Principal, id: &ProfileId) -> Result<Profile> {
        let row = self
            .conn
            .query_row(
                &format!("SELECT {} FROM profiles WHERE workspace_id = ?1 AND id = ?2", Self::PROFILE_COLS),
                params![p.workspace_id.as_str(), id.as_str()],
                Self::profile_from_row,
            )
            .optional()?
            .ok_or(StoreError::NotFound("profile"))?;
        let profile = Self::build_profile(row)?;
        if profile.user_id != p.user_id && !p.role.is_admin() {
            return Err(StoreError::NotFound("profile"));
        }
        Ok(profile)
    }

    pub fn list_profiles(&self, p: &Principal, owner: &UserId) -> Result<Vec<Profile>> {
        if *owner != p.user_id && !p.role.is_admin() {
            return Ok(vec![]);
        }
        let mut st = self.conn.prepare(&format!(
            "SELECT {} FROM profiles WHERE workspace_id = ?1 AND user_id = ?2 AND archived_at IS NULL ORDER BY created_at, id",
            Self::PROFILE_COLS
        ))?;
        let rows = st.query_map(params![p.workspace_id.as_str(), owner.as_str()], Self::profile_from_row)?;
        rows.map(|r| Self::build_profile(r?)).collect()
    }

    /// Replace a profile's config. Owner (unless locked) or admin. `expected_version` must match the
    /// stored `config_version` (optimistic concurrency); returns the updated profile.
    pub fn update_profile_config(
        &self,
        p: &Principal,
        id: &ProfileId,
        cfg: &ProfileConfig,
        expected_version: u32,
        now: i64,
    ) -> Result<Profile> {
        let cur = self.get_profile(p, id)?;
        authorize(p, &Action::EditProfile { owner: &cur.user_id, locked: cur.locked })?;
        let text = render_profile_config(cfg)?;
        let n = self.conn.execute(
            "UPDATE profiles SET config_toml = ?4, config_version = config_version + 1, updated_at = ?5 WHERE workspace_id = ?1 AND id = ?2 AND config_version = ?3",
            params![p.workspace_id.as_str(), id.as_str(), expected_version, text, now],
        )?;
        if n == 0 {
            return Err(StoreError::Conflict(format!(
                "profile {id} changed (expected config_version {expected_version})"
            )));
        }
        self.audit(
            Some(p),
            &p.workspace_id,
            events::PROFILE_CONFIG_UPDATE,
            "profile",
            id.as_str(),
            json!({"owner": cur.user_id, "from_version": expected_version}),
            now,
        )?;
        self.get_profile(p, id)
    }

    pub fn set_profile_locked(&self, p: &Principal, id: &ProfileId, locked: bool, now: i64) -> Result<()> {
        authorize(p, &Action::LockProfile)?;
        let n = self.conn.execute(
            "UPDATE profiles SET locked = ?3, updated_at = ?4 WHERE workspace_id = ?1 AND id = ?2",
            params![p.workspace_id.as_str(), id.as_str(), locked as i64, now],
        )?;
        if n == 0 {
            return Err(StoreError::NotFound("profile"));
        }
        self.audit(
            Some(p),
            &p.workspace_id,
            events::PROFILE_LOCK,
            "profile",
            id.as_str(),
            json!({"locked": locked}),
            now,
        )
    }

    /// Write the profile's `config.toml` mirror from the database (DB is the source of truth).
    pub fn export_profile_config(
        &self,
        layout: &DataLayout,
        p: &Principal,
        id: &ProfileId,
    ) -> Result<std::path::PathBuf> {
        let prof = self.get_profile(p, id)?;
        let text = render_profile_config(&prof.config)?;
        Ok(layout.write_profile_config(&prof.user_id, &prof.id, &text)?)
    }

    /// Import a hand-edited `config.toml` back into the database (validated; same authorization and
    /// lock rules as any other config edit; bumps `config_version`).
    pub fn import_profile_config(
        &self,
        layout: &DataLayout,
        p: &Principal,
        id: &ProfileId,
        now: i64,
    ) -> Result<Profile> {
        let cur = self.get_profile(p, id)?;
        let text = layout.read_profile_config(&cur.user_id, &cur.id)?;
        let cfg = parse_profile_config(&text)?;
        self.update_profile_config(p, id, &cfg, cur.config_version, now)
    }

    // ---- memory ---------------------------------------------------------------------------------

    const MEM_COLS: &'static str = "m.id, m.workspace_id, m.scope, m.user_id, m.profile_id, m.content, m.tags, m.source, m.status, m.created_by_user_id, m.created_by_profile_id, m.source_session_id, m.source_entry_id, m.source_note, m.confirmed_by_user_id, m.confirmed_at, m.created_at";

    fn memory_from_row(r: &Row<'_>) -> Result<MemoryRecord> {
        let get = |i: usize| -> rusqlite::Result<Option<String>> { r.get(i) };
        let s = |i: usize| -> Result<String> { Ok(r.get::<_, String>(i)?) };
        Ok(MemoryRecord {
            id: s(0)?,
            workspace_id: WorkspaceId::new(s(1)?),
            scope: from_json_enum(&s(2)?)?,
            user_id: get(3)?.map(UserId::new),
            profile_id: get(4)?.map(ProfileId::new),
            content: s(5)?,
            tags: serde_json::from_str(&s(6)?).unwrap_or_default(),
            source: from_json_enum(&s(7)?)?,
            status: from_json_enum(&s(8)?)?,
            provenance: MemoryProvenance {
                created_by_user: UserId::new(s(9)?),
                created_by_profile: ProfileId::new(s(10)?),
                session_id: get(11)?.map(SessionId::new),
                entry_id: get(12)?,
                note: get(13)?,
            },
            confirmed_by: get(14)?.map(UserId::new),
            confirmed_at: r.get(15)?,
            created_at: r.get(16)?,
        })
    }

    fn get_memory(&self, ws: &WorkspaceId, id: &str) -> Result<MemoryRecord> {
        self.conn
            .query_row(
                &format!("SELECT {} FROM memories m WHERE m.workspace_id = ?1 AND m.id = ?2", Self::MEM_COLS),
                params![ws.as_str(), id],
                |r| Ok(Self::memory_from_row(r)),
            )
            .optional()?
            .ok_or(StoreError::NotFound("memory"))?
    }

    /// Add a memory in the caller's name (`provenance` is filled from the principal; the caller adds the
    /// session/entry/note it came from).
    ///
    /// * `workspace` scope: **always** `pending_review` - it needs an explicit confirmation
    ///   ([`confirm_memory`](Self::confirm_memory)), even when the user typed it.
    /// * `user` / `profile` scope: active immediately when the user wrote it themselves
    ///   (`MemorySource::User`) or the profile has `memory.auto_adopt`; otherwise `pending_review`.
    #[expect(clippy::too_many_arguments)]
    pub fn add_memory(
        &self,
        p: &Principal,
        id: &str,
        scope: MemoryScope,
        content: &str,
        tags: &[String],
        source: MemorySource,
        session: Option<&SessionId>,
        entry: Option<&str>,
        note: Option<&str>,
        now: i64,
    ) -> Result<MemoryRecord> {
        if scope == MemoryScope::Workspace {
            authorize(p, &Action::ProposeWorkspaceMemory)?;
        }
        let auto_adopt = self.get_profile(p, &p.profile_id)?.config.memory.auto_adopt;
        let status = match scope {
            MemoryScope::Workspace => MemoryStatus::PendingReview,
            _ if source == MemorySource::User || auto_adopt => MemoryStatus::Active,
            _ => MemoryStatus::PendingReview,
        };
        let (user_id, profile_id) = match scope {
            MemoryScope::Workspace => (None, None),
            MemoryScope::User => (Some(p.user_id.as_str()), None),
            MemoryScope::Profile => (Some(p.user_id.as_str()), Some(p.profile_id.as_str())),
        };
        self.conn.execute(
            "INSERT INTO memories(id, workspace_id, scope, user_id, profile_id, content, tags, source, status, created_by_user_id, created_by_profile_id, source_session_id, source_entry_id, source_note, created_at, updated_at)
             VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11,?12,?13,?14,?15,?15)",
            params![
                id, p.workspace_id.as_str(), json_enum(&scope), user_id, profile_id, content, serde_json::to_string(tags).unwrap_or_else(|_| "[]".into()),
                json_enum(&source), json_enum(&status), p.user_id.as_str(), p.profile_id.as_str(), session.map(|s| s.as_str()), entry, note, now
            ],
        )?;
        self.get_memory(&p.workspace_id, id)
    }

    /// Confirm a pending memory. Workspace layer: per workspace policy (author, or admin-only for teams).
    /// Private layers: only the owner.
    pub fn confirm_memory(&self, p: &Principal, id: &str, now: i64) -> Result<MemoryRecord> {
        let m = self.get_memory(&p.workspace_id, id)?;
        match m.scope {
            MemoryScope::Workspace => {
                let policy = self.get_workspace(p)?.settings.shared_memory_confirmation;
                authorize(p, &Action::ConfirmWorkspaceMemory { proposer: &m.provenance.created_by_user, policy })?;
            }
            _ => {
                let owner = m.user_id.as_ref().ok_or(StoreError::NotFound("memory"))?;
                if authorize(p, &Action::ReadUserData { owner }).is_err() {
                    return Err(StoreError::NotFound("memory")); // do not reveal other users' private memory
                }
            }
        }
        if m.status != MemoryStatus::PendingReview {
            return Err(StoreError::Conflict("memory is not pending review".into()));
        }
        self.conn.execute(
            "UPDATE memories SET status = 'active', confirmed_by_user_id = ?3, confirmed_at = ?4, updated_at = ?4 WHERE workspace_id = ?1 AND id = ?2",
            params![p.workspace_id.as_str(), id, p.user_id.as_str(), now],
        )?;
        if m.scope == MemoryScope::Workspace {
            self.audit(
                Some(p),
                &p.workspace_id,
                events::WORKSPACE_MEMORY_CONFIRM,
                "memory",
                id,
                json!({"proposed_by": m.provenance.created_by_user}),
                now,
            )?;
        }
        self.get_memory(&p.workspace_id, id)
    }

    /// Pending proposals the caller can act on: their own private ones plus shared ones they may confirm.
    pub fn list_pending_memories(&self, p: &Principal) -> Result<Vec<MemoryRecord>> {
        let policy = self.get_workspace(p)?.settings.shared_memory_confirmation;
        let sql = format!(
            "SELECT {} FROM memories m WHERE m.workspace_id = ?1 AND m.status = 'pending_review'
             AND ((m.scope <> 'workspace' AND m.user_id = ?2) OR (m.scope = 'workspace'))
             ORDER BY m.created_at, m.id",
            Self::MEM_COLS
        );
        let mut st = self.conn.prepare(&sql)?;
        let mut rows = st.query(params![p.workspace_id.as_str(), p.user_id.as_str()])?;
        let mut out = Vec::new();
        while let Some(r) = rows.next()? {
            let m = Self::memory_from_row(r)?;
            if m.scope != MemoryScope::Workspace
                || authorize(p, &Action::ConfirmWorkspaceMemory { proposer: &m.provenance.created_by_user, policy })
                    .is_ok()
            {
                out.push(m);
            }
        }
        Ok(out)
    }

    /// On-demand retrieval for the caller's profile: only `active` rows, only layers the caller may see
    /// (own profile + own user layer + shared layer, honouring `memory.use_*` switches), narrowest scope
    /// first. Queries shorter than 3 characters match nothing (trigram index).
    pub fn search_memories(&self, p: &Principal, query: &str, limit: Option<usize>) -> Result<Vec<MemoryRecord>> {
        let prof = self.get_profile(p, &p.profile_id)?;
        let limit = limit.unwrap_or(prof.config.memory.recall_limit as usize).max(1);
        // FTS5 `trigram` needs >= 3 characters; shorter queries (common in Chinese: "密码") use LIKE.
        let short = query.chars().count() < 3;
        let (pattern, source, matcher, order) = if short {
            let escaped = query.replace('\\', "\\\\").replace('%', "\\%").replace('_', "\\_");
            (
                format!("%{escaped}%"),
                "memories m",
                "(m.content LIKE ?1 ESCAPE '\\' OR m.tags LIKE ?1 ESCAPE '\\')",
                "m.updated_at DESC",
            )
        } else {
            (
                format!("\"{}\"", query.replace('"', "\"\"")),
                "memories_fts f JOIN memories m ON m.rowid = f.rowid",
                "memories_fts MATCH ?1",
                "f.rank",
            )
        };
        let sql = format!(
            "SELECT {} FROM {source}
             WHERE {matcher} AND m.workspace_id = ?2 AND m.status = 'active'
               AND ((m.scope = 'workspace' AND ?5) OR (m.scope = 'user' AND m.user_id = ?3 AND ?6) OR (m.scope = 'profile' AND m.user_id = ?3 AND m.profile_id = ?4))
             ORDER BY {order} LIMIT ?7",
            Self::MEM_COLS
        );
        let mut st = self.conn.prepare(&sql)?;
        let mut rows = st.query(params![
            pattern,
            p.workspace_id.as_str(),
            p.user_id.as_str(),
            p.profile_id.as_str(),
            prof.config.memory.use_workspace_memory,
            prof.config.memory.use_user_memory,
            limit as i64
        ])?;
        let mut out = Vec::new();
        while let Some(r) = rows.next()? {
            out.push(Self::memory_from_row(r)?);
        }
        out.sort_by_key(|m| std::cmp::Reverse(m.scope)); // Profile > User > Workspace (stable: keeps rank order inside a scope)
        Ok(out)
    }

    /// List memories visible to `p`, ordered narrowest scope first (`Profile > User > Workspace`) and
    /// newest first within each scope.
    pub fn list_memories(
        &self,
        p: &Principal,
        scope: Option<MemoryScope>,
        include_pending: bool,
        limit: usize,
    ) -> Result<Vec<MemoryRecord>> {
        let prof = self.get_profile(p, &p.profile_id)?;
        let limit = limit.max(1);
        let allow_ws = match scope {
            Some(MemoryScope::Workspace) => true,
            Some(_) => false,
            None => prof.config.memory.use_workspace_memory,
        };
        let allow_user = match scope {
            Some(MemoryScope::User) => true,
            Some(_) => false,
            None => prof.config.memory.use_user_memory,
        };
        let allow_profile = matches!(scope, None | Some(MemoryScope::Profile));
        let status_clause =
            if include_pending { "m.status IN ('active', 'pending_review')" } else { "m.status = 'active'" };

        let sql = format!(
            "SELECT {} FROM memories m
             WHERE m.workspace_id = ?1 AND {status_clause}
               AND ((m.scope = 'workspace' AND ?4)
                 OR (m.scope = 'user' AND m.user_id = ?2 AND ?5)
                 OR (m.scope = 'profile' AND m.user_id = ?2 AND m.profile_id = ?3 AND ?6))
             ORDER BY CASE m.scope WHEN 'profile' THEN 0 WHEN 'user' THEN 1 ELSE 2 END,
                      m.updated_at DESC, m.id DESC
             LIMIT ?7",
            Self::MEM_COLS
        );
        let mut st = self.conn.prepare(&sql)?;
        let mut rows = st.query(params![
            p.workspace_id.as_str(),
            p.user_id.as_str(),
            p.profile_id.as_str(),
            allow_ws,
            allow_user,
            allow_profile,
            limit as i64
        ])?;
        let mut out = Vec::new();
        while let Some(r) = rows.next()? {
            out.push(Self::memory_from_row(r)?);
        }
        Ok(out)
    }

    /// List all non-archived memories (`active` and `pending_review`) in one exact scope owned by `p`
    /// (or the workspace layer), in stable creation order for Markdown mirroring.
    pub fn list_scope_memories(&self, p: &Principal, scope: MemoryScope) -> Result<Vec<MemoryRecord>> {
        let sql = match scope {
            MemoryScope::Workspace => format!(
                "SELECT {} FROM memories m
                 WHERE m.workspace_id = ?1 AND m.scope = 'workspace' AND m.status IN ('active', 'pending_review')
                 ORDER BY m.created_at ASC, m.id ASC",
                Self::MEM_COLS
            ),
            MemoryScope::User => format!(
                "SELECT {} FROM memories m
                 WHERE m.workspace_id = ?1 AND m.scope = 'user' AND m.user_id = ?2 AND m.status IN ('active', 'pending_review')
                 ORDER BY m.created_at ASC, m.id ASC",
                Self::MEM_COLS
            ),
            MemoryScope::Profile => format!(
                "SELECT {} FROM memories m
                 WHERE m.workspace_id = ?1 AND m.scope = 'profile' AND m.user_id = ?2 AND m.profile_id = ?3 AND m.status IN ('active', 'pending_review')
                 ORDER BY m.created_at ASC, m.id ASC",
                Self::MEM_COLS
            ),
        };
        let mut st = self.conn.prepare(&sql)?;
        let mut out = Vec::new();
        match scope {
            MemoryScope::Workspace => {
                let mut rows = st.query(params![p.workspace_id.as_str()])?;
                while let Some(r) = rows.next()? {
                    out.push(Self::memory_from_row(r)?);
                }
            }
            MemoryScope::User => {
                let mut rows = st.query(params![p.workspace_id.as_str(), p.user_id.as_str()])?;
                while let Some(r) = rows.next()? {
                    out.push(Self::memory_from_row(r)?);
                }
            }
            MemoryScope::Profile => {
                let mut rows = st.query(params![p.workspace_id.as_str(), p.user_id.as_str(), p.profile_id.as_str()])?;
                while let Some(r) = rows.next()? {
                    out.push(Self::memory_from_row(r)?);
                }
            }
        }
        Ok(out)
    }

    /// Edit a memory's content and optionally replace its tags.
    ///
    /// Users can always edit their own `profile` and `user` memories. Shared `workspace` memories
    /// follow the workspace confirmation policy and record an audit event.
    pub fn update_memory(
        &self,
        p: &Principal,
        id: &str,
        content: &str,
        tags: Option<&[String]>,
        now: i64,
    ) -> Result<MemoryRecord> {
        let m = self.get_memory(&p.workspace_id, id)?;
        match m.scope {
            MemoryScope::Workspace => {
                let policy = self.get_workspace(p)?.settings.shared_memory_confirmation;
                authorize(p, &Action::ConfirmWorkspaceMemory { proposer: &m.provenance.created_by_user, policy })?;
            }
            MemoryScope::User | MemoryScope::Profile => {
                let owner = m.user_id.as_ref().ok_or(StoreError::NotFound("memory"))?;
                if authorize(p, &Action::ReadUserData { owner }).is_err() {
                    return Err(StoreError::NotFound("memory"));
                }
            }
        }
        if m.status == MemoryStatus::Archived {
            return Err(StoreError::Conflict("cannot edit an archived memory".into()));
        }
        let next_tags = tags.map(|t| serde_json::to_string(t).unwrap_or_else(|_| "[]".into()));
        if let Some(tags_json) = next_tags {
            self.conn.execute(
                "UPDATE memories SET content = ?3, tags = ?4, updated_at = ?5 WHERE workspace_id = ?1 AND id = ?2",
                params![p.workspace_id.as_str(), id, content, tags_json, now],
            )?;
        } else {
            self.conn.execute(
                "UPDATE memories SET content = ?3, updated_at = ?4 WHERE workspace_id = ?1 AND id = ?2",
                params![p.workspace_id.as_str(), id, content, now],
            )?;
        }
        if m.scope == MemoryScope::Workspace {
            self.audit(
                Some(p),
                &p.workspace_id,
                events::WORKSPACE_MEMORY_UPDATE,
                "memory",
                id,
                json!({"edited_by": p.user_id}),
                now,
            )?;
        }
        self.get_memory(&p.workspace_id, id)
    }

    /// Archive (soft-delete) a memory. Private layers: owner only. Workspace layer: per confirmation policy.
    pub fn archive_memory(&self, p: &Principal, id: &str, now: i64) -> Result<MemoryRecord> {
        let m = self.get_memory(&p.workspace_id, id)?;
        match m.scope {
            MemoryScope::Workspace => {
                let policy = self.get_workspace(p)?.settings.shared_memory_confirmation;
                authorize(p, &Action::ConfirmWorkspaceMemory { proposer: &m.provenance.created_by_user, policy })?;
            }
            MemoryScope::User | MemoryScope::Profile => {
                let owner = m.user_id.as_ref().ok_or(StoreError::NotFound("memory"))?;
                if authorize(p, &Action::ReadUserData { owner }).is_err() {
                    return Err(StoreError::NotFound("memory"));
                }
            }
        }
        self.conn.execute(
            "UPDATE memories SET status = 'archived', updated_at = ?3 WHERE workspace_id = ?1 AND id = ?2",
            params![p.workspace_id.as_str(), id, now],
        )?;
        if m.scope == MemoryScope::Workspace {
            self.audit(
                Some(p),
                &p.workspace_id,
                events::WORKSPACE_MEMORY_ARCHIVE,
                "memory",
                id,
                json!({"archived_by": p.user_id}),
                now,
            )?;
        }
        self.get_memory(&p.workspace_id, id)
    }

    // ---- scheduled tasks (admin-only writes) ----------------------------------------------------

    fn profile_owner(&self, ws: &WorkspaceId, profile: &ProfileId) -> Result<UserId> {
        self.conn
            .query_row(
                "SELECT user_id FROM profiles WHERE workspace_id = ?1 AND id = ?2 AND archived_at IS NULL",
                params![ws.as_str(), profile.as_str()],
                |r| r.get::<_, String>(0),
            )
            .optional()?
            .map(UserId::new)
            .ok_or(StoreError::NotFound("profile"))
    }

    #[expect(clippy::too_many_arguments)]
    pub fn create_scheduled_task(
        &self,
        p: &Principal,
        id: &str,
        profile: &ProfileId,
        name: &str,
        prompt: &str,
        schedule: &Schedule,
        permission_mode: PermissionMode,
        next_run_at: Option<i64>,
        now: i64,
    ) -> Result<ScheduledTask> {
        let owner = self.profile_owner(&p.workspace_id, profile)?;
        authorize(p, &Action::WriteScheduledTask { owner: &owner })?;
        self.conn.execute(
            "INSERT INTO scheduled_tasks(id, workspace_id, user_id, profile_id, name, prompt, schedule_json, permission_mode, updated_by, next_run_at, created_at, updated_at) VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11,?11)",
            params![id, p.workspace_id.as_str(), owner.as_str(), profile.as_str(), name, prompt, serde_json::to_string(schedule).map_err(|e| StoreError::Invalid(e.to_string()))?, json_enum(&permission_mode), p.user_id.as_str(), next_run_at, now],
        )?;
        self.audit(
            Some(p),
            &p.workspace_id,
            events::SCHEDULED_TASK_CREATE,
            "scheduled_task",
            id,
            json!({"profile": profile, "owner": owner, "name": name}),
            now,
        )?;
        self.get_scheduled_task(p, id)
    }

    const TASK_COLS: &'static str = "id, user_id, profile_id, name, prompt, schedule_json, enabled, permission_mode, updated_by, next_run_at, last_run_at";

    fn task_from_row(ws: &WorkspaceId, r: &Row<'_>) -> Result<ScheduledTask> {
        Ok(ScheduledTask {
            id: r.get(0)?,
            workspace_id: ws.clone(),
            user_id: UserId::new(r.get::<_, String>(1)?),
            profile_id: ProfileId::new(r.get::<_, String>(2)?),
            name: r.get(3)?,
            prompt: r.get(4)?,
            schedule: serde_json::from_str(&r.get::<_, String>(5)?).map_err(|e| StoreError::Invalid(e.to_string()))?,
            enabled: r.get::<_, i64>(6)? != 0,
            permission_mode: from_json_enum(&r.get::<_, String>(7)?)?,
            updated_by: UserId::new(r.get::<_, String>(8)?),
            next_run_at: r.get(9)?,
            last_run_at: r.get(10)?,
        })
    }

    /// Visible to the owning user and to admins.
    pub fn get_scheduled_task(&self, p: &Principal, id: &str) -> Result<ScheduledTask> {
        let sql = format!("SELECT {} FROM scheduled_tasks WHERE workspace_id = ?1 AND id = ?2", Self::TASK_COLS);
        let t = self
            .conn
            .query_row(&sql, params![p.workspace_id.as_str(), id], |r| Ok(Self::task_from_row(&p.workspace_id, r)))
            .optional()?
            .ok_or(StoreError::NotFound("scheduled task"))??;
        if authorize(p, &Action::ReadScheduledTask { owner: &t.user_id }).is_err() {
            return Err(StoreError::NotFound("scheduled task"));
        }
        Ok(t)
    }

    pub fn list_scheduled_tasks(&self, p: &Principal) -> Result<Vec<ScheduledTask>> {
        let sql = format!(
            "SELECT {} FROM scheduled_tasks WHERE workspace_id = ?1 AND (?3 OR user_id = ?2) ORDER BY created_at, id",
            Self::TASK_COLS
        );
        let mut st = self.conn.prepare(&sql)?;
        let mut rows = st.query(params![p.workspace_id.as_str(), p.user_id.as_str(), p.role.is_admin()])?;
        let mut out = Vec::new();
        while let Some(r) = rows.next()? {
            out.push(Self::task_from_row(&p.workspace_id, r)?);
        }
        Ok(out)
    }

    #[expect(clippy::too_many_arguments)]
    pub fn update_scheduled_task(
        &self,
        p: &Principal,
        id: &str,
        prompt: &str,
        schedule: &Schedule,
        enabled: bool,
        next_run_at: Option<i64>,
        now: i64,
    ) -> Result<ScheduledTask> {
        let cur = self.get_scheduled_task(p, id)?;
        authorize(p, &Action::WriteScheduledTask { owner: &cur.user_id })?;
        self.conn.execute(
            "UPDATE scheduled_tasks SET prompt = ?3, schedule_json = ?4, enabled = ?5, next_run_at = ?6, updated_by = ?7, updated_at = ?8 WHERE workspace_id = ?1 AND id = ?2",
            params![p.workspace_id.as_str(), id, prompt, serde_json::to_string(schedule).map_err(|e| StoreError::Invalid(e.to_string()))?, enabled as i64, next_run_at, p.user_id.as_str(), now],
        )?;
        self.audit(
            Some(p),
            &p.workspace_id,
            events::SCHEDULED_TASK_UPDATE,
            "scheduled_task",
            id,
            json!({"enabled": enabled}),
            now,
        )?;
        self.get_scheduled_task(p, id)
    }

    pub fn delete_scheduled_task(&self, p: &Principal, id: &str, now: i64) -> Result<()> {
        let cur = self.get_scheduled_task(p, id)?;
        authorize(p, &Action::WriteScheduledTask { owner: &cur.user_id })?;
        self.conn.execute(
            "DELETE FROM scheduled_tasks WHERE workspace_id = ?1 AND id = ?2",
            params![p.workspace_id.as_str(), id],
        )?;
        self.audit(
            Some(p),
            &p.workspace_id,
            events::SCHEDULED_TASK_DELETE,
            "scheduled_task",
            id,
            json!({"owner": cur.user_id, "name": cur.name}),
            now,
        )
    }

    // ---- tool-call audit ------------------------------------------------------------------------

    /// Record that a tool call is about to run (or was denied). The record's identity must equal the
    /// principal's, and if the session exists it must belong to that user+profile.
    pub fn begin_tool_call(&self, p: &Principal, rec: &ToolCallRecord) -> Result<()> {
        if rec.workspace_id != p.workspace_id || rec.user_id != p.user_id || rec.profile_id != p.profile_id {
            return Err(StoreError::Invalid("tool call record does not match the calling principal".into()));
        }
        let owner: Option<(String, String)> = self
            .conn
            .query_row(
                "SELECT user_id, profile_id FROM sessions WHERE workspace_id = ?1 AND id = ?2",
                params![p.workspace_id.as_str(), rec.session_id.as_str()],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .optional()?;
        if let Some((u, pr)) = owner
            && (u != p.user_id.as_str() || pr != p.profile_id.as_str())
        {
            return Err(StoreError::Invalid("session belongs to another user/profile".into()));
        }
        self.conn.execute(
            "INSERT INTO tool_calls(id, workspace_id, user_id, profile_id, session_id, subagent, tool_call_id, tool, action, resource, risk, summary, decision, decided_by, started_at)
             VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11,?12,?13,?14,?15)",
            params![
                rec.id, rec.workspace_id.as_str(), rec.user_id.as_str(), rec.profile_id.as_str(), rec.session_id.as_str(), rec.subagent, rec.tool_call_id.as_str(), rec.tool,
                rec.action, rec.resource, risk_str(rec.risk), rec.summary, json_enum(&rec.decision), json_enum(&rec.decided_by), rec.started_at
            ],
        )?;
        Ok(())
    }

    /// Complete a started record exactly once (the schema forbids a second completion).
    pub fn finish_tool_call(
        &self,
        p: &Principal,
        id: &str,
        status: ToolCallStatus,
        output_summary: &str,
        now: i64,
    ) -> Result<()> {
        if !status.is_final() {
            return Err(StoreError::Invalid("status must be final".into()));
        }
        let out: String = output_summary.chars().take(500).collect();
        let n = self.conn.execute(
            "UPDATE tool_calls SET status = ?4, finished_at = ?5, output_summary = ?6 WHERE workspace_id = ?1 AND user_id = ?2 AND id = ?3",
            params![p.workspace_id.as_str(), p.user_id.as_str(), id, json_enum(&status), now, out],
        )?;
        if n == 0 {
            return Err(StoreError::NotFound("tool call"));
        }
        Ok(())
    }

    /// Startup reconciliation: calls left `started` by a crash become `abandoned`.
    pub fn reconcile_abandoned_tool_calls(&self, now: i64) -> Result<usize> {
        Ok(self
            .conn
            .execute("UPDATE tool_calls SET status = 'abandoned', finished_at = ?1 WHERE status = 'started'", [now])?)
    }

    /// Newest first. Members see their own calls; admins may pass `subject = None` for the whole workspace.
    pub fn list_tool_calls(
        &self,
        p: &Principal,
        subject: Option<&UserId>,
        limit: usize,
    ) -> Result<Vec<ToolCallRecord>> {
        authorize(p, &Action::ReadAudit { subject })?;
        let sql = "SELECT id, user_id, profile_id, session_id, subagent, tool_call_id, tool, action, resource, risk, summary, decision, decided_by, started_at, status, finished_at, output_summary
                   FROM tool_calls WHERE workspace_id = ?1 AND (?2 IS NULL OR user_id = ?2) ORDER BY seq DESC LIMIT ?3";
        let mut st = self.conn.prepare(sql)?;
        let mut rows = st.query(params![p.workspace_id.as_str(), subject.map(|u| u.as_str()), limit as i64])?;
        let mut out = Vec::new();
        while let Some(r) = rows.next()? {
            out.push(ToolCallRecord {
                id: r.get(0)?,
                workspace_id: p.workspace_id.clone(),
                user_id: UserId::new(r.get::<_, String>(1)?),
                profile_id: ProfileId::new(r.get::<_, String>(2)?),
                session_id: SessionId::new(r.get::<_, String>(3)?),
                subagent: r.get(4)?,
                tool_call_id: ToolCallId::new(r.get::<_, String>(5)?),
                tool: r.get(6)?,
                action: r.get(7)?,
                resource: r.get(8)?,
                risk: parse_risk(&r.get::<_, String>(9)?),
                summary: r.get(10)?,
                decision: from_json_enum::<AuditDecision>(&r.get::<_, String>(11)?)?,
                decided_by: from_json_enum::<ResolvedBy>(&r.get::<_, String>(12)?)?,
                started_at: r.get(13)?,
                status: from_json_enum(&r.get::<_, String>(14)?)?,
                finished_at: r.get(15)?,
                output_summary: r.get(16)?,
            });
        }
        Ok(out)
    }

    /// Admin-only: newest administrative events.
    pub fn list_audit_events(&self, p: &Principal, limit: usize) -> Result<Vec<AuditEventRow>> {
        authorize(p, &Action::ReadAudit { subject: None })?;
        let mut st = self.conn.prepare("SELECT event, actor_user_id, COALESCE(target_type,''), target_id FROM audit_log WHERE workspace_id = ?1 ORDER BY seq DESC LIMIT ?2")?;
        let rows = st.query_map(params![p.workspace_id.as_str(), limit as i64], |r| {
            Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?))
        })?;
        Ok(rows.collect::<std::result::Result<_, _>>()?)
    }

    // ---- usage (per person) ---------------------------------------------------------------------

    pub fn record_usage(&self, p: &Principal, session: &SessionId, model: &str, u: &Usage, now: i64) -> Result<()> {
        self.conn.execute(
            "INSERT INTO usage_records(workspace_id, user_id, profile_id, session_id, model, input_tokens, output_tokens, cache_read_tokens, reasoning_tokens, created_at) VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9,?10)",
            params![p.workspace_id.as_str(), p.user_id.as_str(), p.profile_id.as_str(), session.as_str(), model, u.input_tokens as i64, u.output_tokens as i64, u.cache_read_tokens as i64, u.reasoning_tokens as i64, now],
        )?;
        Ok(())
    }

    /// Per-user totals since `since` (unix ms). Members only see themselves; admins see everyone (counts only).
    pub fn usage_by_user(&self, p: &Principal, since: i64) -> Result<Vec<(UserId, Usage)>> {
        let mut st = self.conn.prepare(
            "SELECT user_id, SUM(input_tokens), SUM(output_tokens), SUM(cache_read_tokens), SUM(reasoning_tokens) FROM usage_records
             WHERE workspace_id = ?1 AND created_at >= ?2 AND (?4 OR user_id = ?3) GROUP BY user_id ORDER BY user_id",
        )?;
        let rows =
            st.query_map(params![p.workspace_id.as_str(), since, p.user_id.as_str(), p.role.is_admin()], |r| {
                Ok((
                    UserId::new(r.get::<_, String>(0)?),
                    Usage {
                        input_tokens: r.get::<_, i64>(1)? as u64,
                        output_tokens: r.get::<_, i64>(2)? as u64,
                        cache_read_tokens: r.get::<_, i64>(3)? as u64,
                        reasoning_tokens: r.get::<_, i64>(4)? as u64,
                    },
                ))
            })?;
        Ok(rows.collect::<std::result::Result<_, _>>()?)
    }
}

fn risk_str(r: Risk) -> &'static str {
    match r {
        Risk::ReadOnly => "read_only",
        Risk::LocalWrite => "local_write",
        Risk::Exec => "exec",
        Risk::Critical => "critical",
    }
}

fn parse_risk(s: &str) -> Risk {
    match s {
        "read_only" => Risk::ReadOnly,
        "local_write" => Risk::LocalWrite,
        "exec" => Risk::Exec,
        _ => Risk::Critical,
    }
}
