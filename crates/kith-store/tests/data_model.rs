#![allow(clippy::unwrap_used, clippy::expect_used)]

//! Data-model tests: tenancy isolation, authorization, memory layers, scheduled tasks, tool-call
//! audit, config.toml mirror, locale resolution. See docs/data-model.md.

use kith_core::permission::{PermissionEngine, Rule, Verdict};
use kith_protocol::audit::{AuditDecision, ToolCallRecord, ToolCallStatus, events};
use kith_protocol::event::{ResolvedBy, Usage};
use kith_protocol::ids::{PermissionRequestId, ProfileId, SessionId, ToolCallId, UserId, WorkspaceId};
use kith_protocol::memory::{MemoryScope, MemorySource, MemoryStatus};
use kith_protocol::model::{Principal, Role, SharedMemoryConfirmation, WorkspaceKind, WorkspaceSettings};
use kith_protocol::permission::{Effect, PermissionMode, PermissionRequest, Risk, RuleScope};
use kith_protocol::profile::{TEMPLATE_CODING, TEMPLATE_DAILY, TEMPLATE_KIDS, template_by_id};
use kith_protocol::schedule::Schedule;
use kith_store::layout::{DataLayout, safe_segment};
use kith_store::{Store, StoreError};

const T: i64 = 1_000;

struct Home {
    store: Store,
    ws: WorkspaceId,
    admin: Principal,
    mom: Principal,
    kid: Principal,
}

fn uid(s: &str) -> UserId {
    UserId::new(s)
}
fn pid(s: &str) -> ProfileId {
    ProfileId::new(s)
}

/// Household "home": admin Dad (profile `dad-coding`, coding template), member Mom (`mom-daily`),
/// member Kid (`kid-hw`, locked kids template). Workspace default locale zh-CN.
fn household(kind: WorkspaceKind) -> Home {
    let store = Store::open_in_memory().unwrap();
    let ws = WorkspaceId::new("ws1");
    store.create_workspace_with_admin(&ws, kind, "Home", "zh-CN", &uid("dad"), "Dad", T).unwrap();
    let boot =
        Principal { workspace_id: ws.clone(), user_id: uid("dad"), profile_id: pid("bootstrap"), role: Role::Admin };
    store
        .create_profile(&boot, &uid("dad"), &pid("dad-coding"), "coding", &template_by_id(TEMPLATE_CODING).unwrap(), T)
        .unwrap();
    let admin = store.principal(&ws, &uid("dad"), &pid("dad-coding")).unwrap();
    store.create_user(&admin, &uid("mom"), "Mom", Role::Member, T).unwrap();
    store.create_user(&admin, &uid("kid"), "Kid", Role::Member, T).unwrap();
    store
        .create_profile(&admin, &uid("mom"), &pid("mom-daily"), "daily", &template_by_id(TEMPLATE_DAILY).unwrap(), T)
        .unwrap();
    store
        .create_profile(&admin, &uid("kid"), &pid("kid-hw"), "homework", &template_by_id(TEMPLATE_KIDS).unwrap(), T)
        .unwrap();
    let mom = store.principal(&ws, &uid("mom"), &pid("mom-daily")).unwrap();
    let kid = store.principal(&ws, &uid("kid"), &pid("kid-hw")).unwrap();
    Home { store, ws, admin, mom, kid }
}

fn mem(
    h: &Home,
    p: &Principal,
    mid: &str,
    scope: MemoryScope,
    text: &str,
    source: MemorySource,
) -> kith_protocol::memory::MemoryRecord {
    h.store
        .add_memory(
            p,
            mid,
            scope,
            text,
            &["t".to_string()],
            source,
            Some(&SessionId::new("s")),
            Some("e1"),
            Some("told at dinner"),
            T,
        )
        .unwrap()
}

fn is_forbidden<V: std::fmt::Debug>(r: Result<V, StoreError>) -> bool {
    matches!(r, Err(StoreError::Forbidden(_)))
}
fn is_not_found<V: std::fmt::Debug>(r: Result<V, StoreError>) -> bool {
    matches!(r, Err(StoreError::NotFound(_)))
}
fn is_invalid<V: std::fmt::Debug>(r: Result<V, StoreError>) -> bool {
    matches!(r, Err(StoreError::Invalid(_)))
}

/// A first-run personal workspace: one admin, one daily profile, no other users.
fn personal() -> (Store, Principal) {
    let store = Store::open_in_memory().unwrap();
    let ws = WorkspaceId::new("solo");
    store.create_workspace_with_admin(&ws, WorkspaceKind::DEFAULT, "Me", "en", &uid("me"), "Me", T).unwrap();
    let boot =
        Principal { workspace_id: ws.clone(), user_id: uid("me"), profile_id: pid("bootstrap"), role: Role::Admin };
    store
        .create_profile(&boot, &uid("me"), &pid("me-daily"), "daily", &template_by_id(TEMPLATE_DAILY).unwrap(), T)
        .unwrap();
    let me = store.principal(&ws, &uid("me"), &pid("me-daily")).unwrap();
    (store, me)
}

// ---- users / roles ----------------------------------------------------------------------------

#[test]
fn only_admins_manage_users_and_workspace_settings() {
    let h = household(WorkspaceKind::Household);
    assert!(is_forbidden(h.store.create_user(&h.mom, &uid("x"), "X", Role::Member, T)));
    assert!(is_forbidden(h.store.set_user_role(&h.mom, &uid("kid"), Role::Admin, T)));
    assert!(is_forbidden(h.store.update_workspace_settings(
        &h.kid,
        &WorkspaceSettings::defaults_for(WorkspaceKind::Team),
        T
    )));
    h.store.set_user_role(&h.admin, &uid("mom"), Role::Admin, T).unwrap();
    assert_eq!(h.store.list_users(&h.admin).unwrap().iter().filter(|u| u.role == Role::Admin).count(), 2);
}

