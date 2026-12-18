# Kith 进度日志

> 最新的在最上面。每完成一项工作，在顶部加一条：日期、做了什么、做了哪些决定、下一步。
> 接手先读下面的「当前状态」（不超过 10 行的现状，不放已完成任务清单），再看 [`TASKS.md`](TASKS.md)。本文只留最近两天的日志，更早的按日期段原文移到 `archive/`：[2026-12-16](archive/PROGRESS-2026-12-16.md)、[2026-12-09 至 2026-12-15](archive/PROGRESS-2026-12-09_15.md)、[2026-12-06 至 2026-12-08](archive/PROGRESS-2026-12-06_08.md)。日志里的章节引用是写日志时的编号，之后 ROADMAP 和 architecture 做过重排，不再逐条回改。时间用 Asia/Singapore（UTC+8）。

## 当前状态（2026-12-18）

**在哪里**

- 方向（2026-12-09 定，不再改变）和里程碑见 [ROADMAP](ROADMAP.md)，任务数和状态见 [TASKS](TASKS.md) 的统计表，组件现状见 [architecture §20](../architecture.md#20-组件一览现状目标与任务)。M0–M3.5 已完成（M3 剩 K-061、K-070），M4 进行中。
- 最新预发布版是 [v0.1.0-alpha.7](https://github.com/johnny0x38e/kith/releases/tag/v0.1.0-alpha.7)（网络搜索、系统代理与 TUN Fake-IP、Command Code 关闭思考参数、长思考停止修复、todo 恢复与 Auto 分类器按回合选模型）。之后的改动记在 `CHANGELOG.md` 的 `## [Unreleased]`（中英都写）；预发布数据约定见 [AGENTS.md](../../AGENTS.md) §3。

**下一步**（顺序见 [TASKS 的执行顺序](TASKS.md#任务统计与执行顺序)）

1. 先发 `v0.1.0-alpha.8`：`Cargo.toml` 版本已是 alpha.8，`CHANGELOG.md` 还缺 `## [v0.1.0-alpha.8]` 段，补上后手动跑 Prerelease workflow（prepare 步骤会校验版本串和该段标题）。拿到安装包后用 Windows 11 普通用户验收 K-224，再验收 K-216 至 K-222，再做 K-212（产物）；K-213 与 K-179 后台 shell 一起，排期未定。K-163、K-164 推迟。
2. 在桌面端试用 K-154 完成通知（macOS 需从应用包运行），按 [Beta 准入条件](ROADMAP.md#29-预发布与-beta-准入2026-12-14) 记录结果。沙箱后续 K-180、K-181。

**阻塞**：没有。K-088 的真实模型验收已通过（2026-12-18，真实账号 Auto 模式，未发现问题）。

---

## 2026-12-18

### README 重构与文档拆分

- README 只留简介、安装、快速上手、先决条件与启动、配置 API key、`kith` 常用命令和文档索引（194 → 129 行）。界面操作说明新建为 [`docs/usage.md`](../usage.md)，本地构建与打包排错新建为 [`docs/packaging.md`](../packaging.md)，[`AGENTS.md`](../../AGENTS.md) §4 文档地图同步补这两行。
- 修掉 README 里的错误和重复：预发布迁移从「指定新的 `KITH_HOME`」改为 `KITH_DATA_HOME`（数据库在 `<KITH_DATA_HOME>/database/`，只改 `KITH_HOME` 移不走），API key 和令牌路径改用 `<KITH_HOME>` 表示，模型页按钮名由不存在的「保存提供方」改为实际的「保存」；合并重复两遍的预发布不迁移、`kith doctor`、覆盖安装停 `kithd` 和 `wasm-bindgen` 安装步骤。
- 同步中英 `CHANGELOG.md` 的 `## [Unreleased]`。

### 提交与验收

- `deb6dd0` 一次性提交 102 个文件（+5561/−2000）并推到 `main`：用户目录与数据目录拆分、CLI 分层帮助与服务管理、Windows 沙箱与解释器选择、桌面草稿页与输入框托盘、核心提示词本地化、移除记忆复核流程、模型选择器信息与打包改进。
- K-088 真实模型验收通过：Johnny 用真实账号在 Auto 模式下验证按回合选模型，未发现问题，Auto 分类器相关任务解除阻塞。
- `just ci` 在 Mac 上通过，上面三项「待运行格式化、lint、测试与桌面/WASM 检查」已结清。带 Windows/macOS 安装包实测要求的验收项仍等 `v0.1.0-alpha.8` 的包。

### Agent 核心提示词修复与优化

- 修复 `kithd` 未接入 `kith-i18n` `prompt-core-system` 的问题，重写中英 `prompts.ftl` 核心与工作模式提示词，移除多用户时代遗留表述，明确工具选择优先级、并行只读调用、验证诚实性、破坏性操作确认、`todo`/`ask_user`/`task` 使用边界与防提示注入规则。
- `kith-core` 新增 `render_environment_block` 与系统提示词末尾的 `environment` 段（OS、UTC 日期、工作目录、项目范围与沙箱状态），由 `kithd` 每回合注入并随子代理继承，同时进入 `GET /v1/sessions/{id}/context`。
- 强化内置 `explore`/`general` 子代理提示词，并细化 `edit`、`shell`、`todo` 和 `task` 的工具描述。新增 `kith-core` 环境块单元测试与 `kithd` 会话系统提示词断言，同步 [architecture](../architecture.md) 和中英 `CHANGELOG.md`。
- 已在 Mac 上通过 `just ci`（2026-12-18）。

### 覆盖安装与本机版本切换

- `kithd` 新增 `--version` / `-V` 参数，并在 `packaging/package.sh` 的冒烟测试中校验。
- `kith-desktop` 启动探测本机 `kithd` 时读取 `/v1/version`，版本与桌面端不一致时先通过 `GET /v1/sessions`（新增 `running_sessions` 字段，并兼容按状态扫描）确认当前没有运行中会话，再停掉旧本机 `kithd`（优先用户服务，其次 `<data>/run/kithd.pid`）并拉起新版；有运行中会话、无法确认或连接远程服务时不重启。「设置 → 关于」同时显示客户端版本与已连接的 `kithd` 版本。
- `packaging/windows/kith.iss`、`packaging/install.ps1` 和 `packaging/install.sh` 在覆盖替换文件前先停止该安装目录中的 `kithd`，原为用户服务运行时覆盖完成后自动重新启动。同步 [README](../../README.md)、[reference](../reference.md) 和中英 `CHANGELOG.md`。
- 已在 Mac 上通过 `just ci`（2026-12-18）。

### 启动草稿页与输入框上下托盘（K-225）

- 未选中已有会话或点击新建会话时进入草稿态，主区把欢迎语和输入框整体垂直居中；输入框外框下方附着项目切换（含无项目和添加项目入口）与选中 Git 项目时的只读当前分支（新增 `GET /v1/projects/{id}/git-status`），发出首条消息时按所选项目、工作模式、权限模式和模型创建会话并隐藏底栏。本机与远程服务切换留在侧栏底部。
- 对话中输入框外框上方承载「消息」「待办」「任务」（运行中子任务）托盘：单类不显示标签栏，仅待办时默认折叠显示进度（如 `1/4`），多类共存时顶部显示小标签栏与右侧折叠开关，列表限高约 5 行并内部滚动。同步 [design](../design.md)、[reference](../reference.md)、[ROADMAP](ROADMAP.md)、[TASKS](TASKS.md) 和中英 `CHANGELOG.md`。
- 已在 Mac 上通过 `just ci`（2026-12-18）。

### Windows 11 沙箱启动报 1314（K-224）

- Windows 11 上开启沙箱时连 `echo hi` 都无法启动。helper 现在直接从自己的主令牌创建受限令牌，探测和执行走同一条启动路径。启动失败时的处理见[架构 §7.6](../architecture.md#76-os-沙箱k-097k-099)。
- 待运行 `just ci`。在 Windows 11 普通用户终端运行 `just test restricted_token`，检查子进程令牌、输出、退出码和写入范围。用新构建的服务开启沙箱，再在对话里执行 `echo hi`。若仍报 1314，记录错误中的调用者特权状态。

### Windows 自动选择命令解释器（K-222）

- `shell` 按[架构 §7.3](../architecture.md#73-shell-命令分析m1) 选择解释器。新增选择顺序、命令参数、中文输出和失败退出测试。
- 待运行 `just ci`，并在 Windows 上验收三种解释器、沙箱内执行和无可用解释器时的提示。

### 子进程不再弹出控制台窗口（K-221）

- Johnny 实测报告：Windows 上模型一调用 shell 工具就弹出 cmd 窗口。`kithd` 没有控制台，拉起的控制台程序（PowerShell、`git`、插件和 MCP server、沙箱 helper）会各自新建控制台。新增 `kith_paths::hide_console`，在 shell 工具、沙箱探测、`kithd` 的 Git 与插件进程、`kith-core` 检查点 Git 和桌面端启动计划任务处统一传 `CREATE_NO_WINDOW`；macOS 和 Linux 不变。`kith-paths` 补了一个 Windows 测试，确认管道输出照常。
- 待运行格式化、编译和测试。Windows 安装包环境里让模型连续调用 shell 工具、刷新 Git 状态、写检查点和启动插件，确认不再弹窗口。

### CLI 分层帮助与服务管理（K-220）

- 新增目标状态、设备令牌和口令命令。系统服务状态与 API 可用性分开查询。各级帮助支持中文、英文和示例，见[命令参考](../reference.md#3-命令行-kith)。
- 待运行 CLI 帮助、设备接口和服务状态测试。三个平台分别验收安装后手动启动、登录自启切换、日志跟踪和卸载。

### 用户文件与应用数据分开（K-219）

- 新增 `kith-paths` 和 `kith paths`，目录规则见[数据模型](../data-model.md#目录布局)。MCP 全局和项目各用一份 `mcp.json`，不读取旧清单。权限模式和审批规则保持原样。
- 待运行格式化、编译和测试。分别检查默认目录、只指定用户目录、同时指定两目录，以及后台服务重启和卸载。用临时目录验证，避免向个人目录写入测试数据。

### macOS 从 Dock 重开窗口（K-218）

- 首次启动与 Dock 重开共用窗口创建逻辑。快捷键只注册一次，重开后指向新窗口。新增窗口重开测试，待运行。
- 用 macOS 应用包关闭窗口后连续点击 Dock 图标，确认只出现一个窗口。重复几次，再检查命令面板和右侧栏快捷键。

### Windows 启动和桌面窗口栏（K-216、K-217）

- Windows 桌面入口改用 GUI 子系统，启动计划任务时隐藏控制台。Windows 和 Linux 的应用菜单与分栏工具分行显示，见[窗口栏决定](ROADMAP.md#214-桌面窗口栏2026-12-18johnny-确认)。
- 关闭按钮悬停时图标消失：gpui-kit 的 `TitleBar` 用 `danger` 作悬停底色、`danger_foreground` 作图标色，而 `kith.json` 把两者都填成强红。现在 `danger.foreground` 改为强红底上的前景（浅色白、深色 `#161617`），`danger.active.background` 改为强红按下档；Kith 自己的危险文字改用 `danger`，映射更新见[设计文档](../design.md#映射表)。
- 输入框上方的运行状态与「回到最新」浮层改用全圆角胶囊（`RADIUS_PILL`），与窗口栏搜索触发条一致，见[设计文档](../design.md#shapes)。
- 读秒宽度每秒抖动：秒数改用等宽数字（`tnum`）并补齐为两位数，0–99 秒浮层宽度不变，到 100 秒才加宽一次，见[设计文档](../design.md#typography)；`prompt_cards.rs` 新增读数变化时胶囊宽度不变的测试。
- 待编译和测试，`theme.rs` 新增两个主题下关闭按钮悬停与按下底色的对比度测试。Windows 10 用安装包分别在 kithd 已运行和未运行时从快捷方式启动，检查控制台、菜单、左右栏开关和搜索。两平台都要检查空白处拖动、双击最大化、窗口按钮和设置弹窗。Linux 还要检查系统绘制边框时是否重复显示窗口按钮。

### 发布 v0.1.0-alpha.7

- 版本 0.1.0-alpha.7；`CHANGELOG.md` 把 `## [Unreleased]` 的内容移入 `## [v0.1.0-alpha.7] - 2026-12-18`，并写入各平台 Desktop 与 Server 安装包说明。
- 包含 `web_search`（K-178）、系统代理与 TUN Fake-IP 兼容、Command Code 关闭思考参数映射、长思考 `max_tokens` 停止修复、todo 清单恢复与 Auto 分类器可见性，以及 Auto 权限分类器按回合选模型（K-215）。

### K-215 Auto 权限分类器按回合选择模型

- `kithd` 复用每回合读取的模型设置。独立分类器从共享的服务商注册表中查找，跟随模式使用本回合的主模型。配置读取失败或服务商不可用时转人工审批。
- 新增同一会话切换模型、恢复会话和回合中修改设置的回归测试；macOS 上 `just ci` 通过，本地提交 `0bcea93`。

## 2026-12-17

### Command Code 关闭思考参数映射（`"off"`）

- 为 `Quirks` 增加 `reasoning_effort_none`（默认 `"none"`），挂在 `ProviderPreset.chat_quirks` 上并在 `COMMANDCODE` 预设里设为 `"off"`，由 `ProviderRegistry` 传入 `AggregatorProvider`，解决 Command Code `/chat/completions` 拒绝 `"reasoning_effort": "none"` 导致 Auto 权限分类器和手动关闭思考报 HTTP 400 的问题。
- 同步在 `ModelOverride::apply_body` 支持 `compatibility.reasoning_effort_none`（空字符串表示省略该字段），便于自定义 OpenAI 兼容网关覆盖。

### 系统代理与 TUN Fake-IP 兼容

- 在 [Cargo.toml](../../Cargo.toml) 和 [crates/kithd/Cargo.toml](../../crates/kithd/Cargo.toml) 为 `reqwest` 开启 `system-proxy` 与 `socks` feature；`HttpSseTransport` 对本机环回 `kithd` 显式绕过代理，远端服务默认走系统代理。
- `TavilyBackend` 直接通过系统代理/网络栈访问固定端点 `https://api.tavily.com/search`（保留禁重定向、2 MiB 上限、key 脱敏与结果 URL 校验）；`web_fetch` 对公网域名解析出的 `198.18.0.0/15` Fake-IP 放行，直接写 `198.18.x.x` 字面量及私网/环回/云元数据仍严格拦截。

### 长思考触发 `MaxTokens` 静默停止修复

- 在 `kith-core` 定义 `DEFAULT_MAX_TOKENS`（16,384）与 `DEFAULT_MAX_OUTPUT_CAP`（32,768）常量取代分散字面量；`kithd` 改为对目录已知模型按 `DEFAULT_MAX_OUTPUT_CAP.min(model_max_output)` 分配单步 `max_tokens`（用户显式覆盖的 `max_output` 直接生效，未知模型沿用 `DEFAULT_MAX_TOKENS`），并在 `MaxTokens` 停止时记录 `tracing::warn!`。
- `kith-ui` 记录 `TurnFinished` 的 `StopReason` 并在下一轮 `TurnStarted` 清空，对 `MaxTokens`、`MaxSteps`、`BudgetExceeded` 在对话底部显示明确的中英文提示。

### `todo` 清单恢复与 Auto 权限分类器可见性

- 补全 `todo` 工具描述与中英系统提示词里的清单更新指引；`kith-core` 新增 `restore_todo_list` 在恢复会话时还原最后一次成功的 `todo(write)` 清单；`kith-ui` 修复失败的 `todo(write)` 覆盖界面清单的问题。
- 改进 `ProviderAutoApprover`：历史工具参数的大字段先压缩再序列化（超出 64 KiB 时先裁最早的工具调用、保留全部用户消息，用户消息本身超限仍安全转人工）；未命中缓存时回退查内置模型目录，对必须思考的模型省略 `temperature`；为所有分类器判定、请求错误、截断、超时和跳过原因补充 `tracing` 日志。
- `AgentEvent::PermissionResolved` 新增可选 `tool_call_id`，`SessionSnapshot` 附带 `classifier_decisions`，实时流与快照重连后都在对话工具行显示轻量安全检查提示。

### `web_search` 工具（K-178）

- 新增内置 `web_search` 工具与 `SearchBackend` trait，第一版接入 Tavily（`TAVILY_API_KEY` 读环境变量或 `api-keys.toml`，无 key 不注册）。补充 `GET` / `PUT /v1/search/config` 与「设置 → 通用 → 网络搜索」密钥保存和清除入口（不返回明文）。复用 `web_fetch` 的 URL / SSRF 校验、域名白名单、DNS 固定、禁止重定向与 20,000 字符截断落盘，响应体限制 2 MiB；`tvly-` 前缀纳入全局脱敏并在后端错误和 `Debug` 中剥离 key；动作 `net.search` 经权限引擎，审批「总是允许」默认规则为 `*`。同步 [architecture](../architecture.md)、[data-model](../data-model.md)、[reference](../reference.md)、[ROADMAP](ROADMAP.md) 和中英 CHANGELOG。

### 界面圆角

- 会话工具栏、内容标签、侧栏导航和设置控件统一按用途选用圆角，浅色和深色主题共用同一套尺寸。标准菜单的限制见[圆角规范](../design.md#shapes)。

### 设置分组和内容布局

- 设置导航用组名和留白区分分类，菜单项配 Lucide 图标。设置、项目详情、模型认证和筛选共用分段控件，分段控件和下拉框的高度、字号及外圆角保持一致。

- 设置导航分为偏好设置、工作区和系统。外观和内容预览各有独立页面。内容布局改称独立视图和并排视图，代码差异的默认视图和软换行随 owner 配置保存。工具栏仍可临时切换。

### 会话标题和差异视图（K-210）

- 文件树和变更列表共用行高与文件名字号，目录保留加粗和层级缩进。

- 差异工具栏统一使用 GPUI Kit 内置的 Lucide 图标。软换行、合并、分栏分别使用 `TextWrap`、`Rows2`、`Columns2`，按钮选中时显示圆形底色。
- 差异标签页和聊天预览共用窗口内的软换行开关，审批预览单独控制，未配置时默认不换行。
- 会话标题前显示项目名和 Git 分支，用圆点隔开会话标题，移除会话图标和文件计数。差异标签页用文件图标区分变更，去掉文件名前的 `Δ`。合并和分栏按钮改用小图标。
- 调整浅色和深色主题的新增、删除标记颜色。GPUI 用同一组颜色绘制符号、色条和半透明行底色。

### 无项目会话（K-211）

- 工作模式属于会话，项目可选。无项目会话使用每个工作模式在 Kith 数据目录下的默认工作目录，只加载全局扩展、全局和会话权限规则以及已启用的全局记忆；同一目录下可以同时有 Coding 和 Office 会话。CLI 的 `run` / `chat` 新增 `--no-project`，侧栏两个工作区共用项目列表，无项目会话单独分组。修改了数据库表结构，试用时需要新的数据目录。见 [architecture](../architecture.md)、[data-model](../data-model.md) 和 [reference](../reference.md)。
- 本地提交 `1ec019d`。下一步：K-212（产物）的依赖已满足。

### 长任务完成通知（K-154）

- 桌面窗口不在前台时，回合结束或出现权限请求会发系统通知：当前会话按事件流触发，其他会话按会话列表状态变化触发；窗口在前台时不打扰。设置 → 通用新增「完成通知」开关，写入 `config.toml` 的 `notifications`（默认开）。启动时注册应用标识 `com.github.johnny0x38e.kith`；macOS 需要从应用包运行才会显示通知。见 [architecture §14.3](../architecture.md#143-桌面和-web-的界面k-170k-205) 和 [data-model §7](../data-model.md#7-owner-配置configtoml)。
- 下一步：Beta 准入前在桌面端试用并记录结果；之后排期未定的是 K-210–K-213 等。

### Git 分支与变更（K-210）

- 桌面和 Web 从 `kithd` 读取会话目录的 [Git 状态](../reference.md)。变更面板和沙箱写入范围见 [architecture §14.3、§7.6](../architecture.md)。
- 本地提交 `761d43f`。macOS 上 `just ci` 和 8 个 GPUI 面板测试通过。
- 下一步：合并时与 K-154 一起核对会话切换和回合结束时的界面更新。

### 图片附件（K-150）

- 输入框「+」按钮和粘贴（桌面和 Web）支持选择或粘贴 PNG / JPEG / GIF / WebP 图片，桌面还支持粘贴图片文件，最多 4 张、每张 10 MB；发送前显示缩略图可移除，发送后显示在对话气泡和历史记录中。图片随消息发给 kithd，支持视觉的 provider 收到对应图片块，排队消息保留图片；当前模型不支持或能力未知时给出提示，不打开选择框也不添加粘贴的图片。见 [architecture §10](../architecture.md#10-llm-provider-抽象) 和 [reference](../reference.md)。
- 下一步：K-154 长任务完成通知。

### Beast 与权限规则（K-206、K-209）

- 第三档改为 Beast，会话内关闭命令沙箱。设置页可维护三种效果的规则，已有会话下次授权时读取更改。详见 [architecture §7.2](../architecture.md#72-权限模式与审批)。
- 权限规则表单简化：范围固定为全局，动作和匹配内容改为双列并支持多行；审批卡片直接平铺允许一次、总是允许（仅会话）、总是允许（本项目）和拒绝。输入框去掉 Beast 持续警告和权限模式悬停提示。
- K-207、K-208、K-214 已在本地提交 `9e6f76b`，未推送。

### 对话消息导航（K-214）

- 标准模式正文与输入框净宽上限改为 700px，标准和全宽模式左右各留 36px。对话区窄于 640px 时隐藏消息导航。修复预览中多行回复挤压提问、文字被裁切的问题。「回到最新」上方增加 12px 留白。
- 桌面端和 Web 端对话左侧增加消息刻度，悬停预览问答，点击跳到对应提问。复用会话正文，不增加存储或接口。

### 运行中发消息（K-207、K-208）

- 修复快照与事件回放重复追加正文的问题，移除按文本匹配回显的本地气泡。桌面和 Web 共用待处理消息区及发送方式设置。队列接口和配置见 [reference](../reference.md) 和 [data-model](../data-model.md)。
- 下一步由 Johnny 试用，之后做 K-150 图片附件。

### 整理文档（只改文档）

- TASKS 只留未完成任务：K-185–K-196、K-198–K-205 共 20 行 done 原文移入 `archive/TASKS-done.md`，K-199、K-200 补提交号 `e9e56a6`，K-201–K-205 补 `70fe5fc`；修正归档里 M3、M4 标题的数量。K-179 验收标准里「超时与取消继承现有约束」和已定方案矛盾，改为按方案执行。
- ROADMAP 的 M0–M3.5 详细说明原文移到 `archive/ROADMAP-M0-M3.5.md`，正文留一张汇总表；重复的「§2.8 权限模型简化」改为 §2.11；新增 §2.12 记录 2026-12-17 的决定；M4 的范围和任务清单补到 K-213；去掉「DeepSeek key 未提供」这条过时说明。
- 本文 2026-12-09 至 2026-12-15 的日志原文移到 `archive/PROGRESS-2026-12-09_15.md`。
- architecture §14.3、§20，design.md、data-model.md、README 按代码修正过时描述（设置标签名、导航宽度、会话列宽 768、工作区切换方式），删掉 design.md 里界面重做前的「Kith 现状」快照。

### 计划：编码场景的界面与工具（只改文档）

- Johnny 定下 K-206（Beast 权限模式）、K-207（运行中发送的消息重复显示）、K-208（运行中发送消息）、K-209（deny 规则）、K-210（git 信息与变更）、K-211（工作模式不再依赖项目）、K-212（产物）、K-213（任务面板与后台 shell），并补充 K-061 的终端列表和 K-179 的后台 shell 方案。全部是 `todo`，提交 `45ded76`–`b25e725`，决定汇总在 ROADMAP §2.12。
