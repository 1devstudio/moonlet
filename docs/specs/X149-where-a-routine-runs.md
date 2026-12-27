# X149 — Where a routine runs

- **Status:** draft
- **Priority / phase:** P1 · phase 4 (step 3 of the mesh, ADR 0018)
- **PRD refs:** X127 teammates, X132 routines and limits
- **Related ADRs:** [0019](../adr/0019-the-central-host-hands-out-routine-runs.md) (how a run is handed out), 0018 (the mesh; comes with pull request #967), [0017](../adr/0017-a-teammate-has-a-chat-per-channel.md) (a chat per channel), [0014](../adr/0014-one-account-across-hosts.md)
- **Depends on:** pull request #967 (X127 Step 2: team sync, the home, the synced folder) and [X148](X148-agents-define-routines.md)
- **Changes:** X132's "does not run more than an hour late", for a synced team; X127's "Only the home runs a teammate", for routines

## Summary

A routine runs on the host its teammate lives on, its home. When that is a MacBook with its lid closed, nothing runs. This spec lets the user pick the host of each routine, and lets another host stand in when that one is away, as the user decided on 2026-12-05 (ADR 0018). When the central host is down, another host runs the routine too, which the user decided on 2026-12-27.

It works for a workspace with team sync on. Without it a teammate exists on one host only, and its routines run there as before.

## User journey

The account has the central host `studio-mini` and `Alex's MacBook Pro`. Mira's home is the MacBook. Team sync is on.

1. In Mira's Routines tab the user opens "Stand-up", at 9:00. **Runs on** says "Where Mira lives (Alex's MacBook Pro)", and under it **If it is away, run on studio-mini** is on.
2. The next day the lid is closed at 9:00. The stand-up runs on studio-mini. The user reads it on the phone. The routine's card says "Ran today 9:00 on studio-mini · Alex's MacBook Pro was asleep".
3. The user sets **Runs on** to studio-mini for "Nightly check". It runs there every night, with the MacBook open or closed.
4. One morning studio-mini is off. The stand-up is due on the MacBook, which is open: it runs there by itself, and the card says "Ran today 9:00 on Alex's MacBook Pro · studio-mini could not be reached".
5. "Sign in to the bank export" needs the MacBook's browser, so the user turns **If it is away…** off. With the lid closed at its time it waits, and the card says "Waiting for Alex's MacBook Pro".
6. The user tells an agent "run Mira's nightly check on the mini". It runs `moonlet team routine set Mira "Nightly check" --runs-on studio-mini`, and the change waits for the user to allow it.

## Behaviour and acceptance criteria

### Picking the host

- [ ] A routine has a place: the host it runs on, or none for the teammate's home, and whether another host stands in. A routine with no place set runs on the home, with standing in on.
- [ ] A routine that runs on the home follows the home when it moves.
- [ ] The hosts to pick from are the account's members. A cloud machine is none of them.
- [ ] A place counts only when set on the teammate's home or the central host, as the teammate's access does. From another host it is refused, naming those two.
- [ ] A host that left the account reads as the home, and the card says "studio-mini is no longer in the account: runs where Mira lives".
- [ ] With team sync off, **Runs on** is not offered. The dialog says "Runs on this Mac. Turn on team sync to pick another host.", linking to the setting.

### Which host runs it

