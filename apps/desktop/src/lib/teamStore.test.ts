import { describe, expect, it, vi } from "vitest";
import { rpc } from "./daemon";
import { errorToast, toast } from "./store";
import { confirmHome, letGo, loadTeam, openOverview, panelTab, readMemory, rememberTab, openTeammate, openWiki, runHere, saveMemory, startTeam, teamOf, teamPageShown, useTeam } from "./teamStore";

/** What the daemon answers, by method. */
const answers = vi.hoisted(() => ({}) as Record<string, () => unknown>);

vi.mock("./daemon", () => ({
  rpc: vi.fn((_host: string, method: string) => {
    const answer = answers[method];
    return answer ? Promise.resolve().then(answer) : Promise.reject(new Error(`no ${method}`));
  }),
  onDaemonEvent: () => Promise.resolve(() => {}),
  // The window's host-status event went by before anything here listened.
  onHostStatus: () => Promise.resolve(() => {}),
}));
/** The app's hosts as the store holds them, which tests change. */
const app = vi.hoisted(() => ({
  hosts: {} as Record<string, { id: string; status: string }>,
  listeners: [] as ((s: unknown, p: unknown) => void)[],
}));
vi.mock("./store", () => ({
  toast: vi.fn(),
  errorToast: vi.fn(),
  useStore: {
    getState: () => ({ hosts: app.hosts }),
    // Opening a team page also closes History and Artifacts there.
    setState: vi.fn(),
    subscribe: (cb: (s: unknown, p: unknown) => void) => {
      app.listeners.push(cb);
      return () => {};
    },
  },
}));

const settle = () => new Promise((r) => setTimeout(r, 0));
/** The store's hosts change to `hosts`, as its host-status handler sets them. */
async function hostsBecome(hosts: typeof app.hosts) {
  const prev = { hosts: app.hosts };
  app.hosts = hosts;
  for (const f of app.listeners) f({ hosts: app.hosts }, prev);
  await settle();
}

describe("the teammates the app keeps (X127)", () => {
  it("loads a host's team when the host list arrives after the team started", async () => {
    answers["team.list"] = () => [{ id: "4dd6fbb267eb", workspace: "d9a5ed8a3914", name: "Marvin", role: "CTO" }];
    startTeam();
    await settle();
    // The store lists this Mac, already connected, only now.
    await hostsBecome({ local: { id: "local", status: "connected" } });
    expect(teamOf(useTeam.getState(), "local").map((t) => t.name)).toEqual(["Marvin"]);
  });

  it("loads the team again when a host connects again", async () => {
    await hostsBecome({ local: { id: "local", status: "disconnected" } });
    answers["team.list"] = () => [
      { id: "4dd6fbb267eb", workspace: "d9a5ed8a3914", name: "Marvin", role: "CTO" },
      { id: "21fa5fd9a292", workspace: "d9a5ed8a3914", name: "Watson", role: "Research Partner" },
    ];
    await hostsBecome({ local: { id: "local", status: "connected" } });
    expect(teamOf(useTeam.getState(), "local").map((t) => t.name)).toEqual(["Marvin", "Watson"]);
  });
});

describe("teamPageShown", () => {
  it("is true while a teammate's page, the team overview or the team wiki fills the main area, so no session row is marked", () => {
    useTeam.setState({ open: null, overview: null, wiki: null });
    expect(teamPageShown(useTeam.getState())).toBe(false);
    openTeammate("local", "t1");
    expect(teamPageShown(useTeam.getState())).toBe(true);
    openOverview("local", "w1");
    expect(teamPageShown(useTeam.getState())).toBe(true);
    openWiki("local", "w1");
    expect(teamPageShown(useTeam.getState())).toBe(true);
    useTeam.setState({ open: null, overview: null, wiki: null });
  });
});

describe("openWiki", () => {
  it("opens a host's wiki on a page when asked to, and the next time without one", () => {
    openWiki("mini", "w1", { page: "team/naming.md" });
    expect(useTeam.getState().wiki).toEqual({ host: "mini", workspace: "w1", page: "team/naming.md" });
    openWiki("local", "w1");
    expect(useTeam.getState().wiki).toEqual({ host: "local", workspace: "w1" });
    useTeam.setState({ wiki: null });
  });
});

