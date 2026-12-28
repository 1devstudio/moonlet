// The Chat tab (X40): the conversation, a waiting ask docked above the
// composer, and the footer with context, cost, model and mode.

import { useEffect, useLayoutEffect, useRef, useState } from "react";
import { ArrowUp, CornerDownLeft, ListChecks, Loader2, MessageCircleQuestion, MessageSquareDashed, Plus, Square, SquareTerminal } from "lucide-react";
import { askText } from "@desktop/lib/askText";
import { rpc } from "@desktop/lib/daemon";
import { askQuestions, chatBlocks, chatDraft, chatKey, leftOutLine, questionAnswers, saveChatDraft, turnRunning, waitingForLogin } from "@desktop/lib/chat";
import { CLAUDE_MODES, agentEfforts, chatModelPatch } from "@desktop/lib/agents";
import { type AsideAnswer, type ChatState, M, type PermissionAsk, type QueuedMessage, type Session } from "@desktop/lib/protocol";
import { type Aside, asideFooter, asideSettled, queuedHeader, waitingOn } from "@desktop/lib/queued";
import { askerName, stripRetry } from "@desktop/lib/subagents";
import { type Screen, showScreen, useApp } from "../lib/app";
import { answerAsk, answerQuestion } from "../lib/answers";
import { STATE_COLOR } from "../lib/palette";
import { ageText, askHeadline } from "../lib/cards";
import { reviewScreen } from "../lib/agentsStrip";
import { asideStep, blockKey, chatFooter, queuedActions, sessionChat } from "../lib/chatView";
import { errorText } from "../lib/busy";
import { useOpenChat } from "../lib/openChat";
import { type What, cancelHeld, dismissFailed, heldKey, sendFor, useAnswering, useHeld, useHeldLine } from "../lib/held";
import { AgentDetail, AgentsList, AgentsStrip, AskDetail, AskerLine, ChatBlockView } from "../components/chat";
import { Markdown } from "../components/Markdown";
import { ModelChoices } from "../components/ModelChoices";
import { Sheet } from "../components/Sheet";
import { Btn, cx } from "../components/ui";
import { AttachButton, ImageStrip, useAttachedImages } from "../components/AttachImages";
import { chatMessage, givenBack, restoredMessage } from "../lib/attach";
import { useNow } from "../lib/now";

function DockedAsk({ host, terminal, ask, asker }: { host: string; terminal: number; ask: PermissionAsk; asker: string | null }) {
  const now = useNow();
  const { busy, error, run } = useAnswering(host, terminal);
  const [telling, setTelling] = useState(false);
  const [message, setMessage] = useState("");
  const answer = (d: "allow" | "always" | "deny", msg?: string) => run(() => answerAsk(host, terminal, ask.id, d, msg));
  return (
    <section aria-label="Waiting for your approval" className="flex flex-col gap-2.5 border-t border-[rgba(242,201,76,0.28)] bg-panel px-4 pt-3 pb-2">
      {asker && <AskerLine name={asker} />}
      <div className="flex items-center gap-2 ui-text-14 font-medium large-text:flex-wrap">
        <SquareTerminal size={16} className="text-blocked" />
        {askHeadline(ask.tool)}
        <span className="flex-1" />
        {ask.asked_at && <span className="ui-text-12 font-normal text-faint">Waiting {ageText(ask.asked_at, now)}</span>}
      </div>
      {askText(ask) && <code className={cx("scroll shrink-0 rounded-[8px] bg-raised px-3 py-2 font-mono ui-text-12.5 break-all whitespace-pre-wrap", ask.diff ? "max-h-24 large-text:max-h-[30vh]" : "max-h-[40dvh]")}>{askText(ask)}</code>}
      <AskDetail ask={ask} />
      {telling ? (
        <div className="flex flex-col gap-2">
          <textarea autoFocus rows={2} value={message} onChange={(e) => setMessage(e.target.value)} placeholder="Tell Claude what to do instead…" className="rounded-[10px] border border-border-strong bg-bg p-2.5 ui-text-14.5 outline-none" />
          <div className="grid grid-cols-2 gap-2 large-text:grid-cols-1">
            <Btn tone="ghost" onClick={() => setTelling(false)}>
              Back
            </Btn>
            <Btn tone="primary" className="large-text:order-first" disabled={busy || !message.trim()} onClick={() => void answer("deny", message.trim())}>
              Deny and send
            </Btn>
          </div>
        </div>
      ) : (
        <>
          <div className="grid grid-cols-3 gap-2 large-text:grid-cols-1">
            <Btn tone="ghost" disabled={busy} onClick={() => void answer("deny")}>
              Deny
            </Btn>
            <Btn disabled={busy || !ask.can_always} onClick={() => void answer("always")}>
              Always
            </Btn>
            <Btn tone="primary" className="large-text:order-first" disabled={busy} onClick={() => void answer("allow")}>
              Allow
            </Btn>
          </div>
          <button type="button" onClick={() => setTelling(true)} className="flex h-9 scaled-text:h-auto scaled-text:min-h-9 scaled-text:py-1 items-center gap-2 ui-text-13.5 text-muted">
            <Plus size={16} /> Deny and tell Claude what to do…
          </button>
        </>
      )}
      {error && (
        <p role="alert" className="m-0 ui-text-13 leading-snug text-error">
          {error}
        </p>
      )}
    </section>
  );
}

