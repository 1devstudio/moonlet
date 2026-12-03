# X5: Workspaces, projects and sessions (Conductor model)

- **Status:** implemented
- **Priority / phase:** P1 · phase 3
- **Related:** [ADR 0005](../adr/0005-workspace-project-session-terminal.md), [glossary](../../CONTEXT.md). Replaces the "workspace = task" model of [A4](A4-new-workspace.md).
- **References:** Conductor screenshots the user provided on 2026-10-03 (sidebar menu, new-session composer).
- **Superseded in part by:** [X54](X54-new-session-composer.md) — the composer's layout, and what a picked issue or PR adds: an attachment sent with the first message instead of a filled prompt.

## Summary

The sidebar shows one or more **workspaces**, each a collapsible block holding **projects** (repo folders on disk). Each project lists its **sessions**, every one an isolated git worktree. "+" on a project opens a Conductor-style composer: you describe the task, pick the agent and model, and Create. The session name and branch come from the prompt.

## Sidebar

- Each workspace block has:
  - a header (name, chevron to collapse, `⋯` menu);
  - its projects, each with a `+` and its sessions below;
  - a context menu on each project header: **Project settings…** and **Remove from <workspace>**. Removing a project that another workspace also holds only detaches it here. Removing it from its last workspace asks first, then removes it from moonlet (the folder on disk stays). This is refused while the project has unarchived sessions;
  - collapse state remembered per workspace.
- The workspace `⋯` menu:
  - **Group by:** Project (default), Status, or None.
  - **Filter by project:** a checklist of the workspace's projects.
  - **Sort by:** Recent activity (default), Created, or Name. Recent activity puts sessions whose agent is working or needs input first, then the rest by their latest output. A structured agent's output is what its chat shows (not a new model, effort or mode). Clients hear of a terminal's output time about every 10 seconds while it prints, and its last output before a quiet spell reaches them too.
  - **New section…:** a named group; rows get "Move to section".
  - **Add project…:** a folder picker or an existing project.
  - Rename and Delete workspace (deleting only removes the grouping; projects and sessions remain).
- A "New workspace" entry at the bottom of the workspace list.
- **Session row:** a branch icon coloured by the branch's PR state (green when open, red when closed, muted with no PR), the title, and the diffstat (`+5.5k −41`, using k for thousands). A merged PR shows a purple merge glyph in place of the diffstat, and the row's icon becomes the agent's state dot (a grey idle dot when no agent runs); `creating` and the needs-input icon (X119) show before the merge glyph. The agent state still shows as a dot when an agent is working, blocked, done or failed. Double-click renames; the context menu has Move to section and Archive. Rows can be dragged onto a section to file them, or back onto their own project (or a status/flat group) to unfile them. Drop targets highlight; Tauri's window file-drop is disabled so HTML drag and drop works.

## Composer (new session)

The composer's layout and source picks are now X54's: a header with the project, the task and the source picker, a branch row, and attachments above the prompt. The rest of this section still holds.

- Opened by `+` on a project, ⇧⌘N, or the palette. It is a large dialog:
  - **Header:** the project picker (`name ⌄`) and `⋯`, which holds "Start from branch…", "Use existing branch…" and "Base branch". On the right is a source picker to start from a branch or PR (`git.branches` / `gh pr list`); either checks out that branch (X54).
  - **Body:** a textarea, "What do you want to work on?" (optional).
  - **Footer:** the agent/model picker on the left (`Sonnet 5.5 High ⌄`: agent, model alias, effort), and on the right `+` (attach files: adds paths to the prompt) and **Create ↵** (⌘↵, or ↵ in a single-line prompt).
- **On Create:**
  - The session name is the prompt's first line, trimmed to 48 characters, or "Untitled".
  - Unless a branch is given, the branch is `<prefix><slug>`, made unique: the project's `branch_prefix`, else the host's (X55).
  - The worktree is created and the setup script runs.
  - The agent starts with the chosen model and effort: Claude `--model <alias> --effort <level> -n <name>`; Codex `-m <model> -c model_reasoning_effort=<level>`, checked against the Codex source (`utils/cli` shared options and config overrides).
  - The prompt becomes the agent's first message.
