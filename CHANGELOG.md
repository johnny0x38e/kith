# Changelog

All notable changes to Kith are documented in this file.

The format follows [Keep a Changelog](https://keepachangelog.com/en/1.1.0/),
and versions follow [Semantic Versioning](https://semver.org/spec/v2.0.0.html).

Each version keeps `### English` and `### 简体中文` notes.

Alpha and beta releases are recorded here too. When the first formal release ships, this file is reset and starts from that release; pre-release entries are removed.

## [Unreleased]

### English

- Update the composer placeholder to mention `/` commands and `@` file references, and keep it visible when the composer is not focused.
- Show a faint shield icon with a tooltip on tool rows that the Auto-mode safety check allowed; denied calls keep the red badge.
- Add localized `kithd --help` and `kithd -h` output by parsing daemon options with clap.
- When the database schema differs, tell users to back up as needed, delete the `database/` folder in the data directory, and restart; the startup error shows the full database path.
- Show a greeting on the draft page that changes with the local time of day and includes the current project's name, if one is selected.

### 简体中文

- 输入框占位文字改为提示可用 `/` 调用命令、`@` 引用文件，未获得焦点时也保持显示。
- Auto 模式下，经安全检查放行的工具行末尾重新显示浅色盾牌图标，悬停提示「安全检查已允许」；拒绝时仍显示红色徽章。
- `kithd` 改用 clap 解析启动参数，新增本地化的 `kithd --help` 和 `kithd -h` 帮助输出。
- 数据库表结构不一致时，提示用户按需备份，然后删除数据目录下的 `database/` 文件夹并重新启动；启动错误中会显示数据库文件的完整路径。
- 草稿页的欢迎语随本地时间变化，选择了项目时会显示项目名称。

## [v0.1.0-beta.1] - 2026-12-29

### English

- Add online update checking and installation with Ed25519 manifest signature verification and SHA-256 asset verification (`kith-client::update`, `packaging/generate-manifest.sh`, `packaging/update-public-key.b64`, and `Prerelease` workflow integration). Desktop checks once per day on startup (configurable in Settings → About, supporting `stable` and `prerelease` channels, skip-version, `breaking_schema` confirmation, and active local-session checks), replaces `Kith.app` in place on macOS, launches the Inno Setup installer silently on Windows, and downloads `.deb`/`.rpm` packages with guided install commands on Linux. Server installations gain `kith upgrade` (`--check`, `--channel`, `--yes`, `--json`, `--dest`).
- Preserve the sandbox home mask when the workspace path uses a filesystem alias. Fix cross-platform CI line endings and process cleanup tests.
- Add server-persisted session and project pinning (`pinned_at` in SQLite, `pinned` on `PATCH /v1/sessions/{id}` and `PATCH /v1/projects/{id}`): pinning does not alter `updated_at` or `last_used_at`, archiving clears `pinned_at`, and archived or subagent sessions cannot be pinned. Show pinned sessions in a collapsible top Pinned sidebar section ordered by `pinned_at DESC` (removed from other groups to avoid duplicates), keep pinned projects at the top of Projects ordered by `pinned_at DESC`, surface pinned sessions first in the command palette with a pin icon, bundle Lucide `Pin` on desktop and Web, and add `kith session pin|unpin` and `kith project pin|unpin`.
- Add structured hover cards (`detail_tooltip`) for sidebar sessions (full title plus status-dot, folder, and clock metadata rows) and service cards (globe address, OS, server-icon `kithd` version, and optional status-dot rows without repeating the service name); add a matching clock icon to the conversation history preview timestamp.
- Add inline `/` command and `@` reference completion to desktop and mobile composers, including the draft page. `/` lists built-in commands (`/new`, `/mode`, `/compact`, `/fork`, `/rewind`, `/settings`), custom `commands/*.md`, and enabled skills; `@` lists built-in and custom subagents plus workspace files and directories (with subsequence fuzzy matching via `Browse::ProjectSearch` and `Browse::Search`). Add `GET /v1/extensions` (optional `project_id`) and expand `/<skill>` server-side only when the skill is enabled and not shadowed by a custom command.
- Keep task previews inside the composer tray, align task rows with file rows, and use danger-colored stop buttons. Task tabs separate commands, output, activity, and summaries. Render subagent output steps and final summaries as Markdown (including code-block copy actions, scrollable tables, math, and Mermaid diagrams), with a tinted task card, a collapsible activity block with concise tool rows (collapsed by default once completed), and an open-canvas summary section.
- Unify the content-tab subheader height (`CONTENT_HEADER_HEIGHT = 44 px`), horizontal inset, and full-bleed bottom divider across file, Markdown, artifact, diff, and full task tabs.
- Limit centered README headers to their intended scope, improve heading contrast, and load project images and badges in Markdown previews. Other HTTPS images require a click.
- Render common Mermaid diagrams and inline and display math locally in Markdown file and artifact previews.
- Customize Mermaid diagram rendering in Appearance & layout → Markdown preview with 9 themes (`Kith` default matching the active palette on a transparent background, `Studio`, `Tokyo`, `Aurora`, `Prism`, `Gruvbox`, `Paper`, hand-drawn `Sketch` via `rough-svg`, and `Monograph`) and 3 connector styles (`Curved`, `Rounded`, `Orthogonal`), plus cross-platform CJK sans/mono/serif font stacks and `devicePixelRatio`-scaled Web rasterization.
- Wrap Mermaid diagrams in a rounded card with axis-locked horizontal scrolling (`ScrollableMask` + `Scrollbar::horizontal`), a top-right copy-source and expand toolbar, and a zoom/pan lightbox modal supporting button, shortcut (`+`/`-`/`0`), and `Cmd`/`Ctrl`+wheel zoom, drag-to-pan, 2D scrolling, fit-to-view, actual size, and `Esc` to close.
- Show the number of memories in the memory settings header, keep each memory on one truncated line, and give the memory editor a taller text area. Each memory shows its update time in faint small text just left of the edit button, with the full time on hover; the list shows the most recently updated memory first by default, and a sort button beside the header count switches to oldest first when there are at least two memories.
- Rework permission rules UI: clarify how deny, allow, and ask rules apply across permission modes and scopes, replace the free-text action field with a two-level picker (common builtin categories plus searchable MCP/plugin server and tool pickers with `<server>.*` wildcard support, dynamic resource placeholders, and custom action round-tripping), and display friendly action labels in the saved rules list.
- Match `net.fetch` rules written as a bare host (`api.github.com`, `*.example.com`) against the requested URL's host, case-insensitively and only for the host (no substring matches; `*.example.com` covers subdomains only). Full-URL and `*` patterns keep matching the whole URL, and the settings hints now note that `shell.exec` rules match the whole command line so blocking `curl` or `wget` needs its own rule.
- Fix truncated memory extraction JSON and failed session title generation on effort-level reasoning models: compaction summaries, memory extraction, session titles, and connection tests now request the cheapest thinking level the model actually supports (for example `Effort(None)`, sent as `reasoning_effort: "off"` on Command Code) instead of `ThinkingMode::Off`, so thinking no longer consumes the small output budget. Log a warning when a memory extraction response stops at `max_tokens`.
- Simplify MCP configuration to global-only `<KITH_HOME>/mcp.json` with per-project toggles: support entering plain and secret env vars and HTTP headers directly in row-based forms (storing secrets in `credentials/api-keys.toml` with automatic cleanup and never returning plaintext secrets), and run local stdio MCP servers as one sandboxed process per project with cwd set to the project root (or `<KITH_HOME>/workspace` for sessions without a project).
- Narrow Artifacts collection to newly created deliverables: use an extension allowlist (images, audio/video, PDF, Office documents, CSV/TSV, archives, Markdown, and HTML) and exclude code, JSON/YAML/TOML, plain `.txt`, unknown/extensionless files, `shell` spill temp files, files outside the workspace or in `KITH_HOME` internals (the projectless workspace `<KITH_HOME>/workspace` still collects), and hidden/build directories. Overwriting or editing pre-existing files (including previously clean Git-tracked files) no longer creates artifacts, while regenerating or modifying an already-collected session artifact updates its existing record (including across session resume). Filter deliverables before capping at 8 per tool call, add `shell_job` and built-in `memory.*` tools to the built-in tool list, collect deliverables created in non-build gitignored output directories and by finished background shell jobs, and remove the unused `Code` kind filter chip from the Artifacts page while keeping legacy enum values decodable.
- Harden MCP sandbox, background shell logs, and session rewind: keep global MCP servers from writing `KITH_HOME`, resolve remote HTTP MCP credentials and proxy settings in `kithd` before spawning the sandboxed adapter, and extend the Windows plugin env allowlist (`SystemRoot`, `COMSPEC`, `PATHEXT`, `APPDATA`, `LOCALAPPDATA`); flush pre-registration background shell output in order (with consistent `[stderr]` markers), delete `shell.log` when deleting a session, and preserve its 16 MiB cap across restarts; combine checkpoint restore and message edit into one atomic `POST /v1/sessions/{id}/edit` flow (single SQLite transaction with disk rollback on failure, keeping the dialog open on error), reset in-memory todos and read-file tracking on rewind, and emit durable `SessionRewound` so live and reconnecting clients reload cleanly.
- Run long shell commands as background jobs: `shell` accepts `background: true` and returns a `job-N` handle right away; a foreground command that hits its timeout moves to the background instead of being killed, while pressing Stop on a running turn now actually stops the foreground command. A new `shell_job` tool reads new output since the last read, reports status and exit code, and stops a job (graceful exit, then a forced kill of its process group). Each session keeps the last 30,000 characters of a job in memory (finished jobs are capped) and appends overflow to an owner-only `shell.log`; command lines and output are redacted before they reach views, events, or the log. Jobs end when the process exits, is stopped, or kithd exits. Background jobs use the same OS sandbox and risk assessment as foreground `shell`.
- Add the task tray, task panel, and task tabs: the tray above the composer lists running background shells and subagents with elapsed time, stop, and open buttons; clicking a row opens a collapsible detail block between the conversation and the composer. The right-hand Tasks panel groups background shells, subagents, and to-dos (running first), shows status and elapsed time, and has stop buttons for running shells and subagents. Clicking an item opens a tab with the command, live output, and exit code for a shell, or the child's messages and summary for a subagent. New endpoints: `GET /v1/sessions/{id}/jobs`, `POST /v1/sessions/{id}/jobs/{job_id}/stop`, `GET /v1/sessions/{id}/subagents`, `GET /v1/sessions/{id}/subagents/{child}`, and `POST /v1/sessions/{id}/subagents/{child}/stop`. Stopping a subagent ends only its child session and keeps what it produced.
- Combine search and filters in the Changes and Files panels. Restore the permission selector next to the attachment button and increase spacing between user messages and replies.
- Unify outside-click blur across workspace, side panels, inline editors, settings, dialogs, and readonly code previews so pressing outside any text control blurs it and dismisses the virtual keyboard without clearing input or breaking enclosing keyboard scopes.
- Add transparent margins to the Linux launcher and X11 window icons and to all Windows application icon sizes.
- Harden the Windows OS sandbox against symlink, directory-junction, and `.git` escapes: switch sandboxed children from shared `%TEMP%` to a scanned Kith-private `<KITH_HOME>/tmp` directory (redirecting `TEMP`/`TMP` via `CREATE_UNICODE_ENVIRONMENT` and rejecting a symlinked temp dir), bump the synthetic restricting SID to `S-1-5-21-19841984-1-1-2` so legacy ACEs on `%TEMP%` no longer apply, omit `FILE_DELETE_CHILD` from writable-root grants, and add explicit NTFS deny ACEs on `.git/hooks`, `.git/config`, and `.git`. Network enforcement on Windows stays `network not enforced`.
- Plugin and MCP child processes now run under the same OS sandbox as the `shell` tool when the global sandbox switch is on. Writable roots are every registered project, the shared workspace, and the temp directories; regular plugins also write their own directory, while global MCP servers run with `KITH_HOME` as their working directory without being able to write it. Network access follows the sandbox network setting (the remote MCP HTTP adapter stays online and gets temp writes only). Children no longer inherit `kithd`'s environment beyond a small allowlist and their declared credentials. Plugin process status is shown in `kith plugin list` and `GET /v1/plugins`; with the switch off, behavior is unchanged apart from the environment scoping and reports `[sandbox] off`.
- Show validation feedback beside fields and keep conversation failures in the chat. Select part of an error or copy the full diagnostic without expanding it.

- Refine the Fork and File Checkpoints dialogs with scrollable bounded lists, hover rows, timestamps/file counts, and compact 30×30 ghost icon buttons (`GitFork`, `RotateCcw`), keeping explicit text buttons for rewind confirmation.
- Add inline message actions for Fork and Checkpoint Rewind: user messages now include Edit (`Pencil`), Fork (`GitFork`, clones before the prompt and prefills it), and Rewind (`RotateCcw`, opens the dry-run preview directly when the turn has an active checkpoint); assistant replies include Fork (`GitFork`, clones through the reply).
- Support editing historical user messages in place via the new `POST /v1/sessions/{id}/edit` endpoint: the server rewinds `sessions.leaf_entry_id` to the edited entry's parent while preserving the old branch in SQLite, retains original image attachments, and starts a new turn. When active checkpoints exist at or after the edited message, the inline editor offers an optional “Rewind files & send” preview-then-apply action (with “Send without rewinding” on file conflict).
- Keep the Command Palette and all modal dialogs opaque (`theme.background`) when sidebar translucency or a wallpaper is enabled, and only clear `tokens.background` while native sidebar blur is active. Redirect `theme.overlay` to a rounded scrim painted inside `#root` (`WindowBorder`) via `ModalOverlayPlugin`, preventing square corner bleed behind dialogs on Linux client-decorated windows.
- Allow dismissing other-service "session error" alerts in the desktop sidebar footer directly with the close button, and automatically acknowledge them when opening the errored session. Acknowledged session markers persist locally in `ui.json` across restarts until a newer error event arrives, and are pruned once the session recovers or is removed.
- Add the Cloud (晴云) appearance palette inspired by ChatGPT (pure white canvas with soft neutral sidebar in light mode, neutral `#202020` canvas with `#282828` sidebar in dark mode, clear blue accent), bringing the coordinated light/dark palettes to eleven with contrast checks.
- Add sidebar opacity (100% opaque default, 85/75/65/55%) and app background image settings under Appearance & layout → Background. Lowering sidebar opacity without a background image enables native blurred window translucency on desktop (`WindowBackgroundAppearance::Blurred`); choosing a PNG/JPEG/GIF/WebP background image renders it behind the window with a configurable readability veil (85/75/65/55%), stored locally next to `ui.json` on desktop (up to 15 MiB) or in `localStorage` on Web (up to 2 MiB).
- Unify conversation metadata styling: user message and assistant reply copy/quote icons, `HH:MM` timestamps, separator dots, and turn duration/speed stats all use `text_muted` at 13 px (`text_ui_small`).
- Improve Markdown file and artifact preview typography with a dedicated document style (scaled H1–H4 headings, 1.7 line height, `1rem` paragraph spacing, horizontally scrollable tables, softer blockquotes/lists, rounded inline code, and YAML frontmatter tables via `FrontmatterPlugin`). Replace the text toggle with compact `Eye` / `FileCode` icon buttons labeled Preview / Source, and add Appearance & layout settings for default Markdown view mode (default Preview) and preview width (default 700 px, presets 600–1000 px or Full).
- Add timestamps across the conversation and sidebar: user messages and assistant replies now always show local `HH:MM` (with full `YYYY-MM-DD HH:MM:SS` on hover), natural-day date dividers separate days, and history-rail previews include the prompt time. Sidebar session rows show single-line relative times on the right and refresh every minute.
- Add sidebar sorting and grouping options (next to Add project): group by Project, Date (Today / Yesterday / Last 7 days / Last 30 days / Older), or None; sort by Last updated, Created, or Name in ascending or descending order, saved per device/browser with a dot indicator when non-default. Grouped lists cap each group at 6 visible sessions with a “Show N more” / “Show less” toggle, and switching to a hidden session auto-expands its group.
- Propagate entry timestamps from SQLite through `SessionSnapshot`, `HistoryPage`, and `EntrySummary` without modifying `Message`, and unify local timezone handling across desktop (captured before threads spawn) and Web (browser timezone offset).

- The R3 approval risk badge is now labelled "High risk" instead of "Externally visible", matching what R3 actually covers (destructive, irreversible, or outward-visible actions).

- The aggregated Artifacts page now paginates rows, 20 per page, with a standard pager at the bottom; changing kind, project, or search resets to page 1.
- The right-hand Artifacts panel now lists only the current session's artifacts; the session/project scope switch is gone.
- The Artifact preview tab now matches the file preview tab: a path header with kind/time and compact action buttons, a full-height scrollable body, rendered Markdown with a source toggle for `.md` artifacts, syntax-highlighted source for other text, and centered images.

- Auto mode now also reviews subagent delegation and returns: a blocked delegation is denied, while a flagged return still returns the summary with an `auto-review warning` in `SubagentResult.warning`. Ask and Beast modes do not run the classifier for subagents.
- `task` accepts an optional `resume` child session id and continues that subagent from its saved history instead of starting fresh.
- `edit` and `write` now run inside the process card as tool rows (showing “Editing …” / “Writing …” while running) instead of splitting the block. File changes and artifacts share one result card that appears after the whole process block ends: file rows first, then artifact rows for `shell` and plugin deliverables, with `write` deliverables shown only as file rows.
- The completed thinking row inside the process card is labelled 思考 again instead of 已思考; the English label stays “Thought”.
- The composer’s `+` button now opens an attachment menu: “Add image” keeps the image picker, and “Reference a file” pins any local file as a chip (up to 8) that is appended to the sent message as `@path` lines for the model to read with its own tools. A local desktop references the session working directory directly; the Web client and a desktop connected to a remote `kithd` first upload the file to the session workspace under `.kith/uploads/` (50 MB uploads, same names get a numeric suffix) via the new `POST /v1/sessions/{id}/upload`. Draft sessions without a workspace refuse the picker with a hint.
- Flatten the process card: consecutive `read` / `glob` / `grep` calls no longer collapse into a nested “查阅” group inside the block; each renders as its own row showing the tool’s icon and raw name plus its object (for example file-text icon + `read` + `chat.rs`), with no localized verb names inside. Only the outer heading keeps the current-action label while running (for example “正在阅读 chat.rs”, or the unified “正在处理 / 正在思考 / 正在回复 / 正在重试” when there is no specific tool), and the finished summary stays “查阅 N 个文件/项 · 改动 N 个文件 · 运行 N 条命令 · 调用 N 次工具”. Add the missing Lucide icons (`FilePen`, `FilePlus`, `Image`, `Download`, `FileCode`, `Film`) to the desktop and web icon bundles so `edit`, `write`, image, and artifact rows show their icons again.
- Restyle the two small controls inside an expanded tool row: “Open file” is now a trailing ExternalLink icon button on the `read` row instead of a full-width ghost button above the output, and “Raw data” is a proper hover toggle with a chevron instead of bare faint text.
- Turn spacing in the conversation: consecutive rows use a 16 px gap, and user bubbles no longer add their own vertical padding. The reply’s copy/quote buttons, elapsed time, and output speed sit in a row directly under the reply and stay visible; the earlier hover overlay covered the last line and pushed the stats out of view. User-message actions still appear on hover on desktop (always shown on touch layouts).
- Markdown file previews now render by default, with a Rendered/Source toggle in the preview header to switch back to the editor source view. Other files keep the highlighted source preview.
- Move the web-fetch allowlist domains editor from an inline textarea into a dialog, like the other Settings editors: the card now shows a short domain summary with an “Edit” button, and the dialog holds the textarea with Cancel / Clear / Save actions.

- Fix the Settings service hint text overflowing the card edge instead of wrapping inside it.
- Keep the live timer next to the thinking or tool heading, raise the drawer footer divider by 4 px, and move the `kithd` version into the compact service card’s tooltip.
- Increase the spacing around dialog titles and actions, align the close button with the dialog content, and place the provider protocol dropdown on the same row as its label.
- Group model parameters and arrange reasoning levels across multiple rows.
- Set dialog width to 600 px, give input focus rings room, and place form scrollbars 2 px from the right border.
- Keep form actions visible while long dialogs scroll, including when adding many permission rules.
- Use dialogs to add custom providers and models, configure models, edit memories and MCP servers, manage permission rules, and display remote sign-in QR codes. Deleting a memory, MCP server, or permission rule asks for confirmation.
- Show invalid addresses and missing device tokens below the corresponding field in the saved service dialog.
- Preserve the window's bottom corners when opening Settings with client-side window decorations.
- Keep the Changes title visible with either filter and use the shared centered empty state for empty change lists.
- Concise mode keeps live and completed thinking inside the collapsed process card. Memory confirmation cards stay where they appeared in the conversation, including after you respond.
- Conversation detail now only sets a process card's default openness. Detailed and concise modes render identical cards, and folded cards keep thinking inside the card.
- Tool rows now show their own elapsed time beside the outcome, ticking live while running and freezing on completion; completed thinking is labelled "Thought" in Chinese as well.
- Artifacts now collect only newly produced deliverables (documents, images, media, spreadsheets, archives, and standalone pages/data files). Routine code and config edits stay in the change views, links in replies are no longer collected, and a regenerated deliverable now points at the latest tool call.
- Desktop notifications are unified on the system notification center for local and remote services alike: turn-finish timing (never / only when unfocused / always) plus separate approval and question switches replace the single toggle, clicking a notification opens its session, and the bottom-left floating alert card is gone (pending counts stay in the sidebar footer).
- Turns whose file capture was incomplete no longer show a misleading “0 files changed” card in the conversation; the Changes panel treats them as no recorded changes.
- Desktop shows notifications from other connected services while you work. Their pending permissions, questions, and memory proposals also appear in the service alerts.
- Windows PowerShell commands are now risk-classified with `tree-sitter-powershell` for the interpreter that will run them. PowerShell 7 and Windows PowerShell 5.1 are analyzed separately, including version-specific aliases (`curl`, `wget`, `sc`), conditional execution (`if ($?)`, `&&`, `||`), pipelines, redirections, and write cmdlets; static writes to protected paths are treated as protected writes.
- Windows file-tree paths no longer show the `\\?\` extended-length prefix; the header, tooltip, and error text use the familiar drive path.
- New sessions now honor the settings-page default conversation model in the composer label; it previously lost to the providers.toml default.
- The Files panel now lists git-ignored files by default and hides dotfiles, with a filter menu in the bottom bar to show hidden files and to hide ignored files again (remote listings are filtered client-side).
- The Files and Changes panels share a bottom filter bar: Files moves its visibility toggles into a filter menu (with a dot while non-default) and gains a recursive file-name search box backed by the server; Changes keeps its text dropdown and filters the already-loaded lists by path on the client. File-tree refreshes now swap listings atomically instead of blanking the list.
- Clicking a system notification for an unavailable service no longer opens Settings/Connections; it reports the missing service and stays on the current page, and notification clicks now target the active window. Notification tags now use `::` between service and session ids so UUID session ids no longer misparse as a different service.
- Process headings and their inner rows now show elapsed time right after the label instead of aligned to the right edge, and outer work-block headings no longer carry a Brain icon (only inner thinking rows do).
- Conversation document chips and the Files right-click menu now open files in the system default app on this Mac: local files open in place, remote files are downloaded (25 MiB bound) and opened from a temp copy, and missing files report an error instead of LaunchServices -50.
- `kithd` logs (`kithd.log` and stderr) now use RFC 3339 local timestamps with an explicit UTC offset and millisecond precision (for example, `2026-12-24T01:44:04.123+08:00`), falling back to UTC if the local offset cannot be read.
- Fix the Changes panel's Last turn filter staying on Loading turn changes… for a new empty session, and request turn changes when switching to it if none have been loaded yet.
- Unify error notifications at the top-center of the window. Error toasts stay open until manually dismissed, deduplicate identical errors, and include Copy and Close buttons. One-shot command errors are separated from the persistent connection status. Turn errors, compaction failures, connection errors, plugin/MCP/service failures, remote-access errors, preview/drawer errors, and failed tool output now support one-click copying.
- Combine General, Appearance, and Content preview into General and Appearance & layout. Service connection tests now show a success or failure notification, and adding or editing a remote service opens a dialog.
- Move live activity and elapsed time into conversation process headings. Completed process headings show available durations, while the floating button only appears when browsing history and retains the pending approval/question count.
- New sessions automatically receive concise titles in the user's language using the session model by default. A separate title model can be selected in Settings, and existing sessions can regenerate their titles from the session menu. While generating a title on the first message or when regenerating it manually, the title shows a spinner and shimmer animation in the sidebar and header.
- Remove duplicate link artifact chips below assistant replies. Links remain available in the Artifacts lists.
- Release Web and PWA assets now run Binaryen's `wasm-opt -Oz` after wasm-bindgen and before brotli/gzip compression, using the same build script for local and packaged releases.
- Long conversations now render only the visible rows and a small nearby area, reuse parsed Markdown for recently viewed replies, and keep scroll position stable while loading older history or streaming new content.
- Desktop and Web open long conversations with a page of recent messages. Scroll near the top or click Load older messages to fetch earlier pages while keeping the current reading position. Recently opened sessions are cached in memory and resume their event streams when reopened.
- Command Code requests now send the `CommandCode-Session-Id` header on both `/chat/completions` and `/messages`. Conversation turns reuse the current session ID, auto-approval classifier calls reuse `<session_id>:auto`, and stateless requests (connection tests, title generation, compaction, and memory extraction) generate a fresh UUID v4 per request.
- The conversation viewport now renders a two-band eased bottom scrim (`44px`) and a subtle top fade (`18px`) based on scroll position so scrolled text dissolves instead of hard-clipping against the composer, while the floating status and jump-to-latest pill uses `composer_fill` with a `border_muted` hairline to match the composer below.
- The current-service switcher in the Settings sidebar now blends into the sidebar surface (`theme.sidebar`, 8px radius, matching the main sidebar footer) instead of rendering as an elevated white card box.
- Repetitive Settings row and header actions (Services test/edit/remove, Archive unarchive/delete, Memory edit/delete, Permission rules edit/delete/remove row, MCP delete, Remote access QR/close/refresh, Device revoke, and Model list refresh/add/configure) now use unified 30×30 ghost icon buttons with accessible labels and hover tooltips; form submit/cancel, primary actions, and delete confirmations stay text buttons.
- Add Fjord and Garnet appearance themes (峡湾、绛石), bringing the coordinated light/dark palettes to ten, with contrast checks matching the existing themes. Theme swatches wrap on narrow screens.
- Service-list rows show OS icons and connection status. Memory editing supports multiple lines, and nonzero context-usage segments retain rounded end caps.
- Long answers, questions, options, and error messages inside prompt cards now wrap within the card instead of overflowing past its right edge. Question, approval, and memory cards now share a muted 13px header with an icon and primary-color body text; answered questions show the answer in a bordered box beside an Answered badge, approval cards show tool/risk badges and a monospace resource box, and collapsed summary rows use stronger muted text. Pending and resolved memory change rows share the same bordered item layout and operation badges as question cards, and pending memory buttons match approval and question cards.
- Inline `edit`/`write` file groups and turn summary cards now share one card layout: clicking a file row expands its inline diff inside the card, and only the top-right Review button opens diff tabs. Historical edit snippets can also be opened in Review tabs, with source line numbers hidden. `edit`/`write` groups no longer render duplicate artifact chips underneath the card.
- Thinking rows, tool rows, consult groups, and work summary rows now share the same row geometry, hover background, right-hand chevron, and indented border for expanded content. Detailed and concise modes share the same collapsible work block for tool stretches (concise defaults collapsed; detailed defaults expanded while running and follows new rows until scrolled away, then auto-collapses once finished; manual toggles remain respected in both modes). Expanded work blocks fill the available conversation height from a top clearance (`38px` desktop, `20px` mobile) down to above the floating status island (`CONVERSATION_BOTTOM_PAD`), inside a clipped block scroll container with top/bottom edge fades. The main conversation view and nested scrollable cards (work blocks, tool outputs, question/approval/memory cards, and history rail) now use `ScrollBounce` so scrolling up or down inside an overflowing card does not drag the outer conversation. Work summaries now group non-file tools into Consult, Run, and Call N tools (removing unreachable file-change summary keys), and tool summaries extract common MCP string fields such as `file_path` before falling back to JSON. `edit`/`write` file cards stay outside the work block so their inline diffs are not clipped. On touch/PWA layouts, chevrons stay visible without hover and rows and review buttons use 36px touch targets. Thinking rows now show a brain icon.
- Conversation tool action labels and counts are now consistent across Chinese and English (`Search` for `grep` and `web_search`, `Delegate` for `task`, `Update todos` with item counts instead of raw JSON, `N items` for mixed consult groups, localized failed/stopped counts, and no duplicate prefix while a consult group runs). Consecutive reads, lists, and searches collapse into one Consult row. Successful commands omit the exit code. Active collapsed rows show the current action with the thinking shimmer.
- Long user messages, URLs, and unbroken words now wrap inside the message bubble instead of overflowing to the left of the screen on the PWA and other narrow layouts.
- Tool results now carry a status instead of only an error bit: a stopped, cancelled, or denied call is no longer shown as failed or in red, and the row shows a localized outcome such as Stopped, Cancelled, or Denied. Tool calls left without a result after a stop or crash are marked as stopped rather than as errors. An interrupted turn now shows a turn stopped notice in the conversation. The CLI prints stopped, cancelled, and denied tool outcomes, and a permission wait cancelled by stopping the turn is shown as stopped instead of denied.
- The todo tray header is the same height as the todo rows, so the title no longer sits in a tall band.
- Hovering the last row of a turn result card no longer shows square corners.
- The composer and its tray no longer use a drop shadow. Focus draws a solid border, and when a tray or draft bar is present the tray uses a stronger fill so it stays distinct from the input.
- The composer model button shows the model name and current thinking level. The same popup switches models and adjusts thinking effort, labeled Thinking effort.
- After a session is open, the composer shows a context occupancy ring between the model button and the send button. The panel lists token use by system prompt, rules, skills, memory, tools, and conversation, plus cache hit rate for the last turn and the session. Settings and `kith usage` also show the cache hit rate. Occupancy uses the latest model request when available, and the context window follows the discovered model limit instead of the unknown-window fallback. Opening the panel refreshes rules, skills, and memory so those rows appear before the next turn.
- Memory writes can ask before saving, save immediately, or stay off. The default is ask. After a turn and before compaction, Kith can add, update, or delete memories, and ask mode shows those changes for confirmation.
- In the Snow dark theme, an on switch now uses a dark thumb on the light track, so the on state stays readable. Amber and Iris dark themes use the same dark thumb.
- Right-click a content tab to close it, close the others, close tabs to the left or right, or close every tab.
- After a turn finishes, changed files appear in a card with the file count, a Review icon, and per-file added and removed lines. The card lists at most five files at first; the rest stay behind a Show more row. The file-count title uses the muted text color. Review opens a diff tab for every changed file in that turn. When more than one file changed, the diff header shows previous and next controls and the current position. The card stays with that turn after the next message. The Changes panel no longer shows the turn number or the note about changes outside the session. Uncommitted and last-turn lists share the same header and row layout: file count, total added and removed lines, then status letter, file name, directory, and per-file line counts.
- Settings saves that change owner settings, providers, or API keys now share one write lock, and the provider registry is rebuilt inside it, so overlapping saves no longer lose an update or apply an older configuration. Saving owner settings sends the snapshot the client last read; when the settings changed in the meantime, the save is rejected with a conflict instead of overwriting the newer values.
- Configure an outbound proxy for the connected `kithd` in Settings. A blank value retains default proxy discovery; manual HTTP(S) and SOCKS5 URLs cannot contain credentials. The setting covers model providers, ChatGPT OAuth, web tools and remote HTTP MCP connections; existing MCP connections use it after reconnecting. `web_fetch` still validates URLs and local DNS, but cannot control a proxy's independent DNS resolution or its final destination.
- `kithd` compresses JSON and API responses with brotli or gzip when the client accepts it, and serves the Web bundle's precompressed `.br` and `.gz` files. Versioned `/pkg/*` URLs are cached with `immutable`; `/`, `/index.html`, `sw.js`, and the manifest stay `no-cache`. The Service Worker now serves `/pkg/*` cache-first, which makes returning to the PWA fast. Opening a slow or flaky session retries the snapshot request three times with backoff after a 15 second timeout and shows a loading state while waiting.
- Fix multiline tool inputs overlapping adjacent conversation content in tool call summaries.
- Allow compaction and checkpoint restore immediately after a turn finishes while its file summary is being saved.
- Copy a conversation message as Markdown or quote it in the composer without losing the current draft.
- Choose detailed or concise conversation activity; completed turns show duration, available output speed, and workspace file changes. The Changes panel switches between uncommitted files and the last completed turn.
- The Changes and Artifacts panels put their filters in a bottom bar instead of buttons above the list.
- Show message actions and turn statistics on hover in the desktop layout; keep them visible in the mobile layout, with spacing below both user and assistant messages.
- Open the current service in the default browser from Desktop or `kith web`; create one-time, two-minute sign-in links and QR codes for other devices.
- Web and Desktop share the same service card, including the connected server’s OS icon, version and status; the sign-in page loads the current Web bundle after authentication. Web shows WASM download progress and reports stalled downloads or graphics initialization failures.
- Web now shares the remote Desktop folder picker, file tree, text preview, tool diff loading and ChatGPT account controls.
- Remote access settings now group local Web, LAN, Tailscale, password and device credentials; enable private Serve or public Funnel over HTTPS from the same page.
- Settings now opens as a full-window page instead of a modal overlay, hiding the left sidebar, right drawer, and command palette while open, restoring sidebar states on exit, and allowing dialogs to open cleanly on top of Settings.
- Reorganize Settings navigation into local App preferences (General, Appearance, Content preview, and Services on Desktop), a current-service card with OS icon, status dot, and multi-service switcher on Desktop, service-scoped groups (Models & usage, Project management, Tools & extensions, Security & access with Permissions and Remote access), and About at the bottom; move `busy_mode` from `config.toml` to local client UI preferences (`ui.json` / `kith.ui-prefs`).
- Redesign adding a remote project as a dedicated folder-browser dialog (triggered from the sidebar or Settings → Projects header) with Enter-to-navigate, left-aligned folder rows, a toggle for hidden folders (off by default), and a correctly localized Cancel button.
- Add Web password set and clear controls on the local Remote access settings page; when viewing a remote service or signed in with a password or device token, Remote access is read-only (with a quick switch back to the local device on Desktop) and no longer leaks `403` errors into the global connection status.
- Fix the sidebar service card status dot staying gray for a connected service that has no sessions or projects yet.
- Restrict `/v1/auth/devices*`, `/v1/auth/password`, and `/v1/remote` strictly to local daemon tokens and `Local` browser sessions exchanged from them; device tokens (`kith_dev_`), device-derived sessions, and password sessions now receive `403 Forbidden` even over a `127.0.0.1` reverse proxy, while retaining full access to daily operations and regular settings.
- The conversation permission mode control now has a hover tooltip.
- Remote access settings show the connection protocol before the entrance switches.
- The About page labels the daemon connection status without repeating its value.
- Settings use switches for boolean values, segmented controls for two choices, and menus for larger sets of choices; theme colors and app icons retain their visual pickers.
- In light mode, the current device avatar uses the conversation background color.
- Tavily and model provider API key settings show a status dot beside the label.
- Manage global and project MCP servers in Settings, including editing individual configurations and enabling or disabling servers. The form provides examples and field hints; MCP servers appear under MCP servers rather than in the plug-in list. MCP and plug-in cards show enabled and total counts.
- The project Skills tab now counts enabled skills.
- Fix the global skill switch and global `kith skill` commands returning 404.
- Global and project skills in Settings are collapsed by default; expand a skill to read its description.
- Settings → Skills lists every skill with an on / off switch for the whole install and shows how many are enabled; Settings → Projects → a project → Skills has the same switch per project. Disabled skills stay out of the model's context and the skill list.
- Plugins can now ship their own `skills/` directory; its skills load while the plugin is active.
- `kith skill list` / `enable` / `disable` / `reset` (add `--project <id>` for project overrides) and `GET` / `PUT /v1/skills`, `GET` / `PUT /v1/projects/{pid}/skills` expose the same switches.
- Coding and Office are merged into one mode: Kith is a coding agent that covers office work through plug-ins. The work-mode picker at the top of the sidebar, `/work-mode`, `--work-mode` and `PUT /v1/sessions/{id}/work-mode` are gone, and the empty session greets with What can I help you with today?.
- Plug-ins other than the built-in memory plug-in are off by default and turn on globally or per project under Settings → Plug-ins. `kith plugin enable` and the Plug-ins settings page show the resulting state without a mode.
- Sessions without a project now use `<KITH_HOME>/workspace` as their working directory instead of `workspaces/coding` and `workspaces/office`.
- Internal naming cleanup: `permission_rules.owner_id` is now `scope_id` (null for global rules), `sessions.owner_config` is now `config`, and the single-owner store repositories drop the `owner_` prefix. No behavior change.
- Skill and plug-in switches are now two-state toggles instead of On / Off / Default: the switch shows the effective state, flipping away from the inherited value writes an override and flipping back clears it. Skills default to on, plug-ins to off, and global skills are now also discovered from `~/.claude/skills` and `~/.agents/skills`.
- Add PWA support (`manifest.webmanifest`, app icons, static `sw.js`) and a dedicated mobile shell for viewports under `768px` (single top bar, slide-over sidebars, compact expandable composer, and two-pane settings) with iOS Safari standalone PWA fixes.
- Improve the iPhone PWA and mobile layout: the canvas runs edge to edge under the status bar and home indicator (with a fix for iOS standalone viewport shortfall), the composer is a single-row pill whose `+` button opens attachments, permission, model, effort, and draft context in one panel, previews get a scrollable tab strip, and mobile controls use larger touch targets. On the Web, the login page is redesigned, event streams reconnect after returning to the foreground or network recovery and after idle timeouts, and the page background and theme color follow the in-app theme.
- Strip Windows extended-length (`\\?\`) prefixes from drive and UNC working directories before spawning shell and child processes so `cmd.exe` no longer falls back to `C:\Windows` on relative commands.
- On macOS Desktop, add an Install Command Line Tool card under Settings → About to symlink `Kith.app/Contents/MacOS/kith` into `/usr/local/bin/kith` or `~/.local/bin/kith`.
- Server `install.sh` and `install.ps1` now show an interactive confirmation prompt and ask whether to install and start the `kithd` user service on first install, while supporting `--yes` / `--start` / `--no-start` (Windows `-Yes` / `-Start` / `-NoStart`) and non-TTY silent installs.
- Add first-class artifact tracking across sessions: automatically records files from `edit`/`write`, workspace diffs from `shell` and plug-in commands, and HTTP(S) links from assistant messages; adds a left-side Artifacts page with kind/project/search filters, in-chat artifact chips, right-drawer Session/Project switching with timestamps, and local external open vs. Web/remote preview and download.
- The Artifacts page keeps the English name in Chinese, opens the owning session from the row action, and can reveal a local artifact in the system file manager. The list layout follows the rest of the client: quieter rows, clearer filters, and distinct icons for opening a file and showing its folder.
- Empty lists and panels now use the GPUI Kit `Empty` placeholder with an icon and a short title, instead of explanatory sentences.
- Corner radii now follow one role scale: 4px badges, 8px controls and list rows, 12px cards, popovers, dialogs and bubbles, plus the existing 20px composer and pill shapes.
- Tooltips now share the caption style used by settings hints: 12px secondary text.
- Add Amber, Iris, and Snow appearance themes (琥珀、鸢尾、雪白), bringing the coordinated light/dark palettes to eight. Every palette now sets body text, list surfaces, caret, scrollbar, and readable diff-addition colors, with contrast checks for each theme.
- Input placeholders now use the fainter text color, so hint text sits behind typed content. The sidebar footer no longer adds extra padding below the service card.
- Richer daemon logging and a developer-mode log viewer: the agent loop now logs turn boundaries, model-call duration/retry/stop/usage, tool execution results, compaction, and every sandboxed command's backend and enforcement state (nothing new is stored; the existing rotating `kithd.log` carries it, with secrets redacted). The desktop process also writes its own `logs/desktop.log`. A new authenticated `GET /v1/logs?limit=N` endpoint returns the trailing log lines, and Settings → General gains a "Developer mode" switch that reveals a Logs tab showing the recent lines with a Refresh button, so troubleshooting no longer needs a trip to the log directory.
- Split permission rules by scope in Settings: the Permissions tab now lists global rules only, and each project's detail gains a Permissions tab for creating, editing, and removing that project's rules (including rules saved from approval cards via "Always allow (project)").

### 简体中文

- 新增基于 Ed25519 清单签名与 SHA-256 校验的在线更新检查与安装（`kith-client::update`、`packaging/generate-manifest.sh`、`packaging/update-public-key.b64` 及 `Prerelease` workflow 集成）。桌面端默认每天启动时静默检查一次（在「设置 → 关于」管理通道、自动检查、跳过版本、`breaking_schema` 确认及本机运行中会话拦截）：macOS 支持原地替换 `Kith.app` 并重启，Windows 支持静默拉起安装程序并自动重启，Linux 下载 `.deb`/`.rpm` 并提供安装命令与打开目录入口。CLI 新增 `kith upgrade`（支持 `--check`、`--channel`、`--yes`、`--json`、`--dest`）用于升级 Kith Server。
- 修复工作区路径使用文件系统别名时沙箱未保留主目录掩码的问题，并修复跨平台 CI 换行符和进程清理测试。
- 新增服务端持久化的会话与项目置顶功能（SQLite `pinned_at` 列、`PATCH /v1/sessions/{id}` 与 `PATCH /v1/projects/{id}` 支持 `pinned` 字段）：置顶与取消置顶不修改 `updated_at` / `last_used_at`，归档会话自动清除 `pinned_at`，禁止置顶已归档或子会话。侧栏顶部新增可折叠的「置顶」分组（按置顶时间倒序跨项目聚合，不再在原分组重复显示），置顶项目按置顶时间倒序排在项目列表最前，命令面板将置顶会话排在前面并显示图钉图标，桌面端和 Web 打包 Lucide `Pin` 图标，CLI 新增 `kith session pin|unpin` 和 `kith project pin|unpin`。
- 在「设置 → 外观与布局 → Markdown 预览」新增 Mermaid 图表主题（默认 `Kith` 跟随当前配色与透明底，另含 `Studio`、`Tokyo`、`Aurora`、`Prism`、`Gruvbox`、`Paper`、手绘风 `Sketch`、`Monograph`）和连线样式（平滑曲线、圆角折线、直角折线）设置，补齐跨平台中文字体栈并按 Web `devicePixelRatio` 光栅化。
- 将 Mermaid 图表放入带横向滚动条和轴锁（`ScrollableMask` + `Scrollbar::horizontal`）的圆角卡片中，右上角提供复制源码和放大查看按钮，并新增支持按钮/快捷键（`+`/`-`/`0`）/`⌘`/`Ctrl`+滚轮缩放、拖拽平移、双向滚动、适应窗口、实际大小与 `Esc` 关闭的放大查看弹窗。
- 侧栏会话和左下角服务卡片改用结构化悬停卡片（会话展示完整标题以及状态圆点、文件夹、时钟元信息行；服务卡片不重复显示服务名，直接展示地址、系统、带服务器图标的 `kithd` 版本和可选状态圆点），并在对话历史导航预览时间前补充时钟图标。
- 桌面端与移动端输入框新增内联 `/` 命令与 `@` 引用补全，并支持草稿页。`/` 列出内置命令（`/new`、`/mode`、`/compact`、`/fork`、`/rewind`、`/settings`）、自定义 `commands/*.md` 和已开启的 skills；`@` 列出内置与自定义 subagent 以及工作区文件和目录（`Browse::Search` 与新增的 `Browse::ProjectSearch` 支持子序列模糊匹配）。新增 `GET /v1/extensions`（可选 `project_id`）；服务端在没有同名自定义命令时把已开启的 `/<skill>` 展开为调用 `skill` 工具的提示。
- 任务详情在输入框托盘内限高预览，右侧任务行与文件行对齐，停止按钮统一使用危险色。任务标签页按内容分区展示命令、输出、过程和摘要。子任务详情拆分为浅底任务说明卡、可折叠的执行过程块（使用图标与简短参数的工具行，完成后默认收起）以及无外框的 Markdown 结果摘要（支持代码块复制按钮、可横向滚动表格、数学公式和 Mermaid 图表）。
- 统一文件、Markdown 预览、产物、diff 和任务详情标签页的顶栏高度（`CONTENT_HEADER_HEIGHT = 44 px`）、水平内边距和通栏底部分割线位置。
- 修复 Markdown 页头居中影响正文和代码块的问题，增强标题层次。预览支持项目内图片和徽章，其他 HTTPS 图片需点击加载。
- Markdown 文件和产物预览支持在本地渲染常用 Mermaid 图表、行内公式与块级公式。
- 记忆设置卡片标题旁显示记忆条数，每条记忆固定显示一行并在超出时截断，编辑记忆的文本域加高。每条记忆在编辑按钮左侧以浅色小字显示更新时间，悬停可查看完整时间；列表默认按更新时间从新到旧排列，两条及以上时标题旁的排序按钮可切换为从旧到新。
- 改进权限规则界面：补充拒绝、允许、询问三种效果在各权限模式与作用域下的说明；将自由填写的动作文本框改为两级选择器（常用内置类别 + 可搜索的 MCP/插件服务与工具选择，支持「全部工具」`<server>.*` 通配、按动作动态切换匹配提示以及未知自定义动作无损回填），并在规则列表展示友好名称。
- `net.fetch` 规则写裸主机名（`api.github.com`、`*.example.com`）时改为按请求 URL 的主机名匹配，大小写不敏感且只匹配主机名（不做子串匹配，`*.example.com` 只覆盖子域名）；完整 URL 与含 `*` 的模式仍按整条 URL 匹配。设置页提示补充说明「执行命令」匹配整条命令行，拦 `curl`、`wget` 需要单独建「执行命令」规则。
- 修复带档位推理模型上记忆提取 JSON 被截断和会话标题生成失败的问题：压缩摘要、记忆提取、会话标题和连接测试改为请求模型实际支持的最低思考档（如 `Effort(None)`，Command Code 发 `reasoning_effort: "off"`），不再发 `ThinkingMode::Off`，避免思考占用小输出预算；记忆提取响应因 `max_tokens` 截断时记录 warn。
- 重构 MCP 配置与运行方式：改为仅在全局 `<KITH_HOME>/mcp.json` 中维护并在项目里按需开关；表单改为按行直接填写明文或密文环境变量与 HTTP 请求头（密文存 `credentials/api-keys.toml` 且自动清理，不向客户端回传明文）；本地 stdio MCP 改为按项目各起一个沙箱子进程，工作目录设为项目根目录（无项目会话使用 `<KITH_HOME>/workspace`）。
- 收窄 Artifacts 收集范围，只保留会话内新生成的成品文件：改为扩展名白名单（图片、音视频、PDF、Office 文档、CSV/TSV、压缩包、Markdown、HTML），排除代码、JSON/YAML/TOML、纯 `.txt`、未知或无扩展名文件、`shell` 溢出临时文件、工作区外文件与 `KITH_HOME` 内部文件（无项目会话的 `<KITH_HOME>/workspace` 仍照常收集）以及隐藏/构建目录；覆盖或编辑已有文件以及修改 Git 中原本干净的已跟踪文件不再生成新产物，已收集的本会话产物被重新生成或修改时更新原记录（恢复会话后同样生效）；每次工具调用先过滤合格交付物再截断到最多 8 条；将 `shell_job` 与内置 `memory.*` 工具纳入内置工具清单；支持收集非构建类 `.gitignore` 输出目录及后台 shell 完成后生成的交付物；Artifacts 页类型筛选移除不再产生的「代码」项，并保留旧枚举值的解码兼容。
- 修复 MCP 沙箱、后台 shell 与会话回退问题：全局 MCP 不再把 `KITH_HOME` 设为可写根，远程 HTTP MCP 的凭据与代理配置改为在未受限的 `kithd` 父进程预解析后再传入沙箱适配器，Windows 插件环境白名单补齐 `SystemRoot`、`COMSPEC`、`PATHEXT`、`APPDATA`、`LOCALAPPDATA`；后台 shell 注册或转入后台时按序补发此前输出（实时流与内存窗口统一 `[stderr]` 标记），删除会话时一并清理 `shell.log`，16 MiB 上限跨重启累计；「回退文件并编辑」合并为单次 `POST /v1/sessions/{id}/edit` 原子流程（单次 SQLite 事务、失败回滚磁盘文件，界面等待服务端结果再关闭弹窗），回退时重建内存待办并清空已读文件追踪，并广播持久事件 `SessionRewound` 通知在线及断线续传客户端重载快照。
- 长任务改为后台 shell：`shell` 支持 `background: true` 并立即返回 `job-N` 句柄；前台命令超时后转入后台而不是被杀掉，按下停止打断前台回合则命令被真正停止。新增 `shell_job` 工具，可读取上次之后的新增输出、查看状态和退出码，或停止任务（先请进程退出，2 秒内没退出再强制结束整个进程组）。每个会话在内存中保留最近 30,000 字符输出（已结束任务数量有限制），超出部分追加到仅所有者可读的 `shell.log`；命令和输出进入视图、事件和日志前先脱敏。任务只保留到进程结束、被停止或 `kithd` 退出。后台 shell 与前台使用同一套 OS 沙箱和风险判定。
- 新增任务托盘、任务面板和任务标签页：输入框上方托盘的「任务」标签列出运行中的后台 shell 和子任务，带已运行时间、停止和打开按钮，点击一行在对话与输入框之间展开可收起的详情块。右侧「任务」面板按后台 shell、子任务、待办分组（运行中在前），显示状态和已运行时间，运行中的后台 shell 和子任务行上有停止按钮。点进一项打开标签页：后台 shell 显示命令、实时输出和退出码，子任务显示子会话消息与摘要。新增接口：`GET /v1/sessions/{id}/jobs`、`POST /v1/sessions/{id}/jobs/{job_id}/stop`、`GET /v1/sessions/{id}/subagents`、`GET /v1/sessions/{id}/subagents/{child}`、`POST /v1/sessions/{id}/subagents/{child}/stop`。停止子任务只结束该子会话并保留已产生的内容。
- 将「变更」和「文件」的筛选按钮移到搜索框右侧，恢复输入框下方的权限模式菜单，加大用户消息和模型回复之间的间距。
- 统一工作区、侧栏与面板、行内编辑器、设置页、弹窗和只读代码预览的失焦行为：点击输入框外部时失焦并收起软键盘，保留已输入内容和外层键盘导航。
- 为 Linux 启动器、X11 窗口和 Windows 各尺寸应用图标增加透明留白，让图标与相邻应用的视觉大小更接近。
- 加固 Windows OS 沙箱，堵住符号链接、目录 junction 与 `.git` 逃逸：子进程不再使用共享 `%TEMP%`，改为使用纳入扫描的 Kith 私有 `<KITH_HOME>/tmp`（通过 `CREATE_UNICODE_ENVIRONMENT` 重定向 `TEMP`/`TMP` 并拒绝软链接临时目录），合成受限 SID 升至 `S-1-5-21-19841984-1-1-2` 使旧 `%TEMP%` ACE 失效，可写根赋权移除 `FILE_DELETE_CHILD`，并对已存在的 `.git/hooks`、`.git/config` 与 `.git` 附加显式 NTFS 拒绝 ACE。Windows 的网络强制仍标为 `network not enforced`。
- 插件和 MCP 子进程在全局沙箱开关打开时改用与 `shell` 相同的 OS 沙箱启动：可写根包括所有已登记项目、共享 workspace 和临时目录，普通插件可写自身目录，全局 MCP server 在 `KITH_HOME` 下运行但不可写该目录；网络跟随全局网络设置（远程 MCP HTTP 适配器保持联网且只多临时目录可写）。子进程不再继承 `kithd` 的完整环境。插件状态可在 `kith plugin list` 和 `GET /v1/plugins` 中查看；关掉开关时除环境收敛外行为不变，状态为 `[sandbox] off`。
- 表单校验提示显示在输入框下方，会话失败时只在对话中提示。可以选中部分错误文字复制，也可以在详情折叠时复制整条错误。

- 优化历史分叉与文件检查点弹窗：列表改为限高可滚动视口并补充悬停底色、序号/文件数与本地时间，行操作改用 30×30 幽灵图标按钮（`GitFork`、`RotateCcw`），回退预览与确认步骤仍保留文字按钮。
- 对话消息下方新增直接操作入口：用户消息下方增加编辑（`Pencil`）、分叉（`GitFork`，复制到该提问前并预填原文），存在活跃文件检查点时显示回退（`RotateCcw`，直接打开干跑预览）；助手回复下方增加分叉（`GitFork`，保留至该回复）。
- 新增 `POST /v1/sessions/{id}/edit` 支持就地编辑历史用户消息并重开分支：服务端将 `sessions.leaf_entry_id` 回退至目标节点父节点（旧分支保留在 SQLite 中），保留原消息图片附件并立即发起新回合；若该消息及之后存在活跃检查点，编辑框额外提供「回退文件并发送」（先预览再应用，遇冲突仍可「仅重发对话」）。
- 开启左侧栏透明或背景图片时，命令面板与所有弹窗始终保持不透明（`theme.background`），仅在原生毛玻璃启用时才清空 `tokens.background`。通过 `ModalOverlayPlugin` 将模态遮罩改画在 `#root`（`WindowBorder`）内并沿用 `window_corner_radii`，修复 Linux 客户端自绘窗口打开命令面板或弹窗时四角露出直角的问题。
- 支持直接关闭桌面端侧栏底部的其他服务「会话出错」提示，打开对应出错会话时也会自动标记为已读。记录按会话保存在本机 `ui.json`（跨重启有效），直到同一会话出现更新的错误事件才重新提示，会话恢复或移除后自动清理。
- 新增「晴云」（Cloud）主题配色，浅色为纯白主区与柔和中性侧栏，深色为 `#202020` 主区与 `#282828` 侧栏，搭配蓝色强调色，共 11 套协调浅深配色并通过对比度检查。
- 「设置 → 外观与布局」新增「背景」卡片：支持左侧栏透明度（默认不透明 100%，可选 85% / 75% / 65% / 55%，未设置背景图时在桌面端启用系统窗口毛玻璃 `WindowBackgroundAppearance::Blurred`）与全局背景图片（PNG/JPEG/GIF/WebP，桌面端原子保存在 `ui.json` 同目录且上限 15 MiB，Web 端保存在 `localStorage` 且上限 2 MiB，支持 85% / 75% / 65% / 55% 可读性遮罩和一键移除）。
- 统一对话消息底部元信息样式：用户消息和助手回复的复制/引用图标、`HH:MM` 时间戳、分隔点以及回合耗时与输出速度统一使用 13px（`text_ui_small`）与 `text_muted` 颜色。
- 改进 Markdown 文件与产物预览排版：改用独立的文档样式（拉开 H1–H4 标题层级、1.7 行高、`1rem` 段间距、表格横向滚动、弱化引用与列表、圆角行内代码，并启用 `FrontmatterPlugin` 渲染 YAML 元数据）。页头「已渲染」改名为「预览」，切换控件改为紧凑双图标按钮（`Eye` / `FileCode`），并在「设置 → 外观与布局」新增 Markdown 默认视图（默认预览）和预览宽度（默认 700 px，可选 600–1000 px 或全宽）设置。
- 对话与侧栏补齐时间展示：用户消息和助手回复下方常显本地 `HH:MM`（悬停查看完整 `YYYY-MM-DD HH:MM:SS`），首条消息前和跨自然日处显示日期分隔线，左侧历史导航悬停预览显示提问时间。侧栏会话行单行右侧显示相对时间并每分钟刷新。
- 侧栏「添加项目」旁新增「排序与分组」菜单：支持按项目 / 按时间（今天、昨天、最近 7 天、最近 30 天、更早）/ 不分组，按最近活跃 / 创建时间 / 名称排序及升降序，配置保存在当前设备或浏览器，非默认时按钮右上角显示圆点。按项目和按时间分组时每个分组默认显示 6 条会话，超出收起为「再显示 N 项」/「收起」，打开隐藏会话会自动展开所属分组。
- 从 SQLite 经 `SessionSnapshot`、`HistoryPage`、`EntrySummary` 透传条目时间戳（不改动 `Message`），并统一桌面端（启动前捕获本地时区偏移）与 Web 端（读取浏览器时区偏移）的时间格式化，同时迁移产物和归档时间。

- 审批卡片的 R3 风险徽章文案由「对外可见」改为「高风险」，与 R3 的实际含义一致（破坏性、不可撤销或对外可见的操作）。

- 左侧 Artifacts 聚合页改为分页，每页 20 条，底部使用标准分页条；切换类型、项目或搜索时回到第 1 页。
- 右侧 Artifacts 面板现在只列当前会话的产物，去掉「当前会话 / 本项目」范围切换。
- Artifacts 预览标签页改为与文件预览一致：顶部路径栏含类型、时间和紧凑操作按钮，正文占满标签并可滚动，`.md` 产物默认渲染 Markdown 并可切回源码，其他文本用语法高亮只读编辑器，图片居中显示。

- Auto 模式现在也检查 subagent 的委派和返回：委派被拦截时直接拒绝，返回被标记时仍返回摘要并在 `SubagentResult.warning` 中给出 `auto-review warning`。Ask 和 Beast 模式不对 subagent 运行分类器。
- `task` 支持可选的 `resume` 子会话 id，从保存的历史继续该子会话，而不是重新开始。
- `edit` / `write` 现在在过程块内作为工具行显示（原始工具名行，运行中不显示动作名），不再打断过程块。文件改动与产物共用一张结果卡片，在整块过程结束后才显示：文件行在前，`shell` 与插件产生的交付物作为产物行在后，`write` 的交付物只由文件行表示。
- 过程块内已结束的思考行中文标签改回「思考」（英文仍为 Thought）。
- 输入框的「+」现在打开附件菜单：「添加图片」保持原样，「引用文件」把任意本地文件固定为输入框上方的文件 chip（最多 8 个），发送时作为 `@路径` 行附在消息后面，让模型用自己的工具读取。本机桌面直接引用会话工作目录里的相对路径；Web 端和连接远程 `kithd` 的桌面端先通过新的 `POST /v1/sessions/{id}/upload` 把文件上传到会话工作目录的 `.kith/uploads/`（上限 50 MB，同名文件加数字后缀），再用返回的相对路径引用。没有工作目录的草稿页会提示先打开或新建会话。
- 拍平过程块内部层级：连续的 `read` / `glob` / `grep` 不再合成为嵌套的「查阅」分组，每条都平铺显示，不再使用阅读/编辑/运行等本地化动作名，而是图标 + 工具原始名 + 对象（例如 FileText 图标 + `read` + `chat.rs`，运行中同样只显示工具名）。只有折叠卡外层标题保留当前动作命名（例如「正在阅读 chat.rs」；没有具体工具时统一为「正在处理 / 正在思考 / 正在回复 / 正在重试」），回合结束后仍汇总为「查阅 N 个文件/项 · 改动 N 个文件 · 运行 N 条命令 · 调用 N 次工具」。补齐桌面与 Web 图标包中缺失的 `FilePen`、`FilePlus`、`Image`、`Download`、`FileCode`、`Film`，使 `edit`、`write`、图片和产物行能显示对应图标。
- 优化展开工具行里的两个小控件：「打开文件」不再是贴在输出上方的全宽按钮，改为 `read` 行行尾的 ExternalLink 图标按钮；「原始数据」改为带箭头和悬停底色的开关行，不再是裸露的浅色文字。
- 收紧回合之间的间隔：对话列表相邻行间距由 16 改为 12，用户气泡不再额外加上下内边距，回合不再与上下文正文拉开明显距离（注：现行间距已回到 16）。回复末尾的复制/引用按钮、回合耗时和输出速度改回显示在回复下方的一行里并常显；悬停浮层会盖住正文最后一行，还会把统计挤到看不见。用户消息的操作按钮仍在桌面端悬停时显示（移动端常显）。
- Markdown 文件预览默认渲染，预览页头可切换回源码编辑器；其他文件仍是高亮源码预览。
- 网页抓取的允许域名编辑改为弹窗，与设置页其他编辑入口一致：卡片只显示域名摘要和「编辑」按钮，弹窗内编辑并以取消 / 清空 / 保存提交。

- 修复设置页服务列表说明超卡片右边界溢出的问题。
- 思考和工具调用的读秒紧跟标题，右侧面板底栏分隔线上移 4px。左下角服务卡片缩为一行，悬停可查看 `kithd` 版本。
- 增加弹窗标题、正文和操作区之间的留白，关闭按钮沿正文右缘对齐，自定义服务商的协议标签和下拉框放在同一行。
- 模型参数分组显示，思考档位分行排列。
- 弹窗默认宽 600px，表单滚动条距右边框 2px，输入框周围留出焦点描边所需的空间。
- 长表单仅滚动正文，底部操作区固定。权限规则可连续添加多行。
- 自定义服务商、模型新增与配置、记忆编辑、MCP 服务器新增与编辑、权限规则新增与编辑、远程登录二维码均使用弹窗。删除记忆、MCP 服务器和权限规则时需要确认。
- 服务列表的添加和编辑弹窗在对应输入框下提示地址无效或缺少设备令牌。
- 修复使用客户端窗口装饰时，打开设置页导致窗口底部圆角变成直角的问题。
- 「变更」面板切换筛选时保留标题，空状态使用与其他面板相同的居中样式。
- 简洁模式将实时和已结束的思考收进默认折叠的过程卡。记忆确认卡片留在对话中出现的位置，处理后可展开查看变更。
- 对话详细程度现在只决定过程卡的默认展开状态。详细与简洁模式渲染同一套卡片，折叠后思考始终收在卡内。
- 工具行现在也在结果旁显示本行耗时，运行中实时读秒、结束后定格；已结束的思考标签由「思考」改为「已思考」。
- Artifacts 现在只收新建交付物（文档、图片、媒体、表格、归档以及独立页面/数据文件）。代码与配置等例行改动只进变更视图，回复里的链接不再收集，同一交付物被重新生成时归属更新到最新工具调用。
- 桌面通知统一到系统通知中心：本机与远程服务一视同仁，轮次完成时机（从不 / 仅在未聚焦时 / 始终）加权限、问题两个独立开关取代原来的单一开关，点击通知会打开对应会话；左下角浮动提醒卡已移除，待处理计数只保留在侧栏页脚。
- 文件采集不完整的回合不再在对话里显示误导性的「0 个文件已更改」卡；右侧「变更」面板按没有任何变更记录处理。
- 桌面端在当前服务中显示其他已连接服务的回合通知。其他服务的待审批权限、待回答提问和待确认记忆也会出现在服务提醒中。
- Windows 上的 PowerShell 命令改用 `tree-sitter-powershell`，按实际执行的解释器分别分析 PowerShell 7 与 Windows PowerShell 5.1，覆盖各版本不同的别名（`curl`、`wget`、`sc`）、条件执行（`if ($?)`、`&&`、`||`）、管道、重定向和写入类 cmdlet；写入受保护路径的静态目标按受保护写入处理。
- Windows 文件树的路径头不再显示 `\\?\` 扩展路径前缀，标题、提示与错误文本都使用普通盘符路径。
- 新会话现在正确使用设置页的默认对话模型显示在输入框；此前它会被 providers.toml 的默认模型盖过。
- 文件面板现在默认列出被 git 忽略的文件并隐藏点文件，底栏筛选菜单可切换显示隐藏文件、显示已忽略文件（远程列表在客户端按开关过滤）。
- 文件与变更面板共用一条底部筛选栏：文件把可见性开关移入带圆点提示的筛选菜单，并新增服务端递归文件名搜索框；变更保留文字下拉，在客户端按路径过滤已加载列表。文件树刷新改为原子替换，不再先清空列表。
- 点击系统通知时，如果对应的服务已不可用，不再跳转到设置/服务列表，而是留在当前页面并提示服务不可用；通知点击现在使用当前活跃窗口。通知标签改用 `::` 分隔服务与会话 ID，修复含连字符的 UUID 会话 ID 被误解析成其他服务的问题。
- 过程汇总标题及内部各行的耗时改为紧跟条目文字显示，不再靠右贴着折叠箭头；外层汇总标题去掉 Brain 图标，只保留在内层「已思考」行上。
- 对话里的文档标签与文件面板右键菜单现在都能在本机用外部应用打开：本机文件直接打开，远程文件经限长下载（25 MiB）后打开临时副本，文件缺失时报错而不是报 LaunchServices -50。
- `kithd` 日志（`kithd.log` 和 stderr）改用带时区偏移和三位毫秒的 RFC 3339 本地时间（例如 `2026-12-24T01:44:04.123+08:00`）；读取不到本机偏移时回退到 UTC。
- 守护进程日志更丰富，并新增开发者模式日志查看：主循环现在记录回合起止、模型调用耗时/重试/停止原因/用量、工具执行结果、压缩，以及每条沙箱命令的后端与是否生效（不新增存储，仍写入现有轮转的 `kithd.log`，密钥照常脱敏）；桌面端进程也写自己的 `logs/desktop.log`。新增需鉴权的 `GET /v1/logs?limit=N` 端点返回日志尾部行；设置 → 通用新增「开发者模式」开关，开启后显示「日志」页签，可直接查看最近日志并刷新，无需再进日志目录翻文件。
- 设置中的权限规则按作用域拆分：「设置 → 权限」只管理全局规则；每个项目详情新增「权限」页签，可新建、编辑和移除只对该项目生效的规则（包括审批卡「总是允许（本项目）」写入的规则）。
- 修复新会话尚未发送消息时，右侧变更「自上回合」一直显示“正在加载回合变更…”的问题，并在切换到该筛选且尚未拉取数据时发起一次加载。
- 统一在窗口顶部居中弹出错误通知：错误通知默认不自动关闭、重复错误去重替换，并提供常显的复制与关闭按钮；单次命令失败不再覆盖连接状态。对话回合错误、压缩失败、连接失败、插件/MCP/服务失败、远程访问错误、预览与抽屉错误以及失败的工具输出均支持一键复制。
- 将通用、外观和内容预览合并为通用与外观与布局。服务连接测试显示成功或失败提示，添加和编辑远程服务改用弹窗。
- 运行状态和读秒移入对话过程标题，过程结束后显示可用的最终耗时。浮岛仅在浏览历史时显示回到最新，并保留待处理审批和提问数量。
- 新会话默认使用当前会话模型生成跟随用户语言的简短标题。模型设置支持指定独立标题模型，已有会话可通过右键菜单重新生成标题；首次发送自动生成标题或手动重新生成期间，侧栏和顶部标题会显示加载转圈和文字扫光动效。
- 移除助手回复正文下方重复的链接产物标签，链接仍可在 Artifacts 列表中查找。
- release Web 和 PWA 资源在 wasm-bindgen 后使用 Binaryen 的 `wasm-opt -Oz` 优化 WASM，再进行 brotli/gzip 预压缩，本地构建与发行包共用同一脚本。
- 长会话改用可变高度虚拟列表，只渲染视口及附近的对话行，复用最近浏览过的回复 Markdown 解析状态。加载旧历史和实时输出时保留阅读位置。
- 桌面和 Web 打开长会话时先加载最近的消息，向上滚动接近顶部或点击「加载更早的消息」可继续读取历史，并保留阅读位置。同一服务内最近打开的会话缓存在内存中，切回时续订事件流。
- Command Code 的 `/chat/completions` 和 `/messages` 请求现在会带上 `CommandCode-Session-Id` 请求头：对话轮次复用当前会话 ID，自动审批分类器复用 `<session_id>:auto`，连接测试、标题生成、压缩和记忆提取等无会话请求每次生成新的 UUID v4。
- 对话视口按滚动位置显示上下边缘渐隐：顶部有内容滚出时显示 `18px` 轻渐隐，底部未贴底时显示 `44px` 两段缓动渐隐（避免正文在输入框上方被硬裁切），浮岛胶囊同步改用 `composer_fill` 底色和 `border_muted` 描边以呼应下方输入框。
- 设置侧栏里的当前服务切换项改为融入侧边栏底色（`theme.sidebar`、8px 圆角，状态点描边与主侧栏底部保持一致），去掉原来的浅底边框卡片。
- 设置页列表行和卡片头部的重复操作（服务列表的测试/编辑/移除、归档的恢复/删除、记忆的编辑/删除、权限规则的编辑/删除/移除行、MCP 删除、远程访问的扫码登录/关闭/刷新、设备令牌吊销，以及模型列表的刷新/添加/配置）统一改为 30×30 的幽灵图标按钮，并保留无障碍标签和悬停提示；表单提交/取消、主操作和删除二次确认仍保留文字按钮。
- 外观主题新增峡湾（`fjord`）和绛石（`garnet`）两套明暗协同配色，总数增至十套，并补充对应对比度与切换测试；色块选择器在窄屏下自动换行。
- 服务列表行增加操作系统图标与连接状态点，记忆编辑支持多行输入，上下文分类用量条的非零段保留首尾圆角。
- 提问、审批、记忆变更卡片中的长回答、问题、选项和报错文本改为在卡片内换行，不再超出右边界。三类卡片统一使用带图标的 13px 次要色标题栏和主色正文；已回答提问的回答放进带边框的独立区域并在左侧显示「已回答」徽章；审批卡片标题统一为「请求批准」，并增加工具名/风险等级徽章和等宽命令框（已处理卡片展开态同步使用）；折叠态摘要文字提亮至 `text_muted`。待处理与展开后的记忆变更条目改用与提问卡片选项一致的边框条目与操作徽章样式，待处理记忆变更按钮与审批、提问卡片保持一致。
- 对话里的 `edit`/`write` 文件改动组与回合末尾汇总卡片统一为同一套卡片样式：点击文件行在卡片内展开或收起内嵌 diff，只有点击右上角的审核按钮才在标签页打开差异。缺少完整修改前内容的历史 `edit` 片段也可在审核标签中查看，并隐藏原文件行号。`edit`/`write` 改动组下方不再重复出现产物标签。
- 思考行、工具行、查阅分组和过程汇总行统一使用相同的行样式、悬停底色、右侧箭头和展开内容左侧竖线。详细模式与简洁模式对包含工具调用的过程段共用同一套可折叠汇总块（简洁默认收起；详细进行中默认展开并跟随最新输出，结束后自动收起；两种模式手动切换后均保持用户选择）。展开后的高度按对话区可用空间计算：顶部留出 `38px`（移动端/PWA `20px`）以便点击折叠标题，底部停在浮岛按钮上方（`CONVERSATION_BOTTOM_PAD`），并修复 `v_flex` 直接挂 `overflow_y_scroll` 导致的子项被压缩或溢出覆盖问题。对话主滚动区以及过程汇总块、工具输出、提问/审批/记忆卡片和历史刻度栏统一改用 `ScrollBounce`，在可滚动卡片内上下滚动时不再带动外层对话一起移动。过程汇总统一按「查阅 / 运行 / 调用 N 次工具」三类计数（移除已不再走汇总块的 `tool-changed` 死 key），工具摘要优先提取 `file_path` 等常见 MCP 字符串字段，避免把原始 JSON 直接显示在行上。`edit`/`write` 文件卡片独立放在汇总块之外，避免内嵌 diff 被限高裁切；思考行增加大脑图标并将中文「已思考」改为「思考」。移动端/PWA 下折叠箭头常显，行高和审核按钮放大至 36px。
- 统一会话动作文案、量词与格式：`grep` 和 `web_search` 统一用「搜索」，`task` 改为「委派」，`todo` 改为「更新待办」并在右侧显示项数（不再直接输出原始 JSON）；混有搜索/列出的查阅组改为「查阅 N 项」并用顿号分隔，运行中去掉重复的「查阅 · 」前缀；失败与停止计数补齐中文量词（「N 项失败」「N 项已停止」），`stream-done` 改为「已完成」，并去掉「等上面的请求处理完」末尾句号。连续阅读、列出和搜索默认合成一行「查阅」。运行成功时省略退出码，折叠且运行中的行用思考微光展示当前动作。
- 用户发送的长消息、URL 和长单词现在会在消息气泡内换行，不再在 PWA 和其他窄布局里向左溢出屏幕。
- 工具结果现在带状态而不只是错误位：被停止、取消或拒绝的工具调用不再显示成失败，也不用红色；动作行按状态显示本地化文案（已停止、已取消、已拒绝）。中断或崩溃后缺少结果的工具调用标为已停止，而不是错误。回合被中断时，对话内显示「回合已停止」提示。CLI 也会打印已停止、已取消、已拒绝的工具结果；停止回合时取消的权限等待显示为已停止，而不是已拒绝。
- 待办托盘标题行与待办条目同高，标题不再占一条偏高的带子。
- 回合结果卡片最后一行悬停时，底角不再露出直角。
- 输入框和外托盘不再使用投影。聚焦时描边改为实色；有托盘或草稿底栏时，托盘改用更深或更暖的底色，和输入框分开。
- 输入框的模型按钮显示模型名和当前思考档位。点开后在同一个弹层里切换模型并调整思考强度，弹层标题为「思考强度」。
- 打开会话后，输入框在模型按钮和发送按钮之间显示上下文占用环。点开可查看系统提示词、规则、技能、记忆、工具和对话等分类用量，以及上回合和本会话的缓存命中率。设置页和 `kith usage` 也会写出缓存命中率。占用优先用最近一次模型请求的真实输入；上下文窗口跟发现到的模型上限，不再在未知时误用 64k 回退。打开面板时会刷新规则、技能和记忆，不用先发一条消息才能看到这几项。
- 记忆写入可询问、自动或关闭，默认询问。回合结束和压缩前可以新增、更新或删除记忆；询问档会先列出变更供确认。
- 雪白深色主题下，开启的开关改为浅色轨道加深色滑块，开启状态可以看清。琥珀和鸢尾的深色主题也改用深色滑块。
- 右键内容标签可关闭当前标签、关闭其他、关闭左侧、关闭右侧或关闭全部。
- 回合结束后，改动文件收成一张卡片，写明更改了几个文件，右侧是审核图标，并列出每个文件的增减行数。卡片先最多显示 5 个文件，其余收在「再显示 N 条」里。标题用次要文字色，与文件名区分。点审核图标会打开该回合全部文件的差异标签；多于一个文件时，差异页顶部显示上一个、下一个和当前位置。发出下一条消息后，这张卡片留在该回合末尾。右侧「变更」不再显示回合编号，也不再提示可能包含会话外的修改。未提交与自上回合使用同一套顶栏和文件行：文件数、合计增减行数，以及状态字母、文件名、目录和该文件的增减行数。
- 保存 owner 配置、服务商和 API key 的请求共用一把写锁，provider 注册表也在同一段里重建；同时保存不再丢失某次改动，也不会让旧配置覆盖新注册表。保存 owner 配置时会带上客户端上次读到的快照，期间设置若有变化会返回冲突，不再覆盖较新的值。
- 可在设置中为当前连接的 `kithd` 配置出站代理。留空保留默认代理发现；手动填写的 HTTP(S) 或 SOCKS5 URL 禁止包含凭据。设置覆盖模型服务商、ChatGPT OAuth、联网工具和远程 HTTP MCP 连接；已有 MCP 连接重连后才使用新设置。`web_fetch` 仍检查 URL 和本地 DNS，但无法控制代理独立解析 DNS 或其最终连接目标。
- `kithd` 在客户端支持时用 brotli 或 gzip 压缩 JSON 和接口响应，并直接提供 Web 资源预先压缩好的 `.br` 和 `.gz` 文件。带版本参数的 `/pkg/*` 用 `immutable` 长缓存；`/`、`/index.html`、`sw.js` 和 manifest 保持 `no-cache`。Service Worker 对 `/pkg/*` 改为缓存优先，再次打开 PWA 时加载更快。打开会话时快照请求有 15 秒超时，失败后按退避重试三次，等待期间显示加载状态。
- 修复多行工具输入在调用摘要中与对话内容重叠的问题。
- 修复回合结束后文件汇总尚在保存时，立即压缩或回退检查点会被拒绝的问题。
- 支持复制对话消息的 Markdown 原文，或将消息引用到输入框并保留已有草稿。
- 对话过程可选择详细或简洁展示；回合结束后显示耗时、可用的输出速度和工作目录文件变化。右侧「变更」可切换未提交文件与上一回合的变化。
- 右侧「变更」与 Artifacts 面板的筛选改到底栏，不再用列表上方的按钮切换。
- 桌面布局将鼠标移到消息上显示操作和回合统计，移动布局直接显示。操作栏与用户和助手消息均保持间距。
- 桌面端可在默认浏览器中打开当前服务，CLI 新增 `kith web`；支持为其他设备生成两分钟内有效的一次性登录链接和二维码。
- Web 与桌面端共用服务卡片，显示所连服务的系统图标、版本和状态；登录成功后加载当前版本的 Web 界面。 显示 WASM 下载进度，下载停滞或图形界面初始化失败时提供重试。
- Web 共用远程桌面端的项目目录选择、文件树、文本预览、工具差异读取和 ChatGPT 账户操作。
- 远程访问页按本机 Web、局域网、Tailscale、口令与设备令牌分组，可选择 Tailscale 私有网络（Serve）或公网（Funnel）HTTPS 访问。
- 设置由居中弹窗改为占满整个窗口的完整页面：打开期间隐藏左右侧栏与命令面板，离开后恢复进入前的左右侧栏开合状态，并支持在设置页内直接打开编辑与确认弹窗。
- 重排设置侧栏：上段「应用」（通用、外观、内容预览、桌面端服务列表）保存客户端本地偏好，分隔线下方用带操作系统图标与状态点的服务卡片标明当前服务（多服务时支持在设置内直接切换），下段分为「模型与用量」「项目管理」「工具与扩展」「安全与访问（权限、远程访问）」，底部为「关于」；`busy_mode` 从 `config.toml` 迁回客户端本地界面偏好（`ui.json` / `kith.ui-prefs`）。
- 远程「添加项目」改为独立目录浏览弹窗（可从侧栏或「设置 → 项目」卡片头打开），支持回车跳转、左对齐文件夹列表和隐藏文件夹开关（默认隐藏以 `.` 开头的目录），并修正取消按钮的本地化文案。
- 在本地「设置 → 远程访问」页新增 Web 口令设置与清除控件；连接远程服务或使用口令/设备令牌登录时，「远程访问」整页改为只读提示（桌面端提供切回本机设备的快捷按钮），不再向全局连接状态泄露 `403` 错误。
- 修复已连接但尚无会话与项目的服务在侧栏左下角状态点仍显示灰色的问题。
- 收口 `/v1/auth/devices*`、`/v1/auth/password` 与 `/v1/remote` 的访问权限：仅允许本机 daemon token 及由其换取的 `Local` 浏览器会话，`kith_dev_` 设备令牌、派生浏览器会话与口令会话一律返回 `403 Forbidden`（即使经由 `127.0.0.1` 反向代理也不放行），日常操控与普通设置权限不受影响。
- 对话输入框的权限模式控件新增悬停提示。
- 远程访问设置将连接协议放在远程入口开关之前。
- 「关于」页面的服务连接状态不再重复显示标题和值。
- 设置中的布尔值使用开关，两个选项使用分段切换，更多选项使用下拉菜单；主题配色和应用图标保留可视化选择。
- 浅色模式下，左下角设备头像的背景色与对话区域一致。
- Tavily 和模型服务商的 API key 设置在标题旁显示配置状态圆点。
- 设置中可以管理全局和项目 MCP 服务器，按服务编辑配置并开启或关闭；表单提供输入示例和字段提示，MCP 服务器不再重复显示在插件列表中。MCP 和插件卡片显示已启用数与总数。
- 项目 Skills 标签的数字改为已启用技能数。
- 修复全局技能开关和 `kith skill` 全局开关命令返回 404 的问题。
- 设置中的全局和项目技能默认折叠，展开后可查看技能介绍。
- 「设置 → 技能」列出全部 skill 并提供全局开关与已启用数量，「设置 → 项目 → 某个项目 → Skills」提供项目级开关。关闭的 skill 不进模型上下文，也不出现在技能列表里。
- 插件可以自带 `skills/` 目录，插件生效时其中的 skills 可用。
- 新增 `kith skill list` / `enable` / `disable` / `reset`（加 `--project <id>` 操作项目级覆盖）和 `GET` / `PUT /v1/skills`、`GET` / `PUT /v1/projects/{pid}/skills`。
- 编码和办公合并为一种模式：Kith 以编程为核心，办公通过插件兼顾。侧栏顶部的工作模式下拉、`/work-mode`、`--work-mode` 和 `PUT /v1/sessions/{id}/work-mode` 已删除，空会话的欢迎语是「今天有什么可以帮你的？」。
- 除内置记忆插件外，插件默认关闭，在「设置 → 插件」里按全局或按项目开启。`kith plugin enable` 和插件设置页的生效状态不再区分模式。
- 无项目会话的工作目录改为 `<KITH_HOME>/workspace`，不再是 `workspaces/coding` 和 `workspaces/office`。
- 内部命名清理：`permission_rules.owner_id` 改为 `scope_id`（全局规则为空），`sessions.owner_config` 改为 `config`，单用户化遗留的存储仓库去掉 `owner_` 前缀。行为不变。
- 技能和插件开关改为二态开关，不再区分开 / 关 / 默认：开关显示生效值，拨到与继承值不同的值写覆盖、拨回继承值即清除覆盖；技能默认开、插件默认关不变。全局技能额外从 `~/.claude/skills` 和 `~/.agents/skills` 发现。
- Web 端新增 PWA 支持（`manifest.webmanifest`、应用图标与手写静态 `sw.js`）以及视口 `< 768px` 下的独立移动端外壳（单行顶栏、抽屉式左右侧栏、可展开紧凑输入栏与两段式设置页），并适配 iOS Safari 独立 PWA。
- 改进 iPhone PWA 与移动布局：画布铺满状态栏与底部安全区（并修正 iOS 独立模式视口高度不足导致的重复留白），输入栏改为单行胶囊，`+` 按钮把添加图片、权限、模型、思考强度与草稿项目合并到同一个面板，预览增加可横向滚动的标签条，移动端控件点击区域更大。Web 端重做登录页；页面回到前台、网络恢复或事件流空闲超时后自动重连，页面背景与浏览器主题色跟随应用内主题切换。
- Windows 上启动 shell 与子进程前剥离工作目录中的盘符和 UNC `\\?\` 扩展路径前缀，避免 `cmd.exe` 误判为 UNC 并回退到 `C:\Windows` 导致相对路径命令在错误目录执行。
- macOS 桌面端「设置 → 关于」新增「命令行工具」入口，可一键将 `Kith.app/Contents/MacOS/kith` 软链到 `/usr/local/bin/kith` 或 `~/.local/bin/kith`。
- Server 安装脚本 `install.sh` 与 `install.ps1` 增加交互式欢迎页、安装确认与首次安装后启动后台服务询问，同时支持 `--yes` / `--start` / `--no-start`（Windows `-Yes` / `-Start` / `-NoStart`）与无 TTY 静默安装。
- 新增会话产物记录：自动收集 `edit` / `write` 写出的文件、`shell` 与插件执行生成的文件（执行前后目录对比）以及对话回复中的链接；左侧新增独立 Artifacts 入口支持按类型、项目与关键词筛选，对话流内显示生成的产物，右侧 `Artifacts` 面板支持会话/项目切换与创建时间显示，本机桌面用外部应用打开，Web 与远程连接提供预览与下载。
- Artifacts 页在中文界面也使用 Artifacts 这一名称；行内「打开所属会话」会进入对应会话，本机还可在系统文件管理器中打开产物所在目录。列表改为与现有界面一致的筛选和行样式，打开文件与打开所在目录使用不同图标。
- 列表和面板在没有内容时改为使用 GPUI Kit 的 `Empty` 占位，只保留图标和短标题，不再用手写说明句。
- 圆角收成一套按用途选用的尺度：标签 4px，控件和列表行 8px，卡片、浮层、对话框和气泡 12px，输入框仍为 20px，胶囊保持全圆角。
- 所有 tooltip 统一为设置说明所用的样式：12px、次要文字色。
- 输入框 placeholder 改用更浅的最弱文字色，避免和已输入内容抢对比。侧栏底部服务卡片下方不再多留内边距。
- 外观主题新增琥珀、鸢尾和雪白三套，明暗协同配色增至八套。每套配色统一设置正文文字、列表底色、光标、滚动条和可读的差异新增颜色，并有各主题的对比度测试。

## [v0.1.0-alpha.8] - 2026-12-19

### English

- Download Desktop for the full app (`.dmg` on macOS, `-setup.exe` on Windows, `.deb` / `.rpm` on Linux) or Server for headless use. Both include `kithd`, `kith`, and the compiled Web client. These builds lack publisher signatures and macOS notarization. Pre-release data is not migrated; point `KITH_DATA_HOME` at a fresh application data directory for this release.
- Settings → Project management → Archive lists archived sessions, with a project filter, archive time, unarchive, and delete. The sidebar and session summary stream no longer show archived sessions after a restart.
- Hovering a sidebar session shows the current activity when the session is busy, or the full title when it is idle.
- Compacting a session from the sidebar menu shows a spinner in front of that session's title, even when another session is open. Compact runs in the background, so other sessions can still be opened while it finishes. Compacting the open session also shows Compacting context above the composer, then reports the token counts, an empty history, or the error under the conversation.
- File checkpoint and fork-from-history dialogs show the current session title in a labeled bar, separate from the list below.
- New Session in the sidebar uses the same text style as Manage connections in the service menu.
- Dialog titles are 15px semibold. Settings page titles and the session title use the 14px medium title style. Empty-state messages use the 13px secondary style.
- Fork from history lists user prompts only. The new session keeps the history before that prompt and puts the original text back in the composer so it can be rewritten.
- File checkpoint dialogs list each checkpoint as a collapsed panel titled with that turn's message. Expanding a panel shows the changed files, one path per line, relative to the session directory when possible.
- Session and project dialogs leave 12px between the title and the content. Their action buttons are 30px tall, matching Settings controls.
- The sidebar service card uses the 12px card radius, matching other cards. The settings button beside it keeps the 8px control radius.
- Sessions without a project are listed under Sessions in the sidebar. The draft picker and title bar call this choice No project.
- The divider between the sidebar and the conversation is hidden until the boundary is hovered or dragged.
- The sidebar brand mark and New Session are left-aligned with the Sessions and Projects labels.
- New Session follows the current session. If that session belongs to a project, the new session is created in the same project. On the draft page, or when the current session has no project, the new session also has no project.
- The sidebar lists Sessions above Projects. Both section rows can be expanded and collapsed, and those rows are a little taller with 14px labels. A chevron sits beside the name, and hovering the row no longer paints the whole row. Add project uses the folder-plus-corner icon. Project rows no longer show a More button; right-click still opens project settings and remove. Collapsing Projects hides every project; each project can still be collapsed on its own.
- Settings rows keep titles and controls on one line. Helper text that is not obvious from the label sits in an info-icon tooltip styled like the default permission-mode help. Status, paths, and errors stay visible under the title. Settings labels for wrap and change markers are now Wrap and Change markers.
- When Desktop has more than one service, the sidebar shows only the current service's projects and sessions. Switching services at the bottom refreshes that list. Approvals, connection failures, and session errors on other services appear in a card above the service button; clicking a row switches to that service and opens the related session when there is one. Running sessions show only in the service menu.
- The session title no longer repeats the current service name. The sidebar footer and service menu show each service as a card: a larger colored operating-system mark in a circular frame, the service name, and the `kithd` version. The rows are a little taller. The local service is named This Mac, This PC, or This Computer from the machine's operating system. Settings uses This Device, Services on other devices, and Let other devices connect to me. Hovering the card shows the full address and the operating-system name. Connection status is the dot on the frame. `GET /v1/version` now includes `os_id` and `os`.

- Desktop → Settings → Remote devices lists each candidate remote address on its own row with a copy button. Closing the local remote entrance disconnects that entrance immediately, including open event streams, so the switch can be turned off.

- Desktop → Settings → Server connection lists this computer, services on other computers, and the add-remote form. The local remote entrance switch lives on Settings → Remote devices with device tokens. Remote transport and candidate addresses appear only while remote access is open.

- Desktop → Settings → Server connection can open or close the local `kithd` remote entrance, choose whether it reopens after restart, and pick HTTPS or HTTP. HTTP shows a plaintext warning. The local loopback address stays available either way. SSH tunnels and reverse proxies are unchanged.

- Revoking a device token also ends the browser sessions created with that token and closes its active event streams. Other devices, the local token, and password login keep working.

- Desktop keeps a connection to every saved service at the same time. Switching the shown service restores that service's open session, tabs, file previews, and unsent draft, and does not disconnect the others. When more than one service is saved, the sidebar shows the current service's projects and sessions, and the session title shows the current service. Each connected service uses one summary event stream (`GET /v1/events`) for session status changes, pending approvals, and finished turns; a service that does not offer that stream falls back to periodic list refresh.

- Desktop can save several remote services. Settings → Server connection lists the local `kithd` and each saved service with connect, test, edit, and remove actions, and the sidebar status menu switches between them. Each service keeps its own device token in `credentials/remote/services/<id>.json`, bound to its address; the list itself is stored in `state/desktop/servers.json` on this Desktop only. Desktop starts connected to the local `kithd`.

- Removed the reply language setting and `owner_config.locale` from the service configuration. Agent system prompts and work-mode prompts are always assembled in English, and the prompt asks the model to reply in the language the user writes in. The CLI no longer reads the service configuration for its interface language; it uses `--locale`, `KITH_LOCALE`, the environment, or the system language.

- Interface preferences (interface language, color mode, accent color, app icon, fonts and display settings, conversation width, thinking display, and desktop notifications) are now stored on each device: Desktop in `state/desktop/ui.json`, Web in browser `localStorage`. They no longer live in the service's `config.toml` and do not change when switching services. Old interface keys left in `config.toml` are ignored.

- Raised the Auto permission classifier's output limit from 512 to 1,024 tokens so reasoning models are less likely to stop without a visible verdict and fall back to asking.

- Fixed resolved approval and question cards without a matching conversation location appearing after later replies.

- Show cumulative added and removed lines on each file and expand its changes directly in the conversation.
- Inline diff cards now hide their duplicate file header, drop the "changed excerpt" label, and size to their content so excerpts sit close together.

- Fixed inline diffs for successful edits when the original file snapshot is unavailable.

- The thinking display now defaults to the scrolling window, and Settings → General lists the options in the order Scrolling window, Fold when done, Expanded.
- Added a copy button to code blocks in assistant replies.
- Fixed Tab switching in the command palette and Shift+Enter inserting a newline in the conversation composer.

- The conversation stream groups consecutive `edit` / `write` calls separately from other tool calls, showing call counts and running or failed counts when present. File groups collect calls by path; expand a file to inspect individual calls and available diffs. The file row opens the latest call's diff when available, not a net diff. Thinking, message text, approvals and questions mark group boundaries.
- macOS packaging now creates DMGs with `diskutil image create from` when available and falls back to `hdiutil create` on older systems.
- Reduced the gap after collapsed and empty projects in the sidebar.
- Use `kith status` to check the daemon and `kith service status` to inspect the local user service. Run `kith service install --enable --now` to install, enable login startup and start immediately. Starting and stopping no longer change login startup.
- Explore commands with `kith --help` and `kith service --help`. Device tokens move to `kith device add/list/revoke`, Web passwords to `kith password set/clear`. Use `kith auth status` for ChatGPT sign-in.
- Run `kith paths` to see the user and application data directories. Credentials now live under `credentials/`. This preview does not migrate old databases or credentials. Reconfigure API keys and sign in again.
- Configure MCP servers in `~/.kith/mcp.json` or a project's `.kith/mcp.json` using `mcpServers`. Project servers still require explicit approval.
- On macOS, clicking Kith in the Dock reopens the main window after you close it.
- The Windows desktop app now starts without a console window.
- On Windows, shell commands, Git and plugin processes started by the background service no longer open a console window.
- On Windows, the shell tool tries PowerShell 7, Windows PowerShell 5.1, then Git Bash. It tells the model which syntax to use and requests UTF-8 output from PowerShell.
- The Windows sandbox now starts a restricted child to check that commands can run. If the check fails, Kith blocks the command and reports the error in `kith doctor`.
- Windows and Linux have a separate title bar with File, Edit, View and Help menus. Search, tabs and the right panel toggle sit below the draggable area. The close button keeps its icon visible while hovered and pressed.
- The standard conversation and composer width is now 760 px, giving permission buttons and other content more room.
- The composer tray uses consistent row heights across messages, to-dos, and running tasks, with a spinner indicating running tasks.
- Added tool icons and horizontal padding to conversation tool rows.
- Removed the extra spacing above permission and question cards in the conversation stream.
- Sidebars now respect the minimum space for the conversation and split preview, and the composer toolbar wraps when space is tight. The minimum desktop window width is 1120 px.
- The thinking ticker keeps the newest line in focus near the center, fades the upper and lower thirds, and scrolls smoothly as text wraps.
- The run status and jump-to-latest overlay above the composer now uses the same full capsule shape as the Windows and Linux title bar search.
- The run status above the composer no longer changes width on every tick: elapsed seconds use tabular digits and a two-digit readout.
- Startup and New Session now open a vertically centered draft page with the composer and a bottom context bar to pick a project (or Kith Space, with its own `House` icon) and view the current Git branch before sending the first message; the bar hides once the conversation starts. Unassigned sessions are now labeled `Kith Space` (`Kith 空间` in Simplified Chinese) in the sidebar, command palette, and draft picker.
- Active sessions now show pending messages, to-dos, and running subagent tasks in a unified tray attached above the composer, with compact text tabs that size to their content when multiple categories are present, a folded progress summary (e.g. `1/4`) by default for to-dos, and scrolling beyond five rows. The to-do summary uses a chevron button to expand or collapse, and to-do and task rows use a chevron button to open details without highlighting the whole row. The queued row's kind toggle uses faint text and editing is an icon button.
- The inline diff card for `edit` and `write` calls always shows the unified diff without wrapping and scrolls horizontally; its own layout and soft-wrap buttons are gone, since the right-side diff tab keeps both. The header's hover fill follows the card's rounded corners, and the diff content is inset to keep its square corners inside the frame.
- The composer model selector now shows the provider icon, full model name on hover, a wider popover with a taller search field, and an always-visible reasoning effort trigger that resolves unset models to a concrete default level. In Settings → Models, known detected capabilities (reasoning, tool calling, image input, fast mode) are read-only; only unknown capabilities can be configured (`Custom` for reasoning, `Supported` / `Unsupported` for boolean flags).
- Removed the pending-review confirmation workflow and `memory.auto_adopt` config key: memories written while a layer is enabled take effect immediately and can be edited inline or deleted in Settings → Memory and Settings → Projects.
- Polished dialogs and settings UI: redesigned the command palette into a frameless dialog with horizontal Sessions (default) and Commands tabs (`Tab` to switch, `/` to jump to commands, project labels on sessions, icons and shortcuts on commands, and a keyboard-hint footer), vertically aligned dialog titles with their close icon, added footer action buttons to Rename / Add Project dialogs, moved the permission rules hint into a header info tooltip, unified Simplified Chinese terminology on「沙箱」, simplified per-project sandbox and global memory settings into switches, fixed project plugin tab counts, removed the duplicate global memory switch from Plugins, raised the settings modal max height to 760 px, adjusted first-launch window size to 1360×840 and default sidebar width to 280 px, and reorganized Settings into five groups (Preferences, Models & usage, Project management, Tools & extensions with Memory, Built-in tools [web search & web_fetch allowed domains], MCP servers, Skills placeholders, and Plugins, and Security & system).
- Desktop now remembers the open state and widths of both the left sidebar and the right drawer across restarts in `window.json`.
- Improved in-place overwrite installation: `kithd` now supports `--version` / `-V`; `GET /v1/sessions` includes `running_sessions`; the desktop app checks `/v1/version` on startup and restarts a local `kithd` whose version does not match only when no sessions are running (leaving active turns and remote connections untouched); Settings → About now displays both the client version and the connected `kithd` version; and the Windows installer and Server install scripts (`install.sh`, `install.ps1`) stop a running `kithd` before replacing files and restart the user service if it was running.
- Wired and refined the core agent system prompt: `kithd` now loads the localized `prompt-core-system` (replacing the placeholder default), adds a cache-friendly trailing `# Environment` section (OS, UTC date, working directory, project scope, and shell sandbox state) inherited by subagents, strengthens `explore`/`general` subagent prompts, and clarifies tool descriptions for `edit`, `shell`, `todo`, and `task`.
- Rewrote the README around installation and first use: the interface walkthrough moved to `docs/usage.md`, the local packaging guide moved to `docs/packaging.md`, API keys are described by `<KITH_HOME>` instead of a hard-coded path, and the preview note now points at `KITH_DATA_HOME` for carrying over a database.

### 简体中文

- Desktop 提供各平台原生安装包（macOS `.dmg`、Windows `-setup.exe`、Linux `.deb` / `.rpm`），Server 提供适合无图形环境的压缩包。两者都带 `kithd`、`kith` 和预编译的 Web 客户端。内测包没有发行者签名或 macOS 公证。预发布版不迁移旧数据，请把 `KITH_DATA_HOME` 指向新的应用数据目录。
- 「设置 → 项目管理 → 归档」列出已归档会话，可按项目过滤，并显示归档时间、取消归档和删除。重启后侧栏和会话汇总流不再显示已归档会话。
- 悬停侧栏会话时，会话忙碌则显示当前活动，空闲则显示完整标题。
- 从侧栏压缩会话时，该会话标题前显示转圈，即使当前打开的是另一个会话。压缩在后台进行，期间仍可打开其他会话。压缩当前会话时，输入框上方也显示「正在压缩上下文」；结束后在对话下方写出压缩前后的 token 数，或没有可压缩历史、失败的说明。
- 文件检查点和历史分叉弹窗用带「会话」标签的浅底条显示当前会话标题，和下面的列表分开。
- 侧栏「新建会话」改用与服务菜单「管理连接…」相同的文字样式。
- 弹窗标题为 15px 半粗。设置页标题和会话标题为 14px 中等字重。无内容占位统一为 13px 次要文字。
- 从历史节点分叉只列出用户提问。新会话保留该提问之前的历史，并把原文放回输入框，改完再发。
- 文件检查点弹窗把每个检查点做成默认折叠的面板，标题用该轮消息。展开后列出改动文件，每行一个路径，能相对会话目录时显示相对路径。
- 会话和项目弹窗的标题与内容之间留 12px。底部操作按钮高 30px，与设置页控件一致。
- 侧栏底部的服务卡片改用 12px 卡片圆角，与其他卡片一致。旁边的设置按钮仍用 8px 控件圆角。
- 没有项目的会话列在侧栏「会话」下。草稿页下拉和标题栏把这一选择叫「无项目会话」。
- 侧栏和对话区之间平时不画竖线，悬停或拖动边界时才显示拖动手柄。
- 侧栏品牌标识和「新建会话」与下方「会话」「项目」的文字左缘对齐。
- 「新建会话」跟随当前会话。当前会话属于某个项目时，新会话建在该项目下；草稿页或当前会话没有项目时，新会话也没有项目。
- 侧栏把「会话」放在「项目」上方。这两行都可以展开和折叠，行高也更高一些，字号改为 14。名称右侧有折叠箭头，悬停时不再铺整行底色。「添加项目」改用 folder-plus-corner 图标。项目行不再显示「更多」按钮，右键仍可打开项目设置和移除项目。折叠「项目」会收起全部项目；每个项目仍可单独折叠。
- 设置行只保留标题和控件。标签本身不够直观的说明放在信息图标 tooltip 里，样式与默认权限模式的说明一致。状态、路径和错误仍显示在标题下方。内容预览里的「软换行」改为「换行」，「代码变更标记」改为「变更标记」。
- Desktop 有多台服务时，侧栏只显示当前服务的项目和会话。底部切换服务后列表跟着刷新。其他服务的待审批、连接失败和会话出错会出现在服务按钮上方的提示卡片里；点击一行会切到该服务，有对应会话时打开该会话。运行中只在服务菜单里显示。
- 会话标题不再重复当前服务名。侧栏底部和服务菜单用卡片显示每台服务：加大的圆形头像框里放彩色操作系统标识，旁边是服务名和 `kithd` 版本。行高也加大了一些。本机服务按系统显示为「这台 Mac」「这台 PC」或「这台电脑」。设置里改为「这台设备」「其他设备上的服务」和「让其他设备连接我」。悬停卡片时显示完整地址和操作系统名称。连接状态用头像框上的圆点表示。`GET /v1/version` 增加 `os_id` 和 `os`。

- 「设置 → 远程设备」把每个候选地址单独列出，并提供复制按钮。关闭本机远程入口会立刻断开该入口上的连接，包括仍打开的事件流，开关可以关掉。

- 「设置 → 服务器连接」只保留这台电脑、其他电脑上的服务和添加远程服务。本机远程入口开关改到「设置 → 远程设备」，与设备令牌放在一起。远程传输和候选地址只在远程入口打开后显示。

- 「设置 → 服务器连接」可以开关本机 `kithd` 的远程入口，选择重启后是否恢复，以及 HTTPS 或 HTTP。选择 HTTP 时会提示明文风险。回环地址始终可用。SSH 隧道和反向代理不受影响。

- 撤销设备令牌时，用该令牌换取的浏览器会话和仍打开的事件流一并失效。其他设备、本机 token 和口令登录继续可用。

- Desktop 同时保持与每台已保存服务的连接。切换当前显示的服务会恢复该服务打开的会话、标签页、文件预览和未发送草稿，其他服务不断开。保存了多台服务时，侧栏显示当前服务的项目和会话，会话标题标明当前服务。每台已连接服务用一条汇总事件流（`GET /v1/events`）推送会话状态变化、待审批和回合结束；服务不提供该事件流时退回定时刷新列表。

- Desktop 可以保存多台远程服务。「设置 → 服务器连接」列出本机 `kithd` 和每台已保存的服务，可连接、测试、编辑或移除；侧栏状态菜单可在它们之间切换。每台服务的设备令牌单独保存在 `credentials/remote/services/<id>.json`，并与该服务地址绑定；服务列表只存在本机 Desktop 的 `state/desktop/servers.json`。Desktop 启动时连接本机 `kithd`。

- 去掉回复语言设置和服务配置里的 `owner_config.locale`。agent 系统提示词和工作模式提示词一律用英文组装，并要求模型用用户书写所用的语言回复。CLI 的界面语言不再读取服务配置，依次取 `--locale`、`KITH_LOCALE`、环境变量或系统语言。

- 界面偏好（界面语言、颜色模式、强调色、应用图标、字体与显示设置、会话列宽、思考过程显示和桌面通知）改为保存在当前设备：Desktop 存在 `state/desktop/ui.json`，Web 存在浏览器 `localStorage`。它们不再写入服务的 `config.toml`，切换服务也不会改变。旧 `config.toml` 里残留的界面设置键会被忽略。

- Auto 权限分类器的输出上限从 512 提高到 1,024 token，降低推理模型因预算耗尽而无法给出判定、转而询问的概率。

- 修复找不到原位置的已处理审批和提问卡片出现在后续回复末尾的问题。
- 文件行显示累计增删行数，展开后直接查看各次差异和修改状态。
- 内联 diff 卡片隐藏重复的文件头，去掉「修改片段」标签，并按内容自适应高度，让各段差异更紧凑。
- 修复缺少原始文件快照时，成功编辑无法显示内联 diff 的问题。
- 思考过程默认改为滚动窗口，「设置 → 通用」中的选项顺序依次为滚动窗口、完成后折叠、始终展开。
- 为助手回复中的代码块添加复制按钮。
- 修复命令面板中 Tab 切换标签，以及对话输入框中 Shift+Enter 换行。

- 会话流将连续的 `edit` / `write` 调用和其他工具调用分别分组，显示调用数及运行中、失败的数量（如有）。文件组按路径聚合，展开文件可查看每次调用和可用的单次 diff。文件行在最近一次调用有可显示的 diff 时提供打开入口，显示的是该次 diff，不是净 diff。思考、消息正文、审批和提问会结束当前分组。
- macOS 打包优先使用 `diskutil image create from` 创建 DMG，旧系统继续使用 `hdiutil create`。
- 缩小侧栏中已折叠项目和空项目下方的间距。
- 用 `kith status` 查看后台连接，用 `kith service status` 查询本机用户服务。执行 `kith service install --enable --now` 可安装服务、开启登录自启并立即启动。单独启停服务不再改变自启设置。
- 新增中英文分层帮助。用 `kith device add/list/revoke` 管理设备令牌，`kith password set/clear` 管理 Web 口令，`kith auth status` 查看 ChatGPT 登录状态。
- 新增 `kith paths` 查看用户目录和应用数据目录。凭据统一存放在 `credentials/`。预发布版不迁移旧数据库和凭据，需重新配置 API key 和登录。
- 全局和项目的 MCP 服务分别在 `~/.kith/mcp.json` 和项目的 `.kith/mcp.json` 中用 `mcpServers` 配置。项目服务仍须显式开启。
- macOS 关闭主窗口后，点击 Dock 上的 Kith 图标即可重新打开窗口。
- Windows 桌面端启动时不再打开控制台窗口。
- Windows 上后台服务拉起的 shell 命令、Git 和插件进程不再弹出控制台窗口。
- Windows 上的 shell 工具按顺序尝试 PowerShell 7、Windows PowerShell 5.1 和 Git Bash，告诉模型该用哪种语法，并将 PowerShell 输出设为 UTF-8。
- Windows 沙箱现在会实际启动受限子进程，检查命令能否运行。探测失败时，Kith 会阻止命令，可用 `kith doctor` 查看原因。
- Windows 和 Linux 新增独立窗口栏，提供文件、编辑、视图和帮助菜单。搜索、标签页和右侧栏开关移到拖动区域下方。关闭按钮在悬停和按下时仍显示图标。
- 标准模式下的正文和输入框净宽增至 760px，为权限按钮等内容留出更多空间。
- 统一输入框托盘中消息、待办和运行中任务的行高，任务使用转圈图标表示运行状态。
- 会话工具行增加工具图标和左右内边距。
- 移除会话流中权限和提问卡片重复的顶部留白。
- 左右侧栏会为对话区和分屏预览保留最小空间，输入框工具栏空间不足时自动换行。桌面窗口最小宽度为 1120px。
- 思考过程滚动窗口将最新一行聚焦在中部，上下三分之一逐渐淡化，文字换行时平滑滚动。
- 输入框上方的运行状态与「回到最新」浮层改为全圆角胶囊，与 Windows 和 Linux 窗口栏的搜索触发条一致。
- 输入框上方的运行状态读数时不再每秒改变宽度：秒数使用等宽数字并补齐为两位数。
- 启动页和「新建会话」改为垂直居中的草稿页，在输入框下方附着项目切换（默认「Kith 空间」配独立 `House` 图标，以及已有项目和添加项目入口）与选中 Git 项目时的只读当前分支显示，发出首条消息创建会话后自动隐藏底栏；侧栏分组与命令面板中的无项目会话文案也统一为「Kith 空间」（英文 `Kith Space`）。
- 对话中输入框上方改用统一外框托盘承接待处理消息、待办和运行中的子任务：单类不显示标签栏且待办默认折叠显示进度（如 `1/4`），多类共存时以随内容调整宽度的文字标签切换并带折叠按钮，超过约 5 行内部滚动；待办摘要通过右侧箭头按钮展开或折叠，待办和任务行通过右侧箭头按钮打开详情，整行不再响应点击或悬停。排队行的类型切换用 faint 文字，编辑改为图标按钮。
- 会话流里 edit / write 的内联 diff 卡片固定显示合并布局且不换行、超宽时横向滚动，并去掉卡片自带的布局与换行按钮；这两种切换保留在右侧 diff 标签。卡片标题的悬停底色与外框圆角一致，diff 内容也向内缩进，避免直角露出外框。
- 优化输入框模型选择器与模型能力设置：模型按钮前方显示服务商品牌图标，悬停显示完整模型名，展开列表加宽并增高搜索框；支持思考的模型始终显示思考强度按钮，未单独设置时解析为具体默认档位；「设置 → 模型」行内编辑中，已识别的思考能力和工具调用 / 图片输入 / 快速模式只读展示，仅未知项可配置（思考能力提供「自定义」按钮，其余三项提供「支持 / 不支持」两项选择）。
- 移除记忆待确认审核流程与 `memory.auto_adopt` 配置项：开启记忆层后写入直接生效，并在「设置 → 记忆」和「设置 → 项目 → 记忆」中支持行内编辑与删除。
- 优化弹窗与设置细节：命令面板改为单层圆角浮窗与横向「会话（默认）/ 命令」标签（支持 `Tab` 键切换、输入 `/` 自动跳至命令，会话行右侧显示所属项目名，命令项补齐图标与快捷键，底部增加轻量快捷键提示）；修复会话右键弹窗标题与关闭按钮未水平居中对齐的问题，补全重命名 / 添加项目弹窗底部按钮并自动聚焦输入框；权限规则说明收进标题旁信息图标 tooltip；全项目中文术语统一为「沙箱」；项目设置中的「使用沙箱」和「使用全局记忆」改为开关并修复项目插件计数；插件页不再重复显示全局记忆开关；设置弹窗最大高度调至 760 px，首次启动默认窗口调至 1360×840、默认左侧栏宽调至 280 px，设置左侧导航重排为五组（偏好设置、模型与用量、项目管理、工具和扩展［记忆、内置工具（含网络搜索与网页抓取域名白名单）、MCP 服务器与技能占位、插件］、安全与系统）。
- 桌面端在 `window.json` 中一并记住左右边栏的展开状态和拖拽宽度，重启后自动恢复。
- 改进原地覆盖安装：`kithd` 新增 `--version` / `-V` 参数；`GET /v1/sessions` 返回 `running_sessions`；桌面端启动时检查本机 `/v1/version`，版本不一致且当前没有运行中会话时自动重启本机 `kithd`（有运行中会话或远程连接时保持不变）；「设置 → 关于」同时显示客户端版本与已连接的 `kithd` 版本；Windows 安装程序以及 Server 的 `install.sh` / `install.ps1` 在替换文件前先停止正在运行的 `kithd`，原为用户服务运行时覆盖完成后自动拉起。
- 接入并优化 Agent 核心提示词：`kithd` 改为使用本地化的 `prompt-core-system`（修复原先只发送占位句的问题），在系统提示词末尾新增 `# Environment` 段（操作系统、UTC 日期、工作目录、项目范围和沙箱状态，子代理同步继承并保持前缀缓存稳定），强化 `explore`/`general` 子代理提示词，并细化 `edit`、`shell`、`todo` 与 `task` 的工具说明。
- 重写 README，改为以安装和上手为主：界面操作说明移到 `docs/usage.md`，本地打包指南移到 `docs/packaging.md`，API key 路径改用 `<KITH_HOME>` 表示，预发布说明改为用 `KITH_DATA_HOME` 迁移数据。

## [v0.1.0-alpha.7] - 2026-12-18

### English

- Download Desktop for the full app (`.dmg` on macOS, `-setup.exe` on Windows, `.deb` / `.rpm` on Linux) or Server for headless use. Both include `kithd`, `kith`, and the compiled Web client. These builds lack publisher signatures and macOS notarization. Pre-release data is not migrated; use a fresh `KITH_HOME` for this release.
- Fixed existing sessions ignoring changes to the Auto permission classifier model. Changes take effect on the next turn, including switches of the main model when the classifier follows it.
- Fixed disabling reasoning (`ReasoningEffort::None`) on Command Code `/chat/completions` models (including the Auto permission classifier): Command Code expects `"reasoning_effort": "off"` rather than `"none"`. Configured `chat_quirks` on `ProviderPreset` (`COMMANDCODE`) and added `compatibility.reasoning_effort_none` support on per-model overrides for custom OpenAI-compatible gateways.
- Enabled `reqwest` `system-proxy` and `socks` support so providers, MCP HTTP servers, `web_search`, and `web_fetch` follow OS system proxies by default (while loopback `kithd` client connections bypass proxies). Fixed `web_search` and `web_fetch` under TUN Fake-IP proxies (`198.18.0.0/15`): `TavilyBackend` connects to its fixed endpoint directly with redirects disabled, and `web_fetch` allows `198.18.0.0/15` resolved from public domain names while still blocking literal `198.18.x.x` IPs and all loopback, private, and metadata targets.
- Fixed silent stops during long thinking turns: raised the default per-request `max_tokens` from 8,192 to `DEFAULT_MAX_TOKENS` (16,384) for unknown models and `DEFAULT_MAX_OUTPUT_CAP` (32,768, still capped by the model's `max_output` and overridden by explicit per-model `max_output` in `config.toml`) for catalog models, logged `MaxTokens` stops in `kithd`, and showed a visible notice in the conversation when a turn stops due to `MaxTokens`, `MaxSteps`, or `BudgetExceeded`.
- Improved `todo` checklist updates and Auto-mode permission classifier visibility: added checklist update instructions to the `todo` tool description and system prompt, restored the latest valid checklist on session resume while ignoring failed `todo(write)` calls in the UI, compacted oversized historical tool inputs before calling the Auto classifier (keeping user messages intact and falling back to asking when user text alone exceeds 64 KiB), omitted `temperature` when the classifier model requires thinking, logged every classifier verdict and fallback reason in `kithd`, and showed a lightweight safety-check badge on tool rows resolved by the classifier.
- Add the `web_search` built-in tool powered by Tavily. It takes a query and returns titles, URLs and snippets, caps output at 20,000 characters (the rest spills to a temp file), and filters result URLs through the `web_fetch` domain allowlist and blocked-address rules. Network egress goes through the permission engine as `net.search` (Always allow defaults to `*`). Configure `TAVILY_API_KEY` in Settings → General → Web search (`GET` / `PUT /v1/search/config`, stored in `api_keys.toml`) or via environment variable; without a key the tool stays unregistered, and the key never reaches logs or the model context.
- Updated corner radii for dropdowns, buttons, tabs, navigation, lists and cards on Desktop and Web. Send, Stop and circular toolbar buttons keep their shape.
- File tree rows now match the Changes list at 26 px, with the same font size for file names.
- Settings now uses group headings, navigation icons and matching dropdowns and segmented controls. Use Content preview to choose standalone or side-by-side viewing and save the default diff layout and soft wrap preference. Theme and font settings are under Appearance.

- Diff previews now scroll horizontally by default. Use the soft wrap button in the upper right to wrap long lines.
- Replaced the Unified and Split buttons in diff previews with icons. Hover over either icon to see its label.
- Fixed nearly invisible `+` and `-` markers and faint line backgrounds in Desktop and Web diffs.
- Improved the Git Changes drawer and diff preview on Desktop and Web: made change rows more compact (26 px), added an Added / Modified / Deleted summary bar with a refresh button, grouped entries into Staged and Unstaged sections, and opened clicked files in a real Git diff tab (`GET /v1/sessions/{id}/git-diff`) with diff markers and a persistent Unified / Split mode toggle (including staged, unstaged, untracked, and deleted files).
- Fixed mixed CJK font weights and Chinese IME issues in the Web client: removed the tiny spike CJK font subset so all Chinese glyphs render uniformly through the browser's native CJK font fallback, blocked stray `keyCode === 229` and mid-composition `keydown` events from duplicating leading Pinyin letters or triggering shortcuts, and synced the hidden IME textarea to the active input's caret so the OS candidate window follows the cursor.
- Simplified remote `kithd` startup: `--allow-remote` now defaults `--listen` to `0.0.0.0:9495`, automatically loads `<KITH_HOME>/tls/cert.pem` and `key.pem` for built-in TLS when explicit paths are omitted, and accepts direct IPv4/IPv6 `Host` headers without listing server IPs in `--allowed-hosts`. Domain names still require `--allowed-hosts` to block DNS rebinding; `--allowed-hosts` also normalizes accidental schemes, ports, or unbracketed IPv6 entries, and rejected `Host` responses include the rejected host name.
- Reset the client protocol version to 1 as the pre-release baseline.
- Add local packaging entry points: `just dist` and `just dist-<platform>` build Web assets, native binaries and Desktop/Server packages into `dist/` without GitHub Actions (`packaging/dist.sh`). Packaging writes `dist/SHA256SUMS` and `dist/VERIFY.md`, and `just verify-dist` checks it. Server archives now include `uninstall.sh` / `uninstall.ps1`; `--purge` / `-Purge` also removes the data directory. `install.sh` links `kith` and `kithd` into `~/.local/bin` and updates shell PATH when needed; `install.ps1` adds the install directory to the user PATH.
- Replace `kith daemon` with `kith service`. `kith service run` starts `kithd` in the foreground; `kith service start` installs and starts the user-level background service with remote and TLS options; `stop`, `restart`, `status` and `uninstall` manage it. Same-origin browser requests no longer need `KITHD_CORS_ORIGINS`, and source runs find the Web assets in `crates/kith-web/www` after `just web-build` without `--web-dir`.
- Connect to `kithd` over plain HTTP on the local network from Desktop and the browser. Plaintext requires `--allow-remote --allow-insecure-http`, logs a startup warning, and still requires a device token or password. HTTPS or an SSH tunnel remains the safer choice.
- Start a session without a project, or use the same project in Coding and Office. The CLI accepts `--no-project` for `run` and `chat`. Projectless sessions use global memory only when enabled. This alpha changes the database schema. Use a fresh data directory.
- Desktop and Web show the project name and Git branch before the session title. The Changes panel and diff tabs use plus/minus icons. The panel includes edits from the shell and other applications. Sandboxed shell commands can now switch branches, stage files and commit.
- Hover over a tick on the left of a conversation to preview a question and its reply. Click to jump to the question.
- Messages sent during a turn now steer it by default. Choose Queue or Send now in Settings → General. Edit, withdraw, switch delivery mode or send pending messages immediately above the composer.
- Fixed duplicate user messages during a turn and after reconnecting.
- Restored the side-by-side view icon, added a copy button for newly issued device tokens, shortened the device name placeholder and made permission tooltips more compact.
- The sidebar switcher uses a dot-matrix wordmark for Kith Coding and an italic serif wordmark for Kith Office. Its menu opens below the button to avoid the macOS window controls.
- The standard conversation and composer now have a maximum content width of 700 px. Both width modes keep 36 px of padding on each side. History ticks hide when the conversation pane is narrower than 640 px. The centered status and jump-to-latest indicator has more space above it. It blocks clicks on messages underneath and hides redundant tooltips.
- The third permission mode is now Beast (`beast`). It skips approvals and disables the OS command sandbox for that session, regardless of project settings. Explicit deny rules and protected file write checks still apply. The previous `never_ask` value is no longer accepted. Auto is the default and sandbox networking defaults to enabled.
- Add, edit and delete permission rules in Settings → Permissions. Rules created here are always global, default to Deny, and the form lays out action and resource pattern in two columns with multiple rows. Changes apply to the next permission check in open sessions. Approval cards show Allow once, Always allow (session), Always allow (project), and Deny as flat actions.
- Attach images (PNG, JPEG, GIF or WebP; up to 4 per message, 10 MB each) with the composer "+" button or by pasting an image into the focused composer. Pending images show thumbnails and can be removed before sending; sent images appear in the conversation and are passed to vision-capable models. Models that do not support images or whose capability is unknown show a prompt instead of opening the picker or attaching a pasted image.
- When the desktop window is not in front, Kith sends a system notification when a turn finishes or needs approval. Turn notifications show the session title and outcome; approval notifications include the request summary. Turn off Completion notifications in Settings → General (on by default). On macOS notifications require running from the app bundle.
- Question and approval buttons show shortcuts as plain text. Numbered options keep their badges.
- Permission and sandbox settings now save automatically without closing Settings. Hover over the info icon beside the default permission mode for details. Change the current session’s mode in the composer.
- On macOS, switching back to System releases the forced light or dark appearance. Renamed the combined diff marker option to “Color and +/-”.
- Fixed a startup loop that hid projects and prevented settings from being saved when Kith could not create the first session. The welcome screen now offers a shortcut to the default model settings.

### 简体中文

- Desktop 提供各平台原生安装包（macOS `.dmg`、Windows `-setup.exe`、Linux `.deb` / `.rpm`），Server 提供适合无图形环境的压缩包。两者都带 `kithd`、`kith` 和预编译的 Web 客户端。内测包没有发行者签名或 macOS 公证。预发布版不迁移旧数据，请换用新的 `KITH_HOME`。
- 修复已有会话一直用旧模型复核权限的问题。更改 Auto 权限分类器后，下一回合生效。选择「跟随当前会话模型」时，分类器也会随主模型切换。
- 修复 Command Code `/chat/completions` 模型关闭思考（含 Auto 权限分类器）报 HTTP 400 的问题：在 `ProviderPreset`（`COMMANDCODE`）通过 `chat_quirks` 将 `ReasoningEffort::None` 映射为 `"reasoning_effort": "off"`（OpenAI 保持 `"none"`），并在 `ModelOverride.compatibility` 支持 `reasoning_effort_none` 供自定义网关覆盖。
- 为 `reqwest` 启用 `system-proxy` 与 `socks`，模型 provider、MCP HTTP、`web_search` 和 `web_fetch` 默认跟随系统代理（连本机环回 `kithd` 除外）。修复 TUN Fake-IP 代理（`198.18.0.0/15`）下 `web_search` 与 `web_fetch` 被拦截的问题：`TavilyBackend` 直接请求固定搜索端点（保留禁重定向与 2 MiB 上限），`web_fetch` 放行公网域名解析出的 `198.18.0.0/15` 地址，同时继续拦截直接 IP 字面量及环回/私网/云元数据地址。
- 修复推理模型长思考时回合静默停止的问题：将未知模型的默认单步输出上限从 `8192` 提高到 `DEFAULT_MAX_TOKENS`（16,384），目录已知模型提高到 `DEFAULT_MAX_OUTPUT_CAP`（32,768，不超过模型自身 `max_output`，用户显式配置的 `max_output` 优先），在 `kithd` 日志记录 `MaxTokens` 截断，并在界面对 `MaxTokens`、`MaxSteps`、`BudgetExceeded` 停止原因显示明确提示。
- 改进 `todo` 清单更新与 Auto 权限分类器可见性：在 `todo` 工具描述和系统提示词里补充多步骤任务更新说明，恢复会话时从历史成功调用还原清单并忽略失败的 `todo(write)`；分类器在请求前先压缩历史工具调用的大字段（保留全部用户消息，仅在用户消息本身超过 64 KiB 时转人工），对必须开启思考的模型省略 `temperature`，在 `kithd` 日志记录每次分类器判定及回退人工的原因，并在被分类器放行或拦截的对话工具行显示轻量提示。
- 新增内置 `web_search` 工具（Tavily）。输入查询返回标题、URL 和摘要，输出上限 20,000 字符、超出落临时文件，结果 URL 按 `web_fetch` 的域名白名单和拒绝地址规则过滤；网络出站经权限引擎（动作 `net.search`，总是允许默认匹配 `*`）。可在「设置 → 通用 → 网络搜索」（`GET` / `PUT /v1/search/config`，写入 `api_keys.toml`）或环境变量设置 `TAVILY_API_KEY`，无 key 时工具不注册，key 不进日志和上下文。
- 桌面和 Web 端统一了下拉框、文字按钮、标签页、导航项、列表和卡片的圆角。发送、停止和圆形工具栏按钮保留原有形状。
- 文件树行高从 30px 调整为 26px，文件名字号与「变更」列表保持一致。
- 设置按偏好设置、工作区和系统分组，导航项新增图标，下拉框和分段控件统一为 28px 高。可在「内容预览」选择独立视图或并排视图，保存代码差异的合并或分栏布局和软换行偏好。主题和字号移到「外观」。

- 差异预览默认不换行。长行可横向滚动，也可点击右上角的「软换行」按钮折行显示。
- 差异预览中的「合并」和「分栏」改用图标按钮，悬停时显示名称。
- 修复桌面和 Web 端差异视图中 `+`、`-` 标记和行底色过淡的问题。
- 优化桌面和 Web 端右侧「变更」面板与 Git 差异预览：收紧每行高度（26 px），顶部增加新增 / 修改 / 删除统计栏与刷新按钮，列表按「已暂存」「未暂存」分组；点击变更文件改为打开真正的 Git 差异标签页（新增 `GET /v1/sessions/{id}/git-diff`），支持桌面与 Web 端的差异标记、已暂存/未暂存/未跟踪/已删除文件查看以及合并 / 分栏（Unified / Split）切换。
- 修复 Web 端中文字体粗细混杂和中文输入法问题：移除早期遗留的 41 KB 中文字体子集，让所有中文统一走浏览器原生系统 CJK 字体；在捕获阶段屏蔽输入法组字期间及 `keyCode === 229` 的 `keydown` 冒泡，解决拼音首字母残留和组字按键串味；在渲染时将隐藏 IME `<textarea>` 同步到当前聚焦输入框的光标坐标，使候选框跟随光标显示。
- 简化远程 `kithd` 启动：指定 `--allow-remote` 且未传 `--listen` 时默认监听 `0.0.0.0:9495`；未显式指定 `--tls-cert` / `--tls-key` 且未开启明文 HTTP 时，默认读取 `<KITH_HOME>/tls/cert.pem` 和 `key.pem`；非回环远程监听默认放行 IPv4 / IPv6 字面量的 `Host` 请求头，直接通过服务器 IP 访问不再需要 `--allowed-hosts`（域名仍须配置以防 DNS 重绑定）。`--allowed-hosts` 同时兼容误带协议头、端口或未加方括号的 IPv6，拒绝请求时会在错误信息里指明被拒的 `Host`。
- 预发布基线把客户端协议版本重置为 1。
- 新增本地打包入口：`just dist` 和 `just dist-<平台>` 不依赖 GitHub Actions，通过 `packaging/dist.sh` 构建 Web 资源、原生程序并生成 Desktop / Server 安装包到 `dist/`。打包后生成 `dist/SHA256SUMS` 和 `dist/VERIFY.md`，可用 `just verify-dist` 校验。Server 压缩包新增 `uninstall.sh` / `uninstall.ps1`，加 `--purge` / `-Purge` 可同时删除数据目录。`install.sh` 会把 `kith`、`kithd` 链接到 `~/.local/bin` 并在需要时更新 shell PATH；`install.ps1` 会把安装目录加入用户 PATH。
- `kith daemon` 改为 `kith service`：`kith service run` 前台启动 `kithd`；`kith service start` 写入并启动用户级后台服务，支持远程和 TLS 选项；`stop`、`restart`、`status`、`uninstall` 管理该服务。浏览器同源请求不再需要 `KITHD_CORS_ORIGINS`；源码运行执行过 `just web-build` 后会自动找到 `crates/kith-web/www`，不用传 `--web-dir`。
- 桌面端和浏览器可以经局域网明文 HTTP 连接 `kithd`。监听非回环地址并允许明文时须同时给出 `--allow-remote --allow-insecure-http`，启动时会输出警告，仍需设备令牌或口令。HTTPS 或 SSH 隧道仍然更安全。
- 现在可以直接新建无项目会话，也可以在 Coding 和 Office 中使用同一个项目。`kith run` 和 `kith chat` 新增 `--no-project`。无项目会话只在全局记忆开启时使用全局记忆。本次修改了数据库表结构，试用时请使用新的数据目录。
- 桌面和 Web 在会话标题前显示项目名和 Git 分支。「变更」入口和差异标签页改用带加减号的图标。右侧「变更」也列出通过命令行和其他应用修改的文件。沙箱内的 shell 支持切换分支、暂存和提交。
- 悬停在对话左侧的短线上可预览提问和回复，点击可跳转到对应提问。
- 模型工作时发送的消息默认在下一步引导当前回合，可在「设置 → 通用」改为排队或立即发送。输入框上方的待处理消息可编辑、撤回、切换类型或立即发送。
- 修复了运行中发消息和断线重连后用户消息重复显示的问题。
- 补上并排视图图标。新签发的设备令牌可一键复制，输入框提示简化为「设备名称」。权限提示改用小号辅助文字，去掉空行并增加上下留白。
- 侧栏工作区按钮和菜单分别用点阵字标显示 Kith Coding、用衬线斜体显示 Kith Office。菜单从按钮下方展开，避开 macOS 窗口控制按钮。
- 标准模式的正文和输入框净宽上限为 700px，标准和全宽模式左右各留 36px。对话区窄于 640px 时隐藏历史导航。运行状态、待处理数量和「回到最新」共用输入框上方的居中浮层。浮层上方增加留白，点击不会穿透到下方条目，已有文字时隐藏重复提示。
- 第三档权限模式改为 Beast（`beast`）。本会话跳过审批并关闭命令沙箱，项目覆盖不生效。显式拒绝规则和受保护路径写入检查仍生效。旧值 `never_ask` 不再支持。默认权限模式为自动（`auto`），沙箱网络默认允许。
- 「设置 → 权限」可新增、编辑、删除规则，并显示允许、询问或拒绝。新增的规则固定为全局，默认选拒绝，动作和匹配内容双列布局并支持添加多行，已打开的会话在下次权限判断时使用新规则。审批卡片直接平铺允许一次、总是允许（仅会话）、总是允许（本项目）和拒绝。
- 输入框的「+」按钮可添加图片（PNG、JPEG、GIF、WebP；每条消息最多 4 张，每张不超过 10 MB），也可以在聚焦的输入框中直接粘贴图片。发送前显示缩略图并可移除，发送后显示在对话中并传给支持图片的模型。模型不支持图片或能力未知时给出提示，不打开选择框也不添加粘贴的图片。
- 桌面窗口不在前台时，回合结束或需要审批会发送系统通知。回合通知显示会话标题和结束状态，审批通知附带请求摘要。「设置 → 通用」可关闭「完成通知」，默认开启。macOS 需要从应用包运行才能显示系统通知。
- 提问和审批卡片的操作按钮用纯文字显示快捷键，选项序号保留方框。
- 默认权限和沙箱设置自动保存，设置窗口保持打开。将鼠标移到默认权限旁的提示图标可查看三种模式的说明。当前会话的权限在输入框旁切换。
- 修复 macOS 手动选择深色或浅色后无法恢复跟随系统的问题。差异标记选项改为「颜色和+/-」。
- 修复首个会话创建失败后项目列表为空、设置无法保存的问题。此时可从欢迎页直接打开默认对话模型设置。

## [v0.1.0-alpha.6] - 2026-12-16

### English

- Download Desktop for the full app (`.dmg` on macOS, `-setup.exe` on Windows, `.deb` / `.rpm` on Linux) or Server for headless use. Both include `kithd`, `kith`, and the compiled Web client. These builds lack publisher signatures and macOS notarization. Pre-release data is not migrated; use a fresh `KITH_HOME` for this release.
- Changed the default `kithd` port from `7433` to `9495`. The default listen address, the CLI and desktop default URL, and the `KITH_URL` fallback all follow the new port; override with `--listen` or `KITH_URL` as before.
- Reworked permission modes into three choices — Request approval (`ask`), Auto (`auto`), and YOLO (`yolo`) — paired with the OS sandbox. Auto allows project edits and sandboxed shell commands without prompting, sends other R2 actions to the classifier, and still asks for high-risk actions; when the sandbox is off or unavailable it falls back to classifier review or asks. YOLO never prompts but still honors deny rules and protected-path writes, and keeps the sandbox when active. Removed the Plan only, Accept edits, and Don't ask modes; CLI `--mode` accepts `ask`, `auto`, and `yolo`; the classifier uses a 512-token limit with the cheapest supported thinking mode and falls back to human approval. The composer and Settings mode menus now describe each mode and warn when the sandbox is off.
- The conversation no longer forces itself back to the bottom while the agent streams when you scroll up; it keeps following only while you are at the bottom, and a "Jump to latest" button appears when you scroll away. Resolved permission requests fold into a compact summary after you act on them and can be expanded again with a click.
- Increased the gap between the conversation content and the composer to 48 px, standardized sidebar spacing (2 px between session rows, 4 px between a project header and its sessions, 16 px between project blocks), replaced sidebar running/approval text tags with spinner/alert icons, and turned the right panel tabs into icon buttons. Changes is now the first tab, Files is second, Artifacts stays last, and the Chinese interface keeps the name "Artifacts". The left and right sidebar toggles now use `panel-left` and `panel-right` icons, and the split-preview toggle uses a two-column icon instead. The permission mode trigger in the composer now uses the same borderless ghost style as the model and reasoning triggers. The file editor gutter now uses the same background as the editing area, and an open file shows its path relative to the project root above the editor. Replaced the Command Code and DeepSeek provider icons with their official brand marks. Added a Settings → General → Appearance option for diff change markers: color + +/-, color only, or +/- only.
- Added bundled editor syntax themes under Settings → General → Appearance: Kith (default), Ayu, Flexoki, Catppuccin (Latte and Mocha), and Gruvbox. Each follows light and dark mode and applies to file previews, diffs, and code blocks while keeping the Kith interface palette.
- Turned the sidebar work-mode switch into a dropdown beside the app icon, keeping each mode's icon and showing a waiting dot when the other workspace has a pending approval. The modes are named Kith Coding and Kith Office in both English and Chinese. The gap between the mode selector and New session is now 16 px, while the Projects section sits closer below New session.
- macOS release builds now compile on Xcode 27 for Apple Silicon and with the macOS 26 SDK for Intel, so the packaged app draws the same native window controls and traffic lights as the running macOS version. Local builds already used the newer SDK.
- Made the stop button a solid red danger button with a high-contrast icon, gave the composer the same horizontal padding and width as the conversation content, and set a 960×600 minimum size for the desktop window.
- The desktop app now remembers the last window position, size, and maximized or full-screen state in `<KITH_HOME>/desktop-window.json`. Restored bounds are clamped to the current display and minimum size; first launch stays centered at 1280×800.
- Simplified the composer focus state to one accent-coordinated border line and removed the extra outer focus halo so it matches the rest of the border system.
- Clicking outside the composer now clears its focus, and the composer placeholder is shown only while the input is focused.
- Left-aligned the option labels inside ask_user question buttons.
- Question and permission cards now support keyboard shortcuts. Question options and permission scopes accept digits 1–9; Esc cancels a question or returns from the always-allow scope step, and Enter confirms the rule. Permission prompts accept 1 / Y for allow once, 2 / A for always allow, and 3 / D for deny; shortcuts stay out of the way while typing in a card's text field. Option rows display keycaps above left-aligned labels, and card actions use the same capsule buttons as the rest of the app.
- Renamed the built-in `bash` tool to `shell` (and its permission action from `bash.exec` to `shell.exec`), and updated its tool description to state the platform interpreter (`sh -c` with POSIX syntax on Unix, `powershell.exe` on Windows).

### 简体中文

- Desktop 提供各平台原生安装包（macOS `.dmg`、Windows `-setup.exe`、Linux `.deb` / `.rpm`），Server 提供适合无图形环境的压缩包。两者都带 `kithd`、`kith` 和预编译的 Web 客户端。内测包没有发行者签名或 macOS 公证。预发布版不迁移旧数据，请换用新的 `KITH_HOME`。
- `kithd` 默认端口由 `7433` 改为 `9495`：默认监听地址、CLI 与桌面端默认地址以及 `KITH_URL` 回退值都改用新端口，仍可用 `--listen` 或 `KITH_URL` 覆盖。
- 权限模式简化为三种——请求批准（`ask`）、自动（`auto`）和 YOLO（`yolo`），并与 OS 沙箱联动。自动会直接放行项目内修改和沙箱内 shell 命令，其余 R2 操作交给分类器复核，高危操作仍会询问；沙箱关闭或不可用时退回分类器复核或询问。YOLO 从不弹窗，但仍遵守 deny 规则和受保护路径拒绝，沙箱生效时 shell 仍受沙箱约束。移除「仅规划」「自动接受编辑」「不询问」；CLI `--mode` 接受 `ask`、`auto`、`yolo`；分类器输出上限改为 512 token，按模型能力选择最省的思考档，无法判断时转人工审批。输入框和设置页的模式菜单会显示各模式说明，并在沙箱关闭时给出警告。
- 对话流不再在模型流式输出时强制把视图拉回底部：只有停在底部时才继续跟随，向上滚动后会出现「回到最新」按钮。对话中的权限请求处理后会折叠成一行结果摘要，点击可再次展开。
- 对话内容底部与输入框之间的留白增加到 48 px；侧栏纵向间距统一为三档（会话行之间 2 px、项目标题到会话 4 px、项目块之间 16 px）；侧栏运行中和等待审批的文字标签改为转圈/提示图标；右侧面板顶部标签改为图标按钮，变更移到第一个、文件移到第二个、Artifacts 保持在最后，中文界面下仍叫 Artifacts；左右边栏开关分别改用 `panel-left` 和 `panel-right` 图标，半屏预览开关改用双栏图标；输入框的权限模式触发器去掉常态胶囊背景，与模型、思考触发器统一；文件编辑器行号栏（gutter）底色改为与编辑区域一致，打开的文件在编辑器上方显示从项目根目录开始的相对路径。Command Code 与 DeepSeek 的服务商图标换成官方品牌 mark；「设置 → 通用 → 外观」新增代码变更标记选项：颜色 + +/-、仅颜色或仅 +/-。
- 「设置 → 通用 → 外观」新增编辑器语法主题：Kith（默认）、Ayu、Flexoki、Catppuccin（Latte 与 Mocha）和 Gruvbox。主题自动跟随明暗模式，用于文件预览、差异和代码块，界面仍保持 Kith 配色。
- 侧栏工作模式切换改为应用图标旁的下拉按钮，保留模式图标；另一个工作区有待审批会话时触发器显示圆点。中英文模式名统一为「Kith Coding」和「Kith Office」。工作模式选择器与「新建会话」的间距增加到 16 px，同时收紧「新建会话」下方项目分组的间距。
- macOS 发布包的 Apple 芯片构建改用 Xcode 27，Intel 构建改用 macOS 26 SDK，打包后的应用会使用与运行系统一致的原生窗口控件和红绿灯样式；本地构建此前已使用较新的 SDK。
- 停止按钮改为高对比度的实心红色危险按钮；输入框使用与对话内容相同的水平内边距和宽度；桌面窗口最小尺寸设为 960×600。
- 桌面端在 `<KITH_HOME>/desktop-window.json` 记住上次窗口位置、尺寸以及最大化/全屏状态；启动时把恢复的窗口夹到当前显示器可用区域并保持不小于 960×600，首次启动仍以 1280×800 居中。
- 输入框聚焦状态收敛为一条与强调色协调的描边，去掉外圈第二层光晕，和全应用的细边框语言统一。
- 点击输入框之外的区域会取消输入框焦点，placeholder 只在输入框聚焦时显示。
- ask_user 提问卡片的选项按钮文字改为左对齐。
- 提问卡片与权限确认卡片支持键盘操作：提问选项和权限作用域可用数字 1–9 选择，Esc 取消提问或从「总是允许」的作用域步骤返回，Enter 确认规则；权限确认支持 1 / Y 仅此一次、2 / A 总是允许、3 / D 拒绝，在卡片文本框内输入时不会触发快捷键。选项行显示按键徽标并保持文字左对齐，卡片操作按钮统一为全应用一致的胶囊样式。
- 内置命令执行工具名由 `bash` 改为 `shell`（对应权限动作由 `bash.exec` 改为 `shell.exec`），并在工具说明中写明当前平台的实际解释器（Unix 为 POSIX `sh -c`，Windows 为 `powershell.exe`）。

## [v0.1.0-alpha.5] - 2026-12-16

### English

- Download Desktop for the full app (`.dmg` on macOS, `-setup.exe` on Windows, `.deb` / `.rpm` on Linux) or Server for headless use. Both include `kithd`, `kith`, and the compiled Web client. These builds lack publisher signatures and macOS notarization. Pre-release data is not migrated; use a fresh `KITH_HOME` for this release.
- Replaced the modal model-picker dialog in Settings and the chat composer with an anchored dropdown (matching `PopupMenu` with provider brand icons up to 10 options, and a searchable popover above 10); replaced the composer reasoning dropdown with a stepped slider popover, upgraded the composer shadow and empty-state swallow greeting, refined the sidebar header with a fixed swallow mark and Add Project moved into the Projects section header, and removed the session title capsule outside full preview.
- Reworked Settings → Projects into a two-level list overview and tabbed per-project detail view (`General`, `Memory`, `Plugins`, `Skills`), converted short 2–3 option settings (language, color mode, preview layout, conversation width, server mode, sandbox network, project/plugin overrides) into capsule segmented toggles, unified the sidebar workspace switcher and session selection highlight to match the Settings full-pill style, standardized Settings card header and row height tiers (`46 / 54 / 64 px`), and compacted provider model rows to a single line with protocol badges and context/thinking icons.
- Replaced the default blue accent with four coordinated full-app palettes (Ink charcoal by default, plus Vermilion, Slate, and Sage) selectable under Settings → General → Appearance; each palette harmonizes canvas, sidebar, card, border, and primary control colors across light and dark modes.
- Reworked the chat composer into a two-tier rounded card (`20 px`) with a full-width model trigger, an interactive permission mode pill in the bottom toolbar, a circular send/stop button, and extra bottom spacing below the conversation stream.
- Refined the Settings modal hierarchy: descriptions now use `12 px` faint caption text, cards use `12 px` radius and tighter `14 px` row padding, and dropdown triggers, segmented toggles, and action buttons share a `30 px` capsule geometry.
- Settings → Models now separates an overview page (searchable default conversation and Auto classifier model pickers plus a provider status list) from each provider's detail page (masked credentials, custom provider creation/editing/deletion, `/models` discovery, model search and filtering, and an inline per-model editor for context/output limits, reasoning effort levels including `none`, and capability overrides). Token usage moved to its own Usage tab.

### 简体中文

- Desktop 提供各平台原生安装包（macOS `.dmg`、Windows `-setup.exe`、Linux `.deb` / `.rpm`），Server 提供适合无图形环境的压缩包。两者都带 `kithd`、`kith` 和预编译的 Web 客户端。内测包没有发行者签名或 macOS 公证。预发布版不迁移旧数据，请换用新的 `KITH_HOME`。
- 设置页与会话输入框的模型选择器改为贴合按钮展开的下拉浮层（`<= 10` 项复用带服务商图标的统一菜单，`> 10` 项展示可搜索浮层）；输入框思考强度改为分段滑杆浮层、优化多层柔光阴影与居中燕子欢迎语，侧栏顶部左侧常驻透明底燕子标识并重整「新建会话」与「添加项目」归属，非完整预览时去掉顶部会话胶囊。
- 「设置 → 项目」改为列表总览加横向分页详情（`通用` / `记忆` / `插件` / `Skills`），将语言、颜色模式、内容打开方式、对话宽度、服务器连接、沙箱网络以及项目/插件三态覆盖等短选项改为胶囊分段切换，主侧栏「编码 / 办公」切换与项目/会话选中态统一为与设置侧栏一致的全圆角胶囊，统一设置页卡片顶栏与行高规格（`46 / 54 / 64 px`），服务商详情页模型列表改为单行紧凑排布（协议徽章 + 上下文/思考图标）。
- 默认配色由亮蓝改为炭墨，并在「设置 → 通用 → 外观」提供炭墨、朱砂、靛青、青黛四套明暗协同主题配色，同时调整画布底色、侧边栏色调、卡片层次与主控件颜色。
- 主界面输入框改为双层大圆角卡片（20 px）：上方为宽敞输入区，底部工具栏内嵌可交互权限模式胶囊、`提供方 / 模型` 完整展示与圆形发送/停止按钮；对话区底部增加留白，与输入框拉开距离。
- 细化设置弹窗视觉层级：说明文字改为 12 px 浅色小字，卡片改用 12 px 圆角与更紧凑的 14 px 行距，下拉选择、分段切换与操作按钮统一为 30 px 胶囊造型。
- 「设置 → 模型」改为总览页加服务商详情页两级结构：总览页用可搜索选择器即时设置默认对话模型和 Auto 权限分类器，并一览各服务商状态；支持在界面中添加、编辑、删除自定义服务商和拉取模型列表；模型列表支持搜索、筛选与原地行内展开编辑上下文/输出上限、思考能力（默认 / 不支持 / 含 `none` 的自定义档位）及能力覆盖。用量统计移至独立的「用量」标签页。

## [v0.1.0-alpha.4] - 2026-12-15

### English

- Download Desktop for the full app (`.dmg` on macOS, `-setup.exe` on Windows, `.deb` / `.rpm` on Linux) or Server for headless use. Both include `kithd`, `kith`, and the compiled Web client. These builds lack publisher signatures and macOS notarization. Pre-release data is not migrated; use a fresh `KITH_HOME` for this release.
- Desktop prerelease builds now ship as native installers: macOS `.dmg`, Windows Inno Setup `.exe`, and Linux `.deb` and `.rpm` packages. Server stays an archive whose install scripts support in-place upgrades.
- Choose the flying or young swallow under Settings → General → Appearance. Both icons stay light in dark mode.
- Settings opens as a centered modal over the current window with rounded corners and visible scrollbars. Click the dimmed main window or press Esc to close it while the interface stays in place.
- The sidebar controls, session title, previews and side panel tabs share one top row with 8 px of breathing room above and below. Full previews share the session title bar; split previews give each pane its own header. Click the session title to return to chat without closing previews.
- Set interface and code sizes separately (14 px and 13 px by default). Open content in full view or beside the conversation, drag to resize, and click the session title to return to chat.
- Only previews use tabs. The side panel now opens directly to Files, Changes, Tasks, Terminal (placeholder) and Artifacts. Review pending memories in Settings.
- Switch between Coding and Office with the pill control above New session. Each workspace has its own projects, conversations and draft. Switching keeps running tasks active.
- Project names in the sidebar are lighter than session titles. A project's New session and More buttons appear when the row is hovered, and project settings lives in the More menu. The connection status at the bottom of the sidebar is left-aligned.
- The composer fits on one line and expands for multiline messages and narrow windows.

### 简体中文

- Desktop 提供各平台原生安装包（macOS `.dmg`、Windows `-setup.exe`、Linux `.deb` / `.rpm`），Server 提供适合无图形环境的压缩包。两者都带 `kithd`、`kith` 和预编译的 Web 客户端。内测包没有发行者签名或 macOS 公证。预发布版不迁移旧数据，请换用新的 `KITH_HOME`。
- Desktop 预发布包改为各平台原生安装包：macOS 提供 `.dmg`，Windows 提供 Inno Setup `.exe` 安装程序，Linux 提供 `.deb` 和 `.rpm`。Server 继续提供压缩包，安装脚本支持原地覆盖升级。
- 在「设置 → 通用 → 外观」中可以把默认的墨燕图标换成幼燕。两款图标在深色界面下也保持亮色。
- 设置改为当前主窗口居中的圆角弹窗，滚动时显示滚动条。点击遮罩后的主界面或按 Esc 即可关闭，底层界面保持在原位。
- 侧栏工具、会话名称、预览标签和右侧面板标签共用顶部一行，上下各留 8px 间距。完整预览与会话名称共用标签栏，半屏预览由左右分栏各自显示顶部栏。点击会话名称返回对话，已打开的标签仍可直接切换。
- 界面字号和代码字号可分别设置，默认 14 px 和 13 px。内容可完整打开或与对话并排显示，分隔线可拖动。点击会话标题返回对话。
- 只有预览内容使用标签页。右侧面板顶部直接显示文件、变更、任务、终端（占位）和成果。待确认的记忆移到设置。
- 侧栏「新建会话」上方用胶囊形控件切换「编码」和「办公」。两个工作区分别显示项目和会话，各自保留输入草稿。切换时，正在执行的任务继续运行。
- 侧栏项目名称比会话标题更浅；悬停项目行时才显示「新建会话」和「更多」按钮，项目设置收进「更多」菜单。侧栏底部的连接状态左对齐。
- 输入框默认单行显示，在窄窗口和输入多行内容时展开。

## [v0.1.0-alpha.3] - 2026-12-15

### English

- Download Desktop for the full app or Server for headless use. Both include `kithd`, `kith`, and the compiled Web client. These builds lack publisher signatures and macOS notarization. Pre-release data is not migrated; use a fresh `KITH_HOME` for this release.
- The desktop and web clients use a new light and dark theme built from the OpenCode Desktop palette, with Inter for interface and body text and JetBrains Mono for code, both bundled with the app.
- The composer has one toolbar: attach, provider / model, reasoning effort, and send or stop. The model button opens a searchable picker grouped by provider, effort opens a menu, and the Default effort label stays hidden until the composer is hovered. The input uses the 10 px composer surface without a shadow.
- The conversation uses a centered 744 px column with a full-width option. User messages sit in a right-aligned bubble, every tool call appears as a 28 px row in the transcript, edit and write calls show a file card with the inline diff, and thinking folds into the same kind of row. Approvals and questions render as layer-1 cards.
- The title bar is 48 px on macOS and 44 px elsewhere and keeps only the sidebar toggle, the session title, and the side panel toggle. Search and theme switching live in the command palette and Settings. The sidebar defaults to 240 px, puts session actions in the right-click menu, and ends with a connection dot and the server name instead of the fixed avatar. Clicking the server name on desktop switches between local and the saved remote server or opens connection settings.
- The right panel starts closed and has Files, Approvals, and Memory tabs only; tool calls live in the conversation. Open it from the title bar button, `Ctrl+Shift+B` / `Cmd+Shift+B`, or the command palette. Its header has a single border line and no shadow.
- Settings uses a left navigation rail and grouped cards: each row has a title, an optional description, and a control on the right. Options use switches and menus instead of rows of buttons. A new Conversation width setting switches the conversation and composer between the standard 744 px column and full width.

### 简体中文

- Desktop 包含桌面客户端，Server 适合无图形环境的机器。两者都带 `kithd`、`kith` 和预编译的 Web 客户端。内测包没有发行者签名或 macOS 公证。预发布版不迁移旧数据，请换用新的 `KITH_HOME`。
- 桌面端和 Web 端改用基于 OpenCode Desktop 调色板的新浅色、深色主题；界面和正文使用内置的 Inter，代码使用内置的 JetBrains Mono。
- 输入框底部只留一排操作：附件、提供方 / 模型、推理强度和发送或停止。模型按钮打开按服务商分组、可搜索的选择框，推理强度打开菜单；档位为「默认」时文字先隐藏，鼠标移到输入框上才显示。输入框改成 10 像素圆角，不再用阴影。
- 会话默认居中显示，列宽 744 像素，也可以切成全宽。用户消息在右侧气泡里，所有工具调用都回到会话流，显示为 28 像素高的行；edit 和 write 显示成带内嵌 diff 的文件卡片；思考过程折叠成同样的行。审批和提问用第 1 层底色的卡片。
- 标题栏在 macOS 上高 48 像素，其他平台 44 像素，只留侧栏开关、会话标题和右侧面板开关；搜索和主题切换移到命令面板与设置。侧栏默认 240 像素宽，会话操作放进右键菜单，底部改成连接状态点和服务器名，去掉了固定头像。桌面端点击服务器名可在本机和已保存的远程服务之间切换，或打开连接设置。
- 右侧面板默认关闭，只保留文件、审批、记忆三个标签；工具调用都在会话流里。用标题栏按钮、`Ctrl+Shift+B` / `Cmd+Shift+B` 或命令面板打开。面板头部只有一条分隔线，没有阴影。
- 设置改成左侧导航加右侧分组卡片：每行左侧是标题和说明，右侧是控件；选项使用开关或菜单，不再用一排按钮表示当前值。新增「对话宽度」设置，可在标准 744 像素列和全宽之间切换。

## [v0.1.0-alpha.2] - 2026-12-14

### English

- Download Desktop for the full app or Server for headless use. Both include `kithd`, `kith`, and the compiled Web client. Extract the archive and open `Kith.app` on macOS, run `kith-desktop` on Linux or Windows, or start `kithd` for Server. These builds lack publisher signatures and macOS notarization. Keep your previous data directory and use a fresh `KITH_HOME` for this release.

- Desktop can test, save and switch between local and remote servers. Browse projects and preview files and changes on the connected server.

- Sign in with ChatGPT for the `openai` provider using an OpenAI Responses API adapter (`kith auth login [--no-browser]` / `kith auth logout` and Settings > Models). Credentials are stored in `openai-oauth.json` (`0600`), refresh automatically, and do not fall back to `OPENAI_API_KEY` after sign-out until you explicitly switch back in Settings.
- Switch models in the composer and save thinking settings separately for each provider and model. Enable Command Code models in Settings and override capabilities when needed. Session model IDs and configuration now store provider and model separately. Existing pre-release databases need a fresh data directory.

- Settings is organized into General, Models, Permissions, Plugins, Memory, Projects, Remote devices, and About. The Projects tab has a project picker and holds every per-project setting: project memory and whether to use global memory, project memories, plugin overrides, a read-only list of skills, default work mode, and sandbox override. The separate project settings page and its sidebar button are gone.
- Interface language and color mode can follow the system, or be set to English, 简体中文, light, or dark.
- Memory has a global switch and a per-project switch, and a project can follow, use, or skip the global layer. The memory row on the plugin page uses the same switches. `kith memory on|off` changes the global switch; add `--project` to change the project that contains the current directory.
- The sidebar lists every project, collapsible, with its sessions. Add a project with the folder button (a folder picker on desktop, a typed path on the web). Each session row has a menu and a right-click menu to rename, archive, or delete it, and shows when it is running or waiting for approval; a collapsed project sums these up. Project rows open that project's settings.
- The main area has tabs per session: the conversation stays first, and diffs and file previews open beside it. Clicking a file in the file tree opens a preview; right-click to reference it in the input or open it in an external editor (desktop).
- Edit and write calls show a collapsible diff right in the conversation, with added and removed line counts, unified or split view, and a button to open it in a tab.
- Approvals and questions appear as cards in the conversation instead of dialogs. Requests queue and are answered one at a time, answered cards keep the choice made, and they are still there after a reconnect. When open cards are out of view, a chip above the input counts them and scrolls back on click.
- While a session runs, a status line above the input shows what it is doing and for how long. Choose how thinking is shown in Settings > General: expanded, folded when done (default), or a scrolling window.

### 简体中文

- Desktop 包含桌面客户端，Server 适合无图形环境的机器。两者都带 `kithd`、`kith` 和预编译的 Web 客户端。解压后，macOS 打开 `Kith.app`，Linux 和 Windows 运行 `kith-desktop`，Server 运行 `kithd`。内测包没有发行者签名或 macOS 公证。请保留旧数据目录，用新的 `KITH_HOME` 试用本版。

- 桌面端可以测试、保存和切换本机与远程服务。连接远程服务后，可浏览服务器上的项目目录、预览文件和查看改动。

- `openai` 服务商支持使用 ChatGPT 订阅登录并走 OpenAI Responses API（`kith auth login [--no-browser]` / `kith auth logout` 以及「设置 > 模型」）。令牌保存在 `openai-oauth.json`（0600）并自动续期；登出后不会静默回退到 `OPENAI_API_KEY`，需在设置页重新登录或显式切回 API key。
- 可以在输入框旁切换模型，按服务商和模型分别保存思考设置。在设置页勾选要启用的 Command Code 模型，必要时手动覆盖能力。会话和配置分开保存服务商与模型 ID，使用旧预发布数据库的用户需换用新数据目录。

- 设置分为通用、模型、权限、插件、记忆、项目、远程设备和关于。「项目」标签顶部可以选项目，下面是该项目的全部设置：项目记忆和是否使用全局记忆、项目记忆列表、插件覆盖、只读的 skills 列表、默认工作模式和沙箱覆盖。原来单独的项目设置页和侧栏按钮已去掉。
- 界面语言和颜色模式可以跟随系统，也可以指定 English、简体中文、浅色或深色。
- 记忆有全局开关和项目开关，项目还可以跟随、使用或不用全局记忆。插件页的记忆行读写同一组开关。`kith memory on|off` 改全局开关，加上 `--project` 则改当前目录所在的项目。
- 侧栏列出所有项目，可折叠，下面是各自的会话。用文件夹按钮添加项目（桌面弹文件夹选择框，Web 输入路径）。会话行有菜单和右键菜单，可重命名、归档或删除，并显示运行中或等待审批；项目折叠时汇总显示。项目行可打开该项目的设置。
- 主区域按会话分标签：对话固定在最前，diff 和文件预览在右边打开。在文件树里单击文件打开预览；右键可引用到输入框，或用外部编辑器打开（桌面）。
- edit 和 write 调用在对话里直接显示可折叠的 diff，带增删行数，可切合并或分栏，也能在标签页里打开。
- 审批和提问改成对话里的卡片，不再弹窗。多个请求排队，一次处理一个；处理完的卡片留下当时的选择，重连后仍在。卡片不在视野里时，输入框上方显示待处理数量，点击跳回。
- 会话运行时，输入框上方的状态行显示当前在做什么、用了多久。思考过程的显示方式在「设置 > 通用」里选：始终展开、完成后折叠（默认）或滚动窗口。
