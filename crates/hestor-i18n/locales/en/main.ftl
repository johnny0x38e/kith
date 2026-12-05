## Interface strings shared by CLI, desktop and web clients, and hestd messages.
## Keys: <area>-<name>. Variables use $names. Keep en and zh-CN in lockstep (a test enforces it).

app-name = Hestor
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

## hestd error messages. The wire format carries a stable code plus params; the text is localized.
error-forbidden = You are not allowed to do that.
error-forbidden-admin = This needs an admin.
error-not-found = Not found.
error-conflict = The item was changed by someone else. Reload and try again.
error-invalid-locale = Unsupported language: { $locale }.
error-rate-limited = Too many requests. Try again in { $seconds } seconds.
error-provider-auth = The model provider rejected the API key.
error-context-overflow = The conversation is too long for this model.
