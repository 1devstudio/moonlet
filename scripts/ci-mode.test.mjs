// Runs the "Pick the mode" step of .github/workflows/test.yml as it is written
// there, with a stand-in for `gh`.
import assert from "node:assert/strict";
import { execFileSync } from "node:child_process";
import { chmodSync, mkdtempSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { test } from "node:test";

function modeStep() {
  const lines = readFileSync(new URL("../.github/workflows/test.yml", import.meta.url), "utf8").split("\n");
  const step = lines.findIndex((line) => line.trim() === "- name: Pick the mode");
  const run = lines.findIndex((line, i) => i > step && line.trim() === "run: |");
  const indent = lines[run].indexOf("run:") + 2;
  const body = [];
  for (const line of lines.slice(run + 1)) {
    if (line.trim() && line.search(/\S/) < indent) break;
    body.push(line.slice(indent));
  }
  return body.join("\n");
}

// `pull` is what `gh api .../pulls/<number>` prints (the base, then a label per
// line), `above` the number of open pull requests based on the head branch.
function pickMode({ pull, above, headRepo = "1devstudio/moonlet", headRef = "ci/stack-fewer-macs" }) {
  const dir = mkdtempSync(join(tmpdir(), "ci-mode-"));
  try {
    const stub = (name, body) => {
      writeFileSync(join(dir, name), `#!/bin/sh\n${body}\n`);
      chmodSync(join(dir, name), 0o755);
    };
    stub("gh", 'case "$*" in *"pulls/963 "*) printf "%s\\n" "$PULL" ;; *) echo "$ABOVE" ;; esac');
    stub("sleep", "exit 0");
    writeFileSync(join(dir, "output"), "");
    execFileSync("bash", ["-e", "-c", modeStep()], {
      env: {
        PATH: `${dir}:${process.env.PATH}`,
        GITHUB_OUTPUT: join(dir, "output"),
        GITHUB_STEP_SUMMARY: join(dir, "summary"),
        EVENT: "pull_request",
        ACTION: "synchronize",
        NUMBER: "963",
        REPO: "1devstudio/moonlet",
        HEAD_REPO: headRepo,
        HEAD_REF: headRef,
        PULL: pull,
        ABOVE: String(above),
      },
      stdio: "ignore",
    });
    return readFileSync(join(dir, "output"), "utf8").trim();
  } finally {
    rmSync(dir, { recursive: true, force: true });
  }
}

// A fork's branch is not a branch here: pull requests into `main` of this
// repository are not stacked on a fork's `main`.
test("a pull request from a fork runs every job", () => {
  const mode = pickMode({ pull: "ci/lower", above: 3, headRepo: "someone/moonlet", headRef: "main" });
  assert.equal(mode, "mode=full");
});

// "main" is what `gh api` prints for a real pull request into main.
test("a pull request into main runs every job", () => {
  assert.equal(pickMode({ pull: "main", above: 1 }), "mode=full");
});

test("the top of a stack runs every job", () => {
  assert.equal(pickMode({ pull: "ci/lower", above: 0 }), "mode=full");
});

test("a lower pull request of a stack runs the Linux jobs only", () => {
  assert.equal(pickMode({ pull: "ci/lower\nnot-full-ci", above: 1 }), "mode=lite");
});

test("the full-ci label runs every job", () => {
  assert.equal(pickMode({ pull: "ci/lower\nbug\nfull-ci", above: 1 }), "mode=full");
});
