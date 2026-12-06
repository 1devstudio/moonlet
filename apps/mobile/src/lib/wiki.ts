// The team wiki on the phone (X142 phase 5): what VoiceOver reads for a row.
// Grouping, titles, ages and search lines are the desktop's `teamWiki.ts`.
import type { WikiPage } from "@desktop/lib/protocol";
import { ageWords, groupLabel, isStale, pageTitle } from "@desktop/lib/teamWiki";

/** "Mobile release, jaunt, changed 3 days ago", with ", stale" past 90 days; the index names no group. */
export function rowLabel(p: WikiPage, now: number): string {
  const group = groupLabel(p);
  const where = group === null ? "" : `, ${p.group === "team" ? "team-wide" : group}`;
  return `${pageTitle(p)}${where}, changed ${ageWords(p.changed, now)}${isStale(p.changed, now) ? ", stale" : ""}`;
}

/** A search hit's row: its label, then the lines found. */
export function hitLabel(p: WikiPage, lines: string[], now: number): string {
  return `${rowLabel(p, now)}. ${lines.join(" ")}`;
}

/** The wikis the Team section offers: the shown workspace's, or with all
 *  workspaces shown, each workspace with teammates on a connected host. */
export function teamWikis(shown: { host: string; id: string } | null, team: Record<string, readonly { workspace: string }[]>, connected: (host: string) => boolean): { host: string; workspace: string }[] {
  if (shown) return connected(shown.host) ? [{ host: shown.host, workspace: shown.id }] : [];
  return Object.entries(team).flatMap(([host, mates]) => (connected(host) ? [...new Set(mates.map((t) => t.workspace))].map((workspace) => ({ host, workspace })) : []));
}

/** Whether a Wiki row shows: once the list is read, or when reading it failed
 *  here. A moonletd from before X142 refuses a phone (`forbidden`) or does
 *  not know the method; it has no wiki to offer. */
export function offersWiki(s: { listed: boolean; errorCode: string | null }): boolean {
  return s.listed || (s.errorCode !== null && s.errorCode !== "forbidden" && s.errorCode !== "unknown_method");
}
