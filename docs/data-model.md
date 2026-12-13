# Kith 数据模型（单用户；编程为核心，办公通过可开关的插件兼顾）

> 状态：2026-12-09 Johnny 决定 Kith 转向**以编程为核心、办公通过可开关的插件兼顾**，本文按新方向重写，描述**目标模型**。
> 协议、存储、core、服务端、记忆插件和界面已切换到单 owner。剩余回归见 [TASKS.md](plan/TASKS.md) 的 K-131。
> 与 `docs/architecture.md` §11–§13 保持一致；冲突时以本文为准。
> 标注「**建议，待确认**」的条目是我根据新方向补出来的具体设计，Johnny 没有逐项拍板，动手前要先问他。

## 1. 一句话概括

```
Owner（唯一的用户，不建 users 表，不分角色）
 ├─ 全局：config.toml（人设、模型、限额、记忆偏好）、provider 与密钥、全局记忆、全局权限规则
 └─ Project（按 Git 根登记；非 Git 目录按工作目录登记）
     ├─ 项目记忆、项目权限规则
     └─ Session（含 subagent 子会话；entries 追加式树）
```

- **只有一个用户**：kithd 的主人。没有多用户、没有 profile、没有 workspace，也没有家庭和团队模式。
- **记忆两层**：全局、项目。取代原来的 Profile / User / Workspace 三层。
- **仓库层不再带身份参数**：原来每个方法收 `&Principal` 并强制 `workspace_id` 过滤，新模型没有租户，删掉。
- 保留的数据：会话与事件、权限规则、工具调用记录、用量、记忆、插件。
- 不做（本期）：多用户、角色、SSO、按人计费、跨设备同步。

## 2. 鉴权与身份（单 owner）

没有用户表，也没有 `Principal`。一个请求要么带着 owner 的凭据，要么被拒绝。

| 凭据                        | 用途                                   | 现状            |
| --------------------------- | -------------------------------------- | --------------- |
| `<KITH_HOME>/token`（0600） | 本机 CLI、桌面端的 Bearer token        | 已实现（K-041） |
| 会话 Cookie                 | 浏览器用 token 换取，12 小时，重启失效 | 已实现（K-077） |
| owner 口令（argon2id）      | Web 远程登录                           | 已实现（K-079） |
| 设备令牌                    | 手机、笔记本等远程设备，可单独撤销     | 已实现（K-145） |

- 口令哈希（Argon2id）和设备令牌哈希（SHA-256）放在瘦身后的 `credentials` 表（`kind` 为 `password` 或 `device`），K-079 与 K-145 已接入。
- 授权不再分角色：能通过鉴权就是 owner，可做一切管理操作。**agent 能做什么**仍由权限规则和权限模式管（见 architecture §7），两者独立。

## 3. 语言（locale）

只剩一个偏好：owner 配置里的 `locale`（`en` 或 `zh-CN`，输入经 `normalize_locale` 归一）。2026-12-13 决定界面语言默认跟随系统：不写 `locale` 就是跟随系统；写了才固定成 English 或简体中文。

| 用途                                       | 优先级（高→低）                                                                   |
| ------------------------------------------ | --------------------------------------------------------------------------------- |
| **内容语言**（agent 回复语言、系统提示词） | 请求显式指定 > owner 配置 `locale` > `en`                                         |
| **界面语言**（客户端文案、kithd 错误消息） | `KITH_LOCALE` 或请求显式指定 > owner 配置 `locale` > 操作系统 / 浏览器语言 > `en` |

桌面端的系统语言读操作系统设置，不只看 `LANG` / `LC_ALL`，从 Dock、Finder、开始菜单启动也生效。Web 端读浏览器语言。颜色模式 `color_mode`（`system` / `light` / `dark`，缺省 `system`）也存在这份 owner 配置里，跟随时监听系统外观；Web 用 `prefers-color-scheme`。

Profile > User > Workspace 三级解析已删除。内容语言和界面语言都按上表解析；内容语言在创建会话时写入配置快照，恢复会话后继续使用，显式请求可覆盖 owner 设置。

## 4. SQLite 与文件各放什么

