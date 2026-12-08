# GPUI 渲染 spike（K-051）

日期：2026-12-08。依赖 `gpui-kit =0.13.0`（`gpui-pre =0.3.16`）。窗口用下面的命令打开，不连 kithd：

```
KITH_SPIKE=1 cargo run -p kith-desktop --features gpui
```

`KITH_SPIKE_ROWS` 可改历史条数，默认 80，上限 5000。代码在 `crates/kith-desktop/src/ui/spike.rs`。

## 结论

继续用 GPUI Kit，不回退。聊天列表、Markdown、流式追加、系统文本框都能接到 0.13 的现成组件上，`cargo check -p kith-desktop --features gpui` 通过。还没在真窗口里用中文输入法打过字，这一项要打开上面的窗口亲手试。

## 四件事分别落到哪

| 验收项 | 用的组件 | 这次看到的情况 |
|---|---|---|
| 聊天列表 | `v_virtual_list` | 只构建可见行。每一行的高度要事先给出来 |
| Markdown | `TextView::markdown`，开了 `syntect` | 历史里每 5 条是带标题、列表和 Rust 代码块的 Markdown，其余是单行文本 |
| 流式输出 | `TextViewState::push_str` + `stream_fade(true)` | 窗口打开后按 90ms 一段往最后一条里追加，包含中文、列表和代码块 |
| 输入法 | `Textarea` / `TextareaState` | 底部输入框走 gpui-base 的输入状态。库里用 marked range 跟踪组字，并有 IME 光标几何的测试。这次没有在 macOS 上实际呼出中文输入法 |

## 限制

虚拟列表要求调用方提供每行像素高度。Markdown 的高度不固定，spike 里纯文本行估 36px、带标题的行估 168px、正在流式写的那条估 200px，超出的部分裁掉。正式界面要么先测高再交给列表，要么让行高跟着内容变。这是布局问题，不是要换掉 GPUI 的理由。

`open_window` 从 0.13 起返回 `Task`。丢掉这个任务会取消开窗，所以入口用 `detach_and_log_err`。

## 下一步

`K-052` 把这套视图抽到 `kith-ui`，桌面和浏览器共用。抽之前先用 `KITH_SPIKE=1` 看一遍：长列表滚动、流式 Markdown 的淡入、以及中文输入法的候选框是否跟光标对齐。
