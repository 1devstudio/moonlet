// The demo Mac (X123): answers the phone's calls the way moonletd would,
// from the made-up world in demoData.ts, and sends the events a Mac would
// send after them. Approving an ask or sending a message plays a short
// canned turn. Nothing here reaches the network.

import { channelSlug } from "@desktop/lib/channels";
import { demoDigest, demoMade, demoPinned, demoRows, demoSummary } from "./demoChannels";
import { withStatus } from "@desktop/lib/boardColumns";
import { taskId } from "@desktop/lib/tasks";
import type { TaskAction } from "@desktop/lib/tasksRelay";
import { EV, type ChatItem, type ChatState, type FileChange, type GitStatus, type MemoryFile, type MemoryHit, type MemoryOverview, type Session, type TeamHire, type ChannelPermission, type Post, type Teammate, type TerminalInfo, type WikiHits, type WikiList, type WikiText } from "@desktop/lib/protocol";
import { type TeamPatch, nextColor } from "@desktop/lib/team";
import { MEMORY_LIMIT, charCount, editable, fits } from "@desktop/lib/teamMemory";
import type { HostEntry } from "./app";
import { type DemoFile, type DemoHost, SHELL_PROMPT, SHELL_REPLY, chatState, demoWorld } from "./demoData";

export interface DemoSink {
  /** A daemon event, as the core's `daemon-event` carries it. */
  event(e: { host: string; name: string; data: unknown }): void;
  /** Terminal output; `reset` for an attach's snapshot. */
  output(host: string, terminal: number, reset: boolean, text: string): void;
}

/** What a call that fails rejects with, as the core's `rpc` does. */
export class DemoError extends Error {
  constructor(
    public code: string,
    message: string,
  ) {
    super(message);
  }
}

/** The reply every message gets. */
export const DEMO_REPLY =
  "This is the moonlet demo, so no agent is running here. With your own Mac paired, Claude Code on that Mac would get this message and work on it, and its reply would show here.";

type Params = Record<string, unknown>;

/** `chat.permission`'s answer, as the phone sends it. */
type Decision = "allow" | "always" | "deny";

const counts = (diff: string) => {
  let additions = 0;
  let deletions = 0;
  for (const line of diff.split("\n")) {
    if (line.startsWith("+++") || line.startsWith("---")) continue;
    if (line.startsWith("+")) additions++;
    else if (line.startsWith("-")) deletions++;
  }
  return { additions, deletions };
};

export class DemoMac {
  private world: Record<string, DemoHost>;
  private ids = 100;
  private items = 0;

  constructor(private sink: DemoSink) {
    this.world = demoWorld(Date.now());
  }

  hosts(): HostEntry[] {
    return Object.values(this.world).map((h) => h.entry);
  }

  /** Typing in a terminal: a shell echoes it. */
  input(host: string, terminal: number, data: string) {
    if (!this.world[host]?.terminals.some((t) => t.id === terminal)) return;
    // Echoed; each Return ends the command with the demo's line and a new prompt.
    const out = data.replace(/\r/g, `\r\n\x1b]133;C\x07${SHELL_REPLY}\x1b]133;D;0\x07${SHELL_PROMPT}`);
    this.sink.output(host, terminal, false, out);
  }

