// Teammates (X127): the sidebar's Team section, a teammate's page with its
// chat, the Hire dialog, and the line saying who started a session.
import { createdCards } from "../lib/channels";
import { channelsOf, openChannel, useChannels } from "../lib/channelStore";
import { ChevronDown, ChevronRight, CircleAlert, CircleDollarSign, Hash, MessageCircleQuestion, MoreHorizontal, Pause, Plus, Users } from "lucide-react";
import { useEffect, useMemo, useState } from "react";
import { chatKey, useChat } from "../lib/chat";
import { cx } from "../lib/cx";
import { rpc } from "../lib/daemon";
import { M, type AgentState, type Session, type SettingsAsk, type Teammate, type WorkspaceColor } from "../lib/protocol";
import { errorMessage, selectSession, shownWorkspace, useStore } from "../lib/store";
import { CHAT_MODES, ROLE_TEMPLATES, SESSION_MODES, type HireForm, type TeamEnd, type WorkLine, END_LABEL, teamDay, teamOverview, addWriteDir, canHire, chatMode, chatModeHint, chatToStart, connectorSwitches, noConnectors, toggleConnector, hireParams, nextColor, profileEdit, projectSwitches, removeWriteDir, limitCard, reportsOptions, sessionMode, teammateNotice, teammateWork, queueHint, setAllProjects, startedBy, teamRows, teammateMeta, toggleProject, withTemplate, workspaceProjects, profileAsks, askLine, homeWaitTitle, askHome, confirmCard, centralFor, moveHere, runHereOff } from "../lib/team";
import { activityOf, answerBoardAsk, answerSettingsAsk, cancelQueued, asksOf, boardAsksOf, settingsAsksOf, confirmHome, hire, letGo, moveTeammateHere, openOverview, openTeammate, runHere, setPaused, startChat, stopAll, takeOver, teamOf, updateTeammate, useTeam } from "../lib/teamStore";
import { AgentView, Markdown } from "./AgentView";
import { Memory } from "./TeamMemory";
import { Routines } from "./TeamRoutines";
import { Menu } from "./Menu";
import { Card, Row, Section, SwitchRow } from "./settings/controls";
import { WorkspaceMark } from "./WorkspaceSwitcher";
import { Button, Dialog, Empty, Field, IconButton, Pane, inputCls, selectCls } from "./ui";

function RowEnd({ end }: { end: TeamEnd }) {
  // A resting teammate's row ends with nothing: only work, a question, a pause or the limit shows.
  if (end === "rest") return null;
  const label = END_LABEL[end];
  if (end === "working") {
    return (
      <span role="img" aria-label={label} title={label} className="inline-flex h-[15px] w-[15px] shrink-0 items-center justify-center">
        <span className="moonlet-dots">
          <i />
          <i />
          <i />
        </span>
      </span>
    );
  }
  return (
    <span role="img" aria-label={label} title={label} className={cx("flex shrink-0", end === "ask" ? "text-blocked" : "text-faint")}>
      {end === "ask" ? <MessageCircleQuestion size={13} /> : end === "paused" ? <Pause size={13} /> : end === "limit" ? <CircleDollarSign size={13} /> : null}
    </span>
  );
}

/** Each chat terminal's agent state on `host`. */
function useChatStates(host: string | undefined): Record<number, AgentState | undefined> {
  const terminals = useStore((s) => (host ? s.terminals[host] : undefined));
  return useMemo(() => Object.fromEntries(Object.values(terminals ?? {}).map((t) => [t.id, t.agent_state])), [terminals]);
}

/** The Team section at the top of the sidebar: the shown workspace's
 *  teammates, and Hire. */
export function TeamSection() {
  const shown = useStore((s) => shownWorkspace(s));
  const team = useTeam((s) => teamOf(s, shown?.host));
  const open = useTeam((s) => s.open);
  // The overview has no row: its button is what the sidebar marks while it shows.
  const overviewOpen = useTeam((s) => !!shown && s.overview?.host === shown.host && s.overview.workspace === shown.id);
  const states = useChatStates(shown?.host);
  const boardAsks = useTeam((s) => boardAsksOf(s, shown?.host));
  const settingsAsks = useTeam((s) => settingsAsksOf(s, shown?.host));
  const [collapsed, setCollapsed] = useState(false);
  if (!shown) return null;
  const rows = teamRows(team, shown.id, states, boardAsks, settingsAsks);
  return (
    <section aria-label="Team" className="mb-3">
      <div className="group mx-2 flex h-ui-38 items-center gap-1 rounded-lg bg-bg pl-2.5 pr-1.5">
        <button className="flex min-w-0 flex-1 items-center gap-1.5 text-left" onClick={() => setCollapsed(!collapsed)}>
          <span className="truncate ui-text-14 font-semibold text-muted group-hover:text-fg">Team</span>
          {collapsed ? <ChevronRight size={13} className="text-faint" /> : <ChevronDown size={13} className="text-faint opacity-0 group-hover:opacity-100" />}
        </button>
        {rows.length > 0 && (
          <IconButton title="Team overview" aria-current={overviewOpen || undefined} className={cx("h-7 w-7", overviewOpen && "bg-hover text-fg")} onClick={() => openOverview(shown.host, shown.id)}>
            <Users size={15} />
          </IconButton>
        )}
        <IconButton title="Hire a teammate" className="h-7 w-7" onClick={() => useStore.setState({ dialog: { kind: "hire", host: shown.host, workspace: shown.id } })}>
          <Plus size={16} />
        </IconButton>
      </div>
      {!collapsed && (
        <div className="pt-1">
          {rows.map((r) => {
            const selected = open?.host === shown.host && open.id === r.id;
            return (
              <div
                key={r.id}
                role="button"
                aria-current={selected || undefined}
                data-teammate={r.name}
                className={cx("group relative mx-2 flex h-ui-38 cursor-default items-center gap-2.5 rounded-md pl-2 pr-2 text-left transition-colors", selected ? "bg-bg" : "hover:bg-tab-hover")}
                onClick={() => openTeammate(shown.host, r.id)}
              >
                <span className="flex w-[18px] shrink-0 justify-center">
                  <WorkspaceMark name={r.name} color={r.color} size={18} />
                </span>
                <span className={cx("min-w-0 flex-1 truncate ui-text-14", selected ? "text-fg" : "text-[#cfcfcf]")}>
                  {r.name} <span className="ui-text-11.5 text-faint">{r.role}</span>
                </span>
                <RowEnd end={r.end} />
              </div>
            );
          })}
        </div>
      )}
    </section>
  );
}

