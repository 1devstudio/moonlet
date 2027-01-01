// @vitest-environment node
// Node, not jsdom: there Vite turns vite.config.ts's file URLs into web ones.
import { JSDOM } from "jsdom";
import { describe, expect, it } from "vitest";
import config from "../../vite.config";
import indexHtml from "../../index.html?raw";
import moon from "../assets/moon.svg?raw";
import { splashHtml } from "./splash";

const styles = (html: string) => new JSDOM(html).window.document.querySelectorAll("style");

// Tauri gives every <style> in the built page a nonce and adds it to
// style-src, and the web view then ignores 'unsafe-inline': the splash's
// style="…" attributes and xterm's run-time <style> elements are dropped.
describe("the page under the app's CSP", () => {
  it("ships no <style> element, in index.html or the splash put into it", () => {
    for (const html of [indexHtml, splashHtml(moon.trim())]) {
      expect(styles(html)).toHaveLength(0);
    }
  });

  it("gets none from the splash plugin that builds it", () => {
    const plugin = config.plugins!.find((p) => p && "name" in p && p.name === "moonlet-splash");
    const built = (plugin as unknown as { transformIndexHtml(html: string): string }).transformIndexHtml(indexHtml);
    expect(built).toContain("moonlet</div>");
    expect(styles(built)).toHaveLength(0);
  });
});
