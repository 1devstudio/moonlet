// The e2e app starts in the background: it never comes to the front or takes
// focus, so a run leaves the app the user works in where it was.

import { browser, expect } from "@wdio/globals";
import { APP, frontApp } from "../fixtures";

describe("e2e launch", () => {
  it("starts without focus and never comes to the front", async () => {
    expect(await browser.execute(() => document.hasFocus())).toBe(false);
    const front = frontApp();
    expect(front).toMatch(/^\//);
    expect(front).not.toBe(APP);
  });

  // The terminal and the editor draw on animation frames.
  it("draws behind the windows that cover it", async () => {
    const drawn = await browser.executeAsync((done: (v: string) => void) => {
      const late = setTimeout(() => done(`no frame in 5 s, ${document.visibilityState}`), 5_000);
      requestAnimationFrame(() => {
        clearTimeout(late);
        done(document.visibilityState);
      });
    });
    expect(drawn).toBe("visible");
  });
});
