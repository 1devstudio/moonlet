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
