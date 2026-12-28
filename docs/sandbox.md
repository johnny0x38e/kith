# OS 沙箱

Kith 通过独立 crate `kith-sandbox` 为 `shell` 工具、后台 shell 以及插件和 MCP 子进程提供操作系统级沙箱隔离。`kith-sandbox` 调用系统级安全接口（Landlock、seccomp、Windows 受限令牌），是工作区中唯一允许 `unsafe` 的 crate，不参与 WASM 构建。

实现参考了 Codex（`openai/codex` 的 `codex-rs`，Apache-2.0），借用文件在文件头和仓库根目录 `NOTICE` 中标明来源。

## 工作方式

- **独立 helper 进程**：`kith-tools` 只负责把沙箱策略转为待启动命令；真正的限制由 `kithd` 或 `kith` 以 `--kith-sandbox-helper` 模式启动的 helper 子进程施加，避免 Landlock 等进程级限制作用到 `kithd` 自身。
- **探测与缓存**：启动时通过子进程探测当前平台的沙箱后端是否可用，并将结果缓存在进程内。排查环境问题后需重启 `kithd` 重新探测。
- **失败处理**：探测可用但实际受限启动失败时，直接返回错误，不会改用无沙箱方式重试。开启沙箱但找不到 helper、探测失败或无法生成策略时：
    - **Windows**：直接阻止命令或插件启动并报告原因。
    - **macOS / Linux**：继续执行命令并在状态行标明 `unavailable`，同时记录警告日志。
- **与权限模式的关系**：沙箱决定命令运行后的写路径与网络边界，权限模式决定执行前是否需要审批。`Ask` 和 `Auto` 使用当前沙箱设置；`Auto` 仅在沙箱实际生效（`SandboxRuntime::enforces()`）时自动放行 `shell` R2 命令，否则交给分类器或人工审批。`Beast` 会关闭当前会话的命令沙箱，但不改动全局配置、项目覆盖或其他会话。

## 平台后端

| 平台    | 机制                                                                 | 行为与限制                                                                                                                                                                                                                                                                                        |
| ------- | -------------------------------------------------------------------- | ------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| macOS   | `/usr/bin/sandbox-exec` + Seatbelt profile                           | 默认拒绝，显式允许可写根；凭据目录和 `.git/hooks`、`.git/config` 的拒绝规则写在最后（后匹配优先）。`network = "restricted"` 时拒绝 `network*` 但保留 Unix socket。                                                                                                                                |
| Linux   | Landlock ABI V5 + seccomp；bubblewrap（`bwrap`）可用时套在外面       | 仅 Landlock 时读 `/` 放开、写受限于可写根，状态行标明 `read-all write-limited`；`bwrap` 可用时额外用 tmpfs 隐藏凭据目录，并将已存在的 `.git/hooks`、`.git/config` 挂为只读；用户命名空间不可用时不依赖 `bwrap`。`NotEnforced` 视为失败。`network = "restricted"` 时拒绝 IP 连接并保留 `AF_UNIX`。 |
| Windows | `CreateRestrictedToken`（`WRITE_RESTRICTED`）+ 尽力而为的 Job Object | 基于调用者自身主令牌创建受限令牌（无需 `SeAssignPrimaryTokenPrivilege`），通过 `CreateProcessAsUserW` 启动子进程。不提升权限时无法过滤网络，状态行如实标明 `network not enforced`。                                                                                                               |

## 路径、Git 与网络边界

### `shell` 工具与后台 shell

前台 `shell`、`background: true` 启动的后台命令，以及前台超时转入后台的进程均走 `plan_shell`，使用同一套沙箱策略和状态行。

