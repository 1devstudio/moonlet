import { describe, expect, it } from "vitest";
import type { ChannelRow, Post, Teammate } from "@desktop/lib/protocol";
import type { Task } from "@desktop/lib/tasks";
import { channelHome, fileKind, linkable, memberRows, picked, postHead, shownChannels, summaryRow, taskAsk, toolAsks, chatAsks } from "./channelView";

const DAY = 24 * 60 * 60 * 1000;
const NOW = 100 * DAY;
const row = (id: string, slug: string, over: Partial<ChannelRow> = {}): ChannelRow => ({ id, workspace: "w1", name: slug, slug, projects: ["p1"], goal: "", teammates: [], created_by: { kind: "user" }, created_at: 1, state: "active", last_seq: 0, run_from: 0, needs_you: false, unread: 0, ...over });
const projects = [{ id: "p1", name: "jaunt" }, { id: "p2", name: "reblnc" }];
const host = (channels: ChannelRow[] | undefined, over = {}) => ({ status: "connected", account: "acct", projects, channels, workspaces: [{ id: "w1", name: "Personal" }, { id: "w2", name: "Studio" }], ...over });
const shown = { host: "mac", id: "w1", account: "acct" };

describe("the Channels section (X147)", () => {
  it("row and label", () => {
    const list = shownChannels({ mac: host([row("c1", "board-search", { state_word: "active", unread: 3 }), row("c2", "wiki-sync", { projects: ["p1", "p2"], state_word: "waiting_on_you", needs_you: true, unread: 1 }), row("c3", "import-csv")]) }, shown, NOW);
    expect(list?.rows).toEqual([
      { host: "mac", id: "c1", slug: "board-search", projects: "jaunt", state: "Active", needsYou: false, unread: 3, dimmed: false, workspace: null, label: "board-search, jaunt, Active, 3 unread" },
      { host: "mac", id: "c2", slug: "wiki-sync", projects: "jaunt, reblnc", state: "", needsYou: true, unread: 1, dimmed: false, workspace: null, label: "wiki-sync, jaunt, reblnc, Waiting on you, 1 unread" },
      { host: "mac", id: "c3", slug: "import-csv", projects: "jaunt", state: "", needsYou: false, unread: 0, dimmed: false, workspace: null, label: "import-csv, jaunt" },
    ]);
  });

  it("an archived channel is dimmed for 7 days, then moves under Archived", () => {
    const list = shownChannels({ mac: host([row("c1", "onboarding-copy", { state: "archived", at: NOW - 2 * DAY, state_word: "done" }), row("c2", "old-one", { state: "archived", at: NOW - 8 * DAY, state_word: "done" })]) }, shown, NOW);
    expect(list?.rows.map((r) => [r.slug, r.state, r.dimmed])).toEqual([["onboarding-copy", "Done", true]]);
    expect(list?.archived.map((r) => r.slug)).toEqual(["old-one"]);
  });

  it("channels show as Team does", () => {
    const hosts = {
      mac: host([row("c1", "board-search"), row("c2", "studio-site", { workspace: "w2" })]),
      studio: host([row("c3", "render-farm")]),
      other: host([row("c4", "not-mine")], { account: "else" }),
      away: host([row("c5", "asleep")], { status: "offline" }),
    };
    expect(shownChannels(hosts, shown, NOW)?.rows.map((r) => [r.host, r.slug, r.workspace])).toEqual([["mac", "board-search", null], ["studio", "render-farm", null]]);
    // Under All workspaces each says whose it is.
    expect(shownChannels(hosts, null, NOW)?.rows.map((r) => [r.slug, r.workspace])).toEqual([["board-search", "Personal"], ["studio-site", "Studio"], ["render-farm", "Personal"], ["not-mine", "Personal"]]);
  });

  it("an old daemon hides the section", () => {
    expect(shownChannels({ mac: host(undefined) }, shown, NOW)).toBeNull();
    expect(shownChannels({ mac: host([]) }, shown, NOW)).toEqual({ rows: [], archived: [] });
  });
});

describe("a post in the feed (X147)", () => {
  const nameOf = (id: string) => ({ bob: "Bob", noa: "Noa" })[id] ?? id;
  const post = (over: Partial<Post>): Post => ({ id: "p1", channel: "c1", seq: 1, author: { kind: "teammate", id: "bob" }, kind: "message", text: "Search API is up.", at: 1, ...over });

  it("voiceover labels", () => {
    expect(postHead(post({ kind: "handoff", to: ["noa"] }), nameOf)).toEqual({ type: "Handoff", who: "Bob", to: "to Noa", label: "Handoff by Bob: Search API is up." });
    expect(postHead(post({ kind: "ask", text: "Include archived tasks?" }), nameOf)).toEqual({ type: "Ask", who: "Bob", to: "to you", label: "Ask by Bob: Include archived tasks?" });
    expect(postHead(post({ author: { kind: "user" }, text: "Go." }), nameOf)).toEqual({ type: "", who: "You", to: "", label: "Message by you: Go." });
  });
});

