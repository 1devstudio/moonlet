// The channel's right panel (X146): what it keeps pinned, its sessions, its
// teammates, what they changed, and one of its tasks opened.
import { Archive, ArrowUpRight, CheckCheck, ChevronDown, ChevronLeft, ChevronRight, MessageCircleQuestion, OctagonAlert, Pencil, SquareKanban } from "lucide-react";
import { type ReactNode, useState } from "react";
import { useShallow } from "zustand/react/shallow";
import { postActions, shortWhen } from "../lib/channelFeed";
import { channelAgents, channelChanges, diffText, type taskChip } from "../lib/channelPanel";
import { pinnedGroups } from "../lib/channelPinned";
import { answerPermission, answerPost, channelsOf, setGoal, setPauseAfter, useChannels } from "../lib/channelStore";
import { channelTaskDetail, channelTaskList, type ChannelTaskLine, type LinkedTask } from "../lib/channelTasks";
import { channelSessions, replyPicks } from "../lib/channels";
import { mateRow } from "../lib/channelWork";
import { cx } from "../lib/cx";
import { setMode } from "../lib/mode";
import type { AgentState, ChannelPinned, ChannelRow, Session, WorkState } from "../lib/protocol";
import { selectSession, sesKey, sessionState, useStore } from "../lib/store";
import { placedTasks, useTasks } from "../lib/tasksStore";
import { teamOf, useTeam } from "../lib/teamStore";
import { Markdown, PermissionCard } from "./AgentView";
import { type Answering, AnswerForm, Mark, type Poster, posterOf } from "./ChannelPost";
import { TaskGlyph } from "./SessionRowView";
import { Segmented } from "./settings/controls";
import { Button, IconButton, Pane, StateGlyph } from "./ui";

export type PanelTab = "channel" | "sessions" | "agents" | "changes";

const NO_SESSIONS: Session[] = [];
const when = (at: number) => shortWhen(at, Date.now());

export function openOnBoard(task: string) {
  useTasks.setState({ selected: task });
  setMode("tasks");
}

/** A button of the row over the panel, as the session panel's Run and PR. */
function TopButton({ icon, children, ...rest }: { icon: ReactNode; children: ReactNode; title?: string; onClick: () => void }) {
  return (
    <button className="no-drag flex h-8 min-w-0 items-center gap-2 whitespace-nowrap rounded-md px-2.5 ui-text-14 text-fg hover:bg-raised" {...rest}>
      {icon}
      <span className="truncate">{children}</span>
    </button>
  );
}

const TopRow = ({ children }: { children: ReactNode }) => (
  <div data-tauri-drag-region="deep" className="drag flex h-ui-44 shrink-0 items-center justify-between gap-1 px-4">
    {children}
  </div>
);

function Pin({ title, count, needs, extra, label = title, children }: { title: string; count?: ReactNode; needs?: boolean; extra?: ReactNode; label?: string; children: ReactNode }) {
  return (
    <section aria-label={label} className="px-4 pb-1 pt-4">
      <h2 className="mb-2 flex min-h-6 items-center gap-2 ui-text-11.5 font-semibold uppercase tracking-[0.12em] text-muted">
        {title}
        {count !== undefined && count !== 0 && <span className={cx("font-normal normal-case tracking-normal", needs ? "text-blocked" : "text-faint")}>{count}</span>}
        {extra && <span className="ml-auto flex normal-case tracking-normal">{extra}</span>}
      </h2>
      {children}
    </section>
  );
}

const None = ({ children }: { children: ReactNode }) => <p className="ui-text-12.5 text-faint">{children}</p>;

/** A session's row; opening it leaves the channel. */
function SessionLine({ host, id, state, name, meta, end }: { host: string; id: string; state: AgentState | null; name: string; meta: ReactNode; end?: ReactNode }) {
  return (
    <button className="flex w-full items-center gap-2 rounded-md px-2 py-1.5 text-left hover:bg-hover" onClick={() => selectSession(host, id)}>
      <StateGlyph state={state ?? "idle"} size={15} />
      <span className="flex min-w-0 flex-1 flex-col gap-0.5">
        <span className="truncate ui-text-12.5 text-fg">{name}</span>
        <span className="flex min-w-0 items-center gap-1 ui-text-11.5 text-muted">{meta}</span>
      </span>
      {end}
      <ArrowUpRight size={13} className="shrink-0 text-faint" />
    </button>
  );
}

