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

## 从源码运行 / Run from source

目前没有预编译的安装包，只能从源码构建。最近的 alpha 标签是 `v0.1.0-alpha.1`，`main` 比它新；下面的步骤以 `main` 为准。

### 先决条件

- **Rust 工具链**：版本固定在 `rust-toolchain.toml`（1.100.1，含 rustfmt、clippy 和 `wasm32-unknown-unknown` 目标）。装好 [rustup](https://rustup.rs) 后，在仓库里第一次运行 cargo 会自动安装。
- **[just](https://github.com/casey/just)**：所有命令都走 `just`，在仓库根目录运行 `just` 可列出全部命令。
- **C 编译器**：SQLite 随 `rusqlite` 一起编译（macOS 装 Xcode 命令行工具，Windows 装 Visual Studio Build Tools，Linux 装 `clang`）。
- **桌面端的系统库（GPUI）**：Linux（Debian / Ubuntu）需要
  `pkg-config libxkbcommon-dev libxkbcommon-x11-dev libwayland-dev libxcb1-dev libx11-xcb-dev libxcb-xkb-dev libxcb-shape0-dev libxcb-xfixes0-dev libfontconfig-dev libfreetype-dev libvulkan-dev mesa-vulkan-drivers libasound2-dev libssl-dev libegl1-mesa-dev libgbm-dev clang cmake`，
  与 CI 里安装的一致（见 [`docs/architecture.md`](docs/architecture.md) §14.2）。macOS 和 Windows 的 CI 只装了工具链和 just，没有额外的系统包。
- **Web 端才需要**：与 `Cargo.lock` 里 `wasm-bindgen` 版本一致的 `wasm-bindgen-cli`（目前是 0.2.130）：`cargo install wasm-bindgen-cli --version 0.2.130`。

### 启动

```sh
# 终端 1：启动 kithd（默认监听 127.0.0.1:7433）
just kithd

# 终端 2：启动桌面端（开 gpui feature，首次编译较慢）
just desktop
```

- 首次启动 `kithd` 会创建数据目录 `~/.kith`（用 `KITH_HOME` 环境变量或 `--home` 改位置），里面有数据库 `kith.db`、本机登录令牌 `token`（权限 0600）、日志目录 `logs/` 和插件目录 `plugins/`。在设置页保存之后才会出现 `config.toml`、`providers.toml` 和 API key 文件 `api_keys.toml`（权限 0600）。
- 桌面端连 `http://127.0.0.1:7433`（`KITH_URL` 可改）。如果没有先启动 `kithd`，它会尝试自动启动本机的 `kithd`（找同目录的 `kithd` 或 `PATH` 里的，或用 `KITHD_BIN` 指定；`KITH_NO_AUTOSTART=1` 关闭自动启动）。从源码运行时，先自己 `just kithd` 最省事。
- 预发布阶段不提供旧数据库的迁移；数据库的表结构和当前 `kithd` 不一致时，`kithd` 会拒绝启动并给出提示。

### 配置模型服务的 API key

在桌面端或 Web 端的设置页选择服务提供方（DeepSeek、Anthropic、OpenAI）和模型，填入 API key，点「保存提供方」，还可以「测试连接」。保存后立即生效，不用重启 `kithd`。key 写进 `~/.kith/api_keys.toml`，不进数据库，也不写进 `config.toml`。

也可以在启动 `kithd` 时用环境变量提供：`DEEPSEEK_API_KEY`、`ANTHROPIC_API_KEY` 或 `OPENAI_API_KEY`，例如 `DEEPSEEK_API_KEY=... just kithd`。`kith doctor` 可检查 kithd、令牌、API key 和数据库是否正常。

### 命令行 `kith`

`kith` 从 `~/.kith/token` 读取令牌（或用 `KITH_TOKEN` / `--token`），连接 `kithd`：

```sh
just kith run "解释一下这个仓库的结构"   # 单次运行：流式输出，遇到审批在终端里问
just kith chat                            # 交互式对话
just kith project list                    # 已登记的项目
just kith daemon status                   # 也有 daemon start / stop
just kith --help
```

审批时输入 `a` 仅允许一次，`A` 在本项目总是允许，`s` 仅本会话，`g` 全局，`d` 拒绝。

### Web 端

```sh
just web-build                                  # release 构建 WASM，输出到 crates/kith-web/www/pkg
just kithd --web-dir crates/kith-web/www
```

浏览器打开 `http://127.0.0.1:7433/`，输入 `~/.kith/token` 里的令牌登录。远程访问（TLS、口令、设备令牌）见 [`docs/web.md`](docs/web.md)。

## 开发

```sh
cargo check --workspace
cargo test --workspace
cargo run -p kithd            # 127.0.0.1:7433 ; curl localhost:7433/v1/version
cargo check -p kith-desktop --features gpui   # 工具链固定 1.100.1；Linux 需图形系统库，见 docs §14.2
```

## 许可证

Apache-2.0，全文见 [`LICENSE`](LICENSE)。
