use super::dialogs::{SettingsEditor, cancel_button, confirm_delete};
use super::*;
use crate::session_actions::{dialog_action_button, dialog_actions, dialog_form};
use crate::theme::KithTheme as _;
use gpui_kit::component::command::{Command, CommandGroup, CommandItem, CommandState};
use gpui_kit::component::popover::Popover;
use gpui_kit::component::{IndexPath, Sizable as _};
use gpui_kit::{Anchor, Focusable as _, RenderOnce, transparent_black};
use kith_protocol::ids::RuleId;
use kith_protocol::permission::{Effect, PermissionRule, RuleInput};
use std::rc::Rc;

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum RuleCategory {
    ShellExec,
    FsRead,
    FsWrite,
    NetFetch,
    NetSearch,
    McpOrPlugin,
    Custom,
}

impl RuleCategory {
    const ALL: [Self; 7] = [
        Self::ShellExec,
        Self::FsRead,
        Self::FsWrite,
        Self::NetFetch,
        Self::NetSearch,
        Self::McpOrPlugin,
        Self::Custom,
    ];

    fn label_key(self) -> &'static str {
        match self {
            Self::ShellExec => "settings-rule-cat-shell",
            Self::FsRead => "settings-rule-cat-read",
            Self::FsWrite => "settings-rule-cat-write",
            Self::NetFetch => "settings-rule-cat-fetch",
            Self::NetSearch => "settings-rule-cat-search",
            Self::McpOrPlugin => "settings-rule-cat-mcp",
            Self::Custom => "settings-rule-cat-custom",
        }
    }

    fn builtin_action(self) -> Option<&'static str> {
        match self {
            Self::ShellExec => Some("shell.exec"),
            Self::FsRead => Some("fs.read"),
            Self::FsWrite => Some("fs.write"),
            Self::NetFetch => Some("net.fetch"),
            Self::NetSearch => Some("net.search"),
            Self::McpOrPlugin | Self::Custom => None,
        }
    }

    fn resource_placeholder_key(self) -> &'static str {
        match self {
            Self::ShellExec => "settings-rule-resource-shell",
            Self::FsRead => "settings-rule-resource-read",
            Self::FsWrite => "settings-rule-resource-write",
            Self::NetFetch => "settings-rule-resource-fetch",
            Self::NetSearch => "settings-rule-resource-search",
            Self::McpOrPlugin => "settings-rule-resource-mcp",
            Self::Custom => "settings-rule-resource-example",
        }
    }
}

#[derive(Clone, PartialEq, Eq)]
enum RuleToolChoice {
    All,
    Named(String),
    Manual,
}

pub(crate) struct RuleRow {
    category: RuleCategory,
    server_id: Option<String>,
    tool_choice: RuleToolChoice,
    manual_tool: Entity<InputState>,
    custom_action: Entity<InputState>,
    resource: Entity<InputState>,
}

pub(crate) struct RuleEditor {
    id: Option<RuleId>,
    scope: RuleScope,
    scope_id: Option<String>,
    effect: Effect,
    rows: Vec<RuleRow>,
    failure: Option<SharedString>,
    pub(crate) saving: bool,
}

#[derive(Default)]
struct PickerSlot {
    command: Option<Entity<CommandState>>,
}

#[derive(Clone)]
struct PickerOption {
    label: SharedString,
    value: String,
    checked: bool,
}

type RuleChoiceHandler = Rc<dyn Fn(String, &mut Window, &mut App)>;

#[derive(IntoElement)]
struct SearchableChoicePopover {
    id: ElementId,
    trigger: Button,
    placeholder: SharedString,
    empty_label: SharedString,
    options: Vec<PickerOption>,
    on_select: RuleChoiceHandler,
}

impl RenderOnce for SearchableChoicePopover {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let mut items = Vec::with_capacity(self.options.len());
        let mut values = Vec::with_capacity(self.options.len());
        let mut checked_path = None;
        for (row_ix, opt) in self.options.into_iter().enumerate() {
            if opt.checked && checked_path.is_none() {
                checked_path = Some(IndexPath::new(row_ix).section(0));
            }
            items.push(CommandItem::new().label(opt.label).checked(opt.checked));
            values.push(opt.value);
        }
        let values = Rc::new(values);
        let group = CommandGroup::new().items(items);
        let on_select = self.on_select;
        let placeholder = self.placeholder;
        let empty_label = self.empty_label;
        let slot_id: ElementId = SharedString::from(format!("rule-picker-slot:{}", self.id)).into();
        let popover_id: ElementId = SharedString::from(format!("rule-picker-popover:{}", self.id)).into();
        let slot = window.use_keyed_state(slot_id, cx, |_, _| PickerSlot::default());
        let slot_for_close = slot.downgrade();
        let slot_for_content = slot.clone();

        Popover::new(popover_id)
            .rounded(px(tokens::CARD_RADIUS))
            .anchor(Anchor::BottomLeft)
            .p_0()
            .w(px(280.))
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
                                if !crate::mobile::state::is_compact_viewport(f32::from(window.viewport_size().width)) {
                                    state.focus_handle(cx).focus(window, cx);
                                }
                            }
                        });
                        state
                    }
                };

                let values = values.clone();
                let on_select = on_select.clone();
                let empty_label = empty_label.clone();
                let command = Command::new(&command_state)
                    .bordered(false)
                    .bg(transparent_black())
                    .large()
                    .text_ui_small()
                    .searchable(true)
                    .max_h(px(240.))
                    .placeholder(placeholder.clone())
                    .empty(move |_, _, _| crate::empty::empty_state_compact(IconName::Search, empty_label.clone()))
                    .group(group.clone())
                    .on_confirm(move |path, window, cx| {
                        let Some(chosen) = values.get(path.row).cloned() else {
                            return;
                        };
                        on_select(chosen, window, cx);
                        if let Some(popover) = popover.upgrade() {
                            popover.update(cx, |state, cx| state.dismiss(window, cx));
                        }
                    });
                crate::focus::blur_on_outside_press(&command_state, command)
            })
    }
}

