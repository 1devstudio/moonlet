// Feature channels (X146): create one, post with an @mention, close it with
// its summary and reopen it. A teammate's Ask needs a running agent, which
// e2e blocks, so answering one is not driven here.

import { $, expect } from "@wdio/globals";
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
  });

  it("creates a channel", async () => {
    const add = $('//section[@aria-label="Channels"]//button[@title="New channel"]');
    await expect(add).toBeDisplayed({ wait: 30_000 });
    await add.click();
    await fill(`${dialog}//input[@aria-label="Name"]`, "Board search");
    await expect($(`${dialog}//*[normalize-space()="Teammates see it as #board-search"]`)).toBeDisplayed();
    await $(`${dialog}//button[@aria-label="Invite teammates"]`).click();
    await $('//div[@data-menu-panel]//button[normalize-space()="Bob"]').click();
    await $(`${dialog}//button[normalize-space()="Create channel"]`).click();
    await expect($(`${header}//h1[normalize-space()="board-search"]`)).toBeDisplayed({ wait: 10_000 });
    await expect($('//section[@aria-label="Channels"]//div[@data-channel="board-search"]')).toBeDisplayed();
  });

  it("says whom a message wakes, and posts it", async () => {
    await fill(message, "@");
    await $('//div[@aria-label="Channel members"]//button[contains(normalize-space(),"@Bob")]').click();
    await fill(message, "@Bob build the search API");
    await expect($('//*[normalize-space()="Wakes Bob"]')).toBeDisplayed();
    await $('//button[@title="Send"]').click();
    await expect($(`${feed}//article[contains(normalize-space(),"@Bob build the search API")]`)).toBeDisplayed({ wait: 10_000 });
    await expect($(message)).toHaveValue("");
  });

  it("closes a channel", async () => {
    await $(`${header}//button[normalize-space()="Close channel"]`).click();
    await expect($(`${dialog}//textarea[@aria-label="Summary"]`)).toBeEnabled({ wait: 10_000 });
    await $(`${dialog}//button[normalize-space()="Save and archive"]`).click();
    await expect($('//div[@role="status"][@aria-label="Archived"]')).toBeDisplayed({ wait: 10_000 });
    await expect($(message)).not.toBeExisting();
    await $('//div[@aria-label="Archived"]//button[normalize-space()="Reopen"]').click();
    await expect($(message)).toBeDisplayed({ wait: 10_000 });
  });
});
