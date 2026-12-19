// Installs, once per page: console error/warn + window errors capture, and an IPC stub (window.fetch) that records and drops plugin:opener / plugin:shell calls.
import * as wd from './wd.mjs';
export async function hook() {
  return wd.ex(`
    if (!window.__qa) {
      window.__qa = { errs: [], opened: [], invokes: [] };
      for (const k of ['error','warn']) { const o = console[k].bind(console); console[k] = (...a) => { window.__qa.errs.push(k+': '+a.map(x => { try { return x instanceof Error ? x.stack||x.message : typeof x==='string'?x:JSON.stringify(x); } catch { return String(x); } }).join(' ').slice(0,500)); o(...a); }; }
      window.addEventListener('error', e => window.__qa.errs.push('onerror: '+e.message+' @'+e.filename+':'+e.lineno));
      window.addEventListener('unhandledrejection', e => window.__qa.errs.push('unhandled: '+String(e.reason && (e.reason.message||e.reason))));
    }
    if (!window.__qaFetch) {
      const of = window.fetch.bind(window); window.__qaFetch = of;
      window.fetch = (input, init) => {
        const u = decodeURIComponent(String(input && input.url || input));
        if (u.includes('plugin:opener') || u.includes('plugin:shell')) {
          let body = init && init.body; try { body = typeof body === 'string' ? body : new TextDecoder().decode(body); } catch {}
          window.__qa.opened.push({ cmd: u.replace(/^.*?(plugin:[^?]*).*$/, '$1'), body: String(body).slice(0, 300), t: Date.now() });
          return Promise.resolve(new Response('null', { status: 200, headers: { 'Tauri-Response': 'ok', 'Content-Type': 'application/json' } }));
        }
        if (u.includes('/rpc')) { try { const b = JSON.parse(typeof init.body === 'string' ? init.body : new TextDecoder().decode(init.body)); if (String(b.method).startsWith('team.wiki')) window.__qa.invokes.push({ t: Date.now(), method: b.method, params: b.params }); } catch {} }
        return of(input, init);
      };
      return 'fetch stub installed';
    }
    return 'present';`);
}
export async function qa() { return wd.ex('return window.__qa'); }
