# Kith 进度日志

> 最新的在最上面。每完成一项工作，在顶部加一条：日期、做了什么、做了哪些决定、下一步。
> 接手先读下面的「当前状态」（不超过 10 行的现状，不放已完成任务清单），再看 [`TASKS.md`](TASKS.md)。本文只留最近两天的日志，更早的按日期段原文移到 `archive/`：[2026-12-26](archive/PROGRESS-2026-12-26.md)、[2026-12-25](archive/PROGRESS-2026-12-25.md)、[2026-12-24](archive/PROGRESS-2026-12-24.md)、[2026-12-23](archive/PROGRESS-2026-12-23.md)、[2026-12-22](archive/PROGRESS-2026-12-22.md)、[2026-12-18 至 2026-12-21](archive/PROGRESS-2026-12-18_21.md)、[2026-12-17](archive/PROGRESS-2026-12-17.md)、[2026-12-16](archive/PROGRESS-2026-12-16.md)、[2026-12-09 至 2026-12-15](archive/PROGRESS-2026-12-09_15.md)、[2026-12-06 至 2026-12-08](archive/PROGRESS-2026-12-06_08.md)。日志里的章节引用是写日志时的编号，之后 ROADMAP 和 architecture 做过重排，不再逐条回改。时间用 Asia/Singapore（UTC+8）。

## 当前状态（2026-12-28）

**在哪里**

