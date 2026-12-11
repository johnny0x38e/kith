# Kith

以编程为核心的 agent，办公通过可开关的插件兼顾。纯 Rust；core 作为独立服务 `kithd`，CLI 为 `kith`，客户端为 GPUI Kit 桌面端与 Web(WASM)。单用户：只服务 kithd 的 owner，没有多用户、profile、家庭或团队模式。

- 架构文档：[`docs/architecture.md`](docs/architecture.md)；数据模型：[`docs/data-model.md`](docs/data-model.md)。
- 路线图（M0–M5）、任务与进度：[`docs/plan/ROADMAP.md`](docs/plan/ROADMAP.md)、[`docs/plan/TASKS.md`](docs/plan/TASKS.md)、[`docs/plan/PROGRESS.md`](docs/plan/PROGRESS.md)。
- Web 客户端（远程访问自己的 kithd）启动方式见 [`docs/web.md`](docs/web.md)。

> 2026-12-09 转向：以编程为核心，办公通过可开关的插件兼顾；单用户。数据模型改为「owner + 项目 + 会话」，记忆分全局和项目两层。协议、存储、服务端和 UI 已切换为单 owner；剩余回归见 TASKS 的 M3.5。

## Workspace

| crate             | 作用                                                   |
| ----------------- | ------------------------------------------------------ |
| `kith-protocol`   | 线上数据类型（wasm 可编）                              |
| `kith-tools`      | `Tool` trait + 内置 read/write/edit/glob/grep/bash 等  |
| `kith-plugin-api` | 插件契约（manifest、Plugin/Hook/MemoryProvider）       |
| `kith-core`       | agent 主循环、Provider trait、权限引擎、压缩、subagent |
| `kith-store`      | SQLite 迁移与持久化                                    |
| `kith-i18n`       | Fluent 文案（en + zh-CN）                              |
| `kith-client`     | 前端共用的 Transport 抽象                              |
| `kith-ui`         | 桌面与 Web 共用的 GPUI 视图                            |
| `kith-web`        | GPUI WASM 浏览器入口                                   |
| `kithd`           | 守护进程（axum，HTTP+SSE）                             |
| `kith`            | CLI                                                    |
| `kith-desktop`    | GPUI Kit 桌面端（`gpui` feature，默认关闭）            |

## CLI 项目选择

新会话默认按当前工作目录登记项目，也可用 `--cwd` 指定目录。用 `kith project list` 查看已登记项目的 ID 和根目录，然后运行 `kith run "提示词" --project <项目 ID>` 或 `kith chat --project <项目 ID>`，在项目根目录创建会话。`--project` 不能与 `--cwd` 或 `--session` 同用。

## 开发

```sh
cargo check --workspace
cargo test --workspace
cargo run -p kithd            # 127.0.0.1:7433 ; curl localhost:7433/v1/version
cargo check -p kith-desktop --features gpui   # 工具链固定 1.100.1；Linux 需图形系统库，见 docs §14.2
```

## 许可证

Apache-2.0，全文见 [`LICENSE`](LICENSE)。
