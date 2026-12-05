# X139 — A Linear board's project

- **Status:** implemented
- **Priority / phase:** P1 · phase 4
- **PRD refs:** X50 (boards), X52 (new issue from a column)
- **Related ADRs:** none

## Summary

A Linear board is built from a team (X50). Teams often run several Linear projects at once, and a board of the whole team mixes them. A Linear team board can now show one of the team's projects: step 2 of Add a board (and Board settings) has a **Project** picker, **All projects** or one project. The board keeps the team's workflow states as its columns, and an issue made from a column's `+` goes into the board's project.

## User journey

1. Add a board › Linear › pick the team `ENG`.
2. Step 2 (Issues) shows **Project**: **All projects**, then the team's projects by name. The user picks **Onboarding**.
3. The preview counts only Onboarding's issues. Columns, name and cards are set as before.
4. The board shows Onboarding's issues of team ENG. A `+` on a column makes an issue in Onboarding.
5. Later, Board settings › Issues can switch the board to another project or back to All projects.

## Behaviour and acceptance criteria

- [x] Step 2 of a Linear team board, in Add a board and in Board settings, has a **Project** picker: **All projects** first, then the team's projects by name. Completed and canceled projects are left out, except the one the board already shows. A project the board shows that Linear no longer lists stays in the picker as **Unknown project**, so the user can switch away from it. When Linear refuses the list, the picker keeps All projects and the board's own project, and says why. (`addBoard.test.ts` offers all projects first, then the team's open projects by name, keeps the board's own project even when it is finished or no longer listed; `linear.rs` a_teams_projects_with_their_status; `task-trackers.e2e.ts` adds a board of one Linear project of a team, says when Linear won't list them, shows only its issues, creates an issue in it, and switches back to All projects in Board settings (X139))
- [x] Other boards (Jira, GitHub, ClickUp) have no Project picker. (`addBoard.test.ts` offers a project only for a Linear team board)
- [x] A board with a project shows only that project's issues, in the sync and in step 2's preview. The label, assignee and finished filters and the active cycle still apply. (`linear.rs` a_boards_project_narrows_its_issues; `task-trackers.e2e.ts` adds a board of one Linear project of a team, says when Linear won't list them, shows only its issues, creates an issue in it, and switches back to All projects in Board settings (X139))
- [x] An issue made from a column's `+` on a board with a project goes into that project. (`linear.rs` a_new_issue_on_a_projects_board_goes_in_the_project; `task-trackers.e2e.ts` adds a board of one Linear project of a team, says when Linear won't list them, shows only its issues, creates an issue in it, and switches back to All projects in Board settings (X139))
- [x] A workspace can have a board of a team's whole and boards of its projects side by side, one per project. Saving a second board of the same team and project is refused, as X50 refuses any board whose origin the workspace already has: "This workspace already has a board of this project from Linear team ENG." In step 1 a team is marked Already added only when the workspace has its whole-team board. (`addBoard.test.ts` lets a workspace have a team's whole board and a board per project, but not the same project twice)
- [x] In Board settings, a project's board shows on its team's row in step 1, and learns from it whether the team has cycles. Picking that row again keeps the project. (`addBoard.test.ts` shows a project's board on its team's row in step 1, picks a project, or All projects again, keeping the team)
- [x] Changing the project in Board settings saves the board under a new id, as moving it to another workspace does; its filters and Assignee pick go with it. (`boards.test.ts` carries a board's own picks to its new id when Board settings save it under one; `task-trackers.e2e.ts` adds a board of one Linear project of a team, says when Linear won't list them, shows only its issues, creates an issue in it, and switches back to All projects in Board settings (X139))
- [x] The Sources dialog (Settings › Task trackers, X44) lists only boards of a whole team, and leaves a project's board as it is when the team's row is removed. (`boards.test.ts` leaves a project's board out of the Sources dialog, which keeps it when the team's row goes)
- [x] The project is saved in the board's origin in `trackers.toml`, by Linear's project id: `origin = { kind = "linear_team", team = "ENG", project = "<id>" }`. A board without one writes no `project`. (`config.rs` a_linear_boards_project_is_kept_in_its_origin)
- [x] Step 4's summary names the project: `Linear team ENG · Onboarding · …`. (`addBoard.test.ts` names the board's project in the summary)

## UI

Step 2, under the Labels field of a Linear board:

```
Project
[ All projects            ⌄ ]
```

A `select`, as Finished issues. While the projects load it shows only All projects (and the board's own project, named Unknown project until the list arrives).

## Protocol and RPCs

- New Tauri command `linear_team_projects(id, team)` → `[{ id, name, done }]`, `done` when the project's status type is `completed` or `canceled`.
- `tracker_board_tasks`' origin carries `project`; the Linear board query adds `project: { id: { eq: $project } }`.
- `tracker_create` takes `project`; Linear's `issueCreate` gets `projectId`.

## Data and config

`~/.moonlet/trackers.toml`, `[boards.origin]` of a `linear_team` board: optional `project`, a Linear project id. An older app reads such a board as the whole team's, and drops `project` when it next saves the file.

## Security considerations

The project id goes to Linear only as a GraphQL variable, never spliced into the query text.

## Out of scope

- Several projects on one board.
- A board built from a project across teams (columns would mix teams' workflow states).
- Find a task (X93) and "sessions start in" rules by project.

## Test plan

Rust unit tests in `linear.rs` and `config.rs`, Vitest in `addBoard.test.ts`, and the Linear board e2e in `task-trackers.e2e.ts`. The projects fixture is SCHEMA (Linear's GraphQL schema), like the other Linear board fixtures.

## Open questions

- None.
