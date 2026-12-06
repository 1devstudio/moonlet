# X141 — Agents change and hire teammates

- **Status:** implemented
- **Priority / phase:** P1 · phase 4
- **PRD refs:** X127 teammates, X131 teammates work together, X132 routines and limits, X137 teammate approves its sessions
- **Related ADRs:** none

## Summary

The user asks an agent to change a teammate's profile ("make Mira's chat Auto and let her work in web") or to hire one, instead of opening the Profile. A session's agent, or the chat of a teammate the user let change profiles, runs `moonlet team set` or `moonlet team hire`. What only changes a teammate's words and looks applies at once, unless the teammate already does much unasked. A change that widens what a teammate may reach or spend, and every hire, waits for the user to allow it in the app.

## User journey

1. In a session, the user writes "Give Mira the web project and make her chat Auto".
2. The agent runs `moonlet team set mira --projects api,web --chat-mode auto`. It prints what waits and tells the user.
3. Under Mira's chat in moonlet, a card reads "Billing export asks to change Mira's profile", with one line for each change ("Mode of Mira's chat: Manual → Auto"), and two buttons: Allow and Deny. Mira's row in the Team section has the needs-input mark.
4. The user clicks Allow, and the change is saved as if made in the Profile.
5. "Hire a QA for api" works the same way: `moonlet team hire Rhea --role QA --projects api`. The card shows on the team overview, and Hire creates the teammate.
6. In Mira's Routines › Limits, "Change teammates' profiles: Allowed" lets Mira's chat do the same for itself and for its teammates.

## Behaviour and acceptance criteria

- [x] `team set` changes the name, role, instructions, color, model, effort, routines, reports-to and pause at once, and prints `Changed <name>: <fields>.` (`session_e2e.rs` › `an_agent_changes_a_teammates_profile_and_the_user_allows_what_widens_it`; `team::tests::a_profile_change_that_widens_a_teammates_reach_waits_for_the_user`)
- [x] These wait for the user, each shown as it is and as it would be: the permission mode of its sessions, projects, Board changes, approving its sessions, chat mode, write folders, connectors, sessions at once, spend a day, today's limit, and changing teammates' profiles (`team::tests::a_profile_change_that_widens_a_teammates_reach_waits_for_the_user`)
- [x] Only fields known to change words and looks go at once; any other field, including one added later, waits (`team::tests::a_field_not_known_to_be_harmless_waits_for_the_user`)
- [x] On a teammate that already does much unasked (chat in Auto or Accept edits, sessions in Auto or Bypass permissions, write folders, connectors, Board changes, answering its sessions, or changing teammates), its name, role, instructions, routines and waking it from a pause wait too. Pausing it never waits. A teammate is counted as weak only when every one of these is at a value that asks first (`team::tests::what_steers_a_strong_teammate_waits_for_the_user`)
- [x] Allow saves the waiting change, and Deny drops it. An ask is answered once. A change that cannot be made when allowed waits on; one saved before a later step failed waits no more (`team::tests::a_profile_change_is_answered_once`; `session_e2e.rs` › `an_agent_changes_a_teammates_profile_and_the_user_allows_what_widens_it`; `team.e2e.ts` › "allows a profile change and a hire an agent asked for")
- [x] `team hire` never hires: it asks, listing the role, instructions, model, effort, projects, mode and the limits every hire starts with. Hire creates the teammate, and Deny drops the ask. A name already on the team is refused (`team::tests::a_hire_an_agent_asks_for_shows_what_the_teammate_would_reach`; `session_e2e.rs` › `an_agent_changes_a_teammates_profile_and_the_user_allows_what_widens_it`; `team.e2e.ts` › "allows a profile change and a hire an agent asked for")
- [x] A session's agent changes the teammates of its session's workspace. Projects and reports-to are given by name (`session_e2e.rs` › `an_agent_changes_a_teammates_profile_and_the_user_allows_what_widens_it`: `--projects api`, `--reports-to Mira`)
- [x] A teammate's chat changes and hires only when its "Change teammates' profiles" is Allowed, and only with its own secret. The others are refused with `<name> may not change teammates' profiles` (`session_e2e.rs` › `an_agent_changes_a_teammates_profile_and_the_user_allows_what_widens_it`)
- [x] A process that does not run in a moonlet session's terminal or a teammate's chat is refused, whatever terminal it names (`session_e2e.rs` › `an_agent_changes_a_teammates_profile_and_the_user_allows_what_widens_it`). A session a teammate started changes nothing.
- [x] The needs-input mark shows on a teammate whose profile change waits. Hires show on the workspace's team overview (`team.test.ts` › "what agents ask the user about the team (X141)"; `team.e2e.ts` › "allows a profile change and a hire an agent asked for")
- [x] A teammate with the switch on is told the commands in its chat's first message (`team::tests::a_teammate_let_change_profiles_is_told_how`)
- [x] Every field of an ask is one line, so words an agent wrote cannot start a change of their own; instructions and a routine's text keep their lines, with other control characters and those that reorder or hide text dropped, and come after every one-line change. The card shows them as Markdown in a framed block under their field, with Raw to see them as written; as written always when the formatted text would miss a word that is written (a link's target or title, a link definition, a fence's info past its language, an extra table cell) (`team.test.ts` › "shows instructions as they are when their Markdown would hide words"; `team::tests::what_steers_a_strong_teammate_waits_for_the_user`; `team::tests::a_hire_an_agent_asks_for_shows_what_the_teammate_would_reach`; `team.test.ts` › "shows instructions over several lines as Markdown under their field, a one-line change as it is")
- [x] The cards under a teammate's chat take at most 30% of the window, however many wait: they scroll, and a card's changes scroll inside it so Allow and Deny stay in view (`team.e2e.ts` › "shows long instructions an agent asked for as Markdown that scrolls above Allow")

