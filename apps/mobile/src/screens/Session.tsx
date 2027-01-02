// A session (X40): its header and the Chat, Task, Terminal, Changes, PR and Jobs tabs.

import { type ReactNode, useEffect, useRef, useState } from "react";
import { Archive, ChevronLeft, Link2, MoreHorizontal, X } from "lucide-react";
import { openUrl } from "@tauri-apps/plugin-opener";
import { rpc } from "@desktop/lib/daemon";
import { M, type PullRequest, type Session, type SessionArchived, type UnpushedWork } from "@desktop/lib/protocol";
import { unpushedParams } from "@desktop/lib/gitSettings";
import { type SessionTab, backFromSession, showScreen, useApp } from "../lib/app";
import { sessionState } from "../lib/inbox";
import { sessionTask } from "../lib/sessionList";
import { sessionBoards, sessionTaskOnBoard } from "../lib/board";
import { LinkSheet } from "../components/LinkSheet";
import { sessionLine, shellTerminals } from "../lib/chatView";
import { useGitStatus, usePr } from "../lib/rowDetails";
import { checksDot } from "../lib/checks";
import { continueFailed, continueOffer, continueWait, readOnlyLine } from "../lib/copies";
import { dismissNote, useHeld } from "../lib/held";
import { parseCopyHost } from "@desktop/lib/copyHost";
import { archiveSheet, archivedNote } from "../lib/archive";
import { useBusy } from "../lib/busy";
import { CHECK_COLOR } from "../lib/palette";
import { Sheet } from "../components/Sheet";
import { Btn, StateGlyph, cx } from "../components/ui";
import { ChatTab } from "./Chat";
import { TerminalTab } from "./Terminal";
import { ChangesTab } from "./Changes";
import { PrTab } from "./Pr";
import { JobsTab } from "./Jobs";
import { TaskTab } from "./Task";
import { jobsTabCount } from "@desktop/lib/jobs";
import { useSessionJobs } from "@desktop/lib/jobsStore";
import { sessionTabs } from "../lib/jobsView";
import { sessionPanes, shortcutFor, useLayout } from "../lib/layout";
import { keepTabShown } from "../lib/tabRow";

/** The segmented control for 4, 5 or 6 tabs: its columns and type. Six share
 * the spare room evenly, so long labels keep apart. */
const TAB_GRID: Record<number, { cols: string; text: string }> = {
  3: { cols: "grid-cols-3", text: "gap-1.5 chrome-text-14" },
  4: { cols: "grid-cols-4", text: "gap-1.5 chrome-text-14" },
  5: { cols: "grid-cols-5", text: "chrome-text-13" },
  6: { cols: "grid-cols-[repeat(6,auto)]", text: "chrome-text-12" },
};

const TAB_LABEL: Record<SessionTab, string> = { chat: "Chat", task: "Task", terminal: "Terminal", changes: "Changes", pr: "PR", jobs: "Jobs" };

/** The tab row. Where it scrolls, the selected tab shows: on open, on a change,
 *  when `widths` says a label changed and when a size does. */
function TabRow({ on, widths, className, children }: { on: SessionTab; widths: string; className: string; children: ReactNode }) {
  const row = useRef<HTMLElement>(null);
  useEffect(() => (row.current ? keepTabShown(row.current) : undefined), [on, widths]);
  return (
    <nav ref={row} className={className}>
      {children}
    </nav>
  );
}

/** Archiving, as the host's Git settings say (X55): what happens to the
 * folder and branch, and work that is only on the host. */
