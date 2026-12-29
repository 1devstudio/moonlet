import { describe, expect, it } from "vitest";
import type { ChannelDigest, ChannelRow, Post, Teammate } from "@desktop/lib/protocol";
import { buildInbox, cardChat, digestCards, summaryLine } from "./inbox";
import { MIN, NOW, ask, chat, data, project, read, session, terminal, workspace } from "./fixtures";

const PLAN = `# Idempotent refund webhooks\n\nStore event ids, retry with backoff, add a replay script. Then backfill.`;

/** The design's Inbox: a Bash ask on This Mac, a plan on devbox, a terminal read. */
const world = () => ({
  hosts: {
    mac: { id: "mac", label: "This Mac", status: "connected" as const, via: null },
    "mac/devbox": { id: "mac/devbox", label: "devbox", status: "connected" as const, via: "This Mac" },
  },
  data: {
    mac: data({
      workspaces: [workspace("personal", "Personal")],
      projects: [project("storefront", "storefront"), project("changedeck", "changedeck")],
      sessions: [session("add-search", "Add search to the product list"), session("fix-login", "Fix login", { project_id: "changedeck" })],
      terminals: { 10: terminal(10, "add-search", { agent_state: "blocked" }), 30: terminal(30, "fix-login", { agent_state: "working" }) },
      chats: { 10: chat([ask("a1", "Bash", { summary: "pnpm test --filter search", asked_at: NOW - 2 * MIN })]) },
      reads: [read({ asked_at: NOW - 9 * MIN })],
    }),
    "mac/devbox": data({
      workspaces: [workspace("personal", "Personal"), workspace("work", "Work")],
      projects: [project("payments", "payments-api")],
      sessions: [session("refund", "Idempotent refund webhooks", { project_id: "payments" })],
      terminals: { 5: terminal(5, "refund", { agent_state: "blocked" }) },
      chats: { 5: chat([ask("p1", "ExitPlanMode", { summary: "Idempotent refund webhooks", input: { plan: PLAN }, asked_at: NOW - 6 * MIN })]) },
    }),
  },
});

describe("buildInbox", () => {
  it("lists every ask across hosts, newest first", () => {
    const inbox = buildInbox(world().hosts, world().data, null);
    expect(inbox.needs.map((c) => [c.kind, c.host, c.title, c.project, c.hostLabel])).toEqual([
      ["permission", "mac", "Add search to the product list", "storefront", "This Mac"],
      ["plan", "mac/devbox", "Idempotent refund webhooks", "payments-api", "devbox"],
      ["read", "mac", "Fix login", "changedeck", "This Mac"],
    ]);
    expect(inbox.needs[0].ask?.id).toBe("a1");
    expect(inbox.needs[2].read?.request_id).toBe(7);
  });

  it("shows the whole command an agent asks to run, not its first line", () => {
    const w = world();
    w.data.mac.chats[10] = chat([ask("a1", "Bash", { summary: "pnpm test", input: { command: "pnpm test\nrm -rf build" }, asked_at: NOW })]);
    expect(buildInbox(w.hosts, w.data, null).needs[0].command).toBe("pnpm test\nrm -rf build");
  });

  it("calls an AskUserQuestion a question", () => {
    const w = world();
    w.data.mac.chats[10] = chat([ask("q1", "AskUserQuestion", { asked_at: NOW })]);
    expect(buildInbox(w.hosts, w.data, null).needs[0].kind).toBe("question");
  });

  it("keeps to the shown workspace on every member of its account, never a same-id one outside it (X68)", () => {
    const w = world();
    const titles = (shown: { host: string; id: string; account: string }) => buildInbox(w.hosts, w.data, shown).needs.map((c) => c.title);
    const personal = { host: "mac", id: "personal", account: "w-mini" };
    w.data.mac.account = "w-mini";
    expect(titles(personal)).toEqual(["Add search to the product list", "Fix login"]);
    w.data["mac/devbox"].account = "w-mini";
    expect(titles(personal)).toEqual(["Add search to the product list", "Idempotent refund webhooks", "Fix login"]);
    w.data["mac/devbox"].sessions[0].workspace_id = "work";
    expect(titles(personal)).toEqual(["Add search to the product list", "Fix login"]);
    expect(titles({ host: "mac/devbox", id: "work", account: "w-mini" })).toEqual(["Idempotent refund webhooks"]);
  });

  it("names the subagent that asks, and none for the main agent (X42)", () => {
    const w = world();
    const explore = {
      id: "a98344134013d8227",
      tool_use_id: "toolu_01QNjAbPMDQiZwKyCqkmv2VD",
      description: "Run the search\ntests",
      prompt: "Run them.",
      status: "running" as const,
      started_at: NOW - 3 * MIN,
      tokens: 9721,
      tool_uses: 1,
      tools: [],
    };
    w.data.mac.chats[10] = {
      ...chat([ask("a1", "Bash", { asked_at: NOW - 2 * MIN, agent: "a98344134013d8227" }), ask("a2", "Bash", { asked_at: NOW - MIN })]),
      subagents: [explore],
    };
    const cards = buildInbox(w.hosts, w.data, null).needs.filter((c) => c.host === "mac" && c.kind === "permission");
    expect(cards.map((c) => [c.ask?.id, c.asker])).toEqual([
      ["a2", null],
      ["a1", "Run the search tests"],
    ]);
  });

  it("leaves out hosts that are not connected", () => {
    const w = world();
    const hosts = { ...w.hosts, "mac/devbox": { ...w.hosts["mac/devbox"], status: "reconnecting" as const } };
    expect(buildInbox(hosts, w.data, null).needs.map((c) => c.host)).toEqual(["mac", "mac"]);
  });
});

