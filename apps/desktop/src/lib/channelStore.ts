// Channels (X146) as the app keeps them: each host's rows, from
// `channel.list`, loaded again on `channel.changed` and `channel.post`.

import { create } from "zustand";
import { uploadParts } from "./channelAttach";
import { onDaemonEvent, openAttachedFile, rpc } from "./daemon";
import { EV, M, type ChannelDigest, type ChannelPinned, type ChannelRow, type Post } from "./protocol";
import { errorToast, toast, useStore } from "./store";
import { useTeam } from "./teamStore";

interface ChannelsState {
  /** Channel rows per host, in the order made. */
  rows: Record<string, ChannelRow[]>;
  /** The channel the main area shows. */
  open: { host: string; id: string } | null;
  /** The loaded posts of each channel opened, oldest first, by `host:id`. */
  posts: Record<string, Post[]>;
  /** The pinned state of each channel opened, by `host:id`. */
  pinned: Record<string, ChannelPinned>;
  /** The Inbox, when the main area shows it in place of a channel. */
  inbox: { host: string; workspace: string } | null;
  /** The latest digest of each workspace, by `host:workspace`. */
  digests: Record<string, ChannelDigest | null>;
}

// One store per page, as `store.ts`'s: a hot-reloaded copy would be empty.
const g = globalThis as { __moonletChannels?: ReturnType<typeof makeChannels> };
const makeChannels = () => create<ChannelsState>(() => ({ rows: {}, open: null, posts: {}, pinned: {}, inbox: null, digests: {} }));
export const useChannels = (g.__moonletChannels ??= makeChannels());

/** How many posts opening a channel reads. */
const PAGE = 100;

const NO_POSTS: Post[] = [];
export const postsOf = (s: ChannelsState, host: string, id: string): Post[] => s.posts[`${host}:${id}`] ?? NO_POSTS;

/** Shows channel `id` in the main area, in place of a team page, with its last posts, and marks it read. */
export async function openChannel(host: string, id: string) {
  useTeam.setState({ open: null, overview: null, wiki: null });
  useChannels.setState({ open: { host, id }, inbox: null });
  void loadPinned(host, id);
  try {
    const posts = await rpc<Post[]>(host, M.channelRead, { id, limit: PAGE });
    useChannels.setState((s) => ({ posts: { ...s.posts, [`${host}:${id}`]: posts } }));
    const last = posts[posts.length - 1];
    if (last) void markChannelRead(host, { id, last_seq: last.seq });
  } catch (e) {
    errorToast(e);
  }
}

/** Adds post `p`, which the daemon told of, to its channel's loaded feed. */
function received(host: string, p: Post) {
  const key = `${host}:${p.channel}`;
  useChannels.setState((s) => {
    const had = s.posts[key];
    if (!had) return s;
    // An answer or a decision comes again as the same post, changed.
    const kept = had.filter((x) => x.id !== p.id);
    return { posts: { ...s.posts, [key]: [...kept, p].sort((a, b) => a.seq - b.seq) } };
  });
  const open = useChannels.getState().open;
  if (open?.host === host && open.id === p.channel) void markChannelRead(host, { id: p.channel, last_seq: p.seq });
}

const NONE: ChannelRow[] = [];
export const channelsOf = (s: ChannelsState, host: string | undefined): ChannelRow[] => (host ? s.rows[host] : undefined) ?? NONE;

export async function loadChannels(host: string) {
  // A daemon from before X145 has no channels.
  const rows = await rpc<ChannelRow[]>(host, M.channelList, {}).catch(() => NONE);
  useChannels.setState((s) => ({ rows: { ...s.rows, [host]: rows } }));
  // The Inbox counts what waits in the channels that need the user, so
  // their posts are read before it opens; events keep them current.
  const have = useChannels.getState().posts;
  for (const r of rows) if (r.needs_you && !have[`${host}:${r.id}`]) void loadPosts(host, r.id);
}

async function loadPosts(host: string, id: string) {
  const posts = await rpc<Post[]>(host, M.channelRead, { id, limit: PAGE }).catch(() => null);
  if (posts) useChannels.setState((s) => ({ posts: { ...s.posts, [`${host}:${id}`]: posts } }));
}

