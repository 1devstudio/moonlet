import { describe, expect, it } from "vitest";
import type { Job } from "@desktop/lib/protocol";
import { atEnd, jobFooter, sessionTabs, shownTab } from "./jobsView";

const job = (extra: Partial<Job> = {}): Job => ({
  id: "j1",
  session: "s1",
  command: "pnpm test",
  tool_use_id: "toolu_1",
  state: { kind: "running", worker: "Alex's MacBook Pro" },
  started_at: 1000,
  ended_at: null,
  phases: [],
  timeline: [],
  worker: { name: "Alex's MacBook Pro", kind: "mac", load: 1.2, cores: 10, slot: 1, slots: 2, rtt_ms: 6, copy: null },
  brought: [],
  outputs: [],
  leftovers: [],
  env: [],
  summary: null,
  output_bytes: 0,
  ...extra,
});

describe("sessionTabs (X62)", () => {
  it("adds Jobs only while the session has jobs", () => {
    expect(sessionTabs([])).toEqual(["chat", "terminal", "changes", "pr"]);
    expect(sessionTabs([job()])).toEqual(["chat", "terminal", "changes", "pr", "jobs"]);
  });

  it("adds Task after Chat when the session's task is on a board (X76)", () => {
    expect(sessionTabs([], true)).toEqual(["chat", "task", "terminal", "changes", "pr"]);
    expect(sessionTabs([job()], true)).toEqual(["chat", "task", "terminal", "changes", "pr", "jobs"]);
  });
});

describe("jobFooter (X62, X63)", () => {
  it("stops a running job, whose changes so far still come back", () => {
    expect(jobFooter(job(), "Fix checkout", "studio-mini")).toEqual({ note: null, runHere: null, stop: "Changes made so far still come back." });
  });

  it("runs a job waiting for a cloud machine on the session's host now, or stops it", () => {
    expect(jobFooter(job({ state: { kind: "waiting", for: "moonlet-shop-m3x9" }, worker: null }), "Fix checkout", "studio-mini")).toEqual({
      note: "Fix checkout runs its heavy commands in the cloud, so this one waits for its machine instead of running on studio-mini.",
      runHere: "Run on studio-mini now",
      stop: "",
    });
  });

  it("runs a job waiting for a free slot on the session's host now, or stops it", () => {
    expect(jobFooter(job({ state: { kind: "waiting", for: "a free slot", slot: true }, worker: null }), "Fix checkout", "studio-mini")).toEqual({
      note: "Every host that runs Fix checkout's heavy commands is full. This one starts on the first free slot, or on studio-mini within a minute.",
      runHere: "Run on studio-mini now",
      stop: "",
    });
  });

  it("offers nothing for a job that ended", () => {
    expect(jobFooter(job({ state: { kind: "done", exit: 1 }, ended_at: 9000 }), "Fix checkout", "studio-mini")).toBeNull();
  });
});

describe("shownTab (X62)", () => {
  it("falls back to Chat when the Jobs tab went, as when a reload lists no jobs", () => {
    expect(shownTab("jobs", ["chat", "terminal", "changes", "pr"])).toBe("chat");
    expect(shownTab("pr", ["chat", "terminal", "changes", "pr"])).toBe("pr");
    expect(shownTab("jobs", ["chat", "terminal", "changes", "pr", "jobs"])).toBe("jobs");
  });
});

describe("atEnd (X62)", () => {
  it("follows the output only while the reader is at its end", () => {
    expect(atEnd({ scrollTop: 600, clientHeight: 400, scrollHeight: 1000 })).toBe(true);
    expect(atEnd({ scrollTop: 590, clientHeight: 400, scrollHeight: 1000 })).toBe(true);
    expect(atEnd({ scrollTop: 200, clientHeight: 400, scrollHeight: 1000 })).toBe(false);
  });
});
