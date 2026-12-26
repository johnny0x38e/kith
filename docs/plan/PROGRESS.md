# Kith 进度日志

> 最新的在最上面。每完成一项工作，在顶部加一条：日期、做了什么、做了哪些决定、下一步。
> 接手先读下面的「当前状态」（不超过 10 行的现状，不放已完成任务清单），再看 [`TASKS.md`](TASKS.md)。本文只留最近两天的日志，更早的按日期段原文移到 `archive/`：[2026-12-24](archive/PROGRESS-2026-12-24.md)、[2026-12-23](archive/PROGRESS-2026-12-23.md)、[2026-12-22](archive/PROGRESS-2026-12-22.md)、[2026-12-18 至 2026-12-21](archive/PROGRESS-2026-12-18_21.md)、[2026-12-17](archive/PROGRESS-2026-12-17.md)、[2026-12-16](archive/PROGRESS-2026-12-16.md)、[2026-12-09 至 2026-12-15](archive/PROGRESS-2026-12-09_15.md)、[2026-12-06 至 2026-12-08](archive/PROGRESS-2026-12-06_08.md)。日志里的章节引用是写日志时的编号，之后 ROADMAP 和 architecture 做过重排，不再逐条回改。时间用 Asia/Singapore（UTC+8）。

## 当前状态（2026-12-26）

**在哪里**