describe("the counts", () => {
  /** A done session, an archived one, one more working, one host offline. */
  const counted = () => {
    const w = world();
    w.data.mac.sessions.push(
      session("checkout", "Fix checkout button on mobile"),
      session("old", "Old work", { archived: true }),
      session("dark", "Dark mode for account pages"),
    );
    Object.assign(w.data.mac.terminals, {
      40: terminal(40, "checkout", { agent_state: "done" }),
      41: terminal(41, "old", { agent_state: "done" }),
      42: terminal(42, "dark", { agent_state: "working" }),
    });
    return w;
  };

  it("counts what needs the user, what works and the hosts online, not the sessions done", () => {
    const w = counted();
    const hosts = { ...w.hosts, gpu: { id: "gpu", label: "gpu-box", status: "error" as const, via: "This Mac" } };
    const inbox = buildInbox(hosts, w.data, null);
    // "Fix login" (30) and "Dark mode" (42) are working.
    expect(inbox.working).toBe(2);
    expect(inbox.hostsOnline).toBe(2);
    expect(summaryLine(inbox)).toBe("3 need you · 2 working · 2 hosts online");
  });

  it("lists only the asks, not the sessions done", () => {
    const inbox = buildInbox(counted().hosts, counted().data, null);
    expect(inbox).toEqual({ needs: expect.any(Array), working: 2, hostsOnline: 2 });
    expect(inbox.needs.map((c) => c.title)).toEqual(["Add search to the product list", "Idempotent refund webhooks", "Fix login"]);
  });

  it("leaves zero counts out of the line, except the hosts", () => {
    expect(summaryLine({ needs: [], working: 0, hostsOnline: 1 })).toBe("1 host online");
    expect(summaryLine({ needs: [], working: 1, hostsOnline: 0 })).toBe("1 working · 0 hosts online");
  });
});

