import { describe, expect, it } from "vitest";
import { tabLabel } from "./tabLabel";

describe("a bottom tab's label for VoiceOver", () => {
  it("is the button's own text while its words show", () => {
    expect(tabLabel("inbox", "Inbox", 3, false)).toBeUndefined();
    expect(tabLabel("tasks", "Tasks", 0, false)).toBeUndefined();
  });

  it("names New session, which never shows words", () => {
    expect(tabLabel("new", "New session", 0, false)).toBe("New session");
  });

  it("names every tab once only the icons show, with its badge's count", () => {
    expect(tabLabel("hosts", "Hosts", 0, true)).toBe("Hosts");
    expect(tabLabel("new", "New session", 0, true)).toBe("New session");
    expect(tabLabel("inbox", "Inbox", 3, true)).toBe("Inbox, 3");
    expect(tabLabel("tasks", "Tasks", 12, true)).toBe("Tasks, 12");
  });
});