export function ArchiveSheet({ host, session, pr, onClose }: { host: string; session: Session; pr: PullRequest | null | undefined; onClose: () => void }) {
  const d = useApp((s) => s.data[host]);
  const hostLabel = useApp((s) => session.owner?.name ?? s.hosts[host]?.label ?? host);
  const git = d?.git ?? null;
  const warn = git?.warn_unpushed ?? true;
  // undefined while git.unpushed runs; null when not asked.
  const [work, setWork] = useState<UnpushedWork | null | "failed" | undefined>(warn ? undefined : null);
  const [checked, setChecked] = useState(false);
  const [remoteError, setRemoteError] = useState<string | null>(null);
  const { busy, error, run } = useBusy();
  const params = unpushedParams(session, pr);
  useEffect(() => {
    if (!warn) return;
    // The PR can load after the sheet opens: only the latest answer counts.
    let live = true;
    setWork(undefined);
    void rpc<UnpushedWork>(host, M.gitUnpushed, params)
      .then((w) => live && setWork(w))
      .catch(() => live && setWork("failed"));
    return () => {
      live = false;
    };
  }, [host, params.path, params.branch, params.merged_head, warn]);
  const base = d?.projects.find((p) => p.id === session.project_id)?.base_branch ?? session.base;
  const sheet = archiveSheet({ session, base, git, prState: pr?.state, work: work ?? null, hostLabel });
  const archive = (push: boolean) =>
    run(async () => {
      if (push) await rpc(host, M.gitPush, params);
      const done = await rpc<SessionArchived | boolean>(host, M.sessionArchive, { id: session.id, ...sheet.flags(checked, push), merged_head: params.merged_head });
      const note = archivedNote(done, session.branch);
      if (note) setRemoteError(note);
      else showScreen(null);
    });
  if (remoteError) {
    return (
      <Sheet label="Archive session" onClose={() => showScreen(null)}>
        <div className="flex flex-col gap-3 px-4 pb-2">
          <p className="ui-text-14 text-error">{remoteError}</p>
          <Btn onClick={() => showScreen(null)}>Done</Btn>
        </div>
      </Sheet>
    );
  }
  return (
    <Sheet label="Archive session" onClose={onClose}>
      <div className="scroll flex flex-col gap-3 px-4 pb-2">
        <span className="chrome-text-16 font-semibold">Archive session</span>
        {work === undefined ? (
          <p className="ui-text-14 text-muted">Looking for work only on {hostLabel}…</p>
        ) : (
          <>
            <p className="ui-text-14 leading-[1.45] text-muted">{sheet.message(checked)}</p>
            {sheet.unpushed && (
              <div className="flex flex-col gap-1.5 rounded-[10px] border border-[rgba(239,95,95,0.3)] bg-raised px-3 py-2.5">
                <span className="ui-text-13.5 font-medium text-error">{sheet.unpushed.heading}</span>
                {sheet.unpushed.files.map((f) => (
                  <span key={f.path} className="truncate font-mono ui-text-12 text-muted">
                    {f.status} {f.path}
                  </span>
                ))}
                {sheet.unpushed.more > 0 && <span className="ui-text-12 text-faint">and {sheet.unpushed.more} more</span>}
                <span className="ui-text-12.5 text-muted">{sheet.unpushed.summary}</span>
              </div>
            )}
            {sheet.checkFailed && <p className="rounded-[10px] border border-[rgba(239,95,95,0.3)] bg-raised px-3 py-2.5 ui-text-13 text-error">{sheet.checkFailed}</p>}
            {sheet.checkbox && (
              <label className="flex min-h-11 items-center gap-2.5 ui-text-14.5">
                <input type="checkbox" checked={checked} onChange={(e) => setChecked(e.target.checked)} className="h-5 w-5 accent-[var(--color-accent)]" />
                {sheet.checkbox}
              </label>
            )}
          </>
        )}
        {error && <span className="ui-text-12.5 text-error">{error}</span>}
        {sheet.push && (
          <Btn disabled={busy || work === undefined || !!sheet.push.disabled} onClick={() => void archive(true)}>
            {sheet.push.label}
          </Btn>
        )}
        {sheet.push?.disabled && <span className="-mt-1 text-center ui-text-12 text-faint">{sheet.push.disabled}</span>}
        <Btn
          tone={sheet.danger(checked) ? "secondary" : "primary"}
          disabled={busy || work === undefined}
          onClick={() => void archive(false)}
          className={cx(sheet.danger(checked) && "border-[#5a2a2e] bg-[#2a1416] text-error")}
        >
          <Archive size={16} /> {sheet.action}
        </Btn>
        <Btn tone="ghost" onClick={onClose}>
          Cancel
        </Btn>
      </div>
    </Sheet>
  );
}

