import { beforeEach, describe, expect, it, vi } from "vitest";
import type { Design, DesignComment, DesignSystem, TerminalInfo } from "./protocol";
import { modeOf, setMode } from "./mode";
import { agentOnScreen, goToAgent, useStore } from "./store";
import { designCanvasKey, pageKey, pageOfKey, commentsOf, historyOf, keepComment, loadComments, loadHistory, sendComments, sendingOf, resolveComment, sessionDesignsOf, shownSessionDesign, showSessionDesign, unseenOf, updateSystem, justOpened, tookOpened, pickDesignTab, kitRevOf, builtRevOf } from "./designStore";
import { cardUrl } from "./designView";
import { pageRevReader, startFromProjectDesign } from "./designStore";
import { adoptDesign, agentStarting, createDesign, newConversation, openDesignAgent, removeDesign, startDesignAgent, syncSystem } from "./designStore";
import { moveToWorkspace, openDesign, shareDesign, unshareDesign, shownDesignPlace } from "./designStore";
import { cardRevOf, cardsOf, checkDesign, createFromNewDesign, createSystem, designsOf, detectStack, latestOf, loadCards, loadDesigns, loadSystems, openCard, saveViewport, pageRevOf, problemsOf, shownCard, shownDesign, shownSystem, showDesign, showSystem, startDesign, systemNameOf, systemsOf, useDesign } from "./designStore";

const calls = vi.hoisted(() => [] as { host: string; method: string; params: unknown }[]);
/** What the daemon answers, by method. */
const answers = vi.hoisted(() => ({}) as Record<string, (params: unknown) => unknown>);
const events = vi.hoisted(() => ({ emit: (_e: { host: string; name: string; data: unknown }) => {} }));
const hostStatus = vi.hoisted(() => ({ emit: (_h: { id: string; status: string }) => {} }));
const shown = vi.hoisted(() => [] as { title: string; body: string }[]);
vi.mock("@tauri-apps/api/window", () => ({ getCurrentWindow: () => ({ setBadgeCount: () => Promise.resolve() }) }));
vi.mock("@tauri-apps/plugin-notification", () => ({
  isPermissionGranted: () => Promise.resolve(true),
  requestPermission: () => Promise.resolve("granted"),
  sendNotification: (n: { title: string; body: string }) => shown.push(n),
}));

vi.mock("./daemon", () => ({
  rpc: vi.fn((host: string, method: string, params: unknown) => {
    calls.push({ host, method, params });
    const answer = answers[method];
    return answer ? Promise.resolve().then(() => answer(params)) : Promise.reject(new Error(`no ${method}`));
  }),
  onDaemonEvent: (cb: (e: { host: string; name: string; data: unknown }) => void) => ((events.emit = cb), Promise.resolve(() => {})),
  onHostStatus: (cb: (h: { id: string; status: string }) => void) => ((hostStatus.emit = cb), Promise.resolve(() => {})),
}));

const system = (over: Partial<DesignSystem> = {}): DesignSystem => ({
  slug: "moonlet-desktop",
  name: "moonlet desktop",
  sources: ["/Users/alex/Workspace/moonlet"],
  synced_at: null,
  synced_commit: null,
  cards: 0,
  layouts: 0,
  changed_sources: [],
  check_problems: 0,
  to_settle: 0,
  step: null,
  step_summary: null,
  error: null,
  agent: 7,
  last_sync: [],
  needs_you: null,
  steps: [],
  sync_running: false,
  ...over,
});

const settle = () => new Promise((r) => setTimeout(r, 0));
const listed = () => calls.filter((c) => c.method === "design.systems");

beforeEach(async () => {
  calls.length = 0;
  useStore.setState((st) => ({ settings: { ...st.settings, defaultMode: "manual" } }));
  for (const k of Object.keys(answers)) delete answers[k];
  useDesign.setState({ systems: {}, shown: {}, cards: {}, opened: {}, changes: {}, designs: {}, sessionDesigns: {}, sessionShown: {}, tabOpened: [], unseen: [], designShown: {}, pageRevs: {}, latest: {}, problems: {}, systemNames: {}, comments: {}, mids: {}, sending: {}, histories: {} });
  await startDesign();
});

describe("a workspace's design systems (X64, X65)", () => {
  it("are listed from the daemon", async () => {
    answers["design.systems"] = () => [system()];
    await loadSystems("local", "w-1devstudio");
    expect(listed().map((c) => c.params)).toEqual([{ workspace: "w-1devstudio" }]);
    expect(systemsOf(useDesign.getState(), "local", "w-1devstudio")?.map((s) => s.name)).toEqual(["moonlet desktop"]);
    expect(systemsOf(useDesign.getState(), "local", "w-acme")).toBeUndefined();
  });

  it("are listed again when a file in that workspace's design folder changes", async () => {
    answers["design.systems"] = () => [system()];
    await loadSystems("local", "w-1devstudio");
    answers["design.systems"] = () => [system({ step: "tokens" })];
    events.emit({ host: "local", name: "design.changed", data: { workspace: "w-1devstudio", system: "moonlet-desktop", paths: [".cache/progress.toml"] } });
    await settle();
    expect(systemsOf(useDesign.getState(), "local", "w-1devstudio")?.[0].step).toBe("tokens");
    // Another workspace's change, or one never shown, is not asked for.
    events.emit({ host: "local", name: "design.changed", data: { workspace: "w-acme", system: null, paths: ["x"] } });
    await settle();
    expect(listed()).toHaveLength(2);
  });

  it("are listed again when a sync agent asks something, so its row says needs you", async () => {
    answers["design.systems"] = () => [system()];
    await loadSystems("local", "w-1devstudio");
    const ask = { id: "a1", tool: "AskUserQuestion", summary: "Which button set is current?", input: null, reason: null, can_always: false };
    answers["design.systems"] = () => [system({ needs_you: { kind: "question", text: "Which button set is current?" } })];
    events.emit({ host: "local", name: "chat.state", data: { id: 7, state: { pending: [ask], status: "waiting" } } });
    await settle();
    expect(systemsOf(useDesign.getState(), "local", "w-1devstudio")?.[0].needs_you).toEqual({ kind: "question", text: "Which button set is current?" });
    // The same ask again, or another chat's, changes nothing.
    events.emit({ host: "local", name: "chat.state", data: { id: 7, state: { pending: [ask], status: "waiting" } } });
    events.emit({ host: "local", name: "chat.state", data: { id: 9, state: { pending: [ask], status: "waiting" } } });
    await settle();
    expect(listed()).toHaveLength(2);
  });

  it("are asked for once while a listing is on its way", async () => {
    answers["design.systems"] = () => [system()];
    await Promise.all([loadSystems("local", "w-1devstudio"), loadSystems("local", "w-1devstudio")]);
    expect(listed()).toHaveLength(1);
  });

  it("are listed again when something changes while a listing is on its way, so the last answer is the latest", async () => {
    let release = (_list: DesignSystem[]) => {};
    answers["design.systems"] = () => new Promise<DesignSystem[]>((r) => (release = r));
    const first = loadSystems("local", "w-1devstudio");
    await settle();
    // The agent asks a question while the listing is on its way.
    answers["design.systems"] = () => [system({ needs_you: { kind: "question", text: "Which button set is current?" } })];
    events.emit({ host: "local", name: "design.changed", data: { workspace: "w-1devstudio", system: "moonlet-desktop", paths: [] } });
    release([system()]);
    await first;
    await settle();
    await settle();
    expect(listed().filter((c) => (c.params as { workspace: string }).workspace === "w-1devstudio")).toHaveLength(2);
    expect(systemsOf(useDesign.getState(), "local", "w-1devstudio")?.[0].needs_you?.kind).toBe("question");
  });

  it("are asked for again after a listing failed, when the host comes back or the folder changes", async () => {
    answers["design.systems"] = () => {
      throw new Error("host offline");
    };
    await expect(loadSystems("local", "w-acme")).rejects.toThrow("host offline");
    answers["design.systems"] = () => [system()];
    hostStatus.emit({ id: "local", status: "connected" });
    await settle();
    expect(systemsOf(useDesign.getState(), "local", "w-acme")?.map((s) => s.slug)).toEqual(["moonlet-desktop"]);
    useDesign.setState({ systems: {} });
    answers["design.systems"] = () => {
      throw new Error("host offline");
    };
    await expect(loadSystems("local", "w-acme")).rejects.toThrow("host offline");
    answers["design.systems"] = () => [system({ slug: "storefront" })];
    events.emit({ host: "local", name: "design.changed", data: { workspace: "w-acme", system: "storefront", paths: ["config.toml"] } });
    await settle();
    expect(systemsOf(useDesign.getState(), "local", "w-acme")?.map((s) => s.slug)).toEqual(["storefront"]);
  });

  it("are listed again when the host comes back", async () => {
    answers["design.systems"] = () => [system()];
    await loadSystems("local", "w-1devstudio");
    hostStatus.emit({ id: "local", status: "connected" });
    await settle();
    expect(listed().filter((c) => (c.params as { workspace: string }).workspace === "w-1devstudio")).toHaveLength(2);
  });
});

describe("a removed design system's name (X65)", () => {
  it("is kept from before it was removed, for the designs on it", async () => {
    answers["design.systems"] = () => [system({ slug: "screen-kit", name: "Screen kit" })];
    await loadSystems("local", "w-names");
    answers["design.systems"] = () => [];
    await loadSystems("local", "w-names", true);
    expect(systemsOf(useDesign.getState(), "local", "w-names")).toEqual([]);
    expect(systemNameOf(useDesign.getState(), "local", "w-names", "screen-kit")).toBe("Screen kit");
    expect(systemNameOf(useDesign.getState(), "local", "w-names", "never-listed")).toBeNull();
  });
});

