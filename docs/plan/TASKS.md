# Kith 任务清单

> 日期：2026-12-21（Asia/Singapore）。里程碑和已决定事项见 [`ROADMAP.md`](ROADMAP.md)，日志见 [`PROGRESS.md`](PROGRESS.md)。本文按执行顺序从上到下排列，只放未完成的任务（todo / blocked / canceled）和统计表；已完成（done）任务的原文在 [`archive/TASKS-done.md`](archive/TASKS-done.md)。优先级 P0 / P1 / P2 写在备注开头；P2 的补缺任务放在「暂缓」。2026-12-09 转向单用户后，多用户相关任务已取消，见文末「已取消」。

## 任务统计与执行顺序

> 2026-12-21 核对：共 262 个任务，done 任务的行已全部移入归档，本页不留 done 行。统计表按里程碑统计全部任务；每次改动任务后一起更新。

| 分组                            | 合计 | done | doing | todo | blocked（暂缓） | canceled |
| ------------------------------- | ---- | ---- | ----- | ---- | --------------- | -------- |
| M0 基础                         | 13   | 13   | 0     | 0    | 0               | 0        |
| M1 Agent 核心                   | 23   | 23   | 0     | 0    | 0               | 0        |
| M2 服务与 CLI 端到端            | 14   | 14   | 0     | 0    | 0               | 0        |
| M3 可日用的单机编码版           | 41   | 39   | 0     | 2    | 0               | 0        |
| M3.5 单用户化重构               | 13   | 13   | 0     | 0    | 0               | 0        |
| M4 Web 远程访问、编码能力与插件 | 132  | 89   | 0     | 43   | 0               | 0        |
| M5 加固与扩展                   | 7    | 0    | 0     | 7    | 0               | 0        |
| 暂缓                            | 8    | 0    | 0     | 0    | 8               | 0        |
| 已取消                          | 11   | 0    | 0     | 0    | 0               | 11       |
| **合计**                        | 262  | 191  | 0     | 52   | 8               | 11       |

