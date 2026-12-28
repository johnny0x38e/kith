# Kith 架构文档

本文描述 Kith 的产品定位与当前系统架构。Crate 地图与代码约定见 [`AGENTS.md`](../AGENTS.md)，数据模型与目录布局见 [`data-model.md`](data-model.md)，界面规范见 [`design.md`](design.md)，鉴权机制见 [`auth.md`](auth.md)，OS 沙箱细节见 [`sandbox.md`](sandbox.md)，HTTP API 与命令行见 [`reference.md`](reference.md)，待办任务见 [`TASKS.md`](TASKS.md)。

---

## 1. 产品定位与边界

### 1.1 定位与目标

Kith 是面向开发者本人的个人编程 Agent，许可证为 Apache-2.0（详见根目录 `LICENSE`）：

1. **以编程为核心，扩展能力靠可选插件按需加载**：核心场景是读写代码、执行命令、查看 diff、权限审批和长任务接力。核心之外的扩展能力通过可选插件提供，默认关闭；关闭的插件不向 LLM 上下文注入任何工具 schema、提示词或 skills。
2. **纯 Rust + GPUI Kit**：core、CLI、桌面端、Web（GPUI WASM / PWA，单线程 stable）与插件宿主全部用 Rust 实现，不引入 Node 或 Python 运行时（PWA 仅内嵌一个手写静态 `sw.js`）。
3. **core 作为独立服务 `kithd`**：桌面端、Web 和 CLI（`kith`）共用同一套协议与会话。客户端断开后会话继续在 `kithd` 中运行，支持多端接力与远程访问自己的开发机。
4. **自研核心**：主循环、上下文压缩、subagent、权限引擎和内置编码工具全部在 `kith-core` 与 `kith-tools` 中自写。
5. **简洁的数据模型**：owner → 会话（项目可选），记忆分**全局**与**项目**两层（见 [data-model.md](data-model.md)）。
6. **默认安全**：本机默认只监听回环地址，新安装默认启用 OS 沙箱，会改变外部世界的 R3 动作不会自动放行。

### 1.2 边界

- **单一 owner**：一个 `kithd` 实例只服务它的 owner 本人，支持多端与远程访问自己的开发机。
- **移动端入口**：移动端通过 Web / PWA 访问（见 [`web.md`](web.md)）。
- **协议与扩展**：内部插件协议自研，不使用 ACP；MCP 作为可选插件适配器接入（§9.4）。
- **本地记忆检索**：记忆使用本地 SQLite FTS5（`trigram`）检索，不引入独立向量数据库。
- **沙箱与权限分工**：OS 沙箱用于约束 agent 拉起的 shell、插件与 MCP 子进程，与权限模式互补而非相互替代（§7.6）。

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
  subgraph Host["本机或自建服务器"]
    KITHD["kithd<br/>(kith-core + store + plugin host)"]
    DB[("SQLite<br/>kith.db")]
    subgraph Plugins
      P1["plugin: MCP / 第三方进程插件 (process)"]
      P2["plugin: memory (builtin)"]
    end
  end
  LLM[("LLM providers<br/>Anthropic / OpenAI / DeepSeek ...")]

  CLI -- "HTTP + SSE" --> KITHD
  DESK -- "HTTP + SSE" --> KITHD
  WEB -- "HTTPS fetch + SSE" --> KITHD
  KITHD --- DB
  KITHD -- "stdio JSON-RPC" --> P1
  KITHD -. "in-process trait" .- P2
  KITHD -- "HTTPS streaming" --> LLM
