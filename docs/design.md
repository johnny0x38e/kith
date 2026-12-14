---
version: alpha
name: Kith Design
description: Kith 桌面端与 Web 客户端的界面规范，以 OpenCode Desktop（Rune）为基准，缺的书面规则由 Paseo 的 docs/design.md 补。
colors:
    palette:
        grey-50: "#ffffff"
        grey-100: "#fafafa"
        grey-200: "#f2f2f2"
        grey-300: "#eeeeee"
        grey-400: "#dbdbdb"
        grey-500: "#aeaeae"
        grey-600: "#808080"
        grey-700: "#5c5c5c"
        grey-800: "#3a3a3a"
        grey-900: "#2e2e2e"
        grey-1000: "#242424"
        grey-1100: "#161616"
        grey-1200: "#080808"
        alpha-dark-4: "#0000000a"
        alpha-dark-8: "#00000014"
        alpha-dark-10: "#0000001a"
        alpha-dark-12: "#0000001f"
        alpha-dark-20: "#00000033"
        alpha-dark-30: "#0000004d"
        alpha-dark-40: "#00000066"
        alpha-light-6: "#ffffff0f"
        alpha-light-8: "#ffffff14"
        alpha-light-10: "#ffffff1a"
        alpha-light-16: "#ffffff29"
        alpha-light-20: "#ffffff33"
    light:
        bg-base: "{colors.palette.grey-50}"
        bg-deep: "{colors.palette.grey-100}"
        layer-01: "{colors.palette.grey-100}"
        layer-02: "{colors.palette.grey-200}"
        layer-03: "{colors.palette.grey-300}"
        layer-04: "{colors.palette.grey-400}"
        bg-accent: "#3b5cf6"
        text-base: "{colors.palette.grey-1100}"
        text-muted: "{colors.palette.grey-700}"
        text-faint: "{colors.palette.grey-600}"
        text-accent: "#3b5cf6"
        text-contrast: "{colors.palette.grey-50}"
        icon-base: "{colors.palette.grey-800}"
        icon-muted: "{colors.palette.grey-600}"
        icon-faint: "{colors.palette.grey-500}"
        border-muted: "{colors.palette.alpha-dark-8}"
        border-base: "{colors.palette.alpha-dark-10}"
        border-strong: "{colors.palette.alpha-dark-20}"
        border-focus: "#7698fd"
        overlay-hover: "{colors.palette.alpha-dark-4}"
        overlay-pressed: "{colors.palette.alpha-dark-8}"
        overlay-scrim: "{colors.palette.alpha-dark-40}"
        success-fg: "#198b43"
        warning-fg: "#cb9f34"
        danger-fg: "#b82d35"
        info-fg: "#3250df"
        success-bg: "#e7f9ea"
        warning-bg: "#fefaec"
        danger-bg: "#fceceb"
        info-bg: "#ecf1fe"
        danger-border: "#f2bbb7"
    dark:
        bg-base: "{colors.palette.grey-1100}"
        bg-deep: "{colors.palette.grey-1200}"
        layer-01: "{colors.palette.grey-1000}"
        layer-02: "{colors.palette.grey-900}"
        layer-03: "{colors.palette.grey-800}"
        layer-04: "{colors.palette.grey-700}"
        bg-accent: "#3b5cf6"
        text-base: "{colors.palette.grey-100}"
        text-muted: "{colors.palette.grey-500}"
        text-faint: "{colors.palette.grey-600}"
        text-accent: "#a2bcff"
        text-contrast: "{colors.palette.grey-50}"
        icon-base: "{colors.palette.grey-400}"
        icon-muted: "{colors.palette.grey-600}"
        icon-faint: "{colors.palette.grey-700}"
        border-muted: "{colors.palette.alpha-light-8}"
        border-base: "{colors.palette.alpha-light-10}"
        border-strong: "{colors.palette.alpha-light-20}"
        border-focus: "#a2bcff"
        overlay-hover: "{colors.palette.alpha-light-6}"
        overlay-pressed: "{colors.palette.alpha-light-10}"
        overlay-scrim: "{colors.palette.alpha-dark-60}"
        success-fg: "#6bd586"
        warning-fg: "#f2cf76"
        danger-fg: "#f17471"
        info-fg: "#7698fd"
        success-bg: "#14361d"
        warning-bg: "#4b4025"
        danger-bg: "#461516"
        info-bg: "#021945"
        danger-border: "#97252b"
typography:
    ui:
        fontFamily: Inter
        fontSize: 13px
        fontWeight: 440
        lineHeight: 16px
        letterSpacing: -0.04px
    ui-medium:
        fontFamily: Inter
        fontSize: 13px
        fontWeight: 530
        lineHeight: 16px
        letterSpacing: -0.04px
    ui-small:
        fontFamily: Inter
        fontSize: 12px
        fontWeight: 440
        lineHeight: 16px
    body:
        fontFamily: Inter
        fontSize: 14px
        fontWeight: 440
        lineHeight: 22.4px
    bubble:
        fontFamily: Inter
        fontSize: 14px
        fontWeight: 440
        lineHeight: 21px
    heading-1:
        fontSize: 17px
        fontWeight: 600
        lineHeight: 24px
    heading-2:
        fontSize: 15px
        fontWeight: 600
        lineHeight: 24px
    heading-3:
        fontSize: 13px
        fontWeight: 600
        lineHeight: 20px
    code:
        fontFamily: "JetBrains Mono"
        fontSize: 13px
        fontWeight: 440
        lineHeight: 20px
    mono-family:
        fontFamily: "JetBrains Mono"
    cjk-fallback:
        macos: "PingFang SC"
        windows: "Microsoft YaHei"
        linux: "Noto Sans CJK SC"
