import { describe, expect, it } from "vitest";
import { agentsLine, channelAgents, channelChanges, taskChip } from "./channelPanel";
import type { GitStatus, Project, Session, Teammate } from "./protocol";
import type { Task } from "./tasks";

const s = (id: string, name: string, project_id: string, extra: Partial<Session> = {}) => ({ id, name, project_id, channel: "c1", ...extra }) as unknown as Session;
const git = (additions: number, deletions: number, files: number) => ({ additions, deletions, files: Array.from({ length: files }, () => ({})) }) as unknown as GitStatus;
const projects = [{ id: "a", name: "jaunt" }, { id: "b", name: "reblnc" }] as Project[];
const sessions = [s("s1", "Render tables", "a", { teammate: "bob" }), s("s2", "Push wiki", "a", { teammate: "bob" }), s("s3", "Smoke test", "b", { teammate: "noa" }), s("s4", "Elsewhere", "a", { channel: "c2", teammate: "bob" }), s("s5", "Old", "a", { archived: true } as Partial<Session>)];

describe("a channel's panel (X146)", () => {
  it("Changes: each session with a diff, and the total", () => {
    const stats: Record<string, GitStatus> = { s1: git(212, 30, 4), s2: git(0, 0, 0), s3: git(18, 0, 1), s4: git(9, 9, 9), s5: git(5, 5, 5) };
    expect(channelChanges(sessions, "c1", projects, (id) => stats[id])).toEqual({
      summary: "5 files in 2 sessions · +230 -30",
      rows: [
        { id: "s1", name: "Render tables", project: "jaunt", files: "4 files", diff: "+212 -30" },
        { id: "s3", name: "Smoke test", project: "reblnc", files: "1 file", diff: "+18" },
      ],
    });
    expect(channelChanges(sessions, "c1", projects, () => undefined)).toEqual({ summary: "No changes yet", rows: [] });
  });

  it("Agents: each teammate with its state and its sessions in the channel", () => {
    const mate = (id: string, name: string, extra: Partial<Teammate> = {}) => ({ id, name, role: "Engineer", paused: false, ...extra }) as unknown as Teammate;
    const state = (id: string) => (({ s1: "working", s2: "blocked", s3: "idle" }) as const)[id as "s1"] ?? null;
    const team = [mate("bob", "Bob"), mate("noa", "Noa"), mate("ida", "Ida", { paused: true }), mate("zed", "Zed")];
    expect(channelAgents(team, ["bob", "noa", "ida"], sessions, "c1", state)).toEqual([
      { id: "bob", name: "Bob", role: "Engineer", state: "working", sessions: [{ id: "s1", name: "Render tables", state: "working" }, { id: "s2", name: "Push wiki", state: "needs you" }] },
      { id: "noa", name: "Noa", role: "Engineer", state: "resting", sessions: [{ id: "s3", name: "Smoke test", state: "resting" }] },
      { id: "ida", name: "Ida", role: "Engineer", state: "paused", sessions: [] },
    ]);
  });

  it("the strip over the composer says who is at work and who cannot be", () => {
    const m = (id: string, name: string, end: "working" | "ask" | "rest" | "paused" | "limit") => ({ id, name, end });
    // Noa's chat rests, but a session of hers in the channel is at work.
    expect(agentsLine([m("bob", "Bob", "working"), m("noa", "Noa", "rest"), m("ida", "Ida", "paused"), m("zed", "Zed", "rest")], [{ teammate: "noa" }])).toEqual({ text: "Bob is working · Noa is working · Ida is paused", working: 2 });
    expect(agentsLine([m("bob", "Bob", "ask"), m("noa", "Noa", "limit")], [])).toEqual({ text: "Bob needs you · Noa is at its daily limit", working: 0 });
    expect(agentsLine([m("bob", "Bob", "rest")], [])).toEqual({ text: "No one is working", working: 0 });
  });

  it("a teammate at work in its chat in the channel says so, though its own chat rests", () => {
    const m = (id: string, name: string, end: "rest" | "paused") => ({ id, name, end });
    const members = [m("marvin", "Marvin", "rest"), m("bob", "Bob", "rest"), m("ida", "Ida", "paused")];
    expect(agentsLine(members, [], [{ teammate: "marvin", state: "working" }])).toEqual({ text: "Marvin is working · Ida is paused", working: 1 });
    expect(agentsLine(members, [], [{ teammate: "marvin", state: "working" }, { teammate: "bob", state: "blocked" }])).toEqual({ text: "Marvin is working · Bob needs you · Ida is paused", working: 1 });
    // Its chat asks while a session of it works: the strip and the tab both say it works.
    expect(agentsLine(members, [{ teammate: "bob" }], [{ teammate: "bob", state: "blocked" }]).text).toBe("Bob is working · Ida is paused");
    // What it does in this channel goes before what its own chat does; paused and at the limit before both.
    const own = (end: "ask" | "working" | "limit") => [{ id: "bob", name: "Bob", end }];
    expect(agentsLine(own("ask"), [], [{ teammate: "bob", state: "working" }])).toEqual({ text: "Bob is working", working: 1 });
    expect(agentsLine(own("working"), [], [{ teammate: "bob", state: "blocked" }])).toEqual({ text: "Bob needs you", working: 0 });
    expect(agentsLine(own("limit"), [], [{ teammate: "bob", state: "working" }]).text).toBe("Bob is at its daily limit");
    const mate = (id: string, name: string) => ({ id, name, role: "Engineer", paused: false }) as unknown as Teammate;
    const agents = channelAgents([mate("marvin", "Marvin"), mate("bob", "Bob"), mate("noa", "Noa")], ["marvin", "bob", "noa"], [], "c1", () => null, [{ teammate: "marvin", state: "working" }, { teammate: "bob", state: "blocked" }]);
    expect(agents.map((a) => [a.name, a.state])).toEqual([["Marvin", "working"], ["Bob", "needs you"], ["Noa", "resting"]]);
  });

  it("the task chip says the board's state, when a board knows the task", () => {
    const task = (key: string, column: string, tracker?: object) => ({ connection: "linear:acme", key, column, tracker }) as unknown as Task;
    expect(taskChip("SAN-3", [task("SAN-3", "in_progress")])).toEqual({ text: "Task SAN-3 · In Progress", id: "linear:acme SAN-3" });
    expect(taskChip("SAN-3", [task("SAN-3", "in_progress", { state: "in review" })])).toEqual({ text: "Task SAN-3 · In Review", id: "linear:acme SAN-3" });
    expect(taskChip("SAN-4", [task("SAN-3", "todo")])).toEqual({ text: "Task SAN-4", id: null });
  });
});
