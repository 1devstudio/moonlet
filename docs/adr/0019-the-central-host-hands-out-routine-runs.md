# ADR 0019: The central host hands out each routine run, once

- **Status:** proposed (2026-12-27); to be built in [X149](../specs/X149-where-a-routine-runs.md)
- **Builds on:** ADR 0018 (the mesh; comes with pull request #967), whose step 3 this is; [ADR 0014](0014-one-account-across-hosts.md) (members and the central host); [ADR 0017](0017-a-teammate-has-a-chat-per-channel.md) (more than one chat a teammate)
- **Changes:** [X127](../specs/X127-teammates.md)'s "Only the home runs a teammate", for routines

## Context

The user wants to choose the host a routine runs on (2026-12-27), and decided earlier (2026-12-05, ADR 0018) that:

- when that host is offline, another host runs the routine;
- no run is repeated;
- two chats of one teammate never run on different hosts at the same moment.

A host that is asleep and a host that is only cut off look the same from outside, so hosts that each decide for themselves would sometimes both run a routine. A run costs money and may comment on a task or open a pull request, so running one twice is worse than running it late.

## Decision

- **The central host works out when a routine of a synced team is due, and offers the run** to the routine's host, then to itself when standing in is allowed. A host that sees a task or a pull request change tells the central host, which offers the run the same way.
- **A host asks for the run before it starts.** The central host writes the run's key to disk as given to that host, then answers; the host starts only on that answer. A key is given once. An offer nobody asks for in 30 seconds goes to the next host.
- **A run is at most once.** When the answer is lost or the host stops midway, the run shows as unfinished, and nobody repeats it.
- **The central host also keeps the teammate to one place.** It gives no run while the home reports a turn under way, and tells the home to hold messages while a run goes on elsewhere.
- **A routine that allows no stand-in is its host's own.** That host decides by itself, with or without the central host, since no other host may run it.
- **A run away from home is in a routine chat of its own,** with at most the teammate's access, no write folders, and only the connectors the user confirmed on that host.

## Considered options

- **Every host works out the order by itself,** the highest one up running it. Rejected: a host that is cut off thinks it is the highest one up.
- **Give the run, with no asking back.** Rejected: a run given to a Mac that has just gone to sleep is lost, or runs hours later as it wakes.
- **Move the teammate's home for the run.** Rejected: a new home waits for the user's confirmation on that Mac and ends the running chat (X127).
- **Trigger centrally, run on the home.** Rejected: with the lid closed, the run waits as it does today.

## Consequences

- With the central host down, routines that allow a stand-in do not run. ADR 0018's step 4, where another host acts as the centre, removes this.
- A teammate on its home waits while its routine runs elsewhere, up to an hour.
- The daily spend and the sessions limit become sums over hosts, exact only while the hosts reach each other.
- A synced teammate can act on the central host without having its home there. That needs saying when team sync is turned on.
