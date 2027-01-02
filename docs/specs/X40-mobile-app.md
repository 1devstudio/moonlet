# X40 — The moonlet phone app

- **Status:** implemented (macOS build checked against a scratch daemon; the iPhone build, push notifications and pairing links opened from elsewhere not yet)
- **Priority / phase:** P1 · phase 3
- **PRD refs:** goal 2 (agent-first), A3 (attention), A5 (approval inbox), D1–D3 (changes, review, comments to the agent), X2 (PR and checks)
- **Related:** [X39](X39-phone-pairing-and-link.md) (pairing and the phone link), [X20](X20-plan-approval.md) / [X24](X24-plan-panel.md) (plans), [X31](X31-agent-reads-terminal.md) (terminal reads), [X32](X32-workspaces-and-sections.md) (workspaces), [T9](T9-real-command-blocks.md) (command blocks), [D3](D3-comment-to-agent.md) (comments to the agent)
- **Related ADRs:** [0008](../adr/0008-phone-link-over-tailscale.md)

## Summary

An iPhone app for following agents away from the desk. It pairs with the user's Mac (X39) and shows what needs the user across every session: tool permissions, plans, and terminal reads, each answerable in place. It lists the sessions of the current workspace, starts new ones, and opens any session with four tabs: Chat, Terminal, Changes (with a diff view and line comments to the agent) and PR (with checks). The app is a Tauri 2 app in `apps/mobile` that reuses the desktop's look and logic (ADR 0008). The design is the "Moonlet Mobile" board: Inbox, Sessions, New session, Hosts, Session · Chat, Plan approval sheet, Session · Terminal, Session · Changes, Diff review, Session · PR.

## User journey

1. The user pairs the phone with the Mac (X39). The app opens on the Inbox.
2. The Inbox says "3 need you · 2 working · 2 hosts online". The first card asks "Allow Bash?" for `pnpm test --filter search` in "Add search to the product list". The user taps **Allow**, confirms with Face ID, and the card leaves.
3. The next card says "Claude has a plan: Idempotent refund webhooks". The user taps **Review plan**, reads it in a sheet, and taps **Approve, auto mode**.
4. In Sessions, under the **Review** filter, the user taps "Fix checkout button on mobile", which opens on its Chat, and taps the Changes tab, which lists 4 files. The user opens a file, long-presses line 15, writes "SKU match should be prefix and case-insensitive", and taps **Send to Claude**. The session's chat shows the comment as the user's message.
5. In the Sessions tab the user taps **New**, types a task, picks the project, and taps **Start session**. The new session's chat opens.
6. The PR tab of a session shows `#147 open · Review required` and "1 failing". The user taps **Ask Claude to fix ci / test**.

## Behaviour and acceptance criteria

### Shell and navigation

