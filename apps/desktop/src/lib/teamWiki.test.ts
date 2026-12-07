import { describe, expect, it } from "vitest";
import { markParts } from "./artifacts";
import { firstPage, groupLabel, headLine, pageCount, shownRows, historyGo, historyStep, searchLine, searchNote, unavailableLine, hitGroups, wikiLink, isStale, staleSince, longDate, pageTitle, readFailHint, rowLabel, shortAge, wikiGroups } from "./teamWiki";
import { ageWords, hitText, listAgain, permanentLine, readerStaleSince, listAgainAfterFailure, NO_READS, readFinished, readStarted } from "./teamWiki";

const page = (path: string, title: string, changed = 0, group?: "index" | "team" | "project", project?: string) => ({
  path,
  title,
  changed,
  group: group ?? (path === "index.md" ? "index" : path.startsWith("team/") ? "team" : "project"),
  ...(project ? { project } : {}),
});

describe("wikiGroups", () => {
  it("puts the index first, then Team-wide, then each project, as the daemon listed them", () => {
    const pages = [
      page("index.md", "Index"),
      page("team/code-review.md", "Code review"),
      page("team/release-process.md", "Release process"),
      page("projects/api/charts.md", "Charts", 0, "project", "api"),
      page("projects/web/design-system.md", "Design system", 0, "project", "web"),
      page("projects/web/mobile-release.md", "Mobile release", 0, "project", "web"),
    ];
    expect(wikiGroups(pages).map((g) => [g.label, g.pages.map((p) => p.path)])).toEqual([
      ["", ["index.md"]],
      ["Team-wide", ["team/code-review.md", "team/release-process.md"]],
      ["api", ["projects/api/charts.md"]],
      ["web", ["projects/web/design-system.md", "projects/web/mobile-release.md"]],
    ]);
  });

  it("leaves out a group with no page", () => {
    expect(wikiGroups([page("projects/web/a.md", "A", 0, "project", "web")]).map((g) => g.label)).toEqual(["web"]);
  });
});

describe("pageTitle", () => {
  it("shows the page's own title", () => {
    expect(pageTitle(page("team/naming.md", "How we name things"))).toBe("How we name things");
  });

  it("turns a file-name title into words", () => {
    expect(pageTitle(page("team/release-process.md", "release-process"))).toBe("Release process");
    expect(pageTitle(page("projects/web/design_system.md", "design_system", 0, "project", "web"))).toBe("Design system");
  });

  it("falls back to the file name when the title shows as blank", () => {
    expect(pageTitle(page("team/hosts.md", "\u200b\u200b"))).toBe("Hosts");
    expect(pageTitle(page("team/hosts.md", "\ufeff \u200d"))).toBe("Hosts");
    expect(pageTitle(page("index.md", "\u2060"))).toBe("Index");
  });

  it("trims a trailing joiner or a lone regional indicator the daemon's cut left", () => {
    expect(pageTitle(page("team/a.md", "Release \u{1F469}\u200d"))).toBe("Release \u{1F469}");
    expect(pageTitle(page("team/a.md", "Flags \u{1F1F5}\u{1F1F1}\u{1F1E9}"))).toBe("Flags \u{1F1F5}\u{1F1F1}");
    expect(pageTitle(page("team/a.md", "Flag \u{1F1F5}\u{1F1F1}"))).toBe("Flag \u{1F1F5}\u{1F1F1}");
  });

  it("calls the index Index, whatever its heading", () => {
    expect(pageTitle(page("index.md", "Team wiki"))).toBe("Index");
  });

  it("falls back to the file name when the title is bidi controls only", () => {
    expect(pageTitle(page("team/hosts.md", "\u202e\u2066\u2069"))).toBe("Hosts");
  });

  it("drops the bidi controls that would reorder a title: overrides, embeddings, isolates and marks", () => {
    expect(pageTitle(page("team/a.md", "safe \u202etxt.exe"))).toBe("safe txt.exe");
    expect(pageTitle(page("team/a.md", "a\u202ab\u202bc\u202cd\u202de\u2066f\u2067g\u2068h\u2069i\u200ej\u200fk\u061cl"))).toBe("abcdefghijkl");
  });
});

