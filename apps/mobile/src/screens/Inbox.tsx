// Inbox (X40): every ask waiting for the user across hosts, answerable in
// place.

import { useEffect, useState } from "react";
import { KeyRound, ListChecks, MessageCircleQuestion, Server, SquareTerminal, Terminal, Wrench } from "lucide-react";
import { openUrl } from "@tauri-apps/plugin-opener";
import { planOf } from "@desktop/lib/chat";
import { dismissSignIn, openFromChannel, showScreen, useApp, useShownWorkspace } from "../lib/app";
import { signInCard, signInKey, type SignIn } from "../lib/signIns";
import { answerAsk, answerPlan, answerRead, answerSetup } from "../lib/answers";
import { ageText, askHeadline, planBlurb, readMessage } from "../lib/cards";
import { type DigestCard, type HostChannels, type InboxCard, buildInbox, cardChat, digestCards, summaryLine } from "../lib/inbox";
import { errorText, useBusy } from "../lib/busy";
import { loadDigest, useChannelData } from "../lib/channelData";
import { answerBoardAsk, useTeamData } from "../lib/teamData";
import { useNow } from "../lib/now";
import { AgentIcon, Btn, Moon, StateGlyph, Title } from "../components/ui";
import { Sheet } from "../components/Sheet";
import { AskDetail, AskerLine } from "../components/chat";
import { Markdown } from "../components/Markdown";
import { AskActions, POST_ICON, PostActions } from "../components/PostActions";
import { useLayout } from "../lib/layout";
import { WorkspacePill } from "../components/WorkspacePill";


/** Each host's channels with the posts read of them. */
function useHostChannels(): Record<string, HostChannels> {
  const rows = useChannelData((s) => s.rows);
  const waiting = useChannelData((s) => s.waiting);
  return Object.fromEntries(Object.entries(rows).map(([h, list]) => [h, { rows: list ?? [], posts: Object.fromEntries((list ?? []).map((r) => [r.id, waiting[`${h}:${r.id}`] ?? []])) }]));
}

export function useInbox() {
  const hosts = useApp((s) => s.hosts);
  const data = useApp((s) => s.data);
  const team = useTeamData((s) => s.team);
  const boardAsks = useTeamData((s) => s.boardAsks);
  const teams = Object.fromEntries(Object.keys(team).map((h) => [h, { team: team[h], boardAsks: boardAsks[h] ?? [] }]));
  return buildInbox(hosts, data, useShownWorkspace(), teams, useHostChannels());
}

function Meta({ card }: { card: InboxCard }) {
  return (
    <div className="flex items-center gap-1.5 ui-text-12.5 text-muted large-text:flex-wrap">
      <AgentIcon agent={card.agent} size={13} />
      {card.project && (
        <>
          <span>{card.project}</span>
          <span className="text-faint">·</span>
        </>
      )}
      {card.remote && <Server size={12} />}
      <span>{card.hostLabel}</span>
    </div>
  );
}

function PermissionCard({ card, now }: { card: InboxCard; now: number }) {
  const ask = card.ask!;
  const { busy, error, run } = useBusy();
  const answer = (d: "allow" | "always" | "deny") => run(() => answerAsk(card.host, card.terminal, ask.id, d));
  return (
    <div className="flex flex-col gap-3 rounded-[14px] border border-[rgba(242,201,76,0.28)] bg-panel p-3.5">
      <div className="flex items-center gap-2 large-text:flex-wrap">
        <StateGlyph state="blocked" />
        <button type="button" onClick={() => showScreen(cardChat(card))} className="min-w-0 flex-1 truncate text-left ui-text-15 font-medium">
          {card.title}
        </button>
        <span className="ui-text-12 text-faint large-text:basis-full">{ageText(card.askedAt, now)}</span>
      </div>
      <Meta card={card} />
      <div className="flex flex-col gap-1.5 rounded-[10px] bg-raised px-3 py-2.5">
        {card.asker && <AskerLine name={card.asker} />}
        <div className="flex items-center gap-[7px] ui-text-13 font-medium">
          <SquareTerminal size={14} className="text-blocked" />
          {askHeadline(ask.tool)}
        </div>
        {card.command && <code className="font-mono ui-text-12.5 break-all whitespace-pre-wrap">{card.command}</code>}
        <AskDetail ask={ask} />
        {ask.reason && <span className="ui-text-12.5 text-muted">{ask.reason}</span>}
      </div>
      <div className="grid grid-cols-3 gap-2 large-text:grid-cols-1">
        <Btn tone="primary" disabled={busy} onClick={() => void answer("allow")}>
          Allow
        </Btn>
        <Btn disabled={busy || !ask.can_always} onClick={() => void answer("always")}>
          Always
        </Btn>
        <Btn tone="ghost" disabled={busy} onClick={() => void answer("deny")}>
          Deny
        </Btn>
      </div>
      {error && <span role="alert" className="ui-text-12.5 text-error">{error}</span>}
    </div>
  );
}

