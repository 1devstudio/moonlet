import { type ReactNode, useEffect } from "react";
import { type Screen, showTab, startApp, useApp } from "./lib/app";
import { type Layout, mainTab, shortcutFor, useLayout } from "./lib/layout";
import { Splash } from "./components/Splash";
import { TabBar } from "./components/TabBar";
import { Sidebar } from "./components/Sidebar";
import { HostsScreen } from "./screens/Hosts";
import { InboxScreen, useInbox } from "./screens/Inbox";
import { NewSessionScreen } from "./screens/NewSession";
import { SessionsScreen } from "./screens/Sessions";
import { TasksScreen } from "./screens/Tasks";
import { TaskScreen } from "./screens/Task";
import { PlanSheet } from "./screens/PlanSheet";
import { SessionScreen } from "./screens/Session";
import { DiffScreen } from "./screens/Diff";
import { AgentScreen } from "./screens/Agent";
import { TeammateScreen } from "./screens/Teammate";
import { ChannelScreen } from "./screens/Channel";
import { ChannelTaskScreen } from "./screens/ChannelTask";
import { WikiScreen } from "./screens/Wiki";
import { PairScreen, PairedScreen } from "./screens/Pair";
import { inDemo, leaveDemo } from "./lib/demo";

/** One column of content beside the sidebar keeps a readable width (X126).
 * The same element in every layout, so a resize keeps what the screen holds. */
function Readable({ layout, children }: { layout: Layout; children: ReactNode }) {
  return <div className={layout.kind === "phone" ? "h-full" : "mx-auto h-full w-full max-w-[760px]"}>{children}</div>;
}

/** A screen over the tabs, or null for the tab's own screen. */
function screenView(screen: Screen | null, layout: Layout): ReactNode {
  if (screen?.kind === "task")
    return (
      <Readable layout={layout}>
        <TaskScreen board={screen.board} task={screen.task} created={screen.created} />
      </Readable>
    );
  if (screen?.kind === "session") return <SessionScreen host={screen.host} id={screen.id} tab={screen.tab} />;
  if (screen?.kind === "agent") return <AgentScreen host={screen.host} terminal={screen.terminal} />;
  if (screen?.kind === "teammate")
    return (
      <Readable layout={layout}>
        <TeammateScreen host={screen.host} id={screen.id} tab={screen.tab} />
      </Readable>
    );
  if (screen?.kind === "channel")
    return (
      <Readable layout={layout}>
        <ChannelScreen key={`${screen.host}/${screen.id}`} host={screen.host} id={screen.id} />
      </Readable>
    );
  if (screen?.kind === "channelTask")
    return (
      <Readable layout={layout}>
        <ChannelTaskScreen key={`${screen.host}/${screen.id}/${screen.task}`} host={screen.host} id={screen.id} task={screen.task} />
      </Readable>
    );
  // A plan a teammate's chat asks about sits over its page.
  if (screen?.kind === "plan" && screen.from?.kind === "teammate")
    return (
      <>
        <Readable layout={layout}>
          <TeammateScreen host={screen.from.host} id={screen.from.id} tab={screen.from.tab} />
        </Readable>
        <PlanSheet host={screen.host} terminal={screen.terminal} ask={screen.ask} from={screen.from} />
      </>
    );
  if (screen?.kind === "wiki")
    return (
      <Readable layout={layout}>
        <WikiScreen screen={screen} />
      </Readable>
    );
  if (screen?.kind === "diff") return <DiffScreen host={screen.host} id={screen.id} path={screen.path} against={screen.against} />;
  // A plan opened from a session's chat sits over that session.
  if (screen?.kind === "plan" && screen.from?.kind === "session")
    return (
      <>
        <SessionScreen host={screen.from.host} id={screen.from.id} tab={screen.from.tab} />
        <PlanSheet host={screen.host} terminal={screen.terminal} ask={screen.ask} from={screen.from} />
      </>
    );
  if (screen?.kind === "plan" && screen.from?.kind === "agent")
    return (
      <>
        <AgentScreen host={screen.from.host} terminal={screen.from.terminal} />
        <PlanSheet host={screen.host} terminal={screen.terminal} ask={screen.ask} from={screen.from} />
      </>
    );
  return null;
}

export default function App() {
  const ready = useApp((s) => s.ready);
  const paired = useApp((s) => Object.keys(s.hosts).length > 0);
  const tab = useApp((s) => s.tab);
  const screen = useApp((s) => s.screen);
  const inbox = useInbox();
  const layout = useLayout();
  useEffect(() => {
    void startApp();
  }, []);
  // An attached keyboard's shortcuts (X126); a session steps its own tabs.
  useEffect(() => {
    const onKey = (e: KeyboardEvent) => {
      const s = shortcutFor(e, null);
      if (s?.kind !== "tab") return;
      e.preventDefault();
      showTab(s.tab);
    };
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
  }, []);

  if (!ready) return <Splash />;
  if (screen?.kind === "paired") return <PairedScreen name={screen.name} />;
  if (!paired) return <PairScreen first />;
  if (screen?.kind === "pair") return <PairScreen first={false} />;
  const over = screenView(screen, layout);
  const shown = mainTab(layout.kind, tab);
  const tabView = (
    <>
      {shown === "inbox" && (
        <Readable layout={layout}>
          <InboxScreen />
        </Readable>
      )}
      {shown === "hosts" && (
        <Readable layout={layout}>
          <HostsScreen />
        </Readable>
      )}
      {shown === "sessions" && <SessionsScreen />}
      {shown === "tasks" && <TasksScreen />}
      {shown === "new" && (
        <Readable layout={layout}>
          <NewSessionScreen />
        </Readable>
      )}
      {screen?.kind === "plan" && !screen.from && <PlanSheet host={screen.host} terminal={screen.terminal} ask={screen.ask} />}
    </>
  );
  // One tree in every layout (X126), so crossing 700 px while turning the
  // iPad or resizing a Split View keeps what the screen holds: the sidebar
  // beside the main area, or the phone's tab bar under it.
  const phone = layout.kind === "phone";
  return (
    <div className="flex h-full">
      {!phone && <Sidebar width={layout.sidebar} tab={over && screen?.kind !== "task" ? null : shown} badge={inbox.needs.length} />}
      <div className="flex h-full min-w-0 flex-1 flex-col">
        <main className="min-h-0 flex-1">{over ?? tabView}</main>
        {inDemo() && (!phone || !over) && <DemoStrip last={!phone} />}
        {phone && !over && <TabBar badge={inbox.needs.length} />}
      </div>
    </div>
  );
}

/** Says the data is the demo's, with the way out (X123); `last` at the
 * screen's bottom edge, clear of the home indicator. */
function DemoStrip({ last = false }: { last?: boolean }) {
  return (
    <div
      style={last ? { minHeight: "calc(2rem + var(--safe-bottom))", paddingBottom: "var(--safe-bottom)" } : undefined}
      className="flex h-8 scaled-text:h-auto scaled-text:min-h-8 flex-none items-center gap-2 border-t border-border bg-panel px-4 chrome-text-12.5 text-muted"
    >
      <span className="size-1.5 rounded-full bg-accent" />
      Demo · sample data
      <button type="button" onClick={() => leaveDemo()} className="ml-auto font-medium text-fg">
        Leave
      </button>
    </div>
  );
}
