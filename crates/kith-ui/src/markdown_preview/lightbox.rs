use super::mermaid::Diagram;
use crate::i18n::t;
use crate::theme::{KithTextStyle as _, KithTheme as _, tokens};
use crate::tooltip::CaptionTooltipExt as _;
use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::scroll::Scrollbar;
use gpui_kit::component::{ActiveTheme as _, Icon, Sizable as _, WindowExt as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use std::sync::Arc;
use std::time::Duration;

const MIN_ZOOM: f32 = 0.25;
const MAX_ZOOM: f32 = 4.0;
const FIT_MAX_ZOOM: f32 = 1.5;
const ZOOM_STEP: f32 = 1.25;
const HEADER_HEIGHT: f32 = 44.;
const CANVAS_PAD: f32 = tokens::SPACE_6;

struct MermaidLightbox {
    diagram: Arc<Diagram>,
    zoom: f32,
    scroll: ScrollHandle,
    drag_start: Option<(Point<Pixels>, Point<Pixels>)>,
    copied: bool,
    focus_handle: FocusHandle,
    canvas_size: (f32, f32),
}

impl MermaidLightbox {
    fn fit_zoom(canvas_size: (f32, f32), graphic_size: (f32, f32)) -> f32 {
        let avail_w = (canvas_size.0 - CANVAS_PAD * 2.).max(1.);
        let avail_h = (canvas_size.1 - CANVAS_PAD * 2.).max(1.);
        let scale = (avail_w / graphic_size.0.max(1.)).min(avail_h / graphic_size.1.max(1.));
        scale.clamp(MIN_ZOOM, FIT_MAX_ZOOM)
    }

    fn set_zoom(&mut self, zoom: f32, cx: &mut Context<Self>) {
        self.zoom = zoom.clamp(MIN_ZOOM, MAX_ZOOM);
        cx.notify();
    }

    fn zoom_in(&mut self, cx: &mut Context<Self>) {
        self.set_zoom(self.zoom * ZOOM_STEP, cx);
    }

    fn zoom_out(&mut self, cx: &mut Context<Self>) {
        self.set_zoom(self.zoom / ZOOM_STEP, cx);
    }

    fn fit(&mut self, cx: &mut Context<Self>) {
        if let Some(graphic) = self.diagram.resolve(cx) {
            let scale = cx.theme().kit().ui_scale;
            self.zoom = Self::fit_zoom(self.canvas_size, (graphic.width * scale, graphic.height * scale));
            self.scroll.set_offset(point(px(0.), px(0.)));
            cx.notify();
        }
    }

    fn reset_actual(&mut self, cx: &mut Context<Self>) {
        self.zoom = 1.0;
        self.scroll.set_offset(point(px(0.), px(0.)));
        cx.notify();
    }

    fn copy_source(&mut self, cx: &mut Context<Self>) {
        if self.copied {
            return;
        }
        cx.write_to_clipboard(ClipboardItem::new_string(self.diagram.source().to_owned()));
        self.copied = true;
        cx.notify();
        cx.spawn(async move |this, cx| {
            cx.background_executor().timer(Duration::from_secs(2)).await;
            let _ = this.update(cx, |view, cx| {
                view.copied = false;
                cx.notify();
            });
        })
        .detach();
    }
}

impl Render for MermaidLightbox {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.theme();
        let kit = theme.kit();
        let scale = kit.ui_scale;
        let graphic = self.diagram.resolve(cx);
        let zoom_pct = format!("{}%", (self.zoom * 100.).round() as u32);
        let copy_icon = if self.copied { IconName::Check } else { IconName::Copy };
        let copy_tip = if self.copied { t("mermaid-copied") } else { t("mermaid-copy-source") };

        let header = h_flex()
            .flex_none()
            .w_full()
            .h(px(HEADER_HEIGHT))
            .px(px(tokens::SPACE_4))
            .items_center()
            .justify_between()
            .border_b_1()
            .border_color(kit.border_muted)
            .child(
                h_flex()
                    .items_center()
                    .gap(px(tokens::SPACE_2))
                    .child(div().text_ui_medium().text_color(theme.foreground).child("Mermaid"))
                    .child(div().text_caption().text_color(kit.text_muted).child(zoom_pct)),
            )
            .child(
                h_flex()
                    .items_center()
                    .gap(px(tokens::SPACE_1))
                    .child(
                        Button::new("mermaid-lightbox-zoom-out")
                            .ghost()
                            .small()
                            .icon(Icon::new(IconName::Minus).size(px(tokens::ICON_SIZE_SMALL)))
                            .accessibility_label(t("mermaid-zoom-out"))
                            .caption_tooltip(t("mermaid-zoom-out"))
                            .on_click(cx.listener(|this, _, _, cx| this.zoom_out(cx))),
                    )
                    .child(
                        Button::new("mermaid-lightbox-zoom-in")
                            .ghost()
                            .small()
                            .icon(Icon::new(IconName::Plus).size(px(tokens::ICON_SIZE_SMALL)))
                            .accessibility_label(t("mermaid-zoom-in"))
                            .caption_tooltip(t("mermaid-zoom-in"))
                            .on_click(cx.listener(|this, _, _, cx| this.zoom_in(cx))),
                    )
                    .child(
                        Button::new("mermaid-lightbox-fit")
                            .ghost()
                            .small()
                            .icon(Icon::new(IconName::Minimize2).size(px(tokens::ICON_SIZE_SMALL)))
                            .accessibility_label(t("mermaid-zoom-fit"))
                            .caption_tooltip(t("mermaid-zoom-fit"))
                            .on_click(cx.listener(|this, _, _, cx| this.fit(cx))),
                    )
                    .child(
                        Button::new("mermaid-lightbox-reset")
                            .ghost()
                            .small()
                            .icon(Icon::new(IconName::RotateCcw).size(px(tokens::ICON_SIZE_SMALL)))
                            .accessibility_label(t("mermaid-zoom-reset"))
                            .caption_tooltip(t("mermaid-zoom-reset"))
                            .on_click(cx.listener(|this, _, _, cx| this.reset_actual(cx))),
                    )
                    .child(
                        Button::new("mermaid-lightbox-copy")
                            .ghost()
                            .small()
                            .icon(Icon::new(copy_icon).size(px(tokens::ICON_SIZE_SMALL)))
                            .accessibility_label(copy_tip.clone())
                            .caption_tooltip(copy_tip)
                            .on_click(cx.listener(|this, _, _, cx| this.copy_source(cx))),
                    )
                    .child(
                        Button::new("mermaid-lightbox-close")
                            .ghost()
                            .small()
                            .icon(Icon::new(IconName::Close).size(px(tokens::ICON_SIZE_SMALL)))
                            .accessibility_label(t("mermaid-close"))
                            .caption_tooltip(t("mermaid-close"))
                            .on_click(|_, window, cx| window.close_dialog(cx)),
                    ),
            );

        let canvas_body = match graphic {
            Some(graphic) => {
                let scaled_w = graphic.width * scale * self.zoom;
                let scaled_h = graphic.height * scale * self.zoom;
                let frame = div()
                    .w(px(scaled_w))
                    .h(px(scaled_h))
                    .flex_none()
                    .when_some(graphic.image_for(self.zoom, cx), |el, image| el.child(img(image).size_full()));
                let dragging = self.drag_start.is_some();
                div()
                    .flex_1()
                    .min_h_0()
                    .min_w_0()
                    .relative()
                    .overflow_hidden()
                    .bg(kit.layer_01)
                    .child(
                        div()
                            .id("mermaid-lightbox-viewport")
                            .size_full()
                            .overflow_scroll()
                            .track_scroll(&self.scroll)
                            .when(dragging, |el| el.cursor_grabbing())
                            .when(!dragging, |el| el.cursor_grab())
                            .on_mouse_down(
                                MouseButton::Left,
                                cx.listener(|this, event: &MouseDownEvent, _, cx| {
                                    this.drag_start = Some((event.position, this.scroll.offset()));
                                    cx.notify();
                                }),
                            )
                            .on_mouse_move(cx.listener(|this, event: &MouseMoveEvent, _, cx| {
                                if let Some((origin, start_offset)) = this.drag_start {
                                    let dx = event.position.x - origin.x;
                                    let dy = event.position.y - origin.y;
                                    this.scroll.set_offset(point(start_offset.x + dx, start_offset.y + dy));
                                    cx.notify();
                                }
                            }))
                            .on_mouse_up(
                                MouseButton::Left,
                                cx.listener(|this, _: &MouseUpEvent, _, cx| {
                                    if this.drag_start.take().is_some() {
                                        cx.notify();
                                    }
                                }),
                            )
                            .on_mouse_up_out(
                                MouseButton::Left,
                                cx.listener(|this, _: &MouseUpEvent, _, cx| {
                                    if this.drag_start.take().is_some() {
                                        cx.notify();
                                    }
                                }),
                            )
                            .on_scroll(cx.listener(|this, event: &ScrollEvent, _, cx| {
                                if event.modifiers.platform || event.modifiers.control {
                                    let delta_y = f32::from(event.delta.pixel_delta(px(24.)).y);
                                    if delta_y.abs() > 0.01 {
                                        let factor = (1.0 + delta_y * 0.0025).clamp(0.75, 1.35);
                                        this.set_zoom(this.zoom * factor, cx);
                                    }
                                    cx.stop_propagation();
                                }
                            }))
                            .child(
                                div()
                                    .min_w_full()
                                    .min_h_full()
                                    .w(px(scaled_w + CANVAS_PAD * 2.))
                                    .h(px(scaled_h + CANVAS_PAD * 2.))
                                    .p(px(CANVAS_PAD))
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .child(frame),
                            ),
                    )
                    .child(div().absolute().inset_0().child(Scrollbar::horizontal(&self.scroll)))
                    .child(div().absolute().inset_0().child(Scrollbar::vertical(&self.scroll)))
                    .into_any_element()
            }
            None => div()
                .id("mermaid-lightbox-fallback")
                .flex_1()
                .min_h_0()
                .w_full()
                .p(px(tokens::SPACE_4))
                .overflow_scroll()
                .child(div().text_code(theme).child(self.diagram.source().to_owned()))
                .into_any_element(),
        };

        v_flex()
            .id("mermaid-lightbox")
            .size_full()
            .track_focus(&self.focus_handle)
            .on_key_down(cx.listener(|this, event: &KeyDownEvent, _, cx| match event.keystroke.key.as_str() {
                "+" | "=" => {
                    this.zoom_in(cx);
                    cx.stop_propagation();
                }
                "-" => {
                    this.zoom_out(cx);
                    cx.stop_propagation();
                }
                "0" => {
                    this.reset_actual(cx);
                    cx.stop_propagation();
                }
                _ => {}
            }))
            .child(header)
            .child(canvas_body)
    }
}

