import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { archiveSession, archiveSessions, restoreSession, runAction } from "./actions";
import { LOADERS } from "./archiveLoader";
import { useStore } from "./store";
import { answerConfirm, type ConfirmOptions } from "./confirm";
import type { PullRequest, Session } from "./protocol";
import { DEFAULT_GIT_SETTINGS } from "./gitSettings";

const daemon = vi.hoisted(() => ({ rpc: vi.fn() }));
vi.mock("./daemon", () => ({ rpc: daemon.rpc, sendInput: vi.fn() }));
vi.mock("@tauri-apps/api/window", () => ({ getCurrentWindow: () => ({ setBadgeCount: () => Promise.resolve() }) }));

// Answers the confirm modal once it has checked what to ask, like a click on
// its buttons, keeping what it asked.
let reply: { ok: boolean; checked: boolean; alt?: boolean } = { ok: true, checked: false };
let asked: ConfirmOptions | null = null;
useStore.subscribe((s) => {
  if (!s.confirm || s.confirm.options.checking) return;
  asked = s.confirm.options;
  answerConfirm(reply.ok, reply.checked, reply.alt);
});
const askedText = () => (typeof asked?.message === "function" ? asked.message(false) : asked?.message);

const ws: Session = {
  id: "s1",
  project_id: "p",
  name: "s1",
  branch: "moonlet/s1",
  base: "main",
  path: "/w/s1",
  agent: "claude",
  archived: false,
  created_at: 0,
  terminals: [],
  layout: null,
};

/** The daemon: nothing unpushed, and `archive` for session.archive. */
const answers = (archive: unknown, unpushed: unknown = { files: [], commits: 0, upstream: null }) =>
  daemon.rpc.mockImplementation(async (_host: string, method: string) => (method === "git.unpushed" ? unpushed : method === "session.archive" ? archive : true));
const archived = () => daemon.rpc.mock.calls.filter((c) => c[1] === "session.archive");

