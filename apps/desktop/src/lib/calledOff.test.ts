import { beforeEach, describe, expect, it, vi } from "vitest";
import type { HostInfo } from "./protocol";
import { startStore, useStore } from "./store";

/** The callbacks the app registered, and what `daemon.info` answers. */
const daemon = vi.hoisted(() => ({
  status: (_h: unknown) => {},
  event: (_e: unknown) => {},
  info: {} as Record<string, unknown>,
}));

vi.mock("./daemon", () => {
  class DaemonError extends Error {}
  return {
    DaemonError,
    rpc: vi.fn((_host: string, method: string) => Promise.resolve(method === "daemon.info" ? daemon.info : [])),
    onDaemonEvent: (cb: (e: unknown) => void) => ((daemon.event = cb), Promise.resolve(() => {})),
    onHostStatus: (cb: (h: unknown) => void) => ((daemon.status = cb), Promise.resolve(() => {})),
    subscribeHost: () => Promise.resolve(),
    hostsApi: { list: () => Promise.resolve([]), appInfo: () => Promise.resolve({ version: "0.0.0" }) },
  };
});
vi.mock("@tauri-apps/api/window", () => ({ getCurrentWindow: () => ({ setBadgeCount: () => Promise.resolve() }) }));

const host = (status: HostInfo["status"]): HostInfo => ({
  id: "studio-mini",
  label: "studio-mini",
  remote: true,
  kind: "tailnet",
  status,
  message: null,
  daemon_version: null,
  hostname: null,
  home: null,
});

const toasts = () => useStore.getState().toasts.map((t) => t.text).filter((t) => t.includes("called off"));
const connect = async () => {
  daemon.status(host("connecting"));
  daemon.status(host("connected"));
  await new Promise((r) => setTimeout(r, 0));
};

beforeEach(async () => {
  await startStore();
  useStore.setState({ hosts: {}, toasts: [] });
});

describe("a restart or update the daemon called off", () => {
  const told = "studio-mini: the restart, update or takeover at login was called off, and its daemon keeps running. cannot save chat 3: No space left on device (os error 28)";

  it("is shown when the app connects, once however often it reconnects", async () => {
    daemon.info = { called_off: "cannot save chat 3: No space left on device (os error 28)" };
    await connect();
    await connect();
    expect(toasts()).toEqual([told]);
  });

  it("is shown as it happens, each time", () => {
    useStore.setState({ hosts: { "studio-mini": host("connected") } });
    const event = { host: "studio-mini", name: "daemon.called_off", data: { reason: "cannot save chat 3: No space left on device (os error 28)" } };
    daemon.event(event);
    daemon.event(event);
    expect(toasts()).toEqual([told, told]);
  });
});
