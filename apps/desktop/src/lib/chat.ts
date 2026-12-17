// Structured agent conversations (X6): a mirror of each chat terminal's
// ChatState, loaded with `chat.state` and kept current by `chat.*` events.

import { useEffect } from "react";
import { create } from "zustand";
import type { PlanApproveMode } from "./agents";
import { rpc } from "./daemon";
import { type ChatItem, type ChatState, type ContextUsage, M, type ToolCall, type TurnTime } from "./protocol";
import { readStored, writeStored } from "./storage";

export const chatKey = (host: string, id: number) => `${host}:${id}`;

/** A chat without its items (X81): its status, asks and subagents. */
export type ChatSummary = Omit<ChatState, "items">;

interface ChatStore {
  /** Chats with their items: the last ones shown (X81). */
  chats: Record<string, ChatState>;
  /** The other chats loaded, or with a `chat.state` event since, without
   *  their items, kept current by `chat.state`. A key is in one of the two
   *  at most. */
  summaries: Record<string, ChatSummary>;
  /** A jump to an item a chat may not render yet (`revealInChat`). */
  reveal: { key: string; isTarget: (item: ChatItem) => boolean } | null;
}

const g = globalThis as unknown as { __moonletChat?: ReturnType<typeof makeStore> };
function makeStore() {
  return create<ChatStore>(() => ({ chats: {}, summaries: {}, reveal: null }));
}
/** One store across hot reloads (see store.ts). */
export const useChat = (g.__moonletChat ??= makeStore());

const empty: ChatState = { items: [], pending: [], status: "idle", cost_usd: 0, input_tokens: 0, output_tokens: 0, slash_commands: [], queued: [] };

/** Inserts or replaces an item by id, keeping order. */
/** The composer's text after text sent from elsewhere arrives, such as a
 * command block from a shell (T8): it follows what is typed, after a blank
 * line, or after a space for a file mention (X25). */
export function joinDraft(current: string, sent: string): string {
  if (!current.trim()) return sent;
  return `${current.trimEnd()}${isMention(sent) ? " " : "\n\n"}${sent}`;
}

function isMention(text: string): boolean {
  return /^@\S+$/.test(text);
}

/** How the Files tab's "Add to chat" mentions a file of the workspace (X25). */
export function fileMention(root: string, path: string): string {
  const prefix = root.endsWith("/") ? root : `${root}/`;
  return `@${path.startsWith(prefix) ? path.slice(prefix.length) : path}`;
}

/** An item as a chat shows it: a message of the user's as `userText` reads
 *  it (null keeps it), told whether it is the user's first message, such as
 *  a design's first message as its brief alone (X65); any other item as it
 *  is. */
export function itemShown(item: ChatItem, userText: ((text: string, first: boolean) => string | null) | undefined, first: boolean): ChatItem {
  const text = item.kind === "user" && userText ? userText(item.text, first) : null;
  return text === null ? item : { ...item, text };
}

export function mergeItem(items: ChatItem[], item: ChatItem): ChatItem[] {
  // A streamed item is the last one, or near it (X81).
  const i = items.findLastIndex((x) => x.id === item.id);
  if (i < 0) return [...items, item];
  const next = items.slice();
  next[i] = item;
  return next;
}

/** `items` with each of `incoming` merged in turn, as `mergeItem` would,
 *  copying `items` once rather than once per item (X81). */
export function mergeItems(items: ChatItem[], incoming: readonly ChatItem[]): ChatItem[] {
  if (!incoming.length) return items;
  const next = items.slice();
  const at = new Map(next.map((it, i) => [it.id, i]));
  for (const it of incoming) {
    const i = at.get(it.id);
    if (i === undefined) {
      at.set(it.id, next.length);
      next.push(it);
    } else next[i] = it;
  }
  return next;
}

/** Events that arrive while `chat.state` is in flight, applied after it. */
const buffered = new Map<string, { items: ChatItem[]; state?: ChatState }>();

