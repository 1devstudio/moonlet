# X133 — Teammate memory

- **Status:** implemented
- **Priority / phase:** P1
- **PRD refs:** none
- **Related ADRs:** none
- **Design:** team (session design), pages `teammate` (Memory tab), `memory-file`

## Summary

A teammate (X127) remembers nothing between chats but what it writes down. Each has a memory folder: `MEMORY.md` with its own notes, `TEAM.md` with what is true for the whole team, a log a day, and longer notes by topic. Every new chat starts with the two short files and the last two days of the log. At night the teammate goes through the day's log and updates its notes; the user sees what changed, undoes it, and edits either file.

## User journey

1. Mira works through the day and adds lines to `memory/log/2026-12-03.md`. One starts with `TEAM:`.
2. At 3:00, or when the Mac is next awake that day, the daemon keeps Mira's `MEMORY.md` as that night's, adds the `TEAM:` line to the team's `TEAM.md`, and sends Mira's chat "Nightly notes". Mira updates `MEMORY.md`.
3. In the morning the user opens Mira's page and the **Memory** tab. **Last night** lists the lines that came and went. The user presses **Undo** and the file is as it was.
4. The user opens `TEAM.md`, corrects a line and presses **Save**. Every teammate of the workspace has the new text in its next chat.

## Behaviour and acceptance criteria

The folder

