import { sendOrBring } from "../lib/followStore";
import { addChip, attachChips, chipsOf, referrerOf, useArtifacts } from "../lib/artifactStore";
import { planArtifactId, sentArtifacts, withArtifactLines } from "../lib/artifacts";
import { ArtifactChipRow, AtMenu, SentArtifactsView, useAtArtifacts } from "./ArtifactChips";
import { atKey, atRows, atSections, nextAtTab, withFile, withoutToken, type AtRow, type AtTab } from "../lib/atPicker";
import type { ArtifactRow } from "../lib/artifacts";
import { autoFixMessage } from "../lib/autoFix";
import { Fragment, type ReactNode, type Ref, createContext, memo, useContext, useEffect, useImperativeHandle, useLayoutEffect, useMemo, useRef, useState } from "react";
import { createPortal } from "react-dom";
import { openUrl } from "@tauri-apps/plugin-opener";
import { open as openDialog } from "@tauri-apps/plugin-dialog";
import {
  Ban,
  Bot,
  Brain,
  Check,
  ChevronDown,
  ChevronRight,
  ClipboardList,
  Clock,
  Copy,
  CornerDownLeft,
  ExternalLink,
  FilePen,
  FileText,
  Globe,
  Image as ImageIcon,
  KeyRound,
  ListTodo,
  Loader2,
  MessageCircleQuestionMark,
  MessageSquareDashed,
  MoreHorizontal,
  Search,
  ShieldAlert,
  Square,
  SquareTerminal,
  SwatchBook,
  Terminal,
  Wrench,
  X,
} from "lucide-react";
import { rpc } from "../lib/daemon";
import { projectFiles } from "../lib/projectFiles";
import { slashMenu, type SlashRow } from "../lib/sessionDesign";
import { DEFAULT_MODE, EFFORTS, type ModelChoice, agentEfforts, chatModelPatch, claudeModelLabel, modelMenu, type PlanApproveMode, agentLabel, nextMode, resolvePlanMode, tuiCommand } from "../lib/agents";
import {
  type QuestionPick,
  activeToken,
  withCompletion,
  askQuestions,
  chatBlocks,
  chatDraft,
  chatKey,
  costLine,
  diffStat,
  elapsed,
  fuzzyFilter,
  joinDraft,
  BLOCKS_SHOWN,
  blockKey,
  limitShowing,
  showChats,
  useChatOnScreen,
  chatIsNew,
  leftOutLine,
  type PlanChoice,
  planAnswer,
  planApproveLabel,
  planOf,
  promptHistory,
  questionAnswers,
  rememberPrompt,
  saveChatDraft,
  noteChatAttachments,
  thinkingBody,
  thinkingPreview,
  toolCommand,
  toolGroupLabel,
  toolGroupStatus,
  transcript,
  turnFooter,
  turnRunning,
  waitingForLogin,
  useChat,
  itemShown,
} from "../lib/chat";
import { diffRows } from "../lib/codeHighlight";
import { type OutputView, type Tone, toolOutputView } from "../lib/toolOutput";
import { codeToCopy, fileToOpen, linkToOpen, linkToolbarPosition, openableUrl, renderChatMarkdownAs, type ChatMarkdownKind } from "../lib/markdown";
import { openAgents, openChanges, openFileTab, openJobs } from "../lib/actions";
import { bashChip, shownCommand } from "../lib/jobs";
import { useToolJob } from "../lib/jobsStore";
import { WorkerIcon } from "./JobsPanel";
import { ShowEarlier } from "./ShowEarlier";
import { useShowEarlier } from "../lib/showEarlier";
import { type AsideAnswer, type ChatItem, type ClaudeSettings, type ChatState, M, type PermissionAsk, type QueuedMessage, type TerminalInfo, type ToolCall, type TurnTime } from "../lib/protocol";
import { type Aside, type Line, type Running, asideFooter, asideSettled, canAskAside, composerPlaceholder, interruptedLines, queuedCount, queuedHeader, requeue, sendNowLabel, sendNowParams, sendNowWarning, unqueued, userSend, waitingOn } from "../lib/queued";
import { firstWord, suggest } from "../lib/suggest";
import { canMentionFiles, fileMention, isAttachShortcut, withMention, withSlashCommand } from "../lib/plusMenu";
import { type ChatImage, base64, splitAttachments } from "../lib/attachments";
import { callbackForward, isWebPage, pagesToOpen, signInUnavailable } from "../lib/oauthRedirect";
import { invoke } from "@tauri-apps/api/core";
import { errorToast, getLayout, setLayout, termKey, toast, useStore } from "../lib/store";
import { signInFor } from "../lib/profiles";
import { addTab, tabOf } from "../lib/layout";
import { type PlanView, planCardBelow, planLabels, planOnScreen, planView } from "../lib/plan";
import { usePlanChat } from "../lib/usePlanChat";
import { askText } from "../lib/askText";
import { markMentions } from "../lib/channelFeed";
import { AGENT_STATE, type AgentNote, type AgentRow, agentCount, agentMs, agentNotes, agentRows, askerName, clock, hasRunningAgents, launchedRows, notesByBlock } from "../lib/subagents";
import { uiScale } from "../lib/uiScale";
import { useNow } from "../lib/useNow";
import { useWidth } from "../lib/useWidth";
import { type InputLayout, inputLayout } from "../lib/chatInput";
import { type ContextFiles, chatContextFiles, chipSection, newChatContext, otherChats, planContextFiles } from "../lib/chatContext";
import { shortPath } from "../lib/terminals";
import { AgentsStrip } from "./AgentsStrip";
import { ContextMeter } from "./ContextMeter";
import { Menu, type MenuItem } from "./Menu";
import { ModeMenu, useModeMenu } from "./ModeMenu";
import { PlusMenu } from "./PlusMenu";
import { AgentIcon, Button, Dialog, IconButton, StateGlyph, cx, inputCls } from "./ui";
import { ScrollArea } from "./ScrollArea";
import { useCopyReadOnly } from "./CopyLine";
import { PlanPanel } from "./PlanPanel";
import { ClaudeAuthDialog } from "./Profiles";

// ------------------------------------------------------------ messages

/** Paths inside the session's worktree are shown relative to it. */
export function rel(text: string, cwd: string): string {
  return cwd.length > 1 ? text.split(cwd + "/").join("") : text;
}

/** Where a file link in a message opens (X30): the main window's editor tabs, under the agent's worktree. */
export const FileLinks = createContext<{ host: string; wsId: string; cwd: string; exists: (path: string) => boolean } | null>(null);

/** The workspace whose Claude profile the chat's agent signs in with (X33), for an error's Sign in…. */
const ProfileWorkspace = createContext<{ host: string; wsId: string } | null>(null);

/**
 * Whether a project-relative path is a file in `root` (X30), from the
 * daemon's list of non-ignored files. Nothing exists until the list loads;
 * a change of `reloadWhen` loads it again, so files an agent creates show up.
 */
export function useProjectFiles(host: string, root: string, reloadWhen: unknown): (path: string) => boolean {
  const [files, setFiles] = useState<Set<string> | null>(null);
  const loaded = useRef(false);
  useEffect(() => {
    if (!root) return;
    let live = true;
    // The first load may reuse the @ list; later ones look at the disk again.
    void projectFiles(host, root, loaded.current).then((list) => live && setFiles(new Set(list)));
    loaded.current = true;
    return () => {
      live = false;
    };
  }, [host, root, reloadWhen]);
  return useMemo(() => (path: string) => !!files?.has(path), [files]);
}

/** Chat Markdown, rendered as its `kind` says (`renderChatMarkdownAs`); a task, user message or brief also gets its own size and colours (`.task-md`, `.user-md`, `.brief-md`). */
export const Markdown = memo(function Markdown({ text, kind = "chat", mentions }: { text: string; kind?: ChatMarkdownKind; /** Names to mark where the text @mentions them (X146); the same array every render. */ mentions?: readonly string[] }) {
  const files = useContext(FileLinks);
  const html = useMemo(() => {
    const clean = renderChatMarkdownAs(text, kind, files?.exists);
    return mentions ? markMentions(clean, mentions) : clean;
  }, [text, kind, files?.exists, mentions]);
  const [link, setLink] = useState<{ url: string; rect: DOMRect } | null>(null);
  const hideTimer = useRef<number>(undefined);
  const keep = () => window.clearTimeout(hideTimer.current);
  const hide = () => {
    keep();
    hideTimer.current = window.setTimeout(() => setLink(null), 150);
  };
  useEffect(() => {
    if (!link) return;
    // The toolbar is fixed; any scroll would leave it behind.
    const close = () => setLink(null);
    window.addEventListener("scroll", close, true);
    window.addEventListener("resize", close);
    return () => {
      window.removeEventListener("scroll", close, true);
      window.removeEventListener("resize", close);
    };
  }, [link]);
  useEffect(() => keep, []);
  // New text replaces the anchors, so a stored URL may no longer be shown.
  useEffect(() => setLink(null), [html]);
  const open = (url: string) => void openUrl(url).catch(errorToast);
  const anchorOf = (e: React.MouseEvent) => (e.target as HTMLElement).closest("a");
  /** Copies a code block when the event is on its copy control (X87). */
  const copyCode = (e: React.SyntheticEvent, key?: string) => {
    const code = codeToCopy(e.target as Element, key);
    if (code === null) return false;
    e.preventDefault();
    void navigator.clipboard.writeText(code).then(() => toast("Copied code"), errorToast);
    return true;
  };
  return (
    <>
      <div
        className={cx("chat-md selectable", kind !== "chat" && `${kind}-md`)}
        // Sanitized: markdown-it with HTML disabled, then DOMPurify.
        dangerouslySetInnerHTML={{ __html: html }}
        onKeyDown={(e) => copyCode(e, e.key)}
        onClick={(e) => {
          if (copyCode(e)) return;
          const a = anchorOf(e);
          if (!a) return;
          // Links never navigate the app window; ⌘-click or Enter (a click
          // with detail 0) opens the browser.
          e.preventDefault();
          if (a.hasAttribute("data-file")) {
            // A file opens on a plain click (X30).
            const link = { file: a.getAttribute("data-file"), line: a.getAttribute("data-line") };
            const target = files && fileToOpen(link, files.cwd, { selecting: window.getSelection()?.isCollapsed === false });
            if (target) openFileTab(files.host, files.wsId, target.path, target.line);
            return;
          }
          const url = linkToOpen(a.getAttribute("href"), { metaKey: e.metaKey, keyboard: e.detail === 0 });
          if (url) open(url);
        }}
        onMouseOver={(e) => {
          const a = anchorOf(e);
          const url = a && openableUrl(a.getAttribute("href"));
          if (!a || !url) return;
          keep();
          setLink({ url, rect: a.getBoundingClientRect() });
        }}
        onMouseOut={(e) => {
          const a = anchorOf(e);
          if (a && !a.contains(e.relatedTarget as Node | null)) hide();
        }}
      />
      {link &&
        createPortal(
          <div
            className="fixed z-[60] flex items-center gap-0.5 rounded-lg border border-border-strong bg-[#232323] p-0.5 shadow-2xl"
            style={linkToolbarPosition(link.rect, { width: window.innerWidth, height: window.innerHeight })}
            onMouseEnter={keep}
            onMouseLeave={hide}
          >
            <button
              title="Open in browser (⌘-click)"
              className="flex h-6 w-6 items-center justify-center rounded-md text-muted hover:bg-hover hover:text-fg"
              onClick={() => {
                open(link.url);
                setLink(null);
              }}
            >
              <ExternalLink size={13} />
            </button>
            <button
              title="Copy link"
              className="flex h-6 w-6 items-center justify-center rounded-md text-muted hover:bg-hover hover:text-fg"
              onClick={() => {
                navigator.clipboard.writeText(link.url).then(() => {
                  toast("Copied link");
                  setLink(null);
                }, errorToast);
              }}
            >
              <Copy size={13} />
            </button>
          </div>,
          document.body,
        )}
    </>
  );
});

