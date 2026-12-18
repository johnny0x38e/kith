# Kith

以编程为核心的 agent，办公通过可开关的插件兼顾。纯 Rust；core 作为独立服务 `kithd`，CLI 为 `kith`，客户端为 GPUI Kit 桌面端与 Web(WASM)。

在桌面端和 Web 端，用侧栏顶部应用图标旁的下拉菜单切换 Kith Coding 和 Kith Office 工作区。点击侧栏顶部的「新建会话」可以直接开始。需要处理已有目录时，添加项目并点击项目旁的「新建会话」。同一项目可以在两个工作区中使用。

会话目录在 Git 仓库内时，标题旁显示当前分支和未提交的文件数。打开右侧「变更」可查看文件列表，包括在终端或其他编辑器里修改的文件。

对话区宽度达到 640px 且你已发送至少两条消息时，左侧会显示对应的短线。悬停可预览问答，点击可跳回原文。

模型工作时可以继续发消息。默认在下一步开始前插入当前回合，也可以在「设置 → 通用」改为排队或立即发送。输入框上方列出待处理消息，点击「引导」或「排队」切换类型，点击上箭头打断当前回合并立即发送。

在「设置 → 权限」中管理允许、询问和拒绝规则。新会话默认使用 Auto。输入框中的权限菜单只切换当前会话。**Beast 跳过审批并关闭命令沙箱**，拒绝规则仍生效。仅在信任会话内容和执行环境时使用，详见[权限模式与审批](docs/architecture.md#72-权限模式与审批)。

在「设置 → 外观」里选择应用图标、主题和字号。在「设置 → 内容预览」里选择独立视图或并排视图，设置代码差异的默认视图、软换行和变更标记。打开文件后，点击标签栏右侧的按钮可临时切换内容布局。点击会话名称返回对话，点击内容标签重新查看文件。

- 开发者入口：[`AGENTS.md`](AGENTS.md)（crate 地图、构建与测试、代码约定、文档地图）。
- 产品目标、路线图、任务与进度：[`docs/plan/ROADMAP.md`](docs/plan/ROADMAP.md)、[`docs/plan/TASKS.md`](docs/plan/TASKS.md)、[`docs/plan/PROGRESS.md`](docs/plan/PROGRESS.md)。
- 命令行、HTTP API 和环境变量一览：[`docs/reference.md`](docs/reference.md)。
- 版本变更见 [`CHANGELOG.md`](CHANGELOG.md)。

## 下载安装

从 [GitHub Releases](https://github.com/johnny0x38e/kith/releases) 下载对应平台和架构的发布文件，同时下载同一版本的 `SHA256SUMS`。安装前在下载目录核对：

```sh
# Linux
sha256sum -c SHA256SUMS --ignore-missing

# macOS
shasum -a 256 -c SHA256SUMS --ignore-missing
```

`--ignore-missing` 允许只下载了部分文件。Windows 可以用 PowerShell 的 `Get-FileHash <文件> -Algorithm SHA256`，再和 `SHA256SUMS` 里的值比较。Apple 芯片选 `macos-arm64`，Intel Mac 选 `macos-x86_64`。已有旧版数据时，先备份并为新版指定新的 `KITH_HOME`。预发布版不迁移旧库，也不含发行者签名和 macOS 公证。

- **Desktop（macOS）**：打开 `.dmg`，把 `Kith.app` 拖入「应用程序」。若系统阻止打开，核对来源后到「系统设置 → 隐私与安全性」选择「仍要打开」。CLI 位于 `Kith.app/Contents/MacOS/`。
- **Desktop（Windows）**：运行 `Kith-Desktop-<版本>-windows-x86_64-setup.exe`，默认安装到当前用户目录，可选把 `kith` 加入 `PATH`。SmartScreen 提示时核对来源后选择「仍要运行」。
- Windows 自带的 PowerShell 5.1 可以运行 shell 工具，无需另装 PowerShell 7。安装新解释器后重启 `kithd`，选择顺序见[架构 §7.3](docs/architecture.md#73-shell-命令分析m1)。若沙箱报告 `command blocked`，请在系统终端运行 `kith doctor` 查看原因。
- Windows 和 Linux 桌面端可从「视图」菜单打开命令面板或切换左右侧栏。
- **Desktop（Linux）**：Debian / Ubuntu 安装 `.deb`（`sudo apt install ./Kith-Desktop-<版本>-linux-x86_64.deb`），Fedora / RHEL 安装 `.rpm`（`sudo dnf install ./Kith-Desktop-<版本>-linux-x86_64.rpm`）；安装后提供 `kith-desktop`、`kithd`、`kith` 和桌面入口。
- **Server（无图形环境）**：下载对应平台的 `.tar.gz` 或 `.zip` 压缩包，解压后直接运行 `kithd`，在同一目录用 `kith` 管理服务；也可在解压目录执行 `sh install.sh` 或 `./install.ps1` 安装或原地覆盖升级（覆盖前会先停止已运行的 `kithd`，原为用户服务运行时升级后自动重新启动）。Unix 安装脚本会把 `kith`、`kithd` 链接到 `~/.local/bin` 并在需要时写入 shell 配置的 PATH（当前终端可先 `export PATH="$HOME/.local/bin:$PATH"` 或开新终端）；Windows 会加入用户 PATH，需开新终端生效。卸载时在安装目录执行 `sh uninstall.sh` 或 `./uninstall.ps1`，会停止并删除用户服务、删除安装目录和命令链接；用户目录和应用数据目录默认保留，加 `--purge` / `-Purge` 才一并删除。浏览器访问 `http://127.0.0.1:9495`。跨机器使用见[从另一台电脑连接](#从另一台电脑连接)。
- **覆盖安装**：表结构未变化时，各平台桌面安装包和 Server 安装脚本均支持原地覆盖安装。Windows 安装程序和 Server 脚本会在替换文件前停止该目录中正在运行的 `kithd`；桌面端启动时若发现本机 `kithd` 版本与自身不一致且当前没有运行中的会话，会自动重启本机 `kithd`（有运行中会话或连接远程服务时保持原进程不变）。

## 从源码运行 / Run from source

### 先决条件

- **Rust 工具链**：版本固定在 `rust-toolchain.toml`（含 rustfmt、clippy 和 `wasm32-unknown-unknown` 目标）。装好 [rustup](https://rustup.rs) 后，在仓库里第一次运行 cargo 会自动安装。
- **[just](https://github.com/casey/just)**：所有命令都走 `just`，在仓库根目录运行 `just` 可列出全部命令。
- **C 编译器**：SQLite 随 `rusqlite` 一起编译（macOS 装 Xcode 命令行工具，Windows 装 Visual Studio Build Tools，Linux 装 `clang`）。
- **桌面端的系统库（GPUI）**：Linux（Debian / Ubuntu）需要
  `pkg-config libxkbcommon-dev libxkbcommon-x11-dev libwayland-dev libxcb1-dev libx11-xcb-dev libxcb-xkb-dev libxcb-shape0-dev libxcb-xfixes0-dev libfontconfig-dev libfreetype-dev libvulkan-dev mesa-vulkan-drivers libasound2-dev libssl-dev libegl1-mesa-dev libgbm-dev clang cmake`，
  与 CI 里安装的一致（以 `.github/workflows/ci.yaml` 为准）。macOS 和 Windows 的 CI 只装了工具链和 just，没有额外的系统包。
- **Web 端才需要**：与 `Cargo.lock` 里 `wasm-bindgen` 版本一致的 `wasm-bindgen-cli`（目前是 0.2.130）：`cargo install wasm-bindgen-cli --version 0.2.130`。

### 启动

```sh
# 终端 1：启动 kithd（默认监听 127.0.0.1:9495）
just kithd

# 终端 2：启动桌面端（开 gpui feature，首次编译较慢）
just desktop
```

- 用 `kith paths` 查看用户目录和应用数据目录。配置、凭据、扩展和工作区默认在 `~/.kith`，数据库和运行状态按平台存放，见[目录布局](docs/data-model.md#目录布局)。全局 MCP 服务统一写在 `~/.kith/mcp.json`。已安装后台服务的用户升级时请[重新安装服务](docs/reference.md#3-命令行-kith)，以便保存新的目录参数。
- 桌面端连 `http://127.0.0.1:9495`（`KITH_URL` 可改）。如果没有先启动 `kithd`，它会尝试自动启动本机的 `kithd`（找同目录的 `kithd` 或 `PATH` 里的，或用 `KITHD_BIN` 指定；`KITH_NO_AUTOSTART=1` 关闭自动启动）。从源码运行时，先自己 `just kithd` 最省事。
- 预发布阶段不提供旧数据库的迁移；数据库的表结构和当前 `kithd` 不一致时，`kithd` 会拒绝启动并给出提示。

### 从另一台电脑连接

在运行 `kithd` 的 A 机上执行 `just kith device add MacBook --expires-in 90d`，保存只显示一次的设备令牌。B 机启动桌面端，进入「设置 → 服务器连接 → 远程服务」。

如果 A 机已经按[远程部署](docs/web.md#远程部署)启用 HTTPS，填写证书对应的服务器地址。如果 A 机使用默认监听地址，在 B 机打开 SSH 隧道并保持连接。将下面的用户名和地址换成 A 机的实际值。

```sh
ssh -N -o ExitOnForwardFailure=yes -L 127.0.0.1:19495:127.0.0.1:9495 user@192.168.1.167
```

使用隧道时，远程服务地址填 `http://127.0.0.1:19495`。输入设备令牌，点击「测试连接」，成功后点击「保存并连接」。侧栏的「添加项目」可以浏览 A 机目录，命令也在 A 机上运行。切回本机时选择「本机服务」，再点「保存并连接」。切换会关闭当前窗口里的会话标签并清空未发送的草稿。

### 配置模型服务的 API key

使用 Command Code 时，先在「设置 → 模型」刷新列表并启用要用的模型。点击输入框旁的模型名可以切换模型，思考选项随模型变化，选择按服务商和模型分别保存。自定义服务商和能力覆盖见[模型设置](docs/data-model.md#模型设置)。

在「设置 → 模型」中可以为 [Auto 权限分类器](docs/architecture.md#74-自动审批auto-模式)单独选择模型。默认跟随当前会话模型。

在桌面端或 Web 端的设置页选择服务提供方（DeepSeek、Anthropic、OpenAI、Command Code）和模型，填入 API key，点「保存提供方」，还可以「测试连接」。保存后立即生效，不用重启 `kithd`。key 写进 `~/.kith/credentials/api-keys.toml`，不进数据库，也不写进 `config.toml`。

也可以在启动 `kithd` 时用环境变量提供，例如 `DEEPSEEK_API_KEY=... just kithd`；变量名见 [`docs/reference.md`](docs/reference.md) §4。`kith doctor` 可检查 kithd、令牌、API key 和数据库是否正常。

### 命令行 `kith`

安装包用户直接运行 `kith`，从源码运行时在命令前加 `just`。用 `kith --help` 查看入口，`kith service --help` 查看服务操作，`kith service install --help` 查看安装选项。帮助无需连接后台服务，`kith --locale zh-CN --help` 可切到中文。

如需后台常驻，在未启动其他 kithd 实例时执行 `kith service install --enable --now`。Linux 使用用户服务，登录同一账号后通过 `systemctl --user status kithd` 查询。桌面端直接启动的进程可以用 `kith status` 查询，系统服务列表中可能没有记录。

`kith` 从 `~/.kith/credentials/token` 读取令牌（或用 `KITH_TOKEN` / `--token`），连接 `kithd`：

```sh
just kith run "解释一下这个仓库的结构"   # 单次运行：流式输出，遇到审批在终端里问
just kith chat                            # 交互式对话
just kith project list                    # 已登记的项目
just kith status                          # 当前地址能否连接、默认模型和本机目录
just kith service status                  # 只查本机用户服务
just kith --help
just kith service --help
just kith service install --help
```

新会话默认按当前工作目录登记项目，也可用 `--cwd` 指定目录，或用 `--project <项目 ID>` 在已登记项目的根目录建会话。全部子命令和选项见 [`docs/reference.md`](docs/reference.md) §3。

### Web 端

```sh
just web-build
just kithd
```

浏览器打开 `http://127.0.0.1:9495/`，用 `~/.kith/credentials/token` 里的令牌登录。源码运行时 `kithd` 会自动找到 `crates/kith-web/www`，不需要传 `--web-dir`。构建细节、远程访问（TLS、口令、设备令牌）见 [`docs/web.md`](docs/web.md)。

### 本地构建与打包

在对应平台上执行 `just dist` 会构建 Web 资源和三个原生程序，调用 `packaging/package.sh` 在 `dist/` 生成安装包；也可以用 `just dist-macos-arm64`、`just dist-macos-x86_64`、`just dist-linux-x86_64`、`just dist-windows-x86_64` 指定平台。

需要的工具：

- Rust 1.100.1 和 `just`。
- `wasm-bindgen-cli` 0.2.130，版本必须与 `Cargo.lock` 一致。可以先确认：`wasm-bindgen --version`。没有就运行 `cargo install wasm-bindgen-cli --version 0.2.130 --locked`，或按 `.github/workflows/prerelease.yaml` 的地址下载预编译包。
- Linux 打包 Desktop 还需要 `nfpm` 2.43.0 和 GPUI 系统依赖。各发行版都可以使用 nfpm 的 Linux x86_64 release 包；下面的常见错误一节给出安装步骤。
- macOS 需要 Xcode 命令行工具；Windows 需要 Git Bash、`7z` 和 Inno Setup 6（`ISCC`）。

`nfpm` 和 `wasm-bindgen` 如果装在 `~/.local/bin`，要把这个目录加进当前 shell 的 `PATH`：

```sh
export PATH="$HOME/.local/bin:$PATH"
hash -r
command -v nfpm wasm-bindgen
```

脚本只能在对应系统上运行。在 Apple Silicon Mac 上交叉编译 `macos-x86_64` 需要先安装对应的 Rust target，并用 Rosetta 运行打包后的冒烟测试。产物包含当前平台的 Desktop 安装包和 Server 压缩包。

打包过程中终端会先后出现两段 `kithd listening` 日志（端口是 `19495`，Server 包和 Desktop 包先后复用这个端口）。这是 `packaging/package.sh` 的冒烟测试：它用临时目录里的 `kith` 和 `kithd` 逐个检查 Server 包和 Desktop 包，启动临时 `KITH_HOME`、请求 `/healthz` 和 `/v1/version`、确认 Web 资源完整，然后立即结束进程并删除临时目录。它不会安装系统服务，也不会写入 `~/.kith`；日志里的 `default_model=unconfigured` 属于正常现象。

打包完成后会生成 `dist/SHA256SUMS` 和说明校验方法的 `dist/VERIFY.md`，用下面的命令校验：

```sh
just verify-dist
```

发布到 GitHub Releases 仍由 `.github/workflows/prerelease.yaml` 完成。

运行 `just dist` 时如果看到：

- `wasm-bindgen not found`：`wasm-bindgen-cli` 没装，或 `wasm-bindgen` 不在 `PATH`。Linux 可以用预编译包：

    ```sh
    tool=wasm-bindgen-0.2.130-x86_64-unknown-linux-musl
    mkdir -p "$HOME/.local/bin" /tmp/kith-wasm-bindgen
    curl -fL --retry 3 \
      "https://github.com/wasm-bindgen/wasm-bindgen/releases/download/0.2.130/$tool.tar.gz" \
      -o "/tmp/kith-wasm-bindgen/$tool.tar.gz"
    (cd /tmp/kith-wasm-bindgen && \
      echo '9687f3bb551b9f66f37ed32a40d7913a00f7962db653054e56857bc306c3227f  wasm-bindgen-0.2.130-x86_64-unknown-linux-musl.tar.gz' | sha256sum -c -)
    tar -xzf "/tmp/kith-wasm-bindgen/$tool.tar.gz" -C /tmp/kith-wasm-bindgen
    cp "/tmp/kith-wasm-bindgen/$tool/wasm-bindgen" "$HOME/.local/bin/wasm-bindgen"
    chmod +x "$HOME/.local/bin/wasm-bindgen"
    ```

- `nfpm not found`：Linux 打包 Desktop 需要 nfpm 2.43.0。可以用 release 包并核对 `.github/workflows/prerelease.yaml` 里的校验和：

    ```sh
    tool=nfpm_2.43.0_Linux_x86_64.tar.gz
    mkdir -p "$HOME/.local/bin" /tmp/kith-nfpm
    curl -fL --retry 3 \
      "https://github.com/goreleaser/nfpm/releases/download/v2.43.0/$tool" \
      -o "/tmp/kith-nfpm/$tool"
    (cd /tmp/kith-nfpm && \
      echo 'a80d5f724ed70b192ffa8a2bde469c013cef559c8afa3441eb51dd9a918beb6b  nfpm_2.43.0_Linux_x86_64.tar.gz' | sha256sum -c -)
    tar -xzf "/tmp/kith-nfpm/$tool" -C "$HOME/.local/bin" nfpm
    chmod +x "$HOME/.local/bin/nfpm"
    export PATH="$HOME/.local/bin:$PATH"
    hash -r
    ```

如果新终端里还需要使用这两个工具，把 `export PATH=...` 写进 `~/.bashrc` 或 `~/.profile`。在 Zed 等图形程序的任务里运行时，要确保它们启动时能读到同一个 `PATH`。

## 开发

构建、测试、代码约定和文档地图见 [`AGENTS.md`](AGENTS.md)。

## 许可证

Apache-2.0，全文见 [`LICENSE`](LICENSE)。