/** The mark of the teammate that started a session, on its sidebar row. */
export function StartedByMark({ host, s }: { host: string; s: Session }) {
  const team = useTeam((t) => teamOf(t, host));
  const who = startedBy(s, team);
  if (!who) return null;
  return (
    <span title={who.text} aria-label={who.text} className={`flex shrink-0${who.letGo ? " opacity-50" : ""}`}>
      <WorkspaceMark name={who.name} color={who.color} size={14} />
    </span>
  );
}

/** The bar over a session a teammate started: who, and a way to its page. */
export function StartedByBar({ host, s }: { host: string; s: Session }) {
  const team = useTeam((t) => teamOf(t, host));
  const who = startedBy(s, team);
  if (!who) return null;
  return (
    <div aria-label={who.text} className="flex h-ui-34 shrink-0 items-center gap-2 border-b border-border px-4 ui-text-12 text-muted">
      <WorkspaceMark name={who.name} color={who.color} size={14} />
      {who.letGo ? (
        <span>{who.text}</span>
      ) : (
        <span>
          Started by <span className="font-medium text-fg">{who.name}</span>. {who.name} follows this session and may message it.
        </span>
      )}
      <span className="flex-1" />
      {!who.letGo && (
        <Button size="sm" variant="ghost" onClick={() => openTeammate(host, who.id)}>
          Open {who.name}
        </Button>
      )}
      <Button size="sm" title={who.letGo ? "Make this session yours, with your own access." : `Make this session yours. ${who.name} stops following it.`} onClick={() => void takeOver(host, s)}>
        Take over
      </Button>
    </div>
  );
}

function TeammateChat({ host, t }: { host: string; t: Teammate }) {
  const [error, setError] = useState<string | null>(null);
  const [tries, setTries] = useState(0);
  const known = useStore((s) => t.chat != null && !!s.terminals[host]?.[t.chat]);
  const waits = chatToStart(t, known);
  const central = useStore((s) => moveHere(t, host, s));
  const [moving, setMoving] = useState(false);
  useEffect(() => {
    if (!waits) return;
    setError(null);
    startChat(host, t.id).catch((e) => setError(errorMessage(e)));
  }, [host, t.id, waits, tries]);
  if (t.chat != null && known) return <AgentView host={host} id={t.chat} wsId="" profileWsId={t.workspace} focused visible />;
  if (error) {
    return (
      <Empty title={`${t.name}'s chat did not start`}>
        <span>{error}</span>
        <Button size="sm" onClick={() => setTries(tries + 1)}>
          Try again
        </Button>
      </Empty>
    );
  }
  if (t.paused) return <Empty title={`${t.name} is paused`}>Resume {t.name} to start the chat.</Empty>;
  const away = homeWaitTitle(t);
  if (away) {
    return (
      <Empty title={away}>
        {central && (
          <Button size="sm" disabled={moving} onClick={() => (setMoving(true), void moveTeammateHere(host, central, t).finally(() => setMoving(false)))}>
            Move here
          </Button>
        )}
      </Empty>
    );
  }
  return <Empty title={`Starting ${t.name}…`} />;
}

const SESSIONS_NONE: Session[] = [];

/** The team overview of a workspace (X134): the whole team in one line,
 *  and a row a teammate that opens its page. */
