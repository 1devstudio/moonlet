// phone-server.mjs: headless WebKit "phones" running the real phone web UI (Vite on QA_VITE_PORT),
// with a fake __TAURI_INTERNALS__ whose host calls go through qa-phone-bridge (moonlet-link, real
// pairing, real phone listener). Opener calls are recorded and dropped. Control: HTTP on
// 127.0.0.1:QA_PHONE_PORT, POST /run {phone, code} runs `code` as an async function body with
// {page, ctx, phone, phones, log, sleep, newPhone}. Env: QA_ROOT, QA_UH, QA_REPO, QA_BRIDGE,
// QA_VITE_PORT, QA_PHONE_PORT.
import http from 'node:http';
import fs from 'node:fs';
import { spawn } from 'node:child_process';
import { randomBytes, timingSafeEqual } from 'node:crypto';
import { createRequire } from 'node:module';
import { subscribe, outputMessage } from './channel.mjs';
const require = createRequire(`${process.env.QA_REPO}/node_modules/`);
const { webkit, devices } = require('playwright-core');

const DIR = `${process.env.QA_ROOT}/logs`;
const URL0 = `http://127.0.0.1:${process.env.QA_VITE_PORT}/`;
const logf = fs.createWriteStream(`${DIR}/phone-invokes.log`, { flags: 'a' });
const netf = fs.createWriteStream(`${DIR}/phone-network.log`, { flags: 'a' });
const log = (o) => logf.write(JSON.stringify({ t: new Date().toISOString(), ...o }) + '\n');
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));

const browser = await webkit.launch({ headless: true });
const phones = {};

const SHIM = `(() => {
  const cbs = new Map(); let n = 0; const listeners = [];
  window.__qa = { listeners, opened: [], errs: [] };
  window.__TAURI_INTERNALS__ = {
    metadata: { currentWindow: { label: 'main' }, currentWebview: { windowLabel: 'main', label: 'main' } },
    plugins: {},
    transformCallback(cb, once) { const id = ++n; cbs.set(id, (p) => { if (once) cbs.delete(id); return cb && cb(p); }); return id; },
    unregisterCallback(id) { cbs.delete(id); },
    runCallback(id, data) { const f = cbs.get(id); if (f) f(data); },
    callbacks: cbs,
    convertFileSrc: (p) => p,
    async invoke(cmd, args, opts) {
      args = args || {};
      if (cmd === 'plugin:event|listen') { listeners.push({ event: args.event, id: args.handler }); return args.handler; }
      if (cmd === 'plugin:event|unlisten') { const i = listeners.findIndex((l) => l.id === args.eventId); if (i >= 0) listeners.splice(i, 1); return null; }
      if (cmd.startsWith('plugin:event|')) return null;
      let a; try { a = JSON.stringify(args); } catch { a = '{}'; }
      const r = JSON.parse(await window.__qaInvoke(cmd, a));
      if ('err' in r) throw r.err;
      return r.ok;
    },
  };
  window.__TAURI_EVENT_PLUGIN_INTERNALS__ = { unregisterListener(event, id) { const i = listeners.findIndex((l) => l.id === id); if (i >= 0) listeners.splice(i, 1); } };
  window.__qaEmit = (event, payload) => { for (const l of listeners.filter((l) => l.event === event)) window.__TAURI_INTERNALS__.runCallback(l.id, { event, id: l.id, payload }); return listeners.filter((l) => l.event === event).length; };
  addEventListener('error', (e) => window.__qa.errs.push('onerror: ' + e.message));
  addEventListener('unhandledrejection', (e) => window.__qa.errs.push('unhandled: ' + String(e.reason && (e.reason.message || JSON.stringify(e.reason)))));
})();`;

