// Sessions follow the user between members (X73): where a session runs,
// what typing into another member's session does, and what Run only on…
// offers. The daemons move sessions; these say what the app shows.

import type { ChatImage } from "./attachments";
import type { Session, SessionOwner } from "./protocol";
import type { Selection } from "./store";

/** The mark at the end of a session's row: none for a session on this Mac
 * that is not kept here; the host for one running on another member, with
 * a pin when kept there with Run only on…, dimmed while that member is offline. */
export function hostMark(
  s: { pinned?: string | null },
  host: string,
  label: string,
  connected: boolean,
  offlineSince?: string,
): { server: boolean; pin: boolean; dim: boolean; tooltip: string } | null {
  const pin = !!s.pinned;
  if (host === "local") return pin ? { server: false, pin: true, dim: false, tooltip: "Kept on this Mac" } : null;
  const where = `${pin ? "Kept on" : "Running on"} ${label}`;
  return { server: true, pin, dim: !connected, tooltip: connected ? where : `${where} · offline${offlineSince ? ` since ${offlineSince}` : ""}` };
}

/** {@link hostMark} for a session row listed from `host`: the central host
 * is offline while this Mac's link cannot reach it (`unreachableSince`),
 * whatever the app's own connection to it says; another host goes by the
 * app's connection (`connected`). A copy of a session another member runs
 * (X88) names that member, as the copy says, and goes by its link. */
export function rowMark(
  s: { pinned?: string | null; owner?: SessionOwner },
  host: string,
  label: string,
  o: { connected: boolean; central: string | null; unreachableSince: number | null },
): ReturnType<typeof hostMark> {
  if (s.owner) {
    const since = s.owner.unreachable_since;
    return hostMark(s, host, s.owner.name, s.owner.reachable, s.owner.reachable || since == null ? undefined : offlineSince(since));
  }
  const cut = host === o.central && o.unreachableSince !== null ? o.unreachableSince : null;
  return hostMark(s, host, label, o.connected && cut === null, cut === null ? undefined : offlineSince(cut));
}

/** A session on its way between Macs (X73): its name, the member it comes
 * from by name, and the host it goes to (`local` for this Mac). */
export interface Moving {
  name: string;
  from: string;
  to: string;
}

/** What the window shows for the open session `selected`: the session as
 * its host lists it, or as the host it moves to lists it; while it moves
 * and neither lists it, as the old one has let go and the new one has not
 * taken it in yet, that it is on its way (`moving`, by session id); else
 * nothing. */
export function shownSession(
  selected: Selection | null,
  sessions: Record<string, Session[] | undefined>,
  moving: Record<string, Moving>,
): { host: string; session: Session } | { moving: Moving } | null {
  if (!selected) return null;
  const listed = (host: string) => sessions[host]?.find((s) => s.id === selected.session);
  const session = listed(selected.host);
  if (session) return { host: selected.host, session };
  const on = moving[selected.session];
  if (!on) return null;
  const there = listed(on.to);
  return there ? { host: on.to, session: there } : { moving: on };
}

/** The window's line for session `m` on its way, `toLabel` naming where it
 * goes. */
export const movingLine = (m: Moving, toLabel: string) => (m.to === "local" ? `Moving ${m.name} here from ${m.from}…` : `Moving ${m.name} to ${toLabel}…`);

/** Whether typing into a session listed from `host` brings it to this Mac:
 * `host` is another member of this Mac's account, and the session is not
 * kept there. A host outside the account is only talked to where it is. */
export function bringsHere(host: string, accounts: Record<string, { account?: string } | undefined>, s: { pinned?: string | null }): boolean {
  if (host === "local" || s.pinned) return false;
  const mine = accounts.local?.account;
  return !!mine && accounts[host]?.account === mine;
}

/** The composer's line while a typed message waits for the session to
 * move here. */
export const waitingLine = (owner: string) => `Moves here when ${owner}'s turn ends`;

/** Why session `name` can't come to this Mac, from the daemon's `reason`. */
export const cannotComeLine = (name: string, reason: string) => `${name} can't come to this Mac: ${/[.!?]$/.test(reason) ? reason : `${reason}.`}`;

/** Session `name` came here on `branch`, and this Mac's own commits went on
 * branch `keptOn`, as each side had commits the other lacked. */
export const keptOnLine = (name: string, keptOn: string, branch: string) =>
  `${name} is here. Its commits from this Mac are on ${keptOn}: merge that branch into ${branch} to keep them.`;

/** Asks `attempt` until the turn running where the session is has ended
 * (X73): an attempt that answers `busy`, or finds the link down for a
 * moment, is asked again every `everyMs`, for up to `waitMs`. `waiting` gets Move now, which asks once with `now`.
 * "done" once an attempt went through, "timeout" when the turn still runs
 * after the wait; any other error is thrown. */
export async function untilTurnEnds(o: {
  attempt: (now: boolean) => Promise<void>;
  waiting: (moveNow: () => void) => void;
  sleep: (ms: number) => Promise<void>;
  clock: () => number;
  waitMs: number;
  everyMs: number;
}): Promise<"done" | "timeout"> {
  const busy = (e: unknown) => !!e && typeof e === "object" && "code" in e && e.code === "busy";
  const later = (e: unknown) => busy(e) || (!!e && typeof e === "object" && "code" in e && (e.code === "disconnected" || e.code === "unreachable"));
  try {
    await o.attempt(false);
    return "done";
  } catch (e) {
    if (!busy(e)) throw e;
  }
  // Move now, once pressed: no attempt without `now` after it.
  let now: Promise<void> | null = null;
  const pressed = () => now;
  o.waiting(() => {
    now ??= o.attempt(true);
  });
  const until = o.clock() + o.waitMs;
  while (!pressed() && o.clock() < until) {
    await o.sleep(o.everyMs);
    if (pressed()) break;
    try {
      await o.attempt(false);
      // The turn ended first: Move now has nothing left to move.
      void pressed()?.catch(() => {});
      return "done";
    } catch (e) {
      if (!later(e)) throw e;
    }
  }
  const moving = pressed();
  if (moving) {
    await moving;
    return "done";
  }
  return "timeout";
}

