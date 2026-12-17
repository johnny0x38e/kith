# Kith 进度日志

> 最新的在最上面。每完成一项工作，在顶部加一条：日期、做了什么、做了哪些决定、下一步。
> 接手先读下面的「当前状态」（不超过 10 行的现状，不放已完成任务清单），再看 [`TASKS.md`](TASKS.md)。本文只留最近两天的日志，更早的按日期段原文移到 `archive/`：[2026-12-09 至 2026-12-15](archive/PROGRESS-2026-12-09_15.md)、[2026-12-06 至 2026-12-08](archive/PROGRESS-2026-12-06_08.md)。日志里的章节引用是写日志时的编号，之后 ROADMAP 和 architecture 做过重排，不再逐条回改。时间用 Asia/Singapore（UTC+8）。

## 当前状态（2026-12-17）

**在哪里**

- 方向（2026-12-09 定，不再改变）和里程碑见 [ROADMAP](ROADMAP.md)，任务数和状态见 [TASKS](TASKS.md) 的统计表，组件现状见 [architecture §20](../architecture.md#20-组件一览现状目标与任务)。M0–M3.5 已完成（M3 剩 K-061、K-070），M4 进行中。
- 最新预发布版是 [v0.1.0-alpha.6](https://github.com/johnny0x38e/kith/releases/tag/v0.1.0-alpha.6)。之后的改动记在 `CHANGELOG.md` 的 `## [Unreleased]`（中英都写）；预发布数据约定见 [AGENTS.md](../../AGENTS.md) §3。

**下一步**（顺序见 [TASKS 的执行顺序](TASKS.md#任务统计与执行顺序)）

1. 合并 K-210、K-211 后做 K-212（产物）；K-213 与 K-179 后台 shell 一起，排期未定。K-163、K-164 推迟。
2. 在桌面端试用 K-154 完成通知（macOS 需从应用包运行），按 [Beta 准入条件](ROADMAP.md#29-预发布与-beta-准入2026-12-14) 记录结果。沙箱后续 K-180、K-181。

**阻塞**：没有。K-088 的真实模型验收还没做。

---

## 2026-12-17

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

## 2026-12-16

### K-205 预览图标与设备令牌

- 桌面和 Web 补入半屏预览图标。签发结果右侧可复制完整令牌，撤销后移除对应的复制入口。设备名称输入框简化占位文字。权限说明使用 12 px 辅助文字，移除空行并增加内边距。

### K-204 会话宽度与状态提示

- 标准模式将正文和输入框从 648 px 加宽到 768 px，外层另计两侧留白。运行状态与「回到最新」共用输入框上方的居中浮层，滚动时不改变输入框位置。

### K-203 工作区字标

- 将预览里的两套字标接入桌面和 Web 侧栏及下拉菜单。保留左侧应用图标和右侧箭头，移除常驻胶囊底色和模式小图标。菜单从按钮下方展开，避开 macOS 窗口控制按钮。

### K-202 权限、外观与卡片快捷键

- 「回到最新」按钮在对话区底部居中。提问和审批卡片的操作按钮用小号文字显示快捷键，选项序号保留方框。

- 权限菜单显示图标和模式名称，选中标记放在右侧。输入框旁的模式图标取代原来的圆点，说明移到默认权限标签旁。移除重复的当前会话权限卡片和保存按钮。macOS 切回跟随系统时先清除应用外观覆盖，再读取当前外观。差异标记选项改为「颜色和+/-」。

### K-201 创建会话失败后仍可保存设置

- 桌面和 Web 启动时若无法创建首个会话，显示欢迎页、错误和默认对话模型入口。删除最后一个会话后若创建失败，客户端停止订阅已删除的会话，继续处理设置和新建会话操作。已安装的 alpha.6 不含此修复。

### 发布 v0.1.0-alpha.6

- 版本升到 `0.1.0-alpha.6`，CHANGELOG 记入默认端口改至 `9495`、三档权限模式与 OS 沙盒联动、编辑器语法主题、差异标记选项、侧栏工作模式下拉与间距统一、桌面窗口位置与尺寸记忆、输入框焦点与 placeholder 优化、提问与权限卡片键盘操作、macOS 新 SDK 发布构建，以及内置 `bash` 工具改名为 `shell`。
- 通过 `Prerelease` workflow 从 `main` 发布 `v0.1.0-alpha.6`（Desktop 原生安装包与四平台 Server 压缩包及 `SHA256SUMS`）。预发布版不迁移旧配置和数据库，需使用新的 `KITH_HOME`。

### 内置 `bash` 工具改名为 `shell`

- `kith-tools` 模块 `builtin::bash` / `BashTool` 改名为 `builtin::shell` / `ShellTool`（常量 `MAX_SHELL_OUTPUT_CHARS`、临时落盘前缀 `shell`），工具名改为 `shell`，权限动作由 `bash.exec` 改为 `shell.exec`；`ShellTool::spec` 按平台注明实际解释器（Unix 上为 POSIX `sh -c`，Windows 上为 `powershell.exe`）。
- 同步更新 `kith-core` 权限判定（Auto 沙盒放行改判 `shell.exec`）、`kith-protocol`、`kith-sandbox`、`kith-i18n`、`kithd`、`kith-ui` 里的引用与测试，并更新 `AGENTS.md`、`docs/architecture.md`、`docs/data-model.md`、`docs/plan/TASKS.md`、`docs/plan/ROADMAP.md` 与 `CHANGELOG.md`。

### 提问与权限卡片键盘操作

- 新增 `shortcuts.rs`：`shortcut_key` 只接受无 control / alt / platform / function 修饰键的普通数字、字母和 Escape / Enter（允许 Shift 字母，拒绝 Shift 数字），`keycap` 统一绘制 20 px 按键徽标；新增 `KEYCAP_SIZE` 与 `QUESTION_OPTION_HEIGHT` token。
- `QuestionForm` 与 `ApprovalForm` 的卡片根节点用 `track_focus` + `on_key_down` 响应键盘；卡片在可见时（未打开设置弹窗或会话操作页）自动获取焦点，空白处点击使 composer 失焦后也把焦点交给当前待处理卡片。卡片文本框（提问自由输入、拒绝理由）聚焦时跳过快捷键，保证正常输入。
- 映射：提问选项 1–9 直接作答、Esc 取消；权限主界面 1 / Y 仅此一次、2 / A 总是允许、3 / D 拒绝；总是允许确认页 1 / 2 / 3 选择会话 / 项目 / 全局作用域，Esc 返回，Enter 仅在卡片本身聚焦时确认（避免与按钮原生 Enter 重复触发）。鼠标点选「总是允许」或「返回」时把焦点移回卡片，键盘路径不中断。
- 样式与按键提示同步：提问选项改为全宽圆角行 + 数字徽标 + 左对齐文字，提交 / 取消及权限操作按钮统一为胶囊按钮，作用域选择改为设置页同款分段胶囊；选项与按钮内嵌 `keycap`（提问 Enter / Esc，权限 1 / Y 等）。
- 新增测试：`shortcuts::tests` 覆盖普通按键、Shift 字母与命令修饰键过滤；UI 测试覆盖提问数字作答、Esc 取消、文本框内数字与 Esc 不触发快捷键，以及权限 y / 1 / a / 2 / 3 / d / Enter / Esc、作用域选择、拒绝理由输入隔离和鼠标点选后 Enter 确认。`cargo test -p kith-ui --features ui-tests` 与 `just ci` 同步。

### ask_user 选项左对齐

- `question.rs` 的选项按钮不再用 `.label()`（Button 内部内容默认居中），改为 `.child(h_flex().w_full().min_w_0().justify_start().child(...))`，保留按钮全宽点击区域和原有小号按钮尺寸，只把选项文字改为左对齐。

### 输入框失焦与 placeholder

- 根容器 `app-root` 冒泡阶段监听左键 `on_mouse_down`：若输入框仍聚焦则 `window.blur(cx)` 并刷新；输入框 frame 同级处理器调用 `stop_propagation`，确保点击输入框内部（含工具栏）不会误触发失焦。点击其他可聚焦输入控件时子控件先接管焦点，根处理器不再命中 composer 焦点，不会把新焦点清掉。
- composer 初始不设置 placeholder；通过 composer 的 `InputEvent::Focus` / `Blur` 调用 `sync_composer_placeholder`，聚焦时写入当前语言的 `chat-placeholder`，失焦时清空。设置语言、加载 owner 配置时也走同一 helper，避免非聚焦状态重新写回 placeholder。
- 新增 UI 测试 `composer_placeholder_shows_only_while_focused_and_outside_click_blurs`：初始 placeholder 为空，聚焦后显示，点击对话区空白后失焦且 placeholder 清空；`cargo test -p kith-ui --features ui-tests` 与 `just ci` 同步。

### 输入框聚焦描边收敛

- 输入框聚焦保留 `theme.ring` 描边（与四套 accent palette 协调），但去掉 `composer_shadows` 里额外 2.5 px spread 的外圈光晕，避免出现双层轮廓；描边 alpha 由深色 0.72 / 浅色 0.55 收敛到深色 0.62 / 浅色 0.48，其余柔和阴影不变，和全局细边框与低对比层次一致。

### 记住上次窗口位置与尺寸

- 新增仅桌面端使用的 `window_state` 模块：`AppView::init_view` 通过 `Context::observe_window_bounds` 监听窗口变化，250 ms 去抖后把位置、尺寸和模式（`windowed` / `maximized` / `fullscreen`）原子写入 `<KITH_HOME>/desktop-window.json`（`kith_home()`，与 `desktop-server.json` 同目录）。
- 启动时 `gpui_app::run` 调用 `window_state::initial_bounds`：读取上次值，按与当前显示器可见区域重叠最大的方式选屏（找不到则回退主屏），把宽高夹到 `960 × 600` 与显示器可用尺寸之间，并把位置夹进该区域；文件缺失、损坏或数值非法时回到主屏居中的 `1280 × 800`。默认尺寸抽到 `WINDOW_DEFAULT_WIDTH` / `WINDOW_DEFAULT_HEIGHT`，`WindowBounds` 的 `Windowed` / `Maximized` / `Fullscreen` 状态原样恢复。
- `docs/data-model.md` 记录新文件与删除恢复默认；单元测试覆盖 JSON 往返、最小尺寸与位置裁剪、多显示器选择、主屏回退和损坏文件忽略。`cargo test -p kith-ui --features ui-tests` 与 `just ci` 同步。

### 输入框边距、停止按钮与窗口最小尺寸

- 输入框外框改为与对话列完全一致的布局：非全宽时最大宽度 `CONVERSATION_CONTENT_WIDTH = 696` 并居中，始终使用与对话列相同的水平内边距（常规 24、窄窗口和半屏 16）；删除不再使用的 `COMPOSER_STANDARD_WIDTH`。上方运行状态/待审批行随外框对齐。
- `kith.json` 补齐 `button.danger.*` 颜色：浅色主题用深红底白图标，深色主题用 `danger_foreground` 红底深色图标；停止按钮改用该变体恢复明显对比，并修正 gpui-kit 默认 danger 按钮前景回退到暗色背景色的问题。
- 桌面窗口通过 `WindowOptions.window_min_size` 设置最小 960×600（`WINDOW_MIN_WIDTH` / `WINDOW_MIN_HEIGHT`），避免侧栏、对话区和右侧面板被压缩到不可用。主题测试补充 danger 按钮颜色断言，界面测试和 `just ci` 同步。

### macOS 发布包红绿灯样式

- 现象来自构建 SDK，而不是 Kith 自绘控件：macOS 的系统红绿灯外观跟随应用链接的 macOS SDK；CI 发布包此前在 `macos-15` / `macos-15-intel` 上构建（Xcode 16 / macOS 15 SDK），在新系统上保留旧版平面外观，而本地用 Xcode 26/27 SDK 构建时显示当前系统样式。
- 发布 workflow 改为 Apple 芯片使用 `xcode-27`（macOS 27 + Xcode 27 / macOS 27 SDK），Intel 使用 `macos-26-intel`（macOS 26 SDK，Intel 最后支持到 macOS 26）；`ci.yaml` 只跑测试，不需要打包 SDK 调整。
- Kith 标题栏仍使用 AppKit 原生 `standardWindowButton`，没有改成自绘红绿灯；后续每次升级 macOS SDK 时检查发布包外观即可。下一步不变：K-150（图片附件）和 K-154（长任务完成通知）。

### 右侧面板标签顺序修正

- 修正右侧面板顺序为 Changes（变更）、Files（文件）、Tasks（任务）、Terminal（终端）、Artifacts；Artifacts 固定在最后，中文界面仍显示 Artifacts。同步更新 `drawer.rs` 序号常量与顺序测试、`chrome.rs` 标签表、architecture §20 与 CHANGELOG。
- 权限分类器保持现行策略：支持 `none` 的模型发 `Effort(None)` 明确关闭思考，其他 Effort 模型降级到最低思考档，`max_tokens = 512` 保留；本轮不改分类器代码。

### 工作模式下拉与侧栏顶部间距

- 侧栏工作模式从分段胶囊改为应用图标旁的下拉按钮：触发器保留当前模式图标、名称和下拉箭头，菜单项保留模式图标与右侧勾选；另一工作区有待审批会话时触发器显示状态点。中英文工作模式名统一为 Kith Coding / Kith Office，命令面板说明同步。
- 侧栏顶部间距重排：`SIDEBAR_WORKSPACE_GAP = 16`（工作模式下拉到新建会话），去掉 header 底部原来的 4 px，并新增 `SIDEBAR_GROUP_HEADER_HEIGHT = 24` 的紧凑分组标题，拉近新建会话到项目标题与首行的距离；工作模式触发器高度 `SIDEBAR_WORKSPACE_HEIGHT = 34`，下拉菜单宽度 `SIDEBAR_WORKSPACE_MENU_WIDTH = 184`。
- 项目与会话分组标题改用 `SidebarSectionGroup` 自定义项（保留分组 role、折叠状态与右侧添加项目按钮）；侧栏 UI 测试改为打开下拉并选择菜单项。下一步不变：K-150（图片附件）和 K-154（长任务完成通知）。

### 编辑器语法主题

- 内置四套 GPUI Kit 编辑器语法主题（Ayu、Flexoki、Catppuccin、Gruvbox），只保留选中变体的 `highlight` 部分：Catppuccin 用 Latte 与 Mocha，其余各含 Light 与 Dark。资源放在 `crates/kith-ui/assets/theme/editor/` 并在 README 记录来源与原始作者。
- `OwnerConfig.display` 新增 `editor_theme`（默认 `kith` 省略，可选 `ayu` / `flexoki` / `catppuccin` / `gruvbox`）；`theme::apply_palette` 按当前明暗模式把对应 `highlight` 写入 Kith 主题配置，界面底色和强调色保持不变；主题自带的 gutter 背景忽略，继续跟随编辑器背景。gpui-kit 的 syntect 构建使用 `wasm_stub` 的 `HighlightThemeStyle`，编辑器相关字段是下划线键名而主题文件用 Zed 的点号键名，因此 `theme::highlight_style` 额外读取点号键补全 `editor.background` 等字段，Kith 主题的编辑器背景也随之生效。
- 「设置 → 通用 → 外观」新增「编辑器主题」下拉选择，切换即时应用并保存；文件预览、差异和代码块共用 `Theme::highlight_theme`。协议测试、主题测试和设置页 UI 测试同步。
- 上游 GPUI Kit 主题目录当前没有 One Dark，因此本轮未内置 One Dark。
- 下一步不变：K-150（图片附件）和 K-154（长任务完成通知）。

### 界面细节：对话留白、侧栏间距与状态图标、右侧图标标签

- 对话流列底部留白由 32 改为 `CONVERSATION_BOTTOM_PAD = 48`，拉大最后一条内容与输入框的距离。
- 侧栏间距定成三档并写入 tokens：`SIDEBAR_SESSION_GAP = 2`（会话行之间）、`SIDEBAR_SESSIONS_GAP = 4`（项目标题到会话列表）、`SIDEBAR_PROJECT_GAP = 16`（项目块之间）；`SidebarMenu` 显式使用会话行间距，新增 `SidebarBlocks` 控制项目块间距。
- 侧栏会话状态不再用文字 Tag：运行中显示与对话区一致的转圈（`Spinner`），等待审批显示 `CircleAlert` 图标；项目折叠时用图标加数量。删除 `sidebar-status-running` / `sidebar-status-waiting` 文案。
- 右侧面板顶部标签改为纯图标按钮（带 tooltip 和 accessibility label）；顺序改为 Artifacts、文件、变更、任务、终端，Artifacts 与文件互换；中文界面 `drawer-tab-artifacts = Artifacts` 不翻译。同步更新架构文档、CHANGELOG 和测试。
- 左右边栏开关图标统一为 `PanelLeft` / `PanelRight`（不再按展开状态切换 Close/Open 变体），原本用于半屏预览的 `PanelRight` 换成 `Columns2` 双栏图标。
- 输入框权限模式触发器移除常态胶囊背景（`bg(kit.layer_02)`），统一为与模型/思考触发器一致的 ghost 样式。
- 移除 `kith.json` 中独立的 `editor.gutter.background`（浅色 `#fafafa` / 深色 `#080808`），让编辑器 gutter 回退到 `editor.background` 与编辑区域一致；主题测试断言 gutter 与编辑区背景相同。
- 文件预览在编辑器上方增加相对路径行（`file-preview-path`，`rel_path` 从文件树根目录开始），左右留 16、顶部留 12、与编辑器间距 8，保持呼吸感。
- `provider_icon.rs` 中 Command Code 图标换成官方 `symbol.svg` 的命令键符号路径，DeepSeek 图标换成 DeepSeek 官方仓库 `DeepSeek-V2/figures/logo.svg` 的鲸鱼路径，均为单色随主题着色。
- `OwnerConfig.display` 新增 `diff_changes`（`both` 默认 / `color` / `signs`），设置页「通用 → 外观」提供三态切换；inline diff、diff 标签页和审批卡片统一通过 `styled_diff` 映射到 `DiffChangeIndicator` 与 `change_background`：`both` 用 Signs+底色，`color` 用 Bars+底色，`signs` 用 Signs 且关闭底色。协议测试和 UI 测试同步。
- 下一步不变：K-150（图片附件）和 K-154（长任务完成通知）。

### 对话流滚动：向上翻看时不再被拉回底部

- `kith-ui` 对话流在流式输出期间不再每次更新都把 `stick_bottom` 设为 true：`stick_bottom` 表示「跟随底部」，用户滚动（`on_scroll`）或渲染时发现已离开底部就置 false；发送消息、打开会话、点击跳转按钮才用独立的 `scroll_to_bottom` 强制跳到底部。
- 离开底部时在对话区右下角显示胶囊按钮「回到最新 / Jump to latest」（`chat-jump-latest`），点击滚到当前输出位置；`near_bottom` 容差 24 px，单元测试覆盖。已有待审批提示按钮同步设置 `scroll_to_bottom`。
- 已处理的权限请求卡片（`PromptCard::Resolved(PromptRecord::Permission)`）默认折叠成「结果图标 + 结果 + 摘要 + 展开箭头」一行，点击 `resolved-permission-toggle` 展开查看工具摘要和资源路径；展开状态存在 `AppView::resolved_prompts_open`，切换会话/快照时清空。UI 测试覆盖自动折叠和手动展开/收起。
- 下一步不变：K-150（图片附件）和 K-154（长任务完成通知）。

### 权限模型简化为三模式并与沙盒联动

- 权限模式从五个简化为 `Ask`（请求批准，默认）、`Auto`、`Yolo`，删除 `Plan`、`AcceptEdits`、`DontAsk`；子代理严格度改为 Ask < Auto < Yolo，只读 explore 子代理靠 read/glob/grep 工具白名单保证。CLI `--mode` 改为 `ask|auto|yolo`，修复原先 `--mode auto` 被映射成 Manual 的问题。
- `PermissionEngine::evaluate` 接收沙盒实际生效状态（`SandboxRuntime::enforces()`，探测 helper 而非只看开关）：Auto 放行 R0、R1 和沙盒内 shell R2，其他 R2 交给分类器复核，R3 询问；沙盒关闭或不可用时 shell R2 也进入分类器/人工。Yolo 放行除 deny 规则与受保护路径写入（`PermissionRequest.protected`）外的全部动作。`PermissionRequest` 增加 `protected` 字段并更新测试与协议事件。
- 分类器 `max_tokens` 从 16 改为 512；按模型能力选择最省思考档（effort 模型带 `none` 时发送 `Effort(None)`，toggle 发送 `Off`，不支持关闭时取最低档），解析容忍空白/引号/代码围栏但拒绝多词回答，失败或截断仍转人工并记录。同步更新设置页分类器说明。
- 输入框权限胶囊与设置页改为三模式双行菜单（名称 + 行为说明），胶囊 tooltip 显示当前模式说明，沙盒关闭时在 Auto/YOLO 说明后追加警告；设置页当前会话权限卡片去掉重复标题并显示模式说明。中英文 Fluent 文案和 `i18n_keys` 自测同步更新。
- 架构 §7.2/§7.4/§7.5、数据模型、CLI 参考、ROADMAP §2.8、CHANGELOG 已同步。按预发布约定不做数据迁移，旧 `KITH_HOME` 的模式值需要新目录。
- 下一步不变：K-150（图片附件）和 K-154（长任务完成通知）。

### 默认端口改为 9495

- `kithd` 默认监听地址由 `127.0.0.1:7433` 改为 `127.0.0.1:9495`，同步 CLI `--url` 默认值、`Endpoint::default()`、桌面端 `DEFAULT_URL` 与启动兜底、`listen_addr_from_url` 兜底，以及 README、`docs/reference.md`、`docs/web.md`、Justfile 注释。测试里的端口字面量统一用 `19495`。
- 下一步不变：K-150（图片附件）和 K-154（长任务完成通知）。

### 发布 v0.1.0-alpha.5

- 版本升到 `0.1.0-alpha.5`，CHANGELOG 记入 K-199（模型设置重做与用量标签）、K-200（四套明暗协同配色与输入框/设置打磨）以及本轮模型下拉浮层、服务商图标、项目设置两级分页、设置短选项分段切换、行高分级规格、侧栏燕子标识与全圆角胶囊统一、思考强度分段滑杆和多层柔光输入框阴影变更。
- 通过 `Prerelease` workflow 从 `main` 发布 `v0.1.0-alpha.5`（Desktop 原生安装包与四平台 Server 压缩包及 `SHA256SUMS`）。预发布版不迁移旧配置和数据库，需使用新的 `KITH_HOME`。

---

更早的日志在 `archive/`：[2026-12-09 至 2026-12-15](archive/PROGRESS-2026-12-09_15.md)、[2026-12-06 至 2026-12-08，转向单用户之前](archive/PROGRESS-2026-12-06_08.md)。
