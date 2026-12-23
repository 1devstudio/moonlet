// A channel in the main area (X146): its header, its feed with typed posts
// and folded side talk, the Agents strip and the composer.
import { CheckCircle2, ChevronDown, ChevronRight, CircleAlert, Hash, HelpCircle, MessageSquare, Paperclip, X, Moon, Pencil, Send, ArrowRightLeft, Gavel } from "lucide-react";
import { useLayoutEffect, useMemo, useRef, useState, type ReactNode } from "react";
import { type FeedFilter, feedItems, filterNote, foldLabel, postActions, postOutcome } from "../lib/channelFeed";
import { channelBoxes, channelsOf, answerPermission, answerPost, decidePost, loadEarlier, openAttachment, pinnedOf, postsOf, reopenChannel, resumeChannel, sendBox, stopChannel, setGoal, setTeammates, useChannels } from "../lib/channelStore";
import { pinnedGroups } from "../lib/channelPinned";
import { insertMention, mentionAt, mentionRows } from "../lib/channelMention";
import { attachable, fileSize } from "../lib/channelAttach";
import { type FeedAt, feedScroll } from "../lib/channelCompose";
import { taskOwner, wakeLine } from "../lib/channelWakes";
import { cx } from "../lib/cx";
import type { ChannelPermission, Post, PostKind } from "../lib/protocol";
import { selectSession, sesKey, sessionState, useStore } from "../lib/store";
import { channelAgents, channelChanges, diffText, taskChip } from "../lib/channelPanel";
import { channelTaskDetail, channelTaskList, type LinkedTask } from "../lib/channelTasks";
import { setMode } from "../lib/mode";
import { placedTasks, useTasks } from "../lib/tasksStore";
import { archivedLine, channelBars, channelSessions, inviteMenu, runningLine, type ChannelSessionRow } from "../lib/channels";
import { Menu } from "./Menu";
import type { Session } from "../lib/protocol";
import { useShallow } from "zustand/react/shallow";
import { END_LABEL, teamRows } from "../lib/team";
import { openWiki, teamOf, updateTeammate, useTeam } from "../lib/teamStore";
import { Markdown, PermissionCard } from "./AgentView";
import { WorkspaceMark } from "./WorkspaceSwitcher";
import { Button, IconButton, inputCls } from "./ui";

/** A post's type as text and icon, never colour alone. */
export const KIND: Partial<Record<PostKind, { label: string; icon: ReactNode }>> = {
  ask: { label: "Ask", icon: <HelpCircle size={13} /> },
  handoff: { label: "Handoff", icon: <ArrowRightLeft size={13} /> },
  decision: { label: "Decision", icon: <Gavel size={13} /> },
  blocker: { label: "Blocker", icon: <CircleAlert size={13} /> },
  done: { label: "Done", icon: <CheckCircle2 size={13} /> },
};

/** A Blocker for what a channel's session asks to use, answered in the session's own chat. */
export function ChannelAsk({ host, p, author }: { host: string; p: ChannelPermission; author: string }) {
  return (
    <article aria-label={`Blocker from ${author}`} className="flex flex-col gap-1 rounded-lg border border-border px-3 py-2">
      <div className="flex items-center gap-2 ui-text-12">
        <span className="font-semibold text-fg">{author}</span>
        <span className="flex items-center gap-1 text-muted">
          {KIND.blocker!.icon}
          {KIND.blocker!.label}
        </span>
        {p.ask.asked_at && <span className="text-faint">{time(p.ask.asked_at)}</span>}
        <Button size="sm" variant="ghost" className="ml-auto" onClick={() => selectSession(host, p.session)}>
          Open session
        </Button>
      </div>
      <div className="ui-text-14 text-fg">
        {p.task && `${p.task} · `}
        {p.session_name}: awaiting your approval
      </div>
      <PermissionCard ask={p.ask} cwd="" approval onAnswer={(d) => void answerPermission(host, p.terminal, p.ask.id, d === "allow")} />
    </article>
  );
}

const FILTERS: [FeedFilter, string][] = [
  ["all", "All"],
  ["decisions", "Decisions"],
  ["asks", "Asks"],
  ["blockers", "Blockers"],
];

export const time = (at: number) => new Date(at).toLocaleTimeString([], { hour: "numeric", minute: "2-digit" });
const day = (at: number) => {
  const d = new Date(at);
  const today = new Date();
  return d.toDateString() === today.toDateString() ? "Today" : d.toLocaleDateString([], { weekday: "long", day: "numeric", month: "long" });
};

/** The files a post carries, each opened on a click. */
export function PostFiles({ host, p }: { host: string; p: Post }) {
  if (!p.files?.length) return null;
  return (
    <div className="flex flex-wrap gap-1.5">
      {p.files.map((f) => (
        <button key={f.sha256} title={`Open ${f.name}`} className="rounded-md border border-border px-2 py-0.5 ui-text-12 text-muted hover:text-fg" onClick={() => void openAttachment(host, p.channel, f)}>
          {f.name} · {fileSize(f.size)}
        </button>
      ))}
    </div>
  );
}

