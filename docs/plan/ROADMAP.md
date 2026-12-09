# Kith 开发路线图

> 状态：进行中（M0、M1、M2 已完成）。日期：2026-12-08（Asia/Singapore）。基于 `main` @ `4ecd597`（含 `K-050` 收口）。
> 配套文件：任务清单 [`TASKS.md`](TASKS.md)、进度日志 [`PROGRESS.md`](PROGRESS.md)、接手指南 [`../../AGENTS.md`](../../AGENTS.md)。

## 1. 怎么读这份文档

- **已决定**：Johnny 明确拍板过的事项，来源写在后面（文档章节或日期）。
- **建议**：文档里写了推荐，但没有找到 Johnny 明确确认的记录，标「待定」。接手的人不要自行当作已决定。
- 不估工期。`docs/architecture.md` §15 里原来的周数是初稿估计，这里不沿用，待 Johnny 定优先级后再排。

### 1.1 编号对照（避免混淆）

| 编号   | 出处                                       | 内容                                                                                                       |
| ------ | ------------------------------------------ | ---------------------------------------------------------------------------------------------------------- |
| L1–L11 | 本路线图、`docs/research/agent-loop.md` §6 | 主循环的 11 个决策点，Johnny 于 2026-12-07 全部采纳推荐方案（原编号 D1–D11，已在 `K-036` 统一改为 L1–L11） |
| D1–D10 | `docs/data-model.md` §9                    | 数据模型的决定                                                                                             |
| Q1–Q17 | `docs/architecture.md` §16                 | 架构开放问题                                                                                               |
| K-nnn  | `TASKS.md`                                 | 任务编号                                                                                                   |

> `docs/research/agent-loop.md` §6 已通过 `K-036` 改为 L1–L11（保留与旧编号 D1–D11 的对照说明）。

### 1.2 与 `docs/architecture.md` §15 里程碑的对应

原来的 M0–M3 太粗，也没有把主循环加固单独列出来。这里拆成 M0–M5（拆分方式是建议，待定）：

| 本路线图              | 对应 architecture §15                              |
| --------------------- | -------------------------------------------------- |
| M0 基础（已完成）     | M0 的一部分（骨架、provider、数据模型）            |
| M1 Agent 核心         | M0 的工具、`SessionStore`，加上主循环调研的 L1–L11 |
| M2 服务与 CLI 端到端  | M0 的 `kithd`、CLI、验收                           |
| M3 可日用的单机版     | M1                                                 |
| M4 多端、多用户、插件 | M2                                                 |
| M5 加固与扩展         | M3                                                 |

## 2. 已决定事项汇总

### 2.1 产品与架构（`docs/architecture.md`、`docs/data-model.md`）

- 纯 Rust + GPUI Kit；`kithd` + `kith`；桌面端和 Web(WASM)；core 自己写，不用 ACP。
- 传输：HTTP/JSON（命令）+ SSE（事件），WebSocket 需要时再加（Q4 已决定，2026-12-08）。
- 数据模型 Workspace → User → Profile；三层记忆；personal 默认，只开放 `personal → household` 升级，`household → team` 以后单独做。
- 首批 provider：Anthropic + OpenAI-compatible + DeepSeek（Q2 已决定）。OpenAI-compatible 与 DeepSeek 已实现，Anthropic 未实现。
- i18n：首批 zh-CN + en，Fluent（`kith-i18n`），桌面端 gpui-kit 组件字符串另挂 rust-i18n（Q17 已决定）。桌面界面文案已接入，默认 zh-CN，`KITH_LOCALE=en` 切英文。
- 项目名 Kith（2026-12-07，Johnny 接受已知的重名情况）。
- GPUI（Q3，2026-12-08）：做 `K-051` spike。`gpui-kit` 已从 `=0.12.0` 升到 `=0.13.0` 并精确锁定。界面抽到 `kith-ui`，桌面和浏览器共用同一份（`K-052`）。
- 记忆写入（Q10，2026-12-08）：默认 `pending_review`。profile 可以单独开自动采纳；Workspace 层始终要人确认。
- 项目指令文件（Q12，2026-12-08）：不引入 `KITH.md`。只读 `AGENTS.md` 和 `CLAUDE.md`。
- 桌面端平台（2026-12-08）：M3 覆盖 macOS、Linux 和 Windows。
- 编码模式终端（`K-061`，2026-12-09）：采用完整交互式 PTY 方案——`kithd` 用 `portable-pty` + WebSocket（按 Q4 在需要时引入），`kith-ui` 用 `libghostty-vt` 做 VT 仿真（外包薄 trait 以解耦底层库）并用 GPUI 渲染；用户交互终端与 Agent 的 `bash` 工具分离（`bash` 另补 `ItemDelta::ToolOutput` 实时输出）。无下游任务依赖，往后放，不阻塞 M3 收口。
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

