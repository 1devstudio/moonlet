// A teammate's session in a channel (X150): the reply it is at, in the thread,
// with all it does opened in place; the same, folded, under what it posted;
// and the whole session in the channel's panel, to follow and not to write in.
import { AtSign, ChevronLeft, ChevronRight, Hash, Square } from "lucide-react";
import { type ReactNode, useEffect, useMemo, useRef, useState } from "react";
import { claudeModelLabel } from "../lib/agents";
import { chatMessage, holds, keptChat, mateChat, queuedText, sentBy, stepLine, type WorkAt, workItems, workPlace } from "../lib/channelWork";
import { chatBlocks, chatKey, revealInChat, turnRunning, useChat, useChatOnScreen } from "../lib/chat";
import { rpc } from "../lib/daemon";
import { type ArchivedChat, type ChannelRow, type ChatItem, M, type Post, type PostWork, type SessionHistory } from "../lib/protocol";
import { leftOutNote } from "../lib/archivedSession";
import { errorMessage, errorToast, toast, useStore } from "../lib/store";
import { clock } from "../lib/subagents";
import { useNow } from "../lib/useNow";
import { AgentView, ChatItemView, Markdown, ToolGroup } from "./AgentView";
import { Mark, type Poster, PostFrame, time } from "./ChannelPost";
import { ScrollArea } from "./ScrollArea";
import { Button, Empty, Pane } from "./ui";

/** Whose session the panel shows, and the post's place in it when one led there. */
export type SessionShown = { teammate: string; work: WorkAt | null };

const NO_ITEMS: ChatItem[] = [];

/** Teammate `teammate`'s ended chats in channel `c`, read while `on` and again for another `work`, as one may have ended since: null until they came, and a text when they could not. */
function useKept(host: string, c: ChannelRow, teammate: string, work: WorkAt | null, on: boolean): ArchivedChat[] | string | null {
  const [history, setHistory] = useState<ArchivedChat[] | string | null>(null);
  useEffect(() => {
    if (!on) return;
    let here = true;
    setHistory(null);
    rpc<SessionHistory>(host, M.channelHistory, { id: c.id, teammate }).then(
      (h) => here && setHistory(h.chats),
      (e) => here && setHistory(errorMessage(e)),
    );
    return () => {
      here = false;
    };
  }, [host, c.id, teammate, work, on]);
  return history;
}

/** Where teammate `teammate`'s session shows, at `work` when given: the live chat's id, or its ended ones, read when needed. */
function usePlace(host: string, c: ChannelRow, teammate: string, work: WorkAt | null): { chat: number | null; history: ArchivedChat[] | string | null } {
  const { live, kept } = mateChat(c, teammate);
  // A post of an ended chat leads there, though the teammate has a new one.
  const same = live !== null && (!work || work.chat === live) ? live : null;
  useChatOnScreen(host, same, same !== null);
  const items = useChat((s) => (same === null ? undefined : s.chats[chatKey(host, same)]?.items));
  // The live chat may only have an ended one's id.
  const history = useKept(host, c, teammate, work, kept && (same === null || (!!work && !!items && !holds(items, work))));
  return { chat: workPlace(items, Array.isArray(history) ? history : null, work) === "live" ? same : null, history };
}

/** The items `items` as a session's chat draws them; `grouped`: each run of tool calls as "3 tool calls", whatever the setting. */
function Blocks({ items, slug, grouped, note }: { items: readonly ChatItem[]; slug: string; grouped?: boolean; note?: (tool: ChatItem) => ReactNode | null }) {
  const toolCalls = useStore((s) => s.settings.toolCalls);
  const view = grouped ? "collapsed" : toolCalls;
  const blocks = useMemo(() => chatBlocks(items, view), [items, view]);
  return blocks.map((b) =>
    b.kind !== "item" ? (
      <div key={b.id}>
        <ToolGroup tools={b.tools} cwd="" />
        {b.tools.map((t) => (note?.(t) ? <div key={t.id}>{note(t)}</div> : null))}
      </div>
    ) : b.item.kind === "user" && chatMessage(b.item.text) ? (
      <SentPosts key={b.item.id} text={b.item.text} slug={slug} />
    ) : (
      <div key={b.item.id}>
        <ChatItemView item={b.item} cwd="" />
        {note?.(b.item)}
      </div>
    ),
  );
}

