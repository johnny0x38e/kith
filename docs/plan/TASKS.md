# Kith 任务清单

> 日期：2026-12-07（Asia/Singapore）。基于 `main` @ `b2f7028`（M1 完成）。里程碑和已决定事项见 [`ROADMAP.md`](ROADMAP.md)，日志见 [`PROGRESS.md`](PROGRESS.md)。

## 使用说明

- **状态**：`todo`（没人做）、`doing`（正在做，开始时改）、`done`（已合并，写提交号）、`blocked`（被外部条件卡住，写原因）。
- **依赖**：任务编号，依赖都 `done` 才能开始。
- **crates**：主要改动的 crate；`docs` 表示只改文档。
- 每个任务控制在一个 PR 的范围内；太大就拆成新编号。
- 做完在同一提交里：把状态改成 `done` 并写提交号，同时在 `PROGRESS.md` 顶部加一条。
- 编号只增不改，不复用。L*n* 指主循环决策点（见 `ROADMAP.md` §2.2）。
- 标「待定」的任务依赖尚未确认的决定，开始前先问 Johnny。

## M0 基础（已完成）— 13 个

| ID | 标题 | 状态 | 依赖 | crates | 验收标准 | 备注 |
|---|---|---|---|---|---|---|
| K-001 | Cargo workspace 骨架和架构文档 | done | - | 全部, docs | workspace 可编译；`docs/architecture.md` v0.1 | `4866444` |
| K-002 | 固定工具链并加 rustfmt 配置 | done | K-001 | - | `rust-toolchain.toml` 固定 1.100.1；`rustfmt.toml`；全仓库格式化 | `4eb7334` |
| K-003 | OpenAI-compatible provider 和 DeepSeek 适配 | done | K-001 | kith-core | SSE 解析、工具调用分片归并、`reasoning_content` 回放、缓存用量；样本测试通过 | `f271dda` |
| K-004 | 数据模型：schema、仓库层、`personal` 工作区 | done | K-001 | kith-protocol, kith-store | 迁移和仓库层有集成测试；`docs/data-model.md` | `7abf314`、`1d49819`、`e2da692` |
| K-005 | 工具调用审计 `ToolAudit`（内存实现） | done | K-004 | kith-core | 每次工具调用记录身份、决定、结果 | `e1dd2b3`；Store 版见 K-018 |
| K-006 | `kith-i18n` crate | done | K-001 | kith-i18n | en + zh-CN、回退链、模板和提示词本地化；wasm 可编 | `02a2fc9` |
| K-007 | 桌面端 UI 原型（假数据） | done | K-001 | kith-desktop | 侧栏、聊天、审批卡片、活动抽屉；`just check-desktop` 通过 | `7e81015` |
| K-008 | 项目改名 Hestor → Kith | done | - | 全部, docs | crate、命令、文档全部更名 | `9cad887` |
| K-009 | Justfile、Zed 任务、全仓库格式化 | done | K-002 | - | `just ci` 可用；`.zed/tasks.json` 调用 just | `c7b8762` |
| K-010 | 主循环调研文档 | done | - | docs | 五个项目对比和 D1–D11 决策点 | `80845a1` 先在本地，推送后为 `9a03268` |
| K-011 | 批次 1：两层重试（L6） | done | K-003 | kith-core | 最多 5 次、指数退避带抖动、`Retry-After`；用可控时钟测试 | `738a616`，PR #1 |
| K-012 | 批次 1：步数上限、预算、`MaxTokens` 修复（L7） | done | K-011 | kith-core, kith-protocol | 主会话 200 步；token / 费用预算；到上限无工具总结；`MaxTokens` 不再映射成 `MaxSteps` | `738a616`，PR #1 |
| K-013 | 批次 1：离线 `FakeProvider` | done | K-011 | kith-core | 脚本化响应与错误；覆盖重试和预算的测试 | `738a616`，PR #1 |

## M1 Agent 核心（已完成）— 23 个

### 批次 2：工具并发与持久化

