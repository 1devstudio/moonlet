// What a channel keeps pinned and one of its tasks (X147), laid out as the
// design has them. What they say comes from the desktop's `lib`.
import { type ReactNode, useEffect, useState } from "react";
import { ChevronLeft, ChevronRight, CircleAlert, Pencil, X } from "lucide-react";
import { taskChip } from "@desktop/lib/channelPanel";
import { pinnedGroups } from "@desktop/lib/channelPinned";
import { type LinkedTask, channelTaskDetail, channelTaskList } from "@desktop/lib/channelTasks";
import type { ChannelPinned, ChannelRow, Post } from "@desktop/lib/protocol";
import { answerAsk } from "../lib/answers";
import { showScreen, useApp } from "../lib/app";
import { sessionBoards } from "../lib/board";
import { errorText, useBusy } from "../lib/busy";
import { channelOf, loadPinned, setGoal, useChannelData } from "../lib/channelData";
import { taskAsk } from "../lib/channelView";
import { teamOf, useTeamData } from "../lib/teamData";
import { Markdown } from "../components/Markdown";
import { Sheet } from "../components/Sheet";
import { Btn, cx } from "../components/ui";

/** The board tasks of the channel's workspace, and how one opens on its board. */
function useBoardTasks(host: string, c: ChannelRow | undefined) {
  const hosts = useApp((s) => s.hosts);
  const data = useApp((s) => s.data);
  const boards = c ? sessionBoards(hosts, data, host, { workspace_id: c.workspace }) : [];
  return {
    tasks: boards.flatMap((b) => b.snapshot.tasks).filter((t, i, all) => all.findIndex((x) => x.key === t.key && x.connection === t.connection) === i),
    openOnBoard: (task: string) => {
      const b = boards.find((x) => x.snapshot.tasks.some((t) => `${t.connection} ${t.key}` === task));
      const from = useApp.getState().screen ?? undefined;
      if (b) showScreen({ kind: "task", board: b.key, task, from });
    },
  };
}

function Group({ title, note, children }: { title: string; note?: string; children: ReactNode }) {
  return (
    <section aria-label={title} className="flex flex-col gap-2">
      <h3 className="m-0 flex items-baseline gap-2 text-[13px] font-semibold text-muted">
        {title}
        {note && <span className="font-normal text-faint">{note}</span>}
      </h3>
      {children}
    </section>
  );
}

