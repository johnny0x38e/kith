# Kith 架构文档

> 状态：描述**目标架构**与实现行为（单用户；编程为核心，办公通过可开关的插件兼顾）。标「**现状**」的是代码今天的样子，标「**目标**」「**计划**」的是要做的，没有标注的按目标读。各组件的现状、目标和任务的总表只有 §20 一张。
> 范围：整体架构；代码见 `crates/`，本文引用的 crate、模块和类型与代码一致。其他文档各管一类事实：产品目标和决定见 [ROADMAP](plan/ROADMAP.md) §0、§2，数据、配置和目录布局见 [data-model.md](data-model.md)，路由、命令和环境变量见 [reference.md](reference.md)，crate 地图见 [AGENTS.md](../AGENTS.md) §2。
> 说明：对 Pi / Claude Code / Codex / OpenCode / Goose 的要点来自其公开文档与第三方分析（见 §17），具体实现细节以各项目当前源码为准；GPUI Kit 的事实来自 crates.io 与仓库源码（见 §14）。

---

## 1. 目标与非目标

### 1.1 目标

1. **以编程为核心，办公通过可开关的插件兼顾**：给开发者本人用，单用户（kithd 的 owner）。编程是核心；办公能力（文档、浏览器和桌面控制、定时任务）仍在计划内，但不是核心，以**可选、非内置**的插件提供，能开启和关闭，关闭时不向 LLM 上下文加入工具、提示词或 skills，以减轻上下文压力（2026-12-09 决定，见 ROADMAP §2.0）。
2. **纯 Rust**：core、CLI、客户端、插件宿主全是 Rust；客户端 UI 用 GPUI Kit（桌面 + WASM Web）。不引入 Node / Python 运行时依赖。
3. **core 作为独立服务 `kithd`**：UI 与 CLI 都是它的客户端；会话在客户端断开后继续跑（长任务、多端接力、远程访问自己的 kithd）。
4. **core 从零自写**，借鉴 Pi（极简 loop + 会话树）、Claude Code（权限模式 + auto 分类器 + subagent 隔离上下文）、Codex（线程/轮次/item 协议、审批 + 沙箱）、OpenCode（C/S + SSE + SQLite + 通配规则）、Goose（inspector 链、MCP 化扩展）。**不使用 ACP**。
5. core 只含：主循环、上下文压缩、subagent、自动权限、常用编码工具（read/write/edit/glob/grep/shell…）。其余能力为**热插拔插件**：记忆（内置）、MCP 与第三方进程插件；办公类插件见第 1 条，开关见 §9.5。
6. 数据模型：**单一 owner → 会话（项目可选）**；记忆两层：**全局 / 项目**（见 [data-model.md](data-model.md)）。
7. 默认安全：本机默认只监听 loopback；任何会改变外部世界的动作（R3）不会被自动放行。

### 1.2 非目标

- 不做原生移动端（iOS/Android）；Web/PWA 先顶上（评估见 K-109）。
- 不做多用户、多租户或 SaaS，不做家庭助手和小企业场景：一个 kithd 只服务它的 owner（可以远程访问自己的 kithd，见 §13）。
- 不兼容 ACP；MCP 仅作为**可选适配**（见 §9.6；Q1 已决定），不是内部协议。
- 不自研模型、不做模型微调、不做向量数据库产品（记忆检索先 FTS5，向量可选）。
- OS 沙箱只约束 agent 拉起的 shell，不替代权限模式；新安装默认开启，后端不可用时的处理见 §7.6。
- 不做 IDE 级功能（LSP 全量、调试器）；代码智能以后以插件形式提供。

---

## 2. 进程拓扑与协议

### 2.1 拓扑

```mermaid
flowchart LR
  subgraph Clients
    CLI["kith (CLI)"]
    DESK["kith-desktop<br/>(GPUI, macOS/Win/Linux)"]
    WEB["Web client<br/>(GPUI WASM / PWA)"]
  end
  subgraph Host["同一台机器或自建服务器"]
    KITHD["kithd<br/>(kith-core + store + plugin host)"]
    DB[("SQLite<br/>kith.db")]
    subgraph Plugins
      P1["plugin: MCP / 第三方 (process)"]
      P2["plugin: docs / browser / desktop (可选, process)"]
      P3["plugin: memory (builtin)"]
      P4["plugin: scheduler (可选, process)"]
    end
  end
  LLM[("LLM providers<br/>Anthropic / OpenAI-compat / Ollama ...")]

  CLI -- "HTTP + SSE (loopback / UDS)" --> KITHD
  DESK -- "HTTP + SSE" --> KITHD
  WEB -- "HTTPS fetch + SSE (WS 可选)" --> KITHD
  KITHD --- DB
  KITHD -- "stdio JSON-RPC" --> P1
  KITHD -- "stdio JSON-RPC" --> P2
  KITHD -. "in-process trait" .- P3
  KITHD -- "stdio JSON-RPC" --> P4
  KITHD -- "HTTPS streaming" --> LLM
```

要点：

- **kithd 是唯一有状态进程**；`kith` / desktop / web 都不跑 agent loop。嵌入模式（直接嵌入 `kith-core`，用 channel 实现同一 `Transport` trait，参考 Codex 的 in-process / local daemon / remote 三种放置）只在 `kith-client` 的模块注释里提到，CLI 没有 `--in-process` 参数，也没有对应任务；所有客户端都经 HTTP + SSE 连 kithd。
- 进程插件与内置插件：第三方和办公插件（文档、浏览器 / 桌面控制、定时任务）走进程插件的 stdio JSON-RPC；本地 MCP server 是子进程，远程 MCP 由独立的适配器子进程连接，两者均使用插件开关。只有记忆插件是内置（进程内 trait）。办公插件是可选、非内置的，默认关闭，由插件开关控制（§9.5）。
- 桌面端首次启动：探测 `kithd` → 没有就拉起（用户级服务：launchd / systemd --user / Windows Task Scheduler），再连接。
- `kithd` 没有控制台，它拉起的子进程（shell、`git`、插件和 MCP server、沙箱 helper）在 Windows 上用 `kith_paths::hide_console` 传 `CREATE_NO_WINDOW`，不弹控制台窗口。
- 工具在 **kithd 所在机器** 上执行（read/write/shell 作用于 kithd 主机的文件系统）。Web 端因此只能操作 kithd 所在主机，无法直接碰浏览器所在电脑的文件——这是设计取舍（见 §14.2）。

### 2.2 传输选型

| 方案                               | 优点                                                                                                                     | 缺点                                                            | 结论                                                                     |
| ---------------------------------- | ------------------------------------------------------------------------------------------------------------------------ | --------------------------------------------------------------- | ------------------------------------------------------------------------ |
| **HTTP/JSON + SSE**                | 浏览器/WASM 原生可用（`fetch` 流式读取）；穿透代理/CDN 简单；可 `curl` 调试；`Last-Event-ID` 天然断点续传；OpenCode 同款 | 单向流（客户端→服务端靠 POST）；EventSource 不能带自定义 header | **默认，M0 起**                                                          |
| WebSocket（JSON 帧）               | 双向低延迟；Codex app-server 采用；适合终端 PTY 流                                                                       | 代理/鉴权/重连要自己做；WASM 需 `web-sys::WebSocket`            | 作为**可选升级**，M2 视需要加（同一 `ClientCommand`/`EventEnvelope` 帧） |
| gRPC                               | 强类型、流式                                                                                                             | 浏览器要 grpc-web；调试差；依赖重                               | 否决                                                                     |
| Unix socket / named pipe 上的 HTTP | 本机免端口、靠文件权限鉴权                                                                                               | Windows/WASM 差异；非必需                                       | 作为本机**附加监听**（M1），协议仍是 HTTP                                |

**推荐**：REST 风格的 HTTP/JSON（命令）+ SSE（事件）；事件体与命令体全部是 `kith-protocol` 里的 serde 类型，单一事实来源。可选用 `schemars` 导出 JSON Schema / OpenAPI，给第三方客户端和插件用。

事件流语义：

- `EventEnvelope { session_id, seq, ts, event }` 使用独立的会话级事件序号（`events.seq`），与状态树序号（`entries.seq`）拆分；SSE 的 `id:` = 事件 `seq`，客户端断线重连带 `Last-Event-ID` 即可从 `session_events` 补发 `seq > Last-Event-ID` 的持久事件。
- 瞬时流式增量（`ItemDelta`）占用事件 `seq` 以保证实时流有序，但**不落库**；持久事件（`TurnStarted`、`ItemStarted`、`ItemCompleted`、`PermissionRequested` 等）写入 `session_events`；重连时客户端用持久事件（尤其是 `ItemCompleted`）对账，再接上实时增量。
- `entries.seq` 仅用于会话状态树，保持会话内无空洞单调递增，不受瞬时增量影响。
- 反压：每个订阅者有有界队列，慢订阅者被丢弃增量并收到 `resync` 提示（客户端重新 GET 会话快照）。

### 2.3 HTTP API

完整的路由表见 [reference.md](reference.md) §1，以 `kithd/src/routes.rs` 为准。约定：

- 命令用 REST 风格的 HTTP/JSON；事件走 `GET /v1/sessions/{id}/events`（SSE，`Last-Event-ID` = 会话事件 `seq`）。
- `POST /v1/sessions/{id}/messages` 返回 202，结果经 SSE 到达。
- `POST /v1/sessions` 可带 `expected_project_id`，让 kithd 校验目录归属。
- 请求体和事件体都是 `kith-protocol` 里的 serde 类型。

### 2.4 WASM 客户端可用的传输

- 浏览器端只用 `fetch`（POST + 流式 `ReadableStream` 解析 SSE）。不用 `EventSource`（无法带 `Authorization`；同源可用 cookie 时可退而求其次）。
- `kith-client` 的 `Transport` trait 是 `?Send`，原生实现（reqwest）与 WASM 实现（`web-sys` fetch）共用；`kith-protocol` 无任何 IO 依赖，可编到 `wasm32-unknown-unknown`。
- Web 客户端由 `kithd` 作为静态资源托管（同源，免 CORS）；跨域部署需显式配置 CORS allow-list。
- 鉴权：同源用 `HttpOnly; SameSite=Strict` cookie；CLI/桌面用 bearer token。

---

## 3. Crate 划分

crate 地图（每个 crate 做什么）只在 [AGENTS.md](../AGENTS.md) §2 维护。下图是直接依赖（以各 `Cargo.toml` 为准）；几乎所有 crate 都依赖 `kith-protocol`，图里省略这些边。

```mermaid
flowchart TD
  proto["kith-protocol<br/>(纯数据, wasm OK)"]
  tools["kith-tools<br/>(Tool trait + 内置工具)"]
  sandbox["kith-sandbox<br/>(OS sandbox, not wasm)"]
  papi["kith-plugin-api<br/>(Plugin/Hook/Memory trait, manifest)"]
  core["kith-core<br/>(loop, provider, permission,<br/>compaction, subagent)"]
  store["kith-store<br/>(SQLite, migrations)"]
  i18n["kith-i18n<br/>(Fluent, en + zh-CN, wasm OK)"]
  client["kith-client<br/>(Transport trait, wasm OK)"]
  kithd["kithd (bin)"]
  kith["kith (bin)"]
  ui["kith-ui<br/>(GPUI views)"]
  desk["kith-desktop (bin)"]
  web["kith-web (cdylib wasm)"]

  paths["kith-paths"]
  kith & kithd & desk & ui & store & core & sandbox & tools --> paths
  tools --> sandbox
  papi --> tools
  core --> tools
  core --> papi
  store --> core
  store --> papi
  store --> tools
  ui --> client
  ui --> i18n
  desk --> ui
  web --> ui
  kithd --> core
  kithd --> store
  kithd --> papi
  kithd --> tools
  kithd --> sandbox
  kithd --> i18n
  kith --> client
  kith --> i18n
  kith --> sandbox
```

设计上的约束：

- `kith-protocol` 只依赖 serde，**必须保持 wasm 可编译**；`kith-i18n`、`kith-client` 同样 wasm 可编。`kith-sandbox` 不进 wasm，且是工作区里唯一允许 `unsafe` 的 crate（系统调用）；借用 Codex 的部分见仓库 `NOTICE`。
- `kith-tools` 的 `shell` 经 tree-sitter（bash 或 PowerShell，按实际解释器）评估风险后，按会话沙箱策略改写要启动的命令（§7.6）。
- `kith-plugin-api` 与运行时无关；子进程和 WASM 适配器在 `kithd` 内实现。
- `kith-core` 无网络服务、无 UI。
- `kith-client` 有原生 HTTP + SSE（`http_sse`、`http_command`）和浏览器 fetch + SSE（`fetch_sse`）两种传输，共用 SSE 解码（`sse`）（K-043、K-075）。
- `kith-ui` 同一份视图编成桌面（native）和 Web（wasm32）；`kith-desktop` 与 `kith-web` 只是各自的薄入口，`gpui` feature 默认关闭，原因见 §14。

后续新增：`kith-provider-*`（各家 LLM 适配，目前放 core 内模块）、`kith-plugin-*`（官方插件）。

依赖方向原则：UI 层不依赖 core。默认构建只依赖 `kith-client`、`kith-protocol`、`kith-i18n`，不拖入 tokio / sqlite / 进程 API。连 kithd 的 tokio 线程只在 `gpui` feature 里。

---

## 4. Core 主循环与事件流

### 4.1 循环（`kith_core::agent::Agent::run_turn`）

一个 _turn_ = 一次用户输入到模型不再调用工具为止；一个 _step_ = 一次模型请求 + 它发起的所有工具调用。

```mermaid
sequenceDiagram
  autonumber
  participant C as Client
  participant D as kithd
  participant L as Agent loop
  participant P as Provider
  participant PE as PermissionEngine
  participant T as Tool
  C->>D: POST /messages
  D->>L: run_turn(session, text)
  L->>L: commit user msg (MessageCommitted)
  loop 每个 step (<= max_steps)
    L->>L: compaction check (§6)
    L->>P: stream(ChatRequest{system, messages, tool specs snapshot})
    P-->>L: TextDelta / ToolCall / Usage / Done
    L-->>C: (SSE) TextDelta ...
    L->>L: commit assistant msg
    alt 有 tool calls
      L->>T: assess(input) → ActionAssessment
      L->>PE: evaluate(PermissionRequest)
      alt Ask
        L-->>C: PermissionRequested
        C->>D: POST /permissions/{id}
        D-->>L: PermissionReply
      else Classify (auto)
        L->>L: AutoApprover.review(...)
      end
      L->>T: call(input)
      T-->>L: ToolOutput
      L->>L: commit tool_result msg
    else 无 tool call
      L-->>C: TurnFinished(EndTurn)
    end
  end
```

关键设计点（对应骨架实现）：

- **step 边界与上限**（L1、L7）：每个 step 开始经 `between_steps()` 按固定顺序执行「取消检查与 steer 注入 → 步数与 token/费用上限 → 压缩检查 → `PreStep` hooks」。主会话默认 `max_steps = 200`（subagent 默认 30）；达到步数、token 或费用上限后，禁用工具再请求一次纯文本总结并停止。
- **assess 与 call 分离**：`Tool::assess` 是纯函数，返回 `{action, resource, risk, summary}`，先于权限判断；权限引擎与工具实现解耦，插件工具同样走它。
- **tool_use / tool_result 配对不变量**：任何中断/拒绝/错误路径都必须产生 `tool_result`，且工具结果逐条写入存储、加载时按 `tool_use` 顺序合并并补齐未配对条目（L9）。压缩切分也遵守该不变量（§6）。每个 `tool_result` 带 `ToolResultStatus`（`ok` / `error` / `denied` / `interrupted` / `cancelled`，K-261）：`is_error` 仍是对 provider 的错误位，加载时补齐的占位结果标为 `interrupted`，取消或等待权限被停止的调用标为 `cancelled` / `interrupted`，用户拒绝与规则拒绝标为 `denied`。`ItemDone::ToolCall` 带同一状态，快照、entries 和 SSE 三条路径一致还原（§14.3）。
- **Steering 与 follow-up**（L4）：`Steer` 在 `between_steps()` 一次注入全部排队消息；`SendMessage` 在 session 忙时写入 SQLite 队列，turn 结束后逐条开启新 turn；`SendNow` 先中断当前 turn 再优先执行。
- **取消**：`CancellationToken` 贯穿 provider 流、权限等待与工具执行（`shell` 用 `kill_on_drop`）。
- **工具快照**：每个 turn 开始取 `ToolRegistry::snapshot()`，插件热插拔不影响进行中的 turn（OpenCode 的 tool snapshot 思路）。
- **并发**（L2、L10）：同一 step 内连续满足 `ToolSpec.read_only` 且 `assess` 风险为 `ReadOnly`（R0）的工具调用合并为并发批，其余工具独占执行；同批多个 `task`（subagent）也可并发，上限 4。审批按模型顺序串行进行，结果按模型顺序提交。
- **两层重试**（L6）：HTTP 建流层与流中途中断（step 层，仅在本 step 尚未开始执行任何工具时）共享重试策略，最多尝试 5 次，初始 1s 指数退避（单次封顶 30s，±20% 抖动），优先遵守 `Retry-After`（上限 5 分钟）；仅对 429、5xx、529、传输错误与 DeepSeek `insufficient_system_resource` 重试。`ContextOverflow` 触发一次强制压缩后重试，二次失败则终止。

### 4.2 事件模型

`AgentEvent`（见 `kith-protocol::event`，L5）：消息、工具调用、压缩与 subagent 均分配唯一 `ItemId`，经 `ItemStarted` / `ItemDelta` / `ItemCompleted` 表示生命周期；另含 `TurnStarted`、`PermissionRequested` / `PermissionResolved`、`UsageUpdated`、`RetryScheduled`、`TurnFinished(StopReason)`、`SessionRewound`、`Error`。kithd 保存回合文件比较结果后发送 `TurnFilesReady`，晚于 `TurnFinished`。编辑历史消息回退分支后会发送持久事件 `SessionRewound`，通知在线及按 `Last-Event-ID` 断线续传的客户端重新拉取会话快照。在这段收尾期间请求压缩或执行检查点回退，会先等待收尾；模型仍在运行时则拒绝操作。其中 `ItemDelta`、`SessionTitleGenerating` 与后台 shell 的 `ShellJobStarted` / `ShellJobOutput` / `ShellJobFinished` 为瞬时事件（占用会话事件序号但不落库），其余为持久事件（支持 SSE `Last-Event-ID` 补发）；因此 kithd 重启后后台 shell 的状态和输出清空，以会话快照里的 `shell_jobs` 为准。

`EventSink` 由 kithd 实现：加 `seq` → 稳定事件落库 → 广播给订阅者。这使 loop 本身对传输层一无所知，也便于测试（`VecSink`）。

### 4.3 System prompt 组成

`base instructions` + 项目指令文件（只读 `AGENTS.md`/`CLAUDE.md`，Q12 已决定不引入 `KITH.md`；从 Git 根到工作目录按父到子合并）+ **两层记忆注入块**（§12）+ 工具 spec + skill 描述（按需加载全文，Pi 做法）。每段按内容 hash 记录，变更时发增量更新而非整段重发（利于 prompt cache）。

---

## 5. Subagent 模型

**定义**：subagent = 一个**子 session**（`sessions.parent_session_id` 非空），拥有独立上下文窗口、收窄的工具集、不会比父更宽松的权限；只有它的**最终消息**回到父上下文（Claude Code / OpenCode / Goose 共识）。

实现（`kith_core::subagent` + `Agent::run_subagent`）：

- 触发：模型调用 loop 内置工具 `task { agent, prompt, resume? }`（由 loop 拦截，不是普通 `Tool`）。
- `SubagentSpec { name, system_prompt, tools(allow-list), mode, max_steps, model }`；内置 `explore`（只读：read/glob/grep 工具白名单，可配便宜模型）与 `general`；自定义 agent 以 `agents/*.md`（frontmatter + 提示词）声明，从 `KITH_HOME/agents/` 与项目 `.kith/agents/`（兼容 `.claude/agents/`）加载（K-141 已实现）。
- **权限只能收紧**：子 mode = `tighten(parent, requested)`（严格度 Ask < Auto < Beast 中取更严者）；规则集继承父的全部 deny；子不能获得父没有的工具。
- **深度**：MVP 限 1（`MAX_SUBAGENT_DEPTH = 1`，subagent 不能再起 subagent，与 Goose 一致；OpenCode 为可配深度）。放开需先解决预算与审批归属问题。
- **审批冒泡**：子 session 的 `PermissionRequested` 事件转发给父会话的客户端，并带 `subagent` 名字做归属；不转发子的文本流（只发 `SubagentStarted/Finished`，UI 可展开查看子会话）。
- **预算**：`max_steps`、token 上限、墙钟超时；超限返回已有结果 + 说明。
- **并行**：同一 step 里多个 `task` 调用可并行（上限 `max_parallel_subagents = 4`），M1 实现。
- **自动审批的递归**（K-090）：Auto 模式且配置了分类器时，委派和返回各过一次分类器检查（`AutoApprover::review_subagent`）。委派检查用与工具审批同一份 reasoning-blind 父会话 transcript，加上 `task` 的 `agent`/`prompt`（及 `resume` 子会话 id）；`Allow` 继续，`Block` 拒绝，`Unsure` 转人工，未配置分类器或 transcript 里没有用户文本时按原权限引擎结果处理；Ask 与 Beast 不跑分类器。返回检查只送原 `prompt` 和子会话的代表性摘要，各自截到 16 KiB；`Block` 时只警告：`SubagentResult.warning` 带上原因，摘要和状态不变。分类器 payload 超过 64 KiB 时按既有约定转 `Unsure`（委派检查转人工，返回检查不警告）。
- **`resume`**（K-090）：`task` 可带 `resume: child_session_id`，沿用该子会话的 spec、工具白名单、收紧后的权限和预算，从持久化的子会话消息和 leaf 继续一个 turn；只有父会话能续跑自己的子会话，且需要 `SessionStore::load_child_session`（`kith-store` 由 sessions 行和分支消息实现）。没有 store、子会话不存在或不属于当前会话时返回错误。

