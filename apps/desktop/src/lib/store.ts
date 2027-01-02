// App state. Daemons own the truth (projects, sessions, terminals); this store
// mirrors it per host from RPCs and events, plus UI-only state.

import type { ArtifactChip } from "./artifactStore";
import { useMemo } from "react";
import { create } from "zustand";
import type { RowStyle } from "./sessionRows";
import { clampSidebarWidth } from "./sidebar";
import { clampDesignChatWidth } from "./designCanvas";
import { clampTaskDetailWidth } from "./tasksView";
import { autoArchivedNow, keptOnOriginNote } from "./autoArchive";
import { autoFixNotices } from "./autoFix";
import { getCurrentWindow } from "@tauri-apps/api/window";
import { isPermissionGranted, requestPermission, sendNotification } from "@tauri-apps/plugin-notification";
import { check, type Update } from "@tauri-apps/plugin-updater";
import { relaunch } from "@tauri-apps/plugin-process";
import { afterCheck, afterDownloadEvent, checkError, scheduleUpdateChecks, type CheckOutcome, type UpdateState } from "./updater";
import { afterCloneDone, rememberCloneParent, runsAfterProgress, type CloneRuns } from "./addProject";
import { afterClaudeCheck, afterClaudeUpdateExit, afterClaudeUpdateLine, closeClaudeBanner, recheckClaudeOnReconnect, type ClaudeUpdateState, type ClaudeVersions, type ClaudeUpdateRun } from "./claudeUpdate";
import { DaemonError, hostsApi, onDaemonEvent, onHostStatus, rpc, subscribeHost, type DaemonEvent } from "./daemon";
import { claudeHosts, recheckHostClaudeOnReconnect } from "./hostClaude";
import { checkHostClaude, hostClaudeEvent, useHostClaude } from "./hostClaudeStore";
import { type Layout, emptyLayout, parseLayout, reconcile, removeSession, tabOf } from "./layout";
import {
  type AccountInfo,
  type AgentState,
  type Attention,
  type BasePull,
  type BasePulled,
  type BaseStatus,
  EV,
  type FsChanged,
  type GitSettings,
  type DaemonInfo,
  type GitStatus,
  type HostInfo,
  M,
  type Project,
  type KnownPr,
  type PullRequest,
  type TerminalInfo,
  type Session,
  type ProfileAccount,
  type ProfileInfo,
  type Section,
  type Workspace,
} from "./protocol";
import { sanitize } from "./sanitize";
import { designHost } from "./designCopies";
import { DEFAULT_MODE } from "./agents";
import { DEFAULT_SOUNDS, type SoundSettings } from "./sounds";
import { DoneBursts, agentPlace, alertFor, alertsLikeASession, type BannerSettings } from "./alerts";
import { type ToolCallView, forgetChat, onChatItem, onChatState, reloadChats } from "./chat";
import { afterFetch, autoPulls, elsewhereToast, fetchDue, justMerged, projectsToFetch, pullToast, sameProjectElsewhere, type ElsewhereOutcome, type ElsewherePull, type FetchInfo } from "./baseSync";
import { gitSettingsOf } from "./gitSettings";
import { type StartWith, modeToHandOver, startWith } from "./claudeDefaults";
import { type GitCheck, gitCheckDue } from "./gitPoll";
import { avatarUrl } from "./projectAvatar";
import type { Archiving } from "./archiveLoader";
import type { PendingConfirm } from "./confirm";
import type { SessionPick } from "./sessionPick";
import type { TaskStart } from "./tasks";
import type { BuildDesign } from "./buildIt";
import type { TaskRequestEvent } from "./tasksRelay";
import { spawnedNotices } from "./spawned";
import { continueFailed, copyEntries, copyView } from "./centralCopies";
import { parseCopyHost } from "./copyHost";
import { currentWorkspace, isShown, lastSessionKey, restoreTarget, sharedNotice, switcherRows, workspaceMembers, wsKey, type HostWorkspaces, type WorkspaceRef } from "./workspaces";
import { focusThrottle, knownPrs, latestPerKey, needsPrPoll, prLinkedBehindUs } from "./prPoll";
import type { ChatItem, ChatState, ClaudeDefaults, CloneDone, CloneProgress, ProjectIdentity, ReadRequest } from "./protocol";
import { readWaits, type ReadQueue } from "./terminalRead";
import type { Shortcuts } from "./runActions";
import type { SettingsRoute } from "./settingsPage";
import { readStored, writeStored } from "./storage";
import { disposeEntry, findEntry, reattachHost, setTermSettings, type TermSettings, defaultTermSettings } from "./terminals";

/** Right panel tabs, in order (X24 added Plan, X42 Agents, X46 Task for a linked session, X65 Design for a session with a design, X83 Processes while chosen). */
export const RIGHT_TABS = ["task", "plan", "agents", "jobs", "files", "changes", "review", "design", "processes"] as const;
export type RightTab = (typeof RIGHT_TABS)[number];

export interface Selection {
  host: string;
  session: string;
}

export interface OpenFile {
  host: string;
  path: string;
  line?: number;
}

export interface Settings {
  term: TermSettings;
  notifyWhenFocused: boolean;
  /** Permission mode a new Claude session starts in (X7). */
  defaultMode: string;
  /** This app has read the account's defaults once, and so has handed its
   * own mode over if the account wanted one (X122). */
  modeHandedOver?: boolean;
  /** Sound per attention event, "" for off (X10). */
  sounds: SoundSettings;
  /** Desktop notification per attention event; a missing one is on (X47). */
  banners?: Partial<BannerSettings>;
  /** Every sound off, from the bell in the sidebar footer (X47). */
  muted?: boolean;
  /** Runs of tool calls folded into one row, or one row per call (X14). */
  toolCalls: ToolCallView;
  /** Custom keyboard shortcuts from the Run action modal (X19). */
  shortcuts: Shortcuts;
  /** Mode an approved plan switches to, `auto` or `acceptEdits` (X24). */
  planApproveMode: string;
  /** Shiki theme of the editor and diffs (X26). */
  editorTheme: string;
  /** Look for a new moonlet release at launch and every hour (X35). */
  autoUpdateCheck: boolean;
  /** How session rows show their task: A, a number column, or B, task lines (X48). */
  sessionRows?: RowStyle;
  /** The Claude Code release the user said Later to (X36). */
  claudeUpdateDismissed?: string | null;
  /** Desktop notification when a file differs between machines; on unless false (X60). */
  syncBanner?: boolean;
  /** The user's custom design canvas sizes, `WxH`, newest first; none when missing (X65). */
  designViewports?: string[];
  /** Accounts this Mac was told it shares (X68), so it is told once. */
  sharedNotices?: string[];
}

export { parseSesKey, sesKey } from "./sesKey";
import { sesKey } from "./sesKey";
export const termKey = (host: string, id: number) => `${host}:${id}`;
import { hostPath } from "./hostPath";
export { hostPath };
export const projKey = (host: string, id: string) => `${host}/${id}`;

/** A project's base branch against origin, for the sidebar's pull chip (X13). */
export interface BaseSync extends FetchInfo {
  status: BaseStatus | null;
  pulling: boolean;
}

const SETTINGS_KEY = "settings";
const UI_KEY = "ui";

function loadJson<T>(key: string, fallback: T): T {
  try {
    const raw = readStored(key);
    const v = raw ? { ...fallback, ...JSON.parse(raw) } : fallback;
    // Defaults from older versions (wider review panel).
    if (v && typeof v === "object" && (v as { rightWidth?: number }).rightWidth === 520) (v as { rightWidth: number }).rightWidth = 380;
    if (v && typeof v === "object" && (v as { sidebarWidth?: number }).sidebarWidth === 264) (v as { sidebarWidth: number }).sidebarWidth = 280;
    // A width saved before the sidebar's minimum went up (X32).
    if (key === UI_KEY && typeof (v as { sidebarWidth?: unknown }).sidebarWidth === "number") (v as { sidebarWidth: number }).sidebarWidth = clampSidebarWidth((v as { sidebarWidth: number }).sidebarWidth);
    if (key === UI_KEY && typeof (v as { designChatWidth?: unknown }).designChatWidth === "number") (v as { designChatWidth: number }).designChatWidth = clampDesignChatWidth((v as { designChatWidth: number }).designChatWidth);
    if (key === UI_KEY && typeof (v as { taskDetailWidth?: unknown }).taskDetailWidth === "number") (v as { taskDetailWidth: number }).taskDetailWidth = clampTaskDetailWidth((v as { taskDetailWidth: number }).taskDetailWidth, Infinity);
    // Tasks mode from older versions, a flag per workspace (X45).
    if (v && typeof v === "object" && "tasksMode" in v) {
      const old = v as { tasksMode?: Record<string, boolean>; mode?: Record<string, string> };
      if (!Object.keys(old.mode ?? {}).length) old.mode = Object.fromEntries(Object.entries(old.tasksMode ?? {}).flatMap(([k, on]) => (on ? [[k, "tasks"]] : [])));
      delete old.tasksMode;
    }
    // Tabs from older versions.
    if (v && typeof v === "object" && "rightTab" in v && !(RIGHT_TABS as readonly string[]).includes((v as { rightTab: string }).rightTab)) {
      (v as { rightTab: string }).rightTab = "files";
    }
    return v;
  } catch {
    return fallback;
  }
}

function saveJson(key: string, v: unknown) {
  try {
    writeStored(key, JSON.stringify(v));
  } catch {
    /* storage unavailable */
  }
}

