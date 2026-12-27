// The Inbox (X146): what waits for the user across the workspace's
// channels, with the 8:00 digest on top.

import { ChevronRight, FileText, Inbox } from "lucide-react";
import { useState } from "react";
import { askText } from "../lib/askText";
import { postActions } from "../lib/channelFeed";
import { digestLines, digestSpend, inboxGroups } from "../lib/channelInbox";
import { answerPermission, answerPost, channelsOf, decidePost, openChannel, openInbox, useChannels } from "../lib/channelStore";
import type { ChannelPermission, ChannelRow, Post, Teammate } from "../lib/protocol";
import { selectSession, useStore } from "../lib/store";
import { teamOf, useTeam } from "../lib/teamStore";
import { Markdown } from "./AgentView";
import { type Answering, AnswerForm, ChannelAsk, Mark, type Poster, posterOf, PostFiles, PostType, time } from "./ChannelPost";
import { NavRow } from "./Sidebar";
import { Button, Pane } from "./ui";
import { cx } from "../lib/cx";

const NO_ROWS: ChannelRow[] = [];

/** The workspace's channels and what waits in them. */
function useInbox(host: string, workspace: string) {
  const rows = useChannels((s) => channelsOf(s, host));
  const waiting = useChannels((s) => s.waiting);
  const projects = useStore((s) => s.projects[host]) ?? [];
  const mine = rows.filter((r) => r.workspace === workspace);
  const byId = Object.fromEntries(mine.map((r) => [r.id, waiting[`${host}:${r.id}`] ?? []]));
  return { rows: mine.length ? mine : NO_ROWS, ...inboxGroups(mine, byId, projects), projects };
}

/** The sidebar's Inbox row with how many items wait. */
export function InboxRow({ host, workspace }: { host: string; workspace: string }) {
  const { count } = useInbox(host, workspace);
  const active = useChannels((s) => s.inbox?.host === host && s.inbox.workspace === workspace);
  return <NavRow icon={<Inbox size={15} strokeWidth={1.75} />} label="Inbox" count={count} active={active} onClick={() => void openInbox(host, workspace)} />;
}

export function ChannelInbox({ host, workspace }: { host: string; workspace: string }) {
  const { rows, groups, projects } = useInbox(host, workspace);
  const digest = useChannels((s) => s.digests[`${host}:${workspace}`]);
  const team = useTeam((s) => teamOf(s, host));
  const lines = digest ? digestLines(digest, rows, projects) : [];
  const spend = digest ? digestSpend(digest, Date.now()) : null;
  return (
    <div className="flex h-full flex-col">
      <header data-tauri-drag-region="deep" aria-label="Inbox" className="drag flex h-ui-44 shrink-0 items-center gap-2.5 px-2">
        <h1 className="ui-text-14 font-semibold text-fg">Inbox</h1>
        <span className="truncate ui-text-12.5 text-muted">Decisions, approvals and blockers from all channels</span>
      </header>
      <Pane className="overflow-y-auto">
        <div className="mx-auto flex max-w-[768px] flex-col gap-5 px-7 pb-6 pt-5">
          {digest && (lines.length > 0 || spend) && (
            <section aria-label="Digest" className="rounded-xl border border-border bg-panel px-3.5 py-3">
              <div className="flex items-center gap-2.5">
                <FileText size={15} className="shrink-0 text-accent" />
                <div>
                  <div className="ui-text-12 text-accent">
                    {[new Date(digest.at).toDateString() === new Date().toDateString() && "Today", new Date(digest.at).toLocaleDateString([], { day: "numeric", month: "short" }), time(digest.at)].filter(Boolean).join(" · ")}
                  </div>
                  <h2 className="ui-text-13 font-semibold text-fg">Digest</h2>
                </div>
              </div>
              <ul className="flex flex-col gap-1 pt-3 ui-text-12.5">
                {lines.map((l, i) => (
                  <li key={i} className="grid grid-cols-[minmax(0,192px)_1fr] gap-2">
                    {l.channel ? (
                      <button className="truncate text-left text-muted hover:text-fg hover:underline" title={l.where} onClick={() => void openChannel(host, l.channel!)}>
                        {l.where}
                      </button>
                    ) : (
                      <span className="truncate text-muted">{l.where}</span>
                    )}
                    <span className="min-w-0 text-fg">{l.text}</span>
                  </li>
                ))}
              </ul>
              {spend && <div className="pt-2 ui-text-12 text-muted">{spend}</div>}
            </section>
          )}
          {groups.length === 0 && (
            <div className="flex flex-col items-center gap-2 py-12 text-center">
              <Inbox size={20} strokeWidth={1.75} className="text-muted" />
              <div className="ui-text-13 font-medium text-fg">Nothing needs you.</div>
              <div className="max-w-[336px] ui-text-12.5 text-muted">Decisions, approvals and blockers from every channel land here.</div>
            </div>
          )}
          {groups.map((g) => (
            <section key={g.channel} aria-label={`#${g.slug}`} className="overflow-hidden rounded-xl border border-border bg-panel [&>*+*]:border-t [&>*+*]:border-border">
              <div className="flex h-ui-44 items-center gap-2 pl-3 pr-2">
                <span className="min-w-0 truncate ui-text-12 text-muted">{g.projects}</span>
                <h2 className="shrink-0 ui-text-13 font-semibold text-fg">#{g.slug}</h2>
                <span className="min-w-4 rounded-full bg-raised px-1 text-center ui-text-11 text-fg">{g.items.length + g.permissions.length}</span>
                <Button size="sm" variant="ghost" className="ml-auto" onClick={() => void openChannel(host, g.channel)}>
                  Open channel <ChevronRight size={13} />
                </Button>
              </div>
              {g.items.map((p) => (
                <InboxItem key={p.id} host={host} channel={g.channel} p={p} who={p.author.kind === "teammate" ? posterOf(team, p.author.id) : { name: "You" }} />
              ))}
              {g.permissions.map((p) => (
                <InboxAsk key={`${p.terminal}:${p.ask.id}`} host={host} p={p} team={team} />
              ))}
            </section>
          ))}
        </div>
      </Pane>
    </div>
  );
}

