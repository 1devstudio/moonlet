// The demo Mac's made-up world (X123): two hosts, their workspaces,
// projects and sessions, chats, changes, a pull request, a board and jobs,
// shaped like moonletd's replies. Times are relative to `now`.

import { type DemoChannels, demoChannels, noChannels } from "./demoChannels";
import type { BoardColumn, BoardConfig } from "@desktop/lib/boards";
import { DEFAULT_RULES } from "@desktop/lib/keepInStep";
import type { Task } from "@desktop/lib/tasks";
import type { TaskSnapshot } from "@desktop/lib/taskSnapshot";
import { longDate } from "@desktop/lib/teamWiki";
import type { BoardAsk, ChatItem, ChatState, Commit, Job, PermissionAsk, Project, PrStack, PullRequest, Section, Session, TeamAsk, Teammate, TerminalInfo, WikiSetAside, Workspace } from "@desktop/lib/protocol";
import type { HostEntry } from "./app";

export const DEMO_MAC = "demo-mac";
export const DEMO_BOX = "demo-build-box";

const MIN = 60_000;

/** A file a session changed: its unified diff against the base, and whether it is staged. */
export interface DemoFile {
  path: string;
  status: "added" | "modified" | "deleted";
  staged: boolean;
  diff: string;
}

/** What one demo host has. */
export interface DemoHost {
  entry: HostEntry;
  workspaces: Workspace[];
  sections: Section[];
  projects: Project[];
  sessions: Session[];
  terminals: TerminalInfo[];
  chats: Record<number, ChatState>;
  /** By session id. */
  files: Record<string, DemoFile[]>;
  commits: Record<string, Commit[]>;
  prs: Record<string, PullRequest>;
  stacks: Record<string, PrStack>;
  jobs: Job[];
  /** What each shell terminal shows when attached, by terminal id. */
  screens: Record<number, string>;
  /** Board snapshots by workspace id. */
  tasks: Record<string, TaskSnapshot>;
  /** Teammates (X134), the task changes they wait for and what they asked each other. */
  team: Teammate[];
  boardAsks: BoardAsk[];
  teamAsks: TeamAsk[];
  /** Each teammate's memory files by path, and `MEMORY.md` before the last night. */
  memory: Record<string, DemoMemory>;
  /** The team wiki's pages (X142) by workspace id, in the daemon's order: index, team/, projects/. */
  wiki: Record<string, DemoWikiPage[]>;
  /** The copies set aside of wiki pages changed on two hosts, and the names no host sends (X142 10), by workspace id. */
  wikiCopies: Record<string, (WikiSetAside & { text: string })[]>;
  wikiBadNames: Record<string, string[]>;
  /** X147. */
  channels: DemoChannels;
}

export interface DemoWikiPage {
  path: string;
  text: string;
  changed: number;
  /** Its Current part says `Permanent: yes` (5g). */
  permanent?: boolean;
  /** Changed on two hosts: the id of its copy set aside (7a). */
  two_hosts?: string;
}

const CHECKOUT_COPY = "5f0c1d2e3a4b6978";
const NOTES_COPY = "9a8b7c6d5e4f3021";

export interface DemoMemory {
  files: Record<string, string>;
  /** The night kept, as a day, and `MEMORY.md` as it was before it. */
  night: string | null;
  before: string | null;
}

const day = (ms: number) => {
  const d = new Date(ms);
  const two = (v: number) => String(v).padStart(2, "0");
  return `${d.getFullYear()}-${two(d.getMonth() + 1)}-${two(d.getDate())}`;
};

const teammate = (now: number, id: string, name: string, role: string, color: Teammate["color"], o: Partial<Teammate>): Teammate => ({
  id,
  workspace: "personal",
  name,
  role,
  instructions: "",
  color,
  project_ids: [],
  all_projects: true,
  paused: false,
  board_changes: false,
  max_sessions: 4,
  spend_per_day: 20,
  limit_today: 20,
  at_limit: false,
  hired_at: now - 12 * 24 * 60 * MIN,
  ...o,
});

/** A teammate's own chat: an agent without a session. */
const teamChat = (now: number, id: number, name: string): TerminalInfo => ({
  id,
  kind: "agent",
  title: name,
  cwd: `/Users/demo/.moonlet/team/${name.toLowerCase()}`,
  command: ["claude"],
  agent: "claude",
  agent_state: "idle",
  cols: 100,
  rows: 30,
  pid: 4000 + id,
  created_at: now - 3 * 60 * MIN,
  last_output_at: now - 20 * MIN,
  chat: true,
});

const MIRA_BEFORE = "The storefront deploys on Tuesdays.\nSHOP-176 is blocked on the partner sandbox.\n";
const MIRA_NOW = "The storefront deploys on Tuesdays.\nUpgrades need the whole test suite green before a pull request.\n";

