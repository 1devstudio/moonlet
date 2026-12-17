import { beforeEach, describe, expect, it, vi } from "vitest";
import type { HostInfo } from "./protocol";
import { addHost, startStore, useStore } from "./store";

/** The callback the app registered for host status reports. */
const report = vi.hoisted(() => ({ status: (_h: unknown) => {} }));

vi.mock("./daemon", () => {
  class DaemonError extends Error {}
  return {
    DaemonError,
    rpc: vi.fn(() => Promise.resolve([])),
    onDaemonEvent: () => Promise.resolve(() => {}),
    onHostStatus: (cb: (h: unknown) => void) => ((report.status = cb), Promise.resolve(() => {})),
    subscribeHost: () => Promise.resolve(),
    hostsApi: { list: () => Promise.resolve([]), appInfo: () => Promise.resolve({ version: "0.0.0" }) },
  };
});
vi.mock("@tauri-apps/api/window", () => ({ getCurrentWindow: () => ({ setBadgeCount: () => Promise.resolve() }) }));

const studio = (status: HostInfo["status"]): HostInfo => ({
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

beforeEach(async () => {
  useStore.setState({ hosts: {} });
  await startStore();
});

describe("adding a host from Settings › Machines (X43, X57)", () => {
  it("a host reported connected before its add answers stays connected", async () => {
    await addHost(async () => {
      report.status(studio("connecting"));
      report.status(studio("connected"));
      return studio("connecting");
    });
    expect(useStore.getState().hosts["studio-mini"]?.status).toBe("connected");
  });

  it("a new host shows the answer's status until one is reported", async () => {
    await addHost(() => Promise.resolve(studio("connecting")));
    expect(useStore.getState().hosts["studio-mini"]?.status).toBe("connecting");
    report.status(studio("connected"));
    expect(useStore.getState().hosts["studio-mini"]?.status).toBe("connected");
  });

  it("a host added again does not keep what was listed before its add", async () => {
    useStore.setState({ hosts: { "studio-mini": { ...studio("error"), daemon_version: "0.1.30" } } });
    await addHost(() => Promise.resolve(studio("connecting")));
    expect(useStore.getState().hosts["studio-mini"]).toEqual(studio("connecting"));
  });
});
