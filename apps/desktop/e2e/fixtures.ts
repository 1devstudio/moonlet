// Scratch world for the e2e tests (X12): a MOONLET_HOME, a git repo, a daemon
// that can never start a real agent, and helpers the specs share.

import { execFileSync } from "node:child_process";
import { chmodSync, existsSync, mkdirSync, mkdtempSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { connect } from "node:net";
import { tmpdir } from "node:os";
import { $, browser, expect } from "@wdio/globals";
import type { ChainablePromiseElement } from "webdriverio";
import { dirname, join } from "node:path";
import { fileURLToPath } from "node:url";

const here = dirname(fileURLToPath(import.meta.url));
export const BIN_DIR = join(here, "..", "..", "..", "target", "e2e", "debug");
export const APP = join(BIN_DIR, "moonlet-app");

/** The executable of the app in front on macOS, as `lsappinfo` reports it. */
export function frontApp(): string {
  const asn = execFileSync("lsappinfo", ["front"], { encoding: "utf8" }).trim();
  const info = execFileSync("lsappinfo", ["info", asn], { encoding: "utf8" });
  return /executable path="([^"]*)"/.exec(info)?.[1] ?? "";
}

export const PROJECT = "e2e-repo";
export const SESSION = "Fix checkout button";

/** The config the specs start from: comments to keep, no run command. */
export const CONFIG = `# storefront scripts

setup = "echo setting-up"   # install deps

[agents]
# fake agent for testing
fake = "sh -c 'echo fake-agent-ready; sleep 600'"
`;

export interface World {
  root: string;
  home: string;
  repo: string;
  /** Environment for moonletd, moonlet and the app. */
  env: Record<string, string>;
}

/** The mock tracker server's port for this world: fixed per scratch root, so the app and the specs agree. */
export function trackerPort(root: string): number {
  let h = 0;
  for (const c of root) h = (h * 31 + c.charCodeAt(0)) >>> 0;
  return 40_000 + (h % 20_000);
}

/** The world created by the launcher, shared with workers through env. */
export function world(): World {
  const root = process.env.MOONLET_E2E_ROOT;
  if (!root) throw new Error("MOONLET_E2E_ROOT is not set; run the specs through wdio.conf.ts");
  return makeWorld(root);
}

function makeWorld(root: string): World {
  const home = join(root, "moonlet-home");
  const fakeBin = join(root, "bin");
  return {
    root,
    home,
    repo: join(root, PROJECT),
    env: {
      // A clean environment: no user rc files, no real agent on PATH.
      HOME: join(root, "home"),
      USER: process.env.USER ?? "",
      TMPDIR: process.env.TMPDIR ?? tmpdir(),
      LANG: "en_US.UTF-8",
      // zsh, as on a stock Mac, so shells get the integration (T3, T8).
      SHELL: "/bin/zsh",
      PATH: `${fakeBin}:/usr/bin:/bin:/usr/sbin:/sbin`,
      MOONLET_HOME: home,
      MOONLET_BIN_DIR: BIN_DIR,
      // The harness's own requests come as the app (X75): a daemon started
      // with this takes a Node that sends its app credential for the app.
      // `moonlet rpc` reaches only what the CLI does (A6).
      MOONLET_TEST_APP_EXE: process.execPath,
      MOONLET_E2E_ROOT: root,
      // Phones (X39) reach the scratch daemon on loopback, not Tailscale.
      MOONLET_MOBILE_ADDRS: "127.0.0.1",
      // Daemons never ask the real `tailscale` (X39): there is none here.
      MOONLET_TAILSCALE: join(root, "no-tailscale"),
      // Remotes are local folders; an origin that names github.com (X44) never reaches the network.
      GIT_ALLOW_PROTOCOL: "file",
      // Linear, Jira and ClickUp go to a mock server the specs start (X44; e2e builds only).
      MOONLET_TRACKER_BASE: `http://127.0.0.1:${trackerPort(root)}`,
      // Cloud machines (X63) are scratch daemons made by the fake provider, steered by files there.
      MOONLET_CLOUD_FAKE: join(root, "cloud-fake"),
      // The team check every second, not 15 s: it indexes the wiki's pages
      // (X142 5f), so a page a spec writes is listed with its title at once.
      MOONLET_TEST_TEAM_WATCH_MS: "1000",
      // Team sync (X127) is locked, as in a release build, but for `pnpm e2e:team-sync`.
      ...(process.env.MOONLET_TEST_TEAM_SYNC && { MOONLET_TEST_TEAM_SYNC: process.env.MOONLET_TEST_TEAM_SYNC }),
      // Delete in the Files tab (X98) moves here, not to the user's own Trash.
      MOONLET_TRASH_DIR: join(root, "trash"),
      // Download as HTML (X99) saves here, with no save dialog.
      MOONLET_DOWNLOAD_DIR: join(root, "downloads"),
    },
  };
}

/** Creates the scratch dirs, the repo and a running daemon with a project
 *  and one session. */
