// Session labels (X130): the Labels submenu of a session's menu, and the
// New label and Edit labels dialogs. What they show and change is worked
// out in lib/labels.ts.
import { Check, Plus, Trash2 } from "lucide-react";
import { useMemo, useState } from "react";
import { rpc } from "../lib/daemon";
import { editLabel, freeColor, labelChoices, labelsInUse, newLabel, toggleLabel } from "../lib/labels";
import { M, type Session, type SessionLabel, type WorkspaceColor } from "../lib/protocol";
import { errorToast, useStore } from "../lib/store";
import { WORKSPACE_COLORS } from "../lib/workspaces";
import type { MenuItem } from "./Menu";
import { LabelDot } from "./SessionRowView";
import { Button, Dialog, Field, IconButton, inputCls } from "./ui";

const close = () => useStore.setState({ dialog: null });

/** Every session the app shows, whatever its host. */
const allSessions = (sessions: Record<string, Session[]>) => Object.values(sessions).flat();

const save = (host: string, id: string, labels: SessionLabel[]) => rpc(host, M.sessionUpdate, { id, labels }).catch(errorToast);

/** The Labels submenu of `s`'s menu: the labels in use, this session's
 *  ticked, then New label… and Edit labels…. */
export function labelsMenu(host: string, s: Session): MenuItem {
  const inUse = labelsInUse(allSessions(useStore.getState().sessions));
  const dialog = useStore.setState;
  return {
    kind: "submenu",
    label: "Labels",
    icon: <span className="flex size-[14px] shrink-0 items-center justify-center"><LabelDot color="grey" /></span>,
    items: [
      ...labelChoices(s, inUse).map((l): MenuItem => ({ label: l.name, icon: <LabelDot color={l.color} />, checked: l.on, onSelect: () => void save(host, s.id, toggleLabel(s.labels, l)) })),
      ...(inUse.length ? [{ kind: "divider" as const }] : []),
      { label: "New label…", icon: <Plus size={14} className="text-muted" />, onSelect: () => dialog({ dialog: { kind: "new-label", host, session: s.id } }) },
      { label: "Edit labels…", disabled: inUse.length ? undefined : "No labels yet", onSelect: () => dialog({ dialog: { kind: "edit-labels" } }) },
    ],
  };
}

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
 *  colour and Delete, each applied to every session that carries it. */
function LabelRow({ label }: { label: SessionLabel }) {
  const [name, setName] = useState(label.name);
  const apply = (change: Parameters<typeof editLabel>[2]) => {
    const { sessions } = useStore.getState();
    // A copy of a session another member runs is that member's to change.
    for (const [host, list] of Object.entries(sessions)) {
      for (const patch of editLabel(list.filter((s) => !s.owner), label.name, change)) void save(host, patch.id, patch.labels);
    }
  };
  const rename = () => {
    if (name.trim() && name.trim() !== label.name) apply({ name });
    else setName(label.name);
  };
  return (
    <div data-label={label.name} className="flex items-center gap-3 py-1.5">
      <input aria-label={`Name of ${label.name}`} maxLength={40} className={inputCls} value={name} onChange={(e) => setName(e.target.value)} onBlur={rename} onKeyDown={(e) => e.key === "Enter" && e.currentTarget.blur()} />
      <Colors value={label.color} onChange={(color) => apply({ color })} name={`Colour of ${label.name}`} />
      <IconButton title={`Delete ${label.name}`} className="h-7 w-7 shrink-0" onClick={() => apply(null)}>
        <Trash2 size={14} />
      </IconButton>
    </div>
  );
}

export function EditLabelsDialog() {
  const sessions = useStore((s) => s.sessions);
  const inUse = useMemo(() => labelsInUse(allSessions(sessions)), [sessions]);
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
      <p className="mt-2 ui-text-11.5 text-faint">A change is made on every session that has the label.</p>
    </Dialog>
  );
}
