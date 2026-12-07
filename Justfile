# Kith dev commands. Run `just` to list them all, `just ci` before committing.
# Kith 开发命令。`just` 列出全部命令，提交前跑 `just ci`。
set shell := ["bash", "-euo", "pipefail", "-c"]

# List all recipes / 列出所有命令
default:
    @just --list --unsorted

# Format code / 格式化代码
fmt:
    cargo fmt --all

# Check formatting only (for CI) / 只检查格式（CI 用）
fmt-check:
    cargo fmt --all -- --check

# Clippy, warnings as errors / clippy，警告当错误
lint:
    cargo clippy --workspace --all-targets -- -D warnings

# Run tests, optional filter: just test deepseek / 跑测试，可带过滤参数
test *args:
    cargo test --workspace {{ args }}

# Quick type check, without desktop UI / 快速类型检查（不含桌面 UI）
check:
    cargo check --workspace

# Check desktop app with the gpui feature / 检查桌面端（开 gpui feature）
check-desktop:
    cargo check -p kith-desktop --features gpui

# Check crates that build for WASM / 检查能编成 WASM 的 crate
check-wasm:
    cargo check --target wasm32-unknown-unknown -p kith-protocol -p kith-client -p kith-i18n

# Start the kithd service (127.0.0.1:7433) / 启动 kithd 服务
kithd *args:
    cargo run -p kithd -- {{ args }}

# Run the CLI: just kith --help / 运行 CLI
kith *args:
    cargo run -p kith -- {{ args }}

# Launch the desktop prototype / 启动桌面端原型
desktop:
    cargo run -p kith-desktop --features gpui

# Full pre-commit check / 提交前全套检查
ci: fmt-check lint test check-desktop check-wasm
