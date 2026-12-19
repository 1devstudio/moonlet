// guard.mjs: records document.hasFocus() after a step; if it is ever true, or the
// front-app watcher stopped the app, ends the WebDriver session, kills the app
// (by its saved pid, while that pid still has the start time up recorded: the pid
// of an app that has exited can belong to any process) and exits 3. A focus request
// that fails counts as focus that is not known to be absent. Import guard(step), or
// run `node guard.mjs [step]`.
import fs from 'node:fs';
import { execFileSync } from 'node:child_process';
import { fileURLToPath } from 'node:url';
import * as wd from './wd.mjs';
const D = process.env.QA_ROOT;
const PORT = process.env.WD_PORT || '4564';
const at = () => new Date().toTimeString().slice(0, 8);
// Whether pid is still the app up started: it has the start time up recorded for it.
function isApp(pid) {
  try { return execFileSync('ps', ['-o', 'lstart=', '-p', String(pid)], { encoding: 'utf8' }).trim() === fs.readFileSync(`${D}/pids/app.start`, 'utf8').trim(); } catch { return false; }
}
export async function guard(step) {
  if (fs.existsSync(`${D}/STOPPED`)) { console.log('STOPPED by watcher'); process.exit(3); }
  const f = await wd.ex('return document.hasFocus()').catch((e) => `unknown (${String(e.message).slice(0, 200)})`);
  fs.appendFileSync(`${D}/logs/focus.log`, `${at()} ${step} hasFocus=${f}\n`);
  if (f !== false) {
    const sid = fs.readFileSync(`${D}/wd-session.txt`, 'utf8').trim();
    await fetch(`http://127.0.0.1:${PORT}/session/${sid}`, { method: 'DELETE' }).catch(() => {});
    const pid = Number(fs.readFileSync(`${D}/pids/app.pid`, 'utf8'));
    const ours = isApp(pid);
    if (ours) process.kill(pid);
    fs.writeFileSync(`${D}/STOPPED`, `hasFocus ${f} at ${step}`);
    fs.appendFileSync(`${D}/logs/focus.log`, `${at()} STOP: hasFocus ${f}${ours ? ', app killed' : `; the app is gone: pid ${pid} is not the app up started, left alone`}\n`);
    console.log('STOP: hasFocus', f); process.exit(3);
  }
  return f;
}
if (process.argv[1] === fileURLToPath(import.meta.url)) console.log('hasFocus', await guard(process.argv[2] || 'check'));
