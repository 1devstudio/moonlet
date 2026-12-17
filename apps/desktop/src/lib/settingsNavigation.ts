// Moving around the settings page (X43). A workspace or project page with
// unsaved edits sets a leave guard, so going elsewhere asks first (X8's
// discard confirm), from the nav, the close button, Esc or an entry point.
// While the page saves, going elsewhere waits until the save has ended.

import { askConfirm } from "./confirm";
import { routeFocus, routeKey, type SettingsRoute } from "./settingsPage";
import { useStore } from "./store";

/** What leaving the current page does: go, ask with `message`, or wait until
 * a save that is running has ended (`saveEnded`). */
export type LeaveGuard = () => { state: "close" | "ask" | "wait"; message: string };

let guard: LeaveGuard | null = null;
/** Where the last click made during a save goes once it ended; wrapped, since
 * a null `next` closes the page. */
let waiting: { next: SettingsRoute | null } | null = null;

export function setLeaveGuard(g: LeaveGuard | null) {
  guard = g;
  // A waiting click never outlives the page it was made on.
  waiting = null;
}

/** Opens `next` (null closes the page) once a running save has ended and
 * unsaved edits are dealt with. */
export async function goSettings(next: SettingsRoute | null): Promise<void> {
  // The last click counts, one on the open page (staying) included.
  waiting = null;
  // The page already open: nothing is left, so nothing to ask.
  const open = useStore.getState().settingsPage;
  if (next && open && routeKey(next) === routeKey(open) && !routeFocus(next)) return;
  const g = guard?.();
  if (g?.state === "wait") {
    waiting = { next };
    return;
  }
  if (g?.state === "ask") {
    const discard = await askConfirm({ title: "Discard changes", message: g.message, action: "Discard", cancel: "Keep editing", variant: "danger" });
    if (!discard) return;
  }
  useStore.setState({ settingsPage: next });
}

/** Called by a page when its save ended, failed or not: the click waiting for
 * it takes effect as if made now. Undefined when none waited. */
export function saveEnded(): Promise<void> | undefined {
  return waiting ? goSettings(waiting.next) : undefined;
}