---

## 6. 上下文压缩策略

参考：Claude Code（多阶段：预算裁剪 → snip → microcompact → context collapse → 自动摘要）、OpenCode（窗口 − max(15%, 16k) 触发，保留最近 ~15k tokens，溢出时压一次重试）、Goose（80% 阈值，摘要 + 隐藏旧消息）、Pi（压缩 = 在树里插入 summary entry，原文保留）。

**Kith 采用「由便宜到昂贵」的阶段式策略**（`kith_core::compaction`）：

| 阶段            | 触发                                         | 动作                                                                                                                               | 有损?                |
| --------------- | -------------------------------------------- | ---------------------------------------------------------------------------------------------------------------------------------- | -------------------- |
| 0. 入口限流     | 每次工具返回                                 | 工具自带输出上限（`shell` 30k 字符，`read` 默认 2000 行），超出落临时文件并给出路径提示                                            | 否（可再读）         |
| 1. Microcompact | `used ≥ threshold`                           | 除最近 `keep_tool_results`（默认 6）条外，旧 `tool_result` 内容替换为 `[cleared old tool result: N chars]`，保留 `tool_use` 与配对 | 轻（可重新执行工具） |
| 2. 摘要压缩     | 阶段 1 后仍 `≥ threshold`，或用户 `/compact` | LLM 生成结构化摘要替换头部，保留尾部约 `keep_recent_tokens`（默认 20k）原文                                                        | 有损                 |
| 3. 溢出恢复     | provider 返回 `ContextOverflow`              | 强制执行 1→2，重试同一 step 一次；再失败则终止并提示                                                                               | 有损                 |

- `threshold = window − max(window × 15%, 16k)`（窗口 < 32k 时只用比例）。`window` 取自 `ModelInfo.context_window`；自定义 OpenAI 兼容服务商会读取发现缓存里的窗口。未知窗口时按保守值 64k 处理（`compaction.rs` 的 `UNKNOWN_CONTEXT_WINDOW`，K-027 已实现，L8）。
- **切分点规则**：尾部起点必须是「普通 user 消息」（不含 `tool_result`），保证不拆开 `tool_use/tool_result`；找不到合法切点则不压缩（骨架里有单测）。
- **摘要模板**（固定小节，便于二次压缩时「滚动更新」而非摘要套摘要）：`Goal / Constraints & preferences / Progress & decisions / Files & artifacts touched / Open TODOs / Next step`。二次压缩时把上一份摘要作为 `prior_summary` 传入。
- **用便宜模型做摘要**（配置里的 `compaction_model`）；摘要请求本身不得再触发压缩。
- **不丢原文**：持久化是追加式 entry 树（§11）。压缩 = 追加 `kind='compaction'` entry（含 `summary` 与 `first_kept_entry_id`），模型上下文由「摘要 + first_kept 之后」重建；UI 仍可展示全部历史，用户可从压缩前分叉。
- **压缩前钩子**：触发 `HookEvent::PreCompact`，让记忆插件把值得长期保存的事实写入记忆（全局/项目），避免摘要里丢失。
- **Prompt cache 友好**：只改 messages 头部，system 与工具 spec 保持稳定。
- 度量：每次压缩记录 `tokens_before/after`、耗时、是否触发溢出恢复，用于调参。

---

## 7. 权限模型

### 7.1 风险分级（`Risk`）

| 级别              | 含义                                     | 例子                                                                         |
| ----------------- | ---------------------------------------- | ---------------------------------------------------------------------------- |
| **R0 ReadOnly**   | 只读、在允许根目录内                     | read/glob/grep；`git status/diff/log`                                        |
| **R1 LocalWrite** | 项目内可撤销的修改                       | write/edit；`mkdir/mv/cp`                                                    |
| **R2 Exec**       | 任意命令执行、联网出站、项目外写入、装包 | 一般 `shell` 命令、`curl`、`cargo install`、插件的浏览器点击                 |
| **R3 Critical**   | 破坏性或对外可见/不可撤销                | `rm -rf`、`git push --force`、发消息/邮件、付款、修改凭据、删除记忆/项目数据 |

工具的 `assess()` 给出初始风险，**权限引擎只能抬高、不能压低**。插件工具必须在 manifest 里声明默认风险。

### 7.2 权限模式与审批

审批（权限模式 + 规则）和 OS 沙箱是两个正交的控制：权限模式决定要不要问、谁来批；沙箱决定命令跑起来以后能写哪里、能不能联网。模型工具调用、插件工具和 shell 都过同一套规则/模式判定，shell 另外受 OS 沙箱约束（§7.6）。

```mermaid
flowchart TD
  E{"evaluate(request, sandbox_active)"}
  D0{"命中 deny 规则？"}
  M{"mode"}
  P{"protected 写入？"}
  E --> D0
  D0 -- 是 --> DENY["DENY（所有模式，包括 Beast）"]
  D0 -- 否 --> M
  M -- "Beast" --> P
  P -- 是 --> DENY2["DENY（受保护路径）"]
  P -- 否 --> ALLOW["ALLOW (mode)"]
  M -- "Ask / Auto" --> R{"命中最后一条 allow/ask 规则？"}
  R -- allow/ask --> RULE["ALLOW / ASK (rule)"]
  R -- 否 --> RISK{"risk"}
  RISK -- "R0" --> ALLOW
  RISK -- "Ask: R1+" --> ASK["ASK"]
  RISK -- "Auto: R1" --> ALLOW
  RISK -- "Auto: shell R2 且沙箱生效" --> ALLOW
  RISK -- "Auto: 其他 R2" --> CLS["Classify（分类器复核）"]
  RISK -- "Auto: R3" --> ASK
  CLS -- allow --> CAT["ALLOW (classifier)"]
  CLS -- block --> CBLOCK["DENY (classifier)"]
  CLS -- "unsure / 失败 / 无分类器" --> ASK
```

- **deny 绝对优先**（跨层、任何 mode，包括 Beast），借鉴 Claude Code「deny 规则在所有模式下生效」。
- 单 owner：规则只有 owner 一个人写，没有角色分级。
- 从父目录递归搜索时，`grep` 和 `glob` 跳过凭据目录和应用数据目录。直接指定目录或文件时，文件工具按项目根和规范化路径（含符号链接）评估风险：项目根外读写为 R2；受保护路径（`.git/`、`~/.ssh`、用户目录和应用数据目录、shell rc 文件）写入为 R3 并标记 `protected`，Beast 下仍拒绝。显式 allow 规则在 Ask/Auto 下可覆盖 R3；Beast 忽略 allow/ask 规则。
- 「设置 → 权限」可以维护允许、询问和拒绝规则，新增默认选拒绝，规则固定为全局。表单里「动作」和「匹配内容」双列成对排列，可以添加多行，共用同一效果保存。审批卡片直接列出「允许一次」「总是允许（仅会话）」「总是允许（本项目）」「拒绝」，「总是允许」也会写入对应作用域的规则。每次工具授权前读取当前规则，子会话同时继承父会话的规则。动作和资源都要匹配，`*` 可匹配任意长度的字符，含路径分隔符。
- 文件工具检查规范化后的写入路径。shell 对可识别的输出重定向和部分常见写命令检查目标路径。Beast 关闭了操作系统隔离，静态检查无法拦截任意程序内部的写入。
- 所有判决写入 `tool_calls`（什么工具/动作/资源、风险、决定、由谁决定：rule|mode|classifier|human）。

模式（`PermissionMode`，2026-12-16 简化为三种）：

| 模式                 | 行为                                                                                                                                                                                                                                                   |
| -------------------- | ------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------ |
| `Ask`（请求批准）    | R0 直接允许；其余先问人，命中 allow 规则直接放行、ask 规则强制询问。                                                                                                                                                                                   |
| `Auto`（默认，自动） | R0 和项目内 R1 直接允许；shell R2 仅在 OS 沙箱实际强制写边界（`SandboxRuntime::enforces()`）时直接允许；其他 R2（联网、项目外写入、插件/MCP、沙箱关闭或不可用时的 shell）交给分类器复核；R3 始终询问。分类器不可用或 `UNSURE` 转人工，无审批人时拒绝。 |
| `Beast`              | 跳过审批，关闭本会话的命令沙箱。拒绝规则和受保护路径写入检查仍生效。                                                                                                                                                                                   |

- 沙箱关闭或平台后端不可用（`enabled` 为真但 `enforces()` 为假）时，Auto 不再直接放行 shell，全部交给分类器或人工；Ask 行为不变；Beast 仍不询问，但没有沙箱隔离。
- 无头/定时任务没有审批人时，`Ask`/`Auto` 的询问直接按拒绝处理，不需要单独的「不询问」模式；任务可通过预批准规则放行。

### 7.3 Shell 命令分析（M1）

- 用 `tree-sitter-bash` 解析成命令 AST，拆出所有子命令（管道、`&&`、`;`、`$(...)`、重定向）；**每个子命令都要过规则**，任一不通过则整体不通过（避免 `ls && rm -rf /` 绕过前缀规则）。
- 白名单只读命令集（`ls/cat/rg/git status|diff|log|show/...`）→ R0；带重定向写入 → R1（目标路径用 fs 规则判断）；`rm -r`、`git push`、`sudo`、`chmod -R`、`curl|sh` 等 → R3；无法解析 → 至少 R2。
- **现状**：Unix 和 Git Bash 的 `shell` 用 `tree-sitter-bash` 拆出子命令分别评估风险（K-063，`kith_tools::builtin::shell::analyze`）。Windows 的 PowerShell 7 / 5.1 改用 `tree-sitter-powershell` 解析管道、`&&`/`||` 链、语句块、子表达式和重定向，别名按实际版本解析（5.1 的 `curl`/`wget`/`sc` 分别是 `Invoke-WebRequest`/`Set-Content`，7 里是外部程序），写入类 cmdlet 的静态目标与重定向一样参与受保护路径检查（K-223，`kith_tools::builtin::shell::powershell`）。OS 沙箱在权限判定之后套在同一条 shell 上（§7.6）。
- Windows 上，`kithd` 注册内置工具时按顺序探测 PowerShell 7、Windows PowerShell 5.1 和 Git Bash（K-222）。PowerShell 要核对版本，Git Bash 只使用 Git for Windows 安装目录里的 `bin/bash.exe`。每个候选进程最多等待 3 秒。全部不可用时，`shell` 提示安装解释器并重启服务。
- 工具描述和实际命令共用进程内缓存的解释器。PowerShell 设置 UTF-8 输入输出，外部程序仍可能使用自己的编码。命令执行失败就返回错误，不切换解释器重跑。Windows 用户服务管理仍调用系统的 `powershell.exe`。

### 7.4 自动审批（Auto 模式）

参考 Codex 的两层结构（沙箱边界 + 审批复核）：Auto 先用确定性规则处理沙箱内安全动作，只有「本来需要询问」的越界 R2 请求才交给分类器复核。三级顺序：