export function PinnedSheet({ host, c, pinned, nameOf, post, failed, onClose }: { host: string; c: ChannelRow; pinned: ChannelPinned; nameOf: (id: string) => string; post: (p: Post) => ReactNode; /** Why an answer given here was refused. */ failed: string | null; onClose: () => void }) {
  const { tasks, openOnBoard } = useBoardTasks(host, c);
  const [goal, setGoalText] = useState<string | null>(null);
  const [answering, setAnswering] = useState<string | null>(null);
  const { busy, error, run } = useBusy();
  const alert = (text: string | null) =>
    text && (
      <p role="alert" className="m-0 text-[13px] text-error">
        {text}
      </p>
    );
  const g = pinnedGroups(pinned, nameOf, (at) => new Date(at).toLocaleString([], { weekday: "short", hour: "numeric", minute: "2-digit" }));
  const list = channelTaskList(pinned.tasks ?? [], tasks, nameOf);
  const chip = pinned.task ? taskChip(pinned.task, tasks) : null;
  const archived = c.state === "archived";
  return (
    <Sheet label="Pinned" onClose={onClose}>
      <div className="flex flex-none items-center px-4 pb-2">
        <h2 className="m-0 flex-1 text-[17px] font-semibold">Pinned</h2>
        <button type="button" aria-label="Close" onClick={onClose} className="-mr-2 flex h-11 w-11 items-center justify-center text-muted">
          <X size={18} />
        </button>
      </div>
      <div className="scroll flex flex-col gap-6 px-4 pb-4">
        <Group title="Goal">
          {goal === null ? (
            <div className="flex items-start gap-1">
              <p className="m-0 min-w-0 flex-1 text-[15px] leading-[1.45]">{g.goal}</p>
              {!archived && (
                <button type="button" aria-label="Edit the goal" onClick={() => setGoalText(pinned.goal)} className="-mt-2.5 -mr-2 flex h-11 w-11 flex-none items-center justify-center text-muted">
                  <Pencil size={15} />
                </button>
              )}
            </div>
          ) : (
            <form
              className="flex flex-col gap-2"
              onSubmit={(e) => {
                e.preventDefault();
                void run(async () => {
                  await setGoal(host, c.id, goal);
                  await loadPinned(host, c.id);
                  setGoalText(null);
                });
              }}
            >
              <textarea autoFocus aria-label="Goal" rows={3} value={goal} onChange={(e) => setGoalText(e.target.value)} className="rounded-[10px] border border-border-strong bg-bg p-3 text-[15px] outline-none" />
              <div className="grid grid-cols-2 gap-2">
                <Btn onClick={() => setGoalText(null)}>Cancel</Btn>
                <Btn type="submit" tone="primary" disabled={busy}>
                  Save
                </Btn>
              </div>
            </form>
          )}
          {alert(error)}
          {chip && (
            <div className="flex min-h-11 items-center gap-3 text-[14px]">
              <span className="min-w-0 flex-1">{chip.text}</span>
              {chip.id && (
                <Btn tone="ghost" className="!px-1" onClick={() => openOnBoard(chip.id!)}>
                  Open on board
                </Btn>
              )}
            </div>
          )}
          <span className="text-[13px] text-muted">{g.spend}</span>
        </Group>
        <Group title="Decisions" note={String(g.decisions.length)}>
          {g.decisions.length === 0 && <span className="text-[14px] text-muted">No decisions yet.</span>}
          {g.decisions.map((d) => (
            <div key={d.id} className="flex flex-col gap-0.5">
              <span className="text-[15px] leading-[1.45]">{d.text}</span>
              <span className="text-[13px] text-muted">{d.line}</span>
            </div>
          ))}
        </Group>
        <Group title="Open questions" note={String(g.open.length)}>
          {alert(failed)}
          {g.open.length === 0 && <span className="text-[14px] text-muted">Nothing is waiting for an answer.</span>}
          {g.open.map((q) => {
            const asked = pinned.open.find((p) => p.id === q.id);
            if (answering === q.id && asked) return <div key={q.id}>{post(asked)}</div>;
            return (
              <div key={q.id} className="flex items-center gap-3">
                <div className="flex min-w-0 flex-1 flex-col gap-0.5">
                  <span className="text-[15px] leading-[1.45]">{q.text}</span>
                  <span className="text-[13px] text-muted">{q.line}</span>
                </div>
                {q.yours && !archived && <Btn onClick={() => setAnswering(q.id)}>Answer</Btn>}
              </div>
            );
          })}
        </Group>
        <Group title="Tasks" note={list.summary}>
          {list.rows.length === 0 && <span className="text-[14px] text-muted">No tasks yet.</span>}
          {list.rows.map((t) => (
            <button key={t.id} type="button" onClick={() => showScreen({ kind: "channelTask", host, id: c.id, task: t.id })} className="flex min-h-14 items-center gap-2 text-left">
              <span className="flex min-w-0 flex-1 flex-col gap-0.5">
                <span className="text-[15px]">{t.title}</span>
                <span className="text-[13px] text-muted">
                  <span className="font-mono text-[12px]">{t.key}</span>
                  {t.owner && ` · ${t.owner}`} · <span className={cx(t.needsYou && "text-blocked")}>{t.work}</span>
                </span>
              </span>
              <ChevronRight size={16} className="flex-none text-faint" />
            </button>
          ))}
        </Group>
      </div>
    </Sheet>
  );
}

function Linked({ title, tasks, open }: { title: string; tasks: LinkedTask[]; open: (id: string) => void }) {
  if (tasks.length === 0) return null;
  return (
    <Group title={title}>
      {tasks.map((t) => (
        <button key={t.id} type="button" disabled={!t.open} onClick={() => open(t.id)} className="flex min-h-11 items-center gap-2.5 text-left text-[14.5px]">
          <span className="flex-none font-mono text-[12px] text-muted">{t.key}</span>
          <span className="min-w-0 flex-1 truncate">{t.title}</span>
          <span className="flex-none text-[13px] text-muted">{t.state}</span>
        </button>
      ))}
    </Group>
  );
}

