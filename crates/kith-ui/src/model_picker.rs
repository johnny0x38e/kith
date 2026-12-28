//! Anchored model picker shared by the composer and model settings.
//!
//! Up to [`MODEL_PICKER_SEARCH_THRESHOLD`] options use a standard `PopupMenu` so every lightweight
//! dropdown in the app shares one surface, typography, and item rhythm. Beyond that threshold the
//! picker switches to a searchable `Command` inside an anchored `Popover`.

use std::rc::Rc;

use gpui_kit::component::button::Button;
use gpui_kit::component::command::{Command, CommandGroup, CommandItem, CommandState};
use gpui_kit::component::menu::{DropdownMenu as _, PopupMenuItem};
use gpui_kit::component::popover::Popover;
use gpui_kit::component::{ActiveTheme as _, IndexPath, Side, Sizable as _, h_flex};
use gpui_kit::{
    Anchor, App, AppContext as _, ElementId, Entity, Focusable as _, FontWeight, InteractiveElement as _, IntoElement,
    ParentElement as _, RenderOnce, SharedString, Styled as _, TestSupportExt as _, Window, div, px, transparent_black,
};

use super::app::AppView;
use super::i18n::t;
use super::provider_icon::provider_icon;
use super::settings::provider_name;
use super::theme::tokens::{self, KithTextStyle as _};
use crate::theme::KithTheme as _;

/// Show the search input once the picker has more than this many selectable options.
pub(super) const MODEL_PICKER_SEARCH_THRESHOLD: usize = 10;

/// Selected model target: `(provider_id, model_id)`, or `None` for the classifier follow option.
pub(super) type ModelTarget = Option<(String, String)>;
pub(super) type ModelSelectHandler = Rc<dyn Fn(ModelTarget, &mut Window, &mut App)>;

#[derive(Clone)]
pub(super) struct ModelPickerOption {
    pub(super) label: SharedString,
    pub(super) checked: bool,
    pub(super) target: ModelTarget,
}

#[derive(Clone)]
pub(super) struct ModelPickerGroup {
    pub(super) provider_id: Option<String>,
    pub(super) label: SharedString,
    pub(super) items: Vec<ModelPickerOption>,
}

#[derive(Default)]
struct ModelPickerSlot {
    command: Option<Entity<CommandState>>,
}

/// Anchored dropdown displaying models grouped by provider.
///
/// The search box appears only when the number of options exceeds [`MODEL_PICKER_SEARCH_THRESHOLD`].
#[derive(IntoElement)]
pub(super) struct ModelPickerPopover {
    id: ElementId,
    anchor: Anchor,
    trigger: Button,
    groups: Vec<ModelPickerGroup>,
    on_select: ModelSelectHandler,
    /// Composer picker keeps the popover open and shows thinking effort for the selected model.
    composer_effort: Option<gpui_kit::WeakEntity<AppView>>,
}

impl ModelPickerPopover {
    pub(super) fn new(
        id: impl Into<ElementId>,
        anchor: Anchor,
        trigger: Button,
        groups: Vec<ModelPickerGroup>,
        on_select: impl Fn(ModelTarget, &mut Window, &mut App) + 'static,
    ) -> Self {
        Self { id: id.into(), anchor, trigger, groups, on_select: Rc::new(on_select), composer_effort: None }
    }

    pub(super) fn with_composer_effort(mut self, view: gpui_kit::WeakEntity<AppView>) -> Self {
        self.composer_effort = Some(view);
        self
    }
}

pub(super) fn should_show_search(option_count: usize) -> bool {
    option_count > MODEL_PICKER_SEARCH_THRESHOLD
}

