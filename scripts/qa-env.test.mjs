// scripts/qa-env/qa-env.sh: its isolation guard, its port refusal and its
// teardown. Each test gets a fake HOME, so the real ~/.moonlet is never near.
import { test } from "node:test";
import assert from "node:assert/strict";
import { spawn, spawnSync } from "node:child_process";
import fs from "node:fs";
import http from "node:http";
import net from "node:net";
import os from "node:os";
import path from "node:path";
import { fileURLToPath } from "node:url";

const SCRIPT = fileURLToPath(new URL("./qa-env/qa-env.sh", import.meta.url));
const STUBTEST = fileURLToPath(new URL("./qa-env/desktop/stubtest.mjs", import.meta.url));
const REPO = fileURLToPath(new URL("..", import.meta.url));

// A test's own folder, with a fake HOME holding a .moonlet. After the test,
// passed or failed, every run folder made under it is taken down and the
// folder removed. That down runs with another HOME, so the guard does not
// refuse a run a broken guard let into the fake ~/.moonlet.
function scratch(t) {
  const dir = fs.realpathSync(fs.mkdtempSync(path.join(os.tmpdir(), "qa-env-test-")));
  const home = path.join(dir, "home");
  fs.mkdirSync(path.join(home, ".moonlet"), { recursive: true });
  t.after(() => {
    const roots = fs.readdirSync(dir, { recursive: true }).filter((f) => path.basename(f) === ".qa-env").map((f) => path.dirname(path.join(dir, f)));
    for (const root of roots) qa(path.join(dir, "cleanup-home"), ["down", "--root", root]);
    fs.rmSync(dir, { recursive: true, force: true });
  });
  return { dir, home };
}

const qaEnv = (home) => ({ PATH: process.env.PATH, HOME: home, USER: os.userInfo().username, TMPDIR: os.tmpdir() });

function qa(home, args, extra = {}) {
  const r = spawnSync("bash", [SCRIPT, ...args], { env: { ...qaEnv(home), ...extra }, encoding: "utf8", timeout: 60_000 });
  return { code: r.status, out: r.stdout + r.stderr };
}

async function freePort() {
  const s = net.createServer().listen(0, "127.0.0.1");
  await new Promise((r) => s.once("listening", r));
  const { port } = s.address();
  await new Promise((r) => s.close(r));
  return port;
}

// Whether cond() holds within `tries` checks, `everyMs` apart: a wait for a condition, never for a fixed time.
async function waitUntil(cond, { tries = 100, everyMs = 50 } = {}) {
  for (let i = 0; i < tries; i++) {
    if (await cond()) return true;
    await new Promise((r) => setTimeout(r, everyMs));
  }
  return Boolean(await cond());
}

// Listens on the port as soon as whoever had it lets go, for 10 s at most.
async function bindWhenFree(server, port) {
  let error;
  const bound = await waitUntil(() => new Promise((res) => {
    server.once("error", (e) => { error = e; res(false); });
    server.listen(port, "127.0.0.1", () => { server.removeAllListeners("error"); res(true); });
  }), { tries: 100, everyMs: 100 });
  assert.ok(bound, `the listener did not give up port ${port}: ${error?.message}`);
}

async function answers(port) {
  try {
    return (await fetch(`http://127.0.0.1:${port}/probe`)).status;
  } catch {
    return null;
  }
}

// A start time that is not a live process's: as when a pid has been used again.
const ANOTHER_START = "Mon Jan  1 00:00:00 2001";

// Even a run a broken guard lets through stays off the default ports.
const anyPort = (port) => ["--listener-port", String(port)];

const up = (root, port) => ["up", "--root", root, "--no-build", "--no-daemon", "--listener-port", String(port), "--node", process.execPath];

// A small git checkout to give with --worktree, with nothing built.
function checkout(dir, home, name = "checkout") {
  const wt = path.join(dir, name);
  fs.mkdirSync(wt);
  fs.writeFileSync(path.join(wt, ".gitignore"), "/target\n");
  fs.writeFileSync(path.join(wt, "Cargo.lock"), "");
  const git = (...a) => spawnSync("git", ["-c", "user.name=QA", "-c", "user.email=qa@example.invalid", ...a], { cwd: wt, env: { HOME: home, PATH: "/usr/bin:/bin" } });
  git("init", "-q");
  git("add", ".");
  git("commit", "-q", "-m", "init");
  return wt;
}

// Fake pnpm and cargo beside a link to node, whose folder the builds have first
// on PATH. Each logs its call; the builds make the folders the real ones make, and
// `then` (sh) runs at the end of pnpm e2e:build.
function fakeTools(dir, then = "") {
  const tools = path.join(dir, "tools");
  fs.mkdirSync(tools);
  fs.symlinkSync(process.execPath, path.join(tools, "node"));
  const calls = path.join(dir, "calls");
  const tool = (name, body) => fs.writeFileSync(path.join(tools, name), `#!/bin/sh\necho "${name} $*" >> '${calls}'\n${body}\n`, { mode: 0o755 });
  tool("pnpm", `[ "$1" = e2e:build ] || exit 0\nmkdir -p target/e2e/debug && echo made > target/e2e/debug/app\n${then}`);
  // As cargo does: --target-dir, else CARGO_TARGET_DIR, else target beside the manifest.
  tool("cargo", `out=$CARGO_TARGET_DIR manifest=.
while [ $# -gt 0 ]; do case $1 in --manifest-path) manifest=$(dirname "$2") ;; --target-dir) out=$2 ;; esac; shift; done
out=\${out:-$manifest/target}
mkdir -p "$out/debug" "$out/release" && echo made > "$out/debug/moonletd" && echo made > "$out/release/qa-phone-bridge"`);
  return { node: path.join(tools, "node"), calls };
}

// An empty file where Playwright looks for WebKit under the browsers folder.
function fakeWebKit(browsers) {
  const r = spawnSync(process.execPath, ["-e", "console.log(require('playwright-core').webkit.executablePath())"], { cwd: REPO, env: { PLAYWRIGHT_BROWSERS_PATH: browsers }, encoding: "utf8" });
  const exe = r.stdout.trim();
  assert.ok(exe.startsWith(browsers + path.sep), r.stdout + r.stderr);
  fs.mkdirSync(path.dirname(exe), { recursive: true });
  fs.writeFileSync(exe, "");
}

// A checkout with fake builds: run(...) is qa-env.sh up on it, down(...) its teardown.
async function building(t, then) {
  const { dir, home } = scratch(t);
  const wt = checkout(dir, home);
  const { node, calls } = fakeTools(dir, then);
  fakeWebKit(path.join(home, "Library", "Caches", "ms-playwright"));
  const root = path.join(dir, "run");
  const args = ["up", "--root", root, "--worktree", wt, "--no-app", ...anyPort(await freePort()), "--node", node, "--min-free", "0"];
  return {
    dir, home, wt, root, calls, args,
    target: (...p) => path.join(wt, "target", ...p),
    up: (more = ["--no-daemon"], env) => qa(home, [...args, ...more], env),
    down: (...more) => qa(home, ["down", "--root", root, ...more]),
  };
}

test("up refuses a run folder inside ~/.moonlet and creates nothing", async (t) => {
  const { home } = scratch(t);
  const root = path.join(home, ".moonlet", "qa");
  const r = qa(home, ["up", "--root", root, "--no-build", "--no-daemon", ...anyPort(await freePort())]);
  assert.equal(r.code, 1);
  assert.match(r.out, /refusing .*: it is inside the real moonlet home/);
  assert.equal(fs.existsSync(root), false);
});

test("up refuses a run folder that reaches ~/.moonlet through a link", async (t) => {
  const { dir, home } = scratch(t);
  fs.symlinkSync(path.join(home, ".moonlet"), path.join(dir, "link"));
  const r = qa(home, ["up", "--root", path.join(dir, "link", "qa"), "--no-build", "--no-daemon", ...anyPort(await freePort())]);
  assert.equal(r.code, 1);
  assert.match(r.out, /it is inside the real moonlet home/);
  assert.deepEqual(fs.readdirSync(path.join(home, ".moonlet")), []);
});

test("up refuses a run folder that holds ~/.moonlet, such as HOME itself", async (t) => {
  const { home } = scratch(t);
  const r = qa(home, ["up", "--root", home, "--no-build", "--no-daemon", ...anyPort(await freePort())]);
  assert.equal(r.code, 1);
  assert.match(r.out, /it holds the real moonlet home/);
});

test("up refuses a run folder inside the calling session's MOONLET_HOME", async (t) => {
  const { dir, home } = scratch(t);
  const session = path.join(dir, "session-home");
  fs.mkdirSync(session);
  const r = qa(home, ["up", "--root", path.join(session, "qa"), "--no-build", "--no-daemon", ...anyPort(await freePort())], { MOONLET_HOME: session });
  assert.equal(r.code, 1);
  assert.match(r.out, /it is inside the real moonlet home/);
});

test("up refuses to start when a port it needs is busy", async (t) => {
  const { dir, home } = scratch(t);
  const busy = net.createServer().listen(0, "127.0.0.1");
  await new Promise((r) => busy.once("listening", r));
  const port = busy.address().port;
  try {
    const root = path.join(dir, "run");
    const r = qa(home, up(root, port));
    assert.equal(r.code, 1);
    assert.match(r.out, new RegExp(`refusing to start: port\\(s\\) ${port} busy`));
    assert.equal(fs.existsSync(root), false);
  } finally {
    busy.close();
  }
});

