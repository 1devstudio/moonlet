import { describe, expect, it } from "vitest";
import type { ChatState, ReadRequest, TerminalInfo } from "@desktop/lib/protocol";
import { type HostData, emptyData } from "./app";
import { DaemonError } from "@desktop/lib/daemon";
import { accountAfterError, applyChanges, eventChanges, gitAfterError } from "./events";

const term = (id: number, agent_state: TerminalInfo["agent_state"]) => ({ id, agent_state }) as TerminalInfo;
const read = (request_id: number) => ({ request_id }) as ReadRequest;
const state = (pending: string[]): ChatState =>
  ({ items: [{ id: "i1" }], pending: pending.map((id) => ({ id, tool: "Bash" })), status: pending.length ? "blocked" : "idle" }) as unknown as ChatState;
const start = (): HostData => ({ ...emptyData(), terminals: { 1: term(1, "working"), 2: term(2, "idle") }, chats: { 1: { ...state([]), items: undefined } as never }, reads: [read(7)] });
const apply = (d: HostData, name: string, data: unknown) => {
  const c = eventChanges(name, data);
  return c === "reload" ? "reload" : applyChanges(d, c);
};

describe("events", () => {
  it("keep terminals as the daemon reports them", () => {
    const d = apply(start(), "terminal.updated", term(1, "blocked")) as HostData;
    expect(d.terminals[1].agent_state).toBe("blocked");
    expect((apply(start(), "terminal.created", term(3, "idle")) as HostData).terminals[3].id).toBe(3);
  });

  it("forget a removed terminal and its chat", () => {
    const d = apply(start(), "terminal.removed", { id: 1 }) as HostData;
    expect(Object.keys(d.terminals)).toEqual(["2"]);
    expect(d.chats[1]).toBeUndefined();
  });

  it("keep a chat's state without its items", () => {
    const d = apply(start(), "chat.state", { id: 1, state: state(["a1"]) }) as HostData;
    expect(d.chats[1].pending.map((a) => a.id)).toEqual(["a1"]);
    expect("items" in d.chats[1]).toBe(false);
  });

  it("add a read request once, and drop it when done", () => {
    let d = apply(start(), "terminal.read_request", read(8)) as HostData;
    d = apply(d, "terminal.read_request", read(8)) as HostData;
    expect(d.reads.map((r) => r.request_id)).toEqual([7, 8]);
    d = apply(d, "terminal.read_done", { request_id: 7 }) as HostData;
    expect(d.reads.map((r) => r.request_id)).toEqual([8]);
  });

  it("ask for a reload when projects, sessions, workspaces or sections change", () => {
    for (const name of ["sessions.changed", "projects.changed", "workspaces.changed", "sections.changed"]) expect(eventChanges(name, {})).toBe("reload");
    expect(eventChanges("fs.changed", {})).toEqual([]);
  });

  it("ask for a reload when a member's link to the central host drops or comes back (X73)", () => {
    // The central host's list of linked members after the MacBook went
    // away: its sessions now say it is unreachable, and since when.
    const linked = [{ worker: { id: "w-studio", name: "studio-mini" }, connected_since: 1790000000000, rtt_ms: 4, load: 0.5, used: 1, running: [] }];
    expect(eventChanges("workers.changed", linked)).toBe("reload");
    expect(eventChanges("workers.changed", [])).toBe("reload");
  });

  it("keep the host's Git settings as the daemon reports them (X55)", () => {
    expect(start().git).toBeNull();
    const settings = {
      branch_prefix: "mz/",
      start_from: "origin",
      archive_worktree: "keep",
      archive_branch: "ask",
      delete_remote_branch: true,
      warn_unpushed: false,
      stage_all: false,
      draft_prs: true,
      fetch_minutes: 15,
      fast_forward_base: true,
    };
    const d = apply(start(), "git.settings_changed", settings) as HostData;
    expect(d.git).toEqual(settings);
  });

  it("keeps a host's Claude defaults as they change (X122)", () => {
    expect(start().claude).toBeNull();
    const d = apply(start(), "claude.defaults_changed", { model: "opus", effort: "xhigh", mode: "auto" }) as HostData;
    expect(d.claude).toEqual({ model: "opus", effort: "xhigh", mode: "auto" });
  });

  it("keep the account the host shares as it says (X68)", () => {
    expect(start().account).toBeUndefined();
    const d = apply(start(), "account.info", { account: "w-mini", central: "studio-mini" }) as HostData;
    expect(d.account).toBe("w-mini");
  });

  it("win over a load that started before them", () => {
    // The load's replies left the daemon before these events did.
    const loaded: HostData = { ...emptyData(), terminals: { 1: term(1, "working") }, reads: [read(7), read(8)] };
    const during = [...(eventChanges("terminal.updated", term(1, "blocked")) as never[]), ...(eventChanges("terminal.read_done", { request_id: 8 }) as never[])];
    const merged = applyChanges(loaded, during);
    expect(merged.terminals[1].agent_state).toBe("blocked");
    expect(merged.reads.map((r) => r.request_id)).toEqual([7]);
  });
});

describe("gitAfterError (X55)", () => {
  it("drops the settings only for a daemon too old to have them, and keeps them through a failed reply", () => {
    expect(gitAfterError(new DaemonError({ code: "unknown_method", message: "unknown method git.settings" }))).toBeNull();
    expect(gitAfterError(new DaemonError({ code: "failed", message: "connection reset" }))).toBe("keep");
  });
});

describe("accountAfterError (X68)", () => {
  it("makes a daemon from before X68 its own account, and keeps the account through a failed reply", () => {
    expect(accountAfterError(new DaemonError({ code: "unknown_method", message: "unknown method account.get" }))).toBeNull();
    expect(accountAfterError(new DaemonError({ code: "failed", message: "connection reset" }))).toBe("keep");
  });
});

describe("board snapshots (X76)", () => {
  it("keep each workspace's snapshot as the app shares it, and drop one whose workspace went", () => {
    const snap = { version: 1, boards: [], tasks: [] };
    let d = apply(start(), "tasks.changed", { workspace: "personal", snapshot: snap }) as HostData;
    expect(d.tasks).toEqual({ personal: snap });
    d = apply(d, "tasks.changed", { workspace: "acme", snapshot: snap }) as HostData;
    d = apply(d, "tasks.changed", { workspace: "personal", snapshot: null }) as HostData;
    expect(Object.keys(d.tasks)).toEqual(["acme"]);
  });

  it("hear whether moonlet is open on the Mac, for the moves that wait for it", () => {
    expect(start().macOpen).toBe(false);
    const d = apply(start(), "tasks.app", { open: true }) as HostData;
    expect(d.macOpen).toBe(true);
    expect((apply(d, "tasks.app", { open: false }) as HostData).macOpen).toBe(false);
  });
});