## UI

- Under a teammate's chat, a "Profile change" card, at most 30% of the window: the title, one line for each change, then instructions and routine text as Markdown in a framed block with Raw, scrolling, then Allow and Deny.
- On the team overview, above the table, a "Hire" card: the title, the lines (instructions as on a Profile change card), Hire and Deny.
- In Routines › Limits: "Change teammates' profiles", Not allowed / Allowed.

## Protocol and RPCs

- `team.set` (local): `{terminal, token, teammate, changes: TeamUpdate}` → `{teammate, changed, ask?}`.
- `team.show` (local): `{terminal, token, teammate}` → `Teammate`.
- `team.hire_ask` (local): `{terminal, token, hire: TeamHire}` → `SettingsAsk`.
- `team.settings_asks` (app only): `{}` → `SettingsAsk[]`.
- `team.settings_answer` (app only, never a phone): `{id, allow}` → `Teammate` or null.
- `TeamUpdate.edits_team` and `Teammate.edits_team`.
- CLI: `moonlet team show <name>`, `moonlet team set <name> --<setting> …`, `moonlet team hire <name> --role …`.

## Data and config

`edits_team` is saved in `team.json`. Asks are kept in memory only, so a daemon restart forgets them and the agent asks again.

## Security considerations

- The caller is the process lineage the daemon sees (`calling_terminal`), never the terminal a request names. With no lineage, the call is refused (fail closed).
- A teammate's chat also needs its secret, through `chat_agents_token`, plus the switch.
- A teammate never widens its own reach, or another's, without the user: turning the switch on is itself a change that waits.
- Asks are answered only by the app. A phone cannot set `chat_mode`, `write_dirs` or `connectors`, so it does not answer these asks either.
- A teammate may message a user's session in its projects (X127). That session's agent may then change the words of a teammate, but nothing that widens reach, and not the words of a teammate that already does much unasked: instructions and routines steer what such a teammate does with its reach. The card names who asked.

## Out of scope

- The phone does not show or answer these asks.
- The asking agent hears nothing when the user answers. It sees the result with `team show`.
- Letting a teammate go.
- A hire a teammate asked for still waits after that teammate is let go.
- No limit on how many asks an agent makes; they are kept in memory only.

## Test plan

- Rust unit tests: `team::tests::a_profile_change_that_widens_a_teammates_reach_waits_for_the_user`, `what_steers_a_strong_teammate_waits_for_the_user`, `a_field_not_known_to_be_harmless_waits_for_the_user`, `a_teammate_let_change_profiles_is_told_how`, `a_profile_change_is_answered_once`, `a_hire_an_agent_asks_for_shows_what_the_teammate_would_reach`.
- CLI e2e: `session_e2e::an_agent_changes_a_teammates_profile_and_the_user_allows_what_widens_it`.
- Desktop e2e: `team.e2e.ts` › "allows a profile change and a hire an agent asked for".
- Vitest: `team.test.ts` › "what agents ask the user about the team (X141)".
- Manual: the cards in the real app.

## Open questions

- Should the phone answer hires?