describe("the tab a teammate's page opens on (1DE-70)", () => {
  const all = ["Work", "Routines", "Memory", "Profile"];

  it("opens on Work for a teammate never left on another tab", () => {
    expect(panelTab(useTeam.getState(), "c8e2f71d05a6", all)).toBe("Work");
  });

  it("opens each teammate on the tab it was left on, every time it is opened again", () => {
    rememberTab("4dd6fbb267eb", "Routines");
    rememberTab("21fa5fd9a292", "Memory");
    openOverview("local", "d9a5ed8a3914");
    openTeammate("local", "4dd6fbb267eb");
    expect(panelTab(useTeam.getState(), "4dd6fbb267eb", all)).toBe("Routines");
    expect(panelTab(useTeam.getState(), "21fa5fd9a292", all)).toBe("Memory");
    openTeammate("local", "21fa5fd9a292");
    openTeammate("local", "4dd6fbb267eb");
    expect(panelTab(useTeam.getState(), "4dd6fbb267eb", all)).toBe("Routines");
  });

  it("opens on the tab it was left on for the wiki, and on it again after another visit", () => {
    rememberTab("9c1e0b7a44d2", "Memory");
    openWiki("local", "d9a5ed8a3914");
    openTeammate("local", "9c1e0b7a44d2");
    expect(panelTab(useTeam.getState(), "9c1e0b7a44d2", all)).toBe("Memory");
    openOverview("local", "d9a5ed8a3914");
    openTeammate("local", "9c1e0b7a44d2");
    expect(panelTab(useTeam.getState(), "9c1e0b7a44d2", all)).toBe("Memory");
  });

  it("opens on Work when the tab it was left on is not shown for the teammate", () => {
    rememberTab("5a0f3e2c91b8", "Profile");
    expect(panelTab(useTeam.getState(), "5a0f3e2c91b8", ["Work", "Routines", "Memory"])).toBe("Work");
  });

  it("forgets the tab of a teammate let go", async () => {
    answers["team.let_go"] = () => null;
    rememberTab("b3d9a61f0c27", "Routines");
    await letGo("local", { id: "b3d9a61f0c27", workspace: "d9a5ed8a3914", name: "Ada", role: "Reviewer" } as Parameters<typeof letGo>[1]);
    expect(panelTab(useTeam.getState(), "b3d9a61f0c27", all)).toBe("Work");
  });

  it("forgets the tab of a teammate missing from its host's new team list, let go on another Mac or by an agent", async () => {
    answers["team.list"] = () => [
      { id: "e1c07a5b3f90", workspace: "d9a5ed8a3914", name: "Iris", role: "CTO" },
      { id: "f26b8d4e1a73", workspace: "d9a5ed8a3914", name: "Theo", role: "QA" },
    ];
    await loadTeam("studio");
    rememberTab("e1c07a5b3f90", "Memory");
    rememberTab("f26b8d4e1a73", "Routines");
    answers["team.list"] = () => [{ id: "e1c07a5b3f90", workspace: "d9a5ed8a3914", name: "Iris", role: "CTO" }];
    await loadTeam("studio");
    expect(panelTab(useTeam.getState(), "f26b8d4e1a73", all)).toBe("Work");
    expect(panelTab(useTeam.getState(), "e1c07a5b3f90", all)).toBe("Memory");
  });

  it("keeps the tab of a teammate one host stops listing while another host still lists it, as after a move", async () => {
    answers["team.list"] = () => [{ id: "3f8a1c6d9e02", workspace: "d9a5ed8a3914", name: "Kai", role: "CTO" }];
    await loadTeam("studio-a");
    await loadTeam("studio-b");
    rememberTab("3f8a1c6d9e02", "Memory");
    answers["team.list"] = () => [{ id: "8b2e4f0a6c13", workspace: "d9a5ed8a3914", name: "Lea", role: "QA" }];
    await loadTeam("studio-a");
    expect(panelTab(useTeam.getState(), "3f8a1c6d9e02", all)).toBe("Memory");
  });

  it("keeps every tab while a host's team list comes back empty or fails, as when its daemon reconnects", async () => {
    answers["team.list"] = () => [{ id: "0a9d5c2e7b14", workspace: "d9a5ed8a3914", name: "Juno", role: "Designer" }];
    await loadTeam("laptop");
    rememberTab("0a9d5c2e7b14", "Profile");
    answers["team.list"] = () => [];
    await loadTeam("laptop");
    expect(panelTab(useTeam.getState(), "0a9d5c2e7b14", all)).toBe("Profile");
    answers["team.list"] = () => Promise.reject(new Error("daemon not connected"));
    await loadTeam("laptop");
    expect(panelTab(useTeam.getState(), "0a9d5c2e7b14", all)).toBe("Profile");
    answers["team.list"] = () => [{ id: "0a9d5c2e7b14", workspace: "d9a5ed8a3914", name: "Juno", role: "Designer" }];
    await loadTeam("laptop");
    expect(panelTab(useTeam.getState(), "0a9d5c2e7b14", all)).toBe("Profile");
  });
});