function PlanCard({ card, now }: { card: InboxCard; now: number }) {
  const ask = card.ask!;
  const plan = planOf(ask);
  const { busy, error, run } = useBusy();
  return (
    <div className="flex flex-col gap-2.5 rounded-[14px] border border-border-strong bg-panel p-3.5">
      <div className="flex items-center gap-2 large-text:flex-wrap">
        <ListChecks size={16} className="text-blocked" />
        <span className="min-w-0 flex-1 ui-text-15 font-medium">Claude has a plan</span>
        <span className="ui-text-12 text-faint large-text:basis-full">{ageText(card.askedAt, now)}</span>
      </div>
      <div className="ui-text-13.5 leading-[1.45] text-muted">
        <span className="text-fg">{ask.summary || "Plan"}</span>
        {plan && ` — ${planBlurb(plan.plan)}`}
      </div>
      <Meta card={card} />
      <div className="grid grid-cols-2 gap-2 large-text:grid-cols-1">
        <Btn tone="primary" onClick={() => showScreen({ kind: "plan", host: card.host, terminal: card.terminal, ask: ask.id })}>
          Review plan
        </Btn>
        <Btn disabled={busy} onClick={() => void run(() => answerPlan(card.host, card.terminal, ask.id, "approve"))}>
          Approve, auto
        </Btn>
      </div>
      {error && <span role="alert" className="ui-text-12.5 text-error">{error}</span>}
    </div>
  );
}

function QuestionCard({ card, now }: { card: InboxCard; now: number }) {
  return (
    <button
      type="button"
      onClick={() => showScreen(cardChat(card))}
      className="flex flex-col gap-2.5 rounded-[14px] border border-border-strong bg-panel p-3.5 text-left"
    >
      <div className="flex items-center gap-2 large-text:flex-wrap">
        <MessageCircleQuestion size={16} className="text-blocked" />
        <span className="min-w-0 flex-1 ui-text-15 font-medium">Claude has a question</span>
        <span className="ui-text-12 text-faint large-text:basis-full">{ageText(card.askedAt, now)}</span>
      </div>
      <div className="ui-text-13.5 text-muted">
        In <span className="text-fg">{card.title}</span>. Open the chat to answer.
      </div>
      <Meta card={card} />
    </button>
  );
}