| ID | 标题 | 状态 | 依赖 | crates | 验收标准 | 备注 |
|---|---|---|---|---|---|---|
| K-014 | 只读工具并发执行（L2） | done | K-012 | kith-core, kith-tools | `read_only` 且 R0 的工具并发，其他独占；审批串行按模型顺序；结果按模型顺序提交；取消时并发中的工具都被取消；`FakeProvider` 测试覆盖混合批次 | `f4e9a21`；同时解决 architecture §4.1 的并发 TODO；`task` 的并发在 K-028 |
| K-015 | `SessionStore` 的 SQLite 实现 | done | K-004 | kith-store, kith-core | `append` / `load_branch` 按 entries 树工作，尊重压缩；集成测试覆盖分叉和压缩 | `38fd018`；专用写线程 `StoreHandle` 实现 `SessionStore` |
| K-016 | 工具结果逐条落盘（L9） | done | K-014, K-015 | kith-core, kith-store | 每个工具完成就写一条 entry；发给模型时合并成一条 user 消息并按 tool_use 顺序排列；测试：中途 kill 后已完成的结果还在 | `739a7f1` |
| K-017 | 加载时补齐未配对的 tool_use，启动时标记中断的 turn（L9） | done | K-015 | kith-core, kith-store | 加载会话时 `repair_dangling_tool_uses()` 补 "interrupted" 结果；kithd 启动时把运行中的 turn 标成 `Interrupted`；历史对 provider 合法 | `4fa8d55` |
| K-018 | Store 版 `ToolAudit` | done | K-015 | kith-core, kith-store | 审计写入 `tool_calls` 表；`reconcile_abandoned_tool_calls` 在启动时调用；allow 与 deny 都记录 | `6e185c3`；来自 `docs/data-model.md` §8 |

### 批次 3：steering、hooks、事件

| ID | 标题 | 状态 | 依赖 | crates | 验收标准 | 备注 |
|---|---|---|---|---|---|---|
| K-019 | `between_steps()` 固定顺序（L1） | done | K-012 | kith-core | step 之间按固定顺序：取 steer → 预算和步数 → 压缩 → `PreStep` hooks；原有测试不变 | `d6b2629` |
| K-020 | 拒绝语义（L3） | done | K-012 | kith-protocol, kith-core | `Deny { reason: None }` 结束 turn 并发 `StopReason::Denied`；有理由的拒绝作为 tool_result 继续；规则 deny 与分类器 block 行为不变 | `dd2f9ff` |
| K-021 | item 生命周期事件（L5） | done | K-019 | kith-protocol, kith-core | 消息、工具调用、压缩、subagent 有 `item_id`；`ItemStarted` / `ItemDelta` / `ItemCompleted`；持久事件和瞬时事件分类 | `4548261`；所有事件消费者同步迁移 |
| K-022 | 拆分 `entries.seq` 与事件序号 | done | K-015, K-021 | kith-protocol, kith-store | 新增会话级事件序号，SSE `Last-Event-ID` 用它；delta 占序号但不落库；更新 architecture §2.2 和 §11.3 | `9c379b2`；`0001_init.sql` 新增 `session_events` 与 `sessions.last_event_seq` |
| K-023 | Steering 三种形态与队列落库（L4） | done | K-019, K-015 | kith-protocol, kith-core, kith-store | `Interrupt`、`Steer`（全部一次注入）、`SendMessage`（忙时排队，一条一个 turn）、「立即发送」；队列在 SQLite，重启不丢；被中断的 turn 里排队消息紧接着发 | `0b18aeb` |
| K-024 | hooks 接入主循环，新增 `Stop`、`PostToolBatch` | done | K-019 | kith-plugin-api, kith-core | `UserPromptSubmit` / `PreToolUse` / `PostToolUse` / `PreCompact` / `Stop` / `PostToolBatch` 都在循环里被调用；hook 只能收紧权限；`Stop` hook 可以阻止结束 | `bcebd3c`；同步接入 `PreStep` |
| K-025 | `PreToolUse` 改写参数（`updatedInput`） | done | K-024 | kith-plugin-api, kith-core | hook 改写参数后重新 `assess` 与 `evaluate`；deny 优先；hook 返回 allow 也不跳过 deny / ask；测试覆盖 | `993fd26` |

### 压缩、subagent、thinking

