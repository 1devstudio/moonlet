# X22 — An agent opens a session in another project

- **Status:** implemented (2026-10-06). Not yet tried with a live Claude Code or Codex agent reading the skill.
- **Priority / phase:** P1 · phase 3
- **PRD refs:** A6 (CLI and socket API), X5 (workspaces, projects and sessions)
- **Related ADRs:** [0005](../adr/0005-workspace-project-session-terminal.md)

## Summary

An agent working in one project sometimes needs a change in another project. Until now it did that work in the background, in a checkout it found on disk, and the user only saw the resulting PR. X22 lets the agent hand the work to a proper moonlet session instead: `moonlet session new <project> "<prompt>"` creates a worktree and branch in that project and starts an agent there with the prompt, exactly like the composer does. The new session shows up in the sidebar, marked with the session that started it, and the user can take it over. The parent agent can also follow it with `moonlet session wait`, `read` and `send`. A `moonlet` skill, installed with the hooks, teaches Claude Code and Codex when and how to do this.

## User journey

1. The user works with an agent in session "Add billing export" of project `api`. The agent finds it needs a new endpoint in project `web`.
2. The agent runs `"$MOONLET_BIN" project ls` and sees `web`.
3. It runs `"$MOONLET_BIN" session new web "Add a download button for the billing export (api PR #12)"`. The command prints the new session as JSON.
4. moonlet shows a toast "Add billing export started Add a download button… in web" with **Go to**. The user's focus does not move. In the sidebar, the new session's row says "from Add billing export".
5. The new session's agent works in its own worktree. Approvals it asks for go to the user, like any other session.
6. The parent agent runs `"$MOONLET_BIN" session wait <id>` and then `"$MOONLET_BIN" session read <id>` to get the reply, and continues. Or the user opens the new session and drives it themselves.

## Behaviour and acceptance criteria

### Creating the session (`session.create`, `moonlet session new`)

