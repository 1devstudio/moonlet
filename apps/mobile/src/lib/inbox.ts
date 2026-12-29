// The Inbox (X40): what needs the user across every connected host.

import { agentPlace } from "@desktop/lib/alerts";
import { digestLines, digestSpend, inboxGroups } from "@desktop/lib/channelInbox";
import { askText } from "@desktop/lib/askText";
import { planOf } from "@desktop/lib/chat";
import { askerName } from "@desktop/lib/subagents";
import type { AgentState, BoardAsk, ChannelDigest, ChannelRow, DesignTag, HostStatus, PermissionAsk, Post, ReadRequest, Session, Teammate } from "@desktop/lib/protocol";
import type { WorkspaceRef } from "@desktop/lib/workspaces";
import type { HostData, Screen } from "./app";
import { postHead } from "./channelView";
import { inShown } from "./workspaceChoices";

export type CardKind = "permission" | "plan" | "question" | "read" | "setup" | "board" | "channel";

/** A copy's setup waiting for the user's approval on a Mac (X60, X62). */
export interface SetupAsk {
  copy: string;
  /** The exact command, as `sync.run_setup` must name it. */
  command: string;
  message: string;
}

export interface InboxCard {
  kind: CardKind;
  key: string;
  host: string;
  hostLabel: string;
  /** Reached through a Mac over SSH. */
  remote: boolean;
  /** The chat terminal that asks, or the terminal that wants to read. */
  terminal: number;
  session: Session | null;
  /** The session's name, "Design · <name>" for a design's agent (X65),
   * else the terminal's title. */
  title: string;
  project: string | null;
  agent: string | null;
  askedAt: number | null;
  ask?: PermissionAsk;
  /** What `ask` wants to run, whole. */
  command?: string;
  /** The subagent that asks (X42); null for the main agent. */
  asker?: string | null;
  read?: ReadRequest;
  setup?: SetupAsk;
  /** The teammate whose own chat asks, or that waits to change a task (X134). */
  teammate?: string;
  board?: BoardAsk;
  /** What a channel waits for (X147): a post, or what `ask` says one of its sessions wants to use. */
  channel?: { id: string; slug: string; type: string; who: string; post?: Post };
}

/** A host's channels, and the posts read of them by channel id (X147). */
export interface HostChannels {
  rows: readonly ChannelRow[];
  posts: Readonly<Record<string, readonly Post[]>>;
}

/** A host's teammates and the task changes they wait for (X134). */
export interface HostTeam {
  team: readonly Teammate[];
  boardAsks: readonly BoardAsk[];
}

export interface InboxHost {
  id: string;
  label: string;
  status: HostStatus;
  via: string | null;
}

export interface Inbox {
  needs: InboxCard[];
  /** Sessions whose agent is working. */
  working: number;
  /** Connected hosts, whatever the workspace. */
  hostsOnline: number;
}

/** A session's agent state: the most urgent of its agent terminals'. */
export function sessionState(d: HostData, s: Session): AgentState {
  const states = Object.values(d.terminals)
    .filter((t) => t.session_id === s.id && (t.kind === "agent" || t.chat))
    .map((t) => t.agent_state);
  for (const st of ["blocked", "error", "working", "done"] as const) if (states.includes(st)) return st;
  return "idle";
}

/** The session on `host` belongs to the workspace shown, on any member of
 * its account (X68). An agent without a session shows in every workspace. */
export function inWorkspace(host: string, d: HostData, s: Session | null, shown: WorkspaceRef | null): boolean {
  return !s || inShown(shown, host, d.account, s.workspace_id ?? "");
}

function kindOf(ask: PermissionAsk): CardKind {
  if (planOf(ask)) return "plan";
  if (ask.tool === "AskUserQuestion") return "question";
  return "permission";
}

