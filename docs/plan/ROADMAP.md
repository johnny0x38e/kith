# Kith 开发路线图

> 状态：进行中（M0、M1、M2 已完成，M3 基本完成；2026-12-09 转向：编程为核心，办公通过可开关的插件兼顾；下一步是 M3.5 单用户化重构）。日期：2026-12-09（Asia/Singapore）。基于 `main` @ `85a011c`。
> 配套文件：任务清单 [`TASKS.md`](TASKS.md)、进度日志 [`PROGRESS.md`](PROGRESS.md)、接手指南 [`../../AGENTS.md`](../../AGENTS.md)。

## 0. 产品目标

> 2026-12-09 Johnny 确认方向已定，不再改变。本节把产品层面的目标集中写在一起；技术决定见 §2，架构细节见 [`docs/architecture.md`](../architecture.md)。

### 0.1 定位

- **以编程为核心，办公通过可开关的插件兼顾。** 编程是核心：读写和修改代码、跑命令、看 diff、审批。办公能力（文档、浏览器和桌面控制、定时任务）也在计划内，但不是核心。
- 办公能力以**可选、非内置**的插件提供，能开启和关闭。关闭的插件不向 LLM 上下文加入任何工具 schema、提示词或 skills，目的是减轻上下文压力。
- **两个工作模式**：编码模式（默认）和办公模式。模式是**共享能力之上的过滤器，不是两套独立的栈**：共享核心（基础工具、MCP server、skills、会话历史和记忆）两种模式都用，每个模式再打开自己的附加项。设计待详细讨论后再动手（architecture §9.5，K-158）。

### 0.2 用户：只有一个

- 只有一个用户，就是 kithd 的 owner（Johnny 本人）。
- 没有多用户、没有 profile、没有 workspace，也没有家庭和团队模式。数据模型是 **owner + 项目 + 会话**，记忆分**全局 / 项目**两层（[`docs/data-model.md`](../data-model.md)）。

### 0.3 三个入口

| 入口             | 用途                                                                                     | 现状                                                        |
| ---------------- | ---------------------------------------------------------------------------------------- | ----------------------------------------------------------- |
| 桌面端（GPUI）   | 在自己电脑上日常使用：聊天、审批、diff、文件树、设置                                     | 已连真实 kithd（M3 基本完成）                               |
| Web（GPUI WASM） | **远程访问自己的 kithd**：kithd 跑在家里或服务器的开发机上，在别处用浏览器接着同一个会话 | 静态托管、Cookie 鉴权已实现；远程的 TLS、口令、设备令牌未做 |
| CLI（`kith`）    | 脚本、终端里的一次性任务（`kith run`）、交互式 `kith chat`、管理 kithd 和插件            | `run`、`chat`、`daemon`、`plugin` 已实现                    |

三者都是 kithd 的客户端，共用同一套协议和会话；工作模式在三个入口都能看到并切换。

### 0.4 目标用户与用例

- **目标用户**：开发者本人，单人使用。先满足 Johnny 自己每天写代码的需要，不面向团队或家庭。
- **编码用例**：
    - 让 agent 读懂一个仓库、修 bug、加功能、重构，改动经审批后落盘；
    - 跑构建、测试、git 等命令，按权限规则和审批控制风险；
    - 长时间任务中途离开，稍后从桌面、Web 或 CLI 接着看；
    - 让 agent 记住项目约定和个人习惯（两层记忆），并读取仓库里的 `AGENTS.md` / `CLAUDE.md`；
    - 用 subagent 并行做只读探索。
- **办公用例（可选，打开办公模式或相应插件后）**：
    - 读写 docx / pdf / xlsx 文档；
    - 控制浏览器或桌面完成重复操作；
    - 定时任务（例如每天整理一份报告）。

### 0.5 非目标

- 多用户、多租户、SaaS。
- Profile（多套配置模板、profile 锁）。
- 家庭（household）和团队（team）模式、角色、升级流程。
- 兼容 ACP。
- 引入 Node / Python 运行时或工具链（PWA 的少量静态 Service Worker JS 是否允许见 Q11）。
- 自研模型、模型微调、向量数据库产品。
- IDE 级功能（完整 LSP、调试器）。
- 原生移动端（先用 Web / PWA 顶上，评估见 K-109）。

### 0.6 各里程碑成功的样子

| 里程碑                          | 成功的样子                                                                                                                                                                          | 状态                 |
| ------------------------------- | ----------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- | -------------------- |
| M0 基础                         | 仓库可构建、可测试，架构和数据模型文档就位                                                                                                                                          | 已完成               |
| M1 Agent 核心                   | 主循环按 L1–L11 工作，工具结果逐条落盘，进程被杀后能恢复出合法历史                                                                                                                  | 已完成               |
| M2 服务与 CLI 端到端            | `kith run` 能完成一次「读 → 改 → 审批 → 完成」的真实修改，断线重连不丢事件                                                                                                          | 已完成               |
| M3 可日用的单机编码版           | Johnny 在自己电脑上用桌面端日常写代码：审批弹窗、diff、文件树可用；「总是允许」重启后仍生效；文件工具有路径边界；API key 能在界面里配置                                             | 基本完成，剩收口补缺 |
| M3.5 单用户化重构               | 代码里不再有 Workspace / User / Profile / Principal；数据模型是 owner + 项目 + 会话，记忆两层；原有功能的测试仍然通过                                                               | 进行中               |
| M4 Web 远程访问、编码能力与插件 | 在别处用浏览器经 TLS 登录自己的 kithd 接着干活；能手动压缩和分叉会话、撤销文件改动、加载 skills；能接 MCP server；能切换编码 / 办公模式，关闭的插件零上下文开销；需要时打开办公插件 | 未开始               |
| M5 加固与扩展                   | 三个平台都有 OS 沙箱约束 agent 的 bash；能产出签名安装包；Wasm 插件可加载                                                                                                           | 未开始               |

---

## 1. 怎么读这份文档

- **已决定**：Johnny 明确拍板过的事项，来源写在后面（文档章节或日期）。
- **建议**：文档里写了推荐，但没有找到 Johnny 明确确认的记录，标「待定」。接手的人不要自行当作已决定。
- 不估工期。`docs/architecture.md` §15 里原来的周数是初稿估计，这里不沿用，待 Johnny 定优先级后再排。

### 1.1 编号对照（避免混淆）

| 编号   | 出处                                       | 内容                                                                                                       |
| ------ | ------------------------------------------ | ---------------------------------------------------------------------------------------------------------- |
| L1–L11 | 本路线图、`docs/research/agent-loop.md` §6 | 主循环的 11 个决策点，Johnny 于 2026-12-07 全部采纳推荐方案（原编号 D1–D11，已在 `K-036` 统一改为 L1–L11） |
| D1–D10 | `docs/data-model.md` §10                   | 数据模型的决定                                                                                             |
| Q1–Q17 | `docs/architecture.md` §16                 | 架构开放问题                                                                                               |
| K-nnn  | `TASKS.md`                                 | 任务编号                                                                                                   |

