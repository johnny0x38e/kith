# GPUI 渲染 spike（K-051）

日期：2026-12-08。依赖 `gpui-kit =0.13.0`（`gpui-pre =0.3.16`）。窗口用下面的命令打开，不连 kithd：

```
KITH_SPIKE=1 cargo run -p kith-desktop --features gpui
```

`KITH_SPIKE_ROWS` 可改历史条数，默认 80，上限 5000。代码在 `crates/kith-ui/src/spike.rs`。桌面窗口入口仍是 `kith-desktop`。

## 结论

继续用 GPUI Kit，不回退。2026-12-08 在 macOS 上打开过窗口：标题、列表和中文都能画出来；在输入框打「哈哈」「这是我输入的内容」后按 Enter，会变成新的一行。流式那条能从「准备流式输出…」接着往下写。代码块当时被 168px 的行高切成一条灰带，只剩右边的 `rust`。行高已改成 320px，需要再开一次窗口确认代码块完整。

## 四件事分别落到哪

| 验收项 | 用的组件 | 这次看到的情况 |
|---|---|---|
| 聊天列表 | `v_virtual_list` | 只构建可见行。每一行的高度要事先给出来 |
| Markdown | `TextView::markdown`，开了 `syntect` | 历史里每 5 条是带标题、列表和 Rust 代码块的 Markdown，其余是单行文本 |
| 流式输出 | `TextViewState::push_str` + `stream_fade(true)` | 窗口打开后按 90ms 一段往最后一条里追加，包含中文、列表和代码块 |
| 输入法 | `Textarea` / `TextareaState` | 真窗口里提交过中文（「哈哈」「这是我输入的内容」）和英文（「heihei」），Enter 后进入列表。候选框是否贴着光标，这张截图里没有展开，还要再看一次组字过程 |

## 限制

虚拟列表要求调用方提供每行像素高度。Markdown 的高度不固定。第一次开窗口时，带标题的行估 168px、流式那条估 200px，代码块被裁成一条灰带，只剩语言名 `rust`。现改为 320px。正式界面要么先测高再交给列表，要么让行高跟着内容变。这是布局问题，不是要换掉 GPUI 的理由。

`open_window` 从 0.13 起返回 `Task`。丢掉这个任务会取消开窗，所以入口用 `detach_and_log_err`。

## 下一步

`K-052` 把这套视图抽到 `kith-ui`，桌面和浏览器共用。抽之前先用 `KITH_SPIKE=1` 看一遍：长列表滚动、流式 Markdown 的淡入、以及中文输入法的候选框是否跟光标对齐。