impl AppView {
    /// Collect selectable model groups, optionally prepending the follow-session choice.
    pub(super) fn model_picker_groups(
        &self,
        current: Option<&str>,
        include_session_follow: bool,
    ) -> Vec<ModelPickerGroup> {
        let prefs = &self.config.model;
        let mut groups = Vec::new();
        if include_session_follow {
            groups.push(ModelPickerGroup {
                provider_id: None,
                label: t("model-default"),
                items: vec![ModelPickerOption {
                    label: t("settings-model-follow-session"),
                    checked: current.is_none(),
                    target: None,
                }],
            });
        }
        for option in &self.providers.providers {
            if !(option.has_key || option.plan_account.is_some()) {
                continue;
            }
            let mut items = Vec::new();
            for item in &option.models {
                if !prefs.enabled(&option.id, &item.id, option.kind != "aggregator") {
                    continue;
                }
                let spec = format!("{}/{}", option.id, item.id);
                let label = item.display_name.as_ref().unwrap_or(&item.id).to_string().into();
                items.push(ModelPickerOption {
                    label,
                    checked: current == Some(spec.as_str()),
                    target: Some((option.id.clone(), item.id.clone())),
                });
            }
            if !items.is_empty() {
                groups.push(ModelPickerGroup {
                    provider_id: Some(option.id.clone()),
                    label: provider_name(&option.id),
                    items,
                });
            }
        }
        groups
    }
}

impl RenderOnce for ModelPickerPopover {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let option_count: usize = self.groups.iter().map(|group| group.items.len()).sum();
        let composer_effort = self.composer_effort.clone();
        if composer_effort.is_none() && !should_show_search(option_count) {
            let groups = self.groups;
            let on_select = self.on_select;
            return self
                .trigger
                .dropdown_menu_with_anchor(self.anchor, move |menu, _, _| {
                    let mut menu = menu
                        .check_side(Side::Right)
                        .min_w(px(236.))
                        .max_w(px(tokens::MODEL_PICKER_WIDTH))
                        .max_h(px(tokens::MODEL_PICKER_MAX_HEIGHT))
                        .scrollable(true);
                    if groups.is_empty() {
                        return menu.item(PopupMenuItem::label(t("model-empty")));
                    }
                    for (group_ix, group) in groups.iter().enumerate() {
                        if group_ix > 0 {
                            menu = menu.item(PopupMenuItem::separator());
                        }
                        let provider_id = group.provider_id.clone();
                        let group_label = group.label.clone();
                        menu = menu.item(
                            PopupMenuItem::element(move |_, cx| {
                                let mut row = h_flex()
                                    .items_center()
                                    .gap(px(tokens::SPACE_1_5))
                                    .text_caption()
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .text_color(cx.theme().kit().text_muted);
                                if let Some(pid) = provider_id.as_deref() {
                                    row = row.child(provider_icon(pid, 13.).text_color(cx.theme().kit().text_muted));
                                }
                                row.child(group_label.clone())
                            })
                            .disabled(true),
                        );
                        for item in &group.items {
                            let target = item.target.clone();
                            let on_select = on_select.clone();
                            let item_label = item.label.clone();
                            menu = menu.item(
                                PopupMenuItem::element(move |_, cx| {
                                    div()
                                        .flex_1()
                                        .min_w_0()
                                        .pl(px(tokens::SPACE_2))
                                        .truncate()
                                        .text_ui_small()
                                        .text_color(cx.theme().popover_foreground)
                                        .child(item_label.clone())
                                })
                                .accessibility_label(item.label.clone())
                                .checked(item.checked)
                                .on_click(move |_, window, cx| {
                                    on_select(target.clone(), window, cx);
                                }),
                            );
                        }
                    }
                    menu
                })
                .into_any_element();
        }