/** Everything teammate `teammate` did for one reply, opened in the thread: up to its post at `work`, or live without one. */
export function ReplyWork({ host, c, teammate, work, onOpen }: { host: string; c: ChannelRow; teammate: string; work: WorkAt | null; /** Opens the whole session in the panel. */ onOpen: () => void }) {
  const { chat, history } = usePlace(host, c, teammate, work);
  const st = useChat((s) => (chat === null ? undefined : s.chats[chatKey(host, chat)]));
  const all = chat !== null ? st?.items : Array.isArray(history) ? (keptChat(history, work)?.items ?? NO_ITEMS) : undefined;
  const items = useMemo(() => all && workItems(all, work?.item ?? null), [all, work]);
  // It follows the newest step, until the user scrolls up to read.
  const box = useRef<HTMLDivElement>(null);
  const stick = useRef(true);
  useEffect(() => {
    if (!work && stick.current && box.current) box.current.scrollTop = box.current.scrollHeight;
  }, [items, work]);
  // Opened at the feed's end it would grow out of sight.
  const section = useRef<HTMLElement>(null);
  const loading = all === undefined;
  useEffect(() => section.current?.scrollIntoView({ block: "nearest" }), [loading]);
  return (
    <section ref={section} aria-label="Work" className="flex min-w-0 flex-col rounded-xl border border-border bg-panel">
      <div
        ref={box}
        tabIndex={0}
        className="flex max-h-[60vh] flex-col gap-0.5 overflow-y-auto overscroll-contain px-2 py-2 ui-text-13"
        onScroll={(e) => {
          const el = e.currentTarget;
          stick.current = el.scrollHeight - el.clientHeight - el.scrollTop < 24;
        }}
      >
        {typeof history === "string" ? (
          <p className="px-2 py-1 text-muted">The session could not be read: {history}</p>
        ) : loading ? (
          <p className="px-2 py-1 text-faint">Loading the session…</p>
        ) : !items ? (
          <p className="px-2 py-1 text-muted">This part is no longer in the session.</p>
        ) : items.length === 0 ? (
          <p className="px-2 py-1 text-faint">Nothing yet.</p>
        ) : (
          <Blocks items={items} slug={c.slug} grouped />
        )}
      </div>
      <button className="flex items-center gap-1 self-stretch border-t border-border px-4 py-1.5 ui-text-12 text-muted hover:text-fg" onClick={onOpen}>
        Open full session
        <ChevronRight size={12} />
      </button>
    </section>
  );
}

/** The reply teammate `teammate` is at, where it will stand in the thread: its step now, and on a click all it does. Its post takes its place, folded. */
export function LiveReply({ host, c, teammate, chat, who, onOpen }: { host: string; c: ChannelRow; teammate: string; chat: number; who: Poster; onOpen: () => void }) {
  const [open, setOpen] = useState(false);
  useChatOnScreen(host, chat, true);
  const st = useChat((s) => s.chats[chatKey(host, chat)]);
  const now = useNow(true);
  return (
    <PostFrame who={who} kind="message" label={`${who.name} is working`} end={st?.turn_started_at && <span className="tabular-nums">{clock(now - st.turn_started_at)}</span>}>
      <button aria-expanded={open} title={open ? "Hide its work" : "Show its work"} className="flex max-w-full items-center gap-1.5 self-start ui-text-13 text-muted hover:text-fg" onClick={() => setOpen(!open)}>
        <ChevronRight size={13} className={open ? "shrink-0 rotate-90" : "shrink-0"} />
        <span className="chat-shimmer min-w-0 truncate">{stepLine(st?.items ?? NO_ITEMS)}</span>
      </button>
      {open && <ReplyWork host={host} c={c} teammate={teammate} work={null} onOpen={onOpen} />}
    </PostFrame>
  );
}

