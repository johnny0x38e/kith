use super::*;
use kith_protocol::ids::RuleId;
use kith_protocol::permission::{Effect, PermissionRule, RuleInput};

pub(crate) struct RuleEditor {
    id: Option<RuleId>,
    scope: RuleScope,
    owner: Option<String>,
    effect: Effect,
    action: Entity<InputState>,
    resource: Entity<InputState>,
    pub(crate) saving: bool,
}

fn effect_key(effect: Effect) -> &'static str {
    match effect {
        Effect::Allow => "settings-rule-allow",
        Effect::Ask => "settings-rule-ask",
        Effect::Deny => "settings-rule-deny",
    }
}

impl AppView {
    fn edit_rule(&mut self, rule: Option<&PermissionRule>, window: &mut Window, cx: &mut Context<Self>) {
        let Some(page) = &mut self.settings else { return };
        let action = cx.new(|cx| InputState::new(window, cx).placeholder(t("settings-rule-action-example")));
        let resource = cx.new(|cx| InputState::new(window, cx).placeholder(t("settings-rule-resource-example")));
        if let Some(rule) = rule {
            action.update(cx, |input, cx| input.set_value(&rule.action, window, cx));
            resource.update(cx, |input, cx| input.set_value(&rule.resource, window, cx));
        }
        page.error = None;
        page.rule_editor = Some(RuleEditor {
            id: rule.map(|r| r.id.clone()),
            scope: rule.map_or(RuleScope::Global, |r| r.scope),
            owner: rule.and_then(|r| r.owner_id.clone()),
            effect: rule.map_or(Effect::Deny, |r| r.effect),
            action,
            resource,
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

    fn save_rule(&mut self, cx: &mut Context<Self>) {
        let Some(page) = &mut self.settings else { return };
        let Some(editor) = &mut page.rule_editor else { return };
        if editor.saving {
            return;
        }
        let input = RuleInput {
            scope: editor.scope,
            owner_id: editor.owner.clone(),
            effect: editor.effect,
            action: editor.action.read(cx).value().trim().to_owned(),
            resource: editor.resource.read(cx).value().trim().to_owned(),
        };
        if input.action.is_empty()
            || input.resource.is_empty()
            || (input.scope != RuleScope::Global && input.owner_id.is_none())
        {
            page.error = Some(t("settings-rule-invalid").to_string());
        } else if self.cmd_tx.unbounded_send(UiCmd::SaveRule(editor.id.clone(), input)).is_err() {
            page.error = Some(t("settings-link-closed").to_string());
        } else {
            page.error = None;
            editor.saving = true;
        }
        cx.notify();
    }

    fn rule_targets(&self, scope: RuleScope) -> Vec<(String, String)> {
        match scope {
            RuleScope::Global => Vec::new(),
            RuleScope::Project => self.projects.iter().map(|p| (p.id.to_string(), p.name.clone())).collect(),
            RuleScope::Session => {
                self.sessions.iter().map(|s| (s.id.to_string(), crate::live::session_label(s))).collect()
            }
        }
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
        let scopes = [RuleScope::Global, RuleScope::Project, RuleScope::Session]
            .into_iter()
            .map(|scope| {
                choice(
                    t(scope_key(scope)),
                    editor.scope == scope,
                    cx.listener(move |this, _, _, cx| {
                        let owner = this.current_session().and_then(|s| match scope {
                            RuleScope::Global => None,
                            RuleScope::Project => Some(s.project_id.to_string()),
                            RuleScope::Session => Some(s.id.to_string()),
                        });
                        this.change_rule(cx, |e| {
                            if e.scope != scope {
                                e.scope = scope;
                                e.owner = owner;
                            }
                        });
                    }),
                )
            })
            .collect();
        let mut form = v_flex()
            .w_full()
            .min_w_0()
            .child(settings_row(
                theme,
                t("settings-rule-effect"),
                None,
                segmented_control("rule-effect", kit, effects, editor.saving),
            ))
            .child(settings_row(
                theme,
                t("settings-rule-scope"),
                None,
                segmented_control("rule-scope", kit, scopes, editor.saving),
            ));
        if editor.scope != RuleScope::Global {
            let mut label = editor.owner.clone().unwrap_or_else(|| t("settings-rule-target").to_string());
            let choices = self
                .rule_targets(editor.scope)
                .into_iter()
                .map(|(id, name)| {
                    let selected = editor.owner.as_ref() == Some(&id);
                    let name = format!(
                        "{} · {}",
                        name.chars().take(22).collect::<String>(),
                        id.chars().skip(id.chars().count().saturating_sub(8)).collect::<String>()
                    );
                    if selected {
                        label.clone_from(&name);
                    }
                    choice(
                        name,
                        selected,
                        cx.listener(move |this, _, _, cx| this.change_rule(cx, |e| e.owner = Some(id.clone()))),
                    )
                })
                .collect();
            form = form.child(settings_row(
                theme,
                t(scope_key(editor.scope)),
                None,
                settings_choice_button("rule-target", label, choices),
            ));
        }
        for (key, input) in [("settings-rule-action", &editor.action), ("settings-rule-resource", &editor.resource)] {
            form = form.child(div().py(px(tokens::SPACE_1)).text_ui_small().child(t(key))).child(Input::new(input));
        }
        form.child(
            h_flex()
                .justify_end()
                .gap(px(tokens::SPACE_2))
                .py(px(tokens::SPACE_2))
                .child(
                    pill(Button::new("rule-cancel")).disabled(editor.saving).label(t("settings-rule-cancel")).on_click(
                        cx.listener(|this, _, _, cx| {
                            if let Some(page) = &mut this.settings {
                                page.rule_editor = None;
                                page.error = None;
                                cx.notify();
                            }
                        }),
                    ),
                )
                .child(
                    pill(Button::new("rule-save"))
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
            pill(Button::new("rule-add"))
                .label(t("settings-rule-add"))
                .on_click(cx.listener(|this, _, window, cx| this.edit_rule(None, window, cx)))
                .into_any_element()
        });
        let mut rows = vec![
            div()
                .py(px(tokens::SPACE_2))
                .text_ui_small()
                .text_color(theme.muted_foreground)
                .child(t("settings-rule-hint"))
                .into_any_element(),
        ];
        if let Some(editor) = editing {
            rows.push(self.rule_form(editor, theme, kit, cx));
        } else if self.rules.is_empty() {
            rows.push(settings_empty_row(theme, t("settings-rules-empty")));
        }
        for (index, rule) in self.rules.iter().enumerate() {
            let id = rule.id.clone();
            let edit_id = id.clone();
            let title = format!("{} · {} · {}", t(effect_key(rule.effect)), t(scope_key(rule.scope)), rule.action);
            let detail = match &rule.owner_id {
                Some(owner) => format!("{} · {}", owner, rule.resource),
                None => rule.resource.clone(),
            };
            let controls = h_flex()
                .gap(px(tokens::SPACE_1))
                .child(
                    pill(Button::new(("edit-rule", index)))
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
                    pill(Button::new(("delete-rule", index)))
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
            rows.push(settings_row(theme, title, Some(detail.into()), controls.into_any_element()));
        }
        settings_card_with_header(theme, kit, t("settings-rules"), add, rows)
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
                editor.action.update(cx, |s,cx| s.set_value("shell.exec",window,cx));
                editor.resource.update(cx, |s,cx| s.set_value("git push*",window,cx));
                view.save_rule(cx);
            });
            let (id, input) = std::iter::from_fn(|| commands.try_recv().ok()).find_map(|cmd| match cmd {
                UiCmd::SaveRule(id, input) => Some((id, input)), _ => None,
            }).unwrap();
            assert!(id.is_none());
            assert_eq!(input.scope, RuleScope::Global);
            assert_eq!(input.effect, Effect::Deny);
            let rule = PermissionRule {
                id: RuleId::new("saved"), scope: input.scope, effect: input.effect, owner_id: None,
                action: input.action, resource: input.resource, created_at: 1, origin: "user".into(),
            };
            app.update(cx, |view,cx| {
                view.apply_update(0, UiUpdate::RuleSaved(Ok(())), window,cx);
                view.apply_update(0, UiUpdate::Rules(vec![rule.clone()]), window,cx);
            });
            window.render_frame(cx);
            window.click(("edit-rule",0usize), cx);
            window.render_frame(cx);
            app.update(cx, |view,cx| {
                let editor = view.settings.as_ref().unwrap().rule_editor.as_ref().unwrap();
                assert_eq!(editor.id.as_ref(), Some(&rule.id));
                assert_eq!(editor.resource.read(cx).value().as_ref(), "git push*");
                view.change_rule(cx, |editor| editor.effect = Effect::Ask);
                view.save_rule(cx);
            });
            assert!(matches!(commands.try_recv(), Ok(UiCmd::SaveRule(Some(id), input)) if id == rule.id && input.effect == Effect::Ask));
        });
    }
}
