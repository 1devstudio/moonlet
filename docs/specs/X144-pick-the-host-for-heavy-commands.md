# X144 — Picking the host for heavy commands: by load, or by name

- **Status:** draft
- **Priority / phase:** P1 · phase 4 (sessions across machines)
- **PRD refs:** none (new scope)
- **Related ADRs:** [0009](../adr/0009-central-host-workers-live-copies.md)
- **Depends on:** [X62](X62-routed-commands.md) (routed commands, picking a worker, lines moonlet routes), [X89](X89-every-host-runs-heavy-commands.md) (every member routes and runs heavy commands), [X63](X63-cloud-workers.md) (a session that asked for the cloud)
- **Changes:** X62's [Picking a worker](X62-routed-commands.md#picking-a-worker) order ("the session's own host" second, before every other host with room) and its line grammar (`NAME` must be a `[heavy] env` name); X89's order, which repeats X62's.

## Summary

On 2026-12-20 an agent in a session on a MacBook ran `pnpm check` and was told it could use the Mac mini. The run stayed on the MacBook, which was already overloaded, because under X62 the session's own host keeps every command while it has a free slot, however high its load. Nothing let the agent or the user send it to the Mac mini.

This spec changes two things:

1. **The session's host gives way when it is overloaded.** It keeps the command while it is not overloaded, as before: a run there needs no routing copy, fence or bringing back. When its load per core is 1.0 or more and another host with a free slot is clearly less loaded, the command goes there. Among other hosts, the least loaded with a free slot goes first.
2. **A command can name its host.** The agent writes `MOONLET_HOST="Mac mini" pnpm check`. That is how it acts on "run it on the Mac mini" from the user, too. The user can also choose a host for a whole session, or move a waiting job, in the app. A named host is only ever one that could take the command anyway: switched on for other hosts' commands, approved for the project and on the project's `os`. Naming a host never turns one on.

X62 stopped using the load average on 2026-11-19 because it says little about the next minute (load 14.0 at 75.5 % CPU idle, then 13.9 at 0.5 % idle 15 s later). This spec uses it only to compare hosts that all have a free slot. Slots stay the hard limit, and the cut-offs below are provisional until they are checked against real samples (Open questions).

## User journey

The account has the central host `studio-mini` (10 cores), `Alex's MacBook Pro` (10 cores) and `devbox` (Linux, 8 cores). Every host takes other hosts' heavy commands with 2 slots, and the user approved `shop`'s list, `pnpm check`. Session `fix-cart` is on the MacBook.

1. Four agent sessions are building on the MacBook, at a load of 31. `studio-mini` is at a load of 2. The agent in `fix-cart` runs `pnpm check`. The chat's Bash row shows the chip **on studio-mini**. In the Jobs tab, the job reads "Ran on studio-mini · less loaded than Alex's MacBook Pro (0.2 vs 3.1 per core)".
2. Later the MacBook is at a load of 3. `pnpm check` runs on the MacBook: a host under 1.0 per core keeps its own commands.
3. The user writes "run the checks on devbox". The agent runs `MOONLET_HOST=devbox pnpm check`. The chip reads **on devbox**, and the job reads "Ran on devbox · the agent chose it".
4. The user writes "use the Mac mini". The agent runs `MOONLET_HOST="Mac mini" pnpm check`, but no host has that name. The output starts with "moonlet: no host named Mac mini takes heavy commands for shop (studio-mini, Alex's MacBook Pro, devbox do). Picking one by load." and runs on studio-mini. The agent tells the user and uses `MOONLET_HOST=studio-mini` next time.
5. In the composer of a new session, the user sets **Heavy commands run on** to `studio-mini`. Every routed command of that session goes to studio-mini first, and the session row's Jobs tab header reads "Heavy commands run on studio-mini".
6. Both of studio-mini's slots are busy. A job of that session waits, "Waiting for a free slot on studio-mini (0:12)". The user picks **Run on ▾ › devbox** on the job, and it starts on devbox at once.

## Behaviour and acceptance criteria

### Picking by load

