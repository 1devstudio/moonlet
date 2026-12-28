// The switches that sync a workspace's wiki (X142 12) and its team (X127)
// between the account's hosts, in the desktop app's workspace settings: what
// their rows say and who may use them. The daemon refuses everyone else.
import type { ConfirmOptions } from "./confirmOptions";
import type { AccountInfo, WikiList } from "./protocol";
import { withoutBidi } from "./teamWiki";

const named = (host: string | null | undefined) => withoutBidi(host ?? "").trim() || "another host";

/** The row: `hint` is null until the state is known; `central` names the host that can change it, when this one can't. */
export interface SyncRow {
  on: boolean;
  disabled: boolean;
  hint: string | null;
  central: string | null;
}

/** What a switch syncs: the wiki (team files), or the team itself (team sync, X127). */
export type SyncKind = "wiki" | "team";

const switchOf = (l: Pick<WikiList, "team_files" | "team_sync">, kind: SyncKind) => (kind === "team" ? l.team_sync : l.team_files);

/** `host` is the host's label, `others` how many other hosts the account has, null when not known. */
export function syncRow(o: { list: Pick<WikiList, "team_files" | "team_sync" | "team_sync_available" | "sync"> | null; account: Pick<AccountInfo, "central"> | undefined; host: string; others: number | null }, kind: SyncKind = "wiki"): SyncRow {
  const { list, account } = o;
  if (kind === "team" && list?.team_sync_available === false) return { on: false, disabled: true, hint: "Not available yet.", central: null };
  if (list && switchOf(list, kind) === undefined) return { on: false, disabled: true, hint: `Update moonlet on ${named(o.host)} to sync the ${kind}.`, central: null };
  if (!list || !account) return { on: (list && switchOf(list, kind)) ?? false, disabled: true, hint: null, central: null };
  const on = switchOf(list, kind) === true;
  if (account.central !== null) {
    const central = named(account.central);
    const state = !on ? "Off" : list.sync?.state === "offline" ? "On when last linked" : "On";
    return { on, disabled: true, hint: `${state}. Only the central host, ${central}, can change this.`, central };
  }
  const spread = kind === "team" ? "On. Teammates are the same on every linked host of this account." : "On. Pages go to every linked host of this account.";
  const hint = !on ? `Off. Each host keeps its own ${kind === "team" ? "teammates" : "wiki"}.` : o.others === 0 ? "On. No other host is linked yet." : spread;
  return { on, disabled: false, hint, central: null };
}

/** How many other hosts a central host's account has: those linked now, its cloud machines aside, and those offline. */
export const otherHosts = (linked: readonly { name: string }[], cloud: readonly { name: string }[], l: Pick<WikiList, "offline_hosts">) =>
  linked.filter((w) => !cloud.some((m) => m.name === w.name)).length + (l.offline_hosts?.length ?? 0);

/** The host this app reaches the central host of `host`'s account as, when it is connected and has workspace `id`. */
export function centralHere(
  host: string,
  id: string,
  s: { hosts: Record<string, { status: string }>; accounts: Record<string, Pick<AccountInfo, "account" | "central">>; workspaces: Record<string, readonly { id: string }[]> },
): string | null {
  const account = s.accounts[host]?.account;
  const is = (h: string) => h !== host && s.hosts[h].status === "connected" && s.accounts[h]?.central === null && s.accounts[h].account === account && !!s.workspaces[h]?.some((w) => w.id === id);
  return Object.keys(s.hosts).find(is) ?? null;
}

/** The item under a purge disabled because this host is a member: it opens the wiki on the central host, which can purge. `there` is that host as this app reaches it (`centralHere`). */
export function openOnCentral(l: Pick<WikiList, "team_files">, account: Pick<AccountInfo, "central"> | undefined, there: string | null): { label: string; host: string } | null {
  if (there === null || l.team_files === false || !account || account.central === null) return null;
  return { label: `Open on ${named(account.central)}`, host: there };
}

/** Whose wiki the page shows, when it is not this Mac's. */
export const otherHostShown = (host: string, label: string | undefined): string | null => (host === "local" ? null : withoutBidi(label ?? "").trim() || host);

/** The accessible name of the Wiki page's header. */
export const wikiLabel = (on: string | null) => (on === null ? "Wiki" : `Wiki on ${on}`);

/** Whether the wiki shown is the sidebar's workspace's, on its host or on another host of the same account. */
export function sameWiki(wiki: { host: string; workspace: string } | null, row: { host: string; id: string }, accounts: Record<string, Pick<AccountInfo, "account">>): boolean {
  if (wiki?.workspace !== row.id) return false;
  const account = accounts[row.host]?.account;
  return wiki.host === row.host || (account !== undefined && accounts[wiki.host]?.account === account);
}

/** What is asked before the wiki, or the team, of `workspace` starts (`on`) or stops syncing; plain text, as names are typed by people. Only a central host asks, so the hosts away are its members. */
export function switchQuestion(on: boolean, workspace: string, l: Pick<WikiList, "offline_hosts">, kind: SyncKind = "wiki"): ConfirmOptions {
  if (kind === "team") return teamQuestion(on, workspace);
  if (on) {
    return {
      title: `Sync the wiki of ${workspace}?`,
      message:
        "All its pages, and later changes, go to every linked host of this account, including hosts you link later. Teammates on those hosts can read and change them. Cloud machines don't get them.\n\nIf a page differs between hosts, one version is kept and the other is set aside.",
      action: "Turn on sync",
      start: "cancel",
    };
  }
  const away = l.offline_hosts ?? [];
  const offline =
    away.length > 1
      ? `${away.length} hosts are offline. They stop syncing, and carry out those purges, when they're back.`
      : away.length === 1
        ? `${named(away[0].host)} is offline. It stops syncing, and carries out those purges, when it's back.`
        : null;
  return {
    title: `Stop syncing the wiki of ${workspace}?`,
    message: [
      "Pages already on each host stay there. From then on, changes stay on the host where they're made.",
      "To remove pages from other hosts, purge them before you turn this off. Purges you already made are still carried out on every host.",
      offline,
    ]
      .filter((p) => p !== null)
      .join("\n\n"),
    action: "Turn off sync",
    start: "cancel",
  };
}

/** Team sync's questions (X127): on, what a teammate wrote, pasted secrets included, then reaches every Mac. */
function teamQuestion(on: boolean, workspace: string): ConfirmOptions {
  if (on) {
    return {
      title: `Sync the team of ${workspace}?`,
      message: `Each host's teammates of ${workspace}, with their profiles, routines and memory, become the same on every linked host of this account, including hosts you link later. Each teammate still runs on one host, its home.\n\nWhat a teammate wrote into its folder, pasted secrets included, then reaches every Mac. Cloud machines don't get it.`,
      action: "Turn on sync",
      start: "cancel",
    };
  }
  return {
    title: `Stop syncing the team of ${workspace}?`,
    message: "Each host keeps the teammates it runs, as its own. The others are no longer listed there, and their folders stay on disk.",
    action: "Turn off sync",
    start: "cancel",
  };
}

/** The toast when the daemon did not take the switch. */
export const switchFailed = (on: boolean, reason: string, kind: SyncKind = "wiki") => `Couldn't turn ${on ? "on" : "off"} ${kind} sync: ${reason}`;