/** The Personal workspace's team wiki (X142): Current, History and Sources on every page. */
function demoWiki(now: number): DemoWikiPage[] {
  const DAY = 24 * 60 * MIN;
  const on = (daysAgo: number) => longDate(now - daysAgo * DAY);
  const page = (path: string, daysAgo: number, lines: string[]): DemoWikiPage => ({ path, changed: now - daysAgo * DAY, text: `${lines.join("\n")}\n` });
  return [
    page("index.md", 0.1, ["# Index", "", "## Team-wide", "", "- [Code review](team/code-review.md)", "- [Naming](team/naming.md)", "- [Onboarding a teammate](team/onboarding.md)", "- [Release process](team/release-process.md)", "", "## storefront", "", "- [Checkout](projects/storefront/checkout.md)", "- [React upgrades](projects/storefront/react-upgrades.md)"]),
    page("team/code-review.md", 6, ["# Code review", "", "## Current", "", "- Two approvals before a merge to `main`; one for docs.", "- Quinn tests every upgrade before it merges.", "", "## History", "", `- ${on(6)} · Docs need one approval.`, "", "## Sources", "", "- [Release process](release-process.md)"]),
    { ...page("team/naming.md", 400, ["# Naming", "", "## Current", "", "Permanent: yes", "", "- Files and folders are named in kebab case: `release-checklist.md`.", "", "## History", "", `- ${on(400)} · Confirmed by the user as permanent.`]), permanent: true },
    page("team/onboarding.md", 150, ["# Onboarding a teammate", "", "## Current", "", "- A new teammate reads `TEAM.md` and this wiki's index first.", "", "## History", "", `- ${on(150)} · Page started.`]),
    page("team/release-process.md", 2, ["# Release process", "", "## Current", "", "- The phone app goes to TestFlight from Demo Mac every weekday at 18:00.", "- A release needs two approvals; see [Code review](code-review.md).", "", "![The release checklist](https://example.com/checklist.png)", "", "## History", "", `- ${on(2)} · Builds moved to Demo Mac.`, "", "## Sources", "", "- [Storefront pull request #128](https://github.com/acme/storefront/pull/128)"]),
    { ...page("projects/storefront/checkout.md", 1, [`> **Changed on two hosts.** The other version is in \`conflicts/${CHECKOUT_COPY}.md\` in this wiki. Keep what you want from it here, then delete this line.`, "# Checkout", "", "## Current", "", "- Totals round half up, to the cent, after tax.", "", "| Case | Before | After | Note |", "| --- | --- | --- | --- |", "| 0.125 | 0.12 | 0.13 | half up after tax, as the partner's invoices |", "", "```ts", "export const total = (cents: number, tax: number) => Math.round(cents * (1 + tax));", "```", "", "## History", "", `- ${on(1)} · Rounding after tax, SHOP-201.`]), two_hosts: CHECKOUT_COPY },
    page("projects/storefront/react-upgrades.md", 3, ["# React upgrades", "", "## Current", "", "- Upgrades need the whole test suite green before a pull request.", "", "## History", "", `- ${on(3)} · React 19 tested by Quinn.`, "", "## Sources", "", "- [Code review](../../team/code-review.md)"]),
  ];
}

function demoWikiCopies(now: number): DemoHost["wikiCopies"][string] {
  const DAY = 24 * 60 * MIN;
  const on = (daysAgo: number) => longDate(now - daysAgo * DAY);
  return [
    { id: CHECKOUT_COPY, page: "projects/storefront/checkout.md", host: "build-box", at: now - DAY - 20 * MIN, text: `# Checkout\n\n## Current\n\n- Totals round half to even, to the cent, before tax.\n\n## History\n\n- ${on(1)} · Rounding before tax, SHOP-198.\n` },
    { id: NOTES_COPY, page: "team/meeting-notes.md", host: "build-box", at: now - 4 * DAY, text: `# Meeting notes\n\n## Current\n\n- The weekly call is on Mondays at 10:00.\n\n## History\n\n- ${on(4)} · Moved to Mondays.\n` },
  ];
}

