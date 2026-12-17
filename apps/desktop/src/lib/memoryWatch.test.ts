import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { memorySaving, watchFile } from "./memoryWatch";
import { type Editor, editorOf, onDisk } from "./teamMemory";
import type { FileRead } from "./teamMemory";

/** Reads answered by hand, in order: each `read()` waits for `answer`. */
function disk() {
  const waiting: ((r: FileRead) => void)[] = [];
  return {
    read: () => new Promise<FileRead>((r) => waiting.push(r)),
    waiting: () => waiting.length,
    answer: async (text: string) => {
      waiting.shift()?.({ state: "read", text });
      await vi.advanceTimersByTimeAsync(0);
    },
    fail: async () => {
      waiting.shift()?.({ state: "failed", error: "no memory file MEMORY.md" });
      await vi.advanceTimersByTimeAsync(0);
    },
  };
}

let n = 0;
let key = "";
beforeEach(() => {
  vi.useFakeTimers();
  key = `local/mira/MEMORY.md/${n++}`;
});
afterEach(() => {
  vi.useRealTimers();
});

describe("watchFile (X133)", () => {
  it("reads the file at once and again every 5 s, one read at a time", async () => {
    const d = disk();
    const seen: string[] = [];
    const w = watchFile(key, d.read, (r) => r.state === "read" && seen.push(r.text));
    expect(d.waiting()).toBe(1);
    await vi.advanceTimersByTimeAsync(5000);
    expect(d.waiting()).toBe(1);
    await d.answer("A\n");
    await vi.advanceTimersByTimeAsync(5000);
    expect(d.waiting()).toBe(1);
    await d.answer("B\n");
    expect(seen).toEqual(["A\n", "B\n"]);
    w.stop();
  });

  it("reads nothing once stopped", async () => {
    const d = disk();
    const seen: string[] = [];
    const w = watchFile(key, d.read, (r) => r.state === "read" && seen.push(r.text));
    w.stop();
    await d.answer("A\n");
    await vi.advanceTimersByTimeAsync(20_000);
    expect(d.waiting()).toBe(0);
    expect(seen).toEqual([]);
  });

  it("drops a read that began before a save ended, and reads again once it ended", async () => {
    const d = disk();
    const seen: string[] = [];
    const w = watchFile(key, d.read, (r) => r.state === "read" && seen.push(r.text));
    await d.answer("A\n");
    const done = memorySaving(key);
    await vi.advanceTimersByTimeAsync(5000);
    await d.answer("A\n");
    expect(seen).toEqual(["A\n"]);
    done();
    await d.answer("B\n");
    expect(seen).toEqual(["A\n", "B\n"]);
    w.stop();
  });

  it("shows the saved text when the same file is opened again before a slow save ended", async () => {
    const d = disk();
    const seen: string[] = [];
    const done = memorySaving(key);
    // The editor was closed while its save ran, and is opened again.
    const w = watchFile(key, d.read, (r) => r.state === "read" && seen.push(r.text));
    await d.answer("Old\n");
    done();
    await d.answer("Saved\n");
    expect(seen).toEqual(["Saved\n"]);
    w.stop();
  });

  it("changes nothing on a failed read once the file was shown", async () => {
    const d = disk();
    const seen: FileRead[] = [];
    const w = watchFile(key, d.read, (r) => seen.push(r));
    await d.answer("A\n");
    await vi.advanceTimersByTimeAsync(5000);
    await d.fail();
    expect(seen).toEqual([{ state: "read", text: "A\n" }]);
    w.stop();
  });

  it("reads at once when the window comes back to the front", async () => {
    const d = disk();
    const w = watchFile(key, d.read, () => {});
    await d.answer("A\n");
    window.dispatchEvent(new Event("focus"));
    expect(d.waiting()).toBe(1);
    w.stop();
  });

  it("shows the new version as theirs after a save refused as stale", async () => {
    const d = disk();
    let editor: Editor | null = null;
    const w = watchFile(key, d.read, (r) => {
      if (r.state === "read") editor = editor ? onDisk(editor, r.text) : editorOf(r.text);
    });
    await d.answer("A\n");
    editor = { ...editor!, text: "A typed\n" };
    const done = memorySaving(key);
    // The daemon answered "stale": the file holds B.
    done();
    await d.answer("B\n");
    expect(editor).toEqual({ base: "A\n", text: "A typed\n", theirs: "B\n", mine: null, was: null });
    w.stop();
  });
});