export function toolIcon(name: string) {
  const n = name.toLowerCase();
  if (n === "bash" || n === "shell") return Terminal;
  if (n === "read") return FileText;
  if (["edit", "write", "multiedit", "notebookedit"].includes(n)) return FilePen;
  if (n === "grep" || n === "glob") return Search;
  if (n.startsWith("web")) return Globe;
  if (n === "task" || n === "agent") return Bot;
  if (n === "todowrite") return ListTodo;
  if (n === "askuserquestion") return MessageCircleQuestionMark;
  if (n === "exitplanmode") return ClipboardList;
  return Wrench;
}

export function StatusMark({ status }: { status: ToolCall["status"] }) {
  if (status === "running") return <Loader2 size={13} className="spin text-muted" />;
  if (status === "ok") return <Check size={13} className="text-faint" />;
  if (status === "denied") return <Ban size={13} className="text-blocked" />;
  return <X size={13} className="text-error" />;
}

const DIFF_ROW = {
  add: { sign: "+", cls: "bg-[#14301d] text-[#9fe0b0]" },
  del: { sign: "-", cls: "bg-[#3a1719] text-[#f2a7a7]" },
  context: { sign: " ", cls: "text-muted" },
  hunk: { sign: "", cls: "text-faint" },
};

function DiffLines({ diff }: { diff: string }) {
  const rows = useMemo(() => diffRows(diff), [diff]);
  return rows.map((r, i) => (
    <div key={i} className={cx("whitespace-pre-wrap break-all px-3", DIFF_ROW[r.kind].cls)}>
      {DIFF_ROW[r.kind].sign}
      {/* Escaped by diffRows; only highlight.js spans remain. */}
      <span dangerouslySetInnerHTML={{ __html: r.html || (r.kind === "hunk" ? " " : "") }} />
    </div>
  ));
}

export function DiffBlock({ diff }: { diff: string }) {
  return (
    <pre className="code-hl selectable max-h-[340px] overflow-auto rounded-md border border-border bg-[#161616] py-1.5 font-mono ui-text-12 leading-[1.55]">
      <DiffLines diff={diff} />
    </pre>
  );
}

const TONE: Record<Tone, string> = { add: "text-add", del: "text-del", dim: "text-faint", error: "text-error", warn: "text-blocked", ok: "text-add", accent: "text-accent" };

/** A shell or Grep call's output, coloured by its shape (X18). */
function CommandOutput({ output, view }: { output: string; view: OutputView }) {
  if (!view) return output.trim() || "(no output)";
  if (view.kind === "diff") return <div className="-mx-3"><DiffLines diff={view.diff} /></div>;
  if (view.kind === "code") {
    // Escaped by highlight.js; only its spans remain.
    return view.html.map((html, i) => <div key={i} dangerouslySetInnerHTML={{ __html: html || " " }} />);
  }
  return view.lines.map((line, i) => (
    <div key={i}>
      {line.map((seg, j) => (seg.tone ? <span key={j} className={TONE[seg.tone]}>{seg.text}</span> : seg.text))}
      {line.every((seg) => !seg.text) && " "}
    </div>
  ));
}

/** A Read's numbered lines with the numbers in a gutter and the code coloured (X17). */
function ReadBlock({ rows }: { rows: { n: number; html: string }[] }) {
  return (
    <pre className="code-hl selectable max-h-[300px] overflow-auto rounded-md border border-border bg-[#161616] py-2 font-mono ui-text-12 leading-[1.5] text-muted">
      {rows.map((r) => (
        <div key={r.n} className="flex">
          <span className="w-12 shrink-0 select-none pr-3 text-right text-faint">{r.n}</span>
          {/* Escaped by readRows; only highlight.js spans remain. */}
          <span className="min-w-0 flex-1 whitespace-pre-wrap break-all pr-3" dangerouslySetInnerHTML={{ __html: r.html }} />
        </div>
      ))}
    </pre>
  );
}

export function ToolRow({ id, tool, cwd }: { id: string; tool: ToolCall; cwd: string }) {
  const [open, setOpen] = useState(false);
  const Icon = toolIcon(tool.name);
  const stat = tool.diff ? diffStat(tool.diff) : null;
  const raw = toolCommand(tool);
  // A routed command (X62) shows as the agent wrote it, with where it ran.
  const command = raw && shownCommand(raw);
  const where = useContext(FileLinks);
  const job = useToolJob(where?.host ?? "", where?.wsId ?? "", id, !!raw);
  const chip = raw ? bashChip(job, raw, tool.output) : null;
  const plan = planOf({ tool: tool.name, input: tool.input });
  const expandable = !!(tool.diff || tool.output || command || plan);
  const view = useMemo(() => (open ? toolOutputView(tool) : null), [open, tool]);
  return (
    <div className="group">
      <button
        className={cx("flex w-full min-w-0 items-center gap-2 rounded-md px-2 py-1 text-left ui-text-13", expandable && "hover:bg-hover")}
        onClick={() => expandable && setOpen(!open)}
      >
        <Icon size={14} className="shrink-0 text-muted" />
        <span className="shrink-0 font-medium text-fg">{tool.name}</span>
        <span className={cx("min-w-0 truncate font-mono ui-text-12.5", tool.status === "denied" ? "text-faint line-through" : "text-muted")}>{rel(raw ? shownCommand(tool.summary) : tool.summary, cwd)}</span>
        {chip && (
          <span
            role={job ? "link" : undefined}
            title={job ? "Show in Jobs" : undefined}
            onClick={(e) => {
              if (!job) return;
              e.stopPropagation();
              openJobs(job.id);
            }}
            className={cx("flex shrink-0 items-center gap-1 rounded bg-raised px-1.5 py-px ui-text-12", chip.rerun ? "text-blocked" : "text-muted", job && "hover:text-fg")}
          >
            <WorkerIcon icon={chip.icon} />
            {chip.text}
          </span>
        )}
        {stat && (stat.add > 0 || stat.del > 0) && (
          <span className="shrink-0 font-mono ui-text-12">
            <span className="text-add">+{stat.add}</span> <span className="text-del">−{stat.del}</span>
          </span>
        )}
        <span className="ml-auto flex shrink-0 items-center gap-1.5">
          {expandable && (open ? <ChevronDown size={13} className="text-faint" /> : <ChevronRight size={13} className="text-faint opacity-0 group-hover:opacity-100" />)}
          <StatusMark status={tool.status} />
        </span>
      </button>
      {open && (
        <div className="mb-2 ml-6 mt-1">
          {tool.diff ? (
            <DiffBlock diff={tool.diff} />
          ) : plan ? (
            <>
              <div className="max-h-[420px] overflow-auto rounded-md border border-border bg-[#161616] px-3 py-2">
                <Markdown text={plan.plan} />
              </div>
              {tool.output?.trim() && (
                <pre className="selectable mt-1 max-h-[300px] overflow-auto whitespace-pre-wrap break-all rounded-md border border-border bg-[#161616] px-3 py-2 font-mono ui-text-12 leading-[1.5] text-muted">
                  {tool.output.trim()}
                </pre>
              )}
            </>
          ) : view?.kind === "read" ? (
            <ReadBlock rows={view.rows} />
          ) : (
            <div className="overflow-hidden rounded-md border border-border bg-[#161616] font-mono ui-text-12 leading-[1.5]">
              {command && (
                <pre className={cx("selectable max-h-[200px] overflow-auto whitespace-pre-wrap break-all px-3 py-2 text-fg", (tool.output || tool.status !== "running") && "border-b border-border")}>
                  <span className="select-none text-faint">$ </span>
                  {command}
                </pre>
              )}
              {(tool.output || tool.status !== "running") && (
                <pre className="code-hl selectable max-h-[300px] overflow-auto whitespace-pre-wrap break-all px-3 py-2 text-muted">
                  <CommandOutput output={tool.output ?? ""} view={view} />
                </pre>
              )}
            </div>
          )}
        </div>
      )}
    </div>
  );
}

/** A thought, shown in full: it carries the agent's reasoning. Click to fold it to one line. */
export function Thinking({ item }: { item: ChatItem }) {
  const [open, setOpen] = useState(true);
  if (item.partial) return <div className="chat-shimmer px-2 py-1 ui-text-13">Thinking…</div>;
  if (!item.text.trim()) return null;
  return (
    <div className="group">
      <button aria-expanded={open} className="flex w-full min-w-0 items-center gap-2 rounded-md px-2 py-1 text-left ui-text-13 hover:bg-hover" onClick={() => setOpen(!open)}>
        <Brain size={14} className="shrink-0 text-muted" />
        <span className="shrink-0 font-medium text-fg">Thinking</span>
        {!open && <span className="min-w-0 truncate text-muted">{thinkingPreview(item.text)}</span>}
        <span className="ml-auto flex shrink-0 items-center">
          {open ? <ChevronDown size={13} className="text-faint opacity-0 group-hover:opacity-100" /> : <ChevronRight size={13} className="text-faint" />}
        </span>
      </button>
      {open && <div className="selectable mb-2 ml-6 mt-1 whitespace-pre-wrap border-l border-border pl-3 ui-text-13 italic leading-relaxed text-muted">{thinkingBody(item.text)}</div>}
    </div>
  );
}

/** A run of tool calls folded into one row (X14); click to show the calls. */
export function ToolGroup({ tools, cwd }: { tools: ChatItem[]; cwd: string }) {
  const [open, setOpen] = useState(false);
  const status = toolGroupStatus(tools);
  const icons = [...new Set(tools.map((t) => toolIcon(t.tool?.name ?? "")))].slice(0, 4);
  return (
    <div>
      <button aria-expanded={open} className="flex items-center gap-1.5 rounded-md px-2 py-1 ui-text-13 text-muted hover:text-fg" onClick={() => setOpen(!open)}>
        {open ? <ChevronDown size={13} /> : <ChevronRight size={13} />}
        <span>{toolGroupLabel(tools.length)}</span>
        {icons.map((Icon, i) => (
          <Icon key={i} size={13} className="text-faint" />
        ))}
        {status !== "ok" && <StatusMark status={status} />}
      </button>
      {open && (
        <div className="ml-2">
          {tools.map((t) => t.tool && <ToolRow key={t.id} id={t.id} tool={t.tool} cwd={cwd} />)}
        </div>
      )}
    </div>
  );
}

/** Response time, end time and copy under a turn's final message (X16). */
function TurnFooter({ turn, text }: { turn: TurnTime; text: string }) {
  return (
    <div className="mt-1.5 flex items-center gap-1.5 ui-text-12 text-faint">
      <span>{turnFooter(turn, Date.now())}</span>
      <button
        title="Copy final message"
        aria-label="Copy final message"
        className="flex h-5 w-5 items-center justify-center rounded-md hover:bg-hover hover:text-fg"
        onClick={() => void navigator.clipboard.writeText(text).then(() => toast("Copied message"), errorToast)}
      >
        <Copy size={12} />
      </button>
    </div>
  );
}

