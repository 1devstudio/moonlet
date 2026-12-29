// How a channel's posts look (X146), wherever one shows: in the feed, the
// Inbox and the panel.
import { ArrowLeftRight, CheckCheck, CircleCheck, MessageCircleQuestion, OctagonAlert } from "lucide-react";
import { type ReactNode, useState } from "react";
import { resolvePlanMode } from "../lib/agents";
import { fileSize } from "../lib/channelAttach";
import { answerAsked, answerPermission, answerPost, openAttachment } from "../lib/channelStore";
import { planAnswer, planApproveLabel, planOf } from "../lib/chat";
import { cx } from "../lib/cx";
import type { ChannelPermission, Post, PostKind, Teammate, WorkspaceColor } from "../lib/protocol";
import { selectSession, useStore } from "../lib/store";
import { Markdown, PermissionCard, QuestionCard } from "./AgentView";
import type { MenuItem } from "./Menu";
import { Button, inputCls } from "./ui";
import { WorkspaceMark } from "./WorkspaceSwitcher";

export const time = (at: number) => new Date(at).toLocaleTimeString([], { hour: "2-digit", minute: "2-digit" });

/** A post's type as text and icon, never colour alone; `edge` is the line beside what it says. */
export const KIND: Partial<Record<PostKind, { label: string; icon: ReactNode; edge?: string }>> = {
  ask: { label: "Ask", icon: <MessageCircleQuestion size={12} className="text-blocked" />, edge: "border-blocked" },
  handoff: { label: "Handoff", icon: <ArrowLeftRight size={12} className="text-[#6ea8fe]" /> },
  decision: { label: "Decision", icon: <CheckCheck size={12} className="text-done" />, edge: "border-done" },
  blocker: { label: "Blocker", icon: <OctagonAlert size={12} className="text-error" />, edge: "border-error" },
  done: { label: "Done", icon: <CircleCheck size={12} className="text-merged" /> },
};

/** `quiet` in grey: an Ask or a Blocker that is not put to the user. */
export function PostType({ kind, quiet, className }: { kind: PostKind; quiet?: boolean; className?: string }) {
  const k = KIND[kind];
  if (!k) return null;
  return (
    <span className={cx("inline-flex h-5 shrink-0 items-center gap-1 rounded border border-border-strong px-1.5 ui-text-11 font-medium", quiet ? "text-muted [&>svg]:text-faint" : "text-fg", className)}>
      {k.icon}
      {k.label}
    </span>
  );
}

/** Who posted, as their mark, name and role; a teammate let go keeps only a name. */
export interface Poster {
  name: string;
  role?: string;
  color?: WorkspaceColor;
}

export const posterOf = (team: readonly Teammate[], id: string): Poster => team.find((t) => t.id === id) ?? { name: "A former teammate" };

export function Mark({ who, size }: { who: Poster; size: number }) {
  return who.color ? <WorkspaceMark name={who.name} color={who.color} size={size} /> : null;
}

/** A teammate's post: the mark, name, role, type, whom it is `to` and time over what it says; `quiet` as in `PostType`. */
export function PostFrame({ who, kind, quiet, to, at, end, label, children }: { who: Poster; kind: PostKind; quiet?: boolean; to?: string | null; at?: number; end?: ReactNode; label: string; children: ReactNode }) {
  const edge = KIND[kind]?.edge && (quiet ? "border-border-strong" : KIND[kind]?.edge);
  return (
    <article aria-label={label} className="flex flex-col gap-1.5">
      <div className="flex min-w-0 items-center gap-2 ui-text-12.5">
        <Mark who={who} size={18} />
        <span className="truncate font-semibold text-fg">{who.name}</span>
        {who.role && <span className="min-w-0 truncate ui-text-11.5 text-faint">{who.role}</span>}
        <PostType kind={kind} quiet={quiet} />
        {to && <span className="min-w-0 truncate ui-text-11.5 text-muted">{to}</span>}
        <span className="ml-auto flex shrink-0 items-center gap-2 ui-text-11.5 text-faint">
          {end}
          {at !== undefined && time(at)}
        </span>
      </div>
      <div className={cx("flex min-w-0 flex-col gap-2", edge ? cx("ml-2 border-l-2 pl-3", edge) : "pl-[26px]")}>{children}</div>
    </article>
  );
}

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

