import { describe, expect, it } from "vitest";
import { bulkArchivePrompt } from "./bulkArchive";
import { confirmView } from "./confirmOptions";
import type { ArchivePlan } from "./gitSettings";

const removeKeep: ArchivePlan = { removeWorktree: true, branch: "keep", why: "policy", remote: false };
const removeAsk: ArchivePlan = { removeWorktree: true, branch: "ask", why: "policy", remote: false };

describe("bulkArchivePrompt (X106)", () => {
  it("lists each session with a note, and pushes the one with commits only here first", () => {
    // The design's archive.html: three sessions, one with 2 commits not pushed.
    const prompt = bulkArchivePrompt([
      { name: "Dark mode for account pages", state: "done", plan: removeKeep, where: "this Mac", work: { files: [], commits: 0, upstream: null }, running: null },
      { name: "Idempotent refund endpoint", state: "working", plan: removeKeep, where: "this Mac", work: { files: [], commits: 0, upstream: null }, running: null },
      { name: "Rate-limit webhook retries", state: "error", plan: removeKeep, where: "this Mac", work: { files: [], commits: 2, upstream: "origin/moonlet/webhooks" }, running: null },
    ]);
    expect(prompt.title).toBe("Archive 3 sessions");
    // The design's line under the list says what the push saves.
    expect(confirmView(prompt, false)).toEqual({
      message: "Their terminals stop and their worktree folders are removed. Branches are kept. Rate-limit webhook retries has 2 commits only on this Mac: Push 1, then archive all saves them to origin first.",
      variant: "danger",
    });
    expect(prompt.action).toBe("Archive anyway");
    expect(prompt.alt).toEqual({ label: "Push 1, then archive all" });
    expect(prompt.checkbox).toBeUndefined();
    expect(prompt.sessions).toEqual([
      { name: "Dark mode for account pages", state: "done", note: "done", warn: false },
      { name: "Idempotent refund endpoint", state: "working", note: "agent working, stops", warn: true },
      { name: "Rate-limit webhook retries", state: "error", note: "2 commits not pushed", warn: true },
    ]);
  });

  it("archives plainly when nothing would be lost, and asks about the branches when the settings ask", () => {
    const prompt = bulkArchivePrompt([
      { name: "Changelog page", state: "done", plan: removeAsk, where: "this Mac", work: { files: [], commits: 0, upstream: null }, running: null },
      { name: "Fix footer links", state: null, plan: removeKeep, where: "this Mac", work: null, running: null },
    ]);
    expect(prompt.action).toBe("Archive 2");
    expect(prompt.alt).toBeUndefined();
    expect(prompt.checkbox).toEqual({ label: "Also delete the branches" });
    expect(confirmView(prompt, false)).toEqual({ message: "Their terminals stop and their worktree folders are removed. Branches are kept.", variant: "primary" });
    // Only Changelog's settings ask: Fix footer links keeps its branch.
    expect(confirmView(prompt, true)).toEqual({ message: "Their terminals stop and their worktree folders are removed. 1 of their branches is deleted, the others kept.", variant: "danger" });
    expect(prompt.sessions).toEqual([
      { name: "Changelog page", state: "done", note: "done", warn: false },
      { name: "Fix footer links", state: null, note: "", warn: false },
    ]);
  });

  it("lists commits that exist nowhere else with the warning off, when the branch is deleted", () => {
    const removeDelete: ArchivePlan = { removeWorktree: true, branch: "delete", why: "policy", remote: false };
    const files = [{ status: "M", path: "src/Cart.tsx" }];
    const prompt = bulkArchivePrompt([
      { name: "Rate-limit webhook retries", state: "done", plan: removeDelete, where: "this Mac", warn: false, work: { files, commits: 2, off_branch: 0, upstream: null }, running: null },
      { name: "Fix footer links", state: "done", plan: removeKeep, where: "this Mac", warn: false, work: { files, commits: 3, off_branch: 0, upstream: null }, running: null },
    ]);
    expect(prompt.action).toBe("Archive anyway");
    expect(prompt.alt).toEqual({ label: "Push 1, then archive all" });
    expect(confirmView(prompt, false).message).toBe(
      "Their terminals stop and their worktree folders are removed. 1 of their branches is deleted, the others kept. Rate-limit webhook retries has 2 commits only on this Mac: Push 1, then archive all saves them to origin first.",
    );
    expect(prompt.sessions).toEqual([
      { name: "Rate-limit webhook retries", state: "done", note: "2 commits not pushed", warn: true },
      { name: "Fix footer links", state: "done", note: "done", warn: false },
    ]);
  });

  it("notes commits kept with the branch while the warning is on, and those lost only with a deleted branch", () => {
    const prompt = bulkArchivePrompt([
      { name: "Fix footer links", state: "done", plan: removeKeep, where: "this Mac", work: { files: [], commits: 2, off_branch: 0, upstream: null }, running: null },
      { name: "Changelog page", state: "done", plan: removeAsk, where: "this Mac", warn: false, work: { files: [], commits: 1, off_branch: 0, upstream: null }, running: null },
    ]);
    expect(prompt.sessions).toEqual([
      { name: "Fix footer links", state: "done", note: "2 commits not pushed", warn: true },
      { name: "Changelog page", state: "done", note: "1 commit not pushed, lost if the branch is deleted", warn: true },
    ]);
    const detached = bulkArchivePrompt([{ name: "Changelog page", state: "done", plan: removeAsk, where: "this Mac", work: { files: [], commits: 3, off_branch: 2, upstream: null }, running: null }, { name: "Fix footer links", state: "done", plan: removeKeep, where: "this Mac", work: null, running: null }]);
    expect(detached.sessions[0].note).toBe("1 commit not pushed, lost if the branch is deleted, 2 commits on no branch");
  });

  it("can't push first while a session's commits are on no branch", () => {
    const prompt = bulkArchivePrompt([
      { name: "Fix footer links", state: "done", plan: removeKeep, where: "this Mac", warn: false, work: { files: [], commits: 3, off_branch: 1, upstream: null }, running: null },
      { name: "Changelog page", state: "done", plan: removeKeep, where: "this Mac", work: { files: [], commits: 0, off_branch: 0, upstream: null }, running: null },
    ]);
    expect(prompt.alt).toEqual({ label: "Push 1, then archive all", disabled: "Put the commits on a branch first" });
    expect(confirmView(prompt, false).message).toBe("Their terminals stop and their worktree folders are removed. Branches are kept. Fix footer links has 1 commit only on this Mac: put them on a branch to push them first.");
    expect(prompt.sessions[0].note).toBe("1 commit on no branch");
  });

  it("can't push first while a session has uncommitted files", () => {
    const prompt = bulkArchivePrompt([
      { name: "Fix checkout button on mobile", state: "blocked", plan: removeKeep, where: "this Mac", work: { files: [{ status: "M", path: "src/Cart.tsx" }, { status: "?", path: "src/new.ts" }], commits: 1, upstream: null }, running: null },
      { name: "Changelog page", state: "idle", plan: { removeWorktree: false, branch: "keep", why: "policy", remote: false }, where: "studio-mini", work: { files: [], commits: 0, upstream: null }, running: { processes: [{ pid: 9, name: "vite", origin: { kind: "run", id: 3, title: "pnpm dev" }, tab: false }], leftovers: [] } },
    ]);
    expect(prompt.alt).toEqual({ label: "Push 1, then archive all", disabled: "Commit the changes first" });
    expect(confirmView(prompt, false).message).toBe(
      "Their terminals stop; worktree folders are removed or kept by each host's Git settings. Branches are kept. Fix checkout button on mobile has 2 uncommitted files and 1 commit only on this Mac: commit them to push them first.",
    );
    expect(prompt.sessions).toEqual([
      { name: "Fix checkout button on mobile", state: "blocked", note: "2 uncommitted files, 1 commit not pushed", warn: true },
      { name: "Changelog page", state: "idle", note: "vite still runs, stops", warn: false },
    ]);
  });
});
