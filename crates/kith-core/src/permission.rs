//! Permission engine: layered allow/ask/deny rules + session mode + risk tiers.
//!
//! Evaluation order (docs §7.2):
//!  1. any matching **deny** rule (any layer)            -> Deny
//!  2. Beast: protected-path writes -> Deny; everything else -> Allow
//!  3. last matching allow/ask rule (layer order: global < project < session) -> that effect
//!  4. mode default by risk tier (and OS sandbox state)   -> Allow | Ask | Classify

use async_trait::async_trait;
use kith_protocol::event::ResolvedBy;
use kith_protocol::ids::{PermissionRequestId, SessionId, ToolCallId};
use kith_protocol::message::Message;
use kith_protocol::permission::{Effect, PermissionMode, PermissionReply, PermissionRequest, Risk, RuleScope};
use std::sync::{Arc, Mutex};

mod auto;
pub use auto::ProviderAutoApprover;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Rule {
    pub effect: Effect,
    /// Glob over `action`, e.g. `fs.*`, `shell.exec`, `plugin.browser.*`.
    pub action: String,
    /// Glob over `resource`, e.g. `/home/me/proj/**`, `git status*`, `https://example.com/*`.
    /// For `net.fetch`, a bare host pattern (`api.github.com`, `*.example.com`) matches the URL host.
    pub resource: String,
    pub scope: RuleScope,
}

impl Rule {
    pub fn new(effect: Effect, scope: RuleScope, action: &str, resource: &str) -> Self {
        Self { effect, action: action.into(), resource: resource.into(), scope }
    }

    fn matches(&self, req: &PermissionRequest) -> bool {
        glob_match(&self.action, &req.action) && self.matches_resource(req)
    }

    fn matches_resource(&self, req: &PermissionRequest) -> bool {
        if glob_match(&self.resource, &req.resource) {
            return true;
        }
        req.action == "net.fetch" && fetch_host_matches(&self.resource, &req.resource)
    }
}

/// Bare host patterns (`api.github.com`, `*.example.com`) in a `net.fetch` rule match the URL host
/// instead of the whole URL, so users do not need to spell out the scheme and a wildcard.
fn fetch_host_matches(pattern: &str, url: &str) -> bool {
    let pattern = pattern.trim().to_ascii_lowercase();
    if pattern.is_empty()
        || pattern.contains("://")
        || pattern.contains('/')
        || pattern.chars().any(char::is_whitespace)
    {
        return false;
    }
    let Ok(parsed) = reqwest::Url::parse(url) else {
        return false;
    };
    if !matches!(parsed.scheme(), "http" | "https") {
        return false;
    }
    let Some(host) = parsed.host_str() else {
        return false;
    };
    // `host_str` keeps IPv6 brackets and a trailing dot; host names are case-insensitive.
    let host = host.trim_start_matches('[').trim_end_matches(']').trim_end_matches('.').to_ascii_lowercase();
    if let Some(suffix) = pattern.strip_prefix("*.") {
        // `*.example.com` matches subdomains only, like the web-fetch allowlist.
        return !suffix.is_empty()
            && host.len() > suffix.len()
            && host.ends_with(suffix)
            && host.as_bytes()[host.len() - suffix.len() - 1] == b'.';
    }
    glob_match(&pattern, &host)
}

/// `*` matches any run of characters (including `/`); everything else is literal. Deliberately tiny:
/// the real implementation will use path-aware globs for fs actions and shell-AST matching for shell commands.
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
    /// Auto mode boundary action: let the [`AutoApprover`] review; falls back to `Ask` if unsure.
    Classify,
    Deny(String),
}

#[derive(Debug)]
pub struct PermissionEngine {
    /// Shared so a session host can switch mode while a turn holds the session state.
    /// [`Clone`] and [`Self::child`] snapshot the current mode into a new slot.
    mode: Arc<Mutex<PermissionMode>>,
    /// Ordered lowest -> highest priority; callers load layers in global, project order and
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
            RuleScope::Global => 0,
            RuleScope::Project => 1,
            RuleScope::Session => 2,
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

    pub(crate) fn replace_rules(&mut self, rules: Vec<Rule>) {
        self.rules = rules;
        self.sort_layers();
    }

    pub fn add_rule(&mut self, rule: Rule) {
        self.rules.push(rule);
        self.sort_layers();
    }

    /// Evaluate one request. `sandbox_active` must reflect whether the OS sandbox actually
    /// enforces the shell write boundary (`SandboxRuntime::enforces`), not just the preference.
    pub fn evaluate(&self, req: &PermissionRequest, sandbox_active: bool) -> Verdict {
        self.evaluate_in_mode(req, sandbox_active, self.mode())
    }