pub(super) fn open(diagram: Arc<Diagram>, window: &mut Window, cx: &mut App) {
    let viewport = window.viewport_size();
    let width = (f32::from(viewport.width) * 0.9).clamp(480., 1440.);
    let height = (f32::from(viewport.height) * 0.88).clamp(360., 960.);
    let canvas_size = (width, (height - HEADER_HEIGHT).max(1.));
    let initial_zoom = diagram.resolve(cx).map_or(1.0, |graphic| {
        let scale = cx.theme().kit().ui_scale;
        MermaidLightbox::fit_zoom(canvas_size, (graphic.width * scale, graphic.height * scale))
    });
    let focus_handle = cx.focus_handle();
    let view = cx.new(|_| MermaidLightbox {
        diagram,
        zoom: initial_zoom,
        scroll: ScrollHandle::new(),
        drag_start: None,
        copied: false,
        focus_handle: focus_handle.clone(),
        canvas_size,
    });
    let dialog_view = view.clone();
    window.open_dialog(cx, move |dialog, _, cx| {
        dialog
            .w(px(width))
            .h(px(height))
            .rounded(px(tokens::CARD_RADIUS))
            .bg(cx.theme().background)
            .p_0()
            .overflow_hidden()
            .close_button(false)
            .child(dialog_view.clone())
    });
    focus_handle.focus(window, cx);
}
