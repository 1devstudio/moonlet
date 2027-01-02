# X55 — Git settings

- **Status:** implemented (2026-10-19; checked with e2e and screenshots of the e2e app, remote hosts untried)
- **Priority / phase:** P1 · phase 3
- **PRD refs:** X5 (sessions and branches), X13 (pull the base branch), X23 (archive confirm), X43 (settings page), D2 (commit), X2 (pull requests), R1 (remote hosts)
- **Related ADRs:** none

## Summary

Settings gains a **Git** page under App: how new sessions name and start their branches, what archiving a session does with its worktree folder and branch, how the Commit and Create pull request dialogs start, and how base branches are kept current. Each host keeps its own Git settings in its daemon, so sessions an agent opens through the daemon follow them too. Since Step 2, the branch prefix and the archive settings are the account's, the same on every Mac (see "Account-wide fields"); the rest stay each host's own. Archiving also learns to warn before it removes work that exists only on this machine: uncommitted files, and commits not on origin.

## User journey

1. The user opens Settings › Git. A switch at the top picks the host (This Mac, or a connected remote host such as `devbox`); the page shows that host's settings.
2. Under **New sessions** they set a branch prefix (`marcin/`, empty for none) and whether new branches start from the local `main` or from `origin/main` after a fetch. The worktrees folder is shown with Reveal in Finder.
3. Under **Archiving a session** they choose whether the worktree folder is removed or kept, what happens to the local branch (Ask each time, Keep, Delete when its PR merged, Always delete), whether a merged PR's branch is also deleted on origin, and whether moonlet warns before losing unpushed work.
4. Under **Commits and pull requests** they choose how the Commit dialog's "Stage all changes first" and the Create pull request dialog's "Draft" start.
5. Under **Keeping base branches current** they choose how often projects fetch from origin (5 min, 15 min, Manually) and whether a base branch that is only behind origin is fast-forwarded without a click.
6. Later, archiving a session with uncommitted files or unpushed commits shows them in the archive prompt, with "Push, then archive" and "Archive anyway".

## Behaviour and acceptance criteria

### Page and storage

- [x] The nav's App group lists **Git** after Agents, with a branch icon. The breadcrumb reads `Settings › Git`.
- [x] The heading reads "Git" with "Branches, worktrees and archiving. Each host keeps its own, so sessions an agent opens follow them too." On a host whose account has other Macs it reads "Branches, worktrees and archiving. A change to the branch prefix or the archive settings counts on all your Macs. The rest each Mac keeps its own, so sessions an agent opens follow them too.", and on this Mac the section Archiving a session says "A change here counts on all your Macs." (`lib/gitSettings.test.ts` "says that a change to the account's fields counts on all Macs, where there are others", "knows other Macs by a central host, or on the central host by its members", "says above the archive settings what a change does, or where to make it")
- [x] A Host switch lists This Mac and each connected remote host by its label; it is hidden when there is no remote host. Picking one shows that host's settings.
- [x] Settings save as soon as they change, through the host's daemon (`git.set_settings`), and survive an app restart and a daemon restart.
- [x] A daemon that does not know `git.settings` (older than this change) shows "<host>'s moonletd is too old for Git settings. Reinstall the helper from Hosts." and the defaults are used for that host.
- [x] Each setting is found by Search settings, under `App › Git`.

### Commits and pull requests

- [x] "Stage all changes before committing" (default on): the Commit dialog's "Stage all changes first" starts this way for sessions on that host.
- [x] "Open pull requests as drafts" (default off): the Create pull request dialog's "Draft" starts this way for sessions on that host.

### New sessions

