// Channels as the phone keeps them (X147): each host's rows, and the posts
// of the channels opened, kept current by the host's events.
import { heardPost, mergedPosts, readPosts, stillWaiting, waitingAsked } from "@desktop/lib/channelReads";
import { composers } from "@desktop/lib/channelComposer";
import { create } from "zustand";
import type { PickedFile } from "./channelView";
import { fetchFile, sendFile } from "@desktop/lib/channelTransfer";
import { rpc } from "@desktop/lib/daemon";
import { type ChannelDigest, type ChannelPinned, type ChannelRow, EV, M, type Post } from "@desktop/lib/protocol";
import { readStored, writeStored } from "@desktop/lib/storage";

interface ChannelData {
  /** None for a host whose daemon has no channels for a phone. */
  rows: Record<string, ChannelRow[] | undefined>;
  /** Oldest first, by `host:id`. */
  posts: Record<string, Post[]>;
  /** What each channel opened keeps pinned, by `host/id`. */
  pinned: Record<string, ChannelPinned>;
  /** The Asks, Blockers and Decisions of each channel that needs the user, for the Inbox, by `host:id`. */
  waiting: Record<string, Post[]>;
  /** Each workspace's latest digest, by `host:workspace`. */
  digests: Record<string, ChannelDigest | null>;
}

export const useChannelData = create<ChannelData>(() => ({ rows: {}, posts: {}, pinned: {}, waiting: {}, digests: {} }));

/** How many posts opening a channel reads. */
const PAGE = 100;
const NONE: Post[] = [];
export const postsOf = (s: ChannelData, host: string, id: string): Post[] => s.posts[`${host}:${id}`] ?? NONE;
export const waitingOf = (s: ChannelData, host: string, id: string): Post[] => s.waiting[`${host}:${id}`] ?? NONE;
export const channelOf = (s: ChannelData, host: string, id: string): ChannelRow | undefined => s.rows[host]?.find((r) => r.id === id);

const addPosts = (key: string, more: readonly Post[], over: boolean) =>
  useChannelData.setState((s) => {
    const had = s.posts[key] ?? NONE;
    return { posts: { ...s.posts, [key]: over ? mergedPosts(had, more) : mergedPosts(more, had) } };
  });

/** Reads `host`'s channels, and what waits in those that need the user, which the Inbox shows; `again` after being offline, when events were missed. */
export async function loadChannels(host: string, again = false) {
  const rows = await rpc<ChannelRow[]>(host, M.channelList, {}).catch(() => undefined);
  useChannelData.setState((s) => ({ rows: { ...s.rows, [host]: rows } }));
  if (again && rows) useChannelData.setState((s) => ({ waiting: stillWaiting(s.waiting, host, rows) }));
  const { waiting } = useChannelData.getState();
  await Promise.all((rows ?? []).filter((r) => r.needs_you && (again || !waiting[`${host}:${r.id}`])).map((r) => loadWaiting(host, r.id).catch(() => {})));
}

async function loadWaiting(host: string, id: string) {
  const key = `${host}:${id}`;
  const posts = await readPosts(key, () => rpc<Post[]>(host, M.channelRead, waitingAsked(id)));
  useChannelData.setState((s) => ({ waiting: { ...s.waiting, [key]: posts } }));
}

/** Reads channel `id`'s last posts in place of those loaded, with what an event brought meanwhile. */
export async function openPosts(host: string, id: string) {
  const key = `${host}:${id}`;
  // From here events are kept, before the reply has come.
  addPosts(key, [], true);
  const posts = await readPosts(key, () => rpc<Post[]>(host, M.channelRead, { id, limit: PAGE }));
  useChannelData.setState((s) => ({ posts: { ...s.posts, [key]: posts } }));
}

/** Reads the posts before channel `id`'s first loaded one. */
export async function loadEarlier(host: string, id: string) {
  const before = postsOf(useChannelData.getState(), host, id)[0]?.seq;
  if (!before) return;
  const page = await rpc<Post[]>(host, M.channelRead, { id, before, limit: PAGE });
  // Unless they were read anew meanwhile.
  if (postsOf(useChannelData.getState(), host, id)[0]?.seq === before) addPosts(`${host}:${id}`, page, false);
}

export async function loadDigest(host: string, workspace: string) {
  const digest = await rpc<ChannelDigest | null>(host, M.channelDigest, { workspace }).catch(() => null);
  useChannelData.setState((s) => ({ digests: { ...s.digests, [`${host}:${workspace}`]: digest } }));
}

/** The channel looked at last: its tasks follow the board and its sessions. */
let looked: { host: string; id: string } | null = null;

