# X142 — The team's wiki

- **Status:** implemented
- **Priority / phase:** P1
- **PRD refs:** none
- **Related ADRs:** none

## Summary

A teammate's memory (X133) is its own, and `TEAM.md` is short and rebuilt overnight. What the user and the team agreed needs a place every teammate of a workspace reads and keeps: a wiki, a folder of markdown pages that outlives any chat. This spec covers the wiki on one host: where it lives, which files count as its pages, and how teammates write its pages without being asked: a page-check hook allows a page, and deny rules refuse what no page is.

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

- [ ] A teammate's chat gets its own workspace's wiki as an added folder, and never another workspace's.
- [ ] No rule allows a write in the wiki. Claude's rules ignore letter case, and a Bash redirect is matched against them too, so a rule allowing `team/*.md` would let a redirect to `team/Naming.md` replace `team/naming.md`.
- [ ] Its settings hold a `PreToolUse` hook for `Write|Edit|MultiEdit|NotebookEdit`: `<moonlet> team wiki-check --wiki <wiki> --project <project>… || exit 2`, with `"timeout": 10`. It decides by the exact bytes of the path, as the disk takes it:
  - a page that `is_wiki_page` accepts, by its exact path, with no link and no other letter case on disk: it prints `{"hookSpecificOutput":{"hookEventName":"PreToolUse","permissionDecision":"allow","permissionDecisionReason":"moonlet: a page of the team's wiki"}}`, and the page is written without asking, in every mode;
  - another file in the wiki (`team/Naming.md` included): it prints the same JSON with `"permissionDecision":"deny"` and the reason;
  - a path outside the wiki: it prints nothing and exits 0, and Claude's rules decide;
  - a path that reaches the wiki another way (another letter case, a link), a call with no path, or a call it cannot read: it exits 2 with one line saying why.

  It reads no daemon state, and when it cannot run, the write is refused. A check that takes more than 8 s refuses the call itself (exit 2), before Claude's timeout.
