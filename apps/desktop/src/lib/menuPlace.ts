// Where a menu and its submenus open, kept inside the window (X112).

/** Where a menu `height` tall opens for a pointer at `y` in a window
 * `viewport` tall: at the pointer, moved up to fit with an 8px margin, never
 * above the top margin. */
export const menuTop = (y: number, height: number, viewport: number): number => Math.max(8, Math.min(y, viewport - height - 8));

/** Where a submenu `width` wide opens beside its item (`itemLeft` to
 * `itemRight`) in a window `viewport` wide: 4px right of it, or left of it
 * when the window has no room on the right, never past the left margin. */
export function submenuLeft(itemLeft: number, itemRight: number, width: number, viewport: number): number {
  const right = itemRight + 4;
  if (right + width + 8 <= viewport) return right;
  return Math.max(8, itemLeft - 4 - width);
}

/** Where a click-to-open menu `height` tall opens for its trigger in a window
 * `viewport` tall: 4px off it on the `side` asked for, or on the other when it
 * does not fit there and the other has more room. `maxHeight` is the room on
 * that side less an 8px margin, so the menu never passes the window's edge. */
export function menuSide(
  trigger: { top: number; bottom: number },
  height: number,
  viewport: number,
  side: "top" | "bottom",
): { top: number; maxHeight: number } | { bottom: number; maxHeight: number } {
  const above = trigger.top - 4 - 8;
  const below = viewport - trigger.bottom - 4 - 8;
  const [asked, other] = side === "top" ? [above, below] : [below, above];
  const flip = height > asked && other > asked;
  if ((side === "top") !== flip) return { bottom: viewport - trigger.top + 4, maxHeight: above };
  return { top: trigger.bottom + 4, maxHeight: below };
}
