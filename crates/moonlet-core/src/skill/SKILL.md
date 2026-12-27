---
name: moonlet
description: "Read the output of the user's terminal tabs in this moonlet session (a failed command, a test run, a server log), hand off work in another project to a new moonlet session, save a plan you write as an artifact, use a plan or design made in another session, change or hire the workspace's teammates, set up a routine, and run a heavy command on a given machine. Use when the user mentions a terminal, a command that failed, or output you cannot see; when the task needs changes in a repository other than the current one; to follow, archive or restore a session you opened; when the user asks for a plan or an implementation plan, in Plan mode or not; when the user points you at a plan or design from another session; when the user asks to change a teammate's settings or profile, or to hire a teammate; when the user asks for a routine, or for something every day or on a task or PR event; or when the user asks to run a test suite, a build or another heavy command on a given machine. Requires MOONLET_SOCK."
---

<!-- Installed by moonlet (`moonlet hooks install`); reinstalling overwrites this file. -->

# moonlet

moonlet runs each task as a **session**: its own git worktree and branch in a project, with an agent in it. The user sees every session in the moonlet sidebar and can take any of them over.

Check that you run inside moonlet before anything else:

```bash
test -n "${MOONLET_SOCK:-}" && test -x "${MOONLET_BIN:-}"
```

If the check fails, tell the user moonlet is not available here and stop.

## Read the user's terminals

The user runs commands in terminal tabs of this session that you cannot see. When they mention a terminal, a command that failed, a test run or a server log, read it instead of asking them to paste it:

1. List the tabs of your session:

   ```bash
   "$MOONLET_BIN" term ls
   ```

   It prints each tab's id, kind (`shell`, `run`, `setup`), status, the last command's exit code (`LAST`) and title. Pick the tab that fits, such as the one whose last command failed, or the `run` tab for a server log. If several fit, ask the user which one.

2. Read it:

   ```bash
   "$MOONLET_BIN" term read <id>
   ```

   This prints the last command the shell ran (`$ <command>`) and its output; `--lines N` prints the tab's last N lines instead, and `--json` adds the exit code. moonlet first shows the user exactly this text and asks them to allow it, so the command waits for their answer for up to 5 minutes. Run it with a tool timeout of at least 6 minutes (Claude Code: `timeout: 360000`), and tell the user you asked to read the terminal.

If the user declines (`the user declined to share terminal <id>`), do not ask again on your own and do not read the tab another way; work with what they tell you. Never type into their terminal to reproduce the output.

## Hand off work in another project

Keep your edits inside your own worktree. When the task needs a change in another project, open a session there and let its agent make the change:

1. List the projects moonlet knows:

   ```bash
   "$MOONLET_BIN" project ls
   ```

   If the project is missing, ask the user to add it in moonlet.

2. Open the session with a **self-contained prompt**. The other agent starts with none of your context, so the prompt carries the goal, the reason, and where the related work lives (your branch, PR, the files or API it must match):

   ```bash
   "$MOONLET_BIN" session new <project> "<prompt>"
   ```

   It prints the new session as JSON; keep its `id`. The session starts an agent with the prompt: the project's default agent, otherwise one like you, with your model and effort. It starts in your permission mode; `--mode` may only pick a stricter one. Other options: `--name`, `--branch`, `--from`, `--agent`, `--model`, `--effort`. Leave `--branch` out unless the user names a new branch: moonlet then names it with the project's or the user's branch prefix. A `--branch` name gets no prefix, and `-2`… if it is taken.

   Never start an agent in the session yourself, with `moonlet agent start` or otherwise: moonlet does not count it as the session's agent, so you cannot follow it. If the JSON shows no `agent`, tell the user.

3. Tell the user which session you opened and why.

## Follow a session

```bash
"$MOONLET_BIN" session wait <id> --timeout 600   # prints done, idle, blocked or error
"$MOONLET_BIN" session read <id>                 # its last reply, and approvals it waits for
"$MOONLET_BIN" session send <id> "<message>"     # a follow-up message
"$MOONLET_BIN" session ls                        # every live session, with its parent
"$MOONLET_BIN" session archive <id>              # archive a session that is done
"$MOONLET_BIN" session ls --archived             # archived sessions
"$MOONLET_BIN" session restore <id>              # bring an archived session back
```

`blocked` means the agent waits for the user to approve something: tell the user, and leave the decision to them. A timeout does not mean the message was lost; read the session before sending anything again.

Archive a session once its work is merged or no longer needed, or when the user asks you to. Its folder goes as the user's Git settings say, and its branch stays, so the user can restore it. moonlet refuses your own session, a session whose agent is still working, and one whose work is only in its folder (uncommitted files, commits not on origin). On a refusal, tell the user what it said and leave that session to them.

