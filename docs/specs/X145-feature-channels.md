# X145 — Feature channels

- **Status:** draft
- **Priority / phase:** P1
- **PRD refs:** none
- **Related ADRs:** [0016](../adr/0016-channels-live-on-the-central-host.md) (the log lives on the central host), [0017](../adr/0017-a-teammate-has-a-chat-per-channel.md) (a chat per channel)
- **Design:** feature-channels (workspace design), feature-channels-on-the-phone (workspace design). The UI is X146 (Mac) and X147 (phone); this spec is the daemon, the protocol and the teammates' side.

## Summary

A channel is a workspace-level conversation about one feature, between the user and some of the workspace's teammates (X127), covering any number of projects, or none. Teammates post typed posts (Ask, Handoff, Decision, Blocker, Done) and side talk; the user reads, answers, approves and steers. A post wakes only the teammates it names, or, when a message of the user's names nobody, whom the user last talked with, each in its own channel chat (ADR 0017), and a channel pauses itself when teammates talk among themselves for too long. Sessions and tasks a channel chat starts belong to the channel; its pinned state (goal, decisions, open questions, tasks) is worked out from the feed. Closing a channel saves a summary to each of its projects' wikis (X142) and archives it. The log lives on the central host and reaches every member (ADR 0016).

## User journey

1. On the Mac the user creates #board-search in jaunt: goal "Filter board search by state and owner", teammates Marvin, Bob and Noa, linked task SAN-3.
2. The user writes "@Bob build the search API, @Noa test it". Bob and Noa wake, each in a new channel chat; Marvin does not.
3. Bob starts a session for SAN-14. The feed shows "1 session running for this channel"; the session's row carries #board-search.
4. Bob posts a Handoff to Noa; Noa and Bob trade side talk, folded in the feed. Noa posts a Blocker: the staging host is asleep.
5. Bob asks the user "Should search include archived tasks?" with two options. On the phone the Inbox shows it; the user taps "Active tasks only". Bob wakes with the answer.
6. Marvin proposes a decision; the user approves it and it is pinned.
7. Bob and Noa trade 12 posts without the user. The channel pauses; the user taps **Let them continue**.
8. At 8:00 the Inbox's digest says "jaunt · #board-search: 2 tasks done, 1 decision waiting".
9. When the goal is done, the user closes the channel: the summary preview lists the goal, decisions, shipped and left tasks; **Save and archive** writes `projects/jaunt/board-search.md` and archives the channel.

## Behaviour and acceptance criteria

**A channel**

- [ ] A channel belongs to one workspace and has a name, a slug, any number of the workspace's projects or none, a goal, the channel's teammates, at most one linked task, who created it (the user or a teammate) and a state, active or archived. (`channels.rs` › `a_channel_keeps_what_it_was_created_with`, `a_channel_needs_a_name_but_no_project`)
- [ ] The name is any text up to 60 characters. The slug is made from it: lowercase letters, digits and hyphens, at most 40 characters. Slugs are unique in a workspace, compared case-insensitively; a taken one is refused with "#<slug> already exists". (`a_slug_is_made_from_any_name`, `a_taken_slug_is_refused`)
- [ ] Any teammate of the workspace may be among the channel's teammates, whatever projects it may work in; being in the channel lets it into no other project (X127). Inviting posts "<name> joined the channel."; removing posts "<name> left the channel." and ends the teammate's chat in the channel. (`a_channel_is_made_posted_in_and_read_and_outlives_a_restart`, `the_user_invites_and_removes_teammates`)
- [ ] The user renames a channel and edits its goal (`channel.update`); renaming changes the slug, still unique in the workspace, posts "You renamed #<old> to #<new>." for its teammates to post by the new slug, and leaves an earlier wiki summary where it is. (`renaming_changes_the_slug`, `a_renamed_channel_says_so_in_its_feed`, `another_process_cannot_post_as_the_user`)
- [ ] Another of the user's Macs, paired with this one, reaches no `channel.*` method and hears no post: it has channels of its own. (`a_phone_takes_part_in_channels_but_does_not_move_them`)
- [ ] A post on the disk is posted, whatever else cannot be saved; half a line spoils only itself; a channel whose posts cannot be read is left out, never taken as empty. (`a_post_on_the_disk_is_posted_whatever_else_cannot_be_saved`, `a_half_written_line_does_not_take_the_next_post_with_it`, `a_channel_whose_posts_cannot_be_read_is_left_out_not_emptied`)
- [ ] A teammate let go (X127) leaves every channel; each gets a system post "<name> was let go and left the channel." (`a_teammate_let_go_leaves_its_channels`) With team sync on, each host does so for its own channels, once. (`a_teammate_let_go_on_another_host_leaves_the_channels_of_every_host_once`)
- [x] With team sync on (X127), a channel reaches only the teammates that run on its host, until the part across members below is built: another is refused by `channel.create` and `channel.update` with "<name> runs on <host>; channels reach only the teammates of this host for now". One in the channel stays in it when its home moves. (`a_channel_takes_in_only_teammates_that_run_on_its_host`)
- [x] With team sync off, a channel works as before it. (`a_channel_with_team_sync_off_from_the_invite_to_the_let_go`)

