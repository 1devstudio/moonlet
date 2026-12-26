import { useEffect, useRef, useState } from "react";
import { ArtifactView } from "./components/Artifacts";
import { ChevronDown, ChevronUp, FolderPlus, Loader2, Plus, Search, X } from "lucide-react";
import { ArchivedSession } from "./components/ArchivedSession";
import { Sidebar } from "./components/Sidebar";
import { SessionView } from "./components/SessionView";
import { RightPanel } from "./components/RightPanel";
import { Splitter } from "./components/Splitter";
import { Dialogs } from "./components/Dialogs";
import { ConfirmHost } from "./components/ConfirmHost";
import { SyncPopoverHost } from "./components/SyncPopover";
import { ReadHost } from "./components/ReadHost";
import { CommandPalette } from "./components/CommandPalette";
import { OpenFileDialog } from "./components/OpenFileDialog";
import { Button, IconButton, Kbd, Pane, cx, TRAFFIC_LIGHTS } from "./components/ui";
import { dismissToast, startStore, useStore } from "./lib/store";
import { startSync } from "./lib/syncStore";
import { startCloud } from "./lib/cloudStore";
import { startJobs } from "./lib/jobsStore";
import { startReadiness, useMoving } from "./lib/followStore";
import { movingLine, shownSession, type Moving } from "./lib/follow";
import { startBrowser } from "./lib/browserStore";
import { startCopiedFiles } from "./lib/copiedFilesStore";
import { SignInRunning, startSignInRunning } from "./components/SignInRunning";
import { installShortcuts } from "./lib/keys";
import { terminalSearch } from "./lib/actions";
import { uiScale } from "./lib/uiScale";
import { SettingsPage } from "./components/settings/SettingsPage";
import { TasksMode } from "./components/tasks/TasksMode";
import { loadTrackersConfig, shareTasksWithPhones } from "./lib/tasksStore";
import { modeOf } from "./lib/mode";
import { sessionDesignsOf, startDesign, useDesign } from "./lib/designStore";
import { designPanelWidth } from "./lib/sessionDesign";
import { clampSidebarWidth } from "./lib/sidebar";
import { startEditor } from "./lib/designEditor";
import { DesignMain } from "./components/design/DesignMode";
import { OlderHostsAnnouncer } from "./components/HostUpdate";
import { BundleWatcher } from "./components/BundleWatcher";
import { TeamOverview, TeammateView } from "./components/Team";
import { TeamWiki } from "./components/TeamWiki";
import { startTeam, useTeam } from "./lib/teamStore";
import { startChannels, useChannels } from "./lib/channelStore";
import { ChannelView } from "./components/ChannelView";
import { ChannelInbox } from "./components/ChannelInbox";

function FindBar({ onClose }: { onClose: () => void }) {
  const [q, setQ] = useState("");
  const [miss, setMiss] = useState(false);
  const ref = useRef<HTMLInputElement>(null);
  useEffect(() => ref.current?.focus(), []);
  const go = (back = false) => setMiss(!terminalSearch(q, back));
  return (
    <div className="absolute right-6 top-[62px] z-30 flex items-center gap-1 rounded-lg border border-border-strong bg-panel-2 px-2 py-1 shadow-xl">
      <Search size={12} className="text-faint" />
      <input
        ref={ref}
        value={q}
        onChange={(e) => {
          setQ(e.target.value);
          setMiss(!terminalSearch(e.target.value));
        }}
        onKeyDown={(e) => {
          if (e.key === "Enter") go(e.shiftKey);
          if (e.key === "Escape") onClose();
        }}
        placeholder="Find in terminal"
        className={cx("w-52 bg-transparent ui-text-12.5 outline-none", miss && q && "text-error")}
      />
      <IconButton title="Previous (⇧↵)" onClick={() => go(true)}>
        <ChevronUp size={12} />
      </IconButton>
      <IconButton title="Next (↵)" onClick={() => go()}>
        <ChevronDown size={12} />
      </IconButton>
      <IconButton title="Close" onClick={onClose}>
        <X size={12} />
      </IconButton>
    </div>
  );
}

/** The open session on its way between Macs (X73), while neither lists it:
 * shown as moving rather than closed, until it opens where it went. */
function MovingSession({ moving }: { moving: Moving }) {
  const sidebarOpen = useStore((s) => s.sidebarOpen);
  const toLabel = useStore((s) => s.hosts[moving.to]?.label ?? moving.to);
  return (
    <div className="flex h-full flex-col">
      <div data-tauri-drag-region="deep" className="drag h-ui-44 shrink-0" style={{ paddingLeft: sidebarOpen ? 0 : TRAFFIC_LIGHTS }} />
      <Pane className="flex items-center justify-center gap-2 ui-text-13.5 text-muted">
        <Loader2 size={14} className="animate-spin" /> {movingLine(moving, toLabel)}
      </Pane>
    </div>
  );
}

