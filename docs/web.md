# Web 客户端

Web 客户端与桌面端共用 `kith-ui`。浏览器通过同源 HTTP 和 SSE 连接 `kithd`；工具在运行 `kithd` 的机器上执行。

## 本地运行

安装与 `Cargo.lock` 中 `wasm-bindgen` 版本一致的 `wasm-bindgen-cli`（目前为 0.2.130），然后在仓库根目录执行：

```sh
just web-build
just kithd --web-dir crates/kith-web/www
```

打开 `http://127.0.0.1:7433/`，输入数据目录中 `token` 文件的内容。数据目录优先使用 `--home`，其次使用 `KITH_HOME`，默认是 `~/.kith`。浏览器用该令牌换取独立的 `HttpOnly; SameSite=Strict` 会话 Cookie，刷新后可继续使用；设置页可以退出登录。会话最多保持 12 小时，`kithd` 重启后需重新登录。HTTPS 下 Cookie 还带 `Secure` 属性。

`just web-build` 使用 release 构建，`just web-spike-build` 使用 debug 构建。两者都把浏览器文件写到 `crates/kith-web/www/pkg`，该目录不提交。没有提供 `--web-dir` 时，`kithd` 从数据目录的 `web` 子目录读取资源；也可用环境变量 `KITH_WEB_DIR` 指定目录。命令行参数优先于环境变量。

首次生成的资源包含 `index.html` 和 `pkg`；若要把构建结果放入该 `web` 子目录，需要一同复制。默认监听地址为回环地址。远程访问的部署和登录策略仍需后续任务处理。

## 跨域访问

默认不为跨域请求返回 CORS 授权。需要跨域时，用 `KITHD_CORS_ORIGINS` 配置逗号分隔的完整来源，例如：

```sh
KITHD_CORS_ORIGINS=https://app.example.com,http://localhost:3000 just kithd
```

来源必须包含 `http` 或 `https`、主机名和可选端口；不接受通配符、路径或 `null`。只有白名单中的来源收到 CORS 授权。Cookie 仍受浏览器的 `SameSite=Strict` 限制，允许跨域不代表跨站请求也会携带 Cookie；CLI 和其他客户端仍可使用 Bearer token。远程访问必须使用 TLS。

## 当前限制

- 浏览器不能直接读取运行 `kithd` 的机器上的工作目录；文件面板的本地目录浏览不可用。
- 聊天内容和控件尚未完整暴露到浏览器无障碍树，见 K-117。真实中文输入法的组字和候选框位置仍需真机验证，见 K-118。
- 界面尚不能回答 `ask_user` 提问，见 K-119。
