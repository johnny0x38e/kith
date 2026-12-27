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
        bg-base: "#f8f7f5"
        bg-deep: "#eeece8"
        layer-01: "#fcfbfa"
        layer-02: "#f1efec"
        layer-03: "#e8e5e0"
        layer-04: "#dcd8d2"
        bg-accent: "#1c1b1a"
        text-base: "#171615"
        text-muted: "#63615e"
        text-faint: "#63615ec2"
        text-accent: "#2b2927"
        text-contrast: "#faf9f7"
        icon-base: "#32302e"
        icon-muted: "#63615e"
        icon-faint: "#9e9a94"
        border-muted: "#17161510"
        border-base: "#17161517"
        border-strong: "#1716152b"
        border-focus: "#8a8680"
        overlay-hover: "#1716150a"
        overlay-pressed: "#17161514"
        overlay-scrim: "#1413125c"
        success-fg: "#198b43"
        warning-fg: "#b5851d"
        danger-fg: "#b82d35"
        info-fg: "#3d5a80"
        success-bg: "#e7f9ea"
        warning-bg: "#fefaec"
        danger-bg: "#fceceb"
        info-bg: "#eef2f7"
        danger-border: "#f2bbb7"
    dark:
        bg-base: "#161617"
        bg-deep: "#101011"
        layer-01: "#1f1f21"
        layer-02: "#29292c"
        layer-03: "#333337"
        layer-04: "#45454a"
        bg-accent: "#e8e6e1"
        text-base: "#f4f3ef"
        text-muted: "#9e9b96"
        text-faint: "#9e9b96c2"
        text-accent: "#d6d3cd"
        text-contrast: "#161617"
        icon-base: "#d6d3cd"
        icon-muted: "#9e9b96"
        icon-faint: "#6e6b66"
        border-muted: "#ffffff12"
        border-base: "#ffffff17"
        border-strong: "#ffffff2e"
        border-focus: "#9e9b96"
        overlay-hover: "#ffffff0f"
        overlay-pressed: "#ffffff1a"
        overlay-scrim: "#00000099"
        success-fg: "#6bd586"
        warning-fg: "#f2cf76"
        danger-fg: "#f17471"
        info-fg: "#88a9d1"
        success-bg: "#14361d"
        warning-bg: "#4b4025"
        danger-bg: "#461516"
        info-bg: "#172233"
        danger-border: "#97252b"
typography:
    ui:
        fontFamily: Inter
        fontSize: 14px
        fontWeight: 440
        lineHeight: 20px
        letterSpacing: -0.04px
    ui-medium:
        fontFamily: Inter
        fontSize: 14px
        fontWeight: 570
        lineHeight: 20px
        letterSpacing: -0.04px
    ui-small:
        fontFamily: Inter
        fontSize: 13px
        fontWeight: 440
        lineHeight: 20px
    caption:
        fontFamily: Inter
        fontSize: 12px
        fontWeight: 440
        lineHeight: 17px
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
        fontSize: 14px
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
    badge: 4px
    control: 8px
    card: 12px
    composer: 20px
    composer-shell: 24px
    pill: 999px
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
        height-macos: 46px
        height-windows-linux: 46px
        height-web: 46px
    preview-tabs:
        height: 46px
    sidebar:
        width: 240px
        min-width: 220px
        max-width: 360px
        row-height: 30px
        row-two-line-height: 45px
        row-gap: 3px
        row-radius: "{rounded.control}"
    conversation:
        standard-width: 832px
        standard-content-width: 760px
        padding-x: 36px
        history-min-width: 640px
        bottom-padding: 60px
        indicator-padding-top: 12px
        user-bubble-max: 570.5px
    tool-row:
        height: 28px
        radius: "{rounded.control}"
        file-card-radius: "{rounded.card}"
    composer:
        radius: "{rounded.composer}"
        max-height: 180px
        dock-side: 12px
        trigger-height: 28px
        trigger-radius: "{rounded.control}"
    settings:
        rail-width: 240px
        page-max-width: 728px
        card-width: 720px
        card-radius: "{rounded.card}"
        card-padding-x: 20px
    server-indicator:
        dot-size: 6px
---

# Kith 界面设计规范

状态：已定稿。基准：OpenCode Desktop（Rune，仓库 anomalyco/opencode，提交 f708f26），补充规则来自 Paseo（提交 816ba5d）的 `docs/design.md`。K-185–K-195 已按本文实现；当前尺寸和颜色以 `crates/kith-ui/assets/theme/kith.json` 和 `crates/kith-ui/src/theme/tokens.rs` 为准。本文早先按 `main` 提交 7ae4917 记录的「Kith 现状」快照已删除，可在 git 历史中查看。

来源路径约定：

- `OC:` = OpenCode 仓库的 `packages/desktop/`。
- `OCW:` = 同一提交下 OpenCode 旧版 Web 端的 `packages/ui/src/styles/`（不在 `packages/desktop` 内，只在桌面端没写数值时用来补圆角、间距基数和字重）。
- `PS:` = Paseo 仓库。
- `KIT:` = gpui-kit 0.13.0（Kith 固定使用的版本）。

标注 `TBD` 的地方是来源里没有找到确定值，实现时不要自行填数，先在实现记录里列出。

## Overview

Kith 的客户端分桌面端（macOS / Windows / Linux）和 Web（GPUI WASM），共用 `crates/kith-ui`。颜色、字号和组件间距由 Kith 主题统一管理。

本规范把 OpenCode Desktop 作为视觉与布局基准：

- 中性灰为主，蓝色只作强调色；表面靠 `layer-01` 到 `layer-04` 分层，边框用半透明黑或白。
- 界面文字以 14px 为主，辅助和空状态 13px；层级主要靠字重和颜色区分。
- 控件紧凑：侧栏行、工具调用行、输入框工具栏按钮都是 28px 高。
- 会话内容默认居中，可切换为全宽。正文与输入框左右对齐。

Paseo 只补 OpenCode 没有写成规则的部分（见「Components」末尾）。不采用 Paseo 的颜色、圆角或字体。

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
| bg-base         | background-bg-base             | #f8f8f8                   | #161616 (grey-1100)        | 主内容背景                 |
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

- 输入框填充 `composer_fill`：深色用 layer-01，浅色用白色（`OC:crates/opencode-ui/src/style.rs`）。
- 行内代码底色：text-base 的 8% 透明。选区：text-accent 的 30% 透明。
- 侧栏当前行底色 `row_active`：深色为 alpha-light-10，浅色为 `#00000012`。
- diff 增删色取 syntax-diff-add / syntax-diff-delete。OpenCode 默认主题（`oc-2`）解析后的值为：浅色 `#198b43` / `#b82d35`，深色 `#6bd586` / `#f17471`；与下面的 success-fg / danger-fg 相同，`crates/kith-ui/assets/theme/kith.json` 沿用这组值。

Kith 不使用 OpenCode 为运行模式着色的那组 token（键名以模式名区分 build / plan 等）。

## Typography

界面和代码各用一套字号。界面层级优先靠字重、前景色、图标和组间留白区分。辅助文字比正文小一档，路径和时间用次要颜色。下表列出默认值。

