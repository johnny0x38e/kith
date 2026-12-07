Hand-constructed SSE fixtures that follow the response format documented at
https://api-docs.deepseek.com/api/create-chat-completion and /guides/thinking_mode (field names,
chunk shape, `reasoning_content` deltas, usage on the final content chunk, `: keep-alive` comments,
`data: [DONE]`). They are **not live recordings** (no API key was available); replace/add real
captures with `curl -N` once a key exists. `length_openai_usage.sse` is OpenAI-style (usage in a
trailing chunk with empty `choices`) to cover the generic adapter.
