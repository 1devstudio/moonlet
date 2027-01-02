import { afterEach, describe, expect, it, vi } from "vitest";
import { keepTabShown, showTab } from "./tabRow";

/** A tab row 340px wide from x=16, scrolling, and a tab laid out in it; jsdom lays out nothing. */
function row(tabLeft: number, tabWidth: number, scrolls = true) {
  const nav = document.createElement("nav");
  const tab = document.createElement("button");
  nav.append(tab);
  const rect = (left: number, width: number) => () => ({ left, right: left + width, width }) as DOMRect;
  nav.getBoundingClientRect = rect(16, 340);
  tab.getBoundingClientRect = rect(tabLeft, tabWidth);
  Object.defineProperties(nav, { clientWidth: { value: 338 }, scrollWidth: { value: scrolls ? 600 : 338 } });
  nav.scrollBy = vi.fn();
  return { nav, tab, scrolled: () => vi.mocked(nav.scrollBy).mock.calls };
}

function reducedMotion(on: boolean) {
  vi.stubGlobal("matchMedia", (query: string) => ({ matches: on && query === "(prefers-reduced-motion: reduce)" }));
}

afterEach(() => vi.unstubAllGlobals());

describe("showTab", () => {
  it("scrolls a tab past the right edge into view", () => {
    reducedMotion(false);
    const r = row(400, 80);
    showTab(r.nav, r.tab);
    expect(r.scrolled()).toEqual([[{ left: 128, behavior: "smooth" }]]);
  });

  it("scrolls back to a tab past the left edge", () => {
    reducedMotion(false);
    const r = row(-60, 80);
    showTab(r.nav, r.tab);
    expect(r.scrolled()).toEqual([[{ left: -80, behavior: "smooth" }]]);
  });

  it("shows the start of a tab wider than the row", () => {
    reducedMotion(false);
    const r = row(120, 400);
    showTab(r.nav, r.tab);
    expect(r.scrolled()).toEqual([[{ left: 100, behavior: "smooth" }]]);
  });

  it("jumps there when motion is reduced", () => {
    reducedMotion(true);
    const r = row(400, 80);
    showTab(r.nav, r.tab);
    expect(r.scrolled()).toEqual([[{ left: 128, behavior: "auto" }]]);
  });

  it("leaves a tab in view, and a row that doesn't scroll, alone", () => {
    reducedMotion(false);
    const seen = row(100, 80);
    showTab(seen.nav, seen.tab);
    const fits = row(400, 80, false);
    showTab(fits.nav, fits.tab);
    expect([...seen.scrolled(), ...fits.scrolled()]).toEqual([]);
  });
});

describe("keepTabShown", () => {
  /** Stands in for layout: calls each observer whose element changed size. */
  function layout() {
    const watched = new Map<Element, () => void>();
    vi.stubGlobal(
      "ResizeObserver",
      class {
        constructor(private changed: () => void) {}
        observe(el: Element) {
          watched.set(el, this.changed);
        }
        disconnect() {
          watched.clear();
        }
      },
    );
    return (el: Element) => watched.get(el)?.();
  }

  /** A row with its selected tab in view, which `grow` then pushes past the right edge. */
  function selected() {
    reducedMotion(false);
    const r = row(100, 80);
    r.tab.setAttribute("aria-current", "page");
    const grow = () => (r.tab.getBoundingClientRect = () => ({ left: 400, right: 480, width: 80 }) as DOMRect);
    return { ...r, grow };
  }

  // A small Text Size step widens the tabs and leaves the row's own box alone.
  it.each(["row", "tab"] as const)("shows the selected tab again when the %s changes size, until stopped", (what) => {
    const resize = layout();
    const r = selected();
    const stop = keepTabShown(r.nav);
    expect(r.scrolled()).toEqual([]);
    r.grow();
    resize(what === "row" ? r.nav : r.tab);
    expect(r.scrolled()).toEqual([[{ left: 128, behavior: "smooth" }]]);
    stop();
    resize(what === "row" ? r.nav : r.tab);
    expect(r.scrolled()).toHaveLength(1);
  });
});
