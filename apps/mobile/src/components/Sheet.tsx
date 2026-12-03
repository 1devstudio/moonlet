import { type ReactNode, useEffect, useRef } from "react";
import { createPortal } from "react-dom";
import { useLayout } from "../lib/layout";
import { cx } from "./ui";

/** The sheets open, the last on top: Esc closes only that one. */
const stack: object[] = [];

/** A bottom sheet over the screen; a tap outside closes it. It renders into
 * the body: iOS stacks a `.scroll` screen's fixed children inside it, which
 * left the tab bar over sheets opened from a tab. Beside the iPad's sidebar
 * it is a panel in the middle of the screen instead (X126); Esc closes it. */
export function Sheet({ label, onClose, children }: { label: string; onClose: () => void; children: ReactNode }) {
  const centred = useLayout().kind !== "phone";
  const close = useRef(onClose);
  close.current = onClose;
  useEffect(() => {
    const me = {};
    stack.push(me);
    const onKey = (e: KeyboardEvent) => {
      if (e.key !== "Escape" || stack[stack.length - 1] !== me) return;
      e.preventDefault();
      close.current();
    };
    window.addEventListener("keydown", onKey);
    return () => {
      window.removeEventListener("keydown", onKey);
      stack.splice(stack.indexOf(me), 1);
    };
  }, []);
  return createPortal(
    <div className={cx("fixed inset-0 z-40 flex flex-col", centred ? "items-center justify-center p-6" : "justify-end")}>
      <div className="absolute inset-0 bg-black/55" onClick={onClose} aria-hidden="true" />
      <section
        role="dialog"
        aria-label={label}
        className={cx("relative flex flex-col bg-panel", centred ? "max-h-[80%] w-full max-w-[480px] rounded-[16px] border border-border-strong pt-4 pb-3 shadow-[0_24px_64px_rgb(0_0_0/0.55)]" : "max-h-[88%] rounded-t-[22px] border-t border-border-strong")}
        style={centred ? undefined : { paddingBottom: "max(var(--safe-bottom), 12px)" }}
      >
        {!centred && (
          <div className="flex justify-center pt-2 pb-1">
            <span className="h-[5px] w-9 rounded-full bg-border-strong" />
          </div>
        )}
        {children}
      </section>
    </div>,
    document.body,
  );
}