export function onChatItem(host: string, id: number, item: ChatItem) {
  const key = chatKey(host, id);
  const buf = buffered.get(key);
  if (buf) {
    buf.items.push(item);
    return;
  }
  useChat.setState((s) => {
    const cur = s.chats[key];
    // Not loaded and not loading: the next load includes it.
    if (!cur) return s;
    return { chats: { ...s.chats, [key]: { ...cur, items: mergeItem(cur.items, item) } } };
  });
}

/** How many `chat.state` events came, by key: a summary asked for before
 *  the latest one is older than it (`loadChatSummaries`). */
const stateEvents = new Map<string, number>();

export function onChatState(host: string, id: number, state: ChatState) {
  const key = chatKey(host, id);
  stateEvents.set(key, (stateEvents.get(key) ?? 0) + 1);
  const buf = buffered.get(key);
  if (buf) {
    buf.state = state;
    return;
  }
  useChat.setState((s) => {
    const cur = s.chats[key];
    // The event carries everything but the items and how many are left out.
    if (cur) return { chats: { ...s.chats, [key]: { ...state, items: cur.items, left_out: cur.left_out } } };
    // Kept even for a chat not read yet: a `chat.summaries` in flight skips
    // it as older than this event (`loadChatSummaries`).
    return { summaries: { ...s.summaries, [key]: summary(state) } };
  });
}

const summary = ({ items: _, ...rest }: ChatState): ChatSummary => rest;

/** A chat's status, asks and subagents, with its items in memory or not
 *  (X81); undefined until it is loaded. */
export const chatSummary = (s: ChatStore, host: string, id: number): ChatSummary | undefined => s.chats[chatKey(host, id)] ?? s.summaries[chatKey(host, id)];

/** Nothing was said in the chat yet; one too long for any of its items to
 *  load is not new (X81). */
export const chatIsNew = (st: Pick<ChatState, "items" | "left_out">) => st.items.length === 0 && !st.left_out;

/** The line above a chat too long to load whole (X81): how many earlier
 *  messages are missing, once no block it has is `earlier` than those shown. */
export function leftOutLine(leftOut: number | undefined, earlier: number): string | null {
  if (!leftOut || earlier > 0) return null;
  const are = leftOut === 1 ? "message is" : "messages are";
  return `${leftOut.toLocaleString("en-US")} earlier ${are} not shown: this chat is too long to load whole.`;
}

/** How many chats off screen keep their items in memory: the last ones
 *  shown (X81). */
export const CHATS_KEPT = 8;

/** The keys of the chats shown last, the latest first, at most CHATS_KEPT. */
let lastShown: string[] = [];
/** How many views have each chat on screen now, by key (`holdChat`). */
const onScreen = new Map<string, number>();

/** Whether a chat keeps its items: it is on screen, or among the last shown. */
const keepsItems = (key: string) => onScreen.has(key) || lastShown.includes(key);

/** The chats among `keys` that no longer keep their items drop them. */
function dropItems(keys: readonly string[]) {
  for (const k of keys) if (!keepsItems(k)) useChat.setState((s) => (s.chats[k] ? placeChat(s, k, s.chats[k], false) : s));
}

/**
 * A chat is shown (X81): it keeps its items, loaded now when it has none,
 * and a chat off screen that falls out of the last CHATS_KEPT shown drops
 * its own. A chat on screen never does, however many are.
 */
export async function showChat(host: string, id: number) {
  const key = chatKey(host, id);
  const before = lastShown;
  lastShown = [key, ...lastShown.filter((k) => k !== key)].slice(0, CHATS_KEPT);
  dropItems(before.filter((k) => !lastShown.includes(k)));
  // Dropped while its load was in flight, it keeps its summary only.
  if (!useChat.getState().chats[key]) await loadChat(host, id);
}

/**
 * A view puts chat `id` on screen (X81): it keeps its items until every
 * view that holds it lets go with the function returned. Let go of, it drops
 * them unless it is among the last CHATS_KEPT shown.
 */
