# X126 — iPad layout for the phone app

- **Status:** implemented
- **Priority / phase:** P0 · App Store release
- **PRD refs:** X40 (phone app), X76 (Tasks on the phone), X118 (phone Sessions like the desktop sidebar)
- **Related ADRs:** ADR 0008
- **Design:** session design `ipad-layout-of-the-moonlet` (kept in moonlet, `~/.moonlet/design/.sessions/5ff2cf2e5d08/designs/ipad-layout-of-the-moonlet/`, not committed)

## Summary

The iOS app declares iPad (`TARGETED_DEVICE_FAMILY = "1,2"`) but draws a 390-wide portrait phone layout. On an iPad, where App Review tests it, that layout is stretched across a 13-inch screen: a tab bar across the bottom, a sessions list 1,000 px wide, a Tasks board that shows one column at a time and sheets that rise from the bottom edge. On a wide window the app now looks like the desktop app instead: a sidebar with the workspace, New session, Inbox, Tasks, Hosts and the sessions list; the selected screen in the main area; on the widest windows the session's chat in the middle with its other tabs in a right panel; the Tasks board with every column side by side; sheets as centred panels. A narrow window (Split View, Slide Over, and every iPhone) keeps the phone layout. The iPhone becomes portrait only.

## User journey

1. The user opens moonlet on an iPad in landscape. A sidebar on the left lists New session, Inbox, Tasks and Hosts, with the same badges the tab bar has, then the workspace's sessions grouped as the desktop sidebar groups them. The main area shows Inbox.
2. They tap a session in the sidebar. It is highlighted there, and the main area shows the session: its chat in the middle and, on its right, a panel with its Task, Terminal, Changes, PR and Jobs tabs, Changes first.
3. They turn the iPad to portrait. The sidebar stays; the right panel folds into the session, which shows the phone's segmented tabs (Chat, Task, Terminal, …) across the top of the main area.
4. They tap Tasks in the sidebar. The board shows every column side by side; it scrolls sideways when the columns are wider than the screen.
5. They open the session's ⋯ menu. It opens as a panel in the middle of the screen; a tap outside or Esc closes it.
6. They drag another app next to moonlet in Split View. At half the screen and narrower, moonlet shows the phone layout with its tab bar; drawn wider again, the sidebar comes back. The shown screen stays the same across the change.
7. With a keyboard attached: ⌘N (or ⇧⌘N, the desktop's key) opens New session, ⌘1, ⌘2 and ⌘3 show Inbox, Tasks and Hosts, ⇧⌘[ and ⇧⌘] step through the open session's tabs, Esc closes a sheet. With a pointer, rows and sidebar items highlight under it.

## Behaviour and acceptance criteria

Layout (`apps/mobile/src/lib/layout.ts`, `layoutFor`):

- [x] A window narrower than 700 CSS px uses the phone layout: no sidebar, the tab bar (iPhone, Slide Over, Split View at ½ of a 13-inch iPad and narrower). (`split-view.html` m6, tab bar m74)
- [x] From 700 px the layout is `split`: a sidebar of 280 px (300 px from 1,000 px wide) and the main area, no tab bar (iPad mini portrait 744, 11-inch portrait 834, 13-inch portrait 1,032, Split View ⅔). (`portrait.html` m6, m115)
- [x] From 1,180 px the layout is `wide`: the sidebar, the main area and, in a session, a 380 px right panel (11-inch landscape 1,210, 13-inch landscape 1,376). (`index.html` m7, m116, m232)
- [x] The layout follows the window: turning the iPad or resizing a Split View switches it with the screen shown kept.

Sidebar and main area (`mainTab`):

- [x] The sidebar shows the workspace pill, New session, Inbox (with the Needs-you badge), Tasks (with the out-of-sync badge) and Hosts, then the Sessions list with its chips and search, as the Sessions tab draws it (X118). (`index.html` m7)
- [x] The sidebar item of the main area's tab is highlighted; the row of the session the main area shows is highlighted. (`tasks.html` m28, `index.html` m75)
- [x] In the main area, the Sessions tab, which the sidebar replaces, shows Inbox instead. Inbox shows no workspace pill there: the sidebar has it.
- [x] A session shows no Back button beside the sidebar: the sidebar is the way back. An agent, a diff, a task and a plan keep their Back.
- [x] Screens with one column of content (Inbox, Hosts, New session, a task) keep a readable width of at most 760 px, centred in the main area.

Session (`sessionPanes`):

- [x] In the `wide` layout the session shows its chat in the main area and its other tabs in a right panel; the panel shows the tab picked there, Changes when the picked tab is Chat or has gone. (`index.html` m116, m232–m233)
- [x] In the `split` and phone layouts the session keeps its segmented tabs, Chat among them. (`portrait.html` m126)
- [x] A tab picked in the right panel stays picked when the layout narrows: the session then shows that tab.

Tasks board (`boardLanes`):

- [x] Outside the phone layout the Tasks tab shows every column of the board side by side, 300 px each, with each column's name, count, category and New issue, scrolling sideways when they do not fit. A folded column shows as a narrow strip with its name and count. The column tabs are not shown, nor the workspace pill, which the sidebar has. (`tasks.html` m126)

Sheets:

- [x] Outside the phone layout a sheet opens as a panel of at most 480 px in the middle of the screen instead of from the bottom edge; a tap outside or Esc closes it, in every layout; Esc closes only the top sheet (`apps/mobile/src/lib/escape.ts`, `onEscape`). The plan sheet opens as a panel of at most 680 px. (`sheet.html` m301)

Keyboard and pointer (`shortcutFor`):

- [x] ⌘N and ⇧⌘N open New session; ⌘1, ⌘2, ⌘3 show Inbox, Tasks, Hosts; ⇧⌘[ and ⇧⌘] show the open session's previous and next tab, wrapping round; other keys do nothing.
- [x] A key typed into a text field or the terminal goes to it, except the ⌘ shortcuts above.
- [x] With a pointer (`hover: hover`), session rows and sidebar items highlight under it.

Orientation:

- [x] The iPhone runs in portrait only; the iPad in all four orientations, so Split View and Slide Over stay available (`UISupportedInterfaceOrientations`, `UISupportedInterfaceOrientations~ipad` in `Info.plist` and `project.yml`).

Pages not chosen: a three-column Mail-style layout with a separate sessions column next to a narrow icon sidebar. It would put more chrome on an 11-inch screen than the desktop has, and the desktop has one sidebar.

## UI

See the session design's pages: `index` (13-inch landscape), `portrait` (13-inch portrait), `tasks`, `sheet`, `split-view`. The sidebar uses the phone's own touch sizes (44 px rows, 40 px buttons), not the desktop's 38 px rows: the iPad is used with fingers first.

## Protocol and RPCs

None. The layout is the phone app's own.

## Data and config

None new. The session tab picked in the right panel is the screen's `tab`, as before.

## Security considerations

None: no new input crosses a trust boundary.

## Out of scope

- A popover anchored to its button: sheets centre instead.
- Dragging the sidebar's or the right panel's width, and folding the sidebar.
- Drag and drop of task cards between columns on the board (cards move through the task's state menu, as on the phone).
- Several windows of the app at once (iPad scenes).
- The demo mode (X123), push notifications (X124) and the privacy pages (X125).

## Test plan

- Vitest, `apps/mobile/src/lib/layout.test.ts`: `layoutFor` at iPhone, Slide Over, Split View, iPad mini, 11-inch and 13-inch widths in both orientations; `mainTab`; `sessionPanes` for both layouts and a gone tab; `boardLanes`; `shortcutFor` for each key and for keys without ⌘, which it leaves to the focused field. `apps/mobile/src/lib/escape.test.ts`: Esc closes only the sheet opened last.
- `pnpm check`.
- By eye in the iPad (13-inch) simulator, landscape and portrait, against the design's pages; and in the iPhone simulator to see the phone layout unchanged.

### Release deliverables

- App Store screenshots for the 13-inch iPad (2064 × 2752 portrait or 2752 × 2064 landscape): Inbox, a session with its chat and Changes, the Tasks board. Taken from the iPad 13-inch simulator with `xcrun simctl io <udid> screenshot`, against demo data (X123) once that lands.

## Open questions

- None blocking. The thresholds (700, 1,180) are a judgement call: the user left the UX to the agent.
