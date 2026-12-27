# Kith 进度日志

> 最新的在最上面。每完成一项工作，在顶部加一条：日期、做了什么、做了哪些决定、下一步。
> 接手先读下面的「当前状态」（不超过 10 行的现状，不放已完成任务清单），再看 [`TASKS.md`](TASKS.md)。本文只留最近两天的日志，更早的按日期段原文移到 `archive/`：[2026-12-25](archive/PROGRESS-2026-12-25.md)、[2026-12-24](archive/PROGRESS-2026-12-24.md)、[2026-12-23](archive/PROGRESS-2026-12-23.md)、[2026-12-22](archive/PROGRESS-2026-12-22.md)、[2026-12-18 至 2026-12-21](archive/PROGRESS-2026-12-18_21.md)、[2026-12-17](archive/PROGRESS-2026-12-17.md)、[2026-12-16](archive/PROGRESS-2026-12-16.md)、[2026-12-09 至 2026-12-15](archive/PROGRESS-2026-12-09_15.md)、[2026-12-06 至 2026-12-08](archive/PROGRESS-2026-12-06_08.md)。日志里的章节引用是写日志时的编号，之后 ROADMAP 和 architecture 做过重排，不再逐条回改。时间用 Asia/Singapore（UTC+8）。

## 当前状态（2026-12-27）

**在哪里**

- 方向和里程碑见 [ROADMAP](ROADMAP.md)，任务统计见 [TASKS](TASKS.md)（共 285 个，done 230，doing 5，todo 30，blocked 7，canceled 12），组件现状见 [architecture §20](../architecture.md#20-组件一览现状目标与任务)。M4 进行中。
- K-179（后台 shell）与 K-213（任务面板与后台 shell）已完成（一次提交）；文档已同步 architecture、reference、data-model、usage、design、research/os-sandbox 与中英 CHANGELOG。
- K-181 已提交（`0993a63`），K-180 已完成（`a0e4fb5`、文档 `9afde0e`），K-090 已完成（`5cef146`）。
- 最新发布的预发布版是 [v0.1.0-alpha.8](https://github.com/johnny0x38e/kith/releases/tag/v0.1.0-alpha.8)。工作区版本号已升到 `0.1.0-alpha.14`，alpha.9–alpha.13 没有打标签；之后的改动都记在 `CHANGELOG.md` 的 `## [Unreleased]`。

**下一步**

1. K-276–K-279 待本机验证，K-275 待在 GNOME 和 Windows 上对比图标大小。

**阻塞**：没有。

---

## 2026-12-27

- K-179、K-213 完成（一次提交）：`shell` 新增 `background: true`，前台超时或回合停止时进程转入后台而不是被杀掉；新增 `shell_job` 工具读取增量输出、状态/退出码或停止（先 SIGTERM，2 秒后 SIGKILL 整个进程组）；每个会话内存保留每个后台 shell 最近 30,000 字符输出，溢出追加到 `<KITH_HOME>/projects/<id>/sessions/<sid>/shell.log`（无项目时 `<KITH_HOME>/sessions/<sid>/shell.log`），`ShellJobStarted/Output/Finished` 为瞬时事件、不落库。kithd 新增 `GET /v1/sessions/{id}/jobs`、`POST .../jobs/{job_id}/stop`、`GET .../subagents`、`GET .../subagents/{child}`、`POST .../subagents/{child}/stop`；子会话停止经 `SubagentCancels` 只结束该子会话并保留已产生内容。UI 输入框上方托盘的「任务」标签只列运行中的后台 shell 与子任务（带停止、打开按钮，点击在对话与输入框之间展开可收起的详情块），右侧「任务」面板分组列出后台 shell / 子任务 / 待办并带停止按钮，点进打开可并排或全屏的标签页（后台 shell 显示命令、状态、实时输出与退出码；子任务显示消息与摘要）。`just ci` 全部通过。文档同步 architecture §4.2 / §7.6 / §8 / §14.3 / §20、reference、data-model、usage、design、`research/os-sandbox.md`、ROADMAP、TASKS 与归档、中英 CHANGELOG。

## 2026-12-26

- K-180（`a0e4fb5`、文档 `9afde0e`）完成：进程插件、本地 stdio MCP server 和内置 MCP HTTP 适配器的子进程，在全局沙箱开关打开时经 `kith_sandbox::plan_plugin` 启动，策略与 `shell` 相同。可写根是所有已登记项目根、共享 workspace、插件自身目录和临时目录；`KITH_HOME` 不再整树隐藏，只掩码 `credentials`、`data/database`、`providers.toml`、`config.toml` 和 `~/.ssh` 等，bubblewrap / Seatbelt 用 `allow_subpaths` 在掩码后回绑可写根。网络跟随全局设置，MCP HTTP 适配器例外。状态在 `PluginSummary.sandbox`（`GET /v1/plugins`）和 `kith plugin list` 行尾可见；开关关闭时行为与之前一致并报告 `[sandbox] off`。`just ci` 全部通过（含 `lint-desktop`、`lint-wasm`、`test-ui`），插件沙箱集成测试在本机以 `[sandbox] on (linux bubblewrap+landlock+seccomp, network restricted)` 验证。文档已同步 architecture §7.6 / §9 / §20、`research/os-sandbox.md`、`ROADMAP.md` 和中英 `CHANGELOG.md`。
