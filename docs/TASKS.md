# Kith 任务清单

本文按执行顺序从上到下排列所有未完成的任务。任务完成后或决定放弃时直接删除对应行，不留历史记录。编号只增不复用，**下一个可用编号：`K-282`**。

| K-281 | 日志丰富与开发者模式查看 | doing | kith-core, kith-tools, kith-sandbox, kithd, kith-ui, kith-desktop, kith-client, kith-i18n | 现有 tracing 文件日志补正常路径记录（回合边界、模型调用耗时/重试/stop/usage、工具执行、压缩、沙箱执行 K-214 并入本任务）；desktop 自身加文件日志；kithd 新增鉴权只读 `GET /v1/logs` 尾部读取端点；设置页「开发者模式」开关开启后显示日志页（最近 N 条、刷新、打开日志目录） | P2 |

使用说明：

- **状态**：`todo`（未开始）、`doing`（进行中，开始时更新）。
- **crates**：主要改动的 crate；`docs` 表示只改文档。
- 每个任务尽量控制在一个 PR 内；范围过大时拆出新编号。
- 标「待定」的任务在动手前先确认范围。

## 待办任务（按执行顺序）

| ID    | 任务                                | 状态 | crates                                | 交付物                                                                                                                                                                                                                                      | 备注                      |
| ----- | ----------------------------------- | ---- | ------------------------------------- | ------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- | ------------------------- |
| K-280 | 在 Windows 上验证沙箱与环境变量改动 | todo | kith-sandbox, kithd                   | 在 Windows 机器上运行 `cargo clippy -p kith-sandbox -p kithd --all-targets -- -D warnings`、`cargo test -p kith-sandbox`、`cargo test -p kithd --lib plugins::process::tests`，验证 Windows 私有临时目录、NTFS 只读子路径和环境变量透传行为 | P0；需在 Windows 环境执行 |
| K-110 | 工具层死循环防护                    | todo | kith-core                             | 检测同一工具与参数重复调用、同一错误反复出现；触发后注入提示、请求审批或停止并总结                                                                                                                                                          | P1；设计细节待定          |
| K-111 | 思考层死循环防护                    | todo | kith-core, kith-protocol              | thinking 长度上限与计时、流式重复检测；中止后降低思考力度重试，仍失败则换模型或停止并提示                                                                                                                                                   | P1；设计细节待定          |
| K-244 | 敏感信息脱敏                        | todo | kith-core, kith-store, kithd, kith-ui | 发往模型、写入日志或导出前自动识别并遮蔽 API key、token、密码等敏感字段，支持开关与自定义规则                                                                                                                                               | P1                        |
| K-245 | codemode 模式                       | todo | kith-core, kith-tools, kithd          | 支持模型编写小段代码批量组合调用工具，减少多轮往返和中间结果占满上下文                                                                                                                                                                      | P1；参考 Pi codemode      |
| K-249 | CLI TUI 升级（对标 Pi）             | todo | kith, kith-client                     | 完整终端 TUI：流式 Markdown 渲染、工具调用折叠与 diff 高亮、斜杠命令（模型/思考模式/会话恢复与分叉）、多行编辑与快捷键、终端内权限与提问确认、状态栏（项目/上下文/缓存率/费用）                                                             | P1                        |
| K-147 | 会话与消息导出（Markdown / JSON）   | todo | kithd, kith                           | 支持导出完整会话（Markdown / JSON）以及单条或选中消息                                                                                                                                                                                       | P1                        |
| K-250 | 技能、MCP 与插件市场接入            | todo | kithd, kith-ui                        | 应用内浏览、搜索、一键安装与检查更新技能、MCP 服务器和插件                                                                                                                                                                                  | P2                        |
| K-106 | 签名、公证与自动更新                | todo | -                                     | Desktop 与 Server 安装包均可在无 Rust 工具链机器上通过验收，支持 macOS 签名与公证、Windows 代码签名和自动更新                                                                                                                               | P2                        |
| K-251 | Kith 官网                           | todo | docs                                  | 产品介绍、多平台安装包下载页与使用文档站点                                                                                                                                                                                                  | P2                        |

