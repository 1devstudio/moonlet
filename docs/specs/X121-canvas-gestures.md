# X121 — The design canvas as a picture, with trackpad gestures

- **Status:** implemented
- **Priority / phase:** P2 · phase 4
- **PRD refs:** X65 (design canvas, zoom, viewport), X64 (card page), X99 (Play full screen), X110 (sharp zoom)
- **Related ADRs:** [0013](../adr/0013-design-systems-and-designs.md)

## Summary

The design canvas zoomed only with − and +, ⌘0, ⌘= and ⌘-, in steps, and the page on it took every click and scroll, so scrolling over a zoomed page scrolled the page instead of the canvas. This spec makes the canvas behave like a drawing tool's:

- The page on the canvas is a picture. Scrolling anywhere moves the canvas.
- A pinch, or ⌘ + scroll, zooms smoothly toward the pointer.
- Space + drag pans.
- A double-click switches between Fit and 100%.
- The frame's bottom edge changes the page's height.

Play is where the page is live: clicks, links and scrolling work there. A pinch in Play switches between Fill and Fit. The same holds on a design system's card page, minus the frame height.

This follows how Claude Design describes its canvas: "a canvas you can pan and zoom", clickable artboards run "with Play", and states such as empty, error and loading each go "on its own artboard". In moonlet, a state reached only by clicking (an open menu, a dialog) is written by the agent as a page of its own, and commented on there (the `moonlet-design` skill says so).

## User journey

1. The user opens a design. The page shows on the dotted canvas, fitted.
2. They pinch, and the canvas zooms toward their fingers, from 25% to 200% (400% on a card page). ⌘ + scroll does the same with a mouse.
3. Zoomed in, they scroll with two fingers anywhere, over the page too, and the canvas moves. Holding Space and dragging moves it as well.
4. A double-click on the canvas or on the page switches between Fit and 100%.
5. They drag the frame's bottom edge down to see more of a long page. The viewport menu now says Custom 1440×1400, and the design keeps it. A double-click on the edge fits the page's whole height.
6. In Comment or Edit, clicks and hover go to the page so they can pick elements, but scrolling and pinching still move and zoom the canvas.
7. They press Play. The page is live: links, buttons and scrolling work. A pinch out shows Fill, a pinch in shows Fit.

## Behaviour and acceptance criteria

The page is a sandboxed frame on a host of its own, so its wheel events never reach the app. The scheme serves a **gesture script**, `src-tauri/src/design_gesture.js`, in every page after the zoom script. On the canvas it takes every wheel event from the page and passes it on; in Play it leaves plain scrolling to the page.

WebKit reports what the trackpad does like this (measured in the app on 2026-11-28):

- A pinch is a `wheel` event with `ctrlKey`, whose `deltaY` is below 0 as the fingers open, along with `gesturestart/change/end` events.
- ⌘ + scroll is a `wheel` event with `metaKey`.
- A two-finger double-tap (smart zoom) reaches the page as no event at all.

