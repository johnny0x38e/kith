# Kith 进度日志

> 最新的在最上面。每完成一项工作，在顶部加一条：日期、做了什么、做了哪些决定、下一步。
> 接手先读下面的「当前状态」（不超过 10 行的现状，不放已完成任务清单），再看 [`TASKS.md`](TASKS.md)。本文只留最近两天的日志，更早的按日期段原文移到 `archive/`：[2026-12-18 至 2026-12-21](archive/PROGRESS-2026-12-18_21.md)、[2026-12-17](archive/PROGRESS-2026-12-17.md)、[2026-12-16](archive/PROGRESS-2026-12-16.md)、[2026-12-09 至 2026-12-15](archive/PROGRESS-2026-12-09_15.md)、[2026-12-06 至 2026-12-08](archive/PROGRESS-2026-12-06_08.md)。日志里的章节引用是写日志时的编号，之后 ROADMAP 和 architecture 做过重排，不再逐条回改。时间用 Asia/Singapore（UTC+8）。

## 当前状态（2026-12-22）

**在哪里**

- 方向和里程碑见 [ROADMAP](ROADMAP.md)，任务统计见 [TASKS](TASKS.md)，组件现状见 [architecture §20](../architecture.md#20-组件一览现状目标与任务)。M4 进行中，K-258 代理设置已验收；配置并发更新缺口由 K-259 跟踪。
- 最新发布的预发布版是 [v0.1.0-alpha.8](https://github.com/johnny0x38e/kith/releases/tag/v0.1.0-alpha.8)。工作区版本号已升到 `0.1.0-alpha.10`，alpha.9 没有打标签，`CHANGELOG.md` 尚无 `## [v0.1.0-alpha.9]` 一节；之后的改动都记在 `## [Unreleased]`，等打包时一起发布。

**下一步**

1. 近期执行队列按 K-223 → K-090 → K-181 → K-180 推进。K-213、K-179 与 K-259 排在「后续 / 排期未定」。

**阻塞**：没有。

---

## 2026-12-22

### 完成并归档 K-258

- Johnny 已验收出站代理设置，并明确确认完整 `just ci` 通过；K-258 移入[归档](archive/TASKS-done.md)，记为本次提交。新增 K-259 跟踪代理、服务商与 OAuth 配置并发读改写和 registry 覆盖，以及旧客户端快照范围，要求确定性回归测试。
- 统计：共 267 个，done 208，doing 0，todo 40，blocked 8，canceled 11。近期执行队列不变。

### K-258 出站代理设置实施中

- 当前服务设置增加出站代理 URL，留空保留默认代理发现；手动 URL 禁止凭据。模型服务商、ChatGPT OAuth、联网工具和远程 HTTP MCP 接入代理，已有 MCP 连接须重连后才读取新设置；`web_fetch` 的代理 DNS 安全边界见 [architecture §19](../architecture.md#19-安全边界)。同步更新 `data-model.md`、`architecture.md` 和中英 `CHANGELOG.md`。
- K-258 标为 doing，保留任务原有顺序。统计：共 266 个，done 207，doing 1，todo 39，blocked 8，canceled 11。实现及测试尚待验证，本次未运行测试。

### 完成并归档 K-238

- **K-238**（`5d6b8e6`）：macOS 桌面端「设置 → 关于」新增「命令行工具」卡片，可把 `Kith.app/Contents/MacOS/kith` 软链到 `/usr/local/bin/kith` 或 `~/.local/bin/kith`；Server 安装脚本 `install.sh` / `install.ps1` 增加交互式确认和首次安装后启动服务的询问，支持 `--yes` / `--start` / `--no-start`（Windows `-Yes` / `-Start` / `-NoStart`）与无 TTY 静默安装，`install.sh` 从 `/dev/tty` 读取输入。同步更新 `README.md`、`reference.md`、`architecture.md` §20 与 `CHANGELOG.md`。
- K-238 移入[归档](archive/TASKS-done.md)。统计：共 265 个，done 207，doing 0，todo 39，blocked 8，canceled 11。近期执行队列剩 4 个：K-223、K-090、K-181、K-180。

### 文档对齐进度

- 补上 `8143a23`（iPhone PWA 体验改进与登录页重做）和 `dac154b`（琥珀、鸢尾、雪白三套主题配色，侧栏底部间距，右侧面板底栏筛选，移动端单行胶囊输入栏与安全区修正）对应的文档：`CHANGELOG.md` 中英 `[Unreleased]`、`data-model.md` 的 `accent_color`、`architecture.md` §14.3 与 §20、`design.md` 新增「移动端外壳」并写明右侧面板底栏、`web.md` 与 `auth.md`、`usage.md`。工作区版本号已随 `dac154b` 升到 `0.1.0-alpha.10`。
- 本文 2026-12-18 至 2026-12-21 的日志原文移到 [archive/PROGRESS-2026-12-18_21.md](archive/PROGRESS-2026-12-18_21.md)。ROADMAP §2.9 记下 alpha.9 未打标签、版本号已到 `0.1.0-alpha.10`；§4 移除已完成的 K-255。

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
