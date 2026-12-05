# X140 — A session keeps the pull requests it opened

- **Status:** draft
- **Priority / phase:** P1 · phase 4 (extends [X2](X2-pull-requests-and-checks.md), [X11](X11-pr-stacks.md) and [X108](X108-saved-pr-states.md))
- **Related specs:** [X116](X116-archive-when-pr-merges.md), [X68](X68-workspaces-across-hosts.md)

## Summary

A session finds its pull request by asking GitHub for a PR whose head branch has the name of the branch checked out in the worktree, and it remembers one number. Nothing records that a PR belongs to the session. So a PR is lost when its head branch has another name than the local branch, a second PR of the session replaces the first in the session's record, and the PR button can show only the current PR and its stack.

The session now keeps a list of the PRs it opened. A PR gets into the list when the session's agent or terminal creates it, when the branch lookup finds it, or when the user links it by hand. The list is part of the session, so it follows the session to every host and the phone (X68). The PR button's dropdown lists all of them.

## User journey

1. The user works a feature in a session. The agent runs `gh pr create`. moonlet reads the PR's URL from the command's output and links the PR to the session at once. The sidebar shows the PR, whatever its head branch is called.
2. For a stack, `gh stack submit` prints every PR of the stack. All of them are linked.
3. The PRs merge. The session row shows merged (X116 may archive it).
4. The user carries on in the same session (it is not archived) and the agent opens a follow-up PR, on the same branch or a new one. It is linked as before. The row shows the follow-up while it is open, and merged again once it merges.
5. The user opens the PR button's dropdown. It lists the follow-up first, then the first PR, merged, under "Earlier in this session".
6. A PR made by hand in a terminal the app does not see (another Mac, the browser) is found by the branch lookup, or the user picks **Link pull request…** in the dropdown, pastes a number or URL, and it is linked.

## Behaviour and acceptance criteria

### The session keeps its PRs

- [ ] A session has a list of linked PRs: `number`, `url`, how it was linked (`created`, `found` or `manual`) and when. A session without a list is an empty one, so sessions saved by an older daemon read as before.
- [ ] The list is part of the session as `pr` is, so it syncs across hosts (X68) and an older daemon or app ignores it.
- [ ] A PR is in the list once; linking it again changes nothing.
- [ ] The session's current PR (`pr`, what the row, the PR button and the Checks tab show) is the open PR of the list with the highest number. With none open, the one with the highest number. The list is empty only for a session that never had a PR.
- [ ] Nothing deletes a PR from the list except **Unlink** (below). Archiving, a merge, a closed PR or a changed branch leave it.

### Linking from what the session does

- [ ] When the session's agent runs a Bash command that created a PR (`gh pr create`, `gh stack submit`), the hook reads the output's `https://github.com/<owner>/<repo>/pull/<n>` URLs and the daemon links each as `created`. Commands that print a PR URL without creating one (`gh pr view`, `gh pr list`, `gh pr checks`) link nothing.
- [ ] A command that failed (`is_error` or a non-zero exit) links nothing, even when its output names a URL.
- [ ] The daemon links a URL only after `gh pr view <n>` in the session's worktree returns the same URL. A PR of another repository, which the agent opened for someone else, is not linked.
- [ ] A command run in one of the session's terminals counts the same, as far as the terminal's output is read (X7); the agent's command through the hook is the one that is relied on.
- [ ] A hook that cannot reach the daemon, or a URL the daemon refuses, never fails or slows the agent's command.
- [ ] The branch lookup (today's `gh pr list --head <branch>`, with the rule that an older closed PR of a reused branch name is not the session's) links the PR it finds as `found`.
- [ ] `session.link_pr {id, pr}` takes a number or a URL of this session's repository and links it as `manual`. `session.unlink_pr {id, number}` takes one out of the list; the lookup does not put it back while its head branch is not the session's branch.

### The row after a merge, and the follow-up

- [ ] A session whose only PR is merged shows merged, as now.
- [ ] Once a follow-up PR is linked and open, the row, the PR button and the Checks tab show it, not the merged one. When it merges, they show merged again.
- [ ] The list keeps the first PR through all of this.
- [ ] X116's archive-when-merged archives a session only when the PR it looks at has merged, so a session with an open follow-up PR is never archived by the earlier PR's merge.

### The PR button's dropdown

- [ ] The dropdown lists the session's PRs, newest first: `#number`, title, state (open, draft, merged, closed) and checks, a click opens the PR on GitHub. The current stack's PRs keep their place and the stack chip as in X11.
- [ ] PRs not in the current stack are under "Earlier in this session". With one PR in the list, the dropdown is as it is today.
- [ ] A merged PR's row is answered from the saved states (X108) and never asks GitHub again.
- [ ] **Link pull request…** at the bottom of the dropdown asks for a number or a URL, shows the daemon's refusal ("Not a pull request of this repository") in place, and links on success.
- [ ] Each row of a PR linked as `manual` or `found` has **Unlink** in its context menu. A PR linked as `created` has it too.
- [ ] The phone's PR screen lists the same PRs (it reads the same list).

## UI

The PR button keeps its look. The dropdown gains the list, the group heading and the last row.

## Protocol and RPCs

- `Session.prs: Vec<LinkedPr>` (`#[serde(default)]`), `LinkedPr { number, url, how, at }`.
- New `session.link_pr`, `session.unlink_pr`. New `gh.session_prs {path}` → the PRs of the list with their current states, merged ones from `prs.json`.
- `moonlet hook claude` sends `session.link_pr` from a `PostToolUse` payload of a Bash call.
- App and phone methods; local callers get none of them but the hook's (the agent reaches `session.link_pr` through the hook, not through `moonlet rpc`).

## Data and config

The list lives in the session record (`state.json`, and so the account log). `prs.json` keeps the states of PRs as X108 does.

## Test plan

- Rust unit: the URL reader (captured `gh pr create` and `gh stack submit` output), the current-PR rule, link/unlink idempotence.
- Daemon end-to-end: a hook payload of a successful `gh pr create` links the PR; a failed one, `gh pr view` and a PR of another repository link nothing; a follow-up after a merge becomes current; the list syncs to another member.
- Desktop `lib/`: the dropdown's grouping and order.
- e2e: a session whose agent opens a PR under a head branch with another name shows it, and the dropdown lists it with the earlier merged one.

## Open questions

- Whether a PR found in a terminal the app does not see needs more than the branch lookup (no hook there).
- Whether Unlink should survive a session moving to another host (it should: the list is the session's).
