# X128 — Session designs on every member

- **Status:** draft
- **Priority / phase:** P1 · phase 4 (sessions across machines)
- **PRD refs:** X65 (Design mode: session designs), X71 (designs on every member), X101 (session designs outside the project), X73 (sessions move between members)
- **Related ADRs:** [0014](../adr/0014-one-account-across-hosts.md) (one account across hosts), [0013](../adr/0013-design-systems-and-designs.md) (design systems and designs)
- **Depends on:** [X71](X71-designs-on-every-member.md) (snapshots, the store, `design.offer` / `design.fetch`), [X72](X72-session-copies-on-the-central-host.md) (session records with an owner), [X73](X73-sessions-follow-you.md) (hand-over and take)

## Summary

X71 puts a read-only copy of every design system and workspace design on every member of the account, but it leaves session designs out. A session design made on the MacBook is not on the Mac mini, so the mini's Design mode, Artifacts list and phone cannot show it while the MacBook is asleep. A session whose project keeps its designs in `~/.moonlet/design` (X101) is worse off: when the session moves to another member (X73), its designs stay behind. The member it left then sees a session it no longer has and turns those designs into workspace designs at its next start.

X128 makes each session design an X71 item. Its **owner is the member that owns its session**, as the session's account record says, so the owner changes when the session moves, with no **Move here** of its own. Every other member keeps a read-only copy. When a session moves to a member, that member's copy becomes the session's own design: it goes into `~/.moonlet/design/.sessions/<session id>/`, or into the worktree when the worktree lacks it. Designs in both stores are items. A design kept in the worktree is copied too, so other members see it before it is committed and pushed.

## User journey

1. The MacBook and `studio-mini` are members of one account. On the MacBook, in the session "Session labels" of the project moonlet (`[design] store = "moonlet"`), the agent makes the design "Team on the phone".
2. Within a few seconds, `studio-mini`'s Artifacts list and Design mode list "Team on the phone", marked "from MacBook". It opens read only from `studio-mini`'s own copy. The MacBook's sleep makes no difference.
3. The agent edits two pages. `studio-mini`'s copy shows the edits a few seconds after they settle.
4. The MacBook goes to sleep with the session idle, and the session moves to `studio-mini` (X73). There, "Team on the phone" opens in the session's Design tab as its own design, not a copy. The agent can edit it, and it keeps its comments and history.
5. The MacBook wakes. It lists "Team on the phone" as a copy from `studio-mini`. It has not turned it into a workspace design.
6. The user archives the session on `studio-mini`. Its designs become workspace designs (X101, X114), which are X71 items, and the session design copies go from every member.

## Behaviour and acceptance criteria

A **session design** is one design of one session, in one of its shelves (X101): the session's own folder `~/.moonlet/design/.sessions/<session id>/designs/<slug>/`, with its side folder `.sessions/<session id>/.moonlet/design/<slug>/`, or the worktree's design folder `<worktree>/<dir>/<slug>/`, with its side folder `<worktree>/.moonlet/design/<slug>/`.

### What a session design's snapshot holds (core)

