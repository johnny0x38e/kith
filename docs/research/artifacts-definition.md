# 主流 AI 产品如何定义「Artifacts」：ChatGPT / Claude / Replit / Lovable / Cursor 等一手来源调研

> 状态：调研记录，2026-12-24（Asia/Singapore）。结论去向：本调研只给 Kith 收窄 artifacts 收集范围提供依据，决定与实现见[路线图 §2.31](../plan/ROADMAP.md)；本文不直接改任何代码或产品规格。范围：官方帮助中心、官方文档与官方博客的一手定义；区分「官方明确陈述」与「观察/推断」。GitHub 社区转发、第三方博客转述不作为一手依据，文末单列不可用的一手来源。

## 0. 一页结论

1. **主流产品的一致定义是「实质、自包含、可复用的可交付内容」，不是「任何文件变化」。** Claude 官方帮助中心给出四条判据：重要且自包含（通常超过 15 行）、用户大概率想在会话外编辑/迭代/复用、无需额外会话上下文即可独立成立、用户日后可能回引或复用；类型包括文档、代码片段、单页网站、图片、图表/流程图、仪表盘、小型交互工具等 [claude-help]。ChatGPT 的 canvas 对应物同样收窄：官方帮助中心称通常在生成超过 10 行内容、或检测到写作/代码编辑场景时自动打开，写作与代码是主要类型 [openai-help]。
2. **触发以模型判断为主，用户可强制，系统不做「文件变了就收集」的全量扫描。** OpenAI 官方博客明说已训练 GPT‑4o「知道何时打开 canvas」，核心行为包括触发 canvas、定向编辑、整篇重写、行内评论 [openai-blog]。在提示词里写「use canvas」可强制打开 [openai-help]。Anthropic 发布稿称当用户要求生成代码片段、文档或网站设计等内容时，这些内容以 Artifacts 形式出现在专用窗口 [anthropic-35]。
3. **明确排除：短回答、解释/Q&A、常规问答不进 artifact。** OpenAI 官方博客说模型被训练为避免对一般 Q&A 过度触发，例如「Help me cook a new recipe」不应打开 canvas，且代码方向刻意偏向少触发以免打扰 heavy users [openai-blog]。Claude 的「超过 15 行且自包含」是同一排除逻辑的可操作化版本 [claude-help]。
4. **代码工作区里的例行编辑在多数产品中归「changes/diffs」，不归 artifacts。** Cursor 官方文档把 Agent 编辑描述为「编辑会随着工作进行被应用，在 diff view 里审查、不想要就 reject」[cursor-review]；Replit 官方文档明确区分：artifacts 是可 publish 的完整独立输出，项目里的文件/图片/CSV/代码只是支撑 assets，本身不能单独 publish [replit]。这与 Kith 当前「edit/write、shell diff、消息链接全量收集」形成直接对照。
5. **生命周期是「可编辑画布 + 可导出」，不是工作区文件的镜像。** Claude artifacts 在对话旁的专用窗口打开，可直接编辑、迭代、分享链接，模板型 artifact 还可导出为 Word/PDF/Markdown/HTML/PowerPoint 等 [claude-help]。ChatGPT canvas 同样可直接编辑正文/代码、回滚版本，并导出 PDF/Markdown/Word 或按语言导出代码文件 [openai-help]。Replit 的 publish 则是把整个 project 一起上线，每个 artifact 得到可分享 URL [replit]。

## 1. ChatGPT Canvas（OpenAI 官方口径下的等价概念）

> 说明：OpenAI 不把这件事命名为「Artifacts」；官方名称是 **canvas**。下文把 canvas 作为「ChatGPT 侧的 artifact 等价物」处理，并保留官方原词。

### 1.1 定义与类型（官方明确陈述）