describe("the open design system (X65)", () => {
  it("is the one picked, else the first, so the main area is never blank", async () => {
    answers["design.systems"] = () => [system(), system({ slug: "storefront", name: "storefront" })];
    expect(shownSystem(useDesign.getState(), "local", "w-1devstudio")).toBeNull();
    await loadSystems("local", "w-1devstudio");
    expect(shownSystem(useDesign.getState(), "local", "w-1devstudio")?.slug).toBe("moonlet-desktop");
    showSystem("local", "w-1devstudio", "storefront");
    expect(shownSystem(useDesign.getState(), "local", "w-1devstudio")?.slug).toBe("storefront");
    // The picked one was removed.
    answers["design.systems"] = () => [system()];
    await loadSystems("local", "w-1devstudio");
    expect(shownSystem(useDesign.getState(), "local", "w-1devstudio")?.slug).toBe("moonlet-desktop");
  });
});

describe("a design system's cards (X64)", () => {
  const button = { group: "Buttons", name: "Button", path: "components/buttons/button/button.html", viewport: [900, 700], source: ["src/ui.tsx"], snippets: [], marker: "", problems: [], changed_sources: [] };

  it("are listed from the daemon, and again when a file of that system changes", async () => {
    answers["design.cards"] = () => [button];
    await loadCards("local", "w-1devstudio", "moonlet-desktop");
    expect(calls.filter((c) => c.method === "design.cards").map((c) => c.params)).toEqual([{ workspace: "w-1devstudio", slug: "moonlet-desktop" }]);
    expect(cardsOf(useDesign.getState(), "local", "w-1devstudio", "moonlet-desktop")?.map((c) => c.name)).toEqual(["Button"]);
    answers["design.cards"] = () => [button, { ...button, name: "Icon button", path: "components/buttons/icon-button/icon-button.html" }];
    events.emit({ host: "local", name: "design.changed", data: { workspace: "w-1devstudio", system: "storefront", paths: ["config.toml"] } });
    await settle();
    expect(cardsOf(useDesign.getState(), "local", "w-1devstudio", "moonlet-desktop")).toHaveLength(1);
    events.emit({ host: "local", name: "design.changed", data: { workspace: "w-1devstudio", system: "moonlet-desktop", paths: ["components/buttons/icon-button/icon-button.html"] } });
    await settle();
    expect(cardsOf(useDesign.getState(), "local", "w-1devstudio", "moonlet-desktop")?.map((c) => c.name)).toEqual(["Button", "Icon button"]);
  });

  it("one opens as the card page of its own system only", () => {
    const path = "components/buttons/button/button.html";
    showSystem("local", "w-1devstudio", "moonlet-desktop");
    openCard("local", "w-1devstudio", "moonlet-desktop", path);
    expect(shownCard(useDesign.getState(), "local", "w-1devstudio", "moonlet-desktop")).toBe(path);
    // Another system shown, even one with a card at the same path, opens on its cards.
    expect(shownCard(useDesign.getState(), "local", "w-1devstudio", "storefront")).toBeNull();
    openCard("local", "w-1devstudio", "moonlet-desktop", null);
    expect(shownCard(useDesign.getState(), "local", "w-1devstudio", "moonlet-desktop")).toBeNull();
    openCard("local", "w-1devstudio", "moonlet-desktop", path);
    showSystem("local", "w-1devstudio", "storefront");
    showSystem("local", "w-1devstudio", "moonlet-desktop");
    expect(shownCard(useDesign.getState(), "local", "w-1devstudio", "moonlet-desktop")).toBeNull();
  });

  it("are listed again when the system changes while they are being listed, so the last answer is the latest", async () => {
    let release = (_list: unknown[]) => {};
    answers["design.cards"] = () => new Promise((r) => (release = r));
    const first = loadCards("local", "w-1devstudio", "moonlet-desktop");
    await settle();
    answers["design.cards"] = () => [button, { ...button, name: "Icon button" }];
    events.emit({ host: "local", name: "design.changed", data: { workspace: "w-1devstudio", system: "moonlet-desktop", paths: ["components/buttons/icon-button/icon-button.html"] } });
    await settle();
    release([button]);
    await first;
    await settle();
    expect(cardsOf(useDesign.getState(), "local", "w-1devstudio", "moonlet-desktop")?.map((c) => c.name)).toEqual(["Button", "Icon button"]);
  });

  it("are rendered again after a change to what they load, each after a change to its own page, and never for the sync's notes or its record", () => {
    const [button, kbd] = ["components/buttons/button/button.html", "components/buttons/kbd/kbd.html"];
    const urls = () => [button, kbd].map((path) => cardUrl("w-1devstudio", "moonlet-desktop", path, cardRevOf(useDesign.getState(), "local", "w-1devstudio", "moonlet-desktop", path)));
    /** Which of the two cards a change gives a new address, so its frame loads again. */
    const reloads = (system: string, paths: string[], whole?: boolean) => {
      const before = urls();
      events.emit({ host: "local", name: "design.changed", data: { workspace: "w-1devstudio", system, paths, whole } });
      return urls().map((url, i) => url !== before[i]);
    };
    expect(reloads("moonlet-desktop", ["components.css"])).toEqual([true, true]);
    expect(reloads("storefront", ["components.css"])).toEqual([false, false]);
    expect(reloads("moonlet-desktop", [button])).toEqual([true, false]);
    expect(reloads("moonlet-desktop", ["NOTES.md", ".cache/grades/Button.json", "_ds_sync.json"])).toEqual([false, false]);
    expect(reloads("moonlet-desktop", ["tokens/tokens.css"])).toEqual([true, true]);
    // Its record alone, then its folder made again.
    expect(reloads("moonlet-desktop", [])).toEqual([false, false]);
    expect(reloads("moonlet-desktop", [], true)).toEqual([true, true]);
  });
});

describe("the sync agent's notifications (X64, X65)", () => {
  it("come when a listing shows it asking, also the first, or the sync recorded since the last", async () => {
    shown.length = 0;
    // The first listing tells a question still waiting, never a sync recorded before.
    answers["design.systems"] = () => [system({ synced_at: 3, needs_you: { kind: "question", text: "Still waiting?" } })];
    await loadSystems("local", "w-notes");
    await settle();
    expect(shown).toEqual([{ title: "Design · moonlet desktop", body: "asks: Still waiting?" }]);
    shown.length = 0;
    answers["design.systems"] = () => [system({ needs_you: { kind: "question", text: "Which button set is current?" } })];
    await loadSystems("local", "w-notes");
    await settle();
    answers["design.systems"] = () => [system({ synced_at: 5, to_settle: 1 })];
    await loadSystems("local", "w-notes");
    await settle();
    expect(shown).toEqual([
      { title: "Design · moonlet desktop", body: "asks: Which button set is current?" },
      { title: "Design · moonlet desktop", body: "moonlet desktop synced · 1 to settle" },
    ]);
  });
});

describe("the sync agent's notifications, as the settings say (X47, X65)", () => {
  it("follow the banner settings for a question and for a finished sync", async () => {
    shown.length = 0;
    useStore.setState((st) => ({ settings: { ...st.settings, banners: { blocked: false } } }));
    answers["design.systems"] = () => [system()];
    await loadSystems("local", "w-quiet");
    answers["design.systems"] = () => [system({ needs_you: { kind: "question", text: "Which?" } })];
    await loadSystems("local", "w-quiet");
    answers["design.systems"] = () => [system({ synced_at: 9 })];
    await loadSystems("local", "w-quiet");
    await settle();
    expect(shown).toEqual([{ title: "Design · moonlet desktop", body: "moonlet desktop synced" }]);
    useStore.setState((st) => ({ settings: { ...st.settings, banners: {} } }));
  });
});

describe("every workspace's design systems (X64, X65)", () => {
  it("are listed once a host is connected, so a sync started from a session notifies too", async () => {
    answers["design.systems"] = () => [];
    useStore.setState({
      hosts: { local: { id: "local", label: "This Mac", remote: false, status: "connected", message: null, daemon_version: null, hostname: null, home: null } },
      workspaces: { local: [{ id: "w-everyone", name: "Everyone", color: "clay", section_ids: [], created_at: 0 }] },
    });
    await settle();
    expect(listed().some((c) => (c.params as { workspace: string }).workspace === "w-everyone")).toBe(true);
  });
});