**原则：所有「行」的事实来源是 SQLite；文件只放不适合进行的东西，以及可手改的配置和记忆镜像。**

| 数据                                  | 存放                                                                                                  | 说明                                                                                          |
| ------------------------------------- | ----------------------------------------------------------------------------------------------------- | --------------------------------------------------------------------------------------------- |
| 项目                                  | SQLite `projects`                                                                                     | 按 Git 根登记，非 Git 目录按工作目录登记（K-128）                                             |
| 会话、条目（entries）、事件、排队消息 | SQLite                                                                                                | 追加式树；`session_events` 供 SSE 补发；`session_queue` 存 steering                           |
| 权限规则                              | SQLite `permission_rules`（scope：global / project / session）                                        | 见 §6                                                                                         |
| 工具调用记录                          | SQLite `tool_calls`（追加式，完成一次后不可改）                                                       | 取代原来的 `audit_log` 作为唯一的行为记录                                                     |
| 用量                                  | SQLite `usage_records`（追加式）                                                                      | 每次模型响应写入，含 token 与费用；支持会话 / 项目 / 总体汇总                                 |
| 记忆                                  | SQLite `memories` + FTS5（`trigram`）+ 两份 `MEMORY.md` 镜像                                          | 见 §5                                                                                         |
| 插件                                  | SQLite `plugins`（manifest、已授予能力、全局是否启用）、`plugin_kv`，另加按项目的开关覆盖（表名待定） | 去掉 `plugin_enablement` 的 workspace / user 作用域；全局开关放 `plugins`，项目级开关见 K-158 |
| **owner 配置**                        | **文件 `config.toml` 为准**（2026-12-10 确认）                                                        | 取代 `profiles.config_toml` 和「库为准、磁盘镜像」的做法，见 §7                               |
| provider 配置                         | `providers.toml`（现有）                                                                              | 密钥不进 SQLite、不进配置文件；API key 存 `api_keys.toml`（0600）或环境变量（K-134）          |
| 附件、大输出、导出                    | 文件系统                                                                                              | 见下目录树                                                                                    |

### 目录布局（记忆镜像位置已确认；其余布局为建议）

```
<KITH_HOME>/                               默认 ~/.kith，可用 --home 或 KITH_HOME 覆盖
  kith.db                                  SQLite（WAL）
  token                                    本机 Bearer token（0600）
  config.toml                              owner 配置
  providers.toml                           provider 配置
  api_keys.toml                            API key（0600，不进版本控制）
  cache/models-<provider_id>.json          聚合 provider 模型列表缓存（K-161）
  memory/MEMORY.md                         全局记忆镜像
  projects/<project_id>/
    memory/MEMORY.md                       项目记忆镜像
    sessions/<session_id>/                 会话附件、溢出的大输出
  plugins/<plugin_id>/plugin.toml          插件目录
  web/                                     Web 静态资源（可选）
```

- 记忆镜像放在 `KITH_HOME` 下而不是代码仓库里，避免把记忆提交进别人的仓库。项目目录里不写 kith 的文件。
- 目录名是**不可变 ID**，必须通过 `safe_segment` 校验（拒绝 `..`、分隔符、空串），改名不搬目录。
- 原来的 `data/workspace/`、`data/users/<id>/`、`profiles/<id>/` 层级和 `isolation_rules(principal)`（对其他用户目录生成 deny 规则）全部删除：没有别的用户了。

## 5. 记忆：全局 + 项目

| 层       | 谁可读         | 写入                     | 典型内容                                   |
| -------- | -------------- | ------------------------ | ------------------------------------------ |
| **全局** | 所有项目的会话 | owner 或 agent（经确认） | 个人偏好、常用工具、跨项目的习惯、固定约定 |
| **项目** | 该项目的会话   | owner 或 agent（经确认） | 项目约定、架构决定、踩过的坑、常用命令     |

