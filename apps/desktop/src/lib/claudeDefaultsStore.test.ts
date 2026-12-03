import { beforeEach, describe, expect, it, vi } from "vitest";
import { loadClaudeDefaults, startWithNow, useStore } from "./store";

const calls = vi.hoisted(() => [] as { method: string; params: unknown }[]);
/** What this Mac's daemon holds of the account's defaults. */
const account = vi.hoisted(() => ({ value: {} as Record<string, string> }));
vi.mock("@tauri-apps/api/window", () => ({ getCurrentWindow: () => ({ setBadgeCount: () => Promise.resolve() }) }));
vi.mock("./daemon", () => ({
  rpc: vi.fn((_host: string, method: string, params: unknown) => {
    calls.push({ method, params });
    if (method === "claude.defaults") return Promise.resolve({ ...account.value });
    if (method === "claude.set_defaults") return Promise.resolve((account.value = { ...account.value, ...(params as Record<string, string>) }));
    return Promise.reject(new Error(`no ${method}`));
  }),
  onDaemonEvent: () => Promise.resolve(() => {}),
  onHostStatus: () => Promise.resolve(() => {}),
}));

const own = (mode: string) => useStore.setState((st) => ({ claudeDefaults: undefined, settings: { ...st.settings, defaultMode: mode, modeHandedOver: false } }));

beforeEach(() => {
  calls.length = 0;
  account.value = {};
});

describe("this Mac's app reading the account's defaults (X122)", () => {
  it("makes the app's own mode the account's when it first reads an account without one", async () => {
    own("acceptEdits");
    account.value = { model: "opus" };
    await loadClaudeDefaults();
    expect(calls).toEqual([
      { method: "claude.defaults", params: undefined },
      { method: "claude.set_defaults", params: { mode: "acceptEdits" } },
    ]);
    expect(startWithNow()).toEqual({ model: "opus", effort: "high", mode: "acceptEdits" });
  });

  it("hands its own mode over once: not again when the account reads without a mode later", async () => {
    own("acceptEdits");
    account.value = { mode: "plan" };
    await loadClaudeDefaults();
    // Read again before another Mac's pick has arrived here.
    account.value = {};
    await loadClaudeDefaults();
    expect(calls.map((c) => c.method)).toEqual(["claude.defaults", "claude.defaults"]);
  });

  it("keeps the account's mode over the app's own", async () => {
    own("acceptEdits");
    account.value = { mode: "plan" };
    await loadClaudeDefaults();
    expect(calls.map((c) => c.method)).toEqual(["claude.defaults"]);
    expect(startWithNow().mode).toBe("plan");
  });

  it("hands over nothing while the app's own mode is Manual", async () => {
    own("manual");
    await loadClaudeDefaults();
    expect(calls.map((c) => c.method)).toEqual(["claude.defaults"]);
    expect(startWithNow()).toEqual({ model: "sonnet", effort: "high", mode: "manual" });
  });
});
