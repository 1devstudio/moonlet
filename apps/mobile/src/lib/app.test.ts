import { describe, expect, it, vi } from "vitest";

// The daemon's replies: each `account.get` waits until the test lets it
// answer; `exec.setups` too while `holdSetups` is on.
const accounts: ((account: string) => void)[] = [];
const setups: ((list: unknown[]) => void)[] = [];
let holdSetups = false;
/** What `session.list` answers. */
let sessionList: unknown[] = [];
/** While on, a copy host's `terminal.list` waits until the test lets it answer. */
let holdCopy = false;
const copyReplies: ((list: unknown[]) => void)[] = [];
vi.mock("@desktop/lib/daemon", async (real) => ({
  ...(await real<typeof import("@desktop/lib/daemon")>()),
  rpc: (host: string, method: string) => {
    if (holdCopy && host.includes("#copy:") && method === "terminal.list") return new Promise((resolve) => copyReplies.push(resolve));
    if (method === "account.get") return new Promise((resolve) => accounts.push((account) => resolve({ account, central: null })));
    if (method === "exec.setups" && holdSetups) return new Promise((resolve) => setups.push(resolve));
    if (method === "session.list") return Promise.resolve(sessionList);
    return Promise.resolve(method === "git.settings" ? null : []);
  },
}));

const { TABS, backFromSession, dropSetup, loadHost, openFromChannel, refreshSetups, showScreen, useApp } = await import("./app");

describe("loadHost (X68)", () => {
  it("keeps the newer load's account when an older load answers last", async () => {
    const older = loadHost("mac");
    const newer = loadHost("mac");
    await vi.waitFor(() => expect(accounts).toHaveLength(2));
    accounts[1]("w-mini");
    await newer;
    accounts[0]("mac");
    await older;
    expect(useApp.getState().data.mac.account).toBe("w-mini");
  });
});

describe("refreshSetups (X62)", () => {
  it("does not bring back a setup answered while the list was read", async () => {
    const ask = { copy: "r1", host: "studio-mini", project: "shop", command: "make deps" };
    holdSetups = true;
    const reading = refreshSetups("mini");
    await vi.waitFor(() => expect(setups).toHaveLength(1));
    dropSetup("mini", "r1");
    setups[0]([ask]);
    await reading;
    expect(useApp.getState().data.mini.setups).toEqual([]);
  });
});

describe("a task's Back (X76)", () => {
  it("goes back to the tab under the task", async () => {
    const { showScreen, taskBack, useApp } = await import("./app");
    showScreen({ kind: "task", board: "mac/personal/web", task: "jira:acme WEB-271" });
    taskBack();
    expect(useApp.getState().screen).toBeNull();
  });
});

describe("a session open on the phone as its owner changes (X73)", () => {
  const fixCart = (owner?: unknown) => ({ id: "5e7f9a1b3c5d", project_id: "p1", name: "fix-cart", branch: "moonlet/fix-cart", base: "", path: "/Users/alex/shop/fix-cart", agent: null, archived: false, created_at: 1790000000002, terminals: [], layout: null, owner });
  const load = async (host: string) => {
    holdSetups = false;
    const before = accounts.length;
    const done = loadHost(host);
    await vi.waitFor(() => expect(accounts.length).toBeGreaterThan(before));
    accounts[accounts.length - 1]("acct-alex");
    await done;
  };

  it("keeps showing it from the central host once it was handed over there, and from its Mac once brought back", async () => {
    const { showScreen } = await import("./app");
    sessionList = [fixCart({ worker: "w-book", name: "MacBook", reachable: false, unreachable_since: 1790000000000 })];
    await load("studio");
    showScreen({ kind: "session", host: "studio#copy:5e7f9a1b3c5d", id: "5e7f9a1b3c5d", tab: "chat" });
    // The MacBook handed it over as it slept: studio-mini runs it now.
    sessionList = [fixCart()];
    await load("studio");
    await vi.waitFor(() => expect(useApp.getState().screen).toEqual({ kind: "session", host: "studio", id: "5e7f9a1b3c5d", tab: "chat" }));
    // Typing on the MacBook brought it back.
    sessionList = [fixCart({ worker: "w-book", name: "MacBook", reachable: true })];
    await load("studio");
    await vi.waitFor(() => expect(useApp.getState().screen).toEqual({ kind: "session", host: "studio#copy:5e7f9a1b3c5d", id: "5e7f9a1b3c5d", tab: "chat" }));
    expect(useApp.getState().data["studio#copy:5e7f9a1b3c5d"].sessions[0].owner).toEqual({ worker: "w-book", name: "MacBook", reachable: true });
  });

  it("keeps a diff of the session open, from the central host once it was handed over there", async () => {
    const { showScreen } = await import("./app");
    sessionList = [fixCart({ worker: "w-book", name: "MacBook", reachable: false, unreachable_since: 1790000000000 })];
    await load("studio");
    showScreen({ kind: "diff", host: "studio#copy:5e7f9a1b3c5d", id: "5e7f9a1b3c5d", path: "src/cart.ts", against: "base" });
    sessionList = [fixCart()];
    await load("studio");
    await vi.waitFor(() => expect(useApp.getState().screen).toEqual({ kind: "diff", host: "studio", id: "5e7f9a1b3c5d", path: "src/cart.ts", against: "base" }));
  });

  it("stays on the central host when it took the session back while the copy host was still loading", async () => {
    const { showScreen } = await import("./app");
    sessionList = [fixCart()];
    await load("studio");
    showScreen({ kind: "session", host: "studio", id: "5e7f9a1b3c5d", tab: "chat" });
    // Brought back to the MacBook: the copy host's terminals are slow to come.
    holdCopy = true;
    sessionList = [fixCart({ worker: "w-book", name: "MacBook", reachable: true })];
    await load("studio");
    await vi.waitFor(() => expect(copyReplies.length).toBeGreaterThan(0));
    // The MacBook slept again at once and handed it back to studio-mini.
    sessionList = [fixCart()];
    await load("studio");
    holdCopy = false;
    for (const reply of copyReplies.splice(0)) reply([]);
    await new Promise((r) => setTimeout(r, 50));
    expect(useApp.getState().screen).toEqual({ kind: "session", host: "studio", id: "5e7f9a1b3c5d", tab: "chat" });
  });
});

