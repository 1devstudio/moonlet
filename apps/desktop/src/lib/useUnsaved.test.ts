import { act, createElement } from "react";
import { createRoot } from "react-dom/client";
import { beforeEach, describe, expect, it, vi } from "vitest";
import { useUnsaved } from "../components/settings/useUnsaved";
import { goSettings } from "./settingsNavigation";
import { useStore } from "./store";

vi.mock("./daemon", () => ({ rpc: vi.fn(), sendInput: vi.fn() }));
vi.mock("@tauri-apps/api/window", () => ({ getCurrentWindow: () => ({ setBadgeCount: () => Promise.resolve() }) }));

(globalThis as { IS_REACT_ACT_ENVIRONMENT?: boolean }).IS_REACT_ACT_ENVIRONMENT = true;

/** A settings page using `useUnsaved`, rendered again with each `render`. */
function page() {
  const Page = (s: { dirty: boolean; saving: boolean }) => {
    useUnsaved({ ...s, message: "Discard unsaved changes to Acme?" }, () => {});
    return null;
  };
  const root = createRoot(document.createElement("div"));
  return {
    render: (s: { dirty: boolean; saving: boolean }) => act(async () => root.render(createElement(Page, s))),
    unmount: () => act(async () => root.unmount()),
  };
}

const open = () => useStore.getState().settingsPage;

describe("leaving a settings page while it saves (X43)", () => {
  beforeEach(() => {
    useStore.setState({ confirm: null, settingsPage: { page: "workspace", host: "local", id: "acme" } });
  });

  it("goes without asking once the save left nothing to save", async () => {
    const p = page();
    await p.render({ dirty: true, saving: true });
    await goSettings({ page: "hosts" });
    expect(open()).toEqual({ page: "workspace", host: "local", id: "acme" });
    await p.render({ dirty: false, saving: false });
    expect(useStore.getState().confirm).toBeNull();
    expect(open()).toEqual({ page: "hosts" });
    await p.unmount();
  });

  it("asks once the save ended with edits still there", async () => {
    const p = page();
    await p.render({ dirty: true, saving: true });
    await goSettings(null);
    await p.render({ dirty: true, saving: false });
    expect(useStore.getState().confirm?.options.message).toBe("Discard unsaved changes to Acme?");
    expect(open()).toEqual({ page: "workspace", host: "local", id: "acme" });
    await p.unmount();
  });

  it("forgets the click when the page is gone before its save ends", async () => {
    const p = page();
    await p.render({ dirty: true, saving: true });
    await goSettings({ page: "hosts" });
    await p.unmount();
    useStore.setState({ settingsPage: { page: "workspace", host: "local", id: "beta" } });
    const next = page();
    await next.render({ dirty: true, saving: true });
    await next.render({ dirty: false, saving: false });
    expect(open()).toEqual({ page: "workspace", host: "local", id: "beta" });
    await next.unmount();
  });
});
