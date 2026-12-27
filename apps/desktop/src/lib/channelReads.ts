import type { ChannelRow, Post } from "./protocol";

/** The posts events brought while a channel is read, by its key: they are newer than the reply, and nothing kept from before is. */
const reading = new Map<string, Set<Post[]>>();

/** `had` with `more` over it, each post once, by its place. */
export function mergedPosts(had: readonly Post[], more: readonly Post[]): Post[] {
  const byId = new Map([...had, ...more].map((p) => [p.id, p]));
  return [...byId.values()].sort((a, b) => a.seq - b.seq);
}

/** Post `p` of channel `key` came by an event. */
export function heardPost(key: string, p: Post) {
  for (const heard of reading.get(key) ?? []) heard.push(p);
}

/** What `ask` reads of channel `key`, with what events brought meanwhile over it. */
export async function readPosts(key: string, ask: () => Promise<Post[]>): Promise<Post[]> {
  const heard: Post[] = [];
  const all = reading.get(key) ?? new Set();
  reading.set(key, all.add(heard));
  try {
    const page = await ask();
    // One from before the page would leave a gap after it.
    const from = page[0]?.seq ?? 0;
    return mergedPosts(page, heard.filter((p) => p.seq >= from));
  } finally {
    all.delete(heard);
    if (!all.size) reading.delete(key);
  }
}

/** Asks for what waits for the user in channel `id`; a daemon from before `waiting` gives the last posts of the kinds that may. */
export const waitingAsked = (id: string) => ({ id, waiting: true, kinds: ["ask", "blocker", "decision"], limit: 100 });

/** `kept`, by `host:id`, without the channels of `host` that no longer wait: what was kept of them is out of date. */
export function stillWaiting(kept: Record<string, Post[]>, host: string, rows: readonly ChannelRow[]): Record<string, Post[]> {
  const waits = new Set(rows.filter((r) => r.needs_you).map((r) => `${host}:${r.id}`));
  return Object.fromEntries(Object.entries(kept).filter(([key]) => !key.startsWith(`${host}:`) || waits.has(key)));
}
