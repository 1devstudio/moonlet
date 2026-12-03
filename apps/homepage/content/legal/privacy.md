---
title: Privacy policy
description: moonlet collects no data about you. This page says what the apps keep on your devices and what they send where.
updated: 2026-12-03
---

## Summary

moonlet is made by **1devstudio** ("we", "us"). This policy covers the moonlet desktop app for macOS, the `moonletd` daemon and `moonlet` command line (on a Mac or a Linux host), the moonlet iPhone app, and this website.

- **We collect no data.** The apps have no analytics, no tracking, no advertising and no crash reporting, and no account with us.
- **We run no server your data passes through.** Your sessions, code, chats and terminals travel only between your own machines and your phone, over your own [Tailscale](https://tailscale.com) network or your own SSH.
- **Agents talk to their providers directly.** Claude Code, Codex and other agents run on your machines with your own login, and send your prompts and code to their providers under the providers' terms, not through us.
- What moonlet does send over the internet goes to services you chose: GitHub, npm, the trackers and clouds you connect, and Tailscale. Each is listed below.

## What we collect

Nothing. We do not receive, store or sell any personal data from the apps. The apps do not contain analytics, crash-reporting or advertising code, and they do not use the advertising identifier or track you across apps or websites.

If you open an issue or a security report on GitHub, GitHub handles that under [its privacy statement](https://docs.github.com/en/site-policy/privacy-policies/github-general-privacy-statement), and what you write there is public unless it is a private advisory.

## What stays on your devices

The apps keep their data on your own devices. We cannot see it.

**On a Mac or Linux host** (in `~/.moonlet`):

- your sessions, workspaces, worktrees, jobs and settings, and a log of changes shared with your other machines;
- connection details for your other machines and phones. A phone's device token is kept only as a hash;
- cloud provider tokens you enter (Hetzner, Google Cloud, Tailscale), in a file only your user can read;
- the daemon's log, `~/.moonlet/logs/moonletd.log`.

**In the macOS Keychain:** the tokens for the trackers you connect (Linear, Jira, ClickUp) and for the other Macs you link.

moonlet also reads files other programs keep, such as the agents' own transcripts and your shell history, to show them in the app. It does not send them anywhere except to your own machines.

**On your iPhone:**

- for each Mac you pair: its name and Tailscale addresses, and a device token in the iOS Keychain. The token is kept only on this device, is not included in backups, and is deleted when you forget the Mac;
- your settings in the app (workspace, board and list choices, notification switches, the Face ID switch) and task moves waiting to be sent to your Mac.

The app's demo (**Try the demo**) runs on sample data built into the app and connects to no Mac.

The iPhone app uses the **camera** only to scan the pairing code your Mac shows, when you tap **Scan QR code**; it keeps no picture. When **Require Face ID to allow** is on, it uses **Face ID** (or your passcode) to check it is you before you allow a tool, approve a plan or let an agent read a terminal; the check happens on the device and the app never sees your face data.

## What moonlet sends, and to whom

### Between your own machines and your phone

Your Macs, hosts and phone talk to each other directly over your Tailscale network (WireGuard-encrypted) or over your own SSH. The machine you choose as the central host passes messages between your machines; it is one of your machines, not ours. Tailscale's handling of your network is covered by [Tailscale's privacy policy](https://tailscale.com/privacy-policy).

### Coding agents

moonlet starts the agent programs you installed, such as Anthropic's Claude Code and OpenAI's Codex. They send your prompts, code and files to their providers with your own login, under the provider's terms and privacy policy ([Anthropic](https://www.anthropic.com/legal/privacy), [OpenAI](https://openai.com/policies/privacy-policy/)). moonlet does not call these providers itself and does not see or store your agent credentials.

### Updates

- The Mac app checks GitHub for a new moonlet release, at launch and every hour, by downloading a file from `github.com/1devstudio/moonlet` releases. Turn this off in **Settings › General › Check for updates automatically**.
- With the same switch, the Mac app asks the npm registry (`registry.npmjs.org`) for the newest Claude Code version.
- When you update a host, it downloads the release from GitHub.

These requests carry what any web request does, such as your IP address and a `moonlet/<version>` user agent. GitHub and npm handle them under their own privacy policies.

### Services you connect

moonlet sends requests to these only when you connect or use them, with the credentials you give it:

- **GitHub**, through your own `gh` command line and its login, for pull requests, checks, issues and projects;
- **Linear**, **Jira** and **ClickUp**, for your tasks. When you sign in to Linear with OAuth, the sign-in returns to your own Mac, not to us;
- **Hetzner** and **Google Cloud**, to start and stop cloud machines in your account, and **Tailscale's API**, to let those machines join your network;
- the git remotes of your projects.

### Pictures from GitHub

The Mac and iPhone apps show a project's GitHub avatar, loaded from `github.com` or `avatars.githubusercontent.com`. GitHub sees your IP address and the owner's name when they load.

### Links you open

Links you tap, such as a pull request or a tracker task, open in your browser.

## Push notifications

The iPhone app does not use push notifications yet, and sends nothing for them.

<!-- X124: when push notifications ship, describe here what the relay receives (for example the device's push token and a short message), who runs it, how long it keeps it, and how to turn notifications off. Update the summary, the App Privacy answers in docs/specs/X125-privacy-policy-and-terms.md, and the date at the top. -->

## Children

moonlet is a tool for software developers and is not directed at children under 13 (or the age of digital consent where you live). Since we collect no data, we hold none about children.

## Your choices

- Turn off update checks in **Settings › General** on the Mac.
- Disconnect a tracker in Settings; its token is removed from the Keychain.
- Forget a Mac in the iPhone app's **Hosts**, or remove a phone in the Mac's **Settings › Phones**.
- Delete the apps. To remove everything they keep on a Mac or host, delete the `~/.moonlet` folder and the Keychain item whose service is `dev.onedevstudio.moonlet.trackers`. Deleting the iPhone app removes its data.

Because we hold no data about you, there is nothing for us to give you a copy of, correct or delete. Your rights under laws such as the GDPR or the CCPA still apply to any data the services above hold about you; ask them directly.

## Changes

If what the apps send changes, for example when push notifications arrive, we update this page and the date at the top before the change ships.

## Contact

moonlet is made by 1devstudio. For questions about this policy, see [Support](/support).
