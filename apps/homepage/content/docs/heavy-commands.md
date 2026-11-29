---
title: Heavy commands
description: Send test suites and builds that agents run to a machine with a free slot, and follow each run as a job.
group: Mesh
order: 3
tags: [macOS or Linux, Claude Code]
---

## What a heavy command is

A heavy command, such as a test suite, is one you would rather run on a free machine. When an agent runs an approved heavy command, on any host of your account, moonlet keeps it on the session's own host while that host has a free slot, and otherwise sends it to another machine that has one. The output streams back, and the run's changes are back in the session before the agent sees the exit status.

> **Note:** Heavy commands are new and not yet tried widely between real machines. Expect rough edges.

## List them in the project config

A project lists its heavy commands in `.moonlet/config.toml`, in its main checkout. moonlet reads that copy for every session of the project; a list that only a session's worktree has is never routed, so an agent cannot add to it.

```toml
[heavy]
commands = ["pnpm test", "pnpm build"]
os = "any"
env = ["CI"]
outputs = ["coverage"]
rerun = ["pnpm test"]
```

| Key | Meaning |
|---|---|
| `commands` | Command prefixes of one or more words. |
| `os` | `"any"` (the default), `"macos"` or `"linux"`. Workers on another system are skipped. |
| `env` | Names of environment variables passed to the worker. No other variable crosses machines. |
| `outputs` | Ignored paths, such as `coverage`, brought back after a run. Up to 1 GiB. |
| `rerun` | Command prefixes that are safe to run again when the worker running one goes away mid-run. None by default. |

The **Heavy commands** section of **Settings › Projects › shop (studio-mini)** edits the same keys, except `rerun`, which you edit in the file. See [Project config](/docs/project-config) for the rest of the file.

## Approve the list

Nothing is routed until you approve it. In the **Heavy commands** section, each entry shows **Approved** or **Not approved**, and **Approve** approves the whole list.

- Approval covers the exact commands and `env` names. A changed entry or a new name needs approving again; removing one does not.
- Only the moonlet app and paired Macs approve, never an agent or a phone.
- **Approve** covers every host of your account: approved once, the list is approved everywhere.
- Your Claude Code `deny` and `ask` rules for `Bash` still apply.

An approved prefix allows any arguments, and a test run can execute code the agent wrote.

## Which Bash calls are routed

Bash calls of Claude Code agents are routed in sessions on any host of your account, from inside the session's worktree, in the foreground or in the background. Calls made in plan mode and Codex agents are not routed.

A call is routed when its command begins with an approved entry's words, and when the line around it is one moonlet can run unchanged elsewhere. Before the command, a line may have `cd <folder> &&` (a folder inside the worktree, without `..`), `timeout <n>`, and `NAME=value` for names listed in `env`. After it, it may have redirections such as `2>&1` or `> file` (a file in the worktree), and `| tail`, `| head` or `| grep` filters. Only the command runs on the other machine; the `cd`, `timeout`, redirections and filters stay in the agent's shell, around it. With the entries `pnpm test` and `cargo test`, and `CI` in `env`:

| Bash command | Routed |
|---|---|
| `pnpm test` | yes |
| `pnpm test src/cart.test.ts --run` | yes |
| `"pnpm" test` | yes |
| `cd web && pnpm test` | yes |
| `CI=1 pnpm test` | yes |
| `timeout 600 pnpm test` | yes |
| `pnpm test 2>&1 \| tail -n 50` | yes |
| `pnpm test > test.log 2>&1` | yes |
| `pnpm testing` | no: the words differ |
| `pnpm test && git status` | no: a second command |
| `cd .. && pnpm test` | no: `cd` takes a folder without `..` |
| `NODE_OPTIONS=--inspect pnpm test` | no: `NODE_OPTIONS` is not in `env` |
| `pnpm test > /tmp/out.txt` | no: the file is outside the worktree |
| `pnpm test $(cat files.txt)` | no: substitution |
| `pnpm test src/*.ts` | no: a glob |
| `pnpm test \| sh` | no: `sh` is not a filter moonlet runs |

When a line with an approved command stays where it is because of its form, the agent is told what form would be routed, the first time in a session for each reason, and the session's **Jobs** tab lists the line with the reason.

A call that is not routed runs where the agent is, as it would without moonlet.

## Where a command runs

The candidates are:

- the session's own host;
- the other hosts of your account with **Takes heavy commands from other hosts** on, in **Settings › Machines › Workers** or on each host's row in **Settings › Machines › Hosts**;
- cloud machines that are ready, see [Cloud workers](/docs/cloud-workers).

A tailnet host linked from this Mac, such as build-box, has its own switch, **Use for heavy commands**, under its row on the Hosts page. The first time you turn it on, a dialog asks for a pairing code from the central host. Get one with **Let another Mac connect** in moonlet on studio-mini, or `moonletd pair` there.

Each host has slots: how many heavy commands it runs side by side. The **Run at most** row sets them, from 1 to 64, and the default is 2. One slot suits a laptop on battery. A host has room when it has a free slot, whatever its load average. moonlet picks:

1. a ready cloud machine, when the session asked for the cloud (see [Cloud workers](/docs/cloud-workers));
2. the session's own host, while it has a free slot;
3. another host, the one with the smallest share of its slots in use first;
4. a ready cloud machine.

When every slot is taken, the command waits up to a minute for one to free, in the order commands came, then runs on the session's host anyway. **Run on studio-mini now** in the Jobs tab, with the session host's name, starts a waiting command on the session's host at once.

A worker runs each command in its own routing copy of the session, brought to exactly the session's files first. On a Mac, the first run asks once to run the project's setup there, with **Run setup**. A file that changed in the session during the run keeps the session's version, and the run's goes to `~/.moonlet/sync-leftovers/`.

**Settings › Machines › Workers** lists every host with its switch, its slots, its load, slots in use, round trip and running commands.

## The Jobs tab

Every routed command is a job of its session. In the chat, a routed Bash row shows a chip saying where it ran, such as **on macbook**. The output starts with the line `moonlet: running on macbook`.

The session's **Jobs** tab, after **Agents**, lists its jobs newest first. Each job shows its phases, its worker, what came back and its output, with a summary such as "457 tests passed" for common test runners. **Stop** ends a job and **Stop all** ends every one; changes made so far still come back. **↗** opens a job as a tab. The session's host keeps each session's last 50 jobs.

## When a worker goes away

If a worker disconnects or misses 3 pings during a run, the run is dropped, and its changes never reach the session. The command may have run in part on the worker, so moonlet does not run it again. The command exits with status 125 and the line "moonlet: macbook went away during the run. The command may have run in part there; it was not run again." The agent decides what to do next.

A command listed under `rerun`, such as a test run, runs again on the session's host from the same files instead. The output says "moonlet: macbook went away. Running again on studio-mini.", and the agent gets the second run's exit status. Only list commands that are safe to run twice, and safe to overlap with a run that is still stopping: never a deploy, a migration or a publish.

A worker that loses the session's host stops the command and every process it started. This happens when the link drops, when it connects again (the session's host has given the run up by then), or when the worker hears nothing from the central host for 25 seconds. A session's host that hears nothing from its central host for 25 seconds gives the run up too.

While a Mac runs a heavy command, for its own sessions or another host's, it does not go to sleep when idle. Closing the lid still puts it to sleep.

If the central host's daemon stops during a run, the command exits with status 125.
