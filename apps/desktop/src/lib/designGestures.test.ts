import { describe, expect, it } from "vitest";
import { JSDOM } from "jsdom";
import gesture from "../../src-tauri/src/design_gesture.js?raw";
import { NO_PINCH, anchorScroll, frameHeight, wheelDeltaY, gestureFrom, pageTakesPointer, pinchZoom, playPinch, smartZoom, spacePans, type PinchState } from "./designGestures";

describe("a pinch on the canvas (X121)", () => {
  it("zooms smoothly, e^(−deltaY/100) per event, from 25% to the canvas's maximum", () => {
    // deltaY −10 (fingers apart): e^0.1 ≈ 1.10517.
    expect(pinchZoom(1, -10, 2)).toBeCloseTo(1.10517, 5);
    expect(pinchZoom(1, 10, 2)).toBeCloseTo(0.904837, 5);
    expect(pinchZoom(1.95, -10, 2)).toBe(2);
    expect(pinchZoom(0.26, 30, 2)).toBe(0.25);
    expect(pinchZoom(3.9, -10, 4)).toBe(4);
  });

  it("reads a wheel event's deltaY in px, a mouse wheel's lines 16 px each", () => {
    expect(wheelDeltaY({ deltaY: -2.5, deltaMode: 0 })).toBe(-2.5);
    expect(wheelDeltaY({ deltaY: 3, deltaMode: 1 })).toBe(48);
  });

  it("takes at most 50 of a single event's deltaY, so a mouse wheel's notch is no leap", () => {
    // ⌘ + a wheel notch of 400: as 50, e^−0.5 ≈ 0.606531.
    expect(pinchZoom(1, 400, 2)).toBeCloseTo(0.606531, 5);
    expect(pinchZoom(0.5, -400, 2)).toBeCloseTo(0.824361, 5);
  });
});

describe("the spot under the pointer as the canvas zooms (X121)", () => {
  it("stays under the pointer: the canvas scrolls to keep it there", () => {
    // Desktop in a 1000×800 canvas at 50%, the pointer on the page's middle.
    expect(anchorScroll({ canvas: [1000, 800], scroll: [0, 0], pointer: [500, 400], viewport: [1440, 900], from: 0.5, to: 1 })).toEqual([220, 50]);
    // Zoomed past the canvas already: from 100% to 200%.
    expect(anchorScroll({ canvas: [800, 600], scroll: [100, 0], pointer: [300, 200], viewport: [1000, 500], from: 1, to: 2 })).toEqual([500, 100]);
  });

  it("scrolls no further than the canvas can, and a frame smaller than the canvas stays centred", () => {
    // The page's top left corner, zoomed in: as far left and up as it goes.
    expect(anchorScroll({ canvas: [1000, 800], scroll: [0, 0], pointer: [140, 175], viewport: [1440, 900], from: 0.5, to: 1 })).toEqual([0, 0]);
    expect(anchorScroll({ canvas: [1000, 800], scroll: [0, 0], pointer: [900, 700], viewport: [1440, 900], from: 0.5, to: 0.6 })).toEqual([0, 0]);
    // Zoomed back out from 200% with the canvas scrolled to its end.
    expect(anchorScroll({ canvas: [800, 600], scroll: [1200, 400], pointer: [400, 300], viewport: [1000, 500], from: 2, to: 0.5 })).toEqual([0, 0]);
  });
});

