# 主循环（agent loop）方案调研：Pi / Claude Code / Codex / OpenCode / Goose → Kith

> 状态：调研记录，L1–L11 已于 2026-12-07 全部采纳并在 M1 落地。结论去向：决定见 [`ROADMAP.md`](../plan/ROADMAP.md) §2.2，行为见 [`architecture.md`](../architecture.md) §4；本文只留理由。日期：2026-12-07（Asia/Singapore）。
> 2026-12-09 注：本文是当时的调研记录，保留原样。文中的「profile 级」「profile 可配」现在指 owner 配置（`config.toml`，K-130）；「Workspace/User/Profile」数据模型已作废，改为 owner + 项目 + 会话（见 ROADMAP §2.0）。
> 范围：只看「主循环」及其直接相关部分：流式事件、工具执行、停止条件、重试、中断与 steering、审批接入点、压缩触发、subagent、hooks、持久化与恢复、thinking 回传、测试方式。
> 方法：各开源项目在 2026-12-07 浅克隆 `main`/`dev` 最新提交逐文件阅读（见 §1 表格里的 commit），链接全部固定到 commit；Claude Code 闭源，只引用官方文档与 Anthropic 工程博客。凡是从文档推断、未在源码里看到的，都标了「（文档）」。

---

## 0. 一页结论（TL;DR）

1. **五家的主循环骨架是一样的**：`while 模型还要调工具 { 流式请求 → 收集 tool calls → 审批 → 执行 → 把结果追加进历史 }`。Claude Code 官方文档和 OpenAI 的《Unrolling the Codex agent loop》对这个循环的描述基本一致（[cc-loop]、[oa-unroll]）。真正拉开差距的是循环**边缘**的处理：
    - 工具怎么并发
    - 用户中途插话（steering）怎么进到循环里
    - 出错怎么重试
    - 什么时候压缩
    - 状态多久落一次盘
2. **工具并发，业界已经收敛到「只读并发、写操作独占」**。Claude Code 按 `readOnlyHint` 决定能否并发，自定义工具默认串行（[cc-loop]）。Codex 用一把 `RwLock`：可并行的工具拿读锁，其他拿写锁（[cx-parallel]）。Pi 默认全部并发，只要批次里有一个 `sequential` 工具就整批串行，审批/`beforeToolCall` 阶段始终按顺序串行跑（[pi-exec-mode]、[pi-parallel]）。Codex 和 OpenCode 更进一步，模型还在流式输出时，单个 tool call 一完整就开始执行（[cx-inflight]、[oc-step-tools]）。
3. **Steering 也已经收敛到「在 step 边界注入」**。Pi 的 steering/follow-up 双队列（[pi-steer-poll]）、Claude Code 的排队消息（[cc-queue]）、Codex 的 `turn/steer`（[cx-appserver]）、OpenCode 的 inbox `steer` / `queue`（[oc-inbox]）、Goose 的 `SteerOperation`（[gs-steer]），都是在「工具跑完、下一次模型请求之前」把用户消息插进去。OpenCode 还把这个队列**落到了 SQLite**，kithd 重启也不会丢。
4. **重试分两层**。HTTP 请求层：指数退避，尊重 `Retry-After` 但要设上限。流中断层：丢掉这次的半截输出，重放整个 step。Codex 默认请求重试 4 次、流重试 5 次（[cx-retries]）；OpenCode 默认 10 次，单次间隔 2s→10s 封顶，`Retry-After` 最多 15 分钟，断网单独按 1 小时预算算（[oc-retry]）；Pi 默认 3 次，基数 2s，单次最长 60s（[pi-settings]）；Goose 默认 3 次，1s×2，封顶 30s（[gs-retry]）。**Kith 目前完全没有重试**，只把 429 映射成了 `RateLimited`。
5. **压缩阈值差别不大**，都在窗口的 80%–90%，或者「窗口减去 15%/16k」：
    - Codex：窗口 90%（[cx-autocompact]）
    - Goose：80%，且不超过 225k（[gs-ctx]）
    - OpenCode：窗口 − max(15%, 16k)，保留 15k 原文尾巴（[oc-ceiling]、[oc-compaction-keep]）
    - Pi：窗口 − 16384，保留 20k（[pi-settings]、[pi-shouldcompact]）
    - Claude Code：按模型单独调的 auto-compact window（[cc-autocompact]）

    Kith 现在的 15%/16k + 20k 和 OpenCode、Pi 是同一个量级，**不用改**。要改的是两件事：一是**用 provider 返回的 usage 代替 chars/4 估算**；二是**turn 进行中、工具结果追加之后也要检查一次**，不能只在 step 开头查。Codex 和 OpenCode 还会在后台提前做摘要，到阈值时直接换上，这个可以放到后期。

6. **最大步数怎么处理，各家明显不同**：
    - Claude Code：默认不限，用 `maxTurns` 和 `maxBudgetUsd` 兜底（[cc-loop]）
    - Goose：默认 1000 步，到了就问用户要不要继续（[gs-maxturns-default]、[gs-maxturns]）
    - OpenCode：到上限后禁用工具，强制模型用纯文本总结（[oc-maxsteps]、[oc-maxsteps-use]）
    - Pi：没有上限

    我推荐 **OpenCode 的「禁用工具、要一份总结」，再加 token/费用预算**。

7. **持久化和恢复，Goose 最激进**：每走一步就「load session → 跑第一个适用的 operation → 把 effects 落盘 → 重新 load」（[gs-machine-run]）。中断时，它会给所有还没有结果的 tool call 补上一条「interrupted」结果（[gs-interrupted]）。Kith 用不着照搬 reload，但应该吸收两点：**每个工具结果完成就落盘**；**恢复时补齐没有配对的 tool_use**。
8. **需要回头看的既有决定**（详见 §7）：
    - `entries.seq` 兼作 SSE event id，和流式 delta 冲突，建议把事件 seq 和 entry seq 分开。
    - 「hook 只能收紧」可以保留，但建议支持 Claude Code 风格的 `updatedInput`（改写工具参数），改写后**重新 assess**。
    - Subagent 深度 1 维持不变（Codex、OpenCode 默认也是 1，Goose 禁止嵌套），但要注意 Claude Code 现在默认允许 3 层（[cc-sub]）。
    - 其余决定（HTTP+SSE、R0–R3、deny 优先、R3 永不自动放行、4 阶段压缩、插件分层、SQLite 为准、三层数据模型、审计、DeepSeek `reasoning_content` 回传）**调研结果都支持维持**。

---

## 1. 版本与来源（2026-12-07 核实）

| 项目        | 仓库（当前规范名）                                            | 本次阅读的 commit（提交时间 UTC → SGT）       | 最新发布                                                                                | 备注                                                                   |
| ----------- | ------------------------------------------------------------- | --------------------------------------------- | --------------------------------------------------------------------------------------- | ---------------------------------------------------------------------- |
| Pi          | `earendil-works/pi`（原 `badlogic/pi-mono`，GitHub 已重定向） | `2ce148a`（2026-12-07 10:04 UTC → 18:04 SGT） | v1.8.0（2026-12-03 UTC）                                                                | npm 包改名为 `@earendil-works/pi-agent-core` / `pi-coding-agent` 1.8.0 |
| Codex CLI   | `openai/codex`                                                | `7abbad4`（2026-12-07 09:41 UTC → 17:41 SGT） | `rust-v0.174.0`（2026-12-04 UTC）                                                       | `codex.rs` 已拆散，主循环现在在 `core/src/session/turn.rs`             |
| OpenCode    | `anomalyco/opencode`（原 `sst/opencode`，已重定向）           | `b22c3fd`（2026-12-07 09:48 UTC → 17:48 SGT） | v2.4.5（2026-12-04 UTC）                                                                | 已整体迁到 Effect 4；主循环在 `packages/core/src/session/runner/`      |
| Goose       | `aaif-goose/goose`（原 `block/goose`，已重定向）              | `fa09753`（2026-12-04 15:59 UTC → 23:59 SGT） | v1.62.0（2026-12-04 UTC）                                                               | 主循环重构成「状态机 + operation 管线」，核心抽到 `oi-kit-agent` crate |
| Claude Code | 闭源                                                          | —                                             | `@anthropic-ai/claude-code` 2.1.337；Agent SDK TS 0.3.337（2026-12-04 UTC）（[cc-npm]） | 只用官方文档和工程博客                                                 |

本地克隆在调研用的机器上，不在 kith 仓库里。

> 注意：`docs/architecture.md` §17 里对这几家的描述，有些已经过时了。比如 Codex 的 `codex.rs`、Goose 的「inspector 链 + `summon`」只剩部分，OpenCode 的结构也变了。本文以上表 commit 为准。

---

## 2. 各家主循环速写

### 2.1 Pi（`pi-agent-core`）：最小内核 + 钩子

- **结构**：两层 `while`（[pi-loop]）。
    - 内层：只要「还有工具调用」或者「有待注入的消息」就继续。每一轮依次是：`prepareNextTurn`（可以换 context/model，压缩也在这里做）→ 注入 steering → `prepareRequest` → 流式请求 → 执行工具 → `finishTurn`（可以返回 `end`/`continue`）。
    - 外层：内层自然结束后，如果 follow-up 队列里有消息，就再跑一轮（[pi-followup]）。
- **turn/step 的叫法**：Pi 的「turn」相当于 Kith 的 step（一次模型响应加上它的工具调用）；「agent run」相当于 Kith 的 turn。
- **事件**：`agent_start / turn_start / message_start / message_update / message_end / tool_execution_start / tool_execution_update / tool_execution_end / turn_end / agent_end`。消息有完整的 start→update→end 生命周期（[pi-stream]）。
- **工具执行**：默认 `parallel`（[pi-agent-defaults]）。
    - 「准备阶段」按顺序串行：参数校验加 `beforeToolCall` 钩子，也就是审批。
    - 「执行阶段」用 `Promise.all` 并发。
    - 结果**按模型给出的顺序**写回历史（[pi-parallel]）。
    - 只要有一个工具声明了 `executionMode: "sequential"`，整批串行（[pi-exec-mode]）。
    - 所有结果都带 `terminate: true` 时，提前结束（[pi-terminate]）。
- **停止**：没有工具调用、也没有排队消息；或者 `stopReason` 是 `error` / `aborted`。**没有 max turns**。
    - `stopReason == "length"`（被 max_tokens 截断）时，这条消息里的所有 tool call 直接判失败，不执行，因为参数可能被截断了（[pi-length]）。
- **Steering**：两个队列，`steeringMode` 和 `followUpMode` 默认都是 `one-at-a-time`，也可以设成 `all`（[pi-queuemode]、[pi-agent-defaults]）。steering 在每个 step 结束后取；压缩这类长时间准备工作结束后会再取一次（[pi-steer-poll]）。
- **重试和溢出**：在 coding-agent 层做自动重试，默认 3 次，基数 2s 指数增长，单次最长 60s（[pi-settings]、[pi-retrydelay]）。
    - 溢出靠**一张覆盖 20 多家 provider 的错误文案正则表**来识别（[pi-overflow]），还会识别「静默溢出」：请求成功了，但 `usage.input` 超过了窗口（[pi-overflow-silent]）。
    - 压缩有三个触发原因：`manual / threshold / overflow`（[pi-session-events]）。
- **权限**：**没有内置权限系统**，README 明说让你用容器（[pi-readme-perm]）。审批完全靠 `beforeToolCall` 或扩展的 `tool_call` 事件来实现（[pi-before]、[pi-ext-events]）。
- **Subagent**：内核里不提供（[pi-readme-nosub]），由扩展自己起子 session，再把用量记回父会话（[pi-ext-subagent]）。
- **持久化**：JSONL 追加式树，`id/parentId`，当前版本 v3（[pi-session-tree]）。
- **Thinking**：换了模型就丢掉旧的 thinking；同一个模型时保留带签名或加密的块（[pi-transform]）。
- **工具输出截断**：2000 行或 50KB（[pi-truncate]）。
- **测试**：`faux` provider 加 vitest，按脚本回放（[pi-faux]、[pi-tests]）。

### 2.2 Claude Code / Claude Agent SDK（文档）

