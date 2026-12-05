// What a design system's card and a design's page share (X64, X65): the
// sandboxed frame they render in, and the zoom of the canvas around it.

import { Loader2, Minus, Plus } from "lucide-react";
import { useCallback, useEffect, useRef, type Ref } from "react";
import { frameFit, frameKey, zoomStep } from "../../lib/designView";
import { asksZoom, zoomMessage } from "../../lib/designZoom";
import { gestureFrom, gestureMessage, type Scrolls } from "../../lib/designGestures";
import { useFrameTurn } from "../../lib/useFrameTurn";
import { cx } from "../../lib/cx";
import { IconButton } from "../ui";

/** A card or a page rendered at `scale`: its viewport, in a frame that may
 *  run its own scripts but never reach the app (no `allow-same-origin`). Not
 *  `live`, the same box without the frame, so its web process (X64) is not
 *  started. The frame loads in its turn, one frame at a time (X64,
 *  `frameQueue.ts`); with `loader`, it shows only once loaded, a spinner
 *  in its place until then. `maxHeight`: the box is cut there, the spinner
 *  centred in what shows. `frameRef`: the frame, for a page's bridge
 *  (X65); `onLoad`: its load, which tells whether the page loaded (X65
 *  entry 13). Above 100% the frame is the zoomed size and its page draws
 *  itself at the zoom, which keeps it sharp (X110, `frameFit`). Not
 *  `interactive`, the page takes no pointer at all; either way its wheel
 *  events move the canvas, unless it `scrolls` itself, in Play (X121). */
export function CardFrame({
  url,
  title,
  viewport,
  scale,
  interactive = false,
  live = true,
  loader = true,
  maxHeight = Infinity,
  scrolls = "canvas",
  frameRef,
  onLoad,
}: {
  url: string;
  title: string;
  viewport: [number, number];
  scale: number;
  interactive?: boolean;
  live?: boolean;
  loader?: boolean;
  maxHeight?: number;
  scrolls?: Scrolls;
  frameRef?: Ref<HTMLIFrameElement>;
  onLoad?: () => void;
}) {
  const [w, h] = viewport;
  const turn = useFrameTurn(url, live);
  const hidden = loader && turn.step !== "shown";
  const fit = frameFit(viewport, scale);
  // The page's zoom: told on every change and every load, and when its
  // zoom script asks, as it starts before the frame's load.
  const frame = useRef<HTMLIFrameElement | null>(null);
  const told = zoomMessage(fit.zoom, viewport);
  const message = useRef(told);
  message.current = told;
  const tellZoom = useCallback(() => frame.current?.contentWindow?.postMessage(message.current, "*"), []);
  useEffect(tellZoom, [told, tellZoom]);
  // Where its scrolling goes (X121), told when its gesture script asks and on
  // every load: the canvas, or in Play the page itself.
  const scrollsTo = useRef(scrolls);
  scrollsTo.current = scrolls;
  const tellScrolls = useCallback(() => frame.current?.contentWindow?.postMessage(gestureMessage(scrollsTo.current), "*"), []);
  useEffect(tellScrolls, [scrolls, tellScrolls]);
  useEffect(() => {
    const onMessage = (e: MessageEvent) => {
      if (asksZoom(e, frame.current?.contentWindow)) tellZoom();
      else if (gestureFrom(e, frame.current?.contentWindow)?.kind === "ask") tellScrolls();
    };
    window.addEventListener("message", onMessage);
    return () => window.removeEventListener("message", onMessage);
  }, [tellZoom, tellScrolls]);
  const setFrame = useCallback(
    (el: HTMLIFrameElement | null) => {
      frame.current = el;
      if (typeof frameRef === "function") frameRef(el);
      else if (frameRef) (frameRef as { current: HTMLIFrameElement | null }).current = el;
    },
    [frameRef],
  );
  return (
    <div className="relative overflow-hidden" style={{ width: w * scale, height: Math.min(h * scale, maxHeight) }}>
      {live && turn.src !== null && (
        <iframe
          key={frameKey(turn.src, loader)}
          ref={setFrame}
          // A design frame, held until its page cleared when removed.
          data-moonlet-frame=""
          title={title}
          src={turn.src}
          sandbox="allow-scripts"
          onLoad={() => {
            turn.loaded();
            tellZoom();
            tellScrolls();
            onLoad?.();
          }}
          className={cx("absolute left-0 top-0 border-0 bg-transparent", !interactive && "pointer-events-none", hidden && "invisible")}
          style={{ width: fit.frame[0], height: fit.frame[1], transform: `scale(${fit.scale})`, transformOrigin: "0 0" }}
        />
      )}
      {live && hidden && (
        <span role="status" aria-label={`Loading ${title}`} className="absolute inset-0 flex items-center justify-center text-faint">
          <Loader2 size={16} className="animate-spin" />
        </span>
      )}
    </div>
  );
}

