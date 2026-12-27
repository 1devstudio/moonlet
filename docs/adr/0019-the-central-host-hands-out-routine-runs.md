# ADR 0019: The central host hands out each routine run, once, and a host runs its own when the central host is down

- **Status:** proposed (2026-12-27); to be built in [X149](../specs/X149-where-a-routine-runs.md)
- **Builds on:** ADR 0018 (the mesh; comes with pull request #967), whose step 3 this is; [ADR 0014](0014-one-account-across-hosts.md) (members and the central host); [ADR 0017](0017-a-teammate-has-a-chat-per-channel.md) (more than one chat a teammate)
- **Changes:** [X127](../specs/X127-teammates.md)'s "Only the home runs a teammate", for routines; ADR 0018's "no run is repeated", when two hosts are cut off from each other

## Context

The user wants to choose the host a routine runs on (2026-12-27), and decided earlier (2026-12-05, ADR 0018) that:

- when that host is offline, another host runs the routine;
- no run is repeated;
- two chats of one teammate never run on different hosts at the same moment.

On 2026-12-27 the user added that a routine also runs when the central host is down, on another host, and accepted that it may then rarely run twice.

A host that is asleep and a host that is only cut off look the same from outside, so hosts that each decide for themselves would sometimes both run a routine. A run costs money and may comment on a task or open a pull request, so running one twice is worse than running it late, and the exception below is kept as small as it can be.

## Decision

- **The central host works out when a routine of a synced team is due, and offers the run** to the routine's host, then to itself when standing in is allowed. A host that sees a task or a pull request change tells the central host, which offers the run the same way.
- **A host asks for the run before it starts.** The central host writes the run's key to disk as given to that host, then answers; the host starts only on that answer. A key is given once. An offer nobody asks for in 30 seconds goes to the next host.
- **With the central host down, the routine's host runs its own.** Only a run that is due now, on a host that was awake for it and has not reached the central host for 60 seconds. For a routine set to the central host, that is the teammate's home. A late run always waits for the central host. The host writes the key to its own disk first and reports it later, so the central host does not give it out again.
- **A run given out is at most once.** When the answer is lost or the host stops midway, the run shows as unfinished, and nobody repeats it.
- **The central host also keeps the teammate to one place.** It gives no run while the home reports a turn under way, and tells the home to hold messages while a run goes on elsewhere.
- **A routine that allows no stand-in is its host's own.** That host decides by itself, with or without the central host, since no other host may run it.
- **A run away from home is in a routine chat of its own,** with at most the teammate's access, no write folders, and only the connectors the user confirmed on that host.

## Considered options

- **Run nothing while the central host is down.** This was the first draft. Rejected by the user on 2026-12-27: a routine should not wait for one machine.
- **Any member that is up runs it.** Not possible yet: members reach each other only through the central host, so each would think it is the only one up and all would run it. Step 4 of ADR 0018, with direct links and a ranking, makes it possible.
- **Every host works out the order by itself,** the highest one up running it. Rejected: a host that is cut off thinks it is the highest one up.
- **Give the run, with no asking back.** Rejected: a run given to a Mac that has just gone to sleep is lost, or runs hours later as it wakes.
- **Move the teammate's home for the run.** Rejected: a new home waits for the user's confirmation on that Mac and ends the running chat (X127).
- **Trigger centrally, run on the home.** Rejected: with the lid closed, the run waits as it does today.

## Consequences

- A host that is up and cut off from a central host that is also up runs its routine a second time. The routine's card says so. The two runs can also be at the same moment, on two hosts.
- With the central host and the routine's host both down, nothing runs. ADR 0018's step 4, where another host acts as the centre, removes this.
- A teammate on its home waits while its routine runs elsewhere, up to an hour.
- The daily spend and the sessions limit become sums over hosts, exact only while the hosts reach each other.
- A synced teammate can act on the central host without having its home there. That needs saying when team sync is turned on.