export function setUp(): World {
  const w = makeWorld(mkdtempSync(join(tmpdir(), "moonlet-e2e-")));
  try {
    seed(w);
  } catch (e) {
    // A half-built world (a daemon running, a temp dir) is not left behind.
    // The seed error stays the one thrown; a teardown error is added to its message.
    try {
      tearDown(w);
    } catch (t) {
      const also = `and the teardown failed too: ${t instanceof Error ? t.message : String(t)}`;
      if (e instanceof Error) e.message += `; ${also}`;
      else throw new Error(`${String(e)}; ${also}`, { cause: e });
    }
    throw e;
  }
  return w;
}

function seed(w: World) {
  mkdirSync(w.home, { recursive: true });
  mkdirSync(w.env.HOME, { recursive: true });
  mkdirSync(w.env.MOONLET_TRASH_DIR, { recursive: true });
  mkdirSync(w.env.MOONLET_DOWNLOAD_DIR, { recursive: true });
  // If anything ever resolves a real agent, it gets this instead.
  const fakeBin = join(w.root, "bin");
  mkdirSync(fakeBin);
  for (const name of ["claude", "codex"]) {
    const p = join(fakeBin, name);
    writeFileSync(p, `#!/bin/sh\necho "e2e: real ${name} is blocked" >&2\nexit 1\n`);
    chmodSync(p, 0o755);
  }
  // moonletd gives terminals and agents the PATH of a login shell (SHELL is
  // zsh here), not its own, so the fakes must come first there too. Each
  // zsh startup file sets it again: /etc/zprofile's path_helper reorders
  // PATH after .zshenv.
  const fakeFirst = `PATH="${fakeBin}:$PATH"; export PATH\n`;
  for (const rc of [".profile", ".zshenv", ".zprofile", ".zshrc"]) writeFileSync(join(w.env.HOME, rc), fakeFirst);
  mkdirSync(join(w.repo, ".moonlet"), { recursive: true });
  writeFileSync(join(w.repo, ".moonlet", "config.toml"), CONFIG);
  writeFileSync(join(w.repo, "README.md"), "e2e\n");
  const git = (...args: string[]) => execFileSync("git", args, { cwd: w.repo, env: w.env, stdio: "pipe" });
  git("init", "-q", "-b", "main");
  git("add", "-A");
  git("-c", "user.email=e2e@moonlet.test", "-c", "user.name=e2e", "commit", "-qm", "init");

  // Any free port, so a run never collides with another daemon's (X39).
  writeFileSync(join(w.home, "mobile.json"), '{ "port": 0 }\n');
  execFileSync(join(BIN_DIR, "moonletd"), ["start"], { env: w.env, stdio: "pipe" });
  const project = rpc<{ id: string }>(w, "project.add", { path: w.repo });
  rpc(w, "session.create", { project_id: project.id, name: SESSION, agent: "none" });
  takeBaseline(w);
}

export function tearDown(w: World) {
  // `daemon.shutdown` is answered at once and the daemon stops a moment later;
  // a shell it started may still write (a history file) after that. The world
  // goes only once the daemon and everything it started have exited, or it is
  // left in place with an error that names what still runs. Only looked at by
  // pid and start time, never signalled.
  const table = () => {
    const rows = new Map<number, { ppid: number; started: string }>();
    for (const line of execFileSync("ps", ["-axo", "pid=,ppid=,lstart="], { encoding: "utf8" }).split("\n")) {
      const m = /^\s*(\d+)\s+(\d+)\s+(.+?)\s*$/.exec(line);
      if (m) rows.set(Number(m[1]), { ppid: Number(m[2]), started: m[3] });
    }
    return rows;
  };
  const logPath = join(w.home, "logs", "moonletd.log");
  let daemon = 0;
  try {
    daemon = Number(readFileSync(join(w.home, "run", "moonletd.pid"), "utf8").trim()) || 0;
  } catch {
    // No daemon was started, or it is gone.
  }
  // The daemon and what it started, before it stops: their pids reparent to launchd after.
  const mine = new Map<number, string>();
  if (daemon > 0) {
    const rows = table();
    if (rows.has(daemon)) {
      mine.set(daemon, rows.get(daemon)!.started);
      for (let grew = true; grew; ) {
        grew = false;
        for (const [pid, row] of rows) {
          if (!mine.has(pid) && mine.has(row.ppid)) {
            mine.set(pid, row.started);
            grew = true;
          }
        }
      }
    }
  }
  try {
    rpc(w, "daemon.shutdown", {});
  } catch {
    // Already gone.
  }
  const running = () => {
    const rows = table();
    return [...mine].filter(([pid, started]) => rows.get(pid)?.started === started).map(([pid]) => pid);
  };
  const deadline = Date.now() + 10_000;
  let left = running();
  while (left.length > 0 && Date.now() < deadline) {
    Atomics.wait(new Int32Array(new SharedArrayBuffer(4)), 0, 0, 100);
    left = running();
  }
  if (left.length > 0) {
    const what = left.map((pid) => {
      try {
        return `${pid} ${execFileSync("ps", ["-p", String(pid), "-o", "command="], { encoding: "utf8" }).trim()}`;
      } catch {
        return String(pid);
      }
    });
    throw new Error(`scratch daemon ${daemon} (log ${logPath}): still running 10 s after daemon.shutdown: ${what.join("; ")}; ${w.root} was left in place`);
  }
  rmSync(w.root, { recursive: true, force: true });
}

