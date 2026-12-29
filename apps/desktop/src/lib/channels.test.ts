import { describe, expect, it } from "vitest";
import { archivedLine, createdCards, channelBars, channelRowView, closeView, channelSessionMark, channelSessions, createParams, channelSlug, inviteMenu, named, replyPicks, runningLine, sidebarChannels } from "./channels";
import type { AgentState, ChannelRow, Project, Session, Teammate } from "./protocol";

const p = (id: string, name: string): Project => ({ id, name, path: `/${name}`, base_branch: "main" });
const row = (id: string, slug: string, extra: Partial<ChannelRow> = {}): ChannelRow => ({
  id,
  workspace: "personal",
  name: slug,
  slug,
  projects: ["a"],
  goal: "",
  teammates: [],
  created_by: { kind: "user" },
  created_at: 1,
  state: "active",
  last_seq: 0,
  run_from: 0,
  needs_you: false,
  unread: 0,
  ...extra,
});

describe("channels in the sidebar (X146)", () => {
  const projects = [p("a", "jaunt"), p("b", "reblnc")];

  it("row text and state", () => {
    const wiki = row("c2", "wiki-sync", { projects: ["a", "b"], needs_you: true, unread: 3 });
    expect(channelRowView(wiki, projects, "c2", 10)).toEqual({ label: "#wiki-sync", projects: "jaunt · reblnc", needsYou: true, unread: 3, selected: true, dimmed: false, glyph: "idle" });
    // A project this Mac does not know shows as nothing rather than an id.
    expect(channelRowView(row("c1", "board-search", { projects: ["a", "zz"] }), projects, "c2", 10)).toEqual({ label: "#board-search", projects: "jaunt", needsYou: false, unread: 0, selected: false, dimmed: false, glyph: "idle" });
    const glyph = (state_word: ChannelRow["state_word"]) => channelRowView(row("c1", "board-search", { state_word }), projects, null, 10).glyph;
    expect([glyph("active"), glyph("waiting_on_you"), glyph("done"), glyph(null)]).toEqual(["working", "blocked", "done", "idle"]);
  });

  it("archived rows move after 7 days", () => {
    const day = 86_400_000;
    const now = 30 * day;
    const rows = [
      row("c1", "board-search"),
      row("c2", "old-launch", { state: "archived", at: now - 8 * day }),
      row("c3", "wiki-sync", { state: "archived", at: now - 6 * day }),
      row("c4", "onboarding-copy"),
    ];
    const { inPlace, archived } = sidebarChannels(rows, now);
    // Six days after it closed, a channel keeps its place, dimmed.
    expect(inPlace.map((r) => r.slug)).toEqual(["board-search", "wiki-sync", "onboarding-copy"]);
    expect(channelRowView(inPlace[1], projects, null, now).dimmed).toBe(true);
    // Eight days after, it is under "Archived (1)".
    expect(archived.map((r) => r.slug)).toEqual(["old-launch"]);
  });

  it("a channel's session row is marked", () => {
    const rows = [row("c1", "board-search"), row("c2", "wiki-sync")];
    expect(channelSessionMark({ channel: "c2" }, rows)).toBe("in #wiki-sync");
    expect(channelSessionMark({ channel: null }, rows)).toBeNull();
    expect(channelSessionMark({}, rows)).toBeNull();
    // A channel this Mac has not listed yet marks nothing.
    expect(channelSessionMark({ channel: "c9" }, rows)).toBeNull();
  });

  it("New channel: whom it may invite, and what it sends", () => {
    const mate = (id: string, name: string, all: boolean, ids: string[] = [], workspace = "personal") => ({ id, name, workspace, all_projects: all, project_ids: ids }) as unknown as Teammate;
    const team = [mate("bob", "Bob", true), mate("noa", "Noa", false, ["b"]), mate("ida", "Ida", false, ["a"]), mate("zed", "Zed", true, [], "other")];
    const form = { name: "  Board search ", projects: ["a"], task: " SAN-3 ", goal: " Filter board search. ", teammates: ["bob", "noa", "zed", "gone"] };
    // Any teammate of the workspace goes along, whatever it may work in; another workspace's, or one let go since, does not.
    expect(createParams("personal", form, team)).toEqual({ ok: true, params: { workspace: "personal", name: "Board search", projects: ["a"], goal: "Filter board search.", teammates: ["bob", "noa"], task: "SAN-3" } });
    expect(createParams("personal", { ...form, task: "  " }, team)).toEqual({ ok: true, params: { workspace: "personal", name: "Board search", projects: ["a"], goal: "Filter board search.", teammates: ["bob", "noa"], task: null } });
    expect(createParams("personal", { ...form, name: " ?! " }, team)).toEqual({ ok: false, why: "A channel's name needs a letter or a digit" });
    expect(createParams("personal", { ...form, projects: [] }, team)).toEqual({ ok: true, params: { workspace: "personal", name: "Board search", projects: [], goal: "Filter board search.", teammates: ["bob", "noa"], task: "SAN-3" } });
  });

  it("New channel: its menus find a project or a teammate by a part of its name", () => {
    const team = [{ name: "Bob" }, { name: "Noa" }, { name: "Marvin" }];
    expect(named(team, " NO ")).toEqual([{ name: "Noa" }]);
    expect(named(team, "")).toEqual([{ name: "Bob" }, { name: "Noa" }, { name: "Marvin" }]);
    expect(named(team, "zed")).toEqual([]);
  });

  it("the Sessions tab: the channel's sessions by project", () => {
    const ses = (id: string, project: string, extra: Partial<Session>) =>
      ({ id, project_id: project, name: id, branch: `moonlet/${id}`, base: "main", path: `/w/${id}`, agent: "claude", archived: false, created_at: 1, terminals: [], layout: null, channel: "c1", ...extra }) as Session;
    const sessions = [
      ses("Search API", "a", { teammate: "bob", model: "opus", task: { connection: "gh", key: "SAN-14", url: "" } }),
      ses("Empty state", "b", { teammate: "noa", model: "sonnet" }),
      ses("Search UI", "a", { teammate: "bob" }),
      ses("Old spike", "a", { teammate: "bob", archived: true }),
      ses("Elsewhere", "a", { channel: "c2" }),
      ses("Mine", "a", {}),
    ];
    const state = (id: string): AgentState | null => (id === "Empty state" ? "blocked" : "working");
    const names: Record<string, string> = { bob: "Bob", noa: "Noa" };
    const { summary, groups } = channelSessions(sessions, "c1", projects, (id) => names[id] ?? id, state);
    expect(summary).toBe("4 sessions in 2 projects · 2 teammates");
    expect(groups).toEqual([
      {
        project: "jaunt",
        rows: [
          { id: "Search API", name: "Search API", who: "Bob", agent: "claude · opus", task: "SAN-14", needsYou: false },
          { id: "Search UI", name: "Search UI", who: "Bob", agent: "claude", task: null, needsYou: false },
          { id: "Mine", name: "Mine", who: "You", agent: "claude", task: null, needsYou: false },
        ],
      },
      { project: "reblnc", rows: [{ id: "Empty state", name: "Empty state", who: "Noa", agent: "claude · sonnet", task: null, needsYou: true }] },
    ]);
    expect(channelSessions([], "c1", projects, (id) => id, state).summary).toBe("No sessions yet");
    expect(channelSessions([sessions[1]], "c1", projects, (id) => names[id] ?? id, state).summary).toBe("1 session in 1 project · 1 teammate");
  });
});

