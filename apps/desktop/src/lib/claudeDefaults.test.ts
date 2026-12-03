import { describe, expect, it } from "vitest";
import { formValues, modeToHandOver, startChoice, startWith, withAgent } from "./claudeDefaults";
import type { ClaudeModel } from "./protocol";

const models: ClaudeModel[] = [
  { value: "opus", label: "Opus", description: "", resolved: "claude-opus-4-8", efforts: ["low", "medium", "high", "xhigh", "max"] },
  { value: "sonnet", label: "Sonnet", description: "", resolved: "claude-sonnet-4-6", efforts: ["low", "medium", "high"] },
  { value: "haiku", label: "Haiku", description: "", resolved: "claude-haiku-4-5", efforts: [] },
];

describe("what a new Claude session starts with (X122)", () => {
  it("starts from the account's defaults, and the built-in ones for what was never set", () => {
    expect(startWith({ model: "opus", effort: "xhigh", mode: "auto" })).toEqual({ model: "opus", effort: "xhigh", mode: "auto" });
    expect(startWith({})).toEqual({ model: "sonnet", effort: "high", mode: "manual" });
    expect(startWith({ effort: "low" })).toEqual({ model: "sonnet", effort: "low", mode: "manual" });
    // Not one of the four modes: never handed to claude.
    expect(startWith({ mode: "bypassPermissions" }).mode).toBe("manual");
  });

  it("goes on with the app's own mode on a daemon from before", () => {
    expect(startWith(null, "plan")).toEqual({ model: "sonnet", effort: "high", mode: "plan" });
    expect(startWith(undefined, "plan").mode).toBe("plan");
    // The account's mode, once set, is the one.
    expect(startWith({ mode: "auto" }, "plan").mode).toBe("auto");
  });

  it("hands the app's own mode to an account without one", () => {
    expect(modeToHandOver({}, "acceptEdits")).toBe("acceptEdits");
    expect(modeToHandOver({ model: "opus" }, "plan")).toBe("plan");
    // Manual is what an account without a mode means already.
    expect(modeToHandOver({}, "manual")).toBeNull();
    expect(modeToHandOver({}, undefined)).toBeNull();
    expect(modeToHandOver({}, "bypassPermissions")).toBeNull();
    // The account has one: it stays.
    expect(modeToHandOver({ mode: "manual" }, "plan")).toBeNull();
  });

  it("starts Claude from the defaults whatever the project remembered", () => {
    const d = { model: "opus", effort: "xhigh", mode: "auto" };
    expect(startChoice(null, d)).toEqual({ agent: "claude", model: "opus", effort: "xhigh" });
    expect(startChoice({ agent: "claude", model: "haiku", effort: "low" }, d)).toEqual({ agent: "claude", model: "opus", effort: "xhigh" });
  });

  it("keeps another agent's remembered model and effort", () => {
    const d = { model: "opus", effort: "xhigh", mode: "auto" };
    expect(startChoice({ agent: "codex", model: null, effort: "medium" }, d)).toEqual({ agent: "codex", model: null, effort: "medium" });
    expect(startChoice({ agent: "none", model: null, effort: null }, d)).toEqual({ agent: "none", model: null, effort: null });
    expect(startChoice({ agent: "aider" }, d)).toEqual({ agent: "aider", model: null, effort: null });
  });

  it("takes the defaults when the form goes back to Claude", () => {
    const d = { model: "opus", effort: "xhigh", mode: "auto" };
    expect(withAgent({ agent: "codex", model: null, effort: "low" }, "claude", d)).toEqual({ agent: "claude", model: "opus", effort: "xhigh" });
    expect(withAgent({ agent: "none", model: null, effort: null }, "claude", d)).toEqual({ agent: "claude", model: "opus", effort: "xhigh" });
    // Claude picked again while on Claude: what the form has stays.
    expect(withAgent({ agent: "claude", model: "haiku", effort: "low" }, "claude", d)).toEqual({ agent: "claude", model: "haiku", effort: "low" });
    // Codex keeps the form's effort, else High; a project's own agent has none.
    expect(withAgent({ agent: "claude", model: "opus", effort: "max" }, "codex", d)).toEqual({ agent: "codex", model: null, effort: "max" });
    expect(withAgent({ agent: "none", model: null, effort: null }, "codex", d)).toEqual({ agent: "codex", model: null, effort: "high" });
    expect(withAgent({ agent: "claude", model: "opus", effort: "max" }, "aider", d)).toEqual({ agent: "aider", model: null, effort: null });
  });

  it("follows the defaults until the user picks", () => {
    const d = { model: "opus", effort: "xhigh", mode: "auto" };
    expect(formValues(d, {}, models)).toEqual({ model: "opus", effort: "xhigh", mode: "auto" });
    // The defaults changed on a Mac while the form was open, nothing picked.
    expect(formValues({ model: "sonnet", effort: "low", mode: "plan" }, {}, models)).toEqual({ model: "sonnet", effort: "low", mode: "plan" });
    // A pick stays, and the rest still follows.
    expect(formValues(d, { mode: "manual" }, models)).toEqual({ model: "opus", effort: "xhigh", mode: "manual" });
    expect(formValues(d, { effort: "low" }, models)).toEqual({ model: "opus", effort: "low", mode: "auto" });
  });

  it("gives a model the effort it offers", () => {
    const d = { model: "opus", effort: "xhigh", mode: "auto" };
    // Sonnet has no Extra high here: High. Haiku has no efforts.
    expect(formValues(d, { model: "sonnet" }, models).effort).toBe("high");
    expect(formValues(d, { model: "haiku" }, models).effort).toBeNull();
    // The host has not said which models it offers yet: as set.
    expect(formValues(d, { model: "sonnet" }, []).effort).toBe("xhigh");
  });
});
