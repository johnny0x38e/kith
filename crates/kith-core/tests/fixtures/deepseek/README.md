SSE fixtures for `deepseek_provider` tests.

Live captures recorded from `https://api.deepseek.com/chat/completions` (`deepseek-flash`, 2026-12-07,
API key omitted; no credentials are present in response bodies):

- `thinking_text.sse`: thinking enabled (`reasoning_effort: "low"`), Chinese reasoning + final answer,
  `finish_reason: "stop"`, usage with `completion_tokens_details.reasoning_tokens` and cache fields.
- `thinking_tool_calls.sse`: thinking enabled, parallel fragmented `tool_calls` (`get_date` and
  `plugin__weather__get`), `finish_reason: "tool_calls"`, usage with reasoning tokens.
- `length_stop.sse`: thinking disabled, `max_tokens: 8`, `finish_reason: "length"`.

Synthetic fault-injection / generic OpenAI-compatible edge cases (cannot be triggered deterministically
on a healthy endpoint):

- `invalid_arguments.sse`: malformed tool-call JSON preserved verbatim as raw text.
- `truncated.sse`: mid-stream disconnect before `[DONE]`.
- `length_openai_usage.sse`: OpenAI-style trailing usage chunk with empty `choices`.
