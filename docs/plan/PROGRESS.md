# Kith 进度日志

> 最新的在最上面。每完成一项工作，在顶部加一条：日期、做了什么、做了哪些决定、下一步。
> 接手先读下面的「当前状态」（不超过 10 行的现状，不放已完成任务清单），再看 [`TASKS.md`](TASKS.md)。2026-12-09 以前的日志在 `archive/`。日志里的章节引用是写日志时的编号，之后 ROADMAP 和 architecture 做过重排，不再逐条回改。时间用 Asia/Singapore（UTC+8）。

## 当前状态（2026-12-16）

**在哪里**

- 方向（2026-12-09 定，不再改变）和里程碑见 [ROADMAP](ROADMAP.md)，任务数和状态见 [TASKS](TASKS.md) 的统计表，组件现状见 [architecture §20](../architecture.md#20-组件一览现状目标与任务)。M0–M3.5 已完成（M3 剩 K-061、K-070），M4 进行中。
- 最新预发布版 [v0.1.0-alpha.6](https://github.com/johnny0x38e/kith/releases/tag/v0.1.0-alpha.6) 包含默认端口 `9495`、三档权限模式（`ask` / `auto` / `yolo`）与沙盒联动、编辑器语法主题、工作模式下拉、提问与权限卡片键盘操作、窗口尺寸记忆、内置 `shell` 工具改名与 macOS 新 SDK 构建。
- 用户可见的改动写进 `CHANGELOG.md` 的 `## [Unreleased]`（中英都写）；预发布数据约定见 [AGENTS.md](../../AGENTS.md) §3。

**下一步**（顺序见 [ROADMAP §2.6](ROADMAP.md#26-思考模式模型目录与-provider-顺序2026-12-13--2026-12-14johnny-决定)）

1. 界面重做批次 K-185–K-195 已完成（主题、输入框、会话流、侧栏与标题栏、右侧面板、设置与对话宽度、设置弹窗）。
2. 下一步 K-150（图片附件）和 K-154（长任务完成通知），按 [Beta 准入条件](ROADMAP.md#29-预发布与-beta-准入2026-12-14) 记录试用结果。K-163、K-164 推迟。
3. 沙箱后续：K-180（插件与 MCP 子进程）、K-181（Windows 网络强制）。K-179（后台 shell）要走同一套沙箱。K-158g、K-061、K-070 排期靠后。

**阻塞**：没有。K-088 的真实模型验收还没做。

---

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

## 2026-12-15

### K-200 协同主题配色与界面精致打磨

- `kith-protocol` 新增 `AccentColor`（`ink` / `vermilion` / `slate` / `sage`，默认炭墨 `ink`），`kith.json` 与 `theme.rs` 为四套配色分别配齐明暗两套画布、侧栏、卡片、边界、焦点环与主控件色调（含暗色模式下鲜明的色温与边框微光层次）；`KithTokens` 派生层色改由当前主题自动继承。在「设置 → 通用 → 外观」加入 4 色圆形色块选择器，点击即时切换并保存。
- 重做主界面输入框与预览顶栏（`chat.rs`、`chrome.rs`、`drawer.rs`）：固定为双层 20 px 圆角卡片，权限模式从输入框上方移入左下角工具栏并改为可点击切换的胶囊下拉（带状态点），`提供方 / 模型` 放宽展示上限且工具栏不折行，半屏会话最小宽度提升至 440 px，发送/停止改为 32 px 圆形按钮，对话流底部增加 32 px 留白、用户消息气泡改为 16 px 圆角；分屏左侧会话标题改为静态不可点，完整预览模式在会话标题与右侧内容标签之间加竖向细分隔线。
- 细化设置弹窗（`settings.rs`、`model_settings.rs`、`connection.rs`、`tokens.rs`）：新增 12 px `text_caption` 说明字级与 `text_faint` 颜色拉开主次层级，收紧设置卡片行距至 14 px、圆角至 12 px、左侧导航栏至 228 px，右侧改用无底线固定顶栏与右下/右上等距贴合的关闭按钮，统一所有下拉、分段切换与操作按钮为 30 px 胶囊造型，支持的思考档位改为复选框组，修正服务商就绪状态点颜色过淡的问题。

### K-199 模型设置交互重做与用量标签

- 「设置 → 模型」重构为总览页加服务商详情页：总览页保留全局默认对话模型和 Auto 权限分类器（共用可搜索模型选择器、即选即存）与服务商状态列表；点击进入详情页管理认证（OpenAI 区分 ChatGPT 订阅与 API Key，密钥输入框支持掩码、测试连接、单独保存与清除，不再强改默认模型或要求先启用模型）和模型列表（支持搜索、全部/已启用筛选、刷新与手动增删自定义模型 ID）。
- 详情页模型参数改为在当前行正下方原地展开编辑，明确展示目录识别结果，支持上下文与最大输出上限、单模型协议覆盖、思考能力（默认 / 不支持 / 含 `none` 的自定义档位）以及工具调用、图片输入和快速模式三态覆盖。
- 新增自定义服务商的界面创建、编辑、删除（`DELETE /v1/providers/{id}`）及 OpenAI 兼容服务商的 `/models` 拉取，保存后热重载 `kithd` 注册表。用量统计从模型页移出，放入独立的「用量」标签页。本机 `cargo test -p kith-ui --features ui-tests`（68 项）与全套 `just ci` 均通过。

### 发布 v0.1.0-alpha.4

- 版本升到 `0.1.0-alpha.4`，CHANGELOG 记入工作区、预览布局、顶栏合并、设置弹窗、应用图标和原生桌面安装包变更。
- Prerelease [run 49563630289](https://github.com/johnny0x38e/kith/actions/runs/49563630289) 成功，发布 [v0.1.0-alpha.4](https://github.com/johnny0x38e/kith/releases/tag/v0.1.0-alpha.4)：macOS `.dmg`、Windows `-setup.exe`、Linux `.deb` / `.rpm` 和四平台 Server 压缩包共 9 个包及 `SHA256SUMS`。预发布版不迁移旧配置和数据库，需使用新的 `KITH_HOME`。

### K-198 原生桌面安装包格式

- Desktop 预发布产物从便携压缩包改为原生安装包：macOS 用 `hdiutil` 封装带 `Applications` 快捷方式的 `.dmg`，Windows 用 Inno Setup 编译用户级安装程序 `-setup.exe`（支持开始菜单快捷方式、卸载入口和可选 `PATH`），Linux 用 `nfpm` 同时生成 `.deb` 和 `.rpm`（含 `.desktop` 和图标）。Server 保留 `.tar.gz` / `.zip`，`install.sh` 和 `install.ps1` 改为支持校验目录后原地覆盖升级。
- `kithd` 的 `packaged_web_dir` 增加 FHS 路径查找（`<prefix>/bin/kithd` → `<prefix>/share/kith/web`）并补充单元测试；将编译期用到的图标渲染和 Windows `.rc` 移出 `packaging/` 放回 `crates/kith-ui/build.rs` 和 `crates/kith-desktop/build.rs`。
- 签名、公证和自动更新继续留给 M5 的 K-106。

### K-196 应用图标

- 「通用 → 外观」增加墨燕和幼燕的缩略图。选择会写入 owner 配置，重新连接时读取。Fedora 上 67 项桌面测试通过，含图标切换测试。Windows 任务栏和 Wayland 的图标切换见 K-197。

### K-195 设置弹窗

- 设置从占据主内容区改为在应用主窗口居中显示的弹窗。底层界面保留并覆盖遮罩，点击遮罩、右上角关闭按钮或按 Esc 关闭，弹窗内保持焦点循环。弹窗与内部两栏共用圆角，滚动区和导航显示滚动条，左侧标题用图标、字重和留白区分菜单。下一步仍是 K-150。

### K-194 合并顶部工具与标签

- 取消独立标题栏。完整预览时与会话共用顶部标签栏，半屏预览时左右分栏各自拥有顶部栏。顶部工具随分栏一起调整宽度，侧栏折叠时保留搜索和展开入口。可在会话与已打开的预览标签之间直接切换。栏高调整为 46，控件上下各留 8。下一步仍是 K-150。

### K-193 字号与内容预览

- 通用设置新增界面字号、代码字号和内容打开方式。统一标题栏高度，点击会话标题可收起预览。半屏模式支持拖动分隔线。下一步仍是 K-150。

### K-192 主区域与右侧标签栏

- 主区域打开文件或差异后才显示标签。右侧移除「活动」标题，新增会话变更、任务和成果，保留终端占位。待确认的记忆移到设置。下一步仍是 K-150。

### K-191 编码与办公工作区

- 桌面端和 Web 端新增侧栏工作区切换，调整输入框布局。项目登记接口新增可选的 `work_mode`。下一步做 K-150 和 K-154。

### 发布 v0.1.0-alpha.3

- 版本升到 `0.1.0-alpha.3`，CHANGELOG 记入六批界面重做、对话宽度设置和两类安装包说明。
- Prerelease [run 49459671585](https://github.com/johnny0x38e/kith/actions/runs/49459671585) 成功，发布 [v0.1.0-alpha.3](https://github.com/johnny0x38e/kith/releases/tag/v0.1.0-alpha.3)：Desktop / Server 八个包和 `SHA256SUMS`。预发布版不迁移旧配置和数据库，需使用新的 `KITH_HOME`。

### K-190 界面重做 6：设置与对话宽度（`c3383ed`）

- 设置改成左侧导航（256，窄窗口换成带返回和标签菜单的顶栏）加右侧分组卡片；每行左侧标题和说明、右侧控件，选项用开关或菜单。连接面板改用同一套行，保留本机 / 远程切换和测试、保存。
- 新增 `conversation_width` owner 配置（`standard` / `full`，缺省 `standard`，不写时不落盘），协议、kithd 读写和客户端都走它；设置里的「对话宽度」同时作用于会话列和输入框。
- 新增 `settings::tests::every_settings_tab_renders`，逐页渲染所有设置标签。`conversation_width` 缺省值有协议测试，`updated_config` 保留该字段。
- 浅色、深色设置页和全宽会话截图在 X11 下截取后裁成 1280×800。
- 下一步：K-150 图片附件、K-154 长任务完成通知。

---

### K-189 界面重做 5：右侧面板（`c8baa61`）

- 右侧面板默认关闭；去掉「工具」标签，只保留文件、审批、记忆。标题栏按钮、`Ctrl+Shift+B` / `Cmd+Shift+B` 和命令面板都能打开。
- 面板头部 48，头部下只留一条 border-base 分隔线，不再用侧栏底色或阴影；面板背景改为 bg-base，宽度 340（280–560）。
- 文件树行改成 26 高、14 图标，文字和间距改用 token；删掉工具列表和 task 摘要的视图与文案。
- 调整 `drawer` 和 `prompt_cards` 的测试。浅色、深色截图在 X11 下截取后裁成 1280×800；默认关闭和打开两种状态都截了。
- 下一步：K-190 设置与对话宽度。

---

### K-188 界面重做 4：侧栏与标题栏（`4de0a2e`）

- 标题栏改为 48（macOS）/ 44（Windows、Linux、Web），只留侧栏开关、会话标题和右侧面板开关。搜索仍走命令面板，主题切换留在设置和命令面板；权限模式和工作模式移到标签行右侧。
- 侧栏默认 240（220–360），会话行缩进 32；去掉固定头像和「Johnny」，底部改为 6pt 连接状态点 + 服务器名，桌面端点击打开本机 / 远程 / 管理连接菜单。
- 会话的「重命名、归档、删除」和「会话操作」都放在右键菜单；标题栏的「…」按钮去掉。
- 新增 `Server::remote_profile` 和 `AppView::switch_server`；Web 端只显示状态，不提供切换。
- 浅色、深色截图在 X11 下截取后裁成 1280×800。`just ci` 通过。
- 下一步：K-189 右侧面板。

---

### K-187 界面重做 3：会话流与内联工具调用（`63aceb4`）

- 会话列改成默认 744（正文 696），支持全宽；窄窗口两侧 16。用户消息右对齐、layer-02 气泡、最大 570.5；回复正文 14/22.4。
- 所有工具调用回到会话流，显示为 28 高的行；edit / write 是圆角 8 的文件卡片，展开后是内嵌 diff。思考过程折叠成同样的行，历史思考可点开。
- 审批和提问卡片改成 layer-01 底色 + border-muted 描边；diff 增删色改用 success / danger 的前景色。
- 行间距按 16 / 20 / 32 三档；标签行高度 36。
- 新增 `chat::tests::every_tool_call_renders_as_a_row_in_the_conversation`，调整 `drawer`、`prompt_cards` 的测试。用本地假 OpenAI SSE 服务生成思考、write、bash 和审批卡片，截了浅色、深色图。
- 下一步：K-188 侧栏与标题栏。

---

### K-186 界面重做 2：输入框（`f7e2c3a`）

- 去掉输入框顶部的推理强度按钮行和内联模型列表。底部工具栏从左到右是附件、`提供方 / 模型`、推理强度，右侧发送或停止。
- 模型按钮打开按服务商分组、可搜索的 `Command` 对话框，只列启用的模型；推理强度按钮打开菜单，只在模型支持时出现，「默认」档位透明保留占位，鼠标进入输入框区域或菜单打开时显示。
- 输入框改为 10 像素圆角、composer_fill、1px border-base，聚焦时 border-focus，去掉阴影；发送/停止按钮 28 像素。
- 新增 `UiCmd::Interrupt`，复用 `client.interrupt`，没有改协议或 kithd。
- 浅色、深色截图在 X11 下用 1320×840 窗口（内容是 1280×800）。`just ci` 通过。
- 下一步：K-187 会话流与内联工具调用。

---

### K-185 界面重做 1：主题 JSON 与 token 模块（`6cbf617`）

- 新增 `crates/kith-ui/assets/theme/kith.json`（`Kith Light` / `Kith Dark`），按 [design.md](../design.md) 的语义色映射；`shadow` 关闭，其余 gpui-kit 键按语义色推导，推导值记在 design.md 的「实现时暂定」。
- 新增 `crates/kith-ui/src/theme/tokens.rs`：层色、弱文字、弱边框、覆盖色、尺寸、间距和文字样式；视图通过 `KithTheme::kit()` 和 `KithTextStyle` 取值。
- 内置 Inter Variable 4.1 和 JetBrains Mono 2.304（`crates/kith-ui/assets/fonts/`，附 OFL）。桌面端和 Web 端共用 `kith_ui::theme::init` 注册；Web 端只保留 Noto Sans SC 子集和 IBM Plex Sans 作 CJK 回退。
- 浅色、深色主题的加载和颜色抽查有测试。`just ci` 通过（本机缺 GPUI 的 X11 / fontconfig 开发包，编译时用 `/tmp/opencode/sysroot` 提供 pkg-config，仓库未改）；本机 X11 下截了浅色和深色图。
- 下一步：K-186 输入框。

---

## 2026-12-14

### 界面设计规范与界面重做计划

- 新增 [design.md](../design.md)：以 OpenCode Desktop 为界面基准，缺的书面规则参考 Paseo。Johnny 定了等宽字体用 JetBrains Mono 并内置、对话宽度分标准和全宽两档等事项。
- TASKS 新增 K-185–K-190 六个界面重做任务。

### 确定安装包方案

- Johnny 确认 Desktop 和 Server 两类安装包。K-157、K-106 和 M5 统一按 [ROADMAP §2.8](ROADMAP.md#28-安装包) 验收。

### K-157 两类安装包与预发布（`75de8ac`）

- [GitHub Actions](https://github.com/johnny0x38e/kith/actions/runs/49286812481) 已发布八个包，下载后 SHA-256 校验全部通过。四个平台都验证了 CLI、服务启动和 Web 资源。桌面图形界面的实际安装和日用体验留待试用验证。

- 确认保留 `alpha.1` 标签，`alpha.2` 用 GitHub Actions 构建 Desktop 和 Server。Fedora 本地验证了两类包解压安装、CLI 鉴权、服务启动和 Web 资源读取。

### K-184 桌面端远程连接（`908b9d2`）

- 桌面端新增「设置 → 服务器连接」，支持在本机和远程服务之间切换。项目目录、文件预览和改动内容取自所连服务器。操作步骤见 [README](../../README.md#从另一台电脑连接)。
- Fedora 通过 52 个桌面测试。用独立数据目录启动 kithd，从 Mac 通过 SSH 隧道用设备令牌创建会话、列目录和读取文件。Web 文件树仍由 K-183 跟进。

### 调整 M4 排期

- Johnny 决定推迟 K-163（OpenRouter）和 K-164（OpenCode Zen / Go）。按原有顺序，下一批是 K-150 和 K-154。

### K-182 OpenAI ChatGPT OAuth 与 Responses 适配器（`027d7e5`）

- 按 OpenAI 官方「Sign in with ChatGPT」开源应用规范实现了 PKCE 公开客户端动态注册、本机回调监听、JWKS 验签、`GET /v1/models` 订阅模型发现、带文件锁的自动续期（含 401 强制刷新重试）与登出撤销；凭据保存在 `openai-oauth.json`（0600），客户端不接触令牌。
- 在 `kith-core` 新增无状态 Responses API 适配器（`store = false`、命名空间工具调用、推理摘要与加密推理块同源回放、上下文超限映射）；桌面设置页与 `kith auth login [--no-browser]` / `logout` 接入登录流程，Web 设置页显示订阅状态并支持退出登录，`kith doctor` 识别 OAuth 凭据。登出后不静默回退到 `OPENAI_API_KEY`。
- Ubuntu 上通过全套检查（`fmt-check`、`lint`、`test`、`check-desktop`、`check-wasm`）。所有 OAuth 与 Responses 流程用离线模拟服务验证，未调用线上账号。

### K-177 思考模式与模型目录（`e409a7e`）

- 内置目录由固定版本的 models.dev 数据生成。接口与目录冲突时按接口处理，接口缺失的字段查目录，用户手动设置优先。决定见 [ROADMAP §2.6](ROADMAP.md)。
- 桌面和 Web 可切换会话模型、按模型保存思考设置，在设置页启用模型和修改能力。会话表新增 provider 列，预发布版不迁移旧库。配置示例见[模型设置](../data-model.md#模型设置)。
- Ubuntu 上通过 `just ci`。使用离线样本验证请求，未调用付费模型。

### 模型目录方案与 provider 顺序（只改文档）

- 顺序定为 K-177 → K-182 → K-163 / K-164（OpenRouter、OpenCode Zen / Go 至少排在 K-182 之后）；K-182 的依赖去掉 K-163，只剩 K-177。
- K-177 补充：能力三态加来源，未知留给用户覆盖；模型很多的服务商拉取后由用户勾选启用，启用的模型可编辑；模型身份是 `(provider, model id)`。
- 内置目录改用 models.dev 的数据做构建时快照，取代 2026-12-11「不依赖 models.dev」的决定；运行时不访问 models.dev。继续用自写的 provider 适配器。
- 决定写入 ROADMAP §2.6，设计写入 architecture §10.2，TASKS 的 K-177、K-182 和 thinking-effort.md 同步更新。
- 下一步：K-177。

---

## 2026-12-13

### K-173、K-174：内嵌审批与提问、运行状态行与思考过程显示

- 审批和 `ask_user` 提问改成对话流里的卡片（`66407e7`），不再弹窗。审批卡片跟在对应工具调用后面，提问按 `ask_user` 调用顺序放置；一次只有一张卡片接收输入，其余显示排队；处理完的卡片留下当时的选择。
- 为了重连后还能看到已处理的卡片：`PermissionResolved` 新增可选的 `reply`，会话快照新增 `resolved_prompts`，由 kithd 从持久事件配对得出。旧事件没有 `reply`，按处理方显示「已允许 / 已拒绝」。
- 有未处理卡片且对话没滚到底时，输入框上方出现「有 N 个待处理」，点击滚到底部。
- 运行时输入框上方有状态行：动效、阶段（处理中、思考中、回复中、运行某工具、等待审批、等待回答、压缩、重试）和已用秒数，阶段由事件推出。思考过程显示三选一，存在 owner 配置 `thinking_display`，在设置「通用」标签修改；只有「始终展开」不折叠，折叠后可点开。
- 偏差记录在 `archive/TASKS-done.md` 两行的备注里。

### K-170、K-171、K-172：项目侧栏、主区域标签页、内嵌 diff

- kithd 新增 `POST /v1/projects`（`2df46c7`）：按路径登记项目，沿用 K-128 的 Git 根规则，已登记返回已有项目；两个 `kith-client` 都有 `add_project`。
- 侧栏（`21bacc0`）：所有项目常驻、可折叠，行上有新建会话和项目设置按钮，右键菜单同样两项；会话行有「…」菜单和右键菜单（重命名、归档、删除，删除先确认），显示运行中 / 等待审批徽标，项目折叠时汇总。桌面用系统文件夹选择框添加项目，Web 输入路径。客户端每 3 秒刷新会话列表更新后台会话的徽标。删除非当前会话不再切走视图。
- 标签页：每个会话一组标签，对话固定在最左；diff 和文件预览去重打开、可关闭。文件树单击开预览，右键「引用到输入框」/「用外部编辑器打开」（后者只在桌面）。工具卡片和内嵌卡片都能跳到 diff 标签。
- 内嵌 diff：edit / write 在对话流里有卡片，默认折叠，展开可切合并 / 分栏；重连和快照恢复后仍在。
- 新任务 K-183：Web 端读不到 kithd 机器的磁盘，文件树和预览需要 kithd 的只读文件接口。偏差记录在 `archive/TASKS-done.md` 的三行备注里。

### K-175、K-176：设置分标签、记忆开关、语言和颜色跟随系统

- 设置拆成通用、模型、权限、插件、记忆、项目、远程设备、关于。项目设置是设置里单独的「项目」标签（排在记忆之后，Johnny 2026-12-13 要求），不再有侧栏临时按钮和单独页面。顶部选项目（默认当前会话所在的项目，否则最近使用的），下面是项目记忆、是否使用全局记忆、项目记忆列表、项目默认工作模式、项目沙箱覆盖、项目插件覆盖和只读的 skills 列表；当前会话工作模式从插件标签挪到这里（所选项目是当前会话的项目时显示）。skills 是按会话发现的，没有按项目查询的接口，所以只在所选项目有当前会话时列出；按项目开关 skill 并入 K-158g。`open_settings_at(tab, project)` 给 K-170 的项目行入口用。
- 界面语言和颜色模式默认跟随系统。选跟随系统时 `config.toml` 不写 `locale`，颜色模式缺省为 `system`。桌面用 `sys-locale` 读操作系统语言；Web 读浏览器语言。`KITH_LOCALE` 仍优先。跟随时监听系统外观；标题栏切换写回同一设置。`KITH_PROTO_THEME` 仍可在启动时钉住颜色，直到用户改颜色模式。
- 记忆：`[memory] global` 默认开；`projects.memory_enabled` 默认开；`use_global_memory` 空值跟随全局。会话开始时把生效的两层记在 `sessions.memory_project` 和 `memory_global`，之后改开关只影响新会话。插件页的记忆行和 `kith memory on/off`（`--project` 改当前目录所在项目）读写同一组开关。
- 权限标签仍保留全局沙箱和当前会话的权限模式。这两项不在最初的标签清单里，但原来就在设置页上。
- 下一步：交互优化的第二个 PR，K-170 + K-171 + K-172。

### 预发布数据政策，并新增 CHANGELOG（只改文档）

- 决定：alpha 与 beta（例如 `v0.1.0-alpha.1`、`v0.1.0-beta.2`）不为配置、数据库或其他落盘数据做迁移或向后兼容。首个正式发布版（非 alpha/beta）之前可原地改 `0001_init.sql` 和配置形状，不加兼容层；发布后只追加迁移。K-166 的启动检查保留。
- 根目录新增 `CHANGELOG.md`。用户可见的改动记在 `## [Unreleased]`，英文和简体中文都写。首个正式发布版发出时，这份文件从该版本重新开始，预发布条目删除。
- 下一步仍是交互优化的第一个 PR：K-175 + K-176 + 语言和颜色模式跟随系统。

### 交互优化方案确认，并列入 K-182（只改文档）

- Johnny 确认 K-176：全局记忆开关放 owner 配置 `[memory] global = true`（默认开）；项目记忆开关放 `projects` 表字段（默认开）；项目可单独设「是否使用全局记忆」，空值跟随全局开关；`auto_adopt` 保留。还没发 beta，直接把 `[memory] enabled` 换成新字段，不做旧配置兼容。CLI 为 `kith memory on/off`，`--project` 只改当前项目。插件页的记忆一项读写同一个设置。
- 界面语言默认跟随系统：选项为「跟随系统 / English / 简体中文」。选跟随系统时 `config.toml` 不写 `locale`。桌面读操作系统语言设置（不只看 `LANG` / `LC_ALL`），Web 读浏览器语言。`KITH_LOCALE` 仍优先。
- 颜色模式默认跟随系统：选项为「跟随系统 / 浅色 / 深色」，存 owner 配置。跟随时监听系统外观并即时切换；Web 读 `prefers-color-scheme`。标题栏的深浅色切换写回同一设置。
- K-175：全局设置拆成通用、模型、权限、插件、记忆、远程设备、关于；项目记忆、项目插件覆盖和项目默认工作模式放到项目设置页。
- K-177 方案确认：不做统一档位，每个模型带推理能力描述；与 K-163 同一个 PR，本批不做。
- 新增 K-182：服务商 OAuth 登录，先做 OpenAI（ChatGPT 订阅）。P2，延后，排在 K-163 / K-177 之后。与 K-156（MCP OAuth）不是一回事。
- 任务数改为 189（done 131、todo 36）。下一步实现交互优化的第一个 PR：K-175 + K-176 + 语言和颜色模式跟随系统。

---

## 2026-12-12

### K-097–K-099：Seatbelt profile 与 restricted token 修正

- macOS 的 profile 不再写 `vnode-type PIPE`（`sandbox-exec` 把它当成未绑定变量）。可写根同时带上规范路径，覆盖 `/var` 到 `/private/var` 的符号链接。
- Windows 的 restricting 列表改为合成 NT SID、登录 SID 和 Everyone。用户 SID 仍然不在列表里。`LUA_TOKEN` 被拒绝时去掉该标志再试一次。
- 受限进程不用 `LUA_TOKEN`（完整性级别下降后 `CreateProcessWithTokenW` 会拒绝访问）。`CreateProcessAsUserW` 返回 1314 时改用 `CreateProcessWithTokenW`。标准句柄或桌面打不开时去掉它们再启动，写入限制不变。

### K-097–K-099：OS 沙箱（PR #8）

- bash 在权限判定之后套上 OS 沙箱。macOS 用 Seatbelt，Linux 用 Landlock + seccomp（bubblewrap 可用时套在外面），Windows 用 write-restricted token，Job Object 只负责进程结束时清理。
- 沙箱的决定（默认开启、机制不可用时的行为、可写范围、与权限模式和 Auto 的关系）见 [ROADMAP §2.5](ROADMAP.md#25-2026-12-11-johnny-的决定) 第 12–14 条和 [architecture §7.6](../architecture.md#76-os-沙箱k-097k-099)；各平台机制细节见 [os-sandbox.md](../research/os-sandbox.md)。
- 全局开关在 `config.toml`、`GET/PUT /v1/config`、设置页和 `kith sandbox`。项目覆盖在 `projects.sandbox_override`，空值继承全局。
- 未做：插件和 MCP 子进程（K-180）、Windows 网络强制和重解析点（K-181）。后台 shell（K-179）以后必须走同一套沙箱。
- 下一步：交互优化批次 K-170–K-177。

---

## 2026-12-11

### K-088：Auto 分类器（`100ff9a`）

- 分类器可独立指定 `provider/model`，也可使用不同 provider；留空时使用当前会话的主模型。分类请求与对话隔离，仅包含用户消息和工具调用。
- 调研 Claude Code、Codex、OpenCode 和 Gemini CLI 的审批方式，见 [auto-permissions.md](../research/auto-permissions.md)。离线测试、本地 `just ci` 和 PR #7 三平台 CI 通过并已合入；真实模型验收与 OS 沙箱仍待完成。

### K-161 合入收尾

- PR #5 的 Ubuntu、macOS、Windows CI 全部通过，Command Code 聚合 provider 已合入 main（实现 `5ecaa31`）；Johnny 反馈试用没有问题。
- K-161 标记为完成，下一步按计划设计 K-088 Auto 分类器，并推进 OS 沙箱 K-097–K-099。

### 新增工具任务：`web_search` 与后台 shell（只改文档）

- Johnny 决定把调研市面 Agent（Claude Code、OpenCode、Gemini CLI、Codex、Zed）工具清单得到的两个工具列进内置工具计划：**`web_search`（K-178）**，补上「从问题到 URL」的信息获取缺口；**后台 shell（K-179）**，解决长任务阻塞 `bash` 的问题，也契合 kithd「客户端断开后会话继续跑」。**LSP 语义导航暂不加**（Johnny：难度比较大）。
- 两个任务放 M4，状态 `todo`、P2、排期未定；搜索服务提供方和后台 shell 的交互形态动手前先和 Johnny 确认。K-179 与 K-061 内置终端的边界已写进两边备注：K-061 面向人（交互式 PTY），K-179 面向 agent（后台长任务与输出订阅），互不依赖。
- 同步了 TASKS（K-178、K-179 与统计）、ROADMAP（§2.5 决定 11、M4 范围与任务列表、§7 对照表）、architecture（§8 内置工具集、§20 工具组件）。下一步是 PROGRESS「下一步」里的 K-088 与 OS 沙箱。

### 思考模式设置缺口

- Johnny 提议统一常见思考强度：能从服务商获得能力信息时做映射，拿不到时允许用户自行配置，并参考 OpenCode 的多 provider 设计。具体档位、能力来源和映射规则待讨论，见 K-177。
- 已核对 OpenCode 模型变体文档与多个服务商的 reasoning 参数和能力列表，记录于 [thinking-effort.md](../research/thinking-effort.md)；未使用密钥发送真实推理请求。
- Johnny 反馈 Command Code 试用没有问题，并指出缺少 thinking / effort 选项；GUI 交互留到后面的优化批次。
- `ModelPrefs.thinking` 已定义 `default/off/low/high/max`，但主循环构造普通对话请求时使用默认值，没有读取该配置；设置页也没有入口。适配器已有部分参数映射，不能据此认为配置已经生效。
- 新增 K-177，先确认配置作用范围、默认值及模型能力，再接入请求和界面。思考内容如何展示仍由 K-174 处理。

### K-161：Command Code 聚合 provider（`5ecaa31`）

- 接入预设和模型协议覆盖：模型列表只支持 Messages 时使用 Messages，同时支持 chat 时使用 chat；配置覆盖优先。两种协议均可使用 Bearer 鉴权和额外 header。
- 设置页可刷新和选择模型，列表按 provider 缓存 24 小时；刷新失败使用已有缓存。真实模型列表样本、协议路由、本地 HTTP 往返和工具调用录制回放已加入测试。
- 验证：本地 `just ci` 与 PR #5 三平台 CI 通过，Johnny 反馈试用没有问题；PR #5 已合入。

### K-160：模型 ID 支持斜杠（`df71aac`）

- provider 保存和设置页使用相同校验规则，允许模型 ID 内含 `/`，拒绝空白字符和首尾 `/`。模型规格仍按第一个 `/` 分隔 provider 和模型。
- 验证：保存后重新加载和解析的测试、本地 `just ci` 及三平台 CI 通过；PR #3 已合入。

### K-087：MCP 适配器实现（`51ac93f`、`b6724ae`、`288eb35`）

- 现有进程插件使用自有 JSON-RPC 方法，不能直接连接 MCP server；项目声明还需要在发现和启用时保持项目隔离。
- 查阅 MCP Rust SDK 文档：当前 SDK 不再提供旧式双端点 HTTP+SSE 传输，需要单独处理。实施计划保留本地 stdio、Streamable HTTP、旧式 HTTP+SSE、项目显式开启和权限检查的验收。
- 全局插件 manifest 增加 `mcp_stdio` 运行时：MCP 握手、通知、工具分页、命名空间及调用结果转换；工具至少为 R2。mock 子进程测试覆盖握手、分页、通知、调用、错误和停用。取消调用时终止当前连接，避免剩余响应与下一次调用混淆。
- 远程 HTTP 在独立适配器子进程中运行；Streamable HTTP 使用 MCP Rust SDK，旧式 HTTP+SSE 检查服务端给出的 POST 地址与原 URL 同源。header 和进程环境变量从环境或 `api_keys.toml` 读取，HTTP 禁止跟随重定向。
- 项目声明按项目隔离，只接受所属项目的显式开关；全局启用或重载不能绕过。桌面和 Web 对项目声明只显示项目开关。
- PR 的 Windows CI 曾在项目 MCP 工作目录测试失败：实际路径为普通格式，预期路径经过规范化后带 `\\?\` 前缀；测试改为分别规范化两边的路径后再比较，修复后 Windows CI 通过。
- 验证：`just ci` 通过；模拟测试覆盖本地进程、两种 HTTP 传输、header、跨来源地址与重定向、项目授权和禁用后的模型请求。尚未连接真实 Context7 或其他远程 MCP 服务。
- 已快进合入 main；接着做 Command Code provider（K-160、K-161）。

### 记录 Johnny 2026-12-11 的决定（只改文档，`332b3b0`）

- **K-167**「总是允许」默认作用域改为本项目。**K-168** 加 Apache-2.0 `LICENSE`（Q13 已决定）。**K-169** README 加「从源码运行」。K-166 的启动错误不再提示删除文件（补充）。
- **顺序**：K-087 MCP → Command Code provider（K-160、K-161）→ K-088 Auto + OS 沙箱 → 交互优化批次（K-170–K-176）→ K-163、K-164 → K-150、K-154 → 其余暂缓。Q1、Q8 随之确认为已决定。
- **Q7**：OS 沙箱提前到 M4，与 Auto 一起做；K-097–K-099 从 M5 移到 M4。**Q11**：PWA 允许，只用一个手写的静态 `sw.js`。**Q16**：不加密数据库，依赖操作系统磁盘加密，K-105 取消。至此 architecture §16 的 Q1–Q17 全部有结论。
- **暂缓**：P2 任务 K-147–K-157 继续暂缓，除了 K-150 图片附件和 K-154 完成通知，它们改回 `todo` 并移到 M4。K-156 缩小为只做 MCP 的 OAuth；HTTP / SSE 传输和静态 header 并入 K-087（architecture §9.6 已改）。
- **中转 provider**：新增 K-160（模型 ID 允许 `/`）、K-161（聚合 provider 基础加 Command Code 预设，含 Claude 和动态模型列表）、K-163（OpenRouter）、K-164（OpenCode Zen / Go，只用 API key）；调研方案里单独的 K-162（动态模型列表）因 Johnny 决定第一版就支持 Claude 而并入 K-161，K-162 标为已取消。不依赖 models.dev。设计写进 architecture §10.1。
- **交互优化批次**（新增 K-170–K-176）：K-170 侧栏（项目常驻、会话菜单、添加项目、工作区切换）；K-171 主区域标签页；K-172 对话流内嵌 diff；K-173 审批和提问内嵌；K-174 运行状态行与思考过程设置；K-175 设置页分标签与项目设置页；K-176 记忆开关重设计（设计待确认）。多窗口和标签分屏记为后续增强。设计写进 architecture §14.4、§12。
- 核对设置页现有项后，标签比 Johnny 说的多一个「远程设备」，「关于」是新增内容（K-175）。
- 任务统计改为 183 个：新增 K-160–K-164、K-170–K-176 共 12 个，K-105 和 K-162 取消，K-150、K-154 解除暂缓，K-097–K-099 移到 M4。统计表原来的 todo 数多算了 1，已按实际行数更正。
- 同步：TASKS（统计、执行顺序、新增任务）、ROADMAP（§0.6、新增 §2.5、M4 / M5 / 暂缓 / 已取消、§5.1、§5.2、§7）、architecture（§1.2、§7、§9.5、§9.6、§10.1、§12、§14.4、§16 的 Q1 / Q7 / Q8 / Q11 / Q16、§19、§20）、data-model §7、AGENTS.md 的 MCP 一句。

### K-169：README 加「从源码运行」（`dfb1559`）

- 新增「从源码运行 / Run from source」一节：先决条件（固定的 Rust 工具链、just、C 编译器、Linux 的 GPUI 系统库、Web 端的 `wasm-bindgen-cli` 0.2.130）、`just kithd` + `just desktop`、`kith` CLI 常用命令和审批快捷键、Web 端 `just web-build`、数据目录 `~/.kith` 与 `KITH_HOME`、在设置页或用环境变量配置 API key，并提到 `v0.1.0-alpha.1` 标签。
- 核对方式：用临时数据目录启动 `kithd`，确认首次启动只生成 `kith.db`、`token`、`logs/`、`plugins/`，`config.toml`、`providers.toml`、`api_keys.toml` 要保存设置后才有；`kith project list`、`kith doctor` 能连上。Linux 系统库清单与 CI 和 architecture §14.2 一致。
- Johnny 要求：README 不写「改了表结构就删数据库」之类的建议，只说明预发布阶段不迁移、版本不一致时 `kithd` 拒绝启动。
- 没验证：macOS / Windows 上 C 编译器的具体要求是按 rusqlite 内置 SQLite 的常识写的，CI 没有单独检查。

### K-168：添加 Apache-2.0 许可证（`210bbd5`）

- Johnny 决定（Q13）：许可证用 Apache-2.0。仓库根目录新增 `LICENSE`，是 apache.org 的 Apache License 2.0 官方全文（11358 字节，SHA-256 `cfc7749b…`）。
- workspace 的 `[workspace.package]` 早就写了 `license = "Apache-2.0"`，12 个 crate 全部 `license.workspace = true`，不用再改。
- README 末尾加了许可证一节。仓库可见性不变，仍是私有。
- ROADMAP §5.1 第 6 条、§5.2 和 architecture §16 的 Q13 标为已决定。

### K-167：「总是允许」默认作用域改为本项目（`2c5d74a`）

- Johnny 决定：审批时点「总是允许」，默认写的规则作用域是本项目（原来是本会话）。仍可选本会话或所有项目。
- 桌面和 Web：审批弹窗的作用域默认选「本项目」。CLI：`A` / `always` 和 `p` / `project` 都写本项目规则，新增 `s` / `session` 写本会话规则，`g` / `global` 不变；中英文提示文案同步。
- kithd 和 kith-core 没有默认值（作用域由客户端选择），不需要改。
- 测试：CLI 输入解析单测；`ui-tests` 下的点选测试（点「总是允许」再点确认，发出的回复是本项目作用域）。`cargo test -p kith-ui --features ui-tests` 通过。
- ROADMAP §5.1 第 5 条标为已决定。

### K-166 补充：启动错误不再提示删除文件（`98d4e4c`）

- Johnny 要求：schema 不一致的启动错误不能让用户去删数据库或任何文件。
- `open_and_reconcile_store` 的错误改为中英双语的一句话：数据库版本与当前 kithd 不一致（预发布版本的表结构已变更），无法启动；后面附数据库路径和缺失的表或列，只用于排查，没有任何删除指引。
- 测试：kithd 单测断言中英两句、路径和缺失的表都在，并且不含「delete」「删除」。
- 同步 TASKS（K-166 验收标准）、architecture §11.1、data-model §7 里的说明。

### K-166：启动时检查数据库 schema 是否过旧（`94d9972`）

- 问题：开发期原地改 `0001_init.sql`，旧库里 `schema_migrations` 已记录 `0001_init`，启动时不会重建表；旧库缺 `sessions.project_id` 等列时，kithd 照常启动，之后每个请求都报 `internal session error ... no such column`。
- 修复：`Store::schema_mismatch` 按 `MIGRATIONS` 在内存里新建一个库，逐表比较表是否存在、列是否齐全（`pragma_table_info`）。`open_and_reconcile_store` 发现差异就返回错误，kithd 启动失败并提示：数据库是过旧的预发布 schema，预发布阶段的 schema 变更不做迁移，请删除该文件（以及旁边的 `-wal`、`-shm`）后重新启动。多出来的表或列不算差异。
- 测试：store 单测覆盖新库、缺表的旧库和 `sessions` 缺 `project_id` 的旧库；kithd 单测覆盖启动拒绝旧库、新库和当前库正常启动。

### K-165：保存 provider 设置后立即生效（`c38c897`）

- 问题：`kithd` 只在启动时构建一次 provider 注册表；设置页保存 API key 后文件已写入，但运行中的注册表仍是 `unconfigured`，界面显示 `unconfigured/unconfigured`，对话报 `auth: no LLM provider configured`，要重启才生效。
- 修复：`PUT /v1/providers` 保存成功后用 `load_provider_registry` 从磁盘重建注册表，替换 `SessionManager` 里 `RwLock` 保护的当前注册表。已加载的会话不直接持有 provider，而是持有 `RegistryProvider`，每次调用时按会话的 `provider/model` 从当前注册表解析；`unconfigured` 会话仍发 `unconfigured` 模型名时改用当前默认模型。压缩模型和标题模型同样跟随当前注册表。
- 桌面和 Web 保存 provider 后重新拉取会话列表，输入框旁的模型名随之更新。
- 测试：路由级测试启动一个本地 OpenAI 兼容的模拟服务，无 key 启动、创建会话、保存 key，然后会话列表、快照和新会话都显示 `deepseek/deepseek-flash`，已加载会话的一轮对话到达模拟服务。
- 新增任务 K-165（本条）和 K-166（启动时检查数据库 schema 是否过旧）。K-160–K-164 预留给中转 provider 接入。

### K-158d：工作模式与插件开关的界面（`98eb4b3`）

- `kith-ui`：会话工具栏在权限模式标签旁加工作模式按钮，点一下在编码 / 办公之间切换（下一轮生效）；命令面板新增「切换工作模式」。设置页新增三块：当前会话工作模式、项目默认工作模式（用于新会话）、插件列表。插件列表按当前会话的项目和工作模式显示是否生效，每个可开关的插件有「全局」和「本项目」两组三态按钮（开 / 关 / 默认）；`builtin.memory` 显示「由配置文件控制」。
- 桌面和 Web 的 `UiCmd` 新增 `SetWorkMode`、`SetProjectWorkMode`、`RefreshPlugins`、`SetPluginGlobal`、`SetProjectPlugin`，`UiUpdate` 新增 `WorkMode`、`Project`、`Plugins`；改开关后重新拉取插件列表，快照同步会话的 `work_mode`。
- `kith-i18n`：中英文文案。
- 顺带修好 `ui-tests` 特性下的测试代码（`SessionSnapshot` / `SessionSummary` 缺 `work_mode`，`Project.default_work_mode` 类型变了）。
- 验证：`just ci` 通过，`cargo test -p kith-ui --features ui-tests` 通过；界面没有手动点测。
- **K-158 主体完成**（K-158a–f）；K-158g（skills 开关和插件 skills 目录）是第二批。

### K-158e：插件提示词段（`84b277e`）

- `kith-plugin-api`：manifest 新增 `prompt`；`InitializeResult.prompt`、`Contributions.prompt`（有就覆盖 manifest）。
- `kithd`：分片快照的 `PluginSlice.prompt`（去首尾空白，单个插件上限 16 KiB，超出截断并标注）；turn 开始时，on-demand 且有工具的插件把提示词段放进清单项，随 `plugin_load` 结果返回；eager 插件和没有工具的插件拼成 `## Plugin <id>` 段，放进 `Agent.plugin_prompt`（system prompt 里排在模式段之后，上下文视图里叫 `plugin_prompts`）。不生效的插件不出现。
- **范围调整**：插件自带的 skills 目录没做。skills 注册表现在在会话加载时建一次，要支持插件 skills 得改成每个 turn 按生效插件重建索引，改动不小，挪到 K-158g（和 skills 开关一起做）。
- 测试：`plugin_prompt` 优先级与截断单元测试；`process_plugin.rs` 端到端（eager 插件的 manifest 提示词进 system prompt；on-demand 插件 `initialize` 给的提示词只在 `plugin_load` 结果里出现；两者全局关闭后，新会话请求的 system 和 tools 里没有插件 id、提示词、`plugin_load` 或清单）。
- 下一步：K-158d（桌面和 Web 界面）。

### K-158f：按需加载（插件清单与 `plugin_load`）（`2f288bf`）

- `kith-plugin-api`：manifest 新增 `load`（`eager` | `on_demand`，缺省 `on_demand`）；内置记忆插件标为 `eager`。
- `kith-core` 新模块 `plugin_catalog`：`PluginCatalogEntry`、`render_catalog`（system prompt 的 `# Available Plugins`：插件 id、一句描述、工具名）、`loaded_plugins` / `hidden_tools`（从会话历史里成功的 `plugin_load` 调用推出已加载的插件，不另存）、内置 R0 工具 `PluginLoadTool`（返回工具列表和插件的提示词段，未知插件返回错误并列出可选项）。`Agent.plugin_catalog` + `set_plugin_catalog`；`step_tools` 去掉未加载插件的工具并加上 `plugin_load`；`resolve_tool` 认 `plugin_load`；直接调用未加载插件的工具仍可执行；子 agent 的清单按它的工具白名单过滤。清单段排在 skills 之后、memory 之前。
- `kithd`：turn 开始时，生效插件里 `on_demand` 且有工具的进清单，`eager` 的照旧直接进 `tools`；上下文视图的插件项加 `on_demand`、`loaded`，提示词段多一个 `plugins`；`kith chat` 的 `/context` 显示「listed, load on demand」或「loaded」。
- 测试：`plugin_catalog` 单元测试（只认成功的加载、隐藏其余、清单文本、`plugin_load` 输出与 R0）；`process_plugin.rs` 端到端（第一步只有清单和 `plugin_load`，加载后下一步带上工具并执行成功，下一个 turn 仍保持已加载，上下文视图一致）；`kith-core/tests/unavailable_tool_history.rs`：Anthropic、OpenAI 兼容、DeepSeek 的请求构造在历史含已不可用工具调用时照原样回放调用和配对结果（DeepSeek 带 reasoning 回放）。**这些是离线请求体测试；没有 API key，没有在真实 provider 上验证。**
- 已有的进程插件测试改用 `eager` manifest（它们直接断言工具 schema）。
- 下一步：K-158e（插件提示词段；skills 目录视规模决定）。

### K-158c：开关 API、客户端与 CLI（`457a560`）

- `kithd` 路由：`GET /v1/plugins?project=&work_mode=` 每行加 `toggleable`、`work_modes`、`global`、`project`、`effective`、`work_mode`（模式缺省用项目默认，再缺省 `coding`）；`PUT /v1/plugins/{id}/global` 和 `PUT /v1/projects/{pid}/plugins/{id}`（`{ enabled: true | false | null }`，null 清除覆盖）；全局关会停进程，全局开只记偏好、由下一个 turn 按需启动；`builtin.memory` 返回 400，未知项目返回 404。`/v1/plugins/{id}/enable`、`disable` 保留（写全局覆盖并立即启停）。
- `GET /v1/sessions/{id}/context`：返回下一个 turn 的提示词段（`base` / `work_mode` / `instructions` / `skills` / `memory`）、工具 schema 及来源（`builtin` 或插件 id）、skills、生效插件（是否已在运行）、消息数和粗略 token（字符数 / 4）。turn 进行中 500ms 拿不到会话锁返回 409。instructions 和 memory 是上一个 turn 刷新后的内容。类型放在 `kith-protocol::context`，客户端共用。`kith-core` 新增 `Agent::system_prompt_sections` 和 `Agent::request_tools`，`compose_system_prompt` 改为拼接这些段，输出不变。
- `kith-client`（原生与 WASM）：`CreateSessionOpts.work_mode`；`CreatedSession`、`SessionSummary`、`SessionSnapshot` 带 `work_mode`；`PluginSummary` 带开关字段；新增 `set_work_mode`、`set_project_work_mode`、`list_plugins_for`、`set_plugin_global`、`set_project_plugin`、`session_context`。
- CLI：`kith run|chat --work-mode coding|office`（新会话的模式；配合 `--session` 时先切换）；`kith chat` 的 `/work-mode [coding|office]` 和 `/context`；`kith plugin list [--project] [--work-mode]` 多一列 `global=… project=… effective=…`（`builtin.memory` 显示 `config.toml`）；`kith plugin enable|disable|reset <id> [--project]`；`kith project mode <id> [coding|office]`；中英文文案。
- 测试：`process_plugin.rs` 新增开关 API 与上下文视图的端到端测试，包括**零开销断言**：全局关闭并清除项目覆盖后，新会话请求的 system、tools 和 messages 序列化后不含插件 id；`plugin_cmd.rs` 覆盖列表列、项目覆盖和全局 reset；`/work-mode`、`/context` 解析；`approx_tokens`。
- 下一步：K-158f（按需加载：插件清单与 `plugin_load`）。

### K-158b：插件开关持久化、生效规则与按需启动（`0841072`）

- `kith-plugin-api`：manifest 新增 `work_modes`（缺省空 = 两种模式都开）和 `default_enabled_in(mode)`。
- `kith-store`：`0001_init.sql` 原地把 `plugins.enabled` 改成可空（NULL = 跟随模式默认，旧开发库需删掉重建）；新增 `PluginPrefsRepository`（注册、全局三态、项目覆盖增删；项目覆盖行不存在 = 不设置）。
- `kithd`：`PluginPrefs` trait（daemon 用 `StoreHandle`，单独的 `PluginManager` 用内存实现）和纯函数 `effective(project, global, manifest, mode)`；插件快照按插件分片，`snapshot_for(ids)` 只给生效的插件取租约；每个 turn 开始时算生效集合并 `ensure_active`，启动失败发持久事件 `AgentEvent::PluginUnavailable`，turn 照常跑（CLI 打一行提示）；上次启动失败的插件下个 turn 会再试一次。
- `PluginHost::enable` / `disable` 现在写全局覆盖（开 / 关）再启停进程；新增 `reset_global`（清全局覆盖，不停进程）和 `set_project_override`（不启停进程，由下一个 turn 按需启动）。`builtin.memory` 不进开关，enable / disable 直接报错并指向 `[memory] enabled`。启动时和列插件时把已发现的插件登记进 `plugins` 表，保留已有覆盖。
- 测试：`effective` 三层优先级、store 往返与清除、manifest `work_modes` 缺省；`process_plugin.rs` 新增端到端测试（turn 前不启动；编码模式只启动并暴露两模式插件；切到办公模式后办公插件加入；坏插件发 `PluginUnavailable` 但 turn 完成；项目覆盖关闭后工具消失；全局关闭坏插件后不再通知；`builtin.memory` 不能停用）；`kith/tests/plugin_cmd.rs` 改用一个进程插件测启停（原来拿 `builtin.memory` 测，现在会被拒绝）。
- 下一步：K-158c（插件开关、上下文查看的 API、客户端与 CLI）。

### K-158a：工作模式类型、会话与项目字段、切换记录（`e42b14b`）

- `kith-protocol` 新增 `WorkMode`（`coding` / `office`，`work_mode` 模块），`Project.default_work_mode` 改用它；新增持久事件 `AgentEvent::WorkModeChanged`。
- `kith-core`：`EntryKind::WorkModeChange`（不产生模型消息）；`SessionState.work_mode`，子会话继承父会话的模式并写进子会话行；`Agent.work_mode_prompt` 放在基础提示词之后，`Agent.turn_notes` 在用户消息之后提交为上下文消息。
- `kith-store`：`0001_init.sql` 原地给 `entries.kind` 加 `work_mode_change`（旧开发库需删掉重建）；`OwnerSession.work_mode`、`NewOwnerSession.work_mode`、`Store::set_session_work_mode`、`ProjectRepository::set_default_work_mode`。
- `kithd`：创建会话可带 `work_mode`（缺省项目默认）；快照、列表和创建响应带 `work_mode`；`PUT /v1/sessions/{id}/work-mode` 写列、追加 entry（turn 进行中时排队到 turn 结束）、发事件；`PATCH /v1/projects/{id}` 改项目默认模式；每个 turn 按当前模式加模式段（`prompt-work-mode-*`，中英文），模式和模型上次见到的不同时加一行切换说明（D6）。办公模式不去掉任何内置工具（D2）。
- 测试：`kithd/tests/work_mode.rs`（切换、entry、事件回放、提示词段、切换说明只出现一次、办公模式下 write / edit / bash 仍在、项目默认模式）、store 的 entry 往返与列更新。
- 已知限制：切换后、下一个 turn 前 kithd 重启，切换说明会丢失（模式段仍正确）。
- 下一步：K-158b（插件开关持久化、生效规则与按需启动）。

### K-158：工作模式与插件开关的设计决定

- **Johnny 2026-12-11 确认**：D1 生效 = 项目覆盖 ?? 全局覆盖 ?? 模式默认（三态，不做会话级覆盖）；D2 办公模式不去掉任何内置工具，模式只影响插件默认开关和 system prompt；D3 插件进程在 turn 开始时按需启动，失败不让 turn 失败、发可见通知；D4 skills 开关存 `skill_overrides`，第二批做；D5 按需加载（插件清单 + `plugin_load`）这次一起做；D6 切换模式写 `work_mode_change` 记录和 `WorkModeChanged` 事件，下一个 turn 给模型加一行说明。另定：项目声明的 MCP server 等永不自动启动；开发期 schema 原地改 `0001_init.sql`，不做旧库迁移，本地开发库删掉重建。
- K-158 拆成 K-158a–g（TASKS 新增 7 行，共 166 个任务），K-158 改为 `doing`；architecture §9.5、data-model §6.1 与 §8、ROADMAP 已同步。
- 下一步：K-158a（`WorkMode` 类型与会话、项目字段）。

### Windows CI：插件目录监听测试

- GitHub Actions 在 `f51da05` 上只有 `windows-latest` 失败：`crates/kithd/tests/process_plugin.rs` 第 5 步在 beta 仍为 Active 时删除它的目录，Windows 返回错误码 32（文件被占用）。原因是进程插件以插件目录为工作目录启动，Windows 不允许删除正在被进程当作工作目录的目录；Unix 没有这个限制。
- 测试只在 Windows 上先 `disable` beta，等子进程退出后再删目录，随后的 `Uninstalled` 事件和空快照断言两个平台保持一致；Unix 仍测试直接删除运行中的插件。`process_plugin.rs` 里其余测试没有删除或改名运行中插件目录的操作。
- `docs/architecture.md` §9.4 补一句：Windows 上要先停用或卸载插件，再删它的目录。
- 下一步：推送后确认 Windows CI 通过，再与 Johnny 对齐 K-158、Q1 或 Q8 的设计。

### K-141：Skills、自定义 subagent 与斜杠命令（`42ad7d9`）

- **设计确认（Johnny，2026-12-11）**：同时扫描 `KITH_HOME/{skills,agents,commands}` 与项目 `.kith/`，并只读兼容 `.agents/skills` 与 `.claude/{skills,agents,commands}`（优先级 `.kith > .agents/.claude > KITH_HOME`）；增加内置只读 R0 工具 `skill({ name })` 按需读取全文；在 `kithd` 的 `send_message` / `steer` / `send_now` 服务端统一展开自定义 `/<cmd> [args]`（支持 `$ARGUMENTS`）。
- `kith-protocol` 新增 `extensions` 线上传输类型；`kith-core::extensions` 实现轻量 YAML frontmatter 解析、多目录发现与优先级覆盖、`# Available Skills` 紧凑索引、`SkillTool`、`agents/*.md` 转为 `SubagentSpec`（仍走 `tighten` 权限收紧）以及斜杠命令模板展开；同时修复 SQLite 下 subagent 子会话缺少 `sessions` 行导致外键失败的问题（`SessionStore::ensure_child_session`）。
- `kithd` 新增 `GET /v1/sessions/{id}/extensions` 与服务端斜杠命令展开，`kith-client`（原生 + WASM）接入 `list_extensions`；`kith chat` 新增 `/skills`、`/agents`、`/commands`；`kith-ui` 命令面板（Cmd/Ctrl+K）展示当前会话的自定义斜杠命令并支持直接发送或预填参数；补齐中英文文案、优先级单测与端到端测试；`just ci` 通过。
- 下一步：与 Johnny 对齐 K-158（工作模式与插件开关）、Q1（K-087 MCP 适配器）或 Q8（K-088 Auto 分类器）的设计，并推送 `main` 至远端。

### K-140：文件改动检查点与撤销（`c0198e4`）

- **设计确认（Johnny，2026-12-11）**：采用工具写前快照（只捕获 `write` / `edit` 改到的文件，不追踪 `bash` 副作用）；回退只恢复磁盘文件、保留对话历史；回退前检测到用户外部改动时整次中止并列出冲突文件，不覆盖。
- `kith-protocol` 新增 `CheckpointId` 与 `checkpoint` 线上传输类型；`kith-core::checkpoint` 实现 `CheckpointStore`、`TurnCheckpointRecorder`、`plan_restore` 与 `apply_restore`，在 `Agent` 执行 `write` / `edit` 之前记录 turn 内首次改动前的原文件（上限 10 MiB）与写后 SHA-256，并在同一 turn 的 subagent 写操作中共享记录器。
- `kith-store` 在 `0001_init.sql` 新增 `checkpoints` 和 `checkpoint_files` 表，实现 `CheckpointRepository` 与 `StoreHandle::CheckpointStore`；`kithd` 接入 `GET /v1/sessions/{id}/checkpoints` 与 `POST /v1/sessions/{id}/checkpoints/{cid}/restore`（支持 `dry_run` 预览、Git 暂存区提示、回退后清理 `ReadTracker` 并在会话恢复时衔接 `turn` 计数）。
- `kith-client`（原生 + WASM）、`kith chat`（`/checkpoints`、`/rewind [id]`、`/undo` 与冲突中止提示）和 `kith-ui`（桌面与 Web 共用的会话操作面板检查点列表、冲突告警与确认回退）均已接通，补齐中英文文案和全栈测试；`just ci` 通过。
- 下一步：推进 K-141（Skills / 自定义 subagent / 斜杠命令），或先对齐 K-158 / Q1 / Q8 的设计。

### K-084：插件热插拔（目录监听与崩溃自动重启）（`2f21d66`）

- `kith-plugin-api` 新增 `RestartPolicy`（默认最多连续重启 5 次、1s–30s 指数退避、60s 稳定运行后重置计数）与 `PluginLifecycleEvent` 生命周期事件。
- `kithd::plugins` 拆分为 `plugins.rs`、`plugins/process.rs`、`plugins/watcher.rs`：使用 `notify` 监听 `<KITH_HOME>/plugins/` 并防抖与指纹比对，自动发现新插件、对运行中插件做原子热重载（配置损坏时保留旧实例）、移除目录时卸载；`ActivePluginSnapshot` 携带实例租约，旧实例等待所有持有它的 turn 结束或排空超时后再执行 `deactivate`。
- `ProcessTransport` 独立监控子进程退出，空闲崩溃与 RPC 中途崩溃均触发指数退避自动重启，达到重试上限后转 `Failed` 并发出通知；`SessionManager` 改为在每个 turn 开始前获取最新插件快照，保证运行中 turn 沿用起始快照、下一 turn 切换新版本；`kithd` 退出时调用 `PluginManager::shutdown()` 清理子进程。
- `crates/kithd/tests/process_plugin.rs` 新增目录监听（发现 / 自动重载 / 损坏 manifest 保留旧实例 / 移除卸载）、turn 期间热重载与旧实例排空、RPC 中途与空闲崩溃自动重启、连续崩溃超上限转 `Failed` 及修复后监听恢复 4 组端到端测试；`just ci` 通过。
- 下一步：推进 M4 剩余无阻塞 P1 任务（K-140 检查点撤销或 K-141 Skills / 自定义 subagent），或先讨论 K-158 / Q1 / Q8 设计。

---

## 2026-12-10

### 文档核对与收口

- 补齐 `TASKS.md` 中 K-093 的提交号（`2c65715`），确认全表 159 项统计与各分组一致（done 109 / todo 28 / blocked 13 / canceled 9）。
- 同步 `ROADMAP.md` §0.6（M4 状态更新为 `进行中（12/29）`）与 §7.1/§7.2 对照表，同步 `architecture.md` §20 组件一览。
- 下一步：推送 `main` 至远端；下次从 M4 剩余无阻塞 P1 任务（K-084 / K-140 / K-141）或待定设计对齐继续推进。

### K-145：远程访问：TLS 与设备令牌（`38a7c66`）

- `kithd` 新增 `tls` 模块（基于 `rustls` + `tokio-rustls` + `hyper-util`），支持 `--tls-cert` / `--tls-key` / `--allow-remote` / `--allowed-hosts` 及对应环境变量；`ListenConfig::validate` 对非 loopback 监听强制要求远程开关、TLS 和有效鉴权，否则启动失败；TLS 模式下会话 Cookie 始终附加 `; Secure`。
- `kith-protocol::auth` 与 `kithd::auth` 实现 `kith_dev_` 设备令牌（32 字节随机数、库内仅存 SHA-256 摘要，并纳入 `kith_core::redact` 脱敏规则），新增 `GET/POST /v1/auth/devices` 与 `DELETE /v1/auth/devices/{id}`，同时支持 API Bearer 鉴权和换取会话 Cookie。
- `kith-client`（原生 + WASM）、CLI（`kith auth device create/list/revoke`）与 `kith-ui` 设置页接入设备令牌签发、查看与撤销；`docs/web.md` 补充内置 TLS 与反向代理部署步骤；新增设备令牌与真 TLS 端到端测试；`just ci` 通过。
- 下一步：与 Johnny 确认下一批 M4 P1 任务（K-084 插件热插拔、K-140 检查点撤销或 K-141 Skills / 自定义 subagent）。

### K-079：owner 口令登录（Web 远程）（`a4a6cc6`）

- `kith-store` 新增 `credential_repo`，读写单用户 `credentials` 表（同时支持 `password` 与 K-145 预留的 `device`）。
- `kithd` 接入 `argon2`（Argon2id + 16 字节随机盐）在 `spawn_blocking` 中校验和哈希口令，新增 `GET /v1/auth/methods`、`PUT /v1/auth/password`、`DELETE /v1/auth/password`，`POST /v1/auth/session` 同时支持 Bearer token 和口令登录并按客户端 IP 实施失败限速（超限返回 `429` + `Retry-After` + `rate_limited` 错误码）。
- Web 登录页（`crates/kith-web/www/index.html`）按 `/v1/auth/methods` 展示口令与访问令牌切换，并展示限速提示；CLI 新增 `kith auth set-password [--password-stdin]` / `clear-password`，补齐单元测试与集成测试；`just ci` 通过。
- 下一步：继续推进 K-145（远程访问：TLS 与设备令牌）。

### K-139：手动压缩与会话分叉（`9bcccb3`）

- `kith-core` 新增 `compaction::compact_at` 和 `Agent::compact_now`，手动触发 microcompact、`PreCompact` hooks 与摘要落盘并广播 `Compaction` 事件；`kith-store` 新增 `Store::fork_session`，可从当前叶节点或任意 `entry_id` 克隆分支生成独立会话。
- `kithd` 新增 `POST /v1/sessions/{id}/compact` 与 `POST /v1/sessions/{id}/fork`，并在 `SessionSnapshot` 中返回当前分支的 `entries` 摘要；`kith-client`（原生 `HttpSseTransport` 与浏览器 `FetchSse`）接入 `ClientCommand::Compact` / `Fork` 及对应方法。
- `kith chat` 新增 `/compact`、`/entries`、`/fork [entry_id]` 命令；`kith-ui`（桌面与 Web 共用）在会话操作页提供手动压缩、当前分叉和按历史节点分叉入口，补齐中英文文案与集成测试；`just ci` 通过。
- 下一步：与 Johnny 确认下一批 M4 P1 任务（K-079/K-145 远程访问、K-084 插件热插拔、K-140 检查点撤销或 K-141 Skills / 自定义 subagent）。

### K-144：日志、诊断与稳定错误码（`ec5aee0`）

- `kith-protocol` 新增 `error::{ErrorCode, ErrorPayload, ErrorEnvelope}`，`kithd` 路由返回带稳定错误码与 `params` 的错误响应（含 `invalid_locale` 参数）；`kith-client` 解析为结构化 `ClientError::Api`，`kith-i18n::localize_error`、CLI 与桌面/Web 界面均按当前语言渲染错误。
- `kithd` 新增 `logging` 模块，支持 `KITHD_LOG` / `RUST_LOG` 级别过滤、`<KITH_HOME>/logs/kithd.log` 按大小滚动与旧备份清理（默认 10 MiB / 保留 5 份），并与 `RedactingMakeWriter` 联动脱敏。
- CLI 新增 `kith doctor [--json]`，依次检查 kithd、端口、token（含 0600 权限与鉴权）、provider API key 与 SQLite 数据库；测试覆盖日志滚动、错误码本地化和 `doctor` 在线/离线诊断；`just ci` 通过。
- 下一步：推进 K-139（手动压缩与会话分叉）。

### K-143：工具输出与日志的密钥脱敏（`638ba50`）

- 新增 `kith_core::redact`（`redact_secrets`、`redact_event`、`RedactingWriter`），对 PEM 私钥块、常见服务商 API key / token、JWT、`Authorization` / `Bearer` 凭据和敏感键值赋值打码，保留占位符与普通代码。
- `Agent` 在工具结果、`ItemCompleted::ToolCall` 摘要、`Error` 事件和 `tool_calls.output_summary` 统一脱敏；`kithd` 的 `EventHub::emit` 复检事件，并通过 `RedactingMakeWriter` 对 `tracing` 日志脱敏。
- `kith-tools` 识别 `.env`（排除 `.env.example` 等模板）、私钥文件与常见凭据文件，读取时风险升为 R2（要求审批）并在摘要中提示可能包含密钥。
- 测试覆盖脱敏规则、Agent 工具结果与审计摘要、日志脱敏和敏感文件读取风险；`just ci` 通过。
- 下一步：推进 K-079（owner 口令登录）、K-139（手动压缩与分叉）或 K-144（日志、诊断与稳定错误码）。

### K-146：Anthropic prompt caching（`d3cdef7`）

- `anthropic/request.rs` 为工具定义末尾、系统提示词、独立记忆块以及消息历史末尾的可缓存内容块设置 `cache_control: { "type": "ephemeral" }`（每次请求最多 4 个断点），跳过 `thinking` / `redacted_thinking` 块。
- `Usage` 与 `usage_records` 新增 `cache_write_tokens` 字段，`anthropic/stream.rs` 同时记录 `cache_read_input_tokens` 与 `cache_creation_input_tokens`；`TokenPricing` 为 Claude 系列按 0.1× 缓存读、1.25× 缓存写计费。
- 新增 `prompt_cache_hit.sse` 回放样本与请求断点测试，验证 4 断点上限、记忆分块、跳过 thinking 块及缓存命中用量；`just ci` 通过。
- 下一步：推进 K-143（工具输出与日志的密钥脱敏）。

### K-142：`web_fetch` 的 SSRF 防护（`9885168`）

- `WebFetchTool` 新增 `WebFetchPolicy`：在 `assess` 与 `call` 阶段拒绝回环、RFC 1918 私网、CGNAT（含 `100.100.100.200`）、链路本地（含 `169.254.169.254`）、保留段、IPv6 ULA / 链路本地 / IPv4 映射与 NAT64 / 6to4 嵌址，以及 `localhost` / `*.local` / `*.internal` / `metadata.goog` 等受限主机名。
- 禁用自动跳转并改为逐跳校验重定向（最多 5 跳），每跳先解析 DNS、校验全部解析 IP，并通过 `resolve_to_addrs` 固定连接地址，防止 DNS 重绑定。
- 在 `OwnerConfig` 新增 `[web_fetch] allowed_domains`（支持精确域名和 `*.domain` 子域通配），`kithd` 创建会话时下发到 `WebFetchTool`。
- 测试覆盖受限 IP/IPv6、主机名、DNS 解析拦截、重定向拦截、域名白名单及原有抓取与取消逻辑；`just ci` 通过。
- 下一步：推进 K-143（工具输出与日志的密钥脱敏）或 K-146（Anthropic prompt caching）。

### K-119：提问的桌面和 Web 界面（`91c4c40`）

- `kith-client` 的 `FetchSse` 补齐 `answer_question` 和 `interrupt`；`kith-ui` 的 `Transcript` 维护 `pending_questions`，接入 `SessionSnapshot` 恢复和 `UserQuestionAsked` / `UserQuestionAnswered` 事件。
- 新增共享弹窗 `QuestionForm`（桌面和 Web 共用），支持预设选项点击提交、自由文本输入（含空值校验和回车提交）以及取消（调用会话中断）；存在待处理审批时先显示审批，避免弹窗叠层。
- 补齐 `en` 和 `zh-CN` 的 `question-*` 界面文案；单测与 GPUI 界面测试覆盖快照恢复、选项与自由文本提交、失败重试、取消、审批优先和切会话关闭；`just ci` 通过。
- 下一步：推进 M4 其余 P1 任务（如 K-079 owner 口令登录、K-142 `web_fetch` SSRF 防护或 K-143 密钥脱敏）。

### K-137：Windows shell 与跨平台 CI 完成（`796140b`、`731c579`–`d222bc4`）

- `.github/workflows/ci.yml` 增加 `macos-latest` 和 `windows-latest` 矩阵，并修复 Windows 上的路径、服务测试、shell 样本和 CRLF 换行问题（`14abcf9`–`d222bc4`）。
- GitHub Actions 在 Ubuntu、macOS 和 Windows 三个平台上全部通过 `just ci`（运行 `48530339661`），K-137 标记为 `done`。
- 下一步：进入 M4，先实现 K-119（桌面和 Web 端的 `ask_user` 提问界面）。

### K-137：Windows shell 选择（部分）

- bash 工具在 Windows 上改用 `powershell.exe -NoProfile -NonInteractive -Command`，Unix 保持 `sh -c`；单测覆盖选择逻辑。
- 任务保持 `todo`：Windows CI 矩阵和实际验证需要 Johnny 在本机推送 `.github/workflows/ci.yml` 变更。
- 下一步：Windows CI 验证或 K-061/K-070。

### K-093：待审记忆界面

- 新增 `GET /v1/memory/pending` 和 `PATCH /v1/memory/{id}`，按当前会话取全局 / 项目两层待审记忆，可改内容、确认或拒绝。
- 桌面和 Web 的活动抽屉列出两层待审项；确认后变 active，拒绝后归档，编辑内容后仍待确认。
- 测试覆盖两层过滤、编辑、确认、拒绝和 owner 鉴权；`just ci` 通过。
- 下一步：K-137 Windows bash。

### K-135：会话标题、重命名、归档与删除（`69a88c2`）

- 首条消息后自动生成标题：配置 `model.title_model` 时调用便宜模型，否则取首句；标题事件通过 SSE 更新侧栏。
- 新增 `PATCH/DELETE /v1/sessions/{id}`，支持重命名、归档 / 取消归档和删除；删除级联消息，运行中的会话需先中断。
- 桌面工具栏增加会话操作页（重命名、归档、两次确认删除），侧栏仍只列出未归档会话；CLI 增加 `kith session list/rename/archive/unarchive/delete`。
- 测试覆盖标题回落、路由、归档过滤、删除和 CLI 编译；`just ci` 通过。
- 下一步：K-093 待审记忆界面。

### K-136：用量与费用

- 模型响应后把 `Usage` 写入 `usage_records`，含按模型价格计算的 `cost`；子 agent 记到父会话。
- 价格表按模型匹配 DeepSeek、Claude 和 GPT-4o，owner 限额里的单价可覆盖；预算仍用同一份累计值。
- 快照、`GET /v1/usage`、`kith usage [--session] [--project]` 和设置页可查看会话 / 项目 / 总体 token 与费用。
- 测试覆盖聚合、费用、快照和用量接口；`just ci` 通过。
- 下一步：K-135 会话标题与归档。

### K-138：Auto 模式降级（`5c3dd64`）

- kithd 把创建会话或切换模式时的 Auto 请求降级为 Manual；核心 `AutoApprover` 保留给 K-088。
- 桌面设置页不再列出 Auto；已有 Auto 会话显示「自动（尚未启用，按手动处理）」。CLI `--mode auto` 打印降级提示，`/mode auto` 不再接受。
- 测试覆盖创建与切换降级、子会话收紧和 CLI 模式解析；`just ci` 通过。
- 下一步：K-135 会话标题与归档。

### K-134：provider 与 API key 配置（`ef01e7c`）

- 新增 `GET/PUT /v1/providers` 与 `POST /v1/providers/test`；设置页可选择 deepseek / anthropic / openai、填写模型和 API key，并测试连接。
- API key 存在 `<KITH_HOME>/api_keys.toml`（0600）或环境变量，`providers.toml` 只保存非密钥配置；`SaveProviderRequest` 的 Debug 隐藏密钥。
- 缺 key 时 kithd 以 unconfigured 状态启动，设置页仍可使用；会话报错会提示在设置里配置。测试覆盖密钥文件、权限、provider 列表和鉴权。
- `just ci` 通过。
- 下一步：K-135 会话标题与归档。

### K-133：文件工具路径边界（`99c1c22`）

- 新增项目根和规范化路径判断：项目根外读写为 R2，`.git`、`~/.ssh`、`~/.kith` 和 shell rc 写入为 R3。
- read / glob / grep 的 `assess` 也使用路径风险；write / edit 和读取路径会解析符号链接，避免父目录逃逸。
- 工具级测试覆盖 `../`、符号链接和受保护路径；kithd 集成测试确认 Git 子目录属于项目根，而项目外读取会发起审批。
- `just ci` 通过。
- 下一步：K-134 provider 与 API key 配置。

### K-132：权限规则持久化（`51d9664`）

- 新增 `permission_rules` 仓库和 `GET/DELETE /v1/rules`；创建和恢复会话时加载 global、project、session 三层规则。
- 「总是允许」按客户端选择的作用域写入；桌面审批弹窗增加三层选择，CLI 支持 `p` / `project` 和 `g` / `global`，默认仍是本会话。
- 设置页列出已存规则并可删除。集成测试覆盖项目规则重启后自动放行、删除后重新询问，以及规则接口的 owner 鉴权。
- `just ci` 通过。
- 下一步：K-133 文件工具路径边界。

### K-131：清理与回归（`63a5221`）

- `crates/` 中不再有旧身份类型；确认消息角色 `Role`、DeepSeek `user_id` 字段和 Windows 任务计划 XML 的 `<Principal>` 不属于旧模型。
- 更新 architecture、data-model 和 ROADMAP 里过期的现状说明、模块对照与执行顺序；M3.5 全部任务完成。
- `just ci` 通过。
- 下一步：M3 收口的 K-132 权限规则持久化。

### K-130：owner 配置读写（`0ec0e4b`）

- 新增 `PUT /v1/config`，校验语言后原子写回 `<KITH_HOME>/config.toml`（Unix 权限 0600；Windows 先替换目标文件）。
- 设置页读取 owner 配置并保存默认模型和权限模式；切换语言写回 owner 配置。创建会话不再使用 `desktop.json` 的第二套默认值。
- 测试覆盖 PUT 鉴权、无效语言、文件内容、配置热读取，以及新会话继承更新后的权限模式；桌面、WASM 和 `just ci` 通过。
- 下一步：K-131 回归。

### K-129：语言偏好与文案清理（`0ec0e4b`）

- 删除 `templates.ftl`、旧 profile / 管理员受限文案和不再使用的界面键。
- 内容语言按「请求 > owner 配置 > en」解析并写入会话配置快照；恢复会话后继续使用快照里的语言。
- CLI 和桌面在未显式指定语言时读取 owner 配置；桌面再回退到浏览器或环境语言。新增配置读取接口供客户端取当前 owner 设置。
- 测试覆盖语言优先级、请求覆盖 owner、配置接口鉴权与热读取；`just ci` 通过。新增只读的配置读取接口，供客户端在启动时取 owner 语言。
- 下一步：K-130 的设置写回和设置页。

### K-126：项目界面（`5184cb0`）

- 桌面和 Web 侧栏按项目列会话；各项目可直接新建会话，顶部新建按钮沿用当前会话所属项目。
- 设置页改用 owner 默认值，记忆抽屉显示项目和全局两层说明；移除仅供旧 profile 原型使用的测试数据。待审记忆确认界面仍由 K-093 实现。
- GPUI 测试覆盖新建会话时的项目选择；中英文键检查和 `just ci` 通过。
- 下一步：K-129 文案和 locale 清理。

### K-125：CLI 项目选择（`2867782`）

- `kith project list` 显示已登记项目的 ID 和根目录；`kith run`、`kith chat` 的 `--project` 使用该 ID 在项目根目录创建会话。
- `--project` 不能与 `--cwd` 或 `--session` 同用；未知项目返回错误。客户端的原生和浏览器传输均支持读取项目列表。
- 真实 CLI 进程测试覆盖项目列表、新建 run / chat 会话、无效项目、参数冲突及目录归属改变；服务端在事务内核对预期项目，归属不符时不创建项目或会话。`just ci` 通过。
- 下一步：K-126 的项目 UI。

### K-128：项目登记与列表（`360ecc2`）

- 新增需 owner 凭据的 `GET /v1/projects`，按最近使用时间返回项目。
- HTTP 集成测试覆盖 Git 子目录、linked worktree、非 Git 目录、项目最近使用时间和会话过滤；未授权请求被拒绝。`just ci` 通过。
- 下一步：K-125 的 CLI 项目选择。

### 联合完成单用户切换（K-121–K-124、K-127、K-159；`225346b`）

- 移除旧身份、profile 和三层记忆协议及仓库；会话、审计和记忆使用项目与 owner 配置。
- 初始 schema 改为单用户表；Johnny 确认开发阶段无需旧库迁移或兼容处理。
- 服务端按 Git 根或工作目录登记项目，worktree 归主仓库；创建会话时读取配置并保存快照，重启恢复仍使用该会话的设置。
- 全局 / 项目记忆支持待审、自动采纳、项目优先检索及 Markdown 手改同步；认证保留 token、Cookie、Host 和 Origin 检查。
- CLI 读写与审批端到端、SSE 重连、安全、记忆及会话恢复测试通过；`just ci` 和 WASM 客户端测试编译通过。协议版本升至 2。
- 下一步：完成 K-125、K-126、K-128–K-131 的剩余部分。

### 确认单用户配置、记忆和项目规则

- Johnny 确认 `config.toml` 是 owner 配置的事实来源，新会话读取最新配置。
- agent 提议的全局和项目记忆默认待审；开启 `memory.auto_adopt` 后两层可直接生效。
- 项目按 Git 根登记，非 Git 目录按工作目录登记，worktree 归主仓库；两层记忆的 `MEMORY.md` 镜像放在 `KITH_HOME` 下。

### K-122：准备项目协议类型（进行中）

- 新增 `ProjectId`、`Project` 和 `OwnerConfig`，新项目与会话仓库、目录接口使用统一的项目类型；owner 配置尚未接入，旧身份协议仍由运行时调用。
- 删除旧的定时任务协议、授权动作、审计事件常量、仓库方法以及内置 scheduler 映射；定时任务将由 K-086 的可选插件提供。旧数据库的表要到 K-159 切换时删除。
- 删除仅由旧模型测试使用的 personal → household 升级、用户创建与列表、角色修改、用户停用和 profile 锁定接口，以及相关授权与审计事件。旧身份测试暂用 SQL 创建测试数据，旧数据库触发器待 K-159 切换。
- 删除未接入运行时的 Profile / User / Workspace 语言解析、用户语言修改接口和旧插件启用计算。语言归一化与翻译保留；owner 语言优先级由 K-129 实现。

### K-121：准备单用户仓库层（进行中）

- 新增全局记忆、项目记忆和会话目录路径及目录创建方法，验证 ID 路径边界和目录权限。旧目录方法暂留给现有调用方。
- 新增针对草案 schema 的项目仓库，支持按 ID 和根路径查找、按最近使用排序和更新使用时间；新增会话元数据仓库，支持创建、读取和列出顶层会话，可按项目过滤，子会话必须与父会话属于同一项目。旧运行时尚未接入。
- 移除管理事件 `audit_log` 的写入和查询接口，以及未被运行时调用的多用户目录隔离规则；工具调用仍写 `tool_calls`，旧表随 K-159 切换迁移删除。
- 新增单用户工具调用记录仓库，验证项目归属、完成一次、中断恢复、输出截断和会话删除后保留记录；旧运行时尚未接入。
- 新增全局 / 项目记忆仓库，覆盖作用域约束、待审确认、归档、镜像列表和项目优先检索；记忆插件接入与 `auto_adopt` 策略仍由 K-127 完成。
- 新增按项目记录与汇总用量的仓库，移除旧的按用户统计接口；现有运行时尚未写入用量，K-136 负责接入与费用统计。
- 移除未被运行时使用的 profile 列表、配置修改和磁盘导入导出接口；服务仍依赖 profile 读取，待后续改造。
- 目录、项目、会话、记忆、工具调用和用量仓库的测试通过。使用草案 schema 验证会话历史、事件、队列在数据库重开后可恢复；`just ci` 通过。

### K-120：单用户 schema 草案（`adb68ae`）

- 新增暂存的单用户 schema 和独立测试，覆盖作用域、外键、记忆 FTS 同步及工具调用记录约束。
- Johnny 确认 K-120 只交付 schema 草案和测试；最初安排为 K-121–K-124 完成后由 K-159 切换；随后 Johnny 改为五项任务联合提交，见上文。切换时检查记忆插件等仍使用旧表的调用方。
- 工作模式及项目插件开关的表结构只是预留，K-158 的行为设计仍待讨论；旧开发库不会自动迁移。
- 提交前 `just ci` 通过，包括 `oxfmt` 格式检查。

---

## 2026-12-09

### 补齐产品目标、架构、实施计划和进度跟踪（只改文档）

- **要求（Johnny，2026-12-09）**：方向已定，不再改变。把四件事做完整、不要遗漏：架构、产品目标、实施计划、进度跟踪。
- **产品目标**：ROADMAP 新增 §0，写定位（编程为核心，办公通过工作模式和可开关的插件兼顾）、单一用户、三个入口（桌面、Web 远程访问自己的 kithd、CLI）、目标用户与用例、非目标（多用户、profile、家庭、团队、ACP、Node / Python 等）、各里程碑成功的样子。
- **架构**：architecture 标题去掉「v0.1 草案」，开头说明怎么区分现状和目标；新增 §9.6 MCP、§9.7 Skills、§11.4 配置（`config.toml` 与 `providers.toml`）、§19 安全边界、§20 组件一览（现状、目标、任务）。修正过期说法：压缩未知窗口 200k → 64k（K-027）；bash 评估「字符串黑名单占位」→ 已用 tree-sitter（K-063）；沙箱「列入 M3」→ M5；自定义 agent「按 profile/workspace 加载」→ `KITH_HOME` 和项目目录；`ToolContext` 的 `principal`；CLI `--in-process` 并不存在；拓扑图里定时任务插件画成进程内 → 进程插件；§9.3 定时任务「先走内置」→ 不能内置；§11.3 目标表补 `default_work_mode`、`archived_at` 和按项目的插件开关；§18.5 模板文案标注随 K-129 删除；kith-client 两种传输已实现。
- **data-model**：§7 里「内置编码工具始终可用，不再靠插件开关隐藏」补一句，说明工作模式是上下文层面的过滤，与按 profile 开关插件不同。
- **实施计划**：ROADMAP 新增 §7：7.1 组件 → 任务对照（24 个组件，全部有任务）、7.2 代码模块 → 文档与任务反向检查（`crates/` 下全部模块，旧模型模块都排在 M3.5）、7.3 里程碑顺序（M3.5 → M3 收口 → M4 → M5）。TASKS 开头新增「任务统计与执行顺序」。K-086 验收标准里「用已有的 scheduled_tasks 表」改为由插件自己的迁移或插件 KV 提供（该表已从目标模型删除）。
- **进度跟踪**：PROGRESS 顶部改为「当前状态」，写清在哪里、下一步、此前已拍板。AGENTS.md §5 增加规则：工作落地时在同一提交里同步 TASKS（状态、提交号、统计）、PROGRESS（当前状态和日志）、architecture / data-model（设计变化和现状标注）、ROADMAP（里程碑和 §7 对照表）。
- **没有新增任务，没有改代码。**
- 下一步：K-120（M3.5 单用户化重构）。

### 全貌评审与方向调整（只改文档；标题里当时的「纯编码」说法已由下面的「补充」澄清为「编程为核心，办公通过可开关的插件兼顾」）

- **评审**：把 TASKS、ROADMAP 与代码逐项对照，找出计划漏掉的东西和文档里过期的说法。主要发现：25 个已完成任务的备注还写着「本提交」、AGENTS.md 的 crate 表和 ROADMAP §3 过期、几处计划与代码不一致。当时找出的缺口大多是为多用户和家庭场景准备的。
- **决定（Johnny，2026-12-09）**：Kith 转为**纯编码 agent**，单用户。不做多用户、多 profile，不做家庭助手、办公和小企业；删除 Workspace → User → Profile 整套数据模型，只留 owner、项目、会话；记忆改为全局 / 项目两层；插件机制保留，办公类插件暂缓；Web 客户端保留，用于远程访问自己的 kithd，鉴权改为单 owner。原因和被取代的旧决定见 ROADMAP §2.0。
- **文档改动**：重写 README、AGENTS.md 的项目简介和 crate 表、architecture §1 / §11–§13（其余章节逐处标注或修正）、data-model（整篇按目标模型重写，并列出现有代码里要删的部分）、web.md、ROADMAP（§2.0 记录转向，§3、§4、§5 更新）、TASKS。
- **TASKS**：取消 9 个多用户 / household / Team 任务（K-080–K-083、K-100–K-104，新增 `canceled` 状态）；暂缓 4 个办公类插件任务（K-085、K-086、K-094、K-095）；已完成但代码将被移除的任务加了备注；填上 25 个「本提交」的提交号；新增 K-120–K-157 共 38 个任务：M3.5 的 12 个移除任务、M3 收口的 7 个（P0 三个）、M4 的 8 个、暂缓的 11 个 P2；K-093 改为两层记忆确认界面并移入 M3，K-079 和 K-084 收窄范围。各里程碑任务数：M3 36、M3.5 12、M4 24、M5 9、暂缓 17、已取消 9。
- **没有改代码**。旧模型仍在代码里，移除工作由 M3.5 负责；在那之前，architecture §11–§13 和 data-model 描述的是目标，不是现状。
- **待 Johnny 确认**（建议已写在 ROADMAP §5.1）：记忆确认策略、`config.toml` 为准、项目登记规则、`MEMORY.md` 放哪里、权限规则默认作用域、Windows shell 选哪个、MCP 与 Auto 分类器是否提前、沙箱是否提前、P2 暂缓清单、Q13 许可证。
- 下一步：K-120。

### 补充：办公通过可开关的插件兼顾，工作模式（只改文档）

- **澄清（Johnny，2026-12-09）**：Kith 不是「纯编码」。**编程为核心，办公通过可开关的插件兼顾**。办公能力（文档、浏览器和桌面控制、定时任务）仍在计划内，要做，但不是核心；它们不能做成内置插件，要能开启和关闭，关闭的插件不向 LLM 上下文加入工具、提示词或 skills，目的是减轻上下文压力。多用户、profile、household、team 仍然去掉。
- **工作模式**：两个**工作模式**，编码模式（默认）和办公模式。**模式是共享能力之上的过滤器，不是两套独立的栈**：共享核心（基础工具、MCP server、skills、会话历史和记忆）两种模式都用；编码模式再打开编辑类工具和 diff 相关能力，办公模式再打开办公插件和对应的提示词段。MCP server 和 skills 有自己的开关（全局或按项目），模式可以给默认值但不绑定它们。用户可在模式之上单独开关插件。模式按会话选择，项目可设默认；会话内切换模式保留会话历史和共享状态，只改变之后发送的工具 schema 和提示词段。代码命名 `WorkMode`，与权限模式 `PermissionMode` 区分（CLI 的 `--mode` 已是权限模式，工作模式用 `--work-mode`）。**设计待详细讨论后再动手。**见 ROADMAP §2.0、architecture §9.5、data-model §6.1。
- **文档改动**：README、AGENTS.md、architecture、data-model、web.md、ROADMAP 里「纯编码 agent」的说法改成「以编程为核心，办公通过可开关的插件兼顾」；architecture 新增 §9.5，data-model 新增 §6.1；目标表结构给 `sessions` 加 `work_mode`、给 `projects` 加 `default_work_mode`。
- **TASKS**：K-085、K-086（文档、定时任务插件）和 K-094、K-095（浏览器、桌面控制插件）由 `blocked` 改回 `todo`，移入 M4，依赖新增的 K-158，备注写明「可选、非内置」。新增 **K-158 插件开关与工作模式（编码模式 / 办公模式）**（M4，P1）。已取消的 9 个任务（K-080–K-083、K-100–K-104）都是多用户、household、team 相关，没有办公功能，不恢复。
- **任务数**：M3 36、M3.5 12、M4 29、M5 9、暂缓 13、已取消 9，共 158 个。
- 下一步：K-120（M3.5 单用户化重构）。工作模式的详细设计要在 K-158 动手前和 Johnny 对齐。

### K-077：Cookie 鉴权与 CORS（`2a3eeb4`）

- 浏览器以本机 Bearer token 换取独立随机会话，Cookie 带 `HttpOnly; SameSite=Strict`，HTTPS 下附带 `Secure`。会话有效期 12 小时，服务重启后失效；设置页支持退出，退出或过期会关闭对应 SSE 连接。CLI 和桌面端继续使用 Bearer token。
- `KITHD_CORS_ORIGINS` 接受显式来源白名单，默认不授权跨域；Cookie 请求另校验来源，拒绝未授权的回环端口和缺少 Origin 的修改请求。
- 测试覆盖会话创建、过期、退出、SSE 撤销、HTTPS Cookie、CORS 预检和来源限制。无头 Chrome 使用隔离数据目录与本地模拟模型验证登录、刷新恢复、聊天和退出。`just ci` 和浏览器客户端测试通过。
- 下一步：K-079（口令登录）；K-078 的 Service Worker 方案仍待确认。

### K-076：Web 入口与静态托管（`06b70ee`）

- 确认沿用 Rust stable、单线程和 `wasm-bindgen-cli`。`just web-build` 生成 release 资源，`kithd` 从 `--web-dir`、`KITH_WEB_DIR` 或 `<KITH_HOME>/web` 同源提供页面和 WASM；API 继续使用 Bearer token 鉴权。
- 浏览器入口连接共享 `kith-ui` 和 `FetchSse`，补充会话、消息、模式与审批接口。令牌只保留在当前页面内存；界面偏好保存在浏览器本地。
- 静态资源测试覆盖 MIME、路径、Host、Origin 和 API 鉴权。无头 Chrome 使用独立数据目录和本地模拟模型验证错误令牌、对话与刷新恢复；release WASM 约 29 MiB。`just ci` 和浏览器客户端测试通过。
- 发现共享界面尚不支持 `ask_user` 提问，记录为 K-119。无障碍和系统输入法验证仍分别在 K-117、K-118。
- 下一步：K-077（Cookie 鉴权与 CORS）。

### K-074：GPUI WASM 浏览器 spike

- 新增 `kith-web` 浏览器入口，复用 `kith-ui` 的 K-051 spike；`just web-spike-build` 生成浏览器绑定。
- 无头 Chrome 中验证了聊天列表、Markdown、流式文本、中文文本提交和滚动。无障碍树未暴露聊天内容；系统输入法组字与候选框尚未实测。测量条件和结果见 `docs/research/gpui-web-spike.md`。
- 新增 K-117（Web 无障碍）和 K-118（中文输入法真机验证）；真实 kithd 联调留到 K-076。`just ci` 和浏览器入口的 WASM clippy 检查通过。
- 下一步：K-076（Web 入口与静态托管）。

### K-075：WASM 传输

- 新增 `FetchSse`，使用浏览器 fetch 发送命令、读取 SSE 字节流，支持 Bearer token 和 `Last-Event-ID`，释放订阅时取消请求。WASM 事件流使用 `LocalBoxStream`，原生接口继续使用 `BoxStream`。
- 新增命令路由与请求体测试，复用已有 SSE 分片和重同步测试。无头 Chrome 测试以模拟 fetch 响应验证请求头、逐字节分片、重同步、HTTP 错误和取消订阅。
- `just check-wasm` 和 WASM clippy 通过；`just ci` 的非 Rust 格式检查因未安装 `oxfmt` 而跳过，其余检查通过。真实 `kithd` 的浏览器联调留到 K-076。
- 下一步：K-074（GPUI WASM 浏览器 spike）。

### K-116：清理未使用的桌面文案

- 删除 en 和 zh-CN `main.ftl` 里 18 个 `kith-ui` 已不再引用的 key（`sidebar-today/earlier/workspace-*`、`chat-mock-reply`、`tool-status-waiting/denied`、`approval-allow(ed)/denied/scope-{profile,user,workspace}`、`drawer-tools-running/finished`、`drawer-approvals-pending/history`、`memory-pending-tag`）。全仓库搜索确认 CLI 和 kithd 也没用到。
- 决定：直接删，不为 `K-093` 预留；以后做到时按当时的界面重新加 key。
- `crates/kith-ui/tests/i18n_keys.rs` 新增反向检查：`en/main.ftl` 桌面段（`## Desktop` 标题到下一个 `## ` 标题）里的每个 key 都必须被 `kith-ui` 用到，避免再积累无用文案。
- 下一步：确认 `K-070`（UDS / named pipe 本机监听）是否做；否则进入 M4。

### K-113：桌面文案查找缓存

- 新增 `kith-ui/src/copy_cache.rs`：`CopyCache` 按 message id 缓存翻译结果，配一个全局代号（`AtomicU64`）。`set_ui_locale` 写入新语言后递增代号，各线程的缓存下次查找时发现代号变了就整体清空。
- `i18n::t` 改为先查线程局部缓存，命中时只克隆 `SharedString`（`Arc<str>`），不再每帧锁 `UI_LOCALE`、也不再走 Fluent 格式化；未命中才查 Fluent，缺键同样缓存为 key 本身。
- 先读代号再读语言，并发切换语言时最多让刚写入的条目被当作过期，不会把新语言的结果藏在旧代号下。
- `CopyCache` 不依赖 GPUI，单测在 `cargo test --workspace` 下运行。
- 下一步：`K-116`（清理未使用的桌面文案，删前确认哪些留给 `K-093`）；或确认 `K-070` 后实现；之后进入 M4。

### K-112：桌面文案缺键检查改为扫源码

- 新增集成测试 `crates/kith-ui/tests/i18n_keys.rs`，从 `kith-ui/src/*.rs` 收集 key（跳过末尾的测试模块），替代手写的 `DESKTOP_KEYS` 清单：
    - `t("…")` 和 `i18n::t("…")` 的字面量参数，必须是 Fluent message id 的形状；
    - 其余 key 形字面量，只要首段命名空间出现在 Fluent 资源里（`mode-*`、`approval-risk-*`、`profile-*` 等），也算 key，覆盖 `mode_key`、`label_key` 这类先返回 key 再传给 `t()` 的写法；GPUI 元素 id（`Button::new("…")`、`.id("…")`）除外；
    - 用 `message_ids` 精确核对 en 和 zh-CN，不再经过回退链（旧测试里 zh-CN 缺键会回退到 en 而漏报）；
    - 禁止 `t(format!(..))`，保证 key 在源码里可见。
- 旧测试在 `gpui` feature 后面，`just test` 实际不跑；新测试不依赖 GPUI，`cargo test --workspace` 即覆盖。
- 发现 18 个桌面 key 在代码里已无引用，记为 `K-116`。
- 下一步：`K-113`（桌面文案查找缓存）。

### 决策记录：`K-061` 交互式终端选型与排期

- 确认 `K-061` 采用完整交互式 PTY 方案（`kithd` 侧 `portable-pty` + WebSocket，`kith-ui` 侧 `libghostty-vt` 做 VT 仿真并用 GPUI 渲染网格），与 Agent 的 `bash` 工具分离（`bash` 另补实时输出流）。
- `K-061` 没有下游任务依赖，不阻塞 M3 收口，排期往后放；已同步记入 `ROADMAP.md` 与 `TASKS.md`。
- 下一步：推送当前提交验证 CI，随后可收掉 `K-112` / `K-113` 或启动 M4。

### K-071：用户级服务托管与桌面端自动拉起 `kithd`

- 在 `kithd` 支持 `--home` 和 `--listen` 命令行参数及 Windows `USERPROFILE` 回退，便于三端用户级服务管理器直接启动 `kithd` 而不依赖 shell 包装脚本；同步在 `kith` 与 `kith-ui` 补上 `USERPROFILE` 回退。
- 在 `kith` 新增 `service` 模块与 `kith daemon install` / `uninstall` 子命令（补齐 `en` / `zh-CN` 文案）：
    - macOS：生成并注册 `~/Library/LaunchAgents/io.kith.kithd.plist`（`launchctl bootstrap` / `kickstart` / `bootout`）。
    - Linux：生成并启用 `~/.config/systemd/user/kithd.service`（`systemctl --user daemon-reload` / `enable --now` / `disable --now`）。
    - Windows：生成 `<home>/kithd-task.xml`（`LogonTrigger`、`LeastPrivilege`、`ExecutionTimeLimit=PT0S`）并通过 `schtasks` 注册与卸载用户级登录任务。
- 在 `kith-desktop` 新增纯标准库 `bootstrap` 模块并在打开 GPUI 窗口前执行：仅对本机回环地址探测 `/healthz`，未运行时优先尝试触发已安装的用户级服务，否则直接拉起同目录或 `PATH` 中的 `kithd` 并等待就绪（支持 `KITH_NO_AUTOSTART=1` 关闭，Windows 下带 `CREATE_NO_WINDOW` 避免弹黑窗）。
- 单元测试覆盖三平台服务定义渲染与转义、`kithd` 参数解析、回环地址判定、`/healthz` 探测以及真实 `kithd` 二进制自动拉起。
- 下一步：可继续收掉 `K-112`、`K-113`，或确认 `K-061`、`K-070` 范围。

### K-068：Process runtime 初版与 `kith plugin *`

- 在 `kith-plugin-api` 新增 `rpc` 模块，定义 stdio 按行 JSON-RPC 2.0 线格式（`initialize`、`tools.list`、`tools.call`、`hook.<event>`、`shutdown`），并约束非只读插件工具不能自报 `Risk::ReadOnly`；同时为 `PluginState` 补充序列化支持。
- 在 `kith-store::layout::DataLayout` 补充 `plugins_dir()`（`<home>/plugins`）。
- 在 `kithd` 新增 `plugins` 模块：实现 `ProcessPlugin`（管理子进程生命周期、`ProcessTool` 按 `<plugin_id>.<tool>` 命名空间暴露并支持取消与崩溃隔离、`ProcessHook` 按订阅事件转发）和 `PluginManager`（实现 `PluginHost`，支持目录扫描发现 `<home>/plugins/<id>/plugin.toml`、内置 `builtin.memory` 注册、原子切换活跃工具/hook 快照及失败保旧的重载）。
- 在 `kithd::routes` 新增 `/v1/plugins` 及 `/v1/plugins/{id}/{enable,disable,reload}`（变更接口校验 `Action::ManageWorkspace`），在 `kith-client` 补充对应 HTTP 方法，在 `kith` 实现 `kith plugin list/enable/disable/reload` 并补齐 `en` / `zh-CN` 文案。
- 新增纯 Rust 跨平台子进程集成测试 `crates/kithd/tests/process_plugin.rs` 与 `crates/kith/tests/plugin_cmd.rs`，覆盖目录发现、启用、工具调用、`PreToolUse` 拦截、重载更新与失败回退、禁用及子进程崩溃隔离。
- 下一步：实现 `K-071`（用户级服务托管：macOS launchd / Linux systemd --user / Windows 及桌面端启动自动拉起 `kithd`）。

### K-069：`kith chat` 交互式命令行

- 抽取 `kith::run::drive_turn` 共用单轮事件循环，新增 `UserQuestionAsked`（`ask_user`）终端交互提示（支持编号选选项或自由文本回答），并让审批和提问等待期间均可被中断。
- 新增 `kith::chat`（`execute_chat` / `execute_chat_with_interrupt`）并在 `kith` CLI 接入 `kith chat` 子命令（支持 `--session`/`--profile`/`--model`/`--cwd`/`--mode`）：新建或恢复会话、多轮流式回复、`Ctrl+C` 中断当前回复后继续留在会话、空闲时 `Ctrl+C` 或 EOF 退出，以及 `/mode`、`/session`、`/help`、`/exit` 命令。
- 在 `kith-i18n`（`en` 与 `zh-CN`）补齐交互聊天与提问文案，保持中英文键集一致。
- 新增 `crates/kith/tests/chat_cmd.rs` 离线集成测试，覆盖多轮对话、工具审批、`ask_user` 问答、`/mode` 切换、审批中途中断后继续对话以及 `--session` 恢复会话。
- 下一步：继续推进 `K-068`（Process runtime 初版与 `kith plugin *`）或 `K-071`（用户级服务托管）。

### K-073：压缩摘要模型配置与 `PreCompact` 写记忆

- 在 `kith-protocol` 的 `ModelPrefs` 增加可选字段 `compaction_model`（`provider/model` 或裸模型名，未配时沿用会话当前模型）；在 `kith-plugin-api` 的 `HookEvent::PreCompact` 附带待压缩消息列表（已剥离 `Thinking` 块）。
- 在 `kith-core::compaction` 实现 `ProviderSummarizer`（按架构文档 §6 固定六节模板生成滚动摘要，直调 `Provider::stream` 且关闭工具与思考，溢出时按 L8 丢弃最旧消息单元重试）和 `MemoryExtractor` / `ProviderMemoryExtractor`（结构化 JSON 抽取最多 5 条候选记忆，支持溢出重试与代码块剥离）。
- 在 `kith-store::memory_plugin` 新增 `StoreMemoryProvider::remember_with_provenance` 与 `PreCompactMemoryHook`，在压缩前读取已有记忆去重后写入候选记忆（记录 `session_id` 与 `note = "pre_compact"`，默认 `pending_review`，Workspace 层始终需确认），并写穿对应层的 `MEMORY.md`；抽取异常时只记警告，不阻塞压缩。
- 在 `kithd` 的 `SessionManager` 接入 `compaction_model` 解析（解析失败回退到会话模型）、`ProviderSummarizer` 及按 Profile 记忆插件开关挂载的 `PreCompactMemoryHook`。
- 单测与集成测试覆盖配置序列化、摘要与抽取溢出重试、去重与容错，以及 `kithd` 端到端路由到独立 `compaction_model` 与写入待审记忆。
- 下一步：继续推进 `K-069`（`kith chat` 交互式命令行）或 `K-068`（Process runtime 初版与 `kith plugin *`）。

### K-066：`ask_user` 工具

- 在 `kith-protocol` 新增 `QuestionId`、`UserQuestion` 及持久事件 `AgentEvent::UserQuestionAsked` / `UserQuestionAnswered`。
- 在 `kith-tools` 新增 `UserQuestionBroker` trait 与 `AskUserTool`（注册进 `builtin::all()`），`read_only = false` 保证独占提问、`risk = ReadOnly`（R0）避免叠弹权限审批；无交互通道时返回可恢复错误，等待期间响应 `CancellationToken` 中断。
- 在 `kith-core` 的 `Agent` 中挂载 `question_broker` 并包装事件发射，确保提问前后发出对应事件，中断后自动关闭等待。
- 在 `kithd` 实现 `SessionQuestionBroker`、`SessionSnapshot.pending_questions` 与 `POST /v1/sessions/{id}/questions/{qid}` 路由，在 `kith-client` 补充 `answer_question`。
- 单元测试、`Agent` 测试与 `kithd` HTTP 集成测试覆盖提问回答、无 broker 回退与中途中断。
- 下一步：可从 `K-068`、`K-069`、`K-071`、`K-073` 中选择继续推进。

### K-065：`todo` 工具

- 在 `kith-protocol` 新增 `TodoStatus`、`TodoItem` 与持久事件 `AgentEvent::TodoUpdated`。
- 在 `kith-tools` 新增 `TodoStore` 与 `TodoTool`（注册进 `builtin::all()`），支持 `read` / `write`、去重与上限（200 项）校验；`read_only = false` 保证批次内顺序写入，`risk = ReadOnly`（R0）保证 Plan/Manual 模式免审批。
- `kith-core` 的 `SessionState` 持有 `TodoStore`，写入变更后自动发出 `AgentEvent::TodoUpdated`。
- `kith-ui` 在 `Transcript` 中同步实时事件并支持从快照恢复，在右侧活动面板顶部展示任务清单及中英文状态文案。
- 单元测试与 `Agent` 集成测试覆盖读写校验、Plan 模式运行、事件广播与快照恢复。
- 下一步：实现 `K-066`（`ask_user` 工具）。

### K-067：记忆插件（Builtin runtime）与 `MEMORY.md` 镜像

- 扩展 `kith-plugin-api` 的 `MemoryProvider`（新增 `update`、`list`）与 `kith-store` 仓库层（新增 `list_memories`、`list_scope_memories`、`update_memory`、`archive_memory`），支持本人直接修改自己的记忆。
- 新增 `memory_markdown.rs`：每次记忆增、改、删或确认后原子写穿对应层的 `MEMORY.md`；个人私有层（Profile / User）在读取/召回前检测 `MEMORY.md` 改动并自动同步回 SQLite（编辑、新增段落与删除归档），Workspace 共享层仍遵守确认策略与审计。
- 新增 `memory_plugin.rs`：实现 `BuiltinMemoryPlugin`（`builtin.memory`）、`StoreMemoryProvider` 与绑定会话身份的 `memory.search` / `memory.list` / `memory.remember` / `memory.update` / `memory.forget` 工具，写入默认 `pending_review`（Profile 开启 `auto_adopt` 时私有层自动采纳，Workspace 层始终需确认），FTS5 `trigram` 短查询退化为 `LIKE`。
- 接入 `kith-core`（turn 开始按 `Profile > User > Workspace` 注入记忆块）与 `kithd`（按 Profile 的 `builtin.memory` 插件开关动态决定是否注入记忆块和暴露 `memory.*` 工具）。
- 集成测试覆盖默认待审、`auto_adopt`、共享确认、中文短查询、手改 `MEMORY.md` 自动同步及插件开关控制。
- 下一步：实现 `K-065`（`todo` 工具）。

### K-072：项目指令文件加载

- 在 `kith-core` 新增 `instructions` 模块（`InstructionCache`），按 Q12 只读取 `AGENTS.md` 和 `CLAUDE.md`（不加载 `KITH.md`）。
- 从最近 Git 根向下到会话 `cwd` 按父目录到子目录的顺序合并（无 `.git` 时只查 `cwd`）；单文件上限 32 KiB、总量上限 64 KiB。
- 按文件路径与 FNV-1a 内容哈希缓存；每个 turn 开始时复检，内容未变时复用缓存，变更时增量刷新并并入 `ChatRequest.system`。
- 单元测试与 `Agent` 集成测试覆盖父子合并顺序、忽略 `KITH.md`、无 Git 根边界、截断与 turn 间内容更新。
- 下一步：实现 `K-067`（记忆插件 Builtin runtime + FTS5 + `MEMORY.md` 镜像与私有层自动同步）。

### K-064：`web_fetch` 工具

- 在 `kith-tools` 新增 `WebFetchTool` 并注册进 `builtin::all()`。
- `assess` 校验仅允许 `http` / `https` 且禁止 URL 内嵌凭据，声明 `action = "net.fetch"`、`risk = Risk::Exec`（R2）、`read_only = false`。
- 抓取限制最多 5 次 HTTP(S) 重定向、单次响应体上限 2 MiB、默认 30s 超时（上限 60s），支持 `CancellationToken` 取消；拒绝二进制响应。
- 内置 HTML 转文本器，提取 `<title>`、跳过 `<script>`/`<style>`/`<noscript>`/`<svg>`/`<template>` 与注释、解码常见及数字 HTML 实体；默认输出上限 20,000 字符（可配至 30,000），超出时截断并落临时文件。
- 使用本地回环 TCP 服务器离线测试，覆盖权限声明、HTML 提取、字符截断、二进制拒绝、HTTP 错误与取消。
- 下一步：对齐 `K-072`、`K-067`、`K-065`、`K-066` 的设计后继续实施。

### K-063：bash 命令分析

- 在 `kith-tools` 引入 `tree-sitter`（0.27）和 `tree-sitter-bash`（0.23），新增 `builtin::bash::analyze` 模块并导出 `analyze_command`。
- 解析 bash AST，拆解管道、`&&`/`||`/`;`、子 shell、命令/进程替换、引号与拼接绕过、包装命令（`env`/`xargs`/`find -exec`）以及嵌套 `sh -c`，逐个评估风险并取最高级别。
- 严格白名单只读命令（含 `git status`/`diff`/`log`/`show` 等只读子命令）评为 `ReadOnly`（R0）；本地写命令与普通输出重定向评为 `LocalWrite`（R1）；破坏性命令（`rm -r`、`git push`、`git reset --hard`、`sudo`、`chmod -R`）、下载管道执行（`curl | sh` 等）以及重定向到受保护路径（`~/.ssh`、`~/.kith`、`.git/hooks`、`/etc/` 等）评为 `Critical`（R3）；动态命令名或语法错误保守至少评为 `Exec`（R2）。
- 单元测试覆盖只读管道、组合命令链、命令替换、引号与路径绕过、管道下载执行、重定向与解析错误。
- 下一步：实现 `K-064`（`web_fetch` 工具）。

### K-060：diff 视图

- 新增 `diff.rs`，为 `edit` 和 `write` 工具调用生成标准 Git unified diff，由 `gpui-kit` 的 `Diff` 组件渲染（支持合并 / 分栏视图切换与行内变更高亮）。
- 审批弹窗收到 `edit` / `write` 请求时，通过 `tool_call_id` 关联对应工具输入并结合本地原文件生成带行号与上下文的改动预览，同时自动加宽对话框。
- 收到 `write` 的 `ItemStarted` 事件时，在覆盖磁盘前捕获原文件内容（上限 512 KiB）；活动抽屉展开 `edit` / `write` 工具卡片时直接显示 diff 与增删行统计，并保留执行结果。
- `diff.rs` 的补丁生成与 `DiffFile::parse` 兼容测试随默认 `just test` / `--features gpui` 运行，`cargo test -p kith-ui --features ui-tests` 覆盖审批弹窗预览、工具卡片展开及合并/分栏切换。
- 下一步：确认 `K-061`（内置终端）范围，或推进无待定依赖的 M3 任务。

### K-059：文件树面板

- 右侧面板新增「文件」标签页，按当前会话的 `cwd` 显示工作目录文件树；也可通过命令面板的「查看工作目录文件」直接打开。
- 目录按需逐层加载，遵守 `.gitignore`（即使尚未初始化 Git）并跳过 `.git`，按目录在前、名称升序排列，单层最多显示 1000 项，顶部提供刷新按钮。
- 点击目录展开或收起，点击文件在对话输入框光标处插入 `@相对路径`（路径含空格或引号时加双引号）并聚焦输入框。切换会话时自动同步到新会话的工作目录。
- `FileTree` 扫描与引用格式化测试随默认 `just test` 运行，`cargo test -p kith-ui --features ui-tests` 覆盖展开目录、点击引用、切换会话和刷新按钮。
- 下一步：K-060 diff 视图。

### K-058：桌面命令面板

- 点击标题栏搜索按钮，或按 macOS 的 ⌘K、Windows / Linux 的 Ctrl+K 打开。可以按命令名、已加载会话的标题或 ID 搜索，用方向键选择、回车执行。
- 现有命令包括新建会话、打开设置、切换主题和折叠会话侧栏。新增命令时在 `palette.rs` 的命令表里登记文案键和处理函数。
- `cargo test -p kith-ui --features ui-tests` 使用 GPUI 无头窗口和模拟会话通道，验证快捷键、搜索和同名会话的选择。
- 下一步：K-059 文件树面板。

### K-114：原生窗口按钮跟随桌面主题

- macOS 的红黄绿按钮由 AppKit 绘制。启动和切换主题时同时设置 AppKit 的窗口外观，避免应用使用深色而原生控件仍使用系统浅色外观。
- 下一步：K-058 桌面命令面板。

### K-114：标题栏高度与窗口按钮位置

- 标题栏改为 36 个逻辑像素。macOS 原生窗口按钮高 14 pt，上边距设为 11 pt，与工具图标共用 18 pt 的水平中心线。
- 下一步：K-058 桌面命令面板。

### K-115：会话侧栏折叠与分隔线

- 标题栏左侧的按钮可以收起或展开会话列表，聊天页和设置页都可用。右侧活动面板保留自己的开关。
- 两侧只显示拖动手柄绘制的分隔线，移除面板额外的边框。
- 下一步：K-058 桌面命令面板。

### K-114：桌面自绘标题栏

- 主窗口和渲染原型使用 GPUI Kit 的 `TitleBar`。主窗口把会话标题、权限模式和工具按钮放在同一行。macOS 保留原生红黄绿窗口按钮。
- 下一步：K-058 桌面命令面板。

### K-057：桌面设置页

- 点侧栏底部的齿轮，可以为桌面新建的会话指定 `provider/model` 和默认权限模式。模型留空、模式选「跟随 Profile」时，由 kithd 按 Profile 和服务端默认值创建会话。
- 当前会话的权限模式单独设置。桌面调用 `PUT /v1/sessions/{id}/mode`，按服务端返回值显示实际模式。
- 切换中英文会立即刷新应用、组件和聊天输入提示。桌面偏好保存在 `$KITH_HOME/desktop.json`。启动时显式设置的 `KITH_LOCALE` 优先。
- 下一步：K-058 桌面命令面板。

### K-055：桌面审批弹窗

- 收到待审批请求时弹出对话框，显示工具、资源、风险和摘要。子代理的请求显示其名称，通过父会话提交回复。
- 可以允许一次、在本会话总是允许，或拒绝并选填理由。总是允许前显示规则的动作和资源模式，资源含 `*` 时提示其匹配范围。
- 回复失败时保留输入，允许重试。服务端确认、其他客户端处理或快照移除请求后，窗口转到下一条待审批请求。
- 下一步：K-057 桌面设置页。

### K-056：活动抽屉可展开工具调用

- 每次调用默认显示工具名、输入摘要和执行状态。展开后显示完整输入参数，调用结束后可查看结果或错误。
- 重新打开会话或断线重连时，从快照中的工具调用和结果恢复卡片。实时收到工具完成摘要后仍保留消息里的完整结果。
- 下一步：K-055 补全审批弹窗。

---

更早的日志（2026-12-06 至 2026-12-08，转向单用户之前）在 [`archive/PROGRESS-2026-12-06_08.md`](archive/PROGRESS-2026-12-06_08.md)。
