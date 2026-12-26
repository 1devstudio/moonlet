// The @ menu of teammates (X146), in a channel's composer and New channel's goal.
import { useEffect, useRef } from "react";
import { cx } from "../lib/cx";

export function MentionMenu({ id, label, rows, note, sel, onSel, onPick, className }: { id: string; label: string; rows: { id: string; name: string; role: string; state: string }[]; note?: string | null; sel: number; onSel: (i: number) => void; onPick: (row: { id: string; name: string }) => void; className: string }) {
  // The arrows never take the row picked out of sight.
  const at = useRef<HTMLButtonElement>(null);
  useEffect(() => at.current?.scrollIntoView({ block: "nearest" }), [sel]);
  return (
    // A click in it leaves the focus in the input.
    <div onMouseDown={(e) => e.preventDefault()} id={id} role="listbox" aria-label={label} className={cx("absolute left-0 max-h-60 w-full max-w-[460px] overflow-y-auto rounded-[10px] border border-border-strong bg-panel p-1 shadow-2xl", className)}>
      {note && <div className="px-2 py-1.5 ui-text-12 text-faint">{note}</div>}
      {rows.map((m, i) => (
        <button key={m.id} ref={i === sel ? at : undefined} type="button" role="option" aria-selected={i === sel} className={cx("flex w-full items-baseline gap-2 rounded-md px-2 py-1.5 text-left ui-text-13", i === sel && "bg-hover")} onMouseEnter={() => onSel(i)} onClick={() => onPick(m)}>
          <span className="shrink-0 text-fg">@{m.name}</span>
          <span className="shrink-0 ui-text-12 text-muted">{m.role}</span>
          <span className="ml-auto min-w-0 truncate ui-text-12 text-faint">{m.state}</span>
        </button>
      ))}
    </div>
  );
}
