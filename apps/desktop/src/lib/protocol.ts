// TypeScript mirror of crates/moonlet-proto/src/types.rs and methods.rs.
// Keep in sync with the Rust definitions.

export type AgentState = "idle" | "working" | "blocked" | "done" | "error";
export type TerminalKind = "agent" | "shell" | "run" | "setup";

export interface ExitInfo {
  code: number | null;
  signal: number | null;
}

export interface TerminalInfo {
  id: number;
  kind: TerminalKind;
  title: string;
  cwd: string;
  command: string[];
  session_id?: string;
  agent?: string;
  agent_state: AgentState;
  agent_message?: string;
  cols: number;
  rows: number;
  pid: number | null;
  exit?: ExitInfo;
  reported_cwd?: string;
  /** `node --version` on the shell's PATH (T8 chips). */
  node_version?: string;
  /** At a shell prompt (OSC 133); undefined until the shell reports marks. */
  prompt?: boolean;
  alt_screen?: boolean;
  /** Structured agent (X6): render the chat view, not a terminal. */
  chat?: boolean;
  /** Shell keeps its own prompt; no Blocks-mode editor (T7). */
  classic?: boolean;
  /** A design system's sync agent (X64) or a design's agent (X65). */
  design?: DesignTag;
  /** Running subagents of a chat terminal (X42). */
  subagents?: number;
  created_at: number;
  last_output_at: number;
}

/** What a Design mode agent works on (X64, X65): a design system's sync
 * agent, or a workspace design's agent. */
export interface DesignAgent {
  kind: "sync" | "design";
  workspace: string;
  /** The design system's or the design's slug. */
  slug: string;
  /** For `Design · <name>`. */
  name: string;
}

/** A terminal's design tag. `true` comes from a daemon before X65 entry 7a,
 * which marked only sync agents. */
export type DesignTag = DesignAgent | boolean;

export type ChatKind = "user" | "assistant" | "thinking" | "tool" | "system" | "error";
export type ToolStatus = "running" | "ok" | "error" | "denied";
/** `waiting_for_login`: in a daemon started at system start, until the user logs in (X113). */
export type ChatStatus = "idle" | "working" | "blocked" | "done" | "error" | "waiting_for_login";

export interface ToolCall {
  name: string;
  summary: string;
  input: unknown;
  output?: string | null;
  status: ToolStatus;
  diff?: string | null;
}

/** A chat an archived session had, kept with its transcript (X86). */
export interface ArchivedChat {
  id: number;
  title: string;
  agent: string;
  items: ChatItem[];
  /** How many of the oldest items the answer leaves out, because the session's chats are too long for one frame (X81). */
  left_out?: number;
}

/** The result of `session.history` (X86). */
export interface SessionHistory {
  chats: ArchivedChat[];
}

export interface ChatItem {
  id: string;
  kind: ChatKind;
  text: string;
  tool?: ToolCall | null;
  ts: number;
  partial?: boolean;
  /** On the final assistant message of a completed turn (X16). */
  turn?: TurnTime | null;
  /** On an `error` item: the agent's code for the cause, e.g. `authentication_failed`. */
  cause?: string | null;
}

/** When a turn started and ended, in ms since the epoch. */
export interface TurnTime {
  started_at: number;
  ended_at: number;
}

export interface PermissionAsk {
  id: string;
  tool: string;
  summary: string;
  input: unknown;
  reason?: string | null;
  can_always: boolean;
  diff?: string | null;
  /** When the agent asked, ms (X40). */
  asked_at?: number | null;
  /** The task id of the subagent that asks; absent for the main agent (X42). */
  agent?: string | null;
}

export type SubagentStatus = "running" | "done" | "failed" | "stopped";

/** A subagent the main agent launched with its `Agent` tool (X42). */
export interface Subagent {
  /** Claude's task id. */
  id: string;
  /** The `Agent` tool call that launched it. */
  tool_use_id: string;
  description: string;
  /** The subagent type, e.g. `general-purpose`. */
  kind?: string | null;
  /** The brief the main agent gave it. */
  prompt: string;
  status: SubagentStatus;
  started_at: number;
  ended_at?: number | null;
  /** How long it ran by Claude's count, once it ended. */
  duration_ms?: number | null;
  /** What it does now, e.g. "Running pnpm test". */
  activity?: string | null;
  tokens: number;
  tool_uses: number;
  model?: string | null;
  /** Its final message, once done. */
  report?: string | null;
  error?: string | null;
  /** Its latest tool calls, without their output. */
  tools: SubagentTool[];
}

/** One tool call of a subagent (X42). */
export interface SubagentTool {
  id: string;
  name: string;
  summary: string;
  status: ToolStatus;
  /** Lines added and removed by an edit. */
  added?: number | null;
  removed?: number | null;
}

/** A side question's answer from `chat.aside` (X49). */
export interface AsideAnswer {
  text: string;
  cost_usd: number;
  duration_ms: number;
}

/** A message waiting in the agent's queue (X49). */
export interface QueuedMessage {
  /** The uuid the message was sent to the agent with. */
  id: string;
  text: string;
  /** Send now was asked for it, and the agent has not read it yet. */
  sending?: boolean;
}

export interface ChatState {
  items: ChatItem[];
  pending: PermissionAsk[];
  status: ChatStatus;
  model?: string | null;
  effort?: string | null;
  mode?: string | null;
  cost_usd: number;
  input_tokens: number;
  output_tokens: number;
  turn_started_at?: number | null;
  agent_session?: string | null;
  slash_commands: string[];
  /** The agent's subagents (X29). */
  agents?: NamedItem[];
  /** Directories added with `chat.add_dir` (X29). */
  add_dirs?: string[];
  /** The agent's MCP servers; null until the agent has answered (X29). */
  mcp_servers?: McpServer[] | null;
  /** Messages sent during a turn that the agent has not read yet, oldest first (X49). */
  queued: QueuedMessage[];
  /** How full the agent's context window is; null until it has said (X34). */
  context?: ContextUsage | null;
  /** Subagents the agent launched, oldest first (X42). */
  subagents?: Subagent[];
  /** The transcript has a plan, for the Plan tab while the items are not in memory (X24). */
  has_plan?: boolean;
  /** The models the agent offers, from Claude Code's answer to `initialize`; empty until then (X105). */
  models?: ClaudeModel[];
  /** How many of the oldest items `chat.state` left out of its answer, the chat being too long for one; never in an event (X81). */
  left_out?: number;
}

/** A model Claude Code offers (X105). */
export interface ClaudeModel {
  /** What `--model` takes: an alias such as `fable`, or a full id. */
  value: string;
  /** Claude Code's name for it, such as "Fable 5.2". */
  label: string;
  description: string;
  /** The model the value stands for, such as `claude-fable-5-2`. */
  resolved: string;
  /** The effort levels it supports; empty when it has none. */
  efforts: string[];
}

/** A Claude account's usage limits, from Claude Code's `get_usage` (X115). */
export interface ClaudeUsage {
  /** The subscription, such as `pro`, `max` or `team`. */
  plan: string | null;
  /** The limits, in Claude Code's order. */
  limits: UsageLimit[];
  /** When Claude Code answered (ms). */
  at: number;
}

/** One usage limit (X115), such as the 5-hour session or a model's week. */
export interface UsageLimit {
  /** `session`, `weekly_all` or `weekly_scoped`. */
  kind: string;
  /** `session` or `weekly`. */
  group: string;
  /** The model a scoped limit counts, such as "Fable". */
  model: string | null;
  /** 0 to 100. */
  percent: number;
  /** `normal`, `warning` or `critical`. */
  severity: string;
  /** When it resets, ISO 8601. */
  resets_at: string | null;
}

/** The agent's context window, from Claude's `get_context_usage` (X34). */
export interface ContextUsage {
  used: number;
  max: number;
  /** Where the agent compacts on its own; null when auto-compact is off. */
  auto_compact_at?: number | null;
  categories: { name: string; tokens: number }[];
}

export interface McpServer {
  name: string;
  status: "connected" | "needs-auth" | "authing" | "failed" | "pending" | "disabled" | string;
  transport: string;
  endpoint?: string | null;
  scope?: string | null;
  error?: string | null;
  tools: string[];
  auth_url?: string | null;
}

export interface NamedItem {
  name: string;
  description: string;
}

export interface Project {
  id: string;
  name: string;
  path: string;
  base_branch: string;
  /** Absent from daemons older than X41. */
  identity?: ProjectIdentity;
}

/** The same repository on any machine (X41): normalized origin and root commit. */
export interface ProjectIdentity {
  origin: string | null;
  root: string | null;
}

/** gh on a host (X59). */
export interface GhStatus {
  installed: boolean;
  login: string | null;
}

/** A repository's details for the Add project card (X59); found through git, only `repo` and `default_branch`. */
export interface RepoInfo {
  repo: string;
  private: boolean | null;
  description: string | null;
  default_branch: string | null;
  pushed_at: string | null;
  /** gh's `diskUsage`, in KB. */
  disk_kb: number | null;
  /** The address git reached a project's origin at (X70); absent through gh. */
  url?: string;
}

/** One of the user's repositories (X59). */
export interface RepoSummary {
  repo: string;
  description: string | null;
  private: boolean;
  pushed_at: string | null;
  /** A project on the host already has it as `origin`. */
  added: boolean;
  /** The projects that have it, each with the ids of the sections that hold it (absent from older daemons). */
  projects?: { path: string; sections: string[] }[];
}

/** The folder a clone would go to (X59). */
export interface CloneTarget {
  path: string;
  exists: boolean;
  same_repo: boolean;
  branch: string | null;
  free_name: string;
}

export interface CloneJob {
  id: string;
  repo: string;
  path: string;
}

export type CloneStep = "counting" | "receiving" | "resolving";

/** `repo.clone_progress` (X59). */
export interface CloneProgress extends CloneJob {
  step: CloneStep;
  current: number;
  total: number;
  size: string | null;
  speed: string | null;
}

/** `repo.clone_done` (X59). */
export interface CloneDone extends CloneJob {
  project: Project | null;
  error: string | null;
  cancelled: boolean;
}

/** `daemon.info`, as the Git page reads it. */
export interface DaemonInfo {
  version: string;
  /** The user's home folder on the host. */
  home: string;
  /** The daemon's data folder (`~/.moonlet` or `$MOONLET_HOME`); absent before X55. */
  data_dir?: string;
}

/** `session.archive`'s result (X55); older daemons answer `true`. */
export interface SessionArchived {
  /** Why origin refused to delete the branch, if it did. */
  remote_error?: string | null;
}

