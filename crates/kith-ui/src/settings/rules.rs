use super::dialogs::{SettingsEditor, cancel_button, confirm_delete};
use super::*;
use crate::session_actions::{dialog_action_button, dialog_actions, dialog_form};
use crate::theme::KithTheme as _;
use kith_protocol::ids::RuleId;
use kith_protocol::permission::{Effect, PermissionRule, RuleInput};

pub(crate) struct RuleRow {
    action: Entity<InputState>,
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

fn effect_key(effect: Effect) -> &'static str {
    match effect {
        Effect::Allow => "settings-rule-allow",
        Effect::Ask => "settings-rule-ask",
        Effect::Deny => "settings-rule-deny",
    }
}

fn rule_row(window: &mut Window, cx: &mut Context<AppView>, action: &str, resource: &str) -> RuleRow {
    let action_input = cx.new(|cx| InputState::new(window, cx).placeholder(t("settings-rule-action-example")));
    let resource_input = cx.new(|cx| InputState::new(window, cx).placeholder(t("settings-rule-resource-example")));
    if !action.is_empty() {
        action_input.update(cx, |input, cx| input.set_value(action, window, cx));
    }
    if !resource.is_empty() {
        resource_input.update(cx, |input, cx| input.set_value(resource, window, cx));
    }
    RuleRow { action: action_input, resource: resource_input }
}

impl AppView {
    fn edit_rule(&mut self, rule: Option<&PermissionRule>, window: &mut Window, cx: &mut Context<Self>) {
        let row = rule_row(
            window,
            cx,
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
            cx.notify();
        }
    }