/** An agent's error. A failed login offers Sign in… for the workspace's Claude profile (X33). */
function ErrorItem({ item }: { item: ChatItem }) {
  const where = useContext(ProfileWorkspace);
  const host = where?.host ?? "";
  const ws = useStore((s) => s.workspaces[host]?.find((w) => w.id === where?.wsId));
  const profiles = useStore((s) => s.profiles[host]);
  const [auth, setAuth] = useState(false);
  const signIn = where ? signInFor(item, ws, profiles ?? []) : null;
  return (
    <div className="my-1 flex items-start gap-3 rounded-md border border-[#5a2a2e] bg-[#2a1416] px-3 py-2 ui-text-13 text-[#f2a7a7]">
      <div className="selectable min-w-0 flex-1 whitespace-pre-wrap">{item.text}</div>
      {signIn && (
        <Button size="sm" className="shrink-0" onClick={() => setAuth(true)}>
          Sign in…
        </Button>
      )}
      {auth && signIn && <ClaudeAuthDialog host={host} profile={signIn.profile} onClose={() => setAuth(false)} />}
    </div>
  );
}

export const ChatItemView = memo(function Item({ item, cwd }: { item: ChatItem; cwd: string }) {
  switch (item.kind) {
    case "user": {
      // Sent by auto-fix, not the user (X117).
      const fix = autoFixMessage(item.text);
      return (
        <div className="flex flex-col items-end gap-1 py-1">
          {fix !== null && (
            <span className="flex items-center gap-1 ui-text-11.5 text-muted">
              <Wrench size={11} />
              Auto-fix
            </span>
          )}
          <div className="min-w-0 max-w-[85%] break-words rounded-2xl rounded-br-md bg-raised px-3.5 py-2">
            <Markdown text={fix ?? item.text} kind="user" />
          </div>
        </div>
      );
    }
    case "assistant":
      return item.text ? (
        <div className="px-2 py-1">
          <Markdown text={item.text} />
          {item.turn && <TurnFooter turn={item.turn} text={item.text} />}
        </div>
      ) : null;
    case "thinking":
      return <Thinking item={item} />;
    case "tool":
      return item.tool ? <ToolRow id={item.id} tool={item.tool} cwd={cwd} /> : null;
    case "error":
      return <ErrorItem item={item} />;
    default:
      return <div className="py-1 text-center ui-text-12 text-faint">{item.text}</div>;
  }
});

/** An AskUserQuestion with questions we can render; anything else gets the plain card. */
const isQuestion = (ask: PermissionAsk) => ask.tool === "AskUserQuestion" && askQuestions(ask.input).length > 0;

/** `agent` names the subagent that asks (X42), on a line of its own. In a channel (`approval`) it is approved or rejected, never always allowed. */
export function PermissionCard({ ask, cwd, agent, approval, onAnswer }: { ask: PermissionAsk; cwd: string; agent?: string | null; approval?: boolean; onAnswer: (decision: "allow" | "always" | "deny") => void }) {
  const Icon = toolIcon(ask.tool);
  const detail = ask.diff || ["Bash", "Write", "Edit", "MultiEdit", "Read"].includes(ask.tool) ? null : JSON.stringify(ask.input, null, 2);
  return (
    <div className="moonlet-card-in my-2 rounded-xl border border-[#5c4a1e] bg-[#1d1a12] p-3">
      {agent && (
        <div className="mb-2 flex min-w-0 items-center gap-1.5 ui-text-12 text-muted" title={agent}>
          <Bot size={13} className="shrink-0" />
          <span className="shrink-0">Agent</span>
          <span className="min-w-0 truncate text-fg">{agent}</span>
        </div>
      )}
      <div className="mb-2 flex items-center gap-2 ui-text-13">
        <ShieldAlert size={15} className="text-blocked" />
        <span className="font-medium">Allow {ask.tool}?</span>
      </div>
      <div className="mb-2 flex min-w-0 items-start gap-2 rounded-md bg-[#141414] px-2.5 py-2">
        <Icon size={14} className="mt-[2px] shrink-0 text-muted" />
        <code className="selectable min-w-0 whitespace-pre-wrap break-all font-mono ui-text-12.5 text-fg">{rel(askText(ask), cwd) || ask.tool}</code>
      </div>
      {ask.diff && (
        <div className="mb-2">
          <DiffBlock diff={ask.diff} />
        </div>
      )}
      {detail && detail !== "{}" && <pre className="selectable mb-2 max-h-40 overflow-auto rounded-md bg-[#141414] px-2.5 py-2 font-mono ui-text-11.5 text-muted">{detail}</pre>}
      {ask.reason && !ask.summary.endsWith(ask.reason) && <div className="mb-2 ui-text-12.5 text-muted">{ask.reason}</div>}
      <div className="flex gap-1.5">
        <Button variant="primary" onClick={() => onAnswer("allow")}>
          {approval ? "Approve" : "Allow"}
        </Button>
        {ask.can_always && !approval && <Button onClick={() => onAnswer("always")}>Always allow</Button>}
        <Button variant="ghost" className="ml-auto" onClick={() => onAnswer("deny")}>
          {approval ? "Reject" : "Deny"}
        </Button>
      </div>
    </div>
  );
}

/** "Launched N agents", one row per Agent call (X42). */
function LaunchedCard({ tools, rows }: { tools: ChatItem[]; rows: AgentRow[] }) {
  const list = launchedRows(tools, rows);
  return (
    <div className="my-2 overflow-hidden rounded-xl border border-border bg-panel">
      <div className="flex h-9 items-center border-b border-border px-3.5 ui-text-13">
        <span className="font-medium text-fg">Launched {agentCount(list.length)}</span>
        <button className="ml-auto ui-text-12.5 text-accent hover:text-accent-2" onClick={() => openAgents()}>
          Show in panel
        </button>
      </div>
      {list.map((r) => (
        <div key={r.key} role="button" className="flex h-8 cursor-default items-center gap-2.5 px-3.5 hover:bg-panel-2" onClick={() => r.agent && openAgents(r.agent)}>
          <StateGlyph state={r.state ? AGENT_STATE[r.state].glyph : "idle"} size={12} />
          <span className="min-w-0 flex-1 truncate ui-text-13 text-fg">{r.description}</span>
          {r.state && <span className={cx("shrink-0 ui-text-12.5", AGENT_STATE[r.state].text)}>{r.label}</span>}
          <span className="w-10 shrink-0 text-right font-mono ui-text-12 tabular-nums text-faint">{r.elapsed}</span>
        </div>
      ))}
    </div>
  );
}

/** The brief the main agent gave a subagent (X42), as formatted text. */
export function BriefCard({ text, className }: { text: string; className?: string }) {
  return (
    <div className={cx("rounded-lg border border-border bg-panel-2 px-3.5 py-3", className)}>
      <Markdown text={text} kind="brief" />
    </div>
  );
}

/** An agent that finished or failed, or a whole batch that ended (X42). */
function AgentNoteView({ note }: { note: AgentNote }) {
  const [brief, setBrief] = useState(false);
  if (note.kind === "all") {
    return (
      <div className="my-2 flex h-10 items-center gap-2.5 rounded-xl border border-border bg-panel px-3.5 ui-text-13">
        <StateGlyph state="done" size={12} />
        <span className="text-fg">
          {note.title} <span className="text-faint">in {note.clock}</span>
        </span>
        {note.diff && <span className="font-mono ui-text-12 tabular-nums text-muted">{note.diff}</span>}
        <Button size="sm" className="ml-auto" onClick={openChanges}>
          Review changes
        </Button>
      </div>
    );
  }
  const a = note.agent;
  const failed = a.status === "failed";
  return (
    <div className="my-2" data-agent-note={a.description}>
      <div className="flex items-center gap-2.5 ui-text-13">
        <StateGlyph state={failed ? "error" : "done"} size={12} />
        <span className="min-w-0 truncate text-fg">{a.description}</span>
        <span className={failed ? "text-error" : "text-faint"}>{failed ? "failed" : "finished"}</span>
        <span className="ml-auto flex shrink-0 items-center gap-3">
          {a.prompt.trim() && (
            <button className="flex items-center gap-0.5 ui-text-12.5 text-muted hover:text-fg" aria-expanded={brief} onClick={() => setBrief(!brief)}>
              {brief ? <ChevronDown size={13} /> : <ChevronRight size={13} />}
              Brief
            </button>
          )}
          <span className="font-mono ui-text-12 tabular-nums text-faint">{clock(agentMs(a, Date.now()))}</span>
        </span>
      </div>
      {brief && <BriefCard text={a.prompt} className="ml-[22px] mt-2" />}
      {(failed ? a.error : a.report) && (
        <div className={cx("selectable ml-[5px] mt-1.5 border-l-2 border-border pl-4 ui-text-13 leading-[1.6]", failed && "text-error")}>
          {failed ? a.error : <Markdown text={a.report ?? ""} />}
        </div>
      )}
    </div>
  );
}

/** Colour of a plan's status (X24), shared with the Plan tab. */
export const PLAN_TONE_TEXT = { blocked: "text-blocked", accent: "text-accent", muted: "text-muted", done: "text-done" } as const;
export const PLAN_TONE_BG = { blocked: "bg-blocked", accent: "bg-accent", muted: "bg-muted", done: "bg-done" } as const;

/** Claude's latest plan (X20, X24): its status and title, the approval
 *  buttons while it waits, and a way to the Plan tab, which shows the text. */
export function PlanCard({
  view,
  approveMode,
  showOpen,
  onOpen,
  onChoose,
}: {
  view: PlanView;
  approveMode: PlanApproveMode;
  showOpen: boolean;
  onOpen: () => void;
  onChoose: (choice: PlanChoice) => void;
}) {
  const l = planLabels(view.status, view.mode);
  const waiting = view.status === "pending";
  return (
    <div
      className={cx(
        "moonlet-card-in my-2 flex flex-col gap-2.5 rounded-[10px] border bg-panel px-3.5 py-3",
        waiting ? "border-[color-mix(in_oklab,var(--color-blocked)_40%,var(--color-border))]" : "border-border",
      )}
    >
      <div className="flex items-center gap-2.5">
        <FileText size={15} className={cx("shrink-0", PLAN_TONE_TEXT[l.tone])} />
        <div className="flex min-w-0 flex-1 flex-col gap-0.5">
          <div className={cx("ui-text-12", PLAN_TONE_TEXT[l.tone])}>{l.card}</div>
          <div className="truncate font-semibold">{view.title}</div>
        </div>
        {showOpen && (
          <Button size="sm" variant="ghost" onClick={onOpen}>
            Open plan →
          </Button>
        )}
      </div>
      {waiting && view.askId && (
        <div className="flex flex-wrap items-center gap-1.5 border-t border-border pt-2.5">
          <Button size="sm" variant="primary" onClick={() => onChoose("approve")}>
            {planApproveLabel(approveMode)}
          </Button>
          <Button size="sm" onClick={() => onChoose("ask")}>
            Approve, ask before edits
          </Button>
          <Button size="sm" variant="ghost" className="ml-auto" onClick={() => onChoose("keepPlanning")}>
            Keep planning
          </Button>
        </div>
      )}
    </div>
  );
}