describe("readMemory (X133)", () => {
  it("answers the text of a file that was read, an empty one too", async () => {
    answers["team.memory_read"] = () => ({ text: "Likes short PRs.\n" });
    expect(await readMemory("local", "4dd6fbb267eb", "MEMORY.md")).toEqual({ state: "read", text: "Likes short PRs.\n" });
    answers["team.memory_read"] = () => ({ text: "" });
    expect(await readMemory("local", "4dd6fbb267eb", "MEMORY.md")).toEqual({ state: "read", text: "" });
  });

  it("answers failed, with the daemon's error, when the file could not be read", async () => {
    answers["team.memory_read"] = () => {
      throw new Error("no memory file MEMORY.md");
    };
    expect(await readMemory("local", "4dd6fbb267eb", "MEMORY.md")).toEqual({ state: "failed", error: "no memory file MEMORY.md" });
  });
});

describe("saveMemory (X133)", () => {
  it("sends the text the editor started from, and answers saved", async () => {
    answers["team.memory_write"] = () => ({ files: [], logs: [], notes: [], nights: [] });
    expect(await saveMemory("local", "4dd6fbb267eb", "MEMORY.md", "Mine.\n", "A\n")).toBe("saved");
    expect(vi.mocked(rpc)).toHaveBeenLastCalledWith("local", "team.memory_write", { id: "4dd6fbb267eb", path: "MEMORY.md", text: "Mine.\n", base: "A\n" });
  });

  it("answers stale, with no error toast, when the file changed since it was read", async () => {
    vi.mocked(errorToast).mockClear();
    answers["team.memory_write"] = () => {
      throw Object.assign(new Error("MEMORY.md changed since it was read"), { code: "stale" });
    };
    expect(await saveMemory("local", "4dd6fbb267eb", "MEMORY.md", "Mine.\n", "A\n")).toBe("stale");
    expect(errorToast).not.toHaveBeenCalled();
  });

  it("answers failed, with an error toast, when the save failed otherwise", async () => {
    vi.mocked(errorToast).mockClear();
    answers["team.memory_write"] = () => {
      throw Object.assign(new Error("2501 characters; 2500 at most"), { code: "failed" });
    };
    expect(await saveMemory("local", "4dd6fbb267eb", "MEMORY.md", "Mine.\n", "A\n")).toBe("failed");
    expect(errorToast).toHaveBeenCalledTimes(1);
  });
});

describe("Run here (X127)", () => {
  const card = { epoch: 0, access: { mode: "manual", chat_mode: "manual", project_ids: ["p1"], all_projects: false, connectors: ["linear"], max_sessions: null, spend_per_day: null } };
  const mira = { id: "t1", name: "Mira" };
  const sent = (method: string) => vi.mocked(rpc).mock.calls.filter((c) => c[1] === method).map((c) => [c[0], c[2]]);

  it("asks the central host for the home, then confirms its number here with the access the card showed", async () => {
    vi.mocked(rpc).mockClear();
    let listed = 0;
    answers["link.get"] = () => ({ worker: { id: "w-air" } });
    answers["team.move_home"] = () => ({ teammate: { id: "t1", home_epoch: 3 } });
    // This Mac hears of its new home a moment later.
    answers["team.list"] = () => [{ id: "t1", name: "Mira", home_epoch: listed++ === 0 ? 0 : 3 }];
    answers["team.confirm_home"] = () => ({});
    await runHere("local", "mini", mira, card, 1);
    expect(sent("team.move_home")).toEqual([["mini", { teammate: "t1", to: "w-air", epoch: 0 }]]);
    expect(sent("team.confirm_home")).toEqual([["local", { id: "t1", epoch: 3, access: card.access }]]);
  });

  it("confirms nothing when the central host gave the home to another Mac first, and says so", async () => {
    vi.mocked(rpc).mockClear();
    answers["team.move_home"] = () => Promise.reject({ code: "invalid", message: "Mira is already given to MacBook" });
    await runHere("local", "mini", mira, card, 1);
    expect(sent("team.confirm_home")).toEqual([]);
    expect(toast).toHaveBeenLastCalledWith("Mira did not move: Mira is already given to MacBook", "error");
  });

  it("says so when what it may reach changed since the card was shown", async () => {
    const stale = { code: "stale", message: "Mira's home changed meanwhile" };
    answers["team.confirm_home"] = () => Promise.reject(stale);
    await confirmHome("local", mira, card);
    expect(errorToast).toHaveBeenLastCalledWith(stale);
  });
});
