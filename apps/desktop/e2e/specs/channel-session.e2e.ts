// A teammate's session in a channel (X150), with a fake `claude` that holds a
// long command open: its live reply in the thread, its session in the panel,
// a message asked aside, one that interrupts, and the work folded under its
// post, also once the channel is closed.

import { chmodSync, readFileSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { $, browser, expect } from "@wdio/globals";
import { fill, projectId, rpc, sel, world } from "../fixtures";

const w = world();
const FAKE = join(w.root, "bin", "claude");
const message = '//textarea[@aria-label="Message"]';
const feed = '//div[@aria-label="Feed"]';
const panel = `//aside[@aria-label="Bob's session"]`;
const live = `${feed}//article[@aria-label="Bob is working"]`;
const posted = `${feed}//article[contains(normalize-space(),"The check is stopped.")]`;
const how = (label: string) => `//div[@role="group"][@aria-label="How it reaches them"]//*[@role="radio"][normalize-space()="${label}"]`;

/** As in queued-messages.e2e.ts; once interrupted it also posts in its channel. */
const FAKE_CLAUDE = String.raw`#!/bin/sh
out() { printf '%s\n' "$1"; }
field() { printf '%s' "$1" | sed 's/.*"'"$2"'":"\([^"]*\)".*/\1/'; }
case "$*" in
  *--fork-session*) out '{"type":"result","subtype":"success","is_error":false,"result":"Port 4000.","duration_ms":3200,"total_cost_usd":0.0015}'; exit 0 ;;
esac
while IFS= read -r line; do
  case "$line" in
    *'"subtype":"initialize"'*) out '{"type":"system","subtype":"init","session_id":"e2e-channel","model":"e2e-model","slash_commands":[]}' ;;
    *'"send_now":true'*)
      out '{"type":"control_response","response":{"subtype":"success","request_id":"'"$(field "$line" request_id)"'","response":{"still_queued":[],"send_now":"stopped"}}}'
      out '{"type":"result","subtype":"error_during_execution","is_error":true,"usage":{}}'
      out '{"type":"command_lifecycle","command_uuid":"'"$(field "$line" message_uuid)"'","state":"started"}'
      out '{"type":"assistant","message":{"id":"m2","content":[{"type":"text","text":"I stopped the check."}]}}'
      "$MOONLET_BIN" channel post api-port "The check is stopped." >/dev/null 2>&1 </dev/null
      out '{"type":"result","subtype":"success","is_error":false,"usage":{}}' ;;
    *'Run the full stack check'*)
      out '{"type":"assistant","message":{"id":"m1","content":[{"type":"tool_use","id":"b1","name":"Bash","input":{"command":"pnpm stack:check"}}]}}' ;;
  esac
done
`;

describe("a teammate's session in a channel", () => {
  let blocked = "";
  let id = "";

  before(async () => {
    blocked = readFileSync(FAKE, "utf8");
    writeFileSync(FAKE, FAKE_CLAUDE);
    chmodSync(FAKE, 0o755);
    const ws = rpc<{ id: string }[]>(w, "workspace.list", {})[0].id;
    const project = projectId(w);
    const bob = rpc<{ id: string }>(w, "team.hire", { workspace: ws, name: "Bob", role: "Senior engineer" });
    id = rpc<{ id: string }>(w, "channel.create", { workspace: ws, name: "Api port", projects: [project], teammates: [bob.id] }).id;
    const row = $('//section[@aria-label="Channels"]//div[@data-channel="api-port"]');
    await expect(row).toBeDisplayed({ wait: 30_000 });
    await row.click();
  });

  // The specs share one daemon, and its reset between specs keeps teammates.
  after(() => {
    for (const t of rpc<{ id: string }[]>(w, "team.list", {})) rpc(w, "team.let_go", { id: t.id });
    writeFileSync(FAKE, blocked);
  });

  it("shows a teammate at work as a reply that opens in place", async () => {
    await fill(message, "@Bob Run the full stack check");
    await $('//button[@title="Send"]').click();
    const step = `${live}//button[contains(normalize-space(),"Running pnpm stack:check")]`;
    await expect($(step)).toBeDisplayed({ wait: 30_000 });
    await expect($(`${live}//section[@aria-label="Work"]`)).not.toBeExisting();
    await $(step).click();
    const calls = `${live}//section[@aria-label="Work"]//button[contains(normalize-space(),"1 tool call")]`;
    await expect($(calls)).toBeDisplayed({ wait: 10_000 });
    await $(calls).click();
    await expect($(`${live}//section[@aria-label="Work"]//*[contains(normalize-space(),"pnpm stack:check")]`)).toBeDisplayed({ wait: 10_000 });
    // The strip over the composer does not say it again.
    await expect($('//div[@aria-label="Agents"]')).not.toHaveText(expect.stringContaining("is working"));
  });

  it("opens the full session read only", async () => {
    await $(`${live}${sel.button("Open full session")}`).click();
    await expect($(`${panel}//*[normalize-space()="Bob in #api-port"]`)).toBeDisplayed();
    // What it was asked shows as the post, its briefing folded.
    await expect($(`${panel}//*[normalize-space()="@Bob Run the full stack check"]`)).toBeDisplayed({ wait: 10_000 });
    await expect($(`${panel}//button[@aria-expanded="false"][contains(normalize-space(),"Briefing")]`)).toBeDisplayed();
    await expect($(`${panel}//textarea`)).not.toBeExisting();
    await expect($(`${panel}${sel.button("Stop")}`)).toBeDisplayed();
  });

  it("answers a message asked aside in the channel, while the work goes on", async () => {
    await $(`${panel}${sel.button("Message Bob")}`).click();
    // getValue, because toHaveValue trims.
    expect(await $(message).getValue()).toBe("@Bob ");
    await fill(message, "@Bob which port?");
    await $(how("Ask aside")).click();
    await $('//button[@title="Send"]').click();
    await expect($(`${feed}//article[contains(normalize-space(),"Port 4000.")]//*[normalize-space()="Aside · its work went on"]`)).toBeDisplayed({ wait: 15_000 });
    await expect($(live)).toBeDisplayed();
  });

  it("interrupts a teammate at work, and folds the work under its post", async () => {
    await fill(message, "@Bob stop the check");
    await $(how("Interrupt")).click();
    await $('//button[@title="Send"]').click();
    const show = `${posted}//button[contains(normalize-space(),"Show work")]`;
    await expect($(show)).toBeDisplayed({ wait: 15_000 });
    await expect($(live)).not.toBeExisting();
    await expect($(`${posted}//section[@aria-label="Work"]`)).not.toBeExisting();
    await $(show).click();
    await expect($(`${posted}//section[@aria-label="Work"]//*[normalize-space()="I stopped the check."]`)).toBeDisplayed({ wait: 10_000 });
  });

  it("keeps the session once the channel is closed", async () => {
    rpc(w, "channel.close", { id, summary: "Done." });
    await expect($('//div[@role="status"][@aria-label="Archived"]')).toBeDisplayed({ wait: 10_000 });
    await expect($(`${posted}//section[@aria-label="Work"]//*[normalize-space()="I stopped the check."]`)).toBeDisplayed({ wait: 10_000 });
    await $(`${posted}${sel.button("Open full session")}`).click();
    await expect($(`${panel}//*[starts-with(normalize-space(),"Ended")]`)).toBeDisplayed();
    await expect($(`${panel}//*[normalize-space()="I stopped the check."]`)).toBeDisplayed({ wait: 10_000 });
    await expect($(`${panel}${sel.button("Message Bob")}`)).not.toBeExisting();
  });
});
