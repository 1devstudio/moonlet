// The phone's conversation rows (X40): the desktop's chat model (X6, X14)
// drawn for touch.

import { useState } from "react";
import {
  Ban,
  Bot,
  Brain,
  Check,
  ChevronDown,
  ChevronRight,
  ClipboardList,
  FilePen,
  FileText,
  Globe,
  ListTodo,
  Loader2,
  MessageCircleQuestion,
  Search,
  Terminal,
  Wrench,
  X,
} from "lucide-react";
import { askInput } from "@desktop/lib/askText";
import { type ChatBlock, diffStat, planOf, thinkingPreview, toolCommand, toolGroupLabel, toolGroupStatus } from "@desktop/lib/chat";
import type { ChatItem, ChatState, PermissionAsk, ToolCall } from "@desktop/lib/protocol";
import { useNow } from "../lib/now";
import { AGENT_STATE, type AgentRow, agentCount, agentKey, agentRows, isActive, launchedRows, modelLabel } from "@desktop/lib/subagents";
import { useStripView } from "@desktop/lib/useStripView";
import { AgentsStripSummary } from "@desktop/components/AgentsStripSummary";
import { dismissStrip, useStripDismissedAt } from "../lib/agentsStrip";
import { DIFF_LINE } from "../lib/palette";
import { Markdown } from "./Markdown";
import { Btn, StateGlyph, cx } from "./ui";

function toolIcon(name: string) {
  const n = name.toLowerCase();
  if (n === "bash" || n === "shell") return Terminal;
  if (n === "read") return FileText;
  if (["edit", "write", "multiedit", "notebookedit"].includes(n)) return FilePen;
  if (n === "grep" || n === "glob") return Search;
  if (n.startsWith("web")) return Globe;
  if (n === "task" || n === "agent") return Bot;
  if (n === "todowrite") return ListTodo;
  if (n === "askuserquestion") return MessageCircleQuestion;
  if (n === "exitplanmode") return ClipboardList;
  return Wrench;
}

export function StatusMark({ status }: { status: ToolCall["status"] }) {
  if (status === "running") return <Loader2 size={14} className="animate-spin text-muted" />;
  if (status === "ok") return <Check size={14} className="text-faint" />;
  if (status === "denied") return <Ban size={14} className="text-blocked" />;
  return <X size={14} className="text-error" />;
}

/** Unified diff lines, coloured. */
export function DiffLines({ diff }: { diff: string }) {
  return (
    <pre className="selectable scroll m-0 max-h-[320px] rounded-[8px] bg-panel py-1 font-mono ui-text-11.5 leading-[1.5]">
      {diff.split("\n").map((l, i) => (
        <div
          key={i}
          className={cx(
            "px-2 whitespace-pre-wrap break-all",
            l.startsWith("+") && !l.startsWith("+++") && DIFF_LINE.add,
            l.startsWith("-") && !l.startsWith("---") && DIFF_LINE.del,
            l.startsWith("@@") && "text-faint",
          )}
        >
          {l || " "}
        </div>
      ))}
    </pre>
  );
}

/** What an ask's one line leaves out: the change to a file, or a connected tool's arguments. */
export function AskDetail({ ask }: { ask: PermissionAsk }) {
  const input = askInput(ask);
  return (
    <>
      {ask.diff && <DiffLines diff={ask.diff} />}
      {input && <pre className="selectable scroll m-0 max-h-[320px] rounded-[8px] bg-panel px-2 py-1.5 font-mono ui-text-11.5 leading-[1.5] break-all whitespace-pre-wrap text-muted">{input}</pre>}
    </>
  );
}

const rel = (path: string, cwd: string) => (cwd && path.startsWith(`${cwd}/`) ? path.slice(cwd.length + 1) : path);

