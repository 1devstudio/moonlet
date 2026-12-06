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
});