rounded:
    xs: 2px
    sm: 4px
    md: 6px
    lg: 8px
    xl: 10px
    row: 6px
    panel: 10px
    composer: 10px
spacing:
    unit: 4px
    row-gap: 4px
    nested-gap: 8px
    shell-inset: 8px
    rhythm-s: 16px
    rhythm-m: 20px
    rhythm-l: 32px
components:
    titlebar:
        height-macos: 48px
        height-windows-linux: 44px
        height-web: 44px
    session-header:
        height: 48px
    sidebar:
        width: 240px
        min-width: 136px
        max-width: 640px
        row-height: 28px
        row-two-line-height: 45px
        row-gap: 3px
        row-radius: "{rounded.row}"
    conversation:
        standard-width: 744px
        standard-content-width: 696px
        full-width-padding-x: 24px
        full-width-padding-x-narrow: 16px
        narrow-breakpoint: 768px
        user-bubble-max: 570.5px
    tool-row:
        height: 28px
        radius: 4px
        file-card-radius: "{rounded.lg}"
    composer:
        radius: "{rounded.composer}"
        max-height: 180px
        dock-side: 12px
        trigger-height: 28px
        trigger-radius: "{rounded.row}"
    settings:
        rail-width: 256px
        rail-width-narrow: 240px
        page-max-width: 728px
        card-width: 720px
        card-radius: "{rounded.lg}"
        card-padding-x: 20px
    server-indicator:
        dot-size: 6px
---

# Kith 界面设计规范

状态：已定稿。基准：OpenCode Desktop（Rune，仓库 anomalyco/opencode，提交 f708f26），补充规则来自 Paseo（提交 816ba5d）的 `docs/design.md`。Kith 现状按 `main` 提交 7ae4917 的 `crates/kith-ui` 记录。

来源路径约定：

- `OC:` = OpenCode 仓库的 `packages/desktop/`。
- `OCW:` = 同一提交下 OpenCode 旧版 Web 端的 `packages/ui/src/styles/`（不在 `packages/desktop` 内，只在桌面端没写数值时用来补圆角、间距基数和字重）。
- `PS:` = Paseo 仓库。
- `KIT:` = gpui-kit 0.13.0（Kith 固定使用的版本）。

标注 `TBD` 的地方是来源里没有找到确定值，实现时不要自行填数，先在实现记录里列出。

## Overview

Kith 的客户端分桌面端（macOS / Windows / Linux）和 Web（GPUI WASM），共用 `crates/kith-ui`。当前界面没有自己的设计 token，颜色、圆角、字号直接取 gpui-kit 的默认主题，因此整体显得平、挤、层次不清。

本规范把 OpenCode Desktop 作为视觉与布局基准：

- 中性灰为主，蓝色只作强调色；表面靠 `layer-01` 到 `layer-04` 分层，边框用半透明黑或白。
- 界面文字以 13px 为主，正文 14px；层级主要靠字重和颜色区分。
- 控件紧凑：侧栏行、工具调用行、输入框工具栏按钮都是 28px 高。
- 会话内容默认居中，列宽 744px（含两侧 24px 内边距，正文宽 696px）；可切换为全宽。

Paseo 只补 OpenCode 没有写成规则的部分（见「Components」末尾）。不采用 Paseo 的颜色、圆角或字体。

实现顺序建议：先做主题 JSON 和 token 模块（见「Kith 主题 JSON 与 token 模块计划」），再按「屏幕布局」逐屏调整，最后对照「映射表」补自绘组件。

## Colors

### 调色板

来源：`OC:apps/desktop/assets/theme.json` 的 `palette`。只用到灰阶和透明度阶；彩色色阶（red / orange / yellow / green / cyan / blue / purple / pink，各 100–1200）在 Kith 里只通过下面的语义色间接使用，需要时可从同一文件取原值。

| 名称                | 值                               |
| ------------------- | -------------------------------- |
| grey-50 … grey-1200 | 见 front matter `colors.palette` |
| alpha-dark-N        | 黑色，不透明度 N%                |
| alpha-light-N       | 白色，不透明度 N%                |

### 语义色

来源：`OC:apps/desktop/assets/theme.json` 的 `light` / `dark`；括号里是原文件引用的调色板名。

