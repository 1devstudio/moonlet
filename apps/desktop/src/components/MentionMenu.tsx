// The @ menu of teammates (X146), in a channel's composer and New channel's goal.
import { useEffect, useRef } from "react";
import { cx } from "../lib/cx";
import type { Teammate } from "../lib/protocol";
import { Mark, posterOf } from "./ChannelPost";
import { Kbd, StateGlyph } from "./ui";

export function MentionMenu({ id, label, team, rows, note, hint, sel, onSel, onPick, className }: { id: string; label: string; team: readonly Teammate[]; rows: { id: string; name: string; role: string; state: string }[]; note?: string | null; /** What picking one does. */ hint: string; sel: number; onSel: (i: number) => void; onPick: (row: { id: string; name: string }) => void; className: string }) {
  // The arrows never take the row picked out of sight.
  const at = useRef<HTMLButtonElement>(null);
  useEffect(() => at.current?.scrollIntoView({ block: "nearest" }), [sel]);
  return (
    // A click in it leaves the focus in the input.
    <div onMouseDown={(e) => e.preventDefault()} className={cx("absolute left-0 z-30 w-full max-w-[384px] overflow-hidden rounded-[10px] border border-border-strong bg-[#232323] p-1 shadow-2xl", className)}>
      <div className="px-2.5 pb-1 pt-1.5 ui-text-11 uppercase tracking-[0.08em] text-faint">{label}</div>
      <div id={id} role="listbox" aria-label={label} className="max-h-60 overflow-y-auto">
        {note && <div className="px-2.5 py-1.5 ui-text-12.5 text-muted">{note}</div>}
        {rows.map((m, i) => (
          <button key={m.id} ref={i === sel ? at : undefined} type="button" role="option" aria-selected={i === sel} className={cx("flex h-8 w-full items-center gap-2 rounded-md px-2.5 text-left", i === sel && "bg-[#2c2c2c]")} onMouseEnter={() => onSel(i)} onClick={() => onPick(m)}>
            <Mark who={posterOf(team, m.id)} size={18} />
            <span className="shrink-0 font-mono ui-text-12.5 text-fg">@{m.name}</span>
            <span className="min-w-0 shrink-[2] truncate ui-text-12.5 text-muted">{m.role}</span>
            <span className="ml-auto flex min-w-0 items-center gap-1 ui-text-11.5 text-faint">
              {m.state.startsWith("working") && <StateGlyph state="working" size={12} />}
              <span className="truncate">{m.state}</span>
            </span>
          </button>
        ))}
      </div>
      {rows.length > 0 && (
        <div className="mt-1 border-t border-border px-2.5 py-1.5 ui-text-11.5 text-muted">
          <Kbd>↵</Kbd> {hint}
        </div>
      )}
    </div>
  );
}
