import { afterEach, beforeAll, describe, expect, it, vi } from "vitest";

// The Tauri core, faked as the daemons behind it: what the app sends them,
// and the terminals they send output for. An attach is answered as the core
// answers it: the terminal's replay (`daemon.screens`) comes first, on its
// host's output channel, flagged as a reset (S2), then the reply. While
// `daemon.hold` is set, attaches are answered (and subscribe) only once
// `daemon.answer()` is called.
type OutputChannel = { onmessage?: (msg: ArrayBuffer) => void };
const sent: [string, string, unknown][] = [];
const daemon = {
  subscribed: new Set<string>(),
  screens: new Map<string, string>(),
  channels: new Map<string, OutputChannel>(),
  hold: false,
  waiting: [] as (() => void)[],
  answer() {
    for (const done of this.waiting.splice(0)) done();
  },
};
/** A replay record on the output channel: `[u32 session | reset][u32 len][bytes]`. */
const replay = (session: number, screen: string) => {
  const bytes = new TextEncoder().encode(screen);
  const view = new DataView(new ArrayBuffer(8 + bytes.length));
  view.setUint32(0, session + 0x8000_0000);
  view.setUint32(4, bytes.length);
  new Uint8Array(view.buffer, 8).set(bytes);
  return view.buffer;
};
vi.mock("@tauri-apps/api/core", () => ({
  Channel: class {},
  invoke: async (cmd: string, args: { host: string; method: string; params: { id: number }; channel: OutputChannel }) => {
    if (cmd === "host_subscribe") daemon.channels.set(args.host, args.channel);
    if (cmd !== "rpc") return;
    const { host, method, params } = args;
    sent.push([host, method, params]);
    const key = `${host}:${params.id}`;
    if (method === "terminal.attach") {
      if (daemon.hold) await new Promise<void>((done) => daemon.waiting.push(done));
      daemon.subscribed.add(key);
      daemon.channels.get(host)?.onmessage?.(replay(params.id, daemon.screens.get(key) ?? ""));
      return { info: { id: params.id } };
    }
    if (method === "terminal.detach") daemon.subscribed.delete(key);
    return true;
  },
}));
vi.mock("@tauri-apps/api/event", () => ({ listen: async () => () => {} }));
vi.mock("@tauri-apps/plugin-opener", () => ({ openUrl: async () => {} }));

import { subscribeHost } from "./daemon";
import { defaultTermSettings, disposeEntry, entryFor, findEntry, getEntry, setTermSettings, shortPath, terminalsToLetGo, type TermEntry } from "./terminals";

describe("shortPath", () => {
  it("shortens a path under the home folder to ~, as a new chat shows its folder (X38)", () => {
    expect(shortPath("/Users/jane/code/app", "/Users/jane")).toBe("~/code/app");
    expect(shortPath("/Users/jane", "/Users/jane")).toBe("~");
    expect(shortPath("/Users/janet/app", "/Users/jane")).toBe("/Users/janet/app");
    expect(shortPath("/srv/app", null)).toBe("/srv/app");
  });
});

describe("terminalsToLetGo", () => {
  it("lets go of the least recently shown terminals beyond the limit (X80)", () => {
    expect(terminalsToLetGo(["h:1", "h:2", "h:3", "h:4", "h:5"], new Set(), 3)).toEqual(["h:1", "h:2"]);
    expect(terminalsToLetGo(["h:1", "h:2", "h:3"], new Set(), 3)).toEqual([]);
  });

  it("never lets go of a terminal on screen, even past the limit (X80)", () => {
    expect(terminalsToLetGo(["h:1", "h:2", "h:3", "h:4"], new Set(["h:1"]), 2)).toEqual(["h:2", "h:3"]);
    expect(terminalsToLetGo(["h:1", "h:2", "h:3"], new Set(["h:1", "h:2", "h:3"]), 1)).toEqual([]);
  });
});

