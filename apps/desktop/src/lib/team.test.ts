import { describe, expect, it } from "vitest";
import type { Session, Teammate } from "./protocol";
import { CHAT_MODES, ROLE_TEMPLATES, SESSION_MODES, addWriteDir, canHire, chatMode, chatModeHint, connectorSwitches, noConnectors, toggleConnector, removeWriteDir, chatToStart, hireParams, nextColor, patched, profileEdit, sessionMode, projectSwitches, setAllProjects, startedBy, teamRows, teammateMeta, toggleProject, withTemplate, workspaceProjects } from "./team";

const mate = (over: Partial<Teammate>): Teammate => ({
  id: "t1",
  workspace: "w1",
  name: "Mira",
  role: "CTO",
  instructions: "",
  color: "violet",
  project_ids: [],
  all_projects: true,
  paused: false,
  chat: null,
  hired_at: 1,
  ...over,
});

describe("teamRows", () => {
  it("lists a workspace's teammates in the order hired, each with its mark", () => {
    const team = [mate({}), mate({ id: "t2", name: "quinn", role: "QA", color: "sand" }), mate({ id: "t3", workspace: "w2", name: "Otto" })];
    expect(teamRows(team, "w1", {})).toEqual([
      { id: "t1", name: "Mira", role: "CTO", color: "violet", initial: "M", end: "rest" },
      { id: "t2", name: "quinn", role: "QA", color: "sand", initial: "Q", end: "rest" },
    ]);
  });

  it("ends a row with what its teammate is doing", () => {
    const team = [
      mate({ id: "a", chat: 1 }),
      mate({ id: "b", chat: 2 }),
      mate({ id: "c", chat: 3 }),
      mate({ id: "d", chat: 4, paused: true }),
      mate({ id: "e", chat: 9 }),
    ];
    const states = { 1: "working", 2: "blocked", 3: "done", 4: "working" } as const;
    expect(teamRows(team, "w1", states).map((r) => r.end)).toEqual(["working", "ask", "rest", "paused", "rest"]);
  });
});

describe("the Hire dialog", () => {
  it("may hire once the name and the role are filled in", () => {
    expect(canHire({ name: "", role: "QA" })).toBe(false);
    expect(canHire({ name: "Quinn", role: "  " })).toBe(false);
    expect(canHire({ name: " Quinn ", role: "QA" })).toBe(true);
  });

  it("sends every project when none is picked, else the picked ones", () => {
    const form = { name: " Quinn ", role: "QA", instructions: "Test what lands in Testing.", color: "sand" as const, projects: [] as string[], mode: "manual" };
    expect(hireParams("w1", form)).toEqual({
      workspace: "w1",
      name: "Quinn",
      role: "QA",
      instructions: "Test what lands in Testing.",
      color: "sand",
      project_ids: [],
      all_projects: true,
      mode: "manual",
    });
    expect(hireParams("w1", { ...form, projects: ["p1"] })).toMatchObject({ project_ids: ["p1"], all_projects: false });
  });
});

describe("the Hire dialog's roles and modes", () => {
  const form = { name: "Quinn", role: "CTO", instructions: "Lead.", color: "sand" as const, projects: ["p1"], mode: "auto" };

  it("fills in a picked role and what it does, and keeps the rest", () => {
    expect(withTemplate(form, "QA")).toEqual({ ...form, role: "QA", instructions: "You are the team's QA. When work is ready for testing, start a session on its branch that runs the app and the tests and tries to break the feature. Report what you found. Never fix the code yourself: send it back with clear steps." });
  });

  it("leaves the role and what it does to the user for Blank", () => {
    expect(withTemplate(form, "Blank")).toEqual({ ...form, role: "", instructions: "" });
  });

  it("offers the three modes a session may run in, Accept edits first", () => {
    expect(SESSION_MODES).toEqual([
      { id: "acceptEdits", label: "Accept edits" },
      { id: "manual", label: "Manual" },
      { id: "auto", label: "Auto" },
    ]);
  });
});

describe("a teammate's chat", () => {
  it("is started when the teammate has none, or the one recorded is gone", () => {
    expect(chatToStart(mate({ chat: null }), false)).toBe(true);
    expect(chatToStart(mate({ chat: 7 }), false)).toBe(true);
    expect(chatToStart(mate({ chat: 7 }), true)).toBe(false);
  });

  it("is not started while the teammate is paused", () => {
    expect(chatToStart(mate({ chat: null, paused: true }), false)).toBe(false);
  });
});