describe("design agents (X64, X65)", () => {
  const designs = () => {
    const w = world();
    w.data.mac.terminals[40] = terminal(40, "", { session_id: undefined, title: "Claude", design: { kind: "design", workspace: "personal", slug: "checkout", name: "Checkout" } });
    w.data.mac.terminals[41] = terminal(41, "", { session_id: undefined, title: "Sync Acme UI", design: { kind: "sync", workspace: "personal", slug: "acme-ui", name: "Acme UI" } });
    w.data.mac.chats[40] = chat([ask("d1", "AskUserQuestion", { asked_at: NOW - MIN })]);
    w.data.mac.chats[41] = chat([ask("s1", "Bash", { asked_at: NOW - 3 * MIN })]);
    return w;
  };

  it("titles a design's agent as the desktop does, and a sync agent by its terminal", () => {
    const w = designs();
    const cards = buildInbox(w.hosts, w.data, null).needs.filter((c) => c.terminal === 40 || c.terminal === 41);
    expect(cards.map((c) => [c.kind, c.title, c.project])).toEqual([
      ["question", "Design · Checkout", null],
      ["permission", "Sync Acme UI", null],
    ]);
  });

  it("shows a design agent's ask only in its design's workspace", () => {
    const w = designs();
    const titles = (id: string) => buildInbox(w.hosts, w.data, { host: "mac", id, account: "mac" }).needs.map((c) => c.title);
    expect(titles("personal")).toContain("Design · Checkout");
    expect(titles("work")).not.toContain("Design · Checkout");
  });

  it("opens a session's chat for a session's agent, else the agent's own", () => {
    const w = designs();
    const cards = buildInbox(w.hosts, w.data, null).needs;
    expect(cardChat(cards.find((c) => c.terminal === 40)!)).toEqual({ kind: "agent", host: "mac", terminal: 40 });
    expect(cardChat(cards.find((c) => c.terminal === 10)!)).toEqual({ kind: "session", host: "mac", id: "add-search", tab: "chat" });
  });
});

describe("teammates (X134)", () => {
  const mate = (id: string, name: string, patch: object = {}) => ({ id, workspace: "personal", name, role: "QA", instructions: "", color: "violet" as const, project_ids: [], all_projects: true, paused: false, hired_at: 1, ...patch });
  const withTeam = () => {
    const w = world();
    // Quinn's own chat asks to run a command; it has no session.
    w.data.mac.terminals[50] = terminal(50, "", { session_id: undefined, title: "Claude", agent_state: "blocked" });
    w.data.mac.chats[50] = chat([ask("t1", "Bash", { summary: "moonlet session ls", asked_at: NOW - MIN })]);
    const team = { mac: { team: [mate("q", "Quinn", { chat: 50 }), mate("m", "Mira", { workspace: "work" })], boardAsks: [{ id: "b1", teammate: "q", title: "Move ACME-187 to Done?", detail: "Acme · Testing → Done", at: NOW - 4 * MIN }] } };
    return { ...w, team };
  };

  it("names a teammate's ask by the teammate and opens its page", () => {
    const w = withTeam();
    const card = buildInbox(w.hosts, w.data, null, w.team).needs[0];
    expect([card.kind, card.title, card.teammate]).toEqual(["permission", "Quinn", "q"]);
    expect(cardChat(card)).toEqual({ kind: "teammate", host: "mac", id: "q", tab: "chat" });
  });

  it("lists a task change a teammate waits for, by its age", () => {
    const w = withTeam();
    const cards = buildInbox(w.hosts, w.data, null, w.team).needs;
    expect(cards.map((c) => [c.kind, c.title])).toEqual([
      ["permission", "Quinn"],
      ["permission", "Add search to the product list"],
      ["board", "Quinn"],
      ["plan", "Idempotent refund webhooks"],
      ["read", "Fix login"],
    ]);
    expect(cards[2].board).toEqual({ id: "b1", teammate: "q", title: "Move ACME-187 to Done?", detail: "Acme · Testing → Done", at: NOW - 4 * MIN });
    expect(cards[2].key).toBe("mac:board:b1");
  });

  it("keeps a teammate's asks to its workspace", () => {
    const w = withTeam();
    w.data.mac.account = "w-mini";
    // Only the teammate's own asks are left on the host.
    w.data.mac.sessions = [];
    w.data.mac.reads = [];
    delete w.data.mac.chats[10];
    const titles = (id: string) => buildInbox({ mac: w.hosts.mac }, { mac: w.data.mac }, { host: "mac", id, account: "w-mini" }, w.team).needs.map((c) => [c.kind, c.title]);
    expect(titles("personal")).toEqual([
      ["permission", "Quinn"],
      ["board", "Quinn"],
    ]);
    expect(titles("work")).toEqual([]);
  });
});