- 方向和里程碑见 [ROADMAP](ROADMAP.md)，任务统计见 [TASKS](TASKS.md)（共 285 个，done 230，doing 5，todo 30，blocked 7，canceled 12），组件现状见 [architecture §20](../architecture.md#20-组件一览现状目标与任务)。M4 进行中。
- 已完成 MCP 沙箱、Windows 沙箱、后台 shell、会话回退/编辑的 review 修复，以及 Artifacts 收集范围收窄（Linux 上 `just ci` 已通过，Windows 专有代码待在 Windows 上验证），文档已同步。
- 最新发布的预发布版是 [v0.1.0-alpha.8](https://github.com/johnny0x38e/kith/releases/tag/v0.1.0-alpha.8)，工作区版本号为 `0.1.0-alpha.14`；后续改动记在 `CHANGELOG.md` 的 `## [Unreleased]`。

**下一步**

1. 在 Windows 上验证 2026-12-28 的 Windows 沙箱与环境变量改动，随后验证 K-276–K-279 并在 GNOME / Windows 上对比 K-275 图标大小。

**阻塞**：没有。

---

## 2026-12-28

- 收窄 Artifacts 收集范围（`just ci` 已通过）：
    - 协议与过滤（`kith-protocol/src/artifact.rs`、`kithd/src/artifacts.rs`）：新增 `ArtifactKind::deliverable_from_path` 扩展名白名单（图片、音视频、PDF、Office 文档、CSV/TSV、压缩包、Markdown、HTML），排除代码、JSON/YAML/TOML、纯 `.txt`、未知/无扩展名文件与 `shell` 溢出临时文件（移除 `extract_spill_path`）；排除工作区外、`KITH_HOME` 下以及隐藏目录（含 `.kith`）和构建/缓存目录（补充 `dist`、`.kith`）中的文件；每次工具调用先过滤再排序截断，上限收窄到 8 条；`is_builtin_tool` 补齐 `shell_job` 与 `memory.*`。
    - 新建判定与更新追踪（`kithd/src/artifacts.rs`、`kithd/src/session.rs`）：`write`/`edit` 覆盖或修改已有文件不再产生新产物，`ArtifactContext` 记录本会话已知产物路径与 `(size, mtime)`（恢复会话时从 SQLite 预加载），对已收集产物的重新生成或修改更新原记录；Git 快照改为 `git status --porcelain=v1 -z --untracked-files=normal --ignored=traditional`，用 `tracked_existing` 区分修改已跟踪文件与新建文件（修复原本干净的已跟踪文件被误判为新产物的 bug，并正确跳过 `R`/`C` 第二段路径与修复 `--show-prefix` 重复斜杠），同时遍历非构建/非隐藏的 `.gitignore` 输出目录；监听 `ShellJobStarted`/`ShellJobFinished` 收集后台 shell 完成后生成的交付物。
    - 界面（`kith-ui/src/artifacts.rs`）：Artifacts 页类型筛选移除 `Code` 项，保留 `Code`/`Link`/`Message` 枚举解码兼容。
    - 文档同步：`docs/data-model.md`、`docs/reference.md`、`docs/usage.md`、`docs/plan/ROADMAP.md` §2.31、`CHANGELOG.md`（中英）及 `docs/plan/PROGRESS.md`。
- Review 修复（MCP 沙箱、Windows 沙箱、后台 shell 与会话回退，`just ci` 已通过）：
    - MCP 沙箱：`build_process_candidate` 区分全局 MCP、项目 MCP 与普通插件，全局 MCP 传 `plugin_dir = None` 不再让 `KITH_HOME` 可写；远程 HTTP MCP 的凭据与出站代理配置改为在未受限的 `kithd` 父进程中预先解析后再传入沙箱适配器；Windows 插件子进程环境白名单补齐 `SystemRoot`、`COMSPEC`、`PATHEXT`、`APPDATA`、`LOCALAPPDATA`。
    - Windows 沙箱：改用 Kith 私有临时目录 `<KITH_HOME>/tmp`（无 `KITH_HOME` 时回退 `%TEMP%\kith-sandbox-tmp`），赋权前拒绝软链接/junction/非目录并纳入全量扫描，通过 `CREATE_UNICODE_ENVIRONMENT` 重定向子进程 `TEMP`/`TMP`；合成受限 SID 升至 `S-1-5-21-19841984-1-1-2` 使旧 `%TEMP%` ACE 失效；`grant_write` 移除 `FILE_DELETE_CHILD` 并对已存在的 `.git/hooks`、`.git/config` 及 `.git` 附加显式 NTFS 拒绝 ACE。
    - 后台 shell：注册或前台超时转后台时在单任务 `notify_lock` 保护下按序补发此前输出，实时事件与内存窗口统一 `[stderr]` 标记；`shell.log` 的 16 MiB 上限跨重启按已有文件大小累计，删除会话时同步清理 `shell.log`。
    - 会话回退与编辑：`apply_restore_with_undo` 在写入前预检并备份原文件，单次 `POST /v1/sessions/{id}/edit` 支持可选 `restore_checkpoint`，先校验目标消息与回退计划，再在单次 SQLite 事务中标记检查点已回退并切换分支，事务失败自动回滚磁盘文件；回退后重建内存待办并清空已读文件追踪，广播持久事件 `SessionRewound` 通知在线及 `Last-Event-ID` 断线续传客户端重载快照；桌面端与 Web 端合并弹窗等待服务端返回后再清空编辑状态、刷新检查点并关闭弹窗，失败时保留用户输入与重试状态。
    - 文档同步：`docs/architecture.md`、`docs/data-model.md`、`docs/reference.md`、`docs/research/os-sandbox.md`、`docs/research/k-181-windows-sandbox.md`、`CHANGELOG.md`（中英）及 `docs/plan/PROGRESS.md`（归档 2026-12-26 日志）。

## 2026-12-27

- Review 修复（未推送批次 `0993a63` / `a0e4fb5` / `bcd1b63` 的后续修正）：沙箱层修复 bubblewrap/Seatbelt 在 workspace 位于 `KITH_HOME` 内时被 home 掩码盖掉的回归（`build_policy` 填充 `allow_subpaths`、bwrap 只读绑定后置、Seatbelt 双拼写），插件掩码改用 `kith_paths::data(home)` 推导数据库路径并补 `state/remote.json`，Landlock/Windows 状态行如实标 `read-all write-limited`，Unix fail-open 与插件 fail-open 各加日志警告；`reparse` 扫描 fail-closed（词法解析不可达目标、元数据错误按种类、深度上限、根不可规范化报错），平台临时目录不再被扫描；全局 MCP 进程可写根分离 cwd 与可写目录（`KITH_HOME` 本身不再可写），子进程环境改白名单（基础变量 + 声明凭据），stderr 排水并把尾巴拼进激活错误，spawn/activate 失败与 deactivate 清除沙箱状态，HTTP 适配器改为最小可写集，项目增删与新会话注册都同步插件沙箱快照，`PluginSandboxPolicy` 合成一个锁快照。后台 shell：前台捕获每路封顶 120,000 字符并如实报告截断、`timeout_ms` 钳制 3,600,000ms、命令与输出在 sink 边界脱敏（ring/捕获/spill/事件同源，`redact_event` 给 `ShellJobStarted/Finished` 的 command 兜底）、`shell.log` 0600+私有目录+单会话 16 MiB 封顶、跨读 UTF-8 增量解码、PID 复用守卫（已结束任务不再发信号，Windows taskkill 改异步）、回合停止语义改为真正停止（超时仍转后台）、已结束任务保留最近 64 个；`list_shell_jobs`/`list_subagent_tasks` 只读内存驻留会话不加载冷会话，UI 的 `ShellJobs` 刷新改为无条件整表替换。新增/加强：blobwrap workspace 探针、命令/app 的 kith_paths 掩码与策略单元测试、jobs 脱敏/捕获上限/修剪/spill 权限测试。文档同步 architecture §7.6/§14.3/§20、data-model、reference、usage、`research/k-181-windows-sandbox.md` 与中英 CHANGELOG（软化「ACE 永不到达根外」措辞）。
- K-179、K-213 完成（一次提交）：`shell` 新增 `background: true`，前台超时或回合停止时进程转入后台而不是被杀掉；新增 `shell_job` 工具读取增量输出、状态/退出码或停止（先 SIGTERM，2 秒后 SIGKILL 整个进程组）；每个会话内存保留每个后台 shell 最近 30,000 字符输出，溢出追加到 `<KITH_HOME>/projects/<id>/sessions/<sid>/shell.log`（无项目时 `<KITH_HOME>/sessions/<sid>/shell.log`），`ShellJobStarted/Output/Finished` 为瞬时事件、不落库。kithd 新增 `GET /v1/sessions/{id}/jobs`、`POST .../jobs/{job_id}/stop`、`GET .../subagents`、`GET .../subagents/{child}`、`POST .../subagents/{child}/stop`；子会话停止经 `SubagentCancels` 只结束该子会话并保留已产生内容。UI 输入框上方托盘的「任务」标签只列运行中的后台 shell 与子任务（带停止、打开按钮，点击在对话与输入框之间展开可收起的详情块），右侧「任务」面板分组列出后台 shell / 子任务 / 待办并带停止按钮，点进打开可并排或全屏的标签页（后台 shell 显示命令、状态、实时输出与退出码；子任务显示消息与摘要）。`just ci` 全部通过。文档同步 architecture §4.2 / §7.6 / §8 / §14.3 / §20、reference、data-model、usage、design、`research/os-sandbox.md`、ROADMAP、TASKS 与归档、中英 CHANGELOG。