- The last used agent is remembered per project, and another agent's model and effort with it. Claude's model and effort start from the account's defaults every time since [X122](X122-session-defaults-across-the-account.md).

## Data and RPCs

- **Workspaces** (`workspace.*`):
  - `workspace.create {name}`
  - `workspace.list`
  - `workspace.update {id, name?, project_ids?, sections?, view?}`
  - `workspace.delete {id}`
  - `workspace.add_project {id, path}`, which adds the project if it is new and attaches it. A new project goes into that workspace only.
  - `workspace.remove_project {id, project_id}`, which detaches the project, and removes it from moonlet when no other workspace holds it (refused while it has unarchived sessions).
  - `view` holds group/sort/filter and is persisted.
- **Projects** (`project.*`): `add`, `list`, `remove`, `config`.
- **Sessions** (`session.*`): `create`, `list`, `archive`, `unarchive`, `update {name?, section?, layout?}`, `run`.
  - `session.create` takes `{project_id, prompt?, name?, agent?, model?, effort?, from?, branch?, existing_branch?, pr?, tui?, cols, rows}`. An issue or PR from the picker is an attachment sent in `prompt`, and names the session (X54). A `pr` session works on a local `moonlet/pr-<number>` branch, fetched from the PR head.
- **Terminals** (`terminal.*`): the old PTY `session.*` methods, renamed.
- **Migration:** see ADR 0005.

## Acceptance criteria

- [x] An existing `state.json` from before the rename loads with all projects and sessions under "My workspaces". Unit test `migrates_pre_rename_state`; also exercised live, where a running protocol-1 daemon was upgraded in place, its state migrated, and terminals re-linked to sessions.
- [x] Two workspaces can share a project. Collapse state is per workspace and per group. Test: `workspaces_share_projects_and_sections`.
- [x] A new project added to a workspace appears only in that workspace. Test: `new_project_added_to_a_workspace_lands_only_there`.
- [x] A project can be removed from a workspace from its header's context menu. A shared project is only detached; a project in its last workspace is removed from moonlet after a confirm, and stays while it has unarchived sessions. Tests: `removing_a_shared_project_detaches_it_from_one_workspace`, `removing_a_project_from_its_last_workspace_drops_it`, `a_project_with_live_sessions_stays_in_its_last_workspace`, `a_project_can_be_removed_from_a_workspace_over_rpc`, `projectRemoval` in `sidebar.test.ts`, and `workspace-projects.e2e.ts`.
- [x] Group, sort and filter work and are persisted in the workspace `view`. Tests: `sidebar.test.ts`.
- [x] Recent activity lists live agents first, then by latest output, in every row style. Tests: "puts live agents first by recent activity, working or needing input, then the rest by their last output" and "lists a task with a live agent first in the task sub-header layout, sessions without a task still last (X48)" in `sidebar.test.ts`, `output_tells_clients_the_terminals_activity_time`, `the_last_output_before_a_quiet_spell_reaches_clients`, `a_turn_moves_the_agents_activity_time`, `changing_a_chats_settings_leaves_its_activity_time`.
- [x] Sections: create one, move a session into it (context menu or drag), see it under that section in every group-by mode. Deleting a section returns its sessions to their project. Drag verified in the app with synthesized mouse events, both into a section and back out.
- [x] The composer creates a session from a prompt: name and branch derived, agent started with the selected model and effort (`names_and_agent_flags`), the prompt delivered. Verified in the app with "Terminal only".
- [x] Starting from a GitHub issue adds it as an attachment sent with the first message (X54). Starting from a PR fetches `pull/N/head` into its branch and uses it. These need `gh`; not exercised against a live repo here.
- [x] No real agent is started by tests.
