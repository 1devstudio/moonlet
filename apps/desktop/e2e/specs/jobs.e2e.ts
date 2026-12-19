// The Jobs tab (X62): a routed command is a job of its session, listed with
// its output, opened as a tab, and stopped from the panel. It has a project of
// its own: an approval of heavy commands is kept for good, by project, and
// routing.e2e.ts needs e2e-repo without one.

import { execFileSync, spawn } from "node:child_process";
import { chmodSync, mkdirSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { $, browser, expect } from "@wdio/globals";
import { BIN_DIR, CONFIG, daemonSock, rpc, sel, socketRpc, world } from "../fixtures";

const w = world();
const repo = join(w.root, "jobs-repo");
const SESSION = "Build the shop";
const panel = '//*[@id="right-tabpanel"]';
const row = (command: string) => `${panel}//div[@role="button"][@data-job=${JSON.stringify(command)}]`;
const HEAVY = `${CONFIG}\n[heavy]\ncommands = ["./job.sh"]\n`;

const JOB = `#!/bin/sh
echo "built 3 files"
echo "warn: slow disk" >&2
if [ "$1" = slow ]; then sleep 60; fi
`;

let project: { id: string };
let session: { id: string; path: string };

/** Runs \`./job.sh\` in the session as Claude Code's hook has it run, and gives its exit status. */
function runJob(...args: string[]): Promise<number | null> {
  const child = spawn(join(BIN_DIR, "moonlet"), ["exec", "--tool-use", "toolu_e2e", "--", "./job.sh", ...args], {
    cwd: session.path,
    env: { ...w.env, MOONLET_SESSION: session.id },
    stdio: "ignore",
  });
  return new Promise((resolve) => child.on("exit", (code) => resolve(code)));
}

const jsClick = (xpath: string) =>
  browser.execute((x) => {
    const el = document.evaluate(x, document, null, XPathResult.FIRST_ORDERED_NODE_TYPE, null).singleNodeValue as HTMLElement | null;
    el?.click();
    return !!el;
  }, xpath);

describe("jobs", () => {
  before(async () => {
    // The worktree's own config decides what is routed; the project's is what gets approved.
    mkdirSync(join(repo, ".moonlet"), { recursive: true });
    writeFileSync(join(repo, ".moonlet", "config.toml"), HEAVY);
    writeFileSync(join(repo, "job.sh"), JOB);
    chmodSync(join(repo, "job.sh"), 0o755);
    const git = (...args: string[]) => execFileSync("git", args, { cwd: repo, env: w.env, stdio: "pipe" });
    git("init", "-q", "-b", "main");
    git("add", "-A");
    git("-c", "user.email=e2e@moonlet.test", "-c", "user.name=e2e", "commit", "-qm", "init");
    project = rpc<{ id: string }>(w, "project.add", { path: repo });
    session = rpc<{ id: string; path: string }>(w, "session.create", { project_id: project.id, name: SESSION, agent: "none" });
    // Only the app approves (X62), so through the app's own connection.
    const approved = await browser.executeAsync((project: string, done: (r: unknown) => void) => {
      const tauri = (window as unknown as { __TAURI__: { core: { invoke(cmd: string, args: object): Promise<unknown> } } }).__TAURI__;
      tauri.core.invoke("rpc", { host: "local", method: "heavy.approve", params: { project, commands: ["./job.sh"], env: [] } }).then(
        () => done(true),
        (e) => done(String(e?.message ?? e)),
      );
    }, project.id);
    expect(approved).toBe(true);
    await $(sel.sessionRow(SESSION)).click();
  });

  after(() => {
    if (session) rpc(w, "session.archive", { id: session.id });
    if (project) rpc(w, "project.remove", { id: project.id });
  });

  it("the Jobs tab lists the job and opens its output", async () => {
    expect(await runJob()).toBe(0);
    await browser.waitUntil(() => jsClick('//button[@id="right-tab-jobs"]'), { timeoutMsg: "the Jobs tab never showed" });
    await expect($('//button[@id="right-tab-jobs"]//span[normalize-space()="1"]')).toBeDisplayed();
    await expect($(`${row("./job.sh")}//span[contains(normalize-space(), "exit 0")]`)).toBeDisplayed();
    await jsClick(row("./job.sh"));
    await expect($(`${panel}//*[@data-job-output]//div[normalize-space()="built 3 files"]`)).toBeDisplayed();
    await expect($(`${panel}//*[@data-job-output]//div[normalize-space()="warn: slow disk"]`)).toBeDisplayed();
    // ↗ opens it as a session tab, with stderr apart.
    await jsClick(`${panel}//button[@title="Open as a tab"]`);
    const view = '//*[@data-job-view="./job.sh"]';
    await expect($(`${view}//*[@data-job-output]//span[normalize-space()="built 3 files"]`)).toBeDisplayed();
    await jsClick(`${view}//button[@role="radio"][starts-with(normalize-space(), "stderr")]`);
    await expect($(`${view}//*[@data-job-output]//span[normalize-space()="built 3 files"]`)).not.toBeExisting();
    await expect($(`${view}//*[@data-job-output]//span[normalize-space()="warn: slow disk"]`)).toBeDisplayed();
    await jsClick(`${panel}//button[normalize-space()="Jobs"]`);
  });

  it("Stop ends a running job", async () => {
    const exit = runJob("slow");
    await expect($(`${row("./job.sh slow")}//span[starts-with(normalize-space(), "Running on ")]`)).toBeDisplayed();
    await jsClick(row("./job.sh slow"));
    await expect($(`${panel}//*[normalize-space()="Changes made so far still come back."]`)).toBeDisplayed();
    await jsClick(`${panel}//button[normalize-space()="Stop"]`);
    // The agent's command ends as stopped from the panel.
    expect(await exit).toBe(143);
    await jsClick(`${panel}//button[normalize-space()="Jobs"]`);
    await expect($(`${row("./job.sh slow")}//span[starts-with(normalize-space(), "Stopped")]`)).toBeDisplayed();
  });

  it("lists a line with a heavy command that stayed on the session's host, and why", async () => {
    // As the hook asks for a line it cannot route as written.
    const routed = await socketRpc<{ route: boolean; reason: string }>(daemonSock(w), w.env, "exec.route", {
      session: session.id,
      command: "./job.sh; git status",
      cwd: session.path,
      lines: true,
    });
    expect(routed).toMatchObject({ route: false, reason: "form" });
    const stayed = `${panel}//div[@data-stayed="./job.sh; git status"]`;
    await expect($(`${stayed}//div[normalize-space()="Ran on the session's host, not on a worker: it runs a second command"]`)).toBeDisplayed();
  });
});
