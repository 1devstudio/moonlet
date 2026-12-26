import type { PermissionAsk } from "./protocol";

/** What `ask` wants to run, whole: its `summary` is one line of a command, cut at 200 characters, and nobody should allow what they cannot see. */
export function askText(ask: Pick<PermissionAsk, "summary" | "input">): string {
  const input = ask.input as { command?: unknown; cmd?: unknown } | null;
  const command = input?.command ?? input?.cmd;
  return typeof command === "string" ? command : ask.summary;
}

/** Tools whose line, or diff, says all they were called with. */
const SAID = ["Bash", "Write", "Edit", "MultiEdit", "Read"];

/** The arguments `ask` shows below its line and diff: a connected tool's, whole. Null when nothing is left to say. */
export function askInput(ask: Pick<PermissionAsk, "tool" | "input" | "diff">): string | null {
  if (ask.diff || SAID.includes(ask.tool) || !ask.input) return null;
  const all = JSON.stringify(ask.input, null, 2);
  return all === "{}" ? null : all;
}

/** `ask`'s line where nothing else names its tool: the tool when its arguments follow, else what it wants to run. */
export const askLine = (ask: PermissionAsk) => (askInput(ask) ? ask.tool : askText(ask) || ask.tool);
