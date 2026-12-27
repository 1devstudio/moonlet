# X149 — Where a routine runs

- **Status:** draft
- **Priority / phase:** P1 · phase 4 (step 3 of the mesh, ADR 0018)
- **PRD refs:** X127 teammates, X132 routines and limits
- **Related ADRs:** [0019](../adr/0019-the-central-host-hands-out-routine-runs.md) (how a run is handed out), 0018 (the mesh; comes with pull request #967), [0017](../adr/0017-a-teammate-has-a-chat-per-channel.md) (a chat per channel), [0014](../adr/0014-one-account-across-hosts.md)
- **Depends on:** pull request #967 (X127 Step 2: team sync, the home, the synced folder) and [X148](X148-agents-define-routines.md)
- **Changes:** X132's "does not run more than an hour late", for a synced team; X127's "Only the home runs a teammate", for routines

## Summary

A routine runs on the host its teammate lives on, its home. When that is a MacBook with its lid closed, nothing runs. This spec lets the user pick the host of each routine, and lets another host stand in when that one is away, as the user decided on 2026-12-05 (ADR 0018).

It works for a workspace with team sync on. Without it a teammate exists on one host only, and its routines run there as before.

## User journey

The account has the central host `studio-mini` and `Alex's MacBook Pro`. Mira's home is the MacBook. Team sync is on.

1. In Mira's Routines tab the user opens "Stand-up", at 9:00. **Runs on** says "Where Mira lives (Alex's MacBook Pro)", and under it **If it is away, run on studio-mini** is on.
2. The next day the lid is closed at 9:00. The stand-up runs on studio-mini. The user reads it on the phone. The routine's card says "Ran today 9:00 on studio-mini · Alex's MacBook Pro was asleep".
3. The user sets **Runs on** to studio-mini for "Nightly check". It runs there every night, with the MacBook open or closed.
4. "Sign in to the bank export" needs the MacBook's browser, so the user turns **If it is away…** off. With the lid closed at its time it waits, and the card says "Waiting for Alex's MacBook Pro".
5. The user tells an agent "run Mira's nightly check on the mini". It runs `moonlet team routine set Mira "Nightly check" --runs-on studio-mini`, and the change waits for the user to allow it.

## Behaviour and acceptance criteria

### Picking the host

- [ ] A routine has a place: the host it runs on, or none for the teammate's home, and whether another host stands in. A routine with no place set runs on the home, with standing in on.
- [ ] A routine that runs on the home follows the home when it moves.
- [ ] The hosts to pick from are the account's members. A cloud machine is none of them.
- [ ] A place counts only when set on the teammate's home or the central host, as the teammate's access does. From another host it is refused, naming those two.
- [ ] A host that left the account reads as the home, and the card says "studio-mini is no longer in the account: runs where Mira lives".
- [ ] With team sync off, **Runs on** is not offered. The dialog says "Runs on this Mac. Turn on team sync to pick another host.", linking to the setting.

### Which host runs it

- [ ] The order is the routine's host, then the central host when standing in is on. (ADR 0018's ranking replaces "the central host" once step 4 is built.)
- [ ] A host is passed over when the central host does not reach it, when it said it is going to sleep, or when it did not take the run within 30 seconds.
- [ ] **No run happens twice.** Each run has a key: the routine and the time it was due, or the routine and what set it off. The central host gives each key to one host, once (ADR 0019).
- [ ] A run a host took and did not finish, because it went to sleep or its daemon stopped, is not run again. The card says "Started 9:00 on Alex's MacBook Pro, did not finish".
- [ ] With standing in on, a host that cannot reach the central host does not run the routine: another host may be running it. The card there says "Not run: studio-mini could not be reached".
- [ ] With standing in off, the routine's host runs it by itself, whether or not it reaches the central host.

### When

- [ ] A schedule is in the time zone of the routine's host, whichever host runs it. With a host picked in another zone the dialog says "9:00 on devbox is 11:00 here". Each member tells the central host its zone's name, so summer time is right while it is away.
- [ ] A run no host could take when due runs once, late, when the first host that may run it is back on the same day in that zone. It says so: "Due 9:00, run at 11:20". After midnight it is not run, and the card says "Missed yesterday: no host was up".
- [ ] A routine due several times while every host was away runs once.
- [ ] A task or pull request routine is handed out the same way by whichever host saw the change. When two hosts see one change, it runs once.

### One host at a time

The user decided on 2026-12-05 that two chats of one teammate never run on different hosts at the same moment. So:

- [ ] A run on another host waits while a chat of the teammate is mid-turn on its home, for as long as a late run may start.
- [ ] While a run goes on elsewhere, a message to the teammate on its home waits and says "Mira is running Stand-up on studio-mini. Your message goes next." It is sent when the run ends, or at once with **Stop the run**.
- [ ] A run ends when its chat's turn ends with nothing queued and no question open, or after 60 minutes, when it is stopped and says so. Sessions it started go on.
- [ ] Two routines of one teammate due at once run one after the other when they run on different hosts.
- [ ] A home that is awake but cannot reach the central host may run its own chat meanwhile. This is accepted, as for sessions (ADR 0014).

### The run

