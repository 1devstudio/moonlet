// A teammate's Memory tab (X133): its rows, the sizes they show, and what
// the last night changed.
import type { MemoryFile, MemoryOverview } from "./protocol";

/** The most characters of `MEMORY.md` and `TEAM.md`. */
export const MEMORY_LIMIT = 2500;

const n = (v: number) => v.toLocaleString("en-US");

/** A file's size beside its limit: `1,840 / 2,500`, or `320` without one. */
export const sizeLabel = (f: Pick<MemoryFile, "chars" | "limit">): string => (f.limit ? `${n(f.chars)} / ${n(f.limit)}` : n(f.chars));

/** Characters as the daemon counts them: code points, not UTF-16 units. */
export const charCount = (text: string): number => [...text].length;

/** Whether an edit may be saved: within the limit. */
export const fits = (text: string): boolean => charCount(text) <= MEMORY_LIMIT;

/** A day as `2026-12-04`, in this Mac's time; `back` days before `now`. */
export function dayOf(now: Date, back = 0): string {
  const d = new Date(now.getFullYear(), now.getMonth(), now.getDate() - back);
  const two = (v: number) => String(v).padStart(2, "0");
  return `${d.getFullYear()}-${two(d.getMonth() + 1)}-${two(d.getDate())}`;
}

export interface MemoryRow {
  path: string;
  label: string;
  sub: string;
}

const ALWAYS: Record<string, string> = { "MEMORY.md": "own notes", "TEAM.md": "shared by team" };
const base = (path: string) => path.slice(path.lastIndexOf("/") + 1).replace(/\.md$/, "");

/** The Memory tab's sections. `today` and `yesterday` are days as `dayOf` writes them. */
export function memoryRows(o: MemoryOverview, today: string, yesterday: string): { always: MemoryRow[]; logs: MemoryRow[]; notes: MemoryRow[] } {
  return {
    always: o.files.map((f) => ({ path: f.path, label: f.path, sub: `${ALWAYS[f.path] ?? ""} · ${sizeLabel(f)}` })),
    logs: o.logs.map((f) => {
      const day = base(f.path);
      return { path: f.path, label: day === today ? "Today" : day === yesterday ? "Yesterday" : day, sub: `${sizeLabel(f)} characters` };
    }),
    notes: o.notes.map((f) => ({ path: f.path, label: base(f.path), sub: `${sizeLabel(f)} characters` })),
  };
}

/** What a night changed in `MEMORY.md`: the lines that came and went. */
export function nightDiff(before: string, after: string): { added: string[]; removed: string[] } {
  const lines = (t: string) => t.split("\n").map((l) => l.trim()).filter(Boolean);
  const [was, is] = [lines(before), lines(after)];
  return { added: is.filter((l) => !was.includes(l)), removed: was.filter((l) => !is.includes(l)) };
}

/** Whether the user edits this file here. */
export const editable = (path: string): boolean => path === "MEMORY.md" || path === "TEAM.md";

/** How far the read of a memory file is. */
export type FileRead = { state: "reading" } | { state: "read"; text: string } | { state: "failed"; error: string };

/** Whether the user may edit and save this file now: it is one of the two, and was read (an empty file too). */
export const mayEdit = (path: string, read: FileRead): boolean => editable(path) && read.state === "read";

/** The line under the file a dialog shows. */
export function fileNote(path: string, name: string): string {
  if (path === "MEMORY.md") return `${name} updates this file every night at 3:00, from the day's log. Your edits are kept.`;
  if (path === "TEAM.md") return "Teammates do not write this file directly. Every night it gets what they noted in their logs as true for the whole team. You can edit it at any time.";
  return "";
}

/** What is sent to be saved, or what an editor holds: a file and its text. */
export interface MemoryEdit {
  path: string;
  text: string;
}

/** What a finished save does to the screen: `done` closes the editor, `keep` leaves it open with the newer text, `gone` changes nothing (the editor was closed, or shows another file). */
export function afterSave(sent: MemoryEdit, open: MemoryEdit | null): "done" | "keep" | "gone" {
  if (!open || open.path !== sent.path) return "gone";
  return open.text === sent.text ? "done" : "keep";
}