fn effect_key(effect: Effect) -> &'static str {
    match effect {
        Effect::Allow => "settings-rule-allow",
        Effect::Ask => "settings-rule-ask",
        Effect::Deny => "settings-rule-deny",
    }
}

fn selectable_plugins(plugins: &[kith_client::PluginSummary]) -> Vec<&kith_client::PluginSummary> {
    plugins.iter().filter(|p| p.runtime != "builtin" && p.id != kith_protocol::plugins::MEMORY).collect()
}

fn match_plugin_action<'a>(
    action: &'a str,
    plugins: &'a [kith_client::PluginSummary],
) -> Option<(&'a kith_client::PluginSummary, &'a str)> {
    // Prefer longest matching plugin id so ids containing dots (e.g. `mcp.test`) match accurately.
    let mut best: Option<(&kith_client::PluginSummary, &str)> = None;
    for plugin in selectable_plugins(plugins) {
        if let Some(rest) = action.strip_prefix(plugin.id.as_str()).and_then(|s| s.strip_prefix('.'))
            && !rest.is_empty()
            && best.is_none_or(|(prev, _)| plugin.id.len() > prev.id.len())
        {
            best = Some((plugin, rest));
        }
    }
    best
}

fn format_rule_action(action: &str, plugins: &[kith_client::PluginSummary]) -> String {
    match action {
        "shell.exec" => t("settings-rule-cat-shell").to_string(),
        "fs.read" => t("settings-rule-cat-read").to_string(),
        "fs.write" => t("settings-rule-cat-write").to_string(),
        "net.fetch" => t("settings-rule-cat-fetch").to_string(),
        "net.search" => t("settings-rule-cat-search").to_string(),
        other => {
            if let Some((plugin, suffix)) = match_plugin_action(other, plugins) {
                if suffix == "*" {
                    format!("{} · {}", plugin.name, t("settings-rule-tool-all"))
                } else {
                    format!("{} · {suffix}", plugin.name)
                }
            } else {
                other.to_owned()
            }
        }
    }
}

fn rule_row(
    window: &mut Window,
    cx: &mut Context<AppView>,
    plugins: &[kith_client::PluginSummary],
    action: &str,
    resource: &str,
) -> RuleRow {
    let (category, server_id, tool_choice, manual_val, custom_val) = match action {
        "" | "shell.exec" => (RuleCategory::ShellExec, None, RuleToolChoice::All, "", ""),
        "fs.read" => (RuleCategory::FsRead, None, RuleToolChoice::All, "", ""),
        "fs.write" => (RuleCategory::FsWrite, None, RuleToolChoice::All, "", ""),
        "net.fetch" => (RuleCategory::NetFetch, None, RuleToolChoice::All, "", ""),
        "net.search" => (RuleCategory::NetSearch, None, RuleToolChoice::All, "", ""),
        other => {
            if let Some((plugin, suffix)) = match_plugin_action(other, plugins) {
                let choice = if suffix == "*" {
                    (RuleToolChoice::All, "")
                } else if plugin.tools.iter().any(|tool| tool == other) {
                    (RuleToolChoice::Named(suffix.to_owned()), "")
                } else {
                    (RuleToolChoice::Manual, suffix)
                };
                (RuleCategory::McpOrPlugin, Some(plugin.id.clone()), choice.0, choice.1, "")
            } else {
                (RuleCategory::Custom, None, RuleToolChoice::All, "", other)
            }
        }
    };

    let manual_tool = cx.new(|cx| InputState::new(window, cx).placeholder(t("settings-rule-tool-name-placeholder")));
    if !manual_val.is_empty() {
        manual_tool.update(cx, |input, cx| input.set_value(manual_val, window, cx));
    }
    let custom_action = cx.new(|cx| InputState::new(window, cx).placeholder(t("settings-rule-action-example")));
    if !custom_val.is_empty() {
        custom_action.update(cx, |input, cx| input.set_value(custom_val, window, cx));
    }
    let resource_input = cx.new(|cx| InputState::new(window, cx).placeholder(t(category.resource_placeholder_key())));
    if !resource.is_empty() {
        resource_input.update(cx, |input, cx| input.set_value(resource, window, cx));
    }
    RuleRow { category, server_id, tool_choice, manual_tool, custom_action, resource: resource_input }
}

impl RuleRow {
    fn resolved_action(&self, cx: &App) -> Option<String> {
        match self.category {
            RuleCategory::McpOrPlugin => {
                let server = self.server_id.as_deref().map(str::trim).filter(|s| !s.is_empty())?;
                match &self.tool_choice {
                    RuleToolChoice::All => Some(format!("{server}.*")),
                    RuleToolChoice::Named(tool) => Some(format!("{server}.{tool}")),
                    RuleToolChoice::Manual => {
                        let raw = self.manual_tool.read(cx).value().trim().to_owned();
                        if raw.is_empty() {
                            None
                        } else if raw.starts_with(&format!("{server}.")) {
                            Some(raw)
                        } else {
                            Some(format!("{server}.{raw}"))
                        }
                    }
                }
            }
            RuleCategory::Custom => {
                let val = self.custom_action.read(cx).value().trim().to_owned();
                (!val.is_empty()).then_some(val)
            }
            builtin => builtin.builtin_action().map(str::to_owned),
        }
    }
}

