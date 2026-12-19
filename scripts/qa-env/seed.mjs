// seed.mjs <seed.json>: workspaces, projects (fixture repos), teammates, sessions and
// wiki pages on the scratch daemon only (QA_SOCK, QA_HOME, QA_ROOT, QA_UH,
// QA_LISTENER_PORT). up runs it before the app starts. Pages go only under
// $QA_HOME/team/.shared/<workspace>/wiki; "{{listener}}" in a page becomes the
// listener's URL, and any other URL in the pages, binary ones too, fails the seed.
// Writes <root>/ids.sh (A=<workspace id>, SA=<its section>, M=<teammate>…) and ids.json.
import fs from 'node:fs';
import path from 'node:path';
import { execFileSync } from 'node:child_process';
import { connect } from './rpc.mjs';
import { addId, checkKeys, pageBytes, sessionParams, urlsIn } from './seed-lib.mjs';

const { QA_HOME: H, QA_ROOT: ROOT, QA_UH: UH, QA_LISTENER_PORT: LP } = process.env;
const L = `http://127.0.0.1:${LP}`;
const seed = JSON.parse(fs.readFileSync(process.argv[2], 'utf8'));
const inside = (dir, f) => f.startsWith(dir + path.sep);
const git = (cwd, ...args) => execFileSync('git', ['-c', 'user.name=QA', '-c', 'user.email=qa@example.invalid', ...args], { cwd, env: { HOME: UH, PATH: '/usr/bin:/bin', GIT_CONFIG_NOSYSTEM: '1' }, stdio: 'pipe' });

function repo(name) {
  const dir = path.join(ROOT, 'proj', name);
  if (!inside(ROOT, dir)) throw new Error(`project ${name}: not in the run folder`);
  if (!fs.existsSync(dir)) {
    fs.mkdirSync(dir, { recursive: true });
    git(dir, 'init', '-q', '-b', 'main');
    fs.writeFileSync(path.join(dir, 'README.md'), `# ${name}\n\nA QA fixture repo.\n`);
    git(dir, 'add', '.');
    git(dir, 'commit', '-q', '-m', 'init');
  }
  return dir;
}

checkKeys(seed);
const c = await connect();
// No prototype, so that a key named __proto__ is a key like any other.
const ids = Object.create(null);
const pages = [];
try {
  for (const ws of seed.workspaces ?? []) {
    const w = await c.call('workspace.create', { name: ws.name, color: ws.color ?? 'blue' });
    addId(ids, ws.key, w.id);
    const s = await c.call('section.create', { workspace_id: w.id, name: ws.section ?? 'Projects' });
    addId(ids, `S${ws.key}`, s.id);
    const projects = Object.create(null);
    for (const p of ws.projects ?? []) projects[p] = (await c.call('section.add_project', { id: s.id, path: repo(p) })).id;
    for (const { key, ...t } of ws.teammates ?? []) addId(ids, key, (await c.call('team.hire', { workspace: w.id, ...t })).id);
    for (const se of ws.sessions ?? []) addId(ids, se.key, (await c.call('session.create', sessionParams(se, w.id, projects))).id);
    const wiki = path.join(H, 'team', '.shared', w.id, 'wiki');
    for (const [rel, page] of Object.entries(ws.pages ?? {})) {
      const f = path.resolve(wiki, rel);
      if (!inside(H, f) || !inside(wiki, f)) throw new Error(`page ${rel}: not in ${wiki}`);
      const bytes = pageBytes(page, L);
      fs.mkdirSync(path.dirname(f), { recursive: true });
      fs.writeFileSync(f, bytes);
      pages.push(bytes);
      const { age_days } = typeof page === 'string' ? {} : page;
      if (age_days !== undefined) { const t = new Date(Date.now() - age_days * 86_400_000); fs.utimesSync(f, t, t); }
    }
  }
} finally {
  c.close();
}
fs.writeFileSync(path.join(ROOT, 'ids.json'), JSON.stringify(ids, null, 2) + '\n');
fs.writeFileSync(path.join(ROOT, 'ids.sh'), Object.entries(ids).map(([k, v]) => `${k}=${v}`).join('\n') + '\n');
const all = pages.flatMap(urlsIn);
// By origin, not by prefix: "<listener>@example.invalid/x" starts with it and leaves it.
const listenerOrigin = new URL(L).origin;
const outside = all.filter((u) => { try { return new URL(u).origin !== listenerOrigin; } catch { return true; } });
console.log('seeded', JSON.stringify(ids), '| URLs in pages:', all.length, '| not the listener:', JSON.stringify(outside));
process.exit(outside.length ? 1 : 0);