describe("a Design mode agent's permission mode", () => {
  it("is the default mode for new Claude sessions from Settings, on every call that starts one", async () => {
    useStore.setState((st) => ({ settings: { ...st.settings, defaultMode: "auto" } }));
    for (const m of ["design.create", "design.copy", "design.system.create", "design.system.sync"]) answers[m] = () => ({ ...design(), agent_error: null });
    answers["design.adopt"] = () => "settings-page";
    answers["design.list"] = () => [design()];
    answers["design.systems"] = () => [system()];
    await createDesign("local", "w-1devstudio", { name: "Settings page", system: "moonlet-desktop", brief: "b" });
    await startFromProjectDesign("local", "w-1devstudio", design({ kind: "project", project: "p-moon", path: "docs/design/settings-page" }));
    await createSystem("local", "w-1devstudio", { name: "moonlet desktop", projects: ["p-moonlet"], cover: "core" });
    await syncSystem("local", "w-1devstudio", "moonlet-desktop");
    await moveToWorkspace("local", "local", "w-1devstudio", "s7", "settings-page");
    await adoptDesign("local", "s7", "settings-page");
    const modes = calls.filter((c) => c.method !== "design.list" && c.method !== "design.systems" && c.method !== "design.check").map((c) => [c.method, (c.params as { mode?: string }).mode]);
    expect(modes).toEqual([
      ["design.create", "auto"],
      ["design.copy", "auto"],
      ["design.system.create", "auto"],
      ["design.system.sync", "auto"],
      ["design.adopt", "auto"],
      ["design.adopt", "auto"],
    ]);
  });

  it("is the account's default mode once it has one, whatever the app kept (X122)", async () => {
    useStore.setState((st) => ({ claudeDefaults: { mode: "plan" }, settings: { ...st.settings, defaultMode: "auto" } }));
    answers["design.create"] = () => ({ ...design(), agent_error: null });
    answers["design.list"] = () => [design()];
    await createDesign("local", "w-1devstudio", { name: "Settings page", system: "moonlet-desktop", brief: "b" });
    expect(calls.filter((c) => c.method === "design.create").map((c) => (c.params as { mode?: string }).mode)).toEqual(["plan"]);
    useStore.setState({ claudeDefaults: undefined });
  });

  it("starts a design's agent that is not running in it too, then lists the designs again so its chat shows", async () => {
    useStore.setState((st) => ({ settings: { ...st.settings, defaultMode: "auto" } }));
    answers["design.agent.start"] = () => design({ agent: 12 });
    answers["design.list"] = () => [design({ agent: 12 })];
    await startDesignAgent("local", "w-1devstudio", "settings-page");
    expect(calls.filter((c) => c.method !== "design.check").map((c) => [c.method, c.params])).toEqual([
      ["design.agent.start", { workspace: "w-1devstudio", slug: "settings-page", mode: "auto" }],
      ["design.list", { workspace: "w-1devstudio" }],
    ]);
  });

  it("opens a design's chat as the design opens: its agent starts once, never for a copy or a running agent, and not again after a start that failed", async () => {
    useStore.setState((st) => ({ toasts: [], settings: { ...st.settings, defaultMode: "auto" } }));
    answers["design.list"] = () => [design({ agent: 12 })];
    answers["design.agent.start"] = () => {
      throw new Error("agent: moonlet CLI not found");
    };
    await openDesignAgent("local", "w-1devstudio", design({ agent: null }), null);
    await openDesignAgent("local", "w-1devstudio", design({ agent: null }), null);
    await openDesignAgent("local", "w-1devstudio", design({ slug: "pricing", agent: 12 }), 12);
    await openDesignAgent("local", "w-1devstudio", design({ slug: "checkout", agent: null, owner: { worker: "mini", name: "Mac mini" } }), null);
    expect(calls.filter((c) => c.method === "design.agent.start").map((c) => c.params)).toEqual([{ workspace: "w-1devstudio", slug: "settings-page", mode: "auto" }]);
    expect(useStore.getState().toasts.map((t) => t.text)).toEqual(["Settings page's agent did not start: agent: moonlet CLI not found"]);
  });

  it("starts no agent by itself for a design that cannot be read: its chat says why", async () => {
    useStore.setState({ toasts: [] });
    answers["design.list"] = () => [];
    answers["design.agent.start"] = () => {
      throw new Error("cannot read design.toml: No such file or directory (os error 2)");
    };
    await openDesignAgent("local", "w-1devstudio", design({ slug: "gamma", agent: null, error: "cannot read design.toml: No such file or directory (os error 2)" }), null);
    expect(calls.some((c) => c.method === "design.agent.start")).toBe(false);
    expect(useStore.getState().toasts).toEqual([]);
  });

  it("still starts a design's agent once it is gone, when opening the design found it running", async () => {
    // Shown before its agent is listed, as while the design is being made,
    // copied or moved: the daemon gives the one that runs, and starts none.
    const starts = () => calls.filter((c) => c.method === "design.agent.start").length;
    const open = (agent: number | null) => openDesignAgent("local", "w-1devstudio", design({ slug: "just-made", agent }), null);
    answers["design.list"] = () => [design({ slug: "just-made", agent: 12 })];
    answers["design.agent.start"] = () => ({ ...design({ slug: "just-made", agent: 12 }), started: false });
    await open(null);
    // Agent 12 ends: a new one starts. That start was real, so it is the last.
    answers["design.agent.start"] = () => ({ ...design({ slug: "just-made", agent: 13 }), started: true });
    await open(12);
    await open(13);
    expect(starts()).toBe(2);
  });

  it("counts a start as the design's one when an older daemon does not say whether it was", async () => {
    answers["design.list"] = () => [design({ slug: "older", agent: 12 })];
    answers["design.agent.start"] = () => design({ slug: "older", agent: 12 });
    await openDesignAgent("local", "w-1devstudio", design({ slug: "older", agent: null }), null);
    await openDesignAgent("local", "w-1devstudio", design({ slug: "older", agent: 12 }), null);
    expect(calls.filter((c) => c.method === "design.agent.start")).toHaveLength(1);
  });

  it("starts no agent by itself for a design being removed, nor after a removal that failed", async () => {
    const gone = design({ slug: "to-remove", agent: 12 });
    answers["design.list"] = () => [gone];
    answers["design.agent.start"] = () => ({ ...gone, agent: 13, started: true });
    // Its agent ends while the removal is on its way, its screen still open.
    answers["design.remove"] = async () => {
      await openDesignAgent("local", "w-1devstudio", gone, null);
      throw new Error("busy");
    };
    await expect(removeDesign("local", "w-1devstudio", "to-remove")).rejects.toThrow("busy");
    // Some of its files may be gone: an agent would write them again.
    await openDesignAgent("local", "w-1devstudio", gone, null);
    await settle();
    expect(calls.some((c) => c.method === "design.agent.start")).toBe(false);
    // Start agent still does.
    await startDesignAgent("local", "w-1devstudio", "to-remove");
    expect(calls.filter((c) => c.method === "design.agent.start")).toHaveLength(1);
  });

  it("starts no agent for a design being removed when a start from before finds its agent running", async () => {
    const gone = design({ slug: "opened-then-removed", agent: 12 });
    answers["design.list"] = () => [gone];
    let found = (_: unknown) => {};
    answers["design.agent.start"] = () => new Promise((r) => (found = r));
    const opening = openDesignAgent("local", "w-1devstudio", gone, null);
    await settle();
    answers["design.remove"] = async () => {
      found({ ...gone, started: false });
      await opening;
      await openDesignAgent("local", "w-1devstudio", gone, null);
      return {};
    };
    await removeDesign("local", "w-1devstudio", "opened-then-removed");
    expect(calls.filter((c) => c.method === "design.agent.start")).toHaveLength(1);
  });

  it("starts an agent for one that ends while the designs are still being listed again", async () => {
    const made = design({ slug: "ends-early", agent: 12 });
    let list = (_: unknown) => {};
    answers["design.list"] = () => new Promise((r) => (list = r));
    answers["design.agent.start"] = () => ({ ...made, started: false });
    const opening = openDesignAgent("local", "w-1devstudio", made, null);
    await settle();
    answers["design.list"] = () => [made];
    answers["design.agent.start"] = () => ({ ...made, agent: 13, started: true });
    const again = openDesignAgent("local", "w-1devstudio", made, null);
    await settle();
    list([made]);
    await Promise.all([opening, again]);
    expect(calls.filter((c) => c.method === "design.agent.start")).toHaveLength(2);
  });

  /** Opens the design `slug` as its screen does, the agent it shows being `agent`. */
  const openAs = (slug: string, agent: number | null) => openDesignAgent("local", "w-1devstudio", design({ slug, agent }), agent);
  const startsOf = (slug: string) => calls.filter((c) => c.method === "design.agent.start" && (c.params as { slug: string }).slug === slug).length;

  it("starts a new agent for an open design once its agent is gone", async () => {
    answers["design.list"] = () => [design({ slug: "onboarding", agent: 12 })];
    answers["design.agent.start"] = () => design({ slug: "onboarding", agent: 12 });
    await openAs("onboarding", null);
    // Its chat shows the agent, then the agent is killed: no terminal, no agent.
    await openAs("onboarding", 12);
    await openAs("onboarding", null);
    expect(startsOf("onboarding")).toBe(2);
  });

  it("starts a new agent for one that came and went while the screen was away", async () => {
    answers["design.list"] = () => [design({ slug: "left-early", agent: 12 })];
    // Its chat is listed as it starts, with the design's screen already left.
    answers["design.agent.start"] = () => {
      useStore.setState({ terminals: { local: { 12: { id: 12, kind: "agent", chat: true } as unknown as TerminalInfo } } });
      return design({ slug: "left-early", agent: 12 });
    };
    await openAs("left-early", null);
    // It ends, never shown: the design is opened again.
    useStore.setState({ terminals: { local: {} } });
    await openAs("left-early", null);
    expect(startsOf("left-early")).toBe(2);
    useStore.setState({ terminals: {} });
  });

  it("starts none for a screen that shows no agent again before one came", async () => {
    answers["design.list"] = () => [design({ slug: "billing", agent: 12 })];
    answers["design.agent.start"] = () => design({ slug: "billing", agent: 12 });
    await openAs("billing", null);
    await openAs("billing", null);
    expect(startsOf("billing")).toBe(1);
  });

  it("starts no second agent while a start is still on its way, though an agent was seen and is gone", async () => {
    answers["design.list"] = () => [design({ slug: "invoices", agent: 12 })];
    answers["design.agent.start"] = () => new Promise(() => {});
    void openAs("invoices", null);
    await openAs("invoices", 12);
    await openAs("invoices", null);
    expect(startsOf("invoices")).toBe(1);
  });

  it("starts no agent by itself after a removal that failed, though one was seen, until Start agent starts one", async () => {
    answers["design.list"] = () => [design({ slug: "half-removed", agent: 12 })];
    answers["design.agent.start"] = () => design({ slug: "half-removed", agent: 13 });
    answers["design.remove"] = () => {
      throw new Error("busy");
    };
    await expect(removeDesign("local", "w-1devstudio", "half-removed")).rejects.toThrow("busy");
    // Its agent still shows, then ends.
    await openAs("half-removed", 12);
    await openAs("half-removed", null);
    expect(startsOf("half-removed")).toBe(0);
    await startDesignAgent("local", "w-1devstudio", "half-removed");
    // That one ends too: opening the design starts the next, as for any other.
    await openAs("half-removed", 13);
    await openAs("half-removed", null);
    expect(startsOf("half-removed")).toBe(2);
  });

  it("says a design's agent is starting until the last of two starts at once is over", async () => {
    const answered: ((v: unknown) => void)[] = [];
    answers["design.agent.start"] = () => new Promise((r) => answered.push(r));
    answers["design.list"] = () => [design({ agent: 12 })];
    const starting = () => agentStarting(useDesign.getState(), "local", "w-1devstudio", "settings-page");
    const first = startDesignAgent("local", "w-1devstudio", "settings-page");
    const second = startDesignAgent("local", "w-1devstudio", "settings-page");
    await settle();
    expect(starting()).toBe(true);
    answered[0](design({ agent: 12 }));
    await first;
    expect(starting()).toBe(true);
    answered[1](design({ agent: 12 }));
    await second;
    expect(starting()).toBe(false);
  });

  it("starts a new conversation with New conversation, in the mode a new agent gets", async () => {
    useStore.setState((st) => ({ settings: { ...st.settings, defaultMode: "auto" } }));
    answers["design.agent.start"] = () => design({ agent: 13 });
    answers["design.list"] = () => [design({ agent: 13 })];
    await newConversation("local", "w-1devstudio", "settings-page");
    expect(calls.find((c) => c.method === "design.agent.start")?.params).toEqual({ workspace: "w-1devstudio", slug: "settings-page", mode: "auto", fresh: true });
  });

  it("is Manual when Settings names no mode Claude knows", async () => {
    useStore.setState((st) => ({ settings: { ...st.settings, defaultMode: "yolo" } }));
    answers["design.system.sync"] = () => ({ agent: 7 });
    await syncSystem("local", "w-1devstudio", "moonlet-desktop");
    expect(calls.find((c) => c.method === "design.system.sync")?.params).toEqual({ workspace: "w-1devstudio", slug: "moonlet-desktop", mode: "manual" });
  });
});

