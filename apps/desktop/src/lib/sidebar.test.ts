import { describe, expect, it } from "vitest";
import { arrange, arrangeShared, clampSidebarWidth, sessionRowSelected, compact, lastActive, sectionParts, sharedSessionOrder, shownSections, groupHeading, holdsProject, hostSections, projectRemoval, sessionBadge, sessionGlyph, sessionMenu, openShortcut, moveUnderTargets, workspaceSections } from "./sidebar";
import type { Project, Section, Session, Workspace } from "./protocol";
import { taskGroups } from "./sessionRows";

const p = (id: string, name: string): Project => ({ id, name, path: `/${name}`, base_branch: "main" });
const s = (id: string, project: string, extra: Partial<Session> = {}): Session => ({
  id,
  project_id: project,
  name: id,
  branch: `moonlet/${id}`,
  base: "main",
  path: `/w/${id}`,
  agent: "claude",
  archived: false,
  created_at: Number(id.replace(/\D/g, "")) || 0,
  workspace_id: "personal",
  terminals: [],
  layout: null,
  ...extra,
});
const sec = (view: Partial<Section["view"]> = {}, extra: Partial<Section> = {}): Section => ({
  id: "w",
  name: "Work",
  project_ids: ["a", "b"],
  view: { group_by: "project", sort_by: "created", filter: [], ...view },
  created_at: 0,
  ...extra,
});

const projects = [p("a", "api"), p("b", "web"), p("c", "other")];
const sessions = [s("s1", "a"), s("s2", "a"), s("s3", "b", { archived: true }), s("s4", "c"), s("s5", "b")];

describe("sidebar arrange", () => {
  it("groups by task, one group per task in order of the newest session, then sessions with no task (X46)", () => {
    const task = (x: Session) => (x.id === "s1" || x.id === "s5" ? { key: "MOON-142", title: "Remote hosts" } : x.id === "s2" ? { key: "MOON-144", title: "File tabs" } : null);
    const g = arrange("personal", sec({ group_by: "task" }), projects, [...sessions, s("s6", "a")], () => null, () => 0, () => false, task);
    expect(g.map((x) => [x.kind, x.label, x.sessions.map((y) => y.id)])).toEqual([
      ["task", "MOON-142 Remote hosts", ["s5", "s1"]],
      ["task", "MOON-144 File tabs", ["s2"]],
      ["task", "No task", ["s6"]],
    ]);
  });

  it("groups by project in section order, newest first, without archived or foreign projects", () => {
    const g = arrange("personal", sec(), projects, sessions, () => null, () => 0);
    expect(g.map((x) => x.label)).toEqual(["api", "web"]);
    expect(g[0].sessions.map((x) => x.id)).toEqual(["s2", "s1"]);
    expect(g[1].sessions.map((x) => x.id)).toEqual(["s5"]);
  });

  it("keeps an archived session in its group while its row still plays the archive loader", () => {
    const g = arrange("personal", sec(), projects, sessions, () => null, () => 0, (x) => x.id === "s3");
    expect(g[1].sessions.map((x) => x.id)).toEqual(["s5", "s3"]);
  });

  it("filters, sorts by name and groups by status", () => {
    const g = arrange("personal", sec({ filter: ["a"], sort_by: "name", group_by: "status" }), projects, sessions, (x) => (x.id === "s1" ? "blocked" : "working"), () => 0);
    expect(g.map((x) => x.label)).toEqual(["Needs input", "Working"]);
    expect(g[1].sessions.map((x) => x.id)).toEqual(["s2"]);
  });

  it("shows only the sessions of its own workspace, for a project two workspaces share (X32)", () => {
    const mine = s("s1", "a");
    const theirs = s("s2", "a", { workspace_id: "acme" });
    expect(arrange("personal", sec(), projects, [mine, theirs], () => null, () => 0)[0].sessions.map((x) => x.id)).toEqual(["s1"]);
    expect(arrange("acme", sec(), projects, [mine, theirs], () => null, () => 0)[0].sessions.map((x) => x.id)).toEqual(["s2"]);
  });

  it("sorts by recent activity", () => {
    const g = arrange("personal", sec({ sort_by: "recent", group_by: "none" }), projects, sessions, () => null, (x) => (x.id === "s1" ? 99 : 1));
    expect(g[0].sessions[0].id).toBe("s1");
  });

  it("puts sessions pinned to the top first in their group, each part in the group's order (X112)", () => {
    const list = [s("s1", "a", { pinned_top: true }), s("s2", "a"), s("s3", "a", { pinned_top: true }), s("s4", "a")];
    const g = arrange("personal", sec(), projects, list, () => null, () => 0);
    expect(g[0].sessions.map((x) => x.id)).toEqual(["s3", "s1", "s4", "s2"]);
  });

  it("formats compact counts", () => {
    expect(compact(41)).toBe("41");
    expect(compact(5512)).toBe("5.5k");
    expect(compact(12400)).toBe("12k");
  });
});

