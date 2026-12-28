use super::dialogs::{SettingsEditor, cancel_button, confirm_delete};
use super::*;
use crate::session_actions::{dialog_action_button, dialog_actions, dialog_form};
use crate::theme::KithTheme as _;
use gpui_kit::component::checkbox::Checkbox;
use kith_protocol::mcp::{
    McpConfig, McpEntryInput, McpEntryView, McpServerInput, McpServerView, McpTransportKind, SaveMcpConfig,
};
use std::collections::BTreeMap;

struct McpEntryRow {
    key: Entity<InputState>,
    value: Entity<InputState>,
    secret: bool,
    existing_secret_key: Option<String>,
}

fn new_entry_row(
    window: &mut Window,
    cx: &mut Context<AppView>,
    key: &str,
    value: &str,
    secret: bool,
    existing_secret_key: Option<String>,
) -> McpEntryRow {
    let key_input = cx.new(|cx| InputState::new(window, cx).placeholder(t("settings-mcp-key-placeholder")));
    if !key.is_empty() {
        key_input.update(cx, |input, cx| input.set_value(key, window, cx));
    }
    let placeholder = if secret && existing_secret_key.is_some() {
        t("settings-mcp-secret-keep")
    } else {
        t("settings-mcp-value-placeholder")
    };
    let value_input = cx.new(|cx| InputState::new(window, cx).masked(secret).placeholder(placeholder));
    if !value.is_empty() {
        value_input.update(cx, |input, cx| input.set_value(value, window, cx));
    }
    McpEntryRow { key: key_input, value: value_input, secret, existing_secret_key }
}

fn rows_from_views(
    views: &BTreeMap<String, McpEntryView>,
    window: &mut Window,
    cx: &mut Context<AppView>,
) -> Vec<McpEntryRow> {
    views
        .iter()
        .map(|(k, v)| match v {
            McpEntryView::Plain { value } => new_entry_row(window, cx, k, value, false, None),
            McpEntryView::Secret { .. } => new_entry_row(window, cx, k, "", true, Some(k.clone())),
        })
        .collect()
}

fn field_label(label: SharedString, required: bool, hint: Option<SharedString>, theme: &Theme) -> impl IntoElement {
    h_flex()
        .items_center()
        .flex_wrap()
        .gap(px(tokens::SPACE_1))
        .child(div().text_ui_small().child(label))
        .when(required, |row| {
            row.child(div().text_caption().text_color(theme.kit().text_muted).child(t("settings-mcp-required")))
        })
        .when_some(hint, |row, hint| {
            let hint = if required { hint } else { format!("{} · {hint}", t("settings-mcp-optional")).into() };
            row.child(settings_hint(hint, theme))
        })
}

pub(crate) struct McpState {
    config: Option<McpConfig>,
    load_failed: bool,
    pub(crate) editing: Option<Option<String>>,
    name: Entity<InputState>,
    transport: McpTransportKind,
    original: Option<McpServerView>,
    command: Entity<InputState>,
    url: Entity<InputState>,
    args: Entity<TextareaState>,
    env_rows: Vec<McpEntryRow>,
    header_rows: Vec<McpEntryRow>,
    entries_error: Option<SharedString>,
    saving: bool,
}

impl McpState {
    pub(super) fn new(window: &mut Window, cx: &mut Context<AppView>) -> Self {
        Self {
            config: None,
            load_failed: false,
            editing: None,
            name: cx.new(|cx| InputState::new(window, cx).placeholder("my-server")),
            transport: McpTransportKind::Stdio,
            original: None,
            command: cx.new(|cx| InputState::new(window, cx).placeholder("npx")),
            url: cx.new(|cx| InputState::new(window, cx).placeholder("https://example.com/mcp")),
            args: cx.new(|cx| {
                TextareaState::new(window, cx).auto_grow(2, 5).placeholder(
                    "-y
@modelcontextprotocol/server-filesystem",
                )
            }),
            env_rows: Vec::new(),
            header_rows: Vec::new(),
            entries_error: None,
            saving: false,
        }
    }

