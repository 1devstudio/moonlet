import { describe, expect, it } from "vitest";
import { askInput, askLine, askText } from "./askText";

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

describe("a request's line in a channel or the Inbox", () => {
  const ask = { id: "a", can_always: false, summary: "", input: {} };
  it("names the tool when its arguments follow, or when it says nothing else", () => {
    expect(askLine({ ...ask, tool: "mcp__linear__create_issue", summary: "A bug", input: { description: "A bug" } })).toBe("mcp__linear__create_issue");
    expect(askLine({ ...ask, tool: "mcp__linear__list_teams" })).toBe("mcp__linear__list_teams");
  });
  it("is the command or the file otherwise", () => {
    expect(askLine({ ...ask, tool: "Bash", summary: "ls", input: { command: "ls\npwd" } })).toBe("ls\npwd");
    expect(askLine({ ...ask, tool: "Edit", summary: "a.ts", input: { file_path: "a.ts" }, diff: "+x" })).toBe("a.ts");
  });
});

describe("the arguments a permission request shows below its line", () => {
  it("are a connected tool's, whole", () => {
    expect(askInput({ tool: "mcp__linear__create_issue", input: { title: "Fix search", team: "SHOP" }, diff: null })).toBe('{\n  "title": "Fix search",\n  "team": "SHOP"\n}');
    // Its command is not all it was called with.
    expect(askInput({ tool: "mcp__box__run", input: { command: "ls", host: "prod" }, diff: null })).toBe('{\n  "command": "ls",\n  "host": "prod"\n}');
  });
  it("are left out where the line or the diff says it all", () => {
    expect(askInput({ tool: "Bash", input: { command: "ls" }, diff: null })).toBeNull();
    expect(askInput({ tool: "Read", input: { file_path: "a.ts" }, diff: null })).toBeNull();
    expect(askInput({ tool: "NotebookEdit", input: { notebook_path: "a.ipynb" }, diff: "+x" })).toBeNull();
    expect(askInput({ tool: "mcp__linear__list_teams", input: {}, diff: null })).toBeNull();
    expect(askInput({ tool: "mcp__linear__list_teams", input: null, diff: null })).toBeNull();
  });
});
