// Whom a message in a channel wakes (X146), worked out as the daemon does
// (X145, channels.rs `mentions`, `task_keys` and `wakes`), for the line under
// the composer.

import type { ChannelTask, ChannelTaskRow } from "./protocol";

/** The teammates `text` @mentions, by id, from `names` as (id, name). */
export function mentions(text: string, names: [string, string][]): string[] {
  // Only A to Z match in any case, as the daemon compares.
  const lower = (s: string) => s.replace(/[A-Z]/g, (c) => c.toLowerCase());
  const found: string[] = [];
  for (let at = text.indexOf("@"); at >= 0; at = text.indexOf("@", at + 1)) {
    if (/[\p{Alphabetic}\p{N}_.@]$/u.test(text.slice(0, at))) continue;
    const rest = text.slice(at + 1);
    for (const [id, name] of names) {
      const ends = !/^[\p{Alphabetic}\p{N}_]/u.test(rest.slice(name.length));
      if (lower(rest.slice(0, name.length)) === lower(name) && ends && !found.includes(id)) found.push(id);
    }
  }
  return found;
}

// JavaScript's `\b` knows only ASCII; the daemon's knows every script's words.
const WORD = "\\p{Alphabetic}\\p{M}\\p{Nd}\\p{Pc}\\p{Join_Control}";
const TASK_KEY = new RegExp(`(?:^|[^${WORD}])([A-Z][A-Z0-9]*-[0-9]+)(?![${WORD}])`, "gu");

/** The task keys `text` names, such as `SAN-15`, each once. */
export function taskKeys(text: string): string[] {
  return [...new Set([...text.matchAll(TASK_KEY)].map((m) => m[1]))];
}

export const WAKE_HINT = "Without an @mention, a message goes to whom you last talked with.";

/** Why a named teammate is not woken. */
export type NotWoken = "paused" | "limit" | null;

/** Whom a message `text` that wakes nobody by name is for: `followUp`, as the channel's row gives it, unless there is nothing to send, or it names one of `outside`, the workspace's teammates not in the channel, as (id, name). */
export const followUps = (text: string, files: boolean, followUp: readonly string[] | undefined, outside: [string, string][]): readonly string[] => ((text.trim() || files) && !mentions(text, outside).length ? (followUp ?? []) : []);

/** Whom message `text` wakes, by id in the channel's order, and why the others it is for are not woken. One that names nobody is for `followUp`, as `followUps` gives it. */
export function wakeTargets(text: string, to: string[], teammates: [string, string][], ownerOf: (key: string) => string | undefined, state: (id: string) => NotWoken, followUp: readonly string[] = []): { woken: string[]; held: string[] } {
  const named = new Set([...mentions(text, teammates), ...to, ...taskKeys(text).flatMap((k) => ownerOf(k) ?? [])]);
  const byName = teammates.filter(([id]) => named.has(id));
  const reached = byName.length ? byName : teammates.filter(([id]) => followUp.includes(id));
  return {
    woken: reached.filter(([id]) => !state(id)).map(([id]) => id),
    held: reached.flatMap(([id, name]) => {
      const why = state(id);
      return why === "limit" ? [`${name} is at its daily limit`] : why === "paused" ? [`${name} is paused`] : [];
    }),
  };
}

/** The line under the composer for message `text` addressed to `to`, in a channel with `teammates` as (id, name): whom it wakes, in the channel's order, and whom it names but cannot wake. */
export function wakeLine(text: string, to: string[], teammates: [string, string][], ownerOf: (key: string) => string | undefined, state: (id: string) => NotWoken, followUp: readonly string[] = []): { text: string; hint: string | null } {
  const { woken, held } = wakeTargets(text, to, teammates, ownerOf, state, followUp);
  const names = teammates.filter(([id]) => woken.includes(id)).map(([, name]) => name);
  const head = names.length ? `Wakes ${names.join(", ")}` : "Wakes nobody";
  return { text: [head, ...held].join(" · "), hint: woken.length + held.length ? null : WAKE_HINT };
}

/** Who owns the task `key` names, as the daemon's `task_owner`: the teammate whose latest live session of the channel works on it, else the one that made it. */
export const taskOwner = (key: string, rows: readonly ChannelTaskRow[], made: readonly ChannelTask[]): string | undefined => rows.find((r) => r.key === key && r.session)?.owner ?? made.find((t) => t.id.split(" ")[1] === key)?.owner;
