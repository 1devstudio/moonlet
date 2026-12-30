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

/** Whether Ask or Blocker `p` is put to the user, as the daemon's needs-you: a teammate's, addressed to no other teammate. */
export const asksTheUser = (p: Post): boolean => (p.kind === "ask" || p.kind === "blocker") && !(p.to ?? []).length && p.author.kind !== "user";

/** Whom Ask or Blocker `p` is put to: the user, or the teammates in `to`; null for any other post. */
export function askedOf(p: Post, nameOf: (id: string) => string): { user: boolean; to: string | null } | null {
  if (p.kind !== "ask" && p.kind !== "blocker") return null;
  return { user: asksTheUser(p), to: p.to?.length ? `to ${list(p.to.map(nameOf))}` : null };
}

/** What post `p` asks of the user: an Ask's or a Blocker's options, an Ask's **Answer…**, a proposed Decision's Approve and Reject. */
export function postActions(p: Post, archived: boolean): { options: string[]; answer: boolean; decide: boolean } {
  const none = { options: [], answer: false, decide: false };
  if (archived) return none;
  // The user answers only what is asked of nobody in particular, as the daemon does.
  if (asksTheUser(p) && !p.answer) {
    return { options: p.options ?? [], answer: true, decide: false };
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

const list = (names: string[]) => (names.length < 2 ? names.join("") : `${names.slice(0, -1).join(", ")} and ${names[names.length - 1]}`);

/** Under a Handoff: its tasks and who has them now; null when it names nobody. */
export function handoffLine(p: Post, nameOf: (id: string) => string): { tasks: string; to: string } | null {
  if (p.kind !== "handoff" || !p.to?.length) return null;
  return { tasks: (p.task_keys ?? []).join(", "), to: `to ${list(p.to.map(nameOf))}` };
}

const escapeHtml = (s: string) => s.replace(/&/g, "&amp;").replace(/</g, "&lt;").replace(/>/g, "&gt;");

/** Rendered Markdown `html` with each @mention of `names` in its own span, except in code and links. */
export function markMentions(html: string, names: readonly string[]): string {
  if (names.length === 0) return html;
  // Only A to Z match in any case, as `mentions` and the daemon compare.
  const literal = (n: string) => escapeHtml(n).replace(/[.*+?^${}()|[\]\\]/g, "\\$&").replace(/[A-Za-z]/g, (c) => `[${c.toLowerCase()}${c.toUpperCase()}]`);
  const any = [...names].sort((a, b) => b.length - a.length).map(literal);
  const mention = new RegExp(`(?<![\\p{Alphabetic}\\p{N}_.@])@(?:${any.join("|")})(?![\\p{Alphabetic}\\p{N}_])`, "gu");
  let inside = 0;
  return html
    // A tag ends at the > outside its quotes: WebKit before Safari 26 leaves
    // < and > in an attribute as they are, and a span put there would end it.
    .split(/(<(?:"[^"]*"|[^">])*>)/)
    .map((part) => {
      const tag = /^<(\/?)(?:code|pre|a)\b/i.exec(part);
      if (tag) inside += tag[1] ? -1 : 1;
      return part.startsWith("<") || inside > 0 ? part : part.replace(mention, '<span class="channel-mention">$&</span>');
    })
    .join("");
}

/** Whether nobody has written in a channel yet: `posts` holds all it has, and they are only moonlet's own lines. */
export function justCreated(lastSeq: number, posts: readonly Post[]): boolean {
  return posts.length === 0 ? lastSeq === 0 : posts[0].seq === 1 && posts.every((p) => p.kind === "system");
}

/** When something happened, as short as it can be said at `now`: a time today, a weekday this past week, else a date. */
export function shortWhen(at: number, now: number, locale?: string): string {
  const then = new Date(at);
  if (then.toDateString() === new Date(now).toDateString()) return then.toLocaleTimeString(locale ?? [], { hour: "2-digit", minute: "2-digit" });
  const week = new Date(now);
  week.setHours(0, 0, 0, 0);
  week.setDate(week.getDate() - 6);
  return at >= week.getTime() ? then.toLocaleDateString(locale ?? [], { weekday: "short" }) : then.toLocaleDateString(locale ?? [], { day: "numeric", month: "short" });
}
