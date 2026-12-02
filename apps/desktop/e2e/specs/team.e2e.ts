// Teammates (X127): hire one from the sidebar's Team section, see it listed
// and its page open, and let it go.

import { $, expect } from "@wdio/globals";
import { fill, rpc, sel, world } from "../fixtures";

const w = world();

interface Teammate {
  id: string;
  name: string;
  role: string;
  all_projects: boolean;
}

const row = (name: string) => $(`//section[@aria-label="Team"]//div[@role="button"][@data-teammate="${name}"]`);

describe("team", () => {
  after(() => {
    for (const t of rpc<Teammate[]>(w, "team.list", {})) rpc(w, "team.let_go", { id: t.id });
  });

  it("hires a teammate, lists it under Team and opens its page", async () => {
    const hireButton = $('//section[@aria-label="Team"]//button[@title="Hire a teammate"]');
    await expect(hireButton).toBeDisplayed({ wait: 30_000 });
    await hireButton.click();

    // Hire waits for a name; the role comes from the picked template.
    const submit = '//div[@role="dialog"]//button[starts-with(normalize-space(), "Hire")]';
    await expect($(submit)).toBeDisabled();
    await $('//div[@role="dialog"]//button[@role="radio"][starts-with(normalize-space(), "QA")]').click();
    await fill('//div[@role="dialog"]//input[@aria-label="Name"]', "Quinn");
    await expect($(submit)).toHaveText("Hire Quinn");
    await $(submit).click();

    await expect(row("Quinn")).toBeDisplayed();
    await expect(row("Quinn")).toHaveText(expect.stringContaining("QA"));
    await expect($('//header[@aria-label="Teammate"]//h1')).toHaveText("Quinn");
    await expect($('//header[@aria-label="Teammate"]')).toHaveText(expect.stringContaining("QA · Personal workspace · all projects"));
    const team = rpc<Teammate[]>(w, "team.list", {});
    expect(team.map((t) => [t.name, t.role, t.all_projects])).toEqual([["Quinn", "QA", true]]);

    // Paused, its row ends with the pause icon; let go, it leaves the list.
    await $(sel.button("Pause")).click();
    await expect($('//section[@aria-label="Team"]//*[@role="img"][@aria-label="Paused"]')).toBeDisplayed();
    await $('//header[@aria-label="Teammate"]//button[@title="More"]').click();
    await $(sel.button("Let Quinn go")).click();
    await expect(row("Quinn")).not.toBeDisplayed();
    expect(rpc<Teammate[]>(w, "team.list", {})).toEqual([]);
  });
});
