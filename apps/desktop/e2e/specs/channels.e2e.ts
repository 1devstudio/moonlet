// Feature channels (X146): create one, post with an @mention, close it with
// its summary and reopen it. A teammate's Ask needs a running agent, which
// e2e blocks, so answering one is not driven here.

import fs from "node:fs";
import path from "node:path";
import { $, browser, expect } from "@wdio/globals";
import { fill, projectId, rpc, world } from "../fixtures";

const w = world();
const header = '//header[@aria-label="Channel"]';
const dialog = '//div[@role="dialog"]';
const message = '//textarea[@aria-label="Message"]';
const feed = '//div[@aria-label="Feed"]';

describe("feature channels", () => {
  before(() => {
    const ws = rpc<{ id: string }[]>(w, "workspace.list", {})[0].id;
    projectId(w);
    rpc(w, "team.hire", { workspace: ws, name: "Bob", role: "Senior engineer" });
  });

  // The specs share one daemon, and its reset between specs keeps teammates.
  after(() => {
    for (const t of rpc<{ id: string }[]>(w, "team.list", {})) rpc(w, "team.let_go", { id: t.id });
    // The reset keeps the wiki too, and the wiki's spec counts its pages.
    const projects = path.join(w.home, "team", ".shared", rpc<{ id: string }[]>(w, "workspace.list", {})[0].id, "wiki", "projects");
    for (const project of fs.existsSync(projects) ? fs.readdirSync(projects) : []) fs.rmSync(path.join(projects, project, "board-search.md"), { force: true });
  });

  it("creates a channel", async () => {
    const add = $('//section[@aria-label="Channels"]//button[@title="New channel"]');
    await expect(add).toBeDisplayed({ wait: 30_000 });
    await add.click();
    // Laid out as New session: the name in the branch row's place, the goal as the prompt.
    await fill(`${dialog}//input[@aria-label="Channel name"]`, "Board search");
    await expect($(`${dialog}//*[normalize-space()="Teammates see it as #board-search"]`)).toBeDisplayed();
    await fill(`${dialog}//textarea[@aria-label="Goal"]`, "Filter board search");
    await $(`${dialog}//button[starts-with(@aria-label,"Invite teammates")]`).click();
    const bob = $('//div[@data-menu-panel]//button[contains(normalize-space(),"Bob")]');
    await bob.click();
    // The menu stays open to pick more; Escape closes it, not the dialog.
    await expect(bob).toBeDisplayed();
    await browser.keys("Escape");
    await expect(bob).not.toBeDisplayed();
    await expect($(`${dialog}//button[@aria-label="Invite teammates: Bob"]`)).toBeDisplayed();
    await $(`${dialog}//button[normalize-space()="Create channel"]`).click();
    await expect($(`${header}//h1[normalize-space()="#board-search"]`)).toBeDisplayed({ wait: 10_000 });
    await expect($('//section[@aria-label="Channels"]//div[@data-channel="board-search"]')).toBeDisplayed();
  });

  it("@ in New channel's goal names a teammate and invites it", async () => {
    await $('//section[@aria-label="Channels"]//button[@title="New channel"]').click();
    const goal = `${dialog}//textarea[@aria-label="Goal"]`;
    const bob = `${dialog}//div[@aria-label="Teammates"]//button[contains(normalize-space(),"@Bob")]`;
    await fill(goal, "Search, built by @b");
    await expect($(bob)).toBeDisplayed();
    // Escape closes the menu, not the dialog; an edit opens it again.
    await browser.keys("Escape");
    await expect($(bob)).not.toBeExisting();
    await expect($(goal)).toBeDisplayed();
    await fill(goal, "Search, built by @bo");
    await expect($(bob)).toBeDisplayed();
    await browser.keys("Enter");
    // getValue, because toHaveValue trims.
    expect(await $(goal).getValue()).toBe("Search, built by @Bob ");
    await expect($(`${dialog}//button[@aria-label="Invite teammates: Bob"]`)).toBeDisplayed();
    await browser.keys("Escape");
    await expect($(goal)).not.toBeExisting();
  });

  it("says whom a message wakes, and posts it", async () => {
    await fill(message, "@");
    await $('//div[@aria-label="Channel members"]//button[contains(normalize-space(),"@Bob")]').click();
    await fill(message, "@Bob build the search API");
    await expect($('//*[@aria-label="Wakes Bob"]')).toBeDisplayed();
    await $('//button[@title="Send"]').click();
    await expect($(`${feed}//article[contains(normalize-space(),"@Bob build the search API")]`)).toBeDisplayed({ wait: 10_000 });
    await expect($(message)).toHaveValue("");
    // The next one names nobody, and goes on with Bob.
    await fill(message, "And filter by owner");
    await expect($('//*[@aria-label="Wakes Bob"]')).toBeDisplayed({ wait: 10_000 });
    await fill(message, "");
  });

  it("shows who is in the channel in Invite, and folds the panel away", async () => {
    await $(`${header}//button[@aria-label="Invite"]`).click();
    const bob = $('//div[@data-menu-panel]//button[contains(normalize-space(),"Bob")]');
    await expect(bob).toBeDisplayed();
    await browser.keys("Escape");
    await expect(bob).not.toBeDisplayed();
    // Looked up each time: the panel that comes back is a new element.
    const panel = () => $('//aside[@aria-label="Channel panel"]');
    await $(`${header}//button[@title="Hide channel panel"]`).click();
    await expect(panel()).not.toBeExisting();
    await $(`${header}//button[@title="Show channel panel"]`).click();
    await expect(panel()).toBeDisplayed();
  });

  it("keeps a message that is not sent while the Inbox is looked at", async () => {
    await fill(message, "@Bob and the filters");
    await $('//button[contains(normalize-space(),"Inbox")]').click();
    await expect($('//header[@aria-label="Inbox"]')).toBeDisplayed({ wait: 10_000 });
    // From the keyboard, as any button.
    await browser.execute(() => document.querySelector<HTMLElement>('[data-channel="board-search"]')!.focus());
    await browser.keys("Enter");
    await expect($(message)).toHaveValue("@Bob and the filters", { wait: 10_000 });
    await fill(message, "");
  });

  it("opens at its newest post", async () => {
    const id = rpc<{ id: string; slug: string }[]>(w, "channel.list", {}).find((c) => c.slug === "board-search")!.id;
    for (let n = 1; n <= 30; n++) rpc(w, "channel.post", { id, text: `Note ${n}` });
    await $('//button[contains(normalize-space(),"Inbox")]').click();
    await $('//section[@aria-label="Channels"]//div[@data-channel="board-search"]').click();
    await expect($(`${feed}//article[contains(normalize-space(),"Note 30")]`)).toBeDisplayed({ wait: 10_000 });
    const left = () => browser.execute(() => { const f = document.querySelector('[aria-label="Feed"]')!; return [f.scrollTop > 0, f.scrollHeight - f.clientHeight - f.scrollTop < 2]; });
    await browser.waitUntil(async () => (await left()).every(Boolean), { timeout: 5_000, timeoutMsg: "the feed never reached its end" });
  });

  it("sets how many replies pause the channel", async () => {
    const limit = () => rpc<{ slug: string; pause_after: number }[]>(w, "channel.list", {}).find((c) => c.slug === "board-search")!.pause_after;
    const pick = (label: string) => $(`//div[@role="radiogroup"][@aria-label="Replies without you"]//button[normalize-space()="${label}"]`);
    await $('//aside[@aria-label="Channel panel"]//button[@role="tab"][normalize-space()="Agents"]').click();
    await expect(pick("12")).toHaveAttribute("aria-checked", "true");
    await pick("No limit").click();
    await expect(pick("No limit")).toHaveAttribute("aria-checked", "true", { wait: 10_000 });
    expect(limit()).toBe(0);
  });

  it("closes a channel", async () => {
    await $('//aside[@aria-label="Channel panel"]//button[normalize-space()="Close channel"]').click();
    await expect($(`${dialog}//textarea[@aria-label="Summary"]`)).toBeEnabled({ wait: 10_000 });
    await $(`${dialog}//button[normalize-space()="Save and archive"]`).click();
    await expect($('//div[@role="status"][@aria-label="Archived"]')).toBeDisplayed({ wait: 10_000 });
    await expect($(message)).not.toBeExisting();
    await $('//div[@aria-label="Archived"]//button[normalize-space()="Reopen"]').click();
    await expect($(message)).toBeDisplayed({ wait: 10_000 });
  });

  it("creates one without a project", async () => {
    await $('//section[@aria-label="Channels"]//button[@title="New channel"]').click();
    await fill(`${dialog}//input[@aria-label="Channel name"]`, "Hiring plan");
    // The only project comes picked: unpick it.
    await $(`${dialog}//button[starts-with(@aria-label,"Projects: ")]`).click();
    await $('//div[@data-menu-panel]//input[@aria-label="Find a project"]/following-sibling::div[1]//button').click();
    await browser.keys("Escape");
    await expect($(`${dialog}//button[@aria-label="Projects: none"]`)).toBeDisplayed();
    await $(`${dialog}//button[starts-with(@aria-label,"Invite teammates")]`).click();
    await fill('//input[@aria-label="Find a teammate"]', "bo");
    await $('//div[@data-menu-panel]//button[contains(normalize-space(),"Bob")]').click();
    await browser.keys("Escape");
    await expect($(`${dialog}//button[@aria-label="Invite teammates: Bob"]`)).toBeDisplayed();
    await $(`${dialog}//button[normalize-space()="Create channel"]`).click();
    await expect($(`${header}//h1[normalize-space()="#hiring-plan"]`)).toBeDisplayed({ wait: 10_000 });
  });
});