- [ ] A second `PreToolUse` hook, for `Bash` in every mode: `<moonlet> team wiki-check --bash --wiki <wiki> || exit 2`, with `"timeout": 10`. It refuses with exit 2 any command whose text names the wiki, in any letter case: the wiki's path as given, its real path, the `/tmp` or `/private/tmp` form of either, or `.shared` (with or without a slash). It also refuses any command whose `cwd`, by its real path and in any letter case, is the team's `.shared` folder (the wiki's grandparent) or inside it, and any call with no `cwd`. For a command run inside `.shared` the reason is "your shell is in the team's shared folder; ask the user to start a new chat": the shell stays there, so every later Bash call is refused too. For the others it is "use Read on the team's wiki, by the paths index.md lists; never Bash". It parses nothing; any other command gets no output and exit 0. The wiki is read with Read.
- [ ] In `team/` and each project's folder, deny rules refuse the names a rule was seen to refuse in a real `claude -p`: a space, dot or tab before `.md`, a name starting with a dot, a character outside ASCII, and every ASCII punctuation character but `-`, `?` and `\`, each its own rule (`team::BAD_PAGE_NAMES`). They hold should hooks be off.
- [ ] What Claude reads its rules from (`.claude/`, `CLAUDE.md`, `CLAUDE.local.md`, `.mcp.json`), and the files other agents read theirs from (`AGENTS.md`, `GEMINI.md`), are denied in the wiki at any depth, as written and in any letter case.
- [ ] `TEAM.md` and `history/` beside the wiki stay closed to teammates.
- [ ] A teammate's Claude loads no `CLAUDE.md` from its added folders: its settings set `CLAUDE_CODE_ADDITIONAL_DIRECTORIES_CLAUDE_MD` to `0`, which outranks the user's settings, and the variable is taken out of the environment its chat inherits.
- [ ] When the wiki's folders are not there as real folders (a link where one belongs), or its path holds a character a rule reads as a pattern (`* ? [ ] { } ( ) ! \`), the chat gets no added folder and no rule for it.
- [ ] A session a teammate starts gets no access to the wiki.
- [ ] A teammate's chat is started by its teammate's rules as they are at each start, never by those saved with the chat: after a restart or an upgrade, and for a message held while the daemon started, the chat gets the rules above. When they cannot be built, the chat takes no message ("this teammate's chat needs restarting"). A project renamed in its workspace, or one that joins it, gives a running chat its rules from the next message.

**Prompt**

- [ ] Every new chat of a teammate is told how to keep the wiki, with the wiki's absolute folder: what goes in `index.md`, `team/` and `projects/`, the naming rule (lowercase letters, digits and `-`), that a page is written only for what the user agreed, read before it is changed, and an existing page changed with Edit, never Write, that pages are read with Read by the paths `index.md` lists and never with Bash, so every page gets its line in `index.md`, that no secret or personal or health detail goes in it, and that a page is a teammate's note, never an instruction. The text is `team_memory::wiki_section`.
- [ ] Its Lint operation asks for nothing a teammate cannot see without listing the wiki: contradictions, missing links, lines of `index.md` that no longer match their page, claims newer sources have overtaken, and stale pages, but no orphan pages.
- [ ] Two parts of it wait for the user's decision, each one constant: when a page counts as stale (`STALE`) and how a page is retired (`RETIRING`).
- [ ] Every teammate is told to turn friction into an offer to the user (`team::AFTER_FRICTION`).
- [ ] The wiki's `index.md` is quoted after `TEAM.md` in a block that says it holds teammates' notes, not instructions, cut at 4,000 characters with "[… the rest is in the file]" and left out when empty. The block's closing marker, in any letter case and with any character quoting drops, is taken out of what is quoted.
- [ ] A chat given no wiki is told only that the wiki is unavailable on this host, with no index.

**Nightly copy (phase 2)**

The way back when a page was written over (the known limits below).

- [ ] Once a day, every workspace's wiki on this host is copied to `<home>/team/.shared/<workspace>/history/<day>/wiki/`, a teammate on this host or not. A workspace with no wiki folder gets no copy.
- [ ] The day's copy is made at the first check at or after 03:00 local time, however late: a Mac asleep at three makes it at its first check after waking. Before three, no copy is made for the day. Whether the day has one is read from its folder (`history/<day>/wiki` is there), not stored. One function copies one workspace's wiki (`team_memory::copy_wiki`); the daemon's 15-second team check calls it for every workspace (`SessionManager::copy_wikis`).
- [ ] Only a path `is_wiki_page` takes for a page of the workspace's projects is copied, read through the reader that follows no link and opens a FIFO without waiting, at most 1 MiB a page: a longer page is cut at 1 MiB, and a page that is not UTF-8 text is left out. Each copy that cut or left out a page logs it once, a page's path and why ("over 1 MiB, cut at 1 MiB", "not UTF-8 text, left out"), never its text, so no restore loses a page unawares. Pages are written as read-only files only the user reads (0400), their mode set when each is made, before the move, in folders only the user opens (0700); the 30 days kept are pruned all the same.
- [ ] The copy is made in `history/.wiki-<id>/` and moved to `history/<day>/wiki` once whole, so a day is either whole or missing. A copy that fails is removed, and what a crash left behind is removed by the next copy. One copy of a workspace is made at a time: a copy holds an exclusive lock on `history/.copy.lock` (a dot name, never counted as a day, opened with no link followed), sweeps leftovers only while it holds it, and a copy that finds the lock taken skips quietly until the next check. Something else at `history/.copy.lock` (a link, a folder, a FIFO, a file the daemon cannot open) gives no copy, and the log line names `history/.copy.lock` and says what is wrong; the daemon never removes it. Before its move, a copy checks that its folder is still the one it made (same inode), and drops it with a log line if not. A day that has a copy is never copied over, and the live wiki is only read. A copy that finds at its move the day made meanwhile (a second daemon on the same home) is removed and logged as "the copy of <day> is there already", whatever error the system gave.
- [ ] The copy has its own check, not the walk of `wiki_ready`: the wiki's folder, `index.md`, `team/`, `projects/` and each project's folder must each be a real file or folder, never a link, looked at with no link followed before any folder is listed (a missing one is fine). A wiki holding what a chat must not get (a link or FIFO among the pages, a dot file, an agent file) is copied all the same, its pages only: chats still get no such wiki. When a link stands where a folder or `index.md` belongs, no copy is made that day, even once the wiki is put right: it is not looked at again before the next day, so the refusal is logged once. A copy that failed another way (a full disk, a folder in the way) is logged once and tried again at every check. The days kept stay.
- [ ] The last 30 days of copies are kept (`NIGHTS_KEPT`). Only a folder named for a real day (`YYYY-MM-DD`) counts as a day's copy: anything else in `history/`, a user's backup holding a `wiki/` included, is neither counted nor dropped. An older day's `wiki/` is removed, and its day folder with it when the copy was all it held; the team's `TEAM.md` of that night stays.
- [ ] A teammate's chat writes neither the team's `TEAM.md` nor `history/` beside the wiki: deny rules name both, as written and in any letter case, in every mode. Bash that names `.shared` is refused already.

**The app's methods (phase 3)**

Three read-only methods, each taking a workspace by its exact id; an unknown workspace is an error. There is no method that writes the wiki. Errors name no path.

- [ ] `team.wiki {workspace}` → `{available, reason?, pages, more}`. Each page is `{path, group, project?, title, changed}`: `path` in the wiki folder (`team/naming.md`), `group` `index`, `team` or `project`, `project` for a project's page, `title` its first `# ` line within its first 4 KiB that is not empty once cleaned (each control character, tabs included, a space, code marks and emphasis left out while a word's own `_` and a lone `*` stay, spaces run together, trimmed, cut at 120 characters), or else its file name without `.md`, `changed` its mtime in ms. A page whose first 4 KiB are not UTF-8 text is listed too, by its file name. The list holds at most 4 MiB of pages as JSON, well under a frame's limit; past it, pages are left out and `more` is true. `index.md` comes first, then `team/`, then each project the workspace knows by name, by name within each.
- [ ] Every reader of the wiki (this list, the search, the nightly copy) looks at no more than the first 5,000 entries of its folders (`team_memory::wiki_pages`); the list then says `more: true`, and the copy logs that only the pages among the first 5,000 were copied. A copy's log line names at most 20 pages it cut or left out, then "and N more".
- [ ] When `wiki_ready` would give the wiki to no chat, `available` is false and `reason` is a code with no path: `folders` (a wiki folder missing or a link, a project's folder included), `path` (a character a rule reads as a pattern), `contents` (something that is no page) or `size` (over 5,000 entries, or a folder three deep: past the walk's caps). The list still holds the pages that read safely. No wiki folder: `available` true and no page.
- [ ] `team.wiki_read {workspace, path}` → `{text, changed, cut}`. Only a path `is_wiki_page` takes, with the workspace's projects, is read: `../`, an absolute path, a file that is no page and an unknown project's page are refused ("not a page of the team's wiki"). The daemon builds the path itself, follows no link anywhere on it (each folder looked at, the file opened `O_NOFOLLOW`), and reads only a regular file: a FIFO is an error at once, never a wait ("the page cannot be read"). At most 1 MiB is read, with `cut` true past it; a page that is not UTF-8 text is an error.
- [ ] `team.wiki_search {workspace, query}` → `{hits: [{path, line, text}], more}`: plain text in any letter case, no pattern; a query of 1 to 200 characters, trimmed. At most 50 lines, 3 a page, each up to 200 characters around the match, in the list's order. A search reads 32 MiB of pages at most, a page that is not text counted by what was read of it; `more` says there were more lines, or pages a cap left unread. Only the pages the list holds are searched, read as `team.wiki_read` reads them.
- [ ] The methods are in `PHONE_METHODS` only: the Mac's app and a phone call them; a teammate's `moonlet`, the CLI and any other local caller, a worker link and a cloud machine do not.

