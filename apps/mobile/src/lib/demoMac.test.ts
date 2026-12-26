import { beforeEach, describe, expect, it, vi } from "vitest";
import type { ChatState, GitStatus, PullRequest, Session } from "@desktop/lib/protocol";
import { checksSummary } from "./checks";
import { DemoMac } from "./demoMac";

const NOW = 1_780_000_000_000;

type Sent = { host: string; name: string; data: unknown };
let events: Sent[];
let output: { host: string; terminal: number; reset: boolean; text: string }[];
let mac: DemoMac;

beforeEach(() => {
  vi.useFakeTimers();
  vi.setSystemTime(NOW);
  events = [];
  output = [];
  mac = new DemoMac({ event: (e) => events.push(e), output: (host, terminal, reset, text) => output.push({ host, terminal, reset, text }) });
});

const call = <T>(host: string, method: string, params: Record<string, unknown> = {}) => mac.call(host, method, params) as T;
const chat = (id: number) => call<ChatState>("demo-mac", "chat.state", { id });
const named = (host: string, name: string) => call<Session[]>(host, "session.list").find((s) => s.name === name)!;

describe("the demo Mac (X123)", () => {
  it("lists two connected hosts, build-box reached through Demo Mac", () => {
    expect(mac.hosts().map((h) => [h.id, h.label, h.status, h.via])).toEqual([
      ["demo-mac", "Demo Mac", "connected", null],
      ["demo-build-box", "build-box", "connected", "Demo Mac"],
    ]);
  });

  it("has a working session, one that needs input, and a done one", () => {
    const states = call<{ id: number; state: ChatState }[]>("demo-mac", "chat.summaries").map((c) => [c.id, c.state.status, c.state.pending.map((p) => p.summary)]);
    expect(states).toEqual([
      [1, "working", []],
      [3, "blocked", ["pnpm add @radix-ui/react-switch"]],
      [4, "done", []],
      [5, "idle", []],
      // The teammates' own chats (X134).
      [21, "idle", []],
      [22, "idle", []],
      [30, "blocked", ["pnpm db:migrate --env staging"]],
    ]);
    expect(named("demo-mac", "Upgrade to React 19").pr).toBe(128);
  });

  it("fails a method it does not know as an old daemon would", () => {
    expect(() => call("demo-mac", "design.system.sync")).toThrow(expect.objectContaining({ code: "unknown_method" }));
  });

  it("allowing the pending ask runs the tool and finishes the turn", () => {
    expect(call("demo-mac", "chat.permission", { id: 3, ask: "demo-ask-1", decision: "allow" })).toBe(true);
    expect(chat(3).pending).toEqual([]);
    expect(chat(3).status).toBe("working");
    vi.advanceTimersByTime(3_000);
    const st = chat(3);
    expect(st.status).toBe("done");
    const tail = st.items.slice(-2);
    expect(tail[0].tool).toMatchObject({ name: "Bash", summary: "pnpm add @radix-ui/react-switch", status: "ok" });
    expect(tail[1]).toMatchObject({ kind: "assistant", text: "Added `@radix-ui/react-switch`. Settings › Appearance now has a Dark mode switch, saved with the other settings." });
    // The phone heard every step, and the terminal's state.
    expect(events.filter((e) => e.name === "chat.state").map((e) => (e.data as { state: ChatState }).state.status)).toEqual(["working", "working", "done"]);
    expect(events.filter((e) => e.name === "terminal.updated").map((e) => (e.data as { agent_state: string }).agent_state)).toEqual(["working", "done"]);
  });

  it("Always on the ask runs the tool too", () => {
    call("demo-mac", "chat.permission", { id: 3, ask: "demo-ask-1", decision: "always" });
    vi.advanceTimersByTime(3_000);
    expect(chat(3)).toMatchObject({ status: "done", pending: [] });
  });

  it("denying the ask stops the turn", () => {
    call("demo-mac", "chat.permission", { id: 3, ask: "demo-ask-1", decision: "deny" });
    const st = chat(3);
    expect(st.pending).toEqual([]);
    expect(st.status).toBe("idle");
    expect(st.items.at(-1)).toMatchObject({ kind: "assistant", text: "Okay, I won't add the package. Tell me how you'd like the switch built instead." });
  });

  it("answers a message with the demo's reply", () => {
    call("demo-mac", "chat.send", { id: 4, text: "Can you also check the tax line?", images: [] });
    expect(chat(4).items.at(-1)).toMatchObject({ kind: "user", text: "Can you also check the tax line?" });
    expect(chat(4).status).toBe("working");
    vi.advanceTimersByTime(1_500);
    const st = chat(4);
    expect(st.status).toBe("idle");
    expect(st.items.at(-1)!.text).toBe(
      "This is the moonlet demo, so no agent is running here. With your own Mac paired, Claude Code on that Mac would get this message and work on it, and its reply would show here.",
    );
    // A tool running when the message came finished with the turn.
    call("demo-mac", "chat.send", { id: 1, text: "And the tax line?", images: [] });
    vi.advanceTimersByTime(1_500);
    expect(chat(1).items.filter((x) => x.tool?.status === "running")).toEqual([]);
    expect(events.filter((e) => e.name === "chat.item").slice(0, 2).map((e) => (e.data as { item: { kind: string } }).item.kind)).toEqual(["user", "assistant"]);
  });

  it("shows a message's images as the Mac does, a line each (X40)", () => {
    call("demo-mac", "chat.send", { id: 4, text: "Why is this cut off?", images: [{ name: "IMG_0412.jpg", media_type: "image/jpeg", data: "/9j/4AAQ" }] });
    expect(chat(4).items.at(-1)).toMatchObject({ kind: "user", text: "Why is this cut off?\n[image: IMG_0412.jpg]" });
    call("demo-mac", "chat.send", { id: 4, text: "", images: [{ name: "IMG_0413.jpg", media_type: "image/jpeg", data: "/9j/4AAQ" }] });
    expect(chat(4).items.at(-1)).toMatchObject({ kind: "user", text: "[image: IMG_0413.jpg]" });
  });

  it("stopping a working chat ends its turn", () => {
    call("demo-mac", "chat.interrupt", { id: 1 });
    expect(chat(1).status).toBe("idle");
    expect(chat(1).items.at(-1)).toMatchObject({ kind: "system", text: "Interrupted" });
  });

  it("shows a session's changes and each file's diff", () => {
    const s = named("demo-mac", "Fix checkout total rounding");
    const st = call<GitStatus>("demo-mac", "git.status", { path: s.path, base: "main" });
    expect(st.files.map((f) => [f.path, f.additions, f.deletions, f.staged])).toEqual([
      ["src/checkout/total.ts", 4, 3, false],
      ["src/checkout/total.test.ts", 8, 0, false],
    ]);
    expect([st.additions, st.deletions]).toEqual([12, 3]);
    expect(call<string>("demo-mac", "git.diff", { path: s.path, file: "src/checkout/total.ts" })).toContain("+  // Sum in cents, round once");
  });

  it("stages, unstages and commits", () => {
    const s = named("demo-mac", "Fix checkout total rounding");
    call("demo-mac", "git.stage", { path: s.path, files: ["src/checkout/total.ts"] });
    expect(call<GitStatus>("demo-mac", "git.status", { path: s.path }).files.map((f) => f.staged)).toEqual([true, false]);
    call("demo-mac", "git.unstage", { path: s.path, files: ["src/checkout/total.ts"] });
    expect(call<GitStatus>("demo-mac", "git.status", { path: s.path }).files.map((f) => f.staged)).toEqual([false, false]);
    call("demo-mac", "git.stage", { path: s.path, files: ["src/checkout/total.ts"] });
    call("demo-mac", "git.commit", { path: s.path, message: "Round the total once" });
    expect(call<GitStatus>("demo-mac", "git.status", { path: s.path }).files.map((f) => f.path)).toEqual(["src/checkout/total.test.ts"]);
    expect(call<{ subject: string }[]>("demo-mac", "git.log", { path: s.path, base: "main" })[0].subject).toBe("Round the total once");
  });

  it("has the done session's PR with passing checks", () => {
    const s = named("demo-mac", "Upgrade to React 19");
    expect(call("demo-mac", "gh.pr_status", { path: s.path })).toMatchObject({ number: 128, state: "OPEN", review_decision: "APPROVED", checks: [{ name: "test", conclusion: "success" }, { name: "lint", conclusion: "success" }, { name: "build", conclusion: "success" }] });
    // As the PR tab reads them.
    expect(checksSummary(call<PullRequest>("demo-mac", "gh.pr_status", { path: s.path }).checks)).toBe("all passing");
    expect(call("demo-mac", "gh.pr_status", { path: named("demo-mac", "Add dark mode to settings").path })).toBeNull();
  });

  it("lists the working session's jobs", () => {
    expect(call<{ command: string; state: { kind: string } }[]>("demo-mac", "job.list", { session: "fix-rounding" }).map((j) => [j.command, j.state.kind])).toEqual([
      ["pnpm test src/checkout", "running"],
      ["pnpm build", "done"],
    ]);
  });

  it("links three sessions to tasks on the board", () => {
    const keys = call<{ workspace: string; snapshot: { tasks: { key: string }[] } }[]>("demo-mac", "tasks.snapshot")[0].snapshot.tasks.map((t) => t.key);
    const linked = call<Session[]>("demo-mac", "session.list").flatMap((s) => (s.task ? [[s.name, s.task.key]] : []));
    expect(linked).toEqual([
      ["Fix checkout total rounding", "SHOP-212"],
      ["Add dark mode to settings", "SHOP-215"],
      ["Search API", "SHOP-226"],
    ]);
    expect(keys).toEqual(expect.arrayContaining(["SHOP-212", "SHOP-215"]));
  });

  it("moves a task on the board and tells the phone", () => {
    const action = { kind: "move", board: "storefront", task: "linear:acme SHOP-219", column: "In Progress", status: "s-progress" };
    call("demo-mac", "tasks.request", { workspace: "personal", action });
    const changed = events.find((e) => e.name === "tasks.changed")!.data as { workspace: string; snapshot: { tasks: { key: string; tracker: { state: string } }[] } };
    expect(changed.workspace).toBe("personal");
    expect(changed.snapshot.tasks.find((t) => t.key === "SHOP-219")!.tracker.state).toBe("In Progress");
  });

  it("starts and archives sessions", () => {
    const s = call<Session>("demo-mac", "session.create", { project_id: "storefront", name: "Saved carts", branch: "saved-carts", agent: "claude", workspace_id: "personal" });
    expect(call<Session[]>("demo-mac", "session.list").map((x) => x.name)).toContain("Saved carts");
    expect(s.terminals).toHaveLength(1);
    const started = call<Session>("demo-mac", "session.create", { project_id: "storefront", prompt: "Show delivery dates\non the product page" });
    expect(started.name).toBe("Show delivery dates");
    expect(chat(started.terminals[0]).items.map((x) => x.text)).toEqual(["Show delivery dates\non the product page"]);
    expect(events.map((e) => e.name)).toContain("sessions.changed");
    call("demo-mac", "session.archive", { id: s.id });
    expect(call<Session[]>("demo-mac", "session.list").map((x) => x.name)).not.toContain("Saved carts");
  });

  it("shows a shell's screen on attach and echoes what is typed", () => {
    call("demo-mac", "terminal.attach", { id: 2 });
    expect(output[0]).toMatchObject({ host: "demo-mac", terminal: 2, reset: true });
    expect(output[0].text).toContain("git status --short");
    mac.input("demo-mac", 2, "ls\r");
    expect(output.slice(1).map((o) => o.text).join("")).toBe(
      "ls\r\n\x1b]133;C\x07Commands don't run in the demo. On your own Mac this is the session's shell.\r\n\x1b]133;D;0\x07\x1b]133;A\x07\x1b[32m~/storefront\x1b[0m ❯ \x1b]133;B\x07",
    );
  });

  describe("channels (X147)", () => {
    const rows = () => call<{ id: string; slug: string; state: string; teammates: string[]; needs_you: boolean; unread: number; created_by: { kind: string; id?: string }; task?: string | null }[]>("demo-mac", "channel.list");
    const read = (id: string) => call<{ id: string; kind: string; text: string; files?: { sha256: string }[]; answer?: { option?: string | null } | null; decision?: { state: string } | null }[]>("demo-mac", "channel.read", { id });

    it("has #board-search with every kind of post, and #wiki-sync made by Mira with none", () => {
      expect(rows().map((r) => [r.slug, r.needs_you, r.unread, r.created_by, r.task ?? null])).toEqual([
        ["board-search", true, 2, { kind: "user" }, "SHOP-224"],
        ["wiki-sync", false, 0, { kind: "teammate", id: "demo-mira" }, null],
      ]);
      expect([...new Set(read("demo-board-search").map((p) => p.kind))].sort()).toEqual(["ask", "blocker", "decision", "done", "handoff", "message", "side_talk", "system"]);
      expect(read("demo-wiki-sync")).toEqual([]);
      // The build box has channels too, and none made.
      expect(call("demo-build-box", "channel.list")).toEqual([]);
    });

    it("answering, approving and reading leave nothing waiting", () => {
      call("demo-mac", "channel.answer", { id: "demo-board-search", post: "demo-ask", option: "Active tasks only" });
      call("demo-mac", "channel.answer", { id: "demo-board-search", post: "demo-blocker", text: "Skip them today" });
      expect(rows()[0].needs_you).toBe(true);
      call("demo-mac", "channel.decide", { id: "demo-board-search", post: "demo-decision", approve: true });
      call("demo-mac", "channel.mark_read", { id: "demo-board-search", seq: 99 });
      expect(rows()[0].needs_you).toBe(true);
      call("demo-mac", "chat.permission", { id: 30, ask: "demo-ask-migrate", decision: "deny" });
      expect([rows()[0].needs_you, rows()[0].unread]).toEqual([false, 0]);
      const post = read("demo-board-search").find((p) => p.id === "demo-ask")!;
      expect(post.answer?.option).toBe("Active tasks only");
      expect(events.filter((e) => e.name === "channel.post")).toHaveLength(3);
    });

    it("a session of the channel waits for approval, and its task with it", () => {
      const asks = () => call<{ permissions?: { session_name: string; terminal: number; ask: { id: string; summary: string } }[] }[]>("demo-mac", "channel.list")[0].permissions ?? [];
      const tasks = () => call<{ goal: string; tasks: { key: string; state: string }[] }>("demo-mac", "channel.pinned", { id: "demo-board-search" }).tasks.map((t) => [t.key, t.state]);
      expect(asks().map((a) => [a.session_name, a.ask.summary])).toEqual([["Search API", "pnpm db:migrate --env staging"]]);
      expect(tasks()).toEqual([["SHOP-224", "ready"], ["SHOP-225", "completed"], ["SHOP-226", "blocked"], ["SHOP-227", "waiting"]]);
      call("demo-mac", "chat.permission", { id: asks()[0].terminal, ask: asks()[0].ask.id, decision: "allow" });
      expect(events.filter((e) => e.name === "channel.changed").map((e) => e.data)).toEqual([{ id: "demo-board-search" }]);
      expect(asks()).toEqual([]);
      expect(tasks()[2]).toEqual(["SHOP-226", "claimed"]);
    });

    it("the goal is the user's to edit", () => {
      call("demo-mac", "channel.update", { id: "demo-wiki-sync", goal: "One page per project." });
      expect(call<{ goal: string }>("demo-mac", "channel.pinned", { id: "demo-wiki-sync" }).goal).toBe("One page per project.");
      expect(events.at(-1)).toMatchObject({ name: "channel.changed", data: { id: "demo-wiki-sync" } });
    });

    it("a new channel is the user's, with the slug teammates write", () => {
      const c = call<{ id: string }>("demo-mac", "channel.create", { workspace: "personal", name: "Search filters", projects: ["storefront"], goal: "Filter by state.", teammates: ["demo-quinn"], task: null });
      expect(rows().find((r) => r.slug === "search-filters")).toMatchObject({ id: c.id, created_by: { kind: "user" }, goal: "Filter by state.", state: "active", needs_you: false });
      expect(() => call("demo-mac", "channel.create", { workspace: "personal", name: "search filters!", projects: ["storefront"], goal: "", teammates: [], task: null })).toThrow("#search-filters");
    });

    it("a channel's id is its own, in whatever workspace and after a rename", () => {
      const made = (workspace: string, name: string) => call<{ id: string }>("demo-mac", "channel.create", { workspace, name, projects: [], goal: "", teammates: [], task: null }).id;
      const ids = [made("acme", "Board search"), made("personal", "Rollout")];
      call("demo-mac", "channel.update", { id: ids[1], name: "Rollout plan" });
      ids.push(made("personal", "Rollout"));
      expect(ids).not.toContain("demo-board-search");
      expect(new Set(ids).size).toBe(3);
    });

    it("a summary goes over no page but the channel's own", () => {
      const page = (path: string) => call<{ text: string }>("demo-mac", "team.wiki_read", { workspace: "personal", path }).text;
      const was = page("projects/storefront/checkout.md");
      const { id } = call<{ id: string }>("demo-mac", "channel.create", { workspace: "personal", name: "Checkout", projects: ["storefront"], goal: "", teammates: [], task: null });
      const close = (summary: string) => call<{ pages: string[] }>("demo-mac", "channel.close", { id, summary }).pages;
      expect(close("Shipped.")).toEqual(["projects/storefront/checkout-2.md"]);
      expect(page("projects/storefront/checkout.md")).toBe(was);
      call("demo-mac", "channel.reopen", { id });
      expect(close("Shipped twice.")).toEqual(["projects/storefront/checkout-2.md"]);
      expect(page("projects/storefront/checkout-2.md")).toBe("Shipped twice.");
    });

    it("a channel without a project saves its summary for the team", () => {
      const { id } = call<{ id: string }>("demo-mac", "channel.create", { workspace: "personal", name: "Hiring plan", projects: [], goal: "", teammates: [], task: null });
      expect(call<{ pages: string[] }>("demo-mac", "channel.close", { id, summary: "Two hires." }).pages).toEqual(["team/hiring-plan.md"]);
    });

    it("closing saves the summary to the wiki, and reopening brings the channel back", () => {
      const draft = call<string>("demo-mac", "channel.summary", { id: "demo-board-search", rewrite_with: null });
      expect(draft).toContain("- Search runs on the host, not the phone.");
      expect(draft).toContain("- SHOP-225 Rank titles first");
      expect(call<string>("demo-mac", "channel.summary", { id: "demo-board-search", rewrite_with: "demo-mira" })).not.toBe(draft);
      call("demo-mac", "channel.close", { id: "demo-board-search", summary: "# Board search\n\nShipped." });
      expect(rows()[0]).toMatchObject({ state: "archived", state_word: "done", needs_you: false });
      expect(call<{ text: string }>("demo-mac", "team.wiki_read", { workspace: "personal", path: "projects/storefront/board-search.md" }).text).toBe("# Board search\n\nShipped.");
      call("demo-mac", "channel.reopen", { id: "demo-board-search" });
      expect(rows()[0].state).toBe("active");
    });

    it("Personal's digest is this morning's", () => {
      const d = call<{ workspace: string; lines: { slug: string; text: string }[]; spent: number }>("demo-mac", "channel.digest", { workspace: "personal" });
      expect(d.lines.map((l) => [l.slug, l.text])).toEqual([["board-search", "1 task done, 1 decision waiting"], ["wiki-sync", "created by Mira"]]);
      expect(d.spent).toBe(11.2);
      expect(call("demo-mac", "channel.digest", { workspace: "acme" })).toBeNull();
    });

    it("a file sent in parts goes with a post, and opens again", () => {
      const file = { sha256: "f".repeat(64), name: "notes.md" };
      const { upload } = call<{ upload: string }>("demo-mac", "channel.upload_begin", { workspace: "personal", ...file, size: 5 });
      call("demo-mac", "channel.upload_part", { upload, offset: 0, data: btoa("he") });
      call("demo-mac", "channel.upload_part", { upload, offset: 2, data: btoa("llo") });
      call("demo-mac", "channel.upload_finish", { upload });
      call("demo-mac", "channel.post", { id: "demo-wiki-sync", text: "", files: [file] });
      expect(read("demo-wiki-sync")[0]).toMatchObject({ files: [{ ...file, size: 5 }] });
      expect(atob(call<{ data: string }>("demo-mac", "channel.attachment", { id: "demo-wiki-sync", sha256: file.sha256, offset: 0 }).data)).toBe("hello");
    });

    it("a teammate taken out of the channel leaves it, and the feed says so", () => {
      call("demo-mac", "channel.update", { id: "demo-wiki-sync", teammates: ["demo-mira"], name: "Wiki in step" });
      expect(rows()[1]).toMatchObject({ slug: "wiki-in-step", teammates: ["demo-mira"] });
      expect(read("demo-wiki-sync").map((p) => p.text)).toEqual(["Quinn left the channel."]);
      expect(() => call("demo-mac", "channel.update", { id: "demo-wiki-sync", name: "Board search" })).toThrow("#board-search");
    });

    it("a message the user writes joins the feed", () => {
      call("demo-mac", "channel.post", { id: "demo-wiki-sync", text: "@Mira start with the index" });
      expect(read("demo-wiki-sync").map((p) => [p.kind, p.text])).toEqual([["message", "@Mira start with the index"]]);
    });
  });

  describe("the team (X134)", () => {
    type Mate = { id: string; name: string; role: string; reports_to?: string | null; paused: boolean; chat?: number | null; routines?: { name: string }[] };
    const team = () => call<Mate[]>("demo-mac", "team.list");

    it("has two teammates with their chats, Quinn reporting to Mira", () => {
      expect(team().map((t) => [t.name, t.role, t.reports_to ?? null, t.chat, (t.routines ?? []).map((r) => r.name)])).toEqual([
        ["Mira", "CTO", null, 21, ["Morning stand-up"]],
        ["Quinn", "QA", "demo-mira", 22, ["Test what is ready"]],
      ]);
      expect(call("demo-mac", "team.chat", { id: "demo-quinn" })).toEqual({ chat: 22 });
      expect(call<unknown[]>("demo-build-box", "team.list")).toEqual([]);
    });

    it("Quinn waits to move a task until the ask is answered", () => {
      expect(call<{ id: string; teammate: string; title: string }[]>("demo-mac", "team.board_asks").map((a) => [a.teammate, a.title])).toEqual([["demo-quinn", "Move SHOP-198 to Done?"]]);
      expect(call("demo-mac", "team.board_answer", { id: "demo-board-ask", allow: true })).toBe(true);
      expect(call("demo-mac", "team.board_asks")).toEqual([]);
      expect(events.at(-1)).toEqual({ host: "demo-mac", name: "team.changed", data: {} });
    });

    it("keeps a pause and a changed limit", () => {
      const after = call<Mate & { max_sessions: number }>("demo-mac", "team.update", { id: "demo-mira", paused: true, max_sessions: 8 });
      expect([after.paused, after.max_sessions]).toEqual([true, 8]);
      expect(team()[0].paused).toBe(true);
      expect(events.at(-1)?.name).toBe("team.changed");
    });

    it("hires a teammate into the workspace", () => {
      const made = call<Mate>("demo-mac", "team.hire", { workspace: "personal", name: "Dez", role: "Designer" });
      expect(team().map((t) => t.name)).toEqual(["Mira", "Quinn", "Dez"]);
      expect(made.chat ?? null).toBeNull();
    });

    it("shows Mira's memory, what the night changed, and undoes it", () => {
      type Overview = { files: { path: string; chars: number; limit?: number }[]; logs: { path: string }[]; notes: { path: string }[]; nights: string[]; last_night?: string | null };
      const o = call<Overview>("demo-mac", "team.memory", { id: "demo-mira" });
      expect(o.files.map((f) => [f.path, f.limit])).toEqual([
        ["MEMORY.md", 2500],
        ["TEAM.md", 2500],
      ]);
      expect(o.notes.map((f) => f.path)).toEqual(["notes/storefront.md"]);
      expect(o.nights).toHaveLength(1);
      const now = call<{ text: string }>("demo-mac", "team.memory_read", { id: "demo-mira", path: "MEMORY.md" }).text;
      expect(now).toContain("Upgrades need the whole test suite green before a pull request.");
      expect(o.last_night).not.toContain("Upgrades need the whole test suite green");
      const undone = call<Overview>("demo-mac", "team.memory_restore", { id: "demo-mira", day: o.nights[0] });
      expect(call<{ text: string }>("demo-mac", "team.memory_read", { id: "demo-mira", path: "MEMORY.md" }).text).toBe(o.last_night);
      expect(undone.last_night ?? null).toBeNull();
      expect(() => call("demo-mac", "team.memory_read", { id: "demo-mira", path: "notes/none.md" })).toThrow(expect.objectContaining({ code: "failed" }));
    });

    // X136
    it("saves an edit of Mira's memory and finds a line in it", () => {
      type Overview = { files: { path: string; chars: number }[] };
      const saved = call<Overview>("demo-mac", "team.memory_write", { id: "demo-mira", path: "MEMORY.md", text: "Deploys go out on Tuesdays.\n" });
      expect(saved.files[0]).toEqual({ path: "MEMORY.md", chars: 28, limit: 2500 });
      expect(call("demo-mac", "team.memory_read", { id: "demo-mira", path: "MEMORY.md" })).toEqual({ text: "Deploys go out on Tuesdays.\n" });
      expect(call("demo-mac", "team.memory_search", { id: "demo-mira", query: "tuesdays" })).toEqual([{ path: "MEMORY.md", line: 1, text: "Deploys go out on Tuesdays." }]);
      expect(() => call("demo-mac", "team.memory_write", { id: "demo-mira", path: "log/2026-01-01.md", text: "x" })).toThrow(expect.objectContaining({ code: "failed" }));
    });

    // X133
    it("refuses a save of Mira's memory as stale when the file changed since it was read", () => {
      const before = call<{ text: string }>("demo-mac", "team.memory_read", { id: "demo-mira", path: "MEMORY.md" }).text;
      expect(() => call("demo-mac", "team.memory_write", { id: "demo-mira", path: "MEMORY.md", text: "Mine.\n", base: "Not what it holds.\n" })).toThrow(
        expect.objectContaining({ code: "stale", message: "MEMORY.md changed since it was read" }),
      );
      expect(call("demo-mac", "team.memory_read", { id: "demo-mira", path: "MEMORY.md" })).toEqual({ text: before });
      call("demo-mac", "team.memory_write", { id: "demo-mira", path: "MEMORY.md", text: "Mine.\n", base: before });
      expect(call("demo-mac", "team.memory_read", { id: "demo-mira", path: "MEMORY.md" })).toEqual({ text: "Mine.\n" });
    });

    it("takes a session over from Mira, and lets Quinn go", () => {
      const mine = () => call<{ id: string; teammate?: string | null }[]>("demo-mac", "session.list").filter((s) => s.teammate === "demo-mira").map((s) => s.id);
      expect(mine()).toEqual(["react-19", "search-api"]);
      call("demo-mac", "team.take_over", { id: "react-19" });
      expect(mine()).toEqual(["search-api"]);
      expect(events.at(-1)?.name).toBe("sessions.changed");
      call("demo-mac", "team.let_go", { id: "demo-quinn" });
      expect(team().map((t) => t.name)).toEqual(["Mira"]);
      expect(call("demo-mac", "team.board_asks")).toEqual([]);
      expect(events.at(-1)?.name).toBe("team.changed");
    });

    // X142
    it("lists the Personal workspace's wiki, reads a page and finds a word in it", () => {
      type List = { available: boolean; more: boolean; pages: { path: string; group: string; project?: string; title: string; changed: number }[] };
      const list = call<List>("demo-mac", "team.wiki", { workspace: "personal" });
      expect(list.available).toBe(true);
      expect(list.more).toBe(false);
      expect(list.pages.map((p) => [p.path, p.group, p.project ?? null, p.title])).toEqual([
        ["index.md", "index", null, "Index"],
        ["team/code-review.md", "team", null, "Code review"],
        ["team/naming.md", "team", null, "Naming"],
        ["team/onboarding.md", "team", null, "Onboarding a teammate"],
        ["team/release-process.md", "team", null, "Release process"],
        ["projects/storefront/checkout.md", "project", "storefront", "Checkout"],
        ["projects/storefront/react-upgrades.md", "project", "storefront", "React upgrades"],
      ]);
      // Onboarding has not changed in 90 days: stale.
      expect(NOW - (list.pages.find((p) => p.path === "team/onboarding.md")?.changed ?? NOW)).toBeGreaterThan(90 * 86_400_000);

      const page = call<{ text: string; changed: number; cut: boolean }>("demo-mac", "team.wiki_read", { workspace: "personal", path: "team/release-process.md" });
      expect(page.text).toContain("## Current");
      expect(page.text).toContain("[Code review](code-review.md)");
      expect(page.cut).toBe(false);
      expect(() => call("demo-mac", "team.wiki_read", { workspace: "personal", path: "team/none.md" })).toThrow(expect.objectContaining({ code: "failed" }));

      expect(call("demo-mac", "team.wiki_search", { workspace: "personal", query: "TESTFLIGHT" })).toEqual({
        hits: [{ path: "team/release-process.md", line: 5, text: "- The phone app goes to TestFlight from Demo Mac every weekday at 18:00." }],
        more: false,
      });
      expect(call("demo-mac", "team.wiki", { workspace: "acme" })).toEqual({ available: true, pages: [], more: false });
    });

    // X142 10
    it("has a page changed on two hosts, its copy and a deleted page's to read, and a name no host sends", () => {
      type List = { pages: { path: string; two_hosts?: string; latest?: { host: string; at: number } }[]; set_aside?: { id: string; page: string; host: string }[]; bad_names?: string[] };
      const list = call<List>("demo-mac", "team.wiki", { workspace: "personal" });
      const copies = list.set_aside ?? [];
      expect(copies.map((c) => [c.id, c.page, c.host])).toEqual([
        ["5f0c1d2e3a4b6978", "projects/storefront/checkout.md", "build-box"],
        ["9a8b7c6d5e4f3021", "team/meeting-notes.md", "build-box"],
      ]);
      expect(list.pages.filter((p) => p.two_hosts).map((p) => [p.path, p.two_hosts, p.latest?.host])).toEqual([["projects/storefront/checkout.md", "5f0c1d2e3a4b6978", "Demo Mac"]]);
      expect(list.pages.every((p) => p.latest)).toBe(true);
      expect(list.bad_names).toEqual(["team/Launch Plan.md"]);

      const read = (path: string) => call<{ text: string }>("demo-mac", "team.wiki_read", { workspace: "personal", path }).text;
      expect(read("conflicts/5f0c1d2e3a4b6978.md")).toContain("Totals round half to even");
      expect(read("projects/storefront/checkout.md")).toContain("conflicts/5f0c1d2e3a4b6978.md");
      expect(read("conflicts/9a8b7c6d5e4f3021.md")).toContain("# Meeting notes");
      expect(() => read("conflicts/ffffffffffffffff.md")).toThrow(expect.objectContaining({ code: "failed" }));
      expect(() => read("team/Launch Plan.md")).toThrow(expect.objectContaining({ code: "failed" }));
    });

    // X142: "re" is on lines 1, 3, 6, 8 and 16 of the release page; a page gives 3.
    it("says a wiki search left lines out, and refuses a workspace it does not know", () => {
      type Hits = { hits: { path: string; line: number }[]; more: boolean };
      const found = call<Hits>("demo-mac", "team.wiki_search", { workspace: "personal", query: "re" });
      expect(found.hits.filter((h) => h.path === "team/release-process.md").map((h) => h.line)).toEqual([1, 3, 6]);
      expect(found.more).toBe(true);
      for (const method of ["team.wiki", "team.wiki_read", "team.wiki_search"]) {
        expect(() => call("demo-mac", method, { workspace: "missing", path: "index.md", query: "re" })).toThrow(expect.objectContaining({ code: "not_found" }));
      }
    });

    // X142 5g
    it("has a permanent page beside the stale one, unchanged for over a year and marked Permanent: yes in its Current part", () => {
      type List = { pages: { path: string; title: string; changed: number; permanent?: boolean }[] };
      const pages = call<List>("demo-mac", "team.wiki", { workspace: "personal" }).pages;
      const naming = pages.find((p) => p.path === "team/naming.md");
      expect(naming?.title).toBe("Naming");
      expect(naming?.permanent).toBe(true);
      expect(NOW - (naming?.changed ?? NOW)).toBeGreaterThan(365 * 86_400_000);
      expect(pages.filter((p) => p.permanent).map((p) => p.path)).toEqual(["team/naming.md"]);
      const text = call<{ text: string }>("demo-mac", "team.wiki_read", { workspace: "personal", path: "team/naming.md" }).text;
      expect(text).toMatch(/## Current\n\nPermanent: yes\n/);
    });
  });
});
