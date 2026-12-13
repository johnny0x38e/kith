# 编码 agent 自动审批调研

> 状态：调研记录（K-088 已完成）。结论去向：[`architecture.md`](../architecture.md) §7.4。核对日期：2026-12-11（Asia/Singapore）。范围：官方文档与公开源码；没有运行各产品或发送真实模型请求。在线文档和默认值会变化；源码结论限定于所链接的提交。

## 结论

- Claude Code 的 Auto 和 Codex 的 Auto-review 都用独立模型审查，但审查范围取决于前面的权限规则和运行环境。已被规则放行的调用不一定经过模型；沙箱也是独立层。
- Claude Code 允许为客户端分类器选择模型，但仍使用会话所连接的 provider；服务端审查时该选择不控制服务端模型。Codex 的公开配置参考没有列出 Auto-review 专用的模型或 provider 配置；`review_model` 用于代码审查命令 `/review`，不能当成自动审批模型设置。
- OpenCode V2 公开的默认机制是规则匹配，官方插件示例展示了如何自行接模型审查。Gemini CLI 除规则引擎外还有默认关闭的 Conseca，使用 LLM 生成并执行临时安全规则；其部分错误返回 `allow`，不等于其他权限检查也被跳过。
- 审查输入通常只是部分对话，可能省略或截断信息。模型服务不可用、解析失败、上下文过长和明确判定危险是不同情况，不能统一解释为「用户未授权」。

## Claude Code

