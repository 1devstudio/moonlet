// The Jobs tab (X62): every routed command of the session, newest first, or
// one job in detail, the way the Agents tab shows subagents.

import { useEffect, useMemo, useRef, useState } from "react";
import { ArrowUpRight, Check, ChevronLeft, Circle, Cloud, Copy, Cpu, Laptop, LoaderCircle, RotateCw, Server } from "lucide-react";
import { copyJobOutput, openJobTab, stopJob } from "../lib/actions";
import { onDaemonEvent, rpc } from "../lib/daemon";
import { type JobIcon, type JobTone, type OutputLine, chipFromJob, going, jobRowLine, jobStateLine, jobWaitNote, jobsSummary, dur, LINES_SHOWN, lineKey, outputCount, outputEnd, outputShown, phaseList, stayedLine, stderrCount, workerLine } from "../lib/jobs";
import { loadOutput, useJobs, useSessionStayed } from "../lib/jobsStore";
import { startupCard, type StartupCard } from "../lib/cloudMachines";
import { useCloud } from "../lib/cloudStore";
import { EV, M, type Job, type JobStayed, type Session, type WorkerSettingsEntry } from "../lib/protocol";
import { heavyHostChoices, heavyHostLabel, runOnChoices, type HeavyHostChoice } from "../lib/heavyHost";
import { clock } from "../lib/subagents";
import { useNow } from "../lib/useNow";
import { errorToast, useStore } from "../lib/store";
import { Empty, cx } from "./ui";
import { ShowEarlier } from "./ShowEarlier";
import { nearBottom, useShowEarlier } from "../lib/showEarlier";

export const TONE: Record<JobTone, string> = {
  muted: "text-muted",
  accent: "text-accent",
  blocked: "text-blocked",
  error: "text-error",
  done: "text-done",
};

const ICONS = { mac: Laptop, host: Server, central: Server, cloud: Cloud, rerun: RotateCw, worker: Cpu };

export function WorkerIcon({ icon, size = 12, className }: { icon: JobIcon; size?: number; className?: string }) {
  const Icon = ICONS[icon];
  return <Icon size={size} aria-hidden="true" className={cx("shrink-0", className)} />;
}

export { going };

/** Accent while it waits or runs, green for exit 0, red for any other end. */
export function JobDot({ job }: { job: Job }) {
  const s = job.state;
  const tone = going(job) ? "bg-accent" : s.kind === "done" && s.exit === 0 ? "bg-done" : s.kind === "stopped" ? "bg-faint" : "bg-error";
  return <span aria-hidden="true" className={cx("h-[7px] w-[7px] shrink-0 rounded-full", tone, going(job) && "animate-pulse")} />;
}

/** The job's stored output, then what it prints, as lines: its last part (X81). */
export function useJobLines(host: string, job: string): OutputLine[] | null {
  const out = useJobs((s) => s.output[job]);
  useEffect(() => {
    void loadOutput(host, job).catch(errorToast);
  }, [host, job]);
  return useMemo(() => (out ? outputShown(out) : null), [out]);
}

/** How many lines the job printed, once its output is read (X81). */
export const useJobCount = (job: string) => useJobs((s) => (s.output[job] ? outputCount(s.output[job]) : ""));

/** How many lines the job printed on stderr, the trimmed ones too (X81). */
export const useJobStderr = (job: string) => useJobs((s) => (s.output[job] ? stderrCount(s.output[job]) : 0));

/** Above a job's output once its start was dropped (X81). */
export function TrimmedNote({ job }: { job: string }) {
  const trimmed = useJobs((s) => !!s.output[job]?.trimmed);
  return trimmed ? <div className="select-none pb-1 text-faint">Earlier output trimmed</div> : null;
}

export const LINE_TONE: Record<NonNullable<OutputLine["tone"]>, string> = { moonlet: "text-accent", warn: "text-blocked", stderr: "text-blocked" };

/** Keeps the end of the output in view while **Follow** is on. */
export function useFollow(follow: boolean, end: string) {
  const box = useRef<HTMLDivElement>(null);
  useEffect(() => {
    if (follow && box.current) box.current.scrollTop = box.current.scrollHeight;
  }, [follow, end]);
  return box;
}

/** Above the lines rendered: Show earlier while some are not, else the
 *  note that earlier output was trimmed (X81). */
export function EarlierLines({ job, earlier, onShow }: { job: string; earlier: number; onShow: () => void }) {
  if (!earlier) return <TrimmedNote job={job} />;
  return <ShowEarlier earlier={earlier} unit="line" onClick={onShow} className="mb-1 px-1.5 py-0.5 font-sans" />;
}

const NO_LINES: OutputLine[] = [];