/** What a session's process belongs to (X83). */
export type ProcessOrigin =
  | { kind: "terminal"; id: number; title: string }
  /** A Run tab's: a script the session runs. */
  | { kind: "run"; id: number; title: string }
  | { kind: "agent"; id: number; title: string }
  /** What it was left to on the host's system: "launchd" or "init". */
  | { kind: "leftover"; parent: string };

/** One process of a session (X83), named by its executable, never its arguments. */
export interface SessionProcess {
  pid: number;
  name: string;
  origin: ProcessOrigin;
  /** The tab's own: a terminal's shell or a chat's agent, which closing the tab ends. */
  tab: boolean;
  /** When it started as the kernel keeps it (microseconds since the epoch on
   * macOS, clock ticks since boot on Linux): what a Stop names, never shown. */
  start?: number;
  /** Milliseconds since the epoch, for showing: on Linux a clock change moves it. */
  started?: number;
  /** CPU time used so far. */
  cpu_ms?: number;
  /** Resident memory in bytes. */
  rss?: number;
}

/** `session.processes`' result (X83). */
export interface SessionProcesses {
  processes: SessionProcess[];
  /** launchd's processes working in the session's worktree. */
  leftovers: SessionProcess[];
}

/** A process to stop (X83): a pid, or a pid with the kernel's start it was
 * listed with, stopped only while that is still its start. */
export type ProcessRef = number | { pid: number; start: number };

/** `session.kill_processes`' params (X83): no `pids`, every process but the
 * tabs' own; an empty list, none. */
export interface SessionKillProcesses {
  id: string;
  pids?: ProcessRef[];
}

/** `session.kill_processes`' result (X83). */
export interface ProcessesKilled {
  ended: number[];
  /** Running, but not the session's processes nor its leftovers. */
  skipped: number[];
  /** No longer running: ended already, or the pid is another process's now. */
  gone: number[];
  /** Signalled, but still running when the call returned. */
  still_running: number[];
}

/** Work in a session that is only on its host (X55). */
export interface UnpushedWork {
  /** Uncommitted files with git's one-letter status (`M`, `A`, `D`, `R`, `?`). */
  files: { status: string; path: string }[];
  /** Commits not on origin. */
  commits: number;
  /** The branch's upstream, such as `origin/moonlet/fix`, if it has one. */
  upstream: string | null;
}

/** What a new Claude session starts with, kept in the account (X122); a
 * field is absent until set. */
export interface ClaudeDefaults {
  model?: string | null;
  effort?: string | null;
  mode?: string | null;
}

/** A host's Claude settings, kept by its daemon in `~/.moonlet/claude.toml` (X103). */
export interface ClaudeSettings {
  /** Every Claude the host starts gets `--chrome`, for the Claude in Chrome extension. */
  chrome: boolean;
}

/** A host's power settings, kept by its daemon in `~/.moonlet/power.toml` (X73). */
export interface PowerSettings {
  /** No idle sleep while an agent is mid-turn on the host (heavy runs hold it either way). */
  keep_awake: boolean;
}

/** A host's Git settings, kept by its daemon in `~/.moonlet/git.toml` (X55). */
export interface GitSettings {
  /** Put before every branch a new session derives from its name; empty for none. */
  branch_prefix: string;
  /** Where new session branches start: the local base, or `origin/<base>` after a fetch. */
  start_from: "local" | "origin";
  /** How the Commit dialog's "Stage all changes first" starts. */
  stage_all: boolean;
  /** How the Create pull request dialog's "Draft" starts. */
  draft_prs: boolean;
  /** What archiving a session does with its worktree folder. */
  archive_worktree: "remove" | "keep";
  /** What archiving a session does with its local branch. */
  archive_branch: "ask" | "keep" | "merged" | "always";
  /** Also delete a merged PR's branch on origin. */
  delete_remote_branch: boolean;
  /** Before archiving, list uncommitted files and commits not on origin. */
  warn_unpushed: boolean;
  /** How often projects fetch their base branch from origin; 0: manually. */
  fetch_minutes: number;
  /** Pull a base branch that is only behind origin without a click. */
  fast_forward_base: boolean;
  /** Archive a session by itself once its PR merges (X116). */
  archive_on_merge: boolean;
  /** With `archive_on_merge`, also once its PR is closed unmerged (X116). */
  archive_on_close: boolean;
  /** Send failed checks and reviews of PRs opened from now on to the session's Claude (X117). */
  auto_fix_prs: boolean;
  /** On a member, the account's archive fields its app asked of the central host that it has not taken yet, with the value asked (X55, X127); absent with none, and from a daemon before it. */
  asked?: Partial<Record<keyof GitSettings, unknown>>;
}

export interface ProjectConfig {
  setup?: string | null;
  run?: string | null;
  archive?: string | null;
  default_agent?: string | null;
  base_branch?: string | null;
  /** Put before new session branches here, over the host's (X55). */
  branch_prefix?: string | null;
  agents: Record<string, string>;
  /** Tracker projects this project's sessions start from, `<connection>/<key>` (X44). */
  trackers?: string[];
  /** Commands that may run on another machine, `[heavy]` (X62). */
  heavy?: HeavyConfig;
  /** Where session designs live in a worktree, `[design]` (X65), and
   *  whether they are kept in ~/.moonlet/design instead, `store` (X101). */
  design?: { dir?: string | null; store?: string | null };
}

/** Which workers may take a project's heavy commands (X62). */
export type HeavyOs = "any" | "macos" | "linux";

/** A project's `[heavy]` table (X62). */
export interface HeavyConfig {
  commands: string[];
  os: HeavyOs;
  env: string[];
  outputs: string[];
  /** A script run as root on each new cloud machine (X63); kept when the page saves the rest. */
  machine_setup?: string | null;
  /** Commands safe to run again when their machine goes away mid-run; kept when the page saves the rest. */
  rerun?: string[];
}

/** What the user approved of a project's heavy commands: both lists, together. */
export interface HeavyApproval {
  commands: string[];
  env: string[];
}

/** `heavy.get`: the project's `[heavy]` table and its approval. */
export interface HeavyInfo {
  config: HeavyConfig;
  approved: HeavyApproval | null;
  /** Why the table cannot be used; nothing is routed then. */
  error: string | null;
  /** The approval is kept in the account, for every member (X89); absent
   * from a host before X89. */
  account?: boolean;
}

/** A worker linked to the central host, from `worker.list` (X41, X62). */
export interface WorkerInfo {
  id: string;
  name: string;
  os: string;
  arch: string;
  cores: number;
  version: string;
  slots: number;
  /** It takes heavy commands. */
  heavy: boolean;
  connected_since: number;
  rtt_ms?: number | null;
  load?: number | null;
  /** What it runs for other hosts, from its last ping (X89). */
  running?: Serving[];
  /** Routed commands it runs now, for any host, from its last ping (X89). */
  used?: number | null;
}

/** A member's worker settings (X89), from `worker.settings`: whether it
 * takes other hosts' heavy commands, and its slots. */
export interface WorkerSettingsEntry {
  worker: string;
  name: string;
  heavy: boolean;
  slots: number;
}

/** A line with a heavy command that ran on the session's host instead of
 *  through moonlet, and why (X62), from `job.stayed` and its event. */
export interface JobStayed {
  session: string;
  at: number;
  command: string;
  why: string;
}

/** A routed command of a session (X62), from `job.list` and `job.changed`. */
export interface Job {
  id: string;
  session: string;
  command: string;
  tool_use_id?: string | null;
  state: JobState;
  started_at: number;
  ended_at?: number | null;
  phases: { name: string; took_ms?: number | null }[];
  timeline: { at: number; text: string; detail?: string | null }[];
  /** `kind`: mac, host, central or cloud. */
  worker?: { name: string; kind: string; load: number; cores: number; slot: number; slots: number; rtt_ms?: number | null; copy?: string | null } | null;
  brought: { path: string; added: number; removed: number }[];
  outputs: { path: string; bytes: number }[];
  leftovers: string[];
  leftovers_folder?: string | null;
  env: string[];
  summary?: string | null;
  output_bytes: number;
}

export type JobState =
  /** For a cloud machine (X63), or with `slot` for a free slot on any host (X62). */
  | { kind: "waiting"; for: string; slot?: boolean }
  | { kind: "running"; worker: string }
  | { kind: "bringing_back" }
  | { kind: "done"; exit: number }
  | { kind: "stopped"; exit: number }
  | { kind: "lost" };

/** Part of a job's output: stream 1 is stdout, 2 stderr. */
export interface JobChunk {
  stream: 1 | 2;
  text: string;
}

/** A settings field of a cloud provider (X63). */
export interface CloudField {
  name: string;
  label: string;
  secret: boolean;
  help: string;
}

export interface CloudKind {
  id: string;
  label: string;
  fields: CloudField[];
  /** It bills every started this many seconds (3600: by the hour). */
  billing_unit_secs?: number;
}

/** How cloud machines get a Tailscale key: one-off from the OAuth client, or a pasted auth key. */
export type TailscaleMode = "oauth" | "auth_key";

/** A project's cloud setting, by its identity key. */
export interface ProjectCloud {
  overflow: boolean;
  provider: string;
  type: string;
  location: string;
  image: string;
}

/** `cloud.get`: a secret field `x` shows as `has_x: true`, never its value. */
export interface CloudInfo {
  host_id: string;
  providers: Record<string, Record<string, string | boolean>>;
  tailscale: { mode: TailscaleMode; client_id: string; has_client_secret: boolean; has_auth_key: boolean; tag: string };
  idle_minutes: number;
  max_machines: number;
  max_hours_month: number;
  projects: Record<string, ProjectCloud>;
  kinds: CloudKind[];
  /** The central host's tailnet addresses (`ip:port`) where machines pair; left out by a daemon before 0.1.31. */
  listening?: string[];
  /** The port it listens on for the tailnet, also while that is off; left out before 0.1.31. */
  port?: number;
}

/** `cloud.set`: what changes; null removes a provider or project. */
export interface CloudSet {
  providers?: Record<string, Record<string, string | null> | null>;
  tailscale?: { mode?: TailscaleMode; auth_key?: string; client_id?: string; client_secret?: string; tag?: string };
  idle_minutes?: number;
  max_machines?: number;
  max_hours_month?: number;
  projects?: Record<string, ProjectCloud | null>;
}

export interface CloudStep {
  step: string;
  label: string;
  state: "pending" | "running" | "done" | "failed";
  took_ms?: number | null;
  error?: string | null;
}

