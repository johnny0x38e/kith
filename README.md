<div align="center">
  <img src="assets/icons/flying.svg" alt="Kith logo" width="112" height="112" />

  <h1>Kith</h1>

  <p>A personal coding agent built with Rust and <a href="https://github.com/longbridge/gpui-kit">GPUI Kit</a>, with desktop, Web, and command-line clients.</p>

  <p>English | <a href="README.zh-CN.md">简体中文</a></p>

  <p>
    <a href="https://github.com/johnny0x38e/kith/actions/workflows/ci.yaml"><img src="https://github.com/johnny0x38e/kith/actions/workflows/ci.yaml/badge.svg" alt="CI" /></a>
    <a href="https://github.com/johnny0x38e/kith/releases"><img src="https://img.shields.io/github/v/release/johnny0x38e/kith?include_prereleases" alt="Release" /></a>
    <a href="LICENSE"><img src="https://img.shields.io/badge/license-Apache--2.0-blue.svg" alt="License: Apache-2.0" /></a>
    <a href="rust-toolchain.toml"><img src="https://img.shields.io/badge/Rust-1.100.1%2B-orange.svg" alt="Rust 1.100.1+" /></a>
    <img src="https://img.shields.io/badge/platforms-macOS%20%7C%20Linux%20%7C%20Windows%20%7C%20Web-lightgrey.svg" alt="Platforms: macOS | Linux | Windows | Web" />
  </p>

  <p><a href="#features">Features</a> · <a href="#installation">Installation</a> · <a href="#quick-start">Quick Start</a> · <a href="#remote-access-and-web-ui">Remote Access</a> · <a href="#command-line-kith">CLI</a> · <a href="#building-from-source-and-packaging">Build from Source</a> · <a href="#documentation">Documentation</a></p>
</div>

Kith reads and edits code, runs commands, and shows you the resulting changes in your project directory. The whole stack — agent loop, model providers, permission engine, MCP and plugin runtime, daemon, CLI, and clients — is built in pure Rust, with no external agent framework and no Python or Node runtime. The agent core runs as a separate service, `kithd`, so a session keeps running when you close a client and you can resume it from another one. The interface is available in English and Simplified Chinese.

> [!WARNING]
> Kith is in pre-release beta. Release builds are not code-signed or notarized. Kith does not migrate data between pre-release versions; back up your data before upgrading if you need to keep it. If the database schema differs from the one `kithd` expects, `kithd` refuses to start. In that case, delete the `database/` folder in the data directory and start Kith again. This deletes the data stored in the database.
>
> Default data directories:
>
> - macOS: `~/Library/Application Support/Kith`
> - Linux: `~/.local/share/kith` (or `$XDG_DATA_HOME/kith`)
> - Windows: `%LOCALAPPDATA%\Kith`
>
> Run `kith paths` to see the current directories. If you set only a user directory (with `--home` or `KITH_HOME`), Kith stores its data in that directory's `data/` subfolder.

## Features

