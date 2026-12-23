use super::{AppView, t, tokens};
use crate::settings_config::SettingsTab;
use crate::theme::{KithTextStyle as _, KithTheme as _};
use gpui_kit::assets::IconName;
use gpui_kit::base::{InteractiveElementExt as _, TestSupportExt as _};
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::menu::{DropdownMenu as _, PopupMenuItem};
use gpui_kit::component::{ActiveTheme as _, Icon, Sizable as _, TitleBar, h_flex, input, window_corner_radii};
use gpui_kit::*;

fn menu_button(id: &'static str) -> Button {
    Button::new(id).ghost().small().label(t(id)).h(px(tokens::TAB_HEIGHT)).rounded(px(tokens::CONTROL_RADIUS))
}

fn command(
    view: &WeakEntity<AppView>,
    key: &'static str,
    run: fn(&mut AppView, &mut Window, &mut Context<AppView>),
) -> PopupMenuItem {
    let view = view.clone();
    PopupMenuItem::new(t(key)).on_click(move |_, window, cx| {
        let _ = view.update(cx, |this, cx| run(this, window, cx));
    })
}

impl AppView {
    pub(crate) fn window_bar(&self, window: &Window, cx: &mut Context<Self>) -> impl IntoElement {
        let view = cx.entity().downgrade();
        let file = menu_button("menu-file").dropdown_menu(move |menu, _, _| {
            menu.item(command(&view, "sidebar-new-session", |this, _, cx| this.new_session(cx)))
                .item(command(&view, "sidebar-add-project", Self::add_project))
                .separator()
                .item(command(&view, "sidebar-settings", Self::show_settings))
                .item(PopupMenuItem::new(t("menu-quit")).on_click(|_, window, _| window.remove_window()))
        });
        let edit = menu_button("menu-edit").dropdown_menu(|menu, window, cx| {
            let focus = window.focused(cx);
            let mut menu = match &focus {
                Some(handle) => menu.action_context(handle.clone()),
                None => menu,
            };
            let actions: [(&str, Box<dyn Action>); 6] = [
                ("menu-undo", Box::new(input::Undo)),
                ("menu-redo", Box::new(input::Redo)),
                ("menu-cut", Box::new(input::Cut)),
                ("menu-copy", Box::new(input::Copy)),
                ("menu-paste", Box::new(input::Paste)),
                ("menu-select-all", Box::new(input::SelectAll)),
            ];
            for (key, action) in actions {
                if key == "menu-cut" {
                    menu = menu.separator();
                }
                let disabled =
                    !focus.as_ref().is_some_and(|handle| window.is_action_available_in(&*action, handle, cx));
                menu = menu.menu_with_disabled(t(key), action, disabled);
            }
            menu
        });
        let in_settings = self.settings.is_some();
        let view = cx.entity().downgrade();
        let sidebar = self.sidebar_hint();
        let drawer = self.drawer_hint();
        let display = menu_button("menu-view").dropdown_menu(move |menu, _, _| {
            if in_settings {
                menu.item(PopupMenuItem::new(t("toolbar-search")).disabled(true))
                    .item(PopupMenuItem::new(t(sidebar)).disabled(true))
                    .item(PopupMenuItem::new(t(drawer)).disabled(true))
            } else {
                menu.item(command(&view, "toolbar-search", Self::open_palette))
                    .item(command(&view, sidebar, |this, _, cx| this.toggle_sidebar(cx)))
                    .item(command(&view, drawer, |this, _, cx| this.toggle_drawer(cx)))
            }
        });
        let view = cx.entity().downgrade();
        let help = menu_button("menu-help").dropdown_menu(move |menu, _, _| {
            menu.item(command(&view, "settings-tab-about", |this, window, cx| {
                this.open_settings_at(SettingsTab::About, None, window, cx);
            }))
        });

        // Exclude only the controls from the native caption hit test. Leave the remaining width draggable.
        let mut controls = h_flex()
            .id("window-menu")
            .flex_none()
            .h_full()
            .items_center()
            .occlude()
            .on_mouse_down(MouseButton::Left, |_, window, cx| {
                window.prevent_default();
                cx.stop_propagation();
            })
            .on_double_click(|_, _, cx| cx.stop_propagation());
        if !in_settings {
            controls = controls.child(self.sidebar_toggle(cx));
        }
        let controls = controls.child(file).child(edit).child(display).child(help);
        let theme = cx.theme().clone();
        let kit = theme.kit();
        let radii = window_corner_radii(window, cx);
        let search_layer = (!in_settings).then(|| {
            let search = h_flex()
                .id("workspace-search")
                .flex_none()
                .w(px(tokens::WINDOW_SEARCH_WIDTH))
                .h(px(tokens::WINDOW_SEARCH_HEIGHT))
                .px(px(tokens::SPACE_3))
                .gap(px(tokens::SPACE_2))
                .items_center()
                .rounded(px(tokens::RADIUS_PILL))
                .border_1()
                .border_color(theme.border)
                .bg(theme.background)
                .text_color(theme.kit().text_muted)
                .cursor_pointer()
                .occlude()
                .hover(|style| style.bg(theme.muted).text_color(theme.foreground))
                .on_mouse_down(MouseButton::Left, |_, window, cx| {
                    window.prevent_default();
                    cx.stop_propagation();
                })
                .on_double_click(|_, _, cx| cx.stop_propagation())
                .on_click(cx.listener(|this, _, window, cx| this.open_palette(window, cx)))
                .test_support()
                .child(Icon::new(IconName::Search).size(px(tokens::ICON_SIZE_SMALL)).text_color(theme.kit().text_muted))
                .child(div().flex_1().min_w_0().truncate().text_ui_small().child(t("toolbar-search")))
                .child(div().flex_none().text_caption().text_color(kit.text_faint).child("Ctrl+K"));
            // Center the search trigger against the full window width rather than the TitleBar inner track
            // shrunk by the window buttons. Leave the wrapper non-occluding so drag and button hits pass through.
            h_flex().absolute().inset_0().items_center().justify_center().child(search)
        });

        let row = div()
            .id("window-bar")
            .test_support()
            .relative()
            .w_full()
            .flex_none()
            .h(px(tokens::WINDOW_BAR_HEIGHT))
            .rounded_tl(radii.top_left)
            .rounded_tr(radii.top_right)
            .bg(theme.sidebar);
        if cfg!(target_os = "linux") && !matches!(window.window_decorations(), Decorations::Client { .. }) {
            let mut row = row.child(h_flex().size_full().items_center().px(px(tokens::SPACE_2)).child(controls));
            if let Some(search_layer) = search_layer {
                row = row.child(search_layer);
            }
            return row;
        }
        let mut row = row.child(
            TitleBar::new()
                .h(px(tokens::WINDOW_BAR_HEIGHT))
                .pl(px(tokens::SPACE_2))
                .border_b_0()
                .bg(theme.sidebar)
                .child(controls),
        );
        if let Some(search_layer) = search_layer {
            row = row.child(search_layer);
        }
        row
    }
}
