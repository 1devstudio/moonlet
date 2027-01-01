// The team wiki's page (X142 phase 4): grouping, titles, dates and search
// hits. No desktop-only imports, so the phone can use it through @desktop.
import type { AccountInfo, TeamPurgeFolder, WikiHits, WikiList, WikiPage, WikiSetAside, WikiText } from "./protocol";

export interface WikiGroup {
  /** "index", "team" or `project:<name>`. */
  key: string;
  /** "" for the index, "Team-wide", or the project's name. */
  label: string;
  pages: WikiPage[];
}

/** A page's group by name: "Team-wide" or its project; null for the index. */
export function groupLabel(p: Pick<WikiPage, "group" | "project">): string | null {
  return p.group === "index" ? null : p.group === "team" ? "Team-wide" : (p.project ?? "");
}

/** The index first, then Team-wide, then each project, in the daemon's order. */
export function wikiGroups(pages: WikiPage[]): WikiGroup[] {
  const out: WikiGroup[] = [];
  const at = new Map<string, WikiGroup>();
  const add = (key: string, label: string, p: WikiPage) => {
    let g = at.get(key);
    if (!g) {
      g = { key, label, pages: [] };
      at.set(key, g);
      out.push(g);
    }
    g.pages.push(p);
  };
  for (const p of pages) add(p.group === "project" ? `project:${p.project ?? ""}` : p.group, groupLabel(p) ?? "", p);
  const rank = (g: WikiGroup) => (g.key === "index" ? 0 : g.key === "team" ? 1 : 2);
  return out.sort((a, b) => rank(a) - rank(b));
}

/** Characters that show as nothing: zero-width spaces and joiners, bidi controls, BOM, word joiners, soft hyphen, variation selectors. */
const INVISIBLE = /[\s\u00ad\u034f\u180e\u200b-\u200f\u202a-\u202e\u2060-\u2069\ufe00-\ufe0f\ufeff]/gu;
const REGIONAL = /^[\u{1F1E6}-\u{1F1FF}]$/u;

/** Bidi controls that reorder the text after them: marks, embeddings, overrides and isolates. */
const BIDI = /[\u061c\u200e\u200f\u202a-\u202e\u2066-\u2069]/g;

/** Teammate-written text without bidi controls, so `safe \u202etxt.exe` cannot show as "safe exe.txt". */
export const withoutBidi = (text: string) => text.replace(BIDI, "");

/** A page's file name without `.md`: `team/release-process.md` → "release-process". */
const fileStem = (path: string) => (path.split("/").pop() ?? path).replace(/\.md$/i, "");

/** A page's file name in words: `release-process` → "Release process". */
function fileWords(path: string): string {
  const stem = fileStem(path);
  const words = stem.replace(/[-_]+/g, " ").trim();
  return words ? words[0].toUpperCase() + words.slice(1) : stem;
}

/**
 * The title a row and the reader show; the index is always "Index". Teammate-written: render it as text in
 * a `<bdi>`, never as Markdown. A title that shows as blank falls back to the
 * file name; bidi controls are dropped; a trailing joiner or lone regional indicator, which the daemon's
 * 120-character cut can leave, is trimmed.
 */
export function pageTitle(p: Pick<WikiPage, "path" | "title" | "group">): string {
  if (p.group === "index") return "Index";
  if (p.title === fileStem(p.path)) return fileWords(p.path);
  const chars = Array.from(withoutBidi(p.title));
  while (chars.at(-1) === "\u200d") chars.pop();
  let flags = 0;
  while (flags < chars.length && REGIONAL.test(chars[chars.length - 1 - flags])) flags++;
  if (flags % 2 === 1) chars.pop();
  const title = chars.join("").trim();
  return title.replace(INVISIBLE, "") ? title : fileWords(p.path);
}

const DAY = 86_400_000;

/** A page carries a "Stale" badge this many days after its newest History day (U5). */
export const STALE_DAYS = 90;

type Dated = Pick<WikiPage, "changed" | "history" | "pending" | "permanent">;

/** The newest History day at local midnight, if the page has one. */
function historyDay(p: Dated): number | null {
  const m = p.history && /^(\d{4})-(\d{2})-(\d{2})$/.exec(p.history);
  if (!m) return null;
  // Set with setFullYear: the constructor reads a year below 100 as 19xx.
  const d = new Date(2000, 0, 1);
  d.setFullYear(Number(m[1]), Number(m[2]) - 1, Number(m[3]));
  return d.getTime();
}

/** When a page's stale count starts: its newest History day, else its file's change time. */
function staleFrom(p: Dated): number {
  return historyDay(p) ?? p.changed;
}

/** Whether a page is stale: never while the host's index has not read it (5f). */
export function isStale(p: Dated, now: number): boolean {
  return !p.pending && !p.permanent && now - staleFrom(p) >= STALE_DAYS * DAY;
}