| token        | OpenCode 名      | 字号     | 字重 | 行高     | 字距      | 用途                                                                              |
| ------------ | ---------------- | -------- | ---- | -------- | --------- | --------------------------------------------------------------------------------- |
| ui           | UI               | 14       | 440  | 20       | -0.04     | 默认界面文字、列表行、按钮                                                        |
| ui-medium    | UI_MED           | 14       | 570  | 20       | -0.04     | 小节标题、设置行标题                                                              |
| title        | —                | 14       | 570  | 20       | -0.04     | 设置页标题、会话标题。代码里用 `text_title()`                                     |
| dialog-title | —                | 15       | 600  | 24       | 0         | 弹窗标题。代码里用 `text_dialog_title()`                                          |
| field-label  | —                | 13       | 570  | 20       | 0         | 弹窗与表单字段标签。代码里用 `text_field_label()`；非警告说明收入标签旁的 tooltip |
| ui-small     | UI_SMALL         | 13       | 440  | 20       | 0         | 辅助信息、时间                                                                    |
| empty        | —                | 13       | 440  | 20       | 0         | 无内容占位。代码里用 `text_empty()`，颜色用次要文字色                             |
| placeholder  | —                | 随输入框 | 440  | 随输入框 | 0         | 输入框占位文字。颜色用 `text-faint`，比次要文字更浅                               |     | body | MD  | 14  | 440 | 22.4 | 0   | 回复正文（Markdown） |
| bubble       | BUBBLE           | 14       | 440  | 21       | 0         | 用户消息                                                                          |
| heading-1    | H1               | 17       | 600  | 24       | 0         | 回复内一级标题                                                                    |
| heading-2    | H2               | 15       | 600  | 24       | 0         | 回复内二级标题                                                                    |
| heading-3    | H3               | 14       | 600  | 20       | 0         | 回复内三级标题                                                                    |
| code         | CODE / TOOL_CODE | 13       | 440  | 20       | 0 / -0.04 | 代码块、工具输出                                                                  |

字体：

- 界面字体：Inter 可变字体，随包内置（与 OpenCode 相同，见 `OC:apps/desktop/assets/fonts/InterVariable.ttf`）。
- 等宽字体：JetBrains Mono，随包内置。OpenCode 自身用的等宽字体不同，这里是 Kith 的选择。
- 中文字体回退：用系统字体，不内置。macOS 用 PingFang SC，Windows 用 Microsoft YaHei（微软雅黑），Linux 用 Noto Sans CJK SC；都没有时退回系统默认的无衬线中文字体。
- 内置方式：桌面端把字体文件编进二进制并在启动时注册；Web 端随 WASM 一起提供字体文件。字体文件放在 `crates/kith-ui/assets/fonts/`，桌面端和 Web 端共用同一份注册逻辑（`kith_ui::theme::init`）。Web 端另带 Noto Sans SC 子集和 IBM Plex Sans 作为 CJK 回退。
- GPUI 不支持 CSS 的字距（letter-spacing），`-0.04px` 暂不实现；字号和字重按上表。
- 会随数字变化的读数和计时（如过程标题中的运行秒数）用等宽数字（`tnum`），秒数至少显示两位，避免读数每秒改变宽度。

gpui-kit 0.13.0 默认字号为 16、等宽 13（`KIT:crates/component/src/theme/mod.rs`），比 OpenCode 的 13 / 14 大，需要在主题里改掉。

## Layout

以下尺寸单位都是逻辑像素（pt）。

### 窗口与标题栏

OpenCode：

- 标题栏高度：macOS 48，Windows / Linux 44（`OC:apps/desktop/src/shell/view/chrome.rs` 的 `TITLEBAR_H`）。macOS 左侧为红绿灯预留 74（`OC:apps/desktop/src/shell/view/titlebar.rs` 的 `LIGHTS_W`）。
- 顶部标签行（会话标签）高 36，其中 28 高的控件距顶 8（同文件 `TOP_ROW_H`）。
- 会话头部高 48（`OC:crates/opencode-ui/src/style.rs` 的 `HEADER_H`）。

Kith 各栏的工具行高 46，控件高 30，上下各留 8。顶部不画横向分隔线。

- Windows 和 Linux 在工具行上方加一条高 36 的窗口栏，背景跟随侧栏。左边依次放左侧栏开关、文件、编辑、视图、帮助，中间放全圆角命令搜索触发条，窗口按钮跟随系统布局。侧栏顶部不画工具行，直接从「新建会话」开始（K-255），左侧栏展开时主工作区左上角用 `WORKSPACE_RADIUS`，侧栏与主工作区之间不画静止竖线（悬停或拖动边界时显示拖动手柄胶囊）。macOS 同样不画这条静止竖线。
- 双栏设置页的外层容器透明，导航栏和内容栏的背景分别沿用窗口左下角和右下角的半径。
- macOS 窗口模式下，红绿灯距左边框 14，最左侧工具区留出 81。全屏时收回这段留白。
- Web 只显示分栏工具行。

### 侧栏（项目与会话）

OpenCode：

- 侧栏默认宽 240，最小 136，最大 640（`OC:apps/desktop/src/shell/view/sidebar.rs` 的 `SIDEBAR_W` / `MIN` / `MAX`）。
- 会话行高 28，两行时 45，行间距 3（`OC:apps/desktop/src/shell/view/sidebar/rows.rs`）。行圆角 6（`theme.json` 的 `radius-row`）。
- 会话行左侧缩进 32，每深一层再加 14；当前会话标题用 text-base，其余用 text-faint；运行中显示圆环，未读或失败显示状态点；右键打开菜单（同文件）。
- 首页项目列宽 256（`OC:apps/desktop/src/shell/view/home.rs` 的 `PROJECTS_W`）。
- 列表本身用间距和悬停底色区分，不给每行加边框。

目标：

- 侧栏顶部不画品牌字标和工作区下拉，直接从「新建会话」开始（K-255）。浅色侧栏底色为 `#edeceb`。「新建会话」的加号，以及下方「会话」「项目」的文字左缘对齐。
- 默认宽改为 240，范围 220–360 保留（最小不小于 OpenCode 的 136）。
- 保留「项目 → 会话」两级结构；项目行和会话行都高 28，会话行缩进按 OpenCode 的 32 / +14。会话标题前留一个图标位，运行中、压缩中和等待审批的状态画在这里；空闲且有时间戳时，单行右侧显示 12px 等宽数字相对时间（如 `刚刚` / `5m` / `2d` / `12-10`），悬停提示补充所属项目（非按项目分组时）和完整本地时间。项目名称用次要文字颜色，与下方的会话标题区分；项目行右侧的「新建会话」在鼠标悬停项目行时显示。「项目设置」和移除项目放在右键菜单里。
- 「会话」放在「项目」上方，列出没有项目的会话。两行都可以展开、折叠，行高 36，字号 14。名称右侧紧跟折叠箭头：展开时向下，折叠时向右。「添加项目」使用 Lucide 的 `folder-plus-corner` 图标，其右侧是「排序与分组」按钮（Lucide `sliders-horizontal`，非默认配置时右上角带 5px 主题色圆点），支持按项目（默认）/ 按时间（今天、昨天、最近 7 天、最近 30 天、更早）/ 不分组、按最近活跃（默认）/ 创建时间 / 名称排序及升降序；切到按时间或不分组时顶部标题切为「会话」，保留两个按钮。按项目和按时间分组时，每个分组默认最多显示 6 条会话，超出部分收起为「再显示 N 项」，点击展开全部并变为「收起」；打开超出前 6 条的会话会自动展开所属分组。这两行悬停时不铺整行底色。折叠「项目」会收起全部项目行；单个项目仍可单独折叠。「会话」折叠时右侧汇总运行中和待审批数量。
- 去掉写死的头像和名字。底部显示当前服务卡片和设置入口；服务器切换见后文。
- Desktop 保存了远程服务时，侧栏只显示当前服务的项目和会话。底部状态菜单切换服务，切换后列表跟着刷新。其他服务出现待审批、连接失败或会话出错时，左下角服务按钮上方显示提示：每行左侧是状态图标，上面是服务名，下面是原因，右侧是箭头；点击一行会切到该服务，有对应会话时打开该会话。会话出错提示右侧带关闭按钮，打开该会话也会视为已读；已忽略或已查看的出错会话保存在本机，直到出现更新的错误事件才重新提示。运行中只在服务菜单里显示状态。侧栏收起时不显示浮动提示卡片。
- 会话的重命名、删除等操作放右键菜单（与现有 `session_actions.rs` 的能力对应）。文件检查点和历史分叉弹窗里，会话标题放在浅底圆角条里，左侧标「会话」，列表放入限高可滚动视口，行悬停显示圆角底色并补充序号/文件数与本地时间。历史分叉只列出用户提问，右侧使用 30×30 幽灵图标按钮（`git-fork`）触发；每个检查点是默认折叠的面板，标题用该轮消息，展开后列出文件（相对会话目录时显示相对路径，悬停显示完整路径），右侧使用 30×30 幽灵图标按钮（`rotate-ccw`）触发回退预览；预览与确认步骤保留文字按钮。对话流里，用户消息下方提供复制、引用、编辑（`pencil`）、分叉（`git-fork`，停在该提问前并预填原文）以及存在活跃文件检查点时的回退（`rotate-ccw`，直接打开干跑预览）；助手回复下方提供复制、引用与分叉（保留至该回复）。点击用户消息编辑按钮会就地展开编辑框（保留原图，支持 Esc 取消）；若该消息及之后存在活跃检查点，提供「回退文件并发送」可选按钮（先预览确认再重发），冲突时仍可选择「仅重发对话」。提交编辑通过 `POST /v1/sessions/{id}/edit` 在当前会话原地切换 `leaf_entry_id` 至目标节点父节点并重发，旧分支保留在 SQLite `entries` 表中。