> `docs/research/agent-loop.md` §6 已通过 `K-036` 改为 L1–L11（保留与旧编号 D1–D11 的对照说明）。

### 1.2 与 `docs/architecture.md` §15 里程碑的对应

原来的 M0–M3 太粗，也没有把主循环加固单独列出来。这里拆成 M0–M5，2026-12-09 转向后又加了 M3.5（拆分方式是建议，待定）：

| 本路线图                             | 对应 architecture §15                              |
| ------------------------------------ | -------------------------------------------------- |
| M0 基础（已完成）                    | M0 的一部分（骨架、provider、数据模型）            |
| M1 Agent 核心                        | M0 的工具、`SessionStore`，加上主循环调研的 L1–L11 |
| M2 服务与 CLI 端到端                 | M0 的 `kithd`、CLI、验收                           |
| M3 可日用的单机编码版                | M1                                                 |
| M3.5 单用户化重构（2026-12-09 新增） | 无（转向产生）                                     |
| M4 Web 远程访问、编码能力与插件      | M2 去掉多用户后的部分，加评审新增的编码能力        |
| M5 加固与扩展                        | M3 去掉 Team 后的部分                              |

## 2. 已决定事项汇总

### 2.0 方向调整：以编程为核心，办公通过可开关的插件兼顾（2026-12-09，Johnny 决定）

- **决定**：Kith 是**以编程为核心**的 agent，单用户；**办公通过可开关的插件兼顾**。不做多用户、多 profile，不做家庭助手和小企业场景。
- **补充（同一天，Johnny 澄清）**：Kith 不是「纯编码」。办公能力（文档、浏览器和桌面控制、定时任务）**仍在计划内，要做**，但**不是核心**；它们**不能做成内置插件**，必须能开启和关闭，关闭的插件不向 LLM 上下文加入工具、提示词或 skills，目的是减轻上下文压力。
- **原因**（按 Johnny 的决定整理）：真正的使用者只有 Johnny 一个人，而 Workspace → User → Profile 让数据模型和每个接口都背着租户和身份（代码里约 80 个源文件涉及这套模型），还牵出角色、锁、模板、household / team 升级、多用户隔离等一串任务。收窄之后，精力可以放在编码体验上：权限规则、路径边界、provider 配置、会话管理、MCP、检查点。
- **数据模型**：删除 Workspace → User → Profile 整套，包括 workspace 类型（personal / household / team）、profile 锁、儿童和家庭模板、按 profile 的工具与模式约束。只保留单一 owner、项目和会话。
- **记忆**：两层，全局和项目，取代 Profile / User / Workspace。
- **插件**：机制保留（进程插件、RPC、hooks）。办公类插件（文档、浏览器和桌面控制、定时任务）仍要做，是**可选、非内置**的插件，排在 M4，依赖插件开关任务 K-158；对应任务 K-085、K-086、K-094、K-095（由 `blocked` 改回 `todo`）。
- **插件开关**：可按全局和按项目开启、关闭；关闭的插件不贡献工具 schema、提示词和 skills；开启尽量不重启 kithd；CLI 和设置页都有入口；可选的按需加载（先只给模型一份简短清单，用到再加载完整定义）一并考虑。→ K-158。
- **工作模式（2026-12-09 提出，设计待详细讨论后再动手）**：两个**工作模式**，**编码模式**（coding）和**办公模式**（office）。**模式是共享能力之上的过滤器，不是两套独立的栈**：一套共享核心能力两种模式都用，包括基础工具（如 read、glob、grep、`ask_user`、`todo`、`web_fetch`，bash 大概率也在内）、MCP server 和 skills；每个模式再打开一组附加项：**编码模式（默认）**加编辑类工具（write / edit，以及以后的 patch）和 diff 相关能力，**办公模式**加办公插件和对应的提示词段，并在合适的地方裁掉编码专用的附加内容。MCP server 和 skills 有自己的开关（全局或按项目），模式可以给默认值，但不绑定模式，两种模式都能加载，切换时保持。用户可在模式之上**单独开关**某个插件。模式**按会话**选择，项目可设**默认工作模式**；**会话内切换模式保留会话的历史和共享状态**，只改变从那以后发给模型的工具 schema 和提示词段。桌面端、Web 端和 CLI 都能看到并切换模式（CLI 用 `--work-mode coding|office` 之类的参数，因为 `--mode` 已是权限模式）。代码层面叫 `WorkMode`，与权限模式 `PermissionMode` 区分命名。详见 architecture §9.5。→ K-158。
- **Web 客户端**：保留，用途是远程访问自己的 kithd。Web 鉴权保留，改为单 owner。
- **被取代的旧决定**：data-model D1–D5、D9、D10 作废（D6 定时任务无头模式，定时任务插件回来时沿用）；Q6、Q9 作废；Q10 修订（见 §5.1，建议待确认）；architecture §1 的目标、§7.5、§11–§13 和 M4 / M5 里的多用户、household、Team、Restricted 内容。
- **不受影响**：L1–L11、Q1–Q5、Q7、Q8、Q11–Q17 等；已完成的任务保持 `done`，其中涉及旧模型的代码由 M3.5（K-120–K-131）移除。多用户、household、Team 相关的未完成任务已在 `TASKS.md` 标为 `canceled`（K-080–K-083、K-100–K-104）。
- 本次只改文档，没有动代码。

### 2.1 产品与架构（`docs/architecture.md`、`docs/data-model.md`）