- 检索顺序：**项目 > 全局**（窄层覆盖宽层）。按需检索（`search_memories`），不整体塞进提示词。FTS5 `trigram` 使中文可检索，查询需 ≥3 个字符，更短的退化为 `LIKE`（决定项 D7，沿用）。
- 来源 `MemoryProvenance` 保留：`source`（user / agent / import）、来源会话和条目、备注、时间。去掉「提议者 user / profile」「确认人」等多用户字段，确认只记时间。
- **确认策略（Q10 的修订，2026-12-10 确认）**：agent 提议的记忆默认 `pending_review`，owner 确认后才 `active`；owner 可在配置里打开 `memory.auto_adopt`，让两层都直接生效。原来的「Workspace 层始终要人确认」「按 workspace 配置确认策略」（`SharedMemoryConfirmation`）随 Workspace 一起删除。抽屉列出两层待审记忆，可确认、编辑或拒绝。
- 两份 `MEMORY.md`（全局、每个项目一份）仍是数据库的写穿镜像，手改文件后自动同步（K-067 已有私有层的同步逻辑，改成对两层都适用）。
- `memory.*` 工具的 `scope` 参数只剩 `global`、`project`。`MemoryContext` 由宿主按当前会话的项目填充，插件无法自选。
- 与项目指令文件区分：`AGENTS.md` / `CLAUDE.md` 随代码仓库走（K-072，Q12 已决定不引入 `KITH.md`）；记忆是随你和项目走、存在 `KITH_HOME` 里的事实。

## 6. 权限规则的作用域

原来的分层 workspace < user < profile < session 改为 **global < project < session**。

- `permission_rules.scope` 取 `global`、`project`、`session`；`owner_id` 对应项目 ID 或会话 ID（global 为空）。
- 「总是允许」由客户端选择 scope（本会话 / 本项目 / 全局）和 pattern，kithd 写入对应层；桌面、Web 和 CLI 默认选本项目（2026-12-11 决定，K-167）；不再校验「谁有权写该 scope」。
- deny 绝对优先、同层后写者优先的评估顺序不变（architecture §7.2）。
- kithd 创建和恢复会话时从 `permission_rules` 读取 global / project / session 三层规则；「总是允许」写入所选层，重启后仍生效。`GET /v1/rules` 可查看，`DELETE /v1/rules/{id}` 可删除。
- 文件工具按项目根和规范化路径评估风险：项目根外读写为 R2，受保护路径（`.git/`、`~/.ssh`、`~/.kith`、shell rc 文件）写入为 R3，仍需审批或显式规则。

## 6.1 工作模式与插件开关（K-158，2026-12-11 设计已定）

- **工作模式** `WorkMode`（`coding` 编码模式 / `office` 办公模式）与权限模式 `PermissionMode` 是两个不同的概念，命名区分开。会话记录所选工作模式（`sessions.work_mode`），项目记录默认工作模式（`projects.default_work_mode`），新会话缺省用项目默认，子会话继承父会话。
- **模式只决定插件默认开关和 system prompt 的模式段**（D2）：不去掉任何内置工具。插件 manifest 用 `work_modes` 声明在哪些模式下默认开启，缺省两种模式都开。
- **开关三态覆盖**（D1）：`生效 = 项目覆盖 ?? 全局覆盖 ?? 模式默认`。全局开关存 `plugins.enabled`（可空：NULL = 不设置，0 / 1 = 显式关 / 开）；项目覆盖存 `project_plugin_overrides(project_id, plugin_id, enabled)`，行不存在 = 不设置，删项目或插件时级联删除。没有会话级覆盖。`builtin.memory` 不进这套三态开关，改由 K-176 的全局 / 项目记忆字段控制，插件页读写同一处。
- **项目声明的 MCP server**（K-087）：发现 `<project>/.kith/mcp/` 下的 manifest 时，以 `project_mcp.<project-id>.<manifest-id>` 登记插件；只有所属项目的覆盖为开时生效，不继承全局或模式默认。声明本身留在项目目录，开关仍存 `project_plugin_overrides`。
- **会话内切换模式**（D6）：写 `sessions.work_mode`，追加 `work_mode_change` entry（payload `{"mode": ...}`），发 `WorkModeChanged` 事件；历史和共享状态保留，下一个 turn 起工具、提示词段按新模式算，并给模型加一行说明。
- **skills 开关**（D4）：第二批（K-158g），计划存 `skill_overrides(project_id NULL = 全局, name, enabled)`，本轮不建表。
- **迁移**：首个正式发布版（非 alpha/beta）之前，配置、数据库和其他落盘数据可原地改，不加兼容层，也不回退读取旧字段；发布后只追加迁移。kithd 启动时比较数据库的表和列与当前 schema，发现旧的预发布 schema 就退出并提示数据库版本与当前 kithd 不一致（带路径和缺失的表或列，不给删除指引，K-166）。

