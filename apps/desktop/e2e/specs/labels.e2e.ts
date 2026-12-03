// Session labels (X130): make a label on a session from its menu, see the
// chip on its row, put the label on a second session, rename it everywhere.

import { $, browser, expect } from "@wdio/globals";
import { PROJECT, fill, rightClick, rpc, sel, world } from "../fixtures";

const w = world();

interface Listed {
  id: string;
  labels?: { name: string; color: string }[];
}

const chip = (session: string) => $(`${sel.sessionRow(session)}//span[@data-labels]`);
const labelsOf = (id: string) => rpc<Listed[]>(w, "session.list", {}).find((s) => s.id === id)?.labels ?? [];
const opener = '//button[@aria-haspopup="menu"][normalize-space()="Labels"]';

/** Opens the Labels submenu of a session's menu. A click opens it, as the
 *  keyboard can: WebKit's driver moves no pointer for the hover. */
async function openLabels(session: string) {
  await rightClick(sel.sessionRow(session));
  await $(opener).click();
}

describe("session labels", () => {
  let first = "";
  let second = "";

  before(async () => {
    const project = rpc<{ id: string; name: string }[]>(w, "project.list", {}).find((p) => p.name === PROJECT)!;
    first = rpc<{ id: string }>(w, "session.create", { project_id: project.id, name: "Label row one", agent: "none" }).id;
    second = rpc<{ id: string }>(w, "session.create", { project_id: project.id, name: "Label row two", agent: "none" }).id;
    await $(sel.sessionRow("Label row two")).waitForDisplayed();
  });

  after(() => {
    for (const s of [first, second].filter(Boolean)) rpc(w, "session.archive", { id: s, remove_worktree: true, delete_branch: true });
  });

  it("makes a label on a session and shows it on the row", async () => {
    await expect(chip("Label row one")).not.toBeExisting();
    await openLabels("Label row one");
    await $(`${opener}/following-sibling::div//button[normalize-space()="New label…"]`).click();

    const create = '//div[@role="dialog"]//button[normalize-space()="Create"]';
    await expect($(create)).toBeDisabled();
    await fill('//div[@role="dialog"]//input[@aria-label="Label name"]', "Release 0.3");
    await $('//div[@role="dialog"]//button[@role="radio"][@aria-label="Blue"]').click();
    await $(create).click();

    await expect(chip("Label row one")).toHaveText("Release 0.3");
    expect(labelsOf(first)).toEqual([{ name: "Release 0.3", color: "blue" }]);
  });

  it("puts a label in use on another session, and takes it off again", async () => {
    const pick = `${opener}/following-sibling::div//button[normalize-space()="Release 0.3"]`;
    await openLabels("Label row two");
    await $(pick).click();
    await expect(chip("Label row two")).toHaveText("Release 0.3");
    expect(labelsOf(second)).toEqual([{ name: "Release 0.3", color: "blue" }]);

    await openLabels("Label row two");
    await $(pick).click();
    await expect(chip("Label row two")).not.toBeExisting();
    expect(labelsOf(second)).toEqual([]);
  });

  it("renames a label on every session that has it", async () => {
    rpc(w, "session.update", { id: second, labels: [{ name: "Release 0.3", color: "blue" }] });
    await expect(chip("Label row two")).toHaveText("Release 0.3");
    await openLabels("Label row one");
    await $(`${opener}/following-sibling::div//button[normalize-space()="Edit labels…"]`).click();
    await fill('//div[@role="dialog"]//input[@aria-label="Name of Release 0.3"]', "Release 0.4");
    await $('//div[@role="dialog"]//input[@aria-label="Name of Release 0.3"]').click();
    await browser.keys("Enter");
    await expect(chip("Label row one")).toHaveText("Release 0.4");
    await expect(chip("Label row two")).toHaveText("Release 0.4");
    await $('//div[@role="dialog"]//button[normalize-space()="Done"]').click();
    await browser.waitUntil(() => labelsOf(second)[0]?.name === "Release 0.4");
    expect(labelsOf(first)).toEqual([{ name: "Release 0.4", color: "blue" }]);
  });
});
