import { describe, expect, it } from "vitest";
import { keptScroll } from "./keptScroll";

describe("keptScroll", () => {
  it("gives a list back the offset it was left at, after a session opened over it", () => {
    const kept = keptScroll();
    kept.keep("sessions", 840);
    expect(kept.offset("sessions")).toBe(840);
  });

  it("starts a list never scrolled at the top, and keeps each list's offset apart", () => {
    const kept = keptScroll();
    expect(kept.offset("sessions")).toBe(0);
    kept.keep("sidebar", 120);
    kept.keep("sessions", 840);
    kept.keep("sessions", 300);
    expect(kept.offset("sessions")).toBe(300);
    expect(kept.offset("sidebar")).toBe(120);
  });
});
