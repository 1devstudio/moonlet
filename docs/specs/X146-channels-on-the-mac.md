# X146 — Channels on the Mac

- **Status:** draft
- **Priority / phase:** P1
- **PRD refs:** none
- **Related ADRs:** [0016](../adr/0016-channels-live-on-the-central-host.md), [0017](../adr/0017-a-teammate-has-a-chat-per-channel.md)
- **Design:** feature-channels (workspace design), pages `index`, `channel`, `channel--decisions`, `channel--mention`, `channel--invite`, `channel--notes-open`, `channel--sessions`, `list--create`, `list--create--projects`, `list--create--teammates`, `empty`, `empty--new-channel`, `task`, `inbox`, `inbox--empty`, `close`, `archived`, `team-ask`, `runaway-stop`. Not drawn yet, to be drawn first: renaming and editing the goal, attachments, the archived list, the daily-limit post. Budget pages (`budget-limit`) are dropped.

## Summary

The Mac app shows the channels of X145: a Channels section in the sidebar, a channel's feed with a composer that says whom a message wakes, a right panel with the channel's pinned state, sessions, agents and changes, the dialogs to create, invite and close, and channel items in the Inbox.

## User journey

1. In the sidebar, under Team, **Channels** lists #board-search (jaunt · 3 unread) and #wiki-sync (jaunt · reblnc, needs-you dot). The user clicks **+**.
2. The New channel dialog reads like New session: projects jaunt, "Link a task" SAN-3, name "board search", goal as the prompt, Invite Marvin, Bob, Noa. **Create channel**.
3. In the composer the user types `@`: a menu lists the channel's teammates and what each is doing. Under the composer, "Wakes Bob, Noa". **Send**.
4. The right panel's **Sessions** tab shows Bob's session for SAN-14 under jaunt; in the sidebar that session's row carries `#`.
5. Noa's Blocker shows **Wake staging** / **Skip e2e today**; the user clicks one.
6. **Close channel** opens the close dialog with the summary preview; **Save and archive**. The channel shows the archived bar and moves to the archived rows.

## Behaviour and acceptance criteria

**Sidebar**

- [ ] A Channels section sits between Team and Work, with **+**. Each row: its state glyph, `#slug`, its projects ("jaunt · reblnc"), the needs-you dot and the unread count; the selected row is marked. With no channel: "No channels yet." and **New channel**. (`lib/channels.test.ts` › row text and state)
- [ ] An archived channel stays dimmed for 7 days, then moves under "Archived (n)" at the end of the section, which opens the full list. (`archived rows move after 7 days`)
- [ ] A session that belongs to a channel shows `#` on its row under its project, titled "in #<slug>". (`a channel's session row is marked`)

**The channel pane**

- [ ] The header: `#slug`, its projects, the task chip ("SAN-3 · In progress", when linked), the stacked marks of the channel's teammates, **Invite**, what it spent today ("$3.40 today"), the button that hides or shows the right panel, and a ⋯ menu with **Rename** and **Close channel** (**Reopen** when archived). With the panel hidden, a bar under it sums up the goal, decisions, the questions put to the user ("2 questions for you", left out at none) and tasks. (`channels.e2e.ts`, `lib/channelPinned.test.ts`)
- [ ] The feed: day dividers; each typed post with its author, type label and icon (never colour alone), time, text as Markdown, attachments, and its actions (an Ask's options and **Answer…**; a Blocker's options; a session permission's **Approve** / **Reject**; a proposed Decision's **Approve** / **Reject**). An Ask or a Blocker put to a teammate says to whom ("to Noa") and is grey, as is one of the user's own: amber and red mean the user. (`whom an Ask or a Blocker is put to`) Answered items show the answer ("Answered: Keep history in git", "Approved by you · 11:02"). (`lib/channelFeed.test.ts`) It opens at its end, stays where the user reads as posts come, and **Show earlier posts** reads the 100 before. (`lib/channelCompose.test.ts`, `lib/channelStore.test.ts`)
- [ ] A channel nobody has written in yet shows its goal, its teammates and that no one is woken. (`a channel nobody has written in yet`)
- [ ] A permission request shows the whole command, in the channel and in the Inbox. (`lib/askText.test.ts`)
- [ ] A run of side talk folds into "<n> messages between <A> and <B>" with their marks and time span; it opens in place, read only. (`side talk folds into one line`)
- [ ] Filter chips All, Decisions, Asks, Blockers; with "Side talk is folded" beside them; they stay in view as the feed scrolls. (`filters`)
- [ ] System posts: "N sessions running for this channel" with live rows and **Show in panel**; the runaway pause with **Stop**, **Let them continue** and **Change limit**, which opens the Agents tab; "<name> is at its daily limit" with **Raise today's limit**; created, closed, reopened, left.
- [ ] The composer: `@` opens the menu of the channel's teammates with each one's state ("working on 2 sessions", "resting"); a task key is accepted after a name. Under it, "Wakes <names>" lists whom the message wakes, worked out as X145 does, or "Wakes nobody" with the hint "Without an @mention, a message goes to whom you last talked with." Attach adds files (25 MB each, 10 a post). (`lib/channelWakes.test.ts`, `mentions`) What is typed stays with the channel until it is sent, and a message that could not be sent comes back. (`channels.e2e.ts` › keeps a message that is not sent while the Inbox is looked at, `lib/channelCompose.test.ts`)
- [ ] The Agents strip above the composer shows which of the channel's teammates work, need the user, are paused or at the limit. A teammate answering a message in the channel works, as one with a session of the channel at work does, though its own chat rests; one the thread shows at work (X150) is not named again; the Agents tab and the `@` menu say the same. (`lib/channelPanel.test.ts`, `lib/channelMention.test.ts`)
- [ ] The feed, its filters and the composer fill the pane's width, with a session chat's sides (X94): 28 px for the feed, 16 px for the composer. (by screenshot)