export function buildInbox(hosts: Record<string, InboxHost>, data: Record<string, HostData>, shown: WorkspaceRef | null, teams: Readonly<Record<string, HostTeam>> = {}, channels: Readonly<Record<string, HostChannels>> = {}): Inbox {
  const needs: InboxCard[] = [];
  let working = 0;
  let hostsOnline = 0;
  for (const h of Object.values(hosts)) {
    const d = data[h.id];
    if (h.status !== "connected" || !d) continue;
    hostsOnline++;
    for (const s of d.sessions) {
      if (s.archived || !inWorkspace(h.id, d, s, shown)) continue;
      if (sessionState(d, s) === "working") working++;
    }
    const sessionOf = (id?: string | null) => d.sessions.find((s) => s.id === id) ?? null;
    // A teammate's own chat has no session: its asks carry its name and
    // show in its workspace (X134).
    const team = teams[h.id]?.team ?? [];
    const mateOf = (terminal: number, s: Session | null) => (s ? undefined : team.find((m) => m.chat === terminal));
    const mateShown = (m: Teammate) => inShown(shown, h.id, d.account, m.workspace);
    const base = (terminal: number, s: Session | null) => ({
      host: h.id,
      hostLabel: h.label,
      remote: !!h.via,
      terminal,
      session: s,
      title: mateOf(terminal, s)?.name ?? (d.terminals[terminal] ? agentPlace(d.terminals[terminal], s?.name).label : (s?.name ?? "Agent")),
      ...(mateOf(terminal, s) && { teammate: mateOf(terminal, s)!.id }),
      project: d.projects.find((p) => p.id === s?.project_id)?.name ?? null,
      agent: d.terminals[terminal]?.agent ?? null,
    });
    // A permission of a channel's session shows once, on the channel's card.
    const onChannel = new Set<string>();
    const rows = (channels[h.id]?.rows ?? []).filter((r) => inShown(shown, h.id, d.account, r.workspace));
    const nameOf = (id: string) => team.find((m) => m.id === id)?.name ?? "A former teammate";
    for (const g of inboxGroups(rows, channels[h.id]?.posts ?? {}, d.projects).groups) {
      const card = { kind: "channel" as const, host: h.id, hostLabel: h.label, remote: !!h.via, title: `#${g.slug}`, project: g.projects || null, agent: null };
      for (const post of g.items) {
        const { type, who } = postHead(post, nameOf);
        needs.push({ ...card, key: `${h.id}:channel:${post.id}`, terminal: 0, session: null, askedAt: post.at, channel: { id: g.channel, slug: g.slug, type, who, post } });
      }
      for (const p of g.permissions) {
        // A plan or a question is answered in its chat, by its own card.
        if (kindOf(p.ask) !== "permission") continue;
        const key = `${h.id}:${p.terminal}:${p.ask.id}`;
        onChannel.add(key);
        needs.push({ ...card, key, terminal: p.terminal, session: sessionOf(p.session), askedAt: p.ask.asked_at ?? null, ask: p.ask, channel: { id: g.channel, slug: g.slug, type: "Blocker", who: p.teammate ? nameOf(p.teammate) : p.session_name } });
      }
    }
    for (const [id, st] of Object.entries(d.chats)) {
      const t = Number(id);
      const s = sessionOf(d.terminals[t]?.session_id);
      if (!inWorkspace(h.id, d, s, shown)) continue;
      const design = designWorkspace(d.terminals[t]?.design);
      if (!s && design !== null && !inShown(shown, h.id, d.account, design)) continue;
      const mate = mateOf(t, s);
      if (mate && !mateShown(mate)) continue;
      for (const ask of st.pending) {
        if (onChannel.has(`${h.id}:${t}:${ask.id}`)) continue;
        needs.push({ ...base(t, s), kind: kindOf(ask), key: `${h.id}:${t}:${ask.id}`, askedAt: ask.asked_at ?? null, ask, command: askText(ask), asker: askerName(ask, st.subagents ?? []) });
      }
    }
    for (const r of d.reads) {
      const s = sessionOf(r.session_id);
      if (!inWorkspace(h.id, d, s, shown)) continue;
      needs.push({ ...base(r.caller, s), kind: "read", key: `${h.id}:read:${r.request_id}`, askedAt: r.asked_at ?? null, read: r });
    }
  }
  for (const h of Object.values(hosts)) {
    const d = data[h.id];
    if (h.status !== "connected" || !d) continue;
    for (const a of teams[h.id]?.boardAsks ?? []) {
      const mate = teams[h.id].team.find((m) => m.id === a.teammate);
      if (!mate || !inShown(shown, h.id, d.account, mate.workspace)) continue;
      needs.push({ kind: "board", key: `${h.id}:board:${a.id}`, host: h.id, hostLabel: h.label, remote: !!h.via, terminal: mate.chat ?? 0, session: null, title: mate.name, project: null, agent: null, askedAt: a.at, teammate: mate.id, board: a });
    }
  }
  needs.push(...setupCards(hosts, data));
  needs.sort((a, b) => (b.askedAt ?? 0) - (a.askedAt ?? 0));
  return { needs, working, hostsOnline };
}

/** The workspace a Design mode agent works in (X64, X65); null for any
 * other agent, and for a sync agent from a daemon that did not say. */
function designWorkspace(tag: DesignTag | undefined): string | null {
  return typeof tag === "object" && tag.workspace ? tag.workspace : null;
}

/** The chat a card's agent talks in: its session's, else the agent's own,
 * as a design's agent has no session (X65). */