interface UiPersist {
  selected: Selection | null;
  sidebarWidth: number;
  rightWidth: number;
  /** The design chat's width (X65). */
  designChatWidth: number;
  /** The task detail's width in Tasks mode (X45). */
  taskDetailWidth: number;
  rightOpen: boolean;
  sidebarOpen: boolean;
  rightTab: RightTab;
  collapsed: Record<string, boolean>;
  /** The Changes tab's layout (X28). */
  changesView: "tree" | "list";
  /** The workspace the sidebar shows (X32). */
  workspace: WorkspaceRef | null;
  /** The session last open in each workspace (`host/workspaceId`). */
  lastSession: Record<string, string>;
  /** Each workspace's (`host/workspaceId`) sidebar mode; Sessions when absent (X45, X65). */
  mode: Record<string, AppMode>;
}

export type AppMode = "sessions" | "tasks" | "design";

const uiDefaults: UiPersist = {
  selected: null,
  sidebarWidth: 280,
  rightWidth: 380,
  designChatWidth: 360,
  taskDetailWidth: 360,
  rightOpen: true,
  sidebarOpen: true,
  rightTab: "files",
  collapsed: {},
  changesView: "tree",
  workspace: null,
  lastSession: {},
  mode: {},
};

/** In-app card when an agent in the open workspace finishes or needs input. */
export interface AgentCard {
  host: string;
  terminal: number;
  session: string;
  agent: string | null;
  state: AgentState;
  message: string;
  workedMs: number | null;
  at: number;
}

export interface Toast {
  id: number;
  kind: "info" | "error";
  text: string;
  action?: { label: string; run: () => void };
  /** A second action, after `action`. */
  secondAction?: { label: string; run: () => void };
  /** Runs when the user closes the toast with its ✕, not on an action. */
  onClose?: () => void;
}

interface State extends UiPersist {
  hosts: Record<string, HostInfo>;
  projects: Record<string, Project[]>;
  sessions: Record<string, Session[]>;
  /** Workspaces per host (X32). */
  workspaces: Record<string, Workspace[]>;
  /** The account each host shares (X68); a host that says none is its own. */
  accounts: Record<string, AccountInfo>;
  /** Sections (sets of projects) per host, in no particular order: a
   * workspace's `section_ids` orders its own. */
  sections: Record<string, Section[]>;
  /** Claude profiles per host (X33). */
  profiles: Record<string, ProfileInfo[]>;
  /** Who the default profile (`~/.claude`) is signed in as, per host. */
  defaultAccounts: Record<string, ProfileAccount | null>;
  /** Pull request per session (`sesKey`), when known. */
  prs: Record<string, PullRequest | null>;
  /** Base branch against origin per project (`projKey`). */
  base: Record<string, BaseSync>;
  /** GitHub owner avatar per project (`projKey`), or null without a GitHub origin (X15). */
  avatars: Record<string, string | null>;
  /** Git settings per host (X55); `null` when its daemon is too old for them. */
  gitSettings: Record<string, GitSettings | null>;
  /** What a new Claude session starts with, from this Mac's account (X122):
   * undefined until read, null for a daemon from before. */
  claudeDefaults?: ClaudeDefaults | null;
  terminals: Record<string, Record<number, TerminalInfo>>;
  layouts: Record<string, Layout>;
  git: Record<string, GitStatus | undefined>;
  /** Sessions that need attention and have not been looked at. */
  unread: Record<string, AgentState>;
  /** Text waiting for a structured agent's composer (`termKey`), such as a
   * command block sent from a shell (T8). */
  agentDrafts: Record<string, string>;
  fsVersion: Record<string, number>;
  /** Files with unsaved edits in an editor tab (`host|path`, X26). */
  dirtyFiles: Record<string, true>;
  showHistory: boolean;
  /** The sidebar lists the workspace's artifacts, and the main area shows the one open (X114). */
  showArtifacts: boolean;
  dialog:
    | null
    | {
        kind: "new-session";
        host?: string;
        project?: string;
        workspace?: string;
        /** Starting from a task (X46). */
        task?: TaskStart;
        /** Adopting a worktree without a session, with its branch (X46). */
        worktree?: { path: string; branch: string };
        /** Building a workspace design (X65 Build it). */
        design?: BuildDesign;
        /** Starting from an artifact (X114). */
        artifact?: ArtifactChip;
      }
    /** `clone`: the `<host>/<id>` of the clone the dialog shows (X59). */
    | { kind: "add-project"; host?: string; section?: string; clone?: string }
    /** Get a project the host lacks into `section` (X70); `clone` as for add-project. */
    | { kind: "get-project"; host: string; section: string; identity: ProjectIdentity; name: string; clone?: string }
    | { kind: "new-section" }
    | { kind: "new-workspace" }
    /** Hire a teammate into a workspace (X127). */
    | { kind: "hire"; host: string; workspace: string; role?: string }
    /** New channel in a workspace (X146). */
    | { kind: "new-channel"; host: string; workspace: string }
    | { kind: "close-channel"; host: string; id: string }
    /** Add a routine to a teammate, or edit one (X132). */
    | { kind: "routine"; host: string; teammate: string; routine?: string }
    /** A file of a teammate's memory (X133). */
    | { kind: "memory"; host: string; teammate: string; path: string }
    /** New design system (X64), in a workspace. */
    | { kind: "new-design-system"; host: string; workspace: string }
    /** New design (X65). */
    | { kind: "new-design"; host: string; workspace: string }
    | { kind: "create-pr" }
    /** Link a session to a task (X46). */
    | { kind: "link-task"; host: string; session: string }
    /** New label on a session, and Edit labels (X130). */
    | { kind: "new-label"; host: string; session: string }
    | { kind: "edit-labels" }
    /** Add a board, or a board's settings when `board` is given (X50). */
    | { kind: "add-board"; host: string; workspace: string; board?: string; connection?: string; build?: "repo" }
    | { kind: "palette" }
    /** Open file… (X96): a file of the session at `root`, by name. */
    | { kind: "open-file"; host: string; session: string; root: string }
    | { kind: "commit" }
    /** A file that differs between the central host and this Mac, side by side (X60). */
    | { kind: "sync-compare"; host: string; session: string; path: string }
    /** A routed command's leftover against the session's version (X62). */
    | { kind: "job-compare"; host: string; session: string; path: string; folder: string };
  /** The open confirm modal, above any dialog (X23). */
  confirm: PendingConfirm | null;
  /** The settings page over the window, when open (X43). */
  settingsPage: SettingsRoute | null;
  /** Agents' requests to read a terminal, waiting for the user (X31). */
  reads: ReadQueue;
  /** Sessions per host whose terminal reads need no answer (X31). */
  readGrants: Record<string, string[]>;
  settings: Settings;
  toasts: Toast[];
  /** A new moonlet release and how far its install got (X35). */
  update: UpdateState;
  updateChecking: boolean;
  /** Why the last check the user asked for, or the last install, failed. */
  updateError: string | null;
  /** This app's version, for Settings and the "up to date" toast. */
  appVersion: string | null;
  /** The sidebar banner about a newer Claude Code (X36). */
  claudeUpdate: ClaudeUpdateState;
  /** Clones from Add project, by `<host>/<id>` (X59). */
  clones: CloneRuns;
  /** The installed Claude Code and npm's newest, from the last check. */
  claudeVersions: ClaudeVersions;
  claudeChecking: boolean;
  lastAttention: { host: string; session: number; at: number } | null;
  /** When each agent session last started working (for "worked for 7s"). */
  workingSince: Record<string, number>;
  card: AgentCard | null;
  /** The subagent the Agents tab shows in detail, `agentKey` (X42). */
  agentDetail: string | null;
  /** The job the Jobs tab shows in detail (X62). */
  jobDetail: string | null;
  /** Per chat (`termKey`): the latest agent start when × hid the strip (X42). */
  stripDismissed: Record<string, number>;
  /** Sessions (`sesKey`) whose sidebar row plays the archive loader (X21). */
  archiving: Record<string, Archiving>;
  /** The sessions picked in the sidebar with ⌘- and ⇧-click (X106). */
  pick: SessionPick;
}

// One store per page, even when Vite hot-reloads this module: a fresh copy
// would be empty and never wired to daemon events.
const g = globalThis as { __moonletStore?: ReturnType<typeof makeStore>; __moonletStarted?: boolean; __moonletOnEvent?: (e: DaemonEvent) => void };
function makeStore() {
  return create<State>(() => ({
  ...loadJson(UI_KEY, uiDefaults),
  hosts: {},
  projects: {},
  sessions: {},
  terminals: {},
  workspaces: {},
  accounts: {},
  sections: {},
  profiles: {},
  defaultAccounts: {},
  prs: {},
  base: {},
  avatars: {},
  gitSettings: {},
  layouts: {},
  git: {},
  unread: {},
  agentDrafts: {},
  fsVersion: {},
  dirtyFiles: {},
  showHistory: false,
  showArtifacts: false,
  dialog: null,
  confirm: null,
  settingsPage: null,
  reads: {},
  readGrants: {},
  settings: loadJson<Settings>(SETTINGS_KEY, { term: defaultTermSettings, notifyWhenFocused: false, defaultMode: DEFAULT_MODE, sounds: DEFAULT_SOUNDS, toolCalls: "collapsed", shortcuts: {}, planApproveMode: "auto", editorTheme: "dark-plus", autoUpdateCheck: true }),
  toasts: [],
  update: { phase: "idle" },
  updateChecking: false,
  updateError: null,
  appVersion: null,
  claudeUpdate: { phase: "idle" },
  clones: {},
  claudeVersions: { installed: null, latest: null },
  claudeChecking: false,
  lastAttention: null,
  workingSince: {},
  card: null,
  agentDetail: null,
  jobDetail: null,
  stripDismissed: {},
  archiving: {},
  pick: { keys: [], anchor: null },
  }));
}
export const useStore = (g.__moonletStore ??= makeStore());

const set = useStore.setState;

const get = useStore.getState;

