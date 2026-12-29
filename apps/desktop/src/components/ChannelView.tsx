// A channel in the main area (X146): its header, its feed with typed posts
// and folded side talk, the composer, and its right panel.
import { Archive, ArrowLeftRight, ChevronDown, ChevronRight, CircleAlert, CornerDownLeft, Lock, MoreHorizontal, PanelRight, Paperclip, Pause, Pencil, Plus, UserPlus, X, ZapOff } from "lucide-react";
import { useLayoutEffect, useMemo, useRef, useState } from "react";
import { useShallow } from "zustand/react/shallow";
import { attachable, fileSize } from "../lib/channelAttach";
import { type FeedAt, feedScroll, feedScrolled } from "../lib/channelCompose";
import { askedOf, type FeedFilter, feedItems, foldLabel, handoffLine, justCreated, postActions, postOutcome } from "../lib/channelFeed";
import { insertMention, mentionAt, mentionRows } from "../lib/channelMention";
import { agentsLine, taskChip } from "../lib/channelPanel";
import { summaryBar } from "../lib/channelPinned";
import { answerPost, channelBoxes, channelsOf, decidePost, inviteTeammate, loadEarlier, membersOf, pinnedOf, postsOf, renameChannel, reopenChannel, resumeChannel, sendBox, stopChannel, useChannels } from "../lib/channelStore";
import { boardColumn } from "../lib/channelTasks";
import { followUps, taskOwner, WAKE_HINT, wakeTargets } from "../lib/channelWakes";
import { chatsAtWork, deliveryChoice, deliveryOf, workLink } from "../lib/channelWork";
import { channelBars, inviteMenu, named, replyPicks, runningLine } from "../lib/channels";
import { cx } from "../lib/cx";
import type { Post, PostDelivery, Session } from "../lib/protocol";
import { selectSession, sessionState, useStore } from "../lib/store";
import { placedTasks, useTasks } from "../lib/tasksStore";
import { dollars, teamRows } from "../lib/team";
import { openWiki, teamOf, updateTeammate, useTeam } from "../lib/teamStore";
import { Markdown } from "./AgentView";
import { ChannelPanel, openOnBoard, type PanelTab } from "./ChannelPanel";
import { type Answering, AnswerForm, ChannelAsk, KIND, Mark, mateItems, posterOf, PostFiles, PostFrame, PostType, time } from "./ChannelPost";
import { ChannelSession, LiveReply, PostedWork, type SessionShown } from "./ChannelSession";
import { MentionMenu } from "./MentionMenu";
import { Menu, type MenuItem } from "./Menu";
import { TaskGlyph } from "./SessionRowView";
import { Segmented } from "./settings/controls";
import { InlineInput } from "./Sidebar";
import { Splitter } from "./Splitter";
import { Button, IconButton, Kbd, Pane, StateGlyph } from "./ui";

const NO_SESSIONS: Session[] = [];
const FILTERS: { id: FeedFilter; label: string }[] = [
  { id: "all", label: "All" },
  { id: "decisions", label: "Decisions" },
  { id: "asks", label: "Asks" },
  { id: "blockers", label: "Blockers" },
];
const CAPTION = "ui-text-11.5 font-semibold uppercase tracking-[0.12em] text-muted";

const day = (at: number) => {
  const d = new Date(at);
  const today = new Date();
  return d.toDateString() === today.toDateString() ? "Today" : d.toLocaleDateString([], { weekday: "long", day: "numeric", month: "long" });
};

