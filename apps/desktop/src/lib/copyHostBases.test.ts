import { beforeAll, beforeEach, describe, expect, it, vi } from "vitest";
import type { BaseStatus, HostInfo, Project, PullRequest, Session } from "./protocol";
import { pullBase, recordPr, startStore, useStore } from "./store";

// A central host's app shows each session another member runs under a copy
// host, `local#copy:<session>` (X88). Base branches belong to the hosts that
// have the projects: a call to a copy host goes to the member as
// `session.forward`, which runs it in that session's worktree on its own
// branch, so every base fetch there became a `git fetch` of the session's
// branch over ssh, for every project of every copy.

const daemon = vi.hoisted(() => ({ rpc: vi.fn() }));
vi.mock("./daemon", async (original) => {
  const real = await original<typeof import("./daemon")>();
  return {
    ...real,
    rpc: daemon.rpc,
    onDaemonEvent: () => Promise.resolve(() => {}),
    onHostStatus: () => Promise.resolve(() => {}),
    hostsApi: { ...real.hostsApi, list: () => Promise.resolve([]), appInfo: () => Promise.resolve({ version: "0.0.0" }) },
  };
});
vi.mock("@tauri-apps/api/window", () => ({ getCurrentWindow: () => ({ setBadgeCount: () => Promise.resolve() }) }));

const COPY = "local#copy:9d8f65b8b95a";
const ledger: Project = { id: "p1", name: "ledger", path: "/Users/me/ledger", base_branch: "main", identity: { origin: "github.com/acme/ledger", root: "4b825dc642cb6eb9a060e54bf8d69288fbee4904" } };
const status: BaseStatus = { branch: "main", upstream: "origin/main", ahead: 0, behind: 0, commits: [], checkout: null, fetch_error: null };
const local: HostInfo = { id: "local", label: "This Mac", remote: false, status: "connected", message: null, daemon_version: null, hostname: null, home: null };

/** The hosts `git.base_status` was sent to, with `fetch` or without. */
const asked: string[] = [];

beforeAll(async () => {
  vi.useFakeTimers({ toFake: ["setInterval", "Date"] });
  await startStore();
});

beforeEach(() => {
  asked.length = 0;
  daemon.rpc.mockReset();
  daemon.rpc.mockImplementation(async (host: string, method: string) => {
    if (method === "git.base_status" || method === "git.pull_base") asked.push(`${host} ${method}`);
    return method === "git.base_status" ? status : null;
  });
});

describe("a central host's copies of other members' sessions", () => {
  it("never fetch base branches on the five-minute timer", async () => {
    useStore.setState({ base: {}, gitSettings: {}, hosts: { local }, projects: { local: [ledger], [COPY]: [ledger] } });
    await vi.advanceTimersByTimeAsync(30_000);
    await vi.waitFor(() => expect(asked).toContain("local git.base_status"));
    expect(asked).toEqual(["local git.base_status"]);
  });

  it("do not fetch when a copied session's PR merges", async () => {
    const session = { id: "9d8f65b8b95a", project_id: "p1", path: "/Users/me/.moonlet/worktrees/ledger/fix", branch: "moonlet/fix" } as Session;
    const pr = (state: string) => ({ number: 21, state }) as PullRequest;
    useStore.setState({ base: {}, gitSettings: {}, hosts: { local }, prs: {}, projects: { local: [ledger], [COPY]: [ledger] }, sessions: { [COPY]: [session] } });
    recordPr(COPY, session.id, pr("open"));
    recordPr(COPY, session.id, pr("merged"));
    await new Promise((r) => setTimeout(r, 20));
    expect(asked).toEqual([]);
  });

  it("never pull a base branch", async () => {
    useStore.setState({ base: {}, gitSettings: {}, hosts: { local }, projects: { local: [ledger], [COPY]: [ledger] } });
    await pullBase(COPY, "p1");
    expect(asked).toEqual([]);
  });
});