- 纯 Rust + GPUI Kit；`kithd` + `kith`；桌面端和 Web(WASM)；core 自己写，不用 ACP。
- 传输：HTTP/JSON（命令）+ SSE（事件），WebSocket 需要时再加（Q4 已决定，2026-12-08）。
- 数据模型：单一 owner → 项目 → 会话；记忆全局 + 项目两层（2026-12-09 起，取代 Workspace → User → Profile 与三层记忆，见 §2.0）。
- 首批 provider：Anthropic + OpenAI-compatible + DeepSeek（Q2 已决定），三者均已实现。
- i18n：首批 zh-CN + en，Fluent（`kith-i18n`），桌面端 gpui-kit 组件字符串另挂 rust-i18n（Q17 已决定）。桌面界面文案已接入，默认 zh-CN，`KITH_LOCALE=en` 切英文。
- 项目名 Kith（2026-12-07，Johnny 接受已知的重名情况）。
- GPUI（Q3，2026-12-08）：做 `K-051` spike。`gpui-kit` 已从 `=0.12.0` 升到 `=0.13.0` 并精确锁定。界面抽到 `kith-ui`，桌面和浏览器共用同一份（`K-052`）。
- 记忆写入（Q10，2026-12-08）：默认 `pending_review`。2026-12-09 修订（建议，待确认）：只有全局、项目两层，都默认待审，owner 可打开 `memory.auto_adopt`。
- 项目指令文件（Q12，2026-12-08）：不引入 `KITH.md`。只读 `AGENTS.md` 和 `CLAUDE.md`。
- 桌面端平台（2026-12-08）：M3 覆盖 macOS、Linux 和 Windows。
- 内置终端（`K-061`，2026-12-09）：采用完整交互式 PTY 方案——`kithd` 用 `portable-pty` + WebSocket（按 Q4 在需要时引入），`kith-ui` 用 `libghostty-vt` 做 VT 仿真（外包薄 trait 以解耦底层库）并用 GPUI 渲染；用户交互终端与 Agent 的 `bash` 工具分离（`bash` 另补 `ItemDelta::ToolOutput` 实时输出）。无下游任务依赖，往后放，不阻塞 M3 收口。
- 仓库 `johnny0x38e/kith`，私有；`main` 保持线性历史；代码和文档在 bot 电脑、Johnny 的 Mac 和 GitHub 三边保持一致。

### 2.2 主循环 L1–L11（2026-12-07 全部采纳，详见 `docs/research/agent-loop.md` §6）

| 编号 | 决定                                                                                                                                                                                                             |
| ---- | ---------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| L1   | 保持单函数 loop，step 之间抽成固定顺序的 `between_steps()`：取 steer → 检查预算和步数 → 检查压缩 → `PreStep` hooks                                                                                               |
| L2   | 只读工具并发、其他工具独占：`ToolSpec.read_only` 且 `assess` 为 R0 才并发；审批串行、按模型顺序；结果按模型顺序提交；`task` 按读锁处理，上限 4 个。流式中途就开跑的做法先不做                                    |
| L3   | 普通拒绝（无理由）结束 turn，新增 `StopReason::Denied`；带理由的拒绝作为 tool_result 返回，继续循环。规则 deny 和分类器 block 仍按错误返回                                                                       |
| L4   | Steering 三种形态：`Interrupt`、`Steer`（同一 turn 内注入，一次注入全部）、`SendMessage`（忙时排队，一条一个 turn）；「立即发送」= 先 interrupt 再 steer；两个队列落 SQLite                                      |
| L5   | 事件引入 item 生命周期（start / delta / done），每条消息和工具调用有自己的 id；持久事件落库，delta 只广播不落库                                                                                                  |
| L6   | 两层重试：最多 5 次，1s 起 ×2，单次封顶 30s，±20% 抖动；`Retry-After` 优先，最多认 5 分钟；只重试 429、5xx、529、传输错误、DeepSeek `insufficient_system_resource`；工具一旦开始执行，该 step 不再重放           |
| L7   | 主会话 `max_steps` 提到 200；到上限后禁用工具，让模型写总结；加 token / 费用预算（含 subagent）；`MaxTokens` 带 tool call 时全部判失败不执行，不带时用新增的 `StopReason::MaxTokens`                             |
| L8   | 压缩用 provider 返回的真实 usage，工具结果追加后也检查一次；窗口未知按 64k；加绝对上限 `compact_cap_tokens`（默认不设）；压缩请求本身溢出时从最旧条目开始删后重试；后台预先做摘要留到 M4                         |
| L9   | 每个工具结果完成就落一条 entry，发给模型时按 tool_use 顺序合并；加载时补齐没有结果的 tool_use（"interrupted"）；kithd 启动时把运行中的 turn 标成 `Interrupted`                                                   |
| L10  | Subagent 深度保持 1，同一 step 的多个 `task` 可并发（上限 4）；返回结构化结果（最终文字、`child_session_id`、steps、tokens、`stop_reason`）；子会话有自己的 token 和墙钟预算；被截断时先拿总结；`resume` 留到 M4 |
| L11  | `ContentBlock::Thinking` 增加 `origin { provider, model }` 和可选的 `signature` / `encrypted`；只对同一模型回放，换模型就丢；压缩摘要不写 thinking                                                               |

### 2.3 需要回看的既有决定（调研 §7，同样已采纳）

1. 把 `entries.seq`（状态）和事件序号（SSE `Last-Event-ID`）拆成两个序号。→ `K-022`
2. hooks 维持「只能收紧」，另外允许改写工具参数（`updatedInput`），改写后重新 `assess` 和 `evaluate`，deny 照样优先；新增 `Stop` 和 `PostToolBatch` 两个 hook 事件。→ `K-024`、`K-025`
3. 重试从「只在 provider 层」改为两层，更新 architecture §4.1。→ `K-036`
4. max_steps 50 → 200。→ 已随 `K-012` 完成，文档更新在 `K-036`

### 2.4 测试方针（Johnny 2026-12-07：最终看实际效果）

1. `FakeProvider`（已有）离线回放，覆盖循环的各个分支，不需要 API key。
2. 小型真实任务评测（eval）：在 DeepSeek 上跑一小组任务，记录成功率、步数、token 用量。**需要 DeepSeek API key，Johnny 还没有提供。**
3. 开发时可录制真实流量做成回放样本（key 要过滤掉），CI 里只回放；退避测试用可控时钟，不真的 sleep。

## 3. 当前代码状态（M3 基本完成，M4 的 Web 基础已完成）