#[test]
fn a_workspace_keeps_at_least_one_active_admin() {
    let h = household(WorkspaceKind::Household);
    assert!(matches!(h.store.set_user_role(&h.admin, &uid("dad"), Role::Member, T), Err(StoreError::Sqlite(_))));
    assert!(matches!(h.store.disable_user(&h.admin, &uid("dad"), T), Err(StoreError::Sqlite(_))));
    // with a second admin the first can step down
    h.store.set_user_role(&h.admin, &uid("mom"), Role::Admin, T).unwrap();
    h.store.set_user_role(&h.admin, &uid("dad"), Role::Member, T).unwrap();
    // and a disabled user cannot be resolved into a principal any more
    let mom_admin = h.store.principal(&h.ws, &uid("mom"), &pid("mom-daily")).unwrap();
    h.store.disable_user(&mom_admin, &uid("kid"), T).unwrap();
    assert!(is_not_found(h.store.principal(&h.ws, &uid("kid"), &pid("kid-hw"))));
}

#[test]
fn deleting_a_workspace_cascades_even_with_admins() {
    let h = household(WorkspaceKind::Household);
    h.store.conn.execute("DELETE FROM workspaces WHERE id = 'ws1'", []).unwrap();
    let n: i64 = h.store.conn.query_row("SELECT count(*) FROM users", [], |r| r.get(0)).unwrap();
    assert_eq!(n, 0);
}

// ---- personal workspaces ------------------------------------------------------------------------

#[test]
fn personal_workspace_rejects_a_second_user_and_the_member_role() {
    let (store, me) = personal();
    let ws = store.get_workspace(&me).unwrap();
    assert_eq!(ws.kind, WorkspaceKind::Personal);
    assert!(!ws.kind.capabilities().manage_members);
    assert_eq!(ws.settings.shared_memory_confirmation, SharedMemoryConfirmation::Author);
    assert!(is_invalid(store.create_user(&me, &uid("other"), "Other", Role::Member, T)));
    assert!(is_invalid(store.create_user(&me, &uid("other"), "Other", Role::Admin, T)));
    assert!(is_invalid(store.set_user_role(&me, &uid("me"), Role::Member, T)));
    // schema-level too: raw SQL cannot sneak a second user or a member role in
    assert!(
        store
            .conn
            .execute(
                "INSERT INTO users(id, workspace_id, display_name, role, created_at) VALUES ('x','solo','X','admin',0)",
                [],
            )
            .is_err()
    );
    assert!(store.conn.execute("UPDATE users SET role = 'member' WHERE id = 'me'", []).is_err());
    assert_eq!(store.list_users(&me).unwrap().len(), 1);
}

#[test]
fn admin_upgrades_personal_to_household_and_writes_an_audit_event() {
    let (store, me) = personal();
    // workspace-layer memory still works in personal mode, confirmed by the author
    store
        .add_memory(&me, "note", MemoryScope::Workspace, "dentist Friday", &[], MemorySource::User, None, None, None, T)
        .unwrap();
    assert_eq!(store.confirm_memory(&me, "note", T).unwrap().status, MemoryStatus::Active);

    let upgraded = store.upgrade_workspace_kind(&me, WorkspaceKind::Household, T + 1).unwrap();
    assert_eq!(upgraded.kind, WorkspaceKind::Household);
    assert!(upgraded.kind.capabilities().manage_members);
    assert!(!upgraded.kind.capabilities().upgrade_to_household);
    // no data migration: settings and existing rows stay put
    assert_eq!(upgraded.settings.shared_memory_confirmation, SharedMemoryConfirmation::Author);
    assert_eq!(store.search_memories(&me, "dentist", None).unwrap().len(), 1);

    let ev = store.list_audit_events(&me, 10).unwrap();
    let hit = ev.iter().find(|(e, _, _, _)| e == events::WORKSPACE_KIND_UPGRADE).expect("kind-upgrade audit event");
    assert_eq!((hit.1.as_deref(), hit.2.as_str(), hit.3.as_deref()), (Some("me"), "workspace", Some("solo")));

    // after upgrade, members can be added; downgrade and a jump to team are rejected
    store.create_user(&me, &uid("friend"), "Friend", Role::Member, T + 2).unwrap();
    assert_eq!(store.list_users(&me).unwrap().len(), 2);
    assert!(is_invalid(store.upgrade_workspace_kind(&me, WorkspaceKind::Personal, T + 3)));
    assert!(is_invalid(store.upgrade_workspace_kind(&me, WorkspaceKind::Team, T + 3)));
    assert!(store.conn.execute("UPDATE workspaces SET kind = 'personal' WHERE id = 'solo'", []).is_err());
    assert!(store.conn.execute("UPDATE workspaces SET kind = 'team' WHERE id = 'solo'", []).is_err());
}

#[test]
fn only_an_admin_can_upgrade_a_personal_workspace() {
    let (store, me) = personal();
    // A personal workspace has no real member; a forged member principal must still be rejected.
    let spoofed = Principal { role: Role::Member, ..me.clone() };
    assert!(is_forbidden(store.upgrade_workspace_kind(&spoofed, WorkspaceKind::Household, T)));
    assert_eq!(store.get_workspace(&me).unwrap().kind, WorkspaceKind::Personal);
    // and a real member in a household cannot change kind either
    let h = household(WorkspaceKind::Household);
    assert!(is_forbidden(h.store.upgrade_workspace_kind(&h.mom, WorkspaceKind::Team, T)));
    assert!(is_invalid(h.store.upgrade_workspace_kind(&h.admin, WorkspaceKind::Team, T)));
}