        let mut command_groups = Vec::with_capacity(self.groups.len());
        let mut targets: Vec<Vec<ModelTarget>> = Vec::with_capacity(self.groups.len());
        let mut checked_path = None;
        for (section_ix, group) in self.groups.into_iter().enumerate() {
            let mut items = Vec::with_capacity(group.items.len());
            let mut section_targets = Vec::with_capacity(group.items.len());
            let group_provider = group.provider_id.clone();
            let group_label = group.label.clone();
            for (row_ix, item) in group.items.into_iter().enumerate() {
                if item.checked && checked_path.is_none() {
                    checked_path = Some(IndexPath::new(row_ix).section(section_ix));
                }
                let mut cmd_item =
                    CommandItem::new().label(item.label).checked(item.checked).keywords([group_label.clone()]);
                if let Some(pid) = group_provider.as_deref() {
                    cmd_item = cmd_item.icon(provider_icon(pid, 14.));
                }
                items.push(cmd_item);
                section_targets.push(item.target);
            }
            command_groups.push(CommandGroup::new().label(group.label).items(items));
            targets.push(section_targets);
        }

        let targets = Rc::new(targets);
        let on_select = self.on_select;
        let slot_id: ElementId = SharedString::from(format!("model-picker-slot:{}", self.id)).into();
        let popover_id: ElementId = SharedString::from(format!("model-picker-popover:{}", self.id)).into();
        let slot = window.use_keyed_state(slot_id, cx, |_, _| ModelPickerSlot::default());
        let slot_for_close = slot.downgrade();
        let slot_for_content = slot.clone();

        Popover::new(popover_id)
            .rounded(px(tokens::CARD_RADIUS))
            .anchor(self.anchor)
            .p_0()
            .w(px(tokens::MODEL_PICKER_WIDTH))
            .trigger(self.trigger)
            .on_open_change(move |open, _, cx| {
                if !*open {
                    let _ = slot_for_close.update(cx, |slot, _| {
                        slot.command = None;
                    });
                }
            })
            .content(move |_, window, cx| {
                let popover = cx.entity().downgrade();
                let command_state = match slot_for_content.read(cx).command.clone() {
                    Some(state) => state,
                    None => {
                        let state = cx.new(|cx| CommandState::new(window, cx));
                        slot_for_content.update(cx, |slot, _| {
                            slot.command = Some(state.clone());
                        });
                        let weak_state = state.downgrade();
                        let weak_popover = popover.clone();
                        window.defer(cx, move |window, cx| {
                            let still_open = weak_popover.upgrade().is_some_and(|p| p.read(cx).is_open());
                            if !still_open {
                                return;
                            }
                            if let Some(state) = weak_state.upgrade() {
                                if let Some(path) = checked_path {
                                    state.update(cx, |state, cx| {
                                        state.set_selected_index(Some(path), window, cx);
                                    });
                                }
                                // On compact (mobile) viewports, focusing the search field would pop
                                // up the software keyboard as soon as the picker opens.
                                if !crate::mobile::state::is_compact_viewport(f32::from(window.viewport_size().width)) {
                                    state.focus_handle(cx).focus(window, cx);
                                }
                            }
                        });
                        state
                    }
                };

                let targets = targets.clone();
                let on_select = on_select.clone();
                let searchable = should_show_search(option_count);
                let mut command = Command::new(&command_state)
                    .bordered(false)
                    .bg(transparent_black())
                    .large()
                    .text_ui_small()
                    .searchable(searchable)
                    .max_h(px(tokens::MODEL_PICKER_MAX_HEIGHT))
                    .placeholder(t("model-search"))
                    .aria_label(t("settings-model-picker"))
                    .empty(|_, _, _| {
                        super::empty::empty_state_compact(gpui_kit::component::IconName::Search, t("model-empty"))
                    });
                for group in command_groups.clone() {
                    command = command.group(group);
                }
                let dismiss_on_select = composer_effort.is_none();
                let command = command.on_confirm(move |path, window, cx| {
                    let Some(chosen) = targets.get(path.section).and_then(|section| section.get(path.row)).cloned()
                    else {
                        return;
                    };
                    on_select(chosen, window, cx);
                    if dismiss_on_select && let Some(popover) = popover.upgrade() {
                        popover.update(cx, |state, cx| state.dismiss(window, cx));
                    }
                });
                let command = if searchable {
                    crate::focus::blur_on_outside_press(&command_state, command).into_any_element()
                } else {
                    command.into_any_element()
                };
                let mut panel =
                    gpui_kit::component::v_flex().id("model-picker-panel").test_support().w_full().child(command);
                if let Some(view) = composer_effort.clone()
                    && let Some(effort) = view.upgrade().and_then(|view| {
                        let spec = view.read(cx).active_model_spec()?;
                        super::chat::composer_effort_panel(view, &spec, window, cx)
                    })
                {
                    panel = panel.child(
                        div()
                            .w_full()
                            .border_t_1()
                            .border_color(cx.theme().kit().border_muted)
                            .px(px(tokens::SPACE_3))
                            .py(px(tokens::SPACE_3))
                            .child(effort),
                    );
                }
                panel
            })
            .into_any_element()
    }
}