describe("the New design system dialog (X64)", () => {
  it("builds a system from the picked projects with what to cover, and lists it", async () => {
    answers["design.system.create"] = () => ({ slug: "moonlet-desktop", agent: 7, agent_error: null });
    answers["design.systems"] = () => [system()];
    const created = await createSystem("local", "w-1devstudio", { name: "moonlet desktop", projects: ["p-moonlet"], cover: "all" });
    expect(created).toEqual({ slug: "moonlet-desktop", agent: 7, agent_error: null });
    expect(calls.find((c) => c.method === "design.system.create")?.params).toEqual({ workspace: "w-1devstudio", name: "moonlet desktop", sources: [{ project: "p-moonlet" }], cover: "all", mode: "manual" });
    expect(systemsOf(useDesign.getState(), "local", "w-1devstudio")?.map((s) => s.slug)).toEqual(["moonlet-desktop"]);
  });

  it("names each project's stack, or nothing when it cannot tell", async () => {
    answers["design.detect"] = (p) => ((p as { path: string }).path === "/r/web" ? ["React", "Tailwind"] : []);
    expect(await detectStack("local", "w-1devstudio", "/r/web")).toBe("React · Tailwind");
    expect(await detectStack("local", "w-1devstudio", "/r/notes")).toBe("");
    delete answers["design.detect"];
    expect(await detectStack("local", "w-1devstudio", "/r/api")).toBe("");
  });
});

const design = (over: Partial<Design> = {}): Design => ({
  slug: "settings-page",
  name: "Settings page",
  kind: "workspace",
  system: "moonlet-desktop",
  path: "/Users/alex/.moonlet/design/w-1devstudio/designs/settings-page",
  brief: "A left nav",
  viewport: "1440x900",
  pages: [
    { name: "index", label: null },
    { name: "git-a", label: "cards" },
  ],
  updated_at: 0,
  open_comments: 0,
  agent: 12,
  agent_state: "working",
  needs_you: null,
  error: null,
  ...over,
});
const designsListed = (ws: string) => calls.filter((c) => c.method === "design.list" && (c.params as { workspace: string }).workspace === ws);
const changed = (workspace: string, over: { system?: string | null; design?: string | null; paths: string[] }) =>
  events.emit({ host: "local", name: "design.changed", data: { workspace, system: null, design: null, ...over } });

describe("a design's pages on a change (X65)", () => {
  const revs = () => ["index", "git-a"].map((p) => pageRevOf(useDesign.getState(), "local", "w-1devstudio", "settings-page", p));

  it("give the Designs index each page's revision on its host, read from the revisions the store keeps", async () => {
    answers["design.list"] = () => [design()];
    answers["design.check"] = () => [];
    await loadDesigns("local", "w-1devstudio");
    changed("w-1devstudio", { design: "settings-page", paths: ["pages/index.html"] });
    changed("w-1devstudio", { design: "settings-page", paths: ["pages/index.html"] });
    const rev = pageRevReader(useDesign.getState().pageRevs, "local");
    expect([rev("w-1devstudio", "settings-page", "index"), rev("w-1devstudio", "settings-page", "git-a"), rev({ session: "w-1devstudio" }, "settings-page", "index")]).toEqual([2, 0, 0]);
    expect(pageRevReader(useDesign.getState().pageRevs, "studio-mac")("w-1devstudio", "settings-page", "index")).toBe(0);
  });

  it("load again when they, the design's assets or its design system's styles change, and the latest written page is known", async () => {
    answers["design.list"] = () => [design()];
    answers["design.check"] = () => [];
    await loadDesigns("local", "w-1devstudio");
    expect(revs()).toEqual([0, 0]);
    changed("w-1devstudio", { design: "settings-page", paths: ["pages/git-a.html"] });
    expect(revs()).toEqual([0, 1]);
    expect(latestOf(useDesign.getState(), "local", "w-1devstudio", "settings-page")).toEqual(["git-a"]);
    changed("w-1devstudio", { design: "settings-page", paths: ["assets/logo.svg"] });
    expect(revs()).toEqual([1, 2]);
    changed("w-1devstudio", { system: "moonlet-desktop", paths: ["styles.css"] });
    expect(revs()).toEqual([2, 3]);
    // design.toml alone, another design system's styles, or another workspace's change: none.
    changed("w-1devstudio", { design: "settings-page", paths: ["design.toml"] });
    changed("w-1devstudio", { system: "storefront", paths: ["styles.css"] });
    changed("w-acme", { design: "settings-page", paths: ["pages/index.html"] });
    expect(revs()).toEqual([2, 3]);
    expect(latestOf(useDesign.getState(), "local", "w-1devstudio", "settings-page")).toEqual(["git-a"]);
  });

  it("include a page not listed yet, which loads once it is", async () => {
    answers["design.list"] = () => [design({ pages: [] })];
    answers["design.check"] = () => [];
    await loadDesigns("local", "w-1devstudio");
    changed("w-1devstudio", { design: "settings-page", paths: ["pages/index.html"] });
    expect(pageRevOf(useDesign.getState(), "local", "w-1devstudio", "settings-page", "index")).toBe(1);
  });
});

describe("a design's snapshots (X65)", () => {
  const snapshot = (n: number) => ({ n, time: n * 1000, type: "agent_turn", summary: "Wrote index.html · 1 page", pages: ["index"] });
  const ns = () => historyOf(useDesign.getState(), "local", "w-1devstudio", "settings-page")?.map((s) => s.n);

  it("are listed from the daemon, and again as each is taken, which loads no page", async () => {
    answers["design.list"] = () => [design()];
    answers["design.check"] = () => [];
    await loadDesigns("local", "w-1devstudio");
    answers["design.history"] = () => [snapshot(1)];
    await loadHistory("local", "w-1devstudio", "settings-page");
    expect(calls.filter((c) => c.method === "design.history").map((c) => c.params)).toEqual([{ workspace: "w-1devstudio", slug: "settings-page" }]);
    expect(ns()).toEqual([1]);
    answers["design.history"] = () => [snapshot(2), snapshot(1)];
    changed("w-1devstudio", { design: "settings-page", paths: ["history/2/pages/index.html", "history/2/snapshot.json"] });
    await settle();
    await settle();
    expect(ns()).toEqual([2, 1]);
    expect(pageRevOf(useDesign.getState(), "local", "w-1devstudio", "settings-page", "index")).toBe(0);
  });
});

describe("a design's check (X65)", () => {
  const problems = () => problemsOf(useDesign.getState(), "local", "w-1devstudio", "settings-page");

  it("keeps no earlier problems once a check fails, so the bar never shows them as the page's", async () => {
    answers["design.check"] = () => [{ path: "pages/index.html", line: 4, kind: "missing_mid", message: "<p> has no data-mid" }];
    await checkDesign("local", "w-1devstudio", "settings-page");
    expect(problems()).toEqual([{ path: "pages/index.html", line: 4, kind: "missing_mid", message: "<p> has no data-mid" }]);
    answers["design.check"] = () => {
      throw new Error("cannot read pages/index.html");
    };
    await checkDesign("local", "w-1devstudio", "settings-page");
    expect(problems()).toEqual([]);
  });
});

