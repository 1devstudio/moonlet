// The Team page across two hosts (X127, Step 2). A second scratch daemon,
// paired here as `team-wiki-sync.e2e.ts` does, becomes the central host and
// turns team sync on. A teammate hired there shows in this app's Team section,
// on its page and in the team overview with "Runs on <host>", and a teammate
// hired here shows on the central host with its home. Letting go on the
// central host removes the teammate from this app. Team sync is locked but in
// `pnpm e2e:team-sync`, so `pnpm e2e` skips it; what the locked switch shows is
// in `team-wiki-sync.e2e.ts`.

import { execFileSync } from "node:child_process";
import fs from "node:fs";
import path from "node:path";
import { $, browser, expect } from "@wdio/globals";
import { accountSnapshot, BIN_DIR, closeSettings, daemonSock, fill, openSettings, pairingLink, restoreAccount, rpc, sel, socketRpc, world } from "../fixtures";

const w = world();
const home = path.join(w.root, "team-central-home");
// A short path: a Unix socket's must stay under ~104 bytes.
const sock = path.join(w.root, "team-central.sock");
const env = { ...w.env, MOONLET_HOME: home, MOONLET_SOCK: sock, MOONLET_MOBILE_ADDRS: "::1" };
const centralRpc = <T>(method: string, params: object = {}) => socketRpc<T>(sock, env, method, params);
/** One request to the app's own daemon, as its app. */
const appRpc = <T>(method: string, params: object = {}) => socketRpc<T>(daemonSock(w), w.env, method, params);

interface Teammate {
  id: string;
  name: string;
  runs_here?: boolean;
  home_name?: string | null;
  home_wait?: unknown;
}

const heavy = '//*[@data-setting="heavy-commands"]';
const teamRow = (name: string) => `//section[@aria-label="Team"]//div[@role="button"][@data-teammate="${name}"]`;
const overviewRow = (name: string) => `//table[@aria-label="Teammates"]//tr[@data-teammate="${name}"]`;

const start = () => execFileSync(path.join(BIN_DIR, "moonletd"), ["start"], { env, stdio: "pipe" });
const stop = () => {
  try {
    execFileSync(path.join(BIN_DIR, "moonlet"), ["rpc", "daemon.shutdown", "{}"], { env, stdio: "pipe" });
  } catch {
    // Already gone.
  }
};

