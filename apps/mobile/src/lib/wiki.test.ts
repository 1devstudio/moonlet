import { describe, expect, it } from "vitest";
import type { Screen } from "./app";
import { backFromCopy, badNameLabel, keptVersion, copyLabel, missingCopyLabel } from "./wiki";
import { backLabel, hitLabel, hostTrouble, offersWiki, teamWikis, voiceOverLabel, wikiRowText, withoutTitle, shownTitle } from "./wiki";

const NOW = 1_796_558_400_000;
const HOUR = 3_600_000;
const DAY = 24 * HOUR;

describe("wiki row labels", () => {
  it("reads a row as the design's VoiceOver label: title, group, age in words, stale", () => {
    expect(voiceOverLabel({ path: "index.md", title: "Index", group: "index", changed: NOW - 2 * HOUR }, NOW)).toBe("Index, changed 2 hours ago");
    expect(voiceOverLabel({ path: "team/release-process.md", title: "Release process", group: "team", changed: NOW - 2 * DAY }, NOW)).toBe("Release process, team-wide, changed 2 days ago");
    expect(voiceOverLabel({ path: "projects/storefront/mobile-release.md", title: "Mobile release", group: "project", project: "storefront", changed: NOW - 3 * DAY }, NOW)).toBe("Mobile release, storefront, changed 3 days ago");
    expect(voiceOverLabel({ path: "team/onboarding.md", title: "Onboarding a teammate", group: "team", changed: NOW - 150 * DAY }, NOW)).toBe("Onboarding a teammate, team-wide, changed 5 months ago, stale");
  });

  it("reads stale from the page's newest History day, the age still from its file", () => {
    const now = new Date(2026, 11, 6, 12).getTime();
    const fresh = now - 2 * DAY;
    expect(voiceOverLabel({ path: "team/release-process.md", title: "Release process", group: "team", changed: fresh, history: "2026-08-02" }, now)).toBe("Release process, team-wide, changed 2 days ago, stale");
    expect(voiceOverLabel({ path: "team/naming.md", title: "Naming", group: "team", changed: now - 150 * DAY, history: "2026-11-30" }, now)).toBe("Naming, team-wide, changed 5 months ago");
  });

  it("names a page with a blank title by its file name", () => {
    expect(voiceOverLabel({ path: "team/code-review.md", title: "\u200b", group: "team", changed: NOW - 6 * DAY }, NOW)).toBe("Code review, team-wide, changed 6 days ago");
  });

  it("adds a search hit's lines after the row's label", () => {
    const p = { path: "projects/billing/deploys.md", title: "Deploys", group: "project" as const, project: "billing", changed: NOW - 14 * DAY };
    expect(hitLabel(p, ["A release tag on main deploys to production from build-box."], NOW)).toBe(
      "Deploys, billing, changed 2 weeks ago. A release tag on main deploys to production from build-box.",
    );
  });

  it("reads a hit found only in its title as the row alone", () => {
    const p = { path: "projects/billing/deploys.md", title: "Deploys", group: "project" as const, project: "billing", changed: NOW - 14 * DAY };
    expect(hitLabel(p, [], NOW)).toBe("Deploys, billing, changed 2 weeks ago");
  });
});

describe("teamWikis", () => {
  const team = {
    mac: [
      { workspace: "personal", name: "Mira" },
      { workspace: "personal", name: "Quinn" },
      { workspace: "acme", name: "Dez" },
    ],
    box: [{ workspace: "data", name: "Bo" }],
  };
  const connected = (host: string) => host !== "box";

  it("is the shown workspace's wiki alone, once one is chosen", () => {
    expect(teamWikis({ host: "mac", id: "acme" }, team, connected)).toEqual([{ host: "mac", workspace: "acme" }]);
    expect(teamWikis({ host: "box", id: "data" }, team, connected)).toEqual([]);
  });

  it("is each workspace with teammates on a connected host, with all workspaces shown", () => {
    expect(teamWikis(null, team, connected)).toEqual([
      { host: "mac", workspace: "personal" },
      { host: "mac", workspace: "acme" },
    ]);
  });
});

describe("withoutTitle", () => {
  it("drops the page's opening # line, which the screen shows as its title", () => {
    expect(withoutTitle("# Release process\n\n## Current\n\n- Weekly.\n")).toBe("\n## Current\n\n- Weekly.\n");
    expect(withoutTitle("\ufeff\n# Release process\nText\n")).toBe("Text\n");
  });

  it("keeps a page that opens with anything else", () => {
    expect(withoutTitle("## Current\n# Later\n")).toBe("## Current\n# Later\n");
    expect(withoutTitle("Intro\n# Title\n")).toBe("Intro\n# Title\n");
  });
});

describe("offersWiki", () => {
  it("offers the wiki once it is read, or when reading it failed on this host", () => {
    expect(offersWiki({ listed: true, errorCode: null })).toBe(true);
    expect(offersWiki({ listed: false, errorCode: "failed" })).toBe(true);
  });

  it("offers nothing while reading, or when the host's moonletd has no wiki for phones", () => {
    expect(offersWiki({ listed: false, errorCode: null })).toBe(false);
    expect(offersWiki({ listed: false, errorCode: "forbidden" })).toBe(false);
    expect(offersWiki({ listed: false, errorCode: "unknown_method" })).toBe(false);
  });
});