export function ToolRow({ tool, cwd }: { tool: ToolCall; cwd: string }) {
  const [open, setOpen] = useState(false);
  const Icon = toolIcon(tool.name);
  const stat = tool.diff ? diffStat(tool.diff) : null;
  const command = toolCommand(tool);
  const plan = planOf({ tool: tool.name, input: tool.input });
  const expandable = !!(tool.diff || tool.output || command || plan);
  return (
    <div>
      <button type="button" onClick={() => expandable && setOpen(!open)} className="flex min-h-9 w-full min-w-0 items-center gap-2 text-left ui-text-13.5 large-text:flex-wrap large-text:gap-y-0">
        <Icon size={15} className="shrink-0 text-muted" />
        <span className="shrink-0 font-medium">{tool.name}</span>
        <span className={cx("min-w-0 truncate font-mono ui-text-12.5", tool.status === "denied" ? "text-faint line-through" : "text-muted")}>{rel(tool.summary, cwd)}</span>
        {stat && (stat.add > 0 || stat.del > 0) && (
          <span className="shrink-0 font-mono ui-text-12">
            <span className="text-add">+{stat.add}</span> <span className="text-del">−{stat.del}</span>
          </span>
        )}
        <span className="ml-auto shrink-0">
          <StatusMark status={tool.status} />
        </span>
      </button>
      {open && (
        <div className="mt-1 mb-2 ml-6">
          {tool.diff ? (
            <DiffLines diff={tool.diff} />
          ) : plan ? (
            <div className="rounded-[8px] bg-panel p-3">
              <Markdown text={plan.plan} />
            </div>
          ) : (
            <pre className="selectable scroll m-0 max-h-[300px] rounded-[8px] bg-panel p-2.5 font-mono ui-text-11.5 leading-[1.5] break-all whitespace-pre-wrap text-muted">
              {command && <span className="text-fg">$ {command}\n</span>}
              {tool.output?.trim()}
            </pre>
          )}
        </div>
      )}
    </div>
  );
}

function ToolGroup({ tools, cwd }: { tools: ChatItem[]; cwd: string }) {
  const [open, setOpen] = useState(false);
  const status = toolGroupStatus(tools);
  if (tools.length === 1 && tools[0].tool) return <ToolRow tool={tools[0].tool} cwd={cwd} />;
  return (
    <div>
      <button type="button" aria-expanded={open} onClick={() => setOpen(!open)} className="flex min-h-9 items-center gap-1.5 ui-text-13.5 text-muted">
        {open ? <ChevronDown size={14} /> : <ChevronRight size={14} />}
        {toolGroupLabel(tools.length)}
        {status !== "ok" && <StatusMark status={status} />}
      </button>
      {open && <div className="ml-2">{tools.map((t) => t.tool && <ToolRow key={t.id} tool={t.tool} cwd={cwd} />)}</div>}
    </div>
  );
}

function Thinking({ item }: { item: ChatItem }) {
  const [open, setOpen] = useState(false);
  if (item.partial) return <div className="ui-text-13.5 text-muted italic">Thinking…</div>;
  if (!item.text.trim()) return null;
  return (
    <div>
      <button type="button" aria-expanded={open} onClick={() => setOpen(!open)} className="flex min-h-9 w-full min-w-0 items-center gap-2 text-left ui-text-13.5">
        <Brain size={15} className="shrink-0 text-muted" />
        <span className="shrink-0 font-medium">Thinking</span>
        {!open && <span className="one-line min-w-0 truncate text-muted">{thinkingPreview(item.text)}</span>}
      </button>
      {open && <div className="selectable mb-2 ml-6 border-l border-border pl-3 ui-text-13.5 leading-relaxed whitespace-pre-wrap text-muted italic">{item.text}</div>}
    </div>
  );
}

/** "Agent <name>" over an ask a subagent makes (X42). */
export function AskerLine({ name }: { name: string }) {
  return (
    <div className="flex min-w-0 items-center gap-1.5 ui-text-12.5 text-muted large-text:flex-wrap">
      <Bot size={13} className="shrink-0" />
      <span className="shrink-0">Agent</span>
      <span className="one-line min-w-0 truncate text-fg">{name}</span>
    </div>
  );
}

/** A chat's subagents and their asks, for the agents' rows. */
export type AgentsOf = { id: number; st: Pick<ChatState, "subagents" | "pending"> };

/** The chat's agent rows, their clocks ticking each second while one runs:
 * only the views that show them re-render. */
function useAgentRows(chat: AgentsOf): AgentRow[] {
  const now = useNow(chat.st.subagents?.some((a) => a.status === "running") ? 1000 : 30_000);
  return agentRows([chat], now);
}