- **结构**：「收集上下文 → 行动 → 验证 → 重复」（[an-sdk]、[cc-how]）。SDK 里的一个「turn」就是一次模型输出加上它的工具执行；模型不再调工具时结束，并产出 `ResultMessage`（[cc-loop]）。
- **事件**（SDK 消息流）：`SystemMessage(init / compact_boundary …)`、`AssistantMessage`、`UserMessage`（工具结果）、`StreamEvent`（打开 partial messages 时才有）、`ResultMessage`（subtype 有 `success / error_max_turns / error_max_budget_usd / error_during_execution`）（[cc-loop]）。
- **工具并发**：只读工具（Read/Glob/Grep，以及标了 `readOnlyHint` 的 MCP 工具）可以并发；Edit/Write/Bash 串行；**自定义工具默认串行**（[cc-loop]）。
- **停止和预算**：`maxTurns`、`maxBudgetUsd` 默认都**不限**。预算把 subagent 的花费也算进去（[cc-loop]）。
- **中断和 steering**：
    - `Esc`：立刻停，取消正在跑的工具。
    - 运行中输入消息：进队列，「**当前这批工具调用结束后，在同一个 turn 里**」交给模型。
    - 命令类输入：等 turn 结束再执行。
    - `Ctrl+Enter`：立即发送，能转后台的工作转后台（[cc-queue]、[cc-how]）。
    - SDK 里，streaming input 模式提供 `interrupt()`（[cc-streaming]）。
- **权限的求值顺序**：hooks → deny 规则 → ask 规则 → permission mode → allow 规则 → `canUseTool` 回调。hook 返回 allow **不能跳过**后面的 deny/ask 判断（[cc-perm]）。这和 Kith 的「deny 优先」一致。
- **Auto mode**：分类器分两阶段。第一阶段是单 token 快速过滤；被拦下的再进第二阶段做 CoT 复核。分类器看不到模型自己的推理（reasoning-blind）。另有输入侧的注入探针。subagent 在委派和返回时各过一次检查。文中公布的漏报率（FNR）是 17%（[an-auto]）。
- **Hooks**：30 多个事件，包括 `PreToolUse / PermissionRequest / PermissionDenied / PostToolUse / PostToolUseFailure / PostToolBatch / Stop / SubagentStart / SubagentStop / PreCompact / PostCompact / UserPromptSubmit / SessionStart / SessionEnd …`（[cc-hooks]）。
    - `PreToolUse` 可以 allow / deny / ask，还可以用 `updatedInput` **改写参数**。
    - `Stop` 可以用 `decision: block` 让 agent 继续干活，用 `stop_hook_active` 防止死循环。
    - `PostToolBatch` 在一整批并发工具都结束后触发一次（[cc-hooks]）。
- **压缩**：接近 auto-compact window 时自动做摘要，并发 `compact_boundary`。`PreCompact` hook 带 `trigger: manual|auto`（[cc-loop]）。window 按模型调，可以用 `/autocompact` 或 `CLAUDE_CODE_AUTO_COMPACT_WINDOW` 配置；会话空闲时也可能压缩（[cc-autocompact]）。
- **Subagent**：上下文独立，只把最终回复带回父会话。**默认可以嵌套到主会话下面三层**；到了深度上限就不给 `Agent` 工具（[cc-sub]）。
- **持久化**：每条消息、每次工具调用和结果都写进 `~/.claude/projects/` 下的 JSONL；支持 resume、fork、checkpoint（文件快照）（[cc-how]、[cc-sessions]）。
- **工具输出**：默认上限 25,000 tokens（[an-tools]）。
- **Context engineering**：Anthropic 推荐的顺序是：先清理旧的工具结果（tool result clearing，最轻量），再做摘要压缩，再加结构化笔记和 subagent（[an-context-eng]）。API 侧已经提供 `clear_tool_uses_20250919` 和 `clear_thinking_20251015` 两种服务端清理策略（[an-context-editing]）。

### 2.3 Codex CLI（`codex-rs`，Rust，跟我们最接近）

- **结构**：`run_turn`（[cx-run-turn]）是一个 `loop`。
    - 每次迭代调用 `run_sampling_request`（[cx-sampling]），返回 `needs_follow_up`：模型调了工具，或者有待处理的输入，就为 true。
    - 为 true 就继续；为 false 就跑 `Stop` hook，然后结束（[cx-follow]）。
    - turn 开始前做一次 pre-sampling compact；每个 step 之后再检查 token 状态，决定要不要做 mid-turn compact（[cx-follow]、[cx-autocompact-fn]）。
- **事件**：app-server 协议是 **thread / turn / item** 三层。通知包括 `turn/completed`、`item/started`、`item/completed`、`item/agentMessage/delta`；审批是 server→client 的请求，比如 `item/commandExecution/requestApproval`（[cx-notif]）。客户端命令有 `turn/start`、`turn/steer`、`turn/interrupt`（[cx-appserver]）。
- **工具执行**：
    - 流里每完成一个 output item，就**立刻**开始执行对应的 tool call，future 放进 `FuturesOrdered`；**流结束后按顺序收集结果**（[cx-item-done]、[cx-inflight]、[cx-drain]）。
    - 并发控制用一把 `RwLock<()>`：`supports_parallel` 的工具拿读锁，其他拿写锁（[cx-parallel]）。
- **审批和沙箱**：`ToolOrchestrator` 负责「审批 → 选沙箱 → 在沙箱里执行 → 被沙箱拒绝时请求提权，再审一次后重试」（[cx-orchestrator]）。审批策略是 `AskForApproval { UnlessTrusted, OnRequest(默认), Granular, Never }`（[cx-ask]）。另有一个 Guardian 自动审批器（独立 reviewer 会话）（[cx-guardian]）。
- **重试**：provider 默认请求重试 4 次、流重试 5 次，用户配置也有硬上限（[cx-retries]）；退避从 200ms 开始翻倍，带 ±10% 抖动（[cx-backoff]）。`ContextWindowExceeded` 不重试：先把 token 计数标成满，再把错误往上抛（[cx-overflow]）。
- **压缩**：
    - 自动压缩阈值是窗口的 90%，配置值只能比它小（[cx-autocompact]）。
    - 本地压缩 = 摘要 + 保留最近的用户消息（最多 20k tokens）（[cx-compact-keep]）。
    - 压缩请求本身溢出时，**从最旧的条目开始删**，这样能保住前缀缓存（[cx-compact]）。
    - 支持 OpenAI 的远程压缩（`compact_remote_v2`），也支持后台异步压缩（`async_compaction`）。
- **Hooks**：`PreToolUse / PermissionRequest / PostToolUse / PreCompact / PostCompact / SessionStart / UserPromptSubmit / SubagentStart / SubagentStop / Stop / Interrupt`（[cx-hooks]）。基本照着 Claude Code 的事件名来。
- **Subagent**：多 agent 线程，V1 默认深度 `DEFAULT_AGENT_MAX_DEPTH = 1`（[cx-depth]）。
- **持久化**：rollout JSONL 加 SQLite 状态库（sqlx）（[cx-rollout]、[cx-state]）。
- **Reasoning**：请求时带 `include: ["reasoning.encrypted_content"]`，加密的推理内容随历史回传，这样不依赖服务端状态，也兼容零数据保留（ZDR）（[cx-encrypted]、[oa-unroll]）。
- **工具输出**：截断策略按模型配，兜底是 10,000 字节（[cx-trunc]）；shell 命令默认超时 10s（[cx-exec-timeout]）。
- **测试**：用 wiremock 起一个假的 Responses API，喂预先写好的 SSE 事件序列：`sse(...)`、`mount_sse_sequence(...)`（[cx-tests]、[cx-tests-seq]）。

### 2.4 OpenCode（v2，Effect 4）

- **结构**：围绕一个持久化的 **inbox**（SQLite）做 `drain`。每个 drain 都从某个 `Position` 接着跑：`Fresh` / `Continue{step}` / `BetweenTurns`（[oc-runner]）。
    - 在 step 边界只取 steer；在 turn 入口或空闲时，还可以取一条排队的 prompt（[oc-runner]、[oc-inbox]、[oc-inbox-plan]）。
- **工具执行**：在 provider 流里每收到一个 `tool-call` 事件，就 fork 一个 fiber 去执行，所以**边流边执行、天然并发**；执行完先过 `toolOutput.truncate`，再发布结果（[oc-step-tools]）。截断上限 2000 行或 50KB，完整输出存成文件，保留 7 天（[oc-tool-output]）。
- **中断**：用户停止时，先请正在跑的工具「自行收尾」，超时没收完就强制中断（[oc-step-interrupt]）。
- **停止**：agent 可以配 `steps`。到上限后 `toolChoice: none`，并注入 `MAX_STEPS_PROMPT`，要求模型只用文字总结已完成的工作、剩下的工作和下一步建议（[oc-maxsteps]、[oc-maxsteps-use]）。
- **重试**：默认最多 10 次，指数 2s 起、单次间隔封顶 10s，带抖动；`Retry-After` 最多认 15 分钟；DNS 或网络不可达单独按 1 小时预算算；超时类错误最多重试 3 次（[oc-retry]）。重试前发 `RetryScheduled` 事件，并经过插件 hook `session.retry`（[oc-runner-retry]）。
- **溢出**：provider 报 `context-overflow`，**并且还没有任何输出**时，转去压缩，然后重来（[oc-step-overflow]）。
- **压缩**：预留默认 15%，至少 16k（[oc-compaction-settings]、[oc-ceiling]）；默认 `{ auto: true, keep: 15_000, background: true }`，也就是接近阈值时**后台先算好摘要**，到点直接换上（[oc-compaction-keep]）。
- **权限**：规则 `allow | ask | deny`，deny 优先。插件可以挂 `permission.evaluate` hook。审批入口是工具内部调用 `permission.assert`：「deny 或带反馈的拒绝 → 工具报错；普通拒绝 → 结束当前 step」（[oc-perm-hook]）。
- **Hooks**：分 `tool.execute.before/after`（只有 before 能失败，用来拦截）（[oc-tool-hooks]），以及 `session.prompt / context / compaction / model.request / http.request / retry …`（[oc-session-hooks]）。
- **Subagent**：子 session；深度可以配，默认 1（[oc-depth]）。
- **持久化**：事件溯源。`SessionEvent.DurableEvent` 写进 SQLite，再由 projector 投影成消息表（[oc-projector]）。
- **Reasoning**：只回放给生成它的那个模型；换了 provider，就交给目标适配器处理可读的 reasoning（[oc-reasoning]）。
- **测试**：`@opencode/http-recorder`，录一次真实的 HTTP/WebSocket 流量，之后回放确定性的 JSON cassette（[oc-recorder]）。

### 2.5 Goose（v1.62，Rust）

- **结构**：一个**可重入的状态机**。`StateMachine::run` 的循环是：`load(session)` → `step()` 按顺序找**第一个适用的 operation** 来跑 → `apply(effects)` 落库 → 根据 `RunStatus` 决定继续还是退出（[gs-machine-run]、[gs-machine-step]）。
    - operation 依次是 Skill、BangCommand、ContextRelevance、Compaction、FinalOutput、ToolApproval、Recipe、Extension(工具)、UnhandledToolCalls、Subagent、**Steer**、ToolPairCompaction、Doctor、Retry、StopHook、**MaxTurns**、Status，最后是 **Inference**（[gs-builder]）。
    - 换句话说，「主循环」就是一条声明式的管线。每一步只做一件事，做完就落盘。
- **工具执行**：一个 turn 里的所有工具调用并发执行，**每个结果一完成就记录下来**，这样取消时已经完成的结果也能保留（[gs-batch]）。超过 200k 字符的大输出另行处理（[gs-large]）。
- **中断**：`finalize` 里给所有缺结果的 tool request 补一条错误结果：「Tool call was interrupted before completing」（[gs-interrupted]、[gs-machine-final]）。
- **停止**：`GOOSE_MAX_TURNS` 默认 1000；到了就发「I've reached the maximum number of actions… Would you like me to continue?」，把控制权交还给用户（[gs-maxturns-default]、[gs-maxturns]）。
- **重试**：provider 层默认 3 次，初始 1s，×2，单次封顶 30s（[gs-retry]）。
- **压缩**：默认阈值 0.8，再用 `GOOSE_AUTO_COMPACT_TOKEN_LIMIT=225k` 封顶，原因是 OpenAI 272k 以上按长上下文价格计费（[gs-threshold]、[gs-ctx]、[gs-compaction]）。另有 `ToolPairCompaction`，把成对的工具调用和结果单独做摘要。
- **权限**：模式 `Auto(默认) / Approve / SmartApprove`（[gs-mode]）；`ToolInspector` 链包括 Security、Egress、Adversary、Permission、Repetition（[gs-inspection]）。
- **Hooks**：遵循 Open Plugins hooks 规范：`PreToolUse / PostToolUse / PostToolUseFailure / SessionStart / SessionEnd / UserPromptSubmit / BeforeShellExecution / Stop …`，目前只支持 `type: command`（[gs-hooks]）。
- **Subagent**：`delegate` 工具起一个 `SubAgent` 类型的 session，**禁止嵌套**（「Delegated tasks cannot spawn further delegations」），完成后还可以 `resume`（[gs-summon-nest]、[gs-summon-tool]）。
- **持久化**：SQLite（[gs-session-sqlite]）。
- **测试**：`TestProvider` 支持录制和回放（[gs-testprovider]）；状态机有一套 dummy API 生命周期测试（[gs-sm-tests]）。