  /** Answers `method` on `host` like moonletd; throws a DemoError when it would fail. */
  call(host: string, method: string, p: Params = {}): unknown {
    const h = this.world[host];
    if (!h) throw new DemoError("no_host", `No host ${host}`);
    const session = () => this.sessionAt(h, p.path as string);
    switch (method) {
      case "daemon.info":
        return { version: "0.2.4", home: "/Users/demo" };
      case "presence.active":
      case "terminal.detach":
      case "terminal.resize":
      case "chat.send_now":
      case "chat.unqueue":
      case "chat.stop_agent":
      case "git.apply_patch":
      case "git.revert":
      case "git.push":
      case "git.pull_base":
      case "job.stop":
      case "job.stop_all":
      case "job.run_here":
      case "section.update":
      case "terminal.read_answer":
        return true;
      case "terminal.list":
        return h.terminals;
      case "session.list":
        return h.sessions.filter((s) => !s.archived);
      case "project.list":
        return h.projects;
      case "workspace.list":
        return h.workspaces;
      case "section.list":
        return h.sections;
      case "terminal.read_requests":
      case "sync.list":
      case "exec.setups":
      case "job.stayed":
      case "gh.prs":
      case "profile.list":
        return [];
      case "chat.summaries":
        return Object.entries(h.chats).map(([id, st]) => ({ id: Number(id), state: { ...st, items: undefined } }));
      case "chat.state":
        return this.chat(h, p.id as number);
      case "chat.send":
        return this.send(host, h, p.id as number, userText(p.text as string, p.images));
      case "chat.permission":
        return this.permit(host, h, p.id as number, p.ask as string, p.decision as Decision);
      case "chat.interrupt":
        return this.interrupt(host, h, p.id as number);
      case "chat.settings":
        this.setChat(host, h, p.id as number, { ...(p.model !== undefined && { model: p.model as string }), ...(p.effort !== undefined && { effort: p.effort as string }), ...(p.mode !== undefined && { mode: p.mode as string }) });
        return true;
      case "chat.aside":
        return { text: "In the demo there is no agent to ask. On your own Mac, Claude answers side questions here without stopping its turn.", cost_usd: 0, duration_ms: 400 };
      case "git.status":
        return this.status(h, session(), (p.base as string | undefined) ?? "HEAD");
      case "git.diff":
        return h.files[session().id]?.find((f) => f.path === p.file)?.diff ?? "";
      case "git.stage":
      case "git.unstage":
        for (const f of this.filesOf(h, session(), p.files as string[])) f.staged = method === "git.stage";
        return true;
      case "git.commit":
        return this.commit(h, session(), p.message as string);
      case "git.log":
        return h.commits[session().id] ?? [];
      case "git.branches":
        return ["main", ...h.sessions.map((s) => s.branch)];
      case "git.base_status":
        return { branch: p.branch, upstream: `origin/${p.branch}`, ahead: 0, behind: 0, commits: [], checkout: null, fetch_error: null };
      case "git.unpushed":
        return { files: [], commits: 0, upstream: `origin/${session().branch}` };
      case "gh.pr_status":
        return h.prs[session().id] ?? null;
      case "gh.pr_stack":
        return h.stacks[session().id] ?? null;
      case "gh.pr_create":
        return this.openPr(h, session(), p.title as string, !!p.draft);
      case "gh.whoami":
        return "demo";
      case "gh.pr_context":
        return "";
      case "project.config":
        return { agents: {} };
      case "session.create":
        return this.create(host, h, p);
      case "session.update":
        return this.updateSession(host, h, p.id as string, p);
      case "session.archive":
        this.updateSession(host, h, p.id as string, { archived: true });
        return {};
      case "terminal.attach":
        return this.attach(host, h, p.id as number);
      case "terminal.create":
        return this.newShell(host, h, p);
      case "job.list":
        return h.jobs.filter((j) => j.session === p.session);
      case "job.output":
        return { chunks: [{ stream: 1, text: "> storefront@1.4.0 test\n> vitest run src/checkout\n\n ✓ src/checkout/total.test.ts (6 tests)\n" }], next: 1, more: false };
      case "tasks.snapshot":
        return Object.entries(h.tasks).map(([workspace, snapshot]) => ({ workspace, snapshot }));
      case "tasks.app":
        return { open: true };
      case "tasks.request":
        return this.taskRequest(host, h, p.workspace as string, p.action as TaskAction);
      case "channel.list":
        return demoRows(h.channels, (id) => this.channelAsks(h, id));
      case "channel.pinned":
        return demoPinned(h.channels, p.id as string, this.channelAsks(h, p.id as string));
      case "channel.create": {
        const c = demoMade(h.channels, p as unknown as Parameters<typeof demoMade>[1], Date.now());
        if (!c) throw new DemoError("failed", `This workspace has a channel #${channelSlug(p.name as string)} already`);
        h.channels.channels.push(c);
        this.emit(host, EV.channelChanged, { id: c.id });
        return c;
      }
      case "channel.digest":
        return demoDigest(h.channels, p.workspace as string, Date.now());
      case "channel.summary":
        return demoSummary(h.channels, p.id as string, h.team.find((t) => t.id === p.rewrite_with)?.name ?? null);
      case "channel.close":
        return this.closeChannel(host, h, p.id as string, p.summary as string);
      case "channel.reopen":
        h.channels.channels = h.channels.channels.map((c) => (c.id === p.id ? { ...c, state: "active", at: undefined } : c));
        this.emit(host, EV.channelChanged, { id: p.id });
        return null;
      case "channel.update":
        return this.updateChannel(host, h, p as { id: string; name?: string; goal?: string; teammates?: string[] });
      case "channel.read":
        return h.channels.posts
          .filter((x) => x.channel === p.id && (!p.before || x.seq < (p.before as number)) && (!p.kinds || (p.kinds as string[]).includes(x.kind)))
          .slice(-((p.limit as number | undefined) ?? 50));
      case "channel.mark_read":
        h.channels.read[p.id as string] = p.seq as number;
        this.emit(host, EV.channelChanged, { id: p.id });
        return {};
      case "channel.post":
        return this.channelPost(host, h, p.id as string, { author: { kind: "user" }, kind: "message", text: p.text as string, files: ((p.files as { sha256: string; name: string }[] | undefined) ?? []).map((f) => ({ ...f, size: this.files.get(f.sha256)?.length ?? 0 })) });
      case "channel.upload_begin":
        this.files.set(p.sha256 as string, "");
        return { upload: p.sha256, have: false };
      case "channel.upload_part":
        this.files.set(p.upload as string, this.files.get(p.upload as string) + atob(p.data as string));
        return { received: this.files.get(p.upload as string)!.length };
      case "channel.upload_finish":
        return { sha256: p.upload, size: this.files.get(p.upload as string)!.length };
      case "channel.attachment": {
        const bytes = this.files.get(p.sha256 as string) ?? "";
        return { data: btoa(bytes.slice(p.offset as number, (p.offset as number) + 4 * 1024 * 1024)), size: bytes.length };
      }
      case "channel.answer":
        return this.channelChange(host, h, p.post as string, { answer: { by: { kind: "user" }, option: p.option as string | undefined, text: p.text as string | undefined, at: Date.now() } });
      case "channel.decide":
        return this.channelChange(host, h, p.post as string, { decision: { state: p.approve ? "recorded" : "rejected", at: Date.now() } as Post["decision"] });
      case "team.list":
        return h.team;
      case "team.asks":
        return h.teamAsks;
      case "team.board_asks":
        return h.boardAsks;
      case "team.board_answer":
        h.boardAsks = h.boardAsks.filter((a) => a.id !== p.id);
        this.emit(host, EV.teamChanged, {});
        return true;
      case "team.chat":
        return { chat: this.teammate(h, p.id as string).chat ?? 0 };
      case "team.update":
        return this.updateTeammate(host, h, p as TeamPatch);
      case "team.hire":
        return this.hire(host, h, p as unknown as TeamHire);
      case "team.memory":
        return this.memory(h, p.id as string);
      case "team.memory_read":
        return { text: this.memoryText(h, p.id as string, p.path as string) };
      case "team.memory_restore":
        return this.restoreMemory(h, p.id as string, p.day as string);
      case "team.memory_write":
        return this.writeMemory(h, p.id as string, p.path as string, p.text as string, p.base as string | undefined);
      case "team.memory_search":
        return this.searchMemory(h, p.id as string, p.query as string);
      case "team.wiki":
        return this.wiki(h, this.wikiOf(h, p.workspace as string));
      case "team.wiki_read":
        return this.wikiPage(h, this.wikiOf(h, p.workspace as string), p.path as string);
      case "team.wiki_search":
        return this.searchWiki(h, this.wikiOf(h, p.workspace as string), p.query as string);
      case "team.let_go":
        this.teammate(h, p.id as string);
        h.team = h.team.filter((t) => t.id !== p.id);
        h.boardAsks = h.boardAsks.filter((a) => a.teammate !== p.id);
        this.emit(host, EV.teamChanged, {});
        return {};
      case "team.take_over": {
        const s = h.sessions.find((x) => x.id === p.id && x.teammate);
        if (!s) throw new DemoError("failed", `no teammate started ${String(p.id)}`);
        s.teammate = null;
        this.emit(host, EV.sessionsChanged, {});
        return s;
      }
      default:
        throw new DemoError("unknown_method", `unknown method: ${method}`);
    }
  }

