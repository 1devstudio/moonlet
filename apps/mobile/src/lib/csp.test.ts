import { describe, expect, it } from "vitest";
import indexHtml from "../../index.html?raw";
import moon from "../assets/moon.svg?raw";
import { splashHtml } from "./splash";

// Tauri gives every <style> in the built page a nonce and adds it to
// style-src, and the web view then ignores 'unsafe-inline': the splash's
// style="…" attributes and xterm's run-time <style> elements are dropped.
describe("the page under the app's CSP", () => {
  it("ships no <style> element, in index.html or the splash put into it", () => {
    for (const html of [indexHtml, splashHtml(moon.trim())]) {
      expect(new DOMParser().parseFromString(html, "text/html").querySelectorAll("style")).toHaveLength(0);
    }
  });
});
