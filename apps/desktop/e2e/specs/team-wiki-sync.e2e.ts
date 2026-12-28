// The team wiki between two hosts in the app (X142 10b, 12). This Mac alone:
// its sync is switched on by way of the Wiki page's menu, and off at the end;
// meanwhile a name no host sends opens nothing, and a page and the whole wiki
// are purged. Then a second scratch daemon, paired here as
// `worker-link.e2e.ts` does, becomes the central host: the sync line while it
// is away, a page changed on two hosts with its other version, and a purge and a
// switch that are the central host's alone, both reached from here.

import { execFileSync } from "node:child_process";
import fs from "node:fs";
import path from "node:path";
import { $, browser, expect } from "@wdio/globals";
import { accountSnapshot, BIN_DIR, closeSettings, daemonSock, fill, openSettings, pairingLink, restoreAccount, rpc, sel, SESSION, socketRpc, world } from "../fixtures";

const w = world();
const home = path.join(w.root, "wiki-central-home");
// A short path: a Unix socket's must stay under ~104 bytes.
const sock = path.join(w.root, "wiki-central.sock");
const env = { ...w.env, MOONLET_HOME: home, MOONLET_SOCK: sock, MOONLET_MOBILE_ADDRS: "::1" };
const centralRpc = <T>(method: string, params: object = {}) => socketRpc<T>(sock, env, method, params);
/** One request to the app's own daemon, as its app. */
const appRpc = <T>(method: string, params: object = {}) => socketRpc<T>(daemonSock(w), w.env, method, params);

const header = '//header[@aria-label="Wiki"]';
const list = '//nav[@aria-label="Wiki pages"]';
const reader = '//section[@aria-label="Wiki page"]';
const heavy = '//*[@data-setting="heavy-commands"]';
const menuItem = (label: string) => `//*[@data-menu-panel]//button[normalize-space()="${label}"]`;
const dialog = (title: string) => `//div[@role="dialog"][@aria-label='${title}']`;
const wikiRow = '//nav//button[@data-team-wiki]';
const row = (page: string) => `${list}//button[@data-page="${page}"]`;

const syncRow = '//*[@data-setting="ws-wiki-sync"]';
const teamSyncRow = '//*[@data-setting="ws-team-sync"]';
const syncSwitch = `${syncRow}//button[@role="switch"]`;
const wikiMenu = `${header}//button[@title="More for the wiki"]`;

const start = () => execFileSync(path.join(BIN_DIR, "moonletd"), ["start"], { env, stdio: "pipe" });
const stop = () => {
  try {
    execFileSync(path.join(BIN_DIR, "moonlet"), ["rpc", "daemon.shutdown", "{}"], { env, stdio: "pipe" });
  } catch {
    // Already gone.
  }
};
const write = (wiki: string, page: string, text: string) => {
  fs.mkdirSync(path.dirname(path.join(wiki, page)), { recursive: true });
  fs.writeFileSync(path.join(wiki, page), text);
};
const read = (wiki: string, page: string) => (fs.existsSync(path.join(wiki, page)) ? fs.readFileSync(path.join(wiki, page), "utf8") : null);

/** Opens the wiki anew, so its list is read again. */
async function reopen() {
  await $(sel.sessionRow(SESSION)).click();
  await expect($(header)).not.toExist();
  await $(wikiRow).click();
  await expect($(header)).toBeDisplayed();
}