    pub(crate) fn evaluate_in_mode(
        &self,
        req: &PermissionRequest,
        sandbox_active: bool,
        mode: PermissionMode,
    ) -> Verdict {
        if let Some(r) = self.rules.iter().find(|r| r.effect == Effect::Deny && r.matches(req)) {
            return Verdict::Deny(format!("denied by {:?}-level rule `{} {}`", r.scope, r.action, r.resource));
        }
        if mode == PermissionMode::Beast {
            if req.protected {
                return Verdict::Deny("protected path is not writable in beast mode".into());
            }
            return Verdict::Allow(ResolvedBy::Mode);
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
            (PermissionMode::Ask, _) => Verdict::Ask,
            (PermissionMode::Auto, Risk::LocalWrite) => Verdict::Allow(ResolvedBy::Mode),
            (PermissionMode::Auto, Risk::Exec) if req.action == "shell.exec" && sandbox_active => {
                Verdict::Allow(ResolvedBy::Mode)
            }
            (PermissionMode::Auto, Risk::Exec) => Verdict::Classify,
            (PermissionMode::Auto, Risk::Critical) => Verdict::Ask,
            (PermissionMode::Beast, _) => unreachable!("Beast handled above"),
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

/// One Auto-mode subagent check (docs §5, K-090): delegating a `task`, or a subagent's returned
/// summary.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SubagentCheck {
    /// Parent session that owns the delegation (used for the classifier session id).
    pub session_id: SessionId,
    /// Subagent spec name.
    pub agent: String,
    /// Delegation prompt, or the original prompt for a return check.
    pub prompt: String,
    /// Present for the return check: the child's final summary.
    pub summary: Option<String>,
    /// Present when the delegation resumes an existing child session.
    pub resume: Option<SessionId>,
}

impl SubagentCheck {
    pub fn is_return(&self) -> bool {
        self.summary.is_some()
    }

    /// Adapt the check into a permission request so default/test approvers can review it.
    pub fn to_permission_request(&self) -> PermissionRequest {
        let (action, summary) = match &self.summary {
            Some(_) => ("subagent.return", format!("Subagent `{}` returned a summary", self.agent)),
            None => {
                let line: String = self.prompt.lines().next().unwrap_or_default().chars().take(200).collect();
                ("subagent.delegate", format!("Delegate a task to subagent `{}`: {line}", self.agent))
            }
        };
        PermissionRequest {
            id: PermissionRequestId::new("subagent-check"),
            session_id: self.session_id.clone(),
            tool_call_id: ToolCallId::new("subagent-check"),
            tool: "task".into(),
            action: action.into(),
            resource: self.agent.clone(),
            risk: Risk::Exec,
            protected: false,
            summary,
            subagent: None,
        }
    }
}

/// LLM-backed auto reviewer (docs §7.4). Sees only user messages + prior tool *calls*, never tool
/// outputs or the agent's own prose ("reasoning-blind"), to resist prompt injection.
#[async_trait]
pub trait AutoApprover: Send + Sync {
    async fn review(&self, request: &PermissionRequest, transcript: &[Message]) -> ClassifierVerdict;

    /// Auto-mode subagent delegation / return check (docs §5). Defaults to routing the check
    /// through [`Self::review`] so simple approvers keep working unchanged.
    async fn review_subagent(&self, check: &SubagentCheck, transcript: &[Message]) -> ClassifierVerdict {
        self.review(&check.to_permission_request(), transcript).await
    }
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
            protected: false,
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
                Rule::new(Effect::Deny, RuleScope::Global, "shell.exec", "rm *"),
                Rule::new(Effect::Allow, RuleScope::Session, "shell.exec", "*"),
            ],
        );
        for mode in [PermissionMode::Ask, PermissionMode::Auto, PermissionMode::Beast] {
            e.set_mode(mode);
            for isolated in [true, false] {
                assert!(matches!(e.evaluate(&req("shell.exec", "rm x", Risk::Exec), isolated), Verdict::Deny(_)));
            }
        }
        e.set_mode(PermissionMode::Auto);
        assert_eq!(e.evaluate(&req("shell.exec", "ls", Risk::Exec), false), Verdict::Allow(ResolvedBy::Rule));
    }

    #[test]
    fn net_fetch_bare_host_matches_url_host_only() {
        let rule = |resource: &str| Rule::new(Effect::Deny, RuleScope::Global, "net.fetch", resource);
        let matches = |resource: &str, url: &str| rule(resource).matches(&req("net.fetch", url, Risk::Exec));

        assert!(matches("api.github.com", "https://api.github.com/"));
        assert!(matches("api.github.com", "https://api.github.com/repos/rust-lang/rust"));
        assert!(matches("API.GitHub.com", "https://api.github.com/"));
        assert!(matches("*.github.com", "https://api.github.com/"));
        assert!(matches("*.github.com", "https://a.b.github.com/"));
        // Wildcards within a host label still work.
        assert!(matches("api.*.com", "https://api.github.com/"));
        // `*.example.com` matches subdomains only, like the web-fetch allowlist.
        assert!(!matches("*.github.com", "https://github.com/"));

        // Never a substring match: another host, suffix, path or query must not match.
        assert!(!matches("api.github.com", "https://api.github.com.evil.example/"));
        assert!(!matches("api.github.com", "https://evil.example/api.github.com"));
        assert!(!matches("api.github.com", "https://evil.example/?u=https://api.github.com/"));
        assert!(!matches("github.com", "https://api.github.com/"));
        assert!(!matches("*.github.com", "https://notgithub.com/"));
        assert!(!matches("api.github.com", "not a url"));
        assert!(!matches("api.github.com", "ftp://api.github.com/"));

        // Full-URL and explicit-wildcard patterns keep matching the whole URL.
        assert!(matches("https://api.github.com/*", "https://api.github.com/repos"));
        assert!(!matches("https://api.github.com/*", "https://api.github.com.evil.example/"));
        assert!(matches("*api.github.com*", "https://api.github.com/"));

        // Bare host matching is specific to `net.fetch`.
        assert!(!rule("api.github.com").matches(&req("net.search", "api.github.com", Risk::Exec)));
        assert!(!rule("api.github.com").matches(&req("shell.exec", "curl https://api.github.com/", Risk::Exec)));
    }

    #[test]
    fn last_layer_wins_for_allow_ask() {
        let e = PermissionEngine::new(
            PermissionMode::Ask,
            vec![
                Rule::new(Effect::Allow, RuleScope::Global, "fs.write", "*"),
                Rule::new(Effect::Ask, RuleScope::Project, "fs.write", "/etc/*"),
            ],
        );
        assert_eq!(e.evaluate(&req("fs.write", "/etc/hosts", Risk::LocalWrite), false), Verdict::Ask);
        assert_eq!(e.evaluate(&req("fs.write", "/tmp/x", Risk::LocalWrite), false), Verdict::Allow(ResolvedBy::Rule));
    }

    #[test]
    fn mode_defaults_and_sandbox_aware_auto() {
        let m = |mode| PermissionEngine::new(mode, vec![]);
        let w = req("fs.write", "/x", Risk::LocalWrite);
        let x = req("shell.exec", "make", Risk::Exec);
        let net = req("net.fetch", "https://example.com", Risk::Exec);
        let c = req("shell.exec", "rm -rf /", Risk::Critical);

        assert_eq!(m(PermissionMode::Ask).evaluate(&w, false), Verdict::Ask);
        assert_eq!(m(PermissionMode::Ask).evaluate(&x, true), Verdict::Ask);

        assert_eq!(m(PermissionMode::Auto).evaluate(&w, false), Verdict::Allow(ResolvedBy::Mode));
        assert_eq!(m(PermissionMode::Auto).evaluate(&x, true), Verdict::Allow(ResolvedBy::Mode));
        assert_eq!(m(PermissionMode::Auto).evaluate(&x, false), Verdict::Classify);
        assert_eq!(m(PermissionMode::Auto).evaluate(&net, true), Verdict::Classify);
        assert_eq!(m(PermissionMode::Auto).evaluate(&c, true), Verdict::Ask);

        assert_eq!(m(PermissionMode::Beast).evaluate(&w, false), Verdict::Allow(ResolvedBy::Mode));
        assert_eq!(m(PermissionMode::Beast).evaluate(&x, false), Verdict::Allow(ResolvedBy::Mode));
        assert_eq!(m(PermissionMode::Beast).evaluate(&c, false), Verdict::Allow(ResolvedBy::Mode));

        let mut protected = w.clone();
        protected.protected = true;
        assert!(matches!(m(PermissionMode::Beast).evaluate(&protected, false), Verdict::Deny(_)));
        assert!(matches!(
            m(PermissionMode::Beast).evaluate(&protected, false),
            Verdict::Deny(reason) if reason.contains("protected path")
        ));
    }

    #[test]
    fn beast_still_honors_deny_rules() {
        let e = PermissionEngine::new(
            PermissionMode::Beast,
            vec![Rule::new(Effect::Deny, RuleScope::Session, "shell.exec", "rm *")],
        );
        assert!(matches!(e.evaluate(&req("shell.exec", "rm x", Risk::Exec), false), Verdict::Deny(_)));
        assert_eq!(e.evaluate(&req("shell.exec", "ls", Risk::Exec), false), Verdict::Allow(ResolvedBy::Mode));
    }

    #[test]
    fn set_mode_updates_shared_slot_and_child_keeps_its_own() {
        let parent = PermissionEngine::new(PermissionMode::Ask, vec![]);
        let write = req("fs.write", "/x", Risk::LocalWrite);
        assert_eq!(parent.evaluate(&write, false), Verdict::Ask);

        let slot = parent.mode_slot();
        *slot.lock().unwrap_or_else(std::sync::PoisonError::into_inner) = PermissionMode::Auto;
        assert_eq!(parent.mode(), PermissionMode::Auto);
        assert_eq!(parent.evaluate(&write, false), Verdict::Allow(ResolvedBy::Mode));

        let child = parent.child(PermissionMode::Ask);
        parent.set_mode(PermissionMode::Beast);
        assert_eq!(parent.mode(), PermissionMode::Beast);
        assert_eq!(child.mode(), PermissionMode::Ask);
        assert_eq!(child.evaluate(&write, false), Verdict::Ask);

        let cloned = parent.clone();
        parent.set_mode(PermissionMode::Ask);
        assert_eq!(cloned.mode(), PermissionMode::Beast);
        assert_eq!(parent.mode(), PermissionMode::Ask);
    }
}
