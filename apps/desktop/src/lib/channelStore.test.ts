import { describe, expect, it, vi } from "vitest";
import { rpc } from "./daemon";
import { errorToast } from "./store";
import { channelsOf, markChannelRead, renameChannel, startChannels, useChannels } from "./channelStore";

/** What the daemon answers, by method. */
const answers = vi.hoisted(() => ({}) as Record<string, (params: unknown) => unknown>);
/** The handler the store gave for daemon events. */
const events = vi.hoisted(() => ({ handler: null as null | ((e: { host: string; name: string; payload: unknown }) => void) }));

vi.mock("./daemon", () => ({
  rpc: vi.fn((_host: string, method: string, params: unknown) => {
    const answer = answers[method];
    return answer ? Promise.resolve().then(() => answer(params)) : Promise.reject(new Error(`no ${method}`));
  }),
  onDaemonEvent: (f: (e: { host: string; name: string; payload: unknown }) => void) => {
    events.handler = f;
    return Promise.resolve(() => {});
  },
}));
const app = vi.hoisted(() => ({
  hosts: {} as Record<string, { id: string; status: string }>,
  listeners: [] as ((s: unknown, p: unknown) => void)[],
}));
vi.mock("./store", () => ({
  toast: vi.fn(),
  errorToast: vi.fn(),
  useStore: {
    getState: () => ({ hosts: app.hosts }),
    setState: vi.fn(),
    subscribe: (cb: (s: unknown, p: unknown) => void) => {
      app.listeners.push(cb);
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
    events.handler!({ host: "local", name: "channel.changed", payload: { workspace: "d9a5ed8a3914", id: "c2" } });
    await settle();
    expect(channelsOf(useChannels.getState(), "local").map((c) => c.slug)).toEqual(["board-search", "wiki-sync"]);
  });

  it("a daemon from before channels has none", async () => {
    delete answers["channel.list"];
    events.handler!({ host: "mini", name: "channel.changed", payload: {} });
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

  it("marks a channel read up to its last post", async () => {
    const sent: unknown[] = [];
    answers["channel.mark_read"] = (params) => sent.push(params);
    await markChannelRead("local", { id: "c1", last_seq: 14 });
    expect(sent).toEqual([{ id: "c1", seq: 14 }]);
  });
});