function DockedQuestion({ host, terminal, ask }: { host: string; terminal: number; ask: PermissionAsk }) {
  const qs = askQuestions(ask.input);
  const [picks, setPicks] = useState(() => qs.map(() => ({ labels: [] as string[], other: "" })));
  const answers = questionAnswers(qs, picks);
  const { busy, error, run } = useAnswering(host, terminal);
  const toggle = (qi: number, label: string, multi: boolean) =>
    setPicks((p) => p.map((x, i) => (i !== qi ? x : { ...x, labels: multi ? (x.labels.includes(label) ? x.labels.filter((l) => l !== label) : [...x.labels, label]) : [label] })));
  return (
    <section aria-label="Claude has a question" className="scroll flex max-h-[55vh] flex-col gap-3 border-t border-[rgba(242,201,76,0.28)] bg-panel px-4 pt-3 pb-2">
      {qs.map((q, qi) => (
        <div key={q.question} className="flex flex-col gap-1.5">
          <div className="flex items-center gap-2 ui-text-14 font-medium">
            <MessageCircleQuestion size={16} className="text-blocked" />
            {q.question}
          </div>
          {q.options.map((o) => (
            <button
              key={o.label}
              type="button"
              onClick={() => toggle(qi, o.label, q.multiSelect)}
              className={cx("flex flex-col rounded-[10px] border px-3 py-2 text-left", picks[qi].labels.includes(o.label) ? "border-accent bg-selected" : "border-border-strong bg-raised")}
            >
              <span className="ui-text-14">{o.label}</span>
              {o.description && <span className="ui-text-12.5 text-muted">{o.description}</span>}
            </button>
          ))}
          <input
            value={picks[qi].other}
            onChange={(e) => setPicks((p) => p.map((x, i) => (i === qi ? { ...x, other: e.target.value } : x)))}
            placeholder="Other…"
            className="h-10 scaled-text:h-auto scaled-text:min-h-10 scaled-text:py-1 scaled-text:shrink-0 rounded-[10px] border border-border-strong bg-bg px-3 ui-text-14 outline-none"
          />
        </div>
      ))}
      <Btn tone="primary" disabled={!answers || busy} onClick={() => answers && void run(() => answerQuestion(host, terminal, ask.id, answers))}>
        Answer
      </Btn>
      {error && (
        <p role="alert" className="m-0 ui-text-13 leading-snug text-error">
          {error}
        </p>
      )}
    </section>
  );
}

function QueuedView({ st, onSendNow, onAside, busy }: { st: ChatState; onSendNow: (params: { message?: string }) => void; onAside: (last: QueuedMessage) => void; busy: boolean }) {
  const { line, tone } = queuedHeader(st.queued, waitingOn(st.items), null);
  const actions = queuedActions(st.queued);
  return (
    <section aria-label="Queued messages" className="flex flex-col items-end gap-1.5">
      <div className="flex items-center gap-1.5 ui-text-12 text-faint">
        {tone === "sending" && <Loader2 size={12} className="animate-spin text-accent" />}
        <span>
          {line.text} {line.command && <span className="font-mono ui-text-11.5">{line.command}</span>}
          {line.tail}
        </span>
      </div>
      {st.queued.map((q) => (
        <div key={q.id} className="selectable max-w-[85%] rounded-[14px] rounded-br-[4px] border border-dashed border-[#3a3a3a] px-3.5 py-2.5 ui-text-14.5 leading-[1.45] whitespace-pre-wrap text-[#b8b8b8]">
          {q.text}
        </div>
      ))}
      {actions && (
        <div className="flex items-center gap-2 large-text:flex-wrap large-text:justify-end">
          <button type="button" disabled={busy} onClick={() => onAside(actions.aside)} className="flex h-9 scaled-text:h-auto scaled-text:min-h-9 scaled-text:py-1 items-center gap-1.5 rounded-[8px] px-2.5 ui-text-13 text-muted disabled:opacity-40">
            <MessageSquareDashed size={14} /> Ask aside
          </button>
          <button type="button" disabled={busy} onClick={() => onSendNow(actions.params)} className="flex h-9 scaled-text:h-auto scaled-text:min-h-9 scaled-text:py-1 items-center gap-1.5 rounded-[8px] border border-border-strong bg-raised px-2.5 ui-text-13 disabled:opacity-40">
            <CornerDownLeft size={14} /> {actions.sendNow}
          </button>
        </div>
      )}
    </section>
  );
}

