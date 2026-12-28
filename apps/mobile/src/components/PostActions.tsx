// What a channel's post asks of the user (X147), in its feed and in the Inbox.

import { type ReactNode, useState } from "react";
import { ArrowRightLeft, CheckCircle2, CircleAlert, Gavel, HelpCircle } from "lucide-react";
import { postActions } from "@desktop/lib/channelFeed";
import type { PermissionAsk, Post, PostKind } from "@desktop/lib/protocol";
import { answerAsk, answerPost, decidePost } from "../lib/answers";
import { useBusy } from "../lib/busy";
import { askLine } from "@desktop/lib/askText";
import { AskDetail } from "./chat";
import { Btn } from "./ui";

export const POST_ICON: Partial<Record<PostKind, ReactNode>> = {
  ask: <HelpCircle size={14} />,
  handoff: <ArrowRightLeft size={14} />,
  decision: <Gavel size={14} />,
  blocker: <CircleAlert size={14} />,
  done: <CheckCircle2 size={14} />,
};

/** Its options, an answer in words, and Approve or Reject. */
export function PostActions({ host, p, archived, run }: { host: string; p: Post; archived: boolean; run: (what: Promise<unknown>) => void }) {
  const [answer, setAnswer] = useState<string | null>(null);
  // A second tap before the first is taken would be refused, and say so.
  const [busy, setBusy] = useState(false);
  const go = (what: Promise<unknown>) => {
    setBusy(true);
    run(what.finally(() => setBusy(false)));
  };
  const acts = postActions(p, archived);
  return (
    <>
      {acts.options.map((o) => (
        <Btn key={o} className="!justify-start" disabled={busy} onClick={() => go(answerPost(host, p.channel, p.id, { option: o }))}>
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
            if (answer.trim() && !busy) go(answerPost(host, p.channel, p.id, { text: answer.trim() }).then(() => setAnswer(null)));
          }}
        >
          <input autoFocus aria-label="Answer" value={answer} onChange={(e) => setAnswer(e.target.value)} placeholder="Your answer" className="h-11 scaled-text:h-auto scaled-text:min-h-11 scaled-text:py-1 min-w-0 flex-1 rounded-[10px] border border-border-strong bg-bg px-3 ui-text-15 outline-none" />
          <Btn type="submit" tone="primary" disabled={busy || !answer.trim()}>
            Send
          </Btn>
        </form>
      )}
      {acts.decide && (
        <div className="grid grid-cols-2 gap-2 large-text:grid-cols-1">
          <Btn tone="primary" disabled={busy} onClick={() => go(decidePost(host, p.channel, p.id, true))}>
            Approve
          </Btn>
          <Btn disabled={busy} onClick={() => go(decidePost(host, p.channel, p.id, false))}>Reject</Btn>
        </div>
      )}
    </>
  );
}

/** What one of a channel's sessions asks to use, to approve or reject. */
export function AskActions({ host, terminal, ask, onOpen }: { host: string; terminal: number; ask: PermissionAsk; /** Absent for a chat without a session. */ onOpen?: () => void }) {
  const { busy, error, run } = useBusy();
  const answer = (d: "allow" | "deny") => void run(() => answerAsk(host, terminal, ask.id, d));
  return (
    <>
      <code className="rounded-[10px] bg-raised px-3 py-2.5 font-mono ui-text-12.5 break-all whitespace-pre-wrap">{askLine(ask)}</code>
      <AskDetail ask={ask} />
      {ask.reason && <span className="ui-text-13 text-muted">{ask.reason}</span>}
      <div className="grid grid-cols-3 gap-2 large-text:grid-cols-1">
        <Btn tone="primary" disabled={busy} onClick={() => answer("allow")}>
          Approve
        </Btn>
        <Btn disabled={busy} onClick={() => answer("deny")}>
          Reject
        </Btn>
        {onOpen && (
          <Btn tone="ghost" className="!px-1" onClick={onOpen}>
            Open session
          </Btn>
        )}
      </div>
      {error && (
        <span role="alert" className="ui-text-12.5 text-error">
          {error}
        </span>
      )}
    </>
  );
}