/** A cloud machine (X63). */
export interface CloudMachine {
  id: string;
  name: string;
  project: string;
  project_key: string;
  provider: string;
  type: string;
  location: string;
  state: "creating" | "starting" | "ready" | "removing" | "removed" | "failed";
  since: number;
  steps: CloudStep[];
  deadline?: number | null;
  idle_until?: number | null;
  for_session?: string | null;
  /** Its routed commands running now or being prepared there, any host's. */
  running: number;
  /** Those commands; absent from a central host before members' counted. */
  runs?: CloudRun[];
  error?: string | null;
  error_since?: number | null;
  error_at?: number | null;
  reason?: string | null;
  /** Its worker's id in `worker.list`, once it has registered. */
  worker?: string | null;
}

/** A routed command on a cloud machine: `host` is the member whose
 * session it is (X89), `command` absent while its copy is prepared. */
export interface CloudRun {
  session: string;
  host?: string | null;
  command?: string | null;
  since: number;
}

export interface CloudMachines {
  machines: CloudMachine[];
  removed: CloudMachine[];
  hours_this_month: number;
  max_hours_month: number;
  max_machines: number;
}

/** `cloud.locations` (X63). */
export interface CloudLocation {
  name: string;
  label: string;
}

/** `cloud.images` (X63): `arch` as the provider's machine types give it. */
export interface CloudImage {
  name: string;
  label: string;
  arch: string;
}

export interface MachineType {
  name: string;
  cores: number;
  memory_gb: number;
  arch: string;
}

/** A routing copy's setup waiting for the user's approval (X62), from `exec.setups` and `exec.setup`. */
export interface ExecSetup {
  /** The routing copy here, or the account's record of the setup on the member `on` names (X60). */
  copy: string;
  /** The session's host's name; empty for another member's setup. */
  host: string;
  project: string;
  command: string;
  /** The member whose setup it is, by name, when not this Mac (X60). */
  on?: string | null;
  /** How it failed, when it ran and failed rather than waits (`exec.setups {all: true}`). */
  failed?: { exit: number; line: string } | null;
  /** Another member's setup already approved for the account, which runs there unasked once it hears. */
  approved?: boolean;
}

/** `exec.status` (X62): this machine, the routed commands going on, and why workers were skipped. */
export interface ExecStatus {
  host: { name: string; os: string; cores: number; load: number | null; slots: number; used: number };
  running: { job: string; session: string; command: string; worker: string; started_at: number }[];
  skips: { worker: string; project: string; reason: string; detail?: string | null }[];
  /** Commands this machine runs for its central host. */
  routed: number;
  /** Commands this machine runs for other hosts, for whom (X89). */
  serving?: Serving[];
}

/** A command a host runs for another host (X89). */
export interface Serving {
  host: string;
  session: string;
  command: string;
  started_at: number;
}

/** `.moonlet/config.toml` as the Project settings dialog edits it (X8). */
export interface ProjectConfigFile {
  path: string;
  exists: boolean;
  version: string;
  config: ProjectConfig;
  error?: string | null;
  default_branch: string;
}

export interface Session {
  id: string;
  project_id: string;
  name: string;
  /** Its heavy commands go to the project's cloud machine first (X63). */
  cloud?: boolean;
  /** The host its heavy commands go to first, by name or worker id, or
   *  `this` for its own (X144). */
  heavy_host?: string;
  branch: string;
  base: string;
  path: string;
  agent: string | null;
  archived: boolean;
  created_at: number;
  /** When it was archived (X86); absent on sessions archived before X86. */
  archived_at?: number | null;
  /** Its tabs when it was archived, started again by Restore (X86). */
  archived_restore?: { kind: string; title: string; agent: string | null }[];
  /** Its pull request's number, kept by the daemon. */
  pr?: number | null;
  /** The pull requests it opened, in the order they were linked (X140). */
  prs?: LinkedPr[];
  /** Numbers of PRs the user took out of `prs` (X140). */
  pr_unlinked?: number[];
  /** The workspace the session belongs to (X32). */
  workspace_id?: string | null;
  model?: string | null;
  effort?: string | null;
  /** The session whose agent started this one (X22). */
  spawned_by?: string | null;
  /** The teammate whose chat started this one (X127). */
  teammate?: string | null;
  /** The channel whose channel chat started it, or whose session did (X145). */
  channel?: string | null;
  /** The teammate the user took this session over from (X131). */
  taken_from?: string | null;
  /** The tracker issue linked by hand or started from (X46). */
  task?: TaskRef | null;
  /** The user unlinked the task: no linking from the branch or PR either (X46). */
  task_unlinked?: boolean;
  terminals: number[];
  layout: unknown;
  /** The member running its agent, for a session another member owns,
   *  listed by `session.list {copies: true}` (X72). */
  owner?: SessionOwner;
  /** The member it is kept on, by worker id, when pinned with Run only on… (X73). */
  pinned?: string | null;
  /** Shown first in its group: Pin to top (X112). */
  pinned_top?: boolean;
  /** The labels the user put on it, in the order given (X130). */
  labels?: SessionLabel[];
  /** The session of its project it is nested under: Move under (X112). */
  parent?: string | null;
  /** What archiving it when its PR merged did, or why it waits (X116). */
  auto_archive?: AutoArchive | null;
  /** Whether auto-fix covers its PR, and how it goes (X117). */
  auto_fix?: AutoFix | null;
}

/** Auto-fix of a session's PR (X117). */
export interface AutoFix {
  pr: number;
  on: boolean;
  /** Failed-checks messages since its checks last all passed. */
  tries: number;
  /** Stopped after too many tries. */
  stopped: boolean;
  /** Why it cannot run, such as no Claude chat in the session. */
  note?: string;
  /** What it last sent, and when (ms). */
  last?: { kind: "checks" | "review"; at: number } | null;
}

/** A session's archive when its PR merged or closed (X116). */
export interface AutoArchive {
  pr: number;
  state: "waiting" | "refused" | "failed" | "archived" | "restored";
  /** Why it waits, was refused or failed; once archived, why its branch
   * was not deleted on origin. */
  reason?: string;
  /** Merged, rather than closed without merging. */
  merged: boolean;
}

/** The member that owns a session another member lists (X72). */
export interface SessionOwner {
  worker: string;
  name: string;
  /** Whether its link to the listing host is up. */
  reachable: boolean;
  /** Since when its link has been down (ms since the epoch, X73); absent
   *  while it is up. */
  unreachable_since?: number;
  /** It told the listing host it is going to sleep and has not been back
   *  since (X73): its sessions continue there without the 30 s wait. A
   *  host from before never says so. */
  asleep?: boolean;
}

/** A tracker issue a session is linked to (X46). */
export interface TaskRef {
  /** The app's id for the tracker connection (X44). */
  connection: string;
  key: string;
  url: string;
}

/** A GitHub issue for Tasks mode (X44). */
/** An open GitHub Project (X50 Add a board): its Status options are the board's columns. */
export interface GhProject {
  id: string;
  owner: string;
  number: number;
  title: string;
  status_field: string | null;
  options: { id: string; name: string }[];
}

/** A new issue from a board column (X52): the issue, and its node id for a GitHub Project. */
export interface GhCreated {
  task: GhTask;
  node: string;
}

/** What the new-issue form offers for a repository (X52). */
export interface GhCreateChoices {
  me: string;
  people: string[];
  labels: string[];
  /** Whether gh's user can set assignees and labels; GitHub drops them otherwise. */
  can_set: boolean;
}

/** A GitHub Project as a board reads it (X50 Sync): its Status options and its items that are issues. */
export interface GhProjectBoard {
  id: string;
  status_field: string | null;
  options: { id: string; name: string }[];
  /** Its first number field's name; each item's `estimate` is its value there. */
  number_field?: string | null;
  items: { item: string; status: string | null; option?: string | null; estimate?: number | null; task: GhTask }[];
}

export interface GhTask {
  /** `owner/repo`. */
  repo: string;
  number: number;
  title: string;
  body: string;
  url: string;
  closed: boolean;
  /** `completed`, `not_planned`, `duplicate` or `reopened`. */
  state_reason: string | null;
  /** Logins. */
  assignees: string[];
  labels: string[];
  updated_ms: number;
  /** Pull requests in the same repository that close the issue. */
  closing_prs: number[];
}

/** A GitHub issue's comments (X66): oldest first, the newest 100, and whether it has more. */
export interface GhComments {
  comments: { id: string; /** `@login`; empty when GitHub gives none. */ author: string; /** Markdown. */ body: string; created_ms: number }[];
  more: boolean;
}

/** A linked git work tree of a project (X45). */
export interface Worktree {
  path: string;
  /** null on a detached HEAD. */
  branch: string | null;
  last_commit_ms: number;
}

/** A named, coloured scope with its own sections and sessions (X32). */
export interface Workspace {
  id: string;
  name: string;
  color: WorkspaceColor;
  /** Its sections, in sidebar order. */
  section_ids: string[];
  /** The Claude profile its sessions use (X33); null for the default. */
  claude_profile?: string | null;
  created_at: number;
  /** The member of the account that made it, as it calls itself (X68). */
  made_by?: string;
}

/** `account.get` (X68): the account a host shares, named after its central
 * host's worker id (its own when it has none), and that host's name. */
export interface AccountInfo {
  account: string;
  central: string | null;
  /** Hosts of the account whose clock is a minute or more off from this
   * host's: on a member, its central host; on a central host, its members.
   * Absent when none is, and from a daemon from before them. */
  clocks?: ClockOff[];
  /** Why this Mac's account does not sync with its central host now:
   * `too_large` once what the central host would send does not fit one
   * message. Absent while it syncs, and from a daemon from before it. */
  not_syncing?: string;
}

/** A host whose clock is off from this host's (X68). */
export interface ClockOff {
  /** Its worker id. */
  worker: string;
  /** Its name, as the account knows it. */
  name: string;
  /** How far its clock is ahead of this host's; negative when behind. */
  ahead_ms: number;
}

/** A Claude Code config folder (X33). */
export interface ClaudeProfile {
  id: string;
  name: string;
  path: string;
  created_at: number;
}

/** Who a profile is signed in as (`claude auth status`). */
export interface ProfileAccount {
  logged_in: boolean;
  email: string | null;
  org_name: string | null;
}

export interface ProfileInfo extends ClaudeProfile {
  /** Unknown until `profile.status` has run. */
  account: ProfileAccount | null;
  hooks_installed: boolean;
}

export type WorkspaceColor = "clay" | "blue" | "violet" | "sand" | "grey";

/** A label on a session (X130): a short name in one of the workspace colours. */
export interface SessionLabel {
  name: string;
  color: WorkspaceColor;
}