(w.env.MOONLET_TEST_TEAM_SYNC ? describe : describe.skip)("team across two hosts", () => {
  let ws = "";
  // The link's host: the central host's network name, for the Hosts selectors.
  let name = "";
  // The central host's own name on the account, as its `worker.settings` lists it first.
  let centralName = "";
  let shared = { workspaces: [] as string[], sections: [] as string[] };

  before(() => {
    shared = accountSnapshot(w);
    ws = rpc<{ id: string }[]>(w, "workspace.list", {})[0].id;
  });

  after(async () => {
    // The app's daemon keeps its link and its hosts across specs: leave it alone and unlinked.
    for (const t of await appRpc<Teammate[]>("team.list").catch(() => [] as Teammate[])) await centralRpc("team.let_go", { id: t.id }).catch(() => {});
    await centralRpc("team.set_sync", { workspace: ws, enabled: false }).catch(() => {});
    if (name) {
      await openSettings("Hosts");
      if ((await $(`${heavy}//button[@role="switch"]`).getAttribute("aria-checked")) === "true") await $(`${heavy}//button[@role="switch"]`).click();
      if (await $(`button[title="Remove ${name}"]`).isExisting()) await $(`button[title="Remove ${name}"]`).click();
      if (await $(sel.confirmButton("Remove")).isExisting()) await $(sel.confirmButton("Remove")).click();
      await closeSettings();
    }
    stop();
    restoreAccount(w, shared);
  });

  it("shows a teammate hired on the central host with where it runs, once the central host turns team sync on", async function () {
    // It waits for rounds between the hosts, up to 30 s each.
    this.timeout(240_000);
    fs.mkdirSync(home, { recursive: true });
    // A fixed port, so it is found again after a restart.
    fs.writeFileSync(path.join(home, "mobile.json"), '{ "enabled": true, "port": 47392 }\n');
    start();
    centralName = (await centralRpc<{ name: string }[]>("worker.settings"))[0].name;
    const link = await pairingLink(sock, env);
    name = new URL(link).searchParams.get("host")!;
    const host = `//*[@data-setting="host-${name}"]`;
    await openSettings("Hosts");
    await $(sel.settingsButton("Add host")).click();
    await fill('//div[@role="dialog"][@aria-label="Add host"]//input', link);
    await $('//div[@role="dialog"][@aria-label="Add host"]//button[normalize-space()="Add"]').click();
    await $(`${host}//*[starts-with(normalize-space(), "Connected · moonletd ")]`).waitForExist({ timeout: 20_000 });
    await $(`${host}//button[normalize-space()="Make central host"]`).click();
    await $(`${heavy}//button[@role="switch"]`).click();
    await $(`${heavy}//*[starts-with(normalize-space(), "Linked to ${name} since ")]`).waitForExist({ timeout: 20_000 });
    await closeSettings();

    // The account's workspaces reach the central host, which turns team sync on and hires.
    await browser.waitUntil(async () => (await centralRpc<{ id: string }[]>("workspace.list")).some((x) => x.id === ws), { timeout: 20_000, timeoutMsg: "the workspace never reached the central host" });
    expect(await centralRpc("team.set_sync", { workspace: ws, enabled: true })).toBe(true);
    await centralRpc("team.hire", { workspace: ws, name: "Wren", role: "Docs", all_projects: true });

    // This Mac lists it, as one that runs on the central host.
    await browser.waitUntil(async () => (await appRpc<Teammate[]>("team.list")).some((t) => t.name === "Wren"), { timeout: 60_000, timeoutMsg: "the teammate never reached this Mac" });
    const wren = (await appRpc<Teammate[]>("team.list")).find((t) => t.name === "Wren")!;
    expect([wren.runs_here, wren.home_name]).toEqual([false, centralName]);

    await expect($(teamRow("Wren"))).toBeDisplayed({ wait: 30_000 });
    await expect($(teamRow("Wren"))).toHaveText(expect.stringContaining("Docs"));
    await $(teamRow("Wren")).click();
    await expect($('//header[@aria-label="Teammate"]//h1')).toHaveText("Wren");
    // Its chat is not started here: the page says where it runs.
    await expect($(sel.text(`Runs on ${centralName}`))).toBeDisplayed({ wait: 30_000 });
    await expect($(sel.text("Starting Wren…"))).not.toExist();

    // The team overview says the same, on the teammate's row.
    await $('//section[@aria-label="Team"]//button[@title="Team overview"]').click();
    await expect($(overviewRow("Wren"))).toHaveText(expect.stringContaining(`Runs on ${centralName}`), { wait: 30_000 });
  });

  it("lists a teammate hired on this Mac on the central host, with this Mac as its home", async function () {
    this.timeout(120_000);
    const hired = rpc<Teammate>(w, "team.hire", { workspace: ws, name: "Quill", role: "QA", all_projects: true });
    await browser.waitUntil(async () => (await centralRpc<Teammate[]>("team.list")).some((t) => t.id === hired.id), { timeout: 60_000, timeoutMsg: "the teammate never reached the central host" });
    const there = (await centralRpc<Teammate[]>("team.list")).find((t) => t.id === hired.id)!;
    expect(there.runs_here).toBe(false);
    // The central host says where it runs: this Mac, or that it waits for its home to be confirmed.
    expect(there.home_name != null || there.home_wait != null).toBe(true);
  });

  it("removes a teammate let go on the central host from this Mac", async function () {
    this.timeout(120_000);
    const wren = (await appRpc<Teammate[]>("team.list")).find((t) => t.name === "Wren")!;
    await centralRpc("team.let_go", { id: wren.id });
    await browser.waitUntil(async () => !(await appRpc<Teammate[]>("team.list")).some((t) => t.name === "Wren"), { timeout: 60_000, timeoutMsg: "the let-go never reached this Mac" });
    await expect($(teamRow("Wren"))).not.toExist({ wait: 30_000 });
    await expect($(overviewRow("Wren"))).not.toExist();
  });
});
