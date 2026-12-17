import { describe, expect, it } from "vitest";
import type { MemoryOverview } from "./protocol";
import { afterSave, charCount, dayOf, editable, fileNote, fits, mayEdit, memoryRows, nightDiff, sizeLabel } from "./teamMemory";

const overview: MemoryOverview = {
  files: [
    { path: "MEMORY.md", chars: 1840, limit: 2500 },
    { path: "TEAM.md", chars: 1120, limit: 2500 },
  ],
  logs: [
    { path: "log/2026-12-04.md", chars: 320 },
    { path: "log/2026-12-03.md", chars: 1500 },
    { path: "log/2026-11-28.md", chars: 90 },
  ],
  notes: [{ path: "notes/releases.md", chars: 640 }],
  nights: ["2026-12-04"],
};

describe("memoryRows", () => {
  it("lists the two files every chat gets, with their sizes beside the limit", () => {
    expect(memoryRows(overview, "2026-12-04", "2026-12-03").always).toEqual([
      { path: "MEMORY.md", label: "MEMORY.md", sub: "own notes · 1,840 / 2,500" },
      { path: "TEAM.md", label: "TEAM.md", sub: "shared by team · 1,120 / 2,500" },
    ]);
  });

  it("names today's and yesterday's log, and the older ones by their day", () => {
    expect(memoryRows(overview, "2026-12-04", "2026-12-03").logs).toEqual([
      { path: "log/2026-12-04.md", label: "Today", sub: "320 characters" },
      { path: "log/2026-12-03.md", label: "Yesterday", sub: "1,500 characters" },
      { path: "log/2026-11-28.md", label: "2026-11-28", sub: "90 characters" },
    ]);
  });

  it("lists topic notes by their name", () => {
    expect(memoryRows(overview, "2026-12-04", "2026-12-03").notes).toEqual([{ path: "notes/releases.md", label: "releases", sub: "640 characters" }]);
  });
});

describe("sizes", () => {
  it("writes a size beside its limit", () => {
    expect([sizeLabel({ chars: 1840, limit: 2500 }), sizeLabel({ chars: 320 })]).toEqual(["1,840 / 2,500", "320"]);
  });

  it("counts characters as the daemon does, and holds an edit to 2,500", () => {
    expect(charCount("Żółw 🐢")).toBe(6);
    expect([fits("x".repeat(2500)), fits("x".repeat(2501)), fits("🐢".repeat(2500))]).toEqual([true, false, true]);
  });

  it("writes a day in this Mac's time", () => {
    const noon = new Date(2026, 11, 4, 12);
    expect([dayOf(noon), dayOf(noon, 1), dayOf(new Date(2026, 0, 1, 0, 5), 1)]).toEqual(["2026-12-04", "2026-12-03", "2025-12-31"]);
  });
});

describe("nightDiff", () => {
  it("lists the lines a night added and removed", () => {
    const before = "Deploys go out on Tuesdays.\nStaging is slow.\n";
    const after = "Deploys go out on Tuesdays.\n\nACME-187 shipped.\n";
    expect(nightDiff(before, after)).toEqual({ added: ["ACME-187 shipped."], removed: ["Staging is slow."] });
    expect(nightDiff(after, after)).toEqual({ added: [], removed: [] });
  });
});

describe("files", () => {
  it("lets the user edit the two short files only", () => {
    expect([editable("MEMORY.md"), editable("TEAM.md"), editable("log/2026-12-04.md"), editable("notes/releases.md")]).toEqual([true, true, false, false]);
  });

  it("says who writes each file", () => {
    expect(fileNote("MEMORY.md", "Mira")).toBe("Mira updates this file every night at 3:00, from the day's log. Your edits are kept.");
    expect(fileNote("TEAM.md", "Mira")).toContain("Teammates do not write this file directly.");
    expect(fileNote("log/2026-12-04.md", "Mira")).toBe("");
  });
});

describe("mayEdit (X133)", () => {
  it("allows MEMORY.md and TEAM.md only once they were read, an empty file too", () => {
    expect(mayEdit("MEMORY.md", { state: "reading" })).toBe(false);
    expect(mayEdit("TEAM.md", { state: "failed", error: "no memory file TEAM.md" })).toBe(false);
    expect(mayEdit("MEMORY.md", { state: "read", text: "Likes short PRs.\n" })).toBe(true);
    expect(mayEdit("TEAM.md", { state: "read", text: "" })).toBe(true);
  });

  it("never allows a log, however it was read", () => {
    expect(mayEdit("log/2026-12-04.md", { state: "read", text: "Fixed the build." })).toBe(false);
  });
});

describe("afterSave (X133)", () => {
  const sent = { path: "MEMORY.md", text: "Likes short PRs.\n" };

  it("is done when the editor still holds what was sent", () => {
    expect(afterSave(sent, { path: "MEMORY.md", text: "Likes short PRs.\n" })).toBe("done");
  });

  it("keeps the editor open when the text changed while the save ran", () => {
    expect(afterSave(sent, { path: "MEMORY.md", text: "Likes short PRs.\nReviews on Mondays.\n" })).toBe("keep");
  });

  it("is done when the text was changed and typed back to what was sent", () => {
    // Only the text at the moment the save ends counts, not what was typed in between.
    expect(afterSave({ path: "TEAM.md", text: "Deploys go out on Tuesdays.\n" }, { path: "TEAM.md", text: "Deploys go out on Tuesdays.\n" })).toBe("done");
  });

  it("is gone when the editor was closed", () => {
    expect(afterSave(sent, null)).toBe("gone");
  });

  it("is gone when another file is open, whatever its text", () => {
    expect(afterSave(sent, { path: "TEAM.md", text: "Likes short PRs.\n" })).toBe("gone");
  });
});
