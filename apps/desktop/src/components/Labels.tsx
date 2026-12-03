// Session labels (X130): the Labels submenu of a session's menu, and the
// New label and Edit labels dialogs. What they show and change is worked
// out in lib/labels.ts.
import { Check, Plus, Trash2 } from "lucide-react";
import { useMemo, useState } from "react";
import { rpc } from "../lib/daemon";
import { type LabelChange, editLabelEverywhere, editableLabels, freeColor, labelsInUse, labelsMenuPlan, newLabel, rowChange, toggleLabel, withLabels } from "../lib/labels";
import { M, type Session, type SessionLabel, type WorkspaceColor } from "../lib/protocol";
import { errorToast, useStore } from "../lib/store";
import { WORKSPACE_COLORS } from "../lib/workspaces";
import type { MenuItem } from "./Menu";
import { LabelDot } from "./SessionRowView";
import { Button, Dialog, Field, IconButton, inputCls } from "./ui";

const close = () => useStore.setState({ dialog: null });

/** Every session the app shows, whatever its host. */
const allSessions = (sessions: Record<string, Session[]>) => Object.values(sessions).flat();

/** Saves a session's labels, shown at once: the next change builds on
 *  them without waiting for the daemon's word. */
function save(host: string, id: string, labels: SessionLabel[]) {
  useStore.setState((st) => ({ sessions: withLabels(st.sessions, [{ host, id, labels }]) }));
  return rpc(host, M.sessionUpdate, { id, labels }).catch(errorToast);
}

/** The Labels submenu of `s`'s menu: the labels in use, this session's
 *  ticked, then New label… and Edit labels…. */
export function labelsMenu(host: string, s: Session): MenuItem {
  const plan = labelsMenuPlan(s, labelsInUse(allSessions(useStore.getState().sessions)));
  const open = useStore.setState;
  return {
    kind: "submenu",
    label: "Labels",
    icon: <span className="flex size-[14px] shrink-0 items-center justify-center"><LabelDot color="grey" /></span>,
    items: [
      ...plan.choices.map((l): MenuItem => ({ label: l.name, icon: <LabelDot color={l.color} />, checked: l.on, onSelect: () => void save(host, s.id, toggleLabel(s.labels, l)) })),
      ...(plan.divider ? [{ kind: "divider" as const }] : []),
      { label: "New label…", icon: <Plus size={14} className="text-muted" />, onSelect: () => open({ dialog: { kind: "new-label", host, session: s.id } }) },
      { label: "Edit labels…", disabled: plan.editDisabled, onSelect: () => open({ dialog: { kind: "edit-labels" } }) },
    ],
  };
}

/** The colour swatches. Pressing one does not take the focus, so a name
 *  being typed beside them is saved with the colour, not before it. */
function Colors({ value, onChange, name }: { value: WorkspaceColor; onChange: (c: WorkspaceColor) => void; name: string }) {
  return (
    <div role="radiogroup" aria-label={name} className="flex gap-2">
      {WORKSPACE_COLORS.map((c) => (
        <button
          key={c.id}
          type="button"
          role="radio"
          aria-checked={value === c.id}
          aria-label={c.label}
          onMouseDown={(e) => e.preventDefault()}
          onClick={() => onChange(c.id)}
          className="flex size-5 items-center justify-center rounded-full text-[#161616]"
          style={{ background: c.hex }}
        >
          {value === c.id && <Check size={12} strokeWidth={3} />}
        </button>
      ))}
    </div>
  );
}

export function NewLabelDialog({ host, sessionId }: { host: string; sessionId: string }) {
  const sessions = useStore((s) => s.sessions);
  const inUse = useMemo(() => labelsInUse(allSessions(sessions)), [sessions]);
  const session = sessions[host]?.find((s) => s.id === sessionId);
  const [name, setName] = useState("");
  const [color, setColor] = useState<WorkspaceColor>(() => freeColor(inUse));
  const labels = session ? newLabel(session.labels, inUse, name, color) : null;
  const create = () => {
    if (!labels) return;
    void save(host, sessionId, labels);
    close();
  };
  return (
    <Dialog
      title="New label"
      width={380}
      onClose={close}
      footer={
        <>
          <Button variant="ghost" onClick={close}>
            Cancel
          </Button>
          <Button variant="primary" disabled={!labels} onClick={create}>
            Create
          </Button>
        </>
      }
    >
      <Field label="Name">
        <input autoFocus aria-label="Label name" maxLength={40} className={inputCls} value={name} placeholder="Release 0.3" onChange={(e) => setName(e.target.value)} onKeyDown={(e) => e.key === "Enter" && create()} />
      </Field>
      <Field label="Colour">
        <Colors value={color} onChange={setColor} name="Colour" />
      </Field>
    </Dialog>
  );
}

/** One label of Edit labels: its name, saved on leaving the field, its
 *  colour and Delete, each applied to every session of one's own that
 *  carries it, on every host. */
function LabelRow({ label }: { label: SessionLabel }) {
  const [name, setName] = useState(label.name);
  const apply = (change: LabelChange | null) => {
    for (const p of editLabelEverywhere(useStore.getState().sessions, label.name, change)) void save(p.host, p.id, p.labels);
  };
  const edit = (color?: WorkspaceColor) => {
    const change = rowChange(label, name, color);
    if (change) apply(change);
    else setName(label.name);
  };
  return (
    <div data-label={label.name} className="flex items-center gap-3 py-1.5">
      <input aria-label={`Name of ${label.name}`} maxLength={40} className={inputCls} value={name} onChange={(e) => setName(e.target.value)} onBlur={() => edit()} onKeyDown={(e) => e.key === "Enter" && e.currentTarget.blur()} />
      <Colors value={label.color} onChange={edit} name={`Colour of ${label.name}`} />
      <IconButton title={`Delete ${label.name}`} className="h-7 w-7 shrink-0" onClick={() => apply(null)}>
        <Trash2 size={14} />
      </IconButton>
    </div>
  );
}

export function EditLabelsDialog() {
  const sessions = useStore((s) => s.sessions);
  const inUse = useMemo(() => editableLabels(sessions), [sessions]);
  return (
    <Dialog
      title="Edit labels"
      width={460}
      onClose={close}
      footer={
        <Button variant="primary" onClick={close}>
          Done
        </Button>
      }
    >
      {inUse.length === 0 && <p className="ui-text-13 text-muted">No session has a label.</p>}
      {inUse.map((l) => (
        // Renamed, a label is another row: its field starts from the new name.
        <LabelRow key={l.name} label={l} />
      ))}
      <p className="mt-2 ui-text-11.5 text-faint">A change is made on every session of yours that has the label.</p>
    </Dialog>
  );
}