/** Claude's AskUserQuestion: pick options or type an answer, then Submit. */
export function QuestionCard({ ask, onAnswer }: { ask: PermissionAsk; onAnswer: (decision: "allow" | "deny", answers?: Record<string, string>) => void }) {
  const qs = useMemo(() => askQuestions(ask.input), [ask.input]);
  const [picks, setPicks] = useState<QuestionPick[]>(() => qs.map(() => ({ labels: [], other: "" })));
  const answers = questionAnswers(qs, picks);
  const set = (i: number, p: Partial<QuestionPick>) => setPicks((ps) => ps.map((x, j) => (j === i ? { ...x, ...p } : x)));
  const pick = (i: number, label: string) => {
    const q = qs[i];
    const cur = picks[i].labels;
    if (!q.multiSelect) return set(i, { labels: [label], other: "" });
    // Keep the options' order.
    set(i, { labels: q.options.map((o) => o.label).filter((l) => (l === label ? !cur.includes(l) : cur.includes(l))) });
  };
  return (
    <div className="moonlet-card-in my-2 rounded-xl border border-[#5c4a1e] bg-[#1d1a12] p-3">
      <div className="mb-2 flex items-center gap-2 ui-text-13">
        <MessageCircleQuestionMark size={15} className="text-blocked" />
        <span className="font-medium">{qs.length > 1 ? `${agentLabel("claude")} has ${qs.length} questions` : `${agentLabel("claude")} has a question`}</span>
      </div>
      {qs.map((q, i) => (
        <div key={i} className="mb-3">
          <div className="mb-1.5 flex items-start gap-2">
            {q.header && <span className="mt-[1px] shrink-0 rounded bg-[#141414] px-1.5 py-0.5 ui-text-11 text-muted">{q.header}</span>}
            <span className="selectable ui-text-13 text-fg">{q.question}</span>
          </div>
          <div className="flex flex-col gap-1">
            {q.options.map((o) => {
              const on = picks[i].labels.includes(o.label);
              return (
                <button
                  key={o.label}
                  aria-pressed={on}
                  className={cx(
                    "flex items-start gap-2 rounded-md border px-2.5 py-1.5 text-left transition-colors",
                    on ? "border-accent bg-hover" : "border-border-strong bg-[#141414] hover:bg-hover",
                  )}
                  onClick={() => pick(i, o.label)}
                >
                  <span
                    className={cx(
                      "mt-[3px] flex h-3 w-3 shrink-0 items-center justify-center border",
                      q.multiSelect ? "rounded-[3px]" : "rounded-full",
                      on ? "border-accent bg-accent" : "border-border-strong",
                    )}
                  >
                    {on && q.multiSelect && <Check size={9} className="text-bg" />}
                  </span>
                  <span className="min-w-0">
                    <span className="block ui-text-12.5 text-fg">{o.label}</span>
                    {o.description && <span className="block ui-text-12 text-muted">{o.description}</span>}
                  </span>
                </button>
              );
            })}
            <input
              className={inputCls}
              value={picks[i].other}
              placeholder="Other…"
              aria-label={`Other answer: ${q.question}`}
              onChange={(e) => set(i, q.multiSelect ? { other: e.target.value } : { other: e.target.value, labels: [] })}
              onKeyDown={(e) => e.key === "Enter" && answers && onAnswer("allow", answers)}
            />
          </div>
        </div>
      ))}
      <div className="flex gap-1.5">
        <Button variant="primary" disabled={!answers} onClick={() => answers && onAnswer("allow", answers)}>
          Submit
        </Button>
        <Button variant="ghost" className="ml-auto" onClick={() => onAnswer("deny")}>
          Skip
        </Button>
      </div>
    </div>
  );
}

// ------------------------------------------------------------ queued messages (X49)

/** A line of the queued area, its command in mono. */
function LineText({ line }: { line: Line }) {
  return (
    <span>
      {line.text}
      {line.command && (
        <>
          {" "}
          <span className="font-mono ui-text-11.5">{line.command}</span>
        </>
      )}
      {line.tail && (line.tail.startsWith("…") ? line.tail : ` ${line.tail}`)}
    </span>
  );
}

/** "Interrupted by you · pnpm stack:check stopped at 8:12" between a stopped turn and what follows. */
function InterruptedDivider({ line }: { line: Line }) {
  return (
    <div className="py-1.5 text-center ui-text-12 text-faint">
      {line.text} <span className="font-mono">{line.command}</span> {line.tail}
    </div>
  );
}

/**
 * Messages Claude has not read yet, after the transcript, with Send now
 * and Ask aside under the last. `onRing` rings the running command's row
 * while Send now would stop it.
 */
function QueuedArea({
  queued,
  running,
  onSendNow,
  onAside,
  onRing,
}: {
  queued: QueuedMessage[];
  running: Running | null;
  onSendNow: () => void;
  /** Absent where an aside has no place to show. */
  onAside?: () => void;
  onRing: (ring: boolean) => void;
}) {
  const [hover, setHover] = useState(false);
  const now = useNow(hover);
  const { line, tone, ring } = queuedHeader(queued, running, hover ? sendNowWarning(running, now) : null);
  const sending = tone === "sending";
  useEffect(() => onRing(ring), [ring]); // eslint-disable-line react-hooks/exhaustive-deps
  useEffect(() => () => onRing(false), []); // eslint-disable-line react-hooks/exhaustive-deps
  return (
    <section aria-label="Queued messages" className="moonlet-card-in flex flex-col items-end gap-1.5 pb-0.5 pt-2.5">
      <div className={cx("flex items-center gap-1.5 ui-text-12", sending ? "text-muted" : tone === "warn" ? "text-blocked" : "text-faint")}>
        {sending ? <Loader2 size={12} className="spin text-accent" /> : tone === "warn" ? <Square size={9} fill="currentColor" /> : <Clock size={12} />}
        <LineText line={line} />
      </div>
      {queued.map((q) => (
        <div key={q.id} className="selectable max-w-[85%] whitespace-pre-wrap break-words rounded-[16px_16px_6px_16px] border border-dashed border-[#3a3a3a] px-[13px] py-[7px] ui-text-14 leading-relaxed text-[#b8b8b8]">
          {q.text}
        </div>
      ))}
      {!sending && (
        <div className="flex items-center gap-1">
          <span className="inline-flex" onMouseEnter={() => setHover(true)} onMouseLeave={() => setHover(false)}>
            <Button size="sm" variant="subtle" title={running ? `Stops ${running.summary} and sends this now` : "Interrupts Claude's reply and sends this now"} onClick={onSendNow}>
              <CornerDownLeft size={12} /> {sendNowLabel(queued)}
            </Button>
          </span>
          {onAside && (
            <Button size="sm" variant="ghost" title="Answer on the side without touching the running turn" onClick={onAside}>
              <MessageSquareDashed size={12} /> Ask aside
            </Button>
          )}
        </div>
      )}
    </section>
  );
}

function AsideCard({ aside, onRequeue, onClose }: { aside: Aside; onRequeue: () => void; onClose: () => void }) {
  const done = !!(aside.answer || aside.error);
  return (
    <section aria-label="Aside" className="moonlet-card-in mt-3 flex flex-col gap-2.5 rounded-xl border border-border-strong bg-panel-2 py-2.5 pl-3.5 pr-2.5">
      <div className="flex h-6 items-center gap-2 ui-text-12 text-muted">
        <MessageSquareDashed size={13} className="text-accent" />
        <span className="font-medium text-fg">Aside</span>
        <span>Not added to the session · can't run tools</span>
        <span className="flex-1" />
        <IconButton title="Close aside (esc)" onClick={onClose}>
          <X size={14} />
        </IconButton>
      </div>
      <div className="selectable whitespace-pre-wrap break-words ui-text-14 leading-normal">{aside.question}</div>
      {aside.answer ? (
        <div className="ui-text-13.5 leading-[1.55]">
          <Markdown text={aside.answer.text} />
        </div>
      ) : aside.error ? (
        <div className="selectable whitespace-pre-wrap ui-text-13 text-[#f2a7a7]">{aside.error}</div>
      ) : (
        <div className="flex items-center gap-2 ui-text-13">
          <Loader2 size={12} className="spin text-accent" />
          <span className="chat-shimmer">Answering from the conversation</span>
        </div>
      )}
      {done && (
        <div className="flex items-center gap-1 pt-0.5">
          {aside.answer && <span className="font-mono ui-text-11.5 text-faint">{asideFooter(aside.answer)}</span>}
          <span className="flex-1" />
          <Button size="sm" variant="ghost" title="Put it back in the queue for the main session" onClick={onRequeue}>
            Queue for Claude
          </Button>
          <Button size="sm" variant="subtle" onClick={onClose}>
            Close
          </Button>
        </div>
      )}
    </section>
  );
}

// ------------------------------------------------------------ editor

/** The rows of a `/` or `@` menu by an input: the highlighted one is
 *  `sel`, and a row is picked on mouse down so the input keeps its focus
 *  (the chat's input, and the new-session composer's prompt, X111). */
export function CompletionRows({ rows, sel, onPick }: { rows: SlashRow[]; sel: number; onPick: (value: string) => void }) {
  return rows.map((o, i) => (
    <button
      key={o.value}
      className={cx("flex w-full items-center gap-2 truncate rounded-md px-2.5 py-1.5 text-left font-mono ui-text-12.5", i === sel ? "bg-hover text-fg" : "text-muted")}
      onMouseDown={(e) => {
        e.preventDefault();
        onPick(o.value);
      }}
    >
      {o.value.startsWith("@") ? <FileText size={13} className="shrink-0 text-faint" /> : <SquareTerminal size={13} className="shrink-0 text-faint" />}
      <span className={cx("truncate", o.hint && "w-[170px] shrink-0")}>{o.value}</span>
      {o.hint && <span className="min-w-0 truncate font-sans text-muted">{o.hint}</span>}
    </button>
  ));
}

