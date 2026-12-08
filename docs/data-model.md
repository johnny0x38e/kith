# Kith 数据模型（已决定部分的落地设计）

> 状态：Q2（数据模型）已决定，本文是落地设计；代码在 `kith-protocol`（serde 结构、`authz`、`locale`、模板）、`kith-store`（迁移、仓库层、目录布局）。
> 与 `docs/architecture.md` §11–§13 保持一致；冲突时以本文为准。

## 1. 一句话概括

```
Workspace (kind: personal | household | team)  租户根；默认语言、共享记忆确认策略
 └─ User (role: admin | member)                安全边界；用量按人；工具运行按人隔离
     └─ Profile (由模板创建)                    人格/提示词、启用的插件、权限、模型、记忆偏好、语言覆盖
```

**首次启动默认 `kind = personal`**（`WorkspaceKind::DEFAULT`）：恰好一个用户，且必须是 admin。需要加人时，由 admin 原地升级为 household（不迁移数据）。

- 所有业务行都带 `workspace_id`，用户私有的行再带 `user_id`；仓库层每个方法都收 `&Principal`，查询强制过滤。
- **隔离不只靠应用层 `WHERE`**：外键是复合的（`sessions → profiles` 用 `(workspace_id,user_id,profile_id)`，`scheduled_tasks`、`memories` 同理），数据库本身拒绝「别人的 profile 挂到我的 session」这类跨租户/跨用户写入。
- 不做（本期）：SSO、细粒度 RBAC、按人计费。用量按人**记录**（`usage_records`），但没有价格/配额逻辑。

## 2. 角色与授权（`kith_protocol::authz`，纯函数，kithd 与客户端共用）

只有两种角色：`admin`、`member`。原先草案里的 owner / restricted 删除：「孩子」靠 **模板（`kids_homework`：Plan 模式、deny 联网）+ `profiles.locked`（管理员锁定，成员不可改）** 表达。每个 workspace 至少有一个未禁用的 admin（触发器保证）。

| 操作                                       | admin                      | member           |
| ------------------------------------------ | -------------------------- | ---------------- |
| 工作区设置、插件安装、workspace 级规则     | ✔                          | ✘                |
| 创建/改角色/禁用用户                       | ✔                          | ✘                |
| **定时任务**增删改（任务属于某个 profile） | ✔                          | ✘（可读自己的）  |
| 创建自己的 profile                         | ✔                          | ✔                |
| 改 profile 配置                            | 任何人的（含已锁定）       | 仅自己的且未锁定 |
| 锁定/解锁 profile                          | ✔                          | ✘                |
| 改用户偏好（显示名、语言）                 | 任何人                     | 仅自己           |
| 读会话、User/Profile 层记忆、用量明细      | **仅本人（admin 也不行）** | 仅本人           |
| 提议 Workspace 共享记忆                    | ✔                          | ✔                |
| 确认共享记忆                               | 见 §5                      | 见 §5            |
| 读工具调用审计                             | 全员                       | 仅自己           |

「家庭级配置与定时任务只有管理员能改」= 上表第 1、4 行。管理员可以管配置、看审计元数据，但**读不了别人的会话和私有记忆**（决定项 D2）。

### 2.1 个人模式（`kind = personal`，已决定，2026-12-06）

单用户工作区，语义如下：

- **恰好一个用户，角色必须是 admin。** 仓库层拒绝第二个用户和 `member` 角色；schema 触发器同样拒绝（即使绕过仓库、直接写 SQL）。
- **Workspace 记忆层照常保留**，写入仍由本人确认（与 household 相同，`shared_memory_confirmation = author`）。以后升级为家庭时，这些共享条目无需迁移即可被新成员检索。
- **成员管理对 UI/API 隐藏**：纯函数 `WorkspaceKind::capabilities()` 返回 `{ manage_members: false, upgrade_to_household: true }`。授权（`authz`）仍按角色判断；仓库在 `create_user` / `set_user_role` 上再按 kind 拦截。
- **原地升级为 household**：仅 admin 可操作（`Action::UpgradeWorkspaceKind`），写审计事件 `workspace.kind_upgrade`（from/to），**不迁移数据、不改 settings**（确认策略保持 `author`，与新建 household 的默认一致）。升级后 `capabilities.manage_members` 变为 true，即可添加成员。
- **不允许直接升级为 team，也不支持任何降级**（个人 ↛ team、household ↛ personal、team ↛ household 等）。schema 触发器只允许 `personal → household` 这一条 kind 变更。理由见 §9 的建议。
- 首次启动默认创建 personal workspace。

