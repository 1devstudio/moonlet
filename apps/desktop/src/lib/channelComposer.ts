// The message being written in each channel (X146, X147), for the Mac and the
// phone: kept outside the screen, which another one replaces at any time, so
// a send that fails after the user left puts its text and files back.

import { create } from "zustand";
import { putBack } from "./channelCompose";

export interface ChannelBox<F> {
  text: string;
  files: F[];
  sending: boolean;
  /** Why the last send failed, when its delivery threw. */
  error: string | null;
}

const said = (e: unknown): string => (e && typeof e === "object" && "message" in e ? String(e.message) : String(e));

/** The composers of an app's channels, each by a key; `kept` is where their texts outlive the app, if anywhere. */
export function composers<F>(kept: { read: (key: string) => string; write: (key: string, text: string) => void }) {
  type Boxes = Record<string, ChannelBox<F>>;
  const use = create<Boxes>(() => ({}));
  // One object per key until it changes, as a store's selector needs.
  const fresh = new Map<string, ChannelBox<F>>();
  const of = (key: string, s: Boxes = use.getState()): ChannelBox<F> => {
    if (s[key]) return s[key];
    let box = fresh.get(key);
    if (!box) fresh.set(key, (box = { text: kept.read(key), files: [], sending: false, error: null }));
    return box;
  };
  const patch = (key: string, change: (was: ChannelBox<F>) => Partial<ChannelBox<F>>) => {
    const was = of(key);
    const now = { ...was, ...change(was) };
    use.setState({ [key]: now });
    if (now.text === was.text) return;
    try {
      kept.write(key, now.text);
    } catch (e) {
      // It is still on the screen; only a restart would lose it.
      console.warn("a channel's draft was not kept", e);
    }
  };
  return {
    use,
    of,
    setText: (key: string, text: string) => patch(key, () => ({ text })),
    setFiles: (key: string, files: F[]) => patch(key, () => ({ files })),
    /** Sends the text with `files` through `deliver`, one message at a time; whether it was sent. */
    async send(key: string, files: F[], deliver: (text: string, files: F[]) => Promise<boolean>): Promise<boolean> {
      const { text, sending } = of(key);
      if (sending || (!text.trim() && files.length === 0)) return false;
      // Empty at once: what is typed from here is the next message.
      patch(key, () => ({ text: "", files: [], sending: true, error: null }));
      let error: string | null = null;
      const sent = await deliver(text, files).catch((e) => {
        error = said(e);
        return false;
      });
      patch(key, (now) => (sent ? { sending: false } : { text: putBack(text, now.text), files: [...files, ...now.files], sending: false, error }));
      return sent;
    },
    /** Whether quitting now would lose a message. */
    unsent: () => Object.values(use.getState()).some((b) => b.text !== "" || b.files.length > 0 || b.sending),
  };
}
