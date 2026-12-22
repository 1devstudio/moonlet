// What a channel's post asks of the user (X147), in its feed and in the Inbox.

import { type ReactNode, useState } from "react";
import { ArrowRightLeft, CheckCircle2, CircleAlert, Gavel, HelpCircle } from "lucide-react";
import { postActions } from "@desktop/lib/channelFeed";
import type { Post, PostKind } from "@desktop/lib/protocol";
import { answerPost, decidePost } from "../lib/answers";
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
  const acts = postActions(p, archived);
  return (
    <>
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
    </>
  );
}
