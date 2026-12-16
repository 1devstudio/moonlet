import { beforeEach, describe, expect, it, vi } from "vitest";
import { answerConfirm } from "./confirm";
import { goSettings, saveEnded, setLeaveGuard, type LeaveGuard } from "./settingsNavigation";
import { openProjectSettings, runAction } from "./actions";
import { useStore } from "./store";

vi.mock("./daemon", () => ({ rpc: vi.fn(), sendInput: vi.fn() }));
vi.mock("@tauri-apps/api/window", () => ({ getCurrentWindow: () => ({ setBadgeCount: () => Promise.resolve() }) }));

const tick = () => new Promise((r) => setTimeout(r));

/** A page with a save running; the test sets what the save leaves behind. */
function savingPage() {
  const page: ReturnType<LeaveGuard> = { state: "wait", message: "Discard unsaved changes to Acme?" };
  setLeaveGuard(() => page);
  return page;
}

describe("moving around the settings page (X43)", () => {
  beforeEach(() => {
    setLeaveGuard(null);
    useStore.setState({ confirm: null, dialog: null, settingsPage: { page: "workspace", host: "local", id: "acme" } });
  });

  it("goes to another page at once when nothing is unsaved", async () => {
    await goSettings({ page: "general" });
    expect(useStore.getState().settingsPage).toEqual({ page: "general" });
  });

  it("asks before leaving unsaved changes, and stays on Keep editing", async () => {
    setLeaveGuard(() => ({ state: "ask", message: "Discard unsaved changes to Acme?" }));
    const going = goSettings(null);
    await tick();
    expect(useStore.getState().confirm?.options).toMatchObject({ title: "Discard changes", message: "Discard unsaved changes to Acme?", action: "Discard", cancel: "Keep editing" });
    answerConfirm(false, false);
    await going;
    expect(useStore.getState().settingsPage).toEqual({ page: "workspace", host: "local", id: "acme" });
  });

  it("leaves once the changes are discarded", async () => {
    setLeaveGuard(() => ({ state: "ask", message: "Discard unsaved changes to Acme?" }));
    const going = goSettings({ page: "hosts" });
    await tick();
    answerConfirm(true, false);
    await going;
    expect(useStore.getState().settingsPage).toEqual({ page: "hosts" });
  });

  it("asks before Settings… from the palette leaves unsaved changes", async () => {
    setLeaveGuard(() => ({ state: "ask", message: "Discard unsaved changes to Acme?" }));
    runAction("settings");
    await tick();
    expect(useStore.getState().confirm?.options.title).toBe("Discard changes");
    answerConfirm(false, false);
    await tick();
    expect(useStore.getState().settingsPage).toEqual({ page: "workspace", host: "local", id: "acme" });
  });

  it("doesn't ask when the page asked for is the one already open", async () => {
    setLeaveGuard(() => ({ state: "ask", message: "Discard unsaved changes to Acme?" }));
    await goSettings({ page: "workspace", host: "local", id: "acme" });
    expect(useStore.getState().confirm).toBeNull();
    expect(useStore.getState().settingsPage).toEqual({ page: "workspace", host: "local", id: "acme" });
  });

  it("waits while a save is running, and goes there once it ended", async () => {
    const page = savingPage();
    await goSettings({ page: "hosts" });
    expect(useStore.getState().confirm).toBeNull();
    expect(useStore.getState().settingsPage).toEqual({ page: "workspace", host: "local", id: "acme" });
    page.state = "close";
    await saveEnded();
    expect(useStore.getState().confirm).toBeNull();
    expect(useStore.getState().settingsPage).toEqual({ page: "hosts" });
  });

  it("closes the page once the save ended, when Close or Esc came while it ran", async () => {
    const page = savingPage();
    await goSettings(null);
    page.state = "close";
    await saveEnded();
    expect(useStore.getState().settingsPage).toBeNull();
  });

  it("asks once the save ended with edits left, and stays on Keep editing", async () => {
    const page = savingPage();
    await goSettings({ page: "hosts" });
    page.state = "ask";
    const going = saveEnded();
    await tick();
    expect(useStore.getState().confirm?.options).toMatchObject({ title: "Discard changes", message: "Discard unsaved changes to Acme?" });
    answerConfirm(false, false);
    await going;
    expect(useStore.getState().settingsPage).toEqual({ page: "workspace", host: "local", id: "acme" });
    // Answered: the next save doesn't bring the click back.
    page.state = "close";
    await saveEnded();
    expect(useStore.getState().settingsPage).toEqual({ page: "workspace", host: "local", id: "acme" });
  });

  it("goes where the last click during a save said", async () => {
    const page = savingPage();
    await goSettings(null);
    await goSettings({ page: "general" });
    await goSettings({ page: "hosts" });
    page.state = "close";
    await saveEnded();
    expect(useStore.getState().settingsPage).toEqual({ page: "hosts" });
  });

  it("stays when the last click during a save was on the open page", async () => {
    const page = savingPage();
    await goSettings({ page: "hosts" });
    await goSettings({ page: "workspace", host: "local", id: "acme" });
    page.state = "close";
    await saveEnded();
    expect(useStore.getState().settingsPage).toEqual({ page: "workspace", host: "local", id: "acme" });
  });

  it("forgets a click made during a save once its page is gone", async () => {
    savingPage();
    await goSettings({ page: "hosts" });
    setLeaveGuard(null);
    await saveEnded();
    expect(useStore.getState().settingsPage).toEqual({ page: "workspace", host: "local", id: "acme" });
  });
});

describe("Project settings (X8, X43)", () => {
  beforeEach(() => {
    setLeaveGuard(null);
    useStore.setState({ confirm: null, dialog: null, settingsPage: null });
  });

  it("opens as a settings page at the project, focusing Run when asked", async () => {
    openProjectSettings({ host: "local", project: "storefront" }, "run");
    await tick();
    expect(useStore.getState().settingsPage).toEqual({ page: "project", host: "local", id: "storefront", focus: "run" });
    expect(useStore.getState().dialog).toBeNull();
  });
});