impl AppView {
    /// Open the rule editor for a new rule. `project` pins the new rule to that project's
    /// scope; `None` keeps the global default used by the Permissions tab.
    fn add_rule_for_project(
        &mut self,
        project: Option<kith_protocol::ids::ProjectId>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let plugins = self.plugins.clone();
        let row = rule_row(window, cx, &plugins, "", "");
        let Some(page) = &mut self.settings else { return };
        page.rule_editor = Some(RuleEditor {
            id: None,
            scope: if project.is_some() { RuleScope::Project } else { RuleScope::Global },
            scope_id: project.map(|id| id.as_str().to_owned()),
            effect: Effect::Deny,
            rows: vec![row],
            failure: None,
            saving: false,
        });
        self.open_settings_editor(
            SettingsEditor::Rule,
            t("settings-rule-add"),
            |view, cx| {
                let Some(editor) = view.settings.as_ref().and_then(|page| page.rule_editor.as_ref()) else {
                    return div().into_any_element();
                };
                let theme = cx.theme().clone();
                view.rule_form(editor, &theme, &theme.kit(), cx)
            },
            |view| {
                if let Some(page) = &mut view.settings {
                    if page.rule_editor.as_ref().is_some_and(|editor| editor.saving) {
                        return false;
                    }
                    page.rule_editor = None;
                }
                true
            },
            window,
            cx,
        );
    }

    fn edit_rule(&mut self, rule: Option<&PermissionRule>, window: &mut Window, cx: &mut Context<Self>) {
        let plugins = self.plugins.clone();
        let row = rule_row(
            window,
            cx,
            &plugins,
            rule.map_or("", |rule| rule.action.as_str()),
            rule.map_or("", |rule| rule.resource.as_str()),
        );
        let Some(page) = &mut self.settings else { return };
        page.rule_editor = Some(RuleEditor {
            id: rule.map(|r| r.id.clone()),
            scope: rule.map_or(RuleScope::Global, |r| r.scope),
            scope_id: rule.and_then(|r| r.scope_id.clone()),
            effect: rule.map_or(Effect::Deny, |r| r.effect),
            rows: vec![row],
            failure: None,
            saving: false,
        });
        self.open_settings_editor(
            SettingsEditor::Rule,
            t(if rule.is_some() { "settings-rule-edit-title" } else { "settings-rule-add" }),
            |view, cx| {
                let Some(editor) = view.settings.as_ref().and_then(|page| page.rule_editor.as_ref()) else {
                    return div().into_any_element();
                };
                let theme = cx.theme().clone();
                view.rule_form(editor, &theme, &theme.kit(), cx)
            },
            |view| {
                if let Some(page) = &mut view.settings {
                    if page.rule_editor.as_ref().is_some_and(|editor| editor.saving) {
                        return false;
                    }
                    page.rule_editor = None;
                }
                true
            },
            window,
            cx,
        );
    }

    fn change_rule(&mut self, cx: &mut Context<Self>, change: impl FnOnce(&mut RuleEditor)) {
        if let Some(editor) = self.settings.as_mut().and_then(|page| page.rule_editor.as_mut())
            && !editor.saving
        {
            change(editor);
            editor.failure = None;
            cx.notify();
        }
    }

    fn set_rule_row_category(
        &mut self,
        index: usize,
        category: RuleCategory,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let current_resource = {
            let Some(editor) = self.settings.as_ref().and_then(|page| page.rule_editor.as_ref()) else { return };
            if editor.saving {
                return;
            }
            let Some(row) = editor.rows.get(index) else { return };
            row.resource.read(cx).value().to_string()
        };
        let next_resource =
            cx.new(|cx| InputState::new(window, cx).placeholder(t(category.resource_placeholder_key())));
        if !current_resource.is_empty() {
            next_resource.update(cx, |input, cx| input.set_value(current_resource, window, cx));
        }
        let default_server = if category == RuleCategory::McpOrPlugin {
            selectable_plugins(&self.plugins).first().map(|p| p.id.clone())
        } else {
            None
        };
        if let Some(editor) = self.settings.as_mut().and_then(|page| page.rule_editor.as_mut())
            && let Some(row) = editor.rows.get_mut(index)
        {
            row.category = category;
            row.resource = next_resource;
            if category == RuleCategory::McpOrPlugin && row.server_id.is_none() {
                row.server_id = default_server;
                row.tool_choice = RuleToolChoice::All;
            }
            editor.failure = None;
            cx.notify();
        }
    }

    fn add_rule_row(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let plugins = self.plugins.clone();
        let row = rule_row(window, cx, &plugins, "", "");
        let Some(editor) = self.settings.as_mut().and_then(|page| page.rule_editor.as_mut()) else { return };
        if editor.saving {
            return;
        }
        editor.rows.push(row);
        cx.notify();
    }

    fn remove_rule_row(&mut self, index: usize, cx: &mut Context<Self>) {
        if let Some(editor) = self.settings.as_mut().and_then(|page| page.rule_editor.as_mut())
            && !editor.saving
            && editor.rows.len() > 1
            && index < editor.rows.len()
        {
            editor.rows.remove(index);
            cx.notify();
        }
    }

