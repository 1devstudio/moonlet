// The team wiki on the phone (X142 phase 5): what VoiceOver reads for a row.
// Grouping, titles, ages and search lines are the desktop's `teamWiki.ts`.
import type { Screen } from "./app";
import type { HostStatus, WikiPage } from "@desktop/lib/protocol";
import { type CopyRow, type MissingCopy, ageWords, groupLabel, isStale, pageCount, pageTitle, visibleName } from "@desktop/lib/teamWiki";

/** What VoiceOver reads for a row: "Mobile release, storefront, changed 3 days ago", with ", stale" past 90 days and ", changed on two hosts" while it is marked so; the index names no group. */
export function voiceOverLabel(p: WikiPage, now: number): string {
  const group = groupLabel(p);
  const where = group === null ? "" : `, ${p.group === "team" ? "team-wide" : group}`;
  return `${pageTitle(p)}${where}, changed ${ageWords(p.changed, now)}${isStale(p, now) ? ", stale" : ""}${p.two_hosts ? ", changed on two hosts" : ""}`;
}

/** What VoiceOver reads for a name no host sends: text, never a button. */
export const badNameLabel = (name: string) => `${visibleName(name)}, not synced, because of its name, type or folder`;

/** A copy set aside in its page's History. */
export const copyLabel = (c: CopyRow) => `Set-aside copy, set aside ${c.longDay} from ${c.host}`;

/** A copy set aside of a page that is gone or not listed, by its old path. */
export const missingCopyLabel = (c: MissingCopy) => `${visibleName(c.copy.page)}, set-aside copy, ${c.why.toLowerCase()}, set aside ${c.longDay} from ${c.host}`;

/** A search hit's row: its label, then the lines found, if any (a hit in the title alone has none). */
export function hitLabel(p: WikiPage, lines: string[], now: number): string {
  return lines.length ? `${voiceOverLabel(p, now)}. ${lines.join(" ")}` : voiceOverLabel(p, now);
}

/** The wikis the Team section offers: the shown workspace's, or with all
 *  workspaces shown, each workspace with teammates on a connected host. */
export function teamWikis(shown: { host: string; id: string } | null, team: Record<string, readonly { workspace: string }[]>, connected: (host: string) => boolean): { host: string; workspace: string }[] {
  if (shown) return connected(shown.host) ? [{ host: shown.host, workspace: shown.id }] : [];
  return Object.entries(team).flatMap(([host, mates]) => (connected(host) ? [...new Set(mates.map((t) => t.workspace))].map((workspace) => ({ host, workspace })) : []));
}

/** A page's text without its opening `# ` line: the screen shows the title above the page's date. */
export function withoutTitle(text: string): string {
  return text.replace(/^﻿?(?:[ \t]*\n)*# [^\n]*(?:\n|$)/, "");
}

/** Whether a Wiki row shows: once the list is read, or when reading it failed
 *  here. A moonletd from before X142 refuses a phone (`forbidden`) or does
 *  not know the method; it has no wiki to offer. */
export function offersWiki(s: { listed: boolean; errorCode: string | null }): boolean {
  return s.listed || (s.errorCode !== null && s.errorCode !== "forbidden" && s.errorCode !== "unknown_method");
}

/** The Back button's text and its name for VoiceOver: from the list to Sessions or the teammate, from a page to the list or the page before. */
export function backLabel(screen: { path: string | null; from?: { kind: string; path?: string | null } }): { text: string; label: string } {
  const to = screen.path === null ? (screen.from?.kind === "teammate" ? null : "Sessions") : screen.from?.kind === "wiki" && screen.from.path === null ? "Wiki" : null;
  return to ? { text: to, label: `Back to ${to}` } : { text: "Back", label: "Back" };
}

type WikiScreen = Extract<Screen, { kind: "wiki" }>;

/** Where "Back to the kept version" goes from a copy: the page it was opened from, else that page from the same list. */
export function keptVersion(screen: WikiScreen): Screen {
  const { from } = screen;
  return from?.kind === "wiki" && from.path === screen.path && !from.copy ? from : { ...screen, copy: undefined };
}

/** Where Back goes from a copy: where it was opened, or the list once the list lacks its page. */
export function backFromCopy(screen: WikiScreen, gone: boolean): Screen | undefined {
  let to = screen.from;
  while (gone && to?.kind === "wiki" && to.path !== null) to = to.from;
  return to;
}

/** A Wiki row's name, page count and VoiceOver name; `workspace` names one of several, `memory` is a teammate's Memory tab's row. */
export function wikiRowText(r: { pages: number; more: boolean; workspace?: string; memory?: boolean }): { name: string; count: string; label: string } {
  const name = r.memory ? "Team wiki" : r.workspace ? `Wiki · ${r.workspace}` : "Wiki";
  const count = r.pages > 0 || r.more ? pageCount(r.pages, r.more) : "";
  return { name, count, label: [name, count, r.memory && "shared by the whole team"].filter(Boolean).join(", ") };
}

/** Why the wiki can't be read, from the phone's status of the Mac it is on:
 *  "Not paired with Studio Mac any more", "Can't reach Studio Mac"; null while
 *  connected, when the daemon's own error says why. A Mac the phone no longer
 *  lists was forgotten or unpaired. */
export function hostTrouble(h: { status: HostStatus; label: string } | undefined): string | null {
  if (!h) return "Not paired with the Mac any more";
  if (h.status === "connected") return null;
  return h.status === "refused" ? `Not paired with ${h.label} any more` : `Can't reach ${h.label}`;
}

/** The title a page shows: the list's, else (a page not listed yet) its file name in words; the index is "Index". */
export function shownTitle(path: string, pages: readonly WikiPage[]): string {
  return pageTitle(pages.find((p) => p.path === path) ?? { path, title: "", group: path === "index.md" ? "index" : "team" });
}
