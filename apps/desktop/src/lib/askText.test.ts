import { describe, expect, it } from "vitest";
import { askText } from "./askText";

describe("what a permission request asks to run", () => {
  it("is the whole command, not the daemon's one line of it", () => {
    expect(askText({ summary: "npm test", input: { command: "npm test\nrm -rf build" } })).toBe("npm test\nrm -rf build");
    expect(askText({ summary: "git push", input: { cmd: "git push" } })).toBe("git push");
  });
  it("is the summary for other tools", () => {
    expect(askText({ summary: "src/a.ts", input: { file_path: "src/a.ts" } })).toBe("src/a.ts");
    expect(askText({ summary: "Something", input: null })).toBe("Something");
  });
});
