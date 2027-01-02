// Teammates (X127) as the app keeps them: each host's, from `team.list`
// and `team.changed`, and the teammate whose page the main area shows.

import { create } from "zustand";
import { onDaemonEvent, rpc } from "./daemon";
import { EV, M, type LinkInfo, type TeamMoved, type BoardAsk, type SettingsAsk, type MemoryHit, type MemoryOverview, type Session, type TeamAsk, type TeamEvent, type TeamHire, type Teammate } from "./protocol";
import type { FileRead } from "./teamMemory";
import { errorToast, toast, useStore } from "./store";
import { type HomeCard, type TeamPatch, moveFailed, patched, stopTargets } from "./team";

interface TeamState {
  /** Teammates per host, in the order hired. */
  team: Record<string, Teammate[]>;
  /** What teammates asked each other per host (X131), oldest first. */
  asks: Record<string, TeamAsk[]>;
  /** The task changes teammates wait for the user to allow, per host (X132). */
  boardAsks: Record<string, BoardAsk[]>;
  /** The profile changes and hires agents wait for the user to allow, per host (X141). */
  settingsAsks: Record<string, SettingsAsk[]>;
  /** What teammates did per host (X135), oldest first. */
  activity: Record<string, TeamEvent[]>;
  /** Each teammate's memory as its Memory tab lists it (X133), by teammate. */
  memory: Record<string, MemoryOverview>;
  /** The teammate the main area shows instead of a session. */
  open: { host: string; id: string } | null;
  /** The workspace whose team overview the main area shows (X134). */
  overview: { host: string; workspace: string } | null;
  /** The workspace whose team wiki the main area shows (X142), and the page it opens on when one was asked for. */
  wiki: { host: string; workspace: string; page?: string } | null;
  /** The panel tab each teammate's page was last left on, by teammate id (1DE-70). */
  tabs: Record<string, string>;
}

export const useTeam = create<TeamState>(() => ({ team: {}, asks: {}, boardAsks: {}, settingsAsks: {}, activity: {}, memory: {}, open: null, overview: null, wiki: null, tabs: {} }));

const NONE: Teammate[] = [];
/** Whether a team page fills the main area: a teammate's page, the team
 *  overview (X134) or the team wiki (X142). The sidebar then marks no
 *  session row. */
export const teamPageShown = (t: Pick<TeamState, "open" | "overview" | "wiki">): boolean => !!t.open || !!t.overview || !!t.wiki;
export const teamOf = (s: TeamState, host: string | undefined): Teammate[] => (host ? s.team[host] : undefined) ?? NONE;
const NO_ASKS: TeamAsk[] = [];
const NO_BOARD_ASKS: BoardAsk[] = [];
export const boardAsksOf = (s: TeamState, host: string | undefined): BoardAsk[] => (host ? s.boardAsks[host] : undefined) ?? NO_BOARD_ASKS;
const NO_SETTINGS_ASKS: SettingsAsk[] = [];
export const settingsAsksOf = (s: TeamState, host: string | undefined): SettingsAsk[] => (host ? s.settingsAsks[host] : undefined) ?? NO_SETTINGS_ASKS;
const NO_EVENTS: TeamEvent[] = [];
export const activityOf = (s: TeamState, host: string | undefined): TeamEvent[] => (host ? s.activity[host] : undefined) ?? NO_EVENTS;
export const asksOf = (s: TeamState, host: string | undefined): TeamAsk[] => (host ? s.asks[host] : undefined) ?? NO_ASKS;

/** The tab a teammate's page opens on: the one it was left on when `shown`
 *  has it, else Work. */
export const panelTab = <T extends string>(s: Pick<TeamState, "tabs">, id: string, shown: readonly T[]): T | "Work" => shown.find((t) => t === s.tabs[id]) ?? "Work";
export const rememberTab = (id: string, tab: string) => useTeam.setState((s) => ({ tabs: { ...s.tabs, [id]: tab } }));
const forgetTabs = (tabs: Record<string, string>, gone: string[]): Record<string, string> => (gone.some((id) => id in tabs) ? Object.fromEntries(Object.entries(tabs).filter(([id]) => !gone.includes(id))) : tabs);