useStore.subscribe((s, prev) => {
  if (
    s.selected !== prev.selected ||
    s.sidebarWidth !== prev.sidebarWidth ||
    s.rightWidth !== prev.rightWidth ||
    s.designChatWidth !== prev.designChatWidth ||
    s.taskDetailWidth !== prev.taskDetailWidth ||
    s.rightOpen !== prev.rightOpen ||
    s.sidebarOpen !== prev.sidebarOpen ||
    s.rightTab !== prev.rightTab ||
    s.collapsed !== prev.collapsed ||
    s.changesView !== prev.changesView ||
    s.workspace !== prev.workspace ||
    s.lastSession !== prev.lastSession ||
    s.mode !== prev.mode
  ) {
    const { selected, sidebarWidth, rightWidth, designChatWidth, taskDetailWidth, rightOpen, sidebarOpen, rightTab, collapsed, changesView, workspace, lastSession, mode } = s;
    saveJson(UI_KEY, { selected, sidebarWidth, rightWidth, designChatWidth, taskDetailWidth, rightOpen, sidebarOpen, rightTab, collapsed, changesView, workspace, lastSession, mode });
  }
  if (s.settings !== prev.settings) {
    saveJson(SETTINGS_KEY, s.settings);
    setTermSettings(s.settings.term);
  }
});

let toastId = 0;
/** Shows a toast. It closes on its own after a few seconds, unless it is
 * `sticky`: then it stays until the user dismisses it or runs its action. */
/** Shows a toast, gone after a few seconds unless `sticky`; gives its id,
 * for `dismissToast`. */
export function toast(
  text: string,
  kind: Toast["kind"] = "info",
  action?: Toast["action"],
  opts: { sticky?: boolean; secondAction?: Toast["secondAction"]; onClose?: Toast["onClose"] } = {},
): number {
  const id = ++toastId;
  set((s) => ({ toasts: [...s.toasts, { id, kind, text, action, secondAction: opts.secondAction, onClose: opts.onClose }] }));
  if (!opts.sticky) setTimeout(() => dismissToast(id), action ? 10_000 : kind === "error" ? 7000 : 3500);
  return id;
}

export function dismissToast(id: number) {
  set((s) => ({ toasts: s.toasts.filter((t) => t.id !== id) }));
}

export function errorToast(e: unknown) {
  toast(errorMessage(e), "error");
}

// ---------------------------------------------------------------- updates (X35)

/** The update the last check found. It holds a Rust-side resource, so a
 *  replaced one is closed. */
let foundUpdate: Update | null = null;

/** Set when the user asks while a check runs: that check reports to them. */
let reportCheck = false;

/** An error as the user reads it: an `Error`'s message, a Tauri command's `{ message }`, else the value. */
export const errorMessage = (e: unknown) => (e instanceof Error ? e.message : typeof (e as { message?: unknown })?.message === "string" ? (e as { message: string }).message : String(e));

/** Asks the updater endpoint for a newer release. `afterCheck` decides what
 *  the user sees. */
export async function checkForUpdates({ manual = false } = {}) {
  if (get().updateChecking) {
    if (manual) reportCheck = true;
    return;
  }
  reportCheck = manual;
  set({ updateChecking: true });
  let found: Update | null = null;
  let outcome: CheckOutcome;
  try {
    found = await check();
    outcome = { found: found?.version ?? null };
  } catch (e) {
    console.warn("update check failed", e);
    outcome = { error: checkError(errorMessage(e)) };
  }
  const prev = get().update;
  const { state, notice, error } = afterCheck(prev, outcome, { manual: reportCheck, running: get().appVersion });
  reportCheck = false;
  if (state === prev) {
    void found?.close();
  } else {
    if (foundUpdate && foundUpdate !== found) void foundUpdate.close();
    foundUpdate = found;
  }
  set({ update: state, updateError: error, updateChecking: false });
  if (notice) toast(notice.text, notice.kind, notice.install ? { label: "Install", run: () => void installUpdate() } : undefined);
}

/** Downloads the found update, verifies its signature and installs it. The
 *  app runs it after a restart. */
export async function installUpdate() {
  const u = foundUpdate;
  const prev = get().update;
  if (!u || prev.phase !== "available") return;
  // Busy from the click on, so a check meanwhile keeps this update.
  set({ update: { phase: "downloading", version: u.version, received: 0, total: null }, updateError: null });
  try {
    await u.downloadAndInstall((e) => set((s) => ({ update: afterDownloadEvent(s.update, e) })));
    set({ update: { phase: "ready", version: u.version } });
  } catch (e) {
    set({ update: prev, updateError: errorMessage(e) });
    errorToast(e);
  }
}

/** Relaunches into the installed version. Sessions live in the daemon, which
 *  the new app upgrades on connect (S3). */
export function restartToUpdate() {
  void relaunch().catch(errorToast);
}

/** What the update button's action (see `updateButton`) does. */
export const updateActions = { install: () => void installUpdate(), restart: restartToUpdate };

// ---------------------------------------------------------------- Claude Code updates (X36)

/** Claude Code is checked and updated on this machine's daemon only. */
const LOCAL = "local";

const claudeVersion = () => rpc<{ version: string | null; updating: boolean }>(LOCAL, M.claudeVersion);

/** Counts updates started or finished, so a check that began before one
 *  does not put back the version from before it. */
let claudeRuns = 0;
/** Another check was asked for while one ran. */
let claudeCheckAgain = false;

/** Compares the installed Claude Code with npm's newest. A side that cannot
 *  be read is unknown, which shows no banner: being offline is not an error. */
export async function checkClaudeVersion(): Promise<void> {
  // A check asked for during another one (the daemon came back while npm
  // answered) runs once that one is done, so its answer is the last word.
  if (get().claudeChecking) {
    claudeCheckAgain = true;
    return;
  }
  set({ claudeChecking: true });
  claudeCheckAgain = false;
  const runs = claudeRuns;
  const unknown = (what: string) => (e: unknown) => {
    console.warn(`${what} failed`, e);
    return null;
  };
  const [local, latest] = await Promise.all([claudeVersion().catch(unknown("claude --version")), hostsApi.claudeLatest().catch(unknown("Claude Code release check"))]);
  if (runs !== claudeRuns) {
    set({ claudeChecking: false });
  } else {
    const versions = { installed: local?.version ?? null, latest, unasked: local === null };
    const check = { ...versions, updating: local?.updating ?? false };
    set((s) => ({ claudeChecking: false, claudeVersions: versions, claudeUpdate: afterClaudeCheck(s.claudeUpdate, check, s.settings.claudeUpdateDismissed ?? null) }));
  }
  if (claudeCheckAgain) return checkClaudeVersion();
}

/** Runs `claude update`; its lines move the banner's steps as they come. */
export async function updateClaude() {
  const { installed, latest } = get().claudeVersions;
  if (!installed || !latest || get().claudeUpdate.phase === "updating") return;
  claudeRuns++;
  set({ claudeUpdate: { phase: "updating", installed, latest, step: "check" } });
  let run: ClaudeUpdateRun;
  try {
    run = await rpc<{ ok: boolean; output: string }>(LOCAL, M.claudeUpdate);
  } catch (e) {
    run = { error: errorMessage(e) };
  }
  await finishClaudeUpdate(run);
}

/** Ends the banner's run, from this window's request or from the daemon's
 *  `claude.update_done`, whichever comes first, and reads the version now
 *  installed. */
async function finishClaudeUpdate(run: ClaudeUpdateRun) {
  const { state, dismiss } = afterClaudeUpdateExit(get().claudeUpdate, run);
  // Already ended here, or another window ran it: catch up with its result.
  if (state === get().claudeUpdate) return void checkClaudeVersion();
  claudeRuns++;
  set({ claudeUpdate: state });
  if (dismiss) updateSettings({ claudeUpdateDismissed: dismiss });
  const now = await claudeVersion().catch(() => null);
  if (now?.version) set((s) => ({ claudeVersions: { ...s.claudeVersions, installed: now.version, unasked: false } }));
}

/** Asks every connected remote host which Claude Code it runs (X109). */
export function checkRemoteClaude() {
  for (const h of claudeHosts(Object.values(get().hosts))) void checkHostClaude(h.id);
}

/** Later hides the announced release until a newer one is out; the close
 *  button only hides the banner. */
export function closeClaudeUpdate(how: "later" | "close") {
  const { state, dismiss } = closeClaudeBanner(get().claudeUpdate, how);
  if (dismiss) updateSettings({ claudeUpdateDismissed: dismiss });
  set({ claudeUpdate: state });
}

// ---------------------------------------------------------------- selectors

export function selectedSession(s: State = get()): Session | undefined {
  if (!s.selected) return undefined;
  return s.sessions[s.selected.host]?.find((w) => w.id === s.selected!.session);
}

/** A host's terminals by session, in id order, built once per terminals
 *  object: every sidebar row asks for its own on every state change, and a
 *  scan of every terminal each time froze the app at start. */
const terminalsBySession = new WeakMap<Record<number, TerminalInfo>, Map<string, TerminalInfo[]>>();
const NO_TERMINALS: readonly TerminalInfo[] = Object.freeze([]);

/** A session's terminals in id order. While the host's terminals are
 *  unchanged, every call gives the same list, so it is read only. */
export function sessionTerminals(s: Pick<State, "terminals">, host: string, wsId: string): readonly TerminalInfo[] {
  const all = s.terminals[host];
  if (!all) return NO_TERMINALS;
  let index = terminalsBySession.get(all);
  if (!index) {
    index = new Map();
    for (const x of Object.values(all).sort((a, b) => a.id - b.id)) {
      if (x.session_id === undefined) continue;
      const list = index.get(x.session_id);
      if (list) list.push(x);
      else index.set(x.session_id, [x]);
    }
    terminalsBySession.set(all, index);
  }
  return index.get(wsId) ?? NO_TERMINALS;
}

const RANK: Record<AgentState, number> = { blocked: 5, error: 4, working: 3, done: 2, idle: 1 };