describe("Create design in the New design dialog (X65)", () => {
  const brief = { name: "Settings page", system: "moonlet-desktop", brief: "A left nav" };
  const toasts = () => useStore.getState().toasts.map((t) => [t.text, t.action?.label ?? null]);
  beforeEach(() => {
    useStore.setState({ toasts: [], dialog: { kind: "new-design", host: "local", workspace: "w-1devstudio" } });
    answers["design.list"] = () => [design()];
    answers["design.check"] = () => [];
  });

  it("shows the design and closes the dialog while it is still open", async () => {
    answers["design.create"] = () => ({ ...design(), agent_error: null });
    await createFromNewDesign("local", "w-1devstudio", brief);
    expect(useStore.getState().dialog).toBeNull();
    expect(shownDesign(useDesign.getState(), "local", "w-1devstudio")?.slug).toBe("settings-page");
    expect(toasts()).toEqual([]);
  });

  it("leaves the view and another dialog opened meanwhile as they are, and offers the design in a toast", async () => {
    let made = (_: unknown) => {};
    answers["design.create"] = () => new Promise((r) => (made = r));
    const creating = createFromNewDesign("local", "w-1devstudio", brief);
    await settle();
    useStore.setState({ dialog: { kind: "new-design-system", host: "local", workspace: "w-1devstudio" } });
    made({ ...design(), agent_error: null });
    await creating;
    expect(useStore.getState().dialog).toEqual({ kind: "new-design-system", host: "local", workspace: "w-1devstudio" });
    expect(shownDesign(useDesign.getState(), "local", "w-1devstudio")).toBeNull();
    expect(toasts()).toEqual([["Settings page was made", "Open"]]);
  });
});

describe("Use as a start (X65)", () => {
  const toasts = () => useStore.getState().toasts.map((t) => [t.text, t.action?.label ?? null]);

  it("opens the design copied from design.copy's answer, and says so, when the designs cannot be listed again after it", async () => {
    useStore.setState({ toasts: [] });
    answers["design.list"] = () => [design({ slug: "onboarding", name: "Onboarding" })];
    answers["design.check"] = () => [];
    await loadDesigns("local", "w-1devstudio");
    answers["design.copy"] = () => ({ ...design({ slug: "checkout", name: "Checkout", agent: 14 }), agent_error: null });
    answers["design.list"] = () => {
      throw new Error("cannot read designs");
    };
    const merged = design({ slug: "checkout", name: "Checkout", kind: "project", project: "p-moon", path: "docs/design/checkout" });
    await startFromProjectDesign("local", "w-1devstudio", merged);
    expect(shownDesign(useDesign.getState(), "local", "w-1devstudio")?.name).toBe("Checkout");
    expect(toasts()).toEqual([["The designs could not be listed again: cannot read designs", null]]);
  });
});

describe("a workspace's designs (X65)", () => {
  it("are listed again when a design's agent asks something, so its row and bar say so", async () => {
    answers["design.list"] = () => [design()];
    await loadDesigns("local", "w-1devstudio");
    const ask = { id: "a2", tool: "Bash", summary: "rm -rf assets", input: null, reason: null, can_always: false };
    answers["design.list"] = () => [design({ needs_you: { kind: "approval", text: "Bash: rm -rf assets" } })];
    events.emit({ host: "local", name: "chat.state", data: { id: 12, state: { pending: [ask], status: "waiting" } } });
    await settle();
    expect(designsOf(useDesign.getState(), "local", "w-1devstudio")?.[0].needs_you).toEqual({ kind: "approval", text: "Bash: rm -rf assets" });
  });

  it("are asked for again after a listing failed, when the host comes back", async () => {
    answers["design.list"] = () => {
      throw new Error("host offline");
    };
    await expect(loadDesigns("local", "w-designs-only")).rejects.toThrow("host offline");
    answers["design.list"] = () => [design()];
    hostStatus.emit({ id: "local", status: "connected" });
    await settle();
    expect(designsOf(useDesign.getState(), "local", "w-designs-only")?.map((d) => d.slug)).toEqual(["settings-page"]);
  });

  it("are listed once more when something changes while a listing is on its way, so the last answer is the latest", async () => {
    let release = (_list: Design[]) => {};
    answers["design.list"] = () => new Promise<Design[]>((r) => (release = r));
    const first = loadDesigns("local", "w-busy");
    await settle();
    answers["design.list"] = () => [design({ open_comments: 2 })];
    changed("w-busy", { design: "settings-page", paths: ["comments.json"] });
    release([design()]);
    await first;
    await settle();
    await settle();
    expect(designsListed("w-busy")).toHaveLength(2);
    expect(designsOf(useDesign.getState(), "local", "w-busy")?.[0].open_comments).toBe(2);
  });
});

describe("a design's agent outside the sessions (X65)", () => {
  const host = { id: "local", label: "This Mac", remote: false, status: "connected" as const, message: null, daemon_version: null, hostname: null, home: null };
  const tag = { kind: "design" as const, workspace: "w-1devstudio", slug: "settings-page", name: "Settings page" };
  const given = async () => {
    useStore.setState({
      hosts: { local: host },
      workspaces: { local: [{ id: "w-1devstudio", name: "1devstudio", color: "clay" as const, section_ids: [], created_at: 0 }] },
      workspace: { host: "local", id: "w-1devstudio" },
      mode: {},
      terminals: { local: { 12: { id: 12, kind: "agent", title: "Design · Settings page", design: tag, chat: true } as unknown as TerminalInfo } },
      unread: { "local:12": "done" },
    });
    answers["design.list"] = () => [design()];
    answers["design.check"] = () => [];
    await loadDesigns("local", "w-1devstudio");
  };

  it("opens its design on Go to", async () => {
    await given();
    goToAgent("local", 12);
    await settle();
    expect(modeOf(useStore.getState())).toBe("design");
    expect(shownDesign(useDesign.getState(), "local", "w-1devstudio")?.slug).toBe("settings-page");
  });

  it("is on screen while its design screen is shown, which marks it seen", async () => {
    await given();
    expect(agentOnScreen("local", 12)).toBe(false);
    setMode("design");
    showDesign("local", "w-1devstudio", "settings-page");
    expect(agentOnScreen("local", 12)).toBe(true);
    expect(useStore.getState().unread["local:12"]).toBeUndefined();
    showSystem("local", "w-1devstudio", "moonlet-desktop");
    expect(agentOnScreen("local", 12)).toBe(false);
  });
});

describe("a design's viewport picked in a row (X65)", () => {
  it("shows and keeps the latest pick, whatever order the saves come back in", async () => {
    answers["design.list"] = () => [design()];
    await loadDesigns("local", "w-picks");
    const pending: (() => void)[] = [];
    answers["design.viewport"] = () => new Promise<boolean>((r) => pending.push(() => r(true)));
    const first = saveViewport("local", "w-picks", "settings-page", "390x844");
    const second = saveViewport("local", "w-picks", "settings-page", "834x1112");
    await settle();
    const shown = () => designsOf(useDesign.getState(), "local", "w-picks")?.[0].viewport;
    expect(shown()).toBe("834x1112");
    // Each round, the later save comes back first, then the earlier one.
    for (let i = 0; i < 5; i++) {
      pending.splice(0).reverse().forEach((done) => done());
      await settle();
    }
    await Promise.all([first, second]);
    expect(shown()).toBe("834x1112");
    // The last size the daemon was asked to save is the latest pick.
    expect(calls.filter((c) => c.method === "design.viewport").at(-1)?.params).toEqual({ workspace: "w-picks", slug: "settings-page", viewport: "834x1112" });
  });

  it("shows only on its own host, never on a design of the same workspace id and slug on another host", async () => {
    answers["design.list"] = () => [design()];
    answers["design.viewport"] = () => true;
    await loadDesigns("local", "w-both");
    await loadDesigns("mac-2", "w-both");
    await saveViewport("local", "w-both", "settings-page", "390x844");
    expect(designsOf(useDesign.getState(), "local", "w-both")?.[0].viewport).toBe("390x844");
    expect(designsOf(useDesign.getState(), "mac-2", "w-both")?.[0].viewport).toBe("1440x900");
  });

  it("stays shown when a listing asked before the save answers after the save's answer", async () => {
    answers["design.list"] = () => [design()];
    await loadDesigns("local", "w-early");
    let release = (_list: Design[]) => {};
    answers["design.list"] = () => new Promise<Design[]>((r) => (release = r));
    const early = loadDesigns("local", "w-early", true);
    await settle();
    answers["design.viewport"] = () => true;
    await saveViewport("local", "w-early", "settings-page", "390x844");
    release([design()]);
    await early;
    expect(designsOf(useDesign.getState(), "local", "w-early")?.[0].viewport).toBe("390x844");
  });

  it("is not laid over a listing asked after the save, so a size changed elsewhere shows", async () => {
    answers["design.list"] = () => [design()];
    await loadDesigns("local", "w-late");
    answers["design.viewport"] = () => true;
    await saveViewport("local", "w-late", "settings-page", "390x844");
    await settle();
    answers["design.list"] = () => [design({ viewport: "1280x800" })];
    await loadDesigns("local", "w-late", true);
    expect(designsOf(useDesign.getState(), "local", "w-late")?.[0].viewport).toBe("1280x800");
  });

  it("stays the latest pick when its save fails", async () => {
    answers["design.list"] = () => [design()];
    await loadDesigns("local", "w-fails");
    answers["design.viewport"] = () => {
      throw new Error("host offline");
    };
    await expect(saveViewport("local", "w-fails", "settings-page", "390x844")).rejects.toThrow("host offline");
    expect(designsOf(useDesign.getState(), "local", "w-fails")?.[0].viewport).toBe("390x844");
  });
});

