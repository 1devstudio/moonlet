import { beforeEach, describe, expect, it, vi } from "vitest";
import type { Post } from "@desktop/lib/protocol";

const rpc = vi.hoisted(() => vi.fn());
vi.mock("@desktop/lib/daemon", () => ({ rpc }));
const { channelEvent, channelOf, createChannel, loadChannels, loadPinned, openPosts, postsOf, readFile, useChannelData } = await import("./channelData");

const post = (seq: number, over: Partial<Post> = {}): Post => ({ id: `p${seq}`, channel: "c1", seq, author: { kind: "user" }, kind: "message", text: `post ${seq}`, at: seq, ...over }) as Post;
const texts = () => postsOf(useChannelData.getState(), "mac", "c1").map((p) => p.text);

beforeEach(() => {
  rpc.mockReset();
  useChannelData.setState({ rows: {}, posts: {}, pinned: {} });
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

  it("the posts of a channel that waits on the user are read, unasked, once", async () => {
    const row = (id: string, needs_you: boolean) => ({ id, needs_you, last_seq: 1 });
    const read: string[] = [];
    rpc.mockImplementation((_h: string, m: string, p: { id: string }) => {
      if (m === "channel.read") read.push(p.id);
      return Promise.resolve(m === "channel.list" ? [row("c1", true), row("c2", false)] : [{ id: `${p.id}-ask`, channel: p.id, seq: 1 }]);
    });
    await loadChannels("mac");
    await loadChannels("mac");
    expect(postsOf(useChannelData.getState(), "mac", "c1").map((p) => p.id)).toEqual(["c1-ask"]);
    expect(read).toEqual(["c1"]);
    // Back from being offline, an answer given meanwhile is read.
    await loadChannels("mac", true);
    expect(read).toEqual(["c1", "c1"]);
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