export function ChannelTaskScreen({ host, id, task }: { host: string; id: string; task: string }) {
  const c = useChannelData((s) => channelOf(s, host, id));
  const pinned = useChannelData((s) => s.pinned[`${host}/${id}`]);
  const connected = useApp((s) => s.hosts[host]?.status === "connected");
  const projects = useApp((s) => s.data[host]?.projects);
  const team = useTeamData((s) => teamOf(s, host));
  const { tasks, openOnBoard } = useBoardTasks(host, c);
  const [error, setError] = useState<string | null>(null);
  useEffect(() => {
    if (connected) loadPinned(host, id).then(() => setError(null), (e) => setError(errorText(e)));
  }, [host, id, connected]);
  const nameOf = (tid: string) => team.find((t) => t.id === tid)?.name ?? "A former teammate";
  const t = channelTaskDetail(task, pinned?.tasks ?? [], tasks, nameOf);
  const ask = c && t ? taskAsk(c, t.session) : null;
  const answer = (decision: "allow" | "deny") => ask && void answerAsk(host, ask.terminal, ask.ask.id, decision).then(() => setError(null), (e) => setError(errorText(e)));
  const toChannel = () => showScreen({ kind: "channel", host, id });
  return (
    <div className="flex h-full flex-col">
      <header className="flex flex-none items-center gap-1 px-2 pb-2" style={{ paddingTop: "calc(var(--safe-top) + 6px)" }}>
        <button type="button" aria-label="Back to the channel" onClick={toChannel} className="flex h-11 w-10 flex-none items-center justify-center text-muted">
          <ChevronLeft size={24} />
        </button>
        <div className="flex min-w-0 flex-1 flex-col">
          <span className="font-mono text-[14px] font-semibold">{t?.key}</span>
          {c && <span className="truncate text-[12px] text-faint">{[`#${c.slug}`, ...c.projects.flatMap((p) => projects?.find((x) => x.id === p)?.name ?? [])].join(" · ")}</span>}
        </div>
      </header>
      <main className="scroll flex min-h-0 flex-1 flex-col gap-6 px-4 pt-1 pb-8">
        {error && (
          <p role="alert" className="m-0 text-[13px] text-error">
            {error}
          </p>
        )}
        {!t && !error && <p className="m-0 text-[14px] text-muted">{pinned ? "This task is not in the channel any more." : "Loading the task…"}</p>}
        {t && (
          <>
            <h1 className="m-0 text-[22px] leading-tight font-semibold">{t.title}</h1>
            <dl className="m-0 grid grid-cols-[88px_1fr] gap-x-3 gap-y-2.5 text-[14.5px]">
              <dt className="text-muted">State</dt>
              <dd className="m-0">
                {t.board && `${t.board} · `}
                <span className={cx(t.work === "Blocked" && "text-blocked")}>{t.work}</span>
              </dd>
              <dt className="text-muted">Owner</dt>
              <dd className="m-0">{t.owner || "Nobody yet"}</dd>
            </dl>
            {ask && (
              <section aria-label="Awaiting your approval" className="flex flex-col gap-2.5 rounded-[12px] border border-border-strong bg-panel p-3.5">
                <span className="flex items-center gap-1.5 text-[13px] font-semibold text-blocked">
                  <CircleAlert size={14} /> Blocked: awaiting your approval
                </span>
                <code className="rounded-[8px] bg-bg px-3 py-2.5 font-mono text-[13px] break-words whitespace-pre-wrap">{ask.command}</code>
                {ask.ask.reason && <span className="text-[14px] text-muted">{ask.ask.reason}</span>}
                <div className="grid grid-cols-2 gap-2">
                  <Btn tone="primary" onClick={() => answer("allow")}>
                    Approve
                  </Btn>
                  <Btn onClick={() => answer("deny")}>Reject</Btn>
                </div>
                <Btn tone="ghost" onClick={() => showScreen({ kind: "session", host, id: ask.session, tab: "chat" })}>
                  Open session
                </Btn>
              </section>
            )}
            <Linked title="Depends on" tasks={t.dependsOn} open={(x) => showScreen({ kind: "channelTask", host, id, task: x })} />
            <Linked title="Blocks" tasks={t.blocks} open={(x) => showScreen({ kind: "channelTask", host, id, task: x })} />
            {t.description && (
              <Group title="Description">
                <div className="text-[14.5px] leading-[1.5]">
                  <Markdown text={t.description} />
                </div>
              </Group>
            )}
            {t.onBoard && <Btn onClick={() => openOnBoard(task)}>Open on board</Btn>}
          </>
        )}
      </main>
    </div>
  );
}