- [x] "Branch prefix" (default `moonlet/`) is put before the name of every new session branch the daemon derives from the session name. Empty means none. A branch given explicitly (an existing branch, a task's branch template, a PR) is used as is.
- [x] A project's `branch_prefix` in `.moonlet/config.toml` wins over the host's prefix. The project page's Git section edits it.
- [x] Under the field, a preview shows `<prefix>add-search-to-the-product-list`.
- [x] A prefix git would reject shows an error and is not saved: spaces or any of `~ ^ : ? * [ \` ("Branch names cannot hold spaces or ~ ^ : ? * [ \"), `..`, `//` or `@{` ("Branch names cannot hold .., // or @{"), a first character of `/`, `.` or `-` ("Start with a letter or digit."), or a part that starts with `.` or ends with `.lock` before a `/` ("No part can start with . or end with .lock"). Control characters are refused with the first message. The daemon refuses the same prefixes. A valid prefix is saved when the field is left, on Enter, or when the page closes.
- [x] "Start new branches from" offers `main` (default: the local branch as it is) and `origin/main` (fetches the base branch first). With `origin/main`, a session started without an explicit start point begins at the fetched `origin/<base>`, and its branch does not track `origin/<base>`. When the fetch fails, it starts from the local base branch.
- [x] The composer's default start item reads "Start from origin/main (default)" when the host starts from origin.
- [x] "Worktrees folder" shows `~/.moonlet/worktrees/‹project›/‹session›`; Reveal in Finder opens it on This Mac and is absent for a remote host.

### Archiving a session

- [x] "Worktree folder": Remove (default) or Keep. Kept folders stay on disk and the archive prompt says so; unarchiving reuses them (as today).
- [x] "Local branch": Ask each time (the prompt's "Also delete the branch" checkbox, as today), Keep, Delete when its PR merged (default), Always delete. The hint under it explains the picked option. A kept folder keeps its branch (it is checked out there), and the project's base branch is never deleted. A branch already deleted, as `gh pr merge --delete-branch` leaves it, does not stop the archive; git failing to read the repository still does. (daemon tests `archiving_a_session_whose_branch_is_already_deleted_archives_it`, `archiving_stops_when_git_cannot_read_the_branch`)
- [x] With "Delete when its PR merged", the branch is deleted when the session's PR is known to be merged, and kept otherwise. The prompt says which.
- [x] "Also delete the branch on origin" (default off): when the session's PR merged and the local branch is deleted, `origin/<branch>` is deleted too. A failure to delete it on origin does not stop the archive; it shows as a toast. A branch origin no longer has, as after GitHub deleted a merged PR's branch, is not a failure; an origin not reached still is. It is deleted only while origin has it at the merged PR's head commit (the daemon's, else the app's `merged_head`): one that moved on, or whose head isn't known, stays, and the toast says why. (`git.rs` tests `a_branch_pushed_to_after_its_merge_stays_on_origin`, `a_branch_stays_on_origin_without_a_merged_head`; daemon test `archiving_keeps_on_origin_a_branch_that_moved_on_after_its_merge`) (daemon test `archiving_reports_no_origin_error_when_origin_already_deleted_the_branch`; `git.rs` test `a_branch_origin_already_deleted_is_told_from_an_origin_not_reached`)
- [x] "Warn before losing unpushed work" (default on): before archiving, moonlet reads the session's uncommitted files (shown when the folder will be removed) and its commits not on origin (shown when the folder is removed or the branch deleted). Commits not on origin are those on the session's branch, or on a detached HEAD, that no other branch or remote has. It is the session's branch even when an agent checked out another one in the folder: that other branch is kept, and its commits with it. A merged PR's head commit, and every commit it contains, counts as on origin: GitHub keeps it after a squash merge and once the branch is deleted. (`git.rs` tests `commits_on_a_branch_the_worktree_moved_to_are_not_lost`, `the_session_branch_is_read_when_another_is_checked_out`, `a_squash_merged_prs_commits_are_not_lost`, `a_prs_head_commit_is_read`, `the_checked_out_branch_is_read_when_a_tag_shares_its_name`; daemon test `unpushed_work_is_read_from_the_session_branch_over_rpc`; `lib/gitSettings.test.ts` "asks about the session's own branch, which archiving deletes" and "counts a merged PR's head as saved, since GitHub keeps it after a squash merge")

### Archive prompt with unpushed work

- [x] When there is such work, the prompt shows an amber box "This work is only on this Mac" (or "…only on <host>") listing up to 8 uncommitted files with their status letter, and a line "<n> uncommitted files · <n> commits not pushed to origin/<branch>".
- [x] Its buttons are Cancel, "Push, then archive" and "Archive anyway" (danger). "Push, then archive" is disabled while there are uncommitted files, titled "Commit the changes first"; otherwise it runs `git push -u origin <session branch>`, then archives. The branch then stays on origin even when "Also delete the branch on origin" is on: the push just saved commits there that a merged PR does not have. While a detached HEAD has commits that neither a branch nor the merged PR's head has, the push refuses with "<n> commits on a detached HEAD are on no branch. Put them on a branch first.", since pushing the branch would not save them. (`git.rs` tests `push_sends_the_session_branch_not_the_checked_out_one`, `push_refuses_while_a_detached_head_has_commits_of_its_own`, `push_lets_a_detached_head_at_the_merged_prs_head_go`; `lib/confirm.test.ts` "keeps the branch on origin after Push, then archive: the push just saved the commits there") A failed push shows the error and archives nothing.
- [x] Without such work, or with the warning off, the prompt is the X23 archive prompt as today.
- [x] Commits that exist nowhere else are listed whatever the warning says: with it off, the prompt still shows the box, commits only, when the branch is deleted (or may be, under Ask each time), or when the folder goes with a detached HEAD's commits that no branch has ("<n> commits on no branch"; a push can't save those, so "Push, then archive" is disabled, titled "Put the commits on a branch first"). With the warning off, a kept branch keeps its commits, so they are not listed; with it on they are, as above. Under Ask each time, while "Also delete the branch" is offered, the commits read "…, lost if the branch is deleted", in a session's note too ("2 commits not pushed, lost if the branch is deleted"). A detached HEAD's commits that no branch has go with the folder, ticked or not, so they always read "<n> commits on no branch" on their own, in the box and the note. Archive for several sessions (X106) and the phone (X40) do the same. (`git.rs` test `only_a_detached_heads_commits_are_on_no_branch`; `lib/confirm.test.ts` "lists commits that exist nowhere else whatever the warning says, when the archive loses them"; `lib/actions.test.ts` "lists commits that exist nowhere else with the warning off, not the files (X55)"; `lib/bulkArchive.test.ts` and mobile `lib/archive.test.ts` "lists commits that exist nowhere else with the warning off, when the branch is deleted"; `lib/confirm.test.ts` and mobile `lib/archive.test.ts` "says which commits go only if the branch is deleted, under Ask each time"; `lib/bulkArchive.test.ts` "notes commits kept with the branch while the warning is on, and those lost only with a deleted branch")
- [x] The prompt opens as soon as Archive is chosen, without waiting for the host. While moonlet still reads the session's unpushed work and what it runs (X83), the prompt shows "Checking for unpushed work…" (or "Checking what still runs…" with the warning off and the folder kept) under its message, and the confirming buttons are disabled: only Cancel and Esc work, and Enter does nothing. The checkbox can be ticked meanwhile and stays ticked. Once the host answers, the same prompt shows what it found, and the button Enter presses takes the focus as X23 says (Cancel when "Push, then archive" is disabled), unless the user moved the focus meanwhile. A check that fails shows the plain archive prompt; while a host does not answer, the prompt keeps checking and Cancel stays available. (`lib/confirm.test.ts` "shows options that arrive later in the same modal, unless it closed", "stops checking with the options it opened with when they can't be found out" and "can't be confirmed while it checks, only cancelled"; `lib/actions.test.ts` "opens the prompt before the host says what the archive would take (X55)" and "says it checks what still runs when the unpushed-work warning is off (X55)"; `lib/modal.test.ts` "focuses the action, a usable alt instead, and Cancel next to a disabled alt (X23, X55)"; `e2e/specs/confirm-modal.e2e.ts` "asks before archiving, says what happens to the branch, and cancels")

### Keeping base branches current

- [x] "Fetch from origin": 5 min (default), 15 min, Manually. Projects on that host fetch their base branch at that interval; Manually never fetches on a timer (connecting to the host and a session's PR merging still fetch).
- [x] "Fast-forward base branches automatically" (default off): after a fetch finds the base branch only behind origin, moonlet pulls it as the ↓ chip would, with the chip's toast ("Pulled 3 commits into main. New sessions start from …"). A diverged branch keeps its chip.

### Account-wide fields (Step 2)

Decided by the user on 2026-12-19, with how they count set by security review: the branch prefix and the archive settings are the account's, kept in the account log (X68) as two records under the one id `git`. Every other field (`start_from`, `stage_all`, `draft_prs`, `fetch_minutes`, `fast_forward_base`, `auto_fix_prs`) stays in each host's `git.toml` and never goes to another Mac.

- [x] `git_defaults` holds `branch_prefix`. Every member's change counts, and per field the latest stamp wins, as for a workspace. A prefix git would refuse, or longer than 100 characters, is refused when set, and reads as never set when another member's log holds one. (`moonlet-core` `session/account.rs` `the_branch_prefix_counts_from_every_member_and_the_latest_wins`, `a_branch_prefix_that_does_not_fit_is_refused_and_reads_as_never_set`)
- [x] `git_archive` holds `archive_worktree`, `archive_branch`, `delete_remote_branch`, `warn_unpushed`, `archive_on_merge` and `archive_on_close`. These remove worktrees and branches, on origin too, and can turn off the warning about unpushed work, so the record acts as a permission (X89) and is handled as a setup approval (X60) is: it counts from the central host alone, also before the central host referees permissions, when it counts from nobody. A value outside a menu's choices, or a switch that is not `true` or `false`, is refused, and never taken by the central host. One the central host itself set, as a later version may, counts on a Mac that does not know it as the value that removes least: keep, warn, and no archiving by itself. (`an_archive_setting_that_does_not_fit_is_refused_and_never_taken`, `an_archive_value_of_the_central_host_that_is_not_known_removes_least`, `an_archive_setting_made_before_the_central_host_referees_counts_only_once_it_is_taken`)
- [x] An archive field a member's log holds counts on no Mac, not even that member, until the central host made it its own; nor can a member put one into `git_defaults`. (`an_archive_setting_a_member_writes_counts_on_no_mac_not_even_its_own`)
- [x] The asked path: an archive field changed in a member's app is written to its log and asked of its central host (`account.sync`'s `asks`), which makes it its own; from then it counts on every Mac. The central host's own change counts at once. (`an_archive_setting_asked_of_the_central_host_and_made_its_own_counts_everywhere`; `moonletd/tests/account.rs` `account_git_settings_set_in_a_members_app_reach_the_central_host`)
- [x] A host's settings, as `git.settings`, new sessions, archiving and auto-archive read them, are its own `git.toml` with the account's fields on top where the account has one that counts; where it has none, the host's own value stands. (`a_per_host_git_setting_never_reaches_another_mac`)
- [x] `git.set_settings` sends the account-wide fields to the account, for this Mac's app only, and writes the rest to `git.toml`. The whole patch is checked first, so nothing is saved when any of it is wrong. Every app of a host hears `git.settings_changed` after a change made here and after one taken from another member. (`account_git_settings_set_in_a_members_app_reach_the_central_host`)
- [x] With another Mac picked that the app reaches over the tailnet, the branch prefix and the archive rows are read-only and say "Change these in moonlet on <Mac>.", as that Mac's daemon takes them from its own app only. Every other row stays editable. An SSH host takes them from this app, so there they stay editable. (`lib/gitSettings.test.ts` "names the Mac to change the account's fields on, for another Mac reached over the tailnet")
- [x] Per-host fields stay per host: a change to `auto_fix_prs` on one Mac never reaches another. (`a_per_host_git_setting_never_reaches_another_mac`, `account_git_settings_set_in_a_members_app_reach_the_central_host`)
- [x] **When the central host changes**, the archive fields the one before set stay in force on each Mac that had them, field by field, until the new central host sets the field with other Macs in its account, also to the value it has there already; what it set while it was alone is its own (below) (X89, Settings stay as they were when the central host changes). (`archive_settings_of_the_central_host_before_stay_until_the_new_one_sets_them`)
- [x] **Set while a Mac is alone.** An archive field set in the app of a Mac with no other in its account (`worker.settings` lists only itself) is that Mac's own: it goes into its `git.toml`, not into the account. So it counts on no other Mac, neither when that Mac joins a central host, nor when it becomes one later, nor when others join it; set again once there are others, it counts on every Mac. Where the account already holds a value that counts there, the new one goes into the account too, or it would not take effect. A Mac that joins changes no other Mac: a wider value does not widen them, and a stricter one, such as Keep, stays that Mac's too and does not spread. On the Mac that joins, the central host's value counts where it set one, and its own where not. (`an_archive_setting_made_on_a_mac_alone_stays_its_own_when_it_becomes_the_central_host`, `an_archive_setting_made_on_a_mac_alone_is_no_other_macs_until_it_is_set_again`, `an_archive_setting_made_on_a_mac_alone_counts_over_one_its_log_holds`; `an_archive_setting_made_while_alone_stays_that_macs_when_it_becomes_the_central_host`, `an_archive_setting_made_while_alone_is_no_joining_macs_until_it_is_set_again`, `an_archive_setting_made_before_a_mac_joins_a_central_host_stays_its_own`, `a_mac_that_joins_brings_no_wider_archive_setting_to_its_central_host` in `moonletd/tests/account.rs`)
- [x] **Joining an account.** A Mac that joins an account takes the account's archive settings, the warning about unpushed work included. Archiving by itself never removes work that is only on that Mac, uncommitted files or commits not on origin, whatever the settings say (X116). (`work_only_on_this_host_is_lost_only_by_what_the_plan_removes` in `auto_archive.rs`)
- [x] The upgrade (the user's decision, 2026-12-19; for what removes work narrowed on 2026-12-27 after the security review): the update alone never makes a Mac remove more than its own `git.toml` says. At each start, for a field the account holds no value of yet, a host brings its own `git.toml` value when it is not the default. Every host brings `branch_prefix`: the central host's counts as set at that start, a member's is stamped as old as can be, so the central host's value, even one brought at the same time while apart, and every later change win over it. Of `git_archive` only the central host brings a field, only with other Macs in its account, and only with the value that removes least: Keep for the worktree folder, Keep for the branch. Any other archive value, on the central host as on a member, stays in that host's `git.toml` and in force there alone until the user sets the field in an app, and then the account's counts on every Mac. The daemon logs one info line per such field saying so. Nothing is brought over what the account holds by then. (`the_central_host_brings_its_own_git_settings_once`, `the_upgrade_alone_makes_no_mac_remove_more_than_its_own_git_settings_say`, `the_central_hosts_own_keep_reaches_every_mac_at_the_upgrade`, `a_central_host_with_default_archive_settings_changes_nothing_on_a_member`, `a_member_brings_its_own_branch_prefix_only_when_the_account_has_none`, `a_members_own_archive_setting_stays_its_own_until_the_account_sets_it`; `each_mac_archives_as_its_own_git_toml_says_after_the_update_from_0_2_16` in `moonletd/tests/team_locked.rs`)

- [ ] **Waiting for the central host.** On a member, `git.settings` also gives `asked`: the archive fields its app asked of the central host that it has not made its own yet, with the value asked last. The page shows the value asked, with "Waiting for <central host> to take this change." as the field's hint, until the central host takes it over. `asked` is never kept in `git.toml`. (`a_member_sees_the_archive_settings_it_asked_until_the_central_host_takes_them` in `session/account.rs`; `account_git_settings_set_in_a_members_app_reach_the_central_host` in `moonletd/tests/account.rs`; `shows an archive field asked of the central host as asked, waiting until it is taken over` in `gitSettings.test.ts`. Screenshot of the page on a member pending.)

## UI

As the design (`Settings · Git` and `Archive prompt · unpushed work`): page heading with the host switch on the right; four sections of cards. The prefix row is a two-column grid (label and hint, input with preview); "Start new branches from" is two radio cards; the rest are rows with a segmented control, a select or a switch.

## Protocol and RPCs

- `git.settings` `{}` → `GitSettings`; on a member also `asked` (Step 2), the archive fields waiting for the central host.
- `git.set_settings` `{ ...partial GitSettings }` → `GitSettings` (the whole, after the change). Refuses an invalid branch prefix.
- Event `git.settings_changed`: the whole `GitSettings` after a change, to every client (a change made with the CLI reaches the app).
- `git.unpushed` `{ path, branch?, merged_head? }` → `{ files: [{ status, path }], commits, off_branch, upstream }`. `off_branch` is how many of `commits` a detached HEAD has that no branch has, the session's included (absent from an older daemon). `branch` is the session's branch (absent: the checked-out one); `merged_head` the head commit of its merged PR. `upstream` is `branch`'s.
- `git.push` `{ path, branch?, merged_head? }`: `git push -u origin <branch>`, else HEAD.
- `PullRequest` gains `head_oid` (gh's `headRefOid`).
- `session.archive` gains `delete_remote` (default false) and `merged_head` (optional), and returns `{ remote_error }`: why origin refused the delete, if it did.
- `session.create` reads the host's prefix and start point when `branch` and `from` are absent. New branches are created with `--no-track`.
- `daemon.info` gains `data_dir`, the daemon's data folder (the page shows its `worktrees`).

## Data and config

- `~/.moonlet/git.toml` on each host (`$MOONLET_HOME/git.toml`):

  ```toml
  branch_prefix = "moonlet/"
  start_from = "local"          # or "origin"
  archive_worktree = "remove"   # or "keep"
  archive_branch = "merged"     # "ask", "keep", "merged" or "always"
  delete_remote_branch = false
  warn_unpushed = true
  stage_all = true
  draft_prs = false
  fetch_minutes = 5             # 0: manually
  fast_forward_base = false
  ```

  Missing keys take their defaults. A file that does not parse gives the defaults; saving rewrites it.
- `.moonlet/config.toml` gains `branch_prefix`.
- The account log (`~/.moonlet/account.json`, X68) holds the account-wide fields: `git_defaults` and `git_archive`, id `git`. See "Account-wide fields".

## Security considerations

The prefix ends up in a `git worktree add -b` argument: it is validated on the daemon too, and git is run without a shell. `git.push` and `git.unpushed` take a path, like the other `git.*` RPCs. Their `branch` is used only when it does not start with `-` and `refs/heads/<branch>` exists (`git update-ref` can make a branch named like an option), and is passed to `rev-list` and `push` as a full `refs/heads/` name; `merged_head` only when it is hex and a commit git has. (`git.rs` test `a_branch_named_like_an_option_is_not_passed_to_git`)

## Out of scope

- PR sessions keep `moonlet/pr-<n>`; tracker branch templates keep their own names.
- Changing the worktrees folder.
- Settings for hosts that are not connected.

## Test plan

- Rust unit tests: `git.toml` defaults, partial files, a bad file, prefix validation, the branch name with a prefix, start point from origin, `git.unpushed` parsing; unpushed work read from the session's branch when another is checked out, a squash-merged PR's head, a PR's `headRefOid`, `git.push` of the session's branch, a detached HEAD, a branch named like an option.
- Daemon tests (`crates/moonletd/tests/daemon.rs`): settings round trip over RPC and in `git.toml`; a session starting from `origin/main`; a prefixed branch; archive with `delete_remote`; `git.unpushed` on a real repository, and with the session's `branch` and `merged_head` after the worktree moved to another branch.
- Vitest: host switch options, defaults for an old daemon, prefix validation, archive plan (which flags, prompt text), fetch interval due, auto fast-forward decision, `git.unpushed` params (`unpushedParams`).
- e2e (`git-settings.e2e.ts`): change a setting, leave and come back, it is kept.

## Open questions

- None.