/** The most urgent agent state among a workspace's sessions. */
export function sessionState(s: Pick<State, "terminals" | "reads">, host: string, wsId: string): AgentState | null {
  // An agent waiting for the user to share a terminal needs them (X31).
  if (readWaits(s.reads, host, wsId)) return "blocked";
  let best: AgentState | null = null;
  for (const x of sessionTerminals(s, host, wsId)) {
    if (x.kind !== "agent") continue;
    if (!best || RANK[x.agent_state] > RANK[best]) best = x.agent_state;
  }
  return best;
}

export function projectOf(s: State, host: string, ws: Session): Project | undefined {
  return s.projects[host]?.find((r) => r.id === ws.project_id);
}

// ------------------------------------------------------------------ actions

/**
 * Loads a host's projects, sessions and terminals. The output channel and the
 * data are independent, so one failing never blanks the other; failures are
 * logged and retried with backoff.
 */
/** What each host's daemon last said it called off, told once over reconnects. */
const calledOff = new Map<string, string>();

function tellCalledOff(host: string, reason: string) {
  calledOff.set(host, reason);
  const label = get().hosts[host]?.label ?? host;
  toast(`${label}: the restart, update or takeover at login was called off, and its daemon keeps running. ${reason}`, "error", undefined, { sticky: true });
}

export async function loadHost(host: string, attempt = 0): Promise<void> {
  try {
    await subscribeHost(host);
  } catch (e) {
    console.warn(`output channel for ${host} failed`, e);
  }
  // A launch-time upgrade is refused before the app is connected to hear it.
  void rpc<DaemonInfo>(host, M.daemonInfo).then(
    (info) => {
      if (info?.called_off && calledOff.get(host) !== info.called_off) tellCalledOff(host, info.called_off);
    },
    () => {},
  );
  try {
    const [workspaces, sections, profiles, projects, sessions, terminals] = await Promise.all([
      rpc<Workspace[]>(host, M.workspaceList),
      rpc<Section[]>(host, M.sectionList),
      rpc<ProfileInfo[]>(host, M.profileList),
      rpc<Project[]>(host, M.projectList),
      rpc<Session[]>(host, M.sessionList),
      rpc<TerminalInfo[]>(host, M.terminalList),
    ]);
    set((s) => ({
      workspaces: { ...s.workspaces, [host]: workspaces },
      sections: { ...s.sections, [host]: sections },
      profiles: { ...s.profiles, [host]: profiles },
      projects: { ...s.projects, [host]: projects },
      sessions: { ...s.sessions, [host]: sessions },
      terminals: { ...s.terminals, [host]: Object.fromEntries(terminals.map((x) => [x.id, x])) },
    }));
    for (const w of sessions) syncLayout(host, w);
    reattachHost(host);
    // Events may have been missed while disconnected: reload the chats in
    // memory. The others load when shown (X81).
    void reloadChats(host, terminals.filter((t) => t.chat).map((t) => t.id));
    // Saved PRs show at once; the poll then asks only about those that can
    // still change, alongside the git statuses rather than after them (X108).
    void loadKnownPrs(host).then(() => refreshPrs(host));
    void refreshAllGit(host);
    timedFetch[host] = Date.now();
    void refreshAllBases(host, { fetch: true });
    void refreshAvatars(host);
    void loadGitSettings(host);
    if (host === "local") void loadClaudeDefaults();
    void loadAccount(host);
    // Apart from the rest: a daemon from before X31 does not know these.
    void Promise.all([
      rpc<ReadRequest[]>(host, M.terminalReadRequests),
      rpc<string[]>(host, M.terminalReadGrants),
    ])
      .then(([requests, grants]) =>
        set((s) => ({ reads: { ...s.reads, [host]: requests }, readGrants: { ...s.readGrants, [host]: grants } })),
      )
      .catch(() => {});
    for (const p of [null, ...profiles.map((p) => p.id)]) void refreshProfile(host, p);
  } catch (e) {
    console.warn(`loading ${host} failed (attempt ${attempt + 1})`, e);
    if (attempt < 8 && get().hosts[host]?.status === "connected") {
      setTimeout(() => void loadHost(host, attempt + 1), Math.min(500 * 2 ** attempt, 8000));
    }
  }
}

export function syncLayout(host: string, w: Session) {
  const key = sesKey(host, w.id);
  const s = get();
  const live = sessionTerminals(s, host, w.id).map((x) => x.id);
  const base = s.layouts[key] ?? parseLayout(w.layout);
  const next = reconcile(base, live);
  if (!sameJson(s.layouts[key], next)) {
    set((st) => ({ layouts: { ...st.layouts, [key]: next } }));
    persistLayout(host, w.id, next);
  }
}

const layoutTimers: Record<string, number> = {};
function persistLayout(host: string, id: string, layout: Layout) {
  const key = sesKey(host, id);
  window.clearTimeout(layoutTimers[key]);
  layoutTimers[key] = window.setTimeout(() => {
    void rpc(host, M.sessionUpdate, { id, layout }).catch(() => {});
  }, 600);
}

export function setLayout(host: string, id: string, layout: Layout) {
  set((s) => ({ layouts: { ...s.layouts, [sesKey(host, id)]: layout } }));
  persistLayout(host, id, layout);
}

export function getLayout(host: string, id: string): Layout {
  return get().layouts[sesKey(host, id)] ?? emptyLayout();
}

/** Opening a session, from the sidebar, a notification, the inbox or the
 * palette, shows its workspace in Sessions mode and makes it that
 * workspace's last session (X32, X65). Restoring one on a workspace switch
 * (`keepMode`) leaves the workspace in the mode it was left in. */
function showSessionWorkspace(s: State, host: string, id: string, keepMode = false): Partial<State> {
  const wsId = s.sessions[host]?.find((x) => x.id === id)?.workspace_id;
  if (!wsId) return {};
  const key = wsKey(host, wsId);
  const toSessions = !keepMode && s.mode[key] && s.mode[key] !== "sessions";
  const account = s.accounts[host]?.account ?? host;
  const workspace = isShown(s.workspace, host, wsId, account) ? s.workspace! : { host, id: wsId, account };
  // Kept for the account, so every member of it reopens it (X68).
  return { workspace, lastSession: { ...s.lastSession, [lastSessionKey(workspace)]: sesKey(host, id) }, ...(toSessions && { mode: { ...s.mode, [key]: "sessions" as const } }) };
}

/** A session needs you while one of its agents is blocked or a terminal of
 * it finished unread: the switcher's attention dot (X32). */
export function sessionNeedsYou(s: State, host: string, id: string): boolean {
  return sessionState(s, host, id) === "blocked" || sessionTerminals(s, host, id).some((t) => !!s.unread[termKey(host, t.id)]);
}

/** Shows an agent: its session's tab, or a design's agent's design (X65). */
export function goToAgent(host: string, terminal: number) {
  const info = get().terminals[host]?.[terminal];
  const design = info ? agentPlace(info, undefined).design : null;
  if (design) elsewhere.open(host, design);
  else focusTerminal(host, terminal);
}

export function focusTerminal(host: string, session: number) {
  const info = get().terminals[host]?.[session];
  if (!info?.session_id) return;
  const ws = info.session_id;
  const layout = getLayout(host, ws);
  const tab = tabOf(layout, session);
  set((s) => {
    const unread = { ...s.unread };
    delete unread[termKey(host, session)];
    return { selected: { host, session: ws }, unread, showHistory: false, showArtifacts: false, ...showSessionWorkspace(s, host, ws) };
  });
  if (tab) setLayout(host, ws, { ...layout, active: tab.id, focused: session });
  doneBursts.seen(sesKey(host, ws));
  updateBadge();
}

export function selectSession(host: string, id: string, keepMode = false) {
  set((s) => ({ selected: { host, session: id }, ...showSessionWorkspace(s, host, id, keepMode) }));
  const layout = getLayout(host, id);
  if (layout.focused !== null) {
    set((s) => {
      const unread = { ...s.unread };
      delete unread[termKey(host, layout.focused!)];
      return { unread };
    });
  }
  doneBursts.seen(sesKey(host, id));
  updateBadge();
  void refreshGit(host, id);
  // Another member's session, through its copy here (X88).
  if (parseCopyHost(host)) void loadCopy(host);
}

/** Mark as read (X106): every terminal of `sessions` read, as opening each
 * would make its focused one, without opening any. */
export function markRead(sessions: { host: string; id: string }[]) {
  set((s) => {
    const unread = { ...s.unread };
    for (const x of sessions) for (const t of sessionTerminals(s, x.host, x.id)) delete unread[termKey(x.host, t.id)];
    return { unread };
  });
  for (const x of sessions) doneBursts.seen(sesKey(x.host, x.id));
  updateBadge();
}

/** Mark as unread (X112): the session's first agent tab gets the unread
 * mark a finished agent leaves, without opening anything. */
export function markUnread(host: string, id: string) {
  const agent = sessionTerminals(get(), host, id).find((t) => t.agent);
  if (!agent) return;
  set((s) => ({ unread: { ...s.unread, [termKey(host, agent.id)]: "done" } }));
  updateBadge();
}

/** Every host's workspaces, local first, as the switcher lists them (X32). */
export function hostWorkspaces(s: Pick<State, "hosts" | "accounts" | "workspaces" | "sections" | "sessions" | "profiles">): HostWorkspaces[] {
  return Object.values(s.hosts)
    .sort((a, b) => Number(a.remote) - Number(b.remote) || a.id.localeCompare(b.id))
    .map((h) => ({ host: h.id, label: h.label, account: s.accounts[h.id]?.account, workspaces: s.workspaces[h.id] ?? [], sections: s.sections[h.id] ?? [], sessions: s.sessions[h.id] ?? [], profiles: s.profiles[h.id] ?? [] }));
}

