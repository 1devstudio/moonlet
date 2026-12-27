import { describe, expect, it } from "vitest";
import { archiveHint, branchPreview, defaultStartLabel, fetchLabel, fetchOptions, gitHeading, gitHosts, gitSettingsOf, gitShown, hasOtherMacs, prefixError, setThereText, tooOldText, unpushedParams, worktreesFolder, worktreesText } from "./gitSettings";
import type { HostInfo } from "./protocol";

const host = (id: string, label: string, remote: boolean, status: HostInfo["status"] = "connected"): HostInfo => ({
  id,
  label,
  remote,
  status,
  message: null,
  daemon_version: null,
  hostname: null,
  home: null,
});

describe("gitSettingsOf", () => {
  it("stages all and opens ready PRs on a host whose settings are not known", () => {
    expect(gitSettingsOf({}, "local")).toEqual({ branch_prefix: "moonlet/", start_from: "local", archive_worktree: "remove", archive_branch: "merged", delete_remote_branch: false, warn_unpushed: true, stage_all: true, draft_prs: false, fetch_minutes: 5, fast_forward_base: false, archive_on_merge: false, archive_on_close: false, auto_fix_prs: false });
    expect(gitSettingsOf({ devbox: null }, "devbox")).toEqual({ branch_prefix: "moonlet/", start_from: "local", archive_worktree: "remove", archive_branch: "merged", delete_remote_branch: false, warn_unpushed: true, stage_all: true, draft_prs: false, fetch_minutes: 5, fast_forward_base: false, archive_on_merge: false, archive_on_close: false, auto_fix_prs: false });
  });

  it("is what the host's daemon keeps", () => {
    const devbox = { branch_prefix: "", start_from: "origin", archive_worktree: "keep", archive_branch: "ask", delete_remote_branch: true, warn_unpushed: false, stage_all: false, draft_prs: true, fetch_minutes: 0, fast_forward_base: true, archive_on_merge: true, archive_on_close: true, auto_fix_prs: true } as const;
    expect(gitSettingsOf({ devbox }, "devbox")).toEqual(devbox);
  });
});

describe("gitHosts", () => {
  it("lists This Mac, then each connected remote host by its label", () => {
    const hosts = { local: host("local", "local", false), devbox: host("devbox", "devbox", true), mini: host("mini", "studio-mini", true, "reconnecting") };
    expect(gitHosts(hosts)).toEqual([
      { id: "local", label: "This Mac" },
      { id: "devbox", label: "devbox" },
    ]);
  });

  it("is only This Mac without remote hosts", () => {
    expect(gitHosts({ local: host("local", "local", false) })).toEqual([{ id: "local", label: "This Mac" }]);
  });
});

describe("tooOldText", () => {
  it("names the host whose daemon is too old", () => {
    expect(tooOldText("devbox")).toBe("devbox's moonletd is too old for Git settings. Reinstall the helper from Hosts.");
  });
});

describe("prefixError", () => {
  it("takes what git takes in a branch name, empty included", () => {
    for (const ok of ["", "moonlet/", "marcin/", "feat/", "a.b-c_d/"]) expect(prefixError(ok)).toBe("");
  });

  it("says which characters git rejects", () => {
    for (const bad of ["my prefix/", "a~", "a^", "a:", "a?", "a*", "a[", "a\\b"]) expect(prefixError(bad)).toBe("Branch names cannot hold spaces or ~ ^ : ? * [ \\");
    for (const bad of ["a..b/", "a//", "a@{"]) expect(prefixError(bad)).toBe("Branch names cannot hold .., // or @{");
    for (const bad of ["/a", ".a", "-a"]) expect(prefixError(bad)).toBe("Start with a letter or digit.");
    for (const bad of ["team/.x/", "x.lock/", "a/b.lock/c"]) expect(prefixError(bad)).toBe("No part can start with . or end with .lock");
    expect(prefixError("a\u0007b")).toBe("Branch names cannot hold spaces or ~ ^ : ? * [ \\");
  });
});

describe("new session branches", () => {
  it("previews the prefix before a session's name", () => {
    expect(branchPreview("marcin/")).toBe("marcin/add-search-to-the-product-list");
    expect(branchPreview("")).toBe("add-search-to-the-product-list");
  });

  it("names the default start point in the composer", () => {
    expect(defaultStartLabel("main", "local")).toBe("Start from main (default)");
    expect(defaultStartLabel("develop", "origin")).toBe("Start from origin/develop (default)");
  });

  it("finds the worktrees in the daemon's data folder, or ~/.moonlet for an older daemon", () => {
    expect(worktreesFolder({ home: "/Users/alex", data_dir: "/srv/moonlet" })).toBe("/srv/moonlet/worktrees");
    expect(worktreesFolder({ home: "/Users/alex" })).toBe("/Users/alex/.moonlet/worktrees");
  });

  it("shows the worktrees folder under the user's home as ~", () => {
    expect(worktreesText("/Users/alex/.moonlet/worktrees", "/Users/alex")).toBe("~/.moonlet/worktrees/‹project›/‹session›");
    expect(worktreesText("/srv/moonlet/worktrees", "/home/alex")).toBe("/srv/moonlet/worktrees/‹project›/‹session›");
  });
});