```

- **`kithd` 是唯一有状态进程**：`kith`、桌面端和 Web 客户端都不运行 agent loop，均通过 HTTP + SSE 连接 `kithd`。
- **插件放置**：记忆插件为进程内 `Builtin` 插件；第三方插件、本地 MCP server 和远程 MCP HTTP 适配器均以子进程方式运行，通过插件开关控制（§9.3）。
- **本机自动拉起**：桌面端启动时探测本机 `kithd`，未运行时通过用户级服务（launchd / systemd --user / Windows 计划任务）拉起并连接。
- **Windows 无控制台子进程**：`kithd` 拉起的子进程（`shell`、`git`、插件与 MCP、沙箱 helper）经 `kith_paths::hide_console` 传入 `CREATE_NO_WINDOW`，避免弹出控制台窗口。
- **工具执行位置**：文件与命令工具始终在 **`kithd` 所在机器** 执行。Web 客户端操作的是提供该页面的 `kithd` 主机文件系统，而非浏览器所在设备。

### 2.2 传输与事件流

- **协议**：REST 风格的 HTTP/JSON 发送命令，SSE（Server-Sent Events）推送事件；命令与事件类型全部定义在 `kith-protocol` 中。需要双向低延迟字节流时（如交互式终端 PTY，见 [`TASKS.md`](TASKS.md)）再引入 WebSocket。
- **事件序号与断点续传**：`EventEnvelope { session_id, seq, ts, event }` 使用独立的会话级事件序号（`events.seq`），与状态树序号（`entries.seq`）分离。SSE 的 `id:` 即事件 `seq`；客户端重连时带 `Last-Event-ID` 从 `session_events` 补发 `seq > Last-Event-ID` 的持久事件。
- **瞬时与持久事件**：流式增量（`ItemDelta`）、标题生成中状态和后台 shell 实时输出占用事件 `seq` 以保证实时有序，但不落库；持久事件（`TurnStarted`、`ItemStarted`、`ItemCompleted`、`PermissionRequested` 等）写入 `session_events` 供重连对账。`entries.seq` 仅用于会话状态树，保持单调无空洞。
- **反压**：每个订阅者拥有有界队列；慢订阅者丢弃增量并收到 `resync` 提示，随后重新拉取会话快照。

### 2.3 HTTP API

完整路由表见 [reference.md §1](reference.md#1-http-api)（以 `crates/kithd/src/routes.rs` 为准）。约定：

- `POST /v1/sessions/{id}/messages` 返回 `202`，执行结果经 `GET /v1/sessions/{id}/events`（SSE）到达。
- `GET /v1/events` 提供服务级汇总 SSE，推送会话列表变化、待审批和回合结束，替代客户端轮询。
- `POST /v1/sessions` 可带 `expected_project_id`，由 `kithd` 校验目录归属。

### 2.4 浏览器传输

- 浏览器端使用 `fetch`（POST + 流式 `ReadableStream` 解析 SSE），不使用 `EventSource`。
- `kith-client` 的 `Transport` trait 为 `?Send`，原生（`reqwest`）与 WASM（`web-sys`）共用同一接口与 SSE 解码器。
- Web 静态资源由 `kithd` 同源托管，同源默认免 CORS；跨域访问需显式配置 `KITHD_CORS_ORIGINS`（见 [web.md](web.md#跨域访问)）。

---

## 3. Crate 划分

各 crate 职责见 [`AGENTS.md` §2](../AGENTS.md#2-crate-地图)。下图展示直接依赖关系（几乎所有 crate 都依赖 `kith-protocol`，图中省略这些边）：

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

主要边界约束：

- `kith-protocol`、`kith-i18n`、`kith-client` 必须保持 `wasm32-unknown-unknown` 可编译。
- `kith-sandbox` 不参与 WASM 构建，且是工作区中唯一允许 `unsafe` 的 crate。
- `kith-core` 不包含网络服务和 UI。
- UI 层不依赖 `kith-core`、`tokio` 或 SQLite；`kith-ui` 默认关闭 `gpui` feature，仅在开启后连 `kithd`。`kith-desktop` 与 `kith-web` 只是原生与 WASM 的薄入口。

---

## 4. Core 主循环与事件流

### 4.1 主循环

实现位于 `kith_core::agent::Agent::run_turn`。一个 **turn** 对应一次用户输入到模型停止调用工具为止；一个 **step** 对应一次模型请求及其发起的工具调用。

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
    L->>L: between_steps (steer / limits / compaction / PreStep)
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

核心不变量与机制：

- **step 边界与上限**：每个 step 开始调用 `between_steps()`，按固定顺序执行：取消检查与 steer 注入 → 步数和 token / 费用上限检查 → 压缩检查 → `PreStep` hooks。主会话默认 `max_steps = 200`（subagent 默认 30）；达到上限后禁用工具再请求一次纯文本总结并停止。
- **`assess` 与 `call` 分离**：`Tool::assess` 是纯函数，返回 `{action, resource, risk, summary}`，在权限判定前执行；内置工具与插件工具走同一套权限引擎。
- **`tool_use` / `tool_result` 配对不变量**：任何中断、拒绝或错误路径都必须产生对应 `tool_result`；工具结果逐条写入存储，加载时按 `tool_use` 顺序合并并补齐缺失条目。每个 `tool_result` 携带 `ToolResultStatus`（`ok` / `error` / `denied` / `interrupted` / `cancelled`），快照、entries 和 SSE 三条路径一致还原。
- **运行中消息（`busy_mode`）**：`steer` 在 `between_steps()` 一次注入所有待引导消息；`follow_up` 写入 SQLite 队列并在当前回合结束后逐条开启新回合；`send_now` 先中断当前回合再立即执行。
- **取消与工具快照**：`CancellationToken` 贯穿 provider 流、权限等待和工具执行。每个 turn 开始获取 `ToolRegistry::snapshot()`，插件热插拔不影响进行中的回合。
- **并发**：同一 step 中连续满足 `ToolSpec.read_only` 且 `assess` 风险为 `ReadOnly`（R0）的工具调用合并为并发批执行，其余工具独占执行；同批多个 `task`（subagent）可并发（上限 4）。审批按模型输出顺序串行，结果按模型顺序提交。
- **两层重试**：HTTP 建流层与流中途中断（仅限本 step 尚未开始执行工具时）共享重试策略，最多尝试 5 次，初始 1 秒指数退避（单次封顶 30 秒，±20% 抖动），优先遵守 `Retry-After`（上限 5 分钟）；仅对 429、5xx、529、传输错误与 DeepSeek `insufficient_system_resource` 重试。`ContextOverflow` 触发一次强制压缩后重试，二次失败则终止。

### 4.2 事件模型

`AgentEvent`（`kith-protocol::event`）为消息、工具调用、压缩和 subagent 分配唯一 `ItemId`，通过 `ItemStarted` / `ItemDelta` / `ItemCompleted` 表示生命周期，另包含 `TurnStarted`、`PermissionRequested` / `PermissionResolved`、`UsageUpdated`、`RetryScheduled`、`TurnFinished(StopReason)`、`TurnFilesReady`、`SessionRewound` 和 `Error`。

- `kithd` 在保存回合文件比较结果后发送 `TurnFilesReady`（晚于 `TurnFinished`）。在这段收尾期间请求压缩或检查点回退会等待收尾；模型仍在运行时拒绝操作。
- 编辑历史消息回退分支后会发送持久事件 `SessionRewound`，通知在线和断线重连客户端重新拉取会话快照。
- `ItemDelta`、`SessionTitleGenerating` 与后台 shell 的 `ShellJobStarted` / `ShellJobOutput` / `ShellJobFinished` 为瞬时事件（不落库）；重启 `kithd` 后后台 shell 状态和输出清空。
- `EventSink` 由 `kithd` 实现（分配 `seq` → 持久事件落库 → 广播订阅者），使 `kith-core` 与传输层解耦。

### 4.3 System prompt 组成

系统提示词固定使用英文组装（提示模型使用用户书写的语言回复），按顺序由以下部分组成：

1. 基础系统提示词（`prompt-core-system`）与可选 `persona` 自定义说明；
2. 项目指令文件：从 Git 根到工作目录按父到子读取并合并 `AGENTS.md` 与 `CLAUDE.md`；
3. 两层记忆注入块（§12）；
4. 工具 spec、`# Available Skills` 清单与 `# Available Plugins` 清单（按需加载全文）。

各段按内容 hash 记录，变更时发增量更新，保持 prompt cache 稳定。

---

## 5. Subagent 模型

Subagent 是带有 `parent_session_id` 的子会话，拥有独立上下文窗口、收窄的工具白名单和不会比父会话更宽松的权限，只有最终回复摘要回到父上下文。实现位于 `kith_core::subagent` 与 `Agent::run_subagent`。

- **触发**：模型调用主循环内置工具 `task { agent, prompt, resume? }`。
- **定义**：`SubagentSpec { name, system_prompt, tools, mode, max_steps, model }`。内置 `explore`（只读工具白名单：`read` / `glob` / `grep`）和 `general`；自定义 subagent 通过 `agents/*.md`（frontmatter + 提示词）从 `<KITH_HOME>/agents/` 与项目 `.kith/agents/`（兼容 `.claude/agents/`）加载。
- **权限收紧**：子会话模式取 `tighten(parent, requested)`（严格度 `Ask` < `Auto` < `Beast`），继承父会话的全部 deny 规则，且无法获得父会话没有的工具。
- **深度与并行**：`MAX_SUBAGENT_DEPTH = 1`（subagent 不能再启动 subagent）；同一 step 最多并行 4 个 `task`。
- **审批与预算**：子会话的 `PermissionRequested` 转发给父会话客户端并标明 `subagent` 名称；不转发子会话的文本流，仅推送开始与结束状态，UI 可在任务面板展开查看。子会话独立受 `max_steps`、token 上限和墙钟超时约束，超限时返回已有结果与说明。
- **Auto 分类器检查**：`Auto` 模式且配置了分类器时，委派和返回各过一次 `AutoApprover::review_subagent`。委派检查使用 reasoning-blind 父会话 transcript 与 `task` 参数（`Allow` 继续、`Block` 拒绝、`Unsure` 转人工）；返回检查仅送原 `prompt` 与子会话摘要（各截断至 16 KiB），`Block` 时仅附加 `SubagentResult.warning` 警告，不拦截摘要。
- **续跑（`resume`）**：`task` 传入 `resume: child_session_id` 可沿用子会话的 spec、权限和持久化历史继续执行，仅允许父会话续跑自己的子会话。

