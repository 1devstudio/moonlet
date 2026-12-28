# X148 — Agents define routines

- **Status:** implemented (the desktop e2e is written, not yet run)
- **Priority / phase:** P1 · phase 4
- **PRD refs:** X127 teammates, X132 routines and limits, X141 agents change and hire teammates
- **Related ADRs:** none
- **Shares with:** pull request #967 (X127 Step 2), `TeamUpdate.routine` and `TeamUpdate.delete_routine`: one routine added, changed or deleted by its id. They are here as they are there, for a teammate on one host.
- **Followed by:** [X149](X149-where-a-routine-runs.md), which adds `--runs-on` to these commands

## Summary

The user tells an agent "every working day at 9, have Mira summarise the board", and the agent sets it up. Today an agent can do this only with `moonlet team set <name> --routines '<JSON>'` (X141), which replaces every routine the teammate has: the agent must read the list, add to the JSON by hand and send all of it back, and a routine made meanwhile is lost. An agent in a session cannot even list the teammates, as `moonlet team ls` works only in a teammate's chat. The moonlet skill mentions routines once, in passing, and its description does not name them, so an agent asked for a routine may set up its own scheduler instead.

This spec adds `moonlet team routine ls|add|set|rm`, lets a session's agent list the team, and teaches the skill when and how to use them.

## User journey

1. In a session, the user writes "Every working day at 9, have Mira tell me what is in Testing".
2. The agent runs `moonlet team routine add Mira --name "Testing at 9" --at 9:00 --working-days --do "Tell the user which tasks are in Testing."`. It prints `Added "Testing at 9" to Mira (r1): every working day at 9:00.` and the agent tells the user.
3. The routine is in Mira's Routines tab, as if the user had made it there.
4. Quinn's chat is in Auto, so the same command for Quinn prints that it waits for the user under Quinn's chat. The card shows the routine's name, when it runs and its whole text.
5. In Mira's own chat the user writes "do that at 10 instead". Mira runs `moonlet team routine set Mira "Testing at 9" --at 10:00`. Mira may not change profiles, so the change waits on a card under the chat, and the user allows it.
6. The user names no teammate: "check the open PRs every day". The agent runs `moonlet team ls`, and when more than one teammate fits, asks the user which.

## Behaviour and acceptance criteria

### Commands

- [x] `team routine ls [<teammate>]` lists the routines of one teammate, or of every teammate of the workspace: id, name, on or off, when it runs, when it last ran, and its text. `--json` prints them as JSON.
- [x] `team routine add <teammate> --name <name> --do <text>` with exactly one trigger adds one routine, on, and prints its id and when it runs. The triggers are X132's:
  - `--at 9:00`, a time of day;
  - `--board <name> --column <name>`, a task landing in a column;
  - `--pr ready` or `--pr merged`, the pull request of a session the teammate started.
- [x] `--working-days` limits it to Monday to Friday. `--off` adds it switched off.
- [x] No trigger, or two, is refused, naming the three. X132's own refusals (an empty name or text, a time that is no time of day, a 21st routine) are printed as the daemon words them.
- [x] `team routine set <teammate> <routine> …` changes only what is given: `--name`, `--do`, a trigger, `--working-days` or `--every-day`, `--on` or `--off`. A new trigger replaces the old one.
- [x] `team routine rm <teammate> <routine>` deletes one routine.
- [x] `<routine>` is an id, or a name in any letter case. A name two routines share is refused, listing their ids. An unknown one is refused, listing the teammate's routines.
- [x] `add`, `set` and `rm` send one routine by its id, never the whole list: a routine made in the app after the agent read the list is kept.
- [x] `add` with a name the teammate already has a routine by is refused ("Mira already has a routine Testing at 9; change it with `team routine set`"), so an agent that runs its command twice makes one routine. One that still waits for the user is not counted: asked for twice, it waits twice.
- [x] A board or a column that no shared board of the workspace has is refused, listing those there are (in any letter case; it is kept as the board writes it), when the workspace has a shared board. With none shared yet, or all of them removed, the routine is added and the command says the board is not known yet; the same for the column, on a board whose columns are not saved yet.