  /** What the channel's sessions wait for the user to allow. */
  private channelAsks(h: DemoHost, channel: string): ChannelPermission[] {
    return h.sessions
      .filter((s) => s.channel === channel)
      .flatMap((s) => s.terminals.flatMap((t) => (h.chats[t]?.pending ?? []).map((ask) => ({ session: s.id, session_name: s.name, teammate: s.teammate, task: s.task?.key, terminal: t, ask }))));
  }

  private updateChannel(host: string, h: DemoHost, p: { id: string; name?: string; goal?: string; teammates?: string[] }) {
    const had = h.channels.channels.find((c) => c.id === p.id);
    if (!had) throw new DemoError("failed", `no channel ${p.id}`);
    const slug = p.name === undefined ? had.slug : channelSlug(p.name);
    if (h.channels.channels.some((c) => c !== had && c.workspace === had.workspace && c.slug === slug)) throw new DemoError("failed", `This workspace has a channel #${slug} already`);
    const c = { ...had, slug, name: p.name ?? had.name, goal: p.goal ?? had.goal, teammates: p.teammates ?? had.teammates };
    h.channels.channels = h.channels.channels.map((x) => (x === had ? c : x));
    for (const id of had.teammates.filter((t) => !c.teammates.includes(t))) {
      this.channelPost(host, h, c.id, { author: { kind: "moonlet" }, kind: "system", text: `${h.team.find((t) => t.id === id)?.name ?? "A teammate"} left the channel.` });
    }
    this.emit(host, EV.channelChanged, { id: p.id });
    return c;
  }