function startBridge(name) {
  const b = spawn(process.env.QA_BRIDGE, [], { stdio: ['pipe', 'pipe', 'pipe'], env: { PATH: '/usr/bin:/bin', HOME: process.env.QA_UH } });
  const pending = new Map(); let seq = 0; let buf = '';
  const hosts = new Map(); // id -> entry
  const subs = new Map(); // host id -> the page's output Channel (host_subscribe), see channel.mjs
  const bridge = { proc: b, hosts, subs, page: null,
    call(o) { const s = ++seq; return new Promise((res) => { pending.set(s, res); b.stdin.write(JSON.stringify({ ...o, seq: s }) + '\n'); }); } };
  b.stdout.on('data', (d) => {
    buf += d; let i;
    while ((i = buf.indexOf('\n')) >= 0) {
      const line = buf.slice(0, i); buf = buf.slice(i + 1); if (!line.trim()) continue;
      let m; try { m = JSON.parse(line); } catch { continue; }
      if (m.seq !== undefined && m.seq !== null && pending.has(m.seq)) { pending.get(m.seq)(m); pending.delete(m.seq); continue; }
      if (m.status) { const e = { ...m.status, mac: m.status.id, via: null }; hosts.set(e.id, e); log({ phone: name, kind: 'status', status: e.status, message: e.message });
        bridge.page?.evaluate(([e]) => window.__qaEmit('host-status', e), [e]).catch(() => {}); }
      if (m.output) { const d = outputMessage(subs, m);
        // The page's Channel takes an ArrayBuffer, as the real core's binary channel sends it.
        if (d) bridge.page?.evaluate(([id, p]) => { p.message = new Uint8Array(p.message).buffer; window.__TAURI_INTERNALS__.runCallback(id, p); }, [d.id, d.payload]).catch(() => {}); }
      if (m.event) { log({ phone: name, kind: 'event', name: m.event.name });
        bridge.page?.evaluate(([e]) => window.__qaEmit('daemon-event', e), [m.event]).catch(() => {}); }
    }
  });
  b.stderr.on('data', (d) => fs.appendFileSync(`${DIR}/bridge-${name}.err`, d));
  return bridge;
}

