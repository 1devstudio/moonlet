// What the menu beside the PR button lists (X140). Pure, so it is
// unit-tested.

import type { SessionPr } from "./protocol";
import type { StackView } from "./prStack";

export interface PrMenuView {
  /** The GitHub stack of the session's PR, as X11 lists it. */
  stack: StackView | null;
  /** The session's PR when it is in no stack, listed first on its own. */
  current: SessionPr | null;
  /** The session's other PRs, newest first: "Earlier in this session". */
  earlier: SessionPr[];
}

/** The menu of a session whose PR is number `current`, from its GitHub
 *  stack and its linked PRs (`gh.session_prs`). The PRs of the stack are
 *  listed by the stack, so they are not among the earlier ones. */
export function prMenu(stack: StackView | null, linked: SessionPr[], current: number | null | undefined): PrMenuView {
  const inStack = new Set(stack?.rows.map((p) => p.number));
  const rest = linked.filter((p) => !inStack.has(p.number)).sort((a, b) => b.number - a.number);
  const own = stack ? null : (rest.find((p) => p.number === current) ?? null);
  return { stack, current: own, earlier: rest.filter((p) => p !== own) };
}