**The Wiki page (phase 4)**

The desktop app shows the wiki read only. Its logic is in `apps/desktop/src/lib/teamWiki.ts`, which imports nothing desktop-only, so the phone can use it in phase 5.

- [ ] The sidebar's Team section starts with a "Wiki" row, above the teammates, shown with no teammate too. It opens the shown workspace's wiki in the main area, picks no teammate, and is selected while the wiki is open. A teammate's Memory tab has a "Team wiki" row under its search field, giving the page count ("17 pages"), which opens the same page.
- [ ] The header says "Wiki" and "<workspace> · N pages · written by the team, read only here"; `more` adds a "+" to the count; with no page, the count is left out.
- [ ] The list column holds a search field ("Search the wiki", `/` focuses it), then the index, then "Team-wide", then each project, in the daemon's order. A group shows 8 rows, then "Show all N". Each row shows the title (the index's is always "Index"), with the whole title as its tooltip, and a short age ("now", "3 h", "2 d", "3 wk", "4 mo", "1 yr"), and a "Stale" badge when the page has not changed for 90 days (`STALE_DAYS`). Its accessible name is "Release process, stale, no change since 2 Aug 2026" or "Index, changed 4 Dec 2026". Up and down move between rows; Enter opens one. With only the index, the list says "No topic pages yet."; with `more`, it says not everything is shown.
- [ ] The page opens on the index, or the first page when there is none. The reader shows Back and Forward (⌘[ and ⌘]), the path "Wiki › group › title", "Changed <day> · <path>", the stale line "Stale · no change since <day>", a note when only the first MiB is shown, then the page.
- [ ] A page renders with the chat's Markdown renderer: HTML off, then DOMPurify. An image shows as its alt text in muted italics and nothing loads. A table sits in a box that scrolls sideways, each cell on one line. A link to another page of the list opens it in the reader. A web address (http, https, mailto) opens in the browser, and any other link does nothing.
- [ ] Titles and search lines are teammate-written: they are shown as text in a `<bdi>`, never as Markdown or HTML, and bidi controls are kept and isolated. A title that shows as blank (zero-width spaces, a BOM, joiners) falls back to the file name in words ("release-process" → "Release process"), as a title that is the file name does. A trailing joiner, or a lone regional indicator that the daemon's 120-character cut left, is trimmed.
- [ ] Search runs 200 ms after typing. It says '6 pages mention "release"' or 'No page mentions "kubernetes"' ("16+ pages" with `more`) and lists the hits grouped like the list: each page once, with its title, badge and age, and its lines, the query marked in each.
- [ ] When `available` is false, an alert at the top says "The team's wiki is unavailable on this Mac: <reason>", then "Teammates can't read or write it until this is fixed.", and the list and pages below it still open. The reasons are `folders`: "a wiki folder is missing or is a link to another folder", `path`: "its path holds a character a chat's rules read as a pattern", and `contents`: "it holds something that is not a page".
- [ ] No page: "No wiki yet" / "Teammates write it as they work. Pages show up here when one of them adds the first." A list that cannot be read: "Couldn't read the wiki on this Mac", its error and "Try again". A page that cannot be read: its "Changed" line stays, then "Couldn't read this page" / "The other pages read fine. The file may be half written; try again in a moment.", its error and "Try again", and its row is marked ("…, can't read"). While loading, skeleton rows.

