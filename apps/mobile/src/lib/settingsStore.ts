// Where the phone keeps its settings (X40), and what they are before the
// user changes any. Its own module so demo mode (X123) can set them before
// the app's store loads them.

/** The storage name of the phone's settings (`readStored`/`writeStored`). */
export const SETTINGS = "mobile.settings";

/** The settings a new phone starts with. */
export const DEFAULT_SETTINGS = { workspace: null, notifyOff: ["checks" as const], faceId: true };
