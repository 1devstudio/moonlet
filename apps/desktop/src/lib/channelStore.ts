// Channels (X146) as the app keeps them: each host's rows, from
// `channel.list`, loaded again on `channel.changed` and `channel.post`.

import { heardPost, mergedPosts, readPosts, stillWaiting, waitingAsked } from "./channelReads";
import { create } from "zustand";
import { composers } from "./channelComposer";
import { fetchFile, sendFile } from "./channelTransfer";
import { onDaemonEvent, openAttachedFile, rpc } from "./daemon";
import { EV, M, type ChannelDigest, type ChannelPinned, type ChannelRow, type Post, type PostDelivery } from "./protocol";
import { errorToast, toast, useStore } from "./store";
import { useTeam } from "./teamStore";

interface ChannelsState {
  /** Channel rows per host, in the order made. */
  rows: Record<string, ChannelRow[]>;
  /** The channel the main area shows. */
  open: { host: string; id: string } | null;
  /** The loaded posts of each channel opened, oldest first, by `host:id`. */
  posts: Record<string, Post[]>;
  /** The Asks, Blockers and Decisions of each channel that needs the user, for the Inbox, by `host:id`. */
  waiting: Record<string, Post[]>;
  /** The pinned state of each channel opened, by `host:id`. */
  pinned: Record<string, ChannelPinned>;
  /** The Inbox, when the main area shows it in place of a channel. */
  inbox: { host: string; workspace: string } | null;
  /** Who is in a channel while a change of it is on its way, by `host:channel`. */
  members: Record<string, string[]>;
  /** The latest digest of each workspace, by `host:workspace`. */
  digests: Record<string, ChannelDigest | null>;
}

// One store per page, as `store.ts`'s: a hot-reloaded copy would be empty.
const g = globalThis as { __moonletChannels?: ReturnType<typeof makeChannels> };
const makeChannels = () => create<ChannelsState>(() => ({ rows: {}, open: null, posts: {}, waiting: {}, pinned: {}, inbox: null, members: {}, digests: {} }));
export const useChannels = (g.__moonletChannels ??= makeChannels());

/** How many posts opening a channel reads. */
const PAGE = 100;

const NO_POSTS: Post[] = [];
export const postsOf = (s: ChannelsState, host: string, id: string): Post[] => s.posts[`${host}:${id}`] ?? NO_POSTS;

export const waitingOf = (s: ChannelsState, host: string, id: string): Post[] => s.waiting[`${host}:${id}`] ?? NO_POSTS;
/** Whether a channel or the Inbox has the main area: a session's row and its panel do not show then. */
export const channelPageShown = (s: Pick<ChannelsState, "open" | "inbox">): boolean => !!s.open || !!s.inbox;

/** Shows channel `id` in the main area, in place of a team page, with its last posts, and marks it read. */
export async function openChannel(host: string, id: string) {
  useTeam.setState({ open: null, overview: null, wiki: null });
  useChannels.setState({ open: { host, id }, inbox: null });
  useStore.setState({ showArtifacts: false, showHistory: false });
  void loadPinned(host, id);
  try {
    const posts = await readLast(host, id);
    const last = posts[posts.length - 1];
    if (last) void markChannelRead(host, { id, last_seq: last.seq });
  } catch (e) {
    errorToast(e);
  }
}

/** Reads channel `id`'s last posts in place of those loaded, with what an event brought meanwhile. */
async function readLast(host: string, id: string): Promise<Post[]> {
  const key = `${host}:${id}`;
  // From here events are kept, before the reply has come.
  useChannels.setState((s) => ({ posts: { ...s.posts, [key]: s.posts[key] ?? [] } }));
  const posts = await readPosts(key, () => rpc<Post[]>(host, M.channelRead, { id, limit: PAGE }));
  useChannels.setState((s) => ({ posts: { ...s.posts, [key]: posts } }));
  return posts;
}

/** Reads the posts before channel `id`'s first loaded one. */
export async function loadEarlier(host: string, id: string) {
  const key = `${host}:${id}`;
  const before = postsOf(useChannels.getState(), host, id)[0]?.seq;
  if (!before) return;
  try {
    const page = await rpc<Post[]>(host, M.channelRead, { id, before, limit: PAGE });
    // Unless they were read anew meanwhile.
    useChannels.setState((s) => (s.posts[key]?.[0]?.seq === before ? { posts: { ...s.posts, [key]: [...page, ...s.posts[key]] } } : s));
  } catch (e) {
    errorToast(e);
  }
}

