// A channel (X147): its feed, what waits for the user's answer, and the
// composer. What posts and bars say comes from the desktop's `lib`.
import { type ReactNode, useEffect, useLayoutEffect, useMemo, useRef, useState } from "react";
import { ArrowRightLeft, ArrowUp, CheckCircle2, ChevronDown, ChevronLeft, ChevronRight, CircleAlert, Gavel, HelpCircle, Moon, MoreHorizontal } from "lucide-react";
import { type FeedFilter, feedItems, foldLabel, postActions, postOutcome } from "@desktop/lib/channelFeed";
import { archivedLine, channelBars, closeView } from "@desktop/lib/channels";
import { wakeLine } from "@desktop/lib/channelWakes";
import type { Post, PostKind, Project } from "@desktop/lib/protocol";
import { teamRows } from "@desktop/lib/team";
import { answerPost, decidePost } from "../lib/answers";
import { showScreen, useApp } from "../lib/app";
import { errorText } from "../lib/busy";
import { channelDraft, channelOf, loadPinned, markRead, openPosts, postsOf, reopenChannel, resumeChannel, saveChannelDraft, sendPost, stopChannel, useChannelData } from "../lib/channelData";
import { postHead, summaryRow } from "../lib/channelView";
import { teamOf, updateTeammate, useTeamData } from "../lib/teamData";
import { rowEnd } from "../lib/teamView";
import { CloseChannelSheet } from "../components/ChannelSheets";
import { Markdown } from "../components/Markdown";
import { Sheet } from "../components/Sheet";
import { Btn, cx } from "../components/ui";
import { PinnedSheet } from "./ChannelTask";
import { TeamMark } from "./Teammate";

const ICON: Partial<Record<PostKind, ReactNode>> = {
  ask: <HelpCircle size={14} />,
  handoff: <ArrowRightLeft size={14} />,
  decision: <Gavel size={14} />,
  blocker: <CircleAlert size={14} />,
  done: <CheckCircle2 size={14} />,
};
const FILTERS: { id: FeedFilter; label: string }[] = [
  { id: "all", label: "All" },
  { id: "decisions", label: "Decisions" },
  { id: "asks", label: "Asks" },
  { id: "blockers", label: "Blockers" },
];
const NO_PROJECTS: Project[] = [];

const time = (at: number) => new Date(at).toLocaleTimeString([], { hour: "numeric", minute: "2-digit" });
const day = (at: number) => {
  const d = new Date(at).toDateString();
  return d === new Date().toDateString() ? "Today" : new Date(at).toLocaleDateString([], { weekday: "long", day: "numeric", month: "long" });
};

/** One post, with what it asks of the user. */
function PostView({ host, p, archived, nameOf, run }: { host: string; p: Post; archived: boolean; nameOf: (id: string) => string; run: (what: Promise<unknown>) => void }) {
  const [answer, setAnswer] = useState<string | null>(null);
  const head = postHead(p, nameOf);
  if (p.kind === "system")
    return (
      <div className="flex items-start gap-2 text-[13px] text-muted">
        <Moon size={14} className="mt-0.5 flex-none text-faint" />
        <span className="min-w-0 flex-1">{p.text}</span>
        <span className="flex-none text-faint">{time(p.at)}</span>
      </div>
    );
  const acts = postActions(p, archived);
  const outcome = postOutcome(p, nameOf, time);
  return (
    <article aria-label={head.label} className={cx("flex flex-col gap-1.5", head.type && "rounded-[12px] border border-border bg-panel px-3.5 py-3")}>
      <div className="flex items-center gap-1.5 text-[13px] text-muted">
        {head.type && (
          <span className="flex flex-none items-center gap-1">
            {ICON[p.kind]}
            {head.type}
          </span>
        )}
        <span className="truncate font-semibold text-fg">{head.who}</span>
        <span className="min-w-0 flex-1 truncate">{head.to}</span>
        <span className="flex-none text-faint">{time(p.at)}</span>
      </div>
      <Markdown text={p.text} />
      {!!p.files?.length && <span className="text-[13px] text-muted">Attached: {p.files.map((f) => f.name).join(", ")}</span>}
      {outcome && <span className="text-[13px] text-muted">{outcome}</span>}
      {acts.options.map((o) => (
        <Btn key={o} className="!justify-start" onClick={() => run(answerPost(host, p.channel, p.id, { option: o }))}>
          {o}
        </Btn>
      ))}
      {acts.answer && answer === null && (
        <Btn tone="ghost" className="self-start !px-1" onClick={() => setAnswer("")}>
          Answer…
        </Btn>
      )}
      {acts.answer && answer !== null && (
        <form
          className="flex items-center gap-2"
          onSubmit={(e) => {
            e.preventDefault();
            if (answer.trim()) run(answerPost(host, p.channel, p.id, { text: answer.trim() }).then(() => setAnswer(null)));
          }}
        >
          <input autoFocus aria-label="Answer" value={answer} onChange={(e) => setAnswer(e.target.value)} placeholder="Your answer" className="h-11 min-w-0 flex-1 rounded-[10px] border border-border-strong bg-bg px-3 text-[15px] outline-none" />
          <Btn type="submit" tone="primary" disabled={!answer.trim()}>
            Send
          </Btn>
        </form>
      )}
      {acts.decide && (
        <div className="grid grid-cols-2 gap-2">
          <Btn tone="primary" onClick={() => run(decidePost(host, p.channel, p.id, true))}>
            Approve
          </Btn>
          <Btn onClick={() => run(decidePost(host, p.channel, p.id, false))}>Reject</Btn>
        </div>
      )}
    </article>
  );
}