## 3. 语言（locale）与解析优先级

`locale` 字段：`workspaces.settings.default_locale`（默认语言）、`users.locale`（个人偏好，可空）、`profiles.config.locale`（覆盖，可空）。取值目前为 `en`、`zh-CN`（DB 里有 CHECK；新增语言 = 加一行 CHECK 的迁移 + 加资源）。输入会被 `normalize_locale` 归一（`zh_CN.UTF-8`、`zh-Hans`、`en-US` 等）。

| 用途                                                 | 优先级（高→低）                                       |
| ---------------------------------------------------- | ----------------------------------------------------- |
| **内容语言**（agent 回复语言、系统提示词、模板文本） | 请求显式指定 > Profile > User > Workspace 默认 > `en` |
| **界面语言**（客户端文案、kithd 错误消息）           | 请求显式指定 > User > Workspace 默认 > `en`           |

Profile 的语言只影响 agent 说话的语言，不改变界面语言（用户的界面语言是个人偏好）。实现：`kith_protocol::locale::{resolve_content_locale, resolve_ui_locale, from_accept_language}`；仓库层 `resolve_locales(principal)` 一次取齐。

## 4. SQLite 与文件各放什么

**原则：所有「行」的事实来源是 SQLite；文件目录只放「不适合进行」的东西，以及 profile 配置的人类可编辑镜像。**

| 数据                                                         | 存放                                                                    | 说明                                                       |
| ------------------------------------------------------------ | ----------------------------------------------------------------------- | ---------------------------------------------------------- |
| workspace / user / profile 元数据、角色、锁、语言            | SQLite                                                                  | 复合外键、触发器保证不变量                                 |
| **Profile 配置**（人格、插件开关、权限模式、模型、记忆偏好） | SQLite `profiles.config_toml`（TOML 文本）+ 磁盘镜像 `config.toml`      | 见下「冲突与推荐」                                         |
| 权限规则                                                     | SQLite `permission_rules`（`origin`: user/admin/template/isolation）    | 模板规则落库时 origin=template，可审计、可撤               |
| 会话、条目（entries）                                        | SQLite                                                                  | 追加式树；FTS 后续                                         |
| 三层记忆                                                     | SQLite `memories`（带来源/确认列）+ FTS5（`trigram`，支持中文子串检索） | `memory/` 目录只放附件/大文本溢出/导出                     |
| 定时任务                                                     | SQLite `scheduled_tasks`                                                | 不放插件 KV：归属与「仅管理员可改」需要在 schema 层保证    |
| 工具调用记录                                                 | SQLite `tool_calls`（追加式，完成一次后不可改）                         |                                                            |
| 管理/安全事件审计                                            | SQLite `audit_log`（追加式）                                            | 两张审计表都**不加外键**，删用户/会话后仍保留              |
| 用量                                                         | SQLite `usage_records`（追加式，按用户）                                |                                                            |
| 插件在 workspace / user 级的可用性                           | SQLite `plugin_enablement`（scope 仅 workspace/user）                   | **每个 profile 的启用清单在 profile 配置里**（allow-list） |
| 密钥（API key）                                              | 系统钥匙串 / `0600` 文件，**不入 SQLite、不入 config.toml**             | 配置里只引用环境变量名（如 `DEEPSEEK_API_KEY`）            |
| 附件、导出、用户文件、会话工作目录                           | 文件系统                                                                | 见下目录树                                                 |

### 目录布局（`kith_store::layout::DataLayout`）

对最初草案（`data/household/…`）的调整：**`data/workspace/`**（通用命名，team 也适用）。

```
<KITH_HOME>/
  kith.db                                  SQLite（WAL）
  data/
    workspace/                               工作区共享（附件、共享记忆的附件/导出）      0700
    users/<user_id>/                         每用户一个根                                0700
      memory/                                User 层记忆的附件/导出
      files/                                 该用户工具运行的工作区（文件隔离的 allow 根）
      profiles/<profile_id>/
        config.toml                          Profile 配置镜像（见下）
        memory/                              Profile 层记忆附件/导出
        sessions/<session_id>/               会话工作目录、附件
```

