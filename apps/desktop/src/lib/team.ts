// Teammates (X127): the rows of the sidebar's Team section, the Hire
// dialog's checks, and who started a session.
import { offlineSince } from "./follow";
import { ago } from "./mobile";
import { centralHere } from "./wikiSync";
import { markdownHidesWords } from "./markdown";
import type { AgentState, BoardAsk, HomeAccess, Routine, SettingsAsk, RoutineWhen, Session, TeamAsk, TeamEvent, TeamHire, Teammate, WorkspaceColor } from "./protocol";

/** What a teammate's row ends with: an icon each. */
export type TeamEnd = "working" | "ask" | "rest" | "paused" | "limit";

export interface TeamRow {
  id: string;
  name: string;
  role: string;
  color: WorkspaceColor;
  initial: string;
  end: TeamEnd;
}

const initial = (name: string) => name.trim().charAt(0).toUpperCase();

function end(t: Teammate, state: AgentState | undefined, asks: boolean): TeamEnd {
  if (t.paused) return "paused";
  if (asks || state === "blocked") return "ask";
  if (t.at_limit) return "limit";
  if (state === "working") return "working";
  return "rest";
}

/** The Team section of `workspace`, in the order hired. `states` is each
 *  chat terminal's agent state. */
export function teamRows(
  team: readonly Teammate[],
  workspace: string,
  states: Readonly<Record<number, AgentState | undefined>>,
  boardAsks: readonly Pick<BoardAsk, "teammate">[] = [],
  settingsAsks: readonly Pick<SettingsAsk, "teammate">[] = [],
): TeamRow[] {
  const waits = (id: string) => boardAsks.some((a) => a.teammate === id) || settingsAsks.some((a) => a.teammate === id);
  return team
    .filter((t) => t.workspace === workspace)
    .map((t) => ({ id: t.id, name: t.name, role: t.role, color: t.color, initial: initial(t.name), end: end(t, t.chat == null ? undefined : states[t.chat], waits(t.id)) }));
}

/** What agents asked the user about the team (X141): a teammate's profile
 *  changes, shown under its chat, or a workspace's hires, shown on its
 *  team overview. */
export function profileAsks(asks: readonly SettingsAsk[], of: { teammate: string } | { workspace: string }): SettingsAsk[] {
  return "teammate" in of ? asks.filter((a) => a.teammate === of.teammate) : asks.filter((a) => a.teammate === "" && a.workspace === of.workspace);
}

/** One line of a profile ask (X141) whose value runs over several lines,
 *  "Instructions of Mira:\n…" as the daemon writes it, as its field and its
 *  Markdown; null for a one-line change, shown as it is. `hides` is set
 *  when Markdown would hide words the teammate still gets, so the card
 *  shows the text as it is. */
export function askLine(line: string): { label: string; markdown: string; hides: boolean } | null {
  const at = line.indexOf("\n");
  if (at < 0) return null;
  const markdown = line.slice(at + 1);
  return { label: line.slice(0, at).replace(/:$/, ""), markdown, hides: markdownHidesWords(markdown) };
}

/** What the Hire dialog holds. No project picked means all of them. */
export interface HireForm {
  name: string;
  role: string;
  instructions: string;
  color: WorkspaceColor;
  projects: string[];
  /** The permission mode of the sessions the teammate starts. */
  mode: string;
}

/** The modes a teammate's sessions may run in, the first picked at first. */
export const SESSION_MODES: readonly { id: string; label: string }[] = [
  { id: "acceptEdits", label: "Accept edits" },
  { id: "manual", label: "Manual" },
  { id: "auto", label: "Auto" },
];

/** The modes a teammate's own chat runs in. Manual asks before anything
 *  its rules do not allow; Accept edits writes in its folders unasked; Auto
 *  decides alone what is safe to run. */
export const CHAT_MODES: readonly { id: string; label: string }[] = [
  { id: "manual", label: "Manual" },
  { id: "acceptEdits", label: "Accept edits" },
  { id: "auto", label: "Auto" },
];

export const canHire = (f: Pick<HireForm, "name" | "role">) => !!f.name.trim() && !!f.role.trim();

export function hireParams(workspace: string, f: HireForm): TeamHire {
  return {
    workspace,
    name: f.name.trim(),
    role: f.role.trim(),
    instructions: f.instructions.trim(),
    color: f.color,
    project_ids: f.projects,
    all_projects: f.projects.length === 0,
    mode: f.mode,
  };
}

/** The teammate that started `s` and the line saying so; null for a session
 *  of the user's own. One let go is still named, greyed (X127): the
 *  session keeps its access until the user takes it over. */
