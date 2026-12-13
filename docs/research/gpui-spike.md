# GPUI 渲染 spike（K-051）

> 状态：K-051 的结论已采纳，视图已抽到 `kith-ui`（K-052）。结论去向：[architecture §14](../architecture.md#14-客户端与-gpui-kit)。

日期：2026-12-08。依赖 `gpui-kit =0.13.0`（`gpui-pre =0.3.16`）。窗口用下面的命令打开，不连 kithd：

```
KITH_SPIKE=1 cargo run -p kith-desktop --features gpui
```

`KITH_SPIKE_ROWS` 可改历史条数，默认 80，上限 5000。代码在 `crates/kith-ui/src/spike.rs`。桌面窗口入口仍是 `kith-desktop`。

## 结论

继续用 GPUI Kit，不回退。2026-12-08 在 macOS 上打开过窗口：标题、列表和中文都能画出来；在输入框打「哈哈」「这是我输入的内容」后按 Enter，会变成新的一行。流式那条能从「准备流式输出…」接着往下写。代码块当时被 168px 的行高切成一条灰带，只剩右边的 `rust`，行高随后改成 320px。

## 四件事分别落到哪

| 验收项   | 用的组件                                        | 这次看到的情况                                                                                                                                         |
| -------- | ----------------------------------------------- | ------------------------------------------------------------------------------------------------------------------------------------------------------ |
| 聊天列表 | `v_virtual_list`                                | 只构建可见行。每一行的高度要事先给出来                                                                                                                 |
| Markdown | `TextView::markdown`，开了 `syntect`            | 历史里每 5 条是带标题、列表和 Rust 代码块的 Markdown，其余是单行文本                                                                                   |
| 流式输出 | `TextViewState::push_str` + `stream_fade(true)` | 窗口打开后按 90ms 一段往最后一条里追加，包含中文、列表和代码块                                                                                         |
| 输入法   | `Textarea` / `TextareaState`                    | 真窗口里提交过中文（「哈哈」「这是我输入的内容」）和英文（「heihei」），Enter 后进入列表。候选框是否贴着光标，这张截图里没有展开，还要再看一次组字过程 |

## 限制

虚拟列表要求调用方提供每行像素高度。Markdown 的高度不固定。第一次开窗口时，带标题的行估 168px、流式那条估 200px，代码块被裁成一条灰带，只剩语言名 `rust`。现改为 320px。正式界面要么先测高再交给列表，要么让行高跟着内容变。这是布局问题，不是要换掉 GPUI 的理由。

`open_window` 从 0.13 起返回 `Task`。丢掉这个任务会取消开窗，所以入口用 `detach_and_log_err`。

## 后续

K-052 已把这套视图抽到 `kith-ui`，桌面和浏览器共用。`KITH_SPIKE=1` 仍可打开这个 spike，用来对照长列表滚动、流式 Markdown 的淡入和中文输入法候选框是否跟光标对齐。

## 骨架验证记录（2026-12-06）

以下是 `kith-desktop` 刚建好时在开发机上做的验证，原先写在 architecture 里：

- 工具链：rustup 装 stable 1.100.1，`rust-toolchain.toml` 固定该版本，含 clippy、rustfmt 和 `wasm32-unknown-unknown`。
- `cargo check -p kith-desktop --features gpui` 通过（Debian 13，首次 42 秒；`cargo build` 约 1 分 07 秒，debug 二进制约 770 MB）。
- 在独立的 Xvfb 上用 lavapipe（软件 Vulkan）启动，窗口正常渲染（标签「Kith」和按钮「Connect to kithd」）。
- Linux 需要的系统包清单见仓库 [`README.md`](../../README.md)，以 CI 里安装的为准；是否全部必需没有逐个剔除验证。
- `gpui` feature 默认关闭，保证 `cargo check --workspace` 不依赖图形库。
- WASM 探针：scratch crate 依赖 `gpui-kit = { default-features = false, features = ["gpui-pre","component","assets"] }`，`cargo check --target wasm32-unknown-unknown` 在 stable 1.100.1 上通过，渲染经 `gpui-pre-wgpu` / `gpui-pre-web`（wgpu）。`kith-protocol`、`kith-client` 的 wasm32 check 也通过。
