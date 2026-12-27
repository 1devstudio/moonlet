// Settings › Git (X55): a change is kept by the host's daemon, and the
// dialogs it names start the way it says.

import { $, browser, expect } from "@wdio/globals";
import { execFileSync } from "node:child_process";
import { chmodSync, existsSync, mkdirSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { choose, closeSettings, fill, openSettings, projectId, rpc, sel, SESSION, world } from "../fixtures";

const w = world();
const drafts = sel.settingsSwitch("Open pull requests as drafts");
const prDialog = '//div[@role="dialog"][.//*[normalize-space()="Create pull request"]]';

async function press(key: string, code: string, mods: { metaKey?: boolean; shiftKey?: boolean } = {}) {
  await browser.execute(
    (k: string, c: string, m: object) =>
      (document.activeElement ?? document.body).dispatchEvent(new KeyboardEvent("keydown", { key: k, code: c, bubbles: true, cancelable: true, ...m })),
    key,
    code,
    mods,
  );
}

describe("Git settings", () => {
  after(() => {
    rpc(w, "git.set_settings", { draft_prs: false, branch_prefix: "moonlet/", archive_branch: "merged", archive_on_merge: false, archive_on_close: false });
  });

  it("is a page of the App group", async () => {
    await openSettings("Git");
    await expect($('//h1[normalize-space()="Git"]')).toBeDisplayed();
    await expect($(sel.text("Commits and pull requests"))).toBeDisplayed();
  });

  it("keeps a change in the host's daemon", async () => {
    await expect($(drafts)).toHaveAttribute("aria-checked", "false");
    await $(drafts).click();
    await expect($(drafts)).toHaveAttribute("aria-checked", "true");
    await browser.waitUntil(() => rpc<{ draft_prs: boolean }>(w, "git.settings", {}).draft_prs, { timeoutMsg: "the daemon never got draft_prs" });
    await closeSettings();
  });

  it("refuses a branch prefix git would reject", async () => {
    await openSettings("Git");
    await fill(sel.settingsField("Branch prefix"), "my prefix/");
    await expect($(sel.text("Branch names cannot hold spaces or ~ ^ : ? * [ \\"))).toBeDisplayed();
    await browser.keys(["Enter"]);
    expect(rpc<{ branch_prefix: string }>(w, "git.settings", {}).branch_prefix).toBe("moonlet/");
  });

  it("names new sessions' branches with the saved prefix", async () => {
    await fill(sel.settingsField("Branch prefix"), "e2e/");
    await expect($(sel.text("e2e/add-search-to-the-product-list"))).toBeDisplayed();
    await browser.keys(["Enter"]);
    await browser.waitUntil(() => rpc<{ branch_prefix: string }>(w, "git.settings", {}).branch_prefix === "e2e/", { timeoutMsg: "the prefix was never saved" });
    const s = rpc<{ id: string; branch: string }>(w, "session.create", { project_id: projectId(w), name: "Prefixed", agent: "none" });
    rpc(w, "session.archive", { id: s.id, delete_branch: true });
    expect(s.branch).toBe("e2e/prefixed");
    await closeSettings();
  });

  it("keeps how often projects fetch from origin", async () => {
    await openSettings("Git");
    await $(sel.settingsOption("Fetch from origin", "Manually")).click();
    await browser.waitUntil(() => rpc<{ fetch_minutes: number }>(w, "git.settings", {}).fetch_minutes === 0, { timeoutMsg: "Manually was never saved" });
    await $(sel.settingsOption("Fetch from origin", "5 min")).click();
    await browser.waitUntil(() => rpc<{ fetch_minutes: number }>(w, "git.settings", {}).fetch_minutes === 5, { timeoutMsg: "5 min was never saved" });
    await closeSettings();
  });

  it("archives as the Local branch setting says, without asking", async () => {
    await openSettings("Git");
    await choose(sel.settingsField("Local branch"), "always");
    await expect($(sel.text("Deleted with git branch -D, merged or not."))).toBeDisplayed();
    await browser.waitUntil(() => rpc<{ archive_branch: string }>(w, "git.settings", {}).archive_branch === "always", { timeoutMsg: "Always delete was never saved" });
    await closeSettings();

    const s = rpc<{ branch: string }>(w, "session.create", { project_id: projectId(w), name: "Throwaway", agent: "none" });
    await $(sel.sessionRow("Throwaway")).click();
    await $('button[title="More"]').click();
    await $(sel.button("Archive session…")).click();
    await expect($(sel.text('Archive "Throwaway"? Its terminals stop and the worktree folder is removed. The branch is deleted too.'))).toBeDisplayed();
    await expect($(`${sel.confirm("Archive session")}//input[@type="checkbox"]`)).not.toBeExisting();
    // It opens at once and can be confirmed once the host was asked (X55).
    await expect($(sel.confirmButton("Archive"))).toBeEnabled();
    await $(sel.confirmButton("Archive")).click();
    await expect($(sel.sessionRow("Throwaway"))).not.toBeExisting({ wait: 15_000 });
    await browser.waitUntil(() => execFileSync("git", ["-C", w.repo, "branch", "--list", s.branch], { encoding: "utf8" }).trim() === "", { timeoutMsg: "the branch is still there" });
    // Specs share the daemon: put the default back at once (confirm-modal asks).
    rpc(w, "git.set_settings", { archive_branch: "merged" });
  });

  it("warns before archiving work that is only on this Mac", async () => {
    const s = rpc<{ path: string; branch: string }>(w, "session.create", { project_id: projectId(w), name: "Unpushed", agent: "none" });
    writeFileSync(join(s.path, "notes.md"), "draft\n");
    await $(sel.sessionRow("Unpushed")).click();
    await $('button[title="More"]').click();
    await $(sel.button("Archive session…")).click();
    const box = `${sel.confirm("Archive session")}//*[@role="group"][@aria-label="This work is only on this Mac"]`;
    await expect($(box)).toBeDisplayed();
    await expect($(`${box}//*[normalize-space()="? notes.md"]`)).toBeExisting();
    await expect($(`${box}//*[normalize-space()="1 uncommitted file"]`)).toBeDisplayed();
    await expect($(sel.confirmButton("Push, then archive"))).toBeDisabled();
    await $(sel.confirmButton("Archive anyway")).click();
    await expect($(sel.sessionRow("Unpushed"))).not.toBeExisting({ wait: 15_000 });
  });

  it("keeps archiving when a pull request merges, and closed ones only under it (X116)", async () => {
    const onMerge = sel.settingsSwitch("Archive when its pull request merges");
    const onClose = sel.settingsSwitch("Also when its pull request is closed without merging");
    await openSettings("Git");
    await expect($(onMerge)).toHaveAttribute("aria-checked", "false");
    await expect($(onClose)).toBeDisabled();
    await $(onMerge).click();
    await browser.waitUntil(() => rpc<{ archive_on_merge: boolean }>(w, "git.settings", {}).archive_on_merge, { timeoutMsg: "the daemon never got archive_on_merge" });
    await expect($(onClose)).toBeEnabled();
    await $(onClose).click();
    await browser.waitUntil(() => rpc<{ archive_on_close: boolean }>(w, "git.settings", {}).archive_on_close, { timeoutMsg: "the daemon never got archive_on_close" });
    await closeSettings();
    await openSettings("Git");
    await expect($(onMerge)).toHaveAttribute("aria-checked", "true");
    await expect($(onClose)).toHaveAttribute("aria-checked", "true");
    rpc(w, "git.set_settings", { archive_on_merge: false, archive_on_close: false });
    await closeSettings();
  });

  it("starts Create pull request as a draft", async () => {
    await $(sel.sessionRow(SESSION)).click();
    await press("P", "KeyP", { metaKey: true, shiftKey: true });
    await expect($(prDialog)).toBeDisplayed();
    await expect($(`${prDialog}//label[contains(normalize-space(), "Draft")]/input`)).toBeSelected();
    await $(`${prDialog}//button[normalize-space()="Cancel"]`).click();
    await expect($(prDialog)).not.toBeExisting();
  });

  it("starts Commit without staging everything when switched off", async () => {
    await openSettings("Git");
    await $(sel.settingsSwitch("Stage all changes before committing")).click();
    await browser.waitUntil(() => !rpc<{ stage_all: boolean }>(w, "git.settings", {}).stage_all, { timeoutMsg: "stage_all was never saved" });
    await closeSettings();
    await $(sel.sessionRow(SESSION)).click();
    await press("k", "KeyK", { metaKey: true });
    await fill('//div[@role="dialog"][@aria-label="Run action"]//input', "commit");
    await press("Enter", "Enter");
    const commit = '//div[@role="dialog"][.//*[normalize-space()="Commit changes"]]';
    await expect($(commit)).toBeDisplayed();
    await expect($(`${commit}//label[contains(normalize-space(), "Stage all changes first")]/input`)).not.toBeSelected();
    await $(`${commit}//button[normalize-space()="Cancel"]`).click();
    rpc(w, "git.set_settings", { stage_all: true });
  });

  it("saves a typed prefix when Settings closes", async () => {
    await openSettings("Git");
    await fill(sel.settingsField("Branch prefix"), "closed/");
    await closeSettings();
    await browser.waitUntil(() => rpc<{ branch_prefix: string }>(w, "git.settings", {}).branch_prefix === "closed/", { timeoutMsg: "the prefix was lost on close" });
    rpc(w, "git.set_settings", { branch_prefix: "moonlet/" });
  });
});

// "Also delete the branch on origin" (X55): a merged PR's branch goes from
// origin only while it is at the PR's head.
describe("Archive with the branch deleted on origin", () => {
  const project = join(w.root, "e2e-archive-origin");
  const origin = join(w.root, "e2e-archive-origin.git");
  const fakeGh = join(w.root, "bin", "gh");
  const prs = join(w.root, "e2e-archive-prs");
  let previousGh: string | null = null;
  let projectIdHere = "";

  const git = (cwd: string, ...args: string[]) =>
    execFileSync("git", ["-c", "user.email=e2e@moonlet.test", "-c", "user.name=e2e", ...args], { cwd, env: w.env, stdio: "pipe" }).toString().trim();
  const onOrigin = (branch: string) => git(origin, "for-each-ref", "--format=%(subject)", `refs/heads/${branch}`);

  /** A session with one pushed commit, which is the head of its merged PR. */
  function mergedSession(name: string, number: number) {
    const s = rpc<{ path: string; branch: string }>(w, "session.create", { project_id: projectIdHere, name, agent: "none" });
    git(s.path, "commit", "-q", "--allow-empty", "-m", "work");
    git(s.path, "push", "-q", "-u", "origin", "HEAD");
    const pr = { number, url: `https://github.com/acme/web/pull/${number}`, state: "MERGED", title: name, isDraft: false, reviewDecision: "", statusCheckRollup: [], headRefOid: git(s.path, "rev-parse", "HEAD"), createdAt: "2099-01-01T00:00:00Z" };
    writeFileSync(join(prs, `${s.branch.replaceAll("/", "_")}.json`), JSON.stringify(pr));
    writeFileSync(join(prs, `${number}.json`), JSON.stringify(pr));
    return s;
  }

  /** Archives session `name` from its menu, once the app knows its PR. */
  async function archive(name: string, number: number) {
    await $(sel.sessionRow(name)).click();
    await expect($(`//button[contains(@title, "Open in browser")][.//span[normalize-space()="#${number}"]]`)).toBeDisplayed();
    await $('button[title="More"]').click();
    await $(sel.button("Archive session…")).click();
    await expect($(sel.confirmButton("Archive"))).toBeEnabled();
    await $(sel.confirmButton("Archive")).click();
    await expect($(sel.sessionRow(name))).not.toBeExisting({ wait: 15_000 });
  }

  before(() => {
    previousGh = existsSync(fakeGh) ? readFileSync(fakeGh, "utf8") : null;
    mkdirSync(prs);
    // `gh pr list --head <branch>` and `gh pr view <number>`, from files.
    writeFileSync(
      fakeGh,
      `#!/bin/sh
case "$1 $2" in
  "pr list") f="${prs}/$(echo "$4" | tr / _).json"; if [ -f "$f" ]; then echo "[$(cat "$f")]"; else echo '[]'; fi ;;
  "pr view") cat "${prs}/$3.json" 2>/dev/null || { echo 'no pull requests found' >&2; exit 1; } ;;
  *) exit 1 ;;
esac
`,
    );
    chmodSync(fakeGh, 0o755);
    mkdirSync(project);
    writeFileSync(join(project, "README.md"), "archive\n");
    git(project, "init", "-q", "-b", "main");
    git(project, "add", "-A");
    git(project, "commit", "-qm", "init");
    git(w.root, "init", "-q", "--bare", "-b", "main", origin);
    git(project, "remote", "add", "origin", origin);
    git(project, "push", "-q", "origin", "main");
    projectIdHere = rpc<{ id: string }>(w, "project.add", { path: project }).id;
    rpc(w, "git.set_settings", { archive_branch: "merged", delete_remote_branch: true });
  });

  after(() => {
    rpc(w, "git.set_settings", { delete_remote_branch: false });
    rpc(w, "project.remove", { id: projectIdHere });
    if (previousGh === null) rmSync(fakeGh, { force: true });
    else writeFileSync(fakeGh, previousGh);
  });

  it("deletes a branch still at its merged PR's head", async () => {
    const s = mergedSession("Merged as pushed", 31);
    await archive("Merged as pushed", 31);
    await browser.waitUntil(() => onOrigin(s.branch) === "", { timeoutMsg: "the branch is still on origin" });
  });

  it("keeps a branch pushed to after its merge, and says so", async () => {
    const s = mergedSession("Pushed after merge", 32);
    git(s.path, "commit", "-q", "--allow-empty", "-m", "later");
    git(s.path, "push", "-q", "origin", "HEAD");
    await archive("Pushed after merge", 32);
    await expect($(sel.text(`Couldn't delete ${s.branch} on origin: kept on origin: it has commits its merged PR doesn't have`))).toBeDisplayed();
    expect(onOrigin(s.branch)).toBe("later");
  });
});
