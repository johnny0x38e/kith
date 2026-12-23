# 本地构建与打包

状态：现行（2026-12-18）。记录怎么在本地构建发行包、校验产物和处理常见错误。发布到 GitHub Releases 由 `Prerelease` workflow（`.github/workflows/prerelease.yaml`）完成；工具链、测试和代码约定见 [`AGENTS.md`](../AGENTS.md) §3。

## 构建

在对应平台上执行 `just dist`：先构建 Web 资源和三个原生程序，再调用 `packaging/package.sh` 在 `dist/` 生成安装包。也可以用 `just dist-macos-arm64`、`just dist-macos-x86_64`、`just dist-linux-x86_64`、`just dist-windows-x86_64` 指定平台。

脚本只能在对应系统上运行，产物包含当前平台的桌面安装包和 Server 压缩包。在 Apple Silicon Mac 上交叉编译 `macos-x86_64` 需要先安装对应的 Rust target，并用 Rosetta 运行打包后的冒烟测试。

## 需要的工具

- Rust（版本见 `rust-toolchain.toml`）和 `just`。
- `wasm-bindgen-cli` 0.2.130，版本必须与 `Cargo.lock` 里的 `wasm-bindgen` 一致。可以先确认：`wasm-bindgen --version`。没有就运行 `cargo install wasm-bindgen-cli --version 0.2.130 --locked`，或按 `Prerelease` workflow 里的地址下载预编译包。
- Binaryen 的 `wasm-opt`，安装与版本说明见 [Web 构建](web.md#本地运行)。
- Linux 打桌面安装包还需要 `nfpm` 2.43.0 和 GPUI 系统依赖（清单见 [`README.md`](../README.md) 的「先决条件」）。各发行版都可以使用 nfpm 的 Linux x86_64 release 包；下面的常见错误一节给出安装步骤。
- macOS 需要 Xcode 命令行工具；Windows 需要 Git Bash、`7z` 和 Inno Setup 6（`ISCC`）。

如果构建工具装在 `~/.local/bin`，要把这个目录加进当前 shell 的 `PATH`：

```sh
export PATH="$HOME/.local/bin:$PATH"
hash -r
command -v nfpm wasm-bindgen wasm-opt
```

在 Zed 等图形程序的任务里运行时，要确保它们启动时能读到同一个 `PATH`。新终端里也要用这些工具的话，把 `export PATH=...` 写进 `~/.bashrc` 或 `~/.profile`。

## 冒烟测试

打包过程中终端会先后出现两段 `kithd listening` 日志（端口是 `19495`，Server 包和桌面包先后复用这个端口）。这是 `packaging/package.sh` 的冒烟测试：用临时目录里的 `kith` 和 `kithd` 逐个检查 Server 包和桌面包，启动临时 `KITH_HOME`、请求 `/healthz` 和 `/v1/version`、确认 Web 资源完整，然后立即结束进程并删除临时目录。它不会安装系统服务，也不会写入 `~/.kith`；日志里的 `default_model=unconfigured` 属于正常现象。

## 校验产物

打包完成后会生成 `dist/SHA256SUMS` 和说明校验方法的 `dist/VERIFY.md`，用下面的命令校验：

```sh
just verify-dist
```

## 常见错误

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

- `nfpm not found`：Linux 打桌面安装包需要 nfpm 2.43.0。可以用 release 包并核对 `Prerelease` workflow 里的校验和：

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