---

## 6. 上下文压缩策略

`kith_core::compaction` 采用由便宜到昂贵的四阶段策略：

| 阶段            | 触发                                         | 动作                                                                                                                           | 信息损失             |
| --------------- | -------------------------------------------- | ------------------------------------------------------------------------------------------------------------------------------ | -------------------- |
| 0. 入口限流     | 每次工具返回                                 | 工具自带输出上限（`shell` 30k 字符，`read` 默认 2000 行），超出落临时文件并给出路径提示                                        | 无（可再读）         |
| 1. Microcompact | `used ≥ threshold`                           | 除最近 `keep_tool_results`（默认 6）条外，旧 `tool_result` 替换为 `[cleared old tool result: N chars]`，保留 `tool_use` 与配对 | 轻（可重新调用工具） |
| 2. 摘要压缩     | 阶段 1 后仍 `≥ threshold`，或用户 `/compact` | LLM 生成结构化摘要替换头部，保留尾部约 `keep_recent_tokens`（默认 20k）原文                                                    | 有损                 |
| 3. 溢出恢复     | provider 返回 `ContextOverflow`              | 强制执行阶段 1 → 2 并重试同一 step 一次；再次失败则终止并提示                                                                  | 有损                 |

- **阈值**：`threshold = window − max(window × 15%, 16k)`（窗口 < 32k 时只按比例）。`window` 取自 `ModelInfo.context_window`，未知窗口按保守值 `64k` 处理。
- **切分点**：尾部起点必须是普通 `user` 消息（不含 `tool_result`），保证不拆开 `tool_use` / `tool_result` 配对；找不到合法切点时不压缩。
- **滚动摘要**：摘要采用固定小节（`Goal / Constraints & preferences / Progress & decisions / Files & artifacts touched / Open TODOs / Next step`），二次压缩时传入上一份摘要滚动更新。可用 `config.toml` 的 `compaction_model` 指定独立模型，摘要请求本身不触发压缩。
- **保留原文**：压缩向会话树追加 `kind = 'compaction'` entry（记录 `summary` 和 `first_kept_entry_id`），模型上下文从摘要加保留尾部重建，UI 仍可浏览完整历史并从压缩前分叉。
- **压缩前钩子**：触发 `HookEvent::PreCompact`，由记忆插件提取值得长期保存的事实。只修改消息头部，保持 system prompt 与工具 spec 稳定以利于 prompt cache。摘要求和记忆提取都关闭或降到模型支持的最低思考档；提取响应被 `max_tokens` 截断时记录 warn。

---

## 7. 权限模型

### 7.1 风险分级

| 级别              | 含义                                     | 例子                                                                       |
| ----------------- | ---------------------------------------- | -------------------------------------------------------------------------- |
| **R0 ReadOnly**   | 只读、在允许根目录内                     | `read` / `glob` / `grep`；`git status` / `diff` / `log`                    |
| **R1 LocalWrite** | 项目内可撤销的修改                       | `write` / `edit`；`mkdir` / `mv` / `cp`                                    |
| **R2 Exec**       | 任意命令执行、联网出站、项目外写入、装包 | 一般 `shell` 命令、`curl`、`cargo install`、插件与 MCP 工具                |
| **R3 Critical**   | 破坏性或对外可见、不可撤销               | `rm -rf`、`git push --force`、修改凭据、写入受保护路径、删除记忆或项目数据 |

工具的 `assess()` 返回初始风险，权限引擎只能抬高不能压低；插件工具在 manifest 中声明默认风险。

### 7.2 权限模式与审批

审批（权限模式 + 规则）和 OS 沙箱正交：权限模式决定执行前要不要问、由谁批；沙箱决定命令运行后的写路径和网络边界。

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

三种权限模式（`PermissionMode`）：

| 模式                 | 行为                                                                                                                                                                                                 |
| -------------------- | ---------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| `Ask`（请求批准）    | R0 直接放行；其余先询问，命中 allow 规则放行、ask 规则强制询问。                                                                                                                                     |
| `Auto`（默认，自动） | R0 与项目内 R1 直接放行；`shell` R2 仅在 OS 沙箱实际生效（`SandboxRuntime::enforces()`）时直接放行；其他 R2（联网、项目外写入、插件/MCP、沙箱关闭或不可用时的 `shell`）交给分类器复核；R3 始终询问。 |
| `Beast`              | 跳过审批，并在当前会话关闭 OS 沙箱；显式 deny 规则和受保护路径写入检查仍生效。                                                                                                                       |

规则与路径判定：

- **deny 绝对优先**：跨层（`global < project < session`）、在所有模式（含 `Beast`）下生效。同层规则后写者优先。`Beast` 忽略 allow / ask 规则，且关闭了操作系统隔离，静态检查无法拦截任意程序内部的写入。
- **受保护路径**：`grep` / `glob` 递归搜索时跳过凭据目录与应用数据目录；直接读写按规范化路径（含符号链接）评估风险：项目根外读写为 R2，写入受保护路径（`.git/`、`~/.ssh`、`KITH_HOME`、`KITH_DATA_HOME`、shell rc 文件）为 R3 并标记 `protected`（`Beast` 下仍拒绝；`Ask` / `Auto` 下可由显式 allow 规则覆盖）。
- **规则管理与审计**：设置 → 权限新建规则写入全局层，项目详情「权限」页签新建规则写入该项目层（新增默认选拒绝），支持多行「动作 + 匹配内容」共用同一效果保存；桌面与 Web 审批卡片直接提供「允许一次」「总是允许（仅会话）」「总是允许（本项目）」「拒绝」。每次工具授权前读取当前规则，子会话继承父会话的规则；动作和资源都须匹配，`*` 可匹配任意长度字符（含路径分隔符）。`net.fetch` 的 resource 是完整 URL：规则写完整 URL 或带 `*` 的模式时按整条 URL 匹配；写裸主机模式（`api.github.com`、`*.example.com`，不含 `://`、`/` 或空白）时按 URL 主机名大小写不敏感匹配，`*.example.com` 只匹配子域名。`shell.exec` 的 resource 是整条命令行，拦 `curl` / `wget` 需要单独的 `shell.exec` 规则，`net.fetch` 规则不覆盖它们。所有判决记录写入追加式表 `tool_calls`。

