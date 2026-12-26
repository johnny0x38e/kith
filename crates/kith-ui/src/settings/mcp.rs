use super::dialogs::{SettingsEditor, cancel_button, confirm_delete};
use super::*;
use crate::session_actions::{dialog_action_button, dialog_actions, dialog_form};
use crate::theme::KithTheme as _;
use serde_json::{Map, Value, json};

#[derive(Clone, Copy, PartialEq, Eq)]
enum McpTransport {
    Stdio,
    Http,
    Sse,
}

fn text_list(value: Option<&Value>) -> String {
    value
        .and_then(Value::as_array)
        .map(|items| items.iter().filter_map(Value::as_str).collect::<Vec<_>>().join("\n"))
        .unwrap_or_default()
}

fn text_map(value: Option<&Value>) -> String {
    value
        .and_then(Value::as_object)
        .map(|items| {
            items
                .iter()
                .filter_map(|(key, value)| value.as_str().map(|value| format!("{key}={value}")))
                .collect::<Vec<_>>()
                .join("\n")
        })
        .unwrap_or_default()
}

fn parse_map(text: &str) -> Option<Value> {
    let mut result = Map::new();
    for line in text.lines().filter(|line| !line.trim().is_empty()) {
        let (key, value) = line.split_once('=')?;
        let key = key.trim();
        if key.is_empty() || result.insert(key.to_owned(), Value::String(value.to_owned())).is_some() {
            return None;
        }
    }
    Some(Value::Object(result))
}

fn field_label(label: SharedString, required: bool, hint: Option<SharedString>, theme: &Theme) -> impl IntoElement {
    h_flex()
        .items_center()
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
    pub(crate) project: Option<kith_protocol::ids::ProjectId>,
    document: Option<String>,
    load_failed: bool,
    pub(crate) editing: Option<Option<String>>,
    name: Entity<InputState>,
    transport: McpTransport,
    original: Value,
    command: Entity<InputState>,
    url: Entity<InputState>,
    args: Entity<TextareaState>,
    env: Entity<TextareaState>,
    headers: Entity<TextareaState>,
    static_headers: Entity<TextareaState>,
    saving: bool,
}

impl McpState {
    pub(super) fn new(window: &mut Window, cx: &mut Context<AppView>) -> Self {
        Self {
            project: None,
            document: None,
            load_failed: false,
            editing: None,
            name: cx.new(|cx| InputState::new(window, cx).placeholder("my-server")),
            transport: McpTransport::Stdio,
            original: json!({}),
            command: cx.new(|cx| InputState::new(window, cx).placeholder("npx")),
            url: cx.new(|cx| InputState::new(window, cx).placeholder("https://example.com/mcp")),
            args: cx.new(|cx| {
                TextareaState::new(window, cx)
                    .auto_grow(2, 5)
                    .placeholder("-y\n@modelcontextprotocol/server-filesystem")
            }),
            env: cx.new(|cx| TextareaState::new(window, cx).auto_grow(2, 5).placeholder("API_KEY=MY_API_KEY")),
            headers: cx
                .new(|cx| TextareaState::new(window, cx).auto_grow(2, 5).placeholder("Authorization=MY_API_TOKEN")),
            static_headers: cx
                .new(|cx| TextareaState::new(window, cx).auto_grow(2, 5).placeholder("Accept=application/json")),
            saving: false,
        }
    }

    pub(super) fn reset(&mut self, project: Option<kith_protocol::ids::ProjectId>) {
        self.project = project;
        self.document = None;
        self.load_failed = false;
        self.editing = None;
        self.saving = false;
    }

    pub(crate) fn apply(&mut self, result: Result<String, String>) {
        match result {
            Ok(document) => {
                self.document = Some(document);
                self.load_failed = false;
            }
            Err(_) if self.document.is_none() => self.load_failed = true,
            Err(_) => {}
        }
    }

    pub(crate) fn finish_save(&mut self, result: Result<String, String>) -> bool {
        let close_editor = result.is_ok() && self.editing.is_some();
        self.saving = false;
        self.apply(result);
        if close_editor {
            self.editing = None;
        }
        close_editor
    }
}

