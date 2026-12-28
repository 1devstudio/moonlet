// A teammate's page on the phone (X134): its chat with what waits for the
// user, the sessions and asks it follows, its routines and limits, and
// its memory.

import { type ReactNode, useEffect, useRef, useState } from "react";
import { ChevronLeft, CircleAlert, Pause, Play } from "lucide-react";
import { rpc } from "@desktop/lib/daemon";
import { M, type MemoryHit, type MemoryOverview, type Routine, type Teammate } from "@desktop/lib/protocol";
import { createdCards } from "@desktop/lib/channels";
import { type RoutineForm, approvalLine, SESSION_LIMITS, SPEND_LIMITS, chatToStart, dollars, emptyRoutine, limitCard, limitPicks, routineForm, routineOf, routineSwitched, routineWhen, stopTargets, teammateNotice, teammateWork, queueHint, withRoutine, withoutRoutine } from "@desktop/lib/team";
import { MEMORY_LIMIT, type Editor, afterSave, baseOfSave, bringBackMine, changedLine, charCount, dayOf, editable, editorOf, fileNote, fits, mayEdit, memoryRows, nightDiff, type MainLabel, onDisk, relabelled, saveErrorUnder, savedAs, takeNewVersion, takesClickOn, type FileRead, type MemoryRow } from "@desktop/lib/teamMemory";
import { memoryKey, memorySaving, useFileWatch, useKeptPlace } from "@desktop/lib/memoryWatch";
import { colorHex } from "@desktop/lib/workspaces";
import { showScreen, useApp, useShownWorkspace } from "../lib/app";
import { phoneBoards } from "../lib/board";
import { errorText, useBusy } from "../lib/busy";
import { useChannelData } from "../lib/channelData";
import { useNow } from "../lib/now";
import { answerBoardAsk, asksOf, boardAsksOf, cancelQueued, letGo, memoryFile, memoryOf, restoreMemory, saveMemory, searchMemory, startChat, takeOver, teamOf, updateTeammate, useTeamData } from "../lib/teamData";
import { TEAMMATE_TABS, type TeammateTab, chatWaitLine, teammateLine, waited } from "../lib/teamView";
import { Sheet } from "../components/Sheet";
import { Btn, Switch, cx } from "../components/ui";
import { ChatView } from "./Chat";
import { WikiRow } from "./Wiki";

/** A teammate's mark: its initial on its colour. */
export function TeamMark({ name, color, size }: { name: string; color: Teammate["color"]; size: number }) {
  return (
    <span aria-hidden="true" className="flex flex-none items-center justify-center font-bold text-[#121212]" style={{ width: size, height: size, borderRadius: Math.round(size * 0.28), background: colorHex(color), fontSize: Math.round(size * 0.55) }}>
      {name.trim().charAt(0).toUpperCase()}
    </span>
  );
}

const Heading = ({ title, hint }: { title: string; hint?: string }) => (
  <div className="flex flex-col gap-0.5 px-1 pt-4 pb-1.5">
    <h2 className="m-0 ui-text-12 font-semibold uppercase tracking-[0.08em] text-muted">{title}</h2>
    {hint && <span className="ui-text-12.5 leading-snug text-faint">{hint}</span>}
  </div>
);

const Box = ({ children, label }: { children: ReactNode; label?: string }) => (
  <div aria-label={label} className="flex flex-col scaled-text:shrink-0 overflow-hidden rounded-[12px] border border-border bg-panel [&>*+*]:border-t [&>*+*]:border-border">
    {children}
  </div>
);

/** A row of two or three choices, one picked. */
function Picks({ label, hint, picks, onPick }: { label: string; hint: string; picks: { id: string; label: string; on: boolean }[]; onPick: (id: string) => void }) {
  return (
    <div className="flex flex-col gap-2 px-3.5 py-3">
      <div className="flex flex-col gap-0.5">
        <span className="ui-text-14.5">{label}</span>
        <span className="ui-text-12.5 leading-snug text-muted">{hint}</span>
      </div>
      <div role="radiogroup" aria-label={label} className="grid auto-cols-fr grid-flow-col rounded-[10px] border border-border bg-bg p-[3px] large-text:flex large-text:overflow-x-auto">
        {picks.map((p) => (
          <button key={p.id} type="button" role="radio" aria-checked={p.on} onClick={() => onPick(p.id)} className={cx("h-9 scaled-text:h-auto scaled-text:min-h-9 scaled-text:py-1 rounded-[8px] chrome-text-13.5 large-text:flex-none large-text:px-3", p.on ? "bg-border-strong font-semibold text-fg" : "text-muted")}>
            {p.label}
          </button>
        ))}
      </div>
    </div>
  );
}