describe("a session a teammate started", () => {
  const session = (teammate?: string) => ({ id: "s1", teammate }) as Session;

  it("says who started it, by name", () => {
    expect(startedBy(session("t1"), [mate({})])).toEqual({ id: "t1", name: "Mira", color: "violet", initial: "M", text: "Started by Mira" });
  });

  it("is the user's own once the teammate is let go, and when no teammate started it", () => {
    expect(startedBy(session("gone"), [mate({})])).toBeNull();
    expect(startedBy(session(), [mate({})])).toBeNull();
  });
});

describe("teammateMeta", () => {
  it("names the role, the workspace and the projects", () => {
    expect(teammateMeta(mate({}), "Personal", [])).toBe("CTO · Personal workspace · all projects");
    const names = [
      { id: "p1", name: "storefront" },
      { id: "p2", name: "api" },
    ];
    expect(teammateMeta(mate({ all_projects: false, project_ids: ["p2", "p1"] }), "Personal", names)).toBe("CTO · Personal workspace · api, storefront");
    expect(teammateMeta(mate({ all_projects: false, project_ids: [] }), "Personal", names)).toBe("CTO · Personal workspace · no projects");
  });
});

describe("the Hire dialog's roles", () => {
  it("offers the eight roles of the design, Blank last and empty", () => {
    expect(ROLE_TEMPLATES.map((t) => t.role)).toEqual(["CTO", "QA", "Designer", "DB expert", "Frontend", "Backend", "Reviewer", "Blank"]);
    expect(ROLE_TEMPLATES[7]).toEqual({ role: "Blank", hint: "Write your own", instructions: "" });
    expect(ROLE_TEMPLATES[1].hint).toBe("Tests what is ready");
  });

  it("gives each new teammate the next colour, round again after five", () => {
    expect([0, 1, 2, 3, 4, 5].map(nextColor)).toEqual(["violet", "sand", "blue", "grey", "clay", "violet"]);
  });
});

describe("workspaceProjects", () => {
  it("lists a workspace's projects once each, in the order of its sections", () => {
    const sections = [
      { id: "s2", project_ids: ["p3", "p1"] },
      { id: "s1", project_ids: ["p1", "p2"] },
      { id: "s9", project_ids: ["p4"] },
    ];
    const projects = [
      { id: "p1", name: "storefront" },
      { id: "p2", name: "api" },
      { id: "p3", name: "docs" },
      { id: "p4", name: "elsewhere" },
    ];
    expect(workspaceProjects({ section_ids: ["s1", "s2"] }, sections, projects).map((p) => p.name)).toEqual(["storefront", "api", "docs"]);
  });
});

