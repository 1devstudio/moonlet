// A row of tabs that scrolls sideways once the text grows (1DE-69).

/** The row's border and padding, which a tab at its edge keeps clear. */
const EDGE = 4;

/** Scrolls `row`, and nothing around it, until `tab` shows: its start, when it
 *  is wider than the row. Jumps there when the user asked for less motion. */
export function showTab(row: HTMLElement, tab: Element): void {
  if (row.scrollWidth <= row.clientWidth) return;
  const r = row.getBoundingClientRect();
  const t = tab.getBoundingClientRect();
  const before = t.left - (r.left + EDGE);
  const past = t.right - (r.right - EDGE);
  const left = before < 0 ? before : past > 0 ? Math.min(past, before) : 0;
  if (!left) return;
  row.scrollBy({ left, behavior: window.matchMedia("(prefers-reduced-motion: reduce)").matches ? "auto" : "smooth" });
}

/** Shows the row's selected tab now, and again when the row or one of its tabs
 *  changes size: a new Text Size, a rotated phone. Returns a stop. */
export function keepTabShown(row: HTMLElement): () => void {
  const show = () => {
    const tab = row.querySelector('[aria-current="page"]');
    if (tab) showTab(row, tab);
  };
  show();
  if (typeof ResizeObserver === "undefined") return () => {};
  const sizes = new ResizeObserver(show);
  for (const el of [row, ...row.children]) sizes.observe(el);
  return () => sizes.disconnect();
}
