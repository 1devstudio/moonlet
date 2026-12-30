# X147 — Channels on the phone

- **Status:** draft
- **Priority / phase:** P1
- **PRD refs:** none
- **Related ADRs:** [0016](../adr/0016-channels-live-on-the-central-host.md), [0017](../adr/0017-a-teammate-has-a-chat-per-channel.md)
- **Design:** feature-channels-on-the-phone (workspace design), pages `index`, `index--create`, `teammate`, `channel`, `state-sheet`, `task`, `runaway`, `inbox`, `inbox--empty`, `close`, `empty`, `empty--new-channel`, `small`, `small--large-type`. Drawn on the Mac only, to be drawn for the phone first: the @ menu and wake line, the members sheet, the linked sessions sheet, inline approvals, the archived view and list, renaming and editing the goal, attachments, the daily-limit post. Budget pages (`runaway--budget`) and the budget field are dropped. The pages drawn since are the session design feature-channels-on-the-phone: `index` (an approval, sessions running), `index--menu`, `index--mention`, `index--teammates`, `index--sessions`, `index--rename`, `index--rename-taken`, `index--files`, `index--attached`, `index--archived`. `index--attach-menu` is iOS's own menu.

## Summary

The phone shows the channels of X145 with the same abilities as the Mac (X146), laid out as iOS list and push: a Channels section in Sessions, a channel screen with its feed and composer, sheets for the pinned state, the channel's teammates, its sessions, creating and closing, a task screen with **Approve** / **Reject**, and channel cards and the digest in the Inbox.

## User journey

1. Away from the desk, the user opens the Inbox: the digest card, then "5 need you · 3 channels, 2 sessions". Bob asks in #board-search whether search should include archived tasks; the user taps **Active tasks only**.
2. A Blocker card: Bob is waiting to run `pnpm db:migrate --env staging`. **Approve** (Face ID).
3. In Sessions, under Team and the projects, **Channels** shows #board-search with 3 unread. The user opens it: the summary row "Goal · 3 decisions · 2 open · 4/7 tasks", filter chips, the feed.
4. The runaway alert: "Bob and Noa traded 12 replies without you. Paused." The user taps **Stop**, then writes "@Bob revert the dedupe and re-test with @Noa"; under the composer, "Wakes Bob, Noa".
5. The user taps the stacked marks, removes Dieter, and adds Marvin.
6. Later the user closes the channel from its menu: the summary preview, **Save and archive**.

## Behaviour and acceptance criteria

**Sessions tab**

- [ ] A Channels section follows Team and the project sections, with **+**. Rows are 44 pt: state glyph, `#slug`, its projects in faint text, the state word (Active, Done) or the ask icon for Waiting on you, the unread count, the needs-you dot. VoiceOver reads the row as "<slug>, <projects>, <state>, <n> unread". (`lib/channelView.test.ts` › row and label)
- [ ] It shows under the All chip with nothing searched, as Team does; under All workspaces each row carries its workspace's mark. (`channels show as Team does`)
- [ ] With no channel: "No channels yet. Start one for a feature to keep its talk, tasks and decisions together." and **New channel**.
- [ ] An archived channel stays dimmed for 7 days, then moves under "Archived (n)", which opens the full list.
- [ ] A session that belongs to a channel shows `#` on its row.
- [ ] A daemon from before X145 refuses `channel.list`: the phone shows no Channels section for that host. (`an old daemon hides the section`)

**The channel screen**

