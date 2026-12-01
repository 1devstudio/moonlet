// `@tauri-apps/api/core` for the phone app (vite.config.ts aliases it here):
// the real module, with one seam in `invoke`. Demo mode (X123) routes the
// calls that reach hosts to the demo Mac through it; the core defines its
// own `invoke` read only, so the seam has to be on this side.

import { invoke as coreInvoke, type InvokeArgs, type InvokeOptions } from "tauri-real:core";

export * from "tauri-real:core";

/** Answers a call in place of the core, or returns undefined to let the core answer. */
type Route = (cmd: string, args: Record<string, unknown>) => Promise<unknown> | undefined;
let route: Route | null = null;

/** Puts `r` in front of the core for every `invoke`; null takes it away. */
export function routeCalls(r: Route | null) {
  route = r;
}

export function invoke<T>(cmd: string, args?: InvokeArgs, options?: InvokeOptions): Promise<T> {
  const routed = route?.(cmd, (args ?? {}) as Record<string, unknown>);
  return (routed ?? coreInvoke<T>(cmd, args, options)) as Promise<T>;
}