export function rpc<T = unknown>(w: World, method: string, params: object): T {
  const out = execFileSync(process.execPath, ["-e", APP_RPC, daemonSock(w), appTokenOf(w.home), String(protocolOf(w.env)), method, JSON.stringify(params)], {
    env: w.env,
    stdio: "pipe",
  });
  return JSON.parse(out.toString() || "null") as T;
}

/** The app credential (X75) the daemon of `home` (its `MOONLET_HOME`) wrote. */
export const appTokenOf = (home: string) => readFileSync(join(home, "run", "app-token"), "utf8").trim();

const protocols = new Map<string, number>();
/** The protocol of the daemon `env` points `moonletd status` at. */
function protocolOf(env: NodeJS.ProcessEnv): number {
  const key = env.MOONLET_SOCK ?? env.MOONLET_HOME ?? "";
  if (!protocols.has(key)) protocols.set(key, (JSON.parse(execFileSync(join(BIN_DIR, "moonletd"), ["status"], { env }).toString()) as { protocol: number }).protocol);
  return protocols.get(key)!;
}

/** One request as this Mac's app, run by a Node child so `rpc` stays
 *  synchronous: argv is the socket, the app credential, the protocol, the
 *  method and its JSON params. Prints the result's JSON; an error goes to
 *  stderr and exits 1. */
const APP_RPC = `
const [sock, token, protocol, method, params] = process.argv.slice(1);
const frame = (m) => { const j = Buffer.from(JSON.stringify(m)); const h = Buffer.alloc(5); h.writeUInt32BE(j.length + 1, 0); h.writeUInt8(1, 4); return Buffer.concat([h, j]); };
const s = require("node:net").connect(sock, () => s.write(Buffer.concat([
  frame({ t: "hello", protocol: Number(protocol), client: "moonlet-app", app_token: token }),
  frame({ t: "request", id: 1, method, params: JSON.parse(params) }),
])));
let buf = Buffer.alloc(0);
let done = false;
s.on("data", (d) => {
  buf = Buffer.concat([buf, d]);
  while (buf.length >= 4 && buf.length >= 4 + buf.readUInt32BE(0)) {
    const len = buf.readUInt32BE(0);
    const msg = buf[4] === 1 ? JSON.parse(buf.subarray(5, 4 + len).toString()) : null;
    buf = buf.subarray(4 + len);
    if (msg?.t === "response" && msg.id === 1) {
      done = true;
      s.destroy();
      // Exit once the output has drained: a pipe on macOS is written asynchronously.
      if (msg.error) process.stderr.write(msg.error.code + ": " + msg.error.message + "\\n", () => process.exit(1));
      else process.stdout.write(JSON.stringify(msg.result ?? null), () => process.exit(0));
      return;
    }
  }
});
s.on("error", (e) => { process.stderr.write(String(e) + "\\n"); process.exit(1); });
s.on("close", () => { if (!done) { process.stderr.write("the daemon closed the connection\\n"); process.exit(1); } });
`;

/** The workspaces and sections on the app's daemon. A spec that links it
 * with another daemon takes one first, as the members of an account share
 * their workspaces (X68) and the daemon keeps them across specs. */
export function accountSnapshot(w: World): { workspaces: string[]; sections: string[] } {
  const ids = (method: string) => rpc<{ id: string }[]>(w, method, {}).map((x) => x.id);
  return { workspaces: ids("workspace.list"), sections: ids("section.list") };
}

/** Removes the workspaces and sections the app's daemon got since `before`,
 * once it is no longer linked, so the next spec sees only its own. */
export function restoreAccount(w: World, before: { workspaces: string[]; sections: string[] }): string[] {
  const refused: string[] = [];
  // One that cannot go (a section with live sessions, say) stays, and the
  // rest still go: a cleanup never fails the spec it follows.
  const tryRpc = (method: string, id: string) => {
    try {
      rpc(w, method, { id });
    } catch (e) {
      refused.push(`${method} ${id}: ${e}`);
      console.warn(`restoreAccount: ${method} ${id}: ${e}`);
    }
  };
  for (const s of rpc<{ id: string }[]>(w, "section.list", {})) if (!before.sections.includes(s.id)) tryRpc("section.delete", s.id);
  for (const ws of rpc<{ id: string }[]>(w, "workspace.list", {})) if (!before.workspaces.includes(ws.id)) tryRpc("workspace.delete", ws.id);
  return refused;
}

/** The app's daemon as `setUp` left it: what every spec file starts from. */
interface Baseline {
  workspaces: string[];
  sections: string[];
  /** The sections of each workspace, by its id. */
  sectionsOf: Record<string, string[]>;
  projects: string[];
  /** Each session's saved tabs (`session.update`'s layout), by id. */
  layouts: Record<string, unknown>;
  defaults: Record<string, string>;
  linked: boolean;
}

const baselineFile = (w: World) => join(w.root, "baseline.json");
const readBaseline = (w: World) => JSON.parse(readFileSync(baselineFile(w), "utf8")) as Baseline;

const sectionsOf = (w: World) => Object.fromEntries(rpc<{ id: string; section_ids: string[] }[]>(w, "workspace.list", {}).map((x) => [x.id, x.section_ids]));