- OpenAI 帮助中心把 canvas 定义为「用于处理需要编辑与修订的写作和代码项目的新界面」，用户可高亮特定章节指示 ChatGPT 聚焦，也可在画布里直接编辑文本或代码、通过快捷键调整长度/调试代码、并用返回按钮恢复旧版本 [openai-help]。
- 官方博客称 canvas 是「在独立窗口中与 ChatGPT 协作处理写作和代码项目」的新界面，适用于「beyond simple chat」的较复杂写作/编程项目 [openai-blog]。
- 类型以**写作类文档**与**代码类内容**为主：帮助中心列出写作快捷键（建议编辑、调整长度、改阅读等级、润色、加 emoji）与代码快捷键（加日志、加注释、修 bug、移植语言、代码审查）[openai-help]；下载方面，普通文档可导出 PDF/Markdown/Word，代码类 canvas 按检测到的语言导出对应扩展名（`.py`、`.js`、`.sql` 等）[openai-help]。

### 1.2 什么时候创建 vs 只在聊天里回复（官方明确陈述）

- 帮助中心给出可操作阈值：**「通常 ChatGPT 在生成超过 10 行的内容，或检测到使用写作/代码界面有帮助的场景时，会自动打开 canvas」** [openai-help]。同页还说用户在提示词里加「use canvas」可要求打开 canvas，也可用「open a canvas / open a coding canvas」新建空白 canvas，或把既有项目粘贴进空白 canvas 继续处理 [openai-help]。
- 官方博客补充了决策边界的训练目标：对「Write a blog post about the history of coffee beans」这类提示应打开 canvas，对「Help me cook a new recipe for dinner」这类一般 Q&A 应避免过度触发 [openai-blog]。博客还披露写作方向触发正确率 83%、代码方向 94%（均为相对 baseline 的内部评估），并坦言代码方向刻意偏向少触发 [openai-blog]。

### 1.3 谁决定（官方明确陈述）

- 模型决定为主：博客称已训练 GPT‑4o「知道何时打开 canvas、做定向编辑还是整篇重写」，核心行为包含「Triggering the canvas for writing and coding」「Generating diverse content types」「Making targeted edits」「Rewriting documents」「Providing inline critique」[openai-blog]。
- 用户可覆盖：显式写「use canvas」、说「open a canvas」或在工具箱里调用 canvas，均可强制进入 [openai-help]。

### 1.4 编辑既有文件算不算 artifact？（官方陈述 + 推断分开）

- 官方陈述：canvas 可打开既有项目——用户可把内容粘贴进空白 canvas，或直接在 canvas 里编辑 [openai-help]；一旦处在 canvas 里，模型负责定向编辑或整篇重写 [openai-blog]。
- 推断（非官方原话）：这意味着 ChatGPT 里的「artifact」是**一次协作编辑会话**，不是「工作区里任何被改过的文件」。判据落在内容规模与任务类型（写作/代码项目、超过约 10 行、需反复修订），而不是文件系统是否发生了变化。

### 1.5 后续变化（官方明确陈述）

- OpenAI 帮助中心的 Model Release Notes 称，2026 年 5 月 28 日起 GPT‑5.5 Instant/Thinking 不再提供 canvas，写作与代码功能改由聊天回复内的 writing blocks / code blocks 承载，付费用户可在旧模型上限时继续使用 canvas [openai-release]。这说明「专用窗口」本身不是不可替代品，**收窄后的内容形态比窗口形态更稳定**。

## 2. Claude Artifacts（Anthropic 官方口径）

### 2.1 定义与四条判据（官方明确陈述）

- Anthropic 帮助中心称：「Claude creates an artifact when the content it's sharing meets these criteria」，四条为：(1) 重要且自包含，通常超过 15 行；(2) 用户大概率想在会话外编辑、迭代或复用；(3) 无需额外会话上下文即可独立成立；(4) 用户大概率会回引或以后使用 [claude-help]。
- 同页给出新版通俗定义：artifact 是「Claude 为你做的、你会拿给别人看的东西：设计、幻灯片、文档、仪表盘或小型交互工具」，打开在对话旁，可编辑、回来继续、分享给他人；可在任意对话（含 Claude Code）里要求，或从 Artifacts 标签的模板起步 [claude-help]。
- 历史版本（当前帮助中心仍可检索到的旧版表述）列出的常见类型包括：Markdown/纯文本文档、代码片段、单页 HTML 网站、SVG 图片、图表与流程图、交互式 React 组件 [claude-help-legacy]。新版表述把范围扩到文档、代码片段、单页网站、图片、图表/流程图、仪表盘、小型交互工具 [claude-help]。