## 7. owner 配置（`config.toml`，文件为准已确认）

原 `ProfileConfig` 的内容迁进来，变成一份全局配置：

| 段            | 内容                                                                                                                                                   |
| ------------- | ------------------------------------------------------------------------------------------------------------------------------------------------------ |
| `locale`      | 界面与内容语言。缺省（不写这个键）表示界面语言跟随系统；写成 `en` 或 `zh-CN` 则固定（K-175）                                                           |
| `color_mode`  | `system`（缺省）、`light`、`dark`。标题栏的深浅色切换写回这里（K-175）                                                                                 |
| `persona`     | 附加到系统提示词的自定义说明（原样，不翻译）                                                                                                           |
| `model`       | 默认模型 `provider/model`、思考设置、压缩摘要模型 `compaction_model`、标题模型 `title_model`、Auto 分类器模型 `classifier_model`（留空使用会话主模型） |
| `limits`      | 步数、token、费用、墙钟上限（`RunLimits`）                                                                                                             |
| `memory`      | `global`（默认开，取代 `enabled`）、`auto_adopt`（K-176）。预发布（alpha / beta）不读旧的 `enabled`                                                    |
| `permissions` | 默认权限模式                                                                                                                                           |
| `sandbox`     | `enabled`（缺省 true）、`network`（`restricted` 或 `enabled`，缺省 restricted）。项目覆盖不在这个文件里，见 `projects.sandbox_override`                |

- **文件为准**：手写、可进版本管理；kithd 在创建会话时读取并保存该会话的配置快照，改动对新会话生效；重启后恢复的会话仍使用原快照。设置页通过 `PUT /v1/config` 写回文件。不再有「库为准、磁盘镜像」「手改文件要显式 import」「锁定」「`config_version` 乐观并发」这一整套（原决定项 D4 作废）。
- 项目级配置（项目目录里的覆盖文件）本期不做。需要时再加，且只覆盖少数字段。
- **现状（K-176，`3e60671`）**：`memory.enabled` 已换成 `memory.global`（默认开）。全局设置只管全局记忆（开关，以及查看、编辑、删除）。项目记忆开关和「是否使用全局记忆」在 `projects` 表：记忆开关默认开；「使用全局记忆」可空，空值跟随 `memory.global`。会话开始时把生效的两层记在 `sessions.memory_project` 和 `memory_global`，之后改开关只影响新会话。`auto_adopt` 保留。插件页的记忆一项读写同一组字段。CLI：`kith memory on/off`，`--project` 只改该项目的记忆开关。
- 原来的模板（`daily_assistant`、`coding_assistant`、`office_assistant`、`kids_homework`）、`profiles.locked`、按 profile 的工具 allow-list（`ProfileConfig::allows_tool`）和 `plugin_for_builtin_tool` 映射全部删除。内置编码工具（read / write / edit / glob / grep / bash）始终可用，由权限规则约束，不再靠「插件开关」隐藏。

## 8. 表结构（目标）

单用户 schema 在 `crates/kith-store/migrations/0001_init.sql`，运行时和测试均使用它。首个正式发布版（非 alpha/beta）之前可原地修改，发布后只追加迁移。工作模式和插件开关的存储见 §6.1（K-158）。

