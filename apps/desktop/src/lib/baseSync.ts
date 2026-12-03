// The project's base branch against origin, as the sidebar's pull chip and
// popover show it, and pulling it on the other hosts that have the project
// (X13). Pure, so it is unit-tested.

import type { BaseStatus, Project } from "./protocol";
import { identityKey } from "./sidebar";

const commits = (n: number) => `${n} commit${n === 1 ? "" : "s"}`;

export interface BaseChip {
  kind: "behind" | "pulling" | "diverged";
  text: string;
  title: string;
}

/** The chip next to the project name, or `null` when there is nothing to pull. */
export function baseChip(st: BaseStatus | null | undefined, pulling: boolean): BaseChip | null {
  if (!st) return null;
  if (pulling) return { kind: "pulling", text: "pulling", title: `Pulling ${st.branch}` };
  if (st.behind === 0) return null;
  if (st.ahead > 0) return { kind: "diverged", text: "diverged", title: `${st.branch} can't be fast-forwarded` };
  return { kind: "behind", text: String(st.behind), title: `${st.branch} is ${commits(st.behind)} behind ${st.upstream}` };
}

/** What clicking the chip does. Hovering shows the details; a click pulls,
 *  unless the branch diverged and there is nothing to fast-forward. */
export function chipClick(chip: BaseChip | null): "pull" | "details" | null {
  if (chip?.kind === "behind") return "pull";
  if (chip?.kind === "diverged") return "details";
  return null;
}

/** "main is 3 commits behind origin" */
export function behindHeadline(st: BaseStatus): string {
  return `${st.branch} is ${commits(st.behind)} behind origin`;
}

/** The local-only commits of a diverged branch: "1 commit that isn't". */
export function aheadText(st: BaseStatus): string {
  return `${commits(st.ahead)} that ${st.ahead === 1 ? "isn't" : "aren't"}`;
}

/** Whether a host's projects fetch now: `minutes` is its "Fetch from
 *  origin" setting (0: manually), `last` the last timed fetch (X55). */
export function fetchDue(last: number | undefined, minutes: number, now: number): boolean {
  if (minutes <= 0) return false;
  return last === undefined || now - last >= minutes * 60_000;
}

/** After a fetch: pull without a click, when the host fast-forwards base
 *  branches automatically and the branch is only behind (X55). */
export function autoPulls(st: BaseStatus | null | undefined, pulling: boolean, fastForward: boolean): boolean {
  return fastForward && baseChip(st, pulling)?.kind === "behind";
}

export interface FetchInfo {
  /** Last successful fetch (ms). */
  fetchedAt: number | null;
  /** Why it fetched, such as "after PR #128 merged". */
  reason: string | null;
  /** The last fetch failed. */
  fetchError: string | null;
}

function ago(ms: number): string {
  if (ms < 60_000) return "just now";
  if (ms < 3_600_000) return `${Math.floor(ms / 60_000)} min ago`;
  return `${Math.floor(ms / 3_600_000)} h ago`;
}

/** The popover footer: "fetched just now · after PR #128 merged". */
export function fetchedLabel(f: FetchInfo, now: number): string {
  if (f.fetchError) return f.fetchedAt === null ? "couldn't fetch" : `couldn't fetch · fetched ${ago(now - f.fetchedAt)}`;
  if (f.fetchedAt === null) return "not fetched yet";
  return `fetched ${ago(now - f.fetchedAt)}${f.reason ? ` · ${f.reason}` : ""}`;
}

export function pullToast(branch: string, r: { pulled: number; head: string }): string {
  if (r.pulled === 0) return `${branch} is already up to date.`;
  return `Pulled ${commits(r.pulled)} into ${branch}. New sessions start from ${r.head.slice(0, 7)}.`;
}

/** The same project on the other connected hosts, matched by identity, to
 *  pull there too when the chip is clicked on `host`: every checkout of it,
 *  with its folder's name when a host has more than one. A project without
 *  a root commit is its host's alone. */
export function sameProjectElsewhere(
  host: string,
  project: Project,
  projects: Record<string, Project[]>,
  connected: (host: string) => boolean,
): { host: string; project: Project; folder: string | null }[] {
  const key = identityKey(project.identity);
  if (!key) return [];
  return Object.entries(projects).flatMap(([h, list]) => {
    if (h === host || !connected(h)) return [];
    const same = list.filter((p) => identityKey(p.identity) === key);
    return same.map((p) => ({ host: h, project: p, folder: same.length > 1 ? (p.path.split("/").filter(Boolean).pop() ?? p.path) : null }));
  });
}

