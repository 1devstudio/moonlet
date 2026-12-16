import { useEffect, useState } from "react";
import type { WikiList } from "./protocol";
import { syncLine } from "./teamWiki";

/** The wiki's sync line for a list that shows, and whether it is of catching up, which it says once that has taken a second. */
export function useSyncLine(list: WikiList | null, now: number): { text: string | null; catching: boolean } {
  const catching = list?.sync?.state === "catching_up";
  const [late, setLate] = useState(false);
  useEffect(() => {
    setLate(false);
    if (!catching) return;
    const t = setTimeout(() => setLate(true), 1000);
    return () => clearTimeout(t);
  }, [catching]);
  return { text: list && syncLine(list, now, late), catching };
}
