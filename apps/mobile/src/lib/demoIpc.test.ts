import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { invoke } from "@tauri-apps/api/core";
import { onDaemonEvent, onHostStatus, registerSink, rpc, sendInput, subscribeHost } from "@desktop/lib/daemon";
import type { Session } from "@desktop/lib/protocol";
import { installDemo } from "./demoIpc";
import { routeCalls } from "./tauriCore";
import { routeEvents } from "./tauriEvent";

const w = window as unknown as { __TAURI_INTERNALS__?: unknown; __TAURI_EVENT_PLUGIN_INTERNALS__?: unknown };

/** What the real core was asked. */
let core: { cmd: string; args: unknown }[];

beforeEach(() => {
  vi.useFakeTimers();
  core = [];
  let next = 1;
  // Read only, as Tauri's core defines them.
  const internals = {};
  Object.defineProperty(internals, "invoke", {
    value: async (cmd: string, args: unknown) => {
      core.push({ cmd, args });
      return "from the core";
    },
  });
  Object.defineProperty(internals, "transformCallback", { value: () => next++ });
  Object.defineProperty(internals, "unregisterCallback", { value: () => {} });
  Object.defineProperty(window, "__TAURI_INTERNALS__", { value: internals, configurable: true });
  w.__TAURI_EVENT_PLUGIN_INTERNALS__ = { unregisterListener: () => {} };
});

afterEach(() => {
  routeCalls(null);
  routeEvents(null);
  delete w.__TAURI_INTERNALS__;
  vi.useRealTimers();
});

describe("installDemo (X123)", () => {
  it("answers the host list and daemon calls from the demo Mac", async () => {
    installDemo();
    const hosts = await invoke<{ label: string }[]>("host_list");
    expect(hosts.map((h) => h.label)).toEqual(["Demo Mac", "build-box"]);
    const sessions = await rpc<Session[]>("demo-mac", "session.list");
    expect(sessions.map((s) => s.name)).toEqual(["Fix checkout total rounding", "Add dark mode to settings", "Upgrade to React 19", "Write the returns guide", "Search API"]);
    expect(core).toEqual([]);
  });

  it("fails an unknown method with its code, as rpc reads a daemon's error", async () => {
    installDemo();
    await expect(rpc("demo-mac", "design.system.sync")).rejects.toMatchObject({ code: "unknown_method" });
  });

  it("passes every other command on to the core", async () => {
    installDemo();
    expect(await invoke("log_js", { level: "warn", message: "hi" })).toBe("from the core");
    expect(core).toEqual([{ cmd: "log_js", args: { level: "warn", message: "hi" } }]);
  });

  it("refuses to pair a real Mac while in the demo", async () => {
    installDemo();
    await expect(invoke("pair", { name: "studio", addrs: [], code: "1234", device: "iPhone" })).rejects.toMatchObject({ message: "Leave the demo to pair your Mac." });
    expect(core).toEqual([]);
  });

  it("sends the demo Mac's events to the app, and never listens to the real ones", async () => {
    installDemo();
    const heard: string[] = [];
    await onDaemonEvent((e) => heard.push(`${e.host} ${e.name}`));
    const statuses: string[] = [];
    await onHostStatus((h) => statuses.push(`${h.label} ${h.status}`));
    await rpc("demo-mac", "chat.send", { id: 4, text: "hello", images: [] });
    expect(heard).toEqual(["demo-mac chat.item", "demo-mac chat.state", "demo-mac terminal.updated"]);
    expect(core.map((c) => c.cmd)).not.toContain("plugin:event|listen");
    // Other events still go to the core.
    await invoke("plugin:event|listen", { event: "deep-link://new-url", target: { kind: "Any" }, handler: 9 });
    expect(core.map((c) => c.cmd)).toEqual(["plugin:event|listen"]);
  });

  it("streams a terminal's screen and echoes typing through its host's channel", async () => {
    installDemo();
    const seen: string[] = [];
    const text = (d: Uint8Array) => new TextDecoder().decode(d);
    registerSink("demo-mac", 2, { reset: (d) => seen.push(`reset ${text(d).includes(" M src/checkout/total.ts")}`), write: (d) => seen.push(`write ${text(d).slice(0, 4)}`) });
    await subscribeHost("demo-mac");
    await rpc("demo-mac", "terminal.attach", { id: 2 });
    await sendInput("demo-mac", 2, "ls\r");
    expect(seen).toEqual(["reset true", "write ls\r\n"]);
  });

  it("leaves the demo when the demo Mac is forgotten", async () => {
    let left = 0;
    installDemo(() => left++);
    await invoke("mac_forget", { id: "demo-build-box" });
    expect(left).toBe(0);
    await invoke("mac_forget", { id: "demo-mac" });
    expect(left).toBe(1);
    expect(core).toEqual([]);
  });

  it("leaves every call to the core when the demo is not installed", async () => {
    expect(await invoke("host_list")).toBe("from the core");
    expect(core).toEqual([{ cmd: "host_list", args: {} }]);
  });

  it("works without a Tauri core, as in a desktop browser", async () => {
    delete w.__TAURI_INTERNALS__;
    installDemo();
    expect((await invoke<unknown[]>("host_list")).length).toBe(2);
    await expect(invoke("plugin:haptics|impact_feedback", { style: "light" })).rejects.toThrow();
  });
});
