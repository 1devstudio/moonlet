import { describe, expect, it } from "vitest";
import { followUps, mentions, taskKeys, wakeLine, wakeTargets, taskOwner } from "./channelWakes";

const team: [string, string][] = [
  ["bob", "Bob"],
  ["noa", "Noa"],
  ["dieter", "Dieter"],
];

describe("whom a message wakes (X146, as X145)", () => {
  it("mentions", () => {
    // The daemon's own cases (channels.rs › mentions_and_task_keys_are_found_in_the_text).
    expect(mentions("@Bob build the search API, @Noa test it", team)).toEqual(["bob", "noa"]);
    expect(mentions("@noa re-run it once @Bob pushes, @noa", team)).toEqual(["noa", "bob"]);
    expect(mentions("mail bob@Bob.dev, ask @Bobby or @Zed", team)).toEqual([]);
    expect(mentions("(@Dieter) can you draw the empty result?", team)).toEqual(["dieter"]);
    // Only A to Z match in any case, as the daemon compares.
    expect(mentions("@émile", [["emile", "Émile"]])).toEqual([]);
    expect(mentions("@ÉMILE", [["emile", "Émile"]])).toEqual(["emile"]);
    expect(mentions("@Émile and @bob", [["emile", "Émile"], ["bob", "Bob"]])).toEqual(["emile", "bob"]);
  });

  it("a task key ends where the daemon ends it", () => {
    expect(taskKeys("SAN-15 done, SAN-16 SAN-15, (WEB2-7)")).toEqual(["SAN-15", "SAN-16", "WEB2-7"]);
    expect(taskKeys("SAN-15é éSAN-15 SAN-15\u0301 SAN-15_b san-15")).toEqual([]);
  });

  it("the line under the composer", () => {
    const none = () => undefined;
    const fine = () => null;
    expect(wakeLine("@Noa re-run it once @Bob pushes", [], team, none, fine)).toEqual({ text: "Wakes Bob, Noa", hint: null });
    // The owner of a task it names wakes too.
    expect(wakeLine("Is SAN-15 done?", [], team, (k) => (k === "SAN-15" ? "dieter" : undefined), fine)).toEqual({ text: "Wakes Dieter", hint: null });
    expect(wakeLine("Looks good", [], team, none, fine)).toEqual({ text: "Wakes nobody", hint: "Without an @mention, a message goes to whom you last talked with." });
    // A teammate at its limit or paused is named, not woken.
    const states = (id: string) => (id === "bob" ? "limit" : id === "dieter" ? "paused" : null);
    expect(wakeLine("@Bob @Noa @Dieter ship it", [], team, none, states)).toEqual({ text: "Wakes Noa · Bob is at its daily limit · Dieter is paused", hint: null });
    // By id, for their marks beside the names.
    expect(wakeTargets("@Bob @Noa @Dieter ship it", [], team, none, states)).toEqual({ woken: ["noa"], held: ["Bob is at its daily limit", "Dieter is paused"] });
    expect(wakeTargets("Looks good", [], team, none, fine)).toEqual({ woken: [], held: [] });
    expect(wakeLine("ship it", ["bob"], team, none, states)).toEqual({ text: "Wakes nobody · Bob is at its daily limit", hint: null });
  });
});

describe("a message that names nobody (X145)", () => {
  const none = () => undefined;
  const fine = () => null;

  it("wakes whom the user last talked with", () => {
    expect(wakeLine("And does it filter by owner?", [], team, none, fine, ["bob"])).toEqual({ text: "Wakes Bob", hint: null });
    expect(wakeLine("And now?", [], team, none, () => "limit", ["bob"])).toEqual({ text: "Wakes nobody · Bob is at its daily limit", hint: null });
  });

  it("is for nobody here when it is empty or names a teammate outside the channel", () => {
    const outside: [string, string][] = [["ada", "Ada"]];
    expect(followUps("And now?", false, ["bob"], outside)).toEqual(["bob"]);
    expect(followUps("@Ada please deploy this", false, ["bob"], outside)).toEqual([]);
    expect(followUps("  ", false, ["bob"], outside)).toEqual([]);
    expect(followUps("", true, ["bob"], outside)).toEqual(["bob"]);
    // A host from before X145's follow-ups.
    expect(followUps("And now?", false, undefined, outside)).toEqual([]);
  });

  it("a name comes first", () => {
    expect(wakeTargets("@Noa test it", [], team, none, fine, ["bob"])).toEqual({ woken: ["noa"], held: [] });
    // Noa is named but cannot wake: the message is still Noa's, not Bob's.
    expect(wakeTargets("@Noa test it", [], team, none, (id) => (id === "noa" ? "paused" : null), ["bob"])).toEqual({ woken: [], held: ["Noa is paused"] });
  });
});

describe("who a task key wakes (X145)", () => {
  it("the teammate whose session works on it, else the one that made it", () => {
    const made = [{ id: "linear:acme SAN-14", title: "Render tables", owner: "bob" }, { id: "linear:acme SAN-17", title: "Page layout", owner: "bob" }];
    const rows = [
      { id: "linear:acme SAN-14", key: "SAN-14", title: "", state: "claimed" as const, owner: "noa", session: "s1" },
      // Its session is archived: the one that made it is asked again.
      { id: "linear:acme SAN-17", key: "SAN-17", title: "", state: "ready" as const, owner: "noa" },
    ];
    expect(["SAN-14", "SAN-17", "SAN-99"].map((key) => taskOwner(key, rows, made))).toEqual(["noa", "bob", undefined]);
    expect(wakeLine("SAN-17 can start", [], [["bob", "Bob"]], (key) => taskOwner(key, rows, made), () => null).text).toBe("Wakes Bob");
  });
});
