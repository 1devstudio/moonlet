# X122 — New-session defaults across the account

- **Status:** implemented
- **Priority / phase:** P1 · phase 4 (sessions across machines)
- **PRD refs:** none (new scope)
- **Related ADRs:** [0014](../adr/0014-one-account-across-hosts.md) (one account across hosts)
- **Depends on:** [X68](X68-account-state.md) (the account log), [X7](X7-agent-permission-mode.md) (permission modes), [X105](X105-models-from-claude-code.md) (models from Claude Code), [X40](X40-mobile-app.md) (the phone app), [X43](X43-settings-page.md) (Settings)

## Summary

A new Claude session starts with a model, an effort and a permission mode. Until now the default mode was kept by each Mac's app, the desktop remembered the last model and effort per project, and the phone always started at Opus, High and Manual. So the MacBook, `studio-mini` and the phone each proposed something else. X122 keeps the three defaults in the account: they are set once in Settings › Agents, and every new-session form starts from them, on every Mac of the account and on the phone.

## User journey

1. On the MacBook, the user opens Settings › Agents and picks Opus, Extra high and Auto under **New Claude sessions**.
2. On `studio-mini`, Settings › Agents shows the same three, and New session opens with them.
3. On the phone, New session shows Opus, Extra high effort and Auto.
4. In any form the user can still pick something else for that one session. The next form starts from the defaults again.

## Behaviour and acceptance criteria

### The account (core, daemon)

- [x] The defaults are one record of the account log, kind `claude_defaults`, id `new_session`, with the fields `model`, `effort` and `mode`. A field never set is absent, and an account starts with none. (`moonlet-core` `an_account_starts_without_claude_defaults`)
- [x] Setting some of them changes only those fields, and on a member leaves a field that already has that value alone; the central host writes it again, for a member that kept another value from a central host before it (X89). Changes made on one member reach the others like every account change; of two changes to one field, the later wins, and changes to different fields are both kept. (`the_claude_defaults_set_on_one_member_are_the_other_members_too`, `claude_defaults_changed_apart_meet_field_by_field`, `a_value_a_claude_default_already_has_makes_no_change`)
- [x] A mode is one of `auto`, `manual`, `acceptEdits` and `plan`; an effort one of `low`, `medium`, `high`, `xhigh` and `max`; a model 1 to 100 characters of letters, digits and `. _ - : [ ]`. Anything else is refused when set, and a value in the log that does not fit, from another member, reads as never set. So `bypassPermissions` is never a default. (`a_claude_default_that_does_not_fit_is_refused`, `a_claude_default_from_another_member_that_does_not_fit_reads_as_never_set`)
- [x] The mode acts as a permission (X89): it says how much Claude does without asking on every member. Once the central host referees permissions, a mode counts only from the central host, and on a member from that member too. A mode set in a member's app counts there at once, and the member asks its central host to make it its own (`account.sync`'s `asks`); from then it is every member's. A mode in a member's log that its app never set is asked for by nobody and stays that member's alone. The central host takes only one of the four modes. The model and the effort count from every member. (`a_default_mode_set_in_a_members_app_is_every_members_once_the_central_host_takes_it`, `a_default_mode_a_member_writes_without_its_app_is_no_other_members_default`, `the_central_host_takes_no_default_mode_that_is_not_a_mode`; `moonletd/tests/account.rs` `a_default_mode_written_into_a_members_log_is_not_the_other_macs_default`)
- [x] `claude.defaults` returns them. `claude.set_defaults` sets some, for this Mac's app only, and returns the whole. Every app and phone of the host hears `claude.defaults_changed` with the whole, after a change made here and after one taken from another member. (`moonletd/tests/account.rs` `claude_defaults_set_in_one_macs_app_reach_the_other_macs_app`; `moonletd/tests/mobile.rs` `a_phone_reads_the_claude_defaults_and_does_not_set_them`)
- [x] A paired phone reads the defaults and does not set them. (`moonletd/tests/mobile.rs` `a_phone_reaches_only_what_the_phone_app_sends`, `a_phone_reads_the_claude_defaults_and_does_not_set_them`)

### The apps

