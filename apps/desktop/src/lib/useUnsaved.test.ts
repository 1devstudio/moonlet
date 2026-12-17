import { act, createElement } from "react";
import { createRoot } from "react-dom/client";
import { beforeEach, describe, expect, it, vi } from "vitest";
import { useUnsaved } from "../components/settings/useUnsaved";
import { goSettings } from "./settingsNavigation";
import { useStore } from "./store";

vi.mock("./daemon", () => ({ rpc: vi.fn(), sendInput: vi.fn() }));
vi.mock("@tauri-apps/api/window", () => ({ getCurrentWindow: () => ({ setBadgeCount: () => Promise.resolve() }) }));

(globalThis as { IS_REACT_ACT_ENVIRONMENT?: boolean }).IS_REACT_ACT_ENVIRONMENT = true;

/** A settings page using `useUnsaved`, its field locked while it saves,
 * rendered again with each `render`. */
function page() {
  const Page = (s: { dirty: boolean; saving: boolean }) => {
    useUnsaved({ ...s, message: "Discard unsaved changes to Acme?" }, () => {});
    return createElement("fieldset", { disabled: s.saving }, createElement("input"));
  };
  const el = document.body.appendChild(document.createElement("div"));
  const root = createRoot(el);
  return {
    field: () => el.querySelector("input")!,
    render: (s: { dirty: boolean; saving: boolean }) => act(async () => root.render(createElement(Page, s))),
    unmount: async () => {
      await act(async () => root.unmount());
      el.remove();
    },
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

describe("the focus after a save on a settings page (X43)", () => {
  beforeEach(() => {
    useStore.setState({ confirm: null, settingsPage: { page: "workspace", host: "local", id: "acme" } });
  });

  /** A page whose save started from its focused field. */
  async function saving() {
    const p = page();
    await p.render({ dirty: true, saving: false });
    p.field().focus();
    await p.render({ dirty: true, saving: true });
    // WebKit moves the focus of a field that gets disabled to the body. jsdom
    // doesn't, and ignores its blur(): removing a focused element does it.
    const other = document.body.appendChild(document.createElement("input"));
    other.focus();
    other.remove();
    expect(document.activeElement).toBe(document.body);
    return p;
  }

  it.each([
    ["saved", false],
    ["failed", true],
  ])("goes back to the field once the save ended (%s)", async (_, dirty) => {
    const p = await saving();
    await p.render({ dirty, saving: false });
    expect(document.activeElement).toBe(p.field());
    await p.unmount();
  });

  it("stays where the user moved it during the save", async () => {
    const p = await saving();
    const search = document.body.appendChild(document.createElement("input"));
    search.focus();
    await p.render({ dirty: false, saving: false });
    expect(document.activeElement).toBe(search);
    search.remove();
    await p.unmount();
  });

  it("doesn't go back when a click made during the save leaves the page", async () => {
    const p = await saving();
    await goSettings({ page: "hosts" });
    await p.render({ dirty: false, saving: false });
    expect(open()).toEqual({ page: "hosts" });
    expect(document.activeElement).toBe(document.body);
    await p.unmount();
  });
});
