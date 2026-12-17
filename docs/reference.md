# Kith 参考：HTTP API、命令行和环境变量

> 这是清单类事实的汇总，以代码为准：路由见 `crates/kithd/src/routes.rs`，命令见 `crates/kith/src/main.rs`，环境变量见各 crate 里读取它们的位置。`config.toml` 的键见 [`data-model.md`](data-model.md) §7，表结构见 `crates/kith-store/migrations/0001_init.sql`。

## 1. HTTP API

`kithd` 默认监听 `127.0.0.1:9495`。除下面标「公开」的路由外，请求都要带 Bearer 令牌或浏览器会话 Cookie；鉴权方式见 [`web.md`](web.md) 和 architecture §13。协议类型在 `kith-protocol`。

| 路由                                                            | 作用                                                                                                                                                                                                                                    |
| --------------------------------------------------------------- | --------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| `GET /healthz`                                                  | 公开。存活检查                                                                                                                                                                                                                          |
| `GET /v1/version`                                               | 公开。`{ protocol, plugin_api, version }`                                                                                                                                                                                               |
| `GET /v1/auth/methods`                                          | 公开。可用的登录方式（令牌、口令）                                                                                                                                                                                                      |
| `POST /v1/auth/session`                                         | 公开。用令牌或口令换会话 Cookie                                                                                                                                                                                                         |
| `GET` / `DELETE /v1/auth/session`                               | 查询 / 退出当前 Web 会话                                                                                                                                                                                                                |
| `PUT` / `DELETE /v1/auth/password`                              | 设置或替换 / 清除 owner 口令                                                                                                                                                                                                            |
| `GET` / `POST /v1/auth/devices`                                 | 列出 / 签发设备令牌                                                                                                                                                                                                                     |
| `DELETE /v1/auth/devices/{id}`                                  | 撤销设备令牌                                                                                                                                                                                                                            |
| `GET` / `PUT /v1/config`                                        | 读取 / 保存 owner 配置（`config.toml`）                                                                                                                                                                                                 |
| `GET /v1/rules`、`DELETE /v1/rules/{id}`                        | 权限规则列表 / 删除                                                                                                                                                                                                                     |
| `GET` / `PUT /v1/providers`                                     | 读取 / 保存 provider 设置、自定义 provider 与模型（含 API key 写入或清除 `api_keys.toml`），保存后热重载注册表                                                                                                                          |
| `DELETE /v1/providers/{id}`                                     | 删除通过界面创建的自定义 provider 及其本地密钥和缓存                                                                                                                                                                                    |
| `POST /v1/providers/test`                                       | 测试 provider 连接                                                                                                                                                                                                                      |
| `POST /v1/providers/openai/login`、`finish`、`logout`           | 发起、等待完成和退出 OpenAI ChatGPT OAuth 登录（由 kithd 监听本机回调并保存令牌）                                                                                                                                                       |
| `POST /v1/providers/models/refresh`                             | 刷新聚合 provider、自定义 OpenAI 兼容 provider 或 ChatGPT OAuth 的模型列表                                                                                                                                                              |
| `GET /v1/usage`                                                 | 用量与费用，按会话 / 项目 / 总体汇总                                                                                                                                                                                                    |
| `GET /v1/memory`、`GET /v1/memory/pending`                      | 记忆列表 / 待审记忆                                                                                                                                                                                                                     |
| `PATCH /v1/memory/{id}`                                         | 修改记忆的内容和标签，或确认 / 拒绝（归档）一条待审记忆                                                                                                                                                                                 |
| `GET /v1/projects`                                              | 项目列表，按最近使用排序                                                                                                                                                                                                                |
| `POST /v1/browse`                                               | 需要鉴权。`folders` 按 `path` 列服务器目录，`tree` 和 `preview` 按 `session`、`path` 返回会话目录列表和文本，`before` 按 `session`、`tool` 取写入前的内容。                                                                             |
| `POST /v1/projects`                                             | 按路径登记项目（`{ path, work_mode? }`，`work_mode` 仅在新建时生效，可选 `coding`（默认）或 `office`，kithd 所在机器上的绝对路径，`~` 展开为主目录；Git 子目录和链接工作树登记主工作树）；新登记返回 `201`，已登记返回 `200` 和已有项目 |
| `PATCH /v1/projects/{id}`                                       | 改项目默认工作模式、沙箱覆盖、项目记忆开关和「使用全局记忆」覆盖                                                                                                                                                                        |
| `GET /v1/plugins`                                               | 插件列表，带全局 / 项目覆盖和生效状态（可带 `project`、`work_mode` 参数）                                                                                                                                                               |
| `PUT /v1/plugins/{id}/global`                                   | 设置 / 清除全局开关覆盖                                                                                                                                                                                                                 |
| `PUT /v1/projects/{pid}/plugins/{id}`                           | 设置 / 清除项目开关覆盖（`{ enabled: bool\|null }`）                                                                                                                                                                                    |
| `POST /v1/plugins/{id}/enable`、`disable`、`reload`             | 启动、停止、重新加载插件进程                                                                                                                                                                                                            |
| `GET` / `POST /v1/sessions`                                     | 会话列表（可按项目过滤）/ 新建会话。`model` 为 `{provider, model}` 对象                                                                                                                                                                 |
| `GET` / `PATCH` / `DELETE /v1/sessions/{id}`                    | 会话快照（当前分支的消息和状态）/ 重命名、归档或用 `{provider, model}` 切换空闲会话的模型 / 删除                                                                                                                                        |
| `POST /v1/sessions/{id}/messages`                               | 发送 `text`，返回 202，事件走 SSE。可选 `busy_mode` 仅在会话忙时生效，取值见 [配置](data-model.md)。省略时按 `follow_up` 处理                                                                                                           |
| `GET /v1/sessions/{id}/queue`                                   | 按入队顺序返回待处理消息数组，每项含 `id`、`kind`、`text`                                                                                                                                                                               |
| `PATCH /v1/sessions/{id}/queue/{row}`                           | 按队列 ID 操作。`action` 为 `edit`（带非空 `text`）、`set_kind`（带 `kind`）、`withdraw` 或 `send_now`。成功返回最新数组，消息已取出、已撤回或不属于该会话时返回 404                                                                    |
| `GET /v1/sessions/{id}/events`                                  | SSE 事件流，`Last-Event-ID` 为会话内 `seq`，断线后补发                                                                                                                                                                                  |
| `POST /v1/sessions/{id}/steer`                                  | 在下一个安全点插入一条消息。`now: true` 会先打断当前回合                                                                                                                                                                                |
| `POST /v1/sessions/{id}/interrupt`                              | 中断当前 turn                                                                                                                                                                                                                           |
| `POST /v1/sessions/{id}/compact`                                | 手动压缩                                                                                                                                                                                                                                |
| `POST /v1/sessions/{id}/fork`                                   | 从某个 entry 分叉                                                                                                                                                                                                                       |
| `GET /v1/sessions/{id}/checkpoints`                             | 文件改动检查点列表                                                                                                                                                                                                                      |
| `POST /v1/sessions/{id}/checkpoints/{cid}/restore`              | 回退到某个检查点                                                                                                                                                                                                                        |
| `GET /v1/sessions/{id}/extensions`                              | 对该会话生效的 skills、自定义 subagent 和斜杠命令                                                                                                                                                                                       |
| `POST /v1/sessions/{id}/permissions/{pid}`                      | 回应一次权限请求                                                                                                                                                                                                                        |
| `POST /v1/sessions/{id}/questions/{qid}`                        | 回答 agent 的提问                                                                                                                                                                                                                       |
| `PUT /v1/sessions/{id}/mode`、`PUT /v1/sessions/{id}/work-mode` | 切换权限模式 / 工作模式                                                                                                                                                                                                                 |
| `GET /v1/sessions/{id}/context`                                 | 下一个 turn 的工具、提示词段、skills、插件和粗略 token 数                                                                                                                                                                               |