/** "Launched 3 agents": a run of Agent calls, each with its live state (X42). */
function LaunchedCard({ tools, chat, onOpen }: { tools: ChatItem[]; chat: AgentsOf; onOpen: (key: string) => void }) {
  const rows = useAgentRows(chat);
  const list = launchedRows(tools, rows);
  return (
    <div className="flex-none overflow-hidden rounded-[12px] border border-border bg-panel">
      <div className="flex h-10 scaled-text:h-auto scaled-text:min-h-10 scaled-text:py-1 items-center border-b border-border px-3.5 ui-text-13.5 font-medium">Launched {agentCount(list.length)}</div>
      {list.map((r) => {
        const row = rows.find((x) => x.agent.tool_use_id === r.key);
        return (
          <button key={r.key} type="button" disabled={!row} onClick={() => row && onOpen(agentKey(row.chat, row.agent.id))} className="flex min-h-11 w-full items-center gap-2.5 px-3.5 text-left large-text:flex-wrap large-text:py-2">
            <StateGlyph state={r.state ? AGENT_STATE[r.state].glyph : "idle"} size={12} />
            <span className="min-w-0 flex-1 truncate ui-text-14 large-text:basis-3/4">{r.description}</span>
            {r.state && <span className={cx("shrink-0 ui-text-12.5", AGENT_STATE[r.state].text)}>{r.label}</span>}
            <span className="min-w-10 shrink-0 text-right whitespace-nowrap font-mono ui-text-12 text-faint tabular-nums">{r.elapsed}</span>
          </button>
        );
      })}
    </div>
  );
}

/** The top row of the chat's input, as on the desktop (X42): the agents
 * launched since the user's last message. Ended agents' dots pop and hide,
 * and the row folds away once all are done. `chat` is the chat's key, under
 * which × hides it. */
export function AgentsStrip({ st, chat, onAgents, onRetry, onReview }: { st: ChatState; chat: string; onAgents: () => void; onRetry: () => void; onReview?: () => void }) {
  // Shown whenever it is drawn: the phone draws it only in the open chat.
  const view = useStripView(st, true, useStripDismissedAt(chat));
  if (!view) return null;
  return (
    <div aria-label="Agents" aria-hidden={view.collapsed} inert={view.collapsed} className={cx("agents-strip above-input flex-none", view.collapsed && "collapsed")}>
      <div className="flex h-full items-center gap-2.5 pr-2 pl-4 ui-text-13 large-text:flex-wrap large-text:gap-y-0">
        <AgentsStripSummary view={view} />
        <span className="ml-auto shrink-0 font-mono ui-text-12 text-faint tabular-nums">{view.clock}</span>
        {view.button === "review" && onReview && (
          <button type="button" onClick={onReview} className="h-8 scaled-text:h-auto scaled-text:min-h-8 scaled-text:py-0.5 scaled-text:shrink-0 px-1 text-accent">
            Review changes
          </button>
        )}
        {view.button === "retry" && (
          <button type="button" onClick={onRetry} className="h-8 scaled-text:h-auto scaled-text:min-h-8 scaled-text:py-0.5 scaled-text:shrink-0 px-1 text-accent">
            Retry
          </button>
        )}
        {view.dismissible ? (
          <button type="button" aria-label="Hide agents" onClick={() => dismissStrip(chat, st)} className="flex h-8 w-8 shrink-0 items-center justify-center text-muted">
            <X size={15} />
          </button>
        ) : (
          <button type="button" onClick={onAgents} className="flex h-8 scaled-text:h-auto scaled-text:min-h-8 scaled-text:py-0.5 scaled-text:shrink-0 items-center gap-0.5 pr-1 pl-2 text-muted">
            Agents
            <ChevronRight size={14} />
          </button>
        )}
      </div>
    </div>
  );
}

