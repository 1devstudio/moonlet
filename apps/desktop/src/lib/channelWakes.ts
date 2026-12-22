// Whom a message in a channel wakes (X146), worked out as the daemon does
// (X145, channels.rs `mentions`, `task_keys` and `wakes`), for the line under
// the composer.

import type { ChannelTask, ChannelTaskRow } from "./protocol";

/** The teammates `text` @mentions, by id, from `names` as (id, name). */
export function mentions(text: string, names: [string, string][]): string[] {
  const word = /[\p{L}\p{N}_]/u;
  const found: string[] = [];
  for (let at = text.indexOf("@"); at >= 0; at = text.indexOf("@", at + 1)) {
    const before = at > 0 ? text[at - 1] : "";
    if (before && (word.test(before) || before === "." || before === "@")) continue;
    const rest = text.slice(at + 1);
    for (const [id, name] of names) {
      const head = rest.slice(0, name.length);
      const next = rest.charAt(name.length);
      if (head.toLowerCase() === name.toLowerCase() && !(next && word.test(next)) && !found.includes(id)) found.push(id);
    }
  }
  return found;
}

/** The task keys `text` names, such as `SAN-15`, each once. */
export function taskKeys(text: string): string[] {
  return [...new Set(text.match(/\b[A-Z][A-Z0-9]*-[0-9]+\b/g) ?? [])];
}

/** Why a named teammate is not woken. */
export type NotWoken = "paused" | "limit" | null;

/** The line under the composer for message `text` addressed to `to`, in a channel with `teammates` as (id, name): whom it wakes, in the channel's order, and whom it names but cannot wake. */
export function wakeLine(text: string, to: string[], teammates: [string, string][], ownerOf: (key: string) => string | undefined, state: (id: string) => NotWoken): { text: string; hint: string | null } {
  const named = new Set([...mentions(text, teammates), ...to, ...taskKeys(text).flatMap((k) => ownerOf(k) ?? [])]);
  const reached = teammates.filter(([id]) => named.has(id));
  const woken = reached.filter(([id]) => !state(id)).map(([, name]) => name);
  const held = reached.flatMap(([id, name]) => {
    const why = state(id);
    return why === "limit" ? [`${name} is at its daily limit`] : why === "paused" ? [`${name} is paused`] : [];
  });
  const head = woken.length ? `Wakes ${woken.join(", ")}` : "Wakes nobody";
  return { text: [head, ...held].join(" · "), hint: reached.length ? null : "Only @mentioned or assigned teammates wake up." };
}

/** Who owns the task `key` names, as the daemon's `task_owner`: the teammate whose live session of the channel works on it, else the one that made it. */
export const taskOwner = (key: string, rows: readonly ChannelTaskRow[], made: readonly ChannelTask[]): string | undefined => rows.find((r) => r.key === key && r.session)?.owner ?? made.find((t) => t.id.split(" ")[1] === key)?.owner;
