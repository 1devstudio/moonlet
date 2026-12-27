import { beforeEach, describe, expect, it, vi } from "vitest";
import type { Post } from "@desktop/lib/protocol";

const rpc = vi.hoisted(() => vi.fn());
vi.mock("@desktop/lib/daemon", () => ({ rpc }));
const { channelEvent, channelOf, createChannel, loadChannels, loadEarlier, loadPinned, openPosts, postsOf, readFile, useChannelData, waitingOf } = await import("./channelData");

const post = (seq: number, over: Partial<Post> = {}): Post => ({ id: `p${seq}`, channel: "c1", seq, author: { kind: "user" }, kind: "message", text: `post ${seq}`, at: seq, ...over }) as Post;
const texts = () => postsOf(useChannelData.getState(), "mac", "c1").map((p) => p.text);

beforeEach(() => {
  rpc.mockReset();
  useChannelData.setState({ rows: {}, posts: {}, pinned: {}, waiting: {} });
});

describe("a phone's channels (X147)", () => {
  it("an old daemon has no rows, a new one its own", async () => {
    rpc.mockRejectedValueOnce(new Error("forbidden: a phone does not do that"));
    await loadChannels("mac");
    expect(useChannelData.getState().rows.mac).toBeUndefined();
    rpc.mockResolvedValueOnce([{ id: "c1" }]);
    await loadChannels("mac");
    expect(useChannelData.getState().rows.mac).toEqual([{ id: "c1" }]);
  });

  it("a post that comes while the feed loads is kept, and an answered one replaces itself", async () => {
    let answer!: (p: Post[]) => void;
    rpc.mockImplementation((_h: string, m: string) => (m === "channel.read" ? new Promise((r) => (answer = r)) : Promise.resolve([])));
    const opened = openPosts("mac", "c1");
    channelEvent("mac", "channel.post", { post: post(3) });
    answer([post(1), post(2)]);
    await opened;
    expect(texts()).toEqual(["post 1", "post 2", "post 3"]);
    channelEvent("mac", "channel.post", { post: post(2, { text: "post 2, answered" }) });
    expect(texts()).toEqual(["post 1", "post 2, answered", "post 3"]);
    // Another channel's post changes nothing here.
    channelEvent("mac", "channel.post", { post: post(4, { channel: "c2" }) });
    expect(texts()).toEqual(["post 1", "post 2, answered", "post 3"]);
  });

  it("an open channel's pinned state follows its events, another's is not read", async () => {
    let goal = "Find any task.";
    rpc.mockImplementation((_h: string, m: string) => Promise.resolve(m === "channel.pinned" ? { goal, decisions: [], open: [] } : []));
    await loadPinned("mac", "c1");
    goal = "Find any task fast.";
    channelEvent("mac", "channel.changed", { workspace: "w1", id: "c1" });
    channelEvent("mac", "channel.changed", { workspace: "w1", id: "c2" });
    await vi.waitFor(() => expect(useChannelData.getState().pinned["mac/c1"]?.goal).toBe("Find any task fast."));
    expect(useChannelData.getState().pinned["mac/c2"]).toBeUndefined();
  });

  it("a channel just made is in the list when its screen opens", async () => {
    const made = { id: "c9", slug: "search-filters" };
    rpc.mockImplementation((_h: string, m: string) => Promise.resolve(m === "channel.create" ? made : m === "channel.list" ? [made] : null));
    expect(await createChannel("mac", { workspace: "w1", name: "Search filters", projects: ["p1"], goal: "", teammates: [], task: null })).toBe("c9");
    expect(channelOf(useChannelData.getState(), "mac", "c9")?.slug).toBe("search-filters");
  });

  it("a channel just made stays in the list when the list cannot be read again", async () => {
    const made = { id: "c9", slug: "search-filters" };
    rpc.mockImplementation((_h: string, m: string) => (m === "channel.create" ? Promise.resolve(made) : Promise.resolve([{ id: "c1", slug: "board-search" }])));
    await loadChannels("mac");
    rpc.mockImplementation((_h: string, m: string) => (m === "channel.create" ? Promise.resolve(made) : Promise.reject(new Error("offline"))));
    await createChannel("mac", { workspace: "w1", name: "Search filters", projects: ["p1"], goal: "", teammates: [], task: null });
    expect(useChannelData.getState().rows.mac?.map((r) => r.slug)).toEqual(["board-search", "search-filters"]);
  });

  it("what waits in a channel is read unasked, and an answer given while the phone was offline shows", async () => {
    let text = "Keep history?";
    rpc.mockImplementation((_h: string, m: string, p: { id: string }) => Promise.resolve(m === "channel.list" ? [{ id: "c1", needs_you: true }, { id: "c2", needs_you: false }] : [post(1, { channel: p.id, text })]));
    const waits = (id: string) => waitingOf(useChannelData.getState(), "mac", id).map((p) => p.text);
    await loadChannels("mac");
    expect([waits("c1"), waits("c2")]).toEqual([["Keep history?"], []]);
    text = "Keep history? Yes.";
    await loadChannels("mac", true);
    expect(waits("c1")).toEqual(["Keep history? Yes."]);
  });

  it("earlier posts are read before the first, and what waits is found however old", async () => {
    const all = Array.from({ length: 150 }, (_, i) => post(i + 1, i === 0 ? { kind: "ask", author: { kind: "teammate", id: "bob" } } : {}));
    rpc.mockImplementation((_h: string, m: string, p: { before?: number; limit: number; kinds?: string[] }) =>
      Promise.resolve(m === "channel.list" ? [{ id: "c1", needs_you: true }] : m === "channel.read" ? all.filter((x) => (!p.before || x.seq < p.before) && (!p.kinds || p.kinds.includes(x.kind))).slice(-p.limit) : {}),
    );
    await loadChannels("mac");
    expect(waitingOf(useChannelData.getState(), "mac", "c1").map((p) => p.text)).toEqual(["post 1"]);
    await openPosts("mac", "c1");
    expect([texts()[0], texts().length]).toEqual(["post 51", 100]);
    await loadEarlier("mac", "c1");
    expect([texts()[0], texts().at(-1), texts().length]).toEqual(["post 1", "post 150", 150]);
  });

  it("a feed read again shows an answer given while the phone was offline", async () => {
    let text = "Keep history?";
    rpc.mockImplementation((_h: string, m: string) => Promise.resolve(m === "channel.read" ? [post(1, { text }), post(2)] : []));
    await openPosts("mac", "c1");
    expect(texts()).toEqual(["Keep history?", "post 2"]);
    text = "Keep history? Yes.";
    await openPosts("mac", "c1");
    expect(texts()).toEqual(["Keep history? Yes.", "post 2"]);
  });

  it("an answer that comes while the feed is read is newer than the reply", async () => {
    let reply!: (p: Post[]) => void;
    rpc.mockImplementation((_h: string, m: string) => (m === "channel.read" ? new Promise((r) => (reply = r)) : Promise.resolve([])));
    const opened = openPosts("mac", "c1");
    channelEvent("mac", "channel.post", { post: post(1, { text: "post 1, answered" }) });
    reply([post(1), post(2)]);
    await opened;
    expect(texts()).toEqual(["post 1, answered", "post 2"]);
  });

  it("what was settled while the phone was offline waits no more", async () => {
    let needs_you = true;
    rpc.mockImplementation((_h: string, m: string, p: { waiting?: boolean }) => Promise.resolve(m === "channel.list" ? [{ id: "c1", needs_you }] : m === "channel.read" && p.waiting ? [post(1)] : []));
    await loadChannels("mac");
    const waits = () => waitingOf(useChannelData.getState(), "mac", "c1").map((p) => p.text);
    expect(waits()).toEqual(["post 1"]);
    needs_you = false;
    await loadChannels("mac", true);
    expect(waits()).toEqual([]);
  });

  it("an open channel's tasks follow the board and its sessions", async () => {
    let goal = "one";
    rpc.mockImplementation((_h: string, m: string) => Promise.resolve(m === "channel.pinned" ? { goal, decisions: [], open: [] } : []));
    await loadPinned("mac", "c1");
    for (const name of ["tasks.changed", "sessions.changed"]) {
      goal = name;
      channelEvent("mac", name, {});
      await vi.waitFor(() => expect(useChannelData.getState().pinned["mac/c1"]?.goal).toBe(name));
    }
  });

  it("a file opens once all its parts are here", async () => {
    const parts: Record<number, string> = { 0: btoa("he"), 2: btoa("llo") };
    rpc.mockImplementation((_h: string, _m: string, p: { offset: number }) => Promise.resolve({ data: parts[p.offset], size: 5 }));
    const blob = await readFile("mac", "c1", { sha256: "a", name: "notes.md", size: 5 });
    const text = await new Promise((done) => {
      const r = new FileReader();
      r.onload = () => done(r.result);
      r.readAsText(blob);
    });
    expect(text).toBe("hello");
  });
});
