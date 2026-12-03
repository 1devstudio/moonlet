import { describe, expect, it } from "vitest";
import { aheadText, autoPulls, baseChip, fetchDue, behindHeadline, chipClick, fetchedLabel, afterFetch, elsewhereToast, justMerged, projectsToFetch, pullPopoverPlacement, pullToast, rebaseCommand } from "./baseSync";
import type { BaseStatus } from "./protocol";

const status = (ahead: number, behind: number): BaseStatus => ({
  branch: "main",
  upstream: "origin/main",
  ahead,
  behind,
  commits: [],
  checkout: "/src/moonlet",
  fetch_error: null,
});

describe("baseChip", () => {
  it("counts the commits main is behind origin", () => {
    expect(baseChip(status(0, 3), false)).toEqual({ kind: "behind", text: "3", title: "main is 3 commits behind origin/main" });
    expect(baseChip(status(0, 1), false)?.title).toBe("main is 1 commit behind origin/main");
  });

  it("says pulling while a pull runs", () => {
    expect(baseChip(status(0, 3), true)).toEqual({ kind: "pulling", text: "pulling", title: "Pulling main" });
  });

  it("flags a branch that is both ahead and behind as diverged", () => {
    expect(baseChip(status(1, 3), false)).toEqual({ kind: "diverged", text: "diverged", title: "main can't be fast-forwarded" });
  });

  it("hides when there is nothing to pull", () => {
    expect(baseChip(status(0, 0), false)).toBeNull();
    expect(baseChip(status(2, 0), false)).toBeNull();
    expect(baseChip(null, false)).toBeNull();
    expect(baseChip(undefined, false)).toBeNull();
  });
});

describe("chipClick", () => {
  it("pulls straight away when main is only behind", () => {
    expect(chipClick(baseChip(status(0, 3), false))).toBe("pull");
  });

  it("opens the details for a diverged branch, which moonlet can't pull", () => {
    expect(chipClick(baseChip(status(1, 3), false))).toBe("details");
  });

  it("does nothing while a pull runs", () => {
    expect(chipClick(baseChip(status(0, 3), true))).toBeNull();
  });
});

describe("popover text", () => {
  it("heads the list with how far behind origin the branch is", () => {
    expect(behindHeadline(status(0, 3))).toBe("main is 3 commits behind origin");
    expect(behindHeadline(status(0, 1))).toBe("main is 1 commit behind origin");
  });

  it("explains a divergence with the local-only commits", () => {
    expect(aheadText(status(1, 3))).toBe("1 commit that isn't");
    expect(aheadText(status(2, 3))).toBe("2 commits that aren't");
  });

  it("says when moonlet last fetched and why", () => {
    const now = 1_000_000_000;
    expect(fetchedLabel({ fetchedAt: now - 5_000, reason: "after PR #128 merged", fetchError: null }, now)).toBe("fetched just now · after PR #128 merged");
    expect(fetchedLabel({ fetchedAt: now - 7 * 60_000, reason: null, fetchError: null }, now)).toBe("fetched 7 min ago");
    expect(fetchedLabel({ fetchedAt: now - 3 * 3_600_000, reason: null, fetchError: null }, now)).toBe("fetched 3 h ago");
    expect(fetchedLabel({ fetchedAt: now - 60_000, reason: null, fetchError: "Could not resolve host: github.com" }, now)).toBe("couldn't fetch · fetched 1 min ago");
    expect(fetchedLabel({ fetchedAt: null, reason: null, fetchError: "Could not resolve host: github.com" }, now)).toBe("couldn't fetch");
  });

  it("reports the pull and the commit new sessions start from", () => {
    expect(pullToast("main", { pulled: 3, head: "9c41e2a7d1f0b8c3e4d5a6b7c8d9e0f1a2b3c4d5" })).toBe("Pulled 3 commits into main. New sessions start from 9c41e2a.");
    expect(pullToast("main", { pulled: 1, head: "4b7d010aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa" })).toBe("Pulled 1 commit into main. New sessions start from 4b7d010.");
    expect(pullToast("main", { pulled: 0, head: "4b7d010aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa" })).toBe("main is already up to date.");
  });
});

describe("pullPopoverPlacement", () => {
  it("opens below the chip when the popover fits there", () => {
    expect(pullPopoverPlacement({ top: 100, bottom: 122 }, 800)).toEqual({ top: 128, maxHeight: 664 });
  });

  it("opens above the chip near the bottom of the window, so it stays visible", () => {
    expect(pullPopoverPlacement({ top: 700, bottom: 722 }, 800)).toEqual({ bottom: 106, maxHeight: 686 });
  });

  it("stays below when there is more room below than above", () => {
    expect(pullPopoverPlacement({ top: 100, bottom: 122 }, 360)).toEqual({ top: 128, maxHeight: 224 });
  });
});

