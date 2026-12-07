// stubtest.mjs: installs the opener stub (hook.mjs) in the app's page, then opens a
// test URL on the listener through the real IPC. Passes only if the call resolved
// null, the stub recorded it, and the listener never saw it. Run it again after
// any reload of the page: the stub lives in the page.
import fs from 'node:fs';
import * as wd from './wd.mjs'; import { hook, qa } from './hook.mjs';
const url = `http://127.0.0.1:${process.env.QA_LISTENER_PORT}/STUB-TEST`;
// WebDriver says ready before the page has loaded: wait for its Tauri internals.
const ready = await wd.waitFor(() => wd.ex("return typeof (window.__TAURI_INTERNALS__ || {}).invoke === 'function'"), 30_000, 250).catch(() => false);
if (ready !== true) { console.log('desktop opener stub: FAIL (no window.__TAURI_INTERNALS__ after 30 s)'); process.exit(1); }
console.log('hook:', await hook());
const r = await wd.exa(`const done=arguments[arguments.length-1]; window.__TAURI_INTERNALS__.invoke('plugin:opener|open_url',{url:${JSON.stringify(url)}}).then(r=>done('resolved '+JSON.stringify(r)), e=>done('rejected '+e))`);
const opened = (await qa()).opened;
await new Promise((res) => setTimeout(res, 500));
const heard = fs.readFileSync(`${process.env.QA_ROOT}/logs/listener.log`, 'utf8').includes('/STUB-TEST ');
console.log('invoke:', r, '| stub recorded:', JSON.stringify(opened.map((o) => o.cmd)), '| listener saw it:', heard);
const ok = r === 'resolved null' && opened.some((o) => o.body.includes('/STUB-TEST')) && !heard;
console.log(ok ? 'desktop opener stub: PASS' : 'desktop opener stub: FAIL');
process.exit(ok ? 0 : 1);
