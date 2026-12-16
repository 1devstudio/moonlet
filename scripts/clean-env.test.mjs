// clean-env.sh: what a command started from a moonlet session still gets.
import assert from "node:assert/strict";
import { execFileSync } from "node:child_process";
import { test } from "node:test";
import { fileURLToPath } from "node:url";

const script = fileURLToPath(new URL("./clean-env.sh", import.meta.url));

test("a command gets neither the session's daemon nor its Claude profile, and keeps the rest", () => {
  const env = { PATH: process.env.PATH, MOONLET_SOCK: "/tmp/real.sock", JAUNT_HOME: "/tmp/jaunt", CLAUDE_CONFIG_DIR: "/Users/jane/.claude-work", EDITOR: "vim" };
  const names = execFileSync(script, ["env"], { env, encoding: "utf8" }).split("\n").map((l) => l.split("=")[0]);
  assert.deepEqual(names.filter((n) => ["MOONLET_SOCK", "JAUNT_HOME", "CLAUDE_CONFIG_DIR", "EDITOR"].includes(n)), ["EDITOR"]);
});