- [ ] A teammate's memory is the folder `memory` in its own folder: `MEMORY.md`, `TEAM.md`, `log/<day>.md`, `notes/<topic>.md` and `history/<day>/MEMORY.md`. It is made when the teammate's chat starts or its memory is first read.
- [ ] A `MEMORY.md` the daemon cannot read as text (not UTF-8, say) is left as it is, never made empty: it is made only where no file is at all (tests `a_memory_file_that_cannot_be_read_is_left_as_it_is` in `team_memory.rs` and in `moonletd/tests/team.rs`).
- [ ] A file that is there but cannot be read as text is never replaced, nor is the last good copy of it: a night is not kept from an unreadable `MEMORY.md`, nor over an unreadable copy; a night is not put back, and Save does not write, over an unreadable `MEMORY.md`; a save of `TEAM.md` and the night leave an unreadable `TEAM.md` or night's copy as they are, and a teammate's copy of `TEAM.md` is left as it is; a new chat's first message says of such a `MEMORY.md` or `TEAM.md` that it cannot be read, and does not leave it out; the one exception is a teammate's own copy of `TEAM.md`, which the team's file replaces when that one is good, since the daemon made the copy; a file over 1 MB is refused in the same places, saying it is larger than 1 MB, and a new chat quotes it up to the limit; a teammate whose notes were not kept that night is not asked to update them (tests `a_memory_file_over_1_mb_is_refused_with_its_reason`, `a_new_chat_quotes_a_memory_file_over_1_mb_up_to_the_limit`, `a_night_is_not_kept_from_a_memory_file_that_cannot_be_read`, `a_night_is_not_put_back_over_a_file_that_cannot_be_read`, `a_save_does_not_replace_a_memory_file_that_cannot_be_read`, `a_save_does_not_replace_a_team_file_or_its_copy_that_cannot_be_read`, `a_teammates_team_copy_is_kept_when_the_teams_file_cannot_be_read`, `a_new_chat_is_told_of_a_memory_file_that_cannot_be_read` in `team_memory.rs` and `the_night_replaces_no_file_that_cannot_be_read` in `session.rs`).
- [ ] `TEAM.md` is one file for all teammates of a workspace, kept by the daemon and copied into each teammate's folder. A teammate's rules deny it editing `TEAM.md` and `history`, in whatever letter case the path is written.
- [ ] A new chat's first message tells the teammate how its memory works and quotes `MEMORY.md`, `TEAM.md`, the team wiki's `index.md` (X142, in a block marked as teammates' notes) and the logs of yesterday and today, each cut at its limit with "[… the rest is in the file]". An empty file is left out.

The night

- [ ] At the first check from 3:00 until midnight in the host's time, once a day a workspace, each teammate's `MEMORY.md` is kept as `history/<day>/MEMORY.md`: a Mac asleep or off at three does it once it is back, and a restart later that day does not do it again. Thirty nights are kept. (`the_night_is_due_once_a_day_from_three_until_midnight` in `team_memory.rs`, `a_night_slept_through_is_gone_through_at_the_first_check_after` in `session.rs`)
- [ ] A night goes through the logs of every day since the last night done, oldest first, seven days back at most. With no night noted, or one noted for a day more than one ahead (a clock that was set wrong), it reads the day before only. A Mac taken to another time zone asks for no day twice. (`the_days_missed_are_made_good_in_one_night`, `a_night_makes_good_seven_days_at_most`, `the_first_night_reads_the_day_before_only`, `a_mac_in_another_time_zone_asks_for_no_day_twice` in `session.rs`)
- [ ] A line of those logs that starts with `TEAM:` is added to the team's `TEAM.md` as "- <fact> (from <name>)", once. Past 2,500 characters the oldest added lines go first; the file before the change is kept. A save of the user's made meanwhile and the night's lines are both kept. (`a_save_of_the_teams_file_while_the_night_runs_loses_neither` in `session.rs`)
- [ ] A teammate that wrote a log on one of those days gets "Nightly notes" in its chat, one message that names each such log, asking it to update `MEMORY.md` from them. A paused teammate and one at its daily limit (X132) are not asked, that night or later for its days.
- [ ] What a night cannot do is left for the next night, up to seven days back, and is not tried again that day: `TEAM:` lines when `TEAM.md` cannot be read or written, a log that cannot be read, and the asking of a teammate whose `MEMORY.md` could not be kept or whose chat could not be sent the message. A night that cannot be noted in `team.json` asks nobody. What was done is not done again: nobody is asked twice for a day, and a line the user took out of `TEAM.md` stays out. (`a_night_that_cannot_write_the_teams_file_adds_its_lines_the_next_night`, `a_teammate_a_night_could_not_ask_is_asked_for_that_day_the_next_night`, `a_log_that_cannot_be_read_is_gone_through_once_it_can_be`, `a_night_that_cannot_be_noted_asks_nobody_until_one_can_be` in `session.rs`)

The app

- [ ] `team.memory` lists the two files with their sizes and limit, the logs newest first, the notes, the nights kept, and `MEMORY.md` as it was before the last night.
- [ ] `team.memory_read` reads a file of the folder. A path outside it, and one that passes through a link, is refused with "<path> is no memory file". `TEAM.md` is read from the team's file itself, not the teammate's copy, so an open editor sees a change made at night, on another device or by a save for another teammate; a missing team file is "", one that cannot be read is an error, and the copy is left as it is (tests `the_team_file_is_read_from_the_teams_file_not_the_teammates_copy`, `a_team_file_that_cannot_be_read_is_a_read_error` in `moonletd/tests/team.rs`).
- [ ] `team.memory_write` saves the user's edit of `MEMORY.md` or `TEAM.md`; any other path is refused, and so is a text over 2,500 characters ("2501 characters; 2500 at most"). An edit of `TEAM.md` reaches every teammate of the workspace.
- [ ] `team.memory_write` with `base`, the text the editor started from, writes nothing when the file now holds anything else, and answers the error code "stale" with "<path> changed since it was read"; the file's bytes stay as they are. A file that is not there holds "". Without `base` (an older app) it saves as before. `TEAM.md` is compared with the team's file, what `team.memory_read` answers, so a read after a refusal shows the text that was compared; the teammate's copy is left as it is. One save through the daemon at a time, so two never both pass the check (tests `a_save_over_the_text_it_was_read_from_is_kept`, `a_save_over_a_file_changed_since_it_was_read_is_refused_as_stale`, `a_save_without_a_base_replaces_the_file_as_before`, `a_missing_memory_file_counts_as_empty_for_a_save`, `a_team_file_save_is_compared_with_the_teams_file_as_it_is_now` in `moonletd/tests/team.rs`; the phone's demo: "refuses a save of Mira's memory as stale when the file changed since it was read" in `apps/mobile/src/lib/demoMac.test.ts`).
- [ ] `team.memory_restore` puts a night's `MEMORY.md` back, keeping the one it replaces as today's night.
- [ ] `team.memory_search` finds the lines that hold the query, whatever its case, 50 at most.
- [ ] All five answer the app only: a teammate's own `moonlet` and any other local process are refused.

Desktop