describe("archiveSessions (X106)", () => {
  const s2: Session = { ...ws, id: "s2", name: "s2", branch: "moonlet/s2", path: "/w/s2" };
  beforeEach(() => {
    daemon.rpc.mockReset();
    useStore.setState({ sessions: { local: [ws, s2] }, selected: null, toasts: [], archiving: {}, gitSettings: { local: { ...DEFAULT_GIT_SETTINGS } }, prs: {}, pick: { keys: ["local/s1", "local/s2"], anchor: "local/s2" } });
    reply = { ok: true, checked: false, alt: true };
    vi.useFakeTimers();
  });
  afterEach(() => vi.useRealTimers());

  it("pushes those with work only here first, and leaves one whose push failed", async () => {
    // s1 has 2 commits not pushed, and its push fails; s2 has nothing to push.
    daemon.rpc.mockImplementation(async (_h: string, method: string, params: { path?: string }) => {
      if (method === "git.unpushed") return params.path === "/w/s1" ? { files: [], commits: 2, upstream: "origin/moonlet/s1" } : { files: [], commits: 0, upstream: null };
      if (method === "git.push") throw new Error("rejected: non-fast-forward");
      if (method === "session.processes") return { processes: [], leftovers: [] };
      return true;
    });
    const done = archiveSessions([
      { host: "local", ws },
      { host: "local", ws: s2 },
    ]);
    await vi.runAllTimersAsync();
    await done;
    expect(asked?.title).toBe("Archive 2 sessions");
    expect(asked?.alt).toEqual({ label: "Push 1, then archive all" });
    expect(daemon.rpc.mock.calls.filter((c) => c[1] === "git.push").map((c) => c[2].path)).toEqual(["/w/s1"]);
    expect(archived().map((c) => c[2].id)).toEqual(["s2"]);
    // Confirmed: the picks are done with.
    expect(useStore.getState().pick).toEqual({ keys: [], anchor: null });
  });

  it("lists commits that exist nowhere else with the warning off, when the branch is deleted (X55)", async () => {
    useStore.setState({ gitSettings: { local: { ...DEFAULT_GIT_SETTINGS, archive_branch: "always", warn_unpushed: false } } });
    reply = { ok: false, checked: false };
    daemon.rpc.mockImplementation(async (_h: string, method: string, params: { path?: string }) => {
      if (method === "git.unpushed") return { files: [{ status: "M", path: "a.ts" }], commits: params.path === "/w/s1" ? 2 : 0, off_branch: 0, upstream: null };
      if (method === "session.processes") return { processes: [], leftovers: [] };
      return true;
    });
    const done = archiveSessions([
      { host: "local", ws },
      { host: "local", ws: s2 },
    ]);
    await vi.runAllTimersAsync();
    await done;
    expect(asked?.alt).toEqual({ label: "Push 1, then archive all" });
    expect((asked as { sessions?: { note: string }[] })?.sessions?.map((x) => x.note)).toEqual(["2 commits not pushed", ""]);
  });

  it("archives at most 5 at once, every row showing the archive scene from the start", async () => {
    const seven = Array.from({ length: 7 }, (_, i): Session => ({ ...ws, id: `p${i}`, name: `p${i}`, branch: `moonlet/p${i}`, path: `/w/p${i}` }));
    useStore.setState({ sessions: { local: seven } });
    reply = { ok: true, checked: false };
    let inFlight = 0;
    let most = 0;
    const holds: (() => void)[] = [];
    daemon.rpc.mockImplementation(async (_h: string, method: string) => {
      if (method === "git.unpushed") return { files: [], commits: 0, upstream: null };
      if (method === "session.processes") return { processes: [], leftovers: [] };
      if (method !== "session.archive") return true;
      inFlight++;
      most = Math.max(most, inFlight);
      await new Promise<void>((r) => holds.push(r));
      inFlight--;
      return true;
    });
    const done = archiveSessions(seven.map((x) => ({ host: "local", ws: x })));
    await vi.advanceTimersByTimeAsync(0);
    expect(Object.keys(useStore.getState().archiving).sort()).toEqual(seven.map((x) => `local/${x.id}`));
    expect(archived().length).toBe(5);
    // Each one ends, and its row's scene finishes, before the next starts.
    while (archived().length < 7 || holds.length) {
      while (holds.length) holds.shift()!();
      await vi.runAllTimersAsync();
    }
    await done;
    expect(archived().map((c) => c[2].id)).toEqual(["p0", "p1", "p2", "p3", "p4", "p5", "p6"]);
    expect(most).toBe(5);
  });

  it("asks one picked session as Archive does for one", async () => {
    answers(undefined);
    reply = { ok: true, checked: false };
    const done = archiveSessions([{ host: "local", ws }]);
    await vi.runAllTimersAsync();
    await done;
    expect(asked?.title).toBe("Archive session");
    expect(archived().map((c) => c[2].id)).toEqual(["s1"]);
  });
});