/** A long-lived agent of a workspace (X127): it answers in one chat and gets
 *  work done by starting sessions in the projects it may work in. */
export interface Teammate {
  id: string;
  workspace: string;
  name: string;
  role: string;
  /** The standing instructions its chat starts with. */
  instructions: string;
  color: WorkspaceColor;
  model?: string | null;
  effort?: string | null;
  mode?: string | null;
  /** The projects it may work in, when `all_projects` is off. */
  project_ids: string[];
  all_projects: boolean;
  paused: boolean;
  /** It may move tasks and comment on them, as the user, through the app. */
  board_changes?: boolean;
  /** Its chat answers the permission requests of the sessions it started (X137). */
  approves_sessions?: boolean;
  /** Its chat may change its own and its teammates' profiles and ask to hire (X141). */
  edits_team?: boolean;
  /** The permission mode of its own chat; none is Manual. */
  chat_mode?: string | null;
  /** Folders it may write files in, besides its own. */
  write_dirs?: string[];
  /** The connectors (MCP servers) whose tools its chat uses without asking. */
  connectors?: string[];
  /** The teammate it reports to (X131); none is the user. */
  reports_to?: string | null;
  /** What it does on its own (X132). */
  routines?: Routine[];
  /** The most sessions it runs at once, and dollars a day (X132); none is no limit. */
  max_sessions?: number | null;
  spend_per_day?: number | null;
  /** What it spent today, and the limit that counts today. */
  spent_today?: number;
  limit_today?: number | null;
  at_limit?: boolean;
  /** The routines skipped today at the limit, by name. */
  skipped_today?: string[];
  /** The sessions it asked for at its sessions limit, which wait for room (X138). */
  queue?: QueuedSession[];
  /** Its chat's terminal, once started. */
  chat?: number | null;
  hired_at: number;
  /** Whether this host runs its chat (X127): with team sync on, only its home does. Absent from a daemon before it: it does. */
  runs_here?: boolean;
  /** With team sync on, the name of the host that runs it (X127). */
  home_name?: string | null;
  /** With team sync on, the worker id of the host that runs it (X127). */
  home?: string | null;
  /** With team sync on, its home's number, which only goes up (X127); absent with none. */
  home_epoch?: number;
  /** With team sync on, why it runs nowhere yet, or not here although this is its home (X127). */
  home_wait?: HomeWait | null;
  /** With team sync on, how many of its projects this host has no copy of, so it cannot reach them here (X127). */
  projects_elsewhere?: number;
  /** With team sync on, the id of another teammate of its workspace with the same name, hired on another host while apart (X127): the app asks the user to let one go. */
  same_name?: string | null;
  /** With team sync on, its `MEMORY.md` here starts with the sync's marker line: a version changed on another host at once is set aside to merge (X127). */
  memory_set_aside?: boolean;
}

/** `team.move_home`'s answer (X127): the teammate as the central host lists it after the move, and, when its old home is offline, what that means. */
export interface TeamMoved {
  teammate: Teammate;
  note?: string;
}

/** What the card on a new home says the teammate may reach there, sent with `team.confirm_home` (X127). */
export type HomeAccess = Required<Pick<Teammate, "mode" | "chat_mode" | "project_ids" | "all_projects" | "connectors" | "max_sessions" | "spend_per_day">>;

/** Why a synced teammate does not run yet (X127): its first home waits for the central host, two hosts claimed it at once, its home moved here and waits for the user's confirmation on this Mac, another host became the central host since it had a home, so the user chooses one again (`unheard`: its last home has not heard of that; `by` took the role at `at`, ms), or its home is another member the central host does not reach now (since when, and whether it said it is going to sleep). */
export type HomeWait = "central" | "claims" | "confirm" | { choose: { unheard: boolean; by?: string | null; at: number } } | { away: { since: number; asleep: boolean } };

export type RoutineWhen = { kind: "schedule"; at: string } | { kind: "task"; board: string; column: string } | { kind: "session"; change: "pr_ready" | "pr_merged" };

/** Something a teammate does on its own (X132): a message in its chat. */
export interface Routine {
  /** Given by the daemon; empty for one being added. */
  id: string;
  name: string;
  on: boolean;
  when: RoutineWhen;
  text: string;
  working_days: boolean;
  last_ran?: number | null;
}

/** A file of a teammate's memory (X133), by its path in the memory folder. */
export interface MemoryFile {
  path: string;
  chars: number;
  limit?: number | null;
}

/** What a teammate's Memory tab lists (X133). */
export interface MemoryOverview {
  files: MemoryFile[];
  /** Newest first. */
  logs: MemoryFile[];
  notes: MemoryFile[];
  /** The nights whose `MEMORY.md` is kept, newest first. */
  nights: string[];
  /** `MEMORY.md` as it was before the last night. */
  last_night?: string | null;
  /** With team sync on: what the teammate's folder keeps on this host and
   *  never sends (off the allow list, a name not in ASCII, a day log past 90
   *  days), by path in the folder; a folder ends in `/`. */
  not_synced?: string[];
}

export interface MemoryHit {
  path: string;
  line: number;
  text: string;
}

/** `team.purge_folder` (X142 9b): a page of the workspace's wiki, or with
 *  none the whole wiki; with `kind: "team"` a file of its team folder,
 *  always named, such as `<teammate id>/memory/log/<day>.md` (X127). */
export interface TeamPurgeFolder {
  /** `wiki` when absent. */
  kind?: "wiki" | "team";
  workspace: string;
  path?: string;
}

/** The team's wiki of a workspace (X142): `team.wiki`. */
export interface WikiList {
  /** False when the wiki is given to no chat; `reason` says why. */
  available: boolean;
  reason?: "folders" | "path" | "contents" | "size";
  /** `index.md` first, then `team/`, then each project by name. */
  pages: WikiPage[];
  /** The wiki holds more than the 5,000 entries looked at, or than 4 MiB of pages. */
  more: boolean;
  /** Whether team files are on, so the wiki goes between the account's hosts (12); absent from a daemon from before it: not known. */
  team_files?: boolean;
  /** Whether the workspace's team is the same on every host (X127); absent from a daemon from before it: not known. */
  team_sync?: boolean;
  /** Whether team sync can be used on this host at all (X127); absent from a daemon from before it: not known. */
  team_sync_available?: boolean;
  /** On a member with team files on, while not in step with its central host (10a). */
  sync?: WikiSync;
  /** On the central host, its paired Macs not linked now (11). */
  offline_hosts?: { host: string; since: number }[];
  /** The copies set aside of pages changed on two hosts (7a). */
  set_aside?: WikiSetAside[];
  /** Files in the wiki no host sends, by path: names only, never to be opened (10a). */
  bad_names?: string[];
  /** The pages this host holds back from the sync, at most 100. */
  held?: WikiHeld[];
  /** While none of the wiki syncs, as it is past a cap on all of it: 64 MiB or 5,000. */
  past_cap?: "content" | "files";
}

/** A page held back from the sync: over 1 MB, or removed from every host by a purge while this one still has its copy. */
export interface WikiHeld {
  path: string;
  reason: "size" | "purged";
}

/** How a member's wiki stands with its central host (X142 10a). */
export interface WikiSync {
  state: "offline" | "catching_up";
  /** When it was last in step, ms; none if never since the daemon started. */
  since?: number;
  /** The central host's name; none from a build before. */
  host?: string;
}

/** A copy set aside, `conflicts/<id>.md`: the version of `page` that `host` made at `at` and that lost (7a). */
export interface WikiSetAside {
  id: string;
  page: string;
  host: string;
  at: number;
  /** Its page's mark was cleared: kept 30 days from then. */
  cleared?: boolean;
}

export interface WikiPage {
  /** In the wiki folder, such as `team/naming.md`. */
  path: string;
  group: "index" | "team" | "project";
  project?: string;
  /** Its first `# ` line in its first 4 KiB, one clean line of 120 characters at most, else its file name without `.md`. */
  title: string;
  /** When it last changed, ms since the epoch. */
  changed: number;
  /** The newest day, `YYYY-MM-DD`, starting a line of its History section (`## History` or the bold label `**History**`) in its first 64 KiB (U5). */
  history?: string;
  /** Not read into the host's wiki index yet (5f): titled by its file name, with no History day, and never shown stale until it is read. */
  pending?: boolean;
  /** Its Current part says `Permanent: yes` (5g): never shown stale. */
  permanent?: boolean;
  /** The host whose change is the page's latest, and when, ms (10a). */
  latest?: { host: string; at: number };
  /** Changed on two hosts at once: the id of a copy set aside (7a). */
  two_hosts?: string;
}

/** A wiki page, at most 1 MiB of it: `team.wiki_read`. */
export interface WikiText {
  text: string;
  changed: number;
  /** Over 1 MiB: `text` is its first MiB. */
  cut: boolean;
}

/** `team.wiki_search`: up to 50 lines, 3 a page. */
export interface WikiHits {
  hits: { path: string; line: number; text: string }[];
  /** More lines hold the query than are listed. */
  more: boolean;
}

/** A change to a task a teammate waits for the user to allow (X132). */
export interface BoardAsk {
  id: string;
  teammate: string;
  title: string;
  detail?: string;
  at: number;
}

/** A profile change that widens a teammate's reach, or a teammate to hire,
 *  an agent asked for and the user allows or denies (X141). */
export interface SettingsAsk {
  id: string;
  /** The teammate changed; empty for a hire. */
  teammate: string;
  workspace: string;
  /** "Billing export asks to hire Rhea". */
  title: string;
  /** The session or teammate that asked. */
  by: string;
  /** Each change as "Mode of Mira's chat: Manual → Auto"; text over
   *  several lines, such as instructions, as "Instructions of Mira:\n<Markdown>" (`askLine`). */
  lines: string[];
  at: number;
  /** With team sync on, the name of the host that runs the teammate changed, when that is another Mac (X127). */
  home_name?: string | null;
}

/** A session a teammate asked for at its sessions limit (X138). */
export interface QueuedSession {
  id: string;
  name: string;
  project_id: string;
  at: number;
}

/** Something a teammate did (X135): `text` reads after its name. */
export interface TeamEvent {
  at: number;
  teammate: string;
  text: string;
}

/** What one teammate asked another (X131), and the answer once given. */
export interface TeamAsk {
  id: string;
  workspace: string;
  /** The ids of the teammate that asked and of the one asked. */
  from: string;
  to: string;
  text: string;
  at: number;
  answer?: string | null;
  answered_at?: number | null;
}

