import { describe, expect, it } from "vitest";
import { editLabel, editLabelEverywhere, editableLabels, freeColor, labelChoices, labelsInUse, labelsMenuPlan, newLabel, rowChange, rowLabels, toggleLabel, withLabels } from "./labels";
import type { Session, SessionLabel } from "./protocol";

const release: SessionLabel = { name: "Release 0.3", color: "blue" };
const staff: SessionLabel = { name: "Staff manager", color: "clay" };
const spike: SessionLabel = { name: "Spike", color: "sand" };
const docs: SessionLabel = { name: "Docs", color: "violet" };
const session = (id: string, labels?: SessionLabel[]) => ({ id, labels }) as Session;

describe("a session row's labels (X130)", () => {
  it("shows nothing for a session without labels", () => {
    expect(rowLabels(undefined)).toBeNull();
    expect(rowLabels([])).toBeNull();
  });

  it("shows one label as a chip", () => {
    expect(rowLabels([release])).toEqual({ chip: release, dots: [], title: "Release 0.3" });
  });

  it("shows the first as a chip and the others as dots, and names them all in the tooltip", () => {
    expect(rowLabels([staff, release])).toEqual({ chip: staff, dots: ["blue"], title: "Staff manager, Release 0.3" });
  });

  it("shows three dots at most", () => {
    const five = [staff, release, spike, docs, { name: "Later", color: "grey" as const }];
    expect(rowLabels(five)).toEqual({ chip: staff, dots: ["blue", "sand", "violet"], title: "Staff manager, Release 0.3, Spike, Docs, Later" });
  });
});

describe("the labels in use (X130)", () => {
  it("lists each label once by name, whatever its case, in the colour first seen", () => {
    const sessions = [session("s1", [release, spike]), session("s2"), session("s3", [{ name: "spike", color: "grey" }, docs])];
    expect(labelsInUse(sessions)).toEqual([docs, release, spike]);
  });

  it("ticks the ones the session carries", () => {
    expect(labelChoices(session("s1", [spike]), [docs, release, spike])).toEqual([
      { ...docs, on: false },
      { ...release, on: false },
      { ...spike, on: true },
    ]);
  });

  it("offers the first colour no label uses, else the first", () => {
    expect(freeColor([])).toBe("clay");
    expect(freeColor([staff, release])).toBe("violet");
    expect(freeColor([staff, release, docs, spike, { name: "Later", color: "grey" }])).toBe("clay");
  });
});

describe("changing a session's labels (X130)", () => {
  it("adds a picked label after the others, and removes a ticked one", () => {
    expect(toggleLabel([release], spike)).toEqual([release, spike]);
    expect(toggleLabel([release, spike], { name: "RELEASE 0.3", color: "grey" })).toEqual([spike]);
    expect(toggleLabel(undefined, docs)).toEqual([docs]);
  });

  it("makes a new label from a name and a colour", () => {
    expect(newLabel([release], [release], " Spike ", "sand")).toEqual([release, spike]);
  });

  it("makes none without a name", () => {
    expect(newLabel([release], [release], "  ", "sand")).toBeNull();
  });

  it("puts on the label already in use under that name, in its colour", () => {
    expect(newLabel([], [release, spike], "spike", "grey")).toEqual([spike]);
    expect(newLabel([spike], [release, spike], "SPIKE", "grey")).toEqual([spike]);
  });
});

describe("Edit labels (X130)", () => {
  const sessions = [session("s1", [release, spike]), session("s2", [docs]), session("s3", [spike, staff]), session("s4")];

  it("renames a label on every session that carries it", () => {
    expect(editLabel(sessions, "spike", { name: "Research" })).toEqual([
      { id: "s1", labels: [release, { name: "Research", color: "sand" }] },
      { id: "s3", labels: [{ name: "Research", color: "sand" }, staff] },
    ]);
  });

  it("recolours it", () => {
    expect(editLabel(sessions, "Docs", { color: "grey" })).toEqual([{ id: "s2", labels: [{ name: "Docs", color: "grey" }] }]);
  });

  it("deletes it", () => {
    expect(editLabel(sessions, "Spike", null)).toEqual([
      { id: "s1", labels: [release] },
      { id: "s3", labels: [staff] },
    ]);
  });

  it("merges it into the label it is renamed to, in that label's colour", () => {
    expect(editLabel(sessions, "Spike", { name: "release 0.3" })).toEqual([
      { id: "s1", labels: [release] },
      { id: "s3", labels: [release, staff] },
    ]);
  });

  it("changes nothing for an empty name", () => {
    expect(editLabel(sessions, "Spike", { name: " " })).toEqual([]);
  });
});

describe("Edit labels across hosts (X130)", () => {
  const copy = (id: string, labels: SessionLabel[]) => ({ id, labels, owner: { worker: "w2", name: "Studio" } }) as Session;
  const hosts = { local: [session("a", [spike]), copy("c", [spike])], studio: [session("b", [docs, spike])] };

  it("renames a label on every host's own sessions, and leaves a copy to its owner", () => {
    expect(editLabelEverywhere(hosts, "Spike", { name: "Research" })).toEqual([
      { host: "local", id: "a", labels: [{ name: "Research", color: "sand" }] },
      { host: "studio", id: "b", labels: [docs, { name: "Research", color: "sand" }] },
    ]);
  });

  it("merges into a label another host carries, in that label's name and colour", () => {
    expect(editLabelEverywhere(hosts, "Spike", { name: "docs" })).toEqual([
      { host: "local", id: "a", labels: [docs] },
      { host: "studio", id: "b", labels: [docs] },
    ]);
  });

  it("lists for editing only the labels a session of one's own carries", () => {
    expect(editableLabels({ local: [session("a", [spike]), copy("c", [release])], studio: [session("b", [docs])] })).toEqual([docs, spike]);
  });

  it("shows a change on the sessions before the daemons confirm it", () => {
    const next = withLabels(hosts, [{ host: "studio", id: "b", labels: [docs] }]);
    expect(next.studio).toEqual([session("b", [docs])]);
    expect(next.local).toBe(hosts.local);
  });
});

describe("a row of Edit labels (X130)", () => {
  it("saves a typed name and a picked colour as one change", () => {
    expect(rowChange(spike, " Research ", "blue")).toEqual({ name: "Research", color: "blue" });
    expect(rowChange(spike, "Spike", "blue")).toEqual({ color: "blue" });
    expect(rowChange(spike, " Research ")).toEqual({ name: "Research" });
  });

  it("saves nothing for an unchanged or an emptied name", () => {
    expect(rowChange(spike, "Spike")).toBeNull();
    expect(rowChange(spike, "  ")).toBeNull();
    expect(rowChange(spike, "  ", "sand")).toBeNull();
  });
});

describe("the Labels menu (X130)", () => {
  it("lists the labels in use above a divider, and lets them be edited", () => {
    expect(labelsMenuPlan(session("a", [spike]), [docs, spike])).toEqual({
      choices: [{ ...docs, on: false }, { ...spike, on: true }],
      divider: true,
      editDisabled: undefined,
    });
  });

  it("has no divider and no editing while no session has a label", () => {
    expect(labelsMenuPlan(session("a"), [])).toEqual({ choices: [], divider: false, editDisabled: "No labels yet" });
  });
});