function ChatEditor({
  host,
  id,
  draftKey,
  root,
  commands,
  working,
  focused,
  onSend,
  onStop,
  onCycleMode,
  scale,
  placeholder,
  focusSignal = 0,
  onCancel,
  onAttach,
  onAside,
  handle,
  top,
  layout,
  designSlash = null,
  refuse = null,
  onPickArtifact,
}: {
  host: string;
  /** The chat terminal, whose unsent text survives a session switch. */
  id: number;
  /** Where text sent from elsewhere waits (`agentDrafts`, T8). */
  draftKey: string;
  root: string;
  commands: string[];
  working: boolean;
  focused: boolean;
  onSend: (text: string, images: ChatImage[]) => void;
  onStop: () => void;
  /** Shift+Tab; absent for agents without a permission mode. */
  onCycleMode?: () => void;
  /** Text scale (see uiScale): the height is re-measured when it changes. */
  scale: number;
  placeholder: string;
  /** Focuses the editor each time it changes, such as Keep planning (X24). */
  focusSignal?: number;
  /** Escape in the empty editor, before it would stop the agent. */
  onCancel?: () => void;
  /** A row inside the input's card, above the text: the agents strip (X42). */
  top?: React.ReactNode;
  /** ⌘U: attach files (X29). */
  onAttach?: () => void;
  /** ⌥↵: ask the typed text aside instead of queueing it (X49). */
  onAside?: (text: string) => void;
  /** Lets the `+` menu edit the input (X29). */
  handle?: Ref<EditorHandle>;
  /** What fits at the chat column's width (X51). */
  layout: InputLayout;
  /** In a session's chat: the slash menu lists /moonlet-design's three
   *  forms, over a footer naming the design system it will use once that
   *  is known (X65). */
  designSlash?: { footer: string | null } | null;
  /** Why nothing can be sent now, said instead of sending, keeping the
   *  text: a copy whose member is away (X88). */
  refuse?: string | null;
  /** In a session's chat: @ lists plans and designs too, and picking one
   *  adds it to the next message (X114). */
  onPickArtifact?: (row: ArtifactRow) => void;
}) {
  const [text, setTextState] = useState(() => chatDraft(host, id));
  const setText = (v: string) => {
    saveChatDraft(host, id, v);
    setTextState(v);
  };
  const [caret, setCaret] = useState(text.length);
  const [files, setFiles] = useState<string[] | null>(null);
  const [sel, setSel] = useState(0);
  const [dismissed, setDismissed] = useState<number | null>(null);
  const [walk, setWalk] = useState<number | null>(null);
  const [images, setImages] = useState<ChatImage[]>([]);
  // The relaunch into a newer bundle waits while images wait to be sent (X69).
  useEffect(() => {
    noteChatAttachments(host, id, images.length);
    return () => noteChatAttachments(host, id, 0);
  }, [host, id, images.length]);
  const ta = useRef<HTMLTextAreaElement>(null);
  const history = promptHistory();

  // A restored draft continues from its end.
  useLayoutEffect(() => {
    ta.current?.setSelectionRange(text.length, text.length);
  }, []); // eslint-disable-line react-hooks/exhaustive-deps

  useEffect(() => {
    if (focused) ta.current?.focus();
  }, [focused]);

  useEffect(() => {
    if (focusSignal) ta.current?.focus();
  }, [focusSignal]);

  // A command block sent from a shell (T8) joins whatever is being typed.
  const draft = useStore((s) => s.agentDrafts[draftKey]);
  useEffect(() => {
    if (!draft) return;
    setText(joinDraft(text, draft));
    useStore.setState((s) => {
      const agentDrafts = { ...s.agentDrafts };
      delete agentDrafts[draftKey];
      return { agentDrafts };
    });
    ta.current?.focus();
  }, [draft, draftKey, text]);

  // Text wraps differently when the chat's width changes, so a resize re-measures too (X51).
  const inputWidth = useWidth(ta, 0);
  useLayoutEffect(() => {
    const el = ta.current;
    if (!el) return;
    el.style.height = "0px";
    el.style.height = Math.min(el.scrollHeight, 260) + "px";
  }, [text, scale, inputWidth]);

  const token = activeToken(text, caret);
  useEffect(() => {
    if (token?.kind === "@" && files === null) void projectFiles(host, root).then(setFiles);
  }, [token?.kind, files, host, root]);
  // The @ picker's plans and designs, listed afresh as an @ starts (X114).
  const [atTab, setAtTab] = useState<AtTab>("all");
  const atOn = !!onPickArtifact && token?.kind === "@" && dismissed !== token.start;
  const atArtifacts = useAtArtifacts(atOn);
  useEffect(() => {
    if (!atOn) setAtTab("all");
  }, [atOn]);
  const at = useMemo(() => {
    if (!atOn || !token) return null;
    const input = { files: files ?? [], artifacts: atArtifacts };
    const { sections, totals } = atSections(input, token.query, atTab);
    return { sections, rows: atRows(sections), totals };
  }, [atOn, token?.query, files, atTab, atArtifacts]); // eslint-disable-line react-hooks/exhaustive-deps

  const menu = useMemo((): { rows: SlashRow[]; footer: string | null } => {
    if (!token || dismissed === token.start) return { rows: [], footer: null };
    if (token.kind === "/") return slashMenu(commands, text, token, designSlash);
    return { rows: fuzzyFilter(files ?? [], token.query, 8).map((f) => ({ value: "@" + f, hint: null })), footer: null };
  }, [token, dismissed, commands, files, text, designSlash]);
  const options = at ? at.rows.map((r) => ({ value: r.value, hint: null })) : menu.rows;
  useEffect(() => setSel(0), [options.length, token?.query, atTab]);

  const ghost = !options.length && walk === null && !text.includes("\n") ? suggest(history, text) : null;

  const set = (v: string, pos = v.length) => {
    setText(v);
    setCaret(pos);
    requestAnimationFrame(() => ta.current?.setSelectionRange(pos, pos));
  };

  useImperativeHandle(handle, () => {
    const apply = (r: { text: string; caret: number }) => {
      set(r.text, r.caret);
      ta.current?.focus();
    };
    return {
      slashCommand: (name) => apply(withSlashCommand(text, name)),
      mention: (...ms) => apply(ms.reduce((r, m) => withMention(r.text, r.caret, m), { text, caret })),
      addImages: (more) => {
        setImages((cur) => [...cur, ...more]);
        ta.current?.focus();
      },
    };
  });

  const accept = (choice: string) => {
    if (!token) return;
    const r = withCompletion(text, caret, token, choice);
    set(r.text, r.caret);
  };
  // A file goes in as @path; a plan or design leaves the text and goes as a chip (X114).
  const pickAt = (row: AtRow) => {
    if (!token) return;
    if (row.kind === "file") {
      const put = withFile(text, caret, token, row.value);
      return set(put.text, put.caret);
    }
    const r = withoutToken(text, caret, token);
    set(r.text, r.caret);
    if (row.artifact) onPickArtifact?.(row.artifact);
  };

  // Something to send: the send key lifts, and send goes ahead.
  const canSend = text.trim() !== "" || images.length > 0;
  const send = () => {
    if (!canSend) return;
    const t = text.trim();
    if (refuse) {
      toast(refuse);
      return;
    }
    if (t) rememberPrompt(t);
    onSend(t, images);
    setImages([]);
    setText("");
    setCaret(0);
    setWalk(null);
  };

  const onKeyDown = (e: React.KeyboardEvent<HTMLTextAreaElement>) => {
    if (e.nativeEvent.isComposing) return;
    const el = e.currentTarget;
    const atDoes = at ? atKey(e.key, e.shiftKey, at.rows.length) : null;
    if (atDoes) {
      e.preventDefault();
      if (atDoes === "next" || atDoes === "back") setAtTab((t) => nextAtTab(t, atDoes === "back"));
      else if (atDoes === "pick") pickAt(at!.rows[Math.min(sel, at!.rows.length - 1)]);
      // Closed, rows or none: Esc never goes on to stop the agent.
      else setDismissed(token?.start ?? null);
      return;
    }
    if (options.length) {
      if (e.key === "ArrowDown" || e.key === "ArrowUp") {
        e.preventDefault();
        setSel((s) => (s + (e.key === "ArrowDown" ? 1 : options.length - 1)) % options.length);
        return;
      }
      if ((e.key === "Tab" && !e.shiftKey) || (e.key === "Enter" && !e.shiftKey)) {
        e.preventDefault();
        accept(options[sel].value);
        return;
      }
      if (e.key === "Escape") {
        e.preventDefault();
        setDismissed(token?.start ?? null);
        return;
      }
    }
    if (e.key === "." && e.metaKey) {
      e.preventDefault();
      onStop();
    } else if (onAttach && isAttachShortcut(e)) {
      e.preventDefault();
      onAttach();
    } else if (e.key === "Tab" && e.shiftKey && onCycleMode) {
      e.preventDefault();
      onCycleMode();
    } else if (e.key === "Enter" && !e.shiftKey && !e.altKey) {
      e.preventDefault();
      send();
    } else if (e.key === "Enter" && e.altKey && onAside) {
      e.preventDefault();
      const t = text.trim();
      if (!t) return;
      onAside(t);
      setText("");
      setCaret(0);
      setWalk(null);
    } else if ((e.key === "Tab" || (e.key === "ArrowRight" && el.selectionStart === text.length)) && ghost) {
      e.preventDefault();
      set(text + (e.key === "ArrowRight" && e.altKey ? firstWord(ghost) : ghost));
    } else if (e.key === "ArrowUp" && !el.value.slice(0, el.selectionStart).includes("\n") && (text === "" || walk !== null)) {
      e.preventDefault();
      const next = walk === null ? history.length - 1 : walk - 1;
      if (next >= 0) {
        setWalk(next);
        set(history[next]);
      }
    } else if (e.key === "ArrowDown" && walk !== null && !el.value.slice(el.selectionEnd).includes("\n")) {
      e.preventDefault();
      const next = walk + 1;
      if (next >= history.length) {
        setWalk(null);
        set("");
      } else {
        setWalk(next);
        set(history[next]);
      }
    } else if (e.key === "Escape" && onCancel && !text) {
      e.preventDefault();
      onCancel();
    } else if (e.key === "Escape" && working && !text) {
      e.preventDefault();
      onStop();
    }
  };

  return (
    <div className="relative">
      {at && (
        <div className="absolute bottom-full left-0 z-30 mb-2 w-full max-w-[460px] overflow-hidden rounded-xl border border-border-strong bg-[#232323] p-1 shadow-2xl">
          <AtMenu sections={at.sections} totals={at.totals} tab={atTab} sel={sel} onPick={pickAt} onTab={setAtTab} />
        </div>
      )}
      {!at && options.length > 0 && (
        <div className="absolute bottom-full left-0 z-30 mb-2 w-full max-w-[520px] overflow-hidden rounded-xl border border-border-strong bg-[#232323] p-1 shadow-2xl">
          <CompletionRows rows={options} sel={sel} onPick={accept} />
          {menu.footer && (
            <p className="mt-1 flex items-center gap-2 border-t border-border px-2.5 pb-1 pt-2 ui-text-12 text-faint">
              <SwatchBook size={12} className="shrink-0" /> {menu.footer}
            </p>
          )}
        </div>
      )}
      {images.length > 0 && (
        <div className="mb-1.5 flex flex-wrap gap-1.5">
          {images.map((img, i) => (
            <span key={`${img.name}-${i}`} className="flex items-center gap-1.5 rounded-md border border-border-strong bg-panel py-1 pl-2 pr-1 font-mono ui-text-12 text-muted">
              <ImageIcon size={12} />
              {img.name}
              <button title={`Remove ${img.name}`} className="rounded p-0.5 hover:bg-hover hover:text-fg" onClick={() => setImages((cur) => cur.filter((_, j) => j !== i))}>
                <X size={11} />
              </button>
            </span>
          ))}
        </div>
      )}
      <div className="rounded-md border border-border-strong bg-panel has-[textarea:focus]:border-[#3a3a3a]">
        {top}
        {/* Two lines tall when empty (X51); the send button sits at the bottom. */}
        <div className={cx("relative flex items-start gap-2.5 pr-3", CARD_PAD[layout.insetX])}>
          <div className="relative min-w-0 flex-1 ui-text-14 leading-[1.5]">
            <div aria-hidden className="pointer-events-none absolute inset-0 whitespace-pre-wrap break-words text-transparent">
              {text}
              {ghost && <span className="text-faint">{ghost}</span>}
            </div>
            <textarea
              ref={ta}
              rows={2}
              spellCheck={false}
              value={text}
              placeholder={placeholder}
              onChange={(e) => {
                setText(e.target.value);
                setCaret(e.target.selectionStart);
                setDismissed(null);
                if (walk !== null) setWalk(null);
              }}
              onSelect={(e) => setCaret(e.currentTarget.selectionStart)}
              onKeyDown={onKeyDown}
              className="relative block min-h-[3em] w-full resize-none overflow-y-auto whitespace-pre-wrap break-words bg-transparent text-fg caret-accent outline-none placeholder:text-faint"
            />
          </div>
          {/* One text line tall at the bottom, so the hint and the send key sit
              centred on the last line (design chat-input, B2; its px, as the app's rem is 13.5 px). */}
          <div className="flex h-[1.5em] shrink-0 items-center gap-[10px] self-end ui-text-14">
            {onAside && layout.asideHint && (
              <span title="Ask aside (⌥↵): answered on the side, the turn keeps running" className="flex items-center gap-[6px] whitespace-nowrap ui-text-13 text-faint">
                <span className="text-muted">⌥↵</span> aside
              </span>
            )}
            {/* Quiet until there is something to send: then the arrow and the edge lift. */}
            <button
              title="Send (↵)"
              className={cx(
                "flex size-[24px] items-center justify-center rounded-[6px] border transition-colors hover:border-[#3a3a3a] hover:bg-hover hover:text-fg",
                canSend ? "border-[#3a3a3a] bg-raised text-fg" : "border-border-strong text-faint",
              )}
              onClick={send}
            >
              <CornerDownLeft size={13} strokeWidth={2} />
            </button>
          </div>
        </div>
      </div>
    </div>
  );
}

/** Tailwind classes for the X51 layout's px values. */
// The composer's sides in px, as the design gives them (X94); the app's rem is 13.5 px, not 16.
const PAD_X: Record<number, string> = { 24: "px-[24px]", 16: "px-[16px]", 12: "px-[12px]" };
const INSET_X: Record<number, string> = { 16: "pl-4", 12: "pl-3" };
/** The input card's padding by its inset: 14 px above and below, 11 px when compact. */
const CARD_PAD: Record<number, string> = { 16: "py-3.5 pl-4", 12: "py-[11px] pl-3" };