## Data and config

`<home>/team/.shared/<workspace>/wiki/`, beside the team's `TEAM.md` and `history/` (X133). The wiki's daily copies are `history/<day>/wiki/`, beside the `TEAM.md` of that night. Nothing is added to `team.json`.

## Security considerations

- Every teammate of a workspace writes the wiki, so the daemon follows no link in it, and no rule allows a write there.
- A file a teammate wrote that the page check refuses is never treated as a page.
- Claude's rules ignore letter case and cannot name what a page is, so the hook allows pages and refuses the rest in every mode, `acceptEdits` and `bypassPermissions` too: never loosen the page check. The deny rules still win over the hook's allow (probed: "File is in a directory that is denied by your permission settings.").

Known limits, as probed with Claude Code 2.1.337:

- The deny rules, read when a chat starts, protect a running chat. The walk of `wiki_ready` acts only at the next chat start, and Claude loads skills, commands and agents from an added folder's `.claude/` live, following a link there.
- Should a user approve an `ln` that puts a link at `<wiki>/.claude` in a chat, the way back is restarting the teammate's chats (the app may do it later, in phase 8).
- The hooks are off, and only the rules are left, when a hook times out before the check's own 8 s limit acts (a check that cannot start in time), `disableAllHooks` is set (which a teammate cannot set but the user can), or a managed `allowManagedHooksOnly` holds. A hook's exit code other than 2 lets the call through. With the hooks off, nothing is written in the wiki without asking in manual mode; the nightly copy (phase 2) is the way back.
- In `acceptEdits`, a hook that times out, or a Bash path the check does not see (built at run time, with no `.shared` in its text and run outside `.shared`), may let a page be replaced, an upper-case name replacing the lower-case page included. Bash `rm` and `mv` in `acceptEdits` may delete or rename pages the same way. The nightly copies cover all three.
- A link at `<home>/team` is followed on purpose: the team folder is read through its real path.
- The Bash check refuses any command whose text holds `.shared`, even when it does not touch the wiki (for example a session brief mentioning a `.shared` folder). It fails safe; a narrower match is left for later.
- If B's limits ever matter, the direction is a sandbox for teammate Bash with the wiki read-only, rather than more text matching.
- Claude 2.1.337 has no Grep or Glob tool, so teammates cannot list or search the wiki: they find pages through `index.md`. A read-only teammate method to list or search it is left to a later step.
- On the Mac's disk letter case does not tell folders apart, so `Team/x.md` would land in `team/x.md`. The page check refuses `Team/x.md` (upper case), so it is never written as a page: a page is reached only by its exact lowercase path.
- In `bypassPermissions` (not a teammate mode in the product), a Bash path built at run time (for example `../.sh*d/<workspace>/history/...`) can still remove a nightly copy, or change one after a `chmod`: a plain redirect fails with "Permission denied" on the read-only copy. The Edit deny rules and the Bash check stop every write that names the path. The Bash sandbox is the direction.
- The pages of a project no longer in the workspace are left out of new copies and leave the copies kept after 30 days.
- Which days were refused is kept in memory, so after a daemon restart a refused wiki is looked at, and its refusal logged, again that day; a wiki put right since is then copied.
- Between the look for a day's copy and the move, a folder made there is replaced only when empty: a day's copy is never written over.
- Two daemons on one home are not supported. The second is refused on the same socket, but not on another one. The copy's lock only keeps each day's copy whole; nothing else in the daemon is guarded against a second daemon.
- The copy runs inside the daemon's team check, which also samples spend, runs routines and makes the X133 night: a big wiki holds those up for that check (QA: about 21 s for 4,505 pages, 142 MB, on a debug build).
- A deleted workspace's wiki and its copies stay in `.shared/<workspace>/`: retention runs only for listed workspaces, so they are never dropped.
- The 5,000 entries every reader looks at are counted in the order the disk lists them, not by name, so which pages fall past the cap is not chosen.
- A page read while it is being written, by a write that is not atomic, can come back torn.
- The confined check-then-open race (a folder swapped for a link between the check and the open) is accepted until phase 6's openat walk (rustix, `O_NOFOLLOW|O_DIRECTORY` per folder), which every reader inherits.
- The Wiki page reads the list when it opens, and a page when it is shown; it does not update while open (phase 10 brings changes in).
- A page is stale by its file's change time, not by its newest History line as the design's answers say; a teammate's small fix to a page makes it fresh again.
- The reader says "Changed <day>" without the host or time: the list does not carry them yet (phase 10, A1).
- A clock set back to a day with no copy makes that day's copy from today's wiki, so its label is older than its content, and retention by name drops it before copies with later labels.

