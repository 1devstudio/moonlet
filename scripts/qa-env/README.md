# QA environment

One command brings up a test environment for a manual QA round, and one takes it down. Everything runs from one scratch run folder, under `env -i`, so a round never touches the real `~/.moonlet`, the real daemon, another session's daemon or the real Claude.

```sh
scripts/qa-env/qa-env.sh up --seed scripts/qa-env/seed.example.json
scripts/qa-env/qa-env.sh status --root <run folder>         # what runs, and whether up finished, failed (why) or stopped
scripts/qa-env/qa-env.sh check --root <run folder>          # up's checks again, on what runs now
scripts/qa-env/qa-env.sh down --root <run folder>            # keeps the folder for review
scripts/qa-env/qa-env.sh down --root <run folder> --purge    # and removes it
```

`up` prints the run folder; `. <run folder>/env.sh` sets `QA_ROOT`, after which `status` and `down` need no `--root`. `down` is safe to run twice. `qa-env.sh --help` lists every option.

Node 24, pnpm and cargo must be on `PATH` (or give `--node`). The phones need Playwright's WebKit once: `pnpm install`, then `pnpm exec playwright-core install webkit`.

## What `up` does

1. **Refuses** a run folder that is, holds or lies in `~/.moonlet` or the calling session's `MOONLET_HOME`, even through a link; one under `/tmp/san3-qa`; one that is not empty; and any port it needs that is busy.
2. **Builds** in the checkout under test (`--worktree`, default this one): `pnpm install --frozen-lockfile`, `pnpm e2e:build` (the app, `moonletd` and `moonlet`, all in `target/e2e`), and the phone bridge (`bridge/main.rs`, on that checkout's crates, in `target/qa-bridge`). `--compare <commit>` also builds that commit's `moonletd` to `<run>/compare/moonletd`; `restart-daemon --daemon <run>/compare/moonletd` runs it on the same home. `--no-build` skips all of it.
3. **Scratch homes:** `<run>/h` is `MOONLET_HOME`, `<run>/uh` is `HOME`, and `h/mobile.json` starts with phone access off (`--mobile-port` fixes its port).
4. **Claude:** `<run>/bin-stub/claude` is first on `PATH`, and the scratch `.zprofile`, `.zshrc` and `.profile` put it first in the daemon's login shell too (the daemon and the app run `claude auth status` and usage probes from there). It logs its arguments to `<run>/claude-stub.log`, says `QA stub: no Claude in this run` and exits 1. `--real-claude <path>` puts a logging wrapper of the real one there instead: real `claude -p` runs write transcripts to the real `~/.claude/projects` and cost money. Every launch, stub or real, is recorded in `<run>/claude-launches.log` (`=== <time> STUB|REAL pid …`).
   **Before the daemon or the app starts** (and before `restart-daemon`), `up` runs `<bin>/claude` and refuses to go on unless it says the stub's line and exits 1 (with `--real-claude`: unless the wrapper is there), and unless the daemon's login shell finds that same `claude`. `qa-env.sh check-claude` runs the same check on a run. The daemon and the app get the same `PATH`.
5. **Listener** on `127.0.0.1:8799`: answers 204 and logs every request to `logs/listener.log`. Seed URLs point at it, so a link that escapes a stub shows up there. An hourly local prober's `GET /` is not ours.
6. **Daemon:** the checkout's `target/e2e/debug/moonletd` with only `HOME`, `USER`, `LOGNAME`, `SHELL`, `TMPDIR`, `LANG`, `PATH=<bin>:/usr/bin:/bin:/usr/sbin:/sbin`, `MOONLET_HOME`, `MOONLET_SOCK=<run>/h/run/d.sock`, `MOONLET_BIN_DIR`, `MOONLET_TEST_APP_EXE=<node>` (so `rpc.mjs` connects as the app), `MOONLET_TAILSCALE=/nonexistent/tailscale`, `MOONLET_MOBILE_ADDRS=127.0.0.1`, `GIT_ALLOW_PROTOCOL=file` and `RUST_LOG=info`, plus `--tz` and every `MOONLET_TEST_*` set when `up` runs (such as `MOONLET_TEST_TEAM_WATCH_MS`). Ready when `workspace.list` answers.
7. **Seed** (`--seed`), before the app starts: fixture repos in `<run>/proj`, then per workspace `workspace.create`, a section with the projects, `team.hire`, `session.create` for each of its `sessions`, and wiki pages written only under `<run>/h/team/.shared/<workspace>/wiki`. `{{listener}}` in a page is the listener's URL; any other URL, in any page, binary ones too, fails the seed (`not the listener: []`). The ids go to `<run>/ids.sh` (`A=<workspace>`, `SA=<its section>`, `M=<teammate>`, `CC=<session>`…). See `seed.example.json`:
   - a page is a string, `{ "text", "age_days" }`, or `{ "base64", "age_days" }` for bytes as they are, such as a page that is not UTF-8 text;
   - a session is `{ "key", "project", … }`: `project` names one of the workspace's projects, and the rest (`name`, `branch`, `agent`, `prompt`…) goes to `session.create` as it is. A session's agent runs the Claude stub.
8. **Desktop app** (`--no-app` for none), only from a checkout with the X12 background fix (`d3ae627bc`, PR #810; main has it): the e2e app of an older one would come to the front, so `up` says so and skips it. The front-app watcher starts first and matches the app by its pid only; if the app is ever in front, it ends the WebDriver session and kills that pid. Each line of `logs/front.log` also says whether the screen is locked (`locked=true|false|?`, from `ioreg`), so a run on a locked screen is visible. The app gets WebDriver on `127.0.0.1:4564` and the opener stub (`desktop/hook.mjs`); `desktop/stubtest.mjs` must pass and `document.hasFocus()` must be false before anything else. The stub lives in the page: run `stubtest.mjs` again after any reload. One "rejecting connection from foreign peer … NotConnected" WARN per launch is not ours.
9. **Phones** (`--phones N`, default 1; `--no-phones`): Vite serves `apps/mobile` on `127.0.0.1:1441`, `phone/phone-server.mjs` runs headless WebKit phones (one bridge each) with a control port on `127.0.0.1:4590`. Phone access is turned on, each phone pairs through the Pair screen with a `mobile.pair_start` link, `mobile.status` must show all of them connected, and each phone's opener stub must pass.
10. **Checks:** `ps eww` of every pid (its `HOME`, `MOONLET_HOME`, `MOONLET_SOCK`, `PATH`; the daemon's and the app's `PATH` must match), `lsof` showing only `127.0.0.1` listeners, the Claude stub as the daemon's login shell finds it, no `REAL` launch in `claude-launches.log`, and whether the checkout is clean.

## What `down` does

In this order: revokes each paired device (each must answer `true`), turns phone access off and shows the status; stops the phone server with its bridges and WebKit, then Vite; ends the WebDriver session, stops the app, then the watcher; stops the daemon only if `ps eww` shows this run's `MOONLET_HOME`; stops the listener. Each process is stopped by the pid `up` saved, and only after `ps eww` shows it belongs to this run (its `HOME`, or for `/bin/bash`, which hides its environment, the run folder on its command line). A pid that is not this run's is left alone. Nothing is matched by name. Then it checks that the run's ports are free, that no process still has the run's `HOME`, and whether the checkout is clean. It exits 1 (`down: incomplete`) when a revoke did not answer `true`, a port is still busy or a process still has the run's `HOME`.

## The run folder

| Path | What |
|---|---|
| `env.sh` | `QA_ROOT`, `QA_H`, `QA_UH`, `QA_SOCK`, `QA_E`, `QA_NODE`, the ports. Source it before the helpers. |
| `r` | `r call <method> [json]`, `r chat <id> <text>`: `rpc.mjs` on this daemon |
| `pids/*.pid`, `ports.txt` | what `up` started and the ports it listened on; `down` reads them |
| `up.status` | `up`'s result: running (its pid), done, or FAILED and why; `status` shows it |
| `logs/` | builds, daemon, app, listener, Vite, phone server and bridges, `front.log`, `focus.log` |
| `ids.sh`, `ids.json`, `phones.txt` | seeded ids, paired phones (`p1 <device id>`) |
| `shots/` | screenshots (`wd.shot`, pairing) |
| `phone-token` | the phone server's per-run token (0600): its `POST /run` runs code, so it refuses any request without it, and any from a web page |
| `claude-launches.log` | every claude launch (`STUB` or `REAL`), with its arguments; `claude-stub.log` has the stub's alone |

## Driving the run

```sh
. <run>/env.sh
$QA_ROOT/r call team.list
node scripts/qa-env/desktop/stubtest.mjs        # after any reload of the app's page
node scripts/qa-env/desktop/guard.mjs step-3    # hasFocus must stay false
node scripts/qa-env/phone/phone.mjs run p1 'return await page.title()'
```

`desktop/wd.mjs` is a small W3C WebDriver client for the app (`session`, `click`, `ex`, `shot`…); import it with `guard.mjs` in a step script.