| Kith token      | OpenCode 键                    | 浅色                      | 深色                       | 用途                       |
| --------------- | ------------------------------ | ------------------------- | -------------------------- | -------------------------- |
| bg-base         | background-bg-base             | #ffffff (grey-50)         | #161616 (grey-1100)        | 主内容背景                 |
| bg-deep         | background-bg-deep             | #fafafa (grey-100)        | #080808 (grey-1200)        | 窗口底色、外壳             |
| layer-01        | background-bg-layer-01         | #fafafa (grey-100)        | #242424 (grey-1000)        | 卡片、设置卡、深色下输入框 |
| layer-02        | background-bg-layer-02         | #f2f2f2 (grey-200)        | #2e2e2e (grey-900)         | 用户气泡                   |
| layer-03        | background-bg-layer-03         | #eeeeee (grey-300)        | #3a3a3a (grey-800)         | 更上一层                   |
| layer-04        | background-bg-layer-04         | #dbdbdb (grey-400)        | #5c5c5c (grey-700)         | 最上层                     |
| bg-accent       | background-bg-accent           | #3b5cf6 (blue-600)        | #3b5cf6 (blue-600)         | 主按钮                     |
| text-base       | text-text-base                 | #161616 (grey-1100)       | #fafafa (grey-100)         | 正文、行标题               |
| text-muted      | text-text-muted                | #5c5c5c (grey-700)        | #aeaeae (grey-500)         | 次要说明、工具行标题       |
| text-faint      | text-text-faint                | #808080 (grey-600)        | #808080 (grey-600)         | 最弱文字、非当前会话标题   |
| text-accent     | text-text-accent               | #3b5cf6 (blue-600)        | #a2bcff (blue-400)         | 链接、强调文字             |
| text-contrast   | text-text-contrast             | #ffffff (grey-50)         | #ffffff (grey-50)          | 强调色底上的文字           |
| icon-base       | icon-icon-base                 | #3a3a3a (grey-800)        | #dbdbdb (grey-400)         | 图标                       |
| icon-muted      | icon-icon-muted                | #808080 (grey-600)        | #808080 (grey-600)         | 次要图标                   |
| icon-faint      | icon-icon-faint                | #aeaeae (grey-500)        | #5c5c5c (grey-700)         | 最弱图标                   |
| border-muted    | border-border-muted            | #00000014 (alpha-dark-8)  | #ffffff14 (alpha-light-8)  | 卡片内描边                 |
| border-base     | border-border-base             | #0000001a (alpha-dark-10) | #ffffff1a (alpha-light-10) | 分隔线、输入框边框         |
| border-strong   | border-border-strong           | #00000033 (alpha-dark-20) | #ffffff33 (alpha-light-20) | 强调边框                   |
| border-focus    | border-border-focus            | #7698fd (blue-500)        | #a2bcff (blue-400)         | 焦点环                     |
| overlay-hover   | overlay-simple-overlay-hover   | #0000000a (alpha-dark-4)  | #ffffff0f (alpha-light-6)  | 悬停底色                   |
| overlay-pressed | overlay-simple-overlay-pressed | #00000014 (alpha-dark-8)  | #ffffff1a (alpha-light-10) | 按下底色                   |
| overlay-scrim   | overlay-simple-overlay-scrim   | #00000066 (alpha-dark-40) | #00000099 (alpha-dark-60)  | 弹层遮罩                   |
| success-fg      | state-fg-success               | #198b43 (green-800)       | #6bd586 (green-500)        | 成功                       |
| warning-fg      | state-fg-warning               | #cb9f34 (yellow-800)      | #f2cf76 (yellow-500)       | 警告                       |
| danger-fg       | state-fg-danger                | #b82d35 (red-800)         | #f17471 (red-500)          | 错误、删除                 |
| info-fg         | state-fg-info                  | #3250df (blue-800)        | #7698fd (blue-500)         | 提示                       |
| success-bg      | state-bg-success               | #e7f9ea (green-100)       | #14361d (green-1200)       | 成功底色                   |
| warning-bg      | state-bg-warning               | #fefaec (yellow-100)      | #4b4025 (yellow-1200)      | 警告底色                   |
| danger-bg       | state-bg-danger                | #fceceb (red-100)         | #461516 (red-1200)         | 错误底色                   |
| info-bg         | state-bg-info                  | #ecf1fe (blue-200)        | #021945 (blue-1200)        | 提示底色                   |
| danger-border   | state-border-danger            | #f2bbb7 (red-300)         | #97252b (red-900)          | 错误边框                   |

补充（来源 `OC:crates/opencode-ui/src/palette.rs`）：

- 输入框填充 `composer_fill`：深色用 layer-01，浅色用 bg-base（`OC:crates/opencode-ui/src/style.rs`）。
- 行内代码底色：text-base 的 8% 透明。选区：text-accent 的 30% 透明。
- 侧栏当前行底色 `row_active`：深色为 alpha-light-10，浅色为 overlay-hover。
- diff 增删色取 syntax-diff-add / syntax-diff-delete。OpenCode 默认主题（`oc-2`）解析后的值为：浅色 `#198b43` / `#b82d35`，深色 `#6bd586` / `#f17471`；与下面的 success-fg / danger-fg 相同，`crates/kith-ui/assets/theme/kith.json` 沿用这组值。

Kith 不使用 OpenCode 为运行模式着色的那组 token（键名以模式名区分 build / plan 等），Kith 的工作模式用文字标签表示。

## Typography

来源：`OC:crates/opencode-ui/src/style.rs`。字重 440 / 530 是可变字体的中间值，来源见 `OCW:theme.css` 的 `--font-weight-regular: 440`、`--font-weight-medium: 530`。