- [x] What a form starts with: the account's value for each of the three, else the built-in one: Sonnet, High, Manual. On the desktop the app's own mode stands in while the account has none. A mode that is not one of the four reads as Manual. (`claudeDefaults.test.ts` "starts from the account's defaults, and the built-in ones for what was never set")
- [x] The desktop's New session starts from the defaults every time, whichever project is picked. The agent (Claude, Codex, a project's own, none) is still remembered per project, and so are another agent's model and effort; Claude's are not. Switching the form back to Claude takes the defaults. (`claudeDefaults.test.ts` "starts Claude from the defaults whatever the project remembered", "keeps another agent's remembered model and effort", "takes the defaults when the form goes back to Claude")
- [x] An effort the model does not offer becomes High, or the model's first, once the host's models are known, as before (X105); Settings shows that effort for a default the model lacks. (`claudeDefaults.test.ts` "gives a model the effort it offers"; `models-from-claude-code.e2e.ts` "drops a default effort the model turns out not to support")
- [x] Settings › Agents shows the three under **New Claude sessions**, and a change there is the account's. (`session-defaults.e2e.ts` "keeps the model, effort and mode picked in Settings, and New session starts from them")
- [x] The mode a Mac's app kept before X122 becomes the account's when the account has none and the app's is not Manual, once, when the app first reads the defaults. With a daemon from before X122 the app goes on with its own mode. (`claudeDefaults.test.ts` "hands the app's own mode to an account without one", "goes on with the app's own mode on a daemon from before"; `claudeDefaultsStore.test.ts` "makes the app's own mode the account's when it first reads an account without one", "hands its own mode over once: not again when the account reads without a mode later", "keeps the account's mode over the app's own")
- [x] The phone's New session starts from the defaults of the chosen project's host, and follows them until the user picks a model, an effort or a mode in the form; after a session starts, the form drops its picks, and so follows the defaults again. (`claudeDefaults.test.ts` "follows the defaults until the user picks", mobile `events.test.ts` "keeps a host's Claude defaults as they change (X122)")
- [x] Design mode agents start in the account's default mode (was: the app's). (`designStore.test.ts` "is the account's default mode once it has one, whatever the app kept (X122)")

## UI

Settings › Agents, first section, **New Claude sessions**, with the line "The same on every Mac of your account and on the phone. Each new session can still pick its own.":

- **Default model**: a menu of the models Claude Code offers on this Mac (X105).
- **Default effort**: a menu of the efforts the default model offers. Picking a default model that lacks the default effort changes the effort with it, to High or the model's first.
- **Default permission mode**: the four modes, as before.

Settings search (X43) finds the three rows.

The phone has no settings page for them; it shows them in New session.

## Protocol and RPCs

- `claude.defaults` `{}` → `ClaudeDefaults` `{ model?, effort?, mode? }`, each absent until set.
- `claude.set_defaults` partial `ClaudeDefaults` → the whole. This Mac's app only.
- Event `claude.defaults_changed` with the whole `ClaudeDefaults`.
- `claude.defaults` joins what a phone may call (X40).
- No protocol change: the methods are new. A member from before X122 keeps and passes on the record's changes without reading them (X68). A central host from before X122 does not take a member's mode: until it is updated, the model and the effort are every member's and the mode stays each member's own.

## Data and config

The record lives in `account.json` with the rest of the account (X68). The desktop app's own `defaultMode` stays in its storage, written with each change, for a daemon from before X122.

## Security considerations

- The model and the effort are proposals a form shows before a session starts, and every member's change to them counts.
- The mode is refereed like the other records that act as permissions (X89): Design mode agents start in it without a form. A process that can write a member's log changes the default mode on that member only. A mode set in a member's app reaches the others once the central host is reachable, not before. As with every refereed record, a member that is fully taken over can still forge what it asks (X89, open).
- The daemon takes only the four modes, so a member cannot make `bypassPermissions` the default; the apps check again when they read (`resolveMode`).
- `claude.set_defaults` is this Mac's app only: no phone, no agent's CLI, no forwarded call.

## Out of scope

- Defaults per workspace or per project.
- Defaults for Codex and a project's own agents.
- Changing the defaults from the phone.
- The other app settings (theme, sounds, shortcuts), which stay each app's own.

## Test plan

- **Rust unit (`moonlet-core`, `session/account.rs`):** the criteria under "The account".
- **Daemon e2e:** `tests/account.rs` two members and their apps; `tests/mobile.rs` the phone.
- **Vitest:** `apps/desktop/src/lib/claudeDefaults.test.ts`, `claudeDefaultsStore.test.ts`, `designStore.test.ts`, `apps/mobile/src/lib/events.test.ts`.
- **e2e:** `apps/desktop/e2e/specs/session-defaults.e2e.ts`.
- **Manual:** the MacBook, `studio-mini` and the phone over a real tailnet.

## Open questions

- None.
