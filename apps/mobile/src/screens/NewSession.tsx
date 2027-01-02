// New session (X40): a prompt, where it runs, and how much the agent may do
// alone; Start session creates the worktree and opens its chat.

import { type ReactNode, useEffect, useState } from "react";
import { ArrowRight, Check, ChevronDown, ChevronRight, FileText, GitBranch, GitPullRequest, Mic, Search, X } from "lucide-react";
import { rpc } from "@desktop/lib/daemon";
import { latestOnly } from "@desktop/lib/prStack";
import { EFFORTS, agentEfforts, claudeModelLabel } from "@desktop/lib/agents";
import { type StartWith, formValues, startWith } from "@desktop/lib/claudeDefaults";
import { useClaudeModels } from "@desktop/lib/claudeModelsStore";
import { ModelChoices } from "../components/ModelChoices";
import { type IssueRef, M, type Project, type ProjectConfig, type Session } from "@desktop/lib/protocol";
import { type Attachment, type PickerList, type PickerTab, pickerBranches, pickerHint, pickerSearch } from "@desktop/lib/composer";
import { loadHost, openStarted, showTab, useApp, useShownWorkspace } from "../lib/app";
import { hostsApi } from "@desktop/lib/daemon";
import { taskId, trackerOf } from "@desktop/lib/tasks";
import { phoneBoards } from "../lib/board";
import { startedOnMac } from "../lib/taskActions";
import { taskPreset } from "../lib/taskView";
import { MODES, branchPrefix, composer, modeHelp, projectChoices, setupLine } from "../lib/newSession";
import { useBusy } from "../lib/busy";
import { AgentIcon, Btn, cx } from "../components/ui";
import { Sheet } from "../components/Sheet";
import { TrackerMark } from "./Tasks";
import { Markdown } from "../components/Markdown";
import { AttachButton, ImageStrip, useAttachedImages } from "../components/AttachImages";
import { newSessionAttach } from "../lib/attach";

const AGENTS = [
  { id: "claude", label: "Claude Code" },
  { id: "codex", label: "Codex" },
];

type Picker = "project" | "agent" | "model" | "base" | "source" | "mode" | null;

function RowButton({ label, value, hint, hintAccent, onClick, icon, mono }: { label: string; value: string; hint?: string; hintAccent?: boolean; onClick: () => void; icon?: ReactNode; mono?: boolean }) {
  return (
    <button type="button" onClick={onClick} className="flex min-h-[50px] items-center gap-2.5 border-b border-border px-3.5 text-left last:border-b-0 large-text:flex-wrap large-text:gap-y-0 large-text:py-2">
      <span className="w-[72px] ui-text-14 text-muted large-text:w-full">{label}</span>
      <span className="flex min-w-0 flex-1 items-center gap-1.5 large-text:flex-wrap">
        {icon}
        <span className={cx("truncate ui-text-15 large-text:line-clamp-2 large-text:min-w-0 large-text:break-words large-text:whitespace-normal", mono && "font-mono ui-text-14 large-text:break-all")}>{value}</span>
        {hint && <span className={cx("truncate ui-text-12.5", hintAccent ? "text-accent-2" : "text-faint")}>{hint}</span>}
      </span>
      <ChevronRight size={16} className="text-faint" />
    </button>
  );
}

function Choices<T extends string>({ items, current, onPick }: { items: { id: T; label: string; hint?: string }[]; current: T | null; onPick: (id: T) => void }) {
  return (
    <div className="scroll flex flex-col px-2 pb-2">
      {items.map((i) => (
        <button key={i.id} type="button" onClick={() => onPick(i.id)} className="flex min-h-12 items-center gap-3 rounded-[10px] px-3 text-left">
          <span className="flex min-w-0 flex-1 flex-col">
            <span className="truncate ui-text-15">{i.label}</span>
            {i.hint && <span className="truncate ui-text-12.5 text-faint">{i.hint}</span>}
          </span>
          {i.id === current && <Check size={16} className="text-accent" />}
        </button>
      ))}
    </div>
  );
}

