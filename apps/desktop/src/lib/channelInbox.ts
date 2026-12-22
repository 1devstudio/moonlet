import type { ChannelDigest, ChannelPermission, ChannelRow, Post, Project } from "./protocol";
import { dollars } from "./team";

/** What waits for the user, as the daemon's needs-you: an unanswered Ask or Blocker a teammate put to nobody in particular, or a proposed Decision. */
const waitsForYou = (p: Post) => ((p.kind === "ask" || p.kind === "blocker") && !(p.to ?? []).length && !p.answer && p.author.kind !== "user") || p.decision?.state === "proposed";

const names = (ids: string[], known: Pick<Project, "id" | "name">[]) => ids.flatMap((id) => known.find((p) => p.id === id)?.name ?? []);

/** The Inbox (X146): the channels that need the user, the one with the latest item first, each with its items oldest first and what its sessions ask to use. */
export function inboxGroups(rows: readonly ChannelRow[], posts: Record<string, readonly Post[]>, known: Pick<Project, "id" | "name">[]): { count: number; groups: { channel: string; slug: string; projects: string; items: Post[]; permissions: ChannelPermission[] }[] } {
  const latest = (g: { items: Post[]; permissions: ChannelPermission[] }) => Math.max(0, ...g.items.map((p) => p.at), ...g.permissions.map((p) => p.ask.asked_at ?? 0));
  const groups = rows
    .filter((r) => r.needs_you)
    .map((r) => ({ channel: r.id, slug: r.slug, projects: names(r.projects, known).join(" · "), items: (posts[r.id] ?? []).filter(waitsForYou), permissions: r.permissions ?? [] }))
    .filter((g) => g.items.length + g.permissions.length > 0)
    .sort((a, b) => latest(b) - latest(a));
  return { count: groups.reduce((n, g) => n + g.items.length + g.permissions.length, 0), groups };
}

/** What the digest says the day before it cost, or null when nothing did; that day is named once it is not yesterday `now`. */
export function digestSpend(d: ChannelDigest, now: number, locale?: string): string | null {
  if (!d.spent) return null;
  const n = d.spent_in ?? 1;
  const [year, month, date] = d.day.split("-").map(Number);
  const spent = new Date(year, month - 1, date - 1);
  const yesterday = new Date(now);
  yesterday.setDate(yesterday.getDate() - 1);
  const when = spent.toDateString() === yesterday.toDateString() ? "yesterday" : `on ${spent.toLocaleDateString(locale ?? [], { day: "numeric", month: "long" })}`;
  return `Spend · ${dollars(d.spent)} ${n === 1 ? "in 1 channel" : `across ${n} channels`} ${when}`;
}

/** The digest's lines with where each is: "jaunt, reblnc · #team-wiki"; a channel this Mac no longer lists keeps its slug and opens nothing. */
export function digestLines(d: ChannelDigest, rows: readonly ChannelRow[], known: Pick<Project, "id" | "name">[]): { channel: string | null; where: string; text: string }[] {
  return d.lines.map((l) => {
    const r = rows.find((x) => x.id === l.channel);
    const where = r ? [names(r.projects, known).join(", "), `#${r.slug}`].filter(Boolean).join(" · ") : `#${l.slug}`;
    return { channel: r ? r.id : null, where, text: l.text };
  });
}