| 方面                      | 状态                                                                                                                                                                                                                                                                                                                                                                                                                                                                                            |
| ------------------------- | ----------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| 主循环 `kith_core::agent` | M1（L1–L11）已全部实现并通过离线测试与 DeepSeek 实测：固定顺序 `between_steps()`、只读 R0 工具与 `task` 并发（上限 4）、拒绝语义（`StopReason::Denied`）、item 生命周期事件、steering/follow-up 队列、hooks（含 `PreToolUse` 参数改写与重评估、`Stop`、`PostToolBatch`）、两层重试、200 步与 token/费用/墙钟上限及无工具总结、真实 usage 与 mid-turn 压缩、thinking 按 `(provider, model)` 回放。缺口：`SessionStart` / `SessionEnd` 从未触发（K-152）、手动压缩与分叉在 HTTP 上不可用（K-139） |
| Provider                  | OpenAI-compatible、DeepSeek（含真实抓取的 SSE 样本）、Anthropic Messages（含流式、工具调用与 `thinking` 签名 / `redacted_thinking` 回放）已实现；`ProvidersConfig`/`ProviderRegistry` 支持 `$KITH_HOME/providers.toml` 或环境变量自动发现；`FakeProvider`、`CassetteProvider` 与 `eval_deepseek` 基线可用。缺口：API key 只能走环境变量、设置页没有 key 配置（K-134）；Anthropic 没有 prompt caching（K-146）                                                                                   |
| 工具                      | read / write / edit / glob / grep / bash / `web_fetch` / `todo` / `ask_user` 全部可用；bash 用 `tree-sitter-bash` 拆解子命令后评估；支持 `.gitignore`、read-before-write 校验与超长输出落临时文件。缺口：文件工具没有路径边界、`read` 对任意路径都是 R0（K-133）；bash 写死 `sh -c`，Windows 不可用（K-137）；`web_fetch` 无 SSRF 防护（K-142）                                                                                                                                                 |
| 权限                      | 权限引擎、模式（Plan / Manual / AcceptEdits / DontAsk）与审批已实现；Auto 模式没有分类器，实际退化（K-088、K-138）；kithd 创建会话时规则为空，「总是允许」不落库（K-132）                                                                                                                                                                                                                                                                                                                       |
| 存储                      | SQLite `SessionStore`（专用写线程 `StoreHandle`、逐条工具落盘、未配对修复、`list_sessions`）、事件序号与 `session_events`、`session_queue`、`StoreToolAudit` 均已实现并有集成测试。**数据模型仍是 Workspace → User → Profile，2026-12-09 决定移除（M3.5）。** `record_usage` 没有调用方（K-136）；会话没有标题（K-135）                                                                                                                                                                         |
| `kithd`                   | 完整 HTTP/JSON + SSE 服务：`SessionManager`、`EventHub`、`SessionApprover`、会话 REST、SSE 断线续传、审批 / 中断 / steer、loopback 守卫、`~/.kith/token`（0600）、`Host`/`Origin`/`Content-Type` 安全中间件、Cookie 会话与 CORS 白名单、插件路由、Web 静态托管、PID 文件与优雅退出、重启对账与恢复。请求里仍带 profile（K-124 去掉）                                                                                                                                                            |
| `kith-client`             | 共享 `SseDecoder`（wasm 可编）、原生 `HttpSseTransport`、浏览器 `FetchSse`（K-075）                                                                                                                                                                                                                                                                                                                                                                                                             |
| `kith` CLI                | `run`、`chat`、`daemon start/stop/status`、`plugin *` 已实现并通过离线 CI 与 DeepSeek 真机端到端验收；仍有 `--profile`（K-125 去掉）                                                                                                                                                                                                                                                                                                                                                            |
| 桌面端                    | 连本地 kithd：真实会话、流式聊天、Markdown、审批弹窗、diff、文件树、命令面板、设置页、活动抽屉；文案走 Fluent，默认 zh-CN。缺口：交互式终端（K-061）、待审记忆确认界面（K-093）、提问界面（K-119）                                                                                                                                                                                                                                                                                              |
| Web 端                    | GPUI WASM 入口（`kith-web`）、同源静态托管、Cookie 会话与 CORS 白名单已实现（K-074–K-077）；release WASM 约 29 MiB。缺口：口令登录（K-079）、TLS 与设备令牌（K-145）、包体积（K-148）、无障碍与输入法验证（K-117、K-118）、PWA（K-078）                                                                                                                                                                                                                                                         |
| 插件                      | `kith-plugin-api` 契约、Builtin 与 Process runtime、`kith plugin *`、hooks 接入主循环、内置记忆插件已实现。缺口：目录监听热插拔（K-084）、MCP 适配器（K-087）、能力授权仍是自动授予全部声明（K-149）；办公类插件是可选、非内置的插件（K-158 开关）                                                                                                                                                                                                                                              |
| 记忆                      | 内置记忆插件（三层，默认 `pending_review`，FTS5 trigram，`MEMORY.md` 写穿）已实现；改为全局 / 项目两层见 K-127，待审记忆的确认界面见 K-093                                                                                                                                                                                                                                                                                                                                                      |
| CI                        | 本地 `just ci` 与 GitHub Actions（`.github/workflows/ci.yml`，Ubuntu）已就绪；macOS 与 Windows 矩阵见 K-137                                                                                                                                                                                                                                                                                                                                                                                     |

## 4. 里程碑

### M0 基础（已完成）

- **目标**：把架构、数据模型和主循环的底子打好，仓库可构建、可测试。
- **范围**：Cargo workspace 骨架和架构文档；固定工具链；OpenAI-compatible 与 DeepSeek provider；数据模型（schema、仓库层、集成测试、`personal` 工作区）；`ToolAudit`；`kith-i18n` crate；桌面端 UI 原型；改名为 Kith；Justfile 与 Zed 任务；主循环调研；批次 1（重试、步数与预算、`FakeProvider`）。
- **完成标准**：`just ci` 通过；`main` 在三边一致。已达成（`9a03268`）。
- **任务**：`K-001`–`K-013`，全部 `done`。

### M1 Agent 核心（已完成）

- **目标**：主循环达到 L1–L11 的设计，并跑在真实存储上，工具齐全。
- **范围**：
    - 批次 2：工具并发（L2）、`SessionStore` 的 SQLite 实现、逐条持久化和中断补齐（L9）、Store 版审计。
    - 批次 3：`between_steps()`（L1）、拒绝语义（L3）、item 事件和拆分 seq（L5）、steering（L4）、hooks 接入（含参数改写、`Stop`、`PostToolBatch`）。
    - 其余：压缩改用真实 usage（L8）、subagent 并发和结构化返回（L10）、thinking 只回放给同一模型（L11）、glob / grep / read-before-write / 输出截断。
    - 测试与文档：录制回放、真实 DeepSeek SSE 样本、评测基线、更新 architecture 文档。
- **完成标准**：
    - L1–L11 都有离线测试（`FakeProvider`）覆盖；
    - `just ci` 通过；
    - 工具结果逐条落盘，进程被杀后恢复出来的历史合法；
    - 评测在 DeepSeek 上跑出基线数据（`eval_deepseek`，`deepseek-flash` 5/5 通过，见 `PROGRESS.md`）。
- **任务**：`K-014`–`K-036`，全部 `done`。

**实施顺序（Johnny 2026-12-07 定的大顺序：重试和截断 → 工具并发和持久化 → steering 和 hooks）**

