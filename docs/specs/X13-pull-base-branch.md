# X13: Pull the base branch

- **Status:** implemented
- **Priority / phase:** P1 · phase 3 (extends [X5](X5-workspaces-projects-sessions.md))
- **Design:** "Pull Base Branch" in the Project settings dialog design (Claude Design export, 2026-10-04)

## Summary

New sessions branch from the project's local base branch (`main` unless `.moonlet/config.toml` sets `base_branch`). After a PR merges on GitHub, the local branch is stale until the user pulls it by hand, so the next session starts without the merged work. The sidebar shows when the base branch is behind `origin`, lists the incoming commits on hover, and fast-forwards it with one click.

## User journey

1. A session's PR merges on GitHub. moonlet fetches `origin/<base>` for that project.
2. The project row in the sidebar shows a chip next to the project name: an arrow and the number of commits `main` is behind, for example `↓ 3`.
3. Hovering the chip opens a popover: "main is 3 commits behind origin", the incoming commits (short sha and subject, newest first), and when moonlet last fetched. The popover only informs; it has no buttons.
4. Clicking the chip fast-forwards the local branch. The chip shows `pulling` meanwhile, then disappears, and a toast says "Pulled 3 commits into main. New sessions start from 9c41e2a."
5. The MacBook and `studio-mini` both have `ledger` (the same project by identity, X41). Clicking the chip on the MacBook also pulls `main` on `studio-mini`, after fetching there. After the MacBook's toast, a second toast says "studio-mini: pulled 3 commits."
6. When the local branch has commits that are not on `origin`, the chip reads `diverged`. Hovering or clicking it opens a popover that explains that moonlet only fast-forwards, changed nothing, and offers a `git pull --rebase` command to copy.

## Behaviour and acceptance criteria

- [x] `git.base_status {path, branch, fetch}` compares `refs/heads/<branch>` with `refs/remotes/origin/<branch>` and returns `ahead`, `behind` and the incoming commits (at most 20, newest first).
- [x] It returns `null` when the repository has no `origin` remote-tracking branch for `branch`, or no local branch of that name.
- [x] With `fetch: true` it runs `git fetch origin <branch>` first. A failed fetch (offline, no access) does not fail the call: the status comes from the refs already there and `fetch_error` carries the message.
- [x] It reports the work tree that has the branch checked out, if any (`checkout`).
- [x] `git.pull_base {path, branch}` fast-forwards the local branch to `origin/<branch>` without fetching again, so it pulls exactly the commits the popover showed. It returns how many commits it pulled and the new head.
- [x] When the branch is checked out in a work tree, the pull runs `git merge --ff-only` there, so the files on disk follow. Otherwise it moves the ref with a compare-and-swap `update-ref`.
- [x] `git.pull_base` refuses a diverged branch and changes nothing.
- [x] The chip shows the behind count, `pulling` while a pull runs, `diverged` when the branch is both ahead and behind, and nothing when the branch is up to date or only ahead.
- [x] The app fetches when a host loads, every 5 minutes, when the project list brings a new project or a project whose folder or base branch changed (for example a new base branch in Project settings), and when one of the project's session PRs turns merged. A project list that comes again unchanged, as it does on every account change from another member, fetches nothing. A fetch after a merge labels the popover footer "after PR #N merged". A central host's copy of another member's session (X88) is not a host of projects: it never fetches, reads or pulls a base branch. (copyHostBases.test.ts › "never fetch base branches on the five-minute timer", "do not fetch when a copied session's PR merges", "never pull a base branch"; pullEverywhere.test.ts › "fetches nothing when the list did not change, as after another member's account change", "fetches only the project whose base branch changed"; baseSync.test.ts › projectsToFetch › "fetches only projects that are new or whose folder or base branch changed", "fetches nothing when the list is the same, as after another member's account change", "fetches every project when the host's list was not loaded yet")
- [x] Hovering the chip shows the popover. Clicking a behind chip pulls straight away; clicking a diverged chip opens the popover, and clicking while a pull runs does nothing.
- [x] The behind popover has no buttons: the chip is the only way to pull. Its commit list scrolls when the commits do not fit.
- [x] The popover opens below the chip, or above it when the chip sits too low in the window for the popover to fit below.
- [x] Only one pull popover is open at a time. Opening another project's popover closes the first, so a Pull click cannot land on the wrong project's popover.
- [x] Clicking the chip also pulls the project's base branch on every other connected host that has the same project, matched by identity (X41: origin and root commit). Each of those hosts fetches `origin/<base>` first, since its last fetch may be old, then fast-forwards when its branch is only behind. Every checkout of the project on a host is pulled; when a host has several, each is named by its folder: "build-box (ledger-ci): already up to date." A project without a root commit is pulled only where it was clicked; a host that is not connected is skipped. (pullEverywhere.test.ts › "pulls on the other hosts too, and they report in a toast of their own", "pulls every checkout of the project on another host, each named by its folder", "fetches on the other host first, as its last fetch may be old", "skips a host that is not connected", "pulls a project without a root commit only where it was clicked"; baseSync.test.ts › afterFetch › "pulls a branch that is only behind, and stops at anything else")
- [x] The clicked host's toast shows as soon as its pull is done, as before. Once every other host is done, one more toast has a sentence per host, by its label: "studio-mini: pulled 2 commits.", "build-box: already up to date.", "studio-mini: main can't be fast-forwarded, nothing changed." for a copy with commits of its own (left as it is), "studio-mini: main has no origin/main to pull from.", and "studio-mini: couldn't pull: couldn't fetch origin/main." when its fetch failed, rather than calling it up to date. Another host's branch is named when it is not the clicked project's ("pulled 1 commit into develop"). When the clicked host's pull fails, its error toast shows and the other hosts still pull. (pullEverywhere.test.ts › "shows the clicked host's toast without waiting for a slow host", "leaves a copy with commits of its own alone and says so", "says when another host's copy has no origin branch to pull from", "says a host that couldn't fetch didn't pull, rather than that it is up to date", "still pulls on the other hosts when the clicked one fails"; baseSync.test.ts › afterFetch › "does not take a failed fetch as up to date"; elsewhereToast › "names another host's base branch only when it is not the clicked one's")
- [x] A host whose copy is already pulling (its own chip, or X55's automatic pull) is not pulled a second time: its sentence reads "studio-mini: already pulling main.", and that pull reports itself in its own toast. (pullEverywhere.test.ts › "leaves a pull already running on another host to report itself")
- [x] A status read while a pull of the same project ran (a timed fetch that answers after the pull ended) may be from before the pull. The app keeps when origin was fetched, reads the branch again, and starts no automatic pull from it, so a pull is not followed by a second "main is already up to date." (pullEverywhere.test.ts › "does not pull again from a fetch that read the branch before the pull")
- [x] When another host pulls this host's copy, this host's app clears its chip straight away, rather than at its next fetch. After every `git.pull_base` that succeeds, whoever asked for it, the daemon sends `git.base_pulled {path, branch, pulled, head}` to every client, with `path` the repository's top folder (the project's path, however the request spelt it). The app finds that project and reads its branch again, without fetching. (daemon test `pulled_base_branch_is_where_new_sessions_start`; pullEverywhere.test.ts › "clears this host's chip when another host pulled its copy, without fetching")
- [x] X55's automatic fast-forward after a fetch pulls only on the host that fetched: each host follows its own Git settings. (pullEverywhere.test.ts › "leaves the other hosts alone when X55 fast-forwards after a fetch")
- [x] The diverged popover's command targets the work tree that has the branch checked out. When none does, it switches to the branch first.

