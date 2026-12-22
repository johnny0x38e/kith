//! Run status line and thinking folding (K-174), as pure state so `just test` covers it.
//!
//! The phase comes from the session's events; elapsed time is counted by the view's one-second tick,
//! so it needs no wall clock (the browser build has no `Instant`).
#![cfg_attr(not(any(feature = "gpui", feature = "web")), allow(dead_code))]

use kith_protocol::config::ThinkingDisplay;
use kith_protocol::event::{AgentEvent, ItemDelta, ItemDone, ItemStart};

/// What a running session is doing now.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum Phase {
    Working,
    Thinking,
    Responding,
    Tool(String),
    WaitingApproval,
    WaitingAnswer,
    Compacting,
    Retrying,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(super) struct RunStatus {
    pub phase: Option<Phase>,
    /// Milliseconds spent in the current phase.
    pub elapsed_ms: u64,
    pub turn_elapsed_ms: u64,
    /// Milliseconds the latest thinking phase lasted, set when it ends.
    pub last_thinking_ms: Option<u64>,
}

impl RunStatus {
    /// Start from a snapshot's status string (`running`, `waiting_permission`, ...).
    pub(super) fn from_status(status: &str) -> Self {
        let phase = match status {
            "running" => Some(Phase::Working),
            "waiting_permission" => Some(Phase::WaitingApproval),
            _ => None,
        };
        Self { phase, elapsed_ms: 0, turn_elapsed_ms: 0, last_thinking_ms: None }
    }

    pub(super) fn is_running(&self) -> bool {
        self.phase.is_some()
    }

    pub(super) fn is_compacting(&self) -> bool {
        self.phase == Some(Phase::Compacting)
    }

    /// Show compacting immediately; the compact request can outlast the first event.
    pub(super) fn begin_compacting(&mut self) {
        self.set(Some(Phase::Compacting));
    }

    pub(super) fn finish_compacting(&mut self) {
        if self.is_compacting() {
            self.set(None);
        }
    }

    pub(super) fn tick(&mut self, delta_ms: u64) {
        if self.phase.is_some() {
            self.elapsed_ms = self.elapsed_ms.saturating_add(delta_ms);
            self.turn_elapsed_ms = self.turn_elapsed_ms.saturating_add(delta_ms);
        }
    }

    pub(super) fn elapsed_secs(&self) -> u64 {
        self.elapsed_ms / 1000
    }

    fn set(&mut self, phase: Option<Phase>) {
        if self.phase == phase {
            return;
        }
        if self.phase == Some(Phase::Thinking) {
            self.last_thinking_ms = Some(self.elapsed_ms);
        }
        self.phase = phase;
        self.elapsed_ms = 0;
    }

    pub(super) fn apply(&mut self, event: &AgentEvent) {
        let next = match event {
            AgentEvent::TurnStarted { .. } => {
                self.last_thinking_ms = None;
                self.turn_elapsed_ms = 0;
                Some(Phase::Working)
            }
            AgentEvent::ItemDelta { delta: ItemDelta::Thinking { .. }, .. } => Some(Phase::Thinking),
            AgentEvent::ItemDelta { delta: ItemDelta::Text { .. }, .. } => Some(Phase::Responding),
            AgentEvent::ItemDelta { delta: ItemDelta::ToolOutput { .. }, .. } => return,
            AgentEvent::ItemStarted { item: ItemStart::ToolCall { name, .. }, .. } => Some(Phase::Tool(name.clone())),
            AgentEvent::ItemStarted { item: ItemStart::Compaction, .. } => Some(Phase::Compacting),
            AgentEvent::ItemCompleted { item: ItemDone::ToolCall { .. } | ItemDone::Compaction { .. }, .. }
            | AgentEvent::PermissionResolved { .. }
            | AgentEvent::UserQuestionAnswered { .. } => Some(Phase::Working),
            AgentEvent::PermissionRequested { .. } => Some(Phase::WaitingApproval),
            AgentEvent::UserQuestionAsked { .. } => Some(Phase::WaitingAnswer),
            AgentEvent::RetryScheduled { .. } => Some(Phase::Retrying),
            AgentEvent::TurnFinished { .. } | AgentEvent::Error { .. } => None,
            _ => return,
        };
        self.set(next);
    }
}