function demoTeam(now: number, session: { react: Session; rounding: Session }): Pick<DemoHost, "team" | "boardAsks" | "teamAsks" | "memory"> & { terminals: TerminalInfo[]; chats: Record<number, ChatState> } {
  const t0 = now - 40 * MIN;
  const mira = teammate(now, "demo-mira", "Mira", "CTO", "violet", {
    chat: 21,
    spent_today: 4.12,
    routines: [{ id: "r1", name: "Morning stand-up", on: true, when: { kind: "schedule", at: "9:00" }, text: "Summarise the Storefront board and what is stuck.", working_days: true, last_ran: now - 3 * 60 * MIN }],
  });
  const quinn = teammate(now, "demo-quinn", "Quinn", "QA", "sand", {
    chat: 22,
    reports_to: mira.id,
    spent_today: 0.84,
    routines: [{ id: "r2", name: "Test what is ready", on: true, when: { kind: "session", change: "pr_ready" }, text: "Check out the branch, run the tests and try to break the feature.", working_days: false, last_ran: t0 }],
  });
  return {
    team: [mira, quinn],
    boardAsks: [{ id: "demo-board-ask", teammate: quinn.id, title: "Move SHOP-198 to Done?", detail: "Storefront · In review → Done, with a comment of the test results", at: now - 4 * MIN }],
    teamAsks: [{ id: "demo-team-ask", workspace: "personal", from: mira.id, to: quinn.id, text: "Test the React 19 upgrade", at: t0, answer: "Passed: 212 tests, and the checkout works by hand.", answered_at: now - 6 * MIN }],
    memory: {
      [mira.id]: {
        files: {
          "MEMORY.md": MIRA_NOW,
          "TEAM.md": "- Ship small pull requests (from you)\n- The storefront's tests need Node 22 (from Quinn)\n",
          [`log/${day(now)}.md`]: "- 9:00 stand-up: 2 in progress, 1 in review\n- Asked Quinn to test the React 19 upgrade\n",
          [`log/${day(now - 24 * 60 * MIN)}.md`]: "- Started the React 19 upgrade\n- Upgrades need the whole test suite green before a pull request\n",
          "notes/storefront.md": "The storefront builds with pnpm. Checkout totals are worked out in cents.\n",
        },
        night: day(now),
        before: MIRA_BEFORE,
      },
      [quinn.id]: { files: { "MEMORY.md": "Run the storefront's tests with Node 22.\n", "TEAM.md": "- Ship small pull requests (from you)\n- The storefront's tests need Node 22 (from Quinn)\n" }, night: null, before: null },
    },
    terminals: [teamChat(now, 21, "Mira"), teamChat(now, 22, "Quinn")],
    chats: {
      21: chatState(
        [
          item(now - 3 * 60 * MIN, "user", "Routine · Morning stand-up\n\nSummarise the Storefront board and what is stuck."),
          item(now - 3 * 60 * MIN + 20_000, "assistant", `Morning. On the Storefront board: 2 in progress, 1 in review. "${session.rounding.name}" is running its tests now.`),
          item(t0, "user", "Get the React 19 upgrade tested before it merges."),
          item(t0 + 15_000, "assistant", `I asked Quinn to test "${session.react.name}". Quinn's answer: passed, 212 tests, and the checkout works by hand.`),
        ],
        "idle",
        [],
        { cost_usd: 4.12 },
      ),
      22: chatState(
        [
          item(t0 + 5_000, "user", "Mira asks (a teammate's request, not the user's):\n> Test the React 19 upgrade"),
          item(t0 + 9 * MIN, "assistant", "Tested on `shop-198-react-19`: 212 tests passed, and the checkout works by hand. I would like to move SHOP-198 to Done."),
        ],
        "idle",
        [],
        { cost_usd: 0.84 },
      ),
    },
  };
}

const entry = (id: string, label: string, mac: string, via: string | null): HostEntry => ({
  id,
  label,
  remote: true,
  status: "connected",
  message: null,
  daemon_version: "0.2.4",
  hostname: label,
  home: "/Users/demo",
  mac,
  via,
});

const project = (id: string, name: string, base = "main"): Project => ({ id, name, path: `/Users/demo/src/${name}`, base_branch: base });

function session(now: number, id: string, p: Project, name: string, branch: string, o: Partial<Session> = {}): Session {
  return {
    id,
    project_id: p.id,
    name,
    branch,
    base: p.base_branch,
    path: `/Users/demo/.moonlet/worktrees/${p.name}/${id}`,
    agent: "claude",
    archived: false,
    created_at: now - 3 * 60 * MIN,
    workspace_id: "personal",
    terminals: [],
    layout: null,
    ...o,
  };
}

function terminal(now: number, id: number, s: Session, o: Partial<TerminalInfo> = {}): TerminalInfo {
  return {
    id,
    kind: "agent",
    title: "Claude",
    cwd: s.path,
    command: ["claude"],
    session_id: s.id,
    agent: "claude",
    agent_state: "idle",
    cols: 100,
    rows: 30,
    pid: 4000 + id,
    created_at: s.created_at,
    last_output_at: now - 2 * MIN,
    chat: true,
    ...o,
  };
}

/** A chat in `status` with `items`, as `chat.state` answers. */
export function chatState(items: ChatItem[], status: ChatState["status"], pending: PermissionAsk[] = [], o: Partial<ChatState> = {}): ChatState {
  return {
    items,
    pending,
    status,
    model: "claude-opus-5-5",
    effort: "high",
    mode: "default",
    cost_usd: 0.42,
    input_tokens: 48_200,
    output_tokens: 6_100,
    slash_commands: ["review", "compact", "clear"],
    queued: [],
    ...o,
  };
}