async function newPhone(name, opts = {}) {
  const ctx = await browser.newContext({ ...devices['iPhone 15'], ...opts });
  const bridge = startBridge(name);
  const phone = { name, ctx, bridge, invokes: [], opened: [], requests: [] };
  await ctx.exposeBinding('__qaInvoke', async (_src, cmd, argsJson) => {
    const args = JSON.parse(argsJson);
    const rec = { phone: name, kind: 'invoke', cmd, args: cmd === 'rpc' ? { host: args.host, method: args.method, params: args.params } : args };
    phone.invokes.push({ t: Date.now(), cmd, method: args.method, params: args.params }); log(rec);
    try {
      switch (cmd) {
        case 'host_list': return JSON.stringify({ ok: [...bridge.hosts.values()] });
        case 'rpc': {
          const r = await bridge.call({ op: 'rpc', host: args.host, method: args.method, params: args.params ?? null });
          log({ phone: name, kind: 'rpc-reply', method: args.method, ok: 'ok' in r, err: r.err });
          return JSON.stringify('ok' in r ? { ok: r.ok } : { err: r.err });
        }
        case 'pair': {
          const r = await bridge.call({ op: 'pair', addrs: args.addrs, code: args.code, device: args.device });
          if (r.err) return JSON.stringify({ err: r.err });
          const id = r.ok.device_id; phone.token = r.ok.token; phone.deviceId = id;
          await bridge.call({ op: 'connect', id, label: args.name, addrs: args.addrs, token: r.ok.token });
          const e = { id, label: args.name, remote: false, status: 'connecting', message: null, daemon_version: null, hostname: null, home: null, os: null, mac: id, via: null };
          if (!bridge.hosts.has(id)) bridge.hosts.set(id, e);
          return JSON.stringify({ ok: bridge.hosts.get(id) });
        }
        case 'host_reconnect': await bridge.call({ op: 'reconnect', id: args.id }); return JSON.stringify({ ok: null });
        case 'mac_forget': await bridge.call({ op: 'stop', id: args.id }); bridge.hosts.delete(args.id); bridge.subs.delete(args.id); return JSON.stringify({ ok: null });
        case 'host_subscribe': {
          if (subscribe(bridge.subs, args.host, args.channel) === null) return JSON.stringify({ err: { code: 'failed', message: 'QA shim: host_subscribe without a channel' } });
          return JSON.stringify({ ok: null });
        }
        case 'send_input': {
          const r = await bridge.call({ op: 'input', host: args.host, session: args.session, data: args.data });
          return JSON.stringify('ok' in r ? { ok: null } : { err: r.err });
        }
        case 'log_js': return JSON.stringify({ ok: null });
        case 'app_info': return JSON.stringify({ ok: { version: '0.1.16' } });
        case 'bundle_version': return JSON.stringify({ ok: '0.1.16' });
        default:
          if (cmd.startsWith('plugin:opener|') || cmd.startsWith('plugin:shell|')) { phone.opened.push({ cmd, args }); log({ phone: name, kind: 'OPENER-STUBBED', cmd, args }); return JSON.stringify({ ok: null }); }
          if (cmd === 'plugin:biometric|status') return JSON.stringify({ ok: { isAvailable: false, biometryType: 0 } });
          log({ phone: name, kind: 'unhandled', cmd });
          return JSON.stringify({ err: { code: 'unknown', message: `QA shim: no ${cmd}` } });
      }
    } catch (e) { return JSON.stringify({ err: { code: 'failed', message: String(e) } }); }
  });
  await ctx.addInitScript(SHIM);
  const page = await ctx.newPage();
  bridge.page = page;
  page.on('request', (r) => { const u = r.url(); phone.requests.push(u); if (!u.startsWith(URL0)) netf.write(`${new Date().toISOString()} ${name} ${r.method()} ${u}\n`); });
  page.on('console', (m) => { if (m.type() === 'error' || m.type() === 'warning') log({ phone: name, kind: 'console', type: m.type(), text: m.text().slice(0, 400) }); });
  page.on('pageerror', (e) => log({ phone: name, kind: 'pageerror', text: String(e).slice(0, 400) }));
  await page.goto(URL0, { waitUntil: 'load' });
  phone.page = page;
  phones[name] = phone;
  return phone;
}

await newPhone('p1');

// POST /run runs code: only a caller that can read <run>/phone-token (0600) may.
// A web page cannot: it would need the token, and its custom header forces a
// preflight this server never answers. Requests from a page (Origin) are refused too.
const TOKEN = randomBytes(32).toString('hex');
fs.writeFileSync(`${process.env.QA_ROOT}/phone-token`, TOKEN, { mode: 0o600 });
const allowed = (req) => {
  const got = Buffer.from(String(req.headers['x-qa-token'] ?? ''));
  return req.method === 'POST' && !req.headers.origin && got.length === TOKEN.length && timingSafeEqual(got, Buffer.from(TOKEN));
};

http.createServer((req, res) => {
  if (!allowed(req)) { res.writeHead(403); res.end(); req.resume(); return; }
  let body = '';
  req.on('data', (d) => (body += d));
  req.on('end', async () => {
    try {
      const { phone = 'p1', code } = JSON.parse(body || '{}');
      const p = phones[phone];
      const fn = new Function('ctx', `return (async () => { const { page, phone, phones, log, sleep, newPhone, browser } = ctx; ${code} })();`);
      const out = await fn({ page: p?.page, phone: p, phones, log, sleep, newPhone, browser });
      res.writeHead(200, { 'content-type': 'application/json' }); res.end(JSON.stringify({ ok: out ?? null }));
    } catch (e) { res.writeHead(500); res.end(JSON.stringify({ err: String(e && e.stack || e) })); }
  });
}).listen(Number(process.env.QA_PHONE_PORT), '127.0.0.1', () => console.log(`phone server on 127.0.0.1:${process.env.QA_PHONE_PORT}`));