/** − and + by steps from 25% to `max` (400% for a card, 200% for a page),
 *  and the zoom, which fits again on a click (null). `keys`: the canvas
 *  takes ⌘-, ⌘= and ⌘0, so the titles name them. */
export function ZoomBar({ scale, fitted, max, keys = false, onZoom }: { scale: number; fitted: boolean; max: number; keys?: boolean; onZoom: (zoom: number | null) => void }) {
  return (
    <span className="flex shrink-0 items-center gap-0.5">
      <IconButton title={keys ? "Zoom out (⌘-)" : "Zoom out"} disabled={!scale} onClick={() => onZoom(zoomStep(scale, -1, max))}>
        <Minus size={13} />
      </IconButton>
      <button title={keys ? "Fit (⌘0)" : "Fit"} aria-pressed={fitted} className="w-12 rounded text-center font-mono text-faint hover:text-fg" onClick={() => onZoom(null)}>
        {scale ? `${Math.round(scale * 100)}%` : ""}
      </button>
      <IconButton title={keys ? "Zoom in (⌘=)" : "Zoom in"} disabled={!scale} onClick={() => onZoom(zoomStep(scale, 1, max))}>
        <Plus size={13} />
      </IconButton>
    </span>
  );
}

/** Over a canvas while Space is held (X121): the page included, a drag
 *  anywhere on it pans the canvas. */
export function PanLayer({ onPointerDown }: { onPointerDown: (e: React.PointerEvent) => void }) {
  return <div aria-hidden className="absolute inset-0 z-10 cursor-grab data-[grabbing]:cursor-grabbing" onPointerDown={onPointerDown} />;
}

/** A press of the left button followed until it lets go, a drag: `move` with
 *  the px moved from the press, then `end` with them. */
export function followPointer(e: React.PointerEvent, move: (dx: number, dy: number) => void, end: (dx: number, dy: number) => void) {
  if (e.button !== 0) return;
  e.preventDefault();
  const el = e.currentTarget as HTMLElement;
  const [x, y] = [e.clientX, e.clientY];
  // A pointer the system no longer knows (a synthetic one) has no capture;
  // the drag still follows the element's own events.
  try {
    el.setPointerCapture(e.pointerId);
  } catch {
    /* no capture */
  }
  const onMove = (m: PointerEvent) => move(m.clientX - x, m.clientY - y);
  const onEnd = (m: PointerEvent) => {
    el.removeEventListener("pointermove", onMove);
    el.removeEventListener("pointerup", onEnd);
    el.removeEventListener("pointercancel", onEnd);
    end(m.clientX - x, m.clientY - y);
  };
  el.addEventListener("pointermove", onMove);
  el.addEventListener("pointerup", onEnd);
  el.addEventListener("pointercancel", onEnd);
}

/** A step of the frame's bottom edge dragged. */
export type DragStep = "start" | "move" | "end";

/** The frame's bottom edge on the canvas (X121): dragged, it changes the
 *  page's viewport height, reporting the px dragged from where it started;
 *  double-clicked, it fits the page's height. */
export function HeightHandle({ height, onDrag, onFit }: { height: number; onDrag: (step: DragStep, dy: number) => void; onFit: () => void }) {
  // The latest, as the zoom may change during the drag.
  const drag = useRef(onDrag);
  drag.current = onDrag;
  const start = (e: React.PointerEvent<HTMLDivElement>) => {
    if (e.button !== 0) return;
    drag.current("start", 0);
    followPointer(e, (_, dy) => drag.current("move", dy), (_, dy) => drag.current("end", dy));
  };
  return (
    <div
      role="separator"
      aria-orientation="horizontal"
      aria-label="Frame height"
      aria-valuenow={height}
      title="Drag to change the height · double-click to fit the page"
      data-no-zoom=""
      onPointerDown={start}
      onDoubleClick={onFit}
      className="group absolute -bottom-2 left-0 right-0 z-10 flex h-4 cursor-ns-resize items-center justify-center"
    >
      <span className="h-1 w-10 rounded-full bg-border-strong opacity-0 transition-opacity group-hover:opacity-100" />
    </div>
  );
}