const badge = (text: string) => text && <span className="shrink-0 font-mono ui-text-11.5 text-muted">{text}</span>;
const needsYou = <span className="shrink-0 ui-text-11.5 text-blocked">needs you</span>;

/** A teammate's own chat in the channel; it opens in the panel. */
function MateChatLine({ row, teammate, onOpen }: { row: ChannelRow; teammate: string; onOpen: () => void }) {
  const chat = mateRow(row, teammate);
  if (!chat) return <p className="px-2 pb-1 ui-text-12 text-faint">Not woken in this channel yet.</p>;
  return (
    <button aria-label="Open its session in the channel" className="flex w-full items-center gap-2 rounded-md px-2 py-1.5 text-left hover:bg-hover" onClick={onOpen}>
      <StateGlyph state={chat.state} size={15} />
      <span className="flex min-w-0 flex-1 flex-col gap-0.5">
        <span className="truncate ui-text-12.5 text-fg">In #{row.slug}</span>
        <span className="truncate ui-text-11.5 text-muted">{chat.word}</span>
      </span>
      <ChevronRight size={13} className="shrink-0 text-faint" />
    </button>
  );
}

/** A task of the channel as its board draws one. */
function TaskCard({ t, who, onOpen }: { t: ChannelTaskLine; who: Poster | null; onOpen: () => void }) {
  return (
    <button className={cx("flex w-full flex-col gap-1.5 rounded-[10px] border bg-panel px-3 py-2.5 text-left hover:bg-panel-2", t.needsYou ? "border-[#5c4a1e]" : "border-border")} onClick={onOpen}>
      <span className="flex w-full min-w-0 items-center gap-1.5 ui-text-11.5 text-muted">
        <TaskGlyph column={t.column} size={12} />
        <span className="truncate">{t.board || t.work}</span>
        <span className="shrink-0 font-mono">{t.key}</span>
        {who && (
          <span role="img" aria-label={`Owner: ${who.name}`} title={who.name} className="ml-auto flex">
            <Mark who={who} size={14} />
          </span>
        )}
      </span>
      <span className="ui-text-12.5 font-medium text-fg">{t.title}</span>
      {t.line && t.line !== (t.board || t.work) && <span className="ui-text-12 text-muted">{t.line}</span>}
    </button>
  );
}

const WORK_GLYPH: Record<WorkState, AgentState> = { waiting: "idle", ready: "idle", claimed: "working", blocked: "blocked", completed: "done", failed: "error", canceled: "idle" };
/** Each work state beside where the board has such a task. */
const WORK_STATES: [WorkState, string, string][] = [
  ["waiting", "Waiting", "To Do"],
  ["ready", "Ready", "To Do"],
  ["claimed", "Claimed", "In Progress"],
  ["blocked", "Blocked", "In Progress, needs you"],
  ["completed", "Completed", "Done"],
  ["failed", "Failed", "In Progress, failed"],
  ["canceled", "Canceled", "Canceled"],
];