/** A Blocker for what a channel's session, or a teammate's chat in the channel, asks, answered in the chat that asks. */
export function ChannelAsk({ host, p, team, onOpen }: { host: string; p: ChannelPermission; team: readonly Teammate[]; /** Opens the session of a teammate's chat in the channel, where that shows. */ onOpen?: (teammate: string) => void }) {
  const who: Poster = p.teammate ? posterOf(team, p.teammate) : { name: "Your session" };
  const question = p.ask.tool === "AskUserQuestion";
  const plan = planOf(p.ask)?.plan;
  return (
    <PostFrame
      who={who}
      kind="blocker"
      at={p.ask.asked_at ?? undefined}
      label={`Blocker from ${who.name}`}
      end={
        (p.session || (onOpen && p.teammate)) && (
          <Button size="sm" variant="ghost" onClick={() => (p.session ? selectSession(host, p.session) : onOpen?.(p.teammate!))}>
            Open session
          </Button>
        )
      }
    >
      <div className="ui-text-14 text-fg">
        {p.task && `${p.task} · `}
        {p.session_name}: awaiting your {question ? "answer" : "approval"}
      </div>
      {question ? (
        <QuestionCard ask={p.ask} onAnswer={(decision, answers) => void answerAsked(host, p.terminal, p.ask.id, { decision, answers })} />
      ) : plan ? (
        <PlanAsk host={host} p={p} plan={plan} />
      ) : (
        <PermissionCard ask={p.ask} cwd="" approval onAnswer={(d) => void answerPermission(host, p.terminal, p.ask.id, d === "allow")} />
      )}
    </PostFrame>
  );
}

/** A plan of a teammate's chat in the channel: the whole of it, approved into a mode as in a chat, or sent back with feedback. */
function PlanAsk({ host, p, plan }: { host: string; p: ChannelPermission; plan: string }) {
  const mode = useStore((s) => resolvePlanMode(s.settings.planApproveMode));
  const [feedback, setFeedback] = useState("");
  const answer = (a: ReturnType<typeof planAnswer>) => a && void answerAsked(host, p.terminal, p.ask.id, a);
  return (
    <section aria-label="Plan" className="flex flex-col gap-2.5 rounded-[10px] border border-border bg-panel px-3.5 py-3">
      <div className="max-h-[420px] overflow-y-auto">
        <Markdown text={plan} />
      </div>
      <div className="flex flex-wrap gap-1.5 border-t border-border pt-2.5">
        <Button size="sm" variant="primary" onClick={() => answer(planAnswer("approve", "", mode))}>
          {planApproveLabel(mode)}
        </Button>
        <Button size="sm" onClick={() => answer(planAnswer("ask"))}>
          Approve, ask before edits
        </Button>
      </div>
      <form
        className="flex items-center gap-2"
        onSubmit={(e) => {
          e.preventDefault();
          answer(planAnswer("keepPlanning", feedback));
        }}
      >
        <input aria-label="Feedback on the plan" className={cx(inputCls, "min-w-0 flex-1")} value={feedback} placeholder="What to change" onChange={(e) => setFeedback(e.target.value)} />
        <Button size="sm" type="submit" disabled={!feedback.trim()}>
          Keep planning
        </Button>
      </form>
    </section>
  );
}

export type Answering = { post: string; text: string } | null;

/** An answer in the user's own words; one the daemon did not take stays. */
export function AnswerForm({ host, channel, answering, setAnswering }: { host: string; channel: string; answering: NonNullable<Answering>; setAnswering: (to: Answering | ((was: Answering) => Answering)) => void }) {
  const { post, text } = answering;
  return (
    <form
      className="flex items-center gap-2"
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

/** The teammates to pick for a channel, as New channel and Invite list them: the mark, the role or that it can't work in the projects, a check; the menu stays open. */
export function mateItems(team: readonly Teammate[], options: readonly { id: string; name: string; checked: boolean; why: string | null }[], onToggle: (id: string, on: boolean) => void): MenuItem[] {
  return options.map((t) => {
    const mate = team.find((x) => x.id === t.id);
    return {
      label: t.name,
      icon: <WorkspaceMark name={t.name} color={mate?.color ?? "blue"} size={18} />,
      aside: <span className="max-w-[60%] shrink-0 truncate ui-text-11.5 text-faint">{t.why ?? mate?.role}</span>,
      checked: t.checked,
      keepOpen: true,
      onSelect: () => onToggle(t.id, !t.checked),
    };
  });
}
