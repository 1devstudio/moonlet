import type { AgentState, Channel, ChannelRow, Project, Session, Teammate } from "./protocol";
import { dollars, limitCard, limitPicks } from "./team";

/** What a channel's row in the sidebar shows (X146). */
export interface ChannelRowView {
  label: string;
  /** Its projects' names, as "jaunt · reblnc". */
  projects: string;
  needsYou: boolean;
  unread: number;
  selected: boolean;
  /** Archived in the last 7 days: shown dimmed, still in place. */
  dimmed: boolean;
  /** Its state as a session's row shows one. */
  glyph: AgentState;
}

/** How long an archived channel keeps its place in the section, dimmed. */
export const ARCHIVED_IN_PLACE_MS = 7 * 24 * 60 * 60 * 1000;

/** Row `row` as the sidebar shows it at `now`, with `selected` the open channel's id. */
export function channelRowView(row: ChannelRow, projects: Pick<Project, "id" | "name">[], selected: string | null, now: number): ChannelRowView {
  const names = row.projects.flatMap((id) => projects.find((p) => p.id === id)?.name ?? []);
  return {
    label: `#${row.slug}`,
    projects: names.join(" · "),
    needsYou: row.needs_you,
    unread: row.unread,
    selected: row.id === selected,
    dimmed: row.state === "archived" && now - (row.at ?? 0) < ARCHIVED_IN_PLACE_MS,
    glyph: row.state_word === "active" ? "working" : row.state_word === "waiting_on_you" ? "blocked" : row.state_word === "done" ? "done" : "idle",
  };
}

/** The rows of the Channels section (X146), and those under "Archived (n)": archived more than 7 days before `now`. */
export function sidebarChannels(rows: ChannelRow[], now: number): { inPlace: ChannelRow[]; archived: ChannelRow[] } {
  const moved = (r: ChannelRow) => r.state === "archived" && now - (r.at ?? 0) >= ARCHIVED_IN_PLACE_MS;
  return { inPlace: rows.filter((r) => !moved(r)), archived: rows.filter(moved) };
}

/** The `#` mark's title on a session's row when it belongs to a channel (X146), such as "in #board-search". */
export function channelSessionMark(session: Pick<Session, "channel">, channels: Pick<Channel, "id" | "slug">[]): string | null {
  const c = session.channel ? channels.find((c) => c.id === session.channel) : undefined;
  return c ? `in #${c.slug}` : null;
}

/** The New channel dialog's fields. */
export interface ChannelForm {
  name: string;
  projects: string[];
  task: string;
  goal: string;
  teammates: string[];
}

/** The items whose name has `query` in it, for the New channel dialog's menus. */
export function named<T extends { name: string }>(items: readonly T[], query: string): T[] {
  const q = query.trim().toLowerCase();
  return items.filter((x) => x.name.toLowerCase().includes(q));
}

/** The Invite menu of a channel in `projects`: the workspace's teammates, those in it checked. `why` says of one that it may work in none of the projects; it can be invited all the same. */
export function inviteMenu(team: readonly Teammate[], ws: string, projects: string[], known: Pick<Project, "id" | "name">[], invited: readonly string[]): { id: string; name: string; checked: boolean; why: string | null }[] {
  const names = projects.map((id) => known.find((p) => p.id === id)?.name ?? id).join(" or ");
  const works = (t: Teammate) => projects.length === 0 || t.all_projects || projects.some((p) => t.project_ids.includes(p));
  return team.filter((t) => t.workspace === ws).map((t) => ({ id: t.id, name: t.name, checked: invited.includes(t.id), why: works(t) ? null : `Can't work in ${names}` }));
}

/** What `channel.create` gets from form `f`, or why it cannot be sent yet. */
export function createParams(ws: string, f: ChannelForm, team: readonly Teammate[]): { ok: true; params: { workspace: string; name: string; projects: string[]; goal: string; teammates: string[]; task: string | null } } | { ok: false; why: string } {
  const name = f.name.trim();
  // As the daemon's slug: only ASCII letters and digits count.
  if (!/[a-z0-9]/i.test(name)) return { ok: false, why: "A channel's name needs a letter or a digit" };
  // One let go since it was checked is not sent.
  const here = new Set(team.filter((t) => t.workspace === ws).map((t) => t.id));
  return { ok: true, params: { workspace: ws, name, projects: f.projects, goal: f.goal.trim(), teammates: f.teammates.filter((id) => here.has(id)), task: f.task.trim() || null } };
}

