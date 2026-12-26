# Kith 进度日志

> 最新的在最上面。每完成一项工作，在顶部加一条：日期、做了什么、做了哪些决定、下一步。
> 接手先读下面的「当前状态」（不超过 10 行的现状，不放已完成任务清单），再看 [`TASKS.md`](TASKS.md)。本文只留最近两天的日志，更早的按日期段原文移到 `archive/`：[2026-12-23](archive/PROGRESS-2026-12-23.md)、[2026-12-22](archive/PROGRESS-2026-12-22.md)、[2026-12-18 至 2026-12-21](archive/PROGRESS-2026-12-18_21.md)、[2026-12-17](archive/PROGRESS-2026-12-17.md)、[2026-12-16](archive/PROGRESS-2026-12-16.md)、[2026-12-09 至 2026-12-15](archive/PROGRESS-2026-12-09_15.md)、[2026-12-06 至 2026-12-08](archive/PROGRESS-2026-12-06_08.md)。日志里的章节引用是写日志时的编号，之后 ROADMAP 和 architecture 做过重排，不再逐条回改。时间用 Asia/Singapore（UTC+8）。

## 当前状态（2026-12-25）

**在哪里**

- 方向和里程碑见 [ROADMAP](ROADMAP.md)，任务统计见 [TASKS](TASKS.md)（共 285 个，done 227，doing 5，todo 33，blocked 7，canceled 12），组件现状见 [architecture §20](../architecture.md#20-组件一览现状目标与任务)。M4 进行中。
- K-260–K-273 与 `kithd` 本地时间日志已提交；Johnny 确认 CI 通过、macOS / Windows / Linux 原生编译通过，安装和各平台使用没有问题。K-148 随 K-260 与 K-264 完成而关闭。
- 最新发布的预发布版是 [v0.1.0-alpha.8](https://github.com/johnny0x38e/kith/releases/tag/v0.1.0-alpha.8)。工作区版本号已升到 `0.1.0-alpha.14`，alpha.9–alpha.13 没有打标签；之后的改动都记在 `CHANGELOG.md` 的 `## [Unreleased]`。

**下一步**

1. K-276–K-279 待本机验证，K-275 待在 GNOME 和 Windows 上对比图标大小；K-181 已完成（Windows 需在 CI/Windows 上验证），接下来做 K-180。

**阻塞**：没有。

---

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

## 2026-12-24

- 修复新会话默认模型不生效：`active_model_spec` 里设置页默认（`config.model.default`）此前排在 providers 默认之后，现改为优先，与服务端建会话的取值一致。

- 对话内文档标签与文件右键菜单支持外部应用打开：本机直接打开、远程经 `Browse::Download` 下载后打开；`is_local_desktop` 改看当前服务是否远程，产物路径优先会话根目录相对路径，打开前校验存在。详见 architecture 变更条目。

- 文件面板默认展示 git 忽略文件、隐藏点文件，底栏筛选菜单里是显示隐藏文件、显示已忽略文件两个勾选项（非默认时图标带圆点）；本地走 walker 开关，远程由服务端全量返回并标记 `ignored`/`is_hidden`、客户端过滤；`.git` 永不列出。修复远程文件树 `receive` 把服务端 `ignored` 重置为 `false` 导致远程开关不生效的问题，并补回归测试。

- Windows 文件树根路径在 `FileTree::set_root` 入口剥离 `\\?\` 前缀后再展示（复用 `kith_paths::strip_verbatim_prefix`），修复标题栏显示 `\\?\C:\...` 的问题。

### 对话详细程度统一

- 回合文件对比不完整（`complete=false`）且没有文件时，不再在对话里显示「0 个文件已更改」卡；右侧「变更」的自上回合视图按无变更处理（保留手动场景下有文件的部分对比提示不变）。

- 桌面通知统一：轮次完成时机（从不 / 仅在未聚焦时 / 始终，窗口激活即聚焦）加权限、问题开关取代单一 `notifications` 开关（旧 `false` 映射为从不）；本机与远程服务统一走系统通知并可点击跳转到对应会话；左下角浮动提醒卡删除，待处理计数保留在侧栏页脚与服务菜单。
- Artifacts 采集范围收窄：只自动收集新建交付物（文档、图片、媒体、表格、归档、独立页面/数据文件），代码与配置等普通文件改动只进变更视图，回复链接停收；同一交付物被重新生成时记录归属最新工具调用。调研依据见 [artifacts-definition](../research/artifacts-definition.md)。
- 展开的过程块内每行工具补上本行耗时，放在状态和徽章之后、箭头之前：运行中实时读秒，结束后定格；不足 1 秒的已完成调用不显示本行耗时。查阅分组展开后的子行同样显示。已结束思考的中文标签由「思考」改为「已思考」，标题行的整段累计耗时保持不变。

- 对话详细程度只决定过程汇总块的默认展开状态。详细与简洁共用同一套卡片结构：包括仅含思考的段落，展开时显示折叠的思考行，折叠后实时思考不再显示在卡外。
- 删除详细模式的无工具旁路渲染和折叠时的实时思考外泄分支。已结束的思考文本只在思考行手动展开后显示，并且只出现在展开的汇总块内。
- 扩展简洁模式思考测试，覆盖详细模式清理手动状态后的同构折叠与展开。同步更新设计、用法说明和变更日志。

### 弹窗布局

- 弹窗默认宽 600px。表单滚动区域为焦点描边留出空间，滚动条距右边框内缘 2px。
- MCP 服务器和权限规则的表单复用服务弹窗的标题行，标题和关闭按钮沿正文的左右边缘对齐。
- 限制表单弹窗的高度。正文可滚动，底部操作固定，权限规则可连续添加多行。
- 拉开弹窗标题、正文和操作区的间距。自定义服务商的协议类型与 MCP 连接方式共用左侧标签、右侧下拉框的布局。
- 模型参数按上下文与协议、思考能力和其他能力分组。思考档位分行排列。

### 设置操作改用弹窗

- 新增自定义服务商和模型、配置模型参数、编辑记忆、新增与编辑 MCP 服务器、编辑权限规则和查看远程登录二维码移入弹窗。记忆、MCP 服务器和权限规则的删除先确认。MCP 列表用铅笔按钮打开编辑弹窗。

### 服务表单校验

- 桌面和本机 Web 的服务弹窗使用输入组的无效状态，点击测试或保存时定位到地址或令牌字段，字段下方显示校验原因。

### 设置页窗口底角

- 移除双栏设置页外层的矩形背景，保留导航栏和内容栏各自的圆角背景。

### 变更面板标题和空状态

- 「未提交」和「自上回合」共用「变更」标题栏，空列表、缺少 Git 状态和尚无已结束回合时使用居中占位。

### 对话折叠、记忆确认和多服务提醒

- 简洁模式默认折叠实时和已结束的思考。记忆确认卡按提议发出时的消息位置展示，处理后保留在原处，重新打开会话时从持久事件恢复位置。
- 桌面端切换服务时持续接收各服务的汇总事件。其他会话的回合结束和待处理请求会在窗口前台显示提示，失焦时发送系统通知。服务提醒可跳到等待权限、提问或记忆确认的会话。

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