export function ChannelPanel({ host, id, pinned, nameOf, archived, chip, tab, setTab, task, setTask, openSession }: { host: string; id: string; pinned: ChannelPinned; nameOf: (id: string) => string; archived: boolean; chip: ReturnType<typeof taskChip> | null; tab: PanelTab; setTab: (t: PanelTab) => void; task: string | null; setTask: (id: string | null) => void; openSession: (teammate: string) => void }) {
  const [editing, setEditing] = useState<string | null>(null);
  const [answering, setAnswering] = useState<Answering>(null);
  const [doneOpen, setDoneOpen] = useState(false);
  const row = useChannels((s) => channelsOf(s, host).find((r) => r.id === id));
  const data = useTasks((s) => (row ? s.data[`${host}/${row.workspace}`] : undefined));
  const known = data ? [...placedTasks(data), ...(data.linked ?? [])] : [];
  const rows = pinned.tasks ?? [];
  const list = channelTaskList(rows, known, nameOf);
  const detail = task ? channelTaskDetail(task, rows, known, nameOf) : null;
  const all = useStore((s) => s.sessions[host]) ?? NO_SESSIONS;
  const projects = useStore((s) => s.projects[host]) ?? [];
  const states = useStore(useShallow((s) => Object.fromEntries(all.map((x) => [x.id, sessionState(s, host, x.id)]))));
  const sessions = channelSessions(all, id, projects, nameOf, (sid) => states[sid] ?? null);
  const count = sessions.groups.reduce((n, g) => n + g.rows.length, 0);
  const g = pinnedGroups(pinned, nameOf, when);
  const gits = useStore(useShallow((s) => Object.fromEntries(all.filter((x) => x.channel === id).map((x) => [x.id, s.git[sesKey(host, x.id)]]))));
  const team = useTeam((s) => teamOf(s, host));
  const changes = channelChanges(all, id, projects, (sid) => gits[sid]);
  const agents = channelAgents(team, row?.teammates ?? [], all, id, (sid) => states[sid] ?? null, row?.chats);
  const diffBadge = (sid: string) => {
    const git = gits[sid];
    return badge(git ? diffText(git) : "");
  };
  /** The teammate whose session `sid` is, or the user. */
  const workerOf = (sid: string): Poster => {
    const mate = all.find((x) => x.id === sid)?.teammate;
    return mate ? posterOf(team, mate) : { name: "You" };
  };

  if (task && detail) {
    const asks = (row?.permissions ?? []).filter((p) => p.session === detail.session);
    const own = list.rows.find((t) => t.id === task);
    const state = rows.find((r) => r.id === task)?.state ?? "ready";
    const owner = own?.ownerId ? posterOf(team, own.ownerId) : null;
    const links = (label: string, linked: LinkedTask[]) =>
      linked.length > 0 && (
        <>
          <dt className="text-muted">{label}</dt>
          <dd aria-label={label} className="flex min-w-0 flex-col gap-1.5">
            {linked.map((l) => {
              const there = rows.find((r) => r.id === l.id);
              return (
                <button key={l.id} disabled={!l.open} className="group flex min-w-0 items-center gap-1.5 text-left" onClick={() => setTask(l.id)}>
                  <StateGlyph state={there ? WORK_GLYPH[there.state] : "idle"} size={15} />
                  <span className="shrink-0 font-mono ui-text-11.5 text-muted">{l.key}</span>
                  <span className="min-w-0 flex-1 truncate text-fg group-enabled:group-hover:text-accent">{l.title}</span>
                  <span className="shrink-0 ui-text-11.5 text-faint">{l.state}</span>
                </button>
              );
            })}
          </dd>
        </>
      );
    return (
      <aside aria-label={`Task ${detail.key}`} className="flex h-full min-h-0 flex-col">
        <TopRow>
          <TopButton title="Back to the channel" icon={<ChevronLeft size={13} className="text-muted" />} onClick={() => setTask(null)}>
            Channel
          </TopButton>
          {detail.onBoard && (
            <TopButton icon={<SquareKanban size={13} className="text-muted" />} onClick={() => openOnBoard(task)}>
              Open on board
            </TopButton>
          )}
        </TopRow>
        <Pane className="overflow-y-auto">
          <div className="px-4 pt-4">
            <div className="font-mono ui-text-11.5 text-faint">
              {detail.key} · from #{row?.slug}
            </div>
            <h2 className="mb-3 mt-1 ui-text-15 font-semibold text-fg">{detail.title}</h2>
            <dl className="mb-4 grid grid-cols-[auto_1fr] gap-x-4 gap-y-2 ui-text-12.5">
              <dt className="text-muted">Work</dt>
              <dd className="flex flex-wrap items-center gap-1.5">
                <StateGlyph state={WORK_GLYPH[state]} size={15} />
                <strong className="font-semibold text-fg">{detail.work}</strong>
                {asks.length > 0 && <span className="text-blocked">awaiting your approval</span>}
              </dd>
              {detail.board && own && (
                <>
                  <dt className="text-muted">Board</dt>
                  <dd className="flex items-center gap-1.5 text-muted">
                    <TaskGlyph column={own.column} size={12} />
                    {detail.board}
                  </dd>
                </>
              )}
              {owner && (
                <>
                  <dt className="text-muted">Owner</dt>
                  <dd className="flex min-w-0 items-center gap-1.5 text-fg">
                    <Mark who={owner} size={18} />
                    {owner.name}
                    <span className="truncate ui-text-11.5 text-faint">{owner.role}</span>
                  </dd>
                </>
              )}
              {links("Depends on", detail.dependsOn)}
              {links("Blocks", detail.blocks)}
            </dl>
            {asks.map((p) => (
              <div key={`${p.terminal}:${p.ask.id}`} className="mb-4">
                <div className="flex items-center gap-1.5 ui-text-12 text-muted">
                  {p.teammate && <Mark who={posterOf(team, p.teammate)} size={14} />}
                  {p.teammate ? `${nameOf(p.teammate)} asks` : "Your session asks"}
                  <Button size="sm" variant="ghost" className="ml-auto" onClick={() => selectSession(host, p.session)}>
                    Open session
                  </Button>
                </div>
                <PermissionCard ask={p.ask} cwd="" approval onAnswer={(d) => void answerPermission(host, p.terminal, p.ask.id, d === "allow")} />
              </div>
            ))}
          </div>
          {detail.description && (
            <Pin title="Description">
              <Markdown text={detail.description} kind="task" />
            </Pin>
          )}
          <Pin title="Work states">
            <ul className="overflow-hidden rounded-md border border-border [&>*+*]:border-t [&>*+*]:border-border">
              {WORK_STATES.map(([s, word, board]) => (
                <li key={s} aria-current={s === state || undefined} className={cx("flex h-7 items-center gap-2 px-2.5 ui-text-12.5", s === state && "bg-[#1d1a12]")}>
                  <StateGlyph state={WORK_GLYPH[s]} size={15} />
                  <span className="text-fg">{word}</span>
                  <span className="ml-auto ui-text-11.5 text-faint">{board}</span>
                </li>
              ))}
            </ul>
            <p className="pb-4 pt-2 ui-text-11.5 text-faint">Channel tasks are board tasks: the board keeps its own columns, the channel adds the work state.</p>
          </Pin>
        </Pane>
      </aside>
    );
  }

  const replies = row ? replyPicks(row) : null;
  const tasksLeft = list.rows.filter((t) => !t.done);
  const tasksDone = list.rows.filter((t) => t.done);
  const card = (t: ChannelTaskLine) => <TaskCard key={t.id} t={t} who={t.ownerId ? posterOf(team, t.ownerId) : null} onOpen={() => setTask(t.id)} />;
  const TABS: [PanelTab, string, number?][] = [["channel", "Channel"], ["sessions", "Sessions", count], ["agents", "Agents"], ["changes", "Changes"]];
  return (
    <aside aria-label="Channel panel" className="flex h-full min-h-0 flex-col">
      <TopRow>
        {chip?.id ? (
          <TopButton icon={<SquareKanban size={13} className="text-muted" />} onClick={() => openOnBoard(chip.id!)}>
            Open on board
          </TopButton>
        ) : (
          <span />
        )}
        {!archived && (
          <TopButton icon={<Archive size={13} className="text-muted" />} onClick={() => useStore.setState({ dialog: { kind: "close-channel", host, id } })}>
            Close channel
          </TopButton>
        )}
      </TopRow>
      <div className="flex h-ui-36 shrink-0 items-end px-2">
        <div role="tablist" aria-label="Channel panel" className="flex h-ui-32 min-w-0 items-stretch gap-0.5">
          {TABS.map(([t, label, n]) => (
            <button key={t} role="tab" aria-selected={tab === t} className={cx("flex shrink-0 items-center gap-2 rounded-t-[8px] px-3 ui-text-13 transition-colors", tab === t ? "bg-bg font-medium text-fg" : "text-muted hover:bg-tab-hover hover:text-fg")} onClick={() => setTab(t)}>
              {label}
              {n !== undefined && <span className="font-normal tabular-nums text-faint">{n}</span>}
            </button>
          ))}
        </div>
      </div>
      <Pane role="tabpanel" className="overflow-y-auto pb-4">
        {tab === "sessions" && (
          <>
            <p className="px-4 pt-4 ui-text-12 text-muted">{sessions.summary}</p>
            {sessions.groups.map((s) => (
              <Pin key={s.project} title={s.project} count={s.rows.length}>
                {s.rows.map((r) => (
                  <SessionLine
                    key={r.id}
                    host={host}
                    id={r.id}
                    state={states[r.id] ?? null}
                    name={r.name}
                    meta={
                      <>
                        <Mark who={workerOf(r.id)} size={14} />
                        <span className="truncate">{[r.who, r.agent].filter(Boolean).join(" · ")}</span>
                        {r.task && <span className="shrink-0 font-mono">· {r.task}</span>}
                      </>
                    }
                    end={r.needsYou ? needsYou : diffBadge(r.id)}
                  />
                ))}
              </Pin>
            ))}
            {count > 0 && <p className="px-4 pt-4 ui-text-11.5 text-faint">Sessions stay under their projects in the sidebar, tagged with the channel. Opening one leaves the channel; the back button returns here.</p>}
          </>
        )}
        {tab === "changes" && (
          <>
            <p className="px-4 pt-4 ui-text-12 text-muted">{changes.summary}</p>
            <div className="px-4 pt-2">
              {changes.rows.map((r) => (
                <SessionLine
                  key={r.id}
                  host={host}
                  id={r.id}
                  state={states[r.id] ?? null}
                  name={r.name}
                  meta={
                    <>
                      <Mark who={workerOf(r.id)} size={14} />
                      <span className="truncate">{[r.project, r.files].filter(Boolean).join(" · ")}</span>
                    </>
                  }
                  end={badge(r.diff)}
                />
              ))}
            </div>
          </>
        )}
        {tab === "agents" && (
          <>
            {agents.length === 0 && <p className="px-4 pt-4 ui-text-12.5 text-faint">No teammates in this channel.</p>}
            {agents.map((a) => (
              <section key={a.id} aria-label={a.name} className="px-4 pb-1 pt-4">
                <div className="flex min-w-0 items-center gap-2 pb-1 ui-text-12.5">
                  <Mark who={posterOf(team, a.id)} size={18} />
                  <span className="font-semibold text-fg">{a.name}</span>
                  <span className="min-w-0 flex-1 truncate ui-text-11.5 text-faint">{a.role}</span>
                  <span className={cx("shrink-0 ui-text-11.5", a.state === "needs you" ? "text-blocked" : "text-muted")}>{a.state}</span>
                </div>
                {row && <MateChatLine row={row} teammate={a.id} onOpen={() => openSession(a.id)} />}
                {a.sessions.map((s) => (
                  <SessionLine key={s.id} host={host} id={s.id} state={states[s.id] ?? null} name={s.name} meta={s.state} end={diffBadge(s.id)} />
                ))}
              </section>
            ))}
            {replies && (
              <Pin title="Replies without you">
                <div className="flex">
                  <Segmented label="Replies without you" value={String(replies.find((p) => p.on)?.value)} options={replies.map((p) => ({ id: String(p.value), label: p.label }))} onChange={(v) => void setPauseAfter(host, id, Number(v))} />
                </div>
                <p className="pt-2 ui-text-11.5 text-faint">After this many posts by its teammates in a row, the channel pauses and asks you. Their daily limits apply too.</p>
              </Pin>
            )}
          </>
        )}
        {tab === "channel" && (
          <>
            <Pin
              title="Goal"
              extra={
                !archived &&
                editing === null && (
                  <IconButton title="Edit goal" onClick={() => setEditing(pinned.goal)}>
                    <Pencil size={13} />
                  </IconButton>
                )
              }
            >
              {editing === null ? (
                <p className={cx("whitespace-pre-wrap break-words ui-text-13", pinned.goal.trim() ? "text-fg" : "text-faint")}>{g.goal}</p>
              ) : (
                <div className="flex flex-col gap-2">
                  <textarea aria-label="Goal" rows={4} value={editing} className="resize-none rounded-md border border-accent bg-panel-2 px-2 py-1.5 ui-text-13 text-fg outline-none" onChange={(e) => setEditing(e.target.value)} />
                  <div className="flex gap-1.5">
                    <Button
                      size="sm"
                      variant="primary"
                      onClick={() => {
                        // One the daemon did not take stays, to save again.
                        void setGoal(host, id, editing).then((taken) => taken && setEditing((now) => (now === editing ? null : now)));
                      }}
                    >
                      Save goal
                    </Button>
                    <Button size="sm" variant="ghost" onClick={() => setEditing(null)}>
                      Cancel
                    </Button>
                  </div>
                </div>
              )}
            </Pin>
            <Pin title="Decisions" count={g.decisions.length}>
              {g.decisions.length === 0 && <None>None yet. Decisions you approve are kept here.</None>}
              {g.decisions.map((d) => (
                <div key={d.id} className="flex gap-2 px-2 py-1.5">
                  <CheckCheck size={13} className="mt-[3px] shrink-0 text-done" />
                  <div className="min-w-0 flex-1">
                    <div className="ui-text-12.5 text-fg">
                      <Markdown text={d.text} kind="task" />
                    </div>
                    <div className="ui-text-11.5 text-faint">{d.line}</div>
                  </div>
                </div>
              ))}
            </Pin>
            <Pin title="Open questions" count={g.open.length} needs>
              {g.open.length === 0 && <None>None yet.</None>}
              <div className="flex flex-col gap-1">
                {g.open.map((q) => {
                  const post = pinned.open.find((p) => p.id === q.id);
                  const acts = post && postActions(post, archived);
                  const Icon = q.kind === "Blocker" ? OctagonAlert : MessageCircleQuestion;
                  return (
                    <div key={q.id} aria-label={q.kind} role="group" className={cx("flex gap-2 rounded-md border px-2 py-1.5", q.yours ? "border-[#5c4a1e] bg-[#1d1a12]" : "border-transparent")}>
                      <Icon size={13} className={cx("mt-[3px] shrink-0", !q.yours ? "text-faint" : q.kind === "Blocker" ? "text-error" : "text-blocked")} />
                      <div className="min-w-0 flex-1">
                        <div className="ui-text-12.5 text-fg">
                          <Markdown text={q.text} kind="task" />
                        </div>
                        <div className="ui-text-11.5 text-faint">{q.line}</div>
                        {acts && (acts.options.length > 0 || acts.answer) && answering?.post !== q.id && (
                          <div className="flex flex-wrap gap-1.5 pb-0.5 pt-1.5">
                            {acts.options.map((o) => (
                              <Button key={o} size="sm" onClick={() => void answerPost(host, id, q.id, { option: o })}>
                                {o}
                              </Button>
                            ))}
                            {acts.answer && (
                              <Button size="sm" variant="ghost" onClick={() => setAnswering({ post: q.id, text: "" })}>
                                Answer…
                              </Button>
                            )}
                          </div>
                        )}
                        {acts?.answer && answering?.post === q.id && (
                          <div className="py-1">
                            <AnswerForm host={host} channel={id} answering={answering} setAnswering={setAnswering} />
                          </div>
                        )}
                      </div>
                    </div>
                  );
                })}
              </div>
            </Pin>
            <Pin title="Tasks" count={list.summary || undefined}>
              {list.rows.length === 0 && <None>Tasks its teammates make here are board tasks.</None>}
              <div className="flex flex-col gap-2">
                {tasksLeft.map(card)}
                {tasksDone.length > 0 && (
                  <button aria-expanded={doneOpen} className="flex items-center gap-1 py-1 ui-text-12 text-muted hover:text-fg" onClick={() => setDoneOpen(!doneOpen)}>
                    {doneOpen ? <ChevronDown size={13} /> : <ChevronRight size={13} />}
                    {tasksDone.length} done
                  </button>
                )}
                {doneOpen && tasksDone.map(card)}
              </div>
            </Pin>
          </>
        )}
      </Pane>
    </aside>
  );
}
