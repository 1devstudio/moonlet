// A teammate's Routines tab (X132): what it does on its own, its limits,
// and the dialog that adds or edits a routine.
import { useId, useMemo, useState } from "react";
import { workspaceBoards } from "../lib/boards";
import { cx } from "../lib/cx";
import type { Teammate } from "../lib/protocol";
import { useStore } from "../lib/store";
import { useTasks } from "../lib/tasksStore";
import { type RoutineForm, approvalPatch, approvalPicks, SESSION_LIMITS, SPEND_LIMITS, dollars, emptyRoutine, limitPicks, routineForm, routineOf, routineSwitched, routineWhen, withRoutine, withoutRoutine } from "../lib/team";
import { teamOf, updateTeammate, useTeam } from "../lib/teamStore";
import { wsKey } from "../lib/workspaces";
import { Card, Row, Section, Segmented, Switch } from "./settings/controls";
import { Button, Dialog, Field, inputCls, selectCls } from "./ui";

/** When a routine last ran, as its card says. */
const lastRan = (at: number | null | undefined): string => (at ? ` Last ran ${new Date(at).toLocaleString(undefined, { weekday: "short", hour: "numeric", minute: "2-digit" })}.` : "");

function LimitRow({ label, hint, picks, onPick }: { label: string; hint: string; picks: { value: number; label: string; on: boolean }[]; onPick: (value: number) => void }) {
  const id = useId();
  const options = picks.map((p) => ({ id: String(p.value), label: p.label }));
  return (
    <Row label={label} hint={hint} labelId={id}>
      <Segmented labelledBy={id} value={String(picks.find((p) => p.on)?.value ?? 0)} options={options} onChange={(v) => onPick(Number(v))} />
    </Row>
  );
}

export function Routines({ host, t }: { host: string; t: Teammate }) {
  const open = (routine?: string) => useStore.setState({ dialog: { kind: "routine", host, teammate: t.id, routine } });
  const changes = useId();
  const approves = useId();
  const edits = useId();
  const approval = approvalPicks(t);
  return (
    <aside aria-label="Routines" className="flex min-h-0 flex-1 flex-col gap-5 overflow-y-auto p-4">
      <Section title="Routines" hint={`What ${t.name} does on its own. Each run is a message in ${t.name}'s chat.`}>
        <Card>
          {(t.routines ?? []).map((r) => (
            <div key={r.id} data-routine={r.name} className="flex items-start gap-3 px-4 py-3.5">
              <button type="button" className="flex min-w-0 flex-1 flex-col gap-[3px] text-left" aria-label={`Edit ${r.name}`} onClick={() => open(r.id)}>
                <span className={cx("ui-text-13 font-medium", r.on ? "text-fg" : "text-muted")}>{r.name}</span>
                <span className="ui-text-12 leading-snug text-muted">
                  {routineWhen(r)} {r.text}
                  {lastRan(r.last_ran)}
                </span>
              </button>
              <span id={`routine-${r.id}`} className="sr-only">
                {r.name}
              </span>
              <Switch labelledBy={`routine-${r.id}`} on={r.on} onChange={(on) => updateTeammate(host, routineSwitched(t, r.id, on))} />
            </div>
          ))}
          {(t.routines ?? []).length === 0 && <Row label="No routines" hint={`${t.name} works only when you or a teammate ask.`} />}
        </Card>
        <div>
          <Button size="sm" onClick={() => open()}>
            New routine…
          </Button>
        </div>
      </Section>
      <Section title="Limits" hint={`What ${t.name} may do without asking.`}>
        <Card>
          <LimitRow label="Sessions at once" hint={`More work waits in ${t.name}'s queue.`} picks={limitPicks(t.max_sessions, SESSION_LIMITS, String)} onPick={(n) => updateTeammate(host, { id: t.id, max_sessions: n })} />
          <LimitRow label="Spend per day" hint={`At the limit ${t.name} stops and tells you.`} picks={limitPicks(t.spend_per_day, SPEND_LIMITS, dollars)} onPick={(n) => updateTeammate(host, { id: t.id, spend_per_day: n })} />
          <Row label="Change tasks on the board" hint="Move tasks between states and comment on them, as you." labelId={changes}>
            <Segmented
              labelledBy={changes}
              value={t.board_changes ? "allowed" : "ask"}
              options={[
                { id: "ask", label: "Ask first" },
                { id: "allowed", label: "Allowed" },
              ]}
              onChange={(v) => updateTeammate(host, { id: t.id, board_changes: v === "allowed" })}
            />
          </Row>
          <Row label={`Approve what ${t.name}'s sessions ask`} hint={approval.hint} labelId={approves}>
            <Segmented labelledBy={approves} value={approval.value} options={approval.options} onChange={(v) => updateTeammate(host, approvalPatch(t, v))} />
          </Row>
          <Row label="Change teammates' profiles" hint={`${t.name}'s own and the other teammates', and ask you to hire. What widens what a teammate may reach or spend still asks you.`} labelId={edits}>
            <Segmented
              labelledBy={edits}
              value={t.edits_team ? "allowed" : "no"}
              options={[
                { id: "no", label: "Not allowed" },
                { id: "allowed", label: "Allowed" },
              ]}
              onChange={(v) => updateTeammate(host, { id: t.id, edits_team: v === "allowed" })}
            />
          </Row>
        </Card>
      </Section>
    </aside>
  );
}

