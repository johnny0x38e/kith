## CLI、桌面端、Web 端共用的界面文案，以及 kithd 返回的消息。
## 键名：<区域>-<名称>。变量用 $名称。en 与 zh-CN 必须保持同步（有测试检查）。

app-name = Kith
app-tagline = 你的编程助手

chat-placeholder = 想问什么都可以……
chat-send = 发送
chat-interrupt = 停止
chat-thinking = 思考中……

permission-title = 需要你的许可
permission-allow-once = 仅此一次
permission-allow-always = 总是允许
permission-deny = 拒绝
permission-summary = { $tool } 想要对 { $resource } 执行 { $action }

items-count = { $n } 项

memory-pending = 有 { $n } 条记忆等待你确认
memory-confirm = 确认


## kithd 错误消息。线上传输的是稳定的错误码和参数，文本在这里本地化。
error-forbidden = 你没有权限执行此操作。
error-not-found = 未找到。
error-conflict = 内容已更改，请刷新后重试。
error-invalid-locale = 不支持的语言：{ $locale }。
error-rate-limited = 请求过于频繁，请在 { $seconds } 秒后重试。
error-provider-auth = 模型服务商拒绝了 API 密钥。
error-context-overflow = 对话内容超出了该模型的上下文长度。

## 桌面和 Web 的界面文案。键必须和 `kith-ui` 的查找一致。
app-connected = kithd 已连接
link-connecting = 正在连接…
palette-search = 搜索命令或会话
palette-commands = 命令
palette-empty = 没有匹配项
palette-show-files = 查看工作目录文件
palette-toggle-theme = 切换主题
palette-toggle-sidebar = 展开或收起会话侧栏
toolbar-search = 搜索与命令
toolbar-theme-light = 切换到亮色
toolbar-theme-dark = 切换到暗色
toolbar-drawer-show = 显示右侧面板
toolbar-sidebar-hide = 收起会话侧栏
toolbar-sidebar-show = 展开会话侧栏
toolbar-drawer-hide = 收起右侧面板
sidebar-sessions = 会话
sidebar-new-session = 新会话
session-untitled = 未命名会话
settings-language = 界面语言
settings-new = 新会话默认设置
settings-model = 服务提供方和模型（留空使用 owner 默认值）
settings-default-mode = 默认权限模式
settings-current-mode = 当前会话权限模式（立即生效）
settings-save = 保存默认设置
settings-close = 关闭
settings-logout = 退出登录
settings-invalid-model = 请输入 provider/model，例如 deepseek/deepseek-chat。
settings-link-closed = 服务连接已关闭
sidebar-settings = 设置
chat-attach = 添加附件
tool-status-running = 运行中
tool-status-done = 已完成
tool-status-error = 失败
approval-reason = 拒绝理由（选填）
approval-subagent = 子代理
approval-disconnected = 连接已关闭，审批未发送
approval-back = 返回
approval-wildcard = 规则中的 * 可以匹配任意字符，包括路径分隔符。
approval-scope-session = 仅本会话
approval-risk-r0 = 只读
approval-risk-r1 = 本地修改
approval-risk-r2 = 执行命令
approval-risk-r3 = 对外可见
mode-manual = 手动审批
mode-accept-edits = 自动接受编辑
mode-auto = 自动
mode-plan = 仅规划
mode-dont-ask = 不询问
drawer-title = 活动
drawer-tab-tools = 工具活动
drawer-tab-files = 文件
drawer-tab-approvals = 审批
drawer-tab-memory = 记忆
files-refresh = 刷新文件树
files-no-cwd = 当前会话未设置工作目录
files-empty = 目录为空
files-truncated = 部分目录条目较多，仅显示前 1000 项
files-hint = 点击文件在对话中引用
drawer-tools-empty = 暂无工具调用
drawer-todos-title = 任务清单
todo-status-pending = 待办
todo-status-in-progress = 进行中
todo-status-completed = 已完成
tool-collapse = 收起详情
tool-expand = 展开详情
tool-input = 输入参数
tool-output = 执行结果
diff-preview = 改动预览
diff-mode-unified = 合并
diff-mode-split = 分栏
drawer-approvals-empty = 没有待处理的审批
drawer-memory-hint = 冲突时项目记忆优先于全局记忆
memory-scope-project = 项目
memory-project-desc = 在当前项目中使用
memory-scope-global = 全局
memory-global-desc = 在所有项目中使用

## CLI 文案（`kith run` / `kith daemon`）。
cli-permission-prompt = [a] 仅此一次 / [A] 本会话总是允许 / [d] 拒绝 / [d <理由>]：
cli-permission-risk = 风险级别：{ $risk }
cli-permission-subagent = 子代理：{ $name }
cli-tool-started = [工具] { $name }
cli-tool-done = [工具] { $name }（{ $status }）
cli-tool-ok = 成功
cli-tool-error = 失败
cli-retrying = 将在 { $seconds } 秒后重试（第 { $attempt }/{ $max } 次）……
cli-stopped = 已停止：{ $reason }
cli-error = 错误：{ $message }
cli-daemon-running = kithd 正在运行（pid { $pid }，版本 { $version }，{ $url }）
cli-daemon-running-no-pid = kithd 正在运行（版本 { $version }，{ $url }）
cli-daemon-stopped = kithd 未运行（{ $url }）
cli-daemon-started = 已启动 kithd（pid { $pid }，{ $url }）
cli-daemon-already-running = kithd 已在运行（{ $url }）
cli-daemon-stopped-ok = 已停止 kithd（pid { $pid }）
cli-daemon-not-running = kithd 未在运行
cli-daemon-installed = 已通过 { $backend } 安装并启动 kithd 用户级服务（{ $path }）。
cli-daemon-uninstalled = 已卸载 kithd 用户级服务（{ $path }）。
cli-question-title = Kith 向你提问
cli-question-prompt = 回答：
cli-question-options-prompt = 请输入编号或直接输入回答：
cli-question-options-only-prompt = 请输入选项编号：
cli-chat-welcome = 已开始对话会话 { $session }。输入 /help 查看命令，/exit 退出，Ctrl+C 中断当前回复。
cli-chat-resumed = 已恢复对话会话 { $session }（共 { $messages } 条消息）。
cli-chat-help = 命令：/mode [plan|manual|accept-edits|auto|dont-ask]、/session、/help、/exit
cli-chat-session = 当前会话：{ $session }
cli-chat-mode = 权限模式：{ $mode }
cli-chat-invalid-mode = 未知权限模式：{ $mode }。可选：plan、manual、accept-edits、auto、dont-ask。
cli-chat-interrupting = 正在中断当前回复……
cli-chat-bye = 再见。
cli-plugin-empty = 当前没有已安装的插件。
cli-plugin-enabled = 已启用插件 { $id }（{ $state }）。
cli-plugin-disabled = 已禁用插件 { $id }（{ $state }）。
cli-plugin-reloaded = 已重新加载插件 { $id }（{ $state }）。