// 2026-12-06 12:00 UTC; the times below are at noon UTC, the same day in any zone from -11 to +11.
const NOW = 1_796_558_400_000;
// Noon of a day in this machine's time zone, for what is said as a day there.
const noon = (y: number, month: number, d: number) => new Date(y, month - 1, d, 12).getTime();

describe("dates", () => {
  it("says how long ago a page changed, short", () => {
    expect(shortAge(NOW - 20 * 60_000, NOW)).toBe("now");
    expect(shortAge(1_796_547_600_000, NOW)).toBe("3 h");
    expect(shortAge(1_796_385_600_000, NOW)).toBe("2 d");
    expect(shortAge(1_795_435_200_000, NOW)).toBe("13 d");
    expect(shortAge(1_795_348_800_000, NOW)).toBe("2 wk");
    expect(shortAge(1_791_460_800_000, NOW)).toBe("8 wk");
    expect(shortAge(1_791_374_400_000, NOW)).toBe("2 mo");
    expect(shortAge(1_785_672_000_000, NOW)).toBe("4 mo");
    expect(shortAge(1_761_998_400_000, NOW)).toBe("1 yr");
  });

  it("says how long ago a page changed, in words, for a screen reader", () => {
    expect(ageWords(NOW - 20 * 60_000, NOW)).toBe("just now");
    expect(ageWords(NOW - 3_600_000, NOW)).toBe("1 hour ago");
    expect(ageWords(1_796_547_600_000, NOW)).toBe("3 hours ago");
    expect(ageWords(NOW - 86_400_000, NOW)).toBe("1 day ago");
    expect(ageWords(1_796_385_600_000, NOW)).toBe("2 days ago");
    expect(ageWords(1_795_348_800_000, NOW)).toBe("2 weeks ago");
    expect(ageWords(1_785_672_000_000, NOW)).toBe("4 months ago");
    expect(ageWords(1_761_998_400_000, NOW)).toBe("1 year ago");
  });

  it("says a page's day in words", () => {
    expect(longDate(noon(2026, 8, 2))).toBe("2 Aug 2026");
    expect(longDate(noon(2026, 12, 4))).toBe("4 Dec 2026");
  });

  it("calls a page with no History day stale from 90 days without a change", () => {
    expect(isStale({ changed: 1_788_782_400_000 }, NOW)).toBe(true);
    expect(isStale({ changed: 1_788_868_800_000 }, NOW)).toBe(false);
  });

  it("marks no page stale that the host's index has not read yet, however old its file (5f)", () => {
    const now = new Date(2026, 11, 6, 12).getTime();
    const old = new Date(2026, 1, 3, 12).getTime();
    expect(isStale({ changed: old, pending: true }, now)).toBe(false);
    expect(staleSince({ changed: old, pending: true }, now)).toBe(null);
    // Once read, the old file counts again.
    expect(staleSince({ changed: old }, now)).toBe("no change since 3 Feb 2026");
  });

  it("counts stale from the page's newest History day, and says which day it counts from", () => {
    const now = new Date(2026, 11, 6, 12).getTime();
    const fresh = new Date(2026, 11, 5, 12).getTime();
    expect(isStale({ changed: fresh, history: "2026-09-07" }, now)).toBe(true);
    expect(isStale({ changed: fresh, history: "2026-09-08" }, now)).toBe(false);
    expect(staleSince({ changed: fresh, history: "2026-08-02" }, now)).toBe("no History entry since 2 Aug 2026");
    // A year below 100 is that year, not 19xx.
    expect(staleSince({ changed: fresh, history: "0099-01-01" }, now)).toBe("no History entry since 1 Jan 99");
    expect(staleSince({ changed: new Date(2026, 1, 3, 12).getTime(), history: "2026-11-30" }, now)).toBe(null);
    expect(staleSince({ changed: new Date(2026, 1, 3, 12).getTime() }, now)).toBe("no change since 3 Feb 2026");
    expect(rowLabel({ ...page("team/release-process.md", "Release process", fresh), history: "2026-08-02" }, now)).toBe(
      "Release process, stale, no History entry since 2 Aug 2026",
    );
    expect(rowLabel({ ...page("team/naming.md", "Naming", new Date(2026, 1, 3, 12).getTime()), history: "2026-11-30" }, now)).toBe("Naming, changed 3 Feb 2026");
  });

  it("names a row for a screen reader with its state and day", () => {
    const now = new Date(2026, 11, 6, 12).getTime();
    expect(rowLabel(page("team/release-process.md", "Release process", new Date(2026, 7, 2, 12).getTime()), now)).toBe(
      "Release process, stale, no change since 2 Aug 2026",
    );
    expect(rowLabel(page("index.md", "Index", new Date(2026, 11, 4, 12).getTime()), now)).toBe("Index, changed 4 Dec 2026");
  });
});