function ChatTab({ host, t }: { host: string; t: Teammate }) {
  const terminal = useApp((s) => (t.chat == null ? undefined : s.data[host]?.terminals[t.chat]));
  const asks = useTeamData((s) => boardAsksOf(s, host)).filter((a) => a.teammate === t.id);
  const [error, setError] = useState<string | null>(null);
  const now = useNow();
  const start = chatToStart(t, !!terminal);
  useEffect(() => {
    if (start) void startChat(host, t.id).catch((e) => setError(errorText(e)));
  }, [host, t.id, start]);
  const limit = limitCard(t);
  const notice = teammateNotice(t);
  const channels = useChannelData((s) => s.rows[host]);
  const team = useTeamData((s) => teamOf(s, host));
  const projects = useApp((s) => s.data[host]?.projects);
  return (
    <div className="flex h-full flex-col large-text:overflow-y-auto">
      {asks.map((a) => (
        <div key={a.id} role="group" aria-label={a.title} className="mx-3 mb-2 flex flex-none flex-col gap-2 rounded-[12px] border border-blocked/50 bg-panel p-3">
          <div className="flex items-baseline gap-2 large-text:flex-col">
            <span className="min-w-0 flex-1 ui-text-14.5 font-semibold">{a.title}</span>
            <span className="flex-none ui-text-12 text-faint">{waited(a.at, now)}</span>
          </div>
          {a.detail && <span className="ui-text-13 leading-snug text-muted">{a.detail}</span>}
          <div className="grid grid-cols-3 gap-2 large-text:grid-cols-1">
            <Btn tone="primary" onClick={() => void answerBoardAsk(host, a.id, true).catch((e) => setError(errorText(e)))}>
              Allow
            </Btn>
            <Btn onClick={() => void answerBoardAsk(host, a.id, true, true).catch((e) => setError(errorText(e)))}>Always</Btn>
            <Btn tone="ghost" onClick={() => void answerBoardAsk(host, a.id, false).catch((e) => setError(errorText(e)))}>
              Deny
            </Btn>
          </div>
        </div>
      ))}
      {limit && (
        <div role="group" aria-label={limit.title} className="mx-3 mb-2 flex flex-none flex-col gap-2 rounded-[12px] border border-border-strong bg-panel p-3">
          <span className="ui-text-14.5 font-semibold">{limit.title}</span>
          <span className="ui-text-13 leading-snug text-muted">{limit.line}</span>
          <Btn tone="primary" onClick={() => void updateTeammate(host, { id: t.id, raise_today: limit.raiseTo }).catch((e) => setError(errorText(e)))}>
            {limit.raise}
          </Btn>
        </div>
      )}
      {createdCards(channels ?? [], t.id, team, projects ?? [], now).map((c) => (
        <div key={c.id} role="group" aria-label={c.title} className="mx-3 mb-2 flex flex-none items-center gap-3 rounded-[12px] border border-border-strong bg-panel p-3 large-text:flex-col large-text:items-stretch">
          <div className="flex min-w-0 flex-1 flex-col gap-0.5">
            <span className="ui-text-14.5 font-semibold">{c.title}</span>
            <span className="ui-text-13 text-muted">{[c.projects, c.teammates].filter(Boolean).join(" · ")}</span>
          </div>
          <Btn onClick={() => showScreen({ kind: "channel", host, id: c.id })}>Open</Btn>
        </div>
      ))}
      {error && <p className="m-0 flex-none px-4 pb-2 ui-text-12.5 text-error">{error}</p>}
      <div className="min-h-0 flex-1 large-text:h-full large-text:flex-none">
        {terminal && t.chat != null ? (
          <ChatView host={host} terminal={t.chat} cwd={terminal.cwd} from={{ kind: "teammate", host, id: t.id, tab: "chat" }} />
        ) : (
          <p className="p-6 ui-text-14 text-muted">{chatWaitLine(t)}</p>
        )}
      </div>
      {notice && (
        <div role="status" className="flex-none border-t border-border bg-panel px-4 py-2 ui-text-12.5 text-muted">
          {notice}
        </div>
      )}
    </div>
  );
}