- [ ] The order is the routine's host, then the central host when standing in is on. For a routine set to the central host, the one that stands in is the teammate's home. (ADR 0018's ranking replaces both once step 4 is built.)
- [ ] A host is passed over when the central host does not reach it, when it said it is going to sleep, or when it did not take the run within 30 seconds.
- [ ] **While the central host is reached, no run happens twice.** Each run has a key: the routine and the time it was due, or the routine and what set it off. The central host gives each key to one host, once (ADR 0019).
- [ ] A run a host took and did not finish, because it went to sleep or its daemon stopped, is not run again. The card says "Started 9:00 on Alex's MacBook Pro, did not finish".
- [ ] **With the central host down, the routine's host runs it by itself.** It does so when the run is due, it was awake then, and it has not reached the central host for 60 seconds. The card says so. A routine set to the central host runs on the teammate's home the same way, when standing in is on.
- [ ] A late run is never started that way: a host that wakes at 11:20 and cannot reach the central host waits for it, as the 9:00 run was probably done elsewhere. When the central host is back the same day and gave the key to nobody, the run goes on late.
- [ ] A host tells the central host the keys it ran by itself once it reaches it, and the central host gives those to nobody.
- [ ] Two hosts that are both up and cut off from each other can both run a routine. The card then says "Ran twice: on Alex's MacBook Pro and on studio-mini, which could not reach each other".
- [ ] With the central host and the routine's host both down, nothing runs until step 4 of ADR 0018: the other members have no link to each other, so none can tell who is up. The card says "Missed: no host was up", or the run goes on late the same day.
- [ ] With standing in off, the routine's host runs it by itself, whether or not it reaches the central host.

### When

- [ ] A schedule is in the time zone of the routine's host, whichever host runs it. With a host picked in another zone the dialog says "9:00 on devbox is 11:00 here". Each member tells the central host its zone's name, so summer time is right while it is away.
- [ ] A run no host could take when due runs once, late, when the first host that may run it is back on the same day in that zone. It says so: "Due 9:00, run at 11:20". After midnight it is not run, and the card says "Missed yesterday: no host was up".
- [ ] The late run is for every routine; there is no setting for it.
- [ ] A routine due several times while every host was away runs once.
- [ ] A task or pull request routine is handed out the same way by whichever host saw the change. When two hosts see one change, it runs once. With the central host down, a host that sees a change runs the routines that are its own, and keeps the others for the central host, for the same day.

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

- For the central host the switch says "If it is away, run where Mira lives (Alex's MacBook Pro)". It is not shown when that is the central host too.
- With the switch off: "It waits until Alex's MacBook Pro is back, for the rest of the day."
- The routine's card has one line for where and when it last ran, or why it did not.
- The phone shows both and changes neither, in this version.
- A design comes before the build: the dialog, the card's lines and the waiting message.

## Protocol and RPCs

- `Routine.place`: `{host?, stand_in}`; `Routine.last_run`: `{key, due, host, state, text?}`, with `state` one of `waiting`, `running`, `done`, `unfinished`, `missed`, `skipped`; `alone` when the host ran it without the central host, and `also_on` with the other host when it ran twice.
- Account record `routine_place`, by routine id: `host`, `stand_in`. A record of its own because it counts from the home and the central host only, while `routine` counts from every member.
- Over the member link: `routine.offer`, `routine.take`, `routine.ended`, `routine.ran_alone` (the keys a host ran by itself), `routine.seen` (a change a host saw), and `routine.stop` (ADR 0019).
- `team.confirm_connectors {id}`: from that Mac's own app only, as `team.confirm_home`.
- `team.update` takes `place` within `routine`. A phone's is dropped.
- A member or a central host from before this neither offers nor takes runs: routines then run on the home, as in X127.

## Data and config

- The central host keeps the run keys it gave out for 7 days in `routine-runs.json` (0600), written before a run is given.
- Each host keeps the keys it ran by itself in a file of the same kind, written before the run starts, until the central host has them.
- Each host keeps its routine chats and confirmed connectors in `team.json`.

## Security considerations

This needs a security read before code, as ADR 0018 asks of new surfaces.

- **A picked host is a grant:** the teammate may then act on that machine. So only the home and the central host set it, and an agent's choice waits for the user.
- **Standing in** lets every synced teammate's routines act on the central host. The confirmation that turns team sync on must say so, and a workspace where it is already on asks once before the first such run.
- A run offered to a member comes from its central host only, and names a routine the member has on its own log: the member takes the text from there, never from the offer.
- `routine.seen` carries a task's key and title or a pull request's address, which other people write: cleaned as in X132.
- A member can already write any routine's text (X127), so a compromised member can have the central host run it, within the teammate's access. ADR 0014 accepts that trust is the weakest member's; the missing write folders and connectors are what bound it.

## Out of scope

- Ranking the hosts, and a third host that runs a routine while the central host and the routine's host are both down (ADR 0018, step 4: it needs direct links between members).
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
- Daemon, three hosts (`moonletd/tests/routine_runs.rs`): the home stopped at the due time and studio-mini runs it; a host that takes a run and stops, not run again; two hosts seeing one change; the central host down, the routine's host running it alone and the key not given again; a host that wakes late with the central host down and waits; two hosts cut off from each other, the double run named on the card; a message on the home waits; spend over two hosts; a run without write folders or connectors.
- CLI e2e: `--runs-on` waits for the user; an unknown host.
- Desktop (`lib/team.test.ts`): the picker's hosts, the zone line, each card line.
- Desktop e2e: pick a host and see it saved.
- Manual, two real Macs: close the lid before a routine is due, and read its result on the phone.

## Decided

1. **Late runs** (2026-12-27): a missed run goes on once, any time the same day, as ADR 0018 says and unlike X132's one hour. The user was told this is the default and did not object.
2. **The central host down** (2026-12-27): the user wants the routine to run on another host, and accepts that it may rarely run twice.

## Open questions

None.