    fn add_rule_row(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(editor) = self.settings.as_mut().and_then(|page| page.rule_editor.as_mut()) else { return };
        if editor.saving {
            return;
        }
        editor.rows.push(rule_row(window, cx, "", ""));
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
            let action = row.action.read(cx).value().trim().to_owned();
            let resource = row.resource.read(cx).value().trim().to_owned();
            if action.is_empty() || resource.is_empty() {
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
        let remove_width = px(tokens::COMPOSER_TRIGGER_HEIGHT);
        let mut list = v_flex().w_full().min_w_0().gap(px(tokens::SPACE_2));
        for (index, row) in editor.rows.iter().enumerate() {
            let mut line = h_flex()
                .w_full()
                .min_w_0()
                .items_center()
                .gap(px(tokens::SPACE_2))
                .child(
                    crate::focus::attach_outside_blur(div().flex_1().min_w_0(), &row.action)
                        .child(Input::new(&row.action).disabled(editor.saving)),
                )
                .child(
                    crate::focus::attach_outside_blur(div().flex_1().min_w_0(), &row.resource)
                        .child(Input::new(&row.resource).disabled(editor.saving)),
                );
            if multiple {
                line = line.child(
                    settings_icon_button(("rule-remove-row", index), IconName::Close, t("settings-rule-remove-row"))
                        .disabled(editor.saving)
                        .on_click(cx.listener(move |this, _, _, cx| this.remove_rule_row(index, cx))),
                );
            }
            list = list.child(line);
        }
        let mut headings = h_flex()
            .w_full()
            .min_w_0()
            .gap(px(tokens::SPACE_2))
            .text_ui_small()
            .child(div().flex_1().min_w_0().child(t("settings-rule-action")))
            .child(div().flex_1().min_w_0().child(t("settings-rule-resource")));
        if multiple {
            headings = headings.child(div().w(remove_width).flex_none());
        }
        let rows =
            v_flex().w_full().min_w_0().gap(px(tokens::SPACE_1_5)).pt(px(tokens::SPACE_2)).child(headings).child(list);
        let body = v_flex()
            .id("rule-editor-dialog")
            .test_support()
            .w_full()
            .min_w_0()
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
            .child(rows)
            .when_some(editor.failure.clone(), |form, message| {
                form.child(crate::error_ui::field_message("rule-validation", message, theme))
            });
        let body = body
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
        if self.rules.is_empty() {
            rows.push(settings_empty_row(IconName::Inbox, t("settings-rules-empty")));
        }
        for (index, rule) in self.rules.iter().enumerate() {
            let id = rule.id.clone();
            let edit_id = id.clone();
            let title = format!("{} · {} · {}", t(effect_key(rule.effect)), t(scope_key(rule.scope)), rule.action);
            let detail = match &rule.scope_id {
                Some(scope_id) => format!("{} · {}", scope_id, rule.resource),
                None => rule.resource.clone(),
            };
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
        let header_title = h_flex().items_center().gap(px(tokens::SPACE_1)).child(t("settings-rules")).child(
            h_flex()
                .id("setting-rules-help")
                .p(px(tokens::SPACE_1))
                .text_color(theme.kit().text_muted)
                .child(Icon::new(IconName::Info).size(px(tokens::ICON_SIZE_SMALL)))
                .tooltip(|window, cx| crate::tooltip::caption_tooltip(t("settings-rule-hint"), window, cx)),
        );
        settings_card_with_header(theme, kit, header_title, add, rows)
    }
}

#[cfg(all(test, feature = "ui-tests"))]
mod tests {
    use super::{AppView, Effect, PermissionRule, RuleId, RuleScope, SettingsTab, UiCmd};
    use crate::live::UiUpdate;
    use crate::theme::tokens;
    use futures::channel::mpsc::unbounded;
    use gpui_kit as gpui;
    use gpui_kit::component::WindowExt as _;
    use gpui_kit::test::TestWindowExt as _;
    use gpui_kit::{AppContext as _, ScrollDelta, TestAppContext, point, px, size};

    #[gpui::test]
    fn rule_dialogs_add_edit_and_confirm_delete(cx: &mut TestAppContext) {
        cx.update(|cx| {
            gpui_kit::init(cx);
            cx.set_reduce_motion(true);
        });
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
            app.update(cx, |view, cx| view.open_settings_at(SettingsTab::Permissions, None, window, cx));
            window.render_frame(cx);
            window.click("rule-add", cx);
            window.render_frame(cx);
            assert!(window.try_find("rule-editor-dialog").is_some());
            let surface = window.within("dialog").find("surface").bounds();
            let title = window.find("dialog-heading").bounds();
            let close = window.find("dialog-close-button").bounds();
            let inset = title.left() - surface.left();
            assert!(inset >= px(tokens::DIALOG_PADDING_X));
            assert_eq!(surface.right() - close.right(), inset);
            assert_eq!(title.center().y, close.center().y);
            app.update(cx, |view, cx| {
                let editor = view.settings.as_ref().unwrap().rule_editor.as_ref().unwrap();
                assert_eq!(editor.effect, Effect::Deny);
                assert_eq!(editor.scope, RuleScope::Global);
                assert_eq!(editor.rows.len(), 1);
                editor.rows[0].action.update(cx, |s, cx| s.set_value("shell.exec", window, cx));
                editor.rows[0].resource.update(cx, |s, cx| s.set_value("git push*", window, cx));
                view.save_rule(cx);
            });
            let (id, inputs) = std::iter::from_fn(|| commands.try_recv().ok())
                .find_map(|cmd| match cmd {
                    UiCmd::SaveRules(id, inputs) => Some((id, inputs)),
                    _ => None,
                })
                .unwrap();
            assert!(id.is_none());
            assert_eq!(inputs.len(), 1);
            let input = &inputs[0];
            assert_eq!(input.scope, RuleScope::Global);
            assert_eq!(input.scope_id, None);
            assert_eq!(input.effect, Effect::Deny);
            let rule = PermissionRule {
                id: RuleId::new("saved"),
                scope: input.scope,
                effect: input.effect,
                scope_id: None,
                action: input.action.clone(),
                resource: input.resource.clone(),
                created_at: 1,
                origin: "user".into(),
            };
            app.update(cx, |view, cx| {
                view.apply_update(0, UiUpdate::RuleSaved(Ok(())), window, cx);
                view.apply_update(0, UiUpdate::Rules(vec![rule.clone()]), window, cx);
            });
            window.render_frame(cx);
            window.click(("edit-rule", 0usize), cx);
            window.render_frame(cx);
            window.click("dialog-close-button", cx);
            window.render_frame(cx);
            assert!(app.read(cx).settings.as_ref().unwrap().rule_editor.is_none());
            window.click(("edit-rule", 0usize), cx);
            window.render_frame(cx);
            app.update(cx, |view, cx| {
                let editor = view.settings.as_ref().unwrap().rule_editor.as_ref().unwrap();
                assert_eq!(editor.id.as_ref(), Some(&rule.id));
                assert_eq!(editor.rows[0].resource.read(cx).value().as_ref(), "git push*");
                view.change_rule(cx, |editor| editor.effect = Effect::Ask);
                view.save_rule(cx);
            });
            assert!(matches!(
                commands.try_recv(),
                Ok(UiCmd::SaveRules(Some(id), inputs))
                    if id == rule.id && inputs.len() == 1 && inputs[0].effect == Effect::Ask
            ));
            app.update(cx, |view, cx| view.apply_update(0, UiUpdate::RuleSaved(Ok(())), window, cx));
            window.render_frame(cx);
            window.click(("delete-rule", 0usize), cx);
            window.render_frame(cx);
            assert!(window.has_active_dialog(cx));
            assert!(commands.try_recv().is_err());
            window.click("cancel", cx);
            window.render_frame(cx);
            assert!(commands.try_recv().is_err());
            window.click(("delete-rule", 0usize), cx);
            window.render_frame(cx);
            window.click("ok", cx);
            assert!(matches!(commands.try_recv(), Ok(UiCmd::DeleteRule(id)) if id == rule.id));

            window.render_frame(cx);
            window.click("rule-add", cx);
            for _ in 0..20 {
                window.render_frame(cx);
                window.click("rule-add-row", cx);
            }
            window.render_frame(cx);
            assert_eq!(app.read(cx).settings.as_ref().unwrap().rule_editor.as_ref().unwrap().rows.len(), 21);
            let surface = window.within("dialog").find("surface").bounds();
            let save = window.find("rule-save").bounds();
            assert_eq!(surface.size.width, px(tokens::DIALOG_WIDTH));
            assert!(surface.size.height < px(660.));
            assert!(save.bottom() <= surface.bottom() - px(tokens::DIALOG_PADDING_Y));

            let first_row = window.find(("rule-remove-row", 0usize)).bounds();
            let viewport = window.find("dialog-scroll-viewport").bounds();
            assert!((surface.right() - viewport.right() - px(1.)).abs() <= px(1.));
            assert!(viewport.right() - first_row.right() >= px(tokens::DIALOG_PADDING_X - 1.));
            window.scroll(("rule-remove-row", 0usize), ScrollDelta::Pixels(point(px(0.), px(-160.))), cx);
            window.render_frame(cx);
            assert!(window.find(("rule-remove-row", 0usize)).bounds().top() < first_row.top());
            assert_eq!(window.find("rule-save").bounds(), save);
            window.click("rule-cancel", cx);
            assert!(app.read(cx).settings.as_ref().unwrap().rule_editor.is_none());
        });
    }