describe("archiveSession", () => {
  beforeEach(() => {
    daemon.rpc.mockReset();
    answers(undefined);
    useStore.setState({
      sessions: { local: [ws] },
      selected: { host: "local", session: "s1" },
      toasts: [],
      archiving: {},
      gitSettings: { local: { ...DEFAULT_GIT_SETTINGS, archive_branch: "ask" } },
      prs: {},
    });
    reply = { ok: true, checked: false };
    vi.useFakeTimers();
  });
  afterEach(() => vi.useRealTimers());

  it("opens the prompt before the host says what the archive would take (X55)", async () => {
    let unpushed!: (work: unknown) => void;
    daemon.rpc.mockImplementation((_h: string, method: string) =>
      method === "git.unpushed" ? new Promise((r) => (unpushed = r)) : Promise.resolve(method === "session.processes" ? { processes: [], leftovers: [] } : true),
    );
    reply = { ok: false, checked: false };
    const done = archiveSession();
    await vi.advanceTimersByTimeAsync(0);
    const open = useStore.getState().confirm?.options;
    expect(open?.checking).toBe("Checking for unpushed work…");
    expect(open?.action).toBe("Archive");
    unpushed({ files: [{ status: "M", path: "src/app.ts" }], commits: 0, upstream: null });
    await vi.runAllTimersAsync();
    await done;
    expect(asked?.checking).toBeUndefined();
    expect(asked?.action).toBe("Archive anyway");
    expect(asked?.unpushed?.heading).toBe("This work is only on this Mac");
    expect(archived()).toEqual([]);
  });

  it("says it checks what still runs when nothing can be lost (X55)", async () => {
    useStore.setState({ gitSettings: { local: { ...DEFAULT_GIT_SETTINGS, archive_worktree: "keep", warn_unpushed: false } } });
    daemon.rpc.mockImplementation((_h: string, method: string) => (method === "session.processes" ? new Promise(() => {}) : Promise.resolve(true)));
    void archiveSession();
    await vi.advanceTimersByTimeAsync(0);
    expect(useStore.getState().confirm?.options.checking).toBe("Checking what still runs…");
    answerConfirm(false, false);
  });

  it("keeps the branch unless the modal's box is checked", async () => {
    const done = archiveSession();
    await vi.runAllTimersAsync();
    await done;
    expect(daemon.rpc).toHaveBeenCalledWith("local", "session.archive", { id: "s1", remove_worktree: true, delete_branch: false, delete_remote: false });
  });

  it("deletes the branch too when the modal's box is checked", async () => {
    reply = { ok: true, checked: true };
    const done = archiveSession();
    await vi.runAllTimersAsync();
    await done;
    expect(daemon.rpc).toHaveBeenCalledWith("local", "session.archive", { id: "s1", remove_worktree: true, delete_branch: true, delete_remote: false });
  });

  const merged: PullRequest = { number: 7, url: "", state: "merged", title: "s1", checks: [], review_decision: null };

  it("deletes a merged PR's branch without asking, by default (X55)", async () => {
    answers({ remote_error: null });
    useStore.setState({ gitSettings: {}, prs: { "local/s1": merged } });
    const done = archiveSession();
    await vi.runAllTimersAsync();
    await done;
    expect(daemon.rpc).toHaveBeenCalledWith("local", "session.archive", { id: "s1", remove_worktree: true, delete_branch: true, delete_remote: false });
  });

  it("sends the merged PR's head, which the branch on origin must still be at (X55)", async () => {
    answers({ remote_error: null });
    useStore.setState({ gitSettings: { local: { ...DEFAULT_GIT_SETTINGS, delete_remote_branch: true } }, prs: { "local/s1": { ...merged, head_oid: "cd463af7f84581530cb97eafa5ccbc70c9be2646" } } });
    const done = archiveSession();
    await vi.runAllTimersAsync();
    await done;
    expect(daemon.rpc).toHaveBeenCalledWith("local", "session.archive", { id: "s1", remove_worktree: true, delete_branch: true, delete_remote: true, merged_head: "cd463af7f84581530cb97eafa5ccbc70c9be2646" });
  });

  it("says when origin refused to delete the branch (X55)", async () => {
    answers({ remote_error: "remote rejected" });
    useStore.setState({ gitSettings: { local: { ...DEFAULT_GIT_SETTINGS, delete_remote_branch: true } }, prs: { "local/s1": merged } });
    // Toasts go away on a timer; keep every one shown.
    const shown = new Set<string>();
    const stop = useStore.subscribe((s) => s.toasts.forEach((t) => shown.add(t.text)));
    const done = archiveSession();
    await vi.runAllTimersAsync();
    await done;
    stop();
    expect(daemon.rpc).toHaveBeenCalledWith("local", "session.archive", { id: "s1", remove_worktree: true, delete_branch: true, delete_remote: true });
    expect([...shown]).toContain("Couldn't delete moonlet/s1 on origin: remote rejected");
  });

  it("pushes first when asked to, then archives (X55)", async () => {
    answers({ remote_error: null }, { files: [], commits: 2, upstream: null });
    reply = { ok: true, checked: false, alt: true };
    const done = archiveSession();
    await vi.runAllTimersAsync();
    await done;
    expect(daemon.rpc.mock.calls.map((c) => c[1])).toEqual(["git.unpushed", "session.processes", "git.push", "session.archive"]);
  });

  it("names the member that runs a copy where its unpushed work is (X88)", async () => {
    const copy: Session = { ...ws, id: "s7", owner: { worker: "book-id", name: "MacBook", reachable: true } };
    useStore.setState({ sessions: { "local#copy:s7": [copy] }, selected: { host: "local#copy:s7", session: "s7" } });
    answers(undefined, { files: [], commits: 2, upstream: null });
    reply = { ok: false, checked: false };
    const done = archiveSession();
    await vi.runAllTimersAsync();
    await done;
    expect(asked?.unpushed?.heading).toBe("This work is only on MacBook");
  });

  const running = {
    processes: [
      { pid: 4100, name: "zsh", origin: { kind: "terminal", id: 1, title: "zsh" }, tab: true },
      { pid: 4242, name: "vite", origin: { kind: "terminal", id: 1, title: "zsh" }, tab: false, start: 1_793_700_000_000_123, started: 1_793_700_000_000 },
      { pid: 4310, name: "tail", origin: { kind: "agent", id: 3, title: "Claude" }, tab: false },
    ],
    leftovers: [{ pid: 5151, name: "node", origin: { kind: "leftover", parent: "launchd" }, tab: false, start: 1_793_100_000_000_456, started: 1_793_100_000_000 }],
  };

  it("lists the processes still running and stops them before archiving (X83)", async () => {
    daemon.rpc.mockImplementation(async (_h: string, method: string) => (method === "session.processes" ? running : method === "git.unpushed" ? { files: [], commits: 0, upstream: null } : true));
    const done = archiveSession();
    await vi.runAllTimersAsync();
    await done;
    expect(askedText()).toBe('Archive "s1"? Its terminals stop and the worktree folder is removed. The branch is kept. 3 processes still run: vite, tail, node. Archiving stops them.');
    expect(daemon.rpc.mock.calls.map((c) => c[1])).toEqual(["git.unpushed", "session.processes", "session.kill_processes", "session.processes", "session.kill_processes", "session.archive"]);
    // What was left in the worktree, each with the start it was listed with,
    // so a pid reused meanwhile is left alone.
    expect(daemon.rpc).toHaveBeenCalledWith("local", "session.kill_processes", { id: "s1", pids: [{ pid: 5151, start: 1_793_100_000_000_456 }] });
  });

  it("stops what the session runs once Archive is chosen, not only what the confirm listed (X83)", async () => {
    // A server started, and another left in the worktree, while the confirm was open.
    const later = {
      processes: [...running.processes, { pid: 4400, name: "vite", origin: { kind: "terminal", id: 1, title: "zsh" }, tab: false, start: 1_793_700_100_000_000 }],
      leftovers: [...running.leftovers, { pid: 5200, name: "python3", origin: { kind: "leftover", parent: "launchd" }, tab: false, start: 1_793_700_200_000_000 }],
    };
    let looks = 0;
    daemon.rpc.mockImplementation(async (_h: string, method: string) => {
      if (method === "session.processes") return looks++ ? later : running;
      if (method === "session.kill_processes") return { ended: [], skipped: [], gone: [], still_running: [] };
      return method === "git.unpushed" ? { files: [], commits: 0, upstream: null } : true;
    });
    const done = archiveSession();
    await vi.runAllTimersAsync();
    await done;
    const kills = daemon.rpc.mock.calls.filter((c) => c[1] === "session.kill_processes").map((c) => c[2]);
    // Stop all, which the daemon works out as it is asked, then what is left
    // in the worktree now, each by the start it is listed with now.
    expect(kills).toEqual([
      { id: "s1" },
      {
        id: "s1",
        pids: [
          { pid: 5151, start: 1_793_100_000_000_456 },
          { pid: 5200, start: 1_793_700_200_000_000 },
        ],
      },
    ]);
    expect(daemon.rpc.mock.calls.at(-1)?.[1]).toBe("session.archive");
  });

  it("says what still runs after archiving's Stop, from both of its stops (X83)", async () => {
    daemon.rpc.mockImplementation(async (_h: string, method: string, params: { pids?: unknown[] }) => {
      if (method === "session.processes") return running;
      if (method === "session.kill_processes") return { ended: [], skipped: [], gone: [], still_running: params.pids ? [5151] : [4310] };
      return method === "git.unpushed" ? { files: [], commits: 0, upstream: null } : true;
    });
    const shown = new Set<string>();
    const stop = useStore.subscribe((s) => s.toasts.forEach((t) => shown.add(t.text)));
    const done = archiveSession();
    await vi.runAllTimersAsync();
    await done;
    stop();
    expect([...shown]).toContain("2 processes still run after SIGKILL: 4310, 5151.");
  });

  it("archives as before when the daemon cannot list processes (X83)", async () => {
    daemon.rpc.mockImplementation(async (_h: string, method: string) => {
      if (method === "session.processes") throw new Error("unknown method: session.processes");
      return method === "git.unpushed" ? { files: [], commits: 0, upstream: null } : true;
    });
    const done = archiveSession();
    await vi.runAllTimersAsync();
    await done;
    expect(askedText()).toBe('Archive "s1"? Its terminals stop and the worktree folder is removed. The branch is kept.');
    expect(daemon.rpc.mock.calls.map((c) => c[1])).toEqual(["git.unpushed", "session.processes", "session.archive"]);
  });

  it("archives nothing when the push fails (X55)", async () => {
    daemon.rpc.mockImplementation(async (_h: string, method: string) => {
      if (method === "git.unpushed") return { files: [], commits: 2, upstream: null };
      if (method === "git.push") throw new Error("rejected");
      return true;
    });
    reply = { ok: true, checked: false, alt: true };
    const done = archiveSession();
    await vi.runAllTimersAsync();
    await done;
    expect(archived()).toEqual([]);
  });

  it("doesn't look for unpushed work with the warning off and the folder kept (X55)", async () => {
    useStore.setState({ gitSettings: { local: { ...DEFAULT_GIT_SETTINGS, archive_worktree: "keep", warn_unpushed: false } } });
    const done = archiveSession();
    await vi.runAllTimersAsync();
    await done;
    expect(daemon.rpc.mock.calls.map((c) => c[1])).toEqual(["session.processes", "session.archive"]);
  });

  it("lists commits that exist nowhere else with the warning off, not the files (X55)", async () => {
    useStore.setState({ gitSettings: { local: { ...DEFAULT_GIT_SETTINGS, archive_branch: "always", warn_unpushed: false } } });
    answers(true, { files: [{ status: "M", path: "src/app.ts" }], commits: 2, off_branch: 0, upstream: "origin/moonlet/s1" });
    reply = { ok: false, checked: false };
    await archiveSession();
    await vi.runAllTimersAsync();
    expect(asked?.action).toBe("Archive anyway");
    expect(asked?.unpushed).toEqual({ heading: "This work is only on this Mac", files: [], more: 0, summary: "2 commits not pushed to origin/moonlet/s1", canPush: true });
  });

  it("does nothing when the modal is cancelled", async () => {
    reply = { ok: false, checked: true };
    await archiveSession();
    expect(archived()).toEqual([]);
    expect(useStore.getState().selected).toEqual({ host: "local", session: "s1" });
  });

  it("plays a random pixel scene in the row while the daemon archives", async () => {
    let during: unknown;
    daemon.rpc.mockImplementation(async () => {
      during = useStore.getState().archiving["local/s1"];
    });
    void archiveSession();
    await vi.waitFor(() => expect(during).toBeDefined());
    expect(during).toMatchObject({ done: false, folding: false });
    expect(LOADERS).toContain((during as { loader: string }).loader);
  });

  it("closes the session's views before the worktree is removed", async () => {
    let selectedDuringArchive: unknown = "unset";
    daemon.rpc.mockImplementation(async () => {
      selectedDuringArchive = useStore.getState().selected;
    });
    const done = archiveSession();
    await vi.runAllTimersAsync();
    await done;
    expect(selectedDuringArchive).toBeNull();
    expect(useStore.getState().selected).toBeNull();
  });

  it("selects the session again when archiving fails", async () => {
    daemon.rpc.mockRejectedValue(new Error("boom"));
    await archiveSession();
    expect(useStore.getState().selected).toEqual({ host: "local", session: "s1" });
    expect(useStore.getState().toasts.map((t) => t.text)).toContain("boom");
  });

  it("plays the scene for one full cycle, then folds the row away and confirms", async () => {
    const toasts = () => useStore.getState().toasts.map((t) => t.text);
    const done = archiveSession();
    await vi.advanceTimersByTimeAsync(5900);
    expect(useStore.getState().archiving["local/s1"]).toMatchObject({ done: true, folding: false });
    expect(toasts()).not.toContain("Archived s1");
    await vi.advanceTimersByTimeAsync(100);
    expect(useStore.getState().archiving["local/s1"]).toMatchObject({ done: true, folding: true });
    await vi.advanceTimersByTimeAsync(280);
    await done;
    expect(useStore.getState().archiving).toEqual({});
    expect(toasts()).toContain("Archived s1");
  });

  it("stops the loader at once when archiving fails", async () => {
    daemon.rpc.mockRejectedValue(new Error("boom"));
    await archiveSession();
    expect(useStore.getState().archiving).toEqual({});
  });
});

