// Teammates (X127): hire one from the sidebar's Team section, see it listed
// and its page open, and let it go.

import fs from "node:fs";
import os from "node:os";
import path from "node:path";
import { $, $$, browser, expect } from "@wdio/globals";
import { BIN_DIR, choose, fill, rpc, sel, world } from "../fixtures";

const w = world();

interface Teammate {
  id: string;
  name: string;
  connectors?: string[];
  approves_sessions?: boolean;
  edits_team?: boolean;
  role: string;
  all_projects: boolean;
  project_ids: string[];
  chat_mode?: string | null;
  write_dirs?: string[];
  board_changes?: boolean;
  mode?: string | null;
  reports_to?: string | null;
  max_sessions?: number | null;
  spend_per_day?: number | null;
  routines?: { id: string; name: string; on: boolean; when: { kind: string; at?: string }; text: string; working_days: boolean }[];
}

const tab = (name: string) => `//div[@role="tablist"][@aria-label="Teammate panel"]//button[@role="tab"][normalize-space()="${name}"]`;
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
    await expect($('//header[@aria-label="Teammate"]')).toHaveText(expect.stringContaining("QA · Personal workspace · reports to you"));
    const team = rpc<Teammate[]>(w, "team.list", {});
    expect(team.map((t) => [t.name, t.role, t.all_projects])).toEqual([["Quinn", "QA", true]]);

    // The Profile beside the chat changes the teammate: its role, its
    // projects and whether it may change tasks.
    const profile = '//aside[@aria-label="Profile"]';
    await $(tab("Profile")).click();
    await fill(`${profile}//input[@aria-label="Role"]`, "Tester");
    await $(`${profile}//textarea`).click();
    await expect(row("Quinn")).toHaveText(expect.stringContaining("Tester"));
    const every = $(`${profile}//div[span[normalize-space()="New projects"]]/following-sibling::button[@role="switch"]`);
    await expect(every).toHaveAttribute("aria-checked", "true");
    await every.click();
    await expect(every).toHaveAttribute("aria-checked", "false");
    // Board changes are a limit now (X132): Ask first until the user allows them.
    await $(tab("Routines")).click();
    const allowed = $('//aside[@aria-label="Routines"]//button[@role="radio"][normalize-space()="Allowed"]');
    await expect($('//aside[@aria-label="Routines"]//button[@role="radio"][normalize-space()="Ask first"]')).toHaveAttribute("aria-checked", "true");
    await allowed.click();
    await expect(allowed).toHaveAttribute("aria-checked", "true");
    // X137: Quinn, not the user, approves what its sessions ask.
    const approver = (who: string) => $(`//aside[@aria-label="Routines"]//div[@role="radiogroup"][.//button[normalize-space()="You"]]//button[@role="radio"][normalize-space()="${who}"]`);
    await expect(approver("You")).toHaveAttribute("aria-checked", "true");
    await approver("Quinn").click();
    await expect(approver("Quinn")).toHaveAttribute("aria-checked", "true");
    await browser.waitUntil(() => rpc<Teammate[]>(w, "team.list", {})[0].approves_sessions === true);
    await $(tab("Profile")).click();
    // An emptied role goes back to what it was; the mode of Quinn's sessions is picked here too.
    await fill(`${profile}//input[@aria-label="Role"]`, " ");
    await $(`${profile}//textarea`).click();
    await expect($(`${profile}//input[@aria-label="Role"]`)).toHaveValue("Tester");
    await choose(`${profile}//select[@aria-label="Permission mode"]`, "manual");
    await browser.waitUntil(() => rpc<Teammate[]>(w, "team.list", {})[0].mode === "manual");
    const [quinn] = rpc<Teammate[]>(w, "team.list", {});
    expect([quinn.role, quinn.all_projects, quinn.board_changes, quinn.mode]).toEqual(["Tester", false, true, "manual"]);

    // Quinn's own chat gets its mode and a folder to write in.
    await choose(`${profile}//select[@aria-label="Chat mode"]`, "acceptEdits");
    await expect($(profile)).toHaveText(expect.stringContaining("Quinn also runs file commands such as mkdir and mv in its folders without asking."));
    const notes = fs.mkdtempSync(path.join(fs.realpathSync(os.tmpdir()), "quinn-notes-"));
    await fill(`${profile}//input[@aria-label="Folder path"]`, notes);
    await $(`${profile}//button[normalize-space()="Add"]`).click();
    await expect($(`${profile}//ul[@aria-label="Write folders"]`)).toHaveText(expect.stringContaining(notes));
    await browser.waitUntil(() => rpc<Teammate[]>(w, "team.list", {})[0].write_dirs?.length === 1);
    const [writer] = rpc<Teammate[]>(w, "team.list", {});
    expect([writer.chat_mode, writer.write_dirs]).toEqual(["acceptEdits", [notes]]);
    await $(`${profile}//button[@aria-label="Remove ${notes}"]`).click();
    await browser.waitUntil(() => !rpc<Teammate[]>(w, "team.list", {})[0].write_dirs?.length);

    // A connector Quinn was given shows with its switch on, though this
    // chat lists none; switched off, Quinn asks before using it again.
    rpc(w, "team.update", { id: writer.id, connectors: ["linear"] });
    const linear = $(`${profile}//div[span[normalize-space()="linear"]]/following-sibling::button[@role="switch"]`);
    await expect(linear).toHaveAttribute("aria-checked", "true");
    await expect($(profile)).toHaveText(expect.stringContaining("Not in this chat now"));
    await linear.click();
    await browser.waitUntil(() => !rpc<Teammate[]>(w, "team.list", {})[0].connectors?.length);
    await expect($(profile)).toHaveText(expect.stringContaining("No connectors"));

    // The header's Panel button hides the panel and shows it again.
    const toggle = '//header[@aria-label="Teammate"]//button[normalize-space()="Panel"]';
    await $(toggle).click();
    await expect($(profile)).not.toBeDisplayed();
    await $(toggle).click();
    await expect($(profile)).toBeDisplayed();

    // Paused, its row ends with the pause icon; let go, it leaves the list.
    await $(sel.button("Pause")).click();
    await expect($('//section[@aria-label="Team"]//*[@role="img"][@aria-label="Paused"]')).toBeDisplayed();
    await $('//header[@aria-label="Teammate"]//button[@title="More"]').click();
    await $(sel.button("Let Quinn go")).click();
    await expect(row("Quinn")).not.toBeDisplayed();
    expect(rpc<Teammate[]>(w, "team.list", {})).toEqual([]);
  });

  it("lets a teammate go from its Profile", async () => {
    const ws = rpc<{ id: string }[]>(w, "workspace.list", {});
    rpc(w, "team.hire", { workspace: ws[0].id, name: "Otto", role: "Reviewer" });
    await expect(row("Otto")).toBeDisplayed();
    await row("Otto").click();
    await $(tab("Profile")).click();
    await $('//aside[@aria-label="Profile"]//button[normalize-space()="Let go"]').click();
    await expect(row("Otto")).not.toBeDisplayed();
    expect(rpc<Teammate[]>(w, "team.list", {})).toEqual([]);
  });

  // X131: the Work tab lists the sessions a teammate started, a teammate
  // reports to another, and the user takes a session over.
  it("shows a teammate's work, who it reports to, and takes a session over", async () => {
    const ws = rpc<{ id: string }[]>(w, "workspace.list", {});
    const mira = rpc<Teammate>(w, "team.hire", { workspace: ws[0].id, name: "Mira", role: "CTO" });
    rpc(w, "team.hire", { workspace: ws[0].id, name: "Dez", role: "Designer" });
    const { chat } = rpc<{ chat: number }>(w, "team.chat", { id: mira.id });
    const [project] = rpc<{ id: string; name: string }[]>(w, "project.list", {});
    const started = rpc<{ id: string }>(w, "session.create", { project_id: project.id, name: "Search results", agent: "none", spawned_by: chat });

    await row("Mira").click();
    const work = '//aside[@aria-label="Work"]';
    await expect($(`${work}//span[@aria-label="Work summary"]`)).toHaveText("1 session");
    await expect($(work)).toHaveText(expect.stringContaining("Search results"));
    await expect($(work)).toHaveText(expect.stringContaining(project.name));

    // X138: at Mira's sessions limit, what it asks for waits, and the user cancels it.
    rpc(w, "team.update", { id: mira.id, max_sessions: 1 });
    expect(() => rpc(w, "session.create", { project_id: project.id, name: "Export orders", agent: "none", spawned_by: chat })).toThrow();
    await expect($(`${work}//span[@aria-label="Work summary"]`)).toHaveText("1 session · 1 waiting");
    await $(`${work}//button[@aria-label="Cancel Export orders"]`).click();
    await expect($(`${work}//span[@aria-label="Work summary"]`)).toHaveText("1 session");
    expect(rpc<{ queue?: unknown[] }[]>(w, "team.list", {})[0].queue ?? []).toEqual([]);
    rpc(w, "team.update", { id: mira.id, max_sessions: 0 });

    // Dez reports to Mira; Mira then cannot report to Dez.
    await row("Dez").click();
    await $(tab("Profile")).click();
    await choose('//aside[@aria-label="Profile"]//select[@aria-label="Reports to"]', mira.id);
    await expect($('//header[@aria-label="Teammate"]')).toHaveText(expect.stringContaining("Designer · Personal workspace · reports to Mira"));
    await browser.waitUntil(() => rpc<Teammate[]>(w, "team.list", {}).find((t) => t.name === "Dez")?.reports_to === mira.id);
    await row("Mira").click();
    await $(tab("Profile")).click();
    await expect($('//aside[@aria-label="Profile"]//select[@aria-label="Reports to"]')).toHaveText(expect.not.stringContaining("Dez"));

    // From the Work tab to the session, which the user takes over.
    await $(tab("Work")).click();
    await $(`${work}//button[@aria-label="Open Search results"]`).click();
    await $(sel.button("Take over")).click();
    await expect($(sel.button("Take over"))).not.toBeDisplayed();
    const session = rpc<{ id: string; teammate?: string | null; taken_from?: string | null }[]>(w, "session.list", {}).find((s) => s.id === started.id);
    expect([session?.teammate ?? null, session?.taken_from]).toEqual([null, mira.id]);
    // The sidebar marks one row: the open session, then the teammate in its place.
    const current = '//*[@role="button"][@aria-current="true"]';
    await expect($$(current)).toBeElementsArrayOfSize(1);
    await expect($(current)).toHaveText(expect.stringContaining("Search results"));
    await row("Mira").click();
    await expect($(`${work}//span[@aria-label="Work summary"]`)).toHaveText("No sessions");
    await expect($$(current)).toBeElementsArrayOfSize(1);
    await expect(row("Mira")).toHaveAttribute("aria-current", "true");
  });

  // X132: the Routines tab adds a routine, switches it off, and sets the limits.
  it("adds a routine to a teammate and sets its limits", async () => {
    const ws = rpc<{ id: string }[]>(w, "workspace.list", {});
    const mira = rpc<Teammate>(w, "team.hire", { workspace: ws[0].id, name: "Rina", role: "CTO" });
    expect([mira.max_sessions, mira.spend_per_day]).toEqual([4, 20]);
    const rina = () => rpc<Teammate[]>(w, "team.list", {}).find((t) => t.name === "Rina")!;
    await row("Rina").click();
    await $(tab("Routines")).click();
    const routines = '//aside[@aria-label="Routines"]';
    await expect($(routines)).toHaveText(expect.stringContaining("No routines"));

    await $(`${routines}//button[normalize-space()="New routine…"]`).click();
    const dialog = '//div[@role="dialog"]';
    const add = `${dialog}//button[normalize-space()="Add routine"]`;
    await expect($(add)).toBeDisabled();
    await fill(`${dialog}//input[@aria-label="Name"]`, "Morning stand-up");
    await $(`${dialog}//button[@role="radio"][normalize-space()="On a schedule"]`).click();
    await fill(`${dialog}//input[@aria-label="Time of day"]`, "09:00");
    await fill(`${dialog}//textarea[@aria-label="What to do"]`, "Summarise the board.");
    await $(add).click();
    await expect($(`${routines}//div[@data-routine="Morning stand-up"]`)).toHaveText(expect.stringContaining("Weekdays at 9:00. Summarise the board."));
    await browser.waitUntil(() => rina().routines?.length === 1);
    const [routine] = rina().routines!;
    expect([routine.name, routine.on, routine.when, routine.text, routine.working_days]).toEqual(["Morning stand-up", true, { kind: "schedule", at: "9:00" }, "Summarise the board.", true]);

    // Switched off, it stays listed.
    await $(`${routines}//div[@data-routine="Morning stand-up"]//button[@role="switch"]`).click();
    await browser.waitUntil(() => rina().routines?.[0].on === false);

    // The limits: 8 sessions at once, no limit on spending.
    const pick = (label: string, option: string) => $(`${routines}//div[span[normalize-space()="${label}"]]/following-sibling::div[@role="radiogroup"]//button[normalize-space()="${option}"]`);
    await expect(pick("Sessions at once", "4")).toHaveAttribute("aria-checked", "true");
    await pick("Sessions at once", "8").click();
    await pick("Spend per day", "No limit").click();
    await browser.waitUntil(() => rina().max_sessions === 8 && rina().spend_per_day == null);

    // Edited from its card, then removed.
    await $(`${routines}//button[@aria-label="Edit Morning stand-up"]`).click();
    await $(`${dialog}//button[normalize-space()="Remove"]`).click();
    await browser.waitUntil(() => !rina().routines?.length);
    await expect($(routines)).toHaveText(expect.stringContaining("No routines"));
  });

  // 1DE-70: a teammate's page opens on the tab it was left on; another
  // teammate still opens on its own, Work. Follows the case above, whose
  // Rina it opens.
  it("opens a teammate on the tab it was left on after leaving its page", async () => {
    const ws = rpc<{ id: string }[]>(w, "workspace.list", {});
    rpc(w, "team.hire", { workspace: ws[0].id, name: "Tess", role: "QA" });
    await expect(row("Tess")).toBeDisplayed();
    const routines = $('//aside[@aria-label="Routines"]');
    const work = $('//aside[@aria-label="Work"]');
    await row("Rina").click();
    await $(tab("Routines")).click();
    await expect(routines).toBeDisplayed();

    await row("Tess").click();
    await expect($('//header[@aria-label="Teammate"]//h1')).toHaveText("Tess");
    await expect(work).toBeDisplayed();
    await $('//section[@aria-label="Team"]//button[@title="Team overview"]').click();
    await expect($('//header[@aria-label="Team overview"]')).toBeDisplayed();

    await row("Rina").click();
    await expect($('//header[@aria-label="Teammate"]//h1')).toHaveText("Rina");
    await expect(routines).toBeDisplayed();
    await expect($(tab("Routines"))).toHaveAttribute("aria-selected", "true");
    await row("Tess").click();
    await expect(work).toBeDisplayed();
  });

  // X133: the Memory tab lists a teammate's files, edits one and finds a line.
  it("shows a teammate's memory, saves an edit and searches it", async () => {
    const ws = rpc<{ id: string }[]>(w, "workspace.list", {});
    const nora = rpc<Teammate>(w, "team.hire", { workspace: ws[0].id, name: "Nora", role: "QA" });
    rpc(w, "team.memory_write", { id: nora.id, path: "TEAM.md", text: "- Ship small PRs (from you)\n" });
    await row("Nora").click();
    await $(tab("Memory")).click();
    const memory = '//aside[@aria-label="Memory"]';
    const file = (name: string) => $(`${memory}//button[@data-memory="${name}"]`);
    await expect(file("MEMORY.md")).toHaveText(expect.stringContaining("own notes · 0 / 2,500"));
    await expect(file("TEAM.md")).toHaveText(expect.stringContaining("shared by team · 28 / 2,500"));
    await expect($(memory)).toHaveText(expect.stringContaining("Nothing logged yet"));

    await file("MEMORY.md").click();
    const dialog = '//div[@role="dialog"]';
    const save = `${dialog}//button[normalize-space()="Save"]`;
    await expect($(save)).toBeDisabled();
    await fill(`${dialog}//textarea[@aria-label="MEMORY.md"]`, "Deploys go out on Tuesdays.");
    await expect($(`${dialog}//span[@aria-label="Size"]`)).toHaveText("27 / 2,500");
    await $(save).click();
    await expect(file("MEMORY.md")).toHaveText(expect.stringContaining("own notes · 27 / 2,500"));
    expect(rpc<{ text: string }>(w, "team.memory_read", { id: nora.id, path: "MEMORY.md" }).text).toBe("Deploys go out on Tuesdays.");

    await fill(`${memory}//input[@aria-label="Search memory"]`, "tuesdays");
    await expect($(`${memory}//button[@data-hit="MEMORY.md"]`)).toHaveText(expect.stringContaining("Deploys go out on Tuesdays."));
  });

  // X134: the team overview sums the workspace's team up and opens a teammate.
  it("shows the team overview and opens a teammate from it", async () => {
    for (const t of rpc<Teammate[]>(w, "team.list", {})) rpc(w, "team.let_go", { id: t.id });
    const [ws] = rpc<{ id: string; name: string }[]>(w, "workspace.list", {});
    rpc<Teammate>(w, "team.hire", { workspace: ws.id, name: "Ola", role: "Reviewer" });
    await expect(row("Ola")).toBeDisplayed();
    const overviewButton = $('//section[@aria-label="Team"]//button[@title="Team overview"]');
    await overviewButton.click();
    // The overview's button is the one thing the sidebar marks while it shows.
    await expect(overviewButton).toHaveAttribute("aria-current", "true");
    await expect($$('//*[@role="button" or self::button][@aria-current="true"]')).toBeElementsArrayOfSize(1);
    await expect($('//header[@aria-label="Team overview"]//span[@aria-label="Team summary"]')).toHaveText(`1 teammate in ${ws.name} · No sessions running · $0 of $20 spent today`);
    const line = $('//table[@aria-label="Teammates"]//tr[@data-teammate="Ola"]');
    await expect(line).toHaveText(expect.stringContaining("Reviewer · reports to you"));
    await expect(line).toHaveText(expect.stringContaining("$0 / $20"));
    // X135: what a teammate did shows in its row and under Today.
    await expect($('//section[@aria-label="Today"]')).toHaveText(expect.stringContaining("Nothing yet today."));
    const ola = rpc<Teammate[]>(w, "team.list", {}).find((t) => t.name === "Ola")!;
    const { chat } = rpc<{ chat: number }>(w, "team.chat", { id: ola.id });
    const [project] = rpc<{ id: string; name: string }[]>(w, "project.list", {});
    rpc(w, "session.create", { project_id: project.id, name: "Fix login", agent: "none", spawned_by: chat });
    await expect(line).toHaveText(expect.stringContaining(`started Fix login in ${project.name} · just now`));
    await expect($('//section[@aria-label="Today"]//li')).toHaveText(expect.stringContaining(`Ola started Fix login in ${project.name}`));
    await line.click();
    await expect($('//header[@aria-label="Teammate"]//h1')).toHaveText("Ola");
    await expect(overviewButton).not.toHaveAttribute("aria-current");
    await expect(row("Ola")).toHaveAttribute("aria-current", "true");
  });

  // X141: an agent changes a teammate's profile and asks to hire one; what
  // widens a teammate's reach and every hire wait for the user's click.
  it("allows a profile change and a hire an agent asked for", async () => {
    for (const t of rpc<Teammate[]>(w, "team.list", {})) rpc(w, "team.let_go", { id: t.id });
    const [project] = rpc<{ id: string; name: string }[]>(w, "project.list", {});
    const s = rpc<{ id: string; path: string; workspace_id: string }>(w, "session.create", { project_id: project.id, name: "Team admin", agent: "none" });
    rpc<Teammate>(w, "team.hire", { workspace: s.workspace_id, name: "Mira", role: "CTO" });
    await expect(row("Mira")).toBeDisplayed();
    // The agent's command, run in a terminal of the session as an agent runs it.
    const agent = (args: string) =>
      rpc(w, "terminal.create", { cwd: s.path, session_id: s.id, command: ["/bin/sh", "-c", `"${path.join(BIN_DIR, "moonlet")}" team ${args}; exec sleep 600`], title: "e2e-team" });
    agent("set Mira --role 'Staff manager' --chat-mode auto --edits-team on");
    await browser.waitUntil(() => rpc<Teammate[]>(w, "team.list", {})[0].role === "Staff manager");
    expect(rpc<Teammate[]>(w, "team.list", {})[0].chat_mode ?? null).toBe(null);

    await row("Mira").click();
    const card = $('//div[@role="group"][@aria-label="Profile change"]');
    await expect(card).toHaveText(expect.stringContaining("Team admin asks to change Mira's profile"));
    await expect(card).toHaveText(expect.stringContaining("Mode of Mira's chat: Manual → Auto"));
    await expect(card).toHaveText(expect.stringContaining("Mira may change teammates' profiles: off → on"));
    await card.$('.//button[normalize-space()="Allow"]').click();
    await expect(card).not.toBeExisting();
    await browser.waitUntil(() => rpc<Teammate[]>(w, "team.list", {})[0].edits_team === true);
    expect(rpc<Teammate[]>(w, "team.list", {})[0].chat_mode).toBe("auto");
    await $(tab("Routines")).click();
    await expect($('//aside[@aria-label="Routines"]//div[@role="radiogroup"][.//button[normalize-space()="Not allowed"]]//button[normalize-space()="Allowed"]')).toHaveAttribute("aria-checked", "true");

    agent(`hire Rhea --role QA --projects ${project.name}`);
    await $('//section[@aria-label="Team"]//button[@title="Team overview"]').click();
    const hire = $('//div[@role="group"][@aria-label="Hire"]');
    await expect(hire).toHaveText(expect.stringContaining("Team admin asks to hire Rhea"), { wait: 15_000 });
    await expect(hire).toHaveText(expect.stringContaining(`Projects: ${project.name}`));
    await hire.$('.//button[normalize-space()="Hire"]').click();
    await expect(hire).not.toBeExisting();
    await expect(row("Rhea")).toBeDisplayed();
    await expect($('//table[@aria-label="Teammates"]//tr[@data-teammate="Rhea"]')).toHaveText(expect.stringContaining("QA"));
  });

  // X148: a routine an agent asked for, on a teammate that acts unasked.
  it("allows a routine an agent asked for, and lists it in the Routines tab", async () => {
    for (const t of rpc<Teammate[]>(w, "team.list", {})) rpc(w, "team.let_go", { id: t.id });
    const [project] = rpc<{ id: string }[]>(w, "project.list", {});
    const s = rpc<{ id: string; path: string; workspace_id: string }>(w, "session.create", { project_id: project.id, name: "Routine ask", agent: "none" });
    const nell = rpc<Teammate>(w, "team.hire", { workspace: s.workspace_id, name: "Nell", role: "QA" });
    rpc(w, "team.update", { id: nell.id, board_changes: true });
    await expect(row("Nell")).toBeDisplayed();
    rpc(w, "terminal.create", {
      cwd: s.path,
      session_id: s.id,
      command: ["/bin/sh", "-c", `"${path.join(BIN_DIR, "moonlet")}" team routine add Nell --name Smoke --at 18:00 --working-days --do 'Run the smoke test.'; exec sleep 600`],
      title: "e2e-team",
    });
    await row("Nell").click();
    const card = $('//div[@role="group"][@aria-label="Profile change"]');
    await expect(card).toHaveText(expect.stringContaining("Routine Smoke: new, every working day at 18:00"));
    await expect(card).toHaveText(expect.stringContaining("Run the smoke test."));
    await card.$('.//button[normalize-space()="Allow"]').click();
    await expect(card).not.toBeExisting();
    await $(tab("Routines")).click();
    await expect($('//aside[@aria-label="Routines"]//div[@data-routine="Smoke"]')).toHaveText(expect.stringContaining("Weekdays at 18:00."));
  });

  // Long Markdown instructions scroll inside the card, which keeps to 30% of
  // the window, so Allow stays in view.
  it("shows long instructions an agent asked for as Markdown that scrolls above Allow", async () => {
    for (const t of rpc<Teammate[]>(w, "team.list", {})) rpc(w, "team.let_go", { id: t.id });
    const [project] = rpc<{ id: string }[]>(w, "project.list", {});
    const s = rpc<{ id: string; path: string; workspace_id: string }>(w, "session.create", { project_id: project.id, name: "Long ask", agent: "none" });
    // A teammate that changes tasks acts unasked, so new instructions wait for the user.
    const nell = rpc<Teammate>(w, "team.hire", { workspace: s.workspace_id, name: "Nell", role: "CTO" });
    rpc(w, "team.update", { id: nell.id, board_changes: true });
    await expect(row("Nell")).toBeDisplayed();
    // As an agent passes a file of Markdown: `--instructions "$(cat SKILL.md)"`.
    const steps = Array.from({ length: 80 }, (_, i) => `- **Step ${i + 1}**: hand it over`).join("\n");
    fs.writeFileSync(path.join(s.path, "NELL.md"), `You are Nell.\n\n## Delegate\n\n${steps}\n`);
    rpc(w, "terminal.create", {
      cwd: s.path,
      session_id: s.id,
      command: ["/bin/sh", "-c", `"${path.join(BIN_DIR, "moonlet")}" team set Nell --chat-mode auto --instructions "$(cat NELL.md)"; exec sleep 600`],
      title: "e2e-team",
    });

    await row("Nell").click();
    const card = $('//div[@role="group"][@aria-label="Profile change"]');
    await expect(card.$('.//h2[normalize-space()="Delegate"]')).toBeExisting();
    await expect(card.$('.//strong[normalize-space()="Step 80"]')).toBeExisting();
    // Each one-line change comes before the long text, so none is out of view.
    await expect(card.$('.//ul[@aria-label="Changes"]/li[1]')).toHaveText("Mode of Nell's chat: Manual → Auto");
    // The area under the chat, with every card in it, keeps to 30% of the window.
    const height = await $('//div[@role="group"][@aria-label="Profile change"]/..').getSize("height");
    const viewport = await browser.execute(() => window.innerHeight);
    expect(height).toBeLessThanOrEqual(Math.ceil(viewport * 0.3));
    // Raw shows the instructions as they will be saved.
    await card.$('.//button[normalize-space()="Raw"]').click();
    await expect(card.$(".//pre")).toHaveText(expect.stringContaining("## Delegate\n\n- **Step 1**: hand it over"));
    const allow = card.$('.//button[normalize-space()="Allow"]');
    await expect(allow).toBeDisplayedInViewport();
    await allow.click();
    await expect(card).not.toBeExisting();
    await browser.waitUntil(() => rpc<Teammate[]>(w, "team.list", {})[0].chat_mode === "auto");
    expect(rpc<{ instructions: string }[]>(w, "team.list", {})[0].instructions).toContain("## Delegate\n\n- **Step 1**: hand it over");
  });
});
