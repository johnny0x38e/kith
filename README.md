# Kith

以编程为核心的 agent，办公通过可开关的插件兼顾。纯 Rust；core 作为独立服务 `kithd`，CLI 为 `kith`，客户端为 GPUI Kit 桌面端与 Web(WASM)。

- **编程优先**：会话在项目目录里跑，标题旁显示分支和未提交改动，工具调用可审批、可沙箱。
- **办公按需**：只有一种模式，办公能力（文档、表格、演示稿等）靠插件开关，不用的不占上下文。
- **单 owner 多端**：桌面端、Web 和 CLI 连同一个 `kithd`，也可以从另一台电脑连过来。

## 安装

从 [GitHub Releases](https://github.com/johnny0x38e/kith/releases) 下载对应平台和架构的文件，连同同一版本的 `SHA256SUMS`，先核对：

```sh
# Linux
sha256sum -c SHA256SUMS --ignore-missing

# macOS
shasum -a 256 -c SHA256SUMS --ignore-missing
```

`--ignore-missing` 允许只下载部分文件；Windows 用 `Get-FileHash <文件> -Algorithm SHA256` 和 `SHA256SUMS` 里的值比对。Apple 芯片选 `macos-arm64`，Intel Mac 选 `macos-x86_64`。

- **macOS 桌面端**：打开 `.dmg`，把 `Kith.app` 拖入「应用程序」。若系统阻止打开，核对来源后到「系统设置 → 隐私与安全性」选择「仍要打开」。CLI 位于 `Kith.app/Contents/MacOS/`，可在桌面端「设置 → 关于 → 命令行工具」中一键软链到 `/usr/local/bin/kith` 或 `~/.local/bin/kith`。
- **Windows 桌面端**：运行 `Kith-Desktop-<版本>-windows-x86_64-setup.exe`，默认安装到当前用户目录，可选把 `kith` 加入 `PATH`。SmartScreen 提示时核对来源后选择「仍要运行」。
- **Linux 桌面端**：Debian / Ubuntu 安装 `.deb`（`sudo apt install ./Kith-Desktop-<版本>-linux-x86_64.deb`），Fedora / RHEL 安装 `.rpm`（`sudo dnf install ./Kith-Desktop-<版本>-linux-x86_64.rpm`）；安装后提供 `kith-desktop`、`kithd`、`kith` 和桌面入口。
- **无图形环境**：下载 `.tar.gz` 或 `.zip`，解压后直接运行 `kithd`，同目录的 `kith` 用来管理服务；也可以执行 `sh install.sh` 或 `./install.ps1` 安装或原地覆盖升级。交互终端下会先确认安装，首次安装完成后询问是否立即执行 `kith service install --enable --now` 注册并启动后台服务；覆盖升级时若旧服务正在运行会自动重启。无 TTY 或传入 `--yes` / `--start` / `--no-start`（Windows `-Yes` / `-Start` / `-NoStart`）时静默安装。`install.sh` 从 `/dev/tty` 读取输入以兼容 `curl ... | sh`。Unix 脚本把 `kith`、`kithd` 链接到 `~/.local/bin` 并按需写入 shell 配置的 PATH，Windows 会加入用户 PATH，都需要开新终端生效（当前终端可先 `export PATH="$HOME/.local/bin:$PATH"`）。卸载用 `sh uninstall.sh` 或 `./uninstall.ps1`，用户目录和应用数据目录默认保留，加 `--purge` / `-Purge` 一并删除。浏览器访问 `http://127.0.0.1:9495`，跨机器使用见[从另一台电脑连接](#从另一台电脑连接)。

**覆盖安装**：表结构未变化时，各平台安装包和 Server 脚本都支持原地覆盖；替换文件前会先停止该目录里正在运行的 `kithd`。桌面端启动时若发现本机 `kithd` 版本与自身不一致且当前没有运行中的会话，会自动重启本机 `kithd`；有运行中会话或连着远程服务时保持原进程不变。

**预发布版**不含发行者签名和 macOS 公证，也不迁移旧数据。已有旧版数据时先备份，再用 `KITH_DATA_HOME` 指向新的应用数据目录——数据库在 `<KITH_DATA_HOME>/database/` 下，只改 `KITH_HOME` 移不走它。

## 快速上手

点侧栏顶部的「新建会话」直接开始；要处理已有目录，先「添加项目」，再点项目旁的「新建会话」。会话目录在 Git 仓库内时，标题旁显示当前分支和未提交的文件数，右侧「变更」列出具体文件。

模型工作时可以继续发消息：默认在下一步开始前插入当前回合，也可以在「设置 → 通用」改为排队或立即发送，输入框上方能看到待处理的消息。新会话默认使用 Auto 权限模式，在「设置 → 权限」里管理规则；**Beast 跳过审批并关闭命令沙箱**，仅在信任会话内容和执行环境时使用。

界面各区域、模型与思考选项、外观和内容预览的完整说明见 [`docs/usage.md`](docs/usage.md)。

## 从源码运行

### 先决条件

- **Rust 工具链**：版本固定在 `rust-toolchain.toml`（含 rustfmt、clippy 和 `wasm32-unknown-unknown` 目标）。装好 [rustup](https://rustup.rs) 后，在仓库里第一次运行 cargo 会自动安装。
- **[just](https://github.com/casey/just)**：所有命令都走 `just`，在仓库根目录运行 `just` 可列出全部命令。
- **C 编译器**：SQLite 随 `rusqlite` 一起编译（macOS 装 Xcode 命令行工具，Windows 装 Visual Studio Build Tools，Linux 装 `clang`）。
- **桌面端的系统库（GPUI）**：Linux（Debian / Ubuntu）需要
  `pkg-config libxkbcommon-dev libxkbcommon-x11-dev libwayland-dev libxcb1-dev libx11-xcb-dev libxcb-xkb-dev libxcb-shape0-dev libxcb-xfixes0-dev libfontconfig-dev libfreetype-dev libvulkan-dev mesa-vulkan-drivers libasound2-dev libssl-dev libegl1-mesa-dev libgbm-dev clang cmake`。
  macOS 和 Windows 不需要额外的系统包。
- **Web 端才需要**：与 `Cargo.lock` 里 `wasm-bindgen` 版本一致的 `wasm-bindgen-cli`（目前是 0.2.130）：`cargo install wasm-bindgen-cli --version 0.2.130`。release Web 构建还需要 Binaryen 的 `wasm-opt`，安装步骤见 [Web 构建](docs/web.md#本地运行)。

打安装包还要 `nfpm`、`7z`、Inno Setup 等平台工具，见 [`docs/packaging.md`](docs/packaging.md)。

### 启动

```sh
# 终端 1：启动 kithd（默认监听 127.0.0.1:9495）
just kithd

# 终端 2：启动桌面端（开 gpui feature，首次编译较慢）
just desktop
```

桌面端连 `http://127.0.0.1:9495`；没有先启动 `kithd` 时它会尝试自动启动同目录或 `PATH` 里的 `kithd`。地址、自动启动和令牌的变量见 [`docs/reference.md`](docs/reference.md) §4；从源码运行时先自己 `just kithd` 最省事。

用 `kith paths` 查看用户目录和应用数据目录：配置、凭据、扩展和全局 `mcp.json` 在 `<KITH_HOME>`（默认 `~/.kith`），数据库和日志在应用数据目录，见[目录布局](docs/data-model.md#目录布局)。已安装后台服务的用户升级时请[重新安装服务](docs/reference.md#3-命令行-kith)，以便保存新的目录参数。

表结构和当前 `kithd` 不一致时，`kithd` 会拒绝启动并给出提示。

### 从另一台电脑连接

在运行 `kithd` 的 A 机上签发设备令牌：可在「设置 → 远程设备」创建，或执行 `kith device add MacBook --expires-in 90d`（从源码运行时给命令加 `just` 前缀）。保存只显示一次的设备令牌。

若 A 机由本机 Desktop 管理，在「设置 → 远程设备」打开远程入口，并复制候选地址。这个开关默认关闭，重启后默认不恢复。SSH 隧道和反向代理不受它控制。A 机已按[远程部署](docs/web.md#远程部署)启用 HTTPS 时，填写证书对应的服务器地址；A 机只监听回环地址时，在 B 机打开 SSH 隧道并保持连接（用户名和地址换成 A 机的实际值）：

```sh
ssh -N -o ExitOnForwardFailure=yes -L 127.0.0.1:19495:127.0.0.1:9495 user@192.168.1.167
```

B 机启动桌面端，进入「设置 → 服务器连接」，在「添加远程服务」填写地址和设备令牌。使用隧道时地址填 `http://127.0.0.1:19495`。点「测试连接」，成功后保存。侧栏的「添加项目」可以浏览 A 机目录，命令也在 A 机上运行。Desktop 可以同时保存多台远程服务。

### Web 端

```sh
just web-build
just kithd
```

执行 `kith web` 直接打开本机 Web 并自动登录，也可以在浏览器手动打开 `http://127.0.0.1:9495/` 并用 `<KITH_HOME>/credentials/token` 里的令牌登录。跨网络访问及扫码登录见 [Web 部署](docs/web.md#tailscale-访问)。源码运行时 `kithd` 会自动找到 `crates/kith-web/www`，不需要传 `--web-dir`。构建细节、TLS、口令、设备令牌和跨域见 [`docs/web.md`](docs/web.md)。

## 配置模型服务的 API key

桌面端或 Web 端打开「设置 → 模型」，选服务提供方（DeepSeek、Anthropic、OpenAI、Command Code）和模型，填入 API key，点「保存」，还可以「测试连接」；用 Command Code 时要先刷新列表并启用要用的模型。保存后立即生效，不用重启 `kithd`。key 写进 `<KITH_HOME>/credentials/api-keys.toml`，不进数据库，也不写进 `config.toml`。

也可以在启动 `kithd` 时用环境变量提供，例如 `DEEPSEEK_API_KEY=... just kithd`；变量名见 [`docs/reference.md`](docs/reference.md) §4。`kith doctor` 可检查 kithd、令牌、API key 和数据库是否正常。

## 命令行 `kith`

安装包用户直接运行 `kith`，从源码运行时在命令前加 `just`。`kith --help` 看入口，`kith service --help` 看服务操作，`kith service install --help` 看安装选项；帮助无需连接后台服务，`kith --locale zh-CN --help` 可切到中文。

```sh
kith run "解释一下这个仓库的结构"   # 单次运行：流式输出，遇到审批在终端里问
kith chat                           # 交互式对话
kith project list                   # 已登记的项目
kith status                         # 当前地址能否连接、默认模型和本机目录
```

需要后台常驻时，在未启动其他 `kithd` 实例时执行 `kith service install --enable --now`。Linux 使用用户服务，登录同一账号后通过 `systemctl --user status kithd` 查询；桌面端直接启动的进程可以用 `kith status` 查询，系统服务列表中可能没有记录。

`kith` 从 `<KITH_HOME>/credentials/token` 读取令牌，也可用 `KITH_TOKEN` 或 `--token` 指定。新会话默认按当前工作目录登记项目。全部子命令和选项见 [`docs/reference.md`](docs/reference.md) §3。

## 打包

在对应平台上执行 `just dist` 会构建 Web 资源和三个原生程序，在 `dist/` 生成安装包和 `SHA256SUMS`；`just verify-dist` 校验产物。平台工具、交叉编译、冒烟测试和常见错误见 [`docs/packaging.md`](docs/packaging.md)。

## 开发

构建、测试、代码约定和文档地图见 [`AGENTS.md`](AGENTS.md)。

## 文档

- 产品目标、路线图、任务与进度：[`docs/plan/ROADMAP.md`](docs/plan/ROADMAP.md)、[`docs/plan/TASKS.md`](docs/plan/TASKS.md)、[`docs/plan/PROGRESS.md`](docs/plan/PROGRESS.md)。
- 架构与实现：[`docs/architecture.md`](docs/architecture.md)；数据与配置：[`docs/data-model.md`](docs/data-model.md)；鉴权机制：[`docs/auth.md`](docs/auth.md)。
- 界面操作：[`docs/usage.md`](docs/usage.md)；本地打包：[`docs/packaging.md`](docs/packaging.md)。
- 命令行、HTTP API 和环境变量：[`docs/reference.md`](docs/reference.md)。
- 版本变更：[`CHANGELOG.md`](CHANGELOG.md)。

## 许可证

Apache-2.0，全文见 [`LICENSE`](LICENSE)。
