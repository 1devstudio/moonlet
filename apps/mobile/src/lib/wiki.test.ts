import { describe, expect, it } from "vitest";
import { hitLabel, rowLabel } from "./wiki";

const NOW = 1_796_558_400_000;
const HOUR = 3_600_000;
const DAY = 24 * HOUR;

describe("wiki row labels", () => {
  it("reads a row as the design's VoiceOver label: title, group, age in words, stale", () => {
    expect(rowLabel({ path: "index.md", title: "Index", group: "index", changed: NOW - 2 * HOUR }, NOW)).toBe("Index, changed 2 hours ago");
    expect(rowLabel({ path: "team/release-process.md", title: "Release process", group: "team", changed: NOW - 2 * DAY }, NOW)).toBe("Release process, team-wide, changed 2 days ago");
    expect(rowLabel({ path: "projects/jaunt/mobile-release.md", title: "Mobile release", group: "project", project: "jaunt", changed: NOW - 3 * DAY }, NOW)).toBe("Mobile release, jaunt, changed 3 days ago");
    expect(rowLabel({ path: "team/onboarding.md", title: "Onboarding a teammate", group: "team", changed: NOW - 150 * DAY }, NOW)).toBe("Onboarding a teammate, team-wide, changed 5 months ago, stale");
  });

  it("names a page with a blank title by its file name", () => {
    expect(rowLabel({ path: "team/code-review.md", title: "​", group: "team", changed: NOW - 6 * DAY }, NOW)).toBe("Code review, team-wide, changed 6 days ago");
  });

  it("adds a search hit's lines after the row's label", () => {
    const p = { path: "projects/reblnc/deploys.md", title: "Deploys", group: "project" as const, project: "reblnc", changed: NOW - 14 * DAY };
    expect(hitLabel(p, ["A release tag on main deploys to production from studio-mini."], NOW)).toBe(
      "Deploys, reblnc, changed 2 weeks ago. A release tag on main deploys to production from studio-mini.",
    );
  });
});
