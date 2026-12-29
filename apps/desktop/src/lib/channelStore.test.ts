import { describe, expect, it, vi } from "vitest";
import { openAttachedFile, rpc } from "./daemon";
import { errorToast, toast } from "./store";
import { answerPermission, answerPost, channelBoxes, channelPageShown, channelsOf, inviteTeammate, membersOf, createChannel, decidePost, loadChannels, loadEarlier, markChannelRead, openAttachment, openChannel, openInbox, pinnedOf, postsOf, renameChannel, sendBox, sendPost, setGoal, setPauseAfter, startChannels, useChannels, waitingOf } from "./channelStore";

/** What the daemon answers, by method. */
const answers = vi.hoisted(() => ({}) as Record<string, (params: unknown) => unknown>);
/** The handler the store gave for daemon events. */
const events = vi.hoisted(() => ({ handler: null as null | ((e: { host: string; name: string; data: unknown }) => void) }));

vi.mock("./daemon", () => ({
  openAttachedFile: vi.fn(),
  rpc: vi.fn((_host: string, method: string, params: unknown) => {
    const answer = answers[method];
    return answer ? Promise.resolve().then(() => answer(params)) : Promise.reject(new Error(`no ${method}`));
  }),
  onDaemonEvent: (f: (e: { host: string; name: string; data: unknown }) => void) => {
    events.handler = f;
    return Promise.resolve(() => {});
  },
}));
const app = vi.hoisted(() => ({
  hosts: {} as Record<string, { id: string; status: string }>,
  listeners: [] as ((s: unknown, p: unknown) => void)[],
  shown: { showArtifacts: false, showHistory: false } as Record<string, unknown>,
}));
vi.mock("./store", () => ({
  toast: vi.fn(),
  errorToast: vi.fn(),
  useStore: {
    getState: () => ({ hosts: app.hosts }),
    setState: (patch: Record<string, unknown>) => void Object.assign(app.shown, patch),
    subscribe: (cb: (s: unknown, p: unknown) => void) => {
      app.listeners.push(cb);
      return () => {};
    },
  },
}));

/** The team pages as the team store holds them. */
const team = vi.hoisted(() => ({
  state: { open: null as unknown, overview: null as unknown, wiki: null as unknown },
  listeners: [] as ((s: unknown, p: unknown) => void)[],
}));
vi.mock("./teamStore", () => ({
  useTeam: {
    getState: () => team.state,
    setState: (patch: Partial<typeof team.state>) => {
      const prev = team.state;
      team.state = { ...team.state, ...patch };
      for (const f of team.listeners) f(team.state, prev);
    },
    subscribe: (cb: (s: unknown, p: unknown) => void) => {
      team.listeners.push(cb);
      return () => {};
    },
  },
}));

const settle = () => new Promise((r) => setTimeout(r, 0));
const row = (id: string, slug: string) => ({ id, workspace: "d9a5ed8a3914", name: slug, slug, projects: ["7e887a1546bc"], goal: "", teammates: [], created_by: { kind: "user" }, created_at: 1, state: "active", last_seq: 0, run_from: 0, needs_you: false, unread: 0 });