describe("arrangeShared (a section on every member of an account, X68)", () => {
  const id = (name: string) => ({ origin: `github.com/acme/${name}`, root: `${name}-root` });
  const shop = (pid: string): Project => ({ ...p(pid, "shop"), identity: id("shop") });
  // This Mac has shop; studio-mini has shop under another id, and blog.
  const here = { host: "local", sec: sec({}, { project_ids: ["a"], missing: [id("blog"), id("docs")] }), projects: [shop("a")], sessions: [s("s1", "a"), s("s4", "a")] };
  const mini = {
    host: "studio-mini",
    sec: sec({}, { project_ids: ["x", "y"], missing: [id("docs")] }),
    projects: [shop("x"), { ...p("y", "blog"), identity: id("blog") }],
    sessions: [s("s3", "x"), s("s2", "y")],
  };
  const none = { stateOf: () => null, activeAt: () => 0, archiving: () => false, taskOf: () => null };

  it("shows each project once with every member's sessions, newest first, and says where the rest are", () => {
    const g = arrangeShared("personal", [here, mini], none);
    expect(g.map((x) => [x.label, x.host, x.projectId ?? null, x.on, x.sessions.map((e) => `${e.host}:${e.session.id}`)])).toEqual([
      ["shop", "local", "a", null, ["local:s4", "studio-mini:s3", "local:s1"]],
      // Only on studio-mini: its sessions, and its project row, are there.
      ["blog", "studio-mini", "y", { host: "studio-mini" }, ["studio-mini:s2"]],
      // On no connected member: named from its origin, with its identity
      // for Get docs on This Mac (X70).
      ["docs", "local", null, { missing: { origin: "github.com/acme/docs", root: "docs-root" } }, []],
    ]);
  });

  it("shows a nested session right after its parent, and as a top row when its parent is not in the group (X112)", () => {
    const local = { ...here, sessions: [s("s1", "a"), s("s4", "a"), s("s5", "a", { parent: "s1" }), s("s6", "a", { parent: "gone" }), s("s7", "a", { parent: "s6" })] };
    const g = arrangeShared("personal", [local, mini], none);
    expect(g[0].sessions.map((e) => e.session.id)).toEqual(["s6", "s7", "s4", "s3", "s1", "s5"]);
  });

  it("keeps a pinned nested session right after its unpinned parent (X112)", () => {
    const local = { ...here, sessions: [s("s1", "a"), s("s4", "a"), s("s5", "a", { parent: "s1", pinned_top: true })] };
    expect(arrangeShared("personal", [local, mini], none)[0].sessions.map((e) => e.session.id)).toEqual(["s4", "s3", "s1", "s5"]);
  });

  it("merges status groups across members in their usual order", () => {
    const state = (host: string, x: Session) => (host === "studio-mini" && x.id === "s3" ? "blocked" : "idle");
    const g = arrangeShared("personal", [{ ...here, sec: { ...here.sec, view: { ...here.sec.view, group_by: "status" } } }, mini], { ...none, stateOf: state });
    expect(g.map((x) => [x.label, x.sessions.map((e) => e.session.id)])).toEqual([
      ["Needs input", ["s3"]],
      ["Idle", ["s4", "s2", "s1"]],
    ]);
  });

  it("filters every member by the projects picked on the shown one", () => {
    // Shown with only shop picked: studio-mini's blog sessions stay out.
    const filtered = { ...here, sec: { ...here.sec, view: { ...here.sec.view, filter: ["a"] } } };
    const g = arrangeShared("personal", [filtered, mini], none);
    // Nor does a project no member has, which was not picked either.
    expect(g.map((x) => [x.label, x.sessions.map((e) => e.session.id)])).toEqual([["shop", ["s4", "s3", "s1"]]]);
  });

  it("puts live agents first by recent activity, working or needing input, then the rest by their last output", () => {
    const recent = { ...here, sec: { ...here.sec, view: { ...here.sec.view, sort_by: "recent" as const } }, sessions: [s("s1", "a"), s("s4", "a"), s("s5", "a"), s("s6", "a")] };
    // s1 works and s5 needs input but printed long ago; s4 and s6 are at rest
    // with fresher output.
    const state = (_h: string, x: Session) => (x.id === "s1" ? "working" : x.id === "s5" ? "blocked" : x.id === "s4" ? "done" : null);
    const at: Record<string, number> = { s1: 10, s4: 90, s5: 20, s6: 50 };
    const g = arrangeShared("personal", [recent], { ...none, stateOf: state, activeAt: (_h, x) => at[x.id] });
    expect(g[0].sessions.map((e) => e.session.id)).toEqual(["s5", "s1", "s4", "s6"]);
  });

  it("lists a task with a live agent first in the task sub-header layout, sessions without a task still last (X48)", () => {
    const recent = { ...here, sec: { ...here.sec, view: { ...here.sec.view, sort_by: "recent" as const } }, sessions: [s("s1", "a"), s("s4", "a"), s("s5", "a")] };
    const g = arrangeShared("personal", [recent], { ...none, stateOf: (_h, x) => (x.id === "s1" ? "working" : "idle"), activeAt: (_h, x) => ({ s1: 10, s4: 90, s5: 50 })[x.id]! });
    const lines = { s1: { key: "MOON-144", title: "File tabs", column: "in_progress" as const, outOfSync: false }, s5: { key: "MOON-142", title: "Remote hosts", column: "todo" as const, outOfSync: false } };
    const groups = taskGroups(g[0].sessions.map((e) => e.session.id), lines, { sources: true, groupedByTask: false });
    expect(groups?.map((t) => [t.key, t.ids])).toEqual([
      ["MOON-144", ["s1"]],
      ["MOON-142", ["s5"]],
      ["", ["s4"]],
    ]);
  });
});