  private closeChannel(host: string, h: DemoHost, id: string, summary: string) {
    const had = h.channels.channels.find((c) => c.id === id)!;
    const folders = had.projects.length ? had.projects.flatMap((pid) => h.projects.find((x) => x.id === pid)?.name ?? []).map((name) => `projects/${name}`) : ["team"];
    const pages = folders.map((folder) => {
      // Its own page from an earlier close, or one nobody has, as the daemon picks.
      const free = (path: string) => had.summary_pages?.includes(path) || !(h.wiki[had.workspace] ?? []).some((w) => w.path === path);
      let path = `${folder}/${had.slug}.md`;
      for (let n = 2; !free(path); n++) path = `${folder}/${had.slug}-${n}.md`;
      return path;
    });
    const channel = { ...had, state: "archived" as const, at: Date.now(), summary_pages: pages };
    h.channels.channels = h.channels.channels.map((c) => (c.id === id ? channel : c));
    const kept = (h.wiki[channel.workspace] ?? []).filter((w) => !pages.includes(w.path));
    h.wiki[channel.workspace] = [...kept, ...pages.map((path) => ({ path, text: summary, changed: Date.now() }))];
    this.emit(host, EV.channelChanged, { id });
    return { channel, pages, skipped: [] };
  }

  /** The bytes of files attached in the demo, by hash. */
  private files = new Map<string, string>();

  private channelPost(host: string, h: DemoHost, id: string, said: Pick<Post, "author" | "kind" | "text" | "files">): Post {
    const c = h.channels.channels.find((x) => x.id === id);
    if (!c) throw new DemoError("failed", `no channel ${id}`);
    c.last_seq++;
    const post: Post = { id: `demo-said-${++this.ids}`, channel: id, seq: c.last_seq, ...said, at: Date.now() };
    h.channels.posts = [...h.channels.posts, post];
    this.emit(host, EV.channelPost, { post });
    return post;
  }

  private channelChange(host: string, h: DemoHost, id: string, change: Partial<Post>): Post {
    const had = h.channels.posts.find((x) => x.id === id);
    if (!had) throw new DemoError("failed", `no post ${id}`);
    const post = { ...had, ...change };
    h.channels.posts = h.channels.posts.map((x) => (x.id === id ? post : x));
    this.emit(host, EV.channelPost, { post });
    return post;
  }

  private teammate(h: DemoHost, id: string): Teammate {
    const t = h.team.find((x) => x.id === id);
    if (!t) throw new DemoError("failed", `no teammate ${id}`);
    return t;
  }

  private updateTeammate(host: string, h: DemoHost, patch: TeamPatch): Teammate {
    const { raise_today, ...rest } = patch;
    const next = { ...this.teammate(h, patch.id), ...rest, ...(raise_today !== undefined && { limit_today: raise_today, at_limit: false }) };
    h.team = h.team.map((t) => (t.id === next.id ? next : t));
    this.emit(host, EV.teamChanged, {});
    return next;
  }