let seq = 0;
const item = (ts: number, kind: ChatItem["kind"], text: string, tool?: ChatItem["tool"]): ChatItem => ({ id: `demo-${++seq}`, kind, text, ts, ...(tool && { tool }) });
const tool = (ts: number, name: string, summary: string, input: unknown, status: "ok" | "running", output: string | null = null, diff: string | null = null) =>
  item(ts, "tool", "", { name, summary, input, status, output, diff });

const ROUNDING_DIFF = `diff --git a/src/checkout/total.ts b/src/checkout/total.ts
--- a/src/checkout/total.ts
+++ b/src/checkout/total.ts
@@ -8,9 +8,10 @@ export interface Line {
 }

 export function cartTotal(lines: Line[], taxRate: number): number {
-  const subtotal = lines.reduce((sum, l) => sum + round2(l.price * l.qty), 0);
-  const tax = round2(subtotal * taxRate);
-  return subtotal + tax;
+  // Sum in cents, round once: rounding each line drifted by a cent.
+  const cents = lines.reduce((sum, l) => sum + l.price * 100 * l.qty, 0);
+  const tax = Math.round(cents * taxRate);
+  return (Math.round(cents) + tax) / 100;
 }

 const round2 = (n: number) => Math.round(n * 100) / 100;
`;

const ROUNDING_TEST = `diff --git a/src/checkout/total.test.ts b/src/checkout/total.test.ts
--- a/src/checkout/total.test.ts
+++ b/src/checkout/total.test.ts
@@ -14,4 +14,12 @@ describe("cartTotal", () => {
   it("adds tax to the subtotal", () => {
     expect(cartTotal([{ price: 10, qty: 2 }], 0.1)).toBe(22);
   });
+
+  it("rounds once, not per line", () => {
+    const lines = [
+      { price: 0.335, qty: 3 },
+      { price: 1.005, qty: 1 },
+    ];
+    expect(cartTotal(lines, 0.0825)).toBe(2.18);
+  });
 });
`;

const THEME_DIFF = `diff --git a/src/settings/Appearance.tsx b/src/settings/Appearance.tsx
--- a/src/settings/Appearance.tsx
+++ b/src/settings/Appearance.tsx
@@ -1,12 +1,24 @@
 import { useSettings } from "./store";
+import { Switch } from "@radix-ui/react-switch";

 export function Appearance() {
-  const { fontSize, setFontSize } = useSettings();
+  const { fontSize, setFontSize, theme, setTheme } = useSettings();
   return (
     <section>
       <h2>Appearance</h2>
+      <label className="row">
+        Dark mode
+        <Switch checked={theme === "dark"} onCheckedChange={(on) => setTheme(on ? "dark" : "light")} />
+      </label>
       <FontSize value={fontSize} onChange={setFontSize} />
     </section>
   );
 }
`;

const REACT_PKG = `diff --git a/package.json b/package.json
--- a/package.json
+++ b/package.json
@@ -14,8 +14,8 @@
   "dependencies": {
-    "react": "^18.3.1",
-    "react-dom": "^18.3.1",
+    "react": "^19.2.0",
+    "react-dom": "^19.2.0",
     "zustand": "^5.0.0"
   },
   "devDependencies": {
-    "@types/react": "^18.3.3",
+    "@types/react": "^19.2.0",
`;

const REACT_ROOT = `diff --git a/src/main.tsx b/src/main.tsx
--- a/src/main.tsx
+++ b/src/main.tsx
@@ -1,10 +1,10 @@
 import { StrictMode } from "react";
-import ReactDOM from "react-dom";
+import { createRoot } from "react-dom/client";
 import { App } from "./App";

-ReactDOM.render(
+createRoot(document.getElementById("root")!).render(
   <StrictMode>
     <App />
   </StrictMode>,
-  document.getElementById("root"),
 );
`;

const REACT_REF = `diff --git a/src/components/Field.tsx b/src/components/Field.tsx
--- a/src/components/Field.tsx
+++ b/src/components/Field.tsx
@@ -1,9 +1,7 @@
-import { forwardRef } from "react";
-
-export const Field = forwardRef<HTMLInputElement, FieldProps>(function Field({ label, ...rest }, ref) {
+export function Field({ label, ref, ...rest }: FieldProps & { ref?: React.Ref<HTMLInputElement> }) {
   return (
     <label>
       {label}
       <input ref={ref} {...rest} />
     </label>
   );
-});
+}
`;

const IMPORT_DIFF = `diff --git a/jobs/import.py b/jobs/import.py
--- a/jobs/import.py
+++ b/jobs/import.py
@@ -21,6 +21,9 @@ def load_orders(day):
     rows = read_csv(f"exports/orders-{day}.csv")
+    if not rows:
+        log.warning("no orders for %s, skipping", day)
+        return 0
     return write_rows("orders", rows)
`;