/** One line of a group: the type, what is asked and by whom, and what the user can do. */
function InboxLine({ type, who, at, actions, yellow, children, below }: { type: Post["kind"]; who: Poster; at?: number; actions: React.ReactNode; yellow?: boolean; children: React.ReactNode; below?: React.ReactNode }) {
  return (
    <article className={cx("flex flex-col gap-2 p-3", yellow && "bg-[#1d1a12]")}>
      <div className="flex flex-wrap items-start gap-3">
        <PostType kind={type} className="min-w-[72px]" />
        <div className="flex min-w-[220px] flex-1 flex-col gap-1">
          <div className="ui-text-13 text-fg">{children}</div>
          <span className="flex items-center gap-1.5 ui-text-11.5 text-faint">
            <Mark who={who} size={14} />
            {[who.name, at !== undefined && time(at)].filter(Boolean).join(" · ")}
          </span>
        </div>
        <div className="flex max-w-full flex-wrap gap-1.5">{actions}</div>
      </div>
      {below}
    </article>
  );
}

/** What a session asks to use. A command is all there is to see, so it fits a line; anything else shows its whole card. */
function InboxAsk({ host, p, team }: { host: string; p: ChannelPermission; team: readonly Teammate[] }) {
  if (p.ask.tool !== "Bash" || p.ask.diff)
    return (
      <div className="p-3">
        <ChannelAsk host={host} p={p} team={team} />
      </div>
    );
  const answer = (yes: boolean) => void answerPermission(host, p.terminal, p.ask.id, yes);
  return (
    <InboxLine
      type="blocker"
      yellow
      who={p.teammate ? posterOf(team, p.teammate) : { name: "Your session" }}
      at={p.ask.asked_at ?? undefined}
      actions={
        <>
          <Button size="sm" variant="primary" onClick={() => answer(true)}>
            Approve
          </Button>
          <Button size="sm" variant="ghost" onClick={() => answer(false)}>
            Reject
          </Button>
          {p.session && (
            <Button size="sm" variant="ghost" onClick={() => selectSession(host, p.session)}>
              Open session
            </Button>
          )}
        </>
      }
    >
      Approve <code className="selectable whitespace-pre-wrap break-all font-mono ui-text-12">{askText(p.ask)}</code> for {p.task ?? p.session_name}
      {p.ask.reason && !p.ask.summary.endsWith(p.ask.reason) && <div className="pt-1 ui-text-12.5 text-muted">{p.ask.reason}</div>}
    </InboxLine>
  );
}

function InboxItem({ host, channel, p, who }: { host: string; channel: string; p: Post; who: Poster }) {
  const acts = postActions(p, false);
  const [answering, setAnswering] = useState<Answering>(null);
  return (
    <InboxLine
      type={p.kind}
      who={who}
      at={p.at}
      below={answering && <AnswerForm host={host} channel={channel} answering={answering} setAnswering={setAnswering} />}
      actions={
        !answering && (
          <>
            {acts.options.map((o, n) => (
              <Button key={o} size="sm" variant={n === 0 ? "primary" : "subtle"} onClick={() => void answerPost(host, channel, p.id, { option: o })}>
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
                <Button size="sm" variant="primary" onClick={() => void decidePost(host, channel, p.id, true)}>
                  Approve
                </Button>
                <Button size="sm" variant="ghost" onClick={() => void decidePost(host, channel, p.id, false)}>
                  Reject
                </Button>
              </>
            )}
          </>
        )
      }
    >
      <Markdown text={p.text} kind="task" />
      <PostFiles host={host} p={p} />
    </InboxLine>
  );
}