- [x] Before any Mac is paired, the app shows a pairing screen: **Scan QR code** (camera, on the phone only), a box to paste the link with **Pair**, and the line "On the Mac: Settings › Phones › Pair a phone". A link that is not a version 1 pairing link says so; a failed pairing shows the Mac's message. (`lib/pairLink.test.ts`: name, several addresses, version, bad links; `src-tauri/tests/macs.rs`: pairing, a dead first address, a wrong code)
- [ ] A `moonlet://pair` link opened from elsewhere starts pairing too. (Not yet: needs the deep-link plugin and an iOS build.)
- [x] After pairing, a bottom tab bar has **Inbox**, **Sessions**, **New**, **Tasks** (X76) and **Hosts**, in that order: New sits in the middle as a round accent button with a plus and no label, rising a little above the bar, lighter while the New tab is shown (workspace design "Phone tab bar with New", `raised.html` m44, m75). Not chosen: `index.html` (a rounded accent button inside the bar), `plain.html` (only the order changes), `pill.html` (a tinted "+ New" pill). (`lib/app.test.ts` "puts New in the middle of the five tabs") The Inbox tab carries a badge with the number of items that need the user; Tasks carries the number of cards out of sync on the board it shows. (`lib/inbox.test.ts` lists every ask across hosts, newest first; `lib/board.test.ts` counts the board's out-of-sync cards for the Tasks badge)
- [x] The app keeps one connection per paired Mac and one per SSH host the Mac lists in `mobile.hosts`, routed through it (X39). It tries the Mac's addresses in order. A lost connection retries with the desktop's backoff (0.3 s doubling to 5 s), and at once when the app comes back to the foreground. Paired Macs are kept in the app's data folder (`macs.json`, mode 0600, names and addresses only) and their device tokens in the Keychain; **Forget** removes both. (`src-tauri/tests/macs.rs`: the file has no token, a restart connects with the stored one) (`src-tauri/tests/macs.rs`)
- [x] The workspace chip at the top of Inbox and Sessions picks a workspace, plus "All workspaces". The choice is remembered. Since X68 the chip lists workspaces as the desktop's switcher does (see One account); before, it matched them by name across hosts. (`lib/workspaceChoices.test.ts` "lists an account's workspace once whichever members list it, same-name ones apart with their maker, and a host outside the account under its name"; `lib/inbox.test.ts` "keeps to the shown workspace on every member of its account, never a same-id one outside it (X68)")
- [x] The app's logo is the desktop's ringed moon (`src/assets/moon.svg`): on the pairing screen, in the Inbox's title and, on a full-bleed dark square, as the iOS app icon (`src-tauri/icons/source/icon-ios.svg`). The ringed moon and "moonlet" on the dark background show from launch until the app has loaded: as the iOS launch screen, then as static HTML in `index.html`, then as the app's own splash, all three laid out alike, so starting has no flash and no jump. (`lib/splash.test.ts` checks the launch screen's layout against the splash's)
- [x] Right after pairing, the app says "Paired with <Mac>" and goes on to the Inbox (after 1.5 seconds, or at once with **Continue**).
- [x] The page never stays moved up after the keyboard. To keep a text field in view, iOS moves the whole page up, and the app's page cannot be scrolled back by hand. Answering an ask closes the keyboard first, before Face ID and before the card with the field typed in goes. Leaving the text fields (other than for another one), the keyboard going away (the visible part of the page changes size, which also covers a focused field that was removed) and coming back to the app put the page back. Until 2026-12-03 typing in a question's "Other…" field and answering left the screen black until the app restarted; a page left moved up is the likely cause, not yet confirmed on a phone. (`lib/answers.test.ts` "closes the keyboard before the answer typed in Other… goes to the Mac"; `lib/keyboard.test.ts` "leaves the text field and puts the page back where it was", "puts the page back once the user leaves a text field", "leaves the page alone while focus moves to another text field", "puts the page back once the keyboard has gone, even when the field was removed while focused", "puts a stuck page back when the user returns to the app")
- [ ] A screen that fails to draw says "This screen failed to draw" with the error and a **Reload** button, instead of leaving only the background. The error goes to the app log. (No automated test: React components have no unit tests and the phone app has no e2e suite. Checked once with a throwaway jsdom render.)
- [x] Colours, type and components follow the desktop's tokens (`moonlet.css`): dark background `#121212`, the state colours, and the desktop's `StateGlyph`, `DiffStat`, `AgentIcon`. (Not yet compared with the design by eye.)

### Inbox

- [x] The Inbox lists, newest first, under **Needs you**: every pending tool permission (`chat.state.pending` of every chat terminal), every plan (`ExitPlanMode` ask, X20), every waiting question (`AskUserQuestion`), and every terminal read request (X31), across all connected hosts in the current workspace. ("lists every ask across hosts, newest first" and "keeps to the shown workspace, by name on every host" in `lib/inbox.test.ts`)
- [x] The Inbox does not list sessions whose agent is `done`; those are under the Sessions tab's **Review** filter. ("lists only the asks, not the sessions done" in `lib/inbox.test.ts`, "lists the sessions whose agent is done under Review" in `lib/sessionList.test.ts`)
- [x] The summary line counts these: `<n> need you · <n> working · <n> hosts online`, leaving out zero counts except hosts. Sessions whose agent is `done` are not counted. ("counts what needs the user, what works and the hosts online, not the sessions done" in `lib/inbox.test.ts`)
- [x] A permission card shows the session name, the agent, the project, the host, the age (`now`, `2m`, `3h`, `2d`, from the ask's `asked_at`), the tool's question ("Allow Bash?"; an MCP tool reads "Allow linear · create_issue?") and its summary, plus **Allow**, **Always** (disabled unless `can_always`) and **Deny**. These call `chat.permission` with `allow`, `always` or `deny`. (`lib/cards.test.ts`)
- [x] A plan card shows the plan's title (the ask's summary) and the first sentence after its heading, without Markdown and at most 140 characters, the project and the host, plus **Review plan** (opens the plan sheet) and **Approve, auto** (`chat.permission` with `allow` and mode `auto`). (`cards.test.ts`)
- [x] A terminal read card shows the X31 message (`<agent> in <session> wants the output of <command> (exit <code>, <n> lines) from terminal <title>.`) with **Preview output** (a sheet with the exact text, **Allow** and **Deny**) and **Deny**.
- [x] A question card opens the session's chat, where the question is answered.
- [x] A card leaves the Inbox as soon as the daemon reports the ask answered, from the phone or from the Mac (`chat.state`, `terminal.read_done`).
- [x] With nothing waiting, the Inbox says "Nothing needs you."

### Face ID

- [x] Allow, Always, plan approvals and allowing a terminal read ask for Face ID (or the device passcode) first, when the setting "Require Face ID to allow" in Hosts is on (on by default). Deny and answers to Claude's questions never ask (questions asked until 2026-12-03). A failed or cancelled check sends nothing. (`needsFaceId` in `lib/cards.test.ts` for which answers need the check)

### Plan approval sheet

- [x] The sheet shows "Claude has a plan", the project, host and waiting time, the plan as Markdown, and the plan file's path.
- [x] **Approve, auto mode** answers `allow` with mode `auto`; **Ask before edits** answers `allow` with no mode; **Keep planning** shows a text box "What should change in the plan?" with **Back** and **Send feedback**, which answers `deny` with the text. (`planAnswer` in `lib/chat.ts`, already tested)

### Sessions

- [x] Sessions lists the current workspace's sessions on every connected host (on every member of its account since X68), in the workspace's sections (X32), each section grouped, sorted and filtered as its own view says, as the desktop sidebar draws it (X118): a section bar, then per project the GitHub owner's avatar, its name and `on <member>` when another member has it, then its sessions. A section's projects show without sessions too under All. (`lib/sessionList.test.ts` "groups by host, section and project, most recently active first", "lists live agents first, working or needing you, then the rest by their last output", "shows a shared section once, and a project once by identity with every member's sessions, saying where the others are", "follows the section's view: grouped by status, sorted by name")
- [x] Each row is the desktop's one-line row (X118): the state dot, or the branch glyph tinted by the PR's state at rest, the title, the desktop's badge (`creating`, the needs-input icon since X119, subagents or the diff stat) and a merge icon. Diff stats and PRs load as rows show and are kept for a minute. (`sessionList.test.ts` "gives each row what its glyph and badge need, as the desktop draws them")
- [x] Filter chips: **All**, **Needs you**, **Working**, **Review**, each with its count. Search filters by title, branch and project. (`lib/sessionList.test.ts`)
- [x] A project whose base branch is behind `origin` (as last fetched) shows the desktop's chip (`↓ 3`, X118), which pulls (X13).
- [x] Tapping a row opens the plan sheet for a waiting plan, else the session's Chat, whatever the agent's state. (`rowTarget`, "opens a waiting plan's sheet, else the session's Chat", in `sessionList.test.ts`)
- [x] Going back from a session (or anything else opened over the tab) shows the list as it was left: scrolled to the same place, with the same chip and search. A list that comes back shorter for a moment (its rows still loading) goes on to that place once they load, unless the user scrolls first. Each workspace's list, and the iPad sidebar's, keeps its own. A search kept open does not bring the keyboard up again. Until 2026-12-03 the list came back at the top, under All. (`lib/keptScroll.test.ts` "gives a list back the offset, chip and search it was left with, after a session opened over it", "keeps each workspace's list, and the iPad's sidebar, apart", "keeps the offset it was left at while the list comes back shorter, then reaches it once the rows load", "lets the user scroll away while the list is still shorter than it was". Wiring the hooks to the list has no automated test, as React components have none and the phone app has no e2e suite. It was checked in the demo app in Chromium.)

### New session

- [x] New session has the prompt box "What do you want to work on?" (dictation comes from the keyboard's microphone), the branch the daemon will create (`<prefix><slug of the name>`, the daemon's own rule, updated as the prompt changes; the prefix is the host's, see Git settings), and rows for **Project** (the workspace's projects on connected hosts), **Host** (the project's host: tapping it opens the same project picker, since a project lives on one host), **Agent** (Claude Code, Codex), **Model** with effort (Claude only) and **Base** (the project's branches), each opening a picker. (`lib/newSession.test.ts`, with names captured from a real daemon)
- [x] **Mode** has Auto, Manual, Edits and Plan, with one help line each (from the design). Manual is the default. It shows for Claude Code only: Codex has no such modes.
- [x] Model, effort and mode start from the defaults of the chosen project's host, set in the Mac's Settings › Agents and kept in the account ([X122](X122-session-defaults-across-the-account.md)), until the user picks in the form. (the desktop's `claudeDefaults.test.ts` "follows the defaults until the user picks"; `events.test.ts` "keeps a host's Claude defaults as they change (X122)")
- [x] The footer says "Creates a worktree from <base> on <host> and runs setup: <setup command>" (no setup part without a setup command). **Start session** calls `session.create` in the chosen workspace and opens the new session's chat. (`lib/newSession.test.ts` for the branch name and the footer)
- [x] The started session's chat opens over Sessions: its **Back** goes to the Sessions list, not to New session. Back from any session opened there scrolls the list to the session's row, once, without highlighting it; beside the iPad's sidebar (X126) the sidebar scrolls to the open session. A row in a folded group is not scrolled to, and another tab drops the scroll target. (`lib/app.test.ts` "a started session's Back (X40)", "takeScroll (X40)")

### Session screen

- [x] The header shows the back button, the state glyph and title, `<project> · <branch> · <host>`, and a ⋯ menu with Archive session. (`lib/chatView.test.ts`)
- [x] Tabs: **Chat**, **Terminal** (with the number of shell, run and setup terminals), **Changes** (with the number of changed files), **PR** (with a dot in the checks' colour: red with a failure, yellow while one runs, green). (`checksDot` in `lib/checks.test.ts`)

### Chat

- [x] The chat shows the session's first conversation as the desktop does: user messages, thinking (folded, tap to read), runs of tool calls folded into one row (X14) that open to each call's command and output, diff or plan, and Markdown replies. It follows the end as it grows.
- [x] A pending ask is docked at the bottom in place of the composer: the question, the command or summary, "Waiting 2m", and **Deny**, **Always**, **Allow**; under them "Deny and tell Claude what to do…", which opens a text box and answers `deny` with that message. A plan docks as "Claude has a plan" with **Review plan** (the sheet, which returns to the chat); a question docks its options, an "Other…" box and **Answer**.
- [x] Without a pending ask, the composer sends a message (`chat.send`); while the agent works, a stop button interrupts it (`chat.interrupt`).
- [x] The footer shows the context meter (X34), the cost, the model and effort, and the permission mode; model, effort and mode open pickers that call `chat.settings`. (`chatFooter` in `chatView.test.ts`)

### Terminal

- [x] A strip lists the session's shell, run and setup terminals by title, plus **+** for a new shell. (`shellTerminals` in `chatView.test.ts`)
- [x] The terminal shows command blocks: the phone feeds the shell's output to a headless terminal of the PTY's size (it never resizes the PTY, which the Mac's window shares) and splits it by the OSC 133 marks, as the desktop's Blocks mode does (T8). Each block shows its directory, duration, exit status, the command and its last 300 lines of output. A failed block offers **Send to Claude** (the block, fenced, into the session's chat composer), **Re-run** and **Copy**. (`lib/blocks.test.ts` with a real zsh snapshot)
- [x] The command line at the bottom shows the directory and branch and sends a command with ↵. A key bar has esc, tab, ctrl, ↑, ↓, ←, →, `|`, `~`; ctrl turns the next letter typed into its control character. (`lib/keyBar.test.ts` for the bytes each key sends, ctrl+c as `\x03`)
- [x] **Blocks ▾** switches to the raw terminal (xterm, read-only, scaled to fit the PTY's columns) for full-screen programs.

### Changes and diff review

- [x] Changes shows **vs main** / **vs HEAD**, the file count and diff stat, and the files grouped by folder, each with its status letter, name and diff stat, and a staging checkbox when it has uncommitted changes (against the base, a file can be changed only by the branch's commits). "Commits on this branch" opens the log. (`lib/diffView.test.ts`)
- [x] The bottom has the commit message box and **Commit <n> staged** ("Nothing staged", disabled, with nothing staged) and **Create PR**, which opens the PR tab (X2). (`commitLabel` in `diffView.test.ts`)
- [x] Tapping a file opens the diff: file name, folder, diff stat, `1 / 6` with previous and next file, and the hunks with old and new line numbers. In the diff against HEAD, each hunk has **Stage hunk** and a discard button (asks first), and the bottom has **Discard file** (asks first) and **Stage file** (or **Staged**). The diff against the base includes committed lines, so it offers **Stage or discard vs HEAD** instead, as the desktop does. (`canStage`, `editsDiff` in `diffView.test.ts`) (`diffRows` in `diffView.test.ts`)
- [x] Long-pressing a line opens "Comment to Claude on line <n>" (the new line number, or the old one for a removed line) with **Cancel** and **Send to Claude**, which sends the comment to the session's agent in D3's format (`commentPrompt`) and opens Chat. (`diffRows` in `diffView.test.ts` for the line numbers of added, removed and context lines)

### PR and checks

- [x] The PR tab shows the PR title and number, `<base> ← <branch>`, its state and review decision, the diff stat, and "Stacked on #141 Search API endpoint · merged" for a stacked PR (X11). (`reviewText`, `stackedOn` in `checks.test.ts`)
- [x] "Checks" shows "<n> failing", "<n> running" or "all passing", "updated <n>s ago", and each check with its status mark, name and note (passed, failed, running, skipped); a tap opens its run. It refreshes every 30 seconds while shown. GitHub's check list carries no durations, so none are shown. (`lib/checks.test.ts`)
- [x] With a failing check, **Ask Claude to fix <check>** sends a message naming the check and its link to the session's agent and opens Chat. **Open on GitHub** opens the PR in the browser. (`fixPrompt` in `checks.test.ts`)
- [x] Without a PR, the tab shows a form (title, description, draft) and **Create PR**, which pushes the branch and opens the PR against the session's base (`gh.pr_create`).

### Hosts

- [x] Hosts lists the paired Macs and the SSH hosts reached through them, each with its status (connected, connecting, offline), its route (`Paired · direct over Tailscale · 14 ms` with the last `daemon.info` round trip, `Reached through <Mac> over SSH`, `Last seen 2 h ago · sessions keep running`, `Not reachable over Tailscale`), and `moonletd <version> · <n> sessions · <n> terminals`. An offline host has **Reconnect**; a Mac has **Forget**, which asks once more. (`lib/hosts.test.ts` for the lines)
- [x] **Pair a Mac** opens the pairing screen for another Mac.
- [x] "Notify me when" has switches for an agent needs input, finishes, fails, and PR checks fail (off by default); and "Require Face ID to allow" (on by default). The switches are kept on the phone; they take effect once push notifications exist (out of scope here).

### Subagents (X42)

Added 2026-10-20 to keep the phone in step with the desktop.

- [x] A run of Agent calls in the chat shows as one card, "Launched <n> agents", with a row per agent: its state glyph, description, state word and clock, live as the agents work. Before this, a chat that launched a subagent did not render on the phone. (`blockKey` in `lib/chatView.test.ts`; the rows are the desktop's `launchedRows`, tested in `subagents.test.ts`)
- [x] Tapping an agent opens a sheet with its state, kind and model, what it does now or why it failed, its prompt and its report, and **Stop agent** while it runs or waits (`chat.stop_agent`).
- [x] A session row shows "<n> agents" while its chats run subagents. (`lib/sessionList.test.ts`)
- [x] The desktop's agents strip (X42) is the top row of the chat's input, above the composer or a docked ask: the agents launched since the user's last message, a dot per agent still at work, the counts ("2 running · 1 done", "1 needs you", "1 failed"), their clock, and **Agents ›**, which opens a sheet listing every agent of the chat, each opening its agent sheet. Ended dots pop and hide; once all are done it reads "All done" and folds away. Once the batch ended with some stopped it offers **Review changes** (the session's Changes tab; an agent without a session, such as a design's, has none) and ×, which hides that chat's strip until a new agent starts, for as long as the app runs; with one failed, **Retry** sends the desktop's retry message. The strip shows in the Chat tab only. Added 2026-11-28; it replaces the bar per agent under the session header (X76). (`lib/agentsStrip.test.ts` "hides that chat's agents strip until a new agent starts, and only that chat's", "reviews a session's agents in its Changes tab, and offers nothing for an agent without a session"; the strip's states are the desktop's, `subagents.test.ts` "counts running and done agents while they work", "calls out an agent that needs the user", "reads All done once all finished, then folds away", "does not call stopped agents finished, and can be dismissed", "offers Retry for the failed agents once none still runs"; seen in a browser against fixture replies)
- [x] A permission a subagent asks for says which one, "Agent <description>", on its Inbox card and on the ask docked in the chat. (`lib/inbox.test.ts`)

### Git settings (X55)

Added 2026-10-20. Each host's daemon keeps its Git settings; the phone loads them with the host (`git.settings`) and follows `git.settings_changed`. A daemon too old for them gets the defaults. (`lib/events.test.ts`)

- [x] New session's branch preview starts with the project's branch prefix, else the host's (`moonlet/` by default; empty for none), as the daemon names it. (`branchPrefix`, `branchPreview` in `lib/newSession.test.ts`)
- [x] With the host set to start from origin, the footer says "Creates a worktree from origin/<base>" while the project's base is kept; another base is used as picked. (`startPoint` in `lib/newSession.test.ts`)
- [x] **Archive session** opens a sheet with the desktop's archive prompt: whether the worktree folder is removed or stays, and whether the branch is kept or deleted (here, and on origin), from the host's settings and whether the session's PR merged; "Also delete the branch" under Ask each time. Archiving sends `session.archive` with those flags; a branch origin refused to delete is reported. (`lib/archive.test.ts`)
- [x] With "Warn about unpushed work" on, or off while the folder goes (commits that exist nowhere else are listed whatever it says, X55), the sheet first asks the host for work only there (`git.unpushed`): uncommitted files (the first 8) and commits not on origin, with **Archive anyway** and **Push, then archive** (`git.push` first), which needs the files committed first. If the host cannot say, the sheet says so ("Couldn't check for work only on <host>…") and offers only **Archive anyway**. A failed `git.settings` reply keeps the settings already loaded; only a daemon without the method gets the defaults. (`lib/archive.test.ts`, `gitAfterError` in `lib/events.test.ts`)
- [x] The Create PR form's **Draft** starts as the host's "Draft pull requests" says. (`startsDraft` in `lib/checks.test.ts`)
- The phone stages files one by one with their checkboxes, so "Stage all changes first" has no place there; fetching and fast-forwarding base branches is the desktop's.

### Queued messages (X49)

Added 2026-10-20; the phone showed the queue read-only before.

- [x] Under the queued messages, **Send now** (`Send <n> now` for several, `chat.send_now`) and **Ask aside** on the last one; both go once Send now was asked, while the line reads `Stopping <command>…`. (`queuedActions` in `lib/chatView.test.ts`)
- [x] Ask aside asks Claude to give the message back (`chat.unqueue`) and, once it is out of the queue, opens the Aside sheet: the question, `Answering from the conversation`, then the answer with its time and cost, **Queue for Claude** and **Close** (`chat.aside`). If Claude read the message first, the chat says "Claude read the message before it could be asked aside". (The outcome is the desktop's `unqueued`, tested in `queued.test.ts`)

### A session's task (X46, X48)

Added 2026-10-20.

- [x] A session linked to a task (its stored link, `Session.task`) shows the issue in its row before the branch and in its header before `<project> · <branch> · <host>`: a tracker's key whole (`MOON-142`), a GitHub issue by its number (`#12`). Tapping it in the header opens the issue. (`taskChip` in `lib/sessionList.test.ts`)
- [ ] Links derived from the branch or the PR (X46 "Links"), and the task's title and state: these need the tracker's issues, which reach the phone with Tasks on the phone (to be specified).

### Starting from a branch or PR (X54)

Added 2026-10-20. The sheet first had an Issues tab, as the desktop did; Branches replaced it the same day, as on the desktop.

- [x] New session has a **Work on** row (`Branch or pull request`, optional) that opens a sheet with **Branches** and **Pull requests** (`git.branches`, as the desktop lists them, and `gh.prs`), a search by name, or by number and title, cleared on a tab switch, and the desktop's line on what a pick does. (`pickerBranches`, `pickerSearch` in the desktop's `lib/composer.test.ts`)
- [x] A picked branch starts the session on it as it is (`session.create` with `branch` and `existing_branch`; the Base row goes, the branch line reads `<branch> · existing branch`), named after what was typed. (`composer` in `lib/newSession.test.ts`)
- [x] A picked PR starts the session on its branch (`session.create` with `pr`; the Base row goes, the branch line reads `<head branch> · existing branch`), and its attachment sends the PR's description, reviews and comments (`gh.pr_context`, the list's description until they are read). Removing the attachment keeps the branch and sends only what was typed. (`composer` in `lib/newSession.test.ts`)
- [ ] Starting from a task and the Link a task slot: these need the tracker's issues (Tasks on the phone, to be specified).

### One account (X68)

Added 2026-10-27. Before [X68](X68-account-state.md) the chip matched workspaces by name across hosts, so a workspace shared by two members showed each section and project twice, and two workspaces that only share a name were folded into one.

- [x] The app asks each connected host which account it shares (`account.get`) and follows `account.info`. A daemon from before X68 answers `unknown_method` and is its own account. A load that a newer one overtook does not overwrite it. (`lib/events.test.ts` "keep the account the host shares as it says (X68)", "makes a daemon from before X68 its own account, and keeps the account through a failed reply"; `lib/app.test.ts` "keeps the newer load's account when an older load answers last")
- [x] The chip's sheet lists each workspace of an account once, whichever connected members list it, as the desktop's switcher does. A host outside the account keeps its own workspaces, even ones with the same id or name, under the host's name while more than one host has rows of its own. Two workspaces of one account with the same name both show, each saying which Mac made it ("from studio-mini"), on the chip too once chosen. Only connected hosts' workspaces are offered: a host that went away leaves its data, but not its sessions. (`lib/workspaceChoices.test.ts` "lists an account's workspace once whichever members list it, same-name ones apart with their maker, and a host outside the account under its name", "names no host while one host has every row", "offers no workspace only a disconnected host lists, from the data it left")
- [x] The chosen workspace is remembered by its account and id. It shows from its own host while that is still in the account, else from another member; a choice kept before X68 (a name) picks the first workspace of that name; a workspace no host lists any more shows All workspaces. (`lib/workspaceChoices.test.ts` "keeps a workspace another member of its account still lists after its own host went", "stays in its account when its own host left it, while another member lists it", "takes a name kept before X68 as the first workspace of that name", "shows all workspaces once the chosen one is gone, or none was chosen")
- [x] Inbox, Sessions and New session take the chosen workspace from every connected member of its account, and only from them. (`lib/inbox.test.ts` "keeps to the shown workspace on every member of its account, never a same-id one outside it (X68)"; `lib/newSession.test.ts` "lists the workspace's projects on connected members of its account, once each, with the workspace to create in", "leaves out a host outside the workspace's account, whatever its workspace ids (X68)"; `lib/sessionList.test.ts` "keeps a member's sessions out once it no longer shares the account")
- [x] Sessions shows each section of a shared workspace once, in the order of the first member listing it, and each project once, matched by identity, with every member's sessions most recently active first. A row from another member than the project's ends with "on <host>"; a project only another member has is headed with that host. (`lib/sessionList.test.ts` "shows a shared section once, and a project once by identity with every member's sessions, saying where the others are", "shows a shared workspace once among all workspaces")
- [x] With a workspace shown, the sheet ends with **Merge with…**, while its account has another workspace: it lists those, and picking one asks the desktop's question ("Move the 1 section of this Personal, with its sessions, into the other Personal, and delete this one? Every Mac sharing them gets the change.", plus what a new Claude profile does to running agents) with **Merge** and **Cancel**. Merge calls `workspace.merge` on a member that lists both, for the workspace the question named, and shows the chosen workspace; once sent it cannot be cancelled. When the member cannot list its Claude profiles, the question leaves the profile out. (`lib/workspaceChoices.test.ts` "offers the other workspaces of the same account only", "asks a member that lists both, in the desktop's words", "leaves the profile out when the member could not list its profiles", "says what a new Claude profile does to agents running in the merged workspace")

### Jobs (X62, X63)

Added 2026-10-27.

- [x] A session with routed commands has a fifth tab, **Jobs**, with their number; a session without any keeps the four, and shows Chat when its jobs went while Jobs was open. (`lib/jobsView.test.ts` "adds Jobs only while the session has jobs", "falls back to Chat when the Jobs tab went, as when a reload lists no jobs")
- [x] Jobs lists the session's jobs, newest first, as the desktop's Jobs tab does: the summary line ("1 waiting · 3 done · 3m 53s on workers"), **Stop all** while any runs (`job.stop_all`), and per job its dot, command, clock and where it ran. They follow `job.changed`, and are read again when the host reconnects, also after a first read that failed. (The desktop's `lib/jobs.test.ts`; `lib/jobsStore.test.ts` "reads a list that failed while the host was away once it reconnects", "reads again the jobs of a host whose id has a slash, as an SSH host reached through a phone's Mac")
- [x] Tapping a job shows its state line, its phases, the worker it ran on and its output, following `job.output` and keeping the end in view while the reader is there (`atEnd`, "follows the output only while the reader is at its end"). A running job has **Stop** with "Changes made so far still come back."; one waiting for a cloud machine says why ("Fix checkout runs its heavy commands in the cloud, so this one waits for its machine instead of running on studio-mini.") and has **Run on <host> now** (`job.run_here`) and **Stop**. (`jobFooter` in `lib/jobsView.test.ts`)

### Setup approvals (X60, X62)

Added 2026-10-27. Until then only the Mac's app approved a copy's setup.

- [x] Needs you lists, on every connected Mac, each copy whose setup waits for approval: a live copy of a session on its central host (`sync.list`, `sync.changed`), named after the session and its project while the central host is connected, and a routing copy (`exec.setups`, `exec.setup`), named "<project>'s routing copy". The card says "Run <project>'s setup in the copy on <Mac>? (from .moonlet/config.toml)" (or "in its routing copy"), shows the exact command, and has **Skip** and **Run setup**. Copies belong to no workspace, so the cards show in every workspace. (`lib/setups.test.ts`)
- Since 2026-11-19 (X60's Setups on other members) an approval given on the phone, like one in the Mac's app, holds for the project's setup on every member of the account once the central host makes it its own. The phone still lists only each connected Mac's own setups (`exec.setups` without `all`), so a setup waiting on a host with no app shows in the desktop app, not on the phone; a card for a setup approved elsewhere leaves when that Mac runs it and the phone reads the list again.
- [x] **Run setup** asks for Face ID first while "Require Face ID to allow" is on, then calls `sync.run_setup` with the command shown; the Mac refuses a command that changed meanwhile (`setup_changed`), nothing runs, and the card says "The setup changed on <Mac> meanwhile, to: <command>. Nothing ran; check the new command before running it.", and from then on shows and runs that command. **Skip** calls `sync.skip_setup`. A routing copy's card leaves once answered, and a re-read that overlapped the answer does not bring it back; one answered on the Mac leaves within 30 s, when the phone reads `exec.setups` again. (`lib/setups.test.ts` "runs exactly the command shown, or skips", "says when the command changed meanwhile, or the copy lost its setup", "shows the command the Mac now has, on the copy's card, once it refused the old one"; `lib/app.test.ts` "does not bring back a setup answered while the list was read"; daemon: `a_paired_phone_approves_a_copys_setup`, `a_paired_phone_skips_a_copys_setup`, `a_paired_phone_hears_and_runs_a_routing_copys_setup_and_a_paired_mac_does_not`)

### Design agents (X64, X65)

Added 2026-10-27. Design mode stays on the Mac: the phone lists no design systems or designs.

- [x] An ask from a design's agent is titled as the desktop names it, "Design · <design>"; one from a design system's sync agent, which has no session either, by its terminal's title. It shows only while its design's workspace is shown, or All workspaces; a sync agent from a daemon that does not name its workspace shows in every one. (`lib/inbox.test.ts`)
- [x] Tapping an ask's title, or a question card, opens its chat: the session's for a session's agent, else the agent's own chat screen, with a back button, the agent's name and the chat as a session's Chat tab shows it. (`cardChat` in `lib/inbox.test.ts`)

### Attach images (X29)

Added 2026-12-03. Until then the phone sent text only. Images only: a file on the phone is not on the Mac, so it cannot be @mentioned as the desktop does (X29), and other files wait for a later change.

- [x] A session's Chat tab has an image button left of the text box, and New session has one in the prompt card's footer, beside Dictate. It opens iOS's picker for images (photo library, camera, Files), several at once. (By eye in demo mode.)
- [x] Each picked image is drawn on the phone at most 1568 px on its long edge, its shape kept and never made larger, and sent as JPEG, so a 12 MP photo or a HEIC goes as a small JPEG named after the file (`IMG_0412.HEIC` goes as `IMG_0412.jpg`). An image that cannot be read says "Could not read <name>. Pick a photo or a screenshot." One message takes up to 20 images; picking more says "Up to 20 images go in one message: <n> were left out." (`lib/attach.test.ts` › `fitImage`, `jpegName`, `cannotRead`, `roomFor`; by hand in the iOS 27.2 simulator's Safari: a HEIC decodes, and a JPEG or HEIC tagged EXIF orientation 6 comes out portrait)
- [x] Picked images show as thumbnails above the text, each with × to remove it. In a chat, Send works with images and no text; the images go with `chat.send`'s `images`, and the chat shows `[image: <name>]` lines as the desktop does. A message that fails, or that the central host held and then refused, or that is taken back, gives back its images with its text, before what was typed and picked meanwhile. (`lib/attach.test.ts` › `chatMessage`, `restoredMessage`, `givenBack`)
- [x] New session sends the images with `session.create`'s new `images`; the agent gets them with the first message, after its text. New session still needs text to start. (Daemon: `daemon.rs` › `session_create_sends_its_images_with_the_first_message`, which also covers a session started with images and no text.)
- [x] A Mac on moonletd 0.2.3 or older ignores `images` on `session.create`, so New session there has no image button and says "Update moonlet on <Mac> to attach images to a new session." Chats on such a Mac still take images, since `chat.send` always did. A Mac whose version is unknown counts as older. For an SSH host the Mac routes to (X39), the version is the host's own, from its `hello`. (`lib/attach.test.ts` › `imagesOnNewSession`, `newSessionAttach`)
- [x] The demo Mac (X123) runs a version that takes images, and shows a message's images as `[image: <name>]` lines. (`lib/demoMac.test.ts` "shows a message's images as the Mac does, a line each (X40)")

### What a phone may call (security audit, 2026-11-15)

Added 2026-11-18. Until then a phone was held back by refusals written method by method, so a method added later was open to phones until someone refused it, most of all on a phone the Mac routes to an SSH host.

- [x] A paired phone may call only what the phone app sends: its screens' calls and those of the desktop code it shares (`apps/desktop/src/lib`). The list: `daemon.info`, `mobile.hosts`, `account.get`, `workspace.list`, `workspace.merge`, `profile.list`, `project.list`, `project.config`, `section.list`, `session.list`, `sync.list`, `git.settings`, `claude.models`, `claude.defaults` (X122), `presence.active`; `session.create`, `session.update`, `session.archive`, `session.continue_here`, `session.forward`, `session.attach`, `session.detach`, `session.fork` and `section.update` (X118); `chat.summaries`, `chat.state`, `chat.send`, `chat.send_now`, `chat.unqueue`, `chat.interrupt`, `chat.permission`, `chat.aside`, `chat.stop_agent`, `chat.settings`; `terminal.list`, `terminal.create`, `terminal.attach`, `terminal.detach`, `terminal.read_requests`, `terminal.read_answer`; `git.status`, `git.base_status`, `git.diff`, `git.log`, `git.stage`, `git.unstage`, `git.revert`, `git.apply_patch`, `git.commit`, `git.branches`, `git.pull_base`, `git.unpushed`, `git.push`; `gh.prs`, `gh.pr_context`, `gh.pr_status`, `gh.pr_stack`, `gh.pr_create`, `gh.whoami`; `job.list`, `job.stayed`, `job.output`, `job.stop`, `job.stop_all`, `job.run_here`; `exec.setups`, `sync.run_setup`, `sync.skip_setup`; `tasks.app`, `tasks.snapshot`, `tasks.request`; `team.list`, `team.hire`, `team.update`, `team.chat`, `team.asks`, `team.board_asks`, `team.board_answer`, `team.memory`, `team.memory_read`, `team.memory_restore` (X134); `team.memory_write`, `team.memory_search`, `team.let_go`, `team.take_over` (X136); `team.queue_cancel` (X138); `team.wiki`, `team.wiki_read`, `team.wiki_search` (X142); `channel.list`, `channel.read`, `channel.pinned`, `channel.create`, `channel.update`, `channel.post`, `channel.answer`, `channel.decide`, `channel.mark_read`, `channel.attachment`, `channel.upload_begin`, `channel.upload_part`, `channel.upload_finish`, `channel.stop`, `channel.resume`, `channel.summary`, `channel.close`, `channel.reopen`, `channel.digest` (X147). Anything else, a method added later included, answers `forbidden: a phone does not do that` before it runs. A connection is a phone's from the kind its device paired as (a device paired before kinds existed is a phone), decided when it authenticates, never from the client name in `hello`. (`mobile.rs` › `a_phone_reaches_only_what_the_phone_app_sends`)
- [x] Routed to an SSH host (X39), the same list is checked twice. The Mac answers anything else itself, so a host from before this never gets it; and the host gives a phone its proxy vouched for (A6) only these methods, whichever Mac routed it. So a routed phone never joins the host to another central host (`link.join`), changes its link, phones, pairing, sign-ins, worker settings, sessions' places, cloud workers or heavy commands, updates, upgrades or stops its daemon, nor acts as its app. (`mobile.rs` › `a_phone_reaches_an_ssh_host_through_the_mac`, and `a_host_from_before_gets_only_a_phones_requests_through_the_mac` for the Mac's check alone; `proxy.rs` › `a_phone_routed_over_ssh_reaches_the_host_but_is_not_its_app`)
- [x] Through the central host, to a session of another member (X72): the central host checks the request's inner `method` against the list, then passes the request on marked with the phone's device id there (`phone`; empty for a phone another Mac routes to the central host over SSH). The mark is the central host's: one a client sends is replaced. The owner then gives the request a phone's rules too, on top of what reaches a session on another member: a phone does not read a file's versions there, which the central host's app may. (`central_copies.rs` › `a_phones_request_through_the_central_host_reaches_only_a_phones_methods`, `the_owner_gives_a_phones_forwarded_request_a_phones_rules`)
- [x] Rules stricter than the list stay as they were: a routed phone still answers no read request and approves no setup on the SSH host, which takes neither from a phone it cannot name (X31, X60), and on a route the Mac still answers `mobile.*` other than `mobile.hosts`, `link.set`, `link.retry`, `link.pair`, `cloud.set`, `heavy.approve` and the daemon's own `daemon.update`, `.upgrade` and `.shutdown` with its own words (X39). (`mobile.rs` › `a_phone_reaches_an_ssh_host_through_the_mac`)
- [x] Older builds keep working. A phone that speaks protocol 6 sends nothing outside the list: the last method the app stopped sending (`gh.issues`) went before protocol 6, found by reading the app's history. A Mac from before routing a phone to a newer host: the host checks (`proxy.rs` › `a_phone_routed_over_ssh_reaches_the_host_but_is_not_its_app`, no Mac in front). A newer Mac routing to an older host: the Mac checks (`mobile.rs` › `a_host_from_before_gets_only_a_phones_requests_through_the_mac`). A central host from before the mark: the owner gives its requests only what reaches a session on another member, as before. An owner from before ignores the mark, as serde ignores a field it does not know, and the central host's own check stands; no test runs an older owner. (`central_copies.rs` › `the_owner_gives_a_phones_forwarded_request_a_phones_rules`, its unmarked request, for a central host from before; `a_phones_request_through_the_central_host_reaches_only_a_phones_methods` for the central host's own check)

## UI

The design board "Moonlet Mobile" is the reference: 390 × 844 points, safe areas respected, dark theme only.

## Protocol and RPCs

The app uses the existing methods and events (`docs/protocol.md`) through the X39 link, plus X39's `mobile.hosts`. A new method `chat.summaries` returns every chat terminal's state without its items (`[{ id, state }]`), so the Inbox does not load every conversation. Pending asks and read requests carry `asked_at` (ms), for their age. (`summaries_carry_every_chats_asks_without_its_items` in `moonlet-core`)

## Data and config

On the phone: the paired Macs (id, name, addresses) in `macs.json` in the app's data folder, mode 0600; each Mac's device token in the Keychain (service = the app's identifier, account = the Mac's device id), on iOS readable only while the phone is unlocked and never restored to another device; the app settings in the webview's storage.

## Security considerations

- The device token reaches what the phone app sends on the Mac ("What a phone may call"): with terminals among it, that is still running any command on the Mac. It lives in the Keychain, this device only, never in a file or a backup; Face ID gates approvals.
- Text from the daemon (chat, terminal output, file names) is rendered as text or through the desktop's sanitising Markdown renderer, never as raw HTML.

## Out of scope

- Push notifications and approving from a notification (needs APNs and a paid Apple Developer account).
- iPad layouts, landscape, light theme.
- Attaching files that are not images (they are on the phone, not the Mac).
- Editing files, the file tree, the MCP panel, the command palette. The desktop's Agents panel (X42): the strip's agents sheet, the chat's Launched card and its agent sheet stand in for it.

## Implementation notes

- `PHONE_METHODS` in `crates/moonletd/src/daemon.rs` is the list, checked at the top of `Daemon::handle` next to the cloud machine's, the worker link's and the local callers' (#652, #668, #669). A method the phone app newly sends, or shared desktop code it calls, must be added there and here, or phones get `forbidden`.
- A connection is a phone's when `Conn::paired_phone` (set from `Authed::phone`, the device's kind at authentication) or `Conn::routed_phone` (#669) is set. `Conn::detached_phone` is the owner's connection for a request its central host marked as a phone's.
- `forward_from_phone` in `mobile/net.rs` answers a routed phone's requests outside the list on the Mac; `Daemon::forward` checks and marks a phone's `session.forward`; `Daemon::forwarded` reads the mark (`SessionForward::phone`) and runs the request as a phone named `forwarded:<device id>`, the central host's id for it.

## Test plan

- Vitest in `apps/mobile/src/lib/*.test.ts` for each `lib` function named above, with literals from this spec, the design, and output captured from a real daemon (the branch name, a zsh session's blocks).
- Rust, phone core: `apps/mobile/src-tauri/tests/macs.rs` against a fake Mac on loopback (pairing, a dead address, a wrong code, the token on reconnect, routed SSH hosts, Forget); a Keychain round trip runs by hand with `--ignored`.
- Rust, daemon: `chat.summaries` and `asked_at` in `moonlet-core`'s `summaries_carry_every_chats_asks_without_its_items`.
- The phone app has no automated UI tests. Each part was checked in the app's macOS build and in the iOS simulator against a scratch daemon, with screenshots of the launch and pairing screens; not yet on a real iPhone.

## Open questions

- None.