/** Who wrote a post or made a channel (X145); moonlet writes system posts, shown as notices. */
export type Author = { kind: "user" } | { kind: "teammate"; id: string } | { kind: "moonlet" };

/** Why a channel wakes nobody for now (X145): a runaway pause, or the user's Stop. */
export type ChannelPause = "runaway" | "stopped";

/** A workspace-level conversation about one feature (X145). */
export interface Channel {
  id: string;
  workspace: string;
  name: string;
  /** What teammates write it as, without the `#`. */
  slug: string;
  /** Project ids, one or more. */
  projects: string[];
  goal: string;
  /** The channel's teammates, by id. */
  teammates: string[];
  /** The linked task's key, such as `SAN-3`. */
  task?: string | null;
  /** The tasks its teammates made from its chats. */
  tasks?: ChannelTask[];
  /** The wiki pages its last close wrote its summary to. */
  summary_pages?: string[];
  created_by: Author;
  created_at: number;
  state: "active" | "archived";
  /** When it was archived. */
  at?: number;
  /** The sequence number of its last post; 0 with none. */
  last_seq: number;
  paused?: ChannelPause | null;
  /** The sequence number the runaway count starts after. */
  run_from: number;
  /** How many posts its teammates make in a row without the user before it pauses; 0 is no limit. None from a daemon that cannot set it. */
  pause_after?: number;
}

export type PostKind = "message" | "ask" | "handoff" | "decision" | "blocker" | "done" | "side_talk" | "system";

/** One entry in a channel's feed (X145). */
export interface Post {
  id: string;
  channel: string;
  seq: number;
  author: Author;
  kind: PostKind;
  text: string;
  /** The teammates it is addressed to, by id. */
  to?: string[];
  /** An Ask's choices. */
  options?: string[];
  /** The channel's teammates it @mentions, by id. */
  mentions?: string[];
  /** The task keys it names, such as `SAN-15`. */
  task_keys?: string[];
  /** An Ask's or a Blocker's answer, once given. */
  answer?: Answer | null;
  /** Where a Decision stands. */
  decision?: DecisionState | null;
  /** The files attached to it. */
  files?: ChannelFile[];
  /** Asked aside, or the answer to such a message: the teammate's work went on. */
  aside?: boolean;
  /** Where in its chat in the channel a teammate wrote it. */
  work?: PostWork | null;
  at: number;
}

/** The place in a teammate's chat in a channel a post was written at (X145). */
export interface PostWork {
  chat: number;
  /** The chat's last item then. */
  item: string;
  /** When the turn it was written in started, ms. */
  started_at?: number | null;
}

/** How the user's post reaches a teammate at work (X145): after its step, at once, or aside. */
export type PostDelivery = "queue" | "now" | "aside";

/** A file attached to a post, stored once by its SHA-256 (X145). */
export interface ChannelFile {
  sha256: string;
  name: string;
  size: number;
}

/** The word a channel's row shows (X145). */
export type ChannelStateWord = "active" | "waiting_on_you" | "done";

/** A channel as its row in a sidebar shows it (X145). */
export interface ChannelRow extends Channel {
  state_word?: ChannelStateWord | null;
  needs_you: boolean;
  /** Teammates' posts after the user's read position. */
  unread: number;
  /** Whom the user's next message wakes when it names nobody, by id: whom the user last talked with. */
  follow_up?: string[];
  /** What its sessions wait for the user to allow, oldest first. */
  permissions?: ChannelPermission[];
  /** Its teammates' chats in it that work or wait for the user; those at rest, and all from an older daemon, are left out. */
  chats?: ChannelChatState[];
  /** Every teammate's chat in it, at rest or not; absent from an older daemon. */
  agent_chats?: { teammate: string; chat: number }[];
  /** The teammates whose ended chats in it are kept, by id, for `channel.history`. */
  kept_chats?: string[];
}

/** What a teammate's chat in a channel does now (X145). */
export interface ChannelChatState {
  teammate: string;
  state: "working" | "blocked";
}

/** What a channel's session, or a teammate's chat in the channel, waits on the user for (X145). Answered with `chat.permission`. */
export interface ChannelPermission {
  /** Empty for a teammate's chat in the channel, whose `session_name` is the channel's `#slug`. */
  session: string;
  session_name: string;
  /** The teammate that started the session; absent once the user took it over. */
  teammate?: string | null;
  /** The key of the session's task. */
  task?: string | null;
  /** The chat that asks. */
  terminal: number;
  ask: PermissionAsk;
}

/** What a channel keeps pinned (X145). The linked task's board state comes from the app's task snapshot. */
export interface ChannelPinned {
  goal: string;
  task?: string | null;
  /** Recorded Decisions, oldest first. */
  decisions: Post[];
  /** Asks and Blockers not answered yet, to the user or to a teammate. */
  open: Post[];
  /** What its chats and sessions cost today, in dollars. */
  spent_today?: number;
  /** The linked task, then those its teammates made or work on. */
  tasks?: ChannelTaskRow[];
}

/** Where the work on a channel's task is (X145), beside its board state. */
export type WorkState = "waiting" | "ready" | "claimed" | "blocked" | "completed" | "failed" | "canceled";

/** A task a teammate made from its chat in a channel (X145). */
export interface ChannelTask {
  /** Its connection and key: `linear:acme SAN-15`. */
  id: string;
  title: string;
  /** The teammate that made it. */
  owner: string;
  after?: string[];
}

export interface ChannelTaskRow {
  /** Its connection and key, or the key alone when no board has it. */
  id: string;
  key: string;
  title: string;
  /** The teammate that works on it, else the one that made it. */
  owner?: string | null;
  /** The tasks it waits for, by id. */
  after?: string[];
  state: WorkState;
  /** The channel's session on it. */
  session?: string | null;
}

/** A workspace's daily digest of its channels (X145), made at 8:00. */
export interface ChannelDigest {
  workspace: string;
  /** The day it was made for, as `2026-12-21`. */
  day: string;
  at: number;
  /** One per channel active, created or closed since the last digest. */
  lines: { channel: string; slug: string; text: string }[];
  /** What its channels cost the day before, in dollars, and how many of them cost anything. */
  spent?: number;
  spent_in?: number;
}

/** What `channel.close` returns (X145). */
export interface ChannelClosed {
  channel: Channel;
  /** The wiki pages written, such as `projects/jaunt/board-search.md`. */
  pages: string[];
  /** The channel's projects whose name cannot be a wiki folder's: their wiki got no page. */
  skipped: string[];
}

/** How an Ask or a Blocker was answered (X145): one of its options, or text. */
export interface Answer {
  by: Author;
  option?: string | null;
  text?: string | null;
  at: number;
}

/** A teammate's Decision is proposed until the user records or rejects it (X145). */
export type DecisionState =
  | { state: "proposed" }
  | { state: "recorded"; by: Author; at: number }
  | { state: "rejected"; by: Author; at: number };

/** `team.hire`. */
export interface TeamHire {
  workspace: string;
  name: string;
  role: string;
  instructions?: string;
  color?: WorkspaceColor;
  model?: string | null;
  effort?: string | null;
  mode?: string | null;
  project_ids?: string[];
  all_projects?: boolean;
}

/** A named set of projects shown as one sidebar block (X5's workspace, X32). */
export interface Section {
  id: string;
  name: string;
  project_ids: string[];
  view: SectionView;
  created_at: number;
  /** Projects the section holds on other members that this host lacks (X68). */
  missing?: ProjectIdentity[];
}

export interface SectionView {
  group_by: "project" | "task" | "status" | "none";
  sort_by: "recent" | "created" | "name";
  filter: string[];
}

export interface IssueRef {
  number: number;
  title: string;
  body: string;
  url: string;
  head_branch?: string | null;
}

export interface FileChange {
  path: string;
  old_path?: string;
  status: "added" | "modified" | "deleted" | "renamed" | "untracked" | "conflicted";
  staged: boolean;
  unstaged: boolean;
  additions: number;
  deletions: number;
  binary: boolean;
}

export interface GitStatus {
  branch: string | null;
  head: string | null;
  upstream: string | null;
  ahead: number;
  behind: number;
  against: string;
  /** Base that could not be resolved; the diff fell back to HEAD. */
  base_missing?: string;
  files: FileChange[];
  additions: number;
  deletions: number;
}

export interface FileVersions {
  original: string | null;
  modified: string | null;
  binary: boolean;
}

export interface Commit {
  sha: string;
  subject: string;
  author: string;
  time: number;
}

/** The project's base branch against `origin` (spec X13). */
export interface BaseStatus {
  branch: string;
  upstream: string;
  ahead: number;
  behind: number;
  /** Incoming commits, newest first, at most 20. */
  commits: Commit[];
  /** The work tree that has the branch checked out. */
  checkout: string | null;
  fetch_error: string | null;
}

export interface BasePull {
  pulled: number;
  head: string;
}

/** The `git.base_pulled` event: a `git.pull_base` on that host, by any
 *  client, moved this project's base branch (X13). */
export interface BasePulled extends BasePull {
  path: string;
  branch: string;
}

export interface DirEntry {
  name: string;
  path: string;
  is_dir: boolean;
  size: number;
  ignored: boolean;
}

/** `fs.duplicate`'s result (X98): the copy's path. */
export interface FsDuplicated {
  path: string;
}

/** `fs.delete`'s result (X98): moved to the Trash, or deleted for good. */
export interface FsDeleted {
  trashed: boolean;
}

export interface FileContent {
  path: string;
  content: string;
  binary: boolean;
  truncated: boolean;
  size: number;
}

export interface CheckRun {
  name: string;
  status: string;
  conclusion: string | null;
  url: string | null;
}

export interface PullRequest {
  number: number;
  url: string;
  state: string;
  title: string;
  checks: CheckRun[];
  review_decision: string | null;
  draft?: boolean;
  /** The PR branch's last commit; GitHub keeps it after a merge (X55). */
  head_oid?: string | null;
}

/** How a pull request got into a session's list (X140). */
export type PrLink = "created" | "found" | "manual";

/** A pull request the session opened (X140). */
export interface LinkedPr {
  number: number;
  url: string;
  how: PrLink;
  at: number;
}

/** A PR of a session's list with its state: `gh.session_prs` (X140). The
 *  state is `unknown` for one GitHub did not answer for. */
export type SessionPr = PullRequest & { how: PrLink };

/** A session's PR as the daemon last heard it from GitHub (X108). */
export interface KnownPr {
  pr: PullRequest | null;
  checked_at: number;
}