### Who may, and what waits

- [x] A session's agent runs all four commands for its session's workspace, as `team set` does (X141).
- [x] What X141 decides stays: on a teammate that already does much unasked the change waits for the user, and on any other it is made at once. `rm` and `set --off` follow the same rule.
- [x] A teammate's chat reads and changes **its own** routines without "Change teammates' profiles": `ls` answers, and every change waits for the user. Another teammate's routines are refused as today.
- [x] A change or a delete that waits is refused when the user allows it after the routine changed or went meanwhile ("Smoke changed after this was asked: deny it, and have it asked again"), so it never undoes what the user did.
- [x] No name, board or column on the card hides or turns around text: such characters are dropped from every line. (`a_routines_name_board_and_column_hide_nothing_on_the_card`)
- [x] What an agent gives as a routine's name and text is kept as the card shows it, so the teammate is sent nothing the user did not see; what the agent leaves as it was stays as the user wrote it. (`an_agent_sets_up_a_teammates_routines`, `what_the_user_wrote_in_a_routine_stays_when_an_agent_changes_the_rest`)
- [x] A task routine runs when a task lands in the board's column it names, whatever the tracker calls the task's state there; one that names the state still runs, unless the board has a column of that name. Renaming a column runs nothing, and boards of one name are told apart. (`a_task_lands_in_the_column_that_holds_its_status`, `a_column_named_like_another_columns_state_is_the_column`, `boards_that_share_a_name_move_nothing_by_themselves`)
- [x] A routine that could never be saved is refused at once, never asked for.
- [x] An agent being ended, and a chat whose teammate is not known here (X127), are refused the team's list and its routines, also when they name another teammate's chat. (`an_agent_being_ended_reads_neither_the_team_nor_its_routines`, `a_chat_is_refused_while_the_team_cannot_be_read`, `a_chat_is_refused_whose_teammate_was_the_last_and_is_let_go` in `moonletd/tests/team.rs`)
- [x] A teammate let change profiles (X141) keeps X141's rule for its own routines and its teammates'.
- [x] A session a teammate started changes no routine, as in X141.
- [x] The ask card shows a routine's name, when it runs and its whole text, for one added or changed. For a change of timing alone it shows the old and the new timing; today it shows neither.
- [x] `moonlet team ls` from a session's agent lists the teammates of the session's workspace. It gives the same fields as in a teammate's chat, with none marked `you`. The agent of a session a teammate started may list the team too; it still changes nothing.

### The skill and the first message