export function SessionScreen({ host, id, tab }: { host: string; id: string; tab: SessionTab }) {
  const d = useApp((s) => s.data[host]);
  // Another member's session, through its central host (X72): named after
  // the member running it.
  const central = parseCopyHost(host)?.host;
  const centralLabel = useApp((s) => (central ? (s.hosts[central]?.label ?? central) : null));
  const hostLabel = useApp((s) => s.hosts[host]?.label ?? host);
  const session = d?.sessions.find((s) => s.id === id);
  const [git] = useGitStatus(host, session);
  const [pr] = usePr(host, session);
  const dot = pr ? checksDot(pr.checks) : null;
  const jobs = useSessionJobs(host, id);
  const [menu, setMenu] = useState(false);
  const [archiving, setArchiving] = useState(false);
  const [linking, setLinking] = useState(false);
  const hosts = useApp((s) => s.hosts);
  const data = useApp((s) => s.data);
  // Continue on <central> (X73): in progress, and why it failed.
  const [continuing, setContinuing] = useState(false);
  const [continueError, setContinueError] = useState<string | null>(null);
  // Continued on the central host for a message or an answer (X73).
  const continuedNote = useHeld((s) => s.notes[id]);
  // Seconds until Continue can be pressed, counted down once a second.
  const [ticks, tick] = useState(0);
  const layout = useLayout();
  // ⇧⌘[ and ⇧⌘] step through the tabs shown (X126); set once they are known.
  const steps = useRef<{ tabs: SessionTab[]; tab: SessionTab; go: (t: SessionTab) => void } | null>(null);
  useEffect(() => {
    const onKey = (e: KeyboardEvent) => {
      const s = steps.current && shortcutFor(e, steps.current);
      if (s?.kind !== "session-tab") return;
      e.preventDefault();
      steps.current!.go(s.tab);
    };
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
  }, []);
  const wait = session ? continueWait(session, Date.now()) : 0;
  useEffect(() => {
    if (wait <= 0) return;
    const t = setTimeout(() => tick((n) => n + 1), 1000);
    return () => clearTimeout(t);
  }, [wait, ticks]);
  if (!d || !session) {
    return (
      <div className="p-6 text-muted" style={{ paddingTop: "calc(var(--safe-top) + 20px)" }}>
        <button type="button" onClick={() => showScreen(null)} className="mb-4 text-accent-2">
          Back
        </button>
        <p>This session is not available. Its host may be offline.</p>
      </div>
    );
  }
  const project = d.projects.find((p) => p.id === session.project_id);
  // The task the session works on and where it is (X46, X76).
  const task = sessionTask(d, session, pr, sessionBoards(hosts, data, host, session).map((b) => b.snapshot));
  const badge: Partial<Record<SessionTab, ReactNode>> = {
    terminal: shellTerminals(d, id).length || null,
    changes: git?.files.length || null,
    pr: dot ? <span className="h-[7px] w-[7px] rounded-full" style={{ background: CHECK_COLOR[dot] }} /> : null,
    jobs: jobsTabCount(jobs) || null,
  };
  const onBoard = task ? sessionTaskOnBoard(hosts, data, host, session, task.url) : null;
  const tabs = sessionTabs(jobs, !!onBoard);
  // Segmented tabs, or the chat beside a right panel of the rest (X126).
  const panes = sessionPanes(layout.kind, tabs, tab);
  const shown = panes.shown;
  const go = (t: SessionTab) => showScreen({ kind: "session", host, id, tab: t });
  steps.current = panes.panel ? { tabs: panes.panelTabs, tab: panes.panel, go } : { tabs: panes.tabs, tab: shown, go };
  // The task in its tab when a board has it, else in its tracker.
  const openTask = () => {
    if (onBoard) go("task");
    else if (task) void openUrl(task.url).catch(console.error);
  };

  // The design's segmented tabs; Chat carries a dot while the session needs the user.
  const tabNav = (list: SessionTab[], on: SessionTab, place: string) => (
    <TabRow
      on={on}
      widths={list.map((t) => `${t}:${typeof badge[t] === "number" ? badge[t] : !!badge[t]}`).join()}
      className={cx(place, "grid flex-none rounded-[12px] border border-border bg-panel p-[3px] scaled-text:flex scaled-text:overflow-x-auto", TAB_GRID[list.length].cols)}
    >
      {list.map((t) => (
        <button
          key={t}
          type="button"
          aria-current={on === t ? "page" : undefined}
          onClick={() => go(t)}
          className={cx("pointer-hover flex h-9 scaled-text:h-auto scaled-text:min-h-9 scaled-text:py-1 min-w-0 items-center justify-center gap-1 rounded-[9px] scaled-text:shrink-0 scaled-text:grow scaled-text:px-3", TAB_GRID[list.length].text, on === t ? "bg-border-strong font-semibold text-fg" : "text-muted")}
        >
          {TAB_LABEL[t]}
          {t === "chat" && on !== "chat" && sessionState(d, session) === "blocked" && <span className="h-[7px] w-[7px] rounded-full bg-blocked" />}
          {badge[t] && (t === "pr" ? badge[t] : <span className="chrome-text-12 font-normal text-faint">{badge[t]}</span>)}
        </button>
      ))}
    </TabRow>
  );
  const body = (t: SessionTab) => (
    <>
      {t === "chat" && <ChatTab host={host} session={session} />}
      {t === "task" && onBoard && <TaskTab board={onBoard.board} task={onBoard.task} />}
      {t === "terminal" && <TerminalTab host={host} session={session} />}
      {t === "changes" && <ChangesTab host={host} session={session} />}
      {t === "pr" && <PrTab host={host} session={session} />}
      {t === "jobs" && <JobsTab host={host} session={session} jobs={jobs} />}
    </>
  );

  return (
    <div className="flex h-full">
      <div className="flex h-full min-w-0 flex-1 flex-col">
        <header className="flex items-center gap-1 px-2 pb-2" style={{ paddingTop: "calc(var(--safe-top) + 6px)" }}>
          {/* Beside the sidebar, the sidebar is the way back (X126). */}
          {layout.kind === "phone" ? (
            <button type="button" aria-label="Back" onClick={() => backFromSession(host, id)} className="flex h-10 w-10 items-center justify-center text-muted">
              <ChevronLeft size={24} />
            </button>
          ) : (
            <span className="w-2 flex-none" />
          )}
          <div className="flex min-w-0 flex-1 flex-col">
            <div className="flex min-w-0 items-center gap-2">
              <StateGlyph state={sessionState(d, session)} />
              <span className="truncate chrome-text-16 font-semibold">{session.name}</span>
            </div>
            <span className="flex min-w-0 items-center gap-1.5 chrome-text-12 text-faint">
              {task && (
                <button type="button" aria-label={`Open ${task.key}`} onClick={openTask} className="flex-none font-mono font-semibold text-accent-2">
                  {task.key}
                </button>
              )}
              <span className="min-w-0 truncate font-mono">{task ? `· ${[project?.name, session.branch].filter(Boolean).join(" · ")}` : sessionLine(session, project, session.owner?.name ?? hostLabel)}</span>
            </span>
          </div>
          <button type="button" aria-label="Session actions" onClick={() => setMenu(true)} className="flex h-10 w-10 items-center justify-center text-muted">
            <MoreHorizontal size={20} />
          </button>
        </header>
        {panes.tabs.length > 0 && tabNav(panes.tabs, shown, "mx-4 mb-2")}
        {centralLabel && readOnlyLine(session, centralLabel) && (
          <div role="status" className="flex flex-none items-center gap-3 border-b border-border bg-panel px-4 py-2 ui-text-13 text-muted scaled-text:flex-col scaled-text:items-stretch scaled-text:gap-2">
            <span className="min-w-0 flex-1 scaled-text:flex-none large-text:max-h-[20vh] large-text:overflow-y-auto">{readOnlyLine(session, centralLabel)}</span>
            {central && continueOffer(session, centralLabel) && (
              <Btn
                disabled={continuing || wait > 0}
                onClick={() => {
                  setContinuing(true);
                  setContinueError(null);
                  void rpc(central, M.sessionContinueHere, { session: session.id })
                    .then(() => showScreen({ kind: "session", host: central, id: session.id, tab: "chat" }))
                    .catch((e) => setContinueError(continueFailed(e, session, centralLabel)))
                    .finally(() => setContinuing(false));
                }}
              >
                {continueOffer(session, centralLabel)}
              </Btn>
            )}
          </div>
        )}
        {continuedNote && (
          <button type="button" role="status" aria-label={`${continuedNote} Dismiss`} onClick={() => dismissNote(id)} className="flex flex-none items-center gap-3 border-b border-border bg-panel px-4 py-2 text-left ui-text-13 text-muted">
            <span className="min-w-0 flex-1 large-text:max-h-[20vh] large-text:overflow-y-auto">{continuedNote}</span>
            <X size={15} className="flex-none text-faint" />
          </button>
        )}
        {continueError && (
          <p role="alert" className="m-0 flex-none border-b border-border bg-panel px-4 py-2 ui-text-13 leading-snug text-error large-text:max-h-[20vh] large-text:overflow-y-auto">
            {continueError}
          </p>
        )}
        <div className="min-h-0 flex-1">{body(shown)}</div>
        {menu && (
          <Sheet label="Session actions" onClose={() => setMenu(false)}>
            <div className="flex flex-col gap-2 px-4 pb-2">
              {/* Archiving needs the Mac running the session (X72). */}
              {session.owner?.reachable !== false && (
                <Btn
                  onClick={() => {
                    setMenu(false);
                    setArchiving(true);
                  }}
                >
                  <Archive size={16} /> Archive session
                </Btn>
              )}
              <Btn
                onClick={() => {
                  setMenu(false);
                  setLinking(true);
                }}
              >
                <Link2 size={16} /> {task ? "Link another task" : "Link a task"}
              </Btn>
              <Btn tone="ghost" onClick={() => setMenu(false)}>
                Cancel
              </Btn>
            </div>
          </Sheet>
        )}
    </div>
      {panes.panel && (
        <aside aria-label="Session panel" className="flex h-full flex-none flex-col border-l border-border bg-panel" style={{ width: layout.panel, paddingTop: "calc(var(--safe-top) + 6px)" }}>
          {tabNav(panes.panelTabs, panes.panel, "mx-3 mb-2")}
          <div className="min-h-0 flex-1">{body(panes.panel)}</div>
        </aside>
      )}
      {linking && <LinkSheet host={host} session={session} onClose={() => setLinking(false)} />}
      {archiving && <ArchiveSheet host={host} session={session} pr={pr} onClose={() => setArchiving(false)} />}
    </div>
  );
}