export const copyText = (lines: OutputLine[]) => lines.map((l) => l.text).join("\n");

/** The Jobs tab: the session's jobs, or one job in detail. */
export function JobsPanel({ host, ws, jobs }: { host: string; ws: Session; jobs: Job[] }) {
  const detail = useStore((s) => s.jobDetail);
  const now = useNow(jobs.some(going));
  const stayed = useSessionStayed(host, ws.id);
  const choices = useHeavyHosts(host);
  const open = jobs.find((j) => j.id === detail);
  if (open) return <JobDetail host={host} ws={ws} job={open} now={now} choices={choices} />;
  if (!jobs.length && !stayed.length) {
    return (
      <div className="flex h-full flex-col">
        <HeavyHostBar host={host} ws={ws} choices={choices} />
        <Empty icon={<Cpu size={20} />} title="No jobs yet">
          Heavy commands this session's agents run through moonlet show here.
        </Empty>
      </div>
    );
  }
  const live = jobs.filter(going);
  const stopAll = () => void rpc(host, M.jobStopAll, { session: ws.id }).catch(errorToast);
  return (
    <div className="flex flex-col">
      <HeavyHostBar host={host} ws={ws} choices={choices} />
      <div className="flex h-10 shrink-0 items-center border-b border-border px-4 ui-text-12 text-muted">
        <span className="tabular-nums">{jobsSummary(jobs, now)}</span>
        {live.length > 0 && (
          <button className="ml-auto hover:text-fg" onClick={stopAll}>
            Stop all
          </button>
        )}
      </div>
      {jobs.map((j) => {
        const line = jobRowLine(j, now);
        return (
          <div
            key={j.id}
            role="button"
            data-job={j.command}
            onClick={() => useStore.setState({ jobDetail: j.id })}
            className="cursor-default border-b border-border px-4 py-3 hover:bg-panel-2"
          >
            <div className="flex items-center gap-2.5">
              <JobDot job={j} />
              <span className="min-w-0 flex-1 truncate font-mono ui-text-13 text-fg">{j.command}</span>
              <span className="shrink-0 font-mono ui-text-12 tabular-nums text-faint">{going(j) ? clock(now - j.started_at) : dur((j.ended_at ?? now) - j.started_at)}</span>
            </div>
            <div className={cx("mt-1 flex min-w-0 items-center gap-1.5 pl-[17px] ui-text-12.5", TONE[line.tone])}>
              <WorkerIcon icon={line.icon} />
              <span className="truncate">{line.text}</span>
            </div>
          </div>
        );
      })}
      {stayed.map((s, i) => (
        <StayedRow key={`${s.at}-${i}`} stayed={s} />
      ))}
      <p className="px-4 py-4 ui-text-12 text-faint">Heavy commands this session's agents ran through moonlet. Click one for its output.</p>
    </div>
  );
}

/** The hosts the session's heavy commands can go to (X144), from the
 *  session's host's `worker.settings`. */
function useHeavyHosts(host: string): HeavyHostChoice[] {
  const own = useStore((s) => s.hosts[host]?.label) ?? "this Mac";
  const [settings, setSettings] = useState<WorkerSettingsEntry[] | null>(null);
  useEffect(() => {
    // Answers from a host switched away from are dropped.
    let live = true;
    setSettings(null);
    const read = () =>
      void rpc<WorkerSettingsEntry[]>(host, M.workerSettings).then(
        (s) => live && setSettings(s),
        () => live && setSettings(null),
      );
    read();
    const off = onDaemonEvent((e) => {
      if (e.host === host && e.name === EV.workerSettingsChanged) read();
    });
    return () => {
      live = false;
      void off.then((f) => f());
    };
  }, [host]);
  return useMemo(() => heavyHostChoices(settings, own), [settings, own]);
}

/** "Heavy commands run on [host ▾]": the session's host for heavy commands (X144). */
function HeavyHostBar({ host, ws, choices }: { host: string; ws: Session; choices: HeavyHostChoice[] }) {
  const set = (value: string) => void rpc(host, M.sessionSetHeavyHost, { session: ws.id, host: value || null }).catch(errorToast);
  const chosen = ws.heavy_host ?? "";
  const known = choices.some((c) => (c.value ?? "") === chosen);
  return (
    <label className="flex h-10 shrink-0 items-center gap-1.5 border-b border-border px-4 ui-text-12 text-muted">
      Heavy commands run on
      <select
        aria-label="Heavy commands run on"
        className="min-w-0 rounded border border-border bg-panel px-1 py-0.5 text-fg"
        value={chosen}
        onChange={(e) => set(e.target.value)}
      >
        {choices.map((c) => (
          <option key={c.value ?? ""} value={c.value ?? ""}>
            {c.label}
          </option>
        ))}
        {!known && <option value={chosen}>{heavyHostLabel(chosen, choices)}</option>}
      </select>
    </label>
  );
}

