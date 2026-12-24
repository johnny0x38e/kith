# Kith 进度日志

> 最新的在最上面。每完成一项工作，在顶部加一条：日期、做了什么、做了哪些决定、下一步。
> 接手先读下面的「当前状态」（不超过 10 行的现状，不放已完成任务清单），再看 [`TASKS.md`](TASKS.md)。本文只留最近两天的日志，更早的按日期段原文移到 `archive/`：[2026-12-22](archive/PROGRESS-2026-12-22.md)、[2026-12-18 至 2026-12-21](archive/PROGRESS-2026-12-18_21.md)、[2026-12-17](archive/PROGRESS-2026-12-17.md)、[2026-12-16](archive/PROGRESS-2026-12-16.md)、[2026-12-09 至 2026-12-15](archive/PROGRESS-2026-12-09_15.md)、[2026-12-06 至 2026-12-08](archive/PROGRESS-2026-12-06_08.md)。日志里的章节引用是写日志时的编号，之后 ROADMAP 和 architecture 做过重排，不再逐条回改。时间用 Asia/Singapore（UTC+8）。

## 当前状态（2026-12-24）

**在哪里**

- 方向和里程碑见 [ROADMAP](ROADMAP.md)，任务统计见 [TASKS](TASKS.md)（共 279 个，done 224，doing 0，todo 35，blocked 7，canceled 12），组件现状见 [architecture §20](../architecture.md#20-组件一览现状目标与任务)。M4 进行中。
- K-260–K-273 与 `kithd` 本地时间日志已提交；Johnny 确认 CI 通过、macOS / Windows / Linux 原生编译通过，安装和各平台使用没有问题。K-148 随 K-260 与 K-264 完成而关闭。
- 最新发布的预发布版是 [v0.1.0-alpha.8](https://github.com/johnny0x38e/kith/releases/tag/v0.1.0-alpha.8)。工作区版本号已升到 `0.1.0-alpha.12`，alpha.9–alpha.11 没有打标签；之后的改动都记在 `CHANGELOG.md` 的 `## [Unreleased]`。

**下一步**

1. 近期执行队列按 K-090 → K-181 → K-180 推进。

**阻塞**：没有。

---

## 2026-12-24

### K-223 PowerShell 命令风险分析

- `kith-tools` 引入 `tree-sitter-powershell`（0.26.6），新增 `builtin::shell::powershell`：解析 PowerShell 的命令、管道、`&&`/`||` 链、`if`/`foreach`/`try` 语句块、`$(...)` 与 `(...)` 子表达式、脚本块和 `>`/`>>`/`2>`/`*>`/`2>&1` 重定向。
- 按实际解释器版本（PowerShell 7 / Windows PowerShell 5.1）解析别名与 cmdlet：`curl`、`wget`、`sc` 在 5.1 分别映射到 `Invoke-WebRequest` / `Set-Content`，7 里按外部程序分析；`rm`、`del`、`rmdir`、`iex`、`iwr`、`irm` 等映射到对应 cmdlet。`Invoke-Expression` 接收下载结果或 `curl | iex` 等管道判定为 R3；递归删除、格式化磁盘、改执行策略、写注册表等判定为 R3。
- 写入类 cmdlet（`Set-Content`、`Add-Content`、`Out-File`、`New-Item`、`Remove-Item`、`Copy-Item` 等）的静态目标写入 `write_redirects`，与重定向目标一起参与受保护路径检查；`~`、`$HOME`、`$env:USERPROFILE`、`$PROFILE` 和 Windows 系统目录按 R3 处理。
- `ShellTool::assess` 与 `tool.rs::protected_write` 改为按当前平台解释器分发（`analyze_shell_command`）；新增 `ShellDialect`、`PowerShellVersion` 和 `analyze_powershell_command` 供测试显式指定版本。
- 新增 11 组测试，覆盖 5.1 与 7 的条件执行、管道、重定向、版本别名差异、写入类 cmdlet、下载执行、嵌套命令、解析错误下限和受保护写入判断。

### 完成并归档 K-263、K-264、K-265、K-270–K-273

- Johnny 确认 `just ci`、macOS / Windows / Linux 原生编译通过，安装及各平台使用均无问题。工作区版本号随本次改动升到 `0.1.0-alpha.12`，同时用 `just dist` 在 Linux 上打了 Desktop 的 `.deb` / `.rpm` 与 Server 压缩包。
- K-263、K-264、K-265、K-270、K-271、K-272、K-273 移入[归档](archive/TASKS-done.md)，`kithd` 日志本地时间一并记录。K-148 随 K-260（压缩、预压缩、缓存头）与 K-264（`wasm-opt`）完成而关闭，移入「已取消」。
- 统计：共 279 个，done 224，doing 0，todo 35，blocked 7，canceled 12。近期执行队列剩 K-090 → K-181 → K-180。
- 文档同步：`architecture.md` §14.3 / §20（去掉「待验证」）、`web.md` 的 WASM 体积、`ROADMAP.md` §2.9 的版本记录和暂缓 / 已取消清单、`TASKS.md`、归档和本文。2026-12-22 的日志原文移到 [archive/PROGRESS-2026-12-22.md](archive/PROGRESS-2026-12-22.md)。

### `kithd` 日志使用本地时间

- `crates/kithd/src/logging.rs` 新增 `capture_local_offset()` 与 `LocalTime` 格式化器，在 `main()` 启动 Tokio 工作线程前读取并缓存本机 UTC 偏移（读取失败时回退到 UTC）；`kithd.log` 和 stderr 均按 RFC 3339 本地时间带时区偏移与三位毫秒输出（例如 `2026-12-24T01:44:04.123+08:00`）。
- 新增单元测试覆盖 `+08:00`、`-05:00`、`-00:30`、`+05:30`、`+00:00` 以及写入滚动日志文件的 `+08:00` 时间戳。

### K-273 统一报错提示与一键复制

- 新增共享模块 `crates/kith-ui/src/error_ui.rs`，并在 `kith-i18n` 增加 `error-copy`。操作、请求、表单提交校验、弹窗保存/测试等报错统一走顶部居中通知浮层，默认不自动关闭，提供常显的复制与关闭按钮，相同标题和内容的错误去重替换，不同错误堆叠显示；成功与提示通知仍自动消失。
- `live.rs` 与 `live_web.rs` 新增 `UiUpdate::Error`，将单次命令失败与持续连接状态 `UiUpdate::Link` 分开。
- 对话回合错误（`AgentEvent::Error`）和压缩失败在弹出顶部错误通知的同时，在对话末尾保留带复制按钮的错误卡片。连接失败、远程访问/Tailscale 错误、插件与 MCP 行错误、服务列表失败、产物预览失败、回合变更加载失败和失败的工具输出均改为带一键复制按钮的组件。表单内仅保留 HTTP 明文连接这类实时警告。
- 新增 `error_ui` 回归用例（持久化停留、复制与关闭、去重与堆叠、`AgentEvent::Error` 同时弹出通知和渲染可复制卡片），并更新设置、提问和附件相关测试断言。

---

## 2026-12-23

### K-272 设置分类与服务连接

- 「通用」「外观」「内容预览」整理成「通用」和「外观与布局」，对话宽度与内容打开方式放在同一张布局卡片。
- 服务列表测试成功或失败时显示带服务名称的提示。添加和编辑使用弹窗，保留令牌复用、测试、保存和明文连接警告；弹窗关闭或再次打开后，旧测试结果不更新新表单。增加设置与弹窗回归用例。

### K-271 对话过程计时与浮岛导航

- 状态及读秒移入等待行、思考行、过程汇总标题及文件改动卡片。按事件区间累计耗时，切换工具继续计时，结束后保留可确定的耗时。快照提供持久事件可重建的区间，历史缺少思考到正文分界时省略该耗时。
- 浮岛在浏览历史时显示回到最新，有待处理卡片时显示数量，位于末尾时隐藏。同步更新计时、折叠块、历史导航和待处理提醒的测试。

### K-270 会话自动命名

- 新会话默认使用会话模型异步生成简短标题，生成失败时首轮结束后重试一次。模型设置增加独立标题模型，侧栏会话菜单增加重新生成标题。`kith-protocol` 新增临时事件 `AgentEvent::SessionTitleGenerating`，`SessionSnapshot` 与 `SessionSummary` 增加 `title_generating` 字段，首次发送自动生成和手动重新生成标题期间都在侧栏会话行和顶部标题显示转圈与文字扫光动效（运行中会话的侧栏前槽保留运行状态标识，标题仍显示扫光）。手动命名可以使进行中的生成请求失效并清除加载状态。
- 增加默认模型、失败重试、临时标题、手动命名优先、生成状态起止（含两次失败和手动改名中断）及重新生成接口的回归测试。原有脚本化 provider 测试关闭自动模型命名，避免标题请求消耗对话测试样本。

### K-269 体验验收修正

- 移除回复正文下方重复的链接产物标签，保留 Artifacts 列表中的链接。增加包含多个正文片段和链接产物的 UI 回归测试。

### K-264 release WASM 优化

- `just web-build`、`packaging/dist.sh` 和 prerelease workflow 共用 `packaging/build-web.sh`，在 wasm-bindgen 后运行 `wasm-opt -Oz`，接着预压缩并替换生成目录。每次构建输出优化前后及压缩后的 WASM 字节数。CI 下载并校验固定版本 Binaryen `version_134.a`。
- Johnny 选择在 Mac 上临时下载 Binaryen，使用现有 release 产物测量。原始 WASM 缩小 33.49%，Brotli 缩小 4.16%，gzip 缩小 10.50%。两组压缩文件均解压比对成功。完整字节数见 [Web 体积记录](../web.md#wasm-体积)。最新源码构建与浏览器运行由 Johnny 验收通过。
- K-264 的直接依赖改为已完成压缩流程的 K-260；K-264 完成后，原 K-148 汇总项关闭并移入「已取消」。

### K-265 长会话渲染优化

- 将对话内容按用户消息、回复、过程汇总块、文件和提示卡片生成行索引，只在结构变化时更新索引。主对话区使用 GPUI `ListState` 可变高度虚拟列表，避免每帧深拷全部消息；折叠的过程组不构建内部工具和思考行。
- Markdown 使用最近访问的 128 个文本状态实体。按历史消息位置确定行和缓存键，加载更早历史时保留原有可见行；历史刻度可跳到尚未测量的行，列表继续支持跟随最新输出、跳到底部与内嵌卡片滚动。
- 新增 668 条消息的 UI 回归用例，检查尾部和历史渲染范围、Markdown 状态复用；调整分页和浮岛相关用例。

### K-263 会话历史分页与缓存

- 桌面和 Web 先请求尾部快照，按固定分支叶节点读取更早消息；向上滚动接近顶部触发加载，保留已显示消息的位置，失败可重试。CLI 仍可读完整快照。
- 同一服务内保留最近离开的会话 transcript 及持久事件序号，切回时续订 SSE；服务重新启动、收到 `resync`、历史压缩或缓存过期时重新取快照。
- 增加 API 分页、固定叶节点、服务重启识别和 UI 滚动加载/切回缓存的回归用例。

### 完成并归档 K-268、K-269

- K-268（`a594400`）：Command Code 的 chat / messages 请求均发送 `CommandCode-Session-Id`，对话跨步骤复用会话 ID，Auto 分类器使用独立的 `<session_id>:auto`，无会话或无效 ID 使用 UUID v4。统一 workspace 的 uuid 依赖，覆盖协议发送、ID 校验及跨步骤复用测试。
- K-269（`43b1bc1`）：详细和简洁模式共用过程汇总块，支持手动折叠、运行中跟随、嵌套独立滚动与上下渐隐。文件改动卡片独立展示，展开 diff 与批次审核共用可用差异，历史 edit 片段可审核并隐藏原文件行号。提问、审批和记忆卡片统一样式，长文本可换行，已确认记忆以折叠摘要保留在会话末尾。
- 设置页：服务列表显示操作系统和连接状态，侧栏切换项融入底色，列表次要操作改为有提示的 30px 图标按钮。记忆支持多行编辑，上下文分类用量条保留首尾圆角，新增峡湾、绛石两套明暗配色。
- 测试：调整旧工具行和快照恢复断言，覆盖两档详细程度、查阅分组、分类器徽章、文件卡片、历史差异审核、长提问与已处理记忆。联动更新 CLI 审批文案与 i18n 测试。Johnny 确认 `just ci` 全部通过，200 个 UI 单测通过。
- 文档同步：中英 `CHANGELOG.md`、`architecture.md` §10.1 / §14.3 / §20、`data-model.md`、`design.md`、`usage.md`、`ROADMAP.md`、`TASKS.md` 与归档。按实际任务行重新核对，共 275 个，done 216，todo 40，blocked 8，canceled 11。

### 完成并归档 K-267（UI / Web clippy 检查与 CI 安装 oxfmt）

- 清理 `kith-ui`（`ui-tests` / `gpui` / `wasm32`）下的 25 条存量 clippy 警告，并顺手调整 `settings.rs` macOS 分支的 `needless_return`：`artifacts.rs` 简化过滤条件、`chat.rs` 改用 `?`、`connection.rs` 内联格式化与 struct update 初始化、`live_web.rs` 提取 `WakeListener` 类型别名、`main_tabs.rs` 精简 `diff_header` 参数（9 → 7）、`settings/mcp.rs` 去掉多余借用、`settings.rs` 合并 match guard / `sort_by_key` / 去掉多余 `let _ =`、`sidebar.rs` 去掉多余 `return` 并用 `const { assert!(...) }` 检查常量间隔。
- `justfile` 与 CI：新增 `lint-desktop`（`kith-ui --features ui-tests` 与 `kith-desktop --features gpui`）和 `lint-wasm`，`ci` 更新为 `fmt-check lint lint-desktop lint-wasm build-kithd test test-ui`；`fmt-oxfmt-check` 在 `CI` 环境变量非空且缺少 `oxfmt` 时报错退出。`.github/workflows/ci.yaml` 新增安装 `oxfmt@0.82.0` 的步骤，并移除已被 `just ci` 涵盖的 `Build kithd` 步骤。
- 文档同步：`AGENTS.md` §3、`TASKS.md`（K-267 移入 `archive/TASKS-done.md`，统计更新为共 275、done 216、todo 39）与本文。`CI=true just ci` 通过（Fedora，含 `lint-desktop`、`lint-wasm` 与 187 + 4 个 `ui-tests`）。

### 完成并归档 K-266（修复 ui-tests 的 26 个陈旧失败与整理 justfile）

- 测试支撑与排序：`chat.rs` 的 `inline-diff-view`、`drawer.rs` 的 `turn-changes-list`、`model_picker.rs` 的 `model-picker-panel` 补上 `.test_support()`；删除 `drawer.rs` 中 `session_panel` 内不可达的 `CHANGES` 分支。`artifacts.rs` 的 `filtered_artifacts` 改为与 `merge_artifact_list` 相同的更新时间倒序。`macos_cli.rs` 将仅在 macOS 使用的 `CliTarget`、`InstallError`、`current_bundled_cli_path` 加上 `#[cfg(target_os = "macos")]`，消除 Linux 测试编译的 4 条 dead-code 警告。`connection.rs` 为 `ui-tests` 补充 `SavedService::for_test`。
- 陈旧断言更新：mock 服务补上 `GET /v1/version`（`live.rs`）；`approval` / `chat` / `prompt_cards` / `question` / `sidebar` 在校验用户操作命令前清空快照触发的后台刷新命令；`question` 切换会话改为经由 `open_session` 更新 epoch；`drawer` 先发 `UiUpdate::Created` 并按当前未拉取 Git 状态时显示 `git-unavailable` 更新断言；`prompt_cards` 宽度测试改为通过调整总窗口宽度保持桌面布局、跳到底部按钮改查 `label()`；`model_picker` 用 `IndexPath::new(1).section(0)` 点击列表项；`settings` / `settings/mcp` 在关闭并重开下拉菜单之间补 `cx.run_until_parked()`，并将 Snow 浅色主色、`setting-conversation-detail` 和远端服务列表更新到当前实现。
- `justfile` 与文档：新增 `just test-ui` 和私有 `build-kithd`，`just ci` 更新为 `fmt-check lint build-kithd test test-ui check-desktop check-wasm`；`service` 并入 `run` 组，`web-icons` 设为私有，`web-spike-build` 清理旧的 `.br` / `.gz` 预压缩文件。同步更新 `AGENTS.md` §3、`TASKS.md`（K-266 移入 `archive/TASKS-done.md`，新增 K-267 跟进 UI/Web clippy 与 CI 安装 `oxfmt`，统计改为共 275、done 215、todo 40）与本文。`just ci` 通过（Fedora，`ui-tests` 187 + 4 全通过、无警告）。

### 完成并归档 K-262（PWA 长消息超出屏幕左侧）

- `chat.rs` 的 `user_message`：用户消息文本放在 `w_full().min_w_0().whitespace_normal()` 的容器里；气泡和行容器加 `min_w_0()`，气泡加 `overflow_hidden()`，外层 `h_flex` 加 `min_w_0()`。长单词、URL、代码现在在气泡内换行，不再把气泡撑宽后被 `justify_end` 推到屏幕左侧。
- 回归测试 `chat::tests::long_user_messages_wrap_inside_the_conversation_column`：在 1400 和 390 宽度下渲染 400 个 `x` 加长 URL 的用户消息，断言气泡左右边界都在 `conversation-column` 内。撤掉修复时该测试在 390 宽度下失败（气泡左侧 -216.5、列左侧 0），修复后通过。
- 顺带修复 `ui-tests` 特性的编译：该特性此前编译不过，原因是历史遗留的陈旧测试代码（`artifacts.rs` 的 `use super::*` 把 `gpui_kit::*` 的 `test` 宏带进来导致 `#[test]` 递归；`drawer_footer` / `window_bar` 的 `test_support` 包装类型；测试里缺 K-261 的 `status` 字段；`("folder", 0)` 应为 `usize`；`Dialog::child`；`sidebar` / `settings/mcp` 测试模块导入）。编译恢复后 `cargo test -p kith-ui --features ui-tests` 为 161 passed / 26 failed：26 个是长期未运行而陈旧的断言（如新增的 `SessionContext`、设置页结构变化），与 K-261 / K-262 无关，另开 K-266 跟进。
- 文档同步：中英 `CHANGELOG.md`、`docs/plan/TASKS.md`（K-262 移入 `archive/TASKS-done.md`，统计改为 done 214、todo 39；新增 K-266）与本文。`just ci` 通过（Fedora）。

### 完成并归档 K-261（工具结果区分中断、取消与失败）

- 协议：`kith-protocol` 新增 `ToolResultStatus`（`ok` / `error` / `denied` / `interrupted` / `cancelled`）；`ContentBlock::ToolResult` 与 `ItemDone::ToolCall` 增加 `status` 字段（`serde(default)`，`ok` 不序列化），并加 `ContentBlock::tool_result(id, content, status)` 构造器，由状态决定 `is_error`。未改名的字段仍保留 `is_error`，作为给 provider 的错误位。
- 核心：`repair_dangling_tool_uses` 补出的占位结果标 `Interrupted`；`agent.rs` 的所有工具结果路径按原因标状态：权限拒绝/hook 拦截标 `Denied`，取消或工具自身 `Cancelled` 标 `Cancelled`，流式中断与审批等待被取消标 `Interrupted`，执行失败标 `Error`。`ask_human` 区分等待权限被取消（`Interrupted`，不按 `stop_turn` 处理）与用户拒绝。审计行 `ToolCallStatus` 维持原词表，`cancelled`/`interrupted` 记为 `Interrupted`。`CANCELLED_APPROVAL_REASON` 常量统一 core 与 `kithd` 的「审批被取消」措辞。
- 界面：`ToolLine` 用 `status: Option<ToolResultStatus>` 取代 `error: bool`，`error()` 仅在真正出错时为真，`stopped()` 表示中断/取消；历史消息缺 `status` 时按 `is_error` 回退。工具行、consult 分组、文件批次和文件卡片的文案改为按状态显示本地化文案（`tool-outcome-denied` / `interrupted` / `cancelled` / `error` / `stopped`），只有 `Error` 用危险色；`StopReason::Interrupted` 在对话内显示「回合已停止」提示（非危险色）；等待权限被取消的卡片显示「已停止」。
- CLI：`kith run`/`chat` 的工具完成按状态打印 `cli-tool-ok` / `error` / `denied` / `interrupted` / `cancelled`。
- 测试：协议 serde 往返与旧 payload 兼容；`repair_dangling_tool_uses` 断言 `Interrupted`；并发取消断言 `Cancelled`；新增「等待权限被取消标 `Interrupted` 并保留 interrupted 原因」用例；`transcript` 补快照状态重建、旧消息回退、停止提示与取消原因文案测试。
- 文档同步：中英 `CHANGELOG.md`、`docs/architecture.md` §4 与 §20、`docs/usage.md`、`docs/design.md`、`TASKS.md`（K-261 移入 `archive/TASKS-done.md`，统计改为 done 213、todo 40）、本文。`just ci` 通过（Fedora；另顺手修了 `archive/TASKS-done.md` 的 oxfmt 格式）。
- 已知限制：`cargo test -p kith-ui --features ui-tests` 在当前 gpui-pre 0.13.0 环境本身编译不过（recursion limit），与本次无关；UI 测试以纯 reducer 测试覆盖。

### 完成并归档 K-260（PWA 远程访问性能与首屏优化，第一部分）

- `kithd` 启用 `tower-http` 的 `compression-br` 与 `compression-gzip`，在 `api_router_with_auth` 最外层加 `CompressionLayer`；默认谓词跳过 SSE、图片和小于 32 字节的响应。静态托管（`/`、`manifest.webmanifest`、`sw.js`、`/pkg`、`/assets`）改用 `.precompressed_br().precompressed_gzip()`，有预压缩文件就直接发送。
- 新增 `crates/kith-core/examples/precompress.rs`（`brotli` + `flate2`）：为 pkg 下 `.js`、`.wasm`、`.css` 生成 `.br` 和 `.gz` 文件；压缩后没变小就删掉旧文件。接入 `just web-build`、新命令 `just web-precompress`、`packaging/dist.sh` 和 prerelease workflow。实测 release WASM 37757719 字节 → `.br` 6799192 字节、`.gz` 10744808 字节；`kith_web.js` 178976 → `.br` 21819。
- 缓存头：`("/" | "/index.html" | "/sw.js" | "/manifest.webmanifest")` 改为 `no-cache`（原来 `/` 是 `no-store`）；带非空 `v=` 查询参数的 `/pkg/*` 为 `public, max-age=31536000, immutable`，其余 `/pkg/*` 仍为 `no-cache`。
- 客户端：`kith-client` 增加 `ClientError::Timeout`、`is_retryable()`、`SESSION_LOAD_TIMEOUT`（15 秒）、`RetryPolicy`（1 秒 / 2 秒 / 4 秒，共 3 次重试）和 `retry_async`。`HttpSseTransport::get_session` 给整次请求（含读响应体）加超时；`FetchSse::get_session` 用 `AbortController` 和定时器实现同样的 15 秒超时。
- `live.rs` / `live_web.rs`：`UiUpdate` 增加 `SessionLoading`、`SessionLoadFailed`；`open_and_publish` 先显示加载态，再用 `retry_async` 重试，成功后发 Snapshot 并清掉加载态。`AppView` 增加 `session_loading`，对话区在加载当前会话时显示转圈和「正在加载对话… / Loading conversation…」。
- `sw.js`：`CACHE_NAME` 升到 `kith-shell-v2`；`/pkg/*` 改为缓存优先，其他壳路径仍网络优先并缓存兜底；新增 `message` 监听，页面启动时把资源版本发给 Service Worker，清理旧的 `?v=` 条目（`index.html` 已同步发送 `kith-shell-version`）。
- 测试：`crates/kithd/tests/web_static.rs` 更新缓存头断言，新增预压缩 `.br`/`.gz` 的服务测试；新增 `crates/kithd/tests/compression.rs` 覆盖 JSON 压缩和 SSE 不压缩；`just ci` 通过（Fedora）。
- 文档同步：`CHANGELOG.md` 中英文 `Unreleased`、`docs/web.md`、`docs/architecture.md` §20、`TASKS.md`（K-260 移入归档，统计更新）与本文。
- 范围调整：K-260 拆分出 K-263（会话快照精简、客户端缓存与历史分页；实测 `entries[].text` 只占快照 0.3%，不做重复文本去重；图片不内联等有图片后再做）和 K-264（wasm-opt）；新增 K-265（长会话渲染优化）。K-148 备注注明压缩与缓存已并入 K-260。本机实测 668 条消息的会话快照 5.3 MB（thinking 3.34 MB、tool_result 1.83 MB、图片 0），本机响应 30–80 ms，gzip 后 1.5 MB。

### 完成并归档 K-259（配置并发更新）

- `kithd::with_config_lock` 按 `KITH_HOME` 划分写锁，`config.toml`、`providers.toml`、`credentials/api-keys.toml` 的读改写和 provider 注册表重建都在锁内完成：owner 配置保存、provider 保存 / 删除、模型刷新、OAuth 刷新、Web 搜索 key 写入全部经过同一把锁；注册表在同一临界区重建并生效，不会被旧配置覆盖。
- `PUT /v1/config` 改为提交 `{ previous, config }`（`kith_protocol::config::SaveConfigRequest`）：`previous` 是客户端上次读到或最近一次保存的完整配置，与磁盘不一致返回 409（`error-conflict`）。CLI（`kith memory`、`kith sandbox`）、桌面端和 Web 端都改为发送该结构；界面用 `config_base` 记录服务端确认的快照，编辑只改 `config`。
- 新增确定性回归测试：锁串行化（测试钩子暂停持锁方）、并发 `PUT /v1/config` 与 `PUT /v1/providers` 不丢更新且注册表一致、旧快照 409、`failed_proxy_reload` 等既有测试按新签名更新。
- 文档同步：`reference.md` §1、`architecture.md` §11.2 / §19 / §20、`data-model.md` §7、中英 `CHANGELOG.md`、`TASKS.md`（K-259 移入归档，共 270 个，done 211，todo 40，后续 36 个）与本文。
- 新增 K-260 / K-261 / K-262（PWA 性能、工具结果状态、PWA 长消息溢出），统计随之更新。

---
