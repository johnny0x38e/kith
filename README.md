# Hestor

通用 agent 应用（办公 + 编码；家庭 / 小团队）。纯 Rust；core 作为独立服务 `hestd`，CLI 为 `hest`，客户端为 GPUI Kit 桌面端与 Web(WASM)。

- 架构文档：[`docs/architecture.md`](docs/architecture.md)（含路线图 M0–M3 与开放问题）
- 状态：**架构草案 + 可编译骨架**（仅本地仓库，未推送）

## Workspace

| crate | 作用 |
|---|---|
| `hestor-protocol` | 线上数据类型（wasm 可编） |
| `hestor-tools` | `Tool` trait + 内置 read/write/edit/glob/grep/bash |
| `hestor-plugin-api` | 插件契约（manifest、Plugin/Hook/MemoryProvider） |
| `hestor-core` | agent 主循环、Provider trait、权限引擎、压缩、subagent |
| `hestor-store` | SQLite 迁移与持久化 |
| `hestor-client` | 前端共用的 Transport 抽象 |
| `hestd` | 守护进程（axum，HTTP+SSE） |
| `hest` | CLI |
| `hestor-desktop` | GPUI Kit 桌面端（`gpui` feature，默认关闭） |

## 开发

```sh
cargo check --workspace
cargo test --workspace
cargo run -p hestd            # 127.0.0.1:7433 ; curl localhost:7433/v1/version
cargo check -p hestor-desktop --features gpui   # 工具链固定 1.100.1；Linux 需图形系统库，见 docs §14.2
```
