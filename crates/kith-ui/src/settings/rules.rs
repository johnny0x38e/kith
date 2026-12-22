use super::*;
use crate::theme::KithTheme as _;
use crate::tooltip::CaptionTooltipExt as _;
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
        page.error = None;
        page.rule_editor = Some(RuleEditor {
            id: rule.map(|r| r.id.clone()),
            scope: rule.map_or(RuleScope::Global, |r| r.scope),
            scope_id: rule.and_then(|r| r.scope_id.clone()),
            effect: rule.map_or(Effect::Deny, |r| r.effect),
            rows: vec![row],
            saving: false,
        });
        cx.notify();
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
            page.error = Some(t("settings-rule-invalid").to_string());
        } else if duplicate {
            page.error = Some(t("settings-rule-duplicate").to_string());
        } else if self.cmd_tx.unbounded_send(UiCmd::SaveRules(editor.id.clone(), inputs)).is_err() {
            page.error = Some(t("settings-link-closed").to_string());
        } else {
            page.error = None;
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
                .child(div().flex_1().min_w_0().child(Input::new(&row.action)))
                .child(div().flex_1().min_w_0().child(Input::new(&row.resource)));
            if multiple {
                line = line.child(
                    Button::new(("rule-remove-row", index))
                        .ghost()
                        .h(px(tokens::COMPOSER_TRIGGER_HEIGHT))
                        .w(px(tokens::COMPOSER_TRIGGER_HEIGHT))
                        .rounded(px(tokens::RADIUS_PILL))
                        .icon(IconName::Close)
                        .caption_tooltip(t("settings-rule-remove-row"))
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
        let rows = v_flex()
            .w_full()
            .min_w_0()
            .gap(px(tokens::SPACE_1_5))
            .py(px(tokens::SPACE_2))
            .child(headings)
            .child(list)
            .child(
                h_flex().child(
                    action_button(Button::new("rule-add-row"))
                        .ghost()
                        .icon(IconName::Plus)
                        .label(t("settings-rule-add-row"))
                        .disabled(editor.saving)
                        .on_click(cx.listener(|this, _, window, cx| this.add_rule_row(window, cx))),
                ),
            );
        v_flex()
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
            .child(
                h_flex()
                    .justify_end()
                    .gap(px(tokens::SPACE_2))
                    .py(px(tokens::SPACE_2))
                    .child(
                        action_button(Button::new("rule-cancel"))
                            .disabled(editor.saving)
                            .label(t("settings-rule-cancel"))
                            .on_click(cx.listener(|this, _, _, cx| {
                                if let Some(page) = &mut this.settings {
                                    page.rule_editor = None;
                                    page.error = None;
                                    cx.notify();
                                }
                            })),
                    )
                    .child(
                        action_button(Button::new("rule-save"))
                            .disabled(editor.saving)
                            .primary()
                            .label(t("settings-rule-save"))
                            .on_click(cx.listener(|this, _, _, cx| this.save_rule(cx))),
                    ),
            )
            .into_any_element()
    }

    pub(super) fn rules_card(&self, theme: &Theme, kit: &KithTokens, cx: &mut Context<Self>) -> AnyElement {
        let editing = self.settings.as_ref().and_then(|page| page.rule_editor.as_ref());
        let add = editing.is_none().then(|| {
            action_button(Button::new("rule-add"))
                .label(t("settings-rule-add"))
                .on_click(cx.listener(|this, _, window, cx| this.edit_rule(None, window, cx)))
                .into_any_element()
        });
        let mut rows = Vec::new();
        if let Some(editor) = editing {
            rows.push(self.rule_form(editor, theme, kit, cx));
        } else if self.rules.is_empty() {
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
            let controls = h_flex()
                .gap(px(tokens::SPACE_1))
                .child(
                    action_button(Button::new(("edit-rule", index)))
                        .ghost()
                        .disabled(editing.is_some())
                        .label(t("settings-rule-edit"))
                        .on_click(cx.listener(move |this, _, window, cx| {
                            if let Some(rule) = this.rules.iter().find(|r| r.id == edit_id).cloned() {
                                this.edit_rule(Some(&rule), window, cx);
                            }
                        })),
                )
                .child(
                    action_button(Button::new(("delete-rule", index)))
                        .ghost()
                        .disabled(editing.is_some())
                        .label(t("settings-rule-delete"))
                        .on_click(cx.listener(move |this, _, _, cx| {
                            if this.cmd_tx.unbounded_send(UiCmd::DeleteRule(id.clone())).is_err() {
                                this.link = t("settings-link-closed").to_string();
                                cx.notify();
                            }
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
    use futures::channel::mpsc::unbounded;
    use gpui_kit as gpui;
    use gpui_kit::test::TestWindowExt as _;
    use gpui_kit::{AppContext as _, TestAppContext, px, size};

    #[gpui::test]
    fn add_deny_then_edit_existing_rule(cx: &mut TestAppContext) {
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
}