describe("shownSections (X68)", () => {
  const ws = (section_ids: string[]): Workspace => ({ id: "W", name: "Personal", color: "clay", section_ids, claude_profile: null, created_at: 0 });
  const named = (id: string, name: string) => sec({}, { id, name });
  const hosts = [
    { host: "local", account: "acct", workspaces: [ws(["a", "c"])], sections: [named("a", "1devstudio"), named("c", "Clients")] },
    // studio-mini has not heard of "Clients" yet.
    { host: "studio-mini", account: "acct", workspaces: [ws(["a"])], sections: [named("a", "1devstudio")] },
    // A host outside the account, whose workspace has the same id.
    { host: "devbox", account: "devbox", workspaces: [ws(["z"])], sections: [named("z", "Lab")] },
  ];

  it("lists the shown workspace's sections once, from the shown member first, with every member of its account holding each", () => {
    expect(shownSections({ host: "local", id: "W", account: "acct" }, hosts).map((x) => [x.ws.id, x.sec.name, x.hosts])).toEqual([
      ["W", "1devstudio", ["local", "studio-mini"]],
      ["W", "Clients", ["local"]],
    ]);
    // Shown from studio-mini, its sections lead.
    expect(shownSections({ host: "studio-mini", id: "W", account: "acct" }, hosts).map((x) => [x.sec.name, x.hosts])).toEqual([
      ["1devstudio", ["studio-mini", "local"]],
      ["Clients", ["local"]],
    ]);
    expect(shownSections({ host: "devbox", id: "W", account: "devbox" }, hosts).map((x) => [x.sec.name, x.hosts])).toEqual([["Lab", ["devbox"]]]);
  });

  it("builds each member's side of a section from what that member lists", () => {
    const parts = sectionParts(["local", "studio-mini"], named("a", "1devstudio"), {
      sections: { local: [named("a", "1devstudio")], "studio-mini": [{ ...named("a", "1devstudio"), project_ids: ["x"] }] },
      projects: { local: [], "studio-mini": [p("x", "shop")] },
      sessions: { local: [], "studio-mini": [s("s9", "x")] },
    });
    expect(parts.map((x) => [x.host, x.sec.project_ids, x.projects.map((q) => q.id), x.sessions.map((q) => q.id)])).toEqual([
      ["local", ["a", "b"], [], []],
      ["studio-mini", ["x"], ["x"], ["s9"]],
    ]);
  });

  it("lists the sessions other members run with the central host's own, each under its copy host, once (X88)", () => {
    const owner = { worker: "book-id", name: "MacBook", reachable: true };
    const parts = sectionParts(["local"], named("a", "1devstudio"), {
      sections: { local: [{ ...named("a", "1devstudio"), project_ids: ["a"] }] },
      projects: { local: [p("a", "shop")] },
      sessions: {
        local: [s("s1", "a")],
        "local#copy:s7": [s("s7", "a", { owner })],
        // The app also lists s9 from the MacBook itself: shown from there only.
        "local#copy:s9": [s("s9", "a", { owner })],
        macbook: [s("s9", "a")],
      },
    });
    const g = arrangeShared("personal", parts, { stateOf: () => null, activeAt: () => 0, archiving: () => false, taskOf: () => null });
    expect(g.map((x) => [x.label, x.sessions.map((e) => `${e.host} ${e.session.id}`)])).toEqual([["shop", ["local#copy:s7 s7", "local s1"]]]);
  });

  it("lists a session two members both list, as while it moves between them, once (X73)", () => {
    const shopA = { ...p("a", "shop"), identity: { origin: "github.com/acme/shop", root: "r" } };
    const shopX = { ...p("x", "shop"), identity: { origin: "github.com/acme/shop", root: "r" } };
    const parts = sectionParts(["local", "studio-mini"], { ...named("a", "1devstudio"), project_ids: ["a"] }, {
      sections: { local: [{ ...named("a", "1devstudio"), project_ids: ["a"] }], "studio-mini": [{ ...named("a", "1devstudio"), project_ids: ["x"] }] },
      projects: { local: [shopA], "studio-mini": [shopX] },
      // s9 moved to studio-mini; this Mac still lists it until it lets go.
      sessions: { local: [s("s1", "a"), s("s9", "a")], "studio-mini": [s("s9", "x"), s("s2", "x")] },
    });
    const g = arrangeShared("personal", parts, { stateOf: () => null, activeAt: () => 0, archiving: () => false, taskOf: () => null });
    expect(g.map((x) => [x.label, x.sessions.map((e) => `${e.host} ${e.session.id}`)])).toEqual([["shop", ["local s9", "studio-mini s2", "local s1"]]]);
  });

  it("holds a session once in a group even when two parts bring it, so its row has one key (X73)", () => {
    const shopA = { ...p("a", "shop"), identity: { origin: "github.com/acme/shop", root: "r" } };
    const shopX = { ...p("x", "shop"), identity: { origin: "github.com/acme/shop", root: "r" } };
    const parts = [
      { host: "local", sec: { ...named("a", "1devstudio"), project_ids: ["a"] }, projects: [shopA], sessions: [s("s9", "a")] },
      { host: "studio-mini", sec: { ...named("a", "1devstudio"), project_ids: ["x"] }, projects: [shopX], sessions: [s("s9", "x"), s("s2", "x")] },
    ];
    const g = arrangeShared("personal", parts, { stateOf: () => null, activeAt: () => 0, archiving: () => false, taskOf: () => null });
    expect(g.map((x) => [x.label, x.sessions.map((e) => `${e.host} ${e.session.id}`)])).toEqual([["shop", ["local s9", "studio-mini s2"]]]);
  });

  it("still lists a copy another host listed before it went away (X88)", () => {
    const owner = { worker: "book-id", name: "MacBook", reachable: false };
    const of = {
      sections: { local: [{ ...named("a", "1devstudio"), project_ids: ["a"] }] },
      projects: { local: [p("a", "shop")] },
      // The MacBook's own list, kept from before it went to sleep.
      sessions: { local: [], "local#copy:s7": [s("s7", "a", { owner })], macbook: [s("s7", "a")] },
    };
    const rows = (connected: string[]) =>
      arrangeShared("personal", sectionParts(["local"], named("a", "1devstudio"), { ...of, connected }), { stateOf: () => null, activeAt: () => 0, archiving: () => false, taskOf: () => null }).flatMap((g) =>
        g.sessions.map((e) => e.host),
      );
    expect(rows(["local"])).toEqual(["local#copy:s7"]);
    expect(rows(["local", "macbook"])).toEqual([]);
  });

  it("orders sessions for ⌘1–9 as the sidebar shows them, skipping collapsed sections and groups", () => {
    const shopA = { ...p("a", "shop"), identity: { origin: "github.com/acme/shop", root: "r" } };
    const shopX = { ...p("x", "shop"), identity: { origin: "github.com/acme/shop", root: "r" } };
    const base = {
      shown: { host: "local", id: "W", account: "acct" },
      hosts: [
        { host: "local", account: "acct", workspaces: [ws(["a"])], sections: [{ ...named("a", "1devstudio"), project_ids: ["a"] }] },
        { host: "studio-mini", account: "acct", workspaces: [ws(["a"])], sections: [{ ...named("a", "1devstudio"), project_ids: ["x"] }] },
      ],
      projects: { local: [shopA], "studio-mini": [shopX] },
      sessions: { local: [s("s1", "a", { workspace_id: "W" })], "studio-mini": [s("s2", "x", { workspace_id: "W" })] },
      activeAt: () => 0,
      collapsed: {} as Record<string, boolean>,
    };
    expect(sharedSessionOrder(base)).toEqual([
      { host: "studio-mini", id: "s2" },
      { host: "local", id: "s1" },
    ]);
    expect(sharedSessionOrder({ ...base, collapsed: { "ws:local/a": true } })).toEqual([]);
    expect(sharedSessionOrder({ ...base, collapsed: { "local/a/proj:a": true } })).toEqual([]);
  });

  it("orders a session both members list, as while it moves between them, once for ⌘1–9 (X73)", () => {
    const shopA = { ...p("a", "shop"), identity: { origin: "github.com/acme/shop", root: "r" } };
    const shopX = { ...p("x", "shop"), identity: { origin: "github.com/acme/shop", root: "r" } };
    const order = sharedSessionOrder({
      shown: { host: "local", id: "W", account: "acct" },
      hosts: [
        { host: "local", account: "acct", workspaces: [ws(["a"])], sections: [{ ...named("a", "1devstudio"), project_ids: ["a"] }] },
        { host: "studio-mini", account: "acct", workspaces: [ws(["a"])], sections: [{ ...named("a", "1devstudio"), project_ids: ["x"] }] },
      ],
      projects: { local: [shopA], "studio-mini": [shopX] },
      sessions: { local: [s("s1", "a", { workspace_id: "W" })], "studio-mini": [s("s2", "x", { workspace_id: "W" }), s("s1", "x", { workspace_id: "W" })] },
      activeAt: () => 0,
      collapsed: {},
    });
    expect(order).toEqual([
      { host: "studio-mini", id: "s2" },
      { host: "local", id: "s1" },
    ]);
  });
});

