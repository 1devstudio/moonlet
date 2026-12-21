// What Tasks mode's board screen shows (X50): the board shown, the sidebar's
// Boards, the header's Columns menu and the detail's State menu.

import { boardSubtitle, boardView, type ColumnView, holds } from "./boardColumns";
import { type BoardColumn, type BoardConfig, type CardField, type Category, jiraBoardType, statusLabel, syncedColumns } from "./boards";
import type { AgentState } from "./protocol";
import type { BoardData } from "./tasksStore";
import { initials } from "./taskDetails";
import type { Board, BoardInput, Card } from "./tasksBoard";
import { type Task, taskId, type TrackerKind, type TrackerState, trackerOf } from "./tasks";
import type { TasksData } from "./tasksStore";
import { syncedLabel } from "./tasksView";

/** The board workspace `wsKey` shows: the one last shown there, else its first pinned one, else its first. */
export function shownBoardOf(boards: BoardConfig[] | undefined, wsKey: string, shownId: string | null): BoardConfig | null {
  const here = (boards ?? []).filter((b) => b.workspace === wsKey);
  return here.find((b) => b.id === shownId) ?? here.find((b) => b.pinned !== false) ?? here[0] ?? null;
}

export interface SidebarBoard {
  id: string;
  /** Its name, with the sprint or cycle it follows: `OPS · Sprint 42`. */
  label: string;
  tracker: TrackerKind;
  /** Open tasks: neither done nor hidden. */
  count: number;
  current: boolean;
}

/** The sidebar's Boards (X50): the workspace's pinned boards, the shown one marked. */
export function sidebarBoards(boards: BoardConfig[] | undefined, wsKey: string, shownId: string | null, data: Pick<TasksData, "tasks" | "boards"> | undefined): SidebarBoard[] {
  const open = new Set((data?.tasks ?? []).filter((t) => t.column !== "done" && t.column !== "hidden").map(taskId));
  return (boards ?? [])
    .filter((b) => b.workspace === wsKey && b.pinned !== false)
    .map((b) => {
      const d = data?.boards?.[b.id];
      return {
        id: b.id,
        label: boardTitle(b, d?.sprint?.name),
        tracker: trackerOf(b.connection) ?? "github",
        count: (d?.keys ?? []).filter((k) => open.has(k)).length,
        current: b.id === shownId,
      };
    });
}

/** The header's Columns menu button (X50): `Columns 6 · 2 folded`. */
/** The header's Columns button (X50): the columns a board draws, folded ones included, and how many of them are folded. */
export function columnCounts(columns: BoardColumn[]): { shown: number; folded: number } {
  const shown = columns.filter((c) => c.show !== "hide");
  return { shown: shown.length, folded: shown.filter((c) => c.show === "fold").length };
}

/**
 * The detail's State menu on a tracker board (X50): its shown and folded
 * columns, each moving to its first status, and which one holds the task
 * (-1 when none does, as in a hidden column).
 */
export function stateChoices(columns: BoardColumn[], task: Task): StateMenu {
  const shown = movesTo(columns);
  return { choices: shown.map((c) => ({ label: statusLabel(c.name), category: c.category, status: c.statuses[0] })), current: shown.findIndex((c) => holds(c, task)) };
}

/** A State menu's choices and which one holds the task (-1 when none does). */
export interface StateMenu {
  choices: { label: string; category: Category; status: string }[];
  current: number;
}

/** The tracker source whose states the State menu of `task` needs (X50): a tracker's task on no board, else none. */
export const statesSource = (columns: BoardColumn[], task: Task): string | null => (!columns.length && !task.github && task.tracker ? task.tracker.source : null);

/**
 * The State menu of a task (X50): a board's columns while it is on one; on
 * no board, its project's, team's or list's states once read (`states`).
 * Null for the four categories, or Open and Closed on GitHub.
 */
export function stateMenu(columns: BoardColumn[], states: TrackerState[] | null, task: Task): StateMenu | null {
  if (columns.length) return stateChoices(columns, task);
  return statesSource(columns, task) !== null && states?.length ? projectStateChoices(states, task) : null;
}

