# X134 — Team on the phone, the team overview and task marks

- **Status:** implemented
- **Priority / phase:** P1
- **PRD refs:** none
- **Related ADRs:** none
- **Design:** team-on-the-phone (session design), pages `index`, `chat`, `ask`, `work`, `routines`, `memory`, `hire`; team (session design), pages `team-overview`, `tasks`

## Summary

The phone shows a workspace's teammates (X127) above its sessions. A teammate's page has its chat, the sessions and asks it follows, its routines and limits, and its memory. What a teammate waits for the user to allow is answered from its chat or from the Inbox. On the Mac a team overview lists the whole team in one table, and a task's card on the board carries the mark of each teammate working on it.

## User journey

1. On the phone the user opens Sessions. Under **Team** are Mira and Quinn; Quinn's row ends with the needs-input dot.
2. The user opens Quinn. Above the chat a card asks "Move ACME-187 to Done?" with **Allow**, **Always** and **Deny**. The user taps **Allow**.
3. The user opens **Routines**, switches "Test what is ready" off and sets "Spend per day" to $50.
4. In **Memory** the user reads what the night changed in Quinn's `MEMORY.md` and taps **Undo**.
5. Back in Sessions the user taps **+** beside Team and hires a designer.
6. On the Mac the user presses the Team section's **Team overview**: four teammates, who works, who needs input, what each spent today.

## Behaviour and acceptance criteria

Phone: the Team section

- [ ] Sessions lists the teammates of the workspace shown, or of every one under All workspaces, on connected hosts, each host's in the order hired: mark, name, role, and what the teammate is doing (the needs-input dot, "Working", "Paused", "At the daily limit"; nothing while it rests). A workspace on several members of an account lists every member's.
- [ ] The section shows under the **All** chip with nothing searched. With a workspace shown on a connected host it has **+**, which opens the Hire sheet, and says "No teammates yet." when empty.
- [ ] A daemon from before this refuses a phone's `team.list`: the phone shows no Team section for that host.

Phone: a teammate's page

- [ ] The header has the teammate's mark, its name, "<role> · reports to <name or you>", and a button that pauses or resumes it. The tabs are **Chat**, **Work**, **Routines** and **Memory**; Chat carries a dot from another tab while a task change waits.
- [ ] **Chat** is the teammate's chat, started when it has none and it is not paused. A task change that waits (X132) is a card above it with how long it has waited ("Waiting 4 min") and **Allow**, **Always** and **Deny**. At the daily limit a card says so and offers the raise (X132). Under the chat a line says when the teammate is paused or stopped at its limit.
- [ ] **Work** has the summary line, **Stop all**, the sessions the teammate started (a tap opens one), and what it and its teammates asked each other (X131).
- [ ] **Routines** lists each routine with a switch; a tap opens it to edit or remove, and **New routine…** adds one of the three kinds (X132). **Limits** sets the sessions at once, the spend per day and whether task changes ask first.
- [ ] **Memory** lists the two files with their sizes, what the last night changed with **Undo**, the logs and the notes (X133). A tap opens a file to read. The phone does not edit memory.
- [ ] The Hire sheet picks a role from the templates, a name, whom the teammate reports to and what it does. The teammate may work in every project of the workspace.

Phone: the Inbox

- [ ] An ask of a teammate's own chat is titled with the teammate's name and opens its page. It shows only in the teammate's workspace.
- [ ] A task change a teammate waits for is a card with **Allow**, **Always** and **Deny**, sorted with the other asks by age, and counts in the Inbox badge.

What a phone may call

- [ ] A phone may call `team.list`, `team.hire`, `team.update`, `team.chat`, `team.asks`, `team.board_asks`, `team.board_answer`, `team.memory`, `team.memory_read` and `team.memory_restore`. `team.let_go`, `team.take_over`, `team.memory_write` and `team.memory_search` stay the Mac's.
- [ ] A phone's `team.hire` carries only the workspace, name, role, instructions, colour and projects, and its `team.update` only `paused`, `routines`, the two limits, `raise_today`, `board_changes` and `reports_to`. The daemon drops any other field before the method runs: a phone sets no mode of the teammate's chat or of its sessions, no write folders and no connectors, and does not change who a hired teammate is. A teammate hired from a phone starts sessions in Manual until the Mac says otherwise.

The demo

- [ ] The phone's demo (X123) has two teammates, Mira and Quinn, with their chats, routines, an answered ask between them, a task change that waits, and Mira's memory with a night to undo.

Desktop

- [ ] The Team section has **Team overview** while the workspace has a teammate. It shows in the main area "<n> teammates in <workspace> · <n> sessions running · <spent> of <limit> spent today" (the limit left out unless every teammate has one), **Hire a teammate**, and a row a teammate: mark, name, "<role> · reports to <name>", state, sessions ("2 running", "1 idle", "none") and "<spent> / <limit>". A row opens the teammate's page. A session runs while its agent works or waits for the user.
- [ ] A task's card on the board shows, in its head, the mark of each teammate that started a session on the task, each once, titled "<name> works on this".

## UI

The designs' pages. Not drawn there and added: the pause button in the phone page's header, and the Inbox card for a task change.

## Protocol and RPCs

No new method. `PHONE_METHODS` gains the ten above.

## Data and config

None.

## Security considerations

- A paired phone is the user's, and already runs commands on the Mac through terminals. Still, the team methods a phone gets are the ones its screens use, and a phone cannot widen what a teammate's own chat does on the Mac unasked: a phone's hire and update are cut down to a short list of fields, so the modes, the folders the chat writes in, the connectors it uses without asking, and any field added later are the Mac's alone. This holds on every path a phone's request takes, since the daemon cuts the request where it decides the caller is a phone.
- A phone answers a task change as the Mac's app does: **Always** allows that teammate's Board changes from then on.
- A phone reads a teammate's memory and puts a night back; it does not write memory, so text typed on a phone never becomes a teammate's standing notes.
- Names, roles, asks and memory are text a teammate or a tracker wrote: the phone renders them as text.

## Out of scope

- The overview's "Last did" column and its feed of the day: the daemon keeps no log of what teammates did.
- Picking a teammate's projects, connectors, write folders and modes on the phone, letting a teammate go and taking a session over from the phone.
- Editing and searching memory on the phone.
- Marks on the phone's Tasks cards, and marks for a session on another member of the account.
- Teammates of a host the phone reaches only through its central host's copies.

## Test plan

- Phone (`apps/mobile/src/lib/teamView.test.ts`): the Team section across hosts and workspaces, the page's line, the tabs, how long an ask waited, a row's end.
- Phone (`apps/mobile/src/lib/inbox.test.ts`): a teammate's ask named and opened, a task change listed by age, both kept to the teammate's workspace.
- Phone (`apps/mobile/src/lib/demoMac.test.ts`): the demo's team, the ask answered, a pause kept, a hire, the memory and its undo.
- Daemon (`moonletd/tests/mobile.rs`): `a_phone_runs_the_team_but_does_not_widen_a_teammates_chat`, and the ten methods in `a_phone_reaches_only_what_the_phone_app_sends`.
- Desktop (`apps/desktop/src/lib/team.test.ts`): the overview's line and rows, a teammate without a limit, the marks of a task.
- e2e (`apps/desktop/e2e/specs/team.e2e.ts`): the overview's summary and row, and opening a teammate from it.
- The phone's pages were looked at in the demo in a browser; the phone app has no automated UI tests (X40).

## Open questions

- Whether the overview should get the day's feed, which needs the daemon to log what teammates do.
