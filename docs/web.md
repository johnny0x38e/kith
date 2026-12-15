# Web 客户端

Web 客户端与桌面端共用 `kith-ui`。它的用途是**远程访问你自己的 kithd**：kithd 跑在家里或服务器上的开发机，你在别处用浏览器接着同一个会话干活。Web 端只有 owner 一个人用。浏览器通过同源 HTTP 和 SSE 连接 `kithd`；工具在运行 `kithd` 的机器上执行。

## 鉴权（单 owner）

- 本机：用数据目录中 `token` 文件的内容登录。浏览器用该令牌换取独立的 `HttpOnly; SameSite=Strict` 会话 Cookie（K-077），启用 TLS 或 HTTPS 来源时自动带 `Secure`。
- 口令登录：通过 `kith auth set-password`（或 `PUT /v1/auth/password`）设置 owner 口令（Argon2id 哈希存 `credentials` 表，K-079），Web 登录页支持口令与令牌切换，并带失败限速（429 + `Retry-After`）。
- 设备令牌：通过 `kith auth device create "<设备名>"`、设置页或 `POST /v1/auth/devices` 为手机、笔记本签发独立的 `kith_dev_...` 令牌（仅显示一次，库内只存 SHA-256 摘要，K-145），可随时按 ID 查看和撤销，不影响本机 `token` 或其他设备。
- 凭据的存储见 [`data-model.md`](data-model.md) §2，请求鉴权管线见 [`architecture.md`](architecture.md) §13。

## 远程部署

`kithd` 默认只监听 `127.0.0.1:7433`。监听非回环地址时，必须同时启用远程监听、TLS 证书与私钥以及有效鉴权，否则启动直接失败。

### 方式一：`kithd` 内置 TLS（`rustls`）

```sh
# 1. 可选：设置 owner 登录口令与远程设备令牌
kith auth set-password
kith auth device create "MacBook" --expires-days 90

# 2. 启动带 TLS 的 kithd（这些参数也可用环境变量，见 reference.md §2、§4）
kithd \
  --listen 0.0.0.0:7433 \
  --allow-remote \
  --tls-cert /path/to/fullchain.pem \
  --tls-key /path/to/privkey.pem \
  --allowed-hosts kith.example.com \
  --web-dir /path/to/web
```

- 打开 `https://kith.example.com:7433/`，用 owner 口令或设备令牌登录；会话 Cookie 自动带 `HttpOnly; SameSite=Strict; Secure`。
- 远程 CLI 用 `kith --url https://kith.example.com:7433 --token kith_dev_... chat`。桌面端见[从另一台电脑连接](../README.md#从另一台电脑连接)。

### 方式二：反向代理终止 TLS（Caddy / Nginx）

保持 `kithd` 仅监听本机回环地址 `127.0.0.1:7433`，由同机反向代理处理 HTTPS 证书与端口暴露，并透传 `Host` 与 `Origin` 头，同时给 `kithd` 配置 `--allowed-hosts kith.example.com`（若使用 SSE，需关闭代理响应缓冲，例如 Nginx 的 `proxy_buffering off`）。

## 本地运行

安装与 `Cargo.lock` 中 `wasm-bindgen` 版本一致的 `wasm-bindgen-cli`（目前为 0.2.130），然后在仓库根目录执行：

```sh
just web-build
just kithd --web-dir crates/kith-web/www
```

打开 `http://127.0.0.1:7433/`，输入数据目录中 `token` 文件的内容。数据目录优先使用 `--home`，其次使用 `KITH_HOME`，默认是 `~/.kith`。刷新后可继续使用；设置页可以退出登录。会话最多保持 12 小时，`kithd` 重启后需重新登录。

`just web-build` 使用 release 构建，`just web-spike-build` 使用 debug 构建。两者都把浏览器文件写到 `crates/kith-web/www/pkg`，该目录不提交。安装包已含浏览器资源。`kithd` 依次查找 `--web-dir`、`KITH_WEB_DIR`、程序旁的 `web`（macOS Desktop 为 `Contents/Resources/web`）和 `<数据目录>/web`。

手动部署时，把 `crates/kith-web/www` 下的 `index.html`、`assets` 和 `pkg` 一起复制到该 `web` 子目录。两条 Web 构建命令都会复制图标。只改图标时运行 `just web-icons` 即可。默认监听地址为回环地址，远程部署见上方「远程部署」一节。

## 跨域访问

默认不为跨域请求返回 CORS 授权。需要跨域时，用 `KITHD_CORS_ORIGINS` 配置逗号分隔的完整来源，例如：

```sh
KITHD_CORS_ORIGINS=https://app.example.com,http://localhost:3000 just kithd
```

来源必须包含 `http` 或 `https`、主机名和可选端口；不接受通配符、路径或 `null`。只有白名单中的来源收到 CORS 授权。Cookie 仍受浏览器的 `SameSite=Strict` 限制，允许跨域不代表跨站请求也会携带 Cookie；CLI 和其他客户端仍可使用 Bearer token。远程访问必须使用 TLS。

## 当前限制

- 浏览器不能直接读取运行 `kithd` 的机器上的工作目录；文件面板的本地目录浏览不可用。这是设计取舍：工具本来就在 `kithd` 所在机器上执行。
- release WASM 约 29 MiB，kithd 的静态托管没有压缩，远程访问首次加载会很慢，见 K-148。
- 聊天内容和控件尚未完整暴露到浏览器无障碍树，见 K-117。真实中文输入法的组字和候选框位置仍需真机验证，见 K-118。