    fn save_rule(&mut self, cx: &mut Context<Self>) {
        let Some(page) = &mut self.settings else { return };
        let Some(editor) = &mut page.rule_editor else { return };
        if editor.saving {
            return;
        }
        let mut invalid = editor.rows.is_empty() || (editor.scope != RuleScope::Global && editor.scope_id.is_none());
        let mut inputs = Vec::with_capacity(editor.rows.len());
        for row in &editor.rows {
            let Some(action) = row.resolved_action(cx) else {
                invalid = true;
                break;
            };
            let raw_resource = row.resource.read(cx).value().trim().to_owned();
            let resource = if raw_resource.is_empty() && row.category == RuleCategory::McpOrPlugin {
                "*".to_owned()
            } else {
                raw_resource
            };
            if resource.is_empty() {
                invalid = true;
                break;
            }
            inputs.push(RuleInput {
                scope: editor.scope,
                scope_id: editor.scope_id.clone(),
                effect: editor.effect,
                action,
                resource,
            });
        }
        let duplicate = inputs.iter().enumerate().any(|(index, input)| {
            inputs[index + 1..].iter().any(|other| {
                other.effect == input.effect
                    && other.scope == input.scope
                    && other.scope_id == input.scope_id
                    && other.action == input.action
                    && other.resource == input.resource
            }) || self.rules.iter().any(|rule| {
                Some(&rule.id) != editor.id.as_ref()
                    && rule.effect == input.effect
                    && rule.scope == input.scope
                    && rule.scope_id == input.scope_id
                    && rule.action == input.action
                    && rule.resource == input.resource
            })
        });
        if invalid {
            editor.failure = Some(t("settings-rule-invalid"));
        } else if duplicate {
            editor.failure = Some(t("settings-rule-duplicate"));
        } else if self.cmd_tx.unbounded_send(UiCmd::SaveRules(editor.id.clone(), inputs)).is_err() {
            editor.failure = Some(t("settings-link-closed"));
        } else {
            editor.failure = None;
            editor.saving = true;
        }
        cx.notify();
    }