function WorkTab({ host, t }: { host: string; t: Teammate }) {
  const team = useTeamData((s) => teamOf(s, host));
  const asks = useTeamData((s) => asksOf(s, host));
  const d = useApp((s) => s.data[host]);
  const { busy, error, run } = useBusy();
  if (!d) return null;
  const states = Object.fromEntries(Object.values(d.terminals).map((x) => [x.id, x.agent_state]));
  const work = teammateWork(t, team, d.sessions, asks, d.projects, states);
  const targets = stopTargets(t, d.sessions, (id) => !!d.terminals[id]?.chat);
  return (
    <div className="scroll h-full px-3 pb-6">
      <div className="flex items-center gap-3 px-1 pt-2 large-text:flex-wrap">
        <span aria-label="Work summary" className="min-w-0 flex-1 ui-text-13.5 text-muted">
          {work.summary}
        </span>
        <Btn className="h-9 scaled-text:h-auto scaled-text:min-h-9" disabled={busy || targets.length === 0} onClick={() => void run(() => Promise.all(targets.map((id) => rpc(host, M.chatInterrupt, { id }))))}>
          Stop all
        </Btn>
      </div>
      {error && <p className="m-0 px-1 pt-2 ui-text-12.5 text-error">{error}</p>}
      {work.queued.length > 0 && (
        <>
          <Heading title="Waiting" hint={queueHint(t)} />
          <Box label="Waiting">
            {work.queued.map((q) => (
              <div key={q.id} data-queued={q.name} className="flex min-h-[54px] items-center gap-2 px-3.5 py-2.5 large-text:flex-col large-text:items-start">
                <span className="flex min-w-0 flex-1 flex-col gap-0.5">
                  <span className="truncate ui-text-14.5">{q.name}</span>
                  {q.sub && <span className="truncate ui-text-12.5 text-muted">{q.sub}</span>}
                </span>
                <Btn className="h-8 scaled-text:h-auto scaled-text:min-h-8 flex-none px-2.5 chrome-text-12.5" disabled={busy} onClick={() => void run(() => cancelQueued(host, q.id))}>
                  Cancel
                </Btn>
              </div>
            ))}
          </Box>
        </>
      )}
      <Heading title="Sessions" />
      <Box label="Sessions">
        {work.sessions.map((s) => (
          <div key={s.id} data-session={s.name} className="flex min-h-[54px] items-center gap-2 px-3.5 py-2.5 large-text:flex-col large-text:items-start">
            <button type="button" onClick={() => showScreen({ kind: "session", host, id: s.id, tab: "chat" })} className="flex min-w-0 flex-1 items-center gap-3 text-left large-text:flex-none large-text:flex-wrap">
              <span className="flex min-w-0 flex-1 flex-col gap-0.5 large-text:flex-none large-text:basis-full">
                <span className="truncate ui-text-14.5">{s.name}</span>
                {s.sub && <span className="truncate ui-text-12.5 text-muted">{s.sub}</span>}
              </span>
              {s.needsYou && <span className="flex-none ui-text-12.5 font-medium text-blocked">needs you</span>}
            </button>
            <Btn className="h-8 scaled-text:h-auto scaled-text:min-h-8 flex-none px-2.5 chrome-text-12.5" disabled={busy} title={`${t.name} stops following ${s.name}; it is yours.`} onClick={() => void run(() => takeOver(host, s.id))}>
              Take over
            </Btn>
          </div>
        ))}
        {work.sessions.length === 0 && <span className="px-3.5 py-3 ui-text-13.5 text-muted">{`${t.name} follows no session.`}</span>}
      </Box>
      {[
        { title: "Asked teammates", lines: work.asked },
        { title: `Asked ${t.name}`, lines: work.askedBy },
      ].map(
        (part) =>
          part.lines.length > 0 && (
            <div key={part.title}>
              <Heading title={part.title} />
              <Box label={part.title}>
                {part.lines.map((l) => (
                  <div key={l.id} className="flex flex-col gap-0.5 px-3.5 py-2.5">
                    <span className="ui-text-14.5 leading-snug">{l.title}</span>
                    <span className={cx("ui-text-12.5 leading-snug", l.open ? "text-faint" : "text-muted")}>{l.sub}</span>
                  </div>
                ))}
              </Box>
            </div>
          ),
      )}
    </div>
  );
}

const KINDS: { id: RoutineForm["kind"]; label: string }[] = [
  { id: "task", label: "A task changes" },
  { id: "session", label: "A session changes" },
  { id: "schedule", label: "On a schedule" },
];
const field = "h-11 scaled-text:h-auto scaled-text:min-h-11 scaled-text:py-1 scaled-text:[.flex-col>&]:shrink-0 w-full rounded-[10px] border border-border-strong bg-bg px-3 ui-text-15 outline-none";