const PAGES = [
  page("index.md", "Index"),
  page("team/naming.md", "Naming"),
  page("team/release-process.md", "Release process"),
  page("projects/web/mobile-release.md", "Mobile release", 0, "project", "web"),
];

describe("hitGroups", () => {
  it("groups hits by page, pages in the list's order, lines as found", () => {
    const hits = [
      { path: "projects/web/mobile-release.md", line: 4, text: "release with fastlane" },
      { path: "team/release-process.md", line: 2, text: "how a release goes" },
      { path: "team/release-process.md", line: 9, text: "- 2026-12-03 moved release" },
      { path: "index.md", line: 3, text: "[Release process](team/release-process.md)" },
    ];
    const groups = hitGroups(hits, PAGES);
    expect(groups.map((g) => [g.label, g.pages.map((h) => [h.page.path, h.lines.map((l) => l.line)])])).toEqual([
      ["", [["index.md", [3]]]],
      ["Team-wide", [["team/release-process.md", [2, 9]]]],
      ["web", [["projects/web/mobile-release.md", [4]]]],
    ]);
  });

  it("skips a line that only repeats the page's title, keeping the page", () => {
    const hits = [
      { path: "team/release-process.md", line: 1, text: "# Release process" },
      { path: "team/release-process.md", line: 5, text: "a release needs two approvals" },
      { path: "projects/web/mobile-release.md", line: 1, text: "# **Mobile release**" },
    ];
    expect(hitGroups(hits, PAGES).map((g) => g.pages.map((h) => [h.page.path, h.lines.map((l) => l.text)]))).toEqual([
      [["team/release-process.md", ["a release needs two approvals"]]],
      [["projects/web/mobile-release.md", []]],
    ]);
  });

  it("skips a title line when the title itself holds emphasis marks", () => {
    const pages = [page("team/bold.md", "**Bold** title")];
    const hits = [{ path: "team/bold.md", line: 1, text: "# **Bold** title" }];
    expect(hitGroups(hits, pages).map((g) => g.pages.map((h) => h.lines.length))).toEqual([[0]]);
  });

  it("leaves out a hit on a page the list does not hold", () => {
    expect(hitGroups([{ path: "team/gone.md", line: 1, text: "x" }], PAGES)).toEqual([]);
  });
});