---

## 3. 对比总表

### 3.1 结构、事件、工具

| 维度             | Pi                                              | Claude Code                             | Codex                                        | OpenCode                              | Goose                                             | **Kith 现状**                   |
| ---------------- | ----------------------------------------------- | --------------------------------------- | -------------------------------------------- | ------------------------------------- | ------------------------------------------------- | ------------------------------- |
| 循环形态         | 双层 while（steer 内层 / follow-up 外层）       | 「gather → act → verify」循环（文档）   | `run_turn` loop + `needs_follow_up`          | 持久化 inbox 的 `drain` + step runner | 状态机：load → 首个适用 operation → 落盘 → reload | 单层 `loop`，`run_turn`         |
| 流式事件         | message start/update/end；tool start/update/end | SDK 消息流 + 可选 partial stream events | thread/turn/item 通知，`item/*/delta`        | Bus 事件 + 持久化事件投影             | Emitter + 持久化 effects                          | 扁平 `AgentEvent`，没有 item id |
| 工具何时开始执行 | 流结束后                                        | 流结束后（文档没细说）                  | **流中**，item 一完整就开始                  | **流中**，收到 tool-call 就开始       | 流结束后                                          | 流结束后                        |
| 并发策略         | 默认全并发；有 sequential 工具就整批串行        | 只读并发，写操作串行                    | RwLock：parallel 读锁 / 其他写锁             | 全部并发（fiber）                     | 全部并发（batch）                                 | **全串行**（TODO M1）           |
| 结果顺序         | 按模型给出的顺序                                | —                                       | 按顺序（`FuturesOrdered`）                   | 按来源顺序                            | 完成即记录                                        | 按顺序                          |
| 输出截断         | 2000 行 / 50KB                                  | 25k tokens                              | 按模型配，兜底 10KB                          | 2000 行 / 50KB + 落文件               | 200k 字符转大输出处理                             | bash 30k；read 2000 行          |
| 最大步数         | 无                                              | 默认不限，`maxTurns` + `maxBudgetUsd`   | core 里没有 max turns 配置（本次 grep 确认） | per-agent `steps`，到上限只许文字总结 | 1000，到上限问用户                                | 50，到上限直接停                |
| 截断的 tool call | `length` 时全部判失败                           | —                                       | —                                            | —                                     | —                                                 | **会执行**（有风险）            |

### 3.2 可靠性、交互、扩展

| 维度          | Pi                                    | Claude Code                                    | Codex                                | OpenCode                                      | Goose                                 | **Kith 现状**                                |
| ------------- | ------------------------------------- | ---------------------------------------------- | ------------------------------------ | --------------------------------------------- | ------------------------------------- | -------------------------------------------- |
| Provider 重试 | 3 次，2s 起，单次最长 60s             | 有（文档没给参数）                             | 请求 4 次 / 流 5 次，200ms 起 ×2     | 10 次，2s→10s 封顶；RA ≤ 15 分钟；断网 1 小时 | 3 次，1s ×2，封顶 30s                 | **无**                                       |
| 溢出检测      | 正则表 + 静默溢出（usage > 窗口）     | —                                              | `ContextWindowExceeded`              | `context-overflow`，且没有输出时才处理        | 估算 + reported usage                 | 只在建流时报的 `ContextOverflow`             |
| 溢出处理      | 压缩后重试                            | 自动压缩                                       | 标满 → 压缩                          | 压缩后重来                                    | 压缩                                  | 压一次再重试（同 OpenCode）                  |
| 中断          | AbortSignal；没跑的工具判 aborted     | Esc 取消正在跑的工具                           | `turn/interrupt`；token 层级取消     | 先请工具自行收尾，超时强制中断                | 取消后补 interrupted 结果             | CancellationToken；未执行的 call 补错误结果  |
| Steering      | 双队列，one-at-a-time / all           | 工具批次结束后、同一 turn 内注入               | `turn/steer`                         | inbox：steer vs queue，**落库**               | `SteerOperation`                      | 协议里有 `Steer`，**循环没实现**             |
| 审批接入点    | `beforeToolCall`（串行准备阶段）      | hooks → deny → ask → mode → allow → canUseTool | Orchestrator：审批 → 沙箱 → 提权重试 | 工具内部 `permission.assert`                  | ToolApproval operation + inspector 链 | 执行前逐个：assess → evaluate → ask/classify |
| 拒绝之后      | 由 hook 决定                          | （文档未细述）                                 | 返回模型                             | 普通拒绝结束 step；带反馈的拒绝 → 工具错误    | —                                     | 工具错误，**继续循环**                       |
| Subagent      | 内核没有（交给扩展）                  | 默认最多 3 层；只回最终结果                    | 默认深度 1                           | 默认深度 1，可配                              | 禁止嵌套；可以 resume                 | 深度 1；串行；回最后一条文字                 |
| Hooks         | 扩展事件很多，`tool_call` 可拦截      | 30+ 事件；`updatedInput`；Stop 能阻止结束      | 11 个，同 Claude Code 风格           | tool.execute.before/after + session.*         | Open Plugins hooks（command）         | 设计里有，循环**没接**                       |
| 持久化        | JSONL 树（v3）                        | JSONL + 文件 checkpoint                        | rollout JSONL + SQLite               | SQLite 事件溯源 + 投影                        | SQLite，每个 operation 落盘           | 设计：SQLite entry 树；循环只发事件          |
| Thinking 回传 | 同模型保留（含签名/加密）；换模型丢弃 | API 规则：工具循环内要回传 thinking 块         | `encrypted_content` 回传             | 只回给原模型                                  | `preserve_thinking` 能力位            | 全部保留，适配器再决定丢不丢                 |
| 测试          | faux provider                         | —                                              | wiremock + SSE fixtures              | http-recorder cassette                        | TestProvider 录制/回放 + dummy API    | `MockProvider` 脚本 + `VecSink`              |

---

## 4. 分维度讨论（要点）

**4.1 Turn / step 边界。** 五家都把「一次模型调用 + 它的工具调用」当作最小单位（Kith 叫 step），把「一次用户输入到模型不再调工具」当作 turn。差别在于 step 边界上要做哪些事：

- Pi 和 Codex 在边界上做的事都一样：取 steering、检查压缩、跑 hooks、决定要不要继续。
- Goose 把这些事拆成一个个 operation，按顺序跑。
- 对 Kith 来说，最实用的做法是**把 step 边界写成一个显式的函数**，比如 `between_steps()`，里面固定按顺序做：取 steer → 检查预算和步数 → 检查压缩 → 跑 hooks。不要把这些逻辑散落在 loop 里。这算是 Goose 管线的轻量版，但不需要每一步都 reload。

**4.2 流式与 UI。** Codex 的 item 模型最适合多客户端：每个 item 有 id，经过 `started → delta… → completed`，客户端断线重连后能按 id 对账。Pi 的 message 生命周期是同一个思路。Kith 现在的 `TextDelta` / `ThinkingDelta` 不带 item/entry id，两个客户端同时订阅、或者断线重连时，就没办法把 delta 准确对到某条消息上。

**4.3 工具执行。**

- 「流中就开始执行」（Codex、OpenCode）能省掉一部分延迟，但会让**审批顺序**和**取消语义**都复杂很多。比如模型后面又输出了一句取消，已经开跑的写操作就收不回来了。
- Claude Code 的读写分离、Codex 的 RwLock 是现在最稳妥的折中。
- Pi 的「串行准备（审批）+ 并行执行 + 按序写回」正好能套进 Kith 的 `assess → evaluate → ask → call` 流程。

**4.4 停止条件。** 「到上限就硬停」（Kith 现状）会留下一个半途而废、没有总结的会话。OpenCode 的做法是禁用工具，要求模型写总结；Goose 的做法是把控制权交还给用户，问要不要继续。两者用户体验都更好。另外，Kith 现在在 `MaxTokens` 时会执行可能被截断的 tool call，而且在没有工具调用时把 `MaxTokens` 映射成了 `MaxSteps`，语义不对。

**4.5 错误、重试、溢出。** 共识有四条：

- 可重试的只有 429、5xx、529、网络/传输错误、流中断。
- 退避要带抖动，`Retry-After` 要尊重但要封顶。
- **只有在本 step 还没有任何工具开始执行时**，才能重放这个 step。
- 溢出不走重试，走压缩。

Pi 那张溢出正则表很值得借鉴：Kith 会接很多 OpenAI-compatible 后端，各家的错误文案五花八门。

**4.6 中断与 steering。** 有三种语义：

- **interrupt**：立刻停。
- **steer**：等这批工具跑完，在同一个 turn 的下一次请求前注入。
- **follow-up / queue**：等 turn 结束再开一个新 turn。

Claude Code、Pi、OpenCode、Codex 都同时区分了这三种。OpenCode 把队列落库，kithd 这种「客户端断开后会话继续跑」的服务形态正好需要这一点。

**4.7 审批接入点。** 有三种放法：

- **循环层**：Kith、Pi 的 `beforeToolCall`、Claude Code。
- **工具内部**：OpenCode 的 `permission.assert`。
- **专门的 orchestrator**：Codex，因为它要和沙箱提权联动。

Kith 已经决定 `Tool::assess` 和 `call` 分离、在循环层判权限，这和 Claude Code、Pi 一致，也方便审计。**维持不变。**Codex 的 orchestrator 可以等 M3 做沙箱时再参考。

**4.8 压缩。** 五家都是「阈值触发 + 摘要 + 保留尾部原文」。差别在三个地方：

| 差别             | 各家做法                                                               |
| ---------------- | ---------------------------------------------------------------------- |
| 阈值依据         | Pi、Codex、Goose 优先用 provider 返回的 usage                          |
| 检查时机         | Codex 在 turn 前和 step 后都检查；OpenCode、Codex 还会在后台提前算摘要 |
| 压缩请求本身溢出 | Codex 从最旧的条目开始删                                               |

Anthropic 的建议是先清理旧工具结果，再做摘要（[an-context-eng]），这和 Kith 阶段 1 的 microcompact 一致。要注意的是，microcompact 会让 prompt cache 从被改动的位置开始失效。Kith 现在只在阈值到了才做，这样是对的。

**4.9 Subagent。**

- 深度：Codex、OpenCode 默认 1，Goose 禁止嵌套，Claude Code 默认 3 层。
- 返回内容：都只把最终结果带回父会话。
- 预算：Claude Code 把 subagent 的花费算进总预算；Goose 的 delegate 可以带 `max_turns`，也可以 `resume`。

**4.10 Hooks。** Claude Code、Codex、Goose 的事件名正在趋同：`PreToolUse / PostToolUse / Stop / PreCompact / SessionStart / UserPromptSubmit / SubagentStart / SubagentStop`。Kith 的 hook 名字已经和它们对齐。还缺两个：`Stop`（能阻止结束）和 `PostToolBatch`。

**4.11 持久化与恢复。** 落盘粒度从粗到细是：每条消息（Pi、Claude Code）→ 每个工具结果（Goose batch）→ 每个 operation（Goose）→ 每个事件（OpenCode 事件溯源）。不管粒度多细，恢复时都要处理「有 tool_use 但没有 tool_result」的情况。Goose 的 finalize 给出了标准答案：补一条 interrupted 结果。

**4.12 Reasoning。** 各厂商规则不一样，适配器必须知道每段 thinking 是谁产生的：

- DeepSeek：带 tools 的请求里，之前所有轮的 `reasoning_content` 都要回传（[ds-thinking]）。
- Anthropic：工具循环里要保留 thinking 块，签名只对原模型有效（[an-thinking]）。
- OpenAI：回传加密的推理内容。

Pi 和 OpenCode 都是「换了模型就丢弃 thinking」。

**4.13 测试。** 三个层次：

1. 脚本化的假 provider（Pi faux、Kith MockProvider）
2. HTTP 层的 SSE fixture（Codex wiremock）
3. 录一次真实流量再回放（OpenCode http-recorder、Goose TestProvider）

Kith 现在只有第 1 层。DeepSeek 的各种怪行为（reasoning_content、资源不足报错）最适合用第 3 层固化下来。