/** Which account `host` shares (X68). A daemon from before X68 says none,
 * and is its own. The first time this Mac shares one, it says so. */
export async function loadAccount(host: string) {
  try {
    onAccount(host, await rpc<AccountInfo>(host, M.accountGet));
  } catch {
    // A daemon from before X68.
  }
}

/** Lists the sessions other members run, from this Mac's daemon while it
 * is a central host (X88), each under its copy host, sharing this Mac's
 * account so opening one keeps its workspace shown. */
let copiesRun = 0;
export async function loadCopies() {
  const run = ++copiesRun;
  const account = get().accounts.local;
  let list: Session[] = [];
  if (account && account.central === null) {
    try {
      list = await rpc<Session[]>("local", M.sessionList, { copies: true });
    } catch {
      return;
    }
  }
  // A later load's answer is newer.
  if (run !== copiesRun) return;
  const entries = copyEntries(list, get().accounts.local);
  set((s) => {
    const mine = ([h]: [string, unknown]) => parseCopyHost(h)?.host !== "local";
    const sessions = Object.fromEntries(Object.entries(s.sessions).filter(mine));
    const accounts = Object.fromEntries(Object.entries(s.accounts).filter(mine));
    const projects = Object.fromEntries(Object.entries(s.projects).filter(mine));
    for (const [h, [copy]] of Object.entries(entries)) {
      // An opened copy keeps the terminals it was shown with until reloaded.
      sessions[h] = [{ ...copy, terminals: s.sessions[h]?.[0]?.terminals ?? copy.terminals }];
      if (s.accounts.local) accounts[h] = s.accounts.local;
      projects[h] = s.projects.local ?? [];
    }
    return { sessions, accounts, projects };
  });
  // The copy open now follows its member, as it comes and goes.
  const open = get().selected?.host;
  if (open && entries[open]) void loadCopy(open);
}

/** Continue on <this Mac> (X88, X73): takes copy `s` over here, then opens
 * it as this Mac's own; says why it could not, naming this Mac `here`. */
export async function continueHere(s: Session, here: string) {
  try {
    await rpc("local", M.sessionContinueHere, { session: s.id });
  } catch (e) {
    toast(continueFailed(e, s, here), "error");
    return;
  }
  selectSession("local", s.id);
}

/** Loads what copy host `host` shows (X88): its member's terminals and the
 * chats in them, through this Mac's daemon. */
export async function loadCopy(host: string) {
  const [terminals, chats] = await Promise.all([
    rpc<TerminalInfo[]>(host, M.terminalList).catch(() => []),
    rpc<{ id: number }[]>(host, M.chatSummaries).catch(() => []),
  ]);
  const copy = get().sessions[host]?.[0];
  if (!copy) return;
  const view = copyView(copy, terminals, chats.map((c) => c.id));
  set((s) => ({
    sessions: { ...s.sessions, [host]: [view.session] },
    terminals: { ...s.terminals, [host]: Object.fromEntries(view.terminals.map((t) => [t.id, t])) },
  }));
  syncLayout(host, view.session);
  void reloadChats(host, view.terminals.filter((t) => t.chat).map((t) => t.id));
}

function onAccount(host: string, info: AccountInfo) {
  set((s) => ({ accounts: { ...s.accounts, [host]: info } }));
  if (host === "local") void loadCopies();
  const seen = get().settings.sharedNotices ?? [];
  const notice = host === "local" ? sharedNotice(info, seen) : null;
  if (notice) {
    toast(notice);
    updateSettings({ sharedNotices: [...seen, info.account] });
  }
}

/** Asks `claude auth status` who a profile (`null`: the default) is signed
 * in as (X33). The daemon answers named profiles with `profiles.changed`.
 * After a sign-in, the profile's running Claude agents also reconnect their
 * claude.ai connectors (X143). */
export async function refreshProfile(host: string, id: string | null, afterSignIn = false) {
  try {
    const account = await rpc<ProfileAccount>(host, M.profileStatus, { ...(id ? { id } : {}), ...(afterSignIn ? { after_sign_in: true } : {}) });
    if (!id) set((s) => ({ defaultAccounts: { ...s.defaultAccounts, [host]: account } }));
  } catch (e) {
    console.warn(`profile status for ${id ?? "the default profile"} failed`, e);
  }
}

let fallback: WorkspaceRef | null = null;

/** The workspace the sidebar shows: the remembered one, else the first.
 * The same object while it is unchanged, so it can be a zustand selector. */
export function shownWorkspace(s: State): WorkspaceRef | null {
  const r = currentWorkspace(s.workspace, hostWorkspaces(s));
  if (!r || r === s.workspace) return r;
  if (fallback?.host !== r.host || fallback.id !== r.id || fallback.account !== r.account) fallback = r;
  return fallback;
}

/** The host Design mode reads the shown workspace's designs from (X71):
 *  this Mac when it holds copies of them, else the shown host. */
export function designHostOf(s: State): string | null {
  const ws = shownWorkspace(s);
  return ws ? designHost(ws, hostWorkspaces(s), s.hosts.local?.status === "connected") : null;
}

/** Where the shown workspace's session designs are (X71): the design host
 *  first, then every other member listing the workspace, each holding its
 *  own sessions' worktrees. */
export function designMembersOf(s: State): string[] {
  const ws = shownWorkspace(s);
  const host = designHostOf(s);
  if (!ws || !host) return [];
  return [host, ...workspaceMembers(ws, hostWorkspaces(s)).filter((h) => h !== host)];
}

/** Shows workspace `ref` and reopens the session last open in it. */
export function switchWorkspace(ref: WorkspaceRef) {
  const s = get();
  // Remember what was open in the workspace being left.
  const from = shownWorkspace(s);
  const lastSession = from && s.selected ? { ...s.lastSession, [lastSessionKey(from)]: sesKey(s.selected.host, s.selected.session) } : s.lastSession;
  const to = { ...ref, account: ref.account ?? s.accounts[ref.host]?.account ?? ref.host };
  // Kept before X68 under the host's key, as an id alone.
  const restore = restoreTarget(lastSession[lastSessionKey(to)] ?? lastSession[wsKey(ref.host, ref.id)], hostWorkspaces(s), to);
  set({ workspace: to, lastSession, showHistory: false, showArtifacts: false });
  if (restore) selectSession(restore.host, restore.session, true);
  else set({ selected: null });
}

/** ⌃⌘1–9: the n-th workspace in the switcher's order. */
export function switchWorkspaceByIndex(n: number) {
  const row = switcherRows(hostWorkspaces(get()))[n];
  if (row) switchWorkspace({ host: row.host, id: row.ws.id, account: row.account });
}

/** Whether two daemon answers carry the same data (both come from serde, so keys keep their order). */
const sameJson = (a: unknown, b: unknown) => a !== undefined && JSON.stringify(a) === JSON.stringify(b);

const gitInflight: Record<string, boolean> = {};
/** Each session's last git check, for the background poll (X102). */
const gitChecks: Record<string, GitCheck> = {};
export async function refreshGit(host: string, id: string) {
  const key = sesKey(host, id);
  const w = get().sessions[host]?.find((x) => x.id === id);
  if (!w || w.archived || gitInflight[key]) return;
  gitInflight[key] = true;
  const prev = gitChecks[key];
  try {
    const st = await rpc<GitStatus>(host, M.gitStatus, { path: w.path, base: w.base });
    const old = get().git[key];
    const now = Date.now();
    const changed = old !== undefined && !sameJson(old, st);
    gitChecks[key] = { checkedAt: now, changedAt: changed ? now : prev?.changedAt };
    // Polls of every open session mostly find nothing new: an unchanged
    // status must not re-render the app or rebuild the boards (X78).
    if (sameJson(old, st)) return;
    set((s) => ({ git: { ...s.git, [key]: st } }));
  } catch {
    /* worktree may be gone: asked again at the idle pace */
    gitChecks[key] = { checkedAt: Date.now(), changedAt: prev?.changedAt };
  } finally {
    gitInflight[key] = false;
  }
}

/** When each session's PR was last checked, by session key (X108). */
const prCheckedAt: Record<string, number> = {};

/** Shows the PRs the host's daemon saved (X108). A daemon from before it
 *  has none to give, and the poll asks about every session as before. */
export async function loadKnownPrs(host: string) {
  try {
    const known = await rpc<Record<string, KnownPr>>(host, M.prKnown);
    const { prs, checkedAt } = knownPrs(host, get().prs, known);
    Object.assign(prCheckedAt, checkedAt);
    set((s) => ({ prs: { ...s.prs, ...prs } }));
  } catch {
    /* an older daemon, or the host disconnected */
  }
}

/** PR state per session (purple branch icon); slow-moving, so polled rarely.
 *  A few sessions at a time, so many sessions do not queue up behind one. */
export async function refreshPrs(host: string, opts: { openOnly?: boolean } = {}) {
  // Each check counts from when the poll started, however late in the
  // queue it was asked, so the next 5-minute poll asks it again (X108).
  const startedAt = Date.now();
  const queue = (get().sessions[host] ?? []).filter((w) => {
    const key = sesKey(host, w.id);
    return !w.archived && needsPrPoll(get().prs[key], { ...opts, checkedAt: prCheckedAt[key] });
  });
  const worker = async () => {
    for (let w = queue.shift(); w; w = queue.shift()) {
      try {
        await pollPr(host, w.id, w.path, startedAt);
      } catch {
        /* no gh, no remote, or not a GitHub repo */
      }
    }
  };
  await Promise.all(Array.from({ length: 4 }, worker));
}

const prPolls = latestPerKey();
/** Reads a session's PR and records it, unless a newer poll for the same
 *  session started meanwhile; that one records instead. `askedAt` is when
 *  the check counts as made (X108). */