| 表                                 | 关键列                                                                                                                                                                                        | 说明                                                                                                                                                       |
| ---------------------------------- | --------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- | ---------------------------------------------------------------------------------------------------------------------------------------------------------- |
| `projects`                         | `id, root_path (UNIQUE), name, default_work_mode, sandbox_override, memory_enabled, use_global_memory, created_at, last_used_at`                                                              | `sandbox_override` 为空则继承全局沙箱。`memory_enabled` 默认开；`use_global_memory` 为空则跟随全局记忆开关（K-176）。子目录和 worktree 归同一项目（K-128） |
| `sessions`                         | `id, project_id, parent_session_id, subagent, title, archived_at, cwd, model, permission_mode, work_mode, memory_project, memory_global, owner_config, leaf_entry_id, last_event_seq, status` | `title`、`archived_at` 已加入。`memory_project` / `memory_global` 是会话开始时生效的记忆层（K-176）                                                        |
| `entries`                          | `id, session_id, parent_id, seq, kind, payload`                                                                                                                                               | `kind` 增加 `work_mode_change`（K-158）                                                                                                                    |
| `session_events`                   | `session_id, seq, ts, payload`                                                                                                                                                                | 不变                                                                                                                                                       |
| `session_queue`                    | steering 与排队消息                                                                                                                                                                           | 不变（去掉身份列）                                                                                                                                         |
| `permission_rules`                 | `scope(global/project/session), owner_id, effect, action, resource, position`                                                                                                                 | 见 §6                                                                                                                                                      |
| `tool_calls`                       | `session_id, project_id, tool, action, resource, risk, decision, decided_by, status, output_summary`                                                                                          | 去掉 `workspace_id / user_id / profile_id`；仍追加式                                                                                                       |
| `usage_records`                    | `session_id, project_id, model, input / output / cache_read / cache_write / reasoning_tokens, cost`                                                                                           | 追加式；`cost` 已加入                                                                                                                                      |
| `memories` + `memories_fts`        | `scope(global/project), project_id, content, tags, source, status, 来源会话与条目, confirmed_at`                                                                                              | `CHECK`：global 层 `project_id` 为空，project 层不为空                                                                                                     |
| `plugins`                          | `id, version, manifest_json, granted_caps, enabled, config_json`                                                                                                                              | 合并原 `plugin_enablement`；`enabled` 可空（K-158）                                                                                                        |
| `project_plugin_overrides`         | `project_id, plugin_id, enabled`                                                                                                                                                              | 项目级插件开关覆盖，行不存在 = 不设置（K-158）                                                                                                             |
| `plugin_kv`                        | `plugin_id, key, value`                                                                                                                                                                       | 去掉 `workspace_id`                                                                                                                                        |
| `credentials`                      | `id, kind(password/device), secret_hash, label, expires_at, revoked_at`                                                                                                                       | 瘦身版，见 §2                                                                                                                                              |
| `checkpoints` + `checkpoint_files` | `id, session_id, turn, entry_id, prompt_preview, restored_at`；`path, existed, too_large, before_content, after_hash`                                                                         | 按 turn 记录 `write`/`edit` 写前快照与写后哈希，支持安全回退（K-140）                                                                                      |
| `schema_migrations`                | `version`                                                                                                                                                                                     | 不变                                                                                                                                                       |

约定：时间戳 unix 毫秒；ID 为字符串；会话 ID 包含时间戳和随机数；会话文本以 JSON 存 `payload`。

## 9. 现状与剩余任务

存储、协议、core、kithd 和记忆插件已使用单 owner 模型；旧身份表、接口和类型已移除。两层记忆的检索、待审和 Markdown 镜像已实现。会话创建时按 Git 根或工作目录登记项目并保存 owner 配置快照。`GET /v1/projects` 按最近使用时间返回项目；`GET /v1/sessions` 可按项目过滤。

M3.5 已完成。文件工具的路径边界已实现（K-133）。

## 10. 决定记录

### 2026-12-09（Johnny，转向：编程为核心，办公通过可开关的插件兼顾）