---

## 5. Kith 现状对照（`kith-core` @ c7b8762）

**已经做到的：**

- `run_turn` 循环结构清晰：每个 step 前检查压缩 → 流式请求 → 提交 assistant 消息 → 串行执行工具 → 提交 tool_result。
- 取消贯穿流、审批等待和工具执行；中断时给已经收到的 tool call 补上 `interrupted by user` 结果，维持 tool_use/tool_result 配对不变量。
- 审批链完整：`assess → PermissionEngine::evaluate → Ask（人）/ Classify（AutoApprover，拿不准时转人）/ Deny`；`AllowAlways` 写入会话规则。
- 审计：每次工具调用都记录 begin/finish，被拒的也记录。
- 压缩：stage 1 microcompact、stage 2 摘要（切分点不拆开工具对）、stage 3 溢出后压一次再重试。
- Subagent：`task` 工具由循环拦截；深度 1；权限只能收紧；子会话只把审批和错误事件转给父会话；只回最后一条 assistant 文本。
- DeepSeek：thinking 块写进历史，用于回传。
- 测试：`MockProvider` 脚本加 `VecSink`。

**差距（按影响排序）：**

1. 没有 provider 重试或退避（`docs/architecture.md` §4.1 说在 provider 层做，但代码里还没有）。
2. 流中途出错时，直接 `return Err`：已经流出来的文本不提交，也不重试，`TurnFinished` 也不发。
3. `MaxTokens` 时照样执行可能被截断的 tool call；没有工具调用时还把 `MaxTokens` 映射成了 `MaxSteps`。
4. 工具全串行；`ToolSpec.read_only` 已经有了，但没用上。
5. Steering 和 follow-up 在协议里有（`ClientCommand::Steer`），循环没实现。
6. 压缩只在 step 开头用 chars/4 估算触发，没用 `Usage` 里的实际 input tokens；`ContextOverflow` 只在建流时识别，流中途的错误事件和「静默溢出」都识别不了。
7. 事件没有 item/entry id；delta 和持久化 entry 共用 seq 的设计有冲突（见 §7）。
8. 到达 max_steps 直接停，没有总结。
9. Hooks 还没接进循环（`PreToolUse / PostToolUse / Stop / PreCompact / UserPromptSubmit`）。
10. 持久化：循环只 emit `MessageCommitted`，由 kithd 落盘。工具结果是整批提交，中途崩溃会丢掉已经完成的结果，恢复时也没有补齐逻辑。
11. Subagent 串行；没有 token 和墙钟预算；返回内容里没有子会话 id 和用量。
12. Thinking 块没有记录是哪个 provider/model 产生的，也没有签名或加密字段，以后接 Anthropic/OpenAI reasoning 时会不够用。

---

## 6. 决策点（每条：选项 → 谁在用 → 取舍 → 推荐）

> 写法：「**推荐**」后面的理由默认已经考虑过 `docs/architecture.md` 的既有决定；和既有决定冲突的地方单独列在 §7。
> 编号说明：本节原编号为 D1–D11，现统一改为 L1–L11（L*n* = 原 D*n*），避免与 `docs/data-model.md` §9 的 D1–D10 混淆。

### L1. 循环骨架：单函数 loop，还是 operation 管线？

- **A. 维持单函数 `loop`，把 step 边界抽成固定顺序的 `between_steps()`**：Pi、Codex 都是这个形态。
- **B. Goose 式状态机**：每一步都 load → 跑第一个适用的 operation → 落盘 → reload。
- **C. OpenCode 式持久化 inbox + drain**：从 Position 接着跑。
- 取舍：B 和 C 对崩溃恢复、热插拔 operation 最友好，但代码量和心智负担大很多，每一步都 reload 也有开销。A 最简单，配合 L9 的细粒度落盘，也能得到 B 的大部分好处。
- **推荐 A**。在 `between_steps()` 里固定顺序：取 steer → 检查预算和步数 → 检查压缩 → `PreStep` hooks。steer 队列按 L4 落库，借鉴 C 最有价值的那一点。

### L2. 工具执行：并发策略和审批放在哪

- **A. 全串行**：Kith 现状。
- **B. 只读并发、写操作独占**：Claude Code 按 `readOnlyHint`；Codex 用 RwLock。审批阶段串行、按模型顺序进行（Pi 的准备阶段），执行阶段并发，结果按模型顺序提交。
- **C. 全部并发**：Pi 默认、OpenCode、Goose。
- **D. 流中就开始执行**：Codex、OpenCode。
- 取舍：
    - C 在两个写操作改同一个文件时会出竞态。
    - D 延迟最低，但审批弹窗的顺序、取消时已经开跑的写操作都更难处理，和「R3 永不自动、人要逐个看」的体验有冲突。
    - B 的并发判据可以直接用 Kith 已有的信息。
- **推荐 B**。
    - 判据：`ToolSpec.read_only` 并且 `assess` 的 risk 是 R0，满足就拿读锁，否则拿写锁。`task`（subagent）按读锁处理，上限 4 个。
    - 审批串行，按模型顺序进行。
    - 结果按模型顺序提交。
    - D 先不做，等 M2 用延迟数据再评估。

### L3. 用户拒绝之后怎么办

- **A. 作为工具错误返回模型，继续循环**：Kith 现状。
- **B. 普通拒绝结束当前 step 或 turn；带反馈的拒绝作为错误返回，继续循环**：OpenCode。
- 取舍：A 的问题是，模型被拒后常常换个写法再试，用户要连点好几次拒绝。B 把「不要」和「不要，改用 X」区分开了。
- **推荐 B**。`PermissionReply::Deny { reason: None }` 结束 turn，`StopReason::Denied`（新增）；`Deny { reason: Some(..) }` 把理由作为 tool_result 返回，继续循环。规则 deny 和分类器 block 仍然按 A 处理，因为那时没有人在场。

### L4. Steering / 排队 / 中断语义

- **A. 只支持 interrupt，然后重新发消息。**
- **B. 三种都要**：`Interrupt`（立即停）、`Steer`（这批工具结束后、同一个 turn 内注入）、`SendMessage`（忙的时候进 follow-up 队列，turn 结束后开新 turn）。Pi、Claude Code、Codex、OpenCode、Goose 都是这样。
- **C. 在 B 的基础上，「立即发送」= 先 interrupt 再 steer**：Claude Code 的 `Ctrl+Enter`。
- 子选项：一次注入所有排队的 steer（`all`），还是一次只注入一条（`one-at-a-time`，Pi 默认）？队列要不要落库（OpenCode 落库）？
- **推荐 B + C**。
    - steer 用 `all`：用户连着打了几句，本意就是一起看。
    - follow-up 用 `one-at-a-time`，每条一个 turn。
    - 两个队列都**落进 SQLite**（新表或 `entries kind='queued'`），kithd 重启不丢。
    - 被 interrupt 的 turn 里，排队的消息按 Claude Code 的做法紧接着发出去。

### L5. 事件模型

- **A. 维持扁平 `AgentEvent`**：Kith 现状。
- **B. 引入 item 生命周期**：每个 assistant 消息、工具调用、压缩、subagent 都有 `item_id`，事件分 `ItemStarted / ItemDelta / ItemCompleted`。Codex 是 thread/turn/item；Pi 是 message start/update/end。
- **C. 纯事件溯源**：所有事件落库，状态全部由投影得出（OpenCode）。
- 取舍：C 最彻底，但 delta 落库量大，还要写投影器。B 能解决多客户端对账和断线重连，改动不大。
- **推荐 B**，同时把事件分成两类：
    - **持久事件**：`ItemCompleted`、`TurnStarted`、`TurnFinished`、`PermissionRequested`、`PermissionResolved` 等，落库，带 seq。
    - **瞬时事件**：`ItemDelta`，只广播，不落库。客户端重连后先拿持久状态，再接上实时 delta。

    这件事和 §7 的第 1 条连在一起。

### L6. 重试策略

- **A. 只在 provider 层，固定指数退避。**
- **B. 两层**：
    - provider 层：首字节之前出错就重试 HTTP 请求。
    - loop 层：流中途断了，**只在本 step 还没有任何工具开始执行时**，丢掉半截输出重放这个 step；同时发 `RetryScheduled` 事件，经过 hook。

    Codex（请求/流两套计数）、OpenCode（RetryScheduled + hook）都是这样。

- 参数对比：Codex 4/5 次、200ms 起；OpenCode 10 次、2s→10s；Pi 3 次、2s 起、最长 60s；Goose 3 次、1s 起、最长 30s。
- **推荐 B**，参数取中间值：
    - 最多 **5 次**，**1s 起 ×2**，单次封顶 **30s**，带 ±20% 抖动。
    - `Retry-After` 优先，但最多认 **5 分钟**；超过就直接报错，让用户决定。
    - 只对 429、5xx、529、传输错误、DeepSeek `insufficient_system_resource` 重试；400、401、403 和溢出不重试。
    - 断网（DNS、不可达）先不单独做预算，M2 再参考 OpenCode 的 1 小时窗口。

### L7. 停止条件和最大步数

- **A. 硬停**：Kith 现状，默认 50 步。
- **B. 到上限后禁用工具，要求模型用纯文本总结已完成的工作、剩下的工作和下一步**：OpenCode。
- **C. 到上限把控制权交给用户，问要不要继续**：Goose，默认 1000 步。
- **D. 不限步数，只用 token 或费用预算**：Claude Code 默认。
- **推荐 B + 预算**：
    - 主会话 `max_steps` 默认提到 **200**（50 对编码任务太少；Goose 1000、Claude Code 不限都说明长任务很常见）。subagent 维持 30–40。
    - 再加一个 profile 级的 `max_turn_tokens` 或费用上限，把 subagent 的用量也算进去（Claude Code 的做法）。
    - 到上限后多跑一个「无工具」的 step 拿总结，`StopReason::MaxSteps` 带上这份总结。
    - **顺手修两个问题**：`ProviderStop::MaxTokens` 并且有 tool call 时，所有 call 判失败、不执行（Pi 的做法）；没有 tool call 时新增 `StopReason::MaxTokens`，不要再借用 `MaxSteps`。

### L8. 压缩触发

- **A. 维持现状**：每个 step 前，用 chars/4 估算。
- **B. 用上一次响应的实际 `usage.input_tokens`，加上之后新增消息的估算，作为当前用量**（Pi、Codex、Goose 都优先用实际 usage）；并且在**工具结果追加之后**也检查一次（Codex 的 MidTurn）；识别「静默溢出」，也就是 usage 超过窗口（Pi）。
- **C. 在 B 的基础上，接近阈值时后台先算好摘要，到阈值直接换上**：OpenCode、Codex。
- 阈值本身：Kith 的 `window − max(15%, 16k)` + 保留 20k，和 OpenCode、Pi 一致，**维持**。另外加一个**绝对上限**，比如 Goose 的 225k，避免大窗口模型进入长上下文计费档，也减少 context rot（[chroma-rot]）。
- **推荐 B 现在做，C 留到 M2**。
    - 窗口未知时，按 64k 处理（文档里本来就有这个 TODO）。
    - 压缩请求本身溢出时，借鉴 Codex：从最旧的条目开始删，再重试。
    - 加一个 profile 可配的 `compact_cap_tokens`，默认不设；DeepSeek、OpenAI 这类按长上下文分档计费的 provider 可以设。

### L9. 持久化粒度和恢复

- **A. 每条消息提交一次**：Kith 现状；Pi、Claude Code 的 JSONL。
- **B. 在 A 的基础上，每个工具结果完成就落盘**（Goose `ToolCallBatch`）；**恢复时**给没有配对的 tool_use 补一条 interrupted 结果（Goose finalize）；delta 不落盘。
- **C. 每一步都落盘再 reload**（Goose 状态机），或者全事件溯源（OpenCode）。
- 取舍：B 用很小的代价解决了「kithd 崩溃丢掉已完成的工具结果」和「恢复后历史不合法、请求被 provider 拒绝」两个实际问题。
- **推荐 B**。
    - tool_result 改成按完成顺序**逐条**落 entry。发给模型时仍然合并成一条 user 消息，并按 tool_use 顺序排列。
    - 会话加载时，跑一次 `repair_dangling_tool_uses()`。
    - kithd 启动时，把状态为「运行中」的 turn 标成 `Interrupted`。

### L10. Subagent 调用和返回

