import { type ReactNode, useEffect, useLayoutEffect, useRef, useState } from "react";
import { createPortal } from "react-dom";
import { Check, ChevronRight } from "lucide-react";
import { firstActive, menuKey, sameItem } from "../lib/menuNav";
import { menuSide, menuTop, submenuLeft } from "../lib/menuPlace";
import { cx } from "./ui";

export type MenuItem =
  | {
      kind?: "item";
      label: string;
      icon?: ReactNode;
      checked?: boolean;
      danger?: boolean;
      hint?: string;
      description?: ReactNode;
      /** Drawn at the row's right, before its check: the board switcher's column bars. */
      aside?: ReactNode;
      /** Why it can't be picked now: shown greyed, the reason as its tooltip. */
      disabled?: string;
      /** A pick leaves the menu open, for a list several are picked from. */
      keepOpen?: boolean;
      onSelect: () => void;
    }
  | { kind: "submenu"; label: string; icon?: ReactNode; items: MenuItem[]; disabled?: string }
  | { kind: "divider" }
  | { kind: "label"; label: string };

export function MenuItems({
  items,
  onClose,
  active = null,
  offset = 0,
  onActive,
}: {
  items: MenuItem[];
  onClose: () => void;
  /** The item ↑ and ↓ (or the mouse) made active, counted from the menu's first item. */
  active?: number | null;
  /** Where these items start in the menu: a footer's come after the list's. */
  offset?: number;
  onActive?: (i: number) => void;
}) {
  const [open, setOpen] = useState<number | null>(null);
  return (
    <>
      {items.map((it, i) => {
        if (it.kind === "divider") return <div key={i} className="my-1 border-t border-border" />;
        if (it.kind === "label")
          return (
            <div key={i} className="px-3 pb-1 pt-2 ui-text-11 font-medium uppercase tracking-[0.08em] text-faint">
              {it.label}
            </div>
          );
        if (it.kind === "submenu" && it.disabled)
          return (
            <button key={i} type="button" disabled title={it.disabled} className="flex w-full cursor-default items-center gap-2.5 rounded-md px-3 py-[7px] text-left ui-text-14 opacity-50">
              {it.icon}
              <span className="flex-1 truncate whitespace-nowrap">{it.label}</span>
              <ChevronRight size={14} className="text-muted" />
            </button>
          );
        if (it.kind === "submenu")
          return (
            <div key={i} className="relative" onMouseEnter={() => setOpen(i)} onMouseLeave={() => setOpen((o) => (o === i ? null : o))}>
              {/* A button, so a click or the keyboard opens it too. */}
              <button
                type="button"
                aria-haspopup="menu"
                aria-expanded={open === i}
                onClick={() => setOpen((o) => (o === i ? null : i))}
                className={cx("flex w-full cursor-default items-center gap-2.5 rounded-md px-3 py-[7px] text-left ui-text-14", open === i && "bg-hover")}
              >
                {it.icon}
                <span className="flex-1 truncate whitespace-nowrap">{it.label}</span>
                <ChevronRight size={14} className="text-muted" />
              </button>
              {open === i && <Submenu items={it.items} onClose={onClose} />}
            </div>
          );
        return (
          <button
            key={i}
            data-active={active === i + offset || undefined}
            onMouseMove={onActive && active !== i + offset ? () => onActive(i + offset) : undefined}
            disabled={!!it.disabled}
            title={it.disabled}
            className={cx("flex w-full items-center gap-2.5 rounded-md px-3 py-[7px] text-left ui-text-14", it.disabled ? "opacity-50" : onActive ? active === i + offset && "bg-hover" : "hover:bg-hover", it.danger && "text-error")}
            onClick={() => {
              if (!it.keepOpen) onClose();
              it.onSelect();
            }}
          >
            {it.icon}
            {it.description ? (
              <span className="flex min-w-0 flex-1 flex-col">
                <span className="truncate">{it.label}</span>
                <span className="truncate ui-text-12.5 text-muted">{it.description}</span>
              </span>
            ) : (
              <span className="flex-1 truncate">{it.label}</span>
            )}
            {it.hint && <span className="font-mono ui-text-11.5 text-faint">{it.hint}</span>}
            {it.aside}
            {it.checked && <Check size={14} className="text-fg" />}
          </button>
        );
      })}
    </>
  );
}

/** A submenu beside its item, placed against the window rather than in the
 *  menu's flow, so a menu that scrolls (X112) never clips it. */
