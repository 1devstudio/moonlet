import { describe, expect, it, vi } from "vitest";
import { openOverview, readMemory, openTeammate, openWiki, startTeam, teamOf, teamPageShown, useTeam } from "./teamStore";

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
