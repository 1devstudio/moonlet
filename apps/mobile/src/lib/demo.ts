// Entering and leaving demo mode (X123). The phone's own settings are put
// aside while the demo runs and come back exactly as they were, so nothing
// the demo saves mixes with a real Mac's. Both reload the app, which then
// starts with or without the demo Mac (main.tsx).

const ON = "moonlet.demo.on";
const SAVED = "moonlet.demo.saved";
const DEMO_SETTINGS = { workspace: null, notifyOff: ["checks"], faceId: false };

export const inDemo = () => localStorage.getItem(ON) === "1";

/** The app's own values: `moonlet.*` but not the demo's. */
const ownKeys = () => Object.keys(localStorage).filter((k) => k.startsWith("moonlet.") && !k.startsWith("moonlet.demo."));

export function enterDemo(reload: () => void = () => location.reload()) {
  if (!inDemo()) {
    const saved = Object.fromEntries(ownKeys().map((k) => [k, localStorage.getItem(k)]));
    localStorage.setItem(SAVED, JSON.stringify(saved));
    for (const k of ownKeys()) localStorage.removeItem(k);
    // No Face ID before Allow: a reviewer's device may have none set up.
    localStorage.setItem("moonlet.mobile.settings", JSON.stringify(DEMO_SETTINGS));
    localStorage.setItem(ON, "1");
  }
  reload();
}

export function leaveDemo(reload: () => void = () => location.reload()) {
  for (const k of ownKeys()) localStorage.removeItem(k);
  let saved: Record<string, string> = {};
  try {
    saved = JSON.parse(localStorage.getItem(SAVED) ?? "{}");
  } catch {
    /* nothing to put back */
  }
  for (const [k, v] of Object.entries(saved)) localStorage.setItem(k, v);
  localStorage.removeItem(SAVED);
  localStorage.removeItem(ON);
  reload();
}