function Home() {
  const sidebarOpen = useStore((s) => s.sidebarOpen);
  const hasRepos = useStore((s) => Object.values(s.projects).some((r) => r.length > 0));
  const local = useStore((s) => s.hosts.local);
  return (
    <div className="flex h-full flex-col">
      <div data-tauri-drag-region="deep" className="drag h-ui-44 shrink-0" style={{ paddingLeft: sidebarOpen ? 0 : TRAFFIC_LIGHTS }} />
      <Pane className="flex flex-col items-center justify-center gap-4 text-center">
        <div className="font-mono ui-text-22 tracking-tight">
          <span className="text-accent">❯</span> moonlet
        </div>
        <div className="max-w-md ui-text-13.5 text-muted">Group projects into sections; every session runs its agent in its own worktree. They keep running when you close the app.</div>
        {local && local.status !== "connected" && (
          <div className="ui-text-12 text-blocked">{local.status === "error" ? `Daemon: ${local.message}` : "Starting the moonlet daemon…"}</div>
        )}
        <div className="flex gap-2">
          {hasRepos ? (
            <Button variant="primary" onClick={() => useStore.setState({ dialog: { kind: "new-session" } })}>
              <Plus size={14} /> New session <Kbd>⇧⌘N</Kbd>
            </Button>
          ) : null}
          <Button onClick={() => useStore.setState({ dialog: { kind: "add-project" } })}>
            <FolderPlus size={14} /> Add project
          </Button>
        </div>
        <div className="mt-2 font-mono ui-text-11.5 text-faint">
          <Kbd>⌘K</Kbd> run action · <Kbd>⌘T</Kbd> new agent · <Kbd>⌘D</Kbd> split · <Kbd>⇧⌘D</Kbd> changes
        </div>
      </Pane>
    </div>
  );
}

function Toasts() {
  const toasts = useStore((s) => s.toasts);
  return (
    <div role="status" aria-live="polite" className="pointer-events-none fixed right-4 top-[60px] z-[60] flex flex-col items-end gap-2">
      {toasts.map((t) => (
        <div
          key={t.id}
          className={cx(
            "selectable pointer-events-auto flex max-w-[560px] items-start gap-2 rounded-lg border py-2 pl-3 pr-1.5 ui-text-12.5 shadow-xl",
            t.kind === "error" ? "border-error-border bg-error-bg text-[#ffb3b8]" : "border-border-strong bg-panel-2 text-fg",
          )}
        >
          <span className="min-w-0 break-words py-0.5">{t.text}</span>
          {t.action && <ToastButton id={t.id} action={t.action} />}
          {t.secondAction && <ToastButton id={t.id} action={t.secondAction} />}
          <IconButton
            title="Dismiss"
            className="shrink-0"
            onClick={() => {
              t.onClose?.();
              dismissToast(t.id);
            }}
          >
            <X size={14} />
          </IconButton>
        </div>
      ))}
    </div>
  );
}

/** A toast's action: it runs, and the toast closes. */
function ToastButton({ id, action }: { id: number; action: { label: string; run: () => void } }) {
  return (
    <button
      className="shrink-0 rounded px-1.5 py-0.5 font-medium text-accent hover:bg-hover"
      onClick={() => {
        action.run();
        dismissToast(id);
      }}
    >
      {action.label}
    </button>
  );
}

