# Kith 数据模型（单用户；编程为核心，办公通过可开关的插件兼顾）

> 状态：2026-12-09 Johnny 决定 Kith 转向**以编程为核心、办公通过可开关的插件兼顾**，本文按新方向重写，描述**目标模型**。
> 代码仍是旧的 Workspace → User → Profile 模型，移除工作见 [TASKS.md](plan/TASKS.md) 的 K-120–K-131、K-159（M3.5）。各节末尾和 §9 列出哪些现有代码和表会被删掉。
> 与 `docs/architecture.md` §11–§13 保持一致；冲突时以本文为准。
> 标注「**建议，待确认**」的条目是我根据新方向补出来的具体设计，Johnny 没有逐项拍板，动手前要先问他。

## 1. 一句话概括

```
Owner（唯一的用户，不建 users 表，不分角色）
 ├─ 全局：config.toml（人设、模型、限额、记忆偏好）、provider 与密钥、全局记忆、全局权限规则
 └─ Project（一个代码目录，按工作目录或 Git 根登记）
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
| owner 口令（argon2id）      | Web 远程登录                           | 计划 K-079      |
| 设备令牌                    | 手机、笔记本等远程设备，可单独撤销     | 计划 K-145      |

- 口令哈希和设备令牌哈希放在瘦身后的 `credentials` 表（去掉 `user_id`，`kind` 只剩 `password`、`device`）。**建议，待确认**：0001 迁移里先保留这张表的瘦身版，K-079 / K-145 再用。
- 授权不再分角色：能通过鉴权就是 owner，可做一切管理操作。**agent 能做什么**仍由权限规则和权限模式管（见 architecture §7），两者独立。

## 3. 语言（locale）

只剩一个偏好：owner 配置里的 `locale`（`en` 或 `zh-CN`，输入经 `normalize_locale` 归一）。

| 用途                                       | 优先级（高→低）                                                          |
| ------------------------------------------ | ------------------------------------------------------------------------ |
| **内容语言**（agent 回复语言、系统提示词） | 请求显式指定 > owner 配置 `locale` > `en`                                |
| **界面语言**（客户端文案、kithd 错误消息） | 请求显式指定 > owner 配置 `locale` > `Accept-Language` / 环境变量 > `en` |

原来的 Profile > User > Workspace 三级解析（`resolve_locales(principal)`、`users.locale`、`profiles.config.locale`、`workspaces.settings.default_locale`）删除，见 K-122、K-129。

## 4. SQLite 与文件各放什么

**原则：所有「行」的事实来源是 SQLite；文件只放不适合进行的东西，以及可手改的配置和记忆镜像。**

| 数据                                  | 存放                                                                                                  | 说明                                                                                          |
| ------------------------------------- | ----------------------------------------------------------------------------------------------------- | --------------------------------------------------------------------------------------------- |
| 项目                                  | SQLite `projects`                                                                                     | 按工作目录或 Git 根登记（K-128）                                                              |
| 会话、条目（entries）、事件、排队消息 | SQLite                                                                                                | 追加式树；`session_events` 供 SSE 补发；`session_queue` 存 steering                           |
| 权限规则                              | SQLite `permission_rules`（scope：global / project / session）                                        | 见 §6                                                                                         |
| 工具调用记录                          | SQLite `tool_calls`（追加式，完成一次后不可改）                                                       | 取代原来的 `audit_log` 作为唯一的行为记录                                                     |
| 用量                                  | SQLite `usage_records`（追加式）                                                                      | K-136 接上写入，并加价格表                                                                    |
| 记忆                                  | SQLite `memories` + FTS5（`trigram`）+ 两份 `MEMORY.md` 镜像                                          | 见 §5                                                                                         |
| 插件                                  | SQLite `plugins`（manifest、已授予能力、全局是否启用）、`plugin_kv`，另加按项目的开关覆盖（表名待定） | 去掉 `plugin_enablement` 的 workspace / user 作用域；全局开关放 `plugins`，项目级开关见 K-158 |
| **owner 配置**                        | **文件 `config.toml` 为准**（**建议，待确认**）                                                       | 取代 `profiles.config_toml` 和「库为准、磁盘镜像」的做法，见 §7                               |
| provider 配置                         | `providers.toml`（现有）                                                                              | 密钥不进 SQLite、不进配置文件，走系统钥匙串或 0600 文件（K-134）                              |
| 附件、大输出、导出                    | 文件系统                                                                                              | 见下目录树                                                                                    |

### 目录布局（**建议，待确认**；落地时在 `kith_store::layout::DataLayout` 里改）

```
<KITH_HOME>/                               默认 ~/.kith，可用 --home 或 KITH_HOME 覆盖
  kith.db                                  SQLite（WAL）
  token                                    本机 Bearer token（0600）
  config.toml                              owner 配置
  providers.toml                           provider 配置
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
- **确认策略（Q10 的修订，建议，待确认）**：agent 提议的记忆默认 `pending_review`，owner 确认后才 `active`；owner 可在配置里打开 `memory.auto_adopt`，让两层都直接生效。原来的「Workspace 层始终要人确认」「按 workspace 配置确认策略」（`SharedMemoryConfirmation`）随 Workspace 一起删除。待审记忆的确认界面见 K-093。
- 两份 `MEMORY.md`（全局、每个项目一份）仍是数据库的写穿镜像，手改文件后自动同步（K-067 已有私有层的同步逻辑，改成对两层都适用）。
- `memory.*` 工具的 `scope` 参数只剩 `global`、`project`。`MemoryContext` 由宿主按当前会话的项目填充，插件无法自选。
- 与项目指令文件区分：`AGENTS.md` / `CLAUDE.md` 随代码仓库走（K-072，Q12 已决定不引入 `KITH.md`）；记忆是随你和项目走、存在 `KITH_HOME` 里的事实。