describe("projectRemoval", () => {
  const home = sec({}, { id: "w1", name: "1devstudio", project_ids: ["a", "b"] });
  const other = sec({}, { id: "w2", name: "Acme", project_ids: ["b"] });

  it("only detaches a project another section still holds", () => {
    expect(projectRemoval([home, other], "w1", p("b", "acme-api"))).toEqual({ label: "Remove from 1devstudio", confirm: null });
  });

  it("asks before dropping a project no other section holds", () => {
    expect(projectRemoval([home, other], "w1", p("a", "moonlet"))).toEqual({
      label: "Remove from 1devstudio",
      confirm: "moonlet is in no other section, so it will be removed from moonlet. The folder on disk is not touched.",
    });
  });
});

describe("workspaceSections", () => {
  const w = (id: string, section_ids: string[]): Workspace => ({ id, name: id, color: "clay", section_ids, created_at: 0 });

  it("lists a workspace's sections in its order, skipping unknown ids", () => {
    const all = [sec({}, { id: "b", name: "Side projects" }), sec({}, { id: "a", name: "1devstudio" })];
    expect(workspaceSections(w("personal", ["a", "gone", "b"]), all).map((x) => x.name)).toEqual(["1devstudio", "Side projects"]);
  });

  it("tells whether a workspace holds a project in any of its sections", () => {
    const all = [sec({}, { id: "a", project_ids: ["p1"] }), sec({}, { id: "b", project_ids: ["p2"] })];
    expect(holdsProject(w("personal", ["a", "b"]), all, "p2")).toBe(true);
    expect(holdsProject(w("acme", ["a"]), all, "p2")).toBe(false);
  });
});