## 3. 当前代码状态（M2 完成）

| 方面                      | 状态                                                                                                                                                                                                                                                                                                                                                                                            |
| ------------------------- | ----------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| 主循环 `kith_core::agent` | M1（L1–L11）已全部实现并通过离线测试与 DeepSeek 实测：固定顺序 `between_steps()`、只读 R0 工具与 `task` 并发（上限 4）、拒绝语义（`StopReason::Denied`）、item 生命周期事件、steering/follow-up 队列、hooks（含 `PreToolUse` 参数改写与重评估、`Stop`、`PostToolBatch`）、两层重试、200 步与 token/费用/墙钟上限及无工具总结、真实 usage 与 mid-turn 压缩、thinking 按 `(provider, model)` 回放 |
| Provider                  | OpenAI-compatible、DeepSeek（含真实抓取的 SSE 样本）、Anthropic Messages（含流式、工具调用与 `thinking` 签名 / `redacted_thinking` 回放）已实现；`ProvidersConfig`/`ProviderRegistry` 支持 `$KITH_HOME/providers.toml` 或环境变量自动发现；`FakeProvider`、`CassetteProvider` 与 `eval_deepseek` 基线可用                                                                                       |
| 工具                      | read / write / edit / glob / grep / bash 全部可用；支持 `.gitignore`、read-before-write 校验与超长输出落临时文件                                                                                                                                                                                                                                                                                |
| 存储                      | 数据模型、SQLite `SessionStore`（专用写线程 `StoreHandle`、逐条工具落盘、未配对修复、`list_sessions`、`ensure_personal_principal`）、事件序号与 `session_events`、`session_queue`、`StoreToolAudit` 均已实现并有集成测试                                                                                                                                                                        |
| `kithd`                   | 完整 HTTP/JSON + SSE 服务：`SessionManager`、`EventHub`、`SessionApprover`、`/v1/sessions`（列表/创建/快照/消息/SSE 断线续传/审批/中断/steer）、loopback 守卫、`~/.kith/token`（0600）与 `Host`/`Origin`/`Content-Type` 安全中间件、PID 文件与 `SIGTERM` 优雅退出、重启对账与恢复                                                                                                               |
| `kith-client`             | 共享 `SseDecoder`（wasm 可编）+ 原生 `HttpSseTransport`（`native` feature，实现 `Transport`）                                                                                                                                                                                                                                                                                                   |
| `kith` CLI                | `kith run`（流式输出、中英文终端审批、退出码、`Ctrl+C` 中断）与 `kith daemon start/stop/status` 已实现并通过离线 CI 与 DeepSeek 真机端到端验收；`chat` 与 `plugin` 留待 M3                                                                                                                                                                                                                      |
| 桌面端                    | 连本地 kithd：真实会话、流式聊天、断线后用快照再续订。文案走 Fluent。支持审批弹窗和可展开的工具调用                                                                                                                                                                                                                                                                                             |
| Web 端                    | 没有。WASM 已验证 `kith-protocol`、`kith-client`、`kith-i18n` 可编译                                                                                                                                                                                                                                                                                                                            |
| 插件                      | `kith-plugin-api` 有契约，主循环已接入 hooks；运行时与具体插件在 M3/M4 实现                                                                                                                                                                                                                                                                                                                     |
| CI                        | 本地 `just ci` 与 GitHub Actions（`.github/workflows/ci.yml`）已就绪                                                                                                                                                                                                                                                                                                                            |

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

