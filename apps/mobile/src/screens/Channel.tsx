// A channel (X147): its feed, what waits for the user's answer, and the
// composer. What posts and bars say comes from the desktop's `lib`.
import { useEffect, useLayoutEffect, useMemo, useRef, useState } from "react";
import { ArrowUp, ChevronDown, ChevronLeft, ChevronRight, Moon, MoreHorizontal, SquareTerminal, Users } from "lucide-react";
import { type FeedFilter, feedItems, foldLabel, postOutcome } from "@desktop/lib/channelFeed";
import { insertMention, mentionAt, mentionRows } from "@desktop/lib/channelMention";
import { archivedLine, channelBars, runningLine } from "@desktop/lib/channels";
import { taskChip } from "@desktop/lib/channelPanel";
import { type FeedAt, feedScroll } from "@desktop/lib/channelCompose";
import { followUps, taskOwner, wakeLine } from "@desktop/lib/channelWakes";
import type { Post, Project } from "@desktop/lib/protocol";
import { teamRows } from "@desktop/lib/team";
import { openFromChannel, showScreen, useApp } from "../lib/app";
import { errorText } from "../lib/busy";
import { channelBoxes, channelOf, loadEarlier, loadPinned, markRead, openPosts, postsOf, reopenChannel, resumeChannel, sendBox, stopChannel, useChannelData } from "../lib/channelData";
import { picked, postHead, summaryRow, chatAsks, toolAsks } from "../lib/channelView";
import { sessionState } from "../lib/inbox";
import { teamOf, updateTeammate, useTeamData } from "../lib/teamData";
import { rowEnd } from "../lib/teamView";
import { AttachFiles, PickedFiles, PostFiles } from "../components/ChannelFiles";
import { ChannelSessionsSheet, CloseChannelSheet, RenameChannelSheet, TeammatesSheet } from "../components/ChannelSheets";
import { Markdown } from "../components/Markdown";
import { AskActions, POST_ICON, PostActions } from "../components/PostActions";
import { Sheet } from "../components/Sheet";
import { Btn, cx } from "../components/ui";
import { PinnedSheet, useBoardTasks } from "./ChannelTask";
import { TeamMark } from "./Teammate";

const FILTERS: { id: FeedFilter; label: string }[] = [
  { id: "all", label: "All" },
  { id: "decisions", label: "Decisions" },
  { id: "asks", label: "Asks" },
  { id: "blockers", label: "Blockers" },
];
const ACTION = "flex min-h-12 items-center border-b border-border text-left ui-text-16 last:border-b-0";
const NO_PROJECTS: Project[] = [];

const time = (at: number) => new Date(at).toLocaleTimeString([], { hour: "numeric", minute: "2-digit" });
const day = (at: number) => {
  const d = new Date(at).toDateString();
  return d === new Date().toDateString() ? "Today" : new Date(at).toLocaleDateString([], { weekday: "long", day: "numeric", month: "long" });
};

/** One post, with what it asks of the user. */
function PostView({ host, p, archived, nameOf, run }: { host: string; p: Post; archived: boolean; nameOf: (id: string) => string; run: (what: Promise<unknown>) => void }) {
  const head = postHead(p, nameOf);
  if (p.kind === "system")
    return (
      <div className="flex items-start gap-2 ui-text-13 text-muted large-text:flex-wrap">
        <Moon size={14} className="mt-0.5 flex-none text-faint" />
        <span className="min-w-0 flex-1">{p.text}</span>
        <span className="flex-none text-faint">{time(p.at)}</span>
      </div>
    );
  const outcome = postOutcome(p, nameOf, time);
  return (
    <article aria-label={head.label} className={cx("flex flex-col gap-1.5", head.type && "rounded-[12px] border border-border bg-panel px-3.5 py-3")}>
      <div className="flex items-center gap-1.5 ui-text-13 text-muted large-text:flex-wrap">
        {head.type && (
          <span className="flex flex-none items-center gap-1">
            {POST_ICON[p.kind]}
            {head.type}
          </span>
        )}
        <span className="truncate font-semibold text-fg">{head.who}</span>
        <span className="min-w-0 flex-1 truncate large-text:basis-full">{head.to}</span>
        <span className="flex-none text-faint">{time(p.at)}</span>
      </div>
      {p.text && <Markdown text={p.text} />}
      <PostFiles host={host} p={p} />
      {outcome && <span className="ui-text-13 text-muted">{outcome}</span>}
      <PostActions host={host} p={p} archived={archived} run={run} />
    </article>
  );
}