export function holdChat(host: string, id: number): () => void {
  const key = chatKey(host, id);
  onScreen.set(key, (onScreen.get(key) ?? 0) + 1);
  let held = true;
  return () => {
    if (!held) return;
    held = false;
    const n = (onScreen.get(key) ?? 1) - 1;
    if (n > 0) onScreen.set(key, n);
    else {
      onScreen.delete(key);
      dropItems([key]);
    }
  };
}

/**
 * A view shows chat `id` while `on` (X81): it holds it on screen and shows
 * it, loading its items, and loads them again should they go.
 */
export function useChatOnScreen(host: string, id: number | null, on: boolean, onError: (e: unknown) => void = () => {}) {
  const loaded = useChat((s) => id !== null && !!s.chats[chatKey(host, id)]);
  useEffect(() => (on && id !== null ? holdChat(host, id) : undefined), [host, id, on]);
  useEffect(() => {
    if (on && id !== null) void showChat(host, id).catch(onError);
  }, [host, id, on, loaded]);
}

/** Chats `ids` go on screen together, as a new chat's context chips show
 *  them, and come off with the function returned (X81). They keep their
 *  items only meanwhile: they do not count among the last CHATS_KEPT shown.
 *  A chat whose load fails shows no chip, and is asked for again when they
 *  are shown again. */
export function showChats(host: string, ids: readonly number[]): () => void {
  const release = ids.map((id) => holdChat(host, id));
  for (const id of ids) if (!useChat.getState().chats[chatKey(host, id)]) void loadChat(host, id).catch(() => {});
  return () => release.forEach((r) => r());
}

/** The store with chat `key` read as `st`: with its items when `withItems`,
 *  else as a summary. A key is in `chats` or `summaries`, never both (X81). */
function placeChat(s: ChatStore, key: string, st: ChatState, withItems: boolean): Pick<ChatStore, "chats" | "summaries"> {
  const chats = { ...s.chats };
  const summaries = { ...s.summaries };
  if (withItems) {
    chats[key] = st;
    delete summaries[key];
  } else {
    summaries[key] = summary(st);
    delete chats[key];
  }
  return { chats, summaries };
}

/** After a host connects: its chat terminals `ids` already in memory read
 *  again, as they were kept, for events missed meanwhile, and those shown
 *  meanwhile, which could not load. The others load when shown (X81). */
export async function reloadChats(host: string, ids: readonly number[]) {
  const s = useChat.getState();
  const withItems = ids.filter((id) => s.chats[chatKey(host, id)] || keepsItems(chatKey(host, id)));
  // The summaries are read again together, without their items.
  const summarized = ids.some((id) => !withItems.includes(id) && s.summaries[chatKey(host, id)]);
  await Promise.all([
    ...withItems.map((id) => loadChat(host, id).catch(() => {})),
    ...(summarized ? [loadChatSummaries(host, { refresh: true }).catch(() => {})] : []),
  ]);
}

const summariesLoading = new Set<string>();

/**
 * Reads the status, asks and subagents of `host`'s chats, without their
 * items, with one `chat.summaries`, such as for the Agents panel (X81).
 * With `refresh`, only of the chats with a summary already. A chat with its
 * items in memory, loading them, or moved on by an event meanwhile keeps
 * what it has.
 */
export async function loadChatSummaries(host: string, opts: { refresh?: boolean } = {}) {
  if (summariesLoading.has(host)) return;
  summariesLoading.add(host);
  const before = new Map(stateEvents);
  try {
    const list = await rpc<{ id: number; state: ChatState }[]>(host, M.chatSummaries);
    useChat.setState((s) => {
      const summaries = { ...s.summaries };
      for (const { id, state } of list) {
        const key = chatKey(host, id);
        if (s.chats[key] || buffered.has(key) || stateEvents.get(key) !== before.get(key)) continue;
        if (opts.refresh && !s.summaries[key]) continue;
        summaries[key] = summary({ ...empty, ...state });
      }
      return { summaries };
    });
  } finally {
    summariesLoading.delete(host);
  }
}