/** Adds post `p`, which the daemon told of, where its channel's are loaded. */
function received(host: string, p: Post) {
  const key = `${host}:${p.channel}`;
  heardPost(key, p);
  // An answer or a decision comes again as the same post, changed. One from
  // before the loaded ones is read with those between.
  useChannels.setState((s) => ({
    ...(s.posts[key] && p.seq >= (s.posts[key][0]?.seq ?? 0) && { posts: { ...s.posts, [key]: mergedPosts(s.posts[key], [p]) } }),
    ...(s.waiting[key] && { waiting: { ...s.waiting, [key]: mergedPosts(s.waiting[key], [p]) } }),
  }));
  const open = useChannels.getState().open;
  if (open?.host === host && open.id === p.channel) void markChannelRead(host, { id: p.channel, last_seq: p.seq });
}

const NONE: ChannelRow[] = [];
export const channelsOf = (s: ChannelsState, host: string | undefined): ChannelRow[] => (host ? s.rows[host] : undefined) ?? NONE;

/** Reads `host`'s channels, and what waits in those that need the user; `again` after it was away, when events were missed. */
export async function loadChannels(host: string, again = false) {
  // A daemon from before X145 has no channels.
  const rows = await rpc<ChannelRow[]>(host, M.channelList, {}).catch(() => NONE);
  useChannels.setState((s) => ({ rows: { ...s.rows, [host]: rows } }));
  // The Inbox counts what waits in the channels that need the user, so
  // their posts are read before it opens; events keep them current.
  if (again) useChannels.setState((s) => ({ waiting: stillWaiting(s.waiting, host, rows) }));
  const { waiting, open } = useChannels.getState();
  for (const r of rows) if (r.needs_you && (again || !waiting[`${host}:${r.id}`])) void loadWaiting(host, r.id);
  if (again && open?.host === host) {
    void loadPinned(host, open.id);
    void readLast(host, open.id)
      .then((posts) => {
        const now = useChannels.getState().open;
        const last = posts[posts.length - 1];
        if (last && now?.host === host && now.id === open.id) void markChannelRead(host, { id: open.id, last_seq: last.seq });
      })
      .catch(() => {});
  }
}

async function loadWaiting(host: string, id: string) {
  const key = `${host}:${id}`;
  const posts = await readPosts(key, () => rpc<Post[]>(host, M.channelRead, waitingAsked(id))).catch(() => null);
  if (posts) useChannels.setState((s) => ({ waiting: { ...s.waiting, [key]: posts } }));
}

