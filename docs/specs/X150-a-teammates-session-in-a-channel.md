# X150 — A teammate's session in a channel

- **Status:** draft
- **Priority / phase:** P1 · phase 4
- **PRD refs:** none
- **Related ADRs:** [0017](../adr/0017-a-teammate-has-a-chat-per-channel.md)
- **Design:** `~/.moonlet/design/.sessions/67766d44012b/designs/channel-agent-activity`

## Summary

A channel (X145, X146) says that a teammate works, and not what it does. The teammate already has a chat of its own per channel (ADR 0017); this lets the user follow it. A teammate at work shows as a reply in the thread, as a person answering would, with its running step; a click opens all it does in place, and once it has posted, the work folds under the post. The whole session opens in the channel's panel, and the transcript is kept once the channel closes. The user writes to the teammate in the channel, not in its session, so the other teammates see it; a message to one at work can wait, interrupt it, or be asked aside.

## User journey

1. The user asks @Watson for a page. Watson's reply appears in the thread: "Reading docs.livekit.io/agents", 1:42.
2. A click opens the reply in place: what Watson says and its tool calls, live. **Open full session** shows the whole session in the panel, with **Stop**.
3. The user types "@Watson does the model support Danish?". Watson is at work, so the composer offers **After this step**, **Interrupt** and **Ask aside**. Asked aside, the answer is posted in the channel and the work goes on.
4. Watson posts "The page is ready", and that takes the live reply's place. Under it, folded, "Worked 4m 08s · Show work" opens the work again.
5. After the channel is closed, the same link opens the kept transcript.

## Behaviour and acceptance criteria

**Following the work**

- [ ] Each teammate whose channel chat works has a reply at the thread's end, with its mark, name, role and the turn's time: its running tool call in words, else Thinking, Writing or Working. The strip over the composer does not name it again. (`index.html` m236; `lib/channelWork.test.ts` › says the step a teammate is at, `channel-session.e2e.ts` › shows a teammate at work as a reply that opens in place)
- [ ] A click on the step opens all it did since it was last written to, live, in at most 60% of the window's height; it follows the newest step until the user scrolls up. Another click folds it. Each run of tool calls is one "3 tool calls" row that opens, as in a session's chat, whatever the tool-calls setting. (`index--work-open.html` m246; `lib/channelWork.test.ts` › shows a reply's work from the message it answers to where it was posted, `channel-session.e2e.ts`)
- [ ] When the turn ends the live reply goes, and what the teammate posted stands in the thread with its work folded. (`finished.html`; `channel-session.e2e.ts` › interrupts a teammate at work, and folds the work under its post)
- [ ] **Open full session** shows the session in the channel's panel: whose it is, its state, time and model, **Stop** while it works, and the transcript as a session's chat draws it. It has no input; "Read only. <name> hears you in the channel." and **Message <name>**, which starts an @mention in the composer. (`index--session.html` m269, m276, m304; `channel-session.e2e.ts` › opens the full session read only)
- [ ] The chat's first message is folded as "Briefing", with the post that woke it shown as the user wrote it; later messages show as their posts, with their options and files, and the answers to its own. (`index--session.html` m276; `lib/channelWork.test.ts` › folds the first message, and shows the post that woke the teammate, keeps the answers, options and files a teammate was sent)
- [ ] An approval can be answered in the feed or in the session; the feed's card has **Open session**. (`index--needs-you.html` m280; the card by hand)
- [ ] The Agents tab has a row per teammate that opens its session in the channel, at rest too; one never woken says "Not woken in this channel yet." (`index--agents.html` m281, m297; `a_channels_row_names_its_teammates_chats_at_rest_too`, `lib/channelWork.test.ts` › lists each teammate's chat in the Agents tab, and in the thread while it works)

**From a post to its work**

- [ ] A teammate's post keeps the chat, the item it was written at and the turn's start. Under it, "Worked <time> · Show work" opens the work up to the post in place, and **Open full session** the session there. A post made before this, or whose transcript is gone, has no link. Posts in opened side talk have it too. (`finished--work-open.html` m243, `finished--session.html`; `a_post_leads_to_the_work_behind_it_also_once_the_channel_is_closed`, `lib/channelWork.test.ts` › links a post to the work behind it, live or kept, tells a post's chat from a later one with its id)

**A message to a teammate at work**

- [ ] The composer offers the choice only when the message wakes a teammate that works or waits in this channel. It starts at **After this step** for each message. A host whose daemon is older than this offers no choice. (`index--mention-working.html` m257; `lib/channelWork.test.ts` › offers to interrupt or ask aside only a teammate at work)
- [ ] **After this step** queues the message in its chat; **Interrupt** stops what runs and sends it. (`a_message_interrupts_a_teammate_at_work_only_when_the_user_says_so`, `channel-session.e2e.ts` › interrupts a teammate at work, and folds the work under its post)
- [ ] **Ask aside** (also ⌥↵) asks a fork without tools (X49) and posts its answer as the teammate's, marked "Aside · its work went on"; the chat is left as it was and the cost counts toward the teammate's day. (`index--aside.html` m237; `a_message_asked_aside_is_answered_in_the_channel_while_the_work_goes_on`, `channel-session.e2e.ts` › answers a message asked aside in the channel, while the work goes on)
- [ ] An aside that fails says so in the channel, and the message is delivered as an ordinary one. Asked of a teammate at rest, it is an ordinary message. One the user paused, or whose channel they stopped, while the aside ran is not woken by it. What an aside cost counts though its teammate left meanwhile. (`a_message_asked_aside_of_a_teammate_at_rest_wakes_it`, `a_failed_aside_wakes_no_teammate_paused_or_stopped_meanwhile`, `an_asides_cost_counts_though_its_teammate_left_the_channel`)
- [ ] A message with files cannot be asked aside. (`a_file_cannot_be_asked_aside`, `lib/channelWork.test.ts` › offers to interrupt or ask aside only a teammate at work)

**Kept sessions**

- [ ] A channel chat that ends, with its channel or its teammate's place in it, keeps its transcript; the app reads it with `channel.history`. (`a_teammates_chat_in_a_channel_is_opened_and_kept`, `channel-session.e2e.ts` › keeps the session once the channel is closed)

Not chosen: a row "Watson · <step> · Open session" at the feed's end, which read as an indicator and sent the user to the panel to see the work.

## Protocol and RPCs

| Method | Callers | |
|---|---|---|
| `channel.post {…, delivery?}` | app, phone | `delivery`: `queue` (default), `now`, `aside` |
| `channel.history {id, teammate}` | app | the teammate's ended chats in the channel, oldest first, as `session.history` gives a session's |

`channel.list` rows gain `agent_chats: [{teammate, chat}]`, the live chats at rest too, and `kept_chats: [teammate]`. A post gains `aside` and `work: {chat, item, started_at?}`. All are left out when empty, so an older app or daemon reads the rest.

## Data and config

An ended channel chat is archived beside the sessions' chats (X86) under a name that starts with `channel_`.

## Security considerations

`channel.history` is the Mac app's only; a phone or an agent cannot call it. Only the user's posts carry `delivery`: a teammate cannot interrupt another.

## Out of scope

- The phone.
- Writing to a teammate in its channel session.
- Deleting kept transcripts.

## Test plan

As named above; screenshots of the feed, the panel and the composer's choice with `e2e/snap.ts`.

## Open questions

- None.
