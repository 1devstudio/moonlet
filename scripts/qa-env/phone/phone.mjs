// phone.mjs: drives the phone server (phone-server.mjs) for qa-env.sh.
//   node phone.mjs pair <phone> <moonlet://pair url>  pairs through the Pair screen (a new phone if needed)
//   node phone.mjs stubtest <phone>                    the phone's opener stub must record and drop a URL
//   node phone.mjs run <phone> <code>                  any code, as phone-server's POST /run
// Env: QA_ROOT, QA_PHONE_PORT, QA_LISTENER_PORT.
import fs from 'node:fs';
const [cmd, phone, arg] = process.argv.slice(2);
async function run(code) {
  const token = fs.readFileSync(`${process.env.QA_ROOT}/phone-token`, 'utf8');
  const r = await fetch(`http://127.0.0.1:${process.env.QA_PHONE_PORT}/run`, { method: 'POST', headers: { 'x-qa-token': token }, body: JSON.stringify({ phone, code }) });
  if (r.status === 403) throw new Error('the phone server refused: wrong or missing <run>/phone-token');
  const j = await r.json();
  if (j.err) throw new Error(j.err);
  return j.ok;
}
const shots = `${process.env.QA_ROOT}/shots`;
if (cmd === 'pair') {
  // Pairs as a person would: paste the link on the Pair screen, tap Pair.
  const out = await run(`
    if (!phones[${JSON.stringify(phone)}]) await newPhone(${JSON.stringify(phone)});
    const ph = phones[${JSON.stringify(phone)}]; const pg = ph.page; await sleep(1500);
    if (!(await pg.getByPlaceholder(/moonlet:\\/\\/pair/).count())) { await pg.getByText(/Paste the link/).first().tap().catch(() => {}); await sleep(800); }
    await pg.getByPlaceholder(/moonlet:\\/\\/pair/).fill(${JSON.stringify(arg)});
    await pg.screenshot({ path: ${JSON.stringify(`${shots}/${phone}-pair-link-pasted.png`)} });
    await pg.getByRole('button', { name: 'Pair', exact: true }).tap();
    // The bridge dials (up to 5 s an address) and authenticates (up to 10 s) before the pair reply sets deviceId.
    for (let i = 0; i < 100 && !ph.deviceId; i++) await sleep(250);
    await sleep(1000);
    await pg.screenshot({ path: ${JSON.stringify(`${shots}/${phone}-paired.png`)} });
    return { dev: ph.deviceId ?? null };`);
  console.log(JSON.stringify(out));
  process.exit(out.dev ? 0 : 1);
} else if (cmd === 'stubtest') {
  const url = `http://127.0.0.1:${process.env.QA_LISTENER_PORT}/STUB-TEST-${phone}`;
  const out = await run(`
    const ph = phones[${JSON.stringify(phone)}];
    const r = await ph.page.evaluate((u) => window.__TAURI_INTERNALS__.invoke('plugin:opener|open_url', { url: u }).then((r) => 'resolved ' + JSON.stringify(r), (e) => 'rejected ' + e), ${JSON.stringify(url)});
    return { r, opened: ph.opened.map((o) => o.args && o.args.url) };`);
  await new Promise((res) => setTimeout(res, 500));
  const heard = fs.readFileSync(`${process.env.QA_ROOT}/logs/listener.log`, 'utf8').includes(`/STUB-TEST-${phone} `);
  const ok = out.r === 'resolved null' && out.opened.includes(url) && !heard;
  console.log(`invoke: ${out.r} | stub recorded: ${JSON.stringify(out.opened)} | listener saw it: ${heard}`);
  console.log(`${phone} opener stub: ${ok ? 'PASS' : 'FAIL'}`);
  process.exit(ok ? 0 : 1);
} else if (cmd === 'run') {
  console.log(JSON.stringify(await run(arg), null, 2));
} else {
  console.error('usage: phone.mjs pair <phone> <url> | stubtest <phone> | run <phone> <code>');
  process.exit(2);
}
