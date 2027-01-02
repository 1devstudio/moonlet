// A teammate's Memory tab (X133): its rows, the sizes they show, and what
// the last night changed.
import type { ConfirmOptions } from "./confirmOptions";
import type { AccountInfo, MemoryFile, MemoryOverview, TeamPurgeFolder, Teammate } from "./protocol";
import { isSynced } from "./team";
import { visibleName } from "./teamWiki";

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

/** The Memory tab's sections. `today` and `yesterday` are days as `dayOf`
 *  writes them. `notSynced` is what the teammate's folder keeps on this host
 *  and never sends, shown as plain text with the characters that hide or
 *  turn text around written out, as a name not in ASCII may hold them. */
export function memoryRows(o: MemoryOverview, today: string, yesterday: string): { always: MemoryRow[]; logs: MemoryRow[]; notes: MemoryRow[]; notSynced: string[] } {
  return {
    always: o.files.map((f) => ({ path: f.path, label: f.path, sub: `${ALWAYS[f.path] ?? ""} · ${sizeLabel(f)}` })),
    logs: o.logs.map((f) => {
      const day = base(f.path);
      return { path: f.path, label: day === today ? "Today" : day === yesterday ? "Yesterday" : day, sub: `${sizeLabel(f)} characters` };
    }),
    notes: o.notes.map((f) => ({ path: f.path, label: base(f.path), sub: `${sizeLabel(f)} characters` })),
    notSynced: (o.not_synced ?? []).map(visibleName),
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
  if (path === "MEMORY.md") return `${name} updates this file every night at 3:00, or when the Mac is next awake, from the day's log. Your edits are kept.`;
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

/** An editor of `MEMORY.md` or `TEAM.md` (X133): `base` is the file's text
 *  it started from, `text` what it holds; `theirs` is a newer text of the
 *  file it was told of while the user's typing is kept, and `mine` the
 *  user's text kept after they took the new version, until it closes, with
 *  `was`, the base that text was typed over. */
export interface Editor {
  base: string;
  text: string;
  theirs: string | null;
  mine: string | null;
  was: string | null;
}

/** An editor of a file just read as `text`. */
export const editorOf = (text: string): Editor => ({ base: text, text, theirs: null, mine: null, was: null });

/** The editor once the file is read again as `disk`. */
export function onDisk(e: Editor, disk: string): Editor {
  if (disk === e.base) return { ...e, theirs: null };
  if (e.text === e.base) return { ...e, base: disk, text: disk, theirs: null };
  if (e.text === disk) return { ...e, base: disk, theirs: null };
  return { ...e, theirs: disk };
}

/** "Use the new version": the editor holds `theirs`, and keeps the user's
 *  text as `mine` with the base it was typed over; a `mine` kept already,
 *  the user's own text, is never replaced. */
export function takeNewVersion(e: Editor): Editor {
  if (e.theirs === null) return e;
  const kept = e.mine !== null ? { mine: e.mine, was: e.was } : { mine: e.text, was: e.base };
  return { base: e.theirs, text: e.theirs, theirs: null, ...kept };
}

/** "Bring back mine": the user's text over the base they started from,
 *  measured against the newest version known, so a plain Save never
 *  replaces the version they took: the editor is told of it as theirs,
 *  unless their text is that version or it is back to where they started. */
export const bringBackMine = (e: Editor): Editor => (e.mine === null ? e : onDisk({ base: e.was ?? e.base, text: e.mine, theirs: null, mine: null, was: null }, e.base));

/** The `base` a save sends: the newest version the user was told of, so a
 *  later change of the file is caught again. */
export const baseOfSave = (e: Editor): string => e.theirs ?? e.base;

/** An editor that stays open after its save of `sent`: the file holds that now. */
export const savedAs = (e: Editor, sent: string): Editor => ({ ...e, base: sent, theirs: null });

/** The line that says the file changed, its text button, and what the main
 *  button reads; null when there is none. `showing` is the new version on screen. */
export function changedLine(name: string, e: Editor, showing: boolean): { text: string; action: string; main: string } | null {
  if (e.theirs !== null) {
    return showing
      ? { text: "This is the new version, read only. Yours is kept.", action: "Back to mine", main: "Use the new version" }
      : { text: `${name} changed while you were editing.`, action: "Show the new version", main: "Save mine anyway" };
  }
  if (e.mine !== null) return { text: "Now editing the new version.", action: "Bring back mine", main: "Save" };
  return null;
}

/** Whether the main button takes a click at `now`, its label last changed at `changedAt` (ms). */
export const takesClick = (changedAt: number, now: number): boolean => now - changedAt >= 1000;

/** A failed save's error, shown only under the file it was a save of. */
export const saveErrorUnder = (failed: { path: string; error: string } | null, path: string): string | null => (failed?.path === path ? failed.error : null);

/** The main button's last label, for the file it was shown for, and when it changed (ms; 0 is never). */
export interface MainLabel {
  path: string;
  label: string;
  at: number;
}

/** The main button's label record once it reads `label` for file `path` at
 *  `now`: a label change counts only for the file open when it changed, and
 *  a file newly opened starts unguarded. */
export function relabelled(last: MainLabel | null, path: string, label: string, now: number): MainLabel {
  if (!last || last.path !== path) return { path, label, at: 0 };
  return last.label === label ? last : { path, label, at: now };
}

/** [`takesClick`] for file `path`: a change of another file's label does not guard it. */
export const takesClickOn = (last: MainLabel | null, path: string, now: number): boolean => !last || last.path !== path || takesClick(last.at, now);

/** A purge of file `path` of teammate `t`'s memory, as the Memory tab names
 *  it, from its synced folder on every host (X127): its params, by the
 *  file's path in the team folder (`TEAM.md` is the workspace's), and what
 *  is asked first. Only the central host purges (`account.central` is
 *  null there), and only a synced teammate's files: null otherwise. A purge
 *  of `MEMORY.md` leaves its nightly copies in `history/`, so it says so. */
export function teamFilePurge(t: Pick<Teammate, "id" | "name" | "workspace" | "home" | "home_wait">, account: Pick<AccountInfo, "central"> | undefined, path: string): { params: TeamPurgeFolder; ask: ConfirmOptions } | null {
  if (!account || account.central !== null || !isSynced(t)) return null;
  const team = path === "TEAM.md";
  const where = team ? "This removes TEAM.md from the team folder on every host" : `This removes the file from ${t.name}'s folder on every host`;
  const log = path.startsWith("log/") ? "\n\nA line deleted from a day log comes back from the other hosts: purge the day to remove a secret written in it." : "";
  const nights = path === "MEMORY.md" ? "\n\nIts nightly copies keep what it held until each is purged on its own or ages out after 30 nights." : "";
  return {
    params: { kind: "team", workspace: t.workspace, path: team ? "TEAM.md" : `${t.id}/memory/${path}` },
    ask: {
      title: team ? "Purge TEAM.md?" : `Purge ${path} of ${t.name}?`,
      message: `${where}, along with its set-aside copies. Changes to it that other hosts haven't synced yet are removed too, and no copy is kept. It can't be undone.${log}${nights}`,
      action: "Purge file",
      variant: "danger",
      start: "cancel",
    },
  };
}