| token     | OpenCode 名      | 字号 | 字重 | 行高 | 字距      | 用途                       |
| --------- | ---------------- | ---- | ---- | ---- | --------- | -------------------------- |
| ui        | UI               | 13   | 440  | 16   | -0.04     | 默认界面文字、列表行、按钮 |
| ui-medium | UI_MED           | 13   | 530  | 16   | -0.04     | 小节标题、设置行标题       |
| ui-small  | UI_SMALL         | 12   | 440  | 16   | 0         | 辅助信息、时间             |
| body      | MD               | 14   | 440  | 22.4 | 0         | 回复正文（Markdown）       |
| bubble    | BUBBLE           | 14   | 440  | 21   | 0         | 用户消息                   |
| heading-1 | H1               | 17   | 600  | 24   | 0         | 回复内一级标题             |
| heading-2 | H2               | 15   | 600  | 24   | 0         | 回复内二级标题             |
| heading-3 | H3               | 13   | 600  | 20   | 0         | 回复内三级标题             |
| code      | CODE / TOOL_CODE | 13   | 440  | 20   | 0 / -0.04 | 代码块、工具输出           |

字体：

- 界面字体：Inter 可变字体，随包内置（与 OpenCode 相同，见 `OC:apps/desktop/assets/fonts/InterVariable.ttf`）。
- 等宽字体：JetBrains Mono，随包内置。OpenCode 自身用的等宽字体不同，这里是 Kith 的选择。
- 中文字体回退：用系统字体，不内置。macOS 用 PingFang SC，Windows 用 Microsoft YaHei（微软雅黑），Linux 用 Noto Sans CJK SC；都没有时退回系统默认的无衬线中文字体。
- 内置方式：桌面端把字体文件编进二进制并在启动时注册；Web 端随 WASM 一起提供字体文件。字体文件放在 `crates/kith-ui/assets/fonts/`，桌面端和 Web 端共用同一份注册逻辑（`kith_ui::theme::init`）。Web 端另带 Noto Sans SC 子集和 IBM Plex Sans 作为 CJK 回退。
- GPUI 不支持 CSS 的字距（letter-spacing），`-0.04px` 暂不实现；字号和字重按上表。

gpui-kit 0.13.0 默认字号为 16、等宽 13（`KIT:crates/component/src/theme/mod.rs`），比 OpenCode 的 13 / 14 大，需要在主题里改掉。

## Layout

以下尺寸单位都是逻辑像素（pt）。

### 窗口与标题栏

OpenCode：

- 标题栏高度：macOS 48，Windows / Linux 44（`OC:apps/desktop/src/shell/view/chrome.rs` 的 `TITLEBAR_H`）。macOS 左侧为红绿灯预留 74（`OC:apps/desktop/src/shell/view/titlebar.rs` 的 `LIGHTS_W`）。
- 顶部标签行（会话标签）高 36，其中 28 高的控件距顶 8（同文件 `TOP_ROW_H`）。
- 会话头部高 48（`OC:crates/opencode-ui/src/style.rs` 的 `HEADER_H`）。

Kith 现状：`crates/kith-ui/src/lib.rs` 的 `TITLE_BAR_HEIGHT` 为 36，里面放了侧栏开关、会话标题、权限模式标签、工作模式按钮、会话「…」菜单、搜索与快捷键提示、主题切换、右侧面板开关，偏挤。

目标：

- 标题栏高度改为 48（macOS）/ 44（Windows / Linux）/ 44（Web）。桌面端与 OpenCode 一致；Web 端没有系统窗口控件，取与 Windows / Linux 相同的 44。
- 标题栏只放：侧栏开关、当前会话标题、右侧面板开关。搜索、主题切换移到命令面板或设置；权限模式与工作模式移到输入框工具栏或会话头部。
- 会话有 diff / 文件预览标签时，标签行放在会话头部下方，不放进标题栏。

### 侧栏（项目与会话）

OpenCode：

- 侧栏默认宽 240，最小 136，最大 640（`OC:apps/desktop/src/shell/view/sidebar.rs` 的 `SIDEBAR_W` / `MIN` / `MAX`）。
- 会话行高 28，两行时 45，行间距 3（`OC:apps/desktop/src/shell/view/sidebar/rows.rs`）。行圆角 6（`theme.json` 的 `radius-row`）。
- 会话行左侧缩进 32，每深一层再加 14；当前会话标题用 text-base，其余用 text-faint；运行中显示圆环，未读或失败显示状态点；右键打开菜单（同文件）。
- 首页项目列宽 256（`OC:apps/desktop/src/shell/view/home.rs` 的 `PROJECTS_W`）。
- 列表本身用间距和悬停底色区分，不给每行加边框。

Kith 现状：`crates/kith-ui/src/sidebar.rs` 用 gpui-kit 的 `Sidebar` / `SidebarMenu`，项目可折叠，下面列会话，折叠项目上显示运行中和待审批数量；宽度 272（220–360，`crates/kith-ui/src/app.rs`）。底部有写死的 `Avatar::new().name("Johnny")` 和「Johnny」字样加连接状态。

目标：

- 默认宽改为 240，范围 220–360 保留（最小不小于 OpenCode 的 136）。
- 保留「项目 → 会话」两级结构；项目行和会话行都高 28，会话行缩进按 OpenCode 的 32 / +14。
- 去掉写死的头像和名字。底部只保留：连接状态（状态点 + 文字）和设置入口；服务器切换见后文。
- 会话的重命名、删除等操作放右键菜单（与现有 `session_actions.rs` 的能力对应）。

### 会话流（含工具调用）

OpenCode：

