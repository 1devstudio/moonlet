import { describe, expect, it } from "vitest";
import { menuSide, menuTop, submenuLeft } from "./menuPlace";

describe("menuTop (X112)", () => {
  it("opens a right-click menu at the pointer, moved up to fit the window, and never above its top margin", () => {
    expect(menuTop(200, 300, 900)).toBe(200);
    expect(menuTop(800, 300, 900)).toBe(592);
    expect(menuTop(100, 1000, 900)).toBe(8);
  });
});

describe("submenuLeft (X112)", () => {
  it("opens a submenu right of its item, or left of it when the window has no room on the right", () => {
    expect(submenuLeft(40, 280, 200, 1440)).toBe(284);
    expect(submenuLeft(1100, 1340, 200, 1440)).toBe(896);
    expect(submenuLeft(100, 1300, 200, 1440)).toBe(8);
  });
});

describe("menuSide (X146)", () => {
  it("caps a menu taller than the room above its trigger, so its top stays in the window", () => {
    // New channel's Invite teammates: 465px of menu, 430px above the button, less below.
    expect(menuSide({ top: 430, bottom: 460 }, 465, 700, "top")).toEqual({ bottom: 274, maxHeight: 418 });
  });

  it("opens on the side asked for when the menu fits there, however much more room the other has", () => {
    expect(menuSide({ top: 300, bottom: 330 }, 200, 900, "top")).toEqual({ bottom: 604, maxHeight: 288 });
    expect(menuSide({ top: 600, bottom: 630 }, 200, 900, "bottom")).toEqual({ top: 634, maxHeight: 258 });
  });

  it("opens on the other side when the menu does not fit and that side has more room", () => {
    expect(menuSide({ top: 100, bottom: 130 }, 400, 900, "top")).toEqual({ top: 134, maxHeight: 758 });
    expect(menuSide({ top: 800, bottom: 830 }, 200, 900, "bottom")).toEqual({ bottom: 104, maxHeight: 788 });
  });
});
