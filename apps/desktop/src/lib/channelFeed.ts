// A channel's feed (X146): day dividers, typed posts, and runs of side
// talk folded into one line.

import type { Post } from "./protocol";

export type FeedFilter = "all" | "decisions" | "asks" | "blockers";

/** The one kind each filter chip but All keeps. */
const FILTER_KIND: Record<Exclude<FeedFilter, "all">, Post["kind"]> = { decisions: "decision", asks: "ask", blockers: "blocker" };

export type FeedItem =
  | { kind: "day"; label: string }
  | { kind: "post"; post: Post }
  /** A run of side talk: who took part, by teammate id, and when it ran. */
  | { kind: "fold"; posts: Post[]; between: string[]; from: number; to: number };

/** Posts `posts`, oldest first, as the feed shows them under filter `filter`; `day` names a post's day. */
export function feedItems(posts: Post[], filter: FeedFilter, day: (at: number) => string): FeedItem[] {
  const items: FeedItem[] = [];
  let lastDay: string | null = null;
  const kept = filter === "all" ? posts : posts.filter((p) => p.kind === FILTER_KIND[filter]);
  for (const p of kept) {
    const d = day(p.at);
    if (d !== lastDay) {
      items.push({ kind: "day", label: d });
      lastDay = d;
    }
    const last = items[items.length - 1];
    if (p.kind === "side_talk") {
      const who = p.author.kind === "teammate" ? p.author.id : null;
      if (last?.kind === "fold") {
        last.posts.push(p);
        last.to = p.at;
        if (who && !last.between.includes(who)) last.between.push(who);
      } else {
        items.push({ kind: "fold", posts: [p], between: who ? [who] : [], from: p.at, to: p.at });
      }
      continue;
    }
    items.push({ kind: "post", post: p });
  }
  return items;
}

/** A fold's line: "3 messages between Bob and Noa". */
export function foldLabel(fold: Extract<FeedItem, { kind: "fold" }>, nameOf: (id: string) => string): string {
  const n = fold.posts.length;
  const count = `${n} ${n === 1 ? "message" : "messages"}`;
  const names = fold.between.map(nameOf);
  if (names.length < 2) return `${count} from ${names[0] ?? "a teammate"}`;
  return `${count} between ${names.slice(0, -1).join(", ")} and ${names[names.length - 1]}`;
}

/** The note beside the filter chips. */
export function filterNote(filter: FeedFilter): string | null {
  return filter === "all" ? null : "Side talk is folded";
}

/** What post `p` asks of the user: an Ask's or a Blocker's options, an Ask's **Answer…**, a proposed Decision's Approve and Reject. */
export function postActions(p: Post, archived: boolean): { options: string[]; answer: boolean; decide: boolean } {
  const none = { options: [], answer: false, decide: false };
  if (archived) return none;
  // The user answers only what is asked of nobody in particular, as the daemon does.
  if ((p.kind === "ask" || p.kind === "blocker") && !p.answer && !(p.to ?? []).length && p.author.kind !== "user") {
    return { options: p.options ?? [], answer: p.kind === "ask", decide: false };
  }
  if (p.kind === "decision" && p.decision?.state === "proposed") return { ...none, decide: true };
  return none;
}

/** The line an answered Ask or Blocker, or a decided Decision, shows. */
export function postOutcome(p: Post, nameOf: (id: string) => string, time: (at: number) => string): string | null {
  if (p.answer) {
    const said = p.answer.option ?? p.answer.text ?? "";
    return p.answer.by.kind === "teammate" ? `${nameOf(p.answer.by.id)} answered: ${said}` : `Answered: ${said}`;
  }
  const d = p.decision;
  if (d && d.state !== "proposed") return `${d.state === "recorded" ? "Approved" : "Rejected"} by you · ${time(d.at)}`;
  return null;
}