export function cardChat(card: InboxCard): Screen {
  if (card.session) return { kind: "session", host: card.host, id: card.session.id, tab: "chat" };
  if (card.teammate) return { kind: "teammate", host: card.host, id: card.teammate, tab: "chat" };
  return { kind: "agent", host: card.host, terminal: card.terminal };
}

/** Every copy's setup waiting on a connected Mac, live copies (X60) and
 * routing copies (X62). A copy belongs to no workspace on its Mac. A live
 * copy's session is named from its central host, while that is connected. */
function setupCards(hosts: Record<string, InboxHost>, data: Record<string, HostData>): InboxCard[] {
  const out: InboxCard[] = [];
  const card = (h: InboxHost, title: string, project: string | null, ask: Omit<SetupAsk, "message">, where: string): InboxCard => ({
    kind: "setup",
    key: `${h.id}:setup:${ask.copy}`,
    host: h.id,
    hostLabel: h.label,
    remote: !!h.via,
    terminal: 0,
    session: null,
    title,
    project,
    agent: null,
    askedAt: null,
    setup: { ...ask, message: `Run ${project ?? "the project"}'s setup in ${where} on ${h.label}? (from .moonlet/config.toml)` },
  });
  for (const h of Object.values(hosts)) {
    const d = data[h.id];
    if (h.status !== "connected" || !d) continue;
    for (const c of d.copies) {
      if (c.setup?.state.kind !== "needs_approval") continue;
      // A copy names its central host as the Mac knows it, which is the name
      // the phone paired with it under; the phone's host ids are device ids.
      const central = Object.values(hosts).find((x) => x.label === c.host && x.status === "connected");
      const s = central && data[central.id]?.sessions.find((x) => x.id === c.session);
      const project = (s && data[central.id].projects.find((p) => p.id === s.project_id)?.name) ?? null;
      out.push(card(h, s?.name ?? "The session", project, { copy: c.id, command: c.setup.command }, "the copy"));
    }
    for (const a of d.setups) {
      const project = a.project || null;
      out.push(card(h, `${project ?? "The project"}'s routing copy`, project, { copy: a.copy, command: a.command }, "its routing copy"));
    }
  }
  return out;
}

const plural = (n: number, one: string, many = `${one}s`) => `${n} ${n === 1 ? one : many}`;

/** `3 need you · 2 working · 2 hosts online`; with channels waiting, `5 need you · 3 channels, 2 sessions` (X147). */
export function summaryLine(i: Inbox): string {
  const channels = i.needs.filter((c) => c.channel).length;
  const rest = i.needs.length - channels;
  if (channels) return `${i.needs.length} need you · ${[plural(channels, "channel"), rest && plural(rest, "session")].filter(Boolean).join(", ")}`;
  const parts = [
    i.needs.length ? `${i.needs.length} need you` : "",
    i.working ? `${i.working} working` : "",
    `${plural(i.hostsOnline, "host")} online`,
  ];
  return parts.filter(Boolean).join(" · ");
}

export interface DigestCard {
  key: string;
  host: string;
  /** "Today's digest"; before 8:00 the last one is yesterday's. */
  title: string;
  at: number;
  lines: ReturnType<typeof digestLines>;
  spend: string | null;
}

/** The digests of the workspace shown, or of every one, that say something (X147). `digests` is by `host:workspace`. */
export function digestCards(hosts: Record<string, InboxHost>, data: Record<string, HostData>, shown: WorkspaceRef | null, channels: Readonly<Record<string, HostChannels>>, digests: Readonly<Record<string, ChannelDigest | null>>, now: number): DigestCard[] {
  const title = (at: number) => {
    const day = new Date(at).toDateString();
    if (day === new Date(now).toDateString()) return "Today's digest";
    const before = new Date(now);
    before.setDate(before.getDate() - 1);
    return day === before.toDateString() ? "Yesterday's digest" : `Digest · ${new Date(at).toLocaleDateString([], { weekday: "short", day: "numeric", month: "short" })}`;
  };
  return Object.values(hosts).flatMap((h) => {
    const d = data[h.id];
    if (h.status !== "connected" || !d) return [];
    return d.workspaces.flatMap((w) => {
      const digest = digests[`${h.id}:${w.id}`];
      if (!digest || !inShown(shown, h.id, d.account, w.id)) return [];
      const card = { key: `${h.id}:${w.id}`, host: h.id, title: title(digest.at), at: digest.at, lines: digestLines(digest, channels[h.id]?.rows ?? [], d.projects), spend: digestSpend(digest, now) };
      return card.lines.length || card.spend ? [card] : [];
    });
  });
}
