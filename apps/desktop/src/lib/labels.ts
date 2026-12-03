// Session labels (X130): what a row shows, the labels in use, and the
// changes the Labels menu and Edit labels make. A label has no record of
// its own: it exists while a session carries it, and is known by its name
// whatever the case.

import type { Session, SessionLabel, WorkspaceColor } from "./protocol";
import { WORKSPACE_COLORS } from "./workspaces";

/** The dots a row has room for after its chip. */
const DOTS_MAX = 3;

const same = (a: string, b: string) => a.trim().toLowerCase() === b.trim().toLowerCase();

/** What a session's row shows of its labels: the first as a chip, the next
 *  ones as dots, and all of them in the tooltip. */
export function rowLabels(labels: readonly SessionLabel[] | undefined): { chip: SessionLabel; dots: WorkspaceColor[]; title: string } | null {
  if (!labels?.length) return null;
  return { chip: labels[0], dots: labels.slice(1, 1 + DOTS_MAX).map((l) => l.color), title: labels.map((l) => l.name).join(", ") };
}

/** Every label on `sessions`, once per name, in the colour first seen, by name. */
export function labelsInUse(sessions: readonly Session[]): SessionLabel[] {
  const out: SessionLabel[] = [];
  for (const s of sessions) for (const l of s.labels ?? []) if (!out.some((o) => same(o.name, l.name))) out.push(l);
  return out.sort((a, b) => a.name.localeCompare(b.name, undefined, { sensitivity: "base" }));
}

/** The Labels menu's rows for `s`: the labels in use, the session's ticked. */
export function labelChoices(s: Session, inUse: readonly SessionLabel[]): (SessionLabel & { on: boolean })[] {
  return inUse.map((l) => ({ ...l, on: (s.labels ?? []).some((x) => same(x.name, l.name)) }));
}

/** The session's labels once `label` is picked: added last, or removed. */
export function toggleLabel(current: readonly SessionLabel[] | undefined, label: SessionLabel): SessionLabel[] {
  const labels = current ?? [];
  return labels.some((l) => same(l.name, label.name)) ? labels.filter((l) => !same(l.name, label.name)) : [...labels, label];
}

/** The session's labels once New label makes `name`: the label already in
 *  use under that name when there is one, else a new one in `color`. Null
 *  without a name. */
export function newLabel(current: readonly SessionLabel[] | undefined, inUse: readonly SessionLabel[], name: string, color: WorkspaceColor): SessionLabel[] | null {
  const trimmed = name.trim();
  if (!trimmed) return null;
  const label = inUse.find((l) => same(l.name, trimmed)) ?? { name: trimmed, color };
  const labels = current ?? [];
  return labels.some((l) => same(l.name, label.name)) ? [...labels] : [...labels, label];
}

/** The colour New label picks at first: the first no label uses, else the first. */
export function freeColor(inUse: readonly SessionLabel[]): WorkspaceColor {
  return (WORKSPACE_COLORS.find((c) => !inUse.some((l) => l.color === c.id)) ?? WORKSPACE_COLORS[0]).id;
}

/** A change Edit labels makes to one label. */
export type LabelChange = { name?: string; color?: WorkspaceColor };

/** A session's own: not the copy of one another member runs, which is that
 *  member's to change. */
const own = (s: Session) => !s.owner;

/** The labels Edit labels lists: those a session of one's own carries. */
export const editableLabels = (sessions: Record<string, readonly Session[]>): SessionLabel[] => labelsInUse(Object.values(sessions).flat().filter(own));

/** `editLabel` on every host: each host's own sessions to save. */
export function editLabelEverywhere(sessions: Record<string, readonly Session[]>, name: string, change: LabelChange | null): { host: string; id: string; labels: SessionLabel[] }[] {
  const known = Object.values(sessions).flat();
  return Object.entries(sessions).flatMap(([host, list]) => editLabel(list.filter(own), name, change, known).map((p) => ({ host, ...p })));
}

/** The sessions with the saved labels put on, before the daemons confirm:
 *  the next change then builds on this one. A host with no change is kept as it is. */
export function withLabels<S extends Session>(sessions: Record<string, S[]>, saved: readonly { host: string; id: string; labels: SessionLabel[] }[]): Record<string, S[]> {
  const out = { ...sessions };
  for (const host of new Set(saved.map((p) => p.host))) {
    out[host] = (sessions[host] ?? []).map((s) => {
      const p = saved.find((x) => x.host === host && x.id === s.id);
      return p ? { ...s, labels: p.labels } : s;
    });
  }
  return out;
}

/** What a row of Edit labels saves for the name typed in it and, when one
 *  was picked, a colour: null for an emptied name, or when nothing changed. */
export function rowChange(label: SessionLabel, typed: string, color?: WorkspaceColor): LabelChange | null {
  const name = typed.trim();
  if (!name) return null;
  const change: LabelChange = { ...(name !== label.name ? { name } : {}), ...(color ? { color } : {}) };
  return Object.keys(change).length ? change : null;
}

/** The Labels submenu of `s`: the labels in use with the session's ticked,
 *  a divider under them when there are any, and why Edit labels… is off. */
export function labelsMenuPlan(s: Session, inUse: readonly SessionLabel[]): { choices: (SessionLabel & { on: boolean })[]; divider: boolean; editDisabled: string | undefined } {
  return { choices: labelChoices(s, inUse), divider: inUse.length > 0, editDisabled: inUse.length ? undefined : "No labels yet" };
}

/**
 * Edit labels: the sessions to save, with their labels, once the label
 * called `name` is renamed or recoloured (`change`) or deleted (null).
 * Renamed to another label's name, it becomes that label.
 */
export function editLabel(sessions: readonly Session[], name: string, change: LabelChange | null, known: readonly Session[] = sessions): { id: string; labels: SessionLabel[] }[] {
  const to = change?.name?.trim();
  if (change && change.name !== undefined && !to) return [];
  // The label it is renamed into is looked for on `known`: every host's
  // sessions, so that one label has one name and colour everywhere.
  const other = to && !same(to, name) ? labelsInUse(known).find((l) => same(l.name, to)) : undefined;
  return sessions
    .filter((s) => (s.labels ?? []).some((l) => same(l.name, name)))
    .map((s) => {
      const labels: SessionLabel[] = [];
      for (const l of s.labels ?? []) {
        const next = !same(l.name, name) ? l : !change ? null : (other ?? { name: to ?? l.name, color: change.color ?? l.color });
        if (next && !labels.some((x) => same(x.name, next.name))) labels.push(next);
      }
      return { id: s.id, labels };
    });
}