#[cfg(all(test, feature = "ui-tests"))]
mod tests {
    use super::*;
    use crate::live::{UiCmd, UiUpdate};
    use crate::settings_config::SettingsTab;
    use futures::channel::mpsc;
    use gpui_kit as gpui;
    use gpui_kit::TestAppContext;
    use gpui_kit::component::WindowExt as _;
    use gpui_kit::test::TestWindowExt as _;
    use kith_client::{SessionSnapshot, SessionSummary};
    use kith_protocol::ids::{ProjectId, SessionId};
    use kith_protocol::provider::{ProviderModelInfo, ProviderOption, ProviderSettings};

    fn providers_with_models(count: usize) -> ProviderSettings {
        let models = (1..=count)
            .map(|i| ProviderModelInfo {
                id: format!("model-{i}"),
                display_name: Some(format!("Model {i}")),
                protocol: Some("chat".into()),
                context_window: 128_000,
                max_output: 8192,
                capabilities: Default::default(),
                custom: false,
                default_context_window: 128_000,
                default_max_output: 8192,
                detected_capabilities: Default::default(),
            })
            .collect();
        ProviderSettings {
            default: Some("deepseek/model-1".into()),
            providers: vec![ProviderOption {
                plan_account: None,
                id: "deepseek".into(),
                kind: "deepseek".into(),
                base_url: "https://api.deepseek.com/v1".into(),
                api_key_env: "DEEPSEEK_API_KEY".into(),
                models,
                has_key: true,
                selected: true,
                current_model: "model-1".into(),
                custom: false,
                editable: false,
                require_api_key: true,
                has_stored_key: true,
                key_from_env: false,
                supports_discovery: false,
            }],
        }
    }

    #[gpui::test]
    fn new_session_default_model_prefers_settings_default_over_providers_default(cx: &mut TestAppContext) {
        cx.update(gpui_kit::init);
        let (cmd_tx, _commands) = mpsc::unbounded();
        let (_update_tx, update_rx) = mpsc::unbounded::<(u64, UiUpdate)>();
        let mut app = None;
        let (_, cx) = cx.add_window_view(|window, cx| {
            let view = cx.new(|cx| AppView::new((cmd_tx, update_rx), window, cx));
            app = Some(view.clone());
            gpui_kit::base::Root::new(view, window, cx)
        });
        let app = app.expect("app view");
        cx.update(|window, cx| {
            window.activate_window();
            app.update(cx, |view, cx| {
                // No open session (draft): the settings-page default model must
                // win over the providers.toml default for the composer label
                // and for the model sent with StartSession.
                view.providers = providers_with_models(3);
                view.config.model.default = Some("deepseek/model-2".into());
                cx.notify();
            });
            window.render_frame(cx);
            assert_eq!(app.read(cx).active_model_spec().as_deref(), Some("deepseek/model-2"));

            // An explicit draft pick still wins over both defaults.
            app.update(cx, |view, cx| {
                view.draft_model = Some("deepseek/model-3".into());
                cx.notify();
            });
            window.render_frame(cx);
            assert_eq!(app.read(cx).active_model_spec().as_deref(), Some("deepseek/model-3"));
        });
    }