/** Where a state goes in the menu: To Do first, the started ones in the tracker's order, Done last. */
const RANK: Record<Category, number> = { todo: 0, in_progress: 1, in_review: 1, done: 2 };

/**
 * Its project's states by name, each moving to that state. A state moonlet
 * doesn't show is left out, as a board hides its column.
 */
function projectStateChoices(states: TrackerState[], task: Task): StateMenu {
  const shown = states.flatMap((s) => (s.column === "hidden" ? [] : [{ name: s.name, category: s.column }]));
  // A stable sort: within a rank, the tracker's order.
  const sorted = [...shown].sort((a, b) => RANK[a.category] - RANK[b.category]);
  return { choices: sorted.map((s) => ({ label: statusLabel(s.name), category: s.category, status: s.name })), current: sorted.findIndex((s) => s.name === task.tracker?.state) };
}

/** The columns a task can move to (X50 State menu, X53 drop): those drawn, shown or folded, with a status. */
const movesTo = (columns: BoardColumn[]) => columns.filter((c) => c.show !== "hide" && c.statuses.length);

/**
 * Where a card in column `from` dropped on column `to` moves (X53): to that
 * column's first status, as the State menu's choice for it. Null for a
 * column that takes no drop: the card's own, a hidden one, one with no
 * statuses.
 */
export function dropTarget(columns: BoardColumn[], from: string, to: string): { category: Category; status: string } | null {
  const c = from === to ? undefined : movesTo(columns).find((x) => x.name === to);
  return c ? { category: c.category, status: c.statuses[0] } : null;
}

/** A board's title (X50): its name, with the sprint or cycle it follows. */
export const boardTitle = (board: BoardConfig, sprint: string | null | undefined) => (board.finished === "sprint" && sprint ? `${board.name} · ${sprint}` : board.name);

/**
 * The header's title and subtitle (X50), counting the cards the filters leave
 * and their sessions. `sprint` is null once a sync found no active sprint or
 * cycle, undefined before one.
 */
export function boardHeader(board: BoardConfig, sprint: BoardData["sprint"] | undefined, site: string, cards: Pick<Card, "rows">[]): { title: string; subtitle: string } {
  const follows = board.finished === "sprint";
  const o = board.origin;
  const where = o.kind === "github_repo" ? o.repo : o.kind === "github_project" ? `Project #${o.number} of ${o.owner}` : site;
  const none = trackerOf(board.connection) === "linear" ? "No active cycle" : "No active sprint";
  const dates = !follows || sprint === undefined ? null : sprint ? { startMs: sprint.startMs, endMs: sprint.endMs } : none;
  return { title: boardTitle(board, sprint?.name), subtitle: boardSubtitle(board.connection, where, dates, cards.length, cards.reduce((n, c) => n + c.rows.length, 0)) };
}

const URGENCY: AgentState[] = ["blocked", "error", "working", "done", "idle"];

/** A board's counts for its switcher row (X50): tasks, sessions, the most urgent agent state, and a Jira board's type, else the cycle it follows. */
export function boardStats(board: BoardConfig, views: ColumnView[], data: Pick<BoardData, "sprint" | "kind"> | undefined): { tasks: number; sessions: number; state: AgentState | null; kind?: string } {
  const cards = views.flatMap((v) => v.cards);
  const states = cards.flatMap((c) => c.rows.map((r) => r.session.state)).filter((s): s is AgentState => !!s);
  const state = URGENCY.find((u) => states.includes(u)) ?? null;
  const kind = data?.kind ? jiraBoardType(data.kind) : board.finished === "sprint" ? data?.sprint?.name : undefined;
  return { tasks: cards.length, sessions: cards.reduce((n, c) => n + c.rows.length, 0), state, ...(kind ? { kind } : {}) };
}

/** One board and its columns with their cards. */
export interface BoardViews {
  board: BoardConfig;
  views: ColumnView[];
}

