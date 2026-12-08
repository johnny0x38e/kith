//! Permission engine: layered allow/ask/deny rules + session mode + risk tiers.
//!
//! Evaluation order (docs §7.2):
//!  1. any matching **deny** rule (any layer)            -> Deny
//!  2. `Plan` mode and risk > ReadOnly                    -> Deny
//!  3. last matching allow/ask rule (layer order: workspace < user < profile < session) -> that effect
//!  4. mode default by risk tier                          -> Allow | Ask | Classify | Deny

use async_trait::async_trait;
use kith_protocol::event::ResolvedBy;
use kith_protocol::message::Message;
use kith_protocol::permission::{Effect, PermissionMode, PermissionReply, PermissionRequest, Risk, RuleScope};
use std::sync::{Arc, Mutex};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Rule {
    pub effect: Effect,
    /// Glob over `action`, e.g. `fs.*`, `bash.exec`, `plugin.browser.*`.
    pub action: String,
    /// Glob over `resource`, e.g. `/home/me/proj/**`, `git status*`, `*.example.com`.
    pub resource: String,
    pub scope: RuleScope,
}

impl Rule {
    pub fn new(effect: Effect, scope: RuleScope, action: &str, resource: &str) -> Self {
        Self { effect, action: action.into(), resource: resource.into(), scope }
    }

    fn matches(&self, req: &PermissionRequest) -> bool {
        glob_match(&self.action, &req.action) && glob_match(&self.resource, &req.resource)
    }
}