    #[test]
    fn search_threshold_requires_more_than_ten_options() {
        assert!(!should_show_search(0));
        assert!(!should_show_search(1));
        assert!(!should_show_search(10));
        assert!(should_show_search(11));
    }

    #[gpui::test]
    fn settings_model_picker_uses_popup_menu_up_to_ten(cx: &mut TestAppContext) {
        cx.update(gpui_kit::init);
        let (cmd_tx, mut commands) = mpsc::unbounded();
        let (_update_tx, update_rx) = mpsc::unbounded::<(u64, UiUpdate)>();
        let mut app = None;
        let (_, cx) = cx.add_window_view(|window, cx| {
            let view = cx.new(|cx| AppView::new((cmd_tx, update_rx), window, cx));
            app = Some(view.clone());
            gpui_kit::base::Root::new(view, window, cx)
        });
        let app = app.expect("app view");
        cx.update(|window, cx| {
            window.activate_window();
            app.update(cx, |view, cx| {
                view.providers = providers_with_models(10);
                view.open_settings_at(SettingsTab::Model, None, window, cx);
            });
            window.render_frame(cx);

            window.click("pick-default-model", cx);
            window.render_frame(cx);
            assert!(!window.has_active_dialog(cx));
            assert!(window.try_find("command").is_none());
            let menu_bounds = window.find("popup-menu").bounds();
            let trigger_bounds = window.find("pick-default-model").bounds();
            assert!(menu_bounds.top() >= trigger_bounds.bottom());

            // Escape closes the dropdown without closing the Settings modal.
            window.press("escape", cx);
        });
        cx.run_until_parked();
        cx.update(|window, cx| {
            window.render_frame(cx);
            assert!(window.try_find("popup-menu").is_none());
            assert!(app.read(cx).settings.is_some());

            // Reopen and choose the second model (index 0 is the group header, 1 is Model 1, 2 is Model 2).
            while commands.try_recv().is_ok() {}
            window.click("pick-default-model", cx);
            window.render_frame(cx);
            window.within("popup-menu").click(2usize, cx);
        });
        cx.run_until_parked();
        cx.update(|window, cx| {
            window.render_frame(cx);
            assert!(window.try_find("popup-menu").is_none());
            assert_eq!(app.read(cx).config.model.default.as_deref(), Some("deepseek/model-2"));
            let saved = std::iter::from_fn(|| commands.try_recv().ok())
                .any(|cmd| matches!(cmd, UiCmd::SaveConfig { dismiss: false, .. }));
            assert!(saved);
        });
    }

    #[gpui::test]
    fn settings_model_picker_shows_search_above_ten(cx: &mut TestAppContext) {
        cx.update(gpui_kit::init);
        let (cmd_tx, _commands) = mpsc::unbounded();
        let (_update_tx, update_rx) = mpsc::unbounded::<(u64, UiUpdate)>();
        let mut app = None;
        let (_, cx) = cx.add_window_view(|window, cx| {
            let view = cx.new(|cx| AppView::new((cmd_tx, update_rx), window, cx));
            app = Some(view.clone());
            gpui_kit::base::Root::new(view, window, cx)
        });
        let app = app.expect("app view");
        cx.update(|window, cx| {
            window.activate_window();
            app.update(cx, |view, cx| {
                view.providers = providers_with_models(11);
                view.open_settings_at(SettingsTab::Model, None, window, cx);
            });
            window.render_frame(cx);

            window.click("pick-default-model", cx);
            window.render_frame(cx);
            assert!(!window.has_active_dialog(cx));
            assert!(window.try_find("command").is_some());
        });
        cx.run_until_parked();
        cx.simulate_input("Model 11");
        cx.run_until_parked();
        cx.update(|window, cx| {
            window.render_frame(cx);

            // With 11 models, typing filters the list down to Model 11.
            assert!(window.try_find(IndexPath::new(0).section(0)).is_none());
            assert!(window.try_find(IndexPath::new(10).section(0)).is_some());

            window.press("enter", cx);
        });
        cx.run_until_parked();
        cx.update(|window, cx| {
            window.render_frame(cx);
            assert!(window.try_find("command").is_none());
            assert_eq!(app.read(cx).config.model.default.as_deref(), Some("deepseek/model-11"));
        });
    }