    fn rule_form(&self, editor: &RuleEditor, theme: &Theme, kit: &KithTokens, cx: &mut Context<Self>) -> AnyElement {
        let effects = [Effect::Deny, Effect::Ask, Effect::Allow]
            .into_iter()
            .map(|effect| {
                choice(
                    t(effect_key(effect)),
                    editor.effect == effect,
                    cx.listener(move |this, _, _, cx| {
                        this.change_rule(cx, |e| e.effect = effect);
                    }),
                )
            })
            .collect();
        let multiple = editor.rows.len() > 1;
        let plugins = selectable_plugins(&self.plugins);
        let mut list = v_flex().w_full().min_w_0().gap(px(tokens::SPACE_2));

        for (index, row) in editor.rows.iter().enumerate() {
            let cat_choices = RuleCategory::ALL
                .into_iter()
                .map(|cat| {
                    choice(
                        t(cat.label_key()),
                        row.category == cat,
                        cx.listener(move |this, _, window, cx| {
                            this.set_rule_row_category(index, cat, window, cx);
                        }),
                    )
                })
                .collect();
            let cat_picker = if editor.saving {
                dropdown_trigger(("rule-category", index), t(row.category.label_key()), kit)
                    .disabled(true)
                    .into_any_element()
            } else {
                settings_choice_button(("rule-category", index), t(row.category.label_key()), cat_choices, kit)
            };

            let mut top_line =
                h_flex().w_full().min_w_0().items_center().justify_between().gap(px(tokens::SPACE_2)).child(cat_picker);
            if multiple {
                top_line = top_line.child(
                    settings_icon_button(("rule-remove-row", index), IconName::Close, t("settings-rule-remove-row"))
                        .disabled(editor.saving)
                        .on_click(cx.listener(move |this, _, _, cx| this.remove_rule_row(index, cx))),
                );
            }

            let mut card = v_flex()
                .w_full()
                .min_w_0()
                .gap(px(tokens::SPACE_2))
                .p(px(tokens::SPACE_2))
                .rounded(px(tokens::CONTROL_RADIUS))
                .border_1()
                .border_color(kit.border_muted)
                .child(top_line);

            if row.category == RuleCategory::McpOrPlugin {
                let selected_plugin = row.server_id.as_deref().and_then(|id| plugins.iter().find(|p| p.id == id));
                let server_label: SharedString = selected_plugin
                    .map(|p| p.name.clone().into())
                    .or_else(|| row.server_id.clone().map(Into::into))
                    .unwrap_or_else(|| t("settings-rule-server-placeholder"));
                let server_options: Vec<PickerOption> = plugins
                    .iter()
                    .map(|p| PickerOption {
                        label: p.name.clone().into(),
                        value: p.id.clone(),
                        checked: row.server_id.as_deref() == Some(p.id.as_str()),
                    })
                    .collect();
                let view_for_server = cx.entity().downgrade();
                let server_picker: AnyElement = if editor.saving {
                    dropdown_trigger(("rule-server", index), server_label, kit).disabled(true).into_any_element()
                } else {
                    SearchableChoicePopover {
                        id: ("rule-server-picker", index).into(),
                        trigger: dropdown_trigger(("rule-server", index), server_label, kit),
                        placeholder: t("settings-rule-server-search"),
                        empty_label: t("settings-rule-server-empty"),
                        options: server_options,
                        on_select: Rc::new(move |server_id, _, cx| {
                            let _ = view_for_server.update(cx, |this, cx| {
                                this.change_rule(cx, |e| {
                                    if let Some(r) = e.rows.get_mut(index) {
                                        r.server_id = Some(server_id.clone());
                                        r.tool_choice = RuleToolChoice::All;
                                    }
                                });
                            });
                        }),
                    }
                    .into_any_element()
                };

                let tool_label: SharedString = match &row.tool_choice {
                    RuleToolChoice::All => t("settings-rule-tool-all"),
                    RuleToolChoice::Named(name) => name.clone().into(),
                    RuleToolChoice::Manual => t("settings-rule-tool-manual"),
                };
                let mut tool_options = vec![PickerOption {
                    label: t("settings-rule-tool-all"),
                    value: "__all__".into(),
                    checked: row.tool_choice == RuleToolChoice::All,
                }];
                if let Some(plugin) = selected_plugin {
                    let prefix = format!("{}.", plugin.id);
                    for tool_name in &plugin.tools {
                        let short = tool_name.strip_prefix(&prefix).unwrap_or(tool_name.as_str()).to_owned();
                        let checked = matches!(&row.tool_choice, RuleToolChoice::Named(n) if n == &short);
                        tool_options.push(PickerOption { label: short.clone().into(), value: short, checked });
                    }
                }
                tool_options.push(PickerOption {
                    label: t("settings-rule-tool-manual"),
                    value: "__manual__".into(),
                    checked: row.tool_choice == RuleToolChoice::Manual,
                });
                let view_for_tool = cx.entity().downgrade();
                let tool_picker: AnyElement = if editor.saving || row.server_id.is_none() {
                    dropdown_trigger(("rule-tool", index), tool_label, kit).disabled(true).into_any_element()
                } else {
                    SearchableChoicePopover {
                        id: ("rule-tool-picker", index).into(),
                        trigger: dropdown_trigger(("rule-tool", index), tool_label, kit),
                        placeholder: t("settings-rule-tool-search"),
                        empty_label: t("settings-rule-tool-manual"),
                        options: tool_options,
                        on_select: Rc::new(move |val, _, cx| {
                            let _ = view_for_tool.update(cx, |this, cx| {
                                this.change_rule(cx, |e| {
                                    if let Some(r) = e.rows.get_mut(index) {
                                        r.tool_choice = match val.as_str() {
                                            "__all__" => RuleToolChoice::All,
                                            "__manual__" => RuleToolChoice::Manual,
                                            other => RuleToolChoice::Named(other.to_owned()),
                                        };
                                    }
                                });
                            });
                        }),
                    }
                    .into_any_element()
                };

                card = card.child(
                    h_flex()
                        .w_full()
                        .min_w_0()
                        .flex_wrap()
                        .items_center()
                        .gap(px(tokens::SPACE_2))
                        .child(server_picker)
                        .child(tool_picker),
                );
                if row.tool_choice == RuleToolChoice::Manual {
                    card = card.child(
                        crate::focus::attach_outside_blur(div().w_full().min_w_0(), &row.manual_tool)
                            .child(Input::new(&row.manual_tool).disabled(editor.saving)),
                    );
                }
            } else if row.category == RuleCategory::Custom {
                card = card.child(
                    crate::focus::attach_outside_blur(div().w_full().min_w_0(), &row.custom_action)
                        .child(Input::new(&row.custom_action).disabled(editor.saving)),
                );
            }

            card = card.child(
                v_flex()
                    .w_full()
                    .min_w_0()
                    .gap(px(tokens::SPACE_1))
                    .child(div().text_caption().text_color(kit.text_muted).child(t("settings-rule-resource")))
                    .child(
                        crate::focus::attach_outside_blur(div().w_full().min_w_0(), &row.resource)
                            .child(Input::new(&row.resource).disabled(editor.saving)),
                    ),
            );
            list = list.child(card);
        }

        let body = v_flex()
            .id("rule-editor-dialog")
            .test_support()
            .w_full()
            .min_w_0()
            .gap(px(tokens::SPACE_2))
            .child(settings_row(
                theme,
                t("settings-rule-effect"),
                None,
                if editor.saving {
                    dropdown_trigger("rule-effect", t(effect_key(editor.effect)), kit).disabled(true).into_any_element()
                } else {
                    settings_choice_button("rule-effect", t(effect_key(editor.effect)), effects, kit)
                },
            ))
            .child(list)
            .when_some(editor.failure.clone(), |form, message| {
                form.child(crate::error_ui::field_message("rule-validation", message, theme))
            })
            .when_some(self.settings.as_ref().and_then(|page| page.editor_failure.clone()), |form, error| {
                form.child(crate::error_ui::error_inline_note("rule-save-error", error.into(), theme))
            });
        let actions = dialog_actions()
            .justify_between()
            .child(
                dialog_action_button(Button::new("rule-add-row"))
                    .ghost()
                    .icon(IconName::Plus)
                    .label(t("settings-rule-add-row"))
                    .disabled(editor.saving)
                    .on_click(cx.listener(|this, _, window, cx| this.add_rule_row(window, cx))),
            )
            .child(
                h_flex()
                    .gap(px(tokens::SPACE_2))
                    .child(cancel_button("rule-cancel", t("settings-rule-cancel"), editor.saving))
                    .child(
                        dialog_action_button(Button::new("rule-save"))
                            .disabled(editor.saving)
                            .primary()
                            .label(t("settings-rule-save"))
                            .on_click(cx.listener(|this, _, _, cx| this.save_rule(cx))),
                    ),
            );
        dialog_form(body, actions)
    }

