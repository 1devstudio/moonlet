// Channels (X146) as the app keeps them: each host's rows, from
// `channel.list`, loaded again on `channel.changed` and `channel.post`.

import { create } from "zustand";
import { onDaemonEvent, rpc } from "./daemon";
import { EV, M, type ChannelRow } from "./protocol";
import { errorToast, useStore } from "./store";

interface ChannelsState {
  /** Channel rows per host, in the order made. */
  rows: Record<string, ChannelRow[]>;
  /** The channel the main area shows. */
  open: { host: string; id: string } | null;
}

export const useChannels = create<ChannelsState>(() => ({ rows: {}, open: null }));

export function openChannel(host: string, id: string) {
  useChannels.setState({ open: { host, id } });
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
    if (e.name === EV.channelChanged || e.name === EV.channelPost) void loadChannels(e.host);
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
