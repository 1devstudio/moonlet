// Purge (X142 10b): asks before a page, the copies of one that is gone, or the
// whole wiki leaves every host, and says why when it did not go.
import { useEffect, useRef, useState } from "react";
import type { WikiList } from "../lib/protocol";
import { errorMessage, errorToast } from "../lib/store";
import { type Purge, purgeConfirmed, purgeOf, purgeWords } from "../lib/teamWiki";
import { Alert } from "./WikiParts";
import { ConfirmDialog, Field, inputCls } from "./ui";

/** `path` is what was picked, null for the whole wiki; `sync` is what
 *  the sync line shows. While it is open the
 *  dialog follows the list: a page back at the path of its copies is what is
 *  purged then, and a host that goes offline is named. */
export function PurgeDialog({ list, sync, path, workspace, onPurge, onClose }: { list: WikiList; sync: Pick<WikiList, "sync" | "offline_hosts">; path: string | null; workspace: string; onPurge: (p: Purge) => Promise<void>; onClose: () => void }) {
  const [typed, setTyped] = useState("");
  const [running, setRunning] = useState<Purge | null>(null);
  const [error, setError] = useState<string | null>(null);
  const now = purgeOf(list, path);
  // Gone from the list since: what was asked about stays the question.
  const [last, setLast] = useState(now);
  useEffect(() => {
    if (now) setLast(now);
    // `now` is made anew from these each time.
  }, [list, path]);
  const open = useRef(true);
  useEffect(() => {
    open.current = true;
    return () => void (open.current = false);
  }, []);
  const purge = running ?? now ?? last;
  if (!purge) return null;
  const words = purgeWords(purge, workspace, sync);
  const go = () => {
    setRunning(purge);
    setError(null);
    onPurge(purge).catch((e) => {
      // Closed while it ran: the dialog can't say it any more.
      if (!open.current) return errorToast(e);
      setError(errorMessage(e));
      setRunning(null);
    });
  };
  return (
    <ConfirmDialog
      title={words.title}
      message={words.offline ? `${words.body}\n\n${words.offline}` : words.body}
      action={running ? "Purging…" : words.action}
      variant="danger"
      start={purge.kind === "wiki" ? "field" : "cancel"}
      off={!purgeConfirmed(purge, workspace, typed)}
      busy={running !== null}
      onConfirm={go}
      onCancel={onClose}
    >
      {purge.kind === "wiki" && (
        <div className="mt-3">
          <Field label={`Type "${workspace}" to confirm`}>
            <input autoFocus data-first type="text" autoComplete="off" autoCorrect="off" autoCapitalize="off" spellCheck={false} disabled={running !== null} className={inputCls} value={typed} onChange={(e) => setTyped(e.target.value)} />
          </Field>
        </div>
      )}
      {error && (
        <div className="mt-3">
          <Alert tone="error" title={words.failed}>
            {error}
          </Alert>
        </div>
      )}
    </ConfirmDialog>
  );
}
