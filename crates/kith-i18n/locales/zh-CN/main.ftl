## CLI、桌面端、Web 端共用的界面文案，以及 kithd 返回的消息。
## 键名：<区域>-<名称>。变量用 $名称。en 与 zh-CN 必须保持同步（有测试检查）。

app-name = Kith
app-tagline = 你的家庭与团队助手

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
memory-source = 由 { $user } 通过 { $profile } 添加

profile-locked = 此配置已被管理员锁定。

## kithd 错误消息。线上传输的是稳定的错误码和参数，文本在这里本地化。
error-forbidden = 你没有权限执行此操作。
error-forbidden-admin = 此操作需要管理员权限。
error-not-found = 未找到。
error-conflict = 该内容已被他人修改，请刷新后重试。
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
palette-toggle-theme = 切换主题
palette-toggle-sidebar = 展开或收起会话侧栏
toolbar-search = 搜索与命令
toolbar-theme-light = 切换到亮色
toolbar-theme-dark = 切换到暗色
toolbar-drawer-show = 显示右侧面板
toolbar-sidebar-hide = 收起会话侧栏
toolbar-sidebar-show = 展开会话侧栏
toolbar-drawer-hide = 收起右侧面板
profile-coding = 编码
profile-daily = 日常助手
sidebar-sessions = 会话
sidebar-new-session = 新会话
session-untitled = 未命名会话
sidebar-today = 今天
sidebar-earlier = 更早
sidebar-workspace-household = 家庭
sidebar-workspace-team = 团队
settings-language = 界面语言
settings-new = 新会话默认设置
settings-model = 服务提供方和模型（留空使用 Profile 默认值）
settings-default-mode = 默认权限模式
settings-profile-default = 跟随 Profile
settings-current-mode = 当前会话权限模式（立即生效）
settings-save = 保存默认设置
settings-close = 关闭
settings-invalid-model = 请输入 provider/model，例如 deepseek/deepseek-chat。
settings-link-closed = 服务连接已关闭
sidebar-settings = 设置
chat-attach = 添加附件
chat-mock-reply = 这是原型界面，尚未连接 kithd，所以暂时无法回复。
tool-status-running = 运行中
tool-status-done = 已完成
tool-status-error = 失败
tool-status-waiting = 等待审批
tool-status-denied = 已拒绝
approval-reason = 拒绝理由（选填）
approval-subagent = 子代理
approval-disconnected = 连接已关闭，审批未发送
approval-back = 返回
approval-wildcard = 规则中的 * 可以匹配任意字符，包括路径分隔符。
approval-allow = 允许
approval-scope-session = 仅本会话
approval-scope-profile = 此 Profile
approval-scope-user = 我的所有 Profile
approval-scope-workspace = 整个工作区（需管理员）
approval-allowed = 已允许
approval-denied = 已拒绝
approval-risk-r0 = 只读
approval-risk-r1 = 本地修改
approval-risk-r2 = 执行命令
approval-risk-r3 = 对外可见
approval-by-human = 手动
approval-by-rule = 规则
approval-by-mode = 模式
approval-by-classifier = 自动审核
mode-manual = 手动审批
mode-accept-edits = 自动接受编辑
mode-auto = 自动
mode-plan = 仅规划
mode-dont-ask = 不询问
drawer-title = 活动
drawer-tab-tools = 工具活动
drawer-tab-approvals = 审批
drawer-tab-memory = 记忆
drawer-tools-empty = 暂无工具调用
tool-collapse = 收起详情
tool-expand = 展开详情
tool-input = 输入参数
tool-output = 执行结果
drawer-tools-running = 进行中
drawer-tools-finished = 已完成
drawer-approvals-pending = 待处理
drawer-approvals-history = 最近决定
drawer-approvals-empty = 没有待处理的审批
drawer-memory-hint = 冲突时按 Profile > 用户 > 工作区 取值
memory-scope-profile = Profile
memory-scope-user = 用户
memory-scope-workspace = 工作区
memory-pending-tag = 待确认
memory-profile-desc = 仅当前 Profile 可见
memory-user-desc = 仅你本人，跨 Profile
memory-workspace-desc = 工作区成员共享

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
