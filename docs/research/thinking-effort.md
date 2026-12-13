# Thinking / reasoning effort 能力调研

> 状态：调研记录。K-177 的方案已于 2026-12-13 确认、2026-12-14 补充，决定见 [ROADMAP §2.6](../plan/ROADMAP.md#26-思考模式模型目录与-provider-顺序2026-12-13--2026-12-14johnny-决定)，设计见 [architecture §10.2](../architecture.md#102-思考模式与模型目录k-1772026-12-13-确认2026-12-14-补充)；本文只留各家接口的事实。核对日期：2026-12-11（Asia/Singapore）。
> 范围：OpenAI、Anthropic、DeepSeek 直连 API，以及 Command Code、OpenRouter 聚合 API。先用 Context7 查询五家的文档，再核对各家官方文档及可公开读取的模型列表；未发送需要密钥的推理请求。模型、别名、路由及文档会变化，以下模型例子只反映核对时的信息。

## 结论与边界

- 同名 `low`、`high` 等档位可作为共同的选择词，但不代表不同模型使用相同数量的 token、达到相同推理深度或具有同一行为。Anthropic 的 effort 还影响文字和工具调用，而不仅是 thinking。即使同一厂商的不同模型，档位的实际效果也可能不同。参见 [OpenAI reasoning 指南](https://developers.openai.com/api/docs/guides/reasoning)和 [Anthropic effort 指南](https://platform.claude.com/docs/en/build-with-claude/effort)。
- 默认、省略参数、关闭 thinking、降低 effort、隐藏 thinking 内容是不同操作。有的模型始终开启 thinking，有的只提供 token 数上限，有的默认就开启；隐藏内容也不一定减少费用。统一档位是否包含 `off`、`default`，以及遇到不支持的档位如何处理，仍需决定。
- 模型列表的能力信息并不一致：Anthropic、DeepSeek 和 OpenRouter 已公开部分机器可读能力；OpenAI 列表参考只列基本信息；Command Code 本次公开列表样本包含支持的端点，未包含 effort 能力。字段缺失的含义取决于各家的接口规定，不能统一当作支持或不支持。
- 即使模型同时提供 Chat Completions 和 Messages，也不能只按模型名称选择参数：端点、网关转译、上游模型和参数组合均可能影响有效值。用户配置可记录无法自动发现的信息，但其作用范围、优先级和校验方式尚未决定。
- Kith 当前已有 `ModelPrefs.thinking` 的 `default/off/low/high/max`；[进度记录](../plan/PROGRESS.md)说明普通对话请求尚未读取该配置。本文不把现有枚举视为已确认的最终产品设计。

## 模型列表能提供什么

| API                                                                                                                                      | 官方列表中与本题有关的信息                                                                                                                           | 能力边界                                                                                                                                                                                                                            |
| ---------------------------------------------------------------------------------------------------------------------------------------- | ---------------------------------------------------------------------------------------------------------------------------------------------------- | ----------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| [OpenAI `/v1/models`](https://developers.openai.com/api/reference/resources/models/methods/list)                                         | 文档列出 ID、创建时间、所有者、关闭日期等基本字段。                                                                                                  | 列表参考未列支持的 effort 值或 thinking 开关；具体支持情况见模型页面与 reasoning 指南。                                                                                                                                             |
| [Anthropic `/v1/models`](https://platform.claude.com/docs/en/api/models/list)                                                            | `capabilities.effort` 包含支持状态及各档支持状态；`capabilities.thinking.types` 分别描述 `adaptive`、`enabled`、`disabled`、`between_tools`。        | `capabilities` 可为 `null`；各 type 显示可接受，也不保证与任意 effort 组合都可用。列表示例是接口示意，不能代替指定模型实际返回或模型文档。                                                                                          |
| [DeepSeek `/models`](https://api-docs.deepseek.com/api/list-models/)                                                                     | 可提供 `effort.supported_levels` 和 `effort.default_level`，以及按协议区分的其他能力。                                                               | 官方说明信息不可用时元数据可省略；`supported_levels` 只列 thinking 开启时的档位，特意不含关闭用的 `none`，不能据此认为无法关闭。                                                                                                    |
| [Command Code `/provider/v1/models`](https://api.commandcode.ai/provider/v1/models)                                                      | 2026-12-11 不带凭据读取的列表包含 ID、名称、上下文长度和 `supported_endpoints`。                                                                     | 本次响应未看到 effort、thinking 开关或各请求参数能力；这只是当时样本，不排除接口将来增加字段。[Provider API 文档](https://commandcode.ai/docs/provider)承诺用 `supported_endpoints` 选路由，未逐模型列出强度规则。                  |
| [OpenRouter `/api/v1/models`](https://openrouter.ai/docs/guides/best-practices/reasoning-tokens#discovering-per-model-reasoning-options) | `supported_parameters` 列参数名；部分模型有 `reasoning.supported_efforts`、`default_effort`、`default_enabled`、`mandatory`、`supports_max_tokens`。 | 参数名本身不表示所有档位均有效。文档称 `supported_efforts: null` 表示网关接受所有 effort 值；字段省略表示模型未公开 effort 选择。动态路由模型和非 reasoning 模型可能省略 `reasoning`，不能把缺失对象一概解释为明确不支持 thinking。 |

OpenRouter 的 [实时模型列表](https://openrouter.ai/api/v1/models)在本次核对时例如将 `qwen/qwen4-35b-a3b` 标为支持 `xhigh/high/low/none`，而 `minimax/minimax-m4` 标为 `mandatory: true`；这只是网关当时发布的元数据，不证明其他提供商的同名模型有相同行为。列表会随时间变化。

## OpenAI 直连

- Responses API 使用 `reasoning.effort`；Chat Completions 使用 `reasoning_effort`。官方参考列出 `none/minimal/low/medium/high/xhigh/max`，同时明确不是所有模型支持所有值；默认值也随模型变化，不能把参考页面的通用默认值当成所有模型的默认值。[Responses 请求参考](https://developers.openai.com/api/reference/resources/responses/methods/create)、[reasoning 指南](https://developers.openai.com/api/docs/guides/reasoning)。
- `none` 是部分模型的关闭 reasoning 档位，不是通用选项。例如 [GPT-5.5](https://developers.openai.com/api/docs/models/gpt-5.5)列出 `none/low/medium/high/xhigh`，默认 `medium`；reasoning 指南称 GPT-6 Astra 和 GPT-6.2 Astra 等拒绝 `none` 并返回 400。具体值以选中模型和端点的文档为准。
- 原始 reasoning token 不通过 API 直接展示，但占用上下文窗口、按输出 token 计费；部分模型可请求 reasoning summary。`max_output_tokens` 限制 reasoning 和可见输出的总量，过低时可能在出现可见答案前结束。[reasoning 指南](https://developers.openai.com/api/docs/guides/reasoning)。
- 同一模型支持两个端点不保证两个端点的工具能力相同。例如官方指南称 GPT-6 Astra 和 GPT-6.1 Sol 的 Chat Completions 不支持 function calling，而推荐通过 Responses 使用。是否需要增加端点支持属于另一个设计问题。

## Anthropic 直连

`thinking` 控制 thinking 模式，`output_config.effort` 控制整个回答的工作量，二者是不同参数。effort 支持 `low/medium/high/xhigh/max` 的哪个子集取决于模型；`adaptive` 是 thinking 模式，不是 effort 值。较高 effort 可能增加输出 token、延迟和费用，但不是严格 token 上限。[effort 指南](https://platform.claude.com/docs/en/build-with-claude/effort)。

| 模式或参数                                       | 官方说明                                                                                                                                                                                                     |
| ------------------------------------------------ | ------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------ |
| `thinking: {"type":"adaptive"}`                  | 在支持的模型上由模型决定何时以及思考多少，配合 `output_config.effort` 调节。                                                                                                                                 |
| `thinking: {"type":"enabled","budget_tokens":N}` | 手动 extended thinking；官方 SDK 说明 `N` 至少 1024 且小于请求的 `max_tokens`。Claude 4.6 可用但已弃用，Claude 4.7 及以后多数模型拒绝；Claude 4.5 及以前支持 thinking 的模型只提供此模式。具体例外见官方表。 |
| `thinking: {"type":"disabled"}`                  | 某些模型支持关闭，另一些始终开启或只允许在部分 effort 下关闭。                                                                                                                                               |
| `thinking: {"type":"between_tools"}`             | 官方表将其列为 Sonnet 5.5 的特殊模式：不在回答前 thinking，工具调用之间的短更新仍以 thinking block 返回；仅 `high` 及以下可用。                                                                              |

来源：[thinking 支持与错误表](https://platform.claude.com/docs/en/build-with-claude/thinking-troubleshooting#thinking-support-defaults-and-rejected-configurations-by-model)、[官方 SDK 的 enabled 参数定义](https://github.com/anthropics/anthropic-sdk-python/blob/main/src/anthropic/types/thinking_config_enabled_param.py)。例如 Opus 5.5 的 adaptive thinking 始终开启，发送 `disabled` 返回 400；Opus 5 与 Haiku 5.5 在 `high` 或以下接受 `disabled`，和 `xhigh/max` 组合时返回 400。独立字段都标支持，并不保证组合有效。

Anthropic 的 effort 可与关闭 thinking 一起影响其他输出，也可与部分模型的手动 `budget_tokens` 一起使用；Opus 4.5 是官方指出的支持 effort 的 extended-thinking-only 模型。thinking token 计入 `max_tokens`；返回内容可能是摘要或省略显示，工具调用等场景可能需要原样回传带签名的 thinking block。改变 thinking 配置或顶层 effort 还可能影响 prompt cache。[effort 指南](https://platform.claude.com/docs/en/build-with-claude/effort)、[thinking 排错](https://platform.claude.com/docs/en/build-with-claude/thinking-troubleshooting)。

## DeepSeek 直连

以下是当前 [Chat Completions 参考](https://api-docs.deepseek.com/api/create-chat-completion/)和 [thinking 指南](https://api-docs.deepseek.com/guides/thinking_mode/)描述的接口，不应自动推广到其他网关承载的 DeepSeek 模型。

- `thinking.type` 可设 `enabled` 或 `disabled`；`reasoning_effort` 的实际档位为 `low/high/max`，`none` 关闭 thinking。省略 `thinking` 时由 `reasoning_effort` 决定；两者均省略则默认开启，默认强度 `high`。如果显式提供 `thinking`，其 `type` 在模式选择上优先于 `reasoning_effort`。
- 兼容映射：`minimal → low`、`medium → high`、`xhigh → high`；thinking 指南另列 `ultra → max`。这是 DeepSeek 自己的映射，并非所有模型的通用规则。指南和 Chat Completions 参考的枚举写法并不完全相同：参考列出主要值并在文字中说明兼容值，对 `ultra` 未作同样声明。
- 同一指南将 Responses 格式写为 `reasoning.effort`，Anthropic 格式使用 `thinking.type` 和 `output_config.effort`。必须按选用协议查具体接口，不能把 Chat Completions 字段直接套进 Messages。
- thinking 模式下 `temperature` 等参数可能被接受但不起作用；`top_p` 行为因模型和模式而异。Chat Completions 的强制工具选择 `required` 或指定函数与 thinking 不兼容，文档描述会返回 400；声明 web 工具时 `required` 有单独处理。[请求参考](https://api-docs.deepseek.com/api/create-chat-completion/)。
- thinking 返回 `reasoning_content`。指南称请求携带 `tools` 时，之后请求需完整回传各轮 reasoning 内容，否则会返回 400；不携带 `tools` 时以指南所述规则处理。输出上限涵盖生成内容，reasoning token 可出现在 usage 明细中。[thinking 指南](https://api-docs.deepseek.com/guides/thinking_mode/)、[请求参考](https://api-docs.deepseek.com/api/create-chat-completion/)。

## Command Code 聚合 API

[Provider API 文档](https://commandcode.ai/docs/provider)称 Chat Completions、Responses、Messages 分别使用对应的 OpenAI 或 Anthropic 请求格式，并提供每个模型的 `supported_endpoints`。文档当前称 Claude 使用 Messages；部分开放模型同时支持多种端点。2026-12-11 的[实时列表](https://api.commandcode.ai/provider/v1/models)中，`deepseek/deepseek-v4.1-flash` 同时列出 `/chat/completions`、`/responses`、`/messages`，而 `claude-sonnet-4-6` 只列 `/messages`。端点支持会变化，应以选中模型的实时列表为准。

该文档没有给出所有模型经过 Command Code 时的 effort 有效值、禁用方式、跨协议转译或是否忽略未知参数。格式兼容并不能证明 DeepSeek 直连的扩展字段在 Command Code 上同样生效，也不能证明 Messages 与 Chat 的同名设置有相同效果；需按网关的进一步文档或真实请求确认。特别是同一个双端点模型，不能因为同时支持两条路由就合并成一种未经验证的参数映射。

Command Code 的 [BYOK 文档](https://commandcode.ai/docs/byok)还提到其 CLI 配置中的 `reasoning` 和 `reasoningEfforts`，但那是用户向 Command Code CLI 配置第三方 provider 的字段，并非上述 Provider API 模型列表承诺返回的元数据，不能混为一谈。

## OpenRouter 聚合 API

[reasoning 指南](https://openrouter.ai/docs/guides/best-practices/reasoning-tokens)对 Chat Completions 和 Responses 提供统一 `reasoning` 对象：`effort` 可用的网关词汇包括 `none/minimal/low/medium/high/xhigh/max`；`max_tokens` 指定 reasoning token 上限；`enabled` 控制启用。实际可用值需看模型元数据、端点与上游支持。文档称对仅支持另一种方式的模型会在 effort 和 token 上限之间换算；其中给出的百分比是网关转换规则，不是各原生模型对同名 effort 的通用保证。

- 关闭可使用 `reasoning.effort: "none"` 或 `reasoning.enabled: false`，但 `mandatory: true` 的模型不能据此关闭，指南明确称不要给这类模型发送 `none`。`reasoning.exclude: true` 只在 Chat Completions 隐藏返回的 reasoning 内容，模型仍会 reasoning，token 仍计费并占输出上限；Responses 忽略该字段。
- 在 Anthropic Messages 端点，网关将 `thinking` 和 `output_config.effort` 归一化。官方称 `adaptive` 与 effort 同时发送时，Claude 原样收到两者，其他模型按 effort 转译；手动 `budget_tokens` 与 effort 同时发送时，Claude 收到两者，其他模型只收到 effort，token 上限不转发。`disabled` 与 effort 同时发送时关闭 reasoning，但 Claude 仍收到 effort，因为 Anthropic 将其应用于整个输出。不能假设所有下游都保留两项控制。
- 文档存在一处需要确认的表述差异：开头示例要求 `reasoning.effort` 和 `reasoning.max_tokens` 二选一；模型能力说明的 `supports_max_tokens` 项又写可发送其中之一或同时发送。未经核实前不能认定同时发送在统一接口上可靠；上条 Messages 原生两字段的网关处理有单独说明。
- OpenRouter 说明 reasoning token 通常按输出 token 计费，并在多数提供商处占总输出上限；耗尽上限可能产生没有可见答案的响应。不同模型返回原文、摘要、加密内容或不返回 reasoning 内容；工具循环可能需要按原样回传结构。[reasoning 指南](https://openrouter.ai/docs/guides/best-practices/reasoning-tokens)。

## OpenCode 多 provider 设计

[OpenCode V2 模型文档](https://opencode.ai/docs/models/#variants)把模型能力和命名变体分开：`capabilities.reasoning` 描述是否支持 reasoning、是否提供关闭开关、可选 effort 值和 thinking token 范围；OpenCode 根据能力和所用 provider 包生成变体。变体是模型下的命名配置，可设置参数、header 和请求体，用户可以新增或覆盖同名变体。`low`、`high`、`max` 并非每个模型都有；选择不存在的变体会报错。

[配置优先级](https://opencode.ai/docs/models/#options)是 provider、模型、变体依次覆盖；[provider 文档](https://opencode.ai/docs/providers/)也支持为模型指定协议包及兼容性设置。[reasoning 兼容性](https://opencode.ai/docs/models/#reasoning)可为 OpenAI Chat 指定 reasoning 内容字段，供流式读取与后续消息回传使用。

OpenCode 的目录来自 [models.dev](https://models.dev)、provider 集成和用户配置；Kith 在 2026-12-11 决定不依赖 models.dev；2026-12-14 改为在构建时用 models.dev 的数据生成内置模型目录的快照，运行时仍不访问它（[ROADMAP §2.6](../plan/ROADMAP.md#26-思考模式模型目录与-provider-顺序2026-12-13--2026-12-14johnny-决定)）。Kith 可以参考模型能力、变体和覆盖规则，用服务商公开信息、内置资料和用户配置填充；这不意味着能自动获得每个模型的完整能力信息。OpenCode 对未知自定义模型有文档列出的回退假设，Kith 是否采用同样的假设仍待讨论。

## 留待讨论和验证

1. Kith 的共同档位具体有哪些？`default` 表示完全省略哪些字段，是否允许用户单独设置开关和 effort，如何呈现某些模型无法关闭的状态？
2. 自动发现到的信息、用户配置、内置已知模型资料冲突时谁优先？列表为空、字段缺失、明确不支持、服务不可达和旧缓存是否分别处理？配置按 provider、模型、端点还是更细的上游路由保存？
3. 模型不支持用户选定档位时，是报错、请求用户调整，还是经明确告知后映射到其他值？`max` 不总等于 `xhigh`；不能把档位缺失默默当作相邻档位。
4. 旧式 token 上限模型的数值由谁提供，如何与总输出上限配合？不同厂商的 effort 是行为信号或转换值，不能在没有依据时直接等同于某个 token 数。
5. Command Code 的每条端点实际如何处理目标模型的开关、强度和未知字段？OpenRouter 文档关于同时发送 `effort` 与 `max_tokens` 的差异如何解释？需要官方进一步说明或在用户授权、具备凭据时做针对性的真实请求；本次没有做这些请求。
6. 切换档位是否作用于当前会话、下次请求、项目或全局；如何保留用户设定、显示实际使用值及处理模型别名更新？这些属于产品与实现设计，本文不作决定。
