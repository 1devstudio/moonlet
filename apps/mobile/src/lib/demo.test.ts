import { beforeEach, describe, expect, it } from "vitest";
import { enterDemo, inDemo, leaveDemo, settleDemo } from "./demo";

const stored = () => Object.fromEntries(Object.keys(localStorage).sort().map((k) => [k, localStorage.getItem(k)]));

/** Enter or leave, then start the app again, as the reload does. */
const enter = () => {
  enterDemo(() => {});
  settleDemo();
};
const leave = () => {
  leaveDemo(() => {});
  settleDemo();
};

beforeEach(() => localStorage.clear());

describe("demo mode on the phone (X123)", () => {
  it("is off until entered, and on across restarts until left", () => {
    let reloads = 0;
    expect(inDemo()).toBe(false);
    enterDemo(() => reloads++);
    settleDemo();
    expect(inDemo()).toBe(true);
    settleDemo();
    expect(inDemo()).toBe(true);
    leaveDemo(() => reloads++);
    settleDemo();
    expect(inDemo()).toBe(false);
    expect(reloads).toBe(2);
  });

  it("runs with Face ID off, and puts the phone's own settings back on leaving", () => {
    localStorage.setItem("moonlet.mobile.settings", '{"workspace":null,"notifyOff":["checks"],"faceId":true}');
    localStorage.setItem("moonlet.mobile.seen", '{"mac-1":{"latencyMs":40,"lastSeen":1}}');
    localStorage.setItem("other.app", "kept");
    enter();
    expect(JSON.parse(localStorage.getItem("moonlet.mobile.settings")!)).toEqual({ workspace: null, notifyOff: ["checks"], faceId: false });
    expect(localStorage.getItem("moonlet.mobile.seen")).toBeNull();
    // What the demo saves while it runs.
    localStorage.setItem("moonlet.mobile.settings", '{"workspace":"acme","faceId":false}');
    localStorage.setItem("moonlet.mobile.tasks.waiting", "[]");
    leave();
    expect(stored()).toEqual({
      "moonlet.mobile.seen": '{"mac-1":{"latencyMs":40,"lastSeen":1}}',
      "moonlet.mobile.settings": '{"workspace":null,"notifyOff":["checks"],"faceId":true}',
      "other.app": "kept",
    });
  });

  it("keeps values the app wrote under its old jaunt name out of the demo too", () => {
    localStorage.setItem("jaunt.mobile.seen", '{"mac-1":{"latencyMs":40,"lastSeen":1}}');
    enter();
    expect(localStorage.getItem("jaunt.mobile.seen")).toBeNull();
    leave();
    expect(localStorage.getItem("jaunt.mobile.seen")).toBe('{"mac-1":{"latencyMs":40,"lastSeen":1}}');
  });

  it("puts the settings back only once the app starts again, after anything the demo wrote last", () => {
    localStorage.setItem("moonlet.mobile.settings", '{"faceId":true}');
    enter();
    leaveDemo(() => {});
    // A demo reply lands between Leave and the reload.
    localStorage.setItem("moonlet.mobile.seen", '{"demo-mac":{"latencyMs":1,"lastSeen":2}}');
    settleDemo();
    expect(stored()).toEqual({ "moonlet.mobile.settings": '{"faceId":true}' });
  });

  it("entering twice keeps the first copy of the phone's settings", () => {
    localStorage.setItem("moonlet.mobile.settings", '{"faceId":true}');
    enter();
    enter();
    leave();
    expect(stored()).toEqual({ "moonlet.mobile.settings": '{"faceId":true}' });
  });

  it("leaving when not in the demo changes nothing", () => {
    localStorage.setItem("moonlet.mobile.settings", '{"faceId":true}');
    leave();
    expect(stored()).toEqual({ "moonlet.mobile.settings": '{"faceId":true}' });
  });
});
