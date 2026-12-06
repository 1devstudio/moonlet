# X142 — The team's wiki

- **Status:** implemented
- **Priority / phase:** P1
- **PRD refs:** none
- **Related ADRs:** none

## Summary

A teammate's memory (X133) is its own, and `TEAM.md` is short and rebuilt overnight. What the user and the team agreed needs a place every teammate of a workspace reads and keeps: a wiki, a folder of markdown pages that outlives any chat. This spec covers the wiki on one host: where it lives, which files count as its pages, and the deny rules a teammate's chat gets for it. It gives no write access yet: no added folder, no rule allowing a write and no page-check hook, so a teammate writing a page is asked as for any file. Writing pages without being asked waits for the page-check hook.

## Behaviour and acceptance criteria

**Layout**

- [ ] A workspace's wiki is `<home>/team/.shared/<workspace>/wiki/`: `index.md`, `team/<topic>.md` and `projects/<project>/<topic>.md`.
- [ ] It is made with its folders and an empty `index.md` whenever a teammate's memory is made, and an `index.md` already there is kept as it is, even when it cannot be read as text. A link in the wiki, or on the way to it (`.shared` included), is never followed, and it keeps no teammate's memory from being made nor its chat from starting.
- [ ] The wiki is ready to be given to a chat (`team_memory::wiki_ready`) only when its folders are real folders, with no link on the way, and its path holds no character a permission rule reads as a pattern (`* ? [ ] { } ( ) ! \`). It also must hold nothing an agent could load as its own: a walk that follows no link refuses a link, an entry that is neither a file nor a folder, a name starting with a dot, an agent's file (`CLAUDE.md`, `AGENTS.md` and the like, in any case), anything deeper than `projects/<project>/<page>`, and more than 5,000 entries. Only the refused name is logged.

**Pages**

- [ ] A path in the wiki is a page only when it is `index.md`, `team/<slug>.md` or `projects/<project>/<slug>.md`. A slug is `[a-z0-9][a-z0-9-]{0,63}`: lowercase ASCII only, so a dot name, upper case or a character outside ASCII is refused.
- [ ] `<project>` is the name of a project the daemon knows, and a slug itself. A project whose name is not a slug has no pages.
- [ ] `CLAUDE.md`, `CLAUDE.local.md`, `AGENTS.md` and `GEMINI.md`, in any letter case, are never pages.
- [ ] Whatever lists, reads, copies or syncs the wiki asks this one check (`team_memory::is_wiki_page`).

**Access**

- [ ] A teammate's chat gets the rules for its own workspace's wiki, and never for another workspace's. The wiki is not one of its added folders until the page check guards it: in `acceptEdits` Claude writes an added folder's files without asking.
- [ ] No rule allows a write in the wiki. Claude's rules ignore letter case, and a Bash redirect is matched against them too, so a rule allowing `team/*.md` would let a redirect to `team/Naming.md` replace `team/naming.md`.
- [ ] In `team/` and each project's folder, deny rules refuse the names a rule was seen to refuse in a real `claude -p`: a space, dot or tab before `.md`, a name starting with a dot, a character outside ASCII, and every ASCII punctuation character but `-`, `?` and `\`, each its own rule (`team::BAD_PAGE_NAMES`).
- [ ] What Claude reads its rules from (`.claude/`, `CLAUDE.md`, `CLAUDE.local.md`, `.mcp.json`), and the files other agents read theirs from (`AGENTS.md`, `GEMINI.md`), are denied in the wiki at any depth, as written and in any letter case.
- [ ] `TEAM.md` and `history/` beside the wiki stay closed to teammates.
- [ ] A teammate's Claude loads no `CLAUDE.md` from its added folders: its settings set `CLAUDE_CODE_ADDITIONAL_DIRECTORIES_CLAUDE_MD` to `0`, which outranks the user's settings, and the variable is taken out of the environment its chat inherits.
- [ ] When the wiki's folders are not there as real folders (a link where one belongs), or its path holds a character a rule reads as a pattern (`* ? [ ] { } ( ) ! \`), the chat gets no rule for it.
- [ ] A session a teammate starts gets no access to the wiki.
- [ ] A teammate's chat is started by its teammate's rules as they are at each start, never by those saved with the chat: after a restart or an upgrade, and for a message held while the daemon started, the chat gets the rules above. When they cannot be built, the chat takes no message ("this teammate's chat needs restarting"). A project renamed in its workspace, or one that joins it, gives a running chat its rules from the next message.

## Data and config

`<home>/team/.shared/<workspace>/wiki/`, beside the team's `TEAM.md` and `history/` (X133). Nothing is added to `team.json`.

## Security considerations

- Every teammate of a workspace writes the wiki, so the daemon follows no link in it, and no rule allows a write there: Claude's rules ignore letter case, so a rule cannot tell a page from `Naming.md`.
- A file a teammate wrote that the page check refuses is never treated as a page.
- On the Mac's disk letter case does not tell folders apart, so `Team/x.md` would land in `team/x.md`. The page check refuses `Team/x.md` (upper case), so it is never written as a page: a page is reached only by its exact lowercase path.

## Out of scope

- Copying the wiki to other hosts, and the teammate list across hosts.
- A Wiki page in the app or on the phone, and methods to read the wiki.
- The nightly copy of the wiki.
- Deleting pages.

## Test plan

- Unit (`moonlet-core/src/team_memory.rs`): the page check against a literal table; the wiki made with an empty index, an index already there kept; a file cut inside a character by the 1 MiB read limit read up to the last whole one; links in the wiki, or on the way to it, not followed; a wiki whose path a rule cannot name is not ready; nor one holding `.claude`, `.Claude`, a dot file three deep, `AGENTS.md`, a link, a FIFO or 5,001 entries.

- Unit (`moonlet-core/src/team.rs`): `a_teammate_writes_the_wiki_pages_and_nothing_else_there` (the exact allow, deny and `env` settings, no allow rule, no hook and no added folder for the wiki, no rule without a wiki); `a_teammates_chat_refuses_bad_page_names_in_the_wiki`; `a_teammates_chat_starts_with_who_it_is_and_what_it_may_do` (`TEAM.md` and `history/` closed).
- Unit (`moonlet-core/src/session.rs`): `a_teammate_gets_only_its_own_workspaces_wiki`; `a_session_a_teammate_starts_carries_the_teammate` (a session it starts gets no rule); `a_restored_teammate_chat_starts_with_the_rules_its_teammate_has_now`; `a_held_message_of_a_restored_teammate_chat_runs_by_the_rules_now`; `a_teammate_chat_whose_rules_cannot_be_built_does_not_start`; `a_running_teammate_chat_that_cannot_take_new_rules_takes_no_more_messages`; `a_running_teammate_chat_follows_its_workspaces_project_names`.
- Unit (`moonlet-core/src/chat/runtime.rs`): `a_teammates_agent_loads_no_claude_md_from_its_added_folders` (another chat keeps the variable).
- Daemon (`moonletd/tests/daemon.rs`): `a_live_upgrade_leaves_no_agent_of_an_idle_teammate_chat_running`.
- Manual, with real `claude -p`: the settings' `0` wins over a `1` in the environment or in project settings; a page that is a link to a file outside the wiki, existing or not, is neither read nor written without asking; `a_b.md`, a space, a tab and an emoji in `team/` are refused by the deny rules.

## Open questions

- Projects whose names are not slugs: they have no pages until the user decides how they are named in the wiki.
