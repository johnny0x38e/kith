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

## Desktop and web chrome. Keep these in lockstep with the keys `kith-ui` looks up.
app-connected = kithd connected
link-connecting = Connecting…
palette-search = Search commands or sessions
palette-commands = Commands
palette-empty = No matches
palette-show-files = Show working directory files
palette-toggle-theme = Switch theme
palette-toggle-sidebar = Toggle session sidebar
toolbar-search = Search and commands
toolbar-theme-light = Switch to light
toolbar-theme-dark = Switch to dark
toolbar-drawer-show = Show side panel
toolbar-sidebar-hide = Hide session sidebar
toolbar-sidebar-show = Show session sidebar
toolbar-drawer-hide = Hide side panel
profile-coding = Coding
profile-daily = Daily assistant
sidebar-sessions = Sessions
sidebar-new-session = New session
session-untitled = Untitled session
sidebar-today = Today
sidebar-earlier = Earlier
sidebar-workspace-household = Household
sidebar-workspace-team = Team
settings-language = Interface language
settings-new = New session defaults
settings-model = Provider and model (leave blank for the profile default)
settings-default-mode = Default permission mode
settings-profile-default = Profile default
settings-current-mode = Current session permissions (applied immediately)
settings-save = Save defaults
settings-close = Close
settings-invalid-model = Enter provider/model, for example deepseek/deepseek-chat.
settings-link-closed = The service connection is closed.
sidebar-settings = Settings
chat-attach = Add attachment
chat-mock-reply = This is a prototype and is not connected to kithd, so it cannot reply yet.
tool-status-running = Running
tool-status-done = Done
tool-status-error = Failed
tool-status-waiting = Waiting for approval
tool-status-denied = Denied
approval-reason = Reason for denial (optional)
approval-subagent = Subagent
approval-disconnected = Connection closed. Your decision could not be sent.
approval-back = Back
approval-wildcard = The * in this rule matches any characters, including path separators.
approval-allow = Allow
approval-scope-session = This session only
approval-scope-profile = This profile
approval-scope-user = All my profiles
approval-scope-workspace = Whole workspace (admin)
approval-allowed = Allowed
approval-denied = Denied
approval-risk-r0 = Read-only
approval-risk-r1 = Local edit
approval-risk-r2 = Run command
approval-risk-r3 = Externally visible
approval-by-human = Manual
approval-by-rule = Rule
approval-by-mode = Mode
approval-by-classifier = Auto review
mode-manual = Manual approval
mode-accept-edits = Accept edits
mode-auto = Auto
mode-plan = Plan only
mode-dont-ask = Don't ask
drawer-title = Activity
drawer-tab-tools = Tool activity
drawer-tab-files = Files
drawer-tab-approvals = Approvals
drawer-tab-memory = Memory
files-refresh = Refresh file tree
files-no-cwd = This session has no working directory
files-empty = Directory is empty
files-truncated = Some directories were truncated to the first 1000 entries
files-hint = Click a file to reference it in chat
drawer-tools-empty = No tool calls
drawer-todos-title = Tasks
todo-status-pending = Pending
todo-status-in-progress = In progress
todo-status-completed = Done
tool-collapse = Collapse details
tool-expand = Expand details
tool-input = Input
tool-output = Result
diff-preview = Changes
diff-mode-unified = Unified
diff-mode-split = Split
drawer-tools-running = In progress
drawer-tools-finished = Finished
drawer-approvals-pending = Pending
drawer-approvals-history = Recent decisions
drawer-approvals-empty = No approvals waiting
drawer-memory-hint = On conflict, Profile overrides User overrides Workspace
memory-scope-profile = Profile
memory-scope-user = User
memory-scope-workspace = Workspace
memory-pending-tag = Pending
memory-profile-desc = Visible only in this profile
memory-user-desc = Only you, across profiles
memory-workspace-desc = Shared with workspace members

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
cli-daemon-installed = Installed kithd user service via { $backend } ({ $path }).
cli-daemon-uninstalled = Removed kithd user service ({ $path }).
cli-question-title = Question from Kith
cli-question-prompt = Answer:
cli-question-options-prompt = Choose a number or type an answer:
cli-question-options-only-prompt = Choose a number:
cli-chat-welcome = Started chat session { $session }. Type /help for commands, /exit to quit, Ctrl+C to interrupt.
cli-chat-resumed = Resumed chat session { $session } ({ $messages } messages).
cli-chat-help = Commands: /mode [plan|manual|accept-edits|auto|dont-ask], /session, /help, /exit
cli-chat-session = Session: { $session }
cli-chat-mode = Permission mode: { $mode }
cli-chat-invalid-mode = Unknown mode: { $mode }. Use plan, manual, accept-edits, auto, or dont-ask.
cli-chat-interrupting = Interrupting current turn...
cli-chat-bye = Bye.
cli-plugin-empty = No plugins installed.
cli-plugin-enabled = Enabled plugin { $id } ({ $state }).
cli-plugin-disabled = Disabled plugin { $id } ({ $state }).
cli-plugin-reloaded = Reloaded plugin { $id } ({ $state }).