## 2. kithd 启动参数

| 参数                      | 作用                                                                    |
| ------------------------- | ----------------------------------------------------------------------- |
| `--home <目录>`           | 数据目录，默认 `~/.kith`                                                |
| `--listen <host:port>`    | 监听地址，默认 `127.0.0.1:9495`                                         |
| `--allow-remote`          | 允许监听非回环地址，必须同时给 TLS 证书、私钥并有有效鉴权，否则启动失败 |
| `--tls-cert`、`--tls-key` | PEM 证书和私钥，必须成对给出                                            |
| `--allowed-hosts <a,b>`   | 允许的 `Host` 主机名，逗号分隔，可重复                                  |
| `--web-dir <目录>`        | Web 静态资源目录，默认查找顺序见 [Web 部署](web.md)                     |

## 3. 命令行 `kith`

全局选项（也可用对应环境变量）：`--url`（`KITH_URL`，默认 `http://127.0.0.1:9495`）、`--token`（`KITH_TOKEN`，默认读 `<数据目录>/token`）、`--home`（`KITH_HOME`）、`--locale`（`KITH_LOCALE`，`en` 或 `zh-CN`）。

| 命令                                                                              | 作用                                                                                  |
| --------------------------------------------------------------------------------- | ------------------------------------------------------------------------------------- |
| `run <提示词>`                                                                    | 单次运行：流式输出，审批在终端里问                                                    |
| `chat`                                                                            | 终端里的交互式对话                                                                    |
| `session list` / `rename` / `archive` / `unarchive` / `delete`                    | 会话管理；`list` 可加 `--archived`、`--project`；`delete` 要加 `--yes`                |
| `usage`                                                                           | token 与费用汇总，可加 `--session`、`--project`                                       |
| `project list` / `mode <项目 ID> [模式]` / `sandbox <项目 ID> [on\|off\|inherit]` | 项目列表；查看或设置项目默认工作模式、沙箱覆盖                                        |
| `sandbox` / `sandbox set on\|off` / `sandbox network restricted\|enabled`         | 查看或修改全局 OS 沙箱                                                                |
| `memory on\|off [--project]`                                                      | 改全局记忆开关；加 `--project` 改当前目录所在项目的记忆开关                           |
| `plugin list` / `enable` / `disable` / `reset` / `reload`                         | 插件管理；`enable`、`disable`、`reset` 加 `--project <项目 ID>` 只作用于该项目        |
| `auth login [--no-browser]` / `logout`                                            | 连接或断开 OpenAI ChatGPT 订阅登录；`--no-browser` 只打印授权链接和端口转发提示       |
| `auth set-password` / `clear-password` / `device create\|list\|revoke`            | owner 口令和设备令牌                                                                  |
| `daemon start` / `stop` / `status` / `install` / `uninstall`                      | 启停 `kithd`；`install` 把它装成用户级系统服务（launchd / systemd --user / 计划任务） |
| `doctor [--json]`                                                                 | 检查 kithd、端口、令牌、API key 和数据库                                              |