export function startedBy(s: Pick<Session, "teammate" | "let_go_name">, team: readonly Teammate[]): { id: string; name: string; color: WorkspaceColor; initial: string; text: string; letGo: boolean } | null {
  const t = s.teammate ? team.find((m) => m.id === s.teammate) : undefined;
  if (t) return { id: t.id, name: t.name, color: t.color, initial: initial(t.name), text: `Started by ${t.name}`, letGo: false };
  if (!s.teammate || s.let_go_name == null) return null;
  const name = s.let_go_name;
  if (!name) return { id: s.teammate, name: "a teammate", color: "grey", initial: "?", text: "Started by a teammate who was let go. Take this session over first.", letGo: true };
  return { id: s.teammate, name, color: "grey", initial: initial(name), text: `Started by ${name}, who was let go. It keeps ${name}'s access.`, letGo: true };
}

/** The line under a teammate's name: role, workspace and who it reports to. */
export function teammateMeta(t: Teammate, workspace: string, team: readonly Teammate[]): string {
  const boss = t.reports_to ? team.find((m) => m.id === t.reports_to)?.name : undefined;
  return `${t.role} · ${workspace} workspace · reports to ${boss ?? "you"}`;
}

/** Whom `t` may report to (X131): the user, and each teammate of its
 *  workspace that does not report up to `t` itself. */
export function reportsOptions(t: Teammate, team: readonly Teammate[]): { id: string; label: string }[] {
  const reaches = (from: Teammate): boolean => {
    for (let at: Teammate | undefined = from, steps = 0; at && steps <= team.length; steps++) {
      if (at.id === t.id) return true;
      const up: string | null | undefined = at.reports_to;
      at = up ? team.find((m) => m.id === up) : undefined;
    }
    return false;
  };
  return [{ id: "", label: "You" }, ...team.filter((m) => m.workspace === t.workspace && !reaches(m)).map((m) => ({ id: m.id, label: m.name }))];
}

export interface WorkLine {
  id: string;
  title: string;
  sub: string;
  /** Still waiting for its answer. */
  open: boolean;
}

export interface TeammateWork {
  summary: string;
  sessions: { id: string; name: string; sub: string; needsYou: boolean }[];
  /** The sessions asked for at the limit, which wait for room (X138). */
  queued: { id: string; name: string; sub: string }[];
  /** Whom the teammate asked, and who asked it and still waits. */
  asked: WorkLine[];
  askedBy: WorkLine[];
}

const count = (n: number, one: string) => `${n} ${one}${n === 1 ? "" : "s"}`;

/** When what waits in teammate `t`'s queue starts (X138). */
export function queueHint(t: Teammate): string {
  if (t.paused) return `${t.name} is paused. These start once ${t.name} works again.`;
  if (t.at_limit) return `${t.name} reached its daily limit. These start once ${t.name} works again.`;
  return `${t.name} is at its sessions limit. These start as its sessions finish.`;
}

/** A teammate's Work tab (X131): the sessions it started and what it and
 *  its teammates asked each other. `states` is each terminal's agent state. */
export function teammateWork(t: Teammate, team: readonly Teammate[], sessions: readonly Session[], asks: readonly TeamAsk[], projects: readonly { id: string; name: string }[], states: Readonly<Record<number, AgentState | undefined>>): TeammateWork {
  const name = (id: string) => team.find((m) => m.id === id)?.name;
  const own = sessions
    .filter((s) => s.teammate === t.id && !s.archived)
    .map((s) => ({
      id: s.id,
      name: s.name,
      sub: [projects.find((p) => p.id === s.project_id)?.name, s.task?.key].filter(Boolean).join(" · "),
      needsYou: s.terminals.some((id) => states[id] === "blocked"),
    }));
  const line = (a: TeamAsk, other: string, answers: string): WorkLine => ({ id: a.id, title: `${other} · ${a.text}`, sub: a.answer ?? `Waiting for ${answers}'s answer`, open: a.answer == null });
  const asked = asks.flatMap((a) => {
    const to = a.from === t.id ? name(a.to) : undefined;
    return to ? [line(a, to, to)] : [];
  });
  const askedBy = asks.flatMap((a) => {
    const from = a.to === t.id && a.answer == null ? name(a.from) : undefined;
    return from ? [line(a, from, t.name)] : [];
  });
  const waiting = asked.filter((a) => a.open).length;
  const needs = own.filter((s) => s.needsYou).length;
  const queued = (t.queue ?? []).map((q) => ({ id: q.id, name: q.name, sub: projects.find((p) => p.id === q.project_id)?.name ?? "" }));
  const parts = [own.length ? count(own.length, "session") : "No sessions", queued.length ? `${queued.length} waiting` : "", waiting ? `${count(waiting, "teammate")} asked` : "", needs ? `${needs} need${needs === 1 ? "s" : ""} you` : "", t.spent_today ? `${dollars(t.spent_today)} today` : ""];
  return { summary: parts.filter(Boolean).join(" · "), sessions: own, queued, asked, askedBy };
}