  private hire(host: string, h: DemoHost, req: TeamHire): Teammate {
    const made: Teammate = { id: `demo-teammate-${++this.ids}`, workspace: req.workspace, name: req.name, role: req.role, instructions: req.instructions ?? "", color: req.color ?? nextColor(h.team.length), project_ids: req.project_ids ?? [], all_projects: req.all_projects ?? true, paused: false, max_sessions: 4, spend_per_day: 20, limit_today: 20, hired_at: Date.now() };
    h.team = [...h.team, made];
    h.memory[made.id] = { files: { "MEMORY.md": "", "TEAM.md": "" }, night: null, before: null };
    this.emit(host, EV.teamChanged, {});
    return made;
  }

  private memory(h: DemoHost, id: string): MemoryOverview {
    const m = h.memory[this.teammate(h, id).id] ?? { files: {}, night: null, before: null };
    const file = (path: string, limit?: number): MemoryFile => ({ path, chars: charCount(m.files[path] ?? ""), ...(limit && { limit }) });
    const under = (dir: string) =>
      Object.keys(m.files)
        .filter((path) => path.startsWith(dir))
        .sort()
        .reverse()
        .map((path) => file(path));
    return { files: [file("MEMORY.md", MEMORY_LIMIT), file("TEAM.md", MEMORY_LIMIT)], logs: under("log/"), notes: under("notes/"), nights: m.night ? [m.night] : [], last_night: m.before };
  }

  private memoryText(h: DemoHost, id: string, path: string): string {
    const text = h.memory[this.teammate(h, id).id]?.files[path];
    if (text === undefined) throw new DemoError("failed", `${path} is no memory file`);
    return text;
  }

  private restoreMemory(h: DemoHost, id: string, day: string): MemoryOverview {
    const m = h.memory[this.teammate(h, id).id];
    if (!m || m.night !== day || m.before === null) throw new DemoError("failed", `no night ${day}`);
    m.files["MEMORY.md"] = m.before;
    m.night = null;
    m.before = null;
    return this.memory(h, id);
  }

  /** As the daemon: with `base`, a file that holds anything else now is left as it is (X133). */
  private writeMemory(h: DemoHost, id: string, path: string, text: string, base?: string): MemoryOverview {
    const m = h.memory[this.teammate(h, id).id];
    if (!m || !editable(path)) throw new DemoError("failed", `${path} is not edited here`);
    if (!fits(text)) throw new DemoError("failed", `${charCount(text)} characters; ${MEMORY_LIMIT} at most`);
    if (base !== undefined && (m.files[path] ?? "") !== base) throw new DemoError("stale", `${path} changed since it was read`);
    m.files[path] = text;
    return this.memory(h, id);
  }

  private searchMemory(h: DemoHost, id: string, query: string): MemoryHit[] {
    const q = query.trim().toLowerCase();
    const files = h.memory[this.teammate(h, id).id]?.files ?? {};
    if (!q) return [];
    return Object.entries(files).flatMap(([path, text]) => text.split("\n").flatMap((line, i) => (line.toLowerCase().includes(q) ? [{ path, line: i + 1, text: line.trim() }] : [])));
  }

  /** `workspace` when the demo Mac has it; the daemon refuses any other. */
  private wikiOf(h: DemoHost, workspace: string): string {
    if (!h.workspaces.some((w) => w.id === workspace)) throw new DemoError("not_found", "No such workspace.");
    return workspace;
  }

  private wiki(h: DemoHost, workspace: string): WikiList {
    const pages = (h.wiki[workspace] ?? []).map((w) => {
      const [group, project] = w.path === "index.md" ? ["index" as const] : w.path.startsWith("team/") ? ["team" as const] : ["project" as const, w.path.split("/")[1]];
      const title = /^# (.+)$/m.exec(w.text)?.[1] ?? w.path;
      return { path: w.path, group, ...(project && { project }), title, changed: w.changed, ...(w.permanent && { permanent: true }), latest: { host: "Demo Mac", at: w.changed }, ...(w.two_hosts && { two_hosts: w.two_hosts }) };
    });
    const copies = (h.wikiCopies[workspace] ?? []).map(({ text: _, ...copy }) => copy);
    const bad = h.wikiBadNames[workspace] ?? [];
    return { available: true, pages, more: false, ...(copies.length && { set_aside: copies }), ...(bad.length && { bad_names: bad }) };
  }

