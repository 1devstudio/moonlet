// The phone app's layout for its window (X126): on a wide iPad window a
// desktop-like sidebar beside the main area, and on the widest a session's
// right panel; a narrow window (iPhone, Slide Over, Split View) keeps the
// phone layout.

import { useSyncExternalStore } from "react";
import type { SessionTab, Tab } from "./app";
import { shownTab } from "./jobsView";

export type LayoutKind = "phone" | "split" | "wide";

export interface Layout {
  kind: LayoutKind;
  /** The sidebar's width in CSS px, 0 without one. */
  sidebar: number;
  /** A session's right panel width, 0 without one. */
  panel: number;
}

/** The layout for a window `width` CSS px wide. */
export function layoutFor(width: number): Layout {
  if (width < 700) return { kind: "phone", sidebar: 0, panel: 0 };
  const sidebar = width >= 1000 ? 300 : 280;
  return width >= 1180 ? { kind: "wide", sidebar, panel: 380 } : { kind: "split", sidebar, panel: 0 };
}

/** The tab the main area shows: beside the sidebar, which lists the
 * sessions, Sessions shows Inbox. */
export const mainTab = (kind: LayoutKind, tab: Tab): Tab => (kind !== "phone" && tab === "sessions" ? "inbox" : tab);

/** How a session lays out its tabs: segmented tabs over the main area, or,
 * when wide, the chat in the middle and the other tabs in a right panel
 * that shows the picked one, Changes while Chat is picked or the picked tab has gone. */
export function sessionPanes(kind: LayoutKind, tabs: SessionTab[], tab: SessionTab): { tabs: SessionTab[]; shown: SessionTab; panelTabs: SessionTab[]; panel: SessionTab | null } {
  if (kind !== "wide") return { tabs, shown: shownTab(tab, tabs), panelTabs: [], panel: null };
  const panelTabs: SessionTab[] = tabs.filter((t) => t !== "chat");
  return { tabs: [], shown: "chat", panelTabs, panel: panelTabs.includes(tab) ? tab : "changes" };
}

export type Shortcut = { kind: "tab"; tab: Tab } | { kind: "session-tab"; tab: SessionTab };

const TAB_KEYS: Record<string, Tab> = { Digit1: "inbox", Digit2: "tasks", Digit3: "hosts" };

/** What a key pressed on an attached keyboard does, by its `code`: ⌘N or
 * ⇧⌘N New session, ⌘1–⌘3 Inbox, Tasks, Hosts, and ⇧⌘[ / ⇧⌘] the open
 * `session`'s previous and next tab. Null leaves the key to the focus. */
export function shortcutFor(
  e: { code: string; metaKey: boolean; shiftKey: boolean; ctrlKey: boolean; altKey: boolean },
  session: { tabs: SessionTab[]; tab: SessionTab } | null,
): Shortcut | null {
  if (!e.metaKey || e.ctrlKey || e.altKey) return null;
  if (e.code === "KeyN") return { kind: "tab", tab: "new" };
  if (!e.shiftKey && TAB_KEYS[e.code]) return { kind: "tab", tab: TAB_KEYS[e.code] };
  const step = e.shiftKey ? { BracketLeft: -1, BracketRight: 1 }[e.code] : undefined;
  if (!step || !session?.tabs.length) return null;
  const at = Math.max(0, session.tabs.indexOf(session.tab));
  return { kind: "session-tab", tab: session.tabs[(at + step + session.tabs.length) % session.tabs.length] };
}

/** Whether the Tasks tab lays every column side by side, as the desktop
 * board does, instead of one column at a time under column tabs. */
export const boardLanes = (kind: LayoutKind) => kind !== "phone";

const subscribe = (on: () => void) => {
  window.addEventListener("resize", on);
  return () => window.removeEventListener("resize", on);
};
const widthNow = () => window.innerWidth;

/** The window's layout, kept current as the iPad turns or a Split View resizes. */
export function useLayout(): Layout {
  return layoutFor(useSyncExternalStore(subscribe, widthNow));
}