### M3 可日用的单机版

- **目标**：Johnny 和家人可以在自己的电脑上日常使用。
- **范围**：
    - 桌面端：抽出 `kith-ui`、先做 GPUI 性能与输入法 spike（Q3）、接入 `kith-i18n`、连真实 kithd、审批弹窗、会话列表和 Markdown、设置页、命令面板；
    - 编码模式：文件树、diff、终端；
    - 工具与模式：bash 命令分析、`web_fetch` / `todo` / `ask_user`、Plan / AcceptEdits 模式；
    - 插件：记忆插件（三层，FTS5）、Process runtime 初版、`kith plugin *`；
    - 其他：`kith chat`、UDS、用户级服务托管（launchd / systemd --user / Windows）、项目指令文件（只读 `AGENTS.md`、`CLAUDE.md`，Q12 已决定）。
- **完成标准**：桌面端能连 kithd 完成一次带审批的对话，会话可恢复；记忆插件能记住并检索；中文和英文界面都不出现占位文案；`just ci` 通过。
- **任务**：`K-051`–`K-073`。
- **已确认**（2026-12-08）：做 GPUI spike；`gpui-kit` 已精确锁定 `=0.13.0`；界面抽到 `kith-ui`，桌面和浏览器共用；记忆默认待审；不引入 `KITH.md`；桌面端包含 Windows。

### M4 多端、多用户、插件

- **目标**：Web 端可用；一个家庭可以多人用；插件能热插拔，有文档和定时任务两个官方插件。
- **范围**：Web 客户端（GPUI WASM，先做浏览器里的 spike）、WASM 传输、静态托管、PWA（Q11 推荐允许少量静态 JS，待定）；登录、角色、household 升级、audit_log 界面、Restricted 地板规则；插件热插拔、文档插件、定时任务插件、MCP 适配器（Q1 推荐，待定）；Auto 模式（分类器用独立便宜模型，Q8 推荐，待定；R3 永不自动放行）、可选注入探针；subagent 返回检查与 `resume`、后台预先摘要、Gemini provider、待审记忆的确认界面。
- **完成标准**：浏览器里能完成一次对话；两个家庭成员各有 profile，互相读不到对方的会话和私有记忆；热替换插件不影响进行中的 turn；定时任务以 `dont_ask` 无头运行。
- **任务**：`K-074`–`K-093`、`K-117`–`K-119`。

### M5 加固与扩展

- **目标**：能放心开放更强的能力，并准备分发。
- **范围**：浏览器 / 桌面控制插件（R3 逐动作审批）、`Wasm` runtime、OS 沙箱（macOS / Linux / Windows）、沙箱就绪后向非 Admin 开放 shell（Q9）、Team（OIDC / passkey 评估、审计导出、每用户隔离）、`household → team` 升级、数据库加密评估（Q16）、打包签名与自动更新、几项评估（流式中途执行工具、subagent 嵌套、原生移动端）。
- **完成标准**：沙箱在三个平台各有可用实现并有测试；Team 模式下非 Admin 不能越权；能产出已签名的安装包。
- **任务**：`K-094`–`K-109`。

### 暂缓（不属于任何里程碑）

- **L12 死循环防护**：工具层（重复调用、同一错误反复出现）和思考层（thinking 阶段兜圈子：思考预算、流式重复检测、中止后降低思考力度重试）。Johnny 于 2026-12-07 说「先不管」，暂缓，不写进主循环决策。遇到真实问题时再拿出来。→ `K-110`、`K-111`（状态 `blocked`，原因是暂缓）

## 5. 待定事项与开放问题

### 5.1 需要 Johnny 拍板