describe("what a page's gesture script tells the app (X121)", () => {
  const frame = { name: "the frame's window" };
  it("is a wheel event, its deltas and the pointer in the frame's px, a zoom with ⌘ or ctrl; the page's height; or its ask for where scrolling goes", () => {
    expect(gestureFrom({ source: frame, data: "moonlet:wheel=0,-2.5,390,120.5,1" }, frame)).toEqual({ kind: "wheel", deltaX: 0, deltaY: -2.5, x: 390, y: 120.5, zoom: true });
    expect(gestureFrom({ source: frame, data: "moonlet:wheel=12,40,10,20,0" }, frame)).toEqual({ kind: "wheel", deltaX: 12, deltaY: 40, x: 10, y: 20, zoom: false });
    expect(gestureFrom({ source: frame, data: "moonlet:height=2400" }, frame)).toEqual({ kind: "height", height: 2400 });
    expect(gestureFrom({ source: frame, data: "moonlet:gesture?" }, frame)).toEqual({ kind: "ask" });
  });

  it("is taken only from the frame's own window, and only as written", () => {
    expect(gestureFrom({ source: { name: "another frame" }, data: "moonlet:gesture?" }, frame)).toBeNull();
    expect(gestureFrom({ source: frame, data: "moonlet:gesture?" }, null)).toBeNull();
    for (const bad of ["moonlet:wheel=1,2,3,4", "moonlet:wheel=1,2,3,4,2", "moonlet:wheel=NaN,0,0,0,0", "moonlet:wheel=1e999,0,0,0,1", "moonlet:wheel=0x10,0,0,0,1", "moonlet:height=0", "moonlet:height=-5", "moonlet:height=1e999", "moonlet:pinch=1,2,3", "moonlet:zoom?", { kind: "ask" }])
      expect(gestureFrom({ source: frame, data: bad }, frame)).toBeNull();
  });
});

describe("the page on the canvas (X121)", () => {
  it("is a picture in View, taking no pointer at all, and takes clicks to pick its elements in Comment and Edit", () => {
    expect(pageTakesPointer("view")).toBe(false);
    expect(pageTakesPointer("comment")).toBe(true);
    expect(pageTakesPointer("edit")).toBe(true);
  });
});

describe("the frame's height dragged on the canvas (X121)", () => {
  it("follows the pointer in the page's px, whole, from 100 to 20000", () => {
    // At 50%, 100 px dragged down is 200 px of the page.
    expect(frameHeight(900, 100, 0.5)).toBe(1100);
    expect(frameHeight(900, -33, 1.5)).toBe(878);
    expect(frameHeight(150, -400, 1)).toBe(100);
    expect(frameHeight(19900, 400, 1)).toBe(20000);
  });
});

describe("a pinch in Play (X121)", () => {
  /** The sizes a run of pinch events [deltaY, ms] shows, from none. */
  const run = (events: [number, number][]) => {
    let state: PinchState = NO_PINCH;
    const shown: string[] = [];
    for (const [deltaY, t] of events) {
      const next = playPinch(state, deltaY, t);
      state = next.state;
      if (next.fit) shown.push(next.fit);
    }
    return shown;
  };

  it("shows Fill pinched out past 40, and Fit pinched in past 40, once per pinch", () => {
    expect(run([[-15, 0], [-15, 16], [-15, 32], [-15, 48]])).toEqual(["fill"]);
    expect(run([[20, 0], [25, 16], [30, 32]])).toEqual(["fit"]);
    expect(run([[-20, 0], [-10, 16]])).toEqual([]);
    expect(run([[-50, 0], [60, 16], [60, 32], [60, 400]])).toEqual(["fill", "fit"]);
  });
});

describe("a double-click on the canvas (X121)", () => {
  it("shows 100% when fitted, and fits again when zoomed", () => {
    expect(smartZoom(null)).toBe(1);
    expect(smartZoom(1.6)).toBeNull();
    expect(smartZoom(1)).toBeNull();
  });
});

describe("Space on the canvas (X121)", () => {
  it("pans while held, as the app names the key, never while typing or with a modifier", () => {
    expect(spacePans(" ", false)).toBe(true);
    expect(spacePans(" ", true)).toBe(false);
    expect(spacePans("shift+ ", false)).toBe(false);
    expect(spacePans("cmd+ ", false)).toBe(false);
    expect(spacePans("v", false)).toBe(false);
  });
});

/** A page as the scheme serves it, the gesture script in its <head>, in a
 *  frame whose parent is the app's window: what it posts the app. */