| ID | 标题 | 状态 | 依赖 | crates | 验收标准 | 备注 |
|---|---|---|---|---|---|---|
| K-026 | 压缩使用真实 usage，增加 mid-turn 检查（L8） | done | K-019 | kith-core | 用上一次响应的 `usage.input_tokens` 加新增消息估算；工具结果追加后再检查；usage 超过窗口时识别为静默溢出 | `75c289e` |
| K-027 | 压缩的窗口、上限与自身溢出处理（L8） | done | K-026 | kith-core, kith-protocol | 窗口未知按 64k；profile 可配 `compact_cap_tokens`（默认不设）；压缩请求溢出时从最旧条目开始删后重试 | `d1c6c73` |
| K-028 | Subagent 并发与结构化返回（L10） | done | K-014 | kith-core | 同一 step 的多个 `task` 并发，上限 4；返回最终文字、`child_session_id`、steps、tokens、`stop_reason`；子会话有 token 和墙钟预算；被截断时先拿总结；深度仍为 1 | `bb9b297`；`resume` 在 K-090 |
| K-029 | Thinking 记录来源，只回放给同一模型（L11） | done | K-003 | kith-protocol, kith-core | `Thinking` 增加 `origin { provider, model }` 与可选 `signature` / `encrypted`；换模型时丢弃；压缩摘要不含 thinking；DeepSeek 回放仍通过 | `15f1ba0`；为 K-046 打底 |

### 工具

| ID | 标题 | 状态 | 依赖 | crates | 验收标准 | 备注 |
|---|---|---|---|---|---|---|
| K-030 | 实现 `glob` 工具 | done | - | kith-tools | 遵守 `.gitignore`，按修改时间排序，输出有上限；单测覆盖 | `679f841`；使用 `ignore` + `globset` |
| K-031 | 实现 `grep` 工具 | done | - | kith-tools | 进程内正则搜索，支持 `path`、`glob`、大小写；输出有上限；单测覆盖 | `b5a0625`；使用 `regex` + `ignore` + `globset` |
| K-032 | read-before-write 校验与工具输出截断 | done | - | kith-tools, kith-core | 没读过的文件不能直接覆盖；bash 输出上限 30k 字符，read 默认 2000 行，超出落临时文件并给出路径 | `6ec3a0a`；来自 architecture §6 阶段 0 和 §15 M0 |

### 测试与文档

| ID | 标题 | 状态 | 依赖 | crates | 验收标准 | 备注 |
|---|---|---|---|---|---|---|
| K-033 | 录制 / 回放 provider 流量 | done | K-013 | kith-core | 环境变量打开录制，样本里过滤掉 key；CI 只回放；有一个样本测试 | `c7676de`；`KITH_RECORD_PROVIDER=1` 开启录制 |
| K-034 | 用真实录制替换手写的 DeepSeek SSE 样本 | done | K-033 | kith-core | `tests/fixtures/deepseek/` 里有真实抓取的流；测试全部通过 | `b128566`；替换 `thinking_text.sse`、`thinking_tool_calls.sse` 并新增 `length_stop.sse` |
| K-035 | 真实任务评测（eval）基线 | done | K-030, K-031, K-014 | kith-core | 一小组任务在 DeepSeek 上运行，输出成功率、步数、token；结果记进 `PROGRESS.md` | `b2f7028`；`kith-core/examples/eval_deepseek.rs`，5/5（100%）通过 |
| K-036 | 文档同步：L 编号与 architecture | done | - | docs | 调研文档的 D1–D11 改成 L1–L11（保留对照说明）；architecture §4.1 改成两层重试、200 步、并发；§17 加一行指向调研文档；§15 指向 `ROADMAP.md` | `2b3bb46`；纯文档 |

## M2 服务与 CLI 端到端 — 14 个