/**
 * What a stale page has gone without, by where its day comes from: "no History
 * entry since 2 Aug 2026", or by its file, "no change since 3 Feb 2026"; null
 * when it is not stale.
 */
export function staleSince(p: Dated, now: number): string | null {
  if (!isStale(p, now)) return null;
  return historyDay(p) === null ? `no change since ${longDate(p.changed)}` : `no History entry since ${longDate(staleFrom(p))}`;
}

/** Whether the list's facts are about the text that was read, changed at
 *  `changed`: not when the list lacks the page, or read it before or after. */
function listedForRead(changed: number | undefined, listed: WikiPage | undefined): listed is WikiPage {
  return !!listed && (changed === undefined || listed.changed === changed);
}

/** The stale line of an open page, `changed` its read's change time: its
 *  History day comes from the list, and a page the list lacks, has not
 *  indexed yet (5f), or listed at another change, has none. */
export function readerStaleSince(changed: number, listed: WikiPage | undefined, now: number): string | null {
  const same = listedForRead(changed, listed);
  return staleSince({ changed, history: listed?.history, pending: !same || listed.pending, permanent: same && listed.permanent }, now);
}

/** The line an open permanent page shows where a stale one shows Stale
 *  (5g): its words, and how a screen reader says them; null for any other
 *  page, as the list has it, and while the list is of another change. */
export function permanentLine(changed: number | undefined, listed: WikiPage | undefined): { text: string; label: string } | null {
  return listedForRead(changed, listed) && listed.permanent ? { text: "Permanent · doesn't go stale", label: "Permanent, doesn't go stale" } : null;
}

type AgeUnit = "h" | "d" | "wk" | "mo" | "yr";

/** How long ago in whole units; null under an hour. */
function age(changed: number, now: number): { n: number; unit: AgeUnit } | null {
  const ms = Math.max(0, now - changed);
  if (ms < 3_600_000) return null;
  if (ms < DAY) return { n: Math.floor(ms / 3_600_000), unit: "h" };
  const days = Math.floor(ms / DAY);
  if (days < 14) return { n: days, unit: "d" };
  if (days < 60) return { n: Math.floor(days / 7), unit: "wk" };
  if (days < 365) return { n: Math.floor(days / 30), unit: "mo" };
  return { n: Math.floor(days / 365), unit: "yr" };
}

/** How long ago, for a row: "now", "3 h", "2 d", "3 wk", "4 mo", "1 yr". */
export function shortAge(changed: number, now: number): string {
  const a = age(changed, now);
  return a ? `${a.n} ${a.unit}` : "now";
}

const UNIT_WORDS: Record<AgeUnit, string> = { h: "hour", d: "day", wk: "week", mo: "month", yr: "year" };

/** The same age in words, for a screen reader: "just now", "1 hour ago", "2 days ago". */
export function ageWords(changed: number, now: number): string {
  const a = age(changed, now);
  return a ? `${a.n} ${UNIT_WORDS[a.unit]}${a.n === 1 ? "" : "s"} ago` : "just now";
}

const MONTHS = ["Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec"];

/** A day in words, in this machine's time zone: "2 Aug 2026". */
export function longDate(ms: number): string {
  const d = new Date(ms);
  return `${d.getDate()} ${MONTHS[d.getMonth()]} ${d.getFullYear()}`;
}

/** A row's name for a screen reader: "Release process, stale, no change since 2 Aug 2026", with ", changed on two hosts" while it is marked so. */
export function rowLabel(p: WikiPage, now: number): string {
  const since = staleSince(p, now);
  return `${pageTitle(p)}, ${since ? `stale, ${since}` : `changed ${longDate(p.changed)}`}${p.two_hosts ? ", changed on two hosts" : ""}`;
}

export type WikiHit = WikiHits["hits"][number];

export interface HitGroup {
  key: string;
  label: string;
  pages: { page: WikiPage; lines: WikiHit[] }[];
}

/**
 * A search line as text: no bidi controls, heading marks, list bullets, table
 * pipes, emphasis or code marks, or HTML tags (a word's own `_` stays); a
 * link as its text, an image as its alt text, and no address at all, also
 * where the daemon's 200-character window cut one short.
 */