### 会话流（含工具调用）

OpenCode：

- 会话列宽：Focused 488、Comfortable 744（默认）、Wide 1000，均含两侧 24 内边距；正文宽 `CONTENT_W` 696（`OC:crates/opencode-ui/src/style.rs`）。窄窗口断点 768，两侧内边距合计从 48 降到 32（同文件 `sides()`）。
- 时间线顶部留白 8（同文件 `timeline_top()`）。
- 行间距：同类行之间 16，文字与操作之间 20，用户消息或新块周围 32（`OC:crates/session-view/src/timeline/rhythm.rs` 的 `S` / `M` / `L`）。
- 用户消息：右对齐，底色 layer-02（发送中为 layer-01），左右内边距 12，上内边距 8，圆角 10，最大宽 `min(82%, 64ch)`，即 570.5（`OC:crates/session-view/src/timeline/parts.rs`、`style.rs` 的 `BUBBLE_MAX`）。
- 回复：无气泡，直接排正文，用 body 样式。
- 工具调用：一行触发条，高 28，标题用 text-muted，运行中标题有微光动画，展开箭头在右端且只在悬停时出现，圆角 4（`OC:crates/session-view/src/tools/mod.rs`）。展开内容左缩进 12，带 1pt 竖线（`style.rs` 的嵌套规则）。edit / write / patch 显示为文件卡片，圆角 8（`OC:crates/session-view/src/tools/files.rs`）。

目标：

- 桌面窗口最小宽度为 1120px；对话区最小宽度为 440px，分屏预览另需至少 180px。展开侧栏时按可用宽度限制侧栏宽度，为对话区和预览保留最小空间；输入框工具栏空间不足时换行。
- 会话列宽分两档，做成用户设置「对话宽度」，默认「标准」：
    - 标准模式下正文和输入框居中，净宽上限 760px，含左右内边距的列宽上限 832px。
    - 全宽模式取消宽度上限。两种模式左右各留 36px，窄窗口和并排视图也保留此间距。
    - 对话区宽度达到 640px、且有至少两条用户消息时显示历史导航。短线距对话区左边缘 8px，默认长 7px，当前位置长 14px，悬停时最长 22px。导航显隐不改变正文宽度。
    - OpenCode 的 Focused 488 / Wide 1000 两档 Kith 不采用。
- 用户消息与模型回复之间双向留 40px（`CONVERSATION_SPEAKER_GAP`），包括回复开头的思考、工具调用和末尾的回合结果。连续用户消息和日期分隔沿用基础间距。用户气泡内部横向留 14px，纵向留 10px。
- 会话内容块之间基础间距为 16（`CONVERSATION_ROW_GAP`）。两种模式的过程汇总块内行间距为 4，整个汇总块与上下正文间隔 12。文件改动卡片独立显示。用户消息等内容可按内容层级增加留白。消息有时间戳时，在首条消息前和跨自然日处居中显示弱化日期分隔线（`今天` / `昨天` / `12月20日` / `2025年12月20日`），用户消息和助手回复的复制/引用图标、`HH:MM` 时间戳、分隔点以及回合耗时和输出速度（`tok/s`）统一使用 13px（`text_ui_small`）与 `text_muted` 颜色（时间悬停显示完整 `YYYY-MM-DD HH:MM:SS`）。回复末尾占一行常显：先放复制/引用按钮，再放时间和分隔点，然后是回合耗时和可用的输出速度，这行与正文间距 12，之后才是结果卡；悬停浮层不采用，因为它会盖住正文最后一行、把统计挤到看不见。用户消息下方的复制/引用按钮仍在桌面端悬停消息时显示，移动端常显占行。历史导航刻度栏悬停预览顶部同步显示提问日期与 `HH:MM`。
- 用户气泡按 OpenCode 的底色、内边距、圆角和最大宽。
- 所有工具调用都回到会话流里，以工具行一行显示工具原始名和对象（图标 + 工具名 + 对象），右侧放匹配数、项数或退出码。`read` / `glob` / `grep` 保持各自的单行（图标 + 工具名 + 对象），不在汇总块内部再合成「查阅」分组；只有折叠卡外层标题显示当前动作，取块内最新一个尚无输出的工具：`read` 显示「正在阅读 …」、`glob` 显示「正在列出 …」、`grep` 显示「正在查找 …」，没有运行中工具时才依次回退到重试、思考和正在处理；块内运行中的行只显示工具名并以微光表示正在进行（与「正在思考」相同的微光，高亮扫过整段文字）。展开内容按工具类型显示结果；`read` 行尾的「打开文件」是图标按钮（ExternalLink，只在悬停时用 tooltip 说明），不占展开区的正文；原始参数收在展开区底部的「原始数据」开关里（带展开箭头和悬停底色），展开后缩进显示 JSON。分类器拦截时才显示徽章。工具结果按状态显示：只有错误（`error`）用危险色，已停止、已取消和已拒绝用次要文字色，右侧写「已停止」「已取消」或「已拒绝」。
- 文件改动与产物共用同一张圆角 12 的结果卡片，在整块过程结束后才显示在过程汇总块之外（不随过程折叠，避免内嵌 diff 被限高裁切）：标题写更改了几个文件（次要文字色），有产物时并列写产物数，右侧是差异图标按钮，悬停提示「审核」。文件行显示文件图标、文件名（正文色）和增减行（13px）；产物行显示产物类型图标、标题和目录，点击打开。`edit` / `write` 在过程块内是工具行（图标 + 原始工具名 + 对象，运行中靠微光表示），它们的改动只由文件行表示，不重复出现产物行；产物行只列 `shell` / 插件产生的交付物。点击文件行在卡片内展开或收起该文件的内嵌 diff（固定统一布局、不换行，内容超宽时横向滚动；并排布局和换行开关只放在右侧的 diff 标签）；只有点击右上角的「审核」按钮才在标签页中打开全部文件的差异。历史 `edit` 缺少修改前的完整文件内容时，内嵌 diff 与审核标签均显示可重建的片段，并隐藏原文件行号。多于一个文件时，差异页顶部放上一个、下一个和「当前 / 总数」。回合汇总卡片默认最多列出 5 个文件，多出的收成一行「··· 再显示 N 条」，点击展开，再点收起。
- 思考过程与过程汇总块：详细模式和简洁模式对包含工具调用的过程段共用同一套可折叠汇总块。简洁模式默认收起；详细模式在该过程段进行中默认展开并自动滚到底部，结束后自动收起（除非用户已手动展开或收起，两种模式都可以点击标题切换）。汇总块展开后按对话区高度动态限制上限：顶部留出 `38px`（移动端/PWA `20px`）与标题行高保证标题容易点击，底部留出浮岛上方间距（`CONVERSATION_BOTTOM_PAD = 60px`），极端矮视口兜底 `160px` / `140px`（未完成首帧布局时回退到 `320px` / `240px`），超出部分在内部滚动，有内容超出视口的一侧显示柔和边缘渐隐；仅含思考且无工具调用的段落同样使用同一套汇总块，只是标题显示思考状态，块内是折叠的思考行，详细程度只决定该块的默认展开状态。对话主滚动区（`chat-scroll`）与过程汇总块、工具输出、提问、审批、记忆变更、历史刻度栏等嵌套滚动区域均使用 `ScrollBounce`，在可滚动卡片内上下滚动时不会带动外层对话一起移动。对话区上下边缘按滚动位置显示渐隐遮罩：顶部有内容滚出时显示 `18px` 轻渐隐，底部未贴底时显示 `44px` 两段缓动渐隐（`26px` 过渡到 `62%` + `18px` 过渡至画布底色），位于正文之上、浮岛与历史刻度栏之下；「回到最新」浮岛使用 `composer_fill` 底色与 `border_muted` 描边。两种模式在思考期间都保留五行的滚动窗口，上下边缘柔和渐隐，结束后折叠成一行触发条（标签为「思考」，带 `Brain` 图标，耗时紧跟标签之后），点击展开。思考和工具调用进行时，读秒紧跟折叠面板的标题，折叠箭头靠右。工具行的读秒也紧跟当前动作，结束后在结果和徽章旁显示最终耗时。耗时不足 1 秒的调用结束后隐藏读秒。外层汇总标题只显示文字和累计耗时。思考行、工具行和过程汇总行共用同一套样式：桌面端高 30px、移动端（PWA）高 36px（审核按钮同为 36px），左右内边距 8px、圆角 8px、悬停底色、右侧 14px 箭头（桌面端悬停显现，移动端常显），展开内容左缩进 12px 并带 1px 竖线。进行中块内只显示工具名（图标 + 工具名 + 对象），不显示动作名。结束后按「查阅 / 改动 / 运行 / 调用」计数汇总，例如「查阅 4 个文件 · 改动 2 个文件 · 运行 1 条命令 · 调用 3 次工具」。过程标题与内层各行（思考、工具、回合文件卡片）的耗时都紧跟对应标题文字，文件改动卡片标题上也显示可用耗时。等待模型输出或压缩时，正文中显示带计时的状态行。搜索行右侧只写「4 处」。运行成功不显示退出码，非 0 才写「退出 N」。
- 审批和提问卡片按对应工具调用放在会话流中，记忆变更卡片没有对应的消息位置，显示在会话末尾。三类卡片使用 layer-01 卡片 + border-muted 描边并裁切溢出内容。已回答或待处理的提问、审批、记忆变更文本和长选项在卡片内换行；已处理的审批和记忆变更卡片收成可点击展开的摘要行，待处理记忆变更的按钮与审批、提问卡片共用 30px 按钮样式。