    pub(super) fn reset(&mut self) {
        self.config = None;
        self.load_failed = false;
        self.editing = None;
        self.entries_error = None;
        self.saving = false;
    }

    pub(crate) fn apply(&mut self, result: Result<McpConfig, String>) {
        match result {
            Ok(config) => {
                self.config = Some(config);
                self.load_failed = false;
            }
            Err(_) if self.config.is_none() => self.load_failed = true,
            Err(_) => {}
        }
    }

    pub(crate) fn finish_save(&mut self, result: Result<McpConfig, String>) -> bool {
        let close_editor = result.is_ok() && self.editing.is_some();
        self.saving = false;
        self.apply(result);
        if close_editor {
            self.editing = None;
            self.entries_error = None;
        }
        close_editor
    }
}

impl AppView {
    fn mcp_edit(&mut self, name: Option<String>, window: &mut Window, cx: &mut Context<Self>) {
        let existing = {
            let Some(page) = &self.settings else { return };
            name.as_ref().and_then(|n| page.mcp.config.as_ref()?.servers.get(n)).cloned()
        };
        let env_rows = existing.as_ref().map(|srv| rows_from_views(&srv.env, window, cx)).unwrap_or_default();
        let header_rows = existing.as_ref().map(|srv| rows_from_views(&srv.headers, window, cx)).unwrap_or_default();

        let Some(page) = &mut self.settings else { return };
        let transport = existing.as_ref().map_or(McpTransportKind::Stdio, |srv| srv.transport);
        page.mcp.name.update(cx, |input, cx| input.set_value(name.as_deref().unwrap_or(""), window, cx));
        page.mcp.command.update(cx, |input, cx| {
            input.set_value(existing.as_ref().and_then(|s| s.command.as_deref()).unwrap_or(""), window, cx)
        });
        page.mcp.url.update(cx, |input, cx| {
            input.set_value(existing.as_ref().and_then(|s| s.url.as_deref()).unwrap_or(""), window, cx)
        });
        let args_text = existing
            .as_ref()
            .map(|s| {
                s.args.join(
                    "
",
                )
            })
            .unwrap_or_default();
        page.mcp.args.update(cx, |input, cx| input.set_value(args_text, window, cx));
        page.mcp.env_rows = env_rows;
        page.mcp.header_rows = header_rows;
        page.mcp.entries_error = None;
        page.mcp.transport = transport;
        page.mcp.original = existing;
        let title = t(if name.is_some() { "settings-mcp-edit" } else { "settings-mcp-add" });
        page.mcp.editing = Some(name);
        let focus = page.mcp.name.focus_handle(cx);
        self.open_settings_editor(
            SettingsEditor::Mcp,
            title,
            Self::render_mcp_editor,
            |view| {
                if let Some(page) = &mut view.settings {
                    if page.mcp.saving {
                        return false;
                    }
                    page.mcp.editing = None;
                    page.mcp.entries_error = None;
                }
                true
            },
            window,
            cx,
        );
        focus.focus(window, cx);
    }

    fn mcp_add_entry_row(&mut self, is_header: bool, window: &mut Window, cx: &mut Context<Self>) {
        let row = new_entry_row(window, cx, "", "", false, None);
        if let Some(page) = &mut self.settings
            && !page.mcp.saving
        {
            if is_header {
                page.mcp.header_rows.push(row);
            } else {
                page.mcp.env_rows.push(row);
            }
            page.mcp.entries_error = None;
            cx.notify();
        }
    }

    fn mcp_remove_entry_row(&mut self, is_header: bool, index: usize, cx: &mut Context<Self>) {
        if let Some(page) = &mut self.settings
            && !page.mcp.saving
        {
            let list = if is_header { &mut page.mcp.header_rows } else { &mut page.mcp.env_rows };
            if index < list.len() {
                list.remove(index);
                page.mcp.entries_error = None;
                cx.notify();
            }
        }
    }