export function ChannelView({ host, id }: { host: string; id: string }) {
  const c = useChannels((s) => channelsOf(s, host).find((r) => r.id === id));
  const posts = useChannels((s) => postsOf(s, host, id));
  const invited = useChannels((s) => membersOf(s, host, id));
  const team = useTeam((s) => teamOf(s, host));
  const projects = useStore((s) => s.projects[host]) ?? [];
  const terminals = useStore((s) => s.terminals[host]);
  const [filter, setFilter] = useState<FeedFilter>("all");
  const key = `${host}:${id}`;
  const { text, files: held, sending } = channelBoxes.use((s) => channelBoxes.of(key, s));
  const setText = (t: string) => channelBoxes.setText(key, t);
  const [renaming, setRenaming] = useState(false);
  const [mateQuery, setMateQuery] = useState("");
  const [open, setOpen] = useState<Record<string, boolean>>({});
  const [panelPick, setPanel] = useState<boolean | null>(null);
  const [tab, setTab] = useState<PanelTab>("channel");
  const [task, setTask] = useState<string | null>(null);
  const [session, setSession] = useState<SessionShown | null>(null);
  const [delivery, setDelivery] = useState<PostDelivery>("queue");
  const [refused, setRefused] = useState<{ file: File; why: string }[]>([]);
  const picker = useRef<HTMLInputElement>(null);
  const box = useRef<HTMLTextAreaElement>(null);
  const [caret, setCaret] = useState(0);
  const [picked, setPicked] = useState(0);
  const [menuShut, setMenuShut] = useState(false);
  const rightWidth = useStore((s) => s.rightWidth);
  // At work, or stopped at a question to the user.
  const live = useStore(useShallow((s) => (s.sessions[host] ?? NO_SESSIONS).filter((x) => x.channel === id && !x.archived && ["working", "blocked"].includes(sessionState(s, host, x.id) ?? ""))));
  const liveStates = useStore(useShallow((s) => Object.fromEntries(live.map((x) => [x.id, sessionState(s, host, x.id)]))));
  const working = live.filter((x) => liveStates[x.id] === "working");
  const [answering, setAnswering] = useState<Answering>(null);
  const pinned = useChannels((s) => pinnedOf(s, host, id));
  const nameOf = (tid: string) => team.find((t) => t.id === tid)?.name ?? "A former teammate";
  const items = useMemo(() => feedItems(posts, filter, day), [posts, filter]);
  const running = filter === "all" ? runningLine(live, nameOf) : null;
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
  const memberNames = useMemo(() => team.filter((t) => c?.teammates.includes(t.id)).map((t) => t.name), [team, c?.teammates]);
  const tasks = useTasks((t) => (c ? t.data[`${host}/${c.workspace}`] : undefined));
  if (!c) return null;
  const archived = c.state === "archived";
  // An archived channel opens as its feed alone.
  const panel = panelPick ?? !archived;
  const known = tasks ? [...placedTasks(tasks), ...(tasks.linked ?? [])] : [];
  const chip = c.task ? taskChip(c.task, known) : null;
  const chipTask = known.find((t) => t.key === c.task);
  const summaryPage = c.summary_pages?.[0];
  const states = Object.fromEntries(Object.values(terminals ?? {}).map((t) => [t.id, t.agent_state]));
  const members = teamRows(team, c.workspace, states).filter((r) => c.teammates.includes(r.id));
  const pairs: [string, string][] = members.map((m) => [m.id, m.name]);
  const wakes = wakeTargets(text, [], pairs, (key) => taskOwner(key, pinned?.tasks ?? [], c.tasks ?? []), (tid) => {
    const end = members.find((m) => m.id === tid)?.end;
    return end === "paused" ? "paused" : end === "limit" ? "limit" : null;
  }, followUps(text, held.length > 0, c.follow_up, team.filter((t) => t.workspace === c.workspace && !c.teammates.includes(t.id)).map((t): [string, string] => [t.id, t.name])));
  const poster = (p: Post) => (p.author.kind === "teammate" ? posterOf(team, p.author.id) : { name: p.author.kind === "user" ? "You" : "moonlet" });
  const summary = pinned ? summaryBar(pinned) : null;
  const projectNames = c.projects.flatMap((p) => projects.find((x) => x.id === p)?.name ?? []);
  const show = (to: PanelTab) => {
    setTask(null);
    setSession(null);
    setTab(to);
    setPanel(true);
  };
  /** A teammate's session in the channel, at the work behind a post when one leads there. */
  const openSession = (teammate: string, work: SessionShown["work"] = null) => {
    setSession({ teammate, work });
    setPanel(true);
  };
  /** Under a teammate's post: the work behind it, when it can be shown. */
  const workOf = (p: Post) => {
    const by = p.author.kind === "teammate" ? p.author.id : null;
    const link = workLink(p, c);
    return by && p.work && link && <PostedWork host={host} c={c} teammate={by} posted={p} work={p.work} text={link} onOpen={(work) => openSession(by, work)} />;
  };
  const choice = deliveryChoice(wakes.woken, c, held.length > 0, nameOf);
  // Those the thread shows at work are not named again over the composer.
  const inThread = filter === "all" ? chatsAtWork(c) : [];
  const strip = agentsLine(members.filter((m) => !inThread.some((k) => k.teammate === m.id)), working, c.chats);
  const stripText = inThread.length > 0 && strip.text === "No one is working" ? "" : strip.text;
  const closing = () => useStore.setState({ dialog: { kind: "close-channel", host, id } });
  const actions: MenuItem[] = [
    { label: "Rename", icon: <Pencil size={14} />, onSelect: () => setRenaming(true) },
    archived ? { label: "Reopen", icon: <Archive size={14} />, onSelect: () => void reopenChannel(host, id) } : { label: "Close channel", icon: <Archive size={14} />, onSelect: closing },
  ];
  /** Nobody has said anything yet: only moonlet's own lines. */
  const fresh = !archived && filter === "all" && justCreated(c.last_seq, posts);
  const send = (how: PostDelivery = delivery) => {
    // Nothing goes, so how it would have gone is not kept for the next one.
    if (!canSend) return;
    setRefused([]);
    setDelivery("queue");
    // One not sent comes back, with how it was to go.
    void sendBox(host, c, deliveryOf(choice, how)).then((sent) => !sent && setDelivery(how));
  };
  /** Starts a message to `name`, after what is written already. */
  const writeTo = (id: string) => {
    const name = nameOf(id);
    if (!wakes.woken.includes(id)) setText(text.trim() ? `${text.trimEnd()} @${name} ` : `@${name} `);
    requestAnimationFrame(() => box.current?.focus());
  };
  // They wait now, whenever they were asked: after the posts.
  const asks = filter === "all" || filter === "blockers" ? (c.permissions ?? []) : [];
  const typed = menuShut ? null : mentionAt(text, caret);
  const mates = typed ? mentionRows(typed.query, members.map((m) => ({ id: m.id, name: m.name, role: team.find((t) => t.id === m.id)?.role ?? "", paused: m.end === "paused", atLimit: m.end === "limit" })), working, c.chats) : [];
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
  const canSend = !sending && (text.trim() !== "" || held.length > 0);
  const wakesText = [wakes.woken.length ? `Wakes ${wakes.woken.map(nameOf).join(", ")}` : "Wakes nobody", ...wakes.held].join(" · ");
  const inviteItems = mateItems(team, named(inviteMenu(team, c.workspace, c.projects, projects, invited), mateQuery), (t, on) => inviteTeammate(host, id, t, on));
  return (
    <div className="flex h-full min-w-0">
      <div className="flex min-w-0 flex-1 flex-col">
        <header data-tauri-drag-region="deep" aria-label="Channel" className="drag @container flex h-ui-44 shrink-0 items-center gap-2.5 px-2">
          {renaming ? (
            <span className="no-drag flex min-w-0 max-w-[320px] flex-1 items-center ui-text-14">
              <InlineInput
                initial={c.name}
                onDone={(name) => {
                  setRenaming(false);
                  if (name && name !== c.name) void renameChannel(host, id, name);
                }}
              />
            </span>
          ) : (
            <h1 aria-label={`#${c.slug}`} className="min-w-[60px] truncate ui-text-14 font-semibold text-fg">
              <span aria-hidden="true" className="mr-0.5 text-faint">#</span>
              {c.slug}
            </h1>
          )}
          <span className="min-w-0 shrink-[3] truncate ui-text-12.5 text-muted">{projectNames.join(" · ")}</span>
          {chip && (
            <button disabled={!chip.id} title={chip.id ? `Open ${c.task} on the board` : undefined} className="no-drag flex h-5 min-w-0 shrink-[2] items-center gap-1 rounded bg-raised px-1.5 ui-text-11 text-muted enabled:hover:text-fg" onClick={() => chip.id && openOnBoard(chip.id)}>
              {chipTask && <TaskGlyph column={boardColumn(chipTask)} size={12} />}
              <span className="truncate">{chip.text}</span>
            </button>
          )}
          {archived && (
            <span className="flex h-5 shrink-0 items-center gap-1 rounded bg-raised px-1.5 ui-text-11 text-muted">
              <Lock size={11} /> Read only
            </span>
          )}
          <span className="flex-1" />
          {members.length > 0 && (
            <span role="img" aria-label={`Members: ${members.map((m) => m.name).join(", ")}`} className="flex shrink-0 pl-1">
              {members.map((m) => (
                <span key={m.id} title={m.name} className="-ml-1 flex rounded-[7px] ring-2 ring-window">
                  <Mark who={m} size={18} />
                </span>
              ))}
            </span>
          )}
          {!archived && (
            <Menu
              width={288}
              align="right"
              items={inviteItems.length ? inviteItems : [{ kind: "label", label: "No teammate matches" }]}
              search={{ placeholder: "Find a teammate", query: mateQuery, onQuery: setMateQuery, idle: true }}
              footer={[{ label: "Hire a teammate…", icon: <Plus size={14} className="shrink-0 text-muted" />, onSelect: () => useStore.setState({ dialog: { kind: "hire", host, workspace: c.workspace } }) }]}
              note={`Checked teammates are in #${c.slug}. Uncheck to remove.`}
              trigger={(open) => (
                <Button size="sm" variant="ghost" aria-haspopup="menu" aria-label="Invite" title="Invite" onClick={open}>
                  <UserPlus size={13} />
                  <span className="@max-[520px]:hidden">Invite</span>
                </Button>
              )}
            />
          )}
          {!archived && !!pinned?.spent_today && (
            <span title="What its chats and sessions cost today" className="shrink-0 font-mono ui-text-12 tabular-nums text-fg @max-[600px]:hidden">
              {dollars(pinned.spent_today)} <span className="text-muted">today</span>
            </span>
          )}
          <IconButton title={panel ? "Hide channel panel" : "Show channel panel"} aria-pressed={panel} className="shrink-0" onClick={() => setPanel(!panel)}>
            <PanelRight size={14} />
          </IconButton>
          <Menu
            align="right"
            width={200}
            items={actions}
            trigger={(open) => (
              <IconButton title="Channel actions" aria-haspopup="menu" className="shrink-0" onClick={open}>
                <MoreHorizontal size={16} />
              </IconButton>
            )}
          />
        </header>
        <Pane className="flex flex-col">
          {archived && (
            <div role="status" aria-label="Archived" className="flex min-h-ui-34 shrink-0 items-center gap-2 border-b border-border px-4 py-1 ui-text-12.5 text-muted">
              <Archive size={13} className="shrink-0" />
              <strong className="shrink-0 font-medium text-fg">Archived {new Date(c.at ?? 0).toLocaleDateString([], { day: "numeric", month: "short" })}</strong>
              {!!c.summary_pages?.length && (
                <span className="min-w-0 truncate" title={c.summary_pages.join(", ")}>
                  · Summary in <code className="font-mono ui-text-12">{c.summary_pages.join(" and ")}</code>
                </span>
              )}
              <span className="flex-1" />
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
          {!panel && summary && !archived && (
            <button title="Show channel panel" className="flex h-ui-34 w-full shrink-0 items-center gap-2 border-b border-border px-4 text-left ui-text-12.5 text-muted hover:text-fg" onClick={() => show("channel")}>
              <span className="max-w-[40%] truncate text-fg">{summary.goal}</span>
              {[summary.decisions, summary.open, summary.tasks].map(
                (t, i) =>
                  t && (
                    <span key={i} className="shrink-0">
                      <span className="mr-2 text-faint">·</span>
                      <span className={cx(i === 1 && "text-blocked")}>{t}</span>
                    </span>
                  ),
              )}
              <PanelRight size={13} className="ml-auto shrink-0" />
            </button>
          )}
          <div className="flex shrink-0 items-center gap-3 px-7 pb-2 pt-4">
            <Segmented label="Show in feed" value={filter} options={FILTERS} onChange={setFilter} />
            <span className="truncate ui-text-12 text-faint">Side talk is folded</span>
          </div>
          <div ref={feed} aria-label="Feed" className="min-h-0 flex-1 overflow-y-auto [overflow-anchor:none]" onScroll={(e) => at.current && (at.current = feedScrolled(at.current, e.currentTarget))}>
            <div className="flex flex-col gap-4 px-7 pb-6 pt-2">
              {(posts[0]?.seq ?? 1) > 1 && (
                <Button size="sm" variant="ghost" className="self-center" onClick={() => void loadEarlier(host, id)}>
                  Show earlier posts
                </Button>
              )}
              {items.length === 0 && !asks.length && !fresh && <div className="py-10 text-center ui-text-13 text-faint">{filter === "all" ? "No posts yet." : `No ${filter} yet.`}</div>}
              {items.map((item, i) => {
                if (item.kind === "day")
                  return (
                    <div key={`d${i}`} className="flex items-center gap-3 ui-text-11.5 text-faint">
                      <span className="h-px flex-1 bg-border" />
                      {item.label}
                      <span className="h-px flex-1 bg-border" />
                    </div>
                  );
                if (item.kind === "fold") {
                  const key = item.posts[0].id;
                  return (
                    <div key={key}>
                      <button className="flex max-w-full items-center gap-2 pl-2 text-left ui-text-12.5 text-muted hover:text-fg" aria-expanded={!!open[key]} onClick={() => setOpen({ ...open, [key]: !open[key] })}>
                        {open[key] ? <ChevronDown size={13} className="shrink-0" /> : <ChevronRight size={13} className="shrink-0" />}
                        <span className="truncate">{foldLabel(item, nameOf)}</span>
                        <span className="flex shrink-0 gap-0.5">
                          {item.between.map((t) => (
                            <Mark key={t} who={posterOf(team, t)} size={14} />
                          ))}
                        </span>
                        <span className="shrink-0 ui-text-11.5 text-faint">{item.posts.length > 1 ? `${time(item.from)}–${time(item.to)}` : time(item.from)}</span>
                      </button>
                      {open[key] && (
                        <div className="ml-3.5 mt-2 flex flex-col gap-1.5 border-l border-border pl-3">
                          {item.posts.map((p) => (
                            <div key={p.id} title={time(p.at)} className="flex min-w-0 items-start gap-2 ui-text-12.5 text-muted">
                              <span className="mt-[3px] flex">
                                <Mark who={poster(p)} size={14} />
                              </span>
                              <span className="shrink-0 font-medium text-fg">{poster(p).name}</span>
                              <div className="min-w-0 flex-1">
                                <Markdown text={p.text} kind="task" mentions={memberNames} />
                                <PostFiles host={host} p={p} />
                                {workOf(p)}
                              </div>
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
                    <div key={p.id} title={time(p.at)} className="text-center ui-text-12 text-muted">
                      {p.text}
                    </div>
                  );
                const acts = postActions(p, archived);
                const outcome = postOutcome(p, nameOf, time);
                const who = poster(p);
                const label = `${KIND[p.kind]?.label ?? "Message"} from ${who.name}`;
                const handed = handoffLine(p, nameOf);
                const asked = askedOf(p, nameOf);
                const quiet = asked?.user === false;
                if (p.author.kind === "user")
                  return (
                    <article key={p.id} aria-label={label} title={time(p.at)} className="flex flex-col items-end gap-1">
                      <span className="flex max-w-[85%] items-center gap-2 empty:hidden">
                        <PostType kind={p.kind} quiet={quiet} />
                        {asked?.to && <span className="min-w-0 truncate ui-text-11.5 text-muted">{asked.to}</span>}
                      </span>
                      {p.aside && <span className="ui-text-11.5 text-faint">Asked aside</span>}
                      {p.text && (
                        <div className="min-w-0 max-w-[85%] break-words rounded-2xl rounded-br-md bg-raised px-3.5 py-2">
                          <Markdown text={p.text} kind="user" mentions={memberNames} />
                        </div>
                      )}
                      <PostFiles host={host} p={p} />
                      {outcome && <div className="ui-text-12 text-muted">{outcome}</div>}
                    </article>
                  );
                return (
                  <PostFrame key={p.id} who={who} kind={p.kind} quiet={quiet} to={asked?.to} at={p.at} label={label} end={p.aside && <span>Aside · its work went on</span>}>
                    <div className="ui-text-14 text-fg">
                      <Markdown text={p.text} mentions={memberNames} />
                    </div>
                    {handed && (
                      <span className="flex items-center gap-1.5 ui-text-12 text-muted">
                        <ArrowLeftRight size={12} />
                        {handed.tasks && <code className="font-mono">{handed.tasks}</code>}
                        {handed.to}
                      </span>
                    )}
                    <PostFiles host={host} p={p} />
                    {(acts.options.length > 0 || acts.decide || acts.answer) && answering?.post !== p.id && (
                      <div className="flex flex-wrap gap-2">
                        {acts.options.map((o, n) => (
                          <Button key={o} size="sm" variant={n === 0 ? "primary" : "subtle"} onClick={() => void answerPost(host, id, p.id, { option: o })}>
                            {o}
                          </Button>
                        ))}
                        {acts.answer && (
                          <Button size="sm" variant={acts.options.length ? "ghost" : "primary"} onClick={() => setAnswering({ post: p.id, text: "" })}>
                            Answer…
                          </Button>
                        )}
                        {acts.decide && (
                          <>
                            <Button size="sm" variant="primary" onClick={() => void decidePost(host, id, p.id, true)}>
                              Approve
                            </Button>
                            <Button size="sm" variant="ghost" onClick={() => void decidePost(host, id, p.id, false)}>
                              Reject
                            </Button>
                          </>
                        )}
                      </div>
                    )}
                    {acts.answer && answering?.post === p.id && <AnswerForm host={host} channel={id} answering={answering} setAnswering={setAnswering} />}
                    {outcome && <div className="ui-text-12 text-muted">{outcome}</div>}
                    {workOf(p)}
                  </PostFrame>
                );
              })}
              {fresh && (
                <section aria-label="New channel" className="flex max-w-[528px] flex-col gap-3 rounded-xl border border-border bg-panel p-4">
                  <span className={CAPTION}>Goal</span>
                  <p className={cx("whitespace-pre-wrap break-words ui-text-13.5", c.goal.trim() ? "text-fg" : "text-faint")}>{c.goal.trim() || "No goal yet."}</p>
                  <span className={CAPTION}>Teammates</span>
                  <div className="flex flex-wrap gap-3 ui-text-12.5 text-fg">
                    {members.length === 0 && <span className="text-faint">Nobody invited yet.</span>}
                    {members.map((m) => (
                      <span key={m.id} className="flex items-center gap-1.5">
                        <Mark who={m} size={18} />
                        {m.name} <span className="text-faint">{m.role}</span>
                      </span>
                    ))}
                  </div>
                  <div className="flex items-center gap-1.5 ui-text-12.5 text-muted">
                    <ZapOff size={12} className="shrink-0" />
                    No one is woken yet. @mention a teammate to start.
                  </div>
                </section>
              )}
              {running && (
                <section aria-label="Sessions running" className="overflow-hidden rounded-xl border border-border bg-panel">
                  <div className="flex h-9 items-center border-b border-border px-3.5 ui-text-13">
                    <span className="min-w-0 truncate font-medium text-fg">{running.text}</span>
                    <button className="ml-auto shrink-0 ui-text-12.5 text-accent hover:text-accent-2" onClick={() => show("sessions")}>
                      Show in panel
                    </button>
                  </div>
                  {running.rows.map((r) => {
                    const mate = live.find((x) => x.id === r.id)?.teammate;
                    const needs = liveStates[r.id] === "blocked";
                    return (
                      <button key={r.id} className="flex h-8 w-full items-center gap-2.5 px-3.5 text-left hover:bg-panel-2" onClick={() => selectSession(host, r.id)}>
                        <StateGlyph state={liveStates[r.id] ?? "idle"} size={12} />
                        <span className="min-w-0 flex-1 truncate ui-text-13 text-fg">{r.name}</span>
                        <span className="flex shrink-0 items-center gap-1 ui-text-12 text-muted">
                          {mate && <Mark who={posterOf(team, mate)} size={14} />}
                          {r.who}
                        </span>
                        <span className={cx("shrink-0 ui-text-12.5", needs ? "text-blocked" : "text-muted")}>{needs ? "needs you" : "running"}</span>
                      </button>
                    );
                  })}
                </section>
              )}
              {asks.map((p) => (
                <ChannelAsk key={`${p.terminal}:${p.ask.id}`} host={host} p={p} team={team} onOpen={openSession} />
              ))}
              {inThread.map((k) => <LiveReply key={k.teammate} host={host} c={c} teammate={k.teammate} chat={k.chat} who={posterOf(team, k.teammate)} onOpen={() => openSession(k.teammate)} />)}
              {channelBars(c, team).map((b) =>
                b.kind === "stopped" ? (
                  <div key={b.kind} role="status" aria-label="Paused" className="text-center ui-text-12 text-muted">
                    {b.text}
                  </div>
                ) : (
                  <div key={b.kind === "limit" ? b.teammate : b.kind} role="status" aria-label={b.kind === "limit" ? "Daily limit" : "Paused"} className="flex flex-col gap-2 rounded-[10px] border border-[#4a3b17] bg-[#2a2210] px-3 py-2.5">
                    <span className="flex items-start gap-2 ui-text-12.5 font-medium text-blocked">
                      <Pause size={13} className="mt-[3px] shrink-0" />
                      {b.text}
                    </span>
                    {b.kind === "runaway" && <span className="ui-text-12.5 text-fg">Nothing is lost; they wait for you.</span>}
                    <div className="flex gap-1.5">
                      {b.kind !== "limit" ? (
                        <>
                          <Button size="sm" onClick={() => void resumeChannel(host, id)}>
                            Let them continue
                          </Button>
                          <Button size="sm" variant="primary" onClick={() => void stopChannel(host, id)}>
                            Stop
                          </Button>
                          {replyPicks(c) && (
                            <Button size="sm" variant="ghost" onClick={() => show("agents")}>
                              Change limit
                            </Button>
                          )}
                        </>
                      ) : (
                        <Button size="sm" variant="primary" onClick={() => updateTeammate(host, { id: b.teammate, raise_today: b.raiseTo })}>
                          {b.raise}
                        </Button>
                      )}
                    </div>
                  </div>
                ),
              )}
            </div>
          </div>
          {archived ? (
            <div className="flex shrink-0 items-center justify-center gap-2 pb-6 pt-3 ui-text-12.5 text-muted">
              <Lock size={13} /> This channel is archived and read-only.
            </div>
          ) : (
            <div className="shrink-0 px-4 pb-3">
              <div className="relative rounded-[8px] border border-border-strong bg-panel focus-within:border-[#3a3a3a]">
                {mates.length > 0 && (
                  <MentionMenu id="channel-mentions" label="Channel members" team={team} rows={mates} hint="mention · @Name wakes only that teammate. Write a task key like SAN-15 to reach whoever works on it." sel={picked} onSel={setPicked} onPick={(m) => mention(m.name)} className="bottom-full mb-1" />
                )}
                {members.length > 0 && (
                  <div aria-label="Agents" className="agents-strip">
                    <div className="flex h-full items-center gap-2.5 pl-3.5 pr-2 ui-text-12.5">
                      {strip.working > 0 && (
                        <span aria-hidden="true" className="-mr-1 flex shrink-0 items-center">
                          {Array.from({ length: strip.working }, (_, i) => (
                            <span key={i} className="agents-dot pulse bg-working" />
                          ))}
                        </span>
                      )}
                      <span className="min-w-0 truncate text-muted">{stripText}</span>
                      <button className="ml-auto flex h-6 shrink-0 items-center gap-0.5 rounded-md pl-2 pr-1.5 text-muted hover:bg-hover hover:text-fg" onClick={() => show("agents")}>
                        Agents
                        <ChevronRight size={13} />
                      </button>
                    </div>
                  </div>
                )}
                <div className="px-4 pb-3 pt-3">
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
                  placeholder={`Message #${c.slug}.${members.length ? ` Type @ and a name to wake a teammate, like @${members[0].name}` : ""}`}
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
                      // As in a chat (X49).
                      send(e.altKey ? "aside" : delivery);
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
                  <button
                    title="Send"
                    aria-label="Send"
                    disabled={!canSend}
                    className={cx("flex size-[24px] shrink-0 items-center justify-center rounded-[6px] border transition-colors enabled:hover:border-[#3a3a3a] enabled:hover:bg-hover", canSend ? "border-[#3a3a3a] bg-raised text-fg" : "border-border-strong text-faint")}
                    onClick={() => send()}
                  >
                    <CornerDownLeft size={13} strokeWidth={2} />
                  </button>
                </div>
                </div>
              </div>
              {choice && (
                <div role="group" aria-label="How it reaches them" className="flex flex-wrap items-center gap-x-3 gap-y-1 pt-2 ui-text-12 text-muted">
                  <span className="text-fg">{choice.line}</span>
                  <Segmented label="How it reaches them" value={deliveryOf(choice, delivery)} options={choice.options} onChange={setDelivery} />
                  <span className="min-w-0 truncate">{choice.options.find((o) => o.id === deliveryOf(choice, delivery))?.hint}</span>
                </div>
              )}
              <div className="flex min-h-6 items-center gap-3 pt-2 ui-text-12 text-muted">
                <span className="flex min-w-0 items-center gap-1.5">
                  <ZapOff size={12} className="shrink-0" />
                  <span className="truncate">{WAKE_HINT}</span>
                </span>
                {(wakes.woken.length > 0 || wakes.held.length > 0) && (
                  <span role="status" aria-label={wakesText} title={wakesText} className="flex shrink-0 items-center gap-1 text-fg">
                    <span className="text-muted">{wakes.woken.length ? "Wakes" : "Wakes nobody"}</span>
                    {wakes.woken.map((t) => (
                      <span key={t} className="flex items-center gap-1">
                        <Mark who={posterOf(team, t)} size={14} />
                        {nameOf(t)}
                      </span>
                    ))}
                    {wakes.held.map((h) => (
                      <span key={h} className="text-muted">
                        · {h}
                      </span>
                    ))}
                  </span>
                )}
                <span className="ml-auto flex shrink-0 items-center gap-1.5">
                  <Kbd>@</Kbd> mention
                </span>
              </div>
            </div>
          )}
        </Pane>
      </div>
      {panel && pinned && (
        <>
          <Splitter dir="row" gap onDrag={(d) => useStore.setState((st) => ({ rightWidth: Math.max(320, Math.min(window.innerWidth * 0.6, st.rightWidth - d)) }))} />
          <div style={{ width: rightWidth }} className="shrink-0">
            {session ? (
              <ChannelSession host={host} c={c} shown={session} who={posterOf(team, session.teammate)} archived={archived} onBack={() => setSession(null)} onMention={!archived && c.teammates.includes(session.teammate) ? () => writeTo(session.teammate) : undefined} />
            ) : (
              <ChannelPanel host={host} id={id} pinned={pinned} nameOf={nameOf} archived={archived} chip={chip} tab={tab} setTab={setTab} task={task} setTask={setTask} openSession={openSession} />
            )}
          </div>
        </>
      )}
    </div>
  );
}