describe("hostSections", () => {
  const w = (id: string, name: string, section_ids: string[]): Workspace => ({ id, name, color: "clay", section_ids, created_at: 0 });
  const all = [sec({}, { id: "a", name: "1devstudio" }), sec({}, { id: "b", name: "Side projects" }), sec({}, { id: "c", name: "AI Operations" })];

  it("lists every section of a host in workspace order, labelled by section alone with one workspace", () => {
    expect(hostSections([w("p", "Personal", ["b", "a"])], all).map((x) => [x.ws.id, x.sec.id, x.label])).toEqual([
      ["p", "b", "Side projects"],
      ["p", "a", "1devstudio"],
    ]);
  });

  it("names the workspace too when there are several", () => {
    expect(hostSections([w("p", "Personal", ["a"]), w("c", "Acme", ["c"])], all).map((x) => x.label)).toEqual(["Personal › 1devstudio", "Acme › AI Operations"]);
  });
});

describe("sessionBadge", () => {
  const git = { additions: 212, deletions: 30 };
  const base = { creating: false, state: "working" as const, merged: false, git, agents: 0 };

  it("shows the diff of a session at rest", () => {
    expect(sessionBadge(base)).toEqual({ text: "+212 -30", tone: "diff" });
  });

  it("shows running subagents (X42) over the diff and a merged PR", () => {
    expect(sessionBadge({ ...base, agents: 5, merged: true })).toEqual({ text: "5 agents", tone: "agents" });
    expect(sessionBadge({ ...base, agents: 1 })).toEqual({ text: "1 agent", tone: "agents" });
  });

  it("lets needs input and creating win over agents", () => {
    expect(sessionBadge({ ...base, agents: 5, state: "blocked" })).toEqual({ text: "needs input", tone: "blocked", icon: true });
    expect(sessionBadge({ ...base, agents: 5, creating: true })).toEqual({ text: "creating", tone: "muted" });
  });

  it("hides the diff of a merged PR, whose merge icon stands beside any badge", () => {
    expect(sessionBadge({ ...base, merged: true })).toBeNull();
    expect(sessionBadge({ ...base, merged: true, creating: true })).toEqual({ text: "creating", tone: "muted" });
  });

  it("shows nothing without changes", () => {
    expect(sessionBadge({ ...base, git: { additions: 0, deletions: 0 } })).toBeNull();
  });
});