- [x] The moonlet skill's description names routines, and something done every day or on a task or pull request event. It stays within the 1,024 characters agents take. (`the_skills_description_fits_and_names_routines` in `moonlet-core/src/hooks.rs`)
- [x] The skill has a section "Set up a routine" with the text under [The skill's text](#the-skills-text).
- [x] The skill no longer tells agents to send the whole `--routines` array. `team set --routines` stays for older skills.
- [x] A teammate's first message says that it sets up its own routines with `team routine`, and that a change waits for the user unless it may change profiles.
- [x] Every command and flag the skill shows is one the CLI takes: a test parses each `team routine` line of `SKILL.md` with the CLI's own parser.

## UI

No new screens. The Profile change card (X141) shows a routine's timing beside its name:

```
Fix cart asks to change Quinn's profile
Routines: none → Nightly check
Routine Nightly check: new, every working day at 18:00
┌ Routine Nightly check ───────────────────┐
│ Run the smoke test on staging and report │
└──────────────────────────────────────────┘
                              [Allow] [Deny]
```

## Protocol and RPCs

- No new method for a change: the CLI sends `team.set` with `changes.routine` or `changes.delete_routine`.
- `team.routines` (local): `{terminal, token, teammate?}` → `[{teammate, routines: Routine[]}]`.
- `team.set` from a teammate's chat without `edits_team` is taken when the change is to that teammate and holds only `routine` or `delete_routine`; it always becomes an ask.
- `team.roster` also answers a session's agent, known by its processes; a terminal a request only names is answered when it is a teammate's chat, as before.
- CLI: `moonlet team routine ls|add|set|rm`.

### The skill's text

Added to `crates/moonlet-core/src/skill/SKILL.md`, after "Change or hire teammates":

````markdown
## Set up a routine

A routine is something a teammate does on its own: at a time of day, when a task lands in a column of a board, or when the pull request of a session it started is ready or merges. When the user asks for something to happen regularly or on one of these events, set up a routine; do not write a cron job, a launchd file or a loop.

```bash
"$MOONLET_BIN" team ls                                 # the teammates
"$MOONLET_BIN" team routine ls Mira                    # what Mira does already
"$MOONLET_BIN" team routine add Mira --name "Testing at 9" --at 9:00 --working-days --do "Tell the user which tasks are in Testing."
"$MOONLET_BIN" team routine add Mira --name "Refine" --board Acme --column Todo --do "Refine the task."
"$MOONLET_BIN" team routine add Mira --name "After merge" --pr merged --do "Move the task to Done."
"$MOONLET_BIN" team routine set Mira "Testing at 9" --at 10:00
"$MOONLET_BIN" team routine rm Mira "Testing at 9"
```

- Pick the teammate the user named. If they named none and more than one fits, ask. With no teammate, offer to hire one.
- Write `--do` so it stands on its own: the teammate gets only that text, not this conversation.
- A schedule is a time of day, every day or on working days. For anything else (hourly, weekly, once), say that routines do not do it yet.
- Tell the user the routine's name, its teammate and when it runs. If the command says it waits for the user, say so, and do not run it again.
````

## Data and config

None. Routines are kept as before. While team sync is locked (X127), nothing of them goes on the account log. (`a_routine_an_agent_sets_up_says_nothing_of_the_team_on_the_account_log` in `moonletd/tests/team_locked.rs`)

## Security considerations

- A routine is a standing order: its text runs in the teammate's chat with the teammate's reach, when nobody is watching. An agent that read hostile text could plant one. X141's rule holds that back where it matters: on a teammate that does much unasked, the user reads the whole text first.
- A teammate's own change always waits, because a teammate reads tasks, comments and web pages that other people write, and a routine would outlast the chat that was misled.
- The caller is the process lineage the daemon sees, and a teammate's chat also needs its secret (X141).
- `team.routines` gives a routine's text to agents of the same workspace only.

## Out of scope

- Which host runs a routine ([X149](X149-where-a-routine-runs.md)).
- Schedules other than a time of day: hourly, some weekdays, once.
- Running a routine now, by command or button.
- The phone answering these asks (X141).

## Test plan

- Unit (`moonlet-core/src/team.rs`): `a_routine_on_the_ask_card_says_when_it_runs_and_what_changed`, `an_agents_change_of_one_routine_is_shown_on_the_ask_card`, `what_steers_a_strong_teammate_waits_for_the_user` (the rule for a strong teammate), `a_teammate_is_told_how_to_set_up_its_own_routines`.
- Unit (`moonlet-cli/src/routine.rs`): `the_skills_routine_commands_are_ones_the_cli_takes`, `a_routine_runs_on_exactly_one_thing`, `a_change_keeps_what_is_not_given`, `a_name_two_routines_share_is_refused_with_their_ids`.
- CLI e2e (`moonlet-cli/tests/session_e2e.rs`): `an_agent_sets_up_a_teammates_routines`: who is on the team, add, change, list, remove, the user's own routine kept, what is refused, boards, and a teammate's own routine that waits.
- Desktop e2e (`team.e2e.ts`): "allows a routine an agent asked for, and lists it in the Routines tab".
- Manual: ask Claude and Codex in a session for "every morning at 9…" and see that each uses the command.

## Open questions

- None.