describe("the tab bar", () => {
  it("puts New in the middle of the five tabs", () => {
    expect(TABS).toEqual(["inbox", "sessions", "new", "tasks", "hosts"]);
  });
});

describe("newSessionIn (X118)", () => {
  it("opens New session for a project, from its + in Sessions", async () => {
    const { newSessionIn } = await import("./app");
    useApp.setState({ tab: "sessions", screen: { kind: "session", host: "mac", id: "x", tab: "chat" } });
    newSessionIn("mac", "storefront");
    expect(useApp.getState()).toMatchObject({ tab: "new", screen: null, newFrom: null, newIn: { host: "mac", project: "storefront" } });
  });
});

describe("a started session's Back (X40)", () => {
  it("goes to Sessions, to be scrolled to the new session, not back to the New session form", async () => {
    const { openStarted, showScreen } = await import("./app");
    useApp.setState({ tab: "new", screen: null, scrollTo: null });
    openStarted("mac", "s-42");
    expect(useApp.getState()).toMatchObject({ tab: "sessions", screen: { kind: "session", host: "mac", id: "s-42", tab: "chat" } });
    showScreen(null);
    expect(useApp.getState()).toMatchObject({ tab: "sessions", screen: null, scrollTo: { host: "mac", id: "s-42" } });
  });

  it("scrolls to nothing once another tab is shown", async () => {
    const { openStarted, showScreen, showTab } = await import("./app");
    openStarted("mac", "s-42");
    showScreen(null);
    showTab("inbox");
    expect(useApp.getState().scrollTo).toBeNull();
  });
});

describe("takeScroll (X40)", () => {
  it("scrolls to the session Back came from once, and to no other", async () => {
    const { openStarted, showScreen, takeScroll } = await import("./app");
    openStarted("mac", "s-42");
    showScreen(null);
    expect(takeScroll("mac", "s-7")).toBe(false);
    expect(takeScroll("mini", "s-42")).toBe(false);
    expect(takeScroll("mac", "s-42")).toBe(true);
    expect(takeScroll("mac", "s-42")).toBe(false);
  });
});

describe("a session opened from a channel (X147)", () => {
  it("goes Back to that channel; one opened from the list goes back to the list", () => {
    const channel = { kind: "channel" as const, host: "mac", id: "c1" };
    openFromChannel("mac", "s1", channel);
    showScreen({ kind: "session", host: "mac", id: "s1", tab: "changes" });
    backFromSession("mac", "s1");
    expect(useApp.getState().screen).toEqual(channel);
    openFromChannel("mac", "s1", channel);
    showScreen(null);
    showScreen({ kind: "session", host: "mac", id: "s1", tab: "chat" });
    backFromSession("mac", "s1");
    expect(useApp.getState().screen).toBeNull();
  });

  it("goes Back to that channel after another Mac took the session over", async () => {
    const session = { id: "5e7f9a1b3c5d", project_id: "p1", name: "fix-cart", branch: "moonlet/fix-cart", base: "", path: "/Users/alex/shop/fix-cart", agent: null, archived: false, created_at: 1790000000002, terminals: [], layout: null };
    const load = async () => {
      const before = accounts.length;
      const done = loadHost("studio");
      await vi.waitFor(() => expect(accounts.length).toBeGreaterThan(before));
      accounts[accounts.length - 1]("acct-alex");
      await done;
    };
    const channel = { kind: "channel" as const, host: "studio", id: "c1" };
    sessionList = [session];
    await load();
    openFromChannel("studio", session.id, channel);
    sessionList = [{ ...session, owner: { worker: "w-book", name: "MacBook", reachable: true } }];
    await load();
    await vi.waitFor(() => expect(useApp.getState().screen).toMatchObject({ kind: "session", host: "studio#copy:5e7f9a1b3c5d" }));
    backFromSession("studio#copy:5e7f9a1b3c5d", session.id);
    expect(useApp.getState().screen).toEqual(channel);
  });
});