/** Shows the Inbox of workspace `workspace` in the main area, with its latest digest. */
export async function openInbox(host: string, workspace: string) {
  useTeam.setState({ open: null, overview: null, wiki: null });
  useChannels.setState({ open: null, inbox: { host, workspace } });
  useStore.setState({ showArtifacts: false, showHistory: false });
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
    if (e.name === EV.channelChanged || e.name === EV.channelPost) void loadChannels(e.host);
    // Its tasks' states come from the board and from its sessions.
    if (e.name === EV.channelChanged || e.name === EV.channelPost || e.name === EV.tasksChanged || e.name === EV.sessionsChanged) {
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
    for (const h of Object.values(s.hosts)) if (h.status === "connected" && p.hosts[h.id]?.status !== "connected") void loadChannels(h.id, true);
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

/** Posts message `text` in channel `id`, reaching a teammate at work as `delivery` says; whether it was sent. */
export async function sendPost(host: string, id: string, text: string, files: { sha256: string; name: string }[] = [], delivery: PostDelivery = "queue"): Promise<boolean> {
  const trimmed = text.trim();
  if (!trimmed && files.length === 0) return false;
  try {
    await rpc(host, M.channelPost, { id, text: trimmed, ...(files.length > 0 && { files }), ...(delivery !== "queue" && { delivery }) });
    return true;
  } catch (e) {
    errorToast(e);
    return false;
  }
}

/** Sends `file` to the workspace's channel files; what a post names it by, or null on an error, which it shows. */
export async function uploadFile(host: string, workspace: string, file: File): Promise<{ sha256: string; name: string } | null> {
  try {
    return await sendFile(host, workspace, file);
  } catch (e) {
    errorToast(e);
    return null;
  }
}

/** Opens a file one of channel `id`'s posts carries, on the user's click. */
export async function openAttachment(host: string, id: string, file: { sha256: string; name: string; size: number }) {
  try {
    const parts = await fetchFile(host, id, file);
    if ((await openAttachedFile(file.name, file.sha256, parts)) === "shown") toast(`moonlet does not open files like ${file.name}: it is in Finder.`);
  } catch (e) {
    errorToast(e);
  }
}

/** Answers an Ask or a Blocker with one of its options or text; whether it was taken. */
export async function answerPost(host: string, id: string, post: string, answer: { option: string } | { text: string }): Promise<boolean> {
  const said = "option" in answer ? { option: answer.option } : { text: answer.text.trim() };
  try {
    await rpc(host, M.channelAnswer, { id, post, ...said });
    return true;
  } catch (e) {
    errorToast(e);
    return false;
  }
}

const makeBoxes = () => composers<File>({ read: () => "", write: () => {} });
const b = globalThis as { __moonletChannelBoxes?: ReturnType<typeof makeBoxes> };
/** What the user is writing in each channel, by `host:id`, until the app quits. */
export const channelBoxes = (b.__moonletChannelBoxes ??= makeBoxes());

/** Sends what is written in channel `c`, its files first; one that fails goes back to its composer. */
export const sendBox = (host: string, c: { id: string; workspace: string }, delivery: PostDelivery = "queue"): Promise<boolean> => {
  const key = `${host}:${c.id}`;
  return channelBoxes.send(key, channelBoxes.of(key).files, async (text, files) => {
    const refs = [];
    for (const f of files) {
      const ref = await uploadFile(host, c.workspace, f);
      if (!ref) return false;
      refs.push(ref);
    }
    return sendPost(host, c.id, text, refs, delivery);
  });
};

/** Approves or rejects a proposed Decision. */
export async function decidePost(host: string, id: string, post: string, approve: boolean) {
  await rpc(host, M.channelDecide, { id, post, approve }).catch(errorToast);
}

/** Allows or refuses what a channel's session or chat asks to use, in the chat that asks. */
export async function answerPermission(host: string, terminal: number, ask: string, approve: boolean) {
  await answerAsked(host, terminal, ask, { decision: approve ? "allow" : "deny" });
}

/** Answers what a teammate's chat in a channel asks: a question with its `answers`, a plan with the mode it goes on in or the feedback. */
export async function answerAsked(host: string, terminal: number, ask: string, answer: { decision: "allow" | "deny"; answers?: Record<string, string>; mode?: string; message?: string }) {
  await rpc(host, M.chatPermission, { id: terminal, ask, ...answer }).catch(errorToast);
}

export const pinnedOf = (s: ChannelsState, host: string, id: string): ChannelPinned | undefined => s.pinned[`${host}:${id}`];

async function loadPinned(host: string, id: string) {
  const pinned = await rpc<ChannelPinned>(host, M.channelPinned, { id }).catch(() => null);
  if (pinned) useChannels.setState((s) => ({ pinned: { ...s.pinned, [`${host}:${id}`]: pinned } }));
}

/** Sets channel `id`'s goal; whether it was taken. */
export async function setGoal(host: string, id: string, goal: string): Promise<boolean> {
  try {
    await rpc(host, M.channelUpdate, { id, goal: goal.trim() });
    return true;
  } catch (e) {
    errorToast(e);
    return false;
  }
}

/** The last change of when a channel pauses, by channel. */
const pausing = new Map<string, Promise<void>>();

/** Sets how many replies between its teammates pause channel `id`; 0 is no limit. Each change waits for the one before it: a host may answer two at once in either order. */
export function setPauseAfter(host: string, id: string, replies: number): Promise<void> {
  const key = `${host}:${id}`;
  const change: Promise<void> = (pausing.get(key) ?? Promise.resolve())
    .then(() => rpc(host, M.channelUpdate, { id, pause_after: replies }))
    .then(() => undefined, errorToast)
    .then(() => {
      if (pausing.get(key) === change) pausing.delete(key);
    });
  pausing.set(key, change);
  return change;
}

/** The last change of who is in a channel, by channel, while one is on its way. */
const changing = new Map<string, Promise<void>>();

const NOBODY: string[] = [];
/** Who is in a channel, with what was just checked or unchecked. */
export const membersOf = (s: ChannelsState, host: string, id: string): readonly string[] => s.members[`${host}:${id}`] ?? channelsOf(s, host).find((c) => c.id === id)?.teammates ?? NOBODY;

/** Invites `mate` to a channel, or takes them out (X146). The daemon takes the whole list, so each change builds on the one before it, not on what the daemon last said. */
export function inviteTeammate(host: string, id: string, mate: string, on: boolean) {
  const key = `${host}:${id}`;
  const others = membersOf(useChannels.getState(), host, id).filter((m) => m !== mate);
  const teammates = on ? [...others, mate] : others;
  useChannels.setState((s) => ({ members: { ...s.members, [key]: teammates } }));
  const change: Promise<void> = (changing.get(key) ?? Promise.resolve())
    .then(() => rpc(host, M.channelUpdate, { id, teammates }))
    .catch(errorToast)
    .then(async () => {
      if (changing.get(key) !== change) return;
      changing.delete(key);
      await loadChannels(host);
      if (changing.has(key)) return;
      useChannels.setState(({ members: { [key]: _, ...members } }) => ({ members }));
    });
  changing.set(key, change);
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