describe("the sessions running for a channel (X146)", () => {
  it("counts them and names who runs each; none shows nothing", () => {
    const s = (id: string, name: string, teammate?: string) => ({ id, name, teammate }) as unknown as Session;
    const nameOf = (id: string) => ({ bob: "Bob", noa: "Noa" })[id] ?? id;
    expect(runningLine([s("s1", "Render tables", "bob"), s("s2", "Smoke test", "noa"), s("s3", "By hand")], nameOf)).toEqual({
      text: "3 sessions running for this channel",
      rows: [
        { id: "s1", name: "Render tables", who: "Bob" },
        { id: "s2", name: "Smoke test", who: "Noa" },
        { id: "s3", name: "By hand", who: "You" },
      ],
    });
    expect(runningLine([s("s1", "Render tables", "bob")], nameOf)?.text).toBe("1 session running for this channel");
    expect(runningLine([], nameOf)).toBeNull();
  });
});

describe("Invite (X146)", () => {
  it("the channel's teammates checked, the ones that can't work there saying so", () => {
    const mate = (id: string, name: string, all: boolean, ids: string[] = [], workspace = "personal") => ({ id, name, workspace, all_projects: all, project_ids: ids }) as unknown as Teammate;
    const team = [mate("bob", "Bob", true), mate("noa", "Noa", false, ["b"]), mate("ida", "Ida", false, ["c"]), mate("zed", "Zed", true, [], "other")];
    const projects = [p("a", "jaunt"), p("b", "reblnc")];
    expect(inviteMenu(team, "personal", ["a"], projects, ["bob"])).toEqual([
      { id: "bob", name: "Bob", checked: true, why: null },
      { id: "noa", name: "Noa", checked: false, why: "Can't work in jaunt" },
      { id: "ida", name: "Ida", checked: false, why: "Can't work in jaunt" },
    ]);
    // Two projects: may work in either.
    expect(inviteMenu(team, "personal", ["a", "b"], projects, ["bob", "noa"]).map((t) => [t.name, t.checked, t.why])).toEqual([
      ["Bob", true, null],
      ["Noa", true, null],
      ["Ida", false, "Can't work in jaunt or reblnc"],
    ]);
    // No project yet: everyone in the workspace can be found and checked.
    expect(inviteMenu(team, "personal", [], projects, ["noa"])).toEqual([
      { id: "bob", name: "Bob", checked: false, why: null },
      { id: "noa", name: "Noa", checked: true, why: null },
      { id: "ida", name: "Ida", checked: false, why: null },
    ]);
  });
});

