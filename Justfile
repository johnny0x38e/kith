# Kith dev commands. Run `just` to list them all; `just ci` before committing.
# Kith 开发命令。`just` 列出全部命令；提交前跑 `just ci`。
set shell := ["bash", "-euo", "pipefail", "-c"]

# List all recipes / 列出全部命令
default:
    @just --list --unsorted

# --- Run / 运行 ---

# Run the CLI: just kith --help / 运行 CLI
[group('run')]
kith *args:
    cargo run -p kith -- {{ args }}

# Manage kithd: just service --help / 管理 kithd 服务
[group('run')]
service *args:
    cargo run -p kith -- service {{ args }}

# Run kithd in the foreground on 127.0.0.1:9495 / 前台运行 kithd（后台常驻用 `just service install --enable --now`）
[group('run')]
kithd *args:
    cargo run -p kithd -- {{ args }}

# Launch the desktop app / 启动桌面端
[group('run')]
desktop:
    cargo run -p kith-desktop --features gpui

# --- Web assets / Web 资源 ---

# Build browser assets for kithd (release) / 构建 kithd 使用的浏览器资源（release）
[group('web')]
web-build: web-icons
    cargo build --release -p kith-web --target wasm32-unknown-unknown
    wasm-bindgen --target web --out-dir crates/kith-web/www/pkg target/wasm32-unknown-unknown/release/kith_web.wasm
    cargo run --release -p kith-core --example precompress -- crates/kith-web/www/pkg

# Build browser assets for kithd (debug) / 构建 kithd 使用的浏览器资源（debug）
[group('web')]
web-spike-build: web-icons
    cargo build -p kith-web --target wasm32-unknown-unknown
    wasm-bindgen --target web --out-dir crates/kith-web/www/pkg target/wasm32-unknown-unknown/debug/kith_web.wasm
    rm -f crates/kith-web/www/pkg/*.br crates/kith-web/www/pkg/*.gz

# Precompress existing Web assets (br + gz) / 预压缩已有的 Web 资源
[group('web')]
web-precompress:
    cargo run --release -p kith-core --example precompress -- crates/kith-web/www/pkg

# Build debug web assets and run kithd in the foreground / 构建 debug Web 资源并前台启动 kithd
[group('web')]
web-dev *args: web-spike-build
    cargo run -p kithd -- {{ args }}

# Copy app icons into the web assets / 复制 Web 应用图标
[private]
web-icons:
    mkdir -p crates/kith-web/www/assets
    cp assets/icons/flying.svg assets/icons/perched.svg crates/kith-web/www/assets/

# --- Packaging / 打包 ---

# Build and package for the current platform into dist/ (or pass a platform) / 构建并打包当前平台到 dist/（也可传平台名）
[group('package')]
dist *args:
    bash packaging/dist.sh {{ args }}

# Build and package macOS Apple Silicon / 构建并打包 macOS Apple Silicon
[group('package')]
dist-macos-arm64:
    bash packaging/dist.sh macos-arm64

# Build and package macOS Intel / 构建并打包 macOS Intel
[group('package')]
dist-macos-x86_64:
    bash packaging/dist.sh macos-x86_64

# Build and package Linux x86_64 / 构建并打包 Linux x86_64
[group('package')]
dist-linux-x86_64:
    bash packaging/dist.sh linux-x86_64

# Build and package Windows x86_64 in Git Bash / 构建并打包 Windows x86_64（Git Bash）
[group('package')]
dist-windows-x86_64:
    bash packaging/dist.sh windows-x86_64

# Verify the packages listed in dist/SHA256SUMS / 校验 dist 里的发行包
[group('package')]
verify-dist:
    bash packaging/verify.sh

# --- Checks and tests / 检查与测试 ---

# Format code (Rust + oxfmt) / 格式化代码（Rust + oxfmt）
[group('check')]
fmt: fmt-rust fmt-oxfmt

# Format Rust code / 格式化 Rust 代码
[private]
fmt-rust:
    cargo fmt --all

# Format non-Rust files with oxfmt / 用 oxfmt 格式化非 Rust 文件
[private]
fmt-oxfmt:
    @if command -v oxfmt >/dev/null 2>&1; then \
        oxfmt --write --no-error-on-unmatched-pattern .; \
    else \
        echo "oxfmt not found; skipping non-Rust formatting" >&2; \
    fi

# Check formatting (for CI) / 检查格式（CI 用）
[group('check')]
fmt-check: fmt-rust-check fmt-oxfmt-check

# Check Rust formatting / 检查 Rust 格式
[private]
fmt-rust-check:
    cargo fmt --all -- --check

# Check non-Rust formatting with oxfmt / 用 oxfmt 检查非 Rust 文件格式
[private]
fmt-oxfmt-check:
    @if command -v oxfmt >/dev/null 2>&1; then \
        oxfmt --check --no-error-on-unmatched-pattern .; \
    elif [[ -n "${CI:-}" ]]; then \
        echo "oxfmt not found in CI" >&2; \
        exit 1; \
    else \
        echo "oxfmt not found; skipping non-Rust formatting" >&2; \
    fi

# Clippy, warnings as errors / clippy，警告当错误
[group('check')]
lint:
    cargo clippy --workspace --all-targets -- -D warnings

# Clippy for GPUI desktop and UI tests / 检查桌面端和界面测试（clippy）
[group('check')]
lint-desktop:
    cargo clippy -p kith-ui --features ui-tests --all-targets -- -D warnings
    cargo clippy -p kith-desktop --features gpui --all-targets -- -D warnings

# Clippy for WASM crates / 检查 WASM crate（clippy）
[group('check')]
lint-wasm:
    cargo clippy --target wasm32-unknown-unknown -p kith-protocol -p kith-client -p kith-i18n -p kith-web -- -D warnings

# Build kithd binary for daemon lifecycle tests / 构建 kithd 可执行文件供启停测试使用
[private]
build-kithd:
    cargo build -p kithd --bin kithd

# Run tests, optional filter: just test retry / 跑测试，可带过滤参数
[group('check')]
test *args:
    cargo test --workspace {{ args }}

# Run GPUI headless UI tests, optional filter: just test-ui approval / 跑 GPUI 无头界面测试，可带过滤参数
[group('check')]
test-ui *args:
    cargo test -p kith-ui --features ui-tests {{ args }}

# Quick type check, without desktop UI / 快速类型检查（不含桌面 UI）
[group('check')]
check:
    cargo check --workspace

# Check desktop app with the gpui feature / 检查桌面端（开 gpui feature）
[group('check')]
check-desktop:
    cargo check -p kith-desktop --features gpui

# Check crates that build for WASM / 检查能编成 WASM 的 crate
[group('check')]
check-wasm:
    cargo check --target wasm32-unknown-unknown -p kith-protocol -p kith-client -p kith-i18n -p kith-web

# Full pre-commit check / 提交前全套检查
[group('check')]
ci: fmt-check lint lint-desktop lint-wasm build-kithd test test-ui

# --- Other / 其他 ---

# Regenerate built-in model catalog TOMLs from the pinned models.dev snapshot (usage: just xtask catalog sync)
# 从固定版本的 models.dev 快照重新生成内置模型目录 TOML（用法：just xtask catalog sync）
[group('other')]
xtask *args:
    cargo run -p kith-core --example xtask -- {{ args }}
