import { describe, expect, it } from "vitest";
import { goalMentions, insertMention, mentionAt, mentionRows } from "./channelMention";

describe("the @ menu (X146)", () => {
  it("opens on an @ that starts a word, with what is typed after it", () => {
    expect(mentionAt("ask @no", 7)).toEqual({ at: 4, query: "no" });
    expect(mentionAt("@", 1)).toEqual({ at: 0, query: "" });
    // Only up to the caret; never inside an address or after a space.
    expect(mentionAt("@noa later", 2)).toEqual({ at: 0, query: "n" });
    expect(mentionAt("mail me@no", 10)).toBeNull();
    expect(mentionAt("@noa done", 9)).toBeNull();
  });

  it("lists the channel's teammates with what each does", () => {
    const members = [
      { id: "bob", name: "Bob", role: "Engineer", paused: false, atLimit: false },
      { id: "noa", name: "Noa", role: "QA", paused: false, atLimit: false },
      { id: "nils", name: "Nils", role: "Designer", paused: true, atLimit: false },
      { id: "nora", name: "Nora", role: "CTO", paused: false, atLimit: true },
      { id: "ned", name: "Ned", role: "Writer", paused: false, atLimit: false },
    ];
    const working = [
      { teammate: "bob", name: "Render tables" },
      { teammate: "bob", name: "Push wiki" },
      { teammate: "noa", name: "Smoke test" },
    ];
    expect(mentionRows("", members, working).map((r) => [r.name, r.state])).toEqual([
      ["Bob", "working on 2 sessions"],
      ["Noa", "working on Smoke test"],
      ["Nils", "paused"],
      ["Nora", "at its daily limit"],
      ["Ned", "resting"],
    ]);
    expect(mentionRows("NO", members, working).map((r) => r.id)).toEqual(["noa", "nora"]);
  });

  it("says a teammate answering in the channel is working, and one that asks needs you", () => {
    const m = (id: string, name: string) => ({ id, name, role: "", paused: false, atLimit: false });
    const rows = mentionRows("", [m("marvin", "Marvin"), m("bob", "Bob"), m("ned", "Ned")], [], [{ teammate: "marvin", state: "working" }, { teammate: "bob", state: "blocked" }]);
    expect(rows.map((r) => [r.name, r.state])).toEqual([["Marvin", "working"], ["Bob", "needs you"], ["Ned", "resting"]]);
  });

  it("puts the name in place of what was typed", () => {
    expect(insertMention("ask @no about it", 7, 4, "Noa")).toEqual({ text: "ask @Noa about it", caret: 9 });
    expect(insertMention("@", 1, 0, "Bob")).toEqual({ text: "@Bob ", caret: 5 });
  });
});

describe("the @ menu in New channel's goal (X146)", () => {
  const team = [
    { id: "bob", name: "Bob", role: "Engineer", checked: true },
    { id: "noa", name: "Noa", role: "QA", checked: false },
    { id: "nils", name: "Nils", role: "Designer", checked: false },
  ];

  it("lists the workspace's teammates, saying who is invited", () => {
    expect(goalMentions("@", 1, team)).toEqual({
      at: 0,
      rows: [
        { id: "bob", name: "Bob", role: "Engineer", state: "invited" },
        { id: "noa", name: "Noa", role: "QA", state: "" },
        { id: "nils", name: "Nils", role: "Designer", state: "" },
      ],
    });
    expect(goalMentions("ask @no", 7, team)?.rows.map((r) => r.id)).toEqual(["noa"]);
  });

  it("is closed outside an @word and when no teammate matches", () => {
    expect(goalMentions("filter the board", 16, team)).toBeNull();
    expect(goalMentions("@zed", 4, team)).toBeNull();
  });
});
