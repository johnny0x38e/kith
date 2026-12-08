## Interface strings shared by CLI, desktop and web clients, and kithd messages.
## Keys: <area>-<name>. Variables use $names. Keep en and zh-CN in lockstep (a test enforces it).

app-name = Kith
app-tagline = Your household and team assistant

chat-placeholder = Ask anything...
chat-send = Send
chat-interrupt = Stop
chat-thinking = Thinking...

permission-title = Permission needed
permission-allow-once = Allow once
permission-allow-always = Always allow
permission-deny = Deny
permission-summary = { $tool } wants to { $action } { $resource }

items-count = { $n ->
    [one] { $n } item
   *[other] { $n } items
}

memory-pending = { $n ->
    [one] 1 memory is waiting for your confirmation
   *[other] { $n } memories are waiting for your confirmation
}
memory-confirm = Confirm
memory-source = Added by { $user } via { $profile }

profile-locked = This profile is locked by an admin.

## kithd error messages. The wire format carries a stable code plus params; the text is localized.
error-forbidden = You are not allowed to do that.
error-forbidden-admin = This needs an admin.
error-not-found = Not found.
error-conflict = The item was changed by someone else. Reload and try again.
error-invalid-locale = Unsupported language: { $locale }.
error-rate-limited = Too many requests. Try again in { $seconds } seconds.
error-provider-auth = The model provider rejected the API key.
error-context-overflow = The conversation is too long for this model.

## CLI strings (`kith run` / `kith daemon`).
cli-permission-prompt = [a]llow once / [A]lways (session) / [d]eny / [d <reason>]:
cli-permission-risk = Risk: { $risk }
cli-permission-subagent = Subagent: { $name }
cli-tool-started = [tool] { $name }
cli-tool-done = [tool] { $name } ({ $status })
cli-tool-ok = ok
cli-tool-error = error
cli-retrying = Retrying in { $seconds }s (attempt { $attempt }/{ $max })...
cli-stopped = Stopped: { $reason }
cli-error = Error: { $message }
cli-daemon-running = kithd is running (pid { $pid }, version { $version }, { $url })
cli-daemon-running-no-pid = kithd is running (version { $version }, { $url })
cli-daemon-stopped = kithd is not running ({ $url })
cli-daemon-started = Started kithd (pid { $pid }, { $url })
cli-daemon-already-running = kithd is already running ({ $url })
cli-daemon-stopped-ok = Stopped kithd (pid { $pid })
cli-daemon-not-running = kithd is not running
