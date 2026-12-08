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
