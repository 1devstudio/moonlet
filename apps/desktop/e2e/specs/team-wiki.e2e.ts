// The team wiki (X142 phase 4): open it from the sidebar's Team section, the
// index first, search it, open a page, and the unavailable state.

import fs from "node:fs";
import path from "node:path";
import { $, $$, browser, expect } from "@wdio/globals";
import { SESSION, fill, labelNamesIn, rpc, sel, world } from "../fixtures";

const w = world();
const wikiDir = () => path.join(w.home, "team", ".shared", rpc<{ id: string }[]>(w, "workspace.list", {})[0].id, "wiki");

const list = '//nav[@aria-label="Wiki pages"]';
const reader = '//section[@aria-label="Wiki page"]';

/** The list's scroll offset, or sets it when `to` is given. */
const listScroll = (to?: number) =>
  browser.execute((x: string, t: number | null) => {
    const el = document.evaluate(x, document, null, XPathResult.FIRST_ORDERED_NODE_TYPE, null).singleNodeValue as HTMLElement;
    if (typeof t === "number") el.scrollTop = t;
    return el.scrollTop;
  }, `${list}//div[@aria-busy]`, to ?? null);

describe("team wiki", () => {
  let wiki = "";

  before(() => {
    wiki = wikiDir();
    fs.mkdirSync(path.join(wiki, "team"), { recursive: true });
    fs.mkdirSync(path.join(wiki, "projects"), { recursive: true });
    fs.writeFileSync(path.join(wiki, "index.md"), "# Index\n\nStart at [Release process](team/release-process.md).\n");
    fs.writeFileSync(path.join(wiki, "team", "code-review.md"), "# Code review\n\nTwo approvals before a merge.\n");
    fs.writeFileSync(path.join(wiki, "team", "release-process.md"), "# Release process\n\n## Current\n\nWe release the phone app with fastlane.\n\n![Release flow](https://example.com/flow.png)\n");
  });

  after(() => {
    fs.rmSync(wiki, { recursive: true, force: true });
  });

  it("opens from the Team section on the index, finds a page and follows a link", async () => {
    const row = $('//section[@aria-label="Team"]//div[@role="button"][@data-team-wiki]');
    await expect(row).toBeDisplayed({ wait: 30_000 });
    await row.click();

    await expect($('//header[@aria-label="Wiki"]//h1')).toHaveText("Wiki");
    await expect($('//header[@aria-label="Wiki"]')).toHaveText(expect.stringContaining("3 pages · written by the team, read only here"));
    // The index first, then Team-wide.
    await expect($(`${list}//button[@data-page]`)).toHaveAttribute("data-page", "index.md");
    expect(await $$(`${list}//button[@data-page]`).map((b) => b.getAttribute("data-page"))).toEqual(["index.md", "team/code-review.md", "team/release-process.md"]);
    await expect($(`${list}//button[@aria-current="page"]`)).toHaveAttribute("data-page", "index.md");
    await expect($(`${reader}//article`)).toHaveText(expect.stringContaining("Start at Release process."));

    // A wiki link opens the page in the reader; its image shows as alt text.
    await $(`${reader}//article//a[normalize-space()="Release process"]`).click();
    await expect($(`${reader}//article`)).toHaveText(expect.stringContaining("We release the phone app with fastlane."));
    await expect($(`${reader}//article//em[@class="wiki-alt"]`)).toHaveText("Release flow");
    await expect($(`${reader}//article//img`)).not.toExist();
    await expect($(`${list}//button[@aria-current="page"]`)).toHaveAttribute("data-page", "team/release-process.md");
    // ⌘[ and ⌘] go back and forward, and show the focus rings as Tab does.
    await browser.execute(() => document.body.classList.remove("kbd-nav"));
    await browser.keys(["Meta", "["]);
    await expect($(`${list}//button[@aria-current="page"]`)).toHaveAttribute("data-page", "index.md");
    expect(await browser.execute(() => document.body.classList.contains("kbd-nav"))).toBe(true);
    await browser.keys(["Meta", "]"]);
    await expect($(`${list}//button[@aria-current="page"]`)).toHaveAttribute("data-page", "team/release-process.md");

    // Search lists the pages that mention the words, with the line.
    await fill(`${list}//input[@type="search"]`, "approvals");
    await expect($(`${list}//*[@role="status"]`)).toHaveText('1 page mentions "approvals"');
    const hit = $(`${list}//button[@data-hit="team/code-review.md"]`);
    await expect(hit).toHaveText(expect.stringContaining("Two approvals before a merge."));
    await hit.click();
    await expect($(`${reader}//article`)).toHaveText(expect.stringContaining("Two approvals before a merge."));

    await fill(`${list}//input[@type="search"]`, "kubernetes");
    await expect($(`${list}//*[@role="status"]`)).toHaveText('No page mentions "kubernetes"');
    await fill(`${list}//input[@type="search"]`, "");
  });

  it("shows a title with a bidi override in its order, in the row, the breadcrumb and the page", async () => {
    const page = path.join(wiki, "team", "safe-name.md");
    fs.writeFileSync(page, "# safe \u202etxt.exe\n\nOpen safe \u202etxt.exe or safe &#x202E;txt.exe.\n");
    try {
      await $(sel.sessionRow(SESSION)).click();
      await expect($('//header[@aria-label="Wiki"]')).not.toExist();
      await $('//section[@aria-label="Team"]//div[@role="button"][@data-team-wiki]').click();
      const row = $(`${list}//button[@data-page="team/safe-name.md"]`);
      await expect(row).toHaveText(expect.stringContaining("safe txt.exe"));
      await fill(`${list}//input[@type="search"]`, "Open safe");
      await expect($(`${list}//button[@data-hit="team/safe-name.md"]`)).toHaveText(expect.stringContaining("Open safe txt.exe or safe"));
      await fill(`${list}//input[@type="search"]`, "");
      await row.click();
      await expect($(`${reader}//nav[@aria-label="Wiki page path"]//bdi[@aria-current="page"]`)).toHaveText("safe txt.exe");
      await expect($(`${reader}//article`)).toHaveText(expect.stringContaining("Open safe txt.exe or safe txt.exe."));
    } finally {
      fs.unlinkSync(page);
    }
  });

  it("shows an old permanent page without Stale in its row, and Permanent under its date, where an old page shows Stale (5g)", async () => {
    const yearAgo = new Date(Date.now() - 365 * 86_400_000);
    const kept = path.join(wiki, "team", "naming.md");
    const old = path.join(wiki, "team", "old-rule.md");
    fs.writeFileSync(kept, "# Naming\n\n## Current\n\nPermanent: yes\n\nKebab case for every file.\n\n## History\n\n- 2025-01-02: confirmed by the user.\n");
    fs.writeFileSync(old, "# Old rule\n\n## Current\n\nShip on Fridays.\n\n## History\n\n- 2025-01-02: agreed.\n");
    for (const f of [kept, old]) fs.utimesSync(f, yearAgo, yearAgo);
    try {
      await $(sel.sessionRow(SESSION)).click();
      await $('//section[@aria-label="Team"]//div[@role="button"][@data-team-wiki]').click();
      const keptRow = $(`${list}//button[@data-page="team/naming.md"]`);
      const oldRow = $(`${list}//button[@data-page="team/old-rule.md"]`);
      // Indexed: the titles are read, and the old page is stale.
      await expect(keptRow).toHaveText(expect.stringContaining("Naming"));
      await expect(oldRow).toHaveText(expect.stringContaining("Stale"));
      await expect(keptRow).not.toHaveText(expect.stringContaining("Stale"));
      // Its age shows as for any page.
      await expect(keptRow).toHaveText(expect.stringMatching(/\d+ (mo|yr)/));
      await oldRow.click();
      // A screen reader is told the whole line, by one element's name.
      await browser.waitUntil(async () => (await labelNamesIn(reader)).some((n) => n.startsWith("Stale, ")), { timeoutMsg: "no Stale line named for a screen reader" });
      const stale = (await labelNamesIn(reader)).filter((n) => n.startsWith("Stale, "));
      expect(stale).toEqual([expect.stringMatching(/^Stale, no History entry since \d{1,2} Jan 2025$/)]);
      expect(await labelNamesIn(reader)).not.toContain("Permanent, doesn't go stale");
      await keptRow.click();
      await expect($(`${reader}//*[@aria-label="Permanent, doesn't go stale"]`)).toHaveText("Permanent · doesn't go stale");
      expect((await labelNamesIn(reader)).filter((n) => n.startsWith("Permanent") || n.startsWith("Stale"))).toEqual(["Permanent, doesn't go stale"]);
      // The page's own line stays in its text.
      await expect($(`${reader}//article`)).toHaveText(expect.stringContaining("Permanent: yes"));
    } finally {
      fs.unlinkSync(kept);
      fs.unlinkSync(old);
    }
  });

  it("says the wiki is unavailable on this Mac, and still opens its pages", async () => {
    // `team/` swapped for a link: no chat gets the wiki (reason "folders").
    const outside = path.join(w.root, "wiki-team-outside");
    fs.renameSync(path.join(wiki, "team"), outside);
    fs.symlinkSync(outside, path.join(wiki, "team"));
    try {
      // Leave for the session and come back, so the list is read again.
      await $(sel.sessionRow(SESSION)).click();
      await expect($('//header[@aria-label="Wiki"]')).not.toExist();
      await $('//section[@aria-label="Team"]//div[@role="button"][@data-team-wiki]').click();
      await expect($('//*[@role="alert"]')).toHaveText(expect.stringContaining("The team's wiki is unavailable on this Mac: a wiki folder is missing or is a link to another folder"));
      await expect($('//*[@role="alert"]')).toHaveText(expect.stringContaining("Teammates can't read or write it until this is fixed."));
      await expect($(`${reader}//article`)).toHaveText(expect.stringContaining("Start at Release process."));
    } finally {
      fs.rmSync(path.join(wiki, "team"));
      fs.renameSync(outside, path.join(wiki, "team"));
    }
  });

  it("says when there is no wiki, marks a page it cannot read, and opens from a teammate's Memory tab", async () => {
    const wikiRow = $('//section[@aria-label="Team"]//div[@role="button"][@data-team-wiki]');
    const reopen = async () => {
      await $(sel.sessionRow(SESSION)).click();
      await expect($('//header[@aria-label="Wiki"]')).not.toExist();
      await wikiRow.click();
    };

    fs.renameSync(wiki, `${wiki}-was`);
    try {
      await reopen();
      await expect($(sel.text("No wiki yet"))).toBeDisplayed();
      await expect($('//header[@aria-label="Wiki"]')).toHaveText(expect.stringContaining("Personal · written by the team, read only here"));
    } finally {
      fs.renameSync(`${wiki}-was`, wiki);
    }

    // A page that is not UTF-8 text is listed, and cannot be read.
    const extra = ["broken.md", ...Array.from({ length: 30 }, (_, i) => `topic-${i}.md`)].map((f) => path.join(wiki, "team", f));
    fs.writeFileSync(extra[0], Buffer.from([0x23, 0x20, 0xff, 0xfe, 0x0a]));
    extra.slice(1).forEach((f, i) => fs.writeFileSync(f, `# Topic ${i}\n`));
    try {
      await reopen();
      // The wiki's keys show the focus rings, as Tab does, also after a mouse click.
      const kbdNav = () => browser.execute(() => document.body.classList.contains("kbd-nav"));
      await $(`${list}//button[@data-page="index.md"]`).click();
      await browser.execute(() => document.body.classList.remove("kbd-nav"));
      await browser.keys("ArrowDown");
      expect(await kbdNav()).toBe(true);
      // "/" goes to the search field. (A mouse press takes kbd-nav off in main.tsx; the driver's click sends none, so it is taken off here.)
      await $(`${list}//button[@data-page="index.md"]`).click();
      await browser.execute(() => document.body.classList.remove("kbd-nav"));
      await browser.keys("/");
      await expect($(`${list}//input[@type="search"]`)).toBeFocused();
      expect(await kbdNav()).toBe(true);
      // A query is 200 characters at most, as the daemon takes it.
      await expect($(`${list}//input[@type="search"]`)).toHaveAttribute("maxlength", "200");
      // Team-wide holds 33 pages: 8 shown, then "Show all 33".
      await expect($$(`${list}//div[@aria-label="Team-wide"]//button[@data-page]`)).toBeElementsArrayOfSize(8);
      await $(`${list}//button[normalize-space()="Show all 33"]`).click();
      await expect($$(`${list}//div[@aria-label="Team-wide"]//button[@data-page]`)).toBeElementsArrayOfSize(33);

      // A mouse click focuses the row it hits (WebKit focuses no button on click), so Down goes on from there.
      const focused = () => browser.execute(() => document.activeElement?.getAttribute("data-page") ?? document.activeElement?.getAttribute("data-hit") ?? null);
      const press = async (xpath: string) => {
        await browser.execute((x: string) => (document.evaluate(x, document, null, XPathResult.FIRST_ORDERED_NODE_TYPE, null).singleNodeValue as HTMLElement).scrollIntoView({ block: "center" }), xpath);
        await browser.action("pointer", { parameters: { pointerType: "mouse" } }).move({ origin: await $(xpath) }).down().up().perform();
      };
      await press(`${list}//button[@data-page="team/code-review.md"]`);
      expect(await focused()).toBe("team/code-review.md");
      await browser.keys("ArrowDown");
      expect(await focused()).toBe("team/release-process.md");
      await fill(`${list}//input[@type="search"]`, "approvals");
      await press(`${list}//button[@data-hit="team/code-review.md"]`);
      expect(await focused()).toBe("team/code-review.md");
      await fill(`${list}//input[@type="search"]`, "");

      // Scrolled down one search's results, the next search shows its own from the top.
      await fill(`${list}//input[@type="search"]`, "Topic");
      await expect($(`${list}//*[@role="status"]`)).toHaveText('30 pages mention "Topic"');
      expect(await listScroll(100_000)).toBeGreaterThan(0);
      await fill(`${list}//input[@type="search"]`, "opic");
      await expect($(`${list}//*[@role="status"]`)).toHaveText('30 pages mention "opic"');
      expect(await listScroll()).toBe(0);
      await fill(`${list}//input[@type="search"]`, "");

      const broken = $(`${list}//button[@data-page="team/broken.md"]`);
      await broken.click();
      await expect($(`${reader}//*[@role="alert"]`)).toHaveText(expect.stringContaining("Couldn't read this page"));
      await expect($(`${reader}//*[@role="alert"]`)).toHaveText(expect.stringContaining("the page is not UTF-8 text"));
      await expect($(reader)).toHaveText(expect.stringContaining("team/broken.md"));
      await expect(broken).toHaveAttribute("aria-label", expect.stringContaining(", can't read"));
      await expect($(`${reader}//button[normalize-space()="Try again"]`)).toBeDisplayed();
    } finally {
      for (const f of extra) fs.unlinkSync(f);
    }

    // A teammate's Memory tab opens the same page.
    const t = rpc<{ id: string }>(w, "team.hire", { workspace: rpc<{ id: string }[]>(w, "workspace.list", {})[0].id, name: "Wren", role: "Docs", all_projects: true });
    try {
      await $('//section[@aria-label="Team"]//div[@data-teammate="Wren"]').click();
      await $('//div[@role="tablist"][@aria-label="Teammate panel"]//button[@role="tab"][normalize-space()="Memory"]').click();
      const memoryRow = $('//aside[@aria-label="Memory"]//button[@data-team-wiki]');
      await expect(memoryRow).toHaveText(expect.stringContaining("Team wiki"));
      await expect(memoryRow).toHaveText(expect.stringContaining("3 pages"));
      await memoryRow.click();
      await expect($('//header[@aria-label="Wiki"]//h1')).toHaveText("Wiki");
      await expect($('//section[@aria-label="Team"]//div[@data-team-wiki][@aria-current="true"]')).toBeDisplayed();

      // Back to the teammate: its Memory tab is still the one selected.
      await $('//section[@aria-label="Team"]//div[@data-teammate="Wren"]').click();
      await expect($('//div[@role="tablist"][@aria-label="Teammate panel"]//button[@role="tab"][@aria-selected="true"]')).toHaveText("Memory");
      await expect($('//aside[@aria-label="Memory"]//button[@data-team-wiki]')).toBeDisplayed();
    } finally {
      rpc(w, "team.let_go", { id: t.id });
    }
  });
});
