import { describe, expect, it } from "vitest";
import { markParts } from "./artifacts";
import { firstPage, groupLabel, headLine, pageCount, shownRows, historyGo, historyStep, searchLine, searchNote, unavailableLine, hitGroups, wikiLink, isStale, staleSince, longDate, pageTitle, readFailHint, rowLabel, shortAge, wikiGroups } from "./teamWiki";
import { BAD_NAME_HINT, askAgainIn, badNames, copiesOf, copyPage, copyRow, copiesOfMissing, middleCut, splitAtHistory, visibleName } from "./teamWiki";
import { changedLine, latestLine, syncLine, withoutMarker } from "./teamWiki";
import { badNameLabel, copyLabel, missingCopyLabel } from "./teamWiki";
import { historyWithout, lessPurged, newerChange, purgeAction, purgeButtons, purgeMessage, readAgainStarted, purgeConfirmed, purgeOf, purgeRule, purgeWords } from "./teamWiki";
import { heldOf, heldRows, pastCapLine, removeCopyLabel, removeWikiCopy } from "./teamWiki";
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
    expect(headLine("Personal", 13, false).join("")).toBe("Personal · 13 pages · written by the team, read only here");
    expect(headLine("Personal", 1, false).join("")).toBe("Personal · 1 page · written by the team, read only here");
    expect(headLine("Personal", 5000, true).join("")).toBe("Personal · 5,000+ pages · written by the team, read only here");
    expect(headLine("Personal", 0, false).join("")).toBe("Personal · written by the team, read only here");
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

  it("opens on the page asked for, or as ever when the list lacks it", () => {
    expect(firstPage(PAGES, "team/naming.md")).toBe("team/naming.md");
    expect(firstPage(PAGES, "team/gone.md")).toBe("index.md");
    expect(firstPage([], "team/naming.md")).toBeNull();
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

describe("the sync line (10)", () => {
  const now = new Date(2026, 11, 5, 15, 30).getTime();
  const today = new Date(2026, 11, 5, 14, 2).getTime();
  const before = new Date(2026, 11, 3, 14, 2).getTime();

  it("says which host is offline and since when, by the day when that is not today", () => {
    expect(syncLine({ sync: { state: "offline", since: today, host: "studio-mini" } }, now)).toBe("studio-mini is offline since 14:02");
    expect(syncLine({ sync: { state: "offline", since: before, host: "studio-mini" } }, now)).toBe("studio-mini is offline since 3 Dec 2026");
    expect(syncLine({ sync: { state: "offline", host: "studio-mini" } }, now)).toBe("studio-mini is offline");
    expect(syncLine({ sync: { state: "offline", since: today } }, now)).toBe("The central host is offline since 14:02");
    expect(syncLine({ offline_hosts: [{ host: "studio-mac", since: today }] }, now)).toBe("studio-mac is offline since 14:02");
    expect(syncLine({ offline_hosts: [{ host: "studio-mac", since: today }, { host: "air", since: before }] }, now)).toBe("2 hosts are offline");
  });

  it("says whom it catches up with, and nothing once in step", () => {
    expect(syncLine({ sync: { state: "catching_up", since: today, host: "studio-mini" } }, now)).toBe("Catching up with studio-mini…");
    expect(syncLine({ sync: { state: "catching_up" } }, now)).toBe("Catching up with the central host…");
    expect(syncLine({}, now)).toBeNull();
    expect(syncLine({ offline_hosts: [] }, now)).toBeNull();
  });

  it("holds back the catching up line for its first second, and no offline line", () => {
    expect(syncLine({ sync: { state: "catching_up", host: "studio-mini" } }, now, false)).toBeNull();
    expect(syncLine({ sync: { state: "catching_up", host: "studio-mini" } }, now, true)).toBe("Catching up with studio-mini…");
    expect(syncLine({ sync: { state: "offline", host: "studio-mini" } }, now, false)).toBe("studio-mini is offline");
  });

  it("asks for an open wiki's list again every 2 s while catching up, else every 30 s, or sooner for a page not indexed yet", () => {
    expect(askAgainIn({ sync: { state: "catching_up" } }, null)).toBe(2000);
    expect(askAgainIn({ sync: { state: "offline" } }, null)).toBe(30_000);
    expect(askAgainIn({}, null)).toBe(30_000);
    expect(askAgainIn({}, { pending: "team/a.md", delay: 8000, since: 0 })).toBe(8000);
    expect(askAgainIn({ sync: { state: "catching_up" } }, { pending: "team/a.md", delay: 8000, since: 0 })).toBe(2000);
  });
});

describe("who changed a page last (10)", () => {
  const now = new Date(2026, 11, 5, 15, 30).getTime();
  const at = new Date(2026, 11, 3, 14, 2).getTime();
  const taken = new Date(2026, 11, 4, 9, 0).getTime();
  const listed = { ...page("team/naming.md", "Naming", taken), latest: { host: "studio-mini", at } };

  it("gives the day and the host of the latest change, only when the list is of the text shown", () => {
    expect(changedLine(taken, listed)).toBe("Changed 3 Dec 2026 on studio-mini");
    expect(changedLine(undefined, listed)).toBe("Changed 3 Dec 2026 on studio-mini");
    expect(changedLine(taken + 1, listed)).toBe("Changed 4 Dec 2026");
    expect(changedLine(taken, { ...listed, latest: undefined })).toBe("Changed 4 Dec 2026");
    expect(changedLine(taken, undefined)).toBe("Changed 4 Dec 2026");
    expect(changedLine(undefined, undefined)).toBeNull();
  });

  it("gives the time of today's change on a page changed on two hosts, else its day", () => {
    expect(latestLine({ host: "studio-mini", at: new Date(2026, 11, 5, 14, 2).getTime() }, now)).toBe("Latest change on studio-mini at 14:02");
    expect(latestLine({ host: "studio-mini", at }, now)).toBe("Latest change on studio-mini, 3 Dec 2026");
  });
});

describe("the line a page changed on two hosts starts with (7a)", () => {
  const line = "> **Changed on two hosts.** The other version is in `conflicts/0123456789abcdef.md` in this wiki. Keep what you want from it here, then delete this line.";
  it("is left out of the text shown, the app saying it above the text", () => {
    expect(withoutMarker(`${line}\n# Naming\n\nText.\n`)).toBe("# Naming\n\nText.\n");
    expect(withoutMarker(`${line} \r\n${line}\n# Naming\n`)).toBe("# Naming\n");
  });

  it("stays when it is not the first line, or not the line word for word", () => {
    expect(withoutMarker(`# Naming\n${line}\n`)).toBe(`# Naming\n${line}\n`);
    expect(withoutMarker("> **Changed on two hosts.** Mine.\n# Naming\n")).toBe("> **Changed on two hosts.** Mine.\n# Naming\n");
  });
});

describe("a page's text parted at its History (10)", () => {
  it("parts it before the History heading or bold label, in any case", () => {
    expect(splitAtHistory("# A\n\n## Current\n\nText.\n\n## History\n\n- 1 Dec\n")).toEqual(["# A\n\n## Current\n\nText.\n\n", "## History\n\n- 1 Dec\n"]);
    expect(splitAtHistory("Text.\n\n  ## history:\n- 1 Dec\n")).toEqual(["Text.\n\n", "  ## history:\n- 1 Dec\n"]);
    expect(splitAtHistory("Text.\n\n**History**\n- 1 Dec\n")).toEqual(["Text.\n\n", "**History**\n- 1 Dec\n"]);
    expect(splitAtHistory("Text.\n**History:** 1 Dec\n")).toEqual(["Text.\n", "**History:** 1 Dec\n"]);
  });

  it("puts everything before when there is no History, or only one inside a code fence", () => {
    expect(splitAtHistory("# A\n\nThe ## History of it.\n")).toEqual(["# A\n\nThe ## History of it.\n", ""]);
    const fenced = "- ```md\n  ## x\n## History\n  ```\n~~~\n## History\n```\n~~~\nText.\n";
    expect(splitAtHistory(fenced)).toEqual([fenced, ""]);
    expect(splitAtHistory(`${fenced}## History\n`)).toEqual([fenced, "## History\n"]);
  });
});

describe("copies set aside (10)", () => {
  const at = (day: number, h: number, m: number) => new Date(2026, 11, day, h, m).getTime();
  const copy = (id: string, of: string, when: number, host = "studio-mac") => ({ id, page: of, host, at: when });
  const list = {
    pages: [page("team/naming.md", "Naming")],
    more: false,
    set_aside: [
      copy("aaaaaaaaaaaaaaaa", "team/naming.md", at(3, 9, 5)),
      copy("bbbbbbbbbbbbbbbb", "team/naming.md", at(5, 13, 47)),
      copy("cccccccccccccccc", "team/gone.md", at(5, 13, 47)),
      copy("dddddddddddddddd", "team/gone.md", at(5, 9, 5), "air"),
      copy("eeeeeeeeeeeeeeee", "projects/shop/old.md", at(6, 8, 0)),
    ],
  };

  it("lists a page's copies newest first, each with the day it was set aside and its host", () => {
    expect(copiesOf(list, "team/naming.md").map((c) => [c.copy.id, c.day, c.longDay, c.host])).toEqual([
      ["bbbbbbbbbbbbbbbb", "5 Dec 2026", "5 December 2026", "studio-mac"],
      ["aaaaaaaaaaaaaaaa", "3 Dec 2026", "3 December 2026", "studio-mac"],
    ]);
    expect(copiesOf(list, "team/none.md")).toEqual([]);
    expect(copiesOf({}, "team/naming.md")).toEqual([]);
  });

  it("lists apart the copies of pages the list lacks, with the time when one path has two of a day", () => {
    expect(copiesOfMissing(list).map((c) => [c.copy.id, c.day, c.host])).toEqual([
      ["eeeeeeeeeeeeeeee", "6 Dec 2026", "studio-mac"],
      ["cccccccccccccccc", "5 Dec 2026, 13:47", "studio-mac"],
      ["dddddddddddddddd", "5 Dec 2026, 09:05", "air"],
    ]);
  });

  it("finds them by their old path, in any letter case", () => {
    expect(copiesOfMissing(list, " SHOP/old ").map((c) => c.copy.id)).toEqual(["eeeeeeeeeeeeeeee"]);
    expect(copiesOfMissing(list, "naming")).toEqual([]);
  });

  it("gives a copy back to its page once the page is listed again", () => {
    expect(copiesOfMissing({ ...list, pages: [...list.pages, page("team/gone.md", "Gone")] }).map((c) => c.copy.page)).toEqual(["projects/shop/old.md"]);
  });

  it("says their page was deleted, or only that it is not listed when the list is not whole", () => {
    expect(copiesOfMissing(list).map((c) => c.why)).toEqual(["Page deleted", "Page deleted", "Page deleted"]);
    expect(copiesOfMissing({ ...list, more: true }).map((c) => [c.copy.page, c.why])).toEqual([
      ["projects/shop/old.md", "Page not listed"],
      ["team/gone.md", "Page not listed"],
      ["team/gone.md", "Page not listed"],
    ]);
    expect(copiesOfMissing({ ...list, more: true }, "old").map((c) => c.why)).toEqual(["Page not listed"]);
  });

  it("gives an open copy its row, its time included, also once the list lacks it", () => {
    expect(copyRow(list, list.set_aside[3]).day).toBe("5 Dec 2026, 09:05");
    expect(copyRow({}, list.set_aside[3]).day).toBe("5 Dec 2026");
    expect(copyRow({}, list.set_aside[3]).host).toBe("air");
  });

  it("says whether an open copy's page is listed, deleted, or only not listed, the list not being whole", () => {
    expect(copyPage(list, "team/naming.md")).toBe("listed");
    expect(copyPage(list, "team/gone.md")).toBe("deleted");
    expect(copyPage({ ...list, more: true }, "team/naming.md")).toBe("listed");
    expect(copyPage({ ...list, more: true }, "team/gone.md")).toBe("not_listed");
    expect(copyPage(null, "team/gone.md")).toBe("not_listed");
  });

  it("never opens a copy whose old path is now a name no host sends", () => {
    expect(copiesOfMissing({ ...list, bad_names: ["team/gone.md"] }).map((c) => [c.copy.page, c.opens])).toEqual([
      ["projects/shop/old.md", true],
      ["team/gone.md", false],
      ["team/gone.md", false],
    ]);
  });
});

describe("names no host sends (10)", () => {
  it("says why without naming one cause, as the daemon gives none", () => {
    expect(BAD_NAME_HINT).toBe("Not sent to other hosts because of its name, type or folder.");
  });

  it("shows control, bidi and invisible characters as escapes, and nothing else changed", () => {
    expect(visibleName("team/Rules.md")).toBe("team/Rules.md");
    expect(visibleName("team/a\u202etxt.exe\n\u200b.md")).toBe("team/a\\u{202e}txt.exe\\u{a}\\u{200b}.md");
    expect(visibleName("team/**b** <i>é</i>.md")).toBe("team/**b** <i>é</i>.md");
  });

  it("cuts a name in the middle, its file name or that one's end kept whole", () => {
    expect(middleCut("projects/storefront/Release Notes.md")).toEqual(["projects/storefront", "/Release Notes.md"]);
    expect(middleCut("Notes.txt")).toEqual(["", "Notes.txt"]);
    expect(middleCut("team/a-very-long-name-that-goes-on-and-on.md")).toEqual(["team/a-very-long-name-that-go", "es-on-and-on.md"]);
    // An escape is never cut in two.
    expect(middleCut("team/Release plan\\u{202e}Notes of 12.md")).toEqual(["team/Release plan", "\\u{202e}Notes of 12.md"]);
  });

  it("finds them by name, in any letter case", () => {
    const list = { bad_names: ["team/Rules.md", "team/notes.txt"] };
    expect(badNames(list)).toEqual(["team/Rules.md", "team/notes.txt"]);
    expect(badNames(list, " rules ")).toEqual(["team/Rules.md"]);
    expect(badNames({}, "rules")).toEqual([]);
    expect(badNames({ bad_names: ["team/a\u202eb.md"] }, "u{202e}")).toEqual(["team/a\u202eb.md"]);
  });
});

describe("what a screen reader says for the sync's marks (10)", () => {
  const copy = { copy: { id: "0123456789abcdef", page: "team/naming.md", host: "studio-mac", at: 0 }, day: "5 Dec 2026", longDay: "5 December 2026", host: "studio-mac", opens: true };

  it("reads a name no host sends as text, its hidden characters said", () => {
    expect(badNameLabel("team/Ru\u202eles.md")).toBe("team/Ru\\u{202e}les.md, not synced, because of its name, type or folder");
  });

  it("reads a copy set aside in its page's History, and one of a page that is gone or not listed by its old path", () => {
    expect(copyLabel(copy)).toBe("Set-aside copy, set aside 5 December 2026 from studio-mac");
    expect(missingCopyLabel({ ...copy, why: "Page deleted" })).toBe("team/naming.md, set-aside copy, page deleted, set aside 5 December 2026 from studio-mac");
    expect(missingCopyLabel({ ...copy, why: "Page not listed" })).toBe("team/naming.md, set-aside copy, page not listed, set aside 5 December 2026 from studio-mac");
  });
});

describe("what a purge is of (10b)", () => {
  const at = (day: number, h: number, m: number) => new Date(2026, 11, day, h, m).getTime();
  const copy = (id: string, of: string) => ({ id, page: of, host: "studio-mac", at: at(5, 13, 47) });
  const latest = { host: "studio-mini", at: at(5, 14, 2) };
  const list = {
    pages: [{ ...page("team/naming.md", "Naming"), latest }, { ...page("team/release.md", "Release"), latest }],
    more: false,
    set_aside: [copy("aaaaaaaaaaaaaaaa", "team/naming.md"), copy("bbbbbbbbbbbbbbbb", "team/gone.md")],
  };

  it("is the page at a path while the list has one, else the copies of a page that is gone", () => {
    expect(purgeOf(list, "team/naming.md")).toEqual({ kind: "page", path: "team/naming.md", title: "Naming" });
    expect(purgeOf(list, "team/gone.md")).toEqual({ kind: "copies", path: "team/gone.md" });
  });

  it("becomes the page's once the page of a copy is back", () => {
    const back = { ...list, pages: [...list.pages, page("team/gone.md", "Gone")] };
    expect(purgeOf(back, "team/gone.md")).toEqual({ kind: "page", path: "team/gone.md", title: "Gone" });
  });

  it("is of nothing at a path the list does not give, and of no copies while the list is not whole", () => {
    expect(purgeOf(list, "team/other.md")).toBeNull();
    expect(purgeOf(list, "conflicts/aaaaaaaaaaaaaaaa.md")).toBeNull();
    expect(purgeOf({ ...list, more: true }, "team/gone.md")).toBeNull();
    expect(purgeOf({ ...list, more: true }, "team/naming.md")).toEqual({ kind: "page", path: "team/naming.md", title: "Naming" });
  });

  it("is of the whole wiki with no path, by its count of pages, also with none listed", () => {
    expect(purgeOf(list, null)).toEqual({ kind: "wiki", pages: 2, more: false });
    expect(purgeOf({ ...list, more: true }, null)).toEqual({ kind: "wiki", pages: 2, more: true });
    expect(purgeOf({ ...list, pages: [] }, null)).toEqual({ kind: "wiki", pages: 0, more: false });
  });
});

describe("who may purge (10b)", () => {
  const latest = { host: "studio-mini", at: 0 };
  const synced = { pages: [{ ...page("team/naming.md", "Naming"), latest }] };

  it("goes by whether team files are on, when the host says so (12)", () => {
    const on = { pages: [], team_files: true };
    expect(purgeRule(on, { central: null }, null)).toEqual({});
    expect(purgeRule(on, { central: null }, "team/naming.md")).toEqual({});
    expect(purgeRule(on, { central: "studio-mini" }, null)).toEqual({ disabled: "Only the central host, studio-mini, can purge" });
    expect(purgeRule(on, undefined, null)).toBeNull();
  });

  it("is not offered for a page while team files are off, and the wiki's says why, on every host (12)", () => {
    const off = { ...synced, team_files: false };
    for (const account of [{ central: null }, { central: "studio-mini" }, undefined]) {
      expect(purgeRule(off, account, null)).toEqual({ disabled: "Purge works only while wiki sync is on" });
      expect(purgeRule(off, account, "team/naming.md")).toBeNull();
    }
  });

  it("is the central host's app alone: a member's shows why not", () => {
    expect(purgeRule(synced, { central: null }, null)).toEqual({});
    expect(purgeRule(synced, { central: "studio-mini" }, null)).toEqual({ disabled: "Only the central host, studio-mini, can purge" });
  });

  it("is not offered by a host that does not say, when the list has nothing of the sync, nor before the account is known", () => {
    expect(purgeRule({ pages: [page("team/naming.md", "Naming")] }, { central: null }, null)).toBeNull();
    expect(purgeRule(synced, undefined, null)).toBeNull();
  });

  it("is offered with no page listed while the list has anything of the sync", () => {
    expect(purgeRule({ pages: [], offline_hosts: [{ host: "air", since: 0 }] }, { central: null }, null)).toEqual({});
    expect(purgeRule({ pages: [], bad_names: ["team/Rules.md"] }, { central: null }, null)).toEqual({});
    expect(purgeRule({ pages: [], sync: { state: "offline", host: "studio-mini" } }, { central: "studio-mini" }, null)).toEqual({ disabled: "Only the central host, studio-mini, can purge" });
    expect(purgeRule({ pages: [], set_aside: [], bad_names: [], offline_hosts: [] }, { central: null }, null)).toBeNull();
  });

  it("is offered for the copies left once every page is gone", () => {
    expect(purgeRule({ pages: [], set_aside: [{ id: "aaaaaaaaaaaaaaaa", page: "team/gone.md", host: "air", at: 0 }] }, { central: null }, null)).toEqual({});
  });
});

describe("the words of a purge (10b)", () => {
  const away = (...hosts: string[]) => ({ offline_hosts: hosts.map((host) => ({ host, since: 0 })) });
  const naming = { kind: "page", path: "team/naming.md", title: "Naming" } as const;
  const gone = { kind: "copies", path: "team/gone.md" } as const;
  const wiki = { kind: "wiki", pages: 13, more: false } as const;

  it("names the page and the workspace, and says that changes not synced yet go too", () => {
    expect(purgeWords(naming, "Personal", {})).toEqual({
      title: 'Purge "Naming"?',
      path: "team/naming.md",
      body: "This removes the page from the wiki of Personal on every host, along with its day copies and set-aside copies. Changes to it that other hosts haven't synced yet are removed too, and no copy is kept. It can't be undone.",
      offline: null,
      failed: "Couldn't purge the page",
    });
  });

  it("names the old path of a page that is gone, its hidden characters said", () => {
    expect(purgeWords(gone, "Personal", {})).toEqual({
      title: 'Purge the copies of "team/gone.md"?',
      path: null,
      body: "This removes the page at this path from the wiki of Personal, if there is one, along with all its set-aside copies and day copies, on every host. Changes to this page that other hosts haven't synced yet are removed too, and no copy is kept. It can't be undone.",
      offline: null,
      failed: "Couldn't purge the copies",
    });
    expect(purgeWords({ kind: "copies", path: "team/a‮b.md" }, "Personal", {}).title).toBe('Purge the copies of "team/a\\u{202e}b.md"?');
  });

  it("counts the whole wiki's pages listed, with a + when the list is not whole, and says that pages this host can't list go too", () => {
    expect(purgeWords(wiki, "Personal", {})).toEqual({
      title: "Purge the whole wiki of Personal?",
      path: null,
      body: "This removes every page of the wiki on every host: the 13 listed here and any from projects this host doesn't have, along with their day copies and set-aside copies. Changes and new pages that other hosts haven't synced yet are removed too, and no copy is kept. It can't be undone.",
      offline: null,
      failed: "Couldn't purge the wiki",
    });
    expect(purgeWords({ ...wiki, pages: 1200, more: true }, "Personal", {}).body).toMatch(/^This removes every page of the wiki on every host: the 1,200\+ listed here and any from projects this host doesn't have, along with their day copies/);
    expect(purgeWords({ ...wiki, pages: 1 }, "Personal", {}).body).toMatch(/^This removes every page of the wiki on every host: the one listed here and any from projects this host doesn't have, along with their day copies and set-aside copies\. Changes and new pages/);
    expect(purgeWords({ ...wiki, pages: 0 }, "Personal", {}).body).toMatch(/^This removes every page of the wiki on every host, including any from projects this host doesn't have, along with their day copies and set-aside copies\. Changes and new pages/);
    expect(purgeWords({ ...wiki, pages: 1 }, "Personal", away("air")).offline).toMatch(/Otherwise it removes these pages when it's back\.$/);
  });

  it("says what a host offline now does, while the sync line reports one", () => {
    expect(purgeWords(naming, "Personal", away("air")).offline).toBe("air is offline. If its work matters, cancel and let it sync first. Otherwise it removes the page when it's back.");
    expect(purgeWords(gone, "Personal", away("air")).offline).toBe("air is offline. If its work matters, cancel and let it sync first. Otherwise it removes the copies when it's back.");
    expect(purgeWords(wiki, "Personal", away("air")).offline).toBe("air is offline. If its work matters, cancel and let it sync first. Otherwise it removes these pages when it's back.");
  });

  it("says it of several hosts", () => {
    expect(purgeWords(naming, "Personal", away("air", "studio-mac")).offline).toBe("2 hosts are offline. If their work matters, cancel and let them sync first. Otherwise they remove the page when they're back.");
    expect(purgeWords(wiki, "Personal", away("air", "studio-mac")).offline).toBe("2 hosts are offline. If their work matters, cancel and let them sync first. Otherwise they remove these pages when they're back.");
  });
});

describe("the typed name of a whole-wiki purge (10b)", () => {
  const wiki = { kind: "wiki", pages: 13, more: false } as const;
  it("is the workspace's, in its letter case, spaces around it aside", () => {
    expect(purgeConfirmed(wiki, "Personal", "Personal")).toBe(true);
    expect(purgeConfirmed(wiki, "Personal", "  Personal ")).toBe(true);
    expect(purgeConfirmed(wiki, "Personal", "personal")).toBe(false);
    expect(purgeConfirmed(wiki, "Personal", "Person")).toBe(false);
    expect(purgeConfirmed(wiki, "Personal", "")).toBe(false);
    expect(purgeConfirmed(wiki, "", "")).toBe(false);
  });

  it("is asked for the whole wiki alone", () => {
    expect(purgeConfirmed({ kind: "page", path: "team/naming.md", title: "Naming" }, "Personal", "")).toBe(true);
    expect(purgeConfirmed({ kind: "copies", path: "team/gone.md" }, "Personal", "")).toBe(true);
  });
});

describe("the list and the history after a purge (10b)", () => {
  const copy = (id: string, of: string) => ({ id, page: of, host: "studio-mac", at: 0 });
  const naming = page("team/naming.md", "Naming");
  const release = page("team/release.md", "Release");
  const list = { available: true, pages: [naming, release], more: false, set_aside: [copy("aaaaaaaaaaaaaaaa", "team/naming.md"), copy("bbbbbbbbbbbbbbbb", "team/gone.md")] };
  const paths = (l: { pages: { path: string }[]; set_aside?: { page: string }[] }) => [l.pages.map((p) => p.path), (l.set_aside ?? []).map((c) => c.page)];

  it("leaves a purged page and its copies out while the daemon's round has yet to remove them, and waits", () => {
    const purged = [{ path: "team/naming.md", at: 1000 }];
    const after = lessPurged(list, purged, 1500);
    expect(paths(after.list)).toEqual([["team/release.md"], ["team/gone.md"]]);
    expect(after.waiting).toEqual(purged);
  });

  it("leaves out everything of a whole-wiki purge, and the copies alone of a page that is gone", () => {
    expect(paths(lessPurged(list, [{ path: null, at: 1000 }], 1500).list)).toEqual([[], []]);
    expect(paths(lessPurged(list, [{ path: "team/gone.md", at: 1000 }], 1500).list)).toEqual([["team/naming.md", "team/release.md"], ["team/naming.md"]]);
  });

  it("waits no more once a list comes without them, so a page made again there shows", () => {
    expect(lessPurged({ ...list, pages: [release], set_aside: [] }, [{ path: "team/naming.md", at: 1000 }], 3000).waiting).toEqual([]);
  });

  it("shows them again when 30 s have not removed them", () => {
    const after = lessPurged(list, [{ path: "team/naming.md", at: 1000 }], 31_000);
    expect(paths(after.list)).toEqual([["team/naming.md", "team/release.md"], ["team/naming.md", "team/gone.md"]]);
    expect(after.waiting).toEqual([]);
  });

  it("has the list asked for again every 2 s meanwhile", () => {
    expect(askAgainIn({}, null, [{ path: "team/naming.md", at: 1000 }])).toBe(2000);
    expect(askAgainIn({}, null, [])).toBe(30_000);
  });

  it("goes back to the page read before, its own and its copies' entries gone", () => {
    const gone = new Set(["team/naming.md", "conflicts/aaaaaaaaaaaaaaaa.md"]);
    expect(historyWithout({ at: 2, paths: ["team/release.md", "team/naming.md", "conflicts/aaaaaaaaaaaaaaaa.md"] }, gone)).toEqual({ at: 0, paths: ["team/release.md"] });
    expect(historyWithout({ at: 1, paths: ["index.md", "team/naming.md", "index.md", "team/release.md"] }, gone)).toEqual({ at: 0, paths: ["index.md", "team/release.md"] });
    expect(historyWithout({ at: 0, paths: ["team/naming.md", "team/release.md"] }, gone)).toEqual({ at: 0, paths: ["team/release.md"] });
    expect(historyWithout({ at: 0, paths: ["team/naming.md"] }, gone)).toEqual({ at: -1, paths: [] });
  });
});

describe("a row changed on two hosts (10b)", () => {
  it("says so to a screen reader, after its age or Stale line", () => {
    const now = new Date(2026, 11, 5).getTime();
    const changed = new Date(2026, 11, 4).getTime();
    const p = { ...page("team/naming.md", "Naming", changed), two_hosts: "0123456789abcdef" };
    expect(rowLabel(p, now)).toBe("Naming, changed 4 Dec 2026, changed on two hosts");
    expect(rowLabel({ ...p, changed: new Date(2026, 0, 2).getTime() }, now)).toBe("Naming, stale, no change since 2 Jan 2026, changed on two hosts");
    expect(rowLabel({ ...p, two_hosts: undefined }, now)).toBe("Naming, changed 4 Dec 2026");
  });
});

describe("an open page that changed since it was read (10b)", () => {
  const listed = page("team/naming.md", "Naming", 2000);
  const read = (changed: number) => ({ path: "team/naming.md", read: { text: "# Naming\n", changed, cut: false } });

  it("is read again at the change the list gives, when that is newer than the text shown", () => {
    expect(newerChange(read(1000), listed)).toBe(2000);
    expect(newerChange(read(2000), listed)).toBeNull();
    expect(newerChange(read(3000), listed)).toBeNull();
  });

  it("is not while it is being read, when it could not be read, or when the list lacks it", () => {
    expect(newerChange({ path: "team/naming.md" }, listed)).toBeNull();
    expect(newerChange({ path: "team/naming.md", error: "no such page" }, listed)).toBeNull();
    expect(newerChange(read(1000), undefined)).toBeNull();
    expect(newerChange(null, listed)).toBeNull();
    expect(newerChange({ ...read(1000), path: "conflicts/aaaaaaaaaaaaaaaa.md" }, listed)).toBeNull();
  });

  it("keeps its text on screen until the new one is read", () => {
    const shown = readFinished(readStarted(NO_READS, "team/naming.md", 1), "team/naming.md", 1, { read: read(1000).read });
    const again = readAgainStarted(shown, "team/naming.md", 2);
    expect(again.page?.read?.changed).toBe(1000);
    expect(readFinished(again, "team/naming.md", 2, { read: read(2000).read }).page?.read?.changed).toBe(2000);
  });
});

describe("the purge dialog's text and buttons (10b)", () => {
  const naming = { kind: "page", path: "team/a\u202eb.md", title: "Naming" } as const;
  it("starts a page's with its path, hidden characters said, and ends with the hosts offline", () => {
    const text = purgeMessage(purgeWords(naming, "Personal", { offline_hosts: [{ host: "air", since: 0 }] })).split("\n\n");
    expect(text[0]).toBe("team/a\\u{202e}b.md");
    expect(text[1]).toMatch(/^This removes the page from the wiki of Personal on every host/);
    expect(text[2]).toMatch(/^air is offline\./);
    expect(text).toHaveLength(3);
    expect(purgeMessage(purgeWords({ kind: "copies", path: "team/gone.md" }, "Personal", {}))).toMatch(/^This removes the page at this path/);
  });

  it("offers Cancel until the purge runs, then Close, as it can't be called back", () => {
    expect(purgeButtons(naming, false)).toEqual({ action: "Purge page", cancel: "Cancel" });
    expect(purgeButtons(naming, true)).toEqual({ action: "Purging…", cancel: "Close" });
  });
});

describe("the menu's words for a purge (10b)", () => {
  it("are the dialog's action", () => {
    expect(purgeAction({ kind: "page", path: "team/naming.md", title: "Naming" })).toBe("Purge page");
    expect(purgeAction({ kind: "copies", path: "team/gone.md" })).toBe("Purge copies");
    expect(purgeAction({ kind: "wiki", pages: 13, more: false })).toBe("Purge wiki");
  });
});

describe("pages held back from the sync", () => {
  const list = {
    pages: [page("team/big.md", "Big")],
    held: [
      { path: "team/big.md", reason: "size" as const },
      { path: "team/gone.md", reason: "purged" as const },
    ],
  };

  it("says why on the page, and offers to remove only a copy a purge left", () => {
    expect(heldOf(list, "team/big.md")).toEqual({ line: "Over 1 MB, not synced", removable: false });
    expect(heldOf(list, "team/gone.md")).toEqual({ line: "Removed from every Mac; this Mac still has its own copy", removable: true });
    expect(heldOf(list, "team/other.md")).toBeNull();
  });

  it("lists them with why, opening those the list has, and keeps those a search names", () => {
    expect(heldRows(list)).toEqual([
      { path: "team/big.md", line: "Over 1 MB, not synced", opens: true },
      { path: "team/gone.md", line: "Removed from every Mac; this Mac still has its own copy", opens: false },
    ]);
    expect(heldRows(list, "gone").map((r) => r.path)).toEqual(["team/gone.md"]);
  });

  it("names the page before it removes a copy for good", () => {
    expect(removeCopyLabel("team/gone.md", false)).toBe("Remove");
    expect(removeCopyLabel("team/gone.md", true)).toBe("Remove team/gone.md for good");
  });

  it("says why none of the wiki syncs", () => {
    expect(pastCapLine("content")).toBe("The wiki is over 64 MB, so none of it syncs.");
    expect(pastCapLine("files")).toBe("The wiki holds over 5,000 files, so none of it syncs.");
    expect(pastCapLine(undefined)).toBeNull();
  });

  it("asks the daemon to remove this Mac's copy", async () => {
    const asked: [string, unknown][] = [];
    await removeWikiCopy((async (method: string, params: unknown) => (asked.push([method, params]), true)) as never, "ws-1", "team/gone.md");
    expect(asked).toEqual([["team.wiki_remove_copy", { workspace: "ws-1", path: "team/gone.md" }]]);
  });
});