- **可写根**：项目目录、会话工作目录、平台临时目录（Unix 为系统临时目录及 `/tmp`、`/dev/shm`、`/private/tmp`；Windows 为 Kith 私有临时目录 `<KITH_HOME>/tmp`）。
- **读掩码（仅 Seatbelt 与 bubblewrap）**：隐藏 `KITH_HOME`、`KITH_DATA_HOME`、`~/.ssh`、`~/.aws`、`~/.azure`、`~/.kube`、`~/.config/gh`、`~/.config/gcloud`。当掩码路径是可写根的祖先时跳过该掩码；对于无项目会话的默认目录（`<KITH_HOME>/workspace`），仍隐藏 `KITH_HOME` 其余部分，仅开放当前工作目录。
- **Git 保护**：允许在项目内切换分支、暂存和提交，但限制修改 `.git/hooks` 和 `.git/config`：
    - Seatbelt 禁止写入这两处路径；
    - bubblewrap 将已存在的这两处路径挂为只读；
    - Windows 在赋权后对已存在的 `.git/hooks`、`.git/config` 附加显式 NTFS 拒绝写/删 ACE，并对 `.git` 附加非继承的 `FILE_DELETE_CHILD | DELETE | WRITE_DAC | WRITE_OWNER` 拒绝 ACE；
    - 仅单独使用 Landlock 时没有这两处子路径的单独限制。
    - `edit` / `write` 工具对整个 `.git` 的受保护路径限制由权限引擎独立执行（见 [architecture.md §7.2](architecture.md#72-权限模式与审批)）。
- **网络**：`sandbox.network` 默认为 `enabled`。设为 `restricted` 时，macOS 与 Linux 拒绝 IP 网络访问并保留本地 Unix socket；Windows 保持 `network not enforced`，联网命令由 Auto 分类器或人工审批把关。

### 插件与 MCP 子进程

`ProcessPlugin::activate` 启动的进程插件、本地 `stdio` MCP server 以及内置的 MCP HTTP 适配器均经 `kith_sandbox::plan_plugin` 启动：

- **策略来源**：插件进程跨项目共享，因此只读取全局 `[sandbox]` 开关与网络设置。修改设置后需重启插件（`kith plugin reload`）或重启 `kithd` 生效；项目增删会自动刷新策略快照，对之后启动的进程生效。
- **可写根**：普通插件可写所有已登记项目根、共享 `workspace` 目录、插件自身目录和临时目录。本地 stdio MCP server 按项目各自运行，工作目录与唯一可写业务目录均为所属项目根目录（无项目会话为 `<KITH_HOME>/workspace`），不可写 `KITH_HOME` 或其他项目目录；远程 HTTP/SSE MCP 适配器仅开放网络与临时目录。
- **读掩码**：仅隐藏 `credentials`、数据库目录（按 `kith_paths::data(home)` 推导）、`providers.toml`、`config.toml`、`state/remote.json` 以及 `~/.ssh` 等用户凭据目录（Seatbelt 与 bubblewrap 生效；Landlock 与 Windows 标明 `read-all write-limited`）。所有项目根的 `.git/hooks` 和 `.git/config` 在支持的后端上同样只读。
- **MCP HTTP 适配器例外**：始终允许网络访问且可写根仅限临时目录；凭据和出站代理配置在未受限的 `kithd` 父进程中预先解析后传入，子进程内无需读取 `credentials/` 或 `config.toml`。
- **环境变量隔离**：子进程不继承 `kithd` 完整环境，仅透传基础变量（`PATH`、`HOME`、`USERPROFILE`、`TMPDIR`/`TEMP`/`TMP`、`LANG`、`LC_ALL`、`TZ`；Windows 额外透传 `SystemRoot`、`COMSPEC`、`PATHEXT`、`APPDATA`、`LOCALAPPDATA`）以及 MCP 配置声明的凭据值。
- **状态展示**：运行中插件的沙箱状态记录在 `PluginSummary.sandbox`（`GET /v1/plugins`），`kith plugin list` 行尾显示。

## Windows 受限令牌与重解析点加固

Windows 后端实现在 `crates/kith-sandbox/src/windows.rs` 与 `crates/kith-sandbox/src/reparse.rs`：

- **受限令牌与探测**：restricting SID 列表包含合成 SID `S-1-5-21-19841984-1-1-2`、登录 SID 和 Everyone，不含用户主 SID。探测时子进程用 `IsTokenRestricted` 检查自身令牌并输出 `restricted-token`，退出码为 0 才判定可用。若 `CreateProcessAsUserW` 返回错误 1314，错误信息会列出调用者的 `SeAssignPrimaryTokenPrivilege` 和 `SeIncreaseQuotaPrivilege` 状态。
- **私有临时目录**：Windows 使用 Kith 私有临时目录 `<KITH_HOME>/tmp`（无 `KITH_HOME` 时回退到 `%TEMP%\kith-sandbox-tmp`）作为唯一可写临时目录，并通过 `CREATE_UNICODE_ENVIRONMENT` 将子进程的 `TEMP` / `TMP` 指向该目录，不向共享 `%TEMP%` 授予写入 ACE。
- **写入 ACE 与只读子路径**：仅向可写根授予合成 SID 的写入 ACE，且移除 `FILE_DELETE_CHILD`（普通子文件经继承的 `DELETE` 仍可正常增删，避免经项目根重命名受保护子目录）。已存在的 `.git/hooks`、`.git/config` 附加显式 `DENY_ACCESS` ACE（目录附带 `OBJECT_INHERIT_ACE | CONTAINER_INHERIT_ACE`），直接父目录 `.git` 附加非继承的 `FILE_DELETE_CHILD | DELETE | WRITE_DAC | WRITE_OWNER` 拒绝 ACE，不影响 `.git/index.lock` 等普通文件操作。
- **重解析点逃逸扫描**：可继承的写入 ACE 在设置 DACL 时会沿符号链接和目录 junction 传播。因此 `run_restricted` 在创建令牌和赋权前调用 `find_escaping_link` 递归扫描全部可写根（含私有临时目录）：
    - 利用 `FileType::is_symlink` 同时覆盖符号链接（`IO_REPARSE_TAG_SYMLINK`）和目录 junction（`IO_REPARSE_TAG_MOUNT_POINT`）。
    - 指向任一可写根内部的链接放行；指向所有可写根之外的链接（包括目标离线或挂空、词法解析指向根外的 UNC junction）直接拒绝启动并返回该路径。
    - 私有临时目录本身若为软链接或 junction 直接拒绝启动。
    - 扫描采用 fail-closed：不可读子目录、`symlink_metadata` 失败（扫描中途消失的条目除外）、嵌套超过 64 层或无一可写根可规范化时均拒绝启动。探测阶段不扫描可写根。

### Windows 已知边界

- **网络过滤**：不提升权限时无法在 OS 层强制限制网络，状态保持 `network not enforced`。
- **运行中新建的链接**：继承 ACE 仅在启动前设置 DACL 时传播，命令运行期间新创建的链接要到下一次 `shell` 启动扫描时才会被拦；在此之前受限令牌本身也没有链接目标的写入权限。
- **TOCTOU 窗口**：扫描与授予 ACE 之间存在极短的时间窗口，需已有并发写权限的进程才可能利用。
- **未创建的只读子路径**：尚未存在的 `.git/hooks` 等路径无法预先附加 NTFS 拒绝 ACE。
- **硬链接与非名称替换型重解析点**：硬链接与目标共用 DACL，以及云盘/去重等非名称替换型重解析点不在检测范围内。

## 配置、CLI 与状态行

- **全局配置**：`config.toml` 的 `[sandbox] enabled`（默认 `true`）和 `network`（`enabled` 或 `restricted`，默认 `enabled`）。通过 `GET/PUT /v1/config` 或设置页读写；默认权限模式为 `Beast` 时设置页对应项置灰但保留原值。
- **项目覆盖**：`projects.sandbox_override` 取 `NULL`（继承全局）、`on` 或 `off`，通过 `PATCH /v1/projects/{id}`（`inherit` / `on` / `off`）或项目设置修改。
- **CLI**：
    - `kith sandbox`：查看全局沙箱配置与探测状态。
    - `kith sandbox set on|off`：开关全局沙箱。
    - `kith sandbox network restricted|enabled`：设置网络策略。
    - `kith project sandbox <ID> [on|off|inherit]`：查看或设置项目覆盖。
    - `kith doctor`：检查沙箱开关与探测结果（开启且探测成功为 Ok，关闭或不可用为 Warn）。
- **状态行**：`shell` 输出首行如实打印当前生效的沙箱状态，例如 `[sandbox] on (linux landlock+seccomp, read-all write-limited, network restricted)`、`[sandbox] off` 或 `[sandbox] unavailable (...); command ran without OS sandbox`。状态行只陈述实际施加的限制。
