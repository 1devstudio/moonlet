// The text scale from iOS Dynamic Type (1DE-69). WebKit gives
// `-apple-system-body` the size the Text Size setting chose, 17px by default,
// so a hidden element in that font tells the app the setting. It becomes
// `--ui-scale` (content) and `--ui-scale-chrome` (bars, badges, eyebrows).
// Above the default size the root also has `data-text-scaled`, where boxes may
// grow, and above xxxLarge `data-text-large`, where layouts change.

import { useSyncExternalStore } from "react";

/** As iOS does for its own bars, chrome stops growing here. */
export const CHROME_CAP = 1.65;

/** Above this scale (xxxLarge), rows wrap and stack instead of truncating. */
const LARGE_TEXT = 1.35;

/** The scale for an iOS body size of `bodyPx`: xSmall (14px) to AX5 (53px). */
export function phoneScale(bodyPx: number): number {
  if (!Number.isFinite(bodyPx) || bodyPx <= 0) return 1;
  return Math.min(3.12, Math.max(0.82, Math.round((bodyPx / 17) * 100) / 100));
}

function bodySize(doc: Document): number {
  const probe = doc.createElement("span");
  // Through CSSOM: the app's CSP drops `style` attributes.
  Object.assign(probe.style, { font: "-apple-system-body", position: "absolute", top: "0", left: "0", visibility: "hidden", pointerEvents: "none" });
  doc.body.append(probe);
  const px = parseFloat(doc.defaultView!.getComputedStyle(probe).fontSize);
  probe.remove();
  return px;
}

/** Sets both scales and the large-text mark on the root; 1 anywhere but iOS. */
export function applyTextScale(doc: Document = document): void {
  // The platform Tauri built for: an iPad's web view may call itself a Mac.
  const scale = import.meta.env.TAURI_ENV_PLATFORM === "ios" ? phoneScale(bodySize(doc)) : 1;
  doc.documentElement.style.setProperty("--ui-scale", String(scale));
  doc.documentElement.style.setProperty("--ui-scale-chrome", String(Math.min(scale, CHROME_CAP)));
  doc.documentElement.toggleAttribute("data-text-scaled", scale > 1);
  doc.documentElement.toggleAttribute("data-text-large", scale > LARGE_TEXT);
}

/** Applies the scale now, and again when it may have changed: the app comes
 *  back from Settings, or the window resizes. Returns a stop. */
export function watchTextScale(): () => void {
  const apply = () => applyTextScale();
  const onVisible = () => document.visibilityState === "visible" && apply();
  apply();
  document.addEventListener("visibilitychange", onVisible);
  window.addEventListener("resize", apply);
  return () => {
    document.removeEventListener("visibilitychange", onVisible);
    window.removeEventListener("resize", apply);
  };
}

function onLargeText(changed: () => void) {
  const marks = new MutationObserver(changed);
  marks.observe(document.documentElement, { attributeFilter: ["data-text-large"] });
  return () => marks.disconnect();
}

/** Whether the text is large, for a layout CSS can't change alone (the
 *  `large-text:` variant, in index.css, is for the rest). */
export const useLargeText = () => useSyncExternalStore(onLargeText, () => document.documentElement.hasAttribute("data-text-large"));
