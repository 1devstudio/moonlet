// Artifacts (X114): a plan a session's agent proposes is listed under
// Artifacts in the sidebar, named after its session, found by its text,
// and opened in the main area with its versions.

import { chmodSync, readFileSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { $, browser, expect } from "@wdio/globals";
import { PROJECT, fill, rpc, sel, world } from "../fixtures";

const w = world();
const FAKE = join(w.root, "bin", "claude");
const SESSION = "Search for the product list";
const READER = "Search results page";

/** Proposes one plan for every message, as Claude's ExitPlanMode call with
 *  its plan file, and ends the turn. printf, because /bin/sh's echo expands
 *  the \n in the JSON. */
const FAKE_CLAUDE = String.raw`#!/bin/sh
out() { printf '%s\n' "$1"; }
plan='{"plan":"# Search the products\n\n1. Add a search box with a 150 ms debounce\n2. Show a result count\n","planFilePath":"/tmp/plans/search-products.md"}'
while IFS= read -r line; do
  case "$line" in
    *'"subtype":"initialize"'*) out '{"type":"system","subtype":"init","session_id":"e2e-artifacts","model":"e2e-model","slash_commands":[]}' ;;
    *'"type":"user"'*)
      out "{\"type\":\"assistant\",\"message\":{\"id\":\"m1\",\"content\":[{\"type\":\"tool_use\",\"id\":\"p1\",\"name\":\"ExitPlanMode\",\"input\":$plan}]}}"
      out '{"type":"result","subtype":"success","is_error":false,"usage":{}}' ;;
  esac
done
`;

const artifactsRow = '//nav//button[normalize-space()="Artifacts"]';
const planRow = `//button[.//span[normalize-space()=${JSON.stringify(SESSION)}]]`;

describe("artifacts", () => {
  let blocked = "";
  let sessionId = "";
  let readerId = "";
  let workspace = "";

  before(async () => {
    blocked = readFileSync(FAKE, "utf8");
    writeFileSync(FAKE, FAKE_CLAUDE);
    chmodSync(FAKE, 0o755);
    const project = rpc<{ id: string; name: string }[]>(w, "project.list", {}).find((p) => p.name === PROJECT)!;
    workspace = rpc<{ id: string; name: string }[]>(w, "workspace.list", {})[0]?.id;
    sessionId = rpc<{ id: string }>(w, "session.create", { project_id: project.id, name: SESSION, agent: "claude", workspace_id: workspace }).id;
    readerId = rpc<{ id: string }>(w, "session.create", { project_id: project.id, name: READER, agent: "claude", workspace_id: workspace }).id;
    await browser.waitUntil(() => rpc<{ chat: boolean; session_id?: string }[]>(w, "terminal.list", {}).some((t) => t.chat && t.session_id === sessionId), {
      timeoutMsg: "the session's chat never started",
    });
    const chat = rpc<{ id: number; chat: boolean; session_id?: string }[]>(w, "terminal.list", {}).find((t) => t.chat && t.session_id === sessionId)!.id;
    rpc(w, "chat.send", { id: chat, text: "Plan a product search" });
    await browser.waitUntil(() => rpc<{ id: string }[]>(w, "artifact.list", { workspace }).some((a) => a.id === `plan:${sessionId}:search-products`), {
      timeout: 20_000,
      timeoutMsg: "the plan never became an artifact",
    });
  });

  after(async () => {
    try {
      if (await $(artifactsRow).isExisting()) {
        const on = await $(artifactsRow).getAttribute("class");
        if (on?.includes("bg-bg")) await $(artifactsRow).click();
      }
      rpc(w, "session.archive", { id: sessionId });
      rpc(w, "session.archive", { id: readerId });
    } finally {
      // Later specs must never get the planning fake.
      writeFileSync(FAKE, blocked);
    }
  });

  it("lists the plan under Artifacts, named after its session", async () => {
    await $(artifactsRow).click();
    await expect($(planRow)).toBeDisplayed();
    await expect($(`${planRow}//span[normalize-space()=${JSON.stringify(PROJECT)}]`)).toBeDisplayed();
  });

  it("finds the plan by its text and marks where", async () => {
    await fill('//input[@aria-label="Search artifacts"]', "debounce");
    await expect($(`${planRow}//mark[normalize-space()="debounce"]`)).toBeDisplayed();
    await expect($(sel.text('1 result for "debounce"'))).toBeDisplayed();
  });

  it("opens the plan with its text and versions", async () => {
    await $(planRow).click();
    await expect($('//h1[normalize-space()="Search the products"]')).toBeDisplayed();
    await expect($(sel.text("Versions"))).toBeDisplayed();
    await expect($('//button[.//span[normalize-space()="v1"]]')).toBeDisplayed();
  });

  it("attaches the plan to another session, whose next message refers to it live", async () => {
    await $(sel.button("Attach to session…")).click();
    await $(`//button[normalize-space()=${JSON.stringify(READER)}]`).click();
    // The session shows, the plan as a live chip in its input. The repo's
    // setup script opens first; the conversation is the next tab, which
    // switches on mousedown.
    const chip = `//section[@aria-label="Chat input"]//span[@title=${JSON.stringify(`${SESSION}: a live reference, read only`)}]`;
    await browser.waitUntil(
      async () => {
        await browser.execute(() => {
          const tab = document.evaluate('//span[normalize-space()="claude"]', document, null, XPathResult.FIRST_ORDERED_NODE_TYPE, null).singleNodeValue;
          tab?.dispatchEvent(new MouseEvent("mousedown", { bubbles: true }));
        });
        return $(chip).isDisplayed();
      },
      { timeout: 20_000, timeoutMsg: "the plan's chip never showed in the session's input" },
    );
    await expect($(`${chip}//span[normalize-space()="live"]`)).toBeDisplayed();
    const input = '//section[@aria-label="Chat input"]//textarea';
    await fill(input, "Build the results page from the plan");
    await browser.execute((xp: string) => {
      const el = document.evaluate(xp, document, null, XPathResult.FIRST_ORDERED_NODE_TYPE, null).singleNodeValue as HTMLElement;
      el.dispatchEvent(new KeyboardEvent("keydown", { key: "Enter", bubbles: true }));
    }, input);
    await expect($(chip)).not.toBeExisting();
    // The message shows the plan as a chip, without ×, above what was typed; the line itself is the agent's.
    await expect($(sel.text("Build the results page from the plan"))).toBeDisplayed();
    await expect($(`//span[contains(@title, "plan-search-products")][.//span[normalize-space()=${JSON.stringify(SESSION)}]]`)).toBeDisplayed();
    await expect($('//*[contains(text(), "It always holds the latest version")]')).not.toBeExisting();
    const id = `plan:${sessionId}:search-products`;
    await browser.waitUntil(() => rpc<{ id: string; used_by: string[] }[]>(w, "artifact.list", { workspace }).find((a) => a.id === id)?.used_by.includes(readerId) ?? false, {
      timeout: 15_000,
      timeoutMsg: "the plan never listed the session using it",
    });
    // The message its agent got starts with the plan's live line.
    const chat = rpc<{ id: number; chat: boolean; session_id?: string }[]>(w, "terminal.list", {}).find((t) => t.chat && t.session_id === readerId)!.id;
    const sent = () => rpc<{ items: { kind: string; text: string }[] }>(w, "chat.state", { id: chat }).items.filter((i) => i.kind === "user").at(-1)?.text ?? "";
    await browser.waitUntil(() => sent().endsWith("Build the results page from the plan"), { timeout: 15_000, timeoutMsg: "the message never reached the session's agent" });
    expect(sent()).toMatch(new RegExp(`^Artifact "${SESSION}" \\(plan, live, read only\\): /.+/artifacts/refs/${readerId}/plan-search-products\\. It always holds the latest version; it changes only in its home\\.\\n\\nBuild the results page from the plan$`));
  });

  it("@ lists the plan under Plans and the session's files under Files; Tab narrows, Enter picks", async () => {
    const input = '//section[@aria-label="Chat input"]//textarea';
    const typed = (text: string) =>
      browser.execute(
        (xp: string, t: string) => {
          const el = document.evaluate(xp, document, null, XPathResult.FIRST_ORDERED_NODE_TYPE, null).singleNodeValue as HTMLTextAreaElement;
          return el.value === t;
        },
        input,
        text,
      );
    const key = (k: string, shift = false) =>
      browser.execute(
        (xp: string, name: string, sh: boolean) => {
          const el = document.evaluate(xp, document, null, XPathResult.FIRST_ORDERED_NODE_TYPE, null).singleNodeValue as HTMLElement;
          el.dispatchEvent(new KeyboardEvent("keydown", { key: name, shiftKey: sh, bubbles: true }));
        },
        input,
        k,
        shift,
      );
    const picker = '//section[@aria-label="Chat input"]//div[.//span[normalize-space()="↑↓ move"]]';
    await fill(input, "Match @product");
    await expect($(`${picker}//div[normalize-space()="Plans"]`)).toBeDisplayed();
    await expect($(`${picker}//button[.//span[normalize-space()=${JSON.stringify(SESSION)}]]`)).toBeDisplayed();
    // Tab narrows to Plans; Enter picks the plan: a chip, the @word gone.
    await key("Tab");
    await expect($(`${picker}//button[starts-with(normalize-space(), "Plans")]`)).toHaveAttribute("class", expect.stringContaining("bg-hover"));
    await key("Enter");
    const chip = `//section[@aria-label="Chat input"]//span[@title=${JSON.stringify(`${SESSION}: a live reference, read only`)}]`;
    await expect($(chip)).toBeDisplayed();
    await browser.waitUntil(() => typed("Match "), { timeoutMsg: "the @word stayed in the input" });
    // Files: the session's own, inserted as @path.
    await fill(input, "See @READ");
    await key("Tab", true);
    await expect($(`${picker}//div[normalize-space()="Files"]`)).toBeDisplayed();
    await key("Enter");
    await browser.waitUntil(() => typed("See @README.md "), { timeoutMsg: "the file never went in as @path" });
    await fill(input, "");
    await $(`${chip}//button[@title="Remove"]`).click();
    await expect($(chip)).not.toBeExisting();
  });

  it("a teammate's chat has the same @ picker, and refers to the plan by itself", async () => {
    const pia = rpc<{ id: string }>(w, "team.hire", { workspace, name: "Pia", role: "CTO" });
    try {
      const { chat } = rpc<{ chat: number }>(w, "team.chat", { id: pia.id });
      await $('//section[@aria-label="Team"]//div[@role="button"][@data-teammate="Pia"]').click();
      await expect($('//header[@aria-label="Teammate"]//h1')).toHaveText("Pia");
      const input = '//section[@aria-label="Chat input"]//textarea';
      const key = (k: string) =>
        browser.execute(
          (xp: string, name: string) => {
            const el = document.evaluate(xp, document, null, XPathResult.FIRST_ORDERED_NODE_TYPE, null).singleNodeValue as HTMLElement;
            el.dispatchEvent(new KeyboardEvent("keydown", { key: name, bubbles: true }));
          },
          input,
          k,
        );
      const picker = '//section[@aria-label="Chat input"]//div[.//span[normalize-space()="↑↓ move"]]';
      await fill(input, "Review @product");
      await expect($(`${picker}//div[normalize-space()="Plans"]`)).toBeDisplayed();
      await expect($(`${picker}//button[.//span[normalize-space()=${JSON.stringify(SESSION)}]]`)).toBeDisplayed();
      await key("Tab");
      await key("Enter");
      const chip = `//section[@aria-label="Chat input"]//span[@title=${JSON.stringify(`${SESSION}: a live reference, read only`)}]`;
      await expect($(chip)).toBeDisplayed();
      await fill(input, "Review the plan");
      await key("Enter");
      await expect($(chip)).not.toBeExisting();
      // Its agent gets the plan's line, its copy in the chat's own folder.
      const sent = () => rpc<{ items: { kind: string; text: string }[] }>(w, "chat.state", { id: chat }).items.filter((i) => i.kind === "user").at(-1)?.text ?? "";
      await browser.waitUntil(() => sent().endsWith("Review the plan"), { timeout: 15_000, timeoutMsg: "the message never reached the teammate's agent" });
      expect(sent()).toMatch(new RegExp(`^Artifact "${SESSION}" \\(plan, live, read only\\): /.+/artifacts/refs/chat-${chat}/plan-search-products\\. It always holds the latest version; it changes only in its home\\.\\n\\nReview the plan$`));
      // A chat is no session: the plan lists it as used by none.
      const plan = rpc<{ id: string; used_by: string[] }[]>(w, "artifact.list", { workspace }).find((a) => a.id === `plan:${sessionId}:search-products`)!;
      expect(plan.used_by).not.toContain(`chat-${chat}`);
    } finally {
      rpc(w, "team.let_go", { id: pia.id });
    }
  });

  it("starts a session from the plan, which refers to it from its first message", async () => {
    await $(artifactsRow).click();
    await fill('//input[@aria-label="Search artifacts"]', "");
    await $(planRow).click();
    await $(sel.button("Start session")).click();
    const dialog = '//div[@role="dialog"][@aria-label="New session"]';
    await expect($(`${dialog}//*[@role="group"][@aria-label=${JSON.stringify(`Plan ${SESSION}`)}]`)).toBeDisplayed();
    await expect($(`${dialog}//*[@role="group"][@aria-label=${JSON.stringify(`Plan, live and read only · ${SESSION}`)}]`)).toBeDisplayed();
    await expect($(`${dialog}//textarea[@placeholder="Anything to add? Leave empty to implement the plan."]`)).toBeDisplayed();
    await $(`${dialog}${sel.button("Create")}`).click();
    const name = `Implement ${SESSION}`;
    await expect($(sel.sessionRow(name))).toBeDisplayed();
    const id = `plan:${sessionId}:search-products`;
    let started = "";
    await browser.waitUntil(
      () => {
        started = rpc<{ id: string; name: string }[]>(w, "session.list", {}).find((x) => x.name === name)?.id ?? "";
        return !!started && (rpc<{ id: string; used_by: string[] }[]>(w, "artifact.list", { workspace }).find((a) => a.id === id)?.used_by.includes(started) ?? false);
      },
      { timeout: 20_000, timeoutMsg: "the new session never referred to the plan" },
    );
    // Its first message: the plan's live line, then what an empty prompt asks.
    const chat = rpc<{ id: number; chat: boolean; session_id?: string }[]>(w, "terminal.list", {}).find((t) => t.chat && t.session_id === started)!.id;
    const first = () => rpc<{ items: { kind: string; text: string }[] }>(w, "chat.state", { id: chat }).items.find((i) => i.kind === "user")?.text ?? "";
    await browser.waitUntil(() => first() !== "", { timeout: 15_000, timeoutMsg: "the new session's agent never got its first message" });
    expect(first()).toMatch(new RegExp(`^Artifact "${SESSION}" \\(plan, live, read only\\): /.+/artifacts/refs/${started}/plan-search-products\\. It always holds the latest version; it changes only in its home\\.\\n\\nImplement the plan\\.$`));
    rpc(w, "session.archive", { id: started });
  });

  it("New session's @ lists the plan and the project's files; a plan becomes what it starts from", async () => {
    await $('button[title="New session"]').click();
    const dialog = '//div[@role="dialog"][@aria-label="New session"]';
    const prompt = `${dialog}//textarea`;
    const project = $(`(${dialog}//div[@role="group"][@aria-label="Project and task"]//button)[1]`);
    await project.waitForDisplayed({ timeout: 10_000 });
    if (!(await project.getText()).startsWith(PROJECT)) {
      await project.click();
      await $(`//div[@data-menu-panel]//button[starts-with(normalize-space(), "${PROJECT}")]`).click();
    }
    const picker = `${dialog}//div[.//span[normalize-space()="↑↓ move"]]`;
    await fill(prompt, "See @READ");
    await expect($(`${picker}//button[.//span[normalize-space()="README.md"]]`)).toBeDisplayed({ wait: 10_000 });
    // Escape closes the picker, not the composer; an edit opens it again.
    await browser.keys("Escape");
    await expect($(picker)).not.toBeExisting();
    await expect($(prompt)).toBeDisplayed();
    await fill(prompt, "See @README");
    await expect($(`${picker}//button[.//span[normalize-space()="README.md"]]`)).toBeDisplayed();
    await browser.keys("Enter");
    // getValue, because toHaveValue trims.
    expect(await $(prompt).getValue()).toBe("See @README.md ");
    // It covers the buttons below, so it goes once the focus leaves the prompt.
    await fill(prompt, "See @README");
    await expect($(picker)).toBeDisplayed();
    await $(`${dialog}//button[@title="Branch options"]`).click();
    await expect($(picker)).not.toBeExisting();
    await browser.keys("Escape");
    await expect($(prompt)).toBeDisplayed();
    await fill(prompt, "Follow @product");
    await expect($(`${picker}//button[.//span[normalize-space()=${JSON.stringify(SESSION)}]]`)).toBeDisplayed();
    await browser.keys("Tab");
    await browser.keys("Enter");
    await expect($(`${dialog}//*[@role="group"][@aria-label=${JSON.stringify(`Plan ${SESSION}`)}]`)).toBeDisplayed();
    expect(await $(prompt).getValue()).toBe("Follow ");
    await browser.keys("Escape");
    await expect($(dialog)).not.toBeExisting();
  });

  it("copies the plan to another workspace from its ⋯ menu", async () => {
    const other = rpc<{ id: string }>(w, "workspace.create", { name: "Side projects", color: "blue" }).id;
    try {
      await $(artifactsRow).click();
      await $(planRow).click();
      await $('//button[@title="More"]').click();
      await $(sel.button("Copy to workspace…")).click();
      const dialog = '//div[@role="dialog"][.//*[normalize-space()=' + JSON.stringify(`${SESSION} to another workspace`) + "]]";
      await expect($(dialog)).toBeDisplayed();
      // A session's plan is copied, never moved.
      await expect($(`${dialog}//*[contains(normalize-space(), "can only be copied")]`)).toBeDisplayed();
      await $(`${dialog}//button[@role="radio"][starts-with(normalize-space(), "Side projects")]`).click();
      await $(`${dialog}${sel.button("Copy to Side projects")}`).click();
      await expect($(dialog)).not.toBeExisting();
      await browser.waitUntil(() => rpc<{ name: string; home: { workspace?: string; session?: string } }[]>(w, "artifact.list", { workspace: other }).some((a) => a.name === SESSION && !a.home.session), {
        timeoutMsg: "the copy never showed in the other workspace",
      });
    } finally {
      rpc(w, "workspace.delete", { id: other });
    }
  });
});
