# X142 — The team's wiki

- **Status:** implemented
- **Priority / phase:** P1
- **PRD refs:** none
- **Related ADRs:** none

## Summary

A teammate's memory (X133) is its own, and `TEAM.md` is short and rebuilt overnight. What the user and the team agreed needs a place every teammate of a workspace reads and keeps: a wiki, a folder of markdown pages that outlives any chat. This spec covers the wiki on one host: where it lives and which files count as its pages.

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

## Data and config

`<home>/team/.shared/<workspace>/wiki/`, beside the team's `TEAM.md` and `history/` (X133). Nothing is added to `team.json`.

## Security considerations

- Every teammate of a workspace writes the wiki, so the daemon follows no link in it.
- A file a teammate wrote that the page check refuses is never treated as a page.
- On the Mac's disk letter case does not tell folders apart, so `Team/x.md` would land in `team/x.md`. The page check refuses `Team/x.md` (upper case), so it is never written as a page: a page is reached only by its exact lowercase path.

## Out of scope

- Copying the wiki to other hosts, and the teammate list across hosts.
- A Wiki page in the app or on the phone, and methods to read the wiki.
- The nightly copy of the wiki.
- Deleting pages.

## Test plan

- Unit (`moonlet-core/src/team_memory.rs`): the page check against a literal table; the wiki made with an empty index, an index already there kept; a file cut inside a character by the 1 MiB read limit read up to the last whole one; links in the wiki, or on the way to it, not followed; a wiki whose path a rule cannot name is not ready; nor one holding `.claude`, `.Claude`, a dot file three deep, `AGENTS.md`, a link, a FIFO or 5,001 entries.

## Open questions

- Projects whose names are not slugs: they have no pages until the user decides how they are named in the wiki.