- 会话列宽：Focused 488、Comfortable 744（默认）、Wide 1000，均含两侧 24 内边距；正文宽 `CONTENT_W` 696（`OC:crates/opencode-ui/src/style.rs`）。窄窗口断点 768，两侧内边距合计从 48 降到 32（同文件 `sides()`）。
- 时间线顶部留白 8（同文件 `timeline_top()`）。
- 行间距：同类行之间 16，文字与操作之间 20，用户消息或新块周围 32（`OC:crates/session-view/src/timeline/rhythm.rs` 的 `S` / `M` / `L`）。
- 用户消息：右对齐，底色 layer-02（发送中为 layer-01），左右内边距 12，上内边距 8，圆角 10，最大宽 `min(82%, 64ch)`，即 570.5（`OC:crates/session-view/src/timeline/parts.rs`、`style.rs` 的 `BUBBLE_MAX`）。
- 回复：无气泡，直接排正文，用 body 样式。
- 工具调用：一行触发条，高 28，标题用 text-muted，运行中标题有微光动画，展开箭头在右端且只在悬停时出现，圆角 4（`OC:crates/session-view/src/tools/mod.rs`）。展开内容左缩进 12，带 1pt 竖线（`style.rs` 的嵌套规则）。edit / write / patch 显示为文件卡片，圆角 8（`OC:crates/session-view/src/tools/files.rs`）。

Kith 现状：`crates/kith-ui/src/chat.rs` 会话列 `max_w(768)`、`px_6 py_6 gap_6`；用户消息是右对齐的 `Message` + `Bubble`（Secondary）；回复是纯 `TextView` Markdown；edit / write 在会话中显示为带边框的内联卡片，审批和提问也是内联卡片；其他工具调用只出现在右侧面板的「工具」标签。

目标：

- 会话列宽分两档，做成用户设置「对话宽度」，默认「标准」：
    - 标准：列宽 744（含两侧 24 内边距，正文 696），居中，与 OpenCode 默认一致。
    - 全宽：会话列占满中间区域的可用宽度，两侧各留 24 内边距（即 OpenCode `sides()` 的合计 48 的一半，`OC:crates/opencode-ui/src/style.rs`）；窄窗口（小于 768）时两侧各留 16（合计 32 的一半，同文件）。输入框与会话列同宽，仍比正文两侧各宽 12（`DOCK_SIDE`）。
    - OpenCode 的 Focused 488 / Wide 1000 两档 Kith 不采用。
- 行间距按 16 / 20 / 32 三档，不再统一用 `gap_6`。
- 用户气泡按 OpenCode 的底色、内边距、圆角和最大宽。
- 所有工具调用都回到会话流里，以 28 高的触发行为一行；edit / write 保持文件卡片样式，圆角 8。
- 思考过程：折叠为一行触发条，与工具行同样的高度和颜色；是否默认展开沿用设置里的 thinking_display。
- 审批、提问卡片留在会话流中出现的位置，使用 layer-01 卡片 + border-muted 描边。

### 输入框（含「模型 · 推理强度」下拉）

OpenCode：

- 输入框圆角 10（`style.rs` 的 `COMPOSER_RADIUS`），最大高 180（`OC:crates/session-view/src/composer/mod.rs` 的 `COMPOSER_MAX_H`）。
- 输入框与同列堆叠的内容距会话两侧和底部各 12，所以比正文宽 12 × 2（`style.rs` 的 `DOCK_SIDE` / `DOCK_W`）。
- 底部工具栏按钮是 ghost 样式：高 28，左内边距 11，有箭头时右内边距 7、否则 11，间距 4，圆角 6，悬停 overlay-hover，按下 overlay-pressed（`composer/mod.rs` 的 `ghost_with`）。
- 模型按钮：提供方名用 text-faint，斜杠分隔，模型名用 text-muted，后面是箭头；点击打开对话框而不是菜单（`OC:crates/session-view/src/pickers/view.rs` 的 `model_trigger`）。
- 推理强度按钮：显示当前档位；为「Default」时只在鼠标悬停输入框、键盘焦点在该按钮上或列表打开时显示文字，其余时候保留占位不改变布局（同文件 `effort_trigger`）；只在模型支持推理强度时出现。点击打开贴着按钮的菜单。

Kith 现状：输入框带边框、`radius_lg`、`shadow_sm`。K-177 之后，`model_controls` 把一排推理强度按钮放在输入框顶部，展开的模型列表（`max_h 210`）在其上方；底部一排是附件「+」、`model · Provider` ghost 按钮和发送。

目标：

- 去掉输入框顶部的推理强度按钮行和内联模型列表。
- 底部工具栏左侧依次为：附件「+」、模型按钮（`提供方 / 模型`）、推理强度按钮（`档位`）；右侧为发送或停止。两个按钮的文字合起来读作「提供方 / 模型 · 档位」，即一个「模型 · 推理强度」组合，但分成两个触发器，与 OpenCode 一致。
- 模型按钮打开可搜索的对话框或弹层，按提供方分组；推理强度按钮打开菜单。
- 输入框圆角 10，填充用 composer_fill，描边 border-base，聚焦时 border-focus。描边用 gpui-kit 的 1px 边框近似 OpenCode 的 0.5px 描边，去掉现状的 `shadow_sm`。

### 右侧面板

OpenCode：参考截图 `OC:docs/assets/app-hero-light.png` 中，会话右侧是「Files Changed」列表和并排 diff。面板宽度：TBD（未在代码中确认）。