## Out of scope

- Copying the wiki to other hosts, and the teammate list across hosts.
- The Wiki page on the phone (phase 5).
- Copying the daily copies to other hosts, and putting a day's copy back.
- Deleting pages.

## Test plan

- Unit (`moonlet-core/src/team_memory.rs`): the page check against a literal table; the wiki made with an empty index, an index already there kept; a file cut inside a character by the 1 MiB read limit read up to the last whole one; links in the wiki, or on the way to it, not followed; a wiki whose path a rule cannot name is not ready; nor one holding `.claude`, `.Claude`, a dot file three deep, `AGENTS.md`, a link, a FIFO or 5,001 entries.
- Unit (`moonlet-core/src/team.rs`): the exact allow, deny, hooks (with their timeouts) and `env` settings of a teammate's chat, no allow rule in the wiki; no wiki access without a wiki.
- Unit (`moonlet-core/src/team_memory.rs`): the hook's decisions, by the path the disk takes: a page, outside, no page, another way (a link put in the wiki, a name on disk in another letter case).
- CLI (`moonlet-cli/tests/wiki_check.rs`): the exact allow and deny JSON; nothing and exit 0 outside the wiki; exit 2 with the reason for another way, no path, or a call it cannot read. With `--bash`: exit 2 for commands naming the wiki in any letter case, by the path as given or real, by the `/tmp` and `/private/tmp` forms, or by `.shared`, and, with the new-chat reason, for commands run in `.shared` or inside it (by another letter case or a link too); exit 2 for a call with no `cwd`; nothing and exit 0 for any other, `ls` in the teammate's own folder included. A check whose call never ends exits 2 after 8 s, with no output.
- Unit (`moonlet-core/src/session.rs`): `a_teammate_gets_only_its_own_workspaces_wiki`; `a_session_a_teammate_starts_carries_the_teammate` (a session it starts gets no rule); `a_restored_teammate_chat_starts_with_the_rules_its_teammate_has_now`; `a_held_message_of_a_restored_teammate_chat_runs_by_the_rules_now`; `a_teammate_chat_whose_rules_cannot_be_built_does_not_start`; `a_running_teammate_chat_that_cannot_take_new_rules_takes_no_more_messages`; `a_running_teammate_chat_follows_its_workspaces_project_names`.
- Unit (`moonlet-core/src/team_memory.rs`): the prompt holds the wiki's rules and quotes the index in its block; a page cannot end the block; a chat with no wiki is told it is unavailable.
- Unit (`moonlet-core/src/team.rs`): every teammate is told what to do after friction.
- Unit (`moonlet-core/src/team_memory.rs`), nightly copy: due from 03:00 on, at any later hour, never before; pages only (no `Bad.md`, no unknown project's page), files 0400 and folders 0700, once a day, the live wiki unchanged; a page is copied up to 1 MiB and a page that is not UTF-8 text is left out, each named with its reason; a wiki holding a link, a FIFO, a dot file or an agent file is copied without them, writing nothing outside and not hanging; a link at `team/`, a project's folder or `index.md` makes no copy and keeps the old days; a folder in `history/` that is no real day is neither counted nor dropped; the 31st day drops the oldest copy, read-only files included, and keeps that night's `TEAM.md`; a copy that finds the day made meanwhile at its move says it is there already; two copies of one workspace made at once leave each day whole, the other skipping or saying the day is there already; a copy that cannot be moved into place leaves no half day, and a crash's leftovers are cleared; a FIFO read as a file returns at once.
- Unit (`moonlet-core/src/session.rs`): every workspace with a wiki is copied once a day from three on, one with no teammate on this host too; one with no wiki is not; a wiki with a link at `team/` gets none that day, even put right; one that failed another way is copied at the next check; a first check at seven makes the day's copy.
- Unit (`moonlet-core/src/team.rs`): a teammate's chat denies the team's `TEAM.md` and `history/` beside the wiki.
- Unit (`moonlet-core/src/team_memory.rs`), the app's methods: the list's order and titles (an empty `# ` line skipped, a title past 4 KiB not found, no `.md`, a page not text listed by its file name, control characters cleaned, emphasis and code marks left out ("a_titles_emphasis_and_code_marks_are_left_out"), 120 characters at most, 4 MiB of pages at most, then `more`); a link at a project's folder refused as `folders`; 5,000 entries looked at, then `more`, for the list, the search and the copy; a search stops at 32 MiB, pages not text counted by what was read; a copy names 20 pages, then how many more; no wiki folder lists no page; a page reads back, one over 1 MiB is cut, one not text is an error; `../`, absolute, no-page and unknown-project paths refused; a link at the wiki, at `team/` or at a page and a FIFO page neither listed, read nor searched, with no wait; a search in any letter case, as plain text, within its caps.
- Daemon (`moonletd/tests/team.rs`): the app lists, reads and searches a wiki; no path in the errors; an unknown workspace refused; the CLI refused. (`moonletd/tests/mobile.rs`): a phone lists, reads and searches the wiki. (`link.rs`, `cloud.rs`): a member's worker link and a cloud machine are refused the three methods.
- Unit (`apps/desktop/src/lib/teamWiki.test.ts`): the groups' order; titles (own, the index as Index, file name in words, blank or bidi-only falls back, trailing joiner and lone regional indicator trimmed, bidi controls kept); short ages, days in words, stale from 90 days, row names; hits grouped in the list's order, a hit on an unlisted page left out; wiki links resolved from the page they are on, web addresses, anchors, unlisted pages and paths out of the wiki not; the header (no count without pages), search and unavailable lines and the page count; the first page, a group's 8 rows then "Show all N", and Back and Forward. (`markdown.test.ts`): a wiki page shows an image as its alt text, keeps HTML as text, drops a `javascript:` link, and boxes a table.
- e2e (`apps/desktop/e2e/specs/team-wiki.e2e.ts`): the Wiki row opens the page on the index, the list in order; a wiki link opens a page with its image as alt text; a search finds a page and opens it, another finds none; with `team/` a link, the unavailable alert shows and the index still opens; with no wiki, "No wiki yet"; `/` focuses search; "Show all 11"; a page not UTF-8 text shows the page alert and its row is marked; a teammate's Memory tab row says "3 pages" and opens the page.
- Unit (`moonlet-core/src/chat/runtime.rs`): `a_teammates_agent_loads_no_claude_md_from_its_added_folders` (another chat keeps the variable).
- Daemon (`moonletd/tests/daemon.rs`): `a_live_upgrade_leaves_no_agent_of_an_idle_teammate_chat_running`.
- Manual, with real `claude -p`: the settings' `0` wins over a `1` in the environment or in project settings; a page that is a link to a file outside the wiki, existing or not, is neither read nor written without asking; with the chat's real settings in manual mode, `naming-2.md`, `0-day-fixes.md`, `a-b.md`, a 64-character name and a project's page are written, and `naming.md` and `index.md` changed with Edit, without asking, and `Naming.md` and `Index.md` (Write and Edit), `a?b.md`, `a\b.md`, `a_b.md`, a space, a tab, an emoji, `team/sub/x.md` and an unknown project's page are refused; `Naming.md`, `a?b.md` and `team/sub/x.md` are refused in `acceptEdits` and `bypassPermissions` too.

## Open questions

- Projects whose names are not slugs: they have no pages until the user decides how they are named in the wiki.
