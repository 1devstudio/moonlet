// seed-lib.mjs: the parts of seed.mjs that need no daemon.

// A page's bytes: a string or { text } with "{{listener}}" replaced by the listener's
// URL, or { base64 } for bytes as they are, such as a page that is not UTF-8.
export function pageBytes(page, listener) {
  const p = typeof page === 'string' ? { text: page } : page;
  if ((p.text === undefined) === (p.base64 === undefined)) throw new Error('a page has either text or base64');
  if (p.text !== undefined) return Buffer.from(p.text.replaceAll('{{listener}}', listener));
  if (!/^(?:[A-Za-z0-9+/]{4})*(?:[A-Za-z0-9+/]{2}==|[A-Za-z0-9+/]{3}=)?$/.test(p.base64)) throw new Error('a page\'s base64 is not base64');
  return Buffer.from(p.base64, 'base64');
}

// The URLs in a page's bytes, read as Latin-1 so that bytes that are not UTF-8 hide none.
// A scheme is a scheme in any case: HTTPS://x is as much a link as https://x.
export const urlsIn = (bytes) => bytes.toString('latin1').match(/https?:\/\/[^\s)"'>]+|mailto:[^\s)]+/gi) ?? [];

// session.create's params for a seed session { key, project, ...rest }: rest (name,
// branch, agent, prompt…) as given, on that workspace's project of that name. The
// workspace and project checked here are the ones used: rest cannot name others.
export function sessionParams({ key, project, ...rest }, workspaceId, projects) {
  if (!Object.hasOwn(projects, project)) throw new Error(`session ${key}: ${project} is not a project of this workspace`);
  return { ...rest, workspace_id: workspaceId, project_id: projects[project] };
}

// Every key of a seed, checked in the order seed.mjs will record them, before anything is
// created: a seed that fails on a key leaves nothing behind in the daemon.
export function checkKeys(seed) {
  const ids = Object.create(null);
  for (const ws of seed.workspaces ?? []) {
    addId(ids, ws.key, '');
    addId(ids, `S${ws.key}`, '');
    for (const { key } of ws.teammates ?? []) addId(ids, key, '');
    for (const { key } of ws.sessions ?? []) addId(ids, key, '');
  }
}

// Records a seeded id under its key for ids.sh, refusing a key used twice (a teammate
// "SA" would hide workspace A's section) and one that is not a shell variable name.
export function addId(ids, key, id) {
  if (typeof key !== 'string' || !/^[A-Za-z_][A-Za-z0-9_]*$/.test(key)) throw new Error(`key ${key} is not a shell name`);
  if (Object.hasOwn(ids, key)) throw new Error(`key ${key} is used twice`);
  ids[key] = id;
}
