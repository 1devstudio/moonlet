# X81 — Transcripts and job output stay bounded

- **Status:** implemented
- **Priority / phase:** P1 · phase 3
- **PRD refs:** performance targets in `docs/plan.md` (memory under 600 MB with 10 panes); X6 structured chats, X62 jobs
- **Related ADRs:** none

## Summary

The app's web content process grew to 1.5–1.9 GB in a day. Most of it was
chat transcripts and job output: the app loaded every chat's whole transcript
on every connect and kept each one until its tab closed, rendered every block
of a shown chat, found each Interrupted divider by searching the transcript
again, and kept and re-read every byte a job printed each time more came.
This spec keeps in memory only the transcripts of chats shown lately, renders
the end of a long transcript, and keeps the end of a job's output.

## User journey

1. The user keeps many sessions with long chats open and leaves the app
   running for days.
2. They switch between a few chats. Each shows its conversation as before;
   one not shown for a while shows "Loading conversation…" for a moment, then
   its conversation.
3. A chat with a long history opens at its end. "Show earlier" above the first
   block shows more of it.
4. A job prints a lot of output. Its view shows the end of it, numbered as
   before, under "Earlier output trimmed".

## Behaviour and acceptance criteria

- [x] The app loads a chat's transcript when the chat is shown (a visible
      chat tab, the Plan panel's chat while the Plan tab is open, a new
      chat's context chips, a design system's syncing agent), not every
      chat's when it connects (`loads a chat's transcript when the chat is
      shown`, `shows the transcript again when its session opens again`). On
      reconnect it reloads the transcripts of the chats already in memory,
      and of a chat shown while its host was down, and the others' summaries
      only (`reloads on connect only the chats already in memory`, `loads on
      reconnect a chat shown while its host was down`).
- [x] A chat on screen keeps its transcript, however many are on screen at
      once, and so does one that falls out of the last 8 shown while its
      transcript loads (`never drops the items of a chat on screen, however
      many are on screen`, `keeps the items of a chat on screen that falls
      out of the last 8 shown while it loads`). A chat two views show keeps
      it until both let it go (`keeps a chat two views show until both let it
      go`).
- [x] Off screen, the transcripts of the last 8 chats shown stay in memory,
      on the desktop and the phone. A chat that falls out of them drops its
      transcript, and loads it again from the daemon (`chat.state`) when it
      is shown again
      (`keeps the items of the last 8 chats shown and drops the others'`,
      `loads a dropped chat's items again when it is shown again`).
- [x] A new chat's context chips keep the chats they read while the new
      chat is shown, however many there are, and do not count among the last
      8 shown: off screen, those chats drop their transcripts (`keeps the
      chats a new chat's chips read while it is shown, however many there
      are`).
- [x] A chat without its transcript in memory keeps its status, asks and
      subagents, kept current by `chat.state` events, so the Agents and Plan
      panels show them without loading the transcript; its streamed items are
      not kept (`keeps a dropped chat's status and asks current, without its
      items`). The Agents panel reads them for every chat of a host with one
      `chat.summaries`, never their transcripts, and a chat read so keeps
      nothing more (`keeps only the status and asks of a chat loaded but not
      shown`). A `chat.state` event that comes while that read is in flight
      is kept, even for a chat not read yet, so the chat shows in the Agents
      panel with its latest status (`keeps the status of a chat whose state
      comes while its first summary is read`). With the Plan tab closed, its dot reads a waiting plan from the
      chat's asks (`knows a plan waits from its chat's asks while the Plan tab
      is closed and the chat's items are not in memory (X81)`).
- [x] A chat renders its last 200 blocks. "Show earlier" shows 200 more each
      time it is clicked, keeping the view where it was and taking note
      from the real position that the reader left the end (`tells whether
      the reader is at the end from the real position when Show earlier is
      pressed`; `shows the last 200 blocks and counts the earlier ones`, `keeps the
      reader as far from the bottom after Show earlier, and at the end after
      a filter or Find changed`). A plan that waits for approval shows its
      card under the blocks when its row is among the earlier ones
      (`shows a waiting plan's card under the blocks when its row is among
      the earlier ones`).
- [x] While the reader is scrolled up in a chat or a job's output, the first
      block or line rendered stays put as new ones come: what renders grows
      by what came. At the end, the view follows the end (`keeps the first
      row rendered in place while the reader is scrolled up and rows arrive`,
      `follows the end while the reader is there, and as it was when the last
      row only grew or the rows changed`).
- [x] "Show in chat" from a design comment, the one jump to a chat item,
      shows earlier blocks, 200 at a time, until the comment's message is
      among them, then scrolls to its card
      (`shows earlier blocks, 200 at a time, until the item a jump goes to is
      among them`, `knows the message that carries a pin's card, by its
      design's folder (X81)`, `knows whether a chat in memory has the item a
      jump goes to, rendered or not`). It waits up to 5 s for a card its chat has but
      does not render yet before saying the message is not in the chat
      (`waits for a card its chat has but does not render yet, among the
      earlier blocks (X81)`).