Restore an archived session when its work needs to continue, or when the user asks you to. Its folder, branch and tabs come back and its agents continue, as Restore in moonlet does. Find its id with `session ls --archived`.

## Save the plans you write

When the user asks for a plan, such as an implementation plan, a migration plan or a design for a change, keep it as a moonlet **artifact**, not in `/tmp` or a `tmp/` folder. The user then finds it under Artifacts, edits it there, and attaches it to other sessions.

1. Write the plan as one markdown file, its first line a `#` heading.
2. Save it:

   ```bash
   "$MOONLET_BIN" artifact save <file> --name <name>
   ```

   `<name>` is short, such as the issue key (`shop-142`); without `--name` the file's name is used. Pass `-` as the file to read stdin; `--name` is then required. It prints `{"id": "plan:…", "version": n}`, and `version` is `null` when the text did not change.
3. Tell the user the plan is saved as an artifact, with its id. Summarise it in your reply rather than pointing at a file path.

When you change the plan, save it again under the same name: it becomes the artifact's next version. Use a new name only for a separate plan.

In Plan mode too: write your plan file, save it with `artifact save <plan file>` and no `--name`, then call `ExitPlanMode` with the same text. moonlet keys the plans `ExitPlanMode` proposes by the plan file's name, so both land on one artifact, and the user's answer is added to the version you saved. Saving writes only to moonlet's store, not to the project. If Plan mode refuses the save or asks the user for it, skip it: `ExitPlanMode` saves the plan to the same artifact.

## Use a plan or design from another session

The plans agents propose and the designs made in moonlet are **artifacts**, listed for the whole workspace. Each one changes only in its home (the session that made it, or Design mode); you read it.

```bash
"$MOONLET_BIN" artifact ls                           # the workspace's plans and designs, as JSON
"$MOONLET_BIN" artifact ls --kind plan               # only plans (or --kind design)
"$MOONLET_BIN" artifact ls --search "<words>"        # by name, or by a plan's text
"$MOONLET_BIN" artifact show <id>                    # a plan's latest text; a design's record as JSON
"$MOONLET_BIN" artifact attach <id>                  # refer this session to it
```

Outside a session's terminal, add `--workspace <id>` to `ls` and `show`. Each artifact in `ls` has `id` (`plan:…` or `design:…`), `kind`, `name`, `home` (`workspace`, and `session` or `project` when it has one), `updated_at` (ms) and `used_by` (the other sessions that refer to it).

`attach` prints JSON with `folder`, the read-only copy, and `line`, the line naming it. The copy always holds the artifact's latest version; read the plan or the design's pages there, and never edit it there: moonlet writes it over from its home. When it changes, your next message starts by saying so.

## Change or hire teammates

Teammates are the workspace's long-lived agents (a CTO, a QA…). When the user asks you to change one's settings or to hire one, do it for them:

```bash
"$MOONLET_BIN" team show <name>                       # its profile as JSON
"$MOONLET_BIN" team set <name> --role "QA lead" --chat-mode auto --projects api,web
"$MOONLET_BIN" team hire <name> --role QA --projects api
```

`team set --help` lists every setting; each one given replaces the old value (for routines, see below). The color, model, effort, reports-to and pausing change at once. The name, role, instructions, routines and resuming change at once too, unless the teammate already does much unasked (Auto modes, write folders, connectors and the like): then they wait for the user. A change that widens what a teammate may reach or spend (its projects, modes, write folders, connectors, Board changes, approving its sessions, limits, changing teammates) waits for the user to allow it in moonlet, and so does every hire. The command prints what waits: tell the user it waits for them in moonlet, and do not run it again.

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

## Run a heavy command on a given machine

A project's approved heavy commands (its `.moonlet/config.toml` `[heavy] commands`) already run on whichever machine has a free slot: the session's own one, unless it is overloaded and another is clearly less loaded. The first output line names the machine: `moonlet: running on <host>`.

To run one on a given machine, because the user asked or because you have a reason, put `MOONLET_HOST=<name>` before the command:

```bash
MOONLET_HOST=studio-mini pnpm check > check.log 2>&1
MOONLET_HOST="Alex's MacBook Pro" cargo test
```

The name is the host's name as moonlet's Workers page shows it, in any case. The command never sees the variable. When that host cannot take the command, a `moonlet:` line says why and the command runs on another machine: a name no host has lists the names that work. Tell the user which machine it ran on. Do not put `MOONLET_HOST` on commands that are not heavy commands: it does nothing there.