/** Shows the Inbox of workspace `workspace` in the main area, with its latest digest. */
export async function openInbox(host: string, workspace: string) {
  useTeam.setState({ open: null, overview: null, wiki: null });
  useChannels.setState({ open: null, inbox: { host, workspace } });
  const digest = await rpc<ChannelDigest | null>(host, M.channelDigest, { workspace }).catch(() => null);
  useChannels.setState((s) => ({ digests: { ...s.digests, [`${host}:${workspace}`]: digest } }));
}

let started = false;

export function startChannels() {
  if (started) return;
  started = true;
  void onDaemonEvent((e) => {
    if (e.name === EV.channelPost) {
      const p = (e.data as { post?: Post } | null)?.post;
      if (p) received(e.host, p);
    }
    if (e.name === EV.channelChanged || e.name === EV.channelPost) {
      void loadChannels(e.host);
      const open = useChannels.getState().open;
      if (open?.host === e.host) void loadPinned(open.host, open.id);
    }
  });
  // Opening a session, or another workspace, leaves the channel.
  useStore.subscribe((s, p) => {
    const c = useChannels.getState();
    if ((s.selected !== p.selected || s.workspace !== p.workspace) && (c.open || c.inbox)) useChannels.setState({ open: null, inbox: null });
  });
  // So does a team page.
  useTeam.subscribe((s, p) => {
    const page = s.open || s.overview || s.wiki;
    const c = useChannels.getState();
    if (page && !(p.open || p.overview || p.wiki) && (c.open || c.inbox)) useChannels.setState({ open: null, inbox: null });
  });
  // As the team does: the hosts the store keeps, connected now or later.
  useStore.subscribe((s, p) => {
    if (s.hosts === p.hosts) return;
    for (const h of Object.values(s.hosts)) if (h.status === "connected" && p.hosts[h.id]?.status !== "connected") void loadChannels(h.id);
  });
  for (const h of Object.values(useStore.getState().hosts)) if (h.status === "connected") void loadChannels(h.id);
}

/** Renames channel `id`, which changes its slug; the daemon refuses a slug the workspace has. */
export async function renameChannel(host: string, id: string, name: string) {
  const trimmed = name.trim();
  if (!trimmed) return;
  try {
    await rpc(host, M.channelUpdate, { id, name: trimmed });
  } catch (e) {
    errorToast(e);
  }
}

/** Marks channel `c` read up to its last post. */
export async function markChannelRead(host: string, c: { id: string; last_seq: number }) {
  await rpc(host, M.channelMarkRead, { id: c.id, seq: c.last_seq }).catch(errorToast);
}

/** Posts message `text` in channel `id`; whether it was sent. */
export async function sendPost(host: string, id: string, text: string, files: { sha256: string; name: string }[] = []): Promise<boolean> {
  const trimmed = text.trim();
  if (!trimmed && files.length === 0) return false;
  try {
    await rpc(host, M.channelPost, { id, text: trimmed, ...(files.length > 0 && { files }) });
    return true;
  } catch (e) {
    errorToast(e);
    return false;
  }
}

/** Sends `file` to the workspace's channel files, in parts unless the host has it already; what a post names it by, or null on an error, which it shows. */
export async function uploadFile(host: string, workspace: string, file: File): Promise<{ sha256: string; name: string } | null> {
  try {
    const bytes = new Uint8Array(await file.arrayBuffer());
    const sha256 = [...new Uint8Array(await crypto.subtle.digest("SHA-256", bytes))].map((b) => b.toString(16).padStart(2, "0")).join("");
    const begun = await rpc<{ upload?: string | null; have: boolean }>(host, M.channelUploadBegin, { workspace, name: file.name, size: file.size, sha256 });
    if (!begun.have && begun.upload) {
      for (const [start, end] of uploadParts(bytes.length)) {
        await rpc(host, M.channelUploadPart, { upload: begun.upload, offset: start, data: base64(bytes.subarray(start, end)) });
      }
      await rpc(host, M.channelUploadFinish, { upload: begun.upload });
    }
    return { sha256, name: file.name };
  } catch (e) {
    errorToast(e);
    return null;
  }
}

