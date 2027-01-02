import { readFileSync } from "node:fs";
import { join } from "node:path";
import { describe, expect, it } from "vitest";

const src = join(import.meta.dirname, "..");
const read = (p: string) => readFileSync(join(src, p), "utf8");

const popover = "#232323";
const panel2 = "#1a1a1a";
const fgSoft = "#cfcfcf";
const warn = ["#2a2210", "#4a3b17"];
const error = ["#2a1416", "#5a2a2e", "#3a1b1e"];
const errorSoft = "#1c1213";
const info = ["rgba(91,156,255,0.16)", "rgba(91,156,255,0.12)", "#cfe0ff", "#8db8ff"];

// Only the converted files: others still hold these literals on purpose.
const REPLACED: Record<string, string[]> = {
  "components/Composer.tsx": [popover, "#2c2c2c", "#1f1f1f"],
  "components/SyncPopover.tsx": [popover, panel2],
  "components/tasks/BoardFilters.tsx": [popover],
  "components/ConfirmHost.tsx": [panel2, ...warn],
  "components/Profiles.tsx": [panel2],
  "components/WorkspaceDialogs.tsx": [panel2, "#e6e6e6"],
  "components/WorkspaceSwitcher.tsx": ["#222]", "#121212"],
  "components/TeamWiki.tsx": [fgSoft],
  "components/WikiParts.tsx": [fgSoft, ...warn],
  "components/design/DesignMode.tsx": [fgSoft],
  "components/tasks/TasksMode.tsx": [fgSoft],
  "components/AddProject.tsx": warn,
  "components/Dialogs.tsx": warn,
  "App.tsx": error,
  "components/ui.tsx": error,
  "components/settings/ProjectPage.tsx": [...error, errorSoft],
  "components/settings/CloudPage.tsx": [errorSoft],
  "components/settings/WorkersPage.tsx": [errorSoft],
  "components/design/Editor.tsx": info,
  "components/design/Inspector.tsx": [...info, "#e8a24f"],
  "components/design/DesignScreen.tsx": ["rgba(242,201,76,0.10)", "#f2c94c"],
  "components/McpPanels.tsx": ["rgba(242,201,76,.05)"],
  "lib/boards.ts": ["#4a4a4a", "#7d7d7d", "#b5b5b5"],
};

const TOKENS = [
  "--color-popover: #232323;",
  "--color-popover-hover: #2c2c2c;",
  "--color-fg-soft: #cfcfcf;",
  "--color-on-fill: #121212;",
  "--color-warn-bg: #2a2210;",
  "--color-warn-border: #4a3b17;",
  "--color-error-bg: #2a1416;",
  "--color-error-bg-hover: #3a1b1e;",
  "--color-error-bg-soft: #1c1213;",
  "--color-error-border: #5a2a2e;",
  "--color-info-bg: rgba(91, 156, 255, 0.16);",
  "--color-info-bg-soft: rgba(91, 156, 255, 0.12);",
  "--color-info-fg: #8db8ff;",
  "--color-info-fg-strong: #cfe0ff;",
  "--color-edited: #e8a24f;",
  "--color-blocked-wash: rgba(242, 201, 76, 0.05);",
  "--color-blocked-tint: rgba(242, 201, 76, 0.1);",
  "--color-cat-todo: #4a4a4a;",
  "--color-cat-progress: #7d7d7d;",
  "--color-cat-review: #b5b5b5;",
];

const squash = (s: string) => s.toLowerCase().replace(/\s+/g, "");

describe("colour tokens", () => {
  it.each(Object.entries(REPLACED))("%s uses tokens, not the literals they replace", (path, literals) => {
    const source = squash(read(path));
    expect(literals.filter((l) => source.includes(squash(l)))).toEqual([]);
  });

  it.each(TOKENS)("moonlet.css declares %s", (declaration) => {
    expect(read("styles/moonlet.css")).toContain(declaration);
  });
});
