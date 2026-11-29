---
title: Plans and designs
description: Every plan an agent proposes and every design you make is an artifact that other sessions can read, search and start from.
group: Work
order: 4
---

## What an artifact is

An **artifact** is a plan or a design that moonlet keeps for you:

- a **plan** is what a session's Claude proposes in plan mode. Every plan it proposes is kept, whether you approve it, reject it or answer nothing, and each proposal with new text is a new version;
- a **design** is one made in a session's Design tab or in Design mode (see [Design mode](/docs/design-mode)).

Each artifact has one **home**: the session that wrote the plan or made the design, or the workspace for a design made in Design mode. It changes only in its home. Other sessions read it, but they never change it.

A plan is named after its session, and follows the session's renames until you rename the plan yourself. A session's plans stay readable after the session is archived. When you archive a session and its worktree is removed, its designs become workspace designs.

## Find an artifact

**Artifacts**, in the Sessions sidebar between **Run action** and **History**, lists the workspace's plans and designs, newest first. **All · Plans · Designs** filters them, and the search field matches names, the text of each plan's latest version, and each design's name, labels and brief. A row shows its home, its age and, when other sessions use it, `used by 3`.

Click a row to open it:

- a plan shows its latest version, its **Versions** with their state (pending, approved, rejected or edited by you), and the sessions that use it. **Edit** changes its text by hand, which saves a new version and tells its session's agent with the next message;
- a design shows its pages, the sessions that use it, and **Edit**, which opens it where it is edited.

The list covers every host the app is connected to. A host that cannot be reached is named, and the rest are still listed.

## Use one in another session

Pick an artifact for a session in any of these ways:

- type `@` in the chat input. The picker lists **Plans**, **Designs** and the worktree's **Files**; Tab moves between them and ↵ picks one;
- **Attach artifact** in the chat input's **+** menu;
- **Attach to session…** in the artifact's view.

The artifact shows as a chip, such as "Add search to the product list · live", and goes with your next message. moonlet then keeps a read-only copy of its latest version for that session, and Claude reads it from there. When the artifact changes in its home, the copy is updated, and the session's next message starts with a line saying it changed. If the artifact is deleted, the session keeps its last copy and is told once.

A session refers to an artifact until it is archived. For now, a session can only use an artifact from its own host.

## Start a session from one

**Start session** in an artifact's view (any artifact but a design already merged into its project) opens the New session composer with the artifact attached, and names the session after it, such as "Implement Add search to the product list" or "Build Checkout flow". Type anything to add, or leave the prompt empty: the first message asks the agent to implement the plan or build the design. Only Claude and Codex sessions on the artifact's host can start from one.

## Copy and move

From an artifact's **⋯** menu:

- **Copy to workspace…** copies a plan or a design, except one merged into its project, into another workspace, as that workspace's own;
- **Move to workspace…** moves a workspace artifact, and the sessions that use it keep reading it.

A session design that other sessions use shows "Used by 2 other sessions", with **Move to workspace**, so it can live on after its session.

## From the command line

An agent can find and attach artifacts with `moonlet artifact`:

```sh
moonlet artifact ls --kind plan --search debounce
moonlet artifact show <id>
moonlet artifact attach <id>
```

`attach` refers the agent's own session to the artifact and prints the folder to read. See [Command line](/docs/command-line).
