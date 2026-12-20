import { describe, expect, it } from "vitest";
import type { Teammate } from "@desktop/lib/protocol";
import { TEAMMATE_TABS, chatWaitLine, hireProjectPicks, hireProjectsNote, pickHireProject, rowEnd, shownTeam, teammateLine, waited } from "./teamView";

const mate = (over: Partial<Teammate>): Teammate => ({ id: "t1", workspace: "w1", name: "Mira", role: "CTO", instructions: "", color: "violet", project_ids: [], all_projects: true, paused: false, hired_at: 1, ...over });

describe("shownTeam", () => {
  const mira = mate({ chat: 7 });
  const quinn = mate({ id: "t2", name: "Quinn", role: "QA", color: "sand", chat: 8 });
  const bo = mate({ id: "t3", name: "Bo", role: "Backend", color: "blue", workspace: "w2" });
  const hosts = {
    mac: { status: "connected", account: "acct", team: [mira, quinn, bo], boardAsks: [{ teammate: "t2" }], states: { 7: "working" as const } },
    studio: { status: "connected", account: "acct", team: [mate({ id: "t9", name: "Dez", role: "Designer", paused: true })], boardAsks: [], states: {} },
    away: { status: "offline", account: "acct", team: [mate({ id: "t8", name: "Ada" })], boardAsks: [], states: {} },
  };

  it("lists the shown workspace's teammates on every connected member", () => {
    expect(shownTeam(hosts, { host: "mac", id: "w1", account: "acct" })).toEqual([
      { host: "mac", row: { id: "t1", name: "Mira", role: "CTO", color: "violet", initial: "M", end: "working" } },
      { host: "mac", row: { id: "t2", name: "Quinn", role: "QA", color: "sand", initial: "Q", end: "ask" } },
      { host: "studio", row: { id: "t9", name: "Dez", role: "Designer", color: "violet", initial: "D", end: "paused" } },
    ]);
  });

  it("lists every workspace's teammates under All workspaces", () => {
    expect(shownTeam(hosts, null).map((t) => t.row.name)).toEqual(["Mira", "Quinn", "Bo", "Dez"]);
  });

  it("lists a synced teammate once, from the host that runs it, though every member lists it (X127)", () => {
    const synced = (runs_here: boolean) => mate({ id: "s1", name: "Noa", home: "w-mac", home_name: "mac", runs_here });
    const both = {
      mac: { status: "connected", account: "acct", team: [mira, synced(true)], boardAsks: [], states: {} },
      studio: { status: "connected", account: "acct", team: [synced(false)], boardAsks: [], states: {} },
    };
    expect(shownTeam(both, null).map((t) => [t.host, t.row.name])).toEqual([
      ["mac", "Mira"],
      ["mac", "Noa"],
    ]);
    const first = { studio: both.studio, mac: both.mac };
    expect(shownTeam(first, null).map((t) => [t.host, t.row.name])).toEqual([
      ["mac", "Mira"],
      ["mac", "Noa"],
    ]);
    // Of another account, it is another teammate.
    const apart = { ...both, studio: { ...both.studio, account: "else" } };
    expect(shownTeam(apart, null).map((t) => t.host)).toEqual(["mac", "mac", "studio"]);
  });

  it("keeps a host of another account out", () => {
    const other = { ...hosts, studio: { ...hosts.studio, account: "else" } };
    expect(shownTeam(other, { host: "mac", id: "w1", account: "acct" }).map((t) => t.row.name)).toEqual(["Mira", "Quinn"]);
  });
});

describe("a teammate's page", () => {
  it("says the role and who the teammate reports to", () => {
    const team = [{ id: "t1", name: "Mira" }];
    expect(teammateLine({ role: "QA", reports_to: "t1" }, team)).toBe("QA · reports to Mira");
    expect(teammateLine({ role: "CTO", reports_to: null }, team)).toBe("CTO · reports to you");
    expect(teammateLine({ role: "QA", reports_to: "gone" }, team)).toBe("QA · reports to you");
  });

  it("says where a teammate runs, or what its home waits for, where its chat would start (X127)", () => {
    expect(chatWaitLine(mate({ paused: true, runs_here: false, home_name: "Air" }))).toBe("Mira is paused. Resume to chat.");
    expect(chatWaitLine(mate({ home: "w-air", home_name: "Air", runs_here: false }))).toBe("Runs on Air");
    expect(chatWaitLine(mate({ home_wait: "central", runs_here: false }))).toBe("Waiting for the central host");
    expect(chatWaitLine(mate({}))).toBe("Starting Mira's chat…");
  });

  it("has four tabs", () => {
    expect(TEAMMATE_TABS.map((t) => t.label)).toEqual(["Chat", "Work", "Routines", "Memory"]);
  });

  it("says how long an ask has waited", () => {
    const at = 1_000_000;
    expect([waited(at, at + 20_000), waited(at, at + 4 * 60_000 + 5_000), waited(at, at + 125 * 60_000)]).toEqual(["Waiting", "Waiting 4 min", "Waiting 2 h"]);
  });

  it("names a row's end", () => {
    expect([rowEnd("ask"), rowEnd("limit"), rowEnd("rest")]).toEqual([
      { label: "Needs input", needs: true },
      { label: "At the daily limit", needs: false },
      { label: "Resting", needs: false },
    ]);
  });
});

describe("the Hire sheet's projects (X136)", () => {
  const projects = [
    { id: "p1", name: "storefront" },
    { id: "p2", name: "api" },
  ];

  it("starts with every project, and narrows to the ones picked", () => {
    expect(hireProjectPicks([], projects)).toEqual([
      { id: "", label: "Every project", on: true },
      { id: "p1", label: "storefront", on: false },
      { id: "p2", label: "api", on: false },
    ]);
    expect(pickHireProject([], projects, "p2")).toEqual(["p2"]);
    expect(hireProjectPicks(["p2"], projects).map((p) => p.on)).toEqual([false, false, true]);
  });

  it("keeps the picked in the workspace's order, and goes back to every project", () => {
    expect(pickHireProject(["p2"], projects, "p1")).toEqual(["p1", "p2"]);
    expect(pickHireProject(["p1", "p2"], projects, "p1")).toEqual(["p2"]);
    expect(pickHireProject(["p2"], projects, "p2")).toEqual([]);
    expect(pickHireProject(["p1"], projects, "")).toEqual([]);
  });

  it("says what the teammate may work in", () => {
    expect(hireProjectsNote("Dez", [], projects)).toBe("Dez may work in every project of the workspace, new ones too.");
    expect(hireProjectsNote("Dez", ["p2"], projects)).toBe("Dez may work in api only.");
    expect(hireProjectsNote("", ["p1", "p2"], projects)).toBe("The teammate may work in storefront and api only.");
  });
});