- [ ] On the home, a run is a message in the teammate's chat, as today.
- [ ] On another host, it is a message in the teammate's **routine chat** there: one chat a teammate and host, separate from its own chat, with the same instructions and memory. Its page on any Mac lists it, and opens it when the app is connected to that host.
- [ ] A run's result, its last reply up to 4 KiB, reaches every host, and shows on the routine's card.
- [ ] A question or a permission ask in a routine chat shows as Needs input on that host and on the phone, as for any chat.
- [ ] **Reach.** Away from home a run has at most the teammate's access: its chat mode, its projects and its limits. It has no write folders. It uses a connector only once the user confirmed it on that host, in that Mac's own app; until then the card says "Runs on studio-mini without 2 connectors", with what to do.
- [ ] Sessions it starts run on the same host. A project that host does not have is refused by name, and the dialog says beforehand "studio-mini does not have web".
- [ ] A session it starts carries the teammate, so its pull request sets off the teammate's routines as any other does.
- [ ] **Memory.** A run away from home may write `MEMORY.md` and that day's log, and both reach the home. Its notes and plans folders are read only there.
- [ ] **Limits.** The daily spend and the sessions at once count over every host. A host takes a run with what is left of both; at the limit the run is skipped and named, as today. A host that was away reports what it spent when it is back, so the day's sum can pass the limit by that much.
- [ ] A paused teammate runs no routine on any host, and a pause stops a run that is going on.
- [ ] Letting a teammate go ends its routine chats on every host.

### Agents

- [ ] `team routine add` and `set` take `--runs-on <host>`, `--runs-on home`, `--stand-in on|off`. A host is matched by name in any letter case; an unknown one is refused, listing the account's hosts.
- [ ] A place an agent sets always waits for the user, on any teammate: it lets the teammate act on another machine. The rest of the same command follows X148.
- [ ] `team routine ls` prints where each routine runs, and where it last ran.
- [ ] The skill's "Set up a routine" says: "Leave out `--runs-on` unless the user names a machine. When the user wants it to run with their laptop closed, it does so already if team sync is on; `team routine ls` says where each one runs."

## UI

The routine dialog, under when it runs:

```
Runs on      [ Where Mira lives (Alex's MacBook Pro)  ▾ ]
                Where Mira lives (Alex's MacBook Pro)
                Alex's MacBook Pro
                studio-mini · always on
                devbox · offline since 14:02
[x] If it is away, run on studio-mini
```

- The switch is not shown when the host is the central host.
- With the switch off: "It waits until Alex's MacBook Pro is back, for the rest of the day."
- The routine's card has one line for where and when it last ran, or why it did not.
- The phone shows both and changes neither, in this version.
- A design comes before the build: the dialog, the card's lines and the waiting message.

## Protocol and RPCs

- `Routine.place`: `{host?, stand_in}`; `Routine.last_run`: `{key, due, host, state, text?}`, with `state` one of `waiting`, `running`, `done`, `unfinished`, `missed`, `skipped`.
- Account record `routine_place`, by routine id: `host`, `stand_in`. A record of its own because it counts from the home and the central host only, while `routine` counts from every member.
- Over the member link: `routine.offer`, `routine.take`, `routine.ended`, `routine.seen` (a change a host saw), and `routine.stop` (ADR 0019).
- `team.confirm_connectors {id}`: from that Mac's own app only, as `team.confirm_home`.
- `team.update` takes `place` within `routine`. A phone's is dropped.
- A member or a central host from before this neither offers nor takes runs: routines then run on the home, as in X127.

## Data and config

- The central host keeps the run keys it gave out for 7 days in `routine-runs.json` (0600), written before a run is given.
- Each host keeps its routine chats and confirmed connectors in `team.json`.

## Security considerations

This needs a security read before code, as ADR 0018 asks of new surfaces.

- **A picked host is a grant:** the teammate may then act on that machine. So only the home and the central host set it, and an agent's choice waits for the user.
- **Standing in** lets every synced teammate's routines act on the central host. The confirmation that turns team sync on must say so, and a workspace where it is already on asks once before the first such run.
- A run offered to a member comes from its central host only, and names a routine the member has on its own log: the member takes the text from there, never from the offer.
- `routine.seen` carries a task's key and title or a pull request's address, which other people write: cleaned as in X132.
- A member can already write any routine's text (X127), so a compromised member can have the central host run it, within the teammate's access. ADR 0014 accepts that trust is the weakest member's; the missing write folders and connectors are what bound it.

## Out of scope

- Ranking the hosts (ADR 0018, step 4). Until then only the central host stands in.
- Seeing a task change while no moonlet app is open: boards are read by the app (ADR 0010).
- Picking a host by its tools, load or operating system.
- Moving a run that is going on to another host.
- Channels and the nightly memory pass, which stay on the home.

## Slices

1. **Schedules:** the place, the hand-out, the routine chat, reach, memory and limits.
2. **Tasks and pull requests:** `routine.seen`, and who watches a pull request whose session's owner is away.

## Test plan

- Unit (`moonlet-core/src/routines.rs`): the order of hosts; due times in another zone, over a summer-time change; late, missed and once only; the key.
- Unit (`moonlet-core/src/session/account.rs`): a place counts from the home and the central host alone.
- Daemon, three hosts (`moonletd/tests/routine_runs.rs`): the home stopped at the due time and studio-mini runs it; a host that takes a run and stops, not run again; two hosts seeing one change; the central host away; a message on the home waits; spend over two hosts; a run without write folders or connectors.
- CLI e2e: `--runs-on` waits for the user; an unknown host.
- Desktop (`lib/team.test.ts`): the picker's hosts, the zone line, each card line.
- Desktop e2e: pick a host and see it saved.
- Manual, two real Macs: close the lid before a routine is due, and read its result on the phone.

## Open questions

1. **Late runs.** X132 drops a schedule more than an hour late ("a host that was asleep at 9:00 does not hold the stand-up at 15:00"); ADR 0018 says missed runs catch up. This spec follows the ADR, for the rest of the day. Should it be a choice per routine?
2. **The central host away.** With standing in on, a MacBook that is awake does not run its own routine while the central host is down, so that none runs twice. Is a rare double run better than a missed one?