function takeBaseline(w: World) {
  const baseline: Baseline = {
    ...accountSnapshot(w),
    sectionsOf: sectionsOf(w),
    projects: rpc<{ id: string }[]>(w, "project.list", {}).map((p) => p.id),
    layouts: Object.fromEntries(rpc<{ id: string; layout?: unknown }[]>(w, "session.list", {}).map((s) => [s.id, s.layout ?? null])),
    defaults: rpc<Record<string, string>>(w, "claude.defaults", {}),
    linked: rpc<{ central: unknown }>(w, "link.get", {}).central != null,
  };
  writeFileSync(baselineFile(w), JSON.stringify(baseline));
}

/** Puts the world back as `setUp` left it: what every spec file starts from
 *  (wdio.conf.ts), so a spec that failed midway leaves nothing for the next.
 *  It throws when it cannot. The app's page is gone while the daemon and the
 *  window's saved state are put back, as the app saves both again on its
 *  own: a session's tabs 600 ms after it loads them, its state whenever it
 *  changes. */
export async function resetWorld(w: World) {
  await leaveApp();
  resetToBaseline(w);
  await browser.execute((keys: Record<string, string>) => {
    for (const k of Object.keys(localStorage)) if (k.startsWith("moonlet.")) localStorage.removeItem(k);
    for (const [k, v] of Object.entries(keys)) localStorage.setItem(k, v);
  }, WINDOW_STATE);
  await openApp();
}

/** The window's saved state at the start of every spec file: the app's own
 *  defaults, written out. localStorage outlives a run, so what an earlier
 *  run left there is no baseline. Every other `moonlet.*` key is unset. */
const WINDOW_STATE: Record<string, string> = {
  "moonlet.ui": JSON.stringify({
    selected: null,
    sidebarWidth: 280,
    rightWidth: 380,
    rightOpen: true,
    sidebarOpen: true,
    rightTab: "files",
    collapsed: {},
    changesView: "tree",
    workspace: null,
    lastSession: {},
    mode: {},
  }),
  "moonlet.settings": JSON.stringify({
    term: { fontFamily: '"JetBrains Mono", "SF Mono", Menlo, Monaco, monospace', fontSize: 13, optionIsMeta: true, allowOsc52: false, classicPrompt: false, webgl: true },
    notifyWhenFocused: false,
    defaultMode: "manual",
    sounds: { blocked: "Glass", done: "Hero", error: "Basso" },
    toolCalls: "collapsed",
    shortcuts: {},
    planApproveMode: "auto",
    editorTheme: "dark-plus",
    autoUpdateCheck: true,
  }),
};

/** Navigates the window and waits until the page at `url` is the one there.
 *  The driver does not wait for the load, so the old page may still answer.
 *  `getUrl` asks in one call; `execute` takes two, and waits 30 s for its
 *  answer when the page changes between them. */
async function goTo(url: string) {
  await browser.url(url);
  await browser.waitUntil(async () => (await browser.getUrl()) === url, { timeout: 30_000, timeoutMsg: `the window did not load ${url}` });
}

/** Removes the hosts a spec added to the app (Settings > Hosts). The app keeps
 *  them itself, not its daemon, and one left there keeps the next spec from
 *  pairing a host of the same name. It throws when one stays. */
async function removeHosts() {
  const left = await browser.executeAsync((done: (left: string[]) => void) => {
    const { invoke } = (window as unknown as { __TAURI__: { core: { invoke<T>(cmd: string, args?: object): Promise<T> } } }).__TAURI__.core;
    const added = async () => (await invoke<{ id: string }[]>("host_list")).map((h) => h.id).filter((id) => id !== "local");
    void (async () => {
      const refused: string[] = [];
      for (const id of await added()) await invoke("host_remove", { id }).catch((e) => refused.push(`${id}: ${e?.message ?? e}`));
      const still = await added();
      done(still.length ? [...still, ...refused] : []);
    })().catch((e) => done([String(e?.message ?? e)]));
  });
  if (left.length) throw new Error(`the reset could not remove the hosts an earlier spec added: ${left.join(", ")}`);
}

/** Leaves the app for a page of its origin that runs no script, its style
 *  sheet: localStorage is the app's there, and no app is left to write. A
 *  reset that failed has left the window there already. */
async function leaveApp() {
  if (new URL(await browser.getUrl()).pathname.endsWith(".css")) return;
  await $('link[rel="stylesheet"]').waitForExist({ timeout: 30_000 });
  await removeHosts();
  await goTo(await browser.execute(() => document.querySelector<HTMLLinkElement>('link[rel="stylesheet"]')!.href));
}

/** Loads the app again, from `leaveApp`'s page, until it shows its workspace. */
async function openApp() {
  await goTo(await browser.execute(() => new URL("/", location.href).href));
  await $('button[aria-label^="Switch workspace, current: "]').waitForExist({ timeout: 30_000 });
}

/** Puts the app's daemon back as `setUp` left it: no link to another daemon,
 *  no session, project, section or workspace added since, the first
 *  sessions' tabs and the defaults of a new session as they were. It throws
 *  when something added since is still there. An added session is archived
 *  and its worktree kept, and removing a project deletes none of its files.
 *  No file under the world's home is touched either: the team wiki
 *  (team-wiki.e2e.ts) lives there, in the first workspace, which the
 *  baseline keeps. A default set since the start cannot be unset over the
 *  socket, so it is only reported. Nor can an approval of a project's heavy
 *  commands, or a host that was once a member of the account: a spec that
 *  approves has a project of its own (jobs.e2e.ts), and one that reads the
 *  hosts finds its row by what it is (routing.e2e.ts). */
