import { describe, expect, it } from "vitest";
import { linkInput, refusalText, prMenu } from "./prMenu";
import { stackView } from "./prStack";
import type { PrStack, SessionPr, StackPr } from "./protocol";

const linked = (number: number, state = "open", how: SessionPr["how"] = "created"): SessionPr => ({
  number,
  url: `https://github.com/acme/shop/pull/${number}`,
  state,
  title: `PR ${number}`,
  checks: [],
  review_decision: null,
  how,
});
const inStack = (number: number, state = "open"): StackPr => ({ number, title: `PR ${number}`, url: `https://github.com/acme/shop/pull/${number}`, state, draft: false, branch: `b${number}` });

describe("the menu beside the PR button (X140)", () => {
  it("lists a session's PRs newest first, the current one on its own and the rest as earlier ones", () => {
    // #12 merged, then a follow-up #13 on another branch, which is current.
    const m = prMenu(null, [linked(12, "merged"), linked(13)], 13);
    expect(m.stack).toBeNull();
    expect(m.current?.number).toBe(13);
    expect(m.earlier.map((p) => p.number)).toEqual([12]);
  });

  it("keeps the stack's place and lists the session's PRs that are not in it as earlier ones", () => {
    const stack: PrStack = { number: 5, base: "main", position: 2, size: 2, prs: [inStack(21), inStack(22)] };
    const m = prMenu(stackView(stack, 22), [linked(9, "merged"), linked(21), linked(22), linked(14, "merged")], 22);
    expect(m.stack?.rows.map((p) => p.number)).toEqual([22, 21]);
    expect(m.current).toBeNull();
    expect(m.earlier.map((p) => p.number)).toEqual([14, 9]);
  });

  it("has no earlier ones, so the menu is as it was, while the session has one PR", () => {
    const m = prMenu(null, [linked(12)], 12);
    expect(m.current?.number).toBe(12);
    expect(m.earlier).toEqual([]);
  });

  it("shows the list while the current PR is not in it yet, such as one found by the lookup", () => {
    const m = prMenu(null, [linked(7, "merged")], 8);
    expect(m.current).toBeNull();
    expect(m.earlier.map((p) => p.number)).toEqual([7]);
  });
});

describe("linkInput", () => {
  it("trims what the user typed and says nothing to link for an empty field", () => {
    expect(linkInput("  #13 ")).toBe("#13");
    expect(linkInput("https://github.com/acme/web/pull/13")).toBe("https://github.com/acme/web/pull/13");
    expect(linkInput("   ")).toBeNull();
    expect(linkInput("")).toBeNull();
  });
});

describe("refusalText", () => {
  it("shows the daemon's message without its error code", () => {
    expect(refusalText(new Error("failed: Not a pull request of this repository"))).toBe("Not a pull request of this repository");
    expect(refusalText({ message: "internal: gh is not installed" })).toBe("gh is not installed");
    expect(refusalText("plain text")).toBe("plain text");
  });
});
