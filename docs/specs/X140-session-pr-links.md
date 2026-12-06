# X140 — A session keeps the pull requests it opened

- **Status:** implemented (the real Claude hook untried on a live `gh pr create`)
- **Priority / phase:** P1 · phase 4 (extends [X2](X2-pull-requests-and-checks.md), [X11](X11-pr-stacks.md) and [X108](X108-saved-pr-states.md))
- **Related specs:** [X116](X116-archive-when-pr-merges.md), [X68](X68-account-state.md), [X86](X86-archived-sessions-on-tasks.md), [X127](X127-teammates.md)

## Summary

A session learns its pull request by asking GitHub for a PR whose head branch is named like the branch checked out in the worktree, and it remembers one number (`Session.pr`). Three things go wrong:

1. **A PR on another head branch is never found.** The remote branch may be named differently from the local one.
2. **A follow-up PR after a merge is never found.** `look_up_pr` (`session.rs`) returns the remembered PR at once when it is not closed, and a merged PR is not closed, so GitHub is not asked for a newer one. Only a PR closed without merging is replaced.
3. **The session has no record of the PRs it opened.** The PR button opens one PR, and shows a menu only when that PR is in a GitHub stack.

The session now keeps a list of the PRs it opened. A PR gets into the list when the session's agent creates it, when the branch lookup finds it, or when the user links it by hand. The list is part of the session, so every host and the phone see it. A menu beside the PR button lists them.

## User journey

1. The user works a feature in a session. The agent runs `gh pr create`. moonlet reads the PR's URL from the command's output and links the PR at once. The sidebar shows it, whatever its head branch is called.
2. For a stack, `gh stack submit` prints every PR of the stack. All of them are linked.
3. The PRs merge. The row shows merged.
4. The user carries on in the same session and the agent opens a follow-up PR, on the same branch or a new one. It is linked as before. The row shows the follow-up while it is open, and merged again once it merges.
5. The user opens the menu beside the PR button. It lists the follow-up first and the first PR, merged, under "Earlier in this session".
6. A PR made where moonlet does not see it (the browser, another Mac) is found by the branch lookup, or the user picks **Link pull request…**, pastes a number or URL, and it is linked.

## Behaviour and acceptance criteria

### The session keeps its PRs

- [ ] A session has a list of linked PRs: `number`, `url`, how it was linked (`created`, `found` or `manual`) and when. A session without a list has an empty one, so sessions saved by an older daemon read as before. A PR is in the list once.
- [ ] `Session.pr` stays. It is the session's **current PR** and the daemon sets it whenever the list changes, so every reader of `pr` (the row, the PR button, the Checks tab, X116's archiving, X108's saved answers) is unchanged.
- [ ] The current PR is the one the daemon last set: the lookup sets the newest PR of the branch or an open linked PR; the agent's hook does not replace an open current PR (a stack stays on its first); linking by hand sets it only for an open PR or when the session has none; Unlink falls back to the highest number left. A session that never had a PR has none.
- [ ] The list is a field of the account log (`prs`, beside `name` and `labels` in `session_fields`), written by the session's owner host. The app links and unlinks on the host that has the session (the phone has no such method yet). A copy of the session on another host shows the same list and current PR.
- [ ] Nothing takes a PR out of the list except **Unlink**. Archiving, a merge, a closed PR or a changed branch leave it.

### Linking from what the session does