/// `*` matches any run of characters (including `/`); everything else is literal. Deliberately tiny:
/// the real implementation will use path-aware globs for fs actions and shell-AST matching for bash.
pub fn glob_match(pattern: &str, text: &str) -> bool {
    let p: Vec<char> = pattern.chars().collect();
    let t: Vec<char> = text.chars().collect();
    let (mut pi, mut ti, mut star, mut mark) = (0usize, 0usize, None::<usize>, 0usize);
    while ti < t.len() {
        if pi < p.len() && p[pi] == '*' {
            star = Some(pi);
            mark = ti;
            pi += 1;
        } else if pi < p.len() && p[pi] == t[ti] {
            pi += 1;
            ti += 1;
        } else if let Some(s) = star {
            pi = s + 1;
            mark += 1;
            ti = mark;
        } else {
            return false;
        }
    }
    while pi < p.len() && p[pi] == '*' {
        pi += 1;
    }
    pi == p.len()
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Verdict {
    Allow(ResolvedBy),
    /// Prompt the human.
    Ask,
    /// Auto mode: let the [`AutoApprover`] decide; falls back to `Ask` if unsure.
    Classify,
    Deny(String),
}

#[derive(Debug)]
pub struct PermissionEngine {
    /// Shared so a session host can switch mode while a turn holds the session state.
    /// [`Clone`] and [`Self::child`] snapshot the current mode into a new slot.
    mode: Arc<Mutex<PermissionMode>>,
    /// Ordered lowest -> highest priority; callers load layers in workspace, user, profile order and
    /// `add_session_rule` appends session rules last.
    rules: Vec<Rule>,
}

impl Default for PermissionEngine {
    fn default() -> Self {
        Self::new(PermissionMode::default(), Vec::new())
    }
}

impl Clone for PermissionEngine {
    fn clone(&self) -> Self {
        Self::new(self.mode(), self.rules.clone())
    }
}

impl PermissionEngine {
    pub fn new(mode: PermissionMode, rules: Vec<Rule>) -> Self {
        let mut e = Self { mode: Arc::new(Mutex::new(mode)), rules };
        e.sort_layers();
        e
    }

    fn sort_layers(&mut self) {
        let rank = |s: RuleScope| match s {
            RuleScope::Workspace => 0,
            RuleScope::User => 1,
            RuleScope::Profile => 2,
            RuleScope::Session => 3,
        };
        self.rules.sort_by_key(|r| rank(r.scope)); // stable: order within a layer preserved
    }

    pub fn mode(&self) -> PermissionMode {
        *self.mode.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    /// Switch mode. The next [`Self::evaluate`] uses it, including one already in progress on this engine.
    pub fn set_mode(&self, mode: PermissionMode) {
        *self.mode.lock().unwrap_or_else(std::sync::PoisonError::into_inner) = mode;
    }

    /// Slot shared with this engine. Writing it is equivalent to [`Self::set_mode`].
    pub fn mode_slot(&self) -> Arc<Mutex<PermissionMode>> {
        Arc::clone(&self.mode)
    }

    /// Engine for a child (subagent) session: same rules, its own mode slot (already tightened).
    pub fn child(&self, mode: PermissionMode) -> Self {
        Self::new(mode, self.rules.clone())
    }

    pub fn add_rule(&mut self, rule: Rule) {
        self.rules.push(rule);
        self.sort_layers();
    }

    pub fn evaluate(&self, req: &PermissionRequest) -> Verdict {
        if let Some(r) = self.rules.iter().find(|r| r.effect == Effect::Deny && r.matches(req)) {
            return Verdict::Deny(format!("denied by {:?}-level rule `{} {}`", r.scope, r.action, r.resource));
        }
        let mode = self.mode();
        if mode == PermissionMode::Plan && req.risk > Risk::ReadOnly {
            return Verdict::Deny("plan mode is read-only".into());
        }
        if let Some(r) = self.rules.iter().rev().find(|r| r.matches(req)) {
            return match r.effect {
                Effect::Allow => Verdict::Allow(ResolvedBy::Rule),
                Effect::Ask => Verdict::Ask,
                Effect::Deny => unreachable!("handled above"),
            };
        }
        match (mode, req.risk) {
            (_, Risk::ReadOnly) => Verdict::Allow(ResolvedBy::Mode),
            (PermissionMode::Plan, _) => Verdict::Deny("plan mode is read-only".into()),
            (PermissionMode::Manual, _) => Verdict::Ask,
            (PermissionMode::AcceptEdits, Risk::LocalWrite) => Verdict::Allow(ResolvedBy::Mode),
            (PermissionMode::AcceptEdits, _) => Verdict::Ask,
            (PermissionMode::Auto, Risk::Critical) => Verdict::Ask,
            (PermissionMode::Auto, _) => Verdict::Classify,
            (PermissionMode::DontAsk, _) => Verdict::Deny("not pre-approved (dont_ask mode)".into()),
        }
    }
}

/// Asks a human (desktop dialog, CLI prompt, web modal). Implemented by kithd on top of the event
/// stream + `ResolvePermission` command.
#[async_trait]
pub trait Approver: Send + Sync {
    async fn ask(&self, request: PermissionRequest) -> PermissionReply;
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ClassifierVerdict {
    Allow,
    Block(String),
    Unsure,
}

/// LLM-backed auto reviewer (docs §7.4). Sees only user messages + prior tool *calls*, never tool
/// outputs or the agent's own prose ("reasoning-blind"), to resist prompt injection.
#[async_trait]
pub trait AutoApprover: Send + Sync {
    async fn review(&self, request: &PermissionRequest, transcript: &[Message]) -> ClassifierVerdict;
}

/// Approver that denies everything; used for headless contexts and tests.
pub struct DenyAll;

#[async_trait]
impl Approver for DenyAll {
    async fn ask(&self, _request: PermissionRequest) -> PermissionReply {
        PermissionReply::Deny { reason: Some("no interactive approver available".into()) }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use kith_protocol::ids::{PermissionRequestId, SessionId, ToolCallId};

    fn req(action: &str, resource: &str, risk: Risk) -> PermissionRequest {
        PermissionRequest {
            id: PermissionRequestId::new("p"),
            session_id: SessionId::new("s"),
            tool_call_id: ToolCallId::new("c"),
            tool: "t".into(),
            action: action.into(),
            resource: resource.into(),
            risk,
            summary: String::new(),
            subagent: None,
        }
    }

    #[test]
    fn globbing() {
        assert!(glob_match("fs.*", "fs.write"));
        assert!(glob_match("git status*", "git status -s"));
        assert!(glob_match("/p/**", "/p/a/b"));
        assert!(!glob_match("fs.read", "fs.write"));
    }

    #[test]
    fn deny_beats_allow_across_layers() {
        let e = PermissionEngine::new(
            PermissionMode::Auto,
            vec![
                Rule::new(Effect::Deny, RuleScope::Workspace, "bash.exec", "rm *"),
                Rule::new(Effect::Allow, RuleScope::Session, "bash.exec", "*"),
            ],
        );
        assert!(matches!(e.evaluate(&req("bash.exec", "rm x", Risk::Exec)), Verdict::Deny(_)));
        assert_eq!(e.evaluate(&req("bash.exec", "ls", Risk::Exec)), Verdict::Allow(ResolvedBy::Rule));
    }

    #[test]
    fn last_layer_wins_for_allow_ask() {
        let e = PermissionEngine::new(
            PermissionMode::Manual,
            vec![
                Rule::new(Effect::Allow, RuleScope::Workspace, "fs.write", "*"),
                Rule::new(Effect::Ask, RuleScope::Profile, "fs.write", "/etc/*"),
            ],
        );
        assert_eq!(e.evaluate(&req("fs.write", "/etc/hosts", Risk::LocalWrite)), Verdict::Ask);
        assert_eq!(e.evaluate(&req("fs.write", "/tmp/x", Risk::LocalWrite)), Verdict::Allow(ResolvedBy::Rule));
    }

    #[test]
    fn mode_defaults() {
        let m = |mode| PermissionEngine::new(mode, vec![]);
        let w = req("fs.write", "/x", Risk::LocalWrite);
        let x = req("bash.exec", "make", Risk::Exec);
        let c = req("bash.exec", "rm -rf /", Risk::Critical);
        assert_eq!(m(PermissionMode::Manual).evaluate(&w), Verdict::Ask);
        assert_eq!(m(PermissionMode::AcceptEdits).evaluate(&w), Verdict::Allow(ResolvedBy::Mode));
        assert_eq!(m(PermissionMode::AcceptEdits).evaluate(&x), Verdict::Ask);
        assert_eq!(m(PermissionMode::Auto).evaluate(&x), Verdict::Classify);
        assert_eq!(m(PermissionMode::Auto).evaluate(&c), Verdict::Ask);
        assert!(matches!(m(PermissionMode::Plan).evaluate(&w), Verdict::Deny(_)));
        assert!(matches!(m(PermissionMode::DontAsk).evaluate(&x), Verdict::Deny(_)));
    }

    #[test]
    fn set_mode_updates_shared_slot_and_child_keeps_its_own() {
        let parent = PermissionEngine::new(PermissionMode::Manual, vec![]);
        let write = req("fs.write", "/x", Risk::LocalWrite);
        assert_eq!(parent.evaluate(&write), Verdict::Ask);

        let slot = parent.mode_slot();
        *slot.lock().unwrap_or_else(std::sync::PoisonError::into_inner) = PermissionMode::AcceptEdits;
        assert_eq!(parent.mode(), PermissionMode::AcceptEdits);
        assert_eq!(parent.evaluate(&write), Verdict::Allow(ResolvedBy::Mode));

        let child = parent.child(PermissionMode::Plan);
        parent.set_mode(PermissionMode::Auto);
        assert_eq!(parent.mode(), PermissionMode::Auto);
        assert_eq!(child.mode(), PermissionMode::Plan);
        assert!(matches!(child.evaluate(&write), Verdict::Deny(_)));

        let cloned = parent.clone();
        parent.set_mode(PermissionMode::Plan);
        assert_eq!(cloned.mode(), PermissionMode::Auto);
        assert_eq!(parent.mode(), PermissionMode::Plan);
    }
}