describe("hitText", () => {
  it("shows a search line as text, without Markdown or addresses", () => {
    expect(hitText("# Release process")).toBe("Release process");
    expect(hitText("## Current")).toBe("Current");
    expect(hitText("- 2026-12-03 moved release to fastlane")).toBe("2026-12-03 moved release to fastlane");
    expect(hitText("3. Tag the build")).toBe("Tag the build");
    expect(hitText("> Ask Bob first")).toBe("Ask Bob first");
    expect(hitText("| Release | Mobile | team/release-process.md |")).toBe("Release · Mobile · team/release-process.md");
    expect(hitText("|---|---|")).toBe("");
    expect(hitText("Start at [Release process](team/release-process.md) and [Code review](team/code-review.md).")).toBe(
      "Start at Release process and Code review.",
    );
    expect(hitText("![Release flow](https://example.com/flow.png)")).toBe("Release flow");
    expect(hitText("- [Runbook](https://example.com/runbook) and <https://example.com/x> or https://example.com/y.")).toBe("Runbook and or");
  });

  it("drops the bidi controls that would reorder a search line", () => {
    expect(hitText("The bidi line: report \u202ebidineedle.exe here.")).toBe("The bidi line: report bidineedle.exe here.");
    expect(hitText("\u2067rtl\u2069 and \u200fmark\u061c")).toBe("rtl and mark");
  });

  it("shows emphasis, code and inline HTML as their text, and keeps a word's own underscores and a lone star", () => {
    expect(hitText("**needle** bold and `code needle`")).toBe("needle bold and code needle");
    expect(hitText("__under__ and _it_ and *em*")).toBe("under and it and em");
    expect(hitText("<b>needle</b> html line<br/>")).toBe("needle html line");
    expect(hitText("snake_case and 2 * 3")).toBe("snake_case and 2 * 3");
    expect(hitText("build__id and é_nom and _énorme_ and **été**")).toBe("build__id and é_nom and énorme and été");
  });

  it("shows a line whose match went with a stripped address or tag without a highlight", () => {
    const shown = (line: string, query: string) => markParts(hitText(line), query);
    expect(shown("Docs at https://acme.dev/release-notes", "release")).toEqual([{ text: "Docs at", mark: false }]);
    expect(shown('<span title="release">Ship it</span> on Friday', "release")).toEqual([{ text: "Ship it on Friday", mark: false }]);
    expect(shown("**Release** on Friday", "release")).toEqual([
      { text: "Release", mark: true },
      { text: " on Friday", mark: false },
    ]);
  });

  it("drops a link or address the daemon's window cut short", () => {
    expect(hitText("![Release flow](https://example.com/flo")).toBe("Release flow");
    expect(hitText("see [the release runb")).toBe("see the release runb");
    expect(hitText("ship.](https://example.com/a) then release")).toBe("ship. then release");
  });
});

describe("wikiLink", () => {
  it("finds the page a link names, from the page it is on", () => {
    expect(wikiLink("team/naming.md", "index.md", PAGES)).toBe("team/naming.md");
    expect(wikiLink("naming.md#rules", "team/release-process.md", PAGES)).toBe("team/naming.md");
    expect(wikiLink("../../team/naming.md", "projects/web/mobile-release.md", PAGES)).toBe("team/naming.md");
    expect(wikiLink("/index.md", "team/naming.md", PAGES)).toBe("index.md");
    expect(wikiLink("./release%20process.md", "team/naming.md", [page("team/release process.md", "R")])).toBe(
      "team/release process.md",
    );
  });

  it("is no wiki link for a web address, an anchor, a page the list lacks or a path out of the wiki", () => {
    expect(wikiLink("https://example.com/a.md", "index.md", PAGES)).toBeNull();
    expect(wikiLink("#rules", "index.md", PAGES)).toBeNull();
    expect(wikiLink("team/gone.md", "index.md", PAGES)).toBeNull();
    expect(wikiLink("../index.md", "index.md", PAGES)).toBeNull();
  });
});

