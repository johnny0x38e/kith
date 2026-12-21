#![allow(clippy::unwrap_used, clippy::expect_used)]

//! Permission modes combined with the OS sandbox boundary:
//! - Ask still asks whether the sandbox is off, unavailable, or active.
//! - Auto allows shell commands without asking only when the sandbox actually enforces writes.
//! - Auto otherwise sends unsandboxed shell commands to the classifier (or asks when absent).

use async_trait::async_trait;
use kith_core::agent::{Agent, VecSink};
use kith_core::permission::{Approver, AutoApprover, ClassifierVerdict, PermissionEngine};
use kith_core::provider::{FakeOutcome, FakeProvider};
use kith_core::session::SessionState;
use kith_protocol::message::Message;
use kith_protocol::permission::{PermissionMode, PermissionReply, PermissionRequest};
use kith_tools::{SandboxRuntime, ToolRegistry};
use serde_json::json;
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use tokio_util::sync::CancellationToken;

struct CountingApprover {
    asked: AtomicUsize,
}

#[async_trait]
impl Approver for CountingApprover {
    async fn ask(&self, _request: PermissionRequest) -> PermissionReply {
        self.asked.fetch_add(1, Ordering::SeqCst);
        PermissionReply::Deny { reason: None }
    }
}

struct CountingClassifier {
    calls: AtomicUsize,
    verdict: ClassifierVerdict,
}

impl CountingClassifier {
    fn block() -> Self {
        Self { calls: AtomicUsize::new(0), verdict: ClassifierVerdict::Block("blocked by the test classifier".into()) }
    }

    #[cfg(unix)]
    fn allow() -> Self {
        Self { calls: AtomicUsize::new(0), verdict: ClassifierVerdict::Allow }
    }
}

#[async_trait]
impl AutoApprover for CountingClassifier {
    async fn review(&self, _request: &PermissionRequest, _transcript: &[Message]) -> ClassifierVerdict {
        self.calls.fetch_add(1, Ordering::SeqCst);
        self.verdict.clone()
    }
}

async fn run(
    mode: PermissionMode,
    sandbox: SandboxRuntime,
    approver: Arc<dyn Approver>,
    auto: Option<Arc<dyn AutoApprover>>,
) {
    let dir = tempfile::tempdir().unwrap();
    let provider = Arc::new(FakeProvider::new(vec![
        FakeOutcome::tool("c1", "shell", json!({"command": "make"})),
        FakeOutcome::text("done"),
    ]));
    let mut agent = Agent::new(provider, ToolRegistry::with_builtin(), approver, Arc::new(VecSink::default()));
    agent.auto = auto;
    *agent.sandbox.lock().unwrap() = sandbox;
    let mut state = SessionState::new("s-sandbox", dir.path(), PermissionEngine::new(mode, Vec::new()));
    let _ = agent.run_turn(&mut state, "build it".into(), CancellationToken::new()).await;
}

fn unavailable_sandbox() -> SandboxRuntime {
    SandboxRuntime::from_prefs(kith_protocol::config::SandboxPrefs::default(), None, None, None)
}

#[tokio::test]
async fn ask_still_asks_when_sandbox_is_off_or_unavailable() {
    for sandbox in [SandboxRuntime::off(), unavailable_sandbox()] {
        let asked = Arc::new(CountingApprover { asked: AtomicUsize::new(0) });
        run(PermissionMode::Ask, sandbox, Arc::clone(&asked) as Arc<dyn Approver>, None).await;
        assert_eq!(asked.asked.load(Ordering::SeqCst), 1);
    }
}

#[tokio::test]
async fn auto_classifies_when_sandbox_is_off_or_unavailable() {
    for sandbox in [SandboxRuntime::off(), unavailable_sandbox()] {
        let classifier = Arc::new(CountingClassifier::block());
        let asked = Arc::new(CountingApprover { asked: AtomicUsize::new(0) });
        run(
            PermissionMode::Auto,
            sandbox,
            Arc::clone(&asked) as Arc<dyn Approver>,
            Some(Arc::clone(&classifier) as Arc<dyn AutoApprover>),
        )
        .await;
        assert_eq!(classifier.calls.load(Ordering::SeqCst), 1);
        assert_eq!(asked.asked.load(Ordering::SeqCst), 0);
    }
}

#[cfg(unix)]
#[tokio::test]
async fn auto_allows_shell_without_classifier_when_sandbox_enforces() {
    use std::os::unix::fs::PermissionsExt;

    let dir = tempfile::tempdir().unwrap();
    let helper = dir.path().join("fake-sandbox-helper");
    std::fs::write(&helper, "#!/bin/sh\necho seatbelt\n").unwrap();
    std::fs::set_permissions(&helper, std::fs::Permissions::from_mode(0o755)).unwrap();
    let sandbox = SandboxRuntime {
        enabled: true,
        network: kith_protocol::config::SandboxNetwork::Restricted,
        helper: Some(helper),
        kith_home: None,
    };
    let classifier = Arc::new(CountingClassifier::allow());
    let asked = Arc::new(CountingApprover { asked: AtomicUsize::new(0) });
    run(
        PermissionMode::Auto,
        sandbox,
        Arc::clone(&asked) as Arc<dyn Approver>,
        Some(Arc::clone(&classifier) as Arc<dyn AutoApprover>),
    )
    .await;
    assert_eq!(classifier.calls.load(Ordering::SeqCst), 0);
    assert_eq!(asked.asked.load(Ordering::SeqCst), 0);
}
