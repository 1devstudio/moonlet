// Channels (X146) as the app keeps them: each host's rows, from
// `channel.list`, loaded again on `channel.changed` and `channel.post`.

import { create } from "zustand";
import { onDaemonEvent, rpc } from "./daemon";
import { EV, M, type ChannelRow, type Post } from "./protocol";
import { errorToast, useStore } from "./store";
import { useTeam } from "./teamStore";

interface ChannelsState {
  /** Channel rows per host, in the order made. */
  rows: Record<string, ChannelRow[]>;
  /** The channel the main area shows. */
  open: { host: string; id: string } | null;
  /** The loaded posts of each channel opened, oldest first, by `host:id`. */
  posts: Record<string, Post[]>;
}

export const useChannels = create<ChannelsState>(() => ({ rows: {}, open: null, posts: {} }));

/** How many posts opening a channel reads. */
const PAGE = 100;

const NO_POSTS: Post[] = [];
export const postsOf = (s: ChannelsState, host: string, id: string): Post[] => s.posts[`${host}:${id}`] ?? NO_POSTS;

/** Shows channel `id` in the main area, in place of a team page, with its last posts, and marks it read. */
export async function openChannel(host: string, id: string) {
  useTeam.setState({ open: null, overview: null, wiki: null });
  useChannels.setState({ open: { host, id } });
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
    if (e.name === EV.channelChanged || e.name === EV.channelPost) void loadChannels(e.host);
  });
  // Opening a session, or another workspace, leaves the channel.
  useStore.subscribe((s, p) => {
    if ((s.selected !== p.selected || s.workspace !== p.workspace) && useChannels.getState().open) useChannels.setState({ open: null });
  });
  // So does a team page.
  useTeam.subscribe((s, p) => {
    const page = s.open || s.overview || s.wiki;
    if (page && !(p.open || p.overview || p.wiki) && useChannels.getState().open) useChannels.setState({ open: null });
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
