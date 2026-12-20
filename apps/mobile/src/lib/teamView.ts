// Teammates on the phone (X134): the Team section of Sessions, a teammate's
// page and its tabs. What a row, a Work line or a limit says comes from the
// desktop's `lib/team`; this adds what only the phone decides.
import type { AgentState, BoardAsk, Teammate } from "@desktop/lib/protocol";
import { type TeamRow, homeWaitTitle, isSynced, teamRows } from "@desktop/lib/team";
import { type WorkspaceRef, isShown } from "@desktop/lib/workspaces";

export type TeammateTab = "chat" | "work" | "routines" | "memory";
export const TEAMMATE_TABS: readonly { id: TeammateTab; label: string }[] = [
  { id: "chat", label: "Chat" },
  { id: "work", label: "Work" },
  { id: "routines", label: "Routines" },
  { id: "memory", label: "Memory" },
];

export interface PhoneTeammate {
  host: string;
  row: TeamRow;
}

interface HostTeam {
  status: string;
  account?: string;
  team: readonly Teammate[];
  boardAsks: readonly Pick<BoardAsk, "teammate">[];
  states: Readonly<Record<number, AgentState | undefined>>;
}

/** The Team section: the teammates of the workspace shown, or of every
 *  one, on connected hosts, each host's in the order hired. A teammate
 *  lives on one host, so a workspace on several members lists them all.
 *  A synced one (X127) is listed by every member of its account: it is
 *  shown once, from the host that runs it, else the first that lists it. */
export function shownTeam(hosts: Readonly<Record<string, HostTeam>>, shown: WorkspaceRef | null): PhoneTeammate[] {
  const all = Object.entries(hosts).flatMap(([host, h]) => {
    if (h.status !== "connected") return [];
    const workspaces = [...new Set(h.team.map((t) => t.workspace))].filter((id) => !shown || isShown(shown, host, id, h.account));
    return workspaces.flatMap((id) =>
      teamRows(h.team, id, h.states, h.boardAsks).map((row) => {
        const t = h.team.find((m) => m.id === row.id);
        return { host, row, synced: !!t && isSynced(t) && h.account !== undefined ? `${h.account}/${row.id}` : null, here: t?.runs_here !== false };
      }),
    );
  });
  const keep = (e: (typeof all)[number]) => {
    if (e.synced === null) return true;
    const same = all.filter((o) => o.synced === e.synced);
    return e === (same.find((o) => o.here) ?? same[0]);
  };
  return all.filter(keep).map(({ host, row }) => ({ host, row }));
}

/** What the chat's place says while there is no chat to show: paused,
 *  where it runs or what its home waits for (X127), else that it starts. */
export function chatWaitLine(t: Teammate): string {
  if (t.paused) return `${t.name} is paused. Resume to chat.`;
  return homeWaitTitle(t) ?? `Starting ${t.name}'s chat…`;
}

/** The line under a teammate's name on its page. */
export function teammateLine(t: Pick<Teammate, "role" | "reports_to">, team: readonly Pick<Teammate, "id" | "name">[]): string {
  const boss = t.reports_to ? team.find((m) => m.id === t.reports_to)?.name : undefined;
  return `${t.role} · reports to ${boss ?? "you"}`;
}

/** How long an ask has waited: "Waiting 4 min". */
export function waited(at: number, now: number): string {
  const min = Math.floor((now - at) / 60_000);
  if (min < 1) return "Waiting";
  return min < 60 ? `Waiting ${min} min` : `Waiting ${Math.floor(min / 60)} h`;
}

/** What a row's end says to a screen reader, and whether it draws the
 *  needs-input dot. */
export function rowEnd(end: TeamRow["end"]): { label: string; needs: boolean } {
  switch (end) {
    case "ask":
      return { label: "Needs input", needs: true };
    case "working":
      return { label: "Working", needs: false };
    case "paused":
      return { label: "Paused", needs: false };
    case "limit":
      return { label: "At the daily limit", needs: false };
    default:
      return { label: "Resting", needs: false };
  }
}

type Named = { id: string; name: string };

/** The Hire sheet's projects (X136): "Every project" while none is
 *  picked, then each project of the workspace. */
export function hireProjectPicks(picked: readonly string[], projects: readonly Named[]): { id: string; label: string; on: boolean }[] {
  return [{ id: "", label: "Every project", on: picked.length === 0 }, ...projects.map((p) => ({ id: p.id, label: p.name, on: picked.includes(p.id) }))];
}

/** The picked projects after a tap, in the workspace's order; "Every
 *  project" (`""`) picks none, which means all of them. */
export function pickHireProject(picked: readonly string[], projects: readonly Named[], id: string): string[] {
  if (!id) return [];
  const on = new Set(picked);
  if (!on.delete(id)) on.add(id);
  return projects.map((p) => p.id).filter((p) => on.has(p));
}

/** What the Hire sheet says the teammate may work in. */
export function hireProjectsNote(name: string, picked: readonly string[], projects: readonly Named[]): string {
  const who = name.trim() || "The teammate";
  const names = projects.filter((p) => picked.includes(p.id)).map((p) => p.name);
  if (names.length === 0) return `${who} may work in every project of the workspace, new ones too.`;
  const list = names.length === 1 ? names[0] : `${names.slice(0, -1).join(", ")} and ${names.at(-1)}`;
  return `${who} may work in ${list} only.`;
}