/** What a row's end says. */
export const END_LABEL: Record<TeamEnd, string> = { working: "Working", ask: "Needs input", rest: "Resting", paused: "Paused", limit: "At the daily limit" };

export interface OverviewRow {
  id: string;
  name: string;
  color: WorkspaceColor;
  meta: string;
  /** Where it runs when not here, or what its home waits for (X127). */
  runs: string | null;
  /** What the user should look at: a same-name pair, a memory version set aside (X127). */
  marks: string[];
  state: string;
  needs: boolean;
  sessions: string;
  today: string;
}

/** The team overview of a workspace (X134): one line for the whole team
 *  and a row a teammate. A session runs while its agent works or waits
 *  for the user. */
export function teamOverview(
  team: readonly Teammate[],
  workspace: string,
  workspaceName: string,
  sessions: readonly Session[],
  states: Readonly<Record<number, AgentState | undefined>>,
  boardAsks: readonly Pick<BoardAsk, "teammate">[],
  settingsAsks: readonly Pick<SettingsAsk, "teammate">[] = [],
): { summary: string; rows: OverviewRow[] } {
  const mates = team.filter((t) => t.workspace === workspace);
  const ends = teamRows(team, workspace, states, boardAsks, settingsAsks);
  const runs = (s: Session) => s.terminals.some((id) => states[id] === "working" || states[id] === "blocked");
  let running = 0;
  const rows = mates.map((t, i) => {
    const own = sessions.filter((s) => s.teammate === t.id && !s.archived);
    const live = own.filter(runs).length;
    running += live;
    const boss = t.reports_to ? team.find((m) => m.id === t.reports_to)?.name : undefined;
    const spent = dollars(t.spent_today ?? 0);
    return {
      id: t.id,
      name: t.name,
      color: t.color,
      meta: `${t.role} · reports to ${boss ?? "you"}`,
      runs: homeWaitTitle(t),
      marks: teammateMarks(t),
      state: END_LABEL[ends[i].end],
      needs: ends[i].end === "ask",
      sessions: live ? `${live} running` : own.length ? `${own.length} idle` : "none",
      today: t.limit_today == null ? spent : `${spent} / ${dollars(t.limit_today)}`,
    };
  });
  const spent = mates.reduce((sum, t) => sum + (t.spent_today ?? 0), 0);
  const limited = mates.length > 0 && mates.every((t) => t.limit_today != null);
  const limit = mates.reduce((sum, t) => sum + (t.limit_today ?? 0), 0);
  const money = dollars(Math.round(spent * 100) / 100);
  const summary = [`${count(mates.length, "teammate")} in ${workspaceName}`, running ? `${count(running, "session")} running` : "No sessions running", limited ? `${money} of ${dollars(limit)} spent today` : `${money} spent today`].join(" · ");
  return { summary, rows };
}

export interface DayLine {
  key: string;
  time: string;
  name: string;
  color: WorkspaceColor;
  text: string;
}

/** What a workspace's team did (X135): the last thing each teammate did
 *  with how long ago, and today's lines, the newest first. */
export function teamDay(events: readonly TeamEvent[], team: readonly Teammate[], workspace: string, now: number): { last: Record<string, string>; feed: DayLine[] } {
  const mates = new Map(team.filter((t) => t.workspace === workspace).map((t) => [t.id, t]));
  const own = events.filter((e) => mates.has(e.teammate));
  const last: Record<string, string> = {};
  for (const e of own) last[e.teammate] = `${e.text} · ${ago(Math.max(0, now - e.at))}`;
  const today = new Date(now).toDateString();
  const feed = own
    .map((e, i) => ({ e, i }))
    .filter(({ e }) => new Date(e.at).toDateString() === today)
    .reverse()
    .map(({ e, i }) => {
      const t = mates.get(e.teammate)!;
      const d = new Date(e.at);
      return { key: String(i), time: `${d.getHours()}:${String(d.getMinutes()).padStart(2, "0")}`, name: t.name, color: t.color, text: e.text };
    });
  return { last, feed };
}

/** The teammates whose sessions work on a task, each once: the marks in
 *  its card's head. */
