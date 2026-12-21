import { beforeEach, describe, expect, it, vi } from "vitest";
import type { Post } from "@desktop/lib/protocol";

const rpc = vi.hoisted(() => vi.fn());
vi.mock("@desktop/lib/daemon", () => ({ rpc }));
const { channelEvent, loadChannels, openPosts, postsOf, useChannelData } = await import("./channelData");

const post = (seq: number, over: Partial<Post> = {}): Post => ({ id: `p${seq}`, channel: "c1", seq, author: { kind: "user" }, kind: "message", text: `post ${seq}`, at: seq, ...over }) as Post;
const texts = () => postsOf(useChannelData.getState(), "mac", "c1").map((p) => p.text);

beforeEach(() => {
  rpc.mockReset();
  useChannelData.setState({ rows: {}, posts: {} });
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
});
