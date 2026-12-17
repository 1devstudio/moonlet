// Workspace settings › Team wiki (X142 12): the switch that syncs the
// workspace's wiki between the account's hosts. It applies at once, outside
// the page's Save bar; what it says and who may use it is lib/wikiSync.
import { useCallback, useEffect, useId, useRef, useState } from "react";
import { useCloud } from "../../lib/cloudStore";
import { askConfirm } from "../../lib/confirm";
import { rpc } from "../../lib/daemon";
import { M, type WikiList, type WorkerInfo } from "../../lib/protocol";
import { goSettings } from "../../lib/settingsNavigation";
import { errorMessage, toast, useStore } from "../../lib/store";
import { listWiki } from "../../lib/teamWiki";
import { centralHere, otherHosts, switchFailed, switchQuestion, syncRow } from "../../lib/wikiSync";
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
  const labelId = useId();
  const hintId = useId();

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

  const row = syncRow({ list, account, host: label, others: linked && list && otherHosts(linked, cloud?.machines ?? [], list) });

  // Disabled while it runs, the switch loses the focus: it gets it back.
  const from = useRef<Element | null>(null);
  useEffect(() => {
    if (running || !from.current) return;
    if (document.activeElement === document.body && from.current instanceof HTMLElement) from.current.focus();
    from.current = null;
  }, [running]);

  const change = async (on: boolean) => {
    const at = document.activeElement;
    if (!(await askConfirm(switchQuestion(on, workspace, list ?? {})))) return;
    from.current = at;
    setRunning(true);
    try {
      await rpc(host, "team.set_files", { workspace: id, enabled: on });
      // Taken: shown at once. A read asked for before it would say the old state.
      reads.current++;
      setList((l) => l && { ...l, team_files: on });
      void read();
    } catch (e) {
      toast(switchFailed(on, errorMessage(e)), "error");
    } finally {
      setRunning(false);
    }
  };

  return (
    <Row setting="ws-wiki-sync" label="Sync the wiki between hosts" labelId={labelId} hint={row.hint} hintId={hintId}>
      <span className="flex items-center gap-3">
        {row.central && centralHost && (
          <Button size="sm" variant="ghost" onClick={() => void goSettings({ page: "workspace", host: centralHost, id, focus: "ws-wiki-sync" })}>
            Open on {row.central}
          </Button>
        )}
        <Switch on={row.on} onChange={(on) => void change(on)} labelledBy={labelId} describedBy={row.hint ? hintId : undefined} disabled={row.disabled || running} />
      </span>
    </Row>
  );
}