describe("lines", () => {
  it("heads the page with the workspace and how many pages", () => {
    expect(headLine("Personal", 13, false)).toBe("Personal · 13 pages · written by the team, read only here");
    expect(headLine("Personal", 1, false)).toBe("Personal · 1 page · written by the team, read only here");
    expect(headLine("Personal", 5000, true)).toBe("Personal · 5,000+ pages · written by the team, read only here");
    expect(headLine("Personal", 0, false)).toBe("Personal · written by the team, read only here");
  });

  it("counts pages for the Memory tab's row", () => {
    expect(pageCount(17, false)).toBe("17 pages");
    expect(pageCount(1, false)).toBe("1 page");
    expect(pageCount(1, true)).toBe("1+ pages");
  });

  it("writes a count of thousands with a separator", () => {
    expect(pageCount(5001, true)).toBe("5,001+ pages");
    expect(pageCount(1234, false)).toBe("1,234 pages");
    expect(pageCount(999, false)).toBe("999 pages");
  });

  it("says how many pages a search found", () => {
    expect(searchLine("release", 6)).toBe('6 pages mention "release"');
    expect(searchLine("release", 1234)).toBe('1,234 pages mention "release"');
    expect(searchLine("release", 1)).toBe('1 page mentions "release"');
    expect(searchLine("kubernetes", 0)).toBe('No page mentions "kubernetes"');
  });

  it("counts the pages found exactly, and notes apart when a cap stopped the search", () => {
    expect(searchLine("the", 17)).toBe('17 pages mention "the"');
    expect(searchNote(true)).toBe("There may be more matches.");
    expect(searchNote(false)).toBeNull();
  });

  it("advises trying again on a page that failed to read, but not on one that is gone", () => {
    expect(readFailHint("no such page")).toBeNull();
    expect(readFailHint("the page is not UTF-8 text")).toBe("The other pages read fine. The file may be half written; try again in a moment.");
  });

  it("says why the wiki is unavailable, by the daemon's reason", () => {
    expect(unavailableLine("folders")).toBe(
      "The team's wiki is unavailable on this Mac: a wiki folder is missing or is a link to another folder",
    );
    expect(unavailableLine("path")).toBe(
      "The team's wiki is unavailable on this Mac: its path holds a character a chat's rules read as a pattern",
    );
    expect(unavailableLine("contents")).toBe(
      "The team's wiki is unavailable on this Mac: it holds something that is not a page",
    );
    expect(unavailableLine("size")).toBe(
      "The team's wiki is unavailable on this Mac: it is too big to hand to teammates (over 5,000 entries, or folders too deep)",
    );
    expect(unavailableLine(undefined, "Studio Mac")).toBe("The team's wiki is unavailable on Studio Mac");
  });
});

describe("the page's choices", () => {
  it("opens on the index, or the first page without one", () => {
    expect(firstPage(PAGES)).toBe("index.md");
    expect(firstPage(PAGES.slice(1))).toBe("team/naming.md");
    expect(firstPage([])).toBeNull();
  });

  it("names a page's group for the path line", () => {
    expect(PAGES.map(groupLabel)).toEqual([null, "Team-wide", "Team-wide", "web"]);
  });

  it("shows 8 rows of a group until it is opened whole", () => {
    const many = Array.from({ length: 10 }, (_, i) => page(`team/p${i}.md`, `P${i}`));
    const [team] = wikiGroups(many);
    expect(shownRows(team, false)).toEqual({ rows: many.slice(0, 8), showAll: 10 });
    expect(shownRows(team, true)).toEqual({ rows: many, showAll: 0 });
    expect(shownRows(wikiGroups(many.slice(0, 8))[0], false)).toEqual({ rows: many.slice(0, 8), showAll: 0 });
  });

  it("goes back and forward through the pages read, a new page dropping the ones ahead", () => {
    let h = historyGo({ at: -1, paths: [] }, "index.md");
    h = historyGo(h, "team/naming.md");
    h = historyGo(h, "team/naming.md");
    expect(h).toEqual({ at: 1, paths: ["index.md", "team/naming.md"] });
    h = historyStep(h, -1);
    expect(h.paths[h.at]).toBe("index.md");
    expect(historyStep(h, -1)).toEqual(h);
    h = historyGo(h, "team/release-process.md");
    expect(h).toEqual({ at: 1, paths: ["index.md", "team/release-process.md"] });
    expect(historyStep(h, 1)).toEqual(h);
  });

  it("stays at no page when Back or Forward comes before any page", () => {
    const none = { at: -1, paths: [] };
    expect(historyStep(none, -1)).toEqual({ at: -1, paths: [] });
    expect(historyStep(none, 1)).toEqual({ at: -1, paths: [] });
  });
});