export interface ChannelSessionRow {
  id: string;
  name: string;
  /** The teammate that works it, or "You". */
  who: string;
  /** Agent and model, as "claude · opus". */
  agent: string;
  task: string | null;
  needsYou: boolean;
}

/** The Sessions tab of channel `channel` (X146): its live sessions, by project, and a summary line. */
export function channelSessions(sessions: readonly Session[], channel: string, projects: Pick<Project, "id" | "name">[], nameOf: (id: string) => string, state: (session: string) => AgentState | null): { summary: string; groups: { project: string; rows: ChannelSessionRow[] }[] } {
  const mine = sessions.filter((s) => s.channel === channel && !s.archived);
  const order = [...new Set(mine.map((s) => s.project_id))].sort((a, b) => projects.findIndex((p) => p.id === a) - projects.findIndex((p) => p.id === b));
  const groups = order.map((pid) => ({
    project: projects.find((p) => p.id === pid)?.name ?? pid,
    rows: mine
      .filter((s) => s.project_id === pid)
      .map((s) => ({ id: s.id, name: s.name, who: s.teammate ? nameOf(s.teammate) : "You", agent: [s.agent ?? "terminal", s.model].filter(Boolean).join(" · "), task: s.task?.key ?? null, needsYou: state(s.id) === "blocked" })),
  }));
  if (mine.length === 0) return { summary: "No sessions yet", groups };
  const count = (n: number, one: string) => `${n} ${one}${n === 1 ? "" : "s"}`;
  const mates = new Set(mine.flatMap((s) => s.teammate ?? [])).size;
  return { summary: `${count(mine.length, "session")} in ${count(groups.length, "project")} · ${count(mates, "teammate")}`, groups };
}

/** The feed's line on the channel's sessions at work now, given those; null when none is. */
export function runningLine(working: readonly Pick<Session, "id" | "name" | "teammate">[], nameOf: (id: string) => string): { text: string; rows: { id: string; name: string; who: string }[] } | null {
  if (working.length === 0) return null;
  return {
    text: `${working.length} session${working.length === 1 ? "" : "s"} running for this channel`,
    rows: working.map((s) => ({ id: s.id, name: s.name, who: s.teammate ? nameOf(s.teammate) : "You" })),
  };
}

/** Whether a wiki takes `name` as a folder or page, as the daemon's `is_wiki_slug`. */
const wikiName = (name: string) => /^[a-z0-9][a-z0-9-]{0,63}$/.test(name);
/** Pages named so would be files agents read their rules from, which the daemon refuses. */
const AGENT_FILES = ["claude", "agents", "gemini"];

/** The Close channel dialog: the wiki pages the summary goes to, what says that some wikis keep none, what happens where another page has the name, and the teammates that may rewrite it now (in it, not paused, not at their limit). */
export function closeView(c: Pick<Channel, "slug" | "projects" | "teammates" | "summary_pages">, known: Pick<Project, "id" | "name">[], team: readonly Teammate[]): { paths: string[]; unkept: string | null; taken: string | null; rewriters: { id: string; name: string }[] } {
  const rewriters = team.filter((t) => c.teammates.includes(t.id) && !t.paused && !t.at_limit).map((t) => ({ id: t.id, name: t.name }));
  const lost = "No wiki keeps this summary: copy it before you archive.";
  if (AGENT_FILES.includes(c.slug)) return { paths: [], unkept: `${lost} A page cannot be named ${c.slug}.`, taken: null, rewriters };
  const names = c.projects.flatMap((id) => known.find((p) => p.id === id)?.name ?? []);
  // Without a project the summary is the whole team's.
  const paths = c.projects.length ? names.filter(wikiName).map((name) => `projects/${name}/${c.slug}.md`) : [`team/${c.slug}.md`];
  // Its own page from an earlier close is written over; the daemon numbers past anyone else's.
  const taken = paths.every((path) => c.summary_pages?.includes(path)) ? null : `If another page has that name already, it stays, and the summary gets a number, as in ${c.slug}-2.md.`;
  const odd = names.filter((name) => !wikiName(name)).join(" and ");
  const rule = "wiki folder's name has only small letters, digits and hyphens";
  const unkept = !odd ? null : paths.length ? `${odd} gets no page: a ${rule}.` : `${lost} A ${rule}, unlike ${odd}.`;
  return { paths, unkept, taken, rewriters };
}