- [ ] A `PostToolUse` event of a Bash call whose command ran `gh pr create` or `gh stack submit`, and that did not fail, sends what it printed to the daemon: the `https://github.com/<owner>/<repo>/pull/<n>` URLs (`gh pr create`), or the `Created PR #<n> for <branch>` lines (`gh stack submit` 0.1.0 prints no URL, only these, on stderr). The daemon links each as `created`. A command that printed a PR URL without creating one (`gh pr view`, `gh pr list`, `gh pr checks`) links nothing. A failed command links nothing.
- [ ] The hook only sends; it never waits for GitHub. The daemon answers it at once and verifies in the background: it links a URL only after `gh pr view <n>` in the session's worktree returns the same URL, so a PR of another repository is not linked. A hook that cannot reach the daemon, or an answer that never comes, never fails or slows the agent's command.
- [ ] The session is the one the hook runs in (`MOONLET_SESSION`, as `exec.route` has it). The hook also sends its terminal (`MOONLET_TERMINAL_ID`), and the daemon refuses the call unless that terminal belongs to the session (the app may name any session), as it does for `artifact.save`. The method grants nothing: the daemon's `gh pr view` check guards the link itself.
- [ ] The branch lookup (`gh pr list --head <branch>`, with the rule that an older closed PR of a reused branch name is not the session's) links the PR it finds as `found`.
- [ ] Asking GitHub about the session's PR also looks for a newer one when the current PR is merged or closed: a PR of the checked-out branch newer than the current one and created after the session is linked (this finds a follow-up on the same branch), and failing that an open PR of the list is current, whatever its head branch (the newest 5 are asked about, merged ones saved per number are not). A session saved before the list existed gets its PR into it on the next answer.
- [ ] `session.link_pr {id, pr}` takes a number or a URL of this session's repository, checks it with `gh pr view` like the hook's URL, and links it as `manual`. A PR of another repository is refused with "Not a pull request of this repository".
- [ ] `session.unlink_pr {id, number}` takes a PR out of the list and remembers it as unlinked (`pr_unlinked`, also in the account log), so neither the lookup nor the hook links it again. Linking it by hand takes it off that list.

### The row after a merge, and the follow-up

- [ ] A session whose only PR is merged shows merged, as now. The background polls keep skipping a merged session (X108's storm); a newer PR is asked for when the session is opened (`gh.pr_status` with `refresh`), at most every 5 minutes while it stays open (the daemon's gate on a saved merged answer), and at once when the hook links one or the user links one by hand.
- [ ] Once a follow-up PR is linked and open, the row, the PR button and the Checks tab show it. When it merges they show merged again. The first PR stays in the list.
- [ ] A merged PR in the list is never asked about again (X108's saved states, now kept per PR number).
- [ ] X116 is unchanged: it archives a session when its current PR merges. A session with an open follow-up PR is not archived by the first PR's merge. A session already archived takes no follow-up until Restore (X86).

### The menu beside the PR button

- [ ] A menu button sits beside the PR button whenever the session has a PR (today only a stacked session has one). It lists the session's PRs, newest first: `#number`, title, state (open, draft, merged, closed). A click opens the PR on GitHub. The current stack keeps its place and the "Stack of n" heading as in X11; PRs that are not in it are under "Earlier in this session".
- [ ] **Link pull request…** is the menu's last row. It asks for a number or a URL, shows the daemon's refusal in place, and links on success. A session with no PR has no menu yet, so it has no Link either (see Open questions).
- [ ] Every row of a PR the session linked has an **Unlink** button, shown on hover.
- [ ] While GitHub has not answered, a row shows what is saved; a failed answer leaves it.

## UI

A chevron beside the PR button opens the menu; the PR button keeps its look. Empty: a session with no PR has no chevron. Loading: saved rows at once. Error: the refusal under the Link field. The change is looked at in the real app with `apps/desktop/e2e/snap.ts` before it is called done.

## Protocol and RPCs

- `Session.prs: Vec<LinkedPr>` and `Session.pr_unlinked: Vec<u64>` (`#[serde(default)]`), `LinkedPr { number, url, how, at }`. Both in `session_fields` and `UNTIL_SET`, and read by the copy-session builder.
- New `session.link_pr {id, pr}` and `session.unlink_pr {id, number}`. New `gh.session_prs {path}` → the linked PRs with their states, a PR GitHub does not answer for with the state `unknown` (merged ones from `prs.json`, which stays host-local as X108 has it).
- `moonlet hook claude` sends `session.pr_created {session, command, stdout, stderr}` for a Bash `PostToolUse` that created a PR (a failed call fires `PostToolUseFailure`, which moonlet does not listen to). It is a local method and in `TEAMMATE_SCOPED`; a local caller must name a terminal of the session (`terminal`), and the daemon's own `gh pr view` check guards the link itself. `session.link_pr`, `session.unlink_pr` and `gh.session_prs` are for the app only.
- `PR_FIELDS` is unchanged: the current-PR rule does not need the head branch.

## Data and config

The list and the unlinked numbers live in the session record (`state.json` and the account log). `prs.json` keeps the state of each linked PR under `<project>#<number>` as X108 does for an unstacked one.

## Security considerations

The hook turns text a tool printed into a link, which crosses a trust boundary: an agent can print any URL. A link is made only for a PR that `gh pr view` returns for the session's own worktree (so its repository), only for the caller's own session, and only as a record that the PR exists; it grants no permission and runs nothing. An unlinked PR is never linked again by the hook or the lookup. A last-writer-wins field of the account log is written by the owner host only, so two hosts do not drop each other's links. A list read from another member's record is held to its limits: no more than 100 PRs, each with a URL that is that PR's page, and when the session's PR has merged only the newest 5 other linked PRs are asked about, so a bad record cannot make the daemon run `gh` a hundred times.

## Out of scope

- Expiry of saved merged answers (`prs.json` drops them after 30 days) and a cap of 30 rows in the menu, which the spec did not ask for; `pr_unlinked` is held to 100 numbers like the list.
- The phone's PR screen. It reads the same list later; the list syncs to it already.
- Reading a terminal's output for a PR URL (the agent's commands through the hook are what is relied on; a PR made elsewhere is found by the branch lookup or linked by hand).
- Keeping a session alive past X116's archive-on-merge: a session archived on the first merge takes the follow-up after Restore.

## Test plan

Each criterion gets one test when it is built, named for it.

- Rust unit: the URL reader (`pr_links` tests, with captured `gh stack submit` output), link idempotence, unlink and the unlinked list (`a_linked_pr_is_listed_once_and_stays_unlinked_until_linked_by_hand`), a record held to its limits (`a_record_of_linked_prs_is_held_to_its_limits`), the saved merged answer (`a_merged_pr_is_saved_by_number_and_an_open_one_is_not`).
- Hook: a real captured Claude Code `PostToolUse` payload of a Bash call (captured first, as `claude-stream-capture` does for streams, and with a failed call to see which event it fires), the hook ending in under its timeout with the daemon down.
- Daemon end-to-end with a stub `gh`: a successful `gh pr create` links the PR; a failed one, `gh pr view` and a PR of another repository link nothing; `link_pr`'s refusal; a follow-up becomes current; the list syncs to another member; the method allowlists (app, teammate, local, phone refused).
- Desktop `lib/`: the menu's grouping and order (`prMenu.test.ts`), and when the app polls a PR the daemon linked (`prPoll.test.ts`).
- e2e (`session-prs.e2e.ts`, stub `gh`): the merged first PR shows; a PR of no repository is refused in the menu; linking the follow-up by number shows it on the PR button, and the menu lists it with the earlier merged one. The hook's link is covered by the daemon end-to-end tests, as the e2e app has no real agent hook.

## Open questions

- Whether a session with no PR gets **Link pull request…** in its row's context menu (X112) or a chevron that is always there. Not built: the branch lookup and the hook find a PR in the usual cases.
- Whether a PR created in a terminal the app does not see needs more than the branch lookup.
- Whether a session archived on a merge should offer "Start a follow-up here" instead of Restore.
