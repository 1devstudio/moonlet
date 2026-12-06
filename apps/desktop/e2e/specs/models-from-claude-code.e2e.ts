// Models from Claude Code (X105): the Composer's model column lists the
// models the host's Claude Code offers, from its answer to `initialize`, with
// the older ones under More models, and the Effort column follows the model.

import { chmodSync, readFileSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { $, browser, expect } from "@wdio/globals";
import { fill, projectId, rpc, world } from "../fixtures";

const w = world();
const FAKE = join(w.root, "bin", "claude");

/** Answers `initialize` with part of Claude Code 2.1.325's model list. */
const FAKE_CLAUDE = String.raw`#!/bin/sh
while IFS= read -r line; do
  case "$line" in
    *'"subtype":"initialize"'*)
      id=$(printf '%s' "$line" | sed 's/.*"request_id":"\([^"]*\)".*/\1/')
      printf '{"type":"control_response","response":{"subtype":"success","request_id":"%s","response":{"commands":[],"models":[%s]}}}\n' "$id" '{"value":"default","displayName":"Default (recommended)","resolvedModel":"claude-opus-5-5","supportsEffort":true,"supportedEffortLevels":["low","medium","high","xhigh","max"]},{"value":"opus","displayName":"Opus 5.5","resolvedModel":"claude-opus-5-5","supportsEffort":true,"supportedEffortLevels":["low","medium","high","xhigh","max"]},{"value":"fable","displayName":"Fable 5.2","resolvedModel":"claude-fable-5-2","supportsEffort":true,"supportedEffortLevels":["low","medium","high","xhigh","max"]},{"value":"sonnet","displayName":"Sonnet 5.5","resolvedModel":"claude-sonnet-5-5","supportsEffort":true,"supportedEffortLevels":["low","medium","high","xhigh","max"]},{"value":"haiku","displayName":"Haiku 5.5","resolvedModel":"claude-haiku-5-5","supportsEffort":true,"supportedEffortLevels":["low","medium","high","xhigh","max"]},{"value":"claude-fable-5-1","displayName":"Fable 5.1","resolvedModel":"claude-fable-5-1","supportsEffort":true,"supportedEffortLevels":["low","medium","high","xhigh","max"]},{"value":"claude-opus-4-6","displayName":"Opus 4.6","resolvedModel":"claude-opus-4-6","supportsEffort":true,"supportedEffortLevels":["low","medium","high","max"]}' ;;
  esac
done
`;

const opt = (label: string) => `//button[.//span[normalize-space()="${label}"]]`;
const PROMPT = '//textarea[@placeholder="What do you want to work on?"]';

/** The account's defaults for a new Claude session (X122). */
type Defaults = { model?: string; effort?: string };
const setDefaults = (d: Defaults) => rpc<Defaults>(w, "claude.set_defaults", d);

/** Opens New session, typing `prompt`, until its picker is `picker`. The app
 *  hears new defaults a moment after the daemon keeps them, and a form takes
 *  them when it opens, so one opened before that is closed and opened again. */
async function openWith(prompt: string, picker: string) {
  await browser.waitUntil(
    async () => {
      if (await $(PROMPT).isExisting()) await browser.keys("Escape");
      await $(PROMPT).waitForExist({ reverse: true });
      await $('button[title="New session"]').click();
      await fill(PROMPT, prompt);
      return $(picker).waitForDisplayed({ timeout: 5_000 }).then(
        () => true,
        () => false,
      );
    },
    { timeout: 45_000, timeoutMsg: `New session never opened on ${picker}` },
  );
}

describe("models from Claude Code (X105)", () => {
  let before_: string;
  let defaults: Defaults = {};
  before(() => {
    before_ = readFileSync(FAKE, "utf8");
    writeFileSync(FAKE, FAKE_CLAUDE);
    chmodSync(FAKE, 0o755);
    // New session starts from the account's defaults, not what the project
    // remembered (X122).
    defaults = rpc<Defaults>(w, "claude.defaults", {});
    setDefaults({ model: "fable", effort: "xhigh" });
  });

  // The account outlives this spec in the run's one daemon. A default can't
  // be unset, so one never set goes back to what a form starts with then.
  after(async () => {
    writeFileSync(FAKE, before_);
    chmodSync(FAKE, 0o755);
    setDefaults({ model: defaults.model ?? "sonnet", effort: defaults.effort ?? "high" });
    // The agent the form remembered for the project.
    await browser.execute((id: string) => localStorage.removeItem(`moonlet.composer.${id}`), projectId(w));
    await browser.keys("Escape");
  });

  it("lists the newest models, the older ones under More models, and the efforts of the chosen one", async () => {
    // The picker names the model as Claude Code does once the host has answered.
    const picker = '//button[.//span[normalize-space()="Fable 5.2"]][.//span[normalize-space()="Extra high"]]';
    await openWith("Pick a model", picker);
    await $(picker).click();

    for (const label of ["Opus 5.5", "Fable 5.2", "Sonnet 5.5", "Haiku 5.5", "More models"]) await expect($(opt(label))).toBeDisplayed();
    await expect($(opt("Default (recommended)"))).not.toBeExisting();
    await expect($(opt("Opus 4.6"))).not.toBeExisting();

    await $(opt("More models")).click();
    await expect($(opt("Fable 5.1"))).toBeDisplayed();
    await $(opt("Opus 4.6")).click();

    // Opus 4.6 has no Extra high: the effort becomes High.
    await expect($('//button[.//span[normalize-space()="Opus 4.6"]][.//span[normalize-space()="High"]]')).toBeDisplayed();
    await expect($(opt("Extra high"))).not.toBeExisting();
    await expect($(opt("Max"))).toBeDisplayed();
    await browser.keys("Escape");
  });

  it("drops a default effort the model turns out not to support", async () => {
    setDefaults({ model: "claude-opus-4-6", effort: "xhigh" });
    await openWith("Default effort", '//button[.//span[normalize-space()="Opus 4.6"]][.//span[normalize-space()="High"]]');
  });
});
