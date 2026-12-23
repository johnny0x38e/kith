# Kith 开发指南（AGENTS.md）

> - 给任何开发的人或工具：先读完本文件，再看 `docs/plan/PROGRESS.md` 顶部的「当前状态」和最新一条日志，就能接上进度。
> - 注意：运行任何构建、测试、lint 以及提交和推送的规则见 `AGENTS.local.md`（未纳入版本控制）。

## 1. 项目简介

Kith 是一个**以编程为核心**的 agent，办公通过可开关的插件兼顾。纯 Rust + GPUI Kit，不用 Node，不用 Python；core 作为独立服务 `kithd`，命令行是 `kith`，客户端是桌面端和 Web。数据模型是单一 owner → 会话（项目可选），记忆分全局和项目两层。

产品目标和已决定的事项见 [`docs/plan/ROADMAP.md`](docs/plan/ROADMAP.md) §0 和 §2，数据模型见 [`docs/data-model.md`](docs/data-model.md)，架构见 [`docs/architecture.md`](docs/architecture.md)。

## 2. Crate 地图

这是 crate 地图的唯一一份；其他文档只链接到这里。

| crate             | 作用                                                                                                                                                                        |
| ----------------- | --------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| `kith-protocol`   | 线上数据类型：ID、`Message`、`AgentEvent`、`ClientCommand`、权限类型、记忆类型、owner 配置、locale、沙箱偏好。**必须保持 wasm 可编**                                        |
| `kith-sandbox`    | OS 沙箱策略和状态。macOS Seatbelt、Linux Landlock + seccomp、Windows restricted token。不进 wasm。本 crate 允许 `unsafe`，工作区其余 crate 仍禁止                           |
| `kith-tools`      | `Tool` trait、`ToolRegistry`、内置工具 read / write / edit / glob / grep / shell / web_fetch / web_search / todo / ask_user 等                                              |
| `kith-plugin-api` | 插件契约：manifest、`Plugin`、`Hook`、`MemoryProvider`、`HostApi`                                                                                                           |
| `kith-core`       | `Agent` 主循环、`Provider` trait + OpenAI-compatible / OpenAI Responses / DeepSeek / Anthropic / 聚合 provider / `FakeProvider`、重试和预算、权限引擎、压缩、subagent、审计 |
| `kith-paths`      | 用户目录、平台应用数据目录、凭据与运行文件路径、不弹控制台窗口地启动子进程，只依赖标准库                                                                                    |
| `kith-store`      | SQLite 迁移、单用户仓库层、项目和记忆文件布局                                                                                                                               |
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
| `just web-build`                  | release 构建并预压缩浏览器资源，输出到 `crates/kith-web/www/pkg`，步骤见 `docs/web.md`                                                                                                         |
| `just web-precompress`            | 为已有的 `crates/kith-web/www/pkg` 资源生成 `.br` / `.gz` 预压缩文件                                                                                                                           |
| `just web-dev`                    | 构建 debug 浏览器资源并前台启动 `kithd`                                                                                                                                                        |
| `just dist [平台]`                | 本地构建并打包当前平台发行包到 `dist/`，或指定 `macos-arm64` / `macos-x86_64` / `linux-x86_64` / `windows-x86_64`；另有 `just dist-<平台>` 快捷命令，`just verify-dist` 校验 `dist/SHA256SUMS` |
| `just web-spike-build`            | debug 构建同一份浏览器资源（并清理旧的 `.br` / `.gz` 预压缩文件）                                                                                                                              |
| `just ci`                         | 提交前全套检查 = fmt-check + lint + lint-desktop + lint-wasm + build-kithd + test + test-ui                                                                                                    |

- **`just ci` 必须通过才能提交。**
- 桌面端要开 `gpui` feature（`cargo check -p kith-desktop --features gpui`）；Linux 还需要图形系统库，清单见 [`README.md`](README.md)。
- 测试默认离线：用 `FakeProvider` 和 `crates/kith-core/tests/fixtures/` 里的 SSE 样本，不需要 API key。

### 代码约定