function ReadCard({ card, now }: { card: InboxCard; now: number }) {
  const req = card.read!;
  const { busy, run } = useBusy();
  const [preview, setPreview] = useState(false);
  const message = readMessage(req, card.title);
  return (
    <div className="flex flex-col gap-2.5 rounded-[14px] border border-border-strong bg-panel p-3.5">
      <div className="flex items-center gap-2 large-text:flex-wrap">
        <Terminal size={16} className="text-blocked" />
        <span className="min-w-0 flex-1 ui-text-15 font-medium">Let Claude read a terminal?</span>
        <span className="ui-text-12 text-faint large-text:basis-full">{ageText(card.askedAt, now)}</span>
      </div>
      <div className="ui-text-13.5 leading-[1.45] text-muted">{message}</div>
      <div className="grid grid-cols-2 gap-2 large-text:grid-cols-1">
        <Btn onClick={() => setPreview(true)}>Preview output</Btn>
        <Btn tone="ghost" disabled={busy} onClick={() => void run(() => answerRead(card.host, req.request_id, false))}>
          Deny
        </Btn>
      </div>
      {preview && (
        <Sheet label="Terminal output" onClose={() => setPreview(false)}>
          <div className="flex min-h-0 flex-col gap-3 px-4 pt-1">
            <div className="ui-text-13.5 leading-[1.45] text-muted">{message}</div>
            <pre className="selectable scroll m-0 max-h-[50vh] rounded-[10px] bg-bg p-3 font-mono ui-text-12 leading-[1.45] whitespace-pre-wrap">{req.text}</pre>
            <div className="grid grid-cols-2 gap-2 large-text:grid-cols-1">
              <Btn tone="ghost" disabled={busy} onClick={() => void run(async () => (await answerRead(card.host, req.request_id, false)) && setPreview(false))}>
                Deny
              </Btn>
              <Btn tone="primary" className="large-text:order-first" disabled={busy} onClick={() => void run(async () => (await answerRead(card.host, req.request_id, true)) && setPreview(false))}>
                Allow
              </Btn>
            </div>
          </div>
        </Sheet>
      )}
    </div>
  );
}

/** A sign-in a terminal or agent opened while the user was here (X75). */
function SignInCard({ signIn }: { signIn: SignIn }) {
  const card = signInCard(signIn.show);
  const key = signInKey(signIn);
  return (
    <div className="flex flex-col gap-2.5 rounded-[14px] border border-border-strong bg-panel p-3.5">
      <div className="flex items-center gap-2 large-text:flex-wrap">
        <KeyRound size={16} className="text-blocked" />
        <span className="min-w-0 flex-1 truncate ui-text-15 font-medium">Sign in</span>
        <span className="ui-text-12 text-faint large-text:basis-full">{card.site}</span>
      </div>
      <div className="ui-text-13.5 leading-[1.45] text-muted">{card.title}.{card.mac && " This sign-in has to finish on a Mac."}</div>
      {card.code && (
        <div className="flex items-center gap-2">
          <span className="selectable flex-1 rounded-[10px] bg-bg px-3 py-2 text-center font-mono ui-text-18 tracking-[0.12em]">{card.code}</span>
          <Btn tone="ghost" onClick={() => void navigator.clipboard.writeText(card.code ?? "").catch(console.error)}>
            Copy code
          </Btn>
        </div>
      )}
      <div className="grid grid-cols-2 gap-2 large-text:grid-cols-1">
        <Btn tone="ghost" onClick={() => dismissSignIn(key)}>
          Dismiss
        </Btn>
        <Btn tone="primary" className="large-text:order-first" disabled={card.mac} onClick={() => void openUrl(signIn.show.url).then(() => dismissSignIn(key), console.error)}>
          Open
        </Btn>
      </div>
    </div>
  );
}

/** A change to a task a teammate waits to make (X134). */
function BoardCard({ card, now }: { card: InboxCard; now: number }) {
  const ask = card.board!;
  const { busy, error, run } = useBusy();
  const answer = (allow: boolean, always = false) => void run(() => answerBoardAsk(card.host, ask.id, allow, always));
  return (
    <div className="flex flex-col gap-2.5 rounded-[14px] border border-border-strong bg-panel p-3.5">
      <button type="button" onClick={() => showScreen(cardChat(card))} className="flex items-center gap-2 text-left large-text:flex-wrap">
        <span className="min-w-0 flex-1 truncate ui-text-15 font-medium">{ask.title}</span>
        <span className="ui-text-12 text-faint large-text:basis-full">{ageText(card.askedAt, now)}</span>
      </button>
      <div className="ui-text-13.5 leading-[1.45] text-muted">
        <span className="text-fg">{card.title}</span> asks{ask.detail ? `. ${ask.detail}` : "."}
      </div>
      {error && <span className="ui-text-12.5 text-error">{error}</span>}
      <div className="grid grid-cols-3 gap-2 large-text:grid-cols-1">
        <Btn tone="primary" disabled={busy} onClick={() => answer(true)}>
          Allow
        </Btn>
        <Btn disabled={busy} onClick={() => answer(true, true)}>
          Always
        </Btn>
        <Btn tone="ghost" disabled={busy} onClick={() => answer(false)}>
          Deny
        </Btn>
      </div>
    </div>
  );
}

