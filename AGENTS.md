# Kith 开发指南（AGENTS.md）

> - 给任何开发的人或工具：先读完本文件，再看 [`docs/TASKS.md`](docs/TASKS.md) 了解待办任务。
> - 注意：运行任何构建、测试、lint 以及提交和推送的规则见 `AGENTS.local.md`（未纳入版本控制）。

## 1. 项目简介

Kith 是一个**以编程为核心**的个人 agent，扩展能力通过默认关闭的可选插件按需加载。纯 Rust + GPUI Kit，不用 Node，不用 Python；core 作为独立服务 `kithd`，命令行是 `kith`，客户端有桌面端和 Web（GPUI WASM / PWA）。数据模型是 owner → 会话（项目可选），记忆分全局和项目两层。

产品定位与整体架构见 [`docs/architecture.md`](docs/architecture.md)，数据模型与存储见 [`docs/data-model.md`](docs/data-model.md)。

## 2. Crate 地图

这是 crate 地图的唯一一份；其他文档只链接到这里。

| crate             | 作用                                                                                                                                                                        |
| ----------------- | --------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| `kith-protocol`   | 线上数据类型：ID、`Message`、`AgentEvent`、`ClientCommand`、权限类型、记忆类型、owner 配置、locale、沙箱偏好。**必须保持 wasm 可编**                                        |
| `kith-sandbox`    | OS 沙箱策略和状态。macOS Seatbelt、Linux Landlock + seccomp / bubblewrap、Windows restricted token。不进 wasm。本 crate 允许 `unsafe`，工作区其余 crate 仍禁止              |
| `kith-tools`      | `Tool` trait、`ToolRegistry`、内置工具 read / write / edit / glob / grep / shell / shell_job / web_fetch / web_search / todo / ask_user 等                                  |
| `kith-plugin-api` | 插件契约：manifest、`Plugin`、`Hook`、`MemoryProvider`、`HostApi`                                                                                                           |
| `kith-core`       | `Agent` 主循环、`Provider` trait + OpenAI-compatible / OpenAI Responses / DeepSeek / Anthropic / 聚合 provider / `FakeProvider`、重试和预算、权限引擎、压缩、subagent、审计 |
| `kith-paths`      | 用户目录、平台应用数据目录、凭据与运行文件路径、不弹控制台窗口地启动子进程，只依赖标准库                                                                                    |
| `kith-store`      | SQLite 迁移、仓库层、项目和记忆文件布局                                                                                                                                     |
| `kith-i18n`       | Fluent 资源（en + zh-CN）、locale 解析与回退、系统提示词本地化。wasm 可编                                                                                                   |
| `kith-client`     | 前端共用的 `Transport` trait 和 `Endpoint`。wasm 可编                                                                                                                       |
| `kith-ui`         | 桌面和浏览器共用的 GPUI 视图；`gpui` feature 默认关闭，打开后连 kithd                                                                                                       |
| `kithd`           | 守护进程（axum，HTTP + SSE）：会话管理、事件流与断线续传、审批、插件宿主、token 与 Cookie 鉴权、Web 静态托管                                                                |
| `kith`            | CLI，子命令见 [`docs/reference.md`](docs/reference.md) §3                                                                                                                   |
| `kith-web`        | GPUI WASM 浏览器入口，复用 `kith-ui`                                                                                                                                        |
| `kith-desktop`    | 桌面窗口入口。视图在 `kith-ui`；真 UI 在 `gpui` feature 后面，默认关闭                                                                                                      |

依赖方向以各 crate 的 `Cargo.toml` 为准，依赖图见 [`docs/architecture.md`](docs/architecture.md) §3；`kith-protocol` 在最底层。新增 crate 前先看那一节。

## 3. 构建与测试