export function hitText(line: string): string {
  let t = withoutBidi(line).trim().replace(/^>\s?/, "").replace(/^#{1,6}\s+/, "").replace(/^(?:[-*+]|\d+[.)])\s+/, "");
  if (t.startsWith("|")) t = t.split("|").map((c) => c.trim()).filter((c) => c && !/^:?-+:?$/.test(c)).join(" · ");
  return t
    .replace(/!?\[([^\]]*)\]\([^)]*\)?/g, "$1")
    .replace(/!?\[([^\]]*)$/, "$1")
    .replace(/\]\([^)]*\)?/g, "")
    .replace(/<[a-z][a-z0-9+.-]*:[^>]*>?/gi, "")
    .replace(/\b[a-z][a-z0-9+.-]*:\/\/\S*/gi, "")
    .replace(/<\/?[a-z][a-z0-9-]*(?:\s[^<>]*)?\/?>/gi, "")
    .replace(/`/g, "")
    .replace(/\*+|_+/g, emphasisRun)
    .replace(/\s+/g, " ")
    .trim();
}

const WORD_CHAR = /[\p{L}\p{N}]/u;

/** A run of `*` or `_` at `at` in `all`: kept inside a word (`build__id`, `é_nom`) or between spaces (`2 * 3`), dropped as emphasis. */
function emphasisRun(run: string, at: number, all: string): string {
  const before = all[at - 1] ?? " ";
  const after = all[at + run.length] ?? " ";
  const inWord = WORD_CHAR.test(before) && WORD_CHAR.test(after);
  const alone = /\s/.test(before) && /\s/.test(after);
  return inWord || alone ? run : "";
}

/** Search hits grouped as the list is, each page once with its lines, as text (`hitText`), less a line that is just the page's title. */
export function hitGroups(hits: WikiHit[], pages: WikiPage[]): HitGroup[] {
  const lines = new Map<string, WikiHit[]>();
  for (const h of hits) lines.set(h.path, [...(lines.get(h.path) ?? []), { ...h, text: hitText(h.text) }]);
  // A line that only repeats the title says nothing the row does not; the page stays.
  return wikiGroups(pages.filter((p) => lines.has(p.path))).map((g) => ({
    key: g.key,
    label: g.label,
    pages: g.pages.map((page) => ({ page, lines: (lines.get(page.path) ?? []).filter((l) => l.text !== hitText(pageTitle(page))) })),
  }));
}

/**
 * The page a link in a page names, or null when it is no page of the list: a
 * web address (open it with `openableUrl`), an anchor, or a path out of the wiki.
 */
export function wikiLink(href: string, from: string, pages: WikiPage[]): string | null {
  if (/^[a-z][a-z0-9+.-]*:/i.test(href) || href.startsWith("//")) return null;
  let target = href.split(/[?#]/)[0];
  if (!target) return null;
  try {
    target = decodeURIComponent(target);
  } catch {
    return null;
  }
  const parts = target.startsWith("/") ? [] : from.split("/").slice(0, -1);
  for (const part of target.split("/")) {
    if (part === "" || part === ".") continue;
    if (part === "..") {
      if (!parts.length) return null;
      parts.pop();
    } else parts.push(part);
  }
  const path = parts.join("/");
  return pages.some((p) => p.path === path) ? path : null;
}

/** "13 pages", "1 page", "1,234 pages"; `more` (the list is not whole) adds a "+". */
export function pageCount(pages: number, more: boolean): string {
  return `${pages.toLocaleString("en-US")}${more ? "+" : ""} page${pages === 1 && !more ? "" : "s"}`;
}

/** "Personal · 13 pages · written by the team, read only here", in two parts: whose wiki it is stands between them when it is another host's. */
export function headLine(workspace: string, pages: number, more: boolean): [string, string] {
  const count = pages === 0 && !more ? "" : `${pageCount(pages, more)} · `;
  return [workspace, ` · ${count}written by the team, read only here`];
}

/** '6 pages mention "release"' or 'No page mentions "kubernetes"': the exact count of pages found. */
export function searchLine(query: string, pages: number): string {
  if (pages === 0) return `No page mentions "${query}"`;
  return `${pageCount(pages, false)} mention${pages === 1 ? "s" : ""} "${query}"`;
}

/** A quiet note under the count when `more` is set: a page, line or walk cap stopped the search. */
export function searchNote(more: boolean): string | null {
  return more ? "There may be more matches." : null;
}

const REASONS: Record<NonNullable<WikiList["reason"]>, string> = {
  folders: "a wiki folder is missing or is a link to another folder",
  path: "its path holds a character a chat's rules read as a pattern",
  contents: "it holds something that is not a page",
  size: "it is too big to hand to teammates (over 5,000 entries, or folders too deep)",
};

/** Advice under a page that would not read; none when the daemon says the page is gone, as trying again cannot bring it back. */
export function readFailHint(error: string): string | null {
  return error === "no such page" ? null : "The other pages read fine. The file may be half written; try again in a moment.";
}

/** The Alert's first line when `available` is false; `where` is "this Mac", or the phone's name of the Mac. */
export function unavailableLine(reason: WikiList["reason"], where = "this Mac"): string {
  const why = reason ? REASONS[reason] : undefined;
  return `The team's wiki is unavailable on ${where}${why ? `: ${why}` : ""}`;
}

/** Sends one daemon method; the desktop passes its `rpc` bound to a host, the phone its own. */
export type WikiCall = <T>(method: string, params: Record<string, unknown>) => Promise<T>;