export function TeamOverview({ host, workspace }: { host: string; workspace: string }) {
  const team = useTeam((s) => teamOf(s, host));
  const boardAsks = useTeam((s) => boardAsksOf(s, host));
  const settingsAsks = useTeam((s) => settingsAsksOf(s, host));
  const hires = useMemo(() => profileAsks(settingsAsks, { workspace }), [settingsAsks, workspace]);
  const name = useStore((s) => s.workspaces[host]?.find((w) => w.id === workspace)?.name ?? "");
  const sessions = useStore((s) => s.sessions[host] ?? SESSIONS_NONE);
  const states = useChatStates(host);
  const view = teamOverview(team, workspace, name, sessions, states, boardAsks, settingsAsks);
  const events = useTeam((s) => activityOf(s, host));
  const [now, setNow] = useState(Date.now);
  useEffect(() => {
    const tick = setInterval(() => setNow(Date.now()), 60_000);
    return () => clearInterval(tick);
  }, []);
  // A line just noted is not before the clock the page last read.
  const day = teamDay(events, team, workspace, Math.max(now, events.at(-1)?.at ?? 0));
  const cell = "px-3 py-2.5 text-left align-middle";
  return (
    <Pane className="flex h-full flex-col">
      <header data-tauri-drag-region="deep" aria-label="Team overview" className="drag flex h-ui-44 shrink-0 items-center gap-3 pl-4 pr-[10px]">
        <div className="flex min-w-0 flex-1 flex-col">
          <h1 className="truncate ui-text-14 font-semibold leading-tight text-fg">Team</h1>
          <span aria-label="Team summary" className="truncate ui-text-12 leading-tight text-muted">
            {view.summary}
          </span>
        </div>
        <Button size="sm" className="no-drag" onClick={() => useStore.setState({ dialog: { kind: "hire", host, workspace } })}>
          Hire a teammate
        </Button>
      </header>
      <div className="min-h-0 flex-1 overflow-y-auto px-4 pb-4 pt-2">
        {hires.length > 0 && (
          <div className="mb-3 flex flex-col gap-2">
            {hires.map((a) => (
              <ProfileAskCard key={a.id} host={host} ask={a} />
            ))}
          </div>
        )}
        {view.rows.length === 0 ? (
          <Empty title="No teammates yet">Hire one to get work done by a role that stays.</Empty>
        ) : (
          <table aria-label="Teammates" className="w-full border-collapse ui-text-13">
            <thead>
              <tr className="border-b border-border ui-text-11.5 font-medium uppercase tracking-[0.08em] text-faint">
                {["Teammate", "State", "Last did", "Sessions", "Today"].map((h) => (
                  <th key={h} scope="col" className={cx(cell, "font-medium")}>
                    {h}
                  </th>
                ))}
              </tr>
            </thead>
            <tbody>
              {view.rows.map((r) => (
                <tr key={r.id} data-teammate={r.name} tabIndex={0} className="cursor-default border-b border-border hover:bg-tab-hover" onClick={() => openTeammate(host, r.id)} onKeyDown={(e) => e.key === "Enter" && openTeammate(host, r.id)}>
                  <td className={cell}>
                    <span className="flex items-center gap-2.5">
                      <WorkspaceMark name={r.name} color={r.color} size={22} />
                      <span className="flex min-w-0 flex-col">
                        <span className="truncate font-medium text-fg">{r.name}</span>
                        <span className="truncate ui-text-12 text-muted">{r.runs ? `${r.meta} · ${r.runs}` : r.meta}</span>
                        {r.marks.map((m) => (
                          <span key={m} className="flex min-w-0 items-center gap-1 ui-text-12 text-blocked">
                            <CircleAlert size={12} aria-hidden className="shrink-0" />
                            <span className="truncate">{m}</span>
                          </span>
                        ))}
                      </span>
                    </span>
                  </td>
                  <td className={cx(cell, r.needs ? "text-blocked" : "text-muted")}>{r.state}</td>
                  <td className={cx(cell, "max-w-0 w-[38%] text-muted")}>
                    <span className="block truncate" title={day.last[r.id]}>
                      {day.last[r.id] ?? "—"}
                    </span>
                  </td>
                  <td className={cx(cell, "text-muted")}>{r.sessions}</td>
                  <td className={cx(cell, "font-mono ui-text-12 text-muted")}>{r.today}</td>
                </tr>
              ))}
            </tbody>
          </table>
        )}
        {view.rows.length > 0 && (
          <section aria-label="Today" className="mt-6">
            <h2 className="px-3 pb-2 ui-text-11.5 font-medium uppercase tracking-[0.08em] text-faint">Today</h2>
            {day.feed.length === 0 ? (
              <p className="px-3 ui-text-13 text-muted">Nothing yet today.</p>
            ) : (
              <ul className="flex flex-col">
                {day.feed.map((l) => (
                  <li key={l.key} className="flex items-center gap-2.5 px-3 py-1.5 ui-text-13">
                    <span className="w-10 shrink-0 font-mono ui-text-12 text-faint">{l.time}</span>
                    <WorkspaceMark name={l.name} color={l.color} size={16} />
                    <span className="min-w-0 truncate text-muted">
                      <span className="font-medium text-fg">{l.name}</span> {l.text}
                    </span>
                  </li>
                ))}
              </ul>
            )}
          </section>
        )}
      </div>
    </Pane>
  );
}