**执行顺序**：下表直接按从上到下的顺序推进。先清空「近期执行队列」（12 个），再按体验感与紧迫感从「后续 / 排期未定」自上而下排入队列。K-179 与 K-213 一起做；K-163、K-164 推迟，排期见 [ROADMAP §2.6](ROADMAP.md#26-思考模式模型目录与-provider-顺序2026-12-13--2026-12-14johnny-决定)。

## 使用说明

- **状态**：`todo`（没人做）、`doing`（正在做，开始时改）、`done`（已合并，写提交号）、`blocked`（被外部条件卡住或主动暂缓，写原因；放在「暂缓」一节）、`canceled`（方向调整后不再做，写原因和日期；放在「已取消」一节，编号保留）。
- **依赖**：任务编号，依赖都 `done` 才能开始；done 任务的行在 `archive/TASKS-done.md`。
- **crates**：主要改动的 crate；`docs` 表示只改文档。
- 每个任务控制在一个 PR 的范围内；太大就拆成新编号。
- 做完在同一个 PR 里：把状态改成 `done` 并写提交号，更新统计表，同时在 `PROGRESS.md` 顶部加一条；设计有变时同步 architecture / data-model / ROADMAP（规则见 `AGENTS.md` §7）。done 的行在同一个 PR 里整行（原文不改）挪进 `archive/TASKS-done.md`，本页不留 done 行。
- 编号只增不改，不复用；取消的任务也保留编号和行。L*n* 指主循环决策点（见 `ROADMAP.md` §2.2）。
- 标「待定」的任务依赖尚未确认的决定，开始前先问 Johnny。

## 近期执行队列（按顺序从上到下做）— 12 个

| ID | 里程碑 | 任务 | 状态 | 依赖 | crates | 交付物 | 备注 |
| --- | --- | --- | --- | --- | --- | --- | --- |
| K-158g | M4 | skills 开关（全局与项目） | todo | K-158e | kith-store, kith-core, kithd, kith, kith-ui | `skill_overrides(project_id NULL = 全局, name, enabled)`；关闭的 skill 连名称和描述都不进索引；API、CLI 和设置页可切换；插件自带的 skills 目录（从 K-158e 挪来，skills 索引改为每个 turn 按生效插件重建）；项目级开关放在设置的「项目」标签里（K-175 已在那里只读列出 skills）；补一个按项目列出 skills 的接口，让「项目」标签不打开该项目的会话也能列出和切换 | P2。排在近期执行队列最前，做完后开始 K-254 |
| K-254 | M4 | MCP 配置 | todo | - | kithd, kith-ui, kith | 在设置的「MCP 服务器」页管理全局 `~/.kith/mcp.json` 和项目 `.kith/mcp.json` 里的 MCP 服务器：查看、添加、编辑、删除和开关。现在这一页只显示占位说明，只能手改配置文件 | P1。2026-12-21 Johnny 确认：之前说的「MCP 和技能的管理」就是 skills 和 MCP，排在 K-158g 之后、K-236 之前 |
| K-236 | M4 | `kithd` 认证权限收口 | todo | K-233 | kithd, docs | `/v1/auth/devices*`（`GET`/`POST`/`DELETE`）、`/v1/auth/password`（`PUT`/`DELETE`）与 `/v1/remote`（`GET`/`PUT`，包括远程访问开关、重启后自动打开 `restore_on_start`，以及同一接口上的 HTTP/HTTPS）严格按凭据类型校验，接受本机 daemon token，以及由本机 daemon token 换取的浏览器会话（`SessionSource::Local`），包括本机桌面端或 `kith` 用本机令牌签发、用来在本机浏览器打开这台 `kithd` 的一次性登录码所换出的会话。拒绝 `kith_dev_` 设备令牌、由设备令牌换取的浏览器会话，以及口令登录的浏览器会话。口令登录和设备令牌登录之后，对这台 `kithd` 的日常操控和设置里的权限控制保持一致，但「远程访问」整页都不允许操作，包括远程入口开关、重启后恢复、HTTP/HTTPS、设备令牌、owner 口令，以及以后加到这一页的操作。在浏览器里手动输入口令或设备令牌，即使浏览器就在这台机器上，也不算本机凭据。不凭 loopback IP 或 UDS 放行。补集成测试，覆盖本机 daemon token 与 `Local` 浏览器会话放行、`kith_dev_`、派生浏览器会话和口令会话拒绝（含 `/v1/remote`），以及经 `127.0.0.1` 反向代理的场景；同步 `docs/architecture.md` §13 | P0。ROADMAP §2.20；安全优先，改动范围最小；排在 K-158g 和 K-254 之后 |
| K-237 | M4 | 设置侧栏重构与 `busy_mode` 迁回本地 | todo | K-236, K-229 | kith-ui, kith-i18n, kith-protocol, kithd, docs | 按 ROADMAP §2.20 重排设置侧栏：上段「应用」（通用、外观、内容预览、服务列表 / Services，仅桌面端），分隔线标签「当前服务：这台 Mac / <服务名>」复用 `server-this-*` 文案、不写「本机」，下段为模型与用量、项目管理、工具与扩展（Tools & extensions）、安全与访问，底部「关于」；「远程设备」改为「远程访问」（Remote access）。`busy_mode` 从 `OwnerConfig` 迁到客户端本地 `ui_prefs`。连着本机 `kithd` 时，「远程访问」页可以设置和清除 owner 口令，不必只用 `kith password set` / `kith password clear`；由本机令牌换来的 `Local` 浏览器会话打开同一页时也可以。非本机时，包括连接远程 `kithd`，以及口令登录和设备令牌登录，「远程访问」整页都不允许操作，只提示当前所在的服务；客户端有本机服务可切时，再提供切回本机的快捷操作，没有则只显示提示。同步 `docs/architecture.md` §14.3 与 `docs/data-model.md` | P1。ROADMAP §2.20；排在 K-236 之后 |
| K-253 | M4 | 设置弹窗改为完整页面 | todo | K-237 | kith-ui | 把现在的设置弹窗改成完整页面，保留 K-237 的设置分组。打开后占满整个窗口：应用的左侧栏、右侧栏和命令面板都不显示，也不挤占或盖住这个页面。离开设置后，左右侧栏恢复进入前的开合状态。以后设置内容变多时，编辑、确认这类操作可以在页面里再打开弹窗，不必叠在设置弹窗上 | P1；2026-12-21 Johnny 决定，并补充完整页面不受左右侧栏和命令面板影响。建议紧接 K-237，避免侧栏先在弹窗里改完再整体换成页面 |
| K-238 | M4 | macOS CLI 接入与 Server 交互式安装 | todo | K-220 | kith-desktop, packaging | macOS Desktop 在菜单栏或应用设置提供「安装 `kith` 命令行工具」入口，把 `Kith.app/Contents/MacOS/kith` 软链到 `/usr/local/bin/kith` 或 `~/.local/bin/kith`。Server 的 `install.sh` / `install.ps1` 增加欢迎页与安装确认（`y`/`n`），首次安装完成后询问是否立即启动，选是执行 `kith service install --enable --now`，选否提示后续用该命令启动；覆盖升级且旧服务正在运行时替换后自动重启。`install.sh` 从 `/dev/tty` 读取以兼容 `curl ... \ | sh`；无 TTY 或传入 `--yes`/`--start`/`--no-start`（Windows `-Yes`/`-Start`/`-NoStart`）时静默安装 |
| K-239 | M4 | Windows 扩展路径导致 cmd.exe 切换工作目录 | todo | K-224 | kith-tools, kith-sandbox | 去掉传给 `cmd.exe` 及 Windows 子进程工作目录前的 `\\?\` 扩展路径前缀（如 `canonicalize` 产出的 `\\?\C:\...`），避免触发 `UNC paths are not supported. Defaulting to Windows directory.` 导致相对路径命令在错误目录执行；补单元测试覆盖盘符路径与 UNC 路径 | P1，Beta 前解决，建议接在 K-238 后顺手在 Windows 上一并验收（2026-12-20 实测 Win Server 2022 发现） |
| K-212 | M4 | 产物：左侧入口、对话内显示与创建时间 | todo | K-211 | kith-protocol, kith-store, kith-core, kithd, kith-client, kith-ui, kith-i18n | 2026-12-17 Johnny 同意方案：新增产物记录，包括类型（图片、文档、链接等）、路径或链接、所属会话、所属项目（可为空）和创建时间。收集范围包括 `edit` 和 `write` 写出的文件、shell 或插件生成的文件，以及对话中产生的链接；shell 生成的文件通过对比命令执行前后的变化识别，可借用 K-210 的文件变化检测，但变更看 git 改动，产物看生成的成果。左侧增加独立的产物入口，汇总所有会话的产物，可按类型分类，也可按工作模式或项目筛选。对话中生成的产物显示在对话内容里，点击后用外部应用打开。右侧面板保留 Artifacts，默认显示当前会话的产物；会话属于某个项目时，可以切换查看该项目下所有会话的产物。各处列表都显示创建时间。桌面端连接本机 kithd 时用外部应用打开，Web 端和远程连接时改为预览或下载。办公插件以后生成的文件也记到这里。同步 architecture、data-model、reference 和中英 CHANGELOG | 2026-12-17 Johnny 决定 |
| K-223 | M4 | PowerShell 命令风险分析 | todo | K-063 | kith-tools | 分别用 PowerShell 5.1 和 7 的条件执行、管道与重定向样例核对风险判定，避免漏判写入和高风险命令 | 目前统一用 tree-sitter-bash 分析 |
| K-090 | M4 | Subagent 返回检查与 `resume` | todo | K-028, K-088 | kith-core | 委派和返回时各过一次检查；`resume` 可续跑子会话 | L10、architecture §5；P1 |
| K-181 | M4 | Windows 网络强制与重解析点加固 | todo | K-099 | kith-sandbox | 不提升权限的前提下补上网络限制，并堵住符号链接和 junction 逃逸；做不到时状态仍标明缺口 | 当前只限制写入，网络状态是 network not enforced |
| K-180 | M4 | 插件与 MCP 子进程沙箱 | todo | K-097, K-098, K-099 | kithd, kith-sandbox | 插件和 MCP 拉起的子进程使用与 `shell` 相同的 OS 沙箱；关掉沙箱时行为与现在一致，并有可见状态；测试覆盖 | 目前只有内置 `shell` 工具进了沙箱；插件和 MCP 拉起的子进程由本任务补上 |

## 后续 / 排期未定（按体验感与紧迫感排序）— 40 个

| ID | 里程碑 | 任务 | 状态 | 依赖 | crates | 交付物 | 备注 |
| --- | --- | --- | --- | --- | --- | --- | --- |
| K-240 | M4 | 记忆更新与确认机制 | todo | - | kith-core, kith-store, kithd, kith-ui | 记忆自动提取支持新增 / 更新（带旧条目 ID）/ 删除；对话告一段落或压缩前可弹提问卡片展示变更供确认；设置支持「询问 / 自动 / 关闭」三档 | P1；解决当前自动提取只增不改导致旧记忆堆积与冲突的问题 |
| K-110 | M4 | L12 工具层死循环防护 | todo | K-019 | kith-core | 检测同一工具和参数重复、同一错误反复出现；触发后注入提示、请求审批或停止并总结 | P1；2026-12-21 从暂缓解出，作为 Agent 核心稳定性护栏 |
| K-111 | M4 | L12 思考层死循环防护 | todo | K-019 | kith-core, kith-protocol | thinking 预算与计时；流式重复检测；中止后降低思考力度重试，再不行换模型或停止并提示 | P1；2026-12-21 从暂缓解出，作为 Agent 核心稳定性护栏 |
| K-241 | M4 | 消息引用与拷贝 | todo | - | kith-ui | 对话内支持引用指定历史消息继续追问，以及一键拷贝单条消息原文 / Markdown | P1；长对话高频刚需 |
| K-242 | M4 | 缓存率统计与上下文构成拆解 | todo | - | kith-core, kithd, kith-ui | 用量页与会话状态展示 prompt cache 命中率，以及当前上下文按系统提示词、工具定义与调用、消息、记忆拆分的 token 占比 | P1；便于控制费用与排查上下文膨胀 |
| K-243 | M4 | LSP 集成与实时诊断 | todo | - | kith-core, kith-tools, kithd, kith-ui | 内置常见语言服务器映射，在 kithd 所在机自动扫描已装 LSP 一键开启（未装给官方安装链接，支持手动配路径/参数）；按项目懒启动并空闲回收；向 Agent 暴露定义/引用/符号/诊断查询，并在 edit/write 后附带文件报错诊断 | P1；零捆绑，远程服务自动使用远端机器的 LSP 与工具链 |
| K-179 | M4 | 后台 shell：长任务后台执行与输出订阅 | todo | K-063 | kith-tools, kith-core, kithd | `shell` 支持后台执行并立即返回句柄；后续调用可读取增量输出、状态与退出码，进程结束有事件通知 UI；输出上限、超时和取消按备注里 2026-12-17 的方案（不受前台 120 秒超时限制，回合取消不停止）；权限判定与前台 `shell` 一致（后台不放宽风险级别）；测试覆盖启动、读取、结束、停止和超时转入后台 | P2。2026-12-11 Johnny 决定列入内置工具清单（参考 Claude Code 的 `Monitor`、OpenCode 的 background shell），解决 `just desktop`、测试服务器、`cargo watch` 等长任务阻塞 `shell` 的问题，也契合 kithd「客户端断开后会话继续跑」。2026-12-17 Johnny 同意方案：扩展现有 `shell`，增加 `background: true`，启动后立即返回句柄。另加小工具 `shell_job`，用句柄读取上次之后的新增输出、查看状态和退出码，或停止它。`shell_job` 本身不作为列表项，它管理的后台 shell 归入任务面板的「任务」分类。前台 `shell` 超过默认 120 秒仍未结束时，转入后台而不是杀掉，并返回句柄和已有输出。每个后台 shell 在内存中保留最近 30,000 字符，超出部分写入该会话的输出文件；模型每次只读取上次之后的新增内容，单次仍受 30,000 字符限制。进程结束后，输出和退出码保留到会话结束或会话删除。后台 shell 不受 120 秒超时限制，运行到自身结束、被停止或 kithd 退出；客户端断开和当前回合取消都不停止它。进程结束时通知界面，不主动打断模型，模型下次读取该句柄时看到结束状态和退出码。与 K-213 一起做。排期未定。与 K-061 内置终端的边界：K-061 是给人用的交互式 PTY 终端（用户自己敲命令），K-179 是给后台任务执行与输出订阅（模型发起、模型消费输出），两者底层可共用进程管理但互不依赖，设计时一并厘清。后台 shell 必须使用与前台 `shell` 相同的 OS 沙箱（K-097–K-099） |
| K-213 | M4 | 任务面板与后台 shell | todo | K-179, K-208 | kith-protocol, kith-tools, kith-core, kithd, kith-client, kith-ui, kith-i18n | 2026-12-17 Johnny 同意方案（2026-12-18 补充待办折叠与外框规则，外壳、排队消息、待办与运行中子任务展示先由 K-225 实现）：与 K-179 一起做。K-179 负责后台 shell 的后台执行、增量输出、状态、退出码和结束通知，本任务补齐后台 shell 接入、对话内折叠详情和停止控制。输入框上方托盘分「消息」「待办」「任务」三个标签，标签显示数量（待办显示 `已完成/总数`）；只有一类有内容时不显示标签栏；待办默认折叠显示进度摘要，展开后最多显示 5 行，超出后内部滚动；多类并存时标签栏右侧带折叠开关；三类都没有时整块区域不显示。默认打开有内容的标签；用户自己切换后保持他的选择，新内容只更新数量，不自动跳走。已结束的后台 shell 和子任务从输入框上方收起，仍留在右侧任务面板。待办按模型维护的清单显示，完成的划掉，清单清空后不再出现。右侧「任务」面板按后台 shell、子任务、待办分组，列出运行中和已结束的项。每项显示类型、名称或命令、状态（运行中、完成、失败、已停止），运行中的显示已运行时间。从输入框上方点进一项，在对话区域用折叠块展示详情，再点一次收起。从右侧任务面板点进一项，打开标签页查看；重复打开同一项时选中已有标签。这个标签页遵循设置里的预览布局：完整模式覆盖对话，半屏模式和对话并排，也可以用标签栏上的按钮临时切换。详情内容：后台 shell 显示命令、状态、实时输出和退出码。子任务显示子会话的过程，包括回复和工具调用，以及最后的结果。待办保持现在的内容。右侧任务面板里，每个还在运行的后台 shell 和子任务行上都有强制停止按钮。后台 shell 不受超时限制，仍提供这个按钮。从右侧打开的对应标签页，以及从输入框上方点开的对话内折叠块，也有同一个停止按钮。待办只是清单条目，没有运行中的进程，不提供停止按钮。停止后台 shell 时先请进程正常退出，短时间内没退出就强制结束，并结束它拉起的子进程。停止后保留已有输出，状态为「已停止」，模型下次读取该句柄时能看到它是被用户停止的。停止子任务会结束该子会话，状态为「已停止」，并保留已经产生的内容。已结束的项不显示停止按钮。同步 architecture、reference 和中英 CHANGELOG | 2026-12-17 Johnny 决定；与 K-179 一起做 |
| K-244 | M4 | 敏感信息脱敏 | todo | - | kith-core, kith-store, kithd, kith-ui | 发往模型、写入日志或导出前自动识别并遮蔽 API key、token、密码等敏感字段，支持开关与自定义规则 | P1；安全护栏 |
| K-245 | M4 | codemode 模式 | todo | - | kith-core, kith-tools, kithd | 支持模型编写小段代码批量组合调用工具，减少多轮往返和中间结果塞满上下文 | P1；参考 Pi codemode |
| K-246 | M4 | 桌面端一键打开 Web 端与快速登录链接 | todo | K-236 | kithd, kith, kith-ui | 桌面端支持一键用默认浏览器打开当前服务（本机或远程）Web 端；本机「远程访问」页与 CLI 可生成 Web 链接/二维码 + 一次性短效登录码（#fragment 换 HttpOnly cookie 后立即清地址栏）。本机桌面端或 `kith` 打开本机 `kithd` 的 Web 时，一次性登录码换出的会话记为 `Local`，与桌面端一样可以管理「远程访问」。发给其他设备的快速登录链接或二维码，以及打开远程服务的 Web，换出的会话不算本机凭据 | P1；长期 token 不进 URL 与日志，兼顾电脑一键直达与手机扫码登录 |
| K-247 | M4 | Tailscale 跨网与公网访问集成 | todo | K-246 | kithd, kith-ui | 「远程访问」页检测本机已登录的 tailscale CLI，提供一键开关 tailscale serve（仅 Tailnet 私有 HTTPS）或 tailscale funnel（公网 HTTPS），拿到 .ts.net 地址后衔接快速登录链接与二维码 | P1；免公网 IP 与手动证书，默认关闭、按需开启 |
| K-248 | M4 | 通过 SSH 远程安装 kithd 与自动配对 | todo | K-236, K-238 | kith-ui, kith | Desktop「服务列表」支持选择 ~/.ssh/config 主机或填 SSH 信息，一键在远端安装/升级 kithd、启动服务、通过 SSH 在远端签发设备 token 并自动配对入列 | P1；符合设备 token 仅在目标机本机签发的安全边界 |
| K-078 | M4 | PWA | todo | K-076 | kith-web | manifest、图标、Service Worker 离线壳，以及移动端响应式布局、触控交互、配合 K-118 输入法与长任务完成推送 | P1；2026-12-21 扩充移动端体验范围，配合 Tailscale HTTPS（K-247）与快速登录码（K-246）供手机远程使用 |
| K-118 | M4 | Web 中文输入法真机验证 | todo | K-076 | kith-web, kith-ui | 在真实系统输入法下检查组字、选词、提交及候选框位置，记录结果 | K-074 只验证自动化文本插入，未验证系统输入法 |
| K-249 | M4 | CLI TUI 升级（对标 Pi） | todo | - | kith, kith-client | 完整终端 TUI：流式 Markdown 渲染、工具调用折叠与 diff 高亮、斜杠命令（模型/思考模式/会话恢复与分叉）、多行编辑与快捷键、终端内权限与提问确认、状态栏（项目/上下文/缓存率/费用） | P1；让 kith CLI 达到终端主力日用水平 |
| K-147 | M4 | 会话与消息导出（Markdown / JSON） | todo | K-135 | kithd, kith | 支持导出完整会话（Markdown / JSON）以及单条或选中消息 | P1；2026-12-21 从暂缓解出并补充单条/选中消息导出范围 |
| K-250 | M5 | 技能、MCP 与插件市场接入 | todo | K-158g | kithd, kith-ui | 应用内浏览、搜索、一键安装与检查更新技能、MCP 服务器和插件 | P2；待核心与本地管理体验稳定后推进 |
| K-106 | M5 | 签名、公证与自动更新 | todo | K-198 | - | 两类包均通过 [§2.8](ROADMAP.md#28-安装包) 验收，支持 macOS 签名与公证、Windows 代码签名和自动更新 | 原生安装包格式见 K-198，内部压缩包见 K-157 |
| K-251 | M5 | Kith 官网 | todo | - | docs | 产品介绍、多平台安装包下载页与使用文档站点 | P2；配合正式对外发布推进 |
| K-214 | M4 | 沙箱执行日志与可观测性 | todo | K-097, K-098, K-099 | kith-sandbox, kith-tools, kith-core | 每次经 OS 沙箱执行的命令（及沙箱未启用或降级跳过的原因）在 `kithd` 日志记录结构化 `tracing` 信息（会话、工具、沙箱后端、是否生效、网络与写路径边界摘要、退出状态，不泄漏密钥）；测试覆盖日志字段或状态输出 | P2。2026-12-18 Johnny 提出：方便排查命令是否真正落入沙箱以及沙箱拦截原因 |
| K-091 | M4 | 后台预先做摘要（L8 的方案 C） | todo | K-027 | kith-core | 接近阈值时后台算好摘要，到阈值直接换上 | 先用数据看收益 |
| K-089 | M4 | 注入探针（可选开关） | todo | K-088 | kith-core | 可开关；默认关；测试覆盖 | Q8 已决定（2026-12-11） |
| K-061 | M3 | 内置终端 | todo | K-054 | kith-ui, kithd | 交互式 PTY 终端（`portable-pty` + WebSocket + `libghostty-vt` + GPUI 渲染），与内置 `shell` 工具解耦并补 `shell` 实时输出。2026-12-17 Johnny 同意界面方案：点右侧「终端」图标只切换右侧面板，不再直接打开终端标签页。右侧终端面板顶部有「新建终端」，每点一次新建一个终端，并在标签页中打开，可以创建多个。面板下面列出当前会话已创建的终端，每行显示名称（如「终端 1」「终端 2」）和状态（运行中、已退出）；点击一行打开或选中对应的终端标签页。终端标签页遵循设置里的预览布局：完整模式覆盖对话，半屏模式和对话并排。关闭终端标签页会结束该终端，并从右侧列表移除；列表行上也可以关闭。若终端里还有命令在运行，关闭前确认一次。还没有终端时，面板只显示「新建终端」和空状态。新终端在当前会话的工作目录启动。这是用户自己敲命令的交互式终端，与模型发起的后台 shell 分开，后台 shell 列在任务面板。同步 architecture、reference 和中英 CHANGELOG | 2026-12-09 已拍板选 `libghostty-vt`（需固定版本 Zig）；无下游依赖，往后放。与 K-179 后台 shell 分工：本任务面向人（交互式终端），K-179 面向后台长任务 |
| K-070 | M3 | UDS / named pipe 本机监听 | todo | K-041 | kithd, kith-client | 本机客户端优先走 UDS；协议仍是 HTTP | Q5，待定 |
| K-163 | M4 | OpenRouter 预设 | todo | K-161 | kith-core, kithd, kith-ui | `preset = "openrouter"`（base `https://openrouter.ai/api/v1`，Bearer，`OPENROUTER_API_KEY`），只走 Chat Completions；带可选的应用标识 header（`HTTP-Referer`、`X-OpenRouter-Title`）；模型列表读 `GET /api/v1/models`；设置页可选；测试同 K-161 的预设测试 | P2。2026-12-14 起推迟，排期未定；单独做一个 PR |
| K-164 | M4 | OpenCode Zen / Go 预设（只用 API key） | todo | K-161 | kith-core, kithd, kith-ui | `opencode`（Zen，base `https://opencode.ai/inference/openai/v1`）和 `opencode-go`（Go，base `https://opencode.ai/inference/go/openai/v1`）两个预设，都用 `OPENCODE_API_KEY` 的 Bearer 鉴权；先用真实 key 验证 Claude 等模型走 Chat Completions 是否可用，不可用就按模型列表的 `api` / `recommended_api` 路由到 Messages；Go 带稳定的 `x-opencode-session` 和自定义 User-Agent；模型列表读各自的 `/models`；不做 Console 的 device OAuth；测试同 K-161 | P2。2026-12-14 起推迟，排期未定。文档说 Zen / Go 的所有文本模型都能走其他协议（由 Console 转换），尚未实测 |
| K-092 | M4 | Gemini provider | todo | K-029 | kith-core | 流式和工具调用；样本测试 | architecture Q2 |
| K-183 | M4 | Web 端文件树与文件预览读取接口 | todo | K-170, K-171 | kithd, kith-client, kith-ui | Web 端文件树和预览标签使用只读接口，验证路径边界、忽略规则和大小上限 | P2。可复用 K-184 的服务端接口 |
| K-117 | M4 | Web 无障碍支持 | todo | K-076 | kith-web, kith-ui | 聊天内容和输入控件可被浏览器无障碍树识别，键盘及读屏检查通过 | K-074 中 canvas 内容未暴露；范围和具体实现随 K-076 确定 |
| K-197 | M4 | 系统图标切换 | todo | K-196 | kith-ui, kith-desktop | Windows 任务栏和 Wayland 桌面的运行时图标跟随用户选择 | P2 |
| K-085 | M4 | 文档插件 | todo | K-158 | 新插件 crate | 读写 docx / pdf / xlsx；权限声明正确 | 具体格式范围待定；P1。办公插件：可选、非内置，不是核心；可通过工作模式和 K-158 的开关开启或关闭，关闭时不进入 LLM 上下文（2026-12-09 澄清后由「暂缓」改回 `todo`，移入 M4） |
| K-086 | M4 | 定时任务插件 | todo | K-158 | 新插件 crate, kith-store | 任务级授权；无人工审批人时询问即拒绝（无头运行）；任务数据由插件自己的迁移或插件 KV 提供 | 沿用此前的无头模式决定（data-model §9）；P2。办公插件：可选、非内置，不是核心；可通过工作模式和 K-158 的开关开启或关闭，关闭时不进入 LLM 上下文（2026-12-09 澄清后由「暂缓」改回 `todo`，移入 M4）。`scheduled_tasks` 表已从目标模型删除，由本插件自己的迁移或插件 KV 提供 |
| K-094 | M4 | 浏览器控制插件 | todo | K-158 | 新插件 crate | 进程插件；R3 逐动作审批 | P2。办公插件：可选、非内置，不是核心；可通过工作模式和 K-158 的开关开启或关闭，关闭时不进入 LLM 上下文（2026-12-09 澄清后由「暂缓」改回 `todo`，移入 M4） |
| K-095 | M4 | 桌面控制插件 | todo | K-158 | 新插件 crate | 进程插件；R3 逐动作审批；`DesktopControl` 能力声明 | P2。办公插件：可选、非内置，不是核心；可通过工作模式和 K-158 的开关开启或关闭，关闭时不进入 LLM 上下文（2026-12-09 澄清后由「暂缓」改回 `todo`，移入 M4） |
| K-096 | M5 | `Wasm` runtime（wasmtime + WIT） | todo | K-084 | kith-plugin-api, kithd | WASM 插件可加载并受能力约束 |  |
| K-107 | M5 | 评估：工具在流式中途就开始执行 | todo | K-014 | docs | 用延迟数据决定是否做（L2 的方案 D） |  |
| K-108 | M5 | 评估：subagent 嵌套 | todo | K-090 | docs | 评估预算归属和审批冒泡后再决定（L10） |  |
| K-109 | M5 | 评估：原生移动端 | todo | K-076 | docs | 评估结论写进文档 |  |
| K-252 | M4 | 去掉单用户化重构遗留的 `owner_` / `single_owner` 命名 | todo | - | kith-store, kithd, kith, kith-protocol, kith-ui | 把 `owner_session_repo.rs`、`owner_memory_repo.rs`、`owner_memory_markdown.rs`、`owner_audit_repo.rs` 及对应类型（`OwnerSession`、`NewOwnerSession`、`OwnerSessionRepository`、`OwnerMemoryRepository`、`OwnerAuditRepository`）改成不带 `owner_` 的名字；测试文件 `single_owner_handle.rs`、`single_owner_layout.rs`、`single_owner_persistence.rs`、`single_owner_schema.rs`、`owner_session_transition.rs` 和带 `single_owner` 的测试函数同步改名；清掉注释里的 “staged single-owner schema”。把 `permission_rules.owner_id` 及协议、存储、界面里对应的 `owner_id` 改为 `scope_id`（全局为空，项目或会话规则填对应 ID）。把 `sessions.owner_config`、字段 `owner_config`、`OwnerConfig` 以及 `load_owner_config` / `save_owner_config` 等对应名字改为 `config` / `Config`（类型放在 `config` 模块）。保留 `OwnerPermissions` 和 owner 口令 | P2；`owner_` 前缀是 M3.5 准备阶段为区分旧多用户存储加的，切换完成后已无区分作用。纯改名，不改行为 |

## 暂缓 — 8 个

> P2 的补缺任务或主动移出首版的任务，有明确原因，之后按需要解出。

| ID | 任务 | 状态 | 依赖 | crates | 交付物 | 备注 |
| --- | --- | --- | --- | --- | --- | --- |
| K-148 | Web 包体积与压缩 | blocked | K-076 | kith-web, kithd | release WASM 约 29 MiB 且静态托管无压缩：做 wasm-opt、预压缩（brotli / gzip）、缓存头；首次加载体积有数据对比 | 2026-12-09 评审的 P2 补缺，暂缓，等 P0 / P1 完成后再排 |
| K-149 | 插件能力授权：安装时逐项确认 | blocked | K-068 | kithd, kith-plugin-api | 安装插件时展示声明的 capabilities，owner 逐项授予；`granted_caps` 不再等于全部声明；未授予的能力在运行时被拒绝 | 2026-12-09 评审的 P2 补缺，暂缓，等 P0 / P1 完成后再排。现状自动授予全部 |
| K-151 | 数据库备份与升级前自动备份 | blocked | K-120 | kith-store, kith | `kith backup` 用 `VACUUM INTO` 生成备份；迁移前自动备份；有恢复步骤文档和测试 | 2026-12-09 评审的 P2 补缺，暂缓，等 P0 / P1 完成后再排 |
| K-152 | 用户可配置 hooks 与 SessionStart / SessionEnd 触发 | blocked | K-024 | kith-core, kithd | 在配置里声明 shell hooks（PreToolUse、PostToolUse、Stop 等）；`SessionStart`、`SessionEnd` 真正被触发；hooks 仍只能收紧权限 | 2026-12-09 评审的 P2 补缺，暂缓，等 P0 / P1 完成后再排 |
| K-153 | 本地模型预设（Ollama 等） | blocked | K-042 | kithd, kith-core | `providers.toml` 有 Ollama / LM Studio 预设；无 key 时可用；未声明工具能力的模型降级处理 | 2026-12-09 评审的 P2 补缺，暂缓，等 P0 / P1 完成后再排 |
| K-155 | 数据保留与清理策略 | blocked | K-135 | kith-store, kith | 可配置会话和事件的保留期；清理命令；不影响 `tool_calls` 的追加式约束 | 2026-12-09 评审的 P2 补缺，暂缓，等 P0 / P1 完成后再排 |
| K-156 | MCP 的 OAuth 授权 | blocked | K-087 | kithd | 远程 MCP 服务需要 OAuth 时，完成授权流程并刷新令牌；令牌进系统钥匙串。HTTP / SSE 传输和静态 header 已并入 K-087 | 2026-12-09 评审的 P2 补缺；2026-12-11 缩小范围（Johnny）：只剩 OAuth，仍暂缓，等 P0 / P1 完成后再排 |
| K-231 | 支持 Web 连接多台服务 | blocked | K-227, K-228, K-230 | kith-ui, kith-web, kith-client, kithd | 由一台受信任的 `kithd` 转发到其他 `kithd`，浏览器只连页面来源；验证认证与浏览器网络限制 | 2026-12-19 移出首版，暂缓；不做远端 Web 页面反连浏览器本机 `127.0.0.1` |

## 已取消 — 11 个

> 2026-12-09 转向单用户，或范围合并 / 决定不做后取消的任务；编号保留不复用。

| ID | 任务 | 状态 | 依赖 | crates | 交付物 | 备注 |
| --- | --- | --- | --- | --- | --- | --- |
| K-080 | 角色与规则在 handler 里强制 | canceled | K-079 | kithd, kith-protocol | 所有 handler 经 `authz`；Admin 读不了成员的会话和私有记忆，有测试 | 已取消（2026-12-09 转向）：没有角色，不再需要在 handler 里强制 admin / member |
| K-081 | `personal → household` 升级流程 | canceled | K-080 | kithd, kith-ui | 一键原地升级，不迁移数据；不支持降级；界面入口 | 已取消（2026-12-09 转向）：没有 workspace 类型，不存在 household 升级 |
| K-082 | audit_log 界面 | canceled | K-080 | kith-ui, kithd | 管理员可查看审计元数据 | 已取消（2026-12-09 转向）：`audit_log` 表已删除，行为记录统一在 `tool_calls` |
| K-083 | Restricted 地板规则 | canceled | K-080 | kith-core, kith-protocol | 受限 profile 的规则不可被放宽；锁定的 profile 成员不能改 | 具体规则待定；已取消（2026-12-09 转向）：没有 household，也没有 Restricted 角色 |
| K-100 | 沙箱就绪后向非 Admin 开放 shell | canceled | K-097, K-098, K-099 | kith-core, kithd | Team 模式下非 Admin 在沙箱里用 shell | Q9；已取消（2026-12-09 转向）：没有非 Admin 用户；沙箱仍做，见 K-097–K-099 |
| K-101 | Team 登录：OIDC / passkey 评估 | canceled | K-079 | docs | 评估结论写进文档，再决定是否做 | 已取消（2026-12-09 转向）：没有 Team；Web 登录见 K-079、K-145 |
| K-102 | 审计导出 | canceled | K-082 | kithd | 显式导出（管理员读成员内容的唯一合规途径） | 原多用户模型下的决定（已作废）；已取消（2026-12-09 转向）：没有多用户合规场景 |
| K-103 | 每用户执行隔离 | canceled | K-100 | kithd | 每用户独立工作目录或子进程 | 已取消（2026-12-09 转向）：没有多用户共享 kithd |
| K-104 | `household → team` 升级 | canceled | K-081, K-103 | kithd, kith-ui | 升级时明确提示确认策略将变为管理员确认 | data-model §9；已取消（2026-12-09 转向）：没有 household / team 类型 |
| K-105 | 数据库静态加密评估 | canceled | - | docs | SQLCipher 或磁盘加密的评估结论 | 已取消（2026-12-11）：Q16 已决定不做数据库加密（不用 SQLCipher），依赖操作系统的磁盘加密；密钥仍不进数据库。编号保留 |
| K-162 | 动态模型列表与 Claude 路由 | canceled | K-161 | kith-core, kithd, kith-ui | （原范围）动态拉取并缓存模型列表，设置页下拉与刷新；按 `supported_endpoints` 把 Claude 路由到 Messages | 已取消（2026-12-11）：Johnny 决定第一版就支持 Claude，范围合并进 K-161。编号保留，不复用 |