const loading = new Set<string>();

/**
 * Reads a chat's state with its items (`chat.state`), for a chat shown: it
 * keeps them only while it is on screen or among the chats shown last, and
 * else only its summary (X81).
 */
export async function loadChat(host: string, id: number) {
  const key = chatKey(host, id);
  if (loading.has(key)) return;
  loading.add(key);
  // Events can overtake the reply: hold them and replay them on top of it.
  buffered.set(key, { items: [] });
  try {
    const st = await rpc<ChatState>(host, M.chatState, { id });
    const buf = buffered.get(key);
    const keep = keepsItems(key);
    const items = keep ? mergeItems(st.items, buf?.items ?? []) : [];
    const latest: ChatState = { ...empty, ...(buf?.state ? { ...buf.state, items, left_out: st.left_out } : { ...st, items }) };
    useChat.setState((s) => placeChat(s, key, latest, keep));
  } catch (e) {
    // A reload of a chat already shown failed: keep the events it held.
    const buf = buffered.get(key);
    buffered.delete(key);
    for (const it of buf?.items ?? []) onChatItem(host, id, it);
    if (buf?.state) onChatState(host, id, buf.state);
    throw e;
  } finally {
    buffered.delete(key);
    loading.delete(key);
  }
}

export function forgetChat(host: string, id: number) {
  const key = chatKey(host, id);
  lastShown = lastShown.filter((k) => k !== key);
  useChat.setState((s) => {
    const chats = { ...s.chats };
    const summaries = { ...s.summaries };
    delete chats[key];
    delete summaries[key];
    return { chats, summaries };
  });
  saveChatDraft(host, id, "");
}

// ------------------------------------------------------------ unsent text

// What is typed but not sent, per chat terminal. The editor unmounts when
// another session opens, so the text lives here until it is sent.
const drafts = new Map<string, string>();

export const chatDraft = (host: string, id: number) => drafts.get(chatKey(host, id)) ?? "";

// How many images each chat's composer holds, not sent yet: they live in the
// composer, so this only counts them for the relaunch check (X69).
const attached = new Map<string, number>();

export function noteChatAttachments(host: string, id: number, count: number) {
  if (count > 0) attached.set(chatKey(host, id), count);
  else attached.delete(chatKey(host, id));
}

/** Whether any chat has text typed or images attached but not sent. */
export const hasChatDrafts = () => drafts.size > 0 || attached.size > 0;

export function saveChatDraft(host: string, id: number, text: string) {
  if (text) drafts.set(chatKey(host, id), text);
  else drafts.delete(chatKey(host, id));
}

// ------------------------------------------------------------ prompt history

const HISTORY_KEY = "prompts";
const MAX_PROMPTS = 300;

export function promptHistory(): string[] {
  try {
    const v = JSON.parse(readStored(HISTORY_KEY) ?? "[]");
    return Array.isArray(v) ? v.filter((x) => typeof x === "string") : [];
  } catch {
    return [];
  }
}

export function rememberPrompt(text: string) {
  const t = text.trim();
  if (!t) return;
  const h = promptHistory().filter((x) => x !== t);
  h.push(t);
  try {
    writeStored(HISTORY_KEY, JSON.stringify(h.slice(-MAX_PROMPTS)));
  } catch {
    /* storage unavailable */
  }
}

// ------------------------------------------------------------ display helpers

/** The line of a chat in a daemon started at system start (X113): Claude
 * cannot read its sign-in there until the user logs in on `host` (its
 * name; null for this Mac). Null for any other chat. */
export function waitingForLogin(status: ChatState["status"] | undefined, host: string | null): string | null {
  return status === "waiting_for_login" ? `Claude starts once you log in on ${host ?? "this Mac"}` : null;
}

/** `+a −d` from a unified diff. */
/** Whether the agent is in a turn: working, or waiting on a permission. */
export function turnRunning(status: ChatState["status"] | undefined): boolean {
  return status === "working" || status === "blocked";
}