    #[gpui::test]
    fn composer_model_picker_opens_above_trigger_and_selects_model(cx: &mut TestAppContext) {
        cx.update(gpui_kit::init);
        let (cmd_tx, mut commands) = mpsc::unbounded();
        let (update_tx, update_rx) = mpsc::unbounded::<(u64, UiUpdate)>();
        let mut app = None;
        let (_, cx) = cx.add_window_view(|window, cx| {
            let view = cx.new(|cx| AppView::new((cmd_tx, update_rx), window, cx));
            app = Some(view.clone());
            gpui_kit::base::Root::new(view, window, cx)
        });
        let app = app.expect("app view");
        let session_id = SessionId::new("s-picker");
        let project_id = ProjectId::new("p-picker");
        let summary = SessionSummary {
            id: session_id.clone(),
            project_id: Some(project_id.clone()),
            title: Some("Picker".into()),
            title_generating: false,
            archived_at: None,
            pinned_at: None,
            cwd: None,
            model: Some("deepseek/model-1".into()),
            permission_mode: Default::default(),
            status: "idle".into(),
            pending_attention: false,
            last_event_seq: 0,
            created_at: 0,
            updated_at: 0,
        };
        let snapshot = SessionSnapshot {
            id: session_id.clone(),
            project_id: Some(project_id),
            title: Some("Picker".into()),
            title_generating: false,
            cwd: None,
            model: Some("deepseek/model-1".into()),
            permission_mode: Default::default(),
            status: "idle".into(),
            leaf_entry_id: None,
            last_event_seq: 0,
            generation: None,
            message_timestamps: vec![],
            truncated: false,
            history_cursor: None,
            history_outline: vec![],
            todo_items: None,
            messages: vec![],
            entries: vec![],
            usage: Default::default(),
            project_usage: Default::default(),
            pending_permissions: vec![],
            pending_questions: vec![],
            pending_memory_proposals: vec![],
            resolved_prompts: vec![],
            classifier_decisions: Default::default(),
            process_timings: Default::default(),
            shell_jobs: vec![],
        };
        update_tx.unbounded_send((0, UiUpdate::Sessions(vec![summary]))).unwrap();
        update_tx.unbounded_send((0, UiUpdate::Snapshot(Box::new(snapshot)))).unwrap();
        cx.run_until_parked();
        cx.update(|window, cx| {
            window.activate_window();
            app.update(cx, |view, cx| {
                view.providers = providers_with_models(3);
                cx.notify();
            });
            window.render_frame(cx);

            while commands.try_recv().is_ok() {}
            window.click("choose-model", cx);
            window.render_frame(cx);
            assert!(!window.has_active_dialog(cx));
            let menu_bounds = window.find("model-picker-panel").bounds();
            let trigger_bounds = window.find("choose-model").bounds();
            assert!(menu_bounds.bottom() <= trigger_bounds.top());

            window.within("model-picker-panel").click(IndexPath::new(1).section(0), cx);
        });
        cx.run_until_parked();
        cx.update(|window, cx| {
            window.render_frame(cx);
            assert!(window.try_find("model-picker-panel").is_some());
            let selected = std::iter::from_fn(|| commands.try_recv().ok()).any(|cmd| {
                matches!(
                    cmd,
                    UiCmd::SelectModel { id, provider, model }
                        if id == session_id && provider == "deepseek" && model == "model-2"
                )
            });
            assert!(selected);
        });
    }
}