test("down stops what up started, twice without harm, and keeps the run folder until --purge", async (t) => {
  const { dir, home } = scratch(t);
  const root = path.join(dir, "run");
  const port = await freePort();
  const started = qa(home, up(root, port));
  assert.equal(started.code, 0, started.out);
  assert.equal(await answers(port), 204);

  const first = qa(home, ["down", "--root", root]);
  assert.equal(first.code, 0, first.out);
  assert.match(first.out, /listener: stopped \d+/);
  assert.match(first.out, /ports free/);
  assert.equal(await answers(port), null);
  assert.equal(fs.existsSync(root), true);

  const second = qa(home, ["down", "--root", root]);
  assert.equal(second.code, 0, second.out);
  assert.doesNotMatch(second.out, /stopped/);
  assert.match(second.out, /ports free/);

  const purge = qa(home, ["down", "--root", root, "--purge"]);
  assert.equal(purge.code, 0, purge.out);
  assert.equal(fs.existsSync(root), false);
  const again = qa(home, ["down", "--root", root, "--purge"]);
  assert.equal(again.code, 0, again.out);
  assert.match(again.out, /nothing to do/);
});

test("down does not take its own check for a process of the run, where ps shows awk's environment", async (t) => {
  const { dir, home } = scratch(t);
  const root = path.join(dir, "run");
  assert.equal(qa(home, up(root, await freePort())).code, 0);
  // ps eww hides a platform binary's environment only while SIP is on; it is off
  // on a CI runner. An awk that is node, which ps shows in full, does the same here.
  const bin = path.join(dir, "awk-shown");
  fs.mkdirSync(bin);
  fs.writeFileSync(path.join(bin, "awk"), `#!${process.execPath}\nconst r = require("child_process").spawnSync("/usr/bin/awk", process.argv.slice(2), { stdio: "inherit" });\nprocess.exit(r.status ?? 1);\n`, { mode: 0o755 });
  const r = qa(home, ["down", "--root", root], { PATH: `${bin}:${process.env.PATH}` });
  assert.equal(r.code, 0, r.out);
  assert.match(r.out, /no process left with HOME=/);
});

test("down leaves alone a recorded pid that is not this run's", async (t) => {
  const { dir, home } = scratch(t);
  const root = path.join(dir, "run");
  const started = qa(home, up(root, await freePort()));
  assert.equal(started.code, 0, started.out);
  // Another process, as if the pid had been reused, recorded under a name up uses.
  const other = spawn(process.execPath, ["-e", "setTimeout(() => {}, 60000)"], { env: { HOME: home }, stdio: "ignore" });
  try {
    fs.writeFileSync(path.join(root, "pids", "vite.pid"), `${other.pid}\n`);
    const r = qa(home, ["down", "--root", root]);
    assert.equal(r.code, 0, r.out);
    assert.match(r.out, new RegExp(`vite: pid ${other.pid} is not this run's; left alone`));
    assert.equal(other.exitCode, null);
    process.kill(other.pid, 0);
  } finally {
    other.kill();
  }
});

test("the daemon is not started unless the bin folder's claude is the stub", async (t) => {
  const { dir, home } = scratch(t);
  const root = path.join(dir, "run");
  const started = qa(home, up(root, await freePort()));
  assert.equal(started.code, 0, started.out);
  try {
    const ok = qa(home, ["check-claude", "--root", root]);
    assert.equal(ok.code, 0, ok.out);
    assert.match(ok.out, new RegExp(`claude for a manual launch: ${root}/bin-stub/claude \\(the stub, verified\\)`));
    assert.match(fs.readFileSync(path.join(root, "claude-launches.log"), "utf8"), /=== .* STUB pid .*\nARG: qa-env-gate\n/);

    // The stub swapped for something else, as when a real wrapper is put back.
    fs.writeFileSync(path.join(root, "bin-stub", "claude"), "#!/bin/sh\necho real >&2\nexit 0\n", { mode: 0o755 });
    const r = qa(home, ["restart-daemon", "--root", root]);
    assert.equal(r.code, 1);
    assert.match(r.out, /refusing to start daemon: .*bin-stub\/claude is not the stub \(exit 0, stderr "real"\)/);
    assert.equal(fs.existsSync(path.join(root, "pids", "daemon.pid")), false);
  } finally {
    qa(home, ["down", "--root", root, "--purge"]);
  }
});

test("the daemon is not started when its login shell finds another claude first", async (t) => {
  const { dir, home } = scratch(t);
  const root = path.join(dir, "run");
  const started = qa(home, up(root, await freePort()));
  assert.equal(started.code, 0, started.out);
  try {
    const other = path.join(dir, "other-bin");
    fs.mkdirSync(other);
    fs.writeFileSync(path.join(other, "claude"), "#!/bin/sh\nexit 0\n", { mode: 0o755 });
    fs.appendFileSync(path.join(root, "uh", ".zshrc"), `export PATH=${other}:$PATH\n`);
    const r = qa(home, ["restart-daemon", "--root", root]);
    assert.equal(r.code, 1);
    assert.match(r.out, new RegExp(`refusing to start daemon: its login shell finds claude at '${other}/claude'`));
  } finally {
    qa(home, ["down", "--root", root, "--purge"]);
  }
});

// A WebDriver server whose page gets its Tauri internals only 1 s after the
// session starts, as the app's page does after WebDriver already says ready.
// Scripts run against the fake page; invoke goes through window.fetch, as
// Tauri's IPC does, so the opener stub (hook.mjs) can catch it.
async function lateTauriApp(t) {
  let win;
  const page = () => {
    win = { addEventListener() {} };
    win.fetch = async () => new Response('"opened for real"', { status: 200 });
    setTimeout(() => {
      win.__TAURI_INTERNALS__ = {
        invoke: (cmd, args) => win.fetch(`ipc://localhost/${encodeURIComponent(cmd)}`, { method: "POST", body: JSON.stringify(args) }).then((r) => r.json()),
      };
    }, 1000);
  };
  const run = (script, args, done) => {
    const quiet = { error() {}, warn() {} };
    const f = new Function("window", "document", "console", `return function () { ${script} }`)(win, { hasFocus: () => false }, quiet);
    return f(...args, ...(done ? [done] : []));
  };
  const server = http.createServer((req, res) => {
    let body = "";
    req.on("data", (d) => (body += d));
    req.on("end", async () => {
      const reply = (status, value) => { res.writeHead(status, { "content-type": "application/json" }); res.end(JSON.stringify({ value })); };
      try {
        if (req.url === "/session") { page(); return reply(200, { sessionId: "s1" }); }
        const { script, args } = JSON.parse(body || "{}");
        if (req.url.endsWith("/execute/sync")) return reply(200, (await run(script, args)) ?? null);
        if (req.url.endsWith("/execute/async")) return reply(200, await new Promise((done) => run(script, args, done)));
        reply(404, { error: "unknown command" });
      } catch (e) {
        reply(500, { error: "javascript error", message: String(e.message) });
      }
    });
  }).listen(0, "127.0.0.1");
  await new Promise((r) => server.once("listening", r));
  t.after(() => server.close());
  return server.address().port;
}

test("the desktop stub test waits for the app's Tauri internals before it runs", async (t) => {
  const { dir } = scratch(t);
  fs.mkdirSync(path.join(dir, "logs"));
  fs.writeFileSync(path.join(dir, "logs", "listener.log"), "");
  const wd = await lateTauriApp(t);
  // Not spawnSync: the fake WebDriver server answers from this process.
  const child = spawn(process.execPath, [STUBTEST], { env: { QA_ROOT: dir, WD_PORT: String(wd), QA_LISTENER_PORT: "9" } });
  const r = { stdout: "", stderr: "" };
  child.stdout.on("data", (d) => (r.stdout += d));
  child.stderr.on("data", (d) => (r.stderr += d));
  r.status = await new Promise((res) => child.on("close", res));
  assert.equal(r.status, 0, r.stdout + r.stderr);
  assert.match(r.stdout, /desktop opener stub: PASS/);
});

