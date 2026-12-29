// What a teammate does in a channel, for the user to follow (X150): its step
// now, the posts its chat was sent, the way from a post to the work behind
// it, and how a message reaches one at work.

import { elapsed } from "./chat";
import type { ArchivedChat, ChannelChatState, ChannelRow, ChatItem, Post, PostDelivery, PostWork } from "./protocol";
import { waitingOn } from "./queued";

const VERB: Record<string, string> = { Read: "Reading", WebFetch: "Reading", Edit: "Editing", MultiEdit: "Editing", Write: "Writing", Bash: "Running", Grep: "Searching", Glob: "Searching", WebSearch: "Searching" };

/** What a chat with `items` does now, in one line: its running tool call, else what it writes. */
export function stepLine(items: readonly ChatItem[]): string {
  const running = waitingOn(items);
  if (running) {
    const name = items.find((i) => i.id === running.id)?.tool?.name ?? "";
    return [VERB[name] ?? name, running.summary].filter(Boolean).join(" ") || "Working";
  }
  const last = items[items.length - 1];
  return last?.kind === "assistant" && last.partial ? "Writing" : last?.kind === "thinking" ? "Thinking" : "Working";
}

export interface SentPost {
  seq: number;
  /** "the user", or "your teammate Bob (Engineer)". */
  who: string;
  /** "answered your Ask", for a word on a post of the reader's. */
  did?: string;
  text: string;
  /** Its options and its files, a line each. */
  extra?: string[];
}

// The daemon's `post_message`, `answer_message` and `decided_message` (channels.rs). What a post says is quoted, so
// no line of it starts like this.
const HEAD = /^#[^\s·]+ · post (\d+) · (the user|your teammate .+? \([^\n]*?\)|a former teammate \([^)\n]*\)|moonlet)(?: ((?:answered|approved|rejected) your \w+))?(?=[,.:])[^\n]*:$/;

/** The channel's posts in message `text` of a teammate's chat, oldest first. */
export function sentPosts(text: string): SentPost[] {
  const posts: SentPost[] = [];
  const lines = text.split("\n");
  for (let i = 0; i < lines.length; i++) {
    const head = HEAD.exec(lines[i]);
    if (!head) continue;
    const said: string[] = [];
    for (i += lines[i + 1] === "" ? 2 : 1; i < lines.length && lines[i].startsWith(">"); i++) said.push(lines[i].replace(/^> ?/, ""));
    const extra: string[] = [];
    for (; lines[i] === "" && /^(Options|Files): /.test(lines[i + 1] ?? ""); i += 2) extra.push(lines[i + 1]);
    i--;
    posts.push({ seq: Number(head[1]), who: head[2], ...(head[3] && { did: head[3] }), text: said.join("\n"), ...(extra.length > 0 && { extra }) });
  }
  return posts;
}

