# Kith 鉴权机制

> 状态：汇总 Kith 的全部鉴权机制。标「**现状**」的是代码今天的行为，以代码为准：服务端见 `crates/kithd/src/auth.rs`、`crates/kithd/src/routes.rs`，Web 登录页见 `crates/kith-web/www/index.html`。
> 相关文档：架构概览见 [architecture.md](architecture.md) §13，凭据存在哪里见 [data-model.md](data-model.md) §2，Web 部署和登录步骤见 [web.md](web.md)，路由、命令和环境变量清单见 [reference.md](reference.md)，已决定的权限边界见 [ROADMAP §2.20](plan/ROADMAP.md#220-设置侧栏与远程访问管理边界2026-12-20johnny-决定)。

Kith 是单用户的。一个请求要么带着 owner 的凭据，要么被拒绝；没有用户表，也没有角色。鉴权回答的是「请求是不是 owner 发来的」，owner 让 agent 能做什么由权限规则决定（[architecture.md](architecture.md) §7）。

## 1. 凭据一览

| 凭据              | 形式                                   | 存在哪里                                    | 主要用途                                       | 现状            |
| ----------------- | -------------------------------------- | ------------------------------------------- | ---------------------------------------------- | --------------- |
| 本机 daemon token | 32 字节随机数的十六进制，64 个字符     | `<KITH_HOME>/credentials/token`             | 本机 CLI、桌面端的 Bearer 令牌；本机浏览器登录 | 已实现          |
| 设备令牌          | `kith_dev_` 加 32 字节随机数的十六进制 | SQLite `credentials` 表，只存 SHA-256 摘要  | 手机、笔记本等其他设备远程连接                 | 已实现          |
| owner 口令        | 用户设置的口令                         | SQLite `credentials` 表，只存 Argon2id 哈希 | 只在 `POST /v1/auth/session` 换成浏览器会话    | 已实现，可选    |
| 浏览器会话        | Cookie `kith_session`                  | `kithd` 进程内存                            | Web 登录后的请求                               | 已实现          |
| 一次性登录码      | 32 字节随机数的十六进制                | `kithd` 进程内存，只存 SHA-256 摘要         | 快速打开 Web，或分享登录链接                   | 已实现（K-246） |

`<KITH_HOME>` 优先取 `--home`，其次取 `KITH_HOME`，默认是 `~/.kith`。

## 2. 请求怎么通过鉴权（现状）

每个 API 请求依次经过：

1. **`Host` 校验**，防 DNS rebinding。只接受回环主机名（`localhost`、`127.0.0.1`、`::1`、`[::1]`）和 `--allowed-hosts` / `KITHD_ALLOWED_HOSTS` 列出的主机名。远程入口打开时，直接用 IPv4 或 IPv6 字面量访问也接受；域名须显式列出，或由当前受管 Tailscale HTTPS 入口登记。不通过返回 403。
2. **`Origin` 校验**，防 CSRF。没有 `Origin` 的请求（CLI、桌面端）通过；有 `Origin` 时，它要与 `Host` 一致、是回环来源，或在 `KITHD_CORS_ORIGINS` 白名单里。
3. **`Content-Type` 校验**。`POST`/`PUT`/`PATCH`/`DELETE` 带请求体时必须是 `application/json`，否则返回 415。
4. **凭据校验**。
    - 带 `Authorization: Bearer` 时，先按常量时间比较本机 daemon token，再按 `kith_dev_` 前缀查设备令牌。
    - 没有 `Authorization` 头时，才看 Cookie `kith_session`。带了 `Authorization` 但令牌无效时直接拒绝，不会退回 Cookie。
    - 用 Cookie 认证时还要满足 §6 的 `Origin` 要求。
5. **本机管理端点凭据类型校验（K-236）**。
    - `/v1/auth/devices*`（`GET`/`POST`/`DELETE`）、`/v1/auth/password`（`PUT`/`DELETE`）与 `/v1/remote`（`GET`/`PUT`，含远程入口开关、`restore_on_start` 与 HTTP/HTTPS）只接受本机 daemon token（`LocalBearer`）以及 `LocalSession` / `SessionSource::Local`。
    - `kith_dev_` 设备令牌、由设备令牌换取的浏览器会话（`SessionSource::Device`）、口令登录的浏览器会话（`SessionSource::Password`）以及共享链接会话（`SessionSource::SharedLink`）访问这些端点一律返回 `403 Forbidden`（`error.code = "forbidden"`）。
    - 严格按凭据类型判断，不凭 loopback IP 或 UDS 放行，避免经 `127.0.0.1` 反向代理绕过限制。
    - 在浏览器里手动输入口令或设备令牌，即使浏览器就在这台机器上，也不算本机凭据。
    - 除上述「远程访问」相关管理端点外，口令登录和设备令牌登录对这台 `kithd` 的日常操控和普通设置权限保持一致。

公开路由不需要凭据：`GET /healthz`、`GET /v1/version`、`GET /v1/auth/methods`、`POST /v1/auth/session`，以及 Web 静态资源（`/`、`/pkg`、`/assets`，只做 `Host`/`Origin` 校验）。

## 3. 本机 daemon token（现状）

- `kithd` 启动时读取 `<KITH_HOME>/credentials/token`；文件不存在或为空时生成新的 32 字节随机令牌并写入。
- Unix 上文件权限为 `0600`，凭据目录为 `0700`；Windows 上凭据目录移除继承权限，只给当前用户完全控制权。
- 本机 `kith` 和桌面端读这个文件，以 `Authorization: Bearer` 发送，见 §7。
- 本机 daemon token 没有过期时间，也不通过 HTTP 签发或撤销。

## 4. 设备令牌 `kith_dev_`（现状）

**签发**

- 入口：`kith device add <名称> [--expires-in 90d]`、客户端「设置 → 远程访问」（需本机凭据），或 `POST /v1/auth/devices`。
- 名称去掉首尾空白后须为 1 到 120 个字符，不能含控制字符。每台设备有一个 `dev-` 开头的 ID。
- 有效期：API 接受 `expires_in_days` 或 `expires_in_hours`，两者互斥，都省略表示永不过期。CLI 的 `--expires-in` 接受正整数加 `h`、`d` 或 `y`（1 年按 365 天），默认 `never`。
- 令牌只在签发响应里返回一次。库里只存 SHA-256 摘要，之后无法再查看。

**查看和撤销**

- `kith device list [--active]` 或 `GET /v1/auth/devices` 列出设备的 ID、名称、创建时间、最后使用时间、过期时间和撤销时间，不返回令牌。列表包含已过期和已撤销的设备。
- `kith device revoke <ID或名称>` 或 `DELETE /v1/auth/devices/{id}` 撤销一台设备。按名称撤销时，重名要改用 ID。
- 撤销会写入 `revoked_at`。之后该令牌的新请求被拒绝。
- 撤销一台设备时，用它换取的浏览器会话（`SessionSource::Device`）和它仍打开的事件流一并断开；本机 daemon token、口令登录和其他设备不受影响（K-233）。
- 设备令牌到期后，新请求被拒绝。已经打开的事件流和已经换出的浏览器会话不会因为令牌到期而提前断开，浏览器会话仍按自己的 12 小时有效期计算。

**使用**

- 设备令牌作为 `Authorization: Bearer kith_dev_...` 发送，也可以在 Web 登录页的「访问令牌」里输入，换成浏览器会话。
- 每次成功使用会更新该设备的最后使用时间。

## 5. owner 口令（现状）

- 口令可选，默认没有设置。设置入口是 `kith password set [--password-stdin]`、客户端「设置 → 远程访问」（需本机凭据）或 `PUT /v1/auth/password`；`kith password clear`、客户端「设置 → 远程访问」或 `DELETE /v1/auth/password` 清除。清除后仍可用令牌登录。
- 口令至少 8 个字符，最多 1024 字节。用 Argon2id 加 16 字节随机盐哈希，以 PHC 字符串存进 `credentials` 表。重新设置会替换旧口令。
- 口令只能在 `POST /v1/auth/session` 的 JSON 请求体 `{"password": "..."}` 里提交，换成浏览器会话。口令不能作为 Bearer 令牌使用。
- 设置、替换或清除口令，都不会让已经登录的口令会话失效。
- 非本机凭据（连接远程 `kithd`，或口令、设备令牌登录的会话）打开「设置 → 远程访问」时整页只读，不提供远程入口、口令或设备令牌操作；桌面端连远程服务时提供切回本机服务的快捷按钮（K-237）。

**失败限速**：`POST /v1/auth/session` 按客户端 IP 计数，15 分钟内失败 5 次后暂时锁定，返回 429 和 `Retry-After`；登录成功会清零。

## 6. 浏览器会话 Cookie `kith_session`（现状）

**换取**：`POST /v1/auth/session`

- 带 `Authorization: Bearer`：本机 daemon token 换出 `SessionSource::Local`，有效的设备令牌换出 `SessionSource::Device(设备 ID)`。
- 不带 `Authorization`，请求体里有口令：口令正确时换出 `SessionSource::Password`。
- 成功返回 204 和 `Set-Cookie`。

**Cookie 属性**

- `HttpOnly; SameSite=Strict; Path=/; Max-Age=43200`，即最长 12 小时。
- `kithd` 以 TLS 提供服务、连接走 TLS，或请求的 `Origin` 是 `https` 时，另加 `Secure`。
- 会话值是 32 字节随机数的十六进制。

**保存和失效**

- 会话只存在 `kithd` 进程内存里，最多 1024 个。`kithd` 重启后全部失效，需要重新登录。
- `DELETE /v1/auth/session` 退出登录，删除会话并清除 Cookie。设置页可以退出登录。
- `GET /v1/auth/session` 用来判断当前是否已登录，Web 登录页用它决定是否跳过登录。
- 用 Cookie 认证的会话在到期、退出或所属设备被撤销时结束；该会话打开的事件流随之断开。

**`Origin` 要求**：用 Cookie 认证的非 `GET`/`HEAD` 请求必须带 `Origin`，并且 `Origin` 要与 `Host` 一致或在 `KITHD_CORS_ORIGINS` 里。`POST /v1/auth/session` 也要求这样的 `Origin`。

**`SessionSource`**：每个浏览器会话记下它是用哪种凭据换来的，取值为 `Local`、`Password` 或 `Device(设备 ID)`。撤销设备时用它找出该设备的会话并关闭活动事件流；同时，§2 的本机管理端点校验只放行 `Local`，拒绝 `Password` 与 `Device`（接口本身不对外返回会话来源）。

## 7. 各客户端用什么凭据（现状）

| 客户端               | 凭据              | 说明                                                                                                                                                                                                                                                  |
| -------------------- | ----------------- | ----------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| 本机 `kith`          | 本机 daemon token | 依次取 `--token`、`KITH_TOKEN`、`<KITH_HOME>/credentials/token`                                                                                                                                                                                       |
| 远程 `kith`          | 设备令牌          | 用 `--url` 指向远程服务，用 `--token` 或 `KITH_TOKEN` 给设备令牌。两者都没给时，CLI 仍会读运行它的这台机器上的 `credentials/token`；目标是另一台机器时，这个令牌会被拒绝                                                                              |
| 桌面端连本机 `kithd` | 本机 daemon token | 启动时读 `<KITH_HOME>/credentials/token`，没设 `KITH_URL` 时也可用 `KITH_TOKEN`                                                                                                                                                                       |
| 桌面端连远程 `kithd` | 设备令牌          | 在「设置 → 服务列表」填写地址和设备令牌。服务列表存在应用数据目录的 `state/desktop/servers.json`，不含令牌；每台服务的令牌另存在 `<KITH_HOME>/credentials/remote/services/<service_id>.json`，只在地址一致时使用。远程服务不会使用本机的 `token` 文件 |
| Web 浏览器           | 浏览器会话 Cookie | 在登录页输入口令或令牌换取，见下                                                                                                                                                                                                                      |

CLI 和桌面端不用 Cookie，也不用口令。

**Web 登录页**：`crates/kith-web/www/index.html` 里的登录表单。

1. 页面先显示登录状态检查提示，并发请求 `GET /v1/auth/methods` 与 `GET /v1/auth/session`。已有有效 Cookie 时直接加载界面；带一次性登录码时用 `POST /v1/auth/session` 兑换会话。
2. 需要手动登录时再显示表单。已设置口令（`password_enabled`）时默认选「口令」，也可切换到「访问令牌」；没有设置口令时只显示令牌。表单显示应用图标和当前访问的主机名，凭据输入框可切换显示/隐藏，下方提示可在桌面端「设置 → 远程访问」获取令牌或快速登录链接。鉴权请求超过 10 秒时显示超时提示，仍可手动重试。
3. 口令通过 `POST /v1/auth/session` 的 JSON 请求体 `{"password": ...}` 提交。访问令牌通过同一接口的 `Authorization: Bearer <输入内容>` 提交，本机 daemon token 和设备令牌都可以。
4. 鉴权成功后下载、编译 WASM 并初始化图形界面。页面显示下载进度和当前阶段；下载停滞、编译或图形界面初始化超时后可重新加载。

直接打开本机地址时，如果没有有效 Cookie，仍显示登录页。也可以通过桌面端「在浏览器中打开」或 `kith web` 自动登录（§9）。

## 8. 远程监听、TLS 和 allowed hosts 与鉴权的关系（现状）

- `kithd` 的本机监听始终是回环地址上的 HTTP。远程入口由独立开关控制，默认关闭，重启后默认不恢复；SSH 隧道和反向代理不受这个开关控制（K-232）。
- 监听非回环地址必须显式 `--allow-remote`，并配置 TLS（默认 `<KITH_HOME>/tls/{cert,key}.pem`，或 `--tls-cert`/`--tls-key`），或者在受信任局域网里显式 `--allow-insecure-http`。本机 daemon token 为空时也会拒绝启动。TLS 保证令牌、口令和 Cookie 不明文传输；它不代替凭据校验，远程请求同样要带有效凭据。
- `--allowed-hosts` 校验的是请求里的 `Host` 头，防 DNS rebinding，不是客户端 IP 白名单，也不授予任何权限。
- 回环地址本身不代表本机凭据。反向代理和 Tailscale serve 都会把远程请求转到 `127.0.0.1`，所以是否本机只看凭据类型。

## 9. 一次性登录码与管理权限

以下决定见 [ROADMAP §2.20](plan/ROADMAP.md#220-设置侧栏与远程访问管理边界2026-12-20johnny-决定)。管理端点和界面的权限边界由 K-236、K-237、K-246 实现。

### 9.1 本机浏览器与一次性登录码（K-246）

- `POST /v1/auth/login-code` 签发登录码。请求提供目标浏览器来源 `origin` 和用途 `share`。服务端生成 32 字节随机数，仅在内存保存摘要、目标来源、凭据类型和两分钟有效期。
- 不能因为浏览器开在这台机器上，或请求来自回环地址，就自动给它本机会话。
- 本机桌面端或 `kith` 用本机令牌签发一次性登录码，在本机浏览器打开这台 `kithd` 的 Web 时，换出的会话记为 `Local`，可以管理「远程访问」。
- 在浏览器里手动输入口令或设备令牌，即使浏览器就在这台机器上，也不算本机凭据。
- 本机凭据可以为局域网或 Tailscale 地址签发共享码（`share: true`），换出的会话记为 `SharedLink`。设备令牌可以为当前服务签发浏览器登录码（`share: false`），换出的会话沿用设备 ID 和撤销检查。
- 链接使用 `/?quick-login=1#login=<code>`。不含凭据的查询参数触发独立页面导航，首页响应禁止缓存。浏览器先清除地址栏中的查询标记和 fragment，再通过 `POST /v1/auth/session` 提交 `{"code":"..."}`。服务端核对目标 `Origin` 与 `Host`、有效期及单次使用，成功后设置 HttpOnly 会话 Cookie。过期、来源不一致或已使用的登录码无法再次登录。

### 9.2 权限对照

| 凭据                                                             | 日常操控和普通设置 | 操作「远程访问」整页（服务端 K-236 + 界面 K-237） |
| ---------------------------------------------------------------- | ------------------ | ------------------------------------------------- |
| 本机 daemon token                                                | 可以               | 可以                                              |
| 本机 daemon token 换取的浏览器会话（`Local`）                    | 可以               | 可以                                              |
| 本机桌面端或 `kith` 签发、用于本机浏览器的一次性登录码换出的会话 | 可以               | 可以（记为 `Local`）                              |
| owner 口令换取的浏览器会话（`Password`）                         | 可以               | 不可以                                            |
| 设备令牌（`kith_dev_`）                                          | 可以               | 不可以                                            |
| 设备令牌换取的浏览器会话（`Device`）                             | 可以               | 不可以                                            |
| 发给其他设备的快速登录码，或打开远程服务的 Web 时换出的会话      | 可以               | 不可以                                            |
