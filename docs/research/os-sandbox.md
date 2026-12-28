# OS 沙箱（K-097–K-099）

> 状态：实现说明，已实现。结论去向：行为、开关和状态行见 [`architecture.md`](../architecture.md) §7.6；本文放平台机制和取舍。
>
> 2026-12-26 补充：插件和 MCP 子进程（K-180）也走同一套 helper 与策略，见 architecture §7.6。
> 2026-12-27 补充：后台 shell（K-179）同样经 `plan_shell` 启动，不单独放宽策略。

日期：2026-12-12（Asia/Singapore）。实现以 Codex `codex-rs` 提交 `640a5d9` 为蓝本（Apache-2.0）。借用的文件见仓库根目录 `NOTICE`。

## 为什么单独一个 crate

沙箱要调用 Landlock、seccomp 和 Windows token，这些调用是 `unsafe`。工作区其余 crate 禁止 `unsafe`。`kith-sandbox` 不参与 wasm 构建。`kith-tools` 只负责把策略变成要启动的命令；真正的限制发生在 helper 进程里，避免限制粘在 kithd 上。

## 三个平台

| 平台    | 机制                                                                     | 选择原因                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                            |
| ------- | ------------------------------------------------------------------------ | ------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| macOS   | `/usr/bin/sandbox-exec` 加 Seatbelt profile                              | 与 Codex 相同。profile 默认拒绝，可写根显式允许，凭据目录和 `.git/hooks`、`.git/config` 的拒绝写在最后（后匹配优先）。                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                              |
| Linux   | Landlock ABI V5 + seccomp；bubblewrap 可用时套在外面                     | Landlock 不能从已允许的读权限里挖掉路径，所以只有它时读 `/` 是放开的，状态写 `read-all write-limited`。bubblewrap 能用 tmpfs 藏起凭据目录，并把已有的 `.git/hooks` 和 `.git/config` 挂为只读。用户命名空间不可用时不依赖 bubblewrap。                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                               |
| Windows | `CreateRestrictedToken` 的 `WRITE_RESTRICTED`，外加尽力而为的 Job Object | 不把用户 SID 放进 restricting SID，否则写限制失效。列表是合成的 `S-1-5-21-19841984-1-1-2`、登录 SID 和 Everyone（单独的 `S-1-15-3` 会被 `CreateRestrictedToken` 拒绝）。只给可写根授予合成 SID 的写入 ACE（不含 `FILE_DELETE_CHILD`，避免经项目根重命名受保护子目录），改用 Kith 私有 `<KITH_HOME>/tmp` 并通过 `CREATE_UNICODE_ENVIRONMENT` 重定向子进程 `TEMP`/`TMP`，不再授予共享 `%TEMP%`；对已存在的 `.git/hooks`、`.git/config` 与 `.git` 附加显式 NTFS 拒绝 ACE。按[微软的受限令牌说明](https://learn.microsoft.com/en-us/windows/win32/api/securitybaseapi/nf-securitybaseapi-createrestrictedtoken)，用调用者自身主令牌的受限版本创建进程时，无需 `SeAssignPrimaryTokenPrivilege`。不提升权限时做不到网络过滤，状态写 `network not enforced`。符号链接和 junction 逃逸在 K-181 中加固：helper 赋权前扫描含私有临时目录在内的全部可写根，发现解析到所有可写根之外的链接就拒绝启动命令，细节见 [`architecture.md`](../architecture.md#76-os-沙箱k-097k-099)。 |

`NotEnforced` 的 Landlock 规则集视为失败，不用「尽力而为」把进程放成无限制。探测成功之后、真正启动失败，把错误返回，不改成无沙箱。探测失败时的平台差异见[架构 §7.6](../architecture.md#76-os-沙箱k-097k-099)。

## 和权限的关系

沙箱不代替权限模式，也不代替 Auto 分类器。`Manual` 仍会询问，`Auto` 仍会分类。关掉沙箱只是回到原来的 `sh -c` 或 `powershell.exe`。

新安装没有 `config.toml` 时 `sandbox.enabled = true`。项目列为空表示继承这个全局值。

## 还没做

- Windows 的网络强制：不提升权限时做不到，状态保持 `network not enforced`（K-181 已把可做的部分做完）。
- 后台 shell（K-179）已实现，走同一套 `plan_shell` 策略（前台、后台与前台超时/取消转入后台的进程相同），`shell_job` 的 `stop` 是 R2，详见 [architecture §7.6](../architecture.md#76-os-沙箱k-097k-099)。