describe("reads", () => {
  const text = (t: string) => ({ text: t, changed: 0, cut: false });

  it("keeps a page's latest read whatever order its reads finish in", () => {
    // A, then B, then A again: the first read of A fails after the second came back.
    let r = readStarted(NO_READS, "team/a.md", 1);
    r = readStarted(r, "team/b.md", 2);
    r = readStarted(r, "team/a.md", 3);
    r = readFinished(r, "team/a.md", 3, { read: text("second") });
    r = readFinished(r, "team/a.md", 1, { error: "gone" });
    expect(r.page).toEqual({ path: "team/a.md", read: text("second") });
    expect([...r.failed]).toEqual([]);
  });

  it("marks a row that could not be read, and clears it once a read of it works", () => {
    let r = readStarted(NO_READS, "team/b.md", 1);
    r = readStarted(r, "team/a.md", 2);
    r = readFinished(r, "team/b.md", 1, { error: "gone" });
    expect(r.page).toEqual({ path: "team/a.md" });
    expect([...r.failed]).toEqual(["team/b.md"]);
    r = readStarted(r, "team/b.md", 3);
    r = readFinished(r, "team/b.md", 3, { read: text("back") });
    expect(r.page).toEqual({ path: "team/b.md", read: text("back") });
    expect([...r.failed]).toEqual([]);
  });

  it("shows a failed read of the page shown as its error", () => {
    const r = readFinished(readStarted(NO_READS, "team/a.md", 1), "team/a.md", 1, { error: "no such page" });
    expect(r.page).toEqual({ path: "team/a.md", error: "no such page" });
  });
});