`run` 和 `chat` 共用的选项：`--session <ID>`（继续已有会话）、`--project <项目 ID>`（在该项目根目录建会话）、`--cwd`、`--model`（`provider/model` 或裸模型 ID）、`--mode`（权限模式：`ask` 请求批准、`auto` 自动、`never_ask` 从不询问）、`--work-mode`（`coding` 或 `office`）。`--project` 不能与 `--cwd` 或 `--session` 同用。审批提示里 `a` 仅允许一次，`A` 本项目总是允许，`s` 仅本会话，`g` 全局，`d` 拒绝。

## 4. 环境变量

| 变量                                         | 谁读                | 作用                                                                                             |
| -------------------------------------------- | ------------------- | ------------------------------------------------------------------------------------------------ |
| `KITH_HOME`                                  | kithd、kith、桌面端 | 数据目录，默认 `~/.kith`；`--home` 优先                                                          |
| `KITH_URL`                                   | kith、桌面端        | kithd 地址，默认 `http://127.0.0.1:9495`。桌面端启动时优先使用环境变量，其次用已保存的连接       |
| `KITH_TOKEN`                                 | kith、桌面端        | Bearer 令牌。桌面端通过 `KITH_URL` 指定远程服务时须同时提供。远程服务不会使用本机的 `token` 文件 |
| `KITH_LOCALE`                                | kith、桌面端        | 显式指定界面语言（`en` 或 `zh-CN`），优先于 `config.toml` 和系统语言                             |
| `KITH_NO_AUTOSTART`                          | 桌面端              | 设为 `1` 时，桌面端找不到 kithd 也不自动启动它                                                   |
| `KITHD_BIN`                                  | 桌面端              | 自动启动时用的 `kithd` 可执行文件路径                                                            |
| `KITH_PROTO_THEME`                           | 桌面端              | `dark` 或 `light`：启动时钉住颜色，直到用户改颜色模式                                            |
| `KITH_SPIKE`                                 | 桌面端              | 非 `0` / `false` 时显示渲染 spike 而不是正式界面                                                 |
| `KITHD_LISTEN`                               | kithd               | 监听地址，`--listen` 优先                                                                        |
| `KITHD_ALLOW_REMOTE`                         | kithd               | `1` / `true` / `yes` 等同 `--allow-remote`                                                       |
| `KITHD_TLS_CERT`、`KITHD_TLS_KEY`            | kithd               | 同 `--tls-cert`、`--tls-key`                                                                     |
| `KITHD_ALLOWED_HOSTS`                        | kithd               | 逗号分隔的允许主机名，与 `--allowed-hosts` 合并                                                  |
| `KITHD_CORS_ORIGINS`                         | kithd               | 逗号分隔的跨域来源白名单；默认不返回 CORS 授权，见 [`web.md`](web.md)                            |
| `KITH_WEB_DIR`                               | kithd               | Web 静态资源目录，`--web-dir` 优先                                                               |
| `KITHD_LOG`                                  | kithd               | 日志过滤，缺省读 `RUST_LOG`，再缺省为 `info`                                                     |
| `KITHD_LOG_MAX_BYTES`、`KITHD_LOG_MAX_FILES` | kithd               | 单个日志文件上限（不小于 1024 字节）和保留的轮转文件数；文件在 `<数据目录>/logs/`                |
| `KITH_MODEL`                                 | kithd               | 没有 `providers.toml` 时覆盖默认模型                                                             |
| `DEEPSEEK_API_KEY`、`DEEPSEEK_BASE_URL`      | kithd               | DeepSeek 的 key 与地址                                                                           |
| `ANTHROPIC_API_KEY`、`ANTHROPIC_BASE_URL`    | kithd               | Anthropic 的 key 与地址                                                                          |
| `OPENAI_API_KEY`、`OPENAI_BASE_URL`          | kithd               | OpenAI 兼容服务的 key 与地址                                                                     |
| `CMD_API_KEY`                                | kithd               | Command Code 的 key                                                                              |
| `KITH_SANDBOX_HELPER`                        | kithd、kith         | 指定沙箱 helper 可执行文件（开发和测试用）                                                       |

API key 来自环境变量或 `api_keys.toml`（权限 0600），不进数据库，也不进 `config.toml`，见 architecture §10。没有 `providers.toml` 时，kithd 按 `ANTHROPIC_API_KEY`、`DEEPSEEK_API_KEY`、`OPENAI_API_KEY` 是否设置自动发现 provider；Command Code 要在设置页配置，规则见 `crates/kith-core/src/provider/registry.rs`。
