import { act, createElement } from "react";
import { createRoot } from "react-dom/client";
import { afterEach, describe, expect, it } from "vitest";
import { heldKey, useAnswering, useHeld } from "./held";

(globalThis as { IS_REACT_ACT_ENVIRONMENT?: boolean }).IS_REACT_ACT_ENVIRONMENT = true;

type Seen = ReturnType<typeof useAnswering>;

/** A component reading `useAnswering(host, terminal)`; `seen()` is what its
 * last render got. */
function probe(host: string, terminal: number) {
  let seen: Seen | undefined;
  const Probe = () => {
    seen = useAnswering(host, terminal);
    return null;
  };
  const root = createRoot(document.createElement("div"));
  act(() => root.render(createElement(Probe)));
  return { seen: () => seen!, unmount: () => act(() => root.unmount()) };
}

const hold = (host: string, terminal: number) =>
  useHeld.setState({
    held: { [heldKey(host, terminal, "answer")]: { host, method: "chat.permission", params: {}, sending: false } },
  });

afterEach(() => useHeld.setState({ held: {}, failed: {}, notes: {} }));

describe("useAnswering (X73)", () => {
  it("is busy while an action runs and not after, without a hook-count error", async () => {
    const p = probe("h1", 3);
    expect(p.seen().busy).toBe(false);
    let end!: () => void;
    let done!: Promise<boolean>;
    act(() => {
      done = p.seen().run(() => new Promise<void>((r) => (end = r)));
    });
    expect(p.seen().busy).toBe(true);
    await act(async () => {
      end();
      await done;
    });
    expect(p.seen().busy).toBe(false);
    p.unmount();
  });

  it("is busy while an answer is held for this chat, not for another chat", () => {
    hold("h1", 3);
    const here = probe("h1", 3);
    const otherChat = probe("h1", 4);
    const otherHost = probe("h2", 3);
    expect(here.seen().busy).toBe(true);
    expect(otherChat.seen().busy).toBe(false);
    expect(otherHost.seen().busy).toBe(false);
    [here, otherChat, otherHost].forEach((p) => p.unmount());
  });

  it("gives the error of an action that fails, and is no longer busy", async () => {
    const p = probe("h1", 3);
    let ok: boolean | undefined;
    await act(async () => {
      ok = await p.seen().run(() => Promise.reject(new Error("Not sent: boom")));
    });
    expect(ok).toBe(false);
    expect(p.seen().error).toBe("Not sent: boom");
    expect(p.seen().busy).toBe(false);
    p.unmount();
  });
});