export function taskMates(sessions: readonly Pick<Session, "teammate">[], team: readonly Teammate[]): { id: string; name: string; color: WorkspaceColor; text: string }[] {
  const ids = [...new Set(sessions.flatMap((s) => (s.teammate ? [s.teammate] : [])))];
  return ids.flatMap((id) => {
    const t = team.find((m) => m.id === id);
    return t ? [{ id: t.id, name: t.name, color: t.color, text: `${t.name} works on this` }] : [];
  });
}

/** The chats Stop all interrupts (X131): the teammate's own and the agents
 *  of the sessions it started. */
export function stopTargets(t: Teammate, sessions: readonly Session[], isChat: (terminal: number) => boolean): number[] {
  const agents = sessions.filter((s) => s.teammate === t.id && !s.archived).flatMap((s) => s.terminals.filter(isChat));
  return [...(t.chat == null ? [] : [t.chat]), ...agents];
}

/** The roles the Hire dialog offers: each fills in the role and what the
 *  teammate does. Blank leaves both to the user. */
export const ROLE_TEMPLATES: readonly { role: string; hint: string; instructions: string }[] = [
  { role: "CTO", hint: "Plans and delegates", instructions: "You lead the team. Break each request into tasks, start a session for each in the right project, follow them, and report what is done and what is stuck. Never write the code yourself." },
  { role: "QA", hint: "Tests what is ready", instructions: "You are the team's QA. When work is ready for testing, start a session on its branch that runs the app and the tests and tries to break the feature. Report what you found. Never fix the code yourself: send it back with clear steps." },
  { role: "Designer", hint: "Designs before code", instructions: "You are the team's designer. For work that changes what the user sees, start a session that prototypes it as a design first, and hand the design to whoever builds it." },
  { role: "DB expert", hint: "Schemas, migrations", instructions: "You are the team's database expert. Review schema changes and migrations for safety and speed, by starting sessions that read and test them, and say plainly what must change before they run." },
  { role: "Frontend", hint: "Builds the UI", instructions: "You are the team's frontend engineer. Get UI work done by starting sessions in the frontend projects, one per task, and follow each until its pull request is ready for review." },
  { role: "Backend", hint: "Builds the services", instructions: "You are the team's backend engineer. Get service and API work done by starting sessions in the backend projects, one per task, and follow each until its pull request is ready for review." },
  { role: "Reviewer", hint: "Reviews pull requests", instructions: "You review the team's pull requests. For each one, start a session that reads the change and runs its tests, and report the problems worth fixing, most serious first." },
  { role: "Blank", hint: "Write your own", instructions: "" },
];

const COLORS: readonly WorkspaceColor[] = ["violet", "sand", "blue", "grey", "clay"];

/** The mark colour of a workspace's next teammate, it having `count` already. */
export const nextColor = (count: number): WorkspaceColor => COLORS[count % COLORS.length];

/** The projects a workspace's sections hold, each once, in sidebar order:
 *  what the Hire dialog offers. */
export function workspaceProjects<P extends { id: string }>(ws: { section_ids: string[] }, sections: readonly { id: string; project_ids: string[] }[], projects: readonly P[]): P[] {
  const ids = [...new Set(ws.section_ids.flatMap((id) => sections.find((sec) => sec.id === id)?.project_ids ?? []))];
  return ids.flatMap((id) => projects.find((p) => p.id === id) ?? []);
}

/** The form once a role is picked: its role and what it does filled in, or
 *  both left to the user for Blank. */
export function withTemplate(f: HireForm, role: string): HireForm {
  const t = ROLE_TEMPLATES.find((r) => r.role === role);
  if (!t) return f;
  return { ...f, role: t.role === "Blank" ? "" : t.role, instructions: t.instructions };
}

/** Whether the app asks the daemon for the teammate's chat: when it has
 *  none, or the one recorded is no terminal any more (`known`), unless
 *  paused, or it runs on another host (X127). */
export const chatToStart = (t: Teammate, known: boolean): boolean => !t.paused && t.runs_here !== false && !(t.chat != null && known);

/** What a synced teammate's row marks for the user (X127): two of one
 *  name hired on two hosts while apart, of which one should go, and a
 *  `MEMORY.md` changed on two hosts at once. */
export function teammateMarks(t: Pick<Teammate, "name" | "same_name" | "memory_set_aside">): string[] {
  return [...(t.same_name ? [`Two teammates are called ${t.name}: let one go`] : []), ...(t.memory_set_aside ? ["MEMORY.md was changed on two hosts: the other version waits to be merged"] : [])];
}