| #   | 问题                                                          | 当前建议                                                                 |
| --- | ------------------------------------------------------------- | ------------------------------------------------------------------------ |
| 1   | M1 里批次 3 与「L8 压缩、L10 subagent、L11 thinking」谁先谁后 | 先批次 3（他定的大顺序里只列到 steering 和 hooks）；其余按需要提前，待定 |
| 2   | 里程碑拆成 M0–M5 的方式（第 1.2 节）                          | 按上面拆，待定                                                           |
| 3   | GitHub 上是否加 CI（Actions 跑 `just ci`）                    | 已确认添加（2026-12-08，`K-050`）                                        |
| 4   | DeepSeek API key                                              | 已就绪（本地 `env.development`，已 gitignore）；`K-034`、`K-035` 已完成  |
| 5   | 评测代码放哪里                                                | 已放在 `crates/kith-core/examples/eval_deepseek.rs`（`K-035`）           |
| 6   | 优先级：M2（先把 kithd + CLI 打通）和 M3 桌面端哪个先         | 建议先 M2，再 M3                                                         |

### 5.2 architecture §16 里仍是「推荐、未见确认」的问题

Q1（MCP 适配器）、Q6（一人多 workspace）、Q7（沙箱时间与 bypass）、Q8（Auto 分类器）、Q9（Team 执行隔离）、Q11（PWA 的 Service Worker）、Q13（许可证与可见性，骨架里写的 Apache-2.0）、Q16（数据库加密）。

已决定的是 Q2、Q3（2026-12-08：做 spike；`gpui-kit` 已精确锁定 `=0.13.0`；界面抽到 `kith-ui`，桌面和浏览器共用）、Q4（M2 仅 HTTP+SSE，WebSocket 按需再加）、Q5（M2 先 loopback TCP + token，M3 加 UDS）、Q10（2026-12-08：默认 `pending_review`，profile 可自动采纳，Workspace 层始终要审）、Q12（2026-12-08：不引入 `KITH.md`，只读 `AGENTS.md` 和 `CLAUDE.md`）、Q14（工具链与 workspace `rust-version` 统一固定 1.100.1）、Q15（2026-12-09：Web 端沿用单线程 stable）和 Q17。上面仍列出的问题按推荐排了任务，但标了待定，动手前需要 Johnny 确认。

### 5.3 data-model 里的未决项

D6（定时任务无头模式用 `dont_ask`）、D7（记忆 FTS 用 trigram）、D8（首个发布版前原地改 `0001_init.sql`）、D9（不支持一人多 workspace）当前按现有实现走，文档里标的是「未决」，需要时再确认。

## 6. 从仓库里收进来的 TODO

| 位置                                                 | 内容                                   | 任务                                      |
| ---------------------------------------------------- | -------------------------------------- | ----------------------------------------- |
| `docs/architecture.md` §4.1                          | 同一 step 内只读工具并发（骨架全串行） | `K-014`                                   |
| `docs/architecture.md` §6                            | 窗口未知时改为保守值（64k）            | `K-027`                                   |
| `crates/kith-tools/src/builtin/glob.rs`、`grep.rs`   | 实现 glob、grep                        | `K-030`、`K-031`                          |
| `crates/kith-tools/src/builtin/bash.rs`              | 命令解析成子命令分别评估；OS 沙箱      | `K-063`、`K-097`–`K-099`                  |
| `crates/kith-core/src/agent.rs`                      | 分类器连续拦截 / 拿不准 N 次后转人工   | `K-088`                                   |
| `docs/data-model.md` §8                              | Store 版审计适配器（需专用写线程）     | `K-018`                                   |
| `docs/architecture.md` §18.5                         | 界面、CLI、kithd 文案还没接 i18n       | `K-053`（桌面端）、`K-044`/`K-069`（CLI） |
| `crates/kith-core/tests/fixtures/deepseek/README.md` | 现有 SSE 样本是手写的，不是真实录制    | `K-034`                                   |