| ID | 标题 | 状态 | 依赖 | crates | 验收标准 | 备注 |
|---|---|---|---|---|---|---|
| K-037 | kithd 会话管理器 | done | K-015, K-022 | kithd, kith-core | 创建会话、在后台跑 turn、`EventSink` 落库并广播；客户端断开后 turn 继续 | `68d8710`；`SessionManager`、`EventHub`/`EventSubscription`、`SessionApprover` 及 11 个集成测试 |
| K-038 | 会话 REST 路由 | done | K-037 | kithd | `POST /v1/sessions`、`GET /v1/sessions/{id}` 快照、`POST .../messages` 返回 202；集成测试用 `FakeProvider` | `1d3e542`；`AppState`、`RequestPrincipal`、`ApiError` 及 `api_router`，含 4 个集成测试 |
| K-039 | SSE 事件流与断线续传 | done | K-037 | kithd | `GET .../events`，`Last-Event-ID` 补发持久事件；慢订阅者收到 `resync`；测试覆盖重连 | `7bb9191`；`GET /v1/sessions/{id}/events`（支持 `Last-Event-ID` / `after_seq`、`resync` 帧与 4 个集成测试） |
| K-040 | 审批、中断、steer 接口 | done | K-023, K-038 | kithd | `POST .../permissions/{pid}`、`.../interrupt`、`.../steer`；审批等待可被中断取消 | `27d723a`；含 `steer` 的 `now` 立即发送选项及 3 个控制面集成测试 |
| K-041 | loopback 监听和 token 鉴权 | done | K-038 | kithd | 默认只监听 127.0.0.1；`~/.kith/token`（0600）；校验 `Host` / `Origin`，拒绝非 JSON 的 `Content-Type`；解析出 `Principal` | `075f6c0`；Q5 已确认，含 `ensure_personal_principal`、token 文件、`ListenConfig` 及安全鉴权中间件测试 |
| K-042 | provider 配置与密钥读取 | done | K-003 | kithd, kith-core | 按配置选择 provider 和模型；密钥来自环境变量（如 `DEEPSEEK_API_KEY`）；密钥不进 SQLite | `888e93f`；`ProvidersConfig`/`ProviderRegistry`（`$KITH_HOME/providers.toml` 或环境变量自动发现）并接入 `kithd` |
| K-043 | `kith-client` 的 HTTP + SSE 传输（native） | done | K-038, K-039 | kith-client | reqwest 实现 `Transport`；能创建会话、发消息、读事件流 | `10cb545`；`SseDecoder`（wasm 共用）+ `HttpSseTransport`（`native` feature）与回环联调测试 |
| K-044 | `kith run` 命令 | done | K-043 | kith | 发送 prompt、流式打印回答；遇到审批在终端询问；退出码反映结果；文案走 `kith-i18n` | `f3be6bc`；支持 `--session`/`--profile`/`--model`/`--cwd`/`--mode`、`zh-CN`/`en` 审批交互、退出码映射与集成测试 |
| K-045 | `kith daemon start/stop/status` | done | K-041 | kith, kithd | 启动、停止、查看状态；PID 或 socket 管理；有测试 | `4439176`；`PidFileGuard`、`SIGTERM` 优雅退出、`kith/src/daemon.rs` 及真实 `kithd` 进程启停测试 |
| K-046 | Anthropic Messages provider | done | K-029 | kith-core | 流式、工具调用、thinking 签名块回放；样本测试；`FakeProvider` 不受影响 | `608a00b`；`anthropic/{request,stream}.rs`、3 份离线 SSE 样本与 5 个集成测试，接入 `ProviderRegistry` |
| K-047 | 会话列表和重启后恢复 | done | K-017, K-038 | kithd, kith-store | `GET /v1/sessions`；kithd 重启后可继续旧会话；运行中的 turn 被标记为 `Interrupted` | `de11e15`；`Store::list_sessions`、`GET /v1/sessions` 及重启对账+续聊集成测试 |
| K-048 | 断线重连不丢事件的集成测试 | done | K-039 | kithd | 客户端中途断开再重连，收到的事件序列完整无重复 | `a999df8`；`client_http_sse.rs` 多步 turn 两次中途断连重连比对与慢订阅者 `ResyncRequired` 恢复测试 |
| K-049 | 端到端验收：`kith run` 修拼写错误 | done | K-030, K-031, K-040, K-044 | kith, kithd | 读 → 改 → 审批 → 完成；CI 里用 `FakeProvider`，手动用 DeepSeek 再跑一次 | `4ecd597`；`crates/kith/tests/e2e_typo_fix.rs`（`FakeProvider` 离线 CI）+ DeepSeek 真机 `kith daemon` + `kith run` 验收通过 |
| K-050 | GitHub 上的 CI（跑 `just ci`） | done | - | - | 提交和 PR 自动跑检查；gpui 的系统库装好 | 本提交；`.github/workflows/ci.yml`（Ubuntu 装 GPUI 依赖并执行 `just ci`） |

## M3 可日用的单机版 — 25 个