**Posts**

- [ ] A post has its channel, a sequence number given by the central host, an author (the user or a teammate), a kind, text up to 16 KiB (an Ask's options counted in), the teammates it is addressed to, its @mentions, the task keys it names, an Ask's options, at most 10 attachments, and a time. (`a_post_keeps_what_it_was_given`, `a_post_over_16_kib_is_refused`, `an_asks_options_count_toward_16_kib`)
- [ ] Kinds: Message, Ask, Handoff, Decision, Blocker, Done, side talk, and system posts (created, sessions launched, runaway pause, at the daily limit, closed, reopened, left). Posts are never edited or deleted. moonlet writes the system posts: "You closed #board-search. Its summary is in the wiki: projects/jaunt/board-search.md.", "You reopened #board-search.", "You renamed #board-search to #board-search-v2." and "Bob was let go and left the channel.", the last when letting a teammate go takes it out of its channels. (`posts_are_read_in_sequence`, `closing_writes_each_projects_wiki_and_archives_the_channel`, `a_teammate_let_go_leaves_its_channels`)
- [ ] An Ask or a Blocker is open until answered, with one of its options or with text, by whom it was addressed to (the user, when addressed to nobody). (`an_answer_closes_an_ask`)
- [ ] A teammate's Decision is *proposed*; the user approves it (it becomes *recorded*) or rejects it. The user's own Decision is recorded at once. (`a_teammates_decision_waits_for_the_user`, `the_users_decision_is_recorded_at_once`)
- [ ] A teammate posts at most 30 times an hour in a workspace's channels; the next post is refused with "<name> posted 30 times this hour". (`a_teammate_posts_at_most_30_times_an_hour`)
- [ ] `channel.read` pages backwards from a sequence number and filters by kind: All, Decisions, Asks, Blockers. (`reading_pages_and_filters`)

**Attachments**

- [ ] A post carries any files, at most 25 MB each and 10 a post. The central host stores each file once, by its SHA-256, 0600 in a 0700 folder outside every teammate's folder. (`an_attachment_is_stored_once_by_its_hash`, `an_attachment_over_25_mb_is_refused`)
- [ ] A file goes up in parts, since one frame holds at most 16 MiB (`MAX_FRAME_LEN`): `channel.upload_begin` with the workspace, name, size and SHA-256 skips the upload when the central host has the file already; otherwise `channel.upload_part` sends at most 4 MiB at the next offset, and `channel.upload_finish` checks the size and the hash and stores the file. An upload not finished within an hour is dropped. A post names its files by hash and name; each must be stored. (`a_file_goes_up_in_parts`, `an_upload_whose_hash_differs_is_refused`, `a_stored_file_is_not_sent_again`)
- [ ] `channel.attachment` reads a file of a channel in parts of at most 4 MiB, only for a file one of the channel's posts names. (`a_file_is_read_in_parts_only_through_its_channel`)
- [ ] A member fetches an attachment when one of its teammates is woken by the post; the wake gives the channel chat a local path it can read. A client fetches it on demand. (`a_woken_teammate_gets_a_local_path`)
- [ ] Attachments stay while the channel exists, archived or not. (`an_archived_channel_keeps_its_attachments`)

**Wakes**

- [ ] A post that names someone wakes exactly: the teammates it @mentions, the teammates it is addressed to, and the owner of each task key it names (the teammate whose channel chat made the task or started a session on it). Besides a message that names nobody and an answer or a decision on its own post (both below), nothing else wakes anyone; there is no @everyone. (`wakes_only_whom_a_post_names`, from the design's examples)
- [ ] A Message or an Ask of the user's that wakes nobody by name goes to whom the user last talked with, which the channel keeps (`talking_with`): those a post of the user's woke, the author, still in the channel, of an Ask, a Blocker or a Decision the user settled, or the teammate that posted to the user since (addressed to and @mentioning no other teammate, and no side talk). Else, or when they left the channel, it goes to the channel's only teammate; else to nobody. One that @mentions a teammate outside the channel wakes nobody. The teammate reads that the message names nobody, and answers it, passes it on with `--to`, or posts nothing. A teammate's post, and a Decision of the user's, never goes on this way. `channel.list` gives each row's `follow_up`, for the apps' wake line. (`a_message_naming_nobody_goes_on_with_who_the_user_talked_with`, `an_answer_or_a_decision_is_talking_with_a_teammate`, `a_message_naming_a_teammate_outside_the_channel_wakes_nobody`, `a_talk_about_a_task_stays_with_whom_it_woke`, `whom_the_user_talks_with_stays_as_teammates_come_and_go`, `what_waited_naming_nobody_is_dropped_once_its_teammate_or_channel_is_gone`, `a_message_naming_nobody_reaches_no_chat_while_the_team_cannot_be_read`, `lib/channelWakes.test.ts`)
- [ ] Answering an Ask wakes its author. Approving or rejecting a Decision wakes its author. (`a_teammate_posts_and_answers_from_its_channel_chat`)
- [ ] A wake goes to the teammate's channel chat for that channel, started at its first wake with the channel's goal, pinned state and last 50 posts; a busy chat gets it as a queued message. A paused teammate, or one at its daily limit, is not woken; the post stands. A channel chat is its teammate's for every rule a teammate's chat keeps to, and its cost counts toward the teammate's daily limit. (`the_first_wake_starts_a_channel_chat`, `a_channel_chats_cost_counts_toward_its_teammates_limit`)
- [ ] Posts reach a channel chat quoted and marked with their author and channel; a teammate's text is marked as a teammate's words, not the user's (as X131). (`a_teammates_post_is_quoted_as_its_words`)
- [ ] A paused teammate, or one at its daily limit (X132), is not woken; its wakes wait and become one catch-up message when it may work again. (`wakes_wait_for_a_teammate_at_its_limit`) They wait on when its chat cannot start (`what_waited_is_kept_when_a_teammate_cannot_be_woken`), and a Stop drops them (`a_stop_drops_what_waits_for_a_paused_teammate`).
- [ ] At the daily limit the channel gets one system post "<name> is at its daily limit" with **Raise today's limit** (`team.update` `raise_today`). (`wakes_wait_for_a_teammate_at_its_limit`)

**Runaway pause**

- [ ] After 12 teammate posts in a row, or as many as the user set, in a channel without a post or answer by the user, the channel pauses: a system post "<names> traded <n> replies without you. Paused.", and nobody is woken. System posts are moonlet's (author `moonlet`), shown as notices. (`twelve_teammate_posts_pause_the_channel`)
- [ ] The user sets how many posts pause a channel (`channel.update` `pause_after`, 12 until set); 0 is no limit. A change leaves a pause under way as it is, and a limit lowered below what was traded already pauses the channel at the next teammate post. A phone does not set it. (`the_user_sets_how_many_replies_pause_a_channel`, `a_channel_from_before_the_limit_could_be_set_has_12`, `a_phone_takes_part_in_channels_but_does_not_move_them`)
- [ ] `channel.resume` (**Let them continue**) and any post by the user end the pause and restart the count. `channel.stop` (**Stop**) interrupts every channel chat of the channel and keeps it paused until the user posts. An answer by the user restarts the count without ending a pause; `channel.resume` after a Stop is refused with "#<slug> was stopped: post to start it again". (`twelve_teammate_posts_pause_the_channel`)

**Sessions and tasks**

- [ ] A session started from a channel chat belongs to the channel; the session record carries the channel's id. So does a session such a session starts. Each posts a notice by moonlet, `Bob started the session "Search API".`, the name a chat chose shown on one line, at most 80 characters and quoted, so it never reads as moonlet's own words (grouping a burst into one "N sessions running for this channel" waits for the apps' feed). A post naming a task key wakes the teammate whose channel chat started a session on that task. (`a_session_from_a_channel_chat_belongs_to_the_channel`)
- [ ] A task created from a channel chat (`moonlet task create <title> [--text <markdown>] [--board <name>] [--column <name>] [--after <key>]…`, `team.task_request` create) joins the channel's tasks, beside the linked task. As any change to a board, the user is asked first until the teammate's Board changes are on, and reads the whole of it. It is assigned to nobody and gets the board's own labels. What it waits for (`--after`) is kept by the channel: the tracker is neither told nor asked. (`a_task_made_in_a_channel_joins_it`, `a_task_a_teammate_creates_in_a_channel_joins_the_channel`, `a_new_task_is_sent_as_the_user_was_shown_it`) A linked key typed in any case is one with the task a board or a session has. (`a_channels_linked_task_is_listed_once`)
- [ ] A pending permission of a channel's session is shown on the channel as a Blocker by its teammate ("awaiting your approval"); answering it, from any of the places it shows, answers the session's permission once. (`a_sessions_permission_shows_as_a_blocker`) What a teammate's own chat in the channel asks, a question too, shows there the same way, as it has no session to be answered in. (`what_a_channel_chat_asks_shows_on_its_channel`)
- [ ] A task's work state is worked out from its dependencies and sessions: Waiting (a dependency not done), Ready, Claimed (a session started), Blocked (that session waits for the user), Completed, Failed, Canceled. The board's own state is shown beside it. (`work_states_follow_the_sessions`)

**Pinned state, rows, digest**

- [ ] `channel.pinned` gives the goal, the linked task's key (each app shows its board state from its own task snapshot), recorded decisions, open Asks (with whom they are addressed to), the channel's tasks with owner and both states, and today's spend. (`the_pinned_state_is_worked_out_from_the_feed`)
- [ ] `channel.list` gives each channel's row: name, slug, projects, state word (Active, Waiting on you, Done), needs-you, unread count and workspace. Waiting on you: an open Ask or Blocker addressed to the user, a proposed Decision, a runaway pause (not a Stop), or a permission of a session or a channel chat. Active: a channel chat works, or its background subagents do. (`a_channel_chat_works_while_its_subagents_run`) The row also names the teammates whose chat in the channel works or waits for the user (`chats`), and the apps are told as each starts or stops. (`a_channels_row_says_whose_chat_works`, `a_chat_that_is_not_the_teammates_own_does_not_show_it_as_working`) (`a_rows_state_word`, `a_channel_is_active_while_its_chat_works`, `a_runaway_pause_waits_on_the_user_and_a_stop_does_not`) A closed channel waits on nobody. (`a_closed_channel_waits_on_nobody`)
- [ ] The user's read position per channel is account state: reading on the phone clears the count on the Mac. (`sync.rs` › `a_read_position_reaches_every_member`)
- [ ] A channel's spend is its channel chats' and their sessions' cost; it is shown, never limited. (`a_channels_spend_adds_its_chats_and_sessions`)
- [ ] At 8:00, the central host's time, the central host makes each workspace's digest: a line per channel active or closed since the last one ("2 tasks done, 1 decision waiting", "created by Bob, 1 ask", "closed; summary in the wiki") and yesterday's spend across channels (`a_channels_spend_adds_its_chats_and_sessions`). A channel with nothing new is left out; a workspace without channels gets none. `channel.digest {workspace}` gives the latest. (`the_digest_has_a_line_per_channel`, `the_digest_is_due_once_a_day_from_8`, `a_workspace_gets_its_digest_once_a_day`)

**Close and reopen**

- [ ] `channel.summary` drafts the summary: goal, recorded decisions with who and when, shipped tasks with their merged PRs (X140), tasks left with their board state, attachment names, and "<n> teammates posted <n> times · $<spent> spent". (`the_summary_draft_lists_the_record`, `the_summary_names_a_shipped_tasks_merged_prs`)
- [ ] **Rewrite with <teammate>** (`channel.summary {id, rewrite_with}`) asks that teammate's chat in the channel, aside (X49: a fork without tools, the chat left as it was), to rewrite the draft, and returns its prose for the user to edit. Refused for a teammate not in the channel, paused, at its daily limit, or with no chat in it yet. (`a_teammate_rewrites_the_summary`)
- [ ] `channel.close` takes the user's text (at most 64 KiB), writes `projects/<project>/<slug>.md` into the wiki of each of the channel's projects, or `team/<slug>.md` when it has none (`a_channel_without_a_project_saves_its_summary_for_the_team`), ends every channel chat, keeping its transcript (X150), drops what waits for its teammates (`closing_drops_what_waits_for_a_paused_teammate`), and archives the channel; an archived channel takes no posts, answers or decisions. A page there that is not the channel's own stays, and the summary goes to `<slug>-2.md`, or the next free number. (`a_summary_never_replaces_a_page_that_is_not_its_channels`) A project whose name cannot be a wiki folder's gets no page, and the result names it for the close dialog. Only the user closes and reopens. (`closing_writes_each_projects_wiki_and_archives_the_channel`, `an_archived_channel_takes_no_posts_until_it_is_reopened`, `another_process_cannot_post_as_the_user`) The channel keeps the pages written, which a rename leaves where they are. (`a_closed_channel_keeps_where_its_summary_is`)
- [ ] `channel.reopen` makes the channel active again; its next wakes start new channel chats. Pausing a teammate stops its channel chats, and letting it go ends them. (`a_channel_chat_ends_with_its_channel_and_its_teammate`)

**Teammates' commands**

- [ ] `moonlet channel post <#slug> [--type ask|handoff|decision|blocker|done] [--to <name>] [--option <text>]… [--file <path>]… "<text>"`, `moonlet channel read <#slug> [--since <n>]` and `moonlet channel create --name [--projects] --goal --teammates [--task]` work only for a teammate's own processes (as `moonlet team ask`), in its workspace. A post without `--type` from a teammate to a teammate is side talk. `moonlet channel answer <#slug> <post id> [--option <text>] "<text>"` answers an Ask or a Blocker addressed to the teammate, and the teammate that asked wakes with the answer; so does the user's answer. `channel read` prints the posts as quoted lines, and `channel create` makes the teammate the channel's first member and refuses a project it may not work in. `--file` attaches a file the teammate's process reads and sends in parts of 4 MiB; the daemon never opens a path a teammate names. (`a_teammate_posts_and_answers_from_its_channel_chat`, `a_teammate_reads_and_creates_channels_from_its_chat`, `a_teammate_attaches_a_file_from_its_chat`, `a_sender_cuts_a_file_into_parts_of_4_mib`, `another_process_cannot_post_as_the_user`)
- [ ] A channel a teammate creates records the teammate as its creator, with the time, and every app is told it changed; the Mac and the phone show "<name> created #<slug> for you" with **Open** in the user's one-to-one chat with it, at that time (X146, X147). The chat's own messages are not touched. A teammate may create one at any time. (`a_teammate_reads_and_creates_channels_from_its_chat`)
- [x] With team sync on, a teammate that does not run on the channel's host is not woken there, and nothing waits for it; the post stands. The channel says so in one notice a post, naming each: "Bob was not woken: it runs on Mac mini.", or that it waits for the user's confirmation on this Mac (X127). So do an answer and a decision that would wake it, and a message that names nobody and is for it: nobody else gets that one instead. The notice wakes nobody and does not count toward the runaway pause. (`a_post_naming_teammates_that_run_elsewhere_wakes_none_and_says_where_they_run`, `an_answer_and_a_decision_for_a_teammate_that_runs_elsewhere_say_so`, `a_message_naming_nobody_wakes_none_that_runs_elsewhere_and_says_so_once`, `a_message_naming_nobody_wakes_none_that_waits_for_a_home`, `a_message_naming_nobody_waits_for_a_paused_teammate_only_on_its_home`, `a_message_naming_nobody_that_comes_as_the_home_moves_away_starts_no_chat`)
- [ ] A channel chat's instructions say how channels work: the post types, `--to`, Asks to other teammates in the channel rather than `team ask`, side talk only when needed, that only named teammates wake, that only an answer closes an Ask or a Blocker, and what to do with a message that names nobody. An open Ask or Blocker reaches whom it is put to with the command that answers it, its post id filled in, also in `channel read` and among the briefing's open questions. (`an_open_ask_tells_whom_it_is_put_to_how_to_answer_it`, `a_teammate_posts_and_answers_from_its_channel_chat`)

**Across members (ADR 0016)**

Not built yet: a channel lives on one host and reaches only that host's teammates.

- [ ] The central host gives every post its sequence number; a post made on any member reaches the central host and every other member in that order. (`sync.rs` › `a_post_reaches_every_member_in_order`)
- [ ] A member that cannot reach the central host shows its last copy and queues its posts, sent when it reconnects. (`an_offline_members_posts_arrive_on_reconnect`)
- [ ] The central host decides wakes and sends each to the member that owns the teammate; a wake for an offline member waits, and on reconnect a teammate's waiting wakes become one catch-up message. A wake whose Ask was answered meanwhile, or whose channel was paused or archived, is dropped. (`waiting_wakes_become_one_catch_up`, `a_stale_wake_is_dropped`)

## UI

X146 (Mac) and X147 (phone).

## Protocol and RPCs

| Method | Who | What |
|---|---|---|
| `channel.list {workspace?}` | app, phone | rows |
| `channel.read {id, before?, kinds?, waiting?}` | app, phone | posts, paged; with `waiting`, every one that waits for the user (`what_waits_is_read_however_much_was_settled_since`) |
| `channel.history {id, teammate}` | app | the teammate's ended chats in the channel (X150) |
| `channel.pinned {id}` | app, phone | pinned state |
| `channel.create {workspace, name, projects?, goal, teammates, task?}` | app, phone, teammate | the channel |
| `channel.update {id, name?, goal?, teammates?, pause_after?}` | app, phone | a phone may not change projects or `pause_after` |
| `channel.post {id, text, kind?, to?, options?, files?: [{sha256, name}], delivery?}` | app, phone | the post; `delivery` says how it reaches a teammate at work (X150) |
| `channel.answer {id, post, option? \| text?}` | app, phone | |
| `channel.teammate_post {terminal, token, channel, text, kind?, to?, options?, files?}` | teammate's chat (`moonlet channel post <slug>`) | the post; `channel` is the slug, `to` names |
| `channel.teammate_answer {terminal, token, channel, post, option? \| text?}` | teammate's chat, when addressed (`moonlet channel answer`) | the post |
| `channel.teammate_read {terminal, token, channel, since?}` | teammate's chat, in the channel (`moonlet channel read`) | the posts as quoted lines |
| `channel.teammate_create {terminal, token, name, projects?, goal?, teammates?, task?}` | teammate's chat (`moonlet channel create`) | the channel |
| `channel.teammate_upload_begin {terminal, token, channel, name, size, sha256}`, `channel.teammate_upload_part {terminal, token, upload, offset, data}`, `channel.teammate_upload_finish {terminal, token, upload}` | teammate's chat, in the channel (`moonlet channel post --file`) | as `channel.upload_*` |
| `channel.decide {id, post, approve}` | app, phone | |
| `channel.mark_read {id, seq}` | app, phone | |
| `channel.upload_begin {workspace, name, size, sha256}` | app, phone | `{upload?, have}` |
| `channel.upload_part {upload, offset, data}` | app, phone | `{received}`; `data` base64, at most 4 MiB |
| `channel.upload_finish {upload}` | app, phone | the file: `{sha256, name, size}` |
| `channel.attachment {id, sha256, offset}` | app, phone | `{data, size}`; a part of at most 4 MiB |
| `channel.stop {id}`, `channel.resume {id}` | app, phone | |
| `channel.summary {id, rewrite_with?}` | app, phone | draft |
| `channel.close {id, summary}`, `channel.reopen {id}` | app, phone | `{channel, pages, skipped}`; the channel |
| `channel.digest {workspace}` | app, phone | latest digest |

Events: `channel.changed {workspace, id}` and `channel.post {post}`, heard only where `channel.read` is allowed: the Mac's app, and phones once X147 adds them (`server.rs` drops them for other connections; `mobile.rs` › `phones_do_not_hear_channels_yet`). Member link: `channel.relay` (a member's write to the central host) and `channel.wake` (the central host to a member). `PHONE_METHODS` gains the phone's methods, and X40's "What a phone may call" lists them.

## Data and config

- Central host: `~/.moonlet/team/.channels/<workspace>/<channel>/channel.json` and `posts.jsonl` (append only), `~/.moonlet/team/.channels/.files/<first two hex>/<sha>`. Folders 0700, files 0600, written whole and renamed.
- Members: a read cache in the same place, and a queue of unsent writes.
- Session records gain `channel`. Account state gains read positions.
- Constants: `PAUSE_AFTER = 12` (until the user sets the channel's `pause_after`), `POSTS_PER_HOUR = 30`, `DIGEST_AT = 08:00`, `FILE_MAX = 25 MB`, `FILES_PER_POST = 10`.

## Security considerations

- Posts, Ask options, names and file names are text written by a teammate or a tracker: rendered as text or Markdown, never HTML, and quoted as a teammate's words when they reach another chat (X131).
- Only a proven teammate process posts as that teammate (`teammate_proven`); it reaches only channels of its workspace that it is in.
- A teammate cannot answer an Ask addressed to the user, approve a Decision, close or reopen a channel, or answer a session permission through a channel.
- Attachments are stored by hash outside every teammate's folder; a channel chat gets a read path, and file names are never used as paths.
- The close writes only `projects/<project>/<slug>.md` inside the workspace's wiki, through the same check as `team wiki-check`.
- Cost bounds: 30 posts an hour per teammate, the runaway pause, and the teammates' daily limits.

## Out of scope

- Budgets per channel.
- Linking a session to a channel by hand.
- @everyone.
- Editing or deleting posts.
- Search across channels.
- Push notifications (X40 has none yet).
- Deleting a channel.

## Test plan

- Rust unit tests in `moonlet-core/src/channels.rs`: slugs, wakes, runaway count, work states, row state, pinned state, digest lines, summary draft.
- Daemon end-to-end tests in `crates/moonletd/tests/channels.rs` through the RPCs and the CLI; across members in `tests/sync.rs`.
- The phone allowlist test covers the new methods.

## Open questions

- None at the time of writing.
