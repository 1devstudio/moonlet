// A session keeps the pull requests it opened (X140): its first PR merged, a
// follow-up on another head branch is linked by number from the menu beside
// the PR button, and both are listed. A PR of another repository is refused.

import { chmodSync, existsSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { $, browser, expect } from "@wdio/globals";
import { PROJECT, fill, rpc, sel, world } from "../fixtures";

const w = world();
const fakeGh = join(w.root, "bin", "gh");
const NAME = "Gift cards";
let previousGh: string | null = null;
let sessionId = "";

const pr = (n: number, state: string, created: string) =>
  `{"number":${n},"url":"https://github.com/acme/web/pull/${n}","state":"${state}","title":"PR ${n}","isDraft":false,"reviewDecision":"","statusCheckRollup":[],"headRefOid":"4b825dc","createdAt":"${created}"}`;

/** `gh` lists only the merged first PR for the session's branch, and views
 *  the first and the follow-up, which is on another head branch. Anything
 *  else is not a pull request of this repository. */
const FAKE_GH = `#!/bin/sh
case "$1 $2" in
  "pr list") echo '[${pr(12, "MERGED", "2099-01-01T00:00:00Z")}]' ;;
  "pr view")
    case "$3" in
      12) echo '${pr(12, "MERGED", "2099-01-01T00:00:00Z")}' ;;
      13) echo '${pr(13, "OPEN", "2099-01-02T00:00:00Z")}' ;;
      *) echo 'no pull requests found' >&2; exit 1 ;;
    esac ;;
  *) exit 1 ;;
esac
`;

const prButton = (text: string) => `//button[contains(@title, "Open in browser")][.//span[normalize-space()="${text}"]]`;
const menuButton = '//button[@title="This session\'s pull requests"]';
const menu = '//div[@data-tauri-drag-region="false"][.//*[normalize-space()="Link pull request…"]]';
const linkInput = '//input[@placeholder="Number or link of a pull request"]';

describe("a session's pull requests", () => {
  before(() => {
    previousGh = existsSync(fakeGh) ? readFileSync(fakeGh, "utf8") : null;
    writeFileSync(fakeGh, FAKE_GH);
    chmodSync(fakeGh, 0o755);
    const project = rpc<{ id: string; name: string }[]>(w, "project.list", {}).find((p) => p.name === PROJECT)!;
    sessionId = rpc<{ id: string }>(w, "session.create", { project_id: project.id, name: NAME, agent: "claude" }).id;
  });

  after(() => {
    try {
      rpc(w, "session.archive", { id: sessionId });
    } finally {
      if (previousGh === null) rmSync(fakeGh, { force: true });
      else writeFileSync(fakeGh, previousGh);
    }
  });

  it("lists the merged first PR and a follow-up linked by number, and refuses a PR of no repository", async () => {
    await $(sel.sessionRow(NAME)).click();
    await expect($(prButton("#12"))).toBeDisplayed();
    await $(menuButton).click();
    await $(sel.button("Link pull request…")).click();

    await fill(linkInput, "99");
    await browser.execute(() => (document.activeElement ?? document.body).dispatchEvent(new KeyboardEvent("keydown", { key: "Enter", code: "Enter", bubbles: true, cancelable: true })));
    await expect($(sel.text("Not a pull request of this repository"))).toBeDisplayed();

    await fill(linkInput, "13");
    await browser.execute(() => (document.activeElement ?? document.body).dispatchEvent(new KeyboardEvent("keydown", { key: "Enter", code: "Enter", bubbles: true, cancelable: true })));
    await expect($(prButton("#13"))).toBeDisplayed();

    await $(menuButton).click();
    await expect($(`${menu}//*[normalize-space()="Earlier in this session"]`)).toBeDisplayed();
    await expect($(`${menu}//*[starts-with(normalize-space(), "#12")]`)).toBeDisplayed();
    await expect($(`${menu}//*[starts-with(normalize-space(), "#13")]`)).toBeDisplayed();
  });
});
