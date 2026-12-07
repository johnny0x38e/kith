use super::data::{ProfileKind, ToolStatus};
use super::i18n::t;
use gpui_kit::component::input::{InputEvent, TextareaState};
use gpui_kit::component::resizable::{h_resizable, resizable_panel};
use gpui_kit::component::{ActiveTheme as _, Theme, ThemeMode, h_flex};
use gpui_kit::*;
use std::collections::HashSet;
use std::time::Duration;

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum ApprovalState {
    Pending,
    Allowed { by_rule: bool },
    Denied,
}

pub struct AppView {
    pub(super) profile: ProfileKind,
    pub(super) session: [usize; 2],
    pub(super) drawer_open: [bool; 2],
    pub(super) drawer_tab: usize,
    pub(super) open_tools: HashSet<String>,
    pub(super) approval: [ApprovalState; 2],
    /// Set while an approved command is "running" (the prototype finishes it after a short delay).
    pub(super) approved_running: [bool; 2],
    pub(super) composer: Entity<TextareaState>,
    /// User messages typed in this run, per profile.
    pub(super) sent: [Vec<String>; 2],
    pub(super) chat_scroll: ScrollHandle,
    /// Scroll the conversation to its end on the next render (first paint, profile switch, new message).
    pub(super) stick_bottom: bool,
    _subscriptions: Vec<Subscription>,
}

impl AppView {
    pub fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        let composer =
            cx.new(|cx| TextareaState::new(window, cx).auto_grow(1, 6).placeholder(t("chat.composer.placeholder")));
        let enter = cx.subscribe_in(&composer, window, |this, _, event: &InputEvent, window, cx| {
            if let InputEvent::PressEnter { secondary: false, .. } = event {
                this.send_message(window, cx);
            }
        });

        let profile = match std::env::var("KITH_PROTO_PROFILE").as_deref() {
            Ok("daily") => ProfileKind::Daily,
            _ => ProfileKind::Coding,
        };
        let mut drawer_open = [ProfileKind::Coding.drawer_default_open(), ProfileKind::Daily.drawer_default_open()];
        match std::env::var("KITH_PROTO_DRAWER").as_deref() {
            Ok("open") => drawer_open = [true, true],
            Ok("closed") => drawer_open = [false, false],
            _ => {}
        }
        let drawer_tab = std::env::var("KITH_PROTO_TAB").ok().and_then(|v| v.parse().ok()).unwrap_or(0);
        let open_tools = std::env::var("KITH_PROTO_OPEN_TOOLS")
            .map(|v| v.split(',').filter(|s| !s.is_empty()).map(str::to_string).collect())
            .unwrap_or_default();
        let approval = match std::env::var("KITH_PROTO_APPROVAL").as_deref() {
            Ok("allowed") => ApprovalState::Allowed { by_rule: false },
            Ok("denied") => ApprovalState::Denied,
            _ => ApprovalState::Pending,
        };

        Self {
            profile,
            session: [0, 0],
            drawer_open,
            drawer_tab,
            open_tools,
            approval: [approval, approval],
            approved_running: [false, false],
            composer,
            sent: [Vec::new(), Vec::new()],
            chat_scroll: ScrollHandle::new(),
            stick_bottom: true,
            _subscriptions: vec![enter],
        }
    }

    pub(super) fn pi(&self) -> usize {
        self.profile.index()
    }

    pub(super) fn set_profile(&mut self, profile: ProfileKind, cx: &mut Context<Self>) {
        self.profile = profile;
        self.stick_bottom = true;
        cx.notify();
    }

    pub(super) fn toggle_tool(&mut self, id: &str, cx: &mut Context<Self>) {
        if !self.open_tools.remove(id) {
            self.open_tools.insert(id.to_string());
        }
        cx.notify();
    }

    pub(super) fn toggle_drawer(&mut self, cx: &mut Context<Self>) {
        let i = self.pi();
        self.drawer_open[i] = !self.drawer_open[i];
        cx.notify();
    }

    pub(super) fn toggle_theme(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let next = if cx.theme().is_dark() { ThemeMode::Light } else { ThemeMode::Dark };
        Theme::change(next, Some(window), cx);
    }

    pub(super) fn resolve_approval(&mut self, state: ApprovalState, cx: &mut Context<Self>) {
        let i = self.pi();
        self.approval[i] = state;
        if matches!(state, ApprovalState::Allowed { .. }) {
            self.approved_running[i] = true;
            cx.spawn(async move |this, cx| {
                cx.background_executor().timer(Duration::from_millis(2200)).await;
                this.update(cx, |this, cx| {
                    this.approved_running[i] = false;
                    cx.notify();
                })
                .ok();
            })
            .detach();
        }
        cx.notify();
    }

    pub(super) fn tool_status(&self, declared: ToolStatus, is_approval_gated: bool) -> ToolStatus {
        if !is_approval_gated {
            return declared;
        }
        let i = self.pi();
        match self.approval[i] {
            ApprovalState::Pending => ToolStatus::Waiting,
            ApprovalState::Denied => ToolStatus::Error,
            ApprovalState::Allowed { .. } if self.approved_running[i] => ToolStatus::Running,
            ApprovalState::Allowed { .. } => ToolStatus::Done,
        }
    }

    pub(super) fn send_message(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let text = self.composer.read(cx).value().trim().to_string();
        if text.is_empty() {
            return;
        }
        let i = self.pi();
        self.sent[i].push(text);
        self.stick_bottom = true;
        self.composer.update(cx, |state, cx| state.set_value("", window, cx));
        cx.notify();
    }
}

impl Render for AppView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.theme().clone();
        let drawer_open = self.drawer_open[self.pi()];
        h_flex().size_full().bg(theme.background).text_color(theme.foreground).child(
            h_resizable("main-split")
                .child(
                    resizable_panel()
                        .size(px(272.))
                        .size_range(px(220.)..px(360.))
                        .fixed()
                        .child(self.render_sidebar(cx)),
                )
                .child(resizable_panel().size_range(px(420.)..px(4000.)).child(self.render_main(window, cx)))
                .child(
                    resizable_panel()
                        .size(px(340.))
                        .size_range(px(280.)..px(560.))
                        .fixed()
                        .visible(drawer_open)
                        .child(self.render_drawer(cx)),
                ),
        )
    }
}