function SetupCard({ card }: { card: InboxCard }) {
  const setup = card.setup!;
  const { busy, error, run } = useBusy();
  return (
    <div className="flex flex-col gap-2.5 rounded-[14px] border border-border-strong bg-panel p-3.5">
      <div className="flex items-center gap-2 large-text:flex-wrap">
        <Wrench size={16} className="text-blocked" />
        <span className="min-w-0 flex-1 truncate ui-text-15 font-medium">Run setup?</span>
        <span className="ui-text-12 text-faint large-text:basis-full">{card.hostLabel}</span>
      </div>
      <div className="ui-text-13.5 leading-[1.45] text-muted">
        <span className="text-fg">{card.title}</span>. {setup.message}
      </div>
      <pre className="selectable m-0 rounded-[10px] bg-bg px-3 py-2.5 font-mono ui-text-12.5 break-all whitespace-pre-wrap">{setup.command}</pre>
      {error && <span className="ui-text-12.5 text-error">{error}</span>}
      <div className="grid grid-cols-2 gap-2 large-text:grid-cols-1">
        <Btn tone="ghost" disabled={busy} onClick={() => void run(() => answerSetup(card.host, card.hostLabel, setup.copy, setup.command, false))}>
          Skip
        </Btn>
        <Btn tone="primary" className="large-text:order-first" disabled={busy} onClick={() => void run(() => answerSetup(card.host, card.hostLabel, setup.copy, setup.command, true))}>
          Run setup
        </Btn>
      </div>
    </div>
  );
}

/** What a channel waits for: a post to answer or decide, or what one of its sessions asks to use (X147). */
function ChannelCard({ card, now }: { card: InboxCard; now: number }) {
  const c = card.channel!;
  const ask = card.ask;
  const [error, setError] = useState<string | null>(null);
  return (
    <article aria-label={`${c.type} by ${c.who} in #${c.slug}`} className="flex flex-col gap-2.5 rounded-[14px] border border-border-strong bg-panel p-3.5">
      <div className="flex items-center gap-2 ui-text-13 text-muted large-text:flex-wrap">
        <span className="flex flex-none items-center gap-1">
          {POST_ICON[c.post?.kind ?? "blocker"]}
          {c.type}
        </span>
        <button type="button" onClick={() => showScreen({ kind: "channel", host: card.host, id: c.id })} className="-my-3 flex min-h-11 min-w-0 flex-1 items-center text-left ui-text-15 font-medium text-fg">
          <span className="truncate">#{c.slug}</span>
        </button>
        <span className="flex-none ui-text-12 text-faint large-text:basis-full">{ageText(card.askedAt, now)}</span>
      </div>
      {c.post && (
        <>
          <span className="ui-text-13 font-semibold">{c.who}</span>
          <Markdown text={c.post.text} />
          <PostActions host={card.host} p={c.post} archived={false} run={(what) => void what.then(() => setError(null), (e) => setError(errorText(e)))} />
        </>
      )}
      {ask && (
        <>
          <span className="ui-text-14">
            <span className="font-semibold">{c.who}</span> awaits your approval
          </span>
          <AskActions host={card.host} terminal={card.terminal} ask={ask} onOpen={() => (card.session ? openFromChannel(card.host, card.session.id, { kind: "channel", host: card.host, id: c.id }) : showScreen(cardChat(card)))} />
        </>
      )}
      {error && (
        <span role="alert" className="ui-text-12.5 text-error">
          {error}
        </span>
      )}
    </article>
  );
}

