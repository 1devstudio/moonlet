# X138 — A teammate's queue

- **Status:** implemented
- **Priority / phase:** P1
- **PRD refs:** none
- **Related ADRs:** none
- **Design:** team (session design), page `index--routines` ("More work waits in Mira's queue.")

## Summary

A teammate (X127) runs so many sessions at once (X132). Until now a session asked for at the limit was refused, and the teammate had to remember to ask again. Now the request waits in the teammate's queue, and the daemon starts it when one of the teammate's sessions finishes.

## User journey

1. Mira, limited to 4 sessions, asks for a fifth: "Search bug" in storefront. `moonlet session new` answers that it waits in Mira's queue.
2. Mira's **Work** tab lists it under **Waiting**. The user cancels another one waiting there that is no longer needed.
3. One of Mira's sessions finishes. Within a tick "Search bug" starts, and Mira's chat is told its id.

## Behaviour and acceptance criteria

Queueing

- [ ] A session a teammate asks for at its sessions limit is not started. The request is kept, and the answer says so: "<name> runs <n> sessions at once: "<session>" waits in <name>'s queue (<m> waiting) and starts when one finishes. Do not ask for it again." The command fails, so nothing reads it as a started session.
- [ ] A session that builds a design (X65 Build it) does not queue: at the limit it is refused as before X138, since its design is copied in as it is asked for.
- [ ] A request is checked before it is queued as before it is started: a paused teammate, a project the teammate may not work in and a teammate at its daily limit are refused, not queued.
- [ ] A queue holds 20 requests a teammate. Beyond that the request is refused as before X138.
- [ ] The queue is kept across a restart.

Starting

- [ ] Starting queued sessions does not hold up the tick's other work (spend, routines, requests handed over), and never runs twice at once.
- [ ] On the team's tick (15 s) a teammate with room starts the request that waited longest, one a tick. Room is counted as for the limit (X132). A paused teammate and one at its daily limit start nothing; their queue waits.
- [ ] A request keeps its place until its session started or cannot start: one that finds no room after all, or a teammate paused meanwhile, waits on where it was. The daemon stopping while a session starts loses no request and starts none twice: the request is marked before its session is made, and after a restart a session of that name made since the mark settles it.
- [ ] A request queued by a session of the teammate starts in the mode that session could give it then (X22), not a wider one of the teammate's.
- [ ] The session starts as if the teammate's own chat asked for it then, whichever agent asked: the terminal that asked is not trusted later, since it may be gone, reused, or a session the user took over. It is the teammate's session (X127), and "started <session> in <project>" is noted (X135).
- [ ] The teammate's chat is told: "The session "<name>" that waited in your queue started: <id>." When it cannot start (its project was removed), the chat is told why and the request is dropped. When its session was saved and a later step failed, the chat is told the session's id with what failed: "The session "<name>" that waited in your queue started: <id>. Not all of it did: <why>".
- [ ] A queue change that cannot be saved to `team.json` is not made, and fails.

Seeing and cancelling

- [ ] `team.list` gives each teammate's queue: each request's id, the session's name, its project and when it was asked.
- [ ] The Work tab lists them under **Waiting**, oldest first, each with its session's name, its project and **Cancel**; the summary line adds "<n> waiting". The phone's Work tab lists them the same way.
- [ ] **Cancel** drops the request. Letting a teammate go drops its queue.
- [ ] The Limits hint under "Sessions at once" says "More work waits in <name>'s queue."

## UI

The Work tab gets a **Waiting** card above Sessions, shown only when something waits. Its hint says when they start: "<name> is at its sessions limit. These start as its sessions finish.", or "<name> is paused. These start once <name> works again.", or "<name> reached its daily limit. These start once <name> works again."

## Protocol and RPCs

- `Teammate.queue: QueuedSession[]`, `QueuedSession = { id, name, project_id, at }`.
- `team.queue_cancel { id }` → `{}`. The app and a phone.
- `session.create` at the limit answers the error code `queued`.

## Data and config

`team.json` gains `queue`: the requests as they were asked, with the teammate and the time, and `claimed` once its session began to start.

## Security considerations

- A queued request starts later under the checks of that later moment: the teammate's projects, mode, pause and limits as they are then. Queueing gives nothing a session asked for directly would not get.
- The request is kept as the agent sent it and is started only for the teammate it was queued for; a prompt in it is the agent's own, as in any session it starts.
- The queue is bounded, so an agent in a loop fills 20 places and is then refused.
- Cancelling only takes away.

## Out of scope

- Reordering the queue.
- A queue for the daily spend limit.
- Queueing sessions the user starts.

## Test plan

- Core (`moonlet-core/src/session.rs`): `a_session_asked_for_at_the_limit_waits_in_the_queue_and_starts_when_there_is_room` (queued and listed, a design-building session refused, nothing started without room or while paused, cancel, started as the teammate's with its chat told, the 21st refused, kept in `team.json`, gone with the teammate), the answer's words in `a_teammate_runs_no_more_sessions_at_once_than_its_limit`, and `a_queued_session_keeps_the_mode_of_the_session_that_asked`; `a_queued_session_whose_start_was_cut_off_is_not_started_twice`; `team.rs` `a_queue_change_that_cannot_be_saved_is_not_made` and `a_teammate_is_told_how_its_queued_session_started`.
- Daemon (`moonletd/tests/daemon.rs`): `a_session_at_a_teammates_limit_is_queued_and_started_later` (the `queued` code, the list, cancel refused for a process that is not the app, the tick starting it); `a_phone_reaches_only_what_the_phone_app_sends` in `mobile.rs` (`team.queue_cancel` for a phone).
- Desktop (`apps/desktop/src/lib/team.test.ts`): "lists what waits in the teammate's queue, oldest first (X138)", "says when what waits in the queue starts (X138)".
- e2e (`apps/desktop/e2e/specs/team.e2e.ts`): "shows a teammate's work, who it reports to, and takes a session over" (a queued session shows in the Work summary and is cancelled from Waiting).
- Not covered by a test: a request that keeps its place when no room is left after all, a request asked by a session's agent that is gone, a session saved whose later step failed being found (its message is), the tick not waiting, and the phone's Waiting list.

## Open questions

None.
