// Channels on the phone (X147): the Channels section of Sessions. What a
// row says comes from the desktop's `lib/channels`; this adds what only the
// phone decides.
import { channelRowView, sidebarChannels } from "@desktop/lib/channels";
import type { ChannelRow, Post, PostKind, Project } from "@desktop/lib/protocol";
import { type WorkspaceRef, isShown } from "@desktop/lib/workspaces";

export interface PhoneChannel {
  host: string;
  id: string;
  slug: string;
  /** "jaunt, reblnc". */
  projects: string;
  /** "Active" or "Done"; a channel that waits on the user draws the ask icon instead. */
  state: string;
  needsYou: boolean;
  unread: number;
  /** Archived in the last 7 days. */
  dimmed: boolean;
  /** Its workspace's name, under All workspaces. */
  workspace: string | null;
  /** What VoiceOver reads. */
  label: string;
}

interface HostChannels {
  status: string;
  account?: string;
  projects: readonly Pick<Project, "id" | "name">[];
  workspaces: readonly { id: string; name: string }[];
  /** None from a daemon before X145, or one that refuses a phone. */
  channels?: readonly ChannelRow[];
}

const STATE = { active: "Active", waiting_on_you: "Waiting on you", done: "Done" } as const;

function phoneRow(host: string, h: HostChannels, r: ChannelRow, all: boolean, now: number): PhoneChannel {
  const v = channelRowView(r, [...h.projects], null, now);
  const projects = v.projects.replaceAll(" · ", ", ");
  const word = v.needsYou ? STATE.waiting_on_you : r.state_word ? STATE[r.state_word] : "";
  return {
    host,
    id: r.id,
    slug: r.slug,
    projects,
    state: v.needsYou ? "" : word,
    needsYou: v.needsYou,
    unread: v.unread,
    dimmed: v.dimmed,
    workspace: all ? (h.workspaces.find((w) => w.id === r.workspace)?.name ?? null) : null,
    label: [r.slug, projects, word, v.unread > 0 && `${v.unread} unread`].filter(Boolean).join(", "),
  };
}

/** The Channels section: the channels of the workspace shown, or of every
 *  one, on connected hosts, and those under "Archived (n)". Null when no
 *  connected host has channels at all. */
export function shownChannels(hosts: Readonly<Record<string, HostChannels>>, shown: WorkspaceRef | null, now: number): { rows: PhoneChannel[]; archived: PhoneChannel[] } | null {
  const able = Object.entries(hosts).filter(([, h]) => h.status === "connected" && h.channels);
  if (able.length === 0) return null;
  const out = { rows: [] as PhoneChannel[], archived: [] as PhoneChannel[] };
  for (const [host, h] of able) {
    const mine = (h.channels ?? []).filter((r) => !shown || isShown(shown, host, r.workspace, h.account));
    const { inPlace, archived } = sidebarChannels(mine, now);
    out.rows.push(...inPlace.map((r) => phoneRow(host, h, r, !shown, now)));
    out.archived.push(...archived.map((r) => phoneRow(host, h, r, !shown, now)));
  }
  return out;
}

const TYPE: Partial<Record<PostKind, string>> = { ask: "Ask", handoff: "Handoff", decision: "Decision", blocker: "Blocker", done: "Done" };

/** A post's head in the feed, its type never by colour alone, and what VoiceOver reads of it. */
export function postHead(p: Post, nameOf: (id: string) => string): { type: string; who: string; to: string; label: string } {
  const type = TYPE[p.kind] ?? "";
  const mine = p.author.kind === "user";
  const who = p.author.kind === "teammate" ? nameOf(p.author.id) : mine ? "You" : "moonlet";
  const asksUser = (p.kind === "ask" || p.kind === "blocker") && !mine;
  const to = p.to?.length ? `to ${p.to.map(nameOf).join(", ")}` : asksUser ? "to you" : "";
  return { type, who, to, label: `${type || "Message"} by ${mine ? "you" : who}: ${p.text}` };
}