describe("channels in the Inbox (X147)", () => {
  const row = (over: Partial<ChannelRow> = {}): ChannelRow => ({ id: "c1", workspace: "personal", name: "", slug: "board-search", projects: ["storefront"], goal: "", teammates: ["bob"], created_by: { kind: "user" }, created_at: 1, state: "active", last_seq: 3, run_from: 0, needs_you: true, unread: 0, ...over });
  const post = (id: string, kind: Post["kind"], at: number, over: Partial<Post> = {}): Post => ({ id, channel: "c1", seq: 1, author: { kind: "teammate", id: "bob" }, kind, text: `text of ${id}`, at, ...over });
  const team = [{ id: "bob", name: "Bob", workspace: "personal" }] as unknown as Teammate[];
  const channels = (r: ChannelRow, posts: Post[]) => ({ mac: { rows: [r], posts: { [r.id]: posts } } });
  const build = (ch: ReturnType<typeof channels>, shown: Parameters<typeof buildInbox>[2] = null) => {
    const w = world();
    return buildInbox(w.hosts, w.data, shown, { mac: { team, boardAsks: [] } }, ch);
  };
  const posts = [
    post("q", "ask", NOW - 3 * MIN),
    post("b", "blocker", NOW - 7 * MIN),
    post("d", "decision", NOW - 60 * MIN, { decision: { state: "proposed" } }),
    post("old", "ask", NOW, { answer: { by: { kind: "user" }, at: NOW } }),
    post("noa", "ask", NOW, { to: ["noa"] }),
  ];

  it("channel cards mix with the sessions' by age", () => {
    const inbox = build(channels(row(), posts));
    expect(inbox.needs.map((c) => (c.channel ? `${c.channel.type} #${c.channel.slug} ${c.channel.who}` : c.kind))).toEqual(["permission", "Ask #board-search Bob", "plan", "Blocker #board-search Bob", "read", "Decision #board-search Bob"]);
    expect(summaryLine(inbox)).toBe("6 need you · 3 channels, 3 sessions");
  });

  it("a session's permission shows once, as its channel's Blocker", () => {
    const a1 = ask("a1", "Bash", { summary: "pnpm test --filter search", asked_at: NOW - 2 * MIN });
    const inbox = build(channels(row({ permissions: [{ session: "add-search", session_name: "Add search", teammate: "bob", terminal: 10, ask: a1 }] }), []));
    expect(inbox.needs.map((c) => [c.kind, c.channel?.type ?? null, c.ask?.id ?? null])).toEqual([["channel", "Blocker", "a1"], ["plan", null, "p1"], ["read", null, null]]);
    expect(summaryLine(inbox)).toBe("3 need you · 1 channel, 2 sessions");
  });

  it("another workspace's channel does not show, and its session's permission then does not either", () => {
    const inbox = build(channels(row({ workspace: "work" }), posts), { host: "mac", id: "personal" });
    expect(inbox.needs.some((c) => c.channel)).toBe(false);
  });

  it("digest first", () => {
    const digest: ChannelDigest = { workspace: "personal", day: "2026-12-22", at: new Date(2026, 11, 22, 8).getTime(), lines: [{ channel: "c1", slug: "board-search", text: "2 tasks done, 1 decision waiting" }], spent: 11.2, spent_in: 3 };
    const w = world();
    const cards = (now: Date, d: ChannelDigest | null, shown: Parameters<typeof digestCards>[2] = null) => digestCards(w.hosts, w.data, shown, { mac: { rows: [row()], posts: {} } }, { "mac:personal": d }, now.getTime());
    expect(cards(new Date(2026, 11, 22, 10), digest)).toEqual([
      { key: "mac:personal", host: "mac", title: "Today's digest", at: digest.at, lines: [{ channel: "c1", where: "storefront · #board-search", text: "2 tasks done, 1 decision waiting" }], spend: "Spend · $11.20 across 3 channels yesterday" },
    ]);
    // Before 8:00 it is still yesterday's.
    const early = cards(new Date(2026, 11, 23, 7), digest)[0];
    expect(early.title).toBe("Yesterday's digest");
    expect(early.spend).not.toContain("yesterday");
    expect(cards(new Date(2026, 11, 22, 10), digest, { host: "mac", id: "work" })).toEqual([]);
    expect(cards(new Date(2026, 11, 22, 10), { ...digest, lines: [], spent: 0 })).toEqual([]);
    expect(cards(new Date(2026, 11, 22, 10), null)).toEqual([]);
  });
});