- [x] Each Interrupted divider is found in one pass over the transcript, not
      by searching it once per divider. The dividers are the same as before
      (`marks each Interrupted that stopped a command, across the whole
      transcript`).
- [x] A streamed item replaces its earlier version by id as before, found
      from the end of the transcript, where it streams. Events held during a
      load are merged with one copy of the transcript
      (`applies events held during a load in order, the latest version of an
      item winning`).
- [x] A chat too long for one answer (16 MiB) opens with its newest messages
      that fit and every request that waits for the user, under "N earlier
      messages are not shown: this chat is too long to load whole.", while the
      chat on disk stays whole, and the phone says why a chat could not be
      loaded instead of loading for ever (`a_chat_that_fits_is_answered_whole_and_unchanged`,
      `a_chat_too_long_keeps_its_newest_items_in_order_and_says_how_many_it_leaves_out`,
      `a_newest_item_too_large_alone_leaves_no_items_and_counts_them_all`,
      `a_chat_too_long_for_one_frame_opens_with_its_newest_messages_and_its_request_can_be_answered`,
      `with_the_owner_away_a_copys_chat_too_long_for_one_frame_opens_with_its_newest_messages`,
      `says how many earlier messages a chat too long leaves out, once every block it has is shown (X81)`,
      `is a new chat only when nothing was said in it, not when all of it is left out (X81)`,
      `keeps how many messages a chat too long leaves out through its events, until it loads again`,
      `says why a conversation could not be loaded, until a later load works (X81)`,
      `does not show a failure that came once the conversation was loaded, or of an earlier try (X81)`).
- [x] A new model, effort or mode (`chat.settings`) on a chat too long for one
      answer is made, and answers with its newest messages that fit and
      `left_out`, as `chat.state` does; the chat on disk stays whole
      (`a_new_effort_on_a_chat_too_long_for_one_frame_is_answered_with_its_newest_messages`).
- [x] A folder added to such a chat (`chat.add_dir`) is added, and answers the
      same way (`a_folder_added_to_a_chat_too_long_for_one_frame_is_answered_with_its_newest_messages`).
- [x] An archived session whose chats are too long for one answer (16 MiB)
      shows each transcript with its newest messages that fit, under "N earlier
      messages are not shown: this chat is too long to load whole."; the
      chats share one answer, so a small chat is whole while a big one is cut,
      and the chats kept on disk stay whole (`an_archived_chat_too_long_for_one_frame_is_answered_with_its_newest_messages`,
      `an_archived_sessions_chats_share_one_frame_and_a_small_chat_is_answered_whole`,
      `an_archived_chat_that_fits_is_answered_whole_and_unchanged`,
      `an_archived_chat_too_long_keeps_its_newest_items_in_order_and_says_how_many_it_leaves_out`,
      `an_archived_chats_id_title_and_agent_are_never_cut`,
      `a_session_history_that_fits_is_answered_whole_and_unchanged`,
      `a_session_historys_chats_share_one_budget_and_a_small_chat_is_never_cut_for_a_big_one`,
      `a_session_historys_whole_answer_stays_under_the_limit`;
      `archivedSession.test.ts` "says nothing for a transcript whole, and how many earlier messages it leaves out otherwise").
- [x] A job's view keeps at most the last 1 MiB of its output (counted in
      characters, a newline included), dropping whole lines from the start,
      and says "Earlier output trimmed" above what it keeps. Lines keep the
      numbers they had (`keeps the end of a long output, numbered as it was,
      and says earlier output was trimmed`, `keeps at most 1 MiB of a job's
      output, however much it printed`). Stored output is read page by page
      into what is kept, never held whole. The line not ended yet is kept as
      it shows, without colour codes, and counted as the ended ones are; past
      1 MiB its start is dropped, never inside a colour code or a character
      of two UTF-16 units (`counts the line not ended yet by the text it
      shows, as it counts ended lines`, `never cuts the line not ended yet
      inside a colour code`, `never cuts the line not ended yet inside a
      character of two UTF-16 units`).
- [x] A job's views say how many lines it printed, the trimmed ones too
      (`counts every line the job printed, the trimmed ones too`). The job
      tab's stderr badge counts every stderr line it printed, counted as
      chunks are read, the trimmed ones too (`counts every stderr line the
      job printed, the trimmed ones too`).
- [x] A job's view, the Jobs panel's job detail and the phone's render the
      last 2000 lines of what they keep (after the stream filter and Find),
      and "Show earlier (N more lines)" adds 2000 more each time, keeping
      the view where it was; "Earlier output trimmed" shows once every kept
      line is rendered (`renders the last 2000 lines of what it keeps, and
      2000 more for each Show earlier`, `says how many lines it adds in a
      job's view, and nothing more in a chat`). A new filter or Find shows
      the end of the lines it leaves. Follow keeps the end in view once the
      output is trimmed too (`marks the end of a job's output anew for each
      chunk, once it is trimmed too`).