/** Adds a routine, or edits or removes one. */
function RoutineSheet({ host, t, editing, onClose }: { host: string; t: Teammate; editing?: Routine; onClose: () => void }) {
  const hosts = useApp((s) => s.hosts);
  const data = useApp((s) => s.data);
  const shown = useShownWorkspace();
  const boards = phoneBoards(hosts, data, shown).filter((b) => b.workspace === t.workspace);
  const [form, setForm] = useState<RoutineForm>(() => (editing ? routineForm(editing) : emptyRoutine(boards[0]?.board.name ?? "", boards[0]?.board.columns?.[0]?.name ?? "")));
  const { busy, error, run } = useBusy();
  const set = (patch: Partial<RoutineForm>) => setForm((f) => ({ ...f, ...patch }));
  const made = routineOf(form, editing?.on ?? true);
  const title = editing ? editing.name : `New routine for ${t.name}`;
  const save = (patch: Parameters<typeof updateTeammate>[1]) => void run(() => updateTeammate(host, patch)).then((ok) => ok && onClose());
  return (
    <Sheet label={title} onClose={onClose}>
      {/* On a short screen the sheet scrolls; a shrinking child would cut its rows off. */}
      <div className="scroll flex flex-col gap-3 px-4 pb-2 *:shrink-0">
        <span className="chrome-text-16 font-semibold">{title}</span>
        <input aria-label="Name" value={form.name} onChange={(e) => set({ name: e.target.value })} placeholder="Hand to QA" className={field} />
        <div role="radiogroup" aria-label="When" className="flex flex-col scaled-text:shrink-0 overflow-hidden rounded-[10px] border border-border-strong">
          {KINDS.map((k) => (
            <button key={k.id} type="button" role="radio" aria-checked={form.kind === k.id} onClick={() => set({ kind: k.id })} className={cx("h-10 scaled-text:h-auto scaled-text:min-h-10 scaled-text:py-1 scaled-text:shrink-0 border-b border-border px-3 text-left ui-text-14.5 last:border-b-0", form.kind === k.id ? "bg-selected font-semibold" : "text-muted")}>
              {k.label}
            </button>
          ))}
        </div>
        {form.kind === "task" && (
          <div className="grid grid-cols-2 gap-2">
            <input aria-label="Board" value={form.board} onChange={(e) => set({ board: e.target.value })} placeholder="Board" className={field} />
            <input aria-label="Column" value={form.column} onChange={(e) => set({ column: e.target.value })} placeholder="Lands in" className={field} />
          </div>
        )}
        {form.kind === "session" && (
          <select aria-label="Session change" value={form.change} onChange={(e) => set({ change: e.target.value as RoutineForm["change"] })} className={field}>
            <option value="pr_ready">Its pull request is ready</option>
            <option value="pr_merged">Its pull request merges</option>
          </select>
        )}
        {form.kind === "schedule" && (
          <>
            <input aria-label="Time of day" value={form.at} onChange={(e) => set({ at: e.target.value })} placeholder="9:00" className={field} />
            <Box>
              <Switch label="Only on working days" on={form.workingDays} onChange={(on) => set({ workingDays: on })} />
            </Box>
          </>
        )}
        <textarea aria-label="What to do" rows={4} value={form.text} onChange={(e) => set({ text: e.target.value })} placeholder={`What ${t.name} does`} className="rounded-[10px] border border-border-strong bg-bg p-3 ui-text-14.5 outline-none" />
        <span className="ui-text-12.5 leading-snug text-muted">{`Runs as a message in ${t.name}'s chat, so you see every run and can answer it.`}</span>
        {error && <span className="ui-text-12.5 text-error">{error}</span>}
        <Btn tone="primary" disabled={busy || !made} onClick={() => made && save(withRoutine(t, made))}>
          {editing ? "Save" : "Add routine"}
        </Btn>
        {editing && (
          <Btn tone="ghost" disabled={busy} onClick={() => save(withoutRoutine(t, editing.id))}>
            Remove
          </Btn>
        )}
      </div>
    </Sheet>
  );
}