### 7.3 Shell 命令分析

- **Unix 与 Git Bash**：`kith_tools::builtin::shell::analyze` 使用 `tree-sitter-bash` 将命令解析为 AST，拆出管道、`&&`、`;`、`$(...)`、重定向中的所有子命令分别评估，任一子命令不通过则整体不通过。只读白名单命令（如 `ls` / `cat` / `rg` / `git status|diff|log|show`）为 R0，重定向写入按目标路径评估，`rm -r` / `git push` / `sudo` / `curl|sh` 等为 R3，无法解析则至少 R2。
- **Windows PowerShell**：`kith_tools::builtin::shell::powershell` 使用 `tree-sitter-powershell` 解析管道、`&&`/`||`、语句块、子表达式和重定向，按实际版本解析别名（如 5.1 中 `curl`/`wget`/`sc` 为 cmdlet，7 中为外部程序），写入类 cmdlet 的静态目标同样参与受保护路径检查。
- **Windows 解释器探测**：`kithd` 启动注册内置工具时按顺序探测 PowerShell 7、Windows PowerShell 5.1 和 Git for Windows 的 `bin/bash.exe`（每项最多等 3 秒），结果在进程内缓存；命令失败直接返回错误，不切换解释器重跑。PowerShell 会设置 UTF-8 输入输出。

### 7.4 自动审批（Auto 模式）

`Auto` 先用规则与静态分析放行沙箱内安全操作，仅将越界 R2 请求交给 LLM 分类器（`AutoApprover`）复核：

- **两阶段判定**：先判 `ALLOW` / `REVIEW`，需复核时再判 `ALLOW` / `BLOCK` / `UNSURE`。
- **reasoning-blind**：分类器仅查看「用户消息 + agent 工具调用」，不看模型正文、工具输出或模型生成的压缩摘要，降低提示词注入干扰。
- **稳健降级**：`max_tokens = 1024`；按模型能力自动选用最低思考档（能关闭则关闭）；输入超 64 KiB、压缩后无真实用户消息、截断、超时或解析失败均按 `UNSURE` 转人工审批（无审批人则拒绝）。
- **边界**：R3 永不由分类器放行；连续 3 次 `BLOCK` 后转人工。每回合开始按 `config.toml` 的 `model.classifier_model`（留空则用会话主模型）选定分类器，回合中改配置对下一回合生效。
- **最省思考档**：分类器、压缩摘要、记忆提取、会话标题和连接测试这类小输出预算的请求统一用 `cheapest_thinking_for` 选模型支持的最低思考档；带档位的模型若支持 `none` 就发 `Effort(None)`（Command Code 发 `reasoning_effort: "off"`），不直接发 `ThinkingMode::Off`，避免模型按默认档位思考而占满输出预算。

### 7.5 无头任务与沙箱的关系

- 无头任务没有人工审批人，需要询问的动作按拒绝处理，可通过预批准规则或 `Auto` + 沙箱运行。
- 沙箱关闭或后端不可用时，`Auto` 不再将 `shell` 视为已约束动作直接放行，而是交给分类器复核或人工审批。

### 7.6 OS 沙箱

Kith 通过独立 crate `kith-sandbox` 为 `shell` 工具、后台 shell 以及插件和 MCP 子进程提供 OS 级沙箱限制：

- **三平台后端**：macOS 使用 Seatbelt，Linux 使用 Landlock + seccomp（`bubblewrap` 可用时套在外面），Windows 使用 `CreateRestrictedToken`（`WRITE_RESTRICTED`）+ Job Object 与重解析点逃逸扫描。
- **独立 helper 进程**：限制施加在 `--kith-sandbox-helper` 子进程中，避免影响 `kithd` 自身。Windows 探测失败或找不到 helper 时阻止命令/插件启动；macOS / Linux 标明 `unavailable` 后继续执行。三个平台都不会在受限启动失败后改用无沙箱方式重跑命令。
- **配置**：全局 `[sandbox] enabled`（默认 `true`）与 `network`（默认 `enabled`，可选 `restricted`），项目级支持 `projects.sandbox_override`（`inherit` / `on` / `off`）。`Beast` 仅关闭当前会话的命令沙箱。

各平台机制、可写根、读掩码、Git 保护、插件/MCP 沙箱与 Windows 加固细节见 [`docs/sandbox.md`](sandbox.md)。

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