export const listWiki = (call: WikiCall, workspace: string) => call<WikiList>("team.wiki", { workspace });
export const readWikiPage = (call: WikiCall, workspace: string, path: string) =>
  call<WikiText>("team.wiki_read", { workspace, path });
export const searchWiki = (call: WikiCall, workspace: string, query: string) =>
  call<WikiHits>("team.wiki_search", { workspace, query });

/** The first wait before the list is asked for again, the longest, and how long the same pending pages are waited for (5f). */
const LIST_AGAIN_FIRST = 2000;
const LIST_AGAIN_MOST = 30_000;
const LIST_AGAIN_FOR = 120_000;

/** The app's wait to ask for the list again while pages are pending (5f):
 *  which pages, the wait, and since when (ms) those pages have waited. */
export interface ListAgain {
  pending: string;
  delay: number;
  since: number;
}

/** The page open in the reader: its path and its read's change time. */
export interface OpenRead {
  path: string;
  changed: number;
}

/** When to ask for the list again: while the host has not indexed a page
 *  yet, or the open page was read at a change newer than the list has (its
 *  line waits for the list), 2 s, then twice as long each time up to 30 s,
 *  and no more once the same pages have waited 2 minutes (a page may never
 *  be read; opening the wiki again starts again). Other pages pending start
 *  again at 2 s; none pending, null. */
export function listAgain(l: Pick<WikiList, "pages">, last: ListAgain | null, now: number, open?: OpenRead | null): ListAgain | null {
  const pending = l.pages
    .filter((p) => p.pending || (open && p.path === open.path && p.changed < open.changed))
    .map((p) => p.path)
    .join("\n");
  if (!pending) return null;
  if (!last || last.pending !== pending) return { pending, delay: LIST_AGAIN_FIRST, since: now };
  return listAgainAfterFailure(last, now);
}

/** When to ask for the list again after an ask that failed: as if the same pages were still pending. */
export function listAgainAfterFailure(last: ListAgain, now: number): ListAgain | null {
  if (now - last.since >= LIST_AGAIN_FOR) return null;
  return { ...last, delay: Math.min(last.delay * 2, LIST_AGAIN_MOST) };
}

/** The page the wiki opens on: the one asked for, when the list has it, else the index, else the first page; null with none. */
export function firstPage(pages: WikiPage[], asked?: string): string | null {
  return (pages.find((p) => p.path === asked) ?? pages.find((p) => p.group === "index") ?? pages[0])?.path ?? null;
}

/** Rows a group shows before "Show all". */
export const GROUP_ROWS = 8;

/** A group's rows as shown, and the N of its "Show all N" (0 when none is hidden). */
export function shownRows(g: WikiGroup, whole: boolean): { rows: WikiPage[]; showAll: number } {
  return whole || g.pages.length <= GROUP_ROWS ? { rows: g.pages, showAll: 0 } : { rows: g.pages.slice(0, GROUP_ROWS), showAll: g.pages.length };
}

/** The pages read, for Back and Forward; `at` is the one shown, -1 before any. */
export interface WikiHistory {
  at: number;
  paths: string[];
}

/** Opens a page: the pages ahead of the shown one are dropped; the shown page again changes nothing. */
export function historyGo(h: WikiHistory, path: string): WikiHistory {
  return h.paths[h.at] === path ? h : { at: h.at + 1, paths: [...h.paths.slice(0, h.at + 1), path] };
}

/** Back (-1) or Forward (1), staying put at either end and before any page. */
export function historyStep(h: WikiHistory, by: -1 | 1): WikiHistory {
  if (!h.paths.length) return h;
  const at = Math.max(0, Math.min(h.paths.length - 1, h.at + by));
  return at === h.at ? h : { ...h, at };
}

/** The page the reader shows: read, failed, or still being read. */
export interface PageState {
  path: string;
  read?: WikiText;
  error?: string;
}

/** The reader's page, the rows whose last read failed, and the number of each page's latest read. */
export interface WikiReads {
  page: PageState | null;
  failed: ReadonlySet<string>;
  latest: Readonly<Record<string, number>>;
}

export const NO_READS: WikiReads = { page: null, failed: new Set(), latest: {} };

/** Read `n` of `path` starts: the reader shows `path` while it is read. */
export function readStarted(r: WikiReads, path: string, n: number): WikiReads {
  return { ...r, page: { path }, latest: { ...r.latest, [path]: n } };
}

/** Read `n` of the page shown starts again, its text staying until the new one is read. */
export function readAgainStarted(r: WikiReads, path: string, n: number): WikiReads {
  return { ...r, latest: { ...r.latest, [path]: n } };
}

/** The change the list gives an open page when that is newer than the text shown, so it is read again; else null. */
export function newerChange(page: PageState | null, listed: WikiPage | undefined): number | null {
  return page?.read && listed?.path === page.path && listed.changed > page.read.changed ? listed.changed : null;
}

