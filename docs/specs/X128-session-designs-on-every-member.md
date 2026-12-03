# X128 — Session designs on every member

- **Status:** implemented (untried between two real Macs over Tailscale)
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

- [x] A session design's snapshot is a git tree with the design's folder under `files/` and its side folder (comments, history, built screenshots, the agent's copy of the design system) under `side/`, by X71's rules: no hidden files or folders, no links, no file an agent takes as instructions, 256 MiB at most. (`design/replica.rs` a_session_designs_snapshot_is_its_folder_and_its_comments_and_history)
- [x] `design.toml` keeps its `session`. The snapshot does not say which shelf the design was in: that is the record's `store`.
- [x] The same two folders give the same tree id on every member. (`design/replica.rs` a_session_designs_snapshot_is_its_folder_and_its_comments_and_history, against an id worked out with `git mktree`)
- [x] Applying a snapshot replaces both folders of a copy in one step each, so a reader never sees half of a snapshot, and leaves no stale file. (`design/replica.rs` a_session_designs_copy_takes_both_folders_and_keeps_no_stale_file)

### Records and owners (daemon)

- [x] Each session design has an account record of kind `design` under an id of its own, with `kind = "session"`, `workspace`, `session`, `slug`, `name`, `store` (`moonlet` or `project`) and `tree`. It has no `owner`. Its owner is the member that runs its session: the session is in that member's own state, and the session's record names it as `owner` (X73) on the others. (`copies/sessions.rs` a_design_of_a_session_run_here_is_claimed_and_published_and_another_members_is_copied)
- [x] A member older than X128 reads a record of kind `session` as no item (X71's `Rec::parse`) and passes it on unread.
- [x] The member that owns a session claims each of its session designs that has no record, and publishes a new snapshot within 3 s of a change to either folder settling, as X71's owner does: objects first (`design.offer`), then `tree`.
- [x] A session design removed by its owner has its record deleted, and every copy goes. (`copies/sessions.rs` a_design_removed_here_is_unpublished_and_an_ended_sessions_designs_go_with_their_records)
- [x] A member without an account publishes nothing, as today.
- [x] Every other member keeps a read-only copy of each session design whose record has a `tree`: `files/` in `~/.moonlet/design/.copies/sessions/<session id>/designs/<slug>/`, and `side/` in `.copies/sessions/<session id>/.moonlet/design/<slug>/`. The copies are outside `.sessions/`, so X101's adoption never turns them into workspace designs. (`tests/central_copies.rs` a_session_design_is_copied_to_the_other_member_and_is_its_own_once_the_session_moves_there)
- [x] A copy answers `not_owner` to every RPC that changes a session design, as X71's copies do: `design.write_page`, `design.comment.put` and `.resolve`, `design.snapshot.restore`, `design.viewport`, `design.settle`, `design.check` with `fix`, `design.system.update` and `design.remove`: every design call that names `session` and `slug` and is not one X71 lets through on copies. Reading RPCs work on copies. (`tests/central_copies.rs` a_session_design_is_copied_to_the_other_member_and_is_its_own_once_the_session_moves_there, `design.viewport`)
- [x] `design.list {workspace}` and `artifact.list` on a member that does not run the session give its designs from the copies, with `owner: {worker, name}`, and its project, this member's project of the same identity. On the session's member, `owner` is null. (`tests/central_copies.rs` a_session_design_is_copied_to_the_other_member_and_is_its_own_once_the_session_moves_there)

### When the session moves (X73)

- [x] A member that becomes a session's owner turns each copy it held of that session's designs into the session's own design, in the place this member's project picks (X101), never the place the record names: `.sessions/<session id>/` when the project keeps its session designs in moonlet (made as X101 makes it, with the workspace recorded beside it), else the worktree's design folder. It is put there only when nothing is there yet. A record alone, for a design this member never held a copy of, writes nothing into a session that runs here. The copy then goes from `.copies/`. (`copies/sessions.rs` a_session_that_moved_here_takes_its_copies_and_the_member_it_left_loses_them; `tests/central_copies.rs` a_session_design_is_copied_to_the_other_member_and_is_its_own_once_the_session_moves_there, for `moonlet`)
- [x] A design already in place, made by the session's agent before the copy landed, is kept. The copy's tree goes to `sync-leftovers/design-session-<session id>-<slug>-<YYYYMMDD-HHMMSS>/`.
- [x] A copy older than its record's `tree` is brought up to date first. A record with no tree yet makes nothing.
- [x] While a session is still here but the account says another member owns it, this member neither publishes nor removes its designs, so it never puts an older tree over the new owner's. Neither does it while the session's designs cannot be listed (a config it cannot read, a worktree not there yet). A second record this member made for one design goes. (`copies/sessions.rs` a_session_whose_designs_cannot_be_read_unpublishes_nothing_and_a_second_record_of_mine_goes)
- [x] The member a session left keeps its `.sessions/<session id>/` designs as copies: each leaves `.sessions/` and is copied again into `.copies/` from the record's tree. A change it made there that it never published is kept in `sync-leftovers/` first. A design kept in the worktree also stays in the worktree, which becomes the session's copy (X72). (`copies/sessions.rs` a_session_that_moved_here_takes_its_copies_and_the_member_it_left_loses_them)
- [x] A session handed over keeps its designs on the member it left. X101's adoption on start, archive and project removal turns a session's `.sessions/` designs into workspace designs only when the account says the session has ended (archived or deleted), or, with no account, when this member no longer has it. Before X128 it also adopted them on the member a session merely moved away from. (`tests/central_copies.rs` a_session_handed_to_another_member_keeps_its_designs_on_the_member_it_left)

### Archive

- [x] Archiving a session on its owner turns its designs into workspace designs (X101, X114), and the session design records are deleted once the account says the session ended, so the copies go from every member. (`tests/central_copies.rs` archiving_a_session_removes_its_design_copies_from_the_other_member)

### The app

- [x] Hosts list the same session design once each, with its id `design:session:<session>:<slug>`. The Artifacts list and Design mode show it once: the owner's row while the owner answers, otherwise the first copy's. (`lib/designCopies.test.ts` lists a session design copied to every member once: from its session's Mac while it answers, else one copy (X128); `lib/artifacts.test.ts` lists a session design once while its session's Mac is away, from the first copy (X128))
- [x] A copy's row says "from <owner's name>". The design opens read only, as an X71 copy does, with the line "A copy from <owner's name> · read only · moves with its session". It has no **Move here**: it moves with its session. (`lib/designCopies.test.ts` says it moves with its session, and offers no Move here)

## UI

The design screen on a copy of a session design:

```
Team on the phone                         from MacBook
A copy from MacBook · read only · moves with its session
```

## Protocol and RPCs

- The account record kind `design` gains `kind = "session"` with the fields `session` and `store`, and no `owner`.
- `design.list {workspace}` gains `owner: {worker, name} | null` and `owner_agent` on session designs, as on workspace designs (X71); `artifact.list` lists the copies.
- `design.offer` and `design.fetch` are unchanged.

## Data and config

- `~/.moonlet/design/.copies/sessions/<session id>/`: this member's read-only copies of another member's session designs, laid out like `.sessions/<session id>/`.
- `~/.moonlet/design/.store/session-copies.json`: what this member keeps of each session design, by record id: its session, slug, tree and whether it publishes it. X71's `copies.json` is untouched, so an older daemon never reads these.

## Security considerations

- X71's rules hold for session design packs: worker links only, quarantine, no links, no `..`, no hidden folders, no `claude*.md` / `agents*.md`, 256 MiB.
- A copy is never in a session agent's `--add-dir`. Only `.sessions/<session id>/` is added (X101), and a copy reaches that folder only once this member owns the session.
- A copy put into a worktree (`store = "project"`) goes only into the project's design folder, inside the worktree (X65's `[design] dir` rules), through `fsx` handles that never follow a link.

## Out of scope

- Editing a copy, or merging edits made on two members. The session's owner alone writes.
- A separate **Move here** for a session design. It follows its session.
- The phone's Design view.

## Test plan

- Core (`design/replica.rs`): a_session_designs_snapshot_is_its_folder_and_its_comments_and_history (tree id against one worked out with `git mktree`), a_session_designs_copy_takes_both_folders_and_keeps_no_stale_file.
- Daemon unit (`copies/sessions.rs` `plan`): a_design_of_a_session_run_here_is_claimed_and_published_and_another_members_is_copied, a_session_that_moved_here_takes_its_copies_and_the_member_it_left_loses_them, a_design_removed_here_is_unpublished_and_an_ended_sessions_designs_go_with_their_records.
- Daemon integration with two members (`tests/central_copies.rs`): a_session_handed_to_another_member_keeps_its_designs_on_the_member_it_left (red before the fix), a_session_design_is_copied_to_the_other_member_and_is_its_own_once_the_session_moves_there, archiving_a_session_removes_its_design_copies_from_the_other_member.
- Desktop Vitest (`lib/designCopies.test.ts`, `lib/artifacts.test.ts`): one row for a session design that several hosts list; a copy's line and no **Move here**.
- Manual: two real Macs, the journey above.

## Known gaps

- A design made in the last moments before its session moves, never published, stays only on the member the session left, in `.sessions/`, until the session ends there and X101 adopts it.

## Not covered by a test yet

- Installing a copy into the worktree (`store = "project"`) when the worktree the member took lacks the design.
- The leftovers written when a moved session's design is already in place, and when the member a session left had unpublished changes.
