// The team wiki's page (X142 phase 4): grouping, titles, dates and search
// hits. No desktop-only imports, so the phone can use it through @desktop.
import type { WikiHits, WikiList, WikiPage, WikiText } from "./protocol";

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

/** A row's name for a screen reader: "Release process, stale, no change since 2 Aug 2026". */
export function rowLabel(p: WikiPage, now: number): string {
  const since = staleSince(p, now);
  return `${pageTitle(p)}, ${since ? `stale, ${since}` : `changed ${longDate(p.changed)}`}`;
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

/** "Personal · 13 pages · written by the team, read only here". */
export function headLine(workspace: string, pages: number, more: boolean): string {
  const count = pages === 0 && !more ? "" : `${pageCount(pages, more)} · `;
  return `${workspace} · ${count}written by the team, read only here`;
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

/** The page the wiki opens on: the index, else the first page; null with none. */
export function firstPage(pages: WikiPage[]): string | null {
  return (pages.find((p) => p.group === "index") ?? pages[0])?.path ?? null;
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

/** Read `n` of `path` ended: only a page's latest read changes the reader or its row's mark, whatever order reads end in. */
export function readFinished(r: WikiReads, path: string, n: number, outcome: { read: WikiText } | { error: string }): WikiReads {
  if (r.latest[path] !== n) return r;
  const failed = new Set(r.failed);
  if ("error" in outcome) failed.add(path);
  else failed.delete(path);
  const page = r.page?.path === path ? { path, ...outcome } : r.page;
  return { ...r, page, failed };
}
