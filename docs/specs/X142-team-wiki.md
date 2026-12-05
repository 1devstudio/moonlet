# X142 — The team's wiki

- **Status:** implemented
- **Priority / phase:** P1
- **PRD refs:** none
- **Related ADRs:** none

## Summary

A teammate's memory (X133) is its own, and `TEAM.md` is short and rebuilt overnight. What the user and the team agreed needs a place every teammate of a workspace reads and keeps: a wiki, a folder of markdown pages that outlives any chat. This spec covers the wiki on one host: where it lives, how teammates get to write it without being asked, and which files count as its pages.

## Behaviour and acceptance criteria

**Layout**

- [ ] A workspace's wiki is `<home>/team/.shared/<workspace>/wiki/`: `index.md`, `team/<topic>.md` and `projects/<project>/<topic>.md`.
- [ ] It is made with its folders and an empty `index.md` whenever a teammate's memory is made, and an `index.md` already there is kept as it is, even when it cannot be read as text. A link in the wiki, or on the way to it (`.shared` included), is never followed, and it keeps no teammate's memory from being made nor its chat from starting.

**Pages**

- [ ] A path in the wiki is a page only when it is `index.md`, `team/<slug>.md` or `projects/<project>/<slug>.md`. A slug is `[a-z0-9][a-z0-9-]{0,63}`: lowercase ASCII only, so a dot name, upper case or a character outside ASCII is refused.
- [ ] `<project>` is the name of a project the daemon knows, and a slug itself. A project whose name is not a slug has no pages.
- [ ] `CLAUDE.md`, `CLAUDE.local.md`, `AGENTS.md` and `GEMINI.md`, in any letter case, are never pages.
- [ ] Whatever lists, reads, copies or syncs the wiki asks this one check (`team_memory::is_wiki_page`).

**Access**

- [ ] A teammate's chat gets its own workspace's wiki as an added folder, and never another workspace's.
- [ ] Rules let it write pages without asking: `Edit(//<wiki>/index.md)`, `Edit(//<wiki>/team/*.md)`, and `Edit(//<wiki>/projects/<project>/*.md)` for each project of its workspace whose name is a slug. There is no rule for the whole folder, so `team/sub/x.md`, `other.md` or a page of an unknown project asks the user in the chat's mode.
- [ ] Its settings hold a `PreToolUse` hook for `Write|Edit|MultiEdit|NotebookEdit`: `<moonlet> team wiki-check --wiki <wiki> --project <project>… || exit 2`. It refuses, with one line saying why, every write in the wiki that `is_wiki_page` refuses, by the exact bytes of its path (`team/Naming.md` included), and a path that reaches the wiki another way (another letter case, a link). It reads no daemon state, and when it cannot run, the write is refused.
- [ ] In `team/` and each project's folder, deny rules refuse the names a rule was seen to refuse in a real `claude -p`: a space, dot or tab before `.md`, a name starting with a dot, a character outside ASCII, and every ASCII punctuation character but `-`, `?` and `\`, each its own rule (`team::BAD_PAGE_NAMES`). They hold should hooks be off.
- [ ] What Claude reads its rules from (`.claude/`, `CLAUDE.md`, `CLAUDE.local.md`, `.mcp.json`), and the files other agents read theirs from (`AGENTS.md`, `GEMINI.md`), are denied in the wiki at any depth, as written and in any letter case.
- [ ] `TEAM.md` and `history/` beside the wiki stay closed to teammates.
- [ ] A teammate's Claude loads no `CLAUDE.md` from its added folders: its settings set `CLAUDE_CODE_ADDITIONAL_DIRECTORIES_CLAUDE_MD` to `0`, which outranks the user's settings, and the variable is taken out of the environment its chat inherits.
- [ ] When the wiki's folders are not there as real folders (a link where one belongs), or its path holds a character a rule reads as a pattern (`* ? [ ] { } ( ) ! \`), the chat gets no added folder and no rule for it.
- [ ] A session a teammate starts gets no access to the wiki.

## Data and config

`<home>/team/.shared/<workspace>/wiki/`, beside the team's `TEAM.md` and `history/` (X133). Nothing is added to `team.json`.

## Security considerations

- Every teammate of a workspace writes the wiki, so the daemon follows no link in it, and the rules name the page folders only.
- A file a teammate wrote that the page check refuses is never treated as a page.
- Claude's rules ignore letter case and cannot name what a page is, so the hook is the gate in every mode, `acceptEdits` and `bypassPermissions` too: never loosen the page check.
- Known limit: hooks off (`disableAllHooks`, which a teammate cannot set but the user can) leave only the rules, and then an upper-case name, `?` or `\` in `team/` or a project's folder is written without asking, and an upper-case name replaces the page of the same name in lower case; the nightly copy (phase 2) is the way back.
- On the Mac's disk letter case does not tell folders apart, so `Team/x.md` is written to `team/x.md`, as a page.

## Out of scope

- Copying the wiki to other hosts, and the teammate list across hosts.
- A Wiki page in the app or on the phone, and methods to read the wiki.
- The nightly copy of the wiki.
- Deleting pages.

## Test plan

- Unit (`moonlet-core/src/team_memory.rs`): the page check against a literal table; the wiki made with an empty index; links in the wiki not followed.
- Unit (`moonlet-core/src/team.rs`): the exact allow, deny, hook and `env` settings of a teammate's chat; no wiki access without a wiki.
- Unit (`moonlet-core/src/team_memory.rs`): the hook's refusals; no link on the way to the wiki followed. CLI (`moonlet-cli/tests/wiki_check.rs`): exit 0 for a page, 2 with the reason otherwise, 2 for a call it cannot read.
- Unit (`moonlet-core/src/session.rs`): a teammate gets only its own workspace's wiki; a session it starts gets none.
- Unit (`moonlet-core/src/chat/runtime.rs`): a teammate's agent runs without `CLAUDE_CODE_ADDITIONAL_DIRECTORIES_CLAUDE_MD`; another chat keeps it.
- Manual, with real `claude -p`: the three rules let `Edit` and `Write` make pages and refuse `team/sub/x.md`; the settings' `0` wins over a `1` in the environment or in project settings; a page that is a link to a file outside the wiki, existing or not, is neither read nor written without asking; with the chat's real settings in manual mode, `naming-2.md`, `0-day-fixes.md`, `a-b.md`, a 64-character name and a project's page are written, and `naming.md` and `index.md` changed with Edit, without asking, and `Naming.md` and `Index.md` (Write and Edit), `a?b.md`, `a\b.md`, `a_b.md`, a space, a tab, an emoji, `team/sub/x.md` and an unknown project's page are refused; `Naming.md`, `a?b.md` and `team/sub/x.md` are refused in `acceptEdits` and `bypassPermissions` too.

## Open questions

- Projects whose names are not slugs: they have no pages until the user decides how they are named in the wiki.
