# Kith 进度日志

> 最新的在最上面。每完成一项工作，在顶部加一条：日期、做了什么、做了哪些决定、下一步。
> 接手先读下面的「当前状态」，再看 [`TASKS.md`](TASKS.md)。时间用 Asia/Singapore（UTC+8）。

## 当前状态（2026-12-13）

**在哪里**

- **方向已定**（Johnny，2026-12-09，不再改变）：Kith 以编程为核心，办公通过可开关的插件兼顾；单用户；数据模型是 owner + 项目 + 会话，记忆分全局 / 项目两层；两个工作模式（编码模式默认、办公模式）是共享能力之上的过滤器。产品目标见 [ROADMAP §0](ROADMAP.md#0-产品目标)。
- **代码**：M0、M1、M2 已完成，M3 基本完成。单用户 schema、仓库、协议、core、kithd 与两层记忆已联合改造；桌面和 Web 侧栏已按项目分组。
- **任务数**：共 189 个，done 133、doing 0、todo 34、暂缓（blocked）11、已取消 11。新增 K-182（服务商 OAuth，延后）。
- **K-087 已完成**（`51ac93f`、`b6724ae`、`288eb35`）：stdio、Streamable HTTP、旧式 HTTP+SSE 和项目级声明已接入，三平台 CI 通过并已合入 main。
- **K-088 已完成**（`100ff9a`）：Auto 分类器支持独立模型与跨 provider；PR #7 三平台 CI 通过并已合入，真实模型验收待做。
- **K-097–K-099 已完成**（PR #8）：bash 按 Codex 的结构做 OS 沙箱。macOS Seatbelt、Linux Landlock + seccomp（可用时再套 bubblewrap）、Windows restricted token。新安装默认开启；机制不可用时仍执行并标明 unavailable。全局开关、项目覆盖、设置页、CLI 和 `kith doctor` 都已接入。关掉沙箱不跳过权限模式和 Auto 分类器。插件进程（K-180）和 Windows 网络强制（K-181）未做。
- **K-160 已完成**（`df71aac`）：模型 ID 支持内含 `/`，三平台 CI 通过并已合入 main。
- **K-161 已完成**（`5ecaa31`）：Command Code 聚合 provider、动态模型列表和设置界面已接入；PR #5 三平台 CI 通过并已合入，Johnny 反馈试用没有问题。
- **K-120 已完成**（`adb68ae`）：准备单用户 schema 草案和测试。
- **K-121–K-124、K-127、K-159 已完成**：仓库、协议、会话、审计、鉴权和记忆切换到单 owner。`0001_init.sql` 直接使用单用户 schema。首个正式发布版（非 alpha/beta）之前可原地改，发布后只追加。
- **变更记录**：用户可见的改动写在根目录 `CHANGELOG.md` 的 `## [Unreleased]`，中英都写。首个正式发布版发出时，这份文件从该版本重新开始。
- **K-128 已完成**：项目按 Git 根或工作目录登记，worktree 归主仓库；支持项目列表和按项目过滤会话。
- **K-125 已完成**：CLI 支持列出项目并按项目 ID 新建会话。
- **K-126 已完成**：桌面和 Web 侧栏按项目展示会话，设置页和记忆抽屉移除旧 profile 文案。
- **K-129 已完成**：删除旧模板和多用户文案，CLI、桌面与内容语言使用 owner 语言偏好。
- **K-130 已完成**：`GET/PUT /v1/config`、设置页写回 `config.toml`，新会话读取最新设置。
- **K-131 已完成**：旧身份类型零残留，计划文档同步，完整回归通过。
- **K-132–K-138、K-093 已完成**：权限规则持久化、文件路径边界、provider 与 API key、会话标题与归档、用量与费用、Windows PowerShell 与三平台 CI、Auto 降级、待审记忆界面均已接入并通过。
- **K-079、K-084、K-119、K-139、K-140、K-141、K-142、K-143、K-144、K-145、K-146 已完成**：owner 口令登录、TLS 与设备令牌、插件热插拔与崩溃自动重启、文件改动检查点与撤销、Skills / 自定义 subagent / 斜杠命令、提问界面、手动压缩与会话分叉、`web_fetch` SSRF 防护、Anthropic prompt caching、密钥脱敏、滚动日志 / `kith doctor` / 稳定错误码均已接入。

**下一步**（2026-12-11 Johnny 定了顺序，沙箱已在 2026-12-12 完成；见 [ROADMAP §2.5](ROADMAP.md#25-2026-12-11-johnny-的决定)）

1. **交互优化批次**拆成 3 个 PR（2026-12-13 Johnny 确认）：① K-175 + K-176 + 界面语言和颜色模式跟随系统已实现（`3e60671`），下一步是 ② K-170 + K-171 + K-172，然后 ③ K-173 + K-174。K-177 与 K-163 同一个 PR。K-182 服务商 OAuth 延后，排在 K-163 / K-177 之后。K-088 的真实模型验收仍待做。
2. 沙箱的后续：插件与 MCP 子进程（K-180）、Windows 网络强制和重解析点（K-181）。后台 shell（K-179）要走同一套沙箱。
3. K-163 OpenRouter、K-164 OpenCode Zen / Go；然后是解除暂缓的 K-150 图片附件、K-154 完成通知，再往后是其余暂缓任务。
4. K-158g（skills 开关）是 K-158 的第二批，顺序未定；M3 剩 K-061 内置终端（以后作为 K-171 的终端标签）和 K-070 UDS 监听（P2），排期靠后。

**此前已拍板**

- 2026-12-08：界面抽到 `kith-ui`，桌面和浏览器共用；记忆默认待审（Q10）；不引入 `KITH.md`，只读 `AGENTS.md` 和 `CLAUDE.md`（Q12）；M3 桌面端包含 Windows。`gpui-kit` 已精确锁定 `=0.13.0`。
- 2026-12-09：`K-061` 做完整交互式 PTY 终端，VT 仿真选 `libghostty-vt`（包一层薄 trait），用户终端与 Agent `bash` 工具解耦，排期往后放。
- 2026-12-12：OS 沙箱以 Codex（`640a5d9`）为蓝本；用户可全局开关，项目可覆盖；新安装默认开启，平台机制不可用时标明 unavailable 后仍执行命令。

---

## 2026-12-13

### K-175、K-176：设置分标签、记忆开关、语言和颜色跟随系统

- 设置拆成通用、模型、权限、插件、记忆、项目、远程设备、关于。项目设置是设置里单独的「项目」标签（排在记忆之后，Johnny 2026-12-13 要求），不再有侧栏临时按钮和单独页面。顶部选项目（默认当前会话所在的项目，否则最近使用的），下面是项目记忆、是否使用全局记忆、项目记忆列表、项目默认工作模式、项目沙箱覆盖、项目插件覆盖和只读的 skills 列表；当前会话工作模式从插件标签挪到这里（所选项目是当前会话的项目时显示）。skills 是按会话发现的，没有按项目查询的接口，所以只在所选项目有当前会话时列出；按项目开关 skill 并入 K-158g。`open_settings_at(tab, project)` 给 K-170 的项目行入口用。
- 界面语言和颜色模式默认跟随系统。选跟随系统时 `config.toml` 不写 `locale`，颜色模式缺省为 `system`。桌面用 `sys-locale` 读操作系统语言；Web 读浏览器语言。`KITH_LOCALE` 仍优先。跟随时监听系统外观；标题栏切换写回同一设置。`KITH_PROTO_THEME` 仍可在启动时钉住颜色，直到用户改颜色模式。
- 记忆：`[memory] global` 默认开；`projects.memory_enabled` 默认开；`use_global_memory` 空值跟随全局。会话开始时把生效的两层记在 `sessions.memory_project` 和 `memory_global`，之后改开关只影响新会话。插件页的记忆行和 `kith memory on/off`（`--project` 改当前目录所在项目）读写同一组开关。
- 权限标签仍保留全局沙箱和当前会话的权限模式。这两项不在最初的标签清单里，但原来就在设置页上。
- 下一步：交互优化的第二个 PR，K-170 + K-171 + K-172。

### 预发布数据政策，并新增 CHANGELOG（只改文档）

- 决定：alpha 与 beta（例如 `v0.1.0-alpha.1`、`v0.1.0-beta.2`）不为配置、数据库或其他落盘数据做迁移或向后兼容。首个正式发布版（非 alpha/beta）之前可原地改 `0001_init.sql` 和配置形状，不加兼容层；发布后只追加迁移。K-166 的启动检查保留。
- 根目录新增 `CHANGELOG.md`。用户可见的改动记在 `## [Unreleased]`，英文和简体中文都写。首个正式发布版发出时，这份文件从该版本重新开始，预发布条目删除。
- 下一步仍是交互优化的第一个 PR：K-175 + K-176 + 语言和颜色模式跟随系统。

### 交互优化方案确认，并列入 K-182（只改文档）

- Johnny 确认 K-176：全局记忆开关放 owner 配置 `[memory] global = true`（默认开）；项目记忆开关放 `projects` 表字段（默认开）；项目可单独设「是否使用全局记忆」，空值跟随全局开关；`auto_adopt` 保留。还没发 beta，直接把 `[memory] enabled` 换成新字段，不做旧配置兼容。CLI 为 `kith memory on/off`，`--project` 只改当前项目。插件页的记忆一项读写同一个设置。
- 界面语言默认跟随系统：选项为「跟随系统 / English / 简体中文」。选跟随系统时 `config.toml` 不写 `locale`。桌面读操作系统语言设置（不只看 `LANG` / `LC_ALL`），Web 读浏览器语言。`KITH_LOCALE` 仍优先。
- 颜色模式默认跟随系统：选项为「跟随系统 / 浅色 / 深色」，存 owner 配置。跟随时监听系统外观并即时切换；Web 读 `prefers-color-scheme`。标题栏的深浅色切换写回同一设置。
- K-175：全局设置拆成通用、模型、权限、插件、记忆、远程设备、关于；项目记忆、项目插件覆盖和项目默认工作模式放到项目设置页。
- K-177 方案确认：不做统一档位，每个模型带推理能力描述；与 K-163 同一个 PR，本批不做。
- 新增 K-182：服务商 OAuth 登录，先做 OpenAI（ChatGPT 订阅）。P2，延后，排在 K-163 / K-177 之后。与 K-156（MCP OAuth）不是一回事。
- 任务数改为 189（done 131、todo 36）。下一步实现交互优化的第一个 PR：K-175 + K-176 + 语言和颜色模式跟随系统。

---

## 2026-12-12

### K-097–K-099：Seatbelt profile 与 restricted token 修正

- macOS 的 profile 不再写 `vnode-type PIPE`（`sandbox-exec` 把它当成未绑定变量）。可写根同时带上规范路径，覆盖 `/var` 到 `/private/var` 的符号链接。
- Windows 的 restricting 列表改为合成 NT SID、登录 SID 和 Everyone。用户 SID 仍然不在列表里。`LUA_TOKEN` 被拒绝时去掉该标志再试一次。
- 受限进程不用 `LUA_TOKEN`（完整性级别下降后 `CreateProcessWithTokenW` 会拒绝访问）。`CreateProcessAsUserW` 返回 1314 时改用 `CreateProcessWithTokenW`。标准句柄或桌面打不开时去掉它们再启动，写入限制不变。

### K-097–K-099：OS 沙箱（PR #8）

- bash 在权限判定之后套上 OS 沙箱。macOS 用 Seatbelt，Linux 用 Landlock + seccomp（bubblewrap 可用时套在外面），Windows 用 write-restricted token，Job Object 只负责进程结束时清理。
- 决定：新安装默认开启。关掉之后命令与以前一样执行，状态写 `[sandbox] off`，权限模式和 Auto 分类器照常。机制不可用时仍执行，状态写 unavailable。
- 可写范围是项目目录和临时目录。凭据目录的拒绝只在 Seatbelt 和 bubblewrap 上生效；只有 Landlock 时状态写明 read-all write-limited。Windows 不声称限制了网络。
- 全局开关在 `config.toml`、`GET/PUT /v1/config`、设置页和 `kith sandbox`。项目覆盖在 `projects.sandbox_override`，空值继承全局。
- 未做：插件和 MCP 子进程（K-180）、Windows 网络强制和重解析点（K-181）。后台 shell（K-179）以后必须走同一套沙箱。
- 下一步：交互优化批次 K-170–K-177。

---

## 2026-12-11

### K-088：Auto 分类器（`100ff9a`）

- 分类器可独立指定 `provider/model`，也可使用不同 provider；留空时使用当前会话的主模型。分类请求与对话隔离，仅包含用户消息和工具调用。
- 调研 Claude Code、Codex、OpenCode 和 Gemini CLI 的审批方式，见 [auto-permissions.md](../research/auto-permissions.md)。离线测试、本地 `just ci` 和 PR #7 三平台 CI 通过并已合入；真实模型验收与 OS 沙箱仍待完成。

### K-161 合入收尾

- PR #5 的 Ubuntu、macOS、Windows CI 全部通过，Command Code 聚合 provider 已合入 main（实现 `5ecaa31`）；Johnny 反馈试用没有问题。
- K-161 标记为完成，下一步按计划设计 K-088 Auto 分类器，并推进 OS 沙箱 K-097–K-099。

### 新增工具任务：`web_search` 与后台 shell（只改文档）

- Johnny 决定把调研市面 Agent（Claude Code、OpenCode、Gemini CLI、Codex、Zed）工具清单得到的两个工具列进内置工具计划：**`web_search`（K-178）**，补上「从问题到 URL」的信息获取缺口；**后台 shell（K-179）**，解决长任务阻塞 `bash` 的问题，也契合 kithd「客户端断开后会话继续跑」。**LSP 语义导航暂不加**（Johnny：难度比较大）。
- 两个任务放 M4，状态 `todo`、P2、排期未定；搜索服务提供方和后台 shell 的交互形态动手前先和 Johnny 确认。K-179 与 K-061 内置终端的边界已写进两边备注：K-061 面向人（交互式 PTY），K-179 面向 agent（后台长任务与输出订阅），互不依赖。
- 同步了 TASKS（K-178、K-179 与统计）、ROADMAP（§2.5 决定 11、M4 范围与任务列表、§7 对照表）、architecture（§8 内置工具集、§20 工具组件）。下一步是 PROGRESS「下一步」里的 K-088 与 OS 沙箱。

### 思考模式设置缺口

- Johnny 提议统一常见思考强度：能从服务商获得能力信息时做映射，拿不到时允许用户自行配置，并参考 OpenCode 的多 provider 设计。具体档位、能力来源和映射规则待讨论，见 K-177。
- 已核对 OpenCode 模型变体文档与多个服务商的 reasoning 参数和能力列表，记录于 [thinking-effort.md](../research/thinking-effort.md)；未使用密钥发送真实推理请求。
- Johnny 反馈 Command Code 试用没有问题，并指出缺少 thinking / effort 选项；GUI 交互留到后面的优化批次。
- `ModelPrefs.thinking` 已定义 `default/off/low/high/max`，但主循环构造普通对话请求时使用默认值，没有读取该配置；设置页也没有入口。适配器已有部分参数映射，不能据此认为配置已经生效。
- 新增 K-177，先确认配置作用范围、默认值及模型能力，再接入请求和界面。思考内容如何展示仍由 K-174 处理。

### K-161：Command Code 聚合 provider（`5ecaa31`）

- 接入预设和模型协议覆盖：模型列表只支持 Messages 时使用 Messages，同时支持 chat 时使用 chat；配置覆盖优先。两种协议均可使用 Bearer 鉴权和额外 header。
- 设置页可刷新和选择模型，列表按 provider 缓存 24 小时；刷新失败使用已有缓存。真实模型列表样本、协议路由、本地 HTTP 往返和工具调用录制回放已加入测试。
- 验证：本地 `just ci` 与 PR #5 三平台 CI 通过，Johnny 反馈试用没有问题；PR #5 已合入。

### K-160：模型 ID 支持斜杠（`df71aac`）

- provider 保存和设置页使用相同校验规则，允许模型 ID 内含 `/`，拒绝空白字符和首尾 `/`。模型规格仍按第一个 `/` 分隔 provider 和模型。
- 验证：保存后重新加载和解析的测试、本地 `just ci` 及三平台 CI 通过；PR #3 已合入。

### K-087：MCP 适配器实现（`51ac93f`、`b6724ae`、`288eb35`）

- 现有进程插件使用自有 JSON-RPC 方法，不能直接连接 MCP server；项目声明还需要在发现和启用时保持项目隔离。
- 查阅 MCP Rust SDK 文档：当前 SDK 不再提供旧式双端点 HTTP+SSE 传输，需要单独处理。实施计划保留本地 stdio、Streamable HTTP、旧式 HTTP+SSE、项目显式开启和权限检查的验收。
- 全局插件 manifest 增加 `mcp_stdio` 运行时：MCP 握手、通知、工具分页、命名空间及调用结果转换；工具至少为 R2。mock 子进程测试覆盖握手、分页、通知、调用、错误和停用。取消调用时终止当前连接，避免剩余响应与下一次调用混淆。
- 远程 HTTP 在独立适配器子进程中运行；Streamable HTTP 使用 MCP Rust SDK，旧式 HTTP+SSE 检查服务端给出的 POST 地址与原 URL 同源。header 和进程环境变量从环境或 `api_keys.toml` 读取，HTTP 禁止跟随重定向。
- 项目声明按项目隔离，只接受所属项目的显式开关；全局启用或重载不能绕过。桌面和 Web 对项目声明只显示项目开关。
- PR 的 Windows CI 曾在项目 MCP 工作目录测试失败：实际路径为普通格式，预期路径经过规范化后带 `\\?\` 前缀；测试改为分别规范化两边的路径后再比较，修复后 Windows CI 通过。
- 验证：`just ci` 通过；模拟测试覆盖本地进程、两种 HTTP 传输、header、跨来源地址与重定向、项目授权和禁用后的模型请求。尚未连接真实 Context7 或其他远程 MCP 服务。
- 已快进合入 main；接着做 Command Code provider（K-160、K-161）。

### 记录 Johnny 2026-12-11 的决定（只改文档，`332b3b0`）

- **K-167**「总是允许」默认作用域改为本项目。**K-168** 加 Apache-2.0 `LICENSE`（Q13 已决定）。**K-169** README 加「从源码运行」。K-166 的启动错误不再提示删除文件（补充）。
- **顺序**：K-087 MCP → Command Code provider（K-160、K-161）→ K-088 Auto + OS 沙箱 → 交互优化批次（K-170–K-176）→ K-163、K-164 → K-150、K-154 → 其余暂缓。Q1、Q8 随之确认为已决定。
- **Q7**：OS 沙箱提前到 M4，与 Auto 一起做；K-097–K-099 从 M5 移到 M4。**Q11**：PWA 允许，只用一个手写的静态 `sw.js`。**Q16**：不加密数据库，依赖操作系统磁盘加密，K-105 取消。至此 architecture §16 的 Q1–Q17 全部有结论。
- **暂缓**：P2 任务 K-147–K-157 继续暂缓，除了 K-150 图片附件和 K-154 完成通知，它们改回 `todo` 并移到 M4。K-156 缩小为只做 MCP 的 OAuth；HTTP / SSE 传输和静态 header 并入 K-087（architecture §9.6 已改）。
- **中转 provider**：新增 K-160（模型 ID 允许 `/`）、K-161（聚合 provider 基础加 Command Code 预设，含 Claude 和动态模型列表）、K-163（OpenRouter）、K-164（OpenCode Zen / Go，只用 API key）；调研方案里单独的 K-162（动态模型列表）因 Johnny 决定第一版就支持 Claude 而并入 K-161，K-162 标为已取消。不依赖 models.dev。设计写进 architecture §10.1。
- **交互优化批次**（新增 K-170–K-176）：K-170 侧栏（项目常驻、会话菜单、添加项目、工作区切换）；K-171 主区域标签页；K-172 对话流内嵌 diff；K-173 审批和提问内嵌；K-174 运行状态行与思考过程设置；K-175 设置页分标签与项目设置页；K-176 记忆开关重设计（设计待确认）。多窗口和标签分屏记为后续增强。设计写进 architecture §14.4、§12。
- 核对设置页现有项后，标签比 Johnny 说的多一个「远程设备」，「关于」是新增内容（K-175）。
- 任务统计改为 183 个：新增 K-160–K-164、K-170–K-176 共 12 个，K-105 和 K-162 取消，K-150、K-154 解除暂缓，K-097–K-099 移到 M4。统计表原来的 todo 数多算了 1，已按实际行数更正。
- 同步：TASKS（统计、执行顺序、新增任务）、ROADMAP（§0.6、新增 §2.5、M4 / M5 / 暂缓 / 已取消、§5.1、§5.2、§7）、architecture（§1.2、§7、§9.5、§9.6、§10.1、§12、§14.4、§16 的 Q1 / Q7 / Q8 / Q11 / Q16、§19、§20）、data-model §7、AGENTS.md 的 MCP 一句。

### K-169：README 加「从源码运行」（`dfb1559`）

- 新增「从源码运行 / Run from source」一节：先决条件（固定的 Rust 工具链、just、C 编译器、Linux 的 GPUI 系统库、Web 端的 `wasm-bindgen-cli` 0.2.130）、`just kithd` + `just desktop`、`kith` CLI 常用命令和审批快捷键、Web 端 `just web-build`、数据目录 `~/.kith` 与 `KITH_HOME`、在设置页或用环境变量配置 API key，并提到 `v0.1.0-alpha.1` 标签。
- 核对方式：用临时数据目录启动 `kithd`，确认首次启动只生成 `kith.db`、`token`、`logs/`、`plugins/`，`config.toml`、`providers.toml`、`api_keys.toml` 要保存设置后才有；`kith project list`、`kith doctor` 能连上。Linux 系统库清单与 CI 和 architecture §14.2 一致。
- Johnny 要求：README 不写「改了表结构就删数据库」之类的建议，只说明预发布阶段不迁移、版本不一致时 `kithd` 拒绝启动。
- 没验证：macOS / Windows 上 C 编译器的具体要求是按 rusqlite 内置 SQLite 的常识写的，CI 没有单独检查。

### K-168：添加 Apache-2.0 许可证（`210bbd5`）

- Johnny 决定（Q13）：许可证用 Apache-2.0。仓库根目录新增 `LICENSE`，是 apache.org 的 Apache License 2.0 官方全文（11358 字节，SHA-256 `cfc7749b…`）。
- workspace 的 `[workspace.package]` 早就写了 `license = "Apache-2.0"`，12 个 crate 全部 `license.workspace = true`，不用再改。
- README 末尾加了许可证一节。仓库可见性不变，仍是私有。
- ROADMAP §5.1 第 6 条、§5.2 和 architecture §16 的 Q13 标为已决定。

### K-167：「总是允许」默认作用域改为本项目（`2c5d74a`）

- Johnny 决定：审批时点「总是允许」，默认写的规则作用域是本项目（原来是本会话）。仍可选本会话或所有项目。
- 桌面和 Web：审批弹窗的作用域默认选「本项目」。CLI：`A` / `always` 和 `p` / `project` 都写本项目规则，新增 `s` / `session` 写本会话规则，`g` / `global` 不变；中英文提示文案同步。
- kithd 和 kith-core 没有默认值（作用域由客户端选择），不需要改。
- 测试：CLI 输入解析单测；`ui-tests` 下的点选测试（点「总是允许」再点确认，发出的回复是本项目作用域）。`cargo test -p kith-ui --features ui-tests` 通过。
- ROADMAP §5.1 第 5 条标为已决定。

### K-166 补充：启动错误不再提示删除文件（`98d4e4c`）

- Johnny 要求：schema 不一致的启动错误不能让用户去删数据库或任何文件。
- `open_and_reconcile_store` 的错误改为中英双语的一句话：数据库版本与当前 kithd 不一致（预发布版本的表结构已变更），无法启动；后面附数据库路径和缺失的表或列，只用于排查，没有任何删除指引。
- 测试：kithd 单测断言中英两句、路径和缺失的表都在，并且不含「delete」「删除」。
- 同步 TASKS（K-166 验收标准）、architecture §11.1、data-model §7 里的说明。

### K-166：启动时检查数据库 schema 是否过旧（`94d9972`）

- 问题：开发期原地改 `0001_init.sql`，旧库里 `schema_migrations` 已记录 `0001_init`，启动时不会重建表；旧库缺 `sessions.project_id` 等列时，kithd 照常启动，之后每个请求都报 `internal session error ... no such column`。
- 修复：`Store::schema_mismatch` 按 `MIGRATIONS` 在内存里新建一个库，逐表比较表是否存在、列是否齐全（`pragma_table_info`）。`open_and_reconcile_store` 发现差异就返回错误，kithd 启动失败并提示：数据库是过旧的预发布 schema，预发布阶段的 schema 变更不做迁移，请删除该文件（以及旁边的 `-wal`、`-shm`）后重新启动。多出来的表或列不算差异。
- 测试：store 单测覆盖新库、缺表的旧库和 `sessions` 缺 `project_id` 的旧库；kithd 单测覆盖启动拒绝旧库、新库和当前库正常启动。

### K-165：保存 provider 设置后立即生效（`c38c897`）

- 问题：`kithd` 只在启动时构建一次 provider 注册表；设置页保存 API key 后文件已写入，但运行中的注册表仍是 `unconfigured`，界面显示 `unconfigured/unconfigured`，对话报 `auth: no LLM provider configured`，要重启才生效。
- 修复：`PUT /v1/providers` 保存成功后用 `load_provider_registry` 从磁盘重建注册表，替换 `SessionManager` 里 `RwLock` 保护的当前注册表。已加载的会话不直接持有 provider，而是持有 `RegistryProvider`，每次调用时按会话的 `provider/model` 从当前注册表解析；`unconfigured` 会话仍发 `unconfigured` 模型名时改用当前默认模型。压缩模型和标题模型同样跟随当前注册表。
- 桌面和 Web 保存 provider 后重新拉取会话列表，输入框旁的模型名随之更新。
- 测试：路由级测试启动一个本地 OpenAI 兼容的模拟服务，无 key 启动、创建会话、保存 key，然后会话列表、快照和新会话都显示 `deepseek/deepseek-flash`，已加载会话的一轮对话到达模拟服务。
- 新增任务 K-165（本条）和 K-166（启动时检查数据库 schema 是否过旧）。K-160–K-164 预留给中转 provider 接入。

### K-158d：工作模式与插件开关的界面（`98eb4b3`）

- `kith-ui`：会话工具栏在权限模式标签旁加工作模式按钮，点一下在编码 / 办公之间切换（下一轮生效）；命令面板新增「切换工作模式」。设置页新增三块：当前会话工作模式、项目默认工作模式（用于新会话）、插件列表。插件列表按当前会话的项目和工作模式显示是否生效，每个可开关的插件有「全局」和「本项目」两组三态按钮（开 / 关 / 默认）；`builtin.memory` 显示「由配置文件控制」。
- 桌面和 Web 的 `UiCmd` 新增 `SetWorkMode`、`SetProjectWorkMode`、`RefreshPlugins`、`SetPluginGlobal`、`SetProjectPlugin`，`UiUpdate` 新增 `WorkMode`、`Project`、`Plugins`；改开关后重新拉取插件列表，快照同步会话的 `work_mode`。
- `kith-i18n`：中英文文案。
- 顺带修好 `ui-tests` 特性下的测试代码（`SessionSnapshot` / `SessionSummary` 缺 `work_mode`，`Project.default_work_mode` 类型变了）。
- 验证：`just ci` 通过，`cargo test -p kith-ui --features ui-tests` 通过；界面没有手动点测。
- **K-158 主体完成**（K-158a–f）；K-158g（skills 开关和插件 skills 目录）是第二批。

### K-158e：插件提示词段（`84b277e`）

- `kith-plugin-api`：manifest 新增 `prompt`；`InitializeResult.prompt`、`Contributions.prompt`（有就覆盖 manifest）。
- `kithd`：分片快照的 `PluginSlice.prompt`（去首尾空白，单个插件上限 16 KiB，超出截断并标注）；turn 开始时，on-demand 且有工具的插件把提示词段放进清单项，随 `plugin_load` 结果返回；eager 插件和没有工具的插件拼成 `## Plugin <id>` 段，放进 `Agent.plugin_prompt`（system prompt 里排在模式段之后，上下文视图里叫 `plugin_prompts`）。不生效的插件不出现。
- **范围调整**：插件自带的 skills 目录没做。skills 注册表现在在会话加载时建一次，要支持插件 skills 得改成每个 turn 按生效插件重建索引，改动不小，挪到 K-158g（和 skills 开关一起做）。
- 测试：`plugin_prompt` 优先级与截断单元测试；`process_plugin.rs` 端到端（eager 插件的 manifest 提示词进 system prompt；on-demand 插件 `initialize` 给的提示词只在 `plugin_load` 结果里出现；两者全局关闭后，新会话请求的 system 和 tools 里没有插件 id、提示词、`plugin_load` 或清单）。
- 下一步：K-158d（桌面和 Web 界面）。

### K-158f：按需加载（插件清单与 `plugin_load`）（`2f288bf`）

- `kith-plugin-api`：manifest 新增 `load`（`eager` | `on_demand`，缺省 `on_demand`）；内置记忆插件标为 `eager`。
- `kith-core` 新模块 `plugin_catalog`：`PluginCatalogEntry`、`render_catalog`（system prompt 的 `# Available Plugins`：插件 id、一句描述、工具名）、`loaded_plugins` / `hidden_tools`（从会话历史里成功的 `plugin_load` 调用推出已加载的插件，不另存）、内置 R0 工具 `PluginLoadTool`（返回工具列表和插件的提示词段，未知插件返回错误并列出可选项）。`Agent.plugin_catalog` + `set_plugin_catalog`；`step_tools` 去掉未加载插件的工具并加上 `plugin_load`；`resolve_tool` 认 `plugin_load`；直接调用未加载插件的工具仍可执行；子 agent 的清单按它的工具白名单过滤。清单段排在 skills 之后、memory 之前。
- `kithd`：turn 开始时，生效插件里 `on_demand` 且有工具的进清单，`eager` 的照旧直接进 `tools`；上下文视图的插件项加 `on_demand`、`loaded`，提示词段多一个 `plugins`；`kith chat` 的 `/context` 显示「listed, load on demand」或「loaded」。
- 测试：`plugin_catalog` 单元测试（只认成功的加载、隐藏其余、清单文本、`plugin_load` 输出与 R0）；`process_plugin.rs` 端到端（第一步只有清单和 `plugin_load`，加载后下一步带上工具并执行成功，下一个 turn 仍保持已加载，上下文视图一致）；`kith-core/tests/unavailable_tool_history.rs`：Anthropic、OpenAI 兼容、DeepSeek 的请求构造在历史含已不可用工具调用时照原样回放调用和配对结果（DeepSeek 带 reasoning 回放）。**这些是离线请求体测试；没有 API key，没有在真实 provider 上验证。**
- 已有的进程插件测试改用 `eager` manifest（它们直接断言工具 schema）。
- 下一步：K-158e（插件提示词段；skills 目录视规模决定）。

### K-158c：开关 API、客户端与 CLI（`457a560`）

- `kithd` 路由：`GET /v1/plugins?project=&work_mode=` 每行加 `toggleable`、`work_modes`、`global`、`project`、`effective`、`work_mode`（模式缺省用项目默认，再缺省 `coding`）；`PUT /v1/plugins/{id}/global` 和 `PUT /v1/projects/{pid}/plugins/{id}`（`{ enabled: true | false | null }`，null 清除覆盖）；全局关会停进程，全局开只记偏好、由下一个 turn 按需启动；`builtin.memory` 返回 400，未知项目返回 404。`/v1/plugins/{id}/enable`、`disable` 保留（写全局覆盖并立即启停）。
- `GET /v1/sessions/{id}/context`：返回下一个 turn 的提示词段（`base` / `work_mode` / `instructions` / `skills` / `memory`）、工具 schema 及来源（`builtin` 或插件 id）、skills、生效插件（是否已在运行）、消息数和粗略 token（字符数 / 4）。turn 进行中 500ms 拿不到会话锁返回 409。instructions 和 memory 是上一个 turn 刷新后的内容。类型放在 `kith-protocol::context`，客户端共用。`kith-core` 新增 `Agent::system_prompt_sections` 和 `Agent::request_tools`，`compose_system_prompt` 改为拼接这些段，输出不变。
- `kith-client`（原生与 WASM）：`CreateSessionOpts.work_mode`；`CreatedSession`、`SessionSummary`、`SessionSnapshot` 带 `work_mode`；`PluginSummary` 带开关字段；新增 `set_work_mode`、`set_project_work_mode`、`list_plugins_for`、`set_plugin_global`、`set_project_plugin`、`session_context`。
- CLI：`kith run|chat --work-mode coding|office`（新会话的模式；配合 `--session` 时先切换）；`kith chat` 的 `/work-mode [coding|office]` 和 `/context`；`kith plugin list [--project] [--work-mode]` 多一列 `global=… project=… effective=…`（`builtin.memory` 显示 `config.toml`）；`kith plugin enable|disable|reset <id> [--project]`；`kith project mode <id> [coding|office]`；中英文文案。
- 测试：`process_plugin.rs` 新增开关 API 与上下文视图的端到端测试，包括**零开销断言**：全局关闭并清除项目覆盖后，新会话请求的 system、tools 和 messages 序列化后不含插件 id；`plugin_cmd.rs` 覆盖列表列、项目覆盖和全局 reset；`/work-mode`、`/context` 解析；`approx_tokens`。
- 下一步：K-158f（按需加载：插件清单与 `plugin_load`）。

### K-158b：插件开关持久化、生效规则与按需启动（`0841072`）

- `kith-plugin-api`：manifest 新增 `work_modes`（缺省空 = 两种模式都开）和 `default_enabled_in(mode)`。
- `kith-store`：`0001_init.sql` 原地把 `plugins.enabled` 改成可空（NULL = 跟随模式默认，旧开发库需删掉重建）；新增 `PluginPrefsRepository`（注册、全局三态、项目覆盖增删；项目覆盖行不存在 = 不设置）。
- `kithd`：`PluginPrefs` trait（daemon 用 `StoreHandle`，单独的 `PluginManager` 用内存实现）和纯函数 `effective(project, global, manifest, mode)`；插件快照按插件分片，`snapshot_for(ids)` 只给生效的插件取租约；每个 turn 开始时算生效集合并 `ensure_active`，启动失败发持久事件 `AgentEvent::PluginUnavailable`，turn 照常跑（CLI 打一行提示）；上次启动失败的插件下个 turn 会再试一次。
- `PluginHost::enable` / `disable` 现在写全局覆盖（开 / 关）再启停进程；新增 `reset_global`（清全局覆盖，不停进程）和 `set_project_override`（不启停进程，由下一个 turn 按需启动）。`builtin.memory` 不进开关，enable / disable 直接报错并指向 `[memory] enabled`。启动时和列插件时把已发现的插件登记进 `plugins` 表，保留已有覆盖。
- 测试：`effective` 三层优先级、store 往返与清除、manifest `work_modes` 缺省；`process_plugin.rs` 新增端到端测试（turn 前不启动；编码模式只启动并暴露两模式插件；切到办公模式后办公插件加入；坏插件发 `PluginUnavailable` 但 turn 完成；项目覆盖关闭后工具消失；全局关闭坏插件后不再通知；`builtin.memory` 不能停用）；`kith/tests/plugin_cmd.rs` 改用一个进程插件测启停（原来拿 `builtin.memory` 测，现在会被拒绝）。
- 下一步：K-158c（插件开关、上下文查看的 API、客户端与 CLI）。

### K-158a：工作模式类型、会话与项目字段、切换记录（`e42b14b`）

- `kith-protocol` 新增 `WorkMode`（`coding` / `office`，`work_mode` 模块），`Project.default_work_mode` 改用它；新增持久事件 `AgentEvent::WorkModeChanged`。
- `kith-core`：`EntryKind::WorkModeChange`（不产生模型消息）；`SessionState.work_mode`，子会话继承父会话的模式并写进子会话行；`Agent.work_mode_prompt` 放在基础提示词之后，`Agent.turn_notes` 在用户消息之后提交为上下文消息。
- `kith-store`：`0001_init.sql` 原地给 `entries.kind` 加 `work_mode_change`（旧开发库需删掉重建）；`OwnerSession.work_mode`、`NewOwnerSession.work_mode`、`Store::set_session_work_mode`、`ProjectRepository::set_default_work_mode`。
- `kithd`：创建会话可带 `work_mode`（缺省项目默认）；快照、列表和创建响应带 `work_mode`；`PUT /v1/sessions/{id}/work-mode` 写列、追加 entry（turn 进行中时排队到 turn 结束）、发事件；`PATCH /v1/projects/{id}` 改项目默认模式；每个 turn 按当前模式加模式段（`prompt-work-mode-*`，中英文），模式和模型上次见到的不同时加一行切换说明（D6）。办公模式不去掉任何内置工具（D2）。
- 测试：`kithd/tests/work_mode.rs`（切换、entry、事件回放、提示词段、切换说明只出现一次、办公模式下 write / edit / bash 仍在、项目默认模式）、store 的 entry 往返与列更新。
- 已知限制：切换后、下一个 turn 前 kithd 重启，切换说明会丢失（模式段仍正确）。
- 下一步：K-158b（插件开关持久化、生效规则与按需启动）。

### K-158：工作模式与插件开关的设计决定

- **Johnny 2026-12-11 确认**：D1 生效 = 项目覆盖 ?? 全局覆盖 ?? 模式默认（三态，不做会话级覆盖）；D2 办公模式不去掉任何内置工具，模式只影响插件默认开关和 system prompt；D3 插件进程在 turn 开始时按需启动，失败不让 turn 失败、发可见通知；D4 skills 开关存 `skill_overrides`，第二批做；D5 按需加载（插件清单 + `plugin_load`）这次一起做；D6 切换模式写 `work_mode_change` 记录和 `WorkModeChanged` 事件，下一个 turn 给模型加一行说明。另定：项目声明的 MCP server 等永不自动启动；开发期 schema 原地改 `0001_init.sql`，不做旧库迁移，本地开发库删掉重建。
- K-158 拆成 K-158a–g（TASKS 新增 7 行，共 166 个任务），K-158 改为 `doing`；architecture §9.5、data-model §6.1 与 §8、ROADMAP 已同步。
- 下一步：K-158a（`WorkMode` 类型与会话、项目字段）。

### Windows CI：插件目录监听测试

- GitHub Actions 在 `f51da05` 上只有 `windows-latest` 失败：`crates/kithd/tests/process_plugin.rs` 第 5 步在 beta 仍为 Active 时删除它的目录，Windows 返回错误码 32（文件被占用）。原因是进程插件以插件目录为工作目录启动，Windows 不允许删除正在被进程当作工作目录的目录；Unix 没有这个限制。
- 测试只在 Windows 上先 `disable` beta，等子进程退出后再删目录，随后的 `Uninstalled` 事件和空快照断言两个平台保持一致；Unix 仍测试直接删除运行中的插件。`process_plugin.rs` 里其余测试没有删除或改名运行中插件目录的操作。
- `docs/architecture.md` §9.4 补一句：Windows 上要先停用或卸载插件，再删它的目录。
- 下一步：推送后确认 Windows CI 通过，再与 Johnny 对齐 K-158、Q1 或 Q8 的设计。

### K-141：Skills、自定义 subagent 与斜杠命令（`42ad7d9`）

- **设计确认（Johnny，2026-12-11）**：同时扫描 `KITH_HOME/{skills,agents,commands}` 与项目 `.kith/`，并只读兼容 `.agents/skills` 与 `.claude/{skills,agents,commands}`（优先级 `.kith > .agents/.claude > KITH_HOME`）；增加内置只读 R0 工具 `skill({ name })` 按需读取全文；在 `kithd` 的 `send_message` / `steer` / `send_now` 服务端统一展开自定义 `/<cmd> [args]`（支持 `$ARGUMENTS`）。
- `kith-protocol` 新增 `extensions` 线上传输类型；`kith-core::extensions` 实现轻量 YAML frontmatter 解析、多目录发现与优先级覆盖、`# Available Skills` 紧凑索引、`SkillTool`、`agents/*.md` 转为 `SubagentSpec`（仍走 `tighten` 权限收紧）以及斜杠命令模板展开；同时修复 SQLite 下 subagent 子会话缺少 `sessions` 行导致外键失败的问题（`SessionStore::ensure_child_session`）。
- `kithd` 新增 `GET /v1/sessions/{id}/extensions` 与服务端斜杠命令展开，`kith-client`（原生 + WASM）接入 `list_extensions`；`kith chat` 新增 `/skills`、`/agents`、`/commands`；`kith-ui` 命令面板（Cmd/Ctrl+K）展示当前会话的自定义斜杠命令并支持直接发送或预填参数；补齐中英文文案、优先级单测与端到端测试；`just ci` 通过。
- 下一步：与 Johnny 对齐 K-158（工作模式与插件开关）、Q1（K-087 MCP 适配器）或 Q8（K-088 Auto 分类器）的设计，并推送 `main` 至远端。

### K-140：文件改动检查点与撤销（`c0198e4`）

- **设计确认（Johnny，2026-12-11）**：采用工具写前快照（只捕获 `write` / `edit` 改到的文件，不追踪 `bash` 副作用）；回退只恢复磁盘文件、保留对话历史；回退前检测到用户外部改动时整次中止并列出冲突文件，不覆盖。
- `kith-protocol` 新增 `CheckpointId` 与 `checkpoint` 线上传输类型；`kith-core::checkpoint` 实现 `CheckpointStore`、`TurnCheckpointRecorder`、`plan_restore` 与 `apply_restore`，在 `Agent` 执行 `write` / `edit` 之前记录 turn 内首次改动前的原文件（上限 10 MiB）与写后 SHA-256，并在同一 turn 的 subagent 写操作中共享记录器。
- `kith-store` 在 `0001_init.sql` 新增 `checkpoints` 和 `checkpoint_files` 表，实现 `CheckpointRepository` 与 `StoreHandle::CheckpointStore`；`kithd` 接入 `GET /v1/sessions/{id}/checkpoints` 与 `POST /v1/sessions/{id}/checkpoints/{cid}/restore`（支持 `dry_run` 预览、Git 暂存区提示、回退后清理 `ReadTracker` 并在会话恢复时衔接 `turn` 计数）。
- `kith-client`（原生 + WASM）、`kith chat`（`/checkpoints`、`/rewind [id]`、`/undo` 与冲突中止提示）和 `kith-ui`（桌面与 Web 共用的会话操作面板检查点列表、冲突告警与确认回退）均已接通，补齐中英文文案和全栈测试；`just ci` 通过。
- 下一步：推进 K-141（Skills / 自定义 subagent / 斜杠命令），或先对齐 K-158 / Q1 / Q8 的设计。

### K-084：插件热插拔（目录监听与崩溃自动重启）（`2f21d66`）

- `kith-plugin-api` 新增 `RestartPolicy`（默认最多连续重启 5 次、1s–30s 指数退避、60s 稳定运行后重置计数）与 `PluginLifecycleEvent` 生命周期事件。
- `kithd::plugins` 拆分为 `plugins.rs`、`plugins/process.rs`、`plugins/watcher.rs`：使用 `notify` 监听 `<KITH_HOME>/plugins/` 并防抖与指纹比对，自动发现新插件、对运行中插件做原子热重载（配置损坏时保留旧实例）、移除目录时卸载；`ActivePluginSnapshot` 携带实例租约，旧实例等待所有持有它的 turn 结束或排空超时后再执行 `deactivate`。
- `ProcessTransport` 独立监控子进程退出，空闲崩溃与 RPC 中途崩溃均触发指数退避自动重启，达到重试上限后转 `Failed` 并发出通知；`SessionManager` 改为在每个 turn 开始前获取最新插件快照，保证运行中 turn 沿用起始快照、下一 turn 切换新版本；`kithd` 退出时调用 `PluginManager::shutdown()` 清理子进程。
- `crates/kithd/tests/process_plugin.rs` 新增目录监听（发现 / 自动重载 / 损坏 manifest 保留旧实例 / 移除卸载）、turn 期间热重载与旧实例排空、RPC 中途与空闲崩溃自动重启、连续崩溃超上限转 `Failed` 及修复后监听恢复 4 组端到端测试；`just ci` 通过。
- 下一步：推进 M4 剩余无阻塞 P1 任务（K-140 检查点撤销或 K-141 Skills / 自定义 subagent），或先讨论 K-158 / Q1 / Q8 设计。

---

## 2026-12-10

### 文档核对与收口

- 补齐 `TASKS.md` 中 K-093 的提交号（`2c65715`），确认全表 159 项统计与各分组一致（done 109 / todo 28 / blocked 13 / canceled 9）。
- 同步 `ROADMAP.md` §0.6（M4 状态更新为 `进行中（12/29）`）与 §7.1/§7.2 对照表，同步 `architecture.md` §20 组件一览。
- 下一步：推送 `main` 至远端；下次从 M4 剩余无阻塞 P1 任务（K-084 / K-140 / K-141）或待定设计对齐继续推进。

### K-145：远程访问：TLS 与设备令牌（`38a7c66`）

- `kithd` 新增 `tls` 模块（基于 `rustls` + `tokio-rustls` + `hyper-util`），支持 `--tls-cert` / `--tls-key` / `--allow-remote` / `--allowed-hosts` 及对应环境变量；`ListenConfig::validate` 对非 loopback 监听强制要求远程开关、TLS 和有效鉴权，否则启动失败；TLS 模式下会话 Cookie 始终附加 `; Secure`。
- `kith-protocol::auth` 与 `kithd::auth` 实现 `kith_dev_` 设备令牌（32 字节随机数、库内仅存 SHA-256 摘要，并纳入 `kith_core::redact` 脱敏规则），新增 `GET/POST /v1/auth/devices` 与 `DELETE /v1/auth/devices/{id}`，同时支持 API Bearer 鉴权和换取会话 Cookie。
- `kith-client`（原生 + WASM）、CLI（`kith auth device create/list/revoke`）与 `kith-ui` 设置页接入设备令牌签发、查看与撤销；`docs/web.md` 补充内置 TLS 与反向代理部署步骤；新增设备令牌与真 TLS 端到端测试；`just ci` 通过。
- 下一步：与 Johnny 确认下一批 M4 P1 任务（K-084 插件热插拔、K-140 检查点撤销或 K-141 Skills / 自定义 subagent）。

### K-079：owner 口令登录（Web 远程）（`a4a6cc6`）

- `kith-store` 新增 `credential_repo`，读写单用户 `credentials` 表（同时支持 `password` 与 K-145 预留的 `device`）。
- `kithd` 接入 `argon2`（Argon2id + 16 字节随机盐）在 `spawn_blocking` 中校验和哈希口令，新增 `GET /v1/auth/methods`、`PUT /v1/auth/password`、`DELETE /v1/auth/password`，`POST /v1/auth/session` 同时支持 Bearer token 和口令登录并按客户端 IP 实施失败限速（超限返回 `429` + `Retry-After` + `rate_limited` 错误码）。
- Web 登录页（`crates/kith-web/www/index.html`）按 `/v1/auth/methods` 展示口令与访问令牌切换，并展示限速提示；CLI 新增 `kith auth set-password [--password-stdin]` / `clear-password`，补齐单元测试与集成测试；`just ci` 通过。
- 下一步：继续推进 K-145（远程访问：TLS 与设备令牌）。

### K-139：手动压缩与会话分叉（`9bcccb3`）

- `kith-core` 新增 `compaction::compact_at` 和 `Agent::compact_now`，手动触发 microcompact、`PreCompact` hooks 与摘要落盘并广播 `Compaction` 事件；`kith-store` 新增 `Store::fork_session`，可从当前叶节点或任意 `entry_id` 克隆分支生成独立会话。
- `kithd` 新增 `POST /v1/sessions/{id}/compact` 与 `POST /v1/sessions/{id}/fork`，并在 `SessionSnapshot` 中返回当前分支的 `entries` 摘要；`kith-client`（原生 `HttpSseTransport` 与浏览器 `FetchSse`）接入 `ClientCommand::Compact` / `Fork` 及对应方法。
- `kith chat` 新增 `/compact`、`/entries`、`/fork [entry_id]` 命令；`kith-ui`（桌面与 Web 共用）在会话操作页提供手动压缩、当前分叉和按历史节点分叉入口，补齐中英文文案与集成测试；`just ci` 通过。
- 下一步：与 Johnny 确认下一批 M4 P1 任务（K-079/K-145 远程访问、K-084 插件热插拔、K-140 检查点撤销或 K-141 Skills / 自定义 subagent）。

### K-144：日志、诊断与稳定错误码（`ec5aee0`）

- `kith-protocol` 新增 `error::{ErrorCode, ErrorPayload, ErrorEnvelope}`，`kithd` 路由返回带稳定错误码与 `params` 的错误响应（含 `invalid_locale` 参数）；`kith-client` 解析为结构化 `ClientError::Api`，`kith-i18n::localize_error`、CLI 与桌面/Web 界面均按当前语言渲染错误。
- `kithd` 新增 `logging` 模块，支持 `KITHD_LOG` / `RUST_LOG` 级别过滤、`<KITH_HOME>/logs/kithd.log` 按大小滚动与旧备份清理（默认 10 MiB / 保留 5 份），并与 `RedactingMakeWriter` 联动脱敏。
- CLI 新增 `kith doctor [--json]`，依次检查 kithd、端口、token（含 0600 权限与鉴权）、provider API key 与 SQLite 数据库；测试覆盖日志滚动、错误码本地化和 `doctor` 在线/离线诊断；`just ci` 通过。
- 下一步：推进 K-139（手动压缩与会话分叉）。

### K-143：工具输出与日志的密钥脱敏（`638ba50`）

- 新增 `kith_core::redact`（`redact_secrets`、`redact_event`、`RedactingWriter`），对 PEM 私钥块、常见服务商 API key / token、JWT、`Authorization` / `Bearer` 凭据和敏感键值赋值打码，保留占位符与普通代码。
- `Agent` 在工具结果、`ItemCompleted::ToolCall` 摘要、`Error` 事件和 `tool_calls.output_summary` 统一脱敏；`kithd` 的 `EventHub::emit` 复检事件，并通过 `RedactingMakeWriter` 对 `tracing` 日志脱敏。
- `kith-tools` 识别 `.env`（排除 `.env.example` 等模板）、私钥文件与常见凭据文件，读取时风险升为 R2（要求审批）并在摘要中提示可能包含密钥。
- 测试覆盖脱敏规则、Agent 工具结果与审计摘要、日志脱敏和敏感文件读取风险；`just ci` 通过。
- 下一步：推进 K-079（owner 口令登录）、K-139（手动压缩与分叉）或 K-144（日志、诊断与稳定错误码）。

### K-146：Anthropic prompt caching（`d3cdef7`）

- `anthropic/request.rs` 为工具定义末尾、系统提示词、独立记忆块以及消息历史末尾的可缓存内容块设置 `cache_control: { "type": "ephemeral" }`（每次请求最多 4 个断点），跳过 `thinking` / `redacted_thinking` 块。
- `Usage` 与 `usage_records` 新增 `cache_write_tokens` 字段，`anthropic/stream.rs` 同时记录 `cache_read_input_tokens` 与 `cache_creation_input_tokens`；`TokenPricing` 为 Claude 系列按 0.1× 缓存读、1.25× 缓存写计费。
- 新增 `prompt_cache_hit.sse` 回放样本与请求断点测试，验证 4 断点上限、记忆分块、跳过 thinking 块及缓存命中用量；`just ci` 通过。
- 下一步：推进 K-143（工具输出与日志的密钥脱敏）。

### K-142：`web_fetch` 的 SSRF 防护（`9885168`）

- `WebFetchTool` 新增 `WebFetchPolicy`：在 `assess` 与 `call` 阶段拒绝回环、RFC 1918 私网、CGNAT（含 `100.100.100.200`）、链路本地（含 `169.254.169.254`）、保留段、IPv6 ULA / 链路本地 / IPv4 映射与 NAT64 / 6to4 嵌址，以及 `localhost` / `*.local` / `*.internal` / `metadata.goog` 等受限主机名。
- 禁用自动跳转并改为逐跳校验重定向（最多 5 跳），每跳先解析 DNS、校验全部解析 IP，并通过 `resolve_to_addrs` 固定连接地址，防止 DNS 重绑定。
- 在 `OwnerConfig` 新增 `[web_fetch] allowed_domains`（支持精确域名和 `*.domain` 子域通配），`kithd` 创建会话时下发到 `WebFetchTool`。
- 测试覆盖受限 IP/IPv6、主机名、DNS 解析拦截、重定向拦截、域名白名单及原有抓取与取消逻辑；`just ci` 通过。
- 下一步：推进 K-143（工具输出与日志的密钥脱敏）或 K-146（Anthropic prompt caching）。

### K-119：提问的桌面和 Web 界面（`91c4c40`）

- `kith-client` 的 `FetchSse` 补齐 `answer_question` 和 `interrupt`；`kith-ui` 的 `Transcript` 维护 `pending_questions`，接入 `SessionSnapshot` 恢复和 `UserQuestionAsked` / `UserQuestionAnswered` 事件。
- 新增共享弹窗 `QuestionForm`（桌面和 Web 共用），支持预设选项点击提交、自由文本输入（含空值校验和回车提交）以及取消（调用会话中断）；存在待处理审批时先显示审批，避免弹窗叠层。
- 补齐 `en` 和 `zh-CN` 的 `question-*` 界面文案；单测与 GPUI 界面测试覆盖快照恢复、选项与自由文本提交、失败重试、取消、审批优先和切会话关闭；`just ci` 通过。
- 下一步：推进 M4 其余 P1 任务（如 K-079 owner 口令登录、K-142 `web_fetch` SSRF 防护或 K-143 密钥脱敏）。

### K-137：Windows shell 与跨平台 CI 完成（`796140b`、`731c579`–`d222bc4`）

- `.github/workflows/ci.yml` 增加 `macos-latest` 和 `windows-latest` 矩阵，并修复 Windows 上的路径、服务测试、shell 样本和 CRLF 换行问题（`14abcf9`–`d222bc4`）。
- GitHub Actions 在 Ubuntu、macOS 和 Windows 三个平台上全部通过 `just ci`（运行 `48530339661`），K-137 标记为 `done`。
- 下一步：进入 M4，先实现 K-119（桌面和 Web 端的 `ask_user` 提问界面）。

### K-137：Windows shell 选择（部分）

- bash 工具在 Windows 上改用 `powershell.exe -NoProfile -NonInteractive -Command`，Unix 保持 `sh -c`；单测覆盖选择逻辑。
- 任务保持 `todo`：Windows CI 矩阵和实际验证需要 Johnny 在本机推送 `.github/workflows/ci.yml` 变更。
- 下一步：Windows CI 验证或 K-061/K-070。

### K-093：待审记忆界面

- 新增 `GET /v1/memory/pending` 和 `PATCH /v1/memory/{id}`，按当前会话取全局 / 项目两层待审记忆，可改内容、确认或拒绝。
- 桌面和 Web 的活动抽屉列出两层待审项；确认后变 active，拒绝后归档，编辑内容后仍待确认。
- 测试覆盖两层过滤、编辑、确认、拒绝和 owner 鉴权；`just ci` 通过。
- 下一步：K-137 Windows bash。

### K-135：会话标题、重命名、归档与删除（`69a88c2`）

- 首条消息后自动生成标题：配置 `model.title_model` 时调用便宜模型，否则取首句；标题事件通过 SSE 更新侧栏。
- 新增 `PATCH/DELETE /v1/sessions/{id}`，支持重命名、归档 / 取消归档和删除；删除级联消息，运行中的会话需先中断。
- 桌面工具栏增加会话操作页（重命名、归档、两次确认删除），侧栏仍只列出未归档会话；CLI 增加 `kith session list/rename/archive/unarchive/delete`。
- 测试覆盖标题回落、路由、归档过滤、删除和 CLI 编译；`just ci` 通过。
- 下一步：K-093 待审记忆界面。

### K-136：用量与费用

- 模型响应后把 `Usage` 写入 `usage_records`，含按模型价格计算的 `cost`；子 agent 记到父会话。
- 价格表按模型匹配 DeepSeek、Claude 和 GPT-4o，owner 限额里的单价可覆盖；预算仍用同一份累计值。
- 快照、`GET /v1/usage`、`kith usage [--session] [--project]` 和设置页可查看会话 / 项目 / 总体 token 与费用。
- 测试覆盖聚合、费用、快照和用量接口；`just ci` 通过。
- 下一步：K-135 会话标题与归档。

### K-138：Auto 模式降级（`5c3dd64`）

- kithd 把创建会话或切换模式时的 Auto 请求降级为 Manual；核心 `AutoApprover` 保留给 K-088。
- 桌面设置页不再列出 Auto；已有 Auto 会话显示「自动（尚未启用，按手动处理）」。CLI `--mode auto` 打印降级提示，`/mode auto` 不再接受。
- 测试覆盖创建与切换降级、子会话收紧和 CLI 模式解析；`just ci` 通过。
- 下一步：K-135 会话标题与归档。

### K-134：provider 与 API key 配置（`ef01e7c`）

- 新增 `GET/PUT /v1/providers` 与 `POST /v1/providers/test`；设置页可选择 deepseek / anthropic / openai、填写模型和 API key，并测试连接。
- API key 存在 `<KITH_HOME>/api_keys.toml`（0600）或环境变量，`providers.toml` 只保存非密钥配置；`SaveProviderRequest` 的 Debug 隐藏密钥。
- 缺 key 时 kithd 以 unconfigured 状态启动，设置页仍可使用；会话报错会提示在设置里配置。测试覆盖密钥文件、权限、provider 列表和鉴权。
- `just ci` 通过。
- 下一步：K-135 会话标题与归档。

### K-133：文件工具路径边界（`99c1c22`）

- 新增项目根和规范化路径判断：项目根外读写为 R2，`.git`、`~/.ssh`、`~/.kith` 和 shell rc 写入为 R3。
- read / glob / grep 的 `assess` 也使用路径风险；write / edit 和读取路径会解析符号链接，避免父目录逃逸。
- 工具级测试覆盖 `../`、符号链接和受保护路径；kithd 集成测试确认 Git 子目录属于项目根，而项目外读取会发起审批。
- `just ci` 通过。
- 下一步：K-134 provider 与 API key 配置。

### K-132：权限规则持久化（`51d9664`）

- 新增 `permission_rules` 仓库和 `GET/DELETE /v1/rules`；创建和恢复会话时加载 global、project、session 三层规则。
- 「总是允许」按客户端选择的作用域写入；桌面审批弹窗增加三层选择，CLI 支持 `p` / `project` 和 `g` / `global`，默认仍是本会话。
- 设置页列出已存规则并可删除。集成测试覆盖项目规则重启后自动放行、删除后重新询问，以及规则接口的 owner 鉴权。
- `just ci` 通过。
- 下一步：K-133 文件工具路径边界。

### K-131：清理与回归（`63a5221`）

- `crates/` 中不再有旧身份类型；确认消息角色 `Role`、DeepSeek `user_id` 字段和 Windows 任务计划 XML 的 `<Principal>` 不属于旧模型。
- 更新 architecture、data-model 和 ROADMAP 里过期的现状说明、模块对照与执行顺序；M3.5 全部任务完成。
- `just ci` 通过。
- 下一步：M3 收口的 K-132 权限规则持久化。

### K-130：owner 配置读写（`0ec0e4b`）

- 新增 `PUT /v1/config`，校验语言后原子写回 `<KITH_HOME>/config.toml`（Unix 权限 0600；Windows 先替换目标文件）。
- 设置页读取 owner 配置并保存默认模型和权限模式；切换语言写回 owner 配置。创建会话不再使用 `desktop.json` 的第二套默认值。
- 测试覆盖 PUT 鉴权、无效语言、文件内容、配置热读取，以及新会话继承更新后的权限模式；桌面、WASM 和 `just ci` 通过。
- 下一步：K-131 回归。

### K-129：语言偏好与文案清理（`0ec0e4b`）

- 删除 `templates.ftl`、旧 profile / 管理员受限文案和不再使用的界面键。
- 内容语言按「请求 > owner 配置 > en」解析并写入会话配置快照；恢复会话后继续使用快照里的语言。
- CLI 和桌面在未显式指定语言时读取 owner 配置；桌面再回退到浏览器或环境语言。新增配置读取接口供客户端取当前 owner 设置。
- 测试覆盖语言优先级、请求覆盖 owner、配置接口鉴权与热读取；`just ci` 通过。新增只读的配置读取接口，供客户端在启动时取 owner 语言。
- 下一步：K-130 的设置写回和设置页。

### K-126：项目界面（`5184cb0`）

- 桌面和 Web 侧栏按项目列会话；各项目可直接新建会话，顶部新建按钮沿用当前会话所属项目。
- 设置页改用 owner 默认值，记忆抽屉显示项目和全局两层说明；移除仅供旧 profile 原型使用的测试数据。待审记忆确认界面仍由 K-093 实现。
- GPUI 测试覆盖新建会话时的项目选择；中英文键检查和 `just ci` 通过。
- 下一步：K-129 文案和 locale 清理。

### K-125：CLI 项目选择（`2867782`）

- `kith project list` 显示已登记项目的 ID 和根目录；`kith run`、`kith chat` 的 `--project` 使用该 ID 在项目根目录创建会话。
- `--project` 不能与 `--cwd` 或 `--session` 同用；未知项目返回错误。客户端的原生和浏览器传输均支持读取项目列表。
- 真实 CLI 进程测试覆盖项目列表、新建 run / chat 会话、无效项目、参数冲突及目录归属改变；服务端在事务内核对预期项目，归属不符时不创建项目或会话。`just ci` 通过。
- 下一步：K-126 的项目 UI。

### K-128：项目登记与列表（`360ecc2`）

- 新增需 owner 凭据的 `GET /v1/projects`，按最近使用时间返回项目。
- HTTP 集成测试覆盖 Git 子目录、linked worktree、非 Git 目录、项目最近使用时间和会话过滤；未授权请求被拒绝。`just ci` 通过。
- 下一步：K-125 的 CLI 项目选择。

### 联合完成单用户切换（K-121–K-124、K-127、K-159；`225346b`）

- 移除旧身份、profile 和三层记忆协议及仓库；会话、审计和记忆使用项目与 owner 配置。
- 初始 schema 改为单用户表；Johnny 确认开发阶段无需旧库迁移或兼容处理。
- 服务端按 Git 根或工作目录登记项目，worktree 归主仓库；创建会话时读取配置并保存快照，重启恢复仍使用该会话的设置。
- 全局 / 项目记忆支持待审、自动采纳、项目优先检索及 Markdown 手改同步；认证保留 token、Cookie、Host 和 Origin 检查。
- CLI 读写与审批端到端、SSE 重连、安全、记忆及会话恢复测试通过；`just ci` 和 WASM 客户端测试编译通过。协议版本升至 2。
- 下一步：完成 K-125、K-126、K-128–K-131 的剩余部分。

### 确认单用户配置、记忆和项目规则

- Johnny 确认 `config.toml` 是 owner 配置的事实来源，新会话读取最新配置。
- agent 提议的全局和项目记忆默认待审；开启 `memory.auto_adopt` 后两层可直接生效。
- 项目按 Git 根登记，非 Git 目录按工作目录登记，worktree 归主仓库；两层记忆的 `MEMORY.md` 镜像放在 `KITH_HOME` 下。

### K-122：准备项目协议类型（进行中）

- 新增 `ProjectId`、`Project` 和 `OwnerConfig`，新项目与会话仓库、目录接口使用统一的项目类型；owner 配置尚未接入，旧身份协议仍由运行时调用。
- 删除旧的定时任务协议、授权动作、审计事件常量、仓库方法以及内置 scheduler 映射；定时任务将由 K-086 的可选插件提供。旧数据库的表要到 K-159 切换时删除。
- 删除仅由旧模型测试使用的 personal → household 升级、用户创建与列表、角色修改、用户停用和 profile 锁定接口，以及相关授权与审计事件。旧身份测试暂用 SQL 创建测试数据，旧数据库触发器待 K-159 切换。
- 删除未接入运行时的 Profile / User / Workspace 语言解析、用户语言修改接口和旧插件启用计算。语言归一化与翻译保留；owner 语言优先级由 K-129 实现。

### K-121：准备单用户仓库层（进行中）

- 新增全局记忆、项目记忆和会话目录路径及目录创建方法，验证 ID 路径边界和目录权限。旧目录方法暂留给现有调用方。
- 新增针对草案 schema 的项目仓库，支持按 ID 和根路径查找、按最近使用排序和更新使用时间；新增会话元数据仓库，支持创建、读取和列出顶层会话，可按项目过滤，子会话必须与父会话属于同一项目。旧运行时尚未接入。
- 移除管理事件 `audit_log` 的写入和查询接口，以及未被运行时调用的多用户目录隔离规则；工具调用仍写 `tool_calls`，旧表随 K-159 切换迁移删除。
- 新增单用户工具调用记录仓库，验证项目归属、完成一次、中断恢复、输出截断和会话删除后保留记录；旧运行时尚未接入。
- 新增全局 / 项目记忆仓库，覆盖作用域约束、待审确认、归档、镜像列表和项目优先检索；记忆插件接入与 `auto_adopt` 策略仍由 K-127 完成。
- 新增按项目记录与汇总用量的仓库，移除旧的按用户统计接口；现有运行时尚未写入用量，K-136 负责接入与费用统计。
- 移除未被运行时使用的 profile 列表、配置修改和磁盘导入导出接口；服务仍依赖 profile 读取，待后续改造。
- 目录、项目、会话、记忆、工具调用和用量仓库的测试通过。使用草案 schema 验证会话历史、事件、队列在数据库重开后可恢复；`just ci` 通过。

### K-120：单用户 schema 草案（`adb68ae`）

- 新增暂存的单用户 schema 和独立测试，覆盖作用域、外键、记忆 FTS 同步及工具调用记录约束。
- Johnny 确认 K-120 只交付 schema 草案和测试；最初安排为 K-121–K-124 完成后由 K-159 切换；随后 Johnny 改为五项任务联合提交，见上文。切换时检查记忆插件等仍使用旧表的调用方。
- 工作模式及项目插件开关的表结构只是预留，K-158 的行为设计仍待讨论；旧开发库不会自动迁移。
- 提交前 `just ci` 通过，包括 `oxfmt` 格式检查。

---

## 2026-12-09

### 补齐产品目标、架构、实施计划和进度跟踪（只改文档）

- **要求（Johnny，2026-12-09）**：方向已定，不再改变。把四件事做完整、不要遗漏：架构、产品目标、实施计划、进度跟踪。
- **产品目标**：ROADMAP 新增 §0，写定位（编程为核心，办公通过工作模式和可开关的插件兼顾）、单一用户、三个入口（桌面、Web 远程访问自己的 kithd、CLI）、目标用户与用例、非目标（多用户、profile、家庭、团队、ACP、Node / Python 等）、各里程碑成功的样子。
- **架构**：architecture 标题去掉「v0.1 草案」，开头说明怎么区分现状和目标；新增 §9.6 MCP、§9.7 Skills、§11.4 配置（`config.toml` 与 `providers.toml`）、§19 安全边界、§20 组件一览（现状、目标、任务）。修正过期说法：压缩未知窗口 200k → 64k（K-027）；bash 评估「字符串黑名单占位」→ 已用 tree-sitter（K-063）；沙箱「列入 M3」→ M5；自定义 agent「按 profile/workspace 加载」→ `KITH_HOME` 和项目目录；`ToolContext` 的 `principal`；CLI `--in-process` 并不存在；拓扑图里定时任务插件画成进程内 → 进程插件；§9.3 定时任务「先走内置」→ 不能内置；§11.3 目标表补 `default_work_mode`、`archived_at` 和按项目的插件开关；§18.5 模板文案标注随 K-129 删除；kith-client 两种传输已实现。
- **data-model**：§7 里「内置编码工具始终可用，不再靠插件开关隐藏」补一句，说明工作模式是上下文层面的过滤，与按 profile 开关插件不同。
- **实施计划**：ROADMAP 新增 §7：7.1 组件 → 任务对照（24 个组件，全部有任务）、7.2 代码模块 → 文档与任务反向检查（`crates/` 下全部模块，旧模型模块都排在 M3.5）、7.3 里程碑顺序（M3.5 → M3 收口 → M4 → M5）。TASKS 开头新增「任务统计与执行顺序」。K-086 验收标准里「用已有的 scheduled_tasks 表」改为由插件自己的迁移或插件 KV 提供（该表已从目标模型删除）。
- **进度跟踪**：PROGRESS 顶部改为「当前状态」，写清在哪里、下一步、此前已拍板。AGENTS.md §5 增加规则：工作落地时在同一提交里同步 TASKS（状态、提交号、统计）、PROGRESS（当前状态和日志）、architecture / data-model（设计变化和现状标注）、ROADMAP（里程碑和 §7 对照表）。
- **没有新增任务，没有改代码。**
- 下一步：K-120（M3.5 单用户化重构）。

### 全貌评审与方向调整（只改文档；标题里当时的「纯编码」说法已由下面的「补充」澄清为「编程为核心，办公通过可开关的插件兼顾」）

- **评审**：把 TASKS、ROADMAP 与代码逐项对照，找出计划漏掉的东西和文档里过期的说法。主要发现：25 个已完成任务的备注还写着「本提交」、AGENTS.md 的 crate 表和 ROADMAP §3 过期、几处计划与代码不一致。当时找出的缺口大多是为多用户和家庭场景准备的。
- **决定（Johnny，2026-12-09）**：Kith 转为**纯编码 agent**，单用户。不做多用户、多 profile，不做家庭助手、办公和小企业；删除 Workspace → User → Profile 整套数据模型，只留 owner、项目、会话；记忆改为全局 / 项目两层；插件机制保留，办公类插件暂缓；Web 客户端保留，用于远程访问自己的 kithd，鉴权改为单 owner。原因和被取代的旧决定见 ROADMAP §2.0。
- **文档改动**：重写 README、AGENTS.md 的项目简介和 crate 表、architecture §1 / §11–§13（其余章节逐处标注或修正）、data-model（整篇按目标模型重写，并列出现有代码里要删的部分）、web.md、ROADMAP（§2.0 记录转向，§3、§4、§5 更新）、TASKS。
- **TASKS**：取消 9 个多用户 / household / Team 任务（K-080–K-083、K-100–K-104，新增 `canceled` 状态）；暂缓 4 个办公类插件任务（K-085、K-086、K-094、K-095）；已完成但代码将被移除的任务加了备注；填上 25 个「本提交」的提交号；新增 K-120–K-157 共 38 个任务：M3.5 的 12 个移除任务、M3 收口的 7 个（P0 三个）、M4 的 8 个、暂缓的 11 个 P2；K-093 改为两层记忆确认界面并移入 M3，K-079 和 K-084 收窄范围。各里程碑任务数：M3 36、M3.5 12、M4 24、M5 9、暂缓 17、已取消 9。
- **没有改代码**。旧模型仍在代码里，移除工作由 M3.5 负责；在那之前，architecture §11–§13 和 data-model 描述的是目标，不是现状。
- **待 Johnny 确认**（建议已写在 ROADMAP §5.1）：记忆确认策略、`config.toml` 为准、项目登记规则、`MEMORY.md` 放哪里、权限规则默认作用域、Windows shell 选哪个、MCP 与 Auto 分类器是否提前、沙箱是否提前、P2 暂缓清单、Q13 许可证。
- 下一步：K-120。

### 补充：办公通过可开关的插件兼顾，工作模式（只改文档）

- **澄清（Johnny，2026-12-09）**：Kith 不是「纯编码」。**编程为核心，办公通过可开关的插件兼顾**。办公能力（文档、浏览器和桌面控制、定时任务）仍在计划内，要做，但不是核心；它们不能做成内置插件，要能开启和关闭，关闭的插件不向 LLM 上下文加入工具、提示词或 skills，目的是减轻上下文压力。多用户、profile、household、team 仍然去掉。
- **工作模式**：两个**工作模式**，编码模式（默认）和办公模式。**模式是共享能力之上的过滤器，不是两套独立的栈**：共享核心（基础工具、MCP server、skills、会话历史和记忆）两种模式都用；编码模式再打开编辑类工具和 diff 相关能力，办公模式再打开办公插件和对应的提示词段。MCP server 和 skills 有自己的开关（全局或按项目），模式可以给默认值但不绑定它们。用户可在模式之上单独开关插件。模式按会话选择，项目可设默认；会话内切换模式保留会话历史和共享状态，只改变之后发送的工具 schema 和提示词段。代码命名 `WorkMode`，与权限模式 `PermissionMode` 区分（CLI 的 `--mode` 已是权限模式，工作模式用 `--work-mode`）。**设计待详细讨论后再动手。**见 ROADMAP §2.0、architecture §9.5、data-model §6.1。
- **文档改动**：README、AGENTS.md、architecture、data-model、web.md、ROADMAP 里「纯编码 agent」的说法改成「以编程为核心，办公通过可开关的插件兼顾」；architecture 新增 §9.5，data-model 新增 §6.1；目标表结构给 `sessions` 加 `work_mode`、给 `projects` 加 `default_work_mode`。
- **TASKS**：K-085、K-086（文档、定时任务插件）和 K-094、K-095（浏览器、桌面控制插件）由 `blocked` 改回 `todo`，移入 M4，依赖新增的 K-158，备注写明「可选、非内置」。新增 **K-158 插件开关与工作模式（编码模式 / 办公模式）**（M4，P1）。已取消的 9 个任务（K-080–K-083、K-100–K-104）都是多用户、household、team 相关，没有办公功能，不恢复。
- **任务数**：M3 36、M3.5 12、M4 29、M5 9、暂缓 13、已取消 9，共 158 个。
- 下一步：K-120（M3.5 单用户化重构）。工作模式的详细设计要在 K-158 动手前和 Johnny 对齐。

### K-077：Cookie 鉴权与 CORS（`2a3eeb4`）

- 浏览器以本机 Bearer token 换取独立随机会话，Cookie 带 `HttpOnly; SameSite=Strict`，HTTPS 下附带 `Secure`。会话有效期 12 小时，服务重启后失效；设置页支持退出，退出或过期会关闭对应 SSE 连接。CLI 和桌面端继续使用 Bearer token。
- `KITHD_CORS_ORIGINS` 接受显式来源白名单，默认不授权跨域；Cookie 请求另校验来源，拒绝未授权的回环端口和缺少 Origin 的修改请求。
- 测试覆盖会话创建、过期、退出、SSE 撤销、HTTPS Cookie、CORS 预检和来源限制。无头 Chrome 使用隔离数据目录与本地模拟模型验证登录、刷新恢复、聊天和退出。`just ci` 和浏览器客户端测试通过。
- 下一步：K-079（口令登录）；K-078 的 Service Worker 方案仍待确认。

### K-076：Web 入口与静态托管（`06b70ee`）

- 确认沿用 Rust stable、单线程和 `wasm-bindgen-cli`。`just web-build` 生成 release 资源，`kithd` 从 `--web-dir`、`KITH_WEB_DIR` 或 `<KITH_HOME>/web` 同源提供页面和 WASM；API 继续使用 Bearer token 鉴权。
- 浏览器入口连接共享 `kith-ui` 和 `FetchSse`，补充会话、消息、模式与审批接口。令牌只保留在当前页面内存；界面偏好保存在浏览器本地。
- 静态资源测试覆盖 MIME、路径、Host、Origin 和 API 鉴权。无头 Chrome 使用独立数据目录和本地模拟模型验证错误令牌、对话与刷新恢复；release WASM 约 29 MiB。`just ci` 和浏览器客户端测试通过。
- 发现共享界面尚不支持 `ask_user` 提问，记录为 K-119。无障碍和系统输入法验证仍分别在 K-117、K-118。
- 下一步：K-077（Cookie 鉴权与 CORS）。

### K-074：GPUI WASM 浏览器 spike

- 新增 `kith-web` 浏览器入口，复用 `kith-ui` 的 K-051 spike；`just web-spike-build` 生成浏览器绑定。
- 无头 Chrome 中验证了聊天列表、Markdown、流式文本、中文文本提交和滚动。无障碍树未暴露聊天内容；系统输入法组字与候选框尚未实测。测量条件和结果见 `docs/research/gpui-web-spike.md`。
- 新增 K-117（Web 无障碍）和 K-118（中文输入法真机验证）；真实 kithd 联调留到 K-076。`just ci` 和浏览器入口的 WASM clippy 检查通过。
- 下一步：K-076（Web 入口与静态托管）。

### K-075：WASM 传输

- 新增 `FetchSse`，使用浏览器 fetch 发送命令、读取 SSE 字节流，支持 Bearer token 和 `Last-Event-ID`，释放订阅时取消请求。WASM 事件流使用 `LocalBoxStream`，原生接口继续使用 `BoxStream`。
- 新增命令路由与请求体测试，复用已有 SSE 分片和重同步测试。无头 Chrome 测试以模拟 fetch 响应验证请求头、逐字节分片、重同步、HTTP 错误和取消订阅。
- `just check-wasm` 和 WASM clippy 通过；`just ci` 的非 Rust 格式检查因未安装 `oxfmt` 而跳过，其余检查通过。真实 `kithd` 的浏览器联调留到 K-076。
- 下一步：K-074（GPUI WASM 浏览器 spike）。

### K-116：清理未使用的桌面文案

- 删除 en 和 zh-CN `main.ftl` 里 18 个 `kith-ui` 已不再引用的 key（`sidebar-today/earlier/workspace-*`、`chat-mock-reply`、`tool-status-waiting/denied`、`approval-allow(ed)/denied/scope-{profile,user,workspace}`、`drawer-tools-running/finished`、`drawer-approvals-pending/history`、`memory-pending-tag`）。全仓库搜索确认 CLI 和 kithd 也没用到。
- 决定：直接删，不为 `K-093` 预留；以后做到时按当时的界面重新加 key。
- `crates/kith-ui/tests/i18n_keys.rs` 新增反向检查：`en/main.ftl` 桌面段（`## Desktop` 标题到下一个 `## ` 标题）里的每个 key 都必须被 `kith-ui` 用到，避免再积累无用文案。
- 下一步：确认 `K-070`（UDS / named pipe 本机监听）是否做；否则进入 M4。

### K-113：桌面文案查找缓存

- 新增 `kith-ui/src/copy_cache.rs`：`CopyCache` 按 message id 缓存翻译结果，配一个全局代号（`AtomicU64`）。`set_ui_locale` 写入新语言后递增代号，各线程的缓存下次查找时发现代号变了就整体清空。
- `i18n::t` 改为先查线程局部缓存，命中时只克隆 `SharedString`（`Arc<str>`），不再每帧锁 `UI_LOCALE`、也不再走 Fluent 格式化；未命中才查 Fluent，缺键同样缓存为 key 本身。
- 先读代号再读语言，并发切换语言时最多让刚写入的条目被当作过期，不会把新语言的结果藏在旧代号下。
- `CopyCache` 不依赖 GPUI，单测在 `cargo test --workspace` 下运行。
- 下一步：`K-116`（清理未使用的桌面文案，删前确认哪些留给 `K-093`）；或确认 `K-070` 后实现；之后进入 M4。

### K-112：桌面文案缺键检查改为扫源码

- 新增集成测试 `crates/kith-ui/tests/i18n_keys.rs`，从 `kith-ui/src/*.rs` 收集 key（跳过末尾的测试模块），替代手写的 `DESKTOP_KEYS` 清单：
    - `t("…")` 和 `i18n::t("…")` 的字面量参数，必须是 Fluent message id 的形状；
    - 其余 key 形字面量，只要首段命名空间出现在 Fluent 资源里（`mode-*`、`approval-risk-*`、`profile-*` 等），也算 key，覆盖 `mode_key`、`label_key` 这类先返回 key 再传给 `t()` 的写法；GPUI 元素 id（`Button::new("…")`、`.id("…")`）除外；
    - 用 `message_ids` 精确核对 en 和 zh-CN，不再经过回退链（旧测试里 zh-CN 缺键会回退到 en 而漏报）；
    - 禁止 `t(format!(..))`，保证 key 在源码里可见。
- 旧测试在 `gpui` feature 后面，`just test` 实际不跑；新测试不依赖 GPUI，`cargo test --workspace` 即覆盖。
- 发现 18 个桌面 key 在代码里已无引用，记为 `K-116`。
- 下一步：`K-113`（桌面文案查找缓存）。

### 决策记录：`K-061` 交互式终端选型与排期

- 确认 `K-061` 采用完整交互式 PTY 方案（`kithd` 侧 `portable-pty` + WebSocket，`kith-ui` 侧 `libghostty-vt` 做 VT 仿真并用 GPUI 渲染网格），与 Agent 的 `bash` 工具分离（`bash` 另补实时输出流）。
- `K-061` 没有下游任务依赖，不阻塞 M3 收口，排期往后放；已同步记入 `ROADMAP.md` 与 `TASKS.md`。
- 下一步：推送当前提交验证 CI，随后可收掉 `K-112` / `K-113` 或启动 M4。

### K-071：用户级服务托管与桌面端自动拉起 `kithd`

- 在 `kithd` 支持 `--home` 和 `--listen` 命令行参数及 Windows `USERPROFILE` 回退，便于三端用户级服务管理器直接启动 `kithd` 而不依赖 shell 包装脚本；同步在 `kith` 与 `kith-ui` 补上 `USERPROFILE` 回退。
- 在 `kith` 新增 `service` 模块与 `kith daemon install` / `uninstall` 子命令（补齐 `en` / `zh-CN` 文案）：
    - macOS：生成并注册 `~/Library/LaunchAgents/io.kith.kithd.plist`（`launchctl bootstrap` / `kickstart` / `bootout`）。
    - Linux：生成并启用 `~/.config/systemd/user/kithd.service`（`systemctl --user daemon-reload` / `enable --now` / `disable --now`）。
    - Windows：生成 `<home>/kithd-task.xml`（`LogonTrigger`、`LeastPrivilege`、`ExecutionTimeLimit=PT0S`）并通过 `schtasks` 注册与卸载用户级登录任务。
- 在 `kith-desktop` 新增纯标准库 `bootstrap` 模块并在打开 GPUI 窗口前执行：仅对本机回环地址探测 `/healthz`，未运行时优先尝试触发已安装的用户级服务，否则直接拉起同目录或 `PATH` 中的 `kithd` 并等待就绪（支持 `KITH_NO_AUTOSTART=1` 关闭，Windows 下带 `CREATE_NO_WINDOW` 避免弹黑窗）。
- 单元测试覆盖三平台服务定义渲染与转义、`kithd` 参数解析、回环地址判定、`/healthz` 探测以及真实 `kithd` 二进制自动拉起。
- 下一步：可继续收掉 `K-112`、`K-113`，或确认 `K-061`、`K-070` 范围。

### K-068：Process runtime 初版与 `kith plugin *`

- 在 `kith-plugin-api` 新增 `rpc` 模块，定义 stdio 按行 JSON-RPC 2.0 线格式（`initialize`、`tools.list`、`tools.call`、`hook.<event>`、`shutdown`），并约束非只读插件工具不能自报 `Risk::ReadOnly`；同时为 `PluginState` 补充序列化支持。
- 在 `kith-store::layout::DataLayout` 补充 `plugins_dir()`（`<home>/plugins`）。
- 在 `kithd` 新增 `plugins` 模块：实现 `ProcessPlugin`（管理子进程生命周期、`ProcessTool` 按 `<plugin_id>.<tool>` 命名空间暴露并支持取消与崩溃隔离、`ProcessHook` 按订阅事件转发）和 `PluginManager`（实现 `PluginHost`，支持目录扫描发现 `<home>/plugins/<id>/plugin.toml`、内置 `builtin.memory` 注册、原子切换活跃工具/hook 快照及失败保旧的重载）。
- 在 `kithd::routes` 新增 `/v1/plugins` 及 `/v1/plugins/{id}/{enable,disable,reload}`（变更接口校验 `Action::ManageWorkspace`），在 `kith-client` 补充对应 HTTP 方法，在 `kith` 实现 `kith plugin list/enable/disable/reload` 并补齐 `en` / `zh-CN` 文案。
- 新增纯 Rust 跨平台子进程集成测试 `crates/kithd/tests/process_plugin.rs` 与 `crates/kith/tests/plugin_cmd.rs`，覆盖目录发现、启用、工具调用、`PreToolUse` 拦截、重载更新与失败回退、禁用及子进程崩溃隔离。
- 下一步：实现 `K-071`（用户级服务托管：macOS launchd / Linux systemd --user / Windows 及桌面端启动自动拉起 `kithd`）。

### K-069：`kith chat` 交互式命令行

- 抽取 `kith::run::drive_turn` 共用单轮事件循环，新增 `UserQuestionAsked`（`ask_user`）终端交互提示（支持编号选选项或自由文本回答），并让审批和提问等待期间均可被中断。
- 新增 `kith::chat`（`execute_chat` / `execute_chat_with_interrupt`）并在 `kith` CLI 接入 `kith chat` 子命令（支持 `--session`/`--profile`/`--model`/`--cwd`/`--mode`）：新建或恢复会话、多轮流式回复、`Ctrl+C` 中断当前回复后继续留在会话、空闲时 `Ctrl+C` 或 EOF 退出，以及 `/mode`、`/session`、`/help`、`/exit` 命令。
- 在 `kith-i18n`（`en` 与 `zh-CN`）补齐交互聊天与提问文案，保持中英文键集一致。
- 新增 `crates/kith/tests/chat_cmd.rs` 离线集成测试，覆盖多轮对话、工具审批、`ask_user` 问答、`/mode` 切换、审批中途中断后继续对话以及 `--session` 恢复会话。
- 下一步：继续推进 `K-068`（Process runtime 初版与 `kith plugin *`）或 `K-071`（用户级服务托管）。

### K-073：压缩摘要模型配置与 `PreCompact` 写记忆

- 在 `kith-protocol` 的 `ModelPrefs` 增加可选字段 `compaction_model`（`provider/model` 或裸模型名，未配时沿用会话当前模型）；在 `kith-plugin-api` 的 `HookEvent::PreCompact` 附带待压缩消息列表（已剥离 `Thinking` 块）。
- 在 `kith-core::compaction` 实现 `ProviderSummarizer`（按架构文档 §6 固定六节模板生成滚动摘要，直调 `Provider::stream` 且关闭工具与思考，溢出时按 L8 丢弃最旧消息单元重试）和 `MemoryExtractor` / `ProviderMemoryExtractor`（结构化 JSON 抽取最多 5 条候选记忆，支持溢出重试与代码块剥离）。
- 在 `kith-store::memory_plugin` 新增 `StoreMemoryProvider::remember_with_provenance` 与 `PreCompactMemoryHook`，在压缩前读取已有记忆去重后写入候选记忆（记录 `session_id` 与 `note = "pre_compact"`，默认 `pending_review`，Workspace 层始终需确认），并写穿对应层的 `MEMORY.md`；抽取异常时只记警告，不阻塞压缩。
- 在 `kithd` 的 `SessionManager` 接入 `compaction_model` 解析（解析失败回退到会话模型）、`ProviderSummarizer` 及按 Profile 记忆插件开关挂载的 `PreCompactMemoryHook`。
- 单测与集成测试覆盖配置序列化、摘要与抽取溢出重试、去重与容错，以及 `kithd` 端到端路由到独立 `compaction_model` 与写入待审记忆。
- 下一步：继续推进 `K-069`（`kith chat` 交互式命令行）或 `K-068`（Process runtime 初版与 `kith plugin *`）。

### K-066：`ask_user` 工具

- 在 `kith-protocol` 新增 `QuestionId`、`UserQuestion` 及持久事件 `AgentEvent::UserQuestionAsked` / `UserQuestionAnswered`。
- 在 `kith-tools` 新增 `UserQuestionBroker` trait 与 `AskUserTool`（注册进 `builtin::all()`），`read_only = false` 保证独占提问、`risk = ReadOnly`（R0）避免叠弹权限审批；无交互通道时返回可恢复错误，等待期间响应 `CancellationToken` 中断。
- 在 `kith-core` 的 `Agent` 中挂载 `question_broker` 并包装事件发射，确保提问前后发出对应事件，中断后自动关闭等待。
- 在 `kithd` 实现 `SessionQuestionBroker`、`SessionSnapshot.pending_questions` 与 `POST /v1/sessions/{id}/questions/{qid}` 路由，在 `kith-client` 补充 `answer_question`。
- 单元测试、`Agent` 测试与 `kithd` HTTP 集成测试覆盖提问回答、无 broker 回退与中途中断。
- 下一步：可从 `K-068`、`K-069`、`K-071`、`K-073` 中选择继续推进。

### K-065：`todo` 工具

- 在 `kith-protocol` 新增 `TodoStatus`、`TodoItem` 与持久事件 `AgentEvent::TodoUpdated`。
- 在 `kith-tools` 新增 `TodoStore` 与 `TodoTool`（注册进 `builtin::all()`），支持 `read` / `write`、去重与上限（200 项）校验；`read_only = false` 保证批次内顺序写入，`risk = ReadOnly`（R0）保证 Plan/Manual 模式免审批。
- `kith-core` 的 `SessionState` 持有 `TodoStore`，写入变更后自动发出 `AgentEvent::TodoUpdated`。
- `kith-ui` 在 `Transcript` 中同步实时事件并支持从快照恢复，在右侧活动面板顶部展示任务清单及中英文状态文案。
- 单元测试与 `Agent` 集成测试覆盖读写校验、Plan 模式运行、事件广播与快照恢复。
- 下一步：实现 `K-066`（`ask_user` 工具）。

### K-067：记忆插件（Builtin runtime）与 `MEMORY.md` 镜像

- 扩展 `kith-plugin-api` 的 `MemoryProvider`（新增 `update`、`list`）与 `kith-store` 仓库层（新增 `list_memories`、`list_scope_memories`、`update_memory`、`archive_memory`），支持本人直接修改自己的记忆。
- 新增 `memory_markdown.rs`：每次记忆增、改、删或确认后原子写穿对应层的 `MEMORY.md`；个人私有层（Profile / User）在读取/召回前检测 `MEMORY.md` 改动并自动同步回 SQLite（编辑、新增段落与删除归档），Workspace 共享层仍遵守确认策略与审计。
- 新增 `memory_plugin.rs`：实现 `BuiltinMemoryPlugin`（`builtin.memory`）、`StoreMemoryProvider` 与绑定会话身份的 `memory.search` / `memory.list` / `memory.remember` / `memory.update` / `memory.forget` 工具，写入默认 `pending_review`（Profile 开启 `auto_adopt` 时私有层自动采纳，Workspace 层始终需确认），FTS5 `trigram` 短查询退化为 `LIKE`。
- 接入 `kith-core`（turn 开始按 `Profile > User > Workspace` 注入记忆块）与 `kithd`（按 Profile 的 `builtin.memory` 插件开关动态决定是否注入记忆块和暴露 `memory.*` 工具）。
- 集成测试覆盖默认待审、`auto_adopt`、共享确认、中文短查询、手改 `MEMORY.md` 自动同步及插件开关控制。
- 下一步：实现 `K-065`（`todo` 工具）。

### K-072：项目指令文件加载

- 在 `kith-core` 新增 `instructions` 模块（`InstructionCache`），按 Q12 只读取 `AGENTS.md` 和 `CLAUDE.md`（不加载 `KITH.md`）。
- 从最近 Git 根向下到会话 `cwd` 按父目录到子目录的顺序合并（无 `.git` 时只查 `cwd`）；单文件上限 32 KiB、总量上限 64 KiB。
- 按文件路径与 FNV-1a 内容哈希缓存；每个 turn 开始时复检，内容未变时复用缓存，变更时增量刷新并并入 `ChatRequest.system`。
- 单元测试与 `Agent` 集成测试覆盖父子合并顺序、忽略 `KITH.md`、无 Git 根边界、截断与 turn 间内容更新。
- 下一步：实现 `K-067`（记忆插件 Builtin runtime + FTS5 + `MEMORY.md` 镜像与私有层自动同步）。

### K-064：`web_fetch` 工具

- 在 `kith-tools` 新增 `WebFetchTool` 并注册进 `builtin::all()`。
- `assess` 校验仅允许 `http` / `https` 且禁止 URL 内嵌凭据，声明 `action = "net.fetch"`、`risk = Risk::Exec`（R2）、`read_only = false`。
- 抓取限制最多 5 次 HTTP(S) 重定向、单次响应体上限 2 MiB、默认 30s 超时（上限 60s），支持 `CancellationToken` 取消；拒绝二进制响应。
- 内置 HTML 转文本器，提取 `<title>`、跳过 `<script>`/`<style>`/`<noscript>`/`<svg>`/`<template>` 与注释、解码常见及数字 HTML 实体；默认输出上限 20,000 字符（可配至 30,000），超出时截断并落临时文件。
- 使用本地回环 TCP 服务器离线测试，覆盖权限声明、HTML 提取、字符截断、二进制拒绝、HTTP 错误与取消。
- 下一步：对齐 `K-072`、`K-067`、`K-065`、`K-066` 的设计后继续实施。

### K-063：bash 命令分析

- 在 `kith-tools` 引入 `tree-sitter`（0.27）和 `tree-sitter-bash`（0.23），新增 `builtin::bash::analyze` 模块并导出 `analyze_command`。
- 解析 bash AST，拆解管道、`&&`/`||`/`;`、子 shell、命令/进程替换、引号与拼接绕过、包装命令（`env`/`xargs`/`find -exec`）以及嵌套 `sh -c`，逐个评估风险并取最高级别。
- 严格白名单只读命令（含 `git status`/`diff`/`log`/`show` 等只读子命令）评为 `ReadOnly`（R0）；本地写命令与普通输出重定向评为 `LocalWrite`（R1）；破坏性命令（`rm -r`、`git push`、`git reset --hard`、`sudo`、`chmod -R`）、下载管道执行（`curl | sh` 等）以及重定向到受保护路径（`~/.ssh`、`~/.kith`、`.git/hooks`、`/etc/` 等）评为 `Critical`（R3）；动态命令名或语法错误保守至少评为 `Exec`（R2）。
- 单元测试覆盖只读管道、组合命令链、命令替换、引号与路径绕过、管道下载执行、重定向与解析错误。
- 下一步：实现 `K-064`（`web_fetch` 工具）。

### K-060：diff 视图

- 新增 `diff.rs`，为 `edit` 和 `write` 工具调用生成标准 Git unified diff，由 `gpui-kit` 的 `Diff` 组件渲染（支持合并 / 分栏视图切换与行内变更高亮）。
- 审批弹窗收到 `edit` / `write` 请求时，通过 `tool_call_id` 关联对应工具输入并结合本地原文件生成带行号与上下文的改动预览，同时自动加宽对话框。
- 收到 `write` 的 `ItemStarted` 事件时，在覆盖磁盘前捕获原文件内容（上限 512 KiB）；活动抽屉展开 `edit` / `write` 工具卡片时直接显示 diff 与增删行统计，并保留执行结果。
- `diff.rs` 的补丁生成与 `DiffFile::parse` 兼容测试随默认 `just test` / `--features gpui` 运行，`cargo test -p kith-ui --features ui-tests` 覆盖审批弹窗预览、工具卡片展开及合并/分栏切换。
- 下一步：确认 `K-061`（内置终端）范围，或推进无待定依赖的 M3 任务。

### K-059：文件树面板

- 右侧面板新增「文件」标签页，按当前会话的 `cwd` 显示工作目录文件树；也可通过命令面板的「查看工作目录文件」直接打开。
- 目录按需逐层加载，遵守 `.gitignore`（即使尚未初始化 Git）并跳过 `.git`，按目录在前、名称升序排列，单层最多显示 1000 项，顶部提供刷新按钮。
- 点击目录展开或收起，点击文件在对话输入框光标处插入 `@相对路径`（路径含空格或引号时加双引号）并聚焦输入框。切换会话时自动同步到新会话的工作目录。
- `FileTree` 扫描与引用格式化测试随默认 `just test` 运行，`cargo test -p kith-ui --features ui-tests` 覆盖展开目录、点击引用、切换会话和刷新按钮。
- 下一步：K-060 diff 视图。

### K-058：桌面命令面板

- 点击标题栏搜索按钮，或按 macOS 的 ⌘K、Windows / Linux 的 Ctrl+K 打开。可以按命令名、已加载会话的标题或 ID 搜索，用方向键选择、回车执行。
- 现有命令包括新建会话、打开设置、切换主题和折叠会话侧栏。新增命令时在 `palette.rs` 的命令表里登记文案键和处理函数。
- `cargo test -p kith-ui --features ui-tests` 使用 GPUI 无头窗口和模拟会话通道，验证快捷键、搜索和同名会话的选择。
- 下一步：K-059 文件树面板。

### K-114：原生窗口按钮跟随桌面主题

- macOS 的红黄绿按钮由 AppKit 绘制。启动和切换主题时同时设置 AppKit 的窗口外观，避免应用使用深色而原生控件仍使用系统浅色外观。
- 下一步：K-058 桌面命令面板。

### K-114：标题栏高度与窗口按钮位置

- 标题栏改为 36 个逻辑像素。macOS 原生窗口按钮高 14 pt，上边距设为 11 pt，与工具图标共用 18 pt 的水平中心线。
- 下一步：K-058 桌面命令面板。

### K-115：会话侧栏折叠与分隔线

- 标题栏左侧的按钮可以收起或展开会话列表，聊天页和设置页都可用。右侧活动面板保留自己的开关。
- 两侧只显示拖动手柄绘制的分隔线，移除面板额外的边框。
- 下一步：K-058 桌面命令面板。

### K-114：桌面自绘标题栏

- 主窗口和渲染原型使用 GPUI Kit 的 `TitleBar`。主窗口把会话标题、权限模式和工具按钮放在同一行。macOS 保留原生红黄绿窗口按钮。
- 下一步：K-058 桌面命令面板。

### K-057：桌面设置页

- 点侧栏底部的齿轮，可以为桌面新建的会话指定 `provider/model` 和默认权限模式。模型留空、模式选「跟随 Profile」时，由 kithd 按 Profile 和服务端默认值创建会话。
- 当前会话的权限模式单独设置。桌面调用 `PUT /v1/sessions/{id}/mode`，按服务端返回值显示实际模式。
- 切换中英文会立即刷新应用、组件和聊天输入提示。桌面偏好保存在 `$KITH_HOME/desktop.json`。启动时显式设置的 `KITH_LOCALE` 优先。
- 下一步：K-058 桌面命令面板。

### K-055：桌面审批弹窗

- 收到待审批请求时弹出对话框，显示工具、资源、风险和摘要。子代理的请求显示其名称，通过父会话提交回复。
- 可以允许一次、在本会话总是允许，或拒绝并选填理由。总是允许前显示规则的动作和资源模式，资源含 `*` 时提示其匹配范围。
- 回复失败时保留输入，允许重试。服务端确认、其他客户端处理或快照移除请求后，窗口转到下一条待审批请求。
- 下一步：K-057 桌面设置页。

### K-056：活动抽屉可展开工具调用

- 每次调用默认显示工具名、输入摘要和执行状态。展开后显示完整输入参数，调用结束后可查看结果或错误。
- 重新打开会话或断线重连时，从快照中的工具调用和结果恢复卡片。实时收到工具完成摘要后仍保留消息里的完整结果。
- 下一步：K-055 补全审批弹窗。

## 2026-12-08

### 评审 K-053：新增 K-112、K-113

- 桌面文案走 Fluent（`kith-i18n`）是合理的，和 Q17 的决定一致，不改方向。
- 新增 `K-112`：缺键检查改成扫描 `kith-ui` 源码里的 `t("…")`，不再靠手写的 `DESKTOP_KEYS` 清单。
- 新增 `K-113`：`t()` 按 (locale, key) 缓存，切换语言时清空。两项都不急，做桌面端时顺手处理。

### K-054：桌面端连接真实 kithd

- 去掉原型里的假会话、假对话和假记忆。侧栏列出 `GET /v1/sessions`，没有会话就创建一条。输入后走 `POST .../messages`，流式文字用 `TextView` 追加。
- 连不上 kithd 时窗口留着，底栏显示错误，后台每两秒重试。SSE 断开或 `ResyncRequired` 时先拉会话快照，再带 `Last-Event-ID` 续订，避免把同一条消息画两次。
- HTTP 放在单独的 tokio 线程上，用 `futures` 通道把事件送回 GPUI。地址、token 和数据目录跟 CLI 一样：`KITH_URL`（默认 `http://127.0.0.1:7433`）、`KITH_TOKEN`、`KITH_HOME`（默认 `~/.kith`，读里面的 `token`）。
- 待审批在对话里可以「允许一次」或「拒绝」。总是允许、带理由拒绝、subagent 归属仍是 `K-055`。工具行出现在活动抽屉里，可展开的卡片仍是 `K-056`。
- 没配密钥时建的会话会把模型写成 `unconfigured/unconfigured`。配好密钥并重启 `kithd` 后，这条旧会话改用当前默认模型，不再报 unknown provider。`providers.toml` 只写环境变量名，密钥放在启动 `kithd` 的环境里；格式见 `docs/architecture.md` §10。
- 下一步：`K-055` 补全审批弹窗，或 `K-056` 把工具调用做成可展开卡片。

### K-053：桌面端接入 `kith-i18n`

- 删掉 `kith-ui` 里那张手写的中文表。界面上的 `t("chat-send")` 改走 `kith-i18n` 的 Fluent：`locales/zh-CN/main.ftl` 和 `locales/en/main.ftl`。
- 缺的桌面键补进了这两份文件。测试要求这些键在中文和英文里都有译文，不能退回成键名本身。
- 启动时读 `KITH_LOCALE`（没有就用 zh-CN），并调用 gpui-kit 的 `set_locale`，让组件自带的 rust-i18n 文案跟界面语言一致。
- 下一步：`K-054` 桌面端连接真实 `kithd`。

### K-052：抽出 `kith-ui`

- 视图从 `kith-desktop` 挪到 `crates/kith-ui`。这个 crate 只依赖 `kith-client` 和 `kith-protocol`，再加上可选的 `gpui-kit`。
- `kith-desktop` 只剩 `main`，`gpui` feature 打开时调用 `kith_ui::run()`。不带这个 feature 时，`cargo check --workspace` 仍然不编 GPUI。
- `cargo check -p kith-desktop --features gpui` 通过，`kith-ui` 里原有的 3 个假数据测试也通过。
- 下一步：`K-053` 接入 `kith-i18n`，或 `K-054` 连真实 `kithd`。

### K-051：GPUI 渲染 spike

- 新增 `crates/kith-desktop/src/ui/spike.rs`。`KITH_SPIKE=1` 时打开：虚拟聊天列表、`TextView` Markdown（含代码块）、`push_str` 流式追加，底部是 `Textarea`。
- 结论写在 `docs/research/gpui-spike.md`：继续用 GPUI Kit，不回退。虚拟列表要事先给行高，Markdown 行现在按估算高度裁切。中文输入法的代码路径在，还没有在真窗口里打过字。
- 下一步：`K-052` 抽出 `kith-ui`。

### gpui-kit 升到 0.13.0（`ac0c6dc`）

- 按 Q3 决定，把桌面端依赖从 `gpui-kit =0.12.0`（`gpui-pre =0.3.15`）精确锁定到 `=0.13.0`（`gpui-pre =0.3.16`）。
- `open_window` 在 0.13 改为异步 `Task`。原型改为 `detach_and_log_err`，丢掉任务会取消开窗。`cargo check -p kith-desktop --features gpui` 通过。
- `K-051` spike（聊天列表、Markdown、流式输出、输入法）还没做。

### K-062：Plan / AcceptEdits 模式端到端（`d8ec498`）

- GitHub Actions 上 `just ci` 的首次运行已通过（`036adda`）。
- 核对后：`PermissionEngine` 里 Plan / Manual / AcceptEdits / Auto / DontAsk 的默认判定，以及子会话 `tighten`，原本就已经在。缺的是会话进行中切换模式。
- `PUT /v1/sessions/{id}/mode`（`ClientCommand::SetMode`）现在会更新内存中的权限模式、`sessions.permission_mode`，并追加一条 `mode_change` entry。模式放在共享槽里，下一轮权限检查就用新模式，包括正在跑的 turn。
- 子会话不能比父会话更松：请求更松的模式时收紧到父模式；可以收得更严（例如父会话 `AcceptEdits`、子会话 `Plan` 时写文件直接拒绝）。
- 下一步：继续无待定依赖的 M3 后端任务，或等 Johnny 核准 GUI / 记忆 / 指令文件。

### K-050：GitHub Actions CI 与 M2 收口（`036adda`）

- 新增 `.github/workflows/ci.yml`：在 `push`（`main`）和 `pull_request` 上使用 `ubuntu-latest` 安装 GPUI 图形系统依赖、按 `rust-toolchain.toml` 加载固定工具链（1.100.1 + `rustfmt` / `clippy` / `wasm32-unknown-unknown`）、安装 `just`、缓存 Cargo 产物、构建 `kithd` 二进制后运行全量 `just ci`。
- 跑完全量 `just fmt-check`、`just lint`、`just test`（覆盖全部单元测试、HTTP/SSE 重连测试、Anthropic 样本测试、真实 `kithd` 守护进程启停测试与真实 `kith` CLI 端到端验收测试）、`just check-desktop` 与 `just check-wasm`，全部通过。
- 同步更新 `docs/plan/TASKS.md` 与 `docs/plan/ROADMAP.md` 当前代码状态，**M2 全部 14 项任务（`K-037`–`K-050`）完成**。
- 下一步：进入 M3，先确认 M3 相关待定项或从无待定依赖任务开工。

### K-049：端到端验收——`kith run` 修拼写错误（`4ecd597`）

- 新增 `crates/kith/tests/e2e_typo_fix.rs`（离线 CI 验收测试）：拉起真实 `kith` CLI 二进制（从 `$KITH_HOME/token` 自动读 0600 密钥）连接带鉴权的本地回环 `kithd`（`FakeProvider`），执行 `kith --locale zh-CN run "把 README 里的拼写错误改掉" --mode manual`，完整验证 `read`（R0 自动放行）→ `edit`（R1 中文终端审批输入 `a` 放行）→ `README.md` 写盘修正 → SQLite 会话历史与 `tool_calls` 审计记录（`Mode` / `Human`）落库 → 退出码 0。
- 使用本地 `env.development` 中的 DeepSeek 配置在隔离临时目录完成真机验收：`kith daemon start` 拉起 `kithd` → `kith run "把 README.md 里的拼写错误改掉" --mode manual` 经 `bash`（R2 审批）、`read`（自动）、`edit`（R1 审批）将 `Welcom`/`persnal` 修正为 `Welcome`/`personal` 并流式输出中文回复 → `kith daemon stop` 优雅停止。
- 下一步：`K-050` GitHub Actions CI。

### K-048：断线重连不丢事件的集成测试（`a999df8`）

- 在 `crates/kithd/tests/client_http_sse.rs` 新增 2 个基于真实回环 TCP 与 `HttpSseTransport` 的断线重连测试：
    - `reconnect_mid_multi_step_turn_preserves_every_durable_event_without_duplicates`：在 `read` → `write`（人工审批）→ 最终回复的多步 turn 中，客户端中途主动断开并携带 `Last-Event-ID` 重连两次；断言每次收到的 `seq` 严格递增无重复，且合并后的持久事件序列与全程在线的参考观察者逐条完全一致。
    - `slow_http_sse_client_recovers_via_resync_and_snapshot`：在通道容量为 2 时触发慢订阅者滞后，验证 `HttpSseTransport` 收到 `ClientError::ResyncRequired`，通过 `get_session` 对账并从 `last_event_seq` 重新订阅后正常接收下一轮事件。
- 下一步：`K-049` 端到端验收（`kith run` 修拼写错误）。

### K-046：Anthropic Messages provider（`608a00b`）

- 在 `crates/kith-core/src/provider/anthropic.rs`（含 `anthropic/request.rs`、`anthropic/stream.rs`）实现 Anthropic Messages API 适配层（`/v1/messages`，`x-api-key`、`anthropic-version: 2023-06-01`）：
    - 请求构造：支持 `system`、`tools`、`thinking.budget_tokens`（开启思考时省略 `temperature`）、相邻同角色消息合并；按 L11 规则仅在 `(provider, model)` 完全一致时回放带 `signature` 的 `thinking` 块或带 `encrypted` 的 `redacted_thinking` 块，跨模型/跨 provider 或无签名时丢弃。
    - 流式解码：解析 `message_start`（汇总 `input_tokens` + `cache_creation_input_tokens` + `cache_read_input_tokens`）、`content_block_start/delta/stop`（`text_delta`、`thinking_delta`、`signature_delta`、`redacted_thinking`、分片 `input_json_delta` 工具调用）、`message_delta`、`message_stop`、流中途 `overloaded_error`（映射为可重试 529）及截断流检测。
    - 接入 `ProviderRegistry`（`ProviderKind::Anthropic` 与 `ANTHROPIC_API_KEY` 自动发现），`Debug` 输出脱敏 API key。
- 新增 3 份离线 SSE 样本（`crates/kith-core/tests/fixtures/anthropic/*.sse`）与 5 个测试（`crates/kith-core/tests/anthropic_provider.rs`），全部离线通过，`FakeProvider` 不受影响。
- 下一步：`K-048` 断线重连不丢事件的集成测试。

### K-045：`kith daemon start/stop/status`（`4439176`）

- 在 `crates/kithd/src/lib.rs` 新增 `PidFileGuard`（写入 `$KITH_HOME/kithd.pid` 并在退出时仅删除属于当前 PID 的文件），在 `crates/kithd/src/main.rs` 增加 Unix `SIGTERM` 监听以支持优雅停止。
- 在 `crates/kith/src/daemon.rs` 实现 `daemon_start`、`daemon_stop`、`daemon_status` 并接入 `kith daemon start/stop/status`（文案接入 `kith-i18n` 双语 `cli-daemon-*` 键）：
    - `start`：若目标 `/healthz` 已就绪则幂等返回；否则后台拉起 `kithd`（日志写 `<home>/kithd.log`，附带后台回收线程防止长驻调用方留下僵尸进程）并轮询 `/healthz` 至就绪。
    - `status`：结合 `/v1/version` 探测与 PID 文件存活检查输出运行状态（未运行时返回退出码 1）。
    - `stop`：向 PID 文件记录的进程发送 `SIGTERM` 并等待退出，自动清理陈旧 PID 文件。
- 新增 `crates/kith/tests/daemon_lifecycle.rs`（4 个集成测试，含真实 `kithd` 二进制拉起、幂等重复启动、状态探测、优雅停止与陈旧 PID 清理）与 2 个单测，全部通过。
- 下一步：`K-046` Anthropic Messages provider。

### K-044：`kith run` 命令（`f3be6bc`）

- 在 `crates/kith-i18n/locales/{en,zh-CN}/main.ftl` 成对新增 `cli-*` 文案键（审批提示、风险级别、子代理归属、工具起止、重试提示、停止原因与错误），并通过 `kith-i18n` 双语键集一致测试。
- 新增 `crates/kith/src/lib.rs` 与 `crates/kith/src/run.rs` 并接入 `crates/kith/src/main.rs`：
    - 自动读取 `$KITH_HOME/token`（支持 `--token`/`KITH_TOKEN` 覆盖）与 `--locale`/`KITH_LOCALE`/`LC_ALL`/`LANG`。
    - `kith run <PROMPT>` 支持 `--session`、`--profile`、`--model`、`--cwd`、`--mode`，向 `stdout` 实时流式输出模型文本，向 `stderr` 输出本地化工具状态与重试提示；遇到 `PermissionRequested` 时在终端交互询问（`a` 仅此一次 / `A` 本会话总是允许 / `d` 拒绝 / `d <理由>`），并支持 `Ctrl+C` 发送 `interrupt` 与 `ResyncRequired` 自动拉取快照重连。
    - 退出码映射：`EndTurn -> 0`、`Error -> 1`、`Denied -> 2`、`MaxSteps`/`MaxTokens`/`BudgetExceeded -> 3`、`Interrupted -> 130`。
- 新增 `crates/kith/tests/run_cmd.rs`（2 个端到端集成测试）与 `run::tests`（2 个单测），覆盖中文审批写文件（退出码 0）与英文拒绝（退出码 2）。
- 下一步：`K-045` `kith daemon start/stop/status`。

### K-043：`kith-client` 的 HTTP + SSE 传输（native）（`10cb545`）

- 在 `crates/kith-client/src/sse.rs` 实现纯 Rust 增量 `SseDecoder`（支持字节级任意分片与多字节 UTF-8、`CRLF`/`LF`、`id:`/`event:`/`data:` 及 `resync` 帧解码），同时可供原生与未来的 WASM 传输复用。
- 在 `crates/kith-client/src/http_sse.rs` 实现 `HttpSseTransport`（置于可选 `native` feature 后，避免 `wasm32` 检查拉入 `reqwest` / `wasm-streams`）：实现 `Transport` trait 及类型化方法（`healthz`、`version`、`create_session`、`list_sessions`、`get_session`、`send_message`、`steer`、`interrupt`、`resolve_permission`、`subscribe_events`），自动附带 Bearer token 与 `Last-Event-ID`，按 HTTP 状态码映射到 `ClientError`。
- 新增 `crates/kithd/tests/client_http_sse.rs`，启动真实回环 `kithd` 验证鉴权拦截、创建/列表会话、SSE 实时流及交互审批执行写文件全流程；`just check-wasm`、`clippy` 与全部测试通过。
- 下一步：`K-044` `kith run` 命令。

### K-047：会话列表和重启后恢复（`de11e15`）

- 在 `crates/kith-store/src/session.rs` 新增 `Store::list_sessions`，仅返回当前用户自己拥有的顶层会话（即使管理员也看不到他人会话），支持可选 `profile_id` 过滤，按 `updated_at DESC` 排序并限制返回上限。
- 在 `crates/kithd/src/session.rs` 新增 `SessionManager::list_sessions`（对常驻内存的会话叠加实时状态），在 `crates/kithd/src/routes.rs` 新增 `GET /v1/sessions`（支持 `?profile_id=...&limit=...`）。
- 在 `crates/kithd/tests/session_routes.rs` 新增 2 个集成测试：验证多用户/多 profile 会话列表过滤，以及模拟守护进程在工具调用中途崩溃并重启（`open_and_reconcile_store`）后，旧会话状态被标为 `Interrupted`、未配对的 `tool_use` 补齐 `interrupted` 结果，并通过 HTTP 继续正常完成后续 turn。
- 下一步：`K-043` `kith-client` 的 HTTP + SSE 传输（native）。

### K-042：provider 配置与密钥读取（`888e93f`）

- 在 `crates/kith-core/src/provider/registry.rs` 新增 `ProvidersConfig`、`ProviderEntryConfig`、`ProviderKind`、`ProviderRegistry`、`UnconfiguredProvider` 与 `parse_model_spec`：
    - 配置（`$KITH_HOME/providers.toml`）仅记录非敏感字段和环境变量名（`api_key_env`，如 `DEEPSEEK_API_KEY`、`OPENAI_API_KEY`），原始密钥只从进程环境变量读取，不写入配置文件或 SQLite；支持本地无密钥 OpenAI-compatible 服务（`require_api_key = false`）。
    - 无 `providers.toml` 时从环境变量自动发现 `DEEPSEEK_API_KEY` / `OPENAI_API_KEY` 及可选 `KITH_MODEL` 覆盖；无任何密钥时回退到 `UnconfiguredProvider`（允许 `kithd` 正常启动并在发起 turn 时返回清晰的 `Auth` 错误）。
    - `ProviderRegistry::resolve` 解析 `provider/model` 或裸模型名，返回对应 `Arc<dyn Provider>`、裸模型名和规范 `provider/model` 字符串。
- 接入 `kithd`：`SessionManagerConfig` 改为持有 `ProviderRegistry`，会话按 `provider/model` 路由到对应 provider 并将规范 `provider/model` 存入 `sessions.model`；`kithd` 启动入口 `main.rs` 现已加载 provider 配置并直接挂载带安全与 Bearer 鉴权的完整 `api_router_with_auth`。
- 补充 `kith-core` 单测（3 项）与 `kithd` 多 provider 路由/未知 provider 返回 400 集成测试；格式、`clippy`、`check-desktop`、`check-wasm` 与测试全部通过。
- 下一步：`K-047` 会话列表和重启后恢复。

### K-041：loopback 监听和 token 鉴权（`075f6c0`）

- Johnny 确认 Q5（M2 先用 loopback TCP + `~/.kith/token`，M3 再加 UDS）、Q4（M2 仅 HTTP+SSE）与 `K-050`（添加 GitHub Actions CI），同步更新 `docs/plan/ROADMAP.md` 与 `docs/plan/TASKS.md`。
- 在 `crates/kith-store/src/repo.rs` 新增 `Store::ensure_personal_principal`，首次启动自动创建 `personal` 工作区（`default`）、管理员（`local`）与 `daily_assistant` 默认 profile（`default`），重复调用幂等返回现有管理员 `Principal`。
- 在 `crates/kithd/src/auth.rs` 与 `routes.rs` 实现：
    - `ListenConfig`：默认监听 `127.0.0.1:7433`，未显式开启远程暴露时拒绝绑定非回环地址。
    - `load_or_create_token`：在 `$KITH_HOME/token`（默认 `~/.kith/token`）以 `0600` 权限原子生成或复用 32 字节随机 hex token。
    - `security_and_auth_middleware` 与 `api_router_with_auth`：校验 `Host`（防 DNS rebinding）、校验 `Origin`（防跨站请求）、拒绝写操作非 `application/json` 的 `Content-Type`（允许无请求体的 `POST .../interrupt`），除 `/healthz` 与 `/v1/version` 外要求 `Authorization: Bearer <token>`（常量时间比对）并将解析出的 `Principal` 写入请求扩展。
- 新增 `crates/kithd/tests/auth_security.rs`（4 个集成测试）与 `auth::tests`（4 个新单测），`kithd` 共 33 个测试与 `kith-store` 47 个测试全部通过。
- 下一步：`K-042` provider 配置与密钥读取。

### K-040：审批、中断、steer 接口（`27d723a`）

- 在 `crates/kithd/src/routes.rs` 新增三个会话控制端点：
    - `POST /v1/sessions/{id}/permissions/{pid}`：接收 `PermissionReply` JSON，委托 `SessionManager::resolve_permission` 校验规则作用域权限并解除审批等待；已处理或不存在的 `pid` 返回 `404`，非管理员尝试授予 `Workspace` 级永久规则返回 `403`。
    - `POST /v1/sessions/{id}/interrupt`：取消运行中的 turn 及挂起的审批等待，返回 `{ session_id, interrupted }`。
    - `POST /v1/sessions/{id}/steer`：接收 `{ text, now? }`（空文本返回 `400`），默认按 `steer` 在下次 step 边界注入，`now: true` 时按 L4 `SendNow` 先中断当前 turn 再投递，返回 `202 Accepted`。
- 在 `crates/kithd/tests/session_routes.rs` 补充 3 个集成测试（`kithd` 共 25 个测试全部通过），覆盖 HTTP 审批通过与重复审批 404、审批等待被 `interrupt` 取消及非管理员 `403` 拦截、`steer` 注入与 `now: true` 抢占。
- 下一步：确认 Q5 后推进 `K-041`（loopback 监听与 token 鉴权），或先推进 `K-042` / `K-043` / `K-046`。

### K-039：SSE 事件流与断线续传（`7bb9191`）

- 在 `crates/kithd/src/routes.rs` 新增 `GET /v1/sessions/{id}/events` SSE 端点：
    - 解析 `Last-Event-ID` 请求头（并支持 `?after_seq` 查询参数，非法值返回 `400 Bad Request`），在升级为 `text/event-stream` 前先通过 `SessionManager::subscribe` 完成权限和会话存在性校验（缺失或跨用户返回 `404`）。
    - 正常事件帧以事件 `seq` 作为 SSE `id:`、`EventEnvelope` JSON 作为 `data:`；收到 `SubscriptionError::ResyncRequired` 时发出 `event: resync`（携带 `session_id` 与 `skipped`）并主动结束流，提示客户端拉取快照后重连；附带 15s keep-alive 注释心跳。
- 新增 `crates/kithd/tests/session_sse.rs`（4 个集成测试），覆盖实时流与 `id:` 序号校验、客户端中途断开后经 `Last-Event-ID` 补发持久事件并继续接收下一轮实时事件、慢订阅者收到 `resync` 帧后流关闭，以及非法 `Last-Event-ID` / 跨用户 / 不存在会话的错误响应。
- 下一步：`K-040` 审批、中断、steer 接口。

### K-038：会话 REST 路由（`1d3e542`）

- 在 `crates/kithd/src/auth.rs` 新增 `RequestPrincipal` 提取器：优先读取认证中间件写入请求扩展的 `Principal`，无中间件时回退到 `AppState::default_principal`，两者均缺省时返回 `401 Unauthorized`。
- 在 `crates/kithd/src/routes.rs` 实现 `AppState`、统一 JSON 错误映射 `ApiError` 及 `api_router`：
    - `POST /v1/sessions`（`201 Created`）：支持显式指定当前用户自己的 `profile_id`（通过 `Store::principal` 校验归属，防止跨用户越权）及可选 `cwd` / `model` / `permission_mode`。
    - `GET /v1/sessions/{id}`（`200 OK`）：返回 `SessionSnapshot`（元数据、活跃分支已提交消息与挂起审批列表）。
    - `POST /v1/sessions/{id}/messages`（`202 Accepted`）：校验非空消息体后投递给 `SessionManager::send_message`，返回 `started` 或 `queued`。
- 新增 `crates/kithd/tests/session_routes.rs`（4 个集成测试，使用 `FakeProvider` 与 `tower::ServiceExt::oneshot`），覆盖创建会话、202 投递与快照校验、显式 profile 选择与跨用户 profile 拒绝、401/400/404 错误映射与跨用户会话隔离，以及 `/healthz`、`/v1/version` 免鉴权访问。
- 下一步：`K-039` SSE 事件流与断线续传。

### K-037：kithd 会话管理器（`68d8710`）

- 为 `kithd` 增加库入口 `crates/kithd/src/lib.rs` 并实现 `crates/kithd/src/session.rs`：
    - `SessionManager` 负责创建会话（按 `Principal` 校验租户与 profile 归属、应用 profile 的默认权限模式、模型与 `RunLimits`）、按需从 SQLite 恢复既有会话，以及后台运行 turn（`send_message`、`steer`、`send_now`、`interrupt`、`resolve_permission`、`snapshot`、`subscribe`、`wait_idle`）。
    - `EventHub` 实现 `EventSink`：在同一把短临界区锁内依次分配会话级单调 `seq`、向 `StoreHandle` 入队持久化事件（`ItemDelta` 仅广播不写库）并向有界 `broadcast` 通道发送事件；忽略无订阅者时的发送错误，保证客户端全部断开后后台 turn 继续运行。
    - `EventSubscription` 先订阅实时通道再查 `session_events`，通过 `replayed_through` 去重完成 `Last-Event-ID` 补发到实时流的衔接；慢订阅者滞后时返回 `SubscriptionError::ResyncRequired`。
    - `SessionApprover` 桥接 `Approver` trait 与挂起审批表，等待审批时更新状态为 `waiting_permission`，取消或超时通过 drop guard 清理挂起项并恢复状态；转发 `AllowAlways` 前按 `kith_protocol::authz` 校验 `Workspace` / `Profile` 规则作用域权限。
- 在 `kith-core` 为 `SessionState` 新增 `advance_id_counter()`，防止守护进程重启后加载旧会话时新生成的 entry / item / permission ID 与 SQLite 已有主键冲突。
- 新增 `crates/kithd/tests/session_manager.rs`（11 个集成测试），覆盖租户隔离、事件持久化与顺序广播、客户端中途断开后 turn 继续及重连补发、慢订阅者 `ResyncRequired`、审批通过与审计、审批中断与非管理员越权拦截、follow-up 排队、`steer`、`send_now`、provider 报错收尾及重启恢复；全量测试、`clippy`、`check-desktop` 与 `check-wasm` 均通过。
- 另记录决定：暂不升级 `gpui-kit`（保持 `=0.12.0`），留待 M3 启动 `K-051` GUI 调研时再一并评估升级至 ≥ `0.13.x`。
- 下一步：`K-038` 会话 REST 路由。

---

## 2026-12-07

### M1 Agent 核心完成并推送（`66ba130`）

- 里程碑 **M1（`K-014`–`K-036`，共 23 项任务）** 全部完成：`f4e9a21`–`b2f7028`（批次 2 工具并发与 SQLite 持久化/审计、批次 3 `between_steps()`/拒绝语义/item 生命周期/事件序号拆分/steering 队列/hooks、压缩与 subagent/thinking 改进、内置工具 `glob`/`grep`/read-before-write/截断落盘、流量录制回放、真实 DeepSeek SSE 样本、DeepSeek 5/5 评测基线及架构文档同步）。
- 收口更新 `TASKS.md`、`ROADMAP.md` 当前代码状态与 `PROGRESS.md`，全量 CI 检查通过后推送至 `origin/main`。
- 下一步：进入 **M2 服务与 CLI 端到端**，从 `K-037`（`kithd` 会话管理器）开始。

### K-035：DeepSeek 真实任务评测基线（`b2f7028`）

- 新增 `crates/kith-core/examples/eval_deepseek.rs`（支持环境变量或本地 gitignored `env.development`/`.env` 读取 `DEEPSEEK_API_KEY`，不参与离线 `cargo test`），覆盖 5 类端到端任务：读改拼写错误（`read` + `edit` + read-before-write）、`glob` + `grep` 统计（含 `.gitignore` 过滤）、多文件并行读取汇总、新建脚本并执行验证（`write` + `bash`）、并行 `task` subagent 委派与用量汇总。
- 在 `deepseek-flash` 上实测基线结果（2026-12-07）：

| 任务                    | 结果           |   步数 | 工具调用 | input tokens | output tokens |         cache read | reasoning tokens |  耗时 (ms) |
| ----------------------- | -------------- | -----: | -------: | -----------: | ------------: | -----------------: | ---------------: | ---------: |
| `typo_fix`              | PASS           |      3 |        2 |        3,013 |           167 |              1,664 |               23 |      2,495 |
| `glob_grep_count`       | PASS           |      3 |        4 |        3,398 |           472 |              2,688 |               72 |      4,043 |
| `multi_file_read`       | PASS           |      3 |        4 |        3,009 |           259 |              2,304 |                4 |      2,750 |
| `create_and_run_script` | PASS           |      5 |        4 |        6,129 |           464 |              4,992 |              185 |      5,208 |
| `subagent_delegation`   | PASS           |      4 |        4 |       10,403 |         1,150 |              7,168 |              167 |      7,294 |
| **合计**                | **5/5 (100%)** | **18** |   **18** |   **25,952** |     **2,512** | **18,816 (72.5%)** |          **451** | **21,790** |

- 同步更新 `.gitignore`（忽略 `env.development`、`.env`、`.env.*`）与 `docs/plan/ROADMAP.md`；**M1 全部 23 项任务完成**，下一步进入 M2（`K-037` kithd 会话管理器）。

### K-034：用真实 DeepSeek 录制替换手写 SSE 样本（`b128566`）

- 向 `https://api.deepseek.com/chat/completions`（`deepseek-flash`）抓取三份真实 SSE 流，替换 `tests/fixtures/deepseek/thinking_text.sse`、`thinking_tool_calls.sse` 并新增 `length_stop.sse`（样本中不含任何密钥；故障注入和 OpenAI 尾部 usage 边缘样本保留并在 `README.md` 标明来源）。
- 同步更新 `crates/kith-core/tests/deepseek_provider.rs`，新增 `live_deepseek_length_stop_maps_to_max_tokens` 测试，验证 `normalise_stream` 对真实字节流按任意分片解析正常；下一步 `K-035` 真实任务评测基线。

### K-036：文档同步（L 编号与 architecture）（`2b3bb46`）

- `docs/research/agent-loop.md` §6–§7 将主循环决策点编号由 D1–D11 统一改为 L1–L11，并在 §6 开头保留与旧编号 D1–D11 的对照说明。
- `docs/architecture.md` 更新 §4.1（补充 `between_steps()`、`max_steps = 200` 与无工具总结、只读 R0 与 `task` 并发、两层重试）、§4.2（item 生命周期事件与瞬时/持久区分）、§15（开头指向 `docs/plan/ROADMAP.md` 与 `TASKS.md`）和 §17（补充指向 `docs/research/agent-loop.md`）。
- 同步更新 `docs/plan/ROADMAP.md` 实施状态；M1 除依赖 DeepSeek API key 的 `K-034`、`K-035` 外已全部完成，下一步可开始 M2（`K-037` kithd 会话管理器）。

### K-033：provider 流量录制与回放基础设施（`c7676de`）

- `kith-core::provider::cassette` 新增 `CassetteProvider`、`Cassette`、`CassetteMode` 与脱敏工具（`redact_headers`、`redact_url`、`redact_text`、`redact_json`）：默认只读回放（CI 不触网、不调用真实 provider 工厂），通过 `KITH_RECORD_PROVIDER=1` 切换录制，落盘前过滤 `Authorization` / `x-api-key`、`Bearer`、`sk-*`、URL 敏感查询参数及调用方传入的密钥串。
- 新增内置样本 `crates/kith-core/tests/fixtures/cassettes/read_file_turn.json` 与集成测试 `crates/kith-core/tests/cassette.rs`，覆盖离线回放完整工具轮次、录制脱敏校验与回放一致性；下一步 `K-036` 文档同步。

### K-032：read-before-write 校验与工具输出截断（`6ec3a0a`）

- `kith-tools` 新增会话级 `ReadTracker` 并挂入 `ToolContext`（`kith-core::SessionState` 持有并透传）：`ReadTool` 与新建文件后的 `WriteTool` 记录已读规范路径；`WriteTool` 覆盖既有未读文件及 `EditTool` 编辑未读文件时返回可恢复错误，提示先调用 `read`；新建不存在的文件仍直接允许。
- `BashTool` 按字符数截断至 30k 字符，`ReadTool` 默认上限 2000 行（并限制超长单行至 100k 字符）；超出上限时将完整输出写入系统临时目录（`kith-tool-output/`）并在截断提示中给出临时文件路径。
- 在 `read.rs`、`write.rs`、`edit.rs`、`bash.rs` 补充单元测试覆盖上述场景；下一步 `K-033` 录制 / 回放 provider 流量。

### K-031：实现 `grep` 工具（`b5a0625`）

- `kith-tools` 复用已在 `Cargo.lock` 中的 `regex`、`ignore` 和 `globset`，实现进程内正则搜索 `GrepTool`：支持单文件或目录 `path`、`glob` 过滤、`case_insensitive`、`.gitignore` 遵守、NUL 字节二进制文件跳过、单行截断及匹配数（默认 200）/字符数（30k）双上限截断。
- 在 `crates/kith-tools/src/builtin/grep.rs` 补充单元测试，覆盖正则、大小写、glob 过滤、`.gitignore`、二进制跳过、数量与字符上限及错误输入；下一步 `K-032` read-before-write 校验与工具输出截断。

### K-030：实现 `glob` 工具（`679f841`）

- `kith-tools` 引入已在 `Cargo.lock` 中的 `ignore` 与 `globset`，实现 `GlobTool`：遵守 `.gitignore`（含非 git 仓库目录）与 `.ignore`，跳过 `.git`，按修改时间倒序排列（相同时按路径字典序稳定排序），默认上限 500 条并支持可选 `limit` 参数与截断提示。
- 在 `crates/kith-tools/src/builtin/glob.rs` 补充单元测试，覆盖 `.gitignore` 过滤、mtime 排序、子目录匹配、数量上限截断及无效路径/模式处理；下一步 `K-031` 实现 `grep` 工具。

### K-029：Thinking 来源记录与跨模型过滤（`15f1ba0`）

- `kith-protocol::message` 新增 `ThinkingOrigin { provider, model }`，为 `ContentBlock::Thinking` 增加可选的 `origin`、`signature`、`encrypted` 字段（默认缺省且兼容旧 JSON 反序列化）。
- `kith-core` 在 `ProviderEvent` 增加 `ThinkingSignature` / `ThinkingEncrypted`，`Agent::commit_sample` 自动写入当前 `(provider, model)` 来源；`openai_compat::request` 仅在来源与目标 `(provider, model)` 完全一致时回放 `reasoning_content`，换模型或来源缺失时丢弃（DeepSeek 带工具场景仍按接口要求发送空字符串）。
- `compaction::compact` 在调用 `Summarizer` 前剥离 `Thinking` 块并跳过纯 thinking 消息，确保压缩摘要不混入 thinking。
- 补充序列化、跨模型过滤和压缩剥离测试，DeepSeek 回放测试全部通过；下一步 `K-030` 实现 `glob` 工具。

### K-028：Subagent 并发与结构化返回（`bb9b297`）

- `kith-core::subagent` 新增 `MAX_CONCURRENT_SUBAGENTS`（4）、`SubagentResult` 结构化返回类型（`child_session_id`、`summary`、`steps`、`tokens`、`stop_reason`），并在 `SubagentSpec` 增加可选 `max_tokens` 与 `max_wall_time`。
- `Agent` 支持同一 step 内多个 `task` 调用并发执行（受并发上限 4 约束，结果按模型顺序提交），为子会话传递步数、token 与墙钟预算；达到 token 或墙钟上限时先无工具总结再返回，且保持深度上限 1。
- 新增 `crates/kith-core/tests/subagents.rs` 覆盖并发上限、结构化返回与用量汇总、token 预算总结、墙钟预算总结和嵌套拦截；下一步 `K-029` Thinking 来源记录与跨模型过滤。

### K-027：压缩窗口、绝对上限与自身溢出重试（`d1c6c73`）

- `kith-core::compaction` 将未知模型窗口默认值改为 `UNKNOWN_CONTEXT_WINDOW`（64k），在 `CompactionPolicy` 与 `kith-protocol::profile::RunLimits` 新增可选 `compact_cap_tokens`（默认 `None`）。
- `SummarizeError` 区分 `ContextOverflow` 与 `Other`：`compact()` 遇到摘要请求溢出时从 `head` 最旧条目开始丢弃（成对跳过 `ToolUse`/`ToolResult` 避免孤立工具结果）并重试。
- `crates/kith-core/tests/compaction_loop.rs` 补充 64k 默认窗口、`compact_cap_tokens` 与自身溢出重试测试；下一步 `K-028` Subagent 并发与结构化返回。

### K-026：压缩使用真实 usage 与 mid-turn 检查（`75c289e`）

- `SessionState` 记录最近一次响应的 `last_input_tokens: Option<(u64, usize)>` 并提供 `estimated_context_tokens()`（真实 `input_tokens` 加新增消息估算）；`microcompact_measured` 同步扣减清理释放的估算 token，摘要压缩后重置锚点。
- 工具结果追加后增加 mid-turn 压缩检查；响应 `usage.input_tokens > window` 时识别为静默溢出，丢弃该次响应、强制压缩并重试一次。
- 新增 `crates/kith-core/tests/compaction_loop.rs` 覆盖 3 类场景；下一步 `K-027` 压缩窗口、上限与自身溢出重试。

### K-025：`PreToolUse` 改写参数与重评估（`993fd26`）

- `kith-plugin-api` 新增 `HookDecision::UpdateInput(Value)`；`kith-core` 在 `PreToolUse` 链路中按注册顺序传递改写后的参数，任一 hook 返回 `Block` 均优先拒绝。
- 参数被改写后强制重新执行 `Tool::assess` 与 `PermissionEngine::evaluate`（不跳过 `Deny` 或 `Ask`）；若原本可并发的只读工具在改写后风险升至非 R0，会先排空已准备的并发批再独占审批与执行；审计记录同步记录改写后的资源。
- `crates/kith-core/tests/hooks.rs` 新增 4 个集成测试，覆盖改写执行与审计、重评估触发 deny/ask、链式 hook 中 block 优先及并发候选风险升级；M1 批次 3 全部完成。

### K-024：hooks 接入主循环（`bcebd3c`）

- `kith-plugin-api` 为 `HookEvent` 新增 `PreStep`、`PostToolBatch`、`Stop` 三个生命周期事件。
- `kith-core` 在 `Agent` 中接入 `hooks: Vec<Arc<dyn Hook>>`，按顺序触发 `UserPromptSubmit`、`PreCompact`、`PreStep`（位于 `between_steps()` 阶段 4）、`PreToolUse`、`PostToolUse`、`PostToolBatch` 与 `Stop`；保持「只能收紧权限」，`Stop` 返回 `Block` 时注入反馈并继续下一步，`PostTool*` 的 `AddContext` 追加在 `ToolResult` 消息之后以维持配对邻接。
- 新增 `crates/kith-core/tests/hooks.rs` 覆盖 5 类场景；下一步 `K-025` `PreToolUse` 参数改写与重评估。

### K-023：Steering 三种形态与 SQLite 队列（`0b18aeb`）

- `kith-protocol` 新增 `QueuedKind`（`Steer` / `FollowUp`）与 `ClientCommand::SendNow`（「立即发送」）。
- `kith-core::session` 定义 `MessageQueue` trait 与内存实现 `MemoryMessageQueue`；`0001_init.sql` 新增 `session_queue` 表，`kith-store`（`Store` 与 `StoreHandle`）实现事务化的 `enqueue`、`drain_steer`（一次取出全部）、`pop_follow_up`（一次一条）与 `list_queued`。
- `Agent` 接入 `queue`，在 `between_steps()` 阶段 1 和 `EndTurn` 前注入全部 `steer`；新增 `send_now`、`run_turn_with_queue`、`drain_queued_turns`，使 `follow_up` 一条一个 turn、被中断的 turn 紧接着跑排队消息、「立即发送」先中断再优先执行。
- 新增 `crates/kith-store/tests/steering_queue.rs` 覆盖 5 类场景（含落盘重启恢复）；下一步 `K-024` hooks 接入主循环。

### K-022：拆分 `entries.seq` 与会话事件序号（`9c379b2`）

- `0001_init.sql` 新增 `sessions.last_event_seq` 与 `session_events(session_id, seq, ts, payload)` 表，使状态树序号（`entries.seq`）与 SSE 事件序号彻底拆分。
- `kith-store` 新增 `EventSequencer`、`last_event_seq`、`record_event`、`list_events_after`：`ItemDelta` 占用会话事件序号但不写入 `session_events`，仅持久事件落库并支持 `Last-Event-ID` 补发，重启后按 `last_event_seq` 续编。
- 同步更新 `docs/architecture.md` §2.2 和 §11.3，补充集成测试；下一步 `K-023` Steering 三种形态与 SQLite 队列。

### K-021：item 生命周期事件（`4548261`）

- `kith-protocol` 新增 `ItemId`、`EventDurability`（`Durable` / `Ephemeral`）、`ItemStart`、`ItemDelta`、`ItemDone`；`AgentEvent` 引入 `ItemStarted` / `ItemDelta` / `ItemCompleted` 并提供 `durability()` / `is_durable()` 分类（`ItemDelta` 为瞬时事件，其余为持久事件）。
- 迁移方案：仓库尚在 M2 前，同步迁移 `kith-core` 与全部测试消费者（原 `TextDelta`/`ThinkingDelta`/`ToolCallOutput` → `ItemDelta`，`ToolCallStarted`/`CompactionStarted`/`SubagentStarted` → `ItemStarted`，`MessageCommitted`/`ToolCallFinished`/`CompactionFinished`/`SubagentFinished` → `ItemCompleted`）。
- `kith-core` 为每条消息、工具调用、压缩与 subagent 分配一致的 `item_id`，补充生命周期配对测试；下一步 `K-022` 拆分 `entries.seq` 与事件序号。

### K-020：拒绝语义与 `StopReason::Denied`（`dd2f9ff`）

- `kith-protocol` 新增 `StopReason::Denied`。
- `kith-core` 区分人类无理由拒绝（`PermissionReply::Deny { reason: None }`）与带理由拒绝：无理由拒绝跳过同批剩余工具调用（保留 `tool_use`/`tool_result` 配对）、取消同批尚未执行的并发预授权调用，并以 `StopReason::Denied` 结束当前 turn；带理由拒绝、规则 deny 与分类器 block 仍作为错误 `tool_result` 返回并继续循环。
- 新增 `crates/kith-core/tests/deny_semantics.rs` 覆盖上述四类场景；下一步 `K-021` item 生命周期事件。

### K-019：`between_steps()` 固定顺序重构（`d6b2629`）

- `kith-core` 将 `Agent::run_turn` 的 step 边界检查抽出为 `between_steps()`，按 L1 固定顺序执行：取消检查与 steer 排空占位 → 步数与费用/token 预算检查 → 压缩检查 → `PreStep` hooks 占位。
- 不改变现有行为，所有测试原样通过；下一步 `K-020` 拒绝语义（L3）。

### K-018：Store 版 `ToolAudit`（`6e185c3`）

- `kith-store` 新增 `StoreToolAudit`（基于 `StoreHandle` 专用写线程的 FIFO 通道），实现 `kith_core::audit::ToolAudit`，将每次工具调用（allow 与 deny）写入 SQLite `tool_calls` 表。
- `kithd` 启动初始化流程接入 `reconcile_abandoned_tool_calls`，将上次崩溃遗留为 `started` 的记录标为 `abandoned`。
- 在 `crates/kith-store/tests/session_store.rs` 和 `crates/kithd/src/main.rs` 补充端到端集成测试，验证 allow/deny 落库与启动对账。
- M1 批次 2（`K-014`–`K-018`）全部完成，下一步进入 M1 批次 3（`K-019`）。

### K-017：未配对 `tool_use` 修复与启动时中断标记（`4fa8d55`）

- `kith-core::session` 新增 `repair_dangling_tool_uses()` 并接入 `rebuild_branch`：为缺失对应结果的 `ToolUse` 按模型顺序补齐 `"interrupted"` 错误 `ToolResult`，同时保留已落盘的工具结果，确保恢复后的历史满足 provider 配对要求。
- `0001_init.sql` 在 `sessions.status` 约束中加入 `interrupted`；`kith-store` 新增类型化 `SessionStatus`、`set_session_status` 与 `reconcile_interrupted_sessions`（将 `running` / `waiting_permission` 统一标为 `interrupted`）。
- `kithd` 启动时打开数据库并调用 `reconcile_interrupted_sessions`；在 `kith-core`、`kith-store` 和 `kithd` 补充单测与集成测试。
- 下一步：`K-018` Store 版 `ToolAudit` 及启动时 `reconcile_abandoned_tool_calls`。

### K-016：工具结果逐条落盘（`739a7f1`）

- `SessionState` 新增活跃分支指针 `leaf: Option<EntryId>`，`Agent` 接入可选 `store: Option<Arc<dyn SessionStore>>`；每个工具调用完成、被拒或取消后立刻作为独立 entry 写入 `SessionStore` 并更新 `leaf`。
- `kith-core::session` 新增 `merge_tool_results` 并接入 `rebuild_branch`：将连续的纯 `ToolResult` user 消息合并为一条 user 消息，并按前一条 assistant 消息的 `ToolUse` 顺序重排。
- `crates/kith-store/tests/session_store.rs` 新增端到端测试：验证并发工具乱序完成时按完成顺序逐条写库、加载与发给模型时按 `tool_use` 顺序合并，以及中途 `abort` 任务后已完成的结果仍保存在 SQLite。
- 下一步：`K-017` 加载时补齐未配对的 `tool_use` 与启动时标记中断的 turn。

### K-015：`SessionStore` 的 SQLite 实现（`38fd018`）

- `kith-core::session` 新增纯函数 `rebuild_branch`，从根到叶的 entry 路径重建模型消息列表，按最近一次 `Compaction { summary, first_kept }` 替换更早消息并跳过非消息条目。
- `kith-store` 新增 `session` 模块（`create_session`、`get_session`、`append_entry`、`load_branch_entries`、`load_branch`）和专用 OS 线程句柄 `StoreHandle`（`Clone + Send + Sync`，无界通道串行执行 SQLite 操作，避免阻塞 Tokio worker）。
- `StoreHandle` 实现 `kith_core::session::SessionStore`；新增集成测试 `crates/kith-store/tests/session_store.rs`，覆盖线性历史、分叉、单次/多次/空尾部压缩、会话隐私隔离及并发写入。
- 下一步：`K-016` 工具结果逐条落盘。

### K-014：只读工具并发执行（`f4e9a21`）

- `kith-core` 主循环实现 L2：同一 step 内按顺序分段，连续的 `ToolSpec.read_only && assess().risk == Risk::ReadOnly` 调用合并为并发批，其余调用（写工具、非 R0、未知工具、`task`）各自独占执行。
- 批内准备与审批按模型顺序串行执行（`AllowAlways` 规则立刻对同批后续调用生效）；获批的只读调用并发运行并共享取消令牌，取消时全部中止并记录审计状态 `Interrupted`；结果按模型顺序提交。
- `FakeProvider` 增加 `FakeOutcome::tools` 辅助方法；新增 `crates/kith-core/tests/tool_concurrency.rs` 覆盖混合批次、顺序提交、双条件判据、串行审批与取消中止。
- 下一步：`K-015` 实现 `SessionStore` 的 SQLite 版（采用专用写线程 `StoreHandle`，后续供 `K-018` 和 `kithd` 复用）。

### 计划与跟踪文档（`c877786`）

- 新增 `AGENTS.md`（接手指南）、`docs/plan/ROADMAP.md`、`docs/plan/TASKS.md`、`docs/plan/PROGRESS.md`。
- 里程碑拆成 M0–M5，共 111 个任务（`K-001`–`K-111`）；M0 的 13 个已完成，L12 的两个任务暂缓。
- 决定：计划和进度放在仓库里用 Markdown 维护，不用 GitHub Issues，这样谁拉下代码都能接上。
- 状态：草案，等 Johnny 确认；尚未推送。

### 研究文档推送，三边对齐（`9a03268`）

- 主循环调研文档推送到 GitHub，位于批次 1 之后。
- 对齐检查：GitHub、Johnny 的 Mac（`~/code/personal/kith`）、bot 电脑三边的 `main` 都在 `9a03268`，工作区干净。
- 决定：之后每次合并或推送，都把三边对齐。

### 批次 1 合并（`738a616`，PR #1）

- 内容：两层重试（L6）、主会话 200 步上限（L7）、token / 费用预算（到上限先让模型写总结再停）、`MaxTokens` 处理、离线 `FakeProvider` 和新增测试；12 个文件，+1125 / −93。
- 作者和提交者都是 Johnny 的 noreply 邮箱；用快进方式把 `main` 推到 `738a616`，PR 显示为已合并，临时分支已删除。
- 此时仓库还没有 CI，PR 上没有自动检查。

### 死循环防护（L12）暂缓

- 讨论了两层：工具层（重复调用）和思考层（thinking 阶段反复兜圈子：思考预算、流式重复检测、中止后降低思考力度重试）。
- Johnny 决定先不管，不写进主循环决策。任务 `K-110`、`K-111` 保留为 `blocked`。

### 主循环调研与 L1–L11 决定

- 浅克隆 Pi、Codex、OpenCode、Goose 的最新提交，加上 Claude Code 的官方文档，对比主循环；写成 `docs/research/agent-loop.md`（当时本地提交 `80845a1`，推送后是 `9a03268`）。
- Johnny 采纳了全部 11 条推荐（文档里叫 D1–D11，之后统一叫 L1–L11）。
- 实施顺序：重试和截断 → 工具并发和持久化 → steering 和 hooks。
- 验证方式：`FakeProvider` 离线回放，加上 DeepSeek 上的小型真实任务评测（成功率、步数、token）；评测还缺 API key。

### Justfile 与 Zed 任务

- 加入 Justfile（注释中英双语）和 `.zed/tasks.json`，Zed 任务都调用 just；配合 `rustfmt.toml` 做全仓库格式化，提交为 `c7b8762`。
- `just ci` = fmt-check + lint + test + check-desktop + check-wasm，提交前必须通过。

### 建 GitHub 仓库

- 建了私有仓库 `johnny0x38e/kith`；`main` 当时在 `9cad887`。
- 历史重写：所有提交的作者和提交者都统一为 Johnny 的 noreply 邮箱。
- 本地仓库跟踪 `origin/main`；Johnny 把代码拉到了 Mac 的 `~/code/personal/kith`。

### 改名 Hestor → Kith（`9cad887`）

- 项目、crate（`kith-*`）、命令（`kith`、`kithd`）、数据目录（`~/.kith`）、文档全部更名。
- 决定：用 Kith，接受已知的重名情况（crates.io 上 `kith` 已被占用，另有几个同名的小产品）。备选 Oikos（商标冲突）和 Penates（已有同类产品）更差。
- 官网域名的想法：`kithai.com` 已被别人注册，`kithai.dev`、`kithai.app` 当时未注册。

## 2026-12-06

### M0 基础

- 初版架构文档和 Cargo workspace 骨架（`4866444`）：HTTP/JSON + SSE、SQLite、插件分层、风险级别 R0–R3、里程碑、开放问题 Q1–Q16。
- 固定工具链 1.100.1，加 `rustfmt.toml`（`4eb7334`）；在 Linux 上验证 GPUI 桌面端和 WASM 都能编译。
- OpenAI-compatible 与 DeepSeek 流式 provider（`f271dda`）；Anthropic 未实现。
- 数据模型：Workspace / User / Profile、三层记忆、模板、审计、`personal` 工作区（`7abf314`、`1d49819`、`e2da692`），`docs/data-model.md` 记录决定 D1–D10。
- `ToolAudit`（`e1dd2b3`）；`kith-i18n` crate，首批 zh-CN + en（`02a2fc9`）。
- 桌面端 UI 原型，用假数据（`7e81015`）。
- 以上在分支上完成，合并为 `807b5a3`（当时项目名为 Hestor）。
