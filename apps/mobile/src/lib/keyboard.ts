// The iPhone keyboard and the page under it. To keep a text field in view,
// iOS moves the whole page up. The app's page never scrolls (index.css), so
// when the keyboard goes without the usual steps, for example when Face ID
// takes over the screen or the focused field is removed, the page stays moved
// and the screen shows only the background.

type Page = { scrollY: number; scrollTo(x: number, y: number): void; visualViewport?: EventTarget | null };

const putBack = (page: Page) => {
  if (page.scrollY !== 0) page.scrollTo(0, 0);
};

const typing = (el: Element | null) => el instanceof HTMLInputElement || el instanceof HTMLTextAreaElement || (el instanceof HTMLElement && el.isContentEditable);

/** Leaves the focused text field, closing the keyboard, and puts the page back. */
export function closeKeyboard(doc: Document = document, page: Page = window) {
  const active = doc.activeElement;
  if (active instanceof HTMLElement) active.blur();
  putBack(page);
}

/** Puts the page back whenever focus leaves the text fields, but not while
 *  it moves from one field to the next; when the keyboard has gone (the
 *  visible part of the page changes size, also after a focused field was
 *  removed, which fires no focusout); and when the user returns to the
 *  app. Returns a stop function. */
export function keepPageInPlace(doc: Document = document, page: Page = window): () => void {
  let timer: ReturnType<typeof setTimeout> | undefined;
  const settle = () => {
    clearTimeout(timer);
    timer = setTimeout(() => {
      if (!typing(doc.activeElement)) putBack(page);
    }, 0);
  };
  const onReturn = () => {
    if (doc.visibilityState === "visible") settle();
  };
  doc.addEventListener("focusout", settle);
  doc.addEventListener("visibilitychange", onReturn);
  page.visualViewport?.addEventListener("resize", settle);
  return () => {
    clearTimeout(timer);
    doc.removeEventListener("focusout", settle);
    doc.removeEventListener("visibilitychange", onReturn);
    page.visualViewport?.removeEventListener("resize", settle);
  };
}
