# Kith 开发指南（AGENTS.md）

> - 给任何开发的人或工具：先读完本文件，再看 `docs/plan/PROGRESS.md` 的最新一条，就能接上进度。
> - 注意：运行任何构建、测试、lint 以及提交和推送的规则见 `AGENTS.local.md`（未纳入版本控制）。

## 1. 项目简介

Kith 是一个**以编程为核心**的 agent，**办公通过可开关的插件兼顾**。办公能力（文档、浏览器和桌面控制、定时任务）仍要做，但不是核心，也不能做成内置插件：插件能按全局和项目开启、关闭，关闭的插件不向 LLM 上下文加入工具、提示词或 skills，以减轻上下文压力。

- **技术栈**：纯 Rust + GPUI Kit（[longbridge/gpui-kit](https://github.com/longbridge/gpui-kit)）。不用 Node，不用 Python。
- **进程**：core 作为独立服务 `kithd`（axum，HTTP + SSE），命令行是 `kith`。会话在客户端断开后继续跑。
- **客户端**：桌面端（GPUI）和 Web（GPUI WASM / PWA）。Web 端用于远程访问自己的 kithd。UI 层只依赖 `kith-client` 和 `kith-protocol`，不依赖 core。
- **core 自己从零写**，不使用 ACP。MCP 只作为可选适配（Q1 已决定，K-087：本地 stdio + 远程 HTTP，见 `docs/architecture.md` §9.6）。
- **插件热插拔**：core 只含主循环、上下文压缩、subagent、自动权限和常用编码工具；记忆是内置插件，机制（进程插件、RPC、hooks）保留。文档、浏览器/桌面控制、定时任务是可选的办公插件，不是核心，不是内置插件，可开启和关闭（K-158）。
- **数据模型**：单一 owner → 项目 → 会话，没有 Workspace / User / Profile。详见 `docs/data-model.md`。
- **记忆两层**：全局 / 项目，窄层覆盖宽层。
- **转向进行中**：协议、仓库、core、服务端和 UI 已改为单 owner；剩余回归见 TASKS 的 M3.5（K-131）。

## 2. Crate 地图

| crate             | 作用                                                                                                                                              |
| ----------------- | ------------------------------------------------------------------------------------------------------------------------------------------------- |
| `kith-protocol`   | 线上数据类型：ID、`Message`、`AgentEvent`、`ClientCommand`、权限类型、记忆类型、沙箱偏好。**必须保持 wasm 可编**                                  |
| `kith-sandbox`    | OS 沙箱策略和状态。macOS Seatbelt、Linux Landlock + seccomp、Windows restricted token。不进 wasm。本 crate 允许 `unsafe`，工作区其余 crate 仍禁止 |
| `kith-tools`      | `Tool` trait、`ToolRegistry`、内置工具 read / write / edit / glob / grep / bash / web_fetch / todo / ask_user                                     |
| `kith-plugin-api` | 插件契约：manifest、`Plugin`、`Hook`、`MemoryProvider`、`HostApi`                                                                                 |
| `kith-core`       | `Agent` 主循环、`Provider` trait + OpenAI-compatible / DeepSeek / Anthropic / `FakeProvider`、重试和预算、权限引擎、压缩、subagent、审计          |
| `kith-store`      | SQLite 迁移、单用户仓库层、数据目录布局                                                                                                           |
| `kith-i18n`       | Fluent 资源（en + zh-CN）、locale 解析与回退、系统提示词本地化。wasm 可编。模板文案随 K-129 删除                                                  |
| `kith-client`     | 前端共用的 `Transport` trait 和 `Endpoint`。wasm 可编                                                                                             |
| `kith-ui`         | 桌面和浏览器共用的 GPUI 视图。依赖 `kith-client`、`kith-protocol`、`kith-i18n`；`gpui` feature 默认关闭，打开后连 kithd                           |
| `kithd`           | 守护进程（axum，HTTP + SSE）：会话管理、事件流与断线续传、审批、插件宿主、token 与 Cookie 鉴权、Web 静态托管                                      |
| `kith`            | CLI：`run`、`chat`、`daemon`、`plugin`、`sandbox`、`doctor`                                                                                       |
| `kith-web`        | GPUI WASM 浏览器入口，复用 `kith-ui`                                                                                                              |
| `kith-desktop`    | 桌面窗口入口。视图在 `kith-ui`；真 UI 在 `gpui` feature 后面，默认关闭                                                                            |

依赖方向：`kith-protocol` 在最底层；`kith-sandbox` 只依赖 protocol；`kith-tools` 依赖 sandbox；`kith-core` 依赖 protocol、tools、plugin-api；`kithd` 依赖 core、store、plugin-api、i18n、sandbox。新增 crate 前先看 `docs/architecture.md` §3。

## 3. 构建与测试

工具链固定为 Rust 1.100.1（`rust-toolchain.toml`），命令统一走 [just](https://github.com/casey/just)，在仓库根目录跑 `just` 列出全部命令。

| 命令                              | 作用                                                                          |
| --------------------------------- | ----------------------------------------------------------------------------- |
| `just fmt`                        | 格式化（`cargo fmt --all` + `oxfmt`，配置见 `rustfmt.toml`、`.oxfmtrc.json`） |
| `just fmt-check`                  | 只检查格式（Rust + `oxfmt`）                                                  |
| `just lint`                       | clippy，警告当错误                                                            |
| `just test [过滤词]`              | 跑全部测试，例如 `just test retry`                                            |
| `just check`                      | 快速类型检查（不含桌面 UI）                                                   |
| `just check-desktop`              | 检查桌面端，开 `gpui` feature                                                 |
| `just check-wasm`                 | 检查能编成 wasm32 的 crate                                                    |
| `just kithd` / `just kith <参数>` | 运行服务 / CLI                                                                |
| `just desktop`                    | 启动桌面端原型                                                                |
| `just ci`                         | 提交前全套检查 = fmt-check + lint + test + check-desktop + check-wasm         |

- **`just ci` 必须通过才能提交。**
- 桌面端要开 `gpui` feature（`cargo check -p kith-desktop --features gpui`）；Linux 还需要图形系统库，清单见 `docs/architecture.md` §14.2。
- 测试默认离线：用 `FakeProvider` 和 `crates/kith-core/tests/fixtures/` 里的 SSE 样本，不需要 API key。

### 代码约定

- **Rust 版本与语法**：统一使用 **Rust 1.100.1** 与 **Edition 2024**（`rust-toolchain.toml` 与 `Cargo.toml` 的 `rust-version` 保持同步，所有 crate 继承 `edition.workspace = true` 和 `rust-version.workspace = true`）。优先使用现代 Rust 语法与标准库 API（如 `let ... else`、let-chains `if let ... && ...`、`std::sync::LazyLock`、内联格式化 `format!("{x}")`、局部压制优先用 `#[expect(..., reason = "...")]` 而非 `#[allow(...)]`）；`Cargo.toml` 通过 `clippy::manual_let_else`、`clippy::uninlined_format_args`、`clippy::explicit_iter_loop` 等 lint 自动检查。
- **模块布局**：禁止 `mod.rs`（`clippy::mod_module_files = "deny"`），有子模块的模块统一用 `foo.rs` + `foo/`。
- **安全性与错误处理**：禁止 `unsafe`（`unsafe_code = "forbid"`）；生产代码禁止 `unwrap()` / `expect()`（`clippy::unwrap_used`、`clippy::expect_used` 均为 `deny`，单元测试由 `clippy.toml` 放行，集成测试 `tests/*.rs` 辅助函数按需在文件顶加 `#![allow(clippy::unwrap_used, clippy::expect_used)]`）。
- **格式与语言**：Rust 按 `rustfmt.toml`（行宽 120）格式化，非 Rust 文件按 `.oxfmtrc.json` 用 `oxfmt` 格式化；代码注释用英文；文档用中文，标识符和 crate 名保持英文。
- **预发布数据**：alpha 与 beta（例如 `v0.1.0-alpha.1`、`v0.1.0-beta.2`）不为配置、数据库或其他落盘数据做迁移或向后兼容。代码保持干净：原地改 `crates/kith-store/migrations/0001_init.sql` 和配置形状，不加兼容层，也不回退读取旧字段。首个正式发布版（非 alpha/beta）之前可原地改，发布后只追加迁移。K-166 的启动检查保留：数据库和当前 schema 不一致时 kithd 拒绝启动。

## 4. 文档在哪里

| 文件                          | 内容                                                                                                                                                                                        |
| ----------------------------- | ------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| `docs/plan/PROGRESS.md`       | 顶部「当前状态」（在哪里、下一步），下面是进度日志，最新在最上面。**接手先读它**                                                                                                            |
| `docs/plan/TASKS.md`          | 任务清单：编号、状态、依赖、涉及的 crate、验收标准                                                                                                                                          |
| `docs/plan/ROADMAP.md`        | §0 产品目标、里程碑、已决定事项、实施顺序、待定事项、§7 架构组件与任务的对照                                                                                                                |
| `docs/architecture.md`        | 目标架构：crate、进程与客户端、主循环、压缩、subagent、权限、工具、插件、工作模式、MCP、skills、provider、存储、记忆、鉴权、客户端、i18n、§19 安全边界、§20 组件一览；§16 是开放问题 Q1–Q17 |
| `docs/data-model.md`          | 单用户数据模型（owner、项目、会话、两层记忆）、存储布局、决定记录和剩余任务                                                                                                                 |
| `docs/research/agent-loop.md` | 主循环调研（Pi、Claude Code、Codex、OpenCode、Goose）和决策点                                                                                                                               |

## 5. 怎么接手一项工作

1. 读 `docs/plan/PROGRESS.md` 最新一条，看「下一步」。
2. 打开 `docs/plan/TASKS.md`，挑一个状态是 `todo`、依赖都已 `done` 的任务，把状态改成 `doing`。
3. 动手前看一下 `ROADMAP.md` 里相关的已决定事项。标了「待定」的事项不要自行决定，先问 Johnny。改 `kith-core` 的行为设计之前，也先对齐设计，不要直接动手。
4. 一个任务一个 PR，范围小。按验收标准写测试，`just ci` 通过。
5. 做完后在**同一个提交**里让四份计划文档保持一致（Johnny 要求：产品目标、架构、实施计划、进度跟踪都不能遗漏）：
    - **`docs/plan/TASKS.md`**：把任务状态改成 `done` 并写上提交号；新增或取消的任务用新编号或标 `canceled`；更新开头「任务统计」表和各里程碑标题里的数字。每个 `done` 任务都必须有提交号。
    - **`docs/plan/PROGRESS.md`**：顶部「当前状态」改成最新的「在哪里、下一步做什么」，并在最新日期下加一条日志（做了什么、做了哪些决定、下一步）。
    - **`docs/architecture.md` 和 `docs/data-model.md`**：设计或行为变了就改对应章节，并更新「现状 / 目标」标注和 architecture §20 组件一览；两份文档的数据模型描述要一致，冲突以 data-model 为准。
    - **`docs/plan/ROADMAP.md`**：里程碑范围或完成标准、已决定事项、待定事项变了就改；新增组件或模块时在 §7 的对照表里补上对应的 K 编号。
    - 只改文档、没有代码任务的工作，也在 PROGRESS 里记一条。
6. 做的过程中发现新任务或新问题，写进 `TASKS.md`（新编号）或 `ROADMAP.md` 的「待定事项」，不要只留在对话里。

## 6. 提交规范

- 提交信息用英文，格式是 conventional commits：`type(scope): subject`。type 常用 `feat`、`fix`、`docs`、`chore`、`refactor`、`test`、`style`；scope 用 crate 名去掉 `kith-` 前缀，例如 `core`、`store`、`desktop`、`i18n`，文档用 `docs(plan)`、`docs(research)`。
- subject 用祈使句，不超过约 72 个字符；需要时在正文里写原因。
- 一个提交只做一件事，提交前跑 `just ci`。
- 合并到 `main` 时保持线性历史（快进）。
- 用户可见的改动写进根目录 `CHANGELOG.md` 的 `## [Unreleased]`，英文和简体中文都写。alpha 与 beta 同样记录。首个正式发布版发出时，这份文件从该版本重新开始，预发布条目删除。