function Submenu({ items, onClose }: { items: MenuItem[]; onClose: () => void }) {
  const box = useRef<HTMLDivElement>(null);
  const [at, setAt] = useState<{ left: number; top: number } | null>(null);
  useLayoutEffect(() => {
    const row = box.current?.parentElement;
    const item = row?.getBoundingClientRect();
    // Beside the menu's edge, not the row's, which a scrollbar narrows.
    const panel = row?.closest("[data-menu-panel]")?.getBoundingClientRect() ?? item;
    const own = box.current?.getBoundingClientRect();
    if (!item || !panel || !own) return;
    setAt({ left: submenuLeft(panel.left, panel.right, own.width, window.innerWidth), top: menuTop(item.top - 5, own.height, window.innerHeight) });
  }, [items.length]);
  return (
    <div
      ref={box}
      data-menu-panel
      style={{ position: "fixed", left: at?.left ?? -9999, top: at?.top ?? 0, visibility: at ? "visible" : "hidden" }}
      className="z-50 max-h-[calc(100vh-16px)] min-w-[200px] overflow-y-auto rounded-xl border border-border-strong bg-[#232323] p-1 shadow-2xl"
    >
      <MenuItems items={items} onClose={onClose} />
    </div>
  );
}

/**
 * Click-to-open menu anchored to its trigger, with hover submenus. Rendered
 * in a portal so scroll containers (the sidebar) never clip it.
 */