/** What the chat's place says when this host does not run the teammate
 *  (X127): where it runs, and since when its home is away, or what its
 *  home waits for; null where it runs. */
export function homeWaitTitle(t: Teammate): string | null {
  if (t.home_wait === "central") return "Waiting for the central host";
  if (t.home_wait === "claims") return `Two hosts claim ${t.name}: choose its home on the central host`;
  if (t.home_wait === "confirm") return "Waiting for your confirmation on this Mac";
  const home = t.home_name ?? "another host";
  if (typeof t.home_wait === "object" && t.home_wait && "choose" in t.home_wait) return `${t.name} waits: choose where it runs. Last on ${home}.`;
  if (typeof t.home_wait === "object" && t.home_wait) return `Runs on ${home}, ${t.home_wait.away.asleep ? "asleep" : "offline"} since ${offlineSince(t.home_wait.away.since)}`;
  if (t.runs_here === false) return `Runs on ${home}`;
  return null;
}

/** What a wait for the user's choice of a home says (X127). */
const chooses = (t: Teammate) => (typeof t.home_wait === "object" && t.home_wait && "choose" in t.home_wait ? t.home_wait.choose : null);

export type HomeCard = { title: string; lines: string[]; epoch: number; access: HomeAccess };

/** The card on a teammate's new home (X127): what it may reach on this
 *  Mac, of `projects` (this host's), for the user to confirm with its home
 *  number and `access`, or, at number 0, to choose this Mac with Run here.
 *  Only in that Mac's own app (`onThisMac`): no other app may confirm it. */
export function confirmCard(t: Teammate, projects: readonly { id: string; name: string }[], onThisMac: boolean): HomeCard | null {
  const choose = chooses(t);
  if ((t.home_wait !== "confirm" && !choose) || !onThisMac) return null;
  const here = t.project_ids.flatMap((id) => projects.find((p) => p.id === id)?.name ?? []);
  const elsewhere = t.projects_elsewhere ?? 0;
  const connectors = t.connectors ?? [];
  return {
    title: `Confirm what ${t.name} may reach on this Mac`,
    lines: [
      t.all_projects ? "Projects: every project of its workspace" : `Projects here: ${here.length > 0 ? here.join(", ") : "none"}`,
      ...(elsewhere > 0 ? [`${elsewhere} ${elsewhere === 1 ? "project is" : "projects are"} not on this Mac`] : []),
      `Connectors: ${connectors.length > 0 ? connectors.join(", ") : "none"}`,
      `Chat: ${CHAT_MODES.find((m) => m.id === chatMode(t))?.label} · sessions: ${SESSION_MODES.find((m) => m.id === sessionMode(t))?.label}`,
      `Limits: ${[t.max_sessions && `${t.max_sessions} sessions at once`, t.spend_per_day && `${dollars(t.spend_per_day)} a day`].filter(Boolean).join(" · ") || "none"}`,
      "Write folders: none. They start empty on a new home.",
      ...(choose?.by ? [`${choose.by} took the role of central host at ${offlineSince(choose.at)}`] : []),
      ...(choose?.unheard ? [`Last on ${t.home_name ?? "another host"}, which has not heard of the change yet: it may still run ${t.name} there until it does.`] : []),
    ],
    epoch: t.home_epoch ?? 0,
    access: { mode: t.mode ?? null, chat_mode: t.chat_mode ?? null, project_ids: t.project_ids, all_projects: t.all_projects, connectors, max_sessions: t.max_sessions ?? null, spend_per_day: t.spend_per_day ?? null },
  };
}

/** Where the app sends Move here for teammate `t` as `host` lists it
 *  (X127): the central host, which alone moves a home, as this app reaches
 *  it: `host` itself when it is the central host, else another host of
 *  the same account the app is connected to ({@link centralHere}). Offered
 *  for a teammate whose home is another host, or that two hosts claimed;
 *  null otherwise, and where the app reaches no central host. */
export function moveHere(t: Teammate, host: string, s: Parameters<typeof centralHere>[2]): string | null {
  const elsewhere = t.home_wait === "claims" || (t.runs_here === false && t.home != null && t.home_wait !== "confirm" && t.home_wait !== "central");
  return elsewhere ? centralFor(t, host, s) : null;
}

/** The central host as this app reaches it, null when it does not. */
export const centralFor = (t: Pick<Teammate, "workspace">, host: string, s: Parameters<typeof centralHere>[2]) => (s.accounts[host]?.central === null ? host : centralHere(host, t.workspace, s));

/** Why Run here is off (X127). */
export const runHereOff = (name: string, central: string | null): string | undefined => (central ? undefined : `This app does not reach the central host now, which gives ${name} its home`);