/** A teammate's page: who it is, and its one chat. */
export function TeammateView({ host, id }: { host: string; id: string }) {
  const t = useTeam((s) => teamOf(s, host).find((m) => m.id === id));
  const workspace = useStore((s) => s.workspaces[host]?.find((w) => w.id === t?.workspace)?.name ?? "");
  const team = useTeam((s) => teamOf(s, host));
  const [panel, setPanel] = useState(true);
  // Back from the wiki, the page opens on the tab it was left on, once.
  const [tab, setTab] = useState<PanelTab>(() => PANEL_TABS.find((p) => p === useTeam.getState().backTab[id]) ?? "Work");
  useEffect(() => {
    if (useTeam.getState().backTab[id] === undefined) return;
    useTeam.setState((s) => {
      const { [id]: _, ...rest } = s.backTab;
      return { backTab: rest };
    });
  }, [id]);
  if (!t) return null;
  return (
    <div className="flex h-full min-w-0 flex-col">
      <header data-tauri-drag-region="deep" aria-label="Teammate" className="drag flex h-ui-44 shrink-0 items-center gap-3 pl-3 pr-[6px]">
        <WorkspaceMark name={t.name} color={t.color} size={26} />
        <div className="flex min-w-0 flex-1 flex-col">
          <h1 className="truncate ui-text-14 font-semibold leading-tight text-fg">{t.name}</h1>
          <span className="truncate ui-text-12 leading-tight text-muted">{teammateMeta(t, workspace, team)}</span>
        </div>
        <Button size="sm" variant="ghost" aria-pressed={panel} className="no-drag" onClick={() => setPanel(!panel)}>
          Panel
        </Button>
        <Button size="sm" variant={t.paused ? "primary" : undefined} className="no-drag" onClick={() => setPaused(host, t.id, !t.paused)}>
          {t.paused ? "Resume" : "Pause"}
        </Button>
        <Menu
          align="right"
          items={[{ label: `Let ${t.name} go`, danger: true, onSelect: () => void letGo(host, t) }]}
          trigger={(open) => (
            <IconButton title="More" className="no-drag h-7 w-7" onClick={open}>
              <MoreHorizontal size={16} />
            </IconButton>
          )}
        />
      </header>
      <div className="flex min-h-0 flex-1 gap-[6px]">
        <Pane className="flex flex-col">
          <div className="relative min-h-0 flex-1">
            <TeammateChat key={t.id} host={host} t={t} />
          </div>
          <TeammateCards host={host} t={t} onLimits={() => (setPanel(true), setTab("Routines"))} onProfile={() => (setPanel(true), setTab("Profile"))} />
        </Pane>
        {panel && (
          <div className="flex w-[360px] shrink-0 flex-col overflow-hidden rounded-[10px] bg-bg">
            <div role="tablist" aria-label="Teammate panel" className="flex h-ui-36 shrink-0 items-center gap-1 border-b border-border px-2">
              {PANEL_TABS.map((name) => (
                <button key={name} role="tab" aria-selected={tab === name} onClick={() => setTab(name)} className={cx("rounded-[6px] px-2.5 py-1 ui-text-12.5 transition-colors", tab === name ? "bg-tab-hover font-medium text-fg" : "text-muted hover:text-fg")}>
                  {name}
                </button>
              ))}
            </div>
            {tab === "Work" ? <Work key={t.id} host={host} t={t} /> : tab === "Routines" ? <Routines key={t.id} host={host} t={t} /> : tab === "Memory" ? <Memory key={t.id} host={host} t={t} /> : <Profile key={t.id} host={host} t={t} workspace={workspace} />}
          </div>
        )}
      </div>
    </div>
  );
}

/** A profile change or a hire an agent asked for (X141), with each change
 *  as it is and as it would be. */
function ProfileAskCard({ host, ask }: { host: string; ask: SettingsAsk }) {
  return (
    <div role="group" aria-label={ask.teammate ? "Profile change" : "Hire"} className="flex max-h-[calc(30vh-2rem)] shrink-0 flex-col gap-2 rounded-[10px] border border-border bg-panel p-3">
      <span className="shrink-0 ui-text-13 font-medium text-fg">{ask.title}</span>
      {askHome(ask) && <span className="shrink-0 ui-text-12 text-muted">{askHome(ask)}</span>}
      {/* Long instructions scroll here, so Allow and Deny stay in view. */}
      <ul aria-label="Changes" className="flex min-h-0 flex-col gap-1 overflow-y-auto ui-text-12 text-muted">
        {ask.lines.map((l) => {
          const block = askLine(l);
          return block ? (
            <AskBlock key={l} {...block} />
          ) : (
            <li key={l} className="whitespace-pre-wrap break-words">
              {l}
            </li>
          );
        })}
      </ul>
      <div className="flex shrink-0 gap-2">
        <Button size="sm" variant="primary" onClick={() => answerSettingsAsk(host, ask.id, true)}>
          {ask.teammate ? "Allow" : "Hire"}
        </Button>
        <Button size="sm" variant="ghost" onClick={() => answerSettingsAsk(host, ask.id, false)}>
          Deny
        </Button>
      </div>
    </div>
  );
}

/** Text over several lines in an ask (X141), such as instructions: framed
 *  under its field, so a line inside cannot pass for a change of its own.
 *  Shown as Markdown, or as written ("Raw"); as written always when its
 *  Markdown would hide words the teammate still gets. */
function AskBlock({ label, markdown, hides }: { label: string; markdown: string; hides: boolean }) {
  const [raw, setRaw] = useState(false);
  const shownRaw = raw || hides;
  return (
    <li className="flex min-w-0 flex-col gap-1 break-words">
      <div className="flex items-center gap-2">
        <span className="min-w-0 flex-1">{label}:</span>
        {hides ? (
          <span className="ui-text-11.5 text-faint">As written: its Markdown would hide words</span>
        ) : (
          <button type="button" aria-pressed={raw} onClick={() => setRaw(!raw)} className="ui-text-11.5 text-faint hover:text-fg">
            {raw ? "Formatted" : "Raw"}
          </button>
        )}
      </div>
      <div aria-label={`${label}, ${shownRaw ? "as written" : "formatted"}`} className="min-w-0 rounded-[6px] border border-border bg-bg px-3 py-1 text-fg">
        {shownRaw ? <pre className="whitespace-pre-wrap break-words py-1 font-mono ui-text-12">{markdown}</pre> : <Markdown text={markdown} />}
      </div>
    </li>
  );
}