/** A line with a heavy command that ran on the session's host, under the
 *  jobs: a row like theirs, with why instead of where it ran. */
function StayedRow({ stayed }: { stayed: JobStayed }) {
  return (
    <div data-stayed={stayed.command} className="border-b border-border px-4 py-3">
      <div className="flex items-center gap-2.5">
        <Circle size={9} className="mx-[2px] shrink-0 text-faint" />
        <span className="min-w-0 flex-1 truncate font-mono ui-text-13 text-muted">{stayed.command}</span>
      </div>
      <div className="mt-1 pl-[17px] ui-text-12.5 text-faint">{stayedLine(stayed)}</div>
    </div>
  );
}

const PHASE_ICON = {
  done: <Check size={13} className="text-muted" />,
  running: <LoaderCircle size={13} className="animate-spin text-accent" />,
  pending: <Circle size={9} className="mx-[2px] text-faint" />,
  warn: <RotateCw size={13} className="text-blocked" />,
};

const STEP_ICON = {
  done: <Check size={13} className="text-muted" />,
  running: <LoaderCircle size={13} className="animate-spin text-accent" />,
  pending: <Circle size={9} className="mx-[2px] text-faint" />,
  failed: <Circle size={9} className="mx-[2px] fill-error text-error" />,
};

/** The machine a job waits for (X63): its startup steps, their times and its deadline. */
function MachineCard({ card }: { card: StartupCard }) {
  return (
    <div data-machine-card className="mt-3 rounded-lg border border-border bg-panel-2 px-3 py-2.5">
      <div className="flex items-center gap-2 ui-text-13 text-fg">
        <Cloud size={14} className="text-accent" />
        <span className="min-w-0 flex-1 truncate font-mono">{card.name}</span>
        <span className="font-mono ui-text-12 text-muted">{card.kind}</span>
      </div>
      <div className="mt-2 flex flex-col">
        {card.steps.map((s, i) => (
          <div key={i} className="flex min-h-6 items-start gap-2.5 py-0.5">
            <span className="flex h-[18px] w-[14px] items-center justify-center">{STEP_ICON[s.state]}</span>
            <span className="flex min-w-0 flex-1 flex-col">
              <span className={cx("ui-text-12.5", s.state === "pending" ? "text-faint" : s.state === "failed" ? "text-error" : "text-fg")}>{s.label}</span>
              {s.error && <span className="ui-text-12 text-error">{s.error}</span>}
            </span>
            {s.took && <span className="font-mono ui-text-12 tabular-nums text-muted">{s.took}</span>}
          </div>
        ))}
      </div>
      {card.deadline && <div className="mt-2 ui-text-12 text-faint">{card.deadline}</div>}
    </div>
  );
}