export function ChannelScreen({ host, id }: { host: string; id: string }) {
  const c = useChannelData((s) => channelOf(s, host, id));
  const posts = useChannelData((s) => postsOf(s, host, id));
  const pinned = useChannelData((s) => s.pinned[`${host}/${id}`]);
  const { tasks } = useBoardTasks(host, c);
  const [sheet, setSheet] = useState<"pinned" | "menu" | "sessions" | "teammates" | "rename" | "close" | null>(null);
  const connected = useApp((s) => s.hosts[host]?.status === "connected");
  const team = useTeamData((s) => teamOf(s, host));
  const projects = useApp((s) => s.data[host]?.projects) ?? NO_PROJECTS;
  const data = useApp((s) => s.data[host]);
  const terminals = data?.terminals;
  const [filter, setFilter] = useState<FeedFilter>("all");
  const [open, setOpen] = useState<Record<string, boolean>>({});
  const key = `${host}/${id}`;
  const { text, files, sending, error: unsent } = channelBoxes.use((s) => channelBoxes.of(key, s));
  const setText = (t: string) => channelBoxes.setText(key, t);
  const [caret, setCaret] = useState(0);
  const box = useRef<HTMLTextAreaElement>(null);
  const [failed, setError] = useState<string | null>(null);
  const error = failed ?? unsent;
  const feed = useRef<HTMLDivElement>(null);
  const at = useRef<FeedAt | null>(null);
  const items = useMemo(() => feedItems(posts, filter, day), [posts, filter]);
  const last = posts.at(-1)?.seq;
  const run = (what: Promise<unknown>) => void what.then(() => setError(null), (e) => setError(errorText(e)));

  useEffect(() => {
    if (connected) run(Promise.all([openPosts(host, id), loadPinned(host, id)]));
  }, [host, id, connected]);
  useEffect(() => {
    // Again once back online: one sent while offline was lost.
    if (connected && last !== undefined) void markRead(host, id, last);
  }, [host, id, last, connected]);
  // After every render: anything that shows may have made the feed taller.
  useLayoutEffect(() => {
    const el = feed.current;
    if (!el) return;
    const now: FeedAt = { top: el.scrollTop, height: el.scrollHeight, client: el.clientHeight, view: `${id} ${filter}`, first: posts[0]?.seq ?? 0, last: last ?? 0, mine: posts.at(-1)?.author.kind === "user" };
    const to = feedScroll(at.current, now);
    if (to !== null) el.scrollTop = to;
    at.current = { ...now, top: el.scrollTop };
  });

  const back = (
    <button type="button" aria-label="Back to sessions" onClick={() => showScreen(null)} className="flex h-11 w-10 flex-none items-center justify-center text-muted">
      <ChevronLeft size={24} />
    </button>
  );
  if (!c)
    return (
      <div className="flex h-full flex-col">
        <header className="flex items-center px-2 pb-2" style={{ paddingTop: "calc(var(--safe-top) + 6px)" }}>
          {back}
        </header>
        <p className="p-6 ui-text-14 text-muted">This channel is gone, or its host is offline.</p>
      </div>
    );
  const archived = c.state === "archived";
  const summaryPage = c.summary_pages?.[0];
  const nameOf = (tid: string) => team.find((t) => t.id === tid)?.name ?? "A former teammate";
  const states = Object.fromEntries(Object.values(terminals ?? {}).map((t) => [t.id, t.agent_state]));
  const members = teamRows(team, c.workspace, states).filter((r) => c.teammates.includes(r.id));
  const wakes = wakeLine(text, [], members.map((m): [string, string] => [m.id, m.name]), (key) => taskOwner(key, pinned?.tasks ?? [], c.tasks ?? []), (tid) => {
    const end = members.find((m) => m.id === tid)?.end;
    return end === "paused" ? "paused" : end === "limit" ? "limit" : null;
  }, followUps(text, files.some((f) => f.ok), c.follow_up, team.filter((t) => t.workspace === c.workspace && !c.teammates.includes(t.id)).map((t): [string, string] => [t.id, t.name])));
  const working = (data?.sessions ?? []).filter((s) => s.channel === id && !s.archived && sessionState(data!, s) === "working");
  const running = filter === "all" && !archived ? runningLine(working, nameOf) : null;
  const asks = !archived && (filter === "all" || filter === "blockers") ? toolAsks(c) : [];
  const inChat = !archived && (filter === "all" || filter === "blockers") ? chatAsks(c, nameOf) : [];
  const live = (data?.sessions ?? []).filter((s) => s.channel === id && !s.archived).length;
  const typed = mentionAt(text, caret);
  const mates = typed ? mentionRows(typed.query, members.map((m) => ({ id: m.id, name: m.name, role: team.find((t) => t.id === m.id)?.role ?? "", paused: m.end === "paused", atLimit: m.end === "limit" })), working) : [];
  const mention = (name: string) => {
    if (!typed) return;
    const put = insertMention(text, caret, typed.at, name);
    setText(put.text);
    setCaret(put.caret);
    requestAnimationFrame(() => {
      box.current?.focus();
      box.current?.setSelectionRange(put.caret, put.caret);
    });
  };
  const send = () => {
    setError(null);
    void sendBox(host, c);
  };
  return (
    <div className="flex h-full flex-col large-text:overflow-y-auto large-text:[&>*]:shrink-0">
      <header className="flex flex-none items-center gap-1 px-2 pb-1" style={{ paddingTop: "calc(var(--safe-top) + 6px)" }}>
        {back}
        <div className="flex min-w-0 flex-1 flex-col">
          <h1 className="m-0 truncate chrome-text-16 font-semibold">#{c.slug}</h1>
          <span className="truncate chrome-text-12 text-faint">{[c.projects.flatMap((p) => projects.find((x) => x.id === p)?.name ?? []).join(", "), c.task && taskChip(c.task, tasks).text].filter(Boolean).join(" · ")}</span>
        </div>
        <button type="button" disabled={archived} aria-label={`Teammates: ${members.map((m) => m.name).join(", ") || "none"}`} onClick={() => setSheet("teammates")} className={cx("flex h-11 flex-none items-center -space-x-1.5", archived && "pr-2")}>
          {members.length === 0 && !archived && <Users size={19} className="text-muted" />}
          {members.slice(0, 4).map((m) => (
            <TeamMark key={m.id} name={m.name} color={m.color} size={24} />
          ))}
        </button>
        {!archived && (
          <button type="button" aria-label="Channel actions" aria-haspopup="dialog" onClick={() => setSheet("menu")} className="flex h-11 w-11 flex-none items-center justify-center text-muted">
            <MoreHorizontal size={20} />
          </button>
        )}
      </header>
      {sheet === "menu" && (
        <Sheet label="Channel actions" onClose={() => setSheet(null)}>
          <div className="flex flex-col px-4 pb-1">
            <button type="button" onClick={() => setSheet("sessions")} className={ACTION}>
              Sessions <span className="ml-auto ui-text-13 text-faint">{live || ""}</span>
            </button>
            <button type="button" onClick={() => setSheet("teammates")} className={ACTION}>
              Teammates <span className="ml-auto ui-text-13 text-faint">{members.length || ""}</span>
            </button>
            <button type="button" onClick={() => setSheet("rename")} className={ACTION}>
              Rename
            </button>
            <button type="button" onClick={() => setSheet("close")} className={ACTION}>
              Close channel…
            </button>
          </div>
        </Sheet>
      )}
      {sheet === "sessions" && <ChannelSessionsSheet host={host} c={c} onClose={() => setSheet(null)} />}
      {sheet === "teammates" && <TeammatesSheet host={host} c={c} onClose={() => setSheet(null)} />}
      {sheet === "rename" && <RenameChannelSheet host={host} c={c} onClose={() => setSheet(null)} />}
      {sheet === "close" && <CloseChannelSheet host={host} c={c} onClose={() => setSheet(null)} />}
      {pinned && (
        <button type="button" aria-haspopup="dialog" onClick={() => setSheet("pinned")} className="flex min-h-11 flex-none items-center gap-2 px-4 text-left ui-text-13 text-muted">
          <span className="one-line min-w-0 flex-1 truncate">{summaryRow(pinned, archived)}</span>
          <ChevronRight size={16} className="flex-none text-faint" />
        </button>
      )}
      {sheet === "pinned" && pinned && <PinnedSheet host={host} c={c} pinned={pinned} nameOf={nameOf} failed={error} onClose={() => setSheet(null)} post={(p) => <PostView host={host} p={p} archived={archived} nameOf={nameOf} run={run} />} />}
      <div role="toolbar" aria-label="Filter the feed" className="flex flex-none gap-2 overflow-x-auto border-b border-border px-4">
        {FILTERS.map((f) => (
          <button key={f.id} type="button" aria-pressed={filter === f.id} onClick={() => setFilter(f.id)} className="flex h-11 scaled-text:h-auto scaled-text:min-h-11 flex-none items-center">
            <span className={cx("flex h-8 scaled-text:h-auto scaled-text:min-h-8 scaled-text:py-0.5 items-center rounded-full border px-3 ui-text-13", filter === f.id ? "border-fg bg-fg text-bg" : "border-border-strong bg-panel text-fg")}>{f.label}</span>
          </button>
        ))}
      </div>
      <div ref={feed} aria-label="Feed" className="scroll min-h-0 flex-1 overflow-y-auto [overflow-anchor:none] large-text:min-h-[40%]" onScroll={(e) => at.current && (at.current.top = e.currentTarget.scrollTop)}>
        {posts.length === 0 && (
          <div className="flex flex-col gap-2 px-6 pt-16 text-center ui-text-14 text-muted">
            <span className="ui-text-16 font-semibold text-fg">No messages yet</span>
            {c.goal && <span>{c.goal}</span>}
            {!archived && <span>Write the first message, or @mention a teammate to start them.</span>}
          </div>
        )}
        <div className="flex flex-col gap-4 px-4 py-4">
          {(posts[0]?.seq ?? 1) > 1 && (
            <Btn tone="ghost" onClick={() => run(loadEarlier(host, id))}>
              Show earlier posts
            </Btn>
          )}
          {items.map((it) => {
            if (it.kind === "day")
              return (
                <div key={`day-${it.label}`} className="text-center ui-text-12.5 text-faint">
                  {it.label}
                </div>
              );
            if (it.kind === "post") return <PostView key={it.post.id} host={host} p={it.post} archived={archived} nameOf={nameOf} run={run} />;
            const key = it.posts[0].id;
            return (
              <div key={key} className="flex flex-col gap-3">
                <button type="button" aria-expanded={!!open[key]} onClick={() => setOpen({ ...open, [key]: !open[key] })} className="flex min-h-11 items-center gap-2 text-left ui-text-13 text-muted">
                  {open[key] ? <ChevronDown size={16} /> : <ChevronRight size={16} />}
                  <span className="min-w-0 flex-1">{foldLabel(it, nameOf)}</span>
                  <span className="flex-none text-faint">
                    {time(it.from)}–{time(it.to)}
                  </span>
                </button>
                {open[key] && (
                  <div className="flex flex-col gap-3 border-l border-border-strong pl-3">
                    {it.posts.map((p) => (
                      <PostView key={p.id} host={host} p={p} archived nameOf={nameOf} run={run} />
                    ))}
                  </div>
                )}
              </div>
            );
          })}
          {asks.map((p) => {
            const who = p.teammate ? nameOf(p.teammate) : p.session_name;
            return (
              <article key={p.ask.id} aria-label={`Blocker by ${who}: ${p.session_name} awaits your approval`} className="flex flex-col gap-2 rounded-[12px] border border-error/40 bg-error/10 px-3.5 py-3">
                <div className="flex items-center gap-1.5 ui-text-13 text-muted large-text:flex-wrap">
                  <span className="flex flex-none items-center gap-1">
                    {POST_ICON.blocker}
                    Blocker
                  </span>
                  <span className="min-w-0 flex-1 truncate font-semibold text-fg large-text:basis-full">{who}</span>
                  {p.ask.asked_at && <span className="flex-none text-faint">{time(p.ask.asked_at)}</span>}
                </div>
                <span className="ui-text-15">
                  <strong className="font-semibold">{[p.task, p.session_name].filter(Boolean).join(" · ")}</strong> waits for your approval.
                </span>
                <AskActions host={host} terminal={p.terminal} ask={p.ask} onOpen={p.session ? () => openFromChannel(host, p.session, { kind: "channel", host, id }) : undefined} />
              </article>
            );
          })}
          {inChat.map((a) => (
            <div key={a.id} role="status" className="flex min-h-11 items-center gap-2 large-text:flex-wrap rounded-[12px] border border-error/40 bg-error/10 px-3.5 ui-text-15">
              <span className="min-w-0 flex-1">{a.text}</span>
              <Btn tone="ghost" className="!px-1" onClick={() => showScreen({ kind: "agent", host, terminal: a.terminal })}>
                Answer
              </Btn>
            </div>
          ))}
          {running && (
            <div className="flex min-h-11 items-center gap-2 ui-text-13 text-muted large-text:flex-wrap">
              <SquareTerminal size={15} className="flex-none text-faint" />
              <span className="min-w-0 flex-1">{running.text}</span>
              <Btn tone="ghost" className="!px-1" onClick={() => setSheet("sessions")}>
                Show sessions
              </Btn>
            </div>
          )}
        </div>
      </div>
      {error && (
        <p role="alert" className="m-0 flex-none border-t border-border bg-panel px-4 py-2 ui-text-13 text-error">
          {error}
        </p>
      )}
      {channelBars(c, team).map((b) => (
        <div key={b.kind === "limit" ? b.teammate : b.kind} role="status" className="flex flex-none flex-col gap-2 border-t border-border bg-panel px-4 py-2.5 ui-text-13.5">
          <span>{b.text}</span>
          {b.kind === "runaway" && (
            <div className="grid grid-cols-2 gap-2 large-text:grid-cols-1">
              <Btn onClick={() => run(stopChannel(host, id))}>Stop</Btn>
              <Btn tone="primary" onClick={() => run(resumeChannel(host, id))}>
                Let them continue
              </Btn>
            </div>
          )}
          {b.kind === "limit" && (
            <Btn tone="primary" onClick={() => run(updateTeammate(host, { id: b.teammate, raise_today: b.raiseTo }))}>
              {b.raise}
            </Btn>
          )}
        </div>
      ))}
      {archived ? (
        <div role="status" className="flex-none border-t border-border px-4 pt-3 ui-text-13.5 text-muted" style={{ paddingBottom: "calc(var(--safe-bottom) + 12px)" }}>
          {archivedLine(c, (at) => new Date(at).toLocaleDateString([], { day: "numeric", month: "long" }))}
          <div className="mt-2 grid grid-cols-2 gap-2 large-text:grid-cols-1">
            <Btn disabled={!summaryPage} onClick={() => summaryPage && showScreen({ kind: "wiki", host, workspace: c.workspace, path: summaryPage, from: { kind: "channel", host, id } })}>
              Open summary
            </Btn>
            <Btn onClick={() => run(reopenChannel(host, id))}>Reopen</Btn>
          </div>
        </div>
      ) : (
        <>
        {mates.length > 0 && (
          <div role="listbox" aria-label="Mention a teammate" className="scroll max-h-56 flex-none overflow-y-auto border-t border-border-strong bg-panel px-4">
            {mates.map((m) => (
              <button key={m.id} type="button" role="option" aria-selected={false} onMouseDown={(e) => e.preventDefault()} onClick={() => mention(m.name)} className="flex min-h-12 w-full items-center gap-3 border-b border-border text-left last:border-b-0">
                <TeamMark name={m.name} color={members.find((x) => x.id === m.id)!.color} size={24} />
                <span className="flex min-w-0 flex-1 flex-col">
                  <span className="ui-text-15">{m.name}</span>
                  <span className="truncate ui-text-13 text-muted">{[m.role, m.state].filter(Boolean).join(" · ")}</span>
                </span>
              </button>
            ))}
          </div>
        )}
        <div className="flex-none border-t border-border px-3 pt-2" style={{ paddingBottom: "calc(var(--safe-bottom) + 8px)" }}>
          {members.length > 0 && <div className="one-line truncate px-1 pb-1.5 ui-text-12.5 text-muted">{members.map((m) => `${m.name} ${rowEnd(m.end).label.toLowerCase()}`).join(" · ")}</div>}
          <PickedFiles files={files} onRemove={(i) => channelBoxes.setFiles(key, files.filter((_, j) => j !== i))} />
          <div className="flex items-end gap-1.5 large-text:flex-wrap">
            <AttachFiles onPicked={(more) => channelBoxes.setFiles(key, picked(channelBoxes.of(key).files, more))} />
            <textarea ref={box} rows={1} aria-label="Message" onSelect={(e) => setCaret(e.currentTarget.selectionStart)} value={text} onChange={(e) => {
                setText(e.target.value);
                setCaret(e.target.selectionStart);
              }} placeholder={`Message #${c.slug}`} className="max-h-32 min-h-11 flex-1 resize-none rounded-[20px] border border-border-strong bg-panel px-3.5 py-2.5 ui-text-15 outline-none large-text:-order-1 large-text:basis-full large-text:!min-h-[calc(2.9em+18px)] large-text:max-h-[40vh]" />
            <button type="button" aria-label="Send" disabled={(!text.trim() && !files.some((f) => f.ok)) || sending} onClick={send} className="flex h-11 w-11 flex-none items-center justify-center rounded-full bg-fg text-bg disabled:opacity-30 large-text:ml-auto">
              <ArrowUp size={18} />
            </button>
          </div>
          <div className="px-1 pt-1.5 ui-text-12 text-faint">{[sending ? "Sending…" : (text.trim() || files.some((f) => f.ok)) && wakes.text, wakes.hint].filter(Boolean).join(" · ")}</div>
        </div>
        </>
      )}
    </div>
  );
}