### 2.2 触发条件与「谁决定」（官方明确陈述）

- 判据由模型在生成内容时套用：同一帮助中心页用「Claude creates an artifact when...」表述，说明触发主体是模型对「正在分享的内容」做判断，而不是用户每次事先声明 [claude-help]。
- 用户也可显式要求：帮助中心在同页说明「Ask for one in any conversation with Claude, including in Claude Code」，并可从模板起步；Claude Academy 教程同样说可指定种类、也可描述任务让 Claude 自行选择，选错时可直接说想要哪一种 [claude-help][claude-academy]。
- 发布稿的原始表述更朴素：当用户要求生成代码片段、文本文档或网站设计等内容时，这些 Artifacts 会出现在对话旁的专用窗口，用户可在其中实时查看、编辑与构建 [anthropic-35]。到 2024 年 8 月正式版发布稿，Anthropic 仍强调「专用空间里看到、迭代和构建代码、文档与可视化」[anthropic-ga]。

### 2.3 明确排除项与规模阈值（官方明确陈述）

- 官方给的不是「黑名单式禁入清单」，而是**正向四判据 + 约 15 行门槛**；不满足「重要且自包含 / 会复用 / 能独立成立 / 会回引」的内容默认留在聊天里 [claude-help]。
- 推断（基于判据反推，非官方逐字禁令）：短回复、单点解释、一次性问答、依赖上文才能读懂的片段，因为既不自包含、也不 likely 被复用，自然不满足触发条件。需要强调：官方未在本页写出「以下类型永不做 artifact」的穷举清单，不要把反推写成官方承诺。

### 2.4 并非一切旁路产物都是 artifact（官方明确陈述）

- Claude Academy 官方教程特别提醒：**「Not everything Claude makes beside the chat is an artifact」**——Claude 也可能为你生成一个下载文件，或导出到 PowerPoint / Google Docs；artifact 的标志是有自己可分享、可与队友共同编辑的页面 [claude-academy]。这是区分「文件」与「artifact」的官方关键句。
- Claude Code 语境同样收窄：帮助中心称 Claude Code 可把「session output」publish 为 artifact（私有 URL、原地更新、组织内可分享），例子是 PR walkthrough、dashboard、边工作边填充的时间线，并且可用 `/design` 做设计、用自然语言做文档 [claude-help]。即在编码 agent 里，artifact 指的是**经挑选并发布的会话产出页**，不是每一次文件编辑。

### 2.5 生命周期（官方明确陈述）

- 在对话旁专用窗口打开；可直接编辑、选中文本「Edit with Claude」、或在聊天里要求修改；模板型 artifact 可直接在画布上改文档/幻灯片/设计元素；完成后可 Share 或 Export（如 Docs 导出 Word/PDF/Markdown/HTML/纯文本/Google Docs，Slides 导出 PowerPoint/PDF 或直达 Google Slides）[claude-help]。
- 组织层面，Team/Enterprise 的 owner 可在 Organization settings > Artifacts 开关 artifacts 或任一模板 [claude-help]。这说明 artifact 的存在是**可治理的产品对象**，而非工作区变化的被动镜像。

## 3. 其他可比产品（仅纳入能引一手来源者）

### 3.1 Replit Agent：artifact = 可 publish 的完整输出，文件只是 assets（官方明确陈述）