describe("the screen's words", () => {
  it("says where Back goes: Sessions or the teammate from the list, the list or the page before from a page", () => {
    expect(backLabel({ path: null })).toEqual({ text: "Sessions", label: "Back to Sessions" });
    expect(backLabel({ path: null, from: { kind: "teammate" } })).toEqual({ text: "Back", label: "Back" });
    expect(backLabel({ path: "team/code-review.md", from: { kind: "wiki", path: null } })).toEqual({ text: "Wiki", label: "Back to Wiki" });
    expect(backLabel({ path: "team/code-review.md", from: { kind: "wiki", path: "team/release-process.md" } })).toEqual({ text: "Back", label: "Back" });
  });

  it("names a Wiki row and what VoiceOver reads for it", () => {
    expect(wikiRowText({ pages: 6, more: false })).toEqual({ name: "Wiki", count: "6 pages", label: "Wiki, 6 pages" });
    expect(wikiRowText({ pages: 6, more: false, workspace: "Acme" })).toEqual({ name: "Wiki · Acme", count: "6 pages", label: "Wiki · Acme, 6 pages" });
    expect(wikiRowText({ pages: 10, more: false, memory: true })).toEqual({ name: "Team wiki", count: "10 pages", label: "Team wiki, 10 pages, shared by the whole team" });
    expect(wikiRowText({ pages: 0, more: false })).toEqual({ name: "Wiki", count: "", label: "Wiki" });
  });

  it("says why the Mac's wiki can't be read, by the phone's status of that Mac", () => {
    expect(hostTrouble({ status: "refused", label: "Studio Mac" })).toBe("Not paired with Studio Mac any more");
    expect(hostTrouble({ status: "reconnecting", label: "Studio Mac" })).toBe("Can't reach Studio Mac");
    expect(hostTrouble({ status: "connecting", label: "Studio Mac" })).toBe("Can't reach Studio Mac");
    expect(hostTrouble({ status: "error", label: "Studio Mac" })).toBe("Can't reach Studio Mac");
    expect(hostTrouble({ status: "connected", label: "Studio Mac" })).toBeNull();
    expect(hostTrouble(undefined)).toBe("Not paired with the Mac any more");
  });
});

describe("shownTitle", () => {
  const pages = [{ path: "team/release-process.md", title: "Release process", group: "team" as const, changed: 0 }];
  it("is the listed page's title, else its file name in words, and the index's is Index", () => {
    expect(shownTitle("team/release-process.md", pages)).toBe("Release process");
    expect(shownTitle("projects/storefront/checkout-rules.md", pages)).toBe("Checkout rules");
    expect(shownTitle("index.md", [])).toBe("Index");
  });
});

describe("what VoiceOver reads for the sync's marks (X142 10)", () => {
  const copy = { copy: { id: "0123456789abcdef", page: "team/naming.md", host: "studio-mac", at: NOW }, day: "5 Dec 2026", longDay: "5 December 2026", host: "studio-mac", opens: true };

  const list = { kind: "wiki", host: "mac", workspace: "w", path: null, query: "nam" } satisfies Screen;
  const opened = { ...list, path: "team/naming.md", from: list } satisfies Screen;

  it("goes back to the page a copy was opened from, at the kept version, and opens the page when it was opened from the list", () => {
    expect(keptVersion({ ...opened, copy: copy.copy, from: opened })).toBe(opened);
    expect(keptVersion({ ...opened, copy: copy.copy, from: list })).toEqual({ ...opened, copy: undefined });
  });

  it("goes back from a copy to where it was opened, and to the list once its page is gone", () => {
    expect(backFromCopy({ ...opened, copy: copy.copy, from: opened }, false)).toBe(opened);
    expect(backFromCopy({ ...opened, copy: copy.copy, from: opened }, true)).toBe(list);
    expect(backFromCopy({ ...opened, copy: copy.copy, from: list }, true)).toBe(list);
  });

  it("reads a row changed on two hosts after its age", () => {
    const p = { path: "team/naming.md", title: "Naming", group: "team" as const, changed: NOW - 2 * HOUR, two_hosts: "0123456789abcdef" };
    expect(voiceOverLabel(p, NOW)).toBe("Naming, team-wide, changed 2 hours ago, changed on two hosts");
    expect(voiceOverLabel({ ...p, changed: NOW - 150 * DAY }, NOW)).toBe("Naming, team-wide, changed 5 months ago, stale, changed on two hosts");
  });

  it("reads a name no host sends as text, its hidden characters said", () => {
    expect(badNameLabel("team/Ru\u202eles.md")).toBe("team/Ru\\u{202e}les.md, not synced, because of its name, type or folder");
  });

  it("reads a copy set aside in its page's History, and one of a page that is gone or not listed by its old path", () => {
    expect(copyLabel(copy)).toBe("Set-aside copy, set aside 5 December 2026 from studio-mac");
    expect(missingCopyLabel({ ...copy, why: "Page deleted" })).toBe("team/naming.md, set-aside copy, page deleted, set aside 5 December 2026 from studio-mac");
    expect(missingCopyLabel({ ...copy, why: "Page not listed" })).toBe("team/naming.md, set-aside copy, page not listed, set aside 5 December 2026 from studio-mac");
  });
});