describe("sessionGlyph", () => {
  it("shows the branch for a session at rest without a merged PR", () => {
    expect(sessionGlyph(null, undefined)).toBe("branch");
    expect(sessionGlyph("idle", "open")).toBe("branch");
  });

  it("shows the agent's state over the branch", () => {
    expect(sessionGlyph("done", "open")).toBe("done");
    expect(sessionGlyph("working", undefined)).toBe("working");
  });

  it("gives a merged PR's session its state dot, idle when no agent runs", () => {
    expect(sessionGlyph("done", "merged")).toBe("done");
    expect(sessionGlyph("idle", "merged")).toBe("idle");
    expect(sessionGlyph(null, "merged")).toBe("idle");
  });
});

describe("groupHeading", () => {
  it("gives project, status and task groups a heading, and the ungrouped list none", () => {
    const g = (kind: "project" | "status" | "task" | "all") => ({ key: kind, kind, label: "MOON-142 Remote hosts", sessions: [] });
    expect(["project", "status", "task", "all"].map((k) => groupHeading(g(k as "project")))).toEqual(["project", "label", "label", null]);
  });
});

describe("sessionMenu (X46 linking from the right-click menu)", () => {
  it("offers Link to task… only for a session without a task, in a workspace with a task source", () => {
    expect(sessionMenu({ linked: false, sources: true })).toContain("link-task");
    expect(sessionMenu({ linked: true, sources: true })).not.toContain("link-task");
    expect(sessionMenu({ linked: false, sources: false })).not.toContain("link-task");
  });

  it("offers only Open for a session another member runs, and Archive while that member is reachable (X88)", () => {
    expect(sessionMenu({ linked: false, sources: true, sync: true, copy: { reachable: true } })).toEqual(["open", "archive"]);
    expect(sessionMenu({ linked: false, sources: true, sync: true, copy: { reachable: false } })).toEqual(["open"]);
  });

  it("offers Keep in sync with this Mac where the session can be kept in sync (X60)", () => {
    expect(sessionMenu({ linked: false, sources: true, sync: true }).slice(-3)).toEqual(["link-task", "keep-sync", "archive"]);
    expect(sessionMenu({ linked: true, sources: false, sync: true }).slice(-2)).toEqual(["keep-sync", "archive"]);
    expect(sessionMenu({ linked: true, sources: false, sync: false })).not.toContain("keep-sync");
  });
});

