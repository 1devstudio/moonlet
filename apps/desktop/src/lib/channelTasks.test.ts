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
        { id: "linear:acme SAN-14", key: "SAN-14", title: "Render tables", owner: "Bob", work: "Completed", board: "Done", needsYou: false },
        { id: "linear:acme SAN-15", key: "SAN-15", title: "Push the wiki", owner: "Bob", work: "Blocked: awaiting you", board: "Doing", needsYou: true },
        { id: "linear:acme SAN-17", key: "SAN-17", title: "Page layout", owner: "Noa", work: "Waits for SAN-15", board: "", needsYou: false },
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
});
