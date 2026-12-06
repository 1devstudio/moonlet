// A host on the tailnet (X57): a second scratch daemon plays the remote host,
// listening on loopback instead of a Tailscale address. The spec starts a
// pairing there as its app would; the app pairs with it from Settings ›
// Hosts, connects, offers it for new projects, and on Remove the host
// forgets this Mac.
// The token goes to the app's secret store (the Keychain; in e2e builds
// `secrets.json`), and `app-hosts.json` keeps only its hash.

import { execFileSync } from "node:child_process";
import { mkdirSync, readFileSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { $, browser, expect } from "@wdio/globals";
import { BIN_DIR, closeSettings, fill, openSettings, pairingLink, sel, socketRpc, world } from "../fixtures";

const w = world();
const home = join(w.root, "remote-home");
// A short path: a Unix socket's must stay under ~104 bytes.
const sock = join(w.root, "remote.sock");
const env = { ...w.env, MOONLET_HOME: home, MOONLET_SOCK: sock };
const dialog = '//div[@role="dialog"][@aria-label="Add host"]';

type SavedHost = { id: string; device_id: string; addrs: string[]; token: string; token_sha256?: string };
/** The app's tailnet hosts as `app-hosts.json` keeps them. */
const savedHosts = (): SavedHost[] => JSON.parse(readFileSync(join(w.home, "app-hosts.json"), "utf8")).tailnet;
/** The e2e build's secret store, in place of the Keychain (X91). */
const secrets = (): Record<string, string> => JSON.parse(readFileSync(join(w.home, "secrets.json"), "utf8"));

/** One request to the remote daemon over its socket, as any client may send it. */
const remoteRpc = <T>(method: string, params: object = {}) => socketRpc<T>(sock, env, method, params);

describe("tailnet host", () => {
  let name = "";

  before(() => {
    mkdirSync(home, { recursive: true });
    writeFileSync(join(home, "mobile.json"), '{ "enabled": true, "port": 0 }\n');
    execFileSync(join(BIN_DIR, "moonletd"), ["start"], { env, stdio: "pipe" });
  });

  after(async () => {
    try {
      execFileSync(join(BIN_DIR, "moonlet"), ["rpc", "daemon.shutdown", "{}"], { env, stdio: "pipe" });
    } catch {
      // Already gone.
    }
    if (await $(sel.settings).isExisting()) await closeSettings();
  });

  it("pairs with a pasted link and connects", async () => {
    const link = await pairingLink(sock, env);
    name = new URL(link).searchParams.get("host")!;

    await openSettings("Hosts");
    await $(sel.settingsButton("Add host")).click();
    await expect($(dialog)).toBeDisplayed();
    await fill(`${dialog}//input`, link);
    await $(`${dialog}//button[normalize-space()="Add"]`).click();

    const row = `//*[@data-setting="host-${name}"]`;
    await $(`${row}//*[starts-with(normalize-space(), "Connected · moonletd ")]`).waitForExist({ timeout: 20000 });
    await expect($(`${row}//*[normalize-space()="Tailnet"]`)).toBeDisplayed();
    await expect($(`${row}//button[starts-with(normalize-space(), "Install helper")]`)).not.toBeExisting();
    await expect($(`${row}//button[starts-with(normalize-space(), "Reinstall helper")]`)).not.toBeExisting();
    await expect($(dialog)).not.toBeExisting();
    const devices = await remoteRpc<{ devices: { name: string; kind: string }[] }>("mobile.status");
    expect(devices.devices.map((d) => d.kind)).toEqual(["desktop"]);

    const [saved] = savedHosts();
    expect(saved.token).toEqual("");
    expect(saved.token_sha256).toMatch(/^[0-9a-f]{64}$/);
    const kept = JSON.parse(secrets()[`host:${saved.id}:${saved.device_id}`]) as { token: string; addrs: string[] };
    expect(kept.token).toMatch(/^.{16,}$/);
    expect(kept.addrs).toEqual(saved.addrs);
  });

  it("offers it for new projects", async () => {
    await closeSettings();
    await browser.execute(() =>
      (document.activeElement ?? document.body).dispatchEvent(new KeyboardEvent("keydown", { key: "k", code: "KeyK", metaKey: true, bubbles: true, cancelable: true })),
    );
    await fill('//div[@role="dialog"][@aria-label="Run action"]//input', "Add project");
    await browser.execute(() => (document.activeElement ?? document.body).dispatchEvent(new KeyboardEvent("keydown", { key: "Enter", code: "Enter", bubbles: true, cancelable: true })));
    const host = `//div[@role="dialog"]//label[span[normalize-space()="Host"]]//select/option[normalize-space()=${JSON.stringify(name)}]`;
    await expect($(host)).toBeExisting();
    await $('//div[@role="dialog"]//button[normalize-space()="Cancel"]').click();
  });

  it("refuses a second host with the same name", async () => {
    const link = await pairingLink(sock, env);
    await openSettings("Hosts");
    await $(sel.settingsButton("Add host")).click();
    await fill(`${dialog}//input`, link);
    await $(`${dialog}//button[normalize-space()="Add"]`).click();
    await expect($(`${dialog}//*[@role="alert"][normalize-space()=${JSON.stringify(`A host named ${name} already exists.`)}]`)).toBeDisplayed();
    await $(`${dialog}//button[normalize-space()="Cancel"]`).click();
  });

  it("removes it, and the host forgets this Mac", async () => {
    const [saved] = savedHosts();
    await $(`button[title="Remove ${name}"]`).click();
    await expect($(`//*[@data-setting="host-${name}"]`)).not.toBeExisting();
    await browser.waitUntil(async () => (await remoteRpc<{ devices: unknown[] }>("mobile.status")).devices.length === 0, {
      timeout: 10000,
      timeoutMsg: "the host still lists this Mac",
    });
    expect(Object.keys(secrets())).not.toContain(`host:${saved.id}:${saved.device_id}`);
  });
});