export function Menu({
  trigger,
  items,
  align = "left",
  side = "bottom",
  width = 230,
  search,
  footer = [],
  note,
}: {
  trigger: (open: () => void) => ReactNode;
  items: MenuItem[];
  align?: "left" | "right";
  side?: "bottom" | "top";
  width?: number;
  /** A search box above the items; the caller filters `items` by `query`. */
  search?: { placeholder: string; query: string; onQuery: (q: string) => void; /** No item is active until something is typed. */ idle?: boolean };
  /** Items below the list, outside its scrolling: the board switcher's New board and Manage. */
  footer?: MenuItem[];
  /** A line of explanation at the menu's bottom. */
  note?: string;
}) {
  const [rect, setRect] = useState<DOMRect | null>(null);
  // The menu's height as it opened, before any cap: a search that shortens the list never moves it to the other side.
  const [height, setHeight] = useState(0);
  const anchor = useRef<HTMLDivElement>(null);
  const panel = useRef<HTMLDivElement>(null);
  const open = rect !== null;
  useLayoutEffect(() => setHeight(rect ? (panel.current?.offsetHeight ?? 0) : 0), [rect]);
  // ↑ and ↓ move through the items, the footer's too, ↵ picks one (X50
  // board switcher); the mouse moves the same highlight. A searchable menu
  // starts on its checked item, and on the first match as the search changes.
  const all = [...items, ...footer];
  const itemsRef = useRef(all);
  itemsRef.current = all;
  const [active, setActive] = useState<number | null>(null);
  const activeLabel = useRef<string | null>(null);
  const label = (i: number | null) => {
    const it = i === null ? undefined : all[i];
    return it && "label" in it ? it.label : null;
  };
  const activate = (i: number | null) => {
    activeLabel.current = label(i);
    setActive(i);
  };
  const query = search?.query;
  const wasOpen = useRef(false);
  useEffect(() => {
    const opening = open && !wasOpen.current;
    wasOpen.current = open;
    if (!open || !search) return activate(null);
    activate(firstActive(all, search.idle && !search.query ? "idle" : opening ? "open" : "search"));
  }, [open, query]);
  // Items that change while the menu is open keep the active one where it went.
  const now = open ? sameItem(all, active, activeLabel.current) : null;
  const activeRef = useRef(now);
  activeRef.current = now;
  useEffect(() => {
    if (now !== active) activate(now);
    panel.current?.querySelector("[data-active]")?.scrollIntoView({ block: "nearest" });
  }, [now]);
  useEffect(() => {
    if (!open) return;
    const onKey = (e: KeyboardEvent) => {
      if (e.key === "Escape") {
        // The menu's own Escape; a dialog around it must not also close.
        e.stopPropagation();
        return setRect(null);
      }
      const act = menuKey(e, itemsRef.current, activeRef.current);
      if (act) {
        // The menu's own keys: nothing under it moves or submits.
        e.preventDefault();
        e.stopPropagation();
        if ("move" in act) return activate(act.move);
        const picked = itemsRef.current[act.pick];
        const item = picked.kind === undefined || picked.kind === "item" ? picked : null;
        if (!item?.keepOpen) setRect(null);
        item?.onSelect();
        return;
      }
      // A single-character hint doubles as the item's shortcut while the menu is open.
      if (e.metaKey || e.ctrlKey || e.altKey || (e.target as HTMLElement | null)?.tagName === "INPUT") return;
      const hit = itemsRef.current.find((it) => (it.kind === undefined || it.kind === "item") && it.hint?.length === 1 && it.hint === e.key);
      if (hit && (hit.kind === undefined || hit.kind === "item")) {
        e.preventDefault();
        setRect(null);
        hit.onSelect();
      }
    };
    const onDown = (e: MouseEvent) => {
      const t = e.target as Node;
      if (!panel.current?.contains(t) && !anchor.current?.contains(t)) setRect(null);
    };
    const onScroll = () => setRect(null);
    window.addEventListener("keydown", onKey, true);
    window.addEventListener("mousedown", onDown, true);
    window.addEventListener("resize", onScroll);
    return () => {
      window.removeEventListener("keydown", onKey, true);
      window.removeEventListener("mousedown", onDown, true);
      window.removeEventListener("resize", onScroll);
    };
  }, [open]);
  const toggle = () => {
    search?.onQuery("");
    setRect((r) => (r ? null : (anchor.current?.getBoundingClientRect() ?? null)));
  };
  const style: React.CSSProperties = { width, position: "fixed" };
  if (rect) {
    style.left = align === "right" ? Math.max(8, rect.right - width) : Math.min(rect.left, window.innerWidth - width - 8);
    const { maxHeight, ...at } = menuSide(rect, height, window.innerHeight, side);
    Object.assign(style, at, height ? { maxHeight } : {});
  }
  return (
    <div ref={anchor} className="no-drag relative">
      {trigger(toggle)}
      {rect &&
        createPortal(
          <div ref={panel} data-menu-panel style={style} className="z-[60] flex flex-col rounded-xl border border-border-strong bg-[#232323] p-1 shadow-2xl">
            {search && (
              <input
                autoFocus
                aria-label={search.placeholder}
                value={search.query}
                onChange={(e) => search.onQuery(e.target.value)}
                placeholder={search.placeholder}
                className="mb-1 w-full shrink-0 rounded-md bg-panel-2 px-2.5 py-1.5 ui-text-13 outline-none placeholder:text-faint"
              />
            )}
            {/* A long list (a design's pages) scrolls, in the room the search, footer and note leave it. */}
            <div className={cx("min-h-0 overflow-y-auto", search && "max-h-[320px]")}>
              <MenuItems items={items} active={now} onActive={activate} onClose={() => setRect(null)} />
            </div>
            {footer.length > 0 && (
              <div className="mt-1 shrink-0 border-t border-border pt-1">
                <MenuItems items={footer} offset={items.length} active={now} onActive={activate} onClose={() => setRect(null)} />
              </div>
            )}
            {note && <p className="mt-1 shrink-0 border-t border-border px-2.5 py-1.5 ui-text-11.5 text-muted">{note}</p>}
          </div>,
          document.body,
        )}
    </div>
  );
}

/** A right-click menu at the pointer (`at`), named `label` for assistive
 *  tech; Esc, a click elsewhere or a resize closes it. `height`: how much
 *  room it keeps below the pointer before the window's bottom. */
export function ContextMenu({ at, label, items, onClose, height = 260 }: { at: { x: number; y: number }; label: string; items: MenuItem[]; onClose: () => void; height?: number }) {
  useEffect(() => {
    const onKey = (e: KeyboardEvent) => e.key === "Escape" && onClose();
    window.addEventListener("mousedown", onClose);
    window.addEventListener("keydown", onKey);
    window.addEventListener("resize", onClose);
    return () => {
      window.removeEventListener("mousedown", onClose);
      window.removeEventListener("keydown", onKey);
      window.removeEventListener("resize", onClose);
    };
  }, [onClose]);
  return createPortal(
    <div
      role="menu"
      aria-label={label}
      data-menu-panel
      className="fixed z-50 w-56 rounded-xl border border-border-strong bg-[#232323] p-1 shadow-2xl"
      style={{ left: Math.min(at.x, window.innerWidth - 234), top: Math.min(at.y, window.innerHeight - height) }}
      onMouseDown={(e) => e.stopPropagation()}
    >
      <MenuItems items={items} onClose={onClose} />
    </div>,
    document.body,
  );
}