export function diffStat(diff: string): { add: number; del: number } {
  let add = 0;
  let del = 0;
  for (const l of diff.split("\n")) {
    if (l.startsWith("+++") || l.startsWith("---")) continue;
    if (l.startsWith("+")) add++;
    else if (l.startsWith("-")) del++;
  }
  return { add, del };
}

/** The `@token` or `/token` being typed at the caret, if any. Either may
 *  start a word anywhere in the message, so `/` lists commands mid-prompt too. */
/** The `@` or `/` word being typed, from `activeToken`. */
export type Token = { kind: "@" | "/"; start: number; query: string };

export function activeToken(text: string, caret: number): Token | null {
  const m = /(^|\s)([@/])([^\s@]*)$/.exec(text.slice(0, caret));
  if (!m) return null;
  return { kind: m[2] as "@" | "/", start: caret - m[3].length - 1, query: m[3] };
}

/** The `/commands` offered for a `/token`: fuzzy at the start of the message,
 *  by name prefix mid-message, so a path such as `/tmp` offers none. */
export function commandOptions(commands: readonly string[], text: string, token: { start: number; query: string }): string[] {
  const atStart = text.slice(0, token.start).trim() === "";
  const q = token.query.toLowerCase();
  const found = atStart ? fuzzyFilter(commands, token.query, 8) : commands.filter((c) => c.toLowerCase().startsWith(q)).slice(0, 8);
  return found.map((c) => "/" + c);
}

/** The input after choosing `choice` for the token at the caret: it replaces
 *  the whole word, also past the caret, and one space follows it. */
export function withCompletion(text: string, caret: number, token: { start: number }, choice: string): { text: string; caret: number } {
  const rest = text.slice(caret).replace(/^\S*/, "");
  const head = text.slice(0, token.start) + choice;
  return { text: head + (rest.startsWith(" ") ? "" : " ") + rest, caret: head.length + 1 };
}

/** Subsequence match score: lower is better, null when no match. */
export function fuzzyScore(candidate: string, query: string): number | null {
  if (!query) return 0;
  const c = candidate.toLowerCase();
  const q = query.toLowerCase();
  let pos = -1;
  let score = 0;
  for (const ch of q) {
    const next = c.indexOf(ch, pos + 1);
    if (next < 0) return null;
    score += next - pos - 1;
    pos = next;
  }
  // Prefer matches in the file name over the directory.
  const base = c.lastIndexOf("/") + 1;
  return score + (c.indexOf(q[0], base) >= base ? 0 : 20) + c.length / 100;
}

export function fuzzyFilter(items: readonly string[], query: string, limit = 8): string[] {
  return items
    .map((x) => [x, fuzzyScore(x, query)] as const)
    .filter((x): x is readonly [string, number] => x[1] !== null)
    .sort((a, b) => a[1] - b[1])
    .slice(0, limit)
    .map((x) => x[0]);
}

export function elapsed(ms: number): string {
  const s = Math.max(0, Math.floor(ms / 1000));
  if (s < 60) return `${s}s`;
  const m = Math.floor(s / 60);
  return `${m}m ${String(s % 60).padStart(2, "0")}s`;
}

/** A token count in the footer's short form (X34): `297`, `8.1k`, `124k`, `130.7M`. */
export function tokens(n: number): string {
  const short = (v: number, digits: number) => v.toFixed(digits).replace(/\.0$/, "");
  if (n >= 1_000_000) return `${short(n / 1_000_000, 1)}M`;
  if (n >= 1000) return `${short(n / 1000, n >= 100_000 ? 0 : 1)}k`;
  return String(n);
}

/**
 * The footer's spend (X34): `$0.42 · 120k in · 3k out`; null before any.
 * The short form for a medium-width chat (X51) keeps the first part: `$0.42`.
 */