    #[gpui::test]
    fn save_multiple_action_resource_rows_as_global_rules(cx: &mut TestAppContext) {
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
            app.update(cx, |view, cx| view.open_settings_at(SettingsTab::Permissions, None, window, cx));
            window.render_frame(cx);
            window.click("rule-add", cx);
            window.render_frame(cx);
            app.update(cx, |view, cx| {
                let editor = view.settings.as_ref().unwrap().rule_editor.as_ref().unwrap();
                editor.rows[0].action.update(cx, |s, cx| s.set_value("shell.exec", window, cx));
                editor.rows[0].resource.update(cx, |s, cx| s.set_value("git push*", window, cx));
                view.add_rule_row(window, cx);
                view.add_rule_row(window, cx);
                let editor = view.settings.as_ref().unwrap().rule_editor.as_ref().unwrap();
                assert_eq!(editor.rows.len(), 3);
                editor.rows[1].action.update(cx, |s, cx| s.set_value("fs.write", window, cx));
                editor.rows[1].resource.update(cx, |s, cx| s.set_value("*/.env", window, cx));
                editor.rows[2].action.update(cx, |s, cx| s.set_value("net.fetch", window, cx));
                editor.rows[2].resource.update(cx, |s, cx| s.set_value("example.com", window, cx));
                view.remove_rule_row(2, cx);
                view.save_rule(cx);
            });
            let (id, inputs) = std::iter::from_fn(|| commands.try_recv().ok())
                .find_map(|cmd| match cmd {
                    UiCmd::SaveRules(id, inputs) => Some((id, inputs)),
                    _ => None,
                })
                .unwrap();
            assert!(id.is_none());
            assert_eq!(inputs.len(), 2);
            assert!(inputs.iter().all(|input| input.scope == RuleScope::Global
                && input.scope_id.is_none()
                && input.effect == Effect::Deny));
            assert_eq!(
                inputs.iter().map(|input| (input.action.as_str(), input.resource.as_str())).collect::<Vec<_>>(),
                vec![("shell.exec", "git push*"), ("fs.write", "*/.env")]
            );
        });
    }

    #[gpui::test]
    fn rule_dialog_heading_blurs_action_input_and_keeps_dialog_open(cx: &mut TestAppContext) {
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
            let action = app.read(cx).settings.as_ref().unwrap().rule_editor.as_ref().unwrap().rows[0].action.clone();
            action.focus_handle(cx).focus(window, cx);
            window.render_frame(cx);
            assert!(action.focus_handle(cx).is_focused(window));
            window.click("dialog-heading", cx);
            window.render_frame(cx);
        });
        cx.run_until_parked();
        cx.update(|window, cx| {
            window.render_frame(cx);
            let action = app.read(cx).settings.as_ref().unwrap().rule_editor.as_ref().unwrap().rows[0].action.clone();
            assert!(!action.focus_handle(cx).is_focused(window));
            let focused = window.focused(cx);
            assert!(focused.is_some() && focused == gpui_kit::base::active_focus_trap(window, cx));
            assert!(window.has_active_dialog(cx));
        });
    }
}