/** A side question and its answer (X49): not added to the session. */
function AsideSheet({ aside, onRequeue, onClose }: { aside: Aside; onRequeue: () => void; onClose: () => void }) {
  return (
    <Sheet label="Aside" onClose={onClose}>
      <div className="scroll flex flex-col gap-3 px-4 pb-2">
        <div className="flex items-center gap-2 chrome-text-13 large-text:flex-wrap">
          <MessageSquareDashed size={15} className="text-accent" />
          <span className="font-medium">Aside</span>
          <span className="text-muted">Not added to the session · can't run tools</span>
        </div>
        <div className="ui-text-14.5">{aside.question}</div>
        {aside.answer ? (
          <>
            <Markdown text={aside.answer.text} />
            <span className="font-mono ui-text-12 text-faint">{asideFooter(aside.answer)}</span>
          </>
        ) : aside.error ? (
          <span className="ui-text-13.5 text-error">{aside.error}</span>
        ) : (
          <span className="flex items-center gap-2 ui-text-13.5 text-muted">
            <Loader2 size={14} className="animate-spin text-accent" /> Answering from the conversation
          </span>
        )}
        <div className="grid grid-cols-2 gap-2 large-text:grid-cols-1">
          <Btn tone="ghost" onClick={onRequeue}>
            Queue for Claude
          </Btn>
          <Btn onClick={onClose}>Close</Btn>
        </div>
      </div>
    </Sheet>
  );
}

/** A message or an answer held for a session whose member is away (X73):
 * when it goes, and Take back while it is not being sent. */
function HeldLine({ host, terminal, what, onTakeBack }: { host: string; terminal: number; what: What; onTakeBack: (params: Record<string, unknown>) => void }) {
  const held = useHeldLine(host, terminal, what);
  const params = useHeld((s) => s.held[heldKey(host, terminal, what)]?.params);
  if (!held) return null;
  return (
    <div role="status" className="flex items-center gap-3 border-t border-border bg-panel px-4 py-2 ui-text-13 text-muted large-text:flex-wrap">
      <Loader2 size={14} className="flex-none animate-spin text-accent" />
      <span className="min-w-0 flex-1 leading-snug">
        {held.line}
        {what === "message" && typeof params?.text === "string" && <span className="one-line mt-0.5 block truncate text-faint">“{params.text}”</span>}
      </span>
      <button
        type="button"
        disabled={held.sending}
        onClick={() => {
          const h = cancelHeld(host, terminal, what);
          if (h) onTakeBack(h.params);
        }}
        className="h-8 scaled-text:h-auto scaled-text:min-h-8 scaled-text:py-0.5 flex-none rounded-[8px] border border-border-strong px-2.5 ui-text-13 text-fg disabled:opacity-40"
      >
        Take back
      </button>
    </div>
  );
}

/** A held answer the central host then refused for good, with why (X73):
 * the ask, if still open, can be answered again. */
function FailedAnswer({ host, terminal }: { host: string; terminal: number }) {
  const key = heldKey(host, terminal, "answer");
  const failed = useHeld((s) => s.failed[key]);
  if (!failed) return null;
  return (
    <button type="button" role="alert" aria-label={`${failed.line} Dismiss`} onClick={() => dismissFailed(key)} className="border-t border-border bg-panel px-4 py-2 text-left ui-text-13 leading-snug text-error">
      {failed.line}
    </button>
  );
}