/** An archived channel's bar, "Archived 21 December · Summary in …", or null while it is active. */
export function archivedLine(c: Channel, date: (ms: number) => string): string | null {
  if (c.state !== "archived") return null;
  const paths = c.summary_pages ?? [];
  return [`Archived ${date(c.at ?? 0)}`, paths.length ? `Summary in ${paths.join(", ")}` : null].filter(Boolean).join(" · ");
}

export type ChannelBar = { kind: "runaway" | "stopped"; text: string } | { kind: "limit"; teammate: string; text: string; raise: string; raiseTo: number };

/** The bars above a channel's composer (X146): its runaway pause or Stop, and each of its teammates at the daily limit with the raise. None once archived. */
export function channelBars(c: Channel, team: readonly Teammate[]): ChannelBar[] {
  if (c.state === "archived") return [];
  const pause: ChannelBar[] = c.paused === "runaway" ? [{ kind: "runaway", text: "Teammates traded replies without you. Paused." }] : c.paused === "stopped" ? [{ kind: "stopped", text: "Stopped. Post to start it again." }] : [];
  const limits = team.flatMap((t): ChannelBar[] => {
    const card = c.teammates.includes(t.id) ? limitCard(t) : null;
    return card ? [{ kind: "limit", teammate: t.id, text: `${t.name} is at its daily limit · ${dollars(t.spent_today ?? 0)} of ${dollars(t.limit_today ?? 0)} spent today`, raise: card.raise, raiseTo: card.raiseTo }] : [];
  });
  return [...pause, ...limits];
}

const REPLY_LIMITS = [6, 12, 30] as const;

/** The picks of how many replies pause channel `c` (X146); null once archived, and from a daemon that cannot set it. */
export const replyPicks = (c: Channel) => (c.state === "archived" || c.pause_after === undefined ? null : limitPicks(c.pause_after, REPLY_LIMITS, String));

const DAY_MS = 24 * 60 * 60 * 1000;

/** The cards under teammate `mate`'s chat for the active channels it made in the last day: "Bob created #wiki-sync for you". */
export function createdCards(rows: readonly ChannelRow[], mate: string, team: readonly Teammate[], known: Pick<Project, "id" | "name">[], now: number): { id: string; title: string; projects: string; teammates: string; goal: string }[] {
  const nameOf = (id: string) => team.find((t) => t.id === id)?.name ?? [];
  return rows
    .filter((c) => c.state === "active" && c.created_by.kind === "teammate" && c.created_by.id === mate && now - c.created_at < DAY_MS)
    .map((c) => ({
      id: c.id,
      title: `${team.find((t) => t.id === mate)?.name ?? "A teammate"} created #${c.slug} for you`,
      projects: c.projects.flatMap((id) => known.find((p) => p.id === id)?.name ?? []).join(", "),
      teammates: c.teammates.flatMap(nameOf).join(", "),
      goal: c.goal,
    }));
}

/** What teammates write a channel called `name` as, as the daemon's `slug`: at most 40 lowercase letters, digits and single hyphens. */
export function channelSlug(name: string): string {
  // Only A to Z is lowered, as the daemon does: "K" (Kelvin) is no letter here.
  const words = name.replace(/[A-Z]/g, (c) => c.toLowerCase()).replace(/[^a-z0-9]+/g, "-");
  return words.replace(/^-/, "").slice(0, 40).replace(/-$/, "");
}