/** The branches and GitHub pull requests to start from (X54), searched by name, or by number and title. */
function SourceSheet({ host, project, base, onBranch, onPr, onClose }: { host: string; project: Project; base: string; onBranch: (b: string) => void; onPr: (p: IssueRef) => void; onClose: () => void }) {
  const [tab, setTab] = useState<PickerTab>("branch");
  const [q, setQ] = useState("");
  const [items, setItems] = useState<PickerList | null>(null);
  const [error, setError] = useState<string | null>(null);
  useEffect(() => {
    setItems(null);
    setError(null);
    // A list that arrives after a switch to the other tab is dropped.
    let current = true;
    const load: Promise<PickerList> =
      tab === "branch"
        ? rpc<string[]>(host, M.gitBranches, { path: project.path }).then((list) => ({ tab, list: pickerBranches(list) }))
        : rpc<IssueRef[]>(host, M.ghPrs, { path: project.path }).then((list) => ({ tab, list }));
    void load.then((got) => current && setItems(got)).catch((e) => current && setError(String(e?.message ?? e)));
    return () => {
      current = false;
    };
  }, [tab, host, project.path]);
  const found = items && pickerSearch(items, q);
  return (
    <Sheet label="Start from a branch or PR" onClose={onClose}>
      <div className="flex flex-col gap-2 px-4 pb-1">
        <div className="grid grid-cols-2 rounded-[10px] bg-raised p-[3px] large-text:grid-cols-1">
          {(["branch", "pr"] as const).map((t) => (
            <button key={t} type="button" onClick={() => (setTab(t), setQ(""))} className={cx("h-9 scaled-text:h-auto scaled-text:min-h-9 scaled-text:py-1 rounded-[8px] ui-text-13.5", tab === t ? "bg-border-strong font-semibold text-fg" : "text-muted")}>
              {t === "branch" ? "Branches" : "Pull requests"}
            </button>
          ))}
        </div>
        <label className="flex h-10 scaled-text:h-auto scaled-text:min-h-10 scaled-text:py-1 scaled-text:shrink-0 items-center gap-2 rounded-[10px] border border-border-strong bg-bg px-3">
          <Search size={15} className="text-faint" />
          <input value={q} onChange={(e) => setQ(e.target.value)} placeholder={tab === "branch" ? "Search by name" : "Search by number or title"} className="min-w-0 flex-1 bg-transparent ui-text-14.5 outline-none" />
        </label>
      </div>
      <div className="scroll flex min-h-[200px] flex-col px-2">
        {error ? (
          <p className="px-3 py-2 ui-text-13.5 text-error">{error}</p>
        ) : !found ? (
          <p className="px-3 py-2 ui-text-13.5 text-muted">Loading…</p>
        ) : !found.list.length ? (
          <p className="px-3 py-2 ui-text-13.5 text-muted">{q ? "Nothing matches." : found.tab === "branch" ? "No branches." : "No open pull requests."}</p>
        ) : found.tab === "branch" ? (
          found.list.map((b) => (
            <button key={b} type="button" onClick={() => onBranch(b)} className="flex min-h-12 items-center gap-2.5 rounded-[10px] px-3 text-left">
              <GitBranch size={15} className="flex-none text-faint" />
              <span className="min-w-0 flex-1 truncate font-mono ui-text-14 large-text:line-clamp-2 large-text:break-all large-text:whitespace-normal">{b}</span>
            </button>
          ))
        ) : (
          found.list.map((i) => (
            <button key={i.number} type="button" onClick={() => onPr(i)} className="flex min-h-12 items-center gap-2.5 rounded-[10px] px-3 text-left large-text:flex-wrap large-text:gap-y-0">
              <span className="min-w-12 flex-none whitespace-nowrap font-mono ui-text-13 text-faint">#{i.number}</span>
              <span className="min-w-0 flex-1 truncate ui-text-15 large-text:basis-full">{i.title}</span>
            </button>
          ))
        )}
      </div>
      <p className="px-5 pt-1 ui-text-12 leading-snug text-faint">{pickerHint(tab, null, base)}</p>
    </Sheet>
  );
}