export async function loadPinned(host: string, id: string) {
  looked = { host, id };
  const pinned = await rpc<ChannelPinned>(host, M.channelPinned, { id });
  useChannelData.setState((s) => ({ pinned: { ...s.pinned, [`${host}/${id}`]: pinned } }));
}

/** Takes in a host's event; any but a channel's changes nothing. */
export function channelEvent(host: string, name: string, data: unknown) {
  if ((name === EV.tasksChanged || name === EV.sessionsChanged) && looked?.host === host) void loadPinned(host, looked.id).catch(() => {});
  if (name !== EV.channelPost && name !== EV.channelChanged) return;
  const p = name === EV.channelPost ? (data as { post?: Post } | null)?.post : undefined;
  const key = p && `${host}:${p.channel}`;
  if (p && key) {
    heardPost(key, p);
    const had = useChannelData.getState().posts[key];
    // One from before the loaded ones is read with those between.
    if (had && p.seq >= (had[0]?.seq ?? 0)) addPosts(key, [p], true);
    useChannelData.setState((s) => (s.waiting[key] ? { waiting: { ...s.waiting, [key]: mergedPosts(s.waiting[key], [p]) } } : s));
  }
  const id = p?.channel ?? (data as { id?: string } | null)?.id;
  if (id && looked?.host === host && looked.id === id) void loadPinned(host, id).catch(() => {});
  void loadChannels(host);
}

/** Creates a channel; its id. */
export async function createChannel(host: string, params: { workspace: string; name: string; projects: string[]; goal: string; teammates: string[]; task: string | null }): Promise<string> {
  const had = useChannelData.getState().rows[host] ?? [];
  const c = await rpc<ChannelRow>(host, M.channelCreate, params);
  await loadChannels(host);
  // It is made, whether or not the list could be read again.
  if (!channelOf(useChannelData.getState(), host, c.id)) useChannelData.setState((s) => ({ rows: { ...s.rows, [host]: [...(s.rows[host] ?? had), c] } }));
  return c.id;
}

/** The summary closing the channel would save: moonlet's draft, or a teammate's rewrite of it. */
export const summaryDraft = (host: string, id: string, rewriteWith?: string) => rpc<string>(host, M.channelSummary, { id, rewrite_with: rewriteWith ?? null });

export async function closeChannel(host: string, id: string, summary: string) {
  await rpc(host, M.channelClose, { id, summary });
  await loadChannels(host);
}

export async function reopenChannel(host: string, id: string) {
  await rpc(host, M.channelReopen, { id });
  await loadChannels(host);
}

export const setGoal = (host: string, id: string, goal: string) => rpc(host, M.channelUpdate, { id, goal: goal.trim() });
export const markRead = (host: string, id: string, seq: number) => rpc(host, M.channelMarkRead, { id, seq }).catch(() => {});
/** Posts `text` with `files`, each sent to the channel's workspace first. */
export async function sendPost(host: string, c: Pick<ChannelRow, "id" | "workspace">, text: string, files: readonly File[] = []) {
  const sent = [];
  for (const f of files) sent.push(await sendFile(host, c.workspace, f));
  await rpc<Post>(host, M.channelPost, { id: c.id, text, ...(sent.length > 0 && { files: sent }) });
}

/** A file one of channel `id`'s posts carries. An SVG needs its type to show as an image. */
export async function readFile(host: string, id: string, file: { sha256: string; name: string; size: number }): Promise<Blob> {
  const parts = (await fetchFile(host, id, file)).map((p) => Uint8Array.from(atob(p), (c) => c.charCodeAt(0)));
  return new Blob(parts, { type: /\.svg$/i.test(file.name) ? "image/svg+xml" : "" });
}

export async function updateChannel(host: string, id: string, change: { name: string } | { teammates: string[] }) {
  await rpc(host, M.channelUpdate, { id, ...change });
  await loadChannels(host);
}
export const stopChannel = (host: string, id: string) => rpc(host, M.channelStop, { id });
export const resumeChannel = (host: string, id: string) => rpc(host, M.channelResume, { id });

/** What the user is writing in each channel, by `host/id`; its text outlives the app. */
const draftKey = (key: string) => `moonlet.channel-draft.${key}`;
export const channelBoxes = composers<PickedFile>({ read: (key) => readStored(draftKey(key)) ?? "", write: (key, text) => writeStored(draftKey(key), text) });

/** Sends what is written in channel `c` with the files that can go; one that fails goes back to its composer. */
export const sendBox = (host: string, c: Pick<ChannelRow, "id" | "workspace">): Promise<boolean> => {
  const key = `${host}/${c.id}`;
  return channelBoxes.send(key, channelBoxes.of(key).files.filter((f) => f.ok), (text, files) => sendPost(host, c, text.trim(), files.map((f) => f.file)).then(() => true));
};