describe("a teammate's Profile", () => {
  const projects = [
    { id: "p1", name: "storefront" },
    { id: "p2", name: "api" },
    { id: "p3", name: "docs" },
  ];

  it("shows a switch per project of the workspace, all on and locked while every project is allowed", () => {
    expect(projectSwitches(mate({ all_projects: false, project_ids: ["p2"] }), projects)).toEqual([
      { id: "p1", name: "storefront", on: false, locked: false, hint: "No access" },
      { id: "p2", name: "api", on: true, locked: false, hint: undefined },
      { id: "p3", name: "docs", on: false, locked: false, hint: "No access" },
    ]);
    expect(projectSwitches(mate({ all_projects: true }), projects).map((p) => [p.on, p.locked])).toEqual([
      [true, true],
      [true, true],
      [true, true],
    ]);
  });

  it("turns one project on or off, keeping the workspace's order", () => {
    const t = mate({ all_projects: false, project_ids: ["p3"] });
    expect(toggleProject(t, projects, "p1")).toEqual({ id: "t1", project_ids: ["p1", "p3"] });
    expect(toggleProject(t, projects, "p3")).toEqual({ id: "t1", project_ids: [] });
  });

  it("allows every project, and going back keeps the ones there now", () => {
    expect(setAllProjects(mate({ all_projects: false, project_ids: ["p1"] }), projects, true)).toEqual({ id: "t1", all_projects: true });
    expect(setAllProjects(mate({ all_projects: true }), projects, false)).toEqual({ id: "t1", all_projects: false, project_ids: ["p1", "p2", "p3"] });
  });

  it("shows a change at once, so the next one builds on it", () => {
    const t = mate({ all_projects: false, project_ids: [] });
    const other = mate({ id: "t2", name: "Quinn" });
    const [first] = patched([t, other], toggleProject(t, projects, "p1"));
    expect(patched([first, other], toggleProject(first, projects, "p2"))).toEqual([{ ...t, project_ids: ["p1", "p2"] }, other]);
  });

  it("shows Manual as the mode of a teammate hired with none: its sessions run in Manual at most", () => {
    expect(sessionMode(mate({ mode: null }))).toBe("manual");
    expect(sessionMode(mate({ mode: "auto" }))).toBe("auto");
  });

  it("saves a changed field trimmed, and nothing when it is unchanged or empty where one is needed", () => {
    const t = mate({ instructions: "Lead." });
    expect(profileEdit(t, "name", " Mia ")).toEqual({ id: "t1", name: "Mia" });
    expect(profileEdit(t, "name", "Mira")).toBeNull();
    expect(profileEdit(t, "name", "  ")).toBeNull();
    expect(profileEdit(t, "role", "")).toBeNull();
    expect(profileEdit(t, "instructions", "")).toEqual({ id: "t1", instructions: "" });
  });
  it("shows the mode of a teammate's chat, Manual until the user picks another", () => {
    expect(CHAT_MODES.map((m) => m.label)).toEqual(["Manual", "Accept edits", "Auto"]);
    expect(chatMode(mate({}))).toBe("manual");
    expect(chatMode(mate({ chat_mode: "acceptEdits" }))).toBe("acceptEdits");
  });

  it("adds a folder a teammate may write in once, and takes one away", () => {
    const t = mate({ write_dirs: ["/Users/sam/Documents"] });
    expect(addWriteDir(t, " /Users/sam/Notes ")).toEqual({ id: "t1", write_dirs: ["/Users/sam/Documents", "/Users/sam/Notes"] });
    expect(addWriteDir(t, "/Users/sam/Documents/")).toBeNull();
    expect(addWriteDir(t, "  ")).toBeNull();
    expect(addWriteDir(mate({}), "~/Notes")).toEqual({ id: "t1", write_dirs: ["~/Notes"] });
    expect(removeWriteDir(t, "/Users/sam/Documents")).toEqual({ id: "t1", write_dirs: [] });
  });
  it("says what each mode of a teammate's chat lets it do unasked", () => {
    expect(chatModeHint("Mira", "manual")).toBe("Mira asks before anything but its moonlet commands, reading the web and writing in its folders.");
    expect(chatModeHint("Mira", "acceptEdits")).toBe("Mira also runs file commands such as mkdir and mv in its folders without asking.");
    expect(chatModeHint("Mira", "auto")).toBe("Mira decides alone what is safe to run. A command Mira runs can write outside its folders.");
  });
  it("lists the chat's connectors with the ones the teammate uses unasked turned on", () => {
    const t = mate({ connectors: ["Linear", "Old tracker"] });
    const servers = [
      { name: "Slack", status: "needs-auth" },
      { name: "Linear", status: "connected" },
      { name: "Docs", status: "failed" },
    ];
    expect(connectorSwitches(t, servers)).toEqual([
      { name: "Docs", on: false, hint: "Not connected" },
      { name: "Linear", on: true, hint: undefined },
      { name: "Old tracker", on: true, hint: "Not in this chat now" },
      { name: "Slack", on: false, hint: "Needs sign-in" },
    ]);
    expect(connectorSwitches(mate({}), null)).toEqual([]);
  });

  it("does not say what a chat has before the chat answered", () => {
    expect(connectorSwitches(mate({ chat: 4, connectors: ["Linear"] }), undefined)).toEqual([{ name: "Linear", on: true, hint: "Asking Mira's chat" }]);
    expect(noConnectors(mate({}), undefined)).toBe("They show once Mira's chat has started.");
    expect(noConnectors(mate({ chat: 4 }), undefined)).toBe("Asking Mira's chat for its connectors.");
    expect(noConnectors(mate({ chat: 4 }), [])).toBe("Claude has none set up in this chat.");
  });

  it("turns a connector on and off", () => {
    expect(toggleConnector(mate({ connectors: ["Linear"] }), "Slack")).toEqual({ id: "t1", connectors: ["Linear", "Slack"] });
    expect(toggleConnector(mate({ connectors: ["Linear"] }), "Linear")).toEqual({ id: "t1", connectors: [] });
  });
});
