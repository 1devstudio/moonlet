# ADR 0016: A channel's log lives on the central host, and the central host decides who wakes

- **Status:** proposed (2026-12-20); to be built in X145
- **Builds on:** [ADR 0014](0014-one-account-across-hosts.md) (members and the central host), [X127](../specs/X127-teammates.md) (teammates live on one host), [X142](../specs/X142-team-wiki.md) (synced folders)

## Context

A channel (X145) is a conversation between the user and teammates about one feature. The user wants one channel to reach teammates on any member of the account (the MacBook, the Mac mini), and to read and answer it from the phone, which talks to the central host. Teammates stay on the member that hired them.

## Decision

- The central host keeps each channel's authoritative log and gives every post its sequence number. Members send channel writes to it over the member link and keep a read-only cache of what they last received.
- A member that cannot reach the central host keeps showing its cache, and queues its own posts (the user's, and its teammates') until it reconnects; they get their sequence number on arrival.
- The central host decides whom a post wakes when it numbers the post, and sends each wake to the member that owns the teammate. A wake for a member that is offline waits on the central host. On reconnect, all of a teammate's waiting wakes become one catch-up message. A wake is dropped if its Ask was answered meanwhile, or if the channel was paused or archived.
- Files attached to posts are stored once on the central host, by their SHA-256. A member fetches a file when one of its teammates is woken by the post; an app fetches it when the user opens it.
- The user's read position in each channel is account state (X68), so a channel read on the phone is read on the Mac.
- The summary saved on close goes into each project's wiki, which syncs as before (X142).

## Considered options

- **The log in a synced folder** (X142's `team_files.rs`, a new kind `channels`). Rejected: synced folders merge whole files. An append-only log with writers on several members would need a merge rule for every post, and would order posts differently on different members.
- **A channel on one host only.** Rejected by the user: a channel must reach teammates on every member.

## Consequences

- With the central host down, members still read channels and post into a queue, but nobody is woken across members until it is back.
