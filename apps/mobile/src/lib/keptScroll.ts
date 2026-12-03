// A list's place, kept while a screen over the tabs (a session, a diff)
// unmounts it: its scroll offset, and the chip and search it was filtered by,
// so coming back shows the rows the user left. Kept per workspace.

import { useCallback, useLayoutEffect, useRef, useState } from "react";
import { type WorkspaceRef, wsKey } from "@desktop/lib/workspaces";

export function keptValues() {
  const values = new Map<string, unknown>();
  return {
    set(key: string, value: unknown) {
      values.set(key, value);
    },
    /** What `key` was left at; `fallback` when it never was. */
    get<T>(key: string, fallback: T): T {
      return values.has(key) ? (values.get(key) as T) : fallback;
    },
  };
}

/** The key of a list: the Sessions tab's or the iPad sidebar's, in a workspace. */
export const listKey = (list: "sessions" | "sidebar", workspace: WorkspaceRef | null) =>
  workspace ? `${list}:${wsKey(workspace.host, workspace.id)}` : list;

/** What a scroll to `top` (of at most `maxTop`) keeps, while the list may
 * still be on its way back to `pending`. A list that comes back shorter than
 * it was left is clamped by the browser: that is no scroll of the user's,
 * so the offset stays to be reached once the rows load. */
export function scrolled(pending: number | null, top: number, maxTop: number): { keep: number | null; pending: number | null } {
  if (pending === null || top >= pending - 1) return { keep: top, pending: null };
  if (top >= maxTop - 1) return { keep: null, pending };
  return { keep: top, pending: null };
}

const kept = keptValues();

/** A list's state that comes back with it, like `useState`. */
export function useKept<T>(key: string, initial: T): [T, (value: T) => void] {
  const [state, setState] = useState(() => ({ key, value: kept.get(key, initial) }));
  // Another workspace: its own value.
  const value = state.key === key ? state.value : kept.get(key, initial);
  if (state.key !== key) setState({ key, value });
  const set = useCallback(
    (v: T) => {
      kept.set(key, v);
      setState({ key, value: v });
    },
    [key],
  );
  return [value, set];
}

/** Props for the scrolling element of the list `key`: it opens where it was
 * left, and keeps its offset as the user scrolls. */
export function useKeptScroll<T extends HTMLElement>(key: string) {
  const ref = useRef<T>(null);
  const pending = useRef<number | null>(null);
  useLayoutEffect(() => {
    const top = kept.get(`${key}:top`, 0);
    pending.current = top > 0 ? top : null;
    if (ref.current) ref.current.scrollTop = top;
  }, [key]);
  // Until it is reached, each render (the rows loading) tries the offset again.
  useLayoutEffect(() => {
    if (pending.current !== null && ref.current) ref.current.scrollTop = pending.current;
  });
  const onScroll = useCallback(
    (e: React.UIEvent<T>) => {
      const el = e.currentTarget;
      const r = scrolled(pending.current, el.scrollTop, el.scrollHeight - el.clientHeight);
      pending.current = r.pending;
      if (r.keep !== null) kept.set(`${key}:top`, r.keep);
    },
    [key],
  );
  return { ref, onScroll };
}
