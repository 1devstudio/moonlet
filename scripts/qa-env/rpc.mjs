// Minimal moonletd client: connects as the app (the daemon runs with
// MOONLET_TEST_APP_EXE = this node). QA_SOCK and QA_HOME name the scratch daemon.
//   node rpc.mjs call <method> [json] | chat <id> <text> [secs] [decision] | wait <id> | state <id>
import net from 'node:net';
import fs from 'node:fs';
import { fileURLToPath } from 'node:url';
const SOCK = process.env.QA_SOCK;
const HOME = process.env.QA_HOME;
// 120 s for a call to answer (session.create with a branch can pass 60 s on a loaded
// Mac); QA_RPC_TIMEOUT_MS, a number of milliseconds above 0, changes it.
const REQUEST_MS = Number(process.env.QA_RPC_TIMEOUT_MS) > 0 ? Number(process.env.QA_RPC_TIMEOUT_MS) : 120_000;
// The scratch daemon's socket and home are QA_SOCK and QA_HOME unless given. The
// daemon has handshakeMs to welcome us and each call requestMs to answer; a socket
// that fails or closes ends the handshake and every call still waiting.
export function connect({ sock = SOCK, home = HOME, handshakeMs = 10_000, requestMs = REQUEST_MS } = {}) {
  if (!sock || !home) throw new Error('QA_SOCK and QA_HOME needed');
  return new Promise((resolve, reject) => {
    const s = net.createConnection(sock);
    let buf = Buffer.alloc(0);
    const pending = new Map();
    let welcome = null;
    let gone = null;
    let nextId = 1;
    const fail = (err) => {
      if (gone) return;
      gone = err;
      clearTimeout(greeting);
      if (!welcome) reject(err);
      for (const p of pending.values()) p.reject(err);
      pending.clear();
      s.destroy();
    };
    const greeting = setTimeout(() => fail(new Error(`no welcome from the daemon in ${handshakeMs} ms`)), handshakeMs);
    const send = (obj) => {
      const body = Buffer.from(JSON.stringify(obj));
      const head = Buffer.alloc(5);
      head.writeUInt32BE(body.length + 1, 0);
      head.writeUInt8(1, 4);
      s.write(Buffer.concat([head, body]));
    };
    s.on('data', (d) => {
      buf = Buffer.concat([buf, d]);
      while (buf.length >= 4) {
        const len = buf.readUInt32BE(0);
        if (buf.length < 4 + len) break;
        const kind = buf.readUInt8(4);
        const payload = buf.subarray(5, 4 + len);
        buf = buf.subarray(4 + len);
        if (kind !== 1) continue;
        const m = JSON.parse(payload.toString());
        if (m.t === 'welcome') { welcome = m; clearTimeout(greeting); resolve(api); }
        else if (m.t === 'response') {
          const p = pending.get(m.id);
          if (p) { pending.delete(m.id); m.error ? p.reject(new Error(JSON.stringify(m.error))) : p.resolve(m.result); }
          else if (m.error && !welcome) fail(new Error(JSON.stringify(m.error)));
        }
      }
    });
    s.on('error', fail);
    s.on('close', () => fail(new Error('the daemon closed the connection')));
    const token = fs.readFileSync(`${home}/run/app-token`, 'utf8').trim();
    send({ t: 'hello', protocol: 6, client: 'moonlet-app', app_token: token });
    const api = {
      call(method, params = {}) {
        if (gone) return Promise.reject(gone);
        const id = nextId++;
        return new Promise((res, rej) => {
          const timer = setTimeout(() => { pending.delete(id); rej(new Error(`${method}: no answer in ${requestMs} ms`)); }, requestMs);
          pending.set(id, { resolve: (v) => { clearTimeout(timer); res(v); }, reject: (e) => { clearTimeout(timer); rej(e); } });
          send({ t: 'request', id, method, params });
        });
      },
      close() { s.end(); s.destroy(); },
    };
  });
}
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
function fmtItem(it) {
  if (it.kind === 'tool' && it.tool) {
    const t = it.tool;
    return `[tool ${t.name} ${t.status}] ${t.summary}${t.output ? `\n    -> ${String(t.output).slice(0, 400).replace(/\n/g, '\n       ')}` : ''}`;
  }
  return `[${it.kind}] ${String(it.text).slice(0, 3000)}`;
}
// The seconds a command waits: a number above 0, so that waitTurn polls at least once.
function seconds(arg) {
  const n = Number(arg);
  if (!(n > 0)) throw new Error(`the timeout is a number of seconds above 0, not ${arg}`);
  return n;
}
// How many items a chat has had: the daemon may leave the oldest out of an answer (left_out).
const itemCount = (st) => (st.left_out ?? 0) + (st.items || []).length;
// waitTurn waits until the chat has more than startCount items, the last a finished reply.
async function waitTurn(c, id, timeoutSec, decision, startCount) {
  const deadline = Date.now() + timeoutSec * 1000;
  const asks = [];
  let st;
  let sawWork = false;
  let done = false;
  while (Date.now() < deadline) {
    st = await c.call('chat.state', { id });
    for (const p of st.pending || []) {
      if (!asks.find((a) => a.id === p.id)) {
        asks.push(p);
        console.log(`!! PERMISSION ASK: tool=${p.tool} summary=${p.summary} input=${JSON.stringify(p.input).slice(0, 300)} -> answering ${decision}`);
        { const d = decision === 'allow-read' ? (p.tool === 'Read' ? 'allow' : 'deny') : decision; await c.call('chat.permission', { id, ask: p.id, decision: d, message: d === 'deny' ? 'QA: denied by the tester' : undefined }); console.log('   answered', d); }
      }
    }
    if (st.status === 'working' || st.status === 'blocked') sawWork = true;
    const items = st.items || [];
    if ((sawWork || itemCount(st) > startCount) && (st.status === 'idle' || st.status === 'done' || st.status === 'error') && !(st.pending || []).length && itemCount(st) > startCount) {
      const last = items[items.length - 1];
      if (last && !last.partial && (last.kind === 'assistant' || last.kind === 'error')) { done = true; break; }
    }
    await sleep(1500);
  }
  return { st, asks, timedOut: !done };
}
// The result of a wait that ran out: still working, and a failing exit.
const timeout = (st, secs) => { console.log(`TIMEOUT: the turn was still ${st.status} after ${secs} s`); process.exitCode = 1; };
if (process.argv[1] === fileURLToPath(import.meta.url)) {
if (!SOCK || !HOME) { console.error('QA_SOCK and QA_HOME needed'); process.exit(2); }
const [cmd, ...rest] = process.argv.slice(2);
const c = await connect();
try {
  if (cmd === 'call') {
    const r = await c.call(rest[0], rest[1] ? JSON.parse(rest[1]) : {});
    console.log(JSON.stringify(r, null, 2));
  } else if (cmd === 'chat') {
    const id = Number(rest[0]);
    const secs = seconds(rest[2] || 240);
    const before = await c.call('chat.state', { id });
    const startCount = itemCount(before);
    await c.call('chat.send', { id, text: rest[1] });
    const { st, asks, timedOut } = await waitTurn(c, id, secs, rest[3] || 'deny', startCount + 1);
    console.log(`--- status=${st.status} asks=${asks.length} cost=${st.cost_usd}`);
    for (const it of (st.items || []).slice(Math.max(0, startCount - (st.left_out ?? 0)))) console.log(fmtItem(it));
    if (timedOut) timeout(st, secs);
  } else if (cmd === 'wait') {
    const id = Number(rest[0]);
    const secs = seconds(rest[1] || 240);
    const { st, asks, timedOut } = await waitTurn(c, id, secs, rest[2] || 'deny', 0);
    console.log(`--- status=${st.status} asks=${asks.length} mode=${st.mode} add_dirs=${JSON.stringify(st.add_dirs)}`);
    for (const it of st.items || []) console.log(fmtItem(it));
    if (timedOut) timeout(st, secs);
  } else if (cmd === 'state') {
    const st = await c.call('chat.state', { id: Number(rest[0]) });
    console.log(JSON.stringify(st, null, 2));
  }
} catch (e) {
  console.log('ERROR', e.message);
  process.exitCode = 1;
} finally {
  c.close();
}
}
