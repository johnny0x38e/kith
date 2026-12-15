# Kith dev commands. Run `just` to list them all, `just ci` before committing.
# Kith 开发命令。`just` 列出全部命令，提交前跑 `just ci`。
set shell := ["bash", "-euo", "pipefail", "-c"]

# List all recipes / 列出所有命令
default:
    @just --list --unsorted

# Format code (Rust + oxfmt) / 格式化代码（Rust + oxfmt）
fmt: fmt-rust fmt-oxfmt

# Format Rust code / 格式化 Rust 代码
fmt-rust:
    cargo fmt --all

# Format non-Rust files with oxfmt / 用 oxfmt 格式化非 Rust 文件
fmt-oxfmt:
    @if command -v oxfmt >/dev/null 2>&1; then \
        oxfmt --write --no-error-on-unmatched-pattern .; \
    else \
        echo "oxfmt not found; skipping non-Rust formatting" >&2; \
    fi

# Check formatting only (for CI) / 只检查格式（CI 用）
fmt-check: fmt-rust-check fmt-oxfmt-check

# Check Rust formatting / 检查 Rust 格式
fmt-rust-check:
    cargo fmt --all -- --check

# Check non-Rust formatting with oxfmt / 用 oxfmt 检查非 Rust 文件格式
fmt-oxfmt-check:
    @if command -v oxfmt >/dev/null 2>&1; then \
        oxfmt --check --no-error-on-unmatched-pattern .; \
    else \
        echo "oxfmt not found; skipping oxfmt check" >&2; \
    fi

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
    cargo check --target wasm32-unknown-unknown -p kith-protocol -p kith-client -p kith-i18n -p kith-web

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

# Build browser assets for kithd / 构建 kithd 使用的浏览器资源
web-build: web-icons
    cargo build --release -p kith-web --target wasm32-unknown-unknown
    wasm-bindgen --target web --out-dir crates/kith-web/www/pkg target/wasm32-unknown-unknown/release/kith_web.wasm

# Build the shared GPUI browser spike / 构建 GPUI 浏览器 spike
web-spike-build: web-icons
    cargo build -p kith-web --target wasm32-unknown-unknown
    wasm-bindgen --target web --out-dir crates/kith-web/www/pkg target/wasm32-unknown-unknown/debug/kith_web.wasm

web-icons:
    mkdir -p crates/kith-web/www/assets
    cp assets/icons/flying.svg assets/icons/perched.svg crates/kith-web/www/assets/

xtask *args:
    cargo run -p kith-core --example xtask -- {{ args }}