export function costLine(st: Pick<ChatState, "cost_usd" | "input_tokens" | "output_tokens">, form: "full" | "short" = "full"): string | null {
  if (st.cost_usd <= 0 && st.input_tokens <= 0) return null;
  const parts = [`${tokens(st.input_tokens)} in`, `${tokens(st.output_tokens)} out`];
  if (st.cost_usd > 0) parts.unshift(`$${st.cost_usd.toFixed(st.cost_usd < 1 ? 3 : 2)}`);
  return form === "short" ? parts[0] : parts.join(" · ");
}

/** Fixed colours for Claude's own categories; the rest take OTHER in turn. */
const CONTEXT_COLORS: Record<string, string> = {
  "System prompt": "#8c8c8c",
  "System tools": "#8c8c8c",
  "MCP tools": "#b48ead",
  "Memory files": "#f2c94c",
  Messages: "#d97757",
};
const OTHER_COLORS = ["#6ea8fe", "#3ecf6e", "#56c2d6", "#e58fb5"];

export interface ContextView {
  /** Used share of the window, a whole percent. */
  percent: number;
  /** `124k / 200k` */
  label: string;
  /** One per category; `width` is its share of the window in percent. */
  rows: { name: string; tokens: string; color: string; width: number }[];
  free: string;
  autoCompact: string;
}

/** What the context ring and its card show (X34). */
export function contextView(c: ContextUsage): ContextView {
  let other = 0;
  return {
    percent: c.max > 0 ? Math.round((c.used / c.max) * 100) : 0,
    label: `${tokens(c.used)} / ${tokens(c.max)}`,
    rows: c.categories.map((cat) => ({
      name: cat.name,
      tokens: tokens(cat.tokens),
      color: CONTEXT_COLORS[cat.name] ?? OTHER_COLORS[other++ % OTHER_COLORS.length],
      width: c.max > 0 ? (cat.tokens / c.max) * 100 : 0,
    })),
    free: tokens(Math.max(0, c.max - c.used)),
    autoCompact: c.auto_compact_at && c.max > 0 ? `Auto-compacts at ${Math.round((c.auto_compact_at / c.max) * 100)}%` : "Auto-compact is off",
  };
}

const DAY = 86_400_000;

/**
 * The footer under a turn's final message (X16): `14s · 4:00 PM`. The end
 * time gains the weekday after today, and the date after the last 6 days.
 */
export function turnFooter(turn: TurnTime, now: number, locale?: string): string {
  const end = new Date(turn.ended_at);
  const midnight = (d: Date) => new Date(d.getFullYear(), d.getMonth(), d.getDate()).getTime();
  const days = Math.round((midnight(new Date(now)) - midnight(end)) / DAY);
  const time = { hour: "numeric", minute: "2-digit" } as const;
  const opts: Intl.DateTimeFormatOptions =
    days === 0
      ? time
      : days > 0 && days < 7
        ? { weekday: "short", ...time }
        : { year: end.getFullYear() === new Date(now).getFullYear() ? undefined : "numeric", month: "short", day: "numeric", ...time };
  // Newer ICU puts a narrow no-break space before AM/PM.
  return `${elapsed(turn.ended_at - turn.started_at)} · ${end.toLocaleString(locale, opts).replace(/\u202f/g, " ")}`;
}

/** Plain-text transcript for "Copy transcript". */
export function transcript(items: readonly ChatItem[]): string {
  return items
    .map((it) => {
      switch (it.kind) {
        case "user":
          return `> ${it.text.replace(/\n/g, "\n> ")}`;
        case "tool":
          return `[${it.tool?.name ?? "tool"}] ${it.tool?.summary ?? ""}${it.tool?.status === "denied" ? " (denied)" : ""}`;
        case "thinking":
          return "";
        default:
          return it.text;
      }
    })
    .filter(Boolean)
    .join("\n\n");
}

/** How tool calls show in the conversation (X14). */
export type ToolCallView = "collapsed" | "expanded";

/** One row of the conversation: an item, or a run of tool calls folded into one. */
export type ChatBlock = { kind: "item"; item: ChatItem } | { kind: "tools"; id: string; tools: ChatItem[] } | { kind: "agents"; id: string; tools: ChatItem[] };

