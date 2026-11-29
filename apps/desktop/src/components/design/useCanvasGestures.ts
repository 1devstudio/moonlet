// Trackpad gestures on a canvas around a framed page or card (X121): the page
// is a picture, so scrolling anywhere moves the canvas, a pinch or ⌘ + scroll
// zooms it toward the pointer, Space + drag pans, and a double-click fits or
// shows 100%. The decisions are in lib/designGestures.ts; the page's own wheel
// events come from its gesture script (src-tauri/src/design_gesture.js).

import { useEffect, useLayoutEffect, useRef, useState, type RefObject } from "react";
import { anchorScroll, gestureFrom, pinchZoom, smartZoom, spacePans, type Gesture, type Size } from "../../lib/designGestures";
import { isTyping } from "../../lib/designCanvas";
import { keyId } from "../../lib/runActions";

/** Calls `on` with each gesture a frame inside `container` passes on, and
 *  that frame, whose page sent it. */
export function useFrameGestures(container: RefObject<HTMLElement | null>, on: (g: Gesture, frame: HTMLIFrameElement) => void) {
  const latest = useRef(on);
  latest.current = on;
  useEffect(() => {
    const onMessage = (e: MessageEvent) => {
      const el = container.current;
      if (!el || typeof e.data !== "string" || !e.data.startsWith("moonlet:")) return;
      for (const frame of el.querySelectorAll("iframe")) {
        const g = gestureFrom(e, frame.contentWindow);
        if (g) return latest.current(g, frame);
      }
    };
    window.addEventListener("message", onMessage);
    return () => window.removeEventListener("message", onMessage);
  }, [container]);
}

/** A point of a frame's page, in the frame's px, in the app window's: the
 *  frame may be scaled (X110 `frameFit`). */
function inWindow(frame: HTMLIFrameElement, x: number, y: number): Size {
  const r = frame.getBoundingClientRect();
  const s = frame.offsetWidth ? r.width / frame.offsetWidth : 1;
  return [r.left + x * s, r.top + y * s];
}

/** The gestures of a canvas, the scroll container `canvas`, showing
 *  `viewport` at `scale`; `zoom` null while fitted, at `fitted`. Returns
 *  whether Space is held to pan, for the drag layer over the canvas, and
 *  `holdSpace` for Space pressed in the page. */