- 目录名是**不可变 ID**（不是显示名），且必须通过 `safe_segment` 校验（拒绝 `..`、分隔符、空串等），改名不搬目录。
- 隔离规则 `isolation_rules(principal)`：对其他用户的 `data/users/*` 生成 deny 规则，叠加在权限引擎的「deny 优先」上。**这只是纵深防御**：bash 命令只在命令行里出现该路径时才会被拦住，真正的隔离是 M3 的 OS 沙箱/每用户子进程（决定项 D5）。

### 冲突与推荐

1. **草案把 `config.toml` 放磁盘，而 0001 迁移里 profile 配置在库里。**
   推荐：**库为准，磁盘为镜像（写穿）**。每次 `update_profile_config` 在一个事务里写库并原子替换 `config.toml`。手工改了文件后，需显式 `import_profile_config`：校验 schema、检查是否锁定、`config_version` +1 后才生效。好处：一致性、审计、乐观并发（`expected_version`）；代价：热改文件不会自动生效（避免「改个文件就绕过锁/审计」）。
2. **草案把记忆放目录，而迁移里有 `memories` 表。** 推荐：行进库（要 FTS、确认状态、来源、复合外键），目录只放附件。
3. **`plugin_enablement` 与「每 profile 的插件」重叠。** 推荐：workspace/user 层表示「可用」，profile 的 `plugins` allow-list 表示「启用」，二者取交集（`plugin_effective`）。
4. **迁移直接改了 `0001_init.sql`**：项目未发布、没有任何已应用的库。**首个版本发布后迁移只追加**（决定项 D8）。

## 5. 三层记忆与共享层的确认

| 层                | 谁可读              | 写入                                                                                |
| ----------------- | ------------------- | ----------------------------------------------------------------------------------- |
| Profile           | 该 profile 所属用户 | 用户或该 profile 的 agent                                                           |
| User              | 仅本人              | 同上                                                                                |
| Workspace（共享） | 工作区全员          | **显式写入 + 用户确认 + 记录来源**；按需检索（`search_memories`），不整体塞进提示词 |

- 共享层写入永远先是 `pending_review`，确认后才 `active`（`CHECK` 保证：workspace 层 active 必有确认人/时间）。**确认策略**由 `WorkspaceSettings.shared_memory_confirmation` 决定：personal 与 household 默认 `author`（提议者自己确认即可，管理员也可确认），team 默认 `admin`（只有管理员确认）。
- 来源 `MemoryProvenance`：`source`（user_said/agent_proposed/import…）、提议者 user/profile/session、时间、确认人、确认时间。
- 私有层：agent 的提议默认 `pending_review`，profile 开启 `auto_adopt` 后直接 active（私有层只能由所有者本人写，`CHECK` 保证）。
- 检索顺序：Profile > User > Workspace（窄层覆盖宽层）；FTS5 `trigram` 分词使中文可检索，**FTS 查询需 ≥3 个字符**，更短的（如两字中文词）自动退化为 `LIKE`（通配符按字面处理）（决定项 D7）。

## 6. 模板（`kith_protocol::profile::builtin_templates`）

模板 = 一份预置的 `ProfileConfig` + 权限规则 + `locked` 初值。创建 profile 时拷贝（之后与模板脱钩，只记 `template_id`）。

| id                 | 名称         | 插件                                                                                   | 权限               | 其他                                                  |
| ------------------ | ------------ | -------------------------------------------------------------------------------------- | ------------------ | ----------------------------------------------------- |
| `daily_assistant`  | 日常助手     | 仅 `builtin.memory`；**`builtin.coding`、`builtin.shell`、`builtin.scheduler` 均关闭** | Manual             | 家庭默认                                              |
| `coding_assistant` | 编码助手     | `builtin.coding`、`builtin.shell`、`builtin.memory`（scheduler 关）                    | Manual             | 编码工具是**每 profile 的插件**                       |
| `office_assistant` | 办公助手     | `builtin.memory`、`builtin.scheduler`                                                  | Manual             |                                                       |
| `kids_homework`    | 儿童作业辅导 | 全部关闭（含记忆）                                                                     | Plan；deny `net.*` | `locked=true`，仅管理员可改；不读 User/Workspace 记忆 |

模板的名称/描述/人设文本由 `kith-i18n` 按语言提供（见 architecture.md §18）；行为部分（插件、权限、锁）不随语言变化。内置工具到插件的映射：`plugin_for_builtin_tool`（read/write/edit/glob/grep → `builtin.coding`，bash → `builtin.shell` 等）；`ProfileConfig::allows_tool` 在下发工具列表时过滤。