describe("sessionMenu (X112 actions in a session's menu)", () => {
  const plain = { linked: true, sources: false, pr: false, unread: false, agent: true };
  it("lists a session's actions in groups", () => {
    expect(sessionMenu({ linked: false, sources: true, sync: true, pr: true, unread: false, agent: true })).toEqual([
      "open", "open-pr", "open-in", "-",
      "pin-top", "mark-unread", "rename", "fork", "-",
      "labels", "-",
      "move-workspace", "move-under", "-",
      "link-task", "keep-sync",
      "archive",
    ]);
  });

  it("offers Open PR only with a PR", () => {
    expect(sessionMenu(plain).slice(0, 3)).toEqual(["open", "open-in", "-"]);
    expect(sessionMenu({ ...plain, pr: true }).slice(0, 3)).toEqual(["open", "open-pr", "open-in"]);
  });

  it("offers Mark as unread on a read session with an agent and Mark as read on an unread one", () => {
    const marks = (o: Partial<typeof plain>) => sessionMenu({ ...plain, ...o }).filter((x) => x === "mark-read" || x === "mark-unread");
    expect(marks({ unread: false, agent: true })).toEqual(["mark-unread"]);
    expect(marks({ unread: true, agent: true })).toEqual(["mark-read"]);
    expect(marks({ unread: false, agent: false })).toEqual([]);
  });
});