/**
 * The turn's status on its own line above the input (X51), lined up with the
 * input's text, with Stop at its end while the turn runs or waits.
 */
function StatusLine({ inset, className, onStop, children }: { inset: number; className: string; onStop?: () => void; children: React.ReactNode }) {
  return (
    <div role="status" className={cx("mb-1.5 flex h-7 items-center gap-2 overflow-hidden whitespace-nowrap ui-text-12.5", INSET_X[inset], className)}>
      {children}
      <span className="flex-1" />
      {onStop && (
        <Button size="sm" variant="ghost" className="shrink-0" onClick={onStop} title="Stop (⌘.)">
          <Square size={10} fill="currentColor" /> Stop
        </Button>
      )}
    </div>
  );
}

/** What the `+` menu may do to the chat input (X29). */
export interface EditorHandle {
  slashCommand: (name: string) => void;
  /** Inserts each mention at the caret, in order. */
  mention: (...mentions: string[]) => void;
  /** Adds images, sent with the next message. */
  addImages: (images: ChatImage[]) => void;
}

// ------------------------------------------------------------ new chat

/** Chips in the empty-state block; four, then "+N more". */
function ContextChips<T>({ label, rows, chip }: { label: string; rows: T[]; chip: (row: T) => React.ReactNode }) {
  const [all, setAll] = useState(false);
  const section = chipSection(rows, all);
  if (!section) return null;
  return (
    <>
      <div className="mt-2 ui-text-13">{label}</div>
      <div className="flex flex-wrap items-center gap-1.5">
        {section.shown.map(chip)}
        {section.more > 0 && (
          <button className="rounded-md px-2 py-1 ui-text-12.5 text-muted hover:bg-hover hover:text-fg" onClick={() => setAll(true)}>
            +{section.more} more
          </button>
        )}
      </div>
    </>
  );
}

function ContextChip({ icon, title, onClick }: { icon: React.ReactNode; title: string; onClick: () => void }) {
  return (
    <button title={title} className="flex max-w-[240px] items-center gap-1.5 rounded-md border border-border-strong px-2 py-1 ui-text-12.5 text-fg hover:bg-hover" onClick={onClick}>
      <span className="shrink-0 text-muted">{icon}</span>
      <span className="truncate">{title}</span>
    </button>
  );
}

/** An empty chat (X38): where it runs, and the session's other chats and
 * plans to start from. A chip writes its file and mentions it in the input. */
function NewChat({ host, sessionId, self, cwd, visible, onMention }: { host: string; sessionId: string; self: number; cwd: string; visible: boolean; onMention: (mention: string) => void }) {
  const terminals = useStore((s) => s.terminals[host]);
  const home = useStore((s) => s.hosts[host]?.home ?? null);
  const chats = useChat((s) => s.chats);
  const list = useMemo(() => Object.values(terminals ?? {}), [terminals]);
  const byId = useMemo(() => Object.fromEntries(list.map((t) => [t.id, chats[chatKey(host, t.id)]])), [list, chats, host]);
  const { transcripts, plans } = useMemo(() => newChatContext(list, byId, { session: sessionId, self, cwd }), [list, byId, sessionId, self, cwd]);

  // The other chats' conversations, which the chips read: on screen while
  // this chat shows, so none drops its items (X81). A string, so a terminal
  // update that leaves the chats as they were asks for nothing again.
  const others = useMemo(() => otherChats(list, sessionId, self).map((t) => t.id).join(","), [list, sessionId, self]);
  useEffect(() => (visible && others ? showChats(host, others.split(",").map(Number)) : undefined), [host, others, visible]);

  const add = async (files: ContextFiles) => {
    try {
      for (const w of files.writes) await rpc(host, M.fsWriteInside, w);
      onMention(files.mention);
    } catch (e) {
      errorToast(e);
    }
  };

  return (
    <div className="flex flex-col gap-1.5 py-2 text-muted">
      {cwd && (
        <div className="ui-text-13">
          New chat in <span className="font-mono text-fg">{shortPath(cwd, home)}</span>.
        </div>
      )}
      <ContextChips
        label="Add chat transcripts:"
        rows={transcripts}
        chip={(c) => <ContextChip key={c.id} icon={<AgentIcon agent={c.agent} size={12} />} title={c.title} onClick={() => void add(chatContextFiles(cwd, c))} />}
      />
      <ContextChips
        label="Add plans:"
        rows={plans}
        chip={(p) => {
          // A plan with a file is a plan artifact: it goes as a live reference (X114).
          const artifact = planArtifactId(sessionId, p.key);
          const pick = () => (artifact ? addChip(host, sessionId, { host, id: artifact, name: p.title, kind: "plan" }) : void add(planContextFiles(cwd, p)));
          return <ContextChip key={p.key} icon={<ClipboardList size={12} />} title={p.title} onClick={pick} />;
        }}
      />
    </div>
  );
}

// ------------------------------------------------------------ view


async function openInTerminal(host: string, info: TerminalInfo, st: ChatState) {
  const id = st.agent_session;
  if (!id) {
    toast("The conversation has not started yet");
    return;
  }
  try {
    // As every Claude on the host, with --chrome when its switch is on (X103); a daemon too old to know it says no.
    const chrome = info.agent !== "codex" && (await rpc<ClaudeSettings>(host, M.claudeSettings).then((c) => c.chrome).catch(() => false));
    // The TUI starts in the mode the footer shows (X7).
    const command = tuiCommand(info.agent, id, st.mode, chrome);
    const t = await rpc<TerminalInfo>(host, M.terminalCreate, {
      cwd: info.cwd,
      session_id: info.session_id,
      kind: "agent",
      agent: info.agent,
      title: `${info.agent} (TUI)`,
      command,
      cols: 120,
      rows: 32,
    });
    if (info.session_id) {
      const layout = getLayout(host, info.session_id);
      const existing = tabOf(layout, t.id);
      setLayout(host, info.session_id, existing ? { ...layout, active: existing.id, focused: t.id } : addTab(layout, t.id));
    }
  } catch (e) {
    errorToast(e);
  }
}

/** A structured agent's chat. `wsId` is its session; "" for a chat with no
 * session, such as a design system's sync agent (X64), which has no pane
 * layout or file tabs to open. */
/** `lead`: shown above the conversation, such as a design's note of what went
 *  with its brief (X65); `userText`: what a message of the user's shows when
 *  not its whole text (null keeps it), told whether it is the user's first;
 *  `userView`: a message of the user's shown its own way, such as a design's
 *  comments as Comment from the canvas cards (null shows it as a message);
 *  `sendText`: sends what the user typed in place of `chat.send`, such as a
 *  design's message with its edits by hand before it; `toolNote`: a note
 *  shown after a tool call's group, such as a session's "Design view
 *  opened" after its agent made a session design (X65); `designSlash`: in
 *  a session's chat, /moonlet-design's forms in the slash menu, with the
 *  design system it will use once known (X65); `profileWsId`: the workspace
 *  whose Claude profile the agent uses when it has no session, such as a
 *  teammate's chat (X127), for Sign in… on a failed login (X33);
 *  `follow`: the chat is followed, not written in, as a teammate's in a
 *  channel is (X150): no input, its asks still answered; `queuedText` is
 *  what a queued message shows, `onRevise` says where a plan is sent back. */