describe("a design's comments (X65)", () => {
  const pin = (n: number, over: Partial<DesignComment> = {}): DesignComment => ({
    n,
    page: "index",
    mid: "m12",
    tag: "nav",
    text: "General Appearance",
    comment: "Collapse into a menu on phone",
    sent_at: null,
    state: "open",
    ...over,
  });
  const ns = () => commentsOf(useDesign.getState(), "local", "w-1devstudio", "settings-page").map((p) => [p.n, p.state, p.sent_at]);

  it("are listed from the daemon, and again when the design's comments.json changes", async () => {
    answers["design.comments"] = () => [pin(1)];
    await loadComments("local", "w-1devstudio", "settings-page");
    expect(calls.filter((c) => c.method === "design.comments").map((c) => c.params)).toEqual([{ workspace: "w-1devstudio", slug: "settings-page" }]);
    expect(ns()).toEqual([[1, "open", null]]);
    answers["design.comments"] = () => [pin(1, { state: "resolved" })];
    changed("w-1devstudio", { design: "settings-page", paths: ["comments.json"] });
    await settle();
    await settle();
    expect(ns()).toEqual([[1, "resolved", null]]);
  });

  it("go to the design's agent as their lines in one message, and are then marked sent", async () => {
    const kept = pin(3, { mid: "m33", tag: "div", text: "Warn", comment: "More space" });
    answers["design.comment.put"] = (p) => ("sent" in (p as object) ? [pin(1, { sent_at: 9 }), { ...kept, sent_at: 9 }] : [kept]);
    answers["design.comments"] = () => [];
    answers["chat.send"] = () => true;
    const made = await keepComment("local", "w-1devstudio", "settings-page", { page: "index", mid: "m33", tag: "div", text: "Warn", comment: "More space" });
    expect(made.n).toBe(3);
    // Shown at once, before the change is announced.
    expect(ns()).toEqual([[3, "open", null]]);
    await sendComments("local", "w-1devstudio", "settings-page", 12, [pin(1), made]);
    const sent = calls.filter((c) => c.method === "chat.send" || c.method === "design.comment.put").map((c) => [c.method, c.params]);
    expect(sent).toEqual([
      ["design.comment.put", { workspace: "w-1devstudio", slug: "settings-page", new: { page: "index", mid: "m33", tag: "div", text: "Warn", comment: "More space" } }],
      ["chat.send", { id: 12, text: 'Comment on index.html [data-mid=m12] (nav "General Appearance"): Collapse into a menu on phone\nComment on index.html [data-mid=m33] (div "Warn"): More space', images: [] }],
      [
        "design.comment.put",
        {
          workspace: "w-1devstudio",
          slug: "settings-page",
          sent: {
            pins: [
              { n: 1, comment: "Collapse into a menu on phone" },
              { n: 3, comment: "More space" },
            ],
          },
        },
      ],
    ]);
    expect(ns()).toEqual([
      [1, "open", 9],
      [3, "open", 9],
    ]);
  });

  it("are sent once while a Send of them is on its way, by Send or Send all, and can be sent again once it is done", async () => {
    // Each message is delivered when the test says.
    const waiting: (() => void)[] = [];
    answers["chat.send"] = () => new Promise<boolean>((r) => waiting.push(() => r(true)));
    answers["design.comment.put"] = () => [];
    const git = pin(2, { mid: "m25", tag: "h2", text: "Git", comment: "Git first" });
    const sends = [sendComments("local", "w-1devstudio", "settings-page", 12, [pin(1)])];
    await settle();
    expect(sendingOf(useDesign.getState(), "local", "w-1devstudio", "settings-page")).toEqual([1]);
    // Send again, then Send all, while the first is on its way.
    sends.push(sendComments("local", "w-1devstudio", "settings-page", 12, [pin(1)]));
    sends.push(sendComments("local", "w-1devstudio", "settings-page", 12, [pin(1), git]));
    await settle();
    expect(sendingOf(useDesign.getState(), "local", "w-1devstudio", "settings-page")).toEqual([1, 2]);
    for (const deliver of waiting) deliver();
    await Promise.all(sends);
    expect(calls.filter((c) => c.method === "chat.send").map((c) => (c.params as { text: string }).text)).toEqual([
      'Comment on index.html [data-mid=m12] (nav "General Appearance"): Collapse into a menu on phone',
      'Comment on index.html [data-mid=m25] (h2 "Git"): Git first',
    ]);
    expect(sendingOf(useDesign.getState(), "local", "w-1devstudio", "settings-page")).toEqual([]);
    answers["chat.send"] = () => true;
    await sendComments("local", "w-1devstudio", "settings-page", 12, [pin(1)]);
    expect(calls.filter((c) => c.method === "chat.send")).toHaveLength(3);
  });

  it("stay not sent when the message cannot be sent", async () => {
    answers["chat.send"] = () => {
      throw new Error("the agent is gone");
    };
    await expect(sendComments("local", "w-1devstudio", "settings-page", 12, [pin(1)])).rejects.toThrow("the agent is gone");
    expect(calls.filter((c) => c.method === "design.comment.put")).toEqual([]);
  });

  it("keep a pin kept while an older listing was on its way, whatever order the answers come back in", async () => {
    const kept = pin(3, { mid: "m33", tag: "div", text: "Warn", comment: "More space" });
    // The first listing read the file before the Keep, and answers after it.
    let answerOld = (_: DesignComment[]) => {};
    let asked = 0;
    answers["design.comments"] = () => (++asked === 1 ? new Promise<DesignComment[]>((r) => (answerOld = r)) : [pin(1), kept]);
    answers["design.comment.put"] = () => [kept];
    const old = loadComments("local", "w-1devstudio", "settings-page");
    await settle();
    await keepComment("local", "w-1devstudio", "settings-page", { page: "index", mid: "m33", tag: "div", text: "Warn", comment: "More space" });
    answerOld([pin(1)]);
    await old;
    await settle();
    await settle();
    expect(ns()).toEqual([
      [1, "open", null],
      [3, "open", null],
    ]);
  });

  it("are resolved one at a time", async () => {
    answers["design.comments"] = () => [pin(1)];
    await loadComments("local", "w-1devstudio", "settings-page");
    answers["design.comment.resolve"] = () => pin(1, { state: "resolved" });
    await resolveComment("local", "w-1devstudio", "settings-page", 1);
    expect(calls.filter((c) => c.method === "design.comment.resolve").map((c) => c.params)).toEqual([{ workspace: "w-1devstudio", slug: "settings-page", n: 1 }]);
    expect(ns()).toEqual([[1, "resolved", null]]);
  });
});

describe("a design page's key (X65)", () => {
  it("is read back as its page, only for its own design", () => {
    expect(pageOfKey("local", "w-1devstudio", "settings-page", pageKey("local", "w-1devstudio", "settings-page", "git rows"))).toBe("git rows");
    expect(pageOfKey("local", "w-1devstudio", "settings-page", pageKey("local", "w-1devstudio", "settings-page-2", "index"))).toBeNull();
    expect(pageOfKey("local", "w-1devstudio", "settings-page", pageKey("mac-2", "w-1devstudio", "settings-page", "index"))).toBeNull();
  });
});

describe("a design canvas's key (X65)", () => {
  it("is the design's place and slug, so the same slug in another session or workspace is another canvas, its comment box, snapshot previewed and selection afresh", () => {
    expect(designCanvasKey("local", { session: "4f2a9c1e7b3d" }, "settings-page")).toBe("local/s:4f2a9c1e7b3d/settings-page");
    expect(designCanvasKey("local", { session: "9c1e7b3d4f2a" }, "settings-page")).toBe("local/s:9c1e7b3d4f2a/settings-page");
    expect(designCanvasKey("local", "a1b2c3d4e5f6", "settings-page")).toBe("local/a1b2c3d4e5f6/settings-page");
    expect(designCanvasKey("mac-2", "a1b2c3d4e5f6", "settings-page")).toBe("mac-2/a1b2c3d4e5f6/settings-page");
  });
});