- [ ] A session design's snapshot is a git tree with the design's folder under `files/` and its side folder (comments, history, built screenshots, the agent's copy of the design system) under `side/`, by X71's rules: no hidden files or folders, no links, no file an agent takes as instructions, 256 MiB at most.
- [ ] `design.toml` keeps its `session`. The snapshot does not say which shelf the design was in: that is the record's `store`.
- [ ] The same two folders give the same tree id on every member.
- [ ] Applying a snapshot replaces both folders of a copy in one step each, so a reader never sees half of a snapshot, and leaves no stale file.

### Records and owners (daemon)

- [ ] Each session design has an account record of kind `design` under an id of its own, with `kind = "session"`, `workspace`, `session`, `slug`, `name`, `store` (`moonlet` or `project`) and `tree`. It has no `owner`. Its owner is the `owner` of its session's record, counted as X73 counts it.
- [ ] A member older than X128 reads a record of kind `session` as no item (X71's `Rec::parse`) and passes it on unread.
- [ ] The member that owns a session claims each of its session designs that has no record, and publishes a new snapshot within 3 s of a change to either folder settling, as X71's owner does: objects first (`design.offer`), then `tree`.
- [ ] A session design removed by its owner has its record deleted, and every copy goes.
- [ ] A member without a central host, or a session of a project with no identity (one that is this member's alone, X72), publishes nothing, as today.
- [ ] Every other member keeps a read-only copy of each session design whose record has a `tree`: `files/` in `~/.moonlet/design/.copies/sessions/<session id>/designs/<slug>/`, and `side/` in `.copies/sessions/<session id>/.moonlet/design/<slug>/`. The copies are outside `.sessions/`, so X101's adoption never turns them into workspace designs.
- [ ] A copy answers `not_owner` to every RPC that changes a session design, as X71's copies do: `design.write_page`, `design.comment.put` and `.resolve`, `design.snapshot.restore`, `design.viewport`, `design.settle`, `design.check` with `fix`, `design.system.update` and `design.remove`. Reading RPCs work on copies.
- [ ] `design.list {session}` and `artifact.list` on a member that does not own the session give its designs from the copies, with `owner: {worker, host_label}`. On the owner, `owner` is null.

### When the session moves (X73)

- [ ] A member that becomes a session's owner turns each copy of that session's designs into the session's own design: one with `store = "moonlet"` goes to `.sessions/<session id>/` (made as X101 makes it, with the workspace recorded beside it). One with `store = "project"` goes into the worktree's design folder only when the worktree lacks it, since the worktree the member took normally carries it. The copy then goes from `.copies/`.
- [ ] A design already in place, made by the session's agent before the copy landed, is kept. The copy's tree goes to `sync-leftovers/design-session-<session id>-<slug>-<YYYYMMDD-HHMMSS>/`.
- [ ] A copy older than its record's `tree` is brought up to date first. A record with no tree yet makes nothing.
- [ ] The member a session left keeps its `.sessions/<session id>/` designs as copies: each moves to `.copies/`. A change it made there that the new owner never received is kept in `sync-leftovers/` first, by X71's late-tree rule.
- [ ] A session handed over keeps its designs on the member it left. X101's adoption on start, archive and project removal turns a session's `.sessions/` designs into workspace designs only when the account says the session has ended (archived or deleted), or, with no account, when this member no longer has it. Today it also adopts them on the member a session merely moved away from.

### Archive

- [ ] Archiving a session on its owner turns its designs into workspace designs (X101, X114), and the owner then deletes their session design records, so the copies go from every member.

### The app

- [ ] Hosts list the same session design once each, with its id `design:session:<session>:<slug>`. The Artifacts list and Design mode show it once: the owner's row while the owner answers, otherwise a copy's.
- [ ] A copy's row says "from <owner's name>". The design opens read only, as an X71 copy does, with the line "A copy from <owner's name> · read only". It has no **Move here**: it moves with its session.

## UI

The design screen on a copy of a session design:

```
Team on the phone                         from MacBook
A copy from MacBook · read only · moves with its session
```

## Protocol and RPCs

- The account record kind `design` gains `kind = "session"` with the fields `session` and `store`, and no `owner`.
- `design.list {session}` and `artifact.list` gain `owner: {worker, host_label} | null` on session designs.
- `design.offer` and `design.fetch` are unchanged.

## Data and config

- `~/.moonlet/design/.copies/sessions/<session id>/`: this member's read-only copies of another member's session designs, laid out like `.sessions/<session id>/`.
- `~/.moonlet/design/.store/copies.json` (X71) also keeps the session design copies, under their record ids.

## Security considerations

- X71's rules hold for session design packs: worker links only, quarantine, no links, no `..`, no hidden folders, no `claude*.md` / `agents*.md`, 256 MiB.
- A copy is never in a session agent's `--add-dir`. Only `.sessions/<session id>/` is added (X101), and a copy reaches that folder only once this member owns the session.
- A copy put into a worktree (`store = "project"`) goes only into the project's design folder, inside the worktree (X65's `[design] dir` rules), through `fsx` handles that never follow a link.

## Out of scope

- Editing a copy, or merging edits made on two members. The session's owner alone writes.
- A separate **Move here** for a session design. It follows its session.
- The phone's Design view.

## Test plan

- Core (`design/replica.rs`): a session design's tree id for a fixed pair of folders, compared with a literal. `side/` holds comments and history. Hidden files and links are left out. Applying a tree replaces both folders.
- Daemon unit (`copies.rs` `plan`): a session's owner publishes its designs, another member copies them, and a member that becomes the owner installs its copies.
- Daemon (`moonletd/tests/daemon.rs`): adoption on start leaves a moved-away session's designs alone while the account says the session lives (red before the fix).
- Daemon integration with two members (`tests/design_sync.rs`): a session design made on one member is in the other's `design.list {session}` with `owner`; an edit reaches the copy; a copy refuses `design.write_page` with `not_owner`; after the session moves, its design opens on the new owner as its own; archiving deletes the copies.
- Desktop Vitest (`lib/artifacts.test.ts`): one row for a session design that two hosts list, the owner's while it answers.
- Manual: two real Macs, the journey above.