function framed(body: string) {
  const posted: unknown[] = [];
  const app = new JSDOM("").window;
  app.postMessage = ((m: unknown) => void posted.push(m)) as typeof app.postMessage;
  const dom = new JSDOM(`<!doctype html><html><head><script>${gesture}</script></head><body>${body}</body></html>`, {
    runScripts: "dangerously",
    beforeParse: (w) => Object.defineProperty(w, "parent", { value: app }),
  });
  const win = dom.window;
  const doc = win.document;
  /** A wheel event over `el`, as WebKit sends a trackpad's; whether the page
   *  may still act on it (not prevented). */
  const wheel = (el: Element, init: WheelEventInit) => el.dispatchEvent(new win.WheelEvent("wheel", { bubbles: true, cancelable: true, ...init }));
  /** A message from the app, or (`from`) another window. */
  const tell = (data: unknown, from: unknown = app) => win.dispatchEvent(new win.MessageEvent("message", { data, source: from as Window }));
  return { doc, wheel, tell, posted, other: new JSDOM("").window };
}

describe("the gesture script in a page (X121)", () => {
  it("asks the app where scrolling goes when it starts", () => {
    expect(framed("").posted).toEqual(["moonlet:gesture?"]);
  });

  it("on the canvas, takes every wheel event from the page and passes it on, a pinch or ⌘ + scroll as a zoom, with the pointer in the frame's px", () => {
    const { doc, wheel, posted } = framed(`<p id="p">Hi</p>`);
    const p = doc.getElementById("p")!;
    posted.length = 0;
    expect(wheel(p, { deltaY: -2.5, ctrlKey: true, clientX: 390, clientY: 120.5 })).toBe(false);
    expect(wheel(p, { deltaY: 4, metaKey: true, clientX: 10, clientY: 20 })).toBe(false);
    expect(wheel(p, { deltaX: 12, deltaY: 40, clientX: 1, clientY: 2 })).toBe(false);
    // A mouse wheel's lines are 16 px each.
    expect(wheel(p, { deltaY: 3, deltaMode: 1, clientX: 0, clientY: 0 })).toBe(false);
    expect(posted).toEqual(["moonlet:wheel=0,-2.5,390,120.5,1", "moonlet:wheel=0,4,10,20,1", "moonlet:wheel=12,40,1,2,0", "moonlet:wheel=0,48,0,0,0"]);
  });

  it("in Play, leaves plain scrolling to the page, and still passes on a pinch, once the app says so, and only the app", () => {
    const { doc, wheel, tell, posted, other } = framed(`<p id="p">Hi</p>`);
    const p = doc.getElementById("p")!;
    tell("moonlet:gesture=page", other);
    posted.length = 0;
    expect(wheel(p, { deltaY: 40 })).toBe(false);
    tell("moonlet:gesture=page");
    expect(wheel(p, { deltaY: 40 })).toBe(true);
    expect(wheel(p, { deltaY: -3, ctrlKey: true, clientX: 5, clientY: 6 })).toBe(false);
    tell("moonlet:gesture=canvas");
    expect(wheel(p, { deltaY: 40 })).toBe(false);
    expect(posted).toEqual(["moonlet:wheel=0,40,0,0,0", "moonlet:wheel=0,-3,5,6,1", "moonlet:wheel=0,40,0,0,0"]);
  });

  it("tells the app the page's whole height when asked: its body's, with its margins, so a frame can shrink to a short page too", () => {
    const { doc, tell, posted } = framed(`<p>Hi</p>`);
    doc.body.style.margin = "24px 0 16px";
    Object.defineProperty(doc.documentElement, "scrollHeight", { configurable: true, value: 900 });
    Object.defineProperty(doc.body, "scrollHeight", { configurable: true, value: 600 });
    posted.length = 0;
    tell("moonlet:height?");
    expect(posted).toEqual(["moonlet:height=640"]);
  });
});