- **A. 维持现状**：深度 1、串行、只回最后一段文字。
- **B. 深度 1，同一个 step 里的多个 `task` 并发**（上限 4，文档里已经计划）；**返回结构化结果**：最终文字，加上 `child_session_id`、steps、tokens、`stop_reason`；子会话有自己的 token 和墙钟预算；支持 `resume`（Goose、Claude Code 都支持）。
- **C. 放开嵌套**：Claude Code 默认 3 层。
- 取舍：C 的预算归属和审批冒泡都要重新设计，而 Codex、OpenCode、Goose 都选了 1 或禁止嵌套。
- **推荐 B**，维持深度 1。
    - `resume` 留到 M2。
    - 子会话被 `MaxSteps` 或超预算截断时，也要像 L7 那样先拿一份总结再返回。
    - 返回时套用 L2 的 auto-review 返回检查（文档里已经计划在 M2 做）。

### L11（可选）. Thinking 跨轮处理

- **A. 维持现状**：全部保留，由适配器决定丢不丢。
- **B. `ContentBlock::Thinking` 增加 `origin { provider, model }` 和可选的 `signature`/`encrypted` 字段**。同一个模型时，原样回传（DeepSeek 需要 `reasoning_content`，Anthropic 需要签名块，OpenAI 需要加密内容）；换了模型就丢掉（Pi、OpenCode）。
- **推荐 B**。这和「DeepSeek `reasoning_content` 回传」的既有决定完全兼容，只是把「适配器决定」所依据的信息补齐了。压缩摘要时**不要把 thinking 写进摘要**。

---

## 7. 需要回看的既有决定

| #   | 既有决定（`docs/architecture.md`）                 | 调研发现                                                                                                                                                            | 建议                                                                                                                                                                                                     |
| --- | -------------------------------------------------- | ------------------------------------------------------------------------------------------------------------------------------------------------------------------- | -------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| 1   | §11.3：`entries.seq` 无空洞，**兼作 SSE event id** | 流式 delta（Text/Thinking/ToolCallOutput）不是 entry；如果也占 seq，entries 就会有空洞，或者 delta 根本没有 id。Codex、OpenCode 都把「通知/事件」和「持久状态」分开 | 改成**两个序号**：`entries.seq`（状态）和 `events.seq`（每个会话的事件序号，SSE 的 `Last-Event-ID` 用它）。delta 不落库，但占用 events.seq；重连时只能补发持久事件，客户端用 `ItemCompleted` 对账。见 L5 |
| 2   | §9.1：hooks「只能收紧权限，不能放宽」              | Claude Code 的 `PreToolUse` 可以 `updatedInput` 改写参数；hook 返回 allow 也**不跳过** deny/ask（[cc-perm]）；`Stop` hook 可以阻止结束                              | **维持「只能收紧」**。另外允许 `updatedInput`，但改写后**重新 `assess` 和 `evaluate`**，deny 照样优先。新增 `Stop` 和 `PostToolBatch` 两个 hook 事件                                                     |
| 3   | §5：subagent 深度 1                                | Claude Code 现在默认 3 层（[cc-sub]）；Codex 默认 1（[cx-depth]）；OpenCode 默认 1（[oc-depth]）；Goose 禁止（[gs-summon-nest]）                                    | **维持 1**，原因同 §5（预算和审批归属）。记下 Claude Code 的变化，M3 再评估                                                                                                                              |
| 4   | §4.1：「重试在 provider 层」                       | 都是两层（HTTP 请求层 + 流/step 层），而且 step 层重试**只能发生在工具执行之前**                                                                                    | 按 L6 改为两层，更新 §4.1                                                                                                                                                                                |
| 5   | §6：4 阶段压缩                                     | 和 Anthropic 推荐的先清理工具结果、再摘要（[an-context-eng]），以及各家实现一致                                                                                     | **维持**；按 L8 补上实际 usage、mid-turn 检查、绝对上限                                                                                                                                                  |
| 6   | §4.1：max_steps 50                                 | 太保守；硬停的体验差                                                                                                                                                | 按 L7 改                                                                                                                                                                                                 |
| 7   | §17 参考资料                                       | 有几处已经过时（Codex 文件布局、Goose 架构、仓库改名）                                                                                                              | 本文作为最新版参考；§17 加一行指向本文                                                                                                                                                                   |

其余既有决定，包括 HTTP/JSON + SSE、`Tool::assess` R0–R3、deny 优先、R3 永不自动、插件先内置后子进程 JSON-RPC、SQLite 为准、Workspace/User/Profile、每次工具调用都审计、DeepSeek `reasoning_content` 回传，**调研没有发现要改的理由**。Codex 和 Claude Code 也都有自动审批器加「高风险必须人工」的分层，和 R3 的设计一致。

---

## 8. 测试策略建议（不是决策点，供参考）

1. **保留 `MockProvider` 脚本测试**，覆盖所有循环分支：并发批次、拒绝、中断、steer 注入、max steps 总结、MaxTokens 截断、溢出→压缩→重试、step 重放。
2. **加一层 SSE fixture**：用 wiremock 或者 axum 起一个假的 `/chat/completions`，回放 DeepSeek/OpenAI 的原始 SSE 字节，测 `openai_compat` 和 `deepseek` 适配器（Codex 的做法）。
3. **录制/回放**：开发时用环境变量打开录制，把真实 DeepSeek 流量存成 cassette，CI 里只回放（OpenCode http-recorder、Goose TestProvider）。cassette 里要过滤掉 key。
4. **用可控时钟测退避**：`tokio::time::pause()`，测重试和超时，不真的 sleep。

---

## 9. 没能核实或有局限的地方

- **Claude Code 闭源**：工具「何时开始执行」（流中还是流后）、provider 重试参数、`maxTurns` 以外有没有内部安全上限，都只能看文档，文档没写。arXiv 2604.14228《Dive into Claude Code》（[arxiv-dive]）是第三方逆向分析，本文没有引用里面的数字。
- **Codex**：`turn.rs` 有 4000 多行，`ContextWindowExceeded` 抛出后，turn 层的具体恢复路径（是否一定会触发压缩再重试）没有逐行追到底，只确认了「标满 → 抛错」和「post-sampling 时 `token_limit_reached` 会触发 `run_auto_compact`」。Codex 的多 agent V2 没有深度限制（配置注释说 `max_depth` 是「V1 only」），V2 的并发和预算模型没有展开看。
- **OpenCode**：v2 代码量很大，工具并发只确认了「每个 tool-call fork 一个 fiber」，没有确认是否另有全局并发上限；权限规则是 last-match 还是别的匹配方式，这次没有重新核实（只确认了 deny 优先和 `assert` 的语义）。
- **Goose**：provider 重试常量来自 `oi-kit-provider-types`，各 provider 是否都用这套默认值没有逐个看；`RetryOperation` 是 recipe 级的「失败后重跑」，不是网络重试，表里没有混在一起写。
- **Pi**：没有看 `agent-session.ts` 里自动重试判断可重试错误的完整列表；没有确认是否另有并发上限。
- 各家的**默认值会随版本变**。本文数字只对应 §1 表格里的 commit。

---

## 10. 来源清单（正文中的 `[标签]` 均指向下列链接；GitHub 链接全部固定到 commit）