export default function App() {
  const s = useStore();
  const moving = useMoving((m) => m.moving);
  // The open session, followed to the host it moves to (X73).
  const shown = shownSession(s.selected, s.sessions, moving);
  const ws = shown && "session" in shown ? shown.session : undefined;
  const host = shown && "host" in shown ? shown.host : undefined;
  const [finding, setFinding] = useState(false);
  const designTab = useDesign((d) => s.rightTab === "design" && !!host && !!ws && sessionDesignsOf(d, host, ws.id).length > 0);
  const [designWidth, setDesignWidth] = useState<number | null>(null);
  const scale = uiScale(s.settings.term.fontSize);
  const mode = modeOf(s);
  const sessions = mode === "sessions";
  // A teammate's page takes the session's place, and has no right panel (X127).
  const mate = useTeam((t) => (sessions && !s.showArtifacts ? t.open : null));
  const overview = useTeam((t) => (sessions && !s.showArtifacts ? t.overview : null));
  const wiki = useTeam((t) => (sessions && !s.showArtifacts ? t.wiki : null));
  const channel = useChannels((c) => (sessions && !s.showArtifacts ? c.open : null));
  const inbox = useChannels((c) => (sessions && !s.showArtifacts ? c.inbox : null));
  // Views without the session's right panel and find bar.
  const team = !!mate || !!overview || !!wiki || !!channel || !!inbox;

  useEffect(() => {
    void startStore();
    void startSync();
    startJobs();
    startCloud();
    startTeam();
    startChannels();
    // Whether the central host could continue each session here (X73).
    const readiness = startReadiness();
    // Sign-ins open where the user is (X75).
    startBrowser();
    // Where this Mac's version of a copied file went (X74).
    startCopiedFiles();
    startSignInRunning();
    void startDesign();
    startEditor();
    void loadTrackersConfig();
    // The boards reach the phone through the daemon (X76).
    const stopSharing = shareTasksWithPhones();
    const off = installShortcuts();
    const onFind = () => setFinding(true);
    window.addEventListener("moonlet:find", onFind);
    return () => {
      off();
      stopSharing();
      clearInterval(readiness);
      window.removeEventListener("moonlet:find", onFind);
    };
  }, []);

  // All app text scales with the font size setting (ui-text-* in moonlet.css).
  useEffect(() => {
    document.documentElement.style.setProperty("--ui-scale", String(scale));
  }, [scale]);

  const clampRight = (w: number) => Math.max(320, Math.min(window.innerWidth * 0.6, w));
  // A session's Design tab (X65) takes more room: its canvas beside the chat.
  const rightWidth = designTab ? designPanelWidth(designWidth, window.innerWidth) : s.rightWidth;

  return (
    <div className="flex h-full w-full">
      {/* Mounted whatever the mode, and with the sidebar hidden (X69). */}
      <OlderHostsAnnouncer />
      <BundleWatcher />
      {s.sidebarOpen && (
        <>
          <div style={{ width: s.sidebarWidth }} className="shrink-0" inert={!!s.settingsPage}>
            <Sidebar />
          </div>
          <Splitter dir="row" gap onDrag={(d) => useStore.setState((st) => ({ sidebarWidth: clampSidebarWidth(st.sidebarWidth + d) }))} />
        </>
      )}
      {/* 6 px between the panes and the window's edges (X94): the gaps between columns are the splitters. */}
      <main
        className={cx("relative min-w-0 flex-1 pb-[6px]", !s.sidebarOpen && "pl-[6px]", !(s.rightOpen && sessions && ws && host && !ws.archived && !s.showArtifacts && !team) && "pr-[6px]")}
        inert={!!s.settingsPage}
      >
        {mode === "tasks" ? <TasksMode /> : mode === "design" ? <DesignMain /> : s.showArtifacts ? <ArtifactView /> : mate ? <TeammateView key={mate.host + mate.id} host={mate.host} id={mate.id} /> : overview ? <TeamOverview key={overview.host + overview.workspace} host={overview.host} workspace={overview.workspace} /> : wiki ? <TeamWiki key={wiki.host + wiki.workspace} host={wiki.host} workspace={wiki.workspace} page={wiki.page} /> : channel ? <ChannelView key={channel.host + channel.id} host={channel.host} id={channel.id} /> : inbox ? <ChannelInbox key={inbox.host + inbox.workspace} host={inbox.host} workspace={inbox.workspace} /> : ws && host ? ws.archived ? <ArchivedSession key={host + ws.id} host={host} ws={ws} /> : <SessionView key={host + ws.id} host={host} ws={ws} /> : shown && "moving" in shown ? <MovingSession moving={shown.moving} /> : <Home />}
        {finding && ws && sessions && !team && <FindBar onClose={() => setFinding(false)} />}
      </main>
      {s.rightOpen && sessions && ws && host && !ws.archived && !s.showArtifacts && !team && (
        <>
          <Splitter dir="row" gap onDrag={(d) => (designTab ? setDesignWidth(clampRight(rightWidth - d)) : useStore.setState((st) => ({ rightWidth: clampRight(st.rightWidth - d) })))} />
          <div style={{ width: rightWidth }} className="shrink-0 pb-[6px] pr-[6px]" inert={!!s.settingsPage}>
            <RightPanel host={host} ws={ws} />
          </div>
        </>
      )}
      {s.settingsPage && <SettingsPage route={s.settingsPage} />}
      <Dialogs />
      <SyncPopoverHost />
      <SignInRunning />
      {s.dialog?.kind === "palette" && <CommandPalette />}
      {s.dialog?.kind === "open-file" && <OpenFileDialog host={s.dialog.host} session={s.dialog.session} root={s.dialog.root} />}
      <ConfirmHost />
      <ReadHost />
      <Toasts />
    </div>
  );
}