    fn mcp_toggle_entry_secret(&mut self, is_header: bool, index: usize, window: &mut Window, cx: &mut Context<Self>) {
        let current = {
            let Some(page) = &self.settings else { return };
            if page.mcp.saving {
                return;
            }
            let list = if is_header { &page.mcp.header_rows } else { &page.mcp.env_rows };
            let Some(row) = list.get(index) else { return };
            (row.value.read(cx).value().to_string(), !row.secret, row.existing_secret_key.clone())
        };
        let (val_text, next_secret, existing_key) = current;
        let placeholder = if next_secret && existing_key.is_some() {
            t("settings-mcp-secret-keep")
        } else {
            t("settings-mcp-value-placeholder")
        };
        let next_input = cx.new(|cx| InputState::new(window, cx).masked(next_secret).placeholder(placeholder));
        if !val_text.is_empty() {
            next_input.update(cx, |input, cx| input.set_value(val_text, window, cx));
        }
        if let Some(page) = &mut self.settings {
            let list = if is_header { &mut page.mcp.header_rows } else { &mut page.mcp.env_rows };
            if let Some(row) = list.get_mut(index) {
                row.secret = next_secret;
                row.value = next_input;
                page.mcp.entries_error = None;
                cx.notify();
            }
        }
    }

    fn mcp_save_entry(&mut self, delete: Option<String>, window: &mut Window, cx: &mut Context<Self>) -> bool {
        let Some(page) = &mut self.settings else { return false };
        if page.mcp.saving {
            return false;
        }
        let Some(config) = page.mcp.config.clone() else { return false };
        let mut servers: BTreeMap<String, McpServerInput> =
            config.servers.iter().map(|(k, v)| (k.clone(), v.to_input())).collect();

        if let Some(name) = delete {
            if servers.remove(&name).is_none() {
                return true;
            }
        } else {
            let name = page.mcp.name.read(cx).value().trim().to_owned();
            let original_name = page.mcp.editing.clone().flatten();
            if name.is_empty() || (original_name.as_deref() != Some(name.as_str()) && servers.contains_key(&name)) {
                page.errors.report(&page.mcp.name, t("settings-mcp-name-error"), window, cx);
                cx.notify();
                return false;
            }
            let target = match page.mcp.transport {
                McpTransportKind::Stdio => page.mcp.command.read(cx).value().trim().to_owned(),
                McpTransportKind::Http | McpTransportKind::Sse => page.mcp.url.read(cx).value().trim().to_owned(),
            };
            if target.is_empty() {
                let field =
                    if page.mcp.transport == McpTransportKind::Stdio { &page.mcp.command } else { &page.mcp.url };
                page.errors.report(field, t("settings-mcp-target-error"), window, cx);
                cx.notify();
                return false;
            }

            let is_header = page.mcp.transport != McpTransportKind::Stdio;
            let rows = if is_header { &page.mcp.header_rows } else { &page.mcp.env_rows };
            let mut entries = BTreeMap::new();
            let mut seen_lower = std::collections::BTreeSet::new();
            for row in rows {
                let key = row.key.read(cx).value().trim().to_owned();
                let value = row.value.read(cx).value().to_string();
                if key.is_empty() && value.is_empty() && row.existing_secret_key.is_none() {
                    continue;
                }
                let dedup = if is_header { key.to_ascii_lowercase() } else { key.clone() };
                if key.is_empty() || !seen_lower.insert(dedup) {
                    page.mcp.entries_error = Some(t("settings-mcp-entries-error"));
                    cx.notify();
                    return false;
                }
                let input = if row.secret {
                    if value.trim().is_empty() {
                        if let Some(orig_key) = &row.existing_secret_key {
                            McpEntryInput::KeepSecret {
                                from_server: original_name.clone(),
                                from_key: Some(orig_key.clone()),
                            }
                        } else {
                            page.mcp.entries_error = Some(t("settings-mcp-entries-error"));
                            cx.notify();
                            return false;
                        }
                    } else {
                        McpEntryInput::SetSecret { value: value.trim().to_owned() }
                    }
                } else {
                    McpEntryInput::Plain { value }
                };
                entries.insert(key, input);
            }

            let prev = page.mcp.original.as_ref();
            let server_input = match page.mcp.transport {
                McpTransportKind::Stdio => {
                    let args_raw = page.mcp.args.read(cx).value().to_string();
                    let args: Vec<String> =
                        args_raw.lines().filter(|line| !line.is_empty()).map(str::to_owned).collect();
                    McpServerInput {
                        transport: McpTransportKind::Stdio,
                        command: Some(target),
                        args,
                        url: None,
                        env: entries,
                        headers: BTreeMap::new(),
                        load: prev.and_then(|s| s.load.clone()),
                        description: prev.map_or_else(String::new, |s| s.description.clone()),
                        prompt: prev.map_or_else(String::new, |s| s.prompt.clone()),
                    }
                }
                transport => McpServerInput {
                    transport,
                    command: None,
                    args: Vec::new(),
                    url: Some(target),
                    env: BTreeMap::new(),
                    headers: entries,
                    load: prev.and_then(|s| s.load.clone()),
                    description: prev.map_or_else(String::new, |s| s.description.clone()),
                    prompt: prev.map_or_else(String::new, |s| s.prompt.clone()),
                },
            };

            if let Some(original) = original_name
                && original != name
            {
                servers.remove(&original);
            }
            servers.insert(name, server_input);
        }

        let request = SaveMcpConfig { previous_revision: config.revision, servers };
        if self.cmd_tx.unbounded_send(UiCmd::SaveMcp { request }).is_err() {
            if page.mcp.editing.is_some() {
                page.editor_failure = Some(t("settings-link-closed").to_string());
            } else {
                super::super::error_ui::push_error(t("settings-link-closed"), window, cx);
            }
            cx.notify();
            return false;
        }
        page.mcp.entries_error = None;
        page.editor_failure = None;
        page.mcp.saving = true;
        cx.notify();
        true
    }

