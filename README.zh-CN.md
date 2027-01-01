<div align="center">
  <img src="assets/icons/flying.svg" alt="Kith logo" width="112" height="112" />

  <h1>Kith</h1>

  <p>基于 Rust 和 <a href="https://github.com/longbridge/gpui-kit">GPUI Kit</a> 构建的个人编程 Agent，提供桌面端、Web 端和命令行。</p>

  <p><a href="README.md">English</a> | 简体中文</p>

  <p>
    <a href="https://github.com/johnny0x38e/kith/actions/workflows/ci.yaml"><img src="https://github.com/johnny0x38e/kith/actions/workflows/ci.yaml/badge.svg" alt="CI" /></a>
    <a href="https://github.com/johnny0x38e/kith/releases"><img src="https://img.shields.io/github/v/release/johnny0x38e/kith?include_prereleases" alt="Release" /></a>
    <a href="LICENSE"><img src="https://img.shields.io/badge/license-Apache--2.0-blue.svg" alt="License: Apache-2.0" /></a>
    <a href="rust-toolchain.toml"><img src="https://img.shields.io/badge/Rust-1.100.1%2B-orange.svg" alt="Rust 1.100.1+" /></a>
    <img src="https://img.shields.io/badge/platforms-macOS%20%7C%20Linux%20%7C%20Windows%20%7C%20Web-lightgrey.svg" alt="Platforms: macOS | Linux | Windows | Web" />
  </p>

  <p><a href="#功能">功能</a> · <a href="#安装">安装</a> · <a href="#快速上手">快速上手</a> · <a href="#远程访问与-web-端">远程访问</a> · <a href="#命令行-kith">命令行</a> · <a href="#从源码构建与打包">从源码构建</a> · <a href="#文档">文档</a></p>
</div>

Kith 在你的项目目录里读取和修改代码、执行命令，并显示改动。从 Agent 循环、模型适配、权限引擎、MCP 与插件运行时，到服务端、命令行和客户端，整套栈均用纯 Rust 构建，不依赖外部 Agent 框架，也无需 Python 或 Node 运行时。Agent 核心作为独立服务 `kithd` 运行，关闭客户端后会话仍会继续，你可以从另一个客户端接着工作。界面支持简体中文和英文。

> [!WARNING]
> Kith 目前处于 Beta 预发布阶段。发行包没有代码签名和公证。预发布版本之间不迁移数据，如需保留数据，请在升级前备份。如果数据库表结构与当前 `kithd` 不一致，`kithd` 会拒绝启动。此时删除数据目录下的 `database/` 文件夹，再重新启动 Kith 即可。删除后，数据库中的数据无法恢复。
>
> 默认数据目录：
>
> - macOS：`~/Library/Application Support/Kith`
> - Linux：`~/.local/share/kith`（或 `$XDG_DATA_HOME/kith`）
> - Windows：`%LOCALAPPDATA%\Kith`
>
> 运行 `kith paths` 可查看当前使用的目录。如果只指定了用户目录（通过 `--home` 或 `KITH_HOME`），数据会存放在该目录下的 `data/` 文件夹中。

## 功能