- **Rust 版本与语法**：统一使用 **Rust 1.100.1** 与 **Edition 2024**（`rust-toolchain.toml` 与 `Cargo.toml` 的 `rust-version` 保持同步，所有 crate 继承 `edition.workspace = true` 和 `rust-version.workspace = true`）。优先使用现代 Rust 语法与标准库 API（如 `let ... else`、let-chains `if let ... && ...`、`std::sync::LazyLock`、内联格式化 `format!("{x}")`、局部压制优先用 `#[expect(..., reason = "...")]` 而非 `#[allow(...)]`）；`Cargo.toml` 通过 `clippy::manual_let_else`、`clippy::uninlined_format_args`、`clippy::explicit_iter_loop` 等 lint 自动检查。
- **模块布局**：禁止 `mod.rs`（`clippy::mod_module_files = "deny"`），有子模块的模块统一用 `foo.rs` + `foo/`。
- **安全性与错误处理**：除 `kith-sandbox` 外禁止 `unsafe`（工作区 `unsafe_code = "forbid"`，`kith-sandbox` 在自己的 `Cargo.toml` 里放开）；生产代码禁止 `unwrap()` / `expect()`（`clippy::unwrap_used`、`clippy::expect_used` 均为 `deny`，单元测试由 `clippy.toml` 放行，集成测试 `tests/*.rs` 辅助函数按需在文件顶加 `#![allow(clippy::unwrap_used, clippy::expect_used)]`）。
- **格式与语言**：Rust 按 `rustfmt.toml`（行宽 120）格式化，非 Rust 文件按 `.oxfmtrc.json` 用 `oxfmt` 格式化；代码注释用英文；文档用中文，标识符和 crate 名保持英文。
- **预发布数据**：alpha 与 beta（例如 `v0.1.0-alpha.1`、`v0.1.0-beta.2`）不为配置、数据库或其他落盘数据做迁移或向后兼容。代码保持干净：原地改 `crates/kith-store/migrations/0001_init.sql` 和配置形状，不加兼容层，也不回退读取旧字段。首个正式发布版（非 alpha/beta）之前可原地改，发布后只追加迁移。K-166 的启动检查保留：数据库和当前 schema 不一致时 kithd 拒绝启动。

#### 界面圆角

