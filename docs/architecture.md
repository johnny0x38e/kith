# Kith 架构文档

> 状态：描述**目标架构**（单用户；编程为核心，办公通过可开关的插件兼顾）。初版 2026-12-06；2026-12-09 按新方向整体修订，并逐个组件标明**现状**与**目标**。产品目标与里程碑见 [ROADMAP §0](plan/ROADMAP.md#0-产品目标)。
> **2026-12-09 方向调整**：Kith 转为以编程为核心、办公通过可开关的插件兼顾的单用户 agent，无 profile、无多用户；§1、§11–§13 已重写，其余章节里的 Workspace / User / Profile、household / team 说明已逐处改过或标注作废。决定与原因见 [ROADMAP](plan/ROADMAP.md) §2.0，目标数据模型见 [data-model.md](data-model.md)。协议、存储、服务端和 UI 已切换；剩余回归见 TASKS 的 M3.5（K-131）。
> 范围：整体架构；代码见 `crates/`，本文引用的 crate、模块和类型与代码一致。§15 是 v0.1 初稿的里程碑，只保留供对照。
>
> **怎么区分现状与目标**：标「**现状**」的是代码今天的样子；标「**目标**」「**计划**」的是要做的；没有标注的描述按目标读。各组件的现状、目标和对应任务的总表见 §20。
> 说明：对 Pi / Claude Code / Codex / OpenCode / Goose 的要点来自其公开文档与第三方分析（见 §17），具体实现细节以各项目当前源码为准；GPUI Kit 的事实来自 crates.io 与仓库源码（见 §14）。

---

## 1. 目标与非目标

### 1.1 目标

1. **以编程为核心，办公通过可开关的插件兼顾**：给开发者本人用，单用户（kithd 的 owner）。编程是核心；办公能力（文档、浏览器和桌面控制、定时任务）仍在计划内，但不是核心，以**可选、非内置**的插件提供，能开启和关闭，关闭时不向 LLM 上下文加入工具、提示词或 skills，以减轻上下文压力（2026-12-09 决定）。不做家庭助手和小企业场景。
2. **纯 Rust**：core、CLI、客户端、插件宿主全是 Rust；客户端 UI 用 GPUI Kit（桌面 + WASM Web）。不引入 Node / Python 运行时依赖。
3. **core 作为独立服务 `kithd`**：UI 与 CLI 都是它的客户端；会话在客户端断开后继续跑（长任务、多端接力、远程访问自己的 kithd）。
4. **core 从零自写**，借鉴 Pi（极简 loop + 会话树）、Claude Code（权限模式 + auto 分类器 + subagent 隔离上下文）、Codex（线程/轮次/item 协议、审批 + 沙箱）、OpenCode（C/S + SSE + SQLite + 通配规则）、Goose（inspector 链、MCP 化扩展）。**不使用 ACP**。
5. core 只含：主循环、上下文压缩、subagent、自动权限、常用编码工具（read/write/edit/glob/grep/bash…）。其余能力为**热插拔插件**：记忆（内置）、MCP 与第三方进程插件；文档、浏览器/桌面控制、定时任务属于办公类，是可选插件，不是内置插件，可开启和关闭（开关见 K-158）。
6. 数据模型：**单一 owner → 项目 → 会话**；记忆两层：**全局 / 项目**。没有 Workspace / User / Profile。
7. 默认安全：本机默认只监听 loopback；任何会改变外部世界的动作（R3）不会被自动放行。

### 1.2 非目标

- 不做原生移动端（iOS/Android）；Web/PWA 先顶上（评估见 K-109）。
- 不做多用户、多租户或 SaaS，不做 profile、家庭和团队模式：一个 kithd 只服务它的 owner（可以远程访问自己的 kithd，见 §13）。
- 不做家庭助手和小企业场景。办公能力不属于核心：以可选、非内置的插件提供，能开启和关闭，关闭的插件不进入 LLM 上下文。
- 不兼容 ACP；MCP 仅作为**可选适配**（见 §9.6；Q1 已决定），不是内部协议。
- 不自研模型、不做模型微调、不做向量数据库产品（记忆检索先 FTS5，向量可选）。
- OS 沙箱只约束 agent 拉起的 shell，不替代权限模式；新安装默认开启，平台机制不可用时仍执行命令并标明 unavailable（K-097–K-099，2026-12-12）。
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
- 进程插件与内置插件：第三方和办公插件（文档、浏览器 / 桌面控制、定时任务）走进程插件的 stdio JSON-RPC；本地 MCP server 是子进程，远程 MCP 由独立的适配器子进程连接，两者均使用插件开关。只有记忆插件是内置（进程内 trait）。办公插件是可选、非内置的，受工作模式和插件开关控制（§9.5）。
- 桌面端首次启动：探测 `kithd` → 没有就拉起（用户级服务：launchd / systemd --user / Windows Task Scheduler），再连接。
- 工具在 **kithd 所在机器** 上执行（read/write/bash 作用于 kithd 主机的文件系统）。Web 端因此只能操作 kithd 所在主机，无法直接碰浏览器所在电脑的文件——这是设计取舍（见 §14.3）。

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

### 2.3 API 草案（M0 子集加粗）

```
GET    /healthz                               **
GET    /v1/version                            **  { protocol, plugin_api, version }
GET    /v1/projects                              项目列表，按最近使用排序
PATCH  /v1/projects/{id}                         改项目默认工作模式（K-158）
PUT    /v1/projects/{pid}/plugins/{id}           设置 / 清除项目插件覆盖 { enabled: bool|null }
POST   /v1/sessions                           **  CreateSession（可指定 expected_project_id 校验目录归属）
GET    /v1/sessions                               列表（可按 project 过滤）
GET    /v1/sessions/{id}                      **  快照（active branch 消息 + 状态）
PATCH  /v1/sessions/{id}                          重命名 / 归档
DELETE /v1/sessions/{id}                          删除会话
POST   /v1/sessions/{id}/messages             **  SendMessage → 202，事件走 SSE
GET    /v1/sessions/{id}/events               **  SSE，Last-Event-ID = seq
POST   /v1/sessions/{id}/steer                    Steer（下个安全点插入）
POST   /v1/sessions/{id}/interrupt            **
POST   /v1/sessions/{id}/permissions/{pid}    **  ResolvePermission
PUT    /v1/sessions/{id}/mode                     SetMode（权限模式）
PUT    /v1/sessions/{id}/work-mode                切换工作模式（K-158）
GET    /v1/sessions/{id}/context                  下一个 turn 的工具、提示词段、skills、插件和粗略 token 数
GET    /v1/plugins?project=&work_mode=            插件列表，带全局 / 项目覆盖和生效状态
PUT    /v1/plugins/{id}/global                    设置 / 清除全局覆盖（关时停进程，开时由 turn 按需启动）
POST   /v1/sessions/{id}/compact                  手动压缩
POST   /v1/sessions/{id}/fork                     从某 entry 分叉
GET/PUT /v1/config, /v1/rules, /v1/memory/*, /v1/plugins/*
```

### 2.4 WASM 客户端可用的传输

- 浏览器端只用 `fetch`（POST + 流式 `ReadableStream` 解析 SSE）。不用 `EventSource`（无法带 `Authorization`；同源可用 cookie 时可退而求其次）。
- `kith-client` 的 `Transport` trait 是 `?Send`，原生实现（reqwest）与 WASM 实现（`web-sys` fetch）共用；`kith-protocol` 无任何 IO 依赖，可编到 `wasm32-unknown-unknown`。
- Web 客户端由 `kithd` 作为静态资源托管（同源，免 CORS）；跨域部署需显式配置 CORS allow-list。
- 鉴权：同源用 `HttpOnly; SameSite=Strict` cookie；CLI/桌面用 bearer token。

---

## 3. Crate 划分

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

  tools --> proto
  tools --> sandbox
  sandbox --> proto
  kithd --> sandbox
  kith --> sandbox
  papi --> proto
  papi --> tools
  core --> proto
  core --> tools
  core --> papi
  store --> proto
  store --> core
  client --> proto
  i18n --> proto
  kithd --> i18n
  kith --> i18n
  desk --> ui
  ui --> client
  ui --> proto
  web --> i18n
  kithd --> core
  kithd --> store
  kithd --> papi
  kith --> client
  web --> client
```

| Crate             | 职责                                                                                                                                           | 备注                                                                                                                |
| ----------------- | ---------------------------------------------------------------------------------------------------------------------------------------------- | ------------------------------------------------------------------------------------------------------------------- |
| `kith-protocol`   | ID、`Message`/`ContentBlock`、`AgentEvent`、`ClientCommand`、`Risk`/`PermissionMode`、`MemoryScope`、`Project`、owner 配置类型                 | 只依赖 serde；**必须保持 wasm 可编译**。已使用 `Project` / `ProjectId` / `OwnerConfig`；旧身份类型和 `authz` 已移除 |
| `kith-sandbox`    | OS 沙箱：策略、状态行、helper 进程。macOS Seatbelt、Linux Landlock + seccomp（可选 bubblewrap）、Windows restricted token                      | **不进 wasm**。本 crate 允许 `unsafe`（系统调用），工作区其余 crate 仍 `forbid`。借用 Codex 的部分见仓库 `NOTICE`   |
| `kith-tools`      | `Tool` trait、`ToolRegistry`（turn 级 snapshot）、内置 read/write/edit/glob/grep/bash/web_fetch/todo/ask_user                                  | bash 经 tree-sitter 评估风险后，按会话沙箱策略改写要启动的命令                                                      |
| `kith-plugin-api` | `Plugin`、`PluginManifest`、`Capability`、`Hook`、`MemoryProvider`、`PluginHost`、`HostApi`                                                    | 与运行时无关；子进程/WASM 适配器在 kithd 内实现                                                                     |
| `kith-core`       | `Agent` 主循环、`Provider` trait（+`MockProvider`）、`PermissionEngine`、`CompactionPolicy`/`compact`、subagent、`SessionState`/`SessionStore` | 无网络服务、无 UI；已含可运行的循环 + 单测                                                                          |
| `kith-store`      | SQLite 迁移、仓库层、数据目录布局（见 §11 与 `docs/data-model.md`）                                                                            | 已使用单 owner schema、项目仓库和两层记忆                                                                           |
| `kith-i18n`       | 内嵌 Fluent 资源（en、zh-CN）、按请求的 locale 查找、回退链、系统提示词本地化                                                                  | 纯 Rust，**wasm32 可编**；详见 §18                                                                                  |
| `kith-client`     | `Transport` trait、`Endpoint`；原生 HTTP + SSE（`http_sse`、`http_command`）、浏览器 fetch + SSE（`fetch_sse`）、共用 SSE 解码（`sse`）        | 前端共享；两种传输都已实现（K-043、K-075）                                                                          |
| `kith-ui`         | 桌面和浏览器共用的 GPUI 视图                                                                                                                   | 依赖 `kith-client`、`kith-protocol`、`kith-i18n`。侧栏按项目分组，设置页写回 owner 配置；`gpui` feature 默认关闭    |
| `kithd`           | axum 服务、鉴权（token + Cookie）、会话调度、事件扇出、插件宿主、Web 静态托管                                                                  | 已实现单 owner 会话、SSE、审批、插件路由、Web 托管与 owner 配置读写                                                 |
| `kith`            | CLI（clap）                                                                                                                                    | `run`、`chat`、`project list`、`daemon`、`plugin` 已实现；可按项目 ID 创建会话                                      |
| `kith-desktop`    | 桌面窗口入口                                                                                                                                   | 视图在 `kith-ui`；`gpui` feature 默认关闭，原因见 §14                                                               |

后续新增：`kith-provider-*`（各家 LLM 适配，目前放 core 内模块）、`kith-plugin-*`（官方插件）。`kith-web`（WASM 入口）已建。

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
- **tool_use / tool_result 配对不变量**：任何中断/拒绝/错误路径都必须产生 `tool_result`，且工具结果逐条写入存储、加载时按 `tool_use` 顺序合并并补齐未配对条目（L9）。压缩切分也遵守该不变量（§6）。
- **Steering 与 follow-up**（L4）：`Steer` 在 `between_steps()` 一次注入全部排队消息；`SendMessage` 在 session 忙时写入 SQLite 队列，turn 结束后逐条开启新 turn；`SendNow` 先中断当前 turn 再优先执行。
- **取消**：`CancellationToken` 贯穿 provider 流、权限等待与工具执行（bash 用 `kill_on_drop`）。
- **工具快照**：每个 turn 开始取 `ToolRegistry::snapshot()`，插件热插拔不影响进行中的 turn（OpenCode 的 tool snapshot 思路）。
- **并发**（L2、L10）：同一 step 内连续满足 `ToolSpec.read_only` 且 `assess` 风险为 `ReadOnly`（R0）的工具调用合并为并发批，其余工具独占执行；同批多个 `task`（subagent）也可并发，上限 4。审批按模型顺序串行进行，结果按模型顺序提交。
- **两层重试**（L6）：HTTP 建流层与流中途中断（step 层，仅在本 step 尚未开始执行任何工具时）共享重试策略，最多尝试 5 次，初始 1s 指数退避（单次封顶 30s，±20% 抖动），优先遵守 `Retry-After`（上限 5 分钟）；仅对 429、5xx、529、传输错误与 DeepSeek `insufficient_system_resource` 重试。`ContextOverflow` 触发一次强制压缩后重试，二次失败则终止。

### 4.2 事件模型

`AgentEvent`（见 `kith-protocol::event`，L5）：消息、工具调用、压缩与 subagent 均分配唯一 `ItemId`，经 `ItemStarted` / `ItemDelta` / `ItemCompleted` 表示生命周期；另含 `TurnStarted`、`PermissionRequested` / `PermissionResolved`、`UsageUpdated`、`RetryScheduled`、`TurnFinished(StopReason)`、`Error`。其中 `ItemDelta` 为瞬时事件（占用会话事件序号但不落库），其余为持久事件（支持 SSE `Last-Event-ID` 补发）。

`EventSink` 由 kithd 实现：加 `seq` → 稳定事件落库 → 广播给订阅者。这使 loop 本身对传输层一无所知，也便于测试（`VecSink`）。

### 4.3 System prompt 组成

`base instructions` + **工作模式段**（K-158a，按会话当前模式每个 turn 生成）+ 项目指令文件（只读 `AGENTS.md`/`CLAUDE.md`，Q12 已决定不引入 `KITH.md`；从 Git 根到工作目录按父到子合并）+ **两层记忆注入块**（§12）+ 工具 spec + skill 描述（按需加载全文，Pi 做法）。每段按内容 hash 记录，变更时发增量更新而非整段重发（利于 prompt cache）。

---

## 5. Subagent 模型

**定义**：subagent = 一个**子 session**（`sessions.parent_session_id` 非空），拥有独立上下文窗口、收窄的工具集、不会比父更宽松的权限；只有它的**最终消息**回到父上下文（Claude Code / OpenCode / Goose 共识）。

实现（`kith_core::subagent` + `Agent::run_subagent`）：

- 触发：模型调用 loop 内置工具 `task { agent, prompt }`（由 loop 拦截，不是普通 `Tool`）。
- `SubagentSpec { name, system_prompt, tools(allow-list), mode, max_steps, model }`；内置 `explore`（只读：read/glob/grep，`Plan` 模式，可配便宜模型）与 `general`；自定义 agent 以 `agents/*.md`（frontmatter + 提示词）声明，从 `KITH_HOME/agents/` 与项目 `.kith/agents/`（兼容 `.claude/agents/`）加载（K-141 已实现）。
- **权限只能收紧**：子 mode = `tighten(parent, requested)`（严格度 Plan < DontAsk < Manual < AcceptEdits < Auto 中取更严者）；规则集继承父的全部 deny；子不能获得父没有的工具。
- **深度**：MVP 限 1（`MAX_SUBAGENT_DEPTH = 1`，subagent 不能再起 subagent，与 Goose 一致；OpenCode 为可配深度）。放开需先解决预算与审批归属问题。
- **审批冒泡**：子 session 的 `PermissionRequested` 事件转发给父会话的客户端，并带 `subagent` 名字做归属；不转发子的文本流（只发 `SubagentStarted/Finished`，UI 可展开查看子会话）。
- **预算**：`max_steps`、token 上限、墙钟超时；超限返回已有结果 + 说明。
- **并行**：同一 step 里多个 `task` 调用可并行（上限 `max_parallel_subagents = 4`），M1 实现。
- **自动审批的递归**：参考 Claude Code：委派时与返回时各过一次检查（委派时可拒绝，返回时仅警告，防止子 agent 输出里的注入）。M2 随分类器一起做。

---

## 6. 上下文压缩策略

参考：Claude Code（多阶段：预算裁剪 → snip → microcompact → context collapse → 自动摘要）、OpenCode（窗口 − max(15%, 16k) 触发，保留最近 ~15k tokens，溢出时压一次重试）、Goose（80% 阈值，摘要 + 隐藏旧消息）、Pi（压缩 = 在树里插入 summary entry，原文保留）。

**Kith 采用「由便宜到昂贵」的阶段式策略**（`kith_core::compaction`）：

| 阶段            | 触发                                         | 动作                                                                                                                               | 有损?                |
| --------------- | -------------------------------------------- | ---------------------------------------------------------------------------------------------------------------------------------- | -------------------- |
| 0. 入口限流     | 每次工具返回                                 | 工具自带输出上限（bash 30k 字符，read 默认 2000 行），超出落临时文件并给出路径提示                                                 | 否（可再读）         |
| 1. Microcompact | `used ≥ threshold`                           | 除最近 `keep_tool_results`（默认 6）条外，旧 `tool_result` 内容替换为 `[cleared old tool result: N chars]`，保留 `tool_use` 与配对 | 轻（可重新执行工具） |
| 2. 摘要压缩     | 阶段 1 后仍 `≥ threshold`，或用户 `/compact` | LLM 生成结构化摘要替换头部，保留尾部约 `keep_recent_tokens`（默认 20k）原文                                                        | 有损                 |
| 3. 溢出恢复     | provider 返回 `ContextOverflow`              | 强制执行 1→2，重试同一 step 一次；再失败则终止并提示                                                                               | 有损                 |

- `threshold = window − max(window × 15%, 16k)`（窗口 < 32k 时只用比例）。`window` 取自 `ModelInfo.context_window`；未知窗口时按保守值 64k 处理（`compaction.rs` 的 `UNKNOWN_CONTEXT_WINDOW`，K-027 已实现，L8）。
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

| 级别              | 含义                                     | 例子                                                                           |
| ----------------- | ---------------------------------------- | ------------------------------------------------------------------------------ |
| **R0 ReadOnly**   | 只读、在允许根目录内                     | read/glob/grep；`git status/diff/log`                                          |
| **R1 LocalWrite** | 项目内可撤销的修改                       | write/edit；`mkdir/mv/cp`                                                      |
| **R2 Exec**       | 任意命令执行、联网出站、项目外写入、装包 | 一般 bash、`curl`、`cargo install`、插件的浏览器点击                           |
| **R3 Critical**   | 破坏性或对外可见/不可撤销                | `rm -rf`、`git push --force`、发消息/邮件、付款、修改凭据、删除记忆/工作区数据 |

工具的 `assess()` 给出初始风险，**权限引擎只能抬高、不能压低**。插件工具必须在 manifest 里声明默认风险。

### 7.2 评估顺序（`PermissionEngine::evaluate`）

规则：`Rule { effect: allow|ask|deny, action(glob), resource(glob), scope }`，`action` 形如 `fs.read` / `fs.write` / `bash.exec` / `net.fetch` / `plugin.<id>.<tool>`；`resource` 为路径、命令行、URL 等。分层：**global < project < session**。

```mermaid
flowchart TD
  A["PermissionRequest<br/>(action, resource, risk)"] --> B{"任意层有匹配的<br/>deny 规则?"}
  B -- 是 --> DENY["Deny"]
  B -- 否 --> C{"mode = Plan<br/>且 risk > R0?"}
  C -- 是 --> DENY
  C -- 否 --> D{"有匹配的<br/>allow/ask 规则?<br/>(层级高者后写, last-match-wins)"}
  D -- allow --> ALLOW["Allow"]
  D -- ask --> ASK["Ask human"]
  D -- 无 --> E{"mode 默认策略"}
  E -- "R0" --> ALLOW
  E -- "Manual: R1+" --> ASK
  E -- "AcceptEdits: R1" --> ALLOW
  E -- "AcceptEdits: R2+" --> ASK
  E -- "Auto: R3" --> ASK
  E -- "Auto: R1/R2" --> CLS["Classify<br/>(规则→静态分析→LLM)"]
  E -- "DontAsk" --> DENY
  CLS -- allow --> ALLOW
  CLS -- block --> DENY
  CLS -- unsure --> ASK
```

- **deny 绝对优先**（跨层、任何 mode，包括 Auto），借鉴 Claude Code「deny 规则在所有模式下生效」。
- 单 owner：规则只有 owner 一个人写，没有角色分级，也没有「Restricted 用户地板」（原 household 设计作废）。
- 文件工具按项目根和规范化路径（含符号链接）评估风险：项目根外读写为 R2；受保护路径（`.git/`、`~/.ssh`、`~/.kith`、shell rc 文件）写入为 R3。显式 allow 规则仍可覆盖。
- 「Always allow」产生规则：客户端选择 scope（session / project / global）与 pattern，kithd 写入 `permission_rules`；创建和恢复会话时加载对应层，重启后仍生效。
- 所有判决写入 `tool_calls`（什么工具/动作/资源、风险、决定、由谁决定：rule|mode|classifier|human）。

模式（`PermissionMode`）：`Plan`（只读探索）· `Manual`（默认）· `AcceptEdits` · `Auto` · `DontAsk`（无头/定时任务：未预批准即拒绝，不卡死）。**没有 bypass 模式**（Claude Code 的 `bypassPermissions` 仅限隔离容器；Kith 若要加，只能在 CLI 且需沙箱存在，见 Q7）。

### 7.3 Bash 命令分析（M1）

- 用 `tree-sitter-bash` 解析成命令 AST，拆出所有子命令（管道、`&&`、`;`、`$(...)`、重定向）；**每个子命令都要过规则**，任一不通过则整体不通过（避免 `ls && rm -rf /` 绕过前缀规则）。
- 白名单只读命令集（`ls/cat/rg/git status|diff|log|show/...`）→ R0；带重定向写入 → R1（目标路径用 fs 规则判断）；`rm -r`、`git push`、`sudo`、`chmod -R`、`curl|sh` 等 → R3；无法解析 → 至少 R2。
- **现状**：`kith_tools::builtin::bash::analyze` 已用 `tree-sitter-bash` 拆出子命令分别评估风险（K-063）。OS 沙箱在权限判定之后套在同一条 shell 上（§7.6）。Windows 上通过 PowerShell 执行（K-137）。

### 7.4 自动审批（Auto 模式）

三级流水线，越便宜越先：

1. **规则**（allow/deny/ask）。
2. **静态分析**（§7.3；路径是否在项目根内；URL 是否在白名单域）。
3. **LLM 分类器**（`AutoApprover`）：参考 Claude Code auto mode ——
    - 两阶段：先判断 `ALLOW` 或 `REVIEW`，需要复核时再判断 `ALLOW`、`BLOCK` 或 `UNSURE`；
    - **reasoning-blind**：分类器只看「用户消息 + agent 的工具调用」，**看不到 agent 自己的文字和工具输出**，以降低被提示词注入带偏的概率；
    - 输入层另有**注入探针**：工具输出（网页、文件、shell 输出）进入上下文前扫描，可疑则附加警告（M2，可选，见 Q8）；
    - 公开数据表明它不是银弹（其「真实越权」漏报率仍有两位数百分比），所以 **R3 永不由分类器放行**，必须有用户在本会话中的明确授权信号或人工确认；
    - 连续 3 次 block 后转人工；unsure 立即转人工。无头场景不能应答时拒绝执行。
4. 分类器可通过 `model.classifier_model` 独立配置 `provider/model`，留空时使用当前会话的主模型；请求超时、失败、响应无法解析、输入超过 64 KiB 或会话含压缩摘要时转人工。

> **现状（K-088，`100ff9a`）**：分类器、独立模型配置和 Auto 入口已接入。关掉沙箱不会跳过分类器。真实模型验收仍待做。

### 7.5 其他场景

- **无头任务（如将来恢复的定时任务插件）**：只允许 `DontAsk`（或 Auto 且无 R3），任务创建时由用户一次性批准其规则集（类似「任务级授权」）。
- 与 **OS 沙箱** 的关系：审批决定能不能跑，沙箱决定跑起来之后能碰什么。两者同时生效。关掉沙箱只去掉 OS 隔离，权限模式和 Auto 分类器不变（§7.6）。

### 7.6 OS 沙箱（K-097–K-099）

实现跟 Codex（`openai/codex`，`codex-rs`，Apache-2.0，提交 `640a5d9`）同一条路：选出后端，把策略变成要执行的命令，由 helper 进程施加限制后再启动用户命令。借用的策略文件和 Linux 过滤代码在文件头标明来源，仓库根目录 `NOTICE` 有汇总。

| 平台    | 后端                                                                                                 | 做得到                                                                                                                                                                                                                               | 做不到时怎么说                                                                                                                                 |
| ------- | ---------------------------------------------------------------------------------------------------- | ------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------ | ---------------------------------------------------------------------------------------------------------------------------------------------- |
| macOS   | `/usr/bin/sandbox-exec` 的 Seatbelt profile                                                          | 默认拒绝；项目和临时目录可写；其余只读；凭据目录和 `.git` 的拒绝规则写在最后（后匹配优先）                                                                                                                                           | 没有 `sandbox-exec` 时命令照常跑，状态是 unavailable                                                                                           |
| Linux   | 探测到 bubblewrap 且用户命名空间可用时：bwrap + 内部 Landlock + seccomp。否则只有 Landlock + seccomp | bwrap 能藏起 `~/.ssh`、`~/.kith` 等目录，并把项目 `.git` 只读挂上。Landlock 允许读 `/`，只给可写根写权限                                                                                                                             | Landlock 规则集 `NotEnforced` 则 helper 失败。探测阶段就不可用时，命令照常跑并标明 unavailable。Landlock 路径的状态写 `read-all write-limited` |
| Windows | `CreateRestrictedToken`（`WRITE_RESTRICTED`）加尽力而为的 Job Object（`KILL_ON_JOB_CLOSE`）          | 只给可写根授予写入 ACE；读仍走原 token。restricting 列表是合成 NT SID、登录 SID 和 Everyone，不含用户 SID。不用 `LUA_TOKEN`。`CreateProcessAsUserW` 返回 1314 时改用 `CreateProcessWithTokenW`；标准句柄或桌面打不开时去掉它们再启动 | 不提升权限时做不到网络限制，状态写 `network not enforced`，命令仍然执行。符号链接和 junction 逃逸记在 K-181                                    |

可写根：项目目录、会话工作目录、系统临时目录，以及平台上的 `/tmp`、`/dev/shm`、`/private/tmp`。掩码路径（仅 bwrap 和 Seatbelt）：`KITH_HOME`、`~/.ssh`、`~/.aws`、`~/.azure`、`~/.kube`、`~/.config/gh`、`~/.config/gcloud`。掩码路径如果是可写根的祖先就跳过，避免把项目藏起来。

网络：`sandbox.network = "restricted"` 时，Linux 拒绝 IP 的 connect 等调用但保留 `AF_UNIX`；macOS 拒绝 `network*` 但保留 unix socket。`enabled` 时允许 IP。Windows 在 restricted 下不声称已经限制网络。

开关：

- 全局 `config.toml` 的 `[sandbox] enabled` 与 `network`。缺文件或然字段时 `enabled = true`、`network = "restricted"`。
- 项目列 `projects.sandbox_override` 为 `NULL`（继承）、`on` 或 `off`。生效值是项目覆盖，没有覆盖就用全局。全局关、项目开，则开；反过来则关。
- `GET/PUT /v1/config` 读写全局。`PATCH /v1/projects/{id}` 的 `sandbox` 取 `inherit` / `on` / `off`。
- 设置页：全局开关和网络随「保存」写入；项目覆盖立即 `PATCH`。桌面和 Web 同一套视图。
- CLI：`kith sandbox`、`kith sandbox on|off`、`kith sandbox network restricted|enabled`、`kith project sandbox ID [on|off|inherit]`。`kith doctor` 多一项 sandbox：开且探测成功为 Ok，关掉或机制不可用为 Warn。
- bash 输出第一行是状态，例如 `[sandbox] on (linux landlock+seccomp, read-all write-limited, network restricted)`、`[sandbox] off`、`[sandbox] unavailable (...); command ran without OS sandbox`。状态不声称没有施加的限制。

关掉之后，bash 启动原来的 `sh -c` 或 `powershell.exe`，权限引擎照常询问或分类。`ToolContext` 的默认沙箱是关，避免既有单测被套进沙箱；kithd 在创建会话、每个 turn 开始、保存配置和修改项目覆盖时，把生效策略写进与 `Agent` 共享的槽。

helper 由 `kithd` 或 `kith` 在解析自己的命令行之前认领 `--kith-sandbox-helper`。限制施加在 helper 进程里，探测也是子进程，避免 Landlock 粘在 kithd 上。探测说可用、真正启动时失败，则把错误返回，不悄悄改成无沙箱。

插件和 MCP 拉起的进程、以及尚未实现的后台 shell（K-179），这轮不进沙箱。前者是 K-180，后台 shell 以后必须走同一套策略。

`kith-sandbox` 是工作区里唯一允许 `unsafe` 的 crate（Landlock、seccomp、`prctl`、Windows token）。其余 crate 仍是 `forbid`。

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

- `ToolContext { session_id, cwd, cancel }`；后续补 `emit_progress`（`ToolCallOutput` 流式输出）、`fs` 抽象（便于沙箱）。单 owner 下不需要身份参数。
- 命名：内置工具无前缀（`read`、`write`…）；插件工具由 registry 加命名空间 `plugin_id.tool`（避免冲突，Goose 同做法）。
- **内置工具集**（先小而锋利，Pi 只有 4 个）：`read`、`write`、`edit`（精确替换，歧义即报错）、`glob`、`grep`（进程内 ripgrep 引擎）、`bash`；M1 追加 `web_fetch`、`todo`、`task`（subagent）、`ask_user`；`apply_patch` 视模型表现再定；M4 计划追加 `web_search`（K-178）与后台 shell（K-179），LSP 语义导航暂不加（2026-12-11 Johnny 决定，难度大）。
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
- 启用与停用：插件可按全局和按项目开启、关闭，工作模式（编码模式 / 办公模式）是预设，见 §9.5；不再按 workspace / user / profile 分层。
- 崩溃隔离：进程插件崩溃只让其工具返回 `Unavailable`；指数退避重启；超过阈值标 `Failed` 并通知。
- 安全：manifest 声明 `capabilities`，安装时由 owner 逐项授权（现状是自动授予全部声明的能力，见 K-149）；进程插件首版依赖「权限引擎 + 审批」。bash 的 OS 沙箱已实现；插件和 MCP 子进程的沙箱是 K-180。

> **现状（K-084）**：`kithd::plugins` 已实现 `notify` 目录监听（带防抖与目录指纹比对）、turn 起始快照与租约排空、以及空闲与调用期崩溃检测和指数退避自动重启（`RestartPolicy` / `PluginLifecycleEvent`）；按项目开关与工作模式过滤由 K-158 实现。

### 9.5 工作模式与插件开关（K-158，2026-12-11 设计已定）

> **状态**：Johnny 于 2026-12-11 确认 D1–D6。K-158a–f 已于 2026-12-11 实现（协议、kithd、CLI、桌面和 Web 界面）；skills 开关（`skill_overrides`）和插件 skills 目录是第二批 K-158g，未实现。

- **两个工作模式**：`WorkMode`（`coding` | `office`，在 `kith-protocol`），与权限模式 `PermissionMode` 区分命名；CLI 用 `--work-mode`，`--mode` 仍是权限模式。模式按会话选择（`sessions.work_mode`），新会话缺省用项目默认（`projects.default_work_mode`，缺省 `coding`）。子会话继承父会话的模式。
- **模式只影响两件事（D2）**：① 插件的默认开关（manifest `work_modes`，缺省两种模式都开）；② system prompt 里的一小段模式说明。**办公模式不去掉任何内置工具**，write / edit / bash 两种模式都有。
- **生效规则（D1，三态覆盖）**：`effective = 项目覆盖 ?? 全局覆盖 ?? manifest.work_modes 含当前模式`。每层都是「开 / 关 / 不设置」，不做会话级覆盖。内置记忆插件 `builtin.memory` 不进这套三态开关。2026-12-13 确认（K-176）：它读写 `[memory] global` 和项目记忆字段，插件页不再另标「由配置文件控制」，见 §12。
- **按需启动（D3）**：每个 turn 开始时算出该会话的生效集合，对还没运行的插件 `ensure_active`；不生效的插件不启动。启动失败不让 turn 失败：这个 turn 不带该插件，会话事件流发一条 `PluginUnavailable` 通知，下一个 turn 再试一次。全局关闭会停掉进程（等租约排空）；项目覆盖关闭只影响该项目的会话，不停进程。
- **快照**：插件快照按插件分片（带 plugin id），turn 开始时只为生效的分片取租约，再并进这个 turn 的 `Agent`。进行中的 turn 保持开始时的快照；开关、模式和项目覆盖的改动从下一个 turn 起生效，不用重启 kithd。
- **零上下文开销**：不生效的插件不贡献工具 schema、提示词段、skills 或 hooks，也不被启动（集成测试用请求体断言验证）。
- **插件提示词段（K-158e）**：manifest 的 `prompt`，或 `initialize` 结果里的 `prompt`（有就覆盖 manifest），单个插件上限 16 KiB（超出截断并标注）。eager 插件和没有工具的插件放在 system prompt 的模式段之后（`## Plugin <id>`），on-demand 插件随 `plugin_load` 结果返回。插件自带的 skills 目录还没做：skills 注册表目前在会话加载时建一次，要改成每个 turn 按生效插件合并，和 K-158g 的 skills 开关一起做。
- **按需加载（D5）**：插件缺省 `load = "on_demand"`：system prompt 只有 `# Available Plugins` 清单（插件 id、一句描述、工具名），完整的工具 schema 在模型调用内置 R0 工具 `plugin_load({ name })` 之后才进入后续请求的 `tools`，插件的提示词段随 `plugin_load` 的结果返回。「已加载」由会话历史推出（成功的 `plugin_load` 调用），不单独存储；被压缩掉以后要重新加载。manifest 写 `load = "eager"` 的插件，工具和提示词段直接进上下文。加载会让下一次请求的 `tools` 变化，prompt cache 失效一次，这是预期代价。清单只列有工具的插件；子 agent 只列它的工具白名单里有的插件工具。历史里已不在 `tools` 里的工具调用照原样回放（Anthropic、OpenAI 兼容、DeepSeek 的请求构造有离线测试；Anthropic 要求带 tool_use 的请求必须有 `tools`，Agent 总会带内置工具，所以不会为空）。
- **切换模式（D6）**：`PUT /v1/sessions/{id}/work-mode` 写 `sessions.work_mode`，追加 `work_mode_change` entry，发持久事件 `WorkModeChanged`；下一个 turn 开始时向上下文追加一行说明。历史完整保留；历史里已不可用的工具调用照原样回放，模型再调用会得到配对的 `unknown tool` 结果。
- **项目声明的插件**：项目目录里声明的 MCP server 等（K-087 以后）永不自动启动，必须 owner 显式开启（项目覆盖为开）。
- **入口**：`kith run|chat --work-mode`、`kith chat` 的 `/work-mode`、`kith plugin list|enable|disable|reset [--project]`、`kith project mode`；桌面和 Web 的会话头部模式切换、设置页插件分区；`GET /v1/sessions/{id}/context` 返回下一个 turn 会发给模型的工具、提示词段、skills 和粗略 token 数。
- **存储**：`plugins.enabled` 可空（NULL = 跟随模式默认）；`project_plugin_overrides(project_id, plugin_id, enabled)`，行不存在 = 不设置。首个正式发布版（非 alpha/beta）之前可原地改 `0001_init.sql` 和配置形状，不加兼容层，发布后只追加迁移。数据库与当前 schema 不一致时仍按 K-166 拒绝启动。

### 9.6 MCP

> 现状：K-087 进行中，本地 stdio、Streamable HTTP 和旧式 HTTP+SSE MCP server 已接入插件宿主；支持全局配置和须显式开启的项目声明。OAuth 授权暂缓（K-156）。

- **定位**：MCP 只作为**可选适配**，不是内部协议（§1.2）。内部插件协议由 `kith-plugin-api` 定义（能表达 hooks、记忆和能力声明）；本地 MCP server 运行在子进程，远程 server 由适配器子进程中的 HTTP 客户端连接，两者共用插件生命周期和开关，工具按 §8 的规则加命名空间。
- **用途**：让 Kith 直接用现成的 MCP server 生态（编码相关的代码索引、Git、数据库，以及办公相关的各种服务），不必为每个服务写插件。
- **开关**：每个 MCP server 有自己的启用状态，可按全局和按项目开启、关闭，不绑定某个工作模式（§9.5）。关闭的 MCP server 不被启动，它的工具 schema 不进 LLM 上下文。
- **权限**：MCP 工具同样经过 `assess` 和权限引擎；风险不低于 R2（外部进程、可能联网）。
- **配置**：全局 manifest 放在 `<KITH_HOME>/plugins/<id>/plugin.toml`；项目声明放在 `<project>/.kith/mcp/<目录>/plugin.toml`，在插件列表中使用 `project_mcp.<project-id>.<manifest-id>` 标识。项目声明只在所属项目可见，必须通过本项目开关显式开启，全局启用或重载不能绕过此要求；修改或删除声明后下次扫描替换或移除实例，已开始的 turn 保留原快照。项目 stdio server 的工作目录是项目根。
- **传输与凭据**：stdio 使用 `runtime.kind = "mcp_stdio"`、`command`、`args` 和可选的 `env`；HTTP 使用 `runtime.kind = "mcp_http"`、`url`、`headers`、`static_headers` 和 `transport`（`streamable` 或 `sse`，缺省 `streamable`）。`env` 或 `headers` 的值是凭据名称，先从 kithd 环境变量读取，再从 `api_keys.toml` 的 `[keys]` 查找；`static_headers` 用于不含凭据的固定值，凭据值不写入插件配置。HTTP 不跟随重定向；旧式 SSE server 给出的 POST 地址须与配置的 URL 同源。manifest 须声明 `provide_tools` 能力。
- **权限与恢复**：工具经插件开关和权限引擎，至少为 R2；服务端的只读提示不降低风险。本地进程退出或远程连接在工具调用时发现已关闭后，由插件监督机制尝试恢复。远程调用超时不会自动重放，以免重复执行有副作用的操作。

本地 server 配置示例（`SERVER_TOKEN` 的值从运行 kithd 的环境或 `api_keys.toml` 读取）：

```toml
id = "example.mcp"
name = "Example MCP"
version = "1.0.0"
api_version = 1
description = "Example MCP server"
capabilities = [{ cap = "provide_tools" }]

[runtime]
kind = "mcp_stdio"
command = "example-mcp-server"
args = []

[runtime.env]
SERVER_TOKEN = "SERVER_TOKEN"
```

远程 server 的 `runtime` 示例（`MCP_API_KEY` 是凭据名称）：

```toml
[runtime]
kind = "mcp_http"
url = "https://example.com/mcp"
transport = "streamable"

[runtime.headers]
x-api-key = "MCP_API_KEY"

[runtime.static_headers]
x-client-name = "kith"
```

### 9.7 Skills

> **现状（K-141）**：`kith-core::extensions`、`kithd`、`kith chat` 与 `kith-ui` 命令面板已实现 skills（按需加载全文）、`agents/*.md` 自定义 subagent 与 `commands/*.md` 斜杠命令；全局 / 项目开关归入 K-158。

- **定义**：skill 是一份带 frontmatter（名称、描述、适用场景）的 Markdown 说明，告诉模型怎样完成某类工作（例如某个项目的发布流程、某种文档的写法）。它不是代码，也不带来新的执行能力；模型需要时通过内置只读工具 `skill` 读取全文。
- **位置**：全局从 `<KITH_HOME>/{skills,agents,commands}` 加载，项目级从 `<project>/.kith/{skills,agents,commands}` 加载并只读兼容 `.agents/skills` 与 `.claude/{skills,agents,commands}`；同名优先级 `.kith > .agents/.claude > KITH_HOME`。
- **进入上下文的方式**：平时只把名称和一句描述放进 system prompt 的 `# Available Skills` 段（§4.3），模型决定用到时调用 R0 只读工具 `skill({ name })` 按需加载全文（不触发项目外路径审批）。
- **斜杠命令**：`commands/*.md` 由 `kithd` 在 `send_message` 服务端统一展开（支持 `$ARGUMENTS` 占位符），`kith chat`、桌面与 Web 输入框及命令面板共用同一展开逻辑。
- **开关**：skills 有自己的启用状态，可按全局和按项目开启、关闭，不绑定某个工作模式（§9.5，K-158）。关闭的 skill 连名称和描述都不进上下文。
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
- 模型标识 `provider/model`，在 owner 配置（`config.toml`）里配置默认值，subagent / 压缩 / 分类器可各配独立模型。
- 思考模式现状：owner 配置虽有 `model.thinking`，普通对话的主循环尚未读取；适配器已有部分参数映射。设置作用范围、界面和各模型支持的选项待 K-177 确认和实现；思考内容的显示方式见 K-174。
- 能力协商：`supports_tools=false` 的模型不下发工具；`supports_thinking` 决定是否保留 `Thinking` 块（跨 provider 切换时丢弃，Pi 的 context handoff 思路）。
- 错误归一：`ContextOverflow`（触发压缩恢复）、`RateLimited(retry_after)`、`Auth`、`Transport`。
- 计费/用量：`Usage` 事件累计到会话和项目，并写入 `usage_records`（含 `cost`）；快照、`GET /v1/usage` 和 CLI 可查看。
- 首批适配（**已决定，Q2**）：**Anthropic Messages**、**OpenAI-compatible Chat Completions**、**DeepSeek**；后续 Gemini。
    - 已实现：OpenAI-compatible（`provider/openai_compat`，含 SSE 解析、工具调用分片归并、`Quirks` 厂商差异表）和 **DeepSeek**（`provider/deepseek.rs`，基于前者，密钥读环境变量 `DEEPSEEK_API_KEY`，可选 `DEEPSEEK_BASE_URL`）。
    - 已实现：**Anthropic Messages**（K-046：流式、工具调用、`thinking` 签名与 `redacted_thinking` 回放）。
    - DeepSeek 要点（2026-12-06 对照官方文档核实，<https://api-docs.deepseek.com/>）：Base URL `https://api.deepseek.com`；模型 `deepseek-flash`、`deepseek-v4-pro`（均 1M 上下文）；思考模式默认开，`thinking` 与 `reasoning_effort` 控制；**带 `tools` 的请求必须把此前所有 assistant 轮次的 `reasoning_content` 原样回传**，否则 400——适配器通过 `Quirks.reasoning_replay = WhenToolsPresent` 实现，agent 在历史里保留 `Thinking` 块；`user_id` 字段用于按终端用户隔离缓存；用量含 `prompt_cache_hit/miss_tokens` 与 `reasoning_tokens`。`reasoning_tokens` 已加入 `Usage`（`serde(default)`，向后兼容）。
- 密钥从进程环境变量或 `<KITH_HOME>/api_keys.toml`（0600）读取，不进 SQLite，也不写进 `providers.toml`。没有 provider 文件时，`kithd` 看到 `DEEPSEEK_API_KEY` 或 `OPENAI_API_KEY` 就自动选用对应提供商。有文件时只认文件，格式是提供商条目加环境变量名，例如：

    ```toml
    default = "deepseek/deepseek-flash"
    [providers.deepseek]
    kind = "deepseek"
    api_key_env = "DEEPSEEK_API_KEY"
    default_model = "deepseek-flash"
    ```

    启动时再把密钥放进环境：`DEEPSEEK_API_KEY=... just kithd`。系统钥匙串还没做。

- `MockProvider`（已在骨架）用于单测与离线 demo。

### 10.1 聚合 provider（K-160–K-164，2026-12-11 决定）

> 现状：K-161 已接入 Command Code 预设、按模型选择协议和动态模型列表；Johnny 反馈试用没有问题。OpenRouter 与 OpenCode Zen / Go 仍未实现。

- **为什么要做**：Command Code、OpenRouter、OpenCode Zen / Go 这类聚合服务用一个 key 提供很多模型，而且按模型区分协议。Command Code 的 Claude 模型走 `/provider/v1/messages`，其他模型通常支持 `/provider/v1/chat/completions`；部分模型同时支持两种接口。OpenRouter 的所有聊天模型都能走 chat completions。Zen 和 Go 的文档说其他协议也能用（由 Console 转换），尚未实测。（2026-12-11 调研，来源是各家文档和实际的 `GET /models` 响应。）
- **预设表 `ProviderPreset`**（编译进二进制的常量表），一行一个聚合商：id、显示名、`api_key_env`、各协议的 base URL、模型列表地址和解析方式（Command Code 的 `supported_endpoints`、Zen / Go 的 `api` / `recommended_api`、OpenRouter 的 `endpoints`）、额外 header（OpenRouter 的应用标识、Go 的 `x-opencode-session`）、Messages 协议的鉴权头（`x-api-key` 或 Bearer）、路由方式（按模型选协议，或只走 chat）。
- **配置**：`providers.toml` 里 `kind = "aggregator"` 加 `preset = "commandcode"`；可用 `[providers.x.models."id"] protocol = "messages"` 覆盖单个模型的协议。密钥仍只放 `api_keys.toml` 或环境变量。
- **路由**：`AggregatorProvider` 实现 `Provider`，内部持有 `OpenAiCompatProvider` 和 `AnthropicProvider`，一个 key 供两个适配器用。按模型选协议的优先级：配置覆盖 > 动态模型列表里的协议信息 > 预设默认（chat）；同时支持两种协议时选 chat。模型标识仍是 `provider/model`，按第一个 `/` 切分，所以 `commandcode/deepseek/deepseek-v4-flash` 的模型部分是 `deepseek/deepseek-v4-flash`（K-160 放开 `/` 的校验）。
- **动态模型列表**：拉取预设的模型列表地址（Command Code 的 `GET /provider/v1/models` 不需要鉴权），缓存到 `$KITH_HOME/cache/models-<id>.json`，TTL 24 小时；拉取失败用缓存，再不行就允许手动输入模型 ID。设置页下拉显示模型并标出协议，可手动刷新。
- **鉴权**：Command Code 使用 `Authorization: Bearer <key>`；Anthropic 适配器支持 Bearer 和 `x-api-key`，Command Code 的 Messages 路由使用 Bearer。
- **不做**：models.dev 依赖（各家自己的 `/models` 已带协议信息，少一个外部依赖）；Responses API 适配器（Command Code 的模型都能走 chat，Zen / Go 的转换是否可用要实测后才决定）；Zen / Go 的 Console device OAuth（只用 API key）；Command Code 的 ZDR 开关（以后可加 `zdr = true`，对应 `x-cmd-zdr: 1`）。
- **任务**：K-160 模型 ID 允许 `/`；K-161 聚合 provider 基础加 Command Code 预设（含 Claude 和动态模型列表）；K-163 OpenRouter；K-164 OpenCode Zen / Go。K-162 已并入 K-161。

---

## 11. 数据模型与存储

### 11.1 选型

**SQLite（WAL，rusqlite bundled）**：单机、零运维、事务、FTS5。一个 kithd 只服务它的 owner，规模很小，不需要多实例或 HA（原先「team 需要时评估 Postgres」作废）。迁移由 `kith-store::MIGRATIONS` 顺序管理；首个正式发布版（非 alpha/beta）之前可原地改 `0001_init.sql` 和配置形状，发布后只追加。kithd 启动时检查已有数据库是否缺少当前 schema 的表或列，缺少就退出并给出一条简短的版本不一致提示（带数据库路径和缺失的表或列，不建议删除任何文件），而不是在请求时报 `no such column`（K-166）。

### 11.2 实体关系

```mermaid
erDiagram
  PROJECTS ||--o{ SESSIONS : has
  SESSIONS ||--o{ SESSIONS : "subagent child"
  SESSIONS ||--o{ ENTRIES : "tree (parent_id)"
  SESSIONS ||--o{ TOOL_CALLS : records
  SESSIONS ||--o{ USAGE_RECORDS : records
  PROJECTS ||--o{ PERMISSION_RULES : "scope=project"
  PROJECTS ||--o{ MEMORIES : "scope=project"
  PLUGINS ||--o{ PLUGIN_KV : stores
```

全局层的权限规则和记忆不挂在任何项目下（`scope = 'global'`，项目列为空）。

> **已决定（2026-12-09，Johnny）。** Kith 转向以编程为核心、办公通过可开关的插件兼顾：数据模型只有**单一 owner + 项目 + 会话**，记忆分**全局 / 项目**两层。原来的 Workspace(personal/household/team) → User(admin/member) → Profile（模板）整套删除，包括 profile 锁、儿童和家庭模板、按 profile 的工具与模式约束。本节为概览，完整设计、目录布局、配置、决定记录见 [`docs/data-model.md`](data-model.md)（冲突以该文为准）。
>
> **现状**：运行时使用 `0001_init.sql` 中的单 owner schema；项目、界面和设置接口已实现，回归见 K-131。

### 11.3 表结构概览（schema 见 `crates/kith-store/migrations/0001_init.sql`）

| 表                                 | 关键列                                                                                                                                                                                        | 说明                                                                                                                                                                 |
| ---------------------------------- | --------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- | -------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| `projects`                         | `id, root_path, name, default_work_mode, sandbox_override, memory_enabled, use_global_memory, last_used_at`                                                                                   | 一个代码目录，按工作目录或 Git 根登记（K-128）。`sandbox_override` 空值继承全局沙箱。记忆两列是 K-176：`memory_enabled` 默认开，`use_global_memory` 空值跟随全局开关 |
| `sessions`                         | `id, project_id, parent_session_id, subagent, title, archived_at, cwd, model, permission_mode, work_mode, memory_project, memory_global, owner_config, leaf_entry_id, last_event_seq, status` | 子 agent = 带 `parent_session_id` 的 session；`title`、`archived_at` 由 K-135 加入。`memory_project` / `memory_global` 是会话开始时生效的记忆层（K-176）             |
| `entries`                          | `id, session_id, parent_id, seq, kind, payload JSON`                                                                                                                                          | **追加式树**（Pi）；`seq` 为会话内无空洞状态序号；分支 = 新 entry 指向旧 parent                                                                                      |
| `session_events`                   | `session_id, seq, ts, payload JSON`                                                                                                                                                           | 会话级持久事件日志，供 SSE `Last-Event-ID` 补发；瞬时增量不落此表                                                                                                    |
| `session_queue`                    | steering 与排队消息                                                                                                                                                                           | 两个队列落库（L4）                                                                                                                                                   |
| `permission_rules`                 | `scope('global','project','session'), owner_id, effect, action, resource, position`                                                                                                           | 分层规则；同层 `position` 大者后写                                                                                                                                   |
| `tool_calls`                       | `session_id, project_id, tool, action, resource, risk, decision, decided_by, status, output_summary`                                                                                          | **每次工具调用一行**（含被拒绝的）；追加式，完成一次后不可改；取代原来的 `audit_log`                                                                                 |
| `usage_records`                    | `session_id, project_id, model, input/output/cache_read/cache_write/reasoning_tokens, cost`                                                                                                   | 已接入运行时；按会话 / 项目 / 总体汇总                                                                                                                               |
| `memories` + `memories_fts`        | `scope('global','project'), project_id, content, tags, source, status, 来源会话与条目, confirmed_at`                                                                                          | FTS5 trigram；`CHECK` 保证 scope 与 `project_id` 一致                                                                                                                |
| `plugins` / `plugin_kv`            | manifest、已授予能力、全局开关（`enabled` 可空，NULL 跟随模式默认）、插件私有 KV；按项目的开关覆盖在 `project_plugin_overrides`（K-158）                                                      | 没有按 workspace / user 的启用作用域                                                                                                                                 |
| `credentials`                      | `kind('password','device'), secret_hash, label, expires_at, revoked_at`                                                                                                                       | 瘦身版，供口令登录和设备令牌用（K-079、K-145）                                                                                                                       |
| `checkpoints` + `checkpoint_files` | `id, session_id, turn, entry_id, prompt_preview, restored_at`；`path, existed, too_large, before_content, after_hash`                                                                         | 按 turn 记录 `write`/`edit` 写前快照与写后哈希，支持无冲突文件回退（K-140）                                                                                          |
| `schema_migrations`                | `version`                                                                                                                                                                                     |                                                                                                                                                                      |

删除的表：`workspaces`、`users`、`profiles`、`audit_log`、`scheduled_tasks`（定时任务插件是可选插件，需要时由它自己的迁移或插件 KV 提供）、`plugin_enablement`。

约定：时间戳 unix 毫秒；ID 为字符串；会话 ID 包含时间戳和随机数；会话文本以 JSON 存 `payload`，全文检索用 FTS5 外部内容表（M1，`entries_fts`）。数据库文件在 `~/.kith/kith.db`（可用 `KITH_HOME` 覆盖），目录布局见 data-model.md §4，定期 `VACUUM INTO` 备份（K-151）。

---

### 11.4 配置（`config.toml` 与 `providers.toml`）

> 现状：会话创建时读取 owner `config.toml` 并保存会话配置快照；`GET/PUT /v1/config` 与设置页写回已接通。provider 配置与 API key 设置已接通（K-042、K-134）。设置页保存 provider 后，kithd 立即从磁盘重建注册表；已加载的会话通过按当前注册表解析的 provider 句柄，在下一次模型调用时用上新配置，不需要重启（K-165）。

| 文件                             | 放什么                                                                                                                                                                                                                                                                                                                                                            | 谁读                                                              |
| -------------------------------- | ----------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- | ----------------------------------------------------------------- |
| `<KITH_HOME>/config.toml`        | owner 配置：`locale`（缺省表示界面语言跟随系统，K-175）、`color_mode`（`system` / `light` / `dark`，缺省跟随系统）、`persona`、默认模型、`compaction_model`、`title_model`、限额（步数、token、费用、墙钟）、记忆偏好（`global` 默认 true、`auto_adopt`；K-176 用 `global` 取代 `enabled`）、默认权限模式、沙箱（`enabled` 默认 true、`network` 默认 restricted） | kithd 在创建会话和每个 turn 开始时读取；设置页保存时写回（K-130） |
| `<KITH_HOME>/providers.toml`     | provider 条目、默认模型、**环境变量名**（不放密钥本身）                                                                                                                                                                                                                                                                                                           | kithd 启动时（K-042）                                             |
| `<KITH_HOME>/api_keys.toml`      | 按环境变量名保存的 API key，文件权限 0600                                                                                                                                                                                                                                                                                                                         | kithd 启动时；设置页保存（K-134）                                 |
| 数据库（`projects`、`sessions`） | 项目默认工作模式、项目沙箱覆盖、项目记忆开关与「使用全局记忆」覆盖（K-176）、会话工作模式、权限规则、插件开关                                                                                                                                                                                                                                                     | 不是配置文件；通过 API 和界面改                                   |

- 密钥只从进程环境变量或系统钥匙串读取，不进 SQLite，也不写进任何配置文件（§10）。
- 项目级配置（项目目录里的覆盖文件）本期不做（data-model §7）。
- 字段明细见 data-model §7。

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
- 写入路径：① 用户明说「记住…」→ agent 调 `memory.remember(scope=…)`（写入属 R2 并走审批）；② `PreCompact` 钩子自动抽取候选记忆，**默认进 `pending_review`**，owner 确认后生效（避免模型把错误事实固化）。owner 可在配置里打开 `memory.auto_adopt` 直接生效（Q10 的修订，2026-12-10 确认）。
- 检索：FTS5 + 标签；向量检索（sqlite-vec 或外置）为可选升级。每条记忆有来源（user/agent/import）与时间，可审计、可一键清除。
- 与项目指令文件区分：`AGENTS.md` / `CLAUDE.md` 是**随代码仓库走**的指令；记忆是**随你和项目走**、存在 `KITH_HOME` 里的事实，不写进代码仓库。
- 每层各有一份 `MEMORY.md` 写穿镜像，手改自动同步（K-067 的做法，两层都适用）。
- 待审记忆在活动抽屉列出，可确认、编辑或拒绝。具体设计见 `docs/data-model.md` §5。
- **现状（K-176，`3e60671`）**：记忆插件使用全局 / 项目两层，支持待审、自动采纳、Markdown 同步和确认界面。全局开关是 `[memory] global`，默认开。项目记忆开关是 `projects.memory_enabled`，默认开；「是否使用全局记忆」是 `projects.use_global_memory`，空值跟随全局开关。会话开始时把生效的两层记在 `sessions.memory_project` 和 `memory_global`，之后改开关只影响新会话。`auto_adopt` 保留。预发布（alpha / beta）不读旧的 `enabled`。插件页的记忆一项和 `kith memory on/off`（`--project` 只改当前项目）读写同一组字段。

---

## 13. 鉴权与远程访问（单 owner）

**请求管线**：提取凭据（`Authorization: Bearer` / Cookie）→ 校验是不是 owner → 交给 handler。没有 `Principal`，没有角色，仓库层也不再带身份参数。

| 场景                     | 方案                                                                                                                                                                                                                                                       |
| ------------------------ | ---------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| **本机（默认）**         | kithd 只监听 `127.0.0.1`（+ 可选 UDS，K-070）；本机客户端用 `~/.kith/token`（`0600`）里的 token。防浏览器 DNS rebinding / CSRF：校验 `Host`、`Origin`，拒绝非 JSON 的 `Content-Type`。                                                                     |
| **Web 浏览器**           | 用 token 或 owner 口令（argon2id + 失败限速，K-079）换取 `HttpOnly; SameSite=Strict` 会话 Cookie（12 小时，kithd 重启失效，K-077）；跨域只放行 `KITHD_CORS_ORIGINS` 白名单。                                                                               |
| **远程访问自己的 kithd** | 必须 TLS（内置 `rustls` 或反向代理）；默认拒绝非 loopback 监听，需显式 `--allow-remote` + TLS 证书与私钥 + 有效鉴权，否则启动失败；支持命名、查看和单独撤销的设备令牌（`kith_dev_`，K-145）；TLS 模式下 Cookie 始终带 `Secure`。部署方式见 `docs/web.md`。 |

授权只有一层：**权限规则（§7）管「agent 能做什么」**。通过鉴权的人就是 owner，可以做所有管理操作；不再有「谁能管理什么」的角色矩阵（原 `kith_protocol::authz` 删除，K-122）。

**执行风险（重要）**：bash 和文件工具在 kithd 所在机器上以 kithd 进程的身份运行。开放远程访问等于把这台机器的 shell 交给持有凭据的人，所以：远程访问必须 TLS + 强凭据；默认权限模式保持 `Manual`，没有 bypass；R3 永不自动放行；OS 沙箱（K-097–K-099）用来约束 agent 的 bash，而不是隔离多个用户。多用户共享 kithd 的方案（原 Q9）作废。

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

最小代码（来自其 `hello_world` 示例，已放进 `crates/kith-desktop/src/ui.rs`）：

```rust
gpui_kit::application().with_assets(gpui_kit::assets::Assets).run(|cx| {
    gpui_kit::init(cx);
    gpui_kit::open_window(WindowOptions::default(), cx, |_, cx| cx.new(|_| Shell)).detach_and_log_err(cx);
});
```

### 14.2 本骨架里 GPUI 的状态（已在 box 上验证，2026-12-06）

- 工具链：rustup 装 stable **1.100.1**（`rust-toolchain.toml` 已固定该版本，含 clippy / rustfmt / `wasm32-unknown-unknown`）。
- `cargo check -p kith-desktop --features gpui`：**通过**（Debian 13，首次 42 秒；`cargo build` 约 1 分 07 秒，debug 二进制 ~770MB）。`ui.rs` 无需改动即编过。
- **能跑**：在独立 Xvfb 上用 lavapipe（软件 Vulkan）启动，窗口正常渲染（标签 "Kith" + 按钮 "Connect to kithd"），截图 `/workspace/kith-research/desktop-hello-window.png`。
- Linux 需要的系统包（Debian/Ubuntu）：`pkg-config libxkbcommon-dev libxkbcommon-x11-dev libwayland-dev libxcb1-dev libx11-xcb-dev libxcb-xkb-dev libxcb-shape0-dev libxcb-xfixes0-dev libfontconfig-dev libfreetype-dev libvulkan-dev mesa-vulkan-drivers libasound2-dev libssl-dev libegl1-mesa-dev libgbm-dev clang cmake`（是否全部必需未逐个剔除验证）。
- `gpui` feature 仍默认关闭，保证 `cargo check --workspace` 不依赖图形库。
- **WASM 探针**：scratch crate 依赖 `gpui-kit = { default-features = false, features = ["gpui-pre","component","assets"] }`，`cargo check --target wasm32-unknown-unknown` 在 **stable 1.100.1 上通过**（渲染经 `gpui-pre-wgpu`/`gpui-pre-web`，即 wgpu；浏览器里实际运行与性能尚未验证）。`kith-protocol`、`kith-client` 的 wasm32 check 也通过。

### 14.3 UI 代码组织建议

- M1 起新增 **`kith-ui`**（GPUI 视图：聊天、权限弹窗、会话侧栏、设置），**同一份代码**编译成桌面（native）与 Web（wasm32）；`kith-desktop` 与 `kith-web` 只是各自的薄入口。UI 不依赖 core。桌面端连 kithd 用 `HttpSseTransport`（`gpui` feature 才打开 `kith-client/native`），因为列会话、建会话、快照和审批不在 `Transport` trait 上。HTTP 跑在单独的 tokio 线程上。浏览器构建不要打开这个 native feature。
- Web 构建使用 `wasm-bindgen-cli`，不引入 Node；构建与启动步骤见 `docs/web.md`。
- **Web 端局限**：工具在 kithd 主机执行，浏览器端不能碰用户本地文件；PWA 离线只能看缓存的会话，不能跑 agent；Service Worker 本质是 JS，Q11 已决定只用一个手写的静态 `sw.js`（K-078）。GPUI 的 WASM 渲染后端与输入法/无障碍在浏览器中的成熟度**未核实**，需 M2 做 spike。
- 风险管控（Q3，2026-12-08 已决定）：做 spike。`gpui-kit` 已从 `=0.12.0` 升到 `=0.13.0`（`gpui-pre =0.3.16`）并精确锁定。界面抽到 `kith-ui`，桌面和浏览器共用同一份。spike 不可用时再评估回退（桌面端 Web 视图，或改用别的 UI）。

### 14.4 桌面和 Web 的交互规划（K-170–K-176，计划，2026-12-11）

> 现状：侧栏按项目分组但项目不能手动添加；会话的重命名、归档、删除在会话顶栏的「…」里；审批和提问是弹窗；diff 只在审批弹窗和活动抽屉里；文件树单击只把 `@路径` 插进输入框；设置页是一整页。以下是 Johnny 试用后定的改法。

- **侧栏（K-170）**：所有已登记项目常驻显示、可折叠，每个项目下是它的会话和「新建会话」；「添加项目」用 `POST /v1/projects`，桌面端弹系统文件夹选择框，Web 端手动输入 kithd 所在机器上的路径；会话行有悬停和右键菜单（重命名、归档、删除，删除要确认）；每个会话显示「运行中」「等待审批」徽标，项目折叠时在项目行上汇总。打开会话会把整个工作区视图（工作目录、文件树、项目设置、标签集合）切到它的项目，**只是视图切换**，其他会话在 kithd 里照常运行。多窗口（每个窗口一个项目）是后续增强。
- **标签页（K-171）**：主区域有编辑器式标签栏，会话对话是第一个标签，固定且不能关；diff、只读文件预览（语法高亮）和以后的终端（K-061）在它右边开新标签，重复打开跳到已有标签；右侧抽屉保留作导航（文件树、工具调用、记忆）；文件树单击开预览，右键可「引用到输入框」或「用外部编辑器打开」；标签跟着会话走。标签分屏是后续增强。
- **内嵌 diff（K-172）**：每次 edit / write 调用下方直接显示可折叠的 diff。
- **内嵌审批与提问（K-173）**：审批和 `ask_user` 不再是弹窗，而是对话流里的聊天气泡卡片；多个请求排队，一次处理一个；处理完卡片留在记录里并显示当时的选择；卡片滚出视野时，输入框上方显示「有 N 个待处理」的细提示，点击跳回。
- **运行状态与思考过程（K-174）**：运行时输入框上方有带动效的状态行（阶段、已用时间）。思考过程显示三选一：完全展开；思考时展开、思考完折叠成「已思考 Ns」（默认）；固定高度的滚动窗口，思考完同样折叠。
- **设置页（K-175，已实现）**：设置拆成标签：通用（界面语言、颜色模式、退出登录）、模型、权限、插件、记忆、项目、远程设备、关于；「项目」标签排在记忆之后，顶部选项目（默认当前会话所在的项目，否则最近使用的项目），下面是所选项目的全部设置：项目记忆开关、是否使用全局记忆、项目记忆列表、项目插件覆盖、项目 skills（只读，开关见 K-158g）、项目默认工作模式、项目沙箱覆盖，所选项目是当前会话的项目时还有当前会话工作模式。其他标签只放全局设置；记忆标签只有全局开关，并提示项目开关在「项目」标签。`AppView::open_settings_at(tab, project)` 打开设置到指定标签和项目，K-170 的项目行入口用它。不再有单独的项目设置页。界面语言和颜色模式默认跟随系统（2026-12-13）：语言为「跟随系统 / English / 简体中文」，跟随系统时不写 `locale`；颜色模式为「跟随系统 / 浅色 / 深色」，跟随时监听系统外观，标题栏切换写回同一设置。K-170 的项目行入口还没做，目前从设置的「项目」标签进入。
- **记忆开关（K-176）**：见 §12，已实现。

---

## 15. MVP 里程碑路线图

> 2026-12-09：下方 v0.1 初稿里的「多用户 / household / Team / Restricted」内容已作废。
>
> **当前有效路线图与任务跟踪已迁至 [`docs/plan/ROADMAP.md`](plan/ROADMAP.md)（拆分为 M0–M5）和 [`docs/plan/TASKS.md`](plan/TASKS.md)**。下方 M0–M3 为 v0.1 初稿，保留供对照（对应关系见 `ROADMAP.md` §1.2）。

```mermaid
flowchart LR
  M0["M0 骨架走通<br/>(本文骨架 → 可对话)"] --> M1["M1 可日用的单机版"] --> M2["M2 多端 + 插件<br/>(原含多用户, 已作废)"] --> M3["M3 加固与扩展"]
```

**M0 — Walking skeleton（约 2–3 周）**：单用户本机。

- `kith-provider`：Anthropic + OpenAI-compatible 流式适配（含工具调用）。
- 工具：`glob`/`grep` 实现；`read`-before-`write` 校验；输出截断。
- 权限：`Manual` + 规则（session，以及当时的 profile 层；2026-12-09 起规则作用域是 global / project / session）+ 审批 round-trip。
- `kith-store`：`SessionStore` 实现（entries 树、seq）、会话恢复。
- `kithd`：HTTP + SSE（§2.3 加粗子集）、loopback + token 文件；`kith run "<prompt>"` 与简易 `kith chat`。
- 验收：`kith run "把 README 里的拼写错误改掉"` 完整走通读→改→审批→完成；断线重连事件不丢。

**M1 — 可日用的单机版（约 4–6 周）**

- 压缩（microcompact + 摘要 + 溢出恢复）、subagent（explore/general，并行）、`Plan/AcceptEdits` 模式、bash AST 分析、`web_fetch`/`todo`/`ask_user`。
- 插件：`Builtin` runtime + **记忆插件**（现为全局/项目两层，FTS5）+ **Process runtime** 初版 + `kith plugin *`。
- `kith-ui` + 桌面端（macOS、Linux、Windows 都在这一阶段；2026-12-08 决定）：聊天、Markdown、权限弹窗、会话列表。
- UDS/named pipe 本机监听；服务托管（launchd/systemd --user）。

**M2 — 多端 + 多用户 + 插件生态（约 6–8 周）**

- Web 客户端（GPUI WASM）+ 静态托管 + PWA；`Transport` 的 WASM 实现；可选 WebSocket。
- ~~多用户：登录、角色、workspace 规则、audit_log UI；household 家庭模式；Restricted 地板规则。~~（2026-12-09 作废）
- 插件热插拔（目录监听、原子替换、崩溃恢复）；**文档插件**（docx/pdf/xlsx 读写，办公类，可选、非内置）、**定时任务插件**（含任务级授权、DontAsk 无头运行，办公类，可选、非内置）；MCP 适配器。
- **Auto 模式**：规则 + 静态分析 + LLM 分类器；注入探针（可选）。

**M3 — 加固与扩展（约 8 周+）**

- 浏览器/桌面控制插件（进程插件，R3 逐动作审批）。
- `Wasm` runtime（wasmtime + WIT）。
- ~~OS 沙箱（seatbelt / Landlock / restricted token）~~ 已提前到 M4（K-097–K-099）。插件进程沙箱和 Windows 网络强制仍待做（K-180、K-181）。~~Team：OIDC/passkey、审计导出、每用户隔离。~~（2026-12-09 作废）
- 打包签名与自动更新（macOS 公证、Windows 签名、Linux AppImage/deb）。
- 之后：原生移动端评估。

---

## 16. 开放问题（需 Johnny 决策；每条附推荐）

| #       | 问题                                                                          | 选项                                                                  | **推荐**                                                                                                                                                                                                                                            |
| ------- | ----------------------------------------------------------------------------- | --------------------------------------------------------------------- | --------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| **Q1**  | 插件协议是否兼容 MCP？（你说不用 ACP，没提 MCP）                              | A. 完全自有；B. 自有 + MCP 适配器；C. 以 MCP 为内部协议（Goose 路线） | ✅ **已决定**（2026-12-11）：**B**。内部用 `kith-plugin-api`（可表达 hooks/记忆/权限声明），MCP server 经适配器当 `Process` 插件接入，白拿现成生态；不把 MCP 当内部协议（它不表达 hooks、记忆、风险声明）。 范围：本地 stdio + 远程 HTTP（K-087）。 |
| **Q2**  | 首批 LLM provider？                                                           | Anthropic / OpenAI-compat / Gemini / Ollama                           | ✅ **已决定**：**Anthropic + OpenAI-compatible + DeepSeek**（后期开发用 DeepSeek 模型测试）；M2 再加 Gemini。OpenAI-compatible、DeepSeek、Anthropic 均已实现。数据模型同批决定，2026-12-09 已改为单用户（见 `docs/data-model.md`）。                |
| **Q3**  | GPUI Kit 太新（crate 2026-09 创建、GPUI 为快照、社区验证少）怎么控风险？      | A. 直接绑；B. 薄抽象 + 精确锁版本；C. 先不做 UI，CLI/Web 先行         | ✅ **已决定**（2026-12-08）：做 spike（聊天列表、Markdown、流式输出、输入法）。`gpui-kit` 已精确锁定 `=0.13.0`。界面抽到 `kith-ui`，桌面和浏览器共用。不行再评估回退。                                                                              |
| **Q4**  | WebSocket 何时引入？                                                          | M0 就上 / 需要时再上                                                  | **需要时再上**（终端 PTY、协同光标等双向场景）；默认 HTTP+SSE。                                                                                                                                                                                     |
| **Q5**  | 本机 kithd 监听方式？                                                         | loopback TCP+token / UDS(named pipe)                                  | **M0 loopback TCP + token**（跨平台最简），M1 加 UDS 并优先使用。                                                                                                                                                                                   |
| **Q6**  | 一个人能否同时属于多个 workspace（家庭 + 公司）？                             | —                                                                     | ✅ **作废**（2026-12-09）：没有 workspace，问题不再存在。                                                                                                                                                                                           |
| **Q7**  | OS 沙箱何时做？是否提供 bypass 模式？                                         | M1 / M3；有 / 无 bypass                                               | ✅ **已决定**（2026-12-11）：**沙箱提前到 M4，与 Auto 一起做**（K-097–K-099）；**不提供 bypass**，`DontAsk` 已覆盖无人值守场景。**2026-12-12**：新安装默认开启；平台机制不可用时执行命令并标明 unavailable。                                        |
| **Q8**  | Auto 模式的分类器与注入探针？                                                 | 用主模型 / 独立便宜模型；要不要探针                                   | ✅ **已决定**（2026-12-11）：**分类模型可单独配置**（可跨 provider；未配置时使用会话主模型）；探针 M2 做成可选开关；**R3 永不自动放行**。                                                                                                           |
| **Q9**  | Team 模式多人共享 kithd 的执行隔离？                                          | —                                                                     | ✅ **作废**（2026-12-09）：不做多用户。远程访问的执行风险见 §13。                                                                                                                                                                                   |
| **Q10** | 记忆自动写入策略？                                                            | 自动生效 / 默认待审                                                   | ✅ 2026-12-08 决定默认 `pending_review`；**2026-12-10 确认修订**：只有全局、项目两层，两层的 agent 提议默认待审，owner 可在配置里打开 `memory.auto_adopt`。「Workspace 层始终要人确认」随 Workspace 删除。                                          |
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
- GPUI Kit：crates.io `gpui-kit` 0.12.0 元数据；`github.com/longbridge/gpui-kit` 的 `Cargo.toml`、`crates/kit/Cargo.toml`（features）、`crates/base/examples/wasm`、`examples/hello_world`、README。

---

## 18. 国际化（i18n）设计（已决定：首批 zh-CN + en）

### 18.1 调研结论（2026-12-06 核实）

| 方案                                             | 版本 / 状态                                                                                                                                                                                                                                                                                                    | wasm32                                                                                                                                    | 评价                                                                                                                             |
| ------------------------------------------------ | -------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- | ----------------------------------------------------------------------------------------------------------------------------------------- | -------------------------------------------------------------------------------------------------------------------------------- |
| **`fluent-bundle`**（Project Fluent，fluent-rs） | **0.16.0**（2025-05-22；MSRV 1.67；纯 Rust；依赖 `unic-langid`、`fluent-langneg`、`intl_pluralrules`）                                                                                                                                                                                                         | **可**：纯计算、无 IO；项目 issue #151 有人在 wasm 中直接使用；本仓库实测 `cargo check -p kith-i18n --target wasm32-unknown-unknown` 通过 | 复数/性别/语法变体写在翻译文件里（译者可控）；**每次调用显式传 locale**（无全局状态）；可嵌入 `include_str!`                     |
| `rust-i18n`                                      | **4.2.4**（2026-09-29）                                                                                                                                                                                                                                                                                        | 可（编译期内嵌）                                                                                                                          | `t!()` 宏好用，但**依赖全局当前 locale（`set_locale`）**，与「同一个 kithd 同时服务多个语言不同的用户」冲突；复数能力弱于 Fluent |
| `fluent-templates` 0.15.1 / `i18n-embed` 0.16.0  | 活跃                                                                                                                                                                                                                                                                                                           | 部分（含文件系统/系统 locale 探测的特性需关闭）                                                                                           | 只是 fluent-bundle 上的封装，对我们收益小，且多出依赖                                                                            |
| **gpui-kit 自带 i18n**                           | gpui-kit 文档 <https://gpui-kit.com/docs/i18n/>：**组件内置文案（日期选择器、分页等）基于 `rust-i18n` ≥ 4.2**，内置 en、zh-CN、zh-HK、zh-TW、it 等；应用用 `rust_i18n::extend!(gpui_component)` 叠加自己的 `ui.yml`；`gpui_kit::component::set_locale("zh-CN")` 切换（**全局状态，切换后需手动通知视图重绘**） | —                                                                                                                                         | 只覆盖**组件自带字符串**，不提供应用文案/系统提示词/服务端消息的方案；应用文案需自己选                                           |

### 18.2 推荐：**Fluent（`kith-i18n` crate）为主；桌面端仅为 gpui-kit 组件字符串另挂 rust-i18n**

理由：

1. **按请求带 locale**：kithd 的错误消息、系统提示词的语言随请求或 owner 配置变化（同一个 kithd 可能同时连着桌面、浏览器和 CLI，各自语言不同），需要显式传 locale；`rust-i18n` 的全局 locale 在服务端是隐患，Fluent 的 bundle 不可变、`Sync`，天然合适。
2. **一套资源，所有端共用**：CLI、kithd、桌面、Web（wasm）都能用同一份 `.ftl` 与同一个 crate（`kith-i18n` 只依赖 `kith-protocol` 的 locale 解析，wasm 可编）。
3. **语言学表达力**：复数（en 有单复数，zh 无）、变量位置（「{ $tool } 想要对 { $resource } 执行 { $action }」）由译者在 `.ftl` 里决定，不在 Rust 里拼字符串。
4. **纯 Rust、无系统依赖**，符合「不引入 Node/Python」的约束。
5. 代价：Fluent 比 `t!()` 啰嗦、`.ftl` 语法需要学一下；用测试（en/zh-CN 键集一致、缺 key 回退）弥补。桌面端会同时有两个 i18n 系统：只有 gpui-kit 组件内部字符串走 rust-i18n，且其 locale 由我们的「界面语言」解析结果驱动（`set_locale`），应用文案仍走 Fluent。

### 18.3 locale 字段与解析

见 `docs/data-model.md` §3：只剩 owner 配置里的 `locale`。缺省（不写 `locale`）表示跟随系统（K-175，2026-12-13）。**内容语言**：请求显式 > owner 配置 > `en`；**界面语言**：`KITH_LOCALE` 或请求显式 > owner 配置 > 操作系统语言（桌面）/ 浏览器语言（Web）/ `Accept-Language` > `en`（原 Profile > User > Workspace 多级解析已删除；由 `content_locale` 和 `interface_locale` 按上表解析）。HTTP 请求可用 `Accept-Language` 作为「请求显式」的来源（`from_accept_language`）。支持集合 `SUPPORTED_LOCALES = [en, zh-CN]`，输入统一归一（`zh_CN.UTF-8`、`zh-Hans`、`en-US` → 受支持的标签）。颜色模式 `color_mode` 同样存在 owner 配置，缺省跟随系统。

### 18.4 各表面的策略

| 表面                 | 策略                                                                                                                                                                                                                                                                                                                               |
| -------------------- | ---------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| **CLI（kith）**      | 启动时按 `--locale` > owner 配置 > 环境 `LC_ALL` / `LANG`（归一后）> `en` 解析；文案走 `I18n::global().t(locale, key)`。                                                                                                                                                                                                           |
| **桌面（GPUI）**     | 应用文案走 Fluent，组件走 gpui-kit 的 rust-i18n。`KITH_LOCALE` 优先；owner 配置写了 `locale` 时用它；没写时读操作系统语言设置（不只看 `LANG` / `LC_ALL`，从 Dock、Finder、开始菜单启动也生效）。选「跟随系统」时不把 `locale` 写回 `config.toml`。字体回退（中文）需在 UI 层配置（见 §14）。                                       |
| **Web（wasm）**      | 与桌面同一 `kith-i18n`；`KITH_LOCALE` 最优先，其次 owner 配置，没写 `locale` 时用浏览器语言。资源已内嵌，无需额外网络请求。颜色模式跟随系统时读 `prefers-color-scheme` 并监听变化。                                                                                                                                                |
| **kithd 错误信息**   | 线上传输 **稳定错误码 + 参数**（如 `unauthorized`、`rate_limited{seconds}`），**英文 `message` 仅作开发者日志**；客户端或 kithd 按「界面语言」用 `error-*` 键渲染。`Denied`/`StoreError` 后续补稳定码（现为英文字符串，已有 `error-*` 样例键）。日志、审计行、`tool_calls.output_summary` **不本地化**（机器可读、跨语言可检索）。 |
| **agent 系统提示词** | 组装顺序：核心提示词（`prompt-core-system`）+ 语言指令（「请使用简体中文回复，除非用户使用了其他语言」）+ owner 配置里的自定义说明（原样，不翻译）。kithd 把语言指令追加到当前系统提示词；语言取**内容语言**。                                                                                                                     |
| **模板**             | 已删除（2026-12-09，随 Profile 模板一起移除，K-129）。                                                                                                                                                                                                                                                                             |
| **工具与记忆内容**   | 用户数据原样保存，不翻译。工具描述（给模型看的 schema 描述）保持英文（模型对英文工具描述更稳），仅人类可见的权限确认文案本地化。                                                                                                                                                                                                   |

### 18.5 资源位置与约定

```
crates/kith-i18n/
  locales/<locale>/main.ftl        界面、CLI、kithd 错误（键：<区域>-<名称>，如 chat-send、error-forbidden）
  locales/<locale>/prompts.ftl     agent 系统提示词片段、语言名称
  src/lib.rs                       I18n（内嵌 include_str!，全局单例，t / t_args / lookup / system_prompt）
```

- 回退链：请求的 locale → `en` → **键名本身**（不 panic、不返回空串）。`lookup()` 同时返回实际命中的 locale，便于监控「缺翻译」。
- `en` 是参考语言：新增键必须先加到 `en`；单测强制 **zh-CN 与 en 键集完全一致**。
- 新增语言步骤：加 `locales/<tag>/` 的两个文件 → `SUPPORTED_LOCALES` 与归一化表 → gpui-kit 若无该语言的组件翻译，用 `ui.yml` 补。
- 不使用 Fluent 的 bidi 隔离符（当前均为 LTR）；加入 RTL 语言时再启用。
- 日期、数字、货币格式：本期不做（Fluent 的 `NUMBER` 已有，`DATETIME` 未实现）；需要时由客户端用平台能力或 `icu` 家族处理。
- **现状**：桌面界面文案已接入 Fluent（K-053、K-112、K-113、K-116）；owner 配置的 `locale` 已接入 CLI、桌面和内容语言；旧模板文案已删除；kithd 错误响应已携带稳定错误码和参数，CLI 与桌面/Web 客户端按界面语言渲染（K-144）。

### 18.6 参考

- <https://projectfluent.org>、<https://crates.io/crates/fluent-bundle>（0.16.0）、<https://github.com/projectfluent/fluent-rs/issues/151>（wasm 使用）
- <https://crates.io/crates/rust-i18n>（4.2.4）
- gpui-kit i18n：<https://gpui-kit.com/docs/i18n/>、<https://deepwiki.com/longbridge/gpui-kit/8.2-internationalization-and-fonts>

---

## 19. 安全边界

单 owner 下，安全边界回答的是「agent 能做什么、谁能连上 kithd、插件能碰什么」，而不是「哪个用户能看哪个用户的数据」。

| 边界                         | 机制                                                                                                                      | 代码位置                                                                        | 现状 / 任务                                                                                           |
| ---------------------------- | ------------------------------------------------------------------------------------------------------------------------- | ------------------------------------------------------------------------------- | ----------------------------------------------------------------------------------------------------- |
| **网络入口**                 | 默认只监听 loopback；校验 `Host`、`Origin`、`Content-Type`，防 DNS rebinding 和 CSRF                                      | `kithd/src/auth.rs`                                                             | 已实现（K-041）；UDS 计划 K-070                                                                       |
| **鉴权（是不是 owner）**     | 本机 Bearer token（`0600`）；浏览器用 token、设备令牌或口令换 Cookie；远程 TLS + 口令 + 可撤销设备令牌；CORS 白名单       | `kithd/src/auth.rs`、`kithd/src/tls.rs`                                         | 已实现（K-041、K-077、K-079、K-145）                                                                  |
| **agent 的动作（权限引擎）** | 工具 `assess` 给风险 R0–R3 → 规则（global < project < session，deny 优先）→ 权限模式 → 审批；R3 永不自动放行；没有 bypass | `kith_core::permission`、`kith_protocol::permission`                            | 引擎、审批和规则持久化已实现（K-132）；Auto 分类器已接入（K-088）                                     |
| **文件路径**                 | 文件工具按项目根评估风险；受保护路径（`.git/`、`~/.ssh`、`~/.kith`、shell rc 文件）写入升级为 R3                          | `kith_tools::tool::fs_risk`、`kith_tools::builtin::{read,write,edit,glob,grep}` | 已实现（K-133）                                                                                       |
| **shell 命令**               | `tree-sitter-bash` 拆子命令分别评估；OS 沙箱（Seatbelt / Landlock+seccomp，可选 bubblewrap / restricted token）           | `kith_tools::builtin::bash`、`kith-sandbox`                                     | 分析已实现（K-063）；Windows 用 PowerShell（K-137）；bash 沙箱已实现（K-097–K-099）。插件进程见 K-180 |
| **出站网络**                 | `web_fetch` 拒绝回环、内网、链路本地和云元数据地址（含重定向和 DNS 解析后检查与地址固定），支持域名白名单                 | `kith_tools::builtin::web_fetch`                                                | 已实现（K-142）                                                                                       |
| **插件**                     | manifest 声明能力，owner 逐项授权；hooks 只能收紧权限；进程插件崩溃隔离与退避重启                                         | `kith_plugin_api::{manifest,hooks,host}`、`kithd/src/plugins.rs`                | 目录监听、原子替换与崩溃自动重启已实现（K-084）；能力授权仍是自动授予（K-149，暂缓）                  |
| **密钥与敏感内容**           | 密钥只走环境变量或 0600 `api_keys.toml`；工具输出、事件、日志、`tool_calls` 里的密钥打码；读取 `.env` 与密钥文件需审批    | `kith_core::redact`、`kith_tools::tool::is_sensitive_secret_file`               | 已实现（K-143）；数据库不加密，依赖操作系统磁盘加密（Q16，K-105 已取消）                              |
| **提示词注入**               | Auto 分类器 reasoning-blind；注入探针（可选）；subagent 返回检查                                                          | `kith_core::agent`                                                              | 计划 K-088、K-089、K-090                                                                              |
| **上下文内容**               | 关闭的插件、MCP server、skills 不进入 LLM 上下文（§9.5）                                                                  | 插件已实现（K-158b–f）；skills 计划 K-158g                                      | 这是上下文预算问题，也减少不需要的能力被模型调用                                                      |

**执行风险**：bash 和文件工具以 kithd 进程的身份运行在 kithd 所在机器上。开放远程访问等于把这台机器的 shell 交给持有凭据的人（§13）。

---

## 20. 组件一览：现状、目标与任务

这张表把本文各章的组件汇总起来，逐个标明现状和目标，并列出对应任务。任务与代码模块的双向对照（含每个 crate 模块）见 [ROADMAP §7](plan/ROADMAP.md#7-架构组件与任务的对照)。

| 组件                  | 本文      | 代码位置                                                                              | 现状                                                                                                                                                                                   | 目标                                                                                           | 任务                                                                                                           |
| --------------------- | --------- | ------------------------------------------------------------------------------------- | -------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- | ---------------------------------------------------------------------------------------------- | -------------------------------------------------------------------------------------------------------------- |
| Crate 划分            | §3        | `crates/*`                                                                            | 12 个 crate，全部可构建                                                                                                                                                                | 不新增 crate，办公插件以后各自独立 crate                                                       | K-001                                                                                                          |
| 进程与客户端          | §2、§14   | `kithd`、`kith`、`kith-desktop`、`kith-web`、`kith-client`                            | kithd + CLI + 桌面 + Web 已连通，内置 TLS 与设备令牌已实现                                                                                                                             | UDS（K-070）、PWA / 无障碍（K-078、K-117、K-118）；桌面和 Web 的交互优化批次（§14.4）          | K-037–K-045、K-069–K-071、K-074–K-076、K-145、K-170–K-176                                                      |
| Agent 主循环          | §4        | `kith_core::agent`、`kith_core::session`                                              | L1–L11 已实现                                                                                                                                                                          | 死循环防护（L12）暂缓                                                                          | K-011–K-025、K-110、K-111                                                                                      |
| 上下文压缩            | §6        | `kith_core::compaction`                                                               | 阶段式压缩、真实 usage、未知窗口 64k、手动压缩与会话分叉                                                                                                                               | 后台预摘要                                                                                     | K-026、K-027、K-073、K-091、K-139                                                                              |
| Subagent              | §5        | `kith_core::subagent`、`kith_core::extensions`                                        | 深度 1、并发、结构化返回、`agents/*.md` 自定义 agent 与子会话持久化已实现（K-141）                                                                                                     | 返回检查与 resume                                                                              | K-028、K-090、K-108、K-141                                                                                     |
| 权限                  | §7        | `kith_core::permission`                                                               | 引擎、模式、审批和规则持久化已实现（「总是允许」默认作用域为本项目，K-167）；Auto 分类器已接入（K-088）                                                                                | 审批内嵌对话流（K-173）                                                                        | K-020、K-062、K-132、K-133、K-138、K-088                                                                       |
| 工具                  | §8        | `kith-tools`、`kith-sandbox`、`kith_core::checkpoint`、`kith_store::checkpoint_repo`  | 9 个内置工具；文件路径风险、Windows PowerShell、`web_fetch` SSRF 防护、按 turn 检查点撤销，以及 bash 的 OS 沙箱已实现                                                                  | 11 个内置工具：+`web_search`、后台 shell（后台 shell 走同一套沙箱）                            | K-030–K-032、K-063–K-066、K-133、K-137、K-140、K-142、K-097–K-099、K-178、K-179                                |
| 工作模式              | §9.5      | 计划：`kith_protocol`（`WorkMode`）、`kithd`、客户端                                  | `WorkMode`、会话 / 项目字段、切换记录与模式段已实现（K-158a）；CLI、桌面和 Web 可切换（K-158c、K-158d）                                                                                | 编码 / 办公两种模式，共享能力之上的过滤器                                                      | K-158                                                                                                          |
| 插件                  | §9        | `kith-plugin-api`、`kithd/src/plugins.rs`、`kith/src/plugin.rs`                       | Builtin 与 Process runtime；目录监听热插拔、原子替换与崩溃自动重启已实现（K-084）；全局 / 项目三态开关持久化、按需启动、`plugin_load` 按需加载、提示词段和设置页开关已实现（K-158b–f） | 按全局和按项目的开关、零上下文开销、办公插件（可选、非内置）、Wasm runtime                     | K-067、K-068、K-084、K-158、K-085、K-086、K-094、K-095、K-096、K-149                                           |
| MCP                   | §9.6      | `kithd` 适配器（K-087）                                                               | 进行中：stdio、Streamable HTTP、旧式 SSE 和项目声明已接入，完整回归通过                                                                                                                | MCP server 有全局与项目开关，项目声明须显式开启；OAuth 暂缓                                    | K-087、K-156                                                                                                   |
| Skills                | §9.7      | `kith_core::extensions`、`kith_protocol::extensions`、`kithd`、`kith`、`kith-ui`      | 全局与项目（`.kith` / `.agents` / `.claude`）加载、`skill` 工具按需读全文与斜杠命令展开已实现（K-141）                                                                                 | 按全局和按项目的开关                                                                           | K-141、K-158                                                                                                   |
| 两层记忆              | §12       | `kith_store::memory_plugin`、`kith_store::memory_markdown`、`kith_plugin_api::memory` | 全局 / 项目两层记忆与待审确认界面已实现；全局开关 `[memory] global`、项目开关和「使用全局记忆」已分开（K-176）                                                                         | —                                                                                              | K-067、K-073、K-127、K-093、K-176                                                                              |
| 存储与数据模型        | §11       | `kith-store`、`kith-protocol::{model,ids}`                                            | owner + 项目 + 会话、会话标题/归档/删除与用量记录已实现                                                                                                                                | 数据库备份与数据保留                                                                           | K-004、K-015–K-018、K-120–K-123、K-128、K-135、K-136、K-151、K-155、K-159                                      |
| i18n                  | §18       | `kith-i18n`、`kith_protocol::locale`、`kith_ui::i18n`                                 | 桌面、Web、CLI 与稳定错误码文案已接入；界面语言和颜色模式默认可跟随系统（K-175）                                                                                                       | —                                                                                              | K-006、K-053、K-112、K-113、K-116、K-129、K-144、K-175                                                         |
| Web 传输与鉴权        | §2.4、§13 | `kith-client::{fetch_sse,sse}`、`kithd/src/{auth,tls}.rs`                             | WASM 传输、静态托管、Cookie、CORS、口令登录、内置 TLS 与设备令牌                                                                                                                       | 保持不变                                                                                       | K-075–K-077、K-079、K-145                                                                                      |
| 配置（`config.toml`） | §11.4     | `kithd`（读写 owner 配置与 provider 设置）、`kith_core::provider::registry`           | 会话读取、`GET/PUT /v1/config`、provider 选择与 API key 已实现；设置页已分标签（K-175）                                                                                                | —                                                                                              | K-042、K-130、K-134、K-175                                                                                     |
| Provider              | §10       | `kith_core::provider`                                                                 | OpenAI-compatible、DeepSeek、Anthropic（含 prompt caching）、Command Code 聚合 provider                                                                                                | Gemini、本地模型预设、OpenRouter、OpenCode Zen / Go、思考模式设置、服务商 OAuth（K-182，延后） | K-003、K-011、K-029、K-033、K-034、K-042、K-046、K-092、K-146、K-153、K-160、K-161、K-163、K-164、K-177、K-182 |
| 项目指令              | §4.3      | `kith_core::instructions`                                                             | 已实现                                                                                                                                                                                 | 不变                                                                                           | K-072                                                                                                          |
| 安全边界              | §19       | 见 §19、`kith-sandbox`                                                                | 网络入口、token、Cookie、TLS 与设备令牌、文件路径边界、`web_fetch` SSRF 防护、密钥脱敏，以及 bash 的 OS 沙箱已实现                                                                     | 插件进程沙箱、Windows 网络强制                                                                 | K-041、K-077、K-132、K-133、K-142、K-143、K-145、K-097–K-099、K-180、K-181                                     |
