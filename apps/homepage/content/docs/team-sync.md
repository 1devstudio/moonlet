---
title: Team sync
description: Keep a workspace's teammates the same on every host of your account, see where each one runs, and move it to another Mac.
group: Mesh
order: 7
tags: [Off by default]
---

## What the sync does

Without team sync, each host keeps its own teammates. With it, every linked host of your account lists the same teammates for a workspace, with the same profiles, routines, `TEAM.md` and teammate folders. You can hire, edit, pause or let go of a teammate from any host, and the change reaches the others. A host that was offline catches up when it links again.

A teammate's chat still runs on one host at a time: its **home**. The other hosts list the teammate and its memory, and say "Runs on studio-mini" where its chat would start.

Team sync is not the wiki's sync. Turning on [team wiki sync](/docs/team-wiki) never turns this on, and the other way round.

## Turn it on or off

1. On your central host, open **Settings › Workspaces** and pick the workspace.
2. Under **Team**, turn on **Sync the team between hosts** and confirm.

The confirmation says what you are agreeing to: what a teammate wrote into its folder, pasted secrets included, then reaches every Mac. Each workspace has its own switch. Only the central host can change it: on another host the switch shows how it stands, and **Open on studio-mini** takes you to the central host's settings when your app is connected to it.

When you turn it on, each host adds its own teammates of the workspace to the account, once, with itself as their home. Two teammates with the same name in one workspace are both kept and marked "Two teammates are called Wren: let one go". Nothing is renamed for you. Chats that were running on a host stop for a moment, until the central host has confirmed each home. A stopped chat starts again when its page is open.

When you turn it off, each host keeps the teammates it is the home of, as its own again. The other teammates are no longer listed there, and their folders stay on disk.

> **Note:** Update the central host first. A central host from before team sync never confirms a home, so on updated Macs every teammate of a synced team runs nowhere until the central host is updated. A Mac that has not been updated keeps its own teammates and never writes them to the account.

## What syncs and what stays on each Mac

These are the account's, the same on every host:

- A teammate's name, role, instructions, colour, model, effort, who it reports to, and when it was hired.
- Its projects, matched between hosts by project identity, not by folder. A project a host doesn't have is left out there. A project with no first commit can't be given to a synced teammate: give it every project, or commit first.
- What it may reach and spend: chat mode, connectors, Board changes, approving its sessions, editing the team, and its limits.
- Pausing, and letting go.
- Its routines, one record each, so two hosts editing two routines of one teammate keep both.
- The workspace's `TEAM.md` and each teammate's memory, notes and plans (see below).

These stay on each Mac:

- The teammate's secret.
- Its write folders, which are paths on one Mac. They are set on its home.
- Its chat, its asks, its activity, its queue and its spend.
- When each routine last ran.

Who may change what:

- Name, role, instructions, routines, a pause and a let-go can be changed from any host.
- Access (projects, modes, connectors, limits and the like) and a resume are changed on the teammate's home or on the central host. From another host they are refused, with nothing of the edit saved.
- Write folders and today's limit are set on the home alone.

## A teammate's home

A teammate's home is the host that runs its chat, its routines, its queued sessions and its nightly pass. The host that hires a teammate claims to be its home, and the central host confirms the first claim. Until then the teammate runs nowhere, and the hosts say "Waiting for the central host". When two hosts claim the same teammate at once, the hosts say "Two hosts claim Wren: choose its home on the central host".

A host that is not the home refuses to start the chat, and refuses a teammate's ask to it, with "Wren runs on studio-mini". If the home is offline, the others say "Runs on studio-mini, offline since 09:14", or "asleep since". Nothing is started in its place, and the teammate's memory can still be read everywhere.

### Move a home

A home moves only when you choose, and only through the central host.

1. On the host that should run the teammate, open the teammate's page. Where its chat would start, choose **Move here**. It shows when your app is connected to the central host.
2. If the old home is offline, the answer says so: it may still run the teammate until it next links. When it does, its chat there stops at once.
3. On the new home, a card under the chat says "Confirm what Wren may reach on this Mac". It lists the projects it has there and how many it can't reach, and its connectors, and says "Write folders: none. They start empty on a new home." Choose **Confirm**, or **Change in Profile** first. Only that Mac's own app can confirm, not another Mac's or the phone.

The teammate's chat, routines and night wait on the new home until you confirm. What the old home had set for its projects, connectors and limits stays in force, and from then on only the new home and the central host can change it.

## The teammate's folder

With team sync on, each teammate's folder goes round the hosts through the central host. Only these files go:

- `TEAM.md` and its history.
- In each teammate's folder: `memory/MEMORY.md`, the day logs in `memory/log/`, `memory/notes/`, `notes/`, `plans/` and the nightly copies of `MEMORY.md`.

Only a file of plain text (`.md` or `.txt`) goes, and nothing over 1 MiB. A teammate's files are written on its home, so another host's edit of them is kept back. `MEMORY.md` and `TEAM.md` are the exceptions: you can edit them on any host.

If `MEMORY.md` or `TEAM.md` is changed on two hosts before either has the other's change, moonlet keeps the later one and sets the other aside in the teammate's `conflicts/` folder (for `TEAM.md`, the workspace's shared one). A line at the top of the file says so. The teammate's next chat is told where the other version is, to merge what it wants and then delete the line. The row shows "MEMORY.md was changed on two hosts: the other version waits to be merged".

Day logs from the last 90 days sync, and lines from two hosts are both kept. A line deleted on one host comes back from the others, so a secret written into a day log goes only with a purge.

### Not synced

A file the folder keeps and never sends is listed under **Not synced** on the teammate's **Memory** tab, on that host:

- a day log older than 90 days;
- a file name that isn't ASCII, with any hidden characters in it written out;
- anything else off the list above, such as dot-files and agent files (`CLAUDE.md`, `.claude/`, `.mcp.json`), links and executable files.

Agent files never leave a Mac, so no host's settings, hooks or MCP servers can be planted through the sync.

### Nightly work

The central host does the night for the whole workspace: it keeps the night's copy of each `MEMORY.md`, reads the `TEAM:` lines of every teammate's log of the day before, rebuilds `TEAM.md` and keeps its history. The other hosts do none of this, and their nightly copies wait until the central host is back. The message that asks a teammate to update its `MEMORY.md` stays on its home. The night's day is each host's own local day, so a `TEAM:` line logged in another time zone can be read a day late.

### Remove a file for good

To remove a file from every host, open it from the teammate's **Memory** tab on the central host and choose **Purge…**. It asks first. A purge works while team sync is on, and a whole team folder is never purged: purge a file at a time.

### A teammate you let go

A let-go is final on every host. The teammate's folder stops syncing, and each host keeps the files it has. A teammate hired again gets a new id.

## Known limits

- A whole routine list from an agent chat or from an older phone can still delete a routine made elsewhere on a synced teammate. The desktop app and the current phone app send one routine at a time.
- The central host can't move yet. History it wrote before the centre moves is refused on members afterwards (step 4 of the mesh).
- An older moonlet in the account doesn't know team sync. It keeps its own teammates and never writes them to the account until it is updated.

## On your phone

The phone lists a synced teammate once, from the host that runs it, and says where it runs where its chat would start. It adds no new screens. You turn team sync on and off, and move a home, in the Mac app.
