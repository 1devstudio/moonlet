# X127 — Teammates

- **Status:** draft
- **Priority / phase:** P1 · phase 1 of 4
- **PRD refs:** none
- **Related ADRs:** none
- **Design:** team (session design; phone pages in team-on-the-phone)

## Summary

A teammate is a long-lived agent that belongs to a workspace, not to a project. It has a name, a role and standing instructions, and one chat that never ends. The user asks it things ("what is in Testing today?", "pick up ACME-212"), and it answers from the boards and gets the work done by starting sessions in the projects it may work in. A teammate never edits code itself: it delegates to sessions and follows them. It writes files only in its own folder and in the folders the user gives it.

This spec covers phase 1: hiring, changing and letting go of a teammate, its chat, and delegation to sessions within its projects. Later phases are listed under Out of scope.

## User journey

1. In the sidebar the user clicks **+** beside **Team** and fills in the Hire dialog: name, role, instructions, model, and the projects the teammate may work in.
2. The teammate appears under **Team**. Clicking it opens its chat.
3. The user writes "Start a session in storefront to fix the search bug". The teammate starts the session with `moonlet session new`, and reports back in the chat.
4. The session's row in the sidebar carries the teammate's mark, and its header says who started it.
5. The user changes the teammate's projects or instructions in its Profile, pauses it, or lets it go.

## Behaviour and acceptance criteria

Teammates

- [ ] `team.hire` with a name, a role and a workspace returns the teammate, and `team.list` then lists it.
- [ ] A name that is empty, or already used by a teammate of the same workspace, is refused.
- [ ] A workspace or a project that does not exist is refused.
- [ ] `team.update` changes the name, role, instructions, colour, model, mode, projects and paused state, each only when given.
- [ ] `team.let_go` removes the teammate from `team.list`. The sessions it started stay, as the user's.
- [ ] Each of the three changes sends `team.changed` to every connected app.
- [ ] Teammates outlive a daemon restart.
- [ ] Deleting or merging away a workspace lets go of its teammates.

Chat