/** Every agent of the chat, each opening its detail (X42). */
export function AgentsList({ chat, onOpen }: { chat: AgentsOf; onOpen: (key: string) => void }) {
  const rows = useAgentRows(chat);
  if (!rows.length) return <p className="m-0 px-4 pb-2 ui-text-14 text-muted">No agents yet</p>;
  return (
    <div className="scroll flex flex-col px-2 pb-2">
      {rows.map((r) => (
        <button key={agentKey(r.chat, r.agent.id)} type="button" onClick={() => onOpen(agentKey(r.chat, r.agent.id))} className="flex min-h-12 w-full flex-col justify-center gap-0.5 rounded-[10px] px-2.5 py-2 text-left">
          <span className="flex w-full items-center gap-2.5 large-text:flex-wrap">
            <StateGlyph state={AGENT_STATE[r.state].glyph} size={12} />
            <span className="min-w-0 flex-1 truncate ui-text-14.5 large-text:basis-3/4">{r.agent.description}</span>
            <span className={cx("shrink-0 ui-text-12.5", AGENT_STATE[r.state].text)}>{AGENT_STATE[r.state].label}</span>
            <span className="min-w-10 shrink-0 text-right whitespace-nowrap font-mono ui-text-12 text-faint tabular-nums">{r.elapsed}</span>
          </span>
          {r.line && <span className={cx("one-line truncate pl-[22px] ui-text-13", r.line.tone === "error" ? "text-error" : "text-muted")}>{r.line.text}</span>}
        </button>
      ))}
    </div>
  );
}

/** One subagent: what it was asked, what it does or reported, and Stop while it works (X42). */
export function AgentDetail({ chat, agent, onStop }: { chat: AgentsOf; agent: string; onStop: (row: AgentRow) => void }) {
  const row = useAgentRows(chat).find((r) => agentKey(r.chat, r.agent.id) === agent);
  if (!row) return null;
  const a = row.agent;
  return (
    <div className="scroll flex flex-col gap-3 px-4 pb-2">
      <div className="flex items-center gap-2 large-text:flex-wrap">
        <StateGlyph state={AGENT_STATE[row.state].glyph} />
        <span className="min-w-0 flex-1 ui-text-16 font-medium">{a.description}</span>
        <span className="font-mono ui-text-12.5 text-faint tabular-nums">{row.elapsed}</span>
      </div>
      <div className={cx("ui-text-13", AGENT_STATE[row.state].text)}>
        {[AGENT_STATE[row.state].label, a.kind, a.model && modelLabel(a.model)].filter(Boolean).join(" · ")}
      </div>
      {row.line && <div className={cx("ui-text-13.5", row.line.tone === "error" ? "text-error" : row.line.tone === "muted" ? "text-muted" : "text-fg")}>{row.line.text}</div>}
      <div className="eyebrow">Prompt</div>
      <div className="selectable rounded-[10px] bg-raised px-3 py-2.5 ui-text-13.5 leading-[1.45] whitespace-pre-wrap">{a.prompt}</div>
      {a.report && (
        <>
          <div className="eyebrow">Report</div>
          <Markdown text={a.report} />
        </>
      )}
      {isActive(row.state) && (
        <Btn tone="secondary" onClick={() => onStop(row)}>
          Stop agent
        </Btn>
      )}
    </div>
  );
}

export function ChatBlockView({ block, cwd, agents, onAgent = () => {} }: { block: ChatBlock; cwd: string; agents?: AgentsOf; onAgent?: (key: string) => void }) {
  if (block.kind === "agents") return agents ? <LaunchedCard tools={block.tools} chat={agents} onOpen={onAgent} /> : null;
  if (block.kind === "tools") return <ToolGroup tools={block.tools} cwd={cwd} />;
  const it = block.item;
  switch (it.kind) {
    case "user":
      return (
        <div className="min-w-0 max-w-full self-end rounded-[14px] rounded-br-[4px] bg-raised px-3.5 py-2.5">
          <Markdown text={it.text} user />
        </div>
      );
    case "thinking":
      return <Thinking item={it} />;
    case "tool":
      return it.tool ? <ToolRow tool={it.tool} cwd={cwd} /> : null;
    case "error":
      return <div className="rounded-[10px] border border-[rgba(239,95,95,0.3)] px-3 py-2 ui-text-13.5 text-error">{it.text}</div>;
    case "system":
      return <div className="text-center ui-text-12.5 text-faint">{it.text}</div>;
    default:
      return <Markdown text={it.text} />;
  }
}