function Digest({ d }: { d: DigestCard }) {
  return (
    <section aria-label={d.title} className="flex flex-col gap-1 rounded-[14px] border border-border bg-panel p-3.5">
      <div className="flex items-baseline ui-text-15 font-medium large-text:flex-col">
        <span className="flex-1">{d.title}</span>
        <span className="ui-text-12 font-normal text-faint">{new Date(d.at).toLocaleTimeString([], { hour: "numeric", minute: "2-digit" })}</span>
      </div>
      {d.lines.map((l) => (
        <button key={l.where} type="button" disabled={!l.channel} onClick={() => l.channel && showScreen({ kind: "channel", host: d.host, id: l.channel })} className="flex min-h-11 flex-col justify-center text-left">
          <span className="ui-text-13 text-muted">{l.where}</span>
          <span className="ui-text-14">{l.text}</span>
        </button>
      ))}
      {d.spend && <span className="pt-1 ui-text-13 text-muted">{d.spend}</span>}
    </section>
  );
}

/** The digests to show, read when the Inbox opens and again each hour it stays open: one is made at 8:00. */
function useDigests(now: number): DigestCard[] {
  const hosts = useApp((s) => s.hosts);
  const data = useApp((s) => s.data);
  const channels = useHostChannels();
  const digests = useChannelData((s) => s.digests);
  const where = Object.values(hosts).flatMap((h) => (h.status === "connected" && channels[h.id]?.rows.length ? (data[h.id]?.workspaces ?? []).map((w) => [h.id, w.id]) : []));
  const key = JSON.stringify([where, new Date(now).getHours()]);
  useEffect(() => {
    for (const [host, workspace] of where) void loadDigest(host, workspace);
  }, [key]);
  return digestCards(hosts, data, useShownWorkspace(), channels, digests, now);
}

export function InboxScreen() {
  const inbox = useInbox();
  const now = useNow();
  const digests = useDigests(now);
  const signIns = useApp((s) => s.signIns);
  // Beside the sidebar, the sidebar's pill picks the workspace (X126).
  const pill = useLayout().kind === "phone";
  return (
    <div className="scroll h-full">
      <Title icon={<Moon size={28} />} right={pill && <WorkspacePill />} below={<div className="ui-text-13 text-muted">{summaryLine(inbox)}</div>}>
        Inbox
      </Title>
      <div className="flex flex-col gap-2.5 px-4 pt-[18px] pb-6">
        {digests.map((d) => (
          <Digest key={d.key} d={d} />
        ))}
        {signIns.map((s) => (
          <SignInCard key={signInKey(s)} signIn={s} />
        ))}
        {inbox.needs.length > 0 ? (
          <div className="flex items-center gap-2 ui-text-12 font-semibold tracking-[0.08em] text-blocked uppercase">
            Needs you <span className="rounded-[9px] bg-[rgba(242,201,76,0.14)] px-[7px] py-px tracking-normal">{inbox.needs.length}</span>
          </div>
        ) : (
          <div className="rounded-[14px] border border-border bg-panel p-4 ui-text-14 text-muted">Nothing needs you.</div>
        )}
        {inbox.needs.map((c) =>
          c.kind === "channel" ? (
            <ChannelCard key={c.key} card={c} now={now} />
          ) : c.kind === "permission" ? (
            <PermissionCard key={c.key} card={c} now={now} />
          ) : c.kind === "plan" ? (
            <PlanCard key={c.key} card={c} now={now} />
          ) : c.kind === "question" ? (
            <QuestionCard key={c.key} card={c} now={now} />
          ) : c.kind === "setup" ? (
            <SetupCard key={c.key} card={c} />
          ) : c.kind === "board" ? (
            <BoardCard key={c.key} card={c} now={now} />
          ) : (
            <ReadCard key={c.key} card={c} now={now} />
          ),
        )}
      </div>
    </div>
  );
}