export function resetToBaseline(w: World) {
  const baseline = readBaseline(w);
  // One that cannot go does not keep the rest: what is left is checked below.
  const refused: string[] = [];
  const attempt = (method: string, params: { id: string; remove_worktree?: boolean }) => {
    try {
      rpc(w, method, params);
    } catch (e) {
      refused.push(`${method} ${params.id}: ${e}`);
    }
  };
  const addedSessions = () => rpc<{ id: string; archived?: boolean }[]>(w, "session.list", {}).filter((s) => !s.archived && !(s.id in baseline.layouts));
  const addedProjects = () => rpc<{ id: string }[]>(w, "project.list", {}).filter((p) => !baseline.projects.includes(p.id));
  if (!baseline.linked && rpc<{ central: unknown }>(w, "link.get", {}).central != null) rpc(w, "link.set", { central: null });
  // The sessions first: a project with a live one cannot be removed, nor its
  // section and workspace.
  for (const s of addedSessions()) attempt("session.archive", { id: s.id, remove_worktree: false });
  for (const p of addedProjects()) attempt("project.remove", { id: p.id });
  // A first section a spec moved into a workspace it made goes home, as a
  // workspace with a section in it cannot be deleted.
  const held = sectionsOf(w);
  for (const [home, ids] of Object.entries(baseline.sectionsOf)) {
    for (const id of ids) if (!held[home]?.includes(id) && Object.values(held).some((x) => x.includes(id))) rpc(w, "section.move", { id, workspace_id: home });
  }
  refused.push(...restoreAccount(w, baseline));
  // A Mac or phone a spec paired: none was paired at the start (seed).
  const devices = unpairDevices(w);
  const account = accountSnapshot(w);
  const left = [
    ...devices.left,
    ...addedSessions().map((s) => `session ${s.id}`),
    ...addedProjects().map((p) => `project ${p.id}`),
    ...account.sections.filter((id) => !baseline.sections.includes(id)).map((id) => `section ${id}`),
    ...account.workspaces.filter((id) => !baseline.workspaces.includes(id)).map((id) => `workspace ${id}`),
  ];
  refused.push(...devices.refused);
  if (left.length) throw new Error(`the reset could not remove what an earlier spec added: ${left.join(", ")}\n${refused.join("\n")}`);
  // A tab a spec left open (a job's output, say) is saved with its session
  // and opens again in the next spec's window. Back to the tabs the session
  // had, or to none: the app adds the session's live terminals itself.
  for (const s of rpc<{ id: string; layout?: unknown }[]>(w, "session.list", {})) {
    if (!(s.id in baseline.layouts)) continue;
    const layout = baseline.layouts[s.id] ?? { tabs: [], active: null, focused: null };
    if (JSON.stringify(s.layout ?? null) !== JSON.stringify(baseline.layouts[s.id])) rpc(w, "session.update", { id: s.id, layout });
  }
  const now = rpc<Record<string, string>>(w, "claude.defaults", {});
  const back = Object.fromEntries(Object.entries(baseline.defaults).filter(([k, v]) => now[k] !== v));
  if (Object.keys(back).length) rpc(w, "claude.set_defaults", back);
  const stuck = Object.keys(now).filter((k) => !(k in baseline.defaults));
  if (stuck.length) console.warn(`resetToBaseline: the default ${stuck.join(", ")} of a new session was set since the start and stays`);
}

/** Removes the devices paired with the app's daemon that `which` picks (all by
 *  default), as Settings does: a Mac paired once stays listed as an offline
 *  host after its daemon stops (the wiki's sync line counts it, X142). A cloud
 *  machine's device is not listed here; cloud-workers removes its machines.
 *  `left` is what is still paired after, `refused` why one did not go. */
export function unpairDevices(w: World, which: (d: { id: string; name: string }) => boolean = () => true): { left: string[]; refused: string[] } {
  type Device = { id: string; name: string };
  const paired = () => rpc<{ devices: Device[] }>(w, "mobile.status", {}).devices.filter(which);
  const refused: string[] = [];
  for (const d of paired()) {
    // Removing a Mac also removes the worker links it asked for.
    if (!paired().some((x) => x.id === d.id)) continue;
    try {
      rpc(w, "mobile.revoke", { id: d.id });
    } catch (e) {
      refused.push(`mobile.revoke ${d.name} (${d.id}): ${e}`);
    }
  }
  return { left: paired().map((d) => `paired device ${d.name} (${d.id})`), refused };
}

/** One JSON frame of the daemon's protocol: `[u32 len][u8 kind 1][json]`. */
export function jsonFrame(msg: object): Buffer {
  const json = Buffer.from(JSON.stringify(msg));
  const head = Buffer.alloc(5);
  head.writeUInt32BE(json.length + 1, 0);
  head.writeUInt8(1, 4);
  return Buffer.concat([head, json]);
}

