// The canvas (X121): the page is a picture in View, taking no pointer, and
// takes clicks to pick in Comment; a pinch zooms, a double-click fits or
// shows 100%, and the frame's bottom edge changes its height.
//
// WebKit sends a pinch as a wheel event with ctrlKey, so the spec sends
// those on the canvas around the page. WebDriver cannot send events into the
// page, a sandboxed frame on another host (X65), so the page's gesture
// script is tested in jsdom (lib/designGestures.test.ts).

import { readFileSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { $, browser, expect } from "@wdio/globals";
import { within } from "../design";
import { rpc, world } from "../fixtures";

const w = world();
const workspaceId = () => rpc<{ id: string }[]>(w, "workspace.list", {})[0].id;
const mode = (label: string) => $(`//div[@role="group"][@aria-label="Mode"]/button[starts-with(@aria-label, "${label}")]`);
const SYSTEM = "gesture-kit";
const dir = () => join(w.home, "design", workspaceId(), "designs", "settings-page");
const pageFile = (name: string) => join(dir(), "pages", `${name}.html`);
const handle = () => $('//div[@role="separator"][@aria-label="Frame height"]');
const page = (title: string) => `<!doctype html>\n<html><head><meta charset="utf-8"><title>${title}</title></head>\n<body data-mid="m1"><h1 data-mid="m2">${title}</h1></body></html>\n`;
const fit = () => $('//button[@title="Fit (⌘0)"]');
const CANVAS = "[data-near-root]";

/** Wheel events on the canvas around the page, as WebKit sends a trackpad's. */
const wheel = (events: { deltaY?: number; ctrlKey?: boolean }[]) =>
  browser.execute(
    (selector, list) => {
      const canvas = document.querySelector(selector)!;
      const r = canvas.getBoundingClientRect();
      for (const init of list) canvas.dispatchEvent(new WheelEvent("wheel", { bubbles: true, cancelable: true, clientX: r.left + 10, clientY: r.top + 10, ...init }));
    },
    CANVAS,
    events,
  );
const percent = async () => Number((await fit().getText()).replace("%", ""));

describe("Gestures on a design's canvas", () => {
  before(async () => {
    const ws = workspaceId();
    rpc(w, "design.system.create", { workspace: ws, name: "Gesture kit", sources: [], agent: false });
    rpc(w, "design.create", { workspace: ws, name: "Settings page", system: SYSTEM, brief: "A settings page" });
    writeFileSync(pageFile("index"), page("Settings"));
    await mode("Design").click();
    await $('//nav[@aria-label="Designs"]//button[.//span[normalize-space()="Settings page"]]').click();
    await expect($('//iframe[@title="index.html"]')).toBeExisting();
    await expect(fit()).toHaveAttribute("aria-pressed", "true");
  });

  after(async () => {
    for (const d of rpc<{ slug: string }[]>(w, "design.list", { workspace: workspaceId() })) rpc(w, "design.remove", { workspace: workspaceId(), slug: d.slug });
    rpc(w, "design.system.remove", { workspace: workspaceId(), slug: SYSTEM });
    await within(5_000, (async () => {
      if (await mode("Sessions").isExisting()) await mode("Sessions").click();
    })());
  });

  it("shows the page as a picture in View, taking no pointer, and lets it take clicks to pick in Comment", async () => {
    const pointer = () => browser.execute(() => getComputedStyle(document.querySelector('iframe[title="index.html"]')!).pointerEvents);
    await expect(await pointer()).toBe("none");
    await $('//div[@role="group"][@aria-label="Canvas mode"]/button[@aria-label="Comment"]').click();
    await expect(await pointer()).toBe("auto");
    await $('//div[@role="group"][@aria-label="Canvas mode"]/button[@aria-label="View"]').click();
    await expect(await pointer()).toBe("none");
  });

  it("zooms in on a pinch, smoothly and out of Fit", async () => {
    // Comment opened the right rail, which narrows the canvas: the zoom counts once it fits beside it.
    await expect($('//aside[@aria-label="Right rail"]')).toBeDisplayed();
    let fitted = NaN;
    await browser.waitUntil(
      async () => {
        const before = fitted;
        fitted = await percent();
        return fitted === before;
      },
      { interval: 500, timeoutMsg: "the fitted zoom kept changing" },
    );
    // e^(50/100) ≈ 1.65 times the fitted zoom.
    await wheel([{ deltaY: -50, ctrlKey: true }]);
    await expect(fit()).toHaveAttribute("aria-pressed", "false");
    await browser.waitUntil(async () => Math.abs((await percent()) - Math.min(200, Math.round(fitted * Math.exp(0.5)))) <= 1, { timeoutMsg: `not zoomed from ${fitted}%: ${await percent()}%` });
  });

  it("fits again on a double-click on the canvas, and shows 100% on the next", async () => {
    const dbl = () => browser.execute((selector) => document.querySelector(selector)!.dispatchEvent(new MouseEvent("dblclick", { bubbles: true })), CANVAS);
    await dbl();
    await expect(fit()).toHaveAttribute("aria-pressed", "true");
    await dbl();
    await expect(fit()).toHaveText("100%");
    await fit().click();
  });

  it("changes the frame's height when its bottom edge is dragged, kept as a custom viewport", async () => {
    await expect(handle()).toHaveAttribute("aria-valuenow", "900");
    // The embedded driver's pointer actions send no pointer events: they are sent here.
    await browser.execute(() => {
      const el = document.querySelector('[role="separator"][aria-label="Frame height"]')!;
      const r = el.getBoundingClientRect();
      const at = (y: number) => ({ bubbles: true, cancelable: true, button: 0, pointerId: 1, pointerType: "mouse", isPrimary: true, clientX: r.left + r.width / 2, clientY: r.top + r.height / 2 + y });
      el.dispatchEvent(new PointerEvent("pointerdown", at(0)));
      el.dispatchEvent(new PointerEvent("pointermove", at(30)));
      el.dispatchEvent(new PointerEvent("pointermove", at(60)));
      el.dispatchEvent(new PointerEvent("pointerup", at(60)));
    });
    await browser.waitUntil(async () => Number(await handle().getAttribute("aria-valuenow")) > 900, { timeoutMsg: "the frame did not get taller" });
    const height = Number(await handle().getAttribute("aria-valuenow"));
    await expect($('//button[@aria-label="Viewport"]')).toHaveAttribute("title", `Custom · 1440×${height}`);
    await browser.waitUntil(() => readFileSync(join(dir(), "design.toml"), "utf8").includes(`viewport = "1440x${height}"`), { timeoutMsg: "the height was not saved" });
  });

  it("fits the frame to the page's height on a double-click on its edge, and never takes a height the page sends unasked", async () => {
    const before = (await handle().getAttribute("aria-valuenow")) ?? "";
    // A page that tells the canvas a height of its own as it loads.
    writeFileSync(pageFile("index"), page("Settings").replace("</body>", `<script>addEventListener("load", () => parent.postMessage("moonlet:height=3000", "*"));</script></body>`));
    await browser.pause(2_000);
    await expect(handle()).toHaveAttribute("aria-valuenow", before);
    // A short page: fitted, the frame shrinks to the least height there is.
    await browser.execute(() => document.querySelector('[role="separator"][aria-label="Frame height"]')!.dispatchEvent(new MouseEvent("dblclick", { bubbles: true })));
    await expect(handle()).toHaveAttribute("aria-valuenow", "100");
    await browser.waitUntil(() => readFileSync(join(dir(), "design.toml"), "utf8").includes('viewport = "1440x100"'), { timeoutMsg: "the fitted height was not saved" });
  });
});
