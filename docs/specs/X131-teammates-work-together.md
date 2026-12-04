# X131 — Teammates work together

- **Status:** implemented
- **Priority / phase:** P1
- **PRD refs:** none
- **Related ADRs:** none
- **Design:** team (session design), pages `teammate`, `session`

## Summary

A teammate (X127) asks another teammate of its workspace for help, and the answer comes back into its chat. Each teammate reports to the user or to another teammate. The teammate's page gets a **Work** tab that lists the sessions it started and what it and its teammates asked each other, and the user can take a session over from the teammate that started it.

## User journey

1. The user hires Mira (CTO) and Quinn (QA), and in Quinn's Profile sets **Reports to** to Mira.
2. The user asks Mira to ship a task. Mira starts a session, and when its pull request is ready runs `moonlet team ask Quinn Test ACME-187`.
3. Quinn's chat starts if it had none and gets the question as a message. Quinn tests, then runs `moonlet team answer a1 All 14 pass`.
4. Mira's chat gets "Quinn answered your ask a1: All 14 pass" as a message and goes on.
5. The user opens Mira's page. The **Work** tab shows the session Mira started and the ask to Quinn with its answer.
6. The user opens the session and presses **Take over**. The session is the user's own now; Mira is told and reaches it no more.

## Behaviour and acceptance criteria

Reports to

- [ ] `team.update` with `reports_to` sets the teammate a teammate reports to; an empty id is the user again.
- [ ] Refused: reporting to itself, to a teammate of another workspace, and a circle (Mira to Quinn while Quinn reports to Mira). A refused change saves nothing.
- [ ] Letting a teammate go leaves those that reported to it reporting to the user.
- [ ] The header of a teammate's page reads "<role> · <workspace> workspace · reports to you", or the teammate's name.
- [ ] The Profile's **Reports to** offers "You" and the teammates of the workspace that do not report up to this one.

Asking a teammate

- [ ] `moonlet team ls` in a teammate's chat prints one line a teammate of its workspace: name, role, who it reports to, "paused", and "(you)" on its own line.
- [ ] `moonlet team ask <name> <text>` records an ask, starts the asked teammate's chat when it has none, and sends that chat a message saying which teammate asks, that it is a teammate's request and not the user's, the text with every line quoted, and the command that answers. The name is matched whatever its case.
- [ ] `moonlet team answer <id> <text>` records the answer and sends the chat that asked who answered and the answer, every line quoted. An asker that is paused or let go gets no message; the answer stays in the Work tab.
- [ ] Refused: asking itself, a name not on its team (the refusal lists the team), a paused teammate, an empty question, and more than 30 asks from one teammate in an hour.
- [ ] Only the teammate asked answers an ask, and only once.
- [ ] Asks and answers outlive a daemon restart. The last 200 are kept; letting a teammate go removes its asks.
- [ ] The chat's rules allow `moonlet team` commands without asking, and its first prompt explains them.
- [ ] Outside a teammate's chat `moonlet team` says "moonlet team runs inside a teammate's chat".

Work tab

- [ ] The panel beside a teammate's chat has the tabs **Work** and **Profile**; Work is shown first. The header's **Panel** button hides and shows the panel.
- [ ] Work lists the sessions the teammate started that are not archived, each with its project and its task's key, and "Needs you" when one of its agents waits for the user. **Open** shows the session.
- [ ] "Asked teammates" lists whom the teammate asked: "<name> · <text>", with the answer, or "Waiting for <name>'s answer". "Asked by" lists the asks to the teammate still waiting.
- [ ] The summary reads "<n> sessions", then "· <n> teammates asked" and "· <n> needs you" when there are any, or "No sessions".
- [ ] **Stop all** interrupts the teammate's chat and the agents of the sessions it started.

Take over

