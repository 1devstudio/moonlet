import type { Tab } from "./app";

/** A bottom tab's `aria-label` (1DE-69). Past the chrome cap the words go, so
 *  each tab says its own, with its badge's count; New session never has words. */
export function tabLabel(id: Tab, label: string, count: number, iconsOnly: boolean): string | undefined {
  if (iconsOnly) return count > 0 ? `${label}, ${count}` : label;
  return id === "new" ? label : undefined;
}
