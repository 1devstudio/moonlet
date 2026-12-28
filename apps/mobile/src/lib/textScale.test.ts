import { afterEach, describe, expect, it, vi } from "vitest";
import { applyTextScale, CHROME_CAP, phoneScale, watchTextScale } from "./textScale";
import source from "./textScale.ts?raw";

/** WebKit's computed size for `-apple-system-body`, which jsdom doesn't know.
 *  As in the app, whose CSP drops `style` attributes, only a font set through
 *  CSSOM counts. jsdom throws the keyword away, so its setter is watched. */
let body = "17px";
const realStyle = window.getComputedStyle.bind(window);
function onIos(size: string) {
  body = size;
  vi.stubEnv("TAURI_ENV_PLATFORM", "ios");

  const setAttribute = Element.prototype.setAttribute;
  vi.spyOn(Element.prototype, "setAttribute").mockImplementation(function (this: Element, name: string, value: string) {
    if (name !== "style") setAttribute.call(this, name, value);
  });

  let proto = Object.getPrototypeOf(document.createElement("span").style);
  while (!Object.getOwnPropertyDescriptor(proto, "font")) proto = Object.getPrototypeOf(proto);
  const inBodyFont = new WeakSet<object>();
  vi.spyOn(proto as CSSStyleDeclaration, "font", "set").mockImplementation(function (this: CSSStyleDeclaration, value: string) {
    if (value === "-apple-system-body") inBodyFont.add(this);
  });

  vi.spyOn(window, "getComputedStyle").mockImplementation((el, pseudo) =>
    inBodyFont.has((el as HTMLElement).style) ? ({ fontSize: body } as CSSStyleDeclaration) : realStyle(el, pseudo),
  );
}

const scales = () => ["--ui-scale", "--ui-scale-chrome"].map((v) => document.documentElement.style.getPropertyValue(v));

afterEach(() => {
  vi.restoreAllMocks();
  vi.unstubAllEnvs();
  vi.unstubAllGlobals();
  document.body.innerHTML = "";
  document.documentElement.removeAttribute("style");
  document.documentElement.removeAttribute("data-text-large");
  document.documentElement.removeAttribute("data-text-scaled");
  document.documentElement.removeAttribute("data-text-bars");
});

describe("phoneScale", () => {
  it.each([
    ["xS", 14, 0.82],
    ["S", 15, 0.88],
    ["M", 16, 0.94],
    ["L", 17, 1],
    ["xL", 19, 1.12],
    ["xxL", 21, 1.24],
    ["xxxL", 23, 1.35],
    ["AX1", 28, 1.65],
    ["AX2", 33, 1.94],
    ["AX3", 40, 2.35],
    ["AX4", 47, 2.76],
    ["AX5", 53, 3.12],
  ])("%s, body %i px, is %f", (_, px, scale) => {
    expect(phoneScale(px)).toBe(scale);
  });

  it("stays within the iOS range", () => {
    expect(phoneScale(9)).toBe(0.82);
    expect(phoneScale(90)).toBe(3.12);
  });

  it("is 1 where there is no size to read", () => {
    expect([NaN, Infinity, 0, -17].map(phoneScale)).toEqual([1, 1, 1, 1]);
  });
});

describe("applyTextScale", () => {
  it("follows the Text Size setting on iOS, with one hidden probe however often it reads", () => {
    onIos("23px");
    applyTextScale();
    applyTextScale();
    expect(scales()).toEqual(["1.35", "1.35"]);
    expect(document.body.children).toHaveLength(1);
    expect(document.body.children[0].getAttribute("aria-hidden")).toBe("true");
  });

  // A guard beside the behaviour above: the app's CSP drops `style` attributes,
  // which neither jsdom nor the dev server does, so one would pass unnoticed.
  it("never styles the probe with a style attribute", () => {
    expect(source).not.toMatch(/setAttribute\(\s*["'`]style/);
  });

  it("caps bars and other chrome", () => {
    onIos("53px");
    applyTextScale();
    expect(CHROME_CAP).toBe(1.65);
    expect(scales()).toEqual(["3.12", "1.65"]);
  });

  it("marks large text above xxxLarge only, and unmarks it again", () => {
    const large = () => document.documentElement.hasAttribute("data-text-large");
    onIos("23px");
    applyTextScale();
    expect(large()).toBe(false);
    body = "28px";
    applyTextScale();
    expect(large()).toBe(true);
    body = "17px";
    applyTextScale();
    expect(large()).toBe(false);
  });

  it("marks text above the default size, so boxes may grow only then", () => {
    const scaled = () => document.documentElement.hasAttribute("data-text-scaled");
    onIos("17px");
    applyTextScale();
    expect(scaled()).toBe(false);
    body = "19px";
    applyTextScale();
    expect(scaled()).toBe(true);
    body = "14px";
    applyTextScale();
    expect(scaled()).toBe(false);
  });

  it("marks text past the chrome cap, where the tab bar drops its labels", () => {
    const past = () => document.documentElement.hasAttribute("data-text-bars");
    onIos("28px"); // AX1, 1.65: at the cap, not past it
    applyTextScale();
    expect(past()).toBe(false);
    body = "33px";
    applyTextScale();
    expect(past()).toBe(true);
    body = "17px";
    applyTextScale();
    expect(past()).toBe(false);
  });

  it("is 1 off iOS, whatever the probe reads", () => {
    onIos("53px");
    vi.stubEnv("TAURI_ENV_PLATFORM", "darwin");
    applyTextScale();
    expect(scales()).toEqual(["1", "1"]);
    expect(document.body.children).toHaveLength(0);
  });
});

describe("watchTextScale", () => {
  it("reads the setting again when the app comes back or the window resizes, until stopped", () => {
    onIos("17px");
    const stop = watchTextScale();
    expect(scales()[0]).toBe("1");
    body = "23px";
    document.dispatchEvent(new Event("visibilitychange"));
    expect(scales()[0]).toBe("1.35");
    body = "28px";
    window.dispatchEvent(new Event("resize"));
    expect(scales()[0]).toBe("1.65");
    stop();
    body = "14px";
    window.dispatchEvent(new Event("resize"));
    document.dispatchEvent(new Event("visibilitychange"));
    expect(scales()[0]).toBe("1.65");
  });
});

describe("watchTextScale, the setting changed with the app on screen", () => {
  // WebKit lays the probe out again in the new size; jsdom has no ResizeObserver.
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
    return () => watched.forEach((changed) => changed());
  }

  it("follows it when the probe's size changes, until stopped", () => {
    const relayout = layout();
    onIos("17px");
    const stop = watchTextScale();
    body = "28px";
    relayout();
    expect(scales()[0]).toBe("1.65");
    stop();
    body = "14px";
    relayout();
    expect(scales()[0]).toBe("1.65");
  });
});