/** Read `n` of `path` ended: only a page's latest read changes the reader or its row's mark, whatever order reads end in. */
export function readFinished(r: WikiReads, path: string, n: number, outcome: { read: WikiText } | { error: string }): WikiReads {
  if (r.latest[path] !== n) return r;
  const failed = new Set(r.failed);
  if ("error" in outcome) failed.add(path);
  else failed.delete(path);
  const page = r.page?.path === path ? { path, ...outcome } : r.page;
  return { ...r, page, failed };
}

// What the list says of the sync (X142 10). Host names, paths and file names
// are plain text: never Markdown, HTML or a link.

/** A time of day in this machine's time zone: "14:02". */
function clockTime(ms: number): string {
  const d = new Date(ms);
  return `${String(d.getHours()).padStart(2, "0")}:${String(d.getMinutes()).padStart(2, "0")}`;
}

const sameDay = (a: number, b: number) => longDate(a) === longDate(b);

/** A host's name as shown: without bidi controls; `none` when the daemon gave no name. */
const hostName = (host: string | undefined, none: string) => withoutBidi(host ?? "").trim() || none;

/** The hosts offline now: a member's central host, or the central host's members. */
const hostsAway = (l: Pick<WikiList, "sync" | "offline_hosts">): { host?: string; since?: number }[] => (l.sync?.state === "offline" ? [l.sync] : (l.offline_hosts ?? []));

/** The one quiet line above the list: a host offline, or the central host being caught up with; null in step, and for the first second of catching up (`late` once that has passed), which most rounds take less than. Offline wins. */
export function syncLine(l: Pick<WikiList, "sync" | "offline_hosts">, now: number, late = true): string | null {
  const away = hostsAway(l);
  if (away.length > 1) return `${away.length} hosts are offline`;
  if (away.length === 1) {
    const { host, since } = away[0];
    return `${hostName(host, "The central host")} is offline${since === undefined ? "" : ` since ${sameDay(since, now) ? clockTime(since) : longDate(since)}`}`;
  }
  return late && l.sync?.state === "catching_up" ? `Catching up with ${hostName(l.sync.host, "the central host")}…` : null;
}

/** How soon an open wiki asks for its list again, so the sync line and the marks come and go: 2 s while catching up or while a purge has yet to go through, else 30 s, or sooner when `pages` wait to be indexed. */
export function askAgainIn(l: Pick<WikiList, "sync">, pages: ListAgain | null, purges: readonly Purged[] = []): number {
  return Math.min(l.sync?.state === "catching_up" || purges.length ? 2000 : 30_000, pages?.delay ?? Infinity);
}

/** The line under an open page's title, `changed` its read's change time:
 *  the latest change's day and host, while the list is of the text shown,
 *  else the file's day alone; null when neither is known. */
export function changedLine(changed: number | undefined, listed: WikiPage | undefined): string | null {
  const latest = listedForRead(changed, listed) ? listed.latest : undefined;
  if (latest) return `Changed ${longDate(latest.at)} on ${hostName(latest.host, "another host")}`;
  const at = changed ?? listed?.changed;
  return at === undefined ? null : `Changed ${longDate(at)}`;
}

/** The latest change of a page changed on two hosts: "Latest change on studio-mini at 14:02", or its day when that is not today. */
export function latestLine(latest: NonNullable<WikiPage["latest"]>, now: number): string {
  return `Latest change on ${hostName(latest.host, "another host")}${sameDay(latest.at, now) ? ` at ${clockTime(latest.at)}` : `, ${longDate(latest.at)}`}`;
}

/** The lines the host puts on top of a page changed on two hosts (7a), word for word as `marker` in `synced_transfer.rs` writes them. */
const MARKER = /^(?:> \*\*Changed on two hosts\.\*\* The other version is in `conflicts\/[0-9a-f]{16}\.md` in this wiki\. Keep what you want from it here, then delete this line\.[ \t\r]*(?:\n|$))+/;

/** A page's text without those lines: the app says it above the text. */
export const withoutMarker = (text: string) => text.replace(MARKER, "");