- [x] `session.create {…, spawned_by: <terminal id>}` records the parent: the new session's `spawned_by` is the id of the session that terminal belongs to. A terminal outside any session records nothing, and an unknown terminal id is rejected and creates nothing.
- [x] With `spawned_by`, the new session's permission mode defaults to the parent's current mode: the chat's mode for a structured agent, otherwise the parent session's `mode`. No mode on the parent means Manual.
- [x] With `spawned_by`, a requested mode more permissive than the parent's is rejected and nothing is created. The order is Plan < Manual < Accept edits < Auto < Bypass permissions. An equal or less permissive mode is used as asked.
- [x] With `spawned_by` and no `agent`, the new session starts the project's `default_agent`; without one, the parent terminal's agent when it is Claude Code or Codex; otherwise Claude Code, as the composer does. `agent: "none"` still gives a shell. Without `spawned_by`, no `agent` means the project's `default_agent` or a shell, as before.
- [x] With `spawned_by`, when the new session runs the same agent as the parent, an absent `model` or `effort` is the parent's current one: the chat's for a structured agent, otherwise the parent session's.
- [x] Without `spawned_by` (the app's composer, scripts), modes behave as before (X7).
- [x] `moonlet session new <project> [prompt…] [--name --branch --from --agent --model --effort --mode]` calls `session.create` with `spawned_by` from `$MOONLET_TERMINAL_ID` and prints the session as JSON (`id`, `name`, `project_id`, `branch`, `path`, `terminals`, `spawned_by`, …).
- [x] `<project>` matches a project id, then a path (`~` expanded, trailing `/` ignored), then a name, case-insensitively. No match or more than one name match fails with `moonlet: no project "x"; known projects: api, web` (or `… matches several projects: …`) and creates nothing. moonlet never adds a project on its own.
- [x] `moonlet project ls [--json]` lists projects: name, base branch, path.

### Following it (`moonlet session ls/wait/read/send`)

- [x] `moonlet session ls [--json]` lists live (not archived) sessions: id, project, name, agent status, and the parent when there is one.
- [x] `moonlet session wait <session> [--timeout <secs>]` returns once the session's agent is no longer `working`, and prints the status (`done`, `idle`, `blocked` or `error`). It exits 1 with `moonlet: timed out …` when the timeout passes first (default 30 minutes).
- [x] `moonlet session read <session>` prints the agent's last assistant message, and pending approval questions if any.
- [x] `ls`, `wait` and `read` work however long the chat is (they ask `chat.state` for the last reply only, so the earlier items are left out), and one session that cannot answer, such as one whose requests or queued messages alone are too long for one frame (16 MiB), does not hide the others: `ls` shows `-` (`null` with `--json`) as its status. (`session_e2e.rs` › `a_chat_too_long_for_one_frame_is_still_listed_waited_for_and_read`, `a_session_whose_state_cannot_be_fetched_does_not_hide_the_others_in_the_list`; `runtime.rs` › `the_state_with_the_last_reply_has_only_that_item_and_the_stored_chat_keeps_all`)
- [x] `moonlet session send <session> <text…>` sends a message to the session's agent (as `chat.send`).
- [x] The session's agent is its first structured agent terminal. A session without one fails with `moonlet: session "x" has no structured agent`.

### Archiving it (`moonlet session archive`, 2026-12-11)

- [x] `moonlet session archive <session>` archives the session and prints `archived <id>`. Its folder is removed or kept as Settings › Git's "On archive" says, and its branch is always kept, so Restore brings it back. What the request asks of the folder and branch (`moonlet rpc session.archive` with `delete_branch`…) is ignored. (`session_e2e.rs` › `an_agent_archives_a_finished_session_and_its_branch_stays`, `an_agents_archive_keeps_the_branch_whatever_it_asks_and_follows_the_folder_setting`)
- [x] It is refused (`forbidden`, nothing archived) for the caller's own session, found by its processes (`an agent does not archive its own session; tell the user it is done`); for a session that is still busy as archive-on-merge counts it (X116: its agent works or waits on a question, its chat has queued messages, or a heavy command runs; the test covers a working agent) (`… is still working; wait with \`moonlet session wait <id>\`, then archive it`); and, when the folder would go, for uncommitted files or commits on no remote (`archiving <name> would lose 1 uncommitted file; commit and push it first, or ask the user to archive it in moonlet`). With Settings › Git keeping folders nothing is lost, and it archives. (`session_e2e.rs` › `an_agent_does_not_archive_unsaved_work_a_working_agent_or_its_own_session`)
- [x] An archived session is refused (`… is already archived`, `an_agent_archives_a_finished_session_and_its_branch_stays`). A teammate's processes archive only sessions of its projects (X127, `a_teammate_reaches_only_its_workspace_and_the_sessions_of_its_projects`).
- [ ] A session another Mac runs (a copy, X72) is refused: `… runs on another Mac; archive it there`. Implemented, no test yet (needs two linked hosts).
- [x] The app and phones archive as before: the checks apply only to unproven local callers (A6), and the app's branch flags are still followed (`daemon.rs` › `archiving_can_delete_the_branch_on_origin_too`).

### Restoring it (`moonlet session restore`, 2026-12-21)

- [x] `moonlet session ls --archived` lists archived sessions only, in the same columns as `session ls`. (`session_e2e.rs` › `an_agent_restores_an_archived_session`)
- [x] `moonlet session restore <session>` restores an archived session as Restore in moonlet does (X86): its folder is made again on its branch, its tabs come back and its agents continue. It prints `restored <id>`. (`an_agent_restores_an_archived_session`)
- [x] The app hears it: `sessions.changed` lists the session live, also when only its agent's chat comes back and no tab starts. (`the_app_hears_a_session_an_agent_restored`)
- [x] A session that is not archived is refused (`… is not archived`), so a restore never opens a stray tab in a live session. (`an_agent_restores_an_archived_session`)
- [x] A teammate's processes restore only sessions of its projects (X127, `a_teammate_reaches_only_its_workspace_and_the_sessions_of_its_projects`).
- [ ] A session another Mac runs (a copy, X72) is refused: `… runs on another Mac; restore it there`. Implemented, no test yet (needs two linked hosts).

### Environment and skill

- [x] Every terminal and structured agent moonlet starts gets `MOONLET_SOCK` and `MOONLET_BIN` (the `moonlet` CLI next to `moonletd`) in its environment. Structured agents get `MOONLET_TERMINAL_ID` and `MOONLET_SESSION` as before.
- [x] `moonlet hooks install` (and the app's one-click hook install) also writes a `moonlet` skill to `~/.claude/skills/moonlet/SKILL.md` and `$CODEX_HOME/skills/moonlet/SKILL.md` (default `~/.codex`). `hooks uninstall` removes those two files, and `hooks status` reports whether each is installed.
- [x] The skill tells the agent to act only when `$MOONLET_SOCK` is set, to use `"$MOONLET_BIN"`, to hand work in another project to a new session instead of editing that project's files, and to write a self-contained prompt (what, why, where the related work is).

### App

- [x] When a session with a `spawned_by` appears that the app had not seen, it shows a toast "‹parent› started ‹child› in ‹project›" with **Go to**. It does not switch to the new session.
- [x] A session with a `spawned_by` shows "from ‹parent›" in its sidebar row tooltip, archived parents included. A parent that is no longer in the list shows "from a removed session".

## UI

- **Toast:** the usual info toast, top right, with a **Go to** action that opens the new session.
- **Sidebar:** no new row elements; the row's tooltip gets a "from ‹parent›" line.

## Protocol and RPCs

- `session.create` takes an optional `spawned_by: TerminalId`.
- `Session` gets an optional `spawned_by: String` (the parent session id). Old state files load with `None`.
- No new methods: `moonlet session ls/wait/read/send` use `session.list`, `terminal.list`, `chat.state` and `chat.send`. `moonlet session archive` uses `session.archive`, which unproven local callers reach since 2026-12-11. `moonlet session restore` uses `session.unarchive`, which they reach since 2026-12-21.

## Data and config

- `state.json`: `spawned_by` on sessions.
- `~/.claude/skills/moonlet/SKILL.md` and `$CODEX_HOME/skills/moonlet/SKILL.md`, written by hook install.

## Security considerations

- The socket is private to the user (S1), so only the user's own processes can create sessions; an agent could already run any command as the user.
- The mode cap stops an agent from starting a more permissive agent by accident or because a prompt asked it to. It is not a hard boundary: an agent with shell access can still call `moonlet rpc session.create` without `spawned_by`. It does not need one to get around a cap either, since it can already run `claude` itself.
- The parent cannot answer the new session's permission prompts through the CLI; they reach the user through the approval inbox (A5).
- The prompt is passed to `session.create` as JSON and to the agent through `chat.send`, never through a shell.
- `moonlet session archive` guards against mistakes, not against a hostile process: any process of the user can already remove a worktree with git. Its own session is found from the caller's processes, so a caller started outside moonlet's terminals (another terminal app, `setsid`) is not refused its own session; it is still refused a busy session and one with work only in its folder. The check and the archive are not one step: a file written in the moment between them goes with the folder, as with archive-on-merge (X116). The branch is never deleted, so committed work stays: an archive-on-merge plan made before the agent's archive and run after it removes nothing more, since archiving an archived session again never deletes its branch nor changes what Restore brings back (`session.rs` › `archiving_an_archived_session_again_keeps_its_branch_and_its_tabs`). A submodule's changes count as work in its folder even when git config ignores the submodule (`git.rs` › `a_changed_submodule_is_unpushed_work_even_when_ignored`).
- `moonlet session restore` checks that the session is archived and then restores it, in two steps. Two restores of the same session at the same moment can both pass the check; the second then finds no tabs left to restore and opens one new tab in the live session. Nothing is lost.

## Out of scope

- Reporting back automatically: the new session does not post its result into the parent's chat. The parent uses `wait` and `read`.
- Adding a project that moonlet does not know yet.
- Answering permission prompts or interrupting the agent from the CLI.
- Agents in the terminal UI (not structured): `session new` can start them (`--tui` is not exposed), but `wait`, `read` and `send` work only with structured agents.

## Test plan

- `moonlet-core` `session.rs`: `spawned_by` recorded; unknown terminal rejected; mode inherited from a parent chat; a more permissive mode rejected; no `spawned_by` unchanged; the mode order; the agent picked without `agent` (repo default, parent's, Claude, `none`); model and effort inherited from a parent chat of the same agent.
- `moonlet-cli/tests`: `moonlet session new` without `--agent` from an agent's terminal starts an agent that `wait` and `read` follow.
- `moonlet-cli` unit tests: project matching (id, path, name, none, several); picking the agent terminal of a session; the reply `read` prints; when `wait` stops.
- `moonlet-cli/tests`: `moonlet session new` against a real daemon records the parent and prints the session; a terminal sees `MOONLET_BIN` and `MOONLET_SOCK`.
- `moonlet-core` `hooks.rs`: install writes both skills, uninstall removes them, status reports them.
- `apps/desktop/src/lib/spawned.test.ts`: which sessions get a toast (new and spawned only, not on the first load), the toast text, the "from" line.
- `e2e/specs/agent-opens-session.e2e.ts`: `moonlet session new` run as the fixture session's agent shows the toast and the "from" tooltip, keeps the current session selected, and **Go to** opens the new one.

## Open questions

- None.