- [ ] The nav bar: Back, `#slug`, its projects, the task chip ("Task SAN-3 · In progress", when linked), the stacked marks (opening the teammates sheet), and a menu with Sessions, Rename, Close channel. (`lib/channelView.test.ts` › header)
- [ ] The summary row "Goal · <n> decisions · <n> for you · <done>/<all> tasks" opens the pinned sheet; "for you" counts the open Asks and Blockers put to the user and is left out at none and once the channel is closed. With nothing yet: "Goal · no decisions · no tasks yet". (`summary row text`)
- [ ] Filter chips All, Decisions, Asks, Blockers: 32 px, with a 44 pt hit area.
- [ ] The feed, as on the Mac: typed posts with label, icon and text (never colour alone), VoiceOver "<Type> by <name>: <text>"; side talk folded into "<n> messages between <A> and <B>", opening read only; attachments open on tap in a sheet with **Share…** (images and text show there; an image up to 2 MB shows in the feed); system posts (sessions running with **Show sessions**, runaway pause with **Stop** / **Let them continue**, daily limit with **Raise today's limit**, created, closed, left). (`side talk folds`, `voiceover labels`) It opens at its end, stays where the user reads as posts come, and **Show earlier posts** reads the 100 before. (`lib/channelData.test.ts`)
- [ ] Actions in the feed: an Ask's options and **Answer**; a Blocker's options; a session permission's **Approve** / **Reject** and a proposed Decision's **Approve** / **Reject**, behind Face ID when "Require Face ID to allow" is on. Each target is 44 pt. (`lib/cards.test.ts` › face id for channel approvals)
- [ ] The composer: `@` opens the channel's teammates with each one's state; "Wakes <names>" or "Wakes nobody" under it; the hint "Without an @mention, a message goes to whom you last talked with."; attach from Photos or Files, by iOS's own menu (25 MB each, 10 a post); drafts kept per channel. (`lib/channelWakes.test.ts`)
- [ ] The Agents strip shows who works, "Bob and Noa paused", or "Bob is at the daily limit".
- [ ] A new channel with no posts: "No messages yet", the goal, and "Write the first message, or @mention a teammate to start them."
- [ ] An archived channel: read-only, "Archived <date> · Summary in <paths>", **Open summary** (the Wiki screen) and **Reopen**; no composer.

**Sheets and screens**

- [ ] Pinned sheet: Goal (edit), the task chip with **Open on board**, spend today; Decisions; Questions for you (the open Asks and Blockers put to the user, none once the channel is closed) with **Answer**; Tasks with key, owner, board state, opening the task screen.
- [ ] Teammates sheet: the workspace's teammates, the channel's checked; uncheck removes, check adds; one that may work in none of the projects says "Can't work in <projects>" and can be added all the same; **Hire a teammate…** opens Hire. (`lib/channelView.test.ts` › who can be invited)
- [ ] Sessions sheet: by project, each with teammate, agent and model, task key and an open arrow; opening one pushes the session, Back returns to the channel.
- [ ] Task screen: key, "#<slug> · <project> board", title, board state and work state, owner, depends on and blocks, "Blocked: awaiting your approval" with the command and **Approve** / **Reject**, description, **Open on board**.
- [ ] New channel sheet: Name ("Teammates see it as #<slug>"), Projects (optional), Goal, Teammates, "Link a board task (optional)"; **Create** opens the channel. (`lib/channelView.test.ts` › create validation)
- [ ] Close sheet: "Saved to the project's wiki:" ("the team's" without a project) with each path, the summary preview with **Edit** and **Rewrite with <teammate>**, **Save and archive** / **Cancel**.

**Inbox**

- [ ] The digest card first ("Today's digest · 8:00", a line per channel, "Spend · $<n> across <n> channels yesterday"). (`lib/inbox.test.ts` › digest first)
- [ ] "Needs you" is one list sorted by age: channel Asks, Blockers and proposed Decisions mixed with the sessions' cards. A channel card leads with its type and `#slug` (tappable), the author, the text and its inline actions. A session permission of a channel's session shows once, as the channel's Blocker. The header reads "<n> need you · <n> channels, <n> sessions"; the badge counts them. Empty: "Nothing needs you." (`lib/inbox.test.ts` › channel cards, dedupe, header)

**The teammate chat**

- [ ] "<name> created #<slug> for you" with its projects, teammates and **Open**.

**What a phone may call**

- [ ] A phone may call `channel.list`, `channel.read`, `channel.pinned`, `channel.create`, `channel.update`, `channel.post`, `channel.answer`, `channel.decide`, `channel.mark_read`, `channel.attachment`, `channel.upload_begin`, `channel.upload_part`, `channel.upload_finish`, `channel.stop`, `channel.resume`, `channel.summary`, `channel.close`, `channel.reopen`, `channel.digest`. A phone's `channel.update` carries only `name`, `goal` and `teammates`; the daemon drops any other field. It hears `channel.changed` and `channel.post`; a paired Mac does not. (`mobile.rs` › `a_phone_reaches_only_what_the_phone_app_sends`, `a_phone_takes_part_in_channels_but_does_not_move_them`)

**The demo**

- [ ] The phone's demo (X123) has #board-search (posts of every type, side talk, a linked task, sessions, an open Ask, a proposed Decision, a session Blocker) and #wiki-sync created by Bob with no posts, and a digest. (`demoMac.test.ts`)

## UI

As the design's pages, without budgets. The large-type page is checked by hand at 375x667 and at 1.6 times the text size, as X142 was; the app has no Dynamic Type yet.

## Protocol and RPCs

None beyond X145. `PHONE_METHODS` gains the methods above.

## Data and config

Composer drafts per channel on the phone, as chat drafts.

## Security considerations

- The phone's methods are the ones its screens use; a phone's `channel.update` cannot change a channel's projects.
- Approvals from the phone go through Face ID when the setting is on.
- Post text and file names render as text or Markdown.

## Out of scope

- Push notifications.
- Real Dynamic Type.
- The Changes tab.
- Budgets.

## Test plan

- Vitest beside `apps/mobile/src/lib/`: `channelView`, `channelData` (event merge), `channelWakes`, `inbox` (channel cards, dedupe, digest), `cards` (Face ID).
- Rust: the phone allowlist test.
- Manual: the demo at 390x844 and 375x667, and at 1.6 times the text size.

## Open questions

- None at the time of writing.