  private wikiPage(h: DemoHost, workspace: string, path: string): WikiText {
    const copy = h.wikiCopies[workspace]?.find((c) => `conflicts/${c.id}.md` === path);
    const w = copy ? { text: copy.text, changed: copy.at } : h.wiki[workspace]?.find((x) => x.path === path);
    if (!w) throw new DemoError("failed", `${path} is no wiki page`);
    return { text: w.text, changed: w.changed, cut: false };
  }

  /** Up to 3 lines a page, as the daemon finds them; `more` when a page had more. */
  private searchWiki(h: DemoHost, workspace: string, query: string): WikiHits {
    const q = query.trim().toLowerCase();
    const pages = !q ? [] : (h.wiki[workspace] ?? []).map((w) => w.text.split("\n").flatMap((line, i) => (line.toLowerCase().includes(q) ? [{ path: w.path, line: i + 1, text: line.trim() }] : [])));
    return { hits: pages.flatMap((found) => found.slice(0, 3)), more: pages.some((found) => found.length > 3) };
  }

  private emit(host: string, name: string, data: unknown) {
    this.sink.event({ host, name, data });
  }

  private sessionAt(h: DemoHost, path: string): Session {
    const s = h.sessions.find((x) => x.path === path) ?? h.sessions.find((x) => path?.startsWith(x.path));
    if (!s) throw new DemoError("not_found", `No session at ${path}`);
    return s;
  }

  private chat(h: DemoHost, id: number): ChatState {
    const st = h.chats[id];
    if (!st) throw new DemoError("not_found", `No chat ${id}`);
    return st;
  }

  private setChat(host: string, h: DemoHost, id: number, patch: Partial<ChatState>) {
    const st = { ...this.chat(h, id), ...patch };
    h.chats[id] = st;
    this.emit(host, EV.chatState, { id, state: st });
  }

  private addItem(host: string, h: DemoHost, id: number, item: Omit<ChatItem, "id" | "ts">, patch: Partial<ChatState> = {}) {
    const full: ChatItem = { id: `demo-live-${++this.items}`, ts: Date.now(), ...item };
    const st = this.chat(h, id);
    h.chats[id] = { ...st, items: [...st.items, full] };
    this.emit(host, EV.chatItem, { id, item: full });
    this.setChat(host, h, id, patch);
  }

  /** Replaces the last item with `id`'s, as a tool's update does. */
  private replaceItem(host: string, h: DemoHost, id: number, item: ChatItem, patch: Partial<ChatState> = {}) {
    const st = this.chat(h, id);
    h.chats[id] = { ...st, items: st.items.map((x) => (x.id === item.id ? item : x)) };
    this.emit(host, EV.chatItem, { id, item });
    this.setChat(host, h, id, patch);
  }

  private setAgent(host: string, h: DemoHost, id: number, agent_state: TerminalInfo["agent_state"], agent_message?: string) {
    const t = h.terminals.find((x) => x.id === id);
    if (!t) return;
    const next = { ...t, agent_state, agent_message, last_output_at: Date.now() };
    h.terminals = h.terminals.map((x) => (x.id === id ? next : x));
    this.emit(host, EV.terminalUpdated, next);
  }

  private send(host: string, h: DemoHost, id: number, text: string) {
    this.addItem(host, h, id, { kind: "user", text }, { status: "working", turn_started_at: Date.now() });
    this.setAgent(host, h, id, "working");
    setTimeout(() => {
      // The turn ends: a tool still running then finishes.
      for (const x of this.chat(h, id).items) if (x.tool?.status === "running") this.replaceItem(host, h, id, { ...x, tool: { ...x.tool, status: "ok", output: x.tool.output ?? "Done" } });
      const started = this.chat(h, id).turn_started_at ?? Date.now();
      this.addItem(host, h, id, { kind: "assistant", text: DEMO_REPLY, turn: { started_at: started, ended_at: Date.now() } }, { status: "idle", turn_started_at: null });
      this.setAgent(host, h, id, "idle");
    }, 1_500);
    return true;
  }