describe("the channels the app keeps (X146)", () => {
  it("loads a host's channels, and again when one changes", async () => {
    answers["channel.list"] = () => [row("c1", "board-search")];
    app.hosts = { local: { id: "local", status: "connected" } };
    startChannels();
    await settle();
    expect(channelsOf(useChannels.getState(), "local").map((c) => c.slug)).toEqual(["board-search"]);

    answers["channel.list"] = () => [row("c1", "board-search"), row("c2", "wiki-sync")];
    events.handler!({ host: "local", name: "channel.changed", data: { workspace: "d9a5ed8a3914", id: "c2" } });
    await settle();
    expect(channelsOf(useChannels.getState(), "local").map((c) => c.slug)).toEqual(["board-search", "wiki-sync"]);
  });

  it("a daemon from before channels has none", async () => {
    delete answers["channel.list"];
    events.handler!({ host: "mini", name: "channel.changed", data: {} });
    await settle();
    expect(channelsOf(useChannels.getState(), "mini")).toEqual([]);
  });

  it("renames through channel.update, and a refusal shows as a toast", async () => {
    const sent: unknown[] = [];
    answers["channel.update"] = (params) => {
      sent.push(params);
      throw new Error("#wiki-sync already exists");
    };
    await renameChannel("local", "c1", "  wiki sync ");
    expect(sent).toEqual([{ id: "c1", name: "wiki sync" }]);
    expect(vi.mocked(errorToast)).toHaveBeenCalledWith(new Error("#wiki-sync already exists"));
    // An empty name sends nothing.
    await renameChannel("local", "c1", "   ");
    expect(vi.mocked(rpc).mock.calls.filter((c) => c[1] === "channel.update")).toHaveLength(1);
  });

  it("sets how many replies pause a channel", async () => {
    const sent: unknown[] = [];
    answers["channel.update"] = (params) => sent.push(params);
    await setPauseAfter("local", "c1", 0);
    expect(sent).toEqual([{ id: "c1", pause_after: 0 }]);
  });

  it("keeps the last of two quick picks, though the host is slower with the first", async () => {
    let kept = 12;
    let answerFirst = () => {};
    const first = new Promise<void>((r) => (answerFirst = r));
    answers["channel.update"] = async (params) => {
      const { pause_after } = params as { pause_after: number };
      if (pause_after === 30) await first;
      kept = pause_after;
    };
    const picks = [setPauseAfter("local", "c1", 30), setPauseAfter("local", "c1", 0)];
    await settle();
    answerFirst();
    await Promise.all(picks);
    expect(kept).toBe(0);
  });

  it("marks a channel read up to its last post", async () => {
    const sent: unknown[] = [];
    answers["channel.mark_read"] = (params) => sent.push(params);
    await markChannelRead("local", { id: "c1", last_seq: 14 });
    expect(sent).toEqual([{ id: "c1", seq: 14 }]);
  });

  it("opening a channel shows its posts in place of a team page; a session or a team page then leaves it", async () => {
    const post = (seq: number) => ({ id: `p${seq}`, channel: "c1", seq, author: { kind: "user" }, kind: "message", text: `post ${seq}`, at: seq });
    answers["channel.read"] = (params) => ((params as { id: string }).id === "c1" ? [post(1), post(2)] : []);
    team.state = { open: { host: "local", id: "t1" }, overview: null, wiki: null };
    await openChannel("local", "c1");
    expect(useChannels.getState().open).toEqual({ host: "local", id: "c1" });
    expect(team.state.open).toBeNull();
    expect(postsOf(useChannels.getState(), "local", "c1").map((p) => p.seq)).toEqual([1, 2]);

    // A post the daemon tells of joins the open channel's feed.
    events.handler!({ host: "local", name: "channel.post", data: { post: post(3) } });
    await settle();
    expect(postsOf(useChannels.getState(), "local", "c1").map((p) => p.seq)).toEqual([1, 2, 3]);

    // Opening a session leaves the channel.
    for (const f of app.listeners) f({ hosts: app.hosts, selected: "s1" }, { hosts: app.hosts, selected: null });
    expect(useChannels.getState().open).toBeNull();
    // So does a teammate's page.
    await openChannel("local", "c1");
    team.state.open = null;
    (await import("./teamStore")).useTeam.setState({ open: { host: "local", id: "t1" } });
    expect(useChannels.getState().open).toBeNull();
  });

  it("sends a message, an answer and a decision", async () => {
    const sent: [string, unknown][] = [];
    for (const m of ["channel.post", "channel.answer", "channel.decide"]) answers[m] = (params) => sent.push([m, params]);
    expect(await sendPost("local", "c1", "  @Bob build it \n")).toBe(true);
    expect(await sendPost("local", "c1", "   ")).toBe(false);
    // A file alone is a post.
    expect(await sendPost("local", "c1", " ", [{ sha256: "ab12", name: "notes.md" }])).toBe(true);
    // To a teammate at work: it stops what runs, or is asked aside (X150).
    expect(await sendPost("local", "c1", "@Bob stop", [], "now")).toBe(true);
    expect(await sendPost("local", "c1", "@Bob which port?", [], "aside")).toBe(true);
    await answerPost("local", "c1", "p7", { option: "Keep history in git" });
    await answerPost("local", "c1", "p8", { text: " Staging is up. " });
    await decidePost("local", "c1", "p9", false);
    expect(sent).toEqual([
      ["channel.post", { id: "c1", text: "@Bob build it" }],
      ["channel.post", { id: "c1", text: "", files: [{ sha256: "ab12", name: "notes.md" }] }],
      ["channel.post", { id: "c1", text: "@Bob stop", delivery: "now" }],
      ["channel.post", { id: "c1", text: "@Bob which port?", delivery: "aside" }],
      ["channel.answer", { id: "c1", post: "p7", option: "Keep history in git" }],
      ["channel.answer", { id: "c1", post: "p8", text: "Staging is up." }],
      ["channel.decide", { id: "c1", post: "p9", approve: false }],
    ]);
    // A refused post keeps the text: it says it was not sent.
    answers["channel.post"] = () => {
      throw new Error("#board-search is archived");
    };
    expect(await sendPost("local", "c1", "hello")).toBe(false);
  });

  it("keeps the open channel's pinned state, and edits its goal", async () => {
    let goal = "Filter board search.";
    answers["channel.read"] = () => [];
    answers["channel.pinned"] = () => ({ goal, task: null, decisions: [], open: [] });
    answers["channel.update"] = (params) => {
      goal = (params as { goal: string }).goal;
      return {};
    };
    await openChannel("local", "c1");
    await settle();
    expect(pinnedOf(useChannels.getState(), "local", "c1")?.goal).toBe("Filter board search.");
    await setGoal("local", "c1", "  Find tasks by key.  ");
    // The daemon tells the channel changed; the open channel's pinned state loads again.
    events.handler!({ host: "local", name: "channel.changed", data: { workspace: "d9a5ed8a3914", id: "c1" } });
    await settle();
    expect(pinnedOf(useChannels.getState(), "local", "c1")?.goal).toBe("Find tasks by key.");
  });

  it("creates a channel and opens it; a refusal leaves the dialog open", async () => {
    const params = { workspace: "d9a5ed8a3914", name: "Board search", projects: ["7e887a1546bc"], goal: "", teammates: [], task: null };
    answers["channel.create"] = (p) => ({ ...row("c7", "board-search"), sent: p });
    answers["channel.read"] = () => [];
    expect(await createChannel("local", params)).toBe(true);
    expect(useChannels.getState().open).toEqual({ host: "local", id: "c7" });
    answers["channel.create"] = () => {
      throw new Error("#board-search already exists");
    };
    expect(await createChannel("local", params)).toBe(false);
    expect(vi.mocked(errorToast)).toHaveBeenCalledWith(new Error("#board-search already exists"));
  });

  it("opens an attachment once all its parts are here, and says when it is only shown", async () => {
    const parts: Record<number, string> = { 0: btoa("Hel"), 3: btoa("lo") };
    answers["channel.attachment"] = (params) => ({ data: parts[(params as { offset: number }).offset], size: 5 });
    vi.mocked(openAttachedFile).mockResolvedValueOnce("opened").mockResolvedValueOnce("shown");
    vi.mocked(toast).mockClear();
    await openAttachment("local", "c1", { sha256: "abc", name: "notes.md", size: 5 });
    expect(vi.mocked(openAttachedFile).mock.calls[0]).toEqual(["notes.md", "abc", [btoa("Hel"), btoa("lo")]]);
    expect(vi.mocked(toast)).not.toHaveBeenCalled();
    await openAttachment("local", "c1", { sha256: "abc", name: "setup.sh", size: 5 });
    expect(vi.mocked(toast)).toHaveBeenCalledWith("moonlet does not open files like setup.sh: it is in Finder.");
    // One that stops coming opens nothing.
    answers["channel.attachment"] = () => ({ data: "", size: 5 });
    vi.mocked(errorToast).mockClear();
    await openAttachment("local", "c1", { sha256: "abc", name: "notes.md", size: 5 });
    expect(vi.mocked(errorToast)).toHaveBeenCalledWith(new Error("notes.md did not arrive whole"));
    expect(vi.mocked(openAttachedFile)).toHaveBeenCalledTimes(2);
  });

  it("answers what a channel's session asks to use in the session's own chat", async () => {
    const said: unknown[] = [];
    answers["chat.permission"] = (params) => void said.push(params);
    await answerPermission("local", 7, "b1", true);
    await answerPermission("local", 7, "b2", false);
    expect(said).toEqual([
      { id: 7, ask: "b1", decision: "allow" },
      { id: 7, ask: "b2", decision: "deny" },
    ]);
  });

  it("reads the posts of the channels that need the user, and the Inbox's digest", async () => {
    const asked: string[] = [];
    answers["channel.list"] = () => [{ ...row("c7", "team-wiki"), needs_you: true }, row("c8", "wiki-sync")];
    answers["channel.read"] = (params) => {
      asked.push((params as { id: string }).id);
      return [{ id: "p1", channel: "c7", seq: 1, author: { kind: "teammate", id: "bob" }, kind: "ask", text: "Keep history?", at: 5 }];
    };
    answers["channel.digest"] = () => ({ workspace: "d9a5ed8a3914", day: "2026-12-21", at: 9, lines: [] });
    await loadChannels("inbox-host");
    await settle();
    expect(asked).toEqual(["c7"]);
    expect(waitingOf(useChannels.getState(), "inbox-host", "c7").map((p) => p.text)).toEqual(["Keep history?"]);
    await openInbox("inbox-host", "d9a5ed8a3914");
    expect(useChannels.getState().inbox).toEqual({ host: "inbox-host", workspace: "d9a5ed8a3914" });
    expect(useChannels.getState().digests["inbox-host:d9a5ed8a3914"]).toEqual({ workspace: "d9a5ed8a3914", day: "2026-12-21", at: 9, lines: [] });
    // Opening a channel leaves the Inbox.
    answers["channel.pinned"] = () => ({ goal: "", task: null, decisions: [], open: [] });
    await openChannel("inbox-host", "c7");
    expect(useChannels.getState().inbox).toBeNull();
  });

  /** A daemon whose channel `c1` has `n` posts, the first a proposed Decision. */
  const busy = (n: { posts: number }) => {
    const post = (seq: number) => ({ id: `p${seq}`, channel: "c1", seq, author: { kind: "teammate", id: "bob" }, kind: seq === 1 ? "decision" : "message", text: `post ${seq}`, at: seq, ...(seq === 1 && { decision: { state: "proposed" } }) });
    answers["channel.list"] = () => [{ ...row("c1", "board-search"), needs_you: true }];
    answers["channel.pinned"] = () => ({ goal: "", task: null, decisions: [], open: [] });
    answers["channel.mark_read"] = () => ({});
    answers["channel.read"] = (params) => {
      const p = params as { before?: number; limit: number; kinds?: string[] };
      return Array.from({ length: n.posts }, (_, i) => post(i + 1)).filter((x) => (!p.before || x.seq < p.before) && (!p.kinds || p.kinds.includes(x.kind))).slice(-p.limit);
    };
  };

  it("reads a channel's earlier posts, and finds what waits however long ago it was posted", async () => {
    busy({ posts: 150 });
    await loadChannels("busy-host");
    await settle();
    expect(waitingOf(useChannels.getState(), "busy-host", "c1").map((p) => p.text)).toEqual(["post 1"]);
    await openChannel("busy-host", "c1");
    const seqs = () => postsOf(useChannels.getState(), "busy-host", "c1").map((p) => p.seq);
    expect([seqs()[0], seqs().length]).toEqual([51, 100]);
    await loadEarlier("busy-host", "c1");
    expect([seqs()[0], seqs().at(-1), seqs().length]).toEqual([1, 150, 150]);
  });

  it("asks a host only for what still waits, and forgets what was settled while it was away", async () => {
    const ask = (over: object) => ({ id: "p1", channel: "c1", seq: 1, author: { kind: "teammate", id: "bob" }, kind: "ask", text: "Keep history?", at: 5, ...over });
    let needs_you = true;
    let waits = [ask({})];
    answers["channel.list"] = () => [{ ...row("c1", "board-search"), needs_you }];
    answers["channel.read"] = (params) => ((params as { waiting?: boolean }).waiting ? waits : []);
    await loadChannels("settled-host");
    await settle();
    const texts = () => waitingOf(useChannels.getState(), "settled-host", "c1").map((p) => p.text);
    expect(texts()).toEqual(["Keep history?"]);
    needs_you = false;
    waits = [];
    await loadChannels("settled-host", true);
    await settle();
    expect(texts()).toEqual([]);
  });

  it("a host that comes back brings what was posted meanwhile", async () => {
    const n = { posts: 3 };
    busy(n);
    await openChannel("away-host", "c1");
    n.posts = 5;
    const at = (status: string) => ({ hosts: { "away-host": { id: "away-host", status } } });
    for (const f of app.listeners) f(at("connected"), at("connecting"));
    await settle();
    await settle();
    expect(postsOf(useChannels.getState(), "away-host", "c1").map((p) => p.seq)).toEqual([1, 2, 3, 4, 5]);
  });

  it("the open channel's tasks follow the board and its sessions", async () => {
    busy({ posts: 1 });
    await openChannel("local", "c1");
    for (const name of ["tasks.changed", "sessions.changed"]) {
      answers["channel.pinned"] = () => ({ goal: `after ${name}`, task: null, decisions: [], open: [] });
      events.handler!({ host: "local", name, data: {} });
      await settle();
      expect(pinnedOf(useChannels.getState(), "local", "c1")?.goal).toBe(`after ${name}`);
    }
  });

  it("a channel and the Inbox take the main area from Artifacts", async () => {
    busy({ posts: 1 });
    for (const show of [() => openChannel("local", "c1"), () => openInbox("local", "d9a5ed8a3914")]) {
      app.shown = { showArtifacts: true, showHistory: true };
      await show();
      expect(app.shown).toEqual({ showArtifacts: false, showHistory: false });
      expect(channelPageShown(useChannels.getState())).toBe(true);
    }
    useChannels.setState({ open: null, inbox: null });
    expect(channelPageShown(useChannels.getState())).toBe(false);
  });

  it("says whether an answer was taken, and keeps what is not sent", async () => {
    answers["channel.answer"] = () => ({});
    expect(await answerPost("local", "c1", "p7", { text: "Yes" })).toBe(true);
    answers["channel.answer"] = () => {
      throw new Error("not connected");
    };
    expect(await answerPost("local", "c1", "p7", { text: "Yes" })).toBe(false);
    answers["channel.post"] = () => {
      throw new Error("not connected");
    };
    channelBoxes.setText("local:c1", "@Bob one more");
    expect(await sendBox("local", { id: "c1", workspace: "w1" })).toBe(false);
    expect(["local:c1", "mac-mini:c1", "local:c2"].map((key) => channelBoxes.of(key).text)).toEqual(["@Bob one more", "", ""]);
    answers["channel.post"] = () => ({});
    expect(await sendBox("local", { id: "c1", workspace: "w1" })).toBe(true);
    expect(channelBoxes.of("local:c1").text).toBe("");
    // A goal the daemon refuses stays in its editor.
    answers["channel.update"] = () => {
      throw new Error("not connected");
    };
    expect(await setGoal("local", "c1", "Find tasks by key.")).toBe(false);
  });

  it("teammates checked one after the other in Invite all stay in the channel", async () => {
    let inIt = ["bob"];
    answers["channel.list"] = () => [{ id: "inv", state: "active", teammates: inIt, last_seq: 0 }];
    answers["channel.update"] = (params) => void (inIt = (params as { teammates: string[] }).teammates);
    await loadChannels("local");
    const shown = () => membersOf(useChannels.getState(), "local", "inv");
    // No answer from the daemon between the two.
    inviteTeammate("local", "inv", "noa", true);
    inviteTeammate("local", "inv", "ida", true);
    expect(shown()).toEqual(["bob", "noa", "ida"]);
    await settle();
    await settle();
    expect(inIt).toEqual(["bob", "noa", "ida"]);
    expect(shown()).toEqual(["bob", "noa", "ida"]);
    // A refused one is taken back.
    answers["channel.update"] = () => {
      throw new Error("no");
    };
    inviteTeammate("local", "inv", "bob", false);
    expect(shown()).toEqual(["noa", "ida"]);
    await settle();
    await settle();
    expect(shown()).toEqual(["bob", "noa", "ida"]);
  });
});