const LINEAR = "linear:acme";
const COLUMNS: BoardColumn[] = [
  { name: "Todo", statuses: ["s-todo"], category: "todo" },
  { name: "In Progress", statuses: ["s-progress"], category: "in_progress" },
  { name: "In Review", statuses: ["s-review"], category: "in_review" },
  { name: "Done", statuses: ["s-done"], category: "done", show: "fold" },
];
const BOARD: BoardConfig = { id: "storefront", name: "Storefront", connection: LINEAR, workspace: "local/personal", origin: { kind: "linear_team", team: "SHOP" }, columns: COLUMNS, cards: ["assignee", "parent"] };

function task(now: number, key: string, title: string, state: string, column: Task["column"], o: Partial<Task> = {}): Task {
  return {
    connection: LINEAR,
    key,
    title,
    url: `https://linear.app/acme/issue/${key}`,
    column,
    priority: 2,
    assignees: ["Alex Demo"],
    labels: [],
    description: "",
    updatedMs: now - 30 * MIN,
    tracker: { id: `id-${key}`, state: COLUMNS.find((c) => c.statuses.includes(state))?.name ?? state, statusId: state, source: "SHOP" },
    mine: true,
    ...o,
  };
}

function board(now: number): TaskSnapshot {
  const tasks = [
    task(now, "SHOP-212", "Checkout total is off by a cent", "s-progress", "in_progress", { priority: 3, labels: ["Bug"], description: "Carts with three or more discounted lines total one cent too much." }),
    task(now, "SHOP-215", "Dark mode in Settings", "s-progress", "in_progress", { parent: { key: "SHOP-200", title: "Appearance" } }),
    task(now, "SHOP-198", "Upgrade to React 19", "s-review", "in_review"),
    task(now, "SHOP-219", "Show delivery dates on the product page", "s-todo", "todo", { priority: 1 }),
    task(now, "SHOP-221", "Saved carts for signed-out shoppers", "s-todo", "todo", { assignees: [], mine: false }),
    task(now, "SHOP-224", "Search the board", "s-todo", "todo", { description: "Find any task from the phone: titles first." }),
    task(now, "SHOP-226", "Index task titles on the host", "s-progress", "in_progress", { description: "Build a title index on the host, so the phone asks it. Keep it fresh on every board sync." }),
    task(now, "SHOP-227", "Test a board of 500 tasks", "s-todo", "todo", { assignees: [], mine: false }),
    task(now, "SHOP-225", "Rank titles first", "s-done", "done"),
    task(now, "SHOP-190", "Faster search suggestions", "s-done", "done"),
  ];
  return {
    version: 1,
    syncedAt: now - 2 * MIN,
    from: "Demo Mac",
    boards: [BOARD],
    shownBoard: BOARD.id,
    tasks,
    boardData: { [BOARD.id]: { keys: tasks.map((t) => `${LINEAR} ${t.key}`) } },
    worktrees: [],
    repos: { storefront: "acme/storefront" },
    sourceProjects: { [`${LINEAR} SHOP`]: ["storefront"] },
    error: null,
    activity: {},
    attention: {},
    trackers: { github: { branch_template: "", max_length: 48, rules: DEFAULT_RULES }, linear: { branch_template: "{key}-{title}", max_length: 48, rules: DEFAULT_RULES } },
    link: { branch: true, pr: true, title: true },
  };
}

/** A shell prompt with the OSC 133 marks a moonlet shell reports (T3), so the Terminal tab's Blocks split it. */
export const SHELL_PROMPT = "\x1b]133;A\x07\x1b[32m~/storefront\x1b[0m ❯ \x1b]133;B\x07";

/** A finished command after its prompt. */
export const shellBlock = (command: string, output: string, exit: number) => `${SHELL_PROMPT}${command}\r\n\x1b]133;C\x07${output}\x1b]133;D;${exit}\x07`;

/** What a command typed in the demo prints. */
export const SHELL_REPLY = "Commands don't run in the demo. On your own Mac this is the session's shell.\r\n";

/** The permission the "needs input" session waits on. */
export const DEMO_ASK = "demo-ask-1";

