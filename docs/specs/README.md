# Feature specifications

Each feature of moonlet has its own spec in this directory. Write the spec before implementing the feature, and update it whenever the implementation diverges, so it always describes shipped behaviour.

- File name: `<PRD-id>-<slug>.md` (for example `A4-new-workspace.md`). UI-only or new-scope features use an `X<n>-` prefix.
- Start each spec from [`_template.md`](_template.md).
- Status values: `draft`, `approved`, `implemented`.
- Spike results and stack decisions go to [`../adr/`](../adr/), not here.

## Index

| ID | Title | Priority | Phase | Status | Spec |
|----|-------|----------|-------|--------|------|
| S1 | Daemon-owned sessions | P0 | 1 | implemented | [S1-daemon-owned-sessions.md](S1-daemon-owned-sessions.md) |
| S2 | Reattach with screen and scrollback replay | P0 | 1 | implemented | [S2-reattach-replay.md](S2-reattach-replay.md) |
| A1 | Agent state per pane | P0 | 1 | implemented | [A1-agent-state.md](A1-agent-state.md) |
| A2 | One-click hook install | P0 | 1 | implemented | [A2-hook-install.md](A2-hook-install.md) |
| A6 | Local CLI and socket API | P1 | 3 | implemented (slice) | [A6-cli-and-socket-api.md](A6-cli-and-socket-api.md) |
| A4 | New workspace (agent task), superseded by X5 | P0 | 1 | superseded | [A4-new-workspace.md](A4-new-workspace.md) |
| S4 | Workspace restore after daemon restart | P1 | 3 | implemented (daemon) | [S4-restore-after-restart.md](S4-restore-after-restart.md) |
| D1 | Changes panel | P0 | 1 | implemented | [D1-changes-panel.md](D1-changes-panel.md) |
| D2 | Stage, unstage, revert, commit | P1 | 3 | implemented | [D2-stage-revert-commit.md](D2-stage-revert-commit.md) |
| F1 | File tree | P0 | 1 | implemented | [F1-file-tree.md](F1-file-tree.md) |
| X1 | Repo scripts and Run button | P1 | 3 | implemented | [X1-repo-scripts.md](X1-repo-scripts.md) |
| X2 | Create PR and Checks tab | P1 | 3 | implemented | [X2-pull-requests-and-checks.md](X2-pull-requests-and-checks.md) |
| T1 | Terminal emulation and rendering | P0 | 1 | implemented | [T1-terminal-emulation.md](T1-terminal-emulation.md) |
| T2 | Tabs, splits, keyboard-first workspaces | P0 | 1 | implemented | [T2-tabs-splits-workspaces.md](T2-tabs-splits-workspaces.md) |
| T3 | Shell integration (OSC 133 / OSC 7) | P1 | 3 | implemented | [T3-shell-integration.md](T3-shell-integration.md) |
| T4 | Command blocks | P1 | 3 | implemented | [T4-command-blocks.md](T4-command-blocks.md) |
| T5 | Command palette and scrollback search | P1 | 3 | implemented | [T5-palette-and-search.md](T5-palette-and-search.md) |
| A3 | Sidebar state and notifications | P0 | 1 | implemented | [A3-sidebar-and-notifications.md](A3-sidebar-and-notifications.md) |
| A5 | Approval inbox | P1 | 3 | implemented | [A5-approval-inbox.md](A5-approval-inbox.md) |
| D3 | Comment to agent | P1 | 3 | implemented | [D3-comment-to-agent.md](D3-comment-to-agent.md) |
| F2 | Code viewer with light editing, superseded by X26 | P1 | 3 | superseded | [F2-code-viewer.md](F2-code-viewer.md) |
| F3 | Open file from terminal output | P1 | 3 | implemented | [F3-open-from-terminal.md](F3-open-from-terminal.md) |
| M1 | Markdown preview (M1, M2) | P0 | 1 | implemented | [M1-markdown-preview.md](M1-markdown-preview.md) |
| S3 | Daemon upgrade without killing sessions | P1 | 3 | implemented | [S3-live-upgrade.md](S3-live-upgrade.md) |
| R1 | Remote hosts via system OpenSSH | P0 | 2 | implemented | [R1-ssh-hosts.md](R1-ssh-hosts.md) |
| R2 | Version-pinned, checksummed remote helper | P0 | 2 | implemented | [R2-remote-helper-install.md](R2-remote-helper-install.md) |
| R3 | Remote sessions survive disconnects | P0 | 2 | implemented | [R3-remote-sessions-reconnect.md](R3-remote-sessions-reconnect.md) |
| R4 | Local and remote hosts in one sidebar | P1 | 3 | implemented | [R4-unified-hosts-sidebar.md](R4-unified-hosts-sidebar.md) |
| S1b | Run the daemon under launchd | P0 | 2 | implemented | [S1b-launchd.md](S1b-launchd.md) |
| X3 | Signed, notarized app with auto-update | P1 | 3 | implemented (CI signing untried until the next tag) | [X3-distribution.md](X3-distribution.md) |
| X4 | Visual design (Superset look and feel) | P1 | 3 | implemented | [X4-visual-design.md](X4-visual-design.md) |
| X5 | Workspaces, projects and sessions (Conductor model) | P1 | 3 | implemented | [X5-workspaces-projects-sessions.md](X5-workspaces-projects-sessions.md) |
| T6 | Input editor with suggestions | P1 | 3 | implemented | [T6-input-editor.md](T6-input-editor.md) |
| T7 | Blocks shell model (one input, command blocks) | P1 | 3 | implemented | [T7-blocks-shell-model.md](T7-blocks-shell-model.md) |
| T8 | Block styling and input editor | P1 | 3 | implemented (fish bold command open) | [T8-block-styling.md](T8-block-styling.md) |
| T9 | Real command blocks (daemon-owned, on libghostty-vt) | P1 | 3 | draft | [T9-real-command-blocks.md](T9-real-command-blocks.md) |
| X6 | Structured agent view (Claude Code, Codex) | P1 | 3 | implemented (Codex untested live) | [X6-structured-agent-view.md](X6-structured-agent-view.md) |
| X7 | Permission mode picker (footer, new-session modal, Settings default) | P1 | 3 | implemented (UI unchecked in app) | [X7-agent-permission-mode.md](X7-agent-permission-mode.md) |
| X8 | Project settings (edit `.moonlet/config.toml` from the app) | P1 | 3 | implemented (dialog unchecked in app) | [X8-project-settings.md](X8-project-settings.md) |
| X9 | Open and copy links in agent messages | P1 | 3 | implemented (UI unchecked in app) | [X9-chat-links.md](X9-chat-links.md) |
| X10 | Sound when an agent finishes or needs you | P1 | 3 | implemented (sound not heard in app) | [X10-attention-sounds.md](X10-attention-sounds.md) |
| X11 | Stacked pull requests | P1 | 3 | implemented (UI unchecked in app) | [X11-pr-stacks.md](X11-pr-stacks.md) |
| X12 | End-to-end tests of the desktop app (WebdriverIO, embedded driver) | P1 | 3 | implemented (macOS) | [X12-e2e-tests.md](X12-e2e-tests.md) |
| X13 | Pull the base branch (sidebar chip when `main` is behind origin) | P1 | 3 | implemented | [X13-pull-base-branch.md](X13-pull-base-branch.md) |
| X14 | Collapsed tool calls and thinking rows in the agent view | P1 | 3 | implemented | [X14-collapsed-tool-calls.md](X14-collapsed-tool-calls.md) |
| X15 | GitHub owner avatar as the project icon | P1 | 3 | implemented (UI unchecked in app) | [X15-project-avatar.md](X15-project-avatar.md) |
| X16 | Response time and copy under the agent's final message | P1 | 3 | implemented | [X16-turn-footer.md](X16-turn-footer.md) |
| X19 | Run action modal with custom shortcuts | P1 | 3 | implemented | [X19-run-action.md](X19-run-action.md) |
| X20 | Plan approval card (Plan mode's `ExitPlanMode`) | P1 | 3 | implemented | [X20-plan-approval.md](X20-plan-approval.md) |
| X21 | Pixel loader in the sidebar row while a session archives | P1 | 3 | implemented (UI unchecked in app) | [X21-archive-loader.md](X21-archive-loader.md) |
| X22 | An agent opens a session in another project (`moonlet session new`) | P1 | 3 | implemented (skill untried with a live agent) | [X22-agent-opens-session.md](X22-agent-opens-session.md) |
| X23 | In-app confirm modal for every confirmation | P1 | 3 | implemented | [X23-confirm-modal.md](X23-confirm-modal.md) |
| X24 | Plan panel, and approving a plan into Auto | P1 | 3 | implemented (UI unchecked in app) | [X24-plan-panel.md](X24-plan-panel.md) |
| X25 | File explorer in the Files tab, changed files in the Changes tab | P1 | 3 | implemented (UI unchecked in app) | [X25-file-explorer.md](X25-file-explorer.md) |
| X26 | Files open as editor tabs, with VS Code syntax colours | P1 | 3 | implemented (UI unchecked in app) | [X26-file-tabs.md](X26-file-tabs.md) |
| X27 | Move from jaunt to moonlet without losing anything | P1 | 3 | implemented (untried against a real jaunt install) | [X27-moonlet-migration.md](X27-moonlet-migration.md) |
| X29 | Chat input `+` menu: attachments, commands, subagents and MCP servers | P1 | 3 | implemented (live sign-in unchecked in app) | [X29-chat-plus-menu-and-mcp.md](X29-chat-plus-menu-and-mcp.md) |
| X30 | Open project files from agent messages | P1 | 3 | implemented (click unchecked in app) | [X30-file-links-in-chat.md](X30-file-links-in-chat.md) |
| X31 | The agent reads a terminal tab, with the user's approval | P1 | 3 | implemented (remote hosts and a live agent untried) | [X31-agent-reads-terminal.md](X31-agent-reads-terminal.md) |
| X32 | Workspaces above sections (today's workspaces become sections) | P1 | 3 | implemented (switcher look unchecked in app) | [X32-workspaces-and-sections.md](X32-workspaces-and-sections.md) |
| X33 | A Claude Code profile per workspace (separate subscriptions) | P1 | 3 | implemented (real second sign-in unchecked) | [X33-workspace-claude-profiles.md](X33-workspace-claude-profiles.md) |
| X34 | Context window meter and cost line in the chat footer | P1 | 3 | implemented | [X34-context-window.md](X34-context-window.md) |
| X35 | Check for updates and install them in the app | P1 | 3 | implemented (no real update tried yet) | [X35-in-app-update.md](X35-in-app-update.md) |
| X36 | Tell the user about a new Claude Code and update it from the app | P2 | 3 | implemented (no real update tried yet) | [X36-claude-code-update.md](X36-claude-code-update.md) |
| X37 | ⌘+, ⌘− and ⌘0 change the window's font size | P2 | 3 | implemented (keys unchecked in app) | [X37-font-size-shortcuts.md](X37-font-size-shortcuts.md) |
| X38 | A new tab is an agent, and it can pick up earlier chats and plans | P1 | 3 | implemented (look unchecked in app) | [X38-new-agent-tab-context.md](X38-new-agent-tab-context.md) |
| X39 | Pair a phone and let it reach the daemon over Tailscale | P1 | 3 | implemented (the iPhone untried) | [X39-phone-pairing-and-link.md](X39-phone-pairing-and-link.md) |
| X40 | The moonlet phone app | P1 | 3 | implemented (iPhone build and push untried) | [X40-mobile-app.md](X40-mobile-app.md) |
| X41 | Worker link and project identity | P1 | 4 | implemented (untried between two real Macs) | [X41-worker-link-and-project-identity.md](X41-worker-link-and-project-identity.md) |
| X42 | Agents view: the subagents a chat launches | P1 | 3 | implemented (look unchecked in app) | [X42-subagents-view.md](X42-subagents-view.md) |
| X43 | Settings page (nav, app pages, workspace and project pages, shortcuts, search) | P1 | 3 | implemented (look unchecked in app) | [X43-settings-page.md](X43-settings-page.md) |
| X44 | Task trackers (Linear, Jira Cloud, ClickUp, GitHub Issues) | P1 | 3 | draft (GitHub, Linear, Jira Cloud and ClickUp implemented; Linear OAuth waits for a registered client ID; GitHub project boards to come) | [X44-task-trackers.md](X44-task-trackers.md) |
| X45 | Tasks mode (board and list of issues with their sessions) | P1 | 3 | draft (board, list, filters and out-of-sync fixes implemented for all four trackers; Current cycle view to come) | [X45-tasks-mode.md](X45-tasks-mode.md) |
| X46 | Tasks in sessions (links, start from a task, Keep in step) | P1 | 3 | draft (links, the link dialog, starting a session from a task and Keep in step implemented) | [X46-tasks-in-sessions.md](X46-tasks-in-sessions.md) |
| X47 | Quieter notifications: one done per turn with subagents, per-event banners, mute | P1 | 3 | implemented (unheard in app) | [X47-quieter-notifications.md](X47-quieter-notifications.md) |
| X49 | Queued messages, Send now and Ask aside | P1 | 3 | implemented (Claude's backgrounding Send now unseen) | [X49-queued-messages.md](X49-queued-messages.md) |
| X50 | Boards (a tracker's own columns, filter and sprint; replace X44's sources) | P1 | 3 | draft | [X50-boards.md](X50-boards.md) |
| X51 | Responsive chat input: two-line input, status line above it, footer tiers by width | P1 | 3 | implemented | [X51-responsive-chat-input.md](X51-responsive-chat-input.md) |
| X52 | New issue from a column (the `+` on a board column, every tracker) | P1 | 3 | implemented | [X52-new-issue-from-a-column.md](X52-new-issue-from-a-column.md) |
| X53 | Drag tasks between columns (a drop moves the issue in its tracker) | P1 | 3 | implemented | [X53-drag-tasks-between-columns.md](X53-drag-tasks-between-columns.md) |
| X54 | New session composer: a branch row, attachments and source picks | P1 | 3 | implemented (directory chips checked on a staged row) | [X54-new-session-composer.md](X54-new-session-composer.md) |
| X55 | Git settings (per host: branch prefix, start point, archiving, unpushed-work warning, dialog defaults, fetching) | P1 | 3 | implemented (remote hosts untried) | [X55-git-settings.md](X55-git-settings.md) |
| X56 | The daemon starts at login as moonlet's login item (SMAppService) | P1 | 3 | implemented (untried on a signed release) | [X56-login-item.md](X56-login-item.md) |
| X57 | Add a remote host over the tailnet (pair once, no SSH) | P1 | 3 | implemented (untried between two real Macs) | [X57-tailnet-hosts.md](X57-tailnet-hosts.md) |
| X58 | Install moonlet on a Linux host with one command (systemd service, release assets) | P1 | 3 | implemented (untried on a real release) | [X58-linux-install-script.md](X58-linux-install-script.md) |
| X59 | Add a project from GitHub (clone tab, your repositories, live progress) | P1 | 3 | implemented (remote hosts untried) | [X59-add-project-from-github.md](X59-add-project-from-github.md) |
| X60 | Keep in sync: a live copy of a remote session on this Mac | P1 | 4 | implemented (untried between two real Macs) | [X60-keep-in-sync.md](X60-keep-in-sync.md) |
| X61 | Remote hosts take heavy commands (a switch per tailnet host; the host pairs with the central host itself) | P1 | 4 | implemented (untried between real machines) | [X61-remote-hosts-for-heavy-commands.md](X61-remote-hosts-for-heavy-commands.md) |
| X62 | Routed commands: heavy commands run on a free worker | P1 | 4 | implemented (untried between real machines) | [X62-routed-commands.md](X62-routed-commands.md) |
| X63 | Cloud workers: machines made for heavy commands and removed when idle | P1 | 4 | implemented (untried with a real provider; provisional API captures) | [X63-cloud-workers.md](X63-cloud-workers.md) |
| X64 | Design systems from a project's code (design-sync's layout in static HTML: README, styles.css, tokens, foundations, cards, layouts; render check and grading; hash-anchored sync) | P1 | 4 | draft | [X64-design-systems.md](X64-design-systems.md) |
| X65 | Design mode: workspace and session designs beside a live canvas, comments to the chat, a visual editor, snapshots, Build it, design → spec → PR | P1 | 4 | draft | [X65-design-mode.md](X65-design-mode.md) |
| X66 | Task comments (read and post a tracker issue's comments in the Task detail and Task tab) | P1 | 3 | implemented (Linear and ClickUp untried on a real account) | [X66-task-comments.md](X66-task-comments.md) |
| X67 | Google Cloud workers: a Compute Engine adapter for cloud machines | P1 | 4 | implemented (untried with a real Google Cloud project; provisional API captures) | [X67-google-cloud-workers.md](X67-google-cloud-workers.md) |
| X68 | One account: the same workspaces and sections on every host (ADR 0014, slice 1) | P1 | 4 | draft | [X68-account-state.md](X68-account-state.md) |
| X69 | Update a tailnet host from the app (the host fetches this Mac's release, checks its signature and upgrades live) | P1 | 4 | implemented (untried between real machines and on a real release) | [X69-update-hosts-from-the-app.md](X69-update-hosts-from-the-app.md) |
| X70 | Get a project this host does not have: clone it from its origin on any forge, or locate a copy | P1 | 4 | implemented (a real private repository and a remote host untried) | [X70-get-a-missing-project.md](X70-get-a-missing-project.md) |
| X71 | Design systems and workspace designs on every member: an owner, read-only copies kept up to date over the link, Move here (ADR 0014, slice 7) | P1 | 4 | implemented (untried between two real Macs) | [X71-designs-on-every-member.md](X71-designs-on-every-member.md) |
| X72 | Every session has a copy on the central host, checkpointed after each tool call, and the phone reaches every session through it (ADR 0014 slice 3, ADR 0015) | P1 | 4 | implemented (untried between two real Macs and a phone) | [X72-session-copies-on-the-central-host.md](X72-session-copies-on-the-central-host.md) |
| X73 | Sessions follow you: the central host continues them when the owner sleeps, typing on another Mac brings them back, Move to… pins (ADR 0014 slice 4, ADR 0015) | P1 | 4 | implemented (untried on real Macs) | [X73-sessions-follow-you.md](X73-sessions-follow-you.md) |
| X74 | Files copied between members although git ignores them, `.env` by default (ADR 0015) | P1 | 4 | implemented | [X74-files-copied-between-members.md](X74-files-copied-between-members.md) |
| X75 | Sign-ins open where you are: a browser opener, localhost callbacks forwarded, sign in on every member (ADR 0015) | P1 | 4 | implemented | [X75-sign-ins-open-where-you-are.md](X75-sign-ins-open-where-you-are.md) |
| X76 | Tasks on the phone: boards shared through the daemon, moves, creates, comments and links relayed to the Mac | P1 | 3 | implemented (phone screens untried on a device) | [X76-tasks-on-the-phone.md](X76-tasks-on-the-phone.md) |
| X77 | A changed file's diff opens in a tab of the main window, with a Markdown preview | P1 | 3 | implemented | [X77-diff-tabs.md](X77-diff-tabs.md) |
| X78 | The app stays quiet while nothing changes | P1 | 3 | implemented | [X78-idle-app-cpu.md](X78-idle-app-cpu.md) |
| X79 | A session's processes end with it | P1 | 3 | implemented | [X79-session-processes-end-with-session.md](X79-session-processes-end-with-session.md) |
| X80 | Hidden terminals let go of their memory | P1 | 3 | implemented | [X80-hidden-terminals-let-go.md](X80-hidden-terminals-let-go.md) |
| X81 | Transcripts and job output stay bounded | P1 | 3 | implemented | [X81-bounded-transcripts.md](X81-bounded-transcripts.md) |
| X82 | Nothing moves where nobody looks: hidden tabs pause their animations, a compositor-only shimmer, reduced motion | P1 | 3 | implemented | [X82-nothing-moves-where-nobody-looks.md](X82-nothing-moves-where-nobody-looks.md) |
| X83 | A session's processes, listed and stopped | P1 | 3 | implemented | [X83-session-processes-listed-and-stopped.md](X83-session-processes-listed-and-stopped.md) |
| X84 | Idle agents rest: a chat agent idle for a day is stopped, and the next message resumes it | P1 | 3 | implemented | [X84-idle-agents-rest.md](X84-idle-agents-rest.md) |
| X85 | The moonlet website: a homepage and docs in `apps/homepage` (Next.js), hosted on Vercel | P1 | 4 | implemented (the Vercel project not yet connected) | [X85-homepage.md](X85-homepage.md) |
| X86 | Archived sessions stay on their task: a read-only page with their chats, and Restore brings back their tabs and chats, agents resuming as after a restart | P1 | 3 | implemented | [X86-archived-sessions-on-tasks.md](X86-archived-sessions-on-tasks.md) |
| X87 | Copy a code block in agent messages: a copy icon on every fenced or indented code block in chat Markdown | P1 | 3 | implemented | [X87-copy-code-blocks.md](X87-copy-code-blocks.md) |
| X88 | The central host's own app lists the sessions other members run, opens them as the phone does, and shows them read only while their member is away | P1 | 4 | implemented (untried between two real Macs) | [X88-copies-in-the-central-hosts-app.md](X88-copies-in-the-central-hosts-app.md) |
| X89 | Every host runs heavy commands for every other host: mesh routing through the central host, worker settings and approval in the account state | P1 | 4 | implemented (untried between real machines) | [X89-every-host-runs-heavy-commands.md](X89-every-host-runs-heavy-commands.md) |
| X90 | Heavy commands in practice: the main checkout's list, background calls routed, a full output file | P1 | 4 | implemented (untried in a real session) | [X90-heavy-commands-in-practice.md](X90-heavy-commands-in-practice.md) |
| X91 | One Keychain prompt per start: every tracker token in one Keychain item, read once and kept in memory | P1 | 3 | implemented | [X91-one-keychain-prompt.md](X91-one-keychain-prompt.md) |
| X92 | The user's own messages show as Markdown: code blocks, inline code and line breaks in the bubble, on the desktop and the phone | P2 | 3 | implemented | [X92-formatted-user-messages.md](X92-formatted-user-messages.md) |
| X93 | Search the board: Find a task in the board header lists matches on the board (found and scrolled to) and off it (other boards, each tracker's search; a preview) | P1 | 3 | implemented | [X93-search-the-board.md](X93-search-the-board.md) |
| X94 | Column bars and panes: a 44 px header row and a 36 px tab row in every column, content in rounded panes with no lines, the session's task or name in its header, session tabs that shrink and scroll with an All tabs list, right panel views in More | P1 | 4 | implemented | [X94-column-bars.md](X94-column-bars.md) |
| X95 | One design library for the account: every workspace sees every design system, and a workspace design can be shared with every workspace | P1 | 4 | implemented (untried between two real Macs) | [X95-design-library.md](X95-design-library.md) |
| X96 | Open a file by name and line: Open file… (⌘P) lists the session's files matching a name, and opens one at `:line` or with `:start-end` selected | P1 | 4 | implemented | [X96-open-file-by-name.md](X96-open-file-by-name.md) |
| X97 | Restart the daemon from Settings › General: a handoff that keeps terminals, and a force restart that kills a stuck daemon (`moonletd restart [--force]`) | P1 | 3 | implemented | [X97-restart-the-daemon.md](X97-restart-the-daemon.md) |
| X98 | File actions in the Files tab: New file, New folder, Rename, Duplicate, Delete (to the Trash on a Mac), Open terminal here, and drag a row onto a folder to move it | P1 | 4 | implemented | [X98-file-actions.md](X98-file-actions.md) |
| X99 | Play a design full screen: the page over the whole window, at its real size (Fill) or the viewport fitted (Fit), ←/→ through the pages, and Download as one standalone HTML file | P1 | 4 | implemented | [X99-full-screen-play.md](X99-full-screen-play.md) |
| X100 | Filters and display options behind icons: a Filter menu (State, Assignee, Priority, Type, Labels, Sessions, Pull request, Cycle) with applied filters as chips under the board header, and a Display options popover | P1 | 3 | implemented | [X100-tasks-filtering.md](X100-tasks-filtering.md) |
| X101 | Session designs outside the project: a project setting keeps the designs made in its sessions in ~/.moonlet/design instead of the worktree, and they become workspace designs when the session is archived | P1 | 4 | draft | [X101-session-designs-outside-the-project.md](X101-session-designs-outside-the-project.md) |
| X102 | Fewer background git processes: a git status runs 2 git processes instead of 6–7, sessions nobody works in are checked every 5 minutes, and a host's background passes never overlap | P1 | 4 | implemented | [X102-fewer-background-git-processes.md](X102-fewer-background-git-processes.md) |
| X103 | Claude in Chrome: a switch in Settings › Agents starts every Claude on the host with `--chrome` | P1 | 3 | implemented | [X103-claude-in-chrome.md](X103-claude-in-chrome.md) |
| X104 | Move a session design to the workspace: right-click its row in the Design sidebar and pick Move to workspace; it becomes a workspace design and leaves the session | P1 | 4 | draft | [X104-move-a-session-design-to-the-workspace.md](X104-move-a-session-design-to-the-workspace.md) |
| X105 | Models from Claude Code: the model menus list the models the host's Claude Code offers, the newest at the top and the rest under More models, and Effort follows the chosen model | P1 | 3 | implemented | [X105-models-from-claude-code.md](X105-models-from-claude-code.md) |
| X106 | Select several sessions: ⌘-click and ⇧-click rows in the sidebar, then Archive, Move to workspace or Mark as read all of them from a bar or the right-click menu | P1 | 4 | draft | [X106-select-several-sessions.md](X106-select-several-sessions.md) |
| X107 | Failing tests keep their daemon logs: a failing daemon test prints and keeps every daemon's log, tagged and in time order, and CI uploads them; a passing test leaves nothing | P1 | 4 | implemented | [X107-failing-tests-keep-their-daemon-logs.md](X107-failing-tests-keep-their-daemon-logs.md) |
| X108 | Saved PR states and stacks: the daemon keeps each session's PR and each stack in a file, so a reopened app shows them at once, a merged PR is never asked about again, and a stack is fetched at most once a minute | P1 | 4 | draft | [X108-saved-pr-states.md](X108-saved-pr-states.md) |
| X109 | Claude Code on remote hosts: Settings › Updates shows the Claude Code each connected remote host runs, and Update runs `claude update` there and follows it, so a Mac mini is updated from the MacBook | P2 | 4 | implemented | [X109-claude-code-on-remote-hosts.md](X109-claude-code-on-remote-hosts.md) |
| X110 | Sharp zoom: a design's page or a card zoomed past 100% draws itself at the zoom, so it stays sharp, and keeps the layout of its viewport | P1 | 4 | implemented | [X110-sharp-zoom.md](X110-sharp-zoom.md) |
| X111 | Slash commands in the new-session composer: typing `/` in the prompt, or `+` › Slash commands, offers Claude's commands and the project's own, read from its folder | P1 | 3 | implemented | [X111-slash-commands-in-new-session.md](X111-slash-commands-in-new-session.md) |
| X112 | Session menu actions: a session's right-click menu offers Open PR, Open in, Mark as unread, Rename and Move to workspace, plus Pin to top, Move under and Fork | P1 | 4 | implemented | [X112-session-menu-actions.md](X112-session-menu-actions.md) |
| X113 | Start at system start: with an administrator's password, a launch daemon runs the user's moonletd as the user after a restart, before login; Claude chats wait for login, when the login item takes the terminals over | P2 | 3 | implemented | [X113-start-at-system-start.md](X113-start-at-system-start.md) |
| X114 | Artifacts: plans and designs listed under Artifacts in the sidebar, searchable by name and plan text; any session refers to one live and read only, a new session starts from one, and they copy or move between workspaces | P1 | 4 | draft | [X114-artifacts.md](X114-artifacts.md) |
| X115 | Claude usage limits in the sidebar footer: the current session's percentage of the workspace's Claude account at the right end of the footer, and a card with every limit and when it resets, from Claude Code's `get_usage` | P2 | 4 | implemented | [X115-claude-usage-limits.md](X115-claude-usage-limits.md) |
| X116 | Archive a session when its PR merges: a Git setting lets the daemon archive a session once its PR merges (or closes), never with work only on this machine, and while the app is closed | P1 | 3 | implemented | [X116-archive-when-pr-merges.md](X116-archive-when-pr-merges.md) |
| X117 | Auto-fix pull requests: failed checks and reviews from people with a role in the repository are sent to the session's Claude chat, which fixes, pushes and answers; stops after 3 tries | P1 | 3 | implemented | [X117-auto-fix-pull-requests.md](X117-auto-fix-pull-requests.md) |
| X118 | Phone Sessions look and act like the desktop sidebar: section bars, project rows with the GitHub avatar, the desktop's one-line session rows and row styles, the section's view, and a long-press session menu, folds, the section's view menu and New session from a project | P2 | 4 | implemented | [X118-phone-sessions-like-desktop.md](X118-phone-sessions-like-desktop.md) |
| X119 | Pinned and needs-input marks on session rows: a session pinned to the top starts its row with a pin, and needs input shows as an icon, on the desktop and the phone | P2 | 4 | implemented | [X119-pinned-and-needs-input-marks.md](X119-pinned-and-needs-input-marks.md) |
| X120 | Restart a tailnet host's daemon from Settings › Machines › Hosts: its sessions are handed to a fresh process of the same binary and keep running | P2 | 4 | implemented | [X120-restart-a-tailnet-host.md](X120-restart-a-tailnet-host.md) |
| X121 | The design canvas as a picture: scrolling anywhere moves it, pinch and ⌘ + scroll zoom toward the pointer, Space + drag pans, a double-click fits or shows 100%, the frame's bottom edge sets its height; the page is live only in Play, where a pinch switches Fill and Fit | P2 | 4 | implemented | [X121-canvas-gestures.md](X121-canvas-gestures.md) |
| X122 | New-session defaults across the account: the default model, effort and permission mode of a new Claude session are set in Settings › Agents, kept in the account, and the same in every Mac's New session and on the phone | P1 | 4 | implemented | [X122-session-defaults-across-the-account.md](X122-session-defaults-across-the-account.md) |
| X123 | Try the phone app without a Mac: Try the demo on the pairing screen runs the whole app against a demo Mac built into the app, with sample sessions, chats, changes, a PR, a board and jobs; Leave puts the phone's own settings back | P0 | 4 | implemented | [X123-phone-demo-mode.md](X123-phone-demo-mode.md) |
| X125 | Privacy policy, terms of use and support page at moonlet.sh/privacy, /terms and /support, from an audit of what the apps send; linked from the site footer, Settings › General › About and the phone's Hosts; App Store privacy and export answers | P1 | 4 | implemented | [X125-privacy-policy-and-terms.md](X125-privacy-policy-and-terms.md) |
| X126 | iPad layout for the phone app: from 700 px a desktop-like sidebar (workspace, New session, Inbox, Tasks, Hosts, sessions) beside the main area, from 1,180 px a session's chat with its other tabs in a right panel, the board's columns side by side, sheets as centred panels, ⌘ shortcuts and Esc; iPhone portrait only | P0 | 4 | implemented | [X126-ipad-layout.md](X126-ipad-layout.md) |
| X128 | Session designs on every member: each session design is an X71 item owned by its session's owner, read-only copies elsewhere, the copy becomes the session's own design when the session moves; adoption only of ended sessions | P1 | 4 | implemented (untried between two real Macs) | [X128-session-designs-on-every-member.md](X128-session-designs-on-every-member.md) |
| X129 | Plans an agent saves are artifacts: `moonlet artifact save` keeps a plan the agent wrote as a plan artifact of its session, and the moonlet skill tells agents to save every plan that way, in Plan mode too, not in `/tmp` | P1 | 4 | implemented | [X129-agent-saved-plans.md](X129-agent-saved-plans.md) |
| X130 | Session labels: a session carries labels, each a name and one of five colours, kept in its account record; the row shows the first as a chip and the others as dots; the session menu's Labels ticks, makes and edits them | P1 | 4 | implemented | [X130-session-labels.md](X130-session-labels.md) |
| X131 | Teammates work together: a teammate asks another with `moonlet team ask` and gets the answer in its chat, each reports to the user or a teammate, the Work tab lists its sessions and asks, and the user takes a session over | P1 | 4 | implemented | [X131-teammates-work-together.md](X131-teammates-work-together.md) |
| X132 | Teammate routines and limits: a routine runs as a message in the teammate's chat at a time of day, when a task lands in a column or a session's pull request is ready; limits on sessions at once and spend a day; task changes that ask the user first | P1 | 4 | implemented | [X132-teammate-routines-and-limits.md](X132-teammate-routines-and-limits.md) |
| X133 | Teammate memory: `MEMORY.md`, the team's `TEAM.md`, a log a day and topic notes; every chat starts with them, the night updates the notes from the log, and the Memory tab shows, edits, searches and undoes | P1 | 4 | implemented | [X133-teammate-memory.md](X133-teammate-memory.md) |
| X134 | Team on the phone: the Team section, a teammate's Chat, Work, Routines and Memory, asks answered from the chat and the Inbox, hiring; on the Mac the team overview and teammate marks on task cards | P1 | 4 | implemented | [X134-team-on-the-phone-and-overview.md](X134-team-on-the-phone-and-overview.md) |
| X135 | What teammates did: the daemon logs the sessions a teammate starts, its asks and answers, routines and task changes; the team overview shows each teammate's last line and the day's lines | P1 | 4 | implemented | [X135-what-teammates-did.md](X135-what-teammates-did.md) |
| X136 | Team on the phone, the rest: editing and searching a teammate's memory, picking a new teammate's projects, letting a teammate go and taking a session over | P1 | 4 | implemented | [X136-team-on-the-phone-the-rest.md](X136-team-on-the-phone-the-rest.md) |
| X137 | A teammate approves what its sessions ask: set per teammate on the Mac, a session's permission request goes to the teammate's chat, which allows or refuses it with `moonlet team allow` and `deny` | P1 | 4 | implemented | [X137-teammate-approves-its-sessions.md](X137-teammate-approves-its-sessions.md) |
| X138 | A teammate's queue: a session asked for at the sessions limit waits and starts when one finishes; the Work tab lists what waits, with Cancel | P1 | 4 | implemented | [X138-teammate-queue.md](X138-teammate-queue.md) |
| X139 | A Linear board's project: step 2 of a Linear team board picks All projects or one of the team's projects; the board shows only that project's issues and a column's + makes issues in it | P1 | 4 | implemented | [X139-linear-board-project.md](X139-linear-board-project.md) |
| X140 | A session keeps the pull requests it opened: a list linked from the agent's `gh pr create`/`gh stack submit`, the branch lookup or by hand, so a follow-up PR after a merge shows on the row and in the PR button's dropdown | P1 | 4 | implemented | [X140-session-pr-links.md](X140-session-pr-links.md) |
| X141 | Agents change and hire teammates: `moonlet team set/show/hire` from a session's agent or a teammate allowed to change profiles; widening changes and hires wait for Allow in the app | P1 | 4 | implemented | [X141-agents-change-and-hire-teammates.md](X141-agents-change-and-hire-teammates.md) |
| X142 | The team's wiki: a folder of pages every teammate of a workspace reads and writes without asking, with one check for what is a page | P1 | 4 | implemented | [X142-team-wiki.md](X142-team-wiki.md) |
| X143 | Reconnect and disconnect a session's MCP servers: Reconnect all, Disconnect/Connect per server, connectors reconnect after a sign-in, every Codex page listed | P1 | 4 | implemented | [X143-reconnect-and-disconnect-mcp-servers.md](X143-reconnect-and-disconnect-mcp-servers.md) |
| X144 | Picking the host for heavy commands: an overloaded session host gives way to a less loaded one; `MOONLET_HOST=<name>` in a line, a session's host and **Run on** choose one | P1 | 4 | draft | [X144-pick-the-host-for-heavy-commands.md](X144-pick-the-host-for-heavy-commands.md) |
| X145 | Feature channels: a workspace-level conversation about one feature between the user and some teammates, with typed posts, wakes only for whom a post names or the user last talked with, a runaway pause, and a summary saved to the wiki on close | P1 | 4 | draft | [X145-feature-channels.md](X145-feature-channels.md) |
| X146 | Channels on the Mac: sidebar section, feed with a composer that says whom a message wakes, pinned panel, create, invite, close and the archived list | P1 | 4 | draft | [X146-channels-on-the-mac.md](X146-channels-on-the-mac.md) |
| X147 | Channels on the phone: the Mac's abilities as iOS list and push, with channel cards and the digest in the Inbox | P1 | 4 | draft | [X147-channels-on-the-phone.md](X147-channels-on-the-phone.md) |
| X148 | Agents define routines: `moonlet team routine ls/add/set/rm` from a session's agent, or a teammate for its own; one routine at a time, and the moonlet skill says when and how | P1 | 4 | implemented | [X148-agents-define-routines.md](X148-agents-define-routines.md) |
| X149 | Where a routine runs: each routine of a synced team picks its host, another host stands in when that one is away, and a run happens twice only when two hosts are up and cut off from each other | P1 | 4 | draft | [X149-where-a-routine-runs.md](X149-where-a-routine-runs.md) |
| X150 | A teammate's session in a channel: its work live inside its reply in the thread and folded under its post, the whole chat read only in the panel, transcripts kept after the channel closes, and a message to one at work that waits, interrupts or is asked aside | P1 | 4 | draft | [X150-a-teammates-session-in-a-channel.md](X150-a-teammates-session-in-a-channel.md) |