- [ ] In View, the page takes no pointer at all (`pointer-events: none`): scrolling over it scrolls the canvas, and a click on it does nothing. In Comment and Edit it takes clicks and hover, to pick its elements. Snapshots and the card page take no pointer in any mode (`lib/designGestures.test.ts` is a picture in View and takes clicks in Comment and Edit; `e2e/specs/design-gestures.e2e.ts` shows the page as a picture in View, taking no pointer, and lets it take clicks to pick in Comment).
- [ ] On the canvas, the gesture script takes every wheel event from the page (`preventDefault`) and sends the app `moonlet:wheel=<deltaX>,<deltaY>,<x>,<y>,<zoom>`. The pointer is in the frame's px, a mouse wheel's lines count 16 px each, and `zoom` is 1 for a pinch or ⌘ + scroll. The app scrolls the canvas by the deltas, or zooms (`lib/designGestures.test.ts`, the gesture script in jsdom).
- [ ] The gesture script asks the app `moonlet:gesture?` when it starts. The frame answers `moonlet:gesture=canvas`, or `moonlet:gesture=page` in Play, and again on every load. In Play, plain scrolling is the page's and only a pinch or ⌘ + scroll is passed on. The script takes the answer only from the app's window (`lib/designGestures.test.ts`).
- [ ] A pinch, or ⌘ + scroll, zooms smoothly by `e^(−deltaY / 100)` per event, with each event's `deltaY` capped at 50. The zoom stays from 25% to the canvas's maximum: 200% for a page, 400% for a card. A zoom by gesture leaves Fit (`lib/designGestures.test.ts`; `e2e/specs/design-gestures.e2e.ts` zooms in on a pinch).
- [ ] The zoom keeps the point under the pointer still: the canvas scrolls so the page point under the pointer before the zoom is under it after. A frame smaller than the canvas stays centred (`lib/designGestures.test.ts`).
- [ ] The app takes a message only from the frame it framed (its own `contentWindow`), and only as written above. Any other message, and a number that is not finite, are dropped (`lib/designGestures.test.ts`).
- [ ] A double-click on the canvas or on the page's picture switches between Fit and 100%. A double-click on a pin, a comment box, a button or the frame's edge does not. A two-finger double-tap reaches the app as nothing, so the double-click is the only way (`lib/designGestures.test.ts`; `e2e/specs/design-gestures.e2e.ts` fits again on a double-click, and shows 100% on the next).
- [ ] While Space is held over the canvas, and nothing is being typed, a drag anywhere on the canvas, over the page too, moves it, with a grab cursor. Space typed in a field, an editable element or a terminal is text (`lib/designGestures.test.ts`). In Comment and Edit, a click can give the page the keyboard, so the bridge sends the app `bridge.space` when Space is held and let go in the page, and keeps it from the page (no scroll, no button press). It sends nothing when Space is typed in a field, pressed with a modifier, or repeated (`lib/designBridge.test.ts` reports Space held and let go in the page, so the canvas pans).
- [ ] The `moonlet-design` skill has the agent write one page per state the user reaches by a click, such as `pages/settings--menu-open.html` beside `pages/settings.html`, labelled in `design.toml`. The canvas is a still picture, so a state shown only after a click gets comments on a page of its own (`design/agent.rs` a_designs_agent_reads_its_design_system_and_may_only_check_its_pages).
- [ ] The frame's bottom edge on the design canvas (not a snapshot's) is a handle. Dragging it changes the page's viewport height by the px dragged divided by the zoom, whole, from 100 to 20000. The page lays out at the new height as it moves, at the zoom it had. Letting go saves `<width>x<height>` as the design's viewport, and the app's settings keep it among the custom sizes, as the viewport menu does. A double-click on the edge asks the page `moonlet:height?`, and it answers `moonlet:height=<n>`, the taller of its root's and its body's `scrollHeight`, which becomes the height (`lib/designGestures.test.ts`; `e2e/specs/design-gestures.e2e.ts` changes the frame's height when its bottom edge is dragged, kept as a custom viewport).
- [ ] The card page (X64) takes the same pinch, ⌘ + scroll, scrolling, Space + drag and double-click, up to 400%. It has no height handle.
- [ ] In Play the page is live. A pinch out (wheel `deltaY` adding up below −40) shows Fill, and a pinch in (above 40) shows Fit, once per pinch: the next counts after 300 ms without a wheel event (`lib/designGestures.test.ts`).
- [ ] Every page the scheme serves has the gesture script after the zoom script: a card, a page, a project design's page. With the canvas's bridge or the render page's measuring script, those come after it. The script has no quote character, as the release script has none (`src-tauri/src/design_scheme.rs` every_page_a_frame_is_served_starts_with_the_release_script).

## UI

- No new buttons.
- The zoom bar shows the zoom as it changes.
- The cursor is `grab` while Space is held over the canvas, and `grabbing` while dragging.
- The frame's bottom edge shows a small bar on hover and an up-down cursor. Its tooltip is "Drag to change the height · double-click to fit the page".

## Protocol and RPCs

No RPCs. The frame and its page talk over `postMessage` strings:

- Page to app: `moonlet:gesture?`, `moonlet:wheel=…`, `moonlet:height=<n>`.
- App to page: `moonlet:gesture=canvas|page`, `moonlet:height?`.

The height is saved with the existing `design.viewport`.

## Data and config

- A height that was dragged or fitted is saved in `design.toml` as the viewport, and in the app's settings as a custom size, as the viewport menu saves them.
- A zoom made by gesture is not saved, the same as one made with − and +.

## Security considerations

The page is untrusted. The app reads only the message shapes above, only from its own frame's window, and only finite numbers. A page that sends them can only scroll the canvas, zoom it within its limits, or, after the user's double-click on the edge, set its own frame's height within 100 to 20000 px. It can't reach anything else.

## Out of scope

- Commenting in Play, on a state reached by clicking in the live page: the agent writes such a state as a page of its own instead (above). It may come later.
- Two-finger double-tap (smart zoom): WebKit sends no event.
- Swiping between pages: the user decided against it, so plain two-finger scrolling is always scrolling.
- Dragging the frame's width.
- Rotation.

## Test plan

- Vitest: `lib/designGestures.test.ts` covers the zoom, the anchor, the messages, the height, the Play pinch, Space, the page's pointer, and the gesture script in jsdom.
- Rust: script order in `design_scheme.rs`.
- e2e: `e2e/specs/design-gestures.e2e.ts`, with synthetic wheel, double-click and pointer events on the canvas. WebDriver can't send events into the page (X65), so that part is covered by the jsdom test.
- Manual: pinch, scroll, Space + drag, the height handle and Play with a real trackpad.

## Open questions

- None.
