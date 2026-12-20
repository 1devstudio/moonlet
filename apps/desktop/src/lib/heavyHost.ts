// A session's host for heavy commands (X144): the hosts its routed commands
// can be sent to first, and how the Jobs tab names the one chosen. Pure:
// components/JobsPanel.tsx renders it.

import type { WorkerSettingsEntry } from "./protocol";

/** One entry of the picker: `value` is what `session.set_heavy_host` gets,
 *  `null` for none, `this` for the session's own host. */
export interface HeavyHostChoice {
  value: string | null;
  label: string;
}

const same = (a: string, b: string) => a.trim().toLowerCase() === b.trim().toLowerCase();

/** "Any free host", the session's own host (`own`, as the app names it),
 *  then the other members that take other hosts' heavy commands, from the
 *  session's host's `worker.settings`, which lists that host first (X89);
 *  `null` from a host that knows no such method. */
export function heavyHostChoices(settings: WorkerSettingsEntry[] | null, own: string): HeavyHostChoice[] {
  const others = (settings ?? [])
    .slice(1)
    .filter((w) => w.heavy)
    .map((w) => ({ value: w.worker, label: w.name }));
  return [{ value: null, label: "Any free host" }, { value: "this", label: own }, ...others];
}

/** The chosen host's name for "Heavy commands run on …": a value no choice
 *  has any more stays, marked as not taking heavy commands now. */
export function heavyHostLabel(value: string | null | undefined, choices: HeavyHostChoice[]): string {
  if (!value) return "any free host";
  const hit = choices.find((c) => c.value !== null && (c.value === value || same(c.label, value)));
  return hit ? hit.label : `${value} (does not take heavy commands now)`;
}

/** The hosts a job waiting for a slot can move to (X144): the other hosts
 *  only, since **Run on <host> now** covers the session's own. */
export function runOnChoices(choices: HeavyHostChoice[]): { value: string; label: string }[] {
  return choices.flatMap((c) => (c.value !== null && c.value !== "this" ? [{ value: c.value, label: c.label }] : []));
}
