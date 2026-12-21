import type { ChannelDigest, ChannelRow, Post, Project } from "./protocol";

/** What waits for the user, as the daemon's needs-you: an unanswered Ask or Blocker a teammate put to nobody in particular, or a proposed Decision. */
const waitsForYou = (p: Post) => ((p.kind === "ask" || p.kind === "blocker") && !(p.to ?? []).length && !p.answer && p.author.kind !== "user") || p.decision?.state === "proposed";

const names = (ids: string[], known: Pick<Project, "id" | "name">[]) => ids.flatMap((id) => known.find((p) => p.id === id)?.name ?? []);

/** The Inbox (X146): the channels that need the user, the one with the latest item first, each with its items oldest first. */
export function inboxGroups(rows: readonly ChannelRow[], posts: Record<string, readonly Post[]>, known: Pick<Project, "id" | "name">[]): { count: number; groups: { channel: string; slug: string; projects: string; items: Post[] }[] } {
  const groups = rows
    .filter((r) => r.needs_you)
    .map((r) => ({ channel: r.id, slug: r.slug, projects: names(r.projects, known).join(" · "), items: (posts[r.id] ?? []).filter(waitsForYou) }))
    .filter((g) => g.items.length > 0)
    .sort((a, b) => b.items[b.items.length - 1].at - a.items[a.items.length - 1].at);
  return { count: groups.reduce((n, g) => n + g.items.length, 0), groups };
}

/** The digest's lines with where each is: "jaunt, reblnc · #team-wiki"; a channel this Mac no longer lists keeps its slug and opens nothing. */
export function digestLines(d: ChannelDigest, rows: readonly ChannelRow[], known: Pick<Project, "id" | "name">[]): { channel: string | null; where: string; text: string }[] {
  return d.lines.map((l) => {
    const r = rows.find((x) => x.id === l.channel);
    const where = r ? [names(r.projects, known).join(", "), `#${r.slug}`].filter(Boolean).join(" · ") : `#${l.slug}`;
    return { channel: r ? r.id : null, where, text: l.text };
  });
}