export async function pollPr(host: string, sessionId: string, path: string, askedAt = Date.now(), refresh = false): Promise<PullRequest | null> {
  const isLatest = prPolls.start(sesKey(host, sessionId));
  // `refresh`: the session was just opened, so a follow-up PR is looked for
  // even when the saved one is merged (X140).
  const pr = await rpc<PullRequest | null>(host, M.prStatus, refresh ? { path, refresh } : { path });
  if (isLatest()) recordPr(host, sessionId, pr, askedAt);
  return pr;
}

/** Records a session's PR. When it has just merged, origin's base branch
 *  moved, so the project fetches it (X13). */
export function recordPr(host: string, sessionId: string, pr: PullRequest | null, checkedAt = Date.now()) {
  const key = sesKey(host, sessionId);
  const prev = get().prs[key];
  prCheckedAt[key] = checkedAt;
  set((s) => ({ prs: { ...s.prs, [key]: pr } }));
  const w = get().sessions[host]?.find((x) => x.id === sessionId);
  if (w && pr && justMerged(prev, pr)) void refreshBase(host, w.project_id, { fetch: true, reason: `after PR #${pr.number} merged` });
}

function patchBase(key: string, patch: Partial<BaseSync>) {
  set((s) => {
    const prev = s.base[key] ?? { status: null, pulling: false, fetchedAt: null, reason: null, fetchError: null };
    return { base: { ...s.base, [key]: { ...prev, ...patch } } };
  });
}

/** Records a base branch status, unless `stale`; with `fetch`, also when
 *  origin was last fetched and why. Whether a fetch succeeded. */
function recordBase(key: string, status: BaseStatus | null, opts: { fetch?: boolean; reason?: string }, stale = false): boolean {
  const fetched = !!opts.fetch && !status?.fetch_error;
  patchBase(key, {
    ...(!stale && { status }),
    ...(opts.fetch && { fetchError: status?.fetch_error ?? null }),
    ...(fetched && { fetchedAt: Date.now(), reason: opts.reason ?? null }),
  });
  return fetched;
}

/** How many pulls of each project have ended (by `projKey`). A status read
 *  while one ran may be from before it. */
const pullsEnded: Record<string, number> = {};

/** Ends a pull: refreshes before clearing `pulling`, so the chip does not
 *  flash the old count. */
async function endPull(host: string, projectId: string) {
  const key = projKey(host, projectId);
  await refreshBase(host, projectId);
  pullsEnded[key] = (pullsEnded[key] ?? 0) + 1;
  patchBase(key, { pulling: false });
}

/** Reloads a project's base branch status; `fetch` updates origin first. */
export async function refreshBase(host: string, projectId: string, opts: { fetch?: boolean; reason?: string } = {}) {
  // A copy host (X88) is another member's session: a call to it runs in
  // that session's worktree, on its own branch, so its "base" would be a
  // fetch of the session's branch. Base branches are their hosts' own.
  if (parseCopyHost(host)) return;
  const p = get().projects[host]?.find((x) => x.id === projectId);
  if (!p) return;
  const key = projKey(host, p.id);
  const ended = pullsEnded[key] ?? 0;
  try {
    const status = await rpc<BaseStatus | null>(host, M.gitBaseStatus, { path: p.path, branch: p.base_branch, fetch: !!opts.fetch });
    if ((pullsEnded[key] ?? 0) !== ended) {
      // A pull ended meanwhile, so this status may be from before it: keep
      // when origin was fetched, read the branch again, and pull nothing.
      recordBase(key, status, opts, true);
      return refreshBase(host, p.id);
    }
    const fetched = recordBase(key, status, opts);
    if (fetched && autoPulls(status, !!get().base[key]?.pulling, gitSettingsOf(get().gitSettings, host).fast_forward_base)) void pullBase(host, p.id);
  } catch {
    /* the project folder is gone or the host disconnected */
  }
}

/** Looks up each project's GitHub owner avatar from its origin remote (X15). */
export async function refreshAvatars(host: string) {
  for (const p of get().projects[host] ?? []) {
    const url = await rpc<string | null>(host, M.gitOriginUrl, { path: p.path }).then(avatarUrl, () => null);
    set((s) => ({ avatars: { ...s.avatars, [projKey(host, p.id)]: url } }));
  }
}

/** Reads the host's Git settings (X55); a daemon from before them has none. */
export async function loadGitSettings(host: string) {
  try {
    const g = await rpc<GitSettings>(host, M.gitSettings);
    set((s) => ({ gitSettings: { ...s.gitSettings, [host]: g } }));
  } catch (e) {
    if (e instanceof DaemonError && e.code === "unknown_method") set((s) => ({ gitSettings: { ...s.gitSettings, [host]: null } }));
  }
}

/** Reads what a new Claude session starts with from this Mac's account
 * (X122). The mode the app kept before becomes the account's when it has
 * none. A daemon from before has none to read. */
export async function loadClaudeDefaults() {
  try {
    const d = await rpc<ClaudeDefaults>("local", M.claudeDefaults);
    set({ claudeDefaults: d });
    // Once: a mode this app kept from before must not come back later,
    // over one picked since on another Mac that has not arrived here yet.
    if (get().settings.modeHandedOver) return;
    const mode = modeToHandOver(d, get().settings.defaultMode);
    if (mode) set({ claudeDefaults: await rpc<ClaudeDefaults>("local", M.claudeSetDefaults, { mode }) });
    updateSettings({ modeHandedOver: true });
  } catch (e) {
    if (e instanceof DaemonError && e.code === "unknown_method") set({ claudeDefaults: null });
  }
}

/** Changes some of the account's defaults for a new Claude session (X122);
 * Settings shows the change at once. The mode is kept by the app as well,
 * for a daemon from before. */
export async function setClaudeDefaults(patch: ClaudeDefaults) {
  if (patch.mode) updateSettings({ defaultMode: patch.mode });
  const prev = get().claudeDefaults;
  if (prev === null) return;
  set({ claudeDefaults: { ...prev, ...patch } });
  try {
    set({ claudeDefaults: await rpc<ClaudeDefaults>("local", M.claudeSetDefaults, patch) });
  } catch (e) {
    errorToast(e);
    void loadClaudeDefaults();
  }
}

/** What a new-session form starts with (X122). */
export const startWithNow = (): StartWith => startWith(get().claudeDefaults, get().settings.defaultMode);

export function useStartWith(): StartWith {
  const account = useStore((s) => s.claudeDefaults);
  const own = useStore((s) => s.settings.defaultMode);
  return useMemo(() => startWith(account, own), [account, own]);
}

/** Changes some of the host's Git settings; the page shows the change at once. */
export async function setGitSettings(host: string, patch: Partial<GitSettings>) {
  const prev = get().gitSettings[host];
  if (prev) set((s) => ({ gitSettings: { ...s.gitSettings, [host]: { ...prev, ...patch } } }));
  try {
    const g = await rpc<GitSettings>(host, M.gitSetSettings, patch);
    set((s) => ({ gitSettings: { ...s.gitSettings, [host]: g } }));
  } catch (e) {
    errorToast(e);
    void loadGitSettings(host);
  }
}

/** When each host's projects last fetched on the timer (X55). */
const timedFetch: Record<string, number> = {};

/** Fetches the host's base branches if its "Fetch from origin" interval passed. */
function fetchBasesIfDue(host: string, now: number) {
  if (!fetchDue(timedFetch[host], gitSettingsOf(get().gitSettings, host).fetch_minutes, now)) return;
  timedFetch[host] = now;
  void refreshAllBases(host, { fetch: true });
}

export async function refreshAllBases(host: string, opts: { fetch?: boolean } = {}) {
  await refreshBases(host, (get().projects[host] ?? []).map((p) => p.id), opts);
}

/** Reads the projects' base branches one after another, not at once. */
async function refreshBases(host: string, ids: string[], opts: { fetch?: boolean } = {}) {
  for (const id of ids) await refreshBase(host, id, opts);
}

/** Fast-forwards the project's base branch to what was last fetched. */
export async function pullBase(host: string, projectId: string) {
  // As refreshBase: a copy host's "base" would be the session's own branch.
  if (parseCopyHost(host)) return;
  const p = get().projects[host]?.find((x) => x.id === projectId);
  if (!p) return;
  const key = projKey(host, p.id);
  patchBase(key, { pulling: true });
  try {
    toast(pullToast(p.base_branch, await rpc<BasePull>(host, M.gitPullBase, { path: p.path, branch: p.base_branch })));
  } catch (e) {
    errorToast(e);
  }
  await endPull(host, p.id);
}

/** The chip's click: pulls on `host` as `pullBase` does, and on every other
 *  connected host that has the same project, each after fetching there.
 *  The other hosts report in a toast of their own once they are all done,
 *  so a slow host does not hold back the clicked one's. */
export async function pullBaseEverywhere(host: string, projectId: string) {
  const s = get();
  const p = s.projects[host]?.find((x) => x.id === projectId);
  if (!p) return;
  const elsewhere = sameProjectElsewhere(host, p, s.projects, (h) => s.hosts[h]?.status === "connected");
  const [, ...pulls] = await Promise.all([pullBase(host, p.id), ...elsewhere.map((e) => fetchAndPull(e.host, e.project, e.folder))]);
  const text = elsewhereToast(p.base_branch, pulls);
  if (text) toast(text);
}

/** A host's daemon pulled a project's base branch, maybe for another
 *  host's app (X13): read the branch again, without fetching, so the chip
 *  does not keep the old count until the next fetch. */
function basePulled(host: string, e: BasePulled) {
  const p = get().projects[host]?.find((x) => x.path === e.path && x.base_branch === e.branch);
  if (p) void refreshBase(host, p.id);
}

/** Fetches another host's copy of the project, as its last fetch may be
 *  old, then fast-forwards it when it is only behind. */