| Feature                      | What Kith does                                                                                                                                                                                                                                                                                                                                                                                                |
| ---------------------------- | ------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| One service, several clients | The desktop app for macOS, Windows, and Linux and the WebAssembly client share one [GPUI Kit](https://github.com/longbridge/gpui-kit) UI. Both clients and the `kith` CLI connect to the same `kithd` and use the same projects and sessions.                                                                                                                                                                 |
| Git workspace                | Add a project directory and start a session in it. Inside a Git repository, the title bar shows the current branch and the number of uncommitted files, and the **Changes** panel lists changes with added and deleted line counts.                                                                                                                                                                           |
| OS sandbox                   | Shell commands, plugins, and MCP processes run in an operating-system sandbox that limits where they can write: Seatbelt on macOS, Landlock and seccomp (plus bubblewrap when available) on Linux, and restricted tokens on Windows. See [Sandbox](docs/sandbox.md) for the limits of each platform.                                                                                                          |
| Permissions                  | **Ask** requests approval for actions other than read-only ones. **Auto** (the default) allows routine work and asks about high-risk actions. **Beast** skips approval and turns off the command sandbox for that session; use it only when you trust both the session content and the environment. Global and per-project rules can allow, ask about, or deny specific commands, files, websites, and tools. |
| MCP servers and plugins      | Configure MCP servers once using stdio, Streamable HTTP, or SSE, then enable or disable each server per project. Optional plugins are disabled by default and start only when a session uses them. A disabled plugin adds no tools, prompts, or skills to the model's context. Skills and global and project memory are also supported.                                                                       |
| Remote access                | Run `kithd` on your development machine and connect from another desktop client or a browser, including a phone browser or installed PWA. Commands always run on the machine hosting `kithd`.                                                                                                                                                                                                                 |

## Installation

Download the package for your platform and architecture from [GitHub Releases](https://github.com/johnny0x38e/kith/releases), together with the `SHA256SUMS` file from the same release. Choose `macos-arm64` for Apple Silicon and `macos-x86_64` for Intel Macs. Linux and Windows packages are available for x86_64.

**Desktop** packages include the desktop app, `kithd`, the `kith` CLI, and the Web UI. **Server** packages include everything except the desktop app.

### Verify the download

Put the downloaded files and `SHA256SUMS` in the same directory and run:

```sh
# Linux
sha256sum -c SHA256SUMS --ignore-missing

# macOS
shasum -a 256 -c SHA256SUMS --ignore-missing
```

`--ignore-missing` skips files you did not download. Do not install a file reported as `FAILED`. On Windows, compare the output of the following PowerShell command with the corresponding line in `SHA256SUMS`:

```powershell
Get-FileHash .\Kith-Desktop-<version>-windows-x86_64-setup.exe -Algorithm SHA256
```

More details are in [packaging/VERIFY.md](packaging/VERIFY.md).

### Desktop

- **macOS**: Open the `.dmg` and drag `Kith.app` to **Applications**. If macOS blocks the app, check where the file came from, then choose **Open Anyway** in **System Settings → Privacy & Security**. The CLI is bundled in `Kith.app/Contents/MacOS/`. To add it to your shell, open **Settings → About → Command Line Tool** in the desktop app and create a symlink at `/usr/local/bin/kith` or `~/.local/bin/kith`.
- **Windows**: Run `Kith-Desktop-<version>-windows-x86_64-setup.exe`. It installs for the current user and can add `kith` to `PATH`. If SmartScreen shows a warning, check the source of the file before choosing **Run anyway**.
- **Linux**: Install the `.deb` on Debian or Ubuntu, or the `.rpm` on Fedora or RHEL. Both install `kith-desktop`, `kithd`, `kith`, and a desktop launcher.

```sh
# Debian / Ubuntu
sudo apt install ./Kith-Desktop-<version>-linux-x86_64.deb

# Fedora / RHEL
sudo dnf install ./Kith-Desktop-<version>-linux-x86_64.rpm
```

### Headless server

Extract a `Kith-Server-…` archive (`.tar.gz` on Linux, `.zip` on macOS and Windows). You can run `kithd` directly from the extracted directory and manage it with the `kith` binary beside it. To install it for your user, run the included script from that directory:

```sh
# macOS / Linux
sh install.sh
```

```powershell
# Windows
.\install.ps1
```

In an interactive terminal, the script asks you to confirm the installation. After the first installation, it also asks whether to run `kith service install --enable --now` to register and start a background service. Upgrades restart the service automatically if it was running. The script skips prompts when there is no terminal or when you pass `--yes`, `--start`, or `--no-start` (`-Yes`, `-Start`, or `-NoStart` on Windows).

The macOS and Linux installer links `kith` and `kithd` into `~/.local/bin` and adds that directory to your shell configuration if needed. The Windows installer adds the installation directory to your user `PATH`. Open a new terminal afterward, or on macOS and Linux run `export PATH="$HOME/.local/bin:$PATH"` in the current one.

Once `kithd` is running, open `http://127.0.0.1:9495` in a browser, or see [Remote Access and Web UI](#remote-access-and-web-ui).

To uninstall the server installation, run `sh uninstall.sh` or `.\uninstall.ps1`. Your user and application data directories are kept unless you add `--purge` (`-Purge` on Windows).

### In-place upgrades

If the database schema has not changed, install the new package over the existing one. Desktop packages and the Server installer stop the `kithd` running from that installation directory before replacing files.

When the desktop app starts and finds a local `kithd` of a different version, it restarts that service if no session is running. It leaves the process alone if a session is running or if it is connected to a remote service.

## Quick Start

### Configure a model provider

In the desktop app or Web UI, open **Settings → Models**, choose a provider and a model, enter your API key, and click **Save**. You can also click **Test connection**. Saved changes take effect immediately without restarting `kithd`.

| Provider     | Environment variable |
| ------------ | -------------------- |
| DeepSeek     | `DEEPSEEK_API_KEY`   |
| Anthropic    | `ANTHROPIC_API_KEY`  |
| OpenAI       | `OPENAI_API_KEY`     |
| Command Code | `CMD_API_KEY`        |

For Command Code, refresh the model list in settings and enable the models you want to use. For OpenAI, you can instead sign in with a ChatGPT account using **Continue with ChatGPT** or `kith auth login`. To use a local model server such as Ollama or vLLM, or another compatible endpoint, choose **Add custom provider**. Custom providers can use the OpenAI-compatible Chat Completions API or the Anthropic Messages API. See [Model settings](docs/data-model.md#模型设置) for configuration file details.

The UI saves keys to `<KITH_HOME>/credentials/api-keys.toml`. Keys are not stored in the database or in `config.toml`. Alternatively, pass a key as an environment variable when starting `kithd`:

```sh
DEEPSEEK_API_KEY=... kithd
```

If `providers.toml` does not exist, `kithd` automatically detects DeepSeek, Anthropic, and OpenAI from their API keys. Configure Command Code in the settings page. Base URL variables and other options are listed in [Environment variables](docs/reference.md#4-环境变量).

Run `kith doctor` to check `kithd`, its port, tokens, API keys, the database, and the sandbox.

### Start a session

Click **Add project** in the sidebar to choose a directory, then click **New session** beside that project. To start a session without a project, click **New session** at the top of the sidebar from the drafts page.

You can send more messages while the model is working. By default, Kith inserts them into the current turn before the next step. In **Settings → General**, you can change this to queue messages or send them immediately. Pending messages appear above the input box.

From a terminal in your project directory:

```sh
kith chat
```

See the [Usage guide](docs/usage.md) for details on the interface, models, reasoning options, appearance, and previews.

### Where Kith stores data

Run `kith paths` to print the current directories. Configuration, credentials, extensions, and the global `mcp.json` are in `<KITH_HOME>` (default `~/.kith`). The database and logs are in the application data directory, `<KITH_DATA_HOME>`. See [Directory layout](docs/data-model.md#目录布局). If you change either directory for an installed background service, [reinstall the service](docs/reference.md#3-命令行-kith) to save the new paths.

## Remote Access and Web UI

`kithd` listens on `127.0.0.1:9495` by default. Replace the user and address in the examples below with those of the machine running `kithd`.

### Connect from another computer

1. On the machine running `kithd` (machine A), create a device token in **Settings → Remote access**, or run:

    ```sh
    kith device add MacBook --expires-in 90d
    ```

    Save the token; it is shown only once.

2. Make A reachable from the other computer (machine B). If A is managed by its local desktop app, open **Settings → Remote access**, turn on **Allow LAN and direct access**, and copy one of the candidate addresses. This switch is off by default. To keep remote access enabled after a restart, also turn on **Restore LAN and direct access on start**. SSH tunnels and reverse proxies work independently of this switch.

    If A has [HTTPS configured](docs/web.md#远程部署), use the server address that matches its certificate. If A listens only on loopback, open an SSH tunnel on B and keep it connected:

    ```sh
    ssh -N -o ExitOnForwardFailure=yes -L 127.0.0.1:19495:127.0.0.1:9495 user@192.168.1.167
    ```

3. On B, open the desktop app and go to **Settings → Services → Add remote service**. Enter the address and device token. For the tunnel above, the address is `http://127.0.0.1:19495`. Test the connection, then save it.

On B, **Add project** browses directories on A. The desktop app can save and stay connected to several remote services.

To connect the CLI on B:

```sh
kith --url http://127.0.0.1:19495 --token kith_dev_... chat
```

### Web UI

Release packages already include the Web UI. On the machine running `kithd`:

```sh
kith web
```

This opens the local Web UI and signs you in. You can also open `http://127.0.0.1:9495/` manually and sign in with the token in `<KITH_HOME>/credentials/token`. Run `kith password set` to sign in with a password instead.

To access Kith over a private Tailscale network, install Tailscale, sign in, and enable [Tailscale Serve](docs/web.md#tailscale-访问) in **Settings → Remote access → Tailscale**. Generate a short-lived login link and QR code with:

```sh
kith web --share https://<your-device>.ts.net --qr
```

See [Web client](docs/web.md) for building the Web UI, TLS, reverse proxies, and mobile layouts, and [Authentication](docs/auth.md) for credential and access details.

## Command Line `kith`

Installed packages provide the `kith` command directly. When working from source, prefix commands with `just`, for example `just kith chat`.

```sh
kith run "Explain the structure of this repository"   # Run once, streaming output and asking for approvals
kith chat                                             # Interactive conversation in the terminal
kith project list                                     # List registered projects
kith session list                                     # List sessions
kith status                                           # Show connection, model, and local storage status
kith paths                                            # Print configuration and data directories
kith sandbox                                          # Show sandbox configuration and detection status
kith doctor                                           # Diagnose the installation
```

The CLI reads its token from `<KITH_HOME>/credentials/token`; override it with `KITH_TOKEN` or `--token`. New sessions register the current working directory as a project by default.

To keep `kithd` running in the background, stop any existing `kithd` instance and run:

```sh
kith service install --enable --now
```

This registers a user service through launchd on macOS, systemd user services on Linux, or Task Scheduler on Windows. Use `kith service status` and `kith service logs -f` to inspect it. A process started directly by the desktop app may not appear in the system service list; check it with `kith status`.

`kith --help` and `kith service --help` work without a running service. Add `--locale zh-CN` or `--locale en` before the command, such as `kith --locale zh-CN --help`, to choose the language. The [CLI reference](docs/reference.md#3-命令行-kith) lists all commands and options.

## Building from Source and Packaging

### Prerequisites

- **Rust 1.100.1**: The toolchain is pinned in [`rust-toolchain.toml`](rust-toolchain.toml), including rustfmt, clippy, and the `wasm32-unknown-unknown` target. With [rustup](https://rustup.rs) installed, running Cargo in the repository for the first time installs it automatically.
- **[just](https://github.com/casey/just)**: Runs the commands below from the repository root. Run `just` with no arguments to list all recipes.
- **C compiler**: SQLite is compiled with `rusqlite`. Install the Xcode Command Line Tools on macOS, Visual Studio Build Tools on Windows, or `clang` on Linux. Build on Windows from Git Bash.
- **Linux libraries for the desktop app**: On Debian or Ubuntu:

    ```sh
    sudo apt-get install pkg-config libxkbcommon-dev libxkbcommon-x11-dev libwayland-dev \
      libxcb1-dev libx11-xcb-dev libxcb-xkb-dev libxcb-shape0-dev libxcb-xfixes0-dev \
      libfontconfig-dev libfreetype-dev libvulkan-dev mesa-vulkan-drivers \
      libasound2-dev libssl-dev libegl1-mesa-dev libgbm-dev clang cmake
    ```

    macOS and Windows need no additional system libraries.

- **Web build tools**: Install `wasm-bindgen-cli` matching the `wasm-bindgen` version in `Cargo.lock` (currently 0.2.130):

    ```sh
    cargo install wasm-bindgen-cli --version 0.2.130 --locked
    ```

    Release Web builds also need `wasm-opt` from [Binaryen](https://github.com/WebAssembly/binaryen). See [Running the Web client locally](docs/web.md#本地运行).

### Run from source

```sh
git clone https://github.com/johnny0x38e/kith.git
cd kith

# Terminal 1: start kithd (listens on 127.0.0.1:9495)
just kithd
```

```sh
# Terminal 2: start the desktop app (the first build takes longer)
just desktop
```

The desktop app connects to `http://127.0.0.1:9495`. If `kithd` is not running, it tries to start `kithd` from the same directory or from `PATH`. To use the Web client in a browser:

```sh
just web-build
just kithd
```

For a faster debug build of the Web client, `just web-dev` builds it and starts `kithd`. When running from source, build the Web client with `just web-build` (or `just web-dev`) first; `kithd` picks it up automatically.

### Package

```sh
just dist          # Build Web assets and native binaries; write installers and SHA256SUMS to dist/
just verify-dist   # Verify the generated packages
```

Run these commands on the platform you are packaging for. Packaging needs additional tools depending on the platform: `nfpm` on Linux, and Git Bash, `7z`, and Inno Setup 6 on Windows. See [Packaging](docs/packaging.md) for setup, cross-compilation, smoke tests, and troubleshooting.

## Documentation

The detailed documentation under `docs/` is currently written in Chinese.

| Document                                       | Contents                                   |
| ---------------------------------------------- | ------------------------------------------ |
| [`docs/usage.md`](docs/usage.md)               | Desktop and Web usage                      |
| [`docs/architecture.md`](docs/architecture.md) | Architecture and implementation            |
| [`docs/data-model.md`](docs/data-model.md)     | Data model, directories, and configuration |
| [`docs/reference.md`](docs/reference.md)       | CLI, HTTP API, and environment variables   |
| [`docs/web.md`](docs/web.md)                   | Web client and remote deployment           |
| [`docs/auth.md`](docs/auth.md)                 | Authentication                             |
| [`docs/sandbox.md`](docs/sandbox.md)           | Operating-system sandbox                   |
| [`docs/design.md`](docs/design.md)             | UI design guidelines                       |
| [`docs/packaging.md`](docs/packaging.md)       | Building and packaging                     |
| [`docs/TASKS.md`](docs/TASKS.md)               | Outstanding tasks                          |
| [`CHANGELOG.md`](CHANGELOG.md)                 | Release notes (English and Chinese)        |

Build instructions, tests, coding conventions, and the crate map are in [`AGENTS.md`](AGENTS.md), also in Chinese.

## License

Kith is licensed under the [Apache License 2.0](LICENSE). Third-party attributions are listed in [`NOTICE`](NOTICE).