type Answering = { post: string; text: string } | null;

/** An answer in the user's own words; one the daemon did not take stays. */
function AnswerForm({ host, channel, answering, setAnswering }: { host: string; channel: string; answering: NonNullable<Answering>; setAnswering: (to: Answering | ((was: Answering) => Answering)) => void }) {
  const { post, text } = answering;
  return (
    <form
      className="flex items-center gap-2 pt-1"
      onSubmit={(e) => {
        e.preventDefault();
        if (!text.trim()) return;
        void answerPost(host, channel, post, { text }).then((taken) => taken && setAnswering((a) => (a?.post === post ? null : a)));
      }}
    >
      <input aria-label="Answer" autoFocus className={cx(inputCls, "min-w-0 flex-1")} value={text} placeholder="Your answer" onChange={(e) => setAnswering({ post, text: e.target.value })} onKeyDown={(e) => e.key === "Escape" && setAnswering(null)} />
      <Button size="sm" variant="primary" type="submit" disabled={!text.trim()}>
        Send
      </Button>
    </form>
  );
}

export function ChannelView({ host, id }: { host: string; id: string }) {
  const c = useChannels((s) => channelsOf(s, host).find((r) => r.id === id));
  const posts = useChannels((s) => postsOf(s, host, id));
  const team = useTeam((s) => teamOf(s, host));
  const projects = useStore((s) => s.projects[host]) ?? [];
  const terminals = useStore((s) => s.terminals[host]);
  const [filter, setFilter] = useState<FeedFilter>("all");
  const key = `${host}:${id}`;
  const { text, files: held, sending } = channelBoxes.use((s) => channelBoxes.of(key, s));
  const setText = (t: string) => channelBoxes.setText(key, t);
  const [open, setOpen] = useState<Record<string, boolean>>({});
  const [panel, setPanel] = useState(true);
  const [tab, setTab] = useState<PanelTab>("channel");
  const [task, setTask] = useState<string | null>(null);
  const [refused, setRefused] = useState<{ file: File; why: string }[]>([]);
  const picker = useRef<HTMLInputElement>(null);
  const box = useRef<HTMLTextAreaElement>(null);
  const [caret, setCaret] = useState(0);
  const [picked, setPicked] = useState(0);
  const [menuShut, setMenuShut] = useState(false);
  const working = useStore(useShallow((s) => (s.sessions[host] ?? NO_SESSIONS).filter((x) => x.channel === id && !x.archived && sessionState(s, host, x.id) === "working")));
  const [answering, setAnswering] = useState<Answering>(null);
  const pinned = useChannels((s) => pinnedOf(s, host, id));
  const nameOf = (tid: string) => team.find((t) => t.id === tid)?.name ?? "A former teammate";
  const items = useMemo(() => feedItems(posts, filter, day), [posts, filter]);
  const running = filter === "all" ? runningLine(working, nameOf) : null;
  const feed = useRef<HTMLDivElement>(null);
  const at = useRef<FeedAt | null>(null);
  // After every render: anything that shows may have made the feed taller.
  useLayoutEffect(() => {
    const el = feed.current;
    if (!el) return;
    const end = posts[posts.length - 1];
    const now: FeedAt = { top: el.scrollTop, height: el.scrollHeight, client: el.clientHeight, view: `${id} ${filter}`, first: posts[0]?.seq ?? 0, last: end?.seq ?? 0, mine: end?.author.kind === "user" };
    const to = feedScroll(at.current, now);
    if (to !== null) el.scrollTop = to;
    at.current = { ...now, top: el.scrollTop };
  });
  const tasks = useTasks((t) => (c ? t.data[`${host}/${c.workspace}`] : undefined));
  if (!c) return null;
  const archived = c.state === "archived";
  const chip = c.task ? taskChip(c.task, tasks ? [...placedTasks(tasks), ...(tasks.linked ?? [])] : []) : null;
  const summaryPage = c.summary_pages?.[0];
  const states = Object.fromEntries(Object.values(terminals ?? {}).map((t) => [t.id, t.agent_state]));
  const members = teamRows(team, c.workspace, states).filter((r) => c.teammates.includes(r.id));
  const pairs: [string, string][] = members.map((m) => [m.id, m.name]);
  const wakes = wakeLine(text, [], pairs, (key) => taskOwner(key, pinned?.tasks ?? [], c.tasks ?? []), (tid) => {
    const end = members.find((m) => m.id === tid)?.end;
    return end === "paused" ? "paused" : end === "limit" ? "limit" : null;
  });
  const author = (p: Post) => (p.author.kind === "user" ? "You" : p.author.kind === "moonlet" ? "moonlet" : nameOf(p.author.id));
  const send = () => {
    setRefused([]);
    void sendBox(host, c);
  };
  // They wait now, whenever they were asked: after the posts.
  const asks = filter === "all" || filter === "blockers" ? (c.permissions ?? []) : [];
  const typed = menuShut ? null : mentionAt(text, caret);
  const mates = typed ? mentionRows(typed.query, members.map((m) => ({ id: m.id, name: m.name, role: team.find((t) => t.id === m.id)?.role ?? "", paused: m.end === "paused", atLimit: m.end === "limit" })), working) : [];
  const mention = (name: string) => {
    if (!typed) return;
    const put = insertMention(text, caret, typed.at, name);
    setText(put.text);
    setCaret(put.caret);
    setPicked(0);
    requestAnimationFrame(() => {
      box.current?.focus();
      box.current?.setSelectionRange(put.caret, put.caret);
    });
  };
  const attach = (picked: File[]) => {
    const got = attachable(held, picked);
    channelBoxes.setFiles(key, [...held, ...got.take]);
    setRefused(got.refused);
  };
  return (
    <div className="flex h-full min-w-0 flex-col">
      <header data-tauri-drag-region="deep" aria-label="Channel" className="drag flex h-ui-44 shrink-0 items-center gap-3 pl-3 pr-[6px]">
        <Hash size={18} className="shrink-0 text-faint" />
        <div className="flex min-w-0 flex-1 flex-col">
          <h1 className="truncate ui-text-14 font-semibold leading-tight text-fg">{c.slug}</h1>
          <span className="truncate ui-text-12 leading-tight text-muted">{c.projects.flatMap((p) => projects.find((x) => x.id === p)?.name ?? []).join(" · ")}</span>
        </div>
        {chip && <span className="no-drag shrink-0 rounded-md border border-border px-2 py-0.5 ui-text-12 text-muted">{chip.text}</span>}
        {chip?.id && (
          <Button
            size="sm"
            variant="ghost"
            className="no-drag"
            onClick={() => {
              useTasks.setState({ selected: chip.id });
              setMode("tasks");
            }}
          >
            Open on board
          </Button>
        )}
        <span className="flex shrink-0 gap-0.5">
          {members.map((m) => (
            <span key={m.id} title={m.name} className="flex">
              <WorkspaceMark name={m.name} color={m.color} size={20} />
            </span>
          ))}
        </span>
        {!archived && (
          <Menu
            width={260}
            items={[
              ...inviteMenu(team, c.workspace, c.projects, projects, c.teammates).map((t) => ({ label: t.name, checked: t.checked, disabled: t.checked ? undefined : (t.why ?? undefined), onSelect: () => void setTeammates(host, id, t.checked ? c.teammates.filter((x) => x !== t.id) : [...c.teammates, t.id]) })),
              { kind: "divider" as const },
              { label: "Hire a teammate…", onSelect: () => useStore.setState({ dialog: { kind: "hire", host, workspace: c.workspace } }) },
            ]}
            trigger={(open) => (
              <Button size="sm" variant="ghost" aria-haspopup="menu" className="no-drag" onClick={open}>
                Invite
              </Button>
            )}
          />
        )}
        {!archived && (
          <Button size="sm" variant="ghost" className="no-drag" onClick={() => useStore.setState({ dialog: { kind: "close-channel", host, id } })}>
            Close channel
          </Button>
        )}
        <Button size="sm" variant="ghost" aria-pressed={panel} className="no-drag" onClick={() => setPanel(!panel)}>
          Panel
        </Button>
      </header>
      <div className="flex min-h-0 flex-1">
        <div className="flex min-w-0 flex-1 flex-col">
          <div role="toolbar" aria-label="Filter the feed" className="flex shrink-0 items-center gap-1.5 border-b border-border px-4 pb-2">
            {FILTERS.map(([f, label]) => (
              <button key={f} aria-pressed={filter === f} className={cx("rounded-full px-2.5 py-0.5 ui-text-12", filter === f ? "bg-hover text-fg" : "text-muted hover:text-fg")} onClick={() => setFilter(f)}>
                {label}
              </button>
            ))}
            {filterNote(filter) && <span className="ml-2 ui-text-12 text-faint">{filterNote(filter)}</span>}
          </div>
          <div ref={feed} aria-label="Feed" className="min-h-0 flex-1 overflow-y-auto [overflow-anchor:none]" onScroll={(e) => at.current && (at.current.top = e.currentTarget.scrollTop)}>
            <div className="mx-auto flex max-w-[760px] flex-col gap-3 px-4 py-4">
              {(posts[0]?.seq ?? 1) > 1 && (
                <Button size="sm" variant="ghost" className="self-center" onClick={() => void loadEarlier(host, id)}>
                  Show earlier posts
                </Button>
              )}
              {items.length === 0 && !asks.length && <div className="py-10 text-center ui-text-13 text-faint">No posts yet.</div>}
              {items.map((item, i) => {
                if (item.kind === "day")
                  return (
                    <div key={`d${i}`} className="flex items-center gap-3 ui-text-12 text-faint">
                      <span className="h-px flex-1 bg-border" />
                      {item.label}
                      <span className="h-px flex-1 bg-border" />
                    </div>
                  );
                if (item.kind === "fold") {
                  const key = item.posts[0].id;
                  return (
                    <div key={key} className="rounded-lg border border-border">
                      <button className="flex w-full items-center gap-2 px-3 py-2 text-left ui-text-12 text-muted hover:text-fg" aria-expanded={!!open[key]} onClick={() => setOpen({ ...open, [key]: !open[key] })}>
                        {open[key] ? <ChevronDown size={13} /> : <ChevronRight size={13} />}
                        <MessageSquare size={13} />
                        {foldLabel(item, nameOf)}
                        <span className="text-faint">
                          {time(item.from)}–{time(item.to)}
                        </span>
                      </button>
                      {open[key] && (
                        <div className="flex flex-col gap-2 border-t border-border px-3 py-2">
                          {item.posts.map((p) => (
                            <div key={p.id} className="ui-text-13 text-muted">
                              <span className="font-medium text-fg">{author(p)}</span> <span className="text-faint">{time(p.at)}</span>
                              <Markdown text={p.text} />
                              <PostFiles host={host} p={p} />
                            </div>
                          ))}
                        </div>
                      )}
                    </div>
                  );
                }
                const p = item.post;
                if (p.kind === "system")
                  return (
                    <div key={p.id} className="flex items-start gap-2 ui-text-12 text-muted">
                      <Moon size={13} className="mt-0.5 shrink-0 text-faint" />
                      <span className="min-w-0 flex-1">{p.text}</span>
                      <span className="shrink-0 text-faint">{time(p.at)}</span>
                    </div>
                  );
                const kind = KIND[p.kind];
                const acts = postActions(p, archived);
                const outcome = postOutcome(p, nameOf, time);
                return (
                  <article key={p.id} aria-label={`${kind?.label ?? "Message"} from ${author(p)}`} className={cx("flex flex-col gap-1", kind && "rounded-lg border border-border px-3 py-2")}>
                    <div className="flex items-center gap-2 ui-text-12">
                      <span className="font-semibold text-fg">{author(p)}</span>
                      {kind && (
                        <span className="flex items-center gap-1 text-muted">
                          {kind.icon}
                          {kind.label}
                        </span>
                      )}
                      <span className="text-faint">{time(p.at)}</span>
                    </div>
                    <div className="ui-text-14 text-fg">
                      <Markdown text={p.text} />
                    </div>
                    <PostFiles host={host} p={p} />
                    {(acts.options.length > 0 || acts.decide || acts.answer) && (
                      <div className="flex flex-wrap gap-1.5 pt-1">
                        {acts.options.map((o) => (
                          <Button key={o} size="sm" onClick={() => void answerPost(host, id, p.id, { option: o })}>
                            {o}
                          </Button>
                        ))}
                        {acts.answer && answering?.post !== p.id && (
                          <Button size="sm" variant="ghost" onClick={() => setAnswering({ post: p.id, text: "" })}>
                            Answer…
                          </Button>
                        )}
                        {acts.decide && (
                          <>
                            <Button size="sm" variant="primary" onClick={() => void decidePost(host, id, p.id, true)}>
                              Approve
                            </Button>
                            <Button size="sm" onClick={() => void decidePost(host, id, p.id, false)}>
                              Reject
                            </Button>
                          </>
                        )}
                      </div>
                    )}
                    {acts.answer && answering?.post === p.id && (
                      <AnswerForm host={host} channel={id} answering={answering} setAnswering={setAnswering} />
                    )}
                    {outcome && <div className="ui-text-12 text-muted">{outcome}</div>}
                  </article>
                );
              })}
              {running && (
                <section aria-label="Sessions running" className="flex flex-col gap-1 rounded-lg border border-border px-3 py-2">
                  <div className="flex items-center gap-2 ui-text-12 text-muted">
                    <span className="min-w-0 flex-1">{running.text}</span>
                    <Button
                      size="sm"
                      variant="ghost"
                      onClick={() => {
                        setTask(null);
                        setTab("sessions");
                        setPanel(true);
                      }}
                    >
                      Show in panel
                    </Button>
                  </div>
                  {running.rows.map((r) => (
                    <PanelSession key={r.id} host={host} id={r.id} name={r.name} line={r.who} end={<span className="shrink-0 ui-text-11.5 text-muted">running</span>} />
                  ))}
                </section>
              )}
              {asks.map((p) => (
                <ChannelAsk key={`${p.terminal}:${p.ask.id}`} host={host} p={p} author={p.teammate ? nameOf(p.teammate) : "Your session"} />
              ))}
            </div>
          </div>
          {!archived && (
            <div className="mx-auto w-full max-w-[760px] shrink-0 px-4 pb-4">
              {channelBars(c, team).map((b) => (
                <div key={b.kind === "limit" ? b.teammate : b.kind} role="status" aria-label={b.kind === "limit" ? "Daily limit" : "Paused"} className="mb-2 flex items-center gap-2 rounded-[10px] border border-border bg-panel px-3 py-2">
                  <span className="min-w-0 flex-1 ui-text-12 text-fg">{b.text}</span>
                  {b.kind === "runaway" && (
                    <>
                      <Button size="sm" variant="ghost" onClick={() => void stopChannel(host, id)}>
                        Stop
                      </Button>
                      <Button size="sm" variant="primary" onClick={() => void resumeChannel(host, id)}>
                        Let them continue
                      </Button>
                    </>
                  )}
                  {b.kind === "limit" && (
                    <Button size="sm" variant="primary" onClick={() => updateTeammate(host, { id: b.teammate, raise_today: b.raiseTo })}>
                      {b.raise}
                    </Button>
                  )}
                </div>
              ))}
              {members.length > 0 && (
                <div aria-label="Agents" className="mb-1.5 truncate ui-text-12 text-muted">
                  {members.map((m) => `${m.name} ${END_LABEL[m.end].toLowerCase()}`).join(" · ")}
                </div>
              )}
              <div className="relative rounded-[10px] border border-border bg-panel-2 px-3 py-2">
              {mates.length > 0 && (
                <div id="channel-mentions" role="listbox" aria-label="Channel members" className="absolute bottom-full left-0 z-10 mb-1 max-h-60 w-full max-w-[460px] overflow-y-auto rounded-[10px] border border-border-strong bg-panel p-1 shadow-2xl">
                  {mates.map((m, i) => (
                    <button key={m.id} role="option" aria-selected={i === picked} className={cx("flex w-full items-baseline gap-2 rounded-md px-2 py-1.5 text-left ui-text-13", i === picked && "bg-hover")} onMouseDown={(e) => e.preventDefault()} onMouseEnter={() => setPicked(i)} onClick={() => mention(m.name)}>
                      <span className="shrink-0 text-fg">@{m.name}</span>
                      <span className="shrink-0 ui-text-12 text-muted">{m.role}</span>
                      <span className="ml-auto min-w-0 truncate ui-text-12 text-faint">{m.state}</span>
                    </button>
                  ))}
                </div>
              )}
              {(held.length > 0 || refused.length > 0) && (
                <div aria-label="Attachments" className="flex flex-wrap gap-1.5 pb-2">
                  {held.map((f, i) => (
                    <span key={`${f.name}-${i}`} className="flex items-center gap-1 rounded-md border border-border px-2 py-0.5 ui-text-12 text-fg">
                      <Paperclip size={12} className="text-faint" />
                      {f.name} <span className="text-faint">· {fileSize(f.size)}</span>
                      <button title={`Remove ${f.name}`} className="text-faint hover:text-fg" onClick={() => channelBoxes.setFiles(key, held.filter((_, j) => j !== i))}>
                        <X size={12} />
                      </button>
                    </span>
                  ))}
                  {refused.map(({ file, why }, i) => (
                    <span key={`r-${file.name}-${i}`} className="flex items-center gap-1 rounded-md border border-blocked/50 px-2 py-0.5 ui-text-12 text-muted">
                      <CircleAlert size={12} className="text-blocked" />
                      {file.name} <span className="text-faint">· {fileSize(file.size)}</span> <span className="text-blocked">{why}</span>
                      <button title={`Dismiss ${file.name}`} className="text-faint hover:text-fg" onClick={() => setRefused(refused.filter((_, j) => j !== i))}>
                        <X size={12} />
                      </button>
                    </span>
                  ))}
                </div>
              )}
              <div className="flex items-end gap-2">
                <textarea
                  ref={box}
                  aria-label="Message"
                  aria-expanded={mates.length > 0}
                  aria-controls="channel-mentions"
                  onSelect={(e) => setCaret(e.currentTarget.selectionStart)}
                  rows={2}
                  value={text}
                  placeholder={`Message #${c.slug}`}
                  className="min-h-0 flex-1 resize-none bg-transparent ui-text-14 text-fg outline-none placeholder:text-faint"
                  onChange={(e) => {
                    setText(e.target.value);
                    setCaret(e.target.selectionStart);
                    setPicked(0);
                    setMenuShut(false);
                  }}
                  onKeyDown={(e) => {
                    // Enter picks an input method's word, and sends nothing.
                    if (e.nativeEvent.isComposing) return;
                    if (mates.length > 0) {
                      const step = e.key === "ArrowDown" ? 1 : e.key === "ArrowUp" ? -1 : 0;
                      if (step) {
                        e.preventDefault();
                        return setPicked((picked + step + mates.length) % mates.length);
                      }
                      if (e.key === "Escape") {
                        e.preventDefault();
                        return setMenuShut(true);
                      }
                      if ((e.key === "Enter" && !e.shiftKey) || e.key === "Tab") {
                        e.preventDefault();
                        return mention(mates[Math.min(picked, mates.length - 1)].name);
                      }
                    }
                    if (e.key === "Enter" && !e.shiftKey) {
                      e.preventDefault();
                      send();
                    }
                  }}
                />
                <input
                  ref={picker}
                  type="file"
                  multiple
                  hidden
                  aria-label="Files to attach"
                  onChange={(e) => {
                    attach([...(e.target.files ?? [])]);
                    e.target.value = "";
                  }}
                />
                <IconButton title="Attach files (up to 10, 25 MB each)" onClick={() => picker.current?.click()}>
                  <Paperclip size={14} />
                </IconButton>
                <Button size="sm" variant="primary" disabled={sending || (!text.trim() && held.length === 0)} title="Send" onClick={() => send()}>
                  <Send size={14} />
                </Button>
              </div>
              </div>
              <div className="mt-1 ui-text-12 text-faint">
                {wakes.text}
                {wakes.hint && <span> · {wakes.hint}</span>}
              </div>
            </div>
          )}
          {archived && (
            <div role="status" aria-label="Archived" className="flex shrink-0 items-center gap-2 border-t border-border px-4 py-2">
              <span className="min-w-0 flex-1 truncate ui-text-12 text-muted">{archivedLine(c, (ms) => new Date(ms).toLocaleDateString([], { day: "numeric", month: "long" }))}</span>
              {summaryPage && (
                <Button size="sm" variant="ghost" onClick={() => openWiki(host, c.workspace, { page: summaryPage })}>
                  Open summary
                </Button>
              )}
              <Button size="sm" onClick={() => void reopenChannel(host, id)}>
                Reopen
              </Button>
            </div>
          )}
        </div>
        {panel && pinned && <ChannelPanel host={host} id={id} pinned={pinned} nameOf={nameOf} archived={archived} tab={tab} setTab={setTab} task={task} setTask={setTask} />}
      </div>
    </div>
  );
}

