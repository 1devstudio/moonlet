// guard.mjs: records document.hasFocus() after a step; if it is ever true, or the
// front-app watcher stopped the app, ends the WebDriver session, kills the app
// (by its saved pid) and exits 3. Import guard(step), or run `node guard.mjs [step]`.
import fs from 'node:fs';
import { fileURLToPath } from 'node:url';
import * as wd from './wd.mjs';
const D = process.env.QA_ROOT;
const PORT = process.env.WD_PORT || '4564';
const at = () => new Date().toTimeString().slice(0, 8);
export async function guard(step) {
  if (fs.existsSync(`${D}/STOPPED`)) { console.log('STOPPED by watcher'); process.exit(3); }
  const f = await wd.ex('return document.hasFocus()');
  fs.appendFileSync(`${D}/logs/focus.log`, `${at()} ${step} hasFocus=${f}\n`);
  if (f !== false) {
    const sid = fs.readFileSync(`${D}/wd-session.txt`, 'utf8').trim();
    await fetch(`http://127.0.0.1:${PORT}/session/${sid}`, { method: 'DELETE' }).catch(() => {});
    process.kill(Number(fs.readFileSync(`${D}/pids/app.pid`, 'utf8')));
    fs.writeFileSync(`${D}/STOPPED`, `hasFocus ${f} at ${step}`);
    fs.appendFileSync(`${D}/logs/focus.log`, `${at()} STOP: hasFocus ${f}, app killed\n`);
    console.log('STOP: hasFocus', f); process.exit(3);
  }
  return f;
}
if (process.argv[1] === fileURLToPath(import.meta.url)) console.log('hasFocus', await guard(process.argv[2] || 'check'));
