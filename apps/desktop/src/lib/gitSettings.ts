// Settings › Git (X55): each host's daemon keeps its own Git settings in
// `~/.moonlet/git.toml`. Pure helpers for the page and the dialogs that
// follow them.

import type { AccountInfo, GitSettings, HostInfo, PullRequest, UnpushedWork, WorkerSettingsEntry } from "./protocol";
import { tildePath } from "./profiles";
import { withoutBidi } from "./teamWiki";

export const DEFAULT_GIT_SETTINGS: GitSettings = {
  branch_prefix: "moonlet/",
  start_from: "local",
  archive_worktree: "remove",
  archive_branch: "merged",
  delete_remote_branch: false,
  warn_unpushed: true,
  stage_all: true,
  draft_prs: false,
  fetch_minutes: 5,
  fast_forward_base: false,
  archive_on_merge: false,
  archive_on_close: false,
  auto_fix_prs: false,
};

/** A host's Git settings: what its daemon keeps, else the defaults (not
 * loaded yet, or `null` for a daemon too old to know them). */
export function gitSettingsOf(all: Record<string, GitSettings | null | undefined>, host: string): GitSettings {
  return { ...DEFAULT_GIT_SETTINGS, ...all[host] };
}

/** The Host switch: This Mac, then each connected remote host. */
export function gitHosts(hosts: Record<string, HostInfo>): { id: string; label: string }[] {
  const remote = Object.values(hosts).filter((h) => h.remote && h.status === "connected");
  return [{ id: "local", label: "This Mac" }, ...remote.map((h) => ({ id: h.id, label: h.label || h.id }))];
}

/** Whether a host's account has other Macs (X68): it has a central host, or
 *  is one with members. `members` is its `worker.settings`, itself first;
 *  null until read. Every host is in an account, also one alone. */
export const hasOtherMacs = (account: Pick<AccountInfo, "account" | "central"> | undefined, members: WorkerSettingsEntry[] | null) => !!account && (account.central !== null || (members?.length ?? 0) > 1);

/** The page's heading (X55): with other Macs in the account, a change to the
 *  branch prefix or the archive settings counts on all of them. */
export const gitHeading = (otherMacs: boolean) =>
  otherMacs
    ? "Branches, worktrees and archiving. A change to the branch prefix or the archive settings counts on all your Macs. The rest each Mac keeps its own, so sessions an agent opens follow them too."
    : "Branches, worktrees and archiving. Each host keeps its own, so sessions an agent opens follow them too.";

/** What the page shows of `g` on a member (X127): an archive field asked of
 *  the central host shows the value asked, and waits until the central
 *  host takes it over. `central` is its name, null when not known. */
export function gitShown(g: GitSettings, central: string | null): { values: GitSettings; waiting: (field: keyof GitSettings) => string | null } {
  const asked = g.asked ?? {};
  return {
    values: { ...g, ...(asked as Partial<GitSettings>) },
    waiting: (field) => (field in asked ? `Waiting for ${(central && withoutBidi(central).trim()) || "the central host"} to take this change.` : null),
  };
}

/** Where to change the branch prefix and the archive settings of `h`, when
 *  its daemon refuses them from this app (X55): another Mac over the
 *  tailnet. Null for this Mac and an SSH host, which take them. */
export const setThereText = (h: HostInfo | undefined) => (h?.kind === "tailnet" ? `Change these in moonlet on ${withoutBidi(h.label).trim() || h.id}.` : null);

/** The line above the archive settings of `host` (X55): where to change them
 *  (`setThere`), or on this Mac that a change counts on its other Macs. */
export const archiveHint = (host: string, setThere: string | null, otherMacs: boolean) => setThere ?? (host === "local" && otherMacs ? "A change here counts on all your Macs." : null);

export const tooOldText = (host: string) => `${host}'s moonletd is too old for Git settings. Reinstall the helper from Hosts.`;

/** Why git would reject branches named `<prefix>…`, or "". The daemon
 * checks the same. */
