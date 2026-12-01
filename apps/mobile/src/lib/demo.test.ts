import { beforeEach, describe, expect, it } from "vitest";
import { enterDemo, inDemo, leaveDemo } from "./demo";

const stored = () => Object.fromEntries(Object.keys(localStorage).sort().map((k) => [k, localStorage.getItem(k)]));

beforeEach(() => localStorage.clear());

describe("demo mode on the phone (X123)", () => {
  it("is off until entered, and on across restarts until left", () => {
    let reloads = 0;
    expect(inDemo()).toBe(false);
    enterDemo(() => reloads++);
    expect(inDemo()).toBe(true);
    expect(reloads).toBe(1);
    leaveDemo(() => reloads++);
    expect(inDemo()).toBe(false);
    expect(reloads).toBe(2);
  });

  it("runs with Face ID off, and puts the phone's own settings back on leaving", () => {
    localStorage.setItem("moonlet.mobile.settings", '{"workspace":null,"notifyOff":["checks"],"faceId":true}');
    localStorage.setItem("moonlet.mobile.seen", '{"mac-1":{"latencyMs":40,"lastSeen":1}}');
    localStorage.setItem("other.app", "kept");
    enterDemo(() => {});
    expect(JSON.parse(localStorage.getItem("moonlet.mobile.settings")!)).toEqual({ workspace: null, notifyOff: ["checks"], faceId: false });
    expect(localStorage.getItem("moonlet.mobile.seen")).toBeNull();
    // What the demo saves while it runs.
    localStorage.setItem("moonlet.mobile.settings", '{"workspace":"acme","faceId":false}');
    localStorage.setItem("moonlet.mobile.tasks.waiting", "[]");
    leaveDemo(() => {});
    expect(stored()).toEqual({
      "moonlet.mobile.seen": '{"mac-1":{"latencyMs":40,"lastSeen":1}}',
      "moonlet.mobile.settings": '{"workspace":null,"notifyOff":["checks"],"faceId":true}',
      "other.app": "kept",
    });
  });

  it("entering twice keeps the first copy of the phone's settings", () => {
    localStorage.setItem("moonlet.mobile.settings", '{"faceId":true}');
    enterDemo(() => {});
    enterDemo(() => {});
    leaveDemo(() => {});
    expect(stored()).toEqual({ "moonlet.mobile.settings": '{"faceId":true}' });
  });
});