/** Under a teammate's post: the work behind it, folded. */
export function PostedWork({ host, c, teammate, posted, work, text, onOpen }: { host: string; c: ChannelRow; teammate: string; posted: Post; work: PostWork; text: string; onOpen: (work: WorkAt) => void }) {
  const [open, setOpen] = useState(false);
  const { chat, item } = work;
  const at = useMemo(() => ({ chat, item, at: posted.at }), [chat, item, posted.at]);
  return (
    <>
      <button aria-expanded={open} className="flex items-center gap-1 self-start ui-text-12 text-faint hover:text-fg" onClick={() => setOpen(!open)}>
        <ChevronRight size={12} className={open ? "rotate-90" : undefined} />
        {open ? text.replace("Show work", "Hide work") : text}
      </button>
      {open && <ReplyWork host={host} c={c} teammate={teammate} work={at} onOpen={() => onOpen(at)} />}
    </>
  );
}

/** A message of the chat's as the channel's posts it holds; the first one's briefing is folded. */
function SentPosts({ text, slug }: { text: string; slug: string }) {
  const [open, setOpen] = useState(false);
  const m = chatMessage(text);
  if (!m) return null;
  return (
    <div className="flex flex-col gap-2 py-1">
      {m.briefing !== null && (
        <div>
          <button aria-expanded={open} className="flex items-center gap-1.5 px-2 py-1 ui-text-12.5 text-muted hover:text-fg" onClick={() => setOpen(!open)}>
            <ChevronRight size={13} className={open ? "rotate-90" : undefined} />
            Briefing: what this chat starts from
          </button>
          {open && (
            <div className="ml-3.5 border-l border-border pl-3 text-muted">
              <Markdown text={m.briefing} kind="brief" />
            </div>
          )}
        </div>
      )}
      {m.posts.map((p) => (
        <div key={p.seq} className="flex flex-col items-end gap-1">
          <span className="ui-text-11.5 text-faint">
            {sentBy(p.who)} {p.did && `${p.did.replace(" your ", " its ")} `}in #{slug}
          </span>
          <div className="min-w-0 max-w-[85%] break-words rounded-2xl rounded-br-md bg-raised px-3.5 py-2">
            {p.text && <Markdown text={p.text} kind="user" />}
            {p.extra?.map((line) => (
              <div key={line} className="ui-text-12 text-muted">
                {line}
              </div>
            ))}
          </div>
        </div>
      ))}
    </div>
  );
}

/** Where in the transcript a post was written: it scrolls there once. */
function PostedHere({ slug }: { slug: string }) {
  const at = useRef<HTMLDivElement>(null);
  useEffect(() => at.current?.scrollIntoView({ block: "center" }), []);
  return (
    <div ref={at} aria-label="Posted here" className="my-1 flex items-center gap-1.5 rounded-md bg-panel-2 px-2 py-1 ui-text-12 text-muted">
      <Hash size={12} className="shrink-0" />
      Posted in #{slug}
    </div>
  );
}

/** A chat that ended with its channel, or with its teammate's place in it. */
function KeptTranscript({ chat, slug, note }: { chat: ArchivedChat; slug: string; note: (tool: ChatItem) => ReactNode | null }) {
  const leftOut = leftOutNote(chat.left_out, 0);
  return (
    <ScrollArea>
      <div className="flex flex-col gap-0.5 px-[28px] py-[24px] ui-text-13.5">
        {leftOut && <p className="self-center px-2 py-1 ui-text-12.5 text-faint">{leftOut}</p>}
        <Blocks items={chat.items} slug={slug} note={note} />
      </div>
    </ScrollArea>
  );
}