| ID | 标题 | 状态 | 依赖 | crates | 验收标准 | 备注 |
|---|---|---|---|---|---|---|
| K-051 | GPUI 渲染 spike（Q3） | done | K-007 | kith-desktop | 聊天列表 + Markdown + 流式输出 + 输入法，给出性能和可用性结论，写进文档 | 本提交；结论见 `docs/research/gpui-spike.md`。`KITH_SPIKE=1` 打开。继续用 GPUI，不回退。中文输入法还要真机看一眼 |
| K-052 | 抽出 `kith-ui` crate | done | K-051 | kith-ui（新）, kith-desktop | 视图代码移到 `kith-ui`，只依赖 `kith-client` 和 `kith-protocol`；`kith-desktop` 只剩入口；`just check-desktop` 通过 | 本提交。`gpui` feature 仍默认关闭 |
| K-053 | 桌面端接入 `kith-i18n` | done | K-052 | kith-ui, kith-i18n | 占位 `t()` 换成 `kith-i18n`；gpui-kit 组件字符串用 rust-i18n；中英文界面无缺键 | 本提交。界面语言默认 zh-CN，用 `KITH_LOCALE=en` 切英文。gpui-kit 组件走 `set_locale` |
| K-054 | 桌面端连接真实 kithd | done | K-052, K-043 | kith-ui | 去掉假数据，创建会话、流式聊天、断线重连 | 本提交。侧栏是真实会话；助手回复走 Markdown。断线后拉快照再从 `Last-Event-ID` 续订。审批只做允许一次 / 拒绝，完整弹窗仍是 K-055。没配密钥时留下的 `unconfigured` 会话，在配好密钥并重启后改用当前默认模型 |
| K-055 | 审批弹窗 | todo | K-054, K-020 | kith-ui | 允许 / 总是允许 / 拒绝 / 带理由拒绝；显示风险级别和摘要；subagent 的审批带归属 | |
| K-056 | 会话列表与 Markdown 渲染 | todo | K-054 | kith-ui | 侧栏显示真实会话；Markdown 与代码高亮；工具调用可展开 | 侧栏和 Markdown 已随 K-054 接上；还剩工具调用可展开 |
| K-057 | 设置页 | todo | K-054 | kith-ui | 配置 provider、模型、模式；界面语言切换 | |
| K-058 | 命令面板 | todo | K-052 | kith-ui | 快捷键唤起；可搜索会话和命令；可扩展注册命令 | |
| K-059 | 编码模式：文件树 | todo | K-054 | kith-ui | 显示会话工作目录的文件树；点击在对话里引用文件 | |
| K-060 | 编码模式：diff 视图 | todo | K-054 | kith-ui | 展示 edit / write 的改动；审批弹窗里可看 diff | |
| K-061 | 编码模式：终端 | todo | K-054 | kith-ui, kithd | 展示 bash 工具的实时输出；交互式 PTY 是否要 WebSocket 待定（Q4） | 范围待定 |
| K-062 | Plan / AcceptEdits 模式端到端 | done | K-040 | kith-core, kithd | 模式可切换并生效；子会话的模式只能更严；测试覆盖 | 本提交；`PUT /v1/sessions/{id}/mode`。引擎里 Plan / AcceptEdits 原本已能判定；本任务补上切换后立刻生效、`mode_change` 落库，以及子会话 `tighten` |
| K-063 | bash 命令分析 | todo | - | kith-tools | 用 tree-sitter-bash 把命令拆成子命令，逐个评估风险；管道、重定向、`&&` 有测试 | 来自 `bash.rs` 的 TODO |
| K-064 | `web_fetch` 工具 | todo | - | kith-tools | 抓取网页转文本，输出有上限；风险级别和网络权限声明正确 | |
| K-065 | `todo` 工具 | todo | K-021 | kith-tools, kith-core | 模型可维护任务清单，界面可显示 | |
| K-066 | `ask_user` 工具 | todo | K-040 | kith-tools, kith-core | 模型可向用户提问并等待回答；可被中断 | |
| K-067 | 记忆插件（Builtin runtime） | todo | K-015 | kith-plugin-api, kith-store | 三层记忆、FTS5（trigram，短查询退化为 LIKE）、写入默认 `pending_review`；`memory.*` 工具；会话开始注入记忆块 | Q10 已决定（2026-12-08）：默认待审；profile 可自动采纳；Workspace 层始终要审 |
| K-068 | Process runtime 初版和 `kith plugin *` | todo | K-024 | kith-plugin-api, kithd, kith | 子进程 stdio JSON-RPC 插件可加载；`list` / `enable` / `disable` / `reload` 可用 | |
| K-069 | `kith chat` 交互式命令行 | todo | K-044 | kith | 终端里多轮对话、审批、中断 | |
| K-070 | UDS / named pipe 本机监听 | todo | K-041 | kithd, kith-client | 本机客户端优先走 UDS；协议仍是 HTTP | Q5，待定 |
| K-071 | 用户级服务托管 | todo | K-045 | kithd, kith-desktop | launchd（macOS）、systemd --user（Linux）、Windows 用户级托管；桌面端首次启动探测 kithd，没有就拉起 | Windows 已纳入 M3（2026-12-08） |
| K-072 | 项目指令文件加载 | todo | K-019 | kith-core | 读 `AGENTS.md` 和 `CLAUDE.md`，不引入 `KITH.md`；按目录层级合并；按内容 hash 增量更新 | Q12 已决定（2026-12-08） |
| K-073 | 压缩摘要模型配置与 `PreCompact` 写记忆 | todo | K-027, K-067 | kith-core, kith-plugin-api | profile 可配 `compaction_model`；压缩前触发 `PreCompact`，记忆插件写入候选记忆（默认待审） | |
| K-112 | 桌面文案缺键检查改为扫源码 | todo | K-053 | kith-ui | 测试从 `kith-ui` 源码收集所有 `t("…")` 字面量（或改为 key 常量），逐个核对 en 和 zh-CN 都有译文；去掉手写的 `DESKTOP_KEYS` 清单 | 2026-12-08 评审 K-053 时提出：手写清单会和代码脱节，动态 key（如 `mode_key`）要一并覆盖 |
| K-113 | 桌面文案查找缓存 | todo | K-053 | kith-ui | `t()` 按 (locale, key) 缓存 `SharedString`，切换界面语言时清空；不带参数的文案不再每帧加锁和格式化 | 2026-12-08 评审 K-053 时提出；现在量级没问题，文案多了再做 |