  private permit(host: string, h: DemoHost, id: number, askId: string, decision: Decision) {
    const st = this.chat(h, id);
    const ask = st.pending.find((a) => a.id === askId);
    if (!ask) throw new DemoError("not_found", "That request was already answered.");
    const pending = st.pending.filter((a) => a.id !== askId);
    const said =
      ask.id === "demo-ask-migrate"
        ? { denied: "Okay, staging stays as it is. Tell me when I may run the migration.", output: "Applied 0042_task_title_index in 38s", done: "The title index is on staging." }
        : { denied: "Okay, I won't add the package. Tell me how you'd like the switch built instead.", output: "Packages: +2\n+ @radix-ui/react-switch 1.2.5\nDone in 1.8s", done: "Added `@radix-ui/react-switch`. Settings › Appearance now has a Dark mode switch, saved with the other settings." };
    // The channel of its session waits for the user no more.
    const channel = h.sessions.find((x) => x.terminals.includes(id))?.channel;
    h.chats[id] = { ...st, pending };
    if (channel) this.emit(host, EV.channelChanged, { id: channel });
    if (decision === "deny") {
      this.addItem(host, h, id, { kind: "assistant", text: said.denied }, { pending, status: "idle", turn_started_at: null });
      this.setAgent(host, h, id, "idle");
      return true;
    }
    const running: ChatItem = { id: `demo-live-${++this.items}`, kind: "tool", text: "", ts: Date.now(), tool: { name: ask.tool, summary: ask.summary, input: ask.input, status: "running" } };
    h.chats[id] = { ...st, pending, items: [...st.items, running] };
    this.emit(host, EV.chatItem, { id, item: running });
    this.setChat(host, h, id, { status: "working" });
    this.setAgent(host, h, id, "working", `Running ${ask.summary}`);
    setTimeout(() => {
      this.replaceItem(host, h, id, { ...running, tool: { ...running.tool!, status: "ok", output: said.output } });
      setTimeout(() => {
        const started = this.chat(h, id).turn_started_at ?? Date.now();
        this.addItem(
          host,
          h,
          id,
          { kind: "assistant", text: said.done, turn: { started_at: started, ended_at: Date.now() } },
          { status: "done", turn_started_at: null },
        );
        this.setAgent(host, h, id, "done");
      }, 1_000);
    }, 1_200);
    return true;
  }

  private interrupt(host: string, h: DemoHost, id: number) {
    const st = this.chat(h, id);
    const items = st.items.map((x) => (x.tool?.status === "running" ? { ...x, tool: { ...x.tool, status: "error" as const, output: "Interrupted" } } : x));
    h.chats[id] = { ...st, items };
    this.addItem(host, h, id, { kind: "system", text: "Interrupted" }, { status: "idle", turn_started_at: null });
    this.setAgent(host, h, id, "idle");
    return true;
  }

  private filesOf(h: DemoHost, s: Session, paths: string[]): DemoFile[] {
    return (h.files[s.id] ?? []).filter((f) => paths.includes(f.path));
  }

  private status(h: DemoHost, s: Session, against: string): GitStatus {
    const files: FileChange[] = (h.files[s.id] ?? []).map((f) => ({
      path: f.path,
      status: f.status,
      staged: f.staged,
      unstaged: !f.staged,
      binary: false,
      ...counts(f.diff),
    }));
    return {
      branch: s.branch,
      head: "9f4c2e1",
      upstream: `origin/${s.branch}`,
      ahead: 0,
      behind: 0,
      against,
      files,
      additions: files.reduce((n, f) => n + f.additions, 0),
      deletions: files.reduce((n, f) => n + f.deletions, 0),
    };
  }

  private commit(h: DemoHost, s: Session, message: string) {
    const staged = (h.files[s.id] ?? []).filter((f) => f.staged);
    if (!staged.length) throw new DemoError("failed", "Nothing staged to commit.");
    h.files[s.id] = (h.files[s.id] ?? []).filter((f) => !f.staged);
    h.commits[s.id] = [{ sha: Math.random().toString(16).slice(2, 9), subject: message.split("\n")[0], author: "You", time: Date.now() }, ...(h.commits[s.id] ?? [])];
    return true;
  }

  private openPr(h: DemoHost, s: Session, title: string, draft: boolean) {
    const pr = { number: 140, url: "https://github.com/acme/storefront/pull/140", state: "OPEN", title, checks: [{ name: "test", status: "in_progress", conclusion: null, url: null }], review_decision: null, draft };
    h.prs[s.id] = pr;
    s.pr = pr.number;
    return pr;
  }

