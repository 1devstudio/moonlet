// Workspace settings › Team wiki (X142 12) and team sync (X127): the switches
// that sync the workspace's wiki, and its team, between the account's hosts.
// They apply at once, outside the page's Save bar; what they say and who may
// use them is lib/wikiSync.
import { useCallback, useEffect, useId, useRef, useState } from "react";
import { useCloud } from "../../lib/cloudStore";
import { askConfirm } from "../../lib/confirm";
import { rpc } from "../../lib/daemon";
import { M, type WikiList, type WorkerInfo } from "../../lib/protocol";
import { goSettings } from "../../lib/settingsNavigation";
import { errorMessage, toast, useStore } from "../../lib/store";
import { listWiki } from "../../lib/teamWiki";
import { type SyncKind, centralHere, otherHosts, switchFailed, switchQuestion, syncRow } from "../../lib/wikiSync";
import { Button } from "../ui";
import { Row, Switch } from "./controls";

export function WikiSyncRow({ host, id, workspace }: { host: string; id: string; workspace: string }) {
  const account = useStore((s) => s.accounts[host]);
  const label = useStore((s) => s.hosts[host]?.label ?? host);
  const centralHost = useStore((s) => centralHere(host, id, s));
  const cloud = useCloud((s) => (s.host === host ? s.machines : null));
  const [list, setList] = useState<WikiList | null>(null);
  const [linked, setLinked] = useState<WorkerInfo[] | null>(null);
  const [running, setRunning] = useState(false);

  // A later read's answer is the newer one.
  const reads = useRef(0);
  const read = useCallback(async () => {
    const n = ++reads.current;
    const [l, w] = await Promise.all([listWiki((method, params) => rpc(host, method, params), id).catch(() => null), rpc<WorkerInfo[]>(host, M.workerList).catch(() => null)]);
    if (n !== reads.current) return;
    setLinked(w);
    // A read that failed leaves what was last said.
    if (l) setList(l);
  }, [host, id]);
  useEffect(() => {
    setList(null);
    setLinked(null);
    void read();
    const timer = setInterval(() => void read(), 10_000);
    return () => {
      clearInterval(timer);
      // What is on its way is of a page left.
      reads.current++;
    };
  }, [read]);

  const others = linked && list && otherHosts(linked, cloud?.machines ?? [], list);
  const rows = { wiki: syncRow({ list, account, host: label, others }, "wiki"), team: syncRow({ list, account, host: label, others }, "team") };

  // Disabled while it runs, the switch loses the focus: it gets it back.
  const from = useRef<Element | null>(null);
  useEffect(() => {
    if (running || !from.current) return;
    if (document.activeElement === document.body && from.current instanceof HTMLElement) from.current.focus();
    from.current = null;
  }, [running]);

  const change = async (kind: SyncKind, on: boolean) => {
    const at = document.activeElement;
    if (!(await askConfirm(switchQuestion(on, workspace, list ?? {}, kind)))) return;
    from.current = at;
    setRunning(true);
    try {
      await rpc(host, kind === "team" ? "team.set_sync" : "team.set_files", { workspace: id, enabled: on });
      // Taken: shown at once. A read asked for before it would say the old state.
      reads.current++;
      setList((l) => l && { ...l, ...(kind === "team" ? { team_sync: on } : { team_files: on }) });
      void read();
    } catch (e) {
      toast(switchFailed(on, errorMessage(e), kind), "error");
    } finally {
      setRunning(false);
    }
  };

  return (
    <>
      <SyncRow kind="wiki" setting="ws-wiki-sync" label="Sync the wiki between hosts" row={rows.wiki} centralHost={centralHost} id={id} running={running} onChange={(on) => void change("wiki", on)} />
      <SyncRow kind="team" setting="ws-team-sync" label="Sync the team between hosts" row={rows.team} centralHost={centralHost} id={id} running={running} onChange={(on) => void change("team", on)} />
    </>
  );
}

/** One switch: its state, why it can't be used, and the way to the central host that can. */
function SyncRow({ setting, label, row, centralHost, id, running, onChange }: { kind: SyncKind; setting: string; label: string; row: ReturnType<typeof syncRow>; centralHost: string | null; id: string; running: boolean; onChange: (on: boolean) => void }) {
  const labelId = useId();
  const hintId = useId();
  return (
    <Row setting={setting} label={label} labelId={labelId} hint={row.hint} hintId={hintId}>
      <span className="flex items-center gap-3">
        {row.central && centralHost && (
          <Button size="sm" variant="ghost" onClick={() => void goSettings({ page: "workspace", host: centralHost, id, focus: setting })}>
            Open on {row.central}
          </Button>
        )}
        <Switch on={row.on} onChange={onChange} labelledBy={labelId} describedBy={row.hint ? hintId : undefined} disabled={row.disabled || running} />
      </span>
    </Row>
  );
}
