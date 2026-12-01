// Entering and leaving demo mode (X123). The phone's own settings are put
// aside while the demo runs and come back exactly as they were, so nothing
// the demo saves mixes with a real Mac's. Both only mark the way and
// reload: the swap happens as the app starts again (`settleDemo`, run when
// this module loads, before the app's store reads anything), so nothing the
// demo writes in its last moments lands after the phone's settings are back.

import { writeStored } from "@desktop/lib/storage";
import { DEFAULT_SETTINGS, SETTINGS } from "./settingsStore";

/** "1" in the demo; "entering" or "leaving" until the app starts again. */
const STATE = "moonlet.demo.on";
const SAVED = "moonlet.demo.saved";

export const inDemo = () => localStorage.getItem(STATE) === "1";

/** The app's own values: `moonlet.*`, and `jaunt.*`, which `readStored` falls back to. Not the demo's. */
const ownKeys = () => Object.keys(localStorage).filter((k) => (k.startsWith("moonlet.") || k.startsWith("jaunt.")) && !k.startsWith("moonlet.demo."));

export function enterDemo(reload: () => void = () => location.reload()) {
  if (!localStorage.getItem(STATE)) localStorage.setItem(STATE, "entering");
  reload();
}

export function leaveDemo(reload: () => void = () => location.reload()) {
  if (localStorage.getItem(STATE)) localStorage.setItem(STATE, "leaving");
  reload();
}

/** Finishes an enter or a leave; call as the app starts. */
export function settleDemo() {
  const state = localStorage.getItem(STATE);
  if (state === "entering") {
    const saved = Object.fromEntries(ownKeys().map((k) => [k, localStorage.getItem(k)]));
    localStorage.setItem(SAVED, JSON.stringify(saved));
    for (const k of ownKeys()) localStorage.removeItem(k);
    // No Face ID before Allow: a reviewer's device may have none set up.
    writeStored(SETTINGS, JSON.stringify({ ...DEFAULT_SETTINGS, faceId: false }));
    localStorage.setItem(STATE, "1");
  } else if (state === "leaving") {
    let saved: Record<string, string> = {};
    try {
      saved = JSON.parse(localStorage.getItem(SAVED) ?? "{}");
    } catch {
      /* nothing to put back */
    }
    for (const k of ownKeys()) localStorage.removeItem(k);
    for (const [k, v] of Object.entries(saved)) localStorage.setItem(k, v);
    localStorage.removeItem(SAVED);
    localStorage.removeItem(STATE);
  }
}

settleDemo();
