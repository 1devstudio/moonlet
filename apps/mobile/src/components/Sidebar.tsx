// The iPad's sidebar (X126), drawn as the desktop's: New session, Inbox,
// Tasks and Hosts with the tab bar's badges, then the Sessions list.

import { Inbox, Plus, Server, SquareKanban } from "lucide-react";
import { showTab, type Tab } from "../lib/app";
import { SessionsScreen } from "../screens/Sessions";
import { useTasksBadge } from "../screens/Tasks";
import { cx } from "./ui";

const ITEMS: { id: Tab; label: string; Icon: typeof Inbox; keys: string }[] = [
  { id: "new", label: "New session", Icon: Plus, keys: "⌘N" },
  { id: "inbox", label: "Inbox", Icon: Inbox, keys: "⌘1" },
  { id: "tasks", label: "Tasks", Icon: SquareKanban, keys: "⌘2" },
  { id: "hosts", label: "Hosts", Icon: Server, keys: "⌘3" },
];

function Nav({ tab, badge }: { tab: Tab | null; badge: number }) {
  const tasks = useTasksBadge();
  return (
    <nav aria-label="Sidebar" className="flex flex-col gap-0.5 px-2 pb-2">
      {ITEMS.map(({ id, label, Icon, keys }) => {
        const n = id === "inbox" ? badge : id === "tasks" ? tasks : 0;
        const current = tab === id;
        return (
          <button
            key={id}
            type="button"
            aria-current={current ? "page" : undefined}
            onClick={() => showTab(id)}
            className={cx("pointer-hover flex h-10 scaled-text:h-auto scaled-text:min-h-10 scaled-text:py-1 scaled-text:shrink-0 items-center gap-2.5 rounded-md px-2.5 text-left ui-text-14", current ? "bg-selected text-fg" : "text-muted active:bg-tab-hover")}
          >
            <Icon size={16} strokeWidth={1.75} className="flex-none" />
            <span className="min-w-0 flex-1 truncate">{label}</span>
            {n > 0 && <span className={cx("flex h-[18px] scaled-text:h-auto scaled-text:min-h-[18px] min-w-[18px] items-center justify-center rounded-full px-1.5 chrome-text-11 font-bold text-bg", id === "tasks" ? "bg-accent" : "bg-blocked")}>{n}</span>}
            <span className="font-mono ui-text-11 text-faint">{keys}</span>
          </button>
        );
      })}
    </nav>
  );
}

export function Sidebar({ width, tab, badge }: { width: number; tab: Tab | null; badge: number }) {
  return (
    <aside className="h-full flex-none border-r border-border bg-panel" style={{ width }}>
      <SessionsScreen nav={<Nav tab={tab} badge={badge} />} />
    </aside>
  );
}
