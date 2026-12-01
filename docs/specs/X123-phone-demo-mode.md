# X123 — Try the phone app without a Mac: demo mode

- **Status:** implemented (2026-12-01). Seen in a desktop browser at phone size and in the macOS build; not yet on an iPhone.
- **Priority / phase:** P0 (App Store release blocker) · phase 4
- **PRD refs:** M1 (phone app)
- **Related ADRs:** [0008](../adr/0008-phone-link-over-tailscale.md) (phone link over Tailscale)
- **Related specs:** [X39](X39-phone-pairing-and-link.md) (pairing), [X40](X40-mobile-app.md) (the phone app), [X76](X76-tasks-on-the-phone.md) (Tasks on the phone), [X118](X118-phone-sessions-like-desktop.md) (Sessions like the desktop)

## Summary

The phone app does nothing until it pairs with a Mac that runs `moonletd` on the same tailnet. Apple's App Review has no such Mac, so it would reject the app as not usable (App Review Guideline 2.1). Anyone who wants to look at the app before setting up a Mac is stuck on the same screen. This spec adds **Try the demo** to the pairing screen. It runs the whole app against a demo Mac built into the app: two hosts, workspaces, sessions in each state (working, needs input with an Allow card, done), a chat with tool calls, changes with diffs, a pull request, a tasks board and jobs. The answers it gives are canned. Approving a card moves that session along, and a message gets a reply saying this is the demo. Nothing goes over the network. **Leave the demo** returns to the pairing screen, and the phone's real settings come back as they were.

## User journey

1. A reviewer installs moonlet from TestFlight or the App Store and opens it. The pairing screen reads "Pair with your Mac", with Scan QR code and the link field, and below them the line "No Mac yet? **Try the demo**", the last words a link.
2. They tap it. The Inbox opens on the demo Mac, "Demo Mac". It lists "Add dark mode to settings" with an Allow card: Claude wants to run `pnpm add @radix-ui/react-switch`. A strip above the tab bar reads "Demo · sample data", with **Leave**.
3. They tap **Allow**. The card goes, and the session's chat shows the command running, then done, then Claude's closing message.
4. In Sessions they open "Fix checkout total rounding", which is working. The chat shows reads, a search, an edit with its diff and a test run. They type "Can you also check the tax line?" and send it. A moment later Claude answers that this is the demo and that on a real Mac Claude Code on that Mac would do the work.
5. They open "Upgrade to React 19" (done) and look at its Changes, a file's diff and its pull request, #128, with passing checks. The Jobs tab of the working session lists `pnpm test` running on the build box.
6. In Tasks they see the "Storefront" board, move a task from Todo to In Progress, and it stays there.
7. In Hosts they see "Demo Mac" and "build-box (via Demo Mac)". They tap **Leave the demo** (or **Leave** in the strip), and the app is back on "Pair with your Mac".

## Behaviour and acceptance criteria

### Way in and way out

- [x] The first pairing screen (no Mac paired) offers **Try the demo**. The Pair a Mac screen reached from Hosts does not. (by eye, macOS build)
- [x] **Try the demo** keeps a copy of the phone's own settings (every `moonlet.*` value in the webview's storage), turns Face ID before Allow off for the demo, marks demo mode on and reloads the app. **Leave the demo** puts the settings back exactly as they were, drops anything the demo saved, marks demo mode off and reloads. Values kept under the app's old `jaunt.*` names are put aside too, since storage reads fall back to them. Both only mark the way and reload; the swap happens as the app starts again, before its store reads storage, so a demo reply landing after Leave can't write over the restored settings. (`demo.test.ts` "runs with Face ID off, and puts the phone's own settings back on leaving", "keeps values the app wrote under its old jaunt name out of the demo too", "puts the settings back only once the app starts again, after anything the demo wrote last", "entering twice keeps the first copy of the phone's settings", "leaving when not in the demo changes nothing")
- [x] Demo mode survives a restart of the app until the user leaves it. (`demo.test.ts` "is off until entered, and on across restarts until left")
- [x] While in demo mode, every tab screen shows "Demo · sample data" with **Leave** above the tab bar, and the Hosts screen offers **Leave the demo** in place of Pair a Mac. **Forget** on Demo Mac leaves the demo too. (by eye; `demoIpc.test.ts` "leaves the demo when the demo Mac is forgotten"; forgetting build-box does not)