/** Each of `boards` laid out with its own tasks (X50): those its last sync brought. */
export function workspaceViews(boards: BoardConfig[], data: Pick<TasksData, "boards"> | undefined, input: BoardInput): BoardViews[] {
  return boards.map((board) => {
    const keys = new Set(data?.boards?.[board.id]?.keys ?? []);
    return { board, views: boardView(syncedColumns(board, null), { ...input, tasks: input.tasks.filter((t) => keys.has(taskId(t))) }) };
  });
}

/**
 * The cards of every board by category, each task once (the first board's),
 * with its board's out of sync: what the Tasks button counts, Keep in step
 * fixes by itself and session rows show (X45, X46, X50).
 */
export function asBoard(all: BoardViews[]): Board {
  const board: Board = { todo: [], in_progress: [], in_review: [], done: [] };
  const seen = new Set<string>();
  for (const { views } of all)
    for (const v of views)
      for (const card of v.cards) {
        if (seen.has(taskId(card.task))) continue;
        seen.add(taskId(card.task));
        board[card.column].push(card);
      }
  return board;
}

/** Each column's cards through `f`, dropping those it returns null for; a WIP limit counts the cards left. */
export function mapCards(views: ColumnView[], f: (c: Card) => Card | null): ColumnView[] {
  return views.map((v) => {
    const cards = v.cards.flatMap((c) => f(c) ?? []);
    return { ...v, cards, ...(v.wip && { wip: { ...v.wip, count: cards.length, full: cards.length >= v.wip.max } }) };
  });
}

/** `2026-10-20` as `Oct 20`, in the user's own day; a date that doesn't read stays as written. */
function dueDay(due: string): string {
  const d = new Date(`${due}T00:00:00`);
  return Number.isNaN(d.getTime()) ? due : d.toLocaleDateString("en-US", { month: "short", day: "numeric" });
}

/**
 * What a card shows of `fields` (X50 Cards show): issue type after the key,
 * `<n> pt` and the assignee's initials, and the parent and due date on a
 * line under the title. A field the issue has no value for shows nothing.
 */
export function cardFace(
  task: Pick<Task, "key" | "assignees"> & Partial<Pick<Task, "issueType" | "points" | "parent" | "due">>,
  fields: CardField[],
  /** A GitHub Project's number field, whose name the estimate shows with. */
  estimate?: string | null,
): { type?: string; points?: string; assignee?: { initials: string; name: string }; line?: string } {
  const on = (f: CardField) => fields.includes(f);
  const line = [on("parent") && task.parent && `${task.parent.key} ${task.parent.title}`, on("due") && task.due && `Due ${dueDay(task.due)}`].filter(Boolean).join(" · ");
  const name = task.assignees[0];
  return {
    ...(on("issue_type") && task.issueType && { type: task.issueType }),
    ...(on("points") && task.points !== undefined && { points: estimate ? `${estimate} ${task.points}` : `${task.points} pt` }),
    ...(on("assignee") && name && { assignee: { initials: initials(name), name } }),
    ...(line && { line }),
  };
}


/** What the board shown says when its last sync failed (X50: a board whose origin is gone), or null. */
export function boardProblem(board: Pick<BoardConfig, "name">, data: BoardData | undefined): string | null {
  const error = data?.error?.trim();
  if (!data || !error) return null;
  const text = `moonlet could not read ${board.name}: ${error}`;
  if (!data.keys.length) return text;
  return `${/[.!?]$/.test(text) ? text : `${text}.`} Its last tasks are shown.`;
}

/**
 * The sidebar footer (X44, X50): when the sync was, or that it failed with
 * why, unless the board shown says why already in its banner.
 */
export function footerLine(data: Pick<TasksData, "syncedAt" | "error" | "boards">, shownId: string | null, tracker: string, now: number): string {
  if (!data.error) return syncedLabel(tracker, data.syncedAt, now);
  return shownId && data.boards?.[shownId]?.error === data.error ? `${tracker} sync failed` : `Sync failed · ${data.error}`;
}
