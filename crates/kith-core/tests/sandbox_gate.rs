#![allow(clippy::unwrap_used, clippy::expect_used)]

//! The OS sandbox does not replace permission modes or the Auto reviewer.
//! Manual still asks, and Auto still classifies, whether the sandbox slot is off or on.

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
}

#[async_trait]
impl AutoApprover for CountingClassifier {
    async fn review(&self, _request: &PermissionRequest, _transcript: &[Message]) -> ClassifierVerdict {
        self.calls.fetch_add(1, Ordering::SeqCst);
        ClassifierVerdict::Block("blocked by the test classifier".into())
    }
}

async fn run(mode: PermissionMode, sandbox_on: bool, approver: Arc<dyn Approver>, auto: Option<Arc<dyn AutoApprover>>) {
    let provider = Arc::new(FakeProvider::new(vec![FakeOutcome::tool("c1", "bash", json!({"command": "make"}))]));
    let mut agent = Agent::new(provider, ToolRegistry::with_builtin(), approver, Arc::new(VecSink::default()));
    agent.auto = auto;
    if sandbox_on {
        *agent.sandbox.lock().unwrap() =
            SandboxRuntime::from_prefs(kith_protocol::owner::SandboxPrefs::default(), None, None, None);
    }
    let mut state = SessionState::new("s-sandbox", std::env::temp_dir(), PermissionEngine::new(mode, Vec::new()));
    let _ = agent.run_turn(&mut state, "build it".into(), CancellationToken::new()).await;
}

#[tokio::test]
async fn manual_still_asks_when_sandbox_is_off_or_on() {
    for sandbox_on in [false, true] {
        let asked = Arc::new(CountingApprover { asked: AtomicUsize::new(0) });
        run(PermissionMode::Manual, sandbox_on, Arc::clone(&asked) as Arc<dyn Approver>, None).await;
        assert_eq!(asked.asked.load(Ordering::SeqCst), 1, "sandbox_on={sandbox_on}");
    }
}

#[tokio::test]
async fn auto_still_classifies_when_sandbox_is_off_or_on() {
    for sandbox_on in [false, true] {
        let calls = Arc::new(CountingClassifier { calls: AtomicUsize::new(0) });
        let asked = Arc::new(CountingApprover { asked: AtomicUsize::new(0) });
        run(
            PermissionMode::Auto,
            sandbox_on,
            Arc::clone(&asked) as Arc<dyn Approver>,
            Some(Arc::clone(&calls) as Arc<dyn AutoApprover>),
        )
        .await;
        assert_eq!(calls.calls.load(Ordering::SeqCst), 1, "sandbox_on={sandbox_on}");
        assert_eq!(asked.asked.load(Ordering::SeqCst), 0, "sandbox_on={sandbox_on}");
    }
}
