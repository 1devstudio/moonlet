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

function qa(home, args, extra = {}) {
  const env = { PATH: process.env.PATH, HOME: home, USER: os.userInfo().username, TMPDIR: os.tmpdir(), ...extra };
  const r = spawnSync("bash", [SCRIPT, ...args], { env, encoding: "utf8", timeout: 60_000 });
  return { code: r.status, out: r.stdout + r.stderr };
}

async function freePort() {
  const s = net.createServer().listen(0, "127.0.0.1");
  await new Promise((r) => s.once("listening", r));
  const { port } = s.address();
  await new Promise((r) => s.close(r));
  return port;
}

async function answers(port) {
  try {
    return (await fetch(`http://127.0.0.1:${port}/probe`)).status;
  } catch {
    return null;
  }
}

// Even a run a broken guard lets through stays off the default ports.
const anyPort = (port) => ["--listener-port", String(port)];

const up = (root, port) => ["up", "--root", root, "--no-build", "--no-daemon", "--listener-port", String(port), "--node", process.execPath];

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
  const wt = path.join(dir, "checkout");
  fs.mkdirSync(wt);
  const git = (...a) => spawnSync("git", ["-c", "user.name=QA", "-c", "user.email=qa@example.invalid", ...a], { cwd: wt, env: { HOME: home, PATH: "/usr/bin:/bin" } });
  git("init", "-q");
  git("commit", "-q", "--allow-empty", "-m", "init");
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

test("a seed session is created in its workspace, on one of that workspace's projects", async () => {
  const { sessionParams } = await seedLib();
  const projects = { storefront: "p-store", api: "p-api" };
  assert.deepEqual(
    sessionParams({ key: "CC", project: "storefront", name: "Checkout copy", branch: "qa-rb3-checkout", agent: "claude" }, "w-alpha", projects),
    { workspace_id: "w-alpha", project_id: "p-store", name: "Checkout copy", branch: "qa-rb3-checkout", agent: "claude" },
  );
  assert.throws(() => sessionParams({ key: "X", project: "ledger", name: "Elsewhere" }, "w-alpha", projects), /session X: ledger is not a project of this workspace/);
});

test("the seed refuses two things under one key, so ids.sh never loses one", async () => {
  const { addId } = await seedLib();
  const ids = {};
  addId(ids, "A", "w-alpha");
  addId(ids, "SA", "s-alpha");
  assert.deepEqual(ids, { A: "w-alpha", SA: "s-alpha" });
  assert.throws(() => addId(ids, "SA", "t-mira"), /key SA is used twice/);
  assert.throws(() => addId(ids, "1x", "t"), /key 1x is not a shell name/);
  assert.deepEqual(ids, { A: "w-alpha", SA: "s-alpha" });
});

test("status does not take another process on up's old pid for a running up", async (t) => {
  const { dir, home } = scratch(t);
  const wt = path.join(dir, "checkout");
  fs.mkdirSync(wt);
  const git = (...a) => spawnSync("git", ["-c", "user.name=QA", "-c", "user.email=qa@example.invalid", ...a], { cwd: wt, env: { HOME: home, PATH: "/usr/bin:/bin" } });
  git("init", "-q");
  git("commit", "-q", "--allow-empty", "-m", "init");
  const root = path.join(dir, "run");
  qa(home, ["up", "--root", root, "--worktree", wt, "--no-build", "--no-app", "--no-phones", ...anyPort(await freePort()), "--node", process.execPath]);
  // An up killed part way leaves "running"; its pid now belongs to this test's node.
  fs.writeFileSync(path.join(root, "up.status"), `up: running, pid ${process.pid}, since 2026-12-07 01:00:00\n`);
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
  for (let i = 0; i < 50 && (await answers(port)) !== null; i++) await new Promise((r) => setTimeout(r, 100));
  const other = net.createServer().listen(port, "127.0.0.1");
  await new Promise((r) => other.once("listening", r));
  t.after(() => other.close());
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

test("up installs with the lockfile frozen, so a lockfile change fails the build", async (t) => {
  const { dir, home } = scratch(t);
  const wt = path.join(dir, "checkout");
  fs.mkdirSync(wt);
  const git = (...a) => spawnSync("git", ["-c", "user.name=QA", "-c", "user.email=qa@example.invalid", ...a], { cwd: wt, env: { HOME: home, PATH: "/usr/bin:/bin" } });
  git("init", "-q");
  git("commit", "-q", "--allow-empty", "-m", "init");
  // The builds run with node's folder first on PATH: fake pnpm and cargo sit beside it.
  const tools = path.join(dir, "tools");
  fs.mkdirSync(tools);
  fs.symlinkSync(process.execPath, path.join(tools, "node"));
  const calls = path.join(dir, "calls");
  for (const tool of ["pnpm", "cargo"]) fs.writeFileSync(path.join(tools, tool), `#!/bin/sh\necho "${tool} $*" >> '${calls}'\n`, { mode: 0o755 });
  const r = qa(home, ["up", "--root", path.join(dir, "run"), "--worktree", wt, "--no-app", "--no-phones", ...anyPort(await freePort()), "--node", path.join(tools, "node")]);
  assert.match(r.out, /FAILED: no .*\/target\/e2e\/debug\/moonletd/);
  assert.equal(fs.readFileSync(calls, "utf8"), "pnpm install --frozen-lockfile\npnpm e2e:build\ncargo build -p moonletd -p moonlet-cli\n");
});