function Composer({ host, terminal, running }: { host: string; terminal: number; running: boolean }) {
  const [text, setTextState] = useState(() => chatDraft(host, terminal));
  const [error, setError] = useState<string | null>(null);
  const setText = (t: string) => {
    setTextState(t);
    saveChatDraft(host, terminal, t);
  };
  const attached = useAttachedImages(setError);
  const key = heldKey(host, terminal, "message");
  const held = useHeld((s) => !!s.held[key]);
  const failed = useHeld((s) => s.failed[key]);
  // A held message the central host then refused for good comes back to
  // the box, with why (X73).
  useEffect(() => {
    if (!failed) return;
    dismissFailed(key);
    setError(failed.line);
    const back = restoredMessage(failed.params);
    attached.restore(back.images);
    setTextState((cur) => {
      const { text } = givenBack({ text: cur, images: [] }, back);
      saveChatDraft(host, terminal, text);
      return text;
    });
  }, [failed]); // eslint-disable-line react-hooks/exhaustive-deps
  const message = chatMessage(text, attached.images);
  const send = async () => {
    if (!message || held) return;
    setText("");
    attached.clear();
    setError(null);
    try {
      await sendFor(host, terminal, M.chatSend, { id: terminal, ...message }, "message");
    } catch (e) {
      // Typed and picked meanwhile stays, after the message.
      setTextState((cur) => {
        const { text } = givenBack({ text: cur, images: [] }, message);
        saveChatDraft(host, terminal, text);
        return text;
      });
      attached.restore(message.images);
      setError(errorText(e));
    }
  };
  return (
    <>
      <HeldLine host={host} terminal={terminal} what="message" onTakeBack={(params) => {
          const back = restoredMessage(params);
          setText(givenBack({ text, images: [] }, back).text);
          attached.restore(back.images);
        }}
      />
      {error && (
        <p role="alert" className="m-0 border-t border-border bg-panel px-4 py-2 ui-text-13 leading-snug text-error">
          {error}
        </p>
      )}
      <div className="border-t border-border">
      <ImageStrip images={attached.images} onRemove={attached.remove} />
      <div className="flex items-end gap-2 px-3 pt-2 pb-1 large-text:flex-wrap">
        <AttachButton onPicked={(files) => void attached.add(files)} />
        <textarea rows={1} value={text} onChange={(e) => setText(e.target.value)} placeholder={running ? "Queue a message…" : "Message Claude…"} className="max-h-32 min-h-10 flex-1 resize-none rounded-[20px] border border-border-strong bg-panel px-3.5 py-2 ui-text-15 outline-none large-text:-order-1 large-text:basis-full large-text:!min-h-[calc(2.9em+18px)] large-text:max-h-[40vh]" />
        {running && !message ? (
          <button type="button" aria-label="Stop" onClick={() => void rpc(host, M.chatInterrupt, { id: terminal }).catch(console.error)} className="flex h-10 w-10 flex-none items-center justify-center rounded-full bg-raised large-text:ml-auto">
            <Square size={14} fill="currentColor" />
          </button>
        ) : (
          <button type="button" aria-label="Send" disabled={!message || held} onClick={() => void send()} className="flex h-10 w-10 flex-none items-center justify-center rounded-full bg-fg text-bg disabled:opacity-30 large-text:ml-auto">
            <ArrowUp size={18} />
          </button>
        )}
      </div>
      </div>
    </>
  );
}

function Ring({ percent }: { percent: number }) {
  const c = 2 * Math.PI * 7;
  return (
    <svg width="18" height="18" viewBox="0 0 18 18" aria-hidden="true">
      <circle cx="9" cy="9" r="7" fill="none" stroke="var(--color-border-strong)" strokeWidth="2.5" />
      <circle cx="9" cy="9" r="7" fill="none" stroke={percent > 80 ? STATE_COLOR.blocked : STATE_COLOR.working} strokeWidth="2.5" strokeDasharray={`${(c * percent) / 100} ${c}`} transform="rotate(-90 9 9)" />
    </svg>
  );
}

export function ChatTab({ host, session }: { host: string; session: Session }) {
  const d = useApp((s) => s.data[host]);
  const terminal = d ? sessionChat(d, session.id) : null;
  if (terminal === null) return <div className="p-6 ui-text-14 text-muted">This session has no agent conversation. Its terminal is in the Terminal tab.</div>;
  return <ChatView host={host} terminal={terminal} cwd={session.path} from={{ kind: "session", host, id: session.id, tab: "chat" }} />;
}

