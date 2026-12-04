# X132 — Teammate routines and limits

- **Status:** implemented
- **Priority / phase:** P1
- **PRD refs:** none
- **Related ADRs:** none
- **Design:** team (session design), pages `teammate` (Routines tab), `new-routine`, `ask`, `limit`, `paused`

## Summary

A teammate (X127) works on its own through routines: at a time of day, when a task lands in a column of a board, or when the pull request of a session it started is ready or merges. Each run is a message in the teammate's chat, so the user sees every run and can answer it. Limits say what the teammate may do without asking: how many sessions it runs at once, how much it spends a day, and whether a change to a task asks the user first.

## User journey

1. The user opens Mira's page and the **Routines** tab, and presses **New routine…**.
2. The dialog asks for a name, when it runs (a task changes, a session changes, on a schedule), and what Mira does. The user adds "Refine new tasks": when a task lands in Todo on Acme.
3. A new task appears in Todo. Mira's chat gets "Routine · Refine new tasks", the task, and the text; Mira works on it.
4. Mira wants to move the task. Her Board changes are **Ask first**, so a card under her chat asks "Move ACME-187 to Done?" with **Allow**, **Always allow for Mira** and **Deny**. The command in her chat waits for the answer.
5. In the afternoon Mira reaches $20. Her chat and the agents of her sessions stop, her row shows the limit mark, and a card offers **Raise to $50 for today**, **Resume tomorrow** and **Change limits**.

## Behaviour and acceptance criteria

Routines

- [ ] `team.update` with `routines` replaces the teammate's routines. Each has a name, whether it is on, when it runs, the text its chat gets, and whether it runs only on working days. The daemon gives each new one an id.
- [ ] Refused: an empty name or text, a time that is no time of day, a task routine without a board or a column, a session change other than `pr_ready` and `pr_merged`, and more than 20 routines.
- [ ] A scheduled routine runs once a day at its time in the host's time, on Monday to Friday only when it says so. It does not run more than an hour late, and not for a time that passed before it was added or changed.
- [ ] A task routine runs when a task's state on the board named becomes the column named, or a task new to an already shared board is in it. Board and column match whatever their case. The first snapshot of a board runs nothing.
- [ ] A session routine runs when the pull request of a session the teammate started is first open and no draft (`pr_ready`), or merged (`pr_merged`).
- [ ] A run sends the teammate's chat "Routine · <name>", what set it off, and the routine's text, and starts the chat when it has none. The routine's card says when it last ran.
- [ ] A paused teammate runs no routine. A routine that is off does not run.

Limits

- [ ] A hired teammate starts with 4 sessions at once and $20 a day. `team.update` sets `max_sessions` and `spend_per_day`; 0 is no limit. More than 50 sessions and a negative amount are refused.
- [ ] At its sessions limit a teammate's `session new` is refused with "<name> runs <n> sessions at once at most; wait for one to finish with `session wait <id>`". A session counts while its agent works or waits for an answer, and for its first minute.
- [ ] The daemon reads what the teammate's chat and the chats of the sessions it started cost, every 15 seconds, and adds what is new to the day's sum. `team.list` gives `spent_today`, `limit_today` and `at_limit`.
- [ ] Reaching the limit interrupts the teammate's chat and the agents of its sessions, once. At the limit the teammate starts no session ("<name> reached its daily limit of $20; the user can raise it"), asks no teammate and is asked by none, and its routines are skipped and named in `skipped_today`.
- [ ] `team.update` with `raise_today` raises the limit for today only; the teammate works again. The next day starts at nothing, at the daily limit.
- [ ] The user's own messages still reach a teammate at its limit.

Board changes that ask first

- [ ] Until the user allows a teammate's Board changes, `moonlet task move` and `moonlet task comment` wait: the daemon lists the ask in `team.board_asks` ("Move ACME-187 to Done?" or "Comment on ACME-187?", with the task, the board and the comment's text) and sends `team.changed`.
- [ ] `team.board_answer` with `allow` lets the change go to the app; without, the command ends with "the user denied it". With `always` the teammate's Board changes are allowed from then on.
- [ ] An ask not answered in 10 minutes ends the command with "the user did not answer; ask again later or go on with other work".
- [ ] Reading a task's comments never asks.
- [ ] A request carries only its kind's fields to the app: any other field a teammate adds is dropped, and a move without a column or a comment without a text is refused.

Desktop