export function AgentView({
  host,
  id,
  wsId,
  focused,
  visible,
  lead,
  userText,
  userView,
  sendText,
  toolNote,
  designSlash = null,
  profileWsId,
  follow,
}: {
  host: string;
  id: number;
  wsId: string;
  focused: boolean;
  visible: boolean;
  lead?: ReactNode;
  userText?: (text: string, first: boolean) => string | null;
  userView?: (text: string) => ReactNode | null;
  sendText?: (text: string, images: ChatImage[]) => Promise<unknown>;
  toolNote?: (item: ChatItem) => ReactNode | null;
  designSlash?: { footer: string | null } | null;
  profileWsId?: string;
  follow?: { queuedText: (text: string) => string; onRevise: () => void };
}) {
  const info = useStore((s) => s.terminals[host]?.[id]);
  // A copy whose member is away is read only (X88).
  const copyRefusal = useCopyReadOnly(host).line;
  const st = useChat((s) => s.chats[chatKey(host, id)]);
  const toolCalls = useStore((s) => s.settings.toolCalls);
  const blocks = useMemo(() => (st ? chatBlocks(st.items, toolCalls) : []), [st?.items, toolCalls]);
  // The user's first message, which a design's chat shows as its brief (X65).
  const firstUser = useMemo(() => st?.items.find((i) => i.kind === "user")?.id, [st?.items]);
  const scroller = useRef<HTMLDivElement>(null);
  const cwd = info?.cwd ?? "";
  const stick = useRef(true);
  const scale = useStore((s) => uiScale(s.settings.term.fontSize));

  // Its items load when it is shown, and stay while it is on screen or
  // among the last chats shown (X81).
  useChatOnScreen(host, id, visible, errorToast);

  const working = turnRunning(st?.status);
  const exists = useProjectFiles(host, cwd, working);
  const fileLinks = useMemo(() => (wsId ? { host, wsId, cwd, exists } : null), [host, wsId, cwd, exists]);
  const profileWs = wsId || profileWsId;
  const profileWorkspace = useMemo(() => (profileWs ? { host, wsId: profileWs } : null), [host, profileWs]);
  // Who the artifacts picked go to: the session, or a chat with none itself (X114).
  const referrer = referrerOf(wsId, id);
  const pickArtifact = (r: ArtifactRow) => addChip(host, referrer, { host: r.host, id: r.info.id, name: r.info.name, kind: r.info.kind });
  const now = useNow(working && visible);
  // Subagents (X42): their launch cards, notes and asks.
  const agentNow = useNow(visible && hasRunningAgents(st?.subagents));
  const agentRowsHere = useMemo(() => agentRows([{ id, st }], agentNow), [id, st, agentNow]);
  const placed = useMemo(() => notesByBlock(blocks, st ? agentNotes(st.items, st.subagents ?? []) : []), [blocks, st]);
  // The last blocks render; "Show earlier" adds more (X81).
  const { rendered: renderedBlocks, earlier, showEarlier, setLimit } = useShowEarlier(blocks, { step: BLOCKS_SHOWN, reset: id, scroller, key: blockKey, atEnd: () => stick.current, onShow: (atEnd) => void (stick.current = atEnd) });
  const leftOut = leftOutLine(st?.left_out, earlier);
  // A jump to an item among the earlier blocks shows them (X81); it is
  // done once the transcript it looks in has loaded.
  const reveal = useChat((s) => (s.reveal?.key === chatKey(host, id) ? s.reveal : null));
  useEffect(() => {
    if (!reveal || !st) return;
    setLimit((n) => limitShowing(blocks, n, reveal.isTarget));
    useChat.setState({ reveal: null });
  }, [reveal, blocks, st, setLimit]);
  const renderedIds = useMemo(() => new Set(renderedBlocks.flatMap((b) => (b.kind === "item" ? [b.item.id] : b.tools.map((t) => t.id)))), [renderedBlocks]);
  const dividers = useMemo(() => interruptedLines(st?.items ?? []), [st?.items]);

  // Follow new output while the view is scrolled to the bottom.
  useLayoutEffect(() => {
    const el = scroller.current;
    if (el && stick.current) el.scrollTop = el.scrollHeight;
  }, [st?.items, st?.pending, visible]);

  const call = (method: string, params: object) => rpc(host, method, { id, ...params }).catch(errorToast);

  // The latest plan (X24): its card follows its transcript row, and its text
  // is in the Plan tab, which opens when a plan arrives on screen. A chat with
  // no session has no Plan tab: its plan opens in a dialog.
  const plan = useMemo(() => (st ? planView(st) : null), [st]);
  const approveMode = useStore((s) => resolvePlanMode(s.settings.planApproveMode));
  const followed = usePlanChat(host, wsId || null);
  const planShown = useStore((s) => !!wsId && planOnScreen(s, followed, id));
  const [planDialog, setPlanDialog] = useState(false);
  const opened = useRef<string | null>(null);
  useEffect(() => {
    if (!wsId || !plan?.askId || !visible || opened.current === plan.askId) return;
    opened.current = plan.askId;
    useStore.setState({ rightOpen: true, rightTab: "plan" });
  }, [wsId, plan?.askId, visible]);
  // Keep planning: the composer's next message is the feedback on this ask.
  const [revise, setRevise] = useState<string | null>(null);
  const [focusSignal, setFocusSignal] = useState(0);
  const revising = revise !== null && revise === plan?.askId;
  const choosePlan = (choice: PlanChoice) => {
    if (!plan?.askId) return;
    if (choice === "keepPlanning") {
      if (follow) return follow.onRevise();
      setRevise(plan.askId);
      setFocusSignal((n) => n + 1);
      return;
    }
    stick.current = true;
    void call(M.chatPermission, { ask: plan.askId, ...planAnswer(choice, "", approveMode) });
  };
  const planCard = plan && (
    <PlanCard
      key={`plan-${plan.itemId ?? plan.askId}`}
      view={plan}
      approveMode={approveMode}
      showOpen={!planShown}
      onOpen={() => (wsId ? useStore.setState({ rightOpen: true, rightTab: "plan" }) : setPlanDialog(true))}
      onChoose={choosePlan}
    />
  );

  // A message typed and an aside requeued go the same way: a design's
  // chat puts its edits by hand before them.
  // Another member's session comes here first (X73).
  const sendUser = userSend(sendText, (text, images) => sendOrBring(host, wsId, id, text, images, (t, i) => call(M.chatSend, { text: t, images: i })));
  const send = (text: string, images: ChatImage[]) => {
    // The agents strip sends here too (X88).
    if (copyRefusal) {
      toast(copyRefusal);
      return;
    }
    stick.current = true;
    if (revising) {
      setRevise(null);
      const answer = planAnswer("keepPlanning", text);
      if (answer) void call(M.chatPermission, { ask: revise, ...answer });
      return;
    }
    // The artifacts picked go with it: each referred to, its line first (X114).
    if (chipsOf(useArtifacts.getState(), host, referrer).length) {
      void attachChips(host, referrer)
        .then((lines) => sendUser(withArtifactLines(text, lines), images))
        .catch(errorToast);
      return;
    }
    void sendUser(text, images).catch(errorToast);
  };
  const stop = () => void call(M.chatInterrupt, {});
  // Queued messages (X49): Send now, Ask aside, and the aside's card.
  const queued = st?.queued ?? [];
  const running = useMemo(() => (st && queued.length ? waitingOn(st.items) : null), [st, queued.length]);
  const [ring, setRing] = useState(false);
  const [aside, setAside] = useState<Aside | null>(null);
  const askAside = (question: string) => {
    stick.current = true;
    setAside({ question });
    rpc<AsideAnswer>(host, M.chatAside, { id, text: question }).then(
      (answer) => setAside((cur) => asideSettled(cur, question, { answer })),
      (e) => setAside((cur) => asideSettled(cur, question, { error: String(e?.message ?? e) })),
    );
  };
  // Ask aside on a queued message: asked once Claude gives the message back,
  // not at all if Claude read it first.
  const [unqueuing, setUnqueuing] = useState<QueuedMessage | null>(null);
  const asideLast = () => {
    const last = queued[queued.length - 1];
    if (!last) return;
    setUnqueuing(last);
    rpc(host, M.chatUnqueue, { id, message: last.id }).catch((e) => {
      setUnqueuing(null);
      errorToast(e);
    });
  };
  useEffect(() => {
    if (!unqueuing || !st) return;
    const outcome = unqueued(st, unqueuing.id);
    if (outcome === "waiting") return;
    setUnqueuing(null);
    if (outcome === "cancelled") askAside(unqueuing.text);
    else toast("Claude read the message before it could be asked aside");
  }, [st, unqueuing]); // eslint-disable-line react-hooks/exhaustive-deps
  const requeueAside = () => {
    void requeue(aside, sendUser).catch(errorToast);
    setAside(null);
  };
  const column = useRef<HTMLElement>(null);
  const layout = inputLayout(useWidth(column, 760), scale);
  const fullCost = st ? costLine(st) : null;
  const cost = layout.cost === "short" && st ? costLine(st, "short") : layout.cost ? fullCost : null;
  const editor = useRef<EditorHandle>(null);
  // Attached images go with the next message, other files become @mentions (X29).
  const attach = async () => {
    const root = info?.cwd ?? "";
    const picked = await openDialog({ multiple: true, directory: false, defaultPath: root || undefined, title: "Attach files or images" });
    const { images, files } = splitAttachments(Array.isArray(picked) ? picked : picked ? [picked] : []);
    // Images are sent along; mentions of this Mac's files only work locally.
    if (files.length && !canMentionFiles(host)) toast(`Files on this Mac can't be mentioned in a session on ${host}. Type @ to mention a file there.`);
    else if (files.length) editor.current?.mention(...files.map((f) => fileMention(f, root)));
    const read: ChatImage[] = [];
    for (const img of images) {
      try {
        const bytes = await invoke<ArrayBuffer>("read_image", { path: img.path });
        read.push({ name: img.name, media_type: img.mediaType, data: base64(bytes) });
      } catch (e) {
        errorToast(e);
      }
    }
    if (read.length) editor.current?.addImages(read);
  };
  // MCP servers (X29): asked for each time the + menu opens.
  const [mcpError, setMcpError] = useState<string | null>(null);
  const mcpCall = (action: string, server?: string) =>
    rpc(host, M.chatMcp, { id, action, server }).then(
      () => setMcpError(null),
      (e) => setMcpError(String(e?.message ?? e)),
    );
  const refreshMcp = () => void mcpCall("refresh");
  const servers = st?.mcp_servers ?? null;
  const signingIn = !!servers?.some((s) => s.status === "authing");
  // While a server signs in, its status is asked for every 3 s.
  useEffect(() => {
    if (!signingIn || !visible) return;
    const t = setInterval(() => void mcpCall("refresh"), 3000);
    return () => clearInterval(t);
  }, [signingIn, visible]); // eslint-disable-line react-hooks/exhaustive-deps
  // A sign-in page opens in the browser when it arrives, only for a server
  // the user clicked Authenticate on here. On a remote host the browser's
  // return to localhost is forwarded there over SSH.
  const asked = useRef(new Set<string>());
  // Copy link before there is a page: the copy waits for it (X29).
  const copyOnly = useRef(new Map<string, { resolve: (url: string) => void; reject: (e: Error) => void }>());
  const forwards = useRef(new Map<string, { bind: string; port: number }>());
  // A sign-in this host cannot finish (X57) is cancelled as soon as its page
  // shows where the browser would return; returns why, or null.
  const cannotSignIn = (name: string, url: string) => {
    const info = useStore.getState().hosts[host];
    const why = info ? signInUnavailable(url, info, name) : null;
    if (why) void mcpCall("cancel", name);
    return why;
  };
  const openPage = async (name: string, url: string) => {
    if (!isWebPage(url)) throw new Error(`not a web page: ${url}`);
    const unavailable = cannotSignIn(name, url);
    if (unavailable) throw new Error(unavailable);
    const fwd = host !== "local" ? callbackForward(url) : null;
    if (fwd && !forwards.current.has(name)) {
      await invoke("ssh_forward", { host, bind: fwd.bind, port: fwd.port, open: true });
      forwards.current.set(name, fwd);
    }
    await openUrl(url);
  };
  useEffect(() => {
    if (!servers) return;
    for (const page of pagesToOpen(servers, asked.current)) openPage(page.name, page.url).catch(errorToast);
    for (const [name, copy] of copyOnly.current) {
      const url = servers.find((s) => s.name === name && s.status === "authing")?.auth_url;
      if (!url) continue;
      copyOnly.current.delete(name);
      const unavailable = cannotSignIn(name, url);
      if (unavailable) copy.reject(new Error(unavailable));
      else copy.resolve(url);
    }
    for (const [name, fwd] of forwards.current) {
      if (servers.some((s) => s.name === name && s.status === "authing")) continue;
      forwards.current.delete(name);
      void invoke("ssh_forward", { host, bind: fwd.bind, port: fwd.port, open: false }).catch(() => {});
    }
  }, [servers, host]);
  const mcpActions = {
    servers,
    error: mcpError,
    agent: info?.agent ?? "claude",
    onReconnect: (name: string) => void mcpCall("reconnect", name),
    onReload: () => void mcpCall("reload"),
    onToggle: (name: string, on: boolean) => void mcpCall(on ? "connect" : "disconnect", name),
    onAuth: (name: string) => {
      copyOnly.current.delete(name);
      // Signing in already (after Copy link): open its page.
      const s = servers?.find((x) => x.name === name);
      if (s?.status === "authing" && s.auth_url) openPage(name, s.auth_url).catch(errorToast);
      else {
        asked.current.add(name);
        void mcpCall("auth", name);
      }
    },
    onCancel: (name: string) => void mcpCall("cancel", name),
    onCopy: (name: string) => {
      const url = servers?.find((s) => s.name === name)?.auth_url;
      if (url) {
        const unavailable = cannotSignIn(name, url);
        if (unavailable) return Promise.reject(new Error(unavailable));
        return navigator.clipboard.writeText(url);
      }
      // No page yet: ask for one and copy it instead of opening it. WebKit
      // writes the clipboard only during the click, so the copy is started
      // now with the address to come.
      const page = new Promise<string>((resolve, reject) => copyOnly.current.set(name, { resolve, reject }));
      const copied = navigator.clipboard.write([new ClipboardItem({ "text/plain": page.then((u) => new Blob([u], { type: "text/plain" })) })]);
      void mcpCall("auth", name);
      return Promise.all([copied, page]).then(() => {
        toast("Copied sign-in link");
      });
    },
  };
  const addDir = async () => {
    const picked = await openDialog({ directory: true, multiple: false, defaultPath: info?.cwd, title: "Add directory" });
    if (typeof picked === "string") void call(M.chatAddDir, { path: picked });
  };

  const agent = info?.agent ?? "claude";
  // The models this chat's Claude offers (X105).
  const models = st?.models;
  const modelLabel = agent === "claude" ? (st?.model ? claudeModelLabel(models, st.model) : "Default") : (st?.model ?? "Default");
  const effortLabel = EFFORTS.find((e) => e.id === st?.effort)?.label;
  const menu = modelMenu(models);
  const modelItem = (m: ModelChoice): MenuItem => ({ label: m.label, checked: st?.model === m.id, onSelect: () => void call(M.chatSettings, chatModelPatch(models, m.id, st?.effort ?? null)) });
  const efforts = agentEfforts(agent, models, st?.model);
  const settings: MenuItem[] = [
    ...(agent === "claude"
      ? [
          { kind: "label" as const, label: "Model" },
          ...menu.latest.map(modelItem),
          ...(menu.more.length ? [{ kind: "submenu" as const, label: "More models", items: menu.more.map(modelItem) }] : []),
        ]
      : []),
    ...(efforts.length
      ? [
          { kind: "label" as const, label: "Effort" },
          ...efforts.map((e) => ({
            label: e.label,
            checked: st?.effort === e.id,
            onSelect: () => void call(M.chatSettings, { effort: e.id }),
          })),
        ]
      : []),
  ];
  const modeMenu = useModeMenu(st?.mode ?? DEFAULT_MODE, (m) => void call(M.chatSettings, { mode: m }));
  const more: MenuItem[] = [
    // A chat with no session has no pane to open a terminal in.
    ...(wsId ? [{ label: "Open in terminal", icon: <SquareTerminal size={14} />, onSelect: () => info && st && void openInTerminal(host, info, st) }] : []),
    {
      label: "Copy transcript",
      icon: <Copy size={14} />,
      onSelect: () => st && void navigator.clipboard.writeText(transcript(st.items)).then(() => toast("Copied transcript")),
    },
  ];

  return (
    <div
      className="flex h-full w-full flex-col overflow-hidden bg-bg ui-text-13.5"
      onMouseDown={() => {
        if (!wsId) return;
        const l = getLayout(host, wsId);
        if (l.focused !== id) setLayout(host, wsId, { ...l, focused: id });
      }}
    >
      {planDialog && plan && (
        <Dialog title="Plan" width={720} onClose={() => setPlanDialog(false)}>
          <PlanPanel view={plan} />
        </Dialog>
      )}
      {/* The transcript (X94): 24 px above and below, 28 at the sides, the pane's full width; fades and Latest. */}
      <ScrollArea
        ref={scroller}
        latest
        // Wide tables scroll sideways, as before.
        x
        onScroll={(e) => {
          const el = e.currentTarget;
          stick.current = el.scrollHeight - el.scrollTop - el.clientHeight < 40;
        }}
      >
        <FileLinks.Provider value={fileLinks}>
          <ProfileWorkspace.Provider value={profileWorkspace}>
            <div data-transcript className="flex flex-col gap-0.5 px-[28px] py-[24px]">
              {lead}
              {!st ? (
                <div className="py-10 text-center ui-text-13 text-faint">Loading conversation…</div>
              ) : chatIsNew(st) && !follow ? (
                <NewChat host={host} sessionId={wsId} self={id} cwd={cwd} visible={visible} onMention={(m) => editor.current?.mention(m)} />
              ) : (
                [
                  ...(leftOut ? [<div key="left-out" className="self-center px-2 py-1 ui-text-12.5 text-faint">{leftOut}</div>] : []),
                  ...(earlier > 0
                    ? [<ShowEarlier key="show-earlier" earlier={earlier} onClick={showEarlier} className="self-center px-2 py-1 ui-text-12.5" />]
                    : placed.lead.map((n, i) => <AgentNoteView key={`lead-${i}`} note={n} />)),
                  ...renderedBlocks.map((b) => {
                    // A message sent with artifacts shows them as chips before its text (X114).
                    const sent = b.kind === "item" && b.item.kind === "user" ? sentArtifacts(b.item.text) : null;
                    const own = b.kind === "item" && b.item.kind === "user" ? (userView?.(sent?.rest ?? b.item.text) ?? null) : null;
                    const view =
                      b.kind === "agents" ? (
                        <LaunchedCard key={b.id} tools={b.tools} rows={agentRowsHere} />
                      ) : b.kind === "tools" ? (
                        <ToolGroup key={b.id} tools={b.tools} cwd={info?.cwd ?? ""} />
                      ) : own && !sent ? (
                        <Fragment key={b.item.id}>{own}</Fragment>
                      ) : sent ? (
                        <Fragment key={b.item.id}>
                          <SentArtifactsView sent={sent} />
                          {own}
                          {!own && sent.rest.trim() && <ChatItemView item={{ ...itemShown(b.item, userText, b.item.id === firstUser), text: sent.rest }} cwd={info?.cwd ?? ""} />}
                        </Fragment>
                      ) : (
                        <ChatItemView key={b.item.id} item={itemShown(b.item, userText, b.item.id === firstUser)} cwd={info?.cwd ?? ""} />
                      );
                    const ids = b.kind === "item" ? [b.item.id] : b.tools.map((t) => t.id);
                    const hasPlan = plan?.itemId && ids.includes(plan.itemId);
                    const after = (placed.after[b.kind === "item" ? b.item.id : b.id] ?? []).map((n, i) => <AgentNoteView key={`${b.kind === "item" ? b.item.id : b.id}-note-${i}`} note={n} />);
                    const notes = !toolNote ? [] : (b.kind === "item" ? [b.item] : b.tools).flatMap((t) => {
                      const note = toolNote(t);
                      return note ? [<Fragment key={`${t.id}-tool-note`}>{note}</Fragment>] : [];
                    });
                    const divider = b.kind === "item" ? (dividers.get(b.item.id) ?? null) : null;
                    // The command Send now would stop is ringed while it is pointed at (X49).
                    const shown = divider ? (
                      <InterruptedDivider key={ids[0]} line={divider} />
                    ) : running && ids.includes(running.id) ? (
                      <div key={`ring-${ids[0]}`} className={cx("rounded-lg border transition-colors", ring ? "border-[rgba(242,201,76,0.45)]" : "border-transparent")}>
                        {view}
                      </div>
                    ) : (
                      view
                    );
                    return [shown, ...notes, ...(hasPlan ? [planCard] : []), ...after];
                  }),
                ]
              )}
              {/* A plan that waits shows here when its row is among the earlier blocks (X81). */}
              {planCardBelow(plan, renderedIds) && planCard}
              {queued.length > 0 && (
                <QueuedArea
                  queued={follow ? queued.map((q) => ({ ...q, text: follow.queuedText(q.text) })) : queued}
                  running={running}
                  onSendNow={() => {
                    stick.current = true;
                    void call(M.chatSendNow, sendNowParams(queued));
                  }}
                  onAside={follow ? undefined : asideLast}
                  onRing={setRing}
                />
              )}
              {aside && <AsideCard aside={aside} onRequeue={requeueAside} onClose={() => setAside(null)} />}
              {st?.pending.map((ask) => {
                if (planOf(ask)) return null;
                return isQuestion(ask) ? (
                  <QuestionCard
                    key={ask.id}
                    ask={ask}
                    onAnswer={(decision, answers) => {
                      stick.current = true;
                      void call(M.chatPermission, { ask: ask.id, decision, answers, message: answers ? undefined : "The user declined to answer the questions." });
                    }}
                  />
                ) : (
                  <PermissionCard
                    key={ask.id}
                    ask={ask}
                    cwd={info?.cwd ?? ""}
                    agent={askerName(ask, st.subagents ?? [])}
                    onAnswer={(decision) => {
                      stick.current = true;
                      void call(M.chatPermission, { ask: ask.id, decision });
                    }}
                  />
                );
              })}
            </div>
          </ProfileWorkspace.Provider>
        </FileLinks.Provider>
      </ScrollArea>
      {/* 4 px above the composer, 14 below (X94). */}
      {!follow && <section ref={column} aria-label="Chat input" className={cx("w-full shrink-0 pb-[4px] pt-[4px]", PAD_X[layout.padX])}>
        {st?.status === "working" ? (
          <StatusLine inset={layout.insetX} className="text-muted" onStop={stop}>
            <Loader2 size={12} className="spin shrink-0 text-accent" />
            <span className="chat-shimmer">Working</span>
            {st.turn_started_at && <span className="text-faint">{elapsed(now - st.turn_started_at)}</span>}
            {queuedCount(queued) && <span className="text-faint">{queuedCount(queued)}</span>}
            {layout.escHint && <span className="text-faint">· esc to stop</span>}
          </StatusLine>
        ) : st?.status === "blocked" ? (
          <StatusLine inset={layout.insetX} className="text-fg" onStop={stop}>
            <ShieldAlert size={12} className="shrink-0 text-blocked" />
            <span className="truncate">{st.pending.length > 0 && st.pending.every(isQuestion) ? "Waiting for your answer" : "Waiting for your approval"}</span>
          </StatusLine>
        ) : waitingForLogin(st?.status, host === "local" ? null : host) ? (
          <StatusLine inset={layout.insetX} className="text-muted">
            <KeyRound size={12} className="shrink-0 text-faint" />
            <span className="truncate">{waitingForLogin(st?.status, host === "local" ? null : host)}</span>
            {queuedCount(queued) && <span className="text-faint">{queuedCount(queued)}</span>}
          </StatusLine>
        ) : null}
        <ChatEditor
          host={host}
          id={id}
          draftKey={termKey(host, id)}
          root={info?.cwd ?? "/"}
          commands={st?.slash_commands ?? []}
          working={working}
          focused={focused && visible}
          onSend={send}
          onStop={stop}
          onCycleMode={agent === "claude" ? () => modeMenu.pick(nextMode(modeMenu.mode, modeMenu.bypassOn)) : undefined}
          scale={scale}
          placeholder={revising ? "What should change in the plan?" : composerPlaceholder(agent, working, layout.longPlaceholder)}
          focusSignal={focusSignal}
          onCancel={revising ? () => setRevise(null) : aside ? () => setAside(null) : undefined}
          onAttach={() => void attach()}
          onAside={canAskAside(agent, working, revising) ? askAside : undefined}
          handle={editor}
          top={
            <>
              <ArtifactChipRow host={host} session={referrer} />
              {st && <AgentsStrip host={host} id={id} st={st} visible={visible} onSend={(text) => send(text, [])} />}
            </>
          }
          layout={layout}
          onPickArtifact={pickArtifact}
          designSlash={designSlash}
          refuse={copyRefusal}
        />
        {/* Under the input (X29, X34, X51): +, context ring and cost on the left, settings on the right; narrower chats drop the extras. */}
        <div className="mt-1.5 flex h-[34px] items-center justify-between gap-2 whitespace-nowrap ui-text-12.5 text-muted">
          <div className="flex min-w-0 items-center gap-0.5">
            <PlusMenu
              variant="chat"
              onAttach={() => void attach()}
              onAddDir={() => void addDir()}
              commands={st?.slash_commands ?? []}
              onCommand={(c) => editor.current?.slashCommand(c)}
              agents={st?.agents ?? []}
              onAgent={(a) => editor.current?.mention(`agent-${a}`)}
              onOpen={refreshMcp}
              mcp={mcpActions}
              artifacts={{ onPick: pickArtifact }}
            />
            {/* Straight to the agent: while a plan is revised, send() answers the plan. */}
            {st?.context && <ContextMeter usage={st.context} showPercent={layout.showPercent} onCompact={() => void call(M.chatSend, { text: "/compact", images: [] })} />}
            {cost && (
              <>
                {st?.context && <span className="mx-1 h-3.5 w-px shrink-0 bg-border-strong" />}
                <span className="min-w-0 truncate" title={fullCost ?? undefined}>
                  {cost}
                </span>
              </>
            )}
          </div>
          <div className="flex shrink-0 items-center gap-0.5 ui-text-13">
            <Menu
              side="top"
              align="right"
              width={200}
              items={settings}
              trigger={(open) => (
                <button title="Model and effort" className="flex h-7 items-center gap-1.5 rounded-md px-2 hover:bg-hover" onClick={open}>
                  {agent !== "claude" && <AgentIcon agent={agent} size={12} />}
                  <span className="text-fg">{modelLabel}</span>
                  {effortLabel && layout.effort && <span className="text-muted">{effortLabel}</span>}
                </button>
              )}
            />
            {agent === "claude" && <ModeMenu menu={modeMenu} className={cx("h-7 text-fg", layout.modeLabel ? "px-2" : "px-1.5")} iconSize={12} label={layout.modeLabel} />}
            <Menu
              side="top"
              align="right"
              width={200}
              items={more}
              trigger={(open) => (
                <button title="More" className="flex h-7 w-7 items-center justify-center rounded-md hover:bg-hover hover:text-fg" onClick={open}>
                  <MoreHorizontal size={14} />
                </button>
              )}
            />
          </div>
        </div>
      </section>}
    </div>
  );
}