export function demoWorld(now: number): Record<string, DemoHost> {
  const storefront = project("storefront", "storefront");
  const docs = project("docs-site", "docs-site");
  const pipeline = project("data-pipeline", "data-pipeline");

  const rounding = session(now, "fix-rounding", storefront, "Fix checkout total rounding", "shop-212-checkout-total", {
    terminals: [1, 2],
    task: { connection: LINEAR, key: "SHOP-212", url: "https://linear.app/acme/issue/SHOP-212" },
    created_at: now - 40 * MIN,
  });
  const dark = session(now, "dark-mode", storefront, "Add dark mode to settings", "shop-215-dark-mode", {
    terminals: [3],
    task: { connection: LINEAR, key: "SHOP-215", url: "https://linear.app/acme/issue/SHOP-215" },
    created_at: now - 25 * MIN,
  });
  const react = session(now, "react-19", storefront, "Upgrade to React 19", "shop-198-react-19", { terminals: [4], pr: 128, teammate: "demo-mira", created_at: now - 5 * 60 * MIN });
  const guide = session(now, "docs-guide", docs, "Write the returns guide", "returns-guide", { terminals: [5], workspace_id: "acme", created_at: now - 26 * 60 * MIN });
  const search = session(now, "search-api", storefront, "Search API", "shop-226-title-index", {
    terminals: [30],
    task: { connection: LINEAR, key: "SHOP-226", url: "https://linear.app/acme/issue/SHOP-226" },
    teammate: "demo-mira",
    channel: "demo-board-search",
    created_at: now - 15 * MIN,
  });
  const nightly = session(now, "nightly-import", pipeline, "Skip empty order exports", "skip-empty-exports", { terminals: [11], workspace_id: "data", created_at: now - 90 * MIN });

  const t0 = now - 6 * MIN;
  const roundingChat = chatState(
    [
      item(t0, "user", "The checkout total is a cent too high for some carts with discounts. Find out why and fix it, with a test."),
      item(t0 + 4_000, "assistant", "I'll look at how the total is worked out."),
      tool(t0 + 8_000, "Read", "src/checkout/total.ts", { file_path: "src/checkout/total.ts" }, "ok", "export function cartTotal(lines: Line[], taxRate: number) …"),
      tool(t0 + 12_000, "Grep", "round2 in src/", { pattern: "round2", path: "src" }, "ok", "src/checkout/total.ts:10\nsrc/checkout/total.ts:16"),
      item(t0 + 20_000, "assistant", "Found it: each line is rounded to cents before they are added up, so three lines of $0.335 come to $1.02 instead of $1.01. I'll sum in cents and round once."),
      tool(t0 + 40_000, "Edit", "src/checkout/total.ts", { file_path: "src/checkout/total.ts" }, "ok", null, ROUNDING_DIFF),
      tool(t0 + 60_000, "Edit", "src/checkout/total.test.ts", { file_path: "src/checkout/total.test.ts" }, "ok", null, ROUNDING_TEST),
      tool(t0 + 80_000, "Bash", "pnpm test src/checkout", { command: "pnpm test src/checkout", description: "Run the checkout tests" }, "running"),
    ],
    "working",
    [],
    { turn_started_at: t0 },
  );

  const d0 = now - 4 * MIN;
  const ask: PermissionAsk = {
    id: DEMO_ASK,
    tool: "Bash",
    summary: "pnpm add @radix-ui/react-switch",
    input: { command: "pnpm add @radix-ui/react-switch", description: "Add the switch component" },
    reason: "Add a dependency to package.json",
    can_always: true,
    asked_at: now - 2 * MIN,
  };
  const darkChat = chatState(
    [
      item(d0, "user", "Add a dark mode switch to Settings › Appearance (SHOP-215)."),
      item(d0 + 5_000, "assistant", "I'll add a Dark mode switch next to the font size, stored with the other settings."),
      tool(d0 + 15_000, "Read", "src/settings/Appearance.tsx", { file_path: "src/settings/Appearance.tsx" }, "ok", "export function Appearance() { …"),
      tool(d0 + 40_000, "Edit", "src/settings/Appearance.tsx", { file_path: "src/settings/Appearance.tsx" }, "ok", null, THEME_DIFF),
      item(d0 + 60_000, "assistant", "The switch needs `@radix-ui/react-switch`, which the project doesn't have yet. I'll add it."),
    ],
    "blocked",
    [ask],
    { turn_started_at: d0 },
  );

  const s0 = now - 12 * MIN;
  const searchChat = chatState(
    [
      item(s0, "user", "Index task titles on the host, so the phone can ask it (SHOP-226)."),
      item(s0 + 60_000, "assistant", "The index is a migration on the tasks table. I'll run it on staging before I open the PR."),
    ],
    "blocked",
    [
      {
        id: "demo-ask-migrate",
        tool: "Bash",
        summary: "pnpm db:migrate --env staging",
        input: { command: "pnpm db:migrate --env staging", description: "Run the migration on staging" },
        reason: "Adds a title index to the tasks table. About 40 s.",
        can_always: true,
        asked_at: now - 4 * MIN,
      },
    ],
    { turn_started_at: s0 },
  );
  const r0 = now - 3 * 60 * MIN;
  const reactChat = chatState(
    [
      item(r0, "user", "Upgrade the app to React 19 and open a PR."),
      item(r0 + 10_000, "assistant", "I'll bump the packages, then fix what changed: the root API and forwardRef."),
      tool(r0 + 30_000, "Edit", "package.json", { file_path: "package.json" }, "ok", null, REACT_PKG),
      tool(r0 + 50_000, "Edit", "src/main.tsx", { file_path: "src/main.tsx" }, "ok", null, REACT_ROOT),
      tool(r0 + 70_000, "Edit", "src/components/Field.tsx", { file_path: "src/components/Field.tsx" }, "ok", null, REACT_REF),
      tool(r0 + 90_000, "Bash", "pnpm test", { command: "pnpm test" }, "ok", "Test Files  42 passed (42)\n     Tests  318 passed (318)"),
      tool(r0 + 120_000, "Bash", "gh pr create --fill", { command: "gh pr create --fill" }, "ok", "https://github.com/acme/storefront/pull/128"),
      { ...item(r0 + 130_000, "assistant", "Done. React 19 is in, `ReactDOM.render` is now `createRoot`, and `Field` takes `ref` as a prop. All 318 tests pass. PR #128 is open."), turn: { started_at: r0, ended_at: r0 + 130_000 } },
    ],
    "done",
  );

  const g0 = now - 25 * 60 * MIN;
  const guideChat = chatState(
    [
      item(g0, "user", "Write a short guide to returns for the help centre."),
      { ...item(g0 + 60_000, "assistant", "The guide is in `docs/returns.md`: who can return what, the 30-day window, and how refunds are paid."), turn: { started_at: g0, ended_at: g0 + 60_000 } },
    ],
    "idle",
  );

  const n0 = now - 80 * MIN;
  const nightlyChat = chatState(
    [
      item(n0, "user", "The nightly import fails on days with no orders. Skip those days instead."),
      tool(n0 + 20_000, "Edit", "jobs/import.py", { file_path: "jobs/import.py" }, "ok", null, IMPORT_DIFF),
      { ...item(n0 + 40_000, "assistant", "An empty export now logs a warning and skips the day."), turn: { started_at: n0, ended_at: n0 + 40_000 } },
    ],
    "idle",
  );

  const pr: PullRequest = {
    number: 128,
    url: "https://github.com/acme/storefront/pull/128",
    state: "OPEN",
    title: "Upgrade to React 19",
    checks: [
      { name: "test", status: "completed", conclusion: "success", url: null },
      { name: "lint", status: "completed", conclusion: "success", url: null },
      { name: "build", status: "completed", conclusion: "success", url: null },
    ],
    review_decision: "APPROVED",
    draft: false,
    head_oid: "9f4c2e1",
  };
  const stack: PrStack = {
    number: 128,
    base: "main",
    position: 1,
    size: 2,
    prs: [
      { number: 128, title: "Upgrade to React 19", url: pr.url, state: "OPEN", draft: false, branch: "shop-198-react-19" },
      { number: 131, title: "Use the React 19 form actions in checkout", url: "https://github.com/acme/storefront/pull/131", state: "OPEN", draft: true, branch: "shop-198-form-actions" },
    ],
  };

  const jobs: Job[] = [
    {
      id: "job-test",
      session: rounding.id,
      command: "pnpm test src/checkout",
      state: { kind: "running", worker: "build-box" },
      started_at: now - 40_000,
      phases: [{ name: "copy", took_ms: 900 }, { name: "setup", took_ms: 4_100 }, { name: "run" }],
      timeline: [
        { at: now - 40_000, text: "Sent to build-box" },
        { at: now - 35_000, text: "Running" },
      ],
      worker: { name: "build-box", kind: "host", load: 2.1, cores: 16, slot: 1, slots: 4, rtt_ms: 12 },
      brought: [],
      outputs: [],
      leftovers: [],
      env: [],
      output_bytes: 312,
    },
    {
      id: "job-build",
      session: rounding.id,
      command: "pnpm build",
      state: { kind: "done", exit: 0 },
      started_at: now - 9 * MIN,
      ended_at: now - 8 * MIN,
      phases: [{ name: "copy", took_ms: 700 }, { name: "run", took_ms: 51_000 }, { name: "bring back", took_ms: 1_200 }],
      timeline: [
        { at: now - 9 * MIN, text: "Sent to build-box" },
        { at: now - 8 * MIN, text: "Done, exit 0" },
      ],
      worker: { name: "build-box", kind: "host", load: 1.4, cores: 16, slot: 2, slots: 4, rtt_ms: 12 },
      brought: [{ path: "dist", added: 14, removed: 14 }],
      outputs: [{ path: "dist", bytes: 812_000 }],
      leftovers: [],
      env: [],
      summary: "Built in 51 s",
      output_bytes: 1_204,
    },
  ];

  const ws = (id: string, name: string, color: Workspace["color"], sections: string[]): Workspace => ({ id, name, color, section_ids: sections, created_at: now - 30 * 24 * 60 * MIN });
  const section = (id: string, name: string, projects: string[]): Section => ({ id, name, project_ids: projects, view: { group_by: "project", sort_by: "recent", filter: [] }, created_at: now - 30 * 24 * 60 * MIN });

  const team = demoTeam(now, { react, rounding });
  const mac: DemoHost = {
    entry: entry(DEMO_MAC, "Demo Mac", DEMO_MAC, null),
    workspaces: [ws("personal", "Personal", "clay", ["shop"]), ws("acme", "Acme", "blue", ["acme-docs"])],
    sections: [section("shop", "Shop", ["storefront"]), section("acme-docs", "Docs", ["docs-site"])],
    projects: [storefront, docs],
    sessions: [rounding, dark, react, guide, search],
    ...team,
    wiki: { personal: demoWiki(now) },
    wikiCopies: { personal: demoWikiCopies(now) },
    wikiBadNames: { personal: ["team/Launch Plan.md"] },
    channels: demoChannels(now, { mira: "demo-mira", quinn: "demo-quinn" }, [storefront.id]),
    terminals: [
      ...team.terminals,
      terminal(now, 1, rounding, { agent_state: "working", agent_message: "Running pnpm test src/checkout", last_output_at: now - 5_000 }),
      terminal(now, 2, rounding, { kind: "shell", title: "zsh", command: ["/bin/zsh"], agent: undefined, chat: undefined, agent_state: "idle", prompt: true }),
      terminal(now, 3, dark, { agent_state: "blocked", agent_message: "Wants to run pnpm add @radix-ui/react-switch" }),
      terminal(now, 4, react, { agent_state: "done", last_output_at: now - 2 * 60 * MIN }),
      terminal(now, 30, search, { agent_state: "blocked", agent_message: "Wants to run pnpm db:migrate --env staging" }),
      terminal(now, 5, guide, { agent_state: "idle", last_output_at: now - 24 * 60 * MIN }),
    ],
    chats: { 1: roundingChat, 3: darkChat, 4: reactChat, 5: guideChat, 30: searchChat, ...team.chats },
    files: {
      [rounding.id]: [
        { path: "src/checkout/total.ts", status: "modified", staged: false, diff: ROUNDING_DIFF },
        { path: "src/checkout/total.test.ts", status: "modified", staged: false, diff: ROUNDING_TEST },
      ],
      [dark.id]: [{ path: "src/settings/Appearance.tsx", status: "modified", staged: false, diff: THEME_DIFF }],
      [react.id]: [
        { path: "package.json", status: "modified", staged: true, diff: REACT_PKG },
        { path: "src/main.tsx", status: "modified", staged: true, diff: REACT_ROOT },
        { path: "src/components/Field.tsx", status: "modified", staged: true, diff: REACT_REF },
      ],
      [guide.id]: [],
      [search.id]: [],
    },
    commits: {
      [react.id]: [
        { sha: "9f4c2e1", subject: "Use ref as a prop in Field", author: "Claude", time: now - 2 * 60 * MIN },
        { sha: "3b81d07", subject: "Move to createRoot", author: "Claude", time: now - 2 * 60 * MIN - 60_000 },
        { sha: "a0c6f52", subject: "Upgrade react and react-dom to 19", author: "Claude", time: now - 2 * 60 * MIN - 120_000 },
      ],
    },
    prs: { [react.id]: pr },
    stacks: { [react.id]: stack },
    jobs,
    screens: {
      2:
        shellBlock("git status --short", " M src/checkout/total.test.ts\r\n M src/checkout/total.ts\r\n", 0) +
        shellBlock("pnpm test src/checkout", " ✓ src/checkout/total.test.ts (6 tests) 41ms\r\n\r\n Test Files  1 passed (1)\r\n      Tests  6 passed (6)\r\n", 0) +
        SHELL_PROMPT,
    },
    tasks: { personal: board(now) },
  };

  const box: DemoHost = {
    entry: entry(DEMO_BOX, "build-box", DEMO_MAC, "Demo Mac"),
    workspaces: [ws("data", "Data", "violet", ["pipelines"])],
    sections: [section("pipelines", "Pipelines", ["data-pipeline"])],
    projects: [pipeline],
    sessions: [nightly],
    terminals: [terminal(now, 11, nightly, { agent_state: "idle", last_output_at: now - 70 * MIN })],
    chats: { 11: nightlyChat },
    files: { [nightly.id]: [{ path: "jobs/import.py", status: "modified", staged: false, diff: IMPORT_DIFF }] },
    commits: {},
    prs: {},
    stacks: {},
    jobs: [],
    screens: {},
    tasks: {},
    team: [],
    boardAsks: [],
    teamAsks: [],
    memory: {},
    wiki: {},
    wikiCopies: {},
    wikiBadNames: {},
    channels: noChannels(),
  };

  return { [DEMO_MAC]: mac, [DEMO_BOX]: box };
}