describe("Fetch from origin (X55)", () => {
  it("offers 5 min, 15 min and Manually", () => {
    expect(fetchOptions(5)).toEqual([
      { id: "5", label: "5 min" },
      { id: "15", label: "15 min" },
      { id: "0", label: "Manually" },
    ]);
  });

  it("shows an interval set in git.toml by hand as it is", () => {
    expect(fetchOptions(10).map((o) => o.label)).toEqual(["5 min", "10 min", "15 min", "Manually"]);
    expect(fetchLabel(10)).toBe("10 min");
    expect(fetchLabel(0)).toBe("Manually");
  });
});

describe("unpushedParams", () => {
  const ws = { path: "/Users/ana/.moonlet/worktrees/shop/search", branch: "moonlet/search" };

  it("asks about the session's own branch, which archiving deletes", () => {
    expect(unpushedParams(ws, null)).toEqual({ path: "/Users/ana/.moonlet/worktrees/shop/search", branch: "moonlet/search" });
  });

  it("counts a merged PR's head as saved, since GitHub keeps it after a squash merge", () => {
    const pr = { number: 328, url: "https://github.com/1devstudio/moonlet/pull/328", state: "merged", title: "feat: check for updates", checks: [], review_decision: null, head_oid: "cd463af7f84581530cb97eafa5ccbc70c9be2646" };
    expect(unpushedParams(ws, pr)).toEqual({ path: "/Users/ana/.moonlet/worktrees/shop/search", branch: "moonlet/search", merged_head: "cd463af7f84581530cb97eafa5ccbc70c9be2646" });
    expect(unpushedParams(ws, { ...pr, state: "open" })).toEqual({ path: "/Users/ana/.moonlet/worktrees/shop/search", branch: "moonlet/search" });
  });
});

describe("the account's Git settings (X55, X127)", () => {
  it("says that a change to the account's fields counts on all Macs, where there are others", () => {
    expect(gitHeading(true)).toBe("Branches, worktrees and archiving. A change to the branch prefix or the archive settings counts on all your Macs. The rest each Mac keeps its own, so sessions an agent opens follow them too.");
    expect(gitHeading(false)).toBe("Branches, worktrees and archiving. Each host keeps its own, so sessions an agent opens follow them too.");
  });

  it("knows other Macs by a central host, or on the central host by its members", () => {
    const row = (worker: string, name: string) => ({ worker, name, heavy: false, slots: 4 });
    const alone = [row("w-mini", "studio-mini")];
    const two = [...alone, row("w-book", "Alex's MacBook Pro")];
    expect(hasOtherMacs({ account: "w-mini", central: "studio-mini" }, null)).toBe(true);
    expect(hasOtherMacs({ account: "w-mini", central: null }, two)).toBe(true);
    // Its own account, with no other Mac in it.
    expect(hasOtherMacs({ account: "w-mini", central: null }, alone)).toBe(false);
    // Not read yet, or a daemon from before accounts.
    expect(hasOtherMacs({ account: "w-mini", central: null }, null)).toBe(false);
    expect(hasOtherMacs(undefined, two)).toBe(false);
  });

  it("says above the archive settings what a change does, or where to make it", () => {
    expect(archiveHint("local", null, true)).toBe("A change here counts on all your Macs.");
    expect(archiveHint("local", null, false)).toBeNull();
    expect(archiveHint("studio", "Change these in moonlet on Studio Mini.", true)).toBe("Change these in moonlet on Studio Mini.");
    expect(archiveHint("build-box", null, true)).toBeNull();
  });

  it("shows an archive field asked of the central host as asked, waiting until it is taken over", () => {
    const g = { ...gitSettingsOf({}, "local"), asked: { delete_remote_branch: true, archive_branch: "always" } };
    const shown = gitShown(g, "studio-mini");
    expect([shown.values.delete_remote_branch, shown.values.archive_branch, shown.values.warn_unpushed]).toEqual([true, "always", true]);
    expect(shown.waiting("delete_remote_branch")).toBe("Waiting for studio-mini to take this change.");
    expect(shown.waiting("warn_unpushed")).toBeNull();
    expect(gitShown(g, null).waiting("archive_branch")).toBe("Waiting for the central host to take this change.");
    expect(gitShown(gitSettingsOf({}, "local"), "studio-mini").waiting("archive_branch")).toBeNull();
  });

  it("names the Mac to change the account's fields on, for another Mac reached over the tailnet", () => {
    const host = (kind: HostInfo["kind"], label: string) => ({ id: "studio", label, remote: kind !== "local", kind, status: "connected" }) as HostInfo;
    expect(setThereText(host("tailnet", "Studio Mini"))).toBe("Change these in moonlet on Studio Mini.");
    expect(setThereText(host("tailnet", " Studio\u202e "))).toBe("Change these in moonlet on Studio.");
    expect(setThereText(host("tailnet", " "))).toBe("Change these in moonlet on studio.");
    // Its daemon takes them from this Mac's app: its own, and one over SSH.
    expect(setThereText(host("local", "This Mac"))).toBeNull();
    expect(setThereText(host("ssh", "build-box"))).toBeNull();
    expect(setThereText(undefined)).toBeNull();
  });
});
