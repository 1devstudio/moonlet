import { act, createElement } from "react";
import { createRoot } from "react-dom/client";
import { afterEach, expect, it, vi } from "vitest";
import { chatKey, loadChat, useChat } from "@desktop/lib/chat";
import type { ChatState } from "@desktop/lib/protocol";
import { useOpenChat } from "./openChat";

/** What the daemon's `chat.state` answers. */
const { daemon } = vi.hoisted(() => ({ daemon: { answer: (): Promise<unknown> => Promise.reject(new Error("not set")) } }));
vi.mock("@desktop/lib/daemon", () => ({ rpc: () => daemon.answer() }));

(globalThis as { IS_REACT_ACT_ENVIRONMENT?: boolean }).IS_REACT_ACT_ENVIRONMENT = true;

let close = () => {};
afterEach(() => act(() => close()));

/** A screen that shows what the hook says of chat `id`; reads as its text. */
async function open(id: number) {
  const el = document.createElement("div");
  const root = createRoot(el);
  close = () => root.unmount();
  const Screen = (p: { id: number }) => {
    const { st, error } = useOpenChat("mac", p.id);
    return st ? `${st.items.length} items` : (error ?? "loading");
  };
  const show = (n: number) => act(async () => root.render(createElement(Screen, { id: n })));
  await show(id);
  return { text: () => el.textContent, show };
}

it("says why a conversation could not be loaded, until a later load works (X81)", async () => {
  daemon.answer = () => Promise.reject({ code: "too_large", message: "frame of 18000000 bytes exceeds the maximum" });
  const screen = await open(1);
  expect(screen.text()).toBe("frame of 18000000 bytes exceeds the maximum");

  daemon.answer = () => Promise.resolve({ items: [{ id: "a", kind: "assistant", text: "Hi", ts: 0 }], pending: [], status: "idle" });
  await act(() => loadChat("mac", 1));
  expect(screen.text()).toBe("1 items");

  // Its items gone, it loads again: the old failure is not shown for it.
  daemon.answer = () => new Promise(() => {});
  await act(async () => useChat.setState((s) => ({ chats: Object.fromEntries(Object.entries(s.chats).filter(([k]) => k !== chatKey("mac", 1))) })));
  expect(screen.text()).toBe("loading");
});

it("does not say one conversation's failure of another (X81)", async () => {
  daemon.answer = () => Promise.reject(new Error("mac is not connected"));
  const screen = await open(2);
  expect(screen.text()).toBe("mac is not connected");
  daemon.answer = () => new Promise(() => {});
  await screen.show(3);
  expect(screen.text()).toBe("loading");
});

it("does not show a failure that came once the conversation was loaded, or of an earlier try (X81)", async () => {
  let fail = (_: Error) => {};
  daemon.answer = () => new Promise((_, reject) => (fail = reject));
  const screen = await open(4);
  const key = chatKey("mac", 4);
  const whole = { items: [], pending: [], status: "idle", cost_usd: 0, input_tokens: 0, output_tokens: 0, slash_commands: [], queued: [] } as ChatState;
  await act(async () => useChat.setState((s) => ({ chats: { ...s.chats, [key]: whole } })));
  await act(async () => fail(new Error("timed out")));
  expect(screen.text()).toBe("0 items");
  // Its items go from memory: it loads again, and has not failed yet.
  await act(async () => useChat.setState({ chats: {} }));
  expect(screen.text()).toBe("loading");

  // This try fails; another conversation is opened, then this one again.
  await act(async () => fail(new Error("mac is not connected")));
  expect(screen.text()).toBe("mac is not connected");
  await screen.show(5);
  await screen.show(4);
  expect(screen.text()).toBe("loading");
});