/** What the app says when Move here failed (X127): a home that moved since
 *  the app read it (`stale`), or the central host's reason. */
export function moveFailed(e: unknown, name: string): string {
  const code = e && typeof e === "object" && "code" in e ? String(e.code) : null;
  if (code === "stale") return `${name}'s home changed meanwhile`;
  return `${name} did not move: ${e && typeof e === "object" && "message" in e ? String(e.message) : String(e)}`;
}

/** The line an ask card adds for a teammate whose home is another Mac
 *  (X127, X141); null for one that runs here, and for a hire. */
export const askHome = (ask: SettingsAsk): string | null => (ask.home_name ? `Runs on ${ask.home_name}. Its access is changed there or on the central host.` : null);

/** A change `team.update` takes. `routine` adds (an empty id) or changes
 *  one routine by its id, and `delete_routine` deletes one: a synced
 *  teammate's routines change one at a time (X127). */
export type TeamPatch = { id: string } & Partial<Pick<Teammate, "name" | "role" | "instructions" | "mode" | "project_ids" | "all_projects" | "paused" | "board_changes" | "approves_sessions" | "edits_team" | "chat_mode" | "write_dirs" | "connectors" | "reports_to" | "routines" | "max_sessions" | "spend_per_day">> & { raise_today?: number; routine?: Routine; delete_routine?: string };

/** Whether teammate `t` is of a workspace whose team is the same on every
 *  host (X127): only then does it have a home, or wait for one. */
export const isSynced = (t: Pick<Teammate, "home" | "home_wait">): boolean => t.home != null || t.home_wait != null;

/** Who approves what the teammate's sessions ask (X137): the user, or the
 *  teammate's own chat. */
export function approvalPicks(t: Pick<Teammate, "name" | "approves_sessions">): { value: "you" | "teammate"; options: { id: "you" | "teammate"; label: string }[]; hint: string } {
  return {
    value: t.approves_sessions ? "teammate" : "you",
    options: [
      { id: "you", label: "You" },
      { id: "teammate", label: t.name },
    ],
    hint: `Permission requests from sessions ${t.name} started.`,
  };
}

export const approvalPatch = (t: Pick<Teammate, "id">, pick: string): TeamPatch => ({ id: t.id, approves_sessions: pick === "teammate" });

/** The same on the phone, which shows it and does not change it. */
export const approvalLine = (t: Pick<Teammate, "name" | "approves_sessions">): string => `${t.approves_sessions ? `${t.name} approves what its sessions ask` : `You approve what ${t.name}'s sessions ask`}. Change it on the Mac.`;

/** The Profile's switch per project of the workspace: on where the teammate
 *  may work, and locked on while it may work in every project. */
export function projectSwitches(t: Teammate, projects: readonly { id: string; name: string }[]): { id: string; name: string; on: boolean; locked: boolean; hint: string | undefined }[] {
  return projects.map((p) => {
    const on = t.all_projects || t.project_ids.includes(p.id);
    return { id: p.id, name: p.name, on, locked: t.all_projects, hint: on ? undefined : "No access" };
  });
}

/** Dollars as the user reads them: `$20`, or `$4.12` when there are cents. */
export const dollars = (usd: number): string => (Number.isInteger(usd) ? `$${usd}` : `$${usd.toFixed(2)}`);

/** A time of day as the user wrote it, as `9:00`; null when it is none. */
export function timeOfDay(at: string): string | null {
  const m = /^(\d{1,2}):(\d{2})$/.exec(at.trim());
  if (!m || Number(m[1]) > 23 || Number(m[2]) > 59) return null;
  return `${Number(m[1])}:${m[2]}`;
}

const SESSION_CHANGES: Record<string, string> = { pr_ready: "When a session's pull request is ready.", pr_merged: "When a session's pull request merges." };

/** When a routine runs, as its card says. */
export function routineWhen(r: Pick<Routine, "when" | "working_days">): string {
  const w = r.when;
  if (w.kind === "schedule") return `${r.working_days ? "Weekdays" : "Every day"} at ${w.at}.`;
  const days = r.working_days ? " On working days." : "";
  if (w.kind === "task") return `When a task lands in ${w.column} on ${w.board}.${days}`;
  return `${SESSION_CHANGES[w.change] ?? "When a session changes."}${days}`;
}

/** What the New routine dialog holds. */
export interface RoutineForm {
  /** The routine edited; empty for a new one. */
  id: string;
  name: string;
  kind: RoutineWhen["kind"];
  board: string;
  column: string;
  change: "pr_ready" | "pr_merged";
  at: string;
  text: string;
  workingDays: boolean;
}

