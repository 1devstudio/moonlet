import { act, createElement } from "react";
import { createRoot } from "react-dom/client";
import { afterEach, describe, expect, it, vi } from "vitest";
import type { WikiList } from "./protocol";
import { useSyncLine } from "./useSyncLine";

(globalThis as { IS_REACT_ACT_ENVIRONMENT?: boolean }).IS_REACT_ACT_ENVIRONMENT = true;

afterEach(() => {
  vi.useRealTimers();
});

describe("useSyncLine (X142 10)", () => {
  const list = (sync?: WikiList["sync"]): WikiList => ({ available: true, pages: [], more: false, sync });
  const catching = list({ state: "catching_up", host: "studio-mini" });

  it("says it catches up only once that has taken a second, each time anew, and a host offline at once", () => {
    vi.useFakeTimers();
    let text: string | null = null;
    const Probe = ({ l }: { l: WikiList }) => {
      text = useSyncLine(l, 0).text;
      return null;
    };
    const root = createRoot(document.createElement("div"));
    const render = (l: WikiList) => act(() => root.render(createElement(Probe, { l })));
    render(catching);
    act(() => vi.advanceTimersByTime(999));
    expect(text).toBeNull();
    act(() => vi.advanceTimersByTime(1));
    expect(text).toBe("Catching up with studio-mini…");
    render(list({ state: "offline", host: "studio-mini" }));
    expect(text).toBe("studio-mini is offline");
    render(catching);
    expect(text).toBeNull();
  });
});
