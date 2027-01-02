// Moves the phone's fixed text sizes onto the tokens that follow iOS Dynamic
// Type (1DE-69): `text-[Npx]` becomes `ui-text-N`, or `chrome-text-N` in bars,
// tabs and badges, whose growth is capped. Both are N px at the default size.
//   node apps/mobile/scripts/text-tokens.mjs

import { readdirSync, readFileSync, writeFileSync } from "node:fs";
import { join, relative } from "node:path";

const src = join(import.meta.dirname, "../src");
const SIZE = /text-\[(\d+(?:\.\d+)?)px\]/g;

// Fixed on purpose: the splash matches the launch screen, and the terminal
// fits its host's columns.
const SKIP = new Set(["components/Splash.tsx", "lib/splash.ts", "screens/Terminal.tsx"]);

/** The lines of the element opening on the first line `marks`, to its closing tag. */
function element(lines, marks) {
  const at = lines.findIndex((l) => marks.test(l));
  if (at < 0) return () => false;
  let open = at;
  while (!/^\s*<\w/.test(lines[open])) open--;
  const [, indent, tag] = lines[open].match(/^(\s*)<(\w+)/);
  const end = lines.findIndex((l, i) => i > at && l.startsWith(`${indent}</${tag}>`));
  if (end < 0) throw new Error(`no closing tag for ${lines[open].trim()}`);
  return (i) => i >= open && i <= end;
}

/** Which of a file's matches are chrome: `(line index, size) => boolean`. */
const CHROME = {
  "components/TabBar.tsx": () => () => true,
  // The iPad sidebar's badges; its key hints are not counts.
  "components/Sidebar.tsx": (lines) => (i, px) => px <= 11 && lines[i].includes(">{n}<"),
  // The demo's status strip.
  "App.tsx": (lines) => element(lines, /flex h-8 flex-none/),
  // The teammate's tabs and pickers, its header and sheet titles, and buttons.
  "screens/Teammate.tsx": (lines) => {
    const tabs = element(lines, /aria-label="Teammate"/);
    const picks = element(lines, /role="radiogroup" aria-label=\{label\}/);
    const titles = [">{t.name}</span>", "{teammateLine(t, team)}", ">{title}</span>", "{`Let ${t.name} go?`}", ">{file.path}</span>", "{fileNote(file.path, t.name)}</span>", "<Btn className="];
    return (i) => tabs(i) || picks(i) || titles.some((t) => lines[i].includes(t));
  },
  // The board's column tabs.
  "screens/Tasks.tsx": (lines) => element(lines, /role="tablist"/),
};

let total = 0;
for (const path of readdirSync(src, { recursive: true }).sort()) {
  const file = join(src, path);
  const name = relative(src, file);
  if (!/\.tsx?$/.test(name) || /\.test\.tsx?$/.test(name) || SKIP.has(name)) continue;
  const lines = readFileSync(file, "utf8").split("\n");
  const chrome = CHROME[name]?.(lines);
  let count = 0;
  let capped = 0;
  const out = lines.map((line, i) =>
    // Initials in a circle keep their px size, as the avatar marks do.
    /initials(\(c\.author\))?\}<\/span>/.test(line) ? line : line.replace(SIZE, (_, px) => {
      count++;
      if (!chrome?.(i, Number(px))) return `ui-text-${px}`;
      capped++;
      return `chrome-text-${px}`;
    }),
  );
  if (!count) continue;
  writeFileSync(file, out.join("\n"));
  total += count;
  console.log(`${name}: ${count}${capped ? ` (${capped} chrome)` : ""}`);
}
console.log(`total: ${total}`);