describe("a session design's state (X65)", () => {
  const S = { session: "4f2a9c1e7b3d" };
  const pin = (n: number, comment: string): DesignComment => ({ n, page: "index", mid: "m12", tag: "nav", text: "General", comment, sent_at: null, state: "open" });
  const sessionChanged = (paths: string[]) =>
    events.emit({ host: "local", name: "design.changed", data: { workspace: "w-1devstudio", system: null, design: "settings-page", session: "4f2a9c1e7b3d", paths } });

  it("is read by its session and slug, apart from a workspace design of the same slug", async () => {
    answers["design.comments"] = (p) => ("session" in (p as object) ? [pin(1, "In the session")] : [pin(1, "In the workspace")]);
    await loadComments("local", S, "settings-page");
    await loadComments("local", "w-1devstudio", "settings-page");
    expect(calls.filter((c) => c.method === "design.comments").map((c) => c.params)).toEqual([
      { session: "4f2a9c1e7b3d", slug: "settings-page" },
      { workspace: "w-1devstudio", slug: "settings-page" },
    ]);
    expect(commentsOf(useDesign.getState(), "local", S, "settings-page").map((p) => p.comment)).toEqual(["In the session"]);
    expect(commentsOf(useDesign.getState(), "local", "w-1devstudio", "settings-page").map((p) => p.comment)).toEqual(["In the workspace"]);
  });

  it("loads its pages, comments and snapshots again when its session's design.changed names them, never a workspace design's of the same slug", async () => {
    answers["design.check"] = () => [];
    answers["design.comments"] = () => [pin(1, "Collapse it")];
    answers["design.history"] = () => [];
    await loadComments("local", S, "settings-page");
    await loadHistory("local", S, "settings-page");
    calls.length = 0;
    sessionChanged(["pages/index.html", "comments.json", "history/2/snapshot.json"]);
    await settle();
    await settle();
    expect(pageRevOf(useDesign.getState(), "local", S, "settings-page", "index")).toBe(1);
    expect(pageRevOf(useDesign.getState(), "local", "w-1devstudio", "settings-page", "index")).toBe(0);
    expect(latestOf(useDesign.getState(), "local", S, "settings-page")).toEqual(["index"]);
    expect(calls.filter((c) => c.method === "design.comments" || c.method === "design.history").map((c) => [c.method, c.params])).toEqual([
      ["design.comments", { session: "4f2a9c1e7b3d", slug: "settings-page" }],
      ["design.history", { session: "4f2a9c1e7b3d", slug: "settings-page" }],
    ]);
  });

  it("loads every page of the design again when its pinned styles or assets change", async () => {
    answers["design.list"] = () => [design({ kind: "session", session: "4f2a9c1e7b3d", path: "/wt/settings-page/docs/design/settings-page", agent: 31 })];
    answers["design.check"] = () => [];
    await loadDesigns("local", "w-1devstudio");
    sessionChanged(["system/styles.css"]);
    sessionChanged(["assets/logo.svg"]);
    expect(["index", "git-a"].map((p) => pageRevOf(useDesign.getState(), "local", S, "settings-page", p))).toEqual([2, 2]);
  });

  it("looks for its built screenshots again when its session's design.changed names its built/ folder, and only then", async () => {
    answers["design.check"] = () => [];
    expect(builtRevOf(useDesign.getState(), "local", S, "settings-page")).toBe(0);
    sessionChanged(["built/index.png"]);
    expect(builtRevOf(useDesign.getState(), "local", S, "settings-page")).toBe(1);
    sessionChanged(["pages/index.html", "comments.json"]);
    expect(builtRevOf(useDesign.getState(), "local", S, "settings-page")).toBe(1);
    expect(builtRevOf(useDesign.getState(), "local", "w-1devstudio", "settings-page")).toBe(0);
  });

  it("is listed with its session's designs, never with Design mode's workspace designs", async () => {
    answers["design.list"] = () => [design(), design({ slug: "onboarding", name: "Onboarding", kind: "session", session: "4f2a9c1e7b3d", path: "/wt/s/docs/design/onboarding", agent: 31 })];
    await loadDesigns("local", "w-1devstudio");
    expect(designsOf(useDesign.getState(), "local", "w-1devstudio")?.map((d) => d.slug)).toEqual(["settings-page"]);
    expect(sessionDesignsOf(useDesign.getState(), "local", "4f2a9c1e7b3d").map((d) => d.slug)).toEqual(["onboarding"]);
    expect(sessionDesignsOf(useDesign.getState(), "local", "9c9c9c9c9c9c")).toEqual([]);
  });

  it("is checked by its session and slug", async () => {
    answers["design.check"] = () => [{ path: "pages/index.html", line: 3, kind: "missing_mid", message: "<p> has no data-mid" }];
    await checkDesign("local", S, "settings-page");
    expect(calls.filter((c) => c.method === "design.check").map((c) => c.params)).toEqual([{ design: { session: "4f2a9c1e7b3d", slug: "settings-page" } }]);
    expect(problemsOf(useDesign.getState(), "local", S, "settings-page").map((p) => p.line)).toEqual([3]);
    expect(problemsOf(useDesign.getState(), "local", "w-1devstudio", "settings-page")).toEqual([]);
  });
});

describe("a session's Design tab (X65)", () => {
  const listed = () => [
    design({ slug: "onboarding", name: "Onboarding", kind: "session", session: "4f2a9c1e7b3d", path: "/wt/s/docs/design/onboarding", agent: 31 }),
    design({ kind: "session", session: "4f2a9c1e7b3d", path: "/wt/s/docs/design/settings-page", agent: 31, system_updated: true }),
  ];

  it("shows the design picked, else the session's first", async () => {
    answers["design.list"] = listed;
    await loadDesigns("local", "w-1devstudio");
    expect(shownSessionDesign(useDesign.getState(), "local", "4f2a9c1e7b3d")?.slug).toBe("onboarding");
    showSessionDesign("local", "4f2a9c1e7b3d", "settings-page");
    expect(shownSessionDesign(useDesign.getState(), "local", "4f2a9c1e7b3d")?.slug).toBe("settings-page");
    // One that is gone shows the first again; a session without designs none.
    showSessionDesign("local", "4f2a9c1e7b3d", "billing");
    expect(shownSessionDesign(useDesign.getState(), "local", "4f2a9c1e7b3d")?.slug).toBe("onboarding");
    expect(shownSessionDesign(useDesign.getState(), "local", "9c9c9c9c9c9c")).toBeNull();
  });

  it("lists the designs again when a design system changes, so a session design says its system was synced since it pinned it", async () => {
    answers["design.list"] = listed;
    await loadDesigns("local", "w-1devstudio");
    answers["design.list"] = () => listed().map((d) => ({ ...d, system_updated: true }));
    changed("w-1devstudio", { system: "moonlet-desktop", paths: ["_ds_sync.json"] });
    await settle();
    await settle();
    expect(sessionDesignsOf(useDesign.getState(), "local", "4f2a9c1e7b3d").map((d) => !!d.system_updated)).toEqual([true, true]);
  });

  it("takes the Update bar off its own host's session design only, never one of the same session id and slug on another host", async () => {
    answers["design.list"] = listed;
    answers["design.system.update"] = () => ({ anchor: "9f86d081", cards: [] });
    await loadDesigns("local", "w-1devstudio");
    await loadDesigns("mac-2", "w-1devstudio");
    await updateSystem("local", { session: "4f2a9c1e7b3d" }, "settings-page");
    expect(sessionDesignsOf(useDesign.getState(), "local", "4f2a9c1e7b3d").map((d) => !!d.system_updated)).toEqual([false, false]);
    expect(sessionDesignsOf(useDesign.getState(), "mac-2", "4f2a9c1e7b3d").map((d) => !!d.system_updated)).toEqual([false, true]);
  });

  it("has its kit read again when its session's design.changed is under its own system/, as Update writes it, never for a page alone", () => {
    const S = { session: "4f2a9c1e7b3d" };
    const rev = (host: string, session: string) => kitRevOf(useDesign.getState(), host, { session }, "settings-page", "moonlet-desktop");
    const own = (paths: string[]) => events.emit({ host: "local", name: "design.changed", data: { workspace: "w-1devstudio", system: null, design: "settings-page", session: S.session, paths } });
    own(["pages/index.html"]);
    expect(rev("local", S.session)).toBe(0);
    own(["system/styles.css", "system/tokens/spacing.css"]);
    expect(rev("local", S.session)).toBe(1);
    // Another session's, another host's, and a workspace design of the same slug are left alone.
    expect(rev("local", "9c9c9c9c9c9c")).toBe(0);
    expect(rev("mac-2", S.session)).toBe(0);
    expect(kitRevOf(useDesign.getState(), "local", "w-1devstudio", "settings-page", "moonlet-desktop")).toBe(0);
  });

  it("updates a design's design system by its session and slug, and its bar goes at once", async () => {
    answers["design.list"] = listed;
    answers["design.system.update"] = () => ({ anchor: "9f86d081", cards: [{ path: "components/buttons/button/button.html", change: "changed" }] });
    await loadDesigns("local", "w-1devstudio");
    expect(await updateSystem("local", { session: "4f2a9c1e7b3d" }, "settings-page")).toEqual({ anchor: "9f86d081", cards: [{ path: "components/buttons/button/button.html", change: "changed" }] });
    expect(calls.filter((c) => c.method === "design.system.update").map((c) => c.params)).toEqual([{ session: "4f2a9c1e7b3d", slug: "settings-page" }]);
    expect(sessionDesignsOf(useDesign.getState(), "local", "4f2a9c1e7b3d").map((d) => [d.slug, !!d.system_updated])).toEqual([
      ["onboarding", false],
      ["settings-page", false],
    ]);
  });
});

