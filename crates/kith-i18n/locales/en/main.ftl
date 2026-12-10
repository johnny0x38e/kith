## Interface strings shared by CLI, desktop and web clients, and kithd messages.
## Keys: <area>-<name>. Variables use $names. Keep en and zh-CN in lockstep (a test enforces it).

app-name = Kith
app-tagline = Your coding assistant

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
memory-pending-empty = No memories waiting for confirmation.
memory-edit = Edit
memory-reject = Reject
memory-save = Save
memory-cancel = Cancel
memory-edit-placeholder = Memory content
memory-confirm = Confirm


## kithd error messages. The wire format carries a stable code plus params; the text is localized.
error-unauthorized = Authentication required.
error-forbidden = You are not allowed to do that.
error-not-found = Not found.
error-conflict = The item changed. Reload and try again.
error-invalid-request = Invalid request.
error-invalid-locale = Unsupported language: { $locale }.
error-rate-limited = Too many requests. Try again in { $seconds } seconds.
error-provider-auth = The model provider rejected the API key.
error-context-overflow = The conversation is too long for this model.
error-invalid-manifest = Invalid plugin manifest.
error-capability-denied = The plugin does not have permission for this capability.
error-plugin-unavailable = The plugin is unavailable.
error-plugin-error = The plugin failed.
error-internal = Internal server error.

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
session-actions = Session actions
session-title = Title
session-title-placeholder = Session title
session-title-required = Enter a title.
session-rename = Rename
session-archive = Archive
session-unarchive = Unarchive
session-delete = Delete
session-delete-confirm = Confirm delete
session-delete-hint = This permanently deletes the session and its messages.

sidebar-sessions = Sessions
sidebar-new-session = New session
session-untitled = Untitled session
settings-language = Interface language
settings-provider = Provider
settings-provider-model = Model
settings-api-key = API key
settings-api-key-placeholder = Leave blank to keep the saved key
settings-provider-key-set = key saved
settings-provider-no-key = no key
settings-provider-save = Save provider
settings-provider-test = Test connection
settings-provider-testing = Testing connection…
settings-provider-connected = Connected.
settings-provider-failed = Test failed: { $message }
settings-provider-invalid = Choose a provider first.
settings-provider-invalid-model = Enter a model id without spaces or slashes.
settings-provider-key-required = Enter an API key for this provider.
settings-provider-saved = Provider settings saved.
settings-new = New session defaults
settings-model = Provider and model (leave blank for the owner default)
settings-default-mode = Default permission mode
settings-usage = Token usage
settings-usage-line = { $scope }: { $input } input / { $output } output tokens, ${ $cost }
settings-rules = Saved permission rules
settings-rules-empty = No saved rules.
settings-rule-delete = Delete
settings-rule-scope-global = Global
settings-rule-scope-project = Project
settings-rule-scope-session = Session
settings-current-mode = Current session permissions (applied immediately)
settings-save = Save defaults
settings-close = Close
settings-logout = Sign out
settings-invalid-model = Enter provider/model, for example deepseek/deepseek-chat.
settings-link-closed = The service connection is closed.
sidebar-settings = Settings
chat-attach = Add attachment
tool-status-running = Running
tool-status-done = Done
tool-status-error = Failed
approval-reason = Reason for denial (optional)
approval-subagent = Subagent
approval-disconnected = Connection closed. Your decision could not be sent.
approval-back = Back
approval-wildcard = The * in this rule matches any characters, including path separators.
approval-scope-session = This session only
approval-scope-project = This project
approval-scope-global = All projects
approval-risk-r0 = Read-only
approval-risk-r1 = Local edit
approval-risk-r2 = Run command
approval-risk-r3 = Externally visible
question-title = Question from Kith
question-answer-placeholder = Type your answer…
question-submit = Submit
question-cancel = Cancel
question-answer-required = Enter an answer.
question-disconnected = Connection closed. Your answer could not be sent.
mode-manual = Manual approval
mode-accept-edits = Accept edits
mode-auto-unavailable = Auto (not enabled, using Manual)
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
drawer-approvals-empty = No approvals waiting
drawer-memory-hint = On conflict, project memory takes precedence over global memory
memory-scope-project = Project
memory-scope-global = Global

## CLI strings (`kith run` / `kith daemon`).
cli-permission-prompt = [a]llow once / [A]lways (session) / [p]roject / [g]lobal / [d]eny / [d <reason>]:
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
cli-chat-help = Commands: /mode [plan|manual|accept-edits|dont-ask], /session, /help, /exit
cli-auto-unavailable = Auto mode is not enabled yet; using Manual.
cli-chat-session = Session: { $session }
cli-chat-mode = Permission mode: { $mode }
cli-chat-invalid-mode = Unknown mode: { $mode }. Use plan, manual, accept-edits, or dont-ask.
cli-chat-interrupting = Interrupting current turn...
cli-chat-bye = Bye.
cli-usage-session = Session
cli-usage-project = Project
cli-usage-overall = All
cli-usage-line = { $scope }: { $input } input / { $output } output tokens, ${ $cost }
cli-session-archived = [archived]
cli-session-renamed = Renamed.
cli-session-archived-done = Archived.
cli-session-unarchived = Unarchived.
cli-session-deleted = Deleted.
cli-session-delete-confirm = Pass --yes to delete this session.
cli-plugin-empty = No plugins installed.
cli-plugin-enabled = Enabled plugin { $id } ({ $state }).
cli-plugin-disabled = Disabled plugin { $id } ({ $state }).
cli-plugin-reloaded = Reloaded plugin { $id } ({ $state }).
