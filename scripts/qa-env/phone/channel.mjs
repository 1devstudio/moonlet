// channel.mjs: how a phone's terminal output reaches the page. The real app hands the core a
// Tauri `Channel` (host_subscribe) and the core sends the PTY bytes down it. In a page,
// JSON.stringify turns a Channel into "__CHANNEL__:<callback id>", and the Channel takes a
// message only as { index, message }, with index counting up from 0 for that channel
// (@tauri-apps/api core.js keeps the order by it).
const PREFIX = '__CHANNEL__:';

// subs: Map host id -> { id, next }. A new subscription for a host replaces the old one, as
// Host::set_output does. Returns the callback id, or null (and keeps the old one) when `arg`
// is not a serialised Channel.
export function subscribe(subs, host, arg) {
  if (typeof arg !== 'string' || !arg.startsWith(PREFIX)) return null;
  const id = Number(arg.slice(PREFIX.length));
  if (!Number.isSafeInteger(id) || id < 0) return null;
  subs.set(host, { id, next: 0 });
  return id;
}

// One bridge line {output: {host, data: <base64>}} -> { id, payload } for the page's
// __TAURI_INTERNALS__.runCallback(id, payload), where payload.message is the bytes as numbers;
// null when that host has no subscription.
export function outputMessage(subs, line) {
  const { host, data } = line.output;
  const sub = subs.get(host);
  if (!sub) return null;
  return { id: sub.id, payload: { index: sub.next++, message: [...Buffer.from(data, 'base64')] } };
}