describe("the summary row (X147)", () => {
  const p = (over: Partial<Post>): Post => ({ id: "p", channel: "c1", seq: 1, author: { kind: "user" }, kind: "decision", text: "x", at: 1, ...over });
  const asked = (over: Partial<Post>) => p({ kind: "ask", author: { kind: "teammate", id: "bob" }, ...over });
  const task = (state: "completed" | "ready") => ({ id: state, key: "SAN-1", title: "", state });

  it("summary row text", () => {
    expect(summaryRow({ goal: "g", decisions: [p({}), p({}), p({})], open: [asked({}), asked({ kind: "blocker" }), asked({ to: ["noa"] }), asked({ author: { kind: "user" } })], tasks: [task("completed"), task("completed"), task("ready")] }, false)).toBe("Goal · 3 decisions · 2 for you · 2/3 tasks");
    expect(summaryRow({ goal: "", decisions: [], open: [] }, false)).toBe("Goal · no decisions · no tasks yet");
    expect(summaryRow({ goal: "", decisions: [p({})], open: [], tasks: [] }, false)).toBe("Goal · 1 decision · no tasks yet");
    // A closed channel waits for nobody.
    expect(summaryRow({ goal: "", decisions: [p({})], open: [asked({})], tasks: [] }, true)).toBe("Goal · 1 decision · no tasks yet");
  });
});

describe("what a channel's feed offers to approve (X147)", () => {
  it("a teammate's chat's command, but not its question, which takes an answer", () => {
    const asks = (tool: string) => ({ session: "", session_name: "#wiki-sync", teammate: "bob", terminal: 7, ask: { id: tool, tool } });
    const row = { permissions: [asks("Bash"), asks("AskUserQuestion"), asks("ExitPlanMode")] } as unknown as ChannelRow;
    expect(toolAsks(row).map((p) => p.ask.id)).toEqual(["Bash"]);
    expect(toolAsks({})).toEqual([]);
    expect(chatAsks(row, () => "Bob")).toEqual([
      { id: "AskUserQuestion", terminal: 7, text: "Bob has a question for you" },
      { id: "ExitPlanMode", terminal: 7, text: "Bob has a plan for you to approve" },
    ]);
  });
});

describe("a task's approval (X147)", () => {
  const permission = (session: string, input: unknown, summary: string) => ({ session, session_name: "Search API", terminal: 7, ask: { id: "a", tool: "Bash", summary, input, can_always: true, asked_at: 1 } });
  const row = { permissions: [permission("s1", { command: "pnpm db:migrate --env staging" }, "pnpm db:mig…"), permission("s2", { file_path: "a.ts" }, "a.ts")] } as unknown as ChannelRow;

  it("task shows what its own session waits for, with the whole command", () => {
    expect(taskAsk(row, "s1")).toMatchObject({ terminal: 7, command: "pnpm db:migrate --env staging" });
    expect(taskAsk(row, "s2")).toMatchObject({ command: "a.ts" });
    expect(taskAsk(row, "s3")).toBeNull();
    expect(taskAsk(row, null)).toBeNull();
  });
});

describe("the New channel sheet (X147)", () => {
  it("create needs one workspace shown, on a connected host that has channels", () => {
    expect(channelHome({ mac: host([]) }, shown)).toEqual({ host: "mac", workspace: "w1" });
    expect(channelHome({ mac: host([]) }, null)).toBeNull();
    expect(channelHome({ mac: host(undefined) }, shown)).toBeNull();
    // Another host of the account keeps the channels while this one is away.
    expect(channelHome({ mac: host([], { status: "offline" }), studio: host([]) }, shown)).toEqual({ host: "studio", workspace: "w1" });
    expect(channelHome({ mac: host([], { status: "offline" }), other: host([], { account: "else" }) }, shown)).toBeNull();
  });

  it("the board tasks still open can be linked, each once", () => {
    const task = (key: string, column: string) => ({ connection: "linear:acme", key, title: `Title ${key}`, column }) as Task;
    expect(linkable([task("SAN-3", "todo"), task("SAN-4", "done"), task("SAN-3", "todo"), task("SAN-5", "in_progress")])).toEqual([
      { key: "SAN-3", label: "SAN-3 Title SAN-3" },
      { key: "SAN-5", label: "SAN-5 Title SAN-5" },
    ]);
  });
});

describe("the channel's sheets (X147)", () => {
  const mate = (id: string, name: string, over: Partial<Teammate>) => ({ id, name, role: "Engineer", workspace: "w1", all_projects: false, project_ids: ["p1"], ...over }) as Teammate;

  it("who can be invited", () => {
    const team = [mate("bob", "Bob", {}), mate("noa", "Noa", { role: "QA" }), mate("rae", "Rae", { project_ids: ["p9"] }), mate("zed", "Zed", { workspace: "w2" })];
    const c = row("c1", "board-search", { projects: ["p1", "p2"], teammates: ["bob"] });
    expect(memberRows(c, team, projects, (id) => (id === "bob" ? "Working" : "Resting"))).toEqual([
      { id: "bob", name: "Bob", line: "Engineer · working", on: true },
      { id: "noa", name: "Noa", line: "QA · resting", on: false },
      { id: "rae", name: "Rae", line: "Can't work in jaunt or reblnc", on: false },
    ]);
  });

  it("files picked for a post, and what each opens as", () => {
    const f = (name: string, size: number) => ({ name, size }) as File;
    const chips = picked([], [f("shot.png", 2_202_009), f("film.mov", 26_214_401)]);
    expect(chips.map((x) => [x.file.name, x.note, x.ok])).toEqual([["shot.png", "2.1 MB", true], ["film.mov", "Over 25 MB", false]]);
    // One refused takes no place among the ten.
    const ten = picked(chips, Array.from({ length: 10 }, (_, i) => f(`${i}.txt`, 10)));
    expect(ten.filter((x) => x.ok)).toHaveLength(10);
    expect(ten.at(-1)?.note).toBe("10 files a post");
    expect(["a.PNG", "b.heic", "notes.md", "server.log", "c.pdf", "setup.sh", "noext"].map(fileKind)).toEqual(["image", "image", "text", "text", "other", "text", "other"]);
  });
});