/** What waits for the user under a teammate's chat (X132): a task change
 *  to allow, the daily limit, why the teammate rests, and on its new home
 *  what it may reach here (X127). */
function TeammateCards({ host, t, onLimits, onProfile }: { host: string; t: Teammate; onLimits: () => void; onProfile: () => void }) {
  const asks = useTeam((s) => boardAsksOf(s, host));
  const mine = useMemo(() => asks.filter((a) => a.teammate === t.id), [asks, t.id]);
  const settingsAsks = useTeam((s) => settingsAsksOf(s, host));
  const changes = useMemo(() => profileAsks(settingsAsks, { teammate: t.id }), [settingsAsks, t.id]);
  const [hidden, setHidden] = useState(false);
  const limit = limitCard(t);
  const notice = teammateNotice(t);
  const projects = useStore((s) => s.projects[host]);
  const confirm = useMemo(() => confirmCard(t, projects ?? [], host === "local"), [t, projects, host]);
  const central = useStore((s) => centralFor(t, host, s));
  const off = confirm?.epoch === 0 ? runHereOff(t.name, central) : undefined;
  const [giving, setGiving] = useState(false);
  useEffect(() => {
    if (!t.at_limit) setHidden(false);
  }, [t.at_limit]);
  const rows = useChannels((s) => channelsOf(s, host));
  const team = useTeam((s) => teamOf(s, host));
  const created = createdCards(rows, t.id, team, projects ?? [], Date.now());
  if (mine.length === 0 && changes.length === 0 && created.length === 0 && !limit && !notice && !confirm) return null;
  return (
    // At most 30% of the window, however many wait: they scroll.
    <div className="flex max-h-[30vh] shrink-0 flex-col gap-2 overflow-y-auto border-t border-border p-3">
      {confirm && (
        <div role="group" aria-label="Confirm home" className="flex flex-col gap-2 rounded-[10px] border border-border bg-panel p-3">
          <span className="ui-text-13 font-medium text-fg">{confirm.title}</span>
          <ul aria-label="Access here" className="flex flex-col gap-1 ui-text-12 text-muted">
            {confirm.lines.map((l) => (
              <li key={l}>{l}</li>
            ))}
          </ul>
          <div className="flex gap-2">
            <Button size="sm" variant="primary" disabled={giving || !!off} title={off} onClick={() => (setGiving(true), void (confirm.epoch === 0 ? runHere(host, central ?? host, t, confirm) : confirmHome(host, t, confirm)).finally(() => setGiving(false)))}>
              {confirm.epoch === 0 ? "Run here" : "Confirm"}
            </Button>
            <Button size="sm" variant="ghost" onClick={onProfile}>
              Change in Profile
            </Button>
          </div>
        </div>
      )}
      {created.map((c) => (
        <div key={c.id} role="group" aria-label={c.title} className="flex shrink-0 items-center gap-3 rounded-xl border border-border bg-panel px-3 py-2.5">
          <span aria-hidden="true" className="flex size-8 shrink-0 items-center justify-center rounded-md bg-raised text-muted">
            <Hash size={15} />
          </span>
          <div className="flex min-w-0 flex-1 flex-col gap-0.5">
            <span className="truncate ui-text-13 font-medium text-fg">{c.title}</span>
            <span className="truncate ui-text-12 text-muted" title={c.goal}>
              {[c.projects, c.teammates, c.goal].filter(Boolean).join(" · ")}
            </span>
          </div>
          <Button size="sm" variant="primary" onClick={() => void openChannel(host, c.id)}>
            Open
          </Button>
        </div>
      ))}
      {changes.map((a) => (
        <ProfileAskCard key={a.id} host={host} ask={a} />
      ))}
      {mine.map((a) => (
        <div key={a.id} role="group" aria-label="Board ask" className="flex flex-col gap-2 rounded-[10px] border border-border bg-panel p-3">
          <span className="ui-text-13 font-medium text-fg">{a.title}</span>
          {a.detail && <span className="ui-text-12 whitespace-pre-wrap text-muted">{a.detail}</span>}
          <div className="flex gap-2">
            <Button size="sm" variant="primary" onClick={() => answerBoardAsk(host, a.id, true)}>
              Allow
            </Button>
            <Button size="sm" onClick={() => answerBoardAsk(host, a.id, true, true)}>
              Always allow for {t.name}
            </Button>
            <Button size="sm" variant="ghost" onClick={() => answerBoardAsk(host, a.id, false)}>
              Deny
            </Button>
          </div>
        </div>
      ))}
      {limit && !hidden && (
        <div role="group" aria-label="Daily limit" className="flex flex-col gap-2 rounded-[10px] border border-border bg-panel p-3">
          <span className="ui-text-13 font-medium text-fg">{limit.title}</span>
          <span className="ui-text-12 text-muted">{limit.line}</span>
          <div className="flex gap-2">
            <Button size="sm" variant="primary" onClick={() => updateTeammate(host, { id: t.id, raise_today: limit.raiseTo })}>
              {limit.raise}
            </Button>
            <Button size="sm" onClick={() => setHidden(true)}>
              Resume tomorrow
            </Button>
            <Button size="sm" variant="ghost" onClick={onLimits}>
              Change limits
            </Button>
          </div>
        </div>
      )}
      {notice && (
        <span aria-label="Teammate notice" className="ui-text-12 text-muted">
          {notice}
        </span>
      )}
    </div>
  );
}

