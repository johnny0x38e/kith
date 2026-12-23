# Kith 进度日志

> 最新的在最上面。每完成一项工作，在顶部加一条：日期、做了什么、做了哪些决定、下一步。
> 接手先读下面的「当前状态」（不超过 10 行的现状，不放已完成任务清单），再看 [`TASKS.md`](TASKS.md)。本文只留最近两天的日志，更早的按日期段原文移到 `archive/`：[2026-12-18 至 2026-12-21](archive/PROGRESS-2026-12-18_21.md)、[2026-12-17](archive/PROGRESS-2026-12-17.md)、[2026-12-16](archive/PROGRESS-2026-12-16.md)、[2026-12-09 至 2026-12-15](archive/PROGRESS-2026-12-09_15.md)、[2026-12-06 至 2026-12-08](archive/PROGRESS-2026-12-06_08.md)。日志里的章节引用是写日志时的编号，之后 ROADMAP 和 architecture 做过重排，不再逐条回改。时间用 Asia/Singapore（UTC+8）。

## 当前状态（2026-12-23）

**在哪里**

- 方向和里程碑见 [ROADMAP](ROADMAP.md)，任务统计见 [TASKS](TASKS.md)，组件现状见 [architecture §20](../architecture.md#20-组件一览现状目标与任务)。M4 进行中。K-268、K-269 已完成并通过 CI。Command Code 支持会话请求头，对话过程汇总块、差异审核、提示卡片和设置页已更新。
- 最新发布的预发布版是 [v0.1.0-alpha.8](https://github.com/johnny0x38e/kith/releases/tag/v0.1.0-alpha.8)。工作区版本号已升到 `0.1.0-alpha.11`，alpha.9 没有打标签；之后的改动都记在 `CHANGELOG.md` 的 `## [Unreleased]`。

**下一步**

1. 12 月 22 日的 K-240、K-242 和同批界面改动已由 Johnny 验收通过；K-260、K-261、K-262 已完成并等待验收，K-269 的界面体验也待验收。近期执行队列按 K-260、K-261、K-262（验收）→ K-223 → K-090 → K-181 → K-180 推进。远程打开会话慢的后续在 K-263（快照精简、客户端缓存与历史分页）和 K-265（长会话渲染优化）。

**阻塞**：没有。

---

## 2026-12-23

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

## 2026-12-22

### 本批改动与验收

- K-240 记忆更新与确认：`[memory] write_mode` 默认询问，回合结束与压缩前可新增 / 更新 / 删除记忆，对话内确认后写入；记忆工具写入与 CLI 审批同步跟随三档。
- K-242 上下文用量与缓存命中率：输入框上下文占用环与分类 token 面板，设置页和 `kith usage` 写出缓存命中率；上下文窗口跟发现到的模型上限。
- 会话工具行改为动作行，连续查阅可折叠；回合结果卡片默认列出五个文件并支持展开、审核打开全部差异与上一个 / 下一个切换；「变更」列表、内容标签右键菜单、输入框描边与托盘底色、雪白深色开关对比度和待办托盘标题高度一并调整。
- 文档同步：`CHANGELOG.md`、`architecture.md` §6 / §9.5 / §10 / §12 / §14.3 / §16 / §20、`data-model.md` §5 / §7、`design.md`、`reference.md`、`usage.md`、`web.md`、`ROADMAP.md` §2.0.1 / §2.1、`TASKS.md` 与本文。
- K-240、K-242 与本批其余界面改动均由 Johnny 验收通过；K-240、K-242 随提交 `fe35363` 归档为 done。

### 待办托盘标题高度

- 仅有待办时，标题行改为与待办条目同高，去掉标题上下和托盘顶部的额外内边距。折叠按钮收成 24px。
- Johnny 于 2026-12-22 验收通过。

### 输入框描边与托盘底色

- 输入框和外托盘去掉投影。聚焦描边改为实色 `border-focus`。有托盘或草稿底栏时，外框改用 `layer-02`，浅色输入框保持白色，深色输入框用页面底色。
- Johnny 于 2026-12-22 验收通过。

### 结果卡片悬停圆角

- 结果卡片最后一行悬停时，底角改成与卡片相同的 12px 圆角，不再露出直角。
- Johnny 于 2026-12-22 验收通过。

### 输入框外托盘

- 有上方托盘或草稿底栏时，阴影改画在外框上，内层输入框不再投影。深色下内层改用页面底色。底栏左右与输入框工具栏对齐，底边只留外框内缩。
- Johnny 于 2026-12-22 验收通过。

### K-240 记忆更新与确认

- Johnny 确认用询问 / 自动 / 关闭取代 2026-12-18 的直接生效，默认询问。回合结束和压缩前都会提取，可新增、更新、删除。明确的记忆工具写入也跟随这三档。
- Johnny 于 2026-12-22 验收通过；K-240 已归档为 done。

### 雪白深色开关对比度

- 雪白深色的主色接近白色，开启开关的轨道和滑块原先都是浅色，滑块看不清。滑块改为深色，关闭态轨道略提亮，与炭墨深色一致。
- 琥珀、鸢尾深色的开启滑块也改成深色。测试检查开启时滑块与主色的对比度。
- Johnny 于 2026-12-22 验收通过。

### 未提交列表对齐自上回合

- 「未提交」顶栏改成与「自上回合」相同：文件数和合计增减行数，刷新按钮仍在右侧。
- 文件行尾显示该侧（暂存或未暂存）的增减行数。Git 状态接口补上这些行数；二进制或过大文件不显示。
- Johnny 于 2026-12-22 验收通过。

### 结果卡片最多显示五个文件

- 回合结果卡片默认最多列出 5 个文件，多出的收成「··· 再显示 N 条」，点击展开，再点收起。审核仍打开该回合全部文件。
- 卡片标题「N 个文件已更改」改用次要文字色，与文件名区分。
- Johnny 于 2026-12-22 验收通过。

### 内容标签右键关闭菜单

- 内容标签右键可关闭、关闭其他、关闭左侧、关闭右侧、关闭全部。没有可关对象时，对应项不可用。
- Johnny 于 2026-12-22 验收通过。

### 回合审核打开全部差异

- 结果卡片的「审核」打开该回合全部文件的差异标签，并停在第一个文件。
- 「审核」改成差异图标按钮，悬停仍提示「审核」。
- 多于一个文件时，差异页顶部显示上一个、下一个和「当前 / 总数」。点卡片里的某一行仍只打开该文件，同样可以切换。
- Johnny 于 2026-12-22 验收通过。

### 变更面板列表对齐

- 「未提交」顶栏只显示非零的新增、修改、删除，刷新按钮仍在右侧。
- 「自上回合」改用与「未提交」相同的行：状态字母、文件名、目录；行尾保留该文件的增减行数。顶栏显示文件数和合计 `+/-`，不再重复「自上回合」。
- Johnny 于 2026-12-22 验收通过。

### 回合文件卡片与变更列表

- 对话区回合结束后的文件列表改成卡片：标题写更改了几个文件，右侧可审核，每行显示文件名和增减行数。
- 上一回合的文件卡片在下一条用户消息前结清，不再因为条目对不上而掉到对话底部。对不上 `prompt_entry` 时，按用户消息顺序补挂。
- 对话区和右侧「变更」的「自上回合」都不再显示「第 x 回合」和「可能包含会话外的修改」。「自上回合」改成与文件列表相近的行：文件名加增减行数。
- Johnny 于 2026-12-22 验收通过。

### 会话工具行改为动作展示

- 详细模式工具行改为阅读、探索、列出、运行、打开、交给等动作加对象；连续 `read` / `glob` / `grep` 合成「查阅」，默认折叠。文件卡片默认只显示路径和增减行。展开按类型显示结果，原始参数放在「原始数据」。分类器徽章只在拦截时出现。
- 简洁模式分组改称「步骤」：进行中显示当前动作，结束后摘要查阅、运行和改动。详细模式保留思考滚动窗口。Johnny 确认用词后开始实现，并确认验证通过。
- 随后去掉「步骤」，简洁模式结束后直接写摘要。探索结果改为「4 处」。运行成功不再显示「退出 0」，非 0 才写出退出码。
- 详细模式把同一段里的思考、工具行和文件卡片收成一组，组内间距 4，避免散落在对话列里。
- 折叠且仍在运行的工具行、查阅行、文件卡片和简洁摘要，动作文字加微光渐变，不加转圈。
- 运行中的行改为整句当前动作，例如「正在阅读 chat.rs」，微光对比和扫过宽度与「思考中」对齐，避免只在两字动词上几乎看不出。Johnny 于 2026-12-22 验收通过。
- 同步更新 `design.md`、`usage.md`、`architecture.md` §14.3 / §20 和中英 `CHANGELOG.md`。

### 完成并归档 K-258

- Johnny 已验收出站代理设置，并明确确认完整 `just ci` 通过；K-258 移入[归档](archive/TASKS-done.md)，记为本次提交。新增 K-259 跟踪代理、服务商与 OAuth 配置并发读改写和 registry 覆盖，以及旧客户端快照范围，要求确定性回归测试。
- 统计：共 267 个，done 208，doing 0，todo 40，blocked 8，canceled 11。近期执行队列不变。

### K-258 出站代理设置实施中

- 当前服务设置增加出站代理 URL，留空保留默认代理发现；手动 URL 禁止凭据。模型服务商、ChatGPT OAuth、联网工具和远程 HTTP MCP 接入代理，已有 MCP 连接须重连后才读取新设置；`web_fetch` 的代理 DNS 安全边界见 [architecture §19](../architecture.md#19-安全边界)。同步更新 `data-model.md`、`architecture.md` 和中英 `CHANGELOG.md`。
- K-258 标为 doing，保留任务原有顺序。统计：共 266 个，done 207，doing 1，todo 39，blocked 8，canceled 11。实现及测试尚待验证，本次未运行测试。

### 完成并归档 K-238

- **K-238**（`5d6b8e6`）：macOS 桌面端「设置 → 关于」新增「命令行工具」卡片，可把 `Kith.app/Contents/MacOS/kith` 软链到 `/usr/local/bin/kith` 或 `~/.local/bin/kith`；Server 安装脚本 `install.sh` / `install.ps1` 增加交互式确认和首次安装后启动服务的询问，支持 `--yes` / `--start` / `--no-start`（Windows `-Yes` / `-Start` / `-NoStart`）与无 TTY 静默安装，`install.sh` 从 `/dev/tty` 读取输入。同步更新 `README.md`、`reference.md`、`architecture.md` §20 与 `CHANGELOG.md`。
- K-238 移入[归档](archive/TASKS-done.md)。统计：共 265 个，done 207，doing 0，todo 39，blocked 8，canceled 11。近期执行队列剩 4 个：K-223、K-090、K-181、K-180。

### 文档对齐进度

- 补上 `8143a23`（iPhone PWA 体验改进与登录页重做）和 `dac154b`（琥珀、鸢尾、雪白三套主题配色，侧栏底部间距，右侧面板底栏筛选，移动端单行胶囊输入栏与安全区修正）对应的文档：`CHANGELOG.md` 中英 `[Unreleased]`、`data-model.md` 的 `accent_color`、`architecture.md` §14.3 与 §20、`design.md` 新增「移动端外壳」并写明右侧面板底栏、`web.md` 与 `auth.md`、`usage.md`。工作区版本号已随 `dac154b` 升到 `0.1.0-alpha.10`。
- 本文 2026-12-18 至 2026-12-21 的日志原文移到 [archive/PROGRESS-2026-12-18_21.md](archive/PROGRESS-2026-12-18_21.md)。ROADMAP §2.9 记下 alpha.9 未打标签、版本号已到 `0.1.0-alpha.10`；§4 移除已完成的 K-255。

### 完成并归档 K-241

- **K-241**（`4ebee94`）：对话消息可复制原文；助手回复按保存的 Markdown 文本复制。引用会把消息按行加上 `>` 后写入输入框，并保留已有草稿。同一提交还合入了回合文件比较、对话详细/简洁展示和回合统计。合并后 `just ci` 通过。同步更新 `architecture.md` §14.3 与 §20。
- K-241 移入[归档](archive/TASKS-done.md)。统计：共 265 个，done 206，doing 0，todo 40，blocked 8，canceled 11。
- 下一步：按 K-238 推进。

### 完成并归档 K-212

- **K-212**（`79079b7`）：新增会话产物记录，覆盖 `edit` / `write`、`shell` 与插件生成的文件，以及对话中的链接。左侧 Artifacts 页汇总全部会话，对话内和右侧面板显示当前会话或本项目产物；本机可外开文件、在文件夹中显示并进入所属会话，Web 与远程连接提供预览和下载。中文界面保持 Artifacts 这一名称。空列表改用 GPUI Kit `Empty`，圆角、tooltip 和 placeholder 按现有界面尺度统一。`just ci` 全部通过。同步更新 `CHANGELOG.md`、`architecture.md` §14.3 与 §20、`design.md`、`data-model.md` 与 `reference.md`。
- K-212 移入[归档](archive/TASKS-done.md)。统计：共 265 个，done 205，doing 0，todo 41，blocked 8，canceled 11。
- 下一步：按 K-238 推进。

### K-212 Artifacts 验收反馈

- 按 Johnny 验收意见改 Artifacts：中文侧栏和页面标题保持 Artifacts；「打开所属会话」不再被整行点击抢走，改为真正进入该会话；本机增加「在文件夹中显示」，用系统文件管理器打开产物所在目录；聚合页、右侧列表和对话内条目按现有列表与设置页样式重排。
- 空列表和空面板改为 GPUI Kit `Empty` 占位：右侧 Artifacts / 变更 / 任务 / 文件、聚合页、设置卡片、命令面板、模型选择、会话对话框和远程目录选择都换成图标加短标题，不再用手写说明句。
- 文档更新了 `CHANGELOG.md`、`architecture.md` §14.3 与 `design.md`。验证尚未跑，等 Johnny 选择在 Mac、Fedora 或自行执行。
- 圆角收成按用途选用的角色常量：标签 4px，控件和列表行 8px，卡片、浮层、对话框和气泡 12px。视图不再为同一数值保留多组别名。同步更新 `design.md`、`AGENTS.md`、`CHANGELOG.md` 与 `architecture.md`。
- 所有 tooltip 统一为 Kith 说明样式（12px、次要文字色）。按钮和复制控件不再使用 GPUI Kit 默认 tooltip。同步更新 `design.md` 与 `CHANGELOG.md`。
- 输入框 placeholder 统一改用 `text-faint`。gpui-kit 用 `muted.foreground` 画占位文字，启动和换主题后把它调成最弱文字色；界面里的次要文字改读 `text_muted`，避免一起变浅。同步更新 `design.md` 与 `CHANGELOG.md`。

### 完成并归档 K-239

- **K-239**（`dddeed1`）：在 `kith-paths` 新增 `strip_verbatim_prefix`，剥离 Windows 盘符与 UNC 路径的 `\\?\`（及 `//?/`）扩展路径前缀，并接入 `kith-tools` 的 `shell`、`kith-sandbox` 的 `plan` / Windows 受限进程启动、`kith-core` 的 `checkpoint`、`kithd` 的 `git` 与插件/MCP 子进程工作目录；补充盘符、UNC、混合斜杠和边界单元测试；`just ci` 全部通过。同步更新 `CHANGELOG.md` 与 `architecture.md` §20。
- K-239 移入[归档](archive/TASKS-done.md)。统计：共 265 个，done 204，doing 0，todo 42，blocked 8，canceled 11。
- 下一步：按 K-238 → K-212 推进。

### 归档 K-246、K-247、K-078 与 K-183

- Johnny 确认 K-246（桌面端一键打开 Web 端与快速登录链接）、K-247（Tailscale 跨网与公网访问集成）与 K-078（PWA 静态壳与独立移动端外壳）均验收通过，连同此前已实现的 K-183（Web 端文件树与文件预览读取接口）一并移入[归档](archive/TASKS-done.md)，对应实现提交 `ff3cc63`、`c5c167b`、`e5cee74`。
- 同步更新 `TASKS.md`、`ROADMAP.md` §0.3 和 `architecture.md` §20。统计：共 265 个，done 203，doing 0，todo 43，blocked 8，canceled 11。
- 下一步：按 K-238 → K-239 → K-212 推进。

### K-078 PWA 与移动端布局、MCP/Skill 体验改进与石英主题

- **PWA 与独立移动端布局（K-078，doing）**：新增 `manifest.webmanifest`、PWA 图标与手写静态 `sw.js`（仅缓存静态壳，严格绕过 `/v1/*` 与 SSE）；视口 `< 768px` 切换至独立的 `crates/kith-ui/src/mobile/` 外壳（单行顶栏、抽屉式会话与右侧栏、可展开紧凑输入栏、两段式设置页），不与桌面 Web 强耦合；修复 iOS Safari 独立 PWA 顶部渐进模糊、键盘收起与图标显示。剩余 Web Push 长任务推送与 K-118 真机输入法验证。
- **MCP 与 Skill 体验改进**：全局 `~/.kith/mcp.json` 服务默认启用且默认 `load = "eager"`（保留显式 `"load": "on_demand"` + `"description"` 选项，项目 `.kith/mcp.json` 仍默认关闭）；`headers`/`env` 保存与解析时拒绝明文令牌与空白字符；设置页展示插件启动报错；强化 `# Available Skills` 系统提示词。工具粒度自动按需检索记为 `K-257`。
- **新主题与测试修复**：新增第 5 套应用主题 `Quartz`（石英，纯白浅色 + 深岩暗色）；修复 `services.rs` clippy 告警及 `i18n_keys` 测试里的未使用旧 key 与元素 ID 误判。
- 测试验证与 CI 通过。统计：共 265 个，done 199，doing 3，todo 44，blocked 8，canceled 11。