/** A folded attachment above the prompt (X54); a tap shows what it sends. */
function AttachmentCard({ a, onRemove }: { a: Attachment; onRemove: () => void }) {
  const [open, setOpen] = useState(false);
  const Icon = a.icon === "pr" ? GitPullRequest : FileText;
  return (
    <div className="flex flex-col rounded-[10px] border border-border bg-raised">
      <div className="flex min-h-11 items-center gap-2 pr-1 pl-3">
        <button type="button" onClick={() => setOpen(!open)} className="flex min-w-0 flex-1 items-center gap-2 text-left ui-text-13.5">
          <Icon size={14} className="flex-none text-muted" />
          <span className="min-w-0 flex-1 truncate">
            <span className="text-muted">{a.lead}</span>
            {a.summary}
          </span>
          {open ? <ChevronDown size={14} className="flex-none text-faint" /> : <ChevronRight size={14} className="flex-none text-faint" />}
        </button>
        {a.remove && (
          <button type="button" aria-label={a.remove} onClick={onRemove} className="flex h-9 w-9 flex-none items-center justify-center text-faint">
            <X size={15} />
          </button>
        )}
      </div>
      {open && a.body && (
        <div className="scroll max-h-56 border-t border-border px-3 py-2 ui-text-13">
          <Markdown text={a.body} />
        </div>
      )}
    </div>
  );
}