const PANEL_TABS = ["Work", "Routines", "Memory", "Profile"] as const;
type PanelTab = (typeof PANEL_TABS)[number];

function WorkLines({ title, lines }: { title: string; lines: WorkLine[] }) {
  if (lines.length === 0) return null;
  return (
    <Section title={title}>
      <Card>
        {lines.map((a) => (
          <Row key={a.id} label={a.title} hint={a.sub} />
        ))}
      </Card>
    </Section>
  );
}

/** The teammate's Work tab (X131): the sessions it started, whom it asked
 *  and who asked it. */
function Work({ host, t }: { host: string; t: Teammate }) {
  const team = useTeam((s) => teamOf(s, host));
  const asks = useTeam((s) => asksOf(s, host));
  const sessions = useStore((s) => s.sessions[host]);
  const projects = useStore((s) => s.projects[host]);
  const states = useChatStates(host);
  const work = useMemo(() => teammateWork(t, team, sessions ?? [], asks, projects ?? [], states), [t, team, sessions, asks, projects, states]);
  return (
    <aside aria-label="Work" className="flex min-h-0 flex-1 flex-col gap-5 overflow-y-auto p-4">
      <div className="flex items-center gap-2">
        <span aria-label="Work summary" className="min-w-0 flex-1 truncate ui-text-12.5 text-muted">
          {work.summary}
        </span>
        <Button size="sm" title={`Stop ${t.name}'s chat and the agents of its sessions`} onClick={() => stopAll(host, t)}>
          Stop all
        </Button>
      </div>
      {work.queued.length > 0 && (
        <Section title="Waiting" hint={queueHint(t)}>
          <Card>
            {work.queued.map((q) => (
              <Row key={q.id} label={q.name} hint={q.sub}>
                <Button size="sm" variant="ghost" aria-label={`Cancel ${q.name}`} onClick={() => cancelQueued(host, q.id)}>
                  Cancel
                </Button>
              </Row>
            ))}
          </Card>
        </Section>
      )}
      <Section title="Sessions">
        <Card>
          {work.sessions.map((s) => (
            <Row key={s.id} label={s.name} hint={s.sub}>
              {s.needsYou && <span className="ui-text-11.5 text-accent">Needs you</span>}
              <Button size="sm" variant="ghost" aria-label={`Open ${s.name}`} onClick={() => selectSession(host, s.id)}>
                Open
              </Button>
            </Row>
          ))}
          {work.sessions.length === 0 && <Row label="No sessions" hint={`The sessions ${t.name} starts show here.`} />}
        </Card>
      </Section>
      <WorkLines title="Asked teammates" lines={work.asked} />
      <WorkLines title="Asked by" lines={work.askedBy} />
    </aside>
  );
}

/** A Profile field saved when the user leaves it. */
function ProfileField({ host, t, field, label, hint, area }: { host: string; t: Teammate; field: "name" | "role" | "instructions"; label: string; hint?: string; area?: boolean }) {
  const [value, setValue] = useState(t[field]);
  // A change made elsewhere, or one the daemon refused and undid, shows here.
  useEffect(() => setValue(t[field]), [t[field]]);
  const save = () => {
    const patch = profileEdit(t, field, value);
    if (patch) updateTeammate(host, patch);
    else setValue(t[field]);
  };
  const props = { "aria-label": label, value, onBlur: save };
  return (
    <Field label={label} hint={hint}>
      {area ? <textarea {...props} rows={9} className={cx(inputCls, "resize-y leading-snug")} onChange={(e) => setValue(e.target.value)} /> : <input {...props} className={inputCls} onChange={(e) => setValue(e.target.value)} onKeyDown={(e) => e.key === "Enter" && e.currentTarget.blur()} />}
    </Field>
  );
}

/** The connectors the teammate's chat uses without asking: the MCP servers
 *  its chat lists, asked for when the Profile opens. */
function Connectors({ host, t }: { host: string; t: Teammate }) {
  const servers = useChat((s) => (t.chat == null ? null : s.chats[chatKey(host, t.chat)]?.mcp_servers));
  // Asked for a moment: a chat whose agent rests never answers.
  const [asking, setAsking] = useState(false);
  useEffect(() => {
    if (t.chat == null) return;
    setAsking(true);
    void rpc(host, M.chatMcp, { id: t.chat, action: "refresh" }).catch(() => setAsking(false));
    const done = setTimeout(() => setAsking(false), 2000);
    return () => clearTimeout(done);
  }, [host, t.chat]);
  const rows = connectorSwitches(t, servers, asking);
  return (
    <Section title="Connectors" hint={`What ${t.name} uses without asking. A connector can change things, not only read them.`}>
      <Card>
        {rows.map((c) => (
          <SwitchRow key={c.name} label={c.name} hint={c.hint} on={c.on} onChange={() => updateTeammate(host, toggleConnector(t, c.name))} />
        ))}
        {rows.length === 0 && <Row label="No connectors" hint={noConnectors(t, servers, asking)} />}
      </Card>
    </Section>
  );
}