## 6. 权限规则的作用域

原来的分层 workspace < user < profile < session 改为 **global < project < session**。

- `permission_rules.scope` 取 `global`、`project`、`session`；`owner_id` 对应项目 ID 或会话 ID（global 为空）。
- 「总是允许」由客户端选择 scope（本会话 / 本项目 / 全局）和 pattern，kithd 写入对应层；不再校验「谁有权写该 scope」。
- deny 绝对优先、同层后写者优先的评估顺序不变（architecture §7.2）。
- 现状：kithd 创建会话时传给引擎的规则是空的（`kithd/src/session.rs` 里的 `vec![]`），「总是允许」也不落库。K-132 负责持久化与加载。
- 受保护路径（`.git/`、`~/.ssh`、`~/.kith`、shell rc 文件）的写入永远 `Ask`，除非规则显式允许；文件工具的路径边界见 K-133。

## 6.1 工作模式与插件开关（2026-12-09 提出，设计待详细讨论）

- **工作模式** `WorkMode`（`coding` 编码模式 / `office` 办公模式）与权限模式 `PermissionMode` 是两个不同的概念，命名区分开。
- **模式是共享能力之上的过滤器**：共享核心（基础工具、MCP server、skills、会话历史和记忆）两种模式都用；编码模式（默认）再打开编辑类工具和 diff 相关能力，办公模式再打开办公插件和对应的提示词段。
- 会话记录所选工作模式（`sessions.work_mode`），项目记录默认工作模式（`projects.default_work_mode`）。会话内切换模式保留会话历史和共享状态，只改变之后发送的工具 schema 和提示词段。
- 插件、MCP server 和 skills 的开关按全局（`plugins`）和项目（项目级覆盖）保存，各有自己的启用状态；工作模式可以给默认值，但不绑定它们。生效状态 = 共享核心 + 模式附加项 + 单独开关的覆盖。具体优先级、表结构和会话中途切换的语义待讨论，见 architecture §9.5。
- K-120 的 schema 草案为这些列和项目级开关预留；K-159 切换迁移。

## 7. owner 配置（`config.toml`，**建议，待确认**）

原 `ProfileConfig` 的内容迁进来，变成一份全局配置：

| 段            | 内容                                                                                  |
| ------------- | ------------------------------------------------------------------------------------- |
| `locale`      | 界面与内容语言                                                                        |
| `persona`     | 附加到系统提示词的自定义说明（原样，不翻译）                                          |
| `model`       | 默认模型 `provider/model`、思考设置、压缩摘要模型 `compaction_model`、Auto 分类器模型 |
| `limits`      | 步数、token、费用、墙钟上限（`RunLimits`）                                            |
| `memory`      | `enabled`、`auto_adopt`                                                               |
| `permissions` | 默认权限模式                                                                          |

