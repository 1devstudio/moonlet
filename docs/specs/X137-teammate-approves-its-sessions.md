# X137 — A teammate approves what its sessions ask

- **Status:** implemented
- **Priority / phase:** P1
- **PRD refs:** none
- **Related ADRs:** none
- **Design:** team (session design), page `index--routines`; team-on-the-phone, page `routines`

## Summary

A session a teammate (X127) started stops when its agent needs a permission, and waits for the user. With **Approve what <name>'s sessions ask** set to the teammate, the daemon hands those requests to the teammate's chat instead, and the teammate allows or refuses each. The user set this on the Mac; it is off for every teammate until then.

## User journey

1. In Mira's **Routines** tab, under Limits, the user sets "Approve what Mira's sessions ask" to **Mira**.
2. A session Mira started asks to run `pnpm install`. Mira's chat gets the request as a message; Mira runs `moonlet team allow 3`, and the session goes on.
3. Another asks to run `git push --force`. Mira runs `moonlet team deny 4 "never force-push; open a pull request"`, and the session's agent reads why.
4. The team overview's Today lists both: "allowed Search bug: Bash pnpm install", "refused Search bug: Bash git push --force".

## Behaviour and acceptance criteria

The setting

- [ ] A teammate has **Approve what <name>'s sessions ask**: **You** (the default) or **<name>**, with the hint "Permission requests from sessions <name> started." It is set in the Routines tab's Limits on the Mac. A phone says which it is under its Limits ("You approve what Mira's sessions ask. Change it on the Mac.") and does not change it.
- [ ] With **You**, nothing changes: a session's request waits for the user.

Handing a request over

- [ ] With the teammate picked, a permission request of a session that is the teammate's (X127: one it started, or one such a session started) reaches the teammate's chat as a message within the team's tick (15 s): the session's name and project, the tool, the request's whole input as JSON, quoted line by line, the request's number, and the two commands. The message says it is a session's request, not the user's.
- [ ] A teammate allows only what it was shown whole: the agent's exact tool input. A request longer than 4000 characters is not handed over, cut or otherwise. Nor is a change to files whose input does not hold what changes: a Codex session gives a list of paths and a patch beside it, neither sure to be whole, so its file changes wait for the user.
- [ ] Only requests to use a tool are handed over. A question the session's agent asks the user (`AskUserQuestion`) and a plan to approve (`ExitPlanMode`) stay the user's.
- [ ] Each request is handed over once. Nothing is handed to a teammate that is paused, at its daily limit, or without a running chat: those wait for the user as before. A session the user took over (X131) is the user's again.
- [ ] Each request handed over has its own number, never given twice, also after a restart: a message from before names no later request. A request that did not reach the teammate's chat is handed over again on the next tick.
- [ ] The request stays in the session as well: the user may still answer it there, and whoever answers first decides.

Answering

- [ ] `moonlet team allow <n>` allows the request once; `moonlet team deny <n> <why>` refuses it, and the session's agent is told why. There is no "always": each request is asked again.
- [ ] Only the teammate's own chat answers, proven as for `moonlet team answer` (X131): its terminal, its secret and its process lineage. A request of another teammate's session, an unknown number, and a request answered already are refused with a sentence that says so.
- [ ] A teammate whose setting went back to **You** answers nothing more: "the user approves what <name>'s sessions ask".
- [ ] A paused teammate and one at its daily limit answer nothing: "<name> is paused", "<name> reached its daily limit of <amount>; the user can raise it".
- [ ] The answer counts only while the request in the session is still the one the teammate was shown: one answered meanwhile, or another under the same id, is refused with "request <n> waits no more".
- [ ] Each answer is noted in what the teammate did (X135): "allowed <session>: <tool> <what>" or "refused <session>: <tool> <what>".

## UI

The design's Limits card: a fourth row with **You** and the teammate's name.

## Protocol and RPCs

- `Teammate.approves_sessions: bool`, set through `team.update { approves_sessions }` by the app only.
- `team.permission { terminal, token, id, allow, message? }` → `{}`: the teammate's chat answers request `id`. A local method, proven as `team.answer`.

## Data and config

`team.json`: the teammate's `approves_sessions`. The requests handed over are kept in memory: after a restart the ones still waiting are handed over again, under new numbers. `team.json` keeps how many numbers were given (`requests_made`).

## Security considerations

This is the widest thing a teammate can be given, and the user chose it knowing that.

- With it on, no person stands between a session's agent and what it asks to do. The teammate is an agent too: text a session read (a web page, an issue, a file) can reach the teammate inside the request it is asked to judge, and try to talk it into allowing. The message marks the request as a session's, not the user's, and quotes it line by line, which lowers that risk and does not remove it.
- What the teammate allows is what it read: the message carries the request's exact input, never a summary or a cut, and the answer is bound to that one request: its number is never given twice, and at the answer the request waiting in the session must still read as the teammate was shown it. A request too long to show whole is never the teammate's to allow.
- So the setting is off by default, per teammate, set only from the Mac's app: not from a phone, not by a teammate, not by any other local process (`team.update` is the app's alone).
- A teammate answers only requests of its own sessions, only while the setting is on, only once each, and never with "always". It cannot answer a question meant for the user or approve a plan, so a session's mode is never raised this way.
- The answer goes through the same proof as the rest of a teammate's commands: a process that merely knows the secret is refused.
- Every answer is in the activity log the user reads, and the request stays visible in the session.
- The daily spend limit and the sessions limit (X132) still bound what a teammate that approves everything can cost.

## Out of scope

- Rules for what a teammate may allow (kinds of tools, paths).
- Setting it from the phone.
- Handing over questions and plans.

## Test plan

- Core (`moonlet-core/src/session.rs`): `team.rs` `a_request_is_shown_whole_to_the_teammate_that_approves_it_or_not_at_all`; `a_teammate_set_to_approve_answers_what_its_sessions_ask` (nothing handed while the user approves; a request handed once, with the message's words; not the user's own session's, nor a plan; another teammate, a wrong secret, an unknown number, the setting turned off and a session taken over refused; an allowed request leaving the session and noted).
- CLI (`moonlet-cli/tests/session_e2e.rs`): `a_teammate_allows_what_its_session_asks_from_its_chat` (the daemon's tick hands the request, the chat's own agent allows it with `moonlet team allow`, a process that is not that agent is refused).
- Daemon (`moonletd/tests/mobile.rs`): `a_phone_runs_the_team_but_does_not_widen_a_teammates_chat` (a phone's `team.update` does not set `approves_sessions`).
- Desktop (`apps/desktop/src/lib/team.test.ts`): "offers who approves what the teammate's sessions ask: you, or the teammate (X137)".
- e2e (`apps/desktop/e2e/specs/team.e2e.ts`): "hires a teammate, lists it under Team and opens its page" (picking the teammate in Limits saves it).
- Core (`moonlet-core/src/team.rs`): `the_numbers_of_handed_requests_go_on_after_a_restart`. A paused teammate answering nothing is in `a_teammate_set_to_approve_answers_what_its_sessions_ask`.
- Core (`moonlet-core/src/team.rs`): `an_answer_counts_only_for_the_request_that_was_shown`. A refusal ending the session's wait and being noted is in `a_teammate_set_to_approve_answers_what_its_sessions_ask`.
- Not covered by a test: the reason of `moonlet team deny` reaching the session's agent, a question (`AskUserQuestion`) staying the user's, a teammate at its daily limit being handed nothing or answering nothing, and a request handed over again after it did not reach the chat.

## Open questions

None.
