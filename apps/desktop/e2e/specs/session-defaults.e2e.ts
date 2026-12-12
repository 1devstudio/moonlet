// New-session defaults (X122): the model, effort and permission mode picked
// in Settings › Agents are the account's, kept by the daemon, and New session
// starts from them whatever the project remembered.

import { $, browser, expect } from "@wdio/globals";
import { PROJECT, choose, closeSettings, openSettings, rpc, sel, world } from "../fixtures";

const w = world();
const MODEL = '//*[@aria-label="Settings"]//select[@id="default-model"]';
const EFFORT = '//*[@aria-label="Settings"]//select[@id="default-effort"]';
const PROMPT = '//*[@role="dialog"]//textarea[@placeholder="What do you want to work on?"]';

describe("new-session defaults", () => {
  let projectId = "";

  before(() => {
    projectId = rpc<{ id: string; name: string }[]>(w, "project.list", {}).find((p) => p.name === PROJECT)!.id;
  });

  // The account outlives this spec in the run's one daemon: back to what it starts with.
  after(async () => {
    if (await $(PROMPT).isExisting()) await browser.keys("Escape");
    await openSettings("Agents");
    await choose(MODEL, "sonnet");
    await choose(EFFORT, "high");
    await $(sel.settingsOption("Default permission mode", "Manual")).click();
    await closeSettings();
    await browser.execute((id: string) => localStorage.removeItem(`moonlet.composer.${id}`), projectId);
  });

  it("keeps the model, effort and mode picked in Settings, and New session starts from them", async () => {
    await openSettings("Agents");
    await choose(MODEL, "opus");
    await choose(EFFORT, "max");
    await $(sel.settingsOption("Default permission mode", "Plan")).click();
    await closeSettings();

    // The daemon keeps them: a page loaded again, with nothing of its own, reads them back.
    await browser.execute(() => {
      const s = JSON.parse(localStorage.getItem("moonlet.settings") ?? "{}");
      localStorage.setItem("moonlet.settings", JSON.stringify({ ...s, defaultMode: "manual" }));
    });
    await browser.refresh();
    // The page may still be loading: the gear is pressed until Settings shows.
    await browser.waitUntil(
      async () => {
        if (await $(sel.settings).isExisting()) return true;
        await $('button[title="Settings (⌘,)"]').click().catch(() => {});
        return false;
      },
      { timeout: 20_000, interval: 500, timeoutMsg: "Settings never opened after the reload" },
    );
    await $(sel.navEntry("Agents")).click();
    await expect($(MODEL)).toHaveValue("opus");
    await expect($(EFFORT)).toHaveValue("max");
    await expect($(sel.settingsOption("Default permission mode", "Plan"))).toHaveAttribute("aria-checked", "true");
    await closeSettings();

    // The project remembers Claude with another model and effort: the defaults win.
    await browser.execute((id: string) => localStorage.setItem(`moonlet.composer.${id}`, JSON.stringify({ agent: "claude", model: "haiku", effort: "low" })), projectId);
    await $('button[title="New session"]').click();
    await expect($(PROMPT)).toBeDisplayed();
    // "Opus", or "Opus 5.5" once Claude Code has listed its models in this run.
    await expect($('//*[@role="dialog"]//button[span[starts-with(normalize-space(), "Opus")]][span[normalize-space()="Max"]]')).toBeDisplayed();
    await expect($('//*[@role="dialog"]//button[@aria-label="Permission mode: Plan"]')).toBeDisplayed();
    await browser.keys("Escape");
    await expect($(PROMPT)).not.toBeExisting();
  });
});