async function fetchAndPull(host: string, p: Project, folder: string | null): Promise<ElsewherePull> {
  const key = projKey(host, p.id);
  const name = get().hosts[host]?.label ?? host;
  const of = { label: folder ? `${name} (${folder})` : name, branch: p.base_branch };
  // A pull already running there (its own chip, or X55's) reports itself.
  if (get().base[key]?.pulling) return { ...of, busy: true };
  patchBase(key, { pulling: true });
  let outcome: ElsewhereOutcome;
  try {
    const st = await rpc<BaseStatus | null>(host, M.gitBaseStatus, { path: p.path, branch: p.base_branch, fetch: true });
    recordBase(key, st, { fetch: true });
    const next = afterFetch(st);
    outcome = next === "pull" ? { pulled: (await rpc<BasePull>(host, M.gitPullBase, { path: p.path, branch: p.base_branch })).pulled } : next;
  } catch (e) {
    outcome = { error: errorMessage(e) };
  }
  await endPull(host, p.id);
  return { ...of, ...outcome };
}

const hostGitPassRunning: Record<string, boolean> = {};
/** Runs one pass over a host's sessions, unless one already runs there. A
 *  pass can take longer than the 20-second poll on a loaded Mac; a new one
 *  never starts beside it, or they pile up and slow each other down (X102). */
async function hostGitPass(host: string, pass: () => Promise<void>) {
  if (hostGitPassRunning[host]) return;
  hostGitPassRunning[host] = true;
  try {
    await pass();
  } finally {
    hostGitPassRunning[host] = false;
  }
}

/** Every session's git status, when a host connects. */
export async function refreshAllGit(host: string) {
  await hostGitPass(host, async () => {
    for (const w of get().sessions[host] ?? []) if (!w.archived) await refreshGit(host, w.id);
  });
}

/** The 20-second poll of a host's sessions: those someone works in on every
 *  poll, the rest every 5 minutes (X102). */
export async function pollBackgroundGit(host: string) {
  await hostGitPass(host, async () => {
    for (const w of get().sessions[host] ?? []) {
      if (w.archived) continue;
      const s = get();
      const terms = sessionTerminals(s, host, w.id);
      const due = gitCheckDue({
        now: Date.now(),
        last: gitChecks[sesKey(host, w.id)],
        open: s.selected?.host === host && s.selected.session === w.id,
        working: terms.some((t) => t.agent_state === "working"),
        lastOutputAt: Math.max(0, ...terms.map((t) => t.last_output_at)),
      });
      if (due) await refreshGit(host, w.id);
    }
  });
}

function updateBadge() {
  const count = Object.values(get().unread).filter((s) => s === "blocked" || s === "error").length;
  void getCurrentWindow()
    .setBadgeCount(count > 0 ? count : undefined)
    .catch(() => {});
}

export async function notify(title: string, body: string) {
  try {
    let ok = await isPermissionGranted();
    if (!ok) ok = (await requestPermission()) === "granted";
    if (ok) sendNotification({ title, body });
  } catch {
    /* notifications unavailable */
  }
}

/** Agents without a session, shown by another mode than Sessions: a
 *  design's agent, on its design screen (X65). */
export interface AgentsElsewhere {
  /** Whether the agent's own screen is the one on screen. */
  shown: (host: string, terminal: number) => boolean;
  /** Shows a design's agent: its design. */
  open: (host: string, design: { workspace: string; slug: string }) => void;
}

let elsewhere: AgentsElsewhere = { shown: () => false, open: () => {} };

/** Design mode says where its agents are, once, when it starts; it is
 *  told through this, not imported, as it imports the store. */
export function registerAgentsElsewhere(a: AgentsElsewhere) {
  elsewhere = a;
}

/** The user looked at an agent shown outside the sessions (a design's,
 *  X65): its unread mark goes, and its next "done" alerts again. */
export function agentSeen(host: string, terminal: number) {
  const key = termKey(host, terminal);
  if (get().unread[key]) {
    set((s) => {
      const unread = { ...s.unread };
      delete unread[key];
      return { unread };
    });
    updateBadge();
  }
  doneBursts.seen(key);
}

/** Whether an agent's tab, or for an agent without a session its own
 *  screen (a design's, X65), is the one on screen. */
export function agentOnScreen(host: string, session: number): boolean {
  const s = get();
  const info = s.terminals[host]?.[session];
  if (info && !info.session_id) return elsewhere.shown(host, session);
  if (!info?.session_id || !s.selected) return false;
  if (s.selected.host !== host || s.selected.session !== info.session_id) return false;
  const layout = s.layouts[sesKey(host, info.session_id)];
  return !!layout && tabOf(layout, session)?.id === layout.active;
}

const doneBursts = new DoneBursts();

async function onAttention(host: string, a: Attention) {
  const s = get();
  const chatInView = !!s.terminals[host]?.[a.terminal]?.chat;
  // A design system's sync agent notifies through Design mode (X65).
  if (!alertsLikeASession(a)) return;
  // A structured agent shows the outcome and approvals inline; no floating card on top.
  if (a.session_id && s.selected?.host === host && s.selected.session === a.session_id && !chatInView) {
    const since = s.workingSince[termKey(host, a.terminal)];
    const info = s.terminals[host]?.[a.terminal];
    set({
      card: {
        host,
        terminal: a.terminal,
        session: a.session_id,
        agent: info?.agent ?? null,
        state: a.state,
        message: sanitize(a.message, 240),
        workedMs: since ? Date.now() - since : null,
        at: Date.now(),
      },
    });
    void refreshGit(host, a.session_id);
  }
  const focused = document.hasFocus();
  const visible = focused && agentOnScreen(host, a.terminal);
  const burstKey = a.session_id ? sesKey(host, a.session_id) : termKey(host, a.terminal);
  const alert = doneBursts.alert(burstKey, { state: a.state, focused, visible, settings: s.settings, now: Date.now() });
  if (alert.unread) {
    set((st) => ({ unread: { ...st.unread, [termKey(host, a.terminal)]: a.state } }));
    updateBadge();
  }
  if (alert.sound) void hostsApi.playSound(alert.sound).catch(() => {});
  if (alert.banner) {
    const ws = a.session_id ? s.sessions[host]?.find((w) => w.id === a.session_id) : undefined;
    const verb = a.state === "blocked" ? "needs you" : a.state === "error" ? "failed" : "is done";
    // A design's agent is `Design · <name>` (X65).
    const where = sanitize(agentPlace(a, ws?.name).label, 60);
    const hostLabel = host === "local" ? "" : ` · ${host}`;
    set({ lastAttention: { host, session: a.terminal, at: Date.now() } });
    await notify(`${where} ${verb}${hostLabel}`, sanitize(a.message) || sanitize(a.title));
  }
}

/** An agent asks to read a terminal (X31). The modal opens when its session
 * is in view; otherwise the session needs the user like a blocked agent. */
async function onReadRequest(host: string, req: ReadRequest) {
  set((s) => ({ reads: { ...s.reads, [host]: [...(s.reads[host] ?? []).filter((r) => r.request_id !== req.request_id), req] } }));
  const s = get();
  const focused = document.hasFocus();
  const inView = focused && s.selected?.host === host && s.selected.session === req.session_id;
  const alert = alertFor({ state: "blocked", focused, visible: inView, settings: s.settings, now: Date.now() });
  if (alert.unread) {
    set((st) => ({ unread: { ...st.unread, [termKey(host, req.caller)]: "blocked" } }));
    updateBadge();
  }
  if (alert.sound) void hostsApi.playSound(alert.sound).catch(() => {});
  if (alert.banner) {
    const ws = s.sessions[host]?.find((w) => w.id === req.session_id);
    const hostLabel = host === "local" ? "" : ` · ${host}`;
    await notify(`${ws?.name ?? "A session"} needs you${hostLabel}`, `Wants to read terminal ${sanitize(req.title, 60)}`);
  }
}

function onReadDone(host: string, requestId: number) {
  const req = get().reads[host]?.find((r) => r.request_id === requestId);
  if (!req) return;
  set((s) => {
    const rest = (s.reads[host] ?? []).filter((r) => r.request_id !== requestId);
    const unread = { ...s.unread };
    const key = termKey(host, req.caller);
    if (unread[key] === "blocked" && !rest.some((r) => r.caller === req.caller)) delete unread[key];
    return { reads: { ...s.reads, [host]: rest }, unread };
  });
  updateBadge();
}

function upsertSession(host: string, info: TerminalInfo) {
  set((s) => {
    const prev = s.terminals[host]?.[info.id];
    const key = termKey(host, info.id);
    let workingSince = s.workingSince;
    if (info.agent_state === "working" && prev?.agent_state !== "working") workingSince = { ...workingSince, [key]: Date.now() };
    return { terminals: { ...s.terminals, [host]: { ...(s.terminals[host] ?? {}), [info.id]: info } }, workingSince };
  });
}