- [ ] The panel's tabs are **Work**, **Routines**, **Memory** and **Profile**.
- [ ] **Always loaded** lists `MEMORY.md` ("own notes · 1,840 / 2,500") and `TEAM.md` ("shared by team · 1,120 / 2,500"). **Daily log** names today's log "Today", yesterday's "Yesterday" and older ones by their day; **Topic notes** lists notes by name.
- [ ] **Last night** lists the lines the night added and removed in `MEMORY.md`, with **Undo**, which puts the file back. It is not shown when nothing changed.
- [ ] Pressing a file opens it. `MEMORY.md` and `TEAM.md` are edited there: the size is shown beside the limit, and **Save** waits for a change that fits. Logs and notes are read only.
- [ ] A file takes no typing before it was read; one that cannot be read says so (the desktop: "<file> could not be read."; the phone: the daemon's error) and cannot be edited or saved, on both.
- [ ] The text stays editable while a save runs (the desktop's **Save** is disabled and reads "Saving…", as the phone's does). When the save worked: if the text is still what was sent, the desktop closes the dialog and the phone goes back to reading; if it changed meanwhile, the editor stays open with the newer text, what was sent counts as the saved text, and **Save** can be pressed again; if the editor was closed or another file is open, nothing on screen changes but the overview. A failed save keeps the editor and its text. Tests (`apps/desktop/src/lib/teamMemory.test.ts`, used by both): "is done when the editor still holds what was sent", "keeps the editor open when the text changed while the save ran", "is done when the text was changed and typed back to what was sent", "is gone when the editor was closed", "is gone when another file is open, whatever its text".
- [ ] A file that changes while its editor is open (both apps): while an editor of `MEMORY.md` or `TEAM.md` is open, the file is read again every 5 s and when the window or app comes back to the front, one read at a time; a read that began before a save of the file ended is dropped, a failed read changes nothing on screen, and nothing is read while the editor is closed or a night's version shows. With nothing typed the editor takes the new text; when what was typed is the new text, that is the editor's base and nothing is said; otherwise the typing is kept, the new text is held as theirs, and the line "<file> changed while you were editing." with "Show the new version" shows. The new version shows read only ("This is the new version, read only. Yours is kept.", "Back to mine"; the editor named "<file>, new version, read only"; no character count; the main button "Use the new version"); taking it gives "Now editing the new version." with "Bring back mine", which puts the user's text back over the text they started from and measures it against the newest version known: the editor is back in the changed state, and a plain Save never replaces the version taken, unless the user's text is that version or the file is back to where they started. A text of the user's kept that way is never replaced by a later "Use the new version". While theirs is held, Save reads "Save mine anyway" and sends theirs as `base`, so only the version the user was told of is replaced; a file back at the text the editor started from drops the line. A save refused as "stale" reads the file at once and shows this state, with no error toast. A click on the relabelled main button is ignored for 1 s, for the file open when its label changed only: a file opened next starts unguarded. The desktop hides the line while a night's version is picked; the phone shows it above Save, and a file shown with nothing typed simply takes the new text. Tests (`apps/desktop/src/lib/teamMemory.test.ts`): "changes nothing when the file still holds what the editor started from", "drops the new version it told of when the file is back to what the editor started from", "takes the new text when nothing was typed", "takes the new text as its base when what was typed is the new text", "keeps what was typed and holds the new text as theirs", "holds a file changed again as the newer theirs", "starts an editor at the text read", "takes the new version and keeps the user's text as mine, and the text it started from as was", "goes back to the changed state when mine is brought back", "sends the version taken as the base of a save once mine was brought back", "says nothing once mine is brought back when mine is what the file holds", "says nothing once mine is brought back when the file is back to what the editor started from", "keeps the first mine when the version taken was edited and a newer version is taken again", "sends the new version it was told of as the base of a save, else the text it started from", "counts what was sent as its base after a save that stays open, and drops the new version it was told of", "says the file changed while the user's text shows", "says the new version is read only while it shows", "says the new version is being edited once taken", "is gone when no new version is told of nor taken", "ignores a click on the relabelled main button for 1 s after it changed", "guards the main button of the file whose label changed for 1 s", "starts a newly opened file unguarded, whatever the last file's label did"; (`apps/desktop/src/lib/memoryWatch.test.ts`): "reads the file at once and again every 5 s, one read at a time", "reads nothing once stopped", "drops a read that began before a save ended, and reads again once it ended", "shows the saved text when the same file is opened again before a slow save ended", "changes nothing on a failed read once the file was shown", "reads at once when the window comes back to the front", "shows the new version as theirs after a save refused as stale"; (`apps/desktop/src/lib/teamStore.test.ts`): "sends the text the editor started from, and answers saved", "answers stale, with no error toast, when the file changed since it was read", "answers failed, with an error toast, when the save failed otherwise".
- [ ] The phone shows a failed save's error only under the file it was a save of, not under another file opened since (test "shows a failed save's error only under the file it belongs to" in `apps/desktop/src/lib/teamMemory.test.ts`).
- [ ] `MEMORY.md`'s dialog lists the nights kept; picking one shows the file as it was, with **Restore**.
- [ ] The search field lists the lines found with their file and line; pressing one opens the file.

## UI

The design's Memory tab and file dialog. The diff of the last night is the lines that came and went, not a word diff.

## Protocol and RPCs

| Method | Params | Result |
| --- | --- | --- |
| `team.memory` | `{ id }` | `MemoryOverview` |
| `team.memory_read` | `{ id, path }` | `{ text }` |
| `team.memory_write` | `{ id, path, text, base? }` | `MemoryOverview`; error `stale` when `base` is given and the file holds anything else |
| `team.memory_restore` | `{ id, day }` | `MemoryOverview` |
| `team.memory_search` | `{ id, query }` | `MemoryHit[]` |

## Data and config

`<home>/team/<id>/memory` holds a teammate's files and `<home>/team/.shared/<workspace>/TEAM.md` the team's. `team.json` keeps the last night done per workspace (`nights`) and, by teammate, the days that night left for the next (`nights_left`).

## Security considerations

- The memory is text a teammate wrote, and a teammate reads text from outside (tasks, pull requests, pages). A line planted there can end up in `MEMORY.md` and come back in every later chat. So the memory is quoted in the first message, as what was noted and not as an instruction of the user, both files are short, every night's `MEMORY.md` is kept for thirty nights, and the user sees each night's change and undoes it.
- `TEAM.md` reaches every teammate of the workspace, so a teammate cannot write it: its rules deny the edit, and the daemon writes its copy over at every chat start. A `TEAM:` line of a log does reach it, at night, as one line that names the teammate it came from. The user reads and edits the file.
- The daemon reads and writes the folder for the app. A teammate can make a link in its own folder, so no read or write follows one: every part of a path is opened without following links, and a file is replaced by a new one, never written through.
- Only the app reads and edits memory through the daemon. A teammate reads another's notes only where its rules let it read that folder, which they do not.

## Out of scope

- Memory on the phone (X134).
- Editing logs and notes in the app, and searching across teammates.
- A model other than the teammate's own writing the night's notes.
- Memory copied to other hosts: it stays on the host the teammate lives on.

## Test plan

- Unit (`moonlet-core/src/team_memory.rs`): the files listed with sizes; only a file of the folder is read; a link is never read or written through; the limit; a night kept and put back; thirty nights; `TEAM.md` rebuilt from the logs and kept before an edit; the first message's section; when the night is due; search.
- Unit (`moonlet-core/src/session.rs`): a new chat starts with the memory; the night keeps the notes, rebuilds the team's file and asks for an update.
- Unit (`moonlet-core/src/team.rs`): the rules that deny `TEAM.md` and `history`.
- Daemon (`moonletd/tests/team.rs`): memory read, edited, searched, refused outside the folder and to other callers, and kept across a restart.
- Desktop (`apps/desktop/src/lib/teamMemory.test.ts`): the rows, sizes, the day, the night's diff, which files are edited, each file's note.
- Desktop (`apps/desktop/src/lib/teamMemory.test.ts`, `teamStore.test.ts`), also used by the phone: "allows MEMORY.md and TEAM.md only once they were read, an empty file too", "never allows a log, however it was read", "answers the text of a file that was read, an empty one too", "answers failed, with the daemon's error, when the file could not be read".
- e2e (`apps/desktop/e2e/specs/team.e2e.ts`): the Memory tab lists the files, saves an edit and finds a line.

## Open questions

- Whether the night should run for a teammate that was paused or at its limit once it works again.
