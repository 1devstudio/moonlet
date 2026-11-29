// Trackpad gestures on the design canvas, the card page and Play (X121).
// Pure: the canvas is components/design/DesignScreen.tsx, the frame's
// messages come from src-tauri/src/design_gesture.js.

import type { CanvasMode } from "./designCanvas";

/** The least zoom a gesture goes to. */
const MIN_ZOOM = 0.25;
/** The most of one wheel event's deltaY a pinch takes. */
const PINCH_CAP = 50;

/** A mouse wheel's line, in px, as the page's gesture script counts it. */
const LINE = 16;

/** A wheel event's deltaY in px: a mouse wheel's lines are 16 px each. */
export function wheelDeltaY(e: { deltaY: number; deltaMode: number }): number {
  return e.deltaMode === 1 ? e.deltaY * LINE : e.deltaY;
}

/** The zoom after one pinch (or ⌘ + scroll) event of `deltaY` at `zoom`:
 *  e^(−deltaY/100), its deltaY capped at 50, within 25% and `max`. */
export function pinchZoom(zoom: number, deltaY: number, max: number): number {
  const dy = Math.max(-PINCH_CAP, Math.min(PINCH_CAP, deltaY));
  return Math.max(MIN_ZOOM, Math.min(max, zoom * Math.exp(-dy / 100)));
}

export type Size = [number, number];

/** Where the canvas scrolls to as it zooms `from` → `to`, so the page's spot
 *  under `pointer` (in the canvas's px) stays under it. The frame is centred
 *  while smaller than the canvas (its `m-auto`), else from the canvas's
 *  start; the scroll stays within what the canvas can scroll. */
export function anchorScroll(a: { canvas: Size; scroll: Size; pointer: Size; viewport: Size; from: number; to: number }): Size {
  const axis = (i: 0 | 1) => {
    const [c, v, p] = [a.canvas[i], a.viewport[i], a.pointer[i]];
    const start = (scale: number) => Math.max(0, (c - v * scale) / 2);
    const spot = (a.scroll[i] + p - start(a.from)) / a.from;
    const to = spot * a.to + start(a.to) - p;
    return Math.max(0, Math.min(Math.max(0, v * a.to - c), to));
  };
  return [axis(0), axis(1)];
}

/** What a page's gesture script tells the app: a wheel event over the page
 *  (its deltas, the pointer in the frame's px, and whether it zooms: a pinch
 *  or ⌘ + scroll), the page's whole height, or its ask where scrolling goes. */
export type Gesture =
  | { kind: "wheel"; deltaX: number; deltaY: number; x: number; y: number; zoom: boolean }
  | { kind: "height"; height: number }
  | { kind: "ask" };

const NUMBER = /^-?\d+(\.\d+)?(e-?\d+)?$/;
const numbers = (text: string, count: number): number[] | null => {
  const parts = text.split(",");
  if (parts.length !== count || !parts.every((p) => NUMBER.test(p))) return null;
  const ns = parts.map(Number);
  return ns.every(Number.isFinite) ? ns : null;
};

/** What a message to the app's window tells, only from `frame`, the window
 *  of the frame the app framed, and only as the gesture script writes it;
 *  else null. */
export function gestureFrom(e: { source: unknown; data: unknown }, frame: unknown): Gesture | null {
  if (!frame || e.source !== frame || typeof e.data !== "string") return null;
  if (e.data === "moonlet:gesture?") return { kind: "ask" };
  if (e.data.startsWith("moonlet:wheel=")) {
    const ns = numbers(e.data.slice("moonlet:wheel=".length), 5);
    if (!ns || (ns[4] !== 0 && ns[4] !== 1)) return null;
    return { kind: "wheel", deltaX: ns[0], deltaY: ns[1], x: ns[2], y: ns[3], zoom: ns[4] === 1 };
  }
  if (e.data.startsWith("moonlet:height=")) {
    const ns = numbers(e.data.slice("moonlet:height=".length), 1);
    return ns && ns[0] > 0 ? { kind: "height", height: ns[0] } : null;
  }
  return null;
}

/** Where a frame's page scrolls: on the canvas, every wheel event over it
 *  moves or zooms the canvas; in Play, the page scrolls itself. */
export type Scrolls = "canvas" | "page";
export function gestureMessage(scrolls: Scrolls): string {
  return `moonlet:gesture=${scrolls}`;
}

/** Asks a page's gesture script for the page's whole height. */
export const HEIGHT_ASK = "moonlet:height?";

/** The least and the most height a frame is dragged or fitted to. */
const HEIGHT_MIN = 100;
const HEIGHT_MAX = 20000;

/** A frame's height, in the page's px, as tall as `height` within 100 and
 *  20000, whole. */
export function clampHeight(height: number): number {
  return Math.max(HEIGHT_MIN, Math.min(HEIGHT_MAX, Math.round(height)));
}

/** The frame's height dragged `dy` px on the canvas at `scale`, from `start`. */
export function frameHeight(start: number, dy: number, scale: number): number {
  return clampHeight(start + dy / scale);
}

/** How long the wheel is quiet before the next pinch counts, in ms. */
const GESTURE_QUIET_MS = 300;

/** A pinch in Play in progress: its deltas so far, whether it switched the
 *  size, and its last event's time. */
export type PinchState = { sum: number; fired: boolean; last: number };
export const NO_PINCH: PinchState = { sum: 0, fired: false, last: -Infinity };

/** How far a pinch in Play goes before it switches Fill and Fit. */
const PLAY_PINCH = 40;

/** One pinch event in Play at `t` ms: Fill once pinched out (deltaY adding up
 *  below −40), Fit once pinched in, once per pinch. */
export function playPinch(state: PinchState, deltaY: number, t: number): { state: PinchState; fit: "fill" | "fit" | null } {
  const s = t - state.last >= GESTURE_QUIET_MS ? NO_PINCH : state;
  if (s.fired) return { state: { ...s, last: t }, fit: null };
  const sum = s.sum + deltaY;
  const fit = sum <= -PLAY_PINCH ? "fill" : sum >= PLAY_PINCH ? "fit" : null;
  return { state: { sum, fired: fit !== null, last: t }, fit };
}

/** A double-click on the canvas around the frame: 100% when fitted (null),
 *  else fitted again. A two-finger double-tap reaches the app as nothing. */
export function smartZoom(zoom: number | null): number | null {
  return zoom === null ? 1 : null;
}

/** Whether a key (as `keyId` names it) is Space held to pan the canvas:
 *  without a modifier, and never typed in a field, an editable element or a
 *  terminal. */
export function spacePans(id: string, typing: boolean): boolean {
  return id === " " && !typing;
}

/** Whether the page on the canvas takes the pointer: never in View, where it
 *  is a picture; in Comment and Edit, its clicks pick its elements. Its
 *  wheel events move the canvas in every mode. */
export function pageTakesPointer(mode: CanvasMode): boolean {
  return mode !== "view";
}
