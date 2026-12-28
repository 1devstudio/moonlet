import { readdirSync, readFileSync } from "node:fs";
import { join } from "node:path";
import { describe, expect, it } from "vitest";
import { cx } from "./cx";

// Text follows iOS Dynamic Type (1DE-69) only through `ui-text-N` and
// `chrome-text-N`, so no other fixed size may creep back in.

const src = join(import.meta.dirname, "..");

// The avatar and workspace marks need no entry: their letter's size is computed
// from their box, not written out.
const FIXED = new Set([
  "components/Splash.tsx", // matches the launch screen (X40)
  "lib/splash.ts", // the same splash, as static HTML
  "screens/Terminal.tsx", // xterm fits the host's columns
  "screens/Teammate.tsx", // until Step 2 (#967) lands
]);

const files = (readdirSync(src, { recursive: true }) as string[]).filter((f) => /\.tsx?$/.test(f) && !/\.test\.tsx?$/.test(f) && !FIXED.has(f));

// Initials in a circle are marks too: the letters belong to their fixed box, so
// these lines alone keep a px class.
const MARKS: Record<string, string[]> = {
  "screens/Task.tsx": ["{initials(c.author)}", "{t.assignee.initials}"],
  "screens/Tasks.tsx": ["{c.initials}"],
};
const isMark = (file: string, line: string) => !!MARKS[file]?.some((m) => line.includes(m));

const found = (pattern: RegExp) =>
  files.flatMap((f) =>
    readFileSync(join(src, f), "utf8")
      .split("\n")
      .flatMap((line, i) => (isMark(f, line) ? [] : (line.match(pattern) ?? [])).map((m) => `${f}:${i + 1} ${m}`)),
  );

describe("the phone's text sizes", () => {
  it("has no fixed text-[Npx] class", () => {
    expect(found(/text-\[[\d.]+px\]/g)).toEqual([]);
  });

  it("has no line height in fixed px", () => {
    expect(found(/leading-\[[\d.]+px\]/g)).toEqual([]);
  });

  it("has no literal fontSize", () => {
    expect(found(/fontSize:\s*["'`]?[\d.]+/g)).toEqual([]);
  });
});

// A caller's size overrides a component's own, across all three kinds.
describe("the phone's cx", () => {
  it("lets the later text size win", () => {
    expect(cx("ui-text-14.5", "ui-text-13.5")).toBe("ui-text-13.5");
    expect(cx("chrome-text-14.5", "text-[12.5px]")).toBe("text-[12.5px]");
    expect(cx("text-[14.5px]", "chrome-text-15")).toBe("chrome-text-15");
  });

  it("drops an earlier line height for a later size, keeping colours", () => {
    expect(cx("leading-snug text-muted", "ui-text-13")).toBe("text-muted ui-text-13");
    expect(cx("chrome-text-13 leading-snug", "text-fg")).toBe("chrome-text-13 leading-snug text-fg");
  });
});