| 批次   | 内容                                                                                                              | 任务            | 状态                                     |
| ------ | ----------------------------------------------------------------------------------------------------------------- | --------------- | ---------------------------------------- |
| 批次 1 | L6 重试、L7 步数与预算、`MaxTokens` 修复、`FakeProvider`                                                          | `K-011`–`K-013` | **已完成**，`738a616`（PR #1，快进合并） |
| 批次 2 | L2 工具并发，L9 逐条持久化与 interrupted 补齐（依赖 `SessionStore`）                                              | `K-014`–`K-018` | **已完成**，`f4e9a21`–`6e185c3`          |
| 批次 3 | L4 steering，hooks（改写参数并重新检查、`Stop`、`PostToolBatch`），拆分 `entries.seq` 与 SSE seq，以及 L1、L3、L5 | `K-019`–`K-025` | **已完成**，`d6b2629`–`993fd26`          |
| 其余   | L8 压缩、L10 subagent、L11 thinking、工具实现、录制回放、真实样本、评测基线与文档同步                             | `K-026`–`K-036` | **已完成**，`75c289e`–`b2f7028`          |

### M2 服务与 CLI 端到端（已完成）

- **目标**：`kithd` 真正能跑会话，`kith` 能从命令行完整用一遍。
- **范围**：会话管理、REST 路由、SSE 与断线续传、审批 / 中断 / steer 接口、loopback + token 鉴权、provider 配置、HTTP+SSE 客户端、`kith run`、`kith daemon`、Anthropic provider、重启后恢复会话、GitHub Actions CI。
- **完成标准**（沿用 architecture §15 的 M0 验收，已全部达成）：
    - `kith run "把 README 里的拼写错误改掉"` 完整走通：读 → 改 → 审批 → 完成（离线 CI 与 DeepSeek 真机均已验收通过）；
    - 断线重连事件不丢（`client_http_sse.rs` 多步 turn 两次中途断连重连测试通过）；
    - 有一个用 `FakeProvider` 的端到端测试（`crates/kith/tests/e2e_typo_fix.rs`），在 CI 里跑。
- **任务**：`K-037`–`K-050`，全部 `done`。
- **已确认**：本机监听方式采用 Q5 推荐方案（2026-12-08）：M2 先用 loopback TCP + `~/.kith/token`，M3 再加 UDS；GitHub Actions CI（`K-050`）已确认添加。

### M3 可日用的单机编码版（基本完成，剩收口补缺）

- **目标**：Johnny 自己在自己的电脑上日常用 Kith 写代码。
- **范围**：
    - 桌面端：抽出 `kith-ui`、先做 GPUI 性能与输入法 spike（Q3）、接入 `kith-i18n`、连真实 kithd、审批弹窗、会话列表和 Markdown、设置页、命令面板；
    - 桌面面板：文件树面板（K-059）、diff 视图（K-060）、内置终端（K-061）；
    - 工具与模式：bash 命令分析、`web_fetch` / `todo` / `ask_user`、Plan / AcceptEdits 模式；
    - 插件：记忆插件（FTS5）、Process runtime 初版、`kith plugin *`；
    - 其他：`kith chat`、UDS、用户级服务托管（launchd / systemd --user / Windows）、项目指令文件（只读 `AGENTS.md`、`CLAUDE.md`，Q12 已决定）；
    - **收口补缺（2026-12-09 评审后新增）**：权限规则持久化（K-132，P0）、文件工具路径边界（K-133，P0）、provider 与 API key 配置（K-134，P0）、会话标题与归档（K-135）、用量与费用（K-136）、Windows 上的 bash 与跨平台 CI（K-137）、Auto 模式降级标注（K-138）、待审记忆的确认界面（K-093）。
- **完成标准**：桌面端能连 kithd 完成一次带审批的对话，会话可恢复；记忆插件能记住并检索；中文和英文界面都不出现占位文案；三个 P0（K-132、K-133、K-134）完成；`just ci` 通过。
- **任务**：`K-051`–`K-073`、`K-112`–`K-116`（已完成 26 个，`K-061`、`K-070` 待办）、`K-093`、`K-132`–`K-138`。
- **已确认**（2026-12-08）：做 GPUI spike；`gpui-kit` 已精确锁定 `=0.13.0`；界面抽到 `kith-ui`，桌面和浏览器共用；记忆默认待审；不引入 `KITH.md`；桌面端包含 Windows。

### M3.5 单用户化重构（2026-12-09 转向，新增）

- **目标**：把 Workspace → User → Profile 从代码里拆掉，换成 owner + 项目 + 会话和两层记忆。只改代码和迁移，不改产品能力。
- **范围**：按层拆成 13 个任务：单用户 schema 草案（K-120）、仓库层与目录布局（K-121）、协议类型（K-122）、core 与审计（K-123）、kithd 路由与鉴权（K-124）、CLI 与 client（K-125）、UI（K-126）、记忆两层（K-127）、项目模型（K-128）、i18n 清理（K-129）、owner 配置（K-130）、收尾回归（K-131）、联合切换单用户迁移（K-159）。
- **完成标准**：`crates/` 下不再出现 `Principal`、`workspace_id`、`profile_id`、`WorkspaceKind` 等旧模型标识；`just ci` 通过；原有会话、审批、SSE、Web 登录的测试仍然通过。
- **约束**：`0001_init.sql` 未发布，原地重写（D8）；旧开发库直接删除，不写数据迁移。建议在 M3 收口补缺和 M4 之前先做，免得新代码继续依赖旧模型。
- **任务**：`K-120`–`K-131`、`K-159`。K-120 先交付 schema 草案和测试；K-121–K-124 完成后，K-159 在同一提交中删除旧 `0001_init.sql`、将草案改名为 `0001_init.sql` 并更新 `MIGRATIONS`。

### M4 Web 远程访问、编码能力与插件

- **目标**：Web 端可以远程访问自己的 kithd；补齐编码 agent 的日常能力；插件能热插拔并能接 MCP。
- **范围**：
    - Web：浏览器 spike、WASM 传输、静态托管、Cookie 鉴权已完成；后续 PWA（Q11 推荐允许少量静态 JS，待定）、owner 口令登录、TLS 与设备令牌、无障碍、输入法验证、提问界面；
    - 插件：热插拔（目录监听、崩溃自动重启）、MCP 适配器（Q1 推荐，待定）、插件开关（按全局和按项目开启关闭，关闭零上下文开销，K-158）；
    - 办公插件（可选、非内置，不是核心）：文档插件 K-085、定时任务插件 K-086、浏览器控制 K-094、桌面控制 K-095，都依赖 K-158；
    - Auto 模式：分类器用独立便宜模型（Q8 推荐，待定；R3 永不自动放行）、可选注入探针；
    - 其他：subagent 返回检查与 `resume`、后台预先摘要、Gemini provider；
    - 编码能力（2026-12-09 评审后新增）：手动压缩与分叉、文件改动检查点与撤销、skills / 自定义 subagent / 斜杠命令、`web_fetch` SSRF 防护、密钥脱敏、日志与 `kith doctor`、Anthropic prompt caching。