export function ChannelScreen({ host, id }: { host: string; id: string }) {
  const c = useChannelData((s) => channelOf(s, host, id));
  const posts = useChannelData((s) => postsOf(s, host, id));
  const pinned = useChannelData((s) => s.pinned[`${host}/${id}`]);
  const [sheet, setSheet] = useState<"pinned" | "menu" | "close" | null>(null);
  const connected = useApp((s) => s.hosts[host]?.status === "connected");
  const team = useTeamData((s) => teamOf(s, host));
  const projects = useApp((s) => s.data[host]?.projects) ?? NO_PROJECTS;
  const terminals = useApp((s) => s.data[host]?.terminals);
  const [filter, setFilter] = useState<FeedFilter>("all");
  const [open, setOpen] = useState<Record<string, boolean>>({});
  const [text, setTextState] = useState(() => channelDraft(host, id));
  const [sending, setSending] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const feed = useRef<HTMLDivElement>(null);
  const items = useMemo(() => feedItems(posts, filter, day), [posts, filter]);
  const last = posts.at(-1)?.seq;
  const run = (what: Promise<unknown>) => void what.then(() => setError(null), (e) => setError(errorText(e)));

  useEffect(() => {
    if (connected) run(Promise.all([openPosts(host, id), loadPinned(host, id)]));
  }, [host, id, connected]);
  useEffect(() => {
    if (last !== undefined) void markRead(host, id, last);
  }, [host, id, last]);
  // The newest post is what the user came for.
  useLayoutEffect(() => {
    if (feed.current) feed.current.scrollTop = feed.current.scrollHeight;
  }, [last, filter]);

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
        <p className="p-6 text-[14px] text-muted">This channel is gone, or its host is offline.</p>
      </div>
    );
  const archived = c.state === "archived";
  const summaryPage = closeView(c, projects, team).paths[0];
  const nameOf = (tid: string) => team.find((t) => t.id === tid)?.name ?? "A former teammate";
  const states = Object.fromEntries(Object.values(terminals ?? {}).map((t) => [t.id, t.agent_state]));
  const members = teamRows(team, c.workspace, states).filter((r) => c.teammates.includes(r.id));
  const wakes = wakeLine(text, [], members.map((m): [string, string] => [m.id, m.name]), () => undefined, (tid) => {
    const end = members.find((m) => m.id === tid)?.end;
    return end === "paused" ? "paused" : end === "limit" ? "limit" : null;
  });
  const setText = (t: string) => {
    setTextState(t);
    saveChannelDraft(host, id, t);
  };
  const send = async () => {
    const said = text.trim();
    if (!said || sending) return;
    setSending(true);
    try {
      await sendPost(host, id, said);
      setText("");
      setError(null);
    } catch (e) {
      setError(errorText(e));
    } finally {
      setSending(false);
    }
  };
  return (
    <div className="flex h-full flex-col">
      <header className="flex flex-none items-center gap-1 px-2 pb-1" style={{ paddingTop: "calc(var(--safe-top) + 6px)" }}>
        {back}
        <div className="flex min-w-0 flex-1 flex-col">
          <h1 className="m-0 truncate text-[16px] font-semibold">#{c.slug}</h1>
          <span className="truncate text-[12px] text-faint">{c.projects.flatMap((p) => projects.find((x) => x.id === p)?.name ?? []).join(", ")}</span>
        </div>
        <div role="img" aria-label={`Teammates: ${members.map((m) => m.name).join(", ") || "none"}`} className={cx("flex flex-none -space-x-1.5", archived && "pr-2")}>
          {members.slice(0, 4).map((m) => (
            <TeamMark key={m.id} name={m.name} color={m.color} size={24} />
          ))}
        </div>
        {!archived && (
          <button type="button" aria-label="Channel actions" aria-haspopup="dialog" onClick={() => setSheet("menu")} className="flex h-11 w-11 flex-none items-center justify-center text-muted">
            <MoreHorizontal size={20} />
          </button>
        )}
      </header>
      {sheet === "menu" && (
        <Sheet label="Channel actions" onClose={() => setSheet(null)}>
          <div className="flex flex-col px-4 pb-1">
            <button type="button" onClick={() => setSheet("close")} className="flex min-h-12 items-center text-left text-[16px]">
              Close channel…
            </button>
          </div>
        </Sheet>
      )}
      {sheet === "close" && <CloseChannelSheet host={host} c={c} onClose={() => setSheet(null)} />}
      {pinned && (
        <button type="button" aria-haspopup="dialog" onClick={() => setSheet("pinned")} className="flex min-h-11 flex-none items-center gap-2 px-4 text-left text-[13px] text-muted">
          <span className="min-w-0 flex-1 truncate">{summaryRow(pinned)}</span>
          <ChevronRight size={16} className="flex-none text-faint" />
        </button>
      )}
      {sheet === "pinned" && pinned && <PinnedSheet host={host} c={c} pinned={pinned} nameOf={nameOf} failed={error} onClose={() => setSheet(null)} post={(p) => <PostView host={host} p={p} archived={archived} nameOf={nameOf} run={run} />} />}
      <div role="toolbar" aria-label="Filter the feed" className="flex flex-none gap-2 overflow-x-auto border-b border-border px-4">
        {FILTERS.map((f) => (
          <button key={f.id} type="button" aria-pressed={filter === f.id} onClick={() => setFilter(f.id)} className="flex h-11 flex-none items-center">
            <span className={cx("flex h-8 items-center rounded-full border px-3 text-[13px]", filter === f.id ? "border-fg bg-fg text-bg" : "border-border-strong bg-panel text-fg")}>{f.label}</span>
          </button>
        ))}
      </div>
      <div ref={feed} aria-label="Feed" className="scroll min-h-0 flex-1 overflow-y-auto">
        {posts.length === 0 && (
          <div className="flex flex-col gap-2 px-6 pt-16 text-center text-[14px] text-muted">
            <span className="text-[16px] font-semibold text-fg">No messages yet</span>
            {c.goal && <span>{c.goal}</span>}
            {!archived && <span>Write the first message, or @mention a teammate to start them.</span>}
          </div>
        )}
        <div className="flex flex-col gap-4 px-4 py-4">
          {items.map((it) => {
            if (it.kind === "day")
              return (
                <div key={`day-${it.label}`} className="text-center text-[12.5px] text-faint">
                  {it.label}
                </div>
              );
            if (it.kind === "post") return <PostView key={it.post.id} host={host} p={it.post} archived={archived} nameOf={nameOf} run={run} />;
            const key = it.posts[0].id;
            return (
              <div key={key} className="flex flex-col gap-3">
                <button type="button" aria-expanded={!!open[key]} onClick={() => setOpen({ ...open, [key]: !open[key] })} className="flex min-h-11 items-center gap-2 text-left text-[13px] text-muted">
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
        </div>
      </div>
      {error && (
        <p role="alert" className="m-0 flex-none border-t border-border bg-panel px-4 py-2 text-[13px] text-error">
          {error}
        </p>
      )}
      {channelBars(c, team).map((b) => (
        <div key={b.kind === "limit" ? b.teammate : b.kind} role="status" className="flex flex-none flex-col gap-2 border-t border-border bg-panel px-4 py-2.5 text-[13.5px]">
          <span>{b.text}</span>
          {b.kind === "runaway" && (
            <div className="grid grid-cols-2 gap-2">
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
        <div role="status" className="flex-none border-t border-border px-4 pt-3 text-[13.5px] text-muted" style={{ paddingBottom: "calc(var(--safe-bottom) + 12px)" }}>
          {archivedLine(c, projects, (at) => new Date(at).toLocaleDateString([], { day: "numeric", month: "long" }))}
          <div className="mt-2 grid grid-cols-2 gap-2">
            <Btn disabled={!summaryPage} onClick={() => summaryPage && showScreen({ kind: "wiki", host, workspace: c.workspace, path: summaryPage, from: { kind: "channel", host, id } })}>
              Open summary
            </Btn>
            <Btn onClick={() => run(reopenChannel(host, id))}>Reopen</Btn>
          </div>
        </div>
      ) : (
        <div className="flex-none border-t border-border px-3 pt-2" style={{ paddingBottom: "calc(var(--safe-bottom) + 8px)" }}>
          {members.length > 0 && <div className="truncate px-1 pb-1.5 text-[12.5px] text-muted">{members.map((m) => `${m.name} ${rowEnd(m.end).label.toLowerCase()}`).join(" · ")}</div>}
          <div className="flex items-end gap-2">
            <textarea rows={1} aria-label="Message" value={text} onChange={(e) => setText(e.target.value)} placeholder={`Message #${c.slug}`} className="max-h-32 min-h-11 flex-1 resize-none rounded-[20px] border border-border-strong bg-panel px-3.5 py-2.5 text-[15px] outline-none" />
            <button type="button" aria-label="Send" disabled={!text.trim() || sending} onClick={() => void send()} className="flex h-11 w-11 flex-none items-center justify-center rounded-full bg-fg text-bg disabled:opacity-30">
              <ArrowUp size={18} />
            </button>
          </div>
          <div className="px-1 pt-1.5 text-[12px] text-faint">{[text.trim() && wakes.text, wakes.hint].filter(Boolean).join(" · ")}</div>
        </div>
      )}
    </div>
  );
}
