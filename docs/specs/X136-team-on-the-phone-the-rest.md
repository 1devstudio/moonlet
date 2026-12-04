# X136 — Team on the phone: memory edits, projects, let go, take over

- **Status:** implemented
- **Priority / phase:** P1
- **PRD refs:** none
- **Related ADRs:** none
- **Design:** team-on-the-phone (session design), pages `memory`, `work`, `hire`

## Summary

X134 left four things about a teammate to the Mac. The phone now does them too: it edits and searches a teammate's memory, picks the projects a new teammate may work in, lets a teammate go, and takes a session over from the teammate that started it.

## User journey

1. On the phone the user opens Mira's **Memory**, types "tuesdays" in the search field and taps the line found. `MEMORY.md` opens; the user taps **Edit**, fixes the line and taps **Save**.
2. In **Work** the user taps **Take over** beside "Upgrade to React 19": Mira no longer follows it.
3. The user hires a designer and, under **Projects**, picks storefront: the designer works in storefront only.
4. At the end of **Routines** the user taps **Let Quinn go…** and confirms.

## Behaviour and acceptance criteria

Memory

- [ ] The Memory tab starts with a search field. With text in it the tab lists the lines found in the teammate's memory instead of the files, each with its file and line number, or "Nothing found."; a tap opens the file.
- [ ] `MEMORY.md` and `TEAM.md` open with **Edit**. Editing shows the text in a field with "<n> / 2500 characters", and **Save**, off while nothing changed or the text is over the limit. A saved edit shows at once in the sheet and in the file's size. Logs and notes are read only, as on the Mac (X133).

Work

- [ ] Each session in the Work tab has **Take over**: the session is the user's from then on and leaves the list (X131).

Hiring

- [ ] The Hire sheet lists the workspace's projects under **Projects**, after "Every project", which is picked at first. Picking projects narrows the teammate to them; picking the last one off, or "Every project", goes back to every project. The line under them says which: "<name> may work in every project of the workspace, new ones too." or "<name> may work in storefront and api only."

Letting go

- [ ] The Routines tab ends with **Let <name> go…**. It asks first, saying that the chat ends, the routines stop and the sessions and notes are kept; confirming lets the teammate go and returns to Sessions.

What a phone may call

- [ ] A phone may also call `team.memory_write`, `team.memory_search`, `team.let_go` and `team.take_over`. Writing outside the two files is refused as it is for the Mac's app.
- [ ] A phone's `team.update` still carries no projects: the projects of a teammate already hired are changed on the Mac.
- [ ] A daemon from before this refuses the four: the phone shows the refusal in place.

The demo

- [ ] The demo (X123) saves an edit of a memory file, finds lines, takes a session over and lets a teammate go.

## UI

The design's pages, with these additions not drawn there: the search field, **Edit** and **Save** in a file's sheet, **Take over** on a session's row, the **Projects** picks, and **Let <name> go…**.

## Protocol and RPCs

No new method. `PHONE_METHODS` gains the four above.

## Data and config

None.

## Security considerations

- X134 kept a phone from writing memory, so that text typed on a phone would not become a teammate's standing notes. A paired phone already messages a teammate's chat, which is the stronger reach: the chat acts on a message at once, while a note is read at the start of a chat. So writing notes widens nothing. The write stays confined to `MEMORY.md` and `TEAM.md` of that teammate, within the size limit, by the same code as the Mac's.
- Letting go and taking over only take away: a teammate's chat ends, or a session stops counting as a teammate's. Neither gives an agent anything.
- A phone still cannot set a teammate's chat mode, its sessions' mode, its write folders or its connectors, nor change the projects, name, role or instructions of a hired teammate (X134).
- What a search finds is text a teammate wrote: the phone renders it as text.

## Out of scope

- Changing the projects of a hired teammate, its name, role, instructions, modes, write folders and connectors from the phone.
- The activity log (X135) on the phone.
- Restoring a night other than the last.

## Test plan

- Daemon (`moonletd/tests/mobile.rs`): `a_phone_runs_the_team_but_does_not_widen_a_teammates_chat` (the memory saved and found from a phone, a path outside refused, let go), and the four methods in `a_phone_reaches_only_what_the_phone_app_sends`.
- Phone (`apps/mobile/src/lib/teamView.test.ts`): "the Hire sheet's projects (X136)".
- Phone (`apps/mobile/src/lib/demoMac.test.ts`): "saves an edit of Mira's memory and finds a line in it", "takes a session over from Mira, and lets Quinn go".
- The pages were looked at in the demo in a browser; the phone app has no automated UI tests (X40).

## Open questions

None.