/** Opens a file one of channel `id`'s posts carries, on the user's click. */
export async function openAttachment(host: string, id: string, file: { sha256: string; name: string; size: number }) {
  try {
    const parts: string[] = [];
    for (let at = 0; at < file.size; ) {
      const { data } = await rpc<{ data: string; size: number }>(host, M.channelAttachment, { id, sha256: file.sha256, offset: at });
      const got = atob(data).length;
      if (got === 0) throw new Error(`${file.name} did not arrive whole`);
      parts.push(data);
      at += got;
    }
    if ((await openAttachedFile(file.name, file.sha256, parts)) === "shown") toast(`moonlet does not open files like ${file.name}: it is in Finder.`);
  } catch (e) {
    errorToast(e);
  }
}

function base64(bytes: Uint8Array): string {
  let s = "";
  for (let i = 0; i < bytes.length; i += 0x8000) s += String.fromCharCode(...bytes.subarray(i, i + 0x8000));
  return btoa(s);
}

/** Answers an Ask or a Blocker with one of its options or text. */
export async function answerPost(host: string, id: string, post: string, answer: { option: string } | { text: string }) {
  const said = "option" in answer ? { option: answer.option } : { text: answer.text.trim() };
  await rpc(host, M.channelAnswer, { id, post, ...said }).catch(errorToast);
}

/** Approves or rejects a proposed Decision. */
export async function decidePost(host: string, id: string, post: string, approve: boolean) {
  await rpc(host, M.channelDecide, { id, post, approve }).catch(errorToast);
}

/** Allows or refuses what a channel's session asks to use, in the chat that asks. */
export async function answerPermission(host: string, terminal: number, ask: string, approve: boolean) {
  await rpc(host, M.chatPermission, { id: terminal, ask, decision: approve ? "allow" : "deny" }).catch(errorToast);
}

export const pinnedOf = (s: ChannelsState, host: string, id: string): ChannelPinned | undefined => s.pinned[`${host}:${id}`];

async function loadPinned(host: string, id: string) {
  const pinned = await rpc<ChannelPinned>(host, M.channelPinned, { id }).catch(() => null);
  if (pinned) useChannels.setState((s) => ({ pinned: { ...s.pinned, [`${host}:${id}`]: pinned } }));
}

/** Sets channel `id`'s goal. */
export async function setGoal(host: string, id: string, goal: string) {
  await rpc(host, M.channelUpdate, { id, goal: goal.trim() }).catch(errorToast);
}

/** Sets who is in a channel: invites the new ones, removes the dropped ones (X146). */
export async function setTeammates(host: string, id: string, teammates: string[]) {
  await rpc(host, M.channelUpdate, { id, teammates }).catch(errorToast);
}

/** The summary closing channel `id` would save: moonlet's draft, or `rewriteWith`'s rewrite of it; null on an error, which it shows. */
export async function summaryDraft(host: string, id: string, rewriteWith?: string): Promise<string | null> {
  try {
    return await rpc<string>(host, M.channelSummary, { id, rewrite_with: rewriteWith ?? null });
  } catch (e) {
    errorToast(e);
    return null;
  }
}

/** Saves the summary to the channel's projects' wikis and archives it; whether it did. */
export async function closeChannel(host: string, id: string, summary: string): Promise<boolean> {
  try {
    await rpc(host, M.channelClose, { id, summary });
    return true;
  } catch (e) {
    errorToast(e);
    return false;
  }
}

/** Stop: interrupts the channel's chats and keeps it paused until the user posts. */
export async function stopChannel(host: string, id: string) {
  await rpc(host, M.channelStop, { id }).catch(errorToast);
}

/** Let them continue: ends a runaway pause and restarts the count. */
export async function resumeChannel(host: string, id: string) {
  await rpc(host, M.channelResume, { id }).catch(errorToast);
}

/** Makes an archived channel active again. */
export async function reopenChannel(host: string, id: string) {
  await rpc(host, M.channelReopen, { id }).catch(errorToast);
}

/** Creates a channel and opens it; whether it was made. */
export async function createChannel(host: string, params: { workspace: string; name: string; projects: string[]; goal: string; teammates: string[]; task: string | null }): Promise<boolean> {
  try {
    const c = await rpc<ChannelRow>(host, M.channelCreate, params);
    await loadChannels(host);
    await openChannel(host, c.id);
    return true;
  } catch (e) {
    errorToast(e);
    return false;
  }
}
