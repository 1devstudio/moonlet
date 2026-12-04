// Teammates (X127) as the app keeps them: each host's, from `team.list`
// and `team.changed`, and the teammate whose page the main area shows.

import { create } from "zustand";
import { onDaemonEvent, onHostStatus, rpc } from "./daemon";
import { EV, M, type Session, type TeamAsk, type TeamHire, type Teammate } from "./protocol";
import { errorToast, toast, useStore } from "./store";
import { type TeamPatch, patched, stopTargets } from "./team";

interface TeamState {
  /** Teammates per host, in the order hired. */
  team: Record<string, Teammate[]>;
  /** What teammates asked each other per host (X131), oldest first. */
  asks: Record<string, TeamAsk[]>;
  /** The teammate the main area shows instead of a session. */
  open: { host: string; id: string } | null;
}

export const useTeam = create<TeamState>(() => ({ team: {}, asks: {}, open: null }));

const NONE: Teammate[] = [];
export const teamOf = (s: TeamState, host: string | undefined): Teammate[] => (host ? s.team[host] : undefined) ?? NONE;
const NO_ASKS: TeamAsk[] = [];
export const asksOf = (s: TeamState, host: string | undefined): TeamAsk[] => (host ? s.asks[host] : undefined) ?? NO_ASKS;

export async function loadTeam(host: string) {
  try {
    const team = await rpc<Teammate[]>(host, M.teamList);
    useTeam.setState((s) => {
      const open = s.open?.host === host && !team.some((t) => t.id === s.open!.id) ? null : s.open;
      return { team: { ...s.team, [host]: team }, open };
    });
  } catch {
    // A daemon from before teammates has none.
    useTeam.setState((s) => ({ team: { ...s.team, [host]: [] } }));
  }
  // A daemon from before X131 knows no asks.
  const asks = await rpc<TeamAsk[]>(host, M.teamAsks).catch(() => []);
  useTeam.setState((s) => ({ asks: { ...s.asks, [host]: asks } }));
}

/** The user takes a session over from the teammate that started it. */
export async function takeOver(host: string, s: Pick<Session, "id" | "name">) {
  try {
    await rpc(host, M.teamTakeOver, { id: s.id });
    toast(`${s.name} is yours now`);
  } catch (e) {
    errorToast(e);
  }
}

/** Stops the teammate's chat and the agents of the sessions it started. */
export function stopAll(host: string, t: Teammate) {
  const st = useStore.getState();
  const terminals = st.terminals[host] ?? {};
  for (const id of stopTargets(t, st.sessions[host] ?? [], (id) => !!terminals[id]?.chat)) void rpc(host, M.chatInterrupt, { id }).catch(() => {});
}

/** Starts the teammate's chat when it has none, and returns its terminal. */
export async function startChat(host: string, id: string): Promise<number> {
  const { chat } = await rpc<{ chat: number }>(host, M.teamChat, { id });
  return chat;
}

export function openTeammate(host: string, id: string) {
  useTeam.setState({ open: { host, id } });
  useStore.setState({ showArtifacts: false, showHistory: false });
}

export async function hire(host: string, req: TeamHire): Promise<Teammate | null> {
  try {
    const t = await rpc<Teammate>(host, M.teamHire, req);
    await loadTeam(host);
    openTeammate(host, t.id);
    return t;
  } catch (e) {
    errorToast(e);
    return null;
  }
}

export const setPaused = (host: string, id: string, paused: boolean) => updateTeammate(host, { id, paused });

/** Saves a change to a teammate, shown at once. A change the daemon
 *  refuses is undone by reading the team again. */
export function updateTeammate(host: string, patch: TeamPatch) {
  useTeam.setState((s) => ({ team: { ...s.team, [host]: patched(teamOf(s, host), patch) } }));
  void rpc(host, M.teamUpdate, patch).catch((e) => {
    errorToast(e);
    void loadTeam(host);
  });
}

export async function letGo(host: string, t: Teammate) {
  try {
    await rpc(host, M.teamLetGo, { id: t.id });
    toast(`Let ${t.name} go; the sessions ${t.name} started are kept`);
  } catch (e) {
    errorToast(e);
  }
}

let started = false;

export function startTeam() {
  if (started) return;
  started = true;
  void onDaemonEvent((e) => {
    if (e.name === EV.teamChanged) void loadTeam(e.host);
  });
  void onHostStatus((h) => {
    if (h.status === "connected") void loadTeam(h.id);
  });
  for (const h of Object.values(useStore.getState().hosts)) if (h.status === "connected") void loadTeam(h.id);
  // Opening a session, or another workspace, leaves the teammate's page.
  useStore.subscribe((s, p) => {
    if ((s.selected !== p.selected || s.workspace !== p.workspace) && useTeam.getState().open) useTeam.setState({ open: null });
  });
}