/** Teammate `shown.teammate`'s session in channel `c`, in the channel's panel. */
export function ChannelSession({ host, c, shown, who, archived, onBack, onMention }: { host: string; c: ChannelRow; shown: SessionShown; who: Poster; archived: boolean; onBack: () => void; /** Absent when it cannot be written to. */ onMention?: () => void }) {
  const { teammate, work } = shown;
  const { kept } = mateChat(c, teammate);
  const { chat, history } = usePlace(host, c, teammate, work);
  const known = useStore((s) => chat !== null && !!s.terminals[host]?.[chat]);
  const st = useChat((s) => (chat === null ? undefined : s.chats[chatKey(host, chat)]));
  const running = turnRunning(st?.status);
  const now = useNow(running);
  useEffect(() => {
    if (chat !== null && work) revealInChat(host, chat, (i) => i.id === work.item);
  }, [host, chat, work]);
  const old = Array.isArray(history) ? keptChat(history, work) : null;
  const last = st?.items.findLast((i) => i.turn)?.turn;
  const meta = [
    chat === null ? "Ended" : st?.status === "blocked" ? "Needs you" : running ? "Working" : last ? `Finished ${time(last.ended_at)}` : "Resting",
    running && st?.turn_started_at && clock(now - st.turn_started_at),
    st?.model && claudeModelLabel(st.models, st.model),
  ].filter(Boolean);
  const note = (tool: ChatItem) => (work && tool.id === work.item ? <PostedHere slug={c.slug} /> : null);
  return (
    <aside aria-label={`${who.name}'s session`} className="flex h-full min-h-0 flex-col">
      <div data-tauri-drag-region="deep" className="drag flex h-ui-44 shrink-0 items-center px-4">
        <button title="Back to the channel" className="no-drag flex h-8 items-center gap-2 rounded-md px-2.5 ui-text-14 text-fg hover:bg-raised" onClick={onBack}>
          <ChevronLeft size={13} className="text-muted" />
          Channel
        </button>
      </div>
      <Pane className="flex flex-col">
        <div className="flex shrink-0 items-center gap-2 border-b border-border px-4 py-3">
          <Mark who={who} size={18} />
          <div className="flex min-w-0 flex-1 flex-col gap-0.5">
            <span className="truncate ui-text-13 font-semibold text-fg">
              {who.name} in #{c.slug}
            </span>
            <span className="truncate ui-text-11.5 tabular-nums text-muted">{meta.join(" · ")}</span>
          </div>
          {running && chat !== null && (
            <Button size="sm" title={`Stop what ${who.name} runs now. The channel goes on.`} onClick={() => void rpc(host, M.chatInterrupt, { id: chat }).catch(errorToast)}>
              <Square size={11} /> Stop
            </Button>
          )}
        </div>
        <div className="relative min-h-0 flex-1">
          {chat !== null && known ? (
            <AgentView
              // Another post leads to another place.
              key={`${chat} ${work?.item ?? ""}`}
              host={host}
              id={chat}
              wsId=""
              profileWsId={c.workspace}
              focused={false}
              visible
              userView={(text) => (chatMessage(text) ? <SentPosts text={text} slug={c.slug} /> : null)}
              toolNote={note}
              follow={{ queuedText, onRevise: () => toast(`Say what to change on the plan's card in #${c.slug}`) }}
            />
          ) : old ? (
            <KeptTranscript key={`${old.id} ${work?.item ?? ""}`} chat={old} slug={c.slug} note={note} />
          ) : typeof history === "string" ? (
            <Empty title="The session could not be read">{history}</Empty>
          ) : kept && history === null ? (
            <Empty title="Loading the session…" />
          ) : (
            <Empty title={`${who.name} has no session here`}>{archived ? "It was not kept." : `@mention ${who.name} to start one.`}</Empty>
          )}
        </div>
        {onMention && (
          <div className="flex shrink-0 items-center gap-2 border-t border-border px-4 py-2.5 ui-text-12 text-muted">
            <span className="min-w-0 flex-1">Read only. {who.name} hears you in the channel.</span>
            <Button size="sm" onClick={onMention}>
              <AtSign size={12} /> Message {who.name}
            </Button>
          </div>
        )}
      </Pane>
    </aside>
  );
}