export function useCanvasGestures({
  canvas,
  viewport,
  scale,
  zoom,
  fitted,
  max,
  enabled = true,
  setZoom,
  onHeight,
}: {
  canvas: RefObject<HTMLElement | null>;
  viewport: Size;
  scale: number;
  zoom: number | null;
  fitted: number;
  max: number;
  enabled?: boolean;
  setZoom: (zoom: number | null) => void;
  /** The page's whole height, as its gesture script answers `moonlet:height?`. */
  onHeight?: (height: number) => void;
}): { panning: boolean; startPan: (e: React.PointerEvent) => void; holdSpace: (down: boolean) => void } {
  // The scale as last asked for: several pinch events come before a render.
  const shown = useRef(scale);
  useLayoutEffect(() => {
    shown.current = scale;
  }, [scale]);
  // The scroll that keeps the spot under the pointer, set once the new
  // scale has laid out.
  const scrollTo = useRef<Size | null>(null);
  useLayoutEffect(() => {
    const el = canvas.current;
    const to = scrollTo.current;
    if (!el || !to) return;
    scrollTo.current = null;
    el.scrollLeft = to[0];
    el.scrollTop = to[1];
  }, [scale, canvas]);

  const latest = useRef({ viewport, max, zoom, fitted, enabled, setZoom, onHeight });
  latest.current = { viewport, max, zoom, fitted, enabled, setZoom, onHeight };

  /** Zooms to `to` (null: fits) keeping the window point `at` still. */
  const zoomTo = (to: number | null, at: Size) => {
    const el = canvas.current;
    const from = shown.current;
    if (!el || !from) return;
    const r = el.getBoundingClientRect();
    const target = to ?? (latest.current.fitted || from);
    const scroll = scrollTo.current ?? [el.scrollLeft, el.scrollTop];
    scrollTo.current = anchorScroll({ canvas: [el.clientWidth, el.clientHeight], scroll, pointer: [at[0] - r.left, at[1] - r.top], viewport: latest.current.viewport, from, to: target });
    shown.current = target;
    latest.current.setZoom(to);
  };
  const pinch = (deltaY: number, at: Size) => {
    const from = shown.current;
    if (!from) return;
    zoomTo(pinchZoom(from, deltaY, latest.current.max), at);
  };

  // The page's own wheel events, passed on by its gesture script.
  useFrameGestures(canvas, (g, frame) => {
    if (g.kind === "height") return latest.current.onHeight?.(g.height);
    if (g.kind !== "wheel" || !latest.current.enabled) return;
    if (g.zoom) pinch(g.deltaY, inWindow(frame, g.x, g.y));
    else canvas.current?.scrollBy(g.deltaX, g.deltaY);
  });

  // The canvas's own, around the frame: a pinch zooms, plain scrolling is
  // left to the canvas, and a double-click fits or shows 100%. Checked on
  // every render, so a canvas mounted or swapped after this hook gets them.
  const [el, setEl] = useState<HTMLElement | null>(null);
  useEffect(() => {
    if (canvas.current !== el) setEl(canvas.current);
  });
  useEffect(() => {
    if (!el) return;
    const onWheel = (e: WheelEvent) => {
      if (!latest.current.enabled || !(e.ctrlKey || e.metaKey)) return;
      e.preventDefault();
      pinch(e.deltaMode === 1 ? e.deltaY * 16 : e.deltaY, [e.clientX, e.clientY]);
    };
    const onDoubleClick = (e: MouseEvent) => {
      // On the canvas or the page's picture: never on a pin, a box or a handle.
      const t = e.target instanceof Element ? e.target : null;
      if (!latest.current.enabled || !t || t.closest("button, input, textarea, [role=dialog], [data-no-zoom]")) return;
      zoomTo(smartZoom(latest.current.zoom), [e.clientX, e.clientY]);
    };
    el.addEventListener("wheel", onWheel, { passive: false });
    el.addEventListener("dblclick", onDoubleClick);
    return () => {
      el.removeEventListener("wheel", onWheel);
      el.removeEventListener("dblclick", onDoubleClick);
    };
  }, [el]);

  // Space held pans: a layer over the canvas, the page included, takes the drag.
  const [panning, setPanning] = useState(false);
  useEffect(() => {
    const down = (e: KeyboardEvent) => {
      if (!latest.current.enabled || e.repeat || !spacePans(keyId(e), isTyping(e.target instanceof Element ? e.target : null))) return;
      // Only while the pointer or the focus is on this canvas.
      const el = canvas.current;
      if (!el || !(el.matches(":hover") || el.contains(document.activeElement))) return;
      e.preventDefault();
      setPanning(true);
    };
    const up = (e: KeyboardEvent) => {
      if (e.key === " ") setPanning(false);
    };
    const blur = () => setPanning(false);
    window.addEventListener("keydown", down, true);
    window.addEventListener("keyup", up, true);
    window.addEventListener("blur", blur);
    return () => {
      window.removeEventListener("keydown", down, true);
      window.removeEventListener("keyup", up, true);
      window.removeEventListener("blur", blur);
    };
  }, [canvas]);
  const startPan = (e: React.PointerEvent) => {
    const el = canvas.current;
    if (!el) return;
    e.preventDefault();
    const start = { x: e.clientX, y: e.clientY, left: el.scrollLeft, top: el.scrollTop };
    const layer = e.currentTarget as HTMLElement;
    try {
      layer.setPointerCapture(e.pointerId);
    } catch {
      /* a pointer the system no longer knows has no capture */
    }
    layer.dataset.grabbing = "";
    const move = (m: PointerEvent) => {
      el.scrollLeft = start.left - (m.clientX - start.x);
      el.scrollTop = start.top - (m.clientY - start.y);
    };
    const end = () => {
      delete layer.dataset.grabbing;
      layer.removeEventListener("pointermove", move);
      layer.removeEventListener("pointerup", end);
      layer.removeEventListener("pointercancel", end);
    };
    layer.addEventListener("pointermove", move);
    layer.addEventListener("pointerup", end);
    layer.addEventListener("pointercancel", end);
  };
  // Space held or let go in the page, which has the keyboard (its bridge says so).
  const holdSpace = (down: boolean) => setPanning(down && latest.current.enabled);
  return { panning, startPan, holdSpace };
}
