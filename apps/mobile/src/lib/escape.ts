// Esc closes the sheet on top (X126): every open sheet registers here, the
// last opened on top, and a key closes only that one.

const open: object[] = [];

/** Lets Esc call `close` while this sheet is the top one. Returns the call
 * that lets it go, for when the sheet closes. */
export function onEscape(close: () => void): () => void {
  const me = {};
  open.push(me);
  const onKey = (e: KeyboardEvent) => {
    if (e.key !== "Escape" || e.defaultPrevented || open[open.length - 1] !== me) return;
    e.preventDefault();
    close();
  };
  window.addEventListener("keydown", onKey);
  return () => {
    window.removeEventListener("keydown", onKey);
    const at = open.indexOf(me);
    if (at >= 0) open.splice(at, 1);
  };
}
