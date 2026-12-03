# X129 — Plans an agent saves are artifacts

- **Status:** implemented
- **Priority / phase:** P1 · phase 4
- **PRD refs:** Plan approval
- **Related ADRs:** none
- **Depends on:** [X114](X114-artifacts.md) (plan artifacts, the `moonlet artifact` CLI)

## Summary

Before X129, a plan became an artifact only when Claude proposed it with `ExitPlanMode`. When the user asked for an implementation plan outside Plan mode, the agent wrote it to a file such as `tmp/<issue>-plan.md` in the worktree, and moonlet's Artifacts list never showed it. X129 adds `moonlet artifact save`, which keeps a markdown file as a plan artifact of the agent's own session. The moonlet skill tells the agent to save every plan it writes that way, in Plan mode too, instead of writing it to a scratch file.

## User journey

1. In the session "Checkout API", the user asks Claude for an implementation plan for SHOP-142. The session is not in Plan mode.
2. Claude writes the plan and runs `moonlet artifact save plan.md --name shop-142`. It tells the user the plan is the artifact `plan:<session>:shop-142`.
3. The plan is listed under **Artifacts**, named after the session, with one version marked `saved`. The user can open it, edit it, or attach it to another session.
4. The user asks for a change. Claude saves the plan again under the same name, and the artifact gets version 2.
5. In another session in Plan mode, Claude writes its plan file and saves it with `moonlet artifact save <plan file>`. It then calls `ExitPlanMode` with the same text. The artifact keeps one version, which now waits for the user's answer.

## Behaviour and acceptance criteria

- [x] `artifact.save` keeps the text as a version of the plan `plan:<session>:<key>`, marked `saved`. Saving a different text under the same key adds a version; saving the latest text again adds none. (`artifact/plans.rs` a_saved_plan_is_a_version_marked_saved_and_the_same_text_adds_none)
- [x] The key is the `--name` given, else the file's name without its extension. Characters other than letters, digits, `_` and `-` become `-`. (`artifact/plans.rs` a_saved_plans_key_comes_from_its_name_or_file)
- [x] An `ExitPlanMode` plan with the same key and the same text as the latest saved version adds no version: that version waits for the user's answer, then takes it. (`artifact/plans.rs` a_saved_plan_proposed_with_exit_plan_mode_takes_its_answer)
- [x] An agent's CLI saves plans only for its own session, named by its terminal. Another session's terminal, or none, is refused, and so is a plan of an archived session. (`moonletd/tests/daemon.rs` an_agents_cli_saves_a_plan_of_its_own_session_only)
- [x] A saved plan is listed by `artifact.list` and its readers are told when it changes, like any plan artifact. (`moonletd/tests/daemon.rs` an_agents_cli_saves_a_plan_of_its_own_session_only)
- [x] The installed moonlet skill tells the agent to save every plan it writes with `moonlet artifact save`, in Plan mode too, and not to keep it in a scratch file such as `/tmp` or `tmp/`. (`hooks.rs` the_moonlet_skill_tells_the_agent_to_save_its_plans_as_artifacts)
- [x] The plan view labels a `saved` version "saved by the agent". (`lib/artifacts.test.ts` says who edited or saved a version)

## UI

No new UI. A version's state can now read "saved by the agent".

## Protocol and RPCs

- `artifact.save` `{session, key, text, terminal?}` returns `{id, version}`, where `version` is the new version's number, or `null` when the text was the latest already. The app may call it for any session that is not archived. A local caller that has not proven it is the app must name a terminal of that session.
- CLI: `moonlet artifact save <file|-> [--name <key>]` reads the file, or stdin for `-` (which needs `--name`), and prints the JSON answer.

## Data and config

The version is kept as any plan version is, in `~/.moonlet/artifacts/plans/<session id>/<key>/`, with state `saved` in `plan.toml`.

## Security considerations

The terminal check is the same one `artifact.attach` uses (X114 entry 7), and it trusts the terminal id the caller sends. The key is cleaned to a safe file name before it names a folder.

## Out of scope

- Catching plans written to other files with a hook.
- Codex: it gets the same skill, but it makes no `ExitPlanMode` plans.

## Test plan

Unit tests in `artifact/plans.rs` and `hooks.rs`, a daemon test in `moonletd/tests/daemon.rs`, and a Vitest case in `lib/artifacts.test.ts`.

## Open questions

- Untried: whether Claude in Plan mode runs `moonlet artifact save` without asking. The skill tells it to skip the save if it is refused or asked, because `ExitPlanMode` saves the plan to the same artifact.
