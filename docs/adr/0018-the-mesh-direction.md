# ADR 0018: Hosts form a mesh: the team, its files and its settings are the same on every host, and the centre can move

- **Status:** proposed (2026-12-19); its first slice is Step 2 (1DE-79), "the same team on every host"
- **Status of step 2:** built (2026-12-20). Its specs: [X127](../specs/X127-teammates.md) (the team on the account log, team sync, the home host, the team folder, nightly work, the app), [X55](../specs/X55-git-settings.md) (the account-wide Git fields), [X142](../specs/X142-team-wiki.md) (the synced folder's kinds) and [X89](../specs/X89-every-host-runs-heavy-commands.md). Steps 3 to 7 are not built.
- **Changes:** [ADR 0014](0014-one-account-across-hosts.md)'s "The user picks it and can move it to another member later" (once step 4 is built, the user ranks the hosts and the highest-ranked host that is up acts as the central host), its "If the central host itself is offline, the phone shows that, and nothing else: the user accepts this" (the phone then tries the members in rank order), its "Members exchange the changes the other has not seen through the central host" (members also link to each other directly), and its "Every member holds every secret moonlet owns" (a teammate's token stays on its host). Whether a phone paired with every member puts new secrets on each member is left to step 4's ADR. [X89](../specs/X89-every-host-runs-heavy-commands.md)'s "Direct links between members can come later" (they become the direction). [X127](../specs/X127-teammates.md)'s `team.json`, "the teammates of this host, and each one's secret": the teammate list is the account's, and only the secret stays on its host.
- **Builds on:** [ADR 0014](0014-one-account-across-hosts.md) (members, the central host, the account log, "trust is the weakest member's"), [ADR 0015](0015-sessions-follow-the-user.md) (sessions follow the user), [X142](../specs/X142-team-wiki.md) (the team wiki's folder sync, shipped in 0.2.11) and [X89](../specs/X89-every-host-runs-heavy-commands.md) (which names the central host as a single point and direct links as the direction).

## Context

The user's picture of moonlet, as they described it on 2026-12-05:

- Hosts and workers form a mesh the user does not have to think about. They work from the desktop or the mobile app. An indicator may show where a session runs.
- Projects, teammates, default models and settings are global: every host has the same.
- Hosts may be always on (a Mac mini) or laptops that go offline at any time.
- Sessions prefer the machine the user sits at, because a sign-in needs a browser there. Otherwise the mesh picks by capability (iOS work needs macOS), load and free disk.
- Routines still run when the host that defined them is offline.
- Sessions, sign-ins and agents can be managed from any client.
- The user's own devices come first. A cloud part is for what devices cannot do.

Today the account log, session ownership, hand-over, ranking for heavy commands, and sign-ins that open where the user is exist (ADR 0014, ADR 0015, X89). What is missing:

- **Teammates, routines, settings and the wiki are per host.** The wiki's folder sync (X142) is the first exception.
- **Routines run only on their host,** and are skipped when more than an hour late.
- **There is a fixed centre.** The user picks one central host. Log exchange, ownership changes and phone traffic all go through it.
- **The phone shows "offline"** when the central host is down.
- **Placing sessions** is ranked for heavy commands only. Free disk and tool capability are not tracked.
- **Sign-in from any client** is not there. Claude Code sign-in is per host, and some MCP sign-ins on remote hosts are cancelled.

## Decision

### The team is global

All decided by the user on 2026-12-05.

- **Every host writes.** There is no owner with read-only copies of team data.
- **The teammate list, `TEAM.md` and each teammate's whole folder are the same on every host,** not only `memory/`, through the account log and the folder sync that X142 introduced, within a list of allowed paths, and a teammate's folder is offered only by its home host, except `MEMORY.md` and `TEAM.md`.
- **Nightly copies live on the central host** and sync to all hosts.

### Teammates run like sessions

All decided by the user on 2026-12-05.

- **A teammate's chat runs on one host at a time,** the way other sessions do.
- **A teammate may have several chats** (SAN-11, side chats opened as tabs). The rule holds for each chat.
- **Two chats of one teammate never run on different hosts at the same moment.**
- **Teammates read and write their own folders, the wiki included, without asking.**

### Conflicts

- **The same file changed on two hosts:** the latest change wins. The other version is set aside and the file is marked. The teammate that next opens the file resolves it. Decided by the user on 2026-12-05.

### Guards for the folder sync

All decided by the user on 2026-12-05.

- **Agent files never travel.**
- **No links are followed.**
- **There is a size limit.**
- **Step 2's plan carries this out as a list of allowed paths,** not a list of files kept out. Claude Code reads more files from a working folder with each release, so a list of what to keep out would go stale.

### Routines

- **When the host that runs a routine is offline, another host runs it.** Decided by the user on 2026-12-05; the example was a MacBook that is offline, its routines running on the central host.
- **Step 3 carries it out by rank,** the highest-ranked host that is up. Each run has a run key, so no run is repeated.

### The centre can move

- **Decided by the user on 2026-12-19,** as step 4 of the plan written with them on 2026-12-05:
  - the user ranks the hosts once;
  - the highest-ranked host that is up acts as the central host;
  - the phone pairs with every member and tries them in rank order;
  - members link to each other directly, which X89 deferred.
  - Step 4 gets its own ADR and a security read before any code.

## Steps

Each one is useful on its own.

1. **Team wiki on every host.** Pages, `index.md`, nightly copies, the team-wide prompt rules, and a Wiki page in the desktop and mobile apps. Done: [X142](../specs/X142-team-wiki.md), shipped in 0.2.11.
2. **Make the team global.** The teammate list, `TEAM.md`, each teammate's whole folder, routines' definitions and app settings, shared on the account log and the folder sync. A host that was asleep catches up on wake. Nightly copies kept on the central host.
3. **Routines run by rank,** with a run key, and missed runs catch up.
4. **The centre can move.** Ranked hosts, a phone that pairs with every member, and direct links between members.
5. **Session placement.** Hosts advertise OS, tools and free disk. Projects state what they need. The host the user sits at is preferred. The heavy-command ranking is extended to sessions.
6. **Sign-in from any client.** Claude Code sign-in and the remaining MCP cases are forwarded to the device in the user's hand.
7. **A teammate moves between hosts** the way a session does, each chat on one host at a time. It needs steps 2 and 4.
8. **Later: an optional cloud part.**

## Considered options

- **An owner host with read-only copies of team data.** Rejected by the user on 2026-12-05. Every host writes instead.

## Consequences

- **Trust is the weakest member's** (ADR 0014). A member can steer a teammate on every host through its memory and notes, as the wiki already can. Two kinds of field count from the centre alone: a teammate's access fields, which widen what it may reach or spend, and the Git archive settings. They count from the central host. The access fields also count from the teammate's home host.
- **The central host's word stands for the user's.** Setup approvals, the team and wiki switches, purges, the Git archive settings and a teammate's access fields count because the central host wrote them, and today the user picks that host. Step 4 keeps that: only the user sets the ranking, a host standing in as centre does not get the right to write those permissions, and step 4 gets its own ADR and a security read before any code.
- **A routine run away from its teammate's home has no more access than at home.** It runs with at most the teammate's access fields, no write folders and only the connectors the user confirmed on that host. Step 3 says how.
- **Secrets stay put.** A teammate's token and its write folders never leave their host.
- **The centre is still a single point until step 4.** While the central host is away, nothing is exchanged, and each host works on its own copy.
- **New surfaces get a security read first.** Steps 4 and 6 bring members that listen for each other, a phone paired with every member, and sign-ins forwarded between devices. Each gets a security read before code.