/** The folders the teammate may write files in, besides its own. */
function WriteDirs({ host, t }: { host: string; t: Teammate }) {
  const [path, setPath] = useState("");
  const add = () => {
    const patch = addWriteDir(t, path);
    if (patch) updateTeammate(host, patch);
    setPath("");
  };
  return (
    <div className="mb-3">
      <span className="mb-1 block ui-text-11.5 font-medium text-muted">{`Folders ${t.name} may write to`}</span>
      <ul aria-label="Write folders" className="flex flex-col gap-1.5">
        {(t.write_dirs ?? []).map((d) => (
          <li key={d} className="flex items-center gap-2">
            <span className="ui-text-12 min-w-0 flex-1 truncate font-mono text-muted" title={d}>
              {d}
            </span>
            <Button size="sm" variant="ghost" aria-label={`Remove ${d}`} onClick={() => updateTeammate(host, removeWriteDir(t, d))}>
              Remove
            </Button>
          </li>
        ))}
        <li className="flex items-center gap-2">
          <input aria-label="Folder path" placeholder="~/Documents/notes" className={inputCls} value={path} onChange={(e) => setPath(e.target.value)} onKeyDown={(e) => e.key === "Enter" && add()} />
          <Button size="sm" disabled={!path.trim()} onClick={add}>
            Add
          </Button>
        </li>
      </ul>
      <span className="mt-1 block ui-text-11 text-faint">{`${t.name} always writes in its own folder. Code stays with the sessions.`}</span>
    </div>
  );
}

/** The teammate's Profile beside its chat: who it is, where it may work,
 *  whether it may change tasks, and letting it go. */
function Profile({ host, t, workspace }: { host: string; t: Teammate; workspace: string }) {
  const ws = useStore((s) => s.workspaces[host]?.find((w) => w.id === t.workspace));
  const sections = useStore((s) => s.sections[host]);
  const allProjects = useStore((s) => s.projects[host]);
  const projects = useMemo(() => (ws ? workspaceProjects(ws, sections ?? [], allProjects ?? []) : []), [ws, sections, allProjects]);
  const team = useTeam((s) => teamOf(s, host));
  return (
    <aside aria-label="Profile" className="flex min-h-0 flex-1 flex-col gap-5 overflow-y-auto p-4">
      <div>
        <div className="grid grid-cols-2 gap-3">
          <ProfileField host={host} t={t} field="name" label="Name" />
          <ProfileField host={host} t={t} field="role" label="Role" />
        </div>
        <ProfileField host={host} t={t} field="instructions" label={`What ${t.name} does`} hint={`${t.name}'s standing instructions. A change counts from ${t.name}'s next chat.`} area />
        <Field label="Reports to" hint={`Whom ${t.name} answers to and asks first.`}>
          <select aria-label="Reports to" className={selectCls} value={t.reports_to ?? ""} onChange={(e) => updateTeammate(host, { id: t.id, reports_to: e.target.value })}>
            {reportsOptions(t, team).map((o) => (
              <option key={o.id} value={o.id}>
                {o.label}
              </option>
            ))}
          </select>
        </Field>
        <Field label={`Permission mode of ${t.name}'s sessions`}>
          <select aria-label="Permission mode" className={selectCls} value={sessionMode(t)} onChange={(e) => updateTeammate(host, { id: t.id, mode: e.target.value })}>
            {SESSION_MODES.map((m) => (
              <option key={m.id} value={m.id}>
                {m.label}
              </option>
            ))}
          </select>
        </Field>
      </div>
      <Section title="Projects" hint={`Where ${t.name} may start sessions, in the ${workspace} workspace.`}>
        <Card>
          {projectSwitches(t, projects).map((p) => (
            <SwitchRow key={p.id} label={p.name} hint={p.hint} on={p.on} disabled={p.locked} onChange={() => updateTeammate(host, toggleProject(t, projects, p.id))} />
          ))}
          <SwitchRow label="New projects" hint={`Every project of ${workspace}, and those added later.`} on={t.all_projects} disabled={!sections} onChange={(on) => updateTeammate(host, setAllProjects(t, projects, on))} />
        </Card>
      </Section>
      <p aria-label="Boards" className="ui-text-12 text-muted">{`${t.name} reads the boards of ${workspace}. Changes follow ${t.name}'s limits, in Routines.`}</p>
      <Section title="Chat" hint={`What ${t.name} does in its own chat. A change counts from ${t.name}'s next message.`}>
        <Field label={`Mode of ${t.name}'s chat`} hint={chatModeHint(t.name, chatMode(t))}>
          <select aria-label="Chat mode" className={selectCls} value={chatMode(t)} onChange={(e) => updateTeammate(host, { id: t.id, chat_mode: e.target.value })}>
            {CHAT_MODES.map((m) => (
              <option key={m.id} value={m.id}>
                {m.label}
              </option>
            ))}
          </select>
        </Field>
        <WriteDirs host={host} t={t} />
      </Section>
      <Connectors host={host} t={t} />
      <Section title="Let go">
        <Card danger>
          <Row label={`Let ${t.name} go`} hint={`The sessions ${t.name} started are kept, as yours.`}>
            <Button size="sm" variant="danger" onClick={() => void letGo(host, t)}>
              Let go
            </Button>
          </Row>
        </Card>
      </Section>
    </aside>
  );
}