- Replit 官方文档《What's an Artifact?》定义：artifacts 是 Replit 上可 publish 的东西，如 Web app、移动 app、幻灯片、动画、数据 app、3D 游戏与设计；每件都是完整独立的输出，publish 后得到自己的可分享 URL [replit]。
- 官方明确划界：**「Everything else in your project — files, images, CSVs, code — supports your artifacts but can't be published on its own」**；FAQ 再次强调 artifact 与 file 的区别——artifact 是可 publish 的 app/slides/video，file（CSV、图片、代码）是支撑 artifact 的项目 assets，本身不能单独 publish [replit]。
- 创建方式两条：描述需求由 Agent 判断类型并构建，或先选定类型再描述；也可通过聊天、预览面板 + 号、Library 侧边栏新增 [replit]。一个 project 最多 9 个 artifacts（移动 app 最多 1 个），信息明确排除「无限收集」式设计 [replit]。

### 3.2 Lovable：生成文件独立于应用代码，落在 Files 标签而非代码区（官方明确陈述）

- Lovable 官方文档《Generate files and analyze data》称：你让 Lovable 分析数据、建文档、转换文件时，它在隔离环境写/跑脚本，然后以生成文件形式返回；**这些文件保存在项目的 Files 标签，不在应用代码里，所以创建它们不会改动应用** [lovable]。
- 生成文件的发现方式是回复里的文件卡片/列表，点开进入 Files 标签，可搜索、预览、下载、整理成 collections；用后续提示修改文件会保存新版本（如 `report_v2.pdf`）以便对比 [lovable]。
- 推断：Lovable 的概念更接近「generated files」而非 Claude 式 artifacts——它刻意把「交付文件」与「应用代码」分开存放，正对应 Kith 需要的「routine code edits ≠ deliverables」那条分界线。

### 3.3 Cursor / Windsurf（今 Devin Desktop）：代码编辑走 diff/review，官方未把每次编辑称作 artifact（官方明确陈述 + 明确的未检出说明）

- Cursor 官方学习文档《Reviewing and testing code》描述 Agent 工作方式：**「The diff view shows changes as they happen」**，看到方向不对可随时 Stop 或取消并重定向；Agent Review 则在任务完成后逐行分析 proposed edits 并标记问题，本地变更可对照主分支审查 [cursor-review]。全页谈的是 diff / review / commit 卫生，未把「每次编辑」定义为 artifact。
- Devin Desktop 官方《Quick Review》同理：本地 agent 做出变更后，用统一 diff（unified diff of the pending changes）送独立模型审查，查 bug/安全/性能/错误处理/风格 [devin-quick]。Windsurf 旧域名的文档已重定向到 Devin Docs，`docs.windsurf.com/windsurf/quick-review` 现返回 Devin 内容 [devin-quick]。
- **未检出说明**：在 Cursor 与 Windsurf/Devin 的官方文档中，未检索到把「workspace 文件变更」正式定义为「artifact」的页面；其官方语言是 diff / changes / review。这本身是一项有效观察：代码 agent 的一手文档把每次编辑归入可审查的变更流，而不是 artifact 收集流。

### 3.4 v0：整应用生成，官方语言是 generated app / preview / publish（官方明确陈述）

- Vercel 的 v0 官方 Quickstart 以「describe → generate a working application → review the generated app」组织流程，代码通过 Code 标签查看、预览在预览工具栏、发布通过 Publish 控件完成 [v0]。官方文档未使用「artifact」作为核心定义词，其交付物单位是整站应用而非单次文件编辑。
- 结论：v0 与 Claude/Canvas 不在同一粒度上比较——它没有「每行代码是否成 artifact」的判断问题，只有「整应用是否发布」的问题。

### 3.5 未纳入的产品与原因

- **Devin 云端 agent 本体**：官方文档检索到的高频「artifact」字样多指 JFrog Artifactory / Azure Artifacts 等制品仓库集成，并非「会话交付物」定义 [devin-artifacts-registry]；云端会话文件分享另有 live artifact shares 的发布说明，但未找到与 Claude 同粒度的定义页，故只在 §3.3 以 Devin Desktop 的 diff 语言代为说明，不单独归类。
- **Windsurf 编辑器本体**：官方文档域名已并入 Devin Docs，未检出独立的 artifact 定义页；不编造其概念体系。