function JobDetail({ host, ws, job, now, choices }: { host: string; ws: Session; job: Job; now: number; choices: HeavyHostChoice[] }) {
  const state = jobStateLine(job, now, ws.name);
  const lines = useJobLines(host, job.id);
  const count = useJobCount(job.id);
  const [follow, setFollow] = useState(true);
  const box = useFollow(follow, outputEnd(lines ?? NO_LINES));
  const last = useShowEarlier(lines ?? NO_LINES, { step: LINES_SHOWN, reset: job.id, scroller: box, key: lineKey, atEnd: () => follow || nearBottom(box.current) });
  const central = useStore((s) => s.hosts[host]?.label) ?? "this Mac";
  const chip = chipFromJob(job);
  const runHere = () => void rpc(host, M.jobRunHere, { job: job.id }).catch(errorToast);
  const runOn = (to: string) => void rpc(host, M.jobRunOn, { job: job.id, host: to }).catch(errorToast);
  // A job waiting for a slot can move to another host (X144); one waiting
  // for a cloud machine cannot.
  const others = runOnChoices(choices);
  const movable = job.state.kind === "waiting" && job.state.slot && others.length > 0;
  const waitingFor = job.state.kind === "waiting" ? job.state.for : null;
  const machine = useCloud((s) => (waitingFor && s.host === host ? s.machines?.machines.find((m) => m.name === waitingFor) : undefined));
  return (
    <div className="flex h-full flex-col">
      <div className="flex min-h-0 flex-1 flex-col px-4 pb-4">
        <button className="-ml-1 mt-3 flex items-center gap-0.5 self-start ui-text-12.5 text-muted hover:text-fg" onClick={() => useStore.setState({ jobDetail: null })}>
          <ChevronLeft size={14} />
          Jobs
        </button>
        <div className="mt-3 flex items-center gap-2.5">
          <JobDot job={job} />
          <span className="selectable min-w-0 flex-1 break-all font-mono ui-text-14 text-fg">{job.command}</span>
          <button title="Open as a tab" className="rounded p-1 text-muted hover:bg-hover hover:text-fg" onClick={() => openJobTab(host, ws.id, job.id)}>
            <ArrowUpRight size={14} />
          </button>
        </div>
        <div className="mt-1 pl-[17px] ui-text-12.5 text-muted">
          <span className={TONE[state.tone]}>{state.text.split(" · ")[0]}</span>
          {state.text.split(" · ").slice(1).map((p) => ` · ${p}`)}
        </div>
        {waitingFor && <p className="m-0 mt-3 ui-text-12.5 text-muted">{jobWaitNote(job, ws.name, central)}</p>}
        {machine && <MachineCard card={startupCard(machine)} />}
        <div className="mt-4 flex flex-col gap-0.5">
          {phaseList(job, now).map((p, i) => (
            <div key={i} className="flex min-h-7 items-start gap-2.5 py-1">
              <span className="flex h-[18px] w-[14px] items-center justify-center">{PHASE_ICON[p.state]}</span>
              <span className="flex min-w-0 flex-1 flex-col">
                <span className={cx("ui-text-12.5", p.state === "pending" ? "text-faint" : p.state === "warn" ? "text-blocked" : "text-fg")}>{p.name}</span>
                {p.detail && <span className="ui-text-12 text-muted">{p.detail}</span>}
              </span>
              {p.took && <span className="font-mono ui-text-12 tabular-nums text-muted">{p.took}</span>}
            </div>
          ))}
        </div>
        {job.worker && (
          <div className="mt-3 rounded-lg border border-border bg-panel-2 px-3 py-2.5">
            <div className="flex items-center gap-2 ui-text-13 text-fg">
              <WorkerIcon icon={chip.icon} size={14} className={chip.rerun ? "text-blocked" : "text-done"} />
              {job.worker.name}
              {job.worker.kind === "central" && <span className="rounded bg-raised px-1.5 ui-text-11.5 text-muted">Central host</span>}
            </div>
            <div className="mt-1 font-mono ui-text-12 text-muted">{workerLine(job.worker)}</div>
          </div>
        )}
        <div className="mt-4 flex items-center gap-2 ui-text-12.5">
          <span className="text-fg">Output</span>
          <span className="text-faint">{count}</span>
          <label className="ml-auto flex items-center gap-1.5 text-muted">
            <input type="checkbox" checked={follow} onChange={(e) => setFollow(e.target.checked)} />
            Follow
          </label>
          <button title="Copy output" className="rounded p-1 text-muted hover:bg-hover hover:text-fg" onClick={() => lines && copyJobOutput(copyText(lines))}>
            <Copy size={13} />
          </button>
        </div>
        <div ref={box} data-job-output className="selectable mt-2 min-h-[160px] flex-1 overflow-y-auto rounded-lg border border-border bg-panel px-3 py-2 font-mono ui-text-12 leading-[1.55]">
          <EarlierLines job={job.id} earlier={last.earlier} onShow={last.showEarlier} />
          {last.rendered.map((l) => (
            <div key={l.n} className={cx("whitespace-pre-wrap break-all", l.tone ? LINE_TONE[l.tone] : "text-fg")}>
              {l.text || " "}
            </div>
          ))}
        </div>
      </div>
      {job.state.kind === "waiting" ? (
        <div className="flex h-11 shrink-0 items-center justify-between border-t border-border px-4 ui-text-12.5">
          <button className="text-accent hover:text-accent-2" onClick={runHere}>
            Run on {central} now
          </button>
          {movable && (
            <select
              aria-label="Run on"
              className="rounded border border-border bg-panel px-1 py-0.5 text-muted"
              value=""
              onChange={(e) => e.target.value && runOn(e.target.value)}
            >
              <option value="">Run on…</option>
              {others.map((c) => (
                <option key={c.value} value={c.value}>
                  {c.label}
                </option>
              ))}
            </select>
          )}
          <button className="text-muted hover:text-fg" onClick={() => stopJob(host, job.id)}>
            Stop
          </button>
        </div>
      ) : (
        going(job) && (
          <div className="flex h-11 shrink-0 items-center gap-2 border-t border-border px-4 ui-text-12.5">
            <span className="min-w-0 flex-1 truncate text-faint">Changes made so far still come back.</span>
            <button className="text-muted hover:text-fg" onClick={() => stopJob(host, job.id)}>
              Stop
            </button>
          </div>
        )
      )}
    </div>
  );
}