工具链固定为 Rust 1.100.1（`rust-toolchain.toml`），命令统一走 [just](https://github.com/casey/just)，在仓库根目录跑 `just` 列出全部命令。

| 命令                              | 作用                                                                                                                                                                                           |
| --------------------------------- | ---------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| `just fmt`                        | 格式化（`cargo fmt --all` + `oxfmt`，配置见 `rustfmt.toml`、`.oxfmtrc.json`）                                                                                                                  |
| `just fmt-check`                  | 只检查格式（Rust + `oxfmt`）                                                                                                                                                                   |
| `just lint`                       | clippy（默认特征），警告当错误                                                                                                                                                                 |
| `just lint-desktop`               | clippy（`kith-ui --features ui-tests` 与 `kith-desktop --features gpui`），警告当错误                                                                                                          |
| `just lint-wasm`                  | clippy（wasm32 crate），警告当错误                                                                                                                                                             |
| `just test [过滤词]`              | 跑全部测试，例如 `just test retry`                                                                                                                                                             |
| `just test-ui [过滤词]`           | 跑 GPUI 无头界面测试（`kith-ui --features ui-tests`），例如 `just test-ui approval`                                                                                                            |
| `just check`                      | 快速类型检查（不含桌面 UI）                                                                                                                                                                    |
| `just check-desktop`              | 检查桌面端，开 `gpui` feature                                                                                                                                                                  |
| `just check-wasm`                 | 检查能编成 wasm32 的 crate                                                                                                                                                                     |
| `just kithd` / `just kith <参数>` | 运行服务 / CLI                                                                                                                                                                                 |
| `just service <参数>`             | 管理 `kithd` 后台服务（等同 `kith service <参数>`）                                                                                                                                            |
| `just desktop`                    | 启动桌面端（`gpui` feature，连本机 kithd）                                                                                                                                                     |
| `just web-build`                  | release 构建、wasm-opt 优化并预压缩浏览器资源，输出到 `crates/kith-web/www/pkg`，步骤见 `docs/web.md`                                                                                          |
| `just web-precompress`            | 为已有的 `crates/kith-web/www/pkg` 资源生成 `.br` / `.gz` 预压缩文件                                                                                                                           |
| `just web-dev`                    | 构建 debug 浏览器资源并前台启动 `kithd`                                                                                                                                                        |
| `just dist [平台]`                | 本地构建并打包当前平台发行包到 `dist/`，或指定 `macos-arm64` / `macos-x86_64` / `linux-x86_64` / `windows-x86_64`；另有 `just dist-<平台>` 快捷命令，`just verify-dist` 校验 `dist/SHA256SUMS` |
| `just web-spike-build`            | debug 构建同一份浏览器资源（并清理旧的 `.br` / `.gz` 预压缩文件）                                                                                                                              |
| `just ci`                         | 提交前全套检查 = fmt-check + lint + lint-desktop + lint-wasm + build-kithd + test + test-ui                                                                                                    |

- **`just ci` 必须通过才能提交。**
- 桌面端要开 `gpui` feature（`cargo check -p kith-desktop --features gpui`）；Linux 还需要图形系统库，清单见 [`README.md`](README.md)。
- 测试默认离线：用 `FakeProvider` 和 `crates/kith-core/tests/fixtures/` 里的 SSE 样本覆盖主循环各分支，不需要 API key；退避测试使用可控时钟，不真的 sleep。开发时可录制真实流量（过滤掉 key）做成回放样本供 CI 离线回放，并用小型真实任务评测（`eval_deepseek`）验证实际效果。

### 代码约定

- **Rust 版本与语法**：统一使用 **Rust 1.100.1** 与 **Edition 2024**（`rust-toolchain.toml` 与 `Cargo.toml` 的 `rust-version` 保持同步，所有 crate 继承 `edition.workspace = true` 和 `rust-version.workspace = true`）。优先使用现代 Rust 语法与标准库 API（如 `let ... else`、let-chains `if let ... && ...`、`std::sync::LazyLock`、内联格式化 `format!("{x}")`、局部压制优先用 `#[expect(..., reason = "...")]` 而非 `#[allow(...)]`）；`Cargo.toml` 通过 `clippy::manual_let_else`、`clippy::uninlined_format_args`、`clippy::explicit_iter_loop` 等 lint 自动检查。
- **模块布局**：禁止 `mod.rs`（`clippy::mod_module_files = "deny"`），有子模块的模块统一用 `foo.rs` + `foo/`。
- **安全性与错误处理**：除 `kith-sandbox` 外禁止 `unsafe`（工作区 `unsafe_code = "forbid"`，`kith-sandbox` 在自己的 `Cargo.toml` 里放开）；生产代码禁止 `unwrap()` / `expect()`（`clippy::unwrap_used`、`clippy::expect_used` 均为 `deny`，单元测试由 `clippy.toml` 放行，集成测试 `tests/*.rs` 辅助函数按需在文件顶加 `#![allow(clippy::unwrap_used, clippy::expect_used)]`）。
- **格式与语言**：Rust 按 `rustfmt.toml`（行宽 120）格式化，非 Rust 文件按 `.oxfmtrc.json` 用 `oxfmt` 格式化；代码注释用英文；文档用中文，标识符和 crate 名保持英文。
- **预发布数据**：alpha 与 beta（例如 `v0.1.0-alpha.1`、`v0.1.0-beta.2`）不为配置、数据库或其他落盘数据做迁移或向后兼容。代码保持干净：原地改 `crates/kith-store/migrations/0001_init.sql` 和配置形状，不加兼容层，也不回退读取旧字段。首个正式发布版（非 alpha/beta）之前可原地改，发布后只追加迁移。保留启动 schema 检查：数据库和当前 schema 不一致时 `kithd` 拒绝启动。

#### 界面圆角

- 按[圆角规范](docs/design.md#shapes)选用 `crates/kith-ui/src/theme/tokens.rs` 中的角色常量：`BADGE_RADIUS`、`CONTROL_RADIUS`、`CARD_RADIUS`、`COMPOSER_RADIUS`、`COMPOSER_SHELL_RADIUS`、`RADIUS_PILL`。窗口外框和主工作区左上角分别用同为 12px 的 `WINDOW_RADIUS`、`WORKSPACE_RADIUS`。同类控件在主界面和设置页共用样式，避免在视图中直接写圆角数值，也不要为同一数值新增别名。
- 修改 GPUI Kit 的默认圆角时，同步更新浅色和深色主题及主题测试。

#### 界面图标

- 功能图标优先使用 GPUI Kit 内置的 Lucide 图标。
- 图标按钮用 `.icon()` 设置图标，避免用 `.child()` 拼出图标，以便组件按图标按钮计算尺寸和内边距。
- 图标和按钮的选中颜色跟随当前主题，不硬编码色值。
- 应用、工作区和模型服务商的品牌标识使用独立 SVG。
- 状态圆点、分隔符等基础图形可以自绘。

## 4. 文档地图

每类事实只在一份文档维护，其他文档只链接，不重复抄写。

| 文件                   | 职责                                                                                                 |
| ---------------------- | ---------------------------------------------------------------------------------------------------- |
| `README.md`            | 英文项目入口、安装、从源码运行、远程连接                                                             |
| `README.zh-CN.md`      | 与 `README.md` 同步维护的简体中文版本                                                                |
| `AGENTS.md`            | 本文件：crate 地图、构建与测试、代码约定、文档地图、开发流程、提交规范、文档维护规则                 |
| `docs/architecture.md` | 产品定位与整体架构：进程拓扑、主循环、subagent、压缩、权限、工具、插件、provider、记忆、客户端、安全 |
| `docs/data-model.md`   | 数据模型、目录布局、SQLite 表结构、配置文件与界面偏好                                                |
| `docs/design.md`       | 桌面端与 Web 端界面设计规范、主题 token 与布局尺寸                                                   |
| `docs/auth.md`         | 全部鉴权机制：daemon token、设备令牌、owner 口令、浏览器 Cookie、一次性登录码与管理权限边界          |
| `docs/sandbox.md`      | OS 沙箱：三平台后端机制、路径/Git/网络边界、插件与 MCP 沙箱、Windows 加固细节                        |
| `docs/reference.md`    | HTTP API、`kithd` 启动参数、`kith` 命令行与环境变量一览                                              |
| `docs/usage.md`        | 桌面端与 Web 端日常操作手册                                                                          |
| `docs/web.md`          | Web 客户端部署（TLS / 反代 / Tailscale）、本地构建、CORS、PWA 与移动端布局                           |
| `docs/packaging.md`    | 本地构建发行包、安装包验收、Beta 准入、冒烟测试、校验产物与常见问题                                  |
| `packaging/VERIFY.md`  | 发行包校验步骤（Linux / macOS / Windows）                                                            |
| `docs/TASKS.md`        | 仅列未完成任务（按执行顺序）                                                                         |
| `CHANGELOG.md`         | 版本变更记录（中英双语），改动记在 `## [Unreleased]`                                                 |

## 5. 开发流程

1. 查看 [`docs/TASKS.md`](docs/TASKS.md)，按顺序选一个 `todo` 任务，开始时把状态改为 `doing`。
2. 动手前阅读对应功能文档（`architecture.md`、`data-model.md`、`design.md`、`auth.md`、`sandbox.md` 等）。标「待定」的任务先确认范围，改 `kith-core` 核心行为前先对齐设计。
3. 编写实现与测试；本地验证和提交流程遵循 `AGENTS.local.md`。
4. 开发中发现的新任务写进 `docs/TASKS.md`，使用文首记录的下一个可用编号并递增该编号。

## 6. 提交规范

- 提交信息用英文，格式是 conventional commits：`type(scope): subject`。type 常用 `feat`、`fix`、`docs`、`chore`、`refactor`、`test`、`style`；scope 用 crate 名去掉 `kith-` 前缀，例如 `core`、`store`、`desktop`、`i18n`，文档用 `docs(architecture)`、`docs(tasks)` 等。
- subject 用祈使句，不超过约 72 个字符；需要时在正文里写原因。
- 一个提交只做一件事，提交前跑 `just ci`。
- 合并到 `main` 时保持线性历史（快进）。

## 7. 文档维护规则

1. **代码与文档同步**：改代码时在同一个 PR 里更新受影响的文档和 `CHANGELOG.md` 的 `## [Unreleased]`（英文和简体中文都写，alpha 与 beta 同样记录；首个正式发布版发出时这份文件从该版本重新开始，预发布条目删除）。
2. **一处维护**：每类事实只放在 §4 文档地图指定的唯一文档里，其他文档通过相对链接引用，不重复复制。
3. **只写现状**：功能文档只描述 Kith 当前的行为与边界。不写历史变更日志、不写「已取消」「决定不做」「此前」「转向」等历史措辞，不放任务编号（`K-xxx`）或日期标签；需要回看历史时查 git 记录。
4. **任务只留未完成**：任务完成后或决定放弃时，直接从 `docs/TASKS.md` 删除对应行，不建归档文件，不维护进度日志。新任务编号取文档顶部记录的下一个可用编号（`max + 1`）并递增。
5. **PR 说明里写一行文档更新**：PR 描述里用一行写明更新了哪些文档，或者说明为什么不需要更新。
