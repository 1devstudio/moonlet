// A channel's tasks (X146) as its panel lists them and as one opens: the
// daemon's work state beside the board state of the app's own tasks.

import { boardState } from "./channelPanel";
import type { ChannelTaskRow, WorkState } from "./protocol";
import { type Column, type Task, taskId } from "./tasks";

const WORK: Record<WorkState, string> = { waiting: "Waiting", ready: "Ready", claimed: "Claimed", blocked: "Blocked", completed: "Completed", failed: "Failed", canceled: "Canceled" };
const keyOf = (id: string) => id.slice(id.indexOf(" ") + 1);

export interface ChannelTaskLine {
  id: string;
  key: string;
  title: string;
  owner: string;
  work: string;
  board: string;
  needsYou: boolean;
  ownerId: string | null;
  /** For its glyph: where its board has it, else where its work state says it is. */
  column: Column;
  done: boolean;
  /** How the work goes, where the board's state does not say it. */
  line: string | null;
}

/** The column whose glyph task `t` gets; one with no state on a board is still to do. */
export const boardColumn = (t: Pick<Task, "column">): Column => (t.column === "open" ? "todo" : t.column);

/** Where a task no board has would stand. */
const COLUMN: Record<WorkState, Column> = { waiting: "todo", ready: "todo", claimed: "in_progress", blocked: "in_progress", failed: "in_progress", completed: "done", canceled: "done" };
/** Whether a task in `column` already tells its work state. */
const told = (state: WorkState, column: Column) => state === "ready" || (state === "claimed" && column !== "todo") || state === "completed";

/** The panel's Tasks: each with its owner and both states, and how many are done. */
export function channelTaskList(rows: readonly ChannelTaskRow[], tasks: readonly Task[], nameOf: (id: string) => string): { summary: string; rows: ChannelTaskLine[] } {
  if (rows.length === 0) return { summary: "", rows: [] };
  const over = (id: string) => rows.some((r) => r.id === id && (r.state === "completed" || r.state === "canceled")) || tasks.some((t) => taskId(t) === id && t.column === "done");
  return {
    summary: `${rows.filter((r) => r.state === "completed").length} of ${rows.length} done`,
    rows: rows.map((r) => {
      const waits = (r.after ?? []).filter((id) => !over(id)).map(keyOf);
      const work = r.state === "blocked" ? "Blocked: awaiting you" : r.state === "waiting" && waits.length ? `Waits for ${waits.join(", ")}` : WORK[r.state];
      const known = tasks.find((t) => taskId(t) === r.id);
      const column = known ? boardColumn(known) : COLUMN[r.state];
      return {
        id: r.id,
        key: r.key,
        title: r.title,
        owner: r.owner ? nameOf(r.owner) : "",
        ownerId: r.owner ?? null,
        work,
        board: boardState(known),
        needsYou: r.state === "blocked",
        column,
        done: r.state === "completed",
        line: told(r.state, column) ? null : work,
      };
    }),
  };
}

export interface LinkedTask {
  id: string;
  key: string;
  title: string;
  state: string;
  /** One of the channel's, which opens here. */
  open: boolean;
}

export interface ChannelTaskDetail {
  key: string;
  title: string;
  work: string;
  board: string;
  owner: string;
  session: string | null;
  onBoard: boolean;
  /** Markdown. */
  description: string;
  dependsOn: LinkedTask[];
  blocks: LinkedTask[];
}

/** Task `id` of the channel as it opens in the panel; null once the channel has it no more. */
export function channelTaskDetail(id: string, rows: readonly ChannelTaskRow[], tasks: readonly Task[], nameOf: (id: string) => string): ChannelTaskDetail | null {
  const r = rows.find((x) => x.id === id);
  if (!r) return null;
  const known = tasks.find((t) => taskId(t) === id);
  const link = (other: string): LinkedTask => {
    const mine = rows.find((x) => x.id === other);
    const there = tasks.find((t) => taskId(t) === other);
    return { id: other, key: keyOf(other), title: mine?.title ?? there?.title ?? "", state: mine ? WORK[mine.state] : boardState(there), open: !!mine };
  };
  return {
    key: r.key,
    title: r.title,
    work: WORK[r.state],
    board: boardState(known),
    owner: r.owner ? nameOf(r.owner) : "",
    session: r.session ?? null,
    onBoard: !!known,
    description: known?.description ?? "",
    dependsOn: (r.after ?? []).map(link),
    blocks: rows.filter((x) => (x.after ?? []).includes(id)).map((x) => link(x.id)),
  };
}