- [ ] `team.chat` on a teammate with no chat starts one in the teammate's folder and returns its id; a second call returns the same chat.
- [ ] The chat's first prompt holds the teammate's name, role, standing instructions and the names of its projects.
- [ ] The first prompt tells the teammate to ask the user with `AskUserQuestion`, never as a question in its reply, so the question stays open in the chat until the user answers, whatever messages arrive after it. (`a_teammate_asks_the_user_with_the_question_tool` in `moonlet-core/src/team.rs`)
- [ ] The chat's settings allow the `session`, `project` and `task` commands of moonlet's own binary, reading the web (`WebFetch`, `WebSearch`), and editing files in the teammate's own folder.
- [ ] The chat's settings deny editing in every folder of code on the host: each project's folder and the folder of the sessions' worktrees, by the path given and by its real path.
- [ ] The chat runs in the mode the user picked for it, whatever mode the teammate's sessions run in. With none picked it runs in Manual: it asks before anything its rules do not allow.
- [ ] Each folder the user gave the teammate is allowed for editing and added to the chat's directories, and the first prompt names it. A folder of code the user gave it a folder in is not denied; a folder of code that lies inside a folder it was given stays denied.
- [ ] In its own folder and in each folder it was given, the chat's settings deny editing what Claude reads its rules from: `.claude/`, `CLAUDE.md`, `CLAUDE.local.md` and `.mcp.json`, at any depth and in any letter case.
- [ ] A folder of code stays denied when a folder the teammate was given holds it, whatever other folder it was given inside that code.
- [ ] `team.update` refuses an unknown chat mode ("unknown permission mode: <mode>"), a path that is not a folder ("not a folder: <path>"), a folder that holds the user's home folder ("<path> holds your home folder: pick a folder inside it"), a folder in moonlet's own ("<path> is moonlet's own folder"), and a folder that holds a project's folder or the sessions' worktrees, compared without letter case ("<path> holds <folder>: give a folder beside it or inside it"). Also refused: a folder that is, or lies in, a `.claude` folder ("<path> is a folder Claude reads its rules from"), a folder whose path has a character a rule reads as a pattern ("<path> has a character a rule cannot name: give a folder with a plainer name"), and a chat mode other than the three offered ("a teammate's chat runs in manual, acceptEdits or auto"). A folder is saved by its real path, once. A folder saved before is kept as it is, though it is gone from the disk.
- [ ] A project added on this host is closed to every teammate's chat from the chat's next message, also when it lies in a folder a teammate was given before.
- [ ] Each connector (MCP server) the user gave the teammate is allowed by a rule for every tool of that server, named as Claude names it (`mcp__<server>__*`, the server with every character but letters, digits, `_` and `-` as `_`), and the first prompt names the connectors. An empty name, a name of several lines, and a name that is a rule itself are refused.
- [ ] A paused teammate reads no board, from its chat or from a session it started: `team.tasks` is refused with "<name> is paused".
- [ ] A change to the chat's mode, folders or connectors is saved only when the running chat can take it: otherwise `team.update` fails with "<name>'s chat cannot take the change, so nothing was saved", so a connector is never taken away in the settings alone.
- [ ] `chat.settings` with a mode, on a teammate's chat, saves the mode as the teammate's chat mode under the same check; `chat.add_dir` on a teammate's chat is refused with "give <name> a folder in its Profile".
- [ ] A changed chat mode or folder list reaches a chat that already runs: it counts from the chat's next message.
- [ ] A `moonlet` command run by a process the chat's agent started is the teammate's, whatever terminal it names and when it names none: `project ls` lists the teammate's projects only, and `session new` keeps to them.
- [x] A teammate's processes reach only its own workspace and the sessions of its workspace's projects it may work in, on every method that names a session, a project or a workspace, not only `session.create` (security review, 2026-12-04). A process counts as the teammate's when its chat, or a session the teammate started, is among its parents. `session.list` and `terminal.list` leave out the rest. On another project's session or project, these refuse with "<name> may not work in <project>": `chat.send`, `chat.state`, `terminal.write`, `terminal.read_list`, `terminal.read`, `terminal.create`, `session.processes`, `session.kill_processes`, `exec.run`, `exec.route`, `cloud.up`, `design.create` with a `session`, `design.check` of a session's design, `design.system.create` from a project's code, `design.system.sync` of a system made from one, and `artifact.read` of a session's plan. `cloud.down` is refused ("<name> does not stop cloud machines"). On another workspace, the `design.*` methods (`design.check` by its `design` too), `artifact.list`, `artifact.search` and `artifact.read` refuse with "<name> works only in its own workspace". The shared library (X95) is open to read (`design.systems`, `design.list`, the artifact reads), not to change; `design.snap` saves a screenshot there, so it is not a read. A terminal outside every session, other than the teammate's own chat, refuses with "<name> reaches only its own chat and the sessions of its projects". A session the teammate starts, and the session design its agent makes there, are the teammate's own. The app and other processes are not held to this. (`session_e2e.rs` › `a_teammate_reaches_only_its_workspace_and_the_sessions_of_its_projects`)
- [ ] Pausing a teammate stops the turn its chat is in, and drops the messages queued behind it.
- [ ] A message to a teammate's chat from a local process that is not the app is refused with "only you message <name>".
- [ ] A paused teammate's chat refuses a new message with "<name> is paused", and a paused teammate starts no session.

Delegation

- [ ] A session a teammate's chat starts carries the teammate's id in `teammate`, and is its workspace's.
- [ ] It runs in the teammate's mode when none is asked for, and never in a more permissive one.
- [ ] A teammate's chat starting a session in a project outside its projects is refused, naming the project.
- [ ] A teammate with no project limit (`all_projects`) may start a session in any project of its workspace, and in no other workspace's.
- [ ] A project named for a teammate must be in the teammate's workspace.
- [ ] A session a teammate started asks under the teammate's limits too: the sessions it starts keep to the teammate's projects, carry the teammate, and are refused while the teammate is paused. Once the teammate is let go, they are the user's.
- [ ] `moonlet project ls` run from a teammate's chat lists only the projects the teammate may work in.

Boards