describe("session menu: Pin to top and Move under (X112)", () => {
  const plain = { linked: true, sources: false, pr: false, unread: false, agent: true };
  it("offers Pin to top, or Unpin from top on a pinned session, and Move under", () => {
    expect(sessionMenu(plain)).toEqual(["open", "open-in", "-", "pin-top", "mark-unread", "rename", "fork", "-", "labels", "-", "move-workspace", "move-under", "archive"]);
    expect(sessionMenu({ ...plain, pinnedTop: true })).toContain("unpin-top");
    expect(sessionMenu({ ...plain, pinnedTop: true })).not.toContain("pin-top");
  });
});

describe("moveUnderTargets (X112)", () => {
  const list = [
    s("s1", "a"),
    s("s2", "a", { parent: "s1" }),
    s("s3", "a"),
    s("s4", "a", { archived: true }),
    s("s5", "b"),
    s("s6", "a", { workspace_id: "acme" }),
    s("s7", "a"),
  ];
  const ids = (t: ReturnType<typeof moveUnderTargets>) => t.targets.map((x) => [x.id, x.current]);

  it("lists the other top-level sessions of its project and workspace, newest first", () => {
    const t = moveUnderTargets(list[2], list);
    expect(ids(t)).toEqual([["s7", false], ["s1", false]]);
    expect([t.top, t.disabled]).toEqual([false, null]);
  });

  it("ticks the parent of a nested session and offers Move to top level", () => {
    const t = moveUnderTargets(list[1], list);
    expect(ids(t)).toEqual([["s7", false], ["s3", false], ["s1", true]]);
    expect(t.top).toBe(true);
  });

  it("is disabled for a session with sessions under it", () => {
    expect(moveUnderTargets(list[0], list).disabled).toBe("Sessions are under it");
  });

  it("leaves out another member's session, listed here through its copy (X88)", () => {
    const theirs = s("s8", "a", { owner: { worker: "mini", name: "studio-mini", reachable: true } });
    expect(ids(moveUnderTargets(list[2], [...list, theirs]))).toEqual([["s7", false], ["s1", false]]);
  });

  it("is disabled when no other session of its project is there to go under", () => {
    expect(moveUnderTargets(list[4], list).disabled).toBe("No other session of this project here");
  });
});

describe("openShortcut (X112)", () => {
  it("Open shows the ⌘ key that opens the row, for the first nine", () => {
    expect(openShortcut(0)).toBe("⌘1");
    expect(openShortcut(8)).toBe("⌘9");
    expect(openShortcut(9)).toBeUndefined();
    expect(openShortcut(-1)).toBeUndefined();
  });
});

describe("clampSidebarWidth", () => {
  it("keeps the sidebar wide enough for the workspace switcher beside the mode switch, and at most 420px", () => {
    expect(clampSidebarWidth(200)).toBe(260);
    expect(clampSidebarWidth(259)).toBe(260);
    expect(clampSidebarWidth(300)).toBe(300);
    expect(clampSidebarWidth(500)).toBe(420);
  });
});

describe("lastActive", () => {
  const s = { id: "s1", created_at: 100 } as Session;

  it("is the latest output among the session's own terminals, or when the session was made", () => {
    expect(lastActive([{ last_output_at: 300 }, { last_output_at: 700 }, { last_output_at: 50 }], s)).toBe(700);
    expect(lastActive([{ last_output_at: 50 }], s)).toBe(100);
    expect(lastActive([], s)).toBe(100);
  });
});

describe("sessionRowSelected", () => {
  const picked = { showHistory: false, selected: { host: "local", session: "s1" } };
  it("marks the picked session while it is what the main area shows", () => {
    expect(sessionRowSelected(picked, false, "local", "s1")).toBe(true);
    expect(sessionRowSelected(picked, false, "local", "s2")).toBe(false);
    expect(sessionRowSelected(picked, false, "studio", "s1")).toBe(false);
  });
  it("marks no session while a teammate's page or the team overview is open", () => {
    expect(sessionRowSelected(picked, true, "local", "s1")).toBe(false);
  });
  it("marks no session while History is open", () => {
    expect(sessionRowSelected({ ...picked, showHistory: true }, false, "local", "s1")).toBe(false);
  });
});