## 7. 定时任务

`scheduled_tasks`：属于某个 profile（复合外键 `(workspace_id,user_id,profile_id)`），`schedule` 为 `cron | once | every`，`enabled`、`next_run_at`、`last_run_at`。**只有 admin 能增删改**；成员可读自己的。无头执行使用 `dont_ask` 权限模式：未预先批准的操作直接拒绝，不卡死（沿用 §7 的 `DontAsk`）。任务以所属 profile 的身份执行，产生的工具调用同样落审计。

## 8. 工具调用审计

- `tool_calls`：每次工具调用一行 —— 谁（`user_id`）、哪个 profile、哪个 session、什么工具/动作/资源、风险级别、决定（allow/deny）、**谁决定**（规则/模式/人工）、状态（pending→ok/error/denied/interrupted）、输出摘要。触发器：不可删除；只能「完成一次」（pending 才可更新，且不可改身份列）。进程崩溃遗留的 pending 由 `reconcile_abandoned_tool_calls` 标为 interrupted。
- `audit_log`：管理/安全类事件（建用户、改角色、改配置、共享记忆确认、锁定…），事件名常量在 `kith_protocol::audit::events`。追加式。
- 接入：`kith_core::audit::ToolAudit`（`begin`/`finish`）由 agent 在 `execute` 内调用（allow 与 deny 都记录）；`SessionState.identity` 为空（单机 demo）则不记。子 agent 继承父会话身份。**目前只有内存实现（`MemoryAudit`）；Store 版适配器未写**（`rusqlite::Connection` 非 `Sync`，需要一个专用写线程/通道，列入 M1）。
- 可升级为正式审计日志：保留期、导出、哈希链可在不改表结构的前提下追加。

## 9. 决定记录

### 已决定（2026-12-06，Johnny）

| #   | 决定                                                                          | 落地                                                               |
| --- | ----------------------------------------------------------------------------- | ------------------------------------------------------------------ |
| D1  | 角色只有 admin / member，「孩子」用模板 + 锁定表达                            | 已实现。如以后需要「受限成员」作为一等角色再加。                   |
| D2  | 管理员**不能**读成员的会话与私有记忆（只能管配置/看审计元数据）               | 已实现。若 team 场景需要合规可读，应走显式「审计导出」而不是默认。 |
| D3  | household（及 personal）的共享记忆由**提议者自己确认**，team 由**管理员确认** | 已实现，可按 workspace 调整 `shared_memory_confirmation`。         |
| D4  | Profile 配置：库为准 + 磁盘镜像，手改文件需显式 import                        | 见 §4。                                                            |
| D5  | 文件隔离目前是规则级纵深防御，真正的隔离是 M3 沙箱                            | 沙箱前，多用户 team 不应给非 admin 开放 shell。                    |
| D10 | 新增 `personal` 工作区；首次启动默认；可原地升级为 household；不支持降级      | 见 §2.1。                                                          |

### 建议（待确认）与未决项

**不建议允许 personal 直接升级为 team。** 只开放 `personal → household`：

1. Team 的默认确认策略是 `admin`，与 personal/household 的 `author` 不同。原地升级「不迁移数据、不改 settings」会让一个 team 工作区带着 household 的确认策略；若升级时偷偷改 settings，又是一次静默的策略变更。两种都不干净。
2. Team 意味着多用户隔离与更严的插件/shell 策略（Q9）。从「只有我」一步跨到 team，跳过了「先加人」这个家庭场景，安全姿态变化过大。
3. 需要 team 策略的用户可以先升级为 household（一键、无数据搬迁），再走以后单独提供的 `household → team` 升级（那次可以明确提示「确认策略将变为管理员确认」等差异）。本期不实现 household → team。

其余未决：

| #   | 决定                                                         | 当前实现 / 推荐       |
| --- | ------------------------------------------------------------ | --------------------- |
| D6  | 定时任务无头模式用 `dont_ask`                                | 已按此实现            |
| D7  | 记忆 FTS 用 `trigram`（中文友好），短查询退化为 LIKE         | 未来可换 jieba 类分词 |
| D8  | `0001_init.sql` 已原地修改（未发布）；首个发布版起只追加迁移 |                       |
| D9  | 一人多 workspace（Q6）仍不支持；表结构可后加 `accounts`      |                       |
