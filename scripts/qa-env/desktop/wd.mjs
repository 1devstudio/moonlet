// Minimal W3C WebDriver client for the dev app's embedded server (scratch only).
import fs from 'node:fs';
const PORT = process.env.WD_PORT || "4564";
const ROOT = process.env.QA_ROOT;
if (!ROOT) throw new Error('QA_ROOT needed: source <run>/env.sh first');
const BASE = `http://127.0.0.1:${PORT}`;
const SFILE = `${ROOT}/wd-session.txt`;
const EL = 'element-6066-11e4-a52e-4f735466cecf';
export const K = { Meta: '', Shift: '', Down: '', Up: '', Enter: '', Tab: '', Esc: '', Back: '', Space: '', Left: '', Right: '' };

// The attempt waitFor is running: its requests end with it, at its deadline.
let attempt = null;
async function req(method, path, body) {
  const r = await fetch(BASE + path, { method, headers: { 'content-type': 'application/json' }, body: body === undefined ? undefined : JSON.stringify(body), signal: attempt?.signal });
  const j = await r.json().catch(() => ({}));
  if (!r.ok || (j.value && j.value.error)) throw new Error(`${method} ${path}: ${r.status} ${JSON.stringify(j.value ?? j).slice(0, 400)}`);
  return j.value;
}
let sid = null;
export async function session() {
  if (sid) return sid;
  if (fs.existsSync(SFILE)) {
    sid = fs.readFileSync(SFILE, 'utf8').trim();
    try { await req('GET', `/session/${sid}/title`); return sid; } catch { sid = null; }
  }
  const v = await req('POST', '/session', { capabilities: { alwaysMatch: { browserName: 'tauri' } } });
  sid = v.sessionId; fs.writeFileSync(SFILE, sid);
  return sid;
}
const S = async (p) => `/session/${await session()}${p}`;
export async function find(xpath) { const v = await req('POST', await S('/element'), { using: 'xpath', value: xpath }); return v[EL]; }
export async function findAll(xpath) { const v = await req('POST', await S('/elements'), { using: 'xpath', value: xpath }); return v.map((e) => e[EL]); }
export async function exists(xpath) { return (await findAll(xpath)).length > 0; }
export async function click(xpath) { const id = await find(xpath); await req('POST', await S(`/element/${id}/click`), {}); }
export async function type(xpath, text) { const id = await find(xpath); await req('POST', await S(`/element/${id}/value`), { text }); }
export async function clear(xpath) { const id = await find(xpath); await req('POST', await S(`/element/${id}/clear`), {}); }
export async function text(xpath) { const id = await find(xpath); return req('GET', await S(`/element/${id}/text`)); }
export async function attr(xpath, name) { const id = await find(xpath); return req('GET', await S(`/element/${id}/attribute/${name}`)); }
export async function ex(script, ...args) { return req('POST', await S('/execute/sync'), { script, args }); }
export async function exa(script, ...args) { return req('POST', await S('/execute/async'), { script, args }); }
export async function shot(name) { const b64 = await req('GET', await S('/screenshot')); const f = `${ROOT}/shots/${name}.png`; fs.writeFileSync(f, Buffer.from(b64, 'base64')); return f; }
export async function rect(r) { return r ? req('POST', await S('/window/rect'), r) : req('GET', await S('/window/rect')); }
/** Key presses through W3C actions: keys('/'), keys([K.Meta, '[']) presses a chord. */
export async function keys(seq) {
  const chord = Array.isArray(seq);
  const list = chord ? seq : [...seq];
  const actions = [];
  if (chord) { for (const k of list) actions.push({ type: 'keyDown', value: k }); for (const k of [...list].reverse()) actions.push({ type: 'keyUp', value: k }); }
  else for (const k of list) actions.push({ type: 'keyDown', value: k }, { type: 'keyUp', value: k });
  await req('POST', await S('/actions'), { actions: [{ type: 'key', id: 'kb', actions }] });
  await req('DELETE', await S('/actions'));
}
export const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
/** Retries fn until it returns something truthy or ms pass; a call of fn that is still waiting for WebDriver at the deadline is abandoned, its request dropped. */
export async function waitFor(fn, ms = 10000, step = 100) {
  const t = Date.now(); let last;
  while (Date.now() - t < ms) {
    const ctl = new AbortController();
    const timer = setTimeout(() => ctl.abort(new Error('no answer before the deadline')), ms - (Date.now() - t));
    const ended = new Promise((_, no) => ctl.signal.addEventListener('abort', () => no(ctl.signal.reason)));
    ended.catch(() => {});
    attempt = ctl;
    try { last = await Promise.race([Promise.resolve().then(fn), ended]); if (last) return last; } catch (e) { last = e; } finally { clearTimeout(timer); attempt = null; }
    await sleep(step);
  }
  throw new Error(`timed out: ${last}`);
}
/** The active element, described. */
export async function active() { return ex(`const a=document.activeElement; if(!a) return null; const cs=getComputedStyle(a); return {tag:a.tagName, label:a.getAttribute('aria-label'), page:a.getAttribute('data-page')||a.getAttribute('data-hit'), text:(a.innerText||a.value||'').slice(0,80), title:a.getAttribute('title'), outline:cs.outlineStyle+' '+cs.outlineWidth+' '+cs.outlineColor, shadow:cs.boxShadow, focusVisible:a.matches(':focus-visible')};`); }
export async function elshot(xpath, name) { const id = await find(xpath); const b64 = await req('GET', await S(`/element/${id}/screenshot`)); const f = `${ROOT}/shots/${name}.png`; fs.writeFileSync(f, Buffer.from(b64, 'base64')); return f; }
