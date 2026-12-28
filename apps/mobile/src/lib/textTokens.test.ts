import { readdirSync, readFileSync } from "node:fs";
import { join } from "node:path";
import { describe, expect, it } from "vitest";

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

const found = (pattern: RegExp) =>
  files.flatMap((f) =>
    readFileSync(join(src, f), "utf8")
      .split("\n")
      .flatMap((line, i) => (line.match(pattern) ?? []).map((m) => `${f}:${i + 1} ${m}`)),
  );

describe("the phone's text sizes", () => {
  it("has no fixed text-[Npx] class", () => {
    expect(found(/text-\[[\d.]+px\]/g)).toEqual([]);
  });

  it("has no literal fontSize", () => {
    expect(found(/fontSize:\s*["'`]?[\d.]+/g)).toEqual([]);
  });
});
