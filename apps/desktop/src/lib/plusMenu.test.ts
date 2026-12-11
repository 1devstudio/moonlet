import { describe, expect, it } from "vitest";
import { canMentionFiles, fileMention, isAttachShortcut, mcpButtons, mcpCard, mcpErrorText, mcpSummary, plusEntries, withMention, withSlashCommand } from "./plusMenu";
import type { McpServer } from "./protocol";

describe("+ menu: slash commands (X29)", () => {
  it("puts the command at the start of an empty input", () => {
    expect(withSlashCommand("", "review")).toEqual({ text: "/review ", caret: 8 });
  });

  it("keeps what was typed after the command", () => {
    expect(withSlashCommand("the login page", "review")).toEqual({ text: "/review the login page", caret: 8 });
  });

  it("replaces a command already at the start", () => {
    expect(withSlashCommand("/compact keep the plan", "review")).toEqual({ text: "/review keep the plan", caret: 8 });
  });

  it("keeps the line breaks after a replaced command", () => {
    expect(withSlashCommand("/compact\n\nkeep the plan", "review")).toEqual({ text: "/review \n\nkeep the plan", caret: 8 });
  });
});

describe("+ menu: subagents (X29)", () => {
  it("inserts the mention at the caret with a space after it", () => {
    expect(withMention("", 0, "agent-Plan")).toEqual({ text: "@agent-Plan ", caret: 12 });
  });

  it("separates the mention from the word before the caret", () => {
    expect(withMention("ask the", 7, "agent-Plan")).toEqual({ text: "ask the @agent-Plan ", caret: 20 });
  });

  it("keeps the text after the caret", () => {
    expect(withMention("ask  to plan it", 4, "agent-Plan")).toEqual({ text: "ask @agent-Plan  to plan it", caret: 16 });
  });

  it("doesn't add a mention the text already has, such as a chip clicked twice (X38)", () => {
    expect(withMention("@.moonlet/context/plan-a-1.md fix it", 36, ".moonlet/context/plan-a-1.md")).toEqual({ text: "@.moonlet/context/plan-a-1.md fix it", caret: 36 });
    // A longer mention that starts the same is a different file.
    expect(withMention("@notes.md.bak ", 14, "notes.md")).toEqual({ text: "@notes.md.bak @notes.md ", caret: 24 });
  });
});

describe("+ menu: entries (X29)", () => {
  it("offers files, then the agent's commands and subagents, in a session", () => {
    expect(plusEntries({ variant: "chat", agents: 2 })).toEqual([["attach", "add-dir"], ["commands", "mcp", "agents"]]);
  });

  it("hides Subagents when the agent has none", () => {
    expect(plusEntries({ variant: "chat", agents: 0 })).toEqual([["attach", "add-dir"], ["commands", "mcp"]]);
  });

  it("offers only the file items in the new-session composer", () => {
    expect(plusEntries({ variant: "composer", agents: 3 })).toEqual([["attach", "add-dir"]]);
  });

  it("offers slash commands in the composer only for Claude (X111)", () => {
    expect(plusEntries({ variant: "composer", agents: 0, commands: true })).toEqual([["attach", "add-dir"], ["commands"]]);
    expect(plusEntries({ variant: "composer", agents: 0, commands: false })).toEqual([["attach", "add-dir"]]);
  });

  it("offers Attach artifact after the files in a session's chat (X114)", () => {
    expect(plusEntries({ variant: "chat", agents: 0, artifacts: true })).toEqual([["attach", "artifacts", "add-dir"], ["commands", "mcp"]]);
    expect(plusEntries({ variant: "composer", agents: 0, artifacts: true })).toEqual([["attach", "artifacts", "add-dir"]]);
  });
});

describe("+ menu: ⌘U attaches (X29)", () => {
  it("matches ⌘U and nothing else", () => {
    const key = (over: object) => ({ key: "u", metaKey: false, ctrlKey: false, altKey: false, shiftKey: false, ...over });
    expect(isAttachShortcut(key({ metaKey: true }))).toBe(true);
    expect(isAttachShortcut(key({ metaKey: true, key: "U" }))).toBe(true);
    expect(isAttachShortcut(key({}))).toBe(false);
    expect(isAttachShortcut(key({ metaKey: true, shiftKey: true }))).toBe(false);
    expect(isAttachShortcut(key({ ctrlKey: true }))).toBe(false);
  });
});

