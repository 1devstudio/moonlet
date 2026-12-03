import { describe, expect, it } from "vitest";
import { keptValues, listKey, scrolled } from "./keptScroll";

describe("keptValues", () => {
  it("gives a list back the offset, chip and search it was left with, after a session opened over it", () => {
    const kept = keptValues();
    kept.set("sessions:studio/ws-1:top", 840);
    kept.set("sessions:studio/ws-1:chip", "needs");
    kept.set("sessions:studio/ws-1:query", "fix");
    expect(kept.get("sessions:studio/ws-1:top", 0)).toBe(840);
    expect(kept.get("sessions:studio/ws-1:chip", "all")).toBe("needs");
    expect(kept.get("sessions:studio/ws-1:query", null)).toBe("fix");
  });

  it("starts a list never left at its default", () => {
    expect(keptValues().get("sessions:studio/ws-1:top", 0)).toBe(0);
  });
});

describe("listKey", () => {
  it("keeps each workspace's list, and the iPad's sidebar, apart", () => {
    expect(listKey("sessions", { host: "studio", id: "ws-1" })).toBe("sessions:studio/ws-1");
    expect(listKey("sessions", { host: "studio", id: "ws-2" })).toBe("sessions:studio/ws-2");
    expect(listKey("sidebar", { host: "studio", id: "ws-1" })).toBe("sidebar:studio/ws-1");
    expect(listKey("sessions", null)).toBe("sessions");
  });
});

describe("scrolled", () => {
  it("keeps where the user scrolls to", () => {
    expect(scrolled(null, 300, 2000)).toEqual({ keep: 300, pending: null });
  });

  it("keeps the offset it was left at while the list comes back shorter, then reaches it once the rows load", () => {
    // Left at 2000; the list mounts with room for only 400 and the browser clamps.
    expect(scrolled(2000, 400, 400)).toEqual({ keep: null, pending: 2000 });
    // The rows arrive and the list is put back at 2000.
    expect(scrolled(2000, 2000, 2600)).toEqual({ keep: 2000, pending: null });
  });

  it("lets the user scroll away while the list is still shorter than it was", () => {
    expect(scrolled(2000, 150, 400)).toEqual({ keep: 150, pending: null });
  });
});