/** Claude's tool that launches a subagent (X42). */
export const isAgentCall = (it: ChatItem) => it.kind === "tool" && (it.tool?.name === "Agent" || it.tool?.name === "Task");

/** Items that render nothing: no text yet, thinking that was redacted, or a tool item without its call. */
export const invisible = (it: ChatItem) => (it.kind === "assistant" && !it.text) || (it.kind === "thinking" && !it.partial && !it.text.trim()) || (it.kind === "tool" && !it.tool);

/**
 * The conversation's rows. Collapsed, each run of tool calls becomes one
 * group; text and thinking are never folded, so they end a run. Items that
 * render nothing are dropped and do not split a run. Runs of Agent calls
 * are always a block of their own (X42).
 */
export function chatBlocks(items: readonly ChatItem[], view: ToolCallView): ChatBlock[] {
  const blocks: ChatBlock[] = [];
  for (const it of items) {
    if (invisible(it)) continue;
    // Subagent launches get their own card in either view (X42).
    if (isAgentCall(it)) {
      const last = blocks[blocks.length - 1];
      if (last?.kind === "agents") last.tools.push(it);
      else blocks.push({ kind: "agents", id: it.id, tools: [it] });
      continue;
    }
    if (view === "collapsed" && it.kind === "tool") {
      const last = blocks[blocks.length - 1];
      if (last?.kind === "tools") last.tools.push(it);
      // Keyed by its first call, so the group keeps its open state as calls stream in.
      else blocks.push({ kind: "tools", id: it.id, tools: [it] });
      continue;
    }
    blocks.push({ kind: "item", item: it });
  }
  return blocks;
}

/** How many blocks a chat renders at first, and how many more each
 *  "Show earlier" adds (X81). */
export const BLOCKS_SHOWN = 200;

/** A block's key: its item's id, or its group's. */
export const blockKey = (b: ChatBlock) => (b.kind === "item" ? b.item.id : b.id);

/** The blocks to render so that the last one holding an item `isTarget`
 *  picks is among them: `limit`, plus as many steps of BLOCKS_SHOWN as it
 *  takes; `limit` when it is shown already or not there (X81). */
export function limitShowing(blocks: readonly ChatBlock[], limit: number, isTarget: (item: ChatItem) => boolean): number {
  const at = blocks.findLastIndex((b) => (b.kind === "item" ? isTarget(b.item) : b.tools.some(isTarget)));
  const need = at < 0 ? 0 : blocks.length - at;
  return need <= limit ? limit : limit + Math.ceil((need - limit) / BLOCKS_SHOWN) * BLOCKS_SHOWN;
}

/** Asks chat `id` to render earlier blocks until the last item `isTarget`
 *  picks is among them, for a jump to it such as Show in chat (X81). */
export function revealInChat(host: string, id: number, isTarget: (item: ChatItem) => boolean) {
  useChat.setState({ reveal: { key: chatKey(host, id), isTarget } });
}

/** Whether chat `id`'s items in memory hold one `isTarget` picks, rendered
 *  or among its earlier blocks, as a jump looks for it (X81). Read once, not
 *  followed. */
export const chatHasItem = (host: string, id: number, isTarget: (item: ChatItem) => boolean) => !!useChat.getState().chats[chatKey(host, id)]?.items.some(isTarget);

export const toolGroupLabel = (n: number) => `${n} tool call${n === 1 ? "" : "s"}`;

/** A group's status mark: running while any call runs, then the worst outcome. */
export function toolGroupStatus(tools: readonly ChatItem[]): ToolCall["status"] {
  const st = tools.map((t) => t.tool?.status);
  return st.includes("running") ? "running" : st.includes("error") ? "error" : st.includes("denied") ? "denied" : "ok";
}

/** Thinking squeezed onto one line for its collapsed row. */
export const thinkingPreview = (text: string) => text.replace(/\s+/g, " ").trim();

/** Thinking for its opened row, without the blank lines around it: Claude ends every thought with "\n\n". */
export const thinkingBody = (text: string) => text.replace(/^\s*\n/, "").trimEnd();

