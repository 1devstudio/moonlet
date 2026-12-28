import { describe, expect, it } from "vitest";
import { centralHere, openOnCentral, otherHosts, otherHostShown, sameWiki, switchFailed, switchQuestion, syncRow, wikiLabel } from "./wikiSync";

const central = { central: null };
const member = { central: "studio-mini" };

describe("the row of the wiki's sync (12)", () => {
  const row = (list: Parameters<typeof syncRow>[0]["list"], account: Parameters<typeof syncRow>[0]["account"], others: number | null = 2) => syncRow({ list, account, host: "air", others });

  it("is the central host's to switch, and says what on and off mean", () => {
    expect(row({ team_files: false }, central)).toEqual({ on: false, disabled: false, hint: "Off. Each host keeps its own wiki.", central: null });
    expect(row({ team_files: true }, central)).toEqual({ on: true, disabled: false, hint: "On. Pages go to every linked host of this account.", central: null });
    expect(row({ team_files: true }, central, 0).hint).toBe("On. No other host is linked yet.");
    expect(row({ team_files: true }, central, null).hint).toBe("On. Pages go to every linked host of this account.");
  });

  it("shows the real state on another host, and names the central host that can change it", () => {
    expect(row({ team_files: true }, member)).toEqual({ on: true, disabled: true, hint: "On. Only the central host, studio-mini, can change this.", central: "studio-mini" });
    expect(row({ team_files: false }, member)).toEqual({ on: false, disabled: true, hint: "Off. Only the central host, studio-mini, can change this.", central: "studio-mini" });
    expect(row({ team_files: true, sync: { state: "offline" } }, member).hint).toBe("On when last linked. Only the central host, studio-mini, can change this.");
    expect(row({ team_files: true, sync: { state: "catching_up" } }, member).hint).toBe("On. Only the central host, studio-mini, can change this.");
  });

  it("can't be switched before the state is known, and asks for an update of a host too old to say", () => {
    expect(row(null, central)).toEqual({ on: false, disabled: true, hint: null, central: null });
    expect(row({ team_files: false }, undefined)).toEqual({ on: false, disabled: true, hint: null, central: null });
    expect(row({}, central)).toEqual({ on: false, disabled: true, hint: "Update moonlet on air to sync the wiki.", central: null });
    expect(row({}, member)).toEqual({ on: false, disabled: true, hint: "Update moonlet on air to sync the wiki.", central: null });
  });

  it("shows a host's name without the characters that turn text around", () => {
    expect(row({ team_files: true }, { central: "studio‮-mini" }).hint).toBe("On. Only the central host, studio-mini, can change this.");
  });
});

describe("the other hosts of the account", () => {
  it("are those linked now and those offline, never a cloud machine", () => {
    expect(otherHosts([{ name: "air" }, { name: "shop-1" }], [{ name: "shop-1" }], { offline_hosts: [{ host: "book", since: 0 }] })).toBe(2);
    expect(otherHosts([{ name: "shop-1" }], [{ name: "shop-1" }], {})).toBe(0);
  });
});

describe("the central host in this app", () => {
  const hosts = { local: { status: "connected" }, mini: { status: "connected" } };
  const accounts = { local: { account: "a1", central: "studio-mini" }, mini: { account: "a1", central: null } };
  const workspaces = { local: [{ id: "w1" }], mini: [{ id: "w1" }] };

  it("is the connected host of the same account with none above it that has the workspace", () => {
    expect(centralHere("local", "w1", { hosts, accounts, workspaces })).toBe("mini");
  });

  it("is none while that host is not connected, is of another account, or lacks the workspace", () => {
    expect(centralHere("local", "w1", { hosts: { ...hosts, mini: { status: "disconnected" } }, accounts, workspaces })).toBeNull();
    expect(centralHere("local", "w1", { hosts, accounts: { ...accounts, mini: { account: "a2", central: null } }, workspaces })).toBeNull();
    expect(centralHere("local", "w2", { hosts, accounts, workspaces })).toBeNull();
    expect(centralHere("local", "w1", { hosts: { local: { status: "connected" } }, accounts, workspaces })).toBeNull();
  });
});

describe("the way to the central host's wiki from a menu whose purge is disabled", () => {
  it("names the central host, as the disabled purge does, and opens it where this app reaches it", () => {
    expect(openOnCentral({ team_files: true }, member, "mini")).toEqual({ label: "Open on studio-mini", host: "mini" });
    expect(openOnCentral({}, member, "mini")).toEqual({ label: "Open on studio-mini", host: "mini" });
    expect(openOnCentral({ team_files: true }, { central: "studio\u202e-mini" }, "mini")?.label).toBe("Open on studio-mini");
  });

  it("is not there while this app does not reach that host, while the sync is off, or on the central host", () => {
    expect(openOnCentral({ team_files: true }, member, null)).toBeNull();
    expect(openOnCentral({ team_files: false }, member, "mini")).toBeNull();
    expect(openOnCentral({ team_files: true }, central, "mini")).toBeNull();
    expect(openOnCentral({ team_files: true }, undefined, "mini")).toBeNull();
  });
});

describe("whose wiki the page shows", () => {
  it("is said only of another host's, by its label", () => {
    expect(otherHostShown("local", "air")).toBeNull();
    expect(otherHostShown("mini", "studio-mini")).toBe("studio-mini");
    expect(otherHostShown("mini", "studio\u202e-mini")).toBe("studio-mini");
    expect(otherHostShown("mini", undefined)).toBe("mini");
  });

  it("is in the header's accessible name", () => {
    expect(wikiLabel(null)).toBe("Wiki");
    expect(wikiLabel("studio-mini")).toBe("Wiki on studio-mini");
  });
});