Kith 现状：`crates/kith-ui/src/drawer.rs`，宽 340（280–560），默认打开（`app.rs` 的 `drawer_open: true`）；标签依次为工具、文件、审批、记忆。

目标：

- 工具调用全部放在会话流里，右侧面板去掉「工具」标签，只保留文件、审批、记忆三个标签。
- 默认关闭（现状是默认打开），由标题栏按钮或快捷键打开。
- 面板头部高 48（实现时暂定：与标题栏高度统一）。
- 默认关闭（现状是默认打开），由标题栏按钮或快捷键打开。
- 头部下只用一条 border-base 分隔线，不加阴影。

### 设置

OpenCode（`OC:features/settings/src/shell.rs`）：

- 左侧导航栏宽 256，窗口宽从 800 起逐渐缩到 240；内容整体居中于 1056 宽的区域，两侧 24 留白。
- 页面列最大宽 728，卡片宽 720。
- 窗口宽小于 800 时，左侧导航换成带「返回」的顶栏。
- `OC:features/settings/src/lib.rs` 注释写「328 pt rail」，与 `shell.rs` 的 256 / 240 不一致；本文以 `shell.rs` 的实现为准，Kith 也采用 256（窄时 240）。
- 设置卡片（`OC:features/settings/src/rows.rs`）：底色 layer-01，左右内边距 20，圆角 8，0.5pt border-muted 内描边；行之间用 0.5px border-base 分隔，行上下内边距 20；小节标题 UI_MED，行标题 13/530，说明 13/440 行高 18。

Kith 现状：`crates/kith-ui/src/settings.rs` 与 `settings_config.rs`，标签为通用、连接（仅桌面端）、模型、权限、插件、记忆、项目、设备、关于；页面里大量使用小号 `Button` 作为选项。

目标：

- 改为「左侧导航 + 右侧分组卡片」：左侧列出上述标签，右侧每个小节一张卡片，每行左侧标题 + 说明，右侧控件。
- 选项类设置用开关、下拉或单选，不再用一排按钮表示当前选中项。
- 卡片和行的尺寸按上面的 OpenCode 数值。

### 服务器切换

OpenCode：服务器列表行用 6pt 健康状态点，绿色为正常，红色为不可达，faint 为未知；需要认证时显示锁图标，连接中显示加载圈（`OC:apps/desktop/src/workspace/servers/indicator.rs`）。

Kith 现状：桌面端在设置 → 连接里用「本地 / 远程」两个按钮切换，并填写远程地址和令牌（`crates/kith-ui/src/connection.rs` 的 `connection_panel`）；侧栏底部显示连接状态。Web 端连接的是打开它的那个 kithd。

目标：

- 侧栏底部的连接状态改为 6pt 状态点 + 服务器名（本地或远程地址）。
- 桌面端点击它打开菜单，列出「本地」和当前保存的一个远程服务器，底部有「管理连接…」跳到设置 → 连接。暂时只保存一个远程服务器，与现状一致。
- Web 端只显示状态，不提供切换。

## Elevation & Depth

来源：`OC:crates/opencode-ui/src/palette.rs` 的 `elevation`，以及 `OCW:tokens/theme.css` 的 `--v2-elevation-*`。

- 层级分 raised、floating、overlay 三档，远阴影偏移分别为 2、8、16。
- 每档由 0.5px 描边加两层向下的阴影组成。浅色：描边 alpha-dark-12，阴影 alpha-dark-4 和 alpha-dark-8；深色：描边 alpha-light-16，阴影 alpha-dark-30。
- 输入框、卡片优先用 0.5px 描边，不用大面积阴影。

gpui-kit 的阴影是布尔开关（`shadow`），无法直接表达 0.5px 描边；Kith 用 gpui-kit 的 1px border-base 边框近似。

## Shapes

来源：`theme.json` 的 `numbers`（radius-panel 10、radius-row 6），`OCW:tailwind/index.css`（radius-xs 2、sm 4、md 6、lg 8、xl 10）。

| token                 | 值  | 用途                       |
| --------------------- | --- | -------------------------- |
| xs                    | 2   | 小标记                     |
| sm                    | 4   | 工具调用触发行             |
| md / row              | 6   | 列表行、ghost 按钮、菜单项 |
| lg                    | 8   | 设置卡片、文件卡片         |
| xl / panel / composer | 10  | 面板、输入框、用户气泡     |

gpui-kit 0.13.0 默认 radius 6、radius.lg 8，与上表接近；10 需要在使用处单独设置。

## Components

### 通用规则

1. 层级靠字重和颜色，不靠字号。界面大部分文字 13，正文 14；行标题 text-base，说明 text-muted，最弱信息 text-faint（Paseo §3，与 OpenCode 的用法一致）。
2. 命名一组内容的标题用 530，组内内容用 440（Paseo §3）。
3. 边框用来分组：一组相关设置放在一张卡片里，卡片内行之间只用上边线；列表页的行用间距和悬停底色区分，不加边框（Paseo §5，与 OpenCode 设置卡片一致）。
4. 面板头部与内容之间只用一条底部分隔线（Paseo §5）。
5. 选择器按数量选：少量固定选项用贴着触发器的菜单，长列表或需要搜索的用可搜索弹层，右键操作用上下文菜单，多字段表单用对话框，危险确认用确认对话框（Paseo §6）。对应到 Kith：推理强度用菜单，模型用可搜索弹层，会话操作用右键菜单。
6. 对齐以字形为准：同一卡片里各行的图标左缘和尾部控件右缘对齐；点击区域向外扩展，不移动内容（Paseo §8）。
7. 工具栏按钮的悬停、按下、打开、选中底色统一用半透明覆盖色，即 overlay-hover / overlay-pressed（Paseo §4）。
8. 文案用句子式大小写，标题和按钮末尾不加句号；按钮用动词；空状态用短名词短语（Paseo §10）。中文文案沿用现有 `kith-i18n` 的写法。
9. 禁用状态只降低不透明度，不换颜色（Paseo §11）。