| 功能             | 说明                                                                                                                                                                                                                                                                     |
| ---------------- | ------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------ |
| 多端共用一个服务 | macOS、Windows 和 Linux 原生桌面端与 WebAssembly 客户端共用一套 [GPUI Kit](https://github.com/longbridge/gpui-kit) 界面。它们和 `kith` 命令行都连接同一个 `kithd`，使用同一组项目和会话。                                                                                |
| Git 工作区       | 添加项目目录后，可以在项目里创建会话。目录位于 Git 仓库内时，标题栏显示当前分支和未提交文件数，「变更」面板列出改动文件及增删行数。                                                                                                                                      |
| 系统沙箱         | Shell 命令、插件和 MCP 进程在操作系统沙箱中运行，沙箱限制它们可写的位置：macOS 使用 Seatbelt，Linux 使用 Landlock 和 seccomp（可用时再加上 bubblewrap），Windows 使用受限令牌。各平台的限制见 [OS 沙箱](docs/sandbox.md)。                                               |
| 权限控制         | **Ask** 模式下，只读以外的操作需要审批。默认的 **Auto** 模式自动允许常规操作，遇到高风险操作会询问。**Beast** 模式跳过审批，并关闭当前会话的命令沙箱，仅在信任会话内容和执行环境时使用。你可以设置全局或项目级规则，对指定的命令、文件、网站和工具选择允许、询问或拒绝。 |
| MCP 服务器和插件 | MCP 服务器支持 stdio、Streamable HTTP 和 SSE，全局配置一次后，可以按项目启用或停用。可选插件默认关闭，只在会话使用时启动。关闭的插件不会向模型上下文添加工具、提示词或 skills。Kith 还支持 skills，以及全局和项目两层记忆。                                              |
| 远程访问         | 在你的开发机上运行 `kithd`，再从另一台电脑的桌面端或浏览器连接，也可以使用手机浏览器或安装好的 PWA。命令始终在运行 `kithd` 的机器上执行。                                                                                                                                |

## 安装

从 [GitHub Releases](https://github.com/johnny0x38e/kith/releases) 下载对应平台和架构的安装包，以及同一版本的 `SHA256SUMS`。Apple 芯片选 `macos-arm64`，Intel Mac 选 `macos-x86_64`。Linux 和 Windows 提供 x86_64 安装包。

**Desktop** 安装包包含桌面端、`kithd`、`kith` 命令行和 Web 界面。**Server** 安装包包含除桌面端以外的全部内容。

### 校验下载文件

把下载的文件和 `SHA256SUMS` 放在同一目录，执行：

```sh
# Linux
sha256sum -c SHA256SUMS --ignore-missing

# macOS
shasum -a 256 -c SHA256SUMS --ignore-missing
```

`--ignore-missing` 会跳过没有下载的文件。显示 `FAILED` 的文件不要安装。Windows 上用 PowerShell 执行下面的命令，把结果与 `SHA256SUMS` 中对应文件的值比较：

```powershell
Get-FileHash .\Kith-Desktop-<版本>-windows-x86_64-setup.exe -Algorithm SHA256
```

详见 [packaging/VERIFY.md](packaging/VERIFY.md)。

### 桌面端

- **macOS**：打开 `.dmg`，把 `Kith.app` 拖入「应用程序」。如果系统阻止打开，核对文件来源后，到「系统设置 → 隐私与安全性」选择「仍要打开」。命令行位于 `Kith.app/Contents/MacOS/`。在桌面端打开「设置 → 关于 → 命令行工具」，可以创建指向它的软链 `/usr/local/bin/kith` 或 `~/.local/bin/kith`。
- **Windows**：运行 `Kith-Desktop-<版本>-windows-x86_64-setup.exe`。默认安装给当前用户，可以把 `kith` 加入 `PATH`。SmartScreen 提示时，核对来源后选择「仍要运行」。
- **Linux**：Debian 或 Ubuntu 安装 `.deb`，Fedora 或 RHEL 安装 `.rpm`。两种包都会安装 `kith-desktop`、`kithd`、`kith` 和桌面启动项。

```sh
# Debian / Ubuntu
sudo apt install ./Kith-Desktop-<版本>-linux-x86_64.deb

# Fedora / RHEL
sudo dnf install ./Kith-Desktop-<版本>-linux-x86_64.rpm
```

### 无图形环境的服务端

解压 `Kith-Server-…` 压缩包（Linux 为 `.tar.gz`，macOS 和 Windows 为 `.zip`）。可以直接在解压后的目录运行 `kithd`，并用同目录的 `kith` 管理服务。要为当前用户安装，在该目录执行包内的脚本：

```sh
# macOS / Linux
sh install.sh
```

```powershell
# Windows
.\install.ps1
```

在交互终端中，脚本会先请你确认安装。首次安装完成后，还会询问是否执行 `kith service install --enable --now` 注册并启动后台服务。升级时，如果原来的服务正在运行，脚本会自动重启它。没有终端，或传入 `--yes`、`--start`、`--no-start`（Windows 为 `-Yes`、`-Start`、`-NoStart`）时，脚本不询问。

macOS 和 Linux 安装脚本把 `kith`、`kithd` 链接到 `~/.local/bin`，并按需把该目录写入 shell 配置。Windows 安装脚本把安装目录加入用户 `PATH`。安装后请打开新终端；在 macOS 和 Linux 上，也可以在当前终端执行 `export PATH="$HOME/.local/bin:$PATH"`。

`kithd` 启动后，用浏览器打开 `http://127.0.0.1:9495`，或参阅[远程访问与 Web 端](#远程访问与-web-端)。

卸载服务端用 `sh uninstall.sh` 或 `.\uninstall.ps1`。默认保留用户目录和应用数据目录；加上 `--purge`（Windows 为 `-Purge`）会一并删除。

### 原地升级

如果数据库表结构没有变化，直接安装新包覆盖旧版即可。桌面安装包和服务端安装脚本在替换文件前，会停止从该安装目录运行的 `kithd`。

桌面端启动时，如果发现本机 `kithd` 版本与自身不同，且没有正在运行的会话，会自动重启该服务。有会话正在运行，或连接的是远程服务时，保持原进程不变。

## 快速上手

### 配置模型服务

在桌面端或 Web 端打开「设置 → 模型」，选择服务商和模型，填入 API key，点击「保存」。也可以点击「测试连接」。保存后立即生效，不用重启 `kithd`。

| 服务商       | 环境变量            |
| ------------ | ------------------- |
| DeepSeek     | `DEEPSEEK_API_KEY`  |
| Anthropic    | `ANTHROPIC_API_KEY` |
| OpenAI       | `OPENAI_API_KEY`    |
| Command Code | `CMD_API_KEY`       |

使用 Command Code 时，先在设置中刷新模型列表，再启用要用的模型。使用 OpenAI 时，也可以在设置的模型页登录 ChatGPT 账号，或执行 `kith auth login`。要使用 Ollama、vLLM 等本地模型服务或其他兼容接口，选择「添加自定义服务商」。自定义服务商可以使用 OpenAI 兼容的 Chat Completions API 或 Anthropic Messages API。配置文件的写法见[模型设置](docs/data-model.md#模型设置)。

界面把 key 保存到 `<KITH_HOME>/credentials/api-keys.toml`，不会写入数据库或 `config.toml`。也可以在启动 `kithd` 时通过环境变量提供 key：

```sh
DEEPSEEK_API_KEY=... kithd
```

不存在 `providers.toml` 时，`kithd` 会根据 API key 自动发现 DeepSeek、Anthropic 和 OpenAI。Command Code 需要在设置页配置。服务地址变量和其他选项见[环境变量](docs/reference.md#4-环境变量)。

运行 `kith doctor` 可检查 `kithd`、端口、令牌、API key、数据库和沙箱。

### 开始会话

点击侧栏的「添加项目」选择目录，再点击项目旁的「新建会话」。要创建不属于任何项目的会话，在草稿页点击侧栏顶部的「新建会话」。

模型工作时可以继续发消息。默认情况下，新消息会在下一步开始前插入当前回合。你可以在「设置 → 通用」改为排队或立即发送。待处理的消息显示在输入框上方。

在终端进入项目目录后运行：

```sh
kith chat
```

界面、模型、思考选项、外观和内容预览的详细说明见[使用手册](docs/usage.md)。

### 数据存放位置

运行 `kith paths` 查看当前使用的目录。配置、凭据、扩展和全局 `mcp.json` 位于 `<KITH_HOME>`（默认 `~/.kith`）。数据库和日志位于应用数据目录 `<KITH_DATA_HOME>`。详见[目录布局](docs/data-model.md#目录布局)。如果已安装后台服务并更改了任一目录，请[重新安装服务](docs/reference.md#3-命令行-kith)以保存新路径。

## 远程访问与 Web 端

`kithd` 默认监听 `127.0.0.1:9495`。请把下面示例中的用户名和地址换成运行 `kithd` 的机器的实际值。

### 从另一台电脑连接

1. 在运行 `kithd` 的电脑 A 上，打开「设置 → 远程访问」签发设备令牌，或执行：

    ```sh
    kith device add MacBook --expires-in 90d
    ```

    保存令牌，它只显示一次。

2. 让另一台电脑 B 能够访问 A。如果 A 由本机桌面端管理，打开「设置 → 远程访问」，开启「允许局域网和直连访问」，复制一个候选地址。此开关默认关闭；除非开启「重启后恢复局域网和直连访问」，重启后不会恢复。SSH 隧道和反向代理不受这个开关控制。

    如果 A 已[配置 HTTPS](docs/web.md#远程部署)，使用证书对应的服务器地址。如果 A 只监听回环地址，在 B 上打开 SSH 隧道并保持连接：

    ```sh
    ssh -N -o ExitOnForwardFailure=yes -L 127.0.0.1:19495:127.0.0.1:9495 user@192.168.1.167
    ```

3. 在 B 上打开桌面端，进入「设置 → 服务列表 → 添加远程服务」，填写地址和设备令牌。使用上面的隧道时，地址填 `http://127.0.0.1:19495`。测试连接后保存。

在 B 上点击「添加项目」，可以浏览 A 上的目录。桌面端可以保存多台远程服务，并保持与它们的连接。

在 B 上使用命令行连接：

```sh
kith --url http://127.0.0.1:19495 --token kith_dev_... chat
```

### Web 端

发行包已包含 Web 界面。在运行 `kithd` 的机器上执行：

```sh
kith web
```

这会打开本机 Web 界面并自动登录。也可以手动打开 `http://127.0.0.1:9495/`，用 `<KITH_HOME>/credentials/token` 中的令牌登录。执行 `kith password set` 可以设置登录口令，改用口令登录。

要通过私有 Tailscale 网络访问 Kith，安装并登录 Tailscale，然后在「设置 → 远程访问 → Tailscale」启用 [Tailscale Serve](docs/web.md#tailscale-访问)。用下面的命令生成短效登录链接和二维码：

```sh
kith web --share https://<你的设备名>.ts.net --qr
```

Web 端构建、TLS、反向代理和移动端布局见 [Web 客户端](docs/web.md)，凭据和访问权限见[鉴权机制](docs/auth.md)。

## 命令行 `kith`

安装发行包后直接使用 `kith`。从源码运行时，在命令前加 `just`，例如 `just kith chat`。

```sh
kith run "解释一下这个仓库的结构"   # 运行一次：流式输出，在终端里请求审批
kith chat                           # 在终端里交互式对话
kith project list                   # 列出已登记的项目
kith session list                   # 列出会话
kith status                         # 查看连接、模型和本机存储状态
kith paths                          # 打印配置和数据目录
kith sandbox                        # 查看沙箱配置和探测状态
kith doctor                         # 诊断安装和运行问题
```

命令行从 `<KITH_HOME>/credentials/token` 读取令牌，也可以用 `KITH_TOKEN` 或 `--token` 指定。新会话默认把当前工作目录登记为项目。

要让 `kithd` 常驻后台，先停止已有的 `kithd` 实例，再执行：

```sh
kith service install --enable --now
```

这会注册用户服务：macOS 使用 launchd，Linux 使用 systemd 用户服务，Windows 使用任务计划程序。用 `kith service status` 和 `kith service logs -f` 查看服务状态。桌面端直接启动的进程可能不在系统服务列表中，可以用 `kith status` 查看。

后台服务未运行时也可以使用 `kith --help` 和 `kith service --help`。在子命令前加 `--locale zh-CN` 或 `--locale en` 可选择语言，例如 `kith --locale en --help`。全部命令和选项见[命令行参考](docs/reference.md#3-命令行-kith)。

## 从源码构建与打包

### 先决条件

- **Rust 1.100.1**：工具链版本固定在 [`rust-toolchain.toml`](rust-toolchain.toml)，包括 rustfmt、clippy 和 `wasm32-unknown-unknown` 目标。安装 [rustup](https://rustup.rs) 后，首次在仓库中运行 Cargo 会自动安装所需工具链。
- **[just](https://github.com/casey/just)**：在仓库根目录运行下面的命令。不带参数运行 `just` 可列出全部命令。
- **C 编译器**：SQLite 会随 `rusqlite` 一起编译。macOS 安装 Xcode 命令行工具，Windows 安装 Visual Studio Build Tools，Linux 安装 `clang`。Windows 上在 Git Bash 中构建。
- **桌面端所需的 Linux 系统库**：在 Debian 或 Ubuntu 上执行：

    ```sh
    sudo apt-get install pkg-config libxkbcommon-dev libxkbcommon-x11-dev libwayland-dev \
      libxcb1-dev libx11-xcb-dev libxcb-xkb-dev libxcb-shape0-dev libxcb-xfixes0-dev \
      libfontconfig-dev libfreetype-dev libvulkan-dev mesa-vulkan-drivers \
      libasound2-dev libssl-dev libegl1-mesa-dev libgbm-dev clang cmake
    ```

    macOS 和 Windows 不需要额外的系统库。

- **Web 构建工具**：安装与 `Cargo.lock` 中 `wasm-bindgen` 版本一致的 `wasm-bindgen-cli`（当前为 0.2.130）：

    ```sh
    cargo install wasm-bindgen-cli --version 0.2.130 --locked
    ```

    Release 模式构建 Web 端还需要 [Binaryen](https://github.com/WebAssembly/binaryen) 的 `wasm-opt`，见 [Web 端本地运行](docs/web.md#本地运行)。

### 从源码运行

```sh
git clone https://github.com/johnny0x38e/kith.git
cd kith

# 终端 1：启动 kithd（监听 127.0.0.1:9495）
just kithd
```

```sh
# 终端 2：启动桌面端（首次编译较慢）
just desktop
```

桌面端连接 `http://127.0.0.1:9495`。如果 `kithd` 没有运行，桌面端会尝试启动同目录或 `PATH` 中的 `kithd`。要在浏览器中使用 Web 端：

```sh
just web-build
just kithd
```

`just web-dev` 构建 Web 端的 debug 版本并启动 `kithd`，编译更快。从源码运行时，先用 `just web-build`（或 `just web-dev`）构建 Web 端，`kithd` 会自动使用构建结果。

### 打包

```sh
just dist          # 构建 Web 资源和原生程序，在 dist/ 生成安装包和 SHA256SUMS
just verify-dist   # 校验生成的安装包
```

请在目标平台上执行这些命令。部分平台还需要其他打包工具：Linux 需要 `nfpm`，Windows 需要 Git Bash、`7z` 和 Inno Setup 6。安装方法、交叉编译、冒烟测试和常见错误见[本地构建与打包](docs/packaging.md)。

## 文档

`docs/` 下的详细文档目前为中文。

| 文档                                           | 内容                        |
| ---------------------------------------------- | --------------------------- |
| [`docs/usage.md`](docs/usage.md)               | 桌面端和 Web 端使用说明     |
| [`docs/architecture.md`](docs/architecture.md) | 架构与实现                  |
| [`docs/data-model.md`](docs/data-model.md)     | 数据模型、目录和配置        |
| [`docs/reference.md`](docs/reference.md)       | 命令行、HTTP API 和环境变量 |
| [`docs/web.md`](docs/web.md)                   | Web 客户端和远程部署        |
| [`docs/auth.md`](docs/auth.md)                 | 鉴权机制                    |
| [`docs/sandbox.md`](docs/sandbox.md)           | 操作系统沙箱                |
| [`docs/design.md`](docs/design.md)             | 界面设计规范                |
| [`docs/packaging.md`](docs/packaging.md)       | 构建与打包                  |
| [`docs/TASKS.md`](docs/TASKS.md)               | 待办任务                    |
| [`CHANGELOG.md`](CHANGELOG.md)                 | 版本变更（中英双语）        |

构建、测试、代码约定和 crate 划分见 [`AGENTS.md`](AGENTS.md)。

## 许可证

Kith 使用 [Apache License 2.0](LICENSE)。第三方内容的归属声明见 [`NOTICE`](NOTICE)。