/** How a message of a teammate's chat shows: the `briefing` it starts from, folded, and the `posts` it was sent; null for any other, shown as it is. */
export function chatMessage(text: string): { briefing: string | null; posts: SentPost[] } | null {
  const posts = sentPosts(text);
  // The first message holds the recent posts: the last is what woke it.
  if (/^You are .+ in the channel #/m.test(text)) return { briefing: text, posts: posts.slice(-1) };
  if (posts.length === 0 || !(HEAD.test(text.split("\n", 1)[0]) || text.startsWith("While you could not work, "))) return null;
  return { briefing: null, posts };
}

/** Who a sent post is from, as the user reads it. */
export const sentBy = (who: string): string => (who === "the user" ? "You" : who.startsWith("a former teammate") ? "A former teammate" : who.replace(/^your teammate (.+) \(.*\)$/, "$1"));

/** A queued message as its posts say it. */
export const queuedText = (text: string): string => chatMessage(text)?.posts.map((p) => p.text).join("\n\n") || text;

/** Teammate `teammate`'s chat in channel `c`: the live one's id, and whether ended ones are kept. */
export const mateChat = (c: Pick<ChannelRow, "agent_chats" | "kept_chats">, teammate: string): { live: number | null; kept: boolean } => ({
  live: c.agent_chats?.find((k) => k.teammate === teammate)?.chat ?? null,
  kept: !!c.kept_chats?.includes(teammate),
});

/** The teammates whose chat in channel `c` works, each with that chat, as the thread shows them. */
export const chatsAtWork = (c: Pick<ChannelRow, "chats" | "agent_chats">): { teammate: string; chat: number }[] =>
  (c.chats ?? []).flatMap((k) => {
    const chat = k.state === "working" ? mateChat(c, k.teammate).live : null;
    return chat === null ? [] : [{ teammate: k.teammate, chat }];
  });

/** Teammate `teammate`'s chat in channel `c` as the Agents tab lists it; null when there is none to open. */
export function mateRow(c: Pick<ChannelRow, "chats" | "agent_chats" | "kept_chats">, teammate: string): { state: ChannelChatState["state"] | "idle"; word: string } | null {
  const { live, kept } = mateChat(c, teammate);
  if (live === null) return kept ? { state: "idle", word: "ended" } : null;
  const state = c.chats?.find((k) => k.teammate === teammate)?.state;
  return { state: state ?? "idle", word: state === "working" ? "working" : state === "blocked" ? "needs you" : "resting" };
}

/** The link under a teammate's post to the work behind it; null when that is not there to show. */
export function workLink(p: Pick<Post, "author" | "work" | "at">, c: Pick<ChannelRow, "agent_chats" | "kept_chats">): string | null {
  if (!p.work || p.author.kind !== "teammate") return null;
  const { live, kept } = mateChat(c, p.author.id);
  if (live !== p.work.chat && !kept) return null;
  return [p.work.started_at && `Worked ${elapsed(p.at - p.work.started_at)}`, "Show work"].filter(Boolean).join(" · ");
}

/** What a teammate did for one reply, of a chat with `items`: since the message before it, up to item `at` where it posted, or up to now without one. Null when `at` is not among them. */
export function workItems(items: readonly ChatItem[], at: string | null): ChatItem[] | null {
  const end = at === null ? items.length - 1 : items.findIndex((i) => i.id === at);
  if (at !== null && end < 0) return null;
  return items.slice(items.slice(0, end + 1).findLastIndex((i) => i.kind === "user") + 1, end + 1);
}

/** The work behind a post, and when that was posted. */
export type WorkAt = Pick<PostWork, "chat" | "item"> & { at: number };

/** Whether `items` are of the chat `work` was done in. A chat's id and its items' start again with each daemon, so a later chat can have both: its item came after the post. */
export const holds = (items: readonly ChatItem[], work: WorkAt): boolean => items.some((i) => i.id === work.item && i.ts <= work.at);

/** The kept chat, of `chats` oldest first, that `work` is in, or without `work` the newest; null when there is none. */
export const keptChat = (chats: readonly ArchivedChat[], work: WorkAt | null): ArchivedChat | null =>
  (work ? chats.findLast((c) => c.id === work.chat && holds(c.items, work)) : chats[chats.length - 1]) ?? null;

/** Where to show `work`, whose chat has the live one's id: there, or in the kept chat that had the id before. `kept` is null until those were asked for. */
export function workPlace(live: readonly ChatItem[] | undefined, kept: readonly ArchivedChat[] | null, work: WorkAt | null): "live" | ArchivedChat {
  if (!work || !live || holds(live, work)) return "live";
  return kept?.findLast((c) => c.id === work.chat && holds(c.items, work)) ?? "live";
}

/** The choices for a message that wakes `woken`, when some of them are at work in the channel: null when none is. A file cannot be asked aside: an aside opens nothing. */
export function deliveryChoice(woken: readonly string[], c: Pick<ChannelRow, "chats" | "agent_chats">, files: boolean, nameOf: (id: string) => string): { line: string; options: { id: PostDelivery; label: string; hint: string }[] } | null {
  // A daemon from before X150 names no chat, and would only queue the message.
  const busy = woken.flatMap((id) => (mateChat(c, id).live === null ? [] : (c.chats?.find((k) => k.teammate === id) ?? [])));
  if (busy.length === 0) return null;
  const names = busy.map((k) => nameOf(k.teammate));
  const who = names.length < 2 ? names[0] : `${names.slice(0, -1).join(", ")} and ${names[names.length - 1]}`;
  const it = names.length < 2 ? "its" : "their";
  return {
    line: `${who} ${names.length < 2 ? "is" : "are"} at work`,
    options: [
      { id: "queue", label: "After this step", hint: `${who} read${names.length < 2 ? "s" : ""} it once ${it} running step ends` },
      { id: "now", label: "Interrupt", hint: `Stops what ${who} run${names.length < 2 ? "s" : ""} now, and sends this` },
      ...(files ? [] : [{ id: "aside" as const, label: "Ask aside", hint: `Answered in the channel while ${it} work goes on (⌥↵)` }]),
    ],
  };
}

/** How the message goes: what was picked, while that is offered. */
export const deliveryOf = (choice: ReturnType<typeof deliveryChoice>, picked: PostDelivery): PostDelivery => (choice?.options.some((o) => o.id === picked) ? picked : "queue");