describe("the sidebar's Wiki row", () => {
  const accounts = { local: { account: "a1" }, mini: { account: "a1" }, shop: { account: "a2" } };
  const row = { host: "local", id: "w1" };

  it("is marked while the workspace's wiki shows, also as another host of the account has it", () => {
    expect(sameWiki({ host: "local", workspace: "w1" }, row, accounts)).toBe(true);
    expect(sameWiki({ host: "mini", workspace: "w1" }, row, accounts)).toBe(true);
    expect(sameWiki({ host: "local", workspace: "w1" }, row, {})).toBe(true);
  });

  it("is not for another workspace, another account or none open", () => {
    expect(sameWiki({ host: "mini", workspace: "w2" }, row, accounts)).toBe(false);
    expect(sameWiki({ host: "shop", workspace: "w1" }, row, accounts)).toBe(false);
    expect(sameWiki({ host: "mini", workspace: "w1" }, row, {})).toBe(false);
    expect(sameWiki(null, row, accounts)).toBe(false);
  });
});

describe("the questions of the switch (12)", () => {
  it("asks before it turns on, and says where the pages go", () => {
    expect(switchQuestion(true, "Personal", {})).toEqual({
      title: "Sync the wiki of Personal?",
      message:
        "All its pages, and later changes, go to every linked host of this account, including hosts you link later. Teammates on those hosts can read and change them. Cloud machines don't get them.\n\nIf a page differs between hosts, one version is kept and the other is set aside.",
      action: "Turn on sync",
      start: "cancel",
    });
  });

  it("asks before it turns off, and says what stays and what is still carried out", () => {
    expect(switchQuestion(false, "Personal", {})).toEqual({
      title: "Stop syncing the wiki of Personal?",
      message:
        "Pages already on each host stay there. From then on, changes stay on the host where they're made.\n\nTo remove pages from other hosts, purge them before you turn this off. Purges you already made are still carried out on every host.",
      action: "Turn off sync",
      start: "cancel",
    });
  });

  it("names a host that is offline when it turns off, and counts more than one", () => {
    const last = (...hosts: string[]) => (switchQuestion(false, "Personal", { offline_hosts: hosts.map((host) => ({ host, since: 0 })) }).message as string).split("\n\n")[2];
    expect(last("studio-mini")).toBe("studio-mini is offline. It stops syncing, and carries out those purges, when it's back.");
    expect(last("studio-mini", "air")).toBe("2 hosts are offline. They stop syncing, and carry out those purges, when they're back.");
    expect(last()).toBeUndefined();
  });

  it("says why a switch failed", () => {
    expect(switchFailed(true, "no link")).toBe("Couldn't turn on wiki sync: no link");
    expect(switchFailed(false, "no link")).toBe("Couldn't turn off wiki sync: no link");
  });
});

describe("the row and questions of team sync (X127)", () => {
  const row = (list: Parameters<typeof syncRow>[0]["list"], account: Parameters<typeof syncRow>[0]["account"], others: number | null = 2) => syncRow({ list, account, host: "air", others }, "team");

  it("reads team_sync, not team files, and is the central host's to switch", () => {
    expect(row({ team_files: true, team_sync: false }, central)).toEqual({ on: false, disabled: false, hint: "Off. Each host keeps its own teammates.", central: null });
    expect(row({ team_files: false, team_sync: true }, central)).toEqual({ on: true, disabled: false, hint: "On. Teammates are the same on every linked host of this account.", central: null });
    expect(row({ team_sync: true }, central, 0).hint).toBe("On. No other host is linked yet.");
    expect(row({ team_sync: true }, member)).toEqual({ on: true, disabled: true, hint: "On. Only the central host, studio-mini, can change this.", central: "studio-mini" });
    expect(row({ team_files: true }, central)).toEqual({ on: false, disabled: true, hint: "Update moonlet on air to sync the team.", central: null });
  });

  it("is off and cannot be used, on any host, where the daemon says it is not available", () => {
    const locked = { on: false, disabled: true, hint: "Not available yet.", central: null };
    expect(row({ team_files: true, team_sync: false, team_sync_available: false }, central)).toEqual(locked);
    expect(row({ team_files: true, team_sync: true, team_sync_available: false }, member)).toEqual(locked);
    expect(row({ team_sync: false, team_sync_available: false }, undefined)).toEqual(locked);
    expect(row({ team_sync: false, team_sync_available: true }, central).hint).toBe("Off. Each host keeps its own teammates.");
    expect(syncRow({ list: { team_files: true, team_sync: false, team_sync_available: false }, account: central, host: "air", others: 2 }, "wiki")).toEqual({ on: true, disabled: false, hint: "On. Pages go to every linked host of this account.", central: null });
  });

  it("asks before it turns on, and says that what a teammate wrote, secrets included, reaches every Mac", () => {
    expect(switchQuestion(true, "Personal", {}, "team")).toEqual({
      title: "Sync the team of Personal?",
      message:
        "Each host's teammates of Personal, with their profiles, routines and memory, become the same on every linked host of this account, including hosts you link later. Each teammate still runs on one host, its home.\n\nWhat a teammate wrote into its folder, pasted secrets included, then reaches every Mac. Cloud machines don't get it.",
      action: "Turn on sync",
      start: "cancel",
    });
  });

  it("asks before it turns off, and says what each host keeps", () => {
    expect(switchQuestion(false, "Personal", { offline_hosts: [{ host: "air", since: 0 }] }, "team")).toEqual({
      title: "Stop syncing the team of Personal?",
      message: "Each host keeps the teammates it runs, as its own. The others are no longer listed there, and their folders stay on disk.",
      action: "Turn off sync",
      start: "cancel",
    });
    expect(switchFailed(true, "no link", "team")).toBe("Couldn't turn on team sync: no link");
  });
});