| K-061 | 内置终端 | todo | kith-ui, kithd | 交互式 PTY 终端（`portable-pty` + WebSocket + `libghostty-vt` + GPUI 渲染），与内置 `shell` 工具解耦并补 `shell` 实时输出。右侧「终端」按钮只切换终端面板，面板顶部「新建终端」每次新建一个终端并在标签页打开（支持多个，按当前会话工作目录启动），列表显示名称与状态，关闭运行中的终端前先确认。与后台 shell（任务面板）分开 | P2；`libghostty-vt` 需固定版本 Zig |
| K-163 | OpenRouter 预设 | todo | kith-core, kithd, kith-ui | `preset = "openrouter"`（base `https://openrouter.ai/api/v1`，Bearer，`OPENROUTER_API_KEY`），走 Chat Completions；带可选应用标识 header（`HTTP-Referer`、`X-OpenRouter-Title`）；模型列表读 `GET /api/v1/models`；设置页可选并补预设测试 | P2；单独一个 PR |
| K-164 | OpenCode Zen / Go 预设（只用 API key） | todo | kith-core, kithd, kith-ui | `opencode`（Zen，base `https://opencode.ai/inference/openai/v1`）与 `opencode-go`（Go，base `https://opencode.ai/inference/go/openai/v1`），均用 `OPENCODE_API_KEY` Bearer 鉴权；实测模型协议路由（Chat Completions 或按模型列表路由到 Messages）；Go 带稳定 `x-opencode-session` 和自定义 User-Agent；只用 API key 并补预设测试 | P2 |
| K-092 | Gemini provider | todo | kith-core | Gemini 流式输出与工具调用适配，附样本测试 | P2 |
| K-117 | Web 无障碍支持 | todo | kith-web, kith-ui | 聊天内容和输入控件可被浏览器无障碍树识别，键盘及读屏检查通过 | P2 |
| K-197 | 系统图标切换 | todo | kith-ui, kith-desktop | Windows 任务栏和 Wayland 桌面的运行时图标跟随用户在外观设置中的选择 | P2 |
| K-085 | 文档插件 | todo | 新插件 crate | 可选进程插件：读写 docx / pdf / xlsx，声明对应权限与能力 | P1；具体格式范围待定 |
| K-086 | 定时任务插件 | todo | 新插件 crate, kith-store | 可选进程插件：任务级授权；无头运行时没有审批人则询问按拒绝处理；任务数据由插件自己的迁移或 `plugin_kv` 存储 | P2 |
| K-094 | 浏览器控制插件 | todo | 新插件 crate | 可选进程插件：浏览器控制，R3 逐动作审批 | P2 |
| K-095 | 桌面控制插件 | todo | 新插件 crate | 可选进程插件：桌面控制，R3 逐动作审批，声明 `DesktopControl` 能力 | P2 |
| K-096 | `Wasm` runtime（wasmtime + WIT） | todo | kith-plugin-api, kithd | 支持加载 WASM 插件并按声明能力约束执行 | P2 |
| K-109 | 评估：原生移动端 | todo | docs | 评估是否开发原生 iOS / Android 客户端并记录结论 | P2 |
| K-257 | MCP 工具自动按需检索（Tool Search） | todo | kith-core, kithd | 在 `on_demand` + `plugin_load` 基础上升级为工具粒度按需加载：增加内置 `tool_search` 工具按名称和描述检索 MCP 工具并解锁完整 schema；每轮按 MCP 工具数量或 schema 大小自动在全量暴露与延迟加载间切换，同时尊重 `mcp.json` 中显式配置的 `load`；补单元测试 | P2 |
| K-149 | 插件能力授权：安装时逐项确认 | todo | kithd, kith-plugin-api | 安装插件时展示声明的 capabilities，逐项授予；未授予的能力在运行时被拒绝 | P2；当前默认授予全部声明能力 |
| K-151 | 数据库备份与升级前自动备份 | todo | kith-store, kith | `kith backup` 使用 `VACUUM INTO` 生成备份；数据库迁移前自动备份；补充恢复步骤文档和测试 | P2 |
| K-152 | 用户可配置 hooks 与 SessionStart/End 触发 | todo | kith-core, kithd | 在配置中声明 shell hooks（`PreToolUse`、`PostToolUse`、`Stop` 等）；实际触发 `SessionStart`、`SessionEnd`；hooks 只能收紧权限 | P2 |
| K-153 | 本地模型预设（Ollama 等） | todo | kithd, kith-core | `providers.toml` 提供 Ollama / LM Studio 预设；无 API key 可用；未声明工具能力的模型降级处理 | P2 |
| K-155 | 数据保留与清理策略 | todo | kith-store, kith | 可配置会话和事件的保留期并提供清理命令，保持 `tool_calls` 追加式约束 | P2 |
| K-156 | MCP 的 OAuth 授权 | todo | kithd | 远程 MCP 服务需要 OAuth 时完成授权流程并刷新令牌，令牌存入系统钥匙串 | P2 |
| K-231 | 支持 Web 连接多台服务 | todo | kith-ui, kith-web, kith-client, kithd | 由一台受信任的 `kithd` 转发到其他 `kithd`，浏览器只连接页面来源，验证认证与浏览器网络限制 | P2 |