### 映射表

| OpenCode 元素         | Kith 元素                                      | gpui-kit 0.13.0 组件                                              | 缺口 / 自绘                                                            |
| --------------------- | ---------------------------------------------- | ----------------------------------------------------------------- | ---------------------------------------------------------------------- |
| 标题栏                | 标题栏（`lib.rs` / `app.rs` 的 `title_bar`）   | `TitleBar`                                                        | 高度改为 48 / 44 / 44（Web）；按钮精简                                 |     |
| 侧栏会话列表          | 项目 / 会话侧栏（`sidebar.rs`）                | `sidebar::{Sidebar, SidebarMenu, SidebarMenuItem}`、`collapsible` | 行高 28、缩进、当前行底色需调样式；折叠项目计数徽标用 `Badge` 或 `Tag` |
| 侧栏底部状态          | 连接状态 + 设置入口                            | `Button`（ghost）、自绘圆点                                       | 去掉 `Avatar`                                                          |
| 服务器指示            | 服务器切换（桌面端）                           | `menu::PopupMenu` + 自绘 6pt 圆点                                 | 只有本地和一个远程，两项                                               |     |
| 会话头部              | 会话标题 / 标签行（`main_tabs.rs`）            | `tab::{TabBar, Tab}`                                              | 标签行高度待对齐                                                       |
| 用户气泡              | 用户消息（`chat.rs`）                          | `message::Message`、`bubble::Bubble`                              | 底色 layer-02、圆角 10、最大宽 570.5                                   |
| 回复正文              | 回复 Markdown                                  | `text::TextView`                                                  | 正文字号 14、行高 22.4                                                 |
| 思考折叠行            | 思考过程                                       | `collapsible::Collapsible`、`shimmer::ShimmerText`                | 统一为 28 高触发行                                                     |
| 工具触发行            | 工具调用（会话流内）                           | `collapsible::Collapsible`、`shimmer::ShimmerText`                | 右侧悬停箭头、左侧竖线需自绘                                           |
| edit / write 文件卡片 | 内联 diff 卡片                                 | `diff::Diff`                                                      | 卡片圆角 8、头部样式                                                   |
| 审批 / 提问卡片       | 内联审批、提问（`approval.rs`、`question.rs`） | `Button`、自定义卡片                                              | 卡片底色 layer-01 + border-muted                                       |
| 输入框                | 输入框（`chat.rs`）                            | `input::{Input, Textarea}`                                        | 圆角 10、composer_fill                                                 |
| 模型按钮 + 对话框     | 模型选择                                       | `Button`（ghost）+ `dialog::Dialog` 或 `combobox::Combobox`       | 提供方 faint / 模型 muted 的双色标签需自绘文字                         |
| 推理强度按钮 + 菜单   | 推理强度选择                                   | `Button`（ghost）+ `menu::PopupMenu`                              | 「Default」隐藏文字但占位                                              |
| 右侧面板              | 文件 / 审批 / 记忆（`drawer.rs`）              | `resizable`、`tab::TabBar`、`list::ListItem`                      | 默认关闭；去掉「工具」标签                                             |
| 设置外壳              | 设置（`settings.rs`）                          | `setting::{Settings, SettingPage, SettingGroup, SettingItem}`     | 卡片样式、左侧导航宽度                                                 |
| 命令面板              | 搜索（`palette.rs`）                           | `command::Command`                                                | 无                                                                     |

## Do's and Don'ts

- 颜色只从 token 取，不在界面代码里写十六进制颜色。
- 一个界面最多一个强调色实心按钮；危险操作的红色实心按钮只出现在确认对话框里（Paseo）。
- 状态变化（悬停、加载、出现徽标）不能改变布局尺寸；需要显示的控件提前占位（OpenCode 的推理强度「Default」、Paseo）。
- 不使用装饰性元素：没有信息量的头像、名字、大阴影。

## Kith 主题 JSON 与 token 模块计划

gpui-kit 的主题 JSON 格式与 Zed 不同：颜色直接放在每个主题的 `colors` 下，键如 `background`、`sidebar.background`、`muted.foreground`（`KIT:crates/component/src/theme/default-theme.json`）。

1. 新建 `crates/kith-ui/assets/theme/kith.json`，包含浅色、深色两个主题（`Kith Light` / `Kith Dark`），通过 `ThemeRegistry::load_themes_from_str` 加载。`kith_ui::theme::init` 在 `gpui_kit::init` 之后调用。字段映射如下：

