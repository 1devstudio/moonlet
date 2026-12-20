import { describe, expect, it } from "vitest";
import { heavyHostChoices, heavyHostLabel, runOnChoices } from "./heavyHost";

// worker.settings as the session's host answers it: itself first (X89).
const settings = [
  { worker: "w-book", name: "Alex's MacBook Pro", heavy: true, slots: 2 },
  { worker: "w-mini", name: "studio-mini", heavy: true, slots: 2 },
  { worker: "w-air", name: "Alex's MacBook Air", heavy: false, slots: 2 },
  { worker: "w-dev", name: "devbox", heavy: true, slots: 4 },
];

describe("heavyHostChoices (X144)", () => {
  it("lists the hosts that take the project's commands, the session's host first", () => {
    expect(heavyHostChoices(settings, "Alex's MacBook Pro")).toEqual([
      { value: null, label: "Any free host" },
      { value: "this", label: "Alex's MacBook Pro" },
      { value: "w-mini", label: "studio-mini" },
      { value: "w-dev", label: "devbox" },
    ]);
  });

  it("leaves out the session's host by its place in the list, whatever the app calls it", () => {
    expect(heavyHostChoices(settings, "This Mac")).toEqual([
      { value: null, label: "Any free host" },
      { value: "this", label: "This Mac" },
      { value: "w-mini", label: "studio-mini" },
      { value: "w-dev", label: "devbox" },
    ]);
  });

  it("offers the session's own host alone when its host knows no worker settings", () => {
    expect(heavyHostChoices(null, "studio-mini")).toEqual([
      { value: null, label: "Any free host" },
      { value: "this", label: "studio-mini" },
    ]);
  });
});

describe("heavyHostLabel (X144)", () => {
  const choices = heavyHostChoices(settings, "Alex's MacBook Pro");
  it("names the chosen host", () => {
    expect(heavyHostLabel(undefined, choices)).toBe("any free host");
    expect(heavyHostLabel("this", choices)).toBe("Alex's MacBook Pro");
    expect(heavyHostLabel("w-dev", choices)).toBe("devbox");
  });

  it("keeps a host chosen before that no longer takes heavy commands, saying so", () => {
    expect(heavyHostLabel("w-air", choices)).toBe("w-air (does not take heavy commands now)");
  });
});

describe("runOnChoices (X144)", () => {
  it("offers a waiting job the other hosts only", () => {
    expect(runOnChoices(heavyHostChoices(settings, "This Mac"))).toEqual([
      { value: "w-mini", label: "studio-mini" },
      { value: "w-dev", label: "devbox" },
    ]);
  });

  it("offers nothing on a host no other one helps", () => {
    expect(runOnChoices(heavyHostChoices(null, "studio-mini"))).toEqual([]);
  });
});
