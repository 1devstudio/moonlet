---
title: Team wiki on every host
description: Keep a workspace's team wiki the same on every host of your account, see where two hosts changed one page, and remove a page for good.
group: Mesh
order: 6
tags: [Off by default]
---

## What the sync does

A workspace's teammates share a wiki: an index, pages for the whole team and pages for each project. The teammates write it. You read it on the **Wiki** page, which opens from **Team** in the sidebar.

Without the sync, each host keeps its own wiki. With it, the linked hosts of your account share one:

- A page changed on one host reaches the others within about half a minute. A host that was offline catches up when it links again.
- All pages go to every linked host, including hosts you link later. Teammates on those hosts can read and change them.
- Cloud machines don't get the wiki.
- A host doesn't show the pages of projects it doesn't have.
- A file with a name, type or folder that the wiki doesn't take is not sent. The Wiki page lists it under **Not synced**.

## Turn it on or off

1. On your central host, open **Settings › Workspaces** and pick the workspace. On the Wiki page, **Wiki sync settings…** in the **⋯** menu at the top opens the same place.
2. Under **Team wiki**, turn on **Sync the wiki between hosts** and confirm.

Each workspace has its own switch. Only the central host can change it: on another host the switch shows how it stands, and **Open on studio-mini** takes you to the central host's settings when your app is connected to it.

When you turn the sync off, the pages on each host stay there, and later changes stay on the host where they're made. Purges you already made are still carried out on every host.

> **Note:** Update moonlet on your Macs before you link them. A Mac with moonlet 0.2.8 or older that was never linked to your central host can't link to one with 0.2.9 or newer until you update that Mac. A Mac that is already linked stays linked.

## When two hosts change one page

If two hosts change a page before either has the other's change, moonlet keeps the later change as the page and sets the other version aside. Neither is lost. The same happens when you turn the sync on and a page differs between hosts.

- The page gets a **2 hosts** badge in the list and says "Changed on two hosts" when you open it.
- **Other version** opens the version set aside, read only. It is also under **Set-aside copies** on the page.
- A line at the top of the page's file asks for the two to be merged. When a teammate has done that and deletes the line, the badge goes on every host. The set-aside copy goes about 30 days later.

In `index.md`, lines added on both hosts are all kept, and nothing is set aside.

## Remove a page for good

To remove a page from every host, purge it on the central host: open the page and choose **Purge page…** in the **⋯** menu next to its path. **Purge wiki…**, in the **⋯** menu at the top, removes every page, including those of projects this host doesn't have. It asks you to type the workspace's name.

If the central host has no app open, use the app on a Mac that is connected to it. There the purge is disabled, and **Open on studio-mini** right below it opens the central host's wiki, on the same page. The header then says "on studio-mini", and you can purge as above. **Wiki** in the sidebar takes you back to this Mac's wiki.

- A purge removes the page on every host, with its set-aside copies and its daily copies. A host that is offline does it when it's back.
- Changes that other hosts haven't synced yet are removed too. If the work on an offline host matters, let it sync first.
- No copy is kept, and a purge can't be undone.
- If the page held a password or a key, change it too. A purge can't take back what a teammate has already read.
- Only the central host can purge, and only while the sync is on.

Removing a page's line from `index.md` is not a purge: the link goes, and the page stays on every host. Deleting a page's file isn't one either: with the sync on, the page leaves every host's wiki, but the daily copies still have it. A purge, in turn, doesn't change what `index.md` or other pages say about the page.

## With the sync off

You can't purge while the sync is off. To remove pages from every host, purge them before you turn it off.

After that, delete the page's file by hand on each Mac. It is in `~/.moonlet/team/.shared/<workspace id>/wiki/`, at the path the Wiki page shows. The daily copies next to it, in `history/`, keep the page until they are dropped: moonlet keeps the last 30. What moonlet stored of the page for the sync stays too.

## On your phone

The phone only reads the wiki. It shows which pages changed on two hosts, the copies set aside and the files not synced. You turn the sync on or off, and purge, in the Mac app.