describe("live terminals (X80)", () => {
  beforeAll(() => {
    // What jsdom lacks and xterm needs to open a terminal.
    const ctx: object = new Proxy({}, { get: (_t, k) => (k === "measureText" ? () => ({ width: 8 }) : k === "canvas" ? undefined : () => {}), set: () => true });
    // jsdom has no WebGL: terminals draw with xterm's DOM renderer, as the
    // app falls back to.
    setTermSettings({ ...defaultTermSettings, webgl: false });
    HTMLCanvasElement.prototype.getContext = (() => ctx) as never;
    window.matchMedia ??= (() => ({ matches: false, addListener() {}, removeListener() {}, addEventListener() {}, removeEventListener() {} })) as never;
    globalThis.ResizeObserver ??= class {
      observe() {}
      disconnect() {}
    } as never;
    // Characters 8 by 16 px, as xterm measures its font with a hidden span.
    const measured = (side: number) => ({
      configurable: true,
      get(this: HTMLElement) {
        return this.classList.contains("xterm-char-measure-element") ? side : 0;
      },
    });
    Object.defineProperty(HTMLElement.prototype, "offsetWidth", measured(8 * 32));
    Object.defineProperty(HTMLElement.prototype, "offsetHeight", measured(16));
  });

  const shown: [string, number][] = [];
  /** Shows a terminal in a pane, as a tab switched to does. */
  const show = (host: string, session: number) => {
    shown.push([host, session]);
    const pane = document.createElement("div");
    document.body.append(pane);
    const entry = getEntry(host, session);
    entry.mount(pane);
    return entry;
  };
  /** Shows a terminal in a pane 960 by 480 px, laid out as the window lays
   * out a tab's pane before its terminal is mounted. `effects` are the
   * pane's other effects, run in the same commit once it is mounted. */
  const showSized = (host: string, session: number, effects?: (entry: TermEntry) => void) => {
    shown.push([host, session]);
    const style = document.createElement("style");
    style.textContent = ".moonlet-term { width: 960px; height: 480px; } .xterm { padding: 0px; }";
    document.head.append(style);
    const pane = document.createElement("div");
    Object.defineProperty(pane, "clientWidth", { value: 960 });
    Object.defineProperty(pane, "clientHeight", { value: 480 });
    document.body.append(pane);
    const entry = getEntry(host, session);
    entry.mount(pane);
    effects?.(entry);
    style.remove();
  };
  /** The terminals of `host` the app sent `terminal.detach` for. */
  const detached = (host: string) => [...new Set(sent.filter(([h, m]) => h === host && m === "terminal.detach").map(([, , p]) => (p as { id: number }).id))];
  /** Once the panes shown together have all mounted. */
  const settled = () => new Promise((done) => setTimeout(done, 0));

  afterEach(() => {
    for (const [host, session] of shown) disposeEntry(host, session);
    shown.length = 0;
    sent.length = 0;
    daemon.hold = false;
    daemon.answer();
    daemon.subscribed.clear();
    daemon.screens.clear();
  });

  it("a ninth terminal shown lets go of the one shown longest ago, and detaches it (X80)", async () => {
    for (let id = 1; id <= 9; id++) show("a", id).unmount();
    await settled();
    expect(findEntry("a", 1)).toBeUndefined();
    expect(findEntry("a", 2)).toBeDefined();
    expect(findEntry("a", 9)).toBeDefined();
    expect(detached("a")).toEqual([1]);
    // The daemon sends it no more output.
    expect(daemon.subscribed.has("a:1")).toBe(false);
  });

  it("a terminal let go of attaches again when shown, and the replay draws it (X80)", async () => {
    // The app takes the host's output once it connects.
    await subscribeHost("b");
    for (let id = 1; id <= 9; id++) show("b", id).unmount();
    await settled();
    // What the daemon keeps of the screen of the terminal let go of.
    daemon.screens.set("b:1", "$ make\r\nbuilt\r\n");
    sent.length = 0;
    const again = show("b", 1);
    await vi.waitFor(() => expect([again.lineText(0), again.lineText(1)]).toEqual(["$ make", "built"]));
    expect(sent.filter(([, m]) => m === "terminal.attach")).toEqual([["b", "terminal.attach", { id: 1, cols: 80, rows: 24 }]]);
    expect(findEntry("b", 1)).toBe(again);
  });

  it("a terminal shown again attaches at the size its pane fits, not 80x24 (X80)", async () => {
    for (let id = 1; id <= 9; id++) show("g", id).unmount();
    await settled();
    sent.length = 0;
    showSized("g", 1);
    const calls = () => sent.filter(([, , p]) => (p as { id: number }).id === 1);
    const attach = [["g", "terminal.attach", { id: 1, cols: 119, rows: 26 }]];
    await vi.waitFor(() => expect(calls()).toEqual(attach), { timeout: 10_000 });
    // A resize is sent 60 ms after it is asked for, so the attach alone does
    // not show that none follows: settle past that, then look again.
    await new Promise((done) => setTimeout(done, 100));
    expect(calls()).toEqual(attach);
    // Ten xterm mounts pass Vitest's 5 s when the whole suite loads the Mac.
    // Run alone with 8 CPU hogs at a load of 19 to 32 it took 2.2 s at most;
    // 20 s leaves about nine times that.
  }, 20_000);

  it("a terminal shown in Blocks mode attaches at the rows Blocks mode fits, and no resize follows (X80)", async () => {
    // Its pane's effects, in one commit: mounted, then told it is in Blocks mode.
    showSized("p", 1, (entry) => entry.setBlockMode(true));
    // Past the 60 ms a resize waits for, so a resize after the attach shows.
    await new Promise((done) => setTimeout(done, 100));
    // 480 px of rows 20 px tall: 16 px characters at Blocks mode's 1.3.
    expect(sent.filter(([, , p]) => (p as { id: number }).id === 1)).toEqual([["p", "terminal.attach", { id: 1, cols: 119, rows: 24 }]]);
  });

  it("a terminal that leaves the screen counts as shown just then (X80)", async () => {
    const split = show("h", 1);
    for (let id = 2; id <= 8; id++) show("h", id).unmount();
    // The split is closed after the others were shown.
    split.unmount();
    show("h", 9).unmount();
    await settled();
    expect(findEntry("h", 1)).toBe(split);
    expect(detached("h")).toEqual([2]);
  });

  it("ten terminals on screen at once are all kept (X80)", async () => {
    const onScreen = [];
    for (let id = 1; id <= 10; id++) onScreen.push(show("k", id));
    await settled();
    for (let id = 1; id <= 10; id++) expect(findEntry("k", id)).toBe(onScreen[id - 1]);
    expect(detached("k")).toEqual([]);
  });

  it("a hidden pane creates no terminal, nor brings back one let go of (X80)", async () => {
    expect(entryFor("l", 1, false)).toBeUndefined();
    expect(findEntry("l", 1)).toBeUndefined();
    const live = show("l", 1);
    live.unmount();
    expect(entryFor("l", 1, false)).toBe(live);
    for (let id = 2; id <= 9; id++) show("l", id).unmount();
    await settled();
    expect(entryFor("l", 1, false)).toBeUndefined();
    // Shown, its pane creates it anew.
    const again = entryFor("l", 1, true);
    expect(again).toBeDefined();
    expect(findEntry("l", 1)).toBe(again);
  });

  it("a split of ten hidden lets go of the two shown longest ago (X80)", async () => {
    const split = [];
    for (let id = 1; id <= 10; id++) split.push(show("m", id));
    await settled();
    // Another tab is shown: the split's panes unmount, first to last.
    for (const pane of split) pane.unmount();
    await settled();
    expect(detached("m")).toEqual([1, 2]);
    expect(findEntry("m", 1)).toBeUndefined();
    expect(findEntry("m", 3)).toBe(split[2]);
  });

  it("a pane unmounted and mounted again in one go is kept (X80)", async () => {
    const panes = [];
    for (let id = 1; id <= 9; id++) panes.push(show("n", id));
    await settled();
    // Its pane's effect runs again: cleanup, then mount at once.
    const first = panes[0];
    const pane = document.createElement("div");
    document.body.append(pane);
    first.unmount();
    first.mount(pane);
    await settled();
    expect(findEntry("n", 1)).toBe(first);
    expect(detached("n")).toEqual([]);
  });

  it("a split tab shown keeps both its panes, though one was shown longest ago (X80)", async () => {
    const second = show("i", 1);
    second.unmount();
    for (let id = 2; id <= 8; id++) show("i", id).unmount();
    // A split tab is shown: its panes mount one after the other, the first a
    // new terminal, the second the one shown longest ago.
    show("i", 9);
    show("i", 1);
    await settled();
    expect(findEntry("i", 1)).toBe(second);
    expect(detached("i")).toEqual([2]);
  });

  it("a terminal in a split on screen is kept however many others are shown (X80)", async () => {
    const split = show("c", 1);
    for (let id = 2; id <= 10; id++) show("c", id).unmount();
    await settled();
    expect(findEntry("c", 1)).toBe(split);
    expect(detached("c")).toEqual([2, 3]);
  });

  it("a block dropped past the 2000 kept lets go of its marks (X80)", async () => {
    const entry = show("d", 1);
    const write = (data: string) => new Promise<void>((done) => entry.term.write(data, done));
    // A finished command, with its prompt, output and end marks (OSC 133).
    const block = "\x1b]133;A\x07$ make\r\n\x1b]133;C\x07built\r\n\x1b]133;D;0\x07";
    await write(block.repeat(2000));
    const oldest = entry.blocks[0];
    await write(block);
    expect(entry.blocks.length).toBe(2000);
    expect([oldest.prompt.isDisposed, oldest.output?.isDisposed, oldest.end?.isDisposed]).toEqual([true, true, true]);
    expect(entry.term.markers.length).toBe(6000);
  });

  it("a command's input mark (B) leaves no mark behind in the terminal (X80)", async () => {
    const entry = show("d", 2);
    // As a shell sends it: prompt, input start, command start and end.
    const block = "\x1b]133;A\x07$ \x1b]133;B\x07make\r\n\x1b]133;C\x07built\r\n\x1b]133;D;0\x07";
    await new Promise<void>((done) => entry.term.write(block, done));
    expect(entry.blocks.length).toBe(1);
    expect(entry.term.markers.length).toBe(3);
  });

  it("a terminal let go of while its attach is on its way is detached once the attach answers (X80)", async () => {
    daemon.hold = true;
    for (let id = 1; id <= 9; id++) show("e", id).unmount();
    await settled();
    expect(findEntry("e", 1)).toBeUndefined();
    daemon.answer();
    await vi.waitFor(() => expect([...daemon.subscribed].sort()).toEqual(["e:2", "e:3", "e:4", "e:5", "e:6", "e:7", "e:8", "e:9"]));
  });

  it("a terminal shown again before its slow attach answers stays subscribed (X80)", async () => {
    daemon.hold = true;
    for (let id = 1; id <= 9; id++) show("f", id).unmount();
    await settled();
    // Shown again while the attach of the terminal let go of is on its way.
    show("f", 1);
    daemon.answer();
    await vi.waitFor(() => expect(daemon.subscribed.has("f:9")).toBe(true));
    await settled();
    expect([...daemon.subscribed].sort()).toEqual(["f:1", "f:3", "f:4", "f:5", "f:6", "f:7", "f:8", "f:9"]);
  });
});
