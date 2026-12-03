// The iPhone keyboard and the page under it. To keep a text field in view,
// iOS moves the whole page up. The app's page never scrolls (index.css), so
// when the keyboard goes without the usual steps, for example when Face ID
// takes over the screen or the focused field is removed, the page stays moved
// and the screen shows only the background.

type Page = { scrollY: number; scrollTo(x: number, y: number): void };

/** Leaves the focused text field, closing the keyboard, and puts the page back. */
export function closeKeyboard(doc: Document = document, page: Page = window) {
  const active = doc.activeElement;
  if (active instanceof HTMLElement) active.blur();
  if (page.scrollY !== 0) page.scrollTo(0, 0);
}

const typing = (el: Element | null) => el instanceof HTMLInputElement || el instanceof HTMLTextAreaElement || (el instanceof HTMLElement && el.isContentEditable);

/** Puts the page back whenever focus leaves the text fields, but not while
 *  it moves from one field to the next, and when the user returns to the
 *  app. Returns a stop function. */
export function keepPageInPlace(doc: Document = document, page: Page = window): () => void {
  const settle = () =>
    setTimeout(() => {
      if (!typing(doc.activeElement) && page.scrollY !== 0) page.scrollTo(0, 0);
    }, 0);
  const back = () => {
    if (doc.visibilityState === "visible") settle();
  };
  doc.addEventListener("focusout", settle);
  doc.addEventListener("visibilitychange", back);
  return () => {
    doc.removeEventListener("focusout", settle);
    doc.removeEventListener("visibilitychange", back);
  };
}