export function prefixError(p: string): string {
  if (/[\s\x00-\x1f\x7f~^:?*[\\]/.test(p)) return "Branch names cannot hold spaces or ~ ^ : ? * [ \\";
  if (p.includes("..") || p.includes("//") || p.includes("@{")) return "Branch names cannot hold .., // or @{";
  if (/^[/.-]/.test(p)) return "Start with a letter or digit.";
  // The last part goes on with the session's name.
  const parts = p.split("/");
  if (parts.some((part, i) => part.startsWith(".") || (i < parts.length - 1 && part.endsWith(".lock")))) return "No part can start with . or end with .lock";
  return "";
}

/** The branch an example session would get with `prefix`. */
export const branchPreview = (prefix: string) => `${prefix}add-search-to-the-product-list`;

/** The composer's item for starting where the host's settings say. */
export const defaultStartLabel = (base: string, from: GitSettings["start_from"]) => `Start from ${from === "origin" ? `origin/${base}` : base} (default)`;

/** "Fetch from origin" as the page and search show it: minutes, or Manually for 0. */
export const fetchLabel = (minutes: number) => (minutes > 0 ? `${minutes} min` : "Manually");

/** The choices of "Fetch from origin": 5 min, 15 min and Manually, with an
 * interval set in git.toml by hand in its place among them. */
export function fetchOptions(current: number): { id: string; label: string }[] {
  const minutes = [5, 15, 0];
  if (!minutes.includes(current)) minutes.splice(current < 15 ? 1 : 2, 0, current);
  return minutes.map((m) => ({ id: String(m), label: fetchLabel(m) }));
}

/** The host's worktrees folder, from `daemon.info`; a daemon from before
 * `data_dir` keeps them in `~/.moonlet`. */
export const worktreesFolder = (info: { home: string; data_dir?: string }) => `${info.data_dir || `${info.home}/.moonlet`}/worktrees`;

/** Where sessions' worktrees go, as the page shows it. */
export const worktreesText = (folder: string, home: string) => `${tildePath(folder, home)}/‹project›/‹session›`;

/** "Local branch" choices, as the page and search show them. */
export const ARCHIVE_BRANCHES: { id: GitSettings["archive_branch"]; label: string; hint: string }[] = [
  { id: "ask", label: "Ask each time", hint: "The archive prompt asks with a checkbox." },
  { id: "keep", label: "Keep", hint: "The branch stays; unarchiving checks it out again." },
  { id: "merged", label: "Delete when its PR merged", hint: "Deleted when its PR merged on GitHub, kept otherwise." },
  { id: "always", label: "Always delete", hint: "Deleted with git branch -D, merged or not." },
];

/** What archiving a session will do, before the prompt asks (X55). */
export interface ArchivePlan {
  removeWorktree: boolean;
  /** `ask`: the prompt's "Also delete the branch" decides. */
  branch: "ask" | "keep" | "delete";
  /** Why the branch is kept or deleted, for the prompt. */
  why: "policy" | "merged" | "not-merged";
  /** Delete it on origin too when it is deleted here. */
  remote: boolean;
}

/** The plan for archiving a session on `branch`, whose PR is in `prState`
 * (`merged`, `open`…, or none). The project's base branch is never deleted,
 * nor a branch still checked out in a kept folder. */
export function archivePlan(g: GitSettings, prState: string | null | undefined, branch: string, base: string): ArchivePlan {
  const removeWorktree = g.archive_worktree !== "keep";
  const merged = prState === "merged";
  const remote = g.delete_remote_branch && merged;
  if (!removeWorktree || branch === base) return { removeWorktree, branch: "keep", why: "policy", remote: false };
  switch (g.archive_branch) {
    case "ask":
      return { removeWorktree, branch: "ask", why: "policy", remote };
    case "keep":
      return { removeWorktree, branch: "keep", why: "policy", remote: false };
    case "always":
      return { removeWorktree, branch: "delete", why: "policy", remote };
    default:
      return merged ? { removeWorktree, branch: "delete", why: "merged", remote } : { removeWorktree, branch: "keep", why: "not-merged", remote: false };
  }
}

/** `session.archive`'s flags for `plan`, with the prompt's checkbox. After
 * Push, then archive (`pushed`) the branch stays on origin: the push just
 * saved commits there that the merged PR doesn't have. */
export function archiveFlags(plan: ArchivePlan, checked: boolean, pushed = false) {
  const del = plan.branch === "delete" || (plan.branch === "ask" && checked);
  return { remove_worktree: plan.removeWorktree, delete_branch: del, delete_remote: del && plan.remote && !pushed };
}

/** `git.unpushed`'s and `git.push`'s params for a session: its own branch,
 * which archiving deletes even when an agent checked out another, and its
 * merged PR's head, which GitHub keeps after a squash merge (X55). */
export function unpushedParams(ws: { path: string; branch: string }, pr: PullRequest | null | undefined) {
  return { path: ws.path, branch: ws.branch, ...(pr?.state === "merged" && pr.head_oid ? { merged_head: pr.head_oid } : {}) };
}

/** The archive prompt's box of work only on this machine (X55). */
export interface UnpushedView {
  heading: string;
  /** The first 8 uncommitted files. */
  files: UnpushedWork["files"];
  /** Uncommitted files past those. */
  more: number;
  summary: string;
  /** Pushing would save it all: commits, no uncommitted files, and none
   *  on a detached HEAD that no branch has (`git.push` refuses those). */
  canPush: boolean;
}

const MAX_FILES = 8;
const plural = (n: number, one: string, many: string) => `${n} ${n === 1 ? one : many}`;

/** What archiving with `plan` would take that is only on `host` ("this Mac", or a host's name), or null.
 * While `warn` ("Warn before losing unpushed work") is on: uncommitted
 * files with a removed folder, and commits not pushed when the folder is
 * removed or the branch deleted. Off, only commits that exist nowhere else
 * and that the archive loses (see `lostCommits`). Under Ask each time the
 * commits are marked as lost if the branch is deleted. */
export function unpushedView(work: UnpushedWork, plan: ArchivePlan, branch: string, host: string, warn = true): UnpushedView | null {
  const files = warn && plan.removeWorktree ? work.files : [];
  const commits = lostCommits(work, plan, warn);
  if (!files.length && !commits) return null;
  const parts = [...(files.length ? [plural(files.length, "uncommitted file", "uncommitted files")] : []), ...commitLines(work, plan, warn, `not pushed to ${work.upstream ?? `origin/${branch}`}`)];
  return {
    heading: `This work is only on ${host}`,
    files: files.slice(0, MAX_FILES),
    more: Math.max(0, files.length - MAX_FILES),
    summary: parts.join(" · "),
    canPush: !files.length && commits > 0 && !work.off_branch,
  };
}

/** The archive's lines for the commits `lostCommits` counts: those on the
 * branch "<n> commits <notPushed>" (under Ask each time, "…, lost if the
 * branch is deleted"), and a detached HEAD's that no branch has "<n>
 * commits on no branch", which go with the folder, ticked or not. */
export function commitLines(work: UnpushedWork, plan: ArchivePlan, warn: boolean, notPushed: string): string[] {
  const total = lostCommits(work, plan, warn);
  const loose = Math.min(work.off_branch ?? 0, total);
  const ask = plan.branch === "ask" ? ", lost if the branch is deleted" : "";
  return [...(total > loose ? [`${plural(total - loose, "commit", "commits")} ${notPushed}${ask}`] : []), ...(loose ? [`${plural(loose, "commit", "commits")} on no branch`] : [])];
}

/** The commits the archive prompt lists for `plan`. While `warn` is on,
 * all of them when the folder is removed or the branch may be deleted.
 * Off, those that exist nowhere else and that the archive loses: the
 * branch's when it may be deleted; with it kept, only a detached HEAD's
 * that no branch has (all of them from an older daemon, which can't tell
 * them apart). */
export function lostCommits(work: UnpushedWork, plan: ArchivePlan, warn = true): number {
  if (plan.branch !== "keep") return work.commits;
  if (!plan.removeWorktree) return 0;
  return warn ? work.commits : (work.off_branch ?? work.commits);
}