/** How another host's pull ended. */
export type ElsewhereOutcome = { pulled: number } | { diverged: true } | { noUpstream: true } | { busy: true } | { error: string };

/** What another host does after fetching, from its fresh status: pull, or
 *  stop with an outcome. A failed fetch is not taken as up to date. */
export function afterFetch(st: BaseStatus | null): "pull" | ElsewhereOutcome {
  if (!st) return { noUpstream: true };
  if (st.fetch_error) return { error: `couldn't fetch ${st.upstream}` };
  const chip = baseChip(st, false);
  if (chip?.kind === "behind") return "pull";
  if (chip?.kind === "diverged") return { diverged: true };
  return { pulled: 0 };
}

/** One host's sentence in the other hosts' toast. */
export type ElsewherePull = { label: string; branch: string } & ElsewhereOutcome;

/** The other hosts' toast: "studio-mini: pulled 2 commits." per host.
 *  `branch` is the clicked project's; another host's branch is named only
 *  when it differs. */
export function elsewhereToast(branch: string, pulls: ElsewherePull[]): string {
  return pulls
    .map((r) => {
      const into = r.branch === branch ? "" : ` into ${r.branch}`;
      if ("error" in r) return `${r.label}: couldn't pull${into}: ${r.error.replace(/\.$/, "")}.`;
      if ("diverged" in r) return `${r.label}: ${r.branch} can't be fast-forwarded, nothing changed.`;
      if ("noUpstream" in r) return `${r.label}: ${r.branch} has no origin/${r.branch} to pull from.`;
      if ("busy" in r) return `${r.label}: already pulling ${r.branch}.`;
      if (r.pulled > 0) return `${r.label}: pulled ${commits(r.pulled)}${into}.`;
      return `${r.label}: ${into ? `${r.branch} ` : ""}already up to date.`;
    })
    .join(" ");
}

/** Where the pull popover opens: below the chip, or above it when the chip
 *  sits too low in the window for the popover to fit, so it stays visible.
 *  `maxHeight` caps it to the room on that side; the commit list scrolls. */
export function pullPopoverPlacement(
  chip: { top: number; bottom: number },
  winHeight: number,
  want = 300,
): { top: number; maxHeight: number } | { bottom: number; maxHeight: number } {
  const gap = 6;
  const margin = 8;
  const below = winHeight - chip.bottom - gap - margin;
  const above = chip.top - gap - margin;
  if (below >= want || below >= above) return { top: chip.bottom + gap, maxHeight: below };
  return { bottom: winHeight - chip.top + gap, maxHeight: above };
}

const shellQuote = (s: string) => (/^[\w./~@%+=:,-]+$/.test(s) ? s : `'${s.replace(/'/g, "'\\''")}'`);

/** The command the diverged popover offers to copy. moonlet only
 *  fast-forwards, so rebasing local commits is left to the user. */
export function rebaseCommand(st: BaseStatus, projectPath: string): string {
  if (st.checkout) return `git -C ${shellQuote(st.checkout)} pull --rebase`;
  const dir = shellQuote(projectPath);
  return `git -C ${dir} switch ${shellQuote(st.branch)} && git -C ${dir} pull --rebase`;
}

/** A session's PR went from not merged to merged between two polls, so its
 *  base branch on origin just moved. `prev` is `undefined` before the first
 *  poll; the host load fetches then anyway. */
export function justMerged(prev: { state: string } | null | undefined, next: { state: string } | null): boolean {
  return prev !== undefined && prev?.state !== "merged" && next?.state === "merged";
}

/** The projects to fetch after a host sends its project list again: the
 *  new ones, and those whose folder or base branch changed. The daemon also
 *  sends the list unchanged, on every account change from another member,
 *  and fetching all of them each time ran ssh to origin over and over. */
export function projectsToFetch(prev: Project[] | undefined, next: Project[]): string[] {
  const before = new Map((prev ?? []).map((p) => [p.id, p]));
  return next
    .filter((p) => {
      const old = before.get(p.id);
      return !old || old.path !== p.path || old.base_branch !== p.base_branch;
    })
    .map((p) => p.id);
}