  private create(host: string, h: DemoHost, p: Params): Session {
    const project = h.projects.find((x) => x.id === p.project_id);
    if (!project) throw new DemoError("not_found", "No such project.");
    const id = `demo-${++this.ids}`;
    const prompt = typeof p.prompt === "string" ? p.prompt.trim() : "";
    // Named after its prompt's first line when the phone gives no name, as the Mac does.
    const name = (p.name as string) || prompt.split("\n")[0].slice(0, 60) || "New session";
    const s: Session = {
      id,
      project_id: project.id,
      name,
      branch: (p.branch as string) || `moonlet/${id}`,
      base: project.base_branch,
      path: `/Users/demo/.moonlet/worktrees/${project.name}/${id}`,
      agent: (p.agent as string) ?? "claude",
      archived: false,
      created_at: Date.now(),
      workspace_id: (p.workspace_id as string) ?? h.workspaces[0]?.id,
      terminals: [this.ids],
      layout: null,
    };
    const term: TerminalInfo = { id: this.ids, kind: "agent", title: "Claude", cwd: s.path, command: ["claude"], session_id: id, agent: "claude", agent_state: "idle", cols: 80, rows: 32, pid: 5000 + this.ids, created_at: Date.now(), last_output_at: Date.now(), chat: true };
    h.sessions = [...h.sessions, s];
    h.terminals = [...h.terminals, term];
    h.chats[term.id] = chatState([], "idle", [], { cost_usd: 0, input_tokens: 0, output_tokens: 0 });
    h.files[id] = [];
    this.emit(host, EV.sessionsChanged, {});
    this.emit(host, EV.terminalCreated, term);
    const first = userText(prompt, p.images);
    if (first) this.send(host, h, term.id, first);
    return s;
  }

  private updateSession(host: string, h: DemoHost, id: string, patch: Partial<Session>) {
    const s = h.sessions.find((x) => x.id === id);
    if (!s) throw new DemoError("not_found", "No such session.");
    const { id: _id, ...rest } = patch as Partial<Session> & { id?: string };
    Object.assign(s, rest);
    this.emit(host, EV.sessionsChanged, {});
    return s;
  }

  private attach(host: string, h: DemoHost, id: number) {
    const info = h.terminals.find((t) => t.id === id);
    if (!info) throw new DemoError("not_found", `No terminal ${id}`);
    this.sink.output(host, id, true, h.screens[id] ?? "");
    return { info };
  }

  private newShell(host: string, h: DemoHost, p: Params): TerminalInfo {
    const s = h.sessions.find((x) => x.id === p.session_id);
    const id = ++this.ids;
    const t: TerminalInfo = { id, kind: "shell", title: "zsh", cwd: (p.cwd as string) ?? "/Users/demo", command: ["/bin/zsh"], session_id: s?.id, agent_state: "idle", cols: 100, rows: 30, pid: 5000 + id, created_at: Date.now(), last_output_at: Date.now(), prompt: true };
    h.terminals = [...h.terminals, t];
    if (s) s.terminals = [...s.terminals, id];
    h.screens[id] = SHELL_PROMPT;
    this.emit(host, EV.terminalCreated, t);
    return t;
  }

  private taskRequest(host: string, h: DemoHost, workspace: string, action: TaskAction): unknown {
    const snap = h.tasks[workspace];
    if (!snap) throw new DemoError("not_found", "No board in this workspace.");
    if (action.kind === "move") {
      const tasks = snap.tasks.map((t) => (taskId(t) === action.task ? { ...withStatus(t, action.status ?? "", action.column), updatedMs: Date.now() } : t));
      h.tasks[workspace] = { ...snap, tasks };
      this.emit(host, EV.tasksChanged, { workspace, snapshot: h.tasks[workspace] });
      return true;
    }
    if (action.kind === "comments") return { comments: [], more: false };
    return true;
  }
}

/** A user message as the Mac shows it: its text, then a line for each image (X40). */
function userText(text: string, images: unknown): string {
  const names = Array.isArray(images) ? images.map((i: { name?: string }) => `[image: ${i?.name ?? "image"}]`) : [];
  return [...(text ? [text] : []), ...names].join("\n");
}
