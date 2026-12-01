// `@tauri-apps/api/event` for the phone app (vite.config.ts aliases it
// here): the real module, with one seam in `listen` for demo mode (X123),
// whose demo Mac sends the hosts' events in place of the core.

import { listen as coreListen, type EventCallback, type Options, type UnlistenFn } from "tauri-real:event";

export * from "tauri-real:event";

/** Listens for `event` in place of the core, or returns undefined to let the core. */
type Route = (event: string, handler: EventCallback<unknown>) => UnlistenFn | undefined;
let route: Route | null = null;

/** Puts `r` in front of the core for every `listen`; null takes it away. */
export function routeEvents(r: Route | null) {
  route = r;
}

export async function listen<T>(event: string, handler: EventCallback<T>, options?: Options): Promise<UnlistenFn> {
  return route?.(event, handler as EventCallback<unknown>) ?? coreListen<T>(event, handler, options);
}
