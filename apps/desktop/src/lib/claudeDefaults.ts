// What a new Claude session starts with (X122): the model, effort and
// permission mode kept in the account, the same on every Mac and the phone.
// Pure helpers for Settings › Agents and the new-session forms.

import { DEFAULT_MODE, effortAfter, resolveMode } from "./agents";
import type { ClaudeDefaults, ClaudeModel } from "./protocol";

export interface StartWith {
  model: string;
  effort: string;
  mode: string;
}

/** What a form starts with while the account has nothing set. */
export const BUILT_IN_DEFAULTS: StartWith = { model: "sonnet", effort: "high", mode: DEFAULT_MODE };

/** What a new-session form starts with: the account's value for each, else
 * the built-in one. `ownMode` is the mode the desktop app kept before X122:
 * it stands in while the account has none, and on a daemon from before
 * (`account` null). */
export function startWith(account: ClaudeDefaults | null | undefined, ownMode?: unknown): StartWith {
  return {
    model: account?.model || BUILT_IN_DEFAULTS.model,
    effort: account?.effort || BUILT_IN_DEFAULTS.effort,
    mode: resolveMode(account?.mode ?? ownMode),
  };
}

/** The mode the app kept before X122, when it should become the account's:
 * the account has none, and the app's is not what that already means. */
export function modeToHandOver(account: ClaudeDefaults, ownMode: unknown): string | null {
  if (account.mode) return null;
  const own = resolveMode(ownMode);
  return own === DEFAULT_MODE ? null : own;
}

/** The agent, model and effort of the desktop's New session. */
export interface AgentChoice {
  agent: string;
  model: string | null;
  effort: string | null;
}

/** What New session opens with for a project: its remembered agent, with
 * the defaults when that is Claude, and what it remembered for another. */
export function startChoice(remembered: Partial<AgentChoice> | null, d: StartWith): AgentChoice {
  const agent = remembered?.agent ?? "claude";
  if (agent === "claude") return { agent, model: d.model, effort: d.effort };
  if (agent === "none") return { agent, model: null, effort: null };
  return { agent, model: remembered?.model ?? null, effort: remembered?.effort ?? null };
}

/** The choice once `agent` is picked in New session's menu: Claude, picked
 * from another agent, starts from the defaults; Codex keeps the effort the
 * form had, else High; a project's own agent has neither. */
export function withAgent(choice: AgentChoice, agent: string, d: StartWith): AgentChoice {
  if (agent === "claude") return choice.agent === "claude" ? choice : { agent, model: d.model, effort: d.effort };
  return { agent, model: null, effort: agent === "codex" ? (choice.effort ?? "high") : null };
}

/** A form's model, effort and mode: what the user picked in it, else the
 * defaults, with an effort `models` say the model offers (X105); none for a
 * model without efforts. */
export function formValues(d: StartWith, picked: Partial<StartWith>, models: ClaudeModel[] | undefined | null): { model: string; effort: string | null; mode: string } {
  const model = picked.model ?? d.model;
  const effort = picked.effort ?? d.effort;
  return { model, effort: models?.length ? effortAfter(models, model, effort) : effort, mode: picked.mode ?? d.mode };
}
