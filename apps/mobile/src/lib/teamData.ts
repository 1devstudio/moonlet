// Teammates as the phone keeps them (X134): each host's, what they asked
// each other, and the task changes that wait for the user.
import { create } from "zustand";
import { rpc } from "@desktop/lib/daemon";
import { type BoardAsk, M, type MemoryHit, type MemoryOverview, type TeamAsk, type TeamHire, type Teammate } from "@desktop/lib/protocol";
import { type TeamPatch, patched } from "@desktop/lib/team";

interface TeamData {
  team: Record<string, Teammate[]>;
  asks: Record<string, TeamAsk[]>;
  boardAsks: Record<string, BoardAsk[]>;
}

export const useTeamData = create<TeamData>(() => ({ team: {}, asks: {}, boardAsks: {} }));

const NONE: Teammate[] = [];
const NO_ASKS: TeamAsk[] = [];
const NO_BOARD_ASKS: BoardAsk[] = [];
export const teamOf = (s: TeamData, host: string): Teammate[] => s.team[host] ?? NONE;
export const asksOf = (s: TeamData, host: string): TeamAsk[] => s.asks[host] ?? NO_ASKS;
export const boardAsksOf = (s: TeamData, host: string): BoardAsk[] => s.boardAsks[host] ?? NO_BOARD_ASKS;

/** Reads a host's team. A daemon from before X134 refuses a phone: it has
 *  no teammates to show. */
export async function loadTeam(host: string) {
  const [team, asks, boardAsks] = await Promise.all([rpc<Teammate[]>(host, M.teamList).catch(() => NONE), rpc<TeamAsk[]>(host, M.teamAsks).catch(() => NO_ASKS), rpc<BoardAsk[]>(host, M.teamBoardAsks).catch(() => NO_BOARD_ASKS)]);
  useTeamData.setState((s) => ({ team: { ...s.team, [host]: team }, asks: { ...s.asks, [host]: asks }, boardAsks: { ...s.boardAsks, [host]: boardAsks } }));
}

/** Changes a teammate: shown at once, and read again when the host refuses. */
export async function updateTeammate(host: string, patch: TeamPatch) {
  useTeamData.setState((s) => ({ team: { ...s.team, [host]: patched(teamOf(s, host), patch) } }));
  try {
    await rpc(host, M.teamUpdate, patch);
  } finally {
    await loadTeam(host);
  }
}

export async function answerBoardAsk(host: string, id: string, allow: boolean, always = false) {
  useTeamData.setState((s) => ({ boardAsks: { ...s.boardAsks, [host]: boardAsksOf(s, host).filter((a) => a.id !== id) } }));
  try {
    await rpc(host, M.teamBoardAnswer, { id, allow, always });
  } finally {
    await loadTeam(host);
  }
}

/** The teammate's chat terminal, started when it has none. */
export const startChat = (host: string, id: string): Promise<number> => rpc<{ chat: number }>(host, M.teamChat, { id }).then((r) => r.chat);

export async function hire(host: string, req: TeamHire): Promise<Teammate> {
  const t = await rpc<Teammate>(host, M.teamHire, req);
  await loadTeam(host);
  return t;
}

export const memoryOf = (host: string, id: string) => rpc<MemoryOverview>(host, M.teamMemory, { id });
export const memoryFile = (host: string, id: string, path: string) => rpc<{ text: string }>(host, M.teamMemoryRead, { id, path }).then((r) => r.text);
/** X136: the phone edits and searches memory, lets a teammate go and
 *  takes a session over, as the Mac's app does. A save's `base` is the text
 *  its editor started from: a file that holds anything else now is refused
 *  as "stale" (X133). */
export const saveMemory = (host: string, id: string, path: string, text: string, base: string) => rpc<MemoryOverview>(host, M.teamMemoryWrite, { id, path, text, base });
export const searchMemory = (host: string, id: string, query: string) => rpc<MemoryHit[]>(host, M.teamMemorySearch, { id, query });
export async function letGo(host: string, id: string) {
  await rpc(host, M.teamLetGo, { id });
  await loadTeam(host);
}
/** Drops a session that waits in a teammate's queue (X138). */
export async function cancelQueued(host: string, id: string) {
  try {
    await rpc(host, M.teamQueueCancel, { id });
  } finally {
    await loadTeam(host);
  }
}
export const takeOver = (host: string, session: string) => rpc(host, M.teamTakeOver, { id: session });
export const restoreMemory = (host: string, id: string, day: string) => rpc<MemoryOverview>(host, M.teamMemoryRestore, { id, day });
