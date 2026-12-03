// A list's scroll offset, kept while a screen over the tabs (a session, a
// diff) unmounts it, so coming back shows the rows the user left.

import { useCallback, useLayoutEffect, useRef } from "react";

export function keptScroll() {
  const offsets = new Map<string, number>();
  return {
    keep(key: string, top: number) {
      offsets.set(key, top);
    },
    /** Where the list `key` was left; the top when it never scrolled. */
    offset(key: string): number {
      return offsets.get(key) ?? 0;
    },
  };
}

const kept = keptScroll();

/** Props for the scrolling element of the list `key`: it opens where it was
 * left, and keeps its offset as the user scrolls. */
export function useKeptScroll<T extends HTMLElement>(key: string) {
  const ref = useRef<T>(null);
  useLayoutEffect(() => {
    if (ref.current) ref.current.scrollTop = kept.offset(key);
  }, [key]);
  const onScroll = useCallback((e: React.UIEvent<T>) => kept.keep(key, e.currentTarget.scrollTop), [key]);
  return { ref, onScroll };
}