describe("design.open of a design an agent made (X65)", () => {
  const toasts = () => useStore.getState().toasts.map((t) => [t.text, t.action?.label ?? null]);
  const sessions = [{ id: "4f2a9c1e7b3d", project_id: "p1", name: "settings-page", branch: "marcin/settings-page", base: "main", path: "/wt/s", agent: "claude", archived: false, created_at: 0, workspace_id: "w-1devstudio", terminals: [], layout: null }];
  const opened = (data: object) => events.emit({ host: "local", name: "design.open", data: { workspace: "w-1devstudio", name: "Settings page", ...data } });

  beforeEach(() => {
    answers["design.list"] = () => [design({ kind: "session", session: "4f2a9c1e7b3d", path: "/wt/s/docs/design/settings-page", agent: 31 })];
    answers["design.check"] = () => [];
    useStore.setState({ toasts: [], sessions: { local: sessions }, workspace: { host: "local", id: "w-1devstudio" }, mode: {}, rightTab: "files", rightOpen: false, selected: { host: "local", session: "4f2a9c1e7b3d" } });
  });

  it("opens the session's Design tab on design new --here while that session is shown", async () => {
    opened({ slug: "settings-page", session: "4f2a9c1e7b3d", kind: "session" });
    await settle();
    await settle();
    expect(useStore.getState()).toMatchObject({ rightTab: "design", rightOpen: true });
    expect(shownSessionDesign(useDesign.getState(), "local", "4f2a9c1e7b3d")?.slug).toBe("settings-page");
    expect(toasts()).toEqual([]);
  });

  it("marks the tab as opened by the app until its canvas takes that, so its keys work at once", async () => {
    opened({ slug: "settings-page", session: "4f2a9c1e7b3d", kind: "session" });
    await settle();
    expect(justOpened(useDesign.getState(), "local", "4f2a9c1e7b3d")).toBe(true);
    expect(justOpened(useDesign.getState(), "mac-2", "4f2a9c1e7b3d")).toBe(false);
    tookOpened("local", "4f2a9c1e7b3d");
    expect(justOpened(useDesign.getState(), "local", "4f2a9c1e7b3d")).toBe(false);
  });

  it("marks the tab as entered when the user picks it, opening it or coming back to it, so its keys work at once as when the app opens it", () => {
    pickDesignTab("local", "4f2a9c1e7b3d");
    expect(useStore.getState().rightTab).toBe("design");
    expect(justOpened(useDesign.getState(), "local", "4f2a9c1e7b3d")).toBe(true);
    expect(justOpened(useDesign.getState(), "mac-2", "4f2a9c1e7b3d")).toBe(false);
    tookOpened("local", "4f2a9c1e7b3d");
    // Away to Files and back: picked again, its keys work again.
    useStore.setState({ rightTab: "files" });
    pickDesignTab("local", "4f2a9c1e7b3d");
    expect(useStore.getState().rightTab).toBe("design");
    expect(justOpened(useDesign.getState(), "local", "4f2a9c1e7b3d")).toBe(true);
  });

  it("offers a session design in a toast while another session is shown, and Open shows its session's Design tab", async () => {
    useStore.setState({ selected: { host: "local", session: "9c9c9c9c9c9c" } });
    opened({ slug: "settings-page", session: "4f2a9c1e7b3d", kind: "session" });
    expect(toasts()).toEqual([["settings-page started the design Settings page", "Open"]]);
    expect(useStore.getState().rightTab).toBe("files");
    useStore.getState().toasts[0].action?.run();
    await settle();
    await settle();
    expect(useStore.getState()).toMatchObject({ selected: { host: "local", session: "4f2a9c1e7b3d" }, rightTab: "design", rightOpen: true });
  });

  it("is not unseen when an agent outside any session started it, as only /moonlet-design new from a session marks the Design button", async () => {
    opened({ slug: "onboarding", name: "Onboarding", spawned_by: 4 });
    expect(toasts()).toEqual([["An agent started the design Onboarding", "Open"]]);
    expect(unseenOf(useDesign.getState(), "local", "w-1devstudio")).toBe(0);
  });

  it("is unseen from the toast of /moonlet-design new until its design screen shows it, for the Design button's dot", async () => {
    opened({ slug: "onboarding", name: "Onboarding", spawned_by: 4, session: "4f2a9c1e7b3d" });
    expect(toasts()).toEqual([["settings-page started the design Onboarding", "Open"]]);
    expect(unseenOf(useDesign.getState(), "local", "w-1devstudio")).toBe(1);
    expect(unseenOf(useDesign.getState(), "local", "w-acme")).toBe(0);
    showDesign("local", "w-1devstudio", "onboarding");
    expect(unseenOf(useDesign.getState(), "local", "w-1devstudio")).toBe(0);
  });

  it("is no longer unseen once a listing of its workspace drops it, removed before anyone saw it, so the Design button's dot goes, while another workspace's stays", async () => {
    const onboarding = design({ slug: "onboarding", name: "Onboarding" });
    let removed = false;
    answers["design.list"] = (p) => ((p as { workspace: string }).workspace === "w-acme" || !removed ? [onboarding] : []);
    opened({ slug: "onboarding", name: "Onboarding", spawned_by: 4, session: "4f2a9c1e7b3d" });
    events.emit({ host: "local", name: "design.open", data: { workspace: "w-acme", slug: "onboarding", name: "Onboarding", spawned_by: 4, session: "4f2a9c1e7b3d" } });
    await settle();
    await settle();
    expect(unseenOf(useDesign.getState(), "local", "w-1devstudio")).toBe(1);
    removed = true;
    await loadDesigns("local", "w-1devstudio", true);
    expect(unseenOf(useDesign.getState(), "local", "w-1devstudio")).toBe(0);
    expect(unseenOf(useDesign.getState(), "local", "w-acme")).toBe(1);
    // Made again under the same slug, it is no longer the one an agent started from the session.
    removed = false;
    await loadDesigns("local", "w-1devstudio", true);
    expect(unseenOf(useDesign.getState(), "local", "w-1devstudio")).toBe(0);
  });
});

describe("shared designs (X95)", () => {
  beforeEach(() => {
    answers["design.check"] = () => [];
  });

  it("Share with every workspace moves the design into the library and shows it there", async () => {
    answers["design.share"] = () => "pricing";
    answers["design.list"] = (p) => ((p as { workspace: string }).workspace === "library" ? [design({ slug: "pricing", name: "Pricing" })] : []);
    await shareDesign("local", "w-1devstudio", "pricing");
    expect(calls.find((c) => c.method === "design.share")?.params).toEqual({ workspace: "w-1devstudio", slug: "pricing" });
    expect(shownDesign(useDesign.getState(), "local", "w-1devstudio")?.name).toBe("Pricing");
    expect(shownDesignPlace(useDesign.getState(), "local", "w-1devstudio")).toBe("library");
    expect(designsOf(useDesign.getState(), "local", "w-1devstudio")).toEqual([]);
  });

  it("Stop sharing moves it into the workspace it is viewed from, and shows it there", async () => {
    answers["design.unshare"] = () => "pricing-2";
    answers["design.list"] = (p) => ((p as { workspace: string }).workspace === "w-site" ? [design({ slug: "pricing-2", name: "Pricing 2" })] : []);
    await unshareDesign("local", "w-site", "pricing");
    expect(calls.find((c) => c.method === "design.unshare")?.params).toEqual({ workspace: "library", slug: "pricing", into: "w-site" });
    expect(shownDesign(useDesign.getState(), "local", "w-site")?.name).toBe("Pricing 2");
    expect(shownDesignPlace(useDesign.getState(), "local", "w-site")).toBe("w-site");
  });

  it("starts no agent at the old place while a design is shared or unshared, and one when it is back", async () => {
    const starts = () => calls.filter((c) => c.method === "design.agent.start").map((c) => c.params);
    const fresh = design({ slug: "back-and-forth", agent: null });
    answers["design.list"] = () => [];
    answers["design.agent.start"] = () => ({ ...fresh, agent: 12, started: true });
    // Moving it stops its chat first, its screen still open.
    answers["design.share"] = async () => (await openDesignAgent("local", "w-1devstudio", fresh, null), "back-and-forth");
    answers["design.unshare"] = async () => (await openDesignAgent("local", "library", fresh, null), "back-and-forth");
    await shareDesign("local", "w-1devstudio", "back-and-forth");
    await unshareDesign("local", "w-1devstudio", "back-and-forth");
    expect(starts()).toEqual([]);
    await openDesignAgent("local", "w-1devstudio", fresh, null);
    await shareDesign("local", "w-1devstudio", "back-and-forth");
    await unshareDesign("local", "w-1devstudio", "back-and-forth");
    await openDesignAgent("local", "w-1devstudio", fresh, null);
    expect(starts()).toEqual([
      { workspace: "w-1devstudio", slug: "back-and-forth", mode: "manual" },
      { workspace: "w-1devstudio", slug: "back-and-forth", mode: "manual" },
    ]);
  });

  it("Move to workspace makes a session design a workspace design and shows it", async () => {
    answers["design.adopt"] = () => "settings-page";
    answers["design.list"] = () => [design({ slug: "settings-page", name: "Settings page" })];
    await moveToWorkspace("local", "local", "w-1devstudio", "s7", "settings-page");
    expect(calls.find((c) => c.method === "design.adopt")?.params).toEqual({ session: "s7", slug: "settings-page", mode: "manual" });
    expect(shownDesign(useDesign.getState(), "local", "w-1devstudio")?.name).toBe("Settings page");
    expect(shownDesignPlace(useDesign.getState(), "local", "w-1devstudio")).toBe("w-1devstudio");
  });

  it("Move to workspace of a session on another member moves it there and leaves the design shown here as it was", async () => {
    answers["design.adopt"] = () => "settings-page";
    answers["design.list"] = () => [design({ slug: "settings-page", name: "Settings page" })];
    await moveToWorkspace("studio-mini", "local", "w-1devstudio", "s7", "settings-page");
    expect(calls.find((c) => c.method === "design.adopt")).toEqual(expect.objectContaining({ host: "studio-mini", params: { session: "s7", slug: "settings-page", mode: "manual" } }));
    expect(designsOf(useDesign.getState(), "studio-mini", "w-1devstudio")?.map((d) => d.name)).toEqual(["Settings page"]);
    expect(shownDesign(useDesign.getState(), "local", "w-1devstudio")).toBeNull();
  });

  it("opens a shared design in the workspace shown, never in a workspace named library", async () => {
    const host = { id: "local", label: "This Mac", remote: false, status: "connected" as const, message: null, daemon_version: null, hostname: null, home: null };
    useStore.setState({
      hosts: { local: host },
      workspaces: { local: [{ id: "w-1devstudio", name: "1devstudio", color: "clay" as const, section_ids: [], created_at: 0 }] },
      workspace: { host: "local", id: "w-1devstudio" },
      mode: {},
    });
    answers["design.list"] = (p) => ((p as { workspace: string }).workspace === "library" ? [design({ slug: "pricing", name: "Pricing" })] : []);
    await openDesign("local", "library", "pricing");
    expect(useStore.getState().workspace?.id).toBe("w-1devstudio");
    expect(modeOf(useStore.getState())).toBe("design");
    expect(shownDesign(useDesign.getState(), "local", "w-1devstudio")?.name).toBe("Pricing");
    expect(shownDesignPlace(useDesign.getState(), "local", "w-1devstudio")).toBe("library");
  });

  it("a workspace's own designs leave out the shared ones, which the library lists", async () => {
    answers["design.list"] = (p) =>
      (p as { workspace: string }).workspace === "library"
        ? [design({ slug: "onboarding", name: "Onboarding" })]
        : [design({ slug: "pricing", name: "Pricing" }), design({ slug: "onboarding", name: "Onboarding", shared: true })];
    await loadDesigns("local", "w-1devstudio");
    await loadDesigns("local", "library");
    expect(designsOf(useDesign.getState(), "local", "w-1devstudio")?.map((d) => d.slug)).toEqual(["pricing"]);
    expect(designsOf(useDesign.getState(), "local", "library")?.map((d) => d.slug)).toEqual(["onboarding"]);
  });
});