/** One request to a second scratch daemon over its socket `sock`, as that
 *  Mac's app: with the daemon's own app credential (X75), `appToken` or
 *  else the one in `<env's MOONLET_HOME>/run/app-token`. `env` points
 *  `moonletd status` at that daemon. The daemon takes it for the app only
 *  when it was started with `MOONLET_TEST_APP_EXE` naming this Node, as
 *  the world's environment does, the seam the daemon's own tests use; a
 *  local client that proves nothing reaches only what the CLI does (A6). */
export function socketRpc<T>(sock: string, env: NodeJS.ProcessEnv, method: string, params: object = {}, appToken?: string): Promise<T> {
  if (appToken === undefined && env.MOONLET_HOME) appToken = appTokenOf(env.MOONLET_HOME);
  const protocol = protocolOf(env);
  const hello = appToken ? { t: "hello", protocol, client: "moonlet-app", app_token: appToken } : { t: "hello", protocol, client: "e2e" };
  return new Promise((resolve, reject) => {
    const s = connect(sock, () => s.write(Buffer.concat([jsonFrame(hello), jsonFrame({ t: "request", id: 1, method, params })])));
    let buf = Buffer.alloc(0);
    s.on("data", (d) => {
      buf = Buffer.concat([buf, d]);
      while (buf.length >= 4 && buf.length >= 4 + buf.readUInt32BE(0)) {
        const len = buf.readUInt32BE(0);
        const msg = buf[4] === 1 ? JSON.parse(buf.subarray(5, 4 + len).toString()) : null;
        buf = buf.subarray(4 + len);
        if (msg?.t === "response" && msg.id === 1) {
          s.destroy();
          if (msg.error) reject(new Error(msg.error.message));
          else resolve(msg.result as T);
        }
      }
    });
    s.on("error", reject);
  });
}

/** The scratch daemon's socket, where moonlet places it (`paths::default_socket_path`). */
export function daemonSock(w: World): string {
  const path = join(w.home, "run", "moonletd.sock");
  if (path.length < 100) return path;
  // A long home falls back to a short per-user directory, by an FNV-1a hash of the home.
  let hash = 0xcbf29ce484222325n;
  for (const b of Buffer.from(w.home)) hash = BigInt.asUintN(64, (hash ^ BigInt(b)) * 0x100000001b3n);
  return `/tmp/moonlet-${process.getuid!()}-${(hash & 0xffffffffn).toString(16).padStart(8, "0")}/moonletd.sock`;
}

export const projectId = (w: World) => rpc<{ id: string; name: string }[]>(w, "project.list", {}).find((p) => p.name === PROJECT)!.id;

/** Puts `text` on disk and, when it parses, tells the app through a no-op
 *  save (which emits `projects.changed`), so the Run button refetches. */
export function resetConfig(w: World, text: string) {
  writeConfig(w, text);
  const id = projectId(w);
  const file = rpc<{ version: string; config: object; error?: string | null }>(w, "project.config_file", { id });
  if (file.error) return;
  try {
    rpc(w, "project.set_config", { id, version: file.version, config: file.config });
  } catch {
    // A config the daemon rejects (a test of validation) is left as written.
  }
}

export const configPath = (w: World) => join(w.repo, ".moonlet", "config.toml");

/** Types into the input that matches `xpath` once it is usable. The
 *  embedded driver's `isEnabled` and `setValue` ignore a disabled
 *  `<fieldset>` around an input, so text typed while a form is still
 *  loading would be replaced when it finishes. `:disabled` does account for
 *  the fieldset. Typing works like the driver's: the native value setter
 *  plus an `input` event, which React listens for. */
/** Right-clicks the element at `xpath`: the embedded driver has no right
 * click, so it gets a `contextmenu` event near its top left. */
export async function rightClick(xpath: string) {
  await browser.execute((xp: string) => {
    const el = document.evaluate(xp, document, null, XPathResult.FIRST_ORDERED_NODE_TYPE, null).singleNodeValue as HTMLElement;
    const r = el.getBoundingClientRect();
    el.dispatchEvent(new MouseEvent("contextmenu", { bubbles: true, cancelable: true, clientX: r.left + 20, clientY: r.top + 10 }));
  }, xpath);
}

/** Presses the left button on the element at `xpath` and lets go: true when
 * the press starts a window drag. Tauri's drag script claims such a press by
 * calling preventDefault() on its mousedown. No click follows, as none
 * follows a press that drags the window. */
export async function pressDrags(xpath: string) {
  return (await browser.execute((xp: string) => {
    const el = document.evaluate(xp, document, null, XPathResult.FIRST_ORDERED_NODE_TYPE, null).singleNodeValue as HTMLElement | null;
    if (!el) throw new Error(`no element at ${xp}`);
    const r = el.getBoundingClientRect();
    const at = { bubbles: true, cancelable: true, composed: true, button: 0, detail: 1, clientX: r.left + r.width / 2, clientY: r.top + r.height / 2 };
    el.dispatchEvent(new PointerEvent("pointerdown", { ...at, pointerType: "mouse", isPrimary: true }));
    const claimed = !el.dispatchEvent(new MouseEvent("mousedown", at));
    el.dispatchEvent(new PointerEvent("pointerup", { ...at, pointerType: "mouse", isPrimary: true }));
    el.dispatchEvent(new MouseEvent("mouseup", at));
    return claimed;
  }, xpath)) as boolean;
}