/** A History part's first line, as the daemon reads it (`part_lines` in `team_memory.rs`): the heading or the bold label. */
const HISTORY_LINE = /^(?: {0,3}##[ \t]+history[ \t]*:?[ \t\r]*$|\*\*[ \t]*history[ \t]*:?[ \t]*\*\*)/i;
const FENCE = /^ {0,3}(?:(?:[-*+]|\d+[.)])[ \t]+)?(`{3,}|~{3,})/;

/** A page's text up to its History, and from there on; "" when it has none. Inside a code fence nothing counts. */
export function splitAtHistory(text: string): [string, string] {
  let fence: string | null = null;
  let at = 0;
  for (const line of text.split("\n")) {
    if (fence !== null) {
      const t = line.trim();
      if (t.length >= fence.length && t === fence[0].repeat(t.length)) fence = null;
    } else {
      fence = FENCE.exec(line)?.[1] ?? null;
      if (fence === null && HISTORY_LINE.test(line)) return [text.slice(0, at), text.slice(at)];
    }
    at += line.length + 1;
  }
  return [text, ""];
}

/** A copy set aside as its row shows it. */
export interface CopyRow {
  copy: WikiSetAside;
  /** "5 Dec 2026", or "5 Dec 2026, 13:47" when its page has two of that day. */
  day: string;
  /** The same for a screen reader: "5 December 2026". */
  longDay: string;
  host: string;
  /** Not when its old path is now a name no host sends: such a row opens nothing. */
  opens: boolean;
}

function copyRows(copies: WikiSetAside[], bad: readonly string[]): CopyRow[] {
  return [...copies]
    .sort((a, b) => b.at - a.at)
    .map((copy) => {
      const d = new Date(copy.at);
      const time = copies.some((c) => c !== copy && c.page === copy.page && sameDay(c.at, copy.at)) ? `, ${clockTime(copy.at)}` : "";
      return {
        copy,
        day: longDate(copy.at) + time,
        longDay: `${d.getDate()} ${LONG_MONTHS[d.getMonth()]} ${d.getFullYear()}${time}`,
        host: hostName(copy.host, "another host"),
        opens: !bad.includes(copy.page),
      };
    });
}

const LONG_MONTHS = ["January", "February", "March", "April", "May", "June", "July", "August", "September", "October", "November", "December"];

/** Whether a path holds `query`, as it is or as it is shown. */
function holds(path: string, query: string): boolean {
  const q = query.trim().toLowerCase();
  return path.toLowerCase().includes(q) || visibleName(path).toLowerCase().includes(q);
}

/** The copies set aside of page `path`, newest first: its History shows them. */
export function copiesOf(l: Pick<WikiList, "set_aside">, path: string): CopyRow[] {
  return copyRows((l.set_aside ?? []).filter((c) => c.page === path), []);
}

/** An open copy's row, also once the list lacks the copy. */
export function copyRow(l: Pick<WikiList, "set_aside">, copy: WikiSetAside): CopyRow {
  return copiesOf(l, copy.page).find((c) => c.copy.id === copy.id) ?? copyRows([copy], [])[0];
}

/** What the list says of an open copy's page: listed, deleted, or only not listed, as a list that is not whole may leave it out. */
export function copyPage(l: Pick<WikiList, "pages" | "more"> | null, path: string): "listed" | "deleted" | "not_listed" {
  if (l?.pages.some((p) => p.path === path)) return "listed";
  return !l || l.more ? "not_listed" : "deleted";
}

/** A copy whose page the list lacks, with what its row says of that page. */
export interface MissingCopy extends CopyRow {
  why: "Page deleted" | "Page not listed";
}

/** The copies whose page is not in the list, newest first, or those whose old
 *  path holds `query`: the list's last group. While the list is not whole
 *  none of them is called deleted. */
export function copiesOfMissing(l: Pick<WikiList, "pages" | "more" | "set_aside" | "bad_names">, query = ""): MissingCopy[] {
  const listed = new Set(l.pages.map((p) => p.path));
  const rows = copyRows((l.set_aside ?? []).filter((c) => !listed.has(c.page) && holds(c.page, query)), l.bad_names ?? []);
  return rows.map((r) => ({ ...r, why: l.more ? "Page not listed" : "Page deleted" }));
}

/** The wiki path a copy set aside is read by. */
export const copyPath = (c: Pick<WikiSetAside, "id">) => `conflicts/${c.id}.md`;

/** The names in the wiki no host sends, or those that hold `query`. Each may be a planted link: shown, never opened. */
export function badNames(l: Pick<WikiList, "bad_names">, query = ""): string[] {
  return (l.bad_names ?? []).filter((n) => holds(n, query));
}

/** What a name no host sends says under it: true of a bad name, a link and an unknown project's file alike, as the daemon does not say which it is. */
export const BAD_NAME_HINT = "Not sent to other hosts because of its name, type or folder.";

/** A file's path as plain text: control, bidi and invisible characters as `\u{202e}`. */
export function visibleName(path: string): string {
  return path.replace(/[\p{Cc}\p{Cf}\p{Zl}\p{Zp}]/gu, (c) => `\\u{${c.codePointAt(0)?.toString(16)}}`);
}

const NAME_WHOLE = 24;
const NAME_END = 15;

/** A path in two, to cut it in the middle: the first part may be cut short, the second (the file name, or a long one's end) shows whole. An escape of `visibleName` counts as one character. */
export function middleCut(path: string): [string, string] {
  const slash = path.lastIndexOf("/");
  const name = path.slice(slash + 1).match(/\\u\{[0-9a-f]+\}|./gsu) ?? [];
  const at = name.length <= NAME_WHOLE ? Math.max(slash, 0) : path.length - name.slice(-NAME_END).join("").length;
  return [path.slice(0, at), path.slice(at)];
}

const HELD_LINES = { size: "Over 1 MB, not synced", purged: "Removed from every Mac; this Mac still has its own copy" } as const;

/** What the page at `path` says of being held back from the sync; null when it syncs. Only a copy a purge left can be removed here. */
export function heldOf(l: Pick<WikiList, "held">, path: string): { line: string; removable: boolean } | null {
  const h = l.held?.find((h) => h.path === path);
  return h ? { line: HELD_LINES[h.reason], removable: h.reason === "purged" } : null;
}

/** The pages held back, or those whose path holds `query`, each with why; one the list has opens. */
export function heldRows(l: Pick<WikiList, "held" | "pages">, query = ""): { path: string; line: string; opens: boolean }[] {
  const listed = new Set(l.pages.map((p) => p.path));
  return (l.held ?? []).filter((h) => holds(h.path, query)).map((h) => ({ path: h.path, line: HELD_LINES[h.reason], opens: listed.has(h.path) }));
}

/** Why none of the wiki syncs; null when it does. */
export const pastCapLine = (cap: WikiList["past_cap"]) => (cap === "content" ? "The wiki is over 64 MB, so none of it syncs." : cap === "files" ? "The wiki holds over 5,000 files, so none of it syncs." : null);

/** The Remove of a kept copy: its second click names the page, as what is at that path now is what goes. */
export const removeCopyLabel = (path: string, asked: boolean) => (asked ? `Remove ${visibleName(path)} for good` : "Remove");

/** Removes this Mac's own copy of a page a purge took from every Mac. */
export const removeWikiCopy = (call: WikiCall, workspace: string, path: string) => call<true>("team.wiki_remove_copy", { workspace, path });

/** What a screen reader says for a name no host sends: text, never a button. */
export const badNameLabel = (name: string) => `${visibleName(name)}, not synced, because of its name, type or folder`;

/** The same for a copy set aside in its page's History. */
export const copyLabel = (c: CopyRow) => `Set-aside copy, set aside ${c.longDay} from ${c.host}`;

/** The same for one of a page that is gone or not listed, by its old path. */
export const missingCopyLabel = (c: MissingCopy) => `${visibleName(c.copy.page)}, set-aside copy, ${c.why.toLowerCase()}, set aside ${c.longDay} from ${c.host}`;

// Purge (X142 10b), in the desktop app alone: a page, the copies of one that
// is gone, or the whole wiki leaves every host, with no copy kept.

/** What a purge is of. The paths are the list's own, as the daemon sent them. */
export type Purge = { kind: "page"; path: string; title: string } | { kind: "copies"; path: string } | { kind: "wiki"; pages: number; more: boolean };

/** What a purge at `path` is of, or with null of the whole wiki: the page while the list has one there, else the copies of a page that is gone, which a list that is not whole cannot say; null when there is nothing to purge there. */
export function purgeOf(l: Pick<WikiList, "pages" | "more" | "set_aside">, path: string | null): Purge | null {
  if (path === null) return { kind: "wiki", pages: l.pages.length, more: l.more };
  const page = l.pages.find((p) => p.path === path);
  if (page) return { kind: "page", path: page.path, title: pageTitle(page) };
  const copy = l.more ? undefined : l.set_aside?.find((c) => c.page === path);
  return copy ? { kind: "copies", path: copy.page } : null;
}

/** Whether the app offers a purge at `path`, with null of the whole wiki, and if it does, why it can't be used here. With team files off the daemon takes none: the wiki's says so, and a page has none (12); it never says to turn them on first, as that would send the page to every host. A host that does not say whether they are on offers one while its list has anything of the sync. `account` is the host's: only a central host, which has none above it, purges. */
export function purgeRule(l: Pick<WikiList, "pages" | "team_files" | "sync" | "offline_hosts" | "set_aside" | "bad_names">, account: Pick<AccountInfo, "central"> | undefined, path: string | null): { disabled?: string } | null {
  if (l.team_files === false) return path === null ? { disabled: "Purge works only while wiki sync is on" } : null;
  const synced = l.team_files || l.sync || l.offline_hosts?.length || l.set_aside?.length || l.bad_names?.length || l.pages.some((p) => p.latest);
  if (!account || !synced) return null;
  return account.central === null ? {} : { disabled: `Only the central host, ${hostName(account.central, "another host")}, can purge` };
}

const PURGE_ACTIONS: Record<Purge["kind"], string> = { page: "Purge page", copies: "Purge copies", wiki: "Purge wiki" };

/** A purge's button, and with "…" its menu item. */
export const purgeAction = (p: Purge) => PURGE_ACTIONS[p.kind];

/** What the purge dialog says. */
export interface PurgeWords {
  title: string;
  /** The page's path, above the body: two pages may share a title. */
  path: string | null;
  body: string;
  /** A last paragraph, while a host is offline. */
  offline: string | null;
  /** The alert's first line when it failed. */
  failed: string;
}

/** The purge dialog's words; plain text, as a page's title and path are teammate-written. The whole wiki holds more than this host lists: the pages of projects it does not know go too. */
export function purgeWords(p: Purge, workspace: string, l: Pick<WikiList, "sync" | "offline_hosts">): PurgeWords {
  const away = hostsAway(l);
  const what = { wiki: "these pages", copies: "the copies", page: "the page" }[p.kind];
  const offline =
    away.length > 1
      ? `${away.length} hosts are offline. If their work matters, cancel and let them sync first. Otherwise they remove ${what} when they're back.`
      : away.length === 1
        ? `${hostName(away[0].host, "The central host")} is offline. If its work matters, cancel and let it sync first. Otherwise it removes ${what} when it's back.`
        : null;
  const end = "that other hosts haven't synced yet are removed too, and no copy is kept. It can't be undone.";
  if (p.kind === "wiki") {
    const listed = p.pages === 1 && !p.more ? "one" : `${p.pages.toLocaleString("en-US")}${p.more ? "+" : ""}`;
    const all = p.pages ? `: the ${listed} listed here and any from` : ", including any from";
    return {
      title: `Purge the whole wiki of ${workspace}?`,
      path: null,
      body: `This removes every page of the wiki on every host${all} projects this host doesn't have, along with their day copies and set-aside copies. Changes and new pages ${end}`,
      offline,
      failed: "Couldn't purge the wiki",
    };
  }
  if (p.kind === "copies") {
    return {
      title: `Purge the copies of "${visibleName(p.path)}"?`,
      path: null,
      body: `This removes the page at this path from the wiki of ${workspace}, if there is one, along with all its set-aside copies and day copies, on every host. Changes to this page ${end}`,
      offline,
      failed: "Couldn't purge the copies",
    };
  }
  return {
    title: `Purge "${p.title}"?`,
    path: visibleName(p.path),
    body: `This removes the page from the wiki of ${workspace} on every host, along with its day copies and set-aside copies. Changes to it ${end}`,
    offline,
    failed: "Couldn't purge the page",
  };
}

