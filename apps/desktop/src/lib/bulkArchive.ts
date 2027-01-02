// The one confirm for archiving several sessions (X106): what happens to
// their folders and branches, and a note per session on what would be lost
// or stopped. Pure, as the single archive prompt in confirmOptions.ts is.

import type { BulkSession, ConfirmOptions } from "./confirmOptions";
import { archiveFlags, commitLines, lostCommits, unpushedView, type ArchivePlan } from "./gitSettings";
import type { AgentState, SessionProcesses, UnpushedWork } from "./protocol";
import { stoppedByStopAll } from "./sessionProcesses";

/** One picked session as the host told about it: `work` and `running` are
 * null when the host could not say, or was not asked. */
export interface BulkArchiveItem {
  name: string;
  /** Where its work is, as the prompt names it: "this Mac", or the host's label. */
  where: string;
  state: AgentState | null;
  plan: ArchivePlan;
  /** Its host's "Warn before losing unpushed work" (default on): off, only
   *  commits that exist nowhere else are listed. */
  warn?: boolean;
  work: UnpushedWork | null;
  running: SessionProcesses | null;
}

const plural = (n: number, one: string, many: string) => `${n} ${n === 1 ? one : many}`;

/** Work only on this machine the archive would take, as X55 counts it. */
function onlyHere(i: BulkArchiveItem): { files: number; commits: number; canPush: boolean } | null {
  const view = i.work && unpushedView(i.work, i.plan, "", "", i.warn ?? true);
  if (!view) return null;
  const files = view.files.length + view.more;
  return { files, commits: lostCommits(i.work!, i.plan, i.warn ?? true), canPush: view.canPush };
}

function note(i: BulkArchiveItem): { note: string; warn: boolean } {
  const lost = onlyHere(i);
  if (lost) {
    const parts = [...(lost.files ? [plural(lost.files, "uncommitted file", "uncommitted files")] : []), ...commitLines(i.work!, i.plan, i.warn ?? true, "not pushed")];
    return { note: parts.join(", "), warn: true };
  }
  if (i.state === "working") return { note: "agent working, stops", warn: true };
  if (i.state === "blocked") return { note: "needs input, stops", warn: true };
  const running = i.running ? [...stoppedByStopAll(i.running), ...i.running.leftovers] : [];
  if (running.length) {
    const names = [...new Set(running.map((p) => p.name))];
    return { note: `${names.join(", ")} still ${running.length === 1 ? "runs" : "run"}, stops`, warn: false };
  }
  if (i.state === "done") return { note: "done", warn: false };
  if (i.state === "error") return { note: "failed", warn: false };
  return { note: "", warn: false };
}

function folderLine(items: BulkArchiveItem[]): string {
  const removed = items.filter((i) => i.plan.removeWorktree).length;
  if (removed === items.length) return "Their terminals stop and their worktree folders are removed.";
  if (removed === 0) return "Their terminals stop; their worktree folders stay on disk.";
  return "Their terminals stop; worktree folders are removed or kept by each host's Git settings.";
}

function branchLine(items: BulkArchiveItem[], checked: boolean): string {
  const deleted = items.filter((i) => archiveFlags(i.plan, checked).delete_branch).length;
  if (deleted === 0) return " Branches are kept.";
  if (deleted === items.length) return " Their branches are deleted too.";
  return ` ${deleted} of their branches ${deleted === 1 ? "is" : "are"} deleted, the others kept.`;
}

/** What the push first saves (the design's line under the list): the one
 * session's work and where, or how many have work only on their host. */
function lostLine(items: BulkArchiveItem[], push: string): string {
  const lost = items.flatMap((i) => {
    const here = onlyHere(i);
    return here ? [{ i, here }] : [];
  });
  if (!lost.length) return "";
  const canPush = lost.every((l) => l.here.canPush);
  const one = lost[0];
  const work = [...(one.here.files ? [plural(one.here.files, "uncommitted file", "uncommitted files")] : []), ...(one.here.commits ? [plural(one.here.commits, "commit", "commits")] : [])].join(" and ");
  const what = lost.length === 1 ? `${one.i.name} has ${work} only on ${one.i.where}` : `${lost.length} sessions have work only on their host`;
  if (canPush) return ` ${what}: ${push} saves them to origin first.`;
  return lost.some((l) => l.here.files) ? ` ${what}: commit them to push them first.` : ` ${what}: put them on a branch to push them first.`;
}

/** The confirm for archiving `items` at once (X106). */
export function bulkArchivePrompt(items: BulkArchiveItem[]): ConfirmOptions & { sessions: BulkSession[] } {
  const lost = items.map(onlyHere).filter((x) => x !== null);
  const deletes = (checked: boolean) => items.some((i) => archiveFlags(i.plan, checked).delete_branch);
  const push = `Push ${lost.length}, then archive all`;
  return {
    title: `Archive ${items.length} sessions`,
    message: (checked) => `${folderLine(items)}${branchLine(items, checked)}${lostLine(items, push)}`,
    action: lost.length ? "Archive anyway" : `Archive ${items.length}`,
    variant: (checked) => (lost.length || deletes(checked) ? "danger" : "primary"),
    ...(items.some((i) => i.plan.branch === "ask") && { checkbox: { label: "Also delete the branches" } }),
    ...(lost.length > 0 && { alt: lost.every((l) => l.canPush) ? { label: push } : { label: push, disabled: lost.some((l) => l.files) ? "Commit the changes first" : "Put the commits on a branch first" } }),
    sessions: items.map((i) => ({ name: i.name, state: i.state, ...note(i) })),
  };
}