describe("rebaseCommand", () => {
  it("rebases in the work tree that has the branch checked out", () => {
    expect(rebaseCommand(status(1, 3), "/src/moonlet")).toBe("git -C /src/moonlet pull --rebase");
  });

  it("switches to the branch first when no work tree has it", () => {
    expect(rebaseCommand({ ...status(1, 3), checkout: null }, "/src/moonlet")).toBe("git -C /src/moonlet switch main && git -C /src/moonlet pull --rebase");
  });

  it("quotes a path the shell would split", () => {
    expect(rebaseCommand({ ...status(1, 3), checkout: "/Users/me/My Repos/it's" }, "/x")).toBe("git -C '/Users/me/My Repos/it'\\''s' pull --rebase");
  });
});

describe("justMerged", () => {
  const pr = (state: string) => ({ number: 128, state });

  it("fires when a PR moonlet saw open turns merged", () => {
    expect(justMerged(pr("open"), pr("merged"))).toBe(true);
    expect(justMerged(null, pr("merged"))).toBe(true);
  });

  it("ignores a PR that was already merged or is first seen merged", () => {
    expect(justMerged(pr("merged"), pr("merged"))).toBe(false);
    // First poll after start: the host load already fetched.
    expect(justMerged(undefined, pr("merged"))).toBe(false);
    expect(justMerged(pr("open"), pr("closed"))).toBe(false);
    expect(justMerged(pr("open"), null)).toBe(false);
  });
});

describe("fetching on a timer (X55)", () => {
  const min = 60_000;
  it("fetches a host the first time, then once its interval passed", () => {
    expect(fetchDue(undefined, 5, 0)).toBe(true);
    expect(fetchDue(0, 5, 4 * min)).toBe(false);
    expect(fetchDue(0, 5, 5 * min)).toBe(true);
    expect(fetchDue(0, 15, 10 * min)).toBe(false);
    expect(fetchDue(0, 15, 15 * min)).toBe(true);
  });

  it("never fetches a host set to Manually", () => {
    expect(fetchDue(undefined, 0, 0)).toBe(false);
    expect(fetchDue(0, 0, 60 * min)).toBe(false);
  });
});

describe("autoPulls (X55)", () => {
  it("pulls a branch that is only behind, when the host fast-forwards automatically", () => {
    expect(autoPulls(status(0, 3), false, true)).toBe(true);
    expect(autoPulls(status(0, 3), false, false)).toBe(false);
  });

  it("leaves a diverged, current or pulling branch alone", () => {
    expect(autoPulls(status(1, 3), false, true)).toBe(false);
    expect(autoPulls(status(0, 0), false, true)).toBe(false);
    expect(autoPulls(status(0, 3), true, true)).toBe(false);
    expect(autoPulls(null, false, true)).toBe(false);
  });
});

describe("afterFetch", () => {
  it("pulls a branch that is only behind, and stops at anything else", () => {
    expect(afterFetch(status(0, 2))).toBe("pull");
    expect(afterFetch(status(1, 2))).toEqual({ diverged: true });
    expect(afterFetch(status(0, 0))).toEqual({ pulled: 0 });
    expect(afterFetch(status(1, 0))).toEqual({ pulled: 0 });
    expect(afterFetch(null)).toEqual({ noUpstream: true });
  });

  it("does not take a failed fetch as up to date", () => {
    expect(afterFetch({ ...status(0, 0), fetch_error: "fatal: unable to access 'https://github.com/acme/ledger.git/': Could not resolve host: github.com" })).toEqual({ error: "couldn't fetch origin/main" });
  });
});

describe("elsewhereToast", () => {
  it("names another host's base branch only when it is not the clicked one's", () => {
    expect(
      elsewhereToast("main", [
        { label: "studio-mini", branch: "develop", pulled: 1 },
        { label: "build-box", branch: "develop", pulled: 0 },
        { label: "devbox", branch: "develop", error: "fatal: not a git repository (or any of the parent directories): .git" },
      ]),
    ).toBe("studio-mini: pulled 1 commit into develop. build-box: develop already up to date. devbox: couldn't pull into develop: fatal: not a git repository (or any of the parent directories): .git.");
  });

  it("says nothing when no other host has the project", () => {
    expect(elsewhereToast("main", [])).toBe("");
  });
});

describe("projectsToFetch", () => {
  const ledger = { id: "p1", name: "ledger", path: "/src/ledger", base_branch: "main" };
  const atlas = { id: "p2", name: "atlas", path: "/src/atlas", base_branch: "develop" };

  it("fetches only projects that are new or whose folder or base branch changed", () => {
    const orbit = { id: "p3", name: "orbit", path: "/src/orbit", base_branch: "main" };
    const beacon = { id: "p4", name: "beacon", path: "/src/beacon", base_branch: "main" };
    expect(
      projectsToFetch(
        [ledger, atlas, orbit],
        [
          { ...ledger, name: "Ledger" },
          { ...atlas, base_branch: "release" },
          { ...orbit, path: "/work/orbit" },
          beacon,
        ],
      ),
    ).toEqual(["p2", "p3", "p4"]);
  });

  it("fetches nothing when the list is the same, as after another member's account change", () => {
    expect(projectsToFetch([ledger, atlas], [{ ...ledger }, { ...atlas }])).toEqual([]);
  });

  it("fetches every project when the host's list was not loaded yet", () => {
    expect(projectsToFetch(undefined, [ledger, atlas])).toEqual(["p1", "p2"]);
  });
});
