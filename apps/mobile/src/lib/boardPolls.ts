// What a board's minute poll asks the Mac (X76), by the desktop's rules
// (X108): a merged PR is never asked about again, a session with no PR or a
// closed one every 5 minutes, and a few at a time, so a phone left on a
// board does not start a `gh` for every session at once.

import { needsPrPoll } from "@desktop/lib/prPoll";
import type { detailsCache } from "./detailsCache";

/** The key a session's PR is kept under in the row details cache. */
export const prKey = (host: string, session: string) => `pr:${host}:${session}`;

/** The ids of `sessions` on `host` whose PR is due to be asked about. */
export function duePrs(
  host: string,
  sessions: { id: string; archived: boolean }[],
  cache: ReturnType<typeof detailsCache>,
  now: number,
): string[] {
  return sessions
    .filter((s) => {
      if (s.archived) return false;
      const key = prKey(host, s.id);
      return needsPrPoll(cache.peek<{ state: string } | null>(key), { checkedAt: cache.loadedAt(key), now });
    })
    .map((s) => s.id);
}

/** Runs `jobs`, no more than `n` at once; a failed job does not stop the rest. */
export async function fewAtATime(jobs: (() => Promise<unknown>)[], n: number): Promise<void> {
  const queue = [...jobs];
  const worker = async () => {
    for (let job = queue.shift(); job; job = queue.shift()) {
      try {
        await job();
      } catch {
        /* tried again next round */
      }
    }
  };
  await Promise.all(Array.from({ length: n }, worker));
}
