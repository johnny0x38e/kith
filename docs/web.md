# Web 客户端

Web 客户端与桌面端共用 `kith-ui`。它的用途是**远程访问你自己的 kithd**：kithd 跑在家里或服务器上的开发机，你在别处用浏览器接着同一个会话干活。Web 端只有 owner 一个人用。浏览器通过同源 HTTP 和 SSE 连接 `kithd`；工具在运行 `kithd` 的机器上执行。

## 鉴权（单 owner）

- 本机：从桌面端的服务菜单「在浏览器中打开」，或执行 `kith web` 自动登录。也可用用户目录中 `credentials/token` 文件的内容登录。浏览器用该令牌换取独立的 `HttpOnly; SameSite=Strict` 会话 Cookie（K-077），启用 TLS 或 HTTPS 来源时自动带 `Secure`。
- 口令登录：通过 `kith password set`（或 `PUT /v1/auth/password`）设置 owner 口令（Argon2id 哈希存 `credentials` 表，K-079），Web 登录页支持口令与令牌切换，并带失败限速（429 + `Retry-After`）。
- 设备令牌：通过 `kith device add "<设备名>"`、设置页或 `POST /v1/auth/devices` 为手机、笔记本签发独立的 `kith_dev_...` 令牌（仅显示一次，库内只存 SHA-256 摘要，K-145），可随时按 ID 查看和撤销。撤销后该令牌、用它换取的浏览器会话和仍打开的事件流一并失效，本机 `token`、口令登录和其他设备不受影响。
- 本机远程入口：Desktop「设置 → 远程访问」可开关。默认只监听回环；重启后默认不恢复远程监听。也可用 `GET` / `PUT /v1/remote`。`--allow-remote` 仍可在启动时打开远程入口。
- 凭据的存储见 [`data-model.md`](data-model.md) §2，请求鉴权管线见 [`architecture.md`](architecture.md) §13。全部鉴权机制见 [`auth.md`](auth.md)。

## Tailscale 访问

安装 Tailscale CLI 并登录 Tailnet 后，在本机「设置 → 远程访问 → Tailscale」选择私有网络（Serve）或公网（Funnel）。Kith 将 HTTPS 443 转发到本机回环 HTTP 服务，自动登记对应的 `.ts.net` 主机名。若 443 已供其他服务使用，页面会提示冲突。Serve 与 Funnel 的背景配置由 Tailscale 保存，重启后按其配置恢复；可在同一处选择关闭。此入口独立于局域网监听开关。

选择地址旁的「快速登录」，复制链接或用另一台设备扫码。命令行也可以执行：

```sh
kith web --share https://<你的设备名>.ts.net --qr
```

Tailscale HTTPS 及 Funnel 权限需要在 Tailnet 中启用，Kith 仍要求自己的登录凭据，见 [auth.md](auth.md)。

## 远程部署

`kithd` 默认只监听 `127.0.0.1:9495`。本机 Desktop 可在「设置 → 远程访问」打开远程入口；服务器部署仍用 `--allow-remote`。监听非回环地址时，默认必须同时启用远程监听、TLS 证书与私钥以及有效鉴权，否则启动直接失败。受信任的局域网内可以显式改用明文 HTTP，见下面的「方式三」。

推荐用 `kith service install --enable --now` 管理后台常驻服务：它把参数写进用户级系统服务（launchd / systemd --user / Windows 计划任务），登录自启，失败时自动重启。调试时用参数相同的 `kith service run` 在前台运行。也可以直接运行 `kithd`，参数见 [`reference.md`](reference.md) §2 和 §3。

### 方式一：内置 TLS（`rustls`）

将 PEM 证书链和私钥放到数据目录的默认路径 `<KITH_HOME>/tls/cert.pem` 和 `<KITH_HOME>/tls/key.pem`（默认是 `~/.kith/tls/`，支持软链接，例如指向 `mkcert`、Tailscale 或 Let's Encrypt 证书），然后直接启动：

```sh
# 1. 安装并启动用户服务。使用证书对应的域名
kith service install --enable --now --allow-remote --allowed-hosts kith.example.com

# 2. 在服务器上确认服务可用，再按需设置口令和设备令牌
kith --url https://kith.example.com:9495 status
kith --url https://kith.example.com:9495 password set
kith --url https://kith.example.com:9495 device add "MacBook" --expires-in 90d
```

也可以用 `--tls-cert /path/to/fullchain.pem --tls-key /path/to/privkey.pem`（或 `KITHD_TLS_CERT` / `KITHD_TLS_KEY`）覆盖默认证书路径，用 `--listen <host:port>` 指定监听地址或端口。