- [x] A job's output is read chunk by chunk as it arrives: only the new
      chunks are parsed, a long line not ended yet is not read again, and a
      line or colour code cut between chunks reads as before (`reads output
      chunk by chunk as it comes, joining a line and a colour code cut
      between chunks`, `reads 50,000 progress updates to one line in well
      under a second`).

## UI

- Chat: a "Show earlier" button above the first block shown, only when
  earlier blocks are hidden. Notes placed before the first block show only
  once every block is shown.
- Job tab and the Jobs panel's job detail: "Show earlier (N more lines)"
  above the lines rendered while some kept ones are not; then a faint
  "Earlier output trimmed" line when some output was dropped. **Copy
  output** copies what is kept.

## Protocol and RPCs

None new. `chat.state` is read for a chat shown, `chat.summaries` (X40)
for the status and asks of chats not shown, and `job.output` as before.

## Data and config

None persisted.

## Security considerations

None: no new inputs.

## Out of scope

- Terminals of sessions not shown keep a live xterm (X78's out of scope).

## Test plan

- Vitest, `chatMemory.test.ts`: `keeps the items of the last 8 chats shown and
  drops the others'`, `loads a dropped chat's items again when it is shown
  again`, `keeps a dropped chat's status and asks current, without its
  items`, `keeps only the status and asks of a chat loaded but not shown`,
  `keeps the status of a chat whose state comes while its first summary is
  read`, `reloads on connect only the chats already in memory`, `loads on reconnect
  a chat shown while its host was down`, `never drops the items of a chat on
  screen, however many are on screen`, `keeps the chats a new chat's chips
  read while it is shown, however many there are`, `keeps the items of a
  chat on screen that falls out of the last 8 shown while it loads`, `knows
  whether a chat in memory has the item a jump goes to, rendered or not` and
  `keeps a chat two views show until both let it go`.
- Vitest, `chat.test.ts`: `shows the last 200 blocks and counts the earlier
  ones`, `applies events held during a load in order, the latest version
  of an item winning` and `shows earlier blocks, 200 at a time, until the
  item a jump goes to is among them`.
- Vitest, `showEarlier.test.ts`: `says how many lines it adds in a job's
  view, and nothing more in a chat`, `keeps the first row rendered in place
  while the reader is scrolled up and rows arrive`, `keeps the reader as far
  from the bottom after Show earlier, and at the end after a filter or Find
  changed` and `follows the end while the reader is there, and as it was
  when the last row only grew or the rows changed`.
- Vitest, `plan.test.ts`: `knows a plan waits from its chat's asks while the
  Plan tab is closed and the chat's items are not in memory (X81)` and
  `shows a waiting plan's card under the blocks when its row is among the
  earlier ones`.
- Vitest, `designComments.test.ts`: `waits for a card its chat has but does
  not render yet, among the earlier blocks (X81)` and `knows the message
  that carries a pin's card, by its design's folder (X81)`.
- Vitest, `queued.test.ts`: `marks each Interrupted that stopped a command,
  across the whole transcript`.
- Vitest, `jobs.test.ts`: `keeps the end of a long output, numbered as it
  was, and says earlier output was trimmed`, `reads output chunk by chunk
  as it comes, joining a line and a colour code cut between chunks`,
  `renders the last 2000 lines of what it keeps, and 2000 more for each Show
  earlier`, `counts the line not ended yet by the text it shows, as it
  counts ended lines`, `never cuts the line not ended yet inside a colour
  code`, `never cuts the line not ended yet inside a character of two UTF-16
  units`, `reads 50,000 progress updates to one line in well under a
  second`, `marks the end of a job's output anew for each chunk, once it is
  trimmed too`, `counts every line the job printed, the trimmed ones
  too` and `counts every stderr line the job printed, the trimmed ones
  too`.
- Vitest, `jobsStore.test.ts`: `keeps at most 1 MiB of a job's output,
  however much it printed`.
- e2e, `chat-transcript.e2e.ts`: `loads a chat's transcript when the chat is
  shown` and `shows the transcript again when its session opens again`.
- Vitest: existing `chat.test.ts`, `jobs.test.ts`, `jobsStore.test.ts`,
  `plan.test.ts` and `subagents.test.ts` stay green.
- Seen in the e2e app (`e2e/snap.ts`): a chat of 251 blocks opens at
  message 51 under "Show earlier", and after it the view stays at message 51
  with the earlier ones above; a job that printed 1,500 lines of about
  1,000 characters keeps 1,042 of them, from line 460, under "Earlier output
  trimmed"; one that printed 3,001 short lines shows lines 1002–3001 under
  "Show earlier (1,001 more lines)" in its tab and in the Jobs panel.
- Manual: `footprint` of the app's web content process with the user's
  sessions loaded, before and after a day of use.

## Open questions

- None.