function RoutinesTab({ host, t }: { host: string; t: Teammate }) {
  const [sheet, setSheet] = useState<{ editing?: Routine } | null>(null);
  const [leaving, setLeaving] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const change = (patch: Parameters<typeof updateTeammate>[1]) => void updateTeammate(host, patch).then(() => setError(null), (e) => setError(errorText(e)));
  const routines = t.routines ?? [];
  const picks = (list: { value: number; label: string; on: boolean }[]) => list.map((p) => ({ id: String(p.value), label: p.label, on: p.on }));
  return (
    <div className="scroll h-full px-3 pb-6">
      <Heading title="Routines" hint={`What ${t.name} does on its own.`} />
      <Box label="Routines">
        {routines.map((r) => (
          <div key={r.id} data-routine={r.name} className="flex items-center gap-3 px-3.5 py-3 large-text:flex-col large-text:items-start">
            <button type="button" aria-label={`Edit ${r.name}`} onClick={() => setSheet({ editing: r })} className="flex min-w-0 flex-1 flex-col gap-0.5 text-left large-text:flex-none">
              <span className={cx("ui-text-14.5 font-medium", !r.on && "text-muted")}>{r.name}</span>
              <span className="ui-text-12.5 leading-snug text-muted">{`${routineWhen(r)} ${r.text}`}</span>
            </button>
            <button type="button" role="switch" aria-checked={r.on} aria-label={r.name} onClick={() => change(routineSwitched(t, r.id, !r.on))} className={cx("relative h-[26px] w-[44px] flex-none rounded-full transition-colors", r.on ? "bg-accent" : "bg-border-strong")}>
              <span className={cx("absolute top-[3px] h-5 w-5 rounded-full bg-fg transition-all", r.on ? "left-[21px]" : "left-[3px]")} />
            </button>
          </div>
        ))}
        {routines.length === 0 && <span className="px-3.5 py-3 ui-text-13.5 text-muted">{`No routines. ${t.name} works only when you or a teammate ask.`}</span>}
      </Box>
      <div className="pt-2">
        <Btn className="w-full" onClick={() => setSheet({})}>
          New routine…
        </Btn>
      </div>
      <Heading title="Limits" hint={`What ${t.name} may do without asking.`} />
      {error && <p className="m-0 px-1 pb-2 ui-text-12.5 text-error">{error}</p>}
      <Box label="Limits">
        <Picks label="Sessions at once" hint={`More work waits in ${t.name}'s queue.`} picks={picks(limitPicks(t.max_sessions, SESSION_LIMITS, String))} onPick={(v) => change({ id: t.id, max_sessions: Number(v) })} />
        <Picks label="Spend per day" hint={`At the limit ${t.name} stops and tells you.`} picks={picks(limitPicks(t.spend_per_day, SPEND_LIMITS, dollars))} onPick={(v) => change({ id: t.id, spend_per_day: Number(v) })} />
        <Picks
          label="Change tasks on the board"
          hint="Move tasks between states and comment on them, as you."
          picks={[
            { id: "ask", label: "Ask first", on: !t.board_changes },
            { id: "allowed", label: "Allowed", on: !!t.board_changes },
          ]}
          onPick={(v) => change({ id: t.id, board_changes: v === "allowed" })}
        />
        <span aria-label="Who approves" className="px-3.5 py-3 ui-text-13.5 leading-snug text-muted">
          {approvalLine(t)}
        </span>
      </Box>
      <div className="pt-6">
        <Btn className="w-full text-error" onClick={() => setLeaving(true)}>{`Let ${t.name} go…`}</Btn>
      </div>
      {sheet && <RoutineSheet host={host} t={t} editing={sheet.editing} onClose={() => setSheet(null)} />}
      {leaving && (
        <Sheet label={`Let ${t.name} go`} onClose={() => setLeaving(false)}>
          <div className="flex flex-col gap-3 px-4 pb-2">
            <span className="chrome-text-16 font-semibold">{`Let ${t.name} go?`}</span>
            <span className="ui-text-13.5 leading-snug text-muted">{`${t.name}'s chat ends and its routines stop. The sessions ${t.name} started are kept, and so are its notes on the Mac.`}</span>
            {error && <span className="ui-text-12.5 text-error">{error}</span>}
            <Btn className="text-error" onClick={() => void letGo(host, t.id).then(() => showScreen(null), (e) => setError(errorText(e)))}>{`Let ${t.name} go`}</Btn>
            <Btn onClick={() => setLeaving(false)}>Cancel</Btn>
          </div>
        </Sheet>
      )}
    </div>
  );
}

function Files({ rows, none, onOpen }: { rows: MemoryRow[]; none: string; onOpen: (path: string) => void }) {
  return (
    <Box>
      {rows.map((r) => (
        <button key={r.path} type="button" data-memory={r.path} onClick={() => onOpen(r.path)} className="flex min-h-[46px] items-center gap-3 px-3.5 text-left large-text:flex-wrap large-text:py-2">
          <span className="min-w-0 flex-1 truncate ui-text-14.5 large-text:flex-none large-text:basis-full">{r.label}</span>
          <span className="flex-none ui-text-12.5 text-muted">{r.sub}</span>
        </button>
      ))}
      {rows.length === 0 && <span className="px-3.5 py-3 ui-text-13.5 text-muted">{none}</span>}
    </Box>
  );
}