function handleEvent(e: DaemonEvent) {
  const { host, name, data } = e;
  switch (name) {
    case EV.daemonCalledOff:
      tellCalledOff(host, (data as { reason: string }).reason);
      break;
    case EV.terminalCreated:
    case EV.terminalUpdated:
    case EV.terminalExited: {
      const info = data as TerminalInfo;
      const isNew = !get().terminals[host]?.[info.id];
      upsertSession(host, info);
      if (info.session_id && isNew) {
        const w = get().sessions[host]?.find((x) => x.id === info.session_id);
        if (w) syncLayout(host, w);
      }
      break;
    }
    case EV.terminalRemoved: {
      const id = (data as { id: number }).id;
      const info = get().terminals[host]?.[id];
      set((s) => {
        const hs = { ...(s.terminals[host] ?? {}) };
        delete hs[id];
        const unread = { ...s.unread };
        delete unread[termKey(host, id)];
        return { terminals: { ...s.terminals, [host]: hs }, unread };
      });
      disposeEntry(host, id);
      forgetChat(host, id);
      if (info?.session_id) {
        const layout = getLayout(host, info.session_id);
        setLayout(host, info.session_id, removeSession(layout, id));
      }
      updateBadge();
      break;
    }
    case EV.attention:
      void onAttention(host, data as Attention);
      break;
    case EV.terminalResync:
      // The daemon detached us because output piled up: start from a snapshot.
      void findEntry(host, (data as { id: number }).id)?.attach().catch(() => {});
      break;
    case EV.chatItem: {
      const d = data as { id: number; item: ChatItem };
      onChatItem(host, d.id, d.item);
      break;
    }
    case EV.chatState: {
      const d = data as { id: number; state: ChatState };
      onChatState(host, d.id, d.state);
      break;
    }
    case EV.projectsChanged: {
      const toFetch = projectsToFetch(get().projects[host], data as Project[]);
      set((s) => ({ projects: { ...s.projects, [host]: data as Project[] } }));
      void refreshBases(host, toFetch, { fetch: true });
      void refreshAvatars(host);
      break;
    }
    case EV.workspacesChanged:
      set((s) => ({ workspaces: { ...s.workspaces, [host]: data as Workspace[] } }));
      break;
    case EV.accountInfo:
      onAccount(host, data as AccountInfo);
      break;
    case EV.gitSettingsChanged:
      set((s) => ({ gitSettings: { ...s.gitSettings, [host]: data as GitSettings } }));
      break;
    case EV.claudeDefaultsChanged:
      // This Mac's account is the one Settings and New session go by (X122).
      if (host === "local") set({ claudeDefaults: data as ClaudeDefaults });
      break;
    case EV.gitBasePulled:
      basePulled(host, data as BasePulled);
      break;
    case EV.sectionsChanged:
      set((s) => ({ sections: { ...s.sections, [host]: data as Section[] } }));
      break;
    case EV.claudeUpdateOutput:
      if (host === LOCAL) set((s) => ({ claudeUpdate: afterClaudeUpdateLine(s.claudeUpdate, (data as { line: string }).line) }));
      else hostClaudeEvent(host, name, data);
      break;
    case EV.repoCloneProgress:
      set((s) => ({ clones: runsAfterProgress(s.clones, host, data as CloneProgress) }));
      break;
    case EV.repoCloneDone: {
      const d = get().dialog;
      const watching = d?.kind === "add-project" || d?.kind === "get-project" ? (d.clone ?? null) : null;
      const end = afterCloneDone(get().clones, host, data as CloneDone, watching);
      set({ clones: end.runs });
      if (end.remember) rememberCloneParent(end.remember.host, end.remember.parent);
      if (end.toast) toast(end.toast.text, end.toast.kind);
      if (end.open) set({ dialog: { kind: "new-session", host: end.open.host, project: end.open.project.id, workspace: end.open.workspace } });
      break;
    }
    case EV.claudeUpdateDone:
      if (host === LOCAL) void finishClaudeUpdate(data as { ok: boolean; output: string });
      else hostClaudeEvent(host, name, data);
      break;
    case EV.profilesChanged:
      // The full list, as profile.list returns it (X33).
      set((s) => ({ profiles: { ...s.profiles, [host]: data as ProfileInfo[] } }));
      break;
    case EV.sessionsChanged: {
      const list = data as Session[];
      const notices = spawnedNotices(get().sessions[host], list, get().projects[host] ?? []);
      const autoArchived = autoArchivedNow(get().sessions[host] ?? [], list);
      const fixNotices = autoFixNotices(get().sessions[host] ?? [], list);
      set((s) => ({ sessions: { ...s.sessions, [host]: list } }));
      // Its host archived it when its PR merged (X116).
      // Auto-fix sent the session's Claude its PR's news, or stopped (X117).
      for (const n of fixNotices) toast(n.text, "info", { label: "Go to", run: () => selectSession(host, n.session) });
      for (const w of autoArchived) {
        const why = w.auto_archive?.merged ? "merged" : "was closed";
        toast(`Archived ${w.name}: #${w.auto_archive?.pr} ${why}`, "info", { label: "Restore", run: () => void import("./actions").then((a) => a.restoreSession(host, w)) });
        const kept = keptOnOriginNote(w);
        if (kept) toast(kept, "error");
      }
      // An agent opened a session (X22): say so, and leave the user where they are.
      for (const n of notices) toast(n.text, "info", { label: "Go to", run: () => selectSession(host, n.session) });
      for (const w of list) if (!w.archived) syncLayout(host, w);
      // A PR the daemon linked (the agent's hook, another host) shows at once (X140).
      for (const w of list) {
        if (!w.archived && prLinkedBehindUs(w, get().prs[sesKey(host, w.id)])) void pollPr(host, w.id, w.path).catch(() => {});
      }
      // Another member's sessions changed with it, or their records came (X88).
      if (host === "local") void loadCopies();
      break;
    }
    case EV.workersChanged:
      // A member came or went: its copies say whether it is reachable (X88).
      if (host === "local") void loadCopies();
      break;
    case EV.terminalReadRequest:
      void onReadRequest(host, data as ReadRequest);
      break;
    case EV.tasksRequest:
      // A phone asks to move or create a task (X76).
      void import("./tasksStore").then((t) => t.answerTaskRequest(host, data as TaskRequestEvent));
      break;
    case EV.terminalReadDone:
      onReadDone(host, (data as { request_id: number }).request_id);
      break;
    case EV.terminalReadGrant: {
      const g = data as { session_id: string; granted: boolean };
      set((s) => {
        const rest = (s.readGrants[host] ?? []).filter((x) => x !== g.session_id);
        return { readGrants: { ...s.readGrants, [host]: g.granted ? [...rest, g.session_id] : rest } };
      });
      break;
    }
    case EV.fsChanged: {
      const ch = data as FsChanged;
      set((s) => ({ fsVersion: { ...s.fsVersion, [hostPath(host, ch.root)]: (s.fsVersion[hostPath(host, ch.root)] ?? 0) + 1 } }));
      for (const w of get().sessions[host] ?? []) {
        if (ch.root === w.path || ch.root.startsWith(w.path + "/") || w.path.startsWith(ch.root.replace(/\/$/, "") + "/")) scheduleGit(host, w.id);
      }
      break;
    }
  }
}

const gitTimers: Record<string, number> = {};
function scheduleGit(host: string, id: string) {
  const key = sesKey(host, id);
  window.clearTimeout(gitTimers[key]);
  gitTimers[key] = window.setTimeout(() => void refreshGit(host, id), 400);
}

// Set on every module load, so a hot-reloaded module's handler takes over
// while the one registered listener stays.
g.__moonletOnEvent = handleEvent;

/** Adds a host: runs the add or pair call and lists the host it answers with. */
export async function addHost(add: () => Promise<HostInfo>): Promise<void> {
  const before = useStore.getState().hosts;
  const info = await add();
  useStore.setState((s) => {
    // An entry reported while the call ran is newer than its answer; one that was listed before is not.
    const now = s.hosts[info.id];
    const reported = now && now !== before[info.id];
    return { hosts: { ...s.hosts, [info.id]: reported ? now : info } };
  });
}

export async function startStore() {
  if (g.__moonletStarted) return;
  g.__moonletStarted = true;
  setTermSettings(get().settings.term);
  await onDaemonEvent((e) => g.__moonletOnEvent?.(e));
  await onHostStatus((h) => {
    const prev = get().hosts[h.id];
    set((s) => ({ hosts: { ...s.hosts, [h.id]: h } }));
    if (h.status === "connected" && prev?.status !== "connected") void loadHost(h.id);
    if (recheckClaudeOnReconnect(h.id, prev?.status, h.status)) void checkClaudeVersion();
    if (recheckHostClaudeOnReconnect(h, prev?.status, !!useHostClaude.getState().hosts[h.id])) void checkHostClaude(h.id);
  });
  const hosts = await hostsApi.list();
  set({ hosts: Object.fromEntries(hosts.map((h) => [h.id, h])) });
  for (const h of hosts) if (h.status === "connected") void loadHost(h.id);

  void hostsApi.appInfo().then(({ version }) => set({ appVersion: version }), () => {});
  scheduleUpdateChecks(
    () => {
      void checkForUpdates();
      void checkClaudeVersion();
    },
    () => get().settings.autoUpdateCheck,
    checkRemoteClaude,
  );

  // Tauri cannot tell a notification click from any other activation, so
  // coming back soon after one offers the jump instead of doing it (A3).
  const prsDue = focusThrottle(15_000);
  window.addEventListener("focus", () => {
    if (prsDue(Date.now())) for (const h of Object.keys(get().sessions)) void refreshPrs(h);
    const la = get().lastAttention;
    if (la && Date.now() - la.at < 120_000) {
      set({ lastAttention: null });
      const info = get().terminals[la.host]?.[la.session];
      const ws = info?.session_id ? get().sessions[la.host]?.find((w) => w.id === info.session_id) : undefined;
      const place = info ? agentPlace(info, ws?.name) : null;
      toast(`${place?.label ?? "An agent"} needs attention`, "info", { label: "Go to", run: () => goToAgent(la.host, la.session) });
    }
  });
  setInterval(() => {
    for (const h of Object.keys(get().sessions)) void refreshPrs(h);
  }, 300_000);
  // Each host fetches at its own Git settings' interval (X55).
  setInterval(() => {
    for (const h of Object.keys(get().projects)) fetchBasesIfDue(h, Date.now());
  }, 30_000);
  setInterval(() => {
    for (const h of Object.keys(get().sessions)) void refreshPrs(h, { openOnly: true });
  }, 60_000);
  // Diffstats for background sessions.
  setInterval(() => {
    for (const h of Object.keys(get().sessions)) void pollBackgroundGit(h);
  }, 20_000);
}

export function updateSettings(patch: Partial<Settings>) {
  set((s) => ({ settings: { ...s.settings, ...patch } }));
}