## 4. 综合：共同定义与五条轴

### 4.1 共同定义（归纳，非任何一家的官方原话）

> Artifact = 为用户生成的重要、自包含、可独立成立、会被编辑迭代或在会话外复用的交付内容，以专用窗口/页面/可分享 URL 的形态存在，可直接编辑并导出；普通聊天回复、短解释、一次性问答、以及工作区里的例行代码编辑（diffs/changes）不属于 artifact。

该归纳由以下官方判据支撑：Claude 的四条判据 [claude-help]、ChatGPT 的「超 10 行 / 写作代码场景」门槛与反过度触发 [openai-help][openai-blog]、Replit 的「可 publish 的独立输出 vs 不可单独 publish 的文件」二分 [replit]、Lovable 的「生成文件放在 Files 标签、不在应用代码里」分界 [lovable]。

### 4.2 五条轴对照

| 轴               | 主流做法（官方依据）                                                                                          | 反面（Kith 现状若全量收集则落入）                |
| ---------------- | ------------------------------------------------------------------------------------------------------------- | ------------------------------------------------ |
| (a) 谁决定       | 模型按判据判断为主，用户可显式要求覆盖 [claude-help][openai-blog][openai-help]                                | 系统按「是否有文件变化」被动收集                 |
| (b) 触发条件     | 实质内容（Claude 约 15 行以上、ChatGPT 约 10 行以上或写作/代码修订场景）或显式请求 [claude-help][openai-help] | 任意 edit/write、任意 shell diff、消息里任意链接 |
| (c) 类型/范围    | 文档、代码、单页网站/应用、图表、仪表盘、幻灯片、设计等可交付物 [claude-help][openai-help][replit]            | 任意扩展名的文件、任意工作区变更、任意链接       |
| (d) 例行编辑归属 | 归 diffs/changes/review 流 [cursor-review][devin-quick]；文件只是支撑 assets [replit]                         | 例行编辑被提升为 artifacts                       |
| (e) 生命周期     | 专用窗口、版本、分享链接、导出格式 [claude-help][openai-help][replit]                                         | 工作区镜像、链接清单                             |

### 4.3 一条容易误读的官方细节

- Claude Academy 的「Not everything Claude makes beside the chat is an artifact」说明：**出现在侧边面板 ≠ artifact**；下载文件、导出到外部工具的文件是第三类对象 [claude-academy]。对 Kith 而言，工具写出的文件可能属于「下载型文件」或「changes」，不应自动升级为 artifact。

## 5. 对 Kith 的启示

Kith 当前收集三类来源：(1) edit/write 写过/改过的文件；(2) shell/插件造成的工作区变更（git status / 目录遍历 diff）；(3) 助手消息里的链接。按上述官方定义逐项对照：

### 5.1 哪三类不合「artifact」格

1. **(1) 每次 edit/write 的文件 — 大部分不合格。** 例行改代码在 Cursor/Devin 官方语言里是 diffs（可接受/拒绝/审查的变更），不是 artifacts [cursor-review][devin-quick]；在 Replit 里代码文件只是支撑 assets、不能单独 publish [replit]。只有当文件本身是「用户要拿走的交付物」（报告、文档、单文件应用、图表等）且满足重要/自包含/可复用时，才够格。把每次编辑都收集，等于把 changes 流误存成 artifacts 流。
2. **(2) shell/插件的 workspace diff — 基本不合格，且风险最高。** 官方各家都没有「文件系统变了就成 artifact」的规则；Claude 的 artifact 判据看的是内容是否自包含、是否会被复用/回引 [claude-help]，与变更来源（工具、shell、插件）无关。全量 diff 收集还会吞入构建产物、临时文件、格式化副产物，与「重要且自包含」直接冲突。
3. **(3) 助手消息里的任意链接 — 不合格。** 两家的判据都不按「消息里出现过链接」收集；artifact 的成立条件是内容本身够格并被放进专用窗口/页面 [claude-help][openai-help]。消息里的引用链接、文档链接、外部资源链接没有大小、自包含性与可编辑性，纳入收集只会制造噪音清单。Lovable 对外部文件链接的处理是「卡片 + 在工具自己的查看器里打开」，仍以文件本身为对象而非链接字符串 [lovable-links]。