/** A GitHub stack of dependent PRs (spec X11); `prs` is bottom first. */
export interface PrStack {
  number: number;
  base: string;
  position: number;
  size: number;
  prs: StackPr[];
}

export interface StackPr {
  number: number;
  title: string;
  url: string;
  state: string;
  draft: boolean;
  branch: string;
}

export interface Attention {
  terminal: number;
  session_id: string | null;
  state: AgentState;
  title: string;
  message: string | null;
  /** From a design system's sync agent (X64) or a design's agent (X65). */
  design?: DesignTag;
}

/** An agent asks to read a terminal of its session (X31). `text` is
 * exactly what it gets on Allow. */
export interface ReadRequest {
  request_id: number;
  session_id: string;
  caller: number;
  agent?: string;
  terminal_id: number;
  title: string;
  command?: string;
  exit?: number;
  lines: number;
  text: string;
  /** When the agent asked, ms (X40). */
  asked_at?: number | null;
}

export interface HookStatus {
  claude_settings: string;
  claude_installed: boolean;
  claude_missing_events: string[];
  codex_config: string;
  codex_installed: boolean;
  codex_conflict: string | null;
  /** The `moonlet` skill is in place (X22); `*_installed` include it. */
  claude_skill?: boolean;
  codex_skill?: boolean;
}

export interface SearchHit {
  line: number;
  text: string;
}

export type HostStatus = "connecting" | "connected" | "reconnecting" | "needs_install" | "needs_update" | "refused" | "error";

/** How the desktop app reaches a host: its own daemon, SSH (R1) or the tailnet (X57). */
export type HostKind = "local" | "ssh" | "tailnet";

export interface HostInfo {
  id: string;
  label: string;
  remote: boolean;
  /** Set by the desktop app; the phone app does not send it. */
  kind?: HostKind;
  status: HostStatus;
  message: string | null;
  daemon_version: string | null;
  hostname: string | null;
  home: string | null;
  /** `macos` or `linux`, known for a tailnet host that needs an update (X58). */
  os?: string | null;
}

/** What paired: a phone (X39) or another Mac's app (X57). */
export type DeviceKind = "phone" | "desktop" | "cloud";

/** A paired device (X39, X57). */
export interface MobileDevice {
  id: string;
  name: string;
  kind: DeviceKind;
  created_at: number;
  last_seen: number | null;
  connected: boolean;
}

/** Phone access over Tailscale (X39). */
export interface MobileStatus {
  enabled: boolean;
  port: number;
  /** Tailscale runs and reports an address this Mac's interfaces have; also
   * true, with nothing listening, until Tailscale was asked ("Starting…"). */
  tailscale: boolean;
  /** No `tailscale` command was found to ask; absent means false. */
  tailscale_missing?: boolean;
  addresses: string[];
  /** Where the daemon listens for phones, `ip:port`; empty while off. */
  listening: string[];
  host: string;
  devices: MobileDevice[];
}

/** This Mac's link to its central host, from `link.get` (X41); never the token. */
export type LinkState =
  | { kind: "off" }
  | { kind: "connecting" }
  | { kind: "connected"; since: number }
  | { kind: "reconnecting" }
  | { kind: "needs_update"; daemon_version: string }
  | { kind: "refused" }
  | { kind: "error"; message: string };

export interface LinkInfo {
  central: { name: string; addrs: string[] } | null;
  /** `slots`: how many routed commands it runs at once (X62). */
  worker: { id: string; name: string; enabled: boolean; slots?: number };
  state: LinkState;
  /** Since when the central host has been out of reach (ms), while it is (X73). */
  unreachable_since?: number;
}

/** Where a live copy is (X60). */
export type CopyState =
  | { kind: "copying" }
  | { kind: "in_sync" }
  | { kind: "syncing"; files: number }
  | { kind: "waiting" }
  | { kind: "paused"; reason: string };

/** Where a copy's setup is (X60). */
export type SetupState = { kind: "needs_approval" } | { kind: "running" } | { kind: "done" } | { kind: "failed"; exit: number } | { kind: "skipped" };

/** A live copy on this Mac of a session on its central host, from this Mac's daemon (X60). */
export interface Copy {
  id: string;
  /** The central host's name, which is its host id in the app. */
  host: string;
  /** The session's id on the central host. */
  session: string;
  /** Where the copy is on this Mac; empty until it is made. */
  path: string;
  state: CopyState;
  /** The copy's setup: the command its `.moonlet/config.toml` has now, and
   * whether this exact command was approved for the project on this
   * central host, so Run setup again asks first when it was not. */
  setup: { state: SetupState; command: string; approved: boolean } | null;
  differs: string[];
  too_big: string[];
  diverged: { ahead: number; behind: number } | null;
}

/** What turning a copy off saved, relative to `folder` (X60). */
export interface SyncStopped {
  folder: string;
  leftovers: string[];
}

/** A card the last sync added, rewrote or removed (X64). */
export interface DesignSyncChange {
  path: string;
  change: "new" | "rewritten" | "removed";
  sources: string[];
}

/** One design system of a workspace, from `design.systems` (X64). */
export interface DesignSystem {
  slug: string;
  name: string;
  /** The source projects' folders. */
  sources: string[];
  synced_at: number | null;
  synced_commit: string | null;
  /** Component cards, not foundations or layouts. */
  cards: number;
  layouts: number;
  /** Source files changed since the last sync. */
  changed_sources: string[];
  check_problems: number;
  /** Proposed changes and orphaned cards waiting for the user. */
  to_settle: number;
  /** The step a running sync reported last. */
  step: DesignStep | null;
  step_summary: string | null;
  /** Each step the running sync reported, in step order, with its summary. */
  steps: { step: DesignStep; summary: string | null }[];
  /** A sync started and not yet recorded: its agent's turns are the sync's. */
  sync_running: boolean;
  /** Why the system could not be read. */
  error: string | null;
  /** Its sync agent's chat, once one was started. */
  agent: number | null;
  last_sync: DesignSyncChange[];
  /** What its sync agent waits for from the user. */
  needs_you: { kind: "question" | "approval"; text: string } | null;
  /** The member that owns it, when this host holds a copy (X71); null for
   *  the host's own, absent from a daemon before X71. */
  owner?: { worker: string; name: string } | null;
  /** Whether the owner's agent works on it now. */
  owner_agent?: boolean;
}

/** A sync's steps, in order (X64). */
export type DesignStep = "inventory" | "tokens" | "cards" | "layouts";

/** One card of a design system, from `design.cards` (X64). */
export interface DesignCard {
  group: string;
  name: string;
  /** Relative to the design system's folder. */
  path: string;
  /** Width and height. */
  viewport: [number, number];
  /** The source files it was made from, relative to their project. */
  source: string[];
  /** Its snippets' ids. */
  snippets: string[];
  /** Its `@dsCard` line. */
  marker: string;
  problems: { path: string; line: number; kind: string; message: string }[];
  /** Its sources changed since the last sync. */
  changed_sources: string[];
  /** The proposals a sync wrote beside it (it was edited by hand), relative to the system. */
  proposals: string[];
  edited_by_hand: boolean;
  /** Its sources are gone. */
  orphaned: boolean;
  /** An orphan the user keeps for now. */
  kept: boolean;
}

/** What a design system covers: the components that matter most, all of them, or none yet. */
export type DesignCover = "core" | "all" | "none";

/** `design.system.create`'s answer: the agent's chat, or why it did not start. */
export interface DesignSystemCreated {
  slug: string;
  agent: number | null;
  agent_error: string | null;
}

/** Where a design lives (X65): a workspace design with its own agent, a
 *  session design in a session's worktree, or a project design merged into
 *  a project's base branch, read only. */
export type DesignKind = "workspace" | "session" | "project";

/** A design as every design call names it (X65): a workspace design by its
 *  workspace, a session design by its session; beside the call's other fields. */
export type DesignRef = { workspace: string; slug: string } | { session: string; slug: string };

/** One design of a workspace, from `design.list` (X65). */
export interface Design {
  /** A workspace design's owner, when this host holds a copy (X71). */
  owner?: { worker: string; name: string } | null;
  owner_agent?: boolean;
  slug: string;
  name: string;
  kind: DesignKind;
  /** The design system's slug. */
  system: string;
  /** The design's folder. */
  path: string;
  /** What the user asked for when creating it; none from an older daemon. */
  brief?: string;
  /** The viewport it was last shown at, `WxH` in px; none from an older daemon. */
  viewport?: string;
  /** `index` first, then by name; a label from `design.toml` when it has one. */
  pages: { name: string; label: string | null }[];
  /** The newest change under `pages/`, ms; its creation before any page. */
  updated_at: number;
  open_comments: number;
  /** Its agent's chat while it is the design's, its state, and what it waits for. */
  agent: number | null;
  agent_state: AgentState | null;
  needs_you: { kind: "question" | "approval"; text: string } | null;
  /** Why the design could not be read. */
  error: string | null;
  /** A session design's session. */
  session?: string;
  /** A session design's or a project design's project. */
  project?: string;
  /** A workspace design built in a session (Build it), and its project. */
  built_in?: { session: string; project?: string };
  /** A session design whose design system was synced since it pinned it. */
  system_updated?: boolean;
  /** Shared with every workspace (X95): the library's, addressed as
   *  `{workspace: "library", slug}`. */
  shared?: boolean;
}

/** `design.system.update`'s answer: the new anchor, and the cards that
 *  changed since a session design's copy (X65). */
export interface DesignSystemUpdated {
  anchor: string | null;
  cards: { path: string; change: "new" | "changed" | "removed" }[];
}

/** A comment pinned on an element of a design's page, as `design.comments`
 *  gives it (X65). */
export interface DesignComment {
  /** Its number in the design, on its pin. */
  n: number;
  /** The page it is on (`index` for `pages/index.html`); "" in a pin that names none. */
  page: string;
  /** The element's `data-mid`. */
  mid: string;
  tag: string;
  /** Up to 60 characters of the element's text. */
  text: string;
  comment: string;
  /** When it was last sent to the chat, ms; null while not sent. */
  sent_at: number | null;
  state: "open" | "resolved";
}

/** What `design.comment.put` does: pins a new comment, changes a pin's
 *  comment (a changed one is not sent any more), or marks pins sent. */
export type CommentChange =
  | { new: { page: string; mid: string; tag: string; text: string; comment: string } }
  | { edit: { n: number; comment: string } }
  | { sent: { pins: { n: number; comment: string }[] } };

/** `design.page`: a design's page as the visual editor reads it, and its
 *  version, which `design.write_page` saves over (X65). */
