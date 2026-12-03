# X130 — Session labels

- **Status:** implemented
- **Priority / phase:** P1
- **PRD refs:** none
- **Related ADRs:** none
- **Design:** session-labels (session design)

## Summary

A label is a short coloured name the user puts on a session: a release, a kind of work ("Spike", "Docs"), a role ("Staff manager"). A session carries any number of them, and its row in the sidebar shows them, so sessions that belong together can be told apart at a glance whatever project, task or section they sit under.

## User journey

1. The user right-clicks a session and opens **Labels**.
2. The menu lists the labels already in use. Picking one puts it on the session; picking a ticked one takes it off.
3. **New label…** asks for a name and a colour, and puts the new label on the session.
4. The session's row shows the label as a small coloured chip before its badge.
5. **Edit labels…** renames, recolours or deletes a label on every session of the user's own that carries it.

## Behaviour and acceptance criteria

Daemon

- [ ] `session.update` with `labels` replaces the session's labels, and the session it returns, and `session.list`, carry them in the order given.
- [ ] A label's name is trimmed. An empty name, a name longer than 40 characters, and more than 8 labels are refused.
- [ ] Two labels of one session whose names differ only by case are one: the first is kept.
- [ ] `session.update` without `labels` leaves them as they are; an empty list removes them all.
- [ ] Labels outlive a daemon restart, and stay on an archived and a restored session.
- [ ] A session's labels are in its account record, so the copy of a session another member runs (X72) shows them.
- [ ] Labels read from a record are held to the same limits: one with an empty or over-long name, a second of the same name, one that cannot be read, and any past the eighth are left out, and the others are kept.

Row (pages `index`, `flat`, `pinned`, `task-lines` of the design)

- [ ] A session with one label shows it as a chip in the label's colour, before the row's badge.
- [ ] A session with several shows the first as a chip and each further one as a dot in its colour, at most three dots. The chip's tooltip names every label, separated by ", ".
- [ ] A session without labels shows neither.
- [ ] A long label is cut with an ellipsis; the session's name gives way before the chip does.

Menu (page `index--label-menu`)

- [ ] The session menu has **Labels** after Fork, in a group of its own. The copy of a session another member runs does not have it.
- [ ] It lists every label in use on the sessions the app shows, by name, each with a dot in its colour; the ones this session carries are ticked.
- [ ] Picking an unticked label adds it after the session's other labels; picking a ticked one removes it.
- [ ] **New label…** opens a dialog with a name and the five colours. Create is disabled for an empty name. A name already in use, whatever its case, puts that label on the session instead of making a second one.
- [ ] The colour picked at first is the first of the five no label uses yet, else the first.
- [ ] **Edit labels…** lists the labels a session of the user's own carries. Renaming, recolouring or deleting one changes it on every such session, on every host; the copy of a session another member runs is that member's to change. It is disabled with "No labels yet" when none is in use.
- [ ] A name typed and a colour picked right after are saved as one change. A change shows at once, so the next one builds on it.
- [ ] Renaming a label to the name of another merges the two: a session that carried both carries it once. The other label is looked for on every host, so the merged label has one name and colour everywhere.

## UI

As drawn in the `session-labels` design. Differences: the Labels submenu has no "Find or create a label" field, since the app's submenus hold items only; New label… is how one is made. The `pinned` page's Pinned section and the `task-lines` page's task sub-headers are not part of this spec.

## Protocol and RPCs

- `Session.labels`: `[{ name, color }]`, absent when empty. `color` is one of the workspace colours: `clay`, `blue`, `violet`, `sand`, `grey`.
- `session.update { id, labels? }`: replaces the session's labels.

## Data and config

- Labels are kept on the session in `state.json`, and in the session's record of the account log (`labels`).
- There is no list of labels apart from the sessions: a label exists while a session carries it. Removing it from the last session forgets it.

## Security considerations

- A label's name is the user's text, shown as text only. It is limited to 40 characters and a session to 8 labels, so a session's record stays small.
- `session.update` is the app's and the phone's, as before.

## Out of scope

- The phone's own Labels menu. The phone shows the chips, since it draws the same row.
- Filtering or grouping the sidebar by label.
- The Pinned section and task sub-headers of the design.
- `moonlet session new --label`, and labels a teammate (X127) puts on the sessions it starts.

## Test plan

- Unit (`moonlet-core/src/session.rs`): labels are set, replaced and cleared; names trimmed; the refusals; duplicates by case; kept on archive and restore.
- Unit (`moonlet-core/src/session/account.rs`): the session's record carries its labels.
- Daemon (`moonletd/tests/daemon.rs`): `session.update` with labels, `session.list`, and a restart.
- Desktop (`apps/desktop/src/lib/labels.test.ts`): what a row shows, the labels in use, toggling one, a new label, the first free colour, rename, recolour, delete and merge.
- Desktop (`apps/desktop/src/lib/sidebar.test.ts`): where Labels sits in the session menu.
- e2e (`apps/desktop/e2e/specs/labels.e2e.ts`): make a label on a session, see its chip, put it on a second session from the menu, rename it in Edit labels.

## Open questions

- Should a label be remembered once no session carries it?