describe("+ menu: attached files become mentions (X29)", () => {
  it("is relative to the session's directory when inside it", () => {
    expect(fileMention("/Users/me/repo/src/login.ts", "/Users/me/repo")).toBe("src/login.ts");
  });

  it("stays absolute outside it", () => {
    expect(fileMention("/Users/me/notes/plan.md", "/Users/me/repo")).toBe("/Users/me/notes/plan.md");
    expect(fileMention("/Users/me/repo-old/a.ts", "/Users/me/repo")).toBe("/Users/me/repo-old/a.ts");
  });

  it("quotes a path with spaces", () => {
    expect(fileMention("/Users/me/repo/docs/Release notes.md", "/Users/me/repo")).toBe('"docs/Release notes.md"');
  });
});

describe("+ menu: files on a remote host (X29)", () => {
  it("mentions this Mac's files only in a local session", () => {
    expect(canMentionFiles("local")).toBe(true);
    expect(canMentionFiles("devbox")).toBe(false);
  });
});

const mcp = (name: string, status: string, over: Partial<McpServer> = {}): McpServer => ({ name, status, transport: "http", tools: [], ...over });

describe("+ menu: MCP servers (X29)", () => {
  // The servers Claude Code 2.1.292 reported in a captured session.
  const servers = [
    mcp("claude.ai Slack", "connected", { transport: "claude.ai" }),
    mcp("claude.ai Linear", "needs-auth", { transport: "claude.ai" }),
    mcp("claude.ai Gmail", "authing", { transport: "claude.ai" }),
    mcp("broken", "failed", { transport: "stdio" }),
    mcp("everything", "connected", { transport: "stdio" }),
  ];

  it("counts connected servers and those waiting for sign-in", () => {
    expect(mcpSummary(servers)).toEqual({ header: "MCP servers · 2/5", needsAuth: 2 });
    expect(mcpSummary([])).toEqual({ header: "MCP servers · 0/0", needsAuth: 0 });
  });

  it("labels each status and picks its dot", () => {
    const card = (status: string) => mcpCard(mcp("x", status));
    expect([card("connected"), card("needs-auth"), card("authing"), card("failed"), card("pending"), card("disabled")].map((c) => [c.label, c.glyph])).toEqual([
      ["Connected", "done"],
      ["Needs authentication", "blocked"],
      ["Signing in…", "working"],
      ["Failed to connect", "error"],
      ["Starting…", "idle"],
      ["Disabled", "idle"],
    ]);
  });

  it("shows up to six tools and how many more there are", () => {
    const tools = ["create_issue", "search_code", "get_pull_request", "list_commits", "create_branch", "add_comment", "merge_pr", "list_repos"];
    expect(mcpCard(mcp("github", "connected", { tools })).tools).toEqual({
      summary: "8 tools",
      chips: ["create_issue", "search_code", "get_pull_request", "list_commits", "create_branch", "add_comment", "+2 more"],
    });
    expect(mcpCard(mcp("context7", "connected", { tools: ["resolve-library-id"] })).tools).toEqual({ summary: "1 tool", chips: ["resolve-library-id"] });
    expect(mcpCard(mcp("linear", "needs-auth", { tools: ["list_issues"] })).tools).toBeNull();
  });
});

describe("+ menu: when the servers cannot be listed (X29)", () => {
  it("says the daemon is too old for MCP servers", () => {
    // What a 0.1.12 daemon answers.
    expect(mcpErrorText("unknown method chat.mcp")).toBe("The moonlet daemon is older than this app. Restart it to see MCP servers.");
  });

  it("passes on why the agent could not start", () => {
    expect(mcpErrorText("claude not found on PATH")).toBe("The agent could not start: claude not found on PATH");
  });
});

describe("+ menu: reconnecting and disconnecting a server (X143)", () => {
  it("offers Reconnect and Disconnect on a Claude server that works, and Connect once it is off", () => {
    expect(mcpButtons(mcp("claude.ai Linear", "connected"), "claude")).toEqual(["reconnect", "disconnect"]);
    expect(mcpButtons(mcp("claude.ai Linear", "disabled"), "claude")).toEqual(["connect"]);
  });

  it("offers Disconnect on a Claude server that is starting, failed or waits for sign-in, which have their own retry", () => {
    expect(mcpButtons(mcp("figma", "pending"), "claude")).toEqual(["disconnect"]);
    expect(mcpButtons(mcp("broken", "failed"), "claude")).toEqual(["disconnect"]);
    expect(mcpButtons(mcp("claude.ai Gmail", "needs-auth"), "claude")).toEqual(["disconnect"]);
  });

  it("offers nothing while a server signs in", () => {
    expect(mcpButtons(mcp("claude.ai Gmail", "authing"), "claude")).toEqual([]);
  });

  it("offers nothing on Codex, which cannot turn one server off or reconnect it", () => {
    expect(mcpButtons(mcp("linear", "connected"), "codex")).toEqual([]);
    expect(mcpButtons(mcp("linear", "disabled"), "codex")).toEqual([]);
  });
});