export const emptyRoutine = (board = "", column = ""): RoutineForm => ({ id: "", name: "", kind: "task", board, column, change: "pr_ready", at: "9:00", text: "", workingDays: true });

/** The form to edit routine `r`. */
export function routineForm(r: Routine): RoutineForm {
  const w = r.when;
  return {
    ...emptyRoutine(),
    id: r.id,
    name: r.name,
    kind: w.kind,
    text: r.text,
    workingDays: r.working_days,
    ...(w.kind === "task" ? { board: w.board, column: w.column } : w.kind === "schedule" ? { at: w.at } : { change: w.change }),
  };
}

/** The routine the form makes; null while something is missing. */
export function routineOf(f: RoutineForm, on = true): Routine | null {
  if (!f.name.trim() || !f.text.trim()) return null;
  let when: RoutineWhen;
  if (f.kind === "schedule") {
    const at = timeOfDay(f.at);
    if (!at) return null;
    when = { kind: "schedule", at };
  } else if (f.kind === "task") {
    if (!f.board.trim() || !f.column.trim()) return null;
    when = { kind: "task", board: f.board.trim(), column: f.column.trim() };
  } else when = { kind: "session", change: f.change };
  return { id: f.id, name: f.name.trim(), on, when, text: f.text.trim(), working_days: f.workingDays };
}

/** The teammate's routines with `r` added, or put in place of the one it
 *  edits. A synced teammate's goes alone, by its id (X127): the whole list
 *  as this app last read it would delete one another host made since. */
export function withRoutine(t: Teammate, r: Routine): TeamPatch {
  const all = t.routines ?? [];
  const was = r.id ? all.find((o) => o.id === r.id) : undefined;
  const made = was ? { ...r, on: was.on } : r;
  if (isSynced(t)) return { id: t.id, routine: made };
  return { id: t.id, routines: was ? all.map((o) => (o.id === r.id ? made : o)) : [...all, r] };
}

export const withoutRoutine = (t: Teammate, id: string): TeamPatch => (isSynced(t) ? { id: t.id, delete_routine: id } : { id: t.id, routines: (t.routines ?? []).filter((r) => r.id !== id) });

export function routineSwitched(t: Teammate, id: string, on: boolean): TeamPatch {
  const all = t.routines ?? [];
  const r = all.find((o) => o.id === id);
  if (isSynced(t) && r) return { id: t.id, routine: { ...r, on } };
  return { id: t.id, routines: all.map((o) => (o.id === id ? { ...o, on } : o)) };
}

/** The picks of a limit: the usual ones, the current one when it is none of
 *  them, and No limit (0). */
export function limitPicks(current: number | null | undefined, usual: readonly number[], label: (n: number) => string): { value: number; label: string; on: boolean }[] {
  const now = current ?? 0;
  const values = [...new Set([...usual, ...(now ? [now] : [])])].sort((a, b) => a - b);
  return [...values.map((v) => ({ value: v, label: label(v), on: v === now })), { value: 0, label: "No limit", on: now === 0 }];
}

export const SESSION_LIMITS = [4, 8] as const;
export const SPEND_LIMITS = [20, 50] as const;

/** The card shown while a teammate is at its daily limit; null otherwise. */
export function limitCard(t: Teammate): { title: string; line: string; raiseTo: number; raise: string } | null {
  if (!t.at_limit || t.limit_today == null) return null;
  const skipped = (t.skipped_today ?? []).map((n) => `"${n}" skipped`);
  const raiseTo = t.limit_today < 50 ? 50 : t.limit_today * 2;
  return {
    title: "Daily limit reached",
    line: [`${dollars(t.spent_today ?? 0)} of ${dollars(t.limit_today)} spent today`, ...skipped].join(" · "),
    raiseTo,
    raise: `Raise to ${dollars(raiseTo)} for today`,
  };
}

/** The line under a teammate's chat saying why it rests; null when it works. */
export function teammateNotice(t: Teammate): string | null {
  if (t.paused) return "Paused · routines do not run, messages wait";
  if (t.at_limit) return "Stopped at the daily limit";
  if (chooses(t)) return `${homeWaitTitle(t)} Messages wait.`;
  return null;
}

/** The team with `patch` applied to its teammate: the app shows a change
 *  before the daemon confirms it, so two quick changes do not undo each
 *  other. One routine changes in place, or goes; one added waits for the
 *  daemon's id. */