- [ ] The panel's tabs are **Work**, **Routines** and **Profile**. Routines lists each routine with when it runs, its text and a switch; pressing one opens it to edit or remove. **New routine…** opens the dialog, whose **Add routine** waits until nothing is missing.
- [ ] **Limits** has "Sessions at once" (4, 8, No limit), "Spend per day" ($20, $50, No limit) and "Change tasks on the board" (Ask first, Allowed). A limit that is none of the usual ones is listed too.
- [ ] A waiting ask shows as a card under the teammate's chat with **Allow**, **Always allow for <name>** and **Deny**, and the teammate's row ends with the Needs input mark.
- [ ] At the limit a card says "Daily limit reached" and "$20.00 of $20 spent today", with the routines skipped, and offers **Raise to $50 for today** (twice the limit from $50 up), **Resume tomorrow**, which hides the card, and **Change limits**, which opens Routines. The row ends with the limit mark, "At the daily limit".
- [ ] Under the chat a line says "Paused · routines do not run, messages wait" or "Stopped at the daily limit".
- [ ] The Work tab's summary ends with what the teammate spent today.

## UI

The design's Routines tab, New routine dialog, ask card and limit card. The dialog's "A session changes" and "On a schedule" forms are not drawn in the design: a session change is picked from a list, and a schedule is a time of day.

## Protocol and RPCs

| Method | Params | Result |
| --- | --- | --- |
| `team.update` | also `routines`, `max_sessions`, `spend_per_day`, `raise_today` | `Teammate` |
| `team.board_asks` | `{}` | `BoardAsk[]` |
| `team.board_answer` | `{ id, allow, always? }` | `true` |

`Teammate` carries `routines`, `max_sessions`, `spend_per_day`, and, worked out when listed, `spent_today`, `limit_today`, `at_limit` and `skipped_today`.

## Data and config

`team.json` keeps each teammate's routines and limits, and under `spend` what it spent: the day, the sum, each chat's cost when last read, a raised limit and the routines skipped. Waiting board asks are kept in memory only.

## Security considerations

- A routine's text is the user's own and runs as a message in the teammate's chat, under the teammate's rules and mode. Only the app sets routines: `team.update` is not a local method.
- What sets a task routine off comes from the tracker: a task's key, title, column and board go into the message, each on one line and without control characters, as do a session's name and its pull request's address. A title is text other people can write, so a routine that tells the teammate to act on "the task" acts on text from outside; the teammate's rules, its limits and Ask first are what bound it.
- The spend limit bounds what a runaway routine or a loop of asks can cost. It counts what Claude reports per chat, read every 15 seconds, so a turn under way can pass the limit by what it costs.
- A board ask is answered only by the app. Allowing one change allows that change only. A teammate's request is cut down to what its kind needs (the board, the task, and the column or the comment's text) before anything else: the card shows the task as its tracker knows it, the board and the whole comment, and the app is sent exactly that, so no field the user did not see rides along. This holds for changes that do not ask first too.
- Two sessions asked for at one moment cannot both take the last place under the sessions limit: a place is held from the check until the session is listed.

## Out of scope

- "Approve what a teammate's sessions ask: You / the teammate" from the design's Limits.
- More work waiting in a queue at the sessions limit: the teammate is told to wait instead.
- Routines for other session changes (an agent finishing, a failing check), and a schedule other than a time of day.
- The phone's pages (X134).

## Test plan

- Unit (`moonlet-core/src/routines.rs`): a time of day, the host's day, when a scheduled routine is due, cleaning routines, task moves between snapshots, matching, the run's message, spending, the limit, a board ask's text.
- Unit (`moonlet-core/src/team.rs`): limits set, cleared and raised; routines saved; a skipped routine named; a board ask answered once.
- Unit (`moonlet-core/src/session.rs`): the sessions limit; the daily limit stopping sessions and routines until raised; a routine running at its time, for a task and for a pull request, and not when paused.
- Daemon (`moonletd/tests/daemon.rs`): a task landing in a column runs the routine; the daemon stops a teammate at its limit and a raise lifts it.
- CLI (`tests/session_e2e.rs`): a change that asks first is denied, allowed, and always allowed.
- Desktop (`apps/desktop/src/lib/team.test.ts`): a routine's line, the dialog's form, adding and removing, the limit picks, dollars, the limit card, the notice, the row's end, the Work summary.
- e2e (`apps/desktop/e2e/specs/team.e2e.ts`): add a routine, switch it off, set the limits, remove it; Board changes as a limit.

## Open questions

- Whether a teammate at its sessions limit should queue work instead of being told to wait.
