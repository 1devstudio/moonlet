import { afterEach, describe, expect, it } from "vitest";
import { closeKeyboard, keepPageInPlace } from "./keyboard";

/** A page iOS has moved up 300 px to show a text field above the keyboard. */
const shiftedPage = () => ({
  visualViewport: new EventTarget(),
  scrollY: 300,
  scrollTo(_x: number, y: number) {
    this.scrollY = y;
  },
});

afterEach(() => {
  document.body.innerHTML = "";
});

describe("closeKeyboard", () => {
  it("leaves the text field and puts the page back where it was", () => {
    document.body.innerHTML = `<input placeholder="Other…" />`;
    const other = document.querySelector("input")!;
    other.focus();
    const page = shiftedPage();

    closeKeyboard(document, page);

    expect(document.activeElement).toBe(document.body);
    expect(page.scrollY).toBe(0);
  });
});

describe("keepPageInPlace", () => {
  const tick = () => new Promise((r) => setTimeout(r, 0));

  it("puts the page back once the user leaves a text field", async () => {
    document.body.innerHTML = `<input placeholder="Other…" />`;
    const page = shiftedPage();
    const stop = keepPageInPlace(document, page);
    const other = document.querySelector("input")!;
    other.focus();

    other.blur();
    await tick();

    expect(page.scrollY).toBe(0);
    stop();
  });

  it("leaves the page alone while focus moves to another text field", async () => {
    document.body.innerHTML = `<input placeholder="Other…" /><textarea placeholder="Message Claude…"></textarea>`;
    const page = shiftedPage();
    const stop = keepPageInPlace(document, page);
    document.querySelector("input")!.focus();

    document.querySelector("textarea")!.focus();
    await tick();

    expect(page.scrollY).toBe(300);
    stop();
  });

  it("puts a stuck page back when the user returns to the app", async () => {
    const page = shiftedPage();
    const stop = keepPageInPlace(document, page);

    document.dispatchEvent(new Event("visibilitychange"));
    await tick();

    expect(page.scrollY).toBe(0);
    stop();
  });

  it("puts the page back once the keyboard has gone, even when the field was removed while focused", async () => {
    const page = shiftedPage();
    const stop = keepPageInPlace(document, page);

    page.visualViewport.dispatchEvent(new Event("resize"));
    await tick();

    expect(page.scrollY).toBe(0);
    stop();
  });
});