/** A message typed into chat `terminal` that waits for its session to
 * move here. */
export interface WaitingMessage {
  terminal: number;
  text: string;
  images: ChatImage[];
}

/** One waiting message with `next`, typed into the same chat after it,
 * so both go when the session moves here, in order; null for another
 * chat's. */
export function joinWaiting(waiting: WaitingMessage, next: WaitingMessage): WaitingMessage | null {
  if (next.terminal !== waiting.terminal) return null;
  return { terminal: waiting.terminal, text: `${waiting.text}\n\n${next.text}`, images: [...waiting.images, ...next.images] };
}

/** The host that lists a session after Run only on… `to` (a worker id): this
 * Mac (`me`) or the central host. */
export function movedHost(o: { to: string; me: string | null; centralHost: string | null }): string | null {
  return o.to === o.me ? "local" : o.centralHost;
}

/** `HH:MM` of `ms`, as the user's clock shows it. */
function clock(ms: number): string {
  const d = new Date(ms);
  return `${String(d.getHours()).padStart(2, "0")}:${String(d.getMinutes()).padStart(2, "0")}`;
}

/** The line that says the central host is offline. */
export const offlineLine = (name: string, since: number) => `${name} is offline since ${clock(since)}`;

/** The time a member went offline, for a row's tooltip. */
export const offlineSince = (since: number) => clock(since);

/** Run only on…'s members (X73): this Mac and the central host, by
 * name, the one the session is kept on (`pinned`, a worker id) checked.
 * None without a central host. */
export function moveTargets(o: { thisMac: { id: string; label: string }; central: { id: string; label: string } | null; pinned: string | null }): { to: string; label: string; checked: boolean }[] {
  if (!o.central) return [];
  return [o.thisMac, o.central].map((m) => ({ to: m.id, label: `Run only on ${m.label}`, checked: o.pinned === m.id }));
}

/** What a session's menu offers to move it (X73): a Where it runs
 * submenu, with Bring to this Mac for a session the central host runs and
 * nobody kept anywhere, then Run only on this Mac and the central host;
 * Unpin when kept somewhere, and Take over anyway
 * while the central host, which runs it, has been offline 30 s or more and
 * this Mac holds a live copy of it (`copy`) to take it from. */
export function followMenu(o: {
  host: string;
  centralHost: string | null;
  me: string | null;
  meLabel: string;
  centralId: string | null;
  centralLabel: string;
  pinned: string | null;
  unreachableSince: number | null;
  now: number;
  copy: boolean;
}): (
  | { kind: "where"; label: string; bring: string | null; targets: { to: string; label: string; checked: boolean }[] }
  | { kind: "unpin" }
  | { kind: "take-over" }
)[] {
  if (!o.me || !o.centralId || !o.centralHost) return [];
  if (o.host !== "local" && o.host !== o.centralHost) return [];
  const targets = moveTargets({ thisMac: { id: o.me, label: o.meLabel }, central: { id: o.centralId, label: o.centralLabel }, pinned: o.pinned });
  const offline = o.unreachableSince !== null && o.now - o.unreachableSince >= 30_000;
  return [
    ...(offline
      ? []
      : [
          {
            kind: "where" as const,
            label: "Where it runs",
            // Kept somewhere, only Run only on moves it.
            bring: o.host === o.centralHost && !o.pinned ? "Bring to this Mac" : null,
            targets,
          },
        ]),
    ...(o.pinned && !offline ? [{ kind: "unpin" as const }] : []),
    ...(offline && o.host === o.centralHost && o.copy ? [{ kind: "take-over" as const }] : []),
  ];
}

/** The readiness mark's tooltip: why the central host could not continue
 * session `name` (X73); none when it could, or does not hold a copy. */
export function readyMark(r: { session?: string; ready: boolean; reason?: string | null } | undefined, central: string, name: string): string | null {
  if (!r || r.ready) return null;
  return `${central} could not continue ${name}: ${r.reason ?? "it is not ready"}.`;
}

/** A row of the central host's `session.ready` (X73). */
export type ReadyRow = { session: string; ready: boolean; reason?: string | null };

/** The readiness marks after asking `central` with `ask` (X73), by
 * session: none while there is no central host, it is not connected, or
 * it does not answer, so no mark stays from an earlier answer; null when
 * this Mac's central host (`current`) changed meanwhile, to drop the
 * answer. */
export async function readinessOf(o: {
  central: string | null;
  connected: boolean;
  ask: (central: string) => Promise<ReadyRow[]>;
  current: () => string | null;
}): Promise<Record<string, ReadyRow> | null> {
  if (!o.central || !o.connected) return {};
  let list: ReadyRow[] = [];
  try {
    list = await o.ask(o.central);
  } catch {
    // A central host from before X73 has no answer: no marks.
  }
  if (o.current() !== o.central) return null;
  return Object.fromEntries(list.map((r) => [r.session, r]));
}