export interface DesignPageText {
  html: string;
  version: string;
  /** Where the page's markup swallows the editor bridge, given only when
   *  asked with `parse` (X65 entry 13). Missing from an older daemon. */
  parse_error?: DesignParseError | null;
}

/** A page's first parse error: its line, 1-based, and what is wrong. */
export interface DesignParseError {
  line: number;
  message: string;
}

/** What took a design's snapshot (X65). */
export type SnapshotKind = "agent_turn" | "edits_by_hand" | "restored";

/** A snapshot of a design's pages/ and assets/, as `design.history` lists it
 *  (X65): `summary` says what changed ("Wrote git-a.html and git-b.html · 3
 *  pages"); a restore has none, and `from` names the snapshot it made current. */
export interface DesignSnapshot {
  n: number;
  /** When it was taken, in ms. */
  time: number;
  type: SnapshotKind;
  summary: string;
  from?: { n: number; time: number };
  /** Its pages, `index` first. */
  pages: string[];
}

/** `design.write_page`'s answer: the page's new version. */
export interface DesignPageWritten {
  version: string;
}

/** A design system's token (X64): `--space-4: 16px`, by family. */
export interface DesignToken {
  name: string;
  value: string;
  family: "color" | "spacing" | "typography" | "radius" | "shadow" | "other";
}

/** A card of a design system with its HTML, whose snippets the Palette inserts. */
export interface DesignKitCard {
  path: string;
  group: string;
  name: string;
  html: string;
}

/** `design.kit`: what the visual editor builds a design with from its own
 *  design system, its tokens and the cards that hold snippets (X65). */
export interface DesignKit {
  system: string;
  tokens: DesignToken[];
  cards: DesignKitCard[];
}

/** `design.create`'s answer: the design, and why its agent did not start. */
export interface DesignCreated extends Design {
  agent_error: string | null;
}

/** `design.agent.start`'s answer: the design, and whether an agent started,
 *  false when it was running already; an older daemon does not say. */
export interface DesignAgentStarted extends Design {
  started?: boolean;
}

/** `design.open`: show this design; with `spawned_by`, an agent started it,
 * and the app shows a toast instead of moving the focus (X65). */
export interface DesignOpen {
  workspace: string;
  slug: string;
  name: string;
  spawned_by?: number;
  /** With `spawned_by`, the agent's session; for a session design, its session. */
  session?: string;
  /** `session` for a session design. */
  kind?: DesignKind;
}

/** `design.changed`: files changed in a workspace's design folder (X64, X65). */
export interface DesignChanged {
  workspace: string;
  /** The design system they are in, if any. */
  system: string | null;
  /** The workspace design they are in, if any (X65); with `session`, that
   *  session's session design. */
  design?: string | null;
  /** The session of a session design whose files changed (X65). */
  session?: string;
  /** Relative to the design system's or the design's folder, else the workspace's. */
  paths: string[];
  /** The design system's or the design's folder itself changed: made,
   *  removed, or reported whole; not its record alone, which has no paths
   *  either. */
  whole?: boolean;
}

/** `sync.changed`: a copy, the paths that just started to differ, and why it went. */
export interface CopyChanged extends Copy {
  newly_differing?: string[];
  removed?: { reason: "stopped" | "archived" } & SyncStopped;
}

/** A one-time pairing code and the link its QR code holds (X39). */
export interface MobilePairing {
  code: string;
  url: string;
  expires_at: number;
  addresses: string[];
  host: string;
}

export interface FsChanged {
  root: string;
  paths: string[];
}

export const M = {
  daemonInfo: "daemon.info",
  terminalCreate: "terminal.create",
  terminalList: "terminal.list",
  terminalAttach: "terminal.attach",
  terminalDetach: "terminal.detach",
  terminalResize: "terminal.resize",
  terminalKill: "terminal.kill",
  terminalWrite: "terminal.write",
  terminalSearch: "terminal.search",
  terminalSetClassic: "terminal.set_classic",
  hooksStatus: "hooks.status",
  hooksInstall: "hooks.install",
  projectAdd: "project.add",
  projectList: "project.list",
  projectIdentity: "project.identity",
  projectRemove: "project.remove",
  projectConfig: "project.config",
  projectConfigFile: "project.config_file",
  projectSetConfig: "project.set_config",
  projectWorktrees: "project.worktrees",
  projectCopiedFilesGet: "project.copied_files.get",
  presenceActive: "presence.active",
  browserPending: "browser.pending",
  sessionCopiedFiles: "session.copied_files",
  browserRetry: "browser.retry",
  signinsList: "signins.list",
  signinsSet: "signins.set",
  signinsApprove: "signins.approve",
  signinsCheck: "signins.check",
  signinsRun: "signins.run",
  projectCopiedFilesSet: "project.copied_files.set",
  projectWorktreeRemove: "project.worktree_remove",
  sessionCreate: "session.create",
  sessionList: "session.list",
  /** X73: bring a session another member runs to this Mac. */
  sessionBring: "session.bring",
  /** X73: move a session to a member and keep it there. */
  sessionMove: "session.move",
  sessionUnpin: "session.unpin",
  /** X73: take a session while the central host is offline. */
  sessionTakeAnyway: "session.take_anyway",
  /** X73: the central host continues a session whose member is away. */
  sessionContinueHere: "session.continue_here",
  sessionReady: "session.ready",
  sessionArchive: "session.archive",
  sessionUnarchive: "session.unarchive",
  /** An archived session's kept chats, with their transcripts (X86). */
  sessionHistory: "session.history",
  sessionUpdate: "session.update",
  sessionFork: "session.fork",
  sessionRun: "session.run",
  /** X83: what a session's terminals and agents run, and what was left in its worktree. */
  sessionProcesses: "session.processes",
  /** X83: stops some of a session's processes, or all but its tabs' own. */
  sessionKillProcesses: "session.kill_processes",
  gitStatus: "git.status",
  gitFileVersions: "git.file_versions",
  gitDiff: "git.diff",
  gitStage: "git.stage",
  gitUnstage: "git.unstage",
  gitRevert: "git.revert",
  gitApplyPatch: "git.apply_patch",
  gitCommit: "git.commit",
  gitLog: "git.log",
  gitBranches: "git.branches",
  gitBaseStatus: "git.base_status",
  gitPullBase: "git.pull_base",
  gitOriginUrl: "git.origin_url",
  gitSettings: "git.settings",
  tasksSnapshot: "tasks.snapshot",
  tasksSetSnapshot: "tasks.set_snapshot",
  tasksRequest: "tasks.request",
  tasksAnswer: "tasks.answer",
  /** Whether the moonlet app is open on the daemon (X76): `{open}`. */
  tasksApp: "tasks.app",
  gitSetSettings: "git.set_settings",
  claudeSettings: "claude.settings",
  claudeSetSettings: "claude.set_settings",
  claudeDefaults: "claude.defaults",
  claudeSetDefaults: "claude.set_defaults",
  /** The host's power settings (X73): `{}` → `PowerSettings`. */
  powerSettings: "power.settings",
  /** A partial `PowerSettings` → the whole, as saved; applies at once (X73). */
  powerSetSettings: "power.set_settings",
  /** The models Claude Code offers in a workspace's Claude profile (X105): `{workspace?}` → `ClaudeModel[]`. */
  claudeModels: "claude.models",
  /** A Claude profile's usage limits (X115): `{workspace?, refresh?}` → `ClaudeUsage | null`. */
  claudeUsage: "claude.usage",
  /** Claude's slash commands for a project (X111): `{project_id, workspace?}` → names without `/`. */
  claudeCommands: "claude.commands",
  gitUnpushed: "git.unpushed",
  gitPush: "git.push",
  prCreate: "gh.pr_create",
  shellHistory: "shell.history",
  shellCommands: "shell.commands",
  ghPrs: "gh.prs",
  ghPrContext: "gh.pr_context",
  ghTasks: "gh.tasks",
  ghProjects: "gh.projects",
  ghProjectItems: "gh.project_items",
  ghCreateOptions: "gh.create_options",
  ghIssueCreate: "gh.issue_create",
  ghProjectAdd: "gh.project_add",
  ghProjectMove: "gh.project_move",
  ghScopes: "gh.scopes",
  ghTask: "gh.task",
  /** Find a task (X93): a repository's issues, open or closed, that gh's search finds. */
  ghSearch: "gh.search",
  ghTaskUpdate: "gh.task_update",
  ghIssueComments: "gh.issue_comments",
  ghIssueComment: "gh.issue_comment",
  ghWhoami: "gh.whoami",
  teamList: "team.list",
  teamHire: "team.hire",
  teamUpdate: "team.update",
  teamLetGo: "team.let_go",
  teamChat: "team.chat",
  teamConfirmHome: "team.confirm_home",
  teamMoveHome: "team.move_home",
  teamAsks: "team.asks",
  channelList: "channel.list",
  channelCreate: "channel.create",
  channelRead: "channel.read",
  channelPost: "channel.post",
  channelAnswer: "channel.answer",
  channelDecide: "channel.decide",
  channelPinned: "channel.pinned",
  channelHistory: "channel.history",
  channelStop: "channel.stop",
  channelResume: "channel.resume",
  channelDigest: "channel.digest",
  channelSummary: "channel.summary",
  channelClose: "channel.close",
  channelReopen: "channel.reopen",
  channelUpdate: "channel.update",
  channelMarkRead: "channel.mark_read",
  channelUploadBegin: "channel.upload_begin",
  channelUploadPart: "channel.upload_part",
  channelUploadFinish: "channel.upload_finish",
  channelAttachment: "channel.attachment",
  teamActivity: "team.activity",
  teamQueueCancel: "team.queue_cancel",
  teamMemory: "team.memory",
  teamMemoryRead: "team.memory_read",
  teamMemoryWrite: "team.memory_write",
  teamMemoryRestore: "team.memory_restore",
  teamMemorySearch: "team.memory_search",
  teamWiki: "team.wiki",
  teamWikiRead: "team.wiki_read",
  teamWikiSearch: "team.wiki_search",
  teamWikiRemoveCopy: "team.wiki_remove_copy",
  teamBoardAsks: "team.board_asks",
  teamBoardAnswer: "team.board_answer",
  teamSettingsAsks: "team.settings_asks",
  teamSettingsAnswer: "team.settings_answer",
  teamTakeOver: "team.take_over",
  workspaceList: "workspace.list",
  workspaceCreate: "workspace.create",
  workspaceUpdate: "workspace.update",
  workspaceDelete: "workspace.delete",
  workspaceMerge: "workspace.merge",
  accountGet: "account.get",
  profileList: "profile.list",
  profileCreate: "profile.create",
  profileUpdate: "profile.update",
  profileDelete: "profile.delete",
  profileStatus: "profile.status",
  claudeVersion: "claude.version",
  claudeUpdate: "claude.update",
  sectionList: "section.list",
  sectionCreate: "section.create",
  sectionUpdate: "section.update",
  sectionDelete: "section.delete",
  sectionMove: "section.move",
  sectionAddProject: "section.add_project",
  sectionRemoveProject: "section.remove_project",
  repoGhStatus: "repo.gh_status",
  repoLookup: "repo.lookup",
  repoList: "repo.list",
  repoCloneTarget: "repo.clone_target",
  repoClone: "repo.clone",
  repoCloneCancel: "repo.clone_cancel",
  prStatus: "gh.pr_status",
  prStack: "gh.pr_stack",
  prKnown: "gh.pr_known",
  sessionPrs: "gh.session_prs",
  sessionLinkPr: "session.link_pr",
  sessionUnlinkPr: "session.unlink_pr",
  ghAutoFix: "gh.auto_fix",
  fsList: "fs.list",
  fsFiles: "fs.files",
  fsRead: "fs.read",
  fsWrite: "fs.write",
  fsWriteInside: "fs.write_inside",
  /** File actions of the Files tab (X98), each inside `root`. */
  fsCreate: "fs.create",
  fsRename: "fs.rename",
  fsDuplicate: "fs.duplicate",
  fsDelete: "fs.delete",
  /** Whether `fs.delete` moves to a Trash on the host (X98). */
  fsHasTrash: "fs.has_trash",
  fsWatch: "fs.watch",
  fsUnwatch: "fs.unwatch",
  chatState: "chat.state",
  /** Every chat's state without its items (X40). */
  chatSummaries: "chat.summaries",
  chatSend: "chat.send",
  chatPermission: "chat.permission",
  chatInterrupt: "chat.interrupt",
  /** Stops one running subagent: `{ id, agent }` (X42). */
  chatStopAgent: "chat.stop_agent",
  /** Asks Claude to read a queued message now: `{ id, message? }` (X49). */
  chatSendNow: "chat.send_now",
  /** Takes a message out of Claude's queue: `{ id, message }` (X49). */
  chatUnqueue: "chat.unqueue",
  /** A side question answered from the conversation: `{ id, text }` → AsideAnswer (X49). */
  chatAside: "chat.aside",
  chatSettings: "chat.settings",
  chatAddDir: "chat.add_dir",
  chatMcp: "chat.mcp",
  terminalReadAnswer: "terminal.read_answer",
  terminalReadRequests: "terminal.read_requests",
  terminalReadGrants: "terminal.read_grants",
  terminalReadGrantClear: "terminal.read_grant_clear",
  mobileStatus: "mobile.status",
  mobileSetEnabled: "mobile.set_enabled",
  mobilePairStart: "mobile.pair_start",
  mobilePairCancel: "mobile.pair_cancel",
  mobileRevoke: "mobile.revoke",
  mobileHosts: "mobile.hosts",
  linkGet: "link.get",
  linkSet: "link.set",
  linkRetry: "link.retry",
  linkPair: "link.pair",
  syncStart: "sync.start",
  syncList: "sync.list",
  syncRetry: "sync.retry",
  syncResolve: "sync.resolve",
  syncUseCentralBranch: "sync.use_central_branch",
  syncStop: "sync.stop",
  syncRunSetup: "sync.run_setup",
  syncSkipSetup: "sync.skip_setup",
  syncProjectGet: "sync.project_get",
  syncProjectSet: "sync.project_set",
  syncDecline: "sync.decline",
  heavyGet: "heavy.get",
  heavySet: "heavy.set",
  heavyApprove: "heavy.approve",
  workerList: "worker.list",
  workerSettings: "worker.settings",
  workerSettingsSet: "worker.settings.set",
  execStatus: "exec.status",
  execSetups: "exec.setups",
  execAnswerSetup: "exec.answer_setup",
  cloudGet: "cloud.get",
  cloudSet: "cloud.set",
  cloudTypes: "cloud.types",
  cloudLocations: "cloud.locations",
  cloudImages: "cloud.images",
  cloudMachines: "cloud.machines",
  cloudUp: "cloud.up",
  cloudDown: "cloud.down",
  cloudCheck: "cloud.check",
  jobList: "job.list",
  jobStayed: "job.stayed",
  jobOutput: "job.output",
  jobStop: "job.stop",
  jobStopAll: "job.stop_all",
  jobRunHere: "job.run_here",
  jobRunOn: "job.run_on",
  sessionSetHeavyHost: "session.set_heavy_host",
  designSystems: "design.systems",
  designSystemCreate: "design.system.create",
  designSystemSync: "design.system.sync",
  designSystemRemove: "design.system.remove",
  designDetect: "design.detect",
  designFile: "design.file",
  designSettle: "design.settle",
  designCards: "design.cards",
  designCheck: "design.check",
  designList: "design.list",
  designComments: "design.comments",
  designCommentPut: "design.comment.put",
  designCommentResolve: "design.comment.resolve",
  designPage: "design.page",
  designWritePage: "design.write_page",
  designKit: "design.kit",
  designHistory: "design.history",
  designSnapshotRestore: "design.snapshot.restore",
  designCreate: "design.create",
  designRemove: "design.remove",
  designOpen: "design.open",
  designViewport: "design.viewport",
  designSystemUpdate: "design.system.update",
  designCopy: "design.copy",
  designMove: "design.move",
  designShare: "design.share",
  designUnshare: "design.unshare",
  designAdopt: "design.adopt",
  designAgentStart: "design.agent.start",
  // Artifacts (X114)
  artifactList: "artifact.list",
  artifactRead: "artifact.read",
  artifactSearch: "artifact.search",
  artifactRename: "artifact.rename",
  artifactEdit: "artifact.edit",
  artifactAttach: "artifact.attach",
  artifactCopy: "artifact.copy",
  artifactMove: "artifact.move",
  artifactUsed: "artifact.used",
} as const;