- [x] A candidate's **load per core** is its last `load` divided by its `cores` (at least 1), as `worker.status`, `worker.peers` and the worker pings already carry them. No new message is needed. (covered by `picks_as_in_the_load_table`)
- [x] A host is **overloaded** when its load per core is 1.0 or more.
- [x] The order, replacing X62's and X89's:
  1. the **chosen host**, when the command or its session names one (below);
  2. ready cloud machines, when the session asked for the cloud (X63);
  3. the session's own host, **unless** it is overloaded and another host with a free slot has a load per core under half of its own and under 1.0;
  4. other hosts with a free slot, by the lowest load per core, then the lowest share of their slots in use, then the lowest round trip, then worker id;
  5. ready cloud machines, by the lowest share of their slots in use.

  A host passed over in step 3 still comes before full hosts: when every other host is full, the session's host takes the command while it has a free slot. Full hosts come last in the order, as now, and the line ([X62](X62-routed-commands.md#picking-a-worker)) still decides which free slot goes to which waiting command. (core `picks_as_in_the_load_table`)
- [x] Worked examples, for a session on the MacBook (load / cores, slots used of 2):

  | Machines | Runs on | Why |
  |---|---|---|
  | MacBook 31/10 (1), studio-mini 2/10 (0) | studio-mini | MacBook overloaded (3.1); 0.2 is under 1.55 and under 1.0 |
  | MacBook 3/10 (0), studio-mini 0.5/10 (0) | MacBook | MacBook not overloaded (0.3) |
  | MacBook 8/10 (0), studio-mini 6/10 (0) | MacBook | MacBook not overloaded (0.8) |
  | MacBook 31/10 (0), studio-mini 12/10 (0) | MacBook | studio-mini at 1.2 is not under 1.0 |
  | MacBook 12/10 (0), studio-mini 7/10 (0) | MacBook | 0.7 is not under half of 1.2 |
  | MacBook 31/10 (0), studio-mini 2/10 (2), devbox 1/8 (0) | devbox | studio-mini full; devbox 0.125 |
  | MacBook 31/10 (0), studio-mini 0.4/10 (1), devbox 0.2/8 (0) | devbox | 0.025 before 0.04 |
  | MacBook 31/10 (2), studio-mini 20/10 (0) | studio-mini | MacBook full: any host with room, as before |
  | MacBook 31/10 (1), studio-mini 20/10 (2), devbox 15/8 (2) | MacBook | every other host full |

  (core `picks_as_in_the_load_table`. The daemon tests run every host on one machine at one load, so they cannot set loads apart; the daemon passes each host's load to this order unchanged.)
- [x] A host that has not said its load ranks after every host with a known load in step 4, and never makes the session's host give way in step 3. (core `a_host_with_no_known_load_never_takes_the_session_hosts_command`)
- [ ] A linked worker whose last ping is older than 30 s counts as having no known load.
- [ ] Later: a member reached through the central host (`worker.peers`) that has not said its load yet arrives as load 0, since `WorkerStatus.load` has no "unknown"; carrying the unknown needs a protocol change that older hosts can read.
- [ ] When the session's host gives way, the job keeps why: "less loaded than Alex's MacBook Pro (0.2 vs 3.1 per core)". The Jobs tab shows it under the job's host, and `moonlet exec`'s first line stays `moonlet: running on studio-mini`. (`a_job_sent_away_by_load_says_why`)

### Naming the host in the command

- [x] In a routed line ([X62](X62-routed-commands.md#lines-moonlet-routes)), an assignment `MOONLET_HOST=VALUE` may stand with the line's other assignments, in either form (`MOONLET_HOST=devbox pnpm check`, `env MOONLET_HOST=devbox pnpm check`). It needs no `[heavy] env` entry. It never reaches the command, on any host: moonlet reads it and drops it. Quotes work as for any word (`MOONLET_HOST="Alex's MacBook Pro"`), and `$` and `` ` `` are refused as anywhere else. (core `wrapped_lines_parse_into_the_command_and_what_runs_around_it`; `a_wrapped_line_routes_with_what_runs_around_its_command`)
- [x] `VALUE` names a host by its name as the Workers page shows it, or by its worker id, compared without regard to case and to runs of spaces. `this` or the session host's name means the session's host; `any` means no choice, as without it. (`a_named_host_runs_the_command`)
- [x] A command alone with `MOONLET_HOST=…` before it is routed as a line. `exec.route` answers with `--on <VALUE>` in `line.args`, the value as written, and `moonlet exec --on <VALUE>` sends it in `exec.run` as `on`. The session's host matches it to a host when the run starts. (`a_wrapped_line_routes_with_what_runs_around_its_command`, `a_named_host_runs_the_command`)
- [x] A line that is not routed for another reason (not heavy, not approved, a deny rule, its form) runs as before, `MOONLET_HOST` and all: the shell sets a variable nothing reads. When the line has an approved heavy command and stays here because of its form, X62's note is unchanged.
- [x] **A named host that can take the command** is tried first, before the cloud and the session's host. With a free slot it runs the command, making its routing copy first when it has none, as any host does. (`a_named_host_runs_the_command`)
- [x] **A named host that is full** — as its last ping says, or because it refused the start with `busy` — keeps the command waiting for its own free slot, "moonlet: devbox 2 of 2 in use. Waiting for a free slot, up to 1:00 (0:00)", up to X62's one minute. Then the command is placed as if no host were named, with "moonlet: devbox had no free slot for 1:00. Picking one by load.", and a command placed that way after its minute runs on the session's host at once when no other host has room. (`a_named_host_that_is_full_waits_then_picks_by_load`)
- [x] **A named host that cannot take the command** does not get it, and the command is placed as if no host were named, with one line first saying why:
  - a value that names no candidate (no such host, or one that does not take other hosts' heavy commands, runs another `os` or cannot be reached): `moonlet: no host named <VALUE> takes heavy commands for shop (<the names of those that do, the session's host first> do). Picking one by load.`;
  - a host that refuses it when the start comes: `moonlet: devbox refused it (<X62's refusal text>). Picking one by load.`

  The agent reads the line in the output and can tell the user. (`a_named_host_runs_the_command`, `a_named_host_that_refuses_is_named_in_a_line_and_the_command_runs_elsewhere`)
- [ ] Later: a session that asked for the cloud (X63), whose named host gave way, waits for its cloud machine as a command naming no host does. For now it is placed by load, ready cloud machines first.
- [x] A named host that goes away mid-run follows X62: rerun only for `rerun` entries, and then by the order without a named host.
- [ ] The job keeps the choice: "the agent chose it" for a line's `MOONLET_HOST`, "the session runs heavy commands on studio-mini" for the session's choice, "you moved it" for **Run on**. (`a_named_host_runs_the_command`)

### Choosing the host for a session

- [x] A session has an optional **host for heavy commands**, `null` by default: a worker id, a host's name, or `this` for the session's own. It is set in the Jobs tab's header (**Heavy commands run on**) with `session.set_heavy_host {session, host}`, and `session.list` shows it as `heavy_host`. The Jobs tab shows once the session has a job; before that, the composer's picker (later) is where it is chosen. For a session on another member, the call is passed on to that member, for that session only (X72). (`a_sessions_host_takes_its_commands`, `a_request_passed_on_reaches_only_its_sessions_chats_and_worktree`)
- [x] A session's host for heavy commands is the chosen host for each of its routed commands that names none. A line's `MOONLET_HOST` wins over it, so the agent can still send one command elsewhere. It is tried, waits and falls back exactly as a named host. (`a_sessions_host_takes_its_commands`)
- [x] The picker lists "Any free host", the session's own host, then the members that take other hosts' heavy commands, from the session's host's `worker.settings`. A host chosen earlier that no longer takes them stays shown, marked "does not take heavy commands now", and commands fall back as above. Whether a listed host approved the project or runs its `os` is checked when a command runs. (Vitest `heavyHost.test.ts`)
- [x] Only the app, a paired desktop and the phone set it: each is the user. The `moonlet` CLI is refused with `forbidden`, so an agent chooses per command, in the line, where the user sees it in the chat. (`only_an_app_sets_a_sessions_heavy_host`)
- [x] The choice is kept with the session in `state.json`. A session that moves to another member (X73), and a session made from another, start with none, as they do for **Run heavy commands in the cloud**: `this` would name another host there.
- [ ] Later: the same picker in the composer, for a new session.

### Moving a waiting job

- [x] A job waiting for a slot offers **Run on…** next to **Run on <session host> now**, listing the other hosts of the picker. `job.run_on {job, host}` makes the job's chosen host that host and places it again, waiting up to a minute from then: it starts there when the host has a free slot, and otherwise waits for that host. Its output says "moonlet: moved to <host>, as asked from the Jobs panel". A job waiting for a cloud machine (X63) is not moved. Callers are those `job.run_here` allows. (`a_waiting_job_moved_to_another_host_starts_there`)

### Telling agents

- [x] The bundled `moonlet` skill (`crates/moonlet-core/src/skill/SKILL.md`) gets a short section, and its description a trigger: heavy commands go to a free host on their own; to run one on a given host, put `MOONLET_HOST=<name>` before it; a name no host has gets a line listing those that work. (Documentation; no test.)

## UI

- **Jobs tab header:** "Heavy commands run on [Any free host ▾]", above the session's jobs. The menu lists "Any free host", the session's host and the members that take other hosts' heavy commands.
- **Composer (later):** the same menu under **Run heavy commands in the cloud**.
- **Job row and detail:** where it ran and why: "less loaded than …", "the agent chose it", "the session runs heavy commands on …", "you moved it", "devbox had no free slot for a minute, so picked by load".
- **Waiting job:** **Run on…** beside **Run on <session host> now** and **Stop**, for a job waiting for a slot.
- Screenshot the composer and the Jobs tab with `apps/desktop/e2e/snap.ts` before this is done.

## Protocol and RPCs

- `exec.route`: a line's `MOONLET_HOST` comes back as `--on <VALUE>` in `line.args`, as written, so the session's host matches it, or says why not, at run time, where the agent reads it.
- `exec.run`: new optional field `on: string`. An older daemon ignores the field and places the command as before. A newer hook asking an older daemon gets `MOONLET_HOST` refused as an env name not in `[heavy] env`, so the line stays here, as today.
- `moonlet exec`: new option `--on <host>`.
- `session.set_heavy_host {session, host: string | null}`: new, app, paired desktop and phone only.
- `job.run_on {job, host}`: new.
- Job: new fields `chosen: {host, by: "agent" | "session" | "user"} | null` and `placed: string | null`, the "why" line the Jobs tab shows.
- Session: new field `heavy_host: string | null`.

## Data and config

- `state.json`: the session's `heavy_host`.
- No new `.moonlet/config.toml` keys. `MOONLET_HOST` is reserved: a project that lists it in `[heavy] env` gets nothing more, since moonlet never passes it on.

## Security considerations

- Naming a host widens nothing. Only hosts that are already candidates under X89 can be chosen: heavy commands on, the project's list approved, the project's `os`, reachable. A host's slots, its approval checks and its own `not_approved` refusal are unchanged, so an agent cannot make a host run more, or other, commands than it already would.
- The agent chooses per command, in text the user sees in the chat's Bash row. Only the app, a paired desktop and the phone set a session's choice.
- A line's `MOONLET_HOST` value is an untrusted string. In output lines it is quoted, its control characters dropped and it is cut to 64 characters.
- `MOONLET_HOST` is never passed to the command, so a project cannot use it to send a value to a worker.

## Out of scope

- Choosing a host for commands that are not heavy commands, or for a session's agent itself.
- Ranking by CPU idle or memory pressure (X62 found them no better).
- Naming several hosts, or a host to avoid.
- Codex sessions, which are not routed yet (X62).

## Test plan

- Core (`crates/moonlet-core/src/heavy.rs`): `picks_as_in_the_load_table` with every row above as literals, `a_host_with_no_known_load_never_takes_the_session_hosts_command`, `wrapped_lines_parse_into_the_command_and_what_runs_around_it` (its `MOONLET_HOST` rows). X62's `picks_as_in_the_order_table` and X89's `picks_as_in_the_mesh_order_table` rows whose results change are updated with this spec as their source.
- Daemon (`crates/moonletd/tests/exec.rs`, `tests/mesh.rs`): the daemon tests named in the criteria.
- Desktop: `apps/desktop/src/lib/heavyHost.test.ts` for the picker's list and the job's "why" text.
- E2E: none new. Routing runs between machines, which the e2e suite does not have.
- Manual: two real Macs, one loaded with builds, before the cut-offs leave draft.

## Open questions

- **The cut-offs (1.0 per core, half, under 1.0) are a first guess.** Before this spec is approved, sample load and CPU idle on the user's MacBook and Mac mini for 30 minutes during normal agent work, as X62 did, and check that the table's results match where a run actually finishes sooner.
- Should a session's own host that gives way by load print a `moonlet:` line, so the agent knows why its command ran elsewhere? The job keeps why either way.
