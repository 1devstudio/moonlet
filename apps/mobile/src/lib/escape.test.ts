import { describe, expect, it } from "vitest";
import { onEscape } from "./escape";

const esc = () => window.dispatchEvent(new KeyboardEvent("keydown", { key: "Escape", cancelable: true }));

describe("onEscape", () => {
  it("closes only the sheet opened last, then the one under it", () => {
    const closed: string[] = [];
    const offPlan = onEscape(() => closed.push("plan"));
    const offMenu = onEscape(() => closed.push("menu"));
    esc();
    expect(closed).toEqual(["menu"]);
    offMenu();
    esc();
    expect(closed).toEqual(["menu", "plan"]);
    offPlan();
    esc();
    expect(closed).toEqual(["menu", "plan"]);
  });

  it("leaves other keys alone", () => {
    const closed: string[] = [];
    const off = onEscape(() => closed.push("sheet"));
    window.dispatchEvent(new KeyboardEvent("keydown", { key: "Enter" }));
    expect(closed).toEqual([]);
    off();
  });
});