export const EV = {
  terminalCreated: "terminal.created",
  browserShow: "browser.show",
  filesKept: "files.kept",
  signinRunning: "signins.running",
  terminalUpdated: "terminal.updated",
  terminalExited: "terminal.exited",
  terminalRemoved: "terminal.removed",
  terminalResync: "terminal.resync",
  attention: "agent.attention",
  projectsChanged: "projects.changed",
  sessionsChanged: "sessions.changed",
  workspacesChanged: "workspaces.changed",
  teamChanged: "team.changed",
  channelChanged: "channel.changed",
  channelPost: "channel.post",
  accountInfo: "account.info",
  sectionsChanged: "sections.changed",
  profilesChanged: "profiles.changed",
  gitSettingsChanged: "git.settings_changed",
  /** A project's base branch was pulled on that host, by any client (X13). */
  gitBasePulled: "git.base_pulled",
  /** A workspace's board snapshot changed (X76). */
  tasksChanged: "tasks.changed",
  /** A phone asks the app to change tasks (X76). */
  tasksRequest: "tasks.request",
  /** The moonlet app opened or closed on the daemon (X76): `{open}`. */
  tasksApp: "tasks.app",
  claudeUpdateOutput: "claude.update_output",
  claudeUpdateDone: "claude.update_done",
  repoCloneProgress: "repo.clone_progress",
  repoCloneDone: "repo.clone_done",
  fsChanged: "fs.changed",
  chatItem: "chat.item",
  chatState: "chat.state",
  terminalReadRequest: "terminal.read_request",
  terminalReadDone: "terminal.read_done",
  terminalReadGrant: "terminal.read_grant",
  mobileChanged: "mobile.changed",
  mobilePaired: "mobile.paired",
  mobilePairEnded: "mobile.pair_ended",
  linkChanged: "link.changed",
  syncChanged: "sync.changed",
  workersChanged: "workers.changed",
  workerSettingsChanged: "worker.settings_changed",
  claudeDefaultsChanged: "claude.defaults_changed",
  heavyApprovalChanged: "heavy.approval_changed",
  jobChanged: "job.changed",
  jobStayed: "job.stayed",
  execSetup: "exec.setup",
  execSetupsChanged: "exec.setups_changed",
  cloudChanged: "cloud.changed",
  jobOutput: "job.output",
  designChanged: "design.changed",
  /** `{id}`: an artifact changed: a plan's new version, answer or name (X114). */
  artifactChanged: "artifact.changed",
  designOpen: "design.open",
} as const;

/**
 * What starts the daemon at login, from the `daemon_service` command: the
 * app's login item (X56), or in builds without one the plist that
 * `moonletd service` writes (S1b).
 */
export type DaemonService =
  | { mechanism: "login_item"; state: "enabled" | "requires_approval" | "not_registered" | "not_found" }
  | { mechanism: "plist"; state: "loaded" | "installed" | "not_installed"; plist: string };

/** moonletd at system start, before login (X113): the launch daemon plist
 * the app writes with an administrator's password, and what still stops
 * the Mac being useful before login. */
export interface DaemonBoot {
  state: "on" | "requires_approval" | "stale" | "left_behind" | "off";
  warnings: ("tailscale" | "filevault" | "auto_login")[];
}

/** A sign-in every member can run (X75). */
export interface SignIn {
  id: string;
  name: string;
  login: string;
  check: string;
}

/** Where an artifact changes (X114): a session, or a workspace. */
export interface ArtifactHome {
  workspace?: string;
  session?: string;
  project?: string;
  /** Its session is archived: it is read only. */
  archived?: boolean;
  /** A design merged into its project (a project design), read only. Set by the app. */
  merged?: boolean;
}

/** One version of a plan artifact (X114). */
export interface ArtifactVersion {
  n: number;
  state: "pending" | "approved" | "rejected" | "edited" | "saved";
  at: number;
}

/** A plan or a design, as the Artifacts list shows it (X114). */
export interface ArtifactInfo {
  /** `plan:<session>:<key>` or `design:<id>`. */
  id: string;
  kind: "plan" | "design";
  name: string;
  home: ArtifactHome;
  updated_at: number;
  version?: number;
  /** The sessions, other than its home, that refer to it. */
  used_by: string[];
}

/** An artifact with a plan's text and versions (X114). */
export interface ArtifactText {
  info: ArtifactInfo;
  text?: string;
  version?: number;
  versions: ArtifactVersion[];
}

/** An artifact a search found, and where (X114). */
export interface ArtifactMatch {
  id: string;
  field: "name" | "text" | "brief" | "label";
  /** The line the text was found on, cut around it. */
  snippet?: string;
}