test("after an up that stopped part way, status says so and check runs the checks on what runs", async (t) => {
  const { dir, home } = scratch(t);
  // A checkout with nothing built: up starts the listener, then fails at the daemon.
  const wt = checkout(dir, home);
  const root = path.join(dir, "run");
  const r = qa(home, ["up", "--root", root, "--worktree", wt, "--no-build", "--no-app", "--no-phones", ...anyPort(await freePort()), "--node", process.execPath]);
  assert.equal(r.code, 1);
  assert.match(r.out, /FAILED: no .*\/target\/e2e\/debug\/moonletd/);

  const status = qa(home, ["status", "--root", root]);
  assert.equal(status.code, 0, status.out);
  assert.match(status.out, /up: FAILED .*: no .*\/target\/e2e\/debug\/moonletd/);
  assert.match(status.out, /listener +\d+ running/);

  const check = qa(home, ["check", "--root", root]);
  assert.equal(check.code, 0, check.out);
  assert.match(check.out, /--- ps eww[^]*\n  listener \d+: HOME=.*\/run\/uh /);
  assert.match(check.out, /--- claude\n  the daemon's login shell finds: .*\/run\/bin-stub\/claude\n  stub: exit 1, "QA stub: no Claude in this run"/);
});

// ioreg -n Root -d1 -a, captured with the screen locked (names and UUID replaced).
const LOCKED = fs.readFileSync(new URL("./qa-env/fixtures/ioreg-root-locked.xml", import.meta.url), "utf8");
const screenLock = (input) => spawnSync("bash", [fileURLToPath(new URL("./qa-env/desktop/screen-lock.sh", import.meta.url))], { input, encoding: "utf8" });

test("the front watcher reads whether the screen is locked from ioreg", () => {
  assert.equal(screenLock(LOCKED).stdout, "true\n");
  const unlocked = LOCKED.replace("\t\t\t<key>CGSSessionScreenIsLocked</key>\n\t\t\t<true/>\n\t\t\t<key>CGSSessionScreenLockedTime</key>\n\t\t\t<integer>1796590901</integer>\n", "");
  assert.notEqual(unlocked, LOCKED);
  assert.equal(screenLock(unlocked).stdout, "false\n");
  assert.equal(screenLock(LOCKED.replace("<key>CGSSessionScreenIsLocked</key>\n\t\t\t<true/>", "<key>CGSSessionScreenIsLocked</key>\n\t\t\t<false/>")).stdout, "false\n");
  assert.equal(screenLock("").stdout, "?\n");
});

const seedLib = () => import("./qa-env/seed-lib.mjs");

test("a seed page is text with the listener's URL, or bytes from base64 that need not be UTF-8", async () => {
  const { pageBytes } = await seedLib();
  assert.deepEqual(pageBytes("See {{listener}}/a", "http://127.0.0.1:8799"), Buffer.from("See http://127.0.0.1:8799/a"));
  assert.deepEqual(pageBytes({ text: "{{listener}}", age_days: 3 }, "http://127.0.0.1:1"), Buffer.from("http://127.0.0.1:1"));
  assert.deepEqual(pageBytes({ base64: "b2v//n4=" }, "http://127.0.0.1:8799"), Buffer.from([0x6f, 0x6b, 0xff, 0xfe, 0x7e]));
  assert.throws(() => pageBytes({ text: "a", base64: "YQ==" }, ""), /either text or base64/);
  assert.throws(() => pageBytes({ base64: "not base64!" }, ""), /not base64/);
});

test("the seed's URL check finds URLs in a page that is not UTF-8", async () => {
  const { urlsIn } = await seedLib();
  const page = Buffer.concat([Buffer.from([0x6f, 0x6b, 0xff, 0xfe]), Buffer.from(' see http://evil.example/x and (mailto:a@b.example) '), Buffer.from([0x00]), Buffer.from('"http://127.0.0.1:8799/a"')]);
  assert.deepEqual(urlsIn(page), ["http://evil.example/x", "mailto:a@b.example", "http://127.0.0.1:8799/a"]);
});

test("the seed's URL check finds URLs whatever the case of their scheme", async () => {
  const { urlsIn } = await seedLib();
  assert.deepEqual(urlsIn(Buffer.from("HTTPS://example.invalid/a Http://example.invalid/b and MAILTO:a@b.example")), ["HTTPS://example.invalid/a", "Http://example.invalid/b", "MAILTO:a@b.example"]);
});

test("a seed session is created in its workspace, on one of that workspace's projects", async () => {
  const { sessionParams } = await seedLib();
  const projects = { storefront: "p-store", api: "p-api" };
  assert.deepEqual(
    sessionParams({ key: "CC", project: "storefront", name: "Checkout copy", branch: "checkout-copy", agent: "claude" }, "w-alpha", projects),
    { workspace_id: "w-alpha", project_id: "p-store", name: "Checkout copy", branch: "checkout-copy", agent: "claude" },
  );
  assert.throws(() => sessionParams({ key: "X", project: "ledger", name: "Elsewhere" }, "w-alpha", projects), /session X: ledger is not a project of this workspace/);
});

test("a seed session cannot replace the workspace or project the seed checked", async () => {
  const { sessionParams } = await seedLib();
  const projects = { storefront: "p-store" };
  assert.deepEqual(
    sessionParams({ key: "CC", project: "storefront", name: "Checkout", workspace_id: "w-other", project_id: "p-stale" }, "w-alpha", projects),
    { name: "Checkout", workspace_id: "w-alpha", project_id: "p-store" },
  );
});

test("the seed refuses two things under one key, so ids.sh never loses one", async () => {
  const { addId } = await seedLib();
  const ids = {};
  addId(ids, "A", "w-alpha");
  addId(ids, "SA", "s-alpha");
  assert.deepEqual(ids, { A: "w-alpha", SA: "s-alpha" });
  assert.throws(() => addId(ids, "SA", "t-mira"), /key SA is used twice/);
  assert.throws(() => addId(ids, "1x", "t"), /key 1x is not a shell name/);
  assert.throws(() => addId(ids, undefined, "t"), /key undefined is not a shell name/);
  assert.deepEqual(ids, { A: "w-alpha", SA: "s-alpha" });
});

test("status does not take another process on up's old pid for a running up", async (t) => {
  const { dir, home } = scratch(t);
  const wt = checkout(dir, home);
  const root = path.join(dir, "run");
  qa(home, ["up", "--root", root, "--worktree", wt, "--no-build", "--no-app", "--no-phones", ...anyPort(await freePort()), "--node", process.execPath]);
  // An up killed part way leaves "running"; its pid now belongs to this test's node, which started later.
  fs.writeFileSync(path.join(root, "up.status"), `up: running, pid ${process.pid} (started ${ANOTHER_START}), since 2026-12-07 01:00:00\n`);
  const status = qa(home, ["status", "--root", root]);
  assert.match(status.out, new RegExp(`up: stopped part way, with no result \\(pid ${process.pid} is gone\\)`));
});

test("down fails, and says why, when a port of the run is still busy after it", async (t) => {
  const { dir, home } = scratch(t);
  const root = path.join(dir, "run");
  const port = await freePort();
  assert.equal(qa(home, up(root, port)).code, 0);
  // The listener goes, and another process takes its port before down runs.
  process.kill(Number(fs.readFileSync(path.join(root, "pids", "listener.pid"), "utf8")));
  const other = net.createServer();
  t.after(() => other.close());
  await bindWhenFree(other, port);
  const r = qa(home, ["down", "--root", root]);
  assert.equal(r.code, 1, r.out);
  assert.match(r.out, new RegExp(`ports still busy: ${port} \\(not this run's processes\\)`));
  assert.match(r.out, /down: incomplete, see above/);
});

test("up refuses --compare with --no-build, which would build nothing to compare", async (t) => {
  const { dir, home } = scratch(t);
  const root = path.join(dir, "run");
  const r = qa(home, [...up(root, await freePort()), "--compare", "HEAD"]);
  assert.equal(r.code, 1, r.out);
  assert.match(r.out, /--compare builds a daemon: it cannot go with --no-build/);
  assert.equal(fs.existsSync(root), false);
});

test("up installs with the lockfile frozen and builds only what the run uses", async (t) => {
  const run = await building(t);
  assert.match(run.up(["--no-phones"]).out, /FAILED: no .*\/target\/e2e\/debug\/moonletd/);
  assert.equal(fs.readFileSync(run.calls, "utf8"), "pnpm install --frozen-lockfile\npnpm e2e:build\n");
});

test("down removes the build output up made, and nothing else under target", async (t) => {
  const run = await building(t);
  fs.mkdirSync(run.target("debug"), { recursive: true });
  fs.writeFileSync(run.target("debug", "mine"), "mine");
  // With phones and --compare every build runs; up then fails, as no real daemon was built.
  assert.match(run.up(["--compare", "HEAD"]).out, /FAILED: no .*\/target\/e2e\/debug\/moonletd/);
  assert.deepEqual(fs.readdirSync(run.target()).sort(), ["debug", "e2e", "qa-bridge", "qa-compare"]);
  const r = run.down();
  assert.equal(r.code, 0, r.out);
  assert.deepEqual(fs.readdirSync(run.target()), ["debug"]);
  assert.equal(fs.readFileSync(run.target("debug", "mine"), "utf8"), "mine");
  for (const name of ["e2e", "qa-bridge", "qa-compare"]) assert.match(r.out, new RegExp(`build output: removed ${run.target(name)} \\(\\d+ MB\\)`));
  assert.match(r.out, /free space: \d+\.\d GB/);
  const again = run.down();
  assert.equal(again.code, 0, again.out);
  assert.doesNotMatch(again.out, /build output: removed/);
});

test("down leaves a build folder that was there before up, with what the build wrote into it", async (t) => {
  const run = await building(t);
  fs.mkdirSync(run.target("e2e"), { recursive: true });
  fs.writeFileSync(run.target("e2e", "mine"), "mine");
  assert.equal(run.up(["--no-daemon", "--compare", "HEAD"]).code, 0);
  const r = run.down();
  assert.equal(r.code, 0, r.out);
  assert.equal(fs.readFileSync(run.target("e2e", "mine"), "utf8"), "mine");
  assert.equal(fs.readFileSync(run.target("e2e", "debug", "app"), "utf8"), "made\n");
  assert.match(r.out, new RegExp(`build output: kept ${run.target("e2e")} \\(\\d+ MB\\): was there before up`));
  assert.match(r.out, new RegExp(`build output: removed ${run.target("qa-compare")} `));
});

test("a second down leaves a folder somebody built again after the first", async (t) => {
  const run = await building(t);
  assert.equal(run.up().code, 0);
  assert.equal(run.down().code, 0);
  fs.mkdirSync(run.target("e2e"), { recursive: true });
  fs.writeFileSync(run.target("e2e", "theirs"), "theirs");
  assert.equal(run.down().code, 0);
  assert.equal(fs.readFileSync(run.target("e2e", "theirs"), "utf8"), "theirs");
});

test("down removes what a build that failed part way had begun", async (t) => {
  const run = await building(t, "exit 3");
  const r = run.up();
  assert.equal(r.code, 1);
  assert.match(r.out, /FAILED: build e2e exited 3/);
  assert.equal(fs.existsSync(run.target("e2e", "debug", "app")), true);
  assert.equal(run.down().code, 0);
  assert.equal(fs.existsSync(run.target("e2e")), false);
});

// A build that goes on until it is stopped, writing into target/e2e all the time.
const ENDLESS = `exec "$(dirname "$0")/node" -e 'setInterval(() => { require("fs").mkdirSync("target/e2e/debug", { recursive: true }); require("fs").writeFileSync("target/e2e/debug/late", String(process.pid)); }, 20)'`;
const until = async (what) => {
  for (let i = 0; i < 300 && !what(); i++) await new Promise((r) => setTimeout(r, 50));
  assert.ok(what(), `not within 15 s: ${what}`);
};

for (const [name, signal] of [["killed during a build", "SIGKILL"], ["still building", null]])
  test(`down stops the build of an up ${name}, and removes what it had begun`, async (t) => {
    // Whatever the test finds, neither up nor its build outlives it (hooks run in
    // order: this one before the folder goes).
    let run, up;
    t.after(() => {
      up?.kill("SIGKILL");
      try {
        process.kill(Number(fs.readFileSync(run.target("e2e", "debug", "late"), "utf8")), "SIGKILL");
      } catch {} // down stopped it
    });
    run = await building(t, ENDLESS);
    up = spawn("bash", [SCRIPT, ...run.args, "--no-daemon"], { env: qaEnv(run.home), stdio: "ignore" });
    const ended = new Promise((r) => up.once("exit", () => r("ended")));
    let builder = 0;
    await until(() => (builder = Number(fs.existsSync(run.target("e2e", "debug", "late")) && fs.readFileSync(run.target("e2e", "debug", "late"), "utf8"))) > 0);
    if (signal) {
      up.kill(signal);
      await ended;
    }
    const r = run.down();
    assert.equal(r.code, 0, r.out);
    assert.equal(await Promise.race([ended, new Promise((r) => setTimeout(r, 5000, "up still runs"))]), "ended");
    // Once the build is gone, nothing can write the folder again.
    await until(() => {
      try {
        return !process.kill(builder, 0);
      } catch {
        return true;
      }
    });
    assert.equal(fs.existsSync(run.target("e2e")), false, r.out);
  });

for (const [name, link] of [["target", (run) => run.target()], ["a build folder", (run) => run.target("e2e")]])
  test(`down leaves what a build wrote through ${name} that is a link`, async (t) => {
    const run = await building(t);
    const other = path.join(run.dir, "other-checkout-target");
    fs.mkdirSync(other);
    fs.writeFileSync(path.join(other, "theirs"), "theirs");
    fs.mkdirSync(path.dirname(link(run)), { recursive: true });
    fs.symlinkSync(other, link(run));
    assert.equal(run.up().code, 0);
    const status = qa(run.home, ["status", "--root", run.root]);
    assert.doesNotMatch(status.out, /target\/e2e/);
    const r = run.down();
    assert.equal(r.code, 0, r.out);
    assert.match(r.out, new RegExp(`build output: kept ${run.target("e2e")} \\(\\d+ MB\\): reached through a link`));
    assert.equal(fs.readFileSync(path.join(other, "theirs"), "utf8"), "theirs");
    assert.equal(fs.readFileSync(run.target("e2e", "debug", "app"), "utf8"), "made\n");
    assert.equal(fs.lstatSync(link(run)).isSymbolicLink(), true);
  });

test("a build folder replaced by a link after up is left alone", async (t) => {
  const run = await building(t);
  assert.equal(run.up().code, 0);
  const other = path.join(run.dir, "other");
  fs.renameSync(run.target("e2e"), other);
  fs.symlinkSync(other, run.target("e2e"));
  const r = run.down();
  assert.equal(r.code, 0, r.out);
  assert.match(r.out, /reached through a link/);
  assert.equal(fs.readFileSync(path.join(other, "debug", "app"), "utf8"), "made\n");
});

test("up refuses --compare through a link, as it empties qa-compare/src first", async (t) => {
  const run = await building(t);
  const other = path.join(run.dir, "other");
  fs.mkdirSync(path.join(other, "qa-compare", "src"), { recursive: true });
  fs.writeFileSync(path.join(other, "qa-compare", "src", "theirs"), "theirs");
  fs.symlinkSync(other, run.target());
  const r = run.up(["--no-daemon", "--compare", "HEAD"]);
  assert.equal(r.code, 1, r.out);
  assert.match(r.out, /refusing --compare: .*\/target\/qa-compare is reached through a link/);
  assert.equal(fs.existsSync(run.root), false);
  assert.equal(fs.readFileSync(path.join(other, "qa-compare", "src", "theirs"), "utf8"), "theirs");
});

test("up refuses --compare with a qa-compare it did not make, and deletes and builds nothing", async (t) => {
  const run = await building(t);
  fs.mkdirSync(run.target("qa-compare", "src"), { recursive: true });
  fs.writeFileSync(run.target("qa-compare", "src", "marker"), "mine");
  const r = run.up(["--no-daemon", "--compare", "HEAD"]);
  assert.equal(r.code, 1, r.out);
  assert.match(r.out, /refusing --compare: .*\/target\/qa-compare was there before up/);
  assert.match(r.out, /down --root <the run that made it>/);
  assert.equal(fs.readFileSync(run.target("qa-compare", "src", "marker"), "utf8"), "mine");
  assert.equal(fs.existsSync(run.root), false);
  assert.equal(fs.existsSync(run.calls), false);
});

test("a record edited to name anything else removes nothing", async (t) => {
  const run = await building(t);
  fs.mkdirSync(run.target("debug"), { recursive: true });
  const outside = path.join(run.dir, "outside");
  fs.mkdirSync(outside);
  assert.equal(run.up().code, 0);
  const names = ["../crates", "../../outside", outside, "debug", ".", "", "e2e/../debug", "*"];
  fs.mkdirSync(path.join(run.wt, "crates"));
  fs.writeFileSync(path.join(run.root, "build-output.txt"), names.join("\n") + "\n");
  const r = run.down();
  assert.equal(r.code, 0, r.out);
  for (const left of [outside, path.join(run.wt, "crates"), run.target("debug"), run.target("e2e")]) assert.equal(fs.existsSync(left), true, left);
  assert.match(r.out, /build output: "\.\.\/crates" in the record is not a folder up builds; ignored/);
});

test("down --keep-build keeps the build output, and a later plain down removes it", async (t) => {
  const run = await building(t);
  assert.equal(run.up().code, 0);
  const kept = run.down("--keep-build");
  assert.equal(kept.code, 0, kept.out);
  assert.equal(fs.existsSync(run.target("e2e", "debug", "app")), true);
  assert.match(kept.out, new RegExp(`build output: kept ${run.target("e2e")} \\(\\d+ MB\\): --keep-build`));
  assert.match(kept.out, new RegExp(`remove it with: .*qa-env\\.sh down --root ${run.root}\\n`));
  assert.equal(run.down().code, 0);
  assert.equal(fs.existsSync(run.target("e2e")), false);
});

test("down refuses --keep-build with --purge, which would lose the record, and stops nothing", async (t) => {
  const run = await building(t);
  assert.equal(run.up().code, 0);
  const r = run.down("--keep-build", "--purge");
  assert.equal(r.code, 1, r.out);
  assert.match(r.out, /--keep-build cannot go with --purge/);
  assert.doesNotThrow(() => process.kill(Number(fs.readFileSync(path.join(run.root, "pids", "listener.pid"), "utf8")), 0));
  assert.equal(fs.existsSync(run.target("e2e", "debug", "app")), true);
});

test("down --purge leaves neither the run folder nor the build output", async (t) => {
  const run = await building(t);
  assert.equal(run.up().code, 0);
  assert.equal(run.down("--purge").code, 0);
  assert.equal(fs.existsSync(run.root), false);
  assert.equal(fs.existsSync(run.target("e2e")), false);
});

test("status names the build output down will remove", async (t) => {
  const run = await building(t);
  fs.mkdirSync(run.target("qa-compare"), { recursive: true });
  assert.equal(run.up().code, 0);
  assert.match(qa(run.home, ["status", "--root", run.root]).out, new RegExp(`  down removes the build output ${run.target("e2e")} \\(\\d+ MB\\)\\n`));
  assert.doesNotMatch(qa(run.home, ["status", "--root", run.root]).out, /build output .*qa-compare/);
});

test("down and status say it when the checkout is gone, which is no error", async (t) => {
  const run = await building(t);
  assert.equal(run.up().code, 0);
  fs.rmSync(run.wt, { recursive: true });
  const status = qa(run.home, ["status", "--root", run.root]);
  assert.equal(status.code, 0, status.out);
  const r = run.down();
  assert.equal(r.code, 0, r.out);
  assert.match(r.out, new RegExp(`the checkout ${run.wt} is gone: no build output to remove`));
  assert.doesNotMatch(status.out + r.out, /fatal|No such file/);
});

// A process of the test's own, stopped after it; `node` is the program it runs as.
async function running(t, env, node = process.execPath) {
  const p = spawn(node, ["-e", "console.log('up'); setInterval(() => {}, 1000)"], { env: { PATH: "/usr/bin:/bin", ...env }, stdio: ["ignore", "pipe", "ignore"] });
  const ended = new Promise((r) => p.once("exit", r));
  t.after(() => p.kill("SIGKILL"));
  await new Promise((r) => p.stdout.once("data", r));
  return { pid: p.pid, stop: () => (p.kill("SIGKILL"), ended) };
}

test("down keeps a build folder another process runs from, names it, and ends incomplete", async (t) => {
  const run = await building(t);
  assert.equal(run.up(["--no-daemon", "--compare", "HEAD"]).code, 0);
  // As a second run on this checkout with --no-build: its program is in target/e2e.
  const program = run.target("e2e", "debug", "moonletd");
  fs.copyFileSync(process.execPath, program, fs.constants.COPYFILE_FICLONE);
  const other = await running(t, {}, program);
  for (const flags of [[], ["--purge"]]) {
    const r = run.down(...flags);
    assert.equal(r.code, 1, r.out);
    assert.match(r.out, new RegExp(`build output: kept ${run.target("e2e")} \\(\\d+ MB\\): pid ${other.pid} runs from it`));
    assert.match(r.out, /down: incomplete, see above/);
    assert.equal(fs.existsSync(program), true);
    assert.equal(fs.existsSync(run.target("qa-compare")), false);
    assert.equal(fs.existsSync(path.join(run.root, "build-output.txt")), true);
  }
  await other.stop();
  assert.equal(run.down("--purge").code, 0);
  assert.equal(fs.existsSync(run.target("e2e")), false);
  assert.equal(fs.existsSync(run.root), false);
});

test("down keeps all build output while a process of the run is left", async (t) => {
  const run = await building(t);
  assert.equal(run.up().code, 0);
  const left = await running(t, { HOME: path.join(run.root, "uh") });
  const r = run.down();
  assert.equal(r.code, 1, r.out);
  assert.match(r.out, new RegExp(`build output: kept ${run.target("e2e")} \\(\\d+ MB\\): a process of this run is left`));
  assert.match(r.out, new RegExp(`still running with HOME=.*/uh:\n.*pid ${left.pid}: \\S*node -e console\\.log\\('up'\\)`));
  assert.equal(fs.existsSync(run.target("e2e", "debug", "app")), true);
  await left.stop();
  assert.equal(run.down().code, 0);
  assert.equal(fs.existsSync(run.target("e2e")), false);
});

test("up refuses to start with less free space than --min-free, and makes nothing", async (t) => {
  const run = await building(t);
  const r = run.up(["--no-daemon", "--min-free", "999999"]);
  assert.equal(r.code, 1, r.out);
  assert.match(r.out, /refusing to start: \d+\.\d GB free .* the limit is 999999 GB \(--min-free GB changes it, 0 switches it off\)/);
  assert.equal(fs.existsSync(run.root), false);
  assert.equal(fs.existsSync(run.calls), false);

  const started = run.up(["--no-daemon", "--no-build", "--min-free", "999999"]);
  assert.equal(started.code, 0, started.out);
  assert.match(started.out, /free space: \d+\.\d GB/);
});

test("with phones and no WebKit, up fails before the free-space check and builds nothing", async (t) => {
  const run = await building(t);
  fs.rmSync(path.join(run.home, "Library"), { recursive: true });
  for (const more of [[], ["--min-free", "999999"]]) {
    const r = run.up(more);
    assert.equal(r.code, 1, r.out);
    assert.match(r.out, /no Playwright WebKit/);
    assert.equal(fs.existsSync(run.root), false);
    assert.equal(fs.existsSync(run.calls), false);
  }
});

test("the phones use the caller's PLAYWRIGHT_BROWSERS_PATH over the shared cache", async (t) => {
  const run = await building(t);
  const own = path.join(run.dir, "browsers");
  fs.mkdirSync(own);
  // The shared cache has WebKit, the caller's folder not yet: the caller's folder counts.
  const missing = run.up(["--min-free", "999999"], { PLAYWRIGHT_BROWSERS_PATH: own });
  assert.match(missing.out, /no Playwright WebKit/);

  fs.rmSync(path.join(run.home, "Library"), { recursive: true });
  fakeWebKit(own);
  const found = run.up(["--min-free", "999999"], { PLAYWRIGHT_BROWSERS_PATH: own });
  assert.equal(found.code, 1, found.out);
  assert.doesNotMatch(found.out, /no Playwright WebKit/);
  assert.match(found.out, /refusing to start: \d+\.\d GB free/);
});

test("up says the free space before the builds, after each and at the end", async (t) => {
  const run = await building(t);
  const r = run.up(["--no-daemon", "--compare", "HEAD", "--min-free", "0"]);
  assert.equal(r.code, 0, r.out);
  assert.deepEqual(
    r.out.split("\n").filter((l) => /free space/.test(l)).map((l) => l.replace(/\d+\.\d/, "N")),
    ["before the builds", "after build pnpm-install", "after build e2e", "after build compare", "at the end of up"].map((when) => `qa-env: free space: N GB ${when}`),
  );
});

test("--min-free takes whole numbers only", async (t) => {
  const run = await building(t);
  for (const bad of ["12.5", "-1", "lots", "1234567", "99999999999999999999"]) {
    const r = run.up(["--no-daemon", "--min-free", bad]);
    assert.equal(r.code, 1, r.out);
    assert.match(r.out, /--min-free needs a whole number of GB/);
  }
  assert.equal(fs.existsSync(run.root), false);
});

test("a CARGO_TARGET_DIR of the caller does not send a build elsewhere", async (t) => {
  const run = await building(t);
  const elsewhere = path.join(run.dir, "elsewhere");
  const env = { CARGO_TARGET_DIR: elsewhere, CARGO_BUILD_TARGET_DIR: elsewhere };
  assert.match(run.up([], env).out, /FAILED: no .*\/target\/e2e\/debug\/moonletd/);
  assert.equal(fs.existsSync(elsewhere), false);
  assert.equal(fs.existsSync(run.target("qa-bridge", "target", "release", "qa-phone-bridge")), true);
});

test("down keeps a build folder it could not check for processes, and ends incomplete", async (t) => {
  const run = await building(t);
  assert.equal(run.up().code, 0);
  // An lsof that lists nothing, as one that cannot run; ports are still asked of the real one.
  const bin = path.join(run.dir, "broken-lsof");
  fs.mkdirSync(bin);
  fs.writeFileSync(path.join(bin, "lsof"), `#!/bin/sh\ncase " $* " in *" -F "*) exit 1 ;; esac\nexec /usr/sbin/lsof "$@"\n`, { mode: 0o755 });
  const r = qa(run.home, ["down", "--root", run.root], { PATH: `${bin}:${process.env.PATH}` });
  assert.equal(r.code, 1, r.out);
  assert.match(r.out, new RegExp(`build output: kept ${run.target("e2e")} \\(\\d+ MB\\): could not check what runs from it \\(lsof\\)`));
  assert.match(r.out, /down: incomplete, see above/);
  assert.equal(fs.existsSync(run.target("e2e", "debug", "app")), true);
  assert.equal(run.down().code, 0);
  assert.equal(fs.existsSync(run.target("e2e")), false);
});

// A moonletd as rpc.mjs sees it: a socket that answers hello with welcome (unless
// `welcome` is false), then each request with handler(method, params): the result,
// { error }, or HANG to say nothing. Its home holds the app token rpc.mjs reads.
const HANG = Symbol("hang");
async function fakeDaemon(t, handler, { welcome = true, at } = {}) {
  const { dir } = at ? { dir: path.dirname(at) } : scratch(t);
  const home = at ?? path.join(dir, "daemon-home");
  fs.mkdirSync(path.join(home, "run"), { recursive: true });
  fs.writeFileSync(path.join(home, "run", "app-token"), "token\n");
  const sock = path.join(home, "run", "d.sock");
  const frame = (o) => {
    const body = Buffer.from(JSON.stringify(o));
    const head = Buffer.alloc(5);
    head.writeUInt32BE(body.length + 1, 0);
    head.writeUInt8(1, 4);
    return Buffer.concat([head, body]);
  };
  const sockets = new Set();
  const server = net.createServer((c) => {
    sockets.add(c);
    c.on("error", () => {});
    let buf = Buffer.alloc(0);
    c.on("data", async (d) => {
      buf = Buffer.concat([buf, d]);
      while (buf.length >= 4 && buf.length >= 4 + buf.readUInt32BE(0)) {
        const len = buf.readUInt32BE(0);
        const m = JSON.parse(buf.subarray(5, 4 + len).toString());
        buf = buf.subarray(4 + len);
        if (m.t === "hello" && welcome) c.write(frame({ t: "welcome" }));
        if (m.t !== "request") continue;
        const r = await handler(m.method, m.params);
        if (r === HANG) continue;
        c.write(frame(r?.error ? { t: "response", id: m.id, error: r.error } : { t: "response", id: m.id, result: r }));
      }
    });
  });
  server.listen(sock);
  await new Promise((r) => server.once("listening", r));
  t.after(() => { for (const c of sockets) c.destroy(); server.close(); });
  return { dir, home, sock, sockets, server, env: { QA_SOCK: sock, QA_HOME: home } };
}

// A command with env, async: the fake daemon answers from this process, so not spawnSync.
async function run(cmd, args, env) {
  const child = spawn(cmd, args, { env: { PATH: process.env.PATH, ...env } });
  const r = { out: "" };
  child.stdout.on("data", (d) => (r.out += d));
  child.stderr.on("data", (d) => (r.out += d));
  r.code = await new Promise((res) => child.on("close", res));
  return r;
}
const node = (script, args, env) => run(process.execPath, [script, ...args], env);

const SEED = fileURLToPath(new URL("./qa-env/seed.mjs", import.meta.url));

// seed.mjs on a fake daemon with this seed; the daemon's calls, and the run folder.
async function seeding(t, workspace) {
  const created = [];
  const d = await fakeDaemon(t, (method, params) => {
    created.push({ method, params });
    return { id: method === "section.add_project" ? `proj-${path.basename(params.path)}` : `${method}:${created.length}` };
  });
  const root = path.join(d.dir, "run");
  fs.mkdirSync(root);
  const file = path.join(d.dir, "seed.json");
  fs.writeFileSync(file, JSON.stringify({ workspaces: [{ name: "Alpha", key: "A", ...workspace }] }));
  const run = () => node(SEED, [file], { ...d.env, QA_ROOT: root, QA_UH: path.join(d.dir, "home"), QA_LISTENER_PORT: "8799" });
  return { created, root, run };
}

test("a seed project or teammate named __proto__ is kept, with its session", async (t) => {
  const s = await seeding(t, { projects: ["__proto__"], teammates: [{ key: "__proto__", name: "Mira" }], sessions: [{ key: "S1", project: "__proto__", name: "Checkout" }] });
  const r = await s.run();
  assert.equal(r.code, 0, r.out);
  const session = s.created.find((c) => c.method === "session.create").params;
  assert.equal(session.project_id, "proj-__proto__");
  assert.match(fs.readFileSync(path.join(s.root, "ids.sh"), "utf8"), /^__proto__=team\.hire:\d+$/m);
});

test("the seed fails on a URL whose host is not the listener, even one that starts with the listener's URL", async (t) => {
  const bad = await seeding(t, { pages: { "a.md": "![flow]({{listener}}@example.invalid/flow.png)" } });
  const r = await bad.run();
  assert.equal(r.code, 1, r.out);
  assert.match(r.out, /not the listener: \["http:\/\/127\.0\.0\.1:8799@example\.invalid\/flow\.png"\]/);
  const good = await seeding(t, { pages: { "a.md": "![flow]({{listener}}/flow.png)" } });
  const ok = await good.run();
  assert.equal(ok.code, 0, ok.out);
});

const RPC = fileURLToPath(new URL("./qa-env/rpc.mjs", import.meta.url));
const rpcLib = () => import("./qa-env/rpc.mjs");

test("rpc.mjs gives up on a daemon that does not welcome it, and on one that closes the socket first", async (t) => {
  const { connect } = await rpcLib();
  const silent = await fakeDaemon(t, () => HANG, { welcome: false });
  await assert.rejects(connect({ sock: silent.sock, home: silent.home, handshakeMs: 300 }), /no welcome from the daemon in 300 ms/);
  const closing = await fakeDaemon(t, () => HANG, { welcome: false });
  closing.server.on("connection", (c) => c.on("data", () => c.destroy()));
  await assert.rejects(connect({ sock: closing.sock, home: closing.home, handshakeMs: 30_000 }), /the daemon closed the connection/);
});

test("rpc.mjs fails a call the daemon does not answer, and the calls pending when it closes the socket", async (t) => {
  const { connect } = await rpcLib();
  const d = await fakeDaemon(t, () => HANG);
  const c = await connect({ sock: d.sock, home: d.home, requestMs: 300 });
  await assert.rejects(c.call("workspace.list"), /workspace\.list: no answer in 300 ms/);
  const slow = await connect({ sock: d.sock, home: d.home, requestMs: 30_000 });
  const pending = slow.call("workspace.list");
  const failed = assert.rejects(pending, /the daemon closed the connection/);
  for (const s of d.sockets) s.destroy();
  await failed;
  await assert.rejects(slow.call("workspace.list"), /the daemon closed the connection/);
});

// chat.state as a daemon answers it for a chat whose status is `status` and whose
// items are `items`, `left_out` of the oldest ones left out.
const chatState = (status, items, left_out = 0) => ({ status, items, pending: [], left_out, cost_usd: 0 });
const said = (kind, text) => ({ kind, text });

test("rpc.mjs chat reports a turn that is still working at its deadline as a timeout, with a failing exit", async (t) => {
  const d = await fakeDaemon(t, (method) => (method === "chat.state" ? chatState("working", [said("user", "earlier")]) : null));
  const r = await node(RPC, ["chat", "1", "hello", "1"], d.env);
  assert.equal(r.code, 1, r.out);
  assert.match(r.out, /--- status=working asks=0/);
  assert.match(r.out, /TIMEOUT: the turn was still working after 1 s/);
});

test("rpc.mjs refuses a timeout that is not a number of seconds above 0, before it sends anything", async (t) => {
  const methods = [];
  const d = await fakeDaemon(t, (method) => (methods.push(method), chatState("idle", [])));
  for (const [cmd, args] of [["wait", ["1"]], ["chat", ["1", "hello"]]]) {
    for (const secs of ["0", "-5", "soon"]) {
      const r = await node(RPC, [cmd, ...args, secs], d.env);
      assert.equal(r.code, 1, r.out);
      assert.match(r.out, new RegExp(`ERROR the timeout is a number of seconds above 0, not ${secs}`));
    }
  }
  assert.deepEqual(methods, []);
});

test("rpc.mjs chat prints the reply when the daemon left the oldest items out of its answer", async (t) => {
  // Three items before the send. After it the daemon leaves two out: the answer holds
  // the third, the new question and the reply, of five in all.
  let sent = false;
  const d = await fakeDaemon(t, (method) => {
    if (method === "chat.send") { sent = true; return null; }
    if (method !== "chat.state") return null;
    return sent
      ? chatState("idle", [said("assistant", "older"), said("user", "again?"), said("assistant", "yes, again")], 2)
      : chatState("idle", [said("user", "a"), said("assistant", "b"), said("assistant", "older")]);
  });
  const r = await node(RPC, ["chat", "1", "again?", "3"], d.env);
  assert.equal(r.code, 0, r.out);
  assert.match(r.out, /--- status=idle asks=0/);
  assert.match(r.out, /\[user\] again\?\n\[assistant\] yes, again/);
  assert.doesNotMatch(r.out, /\[assistant\] older/);
});

const WD = fileURLToPath(new URL("./qa-env/desktop/wd.mjs", import.meta.url));

// A WebDriver server that answers a session's title and nothing else; `stuck` hears
// each request it leaves unanswered, and when the client gives it up.
async function stuckWebDriver(t) {
  const stuck = { seen: 0, dropped: 0 };
  const server = http.createServer((req, res) => {
    if (req.url.endsWith("/title")) { res.writeHead(200, { "content-type": "application/json" }); return res.end('{"value":"app"}'); }
    stuck.seen++;
    res.on("close", () => stuck.dropped++);
  }).listen(0, "127.0.0.1");
  await new Promise((r) => server.once("listening", r));
  t.after(() => { server.closeAllConnections(); server.close(); });
  return { stuck, port: server.address().port };
}

test("wd.mjs waitFor times out while its check is still waiting for an answer, and drops that request", async (t) => {
  const { dir } = scratch(t);
  fs.writeFileSync(path.join(dir, "wd-session.txt"), "s1");
  const { stuck, port } = await stuckWebDriver(t);
  const script = `import * as wd from ${JSON.stringify(WD)};
    const t = Date.now();
    await wd.waitFor(() => wd.ex("return 1"), 500, 50).catch((e) => console.log("rejected after", Date.now() - t < 5000 ? "the deadline" : "too long", e.message));`;
  const r = await node("--input-type=module", ["-e", script], { QA_ROOT: dir, WD_PORT: String(port) });
  assert.equal(r.code, 0, r.out);
  assert.match(r.out, /^rejected after the deadline timed out: /);
  assert.equal(stuck.seen, 1);
  assert.equal(stuck.dropped, 1);
});

test("the listener logs every request that reaches it, whatever its method", async (t) => {
  const { dir } = scratch(t);
  const port = await freePort();
  const log = path.join(dir, "listener.log");
  const listener = spawn("/usr/bin/python3", [fileURLToPath(new URL("./qa-env/listener.py", import.meta.url)), String(port), log], { stdio: "ignore" });
  t.after(() => listener.kill());
  assert.ok(await waitUntil(async () => (await answers(port)) !== null), "the listener answers");
  const status = (method) => new Promise((res, rej) => http.request({ port, host: "127.0.0.1", method, path: `/${method}` }, (r) => { r.resume(); res(r.statusCode); }).on("error", rej).end());
  for (const method of ["GET", "POST", "HEAD"]) assert.equal(await status(method), 204);
  for (const method of ["OPTIONS", "PUT", "DELETE", "PURGE"]) await status(method);
  const lines = fs.readFileSync(log, "utf8").trim().split("\n").map((l) => l.split(" ").slice(1, 3).join(" "));
  assert.deepEqual(lines.filter((l) => !l.startsWith("GET /probe")), ["GET /GET", "POST /POST", "HEAD /HEAD", "OPTIONS /OPTIONS", "PUT /PUT", "DELETE /DELETE", "PURGE /PURGE"]);
});

test("up refuses two components on one fixed port before it starts anything", async (t) => {
  const { dir, home } = scratch(t);
  const root = path.join(dir, "run");
  const port = await freePort();
  const r = qa(home, ["up", "--root", root, "--no-build", "--no-app", "--listener-port", String(port), "--vite-port", String(port), "--node", process.execPath]);
  assert.equal(r.code, 1, r.out);
  assert.match(r.out, new RegExp(`refusing to start: port ${port} is given to two components`));
  assert.equal(fs.existsSync(root), false);
  // The phone listener's port 0 means any free one, and every component not run has no port to give.
  const none = qa(home, ["up", "--root", root, "--no-build", "--no-daemon", "--listener-port", String(port), "--vite-port", String(port), "--node", process.execPath]);
  assert.equal(none.code, 0, none.out);
});

test("up, status and down work on a run folder and a checkout whose paths have spaces", async (t) => {
  const { dir, home } = scratch(t);
  const spaced = path.join(dir, "a b"); // short: the run's socket path has a limit
  fs.mkdirSync(spaced);
  const wt = checkout(spaced, home);
  const root = path.join(spaced, "R x");
  const started = qa(home, ["up", "--root", root, "--worktree", wt, "--no-build", "--no-daemon", ...anyPort(await freePort()), "--node", process.execPath]);
  assert.equal(started.code, 0, started.out);
  // What up wrote for others to source or run: env.sh, the login shell's profile, the claude stub, r.
  const status = qa(home, ["status", "--root", root]);
  assert.equal(status.code, 0, status.out);
  assert.match(status.out, new RegExp(`^run folder ${root} \\(${wt} at `));
  const sh = (script) => spawnSync("/bin/sh", ["-c", script, "sh", root], { env: { PATH: "/usr/bin:/bin" }, encoding: "utf8" });
  assert.equal(sh('. "$1/env.sh" && echo "$QA_ROOT|$QA_UH|$QA_WT|$QA_BIN"').stdout, `${root}|${root}/uh|${wt}|${root}/bin-stub\n`);
  assert.equal(sh('. "$1/uh/.profile" && echo "$PATH"').stdout, `${root}/bin-stub:/usr/bin:/bin\n`);
  const claude = spawnSync(path.join(root, "bin-stub", "claude"), ["--version"], { env: { PATH: "/usr/bin:/bin" }, encoding: "utf8" });
  assert.equal(claude.stderr, "QA stub: no Claude in this run\n");
  assert.match(fs.readFileSync(path.join(root, "claude-launches.log"), "utf8"), /ARG: --version/);
  // r runs rpc.mjs under the run's env: against a daemon at the run's socket.
  const daemon = await fakeDaemon(t, (method) => ({ method }), { at: path.join(root, "h") });
  const r = await run(path.join(root, "r"), ["call", "workspace.list"], { PATH: "/usr/bin:/bin" });
  assert.deepEqual(JSON.parse(r.out), { method: "workspace.list" }, r.out);
  daemon.server.close();
  const down = qa(home, ["down", "--root", root]);
  assert.equal(down.code, 0, down.out);
  assert.match(down.out, /listener: stopped \d+/);
});

// An up --no-daemon run whose "daemon" is a process of the test's own with the run's
// HOME and MOONLET_HOME, as down recognises one, answering at the run's socket.
async function runWithFakeDaemon(t, handler) {
  const { dir, home } = scratch(t);
  const root = path.join(dir, "run");
  assert.equal(qa(home, up(root, await freePort())).code, 0);
  const daemon = await fakeDaemon(t, handler, { at: path.join(root, "h") });
  const process = await running(t, { HOME: path.join(root, "uh"), MOONLET_HOME: path.join(root, "h") });
  fs.writeFileSync(path.join(root, "pids", "daemon.pid"), `${process.pid}\n`);
  return { root, home, daemon, process, down: (...more) => run("bash", [SCRIPT, "down", "--root", root, ...more], qaEnv(home)) };
}

test("down revokes each paired device, turns phone access off, and succeeds", async (t) => {
  const calls = [];
  const d = await runWithFakeDaemon(t, (method, params) => {
    calls.push(method);
    if (method === "mobile.status") return { devices: [{ id: "dev-1" }, { id: "dev-2" }] };
    if (method === "mobile.revoke") return true;
    return { enabled: false, devices: [] };
  });
  const r = await d.down();
  assert.equal(r.code, 0, r.out);
  assert.match(r.out, /phone dev-1: revoked\n.*phone dev-2: revoked/);
  assert.match(r.out, /phone access: \{"enabled":false,"devices":\[\]\}/);
  assert.deepEqual(calls, ["mobile.status", "mobile.revoke", "mobile.revoke", "mobile.set_enabled"]);
});

test("down ends incomplete when it could not list the paired devices, or turn phone access off", async (t) => {
  const failing = (method) => async (m) => (m === method ? { error: { code: "failed" } } : m === "mobile.status" ? { devices: [] } : { enabled: false, devices: [] });
  for (const [method, said] of [["mobile.status", /phones: could not list the paired devices \(mobile\.status\)/], ["mobile.set_enabled", /phone access: could not be turned off \(mobile\.set_enabled\)/]]) {
    const d = await runWithFakeDaemon(t, failing(method));
    const r = await d.down();
    assert.equal(r.code, 1, r.out);
    assert.match(r.out, said);
    assert.match(r.out, /down: incomplete, see above/);
    assert.match(r.out, /daemon: stopped \d+/, "the rest of the teardown still runs");
  }
});

test("down --purge ends incomplete, and names the folder that remains, when it cannot remove the run folder", { skip: process.getuid() === 0 && "root can remove it" }, async (t) => {
  const { home } = scratch(t);
  // Outside the test's folder, whose cleanup would meet the read-only parent before the restore below.
  const parent = fs.realpathSync(fs.mkdtempSync(path.join(os.tmpdir(), "qa-env-readonly-")));
  t.after(() => { fs.chmodSync(parent, 0o755); fs.rmSync(parent, { recursive: true, force: true }); });
  const root = path.join(parent, "run");
  assert.equal(qa(home, up(root, await freePort())).code, 0);
  // The folder's parent is read-only: its contents can go, the folder cannot.
  fs.chmodSync(parent, 0o555);
  const r = qa(home, ["down", "--root", root, "--purge"]);
  assert.equal(r.code, 1, r.out);
  assert.match(r.out, new RegExp(`could not remove ${root}`));
  assert.match(r.out, /down: incomplete, see above/);
  assert.doesNotMatch(r.out, /removed .*run\n/);
});

test("restart-daemon leaves the running daemon alone when the replacement is not an executable", async (t) => {
  const d = await runWithFakeDaemon(t, () => null);
  const missing = path.join(path.dirname(d.root), "no-such-moonletd");
  const r = await run("bash", [SCRIPT, "restart-daemon", "--root", d.root, "--daemon", missing], qaEnv(d.home));
  assert.equal(r.code, 1, r.out);
  assert.match(r.out, new RegExp(`the daemon to start, ${missing}, is not an executable: the running one is left alone`));
  assert.doesNotMatch(r.out, /daemon: stopped/);
  process.kill(d.process.pid, 0);
  assert.equal(fs.readFileSync(path.join(d.root, "pids", "daemon.pid"), "utf8").trim(), String(d.process.pid));
});

const GUARD = fileURLToPath(new URL("./qa-env/desktop/guard.mjs", import.meta.url));
const FRONT_WATCH = fileURLToPath(new URL("./qa-env/desktop/front-watch.sh", import.meta.url));
// As ps prints it, which up records as it is.
const startOf = (pid) => spawnSync("ps", ["-o", "lstart=", "-p", String(pid)], { encoding: "utf8" }).stdout.replace(/\n$/, "");
const alive = (pid) => { try { process.kill(pid, 0); return true; } catch { return false; } };

// The run folder of a desktop app that is a process of the test's own: pids/app.pid,
// and pids/app.start (its start time, as up records it) unless `start` says another.
async function appRun(t, { start } = {}) {
  const { dir } = scratch(t);
  for (const d of ["logs", "pids"]) fs.mkdirSync(path.join(dir, d));
  const app = await running(t, {});
  fs.writeFileSync(path.join(dir, "pids", "app.pid"), `${app.pid}\n`);
  fs.writeFileSync(path.join(dir, "pids", "app.start"), `${start ?? startOf(app.pid)}\n`);
  fs.writeFileSync(path.join(dir, "wd-session.txt"), "s1");
  return { dir, app, stopped: () => fs.existsSync(path.join(dir, "STOPPED")) };
}

// A WebDriver server for guard.mjs: document.hasFocus() is `focus`, or the request fails.
async function focusWebDriver(t, focus) {
  const server = http.createServer((req, res) => {
    req.resume();
    const reply = (status, value) => { res.writeHead(status, { "content-type": "application/json" }); res.end(JSON.stringify({ value })); };
    if (req.url.endsWith("/execute/sync")) return focus === "error" ? reply(500, { error: "javascript error", message: "page is gone" }) : reply(200, focus);
    reply(200, req.method === "GET" ? "app" : null);
  }).listen(0, "127.0.0.1");
  await new Promise((r) => server.once("listening", r));
  t.after(() => server.close());
  return String(server.address().port);
}

test("guard stops the app by its pid when the page has focus, and says so", async (t) => {
  const a = await appRun(t);
  const r = await node(GUARD, ["step 1"], { QA_ROOT: a.dir, WD_PORT: await focusWebDriver(t, true) });
  assert.equal(r.code, 3, r.out);
  assert.ok(await waitUntil(() => !alive(a.app.pid)), "the app is stopped");
  assert.match(fs.readFileSync(path.join(a.dir, "STOPPED"), "utf8"), /hasFocus true at step 1/);
});

test("guard does not signal a pid that is no longer the app it started", async (t) => {
  const a = await appRun(t, { start: ANOTHER_START });
  const r = await node(GUARD, ["step 1"], { QA_ROOT: a.dir, WD_PORT: await focusWebDriver(t, true) });
  assert.equal(r.code, 3, r.out);
  assert.equal(alive(a.app.pid), true);
  assert.match(fs.readFileSync(path.join(a.dir, "STOPPED"), "utf8"), /hasFocus true at step 1/);
  assert.match(fs.readFileSync(path.join(a.dir, "logs", "focus.log"), "utf8"), /the app is gone: pid \d+ is not the app up started, left alone/);
});

// front-watch.sh on a run folder, with an lsappinfo that says `front` is the front app's pid.
async function watching(t, a, front) {
  const bin = path.join(a.dir, "fake-bin");
  fs.mkdirSync(bin);
  fs.writeFileSync(path.join(bin, "lsappinfo"), `#!/bin/sh\n[ "$1" = front ] && { echo ASN:0x1; exit; }\ncase "$3" in name) echo '"LSDisplayName"="Front"' ;; pid) echo '"pid"=${front}' ;; esac\n`, { mode: 0o755 });
  return run("bash", [FRONT_WATCH, a.dir, "9"], { PATH: `${bin}:/usr/bin:/bin:/usr/sbin` });
}

test("the front watcher stops the app that came to the front, by its pid", async (t) => {
  const a = await appRun(t);
  const w = await watching(t, a, a.app.pid);
  assert.equal(w.code, 0, w.out);
  assert.equal(a.stopped(), true);
  assert.ok(await waitUntil(() => !alive(a.app.pid)), "the app is stopped");
  assert.match(fs.readFileSync(path.join(a.dir, "logs", "front.log"), "utf8"), /STOP: e2e app in front/);
});

test("the front watcher leaves another process on the app's old pid alone, and stops watching", async (t) => {
  const a = await appRun(t, { start: ANOTHER_START });
  const w = await watching(t, a, a.app.pid);
  assert.equal(w.code, 0, w.out);
  assert.equal(alive(a.app.pid), true);
  assert.equal(a.stopped(), false);
  assert.match(fs.readFileSync(path.join(a.dir, "logs", "front.log"), "utf8"), /the app is gone: pid \d+ is not the app up started; no longer watching/);
});

test("guard stops the app when the focus request fails, and keeps the error", async (t) => {
  const a = await appRun(t);
  const r = await node(GUARD, ["step 1"], { QA_ROOT: a.dir, WD_PORT: await focusWebDriver(t, "error") });
  assert.equal(r.code, 3, r.out);
  assert.ok(await waitUntil(() => !alive(a.app.pid)), "the app is stopped");
  assert.match(fs.readFileSync(path.join(a.dir, "STOPPED"), "utf8"), /hasFocus unknown \(.*page is gone.*\) at step 1/);
});

test("rpc.mjs gives a call 120 s to answer, or QA_RPC_TIMEOUT_MS, and the handshake 10 s", async (t) => {
  const d = await fakeDaemon(t, () => ({}));
  // The timers rpc.mjs sets, read from the delays given to setTimeout: no waiting for one to fire.
  const script = `const set = globalThis.setTimeout; const delays = [];
    globalThis.setTimeout = (f, ms, ...a) => (delays.push(ms), set(f, ms, ...a));
    const { connect } = await import(${JSON.stringify(RPC)});
    const c = await connect(); await c.call("workspace.list"); c.close();
    console.log(JSON.stringify(delays));`;
  const delays = async (extra) => JSON.parse((await node("--input-type=module", ["-e", script], { ...d.env, ...extra })).out);
  assert.deepEqual(await delays({}), [10_000, 120_000]);
  assert.deepEqual(await delays({ QA_RPC_TIMEOUT_MS: "5000" }), [10_000, 5000]);
  // Not a number of milliseconds above 0: the default.
  assert.deepEqual(await delays({ QA_RPC_TIMEOUT_MS: "soon" }), [10_000, 120_000]);
});

test("up refuses a port of 0 for every port but the phone listener's, before it makes anything", async (t) => {
  const { dir, home } = scratch(t);
  const root = path.join(dir, "run");
  for (const flag of ["--listener-port", "--vite-port", "--wd-port", "--phone-port"]) {
    const r = qa(home, ["up", "--root", root, "--no-build", "--no-daemon", "--node", process.execPath, flag, "0"]);
    assert.equal(r.code, 1, r.out);
    assert.match(r.out, new RegExp(`refusing ${flag} 0: 0, any free port, is only for --mobile-port`));
    assert.equal(fs.existsSync(root), false);
  }
  // --mobile-port 0 is its default: any free port, and never a duplicate of another.
  const mobile = qa(home, ["up", "--root", root, "--no-build", "--no-app", "--mobile-port", "0", "--listener-port", String(await freePort()), "--node", process.execPath]);
  assert.doesNotMatch(mobile.out, /given to two components|refusing/);
  assert.match(mobile.out, /no Playwright WebKit/, "it went on to the next check");
});

test("the seed refuses a missing or reused key before it creates anything", async (t) => {
  for (const [workspace, said] of [
    [{ sessions: [{ project: "storefront", name: "No key" }], projects: ["storefront"] }, /key undefined is not a shell name/],
    [{ teammates: [{ key: "A", name: "Mira" }] }, /key A is used twice/],
  ]) {
    const s = await seeding(t, workspace);
    const r = await s.run();
    assert.equal(r.code, 1, r.out);
    assert.match(r.out, said);
    assert.deepEqual(s.created, [], "the daemon was asked to create nothing");
  }
});

test("the bridge's Cargo.toml holds a checkout path with a backslash and a double quote as TOML reads it", async (t) => {
  const { dir, home } = scratch(t);
  const wt = checkout(dir, home, 'a"b\\c');
  const { node } = fakeTools(dir);
  fakeWebKit(path.join(home, "Library", "Caches", "ms-playwright"));
  // up goes on to start a daemon the fake builds did not make, and fails there: after the bridge's manifest is written.
  qa(home, ["up", "--root", path.join(dir, "run"), "--worktree", wt, "--no-app", ...anyPort(await freePort()), "--node", node, "--min-free", "0"]);
  const toml = fs.readFileSync(path.join(wt, "target", "qa-bridge", "Cargo.toml"), "utf8");
  assert.match(toml, /^moonlet-link = \{ path = "(.*)\/crates\/moonlet-link" \}$/m);
  assert.equal(toml.match(/^moonlet-link = \{ path = "(.*)\/crates\/moonlet-link" \}$/m)[1], `${dir}/a\\"b\\\\c`);
});

test("the checks pass for a daemon whose HOME, socket and PATH hold a space", async (t) => {
  const { dir, home } = scratch(t);
  const spaced = path.join(dir, "a b");
  fs.mkdirSync(spaced);
  const wt = checkout(spaced, home);
  const root = path.join(spaced, "R x");
  const started = qa(home, ["up", "--root", root, "--worktree", wt, "--no-build", "--no-daemon", ...anyPort(await freePort()), "--node", process.execPath]);
  assert.equal(started.code, 0, started.out);
  // A process with the environment of the run's daemon, recorded as the daemon.
  const daemon = await running(t, { HOME: `${root}/uh`, MOONLET_HOME: `${root}/h`, MOONLET_SOCK: `${root}/h/run/d.sock`, PATH: `${root}/bin-stub:/usr/bin:/bin` });
  fs.writeFileSync(path.join(root, "pids", "daemon.pid"), `${daemon.pid}\n`);
  const r = qa(home, ["check", "--root", root]);
  assert.equal(r.code, 0, r.out);
  assert.match(r.out, new RegExp(`daemon ${daemon.pid}: HOME=${root}/uh MOONLET_HOME=${root}/h MOONLET_SOCK=${root}/h/run/d\\.sock PATH=${root}/bin-stub:/usr/bin:/bin \n`));
  assert.doesNotMatch(r.out, /not this run's|does not start with/);
  // A socket that is another folder's is still refused.
  fs.writeFileSync(path.join(root, "pids", "daemon.pid"), `${(await running(t, { HOME: `${root}/uh`, MOONLET_HOME: `${root}/h`, MOONLET_SOCK: `${root}/h/run/other.sock`, PATH: `${root}/bin-stub:/usr/bin` })).pid}\n`);
  const other = qa(home, ["check", "--root", root]);
  assert.equal(other.code, 1, other.out);
  assert.match(other.out, /not this run's socket/);
});

test("down says in one short line what an rpc call answered when it failed, with no stack", async (t) => {
  const answer = (failing) => (method) => {
    if (method === failing) return { error: { code: "denied" } };
    if (method === "mobile.status") return { devices: [{ id: "dev-1" }] };
    return method === "mobile.revoke" ? true : { enabled: false, devices: [] };
  };
  for (const [failing, said] of [
    ["mobile.status", /phones: could not list the paired devices \(mobile\.status\): \{"code":"denied"\}\n/],
    ["mobile.revoke", /phone dev-1: revoke failed: \{"code":"denied"\}\n/],
    ["mobile.set_enabled", /phone access: could not be turned off \(mobile\.set_enabled\): \{"code":"denied"\}\n/],
  ]) {
    const r = await (await runWithFakeDaemon(t, answer(failing))).down();
    assert.equal(r.code, 1, r.out);
    assert.match(r.out, said);
    assert.doesNotMatch(r.out, /SyntaxError|at JSON\.parse|node:internal|revoke answered \n/);
  }
  // A revoke the daemon answers false is an answer, not a failure.
  const refused = await (await runWithFakeDaemon(t, (method) => (method === "mobile.revoke" ? false : answer("")(method)))).down();
  assert.equal(refused.code, 1, refused.out);
  assert.match(refused.out, /phone dev-1: revoke answered false\n/);
});

const channelLib = () => import("./qa-env/phone/channel.mjs");

test("a phone's terminal output reaches the channel the page gave for its host, as bytes", async () => {
  const { subscribe, outputMessage } = await channelLib();
  const subs = new Map();
  // JSON.stringify of a Tauri Channel is "__CHANNEL__:<callback id>".
  assert.equal(subscribe(subs, "mac-1", "__CHANNEL__:7"), 7);
  assert.deepEqual(outputMessage(subs, { output: { host: "mac-1", data: "aGVsbG8=" } }), {
    id: 7,
    payload: { index: 0, message: [104, 101, 108, 108, 111] },
  });
  // Bytes that are not UTF-8 come through whole.
  assert.deepEqual(outputMessage(subs, { output: { host: "mac-1", data: "b2v//n4=" } }).payload.message, [0x6f, 0x6b, 0xff, 0xfe, 0x7e]);
});

test("a channel's messages carry an index that counts up from 0, the order the page's Channel keeps", async () => {
  const { subscribe, outputMessage } = await channelLib();
  const subs = new Map();
  subscribe(subs, "mac-1", "__CHANNEL__:3");
  const index = (data) => outputMessage(subs, { output: { host: "mac-1", data } }).payload.index;
  assert.deepEqual([index("YQ=="), index("Yg=="), index("Yw==")], [0, 1, 2]);
});

test("a new subscription for a host replaces the old one, and output for a host with none goes nowhere", async () => {
  const { subscribe, outputMessage } = await channelLib();
  const subs = new Map();
  subscribe(subs, "mac-1", "__CHANNEL__:3");
  outputMessage(subs, { output: { host: "mac-1", data: "YQ==" } });
  subscribe(subs, "mac-1", "__CHANNEL__:9");
  subscribe(subs, "mac-2", "__CHANNEL__:4");
  assert.deepEqual(outputMessage(subs, { output: { host: "mac-1", data: "Yg==" } }), { id: 9, payload: { index: 0, message: [98] } });
  assert.deepEqual(outputMessage(subs, { output: { host: "mac-2", data: "Yw==" } }), { id: 4, payload: { index: 0, message: [99] } });
  assert.equal(outputMessage(subs, { output: { host: "mac-3", data: "YQ==" } }), null);
});

test("something that is not a channel does not replace a host's subscription", async () => {
  const { subscribe, outputMessage } = await channelLib();
  const subs = new Map();
  subscribe(subs, "mac-1", "__CHANNEL__:3");
  assert.equal(subscribe(subs, "mac-1", "nope"), null);
  assert.equal(subscribe(subs, "mac-1", undefined), null);
  assert.equal(outputMessage(subs, { output: { host: "mac-1", data: "YQ==" } }).id, 3);
});