export function patched(team: readonly Teammate[], patch: TeamPatch): Teammate[] {
  const { routine, delete_routine, raise_today: _, ...fields } = patch;
  return team.map((t) => {
    if (t.id !== patch.id) return t;
    let routines = fields.routines ?? t.routines;
    if (delete_routine !== undefined) routines = (routines ?? []).filter((r) => r.id !== delete_routine);
    if (routine?.id) routines = (routines ?? []).map((r) => (r.id === routine.id ? routine : r));
    return { ...t, ...fields, ...(routines !== undefined && { routines }) };
  });
}

/** The mode the Profile shows: a teammate hired with none has its sessions
 *  run in Manual at most. */
export const sessionMode = (t: Teammate): string => t.mode ?? "manual";

/** The mode of the teammate's own chat, as the Profile shows it. */
export const chatMode = (t: Teammate): string => t.chat_mode ?? "manual";

/** The Profile's switch per connector: the chat's MCP servers by name, and
 *  any the teammate was given that the chat does not list now, kept on. */
export function connectorSwitches(t: Teammate, servers: readonly { name: string; status: string }[] | null | undefined, asking = false): { name: string; on: boolean; hint: string | undefined }[] {
  const given = t.connectors ?? [];
  const listed = (servers ?? []).map((s) => ({ name: s.name, on: given.includes(s.name), hint: s.status === "connected" ? undefined : s.status === "needs-auth" ? "Needs sign-in" : "Not connected" }));
  // While the chat is asked, nothing is known about what it lists.
  const gone = given.filter((n) => !listed.some((l) => l.name === n)).map((name) => ({ name, on: true, hint: servers == null && t.chat != null && asking ? `Asking ${t.name}'s chat` : "Not in this chat now" }));
  return [...listed, ...gone].sort((a, b) => a.name.localeCompare(b.name));
}

/** What the Profile says when it lists no connector. `asking` holds for a
 *  moment after the chat was asked: one whose agent rests never answers. */
export function noConnectors(t: Teammate, servers: readonly unknown[] | null | undefined, asking = false): string {
  if (t.chat == null) return `They show once ${t.name}'s chat has started.`;
  if (servers != null) return "Claude has none set up in this chat.";
  return asking ? `Asking ${t.name}'s chat for its connectors.` : `${t.name}'s chat lists none now.`;
}

/** Turns one connector's switch. */
export function toggleConnector(t: Teammate, name: string): TeamPatch {
  const given = t.connectors ?? [];
  return { id: t.id, connectors: given.includes(name) ? given.filter((n) => n !== name) : [...given, name] };
}

/** What the mode lets the teammate's chat do without asking. */
export function chatModeHint(name: string, mode: string): string {
  if (mode === "auto") return `${name} decides alone what is safe to run. A command ${name} runs can write outside its folders.`;
  if (mode === "acceptEdits") return `${name} also runs file commands such as mkdir and mv in its folders without asking.`;
  return `${name} asks before anything but its moonlet commands, reading the web and writing in its folders.`;
}

const folder = (path: string) => path.trim().replace(/(.)\/+$/, "$1");

/** Gives the teammate one more folder to write in: nothing for an empty
 *  path or a folder it already has. */
export function addWriteDir(t: Teammate, path: string): TeamPatch | null {
  const dir = folder(path);
  const now = t.write_dirs ?? [];
  if (!dir || now.some((d) => folder(d) === dir)) return null;
  return { id: t.id, write_dirs: [...now, dir] };
}

export const removeWriteDir = (t: Teammate, path: string): TeamPatch => ({ id: t.id, write_dirs: (t.write_dirs ?? []).filter((d) => d !== path) });

/** Turns one project's switch, the list kept in the workspace's order. */
export function toggleProject(t: Teammate, projects: readonly { id: string }[], id: string): TeamPatch {
  const on = new Set(t.project_ids);
  if (!on.delete(id)) on.add(id);
  return { id: t.id, project_ids: projects.map((p) => p.id).filter((p) => on.has(p)) };
}

/** Every project, new ones too; turned off, the teammate keeps the ones there now. */
export function setAllProjects(t: Teammate, projects: readonly { id: string }[], all: boolean): TeamPatch {
  return all ? { id: t.id, all_projects: true } : { id: t.id, all_projects: false, project_ids: projects.map((p) => p.id) };
}

/** What leaving a Profile field saves: nothing when unchanged, or when a
 *  name or a role is left empty. */
export function profileEdit(t: Teammate, field: "name" | "role" | "instructions", value: string): TeamPatch | null {
  const v = value.trim();
  if (v === t[field] || (!v && field !== "instructions")) return null;
  return { id: t.id, [field]: v };
}
