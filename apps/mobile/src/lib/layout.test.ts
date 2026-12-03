import { describe, expect, it } from "vitest";
import type { SessionTab } from "./app";
import { layoutFor, mainTab, boardLanes, sessionPanes, shortcutFor } from "./layout";

describe("layoutFor (X126)", () => {
  it("keeps the phone layout below 700 px: iPhones, Slide Over and Split View at half a 13-inch iPad", () => {
    for (const width of [390, 440, 320, 375, 678]) expect(layoutFor(width)).toEqual({ kind: "phone", sidebar: 0, panel: 0 });
  });

  it("puts a sidebar beside the main area from 700 px, 300 px wide from 1,000 px", () => {
    expect(layoutFor(744)).toEqual({ kind: "split", sidebar: 280, panel: 0 });
    expect(layoutFor(834)).toEqual({ kind: "split", sidebar: 280, panel: 0 });
    expect(layoutFor(1032)).toEqual({ kind: "split", sidebar: 300, panel: 0 });
  });

  it("adds the session's 380 px right panel from 1,180 px", () => {
    expect(layoutFor(1210)).toEqual({ kind: "wide", sidebar: 300, panel: 380 });
    expect(layoutFor(1376)).toEqual({ kind: "wide", sidebar: 300, panel: 380 });
  });

  it("switches exactly at 700 and 1,180 px", () => {
    expect(layoutFor(699).kind).toBe("phone");
    expect(layoutFor(700)).toEqual({ kind: "split", sidebar: 280, panel: 0 });
    expect(layoutFor(1179)).toEqual({ kind: "split", sidebar: 300, panel: 0 });
    expect(layoutFor(1180)).toEqual({ kind: "wide", sidebar: 300, panel: 380 });
  });
});

describe("mainTab (X126)", () => {
  it("shows Inbox for Sessions beside the sidebar, which lists the sessions", () => {
    expect(mainTab("split", "sessions")).toBe("inbox");
    expect(mainTab("wide", "sessions")).toBe("inbox");
    expect(mainTab("wide", "tasks")).toBe("tasks");
  });

  it("keeps every tab in the phone layout", () => {
    expect(mainTab("phone", "sessions")).toBe("sessions");
  });
});

describe("sessionPanes (X126)", () => {
  const tabs = ["chat", "task", "terminal", "changes", "pr"] as const;

  it("puts the chat in the middle and the other tabs in the right panel when wide", () => {
    expect(sessionPanes("wide", [...tabs], "terminal")).toEqual({ tabs: [], shown: "chat", panelTabs: ["task", "terminal", "changes", "pr"], panel: "terminal" });
  });

  it("shows Changes in the panel while Chat is picked, or the picked tab has gone", () => {
    expect(sessionPanes("wide", [...tabs], "chat").panel).toBe("changes");
    expect(sessionPanes("wide", ["chat", "terminal", "changes", "pr"], "jobs").panel).toBe("changes");
  });

  it("keeps the segmented tabs, Chat among them, when narrower", () => {
    expect(sessionPanes("split", [...tabs], "pr")).toEqual({ tabs: ["chat", "task", "terminal", "changes", "pr"], shown: "pr", panelTabs: [], panel: null });
    expect(sessionPanes("phone", ["chat", "terminal", "changes", "pr"], "jobs")).toEqual({ tabs: ["chat", "terminal", "changes", "pr"], shown: "chat", panelTabs: [], panel: null });
  });
});

describe("shortcutFor (X126)", () => {
  const key = (code: string, mods: { meta?: boolean; shift?: boolean; ctrl?: boolean; alt?: boolean } = {}) => ({ code, metaKey: !!mods.meta, shiftKey: !!mods.shift, ctrlKey: !!mods.ctrl, altKey: !!mods.alt });
  const session = { tabs: ["chat", "terminal", "changes", "pr"] as SessionTab[], tab: "chat" as SessionTab };

  it("opens New session on ⌘N and the desktop's ⇧⌘N", () => {
    expect(shortcutFor(key("KeyN", { meta: true }), null)).toEqual({ kind: "tab", tab: "new" });
    expect(shortcutFor(key("KeyN", { meta: true, shift: true }), null)).toEqual({ kind: "tab", tab: "new" });
  });

  it("shows Inbox, Tasks and Hosts on ⌘1, ⌘2 and ⌘3", () => {
    expect(shortcutFor(key("Digit1", { meta: true }), session)).toEqual({ kind: "tab", tab: "inbox" });
    expect(shortcutFor(key("Digit2", { meta: true }), session)).toEqual({ kind: "tab", tab: "tasks" });
    expect(shortcutFor(key("Digit3", { meta: true }), session)).toEqual({ kind: "tab", tab: "hosts" });
    expect(shortcutFor(key("Digit4", { meta: true }), session)).toBeNull();
  });

  it("steps through the open session's tabs on ⇧⌘[ and ⇧⌘], wrapping round", () => {
    expect(shortcutFor(key("BracketRight", { meta: true, shift: true }), session)).toEqual({ kind: "session-tab", tab: "terminal" });
    expect(shortcutFor(key("BracketLeft", { meta: true, shift: true }), session)).toEqual({ kind: "session-tab", tab: "pr" });
    expect(shortcutFor(key("BracketRight", { meta: true, shift: true }), { ...session, tab: "pr" })).toEqual({ kind: "session-tab", tab: "chat" });
    expect(shortcutFor(key("BracketRight", { meta: true, shift: true }), null)).toBeNull();
  });

  it("leaves keys without ⌘, or with ⌃ or ⌥ too, to what has the focus", () => {
    expect(shortcutFor(key("KeyN"), session)).toBeNull();
    expect(shortcutFor(key("Digit1", { ctrl: true }), session)).toBeNull();
    expect(shortcutFor(key("KeyN", { meta: true, alt: true }), session)).toBeNull();
    expect(shortcutFor(key("BracketRight", { meta: true }), session)).toBeNull();
  });
});

describe("boardLanes (X126)", () => {
  it("lays the board's columns side by side beside a sidebar, one at a time on the phone", () => {
    expect(boardLanes("phone")).toBe(false);
    expect(boardLanes("split")).toBe(true);
    expect(boardLanes("wide")).toBe(true);
  });
});
