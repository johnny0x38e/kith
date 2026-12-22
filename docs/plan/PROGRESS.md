# Kith 进度日志

> 最新的在最上面。每完成一项工作，在顶部加一条：日期、做了什么、做了哪些决定、下一步。
> 接手先读下面的「当前状态」（不超过 10 行的现状，不放已完成任务清单），再看 [`TASKS.md`](TASKS.md)。本文只留最近两天的日志，更早的按日期段原文移到 `archive/`：[2026-12-17](archive/PROGRESS-2026-12-17.md)、[2026-12-16](archive/PROGRESS-2026-12-16.md)、[2026-12-09 至 2026-12-15](archive/PROGRESS-2026-12-09_15.md)、[2026-12-06 至 2026-12-08](archive/PROGRESS-2026-12-06_08.md)。日志里的章节引用是写日志时的编号，之后 ROADMAP 和 architecture 做过重排，不再逐条回改。时间用 Asia/Singapore（UTC+8）。

## 当前状态（2026-12-22）

**在哪里**

- 方向和里程碑见 [ROADMAP](ROADMAP.md)，任务统计见 [TASKS](TASKS.md)，组件现状见 [architecture §20](../architecture.md#20-组件一览现状目标与任务)。M4 进行中。
- 最新预发布版是 [v0.1.0-alpha.8](https://github.com/johnny0x38e/kith/releases/tag/v0.1.0-alpha.8)（Desktop 多服务与按服务侧栏、本机远程入口开关、归档管理、后台压缩、设置说明与侧栏折叠、文件检查点与历史分叉弹窗）。之后的改动记在 `CHANGELOG.md` 的 `## [Unreleased]`。

**下一步**

1. 按 K-238 推进。K-213 与 K-179 排在「后续 / 排期未定」。

**阻塞**：没有。

---

## 2026-12-22

### 完成并归档 K-241

- **K-241**（`4ebee94`）：对话消息可复制原文；助手回复按保存的 Markdown 文本复制。引用会把消息按行加上 `>` 后写入输入框，并保留已有草稿。同一提交还合入了回合文件比较、对话详细/简洁展示和回合统计。合并后 `just ci` 通过。同步更新 `architecture.md` §14.3 与 §20。
- K-241 移入[归档](archive/TASKS-done.md)。统计：共 265 个，done 206，doing 0，todo 40，blocked 8，canceled 11。
- 下一步：按 K-238 推进。

### 完成并归档 K-212

- **K-212**（`79079b7`）：新增会话产物记录，覆盖 `edit` / `write`、`shell` 与插件生成的文件，以及对话中的链接。左侧 Artifacts 页汇总全部会话，对话内和右侧面板显示当前会话或本项目产物；本机可外开文件、在文件夹中显示并进入所属会话，Web 与远程连接提供预览和下载。中文界面保持 Artifacts 这一名称。空列表改用 GPUI Kit `Empty`，圆角、tooltip 和 placeholder 按现有界面尺度统一。`just ci` 全部通过。同步更新 `CHANGELOG.md`、`architecture.md` §14.3 与 §20、`design.md`、`data-model.md` 与 `reference.md`。
- K-212 移入[归档](archive/TASKS-done.md)。统计：共 265 个，done 205，doing 0，todo 41，blocked 8，canceled 11。
- 下一步：按 K-238 推进。

### K-212 Artifacts 验收反馈

- 按 Johnny 验收意见改 Artifacts：中文侧栏和页面标题保持 Artifacts；「打开所属会话」不再被整行点击抢走，改为真正进入该会话；本机增加「在文件夹中显示」，用系统文件管理器打开产物所在目录；聚合页、右侧列表和对话内条目按现有列表与设置页样式重排。
- 空列表和空面板改为 GPUI Kit `Empty` 占位：右侧 Artifacts / 变更 / 任务 / 文件、聚合页、设置卡片、命令面板、模型选择、会话对话框和远程目录选择都换成图标加短标题，不再用手写说明句。
- 文档更新了 `CHANGELOG.md`、`architecture.md` §14.3 与 `design.md`。验证尚未跑，等 Johnny 选择在 Mac、Fedora 或自行执行。
- 圆角收成按用途选用的角色常量：标签 4px，控件和列表行 8px，卡片、浮层、对话框和气泡 12px。视图不再为同一数值保留多组别名。同步更新 `design.md`、`AGENTS.md`、`CHANGELOG.md` 与 `architecture.md`。
- 所有 tooltip 统一为 Kith 说明样式（12px、次要文字色）。按钮和复制控件不再使用 GPUI Kit 默认 tooltip。同步更新 `design.md` 与 `CHANGELOG.md`。
- 输入框 placeholder 统一改用 `text-faint`。gpui-kit 用 `muted.foreground` 画占位文字，启动和换主题后把它调成最弱文字色；界面里的次要文字改读 `text_muted`，避免一起变浅。同步更新 `design.md` 与 `CHANGELOG.md`。

### 完成并归档 K-239

- **K-239**（`dddeed1`）：在 `kith-paths` 新增 `strip_verbatim_prefix`，剥离 Windows 盘符与 UNC 路径的 `\\?\`（及 `//?/`）扩展路径前缀，并接入 `kith-tools` 的 `shell`、`kith-sandbox` 的 `plan` / Windows 受限进程启动、`kith-core` 的 `checkpoint`、`kithd` 的 `git` 与插件/MCP 子进程工作目录；补充盘符、UNC、混合斜杠和边界单元测试；`just ci` 全部通过。同步更新 `CHANGELOG.md` 与 `architecture.md` §20。
- K-239 移入[归档](archive/TASKS-done.md)。统计：共 265 个，done 204，doing 0，todo 42，blocked 8，canceled 11。
- 下一步：按 K-238 → K-212 推进。

### 归档 K-246、K-247、K-078 与 K-183

- Johnny 确认 K-246（桌面端一键打开 Web 端与快速登录链接）、K-247（Tailscale 跨网与公网访问集成）与 K-078（PWA 静态壳与独立移动端外壳）均验收通过，连同此前已实现的 K-183（Web 端文件树与文件预览读取接口）一并移入[归档](archive/TASKS-done.md)，对应实现提交 `ff3cc63`、`c5c167b`、`e5cee74`。
- 同步更新 `TASKS.md`、`ROADMAP.md` §0.3 和 `architecture.md` §20。统计：共 265 个，done 203，doing 0，todo 43，blocked 8，canceled 11。
- 下一步：按 K-238 → K-239 → K-212 推进。

### K-078 PWA 与移动端布局、MCP/Skill 体验改进与石英主题

- **PWA 与独立移动端布局（K-078，doing）**：新增 `manifest.webmanifest`、PWA 图标与手写静态 `sw.js`（仅缓存静态壳，严格绕过 `/v1/*` 与 SSE）；视口 `< 768px` 切换至独立的 `crates/kith-ui/src/mobile/` 外壳（单行顶栏、抽屉式会话与右侧栏、可展开紧凑输入栏、两段式设置页），不与桌面 Web 强耦合；修复 iOS Safari 独立 PWA 顶部渐进模糊、键盘收起与图标显示。剩余 Web Push 长任务推送与 K-118 真机输入法验证。
- **MCP 与 Skill 体验改进**：全局 `~/.kith/mcp.json` 服务默认启用且默认 `load = "eager"`（保留显式 `"load": "on_demand"` + `"description"` 选项，项目 `.kith/mcp.json` 仍默认关闭）；`headers`/`env` 保存与解析时拒绝明文令牌与空白字符；设置页展示插件启动报错；强化 `# Available Skills` 系统提示词。工具粒度自动按需检索记为 `K-257`。
- **新主题与测试修复**：新增第 5 套应用主题 `Quartz`（石英，纯白浅色 + 深岩暗色）；修复 `services.rs` clippy 告警及 `i18n_keys` 测试里的未使用旧 key 与元素 ID 误判。
- 测试验证与 CI 通过。统计：共 265 个，done 199，doing 3，todo 44，blocked 8，canceled 11。

## 2026-12-21

### K-246 与 K-247 实现，待验证

- K-246 接入两分钟一次性登录码、Web 自动登录、桌面端服务菜单与 `kith web`；局域网和 Tailscale 地址均可生成快速登录链接和二维码。本机管理权限遵循 [auth.md](../auth.md)。
- K-247 在「远程访问」页接入 Tailscale 状态查询和 Serve/Funnel 切换，局域网监听独立控制；共用 Web 登录流程，保留已有服务配置。
- 根据 Johnny 的使用反馈，修正 Web 登录脚本，完善登录状态、超时恢复和资源缓存；桌面端与 Web 的左下角及设置页服务卡片共用渲染，Web 读取所连服务的系统和版本信息。
- Johnny 要求检查 Web 与 Desktop 的视图分支。Web 接入现有 `/v1/browse` 接口，共用目录选择弹窗、文件树、文本预览和工具调用差异读取；合并会话及项目菜单回调、远程访问只读卡片和已登录 ChatGPT 的账户操作区。
- 根据 Johnny 在 iPhone Chrome 经 Tailscale 设备 IP（HTTP）登录后的反馈，Web 增加 WASM 下载进度、加载阶段超时及图形窗口就绪检查；HTTP 环境直接使用 WebGL2。
- Johnny 选择自行执行格式化、构建和测试，待验证后归档。统计：共 264 个，done 199，doing 2，todo 44，blocked 8，canceled 11。

### K-246 与 K-247 提前执行

- Johnny 决定将 K-246（桌面端一键打开 Web 端与快速登录链接）和 K-247（Tailscale 跨网与公网访问集成）移到近期执行队列最前面，先实现 K-246，再接入 K-247，同批交付。两项任务共用「远程访问」页的访问地址、快速登录链接和二维码，完成后继续 K-238。

### 完成 K-236、K-237 与 K-253

- **K-236**：`kithd` 将 `/v1/auth/devices*`、`/v1/auth/password` 和 `/v1/remote` 严格限制为本机 daemon token 及由其换取的 `Local` 浏览器会话；`kith_dev_` 设备令牌、派生浏览器会话与口令会话均返回 `403 Forbidden`（含经 `127.0.0.1` 反向代理的场景），日常操控与普通设置权限不受影响。
- **K-237**：设置侧栏分为上段「应用」（通用、外观、内容预览、桌面端服务列表）、带 OS 图标与状态点的「当前服务」卡片（多服务时可在设置内直接切换）、下段当前服务四组（模型与用量、项目管理、工具与扩展、安全与访问）及底部「关于」；`busy_mode` 从 `config.toml` 迁回客户端本地界面偏好；本地「远程访问」页支持设置与清除 Web 口令，非本机凭据下整页只读且不再向全局连接状态泄露 `403` 错误。
- **K-253 与体验优化**：设置改为占满整个窗口的完整页面（左栏宽 240 px），打开期间隐藏左右侧栏与命令面板、离开后恢复原开合状态并支持页内打开弹窗；远程「添加项目」改为独立目录浏览弹窗（默认隐藏点目录、左对齐带图标行、回车跳转）；修复已连接空服务在侧栏左下角状态点仍为灰色的问题。
- Johnny 确认测试与 `just ci` 通过，代码提交 `2e738df`。K-236、K-237 与 K-253 原文移入[归档](archive/TASKS-done.md)，同步 `architecture.md`、`auth.md`、`data-model.md`、`design.md`、`reference.md`、`usage.md`、`web.md` 与中英 `CHANGELOG.md`。统计：共 264 个，done 199，doing 0，todo 46，blocked 8，canceled 11。

### 完成 K-254 和设置界面调整

- 全局和项目 MCP 服务器可在设置页查看、添加、编辑、删除和开关；项目可覆盖全局服务器的开关。配置保存前校验并检查文件是否已变化，使用临时文件替换。MCP 和插件卡片显示已启用数与总数，MCP 不再重复出现在插件页。
- 设置中的单选控件、远程访问协议、密钥状态和对话权限提示已调整；主题配色与应用图标保留可视化选择。Johnny 确认 `just ci` 通过，代码提交 `130284c`。K-254 原文移入[归档](archive/TASKS-done.md)。统计：共 264 个，done 196，doing 0，todo 49，blocked 8，canceled 11。

### K-256 归档；K-254 开工

- K-256 已提交 `eef8069`，Johnny 确认 `just ci` 通过；任务原文移入[归档](archive/TASKS-done.md)。K-254 改为 doing。统计：共 264 个，done 195，doing 1，todo 49，blocked 8，canceled 11。
- K-254 已接入全局和项目 MCP 设置、配置读写接口及客户端：表单可选择 stdio、HTTP 或 SSE，保存前校验并检查文件是否已变化，用临时文件替换；项目可覆盖全局服务开关。

### K-255 与 K-252 归档；K-256 开工

- K-255（合并编码与办公模式）的代码已在 `9ed3c36` 提交，本次补计划文档收尾；K-252（`owner_` / `single_owner` 命名清理、`permission_rules.owner_id` → `scope_id`、`OwnerConfig` → `Config`）核对后由 Johnny 确认 `just ci` 通过并提交 `cd0acd4`，改名不改行为，`0001_init.sql` 原地改。两项原文移入[归档](archive/TASKS-done.md)。
- Johnny 决定技能与插件开关不再用三态：全局页和项目页都改为二态开关，开关显示生效值，拨到与继承值不同的值写覆盖、拨回继承值即清除覆盖（回到跟随上一层）；技能默认开、插件默认关不变，`builtin.memory` 保持由记忆配置控制。全局技能发现加扫 `~/.claude/skills` 与 `~/.agents/skills`（优先级 `~/.claude` < `~/.agents` < `<KITH_HOME>/skills`，项目层更高）。新增 K-256 插在队列最前。统计：共 264 个，done 194，doing 1，todo 50，blocked 8，canceled 11。

### 完成 K-158g；K-255 与 K-252 紧急插队

- K-158g 新增 `skill_overrides` 存储和全局 / 项目 skills API、CLI 开关；每个 turn 按生效插件重建 skills 目录并过滤关闭项；插件可自带 `skills/` 目录；设置页接入全局与项目 skill 开关。Johnny 确认验证通过，原文移入[归档](archive/TASKS-done.md)，实现提交 `adc11a9`。`CHANGELOG.md` 的 `## [Unreleased]` 补了中英三条；`docs/architecture.md` §9.5、§9.7 和 §20，`docs/data-model.md` §8，`docs/reference.md` 的新路由与 `kith skill` 命令，`docs/usage.md` 的设置一节都已同步。
- Johnny 决定合并「编码」和「办公」两个工作模式，新增 K-255 排在近期执行队列最前，与从「后续 / 排期未定」移入队列的 K-252 同批：同一个 PR 两个提交，先 K-255 后 K-252，各自可独立 review / bisect 并各自通过 `just ci`。开始 K-255 前先和 Johnny 确认四条替代设计，已写进 K-255 备注：办公插件默认关闭的替代机制（建议 manifest 加 `default_enabled`）、系统提示词与办公语境的归属、无项目会话的默认工作目录、界面和 CLI 里工作模式入口的清理范围。统计：共 263 个，done 192，doing 0，todo 52，blocked 8，canceled 11。

### 补充体验与能力路线任务

- 新增 K-240 至 K-251 共 12 项任务：记忆更新与确认机制（K-240）、消息引用与拷贝（K-241）、缓存率统计与上下文构成拆解（K-242）、LSP 集成与实时诊断（K-243）、敏感信息脱敏（K-244）、codemode 模式（K-245）、桌面端一键打开 Web 端与快速登录链接（K-246）、Tailscale 跨网与公网访问集成（K-247）、SSH 远程安装 `kithd` 与自动配对（K-248）、CLI TUI 升级（K-249）、技能/MCP/插件市场（K-250）与 Kith 官网（K-251）。
- 从暂缓解出 K-110、K-111（Agent 死循环护栏）和 K-147（扩充为会话与消息导出），并扩充 K-078（PWA 移动端体验范围）。`TASKS.md` 的「后续 / 排期未定」已按体验感与紧迫感重排。统计：共 259 个，done 191，doing 0，todo 49，blocked 8，canceled 11。
- Johnny 决定去掉单用户化重构遗留的 `owner_` / `single_owner` 命名，新增 K-252（放在「后续 / 排期未定」末尾），并把 `permission_rules.owner_id` 改为 `scope_id` 纳入范围；Johnny 决定把 `owner_config` 改为 `config`，一并纳入 K-252。统计：共 260 个，done 191，doing 0，todo 50，blocked 8，canceled 11。
- Johnny 决定：口令登录和设备令牌登录之后，对这台 `kithd` 的日常操控和设置里的权限控制保持一致，都不能管理设备令牌和 owner 口令。本机浏览器应当像桌面端一样默认连接本机 `kithd`；由本机桌面端或 `kith` 带一次性登录码打开时，会话记为 `Local`，可以管理「远程访问」。在浏览器里手动输入口令或设备令牌，即使浏览器在这台机器上，也不能管理。已写入 K-236、K-246 和 [ROADMAP §2.20](ROADMAP.md#220-设置侧栏与远程访问管理边界2026-12-20johnny-决定)，并取消原先只给口令登录会话管理 owner 口令的例外。
- Johnny 决定 owner 口令的设置也要能在客户端管理。ROADMAP §2.20 已写本机「远程访问」页包含 owner 口令，但 K-237 原先没写设置和清除控件；现已补进 K-237。
- 新增独立鉴权文档 [`docs/auth.md`](../auth.md)，汇总本机 daemon token、设备令牌、owner 口令、浏览器会话和各客户端所用凭据，区分现状与已决定、尚未实现的管理权限边界；architecture、web、data-model、reference、README 和 AGENTS.md 加了指向它的链接。
- Johnny 决定：远程访问开关和重启后自动打开远程访问的开关，也只允许本机这边操作。`GET` / `PUT /v1/remote` 纳入 K-236，与设备令牌、口令的管理用同一套凭据规则。同一接口上的 HTTP/HTTPS 一并收口。已写入 K-236、ROADMAP §2.20 和 `docs/auth.md`。
- Johnny 决定：口令登录和设备令牌登录时，「远程访问」整页都不允许操作，不只限制远程访问开关、重启后恢复、口令或设备令牌中的某几项。已写入 K-236、K-237、ROADMAP §2.20 和 `docs/auth.md`。
- Johnny 决定：非本机时，「远程访问」页除了提示当前所在的服务，可以提供切回本机的快捷操作。桌面端连远程服务时原本就有这个按钮。口令登录和设备令牌登录时，有本机服务可切才提供；没有则只显示提示。已写入 K-237、ROADMAP §2.20 和 `docs/auth.md`。
- Johnny 决定把设置弹窗改为完整页面，避免以后内容变多时出现二级弹窗。新增 K-253，依赖 K-237，放在「后续 / 排期未定」中 K-252 之前。统计：共 261 个，done 191，doing 0，todo 51，blocked 8，canceled 11。
- Johnny 同意 K-253，并补充：完整设置页不受左右侧栏和命令面板影响。已写入 K-253：打开后占满整个窗口，这三者都不显示，也不挤占或盖住设置页；离开后左右侧栏恢复进入前的开合状态。
- Johnny 确认之前说的「MCP 和技能的管理」就是 skills 和 MCP，并要求写入顺序、清理重复表述。近期执行队列改为 K-158g → K-254 → K-236 → K-237 → K-253 → K-238 → K-239 → K-212 → K-223 → K-090 → K-181 → K-180。新增 K-254「MCP 配置」，排在 K-158g 之后。K-253 从「后续 / 排期未定」移入队列，紧接 K-237。K-236 备注和上方「下一步」里没有编号的「MCP 和技能的管理」改为这两个任务。K-237、ROADMAP §2.20 和 `docs/auth.md` 里重复的「远程访问」整页限制和切回本机说明已合并。统计：共 262 个，done 191，doing 0，todo 52，blocked 8，canceled 11。

## 2026-12-20

### 验收归档与后续任务

- Johnny 确认 K-216–K-222、K-224–K-226 共 10 项没有问题，均改为 `done` 并原文移入 [归档](archive/TASKS-done.md)。实现提交：K-216–K-220 在 `dd82e41`，K-221、K-222、K-224、K-225 在 `deb6dd0`，K-226 在 `5336448`。
- [ROADMAP §2.20](ROADMAP.md#220-设置侧栏与远程访问管理边界2026-12-20johnny-决定) 记录 `kithd` 认证权限边界、设置侧栏命名与分组，以及连接远程 `kithd` 时的「远程访问」页；[§2.8](ROADMAP.md#28-安装包) 补充 macOS 安装 `kith` 命令行工具和 Server 安装脚本的交互引导。[multi-service.md](multi-service.md) 改为设备授权和 owner 口令只能在该 `kithd` 所在机器上管理。
- 新增 K-236 `kithd` 认证权限收口、K-237 设置侧栏重构与 `busy_mode` 迁回本地、K-238 macOS CLI 接入与 Server 交互式安装，以及 K-239 Windows 扩展路径导致 `cmd.exe` 切换工作目录（实测 Windows Server 2022 时发现）。统计：共 247 个，done 191，doing 0，todo 34。
- `TASKS.md` 改为按执行顺序从上到下排列（近期执行队列 10 项 → 后续/排期未定 24 项 → 暂缓 → 已取消）。

## 2026-12-19

### 发布 v0.1.0-alpha.8

- 版本 0.1.0-alpha.8（`Cargo.toml` 已是该版本）；`CHANGELOG.md` 把 `## [Unreleased]` 的内容移入 `## [v0.1.0-alpha.8] - 2026-12-19`，并写入各平台 Desktop 与 Server 安装包说明。
- 包含 Desktop 多服务与按服务侧栏、本机远程入口开关与设备撤销、归档管理、后台压缩与结果提示、设置说明收进 tooltip、侧栏「会话 / 项目」折叠、新建会话跟随当前项目、文件检查点与历史分叉弹窗重做，以及 `GET /v1/version` 的 `os_id` 和 `os`。
- `just ci` 已通过（2026-12-19）。下一步：用 `v0.1.0-alpha.8` 的安装包做 Windows 验收（K-224、K-216–K-222）。

### 归档管理

- 会话汇总流不再包含已归档会话，重启后侧栏不会再冒出归档会话。「设置 → 项目管理 → 归档」可按项目查看已归档会话，显示归档时间，并支持取消归档和删除。`just ci` 已通过（2026-12-19）。

### 会话行悬停提示

- 侧栏会话行悬停时，压缩、运行、等待审批或等待回答会提示对应活动；没有活动时提示完整会话标题。`just ci` 已通过（2026-12-19）。

### 压缩上下文状态

- 右键「压缩上下文」后，被压缩会话在侧栏标题前显示转圈，当前打开另一个会话时也能看到。压缩改到后台，不再挡住打开其他会话。压缩当前会话时，输入框上方同时显示正在压缩和用时。结束后写出 token 变化、没有可压缩历史或失败原因。会话行的运行和待审批图标也改到标题前。`just ci` 已通过（2026-12-19）。

### 弹窗会话标题

- 文件检查点和历史分叉弹窗里，当前会话标题改成浅底条，左侧标「会话」。`just ci` 已通过（2026-12-19）。

### 新建会话字号

- 侧栏「新建会话」改用与服务菜单「管理连接…」相同的 `text_sm()`，默认界面字号下是 14px。「管理连接…」保持菜单默认样式。`just ci` 已通过（2026-12-19）。

### 标题和空状态字号

- 弹窗标题为 15px 半粗，代码用 `text_dialog_title()`。设置页标题和会话标题为 14px 中等字重，代码用 `text_title()`。无内容占位统一为 13px 次要文字，代码用 `text_empty()`。`just ci` 已通过（2026-12-19）。

### 历史节点分叉弹窗

- 从历史节点分叉只列出用户提问。新会话复制该提问之前的历史，原文放回输入框。文件不随这次分叉回退。`just ci` 已通过（2026-12-19）。

### 文件检查点弹窗

- 文件检查点弹窗把每个检查点做成默认折叠的面板，标题用该轮消息，展开后列出文件。会话标题与列表之间留出间距。`just ci` 已通过（2026-12-19）。

### 右键弹窗间距和按钮

- 会话和项目右键打开的弹窗，标题和内容之间改为 12px。底部操作按钮统一为 30px，与设置页控件一致。`just ci` 已通过（2026-12-19）。

### 侧栏服务卡片圆角

- 左下角服务卡片改用 12px 卡片圆角。旁边的设置按钮保持 8px 控件圆角。`just ci` 已通过（2026-12-19）。

### 无项目会话的名称

- 侧栏把没有项目的会话列在「会话」下。草稿页下拉和标题栏显示「无项目会话」。`just ci` 已通过（2026-12-19）。

### 侧栏分隔线

- macOS 上侧栏和对话区之间平时不画竖线，悬停或拖动时仍显示拖动手柄。`just ci` 已通过（2026-12-19）。

### 侧栏顶部左对齐

- 品牌标识和「新建会话」的左缘改回与「Kith 空间」「项目」文字对齐。`just ci` 已通过（2026-12-19）。

### 新建会话跟随当前项目

- 侧栏顶部「新建会话」不再一律建在「Kith 空间」。当前会话属于某个项目时，新会话建在该项目下；草稿页或当前会话在「Kith 空间」时，仍建在「Kith 空间」。`just ci` 已通过（2026-12-19）。

### 侧栏 Kith 空间

- 「Kith 空间」移到「项目」上方。两行都可以展开和折叠，行高加到 36，字号改为 14。名称右侧有折叠箭头，悬停时不铺整行底色。「添加项目」改用 folder-plus-corner 图标。项目行去掉「更多」按钮，相关操作留在右键菜单。折叠「项目」会收起全部项目；单个项目仍可单独折叠。Kith 空间折叠时右侧汇总运行中和待审批数量。`just ci` 已通过（2026-12-19）。

### 设置说明与多服务侧栏

- 设置页只给需要补充的选项保留信息图标 tooltip，样式与默认权限模式说明一致；界面语言、对话宽度、主题配色、字号、编辑器主题、换行和变更标记不再显示说明。「软换行」改为「换行」，「代码变更标记」改为「变更标记」。
- 侧栏只显示当前服务的项目和会话，底部切换后列表刷新。其他服务的待审批、连接失败和会话出错在左下角提示卡片里，点击后切到该服务。会话标题不再重复服务名。左下角直接显示当前服务卡片，菜单用同一张卡片；加大的圆形头像框里放彩色操作系统标识。卡片两行：服务名和 `kithd` 版本。行高加大了一些。本机服务仍按系统显示为「这台 Mac」「这台 PC」或「这台电脑」。设置里的「电脑」改为「设备」，远程设备卡片标题为「让其他设备连接我」。悬停时 tooltip 第一行是完整地址，第二行是操作系统名称。`just ci` 已通过（2026-12-19）。

### 多服务与多客户端验收（K-235）

- 本机加远程服务的 Desktop 切换、离线恢复、同时操作、本机远程入口和设备撤销已验收通过。Web 仍是一个页面连一台 `kithd`。
- 使用说明和远程连接步骤已按当前设置页改过。下一步：发 `v0.1.0-alpha.8` 后做 Windows 验收。

### 远程入口关闭与候选地址复制

- 关闭 HTTP 远程入口时不再等待已有连接自己结束，事件流或未完成的请求会立刻断开。设置页开关先跟上点击，失败后再读回实际状态。
- 候选地址改为逐条列出，每条带复制按钮。验证已通过。下一步：K-235。

### 本机远程入口开关（K-232）

- 本机 `kithd` 始终在回环地址提供 HTTP。远程入口由独立开关控制，默认关闭；重启后默认不恢复，可另开「重启后恢复」。远程入口可选 HTTPS 或 HTTP，选 HTTP 时提示明文风险。关闭入口会断开该入口上的已有连接。SSH 隧道和反向代理不受此开关控制。
- 「设置 → 服务器连接」的本机服务显示开关、候选地址，并可进入设备令牌管理。验证已通过。下一步：K-235。

### 撤销设备时关闭派生会话和事件流（K-233）

- 浏览器用设备令牌换取的会话会记下该设备。撤销设备后，令牌、这些会话和仍打开的事件流一并失效；其他设备、本机 token 和口令登录不受影响。
- 验证已通过。下一步：K-232。

### Desktop 多服务：连接档案、界面偏好、并行路由与按服务展示（K-227–K-230、K-234）

- 确认 Desktop 一对多直连多台 `kithd`，Web 仍是一个页面连一台服务。设计见 [multi-service.md](multi-service.md)。
- Desktop 可保存多台远程服务，同时保持连接；界面偏好改存本机。侧栏按服务分组展示项目和会话，切回某台服务时恢复其打开的会话、标签页和草稿。会话标题标明当前服务。前台和后台的会话列表都走 `GET /v1/events`。
- Fedora 上 `just ci` 与 `cargo test -p kith-ui --features gpui` 通过。下一步：K-233。

## 2026-12-18

### README 重构与文档拆分

- README 只留简介、安装、快速上手、先决条件与启动、配置 API key、`kith` 常用命令和文档索引（194 → 129 行）。界面操作说明新建为 [`docs/usage.md`](../usage.md)，本地构建与打包排错新建为 [`docs/packaging.md`](../packaging.md)，[`AGENTS.md`](../../AGENTS.md) §4 文档地图同步补这两行。
- 修掉 README 里的错误和重复：预发布迁移从「指定新的 `KITH_HOME`」改为 `KITH_DATA_HOME`（数据库在 `<KITH_DATA_HOME>/database/`，只改 `KITH_HOME` 移不走），API key 和令牌路径改用 `<KITH_HOME>` 表示，模型页按钮名由不存在的「保存提供方」改为实际的「保存」；合并重复两遍的预发布不迁移、`kith doctor`、覆盖安装停 `kithd` 和 `wasm-bindgen` 安装步骤。
- 同步中英 `CHANGELOG.md` 的 `## [Unreleased]`。

### 提交与验收

- `deb6dd0` 一次性提交 102 个文件（+5561/−2000）并推到 `main`：用户目录与数据目录拆分、CLI 分层帮助与服务管理、Windows 沙箱与解释器选择、桌面草稿页与输入框托盘、核心提示词本地化、移除记忆复核流程、模型选择器信息与打包改进。
- K-088 真实模型验收通过：Johnny 用真实账号在 Auto 模式下验证按回合选模型，未发现问题，Auto 分类器相关任务解除阻塞。
- `just ci` 在 Mac 上通过，上面三项「待运行格式化、lint、测试与桌面/WASM 检查」已结清。带 Windows/macOS 安装包实测要求的验收项仍等 `v0.1.0-alpha.8` 的包。

### Agent 核心提示词修复与优化

- 修复 `kithd` 未接入 `kith-i18n` `prompt-core-system` 的问题，重写中英 `prompts.ftl` 核心与工作模式提示词，移除多用户时代遗留表述，明确工具选择优先级、并行只读调用、验证诚实性、破坏性操作确认、`todo`/`ask_user`/`task` 使用边界与防提示注入规则。
- `kith-core` 新增 `render_environment_block` 与系统提示词末尾的 `environment` 段（OS、UTC 日期、工作目录、项目范围与沙箱状态），由 `kithd` 每回合注入并随子代理继承，同时进入 `GET /v1/sessions/{id}/context`。
- 强化内置 `explore`/`general` 子代理提示词，并细化 `edit`、`shell`、`todo` 和 `task` 的工具描述。新增 `kith-core` 环境块单元测试与 `kithd` 会话系统提示词断言，同步 [architecture](../architecture.md) 和中英 `CHANGELOG.md`。
- 已在 Mac 上通过 `just ci`（2026-12-18）。

### 覆盖安装与本机版本切换

- `kithd` 新增 `--version` / `-V` 参数，并在 `packaging/package.sh` 的冒烟测试中校验。
- `kith-desktop` 启动探测本机 `kithd` 时读取 `/v1/version`，版本与桌面端不一致时先通过 `GET /v1/sessions`（新增 `running_sessions` 字段，并兼容按状态扫描）确认当前没有运行中会话，再停掉旧本机 `kithd`（优先用户服务，其次 `<data>/run/kithd.pid`）并拉起新版；有运行中会话、无法确认或连接远程服务时不重启。「设置 → 关于」同时显示客户端版本与已连接的 `kithd` 版本。
- `packaging/windows/kith.iss`、`packaging/install.ps1` 和 `packaging/install.sh` 在覆盖替换文件前先停止该安装目录中的 `kithd`，原为用户服务运行时覆盖完成后自动重新启动。同步 [README](../../README.md)、[reference](../reference.md) 和中英 `CHANGELOG.md`。
- 已在 Mac 上通过 `just ci`（2026-12-18）。

### 启动草稿页与输入框上下托盘（K-225）

- 未选中已有会话或点击新建会话时进入草稿态，主区把欢迎语和输入框整体垂直居中；输入框外框下方附着项目切换（含无项目和添加项目入口）与选中 Git 项目时的只读当前分支（新增 `GET /v1/projects/{id}/git-status`），发出首条消息时按所选项目、工作模式、权限模式和模型创建会话并隐藏底栏。本机与远程服务切换留在侧栏底部。
- 对话中输入框外框上方承载「消息」「待办」「任务」（运行中子任务）托盘：单类不显示标签栏，仅待办时默认折叠显示进度（如 `1/4`），多类共存时顶部显示小标签栏与右侧折叠开关，列表限高约 5 行并内部滚动。同步 [design](../design.md)、[reference](../reference.md)、[ROADMAP](ROADMAP.md)、[TASKS](TASKS.md) 和中英 `CHANGELOG.md`。
- 已在 Mac 上通过 `just ci`（2026-12-18）。

### Windows 11 沙箱启动报 1314（K-224）

- Windows 11 上开启沙箱时连 `echo hi` 都无法启动。helper 现在直接从自己的主令牌创建受限令牌，探测和执行走同一条启动路径。启动失败时的处理见[架构 §7.6](../architecture.md#76-os-沙箱k-097k-099)。
- 待运行 `just ci`。在 Windows 11 普通用户终端运行 `just test restricted_token`，检查子进程令牌、输出、退出码和写入范围。用新构建的服务开启沙箱，再在对话里执行 `echo hi`。若仍报 1314，记录错误中的调用者特权状态。

### Windows 自动选择命令解释器（K-222）

- `shell` 按[架构 §7.3](../architecture.md#73-shell-命令分析m1) 选择解释器。新增选择顺序、命令参数、中文输出和失败退出测试。
- 待运行 `just ci`，并在 Windows 上验收三种解释器、沙箱内执行和无可用解释器时的提示。

### 子进程不再弹出控制台窗口（K-221）

- Johnny 实测报告：Windows 上模型一调用 shell 工具就弹出 cmd 窗口。`kithd` 没有控制台，拉起的控制台程序（PowerShell、`git`、插件和 MCP server、沙箱 helper）会各自新建控制台。新增 `kith_paths::hide_console`，在 shell 工具、沙箱探测、`kithd` 的 Git 与插件进程、`kith-core` 检查点 Git 和桌面端启动计划任务处统一传 `CREATE_NO_WINDOW`；macOS 和 Linux 不变。`kith-paths` 补了一个 Windows 测试，确认管道输出照常。
- 待运行格式化、编译和测试。Windows 安装包环境里让模型连续调用 shell 工具、刷新 Git 状态、写检查点和启动插件，确认不再弹窗口。

### CLI 分层帮助与服务管理（K-220）

- 新增目标状态、设备令牌和口令命令。系统服务状态与 API 可用性分开查询。各级帮助支持中文、英文和示例，见[命令参考](../reference.md#3-命令行-kith)。
- 待运行 CLI 帮助、设备接口和服务状态测试。三个平台分别验收安装后手动启动、登录自启切换、日志跟踪和卸载。

### 用户文件与应用数据分开（K-219）

- 新增 `kith-paths` 和 `kith paths`，目录规则见[数据模型](../data-model.md#目录布局)。MCP 全局和项目各用一份 `mcp.json`，不读取旧清单。权限模式和审批规则保持原样。
- 待运行格式化、编译和测试。分别检查默认目录、只指定用户目录、同时指定两目录，以及后台服务重启和卸载。用临时目录验证，避免向个人目录写入测试数据。

### macOS 从 Dock 重开窗口（K-218）

- 首次启动与 Dock 重开共用窗口创建逻辑。快捷键只注册一次，重开后指向新窗口。新增窗口重开测试，待运行。
- 用 macOS 应用包关闭窗口后连续点击 Dock 图标，确认只出现一个窗口。重复几次，再检查命令面板和右侧栏快捷键。

### Windows 启动和桌面窗口栏（K-216、K-217）

- Windows 桌面入口改用 GUI 子系统，启动计划任务时隐藏控制台。Windows 和 Linux 的应用菜单与分栏工具分行显示，见[窗口栏决定](ROADMAP.md#214-桌面窗口栏2026-12-18johnny-确认)。
- 关闭按钮悬停时图标消失：gpui-kit 的 `TitleBar` 用 `danger` 作悬停底色、`danger_foreground` 作图标色，而 `kith.json` 把两者都填成强红。现在 `danger.foreground` 改为强红底上的前景（浅色白、深色 `#161617`），`danger.active.background` 改为强红按下档；Kith 自己的危险文字改用 `danger`，映射更新见[设计文档](../design.md#映射表)。
- 输入框上方的运行状态与「回到最新」浮层改用全圆角胶囊（`RADIUS_PILL`），与窗口栏搜索触发条一致，见[设计文档](../design.md#shapes)。
- 读秒宽度每秒抖动：秒数改用等宽数字（`tnum`）并补齐为两位数，0–99 秒浮层宽度不变，到 100 秒才加宽一次，见[设计文档](../design.md#typography)；`prompt_cards.rs` 新增读数变化时胶囊宽度不变的测试。
- 待编译和测试，`theme.rs` 新增两个主题下关闭按钮悬停与按下底色的对比度测试。Windows 10 用安装包分别在 kithd 已运行和未运行时从快捷方式启动，检查控制台、菜单、左右栏开关和搜索。两平台都要检查空白处拖动、双击最大化、窗口按钮和设置弹窗。Linux 还要检查系统绘制边框时是否重复显示窗口按钮。

### 发布 v0.1.0-alpha.7

- 版本 0.1.0-alpha.7；`CHANGELOG.md` 把 `## [Unreleased]` 的内容移入 `## [v0.1.0-alpha.7] - 2026-12-18`，并写入各平台 Desktop 与 Server 安装包说明。
- 包含 `web_search`（K-178）、系统代理与 TUN Fake-IP 兼容、Command Code 关闭思考参数映射、长思考 `max_tokens` 停止修复、todo 清单恢复与 Auto 分类器可见性，以及 Auto 权限分类器按回合选模型（K-215）。

### K-215 Auto 权限分类器按回合选择模型

- `kithd` 复用每回合读取的模型设置。独立分类器从共享的服务商注册表中查找，跟随模式使用本回合的主模型。配置读取失败或服务商不可用时转人工审批。
- 新增同一会话切换模型、恢复会话和回合中修改设置的回归测试；macOS 上 `just ci` 通过，本地提交 `0bcea93`。