- **完成标准**：浏览器里能完成一次对话；远程访问有 TLS 和可撤销的设备令牌；热替换插件不影响进行中的 turn；MCP server 能当插件用；关闭的插件不向 LLM 上下文加入任何工具、提示词或 skills；Auto 模式有可用的分类器。
- **任务**：`K-074`–`K-079`、`K-084`–`K-092`、`K-094`、`K-095`、`K-117`–`K-119`、`K-139`–`K-146`、`K-158`（其中 `K-158` 是插件开关，`K-085`、`K-086`、`K-094`、`K-095` 是可选的办公插件）。
- **变化**：原 M4 里的多用户登录、角色、household 升级、audit_log 界面、Restricted 地板规则（K-080–K-083）已取消；文档插件、定时任务插件（K-085、K-086）是可选、非内置的办公插件，已改回 `todo`；待审记忆确认界面（K-093）移入 M3。

### M5 加固与扩展

- **目标**：能放心开放更强的能力，并准备分发。
- **范围**：`Wasm` runtime、OS 沙箱（macOS / Linux / Windows，现在用来约束 agent 的 bash）、数据库加密评估（Q16）、打包签名与自动更新、几项评估（流式中途执行工具、subagent 嵌套、原生移动端）。
- **完成标准**：沙箱在三个平台各有可用实现并有测试；能产出已签名的安装包。
- **任务**：`K-096`–`K-099`、`K-105`–`K-109`。
- **变化**：浏览器 / 桌面控制插件（K-094、K-095）是可选、非内置的办公插件，已改回 `todo` 并移入 M4；沙箱后向非 Admin 开放 shell、Team 登录、审计导出、每用户隔离、household → team 升级（K-100–K-104）已取消。

### 暂缓（不属于任何里程碑）

- **L12 死循环防护**：工具层（重复调用、同一错误反复出现）和思考层（thinking 阶段兜圈子：思考预算、流式重复检测、中止后降低思考力度重试）。Johnny 于 2026-12-07 说「先不管」，暂缓，不写进主循环决策。遇到真实问题时再拿出来。→ `K-110`、`K-111`（状态 `blocked`，原因是暂缓）
- **评审里优先级 P2 的补缺**（2026-12-09）：会话导出 K-147、Web 包体积 K-148、插件能力授权 K-149、图片附件 K-150、数据库备份 K-151、用户可配置 hooks K-152、本地模型预设 K-153、完成通知 K-154、数据保留 K-155、MCP 远程与 OAuth K-156、内部安装包 K-157。P0 / P1 做完后再排。

### 已取消（2026-12-09 转向）

多用户、profile、household、team 相关且未完成的任务：K-080（角色与规则在 handler 里强制）、K-081（personal → household 升级）、K-082（audit_log 界面）、K-083（Restricted 地板规则）、K-100（沙箱后向非 Admin 开放 shell）、K-101（Team 登录）、K-102（审计导出）、K-103（每用户执行隔离）、K-104（household → team 升级）。共 9 个，状态 `canceled`，编号保留。

## 5. 待定事项与开放问题

### 5.1 需要 Johnny 拍板

2026-12-09 转向后，原来的 6 条（里程碑拆法、CI、DeepSeek key、评测代码位置、M2 与 M3 先后等）都已解决。现在的问题如下，除第 6 条外都是按新方向补出的建议，动手前需要确认。

| #   | 问题                                                                                            | 当前建议                                                      |
| --- | ----------------------------------------------------------------------------------------------- | ------------------------------------------------------------- |
| 1   | 记忆确认策略（Q10 修订）：两层都默认待审，owner 可在配置里打开 `memory.auto_adopt` 直接生效     | 如此；待确认                                                  |
| 2   | owner 配置以 `config.toml` 文件为准，取代原来「库为准、磁盘镜像」的 profile 配置（原 D4）       | 文件为准；待确认                                              |
| 3   | 项目怎么登记：按 Git 根还是按工作目录；子目录和 worktree 是否归同一个项目（K-128）              | 按 Git 根（没有 Git 时用工作目录），worktree 归主仓库；待确认 |
| 4   | 记忆镜像 `MEMORY.md` 放在 `KITH_HOME/projects/<id>/memory/` 而不是代码仓库里                    | 放 `KITH_HOME`，不污染仓库；待确认                            |
| 5   | 权限规则的作用域是 global / project / session，「总是允许」默认选哪一层（K-132）                | 默认「本项目」；待确认                                        |
| 6   | Q13 许可证与可见性：仓库里不放 `LICENSE` 文件，等你决定                                         | 待定                                                          |
| 7   | Windows：桌面端仍含 Windows，bash 在 Windows 上用 Git Bash 还是 PowerShell（K-137）             | 待定                                                          |
| 8   | MCP 适配器（K-087）和 Auto 分类器（K-088）这两个编码 agent 的关键项，是否排在 M3 收口之后第一批 | 建议是（Q1、Q8 仍是推荐未确认）                               |
| 9   | OS 沙箱（K-097–K-099）现在是约束 agent 的 bash，是否提前到 M4 做（Q7）                          | 建议提前；待确认                                              |
| 10  | 评审 P2 的 11 个补缺任务（K-147–K-157）放「暂缓」是否认可                                       | 如此                                                          |

### 5.2 architecture §16 里的问题

- **已决定**：Q2、Q3（2026-12-08：做 spike；`gpui-kit` 已精确锁定 `=0.13.0`；界面抽到 `kith-ui`）、Q4（M2 仅 HTTP+SSE）、Q5（M2 先 loopback TCP + token，M3 加 UDS）、Q10（2026-12-08：默认 `pending_review`；2026-12-09 修订见上表第 1 条）、Q12（不引入 `KITH.md`）、Q14（工具链固定 1.100.1）、Q15（2026-12-09：Web 端沿用单线程 stable）、Q17。
- **2026-12-09 作废**：Q6（一人多 workspace）、Q9（Team 多人共享 kithd 的执行隔离），因为没有 workspace 和多用户。
- **仍是「推荐、未见确认」**：Q1（MCP 适配器）、Q7（沙箱时间与 bypass）、Q8（Auto 分类器）、Q11（PWA 的 Service Worker）、Q13（许可证与可见性，骨架里写的 Apache-2.0）、Q16（数据库加密，现在只评估单用户本地库，K-105）。上面仍列出的问题按推荐排了任务，但标了待定，动手前需要 Johnny 确认。

### 5.3 data-model 里的决定项