| gpui-kit 键                           | Kith token                                   |
| ------------------------------------- | -------------------------------------------- |
| background                            | bg-base                                      |
| foreground                            | text-base                                    |
| muted.background                      | layer-01                                     |
| muted.foreground                      | text-muted                                   |
| border                                | border-base                                  |
| input.border                          | border-base                                  |
| ring                                  | border-focus                                 |
| primary.background                    | bg-accent                                    |
| primary.foreground                    | text-contrast                                |
| secondary.background                  | layer-02                                     |
| accent.background                     | overlay-hover                                |
| sidebar.background                    | bg-deep                                      |
| sidebar.foreground                    | text-base                                    |
| sidebar.border                        | border-base                                  |
| sidebar.accent.background             | overlay-hover（深色当前行为 alpha-light-10） |
| popover.background                    | layer-01（浮层）                             |
| title_bar.background                  | bg-deep                                      |
| list.hover.background                 | overlay-hover                                |
| list.active.background                | overlay-pressed                              |
| danger.background / danger.foreground | danger-bg / danger-fg                        |
| success.* / warning.* / info.*        | 对应 state-bg / state-fg                     |
| overlay                               | overlay-scrim                                |
| selection.background                  | text-accent 30%                              |

其余键（table、tab、chart 等）：TBD，按同一原则从语义色推导。`font.size` 设为 13，`radius` 6，`radius.lg` 8。

实现时暂定（K-185，写在 `kith.json` 里）：

- `shadow` 设为 `false`：规范要求输入框和卡片优先用描边；gpui-kit 的阴影是布尔开关，关掉后组件不再画大阴影。
- `primary.hover.background` / `primary.active.background`：浅色 `#0b34f4` / `#3250df`（blue-700 / blue-800），深色 `#3250df` / `#2c47c8`。
- `secondary.hover.background` / `secondary.active.background`：浅色 layer-03 / layer-04，深色 grey-800 / grey-700。
- `danger` / `success` / `warning` / `info` 的 hover / active 底色：取同色阶的下一档（red / green / yellow / blue 的 200 或 300、900 或 1200），与控件默认底色保持同一色族。
- `scrollbar.background` 用透明色，滑块用 alpha-dark-20 / alpha-light-20，悬停用 alpha-dark-30 / alpha-light-30。
- `switch.background` 用 layer-04，`slider.thumb.background` 用 text-contrast，`progress.bar.background` 用 bg-accent。
- `tab` / `table` 的颜色与 `list` 相同；`table.head.foreground` 用 text-muted；`table.row.border` 用 border-muted。
- `chart.1`–`chart.5` 依次用 blue-500、bg-accent、info-fg、success-fg、danger-fg；bullish / bearish 用 success-fg / danger-fg，grid 用 border-base。
- 代码高亮的语法色取 OpenCode 默认主题 `oc-2` 解析后的值（`themes.json`）；diff 增删色同前。
- `editor.gutter.background` 用 bg-deep，`hint` 用 purple-600 / purple-400。

2. 新建 `crates/kith-ui/src/theme/tokens.rs`：gpui-kit 主题没有的值（layer-02 到 layer-04、text-faint、border-muted / strong、overlay-pressed、尺寸、间距、字号样式）放在这里。颜色由 `KithTokens::new(&Theme)` 按明暗模式返回，尺寸和字号是常量；界面代码通过 `KithTheme::kit()` 和 `KithTextStyle` 取值。
3. 加一个测试：解析 `kith.json`，确认浅色和深色主题都能加载，并抽查上表中的几个颜色等于本文的值。
4. 字体：内置 Inter 可变字体和 JetBrains Mono，放在 `crates/kith-ui/assets/fonts/`，桌面端和 Web 端启动时注册；主题 JSON 的 `font.family` 设为 `Inter`，`mono_font.family` 设为 `JetBrains Mono`，中文回退按「Typography」一节的系统字体。
5. 对话宽度：新增用户设置，取值 `standard` / `full`，默认 `standard`；设置项放在设置 → 通用的外观部分。配置键名和存储位置按 `docs/data-model.md` 的约定确定。

## 归属说明

- 颜色、尺寸、布局和组件样式取自 OpenCode Desktop（anomalyco/opencode，提交 f708f26），MIT 许可，版权归 opencode 及 Mohamed Boudra 所有。若复制其代码或资源文件，需在 Kith 中保留 MIT 许可文本和版权声明。
- 部分通用规则参考 Paseo（getpaseo/paseo，提交 816ba5d）的 `docs/design.md`，Apache-2.0 许可。只借鉴规则内容，不复制其代码。

### 字体

- Inter：随包内置，版本 4.1（rsms/inter 最新发布版），SIL Open Font License 1.1。
- JetBrains Mono：随包内置，版本 2.304（JetBrains/JetBrainsMono 最新发布版，2023-01-14），SIL Open Font License 1.1（仓库 `OFL.txt`）。
- 内置字体时，需随 Kith 一起附上各自的 OFL 许可文本。OFL 允许字体与软件一起打包分发，但不能单独出售字体文件。
- 中文回退字体使用系统自带字体，不随包分发。

## 待定事项

以下是来源里没有找到确定值的地方。已实现的值写在「Kith 主题 JSON 与 token 模块计划」里，标为「实现时暂定」。

- OpenCode 右侧面板的宽度；Kith 沿用现状 340（280–560）。
- gpui-kit 主题 JSON 里少数颜色键（table / tab / chart / switch 等）的参考值；K-185 按语义色推导，见上一节。
- GPUI 不支持字距，`-0.04px` 暂不实现。