const KINDS = [
  { id: "task", label: "A task changes" },
  { id: "session", label: "A session changes" },
  { id: "schedule", label: "On a schedule" },
] as const;

export function RoutineDialog({ host, teammate, routine }: { host: string; teammate: string; routine?: string }) {
  const close = () => useStore.setState({ dialog: null });
  const t = useTeam((s) => teamOf(s, host).find((m) => m.id === teammate));
  const config = useTasks((s) => s.config);
  const boards = useMemo(() => (t ? workspaceBoards(config?.boards, wsKey(host, t.workspace), null) : []), [config, host, t]);
  const editing = t?.routines?.find((r) => r.id === routine);
  const [form, setForm] = useState<RoutineForm>(() => (editing ? routineForm(editing) : emptyRoutine(boards[0]?.name ?? "", boards[0]?.columns?.[0]?.name ?? "")));
  const when = useId();
  if (!t) return null;
  const made = routineOf(form, editing?.on ?? true);
  const set = (patch: Partial<RoutineForm>) => setForm((f) => ({ ...f, ...patch }));
  const columns = boards.find((b) => b.name === form.board)?.columns ?? [];
  const submit = () => {
    if (!made) return;
    updateTeammate(host, withRoutine(t, made));
    close();
  };
  return (
    <Dialog
      title={editing ? `${editing.name}` : `New routine for ${t.name}`}
      width={520}
      onClose={close}
      footer={
        <>
          {editing && (
            <Button
              variant="danger"
              onClick={() => {
                updateTeammate(host, withoutRoutine(t, editing.id));
                close();
              }}
            >
              Remove
            </Button>
          )}
          <span className="flex-1" />
          <Button variant="ghost" onClick={close}>
            Cancel
          </Button>
          <Button variant="primary" disabled={!made} onClick={submit}>
            {editing ? "Save" : "Add routine"}
          </Button>
        </>
      }
    >
      <Field label="Name">
        <input autoFocus aria-label="Name" className={inputCls} value={form.name} placeholder="Hand to QA" onChange={(e) => set({ name: e.target.value })} />
      </Field>
      <div className="mb-3">
        <span id={when} className="mb-1 block ui-text-11.5 font-medium text-muted">
          When
        </span>
        <Segmented labelledBy={when} value={form.kind} options={KINDS} onChange={(kind) => set({ kind })} />
      </div>
      {form.kind === "task" && (
        <div className="grid grid-cols-2 gap-3">
          <Field label="Board">
            {boards.length > 0 ? (
              <select aria-label="Board" className={selectCls} value={form.board} onChange={(e) => set({ board: e.target.value, column: boards.find((b) => b.name === e.target.value)?.columns?.[0]?.name ?? "" })}>
                {!boards.some((b) => b.name === form.board) && <option value={form.board}>{form.board}</option>}
                {boards.map((b) => (
                  <option key={b.id} value={b.name}>
                    {b.name}
                  </option>
                ))}
              </select>
            ) : (
              <input aria-label="Board" className={inputCls} value={form.board} placeholder="Acme" onChange={(e) => set({ board: e.target.value })} />
            )}
          </Field>
          <Field label="Lands in">
            {columns.length > 0 ? (
              <select aria-label="Column" className={selectCls} value={form.column} onChange={(e) => set({ column: e.target.value })}>
                {!columns.some((c) => c.name === form.column) && <option value={form.column}>{form.column}</option>}
                {columns.map((c) => (
                  <option key={c.name} value={c.name}>
                    {c.name}
                  </option>
                ))}
              </select>
            ) : (
              <input aria-label="Column" className={inputCls} value={form.column} placeholder="Testing" onChange={(e) => set({ column: e.target.value })} />
            )}
          </Field>
        </div>
      )}
      {form.kind === "session" && (
        <Field label={`A session ${t.name} started`}>
          <select aria-label="Session change" className={selectCls} value={form.change} onChange={(e) => set({ change: e.target.value as RoutineForm["change"] })}>
            <option value="pr_ready">Its pull request is ready</option>
            <option value="pr_merged">Its pull request merges</option>
          </select>
        </Field>
      )}
      {form.kind === "schedule" && (
        <Field label="Time of day" hint="As 9:00 or 14:30, in this Mac's time.">
          <input aria-label="Time of day" className={inputCls} value={form.at} placeholder="9:00" onChange={(e) => set({ at: e.target.value })} />
        </Field>
      )}
      <Field label={`What ${t.name} does`} hint={`Runs as a message in ${t.name}'s chat, so you see every run and can answer it.`}>
        <textarea aria-label="What to do" rows={5} className={cx(inputCls, "resize-y leading-snug")} value={form.text} onChange={(e) => set({ text: e.target.value })} />
      </Field>
      <label className="flex items-center gap-2 ui-text-12.5 text-fg">
        <input type="checkbox" checked={form.workingDays} onChange={(e) => set({ workingDays: e.target.checked })} />
        Only on working days
      </label>
    </Dialog>
  );
}