- **文件为准**：手写、可进版本管理；kithd 在创建会话时读取，改动对新会话生效。设置页保存时写回文件。不再有「库为准、磁盘镜像」「手改文件要显式 import」「锁定」「`config_version` 乐观并发」这一整套（原决定项 D4 作废）。
- 项目级配置（项目目录里的覆盖文件）本期不做。需要时再加，且只覆盖少数字段。
- 原来的模板（`daily_assistant`、`coding_assistant`、`office_assistant`、`kids_homework`）、`profiles.locked`、按 profile 的工具 allow-list（`ProfileConfig::allows_tool`）和 `plugin_for_builtin_tool` 映射全部删除。内置编码工具（read / write / edit / glob / grep / bash）始终可用，由权限规则约束，不再靠「插件开关」隐藏。

## 8. 表结构（目标）

单用户 schema 草案在 `crates/kith-store/migrations/0001_single_owner.sql`，独立测试通过；运行时仍使用旧的 `0001_init.sql`。K-120 只交付草案和测试；K-121–K-124 完成后，K-159 在同一提交中删除旧迁移、将草案改名为 `0001_init.sql` 并更新 `MIGRATIONS`。首个发布版前可原地改。工作模式和项目插件开关的具体存储仍须在 K-158 讨论。

| 表                          | 关键列                                                                                                                                           | 说明                                                                 |
| --------------------------- | ------------------------------------------------------------------------------------------------------------------------------------------------ | -------------------------------------------------------------------- |
| `projects`                  | `id, root_path (UNIQUE), name, default_work_mode, created_at, last_used_at`                                                                      | 一个代码目录；子目录和 worktree 的会话归到同一个项目（规则见 K-128） |
| `sessions`                  | `id, project_id, parent_session_id, subagent, title, archived_at, cwd, model, permission_mode, work_mode, leaf_entry_id, last_event_seq, status` | `title`、`archived_at` 由 K-135 加入                                 |
| `entries`                   | `id, session_id, parent_id, seq, kind, payload`                                                                                                  | 不变                                                                 |
| `session_events`            | `session_id, seq, ts, payload`                                                                                                                   | 不变                                                                 |
| `session_queue`             | steering 与排队消息                                                                                                                              | 不变（去掉身份列）                                                   |
| `permission_rules`          | `scope(global/project/session), owner_id, effect, action, resource, position`                                                                    | 见 §6                                                                |
| `tool_calls`                | `session_id, project_id, tool, action, resource, risk, decision, decided_by, status, output_summary`                                             | 去掉 `workspace_id / user_id / profile_id`；仍追加式                 |
| `usage_records`             | `session_id, project_id, model, input / output / cache_read / reasoning_tokens, cost`                                                            | `cost` 由 K-136 加入                                                 |
| `memories` + `memories_fts` | `scope(global/project), project_id, content, tags, source, status, 来源会话与条目, confirmed_at`                                                 | `CHECK`：global 层 `project_id` 为空，project 层不为空               |
| `plugins`                   | `id, version, manifest_json, granted_caps, enabled, config_json`                                                                                 | 合并原 `plugin_enablement`                                           |
| `plugin_kv`                 | `plugin_id, key, value`                                                                                                                          | 去掉 `workspace_id`                                                  |
| `credentials`               | `id, kind(password/device), secret_hash, label, expires_at, revoked_at`                                                                          | 瘦身版，见 §2                                                        |
| `schema_migrations`         | `version`                                                                                                                                        | 不变                                                                 |

约定：时间戳 unix 毫秒；ID 为 UUIDv7 字符串；会话文本以 JSON 存 `payload`。

## 9. 现状：哪些代码和表会被删除

现有代码仍是多用户模型，下表是移除范围，各任务详见 [TASKS.md](plan/TASKS.md) M3.5。

