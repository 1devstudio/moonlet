import { describe, expect, it } from "vitest";
import { channelTaskDetail, channelTaskList } from "./channelTasks";
import type { ChannelTaskRow } from "./protocol";
import type { Task } from "./tasks";

const names: Record<string, string> = { bob: "Bob", noa: "Noa" };
const nameOf = (id: string) => names[id] ?? id;
const row = (key: string, title: string, state: ChannelTaskRow["state"], extra: Partial<ChannelTaskRow> = {}): ChannelTaskRow => ({ id: `linear:acme ${key}`, key, title, state, ...extra });
const task = (key: string, title: string, column: Task["column"], extra: Partial<Task> = {}) => ({ connection: "linear:acme", key, title, column, description: "", ...extra }) as Task;

const rows = [
  row("SAN-14", "Render tables", "completed", { owner: "bob" }),
  row("SAN-15", "Push the wiki", "blocked", { owner: "bob", session: "s1", after: ["linear:acme SAN-14", "linear:acme SAN-2"] }),
  row("SAN-17", "Page layout", "waiting", { owner: "noa", after: ["linear:acme SAN-15"] }),
];
const board = [
  task("SAN-2", "Pick a remote", "todo"),
  task("SAN-14", "Render tables", "done"),
  task("SAN-15", "Push the wiki", "in_progress", { description: "So other projects read it.", tracker: { id: "x", state: "Doing", source: "SAN" } }),
];

describe("a channel's tasks (X146)", () => {
  it("each with its owner and both states, and how many are done", () => {
    expect(channelTaskList(rows, board, nameOf)).toEqual({
      summary: "1 of 3 done",
      rows: [
        { id: "linear:acme SAN-14", key: "SAN-14", title: "Render tables", owner: "Bob", ownerId: "bob", work: "Completed", board: "Done", needsYou: false, column: "done", done: true, line: null },
        { id: "linear:acme SAN-15", key: "SAN-15", title: "Push the wiki", owner: "Bob", ownerId: "bob", work: "Blocked: awaiting you", board: "Doing", needsYou: true, column: "in_progress", done: false, line: "Blocked: awaiting you" },
        { id: "linear:acme SAN-17", key: "SAN-17", title: "Page layout", owner: "Noa", ownerId: "noa", work: "Waits for SAN-15", board: "", needsYou: false, column: "todo", done: false, line: "Waits for SAN-15" },
      ],
    });
    expect(channelTaskList([], board, nameOf)).toEqual({ summary: "", rows: [] });
  });

  it("a task's detail says what it depends on and what it blocks", () => {
    expect(channelTaskDetail("linear:acme SAN-15", rows, board, nameOf)).toEqual({
      key: "SAN-15",
      title: "Push the wiki",
      work: "Blocked",
      board: "Doing",
      owner: "Bob",
      session: "s1",
      onBoard: true,
      description: "So other projects read it.",
      dependsOn: [
        { id: "linear:acme SAN-14", key: "SAN-14", title: "Render tables", state: "Completed", open: true },
        // Not one of the channel's: its board's word, and no detail of its own.
        { id: "linear:acme SAN-2", key: "SAN-2", title: "Pick a remote", state: "To Do", open: false },
      ],
      blocks: [{ id: "linear:acme SAN-17", key: "SAN-17", title: "Page layout", state: "Waiting", open: true }],
    });
    expect(channelTaskDetail("linear:acme SAN-17", rows, board, nameOf)).toMatchObject({ onBoard: false, board: "", description: "", session: null, blocks: [] });
    expect(channelTaskDetail("linear:acme SAN-99", rows, board, nameOf)).toBeNull();
  });

  it("a task's card says how its work goes only where its state on the board does not", () => {
    const one = (state: ChannelTaskRow["state"], column?: Task["column"]) => {
      const [r] = channelTaskList([row("SAN-1", "One", state)], column ? [task("SAN-1", "One", column)] : [], nameOf).rows;
      return [r.column, r.done, r.line];
    };
    expect(one("claimed", "in_review")).toEqual(["in_review", false, null]);
    expect(one("ready", "todo")).toEqual(["todo", false, null]);
    expect(one("failed", "in_progress")).toEqual(["in_progress", false, "Failed"]);
    expect(one("canceled")).toEqual(["done", false, "Canceled"]);
    // On a board that gives it no state.
    expect(one("ready", "open")).toEqual(["todo", false, null]);
    // No board has it: its work state says where it is.
    expect(one("claimed")).toEqual(["in_progress", false, null]);
    expect(one("ready")).toEqual(["todo", false, null]);
    // Shipped, whatever the board still says.
    expect(one("completed", "in_review")).toEqual(["in_review", true, null]);
  });

  it("a task's line says its work state when the board does not tell it", () => {
    const board = (column: string) => [{ connection: "linear:acme", key: "SAN-14", column, tracker: { state: "x" } }] as unknown as Parameters<typeof channelTaskList>[1];
    const line = (state: string, column: string) => channelTaskList([{ id: "linear:acme SAN-14", key: "SAN-14", title: "Render tables", owner: "bob", state }] as unknown as Parameters<typeof channelTaskList>[0], board(column), (id) => id).rows[0].line;
    expect(line("claimed", "todo")).toBe("Claimed");
    expect(line("claimed", "in_progress")).toBe(null);
    expect(line("claimed", "in_review")).toBe(null);
    // The finished ones have their own fold.
    expect(line("completed", "in_progress")).toBe(null);
    expect(line("ready", "todo")).toBe(null);
  });
});
