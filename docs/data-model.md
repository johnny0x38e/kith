# Kith 数据模型

本文描述 Kith 的数据模型、目录布局、SQLite 表结构、配置文件与客户端界面偏好。系统架构见 [`architecture.md`](architecture.md)，鉴权细节见 [`auth.md`](auth.md)。

## 1. 一句话概括

```
Owner
 ├─ 全局：config.toml（人设、模型、限额、记忆偏好）、provider 与密钥、全局记忆、全局权限规则
 ├─ 无项目会话（工作目录 `<KITH_HOME>/workspace`）
 └─ Project（按 Git 根登记；非 Git 目录按工作目录登记）
  ├─ 项目记忆、项目权限规则
  └─ Session（含 subagent 子会话；entries 追加式树）
```

- **记忆两层**：全局、项目。
- 全局层的权限规则和记忆不挂在任何项目下（权限规则 `scope = 'global'` 且 `scope_id` 为空，记忆的 `project_id` 为空）。
- 保存的数据：会话与事件、权限规则、工具调用记录、用量、记忆、插件。

## 2. 鉴权与身份

一个请求要么带着 owner 的凭据，要么被拒绝。请求怎么校验见 architecture §13，操作步骤见 [`web.md`](web.md)，全部鉴权机制见 [`auth.md`](auth.md)。

| 凭据                                    | 用途                                   |
| --------------------------------------- | -------------------------------------- |
| `<KITH_HOME>/credentials/token`（0600） | 本机 CLI、桌面端的 Bearer token        |
| 会话 Cookie                             | 浏览器用 token 换取，12 小时，重启失效 |
| owner 口令（argon2id）                  | Web 远程登录                           |
| 设备令牌                                | 手机、笔记本等远程设备，可单独撤销     |