function MemoryTab({ host, t }: { host: string; t: Teammate }) {
  const [overview, setOverview] = useState<MemoryOverview | null>(null);
  const [current, setCurrent] = useState<string | null>(null);
  const [file, setFile] = useState<{ path: string; read: FileRead } | null>(null);
  // The editor of the file shown, once the user pressed Edit (X133).
  const [editor, setEditor] = useState<Editor | null>(null);
  const latest = useRef(editor);
  latest.current = editor;
  // The new version of the file on screen, read only, instead of the user's text.
  const [showNew, setShowNew] = useState(false);
  // The text keeps its scroll and caret when another text is put in it.
  const { area, hold } = useKeptPlace();
  // The file whose save runs, and a failed save's error, shown only under its own file.
  const [saving, setSaving] = useState<string | null>(null);
  const [failed, setFailed] = useState<{ path: string; error: string } | null>(null);
  // What the editor holds at the moment a save ends; null when no editor is open.
  const editing = useRef<{ path: string; text: string } | null>(null);
  editing.current = file && editor ? { path: file.path, text: editor.text } : null;
  const [query, setQuery] = useState("");
  const [hits, setHits] = useState<MemoryHit[] | null>(null);
  const { busy, error, setError, run } = useBusy();
  useEffect(() => {
    const q = query.trim();
    if (!q) return setHits(null);
    let live = true;
    const wait = setTimeout(() => void searchMemory(host, t.id, q).then((found) => live && setHits(found), () => live && setHits([])), 200);
    return () => {
      live = false;
      clearTimeout(wait);
    };
  }, [host, t.id, query]);
  useEffect(() => {
    let live = true;
    memoryOf(host, t.id).then(
      (o) => live && setOverview(o),
      (e) => live && setError(errorText(e)),
    );
    return () => void (live = false);
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [host, t.id]);
  useEffect(() => {
    let live = true;
    if (overview?.last_night != null) void memoryFile(host, t.id, "MEMORY.md").then((text) => live && setCurrent(text), () => {});
    else setCurrent(null);
    return () => void (live = false);
  }, [host, t.id, overview]);
  const readFile = (path: string): Promise<FileRead> =>
    memoryFile(host, t.id, path).then(
      (text): FileRead => ({ state: "read", text }),
      (e): FileRead => ({ state: "failed", error: errorText(e) }),
    );
  const open = (path: string) => {
    setEditor(null);
    setShowNew(false);
    setFile({ path, read: { state: "reading" } });
    // MEMORY.md and TEAM.md are read by their watch below.
    if (!editable(path)) void readFile(path).then((read) => setFile((f) => (f?.path === path ? { path, read } : f)));
  };
  const watched = file && editable(file.path) ? file.path : null;
  // Read again while the sheet is open, as a teammate may write them.
  useFileWatch(
    watched && memoryKey(host, t.id, watched),
    () => readFile(watched ?? ""),
    (read) => {
      const path = watched ?? "";
      setFile((f) => (f?.path === path ? { path, read } : f));
      const was = latest.current;
      if (read.state !== "read" || !was) return;
      const next = onDisk(was, read.text);
      if (next.text !== was.text || next.theirs !== was.theirs) hold();
      if (next.theirs === null) setShowNew(false);
      setEditor(next);
    },
  );
  const save = (path: string, e: Editor) => {
    const sent = { path, text: e.text };
    const done = memorySaving(memoryKey(host, t.id, path));
    setSaving(path);
    setFailed((f) => (f?.path === path ? null : f));
    void saveMemory(host, t.id, path, sent.text, baseOfSave(e))
      .then(
        (o) => {
          setOverview(o);
          const after = afterSave(sent, editing.current);
          if (after === "gone") return;
          setFile({ path, read: { state: "read", text: sent.text } });
          if (after === "done") setEditor(null);
          else setEditor((now) => now && savedAs(now, sent.text));
        },
        // A save refused as stale shows the file's new version: its watch reads it once the save ended.
        (err) => (err as { code?: string }).code !== "stale" && setFailed({ path, error: errorText(err) }),
      )
      .finally(() => {
        setSaving(null);
        done();
      });
  };
  const fileText = file?.read.state === "read" ? file.read.text : null;
  const name = file?.path.split("/").pop() ?? "";
  const showing = showNew && editor?.theirs != null;
  const line = editor ? changedLine(name, editor, showing) : null;
  const main = line?.main ?? "Save";
  // A tap meant for the button's old label is not taken by its new one; the
  // tab stays mounted, so the guard is the open file's alone.
  const mainAt = useRef<MainLabel | null>(null);
  const shownPath = file?.path ?? null;
  useEffect(() => {
    mainAt.current = shownPath === null ? null : relabelled(mainAt.current, shownPath, main, Date.now());
  }, [shownPath, main]);
  const now = new Date();
  const rows = overview ? memoryRows(overview, dayOf(now), dayOf(now, 1)) : null;
  const diff = overview?.last_night != null && current != null ? nightDiff(overview.last_night, current) : null;
  const night = overview?.nights[0];
  return (
    <div className="scroll h-full px-3 pb-6">
      {error && <p className="m-0 px-1 pt-3 ui-text-12.5 text-error">{error}</p>}
      {!rows && !error && <p className="m-0 px-1 pt-3 ui-text-13.5 text-muted">Reading…</p>}
      {rows && <input aria-label="Search memory" type="search" value={query} onChange={(e) => setQuery(e.target.value)} placeholder={`Search ${t.name}'s memory`} className={cx(field, "mt-3")} />}
      {rows && hits && (
        <>
          <Heading title="Found" />
          <Box label="Found">
            {hits.map((h) => (
              <button key={`${h.path}:${h.line}`} type="button" data-hit={h.path} onClick={() => open(h.path)} className="flex flex-col gap-0.5 px-3.5 py-2.5 text-left">
                <span className="ui-text-14 leading-snug">{h.text}</span>
                <span className="ui-text-12.5 text-muted">{`${h.path} · line ${h.line}`}</span>
              </button>
            ))}
            {hits.length === 0 && <span className="px-3.5 py-3 ui-text-13.5 text-muted">Nothing found.</span>}
          </Box>
        </>
      )}
      {rows && !hits && (
        <>
          <WikiRow host={host} workspace={t.workspace} from={{ kind: "teammate", host, id: t.id, tab: "memory" }} memory />
          <Heading title="Always loaded" hint={`Every chat of ${t.name} starts with these two files.`} />
          <Files rows={rows.always} none="No files" onOpen={open} />
          {diff && night && (diff.added.length > 0 || diff.removed.length > 0) && (
            <>
              <Heading title="Last night" hint={`What ${t.name} changed in MEMORY.md from the day's log.`} />
              <Box label="Last night's changes">
                <div className="flex flex-col gap-1 px-3.5 py-3">
                  {diff.added.map((l) => (
                    <span key={`+${l}`} className="ui-text-13 leading-snug text-[#7ec699]">{`+ ${l}`}</span>
                  ))}
                  {diff.removed.map((l) => (
                    <span key={`-${l}`} className="ui-text-13 leading-snug text-muted line-through">{`− ${l}`}</span>
                  ))}
                </div>
              </Box>
              <div className="pt-2">
                <Btn className="h-9 scaled-text:h-auto scaled-text:min-h-9" disabled={busy} onClick={() => void run(async () => setOverview(await restoreMemory(host, t.id, night)))}>
                  Undo
                </Btn>
              </div>
            </>
          )}
          <Heading title="Daily log" hint={`What ${t.name} noted while working. The night reads it.`} />
          <Files rows={rows.logs} none="Nothing logged yet" onOpen={open} />
          <Heading title="Topic notes" hint={`Longer notes ${t.name} reads when a task needs them.`} />
          <Files rows={rows.notes} none="No notes yet" onOpen={open} />
        </>
      )}
      {file && (
        <Sheet
          label={file.path}
          onClose={() => {
            setFile(null);
            setEditor(null);
          }}
        >
          <div className="scroll flex flex-col gap-2 px-4 pb-2">
            <span className="chrome-text-16 font-semibold">{file.path}</span>
            {fileNote(file.path, t.name) && <span className="chrome-text-12.5 leading-snug text-muted">{fileNote(file.path, t.name)}</span>}
            {editor === null ? (
              <pre className="m-0 whitespace-pre-wrap break-words rounded-[10px] border border-border bg-bg p-3 font-mono ui-text-12.5 leading-relaxed">{file.read.state === "reading" ? "Reading…" : file.read.state === "failed" ? file.read.error : file.read.text}</pre>
            ) : (
              <>
                <textarea
                  ref={area}
                  aria-label={showing ? `${name}, new version, read only` : `Edit ${file.path}`}
                  rows={12}
                  readOnly={showing}
                  value={showing ? (editor.theirs ?? "") : editor.text}
                  onChange={(e) => setEditor({ ...editor, text: e.target.value })}
                  className="rounded-[10px] border border-border-strong bg-bg p-3 font-mono ui-text-12.5 leading-relaxed outline-none"
                />
                {!showing && <span className={cx("ui-text-12.5", fits(editor.text) ? "text-muted" : "text-error")}>{`${charCount(editor.text)} / ${MEMORY_LIMIT} characters`}</span>}
              </>
            )}
            {saveErrorUnder(failed, file.path) && <span className="ui-text-12.5 text-error">{saveErrorUnder(failed, file.path)}</span>}
            {line && (
              <div role="status" className="flex flex-col">
                <span className="flex items-start gap-1.5 ui-text-12 leading-snug text-fg">
                  <CircleAlert size={12} aria-hidden className="mt-[2px] shrink-0 text-blocked" />
                  <span className="min-w-0">{line.text}</span>
                </span>
                <button
                  type="button"
                  className="flex h-11 scaled-text:h-auto scaled-text:min-h-11 scaled-text:py-1 scaled-text:shrink-0 items-center self-start bg-transparent p-0 ui-text-12 text-accent"
                  onClick={() => {
                    hold();
                    if (editor?.theirs != null) setShowNew(!showing);
                    else if (editor) setEditor(bringBackMine(editor));
                  }}
                >
                  {line.action}
                </button>
              </div>
            )}
            {mayEdit(file.path, file.read) && editor === null && <Btn onClick={() => fileText !== null && setEditor(editorOf(fileText))}>Edit</Btn>}
            {editor !== null && (
              <Btn
                tone="primary"
                disabled={!showing && (saving === file.path || !fits(editor.text) || editor.text === baseOfSave(editor))}
                onClick={() => {
                  if (!takesClickOn(mainAt.current, file.path, Date.now())) return;
                  if (!showing) return save(file.path, editor);
                  hold();
                  setShowNew(false);
                  setEditor(takeNewVersion(editor));
                }}
              >
                {saving === file.path && !showing ? "Saving…" : main}
              </Btn>
            )}
          </div>
        </Sheet>
      )}
    </div>
  );
}

export function TeammateScreen({ host, id, tab }: { host: string; id: string; tab: TeammateTab }) {
  const team = useTeamData((s) => teamOf(s, host));
  const t = team.find((m) => m.id === id);
  const needs = useTeamData((s) => boardAsksOf(s, host).some((a) => a.teammate === id));
  const [error, setError] = useState<string | null>(null);
  const back = (
    <button type="button" aria-label="Back to sessions" onClick={() => showScreen(null)} className="flex h-10 w-10 items-center justify-center text-muted">
      <ChevronLeft size={24} />
    </button>
  );
  if (!t)
    return (
      <div className="flex h-full flex-col">
        <header className="flex items-center px-2 pb-2" style={{ paddingTop: "calc(var(--safe-top) + 6px)" }}>
          {back}
        </header>
        <p className="p-6 ui-text-14 text-muted">This teammate is no longer on the team, or its host is offline.</p>
      </div>
    );
  return (
    <div className="flex h-full flex-col">
      <header className="flex flex-none items-center gap-1 px-2 pb-2" style={{ paddingTop: "calc(var(--safe-top) + 6px)" }}>
        {back}
        <TeamMark name={t.name} color={t.color} size={30} />
        <div className="ml-1.5 flex min-w-0 flex-1 flex-col">
          <span className="truncate chrome-text-16 font-semibold">{t.name}</span>
          <span className="truncate chrome-text-12 text-faint">{teammateLine(t, team)}</span>
        </div>
        <button type="button" aria-label={t.paused ? `Resume ${t.name}` : `Pause ${t.name}`} onClick={() => void updateTeammate(host, { id: t.id, paused: !t.paused }).then(() => setError(null), (e) => setError(errorText(e)))} className="flex h-10 w-10 items-center justify-center text-muted">
          {t.paused ? <Play size={19} /> : <Pause size={19} />}
        </button>
      </header>
      <nav aria-label="Teammate" className="mx-4 mb-2 grid flex-none grid-cols-4 rounded-[12px] border border-border bg-panel p-[3px] large-text:flex large-text:overflow-x-auto">
        {TEAMMATE_TABS.map((x) => (
          <button key={x.id} type="button" aria-current={tab === x.id ? "page" : undefined} onClick={() => showScreen({ kind: "teammate", host, id, tab: x.id })} className={cx("pointer-hover flex h-9 scaled-text:h-auto scaled-text:min-h-9 scaled-text:py-1 min-w-0 items-center justify-center gap-1.5 rounded-[9px] chrome-text-14 large-text:flex-none large-text:px-3", tab === x.id ? "bg-border-strong font-semibold text-fg" : "text-muted")}>
            {x.label}
            {x.id === "chat" && tab !== "chat" && needs && <span className="h-[7px] w-[7px] rounded-full bg-blocked" />}
          </button>
        ))}
      </nav>
      {error && <p className="m-0 flex-none px-4 pb-2 ui-text-12.5 text-error">{error}</p>}
      <div className="min-h-0 flex-1">
        {tab === "chat" && <ChatTab key={t.id} host={host} t={t} />}
        {tab === "work" && <WorkTab host={host} t={t} />}
        {tab === "routines" && <RoutinesTab host={host} t={t} />}
        {tab === "memory" && <MemoryTab key={`${host}/${t.id}`} host={host} t={t} />}
      </div>
    </div>
  );
}