- 打开 `https://kith.example.com:9495/`（或 `https://<服务器 IP>:9495/`），用 owner 口令或设备令牌登录；会话 Cookie 自动带 `HttpOnly; SameSite=Strict; Secure`。
- 远程 CLI 用 `kith --url https://kith.example.com:9495 --token kith_dev_... chat`。桌面端见[从另一台电脑连接](../README.md#从另一台电脑连接)。

### 方式二：反向代理终止 TLS（Caddy / Nginx）

保持 `kithd` 仅监听本机回环地址 `127.0.0.1:9495`，由同机反向代理处理 HTTPS 证书与端口暴露，并透传 `Host` 与 `Origin` 头，同时给 `kithd` 配置 `--allowed-hosts kith.example.com`。可以用 `kith service install --enable --now --allowed-hosts kith.example.com` 启动；若使用 SSE，需关闭代理响应缓冲，例如 Nginx 的 `proxy_buffering off`。

### 方式三：受信任局域网内的明文 HTTP

只有在你可以接受设备令牌和对话内容在本地网络中以明文传输时才使用：

```sh
kith service install --enable --now --allow-remote --allow-insecure-http
```

未传 `--listen` 时默认监听 `0.0.0.0:9495`。启动时会输出明文警告。仍需配置有效的 owner 鉴权（token、口令或设备令牌）。浏览器、桌面端和手机直接用 `http://<服务器 IP>:9495` 连接即可；监听非回环地址并开启 `--allow-remote` 时，纯 IP（IPv4 和 IPv6）访问自动放行，不需要填 `--allowed-hosts`。如果改用自定义主机名或域名访问（例如 `http://kith.lan:9495`），再通过 `--allowed-hosts kith.lan` 添加服务端的 `Host` 名称（它校验的是请求里的 `Host` 头，用于防 DNS 重绑定，不是客户端来源 IP 白名单）。浏览器同源请求的 `Origin` 与 `Host` 一致时自动放行，不需要配置 `KITHD_CORS_ORIGINS`。HTTPS 或 SSH 隧道仍然更安全；不要把明文 HTTP 暴露到不可信网络。

## 本地运行

安装与 `Cargo.lock` 中 `wasm-bindgen` 版本一致的 `wasm-bindgen-cli`（目前为 0.2.130）。release 构建还需要 Binaryen 的 `wasm-opt`。CI 使用固定的 [version_134.a](https://github.com/WebAssembly/binaryen/releases/tag/version_134.a)，本地建议使用同一版本。macOS 可以用 `brew install binaryen`，Linux 和 Windows 可下载对应的官方 release 压缩包，将其中的 `bin` 加入 `PATH`。然后在仓库根目录执行：

```sh
just web-build
just kithd
```

也可以用 `just web-dev` 先构建 debug Web 资源再前台启动 `kithd`。

打开 `http://127.0.0.1:9495/`，输入用户目录中 `credentials/token` 文件的内容。用户目录优先使用 `--home`，其次使用 `KITH_HOME`，默认是 `~/.kith`。刷新后可继续使用；设置页可以退出登录。会话最多保持 12 小时，`kithd` 重启后需重新登录。

`just web-build` 使用 release 构建，`just web-spike-build` 使用 debug 构建。两者都把浏览器文件写到 `crates/kith-web/www/pkg`，该目录不提交。release 构建、`packaging/dist.sh` 和 prerelease workflow 共用 `packaging/build-web.sh`：执行 wasm-bindgen 后用 `wasm-opt -Oz` 优化 WASM，再运行 `precompress`，为 `.js`、`.wasm`、`.css` 生成 `.br` 和 `.gz` 同级文件。构建成功后才替换 pkg 目录，并输出 WASM 优化前后及预压缩后的字节数。debug 构建省略优化与预压缩；只重新生成预压缩文件时可以用 `just web-precompress`。安装包已含浏览器资源。`kithd` 依次查找 `--web-dir`、`KITH_WEB_DIR`、程序自带位置（macOS Desktop 为 `Contents/Resources/web`、`kithd` 同级的 `web/`、Linux 的 `<prefix>/share/kith/web`）、源码仓库的 `crates/kith-web/www` 和 `<KITH_DATA_HOME>/web`。从源码运行时，执行过 `just web-build` 后不用再传 `--web-dir`。Web 登录页根据生成的 JS 和 WASM 文件修改时间及大小生成相同的资源版本参数，重新构建后刷新即可加载新界面。

手动部署时，把 `crates/kith-web/www` 下的 `index.html`、`manifest.webmanifest`、`sw.js`、`assets` 和 `pkg` 一起复制到该 `web` 子目录。两条 Web 构建命令都会复制图标。只改图标时运行 `just web-icons` 即可。默认监听地址为回环地址，远程部署见上方「远程部署」一节。

### WASM 体积

2026-12-23，在 Apple Silicon Mac 上使用 Binaryen 134（`version_134.a`）对现有 release WASM 执行 `wasm-opt -Oz`，并使用项目的 `precompress` 生成压缩文件。表中是同一份 WASM 优化前后的字节数，产物早于 K-263、K-265 的本轮改动。

| 文件       | 优化前（字节） | 优化后（字节） |   减少 |
| ---------- | -------------: | -------------: | -----: |
| `.wasm`    |     37,355,995 |     24,846,035 | 33.49% |
| `.wasm.br` |      6,797,621 |      6,514,595 |  4.16% |
| `.wasm.gz` |     10,742,761 |      9,614,934 | 10.50% |

优化前后的 `.br` 和 `.gz` 均已解压比对原始文件。最新源码的 release 构建和浏览器运行已验证。

## 跨域访问

默认不为跨域请求返回 CORS 授权。浏览器同源请求（`Origin` 与 `Host` 一致）自动通过，不需要配置；只有真正需要跨域时才用 `KITHD_CORS_ORIGINS` 配置逗号分隔的完整来源，例如：

```sh
KITHD_CORS_ORIGINS=https://app.example.com,http://localhost:3000 just kithd
```

来源必须包含 `http` 或 `https`、主机名和可选端口；不接受通配符、路径或 `null`。只有白名单中的来源收到 CORS 授权。Cookie 仍受浏览器的 `SameSite=Strict` 限制，允许跨域不代表跨站请求也会携带 Cookie；CLI 和其他客户端仍可使用 Bearer token。远程访问默认要求 TLS；受信任局域网内的明文 HTTP 仅在显式开启时可用。

## PWA 与移动端布局

- `crates/kith-web/www/` 提供 `manifest.webmanifest`、PNG 应用图标（`192x192`、`512x512`、maskable `512x512` 与 `180x180` `apple-touch-icon.png`）以及手写静态 `sw.js`（不引入 Node 工具链）。
- `sw.js` 仅对静态应用壳（`/`、`/manifest.webmanifest`、`/pkg/*`、`/assets/*`）采用缓存策略，严格绕过所有 `/v1/*` 接口、SSE 流、非 `GET` 请求与登录流程；其中带版本参数的 `/pkg/*` 是缓存优先（直接命中缓存，未命中再取网络），其余壳资源仍为网络优先加缓存兜底。页面启动时把当前资源版本发给 Service Worker，旧的 `/pkg/*` 缓存条目会被清理（K-260）。
- `kithd` 在客户端支持时用 brotli 或 gzip 压缩 JSON 和接口响应（SSE、图片和小于 32 字节的响应除外）；Web 构建会预压缩生成 `pkg/*.br` 和 `pkg/*.gz`，静态托管直接发送预压缩文件。带版本参数 `v` 的 `/pkg/*` 返回 `Cache-Control: public, max-age=31536000, immutable`，不带参数的 `/pkg/*`、`/`、`/index.html`、`sw.js`、`manifest.webmanifest` 返回 `no-cache`。
- 打开未缓存的会话时，客户端对 `GET /v1/sessions/{id}?tail=true` 用 15 秒超时，失败后按 1 秒、2 秒、4 秒退避重试三次，等待期间对话区显示加载状态（K-260）。会话分页、内存缓存与失效规则见 [architecture.md](architecture.md#143-桌面和-web-的界面k-170k-205)。
- 视口宽度小于 `768px` 时，界面切换到独立的移动端外壳（`crates/kith-ui/src/mobile/`）：画布铺满状态栏和 home indicator 区域并按安全区留白（iOS 主屏独立 PWA 下修正视口高度不足造成的底部重复留白）、单行顶部栏、全宽对话与带标签条的预览、滑出式左侧会话与右侧面板抽屉、单行胶囊输入栏（`+` 打开添加图片、权限、模型（含思考强度）、上下文用量环与草稿项目的合并面板，点其他区域收起软键盘），以及列表/详情两段式设置页；桌面宽度布局保持不变。尺寸见[界面设计规范](design.md#移动端外壳)。
- 页面背景、顶部状态栏条和 `theme-color` 跟随应用内当前主题更新，而不只跟随系统深浅色。
- 事件流在页面回到前台（`visibilitychange` / `pageshow`）、网络恢复（`online`）时刷新会话列表并按最后收到的持久事件序号续订；前台超过 45 秒没有收到数据或心跳时中止这条可能已失效的连接并重连。
- Web Push 长任务完成推送与真机中文输入法验证（K-118）尚未完成。

## 当前限制

- Web 通过服务端浏览接口选择项目目录、查看工作区文件树和文本预览，遵循 [architecture.md](architecture.md) §14 的远程浏览限制。
- 长会话渲染采用与桌面端共用的虚拟列表，见 [architecture.md §14.3](architecture.md#143-桌面和-web-的界面k-170k-205)。登录后显示下载量、编译和图形界面初始化阶段，下载停滞或初始化超时可重新加载。登录页按深浅色自适应，显示应用图标和当前访问的主机名，凭据输入框带显示/隐藏按钮，并提示可在桌面端「设置 → 远程访问」获取访问令牌和快速登录链接。
- 手机可直接通过 Tailscale Serve 的 HTTPS 地址用口令登录。使用设备 IP 的 HTTP 地址时，浏览器无法访问要求安全上下文的 WebGPU，Kith 使用 WebGL2。HTTPS 地址优先使用 WebGPU，可回退 WebGL2；最终取决于浏览器和设备的图形支持。
- 聊天内容和控件尚未完整暴露到浏览器无障碍树，见 K-117。真实中文输入法的组字和候选框位置仍需真机验证，见 K-118。
