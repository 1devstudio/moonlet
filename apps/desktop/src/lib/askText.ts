import type { PermissionAsk } from "./protocol";

/** What `ask` wants to run, whole: its `summary` is one line of a command, cut at 200 characters, and nobody should allow what they cannot see. */
export function askText(ask: Pick<PermissionAsk, "summary" | "input">): string {
  const input = ask.input as { command?: unknown; cmd?: unknown } | null;
  const command = input?.command ?? input?.cmd;
  return typeof command === "string" ? command : ask.summary;
}
