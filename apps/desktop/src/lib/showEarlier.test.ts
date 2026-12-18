import { act, createElement } from "react";
import { createRoot } from "react-dom/client";
import { describe, expect, it } from "vitest";
import { lastOf, limitAfter, scrollTopAfter, showEarlierLabel, useShowEarlier } from "./showEarlier";

(globalThis as { IS_REACT_ACT_ENVIRONMENT?: boolean }).IS_REACT_ACT_ENVIRONMENT = true;

/** `useShowEarlier` over 500 numbered rows, 200 at a time, in a scroller that
 *  shows 400 px, sits at `scrollTop` and is 5 px tall for each row rendered
 *  (1,000 at first), with no scroll event fired. */
function reader(scrollTop: number) {
  const box = { scrollHeight: 1000, clientHeight: 400, scrollTop };
  const scroller = { current: box as unknown as HTMLElement };
  const said: boolean[] = [];
  let showEarlier = () => {};
  const rows = Array.from({ length: 500 }, (_, i) => i + 1);
  const Probe = () => {
    const shown = useShowEarlier(rows, { step: 200, reset: "a", scroller, key: (n: number) => n, atEnd: () => true, onShow: (atEnd) => said.push(atEnd) });
    box.scrollHeight = 5 * shown.rendered.length;
    showEarlier = shown.showEarlier;
    return null;
  };
  act(() => createRoot(document.createElement("div")).render(createElement(Probe)));
  return { said, scroller: box, press: () => act(() => showEarlier()) };
}

describe("Show earlier (X81)", () => {
  it("says how many lines it adds in a job's view, and nothing more in a chat", () => {
    expect(showEarlierLabel(1001, "line")).toBe("Show earlier (1,001 more lines)");
    expect(showEarlierLabel(1, "line")).toBe("Show earlier (1 more line)");
    expect(showEarlierLabel(250)).toBe("Show earlier");
  });

  // Rows numbered from `from` to `to`, keyed by their number.
  const rows = (from: number, to: number) => Array.from({ length: to - from + 1 }, (_, i) => from + i);
  const key = (n: number) => n;

  it("keeps the first row rendered in place while the reader is scrolled up and rows arrive", () => {
    // Rows 1–250 render from 51. 50 more arrive while the reader is up.
    expect(lastOf(rows(1, 250), 200).rendered[0]).toBe(51);
    const limit = limitAfter(rows(1, 300), key, { limit: 200, last: 250, atEnd: false });
    expect(limit).toBe(250);
    expect(lastOf(rows(1, 300), limit).rendered[0]).toBe(51);
    // A job's output drops 100 lines from its start meanwhile: still from 51.
    const trimmed = limitAfter(rows(101, 400), key, { limit: 200, last: 350, atEnd: false });
    expect(trimmed).toBe(250);
    expect(lastOf(rows(101, 400), trimmed).rendered[0]).toBe(151);
  });

  it("keeps the reader as far from the bottom after Show earlier, and at the end after a filter or Find changed", () => {
    // 300 px from the bottom of 1,000; Show earlier makes it 4,000 tall.
    expect(scrollTopAfter({ showEarlier: 300, reset: false }, 4000)).toBe(3700);
    expect(scrollTopAfter({ showEarlier: null, reset: true }, 4000)).toBe(4000);
    // Rows that only came leave the scroll to the view.
    expect(scrollTopAfter({ showEarlier: null, reset: false }, 4000)).toBeNull();
  });

  it("follows the end while the reader is there, and as it was when the last row only grew or the rows changed", () => {
    expect(limitAfter(rows(1, 300), key, { limit: 200, last: 250, atEnd: true })).toBe(200);
    // The last message streams more text: the same row.
    expect(limitAfter(rows(1, 250), key, { limit: 200, last: 250, atEnd: false })).toBe(200);
    // A filter or Find leaves other rows: none to count from.
    expect(limitAfter(rows(1, 40), key, { limit: 200, last: 250, atEnd: false })).toBe(200);
    expect(limitAfter(rows(1, 40), key, { limit: 200, last: undefined, atEnd: false })).toBe(200);
  });

  it("tells whether the reader is at the end from the real position when Show earlier is pressed", () => {
    // Scrolled up to 100 of 600 px, and no scroll event told the view.
    const up = reader(100);
    up.press();
    expect(up.said).toEqual([false]);
    // At the end: 1,000 - 600 - 400 = 0 from the bottom.
    const end = reader(600);
    end.press();
    expect(end.said).toEqual([true]);
  });

  it("keeps the reader as far from the bottom after Show earlier", () => {
    const up = reader(100);
    // 900 px from the bottom of 1,000; Show earlier makes it 2,000 tall.
    up.press();
    expect(up.scroller.scrollTop).toBe(1100);
  });
});
