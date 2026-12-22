// The Inbox (X146): what waits for the user across the workspace's
// channels, with the 8:00 digest on top.

import { Inbox } from "lucide-react";
import { useState } from "react";
import { postActions } from "../lib/channelFeed";
import { digestLines, digestSpend, inboxGroups } from "../lib/channelInbox";
import { answerPost, channelsOf, decidePost, openChannel, openInbox, useChannels } from "../lib/channelStore";
import type { ChannelRow, Post } from "../lib/protocol";
import { useStore } from "../lib/store";
import { teamOf, useTeam } from "../lib/teamStore";
import { Markdown } from "./AgentView";
import { ChannelAsk, KIND, PostFiles, time } from "./ChannelView";
import { NavRow } from "./Sidebar";
import { Button, inputCls } from "./ui";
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
  const nameOf = (id: string) => team.find((t) => t.id === id)?.name ?? "A former teammate";
  const lines = digest ? digestLines(digest, rows, projects) : [];
  const spend = digest ? digestSpend(digest, Date.now()) : null;
  return (
    <div className="flex h-full flex-col overflow-hidden rounded-[10px] bg-bg">
      <header data-tauri-drag-region="deep" aria-label="Inbox" className="drag flex h-ui-44 shrink-0 items-baseline gap-3 px-4 pt-3">
        <h1 className="ui-text-14 font-semibold text-fg">Inbox</h1>
        <span className="ui-text-12 text-muted">Decisions, approvals and blockers from all channels</span>
      </header>
      <div className="min-h-0 flex-1 overflow-y-auto">
        <div className="mx-auto flex max-w-[760px] flex-col gap-5 px-4 py-4">
          {digest && (lines.length > 0 || spend) && (
            <section aria-label="Digest" className="rounded-[10px] border border-border bg-panel p-3">
              <div className="pb-2 ui-text-12 text-muted">
                Digest · {new Date(digest.at).toLocaleDateString([], { weekday: "short", day: "numeric", month: "short" })} · {time(digest.at)}
              </div>
              <ul className="flex flex-col gap-1.5">
                {lines.map((l, i) => (
                  <li key={i} className="ui-text-13">
                    {l.channel ? (
                      <button className="text-fg hover:underline" onClick={() => void openChannel(host, l.channel!)}>
                        {l.where}
                      </button>
                    ) : (
                      <span className="text-muted">{l.where}</span>
                    )}
                    <span className="text-muted"> · {l.text}</span>
                  </li>
                ))}
              </ul>
              {spend && <div className="pt-2 ui-text-12 text-muted">{spend}</div>}
            </section>
          )}
          {groups.length === 0 && <div className="py-10 text-center ui-text-13 text-faint">Nothing waits for you.</div>}
          {groups.map((g) => (
            <section key={g.channel} aria-label={`#${g.slug}`} className="flex flex-col gap-2">
              <div className="flex items-baseline gap-2">
                <span className="ui-text-14 font-semibold text-fg">#{g.slug}</span>
                <span className="ui-text-12 text-muted">{g.projects}</span>
                <span className="ui-text-12 text-faint">{g.items.length + g.permissions.length}</span>
                <Button size="sm" variant="ghost" className="ml-auto" onClick={() => void openChannel(host, g.channel)}>
                  Open channel
                </Button>
              </div>
              {g.items.map((p) => (
                <InboxItem key={p.id} host={host} channel={g.channel} p={p} author={p.author.kind === "teammate" ? nameOf(p.author.id) : "You"} />
              ))}
              {g.permissions.map((p) => (
                <ChannelAsk key={`${p.terminal}:${p.ask.id}`} host={host} p={p} author={p.teammate ? nameOf(p.teammate) : "Your session"} />
              ))}
            </section>
          ))}
        </div>
      </div>
    </div>
  );
}

function InboxItem({ host, channel, p, author }: { host: string; channel: string; p: Post; author: string }) {
  const acts = postActions(p, false);
  const [answer, setAnswer] = useState<string | null>(null);
  const kind = KIND[p.kind];
  return (
    <article className="flex flex-col gap-1.5 rounded-[10px] border border-border bg-panel px-3 py-2.5">
      {kind && (
        <span className="flex items-center gap-1 ui-text-12 text-muted">
          {kind.icon}
          {kind.label}
        </span>
      )}
      <div className="ui-text-14 text-fg">
        <Markdown text={p.text} />
      </div>
      <PostFiles host={host} p={p} />
      <span className="ui-text-12 text-faint">
        {author} · {time(p.at)}
      </span>
      <div className="flex flex-wrap gap-1.5">
        {acts.options.map((o) => (
          <Button key={o} size="sm" onClick={() => void answerPost(host, channel, p.id, { option: o })}>
            {o}
          </Button>
        ))}
        {acts.answer && answer === null && (
          <Button size="sm" variant="ghost" onClick={() => setAnswer("")}>
            Answer…
          </Button>
        )}
        {acts.decide && (
          <>
            <Button size="sm" variant="primary" onClick={() => void decidePost(host, channel, p.id, true)}>
              Approve
            </Button>
            <Button size="sm" onClick={() => void decidePost(host, channel, p.id, false)}>
              Reject
            </Button>
          </>
        )}
      </div>
      {answer !== null && (
        <form
          className="flex items-center gap-2"
          onSubmit={(e) => {
            e.preventDefault();
            if (answer.trim()) void answerPost(host, channel, p.id, { text: answer }).then((taken) => taken && setAnswer(null));
          }}
        >
          <input aria-label="Answer" autoFocus className={cx(inputCls, "flex-1")} value={answer} placeholder="Your answer" onChange={(e) => setAnswer(e.target.value)} onKeyDown={(e) => e.key === "Escape" && setAnswer(null)} />
          <Button size="sm" variant="primary" type="submit" disabled={!answer.trim()}>
            Send
          </Button>
        </form>
      )}
    </article>
  );
}