describe("team wiki between hosts", () => {
  let ws = "";
  let wiki = "";
  let name = "";
  let shared = { workspaces: [] as string[], sections: [] as string[] };

  before(() => {
    shared = accountSnapshot(w);
    ws = rpc<{ id: string }[]>(w, "workspace.list", {})[0].id;
    wiki = path.join(w.home, "team", ".shared", ws, "wiki");
  });

  after(async () => {
    // The app's daemon keeps its link and its hosts across specs: leave it alone and unlinked.
    if (name) {
      await openSettings("Hosts");
      if ((await $(`${heavy}//button[@role="switch"]`).getAttribute("aria-checked")) === "true") await $(`${heavy}//button[@role="switch"]`).click();
      if (await $(`button[title="Remove ${name}"]`).isExisting()) await $(`button[title="Remove ${name}"]`).click();
      if (await $(sel.confirmButton("Remove")).isExisting()) await $(sel.confirmButton("Remove")).click();
      await closeSettings();
    }
    stop();
    restoreAccount(w, shared);
    await appRpc("team.set_files", { workspace: ws, enabled: false }).catch(() => {});
    fs.rmSync(wiki, { recursive: true, force: true });
  });

  it("turns the sync on from the Wiki page's menu, which offers no purge before", async () => {
    write(wiki, "index.md", "# Index\n\nStart here.\n");
    write(wiki, "team/naming.md", "# Naming\n\nKebab case.\n");
    write(wiki, "team/Bad Name.md", "# Bad\n");
    await reopen();
    await $(row("team/naming.md")).click();
    await expect($(`${reader}//article`)).toHaveText(expect.stringContaining("Kebab case."));
    await expect($(`${reader}//button[@title="More for this page"]`)).not.toExist();
    await $(wikiMenu).click();
    await expect($(menuItem("Purge wiki…"))).toBeDisabled();
    await expect($(menuItem("Purge wiki…"))).toHaveAttribute("title", "Purge works only while wiki sync is on");
    await $(menuItem("Wiki sync settings…")).click();

    await expect($(syncRow)).toHaveText(expect.stringContaining("Off. Each host keeps its own wiki."));
    await expect($(syncSwitch)).toHaveAttribute("aria-checked", "false");
    // The team's own switch under it cannot be used yet (X127).
    await expect($(teamSyncRow)).toHaveText(expect.stringContaining("Not available yet."));
    await expect($(`${teamSyncRow}//button[@role="switch"]`)).toBeDisabled();
    await expect($(`${teamSyncRow}//button[@role="switch"]`)).toHaveAttribute("aria-checked", "false");
    await $(syncSwitch).click();
    const ask = dialog("Sync the wiki of Personal?");
    await expect($(`${ask}//button[normalize-space()="Cancel"]`)).toBeFocused();
    await expect($(ask)).toHaveText(expect.stringContaining("If a page differs between hosts, one version is kept and the other is set aside."));
    await $(`${ask}//button[normalize-space()="Cancel"]`).click();
    await expect($(syncSwitch)).toHaveAttribute("aria-checked", "false");
    await $(syncSwitch).click();
    await $(`${ask}//button[normalize-space()="Turn on sync"]`).click();
    await expect($(syncSwitch)).toHaveAttribute("aria-checked", "true");
    await expect($(syncRow)).toHaveText(expect.stringContaining("On. No other host is linked yet."));
    await closeSettings();
  });

  it("shows a name no host sends as text alone, and purges a page, then the whole wiki once its name is typed", async () => {
    await browser.waitUntil(async () => (await appRpc<{ pages: { latest?: object }[] }>("team.wiki", { workspace: ws })).pages.filter((p) => p.latest).length === 2, { timeout: 40_000, timeoutMsg: "the pages never joined the sync" });
    await reopen();

    const bad = `${list}//div[@role="group"][@aria-label="Not synced"]`;
    await expect($(bad)).toHaveText(expect.stringContaining("Not sent to other hosts because of its name, type or folder."));
    await expect($(`${bad}//button`)).not.toExist();

    await $(row("team/naming.md")).click();
    await expect($(`${reader}//article`)).toHaveText(expect.stringContaining("Kebab case."));
    await $(`${reader}//button[@title="More for this page"]`).click();
    await $(menuItem("Purge page…")).click();
    const ask = dialog('Purge "Naming"?');
    await expect($(ask)).toHaveText(expect.stringContaining("Changes to it that other hosts haven't synced yet are removed too, and no copy is kept. It can't be undone."));
    await expect($(ask)).toHaveText(expect.stringContaining("team/naming.md"));
    await expect($(`${ask}//button[normalize-space()="Cancel"]`)).toBeFocused();
    await $(`${ask}//button[normalize-space()="Purge page"]`).click();
    await expect($(ask)).not.toExist();
    await expect($(row("team/naming.md"))).not.toExist();
    await expect($(`${reader}//article`)).toHaveText(expect.stringContaining("Start here."));
    await browser.waitUntil(() => read(wiki, "team/naming.md") === null, { timeout: 30_000, timeoutMsg: "the purged page is still on disk" });

    await $(wikiMenu).click();
    await $(menuItem("Purge wiki…")).click();
    const all = dialog("Purge the whole wiki of Personal?");
    await expect($(`${all}//input[@type="text"]`)).toBeFocused();
    await expect($(all)).toHaveText(expect.stringContaining("the one listed here and any from projects this host doesn't have"));
    const go = $(`${all}//button[normalize-space()="Purge wiki"]`);
    await fill(`${all}//input[@type="text"]`, "personal");
    await expect(go).toBeDisabled();
    await fill(`${all}//input[@type="text"]`, "Personal");
    await expect(go).toBeEnabled();
    await go.click();
    await expect($(all)).not.toExist();
    await expect($(sel.text("No wiki yet"))).toBeDisplayed();
    await browser.waitUntil(() => read(wiki, "index.md") === null, { timeout: 30_000, timeoutMsg: "the purged wiki is still on disk" });
  });

  it("turns the sync off again, saying what stays", async () => {
    await $(wikiMenu).click();
    await $(menuItem("Wiki sync settings…")).click();
    // Off and disabled until its state is read: a click before that does nothing.
    await expect($(syncSwitch)).toHaveAttribute("aria-checked", "true");
    await expect($(syncSwitch)).toBeEnabled();
    await $(syncSwitch).click();
    const ask = dialog("Stop syncing the wiki of Personal?");
    await expect($(ask)).toHaveText(expect.stringContaining("Purges you already made are still carried out on every host."));
    await $(`${ask}//button[normalize-space()="Turn off sync"]`).click();
    await expect($(syncSwitch)).toHaveAttribute("aria-checked", "false");
    await expect($(syncRow)).toHaveText(expect.stringContaining("Off. Each host keeps its own wiki."));
    await closeSettings();
  });

  it("says its central host is offline, shows a page changed on two hosts with its other version, and makes the purge on the central host from here", async function () {
    // It waits for several rounds between the hosts, up to 30 s each.
    this.timeout(240_000);
    fs.mkdirSync(home, { recursive: true });
    // A fixed port, so it is found again after a restart.
    fs.writeFileSync(path.join(home, "mobile.json"), '{ "enabled": true, "port": 47391 }\n');
    start();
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

    // The account's workspaces reach the central host, which turns team files on.
    await browser.waitUntil(async () => (await centralRpc<{ id: string }[]>("workspace.list")).some((x) => x.id === ws), { timeout: 20_000, timeoutMsg: "the workspace never reached the central host" });
    await centralRpc("team.set_files", { workspace: ws, enabled: true });
    const there = path.join(home, "team", ".shared", ws, "wiki");
    write(wiki, "team/release.md", "# Release\n\nEvery Tuesday.\n");
    // Titled as its file is named, which the app shows as "Old", also before a host's index has read it.
    write(wiki, "team/old.md", "# old\n\nNo longer true.\n");
    await browser.waitUntil(() => ["team/release.md", "team/old.md"].every((p) => read(there, p) !== null), { timeout: 40_000, timeoutMsg: "the pages never reached the central host" });

    await reopen();
    await $(row("team/release.md")).click();
    await $(`${reader}//button[@title="More for this page"]`).click();
    await expect($(menuItem("Purge page…"))).toBeDisabled();
    await expect($(menuItem("Purge page…"))).toHaveAttribute("title", `Only the central host, ${name}, can purge`);

    // The central host's wiki opens on the same page, and takes the purge.
    await $(menuItem(`Open on ${name}`)).click();
    const central = `//header[@aria-label="Wiki on ${name}"]`;
    await expect($(central)).toHaveText(expect.stringContaining(`on ${name}`));
    await expect($(row("team/release.md"))).toHaveAttribute("aria-current", "page");
    await expect($(`${reader}//article`)).toHaveText(expect.stringContaining("Every Tuesday."));
    await $(row("team/old.md")).click();
    await expect($(`${reader}//article`)).toHaveText(expect.stringContaining("No longer true."));
    await $(`${reader}//button[@title="More for this page"]`).click();
    await $(menuItem("Purge page…")).click();
    const ask = dialog('Purge "Old"?');
    await expect($(ask)).toHaveText(expect.stringContaining("team/old.md"));
    await $(`${ask}//button[normalize-space()="Purge page"]`).click();
    await expect($(ask)).not.toExist();
    await browser.waitUntil(() => [wiki, there].every((dir) => read(dir, "team/old.md") === null), { timeout: 60_000, timeoutMsg: "the purged page is still on a host's disk" });
    await $(wikiRow).click();
    await expect($(header)).toBeDisplayed();
    await expect($(central)).not.toExist();

    // The switch here only says how it stands; the central host's own page has it.
    await $(wikiMenu).click();
    await $(menuItem("Wiki sync settings…")).click();
    await expect($(syncRow)).toHaveText(expect.stringContaining(`On. Only the central host, ${name}, can change this.`));
    await expect($(syncSwitch)).toBeDisabled();
    await $(`${syncRow}//button[normalize-space()="Open on ${name}"]`).click();
    await expect($(syncRow)).toHaveText(expect.stringContaining("On. Pages go to every linked host of this account."));
    await expect($(syncSwitch)).toBeEnabled();
    await closeSettings();

    stop();
    await reopen();
    await expect($(`//*[@role="status"][starts-with(normalize-space(), "${name} is offline since ")]`)).toBeDisplayed({ wait: 40_000 });

    // Both hosts change the page while they are apart.
    write(wiki, "team/release.md", "# Release\n\nEvery Wednesday.\n");
    write(there, "team/release.md", "# Release\n\nEvery Thursday.\n");
    start();
    await browser.waitUntil(async () => (await appRpc<{ pages: { two_hosts?: string }[] }>("team.wiki", { workspace: ws })).pages.some((p) => p.two_hosts), { timeout: 60_000, timeoutMsg: "the page was never marked as changed on two hosts" });
    await reopen();
    await expect($(row("team/release.md"))).toHaveText(expect.stringContaining("2 hosts"));
    await $(row("team/release.md")).click();
    const strip = `${reader}//*[@role="group"][@aria-label="Changed on two hosts"]`;
    await expect($(strip)).toHaveText(expect.stringContaining("A teammate will merge it."));
    const kept = await $(`${reader}//article`).getText();
    await $(`${strip}//button[normalize-space()="Other version"]`).click();
    await expect($(`${reader}//*[@role="group"][@aria-label="Other version, set aside"]`)).toHaveText(expect.stringContaining("read only"));
    // One version is the Wednesday one, the other the Thursday one.
    const other = await $(`${reader}//article`).getText();
    expect([kept, other].map((t) => /Every (\w+)\./.exec(t)?.[1]).sort()).toEqual(["Thursday", "Wednesday"]);
    await $(`${reader}//button[normalize-space()="Back to the kept version"]`).click();
    await expect($(strip)).toBeDisplayed();
    await expect($(`${reader}//section[@aria-label="Set-aside copies"]//button[@data-copy]`)).toBeDisplayed();
  });
});