export function HireDialog({ host, workspace, role: asked }: { host: string; workspace: string; role?: string }) {
  const close = () => useStore.setState({ dialog: null });
  const ws = useStore((s) => s.workspaces[host]?.find((w) => w.id === workspace));
  const sections = useStore((s) => s.sections[host]);
  const allProjects = useStore((s) => s.projects[host]);
  const count = useTeam((s) => teamOf(s, host).filter((t) => t.workspace === workspace).length);
  const projects = useMemo(() => (ws ? workspaceProjects(ws, sections ?? [], allProjects ?? []) : []), [ws, sections, allProjects]);
  const first = ROLE_TEMPLATES.find((t) => t.role === asked) ?? ROLE_TEMPLATES[0];
  const [template, setTemplate] = useState(first.role);
  const [form, setForm] = useState<HireForm>({ name: "", role: first.role, instructions: first.instructions, color: nextColor(count) as WorkspaceColor, projects: [], mode: SESSION_MODES[0].id });
  const [busy, setBusy] = useState(false);
  const who = form.name.trim() || "the teammate";
  const pick = (role: string) => {
    setTemplate(role);
    setForm((f) => withTemplate(f, role));
  };
  const submit = async () => {
    if (!canHire(form) || busy) return;
    setBusy(true);
    const t = await hire(host, hireParams(workspace, form));
    setBusy(false);
    if (t) close();
  };
  const picked = form.projects.flatMap((id) => projects.find((p) => p.id === id)?.name ?? []);
  return (
    <Dialog
      title="Hire a teammate"
      width={620}
      onClose={close}
      footer={
        <>
          <Button variant="ghost" onClick={close}>
            Cancel
          </Button>
          <Button variant="primary" disabled={!canHire(form) || busy} onClick={() => void submit()}>
            {form.name.trim() ? `Hire ${form.name.trim()}` : "Hire"}
          </Button>
        </>
      }
    >
      <div className="mb-3">
        <span className="mb-1 block ui-text-11.5 font-medium text-muted">Role</span>
        <div role="radiogroup" aria-label="Role" className="grid grid-cols-4 gap-2">
          {ROLE_TEMPLATES.map((t) => (
            <button
              key={t.role}
              type="button"
              role="radio"
              aria-checked={template === t.role}
              className={cx("flex flex-col gap-0.5 rounded-md border px-2.5 py-2 text-left ui-text-12.5 text-fg", template === t.role ? "border-accent bg-selected" : "border-border bg-panel-2")}
              onClick={() => pick(t.role)}
            >
              <span>{t.role}</span>
              <span className="ui-text-11 text-faint">{t.hint}</span>
            </button>
          ))}
        </div>
      </div>
      <div className="grid grid-cols-2 gap-3">
        <Field label="Name">
          <input autoFocus aria-label="Name" className={inputCls} value={form.name} placeholder="Quinn" onChange={(e) => setForm({ ...form, name: e.target.value })} onKeyDown={(e) => e.key === "Enter" && void submit()} />
        </Field>
        {template === "Blank" && (
          <Field label="Role">
            <input aria-label="Role name" className={inputCls} value={form.role} placeholder="Release manager" onChange={(e) => setForm({ ...form, role: e.target.value })} />
          </Field>
        )}
        <Field label={`Permission mode of ${who}'s sessions`}>
          <select aria-label="Permission mode" className={selectCls} value={form.mode} onChange={(e) => setForm({ ...form, mode: e.target.value })}>
            {SESSION_MODES.map((m) => (
              <option key={m.id} value={m.id}>
                {m.label}
              </option>
            ))}
          </select>
        </Field>
      </div>
      <Field label={`What ${who} does`}>
        <textarea aria-label="Instructions" rows={4} className={cx(inputCls, "resize-none")} value={form.instructions} onChange={(e) => setForm({ ...form, instructions: e.target.value })} />
      </Field>
      <div className="mb-3">
        <span className="mb-1 block ui-text-11.5 font-medium text-muted">Projects {who} may work in</span>
        <Menu
          width={300}
          items={[
            { label: "All projects", checked: form.projects.length === 0, onSelect: () => setForm({ ...form, projects: [] }) },
            ...(projects.length ? [{ kind: "divider" as const }] : []),
            ...projects.map((p) => ({
              label: p.name,
              checked: form.projects.includes(p.id),
              onSelect: () => setForm({ ...form, projects: form.projects.includes(p.id) ? form.projects.filter((id) => id !== p.id) : [...form.projects, p.id] }),
            })),
          ]}
          trigger={(open) => (
            <button type="button" aria-label="Projects" aria-haspopup="menu" className={cx(selectCls, "text-left")} onClick={open}>
              {picked.length ? picked.join(", ") : "All projects"}
            </button>
          )}
        />
        <span className="mt-1 block ui-text-11 text-faint">
          Projects of the {ws?.name ?? ""} workspace. {who === "the teammate" ? "The teammate" : who} cannot start sessions anywhere else.
        </span>
      </div>
    </Dialog>
  );
}