// ---- cross-user / cross-workspace isolation -----------------------------------------------------

#[test]
fn profiles_of_other_users_are_invisible_but_admins_can_manage_config() {
    let h = household(WorkspaceKind::Household);
    assert!(is_not_found(h.store.get_profile(&h.mom, &pid("kid-hw"))));
    assert!(h.store.list_profiles(&h.mom, &uid("kid")).unwrap().is_empty());
    assert_eq!(h.store.list_profiles(&h.mom, &uid("mom")).unwrap().len(), 1);
    assert_eq!(h.store.get_profile(&h.admin, &pid("kid-hw")).unwrap().user_id, uid("kid"));
}

#[test]
fn schema_rejects_a_session_pointing_at_another_users_profile() {
    let h = household(WorkspaceKind::Household);
    let ins = |user: &str, profile: &str, id: &str| {
        h.store.conn.execute(
            "INSERT INTO sessions(id, workspace_id, user_id, profile_id, created_at, updated_at) VALUES (?1,'ws1',?2,?3,0,0)",
            rusqlite::params![id, user, profile],
        )
    };
    ins("mom", "mom-daily", "s-ok").unwrap();
    assert!(ins("mom", "kid-hw", "s-bad1").is_err(), "mom + kid's profile");
    assert!(ins("kid", "mom-daily", "s-bad2").is_err(), "kid + mom's profile");
    h.store
        .create_workspace_with_admin(
            &WorkspaceId::new("ws2"),
            WorkspaceKind::Team,
            "Shop",
            "en",
            &uid("boss"),
            "Boss",
            T,
        )
        .unwrap();
    let r = h.store.conn.execute(
        "INSERT INTO sessions(id, workspace_id, user_id, profile_id, created_at, updated_at) VALUES ('s-x','ws2','mom','mom-daily',0,0)",
        [],
    );
    assert!(r.is_err(), "another workspace cannot reference these users/profiles");
}

#[test]
fn private_memory_is_never_visible_to_other_users_even_admins() {
    let h = household(WorkspaceKind::Household);
    mem(&h, &h.mom, "m-user", MemoryScope::User, "Mom's secret gift plan: scooter", MemorySource::User);
    mem(&h, &h.mom, "m-prof", MemoryScope::Profile, "Mom's secret budget: 5000", MemorySource::User);
    assert_eq!(h.store.search_memories(&h.mom, "secret", None).unwrap().len(), 2);
    for other in [&h.kid, &h.admin] {
        assert!(h.store.search_memories(other, "secret", None).unwrap().is_empty());
        assert!(h.store.list_pending_memories(other).unwrap().iter().all(|m| m.user_id.as_ref() != Some(&uid("mom"))));
    }
    let pending = h
        .store
        .add_memory(
            &h.mom,
            "m-pend",
            MemoryScope::User,
            "agent guess about Mom",
            &[],
            MemorySource::Agent,
            None,
            None,
            None,
            T,
        )
        .unwrap();
    assert_eq!(pending.status, MemoryStatus::PendingReview);
    assert!(is_not_found(h.store.confirm_memory(&h.admin, "m-pend", T)));
    assert!(is_not_found(h.store.confirm_memory(&h.kid, "m-pend", T)));
    assert_eq!(h.store.confirm_memory(&h.mom, "m-pend", T).unwrap().status, MemoryStatus::Active);
}

#[test]
fn profile_memory_is_private_to_the_profile_user_memory_is_shared_across_the_users_profiles() {
    let h = household(WorkspaceKind::Household);
    h.store
        .create_profile(
            &h.mom,
            &uid("mom"),
            &pid("mom-office"),
            "office",
            &template_by_id("office_assistant").unwrap(),
            T,
        )
        .unwrap();
    let office = h.store.principal(&h.ws, &uid("mom"), &pid("mom-office")).unwrap();
    mem(&h, &h.mom, "m-p", MemoryScope::Profile, "daily-only note about tomatoes", MemorySource::User);
    mem(&h, &h.mom, "m-u", MemoryScope::User, "Mom is allergic to peanuts", MemorySource::User);
    assert_eq!(h.store.search_memories(&office, "tomatoes", None).unwrap().len(), 0);
    assert_eq!(h.store.search_memories(&office, "peanuts", None).unwrap().len(), 1);
}

#[test]
fn schema_rejects_writing_into_another_users_private_memory() {
    let h = household(WorkspaceKind::Household);
    let r = h.store.conn.execute(
        "INSERT INTO memories(id, workspace_id, scope, user_id, content, status, created_by_user_id, created_by_profile_id, created_at, updated_at)
         VALUES ('m','ws1','user','kid','planted','active','mom','mom-daily',0,0)",
        [],
    );
    assert!(r.is_err());
}