    pub(super) fn rules_card(&self, theme: &Theme, kit: &KithTokens, cx: &mut Context<Self>) -> AnyElement {
        let editing = self.settings.as_ref().and_then(|page| page.rule_editor.as_ref());
        let add = editing.is_none().then(|| {
            action_button(Button::new("rule-add"))
                .icon(IconName::Plus)
                .label(t("settings-rule-add"))
                .on_click(cx.listener(|this, _, window, cx| this.edit_rule(None, window, cx)))
                .into_any_element()
        });
        let mut rows = Vec::new();
        let title = h_flex()
            .items_center()
            .gap(px(tokens::SPACE_1))
            .child(t("settings-rules"))
            .child(settings_hint(t("settings-rule-hint"), theme));
        // This tab manages global rules only; project rules live on the project detail
        // Permissions tab and session rules on the approval card.
        let global_rules: Vec<&PermissionRule> =
            self.rules.iter().filter(|rule| rule.scope == RuleScope::Global).collect();
        if global_rules.is_empty() {
            rows.push(settings_empty_row(IconName::Inbox, t("settings-rules-empty")));
        }
        for (index, rule) in global_rules.iter().enumerate() {
            let id = rule.id.clone();
            let edit_id = id.clone();
            let action_label = format_rule_action(&rule.action, &self.plugins);
            let title = format!("{} · {action_label}", t(effect_key(rule.effect)));
            let detail = rule.resource.clone();
            let delete_description = format!("{title}\n{detail}");
            let controls = h_flex()
                .gap(px(tokens::SPACE_1))
                .child(
                    settings_icon_button(
                        ("edit-rule", index),
                        gpui_kit::assets::IconName::Pencil,
                        t("settings-rule-edit"),
                    )
                    .disabled(editing.is_some())
                    .on_click(cx.listener(move |this, _, window, cx| {
                        if let Some(rule) = this.rules.iter().find(|r| r.id == edit_id).cloned() {
                            this.edit_rule(Some(&rule), window, cx);
                        }
                    })),
                )
                .child(
                    settings_icon_button(
                        ("delete-rule", index),
                        gpui_kit::assets::IconName::Trash,
                        t("settings-rule-delete"),
                    )
                    .disabled(editing.is_some())
                    .on_click(cx.listener(move |_, _, window, cx| {
                        let id = id.clone();
                        confirm_delete(
                            t("settings-rule-delete-title"),
                            delete_description.clone().into(),
                            window,
                            cx,
                            move |this, window, cx| {
                                if this.cmd_tx.unbounded_send(UiCmd::DeleteRule(id.clone())).is_err() {
                                    super::super::error_ui::push_error(t("settings-link-closed"), window, cx);
                                    return false;
                                }
                                true
                            },
                        );
                    })),
                );
            rows.push(settings_detail_row(theme, title, Some(detail.into()), controls.into_any_element()));
        }
        settings_card_with_header(theme, kit, title, add, rows)
    }

    /// Project-scoped rules shown in the project detail Permissions tab. Backed by the same
    /// rule list and editor as the global Permissions tab, filtered to this project's rules;
    /// new rules here are pinned to the project scope.
    pub(super) fn project_rules_card(
        &self,
        project: &kith_protocol::ids::ProjectId,
        theme: &Theme,
        kit: &KithTokens,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let editing = self.settings.as_ref().and_then(|page| page.rule_editor.as_ref());
        let project_id = project.clone();
        let add = editing.is_none().then(|| {
            let project = project_id.clone();
            action_button(Button::new("project-rule-add"))
                .icon(IconName::Plus)
                .label(t("settings-rule-add"))
                .on_click(cx.listener(move |this, _, window, cx| {
                    this.add_rule_for_project(Some(project.clone()), window, cx);
                }))
                .into_any_element()
        });
        let mut rows = Vec::new();
        let title = h_flex()
            .items_center()
            .gap(px(tokens::SPACE_1))
            .child(t("settings-rules"))
            .child(settings_hint(t("settings-project-rule-hint"), theme));
        let project_rules: Vec<&PermissionRule> = self
            .rules
            .iter()
            .filter(|rule| rule.scope == RuleScope::Project && rule.scope_id.as_deref() == Some(project.as_str()))
            .collect();
        if project_rules.is_empty() {
            rows.push(settings_empty_row(IconName::Inbox, t("settings-project-rules-empty")));
        }
        for (index, rule) in project_rules.iter().enumerate() {
            let id = rule.id.clone();
            let edit_id = id.clone();
            let action_label = format_rule_action(&rule.action, &self.plugins);
            let title = format!("{} · {}", t(effect_key(rule.effect)), action_label);
            let detail = rule.resource.clone();
            let delete_description = format!("{title}\n{detail}");
            let controls = h_flex()
                .gap(px(tokens::SPACE_1))
                .child(
                    settings_icon_button(
                        ("edit-project-rule", index),
                        gpui_kit::assets::IconName::Pencil,
                        t("settings-rule-edit"),
                    )
                    .disabled(editing.is_some())
                    .on_click(cx.listener(move |this, _, window, cx| {
                        if let Some(rule) = this.rules.iter().find(|r| r.id == edit_id).cloned() {
                            this.edit_rule(Some(&rule), window, cx);
                        }
                    })),
                )
                .child(
                    settings_icon_button(
                        ("delete-project-rule", index),
                        gpui_kit::assets::IconName::Trash,
                        t("settings-rule-delete"),
                    )
                    .disabled(editing.is_some())
                    .on_click(cx.listener(move |_, _, window, cx| {
                        let id = id.clone();
                        confirm_delete(
                            t("settings-rule-delete-title"),
                            delete_description.clone().into(),
                            window,
                            cx,
                            move |this, window, cx| {
                                if this.cmd_tx.unbounded_send(UiCmd::DeleteRule(id.clone())).is_err() {
                                    super::super::error_ui::push_error(t("settings-link-closed"), window, cx);
                                    return false;
                                }
                                true
                            },
                        );
                    })),
                );
            rows.push(settings_detail_row(theme, title, Some(detail.into()), controls.into_any_element()));
        }
        settings_card_with_header(theme, kit, title, add, rows)
    }
}