- **审批顺序**：Auto 通常先执行权限规则，再自动允许工作目录内的读取和编辑，其余操作交给分类器；有受保护路径、显式 `ask`、连接器交互等例外。服务端审查开启时，部分读取、编辑和沙箱内 shell 命令也等待服务端审查。宽泛的 shell allow 规则在 Auto 中被移除，窄规则通常保留；`autoMode.classifyAllShell` 可暂停 shell allow 规则。[权限模式与判断顺序](https://code.claude.com/docs/en/permission-modes#how-the-classifier-evaluates-actions)、[Auto 配置](https://code.claude.com/docs/en/auto-mode-config#suspend-shell-allow-rules)。
- **模型与 provider**：客户端单独发出的分类请求默认使用 Sonnet 5，文档列出会话模型、provider 可用性和 Anthropic 配置等例外。v2.1.302 起可用 `CLAUDE_CODE_AUTO_MODE_MODEL` 指定模型 ID，包括当前云 provider 的模型 ID；没有查到独立选择分类器 provider 的设置。服务端审查启用时由服务端判断，不使用该变量指定的模型。[模型选择](https://code.claude.com/docs/en/permission-modes#choose-the-classifier-model)。
- **输入**：客户端分类请求包含部分对话和待执行操作，包括用户消息、启动时加载的 `CLAUDE.md` 和工具调用，部分只读查询除外；不应假定拿到了全部文件内容或完整对话。对话压缩可能移除用户之前提出的边界。官方未在上述文档中给出统一的输入 token 数上限。[输入与费用](https://code.claude.com/docs/en/permission-modes#how-the-classifier-evaluates-actions)、[对话边界](https://code.claude.com/docs/en/permission-modes#boundaries-you-state-in-conversation)。
- **失败**：服务端不提供会话审查时，客户端可改发自己的分类请求；服务端对某次操作没有结果、请求失败或结果无法解析时，该操作不执行。对话过长时先尝试压缩；客户端分类请求仍放不下时，交互式会话对该操作转为人工审批，无人应答时不执行。服务端连续 10 个响应没有判定会停止当前回合；具体例外见官方错误说明。[服务端审查](https://code.claude.com/docs/en/permission-modes#server-side-classifier-review)、[错误与过长输入](https://code.claude.com/docs/en/errors#auto-mode-cannot-determine-the-safety-of-an-action)、[无服务端判定](https://code.claude.com/docs/en/errors#the-server-returned-no-safety-verdict)。

## Codex

- **审批顺序**：沙箱、命令规则和工具设置决定是否产生审批请求；`approvals_reviewer = "auto_review"` 将符合条件的请求交给审查 agent。需要 `on-request` 或允许对应审批类别的 granular 策略；`never` 不会产生可审查的交互审批。沙箱内已允许的动作不因此自动进入审查。[Auto-review](https://developers.openai.com/codex/sandboxing/auto-review)。
- **模型与 provider**：上述[配置参考](https://developers.openai.com/codex/config-file/config-reference)列出 `approvals_reviewer` 和 `auto_review.policy`，没有列出自动审批专用模型或 provider 选项。作为限定版本的实现例子，[源码 `a891c4d`](https://github.com/openai/codex/blob/a891c4d3251cd307568f6b915fd1861830932dea/codex-rs/core/src/guardian/review.rs)优先选择模型列表中的 `codex-auto-review`，没有时使用当前会话模型；[会话配置](https://github.com/openai/codex/blob/a891c4d3251cd307568f6b915fd1861830932dea/codex-rs/core/src/guardian/review_session.rs)克隆父会话配置。不能据此推断所有版本、托管环境或第三方 provider 都相同。
- **输入限制**：官方文档说审查者看到精简对话、相关工具调用及输出和审批请求，可做只读检查，不包含隐藏推理。[上述源码版本](https://github.com/openai/codex/blob/a891c4d3251cd307568f6b915fd1861830932dea/codex-rs/core/src/guardian/mod.rs)对消息和工具记录各设约 10,000 token 的限制，单条分别约 2,000、1,000 token，最多保留 40 条近期非用户记录；待审动作字符串上限约 16,000 token。实际按字节估算并截断，[选择逻辑](https://github.com/openai/codex/blob/a891c4d3251cd307568f6b915fd1861830932dea/codex-rs/core/src/guardian/prompt.rs)优先保留用户消息，可能省略其他记录。这些数字是该提交的实现细节，不是跨版本承诺。
- **失败**：[同一源码版本](https://github.com/openai/codex/blob/a891c4d3251cd307568f6b915fd1861830932dea/codex-rs/core/src/guardian/review.rs)在超时、会话错误和输出解析失败时阻止执行；超时单独报告，不等于模型明确判危险。显式拒绝会返回理由，要求寻找实质更安全的方案或请求用户。当前文档还描述连续拒绝阈值及 `/approve` 对单次重试的人工覆盖；重试仍经过审查。[失败行为](https://developers.openai.com/codex/sandboxing/auto-review#denials-and-failure-behavior)。

## OpenCode V2

- **规则**：`permissions` 按 action 和 resource 匹配 `allow`、`ask`、`deny`，最后匹配的规则生效；多个资源中任一 `deny` 即拒绝，否则有 `ask` 则询问。无匹配规则时为 `ask`，但内置基础规则先允许 `*`，对 `.env` 等读取另设例外，不能把「无匹配」误写成默认所有操作都询问。[权限文档](https://opencode.ai/docs/permissions)。
- **LLM 扩展**：官方权限文档描述的是规则，并未声称内置模型分类器；V2 [插件示例](https://docs.opencode.ai/docs/build/plugins/server#permissions-1)展示在 `permission.evaluate` hook 读取会话上下文、用指定 `providerID` 和模型生成判断，再设置 `allow`、`ask` 或 `deny`。显式配置的 `deny` 不调用该 hook。示例说明可以自行构建独立模型审查，不表示默认启用，也不规定插件必须如何处理超时、解析错误或输入截断。
- **其他失败边界**：无法安全解析的 shell 命令，在存在 shell deny 规则时返回扫描错误；否则对整个命令及外部目录请求审批。非交互客户端如何处理审批请求由客户端决定；这些是规则/扫描器行为，不是分类器失败行为。[扫描器与审批](https://opencode.ai/docs/permissions#scanner)。

## Gemini CLI

- **规则**：Policy Engine 根据工具名、参数及模式等条件选择最高优先级规则，结果为 `allow`、`deny` 或 `ask_user`；非交互环境将 `ask_user` 当成拒绝。`autoEdit` 自动允许部分编辑，`yolo` 有允许全部工具的高优先级规则；仍应按实际策略和其他检查理解。shell 重定向和命令替换有额外确认规则。[Policy Engine](https://geminicli.com/docs/reference/policy-engine)。
- **Conseca**：`security.enableConseca` 默认 `false`，开启后使用 LLM 根据用户提示动态生成工具安全策略，并对工具调用执行策略检查。[配置参考](https://geminicli.com/docs/reference/configuration#security)。在 [Google 源码 `3b93d2a`](https://github.com/google-gemini/gemini-cli/blob/3b93d2adadb078e516eb71c51b97d5150ff05c15/packages/core/src/safety/conseca/conseca.ts)中，策略生成输入是最近一轮用户文本和工具声明；[执行检查](https://github.com/google-gemini/gemini-cli/blob/3b93d2adadb078e516eb71c51b97d5150ff05c15/packages/core/src/safety/conseca/policy-enforcer.ts)输入是该工具的策略和工具调用参数，不是完整会话。未查到 Conseca 专用输入长度上限。
- **模型与失败**：在该提交中，[策略生成](https://github.com/google-gemini/gemini-cli/blob/3b93d2adadb078e516eb71c51b97d5150ff05c15/packages/core/src/safety/conseca/policy-generator.ts)与执行都使用 `DEFAULT_GEMINI_FLASH_MODEL` 和会话的 content generator；没有在已查资料中找到 Conseca 独立 provider 或模型的公开设置。执行阶段模型请求异常、空响应或 JSON 解析错误时，检查器返回 `allow` 并附错误；生成阶段错误返回空策略。这个 `allow` 仅是 Conseca 的结果，不能推断独立策略引擎或其他检查的最终结果。

## 对 K-088 的待讨论项

以下是从以上证据提出的问题，不是其他产品已经采用的统一设计：

1. 明确规则、沙箱和分类器的顺序，以及哪些操作即使匹配 allow 仍需复查；单次人工批准应绑定到什么具体输入。
2. 分别定义模型明确拒绝、超时、服务不可用、输出无法解析、输入超长及人工无法响应时的行为；不要把错误当作批准或危险判定。
3. 明确发给分类器的用户意图、工具参数和历史范围、截断与敏感信息处理；记录哪些内容被省略，以及审查后参数改变时如何重新检查。
4. 决定分类模型和 provider 能否独立配置，provider 不支持、凭据不可用和模型不存在时如何提示；成本、延迟与审计记录也应纳入设计。
