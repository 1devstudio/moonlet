import { describe, expect, it } from "vitest";
import type { MemoryOverview } from "./protocol";
import { afterSave, baseOfSave, bringBackMine, changedLine, charCount, dayOf, editable, editorOf, fileNote, fits, mayEdit, memoryRows, nightDiff, onDisk, relabelled, saveErrorUnder, savedAs, sizeLabel, takesClick, takesClickOn, takeNewVersion, teamFilePurge } from "./teamMemory";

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

  it("lists what the teammate's folder keeps on this host, by path, and nothing when the daemon names none", () => {
    const kept = { ...overview, not_synced: [".claude/", "memory/log/2020-01-01.md", "notes/café.md"] };
    expect(memoryRows(kept, "2026-12-04", "2026-12-03").notSynced).toEqual([".claude/", "memory/log/2020-01-01.md", "notes/café.md"]);
    expect(memoryRows(overview, "2026-12-04", "2026-12-03").notSynced).toEqual([]);
  });

  it("shows a name not synced for being outside ASCII with its hidden characters written out (X127)", () => {
    const kept = { ...overview, not_synced: ["notes/a\u202egnp.md", "notes/zero\u200bwidth.md", "notes/caf\u00e9.md"] };
    expect(memoryRows(kept, "2026-12-04", "2026-12-03").notSynced).toEqual(["notes/a\\u{202e}gnp.md", "notes/zero\\u{200b}width.md", "notes/caf\u00e9.md"]);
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
    expect(fileNote("MEMORY.md", "Mira")).toBe("Mira updates this file every night at 3:00, or when the Mac is next awake, from the day's log. Your edits are kept.");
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

describe("onDisk (X133)", () => {
  it("changes nothing when the file still holds what the editor started from", () => {
    expect(onDisk({ base: "A\n", text: "A typed\n", theirs: null, mine: null, was: null }, "A\n")).toEqual({ base: "A\n", text: "A typed\n", theirs: null, mine: null, was: null });
  });

  it("drops the new version it told of when the file is back to what the editor started from", () => {
    expect(onDisk({ base: "A\n", text: "A typed\n", theirs: "B\n", mine: null, was: null }, "A\n")).toEqual({ base: "A\n", text: "A typed\n", theirs: null, mine: null, was: null });
  });

  it("takes the new text when nothing was typed", () => {
    expect(onDisk({ base: "A\n", text: "A\n", theirs: null, mine: null, was: null }, "B\n")).toEqual({ base: "B\n", text: "B\n", theirs: null, mine: null, was: null });
  });

  it("takes the new text as its base when what was typed is the new text", () => {
    expect(onDisk({ base: "A\n", text: "B\n", theirs: "C\n", mine: null, was: null }, "B\n")).toEqual({ base: "B\n", text: "B\n", theirs: null, mine: null, was: null });
  });

  it("keeps what was typed and holds the new text as theirs", () => {
    expect(onDisk({ base: "A\n", text: "A typed\n", theirs: null, mine: null, was: null }, "B\n")).toEqual({ base: "A\n", text: "A typed\n", theirs: "B\n", mine: null, was: null });
  });

  it("holds a file changed again as the newer theirs", () => {
    expect(onDisk({ base: "A\n", text: "A typed\n", theirs: "B\n", mine: null, was: null }, "C\n")).toEqual({ base: "A\n", text: "A typed\n", theirs: "C\n", mine: null, was: null });
  });

  it("starts an editor at the text read", () => {
    expect(editorOf("A\n")).toEqual({ base: "A\n", text: "A\n", theirs: null, mine: null, was: null });
  });
});

describe("the new version (X133)", () => {
  const told = { base: "A\n", text: "A typed\n", theirs: "B\n", mine: null, was: null };

  it("takes the new version and keeps the user's text as mine, and the text it started from as was", () => {
    expect(takeNewVersion(told)).toEqual({ base: "B\n", text: "B\n", theirs: null, mine: "A typed\n", was: "A\n" });
  });

  it("goes back to the changed state when mine is brought back", () => {
    const back = bringBackMine({ base: "B\n", text: "B edited\n", theirs: null, mine: "A typed\n", was: "A\n" });
    expect(back).toEqual({ base: "A\n", text: "A typed\n", theirs: "B\n", mine: null, was: null });
    expect(changedLine("MEMORY.md", back, false)).toEqual({ text: "MEMORY.md changed while you were editing.", action: "Show the new version", main: "Save mine anyway" });
  });

  it("sends the version taken as the base of a save once mine was brought back", () => {
    expect(baseOfSave(bringBackMine(takeNewVersion(told)))).toBe("B\n");
  });

  it("says nothing once mine is brought back when mine is what the file holds", () => {
    const back = bringBackMine({ base: "B\n", text: "B\n", theirs: null, mine: "B\n", was: "A\n" });
    expect(back).toEqual({ base: "B\n", text: "B\n", theirs: null, mine: null, was: null });
    expect(changedLine("MEMORY.md", back, false)).toBeNull();
  });

  it("says nothing once mine is brought back when the file is back to what the editor started from", () => {
    // The file went back to A while the version taken was edited; nothing was typed since.
    const taken = onDisk(takeNewVersion(told), "A\n");
    const back = bringBackMine(taken);
    expect(back).toEqual({ base: "A\n", text: "A typed\n", theirs: null, mine: null, was: null });
    expect(changedLine("MEMORY.md", back, false)).toBeNull();
  });

  it("keeps the first mine when the version taken was edited and a newer version is taken again", () => {
    const edited = { ...takeNewVersion(told), text: "B edited\n" };
    const again = takeNewVersion(onDisk(edited, "C\n"));
    expect(again).toEqual({ base: "C\n", text: "C\n", theirs: null, mine: "A typed\n", was: "A\n" });
  });

  it("sends the new version it was told of as the base of a save, else the text it started from", () => {
    expect(baseOfSave(told)).toBe("B\n");
    expect(baseOfSave({ ...told, theirs: null })).toBe("A\n");
  });

  it("counts what was sent as its base after a save that stays open, and drops the new version it was told of", () => {
    expect(savedAs({ base: "A\n", text: "A typed more\n", theirs: "B\n", mine: null, was: null }, "A typed\n")).toEqual({ base: "A typed\n", text: "A typed more\n", theirs: null, mine: null, was: null });
  });
});

describe("changedLine (X133)", () => {
  const told = { base: "A\n", text: "A typed\n", theirs: "B\n", mine: null, was: null };

  it("says the file changed while the user's text shows", () => {
    expect(changedLine("MEMORY.md", told, false)).toEqual({ text: "MEMORY.md changed while you were editing.", action: "Show the new version", main: "Save mine anyway" });
  });

  it("says the new version is read only while it shows", () => {
    expect(changedLine("TEAM.md", told, true)).toEqual({ text: "This is the new version, read only. Yours is kept.", action: "Back to mine", main: "Use the new version" });
  });

  it("says the new version is being edited once taken", () => {
    expect(changedLine("MEMORY.md", takeNewVersion(told), false)).toEqual({ text: "Now editing the new version.", action: "Bring back mine", main: "Save" });
  });

  it("is gone when no new version is told of nor taken", () => {
    expect(changedLine("MEMORY.md", { ...told, theirs: null }, true)).toBeNull();
  });
});

describe("takesClick (X133)", () => {
  it("ignores a click on the relabelled main button for 1 s after it changed", () => {
    expect(takesClick(10_000, 10_999)).toBe(false);
    expect(takesClick(10_000, 11_000)).toBe(true);
  });
});

describe("relabelled (X133)", () => {
  it("guards the main button of the file whose label changed for 1 s", () => {
    const shown = relabelled(null, "TEAM.md", "Save", 10_000);
    const changed = relabelled(shown, "TEAM.md", "Save mine anyway", 20_000);
    expect(takesClickOn(changed, "TEAM.md", 20_999)).toBe(false);
    expect(takesClickOn(changed, "TEAM.md", 21_000)).toBe(true);
    expect(relabelled(changed, "TEAM.md", "Save mine anyway", 20_500)).toEqual(changed);
  });

  it("starts a newly opened file unguarded, whatever the last file's label did", () => {
    const changed = relabelled(relabelled(null, "TEAM.md", "Save", 10_000), "TEAM.md", "Save mine anyway", 20_000);
    expect(takesClickOn(changed, "MEMORY.md", 20_100)).toBe(true);
    const opened = relabelled(changed, "MEMORY.md", "Save", 20_100);
    expect(takesClickOn(opened, "MEMORY.md", 20_200)).toBe(true);
  });
});

describe("saveErrorUnder (X133)", () => {
  it("shows a failed save's error only under the file it belongs to", () => {
    const failed = { path: "MEMORY.md", error: "disk full" };
    expect(saveErrorUnder(failed, "TEAM.md")).toBeNull();
    expect(saveErrorUnder(failed, "MEMORY.md")).toBe("disk full");
    expect(saveErrorUnder(null, "MEMORY.md")).toBeNull();
  });
});

describe("purging a file of a teammate's synced folder (X127)", () => {
  const synced = { id: "5f2a9c1e7b3d", name: "Mira", workspace: "w1", home: "w-book", home_wait: null };
  const central = { central: null };

  it("is offered on the central host alone, for a synced teammate", () => {
    expect(teamFilePurge(synced, { central: "studio-mini" }, "MEMORY.md")).toBeNull();
    expect(teamFilePurge(synced, undefined, "MEMORY.md")).toBeNull();
    expect(teamFilePurge({ ...synced, home: null }, central, "MEMORY.md")).toBeNull();
    expect(teamFilePurge({ ...synced, home: null, home_wait: "central" }, central, "MEMORY.md")?.params.path).toBe("5f2a9c1e7b3d/memory/MEMORY.md");
  });

  it("names the file by its path in the team folder, with kind team", () => {
    expect(teamFilePurge(synced, central, "log/2026-12-03.md")?.params).toEqual({ kind: "team", workspace: "w1", path: "5f2a9c1e7b3d/memory/log/2026-12-03.md" });
    expect(teamFilePurge(synced, central, "TEAM.md")?.params).toEqual({ kind: "team", workspace: "w1", path: "TEAM.md" });
  });

  it("says what goes, and that a line deleted from a day log comes back", () => {
    expect(teamFilePurge(synced, central, "log/2026-12-03.md")?.ask).toEqual({
      title: "Purge log/2026-12-03.md of Mira?",
      message:
        "This removes the file from Mira's folder on every host, along with its set-aside copies. Changes to it that other hosts haven't synced yet are removed too, and no copy is kept. It can't be undone.\n\nA line deleted from a day log comes back from the other hosts: purge the day to remove a secret written in it.",
      action: "Purge file",
      variant: "danger",
      start: "cancel",
    });
    expect(teamFilePurge(synced, central, "TEAM.md")?.ask.message).toBe(
      "This removes TEAM.md from the team folder on every host, along with its set-aside copies. Changes to it that other hosts haven't synced yet are removed too, and no copy is kept. It can't be undone.",
    );
  });

  it("says that MEMORY.md's nightly copies keep its text, and says nothing of them for a note", () => {
    expect(teamFilePurge(synced, central, "MEMORY.md")?.ask.message).toBe(
      "This removes the file from Mira's folder on every host, along with its set-aside copies. Changes to it that other hosts haven't synced yet are removed too, and no copy is kept. It can't be undone.\n\nIts nightly copies keep what it held until each is purged on its own or ages out after 30 nights.",
    );
    expect(teamFilePurge(synced, central, "notes/releases.md")?.ask.message).toBe(
      "This removes the file from Mira's folder on every host, along with its set-aside copies. Changes to it that other hosts haven't synced yet are removed too, and no copy is kept. It can't be undone.",
    );
  });
});