口令哈希（Argon2id）和设备令牌哈希（SHA-256）放在 `credentials` 表（`kind` 为 `password` 或 `device`），见 §8。一次性登录码的 SHA-256 摘要和有效期保存在 `kithd` 进程内存，重启失效，详见 [auth.md §9](auth.md#9-一次性登录码与管理权限)。

## 3. 语言（locale）

界面语言是客户端本地偏好，Desktop 存在 `<KITH_DATA_HOME>/state/desktop/ui.json`，Web 存在浏览器 `localStorage` 的 `kith.ui-prefs`；不设置时跟随系统。服务端不保存语言设置，`config.toml` 不含 `locale` 字段。agent 系统提示词和插件提示词一律用英文组装，提示词要求模型用用户书写所用的语言回复。

| 用途                                  | 优先级（高→低）                                                                  |
| ------------------------------------- | -------------------------------------------------------------------------------- |
| **界面语言**（桌面和 Web 客户端文案） | `KITH_LOCALE` 或请求显式指定 > 客户端本地界面语言 > 操作系统 / 浏览器语言 > `en` |
| **CLI 语言**（`kith` 命令行文案）     | `--locale` 或 `KITH_LOCALE` > `LC_ALL` / `LANG` > 操作系统语言 > `en`            |

桌面端的系统语言读操作系统设置，不只看 `LANG` / `LC_ALL`，从 Dock、Finder、开始菜单启动也生效。Web 端读浏览器语言。颜色模式 `color_mode`（`system` / `light` / `dark`，缺省 `system`）等界面偏好也保存在客户端本地，跟随时监听系统外观；Web 用 `prefers-color-scheme`。

内容语言在创建会话时写入配置快照，恢复会话后继续使用，显式请求可覆盖 owner 设置。各端怎么取语言见 architecture §18。

## 4. SQLite 与文件各放什么

**原则：所有「行」的事实来源是 SQLite；文件只放不适合进行的东西，以及可手改的配置和记忆镜像。**

| 数据                                  | 存放                                                                                                            | 说明                                                                                                                                                                                                                                                                                                |
| ------------------------------------- | --------------------------------------------------------------------------------------------------------------- | --------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| 项目                                  | SQLite `projects`                                                                                               | 按 Git 根登记，非 Git 目录按工作目录登记                                                                                                                                                                                                                                                            |
| 会话、条目（entries）、事件、排队消息 | SQLite                                                                                                          | 追加式树；`session_events` 供 SSE 补发；`session_queue` 存 steering；图片附件以 base64 写在消息的 `image` 内容块和队列的 `images` JSON 中，不单独落文件                                                                                                                                             |
| 权限规则                              | SQLite `permission_rules`（scope：global / project / session）                                                  | 见 §6                                                                                                                                                                                                                                                                                               |
| 工具调用记录                          | SQLite `tool_calls`（追加式，完成一次后不可改）                                                                 | 唯一的行为记录                                                                                                                                                                                                                                                                                      |
| 用量                                  | SQLite `usage_records`（追加式）                                                                                | 每次模型响应写入，含 token 与费用；支持会话 / 项目 / 总体汇总                                                                                                                                                                                                                                       |
| 记忆                                  | SQLite `memories` + FTS5（`trigram`）+ 两份 `MEMORY.md` 镜像                                                    | 见 §5                                                                                                                                                                                                                                                                                               |
| 插件                                  | SQLite `plugins`（manifest、已授予能力、全局开关）、`plugin_kv`、`project_plugin_overrides`（按项目的开关覆盖） | 开关见 §6.1                                                                                                                                                                                                                                                                                         |
| **owner 配置**                        | **文件 `config.toml` 为准**                                                                                     | 见 §7                                                                                                                                                                                                                                                                                               |
| provider 配置                         | `providers.toml`                                                                                                | 密钥不进 SQLite、不进配置文件；API key 存 `credentials/api-keys.toml`（0600）或环境变量，ChatGPT OAuth 注册与令牌存 `credentials/oauth/openai.json`（0600）                                                                                                                                         |
| 附件、大输出、导出                    | 文件系统                                                                                                        | 目录见下；`projects/<id>/sessions/<sid>/shell.log` 追加后台 shell 超出内存窗口的输出（所有者可读 0600，单会话最多 16 MiB 且跨重启累计，写入前脱敏，删会话时清理），其余超长工具输出落系统临时文件；后台 shell 的状态和最近 30,000 字符输出只在 kithd 内存中（已结束任务保留最近 64 个），不写数据库 |

### 目录布局

运行 `kith paths` 查看当前实例的实际路径。CLI、桌面端和 kithd 通过 `kith-paths` 解析两个目录。用户目录默认是主目录下的 `.kith`。应用数据目录按平台选择。

| 平台    | 默认应用数据目录                                                              |
| ------- | ----------------------------------------------------------------------------- |
| macOS   | `~/Library/Application Support/Kith/`                                         |
| Linux   | `$XDG_DATA_HOME/kith/`，变量未设、为空或为相对路径时用 `~/.local/share/kith/` |
| Windows | `%LOCALAPPDATA%\\Kith`，未设置时用 `%USERPROFILE%\\AppData\\Local\\Kith`      |

用户目录优先取 `--home`，其次取 `KITH_HOME`。应用数据目录优先取 kithd 的 `--data-home`，其次取 `KITH_DATA_HOME`。只显式指定用户目录时，应用数据放在其下的 `data/`，即使指定的路径恰好是默认用户目录。安装用户服务时会把两条路径写入启动参数。

```text
<KITH_HOME>/
  config.toml                     用户偏好
  providers.toml                  服务商及模型配置
  mcp.json                        全局 MCP 服务
  credentials/
    token                         本机 Bearer 令牌
    api-keys.toml                 API key 和命名凭据
    oauth/<provider_id>.json      OAuth 注册信息和令牌
    remote/services/<service_id>.json  Desktop 保存的某台远程服务的地址及设备令牌
  memory/MEMORY.md                全局记忆镜像
  projects/<project_id>/
    memory/MEMORY.md              项目记忆镜像
    sessions/<session_id>/shell.log  后台 shell 超出内存窗口的输出（只追加、0600、单会话最多 16 MiB 跨重启累计，删会话时清理；会话无项目时在 <KITH_HOME>/sessions/<session_id>/shell.log）
  tmp/                            Windows OS 沙箱私有临时目录（替代共享 %TEMP%，子进程 TEMP/TMP 指向此处）
  workspace/                      无项目会话工作目录
  skills/                         全局技能
  agents/                         自定义子 Agent
  commands/                       自定义斜杠命令
  plugins/<plugin_id>/plugin.toml 普通插件清单
  tls/                            可选的 cert.pem、key.pem，支持软链接

<KITH_DATA_HOME>/
  database/kith.db                SQLite，WAL 和 SHM 文件与数据库同目录
  state/desktop/window.json       窗口位置、尺寸、最大化和全屏状态
  state/desktop/servers.json      Desktop 保存的远程服务列表：id、名称、地址；不含令牌
  state/remote.json               本机受管远程入口：是否开放、是否重启后恢复、HTTP 或 HTTPS
  state/desktop/ui.json           Desktop 的界面偏好
  state/service/com.github.johnny0x38e.kithd.plist  macOS 手动启动所用的服务定义
  state/service/kithd-task.xml    Windows 计划任务定义
  cache/models/<provider_id>.json 聚合和自定义服务商模型列表
  cache/models/oauth/openai.json  ChatGPT 订阅模型列表
  cache/updates/                  已下载并校验的更新包缓存
  logs/kithd.log                  滚动日志
  logs/bootstrap.log              后台启动输出
  logs/desktop.log                桌面端进程自身的滚动日志
  run/kithd.pid                   守护进程 PID
  run/oauth/<provider_id>.lock    OAuth 并发刷新锁
  web/                            可选的 Web 静态资源
```

- 各目录按需创建。凭据以明文保存在本机，Unix 目录权限为 0700，文件权限为 0600。Windows 在凭据目录移除继承的访问权限，并授予当前用户完全控制权。不要把凭据、TLS 私钥或工作区内容提交到版本库。
- 桌面端验证远程连接成功后分别保存偏好和设备令牌。只在两份记录的地址相同时使用令牌。切回本机仍保留上次远程地址。退出桌面端后可删除这两份记录，撤销设备还需在服务端操作。
- 删除窗口状态文件可恢复默认窗口大小和位置。备份会话历史要同时备份应用数据目录中的 SQLite 数据库，运行中不能只复制主数据库文件。
- MCP 服务器统一在全局 `<KITH_HOME>/mcp.json` 中维护（见[架构 §9.4](architecture.md#94-mcp)），项目内仅保存开关覆盖。项目记忆镜像保存在用户目录，不写进代码仓库。
- 通过 `POST /v1/sessions/{id}/upload` 上传的文档保存在会话工作目录的 `.kith/uploads/`（同名加 `-1`、`-2` 后缀），输入框用 `@<相对路径>` 引用它们。上传文件是未跟踪文件，会出现在「变更 / 文件」面板里，但不属于本回合的改动。

## 5. 记忆：全局 + 项目

| 层       | 谁可读         | 写入                     | 典型内容                                   |
| -------- | -------------- | ------------------------ | ------------------------------------------ |
| **全局** | 所有项目的会话 | owner 或 agent（经确认） | 个人偏好、常用工具、跨项目的习惯、固定约定 |
| **项目** | 该项目的会话   | owner 或 agent（经确认） | 项目约定、架构决定、踩过的坑、常用命令     |

- 检索顺序：**项目 > 全局**（窄层覆盖宽层）。按需检索（`search_memories`），不整体塞进提示词。FTS5 `trigram` 使中文可检索，查询需 ≥3 个字符，更短的退化为 `LIKE`。
- 来源 `MemoryProvenance`：`source`（user / agent / import）、来源会话和条目、备注、时间；确认只记时间。
- **生效策略**：`[memory] write_mode` 为 `ask`（默认）、`auto` 或 `off`。自动提取在回合结束和压缩前进行，可新增、按旧条目 ID 更新或删除。`ask` 时先在对话里列出变更，确认后才写入；`auto` 直接写入；`off` 时自动提取和 `memory.remember` / `update` / `forget` 都不写入。设置页里的手动编辑和删除不受这三档影响。
- 两份 `MEMORY.md`（全局、每个项目一份）是数据库的写穿镜像，手改文件后自动同步。
- `memory.*` 工具的 `scope` 参数只有 `global`、`project`。`MemoryContext` 由宿主按当前会话的项目填充，插件无法自选。
- 与项目指令文件区分：`AGENTS.md` / `CLAUDE.md` 随代码仓库走（只读这两份文件，不引入 `KITH.md`）；记忆是随你和项目走、存在 `KITH_HOME` 里的事实。
- **开关**：全局开关是 `config.toml` 的 `[memory] global`，默认开，全局设置只管全局记忆（开关，以及查看、编辑、删除）。项目记忆开关是 `projects.memory_enabled`，默认开；「是否使用全局记忆」是 `projects.use_global_memory`，空值跟随 `memory.global`。会话开始时把生效的两层记在 `sessions.memory_project` 和 `memory_global`，之后改开关只影响新会话。插件页的记忆一项和 `kith memory on|off`（`--project` 只改当前目录所在项目的记忆开关）读写同一组字段。

## 6. 权限规则的作用域

规则分层 **global < project < session**。

- `permission_rules.scope` 取 `global`、`project`、`session`；`scope_id` 对应项目 ID 或会话 ID（global 为空）。
- 「设置 → 权限」新建的规则写入全局层（`scope = 'global'`、`scope_id` 为空）；项目详情「权限」页签新建的规则写入该项目层（`scope = 'project'`、`scope_id` 为项目 ID）；表单可以一次填写多行「动作 + 匹配内容」，每行保存为一条规则，共用同一效果。编辑已有规则保留其原作用域。
- 「总是允许」由客户端选择 scope 和 pattern，kithd 写入对应层；桌面和 Web 的审批卡片直接平铺「总是允许（仅会话）」和「总是允许（本项目）」两个操作，CLI 默认本项目、仍可选全局。
- deny 绝对优先、同层后写者优先的评估顺序见 architecture §7.2。
- kithd 在权限判断前读取适用的规则。编辑保留 `id` 和 `created_at`，按目标作用域内最新写入的顺序匹配。相同作用域、对象、效果、动作和资源的重复提交会被拒绝。接口见 [reference](reference.md)。

### 6.1 插件与 skills 开关的存储

行为见 [architecture §9.3](architecture.md#93-插件开关与按需加载)。这里只记录存储位置：

- **全局开关**：`plugins.enabled` 可空：NULL = 不设置（插件关闭），0 / 1 = 显式关 / 开。
- **项目覆盖**：`project_plugin_overrides(project_id, plugin_id, enabled)`，行不存在 = 不设置，删项目或插件时级联删除。没有会话级覆盖。
- **项目声明的 MCP server**：声明留在项目目录，开关仍存 `project_plugin_overrides`。
- **skills 开关**：存 `skill_overrides(project_id NULL = 全局, name, enabled)`。项目行覆盖全局行，行不存在时按默认启用；关闭的 skill 不进入索引。
- `builtin.memory` 不进这套开关，见 §5。
- **界面**：设置页的技能与插件都是二态开关，显示生效值；拨到与继承值不同的值写覆盖、拨回继承值即清除覆盖（回到跟随上一层）。存储仍是上面的覆盖层，`kith skill enable/disable/reset` 与 HTTP 接口语义不变。

## 7. owner 配置（`config.toml`）

| 段            | 内容                                                                                                                                                                                                                                                       |
| ------------- | ---------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| `proxy_url`   | 当前 `kithd` 的出站代理 URL；缺省或留空使用 HTTP 客户端默认代理发现，不等于强制直连。手动值支持 `http`、`https`、`socks5`、`socks5h`，禁止 URL 中含用户名或密码（包括空 userinfo）。作用范围和安全边界见 [architecture §19](architecture.md#16-安全边界)。 |
| `persona`     | 附加到系统提示词的自定义说明（原样，不翻译）                                                                                                                                                                                                               |
| `model`       | 默认模型 `default`、按模型保存的 `thinking`、能力和启用状态 `overrides`、压缩摘要模型 `compaction_model`、标题模型 `title_model`、Auto 越界复核分类器模型 `classifier_model`（两者留空均使用会话主模型）                                                   |
| `limits`      | 步数、token、费用、墙钟上限（`RunLimits`）                                                                                                                                                                                                                 |
| `memory`      | `global`（全局记忆开关，默认开）、`recall_limit`（每次注入的记忆条数上限，默认 8）、`write_mode`（`ask` 默认 / `auto` / `off`）                                                                                                                            |
| `permissions` | 默认权限模式：`ask`（请求批准）、`auto`（自动，缺省）或 `beast`（Beast）；含义见 [architecture §7.2](architecture.md#72-权限模式与审批)                                                                                                                    |
| `sandbox`     | `enabled`（缺省 true）、`network`（`restricted` 或 `enabled`，缺省 enabled）。项目覆盖见 `projects.sandbox_override`。Beast 不改写沙箱设置                                                                                                                 |
| `web_fetch`   | `allowlist_enabled`（默认关，关闭时允许任何公网主机）、`allowed_domains`（开启白名单时允许抓取的域名列表，精确主机如 `docs.rs` 或通配 `*.rust-lang.org`）；回环、内网、链路本地和云元数据地址始终拒绝。同一白名单也过滤 `web_search` 的结果 URL            |

### 客户端界面偏好

界面偏好属于当前设备或浏览器，不随连接的服务变化，也不经 `kithd` 同步。Desktop 以原子写入保存在 `<KITH_DATA_HOME>/state/desktop/ui.json`，Web 保存在浏览器 `localStorage` 的 `kith.ui-prefs`；文件或存储缺失、内容无效时使用默认值。预发布阶段不做跨版本迁移。

| 键                       | 内容                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                |
| ------------------------ | ------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| `locale`                 | 界面语言。缺省表示跟随系统或浏览器；写成 `en` 或 `zh-CN` 则固定。                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                   |
| `busy_mode`              | 桌面端和 Web 端在回合运行时发送消息的默认方式：`steer`（默认）在下一步前插入，`follow_up` 排队，`send_now` 打断当前回合并立即发送。每次发消息由客户端在请求体中显式携带。                                                                                                                                                                                                                                                                                                                                                                                                                                           |
| `color_mode`             | `system`（缺省）、`light`、`dark`。标题栏的深浅色切换写回这里                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                       |
| `accent_color`           | 主题配色：`ink`（炭墨，缺省时省略）、`vermilion`（朱砂）、`slate`（靛青）、`sage`（青黛）、`quartz`（石英）、`amber`（琥珀）、`iris`（鸢尾）、`snow`（雪白）、`fjord`（峡湾）、`garnet`（绛石）。明暗模式下同步调整画布底色、侧栏底色与强调色，以及正文、列表、光标、滚动条和差异新增色                                                                                                                                                                                                                                                                                                                             |
| `app_icon`               | `flying`（墨燕，缺省时省略）或 `perched`（幼燕）。独立于 `color_mode`                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                               |
| `conversation_detail`    | 对话过程的展示程度：`detailed`（默认）或 `concise`。                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                |
| `thinking_display`       | 固定使用 `ticker`，运行中显示思考滚动窗口，完成后折叠。                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                             |
| `conversation_width`     | 会话列宽：`standard`（缺省，正文居中）或 `full`（取消宽度上限），尺寸见[界面设计](design.md)。缺省时不写                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                            |
| `turn_finish_notify`     | 轮次完成系统通知时机：`never`（从不）、`unfocused_only`（缺省，仅在未聚焦时）、`always`（始终）。窗口激活即视为聚焦。                                                                                                                                                                                                                                                                                                                                                                                                                                                                                               |
| `notify_approval`        | 需要批准时是否发送系统通知，默认 `true`。                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                           |
| `notify_question`        | 有人提问（或记忆确认）时是否发送系统通知，默认 `true`。                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                             |     |
| `markdown_default_mode`  | Markdown 文件和产物的默认视图：`preview`（默认）或 `source`。                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                       |
| `markdown_preview_width` | Markdown 预览内容最大宽度（像素，范围 `480..=1600`，默认 `700`）；`null` 表示占满当前窗格宽度。                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                     |
| `mermaid_theme`          | Mermaid 图表主题：`kith`（默认，动态跟随当前 Kith 明暗模式与主题配色，透明背景）、`studio`、`tokyo`、`aurora`、`prism`、`gruvbox`、`paper`、`sketch`（手绘风格）或 `monograph`。                                                                                                                                                                                                                                                                                                                                                                                                                                    |
| `mermaid_edge_style`     | Mermaid 图表连线样式：`curved`（平滑曲线，默认）、`rounded`（圆角正交折线）或 `orthogonal`（直角正交折线）。                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                        |
| `update_channel`         | 桌面端更新通道：`stable` 或 `prerelease`。省略时预发布版跟随 `prerelease`，正式版跟随 `stable`。                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                    |
| `auto_check_updates`     | 是否在桌面端启动时静默检查更新（每天最多一次），默认 `true`。                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                       |
| `last_update_check_at`   | 上次完成更新检查的 Unix 时间戳（秒）。                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                              |
| `update_etag`            | 上次更新检查响应的 HTTP `ETag`，用于条件请求。                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                      |
| `skipped_update_version` | 用户在「设置 → 关于」跳过的版本号；有更高版本时会重新提示。                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                         |
| `display`                | `ui_font_size` 为界面字号（12–20，默认 14），`code_font_size` 为代码字号（10–24，默认 13），单位为逻辑像素。`preview_layout` 为内容打开方式，`full`（独立视图，默认）或 `split`（并排视图）。`diff_layout` 为代码差异布局，`unified`（合并，默认）或 `split`（分栏）。`diff_soft_wrap` 控制差异视图软换行，默认 `false`。后两项取默认值时省略。`diff_changes` 为差异变更标记方式：`both`（默认，底色 + +/-）、`color`（仅颜色）或 `signs`（仅 +/-）；`editor_theme` 为编辑器语法主题：`kith`（默认并省略）、`ayu`、`flexoki`、`catppuccin` 或 `gruvbox`，每个主题都随明暗模式切换对应变体。全部为默认值时省略此段。 |

- **文件为准**：手写、可进版本管理；kithd 在创建会话时读取并保存该会话的配置快照，改动对新会话生效；重启后恢复的会话仍使用原快照。设置页通过 `PUT /v1/config` 写回文件，请求带客户端上次读到或保存的 `previous` 快照，与磁盘不一致时返回 409，不覆盖他人的改动。`config.toml`、`providers.toml` 和 `credentials/api-keys.toml` 的读写共用一把写锁。每回合重新读取模型能力、思考设置和 `model.classifier_model`，包括恢复的会话。每次生成会话标题时重新读取 `model.title_model`。
- 内置编码工具（read / write / edit / glob / grep / shell）始终可用，由权限规则约束，不靠「插件开关」隐藏。`web_search`的搜索 API key 与 provider key 同一机制：`credentials/api-keys.toml` 里的 `TAVILY_API_KEY`（0600）或同名环境变量；无 key 时该工具不注册，机制见 [architecture §8](architecture.md#8-工具接口)。
- `providers.toml` 和 `credentials/api-keys.toml` 的作用见 §4；环境变量和 API key 的来源见 [`reference.md`](reference.md) §4。

### 模型设置

`model.default`、`compaction_model`、`title_model`、`classifier_model` 和 `providers.toml` 顶层的 `default` 用两个字段标识模型。CLI 仍接受 `provider/model`。模型 ID 含斜杠或点时，作为 TOML 键要加引号。

```toml
[model]
default = { provider = "deepseek", model = "deepseek-flash" }

[model.thinking.deepseek]
deepseek-flash = { effort = "high" }

[model.overrides.commandcode."deepseek/deepseek-v4-flash"]
enabled = true
max_output = 8192

[providers.local]
kind = "openai_compat"
base_url = "http://127.0.0.1:8000/v1"
api_key_env = "LOCAL_MODEL_KEY"
default_model = "vendor/model"

[providers.local.models."vendor/model"]
protocol = "chat"
context_window = 64000
reasoning = { kind = "effort", levels = ["none", "medium", "high"], default = "none" }
extra_body = { store = false }
compatibility = { max_tokens_field = "max_completion_tokens" }
```

`model.thinking` 可以填 `"provider_default"`、`"on"`、`"off"` 或 `{ effort = "high" }`。选项不在模型支持范围内时不发送推理参数。能力来源和优先级见 [架构 §10.2](architecture.md#102-思考模式与模型目录)。

`model.overrides` 只写要修改的字段。除示例外还有 `context_window`、`tools`、`images`、`fast` 和 `reasoning`。推理能力可以填布尔值、示例中的档位表或 `{ kind = "toggle", default = false }`。任意档位写作 `levels = "any"`。

自定义服务商也可用 `kind = "anthropic"` 配合 `protocol = "messages"`。密钥只填环境变量名。修改服务商定义后重启 kithd。设置页保存其他偏好时保留 `providers` 表。

## 8. 表结构

Schema 定义在 `crates/kith-store/migrations/0001_init.sql`，运行时和测试均使用它；表和列以它为准，下表只做说明。预发布阶段不做迁移，规则见 [`AGENTS.md`](../AGENTS.md) §3；kithd 启动时发现数据库与当前 schema 不一致就拒绝启动，并给出数据库文件的完整路径；删除数据目录下的 `database/` 文件夹（如需保留，先备份）后重新启动即可。

| 表                                        | 关键列                                                                                                                                                                                            | 说明                                                                                                                                                                                                                                                                                                                                   |
| ----------------------------------------- | ------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- | -------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| `projects`                                | `id, root_path (UNIQUE), name, sandbox_override, memory_enabled, use_global_memory, pinned_at, created_at, last_used_at`                                                                          | `sandbox_override` 为空则继承全局沙箱。`memory_enabled` 默认开；`use_global_memory` 为空则跟随全局记忆开关。`pinned_at` 非空表示项目已置顶并按置顶时间倒序排在项目列表最前。子目录和 worktree 归同一项目                                                                                                                               |
| `sessions`                                | `id, project_id, parent_session_id, subagent, title, archived_at, pinned_at, cwd, provider, model, permission_mode, memory_project, memory_global, config, leaf_entry_id, last_event_seq, status` | 子 agent = 带 `parent_session_id` 的 session。`pinned_at` 非空表示顶级会话已置顶并按置顶时间倒序排列，归档时清空 `pinned_at`。`memory_project` / `memory_global` 是会话开始时生效的记忆层                                                                                                                                              |
| `entries`                                 | `id, session_id, parent_id, seq, kind, payload JSON`                                                                                                                                              | **追加式树**；`seq` 为会话内无空洞状态序号；分支 = 新 entry 指向旧 parent；`kind` 为 `message`、`compaction`、`mode_change`、`model_change` 或 `note`                                                                                                                                                                                  |
| `session_events`                          | `session_id, seq, ts, payload JSON`                                                                                                                                                               | 会话级持久事件日志，供 SSE `Last-Event-ID` 补发；瞬时增量不落此表。`permission_resolved` 带可选的 `reply`，会话快照的 `resolved_prompts` 由这张表里的请求和结果配对得出                                                                                                                                                                |
| `session_queue`                           | steering 与排队消息                                                                                                                                                                               | `id` 自增，按会话和 `id` 定位。`kind` 为 `steer` 或 `follow_up`，`images` 为附件 JSON 数组（默认 `[]`）。编辑 `text` 和切换类型保留原 `id` 和图片，撤回删除该行（L4）                                                                                                                                                                  |
| `permission_rules`                        | `scope(global/project/session), scope_id, effect, action, resource, position`                                                                                                                     | 见 §6；同层 `position` 大者后写                                                                                                                                                                                                                                                                                                        |
| `tool_calls`                              | `session_id, project_id, tool, action, resource, risk, decision, decided_by, status, output_summary`                                                                                              | **每次工具调用一行**（含被拒绝的）；追加式，完成一次后不可改                                                                                                                                                                                                                                                                           |
| `usage_records`                           | `session_id, project_id, model, input / output / cache_read / cache_write / reasoning_tokens, cost`                                                                                               | 追加式；按会话 / 项目 / 总体汇总                                                                                                                                                                                                                                                                                                       |
| `memories` + `memories_fts`               | `scope(global/project), project_id, content, tags, source, status, 来源会话与条目`                                                                                                                | FTS5 trigram；`CHECK`：global 层 `project_id` 为空，project 层不为空                                                                                                                                                                                                                                                                   |
| `plugins`                                 | `id, version, manifest_json, granted_caps, enabled, config_json`                                                                                                                                  | `enabled` 可空                                                                                                                                                                                                                                                                                                                         |
| `project_plugin_overrides`                | `project_id, plugin_id, enabled`                                                                                                                                                                  | 项目级插件开关覆盖，行不存在 = 不设置                                                                                                                                                                                                                                                                                                  |
| `skill_overrides`                         | `project_id NULL = 全局, name, enabled`                                                                                                                                                           | 全局 / 项目级 skill 开关覆盖，项目行覆盖全局行，行不存在 = 默认启用                                                                                                                                                                                                                                                                    |
| `plugin_kv`                               | `plugin_id, key, value`                                                                                                                                                                           | 插件私有 KV                                                                                                                                                                                                                                                                                                                            |
| `credentials`                             | `id, kind(password/device), secret_hash, label, expires_at, revoked_at`                                                                                                                           | 口令登录和设备令牌，见 §2                                                                                                                                                                                                                                                                                                              |
| `checkpoints` + `checkpoint_files`        | `id, session_id, turn, entry_id, prompt_preview, restored_at`；`path, existed, too_large, before_content, after_hash`                                                                             | 按 turn 记录 `write`/`edit` 写前快照与写后哈希，支持无冲突文件回退                                                                                                                                                                                                                                                                     |
| `artifacts`                               | `id, session_id, project_id, kind, source, target, title, absolute_path, tool_call_id, entry_id, size_bytes, created_at, updated_at`                                                              | 记录会话内新建的白名单交付物（图片、音视频、PDF、Office 文档、CSV/TSV、压缩包、Markdown、HTML；来自 `write`、`shell`、后台 shell 与插件，限工作区内且排除隐藏与构建目录，每次工具调用最多 8 条），按 `(session_id, kind, target)` 去重并保留首次 `created_at`，重新生成或修改已有产物时更新记录；旧行 `code`/`link`/`message` 仍可解码 |
| `turn_file_results` + `turn_file_changes` | `session_id, turn, complete, duration_ms, model_ms, output_tokens, prompt_entry`；`path, before_content, after_content, additions, deletions`                                                     | 保存会话工作目录的回合前后比较与回合耗时。不完整的采集单独标记；回合期间的外部修改也可能包含在内。                                                                                                                                                                                                                                     |
| `schema_migrations`                       | `version`                                                                                                                                                                                         |                                                                                                                                                                                                                                                                                                                                        |

约定：时间戳 unix 毫秒；ID 为字符串；会话 ID 包含时间戳和随机数；会话文本以 JSON 存 `payload`。目前只有记忆有全文索引（`memories_fts`）；会话全文检索和 `VACUUM INTO` 备份（见 [`TASKS.md`](TASKS.md)）还没有实现。