- **作废**：D1（角色）、D2（管理员读不到成员数据）、D3（共享记忆确认）、D4（Profile 配置库为准）、D5（文件隔离）、D9（不支持一人多 workspace）、D10（personal 工作区与升级）。
- **定时任务插件回来时沿用**：D6（无头模式用 `dont_ask`）。
- **保留**：D7（记忆 FTS 用 trigram）、D8（首个发布版前原地改 `0001_init.sql`；K-120 准备草案、K-159 切换）。

## 6. 从仓库里收进来的 TODO

| 位置                                                 | 内容                                   | 任务                                      |
| ---------------------------------------------------- | -------------------------------------- | ----------------------------------------- |
| `docs/architecture.md` §4.1                          | 同一 step 内只读工具并发（骨架全串行） | `K-014`                                   |
| `docs/architecture.md` §6                            | 窗口未知时改为保守值（64k）            | `K-027`                                   |
| `crates/kith-tools/src/builtin/glob.rs`、`grep.rs`   | 实现 glob、grep                        | `K-030`、`K-031`                          |
| `crates/kith-tools/src/builtin/bash.rs`              | 命令解析成子命令分别评估；OS 沙箱      | `K-063`、`K-097`–`K-099`                  |
| `crates/kith-core/src/agent.rs`                      | 分类器连续拦截 / 拿不准 N 次后转人工   | `K-088`                                   |
| 旧版 `data-model.md` §8                              | Store 版审计适配器（需专用写线程）     | `K-018`                                   |
| `docs/architecture.md` §18.5                         | 界面、CLI、kithd 文案还没接 i18n       | `K-053`（桌面端）、`K-044`/`K-069`（CLI） |
| `crates/kith-core/tests/fixtures/deepseek/README.md` | 现有 SSE 样本是手写的，不是真实录制    | `K-034`                                   |

---

## 7. 架构组件与任务的对照

> 2026-12-09 新增。目的：确认 [`docs/architecture.md`](../architecture.md) 里的每个组件在 TASKS 里都有任务，代码里的每个模块要么有文档和任务覆盖，要么已排进 M3.5 移除。

### 7.1 组件 → 任务

| 组件（architecture 章节）     | 已完成的任务                                                                | 未完成的任务（里程碑，优先级）                                                                                                                | 结论     |
| ----------------------------- | --------------------------------------------------------------------------- | --------------------------------------------------------------------------------------------------------------------------------------------- | -------- |
| 产品目标与非目标（§1）        | 文档（本轮写入 §0）                                                         | —                                                                                                                                             | 文档覆盖 |
| 进程拓扑与协议（§2）          | K-037、K-038、K-039、K-040、K-043、K-048                                    | K-070 UDS（M3，P2）                                                                                                                           | 已覆盖   |
| Crate 划分（§3）              | K-001、K-052                                                                | —                                                                                                                                             | 已覆盖   |
| Agent 主循环与事件流（§4）    | K-011、K-012、K-014、K-016、K-017、K-019、K-020、K-021、K-023、K-024、K-025 | K-110、K-111 L12 死循环防护（暂缓）                                                                                                           | 已覆盖   |
| 项目指令文件（§4.3）          | K-072                                                                       | —                                                                                                                                             | 已覆盖   |
| Subagent（§5）                | K-028                                                                       | K-090 返回检查与 resume（M4，P1）、K-141 自定义 agent（M4，P1）、K-108 嵌套评估（M5）                                                         | 已覆盖   |
| 上下文压缩（§6）              | K-026、K-027、K-073                                                         | K-091 后台预摘要（M4，P2）、K-139 手动压缩与分叉（M4，P1）                                                                                    | 已覆盖   |
| 权限（§7）                    | K-020、K-055、K-062、K-063                                                  | K-132 规则持久化（M3 收口，P0）、K-138 Auto 降级标注（M3 收口，P1）、K-088 分类器（M4，P1）、K-089 注入探针（M4，P2）                         | 已覆盖   |
| 工具（§8）                    | K-030、K-031、K-032、K-063、K-064、K-065、K-066                             | K-133 路径边界（M3 收口，P0）、K-137 Windows bash（M3 收口，P1）、K-140 检查点撤销（M4，P1）、K-142 SSRF（M4，P1）                            | 已覆盖   |
| 插件系统（§9.1–§9.4）         | K-067、K-068                                                                | K-084 热插拔（M4，P1）、K-096 Wasm runtime（M5）、K-149 能力授权（暂缓）                                                                      | 已覆盖   |
| 工作模式与插件开关（§9.5）    | —                                                                           | K-158（M4，P1，设计待讨论）                                                                                                                   | 已覆盖   |
| MCP（§9.6）                   | —                                                                           | K-087 适配器（M4，P1）、K-156 远程与 OAuth（暂缓）                                                                                            | 已覆盖   |
| Skills（§9.7）                | —                                                                           | K-141（M4，P1）；开关部分在 K-158                                                                                                             | 已覆盖   |
| LLM Provider（§10）           | K-003、K-011、K-013、K-029、K-033、K-034、K-042、K-046                      | K-092 Gemini（M4，P2）、K-146 prompt caching（M4，P2）、K-153 本地模型预设（暂缓）                                                            | 已覆盖   |
| 存储与数据模型（§11.1–§11.3） | K-004、K-015、K-018、K-022                                                  | K-120、K-121、K-128、K-159（M3.5，P0 / P1）、K-135 会话标题（M3 收口，P1）、K-136 用量（M3 收口，P1）、K-151 备份（暂缓）、K-155 保留（暂缓） | 已覆盖   |
| 配置 `config.toml`（§11.4）   | K-042（provider 配置）                                                      | K-130 owner 配置（M3.5，P1）、K-134 provider 与 API key（M3 收口，P0）                                                                        | 已覆盖   |
| 两层记忆（§12）               | K-067、K-073                                                                | K-127 两层（M3.5，P0）、K-093 待审确认界面（M3 收口，P1）                                                                                     | 已覆盖   |
| 鉴权与远程访问（§13）         | K-041、K-077                                                                | K-079 口令登录（M4，P1）、K-145 TLS 与设备令牌（M4，P1）                                                                                      | 已覆盖   |
| 客户端：桌面（§14）           | K-007、K-051–K-060、K-112–K-116                                             | K-061 交互式终端（M3，P2）、K-126 去掉 profile（M3.5，P1）                                                                                    | 已覆盖   |
| 客户端：Web（§14、web.md）    | K-074、K-075、K-076                                                         | K-078 PWA、K-117 无障碍、K-118 输入法、K-119 提问界面（M4）、K-148 包体积（暂缓）                                                             | 已覆盖   |
| 客户端：CLI                   | K-044、K-045、K-069                                                         | K-125 去掉 `--profile`（M3.5，P1）                                                                                                            | 已覆盖   |
| i18n（§18）                   | K-006、K-053、K-112、K-113、K-116                                           | K-129 删除模板（M3.5，P1）、K-144 稳定错误码（M4，P2）                                                                                        | 已覆盖   |
| 安全边界（§19）               | K-041、K-063、K-077                                                         | K-132、K-133（M3 收口，P0）、K-142、K-143、K-145（M4）、K-097–K-099 沙箱（M5，P1）、K-105 加密评估（M5，P2）                                  | 已覆盖   |
| 办公插件（§9.5、拓扑图）      | —                                                                           | K-085 文档（M4，P1）、K-086 定时任务、K-094 浏览器控制、K-095 桌面控制（M4，P2），都依赖 K-158                                                | 已覆盖   |