## M4 多端、多用户、插件 — 20 个

| ID | 标题 | 状态 | 依赖 | crates | 验收标准 | 备注 |
|---|---|---|---|---|---|---|
| K-074 | GPUI WASM 浏览器 spike | todo | K-052 | kith-web（新） | 浏览器里渲染聊天界面；记录输入法、无障碍、性能结论 | 先 spike，结论写进文档 |
| K-075 | `kith-client` 的 WASM 传输 | todo | K-043 | kith-client | `web-sys` fetch + 流式解析 SSE；`just check-wasm` 通过 | |
| K-076 | `kith-web` 入口与静态托管 | todo | K-074, K-075 | kith-web, kithd | kithd 同源托管静态资源；构建不引入 Node（用 Rust 工具） | 构建链细节待定 |
| K-077 | Cookie 鉴权与 CORS | todo | K-076 | kithd | `HttpOnly; SameSite=Strict` cookie；跨域需显式 allow-list | |
| K-078 | PWA | todo | K-076 | kith-web | 可安装；离线只读缓存的会话 | Q11：Service Worker 需要少量静态 JS，待定 |
| K-079 | 口令登录 | todo | K-041 | kithd, kith-store | argon2id；短期会话 token；登录失败有限速 | |
| K-080 | 角色与规则在 handler 里强制 | todo | K-079 | kithd, kith-protocol | 所有 handler 经 `authz`；Admin 读不了成员的会话和私有记忆，有测试 | |
| K-081 | `personal → household` 升级流程 | todo | K-080 | kithd, kith-ui | 一键原地升级，不迁移数据；不支持降级；界面入口 | 见 `docs/data-model.md` §2.1 |
| K-082 | audit_log 界面 | todo | K-080 | kith-ui, kithd | 管理员可查看审计元数据 | |
| K-083 | Restricted 地板规则 | todo | K-080 | kith-core, kith-protocol | 受限 profile 的规则不可被放宽；锁定的 profile 成员不能改 | 具体规则待定 |
| K-084 | 插件热插拔 | todo | K-068 | kithd, kith-plugin-api | 目录监听、原子替换、崩溃恢复；进行中的 turn 用 turn 开始时的工具快照 | |
| K-085 | 文档插件 | todo | K-084 | 新插件 crate | 读写 docx / pdf / xlsx；权限声明正确 | 具体格式范围待定 |
| K-086 | 定时任务插件 | todo | K-084 | 新插件 crate, kith-store | 任务级授权；以 `dont_ask` 无头运行；用已有的 scheduled_tasks 表 | data-model D6 |
| K-087 | MCP 适配器 | todo | K-068 | kithd | MCP server 作为 Process 插件接入 | Q1 推荐，待定 |
| K-088 | Auto 模式分类器 | todo | K-020 | kith-core | 独立便宜模型；未配置时退化为 Manual；连续拦截或拿不准 N 次后转人工；R3 永不自动放行 | Q8 推荐，待定；来自 `agent.rs` 的 TODO |
| K-089 | 注入探针（可选开关） | todo | K-088 | kith-core | 可开关；默认关；测试覆盖 | Q8 推荐，待定 |
| K-090 | Subagent 返回检查与 `resume` | todo | K-028, K-088 | kith-core | 委派和返回时各过一次检查；`resume` 可续跑子会话 | L10、architecture §5 |
| K-091 | 后台预先做摘要（L8 的方案 C） | todo | K-027 | kith-core | 接近阈值时后台算好摘要，到阈值直接换上 | 先用数据看收益 |
| K-092 | Gemini provider | todo | K-029 | kith-core | 流式和工具调用；样本测试 | architecture Q2 |
| K-093 | 待审记忆的确认界面 | todo | K-067, K-054 | kith-ui | 提议者或管理员确认 / 拒绝候选记忆；写 audit_log | data-model D3 |