#[test]
fn workspace_isolation_between_tenants() {
    let h = household(WorkspaceKind::Household);
    let ws2 = WorkspaceId::new("ws2");
    let (_, boss) =
        h.store.create_workspace_with_admin(&ws2, WorkspaceKind::Team, "Shop", "en", &uid("boss"), "Boss", T).unwrap();
    let boot =
        Principal { workspace_id: ws2.clone(), user_id: boss.id.clone(), profile_id: pid("b0"), role: Role::Admin };
    h.store.create_profile(&boot, &boss.id, &pid("boss-p"), "p", &template_by_id(TEMPLATE_DAILY).unwrap(), T).unwrap();
    let boss_p = h.store.principal(&ws2, &boss.id, &pid("boss-p")).unwrap();
    let m = mem(&h, &h.mom, "m-shared", MemoryScope::Workspace, "wifi password is hunter2", MemorySource::User);
    h.store.confirm_memory(&h.mom, &m.id, T).unwrap();
    assert_eq!(h.store.search_memories(&h.mom, "hunter2", None).unwrap().len(), 1);
    assert!(h.store.search_memories(&boss_p, "hunter2", None).unwrap().is_empty());
    assert!(is_not_found(h.store.confirm_memory(&boss_p, "m-shared", T)));
    assert!(is_not_found(h.store.get_profile(&boss_p, &pid("mom-daily"))));
    assert!(h.store.list_users(&boss_p).unwrap().iter().all(|u| u.id.as_str() == "boss"));
    assert!(h.store.list_scheduled_tasks(&boss_p).unwrap().is_empty());
}

// ---- profiles & templates -----------------------------------------------------------------------