- 方向和里程碑见 [ROADMAP](ROADMAP.md)，任务统计见 [TASKS](TASKS.md)（共 285 个，done 228，doing 5，todo 32，blocked 7，canceled 12），组件现状见 [architecture §20](../architecture.md#20-组件一览现状目标与任务)。M4 进行中。
- K-260–K-273 与 `kithd` 本地时间日志已提交；Johnny 确认 CI 通过、macOS / Windows / Linux 原生编译通过，安装和各平台使用没有问题。K-148 随 K-260 与 K-264 完成而关闭。
- 最新发布的预发布版是 [v0.1.0-alpha.8](https://github.com/johnny0x38e/kith/releases/tag/v0.1.0-alpha.8)。工作区版本号已升到 `0.1.0-alpha.14`，alpha.9–alpha.13 没有打标签；之后的改动都记在 `CHANGELOG.md` 的 `## [Unreleased]`。

**下一步**

1. K-276–K-279 待本机验证，K-275 待在 GNOME 和 Windows 上对比图标大小；K-180 已完成（Windows 端以 CI 为准）。

**阻塞**：没有。

---

## 2026-12-26

- K-180（`a0e4fb5`、文档 `9afde0e`）完成：进程插件、本地 stdio MCP server 和内置 MCP HTTP 适配器的子进程，在全局沙箱开关打开时经 `kith_sandbox::plan_plugin` 启动，策略与 `shell` 相同。可写根是所有已登记项目根、共享 workspace、插件自身目录和临时目录；`KITH_HOME` 不再整树隐藏，只掩码 `credentials`、`data/database`、`providers.toml`、`config.toml` 和 `~/.ssh` 等，bubblewrap / Seatbelt 用 `allow_subpaths` 在掩码后回绑可写根。网络跟随全局设置，MCP HTTP 适配器例外。状态在 `PluginSummary.sandbox`（`GET /v1/plugins`）和 `kith plugin list` 行尾可见；开关关闭时行为与之前一致并报告 `[sandbox] off`。`just ci` 全部通过（含 `lint-desktop`、`lint-wasm`、`test-ui`），插件沙箱集成测试在本机以 `[sandbox] on (linux bubblewrap+landlock+seccomp, network restricted)` 验证。文档已同步 architecture §7.6 / §9 / §20、`research/os-sandbox.md`、`ROADMAP.md` 和中英 `CHANGELOG.md`。

## 2026-12-25

- K-181（`0993a63`）完成：`kith-sandbox` 新增 `reparse` 模块，Windows helper 赋权前扫描可写根，发现符号链接或目录 junction 解析到所有可写根之外就拒绝启动命令；只指向根内的链接放行；扫描不可读也拒绝。网络强制不提升权限做不到，保持 `network not enforced`，结论写进 [research/k-181-windows-sandbox.md](../research/k-181-windows-sandbox.md)。`just ci` 通过（Linux，Windows 端以 CI 为准），新模块 4 个单测在 Linux 通过。
- K-279 将工作区空白点击处理扩展到其他输入框。K-276 恢复原底栏高度和分隔线位置，K-278 将用户与模型之间的间距加到 40px。由 Johnny 在本机验证。
- K-276–K-278 合并「变更」和「文件」面板的搜索与筛选，恢复桌面布局中的权限模式按钮，按说话人切换调整对话间距。补充底栏布局、权限入口和间距测试，由 Johnny 在本机运行。

- K-275 调整 Linux 启动器、X11 窗口与 Windows 应用图标的透明留白，保留 macOS 和 Web 原有尺寸。由 Johnny 运行检查并在目标平台确认显示效果。

- K-274（`7dd05a4`）统一设置表单、服务连接和对话中的错误提示，支持选中部分文字或复制完整诊断。Johnny 确认 `just ci` 通过。

- 优化历史分叉与文件检查点弹窗（限高可滚动、序号/文件数与时间、`GitFork` / `RotateCcw` 30×30 图标按钮）；对话消息下方增加分叉与检查点直达回退按钮；新增 `POST /v1/sessions/{id}/edit` 与 `Store::rewind_session_before`，支持就地编辑历史用户消息、原地切换 `leaf_entry_id` 重开分支（旧分支保留、保留原图、可选「回退文件并发送」）。同步更新 `docs/reference.md`、`docs/design.md` 和中英 `CHANGELOG.md`，按 `AGENTS.local.md` 等待 Johnny 选择验证方式。

- 修复命令面板与弹窗在开启透明度/背景图时变透以及 Linux 客户端自绘窗口打开弹窗露直角的问题：命令面板、`titled_dialog` 与 `open_alert_dialog` 显式使用不透明 `theme.background`，仅原生侧栏毛玻璃时清空 `tokens.background`；在 `theme.rs` 通过 `redirect_modal_overlay` + `ModalOverlayPlugin` 将模态遮罩改画到 `#root` 内并带 `window_corner_radii`。同步更新 `docs/design.md` 和中英 `CHANGELOG.md`。

- 修复侧栏底部其他服务「会话出错」提示无法关闭的问题：在 `ui_prefs.rs` 新增 `dismissed_session_errors`（记录服务键、会话 ID 与 `last_event_seq` / `updated_at` 戳），提示卡片支持点 `×` 直接忽略，打开对应出错会话时自动标记已读，并跨重启持久化到 `ui.json`；同一会话出现更新的错误事件时重新提示，会话恢复或删除服务后自动清理。同步更新 `docs/design.md`、`docs/architecture.md` 和中英 `CHANGELOG.md`。

- 新增「晴云」（Cloud）主题配色（11 套浅深配色，深色主区保持 `#202020`、侧栏 `#282828`、蓝色强调 `#2589e8`）。新增 `crates/kith-ui/src/wallpaper.rs` 管理本机/浏览器背景图片（魔数校验、原子写入与清理），并在 `ui_prefs` 与 `设置 → 外观与布局 → 背景` 中加入左侧栏透明度（默认 100%，降低时桌面端启用 `WindowBackgroundAppearance::Blurred`）、背景图片选择/移除和可读性遮罩（85% / 75% / 65% / 55%）。通过 `ThemeToken::new` 仅清空 `tokens.background` / `tokens.sidebar` 的渲染背景而保留不透明 `theme.colors.*`，避免破坏对比度和产生顶栏双层接缝；同步更新 `docs/design.md`、`docs/usage.md` 和中英 `CHANGELOG.md`。

- 统一对话元信息颜色与字号（复制/引用图标、`HH:MM`、分隔点与耗时/速度统一 `text_muted` / `text_ui_small`）。改进 Markdown 文件与产物预览排版（独立文档样式、标题层级、1.7 行高、表格横向滚动、YAML frontmatter 渲染），页头「已渲染」改为「预览」并换成双图标分段按钮，`设置 → 外观与布局` 新增 Markdown 默认视图（默认预览）和预览宽度（默认 700 px / 全宽）。同步更新 `docs/design.md`、`docs/usage.md` 和中英 `CHANGELOG.md`。

- 对话消息、侧栏会话时间与侧栏排序分组：SQLite `entries.created_at` 经 `kith-core`（`rebuild_branch_timed`）、`kith-store`（`load_branch_entries_timed` / `load_branch_timed`）、`kith-protocol`（`HistoryPrompt.created_at` / `HistoryPage.message_timestamps`）、`kithd` 与 `kith-client`（`EntrySummary.created_at` / `SessionSnapshot.message_timestamps`）透传，不改 `Message`。新增 `crates/kith-ui/src/time_fmt.rs` 统一本地时区捕获与格式化（桌面启动前捕获、Web 取浏览器时区偏移，迁移产物/归档/等宽数字）。对话区常显 `HH:MM`（悬停完整时间）、加自然日分隔线、历史导航预览加时间。侧栏单行右侧显示相对时间（每分钟刷新，测试不启定时器），「添加项目」旁新增「排序与分组」（按项目/按时间/不分组，最近活跃/创建时间/名称，升降序，非默认带圆点，持久化到 `ui_prefs`），分组超过 6 条折叠为「再显示 N 项」/「收起」。同步更新 `docs/design.md`、`docs/usage.md` 和中英 `CHANGELOG.md`。

- 完成 K-090（`5cef146`）：Auto 模式分类器现在复核 subagent 委派与返回，委派 `Block` 直接拒绝，返回 `Block` 只在 `SubagentResult.warning` 中警告；Ask / Beast 不跑分类器。`task` 支持可选 `resume: child_session_id`，从持久化子会话历史续跑一个 turn，`SessionStore::load_child_session` 由 `kith-store` 实现。测试覆盖委派拒绝、返回警告、resume 续跑和错误路径；`just fmt-check`、`just lint` 与 `just test` 全部通过。K-090 移入归档，新用例见 `agent::tests` 与 `permission::auto::tests`。

- 思考和工具调用的读秒紧跟标题，右侧面板底栏增高 4px，左下角服务卡片改为单行，悬停可查看 `kithd` 版本。`just test-ui`、`just check-desktop` 和 `just fmt-check` 通过。

- 提交 2026-12-24 的一批改动：文件与变更面板底栏筛选和搜索、远程文件外部应用打开、通知与待处理状态统一、过程耗时位置调整、Artifacts 采集范围收窄、弹窗布局与设置操作弹窗化、默认模型取值修正、Windows 文件树路径前缀剥离。版本号升到 `0.1.0-alpha.13`。`just ci` 通过（Fedora，含 `lint-desktop`、`lint-wasm`、`test-ui`）。
- 文档同步：`architecture.md` §14.3 / §20、`design.md`、`usage.md`、`reference.md`、`data-model.md`、`ROADMAP.md` §2.9、中英 `CHANGELOG.md` 与本文。
