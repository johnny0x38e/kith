# Kith 路线图：M0–M3.5 里程碑（归档）

> 原文照搬自 [`../ROADMAP.md`](../ROADMAP.md) §3，2026-12-17 归档，不改写。M0、M1、M2、M3.5 已完成；M3 当时只剩 K-061、K-070，仍在 ROADMAP 和 TASKS 里跟踪。文中「bash 命令分析」「Plan / AcceptEdits 模式」是当时的名称和功能：`bash` 工具 2026-12-16 改名为 `shell`，权限模式同日简化为三档（见 ROADMAP §2.11）。任务原文见 [`TASKS-done.md`](TASKS-done.md)。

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
- **完成标准**（已全部达成）：
    - `kith run "把 README 里的拼写错误改掉"` 完整走通：读 → 改 → 审批 → 完成（离线 CI 与 DeepSeek 真机均已验收通过）；
    - 断线重连事件不丢（`client_http_sse.rs` 多步 turn 两次中途断连重连测试通过）；
    - 有一个用 `FakeProvider` 的端到端测试（`crates/kith/tests/e2e_typo_fix.rs`），在 CI 里跑。
- **任务**：`K-037`–`K-050`，全部 `done`。
- **已确认**：本机监听方式采用 Q5 推荐方案（2026-12-08）：M2 先用 loopback TCP + `~/.kith/token`，M3 再加 UDS；GitHub Actions CI（`K-050`）已确认添加。

### M3 可日用的单机编码版（收口补缺已完成，剩 K-061、K-070）

- **目标**：Johnny 自己在自己的电脑上日常用 Kith 写代码。
- **范围**：
    - 桌面端：抽出 `kith-ui`、先做 GPUI 性能与输入法 spike（Q3）、接入 `kith-i18n`、连真实 kithd、审批弹窗、会话列表和 Markdown、设置页、命令面板；
    - 桌面面板：文件树面板（K-059）、diff 视图（K-060）、内置终端（K-061）；
    - 工具与模式：bash 命令分析、`web_fetch` / `todo` / `ask_user`、Plan / AcceptEdits 模式；
    - 插件：记忆插件（FTS5）、Process runtime 初版、`kith plugin *`；
    - 其他：`kith chat`、UDS、用户级服务托管（launchd / systemd --user / Windows）、项目指令文件（只读 `AGENTS.md`、`CLAUDE.md`，Q12 已决定）；
    - **收口补缺（2026-12-09 评审后新增）**：权限规则持久化（K-132，P0）、文件工具路径边界（K-133，P0）、provider 与 API key 配置（K-134，P0）、会话标题与归档（K-135）、用量与费用（K-136）、Windows 上的 bash 与跨平台 CI（K-137）、Auto 模式降级标注（K-138）、待审记忆的确认界面（K-093）。
- **完成标准**：桌面端能连 kithd 完成一次带审批的对话，会话可恢复；记忆插件能记住并检索；中文和英文界面都不出现占位文案；三个 P0（K-132、K-133、K-134）完成；`just ci` 通过。
- **任务**：`K-051`–`K-073`、`K-112`–`K-116`、`K-093`、`K-132`–`K-138`、`K-165`–`K-169`（仅剩 `K-061`、`K-070` 待办）。
- **已确认**（2026-12-08）：做 GPUI spike；`gpui-kit` 已精确锁定 `=0.13.0`；界面抽到 `kith-ui`，桌面和浏览器共用；记忆默认待审；不引入 `KITH.md`；桌面端包含 Windows。

### M3.5 单用户化重构（2026-12-09 转向，新增）

- **目标**：把 Workspace → User → Profile 从代码里拆掉，换成 owner + 项目 + 会话和两层记忆。只改代码和迁移，不改产品能力。
- **范围**：按层拆成 13 个任务：单用户 schema 草案（K-120）、仓库层与目录布局（K-121）、协议类型（K-122）、core 与审计（K-123）、kithd 路由与鉴权（K-124）、CLI 与 client（K-125）、UI（K-126）、记忆两层（K-127）、项目模型（K-128）、i18n 清理（K-129）、owner 配置（K-130）、收尾回归（K-131）、联合切换单用户迁移（K-159）。
- **完成标准**：`crates/` 下不再出现 `Principal`、`workspace_id`、`profile_id`、`WorkspaceKind` 等旧模型标识；`just ci` 通过；原有会话、审批、SSE、Web 登录的测试仍然通过。
- **约束**：`0001_init.sql` 未发布，原地重写；不写旧库迁移或兼容代码（见 [`AGENTS.md`](../../../AGENTS.md) §3 的预发布数据约定）。
- **任务**：`K-120`–`K-131`、`K-159`。K-120 先交付 schema 草案和测试；K-121–K-124、K-127 与 K-159 联合完成单 owner 切换。开发阶段不处理旧库迁移（2026-12-10 Johnny 确认）。
