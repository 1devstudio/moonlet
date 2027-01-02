# X135 — What teammates did

- **Status:** implemented
- **Priority / phase:** P1
- **PRD refs:** none
- **Related ADRs:** none
- **Design:** team (session design), page `team-overview`

## Summary

The daemon keeps a short log of what each teammate (X127) did: the sessions it started, what it asked and answered, the routines it ran, the task changes it asked the user for. The team overview (X134) shows the last line of each teammate in a **Last did** column, and the lines of the day under **Today**.

## User journey

1. The user opens the team overview after lunch. Mira's row says "started Search bug in storefront · 30 min ago"; Quinn's says "answered Mira: All 14 pass · 2 h ago".
2. Under **Today** the user reads the day from the newest line down: 14:30 Mira started Search bug in storefront, 9:00 Mira ran the routine Stand-up.

## Behaviour and acceptance criteria

The log

- [ ] The daemon notes, with the time, each of these for the teammate that did it:
  - a session the teammate starts: "started <session> in <project>";
  - a question to another teammate (X131): "asked <name>: <text>", and its answer: "answered <name>: <text>";
  - a routine that runs (X132): "ran the routine <name>";
  - a task change it waits for the user to allow (X132): "asked you: <the ask's title>";
  - the night's pass over its log (X133): "went through yesterday's log for its notes", or "went through its logs of the days missed for its notes" when it was asked for other days (X133).
- [ ] A line is one line: line breaks and control characters become spaces, and it is cut at 160 characters with "…".
- [ ] The log keeps the last 300 lines of the host, oldest first, across a restart. What a teammate that was let go did is not listed.
- [ ] `team.activity` returns the log to the app. Another local process, a teammate's own `moonlet` among them, and a phone are refused.

The overview

- [ ] The table has **Last did** between State and Sessions: the teammate's newest line and how long ago ("just now", "30 min ago", "15 h ago", "1 day ago"), or "—" when it has none. A long line is cut; its title holds all of it.
- [ ] Under the table **Today** lists the lines of the workspace's teammates noted today, by the Mac's clock, the newest first: the time ("9:00", "14:30"), the teammate's mark and name, and the line. With none it says "Nothing yet today."
- [ ] Both follow `team.changed`. A daemon from before this has no log: every row says "—".

## UI

The design's page `team-overview`.

## Protocol and RPCs

- `team.activity {}` → `TeamEvent[]`, `TeamEvent = { at, teammate, text }`. The app only.

## Data and config

`team.json` gains `activity`, the list above.

## Security considerations

- A line holds text a teammate wrote (a question, an answer) or names from a tracker. It is cut to one short line where it is noted, and the app renders it as text.
- The log is read by the app alone, like the asks it is drawn from: a teammate does not read what the others did through it, and nothing writes a line from outside the daemon.
- Nothing in the log is fed to an agent.

## Out of scope

- The log on the phone.
- What a teammate's sessions did (commits, pull requests): the row's Sessions column and the Work tab cover those.
- A log older than its last 300 lines, and a page of past days.

## Test plan

- Core (`moonlet-core/src/team.rs`): `what_teammates_did_is_kept_as_short_lines_and_the_last_three_hundred`.
- Core (`moonlet-core/src/session.rs`): the lines noted in `a_session_a_teammate_starts_carries_the_teammate`, `a_teammates_question_reaches_the_asked_chat_and_the_answer_comes_back` and `a_routine_runs_as_a_message_in_its_teammates_chat`.
- Daemon (`moonletd/tests/daemon.rs`): `what_a_teammate_did_is_kept_for_the_app`.
- Desktop (`apps/desktop/src/lib/team.test.ts`): "what the team did (X135)".
- e2e (`apps/desktop/e2e/specs/team.e2e.ts`): the overview's Last did and Today after a teammate starts a session.

## Open questions

- The lines for a task change asked and for the night's pass are noted by the daemon but have no automated test: both need a chat's real process to trigger.