describe("restoreSession (X86)", () => {
  const old = { ...ws, archived: true, archived_at: 5 };
  beforeEach(() => {
    daemon.rpc.mockReset();
    useStore.setState({ sessions: { local: [old] }, selected: null, toasts: [], showHistory: true });
  });

  it("restores the session and shows it, live", async () => {
    daemon.rpc.mockImplementation(async (_host: string, method: string) => (method === "session.unarchive" ? { ...old, archived: false, archived_at: null, terminals: [7] } : true));
    await restoreSession("local", old);
    const st = useStore.getState();
    expect([st.selected, st.sessions.local[0].archived, st.showHistory, st.toasts.map((t) => t.text)]).toEqual([{ host: "local", session: "s1" }, false, false, ["Restored s1"]]);
  });

  it("says why it could not, and leaves it archived", async () => {
    daemon.rpc.mockImplementation(async () => {
      throw new Error("cannot add the worktree");
    });
    await restoreSession("local", old);
    const st = useStore.getState();
    expect([st.sessions.local[0].archived, st.toasts.map((t) => t.text)]).toEqual([true, ["cannot add the worktree"]]);
  });
});

describe("Open file… (X96)", () => {
  it("asks for a file of the selected session", () => {
    useStore.setState({ sessions: { local: [ws] }, selected: { host: "local", session: "s1" }, dialog: null, toasts: [] });
    runAction("open-file");
    expect(useStore.getState().dialog).toEqual({ kind: "open-file", host: "local", session: "s1", root: "/w/s1" });
  });

  it("opens nothing with no session selected, and says why", () => {
    useStore.setState({ sessions: { local: [ws] }, selected: null, dialog: null, toasts: [] });
    runAction("open-file");
    const st = useStore.getState();
    expect([st.dialog, st.toasts.map((t) => t.text)]).toEqual([null, ["Select a session to open its files"]]);
  });
});