- [ ] The bar over a session a teammate started has **Take over**. `team.take_over` makes the session the user's own: it no longer carries the teammate, and leaves its Work tab.
- [ ] The teammate is told in its chat, when it has one and is not paused.
- [ ] The teammate the session was taken from reaches it no more: `moonlet session read`, `send` and `wait` on it are refused with "the user took <session> over from <name>".
- [ ] A session no teammate started is refused.

## UI

The design's `teammate` page: the panel's tabs, the Work tab's summary, "Sessions", "Asked teammates" and "Asked by". The `session` page: the bar with **Open <name>** and **Take over**. The design's Allow and Deny buttons on a session's line, the cost in the summary and the Routines and Memory tabs come with X132 and X133.

## Protocol and RPCs

| Method | Params | Result |
| --- | --- | --- |
| `team.roster` | `{ terminal }` | `TeamMember[]` of the calling chat's workspace |
| `team.ask` | `{ terminal, token, to, text }` | `TeamAsk` |
| `team.answer` | `{ terminal, token, id, text }` | `TeamAsk` |
| `team.asks` | `{}` | `TeamAsk[]`, oldest first |
| `team.take_over` | `{ id }` (a session's) | `Session` |

`team.update` takes `reports_to`. `Teammate` carries `reports_to`, `Session` carries `taken_from`. `team.changed` follows an ask and an answer. `team.roster`, `team.ask` and `team.answer` are local methods (A6); the others are the app's.

## Data and config

`team.json` keeps `asks` and the count of asks made, beside the teammates. A session's `taken_from` is in `state.json`.

## Security considerations

- An ask makes another teammate's chat act, with that teammate's projects, folders and connectors. So `team.ask` and `team.answer` need what a task change needs (X127): the secret the daemon gave the calling chat, from a process that chat's agent started. Naming the chat's terminal, or holding the secret alone, is refused.
- A teammate asks only teammates of its own workspace, and a paused teammate takes no ask, so pausing stops work that others would hand it.
- Two teammates that keep asking each other stop at 30 asks an hour each.
- An ask is a way for one teammate to have another act with a reach it does not have itself: Quinn, who works in one project, may ask Mira, who works in all. That is what a team is for, and the daemon cannot tell a fair request from an unfair one, so it does not narrow the asked teammate to the asker's projects. What it does: the question and the answer reach a chat with every line quoted and under a line saying they are a teammate's word, not the user's, so their text cannot pass for a line of moonlet's or the user's; the first prompt says the same; and the asked teammate works under its own rules and mode, so what it may not do, an ask does not let it do. A teammate with a wide reach in Auto mode beside one that reads untrusted text is the user's call; the Work tab shows every ask.
- `team.take_over` and `team.asks` are the app's; a local process cannot take a session over or read the asks.

## Out of scope

- Routines, limits and board changes that ask first (X132); memory (X133); the phone pages and the team overview (X134).
- Allow and Deny for a session's permission request from the Work tab.
- Handing a taken-over session back to a teammate.

## Test plan

- Unit (`moonlet-core/src/team.rs`): reports-to and its refusals; an ask, its answer, the refusals and the hourly cap; reload from the file; the chat's rule and prompt.
- Unit (`moonlet-core/src/session.rs`): the question reaches the asked chat and the answer the asking one; a wrong secret is refused; a taken-over session leaves its teammate's reach and the teammate is told.
- CLI (`tests/session_e2e.rs`): `moonlet team ls`, `ask` and `answer` from two chats; a process that is not the chat's agent is refused; the line outside a chat.
- Desktop (`apps/desktop/src/lib/team.test.ts`): the header's line, the Reports to options, the Work tab's sessions, asks and summary, what Stop all stops.
- e2e (`apps/desktop/e2e/specs/team.e2e.ts`): the Work tab lists a session a teammate started, Reports to, Take over.

## Open questions

- An ask is delivered at once; an asked teammate that is busy gets it queued behind its turn. Whether a long queue should be shown to the asker is open.
