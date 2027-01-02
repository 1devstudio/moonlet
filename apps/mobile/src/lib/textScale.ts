// The text scale from iOS Dynamic Type (1DE-69). WebKit gives
// `-apple-system-body` the size the Text Size setting chose, 17px by default,
// so a hidden element in that font tells the app the setting. It becomes
// `--ui-scale` (content) and `--ui-scale-chrome` (bars, badges, eyebrows).
// Above the default size the root also has `data-text-scaled`, where boxes may
// grow, above xxxLarge `data-text-large`, where layouts change, and past the
// chrome cap `data-text-bars`, where the tab bar keeps only its icons.

import { useCallback, useSyncExternalStore } from "react";

/** As iOS does for its own bars, chrome stops growing here. */
export const CHROME_CAP = 1.65;

/** Above this scale (xxxLarge), rows wrap and stack instead of truncating. */
const LARGE_TEXT = 1.35;

/** The scale for an iOS body size of `bodyPx`: xSmall (14px) to AX5 (53px). */
export function phoneScale(bodyPx: number): number {
  if (!Number.isFinite(bodyPx) || bodyPx <= 0) return 1;
  return Math.min(3.12, Math.max(0.82, Math.round((bodyPx / 17) * 100) / 100));
}

const IOS_PROBE = "data-text-probe";

/** The platform Tauri built for: an iPad's web view may call itself a Mac. */
const onIos = () => import.meta.env.TAURI_ENV_PLATFORM === "ios";

/** The hidden element in the system's body font, made once and kept: it has
 *  text, so a new Text Size changes its box. */
function probeOf(doc: Document): HTMLElement {
  const old = doc.querySelector<HTMLElement>(`[${IOS_PROBE}]`);
  if (old) return old;
  const probe = doc.createElement("span");
  probe.setAttribute(IOS_PROBE, "");
  probe.setAttribute("aria-hidden", "true");
  // Through CSSOM: the app's CSP drops `style` attributes.
  Object.assign(probe.style, { font: "-apple-system-body", position: "absolute", top: "0", left: "0", visibility: "hidden", pointerEvents: "none" });
  probe.textContent = "M";
  doc.body.append(probe);
  return probe;
}

const bodySize = (doc: Document) => parseFloat(doc.defaultView!.getComputedStyle(probeOf(doc)).fontSize);

/** Sets both scales and the large-text mark on the root; 1 anywhere but iOS. */
export function applyTextScale(doc: Document = document): void {
  const scale = onIos() ? phoneScale(bodySize(doc)) : 1;
  doc.documentElement.style.setProperty("--ui-scale", String(scale));
  doc.documentElement.style.setProperty("--ui-scale-chrome", String(Math.min(scale, CHROME_CAP)));
  doc.documentElement.toggleAttribute("data-text-scaled", scale > 1);
  doc.documentElement.toggleAttribute("data-text-large", scale > LARGE_TEXT);
  doc.documentElement.toggleAttribute("data-text-bars", scale > CHROME_CAP);
}

/** Applies the scale now, and again when it may have changed: the probe is laid
 *  out in a new size (Control Center, the app staying on screen), the app comes
 *  back from Settings, or the window resizes. Returns a stop. */
export function watchTextScale(): () => void {
  const apply = () => applyTextScale();
  const onVisible = () => document.visibilityState === "visible" && apply();
  apply();
  const probe = onIos() && typeof ResizeObserver !== "undefined" ? new ResizeObserver(apply) : null;
  probe?.observe(probeOf(document));
  document.addEventListener("visibilitychange", onVisible);
  window.addEventListener("resize", apply);
  return () => {
    probe?.disconnect();
    document.removeEventListener("visibilitychange", onVisible);
    window.removeEventListener("resize", apply);
  };
}

/** Whether the root has a mark, for what CSS can't change alone (the
 *  `large-text:` and `scaled-text:` variants, in index.css, are for the rest). */
function useMark(mark: string) {
  const watch = useCallback(
    (changed: () => void) => {
      const marks = new MutationObserver(changed);
      marks.observe(document.documentElement, { attributeFilter: [mark] });
      return () => marks.disconnect();
    },
    [mark],
  );
  return useSyncExternalStore(watch, () => document.documentElement.hasAttribute(mark));
}

export const useLargeText = () => useMark("data-text-large");
/** Past the chrome cap: the tab bar's labels are gone. */
export const useIconBars = () => useMark("data-text-bars");
