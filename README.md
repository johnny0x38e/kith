# Kith

通用 agent 应用（办公 + 编码；家庭 / 小团队）。纯 Rust；core 作为独立服务 `kithd`，CLI 为 `kith`，客户端为 GPUI Kit 桌面端与 Web(WASM)。

- 架构文档：[`docs/architecture.md`](docs/architecture.md)（含路线图 M0–M3 与开放问题）
- 进度：[`docs/plan/PROGRESS.md`](docs/plan/PROGRESS.md)；Web 客户端启动方式见 [`docs/web.md`](docs/web.md)。

## Workspace

| crate             | 作用                                                   |
| ----------------- | ------------------------------------------------------ |
| `kith-protocol`   | 线上数据类型（wasm 可编）                              |
| `kith-tools`      | `Tool` trait + 内置 read/write/edit/glob/grep/bash     |
| `kith-plugin-api` | 插件契约（manifest、Plugin/Hook/MemoryProvider）       |
| `kith-core`       | agent 主循环、Provider trait、权限引擎、压缩、subagent |
| `kith-store`      | SQLite 迁移与持久化                                    |
| `kith-client`     | 前端共用的 Transport 抽象                              |
| `kith-ui`         | 桌面与 Web 共用的 GPUI 视图                            |
| `kith-web`        | GPUI WASM 浏览器入口                                   |
| `kithd`           | 守护进程（axum，HTTP+SSE）                             |
| `kith`            | CLI                                                    |
| `kith-desktop`    | GPUI Kit 桌面端（`gpui` feature，默认关闭）            |

## 开发

```sh
cargo check --workspace
cargo test --workspace
cargo run -p kithd            # 127.0.0.1:7433 ; curl localhost:7433/v1/version
cargo check -p kith-desktop --features gpui   # 工具链固定 1.100.1；Linux 需图形系统库，见 docs §14.2
```