**结果**：上表每个组件都至少对应一个任务，**没有需要新增的任务**。

### 7.2 代码模块 → 文档与任务（反向检查）

按 `crates/*/src` 下的文件逐个核对。「移除」指排在 M3.5 删除或改造。

| Crate             | 模块                                                                                                                                                              | 文档位置          | 任务                                            | 结论                                  |
| ----------------- | ----------------------------------------------------------------------------------------------------------------------------------------------------------------- | ----------------- | ----------------------------------------------- | ------------------------------------- |
| `kith-protocol`   | `command`、`event`、`message`、`ids`、`permission`、`lib`                                                                                                         | §2、§4.2、§7      | K-038–K-040、K-021                              | 保留                                  |
| `kith-protocol`   | `model`、`authz`、`profile`、`schedule`                                                                                                                           | data-model §9     | K-122 删除                                      | M3.5 移除                             |
| `kith-protocol`   | `audit`                                                                                                                                                           | data-model §9     | K-122（管理类审计事件）、K-123（工具调用记录）  | M3.5 改造为 `tool_calls`              |
| `kith-protocol`   | `memory`                                                                                                                                                          | §12               | K-127                                           | M3.5 改两层                           |
| `kith-protocol`   | `locale`                                                                                                                                                          | §18.3             | K-129                                           | M3.5 简化                             |
| `kith-protocol`   | `plugins`（`builtin.coding` 等 ID、`plugin_effective`）                                                                                                           | data-model §7     | K-122 删除 `plugin_effective`                   | M3.5 移除                             |
| `kith-tools`      | `tool`、`registry`、`builtin` 及 read / write / edit / glob / grep / bash / web_fetch / todo / ask_user                                                           | §8                | K-030–K-032、K-063–K-066                        | 保留                                  |
| `kith-plugin-api` | `manifest`、`hooks`、`host`、`rpc`、`lib`                                                                                                                         | §9                | K-024、K-068、K-084                             | 保留                                  |
| `kith-plugin-api` | `memory`                                                                                                                                                          | §12               | K-067、K-127                                    | M3.5 改两层                           |
| `kith-core`       | `agent`、`session`、`compaction`、`subagent`、`instructions`、`permission`                                                                                        | §4–§7             | K-011–K-028、K-062、K-072                       | 保留（身份字段由 K-123 去掉）         |
| `kith-core`       | `audit`                                                                                                                                                           | data-model §9     | K-005、K-123                                    | M3.5 改造                             |
| `kith-core`       | `provider` 及 openai_compat / deepseek / anthropic / fake / cassette / registry / retry / sse                                                                     | §10               | K-003、K-011、K-013、K-033、K-034、K-042、K-046 | 保留                                  |
| `kith-store`      | `session`、`handle`、`audit`、`lib`                                                                                                                               | §11               | K-015–K-018                                     | 保留（身份参数由 K-121 去掉）         |
| `kith-store`      | `repo`、`layout`、迁移 `0001_init.sql`                                                                                                                            | data-model §4、§9 | K-120、K-121、K-159                             | M3.5 移除旧模型                       |
| `kith-store`      | `memory_plugin`、`memory_markdown`                                                                                                                                | §12               | K-067、K-127                                    | M3.5 改两层                           |
| `kith-i18n`       | `lib`、`main.ftl`、`prompts.ftl`                                                                                                                                  | §18               | K-006、K-053                                    | 保留                                  |
| `kith-i18n`       | `templates.ftl`                                                                                                                                                   | §18.5             | K-129 删除                                      | M3.5 移除                             |
| `kith-client`     | `lib`、`sse`、`http_sse`、`http_command`、`fetch_sse`                                                                                                             | §2.4              | K-043、K-075                                    | 保留                                  |
| `kith-ui`         | `app`、`chat`、`approval`、`diff`、`file_tree`、`sidebar`、`drawer`、`palette`、`settings`、`preferences`、`transcript`、`live`、`live_web`、`i18n`、`copy_cache` | §14               | K-051–K-060、K-112、K-113                       | 保留（profile 相关界面由 K-126 去掉） |
| `kith-ui`         | `data`（原型假数据）、`spike`（渲染 spike）                                                                                                                       | §14.2             | K-007、K-051                                    | 保留：原型测试和 spike 仍在用         |
| `kith-desktop`    | `main`、`bootstrap`                                                                                                                                               | §2.1、§14         | K-052、K-071                                    | 保留                                  |
| `kith-web`        | `lib`                                                                                                                                                             | web.md            | K-074、K-076                                    | 保留                                  |
| `kithd`           | `routes`、`session`、`auth`、`plugins`、`lib`、`main`                                                                                                             | §2、§9、§13       | K-037–K-041、K-068、K-077                       | 保留（profile 由 K-124 去掉）         |
| `kith`（CLI）     | `run`、`chat`、`daemon`、`service`、`plugin`、`lib`、`main`                                                                                                       | §2.1              | K-044、K-045、K-068、K-069、K-071               | 保留（`--profile` 由 K-125 去掉）     |

**结果**：`crates/` 下的每个模块都有文档和任务覆盖；属于旧多用户模型的模块都排在 M3.5（K-120–K-131）移除或改造。迁移切换另列 K-159。

### 7.3 里程碑顺序

- **执行顺序**：M3.5（K-120–K-131、K-159）→ M3 收口补缺（K-132、K-133、K-134 三个 P0，以及 K-093、K-135、K-136、K-137、K-138）→ M4 → M5。
- M3 收口补缺里有 6 个任务依赖 M3.5：K-093（依赖 K-127）、K-132（K-123、K-124）、K-133（K-123）、K-134（K-130）、K-135（K-128）、K-136（K-123）。它们在 TASKS 里列在 M3 一节，但要等 M3.5 做完才能开始。
- M4 里依赖项目模型或新数据模型的任务（K-141、K-158 依赖 K-128；K-079、K-144、K-145 依赖 K-124；K-139 依赖 K-123）也都在 M3.5 之后。
- 办公插件（K-085、K-086、K-094、K-095）依赖 K-158，K-158 依赖 K-128（M3.5），顺序成立。