#[test]
fn daily_template_disables_coding_and_kids_template_locks() {
    let h = household(WorkspaceKind::Household);
    let mom = h.store.get_profile(&h.mom, &pid("mom-daily")).unwrap();
    assert_eq!(mom.template_id.as_deref(), Some(TEMPLATE_DAILY));
    assert!(!mom.config.allows_tool("bash") && !mom.config.allows_tool("write") && !mom.config.allows_tool("read"));
    let dad = h.store.get_profile(&h.admin, &pid("dad-coding")).unwrap();
    assert!(dad.config.allows_tool("bash") && dad.config.allows_tool("edit"));
    assert!(h.store.get_profile(&h.kid, &pid("kid-hw")).unwrap().locked);
    let (n, origin): (i64, String) = h
        .store
        .conn
        .query_row(
            "SELECT count(*), min(origin) FROM permission_rules WHERE scope = 'profile' AND owner_id = 'kid-hw'",
            [],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .unwrap();
    assert_eq!((n, origin.as_str()), (1, "template"));
}

#[test]
fn members_edit_their_own_unlocked_profiles_admins_edit_any() {
    let h = household(WorkspaceKind::Household);
    let mut mom_prof = h.store.get_profile(&h.mom, &pid("mom-daily")).unwrap();
    mom_prof.config.persona.system_prompt = "Be brief.".into();
    let updated = h
        .store
        .update_profile_config(&h.mom, &pid("mom-daily"), &mom_prof.config, mom_prof.config_version, T + 1)
        .unwrap();
    assert_eq!(updated.config_version, 2);
    assert!(matches!(
        h.store.update_profile_config(&h.mom, &pid("mom-daily"), &mom_prof.config, 1, T + 2),
        Err(StoreError::Conflict(_))
    ));
    assert!(h.store.update_profile_config(&h.mom, &pid("kid-hw"), &mom_prof.config, 1, T).is_err());
    let kid_prof = h.store.get_profile(&h.kid, &pid("kid-hw")).unwrap();
    assert!(is_forbidden(h.store.update_profile_config(&h.kid, &pid("kid-hw"), &kid_prof.config, 1, T)));
    h.store.update_profile_config(&h.admin, &pid("kid-hw"), &kid_prof.config, 1, T).unwrap();
    assert!(is_forbidden(h.store.set_profile_locked(&h.kid, &pid("kid-hw"), false, T)));
    h.store.set_profile_locked(&h.admin, &pid("kid-hw"), false, T).unwrap();
    h.store.update_profile_config(&h.kid, &pid("kid-hw"), &kid_prof.config, 2, T).unwrap();
}

#[test]
fn members_cannot_create_profiles_for_others() {
    let h = household(WorkspaceKind::Household);
    let t = template_by_id(TEMPLATE_DAILY).unwrap();
    assert!(is_forbidden(h.store.create_profile(&h.mom, &uid("kid"), &pid("evil"), "evil", &t, T)));
    h.store.create_profile(&h.admin, &uid("kid"), &pid("kid-2"), "second", &t, T).unwrap();
}

#[test]
fn config_toml_round_trips_and_mirrors_to_disk() {
    let h = household(WorkspaceKind::Household);
    let tmp = tempfile::tempdir().unwrap();
    let layout = DataLayout::new(tmp.path());
    let path = h.store.export_profile_config(&layout, &h.mom, &pid("mom-daily")).unwrap();
    assert!(path.ends_with("data/users/mom/profiles/mom-daily/config.toml"));
    let text = std::fs::read_to_string(&path).unwrap();
    assert!(text.contains("[plugins.\"builtin.coding\"]") && text.contains("enabled = false"), "{text}");
    // hand-edit: turn on the scheduler and set a profile locale, then import
    let edited = text
        .replace("[plugins.\"builtin.scheduler\"]\nenabled = false", "[plugins.\"builtin.scheduler\"]\nenabled = true");
    assert_ne!(edited, text);
    std::fs::write(&path, format!("locale = \"en\"\n{edited}")).unwrap();
    let imported = h.store.import_profile_config(&layout, &h.mom, &pid("mom-daily"), T + 5).unwrap();
    assert!(imported.config.plugin_enabled("builtin.scheduler"));
    assert_eq!(imported.config.locale.as_deref(), Some("en"));
    assert_eq!(imported.config_version, 2);
    // bad files are rejected and change nothing
    std::fs::write(&path, "locale = \"fr\"\n").unwrap();
    assert!(matches!(
        h.store.import_profile_config(&layout, &h.mom, &pid("mom-daily"), T + 6),
        Err(StoreError::Invalid(_))
    ));
    std::fs::write(&path, "this is [not toml").unwrap();
    assert!(matches!(
        h.store.import_profile_config(&layout, &h.mom, &pid("mom-daily"), T + 6),
        Err(StoreError::Invalid(_))
    ));
    assert_eq!(h.store.get_profile(&h.mom, &pid("mom-daily")).unwrap().config_version, 2);
    // a locked profile's owner cannot sneak changes in through the file
    let kid_path = h.store.export_profile_config(&layout, &h.admin, &pid("kid-hw")).unwrap();
    let kid_text = std::fs::read_to_string(&kid_path).unwrap().replace("enabled = false", "enabled = true");
    std::fs::write(&kid_path, kid_text).unwrap();
    assert!(is_forbidden(h.store.import_profile_config(&layout, &h.kid, &pid("kid-hw"), T)));
    assert!(!h.store.get_profile(&h.kid, &pid("kid-hw")).unwrap().config.plugin_enabled("builtin.shell"));
}

// ---- shared (workspace) memory ------------------------------------------------------------------

#[test]
fn workspace_memory_needs_confirmation_and_records_its_source() {
    let h = household(WorkspaceKind::Household);
    let m = mem(&h, &h.mom, "m1", MemoryScope::Workspace, "Dentist appointment Friday 3pm", MemorySource::User);
    assert_eq!(m.status, MemoryStatus::PendingReview, "even typed by the user, shared memory starts pending");
    assert!(h.store.search_memories(&h.admin, "Dentist", None).unwrap().is_empty());
    assert_eq!(m.provenance.created_by_user, uid("mom"));
    assert_eq!(m.provenance.created_by_profile, pid("mom-daily"));
    assert_eq!(m.provenance.session_id, Some(SessionId::new("s")));
    assert_eq!(m.provenance.note.as_deref(), Some("told at dinner"));
    // household policy = Author: proposer (or an admin) confirms; other members cannot
    assert!(h.store.list_pending_memories(&h.kid).unwrap().is_empty());
    assert!(is_forbidden(h.store.confirm_memory(&h.kid, "m1", T)));
    let c = h.store.confirm_memory(&h.mom, "m1", T + 1).unwrap();
    assert_eq!(
        (c.status, c.confirmed_by.as_ref(), c.confirmed_at),
        (MemoryStatus::Active, Some(&uid("mom")), Some(T + 1))
    );
    assert_eq!(h.store.search_memories(&h.admin, "Dentist", None).unwrap().len(), 1);
    assert_eq!(
        h.store.search_memories(&h.kid, "Dentist", None).unwrap().len(),
        0,
        "the kids template turns shared memory off"
    );
    assert!(matches!(h.store.confirm_memory(&h.mom, "m1", T), Err(StoreError::Conflict(_))));
    assert!(h.store.list_audit_events(&h.admin, 50).unwrap().iter().any(|e| e.0 == "workspace_memory.confirm"));
}

#[test]
fn team_workspaces_require_admin_confirmation() {
    let h = household(WorkspaceKind::Team);
    assert_eq!(
        h.store.get_workspace(&h.admin).unwrap().settings.shared_memory_confirmation,
        SharedMemoryConfirmation::Admin
    );
    mem(&h, &h.mom, "m1", MemoryScope::Workspace, "Return policy: 30 days", MemorySource::User);
    assert!(is_forbidden(h.store.confirm_memory(&h.mom, "m1", T)));
    assert_eq!(h.store.list_pending_memories(&h.admin).unwrap().len(), 1);
    h.store.confirm_memory(&h.admin, "m1", T).unwrap();
    let mut s = h.store.get_workspace(&h.admin).unwrap().settings;
    s.shared_memory_confirmation = SharedMemoryConfirmation::Author;
    assert!(is_forbidden(h.store.update_workspace_settings(&h.mom, &s, T)));
    h.store.update_workspace_settings(&h.admin, &s, T).unwrap();
}

#[test]
fn schema_forbids_activating_shared_memory_without_confirmation() {
    let h = household(WorkspaceKind::Household);
    let r = h.store.conn.execute(
        "INSERT INTO memories(id, workspace_id, scope, content, status, created_by_user_id, created_by_profile_id, created_at, updated_at)
         VALUES ('m','ws1','workspace','x','active','mom','mom-daily',0,0)",
        [],
    );
    assert!(r.is_err());
}

#[test]
fn recall_prefers_narrow_scopes_honours_profile_switches_and_handles_chinese() {
    let h = household(WorkspaceKind::Household);
    mem(&h, &h.mom, "w", MemoryScope::Workspace, "周五晚饭吃火锅 (family)", MemorySource::User);
    h.store.confirm_memory(&h.mom, "w", T).unwrap();
    mem(&h, &h.mom, "u", MemoryScope::User, "周五晚饭不吃辣 (user)", MemorySource::User);
    mem(&h, &h.mom, "p", MemoryScope::Profile, "周五晚饭提醒买菜 (profile)", MemorySource::User);
    let scopes: Vec<_> =
        h.store.search_memories(&h.mom, "周五晚饭", None).unwrap().into_iter().map(|m| m.scope).collect();
    assert_eq!(scopes, [MemoryScope::Profile, MemoryScope::User, MemoryScope::Workspace]);
    assert_eq!(h.store.search_memories(&h.mom, "周五晚饭", Some(1)).unwrap().len(), 1);
    let mut prof = h.store.get_profile(&h.mom, &pid("mom-daily")).unwrap();
    prof.config.memory.use_workspace_memory = false;
    h.store.update_profile_config(&h.mom, &pid("mom-daily"), &prof.config, prof.config_version, T).unwrap();
    assert!(
        h.store.search_memories(&h.mom, "周五晚饭", None).unwrap().iter().all(|m| m.scope != MemoryScope::Workspace)
    );
    assert!(
        h.store.search_memories(&h.mom, "\" OR *", None).unwrap().is_empty(),
        "query syntax is quoted, not interpreted"
    );
    // trigram FTS needs 3+ chars; 2-char Chinese words fall back to LIKE (still scoped, wildcards are literal)
    assert_eq!(h.store.search_memories(&h.mom, "买菜", None).unwrap().len(), 1);
    assert!(h.store.search_memories(&h.mom, "%", None).unwrap().is_empty());
}

#[test]
fn agent_proposals_stay_pending_unless_the_profile_auto_adopts() {
    let h = household(WorkspaceKind::Household);
    let m = mem(&h, &h.mom, "a1", MemoryScope::User, "likes oat milk", MemorySource::Agent);
    assert_eq!(m.status, MemoryStatus::PendingReview);
    assert!(h.store.search_memories(&h.mom, "oat milk", None).unwrap().is_empty());
    let mut prof = h.store.get_profile(&h.mom, &pid("mom-daily")).unwrap();
    prof.config.memory.auto_adopt = true;
    h.store.update_profile_config(&h.mom, &pid("mom-daily"), &prof.config, prof.config_version, T).unwrap();
    assert_eq!(
        mem(&h, &h.mom, "a2", MemoryScope::User, "likes soy milk", MemorySource::Agent).status,
        MemoryStatus::Active
    );
    assert_eq!(
        mem(&h, &h.mom, "a3", MemoryScope::Workspace, "milk is in the fridge", MemorySource::Agent).status,
        MemoryStatus::PendingReview,
        "never for the shared layer"
    );
}

// ---- scheduled tasks ----------------------------------------------------------------------------

#[test]
fn scheduled_tasks_are_admin_only_and_belong_to_one_profile() {
    let h = household(WorkspaceKind::Household);
    let sched = Schedule::Cron { expr: "0 8 * * *".into(), tz: "Asia/Singapore".into() };
    let mk = |p: &Principal, id: &str| {
        h.store.create_scheduled_task(
            p,
            id,
            &pid("mom-daily"),
            "morning brief",
            "Summarise today",
            &sched,
            PermissionMode::DontAsk,
            Some(T + 10),
            T,
        )
    };
    assert!(is_forbidden(mk(&h.mom, "t0")), "not even the owner of the profile");
    assert!(is_forbidden(mk(&h.kid, "t0")));
    let t = mk(&h.admin, "t1").unwrap();
    assert_eq!((t.user_id, t.profile_id, t.permission_mode), (uid("mom"), pid("mom-daily"), PermissionMode::DontAsk));
    assert_eq!(t.updated_by, uid("dad"));
    assert_eq!(h.store.get_scheduled_task(&h.mom, "t1").unwrap().name, "morning brief");
    assert!(is_forbidden(h.store.update_scheduled_task(&h.mom, "t1", "x", &sched, false, None, T)));
    assert!(is_forbidden(h.store.delete_scheduled_task(&h.mom, "t1", T)));
    assert!(is_not_found(h.store.get_scheduled_task(&h.kid, "t1")));
    assert!(h.store.list_scheduled_tasks(&h.kid).unwrap().is_empty());
    assert_eq!(h.store.list_scheduled_tasks(&h.mom).unwrap().len(), 1);
    h.store.update_scheduled_task(&h.admin, "t1", "Summarise today and tomorrow", &sched, false, None, T + 1).unwrap();
    h.store.delete_scheduled_task(&h.admin, "t1", T + 2).unwrap();
    let ev: Vec<String> = h.store.list_audit_events(&h.admin, 50).unwrap().into_iter().map(|e| e.0).collect();
    for want in ["scheduled_task.create", "scheduled_task.update", "scheduled_task.delete"] {
        assert!(ev.iter().any(|e| e == want), "{want} in {ev:?}");
    }
    assert!(is_not_found(h.store.create_scheduled_task(
        &h.admin,
        "t2",
        &pid("nope"),
        "n",
        "p",
        &sched,
        PermissionMode::DontAsk,
        None,
        T
    )));
}

// ---- tool-call audit ----------------------------------------------------------------------------

fn record(p: &Principal, id: &str, session: &str) -> ToolCallRecord {
    ToolCallRecord {
        id: id.into(),
        workspace_id: p.workspace_id.clone(),
        user_id: p.user_id.clone(),
        profile_id: p.profile_id.clone(),
        session_id: SessionId::new(session),
        subagent: None,
        tool_call_id: ToolCallId::new(format!("call-{id}")),
        tool: "write".into(),
        action: "fs.write".into(),
        resource: "/home/x/notes.md".into(),
        risk: Risk::LocalWrite,
        summary: "write notes.md".into(),
        decision: AuditDecision::Allow,
        decided_by: ResolvedBy::Human,
        started_at: T,
        status: ToolCallStatus::Started,
        finished_at: None,
        output_summary: None,
    }
}

#[test]
fn every_tool_call_is_recorded_with_who_which_profile_and_what() {
    let h = household(WorkspaceKind::Household);
    h.store.begin_tool_call(&h.mom, &record(&h.mom, "tc1", "s-mom")).unwrap();
    h.store.finish_tool_call(&h.mom, "tc1", ToolCallStatus::Ok, "wrote 42 bytes", T + 5).unwrap();
    let mut denied = record(&h.kid, "tc2", "s-kid");
    (denied.decision, denied.decided_by, denied.tool, denied.action) =
        (AuditDecision::Deny, ResolvedBy::Rule, "bash".into(), "bash.exec".into());
    h.store.begin_tool_call(&h.kid, &denied).unwrap();
    h.store.finish_tool_call(&h.kid, "tc2", ToolCallStatus::Denied, "permission denied: rule", T + 6).unwrap();

    let all = h.store.list_tool_calls(&h.admin, None, 10).unwrap();
    assert_eq!(all.len(), 2);
    let (kid_call, mom_call) = (&all[0], &all[1]); // newest first
    assert_eq!(
        (kid_call.user_id.as_str(), kid_call.profile_id.as_str(), kid_call.tool.as_str()),
        ("kid", "kid-hw", "bash")
    );
    assert_eq!((kid_call.decision, kid_call.status), (AuditDecision::Deny, ToolCallStatus::Denied));
    assert_eq!(
        (mom_call.user_id.as_str(), mom_call.profile_id.as_str(), mom_call.action.as_str(), mom_call.resource.as_str()),
        ("mom", "mom-daily", "fs.write", "/home/x/notes.md")
    );
    assert_eq!(
        (mom_call.status, mom_call.finished_at, mom_call.output_summary.as_deref()),
        (ToolCallStatus::Ok, Some(T + 5), Some("wrote 42 bytes"))
    );
    assert_eq!(mom_call.decided_by, ResolvedBy::Human);
    assert_eq!(h.store.list_tool_calls(&h.mom, Some(&uid("mom")), 10).unwrap().len(), 1);
    assert!(is_forbidden(h.store.list_tool_calls(&h.mom, None, 10)));
    assert!(is_forbidden(h.store.list_tool_calls(&h.mom, Some(&uid("kid")), 10)));
}

#[test]
fn tool_call_records_are_append_only_and_complete_once() {
    let h = household(WorkspaceKind::Household);
    h.store.begin_tool_call(&h.mom, &record(&h.mom, "tc1", "s")).unwrap();
    h.store.finish_tool_call(&h.mom, "tc1", ToolCallStatus::Error, "boom", T + 1).unwrap();
    assert!(matches!(
        h.store.finish_tool_call(&h.mom, "tc1", ToolCallStatus::Ok, "again", T + 2),
        Err(StoreError::Sqlite(_))
    ));
    assert!(h.store.conn.execute("DELETE FROM tool_calls", []).is_err());
    h.store.begin_tool_call(&h.mom, &record(&h.mom, "tc2", "s")).unwrap();
    assert!(h.store.conn.execute("UPDATE tool_calls SET user_id = 'kid' WHERE id = 'tc2'", []).is_err());
    assert!(h.store.conn.execute("UPDATE tool_calls SET resource = '/etc/passwd' WHERE id = 'tc2'", []).is_err());
    assert_eq!(h.store.reconcile_abandoned_tool_calls(T + 9).unwrap(), 1);
    let rows = h.store.list_tool_calls(&h.admin, None, 10).unwrap();
    assert_eq!(rows.iter().find(|r| r.id == "tc2").unwrap().status, ToolCallStatus::Abandoned);
    assert_eq!(rows.iter().find(|r| r.id == "tc1").unwrap().status, ToolCallStatus::Error);
    assert!(h.store.conn.execute("DELETE FROM audit_log", []).is_err());
    assert!(h.store.conn.execute("UPDATE audit_log SET event = 'x'", []).is_err());
}

#[test]
fn tool_call_records_cannot_be_spoofed_across_users() {
    let h = household(WorkspaceKind::Household);
    assert!(matches!(h.store.begin_tool_call(&h.mom, &record(&h.kid, "x", "s")), Err(StoreError::Invalid(_))));
    h.store
        .conn
        .execute(
            "INSERT INTO sessions(id, workspace_id, user_id, profile_id, created_at, updated_at) VALUES ('s-kid','ws1','kid','kid-hw',0,0)",
            [],
        )
        .unwrap();
    assert!(matches!(h.store.begin_tool_call(&h.mom, &record(&h.mom, "y", "s-kid")), Err(StoreError::Invalid(_))));
    h.store.begin_tool_call(&h.kid, &record(&h.kid, "k1", "s-kid")).unwrap();
    assert!(is_not_found(h.store.finish_tool_call(&h.mom, "k1", ToolCallStatus::Ok, "hijack", T)));
}

#[test]
fn usage_is_counted_per_person() {
    let h = household(WorkspaceKind::Household);
    let u = |n| Usage { input_tokens: n, output_tokens: n / 2, cache_read_tokens: n / 4, reasoning_tokens: 1 };
    h.store.record_usage(&h.mom, &SessionId::new("s1"), "deepseek/deepseek-flash", &u(100), T).unwrap();
    h.store.record_usage(&h.mom, &SessionId::new("s1"), "deepseek/deepseek-flash", &u(200), T).unwrap();
    h.store.record_usage(&h.kid, &SessionId::new("s2"), "deepseek/deepseek-flash", &u(40), T).unwrap();
    let all = h.store.usage_by_user(&h.admin, 0).unwrap();
    assert_eq!(all.len(), 2);
    assert_eq!(
        all.iter().find(|(u, _)| u.as_str() == "mom").unwrap().1,
        Usage { input_tokens: 300, output_tokens: 150, cache_read_tokens: 75, reasoning_tokens: 2 }
    );
    let mine = h.store.usage_by_user(&h.kid, 0).unwrap();
    assert_eq!(mine.len(), 1);
    assert_eq!(mine[0].0, uid("kid"));
}

// ---- locale -------------------------------------------------------------------------------------

#[test]
fn locale_resolution_profile_over_user_over_workspace() {
    let h = household(WorkspaceKind::Household); // workspace default zh-CN
    assert_eq!(h.store.resolve_locales(&h.mom, None).unwrap(), ("zh-CN", "zh-CN"));
    h.store.set_user_locale(&h.mom, &uid("mom"), Some("en"), T).unwrap();
    assert!(is_forbidden(h.store.set_user_locale(&h.mom, &uid("kid"), Some("en"), T)));
    assert_eq!(h.store.resolve_locales(&h.mom, None).unwrap(), ("en", "en"));
    assert_eq!(h.store.resolve_locales(&h.kid, None).unwrap(), ("zh-CN", "zh-CN"));
    // a profile override only changes content, not the UI language
    let mut prof = h.store.get_profile(&h.mom, &pid("mom-daily")).unwrap();
    prof.config.locale = Some("zh-CN".into());
    h.store.update_profile_config(&h.mom, &pid("mom-daily"), &prof.config, prof.config_version, T).unwrap();
    assert_eq!(h.store.resolve_locales(&h.mom, None).unwrap(), ("en", "zh-CN"));
    assert_eq!(h.store.resolve_locales(&h.mom, Some("en-US")).unwrap(), ("en", "en"), "explicit request wins");
    h.store.set_user_locale(&h.mom, &uid("mom"), None, T).unwrap();
    assert_eq!(h.store.resolve_locales(&h.mom, None).unwrap().0, "zh-CN");
    assert!(matches!(h.store.set_user_locale(&h.mom, &uid("mom"), Some("fr"), T), Err(StoreError::Invalid(_))));
    let mut s = h.store.get_workspace(&h.admin).unwrap().settings;
    s.default_locale = "klingon".into();
    assert!(matches!(h.store.update_workspace_settings(&h.admin, &s, T), Err(StoreError::Invalid(_))));
    s.default_locale = "en".into();
    h.store.update_workspace_settings(&h.admin, &s, T).unwrap();
    assert_eq!(h.store.resolve_locales(&h.kid, None).unwrap().0, "en");
    assert!(h.store.conn.execute("UPDATE users SET locale = 'fr' WHERE id = 'mom'", []).is_err(), "schema-level guard");
}

// ---- disk layout & file-tool isolation ----------------------------------------------------------

#[test]
fn layout_paths_follow_the_documented_tree_and_reject_traversal() {
    let l = DataLayout::new("/h");
    let (u, p) = (uid("u1"), pid("p1"));
    assert_eq!(l.workspace_dir().to_str(), Some("/h/data/workspace"));
    assert_eq!(l.user_memory_dir(&u).unwrap().to_str(), Some("/h/data/users/u1/memory"));
    assert_eq!(l.profile_config_path(&u, &p).unwrap().to_str(), Some("/h/data/users/u1/profiles/p1/config.toml"));
    assert_eq!(
        l.session_dir(&u, &p, &SessionId::new("s9")).unwrap().to_str(),
        Some("/h/data/users/u1/profiles/p1/sessions/s9")
    );
    for bad in ["", ".", "..", "../x", "a/b", "a\\b", "a\0b", "naïve"] {
        assert!(safe_segment(bad).is_err(), "{bad:?}");
        assert!(l.user_dir(&uid(bad)).is_err());
    }
    assert!(safe_segment("0198a5c2-7b1e-7000-8000-0123456789ab").is_ok());
}

#[cfg(unix)]
#[test]
fn ensure_dirs_creates_private_directories() {
    use std::os::unix::fs::PermissionsExt;
    let tmp = tempfile::tempdir().unwrap();
    let l = DataLayout::new(tmp.path());
    l.ensure_profile_dirs(&uid("u1"), &pid("p1")).unwrap();
    for d in [
        l.user_files_dir(&uid("u1")).unwrap(),
        l.profile_memory_dir(&uid("u1"), &pid("p1")).unwrap(),
        l.workspace_dir(),
    ] {
        assert_eq!(std::fs::metadata(&d).unwrap().permissions().mode() & 0o777, 0o700, "{d:?}");
    }
}

#[test]
fn isolation_rules_deny_other_users_directories_even_over_allow_rules() {
    let l = DataLayout::new("/h");
    let users = [uid("mom"), uid("kid"), uid("dad")];
    let rules = l.isolation_rules(&uid("kid"), &users);
    assert_eq!(rules.len(), 3, "mom, dad and the database");
    let engine = PermissionEngine::new(
        PermissionMode::Auto,
        std::iter::once(Rule::new(Effect::Allow, RuleScope::Session, "fs.*", "*"))
            .chain(rules.iter().map(|r| Rule::new(r.effect, RuleScope::Workspace, &r.action, &r.resource)))
            .collect(),
    );
    let req = |action: &str, resource: &str| PermissionRequest {
        id: PermissionRequestId::new("r"),
        session_id: SessionId::new("s"),
        tool_call_id: ToolCallId::new("c"),
        tool: "read".into(),
        action: action.into(),
        resource: resource.into(),
        risk: Risk::ReadOnly,
        summary: String::new(),
        subagent: None,
    };
    assert!(matches!(engine.evaluate(&req("fs.read", "/h/data/users/mom/memory/notes.md")), Verdict::Deny(_)));
    assert!(matches!(engine.evaluate(&req("fs.write", "/h/data/users/dad/files/x")), Verdict::Deny(_)));
    assert!(matches!(engine.evaluate(&req("fs.read", "/h/kith.db")), Verdict::Deny(_)));
    assert!(matches!(engine.evaluate(&req("fs.read", "/h/data/users/kid/files/hw.md")), Verdict::Allow(_)));
}