#[cfg(all(test, feature = "ui-tests"))]
mod tests {
    use super::{AppView, Effect, PermissionRule, RuleCategory, RuleId, RuleScope, RuleToolChoice, SettingsTab, UiCmd};
    use crate::live::UiUpdate;
    use crate::theme::tokens;
    use futures::channel::mpsc::unbounded;
    use gpui_kit as gpui;
    use gpui_kit::component::WindowExt as _;
    use gpui_kit::test::TestWindowExt as _;
    use gpui_kit::{AppContext as _, ScrollDelta, TestAppContext, point, px, size};

    fn mcp_plugin(id: &str, tools: &[&str]) -> kith_client::PluginSummary {
        kith_client::PluginSummary {
            id: id.into(),
            name: id.into(),
            version: "1".into(),
            runtime: "mcp_stdio".into(),
            state: "active".into(),
            description: String::new(),
            tools: tools.iter().map(|s| (*s).to_owned()).collect(),
            error: None,
            sandbox: None,
            toggleable: true,
            global: Some(true),
            project: None,
            effective: Some(true),
        }
    }

    #[test]
    fn rule_scope_filters_split_global_and_project_rules() {
        let mk = |scope: RuleScope, scope_id: Option<&str>| PermissionRule {
            id: RuleId::new("r"),
            scope,
            scope_id: scope_id.map(str::to_owned),
            effect: Effect::Allow,
            action: "shell.exec".into(),
            resource: "*".into(),
            origin: "user".into(),
            created_at: 0,
        };
        let rules = [
            mk(RuleScope::Global, None),
            mk(RuleScope::Project, Some("p-1")),
            mk(RuleScope::Project, Some("p-2")),
            mk(RuleScope::Session, Some("s-1")),
        ];
        let global = rules.iter().filter(|r| r.scope == RuleScope::Global).count();
        assert_eq!(global, 1);
        let p1 = rules.iter().filter(|r| r.scope == RuleScope::Project && r.scope_id.as_deref() == Some("p-1")).count();
        assert_eq!(p1, 1);
        let p2 = rules.iter().filter(|r| r.scope == RuleScope::Project && r.scope_id.as_deref() == Some("p-2")).count();
        assert_eq!(p2, 1);
    }

    #[gpui::test]
    fn rule_editor_saves_builtin_and_mcp_rules_and_round_trips_custom(cx: &mut TestAppContext) {
        cx.update(gpui_kit::init);
        let (tx, mut commands) = unbounded();
        let (_updates, rx) = unbounded();
        let mut app = None;
        let (_, cx) = cx.add_window_view(|window, cx| {
            let view = cx.new(|cx| AppView::new((tx, rx), window, cx));
            app = Some(view.clone());
            gpui_kit::base::Root::new(view, window, cx)
        });
        let app = app.unwrap();
        cx.simulate_resize(size(px(1200.), px(900.)));
        cx.update(|window, cx| {
            window.activate_window();
            app.update(cx, |view, cx| {
                view.plugins = vec![mcp_plugin("github", &["github.list_issues", "github.create_pr"])];
                view.open_settings_at(SettingsTab::Permissions, None, window, cx);
            });
            window.render_frame(cx);
            while commands.try_recv().is_ok() {}
            window.click("rule-add", cx);
            window.render_frame(cx);
            window.click("rule-add-row", cx);
            window.render_frame(cx);
            app.update(cx, |view, cx| {
                view.set_rule_row_category(1, RuleCategory::McpOrPlugin, window, cx);
                let rows = &view.settings.as_ref().unwrap().rule_editor.as_ref().unwrap().rows;
                rows[0].resource.update(cx, |i, cx| i.set_value("git push*", window, cx));
                // Leave MCP resource empty -> should default to "*".
            });
            window.render_frame(cx);
            window.click("rule-save", cx);
            window.render_frame(cx);
            let inputs = match commands.try_recv() {
                Ok(UiCmd::SaveRules(None, inputs)) => inputs,
                other => panic!("expected SaveRules, got {other:?}"),
            };
            assert_eq!(
                inputs.iter().map(|r| (r.action.as_str(), r.resource.as_str())).collect::<Vec<_>>(),
                vec![("shell.exec", "git push*"), ("github.*", "*")]
            );

            // Round-trip an unknown custom action.
            app.update(cx, |view, cx| {
                view.apply_update(0, UiUpdate::RuleSaved(Ok(())), window, cx);
                view.rules = vec![PermissionRule {
                    id: RuleId::new("r1"),
                    scope: RuleScope::Global,
                    scope_id: None,
                    effect: Effect::Ask,
                    action: "custom.action".into(),
                    resource: "foo*".into(),
                    origin: "user".into(),
                    created_at: 1,
                }];
            });
            window.render_frame(cx);
            window.click(("edit-rule", 0usize), cx);
            window.render_frame(cx);
            app.read_with(cx, |view, cx| {
                let row = &view.settings.as_ref().unwrap().rule_editor.as_ref().unwrap().rows[0];
                assert!(row.category == RuleCategory::Custom);
                assert_eq!(row.custom_action.read(cx).value(), "custom.action");
                assert_eq!(row.resource.read(cx).value(), "foo*");
            });

            // Round-trip a known MCP tool action.
            app.update(cx, |view, cx| {
                // close_settings_editor only dismisses the dialog; clear the editor state too,
                // as the successful-save path does, so the edit buttons are enabled again.
                if let Some(page) = &mut view.settings {
                    page.rule_editor = None;
                }
                view.close_settings_editor(super::SettingsEditor::Rule, window, cx);
                view.rules = vec![PermissionRule {
                    id: RuleId::new("r2"),
                    scope: RuleScope::Global,
                    scope_id: None,
                    effect: Effect::Deny,
                    action: "github.create_pr".into(),
                    resource: "*".into(),
                    origin: "user".into(),
                    created_at: 1,
                }];
            });
            window.render_frame(cx);
            window.click(("edit-rule", 0usize), cx);
            window.render_frame(cx);
            app.read_with(cx, |view, _| {
                let row = &view.settings.as_ref().unwrap().rule_editor.as_ref().unwrap().rows[0];
                assert!(row.category == RuleCategory::McpOrPlugin);
                assert_eq!(row.server_id.as_deref(), Some("github"));
                assert!(row.tool_choice == RuleToolChoice::Named("create_pr".into()));
            });
        });
    }