/** The dialog's text, a paragraph each. */
export const purgeMessage = (w: PurgeWords) => [w.path, w.body, w.offline].filter((p) => p !== null).join("\n\n");

/** The dialog's buttons; while the purge runs it can only be left, not called back. */
export const purgeButtons = (p: Purge, running: boolean) => (running ? { action: "Purging…", cancel: "Close" } : { action: purgeAction(p), cancel: "Cancel" });

/** Whether a purge may go: the whole wiki's only once the workspace's name is typed. */
export const purgeConfirmed = (p: Purge, workspace: string, typed: string) => p.kind !== "wiki" || (typed.trim() !== "" && typed.trim() === workspace.trim());

export const purgeWiki = (call: WikiCall, workspace: string, p: Purge) => call<true>("team.purge_folder", (p.kind === "wiki" ? { workspace } : { workspace, path: p.path }) satisfies TeamPurgeFolder);

/** A purge the daemon took, at `at`: of a path, or with null of the whole wiki. */
export interface Purged {
  path: string | null;
  at: number;
}

/** How long a purged page may still be listed, as the daemon removes it in its next round. */
const PURGE_FOR = 30_000;

/** The list less what was purged, and the purges it still showed: gone from the list for good, or not within 30 s, a purge is waited for no more. */
export function lessPurged(l: WikiList, purges: readonly Purged[], now: number): { list: WikiList; waiting: Purged[] } {
  const reaches = (p: Purged, path: string) => p.path === null || p.path === path;
  const waiting = purges.filter((p) => now - p.at < PURGE_FOR && (l.pages.some((x) => reaches(p, x.path)) || !!l.set_aside?.some((c) => reaches(p, c.page))));
  if (!waiting.length) return { list: l, waiting };
  const left = (path: string) => !waiting.some((p) => reaches(p, path));
  return { list: { ...l, pages: l.pages.filter((p) => left(p.path)), set_aside: l.set_aside?.filter((c) => left(c.page)) }, waiting };
}

/** The history without the entries in `gone`, at the one read before them, else the one after. */
export function historyWithout(h: WikiHistory, gone: ReadonlySet<string>): WikiHistory {
  const paths: string[] = [];
  let at = -1;
  h.paths.forEach((path, i) => {
    if (!gone.has(path) && path !== paths.at(-1)) paths.push(path);
    if (i <= h.at) at = paths.length - 1;
  });
  return { at: at < 0 && paths.length ? 0 : at, paths };
}