/// How one block of thinking text is shown.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum ThinkingView {
    Full,
    Ticker,
    Collapsed,
}

/// `live` is true while the model is still thinking; `opened` is the owner's click on a folded line.
pub(super) fn thinking_view(display: ThinkingDisplay, live: bool, opened: bool) -> ThinkingView {
    match (display, live) {
        (ThinkingDisplay::Expanded, _) => ThinkingView::Full,
        (ThinkingDisplay::Collapse, true) => ThinkingView::Full,
        (ThinkingDisplay::Ticker, true) => ThinkingView::Ticker,
        (_, false) if opened => ThinkingView::Full,
        (_, false) => ThinkingView::Collapsed,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use kith_protocol::event::StopReason;
    use kith_protocol::ids::{ItemId, PermissionRequestId, ToolCallId};

    fn delta(delta: ItemDelta) -> AgentEvent {
        AgentEvent::ItemDelta { item_id: ItemId::new("i"), delta }
    }

    #[test]
    fn phases_follow_events_and_reset_the_timer() {
        let mut status = RunStatus::default();
        assert!(!status.is_running());
        status.apply(&AgentEvent::TurnStarted { turn: 1 });
        assert_eq!(status.phase, Some(Phase::Working));
        status.apply(&delta(ItemDelta::Thinking { text: "hm".into() }));
        status.tick(1000);
        status.apply(&delta(ItemDelta::Thinking { text: "m".into() }));
        status.tick(7000);
        assert_eq!((status.phase.clone(), status.elapsed_secs()), (Some(Phase::Thinking), 8));
        status.apply(&delta(ItemDelta::Text { text: "ok".into() }));
        assert_eq!(status.phase, Some(Phase::Responding));
        assert_eq!(status.last_thinking_ms, Some(8000));
        assert_eq!(status.elapsed_secs(), 0);
        status.apply(&AgentEvent::ItemStarted {
            item_id: ItemId::new("t"),
            item: ItemStart::ToolCall {
                tool_call_id: ToolCallId::new("c"),
                name: "shell".into(),
                input: Default::default(),
            },
        });
        assert_eq!(status.phase, Some(Phase::Tool("shell".into())));
        status.tick(3000);
        assert_eq!(status.elapsed_secs(), 3);
        assert_eq!(status.turn_elapsed_ms, 11_000);
        status.apply(&AgentEvent::PermissionResolved {
            request_id: PermissionRequestId::new("p"),
            tool_call_id: None,
            allowed: true,
            by: kith_protocol::event::ResolvedBy::Human,
            reply: None,
        });
        assert_eq!(status.phase, Some(Phase::Working));
        status.apply(&AgentEvent::ItemStarted { item_id: ItemId::new("c"), item: ItemStart::Compaction });
        assert_eq!(status.phase, Some(Phase::Compacting));
        status.begin_compacting();
        assert!(status.is_compacting());
        status.finish_compacting();
        assert!(!status.is_running());
        status.apply(&AgentEvent::TurnFinished { reason: StopReason::EndTurn });
        assert!(!status.is_running());
        status.tick(5000);
        assert_eq!(status.elapsed_ms, 0);
    }

    #[test]
    fn snapshot_status_seeds_the_phase() {
        assert_eq!(RunStatus::from_status("running").phase, Some(Phase::Working));
        assert_eq!(RunStatus::from_status("waiting_permission").phase, Some(Phase::WaitingApproval));
        assert!(!RunStatus::from_status("idle").is_running());
    }

    #[test]
    fn only_expanded_never_folds() {
        use ThinkingDisplay::*;
        assert_eq!(thinking_view(Expanded, true, false), ThinkingView::Full);
        assert_eq!(thinking_view(Expanded, false, false), ThinkingView::Full);
        assert_eq!(thinking_view(Collapse, true, false), ThinkingView::Full);
        assert_eq!(thinking_view(Collapse, false, false), ThinkingView::Collapsed);
        assert_eq!(thinking_view(Ticker, true, false), ThinkingView::Ticker);
        assert_eq!(thinking_view(Ticker, false, false), ThinkingView::Collapsed);
        assert_eq!(thinking_view(Ticker, false, true), ThinkingView::Full);
        assert_eq!(thinking_view(Collapse, false, true), ThinkingView::Full);
    }
}