- `pi-loop`: <https://github.com/earendil-works/pi/blob/2ce148a3dd3a4756b214eb6524e2e8c3d7c600f2/packages/agent/src/agent-loop.ts#L172-L330>
- `pi-steer-poll`: <https://github.com/earendil-works/pi/blob/2ce148a3dd3a4756b214eb6524e2e8c3d7c600f2/packages/agent/src/agent-loop.ts#L184-L226>
- `pi-followup`: <https://github.com/earendil-works/pi/blob/2ce148a3dd3a4756b214eb6524e2e8c3d7c600f2/packages/agent/src/agent-loop.ts#L310-L326>
- `pi-length`: <https://github.com/earendil-works/pi/blob/2ce148a3dd3a4756b214eb6524e2e8c3d7c600f2/packages/agent/src/agent-loop.ts#L272-L281>
- `pi-exec-mode`: <https://github.com/earendil-works/pi/blob/2ce148a3dd3a4756b214eb6524e2e8c3d7c600f2/packages/agent/src/agent-loop.ts#L518-L533>
- `pi-parallel`: <https://github.com/earendil-works/pi/blob/2ce148a3dd3a4756b214eb6524e2e8c3d7c600f2/packages/agent/src/agent-loop.ts#L592-L660>
- `pi-terminate`: <https://github.com/earendil-works/pi/blob/2ce148a3dd3a4756b214eb6524e2e8c3d7c600f2/packages/agent/src/agent-loop.ts#L690-L692>
- `pi-before`: <https://github.com/earendil-works/pi/blob/2ce148a3dd3a4756b214eb6524e2e8c3d7c600f2/packages/agent/src/agent-loop.ts#L708-L780>
- `pi-after`: <https://github.com/earendil-works/pi/blob/2ce148a3dd3a4756b214eb6524e2e8c3d7c600f2/packages/agent/src/agent-loop.ts#L862-L912>
- `pi-stream`: <https://github.com/earendil-works/pi/blob/2ce148a3dd3a4756b214eb6524e2e8c3d7c600f2/packages/agent/src/agent-loop.ts#L390-L478>
- `pi-agent-defaults`: <https://github.com/earendil-works/pi/blob/2ce148a3dd3a4756b214eb6524e2e8c3d7c600f2/packages/agent/src/agent.ts#L250-L262>
- `pi-queuemode`: <https://github.com/earendil-works/pi/blob/2ce148a3dd3a4756b214eb6524e2e8c3d7c600f2/packages/agent/src/types.ts#L48-L55>
- `pi-transform`: <https://github.com/earendil-works/pi/blob/2ce148a3dd3a4756b214eb6524e2e8c3d7c600f2/packages/ai/src/api/transform-messages.ts#L120-L138>
- `pi-overflow`: <https://github.com/earendil-works/pi/blob/2ce148a3dd3a4756b214eb6524e2e8c3d7c600f2/packages/ai/src/utils/overflow.ts#L1-L30>
- `pi-overflow-silent`: <https://github.com/earendil-works/pi/blob/2ce148a3dd3a4756b214eb6524e2e8c3d7c600f2/packages/ai/src/utils/overflow.ts#L147-L168>
- `pi-shouldcompact`: <https://github.com/earendil-works/pi/blob/2ce148a3dd3a4756b214eb6524e2e8c3d7c600f2/packages/coding-agent/src/core/compaction/compaction.ts#L267-L270>
- `pi-settings`: <https://github.com/earendil-works/pi/blob/2ce148a3dd3a4756b214eb6524e2e8c3d7c600f2/packages/coding-agent/src/core/settings-defaults.ts#L8-L26>
- `pi-retrydelay`: <https://github.com/earendil-works/pi/blob/2ce148a3dd3a4756b214eb6524e2e8c3d7c600f2/packages/ai/src/utils/retry.ts#L198-L202>
- `pi-session-events`: <https://github.com/earendil-works/pi/blob/2ce148a3dd3a4756b214eb6524e2e8c3d7c600f2/packages/coding-agent/src/core/agent-session.ts#L215-L250>
- `pi-session-tree`: <https://github.com/earendil-works/pi/blob/2ce148a3dd3a4756b214eb6524e2e8c3d7c600f2/packages/coding-agent/src/core/session-manager.ts#L41-L100>
- `pi-truncate`: <https://github.com/earendil-works/pi/blob/2ce148a3dd3a4756b214eb6524e2e8c3d7c600f2/packages/coding-agent/src/core/tools/truncate.ts#L11-L12>
- `pi-ext-events`: <https://github.com/earendil-works/pi/blob/2ce148a3dd3a4756b214eb6524e2e8c3d7c600f2/packages/coding-agent/src/core/extensions/types.ts#L1647-L1716>
- `pi-readme-perm`: <https://github.com/earendil-works/pi/blob/2ce148a3dd3a4756b214eb6524e2e8c3d7c600f2/README.md#L88-L90>
- `pi-readme-nosub`: <https://github.com/earendil-works/pi/blob/2ce148a3dd3a4756b214eb6524e2e8c3d7c600f2/README.md#L19>
- `pi-faux`: <https://github.com/earendil-works/pi/blob/2ce148a3dd3a4756b214eb6524e2e8c3d7c600f2/packages/ai/src/providers/faux.ts#L25-L27>
- `pi-tests`: <https://github.com/earendil-works/pi/blob/2ce148a3dd3a4756b214eb6524e2e8c3d7c600f2/packages/agent/test/agent-loop.test.ts>
- `pi-ext-subagent`: <https://github.com/earendil-works/pi/blob/2ce148a3dd3a4756b214eb6524e2e8c3d7c600f2/packages/coding-agent/docs/extensions.md#L1703-L1710>
- `cx-run-turn`: <https://github.com/openai/codex/blob/7abbad450424bcafeb70af1a0f4664dda42b90c6/codex-rs/core/src/session/turn.rs#L228-L317>
- `cx-follow`: <https://github.com/openai/codex/blob/7abbad450424bcafeb70af1a0f4664dda42b90c6/codex-rs/core/src/session/turn.rs#L682-L870>
- `cx-sampling`: <https://github.com/openai/codex/blob/7abbad450424bcafeb70af1a0f4664dda42b90c6/codex-rs/core/src/session/turn.rs#L2140-L2340>
- `cx-overflow`: <https://github.com/openai/codex/blob/7abbad450424bcafeb70af1a0f4664dda42b90c6/codex-rs/core/src/session/turn.rs#L2288-L2292>
- `cx-inflight`: <https://github.com/openai/codex/blob/7abbad450424bcafeb70af1a0f4664dda42b90c6/codex-rs/core/src/session/turn.rs#L3290-L3300>
- `cx-drain`: <https://github.com/openai/codex/blob/7abbad450424bcafeb70af1a0f4664dda42b90c6/codex-rs/core/src/session/turn.rs#L3131-L3158>
- `cx-autocompact-fn`: <https://github.com/openai/codex/blob/7abbad450424bcafeb70af1a0f4664dda42b90c6/codex-rs/core/src/session/turn.rs#L1910>
- `cx-item-done`: <https://github.com/openai/codex/blob/7abbad450424bcafeb70af1a0f4664dda42b90c6/codex-rs/core/src/stream_events_utils.rs#L420-L430>
- `cx-parallel`: <https://github.com/openai/codex/blob/7abbad450424bcafeb70af1a0f4664dda42b90c6/codex-rs/core/src/tools/parallel.rs#L223-L400>
- `cx-orchestrator`: <https://github.com/openai/codex/blob/7abbad450424bcafeb70af1a0f4664dda42b90c6/codex-rs/core/src/tools/orchestrator.rs#L1-L4>
- `cx-guardian`: <https://github.com/openai/codex/blob/7abbad450424bcafeb70af1a0f4664dda42b90c6/codex-rs/core/src/guardian/mod.rs#L1-L3>
- `cx-ask`: <https://github.com/openai/codex/blob/7abbad450424bcafeb70af1a0f4664dda42b90c6/codex-rs/protocol/src/protocol.rs#L1186-L1209>
- `cx-hooks`: <https://github.com/openai/codex/blob/7abbad450424bcafeb70af1a0f4664dda42b90c6/codex-rs/hooks/src/schema.rs#L103-L126>
- `cx-retries`: <https://github.com/openai/codex/blob/7abbad450424bcafeb70af1a0f4664dda42b90c6/codex-rs/model-provider-info/src/lib.rs#L75-L82>
- `cx-backoff`: <https://github.com/openai/codex/blob/7abbad450424bcafeb70af1a0f4664dda42b90c6/codex-rs/async-utils/src/backoff.rs#L1-L18>
- `cx-autocompact`: <https://github.com/openai/codex/blob/7abbad450424bcafeb70af1a0f4664dda42b90c6/codex-rs/protocol/src/openai_models.rs#L584-L595>
- `cx-trunc`: <https://github.com/openai/codex/blob/7abbad450424bcafeb70af1a0f4664dda42b90c6/codex-rs/protocol/src/openai_models.rs#L1255>
- `cx-compact`: <https://github.com/openai/codex/blob/7abbad450424bcafeb70af1a0f4664dda42b90c6/codex-rs/core/src/compact.rs#L356-L372>
- `cx-compact-keep`: <https://github.com/openai/codex/blob/7abbad450424bcafeb70af1a0f4664dda42b90c6/codex-rs/core/src/compact.rs#L70>
- `cx-depth`: <https://github.com/openai/codex/blob/7abbad450424bcafeb70af1a0f4664dda42b90c6/codex-rs/core/src/config/mod.rs#L295>
- `cx-appserver`: <https://github.com/openai/codex/blob/7abbad450424bcafeb70af1a0f4664dda42b90c6/codex-rs/app-server-protocol/src/protocol/common.rs#L1145-L1168>
- `cx-notif`: <https://github.com/openai/codex/blob/7abbad450424bcafeb70af1a0f4664dda42b90c6/codex-rs/app-server-protocol/src/protocol/common.rs#L2137-L2151>
- `cx-encrypted`: <https://github.com/openai/codex/blob/7abbad450424bcafeb70af1a0f4664dda42b90c6/codex-rs/core/src/client.rs#L1343-L1346>
- `cx-state`: <https://github.com/openai/codex/blob/7abbad450424bcafeb70af1a0f4664dda42b90c6/codex-rs/state/Cargo.toml#L16-L22>
- `cx-rollout`: <https://github.com/openai/codex/blob/7abbad450424bcafeb70af1a0f4664dda42b90c6/codex-rs/rollout/src/compression.rs#L1396>
- `cx-tests`: <https://github.com/openai/codex/blob/7abbad450424bcafeb70af1a0f4664dda42b90c6/codex-rs/core/tests/common/responses.rs#L799>
- `cx-tests-seq`: <https://github.com/openai/codex/blob/7abbad450424bcafeb70af1a0f4664dda42b90c6/codex-rs/core/tests/common/responses.rs#L1570>
- `cx-exec-timeout`: <https://github.com/openai/codex/blob/7abbad450424bcafeb70af1a0f4664dda42b90c6/codex-rs/core/src/exec.rs#L67>
- `oc-runner`: <https://github.com/anomalyco/opencode/blob/b22c3fd34bb5b5bc3a510ec73f74383df08cae39/packages/core/src/session/runner/index.ts#L17-L63>
- `oc-step-tools`: <https://github.com/anomalyco/opencode/blob/b22c3fd34bb5b5bc3a510ec73f74383df08cae39/packages/core/src/session/runner/step.ts#L144-L178>
- `oc-step-overflow`: <https://github.com/anomalyco/opencode/blob/b22c3fd34bb5b5bc3a510ec73f74383df08cae39/packages/core/src/session/runner/step.ts#L240-L252>
- `oc-step-interrupt`: <https://github.com/anomalyco/opencode/blob/b22c3fd34bb5b5bc3a510ec73f74383df08cae39/packages/core/src/session/runner/step.ts#L113-L128>
- `oc-maxsteps`: <https://github.com/anomalyco/opencode/blob/b22c3fd34bb5b5bc3a510ec73f74383df08cae39/packages/core/src/session/runner/max-steps.ts>
- `oc-maxsteps-use`: <https://github.com/anomalyco/opencode/blob/b22c3fd34bb5b5bc3a510ec73f74383df08cae39/packages/core/src/session/runner/llm.ts#L298-L316>
- `oc-retry`: <https://github.com/anomalyco/opencode/blob/b22c3fd34bb5b5bc3a510ec73f74383df08cae39/packages/core/src/model-retry.ts#L11-L70>
- `oc-runner-retry`: <https://github.com/anomalyco/opencode/blob/b22c3fd34bb5b5bc3a510ec73f74383df08cae39/packages/core/src/session/runner/retry.ts>
- `oc-compaction-settings`: <https://github.com/anomalyco/opencode/blob/b22c3fd34bb5b5bc3a510ec73f74383df08cae39/packages/core/src/session/compaction.ts#L44-L66>
- `oc-compaction-keep`: <https://github.com/anomalyco/opencode/blob/b22c3fd34bb5b5bc3a510ec73f74383df08cae39/packages/core/src/session/compaction.ts#L278>
- `oc-ceiling`: <https://github.com/anomalyco/opencode/blob/b22c3fd34bb5b5bc3a510ec73f74383df08cae39/packages/core/src/session/compaction.ts#L1217-L1230>
- `oc-inbox`: <https://github.com/anomalyco/opencode/blob/b22c3fd34bb5b5bc3a510ec73f74383df08cae39/packages/core/src/session/inbox.ts#L60-L80>
- `oc-inbox-plan`: <https://github.com/anomalyco/opencode/blob/b22c3fd34bb5b5bc3a510ec73f74383df08cae39/packages/core/src/session/inbox.ts#L515-L530>
- `oc-depth`: <https://github.com/anomalyco/opencode/blob/b22c3fd34bb5b5bc3a510ec73f74383df08cae39/packages/core/src/session/subagent-depth.ts>
- `oc-tool-output`: <https://github.com/anomalyco/opencode/blob/b22c3fd34bb5b5bc3a510ec73f74383df08cae39/packages/core/src/tool-output.ts#L13-L16>
- `oc-perm-hook`: <https://github.com/anomalyco/opencode/blob/b22c3fd34bb5b5bc3a510ec73f74383df08cae39/packages/plugin/src/effect/permission.ts#L21-L33>
- `oc-tool-hooks`: <https://github.com/anomalyco/opencode/blob/b22c3fd34bb5b5bc3a510ec73f74383df08cae39/packages/plugin/src/effect/tool.ts#L25-L45>
- `oc-session-hooks`: <https://github.com/anomalyco/opencode/blob/b22c3fd34bb5b5bc3a510ec73f74383df08cae39/packages/plugin/src/effect/session.ts#L209-L224>
- `oc-reasoning`: <https://github.com/anomalyco/opencode/blob/b22c3fd34bb5b5bc3a510ec73f74383df08cae39/packages/core/src/session/runner/to-llm-message.ts#L186-L245>
- `oc-projector`: <https://github.com/anomalyco/opencode/blob/b22c3fd34bb5b5bc3a510ec73f74383df08cae39/packages/core/src/session/projector.ts>
- `oc-recorder`: <https://github.com/anomalyco/opencode/blob/b22c3fd34bb5b5bc3a510ec73f74383df08cae39/packages/http-recorder/README.md>
- `gs-machine-step`: <https://github.com/aaif-goose/goose/blob/fa09753f35bfbfc42686c79b2f7e59268ceb9e56/crates/oi-kit-agent/src/machine.rs#L169-L224>
- `gs-machine-run`: <https://github.com/aaif-goose/goose/blob/fa09753f35bfbfc42686c79b2f7e59268ceb9e56/crates/oi-kit-agent/src/machine.rs#L248-L262>
- `gs-machine-final`: <https://github.com/aaif-goose/goose/blob/fa09753f35bfbfc42686c79b2f7e59268ceb9e56/crates/oi-kit-agent/src/machine.rs#L265-L295>
- `gs-interrupted`: <https://github.com/aaif-goose/goose/blob/fa09753f35bfbfc42686c79b2f7e59268ceb9e56/crates/oi-kit-agent/src/machine.rs#L83-L96>
- `gs-builder`: <https://github.com/aaif-goose/goose/blob/fa09753f35bfbfc42686c79b2f7e59268ceb9e56/crates/goose/src/agents/state_machine_builder.rs#L136-L255>
- `gs-batch`: <https://github.com/aaif-goose/goose/blob/fa09753f35bfbfc42686c79b2f7e59268ceb9e56/crates/oi-kit-agent/src/mcp/batch.rs#L39-L45>
- `gs-steer`: <https://github.com/aaif-goose/goose/blob/fa09753f35bfbfc42686c79b2f7e59268ceb9e56/crates/oi-kit-agent/src/steer.rs#L1>
- `gs-maxturns`: <https://github.com/aaif-goose/goose/blob/fa09753f35bfbfc42686c79b2f7e59268ceb9e56/crates/oi-kit-agent/src/max_turns.rs#L14-L16>
- `gs-maxturns-default`: <https://github.com/aaif-goose/goose/blob/fa09753f35bfbfc42686c79b2f7e59268ceb9e56/crates/goose/src/config/base.rs#L1373-L1375>
- `gs-threshold`: <https://github.com/aaif-goose/goose/blob/fa09753f35bfbfc42686c79b2f7e59268ceb9e56/crates/oi-kit-context-management/src/lib.rs#L34>
- `gs-ctx`: <https://github.com/aaif-goose/goose/blob/fa09753f35bfbfc42686c79b2f7e59268ceb9e56/crates/goose/src/context_mgmt/mod.rs#L25-L58>
- `gs-compaction`: <https://github.com/aaif-goose/goose/blob/fa09753f35bfbfc42686c79b2f7e59268ceb9e56/crates/oi-kit-agent/src/compaction/mod.rs#L110-L128>
- `gs-retry`: <https://github.com/aaif-goose/goose/blob/fa09753f35bfbfc42686c79b2f7e59268ceb9e56/crates/oi-kit-provider-types/src/retry.rs#L14-L17>
- `gs-mode`: <https://github.com/aaif-goose/goose/blob/fa09753f35bfbfc42686c79b2f7e59268ceb9e56/crates/oi-kit-provider-types/src/goose_mode.rs#L22-L40>
- `gs-inspection`: <https://github.com/aaif-goose/goose/blob/fa09753f35bfbfc42686c79b2f7e59268ceb9e56/crates/goose/src/tool_inspection.rs#L32-L60>
- `gs-hooks`: <https://github.com/aaif-goose/goose/blob/fa09753f35bfbfc42686c79b2f7e59268ceb9e56/crates/goose/src/hooks/mod.rs#L1-L68>
- `gs-summon-nest`: <https://github.com/aaif-goose/goose/blob/fa09753f35bfbfc42686c79b2f7e59268ceb9e56/crates/goose/src/agents/platform_extensions/summon.rs#L875-L877>
- `gs-summon-tool`: <https://github.com/aaif-goose/goose/blob/fa09753f35bfbfc42686c79b2f7e59268ceb9e56/crates/goose/src/agents/platform_extensions/summon.rs#L476-L530>
- `gs-large`: <https://github.com/aaif-goose/goose/blob/fa09753f35bfbfc42686c79b2f7e59268ceb9e56/crates/goose/src/agents/large_response_handler.rs#L5>
- `gs-testprovider`: <https://github.com/aaif-goose/goose/blob/fa09753f35bfbfc42686c79b2f7e59268ceb9e56/crates/goose/src/providers/testprovider.rs#L40-L75>
- `gs-sm-tests`: <https://github.com/aaif-goose/goose/blob/fa09753f35bfbfc42686c79b2f7e59268ceb9e56/crates/goose/src/agents/state_machine/tests/dummy_api.rs>
- `gs-session-sqlite`: <https://github.com/aaif-goose/goose/blob/fa09753f35bfbfc42686c79b2f7e59268ceb9e56/crates/goose/src/session/session_manager.rs>
- `cc-loop`: <https://code.claude.com/docs/en/agent-sdk/agent-loop>
- `cc-how`: <https://code.claude.com/docs/en/how-claude-code-works>
- `cc-queue`: <https://code.claude.com/docs/en/interactive-mode#queue-messages-while-claude-works>
- `cc-hooks`: <https://code.claude.com/docs/en/hooks>
- `cc-sub`: <https://code.claude.com/docs/en/sub-agents>
- `cc-sessions`: <https://code.claude.com/docs/en/agent-sdk/sessions>
- `cc-streaming`: <https://code.claude.com/docs/en/agent-sdk/streaming-vs-single-mode>
- `cc-perm`: <https://code.claude.com/docs/en/agent-sdk/permissions>
- `cc-autocompact`: <https://code.claude.com/docs/en/model-config#set-the-auto-compact-window>
- `cc-npm`: <https://www.npmjs.com/package/@anthropic-ai/claude-code>
- `an-context-eng`: <https://www.anthropic.com/engineering/effective-context-engineering-for-ai-agents>
- `an-tools`: <https://www.anthropic.com/engineering/writing-tools-for-agents>
- `an-sdk`: <https://www.anthropic.com/engineering/building-agents-with-the-claude-agent-sdk>
- `an-auto`: <https://www.anthropic.com/engineering/claude-code-auto-mode>
- `an-context-editing`: <https://platform.claude.com/docs/en/build-with-claude/context-editing>
- `an-thinking`: <https://platform.claude.com/docs/en/build-with-claude/extended-thinking>
- `oa-unroll`: <https://openai.com/index/unrolling-the-codex-agent-loop/>
- `ds-thinking`: <https://api-docs.deepseek.com/guides/thinking_mode>
- `chroma-rot`: <https://www.trychroma.com/research/context-rot>
- `arxiv-dive`: <https://arxiv.org/abs/2604.14228>