| #   | 决定                                                                                                                                                                                                                                                                                                                                                                          |
| --- | ----------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| P1  | Kith 以编程为核心，办公通过可开关的插件兼顾（办公能力仍在计划内，但不是核心，不能是内置插件）。去掉多用户、多 profile，不做家庭助手和小企业场景                                                                                                                                                                                                                               |
| P2  | 删除 Workspace → User → Profile 模型，包括 workspace 类型（personal / household / team）、profile 锁、儿童和家庭模板、按 profile 的工具与模式约束                                                                                                                                                                                                                             |
| P3  | 只保留单一用户（owner）、项目和会话                                                                                                                                                                                                                                                                                                                                           |
| P4  | 记忆分全局和项目两层，取代 Profile / User / Workspace                                                                                                                                                                                                                                                                                                                         |
| P5  | 插件机制保留（进程插件、RPC、hooks）；办公类插件（文档、浏览器和桌面控制、定时任务）仍要做，但是可选、非内置的插件，能开启和关闭，关闭时不进入 LLM 上下文                                                                                                                                                                                                                     |
| P6  | Web 客户端保留，用途是远程访问自己的 kithd；Web 鉴权保留，改为单 owner                                                                                                                                                                                                                                                                                                        |
| P7  | 两个工作模式：编码模式（默认）和办公模式。模式是共享能力之上的过滤器：共享核心（基础工具、MCP、skills）两种模式都用，每个模式再打开自己的附加项；MCP 和 skills 有自己的开关，不绑定模式；用户可在模式之上单独开关插件；模式按会话选择，项目可设默认；会话内切换保留历史和共享状态。代码命名 `WorkMode`，与权限模式 `PermissionMode` 区分。**设计待详细讨论后再动手**（K-158） |

### 2026-12-11（Johnny，K-158 工作模式与插件开关）

| #   | 决定                                                                                                    |
| --- | ------------------------------------------------------------------------------------------------------- |
| D1  | 插件生效 = 项目覆盖 ?? 全局覆盖 ?? 模式默认，三态；不做会话级覆盖                                       |
| D2  | 办公模式不去掉任何内置工具；模式只影响插件默认开关和 system prompt                                      |
| D3  | 插件进程在 turn 开始时按需启动，只启动对该会话生效的插件；启动失败不让 turn 失败，发可见通知            |
| D4  | skills 开关存数据库 `skill_overrides`，第二批做                                                         |
| D5  | 按需加载这次一起做：先给模型插件清单，用 `plugin_load` 加载完整工具定义                                 |
| D6  | 切换模式写一条 `work_mode_change` 记录和 `WorkModeChanged` 事件，下一个 turn 给模型加一行说明           |
| D7  | 项目声明的 MCP server 等永不自动启动；首个正式发布版（非 alpha/beta）之前 schema 可原地改，发布后只追加 |

### 旧决定项的去向

| 旧编号 | 原内容                                                                                | 现状                                                                             |
| ------ | ------------------------------------------------------------------------------------- | -------------------------------------------------------------------------------- |
| D1     | 角色只有 admin / member                                                               | 作废：没有角色                                                                   |
| D2     | 管理员不能读成员的会话与私有记忆                                                      | 作废：只有一个用户                                                               |
| D3     | 共享记忆由提议者或管理员确认                                                          | 作废：改为 owner 确认，见 §5（Q10 修订）                                         |
| D4     | Profile 配置库为准、磁盘镜像                                                          | 作废：改为 `config.toml` 为准（2026-12-10 确认），见 §7                          |
| D5     | 文件隔离是纵深防御，真隔离靠沙箱                                                      | 作废：没有多用户隔离；沙箱（K-097–K-099）仍做，目的改为约束 agent 的 bash        |
| D6     | 定时任务无头模式用 `dont_ask`                                                         | 定时任务插件回来时沿用                                                           |
| D7     | 记忆 FTS 用 `trigram`，短查询退化 LIKE                                                | 保留                                                                             |
| D8     | 首个正式发布版（非 alpha/beta）之前，配置、数据库和其他落盘数据可原地改，发布后只追加 | 保留。不加兼容层；K-166 仍拒绝不一致的数据库。K-120 准备草案，K-159 原地替换迁移 |
| D9     | 不支持一人多 workspace（Q6）                                                          | 作废：没有 workspace                                                             |
| D10    | 新增 personal 工作区，可升级为 household                                              | 作废                                                                             |