| 位置                                  | 删除或改造的内容                                                                                                                                                                                                                                                                                                                           | 任务         |
| ------------------------------------- | ------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------ | ------------ |
| `kith-store` 迁移 `0001_init.sql`     | 表 `workspaces`、`users`、`profiles`、`audit_log`、`scheduled_tasks`、`plugin_enablement`；触发器 `users_keep_one_admin_*`、`users_personal_*`、`workspaces_kind_upgrade_only`；所有表的 `workspace_id / user_id / profile_id` 列和复合外键；`memories` 的三层 `CHECK`                                                                     | K-120、K-159 |
| `kith-store` 仓库层、目录布局         | `&Principal` 参数、`ensure_personal_principal`、`resolve_locales`、用户和 profile 的增删改、角色与 kind 校验、`isolation_rules`、审计事件写入、`data/users/…` 布局                                                                                                                                                                         | K-121        |
| `kith-protocol`                       | `model.rs`（`Workspace`、`WorkspaceKind`、`WorkspaceCapabilities`、`WorkspaceSettings`、`SharedMemoryConfirmation`、`Role`、`User`、`Profile`、`Principal`）、`authz.rs`、`profile.rs` 里的模板与 profile 权限、`plugins::plugin_effective`、`audit.rs` 的管理事件、`schedule.rs`、`WorkspaceId / UserId / ProfileId`、`locale` 的多级解析 | K-122        |
| `kith-core`                           | `SessionState.identity`、`ToolAudit` 的身份参数、记忆上下文里的 workspace / user / profile、会话创建对 profile 的依赖                                                                                                                                                                                                                      | K-123        |
| `kithd`                               | `RequestPrincipal`、启动时创建 personal 工作区、会话请求和快照里的 `profile_id`、`/v1/profiles`、插件路由里的 `ManageWorkspace` 等授权检查                                                                                                                                                                                                 | K-124        |
| `kith` CLI、`kith-client`             | `--profile` 等参数和对应请求字段                                                                                                                                                                                                                                                                                                           | K-125        |
| `kith-ui`、`kith-desktop`、`kith-web` | 界面里的 profile 概念（设置页「恢复 profile 默认」、记忆抽屉的 profile 层、会话和事件里的 `profile_id`）                                                                                                                                                                                                                                   | K-126        |
| 记忆（store、plugin-api、协议、工具） | 三层改两层；`MemoryScope`、`MemoryContext`、`MEMORY.md` 的三套路径、确认策略                                                                                                                                                                                                                                                               | K-127        |
| `kith-i18n`                           | `templates.ftl` 和模板本地化函数、profile 与 workspace 相关文案                                                                                                                                                                                                                                                                            | K-129        |

仍有价值、保留的部分：复合外键之外的完整性约束（追加式 `tool_calls` 触发器、`usage_records` 不可改）、`StoreHandle` 写线程、事件序号与 `session_events`、FTS5 记忆检索、Cookie 会话与 CORS 白名单。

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

### 旧决定项的去向

| 旧编号 | 原内容                                   | 现状                                                                      |
| ------ | ---------------------------------------- | ------------------------------------------------------------------------- |
| D1     | 角色只有 admin / member                  | 作废：没有角色                                                            |
| D2     | 管理员不能读成员的会话与私有记忆         | 作废：只有一个用户                                                        |
| D3     | 共享记忆由提议者或管理员确认             | 作废：改为 owner 确认，见 §5（Q10 修订）                                  |
| D4     | Profile 配置库为准、磁盘镜像             | 作废：改为 `config.toml` 为准（建议，待确认），见 §7                      |
| D5     | 文件隔离是纵深防御，真隔离靠沙箱         | 作废：没有多用户隔离；沙箱（K-097–K-099）仍做，目的改为约束 agent 的 bash |
| D6     | 定时任务无头模式用 `dont_ask`            | 定时任务插件回来时沿用                                                    |
| D7     | 记忆 FTS 用 `trigram`，短查询退化 LIKE   | 保留                                                                      |
| D8     | 首个发布版前原地改 `0001_init.sql`       | 保留；K-120 准备草案，K-159 原地替换迁移                                  |
| D9     | 不支持一人多 workspace（Q6）             | 作废：没有 workspace                                                      |
| D10    | 新增 personal 工作区，可升级为 household | 作废                                                                      |