### One seam: the demo Mac answers in place of the phone's core

- [x] In demo mode the app's calls to its core for hosts (`host_list`, `rpc`, `send_input`, `host_subscribe`, `host_reconnect`, `pair`, `mac_forget`) and its `daemon-event` and `host-status` listeners go to the demo Mac. Every other call (logging, haptics, Face ID, the camera) still goes to the core. The seam is in `apps/mobile/src/lib/tauriCore.ts` and `tauriEvent.ts`, which the phone's `vite.config.ts` puts in place of `@tauri-apps/api/core` and `@tauri-apps/api/event` for every import (the desktop's shared code and the plugins too): the core defines `window.__TAURI_INTERNALS__.invoke` read only, so it cannot be replaced in the page. No screen checks for demo mode except the way in and the way out above. (`demoIpc.test.ts` "answers the host list and daemon calls from the demo Mac", "passes every other command on to the core", both over a core whose internals are read only)
- [x] Demo data never mixes with real Macs: in demo mode `host_list` lists only the demo hosts, real daemon events and host statuses are not listened to, and pairing is refused with "Leave the demo to pair your Mac." Outside demo mode the demo Mac is not installed at all. (`demoIpc.test.ts` "refuses to pair a real Mac while in the demo", "sends the demo Mac's events to the app, and never listens to the real ones", "leaves every call to the core when the demo is not installed")
- [x] A method the demo Mac does not know fails with `unknown_method`, as an old daemon's would, so the screen shows what it shows for an old Mac rather than crashing. (`demoMac.test.ts` "fails a method it does not know as an old daemon would"; `demoIpc.test.ts` "fails an unknown method with its code, as rpc reads a daemon's error")
- [x] In a desktop browser (no Tauri core), demo mode runs too, for development and screenshots: set `moonlet.demo.on` to `"1"` in the page's storage and reload. (`demoIpc.test.ts` "works without a Tauri core, as in a desktop browser": `installDemo` stands in for the missing core; the flag-and-reload path itself was checked by eye)

### What the demo Mac has

- [x] Two connected hosts: "Demo Mac" and "build-box", an SSH host reached through it. (`demoMac.test.ts` "lists two connected hosts, build-box reached through Demo Mac")
- [x] Workspaces "Personal" and "Acme" on Demo Mac, with sections and projects `storefront` and `docs-site`; "build-box" has project `data-pipeline` in its own workspace.
- [x] Sessions in each state: one working (chat with Read, Grep, Edit with a diff and a running Bash tool), one needing input (a pending Bash permission ask), one done with a pull request, one idle on build-box. Sessions show their branches, changes and PR in the session rows. (`demoMac.test.ts` "has a working session, one that needs input, and a done one"; the rows by eye in a browser)
- [x] Each session's Changes lists files with additions and deletions, and each file opens a diff. (`demoMac.test.ts` "shows a session's changes and each file's diff")
- [x] The done session's PR is #128, open, with three passing checks and approved review. (`demoMac.test.ts` "has the done session's PR with passing checks") It is the bottom of a stack of two; the PR tab names only the PR a PR is stacked on, so it shows no stack line.
- [x] A tasks board for Personal with Todo, In Progress, In Review and Done columns and a handful of tasks, two linked to sessions. (`demoMac.test.ts` "links two sessions to tasks on the board"; the board by eye)
- [x] The working session has jobs: `pnpm test` running on build-box and `pnpm build` done. (`demoMac.test.ts` "lists the working session's jobs")
- [x] The working session's terminal tab shows a shell with two finished commands, as Blocks (the screen carries OSC 133 marks). (`demoMac.test.ts` "shows a shell's screen on attach and echoes what is typed"; `demoIpc.test.ts` "streams a terminal's screen and echoes typing through its host's channel")

### What the demo Mac does

- [x] **Allow** (or Always) on the pending ask removes the card, runs the tool in the chat (running, then ok with output), adds Claude's closing message and leaves the session done. **Deny** removes the card and adds a message that Claude stopped. (`demoMac.test.ts` "allowing the pending ask runs the tool and finishes the turn", "Always on the ask runs the tool too", "denying the ask stops the turn")
- [x] A message sent to any chat shows at once as the user's, the chat turns working, and within about a second and a half Claude's canned reply arrives and the chat goes back to idle. A tool still running then finishes with the turn. (`demoMac.test.ts` "answers a message with the demo's reply")
- [x] Stop on a working chat ends its turn. (`demoMac.test.ts` "stopping a working chat ends its turn")
- [x] Moving a task on the board moves it on the demo Mac's board, which the phone then shows. (`demoMac.test.ts` "moves a task on the board and tells the phone"; by eye)
- [x] Staging, unstaging, committing, archiving and starting a new session answer as a Mac would, changing the demo's data (a new session shows in Sessions, an archived one goes). A new session is named after its prompt's first line, and its prompt gets the demo's reply. (`demoMac.test.ts` "stages, unstages and commits", "starts and archives sessions")
- [x] A command typed in the terminal shows as a block that says commands don't run in the demo. (`demoMac.test.ts` "shows a shell's screen on attach and echoes what is typed")

## UI

Pairing screen, below the link field and its Pair button:

```
        No Mac yet? Try the demo        (centred; "Try the demo" is an underlined link)
```

Demo strip, above the tab bar, on every tab:

```
●  Demo · sample data                     Leave
```

Hosts: a "Leave the demo" button in place of "Pair a Mac" while in demo mode.

## Protocol and RPCs

None. The demo Mac lives in the phone app's web code and answers the same methods with the same shapes as `moonletd` (`apps/desktop/src/lib/protocol.ts`).

## Data and config

- `moonlet.demo.on` in the webview's storage: `"1"` while in demo mode; `"entering"` or `"leaving"` from the tap until the app starts again.
- `moonlet.demo.saved`: the phone's own `moonlet.*` and `jaunt.*` values, kept while the demo runs.

## Security considerations

The demo Mac holds only made-up data written into the app (Acme-style names) and reaches no network. While it runs, the app hears no real Mac: real host events and statuses are not listened to and host calls never reach the core. The Rust core itself is not told about the demo, so it would still connect to Macs saved on the phone. The entry is only offered when none is, so in practice there are none; someone who sets `moonlet.demo.on` by hand on a paired phone gets the demo on screen while the core keeps its connections underneath. The Keychain's device tokens are not touched.

## App Review notes

Text for App Store Connect › App Review Information › Notes:

> moonlet is a remote for moonlet on the Mac. It shows the coding agents (Claude Code) running on the user's own Mac, lets them answer the agents' permission requests, read their chats, review changes and pull requests, and move tasks on their boards.
>
> The real setup needs: a Mac with the moonlet app (https://github.com/1devstudio/moonlet), which runs the moonletd service; Tailscale on the Mac and on the iPhone, signed in to the same tailnet; then on the Mac, Settings › Phones › Pair a phone, and on the iPhone, Scan QR code. The phone talks only to that Mac, over Tailscale. There is no sign-up, and no server of ours in between.
>
> To review without a Mac: on the first screen ("Pair with your Mac"), tap **Try the demo** at the bottom ("No Mac yet? Try the demo"). The app then runs against a built-in demo Mac with sample sessions and needs no network. Things to try: in Inbox, tap Allow on the "Add dark mode to settings" card; open "Fix checkout total rounding" in Sessions and send a message; open "Upgrade to React 19" and look at Changes and PR; move a task in Tasks. To leave, tap Leave in the "Demo · sample data" strip, or Hosts › Leave the demo.
>
> No sign-in is needed. Camera access is only used to scan the pairing QR code; Face ID only to confirm answers to agents.

## Out of scope

- A guided tour or coach marks in the demo.
- Making the demo agent do real work, or reach any AI service.
- A demo in the desktop app.

## Test plan

- Vitest in `apps/mobile/src/lib`: the demo Mac's answers and events through its public calls (`demoMac.test.ts`), the seam installed over a fake core (`demoIpc.test.ts`: `rpc` and `host_list` answered, other commands passed on, real events not listened to), and entering and leaving keeping the real settings (`demo.test.ts`).
- By eye in a browser at a phone's size and in the macOS build (`pnpm mobile`): each screen of the journey above.

## Open questions

- Posting a comment on a task answers OK but the comment does not show; fine for review, or keep comments in the demo Mac?
- The demo strip sits right under the raised New button; it reads fine at 390 pt wide, but check it on a real iPhone.