### 输入框（含「模型 · 推理强度」下拉）

OpenCode：

- 输入框圆角 10（`style.rs` 的 `COMPOSER_RADIUS`），最大高 180（`OC:crates/session-view/src/composer/mod.rs` 的 `COMPOSER_MAX_H`）。
- 输入框与同列堆叠的内容距会话两侧和底部各 12，所以比正文宽 12 × 2（`style.rs` 的 `DOCK_SIDE` / `DOCK_W`）。
- 底部工具栏按钮是 ghost 样式：高 28，左内边距 11，有箭头时右内边距 7、否则 11，间距 4，圆角 6，悬停 overlay-hover，按下 overlay-pressed（`composer/mod.rs` 的 `ghost_with`）。
- 模型按钮：提供方名用 text-faint，斜杠分隔，模型名用 text-muted，后面是箭头；点击打开对话框而不是菜单（`OC:crates/session-view/src/pickers/view.rs` 的 `model_trigger`）。
- 推理强度按钮：显示当前档位；为「Default」时只在鼠标悬停输入框、键盘焦点在该按钮上或列表打开时显示文字，其余时候保留占位不改变布局（同文件 `effort_trigger`）；只在模型支持推理强度时出现。点击打开贴着按钮的菜单。

目标：

- 去掉输入框顶部的推理强度按钮行和内联模型列表。
- 桌面布局的输入区下方是工具栏。左侧依次放附件和权限模式，右侧放模型、上下文用量和发送或停止按钮。空间不足时工具栏换行。
- `+` 按钮打开附件菜单（圆角 8，锚在按钮左上角），两项：「添加图片」（`Image` 图标，保持图片能力检查和 4 张 / 10 MB 上限）和「引用文件」（`FileText` 图标，选任意文件）。文件引用在输入框上方显示为一行 chip（圆角 8、`layer_01` 底、`border-muted` 描边，`FileText` 图标 + 文件名，悬停显示完整路径，右侧 × 移除），最多 8 个；发送时每个引用以 `@路径` 单独一行附在消息文本后面。本机桌面引用会话工作目录内的相对路径（目录外用绝对路径），不上传；Web 和远程 Desktop 先上传到会话工作目录的 `.kith/uploads/`（50 MiB 上限，同名加 `-1`、`-2` 后缀），chip 用返回的相对路径；没有打开会话时拒绝并提示。移动端选项面板里「添加图片」和「引用文件」各占一个按钮。
- 模型按钮打开同一个弹层：上面按提供方分组选模型，下面是当前模型的思考强度滑块。按钮上显示模型名和当前档位，不显示思考图标。悬停提示写出「提供方 / 模型 · 档位」。选模型和调整档位都不关闭弹层。模型不支持思考时，弹层里不出现滑块。
- 打开会话后，模型按钮和发送按钮之间显示上下文占用环。点击打开贴着按钮的面板：已用百分比、已用 / 窗口上限、分类用量条和分项 token，以及上回合与本会话的缓存命中率。用量条仅绘制非零分项，首尾段保留足够宽度显示圆角。草稿页不显示这个入口。移动端把它放进 `+` 打开的选项面板，排在模型按钮后面。
- 向上浏览历史时，输入框上方显示居中的「回到最新」胶囊（见 [Shapes](#shapes)）。有待处理的审批、提问或记忆卡片时显示待处理数量与向下箭头。回到末尾时隐藏浮层。浮层在按钮上方留白 12px，下方留白 8px，不改变输入框位置。会话正文末尾留 60px。
- 输入框圆角 20，填充用 `composer_fill`，描边 `border-base`，聚焦时用实色 `border-focus`，不画阴影。
- **输入框外托盘**：当输入框上方有内容（待处理消息、运行中任务或待办）或下方有会话上下文栏（未开始的草稿会话）时，用 `layer-02` 外框与 `border-muted` 描边包住输入框及对应托盘区域，外框内缩 4px、外圆角 24px（`COMPOSER_SHELL_RADIUS`），内层输入框保持 20px 圆角；上下都无内容时不画外框。外框和输入框都不画阴影。浅色下内层保持白色，深色下内层用页面底色，和外框的 `layer-02` 分开。聚焦时只有内层输入框改用实色 `border-focus`，外框仍是 `border-muted`。底栏左右内边距与输入框工具栏对齐，底边只保留外框那 4px 内缩。
- **启动与新建草稿页**：未选中已有会话时，主区把欢迎语与输入框（含底栏）整体垂直居中，列宽与标准对话模式一致。底栏放「项目切换」（含「无项目会话」默认项（使用 `House` 图标）和添加项目入口；下拉项悬停时通过 tooltip 显示对应工作目录）和「分支」（选中 Git 项目时只读显示当前分支，预留后续分支切换与创建；在无项目会话或非 Git 目录时隐藏）。服务器切换继续留在侧栏底部。发出首条消息时按所选项目、权限模式和模型创建会话，底栏隐藏，输入框落回对话底部。
- **上方托盘（消息 / 待办 / 任务）**：
    - 三类都为空时不显示。
    - 只有一类有内容时不显示标签栏；仅「待办」有内容时默认折叠成单行进度（如 `待办 1/4` 与当前进行中项），通过右侧按钮展开，展开后最多显示 5 行，超出后内部滚动。
    - 多类同时有内容时，顶部固定小标签栏（`消息 N`、`待办 已完成/总数`、`任务 N`），右侧放折叠/展开按钮；标签宽度随内容变化，保留统一的最小点击宽度和水平内边距；选中项用亮色文字与底部短线标识。用户切换标签后保持选择，新内容只更新数字不抢焦点；点击标签时若列表已折叠则展开。列表行间用 `border-muted` 细线分隔，最多显示约 5 行高度，超出后在区域内滚动。**任务行（K-179、K-213）**：只列运行中的后台 shell 和子任务，行尾带停止（`Square`）和打开（`ArrowUpRight`）图标按钮，显示已运行时间；点行本身在对话区与输入框之间展开一个可收起的详情块（`inline-task-detail`，`layer-02` 底、`border-muted` 描边，标题行可再点收起，运行中有同一个停止按钮），点行尾的打开按钮打开标签页；待办行的行本身也是点击展开同一个详情块，行尾的右上箭头按钮则打开待办标签页。**待办行**：通过右侧右上箭头按钮打开详情，行本身不响应点击或悬停。三类列表的普通行高一致，运行中的任务与待办一样使用左侧转圈表示状态，不再重复显示状态文字；消息行的悬停底色使用 `overlay-hover`、圆角 8（`CONTROL_RADIUS`），相对外框再内缩 4（`SPACE_1`）；分隔线保持通栏。

### 主标签栏与右侧面板

独立视图时，会话名称、预览标签和布局按钮共用中间的一行。并排视图时，对话栏和预览栏各自拥有顶部工具栏，分隔线延伸到顶部。选中项用中性灰底、圆角 8 和中等字重区分，未选中项使用次要文字色。标签高 30，预览标签最大宽 184，超长名称省略。悬停时显示关闭按钮，滚轮可横向浏览。右键预览标签打开关闭菜单：关闭、关闭其他、关闭左侧、关闭右侧、关闭全部。文件树上方的目录名加粗，路径使用次要文字颜色，目录信息与文件列表之间留出间距。

Markdown 文件和产物预览共用文档排版样式，与对话回复的紧凑样式分开：页头下方带 `border_muted` 细分隔线，右侧使用双图标分段按钮切换「预览」（`Eye`）与「源码」（`FileCode`）；正文按 `ui_scale` 拉开标题层级（H1 24 / H2 19 / H3 16 / H4 14.5 / H5–H6 14px），行高 1.7、段间距 `1rem`，表格支持横向滚动并增大单元格内边距，引用块与列表使用 `text_muted` 弱化，行内代码带 `4px` 圆角和微内边距，YAML frontmatter 经 `FrontmatterPlugin` 渲染为描述表。阅读列居中，默认宽度上限 700px（在「设置 → 外观与布局 → Markdown 预览」可设为 600–1000px 或全宽），默认打开方式也可设为「预览」或「源码」（默认预览），单个标签页仍可手动切换。

右侧直接从标签栏开始，不单列面板总标题和关闭按钮。「变更」和「文件」共用 54px 高的底栏，左右各留 12px，顶部用一条细线分隔。28px 高的搜索框左侧放搜索图标，右侧依次放清空按钮、16px 高的短竖线和筛选按钮。输入内容后才显示清空按钮。搜索框共用一条聚焦描边，菜单从右端向上展开。

「变更」在搜索框右侧显示「未提交」或「自上回合」和下拉箭头。「文件」使用 `SlidersHorizontal` 图标，显示选项偏离默认值时按钮使用主题强调色并带圆点，菜单提供「恢复默认设置」。Artifacts 只列当前会话的产物。「变更」切换筛选时保留标题，有改动时在旁边显示文件数和可用的增减行数，未提交另有刷新按钮。文件行用状态字母、文件名和目录，行尾显示该文件的增减行数。「变更」与其他标签共用居中空状态。「任务」面板按「后台 shell」「子任务」「待办」三组分节显示（组头用 12px 次要文字色），运行中在前、已结束在后；每行左侧是类型图标和命令或任务名，右侧是已运行时间和状态文字（运行中主题强调色、完成成功色、失败危险色、已停止次要文字色），运行中的后台 shell 和子任务行尾带停止图标按钮，点击一行打开标签页；组为空时不显示组头。后台 shell 和子任务的标签页顶部显示命令或任务名、状态（后台 shell 有退出码时写 `exit N`；子任务另显示 agent 名），运行中带停止按钮，正文是可滚动的输出或子会话消息（子任务消息含文本和工具名行，底部是最后摘要；找不到对应项时显示「这项任务已不存在」）。标签内容与开关见 [客户端实现](architecture.md#14-客户端与-gpui-kit)。

### 输入焦点

点击工作区、侧栏、面板、设置页或弹窗内任意文本输入框（含单行输入、多行输入和只读代码预览）外部时，该输入框失去焦点并收起软键盘，已输入的内容保留。点击输入框内部、选择文本或切换到其他控件时，由相应控件处理焦点。外层键盘作用域（设置页、审批/提问卡片、弹窗）保留各自的键盘导航和快捷键。

### 错误提示

- **表单校验**。提交时标出有问题的输入框，在下方用小图标和说明指出怎么改，焦点移到第一个错误字段。服务地址和令牌随输入重新校验。其他字段开始编辑时清除上次的提示，提交时再次校验。HTTP 明文连接警告独立显示。
- **当前操作失败**。能定位到弹窗、列表行、会话或预览的错误优先留在原处。服务连接和保存失败时保留弹窗及输入内容。对话回合与压缩失败只在对话中显示。工作区顶部显示连接状态，支持管理服务时提供入口。
- **窗口通知**。没有合适展示位置的错误在窗口顶部居中显示。相同标题与内容的通知去重，折叠时最多露出三层。简短的附件操作提示约 6 秒后消失，悬停暂停计时，检测到文字选择后保留。其他错误由用户关闭，成功提示保留 2.5 秒。
- **阅读和复制**。错误卡片与行内提示用浅色底、低对比度描边、错误色图标和主题前景色正文。多行或超过 160 个字符的诊断默认展示摘要，展开后可滚动。选中文字可以复制片段，复制按钮包含标题与完整正文。显示和复制共用处理后的文本，隐藏可识别的令牌、凭据和认证头。

### 移动端外壳

视口宽度小于 768px（`MOBILE_BREAKPOINT`）时使用独立的移动端外壳（`crates/kith-ui/src/mobile/`），不与桌面布局强耦合，具体机制见 [Web 客户端](web.md#pwa-与移动端布局)。

- **安全区**：画布铺满整屏，顶栏、抽屉头部、设置顶栏和输入栏按 `safe_area` 的上、左、右内边距留白，抽屉和预览内容底部避让 home indicator。iOS 主屏独立 PWA 下按 `effective_bottom_inset` 扣除视口高度相对屏幕高度的缺口，避免底部重复留白；软键盘盖住底部时不加底部安全区。
- **顶栏**：高 48px 加顶部安全区。对话状态左侧是侧栏抽屉开关，右侧是新建会话和面板抽屉开关；打开预览标签时左侧换成返回对话，右侧换成关闭当前标签。图标按钮 40 × 40，图标 20px。
- **预览标签**：打开多个预览时，顶栏下方显示可横向滚动的标签条，标签高 36px、圆角 8，最大宽 200px，带关闭按钮。
- **输入栏**：单行胶囊，圆角 24px（`MOBILE_COMPOSER_PILL_RADIUS`），内边距 4px，从左到右依次是 `+`、输入区和 40 × 40 的发送/停止按钮。`+` 打开浮在输入栏上方的选项面板（圆角 16、`composer_fill` 底色），里面合并「添加图片」、「引用文件」、权限、模型（含思考强度）、上下文用量环和草稿会话的项目/分支栏。有上方托盘时仍用 `layer-02` 外框包住托盘和胶囊。只有点在输入区才聚焦并弹出软键盘，点其他区域收起键盘。
- **触控尺寸**：最小点击区域 44px（`MOBILE_TOUCH_TARGET`）；权限/模型/思考触发器高 38px（`MOBILE_COMPOSER_TRIGGER_HEIGHT`）；托盘、队列和差异的小按钮 36px（`MOBILE_SMALL_BUTTON`），托盘标签高 32px。
- **设置与产物页**：列表/详情两段式，顶栏按顶部安全区留白。

### 设置

「远程访问」按本机 Web、局域网、Tailscale、口令和设备令牌分卡片。访问地址与复制地址、快速登录按钮放在同一行，点击快速登录后，在弹窗中显示二维码和复制链接按钮。二维码使用黑白模块和留白，浅色与深色主题均保持扫码所需的对比度。Tailscale 的三种访问范围使用设置页的分段控件，切换期间禁用控件并显示进度。

OpenCode（`OC:features/settings/src/shell.rs`）：

- 左侧导航栏宽 256，窗口宽从 800 起逐渐缩到 240；内容整体居中于 1056 宽的区域，两侧 24 留白。
- 页面列最大宽 728，卡片宽 720。
- 窗口宽小于 800 时，左侧导航换成带「返回」的顶栏。
- `OC:features/settings/src/lib.rs` 注释写「328 pt rail」，与 `shell.rs` 的 256 / 240 不一致；本文以 `shell.rs` 的实现为准，Kith 也采用 256（窄时 240）。
- 设置卡片（`OC:features/settings/src/rows.rs`）：底色 layer-01，左右内边距 20，圆角 8，0.5pt border-muted 内描边；行之间用 0.5px border-base 分隔，行上下内边距 20；小节标题 UI_MED，行标题 13/530，说明 13/440 行高 18。

Kith 实现（K-195、K-253）：`crates/kith-ui/src/settings.rs`、`model_settings.rs` 与 `settings_config.rs`，标签分组见 [设置页](architecture.md#143-桌面和-web-的界面k-170k-205)。设置以完整页面占满主窗口打开；可用宽度小于 800 时切换窄版。打开期间不显示左右侧栏与命令面板，离开设置后恢复左右侧栏进入前的开合状态，页面内可正常打开编辑或确认弹窗。宽版左上角提供返回按钮与「设置」标题、右上角有关闭按钮，并支持按 Esc 关闭（存在页内弹窗时优先关闭弹窗）。导航列表顶部留 16px，导航列表与右侧内容区在滚动时显示滚动条。

目标：

- 改为「左侧导航 + 右侧分组卡片」：左侧列出上述标签，右侧每个小节一张卡片，每行左侧标题、右侧控件。需要补充的说明放在标题旁的信息图标 tooltip 里。界面上所有 tooltip 都用同一种样式：12px、次要文字色。一眼能看懂的选项不加说明。状态、路径和错误仍显示在标题下方。
- 设置导航的组名用 12px 半粗体和次要文字色，组间留 16px。菜单项左侧放 14px Lucide 图标，文字用 13px，行高 30px。选中项使用 8px 圆角背景。
- 同一层级、用途相近的控件统一高度、字号和圆角。设置里的下拉框和分段控件高 28px，默认字号 13px，外圆角 8px，使用主题的 `layer_02` 底色，不加描边。下拉框和每个分段的左右内边距各 10px。下拉框保留向下箭头，短选项按标签和箭头取宽，较长的选项可占用更多可用空间。分段控件内缩 2px，选中项用 6px 圆角、提亮的底色和轻微阴影。开关保留原尺寸和形状。
- 应用图标用两张缩略图单选。选中项显示主题色边框，悬停时显示图标名称。主题配色的色块可在窄屏换行，共 11 套（含晴云）。
- 左侧栏透明度与背景图片：在「设置 → 外观与布局 → 背景」调整。未设置背景图片时，降低左侧栏不透明度（85% / 75% / 65% / 55%）在桌面端启用原生窗口毛玻璃（`WindowBackgroundAppearance::Blurred`），同时把 `Theme.tokens.background` / `Theme.tokens.sidebar` 的渲染背景置为透明并保留不透明的 `theme.colors.*` 代表色，避免破坏对比度计算；外层侧栏容器单次绘制半透明色，顶栏保持透明以免出现双层叠加接缝。设置背景图片后，窗口切回不透明，底层按 `Cover` 铺满窗口并叠一层可调不透明度（85% / 75% / 65% / 55%）的 `theme.background` 可读性遮罩，对话区上下渐变遮罩在有背景图时关闭；此时仅 `tokens.sidebar` 置为透明，`tokens.background` 保持不透明。命令面板与所有弹窗始终显式使用不透明的 `theme.background`，不随侧栏透明或背景图变透；模态遮罩经 `ModalOverlayPlugin` 改画在 `#root` 内并带 `window_corner_radii`，避免 Linux 客户端自绘窗口激活弹窗时四角露出直角。
- 服务列表、归档、记忆、规则、MCP、远程访问和模型列表的行内操作与卡片头部次要操作共用 30 × 30 的 ghost 图标按钮，带无障碍标签与提示。服务添加和编辑使用弹窗；服务测试成功时显示服务名称，失败时在对应行显示原因；已离开服务页时用窗口通知提示。表单提交、取消和删除确认使用文字按钮。
- 两款图标都用白底和连续圆角，白色腹部用黑线勾勒，喉部保留朱红色。幼燕用墨黑色的折翼。只编辑 `assets/icons/flying.svg` 和 `assets/icons/perched.svg`。Mac 图标在 1024 × 1024 画布上四边各留 100 像素透明边距，构建时自动添加。
- 卡片和行的尺寸按上面的 OpenCode 数值。

### 弹窗

- 弹窗默认宽 600px，窄窗口下随可用空间收窄。标准弹窗左右内边距为 24px，上下为 16px。表单弹窗的标题和关闭按钮在同一行垂直居中，并沿正文的左右边缘对齐。滚动正文在字段四周为焦点描边留出空间，滚动条距弹窗右边框内缘 2px。
- 表单和确认弹窗的标题与正文之间、正文与操作区之间各留 20px（`DIALOG_SECTION_GAP`）。底部表单按钮高 30px，与设置页按钮一致。
- 表单正文和操作区合计最多占窗口高度的 70%，上限 560px。超出的正文可滚动，标题和底部操作区固定。权限规则的「添加一行」也放在底部操作区。

### 服务器切换

OpenCode：服务器列表行用 6pt 健康状态点，绿色为正常，红色为不可达，faint 为未知；需要认证时显示锁图标，连接中显示加载圈（`OC:apps/desktop/src/workspace/servers/indicator.rs`）。

目标：

- 桌面端点击它打开菜单，列出「本地」和每台已保存的远程服务，底部有「管理连接…」跳到设置 → 服务列表。菜单项显示连接状态点；有运行中或待审批时在右侧显示数量。
- 其他服务有待审批、连接失败或会话出错时，服务按钮上方显示提示卡片。侧栏收起时不再浮动显示提示卡片，只在服务菜单里显示各服务的运行中和待审批数量。
- 会话标题不重复显示当前服务名。左下角的服务按钮高 48px，和服务菜单共用单行卡片。左侧的 32px 圆形头像框显示操作系统图标，右下角叠加连接状态点。右侧只显示服务名。本机服务按系统显示为「这台 Mac」「这台 PC」或「这台电脑」。悬停时，提示框按行显示服务地址、操作系统和 `kithd` 版本，省略缺失的信息。
- Web 与 Desktop 共用左下角的服务卡片和设置页的当前服务标识。设置侧栏的当前服务切换项使用侧栏底色与 8px 圆角，服务列表行显示操作系统图标与连接状态点。Web 菜单显示当前服务和退出登录入口；通过域名访问时显示连接的主机名，Tailscale 地址取设备名。本机浏览器与 Desktop 使用相同的本机服务名称。

## Elevation & Depth

来源：`OC:crates/opencode-ui/src/palette.rs` 的 `elevation`，以及 `OCW:tokens/theme.css` 的 `--v2-elevation-*`。

- 层级分 raised、floating、overlay 三档，远阴影偏移分别为 2、8、16。
- 每档由 0.5px 描边加两层向下的阴影组成。浅色：描边 alpha-dark-12，阴影 alpha-dark-4 和 alpha-dark-8；深色：描边 alpha-light-16，阴影 alpha-dark-30。
- 输入框、卡片优先用 0.5px 描边，不用大面积阴影。

gpui-kit 的阴影是布尔开关（`shadow`），无法直接表达 0.5px 描边；Kith 用 gpui-kit 的 1px border-base 边框近似。

## Shapes

Kith 的圆角按控件用途选择。主界面和设置页共用 [tokens.rs](../crates/kith-ui/src/theme/tokens.rs) 中的常量，控件在悬停、按下和选中时保持相同轮廓。视图只使用下表中的角色常量，不直接写像素，也不再为同一数值另起别名。

| 圆角   | 常量                               | 用途                                                                                                                                                   |
| ------ | ---------------------------------- | ------------------------------------------------------------------------------------------------------------------------------------------------------ |
| 4px    | `BADGE_RADIUS`                     | 状态标签、快捷键                                                                                                                                       |
| 8px    | `CONTROL_RADIUS`                   | 按钮、单行输入框、标签、侧栏导航、文件树、变更列表、工具调用行                                                                                         |
| 12px   | `CARD_RADIUS`                      | 卡片、代码块、浮层、设置卡片、侧栏服务卡片、对话框、多行输入区、用户消息气泡。窗口外框和主工作区左上角分别用同值的 `WINDOW_RADIUS`、`WORKSPACE_RADIUS` |
| 20px   | `COMPOSER_RADIUS`                  | 主会话输入框                                                                                                                                           |
| 24px   | `COMPOSER_SHELL_RADIUS`            | 输入框外托盘（内缩 4px 包裹 20px 输入框与上方托盘或下方上下文栏）；移动端单行胶囊输入栏 `MOBILE_COMPOSER_PILL_RADIUS`                                  |
| 全圆角 | `RADIUS_PILL` 或 `.rounded_full()` | 开关、状态点、色板、发送和停止按钮、圆形工具栏按钮、窗口栏搜索触发条、输入框上方的「回到最新」浮层、侧栏服务卡片的操作系统头像框                       |

紧密嵌套时，内层圆角取外层圆角减去内缩距离。分段控件外圆角为 8px，内缩 2px，选中项圆角为 6px。

GPUI Kit 0.13.0 的标准 `PopupMenu` 共用主题的 `radius`。常规菜单和右键菜单的外框与菜单项均使用 8px，紧凑菜单项使用 4px。

## Components

### 通用规则

1. 层级靠字重和颜色，不靠字号。界面默认 14，辅助和空状态 13；行标题 text-base，说明 text-muted，最弱信息 text-faint（Paseo §3，与 OpenCode 的用法一致）。设置页和会话标题用 `text_title()`；弹窗标题用 `text_dialog_title()`；无内容占位统一用 gpui-kit 的 `Empty`（图标加短标题，标题用 `text_empty()`），不要用手写说明句代替。输入框 placeholder 用 text-faint。不要直接用 gpui-kit 的 `text_base()`，它跟主题 16px 基准走，会比界面标题大。
2. 命名一组内容的标题用 530，组内内容用 440（Paseo §3）。
3. 边框用来分组：一组相关设置放在一张卡片里，卡片内行之间只用上边线；列表页的行用间距和悬停底色区分，不加边框（Paseo §5，与 OpenCode 设置卡片一致）。
4. 面板头部与内容之间只用一条底部分隔线（Paseo §5）。
5. 选择器按数量选：少量固定选项用贴着触发器的菜单，长列表或需要搜索的用可搜索弹层，右键操作用上下文菜单，多字段表单用对话框，危险确认用确认对话框（Paseo §6）。对应到 Kith：推理强度用菜单，模型用可搜索弹层，会话操作用右键菜单。
6. 对齐以字形为准：同一卡片里各行的图标左缘和尾部控件右缘对齐；点击区域向外扩展，不移动内容（Paseo §8）。
7. 工具栏按钮的悬停、按下、打开、选中底色统一用半透明覆盖色，即 overlay-hover / overlay-pressed（Paseo §4）。
8. 文案用句子式大小写，标题和按钮末尾不加句号；按钮用动词；空状态用短名词短语（Paseo §10）。中文文案沿用现有 `kith-i18n` 的写法。
9. 禁用状态只降低不透明度，不换颜色（Paseo §11）。

### 映射表

| OpenCode 元素           | Kith 元素                                             | gpui-kit 0.13.0 组件                                              | 缺口 / 自绘                                                            |
| ----------------------- | ----------------------------------------------------- | ----------------------------------------------------------------- | ---------------------------------------------------------------------- |
| 标题栏                  | 窗口和各栏顶部（`chrome.rs`、`chrome/window_bar.rs`） | `TitleBar`                                                        | 平台差异见[窗口与标题栏](#窗口与标题栏)                                |
| 侧栏会话列表            | 项目 / 会话侧栏（`sidebar.rs`）                       | `sidebar::{Sidebar, SidebarMenu, SidebarMenuItem}`、`collapsible` | 行高 28、缩进、当前行底色需调样式；折叠项目计数徽标用 `Badge` 或 `Tag` |
| 侧栏底部状态            | 连接状态 + 设置入口                                   | `Button`（ghost）、自绘圆点                                       | 去掉 `Avatar`                                                          |
| 服务器指示              | 服务器切换（桌面端）                                  | `menu::PopupMenu` + 自绘 6pt 圆点                                 | 本地和每台已保存的远程服务                                             |     |
| 会话头部                | 会话名称与预览标签（`chrome.rs`）                     | `Button`、`ScrollHandle`                                          | 选中项使用圆角底色                                                     |
| 用户气泡                | 用户消息（`chat.rs`）                                 | `message::Message`、`bubble::Bubble`                              | 底色 layer-02、圆角 12、最大宽 570.5                                   |
| 回复正文                | 回复 Markdown                                         | `text::TextView`                                                  | 正文字号 14、行高 22.4                                                 |
| 思考折叠行              | 思考过程                                              | `collapsible::Collapsible`、`shimmer::ShimmerText`                | 统一为 28 高触发行                                                     |
| 工具触发行              | 工具调用（会话流内）                                  | `collapsible::Collapsible`、`shimmer::ShimmerText`                | 右侧悬停箭头、左侧竖线需自绘                                           |
| edit / write 文件卡片   | 内联 diff 卡片                                        | `diff::Diff`                                                      | 卡片圆角 12                                                            |
| 审批 / 提问卡片         | 内联审批、提问（`approval.rs`、`question.rs`）        | `Button`、自定义卡片                                              | 卡片底色 layer-01 + border-muted                                       |
| 输入框                  | 输入框（`chat.rs`）                                   | `input::{Input, Textarea}`                                        | 圆角 20、composer_fill                                                 |
| 模型按钮 + 对话框       | 模型选择                                              | `Button`（ghost）+ `dialog::Dialog` 或 `combobox::Combobox`       | 提供方 faint / 模型 muted 的双色标签需自绘文字                         |
| 模型按钮 + 思考强度弹层 | 模型选择与思考强度                                    | `Button`（ghost）+ `popover::Popover` + `slider::Slider`          | 按钮显示模型名和当前档位，同一个弹层里切换模型并调整思考强度           |
| 上下文占用环            | 上下文用量面板                                        | `Button`（ghost）+ `canvas` + `popover::Popover`                  | 模型按钮与发送按钮之间显示占用环，点开查看分类 token 和缓存命中率      |
| 右侧面板                | 会话面板（`drawer.rs`）                               | `resizable`、`list::ListItem`                                     | 默认关闭，顶栏直接切换标签                                             |
| 设置外壳                | 设置（`settings.rs`）                                 | `setting::{Settings, SettingPage, SettingGroup, SettingItem}`     | 卡片样式、左侧导航宽度                                                 |
| 命令面板                | 搜索（`palette.rs`）                                  | `command::Command`                                                | 无                                                                     |
| 空状态                  | 列表、面板、设置卡片和对话框的无内容占位              | `empty::{Empty, EmptyHeader, EmptyMedia, EmptyTitle}`             | 面板用铺满的 `Empty`，卡片和弹层用紧凑样式；标题用短名词短语           |

## Do's and Don'ts

- 颜色只从 token 取，不在界面代码里写十六进制颜色。
- 一个界面最多一个强调色实心按钮；危险操作的红色实心按钮只出现在确认对话框里（Paseo）。
- 状态变化（悬停、加载、出现徽标）不能改变布局尺寸；需要显示的控件提前占位（OpenCode 的推理强度「Default」、Paseo）。
- 不使用装饰性元素：没有信息量的头像、名字、大阴影。

## Kith 主题 JSON 与 token 模块（K-185 已实现）

gpui-kit 的主题 JSON 格式与 Zed 不同：颜色直接放在每个主题的 `colors` 下，键如 `background`、`sidebar.background`、`muted.foreground`（`KIT:crates/component/src/theme/default-theme.json`）。

1. 新建 `crates/kith-ui/assets/theme/kith.json`，包含浅色、深色两个主题（`Kith Light` / `Kith Dark`），通过 `ThemeRegistry::load_themes_from_str` 加载。`kith_ui::theme::init` 在 `gpui_kit::init` 之后调用。字段映射如下：

| gpui-kit 键                    | Kith token                                       |
| ------------------------------ | ------------------------------------------------ |
| background                     | bg-base                                          |
| foreground                     | text-base                                        |
| muted.background               | layer-01                                         |
| muted.foreground               | text-muted                                       |
| border                         | border-base                                      |
| input.border                   | border-base                                      |
| ring                           | border-focus                                     |
| primary.background             | bg-accent                                        |
| primary.foreground             | text-contrast                                    |
| secondary.background           | layer-02                                         |
| accent.background              | overlay-hover                                    |
| sidebar.background             | bg-deep                                          |
| sidebar.foreground             | text-base                                        |
| sidebar.border                 | border-base                                      |
| sidebar.accent.background      | overlay-hover（深色当前行为 alpha-light-10）     |
| popover.background             | layer-01（浮层）                                 |
| title_bar.background           | bg-deep                                          |
| list.hover.background          | overlay-hover                                    |
| list.active.background         | overlay-pressed                                  |
| danger.background              | danger-fg（强红；关闭按钮悬停底色）              |
| danger.foreground              | 强红底上的前景，同 `button.danger.foreground`    |
| danger.active.background       | 强红按下档，同 `button.danger.active.background` |
| success.* / warning.* / info.* | 对应 state-bg / state-fg                         |
| overlay                        | overlay-scrim                                    |
| selection.background           | text-accent 30%                                  |

其余键（table、tab、chart 等）：TBD，按同一原则从语义色推导。`radius` 和 `radius.lg` 分别对应[圆角规范](#shapes)中的控件和卡片。

实现时暂定（K-185，写在 `kith.json` 里）：

- `shadow` 设为 `false`：规范要求输入框和卡片优先用描边；gpui-kit 的阴影是布尔开关，关掉后组件不再画大阴影。
- `primary.hover.background` / `primary.active.background`：浅色 `#0b34f4` / `#3250df`（blue-700 / blue-800），深色 `#3250df` / `#2c47c8`。
- `secondary.hover.background` / `secondary.active.background`：浅色 layer-03 / layer-04，深色 grey-800 / grey-700。
- `success` / `warning` / `info` 的 hover / active 底色：取同色阶的下一档（green / yellow / blue 的 200 或 300、900 或 1200），与控件默认底色保持同一色族。`danger.hover.background` 同理；`danger.foreground` 和 `danger.active.background` 例外，它们要和 `danger.background` 的强红配对（gpui-kit 标题栏的关闭按钮悬停用前者画图标、按下用后者作底色），取值与 `button.danger.foreground` / `button.danger.active.background` 相同。
- `scrollbar.background` 用透明色，滑块距容器边缘 2px（`SCROLLBAR_THUMB_INSET`），默认用 alpha-dark-20 / alpha-light-20，悬停用 alpha-dark-30 / alpha-light-30。
- `switch.background` 用 layer-04，`slider.thumb.background` 用 text-contrast，`progress.bar.background` 用 bg-accent。
- `tab` / `table` 的颜色与 `list` 相同；`table.head.foreground` 用 text-muted；`table.row.border` 用 border-muted。
- `chart.1`–`chart.5` 依次用 blue-500、bg-accent、info-fg、success-fg、danger-fg；bullish / bearish 用 success-fg / danger-fg，grid 用 border-base。
- 代码高亮的语法色取 OpenCode 默认主题 `oc-2` 解析后的值（`themes.json`）；diff 增删色同前。
- `editor.gutter.background` 用 bg-deep，`hint` 用 purple-600 / purple-400。

2. 新建 `crates/kith-ui/src/theme/tokens.rs`：gpui-kit 主题没有的值（layer-02 到 layer-04、text-faint、border-muted / strong、overlay-pressed、尺寸、间距、字号样式）放在这里。颜色由 `KithTokens::new(&Theme)` 按明暗模式返回，尺寸和字号是常量；界面代码通过 `KithTheme::kit()` 和 `KithTextStyle` 取值。
3. 加一个测试：解析 `kith.json`，确认浅色和深色主题都能加载，并抽查上表中的几个颜色等于本文的值。
4. 字体：内置 Inter 可变字体和 JetBrains Mono，放在 `crates/kith-ui/assets/fonts/`，桌面端和 Web 端启动时注册；主题 JSON 的 `font.family` 设为 `Inter`，`mono_font.family` 设为 `JetBrains Mono`，中文回退按「Typography」一节的系统字体。
5. 对话宽度：新增用户设置，取值 `standard` / `full`，默认 `standard`；设置项放在设置 → 外观与布局 → 布局。配置键名和存储位置按 `docs/data-model.md` 的约定确定。

## 归属说明

- 颜色、尺寸、布局和组件样式取自 OpenCode Desktop（anomalyco/opencode，提交 f708f26），MIT 许可，版权归 opencode 及 Mohamed Boudra 所有。若复制其代码或资源文件，需在 Kith 中保留 MIT 许可文本和版权声明。
- 部分通用规则参考 Paseo（getpaseo/paseo，提交 816ba5d）的 `docs/design.md`，Apache-2.0 许可。只借鉴规则内容，不复制其代码。

### 字体

- Inter：随包内置，版本 4.1（rsms/inter 最新发布版），SIL Open Font License 1.1。
- JetBrains Mono：随包内置，版本 2.304（JetBrains/JetBrainsMono 最新发布版，2023-01-14），SIL Open Font License 1.1（仓库 `OFL.txt`）。
- 内置字体时，需随 Kith 一起附上各自的 OFL 许可文本。OFL 允许字体与软件一起打包分发，但不能单独出售字体文件。
- 中文回退字体使用系统自带字体，不随包分发。

## 待定事项

以下是来源里没有找到确定值的地方。已实现的值写在「Kith 主题 JSON 与 token 模块」里，标为「实现时暂定」。

- OpenCode 右侧面板的宽度；Kith 用 340（280–560）。
- gpui-kit 主题 JSON 里少数颜色键（table / tab / chart / switch 等）的参考值；K-185 按语义色推导，见上一节。
- GPUI 不支持字距，`-0.04px` 暂不实现。