/** The whole command of a shell call, for its opened row: the row itself shows
 *  only the summary's first line. Null for other tools. */
export function toolCommand(tool: ToolCall): string | null {
  if (!["bash", "shell", "command"].includes(tool.name.toLowerCase())) return null;
  const input = tool.input as { command?: unknown; cmd?: unknown } | null;
  const cmd = typeof input?.command === "string" ? input.command : typeof input?.cmd === "string" ? input.cmd : null;
  return cmd?.trimEnd() || null;
}

/** The file a tool call names in its input, `file_path` (Read, Write,
 *  Edit, MultiEdit); null for one that names none. */
export function toolFile(tool: ToolCall): string | null {
  const file = (tool.input as { file_path?: unknown } | null)?.file_path;
  return typeof file === "string" ? file : null;
}

/** One question from Claude's `AskUserQuestion` tool input. */
export interface Question {
  question: string;
  header: string;
  options: { label: string; description: string }[];
  multiSelect: boolean;
}

/** The questions in an `AskUserQuestion` input; malformed entries are dropped. */
export function askQuestions(input: unknown): Question[] {
  const qs = (input as { questions?: unknown } | null)?.questions;
  if (!Array.isArray(qs)) return [];
  return qs
    .filter((q) => q && typeof q.question === "string")
    .map((q) => ({
      question: q.question,
      header: typeof q.header === "string" ? q.header : "",
      options: (Array.isArray(q.options) ? q.options : [])
        .filter((o: { label?: unknown }) => o && typeof o.label === "string")
        .map((o: { label: string; description?: unknown }) => ({ label: o.label, description: typeof o.description === "string" ? o.description : "" })),
      multiSelect: q.multiSelect === true,
    }));
}

/** What the user picked for one question: option labels and "Other" text. */
export interface QuestionPick {
  labels: string[];
  other: string;
}

/**
 * Answers keyed by question text, as `AskUserQuestion` expects them, or null
 * while a question is unanswered. Typed text replaces a single choice and is
 * added to multiple ones; multi-select answers are joined with ", ".
 */
export function questionAnswers(qs: readonly Question[], picks: readonly QuestionPick[]): Record<string, string> | null {
  const answers: Record<string, string> = {};
  for (const [i, q] of qs.entries()) {
    const p = picks[i] ?? { labels: [], other: "" };
    const other = p.other.trim();
    const answer = q.multiSelect ? [...p.labels, other].filter(Boolean).join(", ") : other || p.labels[0] || "";
    if (!answer) return null;
    answers[q.question] = answer;
  }
  return answers;
}

/** The plan in Claude's `ExitPlanMode` ask, or null when it has none (X20). */
export function planOf(ask: { tool: string; input: unknown }): { plan: string; file: string | null } | null {
  if (ask.tool !== "ExitPlanMode") return null;
  const input = ask.input as { plan?: unknown; planFilePath?: unknown } | null;
  if (typeof input?.plan !== "string" || !input.plan.trim()) return null;
  return { plan: input.plan, file: typeof input.planFilePath === "string" ? input.planFilePath : null };
}

/** What the user does with a plan: approve into the Settings mode (X24) or Manual, or send feedback. */
export type PlanChoice = "approve" | "ask" | "keepPlanning";

/** `chat.permission` parameters for a plan choice; null for empty feedback. */
export function planAnswer(choice: PlanChoice, feedback = "", approveMode: PlanApproveMode = "auto"): { decision: "allow" | "deny"; mode?: PlanApproveMode; message?: string } | null {
  if (choice === "approve") return { decision: "allow", mode: approveMode };
  if (choice === "ask") return { decision: "allow" };
  const message = feedback.trim();
  return message ? { decision: "deny", message } : null;
}

/** The approve button, named after the mode it switches to (X24). */
export const planApproveLabel = (mode: PlanApproveMode) => (mode === "auto" ? "Approve, auto mode" : "Approve, accept edits");