<!-- 链接定义（commit 固定）。Pi = earendil-works/pi @ 2ce148a；Codex = openai/codex @ 7abbad4；OpenCode = anomalyco/opencode @ b22c3fd；Goose = aaif-goose/goose @ fa09753 -->

[pi-loop]: https://github.com/earendil-works/pi/blob/2ce148a3dd3a4756b214eb6524e2e8c3d7c600f2/packages/agent/src/agent-loop.ts#L172-L330
[pi-steer-poll]: https://github.com/earendil-works/pi/blob/2ce148a3dd3a4756b214eb6524e2e8c3d7c600f2/packages/agent/src/agent-loop.ts#L184-L226
[pi-followup]: https://github.com/earendil-works/pi/blob/2ce148a3dd3a4756b214eb6524e2e8c3d7c600f2/packages/agent/src/agent-loop.ts#L310-L326
[pi-length]: https://github.com/earendil-works/pi/blob/2ce148a3dd3a4756b214eb6524e2e8c3d7c600f2/packages/agent/src/agent-loop.ts#L272-L281
[pi-exec-mode]: https://github.com/earendil-works/pi/blob/2ce148a3dd3a4756b214eb6524e2e8c3d7c600f2/packages/agent/src/agent-loop.ts#L518-L533
[pi-parallel]: https://github.com/earendil-works/pi/blob/2ce148a3dd3a4756b214eb6524e2e8c3d7c600f2/packages/agent/src/agent-loop.ts#L592-L660
[pi-terminate]: https://github.com/earendil-works/pi/blob/2ce148a3dd3a4756b214eb6524e2e8c3d7c600f2/packages/agent/src/agent-loop.ts#L690-L692
[pi-before]: https://github.com/earendil-works/pi/blob/2ce148a3dd3a4756b214eb6524e2e8c3d7c600f2/packages/agent/src/agent-loop.ts#L708-L780
[pi-after]: https://github.com/earendil-works/pi/blob/2ce148a3dd3a4756b214eb6524e2e8c3d7c600f2/packages/agent/src/agent-loop.ts#L862-L912
[pi-stream]: https://github.com/earendil-works/pi/blob/2ce148a3dd3a4756b214eb6524e2e8c3d7c600f2/packages/agent/src/agent-loop.ts#L390-L478
[pi-agent-defaults]: https://github.com/earendil-works/pi/blob/2ce148a3dd3a4756b214eb6524e2e8c3d7c600f2/packages/agent/src/agent.ts#L250-L262
[pi-queuemode]: https://github.com/earendil-works/pi/blob/2ce148a3dd3a4756b214eb6524e2e8c3d7c600f2/packages/agent/src/types.ts#L48-L55
[pi-transform]: https://github.com/earendil-works/pi/blob/2ce148a3dd3a4756b214eb6524e2e8c3d7c600f2/packages/ai/src/api/transform-messages.ts#L120-L138
[pi-overflow]: https://github.com/earendil-works/pi/blob/2ce148a3dd3a4756b214eb6524e2e8c3d7c600f2/packages/ai/src/utils/overflow.ts#L1-L30
[pi-overflow-silent]: https://github.com/earendil-works/pi/blob/2ce148a3dd3a4756b214eb6524e2e8c3d7c600f2/packages/ai/src/utils/overflow.ts#L147-L168
[pi-shouldcompact]: https://github.com/earendil-works/pi/blob/2ce148a3dd3a4756b214eb6524e2e8c3d7c600f2/packages/coding-agent/src/core/compaction/compaction.ts#L267-L270
[pi-settings]: https://github.com/earendil-works/pi/blob/2ce148a3dd3a4756b214eb6524e2e8c3d7c600f2/packages/coding-agent/src/core/settings-defaults.ts#L8-L26
[pi-retrydelay]: https://github.com/earendil-works/pi/blob/2ce148a3dd3a4756b214eb6524e2e8c3d7c600f2/packages/ai/src/utils/retry.ts#L198-L202
[pi-session-events]: https://github.com/earendil-works/pi/blob/2ce148a3dd3a4756b214eb6524e2e8c3d7c600f2/packages/coding-agent/src/core/agent-session.ts#L215-L250
[pi-session-tree]: https://github.com/earendil-works/pi/blob/2ce148a3dd3a4756b214eb6524e2e8c3d7c600f2/packages/coding-agent/src/core/session-manager.ts#L41-L100
[pi-truncate]: https://github.com/earendil-works/pi/blob/2ce148a3dd3a4756b214eb6524e2e8c3d7c600f2/packages/coding-agent/src/core/tools/truncate.ts#L11-L12
[pi-ext-events]: https://github.com/earendil-works/pi/blob/2ce148a3dd3a4756b214eb6524e2e8c3d7c600f2/packages/coding-agent/src/core/extensions/types.ts#L1647-L1716
[pi-readme-perm]: https://github.com/earendil-works/pi/blob/2ce148a3dd3a4756b214eb6524e2e8c3d7c600f2/README.md#L88-L90
[pi-readme-nosub]: https://github.com/earendil-works/pi/blob/2ce148a3dd3a4756b214eb6524e2e8c3d7c600f2/README.md#L19
[pi-faux]: https://github.com/earendil-works/pi/blob/2ce148a3dd3a4756b214eb6524e2e8c3d7c600f2/packages/ai/src/providers/faux.ts#L25-L27
[pi-tests]: https://github.com/earendil-works/pi/blob/2ce148a3dd3a4756b214eb6524e2e8c3d7c600f2/packages/agent/test/agent-loop.test.ts
[pi-ext-subagent]: https://github.com/earendil-works/pi/blob/2ce148a3dd3a4756b214eb6524e2e8c3d7c600f2/packages/coding-agent/docs/extensions.md#L1703-L1710
[cx-run-turn]: https://github.com/openai/codex/blob/7abbad450424bcafeb70af1a0f4664dda42b90c6/codex-rs/core/src/session/turn.rs#L228-L317
[cx-follow]: https://github.com/openai/codex/blob/7abbad450424bcafeb70af1a0f4664dda42b90c6/codex-rs/core/src/session/turn.rs#L682-L870
[cx-sampling]: https://github.com/openai/codex/blob/7abbad450424bcafeb70af1a0f4664dda42b90c6/codex-rs/core/src/session/turn.rs#L2140-L2340
[cx-overflow]: https://github.com/openai/codex/blob/7abbad450424bcafeb70af1a0f4664dda42b90c6/codex-rs/core/src/session/turn.rs#L2288-L2292
[cx-inflight]: https://github.com/openai/codex/blob/7abbad450424bcafeb70af1a0f4664dda42b90c6/codex-rs/core/src/session/turn.rs#L3290-L3300
[cx-drain]: https://github.com/openai/codex/blob/7abbad450424bcafeb70af1a0f4664dda42b90c6/codex-rs/core/src/session/turn.rs#L3131-L3158
[cx-autocompact-fn]: https://github.com/openai/codex/blob/7abbad450424bcafeb70af1a0f4664dda42b90c6/codex-rs/core/src/session/turn.rs#L1910
[cx-item-done]: https://github.com/openai/codex/blob/7abbad450424bcafeb70af1a0f4664dda42b90c6/codex-rs/core/src/stream_events_utils.rs#L420-L430
[cx-parallel]: https://github.com/openai/codex/blob/7abbad450424bcafeb70af1a0f4664dda42b90c6/codex-rs/core/src/tools/parallel.rs#L223-L400
[cx-orchestrator]: https://github.com/openai/codex/blob/7abbad450424bcafeb70af1a0f4664dda42b90c6/codex-rs/core/src/tools/orchestrator.rs#L1-L4
[cx-guardian]: https://github.com/openai/codex/blob/7abbad450424bcafeb70af1a0f4664dda42b90c6/codex-rs/core/src/guardian/mod.rs#L1-L3
[cx-ask]: https://github.com/openai/codex/blob/7abbad450424bcafeb70af1a0f4664dda42b90c6/codex-rs/protocol/src/protocol.rs#L1186-L1209
[cx-hooks]: https://github.com/openai/codex/blob/7abbad450424bcafeb70af1a0f4664dda42b90c6/codex-rs/hooks/src/schema.rs#L103-L126
[cx-retries]: https://github.com/openai/codex/blob/7abbad450424bcafeb70af1a0f4664dda42b90c6/codex-rs/model-provider-info/src/lib.rs#L75-L82
[cx-backoff]: https://github.com/openai/codex/blob/7abbad450424bcafeb70af1a0f4664dda42b90c6/codex-rs/async-utils/src/backoff.rs#L1-L18
[cx-autocompact]: https://github.com/openai/codex/blob/7abbad450424bcafeb70af1a0f4664dda42b90c6/codex-rs/protocol/src/openai_models.rs#L584-L595
[cx-trunc]: https://github.com/openai/codex/blob/7abbad450424bcafeb70af1a0f4664dda42b90c6/codex-rs/protocol/src/openai_models.rs#L1255
[cx-compact]: https://github.com/openai/codex/blob/7abbad450424bcafeb70af1a0f4664dda42b90c6/codex-rs/core/src/compact.rs#L356-L372
[cx-compact-keep]: https://github.com/openai/codex/blob/7abbad450424bcafeb70af1a0f4664dda42b90c6/codex-rs/core/src/compact.rs#L70
[cx-depth]: https://github.com/openai/codex/blob/7abbad450424bcafeb70af1a0f4664dda42b90c6/codex-rs/core/src/config/mod.rs#L295
[cx-appserver]: https://github.com/openai/codex/blob/7abbad450424bcafeb70af1a0f4664dda42b90c6/codex-rs/app-server-protocol/src/protocol/common.rs#L1145-L1168
[cx-notif]: https://github.com/openai/codex/blob/7abbad450424bcafeb70af1a0f4664dda42b90c6/codex-rs/app-server-protocol/src/protocol/common.rs#L2137-L2151
[cx-encrypted]: https://github.com/openai/codex/blob/7abbad450424bcafeb70af1a0f4664dda42b90c6/codex-rs/core/src/client.rs#L1343-L1346
[cx-state]: https://github.com/openai/codex/blob/7abbad450424bcafeb70af1a0f4664dda42b90c6/codex-rs/state/Cargo.toml#L16-L22
[cx-rollout]: https://github.com/openai/codex/blob/7abbad450424bcafeb70af1a0f4664dda42b90c6/codex-rs/rollout/src/compression.rs#L1396
[cx-tests]: https://github.com/openai/codex/blob/7abbad450424bcafeb70af1a0f4664dda42b90c6/codex-rs/core/tests/common/responses.rs#L799
[cx-tests-seq]: https://github.com/openai/codex/blob/7abbad450424bcafeb70af1a0f4664dda42b90c6/codex-rs/core/tests/common/responses.rs#L1570
[cx-exec-timeout]: https://github.com/openai/codex/blob/7abbad450424bcafeb70af1a0f4664dda42b90c6/codex-rs/core/src/exec.rs#L67
[oc-runner]: https://github.com/anomalyco/opencode/blob/b22c3fd34bb5b5bc3a510ec73f74383df08cae39/packages/core/src/session/runner/index.ts#L17-L63
[oc-step-tools]: https://github.com/anomalyco/opencode/blob/b22c3fd34bb5b5bc3a510ec73f74383df08cae39/packages/core/src/session/runner/step.ts#L144-L178
[oc-step-overflow]: https://github.com/anomalyco/opencode/blob/b22c3fd34bb5b5bc3a510ec73f74383df08cae39/packages/core/src/session/runner/step.ts#L240-L252
[oc-step-interrupt]: https://github.com/anomalyco/opencode/blob/b22c3fd34bb5b5bc3a510ec73f74383df08cae39/packages/core/src/session/runner/step.ts#L113-L128
[oc-maxsteps]: https://github.com/anomalyco/opencode/blob/b22c3fd34bb5b5bc3a510ec73f74383df08cae39/packages/core/src/session/runner/max-steps.ts
[oc-maxsteps-use]: https://github.com/anomalyco/opencode/blob/b22c3fd34bb5b5bc3a510ec73f74383df08cae39/packages/core/src/session/runner/llm.ts#L298-L316
[oc-retry]: https://github.com/anomalyco/opencode/blob/b22c3fd34bb5b5bc3a510ec73f74383df08cae39/packages/core/src/model-retry.ts#L11-L70
[oc-runner-retry]: https://github.com/anomalyco/opencode/blob/b22c3fd34bb5b5bc3a510ec73f74383df08cae39/packages/core/src/session/runner/retry.ts
[oc-compaction-settings]: https://github.com/anomalyco/opencode/blob/b22c3fd34bb5b5bc3a510ec73f74383df08cae39/packages/core/src/session/compaction.ts#L44-L66
[oc-compaction-keep]: https://github.com/anomalyco/opencode/blob/b22c3fd34bb5b5bc3a510ec73f74383df08cae39/packages/core/src/session/compaction.ts#L278
[oc-ceiling]: https://github.com/anomalyco/opencode/blob/b22c3fd34bb5b5bc3a510ec73f74383df08cae39/packages/core/src/session/compaction.ts#L1217-L1230
[oc-inbox]: https://github.com/anomalyco/opencode/blob/b22c3fd34bb5b5bc3a510ec73f74383df08cae39/packages/core/src/session/inbox.ts#L60-L80
[oc-inbox-plan]: https://github.com/anomalyco/opencode/blob/b22c3fd34bb5b5bc3a510ec73f74383df08cae39/packages/core/src/session/inbox.ts#L515-L530
[oc-depth]: https://github.com/anomalyco/opencode/blob/b22c3fd34bb5b5bc3a510ec73f74383df08cae39/packages/core/src/session/subagent-depth.ts
[oc-tool-output]: https://github.com/anomalyco/opencode/blob/b22c3fd34bb5b5bc3a510ec73f74383df08cae39/packages/core/src/tool-output.ts#L13-L16
[oc-perm-hook]: https://github.com/anomalyco/opencode/blob/b22c3fd34bb5b5bc3a510ec73f74383df08cae39/packages/plugin/src/effect/permission.ts#L21-L33
[oc-tool-hooks]: https://github.com/anomalyco/opencode/blob/b22c3fd34bb5b5bc3a510ec73f74383df08cae39/packages/plugin/src/effect/tool.ts#L25-L45
[oc-session-hooks]: https://github.com/anomalyco/opencode/blob/b22c3fd34bb5b5bc3a510ec73f74383df08cae39/packages/plugin/src/effect/session.ts#L209-L224
[oc-reasoning]: https://github.com/anomalyco/opencode/blob/b22c3fd34bb5b5bc3a510ec73f74383df08cae39/packages/core/src/session/runner/to-llm-message.ts#L186-L245
[oc-projector]: https://github.com/anomalyco/opencode/blob/b22c3fd34bb5b5bc3a510ec73f74383df08cae39/packages/core/src/session/projector.ts
[oc-recorder]: https://github.com/anomalyco/opencode/blob/b22c3fd34bb5b5bc3a510ec73f74383df08cae39/packages/http-recorder/README.md
[gs-machine-step]: https://github.com/aaif-goose/goose/blob/fa09753f35bfbfc42686c79b2f7e59268ceb9e56/crates/oi-kit-agent/src/machine.rs#L169-L224
[gs-machine-run]: https://github.com/aaif-goose/goose/blob/fa09753f35bfbfc42686c79b2f7e59268ceb9e56/crates/oi-kit-agent/src/machine.rs#L248-L262
[gs-machine-final]: https://github.com/aaif-goose/goose/blob/fa09753f35bfbfc42686c79b2f7e59268ceb9e56/crates/oi-kit-agent/src/machine.rs#L265-L295
[gs-interrupted]: https://github.com/aaif-goose/goose/blob/fa09753f35bfbfc42686c79b2f7e59268ceb9e56/crates/oi-kit-agent/src/machine.rs#L83-L96
[gs-builder]: https://github.com/aaif-goose/goose/blob/fa09753f35bfbfc42686c79b2f7e59268ceb9e56/crates/goose/src/agents/state_machine_builder.rs#L136-L255
[gs-batch]: https://github.com/aaif-goose/goose/blob/fa09753f35bfbfc42686c79b2f7e59268ceb9e56/crates/oi-kit-agent/src/mcp/batch.rs#L39-L45
[gs-steer]: https://github.com/aaif-goose/goose/blob/fa09753f35bfbfc42686c79b2f7e59268ceb9e56/crates/oi-kit-agent/src/steer.rs#L1
[gs-maxturns]: https://github.com/aaif-goose/goose/blob/fa09753f35bfbfc42686c79b2f7e59268ceb9e56/crates/oi-kit-agent/src/max_turns.rs#L14-L16
[gs-maxturns-default]: https://github.com/aaif-goose/goose/blob/fa09753f35bfbfc42686c79b2f7e59268ceb9e56/crates/goose/src/config/base.rs#L1373-L1375
[gs-threshold]: https://github.com/aaif-goose/goose/blob/fa09753f35bfbfc42686c79b2f7e59268ceb9e56/crates/oi-kit-context-management/src/lib.rs#L34
[gs-ctx]: https://github.com/aaif-goose/goose/blob/fa09753f35bfbfc42686c79b2f7e59268ceb9e56/crates/goose/src/context_mgmt/mod.rs#L25-L58
[gs-compaction]: https://github.com/aaif-goose/goose/blob/fa09753f35bfbfc42686c79b2f7e59268ceb9e56/crates/oi-kit-agent/src/compaction/mod.rs#L110-L128
[gs-retry]: https://github.com/aaif-goose/goose/blob/fa09753f35bfbfc42686c79b2f7e59268ceb9e56/crates/oi-kit-provider-types/src/retry.rs#L14-L17
[gs-mode]: https://github.com/aaif-goose/goose/blob/fa09753f35bfbfc42686c79b2f7e59268ceb9e56/crates/oi-kit-provider-types/src/goose_mode.rs#L22-L40
[gs-inspection]: https://github.com/aaif-goose/goose/blob/fa09753f35bfbfc42686c79b2f7e59268ceb9e56/crates/goose/src/tool_inspection.rs#L32-L60
[gs-hooks]: https://github.com/aaif-goose/goose/blob/fa09753f35bfbfc42686c79b2f7e59268ceb9e56/crates/goose/src/hooks/mod.rs#L1-L68
[gs-summon-nest]: https://github.com/aaif-goose/goose/blob/fa09753f35bfbfc42686c79b2f7e59268ceb9e56/crates/goose/src/agents/platform_extensions/summon.rs#L875-L877
[gs-summon-tool]: https://github.com/aaif-goose/goose/blob/fa09753f35bfbfc42686c79b2f7e59268ceb9e56/crates/goose/src/agents/platform_extensions/summon.rs#L476-L530
[gs-large]: https://github.com/aaif-goose/goose/blob/fa09753f35bfbfc42686c79b2f7e59268ceb9e56/crates/goose/src/agents/large_response_handler.rs#L5
[gs-testprovider]: https://github.com/aaif-goose/goose/blob/fa09753f35bfbfc42686c79b2f7e59268ceb9e56/crates/goose/src/providers/testprovider.rs#L40-L75
[gs-sm-tests]: https://github.com/aaif-goose/goose/blob/fa09753f35bfbfc42686c79b2f7e59268ceb9e56/crates/goose/src/agents/state_machine/tests/dummy_api.rs
[gs-session-sqlite]: https://github.com/aaif-goose/goose/blob/fa09753f35bfbfc42686c79b2f7e59268ceb9e56/crates/goose/src/session/session_manager.rs
[cc-loop]: https://code.claude.com/docs/en/agent-sdk/agent-loop
[cc-how]: https://code.claude.com/docs/en/how-claude-code-works
[cc-queue]: https://code.claude.com/docs/en/interactive-mode#queue-messages-while-claude-works
[cc-hooks]: https://code.claude.com/docs/en/hooks
[cc-sub]: https://code.claude.com/docs/en/sub-agents
[cc-sessions]: https://code.claude.com/docs/en/agent-sdk/sessions
[cc-streaming]: https://code.claude.com/docs/en/agent-sdk/streaming-vs-single-mode
[cc-perm]: https://code.claude.com/docs/en/agent-sdk/permissions
[cc-autocompact]: https://code.claude.com/docs/en/model-config#set-the-auto-compact-window
[cc-npm]: https://www.npmjs.com/package/@anthropic-ai/claude-code
[an-context-eng]: https://www.anthropic.com/engineering/effective-context-engineering-for-ai-agents
[an-tools]: https://www.anthropic.com/engineering/writing-tools-for-agents
[an-sdk]: https://www.anthropic.com/engineering/building-agents-with-the-claude-agent-sdk
[an-auto]: https://www.anthropic.com/engineering/claude-code-auto-mode
[an-context-editing]: https://platform.claude.com/docs/en/build-with-claude/context-editing
[an-thinking]: https://platform.claude.com/docs/en/build-with-claude/extended-thinking
[oa-unroll]: https://openai.com/index/unrolling-the-codex-agent-loop/
[ds-thinking]: https://api-docs.deepseek.com/guides/thinking_mode
[chroma-rot]: https://www.trychroma.com/research/context-rot
[arxiv-dive]: https://arxiv.org/abs/2604.14228