## UI

`Sidebar.tsx`, the project header row: the chip sits right after the project name, on the left. It is 22 px high, mono 11.5 px, `bg-panel-2` with a strong border.

- Behind: `ArrowDown` icon and the count, accent colour. Accessible label "main is 3 commits behind origin/main" (no native tooltip, which would cover the popover).
- Pulling: spinning `Loader2` and "pulling", muted.
- Diverged: `ShieldAlert` and "diverged", error colour.

The popover is fixed below the chip, 276 px wide, like the row context menu. When there is less than 300 px below the chip and more room above, it opens above the chip instead. Its height is capped to the room on that side, and the commit list scrolls (at most about 7 rows tall). It opens when the pointer enters the chip and closes 150 ms after the pointer leaves both the chip and the popover, so the pointer can cross the gap. A mousedown outside or Escape closes it too. Only one pull popover is open at a time: opening another project's closes the first. The pure logic (chip, texts, command, placement) lives in `lib/baseSync.ts`.

## Protocol and RPCs

- `git.base_status {path, branch, fetch}` → `BaseStatus | null`: `{branch, upstream, ahead, behind, commits: Commit[], checkout: string | null, fetch_error: string | null}`.
- `git.pull_base {path, branch}` → `{pulled, head}`.
- Event `git.base_pulled {path, branch, pulled, head}`: sent to every client after a `git.pull_base` succeeds.

Both run on the host that owns the project, so remote projects work the same way. A click on the chip sends them to every connected host with the same project: `git.base_status {fetch: true}` then `git.pull_base` on the others, so no new RPC is needed and older daemons work. An older daemon sends no `git.base_pulled`, so its app's chip clears only at its next fetch.

## Security considerations

`branch` comes from the project's config and reaches git as a positional argument, so both RPCs reject a name that starts with `-` or fails `git check-ref-format --branch`. Fetching uses the user's git credentials; `GIT_TERMINAL_PROMPT=0` keeps it from prompting.

## Out of scope

- Rebasing or merging a diverged branch (the user runs the shown command).
- Remotes other than `origin`.
- Updating existing sessions' branches.
- The chip in the "group by status" and "no grouping" views, which have no project row.
- A chip for another host's copy: the chip shows only when the clicked host's own branch is behind, so a project that is up to date here but behind on `studio-mini` has nothing to click.

## Test plan

- Integration (`crates/moonlet-core/src/git.rs`): a clone of a bare origin that is behind, up to date, diverged, and missing the remote branch; a failed fetch; pulling with the branch checked out (work tree updated) and not checked out (ref moved); a refused diverged pull.
- Unit (`apps/desktop/src/lib/pullEverywhere.test.ts`): the store with a daemon double per host, its errors as moonlet-core words them; pulls on the other hosts by identity, the clicked host's toast first, fetch first, diverged, failed fetch, no origin branch, a pull already running, several checkouts on one host, a fetch answering after a pull, disconnected host, no root commit, a failed clicked host, X55's automatic pull staying on one host, and a project list that comes again unchanged or with one changed base branch.
- Unit (`apps/desktop/src/lib/baseSync.test.ts`): chip states, what a chip click does, popover texts, popover placement above or below the chip, fetched label, pull toast, the diverged command, the newly merged PR detection that triggers a fetch, and which projects a new project list fetches.
- e2e (`apps/desktop/e2e/specs/pull-base.e2e.ts`): with an origin that has new commits, the chip shows the count, hovering it lists the commits with no buttons in the popover, and clicking it moves the local branch. With a second project behind, hovering its chip and then the first project's leaves one popover open. Pulling on the other hosts has no e2e spec: it needs a second daemon holding the same project, and pulling is not one of AGENTS.md's crucial features.