## M5 加固与扩展 — 16 个

| ID | 标题 | 状态 | 依赖 | crates | 验收标准 | 备注 |
|---|---|---|---|---|---|---|
| K-094 | 浏览器控制插件 | todo | K-084 | 新插件 crate | 进程插件；R3 逐动作审批 | |
| K-095 | 桌面控制插件 | todo | K-084 | 新插件 crate | 进程插件；R3 逐动作审批；`DesktopControl` 能力声明 | |
| K-096 | `Wasm` runtime（wasmtime + WIT） | todo | K-084 | kith-plugin-api, kithd | WASM 插件可加载并受能力约束 | |
| K-097 | OS 沙箱：macOS（seatbelt） | todo | K-063 | kith-tools | bash 在沙箱里跑；越界访问被拦；测试覆盖 | Q7：沙箱前不提供 bypass |
| K-098 | OS 沙箱：Linux（Landlock） | todo | K-063 | kith-tools | 同上 | |
| K-099 | OS 沙箱：Windows（Job Object） | todo | K-063 | kith-tools | 同上 | |
| K-100 | 沙箱就绪后向非 Admin 开放 shell | todo | K-097, K-098, K-099 | kith-core, kithd | Team 模式下非 Admin 在沙箱里用 shell | Q9 |
| K-101 | Team 登录：OIDC / passkey 评估 | todo | K-079 | docs | 评估结论写进文档，再决定是否做 | |
| K-102 | 审计导出 | todo | K-082 | kithd | 显式导出（管理员读成员内容的唯一合规途径） | data-model D2 |
| K-103 | 每用户执行隔离 | todo | K-100 | kithd | 每用户独立工作目录或子进程 | |
| K-104 | `household → team` 升级 | todo | K-081, K-103 | kithd, kith-ui | 升级时明确提示确认策略将变为管理员确认 | data-model §9 |
| K-105 | 数据库静态加密评估 | todo | - | docs | SQLCipher 或磁盘加密的评估结论 | Q16 |
| K-106 | 打包、签名、自动更新 | todo | K-071 | - | macOS 公证、Windows 签名、Linux AppImage / deb；自动更新 | |
| K-107 | 评估：工具在流式中途就开始执行 | todo | K-014 | docs | 用延迟数据决定是否做（L2 的方案 D） | |
| K-108 | 评估：subagent 嵌套 | todo | K-090 | docs | 评估预算归属和审批冒泡后再决定（L10） | |
| K-109 | 评估：原生移动端 | todo | K-076 | docs | 评估结论写进文档 | |

## 暂缓 — 2 个

| ID | 标题 | 状态 | 依赖 | crates | 验收标准 | 备注 |
|---|---|---|---|---|---|---|
| K-110 | L12 工具层死循环防护 | blocked | K-019 | kith-core | 检测同一工具和参数重复、同一错误反复出现；触发后注入提示、请求审批或停止并总结 | Johnny 2026-12-07 说先不管；设计细节待定 |
| K-111 | L12 思考层死循环防护 | blocked | K-019 | kith-core, kith-protocol | thinking 预算与计时；流式重复检测；中止后降低思考力度重试，再不行换模型或停止并提示 | 同上 |