    fn render_mcp_entry_rows(
        &self,
        rows: &[McpEntryRow],
        is_header: bool,
        saving: bool,
        theme: &Theme,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let prefix = if is_header { "mcp-header" } else { "mcp-env" };
        let mut list = v_flex().w_full().min_w_0().gap(px(tokens::SPACE_1_5));
        for (index, row) in rows.iter().enumerate() {
            let secret_box = Checkbox::new((SharedString::from(format!("{prefix}-secret")), index))
                .checked(row.secret)
                .label(t("settings-mcp-secret"))
                .disabled(saving)
                .on_click(cx.listener(move |this, _, window, cx| {
                    this.mcp_toggle_entry_secret(is_header, index, window, cx);
                }));
            let line = h_flex()
                .w_full()
                .min_w_0()
                .items_center()
                .gap(px(tokens::SPACE_1_5))
                .child(
                    crate::focus::attach_outside_blur(div().w(px(140.)).flex_none(), &row.key)
                        .child(Input::new(&row.key).disabled(saving)),
                )
                .child(
                    crate::focus::attach_outside_blur(div().flex_1().min_w_0(), &row.value)
                        .child(Input::new(&row.value).disabled(saving)),
                )
                .child(div().flex_none().child(secret_box))
                .child(
                    settings_icon_button(
                        (SharedString::from(format!("{prefix}-remove")), index),
                        IconName::Close,
                        t("settings-mcp-remove-row"),
                    )
                    .disabled(saving)
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.mcp_remove_entry_row(is_header, index, cx);
                    })),
                );
            list = list.child(line);
        }
        let add_label = t(if is_header { "settings-mcp-add-header" } else { "settings-mcp-add-env" });
        let add_id = if is_header { "mcp-add-header" } else { "mcp-add-env" };
        v_flex()
            .w_full()
            .min_w_0()
            .gap(px(tokens::SPACE_1_5))
            .child(list)
            .child(h_flex().child(
                Button::new(add_id).small().ghost().icon(IconName::Plus).label(add_label).disabled(saving).on_click(
                    cx.listener(move |this, _, window, cx| {
                        this.mcp_add_entry_row(is_header, window, cx);
                    }),
                ),
            ))
            .when_some(self.settings.as_ref().and_then(|p| p.mcp.entries_error.clone()), |col, err| {
                col.child(super::super::error_ui::field_message("mcp-entries-error", err, theme))
            })
            .into_any_element()
    }

    fn render_mcp_editor(&self, cx: &mut Context<Self>) -> AnyElement {
        let Some(page) = &self.settings else { return div().into_any_element() };
        let theme = cx.theme().clone();
        let kit = theme.kit();
        let state = &page.mcp;
        let transport_label = match state.transport {
            McpTransportKind::Stdio => "stdio",
            McpTransportKind::Http => "http",
            McpTransportKind::Sse => "sse",
        };
        let transports =
            [(McpTransportKind::Stdio, "stdio"), (McpTransportKind::Http, "http"), (McpTransportKind::Sse, "sse")]
                .into_iter()
                .map(|(transport, label)| {
                    choice(
                        label,
                        state.transport == transport,
                        cx.listener(move |this, _, _, cx| {
                            if let Some(page) = &mut this.settings
                                && !page.mcp.saving
                            {
                                page.mcp.transport = transport;
                                page.mcp.entries_error = None;
                                cx.notify();
                            }
                        }),
                    )
                })
                .collect();
        let mut body = v_flex()
            .id("mcp-editor-dialog")
            .test_support()
            .w_full()
            .gap(px(tokens::SPACE_3))
            .child(
                v_flex()
                    .w_full()
                    .gap(px(tokens::SPACE_1))
                    .child(field_label(t("settings-mcp-name"), true, None, &theme))
                    .child(page.errors.input(&state.name, Input::new(&state.name).disabled(state.saving), &theme)),
            )
            .child(settings_row(
                &theme,
                t("settings-mcp-transport"),
                None,
                if state.saving {
                    dropdown_trigger("mcp-transport", transport_label.into(), &kit).disabled(true).into_any_element()
                } else {
                    settings_choice_button("mcp-transport", transport_label, transports, &kit)
                },
            ));
        if state.transport == McpTransportKind::Stdio {
            body = body
                .child(
                    v_flex()
                        .w_full()
                        .gap(px(tokens::SPACE_1))
                        .child(field_label(t("settings-mcp-command"), true, None, &theme))
                        .child(page.errors.input(
                            &state.command,
                            Input::new(&state.command).disabled(state.saving),
                            &theme,
                        )),
                )
                .child(
                    v_flex()
                        .w_full()
                        .gap(px(tokens::SPACE_1))
                        .child(field_label(t("settings-mcp-args"), false, Some(t("settings-mcp-args-hint")), &theme))
                        .child(Textarea::new(&state.args).disabled(state.saving)),
                )
                .child(
                    v_flex()
                        .w_full()
                        .gap(px(tokens::SPACE_1))
                        .child(field_label(t("settings-mcp-env"), false, Some(t("settings-mcp-env-hint")), &theme))
                        .child(self.render_mcp_entry_rows(&state.env_rows, false, state.saving, &theme, cx)),
                );
        } else {
            body = body
                .child(
                    v_flex()
                        .w_full()
                        .gap(px(tokens::SPACE_1))
                        .child(field_label(t("settings-mcp-url"), true, None, &theme))
                        .child(page.errors.input(&state.url, Input::new(&state.url).disabled(state.saving), &theme)),
                )
                .child(
                    v_flex()
                        .w_full()
                        .gap(px(tokens::SPACE_1))
                        .child(field_label(
                            t("settings-mcp-headers"),
                            false,
                            Some(t("settings-mcp-headers-hint")),
                            &theme,
                        ))
                        .child(self.render_mcp_entry_rows(&state.header_rows, true, state.saving, &theme, cx)),
                );
        }
        let body = body.when_some(page.editor_failure.clone(), |body, error| {
            body.child(super::super::error_ui::error_inline_note("mcp-save-error", error.into(), &theme))
        });
        let actions =
            dialog_actions().child(cancel_button("mcp-cancel", t("settings-mcp-cancel"), state.saving)).child(
                dialog_action_button(Button::new("mcp-save"))
                    .primary()
                    .disabled(state.saving)
                    .label(t("settings-mcp-save"))
                    .on_click(cx.listener(|this, _, window, cx| {
                        this.mcp_save_entry(None, window, cx);
                    })),
            );
        dialog_form(body, actions)
    }

    pub(super) fn mcp_cards(
        &self,
        project: Option<kith_protocol::ids::ProjectId>,
        theme: &Theme,
        kit: &KithTokens,
        cx: &mut Context<Self>,
    ) -> Vec<AnyElement> {
        // Project MCP tab: only toggle global MCP servers for this project.
        if let Some(project_id) = project {
            let mut rows = Vec::new();
            let mcp_plugins: Vec<_> = self.plugins.iter().filter(|plugin| plugin.runtime.starts_with("mcp_")).collect();
            // Count the state each switch shows for this project.
            let enabled = mcp_plugins.iter().filter(|plugin| plugin.effective.unwrap_or(true)).count();
            let count =
                settings_count_header("settings-mcp-count", "settings-mcp-count", kit, enabled, mcp_plugins.len());
            let title = h_flex()
                .items_center()
                .gap(px(tokens::SPACE_1))
                .child(t("settings-tab-mcp"))
                .child(settings_hint(t("settings-mcp-project-hint"), theme));
            if mcp_plugins.is_empty() {
                rows.push(settings_empty_row(IconName::Inbox, t("settings-mcp-empty")));
            } else {
                for (index, plugin) in mcp_plugins.into_iter().enumerate() {
                    let id = plugin.id.clone();
                    let project_id = project_id.clone();
                    let enabled = plugin.effective.unwrap_or(true);
                    let inherited = plugin.global.unwrap_or(true);
                    let detail = plugin.description.trim();
                    let detail = if detail.is_empty() { None } else { Some(detail.to_owned().into()) };
                    let control =
                        settings_switch(format!("project-mcp-{index}"), enabled, cx, move |this, value, _, _| {
                            let next = if value == inherited { None } else { Some(value) };
                            let _ = this.cmd_tx.unbounded_send(UiCmd::SetProjectPlugin {
                                project: project_id.clone(),
                                id: id.clone(),
                                enabled: next,
                            });
                        });
                    rows.push(settings_detail_row(theme, plugin.name.clone(), detail, control));
                }
            }
            return vec![settings_card_with_header(theme, kit, title, count, rows)];
        }

        let Some(page) = &self.settings else { return Vec::new() };
        let state = &page.mcp;
        let count = state.config.as_ref().and_then(|config| {
            let enabled = config
                .servers
                .keys()
                .filter(|name| {
                    self.plugins
                        .iter()
                        .find(|plugin| plugin.id == **name)
                        .and_then(|plugin| plugin.effective)
                        .unwrap_or(true)
                })
                .count();
            settings_count_header("settings-mcp-count", "settings-mcp-count", kit, enabled, config.servers.len())
        });
        let add_action = state.config.is_some().then(|| {
            action_button(Button::new("mcp-add"))
                .icon(IconName::Plus)
                .label(t("settings-mcp-add"))
                .disabled(state.saving)
                .on_click(cx.listener(|this, _, window, cx| this.mcp_edit(None, window, cx)))
                .into_any_element()
        });
        let mut rows = Vec::new();
        match &state.config {
            None if state.load_failed => {
                rows.push(settings_row(
                    theme,
                    t("settings-mcp-unavailable"),
                    None,
                    action_button(Button::new("mcp-retry"))
                        .label(t("settings-mcp-retry"))
                        .on_click(cx.listener(|this, _, _, cx| {
                            if let Some(page) = &mut this.settings {
                                page.mcp.load_failed = false;
                            }
                            let _ = this.cmd_tx.unbounded_send(UiCmd::RefreshMcp);
                            cx.notify();
                        }))
                        .into_any_element(),
                ));
            }
            None => {
                rows.push(settings_empty_row(IconName::Inbox, t("settings-mcp-loading")));
            }
            Some(config) => {
                if config.servers.is_empty() {
                    rows.push(settings_empty_row(IconName::Inbox, t("settings-mcp-empty")));
                } else {
                    for (index, (name, server)) in config.servers.iter().enumerate() {
                        let plugin = self.plugins.iter().find(|p| p.id == *name);
                        let enabled = plugin.and_then(|p| p.effective).unwrap_or(true);
                        let name_edit = name.clone();
                        let name_delete = name.clone();
                        let toggle_id = name.clone();
                        let controls = h_flex()
                            .items_center()
                            .gap(px(tokens::SPACE_1))
                            .child(settings_switch(
                                format!("mcp-toggle-{index}"),
                                enabled,
                                cx,
                                move |this, value, _, _| {
                                    let _ = this.cmd_tx.unbounded_send(UiCmd::SetPluginGlobal {
                                        id: toggle_id.clone(),
                                        enabled: Some(value),
                                        project: None,
                                    });
                                },
                            ))
                            .child(
                                settings_icon_button(
                                    ("mcp-edit", index),
                                    gpui_kit::assets::IconName::Pencil,
                                    t("settings-mcp-edit"),
                                )
                                .disabled(state.saving)
                                .on_click(cx.listener(move |this, _, window, cx| {
                                    this.mcp_edit(Some(name_edit.clone()), window, cx);
                                })),
                            )
                            .child(
                                settings_icon_button(
                                    ("mcp-delete", index),
                                    gpui_kit::assets::IconName::Trash,
                                    t("settings-mcp-delete"),
                                )
                                .disabled(state.saving)
                                .on_click(cx.listener(move |_, _, window, cx| {
                                    let name = name_delete.clone();
                                    confirm_delete(
                                        t("settings-mcp-delete-title"),
                                        name.clone().into(),
                                        window,
                                        cx,
                                        move |this, window, cx| this.mcp_save_entry(Some(name.clone()), window, cx),
                                    );
                                })),
                            );
                        let detail = server.command.as_deref().or(server.url.as_deref()).unwrap_or("");
                        let row = settings_detail_row(
                            theme,
                            name.clone(),
                            Some(detail.to_owned().into()),
                            controls.into_any_element(),
                        );
                        let plugin_error = plugin
                            .and_then(|plugin| plugin.error.as_deref())
                            .filter(|err| !err.trim().is_empty())
                            .map(str::to_owned);
                        let panel = v_flex().w_full().child(row).when_some(plugin_error, |panel, error| {
                            panel.child(div().w_full().pb(px(tokens::SPACE_2)).child(
                                super::super::error_ui::error_inline_note(
                                    format!("mcp-error-{index}"),
                                    error.into(),
                                    theme,
                                ),
                            ))
                        });
                        rows.push(panel.into_any_element());
                    }
                }
            }
        }
        let header_action = match (count, add_action) {
            (Some(count), Some(add)) => {
                Some(h_flex().items_center().gap(px(tokens::SPACE_2)).child(count).child(add).into_any_element())
            }
            (count, add) => count.or(add),
        };
        vec![settings_card_with_header(theme, kit, t("settings-tab-mcp"), header_action, rows)]
    }
}