export async function loadTeam(host: string) {
  try {
    const team = await rpc<Teammate[]>(host, M.teamList);
    useTeam.setState((s) => {
      const open = s.open?.host === host && !team.some((t) => t.id === s.open!.id) ? null : s.open;
      // A teammate no host lists any more was let go elsewhere; an empty
      // list, as a reconnecting daemon may answer, forgets no one.
      const listed = (id: string) => team.some((n) => n.id === id) || Object.entries(s.team).some(([h, l]) => h !== host && l.some((n) => n.id === id));
      const gone = team.length === 0 ? [] : teamOf(s, host).filter((t) => !listed(t.id)).map((t) => t.id);
      return { team: { ...s.team, [host]: team }, open, tabs: forgetTabs(s.tabs, gone) };
    });
  } catch {
    // A daemon from before teammates has none.
    useTeam.setState((s) => ({ team: { ...s.team, [host]: [] } }));
  }
  // A daemon from before X131 knows no asks.
  const asks = await rpc<TeamAsk[]>(host, M.teamAsks).catch(() => []);
  const boardAsks = await rpc<BoardAsk[]>(host, M.teamBoardAsks).catch(() => []);
  // A daemon from before X141 keeps none.
  const settingsAsks = await rpc<SettingsAsk[]>(host, M.teamSettingsAsks).catch(() => []);
  // A daemon from before X135 keeps no activity.
  const activity = await rpc<TeamEvent[]>(host, M.teamActivity).catch(() => []);
  useTeam.setState((s) => ({ asks: { ...s.asks, [host]: asks }, boardAsks: { ...s.boardAsks, [host]: boardAsks }, settingsAsks: { ...s.settingsAsks, [host]: settingsAsks }, activity: { ...s.activity, [host]: activity } }));
}

/** Answers a teammate's ask to change a task; `always` allows its Board
 *  changes from now on. */
export function answerBoardAsk(host: string, id: string, allow: boolean, always = false) {
  useTeam.setState((s) => ({ boardAsks: { ...s.boardAsks, [host]: boardAsksOf(s, host).filter((a) => a.id !== id) } }));
  void rpc(host, M.teamBoardAnswer, { id, allow, always }).catch((e) => {
    errorToast(e);
    void loadTeam(host);
  });
}

/** Allows or denies a profile change or a hire an agent asked for (X141). */
export function answerSettingsAsk(host: string, id: string, allow: boolean) {
  useTeam.setState((s) => ({ settingsAsks: { ...s.settingsAsks, [host]: settingsAsksOf(s, host).filter((a) => a.id !== id) } }));
  void rpc(host, M.teamSettingsAnswer, { id, allow }).then(
    () => loadTeam(host),
    (e) => {
      errorToast(e);
      void loadTeam(host);
    },
  );
}

const keepMemory = (id: string, o: MemoryOverview) => useTeam.setState((s) => ({ memory: { ...s.memory, [id]: o } }));

/** Reads what a teammate's Memory tab lists. */
export async function loadMemory(host: string, id: string) {
  try {
    keepMemory(id, await rpc<MemoryOverview>(host, M.teamMemory, { id }));
  } catch (e) {
    errorToast(e);
  }
}

/** A file of a teammate's memory: its text, or why it could not be read. */
export const readMemory = (host: string, id: string, path: string): Promise<FileRead> =>
  rpc<{ text: string }>(host, M.teamMemoryRead, { id, path }).then(
    (r): FileRead => ({ state: "read", text: r.text }),
    (e): FileRead => ({ state: "failed", error: e instanceof Error ? e.message : String(e) }),
  );

/** Saves the user's edit of `MEMORY.md` or `TEAM.md` over `base`, the text
 *  the editor started from: `saved`, `stale` when the file holds something
 *  else now (nothing was written, and no toast says so: the editor does),
 *  or `failed`, with a toast. */
export async function saveMemory(host: string, id: string, path: string, text: string, base: string): Promise<"saved" | "stale" | "failed"> {
  try {
    keepMemory(id, await rpc<MemoryOverview>(host, M.teamMemoryWrite, { id, path, text, base }));
    return "saved";
  } catch (e) {
    if (e && typeof e === "object" && "code" in e && e.code === "stale") return "stale";
    errorToast(e);
    return "failed";
  }
}

/** Puts `MEMORY.md` back to what it was before the night of `day`. */
export async function restoreMemory(host: string, id: string, day: string): Promise<boolean> {
  try {
    keepMemory(id, await rpc<MemoryOverview>(host, M.teamMemoryRestore, { id, day }));
    toast("MEMORY.md restored");
    return true;
  } catch (e) {
    errorToast(e);
    return false;
  }
}

export const searchMemory = (host: string, id: string, query: string): Promise<MemoryHit[]> => rpc<MemoryHit[]>(host, M.teamMemorySearch, { id, query }).catch(() => []);