/** A chat terminal's conversation; `from` is the screen a plan sheet opens over. */
export function ChatView({ host, terminal, cwd, from }: { host: string; terminal: number; cwd: string; from: Screen }) {
  const key = chatKey(host, terminal);
  const review = reviewScreen(from);
  // On screen, its items load, and load again should they go (X81).
  const { st, error: loadError } = useOpenChat(host, terminal);
  const hostLabel = useApp((s) => s.hosts[host]?.label ?? host);
  const [picker, setPicker] = useState<"model" | "mode" | null>(null);
  // The subagent whose sheet is open, by its key (X42), or the list of them.
  const [agentOpen, setAgentOpen] = useState<string | null>(null);
  const [agentsOpen, setAgentsOpen] = useState(false);
  // Ask aside (X49): the queued message Claude is asked to give back, then the aside.
  const [unqueuing, setUnqueuing] = useState<QueuedMessage | null>(null);
  const [aside, setAside] = useState<Aside | null>(null);
  const [queueNote, setQueueNote] = useState<string | null>(null);
  useEffect(() => {
    if (!unqueuing || !st) return;
    const step = asideStep(st, unqueuing);
    if (step.kind === "wait") return;
    setUnqueuing(null);
    if (step.kind === "note") {
      setQueueNote(step.text);
      return;
    }
    const question = step.question;
    setAside({ question });
    rpc<AsideAnswer>(host, M.chatAside, { id: terminal, text: question }).then(
      (answer) => setAside((cur) => asideSettled(cur, question, { answer })),
      (e) => setAside((cur) => asideSettled(cur, question, { error: String(e?.message ?? e) })),
    );
  }, [st, unqueuing]); // eslint-disable-line react-hooks/exhaustive-deps
  const scroller = useRef<HTMLDivElement>(null);
  const blocks = st ? chatBlocks(st.items, "collapsed") : [];
  // Follow the conversation's end as it grows.
  useLayoutEffect(() => {
    const el = scroller.current;
    if (el) el.scrollTop = el.scrollHeight;
  }, [blocks.length, st?.items[st.items.length - 1]?.text.length, st?.queued.length]);

  if (!st && loadError !== null)
    return (
      <div role="alert" className="p-6 ui-text-14 text-muted">
        This conversation could not be loaded.
        <div className="mt-1 ui-text-13 break-words">{loadError}</div>
      </div>
    );
  if (!st) return <div className="p-6 ui-text-14 text-muted">Loading the conversation…</div>;
  const leftOut = leftOutLine(st.left_out, 0);
  const ask = st.pending[0];
  const agents = { id: terminal, st };
  const footer = chatFooter(st);
  const settings = (patch: object) => void rpc(host, M.chatSettings, { id: terminal, ...patch }).catch(console.error);
  // The efforts of the chat's model, as its Claude lists them (X105).
  const efforts = agentEfforts("claude", st?.models, st?.model);

  return (
    <div className="flex h-full flex-col large-text:overflow-y-auto large-text:[&>*]:shrink-0">
      <main ref={scroller} className="scroll flex min-h-0 flex-1 flex-col gap-2 px-4 py-3 large-text:min-h-[40%]">
        {leftOut && <div className="self-center text-center ui-text-12.5 text-muted">{leftOut}</div>}
        {blocks.map((b) => (
          <ChatBlockView key={blockKey(b)} block={b} cwd={cwd} agents={agents} onAgent={setAgentOpen} />
        ))}
        {/* Messages Claude has not read yet (X49). */}
        {st.queued.length > 0 && (
          <QueuedView
            st={st}
            busy={!!unqueuing}
            onSendNow={(params) => void rpc(host, M.chatSendNow, { id: terminal, ...params }).catch(console.error)}
            onAside={(last) => {
              setQueueNote(null);
              setUnqueuing(last);
              rpc(host, M.chatUnqueue, { id: terminal, message: last.id }).catch((e) => {
                setUnqueuing(null);
                setQueueNote(String(e?.message ?? e));
              });
            }}
          />
        )}
        {queueNote && <div className="self-end ui-text-12.5 text-muted">{queueNote}</div>}
        {st.status === "working" && !ask && <div className="ui-text-13 text-muted italic">Working…</div>}
        {waitingForLogin(st.status, hostLabel) && <div className="ui-text-13 text-muted">{waitingForLogin(st.status, hostLabel)}</div>}
      </main>
      <AgentsStrip
        st={st}
        chat={key}
        onAgents={() => setAgentsOpen(true)}
        onRetry={() => {
          const text = stripRetry(st);
          if (text) void sendFor(host, terminal, M.chatSend, { id: terminal, text, images: [] }, "message").catch((e) => setQueueNote(errorText(e)));
        }}
        onReview={review ? () => showScreen(review) : undefined}
      />
      {ask && <HeldLine host={host} terminal={terminal} what="answer" onTakeBack={() => {}} />}
      <FailedAnswer host={host} terminal={terminal} />
      {ask &&
        (ask.tool === "ExitPlanMode" ? (
          <section className="flex items-center gap-3 border-t border-[rgba(242,201,76,0.28)] bg-panel px-4 py-3 large-text:flex-wrap">
            <ListChecks size={17} className="text-blocked" />
            <span className="flex-1 ui-text-14.5 font-medium">Claude has a plan</span>
            <Btn tone="primary" onClick={() => showScreen({ kind: "plan", host, terminal, ask: ask.id, from })}>
              Review plan
            </Btn>
          </section>
        ) : ask.tool === "AskUserQuestion" ? (
          <DockedQuestion key={ask.id} host={host} terminal={terminal} ask={ask} />
        ) : (
          <DockedAsk key={ask.id} host={host} terminal={terminal} ask={ask} asker={askerName(ask, st.subagents ?? [])} />
        ))}
      {!ask && <Composer host={host} terminal={terminal} running={turnRunning(st.status)} />}
      <footer className="flex items-center gap-2 px-3 py-1.5 ui-text-12.5 text-muted large-text:flex-wrap" style={{ paddingBottom: "max(var(--safe-bottom), 8px)" }}>
        {footer.context !== null && (
          <span className="flex items-center gap-1">
            <Ring percent={footer.context} />
            {footer.context}%
          </span>
        )}
        {footer.cost && <span>{footer.cost}</span>}
        <span className="flex-1" />
        <button type="button" onClick={() => setPicker("model")} className="h-8 scaled-text:h-auto scaled-text:min-h-8 scaled-text:py-0.5 rounded-full border border-border-strong px-2.5">
          {footer.model}
        </button>
        <button type="button" onClick={() => setPicker("mode")} className="h-8 scaled-text:h-auto scaled-text:min-h-8 scaled-text:py-0.5 rounded-full border border-border-strong px-2.5">
          {footer.mode}
        </button>
      </footer>
      {aside && (
        <AsideSheet
          aside={aside}
          onRequeue={() => {
            void sendFor(host, terminal, M.chatSend, { id: terminal, text: aside.question, images: [] }, "message").catch((e) => setQueueNote(errorText(e)));
            setAside(null);
          }}
          onClose={() => setAside(null)}
        />
      )}
      {agentsOpen && !agentOpen && (
        <Sheet label="Agents" onClose={() => setAgentsOpen(false)}>
          <AgentsList chat={agents} onOpen={setAgentOpen} />
        </Sheet>
      )}
      {agentOpen && (
        <Sheet label="Agent" onClose={() => setAgentOpen(null)}>
          <AgentDetail chat={agents} agent={agentOpen} onStop={(r) => void rpc(host, M.chatStopAgent, { id: terminal, agent: r.agent.id }).catch(console.error)} />
        </Sheet>
      )}
      {picker && (
        <Sheet label={picker === "model" ? "Model" : "Mode"} onClose={() => setPicker(null)}>
          <div className="scroll flex flex-col px-2 pb-2">
            {picker === "model" && (
              <ModelChoices
                models={st.models}
                current={st.model}
                onPick={(id) => {
                  settings(chatModelPatch(st.models, id, st.effort ?? null));
                  setPicker(null);
                }}
              />
            )}
            {(picker === "model" ? [] : CLAUDE_MODES.map((m) => ({ id: m.id, label: m.label, patch: { mode: m.id } }))).map((o) => (
              <button
                key={o.id}
                type="button"
                onClick={() => {
                  settings(o.patch);
                  setPicker(null);
                }}
                className={cx("flex min-h-12 items-center rounded-[10px] px-3 text-left ui-text-15", st.mode === o.id && "text-accent")}
              >
                {o.label}
              </button>
            ))}
            {picker === "model" && efforts.length > 0 && (
              <>
                <div className="eyebrow px-3 pt-2">Effort</div>
                {efforts.map((e) => (
                  <button key={e.id} type="button" onClick={() => (settings({ effort: e.id }), setPicker(null))} className={cx("flex min-h-11 items-center rounded-[10px] px-3 text-left ui-text-15", st.effort === e.id && "text-accent")}>
                    {e.label}
                  </button>
                ))}
              </>
            )}
          </div>
        </Sheet>
      )}
    </div>
  );
}