    #[gpui::test]
    fn rule_dialog_heading_blurs_resource_input_and_keeps_dialog_open(cx: &mut TestAppContext) {
        use gpui_kit::Focusable as _;

        cx.update(gpui_kit::init);
        let (tx, _commands) = unbounded();
        let (_updates, rx) = unbounded();
        let mut app = None;
        let (_, cx) = cx.add_window_view(|window, cx| {
            let view = cx.new(|cx| AppView::new((tx, rx), window, cx));
            app = Some(view.clone());
            gpui_kit::base::Root::new(view, window, cx)
        });
        let app = app.unwrap();
        cx.simulate_resize(size(px(1200.), px(900.)));
        cx.update(|window, cx| {
            window.activate_window();
            app.update(cx, |view, cx| view.open_settings_at(SettingsTab::Permissions, None, window, cx));
            window.render_frame(cx);
            window.click("rule-add", cx);
            window.render_frame(cx);
        });
        cx.run_until_parked();
        cx.update(|window, cx| {
            let resource =
                app.read(cx).settings.as_ref().unwrap().rule_editor.as_ref().unwrap().rows[0].resource.clone();
            resource.focus_handle(cx).focus(window, cx);
            window.render_frame(cx);
            assert!(resource.focus_handle(cx).is_focused(window));
            window.click("dialog-heading", cx);
            window.render_frame(cx);
        });
        cx.run_until_parked();
        cx.update(|window, cx| {
            window.render_frame(cx);
            let resource =
                app.read(cx).settings.as_ref().unwrap().rule_editor.as_ref().unwrap().rows[0].resource.clone();
            assert!(!resource.focus_handle(cx).is_focused(window));
            let focused = window.focused(cx);
            assert!(focused.is_some() && focused == gpui_kit::base::active_focus_trap(window, cx));
            assert!(window.has_active_dialog(cx));
        });
    }

    #[gpui::test]
    fn rule_dialog_scrolls_with_many_rows(cx: &mut TestAppContext) {
        cx.update(gpui_kit::init);
        let (tx, _commands) = unbounded();
        let (_updates, rx) = unbounded();
        let mut app = None;
        let (_, cx) = cx.add_window_view(|window, cx| {
            let view = cx.new(|cx| AppView::new((tx, rx), window, cx));
            app = Some(view.clone());
            gpui_kit::base::Root::new(view, window, cx)
        });
        let app = app.unwrap();
        cx.simulate_resize(size(px(1200.), px(900.)));
        cx.update(|window, cx| {
            window.activate_window();
            app.update(cx, |view, cx| view.open_settings_at(SettingsTab::Permissions, None, window, cx));
            window.render_frame(cx);
            window.click("rule-add", cx);
            for _ in 0..10 {
                window.render_frame(cx);
                window.click("rule-add-row", cx);
            }
            window.render_frame(cx);
            let surface = window.within("dialog").find("surface").bounds();
            let save = window.find("rule-save").bounds();
            assert_eq!(surface.size.width, px(tokens::DIALOG_WIDTH));
            assert!(save.bottom() <= surface.bottom() - px(tokens::DIALOG_PADDING_Y));
            let first_row = window.find(("rule-remove-row", 0usize)).bounds();
            window.scroll(("rule-remove-row", 0usize), ScrollDelta::Pixels(point(px(0.), px(-160.))), cx);
            window.render_frame(cx);
            assert!(window.find(("rule-remove-row", 0usize)).bounds().top() < first_row.top());
        });
    }
}