/** Drops a session that waits in a teammate's queue (X138). */
export function cancelQueued(host: string, id: string) {
  void rpc(host, M.teamQueueCancel, { id }).catch(errorToast);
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

/** The user confirms, in this Mac's app, what teammate `t` may reach on
 *  its new home here, at the number and with the access of `card` (X127). */
export async function confirmHome(host: string, t: Pick<Teammate, "id">, card: Pick<HomeCard, "epoch" | "access">) {
  try {
    await rpc(host, M.teamConfirmHome, { id: t.id, epoch: card.epoch, access: card.access });
  } catch (e) {
    errorToast(e);
  }
  await loadTeam(host);
}

/** Run here (X127): `central` gives `t` its home on `host`'s Mac, which
 *  then confirms it. When only the first works, the confirm card stays. */
export async function runHere(host: string, central: string, t: Pick<Teammate, "id" | "name">, card: Pick<HomeCard, "access">, wait = 500) {
  try {
    const link = await rpc<LinkInfo>(host, M.linkGet);
    const { teammate } = await rpc<TeamMoved>(central, M.teamMoveHome, { teammate: t.id, to: link.worker.id, epoch: 0 });
    const heard = () => teamOf(useTeam.getState(), host).find((m) => m.id === t.id)?.home_epoch === teammate.home_epoch;
    for (let i = 0; i < 40 && !heard(); i++) await new Promise((r) => setTimeout(r, wait)).then(() => loadTeam(host));
    if (heard()) return await confirmHome(host, t, { epoch: teammate.home_epoch ?? 0, access: card.access });
  } catch (e) {
    toast(moveFailed(e, t.name), "error");
  }
  await Promise.all([...new Set([host, central])].map(loadTeam));
}

/** Moves teammate `t`, as `host` lists it, to `host`'s Mac (X127): asked
 *  of the central host `central` with the home number the app saw. Says
 *  the answer's note (the old home offline) as given; a home that changed
 *  meanwhile is read again and said so. */
export async function moveTeammateHere(host: string, central: string, t: Pick<Teammate, "id" | "name" | "home_epoch">) {
  try {
    const link = await rpc<LinkInfo>(host, M.linkGet);
    const moved = await rpc<TeamMoved>(central, M.teamMoveHome, { teammate: t.id, to: link.worker.id, epoch: t.home_epoch ?? 0 });
    if (moved.note) toast(moved.note);
  } catch (e) {
    toast(moveFailed(e, t.name), "error");
  }
  await Promise.all([...new Set([host, central])].map(loadTeam));
}

/** Starts the teammate's chat when it has none, and returns its terminal. */
export async function startChat(host: string, id: string): Promise<number> {
  const { chat } = await rpc<{ chat: number }>(host, M.teamChat, { id });
  return chat;
}

export function openTeammate(host: string, id: string) {
  useTeam.setState({ open: { host, id }, overview: null, wiki: null });
  useStore.setState({ showArtifacts: false, showHistory: false });
}

/** Shows the team overview of a workspace in the main area. */
export function openOverview(host: string, workspace: string) {
  useTeam.setState({ open: null, overview: { host, workspace }, wiki: null });
  useStore.setState({ showArtifacts: false, showHistory: false });
}

/** Shows the team wiki of a workspace in the main area (X142), on `page`
 * when the host's list has it. */
export function openWiki(host: string, workspace: string, { page }: { page?: string } = {}) {
  useTeam.setState({ open: null, overview: null, wiki: { host, workspace, ...(page !== undefined && { page }) } });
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
    useTeam.setState((s) => ({ tabs: forgetTabs(s.tabs, [t.id]) }));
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
  // Follows the hosts the store keeps, not the window's host-status event:
  // at start the store lists hosts already connected, whose event came
  // before this listened, and the team never loaded.
  useStore.subscribe((s, p) => {
    if (s.hosts === p.hosts) return;
    for (const h of Object.values(s.hosts)) if (h.status === "connected" && p.hosts[h.id]?.status !== "connected") void loadTeam(h.id);
  });
  for (const h of Object.values(useStore.getState().hosts)) if (h.status === "connected") void loadTeam(h.id);
  // Opening a session, or another workspace, leaves the teammate's page.
  useStore.subscribe((s, p) => {
    const t = useTeam.getState();
    if ((s.selected !== p.selected || s.workspace !== p.workspace) && (t.open || t.overview || t.wiki)) useTeam.setState({ open: null, overview: null, wiki: null });
  });
}