- 按[圆角规范](docs/design.md#shapes)选用 `crates/kith-ui/src/theme/tokens.rs` 中的角色常量：`BADGE_RADIUS`、`CONTROL_RADIUS`、`CARD_RADIUS`、`COMPOSER_RADIUS`、`COMPOSER_SHELL_RADIUS`、`RADIUS_PILL`。窗口外框和主工作区左上角分别用同为 12px 的 `WINDOW_RADIUS`、`WORKSPACE_RADIUS`。同类控件在主界面和设置页共用样式，避免在视图中直接写圆角数值，也不要为同一数值新增别名。
- 修改 GPUI Kit 的默认圆角时，同步更新浅色和深色主题及主题测试。

#### 界面图标

- 功能图标优先使用 GPUI Kit 内置的 Lucide 图标。
- 图标按钮用 `.icon()` 设置图标，避免用 `.child()` 拼出图标，以便组件按图标按钮计算尺寸和内边距。
- 图标和按钮的选中颜色跟随当前主题，不硬编码色值。
- 应用、工作区和模型服务商的品牌标识使用独立 SVG。
- 状态圆点、分隔符等基础图形可以自绘。

## 4. 文档在哪里

这张表是文档地图的唯一一份，也规定每类事实写在哪里（规则见 §7）。

| 文件                    | 负责的内容                                                                                                                                                       |
| ----------------------- | ---------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| `README.md`             | 对外入口：简介、安装、快速上手、先决条件、从源码运行、配置 API key、`kith` 常用命令                                                                              |
| `AGENTS.md`             | 本文件：crate 地图、构建命令、代码约定、文档地图、接手流程、提交规范、文档维护规则                                                                               |
| `CHANGELOG.md`          | 用户可见的版本变化（英文和简体中文），预发布也记                                                                                                                 |
| `docs/architecture.md`  | 目标架构与实现行为：进程与协议、主循环、权限与沙箱、工具、插件、provider、记忆与鉴权的机制、客户端、i18n、安全边界。**§20 是唯一的组件现状总表**；§16 是决定记录 |
| `docs/data-model.md`    | 数据与配置的事实来源：表结构说明、`config.toml` 键、目录布局、记忆与凭据、数据相关的决定记录                                                                     |
| `docs/reference.md`     | 清单类事实：HTTP 路由、`kithd` 参数、`kith` 子命令、环境变量                                                                                                     |
| `docs/web.md`           | Web 客户端的构建、托管、远程部署和鉴权操作                                                                                                                       |
| `docs/auth.md`          | 全部鉴权机制：本机 token、设备令牌、口令、浏览器会话、各客户端用的凭据，以及已决定尚未实现的管理权限边界                                                         |
| `docs/usage.md`         | 桌面端和 Web 端的日常操作：工作区、会话与项目、排队与引导、权限模式、模型选择、外观与内容预览                                                                    |
| `docs/packaging.md`     | 本地构建发行包：平台工具、`just dist`、冒烟测试、产物校验和常见错误                                                                                              |
| `docs/plan/ROADMAP.md`  | §0 产品目标、§2 已决定事项（唯一的决定日志）、里程碑范围与完成标准、真正未决的事项；已完成里程碑的详细说明在 `docs/plan/archive/`                                |
| `docs/plan/TASKS.md`    | 未完成任务（todo / doing / blocked / canceled）和统计表，不留 done 行；已完成任务的原文在 `docs/plan/archive/TASKS-done.md`                                      |
| `docs/plan/PROGRESS.md` | 顶部「当前状态」（在哪里、下一步），下面是最近两天的日志，最新在最上面。**接手先读它**；更早的日志按日期段原文归档在 `docs/plan/archive/`                        |
| `docs/research/*.md`    | 调研快照和理由，每篇文首有「状态 / 结论去向」一行。`agent-loop.md` 管 L1–L11 的理由，`os-sandbox.md` 管沙箱的平台实现细节                                        |

## 5. 怎么接手一项工作

1. 读 `docs/plan/PROGRESS.md` 顶部的「当前状态」，看「下一步」。
2. 打开 `docs/plan/TASKS.md`，挑一个状态是 `todo`、依赖都已 `done` 的任务，把状态改成 `doing`。
3. 动手前看一下 `ROADMAP.md` 里相关的已决定事项。标了「待定」的事项不要自行决定，先问 Johnny。改 `kith-core` 的行为设计之前，也先对齐设计，不要直接动手。
4. 一个任务一个 PR，范围小。按验收标准写测试，`just ci` 通过。
5. 做完后按 §7 在同一个 PR 里更新文档。
6. 做的过程中发现新任务或新问题，写进 `TASKS.md`（新编号）或 `ROADMAP.md` 的「待定事项」，不要只留在对话里。

## 6. 提交规范

- 提交信息用英文，格式是 conventional commits：`type(scope): subject`。type 常用 `feat`、`fix`、`docs`、`chore`、`refactor`、`test`、`style`；scope 用 crate 名去掉 `kith-` 前缀，例如 `core`、`store`、`desktop`、`i18n`，文档用 `docs(plan)`、`docs(research)`。
- subject 用祈使句，不超过约 72 个字符；需要时在正文里写原因。
- 一个提交只做一件事，提交前跑 `just ci`。
- 合并到 `main` 时保持线性历史（快进）。

## 7. 文档维护规则

文档变乱的原因是同一个事实写在好几个文件里，改了代码却没人改文档。下面四条防止它再发生：

1. **文档跟着代码走**：改代码的 PR 在同一个 PR 里更新受影响的文档：crate 地图和 CLI 在 `AGENTS.md` / `docs/reference.md`，表结构和配置键在 `docs/data-model.md`，组件现状在 `docs/architecture.md` §20，`README.md`，以及 `CHANGELOG.md` 的 `## [Unreleased]`（英文和简体中文都写，alpha 与 beta 同样记录；首个正式发布版发出时这份文件从该版本重新开始，预发布条目删除）。
2. **一个事实只写一处**：每个事实只写在 §4 文档地图里负责它的那个文件，其他文件用链接指向它，不重述。
3. **做完要收尾**：任务做完时，在同一个 PR 里更新 `docs/plan/TASKS.md`（状态改成 `done`、写提交号、更新统计，已完成的行原文挪进 `docs/plan/archive/TASKS-done.md`，TASKS 不留 done 行）和 `docs/architecture.md` §20，并删掉文档里「进行中」「未做」之类的措辞；已经决定的问题从待定事项里移走，决定写进 `ROADMAP.md` §2，数据相关的写进 `docs/data-model.md` 的决定记录。`docs/plan/PROGRESS.md` 顶部的「当前状态」保持在 10 行以内，并在最新日期下加一条日志；正文只留最近两天的日志，更早的整段原文挪进 `docs/plan/archive/PROGRESS-<起止日期>.md`。
4. **PR 说明里写一行文档更新**：PR 描述里用一行写明更新了哪些文档，或者说明为什么不需要更新。