impl AppView {
    fn mcp_edit(&mut self, name: Option<String>, window: &mut Window, cx: &mut Context<Self>) {
        let Some(page) = &mut self.settings else { return };
        let value = name
            .as_ref()
            .and_then(|name| {
                serde_json::from_str::<Value>(page.mcp.document.as_ref()?).ok()?.get("mcpServers")?.get(name).cloned()
            })
            .unwrap_or_else(|| json!({}));
        let transport = match value.get("type").and_then(Value::as_str) {
            Some("sse") => McpTransport::Sse,
            Some("http") => McpTransport::Http,
            _ if value.get("url").is_some() => McpTransport::Http,
            _ => McpTransport::Stdio,
        };
        page.mcp.name.update(cx, |input, cx| input.set_value(name.as_deref().unwrap_or(""), window, cx));
        page.mcp.command.update(cx, |input, cx| {
            input.set_value(value.get("command").and_then(Value::as_str).unwrap_or(""), window, cx)
        });
        page.mcp.url.update(cx, |input, cx| {
            input.set_value(value.get("url").and_then(Value::as_str).unwrap_or(""), window, cx)
        });
        page.mcp.args.update(cx, |input, cx| input.set_value(text_list(value.get("args")), window, cx));
        page.mcp.env.update(cx, |input, cx| input.set_value(text_map(value.get("env")), window, cx));
        page.mcp.headers.update(cx, |input, cx| input.set_value(text_map(value.get("headers")), window, cx));
        page.mcp
            .static_headers
            .update(cx, |input, cx| input.set_value(text_map(value.get("staticHeaders")), window, cx));
        page.mcp.transport = transport;
        page.mcp.original = value;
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
                }
                true
            },
            window,
            cx,
        );
        focus.focus(window, cx);
    }

    fn mcp_save_entry(&mut self, delete: Option<String>, window: &mut Window, cx: &mut Context<Self>) -> bool {
        let Some(page) = &mut self.settings else { return false };
        if page.mcp.saving {
            return false;
        }
        let Some(previous) = page.mcp.document.clone() else { return false };
        let Ok(mut document) = serde_json::from_str::<Value>(&previous) else { return false };
        let Some(servers) = document.get_mut("mcpServers").and_then(Value::as_object_mut) else { return false };
        if let Some(name) = delete {
            if servers.remove(&name).is_none() {
                return true;
            }
        } else {
            let name = page.mcp.name.read(cx).value().trim().to_owned();
            let original = page.mcp.editing.clone().flatten();
            if name.is_empty() || (original.as_deref() != Some(name.as_str()) && servers.contains_key(&name)) {
                page.errors.report(&page.mcp.name, t("settings-mcp-name-error"), window, cx);
                cx.notify();
                return false;
            }
            let mut value = page.mcp.original.clone();
            let Some(fields) = value.as_object_mut() else { return false };
            let target = match page.mcp.transport {
                McpTransport::Stdio => page.mcp.command.read(cx).value().to_string(),
                McpTransport::Http | McpTransport::Sse => page.mcp.url.read(cx).value().to_string(),
            };
            if target.trim().is_empty() {
                let field = if page.mcp.transport == McpTransport::Stdio { &page.mcp.command } else { &page.mcp.url };
                page.errors.report(field, t("settings-mcp-target-error"), window, cx);
                cx.notify();
                return false;
            }
            match page.mcp.transport {
                McpTransport::Stdio => {
                    fields.insert("type".into(), json!("stdio"));
                    fields.insert("command".into(), json!(target));
                    fields.remove("url");
                    fields.remove("headers");
                    fields.remove("staticHeaders");
                    let args = page.mcp.args.read(cx).value().to_string();
                    if args != text_list(fields.get("args")) {
                        fields.insert("args".into(), json!(args.lines().map(str::to_owned).collect::<Vec<_>>()));
                    }
                    let env = page.mcp.env.read(cx).value().to_string();
                    if env != text_map(fields.get("env")) {
                        let Some(env) = parse_map(&env) else {
                            page.errors.report(&page.mcp.env, t("settings-mcp-pairs-error"), window, cx);
                            cx.notify();
                            return false;
                        };
                        fields.insert("env".into(), env);
                    }
                }
                McpTransport::Http | McpTransport::Sse => {
                    fields.insert(
                        "type".into(),
                        json!(if page.mcp.transport == McpTransport::Sse { "sse" } else { "http" }),
                    );
                    fields.insert("url".into(), json!(target));
                    fields.remove("command");
                    fields.remove("args");
                    fields.remove("env");
                    for (key, text) in [
                        ("headers", page.mcp.headers.read(cx).value().to_string()),
                        ("staticHeaders", page.mcp.static_headers.read(cx).value().to_string()),
                    ] {
                        if text != text_map(fields.get(key)) {
                            let Some(map) = parse_map(&text) else {
                                let field = if key == "headers" { &page.mcp.headers } else { &page.mcp.static_headers };
                                page.errors.report(field, t("settings-mcp-pairs-error"), window, cx);
                                cx.notify();
                                return false;
                            };
                            fields.insert(key.into(), map);
                        }
                    }
                }
            }
            if let Some(original) = original {
                servers.remove(&original);
            }
            servers.insert(name, value);
        }
        let Ok(document) = serde_json::to_string_pretty(&document) else { return false };
        let request = kith_protocol::mcp::SaveMcpDocument { previous, document };
        page.mcp.saving = true;
        let project = page.mcp.project.clone();
        if self.cmd_tx.unbounded_send(UiCmd::SaveMcp { project, request }).is_err() {
            page.mcp.saving = false;
            if page.mcp.editing.is_some() {
                page.editor_failure = Some(t("settings-link-closed").to_string());
            } else {
                super::super::error_ui::push_error(t("settings-link-closed"), window, cx);
            }
        }
        cx.notify();
        page.mcp.saving
    }

    fn render_mcp_editor(&self, cx: &mut Context<Self>) -> AnyElement {
        let Some(page) = &self.settings else { return div().into_any_element() };
        let state = &page.mcp;
        let theme = cx.theme().clone();
        let kit = theme.kit();
        let transports = [(McpTransport::Stdio, "stdio"), (McpTransport::Http, "HTTP"), (McpTransport::Sse, "SSE")]
            .into_iter()
            .map(|(transport, label)| {
                choice(
                    label,
                    state.transport == transport,
                    cx.listener(move |this, _, _, cx| {
                        if let Some(page) = &mut this.settings {
                            page.mcp.transport = transport;
                        }
                        cx.notify();
                    }),
                )
            })
            .collect();
        let transport = match state.transport {
            McpTransport::Stdio => "stdio",
            McpTransport::Http => "HTTP",
            McpTransport::Sse => "SSE",
        };
        let transport_picker = if state.saving {
            dropdown_trigger("mcp-transport", transport.into(), &kit).disabled(true).into_any_element()
        } else {
            settings_choice_button("mcp-transport", transport, transports, &kit)
        };
        let mut editor = v_flex()
            .id("mcp-editor-dialog")
            .test_support()
            .w_full()
            .gap(px(tokens::SPACE_2))
            .child(field_label(t("settings-mcp-name"), true, None, &theme))
            .child(page.errors.input(&state.name, Input::new(&state.name).disabled(state.saving), &theme))
            .child(settings_row(&theme, t("settings-mcp-transport"), None, transport_picker));
        if state.transport == McpTransport::Stdio {
            editor = editor
                .child(field_label(t("settings-mcp-command"), true, None, &theme))
                .child(page.errors.input(&state.command, Input::new(&state.command).disabled(state.saving), &theme))
                .child(field_label(t("settings-mcp-args"), false, Some(t("settings-mcp-args-hint")), &theme))
                .child(crate::focus::blur_on_outside_press(
                    &state.args,
                    Textarea::new(&state.args).rounded(px(tokens::CARD_RADIUS)).disabled(state.saving),
                ))
                .child(field_label(t("settings-mcp-env"), false, Some(t("settings-mcp-env-hint")), &theme))
                .child(crate::focus::blur_on_outside_press(
                    &state.env,
                    Textarea::new(&state.env).rounded(px(tokens::CARD_RADIUS)).disabled(state.saving),
                ))
                .children(page.errors.note(&state.env, &theme));
        } else {
            editor = editor
                .child(field_label(t("settings-mcp-url"), true, None, &theme))
                .child(page.errors.input(&state.url, Input::new(&state.url).disabled(state.saving), &theme))
                .child(field_label(t("settings-mcp-headers"), false, Some(t("settings-mcp-headers-hint")), &theme))
                .child(crate::focus::blur_on_outside_press(
                    &state.headers,
                    Textarea::new(&state.headers).rounded(px(tokens::CARD_RADIUS)).disabled(state.saving),
                ))
                .children(page.errors.note(&state.headers, &theme))
                .child(field_label(
                    t("settings-mcp-static-headers"),
                    false,
                    Some(t("settings-mcp-static-headers-hint")),
                    &theme,
                ))
                .child(crate::focus::blur_on_outside_press(
                    &state.static_headers,
                    Textarea::new(&state.static_headers).rounded(px(tokens::CARD_RADIUS)).disabled(state.saving),
                ))
                .children(page.errors.note(&state.static_headers, &theme));
        }
        if let Some(error) = &page.editor_failure {
            editor = editor.child(crate::error_ui::error_inline_note("mcp-save-error", error.clone().into(), &theme));
        }
        let actions =
            dialog_actions().child(cancel_button("mcp-cancel", t("settings-mcp-cancel"), state.saving)).child(
                dialog_action_button(Button::new("mcp-save"))
                    .primary()
                    .label(t("settings-mcp-save"))
                    .disabled(state.saving)
                    .on_click(cx.listener(|this, _, window, cx| {
                        this.mcp_save_entry(None, window, cx);
                    })),
            );
        dialog_form(editor, actions)
    }

    pub(super) fn mcp_cards(
        &self,
        project: Option<kith_protocol::ids::ProjectId>,
        theme: &Theme,
        kit: &KithTokens,
        cx: &mut Context<Self>,
    ) -> Vec<AnyElement> {
        let Some(page) = &self.settings else { return Vec::new() };
        let state = &page.mcp;
        let mut rows = Vec::new();
        let mut total = 0;
        let mut enabled = 0;
        if let Some(project_id) = &project {
            let global: Vec<_> = self
                .plugins
                .iter()
                .filter(|plugin| plugin.runtime.starts_with("mcp_") && !plugin.project_only)
                .collect();
            if !global.is_empty() {
                rows.push(settings_note_row(theme, t("settings-mcp-global-in-project")));
                for (index, plugin) in global.into_iter().enumerate() {
                    total += 1;
                    enabled += usize::from(plugin.effective.unwrap_or(false));
                    let id = plugin.id.clone();
                    let project_id = project_id.clone();
                    // Global MCP servers default to enabled when no global override is stored.
                    let inherited = plugin.global.unwrap_or(true);
                    let control = settings_switch(
                        format!("mcp-inherited-{index}"),
                        plugin.effective.unwrap_or(false),
                        cx,
                        move |this, value, _, _| {
                            let enabled = (value != inherited).then_some(value);
                            let _ = this.cmd_tx.unbounded_send(UiCmd::SetProjectPlugin {
                                project: project_id.clone(),
                                id: id.clone(),
                                enabled,
                            });
                        },
                    );
                    let row = settings_row(theme, SharedString::from(plugin.name.clone()), None, control);
                    if let Some(error) = plugin.error.as_deref().filter(|err| !err.trim().is_empty()) {
                        rows.push(
                            v_flex()
                                .w_full()
                                .gap(px(tokens::SPACE_1))
                                .pb(px(tokens::SPACE_2))
                                .child(row)
                                .child(super::super::error_ui::error_inline_note(
                                    format!("mcp-inherited-error-{index}"),
                                    error.to_owned().into(),
                                    theme,
                                ))
                                .into_any_element(),
                        );
                    } else {
                        rows.push(row);
                    }
                }
            }
            rows.push(settings_note_row(theme, t("settings-mcp-project-heading")));
        }
        if state.document.is_none() {
            if !state.load_failed {
                rows.push(settings_note_row(theme, t("settings-mcp-loading")));
            } else {
                let project = project.clone();
                rows.push(
                    h_flex()
                        .py(px(tokens::SPACE_2))
                        .child(action_button(Button::new("mcp-retry")).label(t("settings-mcp-retry")).on_click(
                            cx.listener(move |this, _, window, cx| {
                                if let Some(page) = &mut this.settings {
                                    page.mcp.load_failed = false;
                                }
                                if this.cmd_tx.unbounded_send(UiCmd::RefreshMcp { project: project.clone() }).is_err() {
                                    super::super::error_ui::push_error(t("settings-link-closed"), window, cx);
                                }
                                cx.notify();
                            }),
                        ))
                        .into_any_element(),
                );
            }
        } else {
            let document = state.document.as_deref().unwrap_or_default();
            let parsed = serde_json::from_str::<Value>(document).ok();
            if let Some(servers) = parsed.as_ref().and_then(|v| v.get("mcpServers")).and_then(Value::as_object) {
                if servers.is_empty() {
                    rows.push(settings_empty_row(IconName::Inbox, t("settings-mcp-empty")));
                }
                for (index, (name, config)) in servers.iter().enumerate() {
                    total += 1;
                    let id = project.as_ref().map_or_else(|| name.clone(), |p| format!("project_mcp.{p}.{name}"));
                    let plugin =
                        self.plugins.iter().find(|plugin| plugin.id == id && plugin.runtime.starts_with("mcp_"));
                    enabled += usize::from(plugin.is_some_and(|plugin| plugin.effective.unwrap_or(false)));
                    let name_edit = name.clone();
                    let name_delete = name.clone();
                    let project_toggle = project.clone();
                    let id_toggle = id.clone();
                    let mut controls = h_flex().items_center().gap(px(tokens::SPACE_2));
                    if let Some(plugin) = plugin {
                        controls = controls.child(settings_switch(
                            format!("mcp-switch-{index}"),
                            plugin.effective.unwrap_or(false),
                            cx,
                            move |this, value, _, _| {
                                let command = if let Some(project) = &project_toggle {
                                    // Project-scoped MCP servers default to off (explicit opt-in required).
                                    UiCmd::SetProjectPlugin {
                                        project: project.clone(),
                                        id: id_toggle.clone(),
                                        enabled: value.then_some(true),
                                    }
                                } else {
                                    // Global MCP servers default to on: turning the switch off stores `Some(false)`,
                                    // while turning it back on clears the override back to the default.
                                    UiCmd::SetPluginGlobal {
                                        id: id_toggle.clone(),
                                        enabled: (!value).then_some(false),
                                        project: None,
                                    }
                                };
                                let _ = this.cmd_tx.unbounded_send(command);
                            },
                        ));
                    } else {
                        controls = controls.child(
                            div()
                                .text_caption()
                                .text_color(theme.kit().text_muted)
                                .child(t("settings-mcp-unavailable")),
                        );
                    }
                    controls = controls
                        .child(
                            settings_icon_button(
                                ("mcp-edit", index),
                                gpui_kit::assets::IconName::Pencil,
                                t("settings-mcp-edit"),
                            )
                            .disabled(state.saving)
                            .on_click(cx.listener(move |this, _, window, cx| {
                                this.mcp_edit(Some(name_edit.clone()), window, cx)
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
                    let detail =
                        config.get("command").or_else(|| config.get("url")).and_then(Value::as_str).unwrap_or("");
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
            rows.push(
                h_flex()
                    .py(px(tokens::SPACE_2))
                    .child(
                        action_button(Button::new("mcp-add"))
                            .label(t("settings-mcp-add"))
                            .disabled(state.saving)
                            .on_click(cx.listener(|this, _, window, cx| this.mcp_edit(None, window, cx))),
                    )
                    .into_any_element(),
            );
        }
        let count = state
            .document
            .as_ref()
            .and_then(|_| settings_count_header("settings-mcp-count", "settings-mcp-count", kit, enabled, total));
        vec![settings_card_with_header(theme, kit, t("settings-tab-mcp"), count, rows)]
    }
}

#[cfg(all(test, feature = "ui-tests"))]
mod tests {
    use super::{McpTransport, parse_map};
    use crate::app::AppView;
    use crate::live::UiCmd;
    use crate::settings::{ProjectDetailTab, SettingsTab};
    use futures::channel::mpsc::unbounded;
    use gpui_kit as gpui;
    use gpui_kit::test::TestWindowExt as _;
    use gpui_kit::{AppContext as _, TestAppContext};
    use serde_json::{Value, json};

    fn plugin(id: &str, runtime: &str, effective: bool, project_only: bool) -> kith_client::PluginSummary {
        kith_client::PluginSummary {
            id: id.into(),
            name: id.into(),
            version: "1".into(),
            runtime: runtime.into(),
            state: "installed".into(),
            description: String::new(),
            tools: Vec::new(),
            error: None,
            sandbox: None,
            toggleable: true,
            project_only,
            global: None,
            project: None,
            effective: Some(effective),
        }
    }

    #[gpui::test]
    fn mcp_and_plugin_counts_follow_visible_project_state(cx: &mut TestAppContext) {
        use crate::live::UiUpdate;
        use kith_protocol::{ids::ProjectId, model::Project};

        cx.update(gpui_kit::init);
        let (cmd_tx, _commands) = unbounded();
        let (_updates, rx) = unbounded();
        let mut app = None;
        let (_, cx) = cx.add_window_view(|window, cx| {
            let view = cx.new(|cx| AppView::new((cmd_tx, rx), window, cx));
            app = Some(view.clone());
            gpui_kit::base::Root::new(view, window, cx)
        });
        let app = app.unwrap();
        let label = |key: &str, enabled: i64, total: i64| {
            crate::i18n::t_args(key, &[("enabled", enabled.into()), ("total", total.into())])
        };
        cx.update(|window, cx| {
            window.activate_window();
            let project = Project {
                id: ProjectId::new("p"),
                root_path: "/project".into(),
                name: "Project".into(),
                sandbox: None,
                memory_enabled: true,
                use_global_memory: None,
                created_at: 0,
                last_used_at: 0,
            };
            let plugins = vec![
                plugin("global", "mcp_stdio", true, false),
                plugin("project_mcp.p.local", "mcp_http", false, true),
                plugin("extension-a", "process", true, false),
                plugin("extension-b", "process", false, false),
                plugin(kith_protocol::plugins::MEMORY, "builtin", true, false),
            ];
            app.update(cx, |view, cx| {
                view.projects = vec![project.clone()];
                view.open_settings_at(SettingsTab::Mcp, None, window, cx);
                view.apply_update(0, UiUpdate::Plugins(plugins.clone()), window, cx);
                view.apply_update(
                    0,
                    UiUpdate::McpDocument {
                        project: None,
                        result: Ok(r#"{"mcpServers":{"global":{"command":"server"}}}"#.into()),
                    },
                    window,
                    cx,
                );
            });
            window.render_frame(cx);
            assert_eq!(window.find("settings-mcp-count").label(), Some(label("settings-mcp-count", 1, 1).as_ref()));
            app.update(cx, |view, cx| view.open_settings_at(SettingsTab::Plugins, None, window, cx));
            window.render_frame(cx);
            assert_eq!(
                window.find("settings-plugins-count").label(),
                Some(label("settings-plugins-count", 1, 2).as_ref())
            );
            app.update(cx, |view, cx| {
                view.open_settings_at(SettingsTab::Projects, Some(project.id.clone()), window, cx)
            });
            window.render_frame(cx);
            window.click(("project-tab", ProjectDetailTab::Mcp as usize), cx);
            app.update(cx, |view, cx| {
                view.apply_update(
                    0,
                    UiUpdate::McpDocument {
                        project: Some(project.id.clone()),
                        result: Ok(r#"{"mcpServers":{"local":{"url":"https://example.org"}}}"#.into()),
                    },
                    window,
                    cx,
                )
            });
            window.render_frame(cx);
            assert_eq!(window.find("settings-mcp-count").label(), Some(label("settings-mcp-count", 1, 2).as_ref()));
            window.click(("project-tab", ProjectDetailTab::Plugins as usize), cx);
            window.render_frame(cx);
            assert_eq!(
                window.find("settings-plugins-count").label(),
                Some(label("settings-plugins-count", 1, 2).as_ref())
            );
        });
    }

    #[gpui::test]
    fn transport_selection_saves_the_selected_protocol_and_keeps_other_fields(cx: &mut TestAppContext) {
        use crate::live::UiUpdate;

        cx.update(|cx| {
            gpui_kit::init(cx);
            cx.set_reduce_motion(true);
        });
        let (cmd_tx, mut commands) = unbounded();
        let (_updates, rx) = unbounded();
        let mut app = None;
        let (_, cx) = cx.add_window_view(|window, cx| {
            let view = cx.new(|cx| AppView::new((cmd_tx, rx), window, cx));
            app = Some(view.clone());
            gpui_kit::base::Root::new(view, window, cx)
        });
        let app = app.unwrap();
        cx.update(|window, cx| {
            window.activate_window();
            app.update(cx, |view, cx| {
                view.open_settings_at(SettingsTab::Mcp, None, window, cx);
                view.apply_update(0, UiUpdate::McpDocument {
                    project: None,
                    result: Ok(r#"{"mcpServers":{"example":{"type":"sse","url":"https://example.com/sse","description":"kept","headers":{"Authorization":"MCP_TOKEN"}}}}"#.into()),
                }, window, cx);
            });
            while commands.try_recv().is_ok() {}
            window.render_frame(cx);
            window.click(("mcp-edit", 0usize), cx);
            window.render_frame(cx);
            assert!(window.try_find("mcp-editor-dialog").is_some());
            assert!(app.read(cx).settings.as_ref().unwrap().mcp.transport == McpTransport::Sse);
            window.click("mcp-transport", cx);
            window.render_frame(cx);
            window.within("popup-menu").click(0usize, cx);
            window.render_frame(cx);
            assert!(app.read(cx).settings.as_ref().unwrap().mcp.transport == McpTransport::Stdio);
        });
        cx.run_until_parked();
        cx.update(|window, cx| {
            window.click("mcp-transport", cx);
            window.render_frame(cx);
            window.within("popup-menu").click(1usize, cx);
            window.render_frame(cx);
            window.click("mcp-save", cx);
            window.render_frame(cx);
            window.click("dialog-close-button", cx);
            window.render_frame(cx);
            assert!(window.try_find("mcp-editor-dialog").is_some());
            let request = std::iter::from_fn(|| commands.try_recv().ok())
                .find_map(|command| match command {
                    UiCmd::SaveMcp { request, .. } => Some(request),
                    _ => None,
                })
                .unwrap();
            let document: Value = serde_json::from_str(&request.document).unwrap();
            let server = &document["mcpServers"]["example"];
            assert_eq!(server["type"], "http");
            assert_eq!(server["url"], "https://example.com/sse");
            assert_eq!(server["description"], "kept");
            app.update(cx, |view, cx| {
                view.apply_update(0, UiUpdate::McpDocument { project: None, result: Ok(request.previous) }, window, cx);
            });
            window.render_frame(cx);
            assert!(window.try_find("mcp-editor-dialog").is_some());
            app.update(cx, |view, cx| {
                view.apply_update(0, UiUpdate::McpSaved { project: None, result: Ok(request.document) }, window, cx);
            });
            assert_eq!(server["headers"]["Authorization"], "MCP_TOKEN");
        });
    }

    #[gpui::test]
    fn mcp_dialog_heading_blurs_args_textarea_and_keeps_dialog_open(cx: &mut TestAppContext) {
        use crate::live::UiUpdate;
        use gpui_kit::Focusable as _;
        use gpui_kit::component::WindowExt as _;

        cx.update(gpui_kit::init);
        let (cmd_tx, _commands) = unbounded();
        let (_updates, rx) = unbounded();
        let mut app = None;
        let (_, cx) = cx.add_window_view(|window, cx| {
            let view = cx.new(|cx| AppView::new((cmd_tx, rx), window, cx));
            app = Some(view.clone());
            gpui_kit::base::Root::new(view, window, cx)
        });
        let app = app.unwrap();
        cx.update(|window, cx| {
            window.activate_window();
            app.update(cx, |view, cx| {
                view.open_settings_at(SettingsTab::Mcp, None, window, cx);
                view.apply_update(
                    0,
                    UiUpdate::McpDocument {
                        project: None,
                        result: Ok(r#"{"mcpServers":{"stdio":{"command":"npx","args":["-y","server"]}}}"#.into()),
                    },
                    window,
                    cx,
                );
            });
            window.render_frame(cx);
            window.click(("mcp-edit", 0usize), cx);
            window.render_frame(cx);
        });
        cx.run_until_parked();
        cx.update(|window, cx| {
            let args = app.read(cx).settings.as_ref().unwrap().mcp.args.clone();
            args.focus_handle(cx).focus(window, cx);
            window.render_frame(cx);
            assert!(args.focus_handle(cx).is_focused(window));
            window.click("dialog-heading", cx);
            window.render_frame(cx);
        });
        cx.run_until_parked();
        cx.update(|window, cx| {
            window.render_frame(cx);
            let args = app.read(cx).settings.as_ref().unwrap().mcp.args.clone();
            assert!(!args.focus_handle(cx).is_focused(window));
            let focused = window.focused(cx);
            assert!(focused.is_some() && focused == gpui_kit::base::active_focus_trap(window, cx));
            assert!(window.has_active_dialog(cx));
        });
    }

    #[test]
    fn credential_pairs_allow_equals_in_values_and_reject_duplicate_names() {
        assert_eq!(
            parse_map("Authorization=TOKEN=VERSION\nX-Key=OTHER"),
            Some(json!({
                "Authorization": "TOKEN=VERSION", "X-Key": "OTHER"
            }))
        );
        assert!(parse_map("A=one\nA=two").is_none());
        assert!(parse_map("missing separator").is_none());
    }
}
