// A memory file read again while its editor is open (X133): no event tells
// of a write, since a teammate writes MEMORY.md itself, so the file is read
// every 5 s and when the window comes back to the front. A read that began
// before a save of the file ended is dropped, or the old text would come
// back; saves are counted here by file, so an editor opened again while
// the last one's save runs knows of it.
import { useEffect, useLayoutEffect, useRef } from "react";
import type { FileRead } from "./teamMemory";

/** Saves running, by file. */
const running = new Map<string, number>();
/** Counts each save's start and end, by file: a read that sees it change was overtaken. */
const turns = new Map<string, number>();
/** The watches of each file, told when one of its saves ends. */
const watches = new Map<string, Set<() => void>>();

const turn = (key: string) => turns.set(key, (turns.get(key) ?? 0) + 1);

/** A file as a watch and a save name it: its host, teammate and path. */
export const memoryKey = (host: string, teammate: string, path: string) => `${host}/${teammate}/${path}`;

/** A save of file `key` begins; what it returns ends it, worked or not.
 *  Each watch of the file then reads it at once. */
export function memorySaving(key: string): () => void {
  running.set(key, (running.get(key) ?? 0) + 1);
  turn(key);
  let ended = false;
  return () => {
    if (ended) return;
    ended = true;
    running.set(key, (running.get(key) ?? 1) - 1);
    turn(key);
    for (const now of [...(watches.get(key) ?? [])]) now();
  };
}

export interface FileWatch {
  /** Reads the file at once, after the read on its way if there is one. */
  now(): void;
  stop(): void;
}

/** Reads file `key` with `read` at once, every `every` ms and when the
 *  window comes back, one read at a time, and gives `seen` each read kept.
 *  A failed read is given only while none was given before. */
export function watchFile(key: string, read: () => Promise<FileRead>, seen: (r: FileRead) => void, every = 5000): FileWatch {
  let stopped = false;
  let reading = false;
  let again = false;
  let shown = false;
  const tick = (queue: boolean) => {
    if (stopped) return;
    if (reading) {
      again ||= queue;
      return;
    }
    reading = true;
    const at = turns.get(key) ?? 0;
    const saving = (running.get(key) ?? 0) > 0;
    void read().then((r) => {
      reading = false;
      if (stopped) return;
      const overtaken = saving || (turns.get(key) ?? 0) !== at;
      if (!overtaken && (r.state === "read" || !shown)) {
        shown = true;
        seen(r);
      }
      if (again) {
        again = false;
        tick(true);
      }
    });
  };
  const now = () => tick(true);
  const onVisible = () => document.visibilityState === "visible" && now();
  const timer = setInterval(() => tick(false), every);
  window.addEventListener("focus", now);
  document.addEventListener("visibilitychange", onVisible);
  const mine = watches.get(key) ?? new Set();
  mine.add(now);
  watches.set(key, mine);
  tick(true);
  return {
    now,
    stop: () => {
      stopped = true;
      clearInterval(timer);
      window.removeEventListener("focus", now);
      document.removeEventListener("visibilitychange", onVisible);
      mine.delete(now);
    },
  };
}

/** [`watchFile`] while `key` is set, with the latest `read` and `seen`. */
export function useFileWatch(key: string | null, read: () => Promise<FileRead>, seen: (r: FileRead) => void) {
  const fns = useRef({ read, seen });
  fns.current = { read, seen };
  useEffect(() => {
    if (!key) return;
    const w = watchFile(
      key,
      () => fns.current.read(),
      (r) => fns.current.seen(r),
    );
    return () => w.stop();
  }, [key]);
}

/** A text area whose text is swapped under the user (another version, the
 *  file's new text) keeps its scroll, and its caret while it has focus, as
 *  far as the new text allows: `hold` before the swap. */
export function useKeptPlace() {
  const area = useRef<HTMLTextAreaElement>(null);
  const place = useRef<{ top: number; start: number; end: number } | null>(null);
  useLayoutEffect(() => {
    const [el, p] = [area.current, place.current];
    if (!el || !p) return;
    place.current = null;
    el.scrollTop = p.top;
    if (document.activeElement === el) el.setSelectionRange(Math.min(p.start, el.value.length), Math.min(p.end, el.value.length));
  });
  const hold = () => {
    const el = area.current;
    if (el) place.current = { top: el.scrollTop, start: el.selectionStart, end: el.selectionEnd };
  };
  return { area, hold };
}
