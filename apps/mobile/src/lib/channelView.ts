// Channels on the phone (X147): the Channels section of Sessions. What a
// row says comes from the desktop's `lib/channels`; this adds what only the
// phone decides.
import { asksTheUser } from "@desktop/lib/channelFeed";
import { askText } from "@desktop/lib/askText";
import { attachable, fileSize } from "@desktop/lib/channelAttach";
import { channelRowView, inviteMenu, sidebarChannels } from "@desktop/lib/channels";
import type { ChannelPermission, ChannelPinned, ChannelRow, Post, PostKind, Project, Teammate } from "@desktop/lib/protocol";
import type { Task } from "@desktop/lib/tasks";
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

/** The row under the nav bar that opens the pinned sheet. */
export function summaryRow(p: Pick<ChannelPinned, "goal" | "decisions" | "open" | "tasks">, archived: boolean): string {
  const n = p.decisions.length;
  const tasks = p.tasks ?? [];
  const asked = archived ? 0 : p.open.filter(asksTheUser).length;
  return [
    "Goal",
    n === 0 ? "no decisions" : `${n} ${n === 1 ? "decision" : "decisions"}`,
    asked > 0 && `${asked} for you`,
    tasks.length ? `${tasks.filter((t) => t.state === "completed").length}/${tasks.length} tasks` : "no tasks yet",
  ]
    .filter(Boolean)
    .join(" · ");
}


/** What the channel's feed offers to approve: requests to use a tool. A question or a plan is answered in the chat (`chatAsks`). */
export const toolAsks = (c: Pick<ChannelRow, "permissions">): ChannelPermission[] => (c.permissions ?? []).filter((p) => !inChat(p));

const inChat = (p: ChannelPermission) => p.ask.tool === "AskUserQuestion" || p.ask.tool === "ExitPlanMode";

/** The questions and plans of teammates' chats in the channel, each as a line that opens the chat. */
export const chatAsks = (c: Pick<ChannelRow, "permissions">, nameOf: (id: string) => string): { id: string; terminal: number; text: string }[] =>
  (c.permissions ?? []).filter(inChat).map((p) => ({ id: p.ask.id, terminal: p.terminal, text: `${p.teammate ? nameOf(p.teammate) : p.session_name} has a ${p.ask.tool === "ExitPlanMode" ? "plan for you to approve" : "question for you"}` }));

/** What a task's session waits for the user to allow. */
export function taskAsk(c: Pick<ChannelRow, "permissions">, session: string | null): (ChannelPermission & { command: string }) | null {
  const p = session ? c.permissions?.find((x) => x.session === session) : undefined;
  return p ? { ...p, command: askText(p.ask) } : null;
}

/** Where a new channel goes: the workspace shown, on its host or, while that is away, another of its account. Null under All workspaces. */
export function channelHome(hosts: Readonly<Record<string, Pick<HostChannels, "status" | "account" | "workspaces" | "channels">>>, shown: WorkspaceRef | null): { host: string; workspace: string } | null {
  if (!shown) return null;
  const able = Object.keys(hosts).filter((id) => {
    const h = hosts[id];
    return h.status === "connected" && h.channels && isShown(shown, id, shown.id, h.account) && h.workspaces.some((w) => w.id === shown.id);
  });
  const host = able.includes(shown.host) ? shown.host : able[0];
  return host ? { host, workspace: shown.id } : null;
}

/** The board tasks a new channel can link: those still open, each once. */
export function linkable(tasks: readonly Pick<Task, "key" | "title" | "column">[]): { key: string; label: string }[] {
  const open = new Map(tasks.filter((t) => t.column !== "done").map((t) => [t.key, `${t.key} ${t.title}`]));
  return [...open].map(([key, label]) => ({ key, label }));
}

/** The Teammates sheet: the workspace's teammates, the channel's checked. One that can't work in its projects says so, and can be added all the same. */
export function memberRows(c: Pick<ChannelRow, "workspace" | "projects" | "teammates">, team: readonly Teammate[], known: Pick<Project, "id" | "name">[], state: (id: string) => string): { id: string; name: string; line: string; on: boolean }[] {
  return inviteMenu(team, c.workspace, c.projects, known, c.teammates).map((m) => {
    const role = team.find((t) => t.id === m.id)?.role;
    return { id: m.id, name: m.name, line: m.why ?? [role, state(m.id).toLowerCase()].filter(Boolean).join(" · "), on: m.checked };
  });
}

export interface PickedFile {
  file: File;
  /** Its size, or why it can't go. */
  note: string;
  ok: boolean;
}

/** `had` with the files just picked, in the order picked; those that can't go say why. */
export function picked(had: readonly PickedFile[], files: readonly File[]): PickedFile[] {
  const out = [...had];
  for (const file of files) {
    const no = attachable(out.filter((x) => x.ok).map((x) => x.file), [file]).refused[0];
    out.push({ file, note: no?.why ?? fileSize(file.size), ok: !no });
  }
  return out;
}

const IMAGE = /\.(png|jpe?g|gif|webp|heic|heif|svg|bmp)$/i;
const TEXT = /\.(md|txt|log|json|jsonl|csv|tsv|ya?ml|toml|xml|html?|css|[cm]?[jt]sx?|rs|py|rb|go|java|kt|swift|c|h|cpp|sh|sql|diff|patch|env|ini|conf)$/i;

/** How the phone shows a file: as an image, as text, or not itself. */
export const fileKind = (name: string): "image" | "text" | "other" => (IMAGE.test(name) ? "image" : TEXT.test(name) ? "text" : "other");