describe("Close channel (X146)", () => {
  const projects = [p("a", "jaunt"), p("b", "reblnc")];
  const mate = (id: string, name: string, paused = false, at_limit = false) => ({ id, name, workspace: "personal", paused, at_limit }) as unknown as Teammate;

  it("where the summary goes and who may rewrite it", () => {
    const c = row("c1", "board-search", { projects: ["a", "b"], teammates: ["bob", "noa", "ida"] });
    const team = [mate("bob", "Bob"), mate("noa", "Noa", true), mate("ida", "Ida", false, true), mate("zed", "Zed")];
    expect(closeView(c, projects, team)).toEqual({
      paths: ["projects/jaunt/board-search.md", "projects/reblnc/board-search.md"],
      unkept: null,
      taken: "If another page has that name already, it stays, and the summary gets a number, as in board-search-2.md.",
      rewriters: [{ id: "bob", name: "Bob" }],
    });
    // Closed before: it goes over its own page. A numbered one is not sure: the plain name may be free by now.
    const own = (...summary_pages: string[]) => closeView({ ...c, projects: ["a"], summary_pages }, projects, team);
    expect(own("projects/jaunt/board-search.md")).toMatchObject({ paths: ["projects/jaunt/board-search.md"], taken: null });
    expect(own("projects/jaunt/board-search-2.md")).toMatchObject({ paths: ["projects/jaunt/board-search.md"], taken: "If another page has that name already, it stays, and the summary gets a number, as in board-search-2.md." });
  });

  it("without a project the summary goes to the team's pages", () => {
    const c = row("c1", "hiring-plan", { projects: [] });
    expect(closeView(c, projects, [])).toMatchObject({ paths: ["team/hiring-plan.md"], unkept: null });
    // A page cannot be named so there either.
    expect(closeView({ ...c, slug: "claude" }, projects, []).paths).toEqual([]);
  });

  it("says which projects' wikis cannot take the summary", () => {
    const odd = [p("a", "jaunt"), p("b", "My_App"), p("c", "Site 2")];
    const at = (projects: string[], slug = "board-search") => closeView(row("c1", slug, { projects }), odd, []);
    expect(at(["a", "b"])).toEqual({ paths: ["projects/jaunt/board-search.md"], unkept: "My_App gets no page: a wiki folder's name has only small letters, digits and hyphens.", taken: "If another page has that name already, it stays, and the summary gets a number, as in board-search-2.md.", rewriters: [] });
    expect(at(["b", "c"])).toEqual({ taken: null, paths: [], unkept: "No wiki keeps this summary: copy it before you archive. A wiki folder's name has only small letters, digits and hyphens, unlike My_App and Site 2.", rewriters: [] });
    // Names agents read their rules from.
    expect(at(["a"], "agents")).toEqual({ taken: null, paths: [], unkept: "No wiki keeps this summary: copy it before you archive. A page cannot be named agents.", rewriters: [] });
  });

  it("an archived channel's bar", () => {
    const at = new Date(2026, 11, 21, 15, 0).getTime();
    const c = row("c1", "board-search", { projects: ["a"], state: "archived", at, summary_pages: ["projects/jaunt/search.md"] } as Partial<ChannelRow>);
    expect(archivedLine(c, (t) => new Date(t).toLocaleDateString("en-GB", { day: "numeric", month: "long" }))).toBe("Archived 21 December · Summary in projects/jaunt/search.md");
    expect(archivedLine({ ...c, summary_pages: undefined }, () => "21 December")).toBe("Archived 21 December");
    expect(archivedLine(row("c2", "x"), () => "")).toBeNull();
  });
});