### 5.2 市场暗示的收窄规则

1. **先加规模门槛，再谈类型。** 直接采用两家已公开的数量级：约 10–15 行以上才考虑（ChatGPT 约 10 行 [openai-help]；Claude 通常 15 行以上 [claude-help]）。低于门槛的短回复、短代码片段、单点解释默认留在对话里。
2. **以「用户意图的交付物」为核心判据，而不是工具来源。** 可操作化为 Claude 四问：是否重要且自包含（通常 15 行以上）、是否大概率会被会话外编辑/迭代/复用、是否无需会话上下文即可独立成立、是否大概率会被回引 [claude-help]。四问皆否的产出不升级为 artifact。
3. **把例行代码编辑移入 changes/diffs 概念域。** 与 Cursor 的 diff view / reject 流程 [cursor-review] 和 Devin 的 unified diff 审查 [devin-quick] 对齐：edit/write 与 shell/plugin 的变更先进入「变更」视图供审查，只有被用户挑出或满足交付物判据的，才另行提升为 artifact（呼应 Replit 的 assets 与 publishable outputs 二分 [replit]）。
4. **触发以模型/用户显式意图为主，系统启发式只兜底。** OpenAI 训练模型判断何时打开 canvas、并允许用户用「use canvas」强制触发 [openai-blog][openai-help]；Claude 同样以模型套判据、用户可点名要求 [claude-help]。Kith 若做自动判定，应复刻这条路径（模型输出显式 artifact 意图或用户点名），不要用文件系统副作用反推意图。
5. **负面清单要保守，只排除「明显不是交付物」的东西。** OpenAI 公开的排除逻辑是「一般 Q&A 不打开、代码方向少触发」[openai-blog]。可直接落地的排除项：短回答与解释、链接字符串本身、构建/临时产物、大范围机械 diff。不要把「短代码片段永不入选」之类的推断写成硬规则——官方只给了行数门槛与场景判断 [claude-help][openai-help]。
6. **artifact 的生命周期应是「可编辑对象 + 导出」，而非路径留痕。** Claude/ChatGPT 都提供就地编辑、版本回滚与按格式导出 [claude-help][openai-help]；Lovable 的生成文件可预览/下载、修改后另存新版本便于对比 [lovable]。若 Kith 的 artifacts 只能列路径或链接，先按「changes 清单」命名，不要冒用 artifact 一词。

### 5.3 一句可直接写入规格的判据（建议稿，非官方原话）

> 一个产出成为 artifact，当且仅当：它是 AI 为用户生成的实质内容（通常超过约 10–15 行或等价体量）、可脱离对话上下文独立阅读或使用、用户可能在会话外编辑/复用/回引，并且不是例行代码变更或消息中的链接。例行编辑与工作区 diff 进入 changes/diffs 视图；链接不收集。

## 6. 一手来源不可用或受限之处（明确记录）

