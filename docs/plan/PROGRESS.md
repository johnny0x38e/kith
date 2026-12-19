# Kith 进度日志

> 最新的在最上面。每完成一项工作，在顶部加一条：日期、做了什么、做了哪些决定、下一步。
> 接手先读下面的「当前状态」（不超过 10 行的现状，不放已完成任务清单），再看 [`TASKS.md`](TASKS.md)。本文只留最近两天的日志，更早的按日期段原文移到 `archive/`：[2026-12-17](archive/PROGRESS-2026-12-17.md)、[2026-12-16](archive/PROGRESS-2026-12-16.md)、[2026-12-09 至 2026-12-15](archive/PROGRESS-2026-12-09_15.md)、[2026-12-06 至 2026-12-08](archive/PROGRESS-2026-12-06_08.md)。日志里的章节引用是写日志时的编号，之后 ROADMAP 和 architecture 做过重排，不再逐条回改。时间用 Asia/Singapore（UTC+8）。

## 当前状态（2026-12-19）

**在哪里**

- 方向和里程碑见 [ROADMAP](ROADMAP.md)，任务统计见 [TASKS](TASKS.md)，组件现状见 [architecture §20](../architecture.md#20-组件一览现状目标与任务)。M4 进行中。K-232、K-233、K-235 已验证通过。
- 最新预发布版仍是 [v0.1.0-alpha.7](https://github.com/johnny0x38e/kith/releases/tag/v0.1.0-alpha.7)。之后的改动记在 `CHANGELOG.md` 的 `## [Unreleased]`。

**下一步**

1. 发 `v0.1.0-alpha.8` 后做 Windows 验收（K-224、K-216–K-222），再做 K-212。K-213 与 K-179 排期未定。

**阻塞**：没有。

---

## 2026-12-19

### 多服务与多客户端验收（K-235）

- 本机加远程服务的 Desktop 切换、离线恢复、同时操作、本机远程入口和设备撤销已验收通过。Web 仍是一个页面连一台 `kithd`。
- 使用说明和远程连接步骤已按当前设置页改过。下一步：发 `v0.1.0-alpha.8` 后做 Windows 验收。

### 远程入口关闭与候选地址复制

- 关闭 HTTP 远程入口时不再等待已有连接自己结束，事件流或未完成的请求会立刻断开。设置页开关先跟上点击，失败后再读回实际状态。
- 候选地址改为逐条列出，每条带复制按钮。验证已通过。下一步：K-235。

### 本机远程入口开关（K-232）

- 本机 `kithd` 始终在回环地址提供 HTTP。远程入口由独立开关控制，默认关闭；重启后默认不恢复，可另开「重启后恢复」。远程入口可选 HTTPS 或 HTTP，选 HTTP 时提示明文风险。关闭入口会断开该入口上的已有连接。SSH 隧道和反向代理不受此开关控制。
- 「设置 → 服务器连接」的本机服务显示开关、候选地址，并可进入设备令牌管理。验证已通过。下一步：K-235。

### 撤销设备时关闭派生会话和事件流（K-233）

- 浏览器用设备令牌换取的会话会记下该设备。撤销设备后，令牌、这些会话和仍打开的事件流一并失效；其他设备、本机 token 和口令登录不受影响。
- 验证已通过。下一步：K-232。

### Desktop 多服务：连接档案、界面偏好、并行路由与按服务展示（K-227–K-230、K-234）

- 确认 Desktop 一对多直连多台 `kithd`，Web 仍是一个页面连一台服务。设计见 [multi-service.md](multi-service.md)。
- Desktop 可保存多台远程服务，同时保持连接；界面偏好改存本机。侧栏按服务分组展示项目和会话，切回某台服务时恢复其打开的会话、标签页和草稿。会话标题标明当前服务。前台和后台的会话列表都走 `GET /v1/events`。
- Fedora 上 `just ci` 与 `cargo test -p kith-ui --features gpui` 通过。下一步：K-233。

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