- [ ] `moonlet task ls` from a teammate's chat, or from a session's terminal, prints each board of that workspace with its columns and its tasks: key, state, assignees and title. `--board <name>` prints one board, `--json` the whole snapshot.
- [ ] With no board shared for the workspace it says to open Tasks in moonlet on the Mac; outside a moonlet terminal it says where it runs.
- [ ] `moonlet task comments <key>` from a teammate's chat prints the task's comments.
- [ ] `moonlet task move <key> <column>` and `moonlet task comment <key> <text>` wait for the user to allow each change until the teammate's Board changes are allowed (X132). Then the app makes the change, as it does for a phone (X76). A column is named without regard to case; one the board does not have is refused, listing the board's columns.
- [ ] Any other request, a paused teammate's, one from a terminal that is no teammate's chat, one without the chat's own secret, and one from a process the chat's agent did not start are refused.

Sidebar (pages of the `team` design)

- [ ] `empty`: a workspace with no teammate shows **Team** with the **+** button and no rows. (The page's centre card with role buttons is not built in this phase.)
- [ ] `index`: teammates are listed in the order hired, each with its mark (its initial on its colour), name and role.
- [ ] `index`: a teammate's row ends with one icon: working dots while its chat runs a turn, a question bubble when it waits for an answer (m49), a pause icon when paused, a coin at the daily limit. A resting teammate's row ends with no icon.
- [ ] `hire`: Hire is disabled until the name and the role are filled in; the projects field (m355, m356) is a dropdown listing the workspace's projects, with "All projects" picked at first. The dialog also picks the permission mode of the teammate's sessions, Accept edits at first, whatever role is picked.
- [ ] `hire`: the eight roles (m305) each fill in the role and what the teammate does; Blank leaves both to the user. A new teammate's mark takes the next of the five colours.
- [ ] `index`: the teammate's page header (m136) shows its mark, name, and "<role> · <workspace> workspace · <projects>", with Pause and, under More, Let go. `paused`: Pause reads Resume.
- [ ] `session`: a session a teammate started shows the teammate's mark on its row (m90) and a bar "Started by <name>" over its chat (m150) with "Open <name>". Once the teammate is let go, neither shows.
- [ ] UI text names the teammate, and never uses a pronoun for it.
- [ ] The sidebar marks one row: while a teammate's page shows, its row and no session's row; opening a session marks that session only. (`sidebar.test.ts` › `sessionRowSelected`, `team.e2e.ts`)

Profile (page `index--profile`)

- [ ] The teammate's page shows its Profile beside the chat; the header's **Profile** button hides and shows it.
- [ ] Name, Role and "What <name> does" are saved when the user leaves the field. An unchanged field saves nothing, and an emptied name or role goes back to what it was.
- [ ] Projects shows a switch for each project of the workspace, on where the teammate may work. Turning one saves the list in the workspace's order.
- [ ] **New projects** on gives every project of the workspace, and those added later: the project switches are then on and cannot be turned. Turned off, the teammate keeps the projects there now.
- [ ] "Permission mode of <name>'s sessions" changes the mode the teammate's sessions run in at most. A teammate hired with no mode shows Manual.
- [ ] **Board changes** turns the teammate's task changes on and off.
- [ ] "Mode of <name>'s chat" offers Manual, Accept edits and Auto, shows Manual until the user picks another, and says below what the picked mode lets the teammate do unasked.
- [ ] **Connectors** lists the MCP servers of the teammate's chat, each with a switch: on, the chat uses that connector's tools without asking. A connector given before that the chat no longer lists stays, on, marked "Not in this chat now". For two seconds after the chat was asked what it lists, a given connector is marked "Asking <name>'s chat" and an empty list says "Asking <name>'s chat for its connectors."; a chat that does not answer (its agent rests) then shows "Not in this chat now" and "<name>'s chat lists none now."
- [ ] "Folders <name> may write to" lists the folders, each with **Remove**. A path typed in the field is added by **Add** or Enter; an empty path, or a folder already listed, adds nothing.
- [ ] A change shows at once, so a second one made before the daemon answers builds on the first. One the daemon refuses (a name already taken) is undone, and the field shows the saved value again.
- [ ] **Let go** lets the teammate go, as More › Let go does.

### On the account log (Step 2)

Step 2 (1DE-79) makes the team the same on every host. Its first part adds three record kinds to the account log (X68) in `moonlet-core`, with their readers, their gate and their setters. Its second part, "Team sync" below, reads them for a workspace once the central host turns team sync on for it. Writing a synced team from the `team.*` methods comes next, and the central host's confirmation of a moved home after that. Tests are in `moonlet-core` `session/account.rs`.

- [x] `teammate`, by teammate id, holds `workspace`, `name`, `role`, `instructions`, `color`, `model`, `effort`, `reports_to`, `hired_at` and `paused_at`. Every member's change counts, and per field the latest stamp wins: two fields changed on two Macs are both kept. (`a_teammate_hired_on_one_mac_is_listed_on_every_mac_with_its_home`, `two_fields_changed_on_two_macs_are_both_kept_and_of_one_field_the_later_wins`)
- [x] `teammate_access`, by teammate id, holds `home`, `mode`, `chat_mode`, `projects`, `all_projects`, `connectors`, `board_changes`, `approves_sessions`, `edits_team`, `max_sessions`, `spend_per_day` and `resumed_at`: what widens what a teammate may reach or spend. It acts as a permission (X89), but counts only from the teammate's home and the central host. A change from any other member counts on no host, its own included. It is never asked of the central host. (`a_spend_limit_from_a_member_that_is_not_the_home_counts_on_no_mac_not_even_its_own`, `a_teammates_access_is_set_only_on_its_home_or_the_central_host`)
- [x] Before the central host writes its referee record, a teammate's access counts from its home alone, never from every member as older permissions did. When the central host starts to referee, it makes no member's access change its own. (`before_the_central_host_referees_only_the_home_hosts_access_changes_count`, `an_access_change_a_member_made_before_the_referee_counts_nowhere_after_it`)
- [x] `routine`, by routine id, holds `teammate`, `name`, `on`, `when`, `text`, `working_days` and `since`: one record a routine, so two Macs editing two routines of one teammate both keep theirs. Every member's change counts. When a routine last ran stays each host's own. A teammate lists at most 20 routines, those whose first name is oldest, and is marked when more exist. A delete removes a routine for good. (`routines_are_records_of_their_own_fixed_to_their_teammate_and_twenty_at_most`)
- [x] A routine's id comes from `new_routine_id`, which no other member makes. Routines kept before Step 2 have ids `r<n>` counted per host, so two hosts can hold the same one: the switch gives them new ids. (`routines_are_records_of_their_own_fixed_to_their_teammate_and_twenty_at_most`)
- [x] **The home.** A teammate's home is the worker id of the host that runs its chat. The first home is the host that hired it, naming itself; a first home that names another host never counts. A stamp is its author's word, so of two hosts that each name themselves the first home, neither counts: a member cannot become a home by dating its claim before the hire, and the teammate then has no home until the central host names one. After the hire, a home changes only by the central host. A home names a member, a worker id that owns a log in the account; a cloud machine never writes one (X63), so a home naming a worker with no log never counts, not even from the central host. (`a_teammates_home_is_the_host_that_hired_it_and_only_the_central_host_moves_it`, `a_home_naming_a_worker_with_no_log_in_the_account_never_counts`, `a_home_a_member_claims_with_an_older_stamp_makes_it_no_home`)
- [x] A teammate's workspace is fixed at its hire: the reader takes the oldest `workspace`, and the setter refuses a change. A routine's teammate is fixed the same way when it is made. (`a_teammates_workspace_is_fixed_at_its_hire`, `routines_are_records_of_their_own_fixed_to_their_teammate_and_twenty_at_most`)
- [x] **Pausing.** Any member pauses a teammate (`paused_at`). Resuming turns its spending back on, so it is an access change (`resumed_at`), from its home or the central host. The teammate is paused while its latest pause is later than its resume. The latest pause is the latest `paused_at` any member wrote, none dated after its own change, so no member takes a pause back by writing an older one. A pause and a resume each land after the latest of the other, though it was dated ahead, so neither can make the next one count for nothing. (`any_member_pauses_a_teammate_and_only_its_home_or_the_central_host_resumes_it`, `a_member_cannot_take_a_pause_back_by_writing_an_older_one`)
- [x] **Let go** is a delete of the `teammate` record, final on every host, even against a later edit on another. Its access and its routines are then not listed. (`a_teammate_let_go_on_one_mac_is_gone_everywhere_with_its_access_and_routines`)
- [x] **Projects** are named by identity key, `<origin>|<root>`, as heavy approvals and sections are, never by a host's project id. A project without a root commit is its host's alone and stays off the log: a teammate reaches it only through `all_projects`. The switch maps the keys to each host's own projects. (`a_teammate_hired_on_one_mac_is_listed_on_every_mac_with_its_home`)
- [x] **Reports to** is a plain field. It only shows who reports to whom: the team list (`team_roster`, `session.rs`) and the app's header and line (`apps/desktop/src/lib/team.ts`) show the manager's name; asking and answering (`Team::ask`, `Team::answer`, `team.rs`) never look at it; a teammate approves its own sessions' requests by its own `approves_sessions`; and X141 already counts it among the fields that change only a teammate's words and looks. A manager that is not listed, of another workspace, or the teammate itself reads as the user. (`a_teammates_manager_is_a_plain_field_every_members_change_counts_for`, `a_manager_that_was_let_go_reads_as_the_user`)
- [x] Each value is checked by the rules the team applies today: a name and a role not empty once trimmed, a colour of the five, a model and an effort as agents take them, a permission mode, a chat mode of the three, connectors as `team.update` keeps them, `max_sessions` up to 50 and `spend_per_day` a number of dollars (zero is no limit for both), and a routine's name of 60 characters, text of 4,000 and `when` of the three shapes. No length rule exists for a teammate's name, role or instructions, and none is added. A value that does not fit is refused by the setter, and reads as never set from the log. A teammate with no fitting `workspace`, `name` or `role` is not listed; a routine with no fitting `name`, `when` or `text` is not listed. A limit never set is the hire's: 4 sessions, $20 a day. (`a_team_value_that_does_not_fit_reads_as_never_set`)
- [x] Two teammates with one name in a workspace, in any case, hired on two Macs while apart, are both listed and marked as a pair (`same_name`); nothing renames them. (`two_teammates_with_one_name_in_a_workspace_are_both_listed_and_marked`)
- [x] The setters (`hire_on_log`, `update_teammate_on_log`, `pause_on_log`, `resume_on_log`, `let_go_on_log`, `set_routine_on_log`, `delete_routine_on_log`) check every value before they write anything, write only what differs from what counts, and send the changes on. A hire writes `teammate` and `teammate_access` in one batch, with `hired_at` and this host as its home. An access field set on a host that is neither the home nor the central host is refused, naming those that can set it. (`a_teammate_hired_on_one_mac_is_listed_on_every_mac_with_its_home`, `a_teammates_access_is_set_only_on_its_home_or_the_central_host`)

### Team sync (Step 2)

The central host turns team sync on per workspace. While it is on, the workspace's team is the account log's, the same on every host. Tests are in `moonlet-core` `session/team_sync.rs` unless named otherwise.

- [x] **The switch** is a record of its own, `team_sync`, by workspace id, with `enabled`. Only the central host's change counts, not before it referees; a member's, through its app or written into its log, counts nowhere. Off is `enabled: false`, never a delete. It is not the wiki's switch: turning team files on never turns team sync on. (`team_sync_is_turned_on_and_off_by_the_central_host_alone` in `session/account.rs`)
- [x] `team.set_sync { workspace, enabled }` → `true` sets it, from the moonlet app on the central host or a paired Mac's app only: never the CLI or a teammate's chat, a phone, a Mac's daemon over its worker link, or a cloud machine. (`team_sync_is_the_moonlet_apps_alone` in `moonletd/tests/account.rs`, `a_cloud_machine_never_sets_team_files_or_purges` in `moonletd/tests/cloud.rs`)
- [x] **The first write.** When team sync turns on for a workspace, each host writes its own teammates of it to the log, with itself as their home, their hire's time, their pause and their routines, once: no host ever writes another host's teammate first. A host writes its own as it starts, or as the switch reaches it, so one that was away or joins later writes its own then. Two with one name in any case are both kept and marked as a pair (`same_name` on `Teammate`); nothing renames them. (`each_host_writes_its_own_teammates_to_the_log_once_when_team_sync_turns_on`)
- [x] Routines numbered `r<n>` on each host get ids from `new_routine_id` at the first write; when one last ran stays on its host. (`routines_numbered_on_each_host_get_ids_of_their_own_on_the_first_write`)
- [x] **Projects** go on the log by identity key and come back as each host's own project with that key; a key a host has no project for is dropped there. A project without a first commit has no key, so the first write drops it from the teammate's projects, on its own host too, and logs one line saying so. (`projects_go_by_identity_key_and_come_back_as_each_hosts_own`)
- [x] **The roster** of a synced workspace is the log's: profile, access, home and routines, with what stays on each host: the teammate's secret, its write folders, its chat number, its asks, activity, queue and spend, when each routine last ran, and the nights. Other hosts have none of it. (`the_roster_from_the_log_keeps_what_stays_on_each_host`)
- [x] Reports set on two hosts that make a circle are both kept on the log; every host breaks the circle at its oldest teammate, which then reports to the user. (`a_circle_of_reports_made_on_two_hosts_is_broken_at_its_oldest_teammate`)
- [x] **Only the home runs a teammate:** its chat, its routines of all three kinds, its queued sessions and its nightly pass (the night copy of `MEMORY.md`, its `TEAM:` lines and the night's message). Another host lists it with its home (`home`, `home_name` on `Teammate`), refuses to start its chat with "<name> runs on <host>", and refuses a teammate's ask to it with the same words before keeping the ask. (`a_host_that_is_not_the_home_starts_no_chat_runs_no_routine_or_night_and_refuses_an_ask`)
- [x] A teammate with no home (its first home claimed by two members) runs nowhere, the host that hired it included: its chat is refused with "<name> has no home: ask the central host to name one". (`a_teammate_with_no_home_runs_nowhere`)
- [x] While team sync is on, `team.hire`, `team.update` and `team.let_go` for the workspace are refused, saying "team sync is on for this workspace, and this version of moonlet does not change a synced team yet", and change nothing. A workspace without team sync is as before. (`with_team_sync_on_the_team_is_not_changed_here_yet`)
- [x] **Turning it off** leaves each host, as its own again, the teammates it is the home of, which it changes as before; the others are no longer listed there, and their folders stay. (`turning_team_sync_off_leaves_each_host_the_teammates_it_is_the_home_of`)
- [x] **On again**, a host writes what it changed of the teammates it is the home of while it was off: the fields that differ from the log, a pause or a resume, its routines (one no longer there is deleted), and a let-go. Project keys it has no project for stay on the log. (`edits_made_while_team_sync_was_off_count_when_it_is_on_again`)
- [ ] An older moonlet in the account does not know `team_sync`: it keeps its own roster and never writes its teammates, until it is updated.

## UI

As drawn in the `team` design: `empty`, `hire`, `hire--projects-open`, `index`, `session`, `paused`. The Profile is a column beside the chat, not a tab: the Work, Routines and Memory tabs, the Profile's Reports to and Model fields and its per-board switches, the ask card, the limit card, the team overview, the Tasks marks, Take over, and the Hire dialog's Reports to and Model fields belong to later phases.

## Protocol and RPCs

- `team.list {}` → `Teammate[]`
- `team.hire { workspace, name, role, instructions?, color?, model?, effort?, mode?, project_ids?, all_projects? }` → `Teammate`
- `team.update { id, name?, role?, instructions?, color?, model?, effort?, mode?, project_ids?, all_projects?, paused? }` → `Teammate`
- `team.let_go { id }` → `{}`
- `team.chat { id }` → `{ chat }`: the teammate's chat, started when it has none
- `team.set_sync { workspace, enabled }` → `true`: team sync on or off for a workspace (Step 2), the central host's alone
- Event `team.changed {}`
- `Session.teammate`: the id of the teammate whose chat started the session.
- `team.tasks { terminal }` → `WorkspaceSnapshot[]`: the boards of the workspace the terminal belongs to.
- `team.task_request { terminal, token, action }` → the app's result; `action` is X76's `move`, `comment` or `comments`.
- `team.update` also takes `board_changes`, `chat_mode`, `write_dirs` and `connectors` (each list whole).
- CLI: `moonlet task ls [--board <name>] [--json]`, `moonlet task move <key> <column>`, `moonlet task comment <key> <text>`, `moonlet task comments <key>`, `moonlet task create <title>` (X145).
- `session.create { spawned_by }` (X22): when the terminal is a teammate's chat, the teammate's limits apply.
- `project.list { terminal? }`: for a teammate's chat, only the projects the teammate may work in. `moonlet project ls` and `moonlet session new` send the caller's terminal.
- For `session.create`, `project.list`, `team.tasks` and the session, chat, terminal, heavy-command, design and artifact methods a local process may call, the daemon finds the caller's own terminal from its process: the chat or terminal whose agent or shell is among the caller's parents. That one counts over the terminal the request names.

`Teammate`: `id`, `workspace`, `name`, `role`, `instructions`, `color`, `model`, `effort`, `mode`, `project_ids`, `all_projects`, `paused`, `board_changes`, `chat_mode`, `write_dirs`, `chat`, `hired_at`; with team sync on, `home`, `home_name` and `same_name`.

## Data and config

- `team.json` beside `state.json`: the teammates of this host, and each one's secret. It is written whole on each change, readable by the user only. For a workspace with team sync on, its rows are the account log's with what stays on this host (`synced`), and it keeps the teammates let go while team sync was off (`gone`) until it is on again.
- `MOONLET_TEAMMATE_TOKEN` in a teammate's chat: its secret.
- `<moonlet home>/team/<teammate id>/`: the teammate's folder, where its chat runs. It holds no repository.

## Security considerations

- A teammate's reach is its project list, checked by the daemon on `session.create`, not by the prompt. The daemon knows the teammate by the terminal of its chat, which the daemon itself recorded.
- A session a teammate starts runs in a mode no more permissive than the teammate's own (as X22 does for a parent session).
- The chat's settings deny editing in the folders of code, so a teammate cannot change code outside a session with the editing tools. A deny rule beats every allow rule, so no mode lifts it. A folder of code the user gives the teammate as a folder to write in is the user's own exception.
- The chat runs in its own folder, so a settings file there would be read at its next start. Editing Claude's own files (`.claude/`, `CLAUDE.md`, `CLAUDE.local.md`, `.mcp.json`) is denied in every folder the chat writes in, so a teammate cannot give itself hooks, rules or MCP servers with the editing tools.
- A folder that holds code is not given to a teammate: the rule allowing it would cover the code, and the rule denying the code names one letter case while the Mac's disk takes any. So no allow rule covers a folder of code unless the user gave that folder, or one inside it, by name.
- The folders a teammate may write in are the user's choice, and two kinds are refused: one that holds the user's home folder, where agent settings and shell profiles live, and moonlet's own, where `team.json` and the approvals live. A file written there would change what an agent may do.
- A connector given to a teammate is allowed whole: every tool of that server, the ones that change things too. The Profile says so. A tool of a connector not given asks first.
- The mode of the chat is the user's choice, as for a session. In Manual and Accept edits a command that is not allowed asks first. In Auto the chat decides alone what is safe to run, and a shell command it runs can write outside its folders: the editing rules bind the editing tools, not the shell. Auto trusts the teammate as it trusts a session in Auto.
- A teammate's instructions are the user's own text and go into the prompt as written.
- The daemon knows a teammate's command by its process, not by the terminal it names: a `moonlet` command the chat's agent started is the teammate's even when it names another terminal or none, so no mode lets a teammate skip its project limit that way. A process whose parents have all ended is no longer known as the teammate's: a background job that outlives the shell that started it, or a double fork. Such a command is not one of the allowed `moonlet` commands, so in Manual and Accept edits it asks first; in Auto it is left to the mode. This is as far as a process check goes for one user's processes.
- Changing a task acts as the user on the tracker. It is off for each teammate until the user turns on its Board changes, and the request must carry the secret the daemon gave that chat, and come from a process the chat's agent started (the daemon follows the caller's parents up to that agent). Naming the chat's terminal is not enough, and neither is the secret, which sits in `team.json` and the chat's environment where another agent of the same user could read it.
- The chat runs its allowed `moonlet` commands without asking, so whoever may message it may make it change tasks. Only the app and the phone may: `chat.send` from any other local process is refused for a teammate's chat.
- Known gaps, as in X22: `moonlet session read` and `send` reach any session of the host, not only those in the teammate's projects, and for a caller that no chat or terminal started, the terminal a `session.create` or a `team.tasks` names is not proven, so a process of the same user can read the board of another workspace of this host.

## Out of scope

- Teammate asks teammate (`moonlet team ask`), the Work tab, Reports to and Take over: X131.
- Routines, limits on sessions and spend, and board changes that ask first: X132.
- Memory (`MEMORY.md`, `TEAM.md`, the daily log, the night): X133.
- The phone pages, the team overview and the marks on task cards: X134.
- A changed name, role or instructions reaching a chat that already runs: they count from the teammate's next chat.
- Changing a synced team from the `team.*` methods, and a running chat taking a change made on another host: the next part of Step 2.
- Session labels and the pinned section, which have their own designs.

## Test plan

- Unit (`moonlet-core/src/team.rs`): hire, update, let go, the refusals, reload from the file, `may_work_in`.
- Unit (`moonlet-core/src/team.rs`): the first prompt and the settings of a teammate's chat, as literals; its mode and its write folders in the launch.
- Unit (`moonlet-core/src/session.rs`): the refusals of a chat mode and of a write folder, and a running chat taking a change.
- Connectors: `a_teammate_uses_the_connectors_it_was_given_without_asking` (`moonlet-core/src/team.rs`), `a_connector_is_not_taken_away_when_the_chat_cannot_get_its_new_rules` (`moonlet-core/src/session.rs`); in `apps/desktop/src/lib/team.test.ts` "lists the chat's connectors with the ones the teammate uses unasked turned on", "does not say what a chat has before the chat answered", "stops saying it asks a chat that does not answer" and "turns a connector on and off".
- A paused teammate reading no board, from its chat or a session of its: `a_teammates_chat_is_manual_and_its_sessions_run_in_its_mode_at_most` (`moonlet-core/src/session.rs`).
- Daemon (`moonletd/tests/team.rs`): the chat mode and write folders saved over a restart.
- CLI (`tests/session_e2e.rs`): a command from the chat's process tree is the teammate's, whatever terminal it names.
- Daemon (`moonletd/tests/team.rs`): the RPCs, `team.changed`, and a restart.
- Daemon (`moonletd/tests/daemon.rs`): a teammate reads the board, and changes a task only with Board changes on and its secret.
- CLI (`moonlet-cli/src/task.rs`, `tests/session_e2e.rs`): the listing, finding a task by key, and `moonlet task ls` from a session.
- Unit (`moonlet-core/src/session.rs`): the chat starts once in the teammate's folder; a session from it carries `teammate`; a project outside the list, and a paused teammate, are refused; hiring checks the workspace and projects; a deleted workspace takes its teammates.
- Desktop (`apps/desktop/src/lib/team.test.ts`): the rows of the Team section, the row's end icon, whether Hire may be pressed, the roles and colours, who started a session, the header's line.
- Desktop (`apps/desktop/src/lib/team.test.ts`): the Profile's project switches, turning one, New projects on and off, what leaving a field saves.
- Desktop (`apps/desktop/src/lib/team.test.ts`): the chat's modes and the line under each, adding and removing a write folder.
- e2e (`apps/desktop/e2e/specs/team.e2e.ts`): hire a teammate, see it in the sidebar and on its page, change its role, projects, Board changes, chat mode and write folders in the Profile, pause it, let it go.

## Open questions

- A folder of code whose path has a character a rule reads as a pattern (`[`, `(`, `*`) may not be matched by its deny rule. No allow rule covers it either, since such a folder is not given and a folder that holds it is refused.


- Should the teammate's chat run on the host that hired it only, or move with the workspace? Phase 1 keeps it on the host that hired it.
