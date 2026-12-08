//! K-051 rendering spike: a virtual chat list, Markdown, streamed text, and a system text field.
//!
//! Open with `KITH_SPIKE=1`. `KITH_SPIKE_ROWS` sets how many seeded messages to virtualize
//! (default 80). This screen does not talk to kithd.

use gpui_kit::component::input::{InputEvent, Textarea, TextareaState};
use gpui_kit::component::text::{TextView, TextViewState};
use gpui_kit::component::{ActiveTheme as _, VirtualListScrollHandle, v_flex, v_virtual_list};
use gpui_kit::*;
use std::rc::Rc;
use std::time::Duration;

const PLAIN_HEIGHT: f32 = 36.;
// Tall enough for the seeded sample: heading, paragraph, two bullets, and a fenced code block.
// 168px clipped the fence down to a gray strip with only the language label visible.
const MARKDOWN_HEIGHT: f32 = 320.;
const LIVE_HEIGHT: f32 = 320.;

const STREAM: &[&str] = &[
    "正在",
    "用 Markdown ",
    "往下写。\n\n",
    "- 流式",
    "追加\n",
    "- **不会**整段重画成替换\n\n",
    "```rust\nfn hi() {}\n```\n",
];

pub struct SpikeView {
    rows: Vec<SharedString>,
    row_sizes: Rc<Vec<Size<Pixels>>>,
    live: Entity<TextViewState>,
    composer: Entity<TextareaState>,
    scroll: VirtualListScrollHandle,
    _subs: Vec<Subscription>,
    _stream: Task<()>,
}

impl SpikeView {
    pub fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        let count = std::env::var("KITH_SPIKE_ROWS").ok().and_then(|v| v.parse().ok()).unwrap_or(80).clamp(1, 5_000);
        let rows = seed_rows(count);
        let row_sizes = Rc::new(row_sizes_for(&rows));
        let live = cx.new(|cx| TextViewState::markdown("准备流式输出…", cx));
        let composer = cx.new(|cx| {
            TextareaState::new(window, cx).auto_grow(1, 4).placeholder("输入中文后按 Enter。这是系统输入法路径。")
        });
        let enter = cx.subscribe_in(&composer, window, |this, _, event: &InputEvent, window, cx| {
            if let InputEvent::PressEnter { secondary: false, .. } = event {
                this.commit_composer(window, cx);
            }
        });
        let stream = cx.spawn(async move |this, cx| {
            for chunk in STREAM {
                cx.background_executor().timer(Duration::from_millis(90)).await;
                let _ = this.update(cx, |view, cx| {
                    view.live.update(cx, |state, cx| state.push_str(chunk, cx));
                    view.scroll.scroll_to_bottom();
                    cx.notify();
                });
            }
        });
        Self {
            rows,
            row_sizes,
            live,
            composer,
            scroll: VirtualListScrollHandle::new(),
            _subs: vec![enter],
            _stream: stream,
        }
    }

    fn commit_composer(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let text = self.composer.read(cx).value();
        let trimmed = text.trim();
        if trimmed.is_empty() {
            return;
        }
        self.rows.push(trimmed.to_string().into());
        self.row_sizes = Rc::new(row_sizes_for(&self.rows));
        self.composer.update(cx, |state, cx| state.set_value("", window, cx));
        self.scroll.scroll_to_bottom();
        cx.notify();
    }
}

impl Render for SpikeView {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let view = cx.entity().clone();
        let row_count = self.rows.len();
        v_flex()
            .size_full()
            .bg(cx.theme().background)
            .child(
                div()
                    .h(px(40.))
                    .flex_none()
                    .px_4()
                    .flex()
                    .items_center()
                    .text_sm()
                    .child(format!("K-051 spike · {row_count} 条历史 + 1 条流式 Markdown")),
            )
            .child(
                div().flex_1().min_h_0().child(
                    v_virtual_list(view, "spike-chat", self.row_sizes.clone(), |this, range, _, _cx| {
                        let live = this.live.clone();
                        let rows: Vec<(usize, Pixels, Option<SharedString>)> = range
                            .map(|ix| {
                                let height = this.row_sizes.get(ix).map(|s| s.height).unwrap_or(px(PLAIN_HEIGHT));
                                let text = this.rows.get(ix).cloned();
                                (ix, height, text)
                            })
                            .collect();
                        rows.into_iter()
                            .map(|(ix, height, text)| {
                                let body = match text {
                                    Some(text) => TextView::markdown(SharedString::from(format!("row-{ix}")), text),
                                    None => TextView::new(&live).stream_fade(true),
                                };
                                div()
                                    .id(SharedString::from(format!("spike-row-{ix}")))
                                    .w_full()
                                    .h(height)
                                    .overflow_hidden()
                                    .px_4()
                                    .py_1()
                                    .child(body)
                            })
                            .collect::<Vec<_>>()
                    })
                    .size_full()
                    .track_scroll(&self.scroll),
                ),
            )
            .child(
                div()
                    .flex_none()
                    .border_t_1()
                    .border_color(cx.theme().border)
                    .p_3()
                    .child(Textarea::new(&self.composer).w_full()),
            )
    }
}

fn seed_rows(count: usize) -> Vec<SharedString> {
    const SAMPLE: &str = "\
## 列表里的 Markdown

一段**加粗**、`行内代码`，以及中文。

- 虚拟列表只画可见行
- 这一行比纯文本高

```rust
fn spike() {}
```
";
    (0..count)
        .map(|i| {
            if i % 5 == 0 {
                SharedString::from(format!("{SAMPLE}\n序号 {i}"))
            } else {
                SharedString::from(format!("消息 {i}：普通一行，用来把列表撑长。"))
            }
        })
        .collect()
}

fn row_sizes_for(rows: &[SharedString]) -> Vec<Size<Pixels>> {
    let mut sizes: Vec<_> = rows
        .iter()
        .map(|row| {
            let height = if row.contains("## ") { px(MARKDOWN_HEIGHT) } else { px(PLAIN_HEIGHT) };
            size(px(800.), height)
        })
        .collect();
    sizes.push(size(px(800.), px(LIVE_HEIGHT)));
    sizes
}