export async function fill(xpath: string, text: string) {
  await browser.waitUntil(
    () =>
      browser.execute(
        (xp: string, value: string) => {
          const el = document.evaluate(xp, document, null, XPathResult.FIRST_ORDERED_NODE_TYPE, null).singleNodeValue as HTMLInputElement | HTMLTextAreaElement | null;
          if (!el || el.matches(":disabled")) return false;
          const proto = el instanceof HTMLTextAreaElement ? HTMLTextAreaElement.prototype : HTMLInputElement.prototype;
          el.focus();
          Object.getOwnPropertyDescriptor(proto, "value")!.set!.call(el, value);
          el.dispatchEvent(new InputEvent("input", { bubbles: true, inputType: "insertText", data: value }));
          return true;
        },
        xpath,
        text,
      ),
    { timeoutMsg: `no enabled input for ${xpath}` },
  );
}
/** Picks `value` in the `<select>` that matches `xpath`, the way `fill`
 *  types: the native value setter plus a `change` event for React. */
export async function choose(xpath: string, value: string) {
  await browser.waitUntil(
    () =>
      browser.execute(
        (xp: string, v: string) => {
          const el = document.evaluate(xp, document, null, XPathResult.FIRST_ORDERED_NODE_TYPE, null).singleNodeValue as HTMLSelectElement | null;
          if (!el || el.matches(":disabled")) return false;
          Object.getOwnPropertyDescriptor(HTMLSelectElement.prototype, "value")!.set!.call(el, v);
          el.dispatchEvent(new Event("change", { bubbles: true }));
          return true;
        },
        xpath,
        value,
      ),
    { timeoutMsg: `no enabled select for ${xpath}` },
  );
}
/** Moves the pointer onto `el`. The embedded driver's `moveTo` raises no
 *  mouse events, so this dispatches the `mouseover` React builds
 *  `onMouseEnter` from. */
export async function hover(el: ChainablePromiseElement) {
  const target = await el.getElement();
  await browser.execute((e) => {
    e.dispatchEvent(new MouseEvent("mouseover", { bubbles: true, relatedTarget: document.body }));
  }, target);
}
export const readConfig = (w: World) => readFileSync(configPath(w), "utf8");
export const writeConfig = (w: World, text: string) => writeFileSync(configPath(w), text);

// ---------------------------------------------------------------- selectors