#[cfg(all(test, feature = "ui-tests"))]
mod tests {
    use super::{AppView, SettingsTab, UiCmd};
    use crate::live::UiUpdate;
    use futures::channel::mpsc::unbounded;
    use gpui_kit as gpui;
    use gpui_kit::component::WindowExt as _;
    use gpui_kit::test::TestWindowExt as _;
    use gpui_kit::{AppContext as _, TestAppContext, px, size};
    use kith_protocol::mcp::{McpConfig, McpEntryInput, McpEntryView, McpServerView, McpTransportKind};
    use std::collections::BTreeMap;

    fn plugin(id: &str, runtime: &str, effective: bool) -> kith_client::PluginSummary {
        kith_client::PluginSummary {
            id: id.into(),
            name: id.into(),
            version: "1".into(),
            runtime: runtime.into(),
            state: "active".into(),
            description: String::new(),
            tools: Vec::new(),
            error: None,
            sandbox: None,
            toggleable: true,
            global: Some(effective),
            project: None,
            effective: Some(effective),
        }
    }

    #[gpui::test]
    fn global_mcp_form_saves_plain_and_secret_rows(cx: &mut TestAppContext) {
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
                view.open_settings_at(SettingsTab::Mcp, None, window, cx);
                view.apply_update(
                    0,
                    UiUpdate::McpConfig(Ok(McpConfig { revision: "empty".into(), servers: BTreeMap::new() })),
                    window,
                    cx,
                );
            });
            window.render_frame(cx);
            while commands.try_recv().is_ok() {}
            window.click("mcp-add", cx);
            window.render_frame(cx);
            window.click("mcp-add-env", cx);
            window.click("mcp-add-env", cx);
            window.render_frame(cx);
            app.update(cx, |view, cx| {
                let state = &view.settings.as_ref().unwrap().mcp;
                state.name.update(cx, |i, cx| i.set_value("demo", window, cx));
                state.command.update(cx, |i, cx| i.set_value("npx", window, cx));
                state.env_rows[0].key.update(cx, |i, cx| i.set_value("LOG_LEVEL", window, cx));
                state.env_rows[0].value.update(cx, |i, cx| i.set_value("info", window, cx));
                state.env_rows[1].key.update(cx, |i, cx| i.set_value("API_KEY", window, cx));
                state.env_rows[1].value.update(cx, |i, cx| i.set_value("sk-123", window, cx));
            });
            window.click(("mcp-env-secret", 1usize), cx);
            window.render_frame(cx);
            window.click("mcp-save", cx);
            window.render_frame(cx);
            let saved_req = match commands.try_recv() {
                Ok(UiCmd::SaveMcp { request }) => request,
                other => panic!("expected SaveMcp, got {other:?}"),
            };
            let demo = &saved_req.servers["demo"];
            assert_eq!(demo.env["LOG_LEVEL"], McpEntryInput::Plain { value: "info".into() });
            assert_eq!(demo.env["API_KEY"], McpEntryInput::SetSecret { value: "sk-123".into() });
            assert!(window.has_active_dialog(cx));
        });
    }

    #[gpui::test]
    fn editing_existing_secret_keeps_it_when_left_empty(cx: &mut TestAppContext) {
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
        let initial = McpConfig {
            revision: "rev-1".into(),
            servers: BTreeMap::from([(
                "ctx".into(),
                McpServerView {
                    transport: McpTransportKind::Http,
                    command: None,
                    args: Vec::new(),
                    url: Some("https://example.org/mcp".into()),
                    env: BTreeMap::new(),
                    headers: BTreeMap::from([("Authorization".into(), McpEntryView::Secret { configured: true })]),
                    load: None,
                    description: String::new(),
                    prompt: String::new(),
                },
            )]),
        };
        cx.update(|window, cx| {
            window.activate_window();
            app.update(cx, |view, cx| {
                view.plugins = vec![plugin("ctx", "mcp_http", true)];
                view.open_settings_at(SettingsTab::Mcp, None, window, cx);
                view.apply_update(0, UiUpdate::McpConfig(Ok(initial)), window, cx);
            });
            window.render_frame(cx);
            while commands.try_recv().is_ok() {}
            window.click(("mcp-edit", 0usize), cx);
            window.render_frame(cx);
            window.click("mcp-save", cx);
            window.render_frame(cx);
            let req = match commands.try_recv() {
                Ok(UiCmd::SaveMcp { request }) => request,
                other => panic!("expected SaveMcp, got {other:?}"),
            };
            assert_eq!(
                req.servers["ctx"].headers["Authorization"],
                McpEntryInput::KeepSecret { from_server: Some("ctx".into()), from_key: Some("Authorization".into()) }
            );
        });
    }
}