describe("a channel's bars (X146)", () => {
  const mate = (id: string, name: string, extra: Partial<Teammate> = {}) => ({ id, name, workspace: "personal", paused: false, ...extra }) as unknown as Teammate;
  const team = [mate("bob", "Bob", { at_limit: true, spent_today: 20, limit_today: 20 }), mate("noa", "Noa"), mate("zed", "Zed", { at_limit: true, spent_today: 5, limit_today: 5 })];

  it("a runaway pause asks; a Stop says how to start again", () => {
    const c = row("c1", "board-search", { teammates: ["noa"], paused: "runaway" });
    expect(channelBars(c, team)).toEqual([{ kind: "runaway", text: "Teammates traded replies without you. Paused." }]);
    expect(channelBars({ ...c, paused: "stopped" }, team)).toEqual([{ kind: "stopped", text: "Stopped. Post to start it again." }]);
    expect(channelBars({ ...c, paused: null }, team)).toEqual([]);
  });

  it("a teammate of the channel at its daily limit, with the raise", () => {
    const c = row("c1", "board-search", { teammates: ["bob", "noa"] });
    expect(channelBars(c, team)).toEqual([{ kind: "limit", teammate: "bob", text: "Bob is at its daily limit · $20 of $20 spent today", raise: "Raise to $50 for today", raiseTo: 50 }]);
    // An archived channel wakes nobody: no bars.
    expect(channelBars({ ...c, state: "archived", paused: "runaway" }, team)).toEqual([]);
  });
});

describe("how many replies pause a channel (X146)", () => {
  const picks = (pause_after?: number) => replyPicks(row("c1", "board-search", { pause_after }))?.map((p) => [p.value, p.label, p.on]);

  it("offers the usual limits and none, with the channel's own picked", () => {
    expect(picks(12)).toEqual([[6, "6", false], [12, "12", true], [30, "30", false], [0, "No limit", false]]);
    expect(picks(0)).toEqual([[6, "6", false], [12, "12", false], [30, "30", false], [0, "No limit", true]]);
    expect(picks(20)).toEqual([[6, "6", false], [12, "12", false], [20, "20", true], [30, "30", false], [0, "No limit", false]]);
  });

  it("offers nothing on a host whose moonlet cannot set it, or once archived", () => {
    expect(picks(undefined)).toBeUndefined();
    expect(replyPicks(row("c1", "board-search", { pause_after: 12, state: "archived" }))).toBeNull();
  });
});

describe("a channel a teammate made (X146)", () => {
  it("shows in its chat for a day, with projects, teammates and goal", () => {
    const team = [{ id: "bob", name: "Bob" }, { id: "noa", name: "Noa" }] as unknown as Teammate[];
    const by = { created_by: { kind: "teammate" as const, id: "bob" }, created_at: 1_000 };
    const rows = [
      row("c1", "wiki-sync", { ...by, teammates: ["bob", "noa"], goal: "Keep the wiki in sync." }),
      row("c2", "mine"),
      row("c3", "noas", { ...by, created_by: { kind: "teammate", id: "noa" } }),
      row("c4", "closed", { ...by, state: "archived" }),
    ];
    const card = { id: "c1", title: "Bob created #wiki-sync for you", projects: "jaunt", teammates: "Bob, Noa", goal: "Keep the wiki in sync." };
    expect(createdCards(rows, "bob", team, [p("a", "jaunt")], 86_400_999)).toEqual([card]);
    expect(createdCards(rows, "bob", team, [p("a", "jaunt")], 86_401_000)).toEqual([]);
  });
});

describe("the slug preview (X146)", () => {
  // The daemon's own examples (channels.rs, a_slug_is_made_from_any_name).
  it("is what the daemon makes of the name", () => {
    expect(["board search", "  Wiki: sync!  ", "v2 -- import CSV", "Zażółć gęślą", "!!!", "a".repeat(50), `${"a".repeat(39)} b`].map(channelSlug)).toEqual(["board-search", "wiki-sync", "v2-import-csv", "za-g-l", "", "a".repeat(40), "a".repeat(39)]);
  });
});
