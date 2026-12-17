#![allow(clippy::unwrap_used, clippy::expect_used)]

use kith_protocol::ids::{ProjectId, RuleId, SessionId};
use kith_protocol::permission::{Effect, RuleScope};
use kith_store::Store;
use kith_store::permission_repo::{NewPermissionRule, PermissionRuleRepository};

fn new_rule<'a>(id: &'a RuleId, scope: RuleScope, owner_id: Option<&'a str>) -> NewPermissionRule<'a> {
    NewPermissionRule {
        id,
        scope,
        owner_id,
        effect: Effect::Allow,
        action: "fs.write",
        resource: "*",
        origin: "user",
        created_at: 1,
    }
}

#[test]
fn rules_load_for_the_matching_session_and_delete_individually() {
    let store = Store::open_in_memory().unwrap();
    let repo = PermissionRuleRepository::new(&store.conn);
    let global = RuleId::new("r-global");
    let project = ProjectId::new("p-1");
    let session = SessionId::new("s-1");
    repo.insert(new_rule(&global, RuleScope::Global, None)).unwrap();
    let project_rule = RuleId::new("r-project");
    repo.insert(new_rule(&project_rule, RuleScope::Project, Some(project.as_str()))).unwrap();
    let session_rule = RuleId::new("r-session");
    repo.insert(NewPermissionRule {
        effect: Effect::Ask,
        ..new_rule(&session_rule, RuleScope::Session, Some(session.as_str()))
    })
    .unwrap();
    let other = RuleId::new("r-other");
    repo.insert(new_rule(&other, RuleScope::Project, Some("p-2"))).unwrap();

    let scopes: Vec<RuleScope> =
        repo.list_for_session(Some(&project), &session).unwrap().into_iter().map(|rule| rule.scope).collect();
    assert_eq!(scopes, vec![RuleScope::Global, RuleScope::Project, RuleScope::Session]);
    assert_eq!(repo.list_all().unwrap().len(), 4);
    assert_eq!(repo.get(&session_rule).unwrap().unwrap().effect, Effect::Ask);
    assert!(repo.delete(&project_rule).unwrap());
    assert!(!repo.delete(&project_rule).unwrap());
    assert_eq!(repo.list_for_session(Some(&project), &session).unwrap().len(), 2);
    assert!(repo.insert(new_rule(&RuleId::new("r-invalid"), RuleScope::Global, Some("p-1"))).is_err());
}