export function NewSessionScreen() {
  const hosts = useApp((s) => s.hosts);
  const data = useApp((s) => s.data);
  const shownWs = useShownWorkspace();
  const [prompt, setPrompt] = useState("");
  const [pick, setPick] = useState(0);
  // Started from a task (X76): its board, the task and the Mac's preset for it.
  const newFrom = useApp((s) => s.newFrom);
  const fromBoard = newFrom ? (phoneBoards(hosts, data, null).find((b) => b.key === newFrom.board) ?? null) : null;
  // From a task: the projects of its board's workspace, so the session goes where the task is.
  const choices = projectChoices(hosts, data, fromBoard ? { host: fromBoard.host, id: fromBoard.workspace, account: data[fromBoard.host]?.account ?? "" } : shownWs);
  const fromTask = fromBoard?.snapshot.tasks.find((t) => taskId(t) === newFrom?.task) ?? null;
  const preset = fromBoard && fromTask ? taskPreset(fromBoard, fromTask) : null;
  const [taskBranch, setTaskBranch] = useState<string | null>(null);
  const [assign, setAssign] = useState(false);
  const [branchError, setBranchError] = useState<string | null>(null);
  const [agent, setAgent] = useState("claude");
  // The model, effort and mode picked in this form; the rest follows the account's defaults (X122).
  const [picks, setPicks] = useState<Partial<StartWith>>({});
  const [base, setBase] = useState<string | null>(null);
  const [branches, setBranches] = useState<string[]>([]);
  const [config, setConfig] = useState<ProjectConfig | null>(null);
  const [picker, setPicker] = useState<Picker>(null);
  // A branch or GitHub PR to start from (X54); a PR's reviews once read.
  const [picked, setPicked] = useState<string | null>(null);
  const [pr, setPr] = useState<IssueRef | null>(null);
  const [prContext, setPrContext] = useState<string | null>(null);
  const [prSend, setPrSend] = useState(true);
  const [prLatest] = useState(latestOnly);
  const { busy, error, run } = useBusy();
  const choice = choices[Math.min(pick, choices.length - 1)];
  // Images go with the first message, on a Mac whose moonletd takes them (X40).
  const [attachError, setAttachError] = useState<string | null>(null);
  const attached = useAttachedImages(setAttachError);
  const attach = choice ? newSessionAttach({ version: hosts[choice.host]?.daemon_version ?? null, hostLabel: choice.hostLabel, fromTask: !!fromTask }) : { button: false, note: null };
  const images = attach.button ? attached.images : [];
  // The models Claude Code offers in the chosen workspace's profile (X105).
  const models = useClaudeModels(choice?.host, choice?.workspaceId);
  // What the chosen project's host says a new Claude session starts with, and
  // an effort the model supports once its list arrives.
  const { model, effort, mode } = formValues(startWith(choice ? data[choice.host]?.claude : null), picks, models);
  const setModel = (m: string) => setPicks((p) => ({ ...p, model: m }));
  const setEffort = (e: string) => setPicks((p) => ({ ...p, effort: e }));
  const setMode = (m: string) => setPicks((p) => ({ ...p, mode: m }));
  // The task's project on its host is picked once, as the Mac's composer does.
  const presetKey = preset ? `${fromBoard!.key} ${preset.key}` : null;
  useEffect(() => {
    if (!preset || !fromBoard) return;
    // A worktree's own project, else the task's.
    const own = newFrom?.worktree?.project;
    const i = choices.findIndex((c) => c.host === fromBoard.host && (own ? c.project.id === own : preset.projects.includes(c.project.id)));
    if (i >= 0) setPick(i);
    setAssign(!!preset.assign?.checked);
    setTaskBranch(null);
    setBranchError(null);
    const host = fromBoard.host;
    // A branch worked out for a task picked before this one is dropped.
    let live = true;
    void (async () => {
      const user = preset.template?.includes("{user}") ? await rpc<string>(host, M.ghWhoami).catch(() => undefined) : undefined;
      const name = await hostsApi.taskBranch({ kind: preset.kind, key: preset.key, title: preset.title, number: preset.number, template: preset.template, maxLen: preset.maxLen, user, issueType: preset.issueType });
      if (live) setTaskBranch(name);
    })().catch((e) => live && setBranchError(`Couldn't name the task's branch: ${e instanceof Error ? e.message : String(e)}`));
    return () => {
      live = false;
    };
  }, [presetKey]); // eslint-disable-line react-hooks/exhaustive-deps
  const [latest] = useState(latestOnly);
  // Opened from a project's + in Sessions (X118): that project, once.
  const newIn = useApp((s) => s.newIn);
  useEffect(() => {
    if (!newIn) return;
    // Projects still loading: wait for them rather than lose the pick.
    const i = choices.findIndex((c) => c.host === newIn.host && c.project.id === newIn.project);
    if (i < 0) return;
    setPick(i);
    useApp.setState({ newIn: null });
  }, [newIn, choices.length]); // eslint-disable-line react-hooks/exhaustive-deps

  useEffect(() => {
    if (!choice) return;
    setBase(null);
    setConfig(null);
    setPicked(null);
    setPr(null);
    setBranches([]);
    // A reply for a project picked before this one is dropped.
    const isLatest = latest.start();
    void rpc<ProjectConfig>(choice.host, M.projectConfig, { id: choice.project.id })
      .then((c) => isLatest() && setConfig(c))
      .catch(() => isLatest() && setConfig(null));
    void rpc<string[]>(choice.host, M.gitBranches, { path: choice.project.path })
      .then((b) => isLatest() && setBranches(b))
      .catch(() => isLatest() && setBranches([]));
  }, [choice?.host, choice?.project.id]); // eslint-disable-line react-hooks/exhaustive-deps

  // The host's Git settings (X55) name the branch and say where it starts.
  const git = choice ? (data[choice.host]?.git ?? null) : null;
  const c = composer({ typed: prompt, prefix: branchPrefix(config, git), pickedBranch: picked, pr, prContext, prSend, base, projectBase: choice?.project.base_branch ?? "main", startFrom: git?.start_from ?? "local", task: preset, taskBranch, worktree: newFrom?.worktree ?? null });
  const pickPr = (p: IssueRef) => {
    setPr(p);
    setPrSend(true);
    setPrContext(null);
    setBase(null);
    setPicked(null);
    setPicker(null);
    if (!choice) return;
    // Its reviews and comments; the list's description until they are read.
    const isLatest = prLatest.start();
    void rpc<string>(choice.host, M.ghPrContext, { path: choice.project.path, number: p.number })
      .then((text) => isLatest() && setPrContext(text))
      .catch(() => {});
  };

  const start = async () => {
    if (!choice || busy || !c.create) return;
    const create = c.create;
    await run(async () => {
      const s = await rpc<Session>(choice.host, M.sessionCreate, {
        project_id: choice.project.id,
        prompt: create.prompt,
        images,
        name: create.name,
        pr: create.pr,
        from: create.from,
        branch: create.newBranch ?? create.branch,
        existing_branch: create.branch !== null,
        task: create.task ?? null,
        worktree: create.worktree ?? null,
        agent,
        model: agent === "claude" ? model : null,
        effort: agent === "claude" ? effort : null,
        mode: agent === "claude" ? mode : null,
        workspace_id: choice.workspaceId,
        cols: 80,
        rows: 32,
      });
      await loadHost(choice.host).catch(() => {});
      // The Mac records it and runs Keep in step's "session starts" (X46).
      // Its failure shows on the task's card and detail.
      if (fromBoard && fromTask) void startedOnMac(fromBoard, fromTask, s.name, assign && !!preset?.assign);
      setPrompt("");
      // The next session starts from the defaults again.
      setPicks({});
      attached.clear();
      setPicked(null);
      setPr(null);
      openStarted(choice.host, s.id);
    });
  };

  const baseName = base ?? choice?.project.base_branch ?? "main";
  const modelLabel = claudeModelLabel(models, model);
  const efforts = agentEfforts("claude", models, model);
  const effortLabel = EFFORTS.find((e) => e.id === effort)?.label ?? effort;

  return (
    <div className="flex h-full flex-col">
      <div className="flex items-center px-4 pb-2" style={{ paddingTop: "calc(var(--safe-top) + 10px)" }}>
        <button type="button" onClick={() => showTab("sessions")} className="chrome-text-15 text-accent-2">
          Cancel
        </button>
        <span className="flex-1 text-center chrome-text-16 font-semibold">New session</span>
        <span className="w-[52px]" />
      </div>
      <div className="scroll flex min-h-0 flex-1 flex-col gap-4 px-4 pt-2 pb-4">
        {!choice ? (
          <p className="ui-text-14 text-muted">No project in this workspace yet. Add one in the desktop app.</p>
        ) : (
          <>
            <div className="flex flex-col gap-2">
              {fromTask ? (
                <div className="flex min-h-12 items-center gap-2 rounded-[12px] border border-border bg-panel pr-1 pl-3 large-text:flex-wrap">
                  <TrackerMark mark={(trackerOf(fromTask.connection) ?? "github").charAt(0).toUpperCase()} />
                  <span className="flex-none font-mono ui-text-14 font-semibold">{fromTask.key}</span>
                  <span className="min-w-0 flex-1 truncate ui-text-14 large-text:order-1 large-text:basis-full large-text:pb-2">{fromTask.title}</span>
                  <button type="button" aria-label={`Start without ${fromTask.key}`} onClick={() => useApp.setState({ newFrom: null })} className="flex h-9 w-9 flex-none items-center justify-center text-faint large-text:ml-auto">
                    <X size={16} />
                  </button>
                </div>
              ) : (
                <label htmlFor="task" className="ui-text-13 text-muted">
                  What do you want to work on?
                </label>
              )}
              {c.attachments.map((a) => (
                <AttachmentCard key={a.id} a={a} onRemove={() => setPrSend(false)} />
              ))}
              <div className="flex flex-col rounded-[14px] border border-border-strong bg-panel">
                <ImageStrip images={images} onRemove={attached.remove} />
                <textarea id="task" rows={4} value={prompt} onChange={(e) => setPrompt(e.target.value)} placeholder={c.attachments.length ? c.placeholder : "Describe the task…"} className="resize-none bg-transparent p-3.5 ui-text-15 leading-[1.45] outline-none" />
                <div className={cx("flex items-center gap-2 border-t border-border px-2 py-1.5 large-text:flex-wrap", fromTask && "hidden")}>
                  <button type="button" aria-label="Dictate" onClick={() => document.getElementById("task")?.focus()} className="flex h-9 w-9 items-center justify-center text-muted">
                    <Mic size={18} />
                  </button>
                  {attach.button && <AttachButton compact onPicked={(files) => (setAttachError(null), void attached.add(files))} />}
                  <span className="flex-1" />
                  <span className="truncate pr-2 font-mono ui-text-12 text-faint large-text:line-clamp-2 large-text:basis-full large-text:break-all large-text:whitespace-normal">
                    {c.branch.name}
                    {c.branch.existing && <span className="font-sans"> · existing branch</span>}
                  </span>
                </div>
              </div>
              {attachError && <span className="ui-text-12.5 text-error">{attachError}</span>}
              {attach.note && <span className="ui-text-12.5 text-faint">{attach.note}</span>}
            </div>
            {fromTask && (
              <div className="flex min-h-11 items-center gap-2 rounded-[12px] border border-border bg-panel px-3 ui-text-13 large-text:flex-wrap large-text:py-2">
                <GitBranch size={14} className="flex-none text-muted" />
                <span className="min-w-0 flex-1 truncate font-mono">{c.branch.name}</span>
                <span className="flex-none text-faint">{c.branch.existing ? "existing branch" : `from ${baseName}`}</span>
              </div>
            )}
            {preset?.assign && (
              <button type="button" role="checkbox" aria-checked={assign} onClick={() => setAssign(!assign)} className="flex items-start gap-3 px-1 text-left">
                <span className={cx("mt-[1px] flex h-[22px] w-[22px] flex-none items-center justify-center rounded-[6px] border", assign ? "border-fg bg-fg text-bg" : "border-border-strong")}>{assign && <Check size={15} strokeWidth={3} />}</span>
                <span className="flex flex-col gap-0.5">
                  <span className="ui-text-15">{preset.assign.label}</span>
                  <span className="ui-text-12.5 text-muted">{preset.assign.title}</span>
                </span>
              </button>
            )}
            <div className="flex flex-col rounded-[14px] border border-border bg-panel">
              <RowButton label="Project" value={choice.project.name} hint={fromTask && preset?.projects.includes(choice.project.id) ? `Linked to ${fromTask.key}` : undefined} hintAccent onClick={() => setPicker("project")} />
              {!fromTask && (
              <RowButton
                label="Work on"
                value={pr ? `PR #${pr.number}` : (picked ?? "Branch or pull request")}
                hint={pr || picked ? undefined : "optional"}
                mono={!pr && !!picked}
                onClick={() => setPicker("source")}
              />
              )}
              {!fromTask && <RowButton label="Host" value={choice.hostLabel} hint={hosts[choice.host]?.status === "connected" ? "online" : "offline"} onClick={() => setPicker("project")} />}
              <RowButton label="Agent" value={AGENTS.find((a) => a.id === agent)?.label ?? agent} icon={<AgentIcon agent={agent} size={14} />} onClick={() => setPicker("agent")} />
              {agent === "claude" && <RowButton label="Model" value={modelLabel} hint={effortLabel ? `${effortLabel} effort` : undefined} onClick={() => setPicker("model")} />}
              {!pr && !picked && !fromTask && <RowButton label="Base" value={baseName} mono onClick={() => setPicker("base")} />}
              {fromTask && agent === "claude" && <RowButton label="Mode" value={MODES.find((m) => m.id === mode)?.label ?? mode} hint={MODES.find((m) => m.id === mode)?.short} onClick={() => setPicker("mode")} />}
            </div>
            {agent === "claude" && !fromTask && (
              <div className="flex flex-col gap-2">
                <span className="ui-text-13 text-muted">Mode</span>
                <div className="grid grid-cols-4 rounded-[10px] bg-panel p-[3px] large-text:grid-cols-2">
                  {MODES.map((m) => (
                    <button key={m.id} type="button" onClick={() => setMode(m.id)} className={cx("h-9 scaled-text:h-auto scaled-text:min-h-9 scaled-text:py-1 rounded-[8px] ui-text-13.5", mode === m.id ? "bg-border-strong font-semibold text-fg" : "text-muted")}>
                      {m.label}
                    </button>
                  ))}
                </div>
                <span className="ui-text-12.5 leading-snug text-faint">{modeHelp(mode)}</span>
              </div>
            )}
            <span className="hidden ui-text-12.5 text-muted large-text:block">{setupLine(c.start, choice.hostLabel, config?.setup)}</span>
          </>
        )}
      </div>
      {choice && (
        <div className="flex flex-col gap-2.5 border-t border-border px-4 pt-3 pb-3">
          <span className="ui-text-12.5 text-muted large-text:hidden">{setupLine(c.start, choice.hostLabel, config?.setup)}</span>
          {(error || branchError) && <span role="alert" className="ui-text-12.5 text-error large-text:max-h-[25vh] large-text:overflow-y-auto large-text:[overflow-wrap:anywhere]">{error ?? branchError}</span>}
          <Btn tone="primary" disabled={busy || !c.create} onClick={() => void start()}>
            {busy ? "Starting…" : "Start session"} <ArrowRight size={16} />
          </Btn>
        </div>
      )}

      {picker === "project" && (
        <Sheet label="Project" onClose={() => setPicker(null)}>
          <Choices
            items={choices.map((c, i) => ({ id: String(i), label: c.project.name, hint: c.hostLabel }))}
            current={String(Math.min(pick, choices.length - 1))}
            onPick={(i) => {
              setPick(Number(i));
              setPicker(null);
            }}
          />
        </Sheet>
      )}
      {picker === "mode" && (
        <Sheet label="Mode" onClose={() => setPicker(null)}>
          <Choices items={MODES.map((m) => ({ id: m.id, label: m.label, hint: m.help }))} current={mode} onPick={(m) => (setMode(m), setPicker(null))} />
        </Sheet>
      )}
      {picker === "agent" && (
        <Sheet label="Agent" onClose={() => setPicker(null)}>
          <Choices items={AGENTS} current={agent} onPick={(a) => (setAgent(a), setPicker(null))} />
        </Sheet>
      )}
      {picker === "model" && (
        <Sheet label="Model" onClose={() => setPicker(null)}>
          <div className="eyebrow px-5 pt-1">Model</div>
          {/* One scroll for every model and the efforts, as the chat's sheet has (X105). */}
          <div className="scroll flex min-h-0 flex-col">
            <div className="px-2">
              <ModelChoices models={models} current={model} onPick={setModel} />
            </div>
            {efforts.length > 0 && (
              <>
                <div className="eyebrow px-5">Effort</div>
                <Choices items={efforts} current={effort} onPick={(e) => (setEffort(e), setPicker(null))} />
              </>
            )}
          </div>
        </Sheet>
      )}
      {picker === "source" && choice && (
        <SourceSheet
          host={choice.host}
          project={choice.project}
          base={choice.project.base_branch}
          onBranch={(b) => (setPicked(b), setPr(null), setBase(null), setPicker(null))}
          onPr={pickPr}
          onClose={() => setPicker(null)}
        />
      )}
      {picker === "base" && choice && (
        <Sheet label="Base" onClose={() => setPicker(null)}>
          <Choices
            items={[choice.project.base_branch, ...branches.filter((b) => b !== choice.project.base_branch)].map((b) => ({ id: b, label: b }))}
            current={baseName}
            onPick={(b) => (setBase(b), setPicker(null))}
          />
        </Sheet>
      )}
    </div>
  );
}