1. **OpenAI 帮助中心的 canvas 长文**：目标 URL `https://help.openai.com/en/articles/9930697-what-is-the-canvas-feature-in-chatgpt-and-how-do-i-use-it` 经测试多次返回 HTTP 404，但该页正文可经 OpenAI 官方搜索结果与镜像语言版本交叉检出（超 10 行自动打开、快捷键、导出格式等原文片段均来自 help.openai.com 官方域名）[openai-help]。凡引该页处，均以官方域名检出的原文为准；若该页改版或下线，需复核。
2. **ChatGPT 现行形态**：官方 Release Notes 称 GPT‑5.5 Instant/Thinking 已不再提供 canvas，功能迁入聊天内的 writing/code blocks [openai-release]。本文 §1 的 canvas 定义仍是 OpenAI 对该概念最完整的官方定义，但不能断言为 2026-12 当下的默认形态；第三方博客关于 Sites / blocks 演进的说法未采信为依据。
3. **Claude 官方定义页版本漂移**：帮助中心同题页面在检索中出现新版（17153992）与旧版（9487310）两种编号，类型清单也随版本增删（React 组件、SVG、模板体系等）。本文同时标注两版；「超过 15 行」四判据在两版中一致 [claude-help][claude-help-legacy]。
4. **Devin 云端 agent 与 Windsurf 编辑器本体**：未找到官方「artifact」定义页（Devin 的高频命中是制品仓库集成）[devin-artifacts-registry]，故未对其云端会话交付物下结论；仅采用 Devin Desktop 官方 Quick Review 的 diff 语言 [devin-quick]。
5. **系统提示词式细节**（如 ChatGPT canvas 内部 `create_textdoc` 工具的逐条 do/don't 清单）：仅检出社区论坛转述，无 OpenAI 官方页面可引，**未纳入本文结论**；本文只用官方博客与帮助中心已公开的触发/不触发表述。
6. **Cursor「artifact」概念**：官方文档未检出把 Agent 编辑命名为 artifact 的页面，结论限于「官方语言是 diff/review」这一可核查观察 [cursor-review]，不推断其内部实现术语。

## 参考来源

- [claude-help] Claude Help Center, _What are artifacts and how do I use them?_（新版，四判据与「超过 15 行」）：https://support.claude.com/en/articles/17153992-what-are-artifacts-and-how-do-i-use-them
- [claude-help-legacy] Claude Help Center, _What are artifacts and how do I use them?_（旧版编号，含 React/SVG 等类型清单）：https://support.claude.com/en/articles/9487310-what-are-artifacts
- [claude-academy] Claude Academy, _Collaborate with your team in Claude artifacts_（「Not everything … is an artifact」与下载文件三分）：https://academy.claude.com/tutorials/collaborate-with-your-team-in-claude-artifacts
- [anthropic-35] Anthropic, _Introducing Claude 3.5 Sonnet_（2024-06-21，Artifacts 首发表述）：https://www.anthropic.com/news/claude-3-5-sonnet
- [anthropic-ga] Anthropic, _Artifacts are now generally available_（2024-08-27）：https://www.anthropic.com/index/artifacts
- [openai-help] OpenAI Help Center, _What is the canvas feature in ChatGPT and how do I use it?_（超 10 行自动打开、使用 canvas 强制、快捷键与导出格式）：https://help.openai.com/en/articles/9930697-what-is-the-canvas-feature-in-chatgpt-and-how-do-i-use-it
- [openai-blog] OpenAI, _Introducing canvas_（2024-10-03，模型触发训练、反过度触发、83%/94%）：https://openai.com/blog/introducing-canvas
- [openai-release] OpenAI Help Center, _Model Release Notes_（2026-05-28 canvas 迁入 blocks）：https://help.openai.com/en/articles/9624314-model-release-notes
- [replit] Replit Docs, _What's an Artifact?_（publishable outputs vs files/assets 二分）：https://docs.replit.com/features/projects-and-artifacts/artifacts.md
- [lovable] Lovable Docs, _Generate files and analyze data_（生成文件存 Files 标签、不在应用代码里）：https://docs.lovable.dev/features/generate-files
- [lovable-links] Lovable Docs, _Chat with Lovable across your workspace_（外部文件链接的卡片预览方式）：https://docs.lovable.dev/features/chats
- [cursor-review] Cursor Learn, _Reviewing and testing code_（diff view / Agent Review）：https://cursor.com/docs/agent/review
- [devin-quick] Devin Docs, _Quick Review_（unified diff 审查）：https://docs.devin.ai/desktop/quick-review
- [devin-artifacts-registry] Devin Docs, Artifacts 集成页（制品仓库语境，非交付物定义）：https://docs.devin.ai/enterprise/integrations/artifacts/overview
- [v0] Vercel, _v0 Quickstart_（生成的应用、代码审查、Publish 流程）：https://v0.app/docs/quickstart