A teammate's live reply and the work under its posts, its session in the panel and the choice for a message to one at work are X150's.

**The right panel**

- [ ] Above it **Open on board** (when a task is linked) and **Close channel**. Tabs **Channel**, **Sessions** (with a count), **Agents**, **Changes**. (`channels.e2e.ts`)
- [ ] Channel: Goal (editable), Decisions (recorded), Questions for you (the open Asks and Blockers put to the user, none once the channel is closed, with who asked and **Answer**; what teammates ask each other stays in the feed), Tasks ("4 of 7 done", each with key, owner, work state and board state; the finished ones fold under "<n> done"). (`pinned groups`, `lib/channelTasks.test.ts`)
- [ ] Agents: under the teammates, "Replies without you" sets how many posts pause the channel (X145): 6, 12, 30 or No limit; one that is none of these is listed too. Not shown once archived, nor for a host whose moonlet cannot set it. (`lib/channels.test.ts` › offers the usual limits and none, with the channel's own picked, offers nothing on a host whose moonlet cannot set it, or once archived; `lib/channelStore.test.ts` › keeps the last of two quick picks, though the host is slower with the first; `channels.e2e.ts` › sets how many replies pause the channel)
- [ ] Sessions: "<n> sessions in <n> projects · <n> teammates", by project, each with teammate, agent and model, task key, diff stat or "needs you", and an open arrow; opening one leaves the channel, Back returns.
- [ ] A task opens its detail: board state and work state, owner, depends on and blocks, "Blocked: awaiting your approval" with **Approve** / **Reject**, description, **Open on board**.

**Create, invite, rename, close**

- [ ] New channel is built on the new-session Composer: the projects multiselect (optional) in the project button's place, **Link a task** (optional), the name where the branch row is, the goal as the prompt, **Invite teammates** (multiselect) and **Create channel**. A teammate that may work in none of the chosen projects says "Can't work in <projects>" and can be invited all the same. With no project chosen, every teammate of the workspace can be found and checked. The slug preview reads "Teammates see it as #<slug>". (`channels.e2e.ts` › creates a channel, creates one without a project; `lib/channels.test.ts` › Invite)
- [ ] `@` in New channel's goal lists the workspace's teammates, the invited ones marked "invited"; picking one writes `@<name>` and invites it. Naming a teammate in the goal wakes nobody. Esc closes the menu, not the dialog, and so does leaving the goal. (`lib/channelMention.test.ts` › the @ menu in New channel's goal; `channels.e2e.ts` › @ in New channel's goal names a teammate and invites it)
- [ ] **Invite** opens the same multiselect with the channel's teammates checked; unchecking removes one; **Hire a teammate…** opens Hire. ↵ picks nobody until a name is typed, and teammates checked one after the other all stay. The menu never passes the window's edge: without room for all of it the list scrolls, the search, **Hire a teammate…** and the note staying in view. (`lib/channelStore.test.ts`, `lib/menuNav.test.ts`, `lib/menuPlace.test.ts` › caps a menu taller than the room above its trigger)
- [ ] The channel's name and goal are edited from the header's ⋯ menu and the Channel tab.
- [ ] **Close channel**: the wiki path of each project (`team/<slug>.md` without one), the summary draft in an editor with **Edit** and **Preview**, who wrote it, **Rewrite with <teammate>**, **Save and archive** / **Cancel**. (`channels.e2e.ts` › closes a channel) It says which projects' wikis cannot keep the summary, and a draft that failed can be tried again, not saved. (`lib/channels.test.ts`)
- [ ] An archived channel: read-only feed, "Archived <date> · Summary in <paths>", **Open summary**, **Reopen**; no composer.

**Inbox and the teammate chat**

- [ ] The Inbox lists channel Asks and Blockers addressed to the user, proposed Decisions and session permissions of channels, each with its `#channel`, author and inline actions, and the digest at the top. A session permission of a channel's session shows once. (`lib/alerts.test.ts`)
- [ ] A teammate's one-to-one chat shows "<name> created #<slug> for you" with projects, teammates and goal, and **Open**.

## UI

As the design's pages, without budgets. Page-local pieces listed in the design's notes become design system cards as they are built.

## Protocol and RPCs

None beyond X145.

## Data and config

Sidebar fold state of the Channels section and the archived list, as other sections.

## Security considerations

Post text, names and file names render as text or Markdown, never HTML. An attachment opens only on the user's click, and only if it is a document, an image, audio, video or text: those open in the system's default app. Any other kind could run something a teammate chose, so it is saved, marked as downloaded, and shown in Finder. (`attachment.rs`: `only_kinds_that_run_nothing_open`, `a_name_never_leaves_its_folder_or_hides_its_kind`)

## Out of scope

- Budgets.
- Linking a session by hand.
- Editing or deleting posts.

## Test plan

- Vitest in `apps/desktop/src/lib/`: row state and text, feed grouping and side-talk folding, filters, mention parsing and the wake line, pinned groups, Inbox items and dedupe.
- e2e `apps/desktop/e2e/specs/channels.e2e.ts`: create a channel, post with an @mention and see the wake line and the row, answer an Ask, close and archive.
- Screenshots with `e2e/snap.ts` of the channel pane, the dialogs and the archived view.

## Open questions

- None at the time of writing.