describe("listAgain", () => {
  const page = (path: string, pending?: boolean) => ({ path, group: "team" as const, title: path, changed: 0, ...(pending ? { pending } : {}) });
  const waiting = { pages: [page("index.md"), page("team/new.md", true)] };
  /** The waits the app keeps while the same pages stay pending, each list arriving when the last wait ends. */
  const waits = (list: typeof waiting, start = 0) => {
    const out: number[] = [];
    let now = start;
    let last = listAgain(list, null, now);
    while (last && out.length < 20) {
      out.push(last.delay);
      now += last.delay;
      last = listAgain(list, last, now);
    }
    return out;
  };

  it("asks again in 2 s, then doubles the wait up to 30 s, and stops once the same pages have waited 2 minutes (5f, Kevin P1)", () => {
    expect(waits(waiting)).toEqual([2000, 4000, 8000, 16000, 30000, 30000, 30000]);
  });

  it("starts again at 2 s when other pages are pending, and asks no more once none is", () => {
    const first = listAgain(waiting, null, 0);
    const later = listAgain(waiting, first, 2000);
    expect(later?.delay).toBe(4000);
    const other = { pages: [page("index.md"), page("team/other.md", true)] };
    expect(listAgain(other, later, 6000)?.delay).toBe(2000);
    expect(listAgain({ pages: [page("index.md"), page("team/new.md")] }, later, 6000)).toBeNull();
    expect(listAgain({ pages: [] }, null, 0)).toBeNull();
  });

  it("asks again while the open page's read is newer than the list, and once the list has it the page's line shows", () => {
    const old = Date.UTC(2025, 0, 2);
    const now = Date.UTC(2026, 0, 2);
    const listed = { pages: [{ ...page("team/rules.md"), changed: old, permanent: true }] };
    const open = { path: "team/rules.md", changed: old + 1 };
    // Edited since the list was read: no line yet, and the list is asked for again, on the same waits.
    expect(permanentLine(open.changed, listed.pages[0])).toBeNull();
    const out: number[] = [];
    let t = 0;
    let last = listAgain(listed, null, t, open);
    while (last && out.length < 20) {
      out.push(last.delay);
      t += last.delay;
      last = listAgain(listed, last, t, open);
    }
    expect(out).toEqual([2000, 4000, 8000, 16000, 30000, 30000, 30000]);
    // The list now has that change: no more asks, and the line is back.
    const caught = { pages: [{ ...listed.pages[0], changed: old + 1 }] };
    expect(listAgain(caught, last, t, open)).toBeNull();
    expect(permanentLine(open.changed, caught.pages[0])?.text).toBe("Permanent · doesn't go stale");
    // A read the list is already newer than, or the same, asks nothing.
    expect(listAgain(listed, null, 0, { path: "team/rules.md", changed: old })).toBeNull();
    expect(listAgain(listed, null, 0, { path: "team/rules.md", changed: old - 1 })).toBeNull();
    expect(readerStaleSince(old + 1, caught.pages[0], now)).toBeNull();
  });

  it("keeps asking after an ask that failed, on the same waits and within the same 2 minutes", () => {
    const out: number[] = [];
    let now = 0;
    let last = listAgain(waiting, null, now);
    while (last && out.length < 20) {
      out.push(last.delay);
      now += last.delay;
      last = listAgainAfterFailure(last, now);
    }
    expect(out).toEqual([2000, 4000, 8000, 16000, 30000, 30000, 30000]);
  });
});

describe("readerStaleSince", () => {
  const now = new Date(2026, 11, 6).getTime();
  const old = new Date(2026, 0, 2).getTime();
  const listed = { path: "team/release.md", group: "team" as const, title: "Release", changed: old, history: "2026-01-02" };
  it("dates an open page from its listed History day, and marks none the list lacks or the host has not indexed yet (5f)", () => {
    expect(readerStaleSince(old, listed, now)).toBe("no History entry since 2 Jan 2026");
    expect(readerStaleSince(old, undefined, now)).toBeNull();
    expect(readerStaleSince(old, { ...listed, history: undefined, pending: true }, now)).toBeNull();
  });
});

describe("permanent pages (5g)", () => {
  const now = new Date(2026, 11, 6).getTime();
  const old = new Date(2025, 0, 2).getTime();
  const page = { path: "team/naming.md", group: "team" as const, title: "Naming", changed: old, history: "2025-01-02", permanent: true };
  it("never marks a permanent page stale, however old its History day or file, and keeps the 90-day rule for every other page", () => {
    expect(isStale(page, now)).toBe(false);
    expect(isStale({ ...page, history: undefined }, now)).toBe(false);
    expect(readerStaleSince(old, page, now)).toBeNull();
    expect(isStale({ ...page, permanent: false }, now)).toBe(true);
    expect(readerStaleSince(old, { ...page, permanent: undefined }, now)).toBe("no History entry since 2 Jan 2025");
    // The page changed since the list was read: its listed state is not this text's.
    expect(readerStaleSince(old + 1, page, now)).toBeNull();
  });

  it("gives an open permanent page its Permanent line and spoken label, and no other page any", () => {
    expect(permanentLine(old, page)).toEqual({ text: "Permanent · doesn't go stale", label: "Permanent, doesn't go stale" });
    expect(permanentLine(old, { ...page, permanent: false })).toBeNull();
    expect(permanentLine(old, undefined)).toBeNull();
    // Opened after it changed: the list's Permanent may be gone from this text.
    expect(permanentLine(old + 1, page)).toBeNull();
  });
});
