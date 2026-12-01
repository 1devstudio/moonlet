// The one seam of demo mode (X123): the phone's calls to its core for
// hosts, and its listeners for their events, go to the demo Mac instead.
// Everything else the app asks of the core (logging, haptics, Face ID, the
// camera) still goes there. The seam is in the wrappers vite.config.ts puts
// in place of `@tauri-apps/api/core` and `/event` (tauriCore.ts,
// tauriEvent.ts): the core's own `invoke` is read only.

import { RESET_FLAG } from "@desktop/lib/daemon";
import { routeCalls } from "./tauriCore";
import { routeEvents } from "./tauriEvent";
import { DemoError, DemoMac } from "./demoMac";
import { DEMO_MAC } from "./demoData";

/** The core's events that come from hosts. The demo Mac sends only
 * `daemon-event` (its hosts stay connected), but real ones of both must not reach the app. */
const HOST_EVENTS = new Set(["daemon-event", "host-status"]);

/** The core's commands that reach hosts: the demo Mac answers these. */
const HOST_CALLS = new Set(["host_list", "rpc", "send_input", "host_subscribe", "host_reconnect", "pair", "mac_forget"]);

/** Must match the refusal the spec gives. */
export const PAIR_REFUSED = "Leave the demo to pair your Mac.";

/** Frames terminal output as the core's output channel does: `[u32 id][u32 len][bytes]`. */
function frame(terminal: number, reset: boolean, text: string): ArrayBuffer {
  const bytes = new TextEncoder().encode(text);
  const buf = new ArrayBuffer(8 + bytes.length);
  const view = new DataView(buf);
  view.setUint32(0, reset ? terminal + RESET_FLAG : terminal);
  view.setUint32(4, bytes.length);
  new Uint8Array(buf, 8).set(bytes);
  return buf;
}

/** Without a core, as in a desktop browser: enough of one for `Channel`s. */
function standInCore() {
  const w = window as unknown as { __TAURI_INTERNALS__?: Record<string, unknown> };
  if (w.__TAURI_INTERNALS__) return;
  let next = 1;
  w.__TAURI_INTERNALS__ = {
    invoke: (cmd: string) => Promise.reject(new Error(`${cmd} is not available in the demo`)),
    transformCallback: () => next++,
    unregisterCallback: () => {},
  };
}

/** Puts the demo Mac between the app and its core. Call before the app starts.
 * `leave`: Forget on the demo Mac leaves the demo. */
export function installDemo(leave: () => void = () => {}) {
  standInCore();
  const listeners = new Map<string, Set<(e: { event: string; id: number; payload: unknown }) => void>>();
  let eventIds = 1;
  const dispatch = (event: string, payload: unknown) => {
    for (const fn of listeners.get(event) ?? []) fn({ event, id: eventIds++, payload });
  };
  const channels = new Map<string, { onmessage: (m: ArrayBuffer) => void }>();

  const mac = new DemoMac({
    event: (e) => dispatch("daemon-event", e),
    output: (host, terminal, reset, text) => channels.get(host)?.onmessage(frame(terminal, reset, text)),
  });

  const answer = async (cmd: string, a: Record<string, unknown>): Promise<unknown> => {
    switch (cmd) {
      case "host_list":
        return mac.hosts();
      case "rpc":
        try {
          return mac.call(a.host as string, a.method as string, (a.params ?? {}) as Record<string, unknown>);
        } catch (e) {
          // The core rejects with `{code, message}`, which `rpc` turns into a DaemonError.
          if (e instanceof DemoError) throw { code: e.code, message: e.message };
          throw { code: "failed", message: String(e) };
        }
      case "send_input":
        mac.input(a.host as string, a.session as number, a.data as string);
        return null;
      case "host_subscribe":
        channels.set(a.host as string, a.channel as { onmessage: (m: ArrayBuffer) => void });
        return null;
      case "pair":
        throw { code: "failed", message: PAIR_REFUSED };
      case "mac_forget":
        // Forgetting the demo Mac is leaving the demo; build-box has no Forget.
        if (a.id === DEMO_MAC) leave();
        return null;
      default:
        return null;
    }
  };

  routeCalls((cmd, args) => (HOST_CALLS.has(cmd) ? answer(cmd, args) : undefined));
  routeEvents((event, handler) => {
    if (!HOST_EVENTS.has(event)) return undefined;
    const set = listeners.get(event) ?? new Set();
    listeners.set(event, set);
    set.add(handler);
    return () => void set.delete(handler);
  });
}