- **命名**：内置工具无前缀；插件与 MCP 工具由注册表加命名空间 `plugin_id.tool`。
- **内置工具**：`read`、`write`、`edit`（精确替换）、`glob`、`grep`（进程内 ripgrep）、`shell`、`shell_job`、`web_fetch`、`web_search`、`todo`、`task`（subagent）、`ask_user`、`skill`、`plugin_load`。
- **`web_search`**：首版提供 Tavily 后端（代码保留 `SearchBackend` trait 扩展点），密钥取自环境变量或 `credentials/api-keys.toml` 的 `TAVILY_API_KEY`，无密钥时不注册。输出上限 20,000 字符（超出落临时文件），动作 `net.search`（R2），复用 `web_fetch` 的 SSRF 拒绝清单与域名白名单，API 端点执行 DNS 解析检查与地址固定且不跟随重定向。
- **后台 shell（`shell` + `shell_job`）**：`shell` 支持 `background: true`；前台命令超过 120 秒自动转入后台，`timeout_ms` 钳制在 3,600,000ms 以内。用户主动停止回合时，正在运行的前台命令会先礼貌退出、超时后强杀并报告 `stopped`，不转入后台。`shell_job` 提供 `read` / `status`（R0）和 `stop`（R2，先 SIGTERM、2 秒后 SIGKILL 整个进程组）。前台捕获与后台内存窗口分别保留最近 120,000 / 30,000 字符，溢出按会话追加写入脱敏后的 `shell.log`（0600，单会话上限 16 MiB 跨重启累计，删会话时清理）；每会话最多保留最近 64 个已结束任务。
- **写前校验与检查点**：编辑或覆写已有文件前须先 `read` 并校验 `mtime`。主循环在每回合首次 `write` / `edit` 修改文件前抓取原内容与写后 SHA-256 存入 `checkpoints` / `checkpoint_files`；回退检查点仅恢复文件并保留对话历史，先校验磁盘与 Git 暂存区状态，遇到外部修改则整次中止。
- **产物（Artifacts）收集**：`kithd` 按扩展名白名单自动收集会话中新生成的成品文件（图片、音视频、PDF、Office 文档、CSV/TSV、压缩包、Markdown、HTML），排除代码、配置文件（JSON/YAML/TOML）、纯 `.txt`、`shell` 溢出文件、隐藏目录（含 `.kith`）和构建/缓存目录；覆写已有文件或修改已跟踪文件不产生新产物，已收集产物的更新会同步原记录。每次工具调用最多收集 8 个，同时监听后台 shell 完成事件。存储结构见 [data-model.md §8](data-model.md#8-表结构)。
- **结构化输出**：工具返回给模型的文本与供 UI 渲染的 `details` 分离，`details` 不进入模型上下文。

---

## 9. 插件系统（热插拔）

### 9.1 插件能力与运行时

插件通过 `Plugin::activate() -> Contributions` 贡献**工具**、**hooks**（`SessionStart` / `UserPromptSubmit` / `PreToolUse` / `PostToolUse` / `PreCompact` / `SessionEnd`，hooks 只能收紧权限不能放宽）和 `MemoryProvider`。宿主通过 `HostApi` 暴露受控能力（KV 存储、发起会话等），并受 manifest 中声明的 `Capability` 约束。

当前运行时实现（共用 `kith-plugin-api` 的 `Plugin` trait）：

1. **`Builtin`**：编译进 `kithd` 的官方内置插件，目前仅 `builtin.memory`（记忆插件）使用。
2. **`Process`**：独立子进程，通过 stdio JSON-RPC 与 `kithd` 通信，运行在 OS 沙箱中（[sandbox.md](sandbox.md#插件与-mcp-子进程)）。第三方进程插件、本地 MCP server 与远程 MCP 适配器均使用此运行时。
3. **`Wasm`**：基于 wasmtime + WIT 的轻量沙箱运行时，规划见 [`TASKS.md`](TASKS.md)。

### 9.2 热插拔机制

```mermaid
stateDiagram-v2
  [*] --> Installed: install (校验 manifest + api_version)
  Installed --> Active: enable (activate())
  Active --> Active: reload (新实例 activate 成功后原子替换)
  Active --> Disabled: disable (drain 在途调用, deactivate())
  Disabled --> Active: enable
  Active --> Failed: 崩溃/超时 (指数退避重启)
  Failed --> Active: 重启成功
  Disabled --> [*]: uninstall
```

- 插件目录为 `<KITH_HOME>/plugins/<id>/plugin.toml`，通过 `notify` 目录监听（防抖 + 目录指纹比对）或 `kith plugin reload <id>` 热加载。
- **原子替换与排空**：新实例 `activate` 成功后切换新的 `ToolRegistry` generation；进行中的 turn 持有旧快照租约，旧实例等待在途调用排空后才 `deactivate`。Windows 上删除插件目录前须先停用或卸载以释放占用。
- **崩溃隔离**：进程插件崩溃仅使其工具返回 `Unavailable`，并按指数退避策略自动重启；超过上限标记为 `Failed` 并通知客户端。
- **能力授权**：当前安装插件时自动授予 manifest 声明的能力，逐项确认计划见 [`TASKS.md`](TASKS.md)。

### 9.3 插件开关与按需加载

- **生效规则**：非内置插件默认关闭，生效规则为 `项目覆盖 ?? 全局覆盖 ?? 关`。存储采用三态覆盖层（开 / 关 / 未设置，见 [data-model.md §6.1](data-model.md#61-插件与-skills-开关的存储)），设置页呈现为二态开关：拨到与继承值不同的值写入覆盖，拨回继承值即清除覆盖。`builtin.memory` 由记忆开关单独控制（§12）。
- **按需启动与零上下文开销**：每个 turn 开始计算该会话的生效插件集合，仅对未运行的生效插件调用 `ensure_active`；启动失败不中断回合，仅推送 `PluginUnavailable` 事件。未生效的插件不启动，不注入工具 schema、提示词段、skills 或 hooks。开关修改从下一个 turn 生效，无需重启 `kithd`。
- **按需加载（`load`）**：非 MCP 插件默认 `load = "on_demand"`，仅在 system prompt 中放入 `# Available Plugins` 清单，模型调用内置 R0 工具 `plugin_load({ name })` 后再把完整工具 schema 与提示词段（上限 16 KiB）加入后续请求；MCP 服务默认 `load = "eager"`，也可在 `mcp.json` 中显式设为 `"on_demand"`。工具粒度自动检索规划见 [`TASKS.md`](TASKS.md)。
- **项目声明的插件**：项目目录中声明的 MCP server 永不自动启动，必须在该项目中显式开启。
- **上下文透视**：`GET /v1/sessions/{id}/context` 返回下一回合将发往模型的系统提示词、规则、技能、记忆、插件清单、工具与粗略 token 分布。

### 9.4 MCP

MCP 作为可选适配器接入插件宿主：本地 `stdio` server 按项目各自运行独立子进程（工作目录设为项目根目录，无项目会话使用 `<KITH_HOME>/workspace`），远程 Streamable HTTP / 旧式 HTTP+SSE server 由共享的独立适配器子进程连接。所有 MCP 工具名称与权限动作均保持为 `<server>.<tool>`，经过权限引擎且风险不低于 R2。

- **配置位置**：仅在全局 `<KITH_HOME>/mcp.json` 中维护（默认开启，可全局或按项目开关）。
- **环境变量与请求头**：`env` 与 `headers` 支持直接填写明文字符串，或标记为密文（`{ "secret": "mcp.<id>" }`）存进 `credentials/api-keys.toml` 的 `[keys]`（按 `api-keys.toml` 优先、`kithd` 环境变量回退的方式解析）。密文不向客户端回传明文，编辑时留空保持原值，删除或替换时自动清理对应的托管密钥。HTTP 不跟随重定向，旧式 SSE 的 POST 地址须与服务 URL 同源。OAuth 授权规划见 [`TASKS.md`](TASKS.md)。
- **热更新与清理**：配置保存时使用每 home 写锁与 `revision` 并发检查并原子替换，仅重启发生改动的服务实例；解析失败保留上次有效配置并记录警告。项目关闭某个 stdio MCP 或移除项目时，停止并回收对应的子进程。

```json
{
    "mcpServers": {
        "local": {
            "type": "stdio",
            "command": "example-mcp-server",
            "args": ["--stdio"],
            "env": {
                "LOG_LEVEL": "info",
                "SERVER_TOKEN": { "secret": "mcp.example" }
            }
        },
        "remote": {
            "type": "http",
            "url": "https://example.com/mcp",
            "headers": {
                "x-client-name": "kith",
                "x-api-key": { "secret": "mcp.example2" }
            }
        }
    }
}
```

### 9.5 Skills 与斜杠命令

- **Skills**：带 frontmatter 的 Markdown 指南，不是可执行代码。平时仅将名称与描述放入 system prompt 的 `# Available Skills`，模型需要时调用内置 R0 工具 `skill({ name })` 按需读取全文。
- **加载位置与优先级（低到高）**：`~/.claude/skills` < `~/.agents/skills` < `<KITH_HOME>/skills` < `<project>/.claude/skills` < `<project>/.agents/skills` < `<project>/.kith/skills` < 插件自带 `skills/`。用户级 `.claude` / `.agents` 目录仅只读兼容 skills，不含 `agents` 与 `commands`。
- **开关**：skills 默认开启，支持全局与项目级覆盖（设置页为二态开关），关闭的 skill 不进入上下文。
- **斜杠命令**：`commands/*.md` 由 `kithd` 在 `send_message` 中统一展开（支持 `$ARGUMENTS`），CLI、桌面端和 Web 共用。输入 `/<skill>` 匹配已开启的 skill 且没有同名自定义命令时，会展开为让模型调用 `skill` 工具加载该 skill 的提示；已关闭的 skill 不会展开。

---

## 10. LLM Provider 抽象

```rust
#[async_trait]
pub trait Provider: Send + Sync {
    fn id(&self) -> &str;
    fn models(&self) -> Vec<ModelInfo>;
    async fn stream(&self, req: ChatRequest) -> Result<ProviderStream, ProviderError>;
}
```

- **归一化流**：各适配器负责解析厂商 SSE 并将工具调用 JSON 分片归并为完整 `ToolCall`，错误归一为 `ContextOverflow`、`RateLimited(retry_after)`、`Auth`、`Transport`。
- **已实现适配器**：Anthropic Messages（含 `thinking` 签名与 `redacted_thinking` 回放）、OpenAI-compatible Chat Completions（含 `Quirks` 厂商差异表）、DeepSeek（带工具请求时按 `Quirks.reasoning_replay` 原样回传历史 `reasoning_content`）、OpenAI Responses（无状态 `store = false`，支持加密推理块同源回放），以及用于单测的 `FakeProvider`。
- **图片输入**：用户消息支持 `ContentBlock::Image`（PNG / JPEG / GIF / WebP，单条消息最多 4 张、每张解码后上限 10 MB），按协议编码为对应图片块；模型未声明支持图片时界面阻止添加。
- **密钥与用量**：API key 仅从进程环境变量或 `<KITH_HOME>/credentials/api-keys.toml`（0600）读取，不进 SQLite 或 `providers.toml`。未提供 `providers.toml` 时，检测到 `ANTHROPIC_API_KEY`、`DEEPSEEK_API_KEY` 或 `OPENAI_API_KEY` 会自动选用对应服务商。`Usage` 累计写入 `usage_records`，缓存命中率按 `cache_read_tokens / input_tokens` 计算。
- **OpenAI ChatGPT OAuth**：实现公开客户端 PKCE 授权码流程与动态客户端注册，授权回调、JWKS 验签、模型列表拉取、并发锁保护的自动续期（含 401 强制刷新重试）与登出均在 `kithd` 内完成；令牌存于 `<KITH_HOME>/credentials/oauth/openai.json`（0600）。登出或刷新失效时不回退到 `OPENAI_API_KEY`。

### 10.1 聚合 Provider

`AggregatorProvider` 内部持有 `OpenAiCompatProvider` 与 `AnthropicProvider`，用一个 API key 按模型自动路由协议（优先级：配置覆盖 > 动态模型列表 > 内置目录 > 预设默认 `chat`）。

- **预设表 `ProviderPreset`**：内置 Command Code 预设（`kind = "aggregator"`、`preset = "commandcode"`），支持 `GET /provider/v1/models` 动态拉取模型列表并缓存 24 小时至 `<KITH_DATA_HOME>/cache/models/<id>.json`，并发送 `CommandCode-Session-Id` 会话头（对话复用会话 ID，分类器用 `<session_id>:auto`，无会话请求生成 UUID v4）。OpenRouter 与 OpenCode Zen / Go 预设见 [`TASKS.md`](TASKS.md)。
- **模型 ID 含斜杠**：配置与协议将 `provider` 与 `model` 分开保存；CLI 简写 `provider/model` 按第一个 `/` 切分。

### 10.2 思考模式与模型目录

- **推理能力**：`ModelInfo.capabilities.reasoning` 支持三种形态：不支持、开关（toggle）、档位列表加默认档。词表包含 `none / minimal / low / medium / high / xhigh / max` 七档，`any` 表示接受任意档位；不支持的档位不静默映射，未知能力不发送推理参数。
- **能力三态与来源**：每项能力区分 `Unknown` / `Supported` / `Unsupported` 并记录来源（`api` / `catalog` / `patch` / `user`），取值优先级为 `user` > `api` > `catalog`（含 `patch`）> `Unknown`。
- **内置模型目录**：通过 `just xtask catalog sync` 从固定提交的 [models.dev](https://models.dev)（MIT，声明见 `NOTICE`）生成 TOML 快照（`crates/kith-core/catalog/<provider>.toml`）并编译进 `kithd`，运行时不访问外部目录服务。条目支持 `base` 继承、协议声明、采样参数限制、`compatibility` 与 `extra_body`。
- **选择器**：输入框选择器仅显示当前模型真实支持的选项，按 `(provider, model)` 记忆选择；同名模型在不同服务商下以「模型 · 服务商」区分展示。

---

## 11. 数据模型与存储

完整表结构、目录布局与配置项见 [`data-model.md`](data-model.md)。核心存储约定：

- **SQLite（WAL 模式）**：位于 `<KITH_DATA_HOME>/database/kith.db`，保存项目、会话、追加式 entry 树、持久事件、队列、权限规则、追加式审计日志 `tool_calls`、用量、记忆（含 FTS5 `trigram`）、插件开关、检查点、回合文件变更与产物。
- **静态加密策略**：不对 SQLite 单独做应用层加密，依赖操作系统磁盘加密；API key 与凭据不写入 SQLite。
- **配置并发保护**：`config.toml` 由 `kithd` 在创建会话时读取快照。`PUT /v1/config` 携带客户端上次读取的 `previous` 快照，与磁盘不一致时返回 `409` 拒绝覆盖；代理、服务商与 OAuth 的写操作共用同一把写锁并在临界区内重建注册表。

---

## 12. 两层记忆

记忆分**全局**与**项目**两层，保存在 SQLite `memories` 表（FTS5 `trigram` 索引支持中文检索，少于 3 字符退化为 `LIKE`），并同步写穿镜像到 `<KITH_HOME>/memory/MEMORY.md` 与 `<KITH_HOME>/projects/<id>/memory/MEMORY.md`（不写入代码仓库，手改文件自动同步回库）。

- **检索**：按需通过 `search_memories` 检索（项目层优先于全局层），单次注入受 `[memory] recall_limit`（默认 8）限制。
- **写入模式**：`[memory] write_mode` 支持 `ask`（默认，回合结束或压缩前在对话内弹确认卡片）、`auto`（自动新增/更新/删除）和 `off`（停止自动提取与记忆工具写入）；设置页手动编辑与删除不受此限制。
- **开关**：全局开关为 `config.toml` 的 `[memory] global`（默认开）；项目级为 `projects.memory_enabled`（默认开）与 `projects.use_global_memory`（空值跟随全局）。创建会话时将生效值固化在会话记录中，修改开关仅影响新会话。

---

## 13. 鉴权与远程访问

全部凭据、校验管线、一次性登录码与权限对照见 [`auth.md`](auth.md)，部署步骤见 [`web.md`](web.md)。核心要点：

- **凭据类型**：本机 daemon token（`credentials/token`）、可撤销设备令牌（`kith_dev_...`）、可选 owner 口令（Argon2id）、内存浏览器会话 Cookie（`kith_session`，12 小时有效，重启失效）与两分钟有效的一次性登录码。
- **本机管理边界**：`/v1/auth/devices*`、`/v1/auth/password` 和 `/v1/remote` 严格按凭据类型放行，只接受本机 daemon token 及其换取的 `SessionSource::Local` 浏览器会话；设备令牌、口令登录会话与共享链接会话一律返回 `403`，不以 loopback IP 作为本机凭据依据。
- **远程入口生命周期**：本机 `kithd` 始终监听回环地址。远程入口由独立开关控制，默认关闭，重启默认不恢复（可显式开启 `restore_on_start`），支持 HTTPS（内置 rustls / Tailscale Serve & Funnel / 反代）或受信任局域网内的明文 HTTP（带风险提示）。关闭远程入口会断开该入口上的已有连接；SSH 隧道与反向代理不受此开关控制。
- **设备撤销**：撤销设备令牌会立即使该令牌、其派生的浏览器会话和活动事件流失效，不影响本机 token、口令会话和其他设备。

---

## 14. 客户端与界面

### 14.1 桌面端、Web 与 CLI

| 客户端        | 技术栈                    | 定位                                                        |
| ------------- | ------------------------- | ----------------------------------------------------------- |
| 桌面端        | GPUI + `gpui-kit =0.13.0` | 本机日常主界面，支持同时连接本机与多台远程 `kithd`          |
| Web / PWA     | GPUI WASM（单线程）       | 远程访问提供该页面的那台 `kithd`，支持桌面宽屏与移动端外壳  |
| CLI（`kith`） | 纯 Rust 终端客户端        | 脚本与终端任务（`kith run` / `chat`）、服务、设备与配置管理 |

桌面端与 Web 共用 `crates/kith-ui` 视图代码。界面尺寸、主题 token 与视觉规范见 [`design.md`](design.md)，日常操作见 [`usage.md`](usage.md)。

### 14.2 桌面端多服务连接

Desktop 直接一对多连接本机和各台已保存的远程 `kithd`，不经中转；Web 维持一个页面连接提供该页面的单台 `kithd`（不从远端页面反连浏览器本机 `127.0.0.1`）。

- **数据归属**：项目、会话、消息、模型服务商、服务端权限与记忆均留在各自的 `kithd`，不做本地离线副本，也不做跨客户端同步。界面偏好（主题、字号、语言、窗口布局、`busy_mode`）、服务连接列表、设备令牌和未发送草稿保存在当前客户端本地。
- **状态隔离**：连接池按服务独立维护连接、凭据、汇总 SSE、断线重试与错误状态；会话与预览缓存按 `(service, session)` 和 `(service, path)` 隔离，一台服务离线不阻塞其他服务。切换服务时恢复该服务上次打开的会话、标签和草稿，其他服务继续运行。
- **侧栏与提示**：侧栏始终显示当前选中服务的项目和会话；左下角服务卡片显示服务名、OS 图标、连接状态点与版本提示。其他服务的待审批、连接失败或会话出错显示在服务按钮上方的提示卡片中（可关闭或忽略，侧栏收起时仅在服务菜单计数呈现）。

### 14.3 界面行为与状态

- **启动草稿页与上下文栏**：未开始对话时垂直居中显示欢迎语、输入框及附着的项目/分支选择栏（支持无项目会话），发出首条消息创建会话后隐藏底栏。
- **历史分页与缓存**：桌面与 Web 使用 `GET /v1/sessions/{id}?tail=true` 加载最近约 50 条消息（向前对齐到用户提问，附带 `truncated`、游标与未加载轮次的 `history_outline`），向上滚动或点击历史导航时按需拉取更早页。客户端缓存当前服务内最近离开的 8 个会话（10 分钟过期，切换服务清空），命中时立即恢复并按持久事件序号续订 SSE；收到 `resync`、压缩完成或缓存失效时重新拉取。
- **会话自动命名**：根据首条用户消息异步生成同语言简短标题（默认使用当前会话模型，可在模型设置中指定独立标题模型），支持右键重新生成；手动命名优先。
- **过程汇总块与结果卡片**：简洁与详细模式共用可折叠过程汇总块（详细模式运行中展开、结束后收起；简洁模式默认收起）。块内工具行统一平铺显示「图标 + 工具原始名 + 对象」及紧随其后的耗时；`edit` / `write` 改动与 `shell` / 插件产生的交付物合并为一张独立结果卡片，在整块过程结束后显示在块外（点击行内展开合并 diff，右上角打开差异审核标签）。
- **审批、提问与任务托盘**：审批、`ask_user` 与记忆确认以对话流内嵌卡片呈现，按序处理并保留历史记录；滚出视野时通过浮岛提示待处理数量。输入框上方托盘按「消息」「待办」「任务」分标签展示运行中的后台 shell 与子任务，右侧任务面板按三类分组并支持停止与标签页详情查看。
- **附件与文件引用**：「+」菜单支持添加图片（受模型能力与 4 张 / 10 MB 限制）和引用文件（最多 8 个 chip，发送时拼成 `@路径` 文本）。本机桌面直接引用路径；Web 与远程 Desktop 先通过 `POST /v1/sessions/{id}/upload`（上限 50 MiB）上传至会话工作目录的 `.kith/uploads/` 再引用。
- **产物（Artifacts）收集规则**：只收集会话内**新生成的、用户会查看或带走的成品文件**，按扩展名白名单判定：图片、音视频、PDF、Office 文档（doc/docx/xls/xlsx/ppt/pptx/odt/ods/odp/rtf/epub）、CSV/TSV、压缩包（zip/tar/gz/tgz/bz2/xz/zst/7z/rar 等）、Markdown 与 HTML。排除代码文件、JSON/YAML/TOML 配置与数据文件、纯 `.txt`、无扩展名或未知扩展名文件、`shell` 溢出临时文件、工作区外文件与 `KITH_HOME` 内部文件（无项目会话的 `<KITH_HOME>/workspace` 照常收集）、以及隐藏目录（含 `.kith`）和构建/缓存目录（`target`、`node_modules`、`build`、`dist`、`out`、`coverage` 等）。仅新创建的文件计为产物，`write` / `edit` 覆盖修改已有文件及 Git 中修改原本干净的已跟踪文件不新产生记录；已收集的本会话产物再次生成或修改时更新原记录（重启恢复会话后同样生效）。每次工具调用先过滤出合格交付物，再按类型优先级与修改时间截断，最多收集 8 个；Git 仓库下用 `--untracked-files=normal --ignored=traditional` 识别非构建类的 `.gitignore` 输出目录，并监听后台 shell 启停事件收集其交付物。UI 产物类型筛选不含 `Code`（与 `Link` 一样不再新产生，协议与存储保留旧枚举解码兼容）。
- **设置页**：全窗口双栏页面，按「客户端本地」与「当前 `kithd`」分为上下两段：上段「应用」为客户端本地偏好（通用、外观与布局、服务列表（仅桌面端）），切换服务不变；中间分隔线显示当前服务标签（如「当前服务：这台 Mac」或远程服务名）；下段随当前 `kithd` 切换，包括模型与用量（模型、用量）、项目管理（项目、归档）、工具与扩展（记忆、内置工具、MCP 服务器、技能、插件）和安全与访问（权限、网络、远程访问）；底部分隔线下方为只读「关于」。非本机凭据（连接远程 `kithd`，或口令、设备令牌登录的会话）打开「远程访问」页时，整页隐藏远程监听开关、口令设置、设备列表与签发/吊销控件，只提示当前所在服务并说明须在目标机器上通过桌面端或 `kith` CLI 管理（桌面端有本机服务可切时提供切回本机的快捷按钮）。
- **移动端外壳（< 768px）**：独立的 `crates/kith-ui/src/mobile/` 外壳，适配安全区、滑出抽屉、单行胶囊输入栏（`+` 聚合附件、权限、模型、上下文用量环与草稿项目）和列表/详情两段式设置页；详情见 [web.md](web.md#pwa-与移动端布局) 与 [design.md](design.md#移动端外壳)。

---

## 15. 国际化（i18n）

首批支持 `en` 与 `zh-CN`。

- **机制**：服务端、CLI、共享逻辑与桌面/Web 应用文案统一使用基于 `fluent-bundle` 的 `kith-i18n` crate（无全局状态、按请求显式传 locale、支持 WASM）；桌面端仅为 `gpui-kit` 内置组件字符串同步驱动 `rust-i18n`。
- **语言解析**：`kithd` 本身不保存语言，错误以稳定错误码返回，由客户端按本地界面语言渲染。界面语言为客户端本地偏好（缺省跟随系统/浏览器），优先级为 `KITH_LOCALE` / 显式请求 > 客户端本地偏好 > 操作系统或浏览器语言 > `en`；CLI 优先级为 `--locale` / `KITH_LOCALE` > `LC_ALL` / `LANG` > 操作系统语言 > `en`。详见 [data-model.md §3](data-model.md#3-语言locale)。
- **资源约定**：翻译文件位于 `crates/kith-i18n/locales/{en,zh-CN}/`，编译期 `include_str!` 内嵌；单元测试校验 `en` 与 `zh-CN` 键集一致及缺键回退。

---

## 16. 安全边界

| 边界           | 机制                                                                                                                              | 位置                                       |
| -------------- | --------------------------------------------------------------------------------------------------------------------------------- | ------------------------------------------ |
| **网络暴露**   | 默认只监听 `127.0.0.1`；开启远程监听默认强制 TLS + 有效凭据，明文 HTTP 须显式允许；`Host` / `Origin` 校验防 DNS rebinding 与 CSRF | `kithd`（见 [auth.md](auth.md)）           |
| **凭据与管理** | 本机 daemon token、设备令牌（SHA-256）、owner 口令（Argon2id）、12h 会话 Cookie；设备/口令/远程开关端点仅接受本机凭据             | `kithd::auth`（见 [auth.md](auth.md)）     |
| **工具权限**   | R0–R3 风险分级、`Ask` / `Auto` / `Beast`、deny 规则全局优先、受保护路径检查、tree-sitter shell 分析、`tool_calls` 追加式审计      | `kith-core`、`kith-tools`（§7）            |
| **OS 沙箱**    | Seatbelt / Landlock + seccomp (+ bwrap) / Windows 受限令牌 + 重解析点扫描，覆盖 `shell`、后台 shell、插件与 MCP 子进程            | `kith-sandbox`（[sandbox.md](sandbox.md)） |
| **网络出站**   | `web_fetch` / `web_search` 拒绝回环、内网、链路本地与云元数据地址，支持域名白名单；直连固定 DNS 解析地址                          | `kith-tools`（§8）                         |
| **提示词注入** | Auto 分类器 reasoning-blind；subagent 委派与返回均经分类器检查                                                                    | `kith-core`（§5、§7.4）                    |
| **上下文隔离** | 未生效的插件、MCP server 与 skills 不进入 LLM 上下文                                                                              | `kithd::plugins`（§9.3）                   |

**出站代理**：设置页的 `proxy_url` 属于当前 `kithd`，留空保留 HTTP 客户端默认代理发现；手动值支持 `http` / `https` / `socks5` / `socks5h` 且禁止凭据。代理作用于模型服务商与模型列表、ChatGPT OAuth、`web_fetch` / `web_search` 和远程 HTTP MCP（重连后生效），不控制客户端到 `kithd` 的连接，也不配置 `shell` 或插件子进程网络。手动代理对模型服务商、ChatGPT 和 MCP 的 loopback 地址绕过，MCP 的 loopback 端点同时绕过默认代理发现。使用代理或 TUN Fake-IP 时，最终连接目标受代理自身 DNS 解析约束，应仅使用可信代理。

**执行风险**：`shell` 与文件工具以 `kithd` 进程身份运行在 `kithd` 所在主机上，开放远程访问前请确认 TLS、凭据强度与权限模式配置。