/** An XPath string literal for any text (handles both quote kinds). */
const lit = (s: string) => (!s.includes('"') ? `"${s}"` : !s.includes("'") ? `'${s}'` : `concat("${s.replace(/"/g, `", '"', "`)}")`);

export const sel = {
  /** A button by its visible text (ignoring nested hints such as ⌘↵). */
  button: (text: string) => `//button[starts-with(normalize-space(), ${lit(text)})]`,
  text: (text: string) => `//*[normalize-space()=${lit(text)}]`,
  /** The confirm modal (X23), by its title. */
  confirm: (title: string) => `//div[@role="dialog"][@aria-modal="true"][@aria-label=${lit(title)}]`,
  /** A button in the open confirm modal, by its visible text. */
  confirmButton: (text: string) => `//div[@role="dialog"][@aria-modal="true"]//button[normalize-space()=${lit(text)}]`,
  sessionRow: (name: string) => `//div[@role="button"][.//span[normalize-space()=${lit(name)}]]`,
  /** The row's needs-input icon, found by its label (X119). */
  needsInput: (name: string) => `//div[@role="button"][.//span[normalize-space()=${lit(name)}]]//span[@aria-label="needs input"]`,
  /** The settings page (X43). */
  settings: '[role="region"][aria-label="Settings"]',
  /** An entry of the settings nav, by its label; `current` only while its page is open. */
  navEntry: (label: string, current = false) => `//nav[@aria-label="Settings"]//button${current ? '[@aria-current="page"]' : ""}[span[normalize-space()=${lit(label)}]]`,
  /** A field on the settings page, by the text of its <label for>. */
  settingsField: (label: string) => `//*[@aria-label="Settings"]//*[@id=//label[normalize-space()=${lit(label)}]/@for]`,
  /** A button on the settings page, by its visible text (ignoring hints such as ⌘↵). */
  settingsButton: (text: string) => `//*[@aria-label="Settings"]//button[starts-with(normalize-space(), ${lit(text)})]`,
  /** A switch on the settings page, by the text of the row that labels it. */
  settingsSwitch: (label: string) => `//*[@aria-label="Settings"]//button[@role="switch"][@aria-labelledby=//*[normalize-space()=${lit(label)}]/@id]`,
  /** An option of a radio group (segmented control or list) on the settings page. */
  settingsOption: (group: string, option: string) =>
    `//*[@aria-label="Settings"]//*[@role="radiogroup"][@aria-labelledby=//*[normalize-space()=${lit(group)}]/@id]//button[@role="radio"][starts-with(normalize-space(), ${lit(option)})]`,
};

/** A design canvas's page menu: its trigger, which names the page shown. */
export const pageButton = () => $('//button[@aria-label="Page"]');

/** A page (or Overview) in the canvas's open page menu. */
export const pageItem = (name: string) => $(`//div[@data-menu-panel]//button[.//span[normalize-space()=${lit(name)}]]`);

/** Shows a page (or Overview) of the design canvas from its page menu, once the menu lists it. */
export async function showPage(name: string) {
  await pageButton().click();
  await pageItem(name).waitForExist();
  await pageItem(name).click();
}

/** Opens the settings page (X43) from the sidebar's gear, at `page` in its nav. */
export async function openSettings(page: string) {
  await $('button[title="Settings (⌘,)"]').click();
  await expect($(sel.settings)).toBeDisplayed();
  await $(sel.navEntry(page)).click();
  await expect($(sel.navEntry(page, true))).toBeExisting();
}

export async function closeSettings() {
  await $('button[title="Close settings (Esc)"]').click();
  await expect($(sel.settings)).not.toBeExisting();
}

/** The shell input editor (T6). */
export const commandInput = '//textarea[@placeholder="Type a command…"]';

/** Types `command` into the input editor and presses Enter there. Right
 *  after a terminal opens, typed text does not always reach React, so it is
 *  typed again until the editor's mirror layer (just before the textarea)
 *  shows it. Enter goes to the editor itself, since a new terminal can take
 *  focus back from it. */
export async function run(command: string) {
  const shown = () =>
    browser.execute(
      (xp: string, c: string) => {
        const el = document.evaluate(xp, document, null, XPathResult.FIRST_ORDERED_NODE_TYPE, null).singleNodeValue as Element | null;
        return el?.previousElementSibling?.textContent?.startsWith(c) ?? false;
      },
      commandInput,
      command,
    );
  await browser.waitUntil(
    async () => {
      await fill(commandInput, command);
      await browser.pause(300);
      return shown();
    },
    { timeout: 15_000, timeoutMsg: `the editor never showed ${command}` },
  );
  await browser.execute((xp: string) => {
    const el = document.evaluate(xp, document, null, XPathResult.FIRST_ORDERED_NODE_TYPE, null).singleNodeValue;
    el?.dispatchEvent(new KeyboardEvent("keydown", { key: "Enter", bubbles: true }));
  }, commandInput);
}

/** The names a screen reader is given by `aria-label` inside the element at
 *  XPath `root`. ARIA 1.2 does not allow naming some roles, so a label on
 *  them is dropped: a `<p>` (paragraph), a `<span>` or `<div>` with no role
 *  (generic) and the like give no name. */
export async function labelNamesIn(root: string): Promise<string[]> {
  return browser.execute((xp: string) => {
    const NOT_NAMED = ["caption", "code", "deletion", "emphasis", "generic", "insertion", "mark", "none", "paragraph", "presentation", "strong", "subscript", "superscript", "suggestion", "term", "time"];
    const IMPLICIT: Record<string, string> = { p: "paragraph", span: "generic", div: "generic", b: "generic", i: "generic", code: "code", em: "emphasis", strong: "strong", del: "deletion", ins: "insertion", sub: "subscript", sup: "superscript", time: "time", mark: "mark" };
    const top = document.evaluate(xp, document, null, XPathResult.FIRST_ORDERED_NODE_TYPE, null).singleNodeValue as Element | null;
    if (!top) return [];
    return [...top.querySelectorAll("[aria-label]")]
      .filter((el) => el.getAttribute("aria-hidden") !== "true" && !el.closest('[aria-hidden="true"]'))
      .filter((el) => !NOT_NAMED.includes(el.getAttribute("role")?.trim().split(/\s+/)[0] ?? IMPLICIT[el.localName] ?? ""))
      .map((el) => el.getAttribute("aria-label") ?? "");
  }, root);
}

/** Starts a pairing on the scratch daemon at `sock` as its app does, and
 *  resolves with the `moonlet://pair?…` link (X75). `moonletd pair` run from
 *  wdio has no login or sshd above it, so the daemon refuses it. The daemon
 *  takes this Node for its app when `env` keeps the world's
 *  `MOONLET_TEST_APP_EXE`, as `{ ...w.env, … }` does. The pairing lives in the
 *  daemon until a device uses it or it runs out. */
export async function pairingLink(sock: string, env: NodeJS.ProcessEnv): Promise<string> {
  return (await socketRpc<{ url: string }>(sock, env, "mobile.pair_start", { kind: "desktop" })).url;
}

/** One step a running sync reported (X64). */
export interface SyncStep {
  step: string;
  summary: string | null;
}

/** The steps a design system's running sync has reported, as the daemon lists them (X64). */
export function systemSteps(w: World, slug: string): SyncStep[] {
  const workspace = rpc<{ id: string }[]>(w, "workspace.list", {})[0].id;
  const list = rpc<{ slug: string; steps: SyncStep[] }[]>(w, "design.systems", { workspace });
  return list.find((s) => s.slug === slug)?.steps ?? [];
}

/** What terminal `id`'s agent is doing, as the daemon lists it: "idle", "working", "blocked", "done" or "error"; null when there is no such terminal. */
export function agentState(w: World, id: number): string | null {
  return rpc<{ id: number; agent_state: string }[]>(w, "terminal.list", {}).find((t) => t.id === id)?.agent_state ?? null;
}