type PanelTab = "channel" | "sessions" | "agents" | "changes";

/** The right panel's Channel tab: the goal, which the user edits, the recorded Decisions and the open questions. */
function ChannelPanel({ host, id, pinned, nameOf, archived, tab, setTab, task, setTask }: { tab: PanelTab; setTab: (t: PanelTab) => void; task: string | null; setTask: (id: string | null) => void; host: string; id: string; pinned: import("../lib/protocol").ChannelPinned; nameOf: (id: string) => string; archived: boolean }) {
  const [editing, setEditing] = useState<string | null>(null);
  const [answering, setAnswering] = useState<Answering>(null);
  const row = useChannels((s) => channelsOf(s, host).find((r) => r.id === id));
  const data = useTasks((s) => (row ? s.data[`${host}/${row.workspace}`] : undefined));
  const known = data ? [...placedTasks(data), ...(data.linked ?? [])] : [];
  const list = channelTaskList(pinned.tasks ?? [], known, nameOf);
  const detail = task ? channelTaskDetail(task, pinned.tasks ?? [], known, nameOf) : null;
  const all = useStore((s) => s.sessions[host]) ?? NO_SESSIONS;
  const projects = useStore((s) => s.projects[host]) ?? [];
  const states = useStore(useShallow((s) => Object.fromEntries(all.map((x) => [x.id, sessionState(s, host, x.id)]))));
  const sessions = channelSessions(all, id, projects, nameOf, (sid) => states[sid] ?? null);
  const g = pinnedGroups(pinned, nameOf, time);
  const gits = useStore(useShallow((s) => Object.fromEntries(all.filter((x) => x.channel === id).map((x) => [x.id, s.git[sesKey(host, x.id)]]))));
  const team = useTeam((s) => teamOf(s, host));
  const members = useChannels((s) => channelsOf(s, host).find((r) => r.id === id)?.teammates) ?? [];
  const changes = channelChanges(all, id, projects, (sid) => gits[sid]);
  const agents = channelAgents(team, members, all, id, (sid) => states[sid] ?? null);
  const heading = (text: string, extra?: ReactNode) => (
    <div className="flex items-center gap-1 pb-1 ui-text-12 font-semibold text-muted">
      <span className="flex-1">{text}</span>
      {extra}
    </div>
  );
  if (task && detail) {
    const asks = (row?.permissions ?? []).filter((p) => p.session === detail.session);
    const links = (label: string, all: LinkedTask[]) =>
      all.length > 0 && (
        <section aria-label={label}>
          {heading(label)}
          {all.map((l) => (
            <button key={l.id} disabled={!l.open} className="flex w-full flex-col items-start rounded-md px-2 py-1.5 text-left enabled:hover:bg-tab-hover" onClick={() => setTask(l.id)}>
              <span className="ui-text-13 text-fg">
                {l.key} {l.title}
              </span>
              <span className="ui-text-12 text-faint">{l.state}</span>
            </button>
          ))}
        </section>
      );
    return (
      <aside aria-label={`Task ${detail.key}`} className="flex w-[320px] shrink-0 flex-col gap-5 overflow-y-auto border-l border-border px-4 py-3">
        <div className="flex items-center gap-1.5">
          <Button size="sm" variant="ghost" onClick={() => setTask(null)}>
            Back
          </Button>
          {detail.onBoard && (
            <Button
              size="sm"
              variant="ghost"
              className="ml-auto"
              onClick={() => {
                useTasks.setState({ selected: task });
                setMode("tasks");
              }}
            >
              Open on board
            </Button>
          )}
        </div>
        <div>
          <div className="ui-text-12 text-muted">
            {detail.key} · from #{row?.slug}
          </div>
          <h2 className="ui-text-14 font-semibold text-fg">{detail.title}</h2>
        </div>
        <dl className="grid grid-cols-[72px_1fr] gap-y-1 ui-text-13">
          <dt className="text-muted">Work</dt>
          <dd className={detail.work === "Blocked" ? "text-blocked" : "text-fg"}>{detail.work}</dd>
          {detail.board && (
            <>
              <dt className="text-muted">Board</dt>
              <dd className="text-fg">{detail.board}</dd>
            </>
          )}
          {detail.owner && (
            <>
              <dt className="text-muted">Owner</dt>
              <dd className="text-fg">{detail.owner}</dd>
            </>
          )}
        </dl>
        {asks.map((p) => (
          <ChannelAsk key={`${p.terminal}:${p.ask.id}`} host={host} p={p} author={p.teammate ? nameOf(p.teammate) : "Your session"} />
        ))}
        {links("Depends on", detail.dependsOn)}
        {links("Blocks", detail.blocks)}
        {detail.description && (
          <section aria-label="Description">
            {heading("Description")}
            <Markdown text={detail.description} kind="task" />
          </section>
        )}
      </aside>
    );
  }
  return (
    <aside aria-label="Channel panel" className="flex w-[320px] shrink-0 flex-col gap-5 overflow-y-auto border-l border-border px-4 py-3">
      <div role="tablist" aria-label="Channel panel" className="flex gap-1">
        {(["channel", "sessions", "agents", "changes"] as const).map((t) => (
          <button key={t} role="tab" aria-selected={tab === t} className={cx("rounded-md px-2 py-0.5 ui-text-12", tab === t ? "bg-hover text-fg" : "text-muted hover:text-fg")} onClick={() => setTab(t)}>
            {t !== "sessions" ? { channel: "Channel", agents: "Agents", changes: "Changes" }[t] : `Sessions${sessions.summary === "No sessions yet" ? "" : ` (${sessions.groups.reduce((n, g) => n + g.rows.length, 0)})`}`}
          </button>
        ))}
      </div>
      {tab === "sessions" ? (
        <SessionsTab host={host} groups={sessions.groups} summary={sessions.summary} diff={(sid) => (gits[sid] ? diffText(gits[sid]) : "")} />
      ) : tab === "changes" ? (
        <div className="flex flex-col gap-3">
          <p className="ui-text-12 text-muted">{changes.summary}</p>
          {changes.rows.map((r) => (
            <PanelSession key={r.id} host={host} id={r.id} name={r.name} end={<span className="shrink-0 font-mono ui-text-11.5 text-muted">{r.diff}</span>} line={[r.project, r.files].filter(Boolean).join(" · ")} />
          ))}
        </div>
      ) : tab === "agents" ? (
        <div className="flex flex-col gap-4">
          {agents.length === 0 && <p className="ui-text-12 text-faint">No teammates in this channel.</p>}
          {agents.map((a) => (
            <section key={a.id} aria-label={a.name}>
              <div className="flex items-baseline gap-2 pb-1">
                <span className="ui-text-13 font-medium text-fg">{a.name}</span>
                <span className="min-w-0 flex-1 truncate ui-text-12 text-faint">{a.role}</span>
                <span className={cx("shrink-0 ui-text-12", a.state === "needs you" ? "text-blocked" : "text-muted")}>{a.state}</span>
              </div>
              {a.sessions.map((s) => (
                <PanelSession key={s.id} host={host} id={s.id} name={s.name} line={s.state} />
              ))}
            </section>
          ))}
        </div>
      ) : (
        <>
      <section aria-label="Goal">
        {heading(
          "Goal",
          !archived && editing === null && (
            <IconButton title="Edit goal" className="h-6 w-6" onClick={() => setEditing(pinned.goal)}>
              <Pencil size={13} />
            </IconButton>
          ),
        )}
        {editing === null ? (
          <p className={cx("ui-text-13", pinned.goal.trim() ? "text-fg" : "text-faint")}>{g.goal}</p>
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
      </section>
      <section aria-label="Decisions">
        {heading(`Decisions (${g.decisions.length})`)}
        {g.decisions.length === 0 && <p className="ui-text-13 text-faint">None recorded yet.</p>}
        {g.decisions.map((d) => (
          <div key={d.id} className="py-1">
            <div className="ui-text-13 text-fg">
              <Markdown text={d.text} />
            </div>
            <div className="ui-text-12 text-faint">{d.line}</div>
          </div>
        ))}
      </section>
      <section aria-label="Open questions">
        {heading(`Open questions (${g.open.length})`)}
        {g.open.length === 0 && <p className="ui-text-13 text-faint">Nothing open.</p>}
        {g.open.map((q) => {
          const post = pinned.open.find((p) => p.id === q.id);
          const acts = post && postActions(post, archived);
          return (
            <div key={q.id} className="py-1">
              <div className="ui-text-12 text-muted">{q.kind}</div>
              <div className="ui-text-13 text-fg">
                <Markdown text={q.text} />
              </div>
              <div className="ui-text-12 text-faint">{q.line}</div>
              {acts && (acts.options.length > 0 || acts.answer) && (
                <div className="flex flex-wrap gap-1 pt-1">
                  {acts.options.map((o) => (
                    <Button key={o} size="sm" onClick={() => void answerPost(host, id, q.id, { option: o })}>
                      {o}
                    </Button>
                  ))}
                  {acts.answer && answering?.post !== q.id && (
                    <Button size="sm" variant="ghost" onClick={() => setAnswering({ post: q.id, text: "" })}>
                      Answer…
                    </Button>
                  )}
                </div>
              )}
              {acts?.answer && answering?.post === q.id && <AnswerForm host={host} channel={id} answering={answering} setAnswering={setAnswering} />}
            </div>
          );
        })}
      </section>
      {list.rows.length > 0 && (
        <section aria-label="Tasks">
          {heading(`Tasks · ${list.summary}`)}
          {list.rows.map((t) => (
            <button key={t.id} className="flex w-full flex-col items-start gap-0.5 rounded-md px-2 py-1.5 text-left hover:bg-tab-hover" onClick={() => setTask(t.id)}>
              <span className="ui-text-13 text-fg">
                <span className="text-muted">{t.key}</span> {t.title}
              </span>
              <span className="ui-text-12 text-faint">
                {t.owner && `${t.owner} · `}
                <span className={t.needsYou ? "text-blocked" : ""}>{t.work}</span>
                {t.board && ` · ${t.board}`}
              </span>
            </button>
          ))}
        </section>
      )}
      <section aria-label="Spend">
        {heading("Spend")}
        <p className="ui-text-13 text-muted">{g.spend}</p>
      </section>
        </>
      )}
    </aside>
  );
}

const NO_SESSIONS: Session[] = [];

/** The Sessions tab: the channel's sessions by project; opening one leaves the channel. */
function SessionsTab({ host, groups, summary, diff }: { diff: (session: string) => string; host: string; groups: { project: string; rows: ChannelSessionRow[] }[]; summary: string }) {
  return (
    <div className="flex flex-col gap-4">
      <p className="ui-text-12 text-muted">{summary}</p>
      {groups.map((g) => (
        <section key={g.project} aria-label={g.project}>
          <div className="pb-1 ui-text-12 font-semibold text-muted">{g.project}</div>
          {g.rows.map((r) => (
            <button key={r.id} className="flex w-full flex-col items-start gap-0.5 rounded-md px-2 py-1.5 text-left hover:bg-tab-hover" onClick={() => selectSession(host, r.id)}>
              <span className="flex w-full items-center gap-2 ui-text-13 text-fg">
                <span className="min-w-0 flex-1 truncate">{r.name}</span>
                {r.needsYou ? <span className="shrink-0 ui-text-11.5 text-blocked">needs you</span> : <span className="shrink-0 font-mono ui-text-11.5 text-muted">{diff(r.id)}</span>}
              </span>
              <span className="ui-text-12 text-faint">{[r.who, r.agent, r.task].filter(Boolean).join(" · ")}</span>
            </button>
          ))}
        </section>
      ))}
    </div>
  );
}

/** A session's row in the panel; opening it leaves the channel. */
function PanelSession({ host, id, name, line, end }: { host: string; id: string; name: string; line: string; end?: ReactNode }) {
  return (
    <button className="flex w-full flex-col items-start gap-0.5 rounded-md px-2 py-1.5 text-left hover:bg-tab-hover" onClick={() => selectSession(host, id)}>
      <span className="flex w-full items-center gap-2 ui-text-13 text-fg">
        <span className="min-w-0 flex-1 truncate">{name}</span>
        {end}
      </span>
      <span className="ui-text-12 text-faint">{line}</span>
    </button>
  );
}