1. **规则**（allow/deny/ask）。
2. **静态分析**（§7.3；路径是否在项目根内；风险分级；OS 沙箱是否实际生效）。
3. **LLM 分类器**（`AutoApprover`，只复核 Auto 下的越界 R2 请求）：
    - 两阶段：先判断 `ALLOW` 或 `REVIEW`，需要复核时再判断 `ALLOW`、`BLOCK` 或 `UNSURE`；
    - **reasoning-blind**：分类器只看「用户消息 + agent 的工具调用」，**看不到 agent 自己的文字和工具输出**，也不接受压缩摘要（模型写的）冒充用户消息，以降低被提示词注入带偏的概率；
    - `max_tokens = 1024`，足够覆盖分类器答案及少量格式/思考 token；截断、超时、解析失败都按 `Unsure` 处理，转人工（无审批人则拒绝），不静默放行；
    - 按模型能力选择最省思考档：支持关闭的模型显式关闭思考（`ThinkingMode::Effort(None)` 或 `Off`），不支持关闭的模型用支持的最低档，不继承会话的高思考档；
    - 输入超过 64 KiB 时转人工；压缩摘要由模型写出，不进分类器输入，压缩后没有真实用户消息可复核时也转人工；
    - **R3 永不由分类器放行**，必须有显式 allow 规则或人工确认；连续 3 次 block 后转人工；
    - 每回合开始时按[模型设置](data-model.md#模型设置)选择一次分类器。未指定独立模型时，使用本回合的主模型和服务商。回合中修改设置不会影响本回合的复核。读取配置失败或找不到指定服务商时，交给用户审批。
    - subagent 的委派与返回检查复用同一分类器（§5，K-090）：委派时按工具审批处理，返回时只警告。

### 7.5 其他场景

- **无头任务（如将来恢复的定时任务插件）**：没有人工审批人，询问一律按拒绝处理；任务创建时由用户一次性批准其规则集（类似「任务级授权」），或使用 `Auto` 让沙箱内安全动作自动运行。
- 与 **OS 沙箱** 的关系：审批决定能不能跑，沙箱决定跑起来之后能碰什么。Ask 和 Auto 使用当前沙箱设置。沙箱关闭或后端不可用时，Auto 不再把 shell 当作已约束动作直接放行，而是交给分类器复核或询问；Beast 不再弹窗但仍受 deny 规则和受保护路径限制（§7.6）。

### 7.6 OS 沙箱（K-097–K-099）

实现跟 Codex（`openai/codex`，`codex-rs`，Apache-2.0，提交 `640a5d9`）同一条路：选出后端，把策略变成要执行的命令，由 helper 进程施加限制后再启动用户命令。借用的策略文件和 Linux 过滤代码在文件头标明来源，仓库根目录 `NOTICE` 有汇总。

三个平台的后端、能做到什么、做不到时怎么说，写在 [`research/os-sandbox.md`](research/os-sandbox.md)。简要：macOS 用 Seatbelt，Linux 用 Landlock + seccomp（bubblewrap 可用时套在外面），Windows 用 restricted token 加 Job Object。

Windows 上，helper 直接从自己的主令牌创建受限令牌，通过 `CreateProcessAsUserW` 启动子进程。探测时，子进程用 `IsTokenRestricted` 检查自身令牌，并通过标准输出返回 `restricted-token`。服务收到标记且进程正常退出才认定沙箱可用。探测结果在进程内缓存，排除故障后需重启 `kithd`。创建进程报 1314 时，错误会列出调用者的 `SeAssignPrimaryTokenPrivilege` 和 `SeIncreaseQuotaPrivilege` 状态。

重解析点加固（K-181）：可写根上的写入 ACE 是可继承的，设置 DACL 时会向下传播并跟随符号链接和目录 junction。Windows 不再把共享的 `%TEMP%` 加入可写根，改为使用 Kith 私有临时目录（`<KITH_HOME>/tmp`，无 `KITH_HOME` 时回退到 `%TEMP%\kith-sandbox-tmp`）：helper 启动前先检查该目录不是软链接/junction 或非目录、将其纳入全量可写根扫描，并通过 `CREATE_UNICODE_ENVIRONMENT` 将子进程的 `TEMP` / `TMP` 指向该目录；受限令牌合成 SID 也从 `S-1-5-21-19841984-1-1-1` 升至 `S-1-5-21-19841984-1-1-2`，使旧版本留在共享 `%TEMP%` 上的 ACE 自动失效。helper 赋权之前扫描每个可写根（`kith_sandbox::reparse`），根内只要有符号链接或 junction 解析到所有可写根之外（例如指向 `C:\Windows` 或网络共享），就拒绝启动命令并返回该路径；只指向可写根内部的链接允许运行。目标暂时不可达（如离线 UNC junction）的链接按词法解析目标判断，不能因 `canonicalize` 失败就放行；读不了的子目录、超过扫描深度、或任一根都无法规范化时同样 fail-closed 报错（条目在扫描中途消失除外）。可写根本身受策略信任并先解析（私有临时目录本身除外，若为链接直接拒绝）。探测不扫描。残留：硬链接和非名称替换型重解析点不检测；扫描与授予之间仍有需要并发写权限者才能利用的 TOCTOU 窗口。

开启沙箱时，Windows 若找不到 helper、探测失败或无法生成策略，`shell` 就阻止命令并报告原因。macOS 和 Linux 在这些情况下仍执行命令并标明 unavailable。三个平台都不会在受限启动失败后改用无沙箱方式重跑命令。

可写根：项目目录、会话工作目录、平台临时目录（Unix 为系统临时目录及 `/tmp`、`/dev/shm`、`/private/tmp`；Windows 为 Kith 私有 `<KITH_HOME>/tmp`）。掩码路径（仅 bwrap 和 Seatbelt）：`KITH_HOME`、`KITH_DATA_HOME`、`~/.ssh`、`~/.aws`、`~/.azure`、`~/.kube`、`~/.config/gh`、`~/.config/gcloud`。一般情况下，掩码路径是可写根的祖先时就跳过该掩码。对无项目会话的默认目录，Seatbelt 和 bubblewrap 仍隐藏 `KITH_HOME`，只开放当前工作目录。

Git 写入（K-210）：`shell` 可以在项目里创建和切换分支、暂存和提交。Seatbelt 禁止写入项目的 `.git/hooks` 和 `.git/config`，bubblewrap 将这两处已有路径挂为只读；Windows restricted token 在赋权后对已存在的 `.git/hooks` 和 `.git/config` 附加显式 NTFS 拒绝写入/删除 ACE，对 `.git` 附加不可继承的拒绝 `FILE_DELETE_CHILD | DELETE | WRITE_DAC | WRITE_OWNER`，且可写根授予的写入 ACE 不含 `FILE_DELETE_CHILD`（普通子文件仍通过继承的 `DELETE` 正常增删，但无法经项目根重命名或删除 `.git`）。仅单独使用 Landlock 时没有这两处单独的写入限制。`edit` 和 `write` 对整个 `.git` 的保护仍按 §7.2 执行。

网络：`sandbox.network = "restricted"` 时，Linux 拒绝 IP 的 connect 等调用但保留 `AF_UNIX`；macOS 拒绝 `network*` 但保留 unix socket。`enabled` 时允许 IP。Windows 在 restricted 下不声称已经限制网络。

开关：

- 全局 `config.toml` 的 `[sandbox] enabled` 与 `network`。缺文件或缺字段时 `enabled = true`、`network = "enabled"`。
- 项目列 `projects.sandbox_override` 为 `NULL`（继承）、`on` 或 `off`。Ask 和 Auto 优先使用项目覆盖，没有覆盖就用全局。全局关、项目开，则开；反过来则关。
- `GET/PUT /v1/config` 读写全局。`PATCH /v1/projects/{id}` 的 `sandbox` 取 `inherit` / `on` / `off`。
- 设置页自动保存全局开关和网络设置。默认模式为 Beast 时两项置灰，原设置保留。项目覆盖立即 `PATCH`。桌面和 Web 同一套视图。
- CLI：`kith sandbox`、`kith sandbox set on|off`、`kith sandbox network restricted|enabled`、`kith project sandbox ID [on|off|inherit]`。`kith doctor` 多一项 sandbox：开且探测成功为 Ok，关掉或机制不可用为 Warn。
- `shell` 输出第一行是状态，例如 `[sandbox] on (linux landlock+seccomp, read-all write-limited, network restricted)`、`[sandbox] off`、`[sandbox] unavailable (...); command ran without OS sandbox`。状态不声称没有施加的限制。

Beast 在权限判断时关闭本次调用所用的沙箱副本，不改动全局设置、项目覆盖或其他会话。切回 Ask 或 Auto 后，后续调用按原设置执行。`ToolContext` 的默认沙箱是关，避免既有单测被套进沙箱；kithd 在创建会话、每个 turn 开始、保存配置和修改项目覆盖时，把生效策略写进与 `Agent` 共享的槽。

helper 由 `kithd` 或 `kith` 在解析自己的命令行之前认领 `--kith-sandbox-helper`。限制施加在 helper 进程里，探测也是子进程，避免 Landlock 粘在 kithd 上。探测说可用、真正启动时失败，则把错误返回，不悄悄改成无沙箱。

**插件和 MCP 子进程（K-180）**：`ProcessPlugin::activate` 启动的每个子进程——进程插件、本地 `stdio` MCP server、以及内置的 MCP HTTP 适配器——都经 `kith_sandbox::plan_plugin` 按与 `shell` 相同的策略启动。插件进程跨项目共享（§9.5），所以策略只取全局 `[sandbox]` 开关与网络设置，不看项目覆盖；可写根是所有已登记项目根、共享 workspace 目录、插件自身目录和临时目录。全局 MCP server 的配置目录是 `KITH_HOME` 本身：进程在那里运行（cwd）但不可写，`.kith/mcp.json` 的项目级 server 才可写自己的 `.kith/` 目录。`KITH_HOME` 不再整树隐藏（否则插件目录和其中的可执行文件都读不到）：掩码保留 `credentials`、按 `kith_paths::data(home)` 推导出的数据库目录（`KITH_DATA_HOME` 可改位置）、`providers.toml`、`config.toml`、`state/remote.json` 和 `~/.ssh` 等凭据目录，bubblewrap 和 Seatbelt 在掩码之后把可写根重新绑回去；Landlock 与 Windows restricted token 不执行读掩码，状态行如实标 `read-all write-limited`。所有项目根的 `.git/hooks` 与 `.git/config` 仍是只读（K-210，在支持的子路径后端上）。网络跟随全局设置：`restricted` 下子进程只能连 unix socket；MCP HTTP 适配器例外，始终允许网络且可写根只剩临时目录，其凭据与出站代理配置在未受限的 `kithd` 父进程中预先解析后再传入适配器，适配器子进程内无需读取 `credentials/` 或 `config.toml`。子进程不继承 `kithd` 的完整环境：只透传基础变量（`PATH`、`HOME`、`USERPROFILE`、`TMPDIR`/`TEMP`/`TMP`、`LANG`、`LC_ALL`、`TZ`，Windows 额外透传 `SystemRoot`、`COMSPEC`、`PATHEXT`、`APPDATA`、`LOCALAPPDATA`）和 MCP 配置声明的凭据名对应的值。开关关闭时行为与接入前基本一致（状态行是 `[sandbox] off`）；Windows 上开启沙箱但 helper 缺失或探测失败时插件被阻止启动（K-224 的规则），macOS / Linux 上按 `unavailable` 标明后照旧运行并写日志警告。沙箱状态存在 `PluginSummary.sandbox`（`GET /v1/plugins`），`kith plugin list` 行尾显示，只有进程真正运行时才有值。已经运行的进程保持启动时的策略，改设置后重启插件（`kith plugin reload`）或重启 `kithd` 才生效；项目根的增删会同步进策略快照（新建会话、添加或删除项目时刷新），对之后启动的进程生效。

**后台 shell（K-179）**：`shell` 的 `background: true`、前台超时后转入后台的进程，以及 `shell_job` 读/查/停的那一个进程，都由同一个 `ShellTool` 经 `plan_shell` 启动，沙箱策略、风险判定（`assess` 不区分前台或后台）和状态行与前台完全一致；后台不放宽风险级别，也不因为脱离回合就绕过沙箱。回合被用户停止时语义不同：正在跑的前台命令被礼貌请求退出、超时后强杀并报告 stopped，不转入后台继续跑。`timeout_ms` 钳制在 3,600,000ms 以内。前台捕获与后台内存窗口都只保留有限字符（每路 120,000 / 30,000），截断会如实标注；命令与输出在写入内存窗口、溢出文件和事件之前脱敏（与工具结果同一套规则，跨读分片按 UTF-8 增量解码携带尾字节）。注册后台任务或前台超时转入后台时，此前已产生的内存输出会在 `ShellJobStarted` 之后、后续实时输出与 `ShellJobFinished` 之前按序一次性补发（由单任务 `notify_lock` 串行化），实时事件与内存窗口统一保留首次 stderr 的 `[stderr]` 标记。`shell.log` 的 16 MiB 单会话上限跨 `kithd` 重启累计计算，删除会话时一并清理。每个会话最多保留最近 64 个已结束任务（运行中不修剪）。`shell_job` 的 `read` / `status` 是 R0（`Risk::ReadOnly`），`stop` 是 R2（`Risk::Exec`，动作 `shell.job`）。

---

## 8. 工具接口

```rust
#[async_trait]
pub trait Tool: Send + Sync {
    fn spec(&self) -> ToolSpec;                       // name, description, JSON Schema, read_only
    fn assess(&self, input: &Value, ctx: &ToolContext)
        -> Result<ActionAssessment, ToolError>;       // 纯函数: action/resource/risk/summary
    async fn call(&self, input: Value, ctx: &ToolContext)
        -> Result<ToolOutput, ToolError>;             // 可恢复错误用 Ok(ToolOutput::err)
}
```

- `ToolContext`：会话 ID、工作目录和项目根、取消令牌、read-before-write 记录、todo 列表、提问通道、沙箱运行时（字段见 `kith-tools/src/tool.rs`）。后续补 `emit_progress`（`ToolCallOutput` 流式输出）。
- 命名：内置工具无前缀（`read`、`write`…）；插件工具由 registry 加命名空间 `plugin_id.tool`（避免冲突，Goose 同做法）。
- **内置工具集**（先小而锋利，Pi 只有 4 个）：`read`、`write`、`edit`（精确替换，歧义即报错）、`glob`、`grep`（进程内 ripgrep 引擎）、`shell`；M1 追加 `web_fetch`、`todo`、`task`（subagent）、`ask_user`；`apply_patch` 视模型表现再定；M4 追加 `web_search`（K-178，已实现）和后台 shell（K-179，已实现：`shell` 增加 `background: true`，新增 `shell_job`），LSP 语义导航暂不加（2026-12-11 Johnny 决定，难度大）。
- **`web_search`（K-178）**：输入查询返回标题、URL 和摘要列表，输出上限 20,000 字符，超出落临时文件。搜索服务商先做 Tavily，`SearchBackend` trait 留出多后端扩展（2026-12-17 Johnny 决定）；key 取 `TAVILY_API_KEY`（环境变量或 `api-keys.toml`），无 key 时工具不注册，key 不进日志和上下文。出站经 `assess`（动作 `net.search`，R2）与权限引擎；结果 URL 走 `web_fetch` 同一套 URL 校验、SSRF 拒绝清单和域名白名单，搜索 API 端点本身做 DNS 解析后检查与地址固定、不跟随重定向。
- 输出约束：每个工具有输出上限与截断提示；二进制/大文件拒绝并建议用法。
- `read` 之前不得 `edit/write` 已存在文件（记录 mtime，写前校验，防止覆盖用户期间的修改）——M0 实现。
- 文件改动检查点（K-140）：主循环在执行 `write` / `edit` 之前抓取该 turn 内首次被修改文件的原内容与写后 SHA-256 存入 `checkpoints` / `checkpoint_files`；回退只恢复文件并保留对话历史，先校验磁盘内容与 Git 暂存区状态，遇到外部改动整次中止且不覆盖。
- 工具结果 = 对模型的字符串 + 可选结构化 `details`（供 UI 渲染 diff、表格），后者不进模型上下文。

---

## 9. 插件系统（热插拔）

### 9.1 插件能做什么

通过 `Plugin::activate() -> Contributions` 贡献：**工具**、**hooks**（`SessionStart/UserPromptSubmit/PreToolUse/PostToolUse/PreCompact/SessionEnd`；只能收紧权限，不能放宽）、**MemoryProvider**。宿主通过 `HostApi` 向插件暴露受控能力（KV 存储、发起 session 等），一切受 `Capability` 授权约束（`FsRead{paths}`、`Network{hosts}`、`SpawnSessions`、`DesktopControl`…）。

### 9.2 实现方案对比

| 维度                                                  | A. WASM component（wasmtime + WIT）                           | B. 子进程 RPC（stdio JSON-RPC）                   | C. 动态库（cdylib / libloading）                                     |
| ----------------------------------------------------- | ------------------------------------------------------------- | ------------------------------------------------- | -------------------------------------------------------------------- |
| 隔离                                                  | **强**（线性内存隔离 + WASI 能力模型，默认无 fs/net）         | 中（OS 进程隔离；权限靠 OS/沙箱）                 | **无**（同进程，崩溃/内存破坏拖垮 kithd）                            |
| 热插拔                                                | 好（实例化/丢弃实例，毫秒级）                                 | 好（启停进程，百毫秒级；崩溃自动重启）            | **差**（Rust 无稳定 ABI；`dlclose` 卸载不安全；需 abi_stable/C ABI） |
| 能否用 OS 能力（浏览器/桌面控制、截屏、辅助功能 API） | **不能**直接用，只能经宿主导入函数                            | **能**（它就是普通进程，权限由用户授予）          | 能                                                                   |
| 开发体验                                              | WIT 工具链新；`wasm32-wasip2` 生态仍在成熟，很多 crate 不能编 | **最简单**：任何 Rust 二进制；可 `cargo run` 调试 | 版本耦合、需同编译器版本                                             |
| 性能                                                  | 近原生，调用有拷贝开销                                        | IPC 开销（对 LLM 工具调用可忽略）                 | 最快                                                                 |
| 分发                                                  | 单个 `.wasm`，跨平台一份                                      | 每平台一个二进制（需签名/公证）                   | 每平台一个库                                                         |
| 跨平台/macOS 签名                                     | 无问题                                                        | 需签名/公证                                       | 更麻烦                                                               |
| 生态                                                  | WIT / component model                                         | 可适配 MCP（stdio）生态                           | —                                                                    |

### 9.3 推荐：同一 `Plugin` trait 下的三种 runtime，按阶段落地

1. **`Builtin`（M1，官方插件）**：编进 kithd 的 Rust crate，走与第三方完全相同的 `Plugin` trait / manifest / 权限路径（吃自己的狗粮）。记忆走这种（已实现，K-067），避免过早引入 IPC。定时任务是可选的办公插件，按 Johnny 的决定**不能做成内置插件**，走进程插件（K-086）。
2. **`Process`（M1–M2，主推第三方 & 需要系统能力的插件）**：stdio 上的 JSON-RPC（schema 由 `kith-plugin-api` 定义，方法 `initialize / tools.list / tools.call / hook.* / shutdown`）。**浏览器/桌面控制必须是进程插件**（要用 OS API）；文档处理（docx/pdf/xlsx）也先走进程插件，因为相关 Rust 库多半无法编到 wasm。MCP 适配器复用插件生命周期：本地 server 是子进程，远程 server 由独立适配器子进程中的 HTTP 客户端连接（§9.6）。
3. **`Wasm`（M5，沙箱化的纯逻辑插件，K-096）**：wasmtime + WIT world `kith:plugin`，默认零权限，能力由 manifest 授权并映射到宿主导入。适合第三方不可信代码、纯计算/文本处理类插件。

**不选动态库**：无稳定 ABI、无法安全卸载（与「热插拔」目标相冲）、无隔离、与 macOS 签名/公证冲突。

### 9.4 热插拔机制

```mermaid
stateDiagram-v2
  [*] --> Installed: install (校验 manifest + api_version)
  Installed --> Active: enable (授予 capabilities, activate())
  Active --> Active: reload (新实例 activate 成功后原子替换)
  Active --> Disabled: disable (drain 在途调用, deactivate())
  Disabled --> Active: enable
  Active --> Failed: 崩溃/超时 (退避重启 N 次)
  Failed --> Active: 重启成功
  Disabled --> [*]: uninstall
```

- 插件目录 `~/.kith/plugins/<id>/plugin.toml`；`notify` 监听变更或 `kith plugin reload <id>`。
- Windows 上运行中的插件会占用自己的目录（工作目录，以及放在目录内的可执行文件），无法直接删除；要先停用或卸载插件，再删目录。
- **原子替换**：新实例 `activate` 成功 → 生成新的 `ToolRegistry` generation → 原子切换；进行中的 turn 持有旧 snapshot，旧实例在在途调用排空或超时后才 `deactivate`。
- 启用与停用：插件可按全局和按项目开启、关闭，非内置插件默认关闭（K-255），见 §9.5。
- 崩溃隔离：进程插件崩溃只让其工具返回 `Unavailable`；指数退避重启；超过阈值标 `Failed` 并通知。
- 安全：manifest 声明 `capabilities`，安装时由 owner 逐项授权（现状是自动授予全部声明的能力，见 K-149）；进程插件首版依赖「权限引擎 + 审批」。`shell` 和插件 / MCP 子进程的 OS 沙箱已实现（K-180，§7.6）。

> **现状（K-084）**：`kithd::plugins` 已实现 `notify` 目录监听（带防抖与目录指纹比对）、turn 起始快照与租约排空、以及空闲与调用期崩溃检测和指数退避自动重启（`RestartPolicy` / `PluginLifecycleEvent`）；按项目开关由 K-158 实现，K-255 起非内置插件默认关闭。

### 9.5 插件开关（K-158，2026-12-11 设计已定；K-255 于 2026-12-21 删除工作模式）

> **状态**：Johnny 于 2026-12-11 确认下面的决定 W1–W7（本文是它们的出处）。K-158a–f 已于 2026-12-11 实现（协议、kithd、CLI、桌面和 Web 界面）；skills 开关（`skill_overrides`，W4）和插件 skills 目录已于 2026-12-21 实现（K-158g），设置页、CLI 与 HTTP 接口都能切换。K-255 删除了编码 / 办公两个工作模式（见 [ROADMAP §2.21](plan/ROADMAP.md)），W2、W6 及依赖工作模式的部分随之作废。

- **无项目会话（K-211）**：按[目录布局](data-model.md#目录布局)创建工作目录（`<KITH_DATA_HOME>/workspace`，K-255 合并了原来的 `workspaces/coding` 和 `workspaces/office`），不登记项目。仅加载全局扩展、全局和会话权限规则，以及已启用的全局记忆。审批不提供项目级授权。文件预览限定在当前工作目录，仍排除 `.git` 和符号链接。
- **没有工作模式（K-255）**：会话不带模式，只有一种行为：以编程为核心、办公能力通过插件兼顾。系统提示词只有一份基础提示词，办公语境由办公插件在 manifest 的 `prompt` 里声明（K-158e）。内置工具始终都在，write / edit / shell 一样。
- **生效规则（W1，三态覆盖）**：`effective = 项目覆盖 ?? 全局覆盖 ?? 关`，非内置插件默认关闭，要在全局或项目里显式开启才生效。每层都是「开 / 关 / 不设置」，不做会话级覆盖。界面是二态开关（K-256）：显示生效值，拨到与继承值不同的值写覆盖、拨回继承值即清除覆盖（回到跟随上一层）；存储仍是三态覆盖层。内置记忆插件 `builtin.memory` 不进这套三态开关。2026-12-13 确认（K-176）：它读写 `[memory] global` 和项目记忆字段，插件页不再另标「由配置文件控制」，见 §12。
- **按需启动（W3）**：每个 turn 开始时算出该会话的生效集合，对还没运行的插件 `ensure_active`；不生效的插件不启动。启动失败不让 turn 失败：这个 turn 不带该插件，会话事件流发一条 `PluginUnavailable` 通知，下一个 turn 再试一次。全局关闭会停掉进程（等租约排空）；项目覆盖关闭只影响该项目的会话，不停进程。
- **快照**：插件快照按插件分片（带 plugin id），turn 开始时只为生效的分片取租约，再并进这个 turn 的 `Agent`。进行中的 turn 保持开始时的快照；开关和项目覆盖的改动从下一个 turn 起生效，不用重启 kithd。
- **零上下文开销**：不生效的插件不贡献工具 schema、提示词段、skills 或 hooks，也不被启动（集成测试用请求体断言验证）。
- **插件提示词段（K-158e）**：manifest 的 `prompt`，或 `initialize` 结果里的 `prompt`（有就覆盖 manifest），单个插件上限 16 KiB（超出截断并标注）。eager 插件和没有工具的插件放在 system prompt 之后（`## Plugin <id>`），on-demand 插件随 `plugin_load` 结果返回。插件自带的 skills 目录还没做：skills 注册表目前在会话加载时建一次，要改成每个 turn 按生效插件合并，和 K-158g 的 skills 开关（W4）一起做。
- **按需加载（W5）**：非 MCP 插件缺省 `load = "on_demand"`（MCP 服务缺省 `load = "eager"`，工具 schema 直接进入 `tools`，用户也可在 `mcp.json` 中显式配置 `"load": "on_demand"` 与 `"description"`；工具粒度自动按需检索见 `K-257`）：system prompt 只有 `# Available Plugins` 清单（插件 id、一句描述、工具名），完整的工具 schema 在模型调用内置 R0 工具 `plugin_load({ name })` 之后才进入后续请求的 `tools`，插件的提示词段随 `plugin_load` 的结果返回。「已加载」由会话历史推出（成功的 `plugin_load` 调用），不单独存储；被压缩掉以后要重新加载。manifest 写 `load = "eager"` 的插件，工具和提示词段直接进上下文。加载会让下一次请求的 `tools` 变化，prompt cache 失效一次，这是预期代价。清单只列有工具的插件；子 agent 只列它的工具白名单里有的插件工具。历史里已不在 `tools` 里的工具调用照原样回放（Anthropic、OpenAI 兼容、DeepSeek 的请求构造有离线测试；Anthropic 要求带 tool_use 的请求必须有 `tools`，Agent 总会带内置工具，所以不会为空）。
- **项目声明的插件（W7）**：项目目录里声明的 MCP server 等（K-087 以后）永不自动启动，必须 owner 显式开启（项目覆盖为开）。
- **入口**：`kith plugin list|enable|disable|reset [--project]`；桌面和 Web 的设置页插件分区；`GET /v1/sessions/{id}/context` 返回下一个 turn 会发给模型的工具、提示词段、skills 和粗略 token 数，并拆出系统提示词、规则、技能、记忆、插件清单、内置工具、MCP 与插件工具、工具调用、压缩摘要和对话。读取前会刷新规则、技能和记忆，不依赖上一回合是否已经跑过。
- **存储**：见 [data-model.md](data-model.md) §6.1。

### 9.6 MCP

> 现状：已实现（K-087）。本地 stdio、Streamable HTTP 和旧式 HTTP+SSE MCP server 已接入插件宿主；支持全局配置和须显式开启的项目声明。OAuth 授权暂缓（K-156）。

- **定位**：MCP 只作为**可选适配**，不是内部协议（§1.2）。内部插件协议由 `kith-plugin-api` 定义（能表达 hooks、记忆和能力声明）；本地 MCP server 运行在子进程，远程 server 由适配器子进程中的 HTTP 客户端连接，两者共用插件生命周期和开关，工具按 §8 的规则加命名空间。
- **用途**：让 Kith 直接用现成的 MCP server 生态（编码相关的代码索引、Git、数据库，以及办公相关的各种服务），不必为每个服务写插件。
- **开关**：每个 MCP server 有自己的启用状态，可按全局和按项目开启、关闭（§9.5）。关闭的 MCP server 不被启动，它的工具 schema 不进 LLM 上下文。
- **权限**：MCP 工具同样经过 `assess` 和权限引擎；风险不低于 R2（外部进程、可能联网）。
- **配置**：全局和项目各用一份 `mcp.json`，位置见[目录布局](data-model.md#目录布局)。`mcpServers` 的每个键是独立的服务 ID。全局服务默认开启（可通过全局或项目开关显式关闭）；项目服务在插件宿主中使用 `project_mcp.<project-id>.<id>`，仅所属项目可见，默认关闭且须在该项目显式开启。`headers` 与 `env` 中仅填写凭据名，保存与解析时拒绝明文令牌或空白字符。项目 stdio 进程在项目根目录启动，全局进程在用户目录启动。
- **更新**：全局文件由目录监听器和插件刷新流程读取。项目文件在扫描项目时读取。设置保存前检查文件是否已变更、校验完整配置并用临时文件替换，然后刷新对应服务。按服务比较配置，只有改动或删除的服务才替换或移除实例。已开始的回合继续使用原快照。解析失败时保留上次有效配置并记录警告。
- **传输与凭据**：有 `command` 时默认 stdio，有 `url` 时默认 Streamable HTTP。也可显式指定 `type` 为 `stdio`、`http` 或 `sse`。`env` 和 `headers` 的值是凭据名称，先查 kithd 环境变量，再查 `credentials/api-keys.toml` 的 `[keys]`。`staticHeaders` 仅用于非敏感固定值。HTTP 不跟随重定向，旧式 SSE 的 POST 地址须与服务 URL 同源。
- **工具**：可选字段有 `description`、`workModes`、`load` 和 `prompt`，规则见 §9.5。每个服务只声明提供工具的能力。子进程退出或远程连接断开后，由插件监督机制尝试恢复。远程调用超时不会自动重放。

下面一份文件同时声明本地和远程服务。将示例命令和地址换成实际值。

```json
{
    "mcpServers": {
        "local": {
            "command": "example-mcp-server",
            "args": ["--stdio"],
            "env": { "SERVER_TOKEN": "MCP_TOKEN" }
        },
        "remote": {
            "type": "http",
            "url": "https://example.com/mcp",
            "headers": { "x-api-key": "MCP_API_KEY" },
            "staticHeaders": { "x-client-name": "kith" }
        }
    }
}
```

### 9.7 Skills

> **现状（K-141、K-158g 已实现）**：`kith-core::extensions`、`kithd`、`kith chat` 与 `kith-ui` 命令面板已实现 skills（按需加载全文）、`agents/*.md` 自定义 subagent 与 `commands/*.md` 斜杠命令；skills 全局 / 项目开关已可用（设置页、`kith skill` 与 HTTP 接口），关闭的 skill 连名称和描述都不进上下文；插件自带的 `skills/` 目录在插件生效时加载（K-158g）。

- **定义**：skill 是一份带 frontmatter（名称、描述、适用场景）的 Markdown 说明，告诉模型怎样完成某类工作（例如某个项目的发布流程、某种文档的写法）。它不是代码，也不带来新的执行能力；模型需要时通过内置只读工具 `skill` 读取全文。
- **位置**：全局从 `<user_home>/.claude/skills`、`<user_home>/.agents/skills`（仅 skills，只读兼容）与 `<KITH_HOME>/{skills,agents,commands}` 加载，项目级从 `<project>/.kith/{skills,agents,commands}` 加载并只读兼容 `.agents/skills` 与 `.claude/{skills,agents,commands}`；同名优先级（低到高）`~/.claude` < `~/.agents` < `KITH_HOME` < `<project>/.claude` < `<project>/.agents` < `<project>/.kith`，插件自带的 `skills/` 最后加载。
- **进入上下文的方式**：平时只把名称和一句描述放进 system prompt 的 `# Available Skills` 段（§4.3），模型决定用到时调用 R0 只读工具 `skill({ name })` 按需加载全文（不触发项目外路径审批）。
- **斜杠命令**：`commands/*.md` 由 `kithd` 在 `send_message` 服务端统一展开（支持 `$ARGUMENTS` 占位符），`kith chat`、桌面与 Web 输入框及命令面板共用同一展开逻辑。
- **开关**：skills 默认启用，可按全局和按项目开启、关闭（§9.5，K-158），存储同 W1 的覆盖层；设置页是二态开关，拨回继承值即清除覆盖（K-256）。关闭的 skill 连名称和描述都不进上下文。
- **与记忆、项目指令的区别**：项目指令（`AGENTS.md` / `CLAUDE.md`）每次会话都加载；记忆是事实；skill 是可复用的做法，按需加载。

---

## 10. LLM Provider 抽象

```rust
#[async_trait]
pub trait Provider: Send + Sync {
    fn id(&self) -> &str;                       // "anthropic" | "openai" | "ollama" ...
    fn models(&self) -> Vec<ModelInfo>;         // context_window, max_output, tools/images/thinking 能力
    async fn stream(&self, req: ChatRequest) -> Result<ProviderStream, ProviderError>;
}
// ProviderEvent: TextDelta | ThinkingDelta | ToolCall{id,name,input} | Usage | Done(EndTurn|ToolUse|MaxTokens)
```

- **core 只认归一化的流**：适配器负责把各家 SSE（含工具调用 JSON 分片）缓冲成完整 `ToolCall`；core 不感知厂商差异。
- **图片输入（K-150）**：用户消息可带 `ContentBlock::Image`（base64）。OpenAI Chat Completions 适配器编码成 `image_url` 的 data URL 内容块，Anthropic Messages 编码成 `image` / `base64` source，Responses 编码成 `input_image`。每条消息最多 4 张、每张解码后不超过 10 MB，支持 PNG / JPEG / GIF / WebP。模型 `capabilities.images` 不支持或未知时界面阻止添加并显示提示。
- CLI 接受 `provider/model` 简写，配置和会话协议分开保存服务商和模型 ID，见 [数据模型 §7](data-model.md#7-owner-配置configtoml)。
- 每轮开始时读取当前模型的思考设置，见 §10.2。思考过程的显示方式见 §14.3。
- 思考内容只回传给生成它的服务商和模型，跨模型切换时跳过。
- 错误归一：`ContextOverflow`（触发压缩恢复）、`RateLimited(retry_after)`、`Auth`、`Transport`。
- 计费/用量：`Usage` 事件累计到会话和项目，并写入 `usage_records`（含 `cost`）；快照、`GET /v1/usage` 和 CLI 可查看。缓存命中率按 `cache_read_tokens / input_tokens` 计算，缓存写入计入输入但不算命中。
- 首批适配（**已决定，Q2**）：**Anthropic Messages**、**OpenAI-compatible Chat Completions**、**DeepSeek**；后续 Gemini。
    - 已实现：OpenAI-compatible（`provider/openai_compat`，含 SSE 解析、工具调用分片归并、`Quirks` 厂商差异表）和 **DeepSeek**（`provider/deepseek.rs`，基于前者，密钥读环境变量 `DEEPSEEK_API_KEY`，可选 `DEEPSEEK_BASE_URL`）。
    - 已实现：**Anthropic Messages**（K-046：流式、工具调用、`thinking` 签名与 `redacted_thinking` 回放）。
    - DeepSeek 要点（2026-12-06 对照官方文档核实，<https://api-docs.deepseek.com/>）：Base URL `https://api.deepseek.com`；模型 `deepseek-flash`、`deepseek-v4-pro`（均 1M 上下文）；思考模式默认开，`thinking` 与 `reasoning_effort` 控制；**带 `tools` 的请求必须把此前所有 assistant 轮次的 `reasoning_content` 原样回传**，否则 400——适配器通过 `Quirks.reasoning_replay = WhenToolsPresent` 实现，agent 在历史里保留 `Thinking` 块；`user_id` 字段用于按终端用户隔离缓存；用量含 `prompt_cache_hit/miss_tokens` 与 `reasoning_tokens`。`reasoning_tokens` 已加入 `Usage`（`serde(default)`，向后兼容）。
- 密钥从进程环境变量或 `<KITH_HOME>/credentials/api-keys.toml`（0600）读取，不进 SQLite，也不写进 `providers.toml`；系统钥匙串还没做。没有 provider 文件时，`kithd` 看到 `ANTHROPIC_API_KEY`、`DEEPSEEK_API_KEY` 或 `OPENAI_API_KEY` 就自动选用对应提供商，`KITH_MODEL` 可覆盖默认模型（变量一览见 [reference.md](reference.md) §4）。有文件时只认文件，格式是提供商条目加环境变量名，例如：

    ```toml
    default = { provider = "deepseek", model = "deepseek-flash" }
    [providers.deepseek]
    kind = "deepseek"
    api_key_env = "DEEPSEEK_API_KEY"
    default_model = "deepseek-flash"
    ```

    启动时再把密钥放进环境：`DEEPSEEK_API_KEY=... just kithd`。

- `FakeProvider` 用于单测与离线 demo。

### 10.1 聚合 provider（K-160–K-164，2026-12-11 决定）

> 现状：K-161 已接入 Command Code 预设、按模型选择协议和动态模型列表；Johnny 反馈试用没有问题。OpenRouter 与 OpenCode Zen / Go 仍未实现。

- **为什么要做**：Command Code、OpenRouter、OpenCode Zen / Go 这类聚合服务用一个 key 提供很多模型，而且按模型区分协议。Command Code 的 Claude 模型走 `/provider/v1/messages`，其他模型通常支持 `/provider/v1/chat/completions`；部分模型同时支持两种接口。OpenRouter 的所有聊天模型都能走 chat completions。Zen 和 Go 的文档说其他协议也能用（由 Console 转换），尚未实测。（2026-12-11 调研，来源是各家文档和实际的 `GET /models` 响应。）
- **预设表 `ProviderPreset`**（编译进二进制的常量表），一行一个聚合商：id、显示名、`api_key_env`、各协议的 base URL、模型列表地址和解析方式（Command Code 的 `supported_endpoints`、Zen / Go 的 `api` / `recommended_api`、OpenRouter 的 `endpoints`）、额外 header（OpenRouter 的应用标识、Go 的 `x-opencode-session`）、Messages 协议的鉴权头（`x-api-key` 或 Bearer）、路由方式（按模型选协议，或只走 chat）。
- **配置**：`providers.toml` 里 `kind = "aggregator"` 加 `preset = "commandcode"`；可用 `[providers.x.models."id"] protocol = "messages"` 覆盖单个模型的协议。密钥仍只放 `api-keys.toml` 或环境变量。
- **路由**：`AggregatorProvider` 实现 `Provider`，内部持有 `OpenAiCompatProvider` 和 `AnthropicProvider`，一个 key 供两个适配器用。按模型选协议的优先级：配置覆盖 > 动态模型列表里的协议信息 > 内置目录 > 预设默认（chat）；同时支持两种协议时选 chat。CLI 简写为 `provider/model`，按第一个 `/` 切分，所以 `commandcode/deepseek/deepseek-v4-flash` 的模型部分是 `deepseek/deepseek-v4-flash`（K-160 放开 `/` 的校验）。
- **动态模型列表**：拉取预设的模型列表地址（Command Code 的 `GET /provider/v1/models` 不需要鉴权），缓存到 `$KITH_DATA_HOME/cache/models/<id>.json`，TTL 24 小时；拉取失败用缓存，再不行就允许手动输入模型 ID。设置页下拉显示模型并标出协议，可手动刷新。
- **鉴权**：Command Code 使用 `Authorization: Bearer <key>`；Anthropic 适配器支持 Bearer 和 `x-api-key`，Command Code 的 Messages 路由使用 Bearer。预设可声明会话请求头（`ProviderPreset.session_id_header`，Command Code 为 `CommandCode-Session-Id`，chat 与 messages 均发送）：对话轮次复用当前会话 ID，自动审批分类器使用 `<session_id>:auto`，连接测试、标题生成、压缩和记忆提取等无会话请求每次生成新的 UUID v4。传入的 ID 去掉首尾空白后须为 1–256 字节的可打印 ASCII，否则也生成新的 UUID v4（K-268）。
- **models.dev**：2026-12-11 决定不依赖 models.dev（各家自己的 `/models` 已带协议信息，少一个外部依赖）。2026-12-14 改为在构建时用 models.dev 的数据生成内置模型目录的快照，运行时仍不访问它，见 §10.2。
- **不做**：聚合 provider 的 Responses API 路由（Command Code 的模型都能走 chat，Zen / Go 的转换是否可用要实测后才决定；OpenAI ChatGPT 订阅登录使用独立的 Responses 适配器，见 §10.2）；Zen / Go 的 Console device OAuth（只用 API key）；Command Code 的 ZDR 开关（以后可加 `zdr = true`，对应 `x-cmd-zdr: 1`）。
- **任务**：K-160 模型 ID 允许 `/`；K-161 聚合 provider 基础加 Command Code 预设（含 Claude 和动态模型列表）；K-163 OpenRouter；K-164 OpenCode Zen / Go。K-162 已并入 K-161。

### 10.2 思考模式与模型目录（K-177，2026-12-13 确认，2026-12-14 补充）

> 决定见 [ROADMAP §2.6](plan/ROADMAP.md)，接口调研见 [thinking-effort.md](research/thinking-effort.md)。

- **适配器**：继续用 Kith 自己写的 provider 适配器，不引入第三方 LLM 客户端库。
- **推理能力描述**：`ModelInfo.capabilities.reasoning` 描述每个模型的推理能力。形态有三种：不支持、开关（toggle）、档位列表加默认档（含 `none`）。适配器把用户的选择映射成实际请求参数，不做统一档位。
- **档位词表**：`none / minimal / low / medium / high / xhigh / max` 七档。默认档可以是 `none`。`any` 表示接受任意档位（例如 OpenRouter 的 `reasoning.supported_efforts` 为 null），不展开成列表。`max` 不总等于 `xhigh`，档位缺失时不静默映射到相邻档位。
- **能力三态与来源**：每项能力（推理、工具、图片、fast 等）是三态：未知（Unknown）、支持（Supported）、不支持（Unsupported），并记录来源：`api`（服务商接口）、`catalog`（内置目录快照）、`patch`（Kith 补丁）、`user`（用户覆盖）。未知在行为上按不支持处理：请求里不发推理参数，选择器不显示该选项；但内部与「确认不支持」分开，界面可以提示能力未知，用户可以手动设置，覆盖后来源为 `user`。动态模型列表的取值顺序：接口给的信息 → 内置目录（含补丁）→ 未知。用户覆盖优先于其他来源。接口明确说不支持时隐藏选项，只有省略的字段才查目录。
- **模型身份**：一个模型由 `(provider, model id)` 确定，配置和协议里 provider 与 model 分成两个字段保存，不拼成一个字符串，因为 Command Code 等的模型 id 本身带 `/`。官方 OpenAI 的 `gpt-6-luna` 与 Command Code 的 `gpt-6-luna`（或 `openai/gpt-6-luna`）是两个不同条目。OpenAI 的 API key 与 OAuth（ChatGPT 订阅登录，K-182）是同一个 `openai` provider 的两种鉴权方式，不是两个 provider；两者可用的模型集合可能不同，条目可以标「仅 oauth」或「仅 api key」。会话记住模型选择时存 `{provider, model}`。alpha 阶段不做数据迁移。
- **目录条目**：按 `(provider, model id)` 建键。条目可以用 `base` 继承一个规范条目，只写这个服务商那里不同的字段；表合并，数组替换。协议属于条目（`messages` / `chat` / `responses`），不属于服务商，例如 Command Code 的 Claude 走 `/messages`，按 Anthropic 的思考参数映射。条目还可以声明：上下文和输出上限、采样参数限制（例如某些情况下拒绝 `temperature` / `top_p`）、关闭思考时请求里要发的值（各模型不同）、`compatibility`（推理内容字段、输出上限字段名等 OpenAI 兼容差异）、`extra_body` 透传，以及思考强度以外的选项（例如部分服务商的 fast 模式）。
- **目录数据来源**：内置目录用 [models.dev](https://models.dev) 的数据（MIT）做种子。纯 Rust 的 `just xtask catalog sync` 读 models.dev 的固定提交，只保留 Kith 支持的服务商和聊天类模型，转成 Kith 自己格式的 TOML（`crates/kith-core/catalog/<provider>.toml`），记下 `generated_from`（来源提交和日期），用 `include_str!` 编译进 kithd。同步脚本和快照在 K-177 同一个 PR 里交付，`NOTICE` 加上 models.dev 的 MIT 声明。运行时不访问 models.dev。Kith 只取 models.dev 的事实，字段形状按本节设计；models.dev 停更、改格式或没有及时同步时，停掉同步、直接维护 Kith 自己的目录和补丁即可。
- **三层叠加**：models.dev 快照 → Kith 补丁 TOML（自己确认或实测过的条目）→ 用户在 `config.toml` 里的设置。后一层按字段覆盖前一层。中转服务商在 models.dev 里的推理信息多是从底层模型复制的，不是实测，来源标 `catalog`，用户可以覆盖。
- **勾选启用**：Command Code、OpenRouter、OpenCode Zen / Go 这类模型很多的服务商，拉取模型列表后在设置页列出，由用户勾选要真正使用的模型。只有启用的模型出现在输入框旁的选择器里，也只有它们能作为默认模型。启用的模型可以编辑：推理能力覆盖（尤其是未知的）、上下文和输出上限、fast 模式等。启用列表和覆盖写在 `config.toml`，按字段合并，用户没改的字段继续跟随目录更新，目录随版本更新时不会冲掉用户的设置。
- **自定义服务商**：在 `config.toml` 里配置协议（OpenAI 兼容 / Anthropic）、`base_url`、API key 环境变量和模型列表，每个模型可配上限、能力和推理描述。内置服务商的模型和能力来自内置目录，用户只填 API key 或登录，需要时再勾选和覆盖。
- **`base_url` 规范化**：去掉首尾空白，主机名转小写，只去掉一个尾部 `/`；拒绝空白和控制字符、带 `user:pass@` 的地址、带 query 或 fragment 的地址，并限制长度。loopback 和局域网地址允许 `http`，其他地址用 `https`。
- **`/models` 错误**：只按 HTTP 状态码分类（401 / 403 鉴权、404 路径、429 限流、5xx 服务端），不解析响应正文里的文字。
- **选择器**：输入框旁的选择器只显示当前模型真实支持的选项，选择按模型记住，没选过用模型默认，不设全局档位。模型显示成「gpt-6-luna · OpenAI」「gpt-6-luna · Command Code」，区分不同服务商下的同名模型。
- **测试**：目录查找与继承、三态与来源、覆盖不被目录更新冲掉、七档序列化与 `none` 默认和 `any`、`(provider, model id)` 身份与含 `/` 的 id、勾选启用、自定义模型配置、各协议的请求映射、未知时不发推理参数、`base_url` 规范化和 `/models` 错误分类。
- **OpenAI ChatGPT OAuth（K-182）**：按 OpenAI 官方「Sign in with ChatGPT」开源应用说明（<https://developers.openai.com/siwc/token-sharing-open-source>）实现公开客户端 PKCE 授权码流程与动态客户端注册。授权、回调监听、JWKS 验签、`GET https://api.openai.com/v1/models` 列表获取、令牌自动续期（带文件锁防并发重复刷新与 401 强制刷新重试）和登出撤销都留在 `kithd`；令牌与注册信息保存在 `<KITH_HOME>/credentials/oauth/openai.json`（0600），客户端只拿到授权链接和账号邮箱。请求走自写的无状态 Responses 适配器（`crates/kith-core/src/provider/responses.rs`，`POST https://api.openai.com/v1/responses`，`store = false`，支持加密推理块同源回放与工具调用）。桌面设置页与 `kith auth login` 打开浏览器授权，无浏览器或远程 `kithd` 可用 `kith auth login --no-browser` 打印链接与 SSH 端口转发命令；Web 设置页展示登录状态并支持退出登录。登出或刷新失效后不会静默回退到 `OPENAI_API_KEY`，须在设置页重新登录或显式保存 API key 切换。

---

## 11. 数据模型与存储

### 11.1 选型

**SQLite（WAL，rusqlite bundled）**：单机、零运维、事务、FTS5。一个 kithd 只服务它的 owner，规模很小，不需要多实例或 HA。迁移由 `kith-store::MIGRATIONS` 顺序管理；预发布阶段不做迁移，规则见 [AGENTS.md](../AGENTS.md) §3。kithd 启动时检查已有数据库是否缺少当前 schema 的表或列，缺少就退出并给出一条简短的版本不一致提示（带数据库路径和缺失的表或列，不建议删除任何文件），而不是在请求时报 `no such column`（K-166）。

### 11.2 表与配置

- 数据模型是**单一 owner → 会话（项目可选）**，记忆分全局 / 项目两层。表结构说明、`config.toml` 的键和目录布局见 [data-model.md](data-model.md) §4、§7、§8，schema 本身是 `crates/kith-store/migrations/0001_init.sql`。
- 会话是**追加式 entry 树**：压缩、分叉、切换权限模式都是追加 entry，不改旧记录（§6）。
- 配置分三个文件：`config.toml`（owner 配置，会话创建时读取并保存快照）、`providers.toml`（provider 条目和环境变量名）、`api-keys.toml`（API key，0600）。设置页保存 provider 后，kithd 立即从磁盘重建注册表；已加载的会话通过按当前注册表解析的 provider 句柄，在下一次模型调用时用上新配置，不需要重启（K-165）。
- 这三个文件的读改写与 provider 注册表重建统一在一把按 `KITH_HOME` 划分的配置写锁里（`kithd::with_config_lock`）：owner 配置保存、provider 保存 / 删除、模型刷新、OAuth 刷新和 `api-keys.toml` 写入都排队进行，不会丢失更新；注册表在同一个临界区内重建并生效，旧快照不会覆盖新注册表（K-259）。
- 客户端保存 owner 配置时提交 `{ previous, config }`：`previous` 是它上次从 `GET /v1/config` 读到或最近一次保存得到的完整配置，与磁盘不一致时返回 409（`error-conflict`），由用户刷新后重试。CLI 和界面都按这个约定发送（K-259）。
- 密钥只从环境变量或 `api-keys.toml` 读取，不进 SQLite，也不写进其他配置文件（§10）。
- 项目级配置（项目目录里的覆盖文件）本期不做。

---

## 12. 两层记忆

```mermaid
flowchart BT
  G["全局记忆<br/>(个人偏好、常用工具、跨项目习惯)"]
  P["项目记忆<br/>(项目约定、架构决定、踩过的坑、常用命令)"]
  G --> M["合并: 项目 > 全局<br/>(窄层覆盖宽层)"]
  P --> M
  M --> S["system prompt 记忆块<br/>+ memory.* 工具按需检索"]
```

| 层       | 谁可读         | 谁可写                              | 典型内容                               |
| -------- | -------------- | ----------------------------------- | -------------------------------------- |
| **全局** | 所有项目的会话 | owner，或 agent 提议后由 owner 确认 | 个人偏好、常用命令行工具、代码风格习惯 |
| **项目** | 该项目的会话   | owner，或 agent 提议后由 owner 确认 | 构建和测试命令、目录约定、架构决定、坑 |

- **记忆是插件**：core 只提供注入点——会话开始调用 `MemoryProvider::recall(ctx, query, limit)` 把结果放进 system prompt 的记忆块；`remember/forget` 由插件暴露为 `memory.*` 工具，`scope` 参数只有 `global` 和 `project`。`MemoryContext{project}` 由宿主按当前会话填充，**插件无法自选**。
- 写入路径：① 用户明说「记住…」→ agent 调 `memory.remember` / `update` / `forget`（写入属 R2 并走审批）；② 回合结束和 `PreCompact` 时自动抽取记忆变更，包括新增、按旧条目 ID 更新和删除。`[memory] write_mode` 默认 `ask`：先发出 `MemoryProposalAsked`，客户端确认后才写入；`auto` 直接写入；`off` 不抽取也不让记忆工具写入。设置页的手动编辑不受影响。
- 检索：FTS5 + 标签；向量检索（sqlite-vec 或外置）为可选升级。每条记忆有来源（user/agent/import）与时间，可审计、可一键清除。
- 与项目指令文件区分：`AGENTS.md` / `CLAUDE.md` 是**随代码仓库走**的指令；记忆是**随你和项目走**、存在 `KITH_HOME` 里的事实，不写进代码仓库。
- 每层各有一份 `MEMORY.md` 写穿镜像，手改自动同步（K-067 的做法，两层都适用）。
- 全局与项目记忆分别在「设置 → 记忆」和「设置 → 项目 → 记忆」中查看、行内编辑或删除。
- 记忆的存放、确认策略、全局 / 项目开关和会话快照见 [data-model.md](data-model.md) §5（K-176 已实现）。

---

## 13. 鉴权与远程访问（单 owner）

**请求管线**：提取凭据（`Authorization: Bearer` / Cookie）→ 校验是不是 owner → 交给 handler。没有角色，仓库层也不带身份参数。

| 场景                     | 方案                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                              |
| ------------------------ | ----------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| **本机（默认）**         | kithd 只监听 `127.0.0.1`（+ 可选 UDS，K-070）；本机客户端用 `~/.kith/credentials/token`（`0600`）里的 token。防浏览器 DNS rebinding / CSRF：校验 `Host`、`Origin`，拒绝非 JSON 的 `Content-Type`。                                                                                                                                                                                                                                                                                                                                                                                                                |
| **Web 浏览器**           | 用 token 或 owner 口令（argon2id + 失败限速，K-079）换取 `HttpOnly; SameSite=Strict` 会话 Cookie（12 小时，kithd 重启失效，K-077）；`Origin` 与 `Host` 一致的同源请求自动放行，跨域只放行 `KITHD_CORS_ORIGINS` 白名单。                                                                                                                                                                                                                                                                                                                                                                                           |
| **远程访问自己的 kithd** | 默认要求 TLS（内置 `rustls` 或反向代理）；默认拒绝非 loopback 监听，需显式 `--allow-remote`（未传 `--listen` 时默认 `0.0.0.0:9495`）+ TLS 证书与私钥（默认读取 `<KITH_HOME>/tls/{cert,key}.pem`，也可用 `--tls-cert`/`--tls-key` 覆盖；或受信任局域网内显式 `--allow-insecure-http`）+ 有效鉴权，否则启动失败；明文 HTTP 启动时应输出警告。监听非回环地址并开启 `--allow-remote` 时，直接以 IPv4/IPv6 字面量访问默认放行，域名仍须通过 `--allowed-hosts` 显式放行以防 DNS rebinding。支持命名、查看和单独撤销的设备令牌（`kith_dev_`，K-145）；TLS 模式下 Cookie 始终带 `Secure`。部署方式见 [`web.md`](web.md)。 |

授权分两层：

- **权限规则（§7）**管「agent 能做什么」。日常操控与普通设置对所有通过鉴权的 owner 凭据保持一致。
- **本机管理边界（K-236）**管远程访问、设备令牌与 owner 口令：`/v1/auth/devices*`（`GET`/`POST`/`DELETE`）、`/v1/auth/password`（`PUT`/`DELETE`）与 `/v1/remote`（`GET`/`PUT`，含远程入口开关、`restore_on_start`、HTTP/HTTPS 和 Tailscale）严格按凭据类型校验，只接受本机 daemon token 与由其换取的浏览器会话（`SessionSource::Local`）；`kith_dev_` 设备令牌、派生浏览器会话、口令会话与共享登录链接会话一律返回 `403 Forbidden`，不凭 loopback IP 或 UDS 放行。

凭据的存储见 [data-model.md](data-model.md) §2，部署和登录步骤见 [web.md](web.md)。全部鉴权机制与客户端界面边界见 [auth.md](auth.md)。

撤销一台设备时，该设备令牌、用它换取的浏览器会话，以及该设备仍打开的事件流一并失效；本机 token、口令登录和其他设备不受影响（K-233）。

本机 `kithd` 始终在回环地址提供 HTTP。远程入口由独立开关控制，默认关闭；重启后默认不恢复，除非打开「重启后恢复」。远程入口可选 HTTPS 或 HTTP，选 HTTP 时提示明文风险。关闭远程入口会断开该入口上的已有连接。SSH 隧道和反向代理不受此开关控制（K-232）。

**执行风险（重要）**：`shell` 和文件工具在 kithd 所在机器上以 kithd 进程的身份运行。开放远程访问等于把这台机器的 shell 交给持有凭据的人，所以：远程访问默认要求 TLS + 强凭据，明文 HTTP 只应在受信任的局域网显式开启；默认权限模式为 `Auto`（配合默认开启的 OS 沙箱，R3 永不自动放行）；Beast 下命令跳过审批并直接在主机上执行；OS 沙箱（K-097–K-099）用来约束 `shell` 工具。

---

## 14. 客户端与 GPUI Kit

### 14.1 GPUI Kit 核实结果（2026-12-06，来自 crates.io / GitHub 源码）

| 项                 | 结论                                                                                                                                                                                                                                                                                                                                                                  |
| ------------------ | --------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| 仓库               | <https://github.com/longbridge/gpui-kit>（Longbridge）；Apache-2.0；GitHub 页面抓取显示 0 star / 0 fork（数值可能不准，但说明**社区验证很少**）                                                                                                                                                                                                                       |
| 是否「一个 crate」 | 是：**`gpui-kit`** 为唯一对外依赖，聚合 `gpui-base`（无样式的行为/状态基础设施）+ `gpui-component`（样式化组件，75+）+ 默认图标资源，并 **re-export GPUI**；应用只写一行依赖                                                                                                                                                                                          |
| 当前版本           | `gpui-kit = "=0.13.0"`（2026-12-08 从 `=0.12.0` 升级并精确锁定；0.13.0 于 2026-12-07 发布）                                                                                                                                                                                                                                                                           |
| GPUI 来源          | 不是 Zed 仓库里的 `gpui`，而是 **`gpui-pre`（`package = "gpui-pre"`）快照，0.13.0 精确锁定 `=0.3.16`**（`gpui-pre-platform / -web / -apple` 同版本）。官方在 Cargo.toml 注释里明说「快照间可能改 API，必须整体精确 bump」 → **我们只依赖 `gpui-kit`，绝不直接依赖 `gpui`**                                                                                            |
| 可选引擎           | `gpui-fast` feature 可切换到 `gpui-fast`（另一实现，0.13.0 对应 0.1.22）。                                                                                                                                                                                                                                                                                            |
| 依赖方式           | crates.io：`gpui-kit = "=0.13.0"`（精确版本 + `Cargo.lock` 入库）。默认 features：`gpui-pre, component, assets, x11, web-threads`                                                                                                                                                                                                                                     |
| **WASM**           | **支持**：README 标明 `wasm32-unknown-unknown`；仓库含 `crates/story-web`、`crates/base/examples/wasm`（`wasm-bindgen`、`console_error_panic_hook`、`gpui_web`）。**坑**：默认 feature `web-threads`（Web Worker 多线程）**需要 nightly + `build-std` + atomics**；要在 stable 上编 wasm，需 `default-features = false, features = ["gpui-pre","component","assets"]` |
| Rust 版本          | workspace 统一 `edition = "2024"`、`rust-version = "1.100.1"`（与 `rust-toolchain.toml` 同步）。GPUI 依赖链要求高版本 rustc（如 `oo7 0.6.0` 需 ≥1.92）；实测在 **1.100.1** 上 native 与 wasm32 均可编。                                                                                                                                                               |
| 其他能力           | 虚拟列表/数据表（几十万行）、代码编辑器（tree-sitter）、Markdown/HTML 渲染、Dock 布局、AccessKit 无障碍、UI 集成测试（headless）。对 agent 聊天 UI（长消息列表、Markdown、diff、终端输出）很合适                                                                                                                                                                      |
| 不建议用的部分     | `gpui-shell`（JS 扩展运行时）——与「不用 Node/JS」冲突，插件走 §9                                                                                                                                                                                                                                                                                                      |
| Linux 系统依赖     | wayland / xcb / xkbcommon / fontconfig / vulkan 等开发库（`gpui_platform` 的 `wayland`、`x11` feature）                                                                                                                                                                                                                                                               |

最小代码（来自其 `hello_world` 示例；正式入口在 `kith-ui/src/lib.rs`）：

```rust
gpui_kit::application().with_assets(gpui_kit::assets::Assets).run(|cx| {
    gpui_kit::init(cx);
    gpui_kit::open_window(WindowOptions::default(), cx, |_, cx| cx.new(|_| Shell)).detach_and_log_err(cx);
});
```

### 14.2 UI 代码组织建议

- M1 起新增 **`kith-ui`**（GPUI 视图：聊天、权限弹窗、会话侧栏、设置），**同一份代码**编译成桌面（native）与 Web（wasm32）；`kith-desktop` 与 `kith-web` 只是各自的薄入口。UI 不依赖 core。桌面端连 kithd 用 `HttpSseTransport`（`gpui` feature 才打开 `kith-client/native`），因为列会话、建会话、快照和审批不在 `Transport` trait 上。HTTP 跑在单独的 tokio 线程上。浏览器构建不要打开这个 native feature。
- Web 构建使用 `wasm-bindgen-cli`；release 构建再经 Binaryen `wasm-opt -Oz` 优化和预压缩（K-264）。构建与启动步骤见 [web.md](web.md#本地运行)。
- **Web 端局限**：工具在 kithd 主机执行，浏览器端不能碰用户本地文件；PWA 离线只能看缓存的会话，不能跑 agent；Service Worker 本质是 JS，Q11 已决定只用一个手写的静态 `sw.js`（K-078）。GPUI 的 WASM 渲染已用 spike 验证（结论见 [`research/gpui-web-spike.md`](research/gpui-web-spike.md)）；输入法和无障碍在浏览器中的遗留项是 K-117、K-118。
- 风险管控（Q3，2026-12-08 已决定）：做 spike。`gpui-kit` 已从 `=0.12.0` 升到 `=0.13.0`（`gpui-pre =0.3.16`）并精确锁定。界面抽到 `kith-ui`，桌面和浏览器共用同一份。spike 不可用时再评估回退（桌面端 Web 视图，或改用别的 UI）。

### 14.3 桌面和 Web 的界面（K-170–K-205）

> 现状：本节描述已实现的界面。2026-12-17 已定、尚未实现的改动只写在 TASKS 里：终端列表（K-061），实现时再改本节。

桌面端的「服务列表」（K-184、K-228、K-237）通过读取受保护的项目列表验证地址和设备令牌。远程连接使用 HTTPS，回环地址还可经 SSH 隧道使用 HTTP。Desktop 同时保持本机和每台已保存远程服务的连接；切换当前显示的服务会恢复该服务上次打开的会话、标签页、文件预览和未发送草稿，其他服务不断开。有多台服务时，侧栏只列出当前服务的项目和会话。左下角直接显示当前服务卡片，点击后，菜单用相同的布局列出各台服务的操作系统图标和服务名。本机服务按系统显示为「这台 Mac」「这台 PC」或「这台电脑」。连接状态用头像框上的圆点表示。悬停卡片时，提示框显示完整地址、操作系统名称和 `kithd` 版本。操作系统和版本来自该服务的 `GET /v1/version`。其他服务的待审批、连接失败和会话出错显示在侧栏底部的提示卡片里；其中连接失败提示可在当前运行期间关闭，下次启动 Desktop 时重新提示，会话出错提示可用关闭按钮直接忽略，或在切到该会话查看时自动记为已读，记录保存在本机 `ui.json`，直到同一会话出现更新的错误事件才重新显示，会话恢复或删除后自动清理。侧栏收起时不显示浮动提示卡片，待处理状态只在服务菜单的计数中呈现。Web 仍是一个页面连一台 `kithd`，与 Desktop 复用服务卡片、OS 标识、版本信息和连接状态点。Web 服务菜单包含当前服务和退出登录，客户端不保存 Desktop 的多服务列表。连接中断时自动重试并续订事件流。

- **历史分页与会话缓存（K-263）**：Desktop 和 Web 使用 `GET /v1/sessions/{id}?tail=true` 请求最近约 50 条消息，页首向前扩展到用户提问，避免拆开工具调用和结果；单个回合较长时一页可能超过 50 条。快照附带 `truncated`、历史游标和未加载轮次的轻量目录 `history_outline`（每条含绝对消息下标、提问摘录和回复摘录），游标绑定快照的分支叶节点与消息位置，后续追加消息不改变已取得的页。条目摘要、已处理提示卡片和分类器结果随快照返回，供历史分叉及卡片定位使用。CLI 仍可读取完整快照。接口见 [reference.md](reference.md#1-http-api)。客户端在当前服务内缓存最近离开的 8 个会话（含已加载的历史和实时处理后的 transcript），离开后 10 分钟过期，切换服务时清空。切回命中时立即恢复内容，并按最后收到的持久事件序号续订 SSE。服务启动时生成 `generation`，与客户端的快照不一致时发送 `resync`；收到该事件、压缩完成、缓存失效时重新请求尾部快照。流式文本增量只在实时连接中显示，离开会话时清除未完成的文本。向上滚动接近顶部时加载上一页，按原有首条用户消息的位置调整滚动偏移；点击左侧未加载轮次时带 `from` 参数一次拉取到目标轮次并滚动定位。图片仍随消息返回，按需下载留待后续。

- **会话标题（K-270）**：`kithd` 在未命名会话开始执行用户消息时保存简短的临时标题，再独立请求模型生成单行标题（中文约 8–16 字，英文约 3–6 词）。每次读取当前的 `model.title_model`，为空或无法解析时使用会话主模型。请求最多 20 秒，关闭工具与思考，失败或输出不合规时在首轮结束后重试一次。显式重新生成读取当前分支的首条用户消息，包括被压缩的原始历史；失败时保留原有标题。标题写入使用当前值和内存中的请求版本校验，手动重命名或较新的重新生成请求使先前请求失效。标题结果通过 `SessionTitleUpdated` 刷新；生成进行状态通过临时事件 `SessionTitleGenerating` 以及 `SessionSnapshot` / `SessionSummary` 的 `title_generating` 字段同步给客户端，用于驱动侧栏和顶部标题的加载动效。

- **长会话渲染（K-265）**：`kith-ui` 根据 transcript 中的消息、工具和卡片生成轻量的行索引，结构变化时更新。主对话区使用 GPUI 的可变高度 `ListState`，只测量和渲染视口内及附近的行，折叠的过程组不构建内部元素。最近访问的 128 个 Markdown 文本块保留 `TextViewState` 实体，切换或重新获取会话快照时清空。虚拟行键随历史页的绝对消息位置保持稳定，追加或前插时按行保留阅读位置；历史刻度直接跳到对应的行，当前审批或提问表单在离开视口时仍可接收键盘输入。桌面与 Web 共用实现。
- **界面主题与字体（K-185、K-200）**：客户端共用一套由 OpenCode Desktop 调色板导出的 gpui-kit 主题（`crates/kith-ui/assets/theme/kith.json`，`Kith Light` / `Kith Dark`），启动时在 `gpui_kit::init` 之后由 `kith_ui::theme::init` 注册。主题配色（`accent_color`）有十套：炭墨（默认）、朱砂、靛青、青黛、石英、琥珀、鸢尾、雪白、峡湾和绛石。`kith_ui::theme::palette_for` 为每套配色提供明暗两张 `AccentPalette`，覆盖画布、侧栏、正文与次要文字、列表与表格底色、主按钮、光标、滚动条、开关和差异新增色；测试逐套检查正文和次要文字的对比度、差异新增文字在画布和新增行底色上的对比度，以及开启状态下开关滑块与主色的对比度。Inter 可变字体和 JetBrains Mono 内置在 `crates/kith-ui/assets/fonts/`，桌面端与 Web 端共用注册逻辑；中文回退系统字体（Web 另有 Noto Sans SC 子集）。gpui-kit 主题没有的表面色、覆盖色、尺寸、间距和文字样式在 `kith_ui::theme::tokens`，视图不写死颜色、像素和字号。另有四套内置编辑器语法主题（`crates/kith-ui/assets/theme/editor/`：Ayu、Flexoki、Catppuccin、Gruvbox），只取上游 `highlight` 部分并保留明暗两个变体；界面配色仍由 Kith 主题与强调色控制。
- **输入框（K-186）**：桌面布局下输入区独占上方一行，下方工具栏左侧依次放附件（「+」）和权限模式按钮（K-277：草稿页切换即将创建会话的模式，会话中切换只影响该会话），右侧放模型、推理强度、上下文占用环和发送或停止按钮，工具栏空间不足时换行；多行输入只长高输入区。点击输入框外部会失焦并收起软键盘、保留草稿（K-279 的统一规则见[界面设计](design.md#输入焦点)）。模型按钮显示模型名和当前思考档位，悬停提示写出服务商、模型和档位。点开后在同一个弹层里按服务商分组切换模型，并调整该模型的思考强度；模型不支持思考时不显示滑块。打开会话后，模型按钮和发送按钮之间显示上下文占用环，点开查看分类 token 和缓存命中率。输入框用 composer_fill、1px border-base，聚焦时实色 border-focus，圆角见[界面设计](design.md#shapes)，不画阴影；有托盘或草稿底栏时外框用 layer-02；发送和停止都调现有会话接口，停止走 `POST /v1/sessions/{id}/interrupt`。**图片附件（K-150）**：左侧「+」按钮打开系统图片选择框（桌面用平台弹窗，Web 用文件输入）；选中的图片显示缩略图，可在发送前移除，最多 4 张、每张不超过 10 MB，支持 PNG / JPEG / GIF / WebP。输入框聚焦时也可以粘贴剪贴板图片（桌面还支持粘贴图片文件），桌面经文本输入框的粘贴钩子读取剪贴板条目，Web 在捕获阶段监听 `paste` 事件读取 `clipboardData` 中的图片文件。发送时图片随消息一起提交（可以只发图片不写文字），排队消息也保留图片；对话气泡里显示图片，历史记录和远端快照同样可见。当前模型不支持图片或能力未知时，「+」提示不支持，点击后在输入框上方显示错误，不打开选择框；粘贴图片时同样显示错误并忽略这次粘贴。
- **完成通知（K-154）**：仅桌面端。当前会话通过会话事件流报告回合结束、权限请求、提问和记忆确认。桌面端为每台已连接服务保持独立的汇总流，切换服务时继续订阅，汇总流不可用时检查列表状态。所有通知统一走系统通知中心（不再用应用内 Toast 补位），后台服务的标题包含服务名和会话名；点击通知会激活窗口并打开对应会话（跨服务时自动切换）。「设置 → 通用」的桌面通知分三档控制轮次完成时机（从不 / 仅在未聚焦时 / 始终，窗口激活即视为聚焦），权限与问题另有独立开关（本机界面偏好 `turn_finish_notify` / `notify_approval` / `notify_question`，旧键 `notifications: false` 载入时映射为「从不」，默认仅未聚焦 + 双开关开，K-229）。启动时向平台注册应用标识 `com.github.johnny0x38e.kith`；macOS 只有从 `.app` 应用包运行才会显示通知，Windows 和 Linux 使用系统通知中心。其他服务的待处理状态只在侧栏页脚计数中呈现，不再用左下角浮动提醒卡。
- **运行中发消息（K-207、K-208）**：客户端随消息提交「设置 → 通用」选择的发送方式。kithd 按收到消息时的运行状态决定直接开始回合还是入队。引导在下一步前一起插入，排队消息逐条开始新回合。立即发送把消息放入引导队列并取消当前回合，优先于排队消息。输入框上方按队列 ID 显示待处理消息，支持编辑、撤回、切换类型和立即发送。打开会话、发送或修改消息、收到用户正文时刷新队列，另随会话状态每 3 秒刷新。对话正文只显示已提交的消息，快照和回放按条目 ID 去重。
- **消息导航（K-214）**：对话区宽度达到 640px 且有至少两条用户消息（含尚未加载的更早轮次）时，左侧按时间顺序显示短线。打开侧栏、面板或并排视图时按对话区实际宽度重新判断。悬停预览提问和下一条提问之前的回复（未加载轮次使用快照中的 `history_outline` 摘录），点击已加载轮次按实际排版位置跳转，点击未加载轮次加载历史到该轮次并定位过去。工具结果、思考和待处理消息不单列。刻度溢出时可独立滚动。
- **消息复制与引用（K-241）**：用户消息和助手回复可复制原文；助手回复按消息里保存的 Markdown 文本复制。引用会把该消息按行加上 `>` 后追加到输入框，并保留已有草稿。用户消息的操作在桌面布局下将鼠标移到消息上显示，移动布局直接显示；助手回复的复制/引用、回合耗时和输出速度各占回复下方的一行常显，不用悬停浮层（浮层会盖住正文末行并挤掉统计）。
- **会话流（K-187）**：标准模式正文居中，全宽模式取消宽度上限。两种模式下输入框与正文左右对齐，尺寸见[界面设计](design.md)。输入框聚焦时只用一条与强调色协调的 ring 描边，placeholder 只在聚焦时显示，点击输入框外会失焦，停止按钮是高对比度实心危险按钮。用户消息右对齐、layer-02 气泡、最大 570.5；回复无气泡，正文随界面字号缩放。工具调用在会话流中显示为单行（图标 + 工具原始名 + 对象），阅读、列出和搜索是独立行，不在汇总块内部合成「查阅」分组；只有折叠卡外层标题显示本地化当前动作（如「正在阅读 chat.rs」），回合结束后仍按「查阅 N 个文件/项 · 改动 N 个文件 · 运行 N 条命令 · 调用 N 次工具」汇总。详细和简洁模式共用过程汇总块，按运行状态和手动切换决定是否展开。文件改动与产物共用一张结果卡片，在整块过程结束后显示在过程汇总块外；点击文件行展开内嵌 diff，审核按钮打开差异标签。审批、提问和记忆变更卡片统一样式，已处理的审批和记忆变更折叠为可展开的摘要行。输入框左下角的「+」打开附件菜单（添加图片 / 引用文件）：图片仍走 `ImageAttachment` 并检查模型图片能力；文件引用只在输入框上方显示 chip，发送时拼成 `@路径` 文本；本机桌面引用会话工作目录内的相对路径，Web 与远程 Desktop 先调用 `POST /v1/sessions/{id}/upload` 上传到 `.kith/uploads/`（50 MiB 上限、同名加后缀），再用返回的相对路径引用，草稿页（没有会话）时拒绝并提示。滚动边缘、行间距、响应式尺寸和卡片样式见[界面设计](design.md#会话流含工具调用)（K-269）。
- **标题栏与侧栏（K-188、K-194、K-217）**：各栏的工具行等高，尺寸见[窗口与标题栏](design.md#窗口与标题栏)。独立视图时，会话名称、预览标签和布局按钮共用中间的一行；并排视图时，中间区域按左右分栏各画一行顶部工具，对话栏保留会话名称，预览栏放预览标签、布局按钮和面板开关，顶部栏的分界跟随可拖动分隔线。右栏放面板标签和开关。左栏收起后，搜索按钮移到最左可见的中间栏。Windows 和 Linux 只在独立窗口栏使用 `TitleBar`，菜单和左栏开关从拖动区排除。Linux 由窗口管理器绘制边框时只显示菜单和左栏开关。macOS 和 Web 的左栏开关随搜索按钮移动。macOS 收到 Dock 重开事件时激活已有窗口，窗口已关闭时按保存的几何信息重建。打开请求完成前忽略重复请求。桌面窗口最小尺寸 960×600，并把上次窗口位置、尺寸、最大化/全屏状态及左右边栏展开与宽度保存在 `<KITH_DATA_HOME>/state/desktop/window.json`，启动时读取并夹到当前显示器可用区域，首次启动居中 1360×840。输入框上方显示权限模式。侧栏默认 280（220–360），会话行缩进 32，会话操作在右键菜单里（含「会话操作」页的检查点和分叉）。侧栏纵向间距按三档：会话行之间 2，项目标题到会话列表 4，项目块之间 16；项目分组标题高 24。底部去掉固定头像，直接显示当前服务卡片，桌面端点击可切本机 / 远程或打开「管理连接…」。
- **后台 shell 与任务（K-179、K-213）**：`shell` 增加可选的 `background: true`，启动后立即返回 `job-N` 句柄和已有输出；前台 `shell` 超过超时（默认 120 秒，上限 3,600,000ms）仍未结束时，进程转入后台并返回句柄，而不是被杀掉。回合被用户停止则不同：正在跑的前台命令被真正停止（礼貌请求后强杀并报告 stopped），不会偷偷留在后台。已转入后台的进程独立于回合，客户端断开、回合结束都不停止它，只在自身结束、用户停止或 kithd 退出时结束；`shell` 的 stdin 固定为空，不读终端输入。后台 shell 与前台一样经 `plan_shell` 启动，仍是同一套 OS 沙箱（§7.6）。每个会话在内存中为每个后台 shell 保留最近 30,000 字符输出（已结束任务最多保留最近 64 个，运行中不修剪），超出部分追加到该会话的 `shell.log`（仅所有者可读，单会话最多 16 MiB，见 [data-model](data-model.md#目录布局)）；命令和输出在进入内存窗口、溢出文件和事件之前按同一套规则脱敏。模型用 `shell_job` 读取上次之后的新增输出（`read`）、查看状态和退出码（`status`），或停止它（`stop`：先礼貌请求退出，2 秒内未退出就强制结束整个进程组；进程已结束时不再对可能复用的 pid 发信号）；`shell_job` 自己不是任务，它管理的后台 shell 归入任务面板的「任务」。`ShellJobStarted` / `ShellJobOutput` / `ShellJobFinished` 是瞬时事件，进程结束时只通知界面，不打断模型；任务只在内存中保留到会话结束或 kithd 重启。输入框上方托盘的「任务」标签只列运行中的后台 shell 和子任务（已结束的从托盘收起，留在右侧任务面板），行尾带停止和打开按钮；点击任务行在对话区与输入框之间展开可收起的详情块（后台 shell 显示命令、状态、输出和退出码，子任务显示过程与摘要），再点一次收起。右侧「任务」面板分「后台 shell」「子任务」「待办」三组，运行中在前、已结束在后；每个运行中的后台 shell 和子任务行都有停止按钮，已结束的没有停止按钮。从任务面板点进一项打开标签页（后台 shell：命令、状态、实时输出与退出码；子任务：名字、任务、过程消息和摘要），重复打开同一项选中已有标签，标签页沿用预览布局（完整模式覆盖对话，半屏模式并排）。停止子任务只结束那个子会话（`SubagentCancels`），保留已经产生的内容，状态为「已停止」。接口见 [reference](reference.md#1-http-api) 的 `/jobs` 与 `/subagents` 路由。
- **右侧面板（K-192）**：默认关闭，宽 340（280–560）。用标题栏按钮、`Ctrl+Shift+B` / `Cmd+Shift+B` 或命令面板切换。顶部用图标按钮显示「变更、文件、任务、终端、Artifacts」。各标签内容上方是等高的子标题（34px，含标题、计数和刷新按钮）；「变更」和「文件」在内容下方共用一条 54px 底栏（`drawer_footer`，`DRAWER_FOOTER_HEIGHT`）：搜索框撑满大部分宽度，筛选按钮嵌在搜索框右侧——「变更」是「未提交 / 自上回合」文字下拉，「文件」是 `SlidersHorizontal` 图标按钮（显示选项偏离默认值时用主题强调色并带圆点，菜单可恢复默认设置）；Artifacts 标签没有底栏，只列当前会话产物。底栏几何见[界面设计](design.md)。任务面板按「后台 shell」「子任务」「待办」分组，列出运行中和已结束的项（K-213，见下条与设计规范）。终端预留给 K-061。Artifacts 读取服务端 `artifacts` 表（K-212）：右侧面板只列当前会话的产物（含创建时间）；左侧栏新增独立 Artifacts 入口汇总所有会话产物并按类型、项目与关键词筛选，每页 20 条，筛选、搜索或换项目时回到第 1 页。产物只收会话内新建的成品文件（图片、音视频、PDF、Office 文档、CSV/TSV、压缩包、Markdown、HTML；收集规则见[路线图 §2.31](plan/ROADMAP.md)），代码与配置等例行变更只进文件卡片与变更视图，回复里的链接是引用、不收集；对话中的产物行与文件改动共用一张结果卡片，在整块过程结束后显示在过程汇总块外；`edit` / `write` 在块内是工具行，它们的改动只由文件行表示，产物行只列 `shell` / 插件产生的交付物。同一交付物被重新生成时按最新工具调用更新归属。本机桌面点击文件产物用外部应用打开，行内可在系统文件管理器中打开所在目录并进入所属会话，Web 与远程连接提供预览和下载。Artifacts 标签页与文件预览标签共用布局：顶栏显示路径与产物类型/时间、小块操作按钮（本机打开或显示目录，远程下载），正文占满标签可滚动，`.md` 产物默认渲染 Markdown 并可切换源码编辑器，其他文本用语法高亮只读编辑器，图片居中显示。
- **变更（K-210）**：打开会话、回合结束和每次刷新侧栏状态时（约 3 秒一次），客户端向 `kithd` 请求[会话 Git 状态](reference.md)。会话标题前显示所属项目名和 Git 分支。无项目时显示房子图标和「无项目会话」。未获取到 Git 状态时省略分支。右侧「变更」在底栏搜索框右侧的下拉里切换「未提交」和「自上回合」，三种状态（有改动、干净、Git 不可用）的子标题几何一致：未提交按 Git 状态列出暂存区和工作区文件，顶栏显示文件数和合计增减行数，可点击仍存在的文件预览；自上回合读取当前会话最近一个已结束回合的持久化比较结果，运行期间保持上一回合。两种列表都用状态字母、文件名、目录和行尾增减行数。Git 读取超过 5 秒、输出超过 8 MiB、无法读取或目录不是仓库时，「未提交」提示 Git 状态不可用。文件树的根路径在入口处剥离 Windows 的 `\\?\` 扩展前缀（盘符与 UNC），标题、tooltip 与错误文本都显示普通盘符路径。文件面板默认展示 git 忽略文件并隐藏点文件（`.git` 本身永不列出），搜索框右端的「显示选项」菜单里有显示隐藏文件、显示已忽略文件两个勾选项和「恢复默认设置」（非默认时图标用主题强调色并带圆点，恢复默认保留搜索词）；远程列表由服务端始终返回全量条目并标记 `ignored`/`is_hidden`，客户端按开关过滤。底栏搜索框先按当前显示选项的可见性在服务端递归搜索（`Browse::Search`，扫描上限 50000 条、返回上限 500 条并按精确名优先排序，截断时只显示最匹配的前 500 条）：隐藏关时 walker 在下钻前就剪掉点目录，忽略关时同样剪掉被忽略目录（如 `node_modules`），忽略开时只下钻被忽略目录的前两层并把命中标为 `ignored` 供客户端标灰；结果行与文件树共用行高与圆角、文件名截断后跟父目录：文件点击打开预览、目录点击清搜索并在树中展开定位；本地桌面树形浏览仍走逐层读取，搜索统一走服务端接口。工具写入后文件树刷新为原子替换：本地读完再换、远程保留旧行等新列表返回，不再先清空列表造成闪烁。变更底栏搜索框在客户端按相对路径子串过滤已加载的未提交 / 自上回合列表，计数与分组按过滤后结果计算，无匹配时显示「没有匹配的变更文件」而不是「暂无未提交改动」。对话内产物标签与文件右键菜单的「用外部应用打开」在本机直接打开文件；文件不在本机（远程 Desktop）时先经 `Browse::Download`（25 MiB 上限）拉取字节写到临时目录再打开，Web 不提供该入口。产物路径优先按当前会话根目录拼相对路径、其次才用服务端存的绝对路径，且打开前校验存在，缺失时报错而非把坏路径丢给系统。

- **应用图标（K-196）**：客户端启动读取本机界面偏好时更新图标，在设置里切换时立即更新（K-229）。空会话标签和「关于」页显示当前选择。Web 更新标签页图标，macOS 更新运行中的 Dock 图标，Linux X11 更新窗口图标。macOS 应用包和 Windows 可执行文件使用墨燕。Linux 安装包中的启动器 SVG、X11 的两款窗口图标和 Windows 的各档 ICO 图标每边留出画布边长的 1/16，图案居中。macOS 的 1024 像素图标每边保留 100 像素。Web 与应用内图标沿用原尺寸。
- **设置页（K-190、K-195、K-253）**：设置以完整页面占满主窗口打开（宽度不足 800 时切换窄版），期间不显示左右侧栏与命令面板，也不受其快捷键或菜单项干扰；离开设置后恢复进入前的左右侧栏开合状态。宽版左侧导航宽 240（窄版换成带返回和标签菜单的顶栏），顶部提供返回与关闭按钮并支持按 Esc 退出（页面内打开子弹窗时 Esc 仅关闭子弹窗）。右侧内容居中，页面列最大 728，卡片宽 720；内容区和导航滚动时显示滚动条。每个小节一张 layer-01 卡片，行标题加粗，需要补充的说明放在标题旁的信息图标 tooltip 里，tooltip 使用 12px 次要文字色；状态、路径和错误仍显示在标题下方，控件在右侧；选项用分段控件、开关或菜单。「对话宽度」设置（`conversation_width`，`standard` 缺省 / `full`）位于外观与布局，同时作用于会话列和输入框。
- **侧栏（K-191；K-255 去掉工作区切换）**：侧栏顶部直接从「新建会话」开始，没有品牌字标和工作区下拉（K-255）。「会话」在「项目」上方，列出未关联项目的会话，并可展开、折叠。「项目」这一行也可以收起或展开全部项目。顶部「新建会话」跟随当前会话：当前会话属于某个项目时，新会话建在该项目下；草稿页或当前会话没有项目时，新会话也没有项目。草稿页下拉里不选项目时显示「无项目会话」。项目行上的按钮创建关联该项目的会话。启动时打开最近的会话。窗口内切换时保留会话选择、草稿和右侧面板状态。
- **侧栏（K-170）**：「会话」在「项目」上方，列出没有项目的会话，可展开、折叠。「项目」这一行可收起全部项目。已登记的项目常驻显示、可折叠，项目名称使用次要文字颜色，与下方的会话标题区分。每个项目行右侧的「新建会话」按钮在悬停项目行时显示。右键菜单提供「新建会话」「项目设置」和移除项目；「项目设置」打开设置并选中该项目。每个项目下是它的会话和「新建会话」。添加项目时，本机 Desktop 打开系统文件夹选择框，远程 Desktop 和 Web 共用服务端目录浏览弹窗，支持路径跳转、隐藏目录筛选和目录选择。会话行支持重命名、归档、删除（需确认）。这些右键弹窗的标题和内容之间留 12px，底部操作按钮高 30px。文件检查点和历史分叉弹窗用浅底条显示当前会话标题。文件检查点用默认折叠的面板列出，标题是该轮消息，展开后每行一个文件。从历史节点分叉只列出用户提问。新会话复制该提问之前的历史，并把原文放回输入框，方便改完重发。文件不随这次分叉回退。项目折叠时用状态图标和数量汇总会话的运行和审批状态；会话行标题前用图标表示运行中或压缩中（转圈）或等待审批（提示），不再使用文字标签。悬停会话行时，有活动则提示当前活动，没有活动则提示完整标题。手动压缩任一会话时，该会话立刻进入压缩中，不必等列表刷新。压缩在后台进行，期间仍可打开其他会话。切换会话会更新工作目录、文件树、项目设置和标签集合，其他会话在 kithd 里照常运行。会话列表和图标由服务级汇总事件流更新；服务不提供该流时退回定时读取。项目折叠状态只在本窗口内保存。Desktop 保存了远程服务时，侧栏只显示当前服务的项目和会话。底部的单行卡片显示当前服务，悬停可查看 `kithd` 版本。点击卡片打开服务菜单，查看各台服务及其运行中和待审批数量。其他服务出现待审批、连接失败或会话出错时，侧栏底部的服务按钮上方显示一张提示卡片；点击后切到该服务，有对应会话时打开该会话。侧栏收起时不显示浮动提示卡片。
- **内容预览（K-193）**：`SessionTabs` 按会话保存文件、差异、任务、终端占位和 Artifacts 标签。重复打开同一内容时选中已有标签。回合文件卡片右侧的审核图标打开该回合全部文件的差异标签；差异页顶部在多于一个文件时显示上一个、下一个和当前位置。独立视图占用中间区域，并排视图与对话横向排列，分隔线可拖动。标签栏右侧按钮临时切换当前会话布局。修改差异默认设置时，已打开的差异标签和审批预览同步更新（对话内的内联 diff 固定合并布局、不换行）。工具栏切换不写入[配置文件](data-model.md#7-owner-配置configtoml)。点击标题返回对话，标签保留，点击相应标签恢复。关闭最后一个标签后回到默认布局。右键内容标签可关闭当前标签、其他标签、左侧、右侧或全部标签。文本预览按扩展名选语法高亮，上限 512 KB；编辑器上方显示从项目根目录开始的相对路径。`.md` / `.markdown` 文件默认按渲染后的 Markdown 显示，页头可切回源码看原文编辑器，其他文件不变。本地非文本 Artifacts 可以从详情页用系统应用打开。
- **内嵌 diff（K-172）**：edit / write 卡片可展开，展开后固定显示合并视图且不换行，内容超宽时横向滚动；卡片不再自带布局与换行按钮，并排视图和换行只在右侧面板的 diff 标签里切换。远程 Desktop 与 Web 共用服务端文件树、文件预览及差异原文读取。kithd 在每个会话的内存中保留最近 8 次可预览的 `write` 原文。服务重启或原文被淘汰后，客户端不再显示这次写入的 diff。审批 `edit` 时客户端从服务端读取上下文。远程文件树和预览限制在会话工作目录内，排除符号链接、`.git` 和 Kith 数据目录。远程文件可用 `Browse::Download`（25 MiB 上限）取回字节，由桌面端写到临时目录后用系统默认应用打开；Web 不提供该入口。
- **内嵌审批与提问（K-173）**：审批和 `ask_user` 不再是弹窗，而是对话流里的聊天气泡卡片；多个请求排队，一次处理一个；处理完卡片留在记录里并显示当时的选择；卡片滚出视野时，输入框上方显示「有 N 个待处理」的细提示，点击跳回。实现：已处理的卡片来自快照的 `resolved_prompts`（kithd 把持久事件里的请求和结果配对，`kith_protocol::event::resolved_prompts`）加上实时事件；`PermissionResolved` 带可选的 `reply`，记下允许一次、总是允许及作用域或拒绝理由，没有它的旧事件按处理方（人、规则、模式、分类器）显示。审批卡片紧跟对应工具调用所在的消息，提问卡片按 `ask_user` 调用的顺序放置。记忆卡片按提议发出时的消息条目定位，快照从持久事件恢复锚点。对于工具审批和提问，找不到位置的待处理卡片放在末尾，已处理卡片不显示，避免跟随新消息。同一时间只有一张卡片接收输入（审批优先），其余显示排队；表单沿用 `ApprovalForm` / `QuestionForm`，subagent 归属不变。卡片出现时自动获得键盘焦点，选项行带数字按键徽标并左对齐，操作按钮统一为胶囊样式；提问选项支持 1–9 数字，提问卡片 Esc 取消，权限卡片直接平铺四个操作并支持 1 / Y 允许一次、2 / S 总是允许（仅会话）、3 / A 总是允许（本项目）、4 / D 拒绝，不再有作用域确认页。文本框聚焦时不响应卡片快捷键，避免拦截输入。提示条在有未处理卡片且对话没滚到底时出现，点击滚到底部。
- **运行状态与思考过程（K-174、K-271）**：阶段由事件推出（`run_status::RunStatus`）。等待、思考和工具运行状态显示在对话正文，过程标题与内层各行（思考、工具、回合文件卡片）的耗时都紧跟在对应标题后面，不再靠右堆在折叠箭头旁；外层汇总标题不带图标，Brain 图标只出现在内层的思考行。`event::timing::ProcessTimings` 根据事件时间记录模型和工具区间，快照返回可从持久事件重建的区间，客户端按实时事件和每秒计时更新；结束后固定耗时。流式思考到正文的分界只存在于实时增量中，历史缺少该时间时省略对应耗时。按会话缓存保留已收到的实时区间，加载历史时按条目和工具 ID 关联。对话详细程度及浮岛布局见[界面设计](design.md#会话流含工具调用)。回合耗时和模型请求累计耗时由服务端记录，仅在各请求均报告正数输出 token 时计算输出速度。手动压缩时侧栏显示转圈，当前会话正文显示压缩状态与耗时；压缩结束后显示压缩前后的 token 数，或没有可压缩历史、失败的说明。
- **设置页（K-175、K-237，已实现）**：宽版导航按作用范围分为上下两段加底部「关于」。上段「应用」（主要保存客户端本地偏好与桌面端服务列表）包括通用、外观与布局、服务列表（本机 Desktop 和本机 Web）；分隔线下方以带操作系统图标与状态点的当前服务卡片标明服务归属（多服务时可直接在设置内切换服务，复用 `server-this-*` 文案），下段四组属于当前所连服务：「模型与用量」（模型、用量）、「项目管理」（项目、归档；归档页按项目列出已归档会话，可取消归档或删除并显示归档时间）、「工具与扩展」（记忆、内置工具、MCP 服务器、技能、插件）、「安全与访问」（权限、网络、远程访问）；底部以分隔线独立放「关于」。窄版菜单沿用相同顺序与分隔。「通用」管理语言、桌面通知、运行中发送方式（`busy_mode`，本地偏好）和 Web 退出登录。「外观与布局」管理主题配色、应用图标、字号、语法配色、对话宽度、内容打开方式及代码差异设置。「网络」管理当前服务的出站代理，见 §19。「远程访问」在连接本机 `kithd`（或由本机令牌换取的 `Local` 浏览器会话）时可管理远程入口、快速登录链接、Tailscale、Web 口令及设备令牌；连接远程 `kithd` 或使用口令/设备令牌登录时整页只读，显示当前服务说明，桌面端提供切回本机服务的快捷按钮且不污染全局连接状态。「项目」顶部选项目，下面是所选项目的全部设置：使用沙箱、项目记忆、使用全局记忆、项目记忆列表、项目插件覆盖、项目 skills。其他标签只放全局设置；记忆标签包含全局开关和全局记忆列表（支持查看、多行编辑和删除）；插件标签不再重复显示内置记忆开关。`AppView::open_settings_at(tab, project)` 打开设置到指定标签和项目，K-170 的项目行入口用它。界面语言和颜色模式默认跟随系统：语言为「跟随系统 / English / 简体中文」，跟随系统时不写 `locale`；颜色模式为「跟随系统 / 浅色 / 深色」，跟随时监听系统外观，标题栏切换写回同一设置。侧栏项目行的右键菜单（K-170）打开这里并选中该项目。
- **记忆开关（K-176）**：已实现，见 [data-model.md](data-model.md) §5。
- **移动端外壳与 Web 连接恢复（K-078）**：视口宽度小于 768px 时（`mobile::state::is_compact_viewport`）渲染 `crates/kith-ui/src/mobile/`：顶栏加安全区留白，预览多标签时有横向滚动的标签条，左侧会话与右侧面板是滑出抽屉，设置和 Artifacts 页按列表/详情分段，输入栏是单行胶囊（`mobile/composer.rs`），`+` 打开合并了添加图片、权限、模型（含思考强度）、上下文用量环和草稿项目栏的选项面板；只有点在输入区才聚焦或弹出软键盘。iOS 主屏独立 PWA 下 `effective_bottom_inset` 按屏幕高度与视口高度的缺口扣除底部安全区，软键盘盖住底部时不再加底部内边距。Web 端 `live_web.rs` 监听 `visibilitychange`、`pageshow` 和 `online` 刷新会话列表并续订事件流；`kith-client` 的 `FetchSse` 在前台 45 秒收不到任何字节（含服务端每 15 秒一次的心跳）时中止这条连接，让上层按持久事件序号续订。Web 端 `AppView` 每帧把当前画布底色同步到 `html` / `body`、状态栏条和 `meta[name="theme-color"]`。详见 [web.md](web.md#pwa-与移动端布局)。

---

## 15. 里程碑与计划

里程碑范围、完成标准和顺序见 [ROADMAP](plan/ROADMAP.md) §3，任务和状态见 [TASKS](plan/TASKS.md)。本文不再维护路线图。

---

## 16. 决定记录（Q1–Q17）

每一条都已有结论，按提出时的编号保留。2026-12-09 转向后不再成立的 Q6、Q9 已删除。

| #       | 问题                                                                          | 选项                                                                  | 决定                                                                                                                                                                                                                                                |
| ------- | ----------------------------------------------------------------------------- | --------------------------------------------------------------------- | --------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| **Q1**  | 插件协议是否兼容 MCP？（你说不用 ACP，没提 MCP）                              | A. 完全自有；B. 自有 + MCP 适配器；C. 以 MCP 为内部协议（Goose 路线） | ✅ **已决定**（2026-12-11）：**B**。内部用 `kith-plugin-api`（可表达 hooks/记忆/权限声明），MCP server 经适配器当 `Process` 插件接入，白拿现成生态；不把 MCP 当内部协议（它不表达 hooks、记忆、风险声明）。 范围：本地 stdio + 远程 HTTP（K-087）。 |
| **Q2**  | 首批 LLM provider？                                                           | Anthropic / OpenAI-compat / Gemini / Ollama                           | ✅ **已决定**：**Anthropic + OpenAI-compatible + DeepSeek**（后期开发用 DeepSeek 模型测试）；M2 再加 Gemini。OpenAI-compatible、DeepSeek、Anthropic 均已实现。                                                                                      |
| **Q3**  | GPUI Kit 太新（crate 2026-09 创建、GPUI 为快照、社区验证少）怎么控风险？      | A. 直接绑；B. 薄抽象 + 精确锁版本；C. 先不做 UI，CLI/Web 先行         | ✅ **已决定**（2026-12-08）：做 spike（聊天列表、Markdown、流式输出、输入法）。`gpui-kit` 已精确锁定 `=0.13.0`。界面抽到 `kith-ui`，桌面和浏览器共用。不行再评估回退。                                                                              |
| **Q4**  | WebSocket 何时引入？                                                          | M0 就上 / 需要时再上                                                  | ✅ **已决定**（2026-12-08）：**需要时再上**（终端 PTY、协同光标等双向场景）；默认 HTTP+SSE。                                                                                                                                                        |
| **Q5**  | 本机 kithd 监听方式？                                                         | loopback TCP+token / UDS(named pipe)                                  | ✅ **已决定**：**loopback TCP + token**（已实现）。本机 UDS 附加监听是 K-070，排期未定。                                                                                                                                                            |
| **Q7**  | OS 沙箱何时做？是否提供 bypass 模式？                                         | M1 / M3；有 / 无 bypass                                               | ✅ **已决定**（2026-12-11）：**沙箱提前到 M4，与 Auto 一起做**（K-097–K-099）。**2026-12-17**：Beast 的例外见 §7.2；**2026-12-12**：新安装默认开启；探测失败时的处理见 §7.6。                                                                       |
| **Q8**  | Auto 模式的分类器与注入探针？                                                 | 用主模型 / 独立便宜模型；要不要探针                                   | ✅ **已决定**（2026-12-11）：**分类模型可单独配置**（可跨 provider；未配置时使用会话主模型）；探针 M2 做成可选开关；**R3 永不自动放行**。                                                                                                           |
| **Q10** | 记忆自动写入策略？                                                            | 直接生效 / 默认待审                                                   | ✅ **2026-12-22 再修订（K-240）**：`write_mode` 为询问、自动或关闭，默认询问。自动提取可新增、更新、删除；询问档确认后写入。2026-12-18 的直接生效已被取代。                                                                                         |
| **Q11** | PWA 需要 Service Worker（JS）——「不用 Node/Python」是否允许这 ~50 行静态 JS？ | 允许 / 不做 PWA                                                       | ✅ **已决定**（2026-12-11）：**允许**一个手写的静态 `sw.js`（不引入 Node 工具链，由 Rust 构建脚本内嵌）；K-078 做。                                                                                                                                 |
| **Q12** | 项目指令文件命名？                                                            | `KITH.md` / 兼容 `AGENTS.md`、`CLAUDE.md`                             | ✅ **已决定**（2026-12-08）：不引入 `KITH.md`。只读 `AGENTS.md` 和 `CLAUDE.md`。                                                                                                                                                                    |
| **Q13** | 许可证与可见性？                                                              | Apache-2.0 / MIT / 闭源                                               | ✅ **已决定**（2026-12-11）：**Apache-2.0**（与 GPUI Kit 一致，含专利授权），根目录有 `LICENSE` 全文（K-168）；仓库仍保持私有，是否开源以后再定。                                                                                                   |
| **Q14** | 工具链基线？                                                                  | 当前 stable / 固定版本                                                | ✅ **已决定**：`rust-toolchain.toml` 与 workspace `rust-version` 统一固定 **1.100.1**（`edition = "2024"`，已验证 GPUI native + wasm 可编）。升级工具链走单独提交 + CI。                                                                            |
| **Q15** | Web 端是否接受 `web-threads` 需 nightly？                                     | 用 nightly+build-std / 单线程 stable                                  | ✅ **已决定**（2026-12-09）：单线程 stable（关掉 `web-threads`），性能不够再评估 nightly。                                                                                                                                                          |
| **Q16** | 数据库静态加密？                                                              | 无 / SQLCipher / 文件系统加密                                         | ✅ **已决定**（2026-12-11）：**不加密数据库**，依赖操作系统的磁盘加密（建议开启）；密钥不进数据库；K-105 取消。                                                                                                                                     |
| **Q17** | 国际化（i18n）？                                                              | Fluent / rust-i18n / 自写                                             | ✅ **已决定**：首批 zh-CN + en；服务端与共享层用 **Fluent（`kith-i18n`）**；仅桌面端为 gpui-kit 组件字符串另挂 rust-i18n；见 §18。                                                                                                                  |

---

## 17. 参考资料（本次调研用到）

- 主循环专项调研（2026-12-07，固定 commit 的五项目源码对比与 L1–L11 决策点）：见 [`docs/research/agent-loop.md`](research/agent-loop.md)。
- Claude Code：How Claude Code works（agentic loop）；Permission modes（default/acceptEdits/plan/auto/dontAsk/bypass，deny 规则全模式生效）；_How we built Claude Code auto mode_（Anthropic：两阶段 transcript 分类器、reasoning-blind、注入探针、17% 漏报等数据）；Custom subagents（独立上下文窗口、只回摘要）；论文 _Dive into Claude Code_（arXiv 2604.14228，五阶段压缩流水线）。
- Codex：codex-rs 的 app-server（JSON-RPC 风格，thread/turn/item；in-process / 本地 daemon / remote 三种放置），`AskForApproval {Never, OnRequest, Granular, UnlessTrusted}` × 沙箱策略，execpolicy amendment。
- Pi：minimal core（read/write/edit/bash 四工具）、agent loop + steering/follow-up、JSONL 会话树（`id/parentId/leafId`）、compaction 插入 summary entry、TS 扩展 API。
- OpenCode：本地 HTTP server + SSE、SQLite、通配符 `allow|ask|deny` 规则（last-match-wins）、subagent = 子 session（有深度限制）、compaction（窗口 − max(15%,16k)；保留 ~15k；溢出压一次）、tool snapshot。
- Goose：MCP-native 扩展、模式 `Auto/Approve/SmartApprove/Chat`、inspector 链（security/egress/adversary/permission/repetition）、80% 阈值压缩、`summon` subagent 不可嵌套。
- GPUI Kit：crates.io `gpui-kit` 的元数据（核实时为 0.12.0，现已精确锁定 `=0.13.0`）；`github.com/longbridge/gpui-kit` 的 `Cargo.toml`、`crates/kit/Cargo.toml`（features）、`crates/base/examples/wasm`、`examples/hello_world`、README。

---

### Desktop 多服务连接池（K-230）

Desktop 为每台服务维护一条连接：本机 `kithd` 和每台已保存的远程服务。连接池在后台线程中运行，命令只发给当前显示的服务；其他服务的连接保持打开，只接收汇总事件流。切换显示的服务不会重建界面，也不会断开其他服务。每台服务的会话列表、项目列表和连接状态分别缓存，后台服务的更新只写入自己的缓存。

`GET /v1/events` 是服务级汇总事件流：连接时发送 `sessions`（完整会话列表），会话新增、删除、归档或 fork 后再次发送 `sessions`；会话开始回合、等待审批、审批完成、回合结束或改名时发送 `change`（`session_id` 和 `kind`，回合结束另带 `stop_reason`）。会话列表的每一项带 `pending_attention`，标记有待处理权限、提问或记忆确认的会话（含空闲会话）。客户端收到 `change` 后重新读取会话列表。服务不提供该接口时，连接退回定时读取列表。当前显示的服务仍通过打开会话的事件流接收对话事件，列表刷新同样走汇总流（K-234）。切换显示的服务时，客户端恢复该服务上次打开的会话、标签页和草稿。

## 18. 国际化（i18n）设计（已决定：首批 zh-CN + en）

### 18.1 调研结论（2026-12-06 核实）

| 方案                                             | 版本 / 状态                                                                                                                                                                                                                                                                                                    | wasm32                                                                                                                                    | 评价                                                                                                                               |
| ------------------------------------------------ | -------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- | ----------------------------------------------------------------------------------------------------------------------------------------- | ---------------------------------------------------------------------------------------------------------------------------------- |
| **`fluent-bundle`**（Project Fluent，fluent-rs） | **0.16.0**（2025-05-22；MSRV 1.67；纯 Rust；依赖 `unic-langid`、`fluent-langneg`、`intl_pluralrules`）                                                                                                                                                                                                         | **可**：纯计算、无 IO；项目 issue #151 有人在 wasm 中直接使用；本仓库实测 `cargo check -p kith-i18n --target wasm32-unknown-unknown` 通过 | 复数/性别/语法变体写在翻译文件里（译者可控）；**每次调用显式传 locale**（无全局状态）；可嵌入 `include_str!`                       |
| `rust-i18n`                                      | **4.2.4**（2026-09-29）                                                                                                                                                                                                                                                                                        | 可（编译期内嵌）                                                                                                                          | `t!()` 宏好用，但**依赖全局当前 locale（`set_locale`）**，与「同一个 kithd 同时连着多个语言不同的客户端」冲突；复数能力弱于 Fluent |
| `fluent-templates` 0.15.1 / `i18n-embed` 0.16.0  | 活跃                                                                                                                                                                                                                                                                                                           | 部分（含文件系统/系统 locale 探测的特性需关闭）                                                                                           | 只是 fluent-bundle 上的封装，对我们收益小，且多出依赖                                                                              |
| **gpui-kit 自带 i18n**                           | gpui-kit 文档 <https://gpui-kit.com/docs/i18n/>：**组件内置文案（日期选择器、分页等）基于 `rust-i18n` ≥ 4.2**，内置 en、zh-CN、zh-HK、zh-TW、it 等；应用用 `rust_i18n::extend!(gpui_component)` 叠加自己的 `ui.yml`；`gpui_kit::component::set_locale("zh-CN")` 切换（**全局状态，切换后需手动通知视图重绘**） | —                                                                                                                                         | 只覆盖**组件自带字符串**，不提供应用文案/系统提示词/服务端消息的方案；应用文案需自己选                                             |

### 18.2 推荐：**Fluent（`kith-i18n` crate）为主；桌面端仅为 gpui-kit 组件字符串另挂 rust-i18n**

理由：

1. **按请求带 locale**：kithd 的错误消息以稳定错误码返回，由各客户端按自己的界面语言渲染（同一个 kithd 可能同时连着桌面、浏览器和 CLI，各自语言不同）；`kithd` 自身不保存语言；`rust-i18n` 的全局 locale 在服务端是隐患，Fluent 的 bundle 不可变、`Sync`，天然合适。
2. **一套资源，所有端共用**：CLI、kithd、桌面、Web（wasm）都能用同一份 `.ftl` 与同一个 crate（`kith-i18n` 只依赖 `kith-protocol` 的 locale 解析，wasm 可编）。
3. **语言学表达力**：复数（en 有单复数，zh 无）、变量位置（「{ $tool } 想要对 { $resource } 执行 { $action }」）由译者在 `.ftl` 里决定，不在 Rust 里拼字符串。
4. **纯 Rust、无系统依赖**，符合「不引入 Node/Python」的约束。
5. 代价：Fluent 比 `t!()` 啰嗦、`.ftl` 语法需要学一下；用测试（en/zh-CN 键集一致、缺 key 回退）弥补。桌面端会同时有两个 i18n 系统：只有 gpui-kit 组件内部字符串走 rust-i18n，且其 locale 由我们的「界面语言」解析结果驱动（`set_locale`），应用文案仍走 Fluent。

### 18.3 locale 字段与解析

存储和优先级表见 [`data-model.md`](data-model.md) §3：桌面和 Web 的界面语言是客户端本地偏好，缺省表示跟随系统（K-175、K-229）；服务端 owner 配置不再保存语言。解析逻辑在 `kith-protocol::locale`：

- **界面语言**（`interface_locale`）：请求显式 > 传入的已保存语言（桌面和 Web 为客户端本地界面语言；CLI 不传这一项）> 平台语言 > `en`。「请求显式」在 CLI 和桌面是 `--locale` 或 `KITH_LOCALE`；平台语言在桌面是操作系统语言，在 Web 是浏览器语言。

HTTP 请求可用 `Accept-Language` 作为「请求显式」的来源（`from_accept_language`）。支持集合 `SUPPORTED_LOCALES = [en, zh-CN]`，输入统一归一（`zh_CN.UTF-8`、`zh-Hans`、`en-US` → 受支持的标签）。颜色模式 `color_mode` 等界面偏好保存在客户端本地，缺省跟随系统（K-229）。

### 18.4 各表面的策略

| 表面                 | 策略                                                                                                                                                                                                                                                                                                                                                            |
| -------------------- | --------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| **CLI（kith）**      | 启动时按 `--locale`（或 `KITH_LOCALE`）> `LC_ALL` / `LANG`（归一后）> 操作系统语言 > `en` 解析；文案走 `I18n::global().t(locale, key)`。                                                                                                                                                                                                                        |
| **桌面（GPUI）**     | 应用文案走 Fluent，组件走 gpui-kit 的 rust-i18n。`KITH_LOCALE` 优先；本机界面偏好写了界面语言时用它；没写时读操作系统语言设置（不只看 `LANG` / `LC_ALL`，从 Dock、Finder、开始菜单启动也生效）。选「跟随系统」时本机界面偏好里不写界面语言。字体回退（中文）需在 UI 层配置（见 §14）。                                                                          |
| **Web（wasm）**      | 与桌面同一 `kith-i18n`；Web 没有环境变量，浏览器 `localStorage` 里保存了界面语言时用它，没保存时用浏览器语言。资源已内嵌，无需额外网络请求。颜色模式跟随系统时读 `prefers-color-scheme` 并监听变化。                                                                                                                                                            |
| **kithd 错误信息**   | 线上传输 **稳定错误码 + 参数**（如 `unauthorized`、`rate_limited{seconds}`），**英文 `message` 仅作开发者日志**；客户端或 kithd 按「界面语言」用 `error-*` 键渲染。`Denied`/`StoreError` 后续补稳定码（现为英文字符串，已有 `error-*` 样例键）。日志、审计行、`tool_calls.output_summary` **不本地化**（机器可读、跨语言可检索）。                              |
| **agent 系统提示词** | 组装顺序：核心提示词（`prompt-core-system`）+ 语言指令（「Reply in the same language the user writes in.」，提示词固定用英文）+ owner 配置里的自定义说明（原样，不翻译），随后依次拼接插件提示词、项目指令、skills 清单、按需插件清单、记忆与末尾的 `# Environment`（操作系统、UTC 日期、工作目录、项目根与沙箱状态；按日粒度输出，保持前半段提示词缓存稳定）。 |
| **工具与记忆内容**   | 用户数据原样保存，不翻译。工具描述（给模型看的 schema 描述）保持英文（模型对英文工具描述更稳），仅人类可见的权限确认文案本地化。                                                                                                                                                                                                                                |

### 18.5 资源位置与约定

```
crates/kith-i18n/
  locales/<locale>/main.ftl        界面、CLI、kithd 错误（键：<区域>-<名称>，如 chat-send、error-forbidden）
  locales/en/prompts.ftl           agent 系统提示词片段（只提供英文）
  src/lib.rs                       I18n（内嵌 include_str!，全局单例，t / t_args / lookup / system_prompt）
```

- 回退链：请求的 locale → `en` → **键名本身**（不 panic、不返回空串）。`lookup()` 同时返回实际命中的 locale，便于监控「缺翻译」。
- `en` 是参考语言：新增键必须先加到 `en`；单测强制 **zh-CN 与 en 键集完全一致**。
- 新增语言步骤：加 `locales/<tag>/main.ftl` → `SUPPORTED_LOCALES` 与归一化表 → gpui-kit 若无该语言的组件翻译，用 `ui.yml` 补。
- 不使用 Fluent 的 bidi 隔离符（当前均为 LTR）；加入 RTL 语言时再启用。
- 日期、数字、货币格式：本期不做（Fluent 的 `NUMBER` 已有，`DATETIME` 未实现）；需要时由客户端用平台能力或 `icu` 家族处理。
- **现状**：桌面界面文案已接入 Fluent（K-053、K-112、K-113、K-116）；agent 提示词固定英文，模型按用户书写的语言回复；kithd 错误响应已携带稳定错误码和参数，CLI 与桌面/Web 客户端按界面语言渲染（K-144）。

### 18.6 参考

- <https://projectfluent.org>、<https://crates.io/crates/fluent-bundle>（0.16.0）、<https://github.com/projectfluent/fluent-rs/issues/151>（wasm 使用）
- <https://crates.io/crates/rust-i18n>（4.2.4）
- gpui-kit i18n：<https://gpui-kit.com/docs/i18n/>、<https://deepwiki.com/longbridge/gpui-kit/8.2-internationalization-and-fonts>

---

## 19. 安全边界

单 owner 下，安全边界回答的是「agent 能做什么、谁能连上 kithd、插件能碰什么」，而不是「哪个用户能看哪个用户的数据」。

| 边界                         | 机制                                                                                                                                                                                                                  | 代码位置                                                                        | 现状 / 任务                                                                                                                |
| ---------------------------- | --------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- | ------------------------------------------------------------------------------- | -------------------------------------------------------------------------------------------------------------------------- |
| **网络入口**                 | 默认只监听 loopback；远程入口由独立开关控制，重启后默认不恢复；校验 `Host`、`Origin`、`Content-Type`，防 DNS rebinding 和 CSRF                                                                                        | `kithd/src/{auth,listen}.rs`                                                    | 已实现（K-041、K-232）；UDS 计划 K-070                                                                                     |
| **鉴权（是不是 owner）**     | 本机 Bearer token（`0600`）；浏览器用 token、设备令牌或口令换 Cookie；远程 TLS + 口令 + 可撤销设备令牌；撤销设备时派生会话和事件流一并失效；CORS 白名单                                                               | `kithd/src/auth.rs`、`kithd/src/tls.rs`                                         | 已实现（K-041、K-077、K-079、K-145、K-233）                                                                                |
| **agent 的动作（权限引擎）** | 工具 `assess` 给风险 R0–R3 → 规则（global < project < session，deny 优先）→ 权限模式（Ask / Auto / Beast）→ 沙箱状态 → 分类器复核或审批；Auto 下 R3 永不自动放行；Beast 仍受 deny 与受保护路径限制                    | `kith_core::permission`、`kith_protocol::permission`                            | 引擎、三模式、规则持久化与 Auto 越界复核已实现（K-132）；沙箱状态联动（2026-12-16）                                        |
| **文件路径**                 | 文件工具按项目根评估风险；受保护路径（`.git/`、`~/.ssh`、`~/.kith`、shell rc 文件）写入升级为 R3                                                                                                                      | `kith_tools::tool::fs_risk`、`kith_tools::builtin::{read,write,edit,glob,grep}` | 已实现（K-133）                                                                                                            |
| **shell 命令**               | bash 用 `tree-sitter-bash` 拆子命令分别评估，Windows PowerShell 用 `tree-sitter-powershell` 按 5.1 / 7 解析别名、管道、条件和重定向；OS 沙箱（Seatbelt / Landlock+seccomp，可选 bubblewrap / restricted token）       | `kith_tools::builtin::shell`、`kith-sandbox`                                    | 分析已实现（K-063、K-223）；Windows 解释器见 §7.3；`shell` 沙箱已实现（K-097–K-099）；插件与 MCP 子进程沙箱已实现（K-180） |
| **出站网络**                 | `web_fetch` 拒绝回环、内网、链路本地和云元数据地址（含重定向和 DNS 解析后检查与地址固定），支持域名白名单；`web_search` 复用同一套检查：结果 URL 按白名单与拒绝清单过滤，搜索 API 端点做 DNS 解析后检查且不跟随重定向 | `kith_tools::builtin::web_fetch`、`web_search`                                  | 已实现（K-142、K-178）                                                                                                     |
| **插件**                     | manifest 声明能力，owner 逐项授权；hooks 只能收紧权限；进程插件崩溃隔离与退避重启                                                                                                                                     | `kith_plugin_api::{manifest,hooks,host}`、`kithd/src/plugins.rs`                | 目录监听、原子替换与崩溃自动重启已实现（K-084）；能力授权仍是自动授予（K-149，暂缓）                                       |
| **密钥与敏感内容**           | 密钥只走环境变量或 0600 `api-keys.toml`；工具输出、事件、日志、`tool_calls` 里的密钥打码；读取 `.env` 与密钥文件需审批                                                                                                | `kith_core::redact`、`kith_tools::tool::is_sensitive_secret_file`               | 已实现（K-143）；数据库不加密，依赖操作系统磁盘加密（Q16，K-105 已取消）                                                   |
| **提示词注入**               | Auto 分类器 reasoning-blind；注入探针（可选）；subagent 委派与返回检查                                                                                                                                                | `kith_core::agent`                                                              | 分类器已实现（K-088）；subagent 委派与返回检查已实现（K-090）；注入探针 K-089 计划中                                       |
| **上下文内容**               | 关闭的插件、MCP server、skills 不进入 LLM 上下文（§9.5）                                                                                                                                                              | 插件已实现（K-158b–f）；skills 计划 K-158g                                      | 这是上下文预算问题，也减少不需要的能力被模型调用                                                                           |

**出站代理（K-258）**：设置页的代理配置属于当前连接的 `kithd`，远程服务使用远端自身配置。留空保留 HTTP 客户端默认代理发现，并非强制直连；手动 URL 支持 HTTP、HTTPS、SOCKS5 和 SOCKS5H，禁止凭据。配置用于模型服务商及模型列表、ChatGPT OAuth、`web_fetch` / `web_search` 和远程 HTTP MCP；已有 MCP 连接重连后才读取新值。不控制客户端到 `kithd` 的连接，也不配置 `shell` 或插件子进程的网络。手动代理对模型服务商、ChatGPT 和 MCP 的 loopback 地址使用绕过规则；MCP 的 loopback 端点还会绕过默认代理发现。代理、服务商与 OAuth 的配置读写共用一把写锁，注册表在同一临界区内重建，旧客户端的配置快照以 409 拒绝（K-259，见 §11.2）。

`web_fetch` 对每次请求及重定向继续检查 URL、域名白名单和本地 DNS，直连时固定已检查的地址；代理可能自行解析域名，本地 DNS 检查和地址固定无法约束代理解析或最终连接目标。TUN Fake-IP 的最终目标同样不受本地 DNS 检查约束；应只使用可信且自行执行相应目的地址限制的代理。

**执行风险**：`shell` 和文件工具以 kithd 进程的身份运行在 kithd 所在机器上。开放远程访问等于把这台机器的 shell 交给持有凭据的人（§13）。

---

## 20. 组件一览：现状、目标与任务

这张表是**唯一的组件现状总表**：把本文各章的组件汇总起来，逐个标明现状和目标，并列出对应任务。其他文档不再复述「已实现 / 进行中」；任务做完时在同一个 PR 里更新这里（规则见 [AGENTS.md](../AGENTS.md) §7）。

| 组件                  | 本文      | 代码位置                                                                              | 现状                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                      | 目标                                                                                                     | 任务                                                                                                                                                                                                                                                                   |
| --------------------- | --------- | ------------------------------------------------------------------------------------- | --------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- | -------------------------------------------------------------------------------------------------------- | ---------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| Crate 划分            | §3        | `crates/*`                                                                            | crate 地图见 [AGENTS.md](../AGENTS.md) §2，全部可构建                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                     | 不新增 crate，办公插件以后各自独立 crate                                                                 | K-001                                                                                                                                                                                                                                                                  |
| 客户端错误提示        | §14       | `kith-ui/src/error_ui.rs`                                                             | 桌面和 Web 共用字段提示、可选文本、诊断详情和通知，见[错误提示](design.md#错误提示)                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                       | 同一错误只在相关位置显示                                                                                 | K-274                                                                                                                                                                                                                                                                  |
| 进程与客户端          | §2、§14   | `kithd`、`kith`、`kith-desktop`、`kith-web`、`kith-client`                            | CLI、桌面和 Web 已连通，桌面和 Web 支持管理待处理消息、对话导航、图片附件和 Git 状态（K-207、K-208、K-214、K-150、K-210），macOS 支持从 Dock 重开主窗口（K-218），Windows 桌面使用 GUI 子系统（K-216），Windows 和 Linux 提供独立窗口栏（K-217），桌面支持跨服务的完成和待处理通知（K-154），支持 TLS 和设备令牌；CLI 支持分层帮助，`kith status` 查询目标服务，`kith service status` 查询本机服务管理器，安装、启停和登录自启分别控制（K-220）；桌面可同时连接本机和多台远程服务、侧栏显示当前服务的项目和会话并浏览远程文件（K-228、K-230、K-234）；本机远程入口可独立开关（K-232）；多服务与多客户端验收已通过（K-235）；设置改为全窗口页面并按本地应用与当前服务分区，本机可管理 Web 口令（K-237、K-253）；桌面端与 CLI 支持一键打开 Web 与快速登录链接/二维码（K-246）；Web 端支持只读文件树与预览读取（K-183），并具备 PWA 静态壳与 `< 768px` 独立移动端布局：安全区留白、单行胶囊输入栏、`+` 合并选项面板、预览标签条，回到前台或网络恢复后自动重连事件流（K-078）；产物记录（左侧聚合页、对话内显示、右侧面板只列当前会话产物、本机外开/远程预览下载，K-212）；消息可复制原文或 Markdown，也可引用到输入框（K-241）；对话详细与简洁模式共用可折叠、独立滚动的过程汇总块，文件改动与产物共用一张结果卡片并在整块结束后显示，审核可打开历史 edit 片段；输入框工具栏在附件旁提供权限模式切换（草稿页与会话内均可），点击文本控件外部统一失焦；`+` 菜单区分添加图片与引用文件（远程和 Web 上传到 `.kith/uploads/`）；审批、提问、记忆卡片内长文本换行，已确认记忆可展开；设置页统一列表图标操作，提供十套明暗配色（K-269）；回合显示耗时、输出速度与文件变化卡片，卡片默认最多列出五个文件，审核可打开该回合全部差异并用上一个、下一个切换，右侧「变更」与「文件」在底栏搜索框右侧切换筛选（变更：未提交 / 自上回合；文件：显示选项，可恢复默认）；两类安装包均自动加载随包 Web 资源，源码运行自动查找 `crates/kith-web/www`；macOS 桌面端「设置 → 关于」支持一键软链 `kith` CLI，Server 安装脚本支持交互确认、首次启动询问与静默参数（K-238）；工具结果带状态（成功、错误、已拒绝、已停止、已取消），界面按状态显示本地化文案，只有真正出错才用红色；中断的回合给出「回合已停止」提示，取消等待权限的请求显示已停止（K-261）。长会话历史分页、滚动加载与会话内存缓存（K-263）；可变高度虚拟列表与 Markdown 状态缓存（K-265）。界面细节见 §14.3，会话自动命名（K-270），过程标题计时与历史浮岛导航（K-271），设置分类与服务连接弹窗（K-272），统一报错提示与一键复制（K-273）；后台 shell 与任务托盘、右侧任务面板和任务详情标签页（K-179、K-213），可从托盘和面板强制停止运行中的后台 shell 与子任务 | UDS（K-070）、Web 无障碍与输入法验证（K-117、K-118）、内置终端与终端列表（K-061）、系统图标切换（K-197） | K-037–K-045、K-061、K-069–K-071、K-074–K-078、K-117、K-118、K-145、K-150、K-154、K-157、K-170–K-176、K-183–K-205、K-207、K-208、K-210、K-212、K-213、K-227–K-230、K-232–K-235、K-237、K-238、K-241、K-246、K-247、K-253、K-261、K-263、K-265、K-269–K-273、K-275–K-279 |
| Agent 主循环          | §4        | `kith_core::agent`、`kith_core::session`                                              | L1–L11 已实现                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                             | 死循环防护（L12）暂缓                                                                                    | K-011–K-025、K-110、K-111                                                                                                                                                                                                                                              |
| 上下文压缩            | §6        | `kith_core::compaction`                                                               | 阶段式压缩、真实 usage、未知窗口 64k、手动压缩与会话分叉                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                  | 后台预摘要                                                                                               | K-026、K-027、K-073、K-091、K-139                                                                                                                                                                                                                                      |
| Subagent              | §5        | `kith_core::subagent`、`kith_core::extensions`                                        | 深度 1、并发、结构化返回、`agents/*.md` 自定义 agent 与子会话持久化已实现（K-141）；Auto 分类器的委派与返回检查、`task` 的 `resume` 续跑已实现（K-090）；运行中的子任务可在任务托盘和任务面板里停止，`GET /v1/sessions/{id}/subagents` 列出运行中子任务（K-213）                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                          | 嵌套评估（K-108）；任务面板里可强制停止运行中的子任务（K-213）                                           | K-028、K-090、K-108、K-141、K-213                                                                                                                                                                                                                                      |
| 权限                  | §7        | `kith_core::permission`                                                               | 引擎、模式、审批和规则持久化已实现（审批卡片平铺允许一次、总是允许（仅会话）、总是允许（本项目）和拒绝，K-167）；Auto 分类器按回合选择模型（K-088、K-215）。新会话默认权限和沙箱设置自动保存，当前会话在输入框切换权限（K-202）。Beast 关闭会话命令沙箱（K-206），设置页支持增删改三种效果的全局规则，可一次添加多行动作与匹配内容（K-209）                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                               | —                                                                                                        | K-020、K-062、K-132、K-133、K-138、K-088、K-206、K-209                                                                                                                                                                                                                 |
| 工具                  | §8        | `kith-tools`、`kith-sandbox`、`kith_core::checkpoint`、`kith_store::checkpoint_repo`  | 11 个内置工具（`read`、`write`、`edit`、`glob`、`grep`、`shell`、`shell_job`、`web_fetch`、`todo`、`task`、`ask_user`；`web_search` 无 key 时不注册），含后台 shell（K-179：`shell` 的 `background: true`、前台超时后转入后台、用户停止回合则真正停止、`shell_job` 读取/状态/停止、最近 30,000 字符内存窗口与会话 `shell.log`）；文件路径风险、Windows 解释器选择（§7.3）、`web_fetch` / `web_search` 的 SSRF 防护（`web_search` 走 Tavily，无 key 不注册，K-178）、按 turn 检查点撤销，以及 `shell` 的 OS 沙箱已实现（后台 shell 同样走沙箱）。Windows 启动探测见 §7.6（K-224），子进程工作目录剥离 `\\?\` 扩展路径前缀（K-239）                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                         | 11 个内置工具：+`shell_job`（`shell` 增加 `background`，后台 shell 走同一套沙箱）                        | K-030–K-032、K-063–K-066、K-133、K-137、K-140、K-142、K-097–K-099、K-179、K-239                                                                                                                                                                                        |
| 插件                  | §9        | `kith-plugin-api`、`kithd/src/plugins.rs`、`kith/src/plugin.rs`                       | Builtin 与 Process runtime；目录监听热插拔、原子替换与崩溃自动重启已实现（K-084）；全局 / 项目覆盖开关持久化（界面二态开关，K-256）、按需启动、`plugin_load` 按需加载、提示词段和设置页开关已实现（K-158b–f）；进程插件与 MCP 子进程走与 `shell` 相同的 OS 沙箱，状态在 `GET /v1/plugins` 与 `kith plugin list` 可见（K-180）                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                             | 按全局和按项目的开关、零上下文开销、办公插件（可选、非内置）、Wasm runtime                               | K-067、K-068、K-084、K-158、K-085、K-086、K-094、K-095、K-096、K-149                                                                                                                                                                                                   |
| MCP                   | §9.6      | `kithd` 适配器（K-087）                                                               | 全局与项目各用一份 mcp.json（K-219），支持 stdio、Streamable HTTP、旧式 SSE；设置页可管理服务（K-254）；本地 stdio server 子进程走 OS 沙箱（K-180）                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                       | MCP server 有全局与项目开关，项目声明须显式开启；OAuth 暂缓                                              | K-087、K-156、K-254                                                                                                                                                                                                                                                    |
| Skills                | §9.7      | `kith_core::extensions`、`kith_protocol::extensions`、`kithd`、`kith`、`kith-ui`      | 全局与项目（`.kith` / `.agents` / `.claude`）与插件自带目录加载、`skill` 工具按需读全文与斜杠命令展开已实现（K-141）；全局 / 项目开关（设置页、`kith skill`、HTTP 接口）与插件 `skills/` 目录已实现（K-158g）；设置页二态开关与用户级技能目录已实现（K-256）                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                              | —                                                                                                        | K-141、K-158、K-158g                                                                                                                                                                                                                                                   |
| 两层记忆              | §12       | `kith_store::memory_plugin`、`kith_store::memory_markdown`、`kith_plugin_api::memory` | 全局 / 项目两层记忆已实现，`[memory] write_mode` 默认询问，回合结束和压缩前可新增、更新、删除记忆并在对话中确认；设置页「记忆 / 项目」支持查看、编辑与删除；全局开关 `[memory] global`、项目开关和「使用全局记忆」已分开（K-176、K-240）                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                  | —                                                                                                        | K-067、K-073、K-127、K-093、K-176、K-240                                                                                                                                                                                                                               |
| 存储与数据模型        | §11       | `kith-store`、`kith-protocol::{model,ids}`                                            | 用户目录和应用数据目录分开（K-219），owner + 项目 + 会话、会话标题/归档/删除与用量记录已实现，支持模型自动命名与重新生成（K-270）                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                         | 数据库备份与数据保留                                                                                     | K-004、K-015–K-018、K-120–K-123、K-128、K-135、K-136、K-151、K-155、K-159                                                                                                                                                                                              |
| i18n                  | §18       | `kith-i18n`、`kith_protocol::locale`、`kith_ui::i18n`                                 | 桌面、Web、CLI 与稳定错误码文案已接入；界面语言和颜色模式默认可跟随系统，macOS 切回跟随系统时解除应用外观锁定（K-175、K-202）                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                             | —                                                                                                        | K-006、K-053、K-112、K-113、K-116、K-129、K-144、K-175                                                                                                                                                                                                                 |
| Web 传输与鉴权        | §2.4、§13 | `kith-client::{fetch_sse,sse}`、`kithd/src/{auth,listen,tls,tailscale}.rs`            | WASM 传输、静态托管、Cookie、CORS、口令登录、内置 TLS 与设备令牌；撤销设备会关闭派生会话和事件流（K-233）；本机远程入口可独立开关（K-232）；远程入口、设备令牌与口令管理端点限制为本机 daemon token 及 `Local` 浏览器会话（K-236）；一次性浏览器登录码及 Tailscale Serve/Funnel（K-246、K-247）；登录页按深浅色自适应并带显示/隐藏凭据按钮，回到前台、网络恢复或流空闲超时后重连事件流，页面背景和 `theme-color` 跟随应用内主题；`kithd` 对 JSON 和接口响应做 brotli/gzip 压缩（SSE、图片除外），静态托管直接发送预压缩的 `.br`/`.gz`，带 `v` 的 `/pkg/*` 用 `immutable` 长缓存，`/`、`/index.html`、`sw.js`、manifest 用 `no-cache`，`sw.js` 对 `/pkg/*` 缓存优先，打开会话的快照请求有 15 秒超时并退避重试三次（K-260）；release WASM 经 `wasm-opt -Oz` 优化后再预压缩（K-264，体积见 web.md）                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                          | 保持不变                                                                                                 | K-075–K-077、K-079、K-145、K-232、K-233、K-236、K-246、K-247、K-260、K-264                                                                                                                                                                                             |
| 配置（`config.toml`） | §11.2     | `kithd`（读写 owner 配置与 provider 设置）、`kith_core::provider::registry`           | 会话读取、`GET/PUT /v1/config`、provider 选择与 API key 已实现；界面偏好与 `busy_mode` 存客户端本地，服务端配置按当前服务保存（K-175、K-193、K-229、K-237）；出站代理设置已实现，范围与安全边界见 §19（K-258）；配置读改写与注册表重建共用一把写锁，`PUT /v1/config` 校验 `previous` 快照（K-259）                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                        | —                                                                                                        | K-042、K-130、K-134、K-175、K-229、K-237、K-258、K-259                                                                                                                                                                                                                 |
| Provider              | §10       | `kith_core::provider`、`kithd::oauth`                                                 | OpenAI-compatible、OpenAI Responses（含 ChatGPT OAuth 订阅登录）、DeepSeek、Anthropic（含 prompt caching）、Command Code 聚合 provider（含会话请求头，K-268）、内置模型目录、按模型设置思考模式                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                           | Gemini、本地模型预设、OpenRouter、OpenCode Zen / Go                                                      | K-003、K-011、K-029、K-033、K-034、K-042、K-046、K-092、K-146、K-153、K-160、K-161、K-163、K-164、K-177、K-182、K-268                                                                                                                                                  |
| 项目指令              | §4.3      | `kith_core::instructions`                                                             | 已实现                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                    | 不变                                                                                                     | K-072                                                                                                                                                                                                                                                                  |
| 安全边界              | §19       | 见 §19、`kith-sandbox`                                                                | 网络入口、token、Cookie、TLS 与设备令牌、文件路径边界、`web_fetch` / `web_search` SSRF 防护、密钥脱敏，以及 `shell` 和插件 / MCP 子进程的 OS 沙箱已实现（K-180）                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                          | Windows 网络强制                                                                                         | K-041、K-077、K-132、K-133、K-142、K-143、K-145、K-097–K-099、K-180、K-181、K-210                                                                                                                                                                                      |
