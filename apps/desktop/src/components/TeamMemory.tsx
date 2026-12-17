// A teammate's Memory tab (X133): the two files every chat starts with,
// what the last night changed, the daily log and the topic notes; and the
// dialog that shows a file, edits it, or puts an earlier night back.
import { ChevronRight } from "lucide-react";
import { useEffect, useRef, useState } from "react";
import { rpc } from "../lib/daemon";
import type { MemoryHit, Teammate } from "../lib/protocol";
import { useStore } from "../lib/store";
import { MEMORY_LIMIT, afterSave, type FileRead, type MemoryRow, charCount, dayOf, editable, fileNote, fits, mayEdit, memoryRows, nightDiff } from "../lib/teamMemory";
import { loadMemory, openWiki, readMemory, restoreMemory, saveMemory, searchMemory, teamOf, useTeam } from "../lib/teamStore";
import { listWiki, pageCount } from "../lib/teamWiki";
import { Card, Row, Section } from "./settings/controls";
import { Button, Dialog, inputCls, selectCls } from "./ui";

function Files({ rows, onOpen, none }: { rows: MemoryRow[]; onOpen: (path: string) => void; none: string }) {
  return (
    <Card>
      {rows.map((r) => (
        <button key={r.path} type="button" data-memory={r.path} className="flex items-center gap-3 px-4 py-3 text-left hover:bg-hover" onClick={() => onOpen(r.path)}>
          <span className="ui-text-13 min-w-0 flex-1 truncate">{r.label}</span>
          <span className="ui-text-12 shrink-0 text-muted">{r.sub}</span>
        </button>
      ))}
      {rows.length === 0 && <Row label={none} />}
    </Card>
  );
}

export function Memory({ host, t }: { host: string; t: Teammate }) {
  const overview = useTeam((s) => s.memory[t.id]);
  const [query, setQuery] = useState("");
  const [hits, setHits] = useState<MemoryHit[] | null>(null);
  const [current, setCurrent] = useState<string | null>(null);
  useEffect(() => void loadMemory(host, t.id), [host, t.id]);
  const [wikiPages, setWikiPages] = useState<{ n: number; more: boolean } | null>(null);
  useEffect(() => {
    let live = true;
    listWiki((m, p) => rpc(host, m, p), t.workspace).then(
      (l) => live && setWikiPages({ n: l.pages.length, more: l.more }),
      () => live && setWikiPages(null),
    );
    return () => void (live = false);
  }, [host, t.workspace]);
  // What the last night changed is read against the file as it is now.
  useEffect(() => {
    let live = true;
    if (overview?.last_night != null) void readMemory(host, t.id, "MEMORY.md").then((r) => live && setCurrent(r.state === "read" ? r.text : null));
    else setCurrent(null);
    return () => void (live = false);
  }, [host, t.id, overview]);
  useEffect(() => {
    const q = query.trim();
    if (!q) return setHits(null);
    let live = true;
    const timer = setTimeout(() => void searchMemory(host, t.id, q).then((found) => live && setHits(found)), 200);
    return () => {
      live = false;
      clearTimeout(timer);
    };
  }, [host, t.id, query]);
  const open = (path: string) => useStore.setState({ dialog: { kind: "memory", host, teammate: t.id, path } });
  const now = new Date();
  const rows = overview ? memoryRows(overview, dayOf(now), dayOf(now, 1)) : null;
  const diff = overview?.last_night != null && current != null ? nightDiff(overview.last_night, current) : null;
  const night = overview?.nights[0];
  return (
    <aside aria-label="Memory" className="flex min-h-0 flex-1 flex-col gap-5 overflow-y-auto p-4">
      <input aria-label="Search memory" className={inputCls} placeholder={`Search ${t.name}'s memory`} value={query} onChange={(e) => setQuery(e.target.value)} />
      <Card>
        <button type="button" data-team-wiki className="flex items-center gap-3 px-4 py-3 text-left hover:bg-hover" onClick={() => openWiki(host, t.workspace, { from: { id: t.id, tab: "Memory" } })}>
          <span className="ui-text-13 min-w-0 flex-1 truncate">Team wiki</span>
          {wikiPages && <span className="ui-text-12 shrink-0 text-muted">{pageCount(wikiPages.n, wikiPages.more)}</span>}
          <ChevronRight size={14} className="shrink-0 text-faint" />
        </button>
      </Card>
      {hits ? (
        <Section title="Found" hint={hits.length === 0 ? "Nothing found." : undefined}>
          {hits.length > 0 && (
            <Card>
              {hits.map((h) => (
                <button key={`${h.path}:${h.line}`} type="button" data-hit={h.path} className="flex flex-col gap-[3px] px-4 py-3 text-left hover:bg-hover" onClick={() => open(h.path)}>
                  <span className="ui-text-13 leading-snug">{h.text}</span>
                  <span className="ui-text-12 text-muted">{`${h.path}:${h.line}`}</span>
                </button>
              ))}
            </Card>
          )}
        </Section>
      ) : (
        rows && (
          <>
            <Section title="Always loaded" hint={`Every chat of ${t.name} starts with these two files.`}>
              <Files rows={rows.always} onOpen={open} none="No files" />
            </Section>
            {diff && night && (diff.added.length > 0 || diff.removed.length > 0) && (
              <Section title="Last night" hint={`What ${t.name} changed in MEMORY.md from the day's log.`}>
                <Card>
                  <div aria-label="Last night's changes" className="flex flex-col gap-1 px-4 py-3">
                    {diff.added.map((l) => (
                      <span key={`+${l}`} className="ui-text-12 leading-snug text-[#7ec699]">{`+ ${l}`}</span>
                    ))}
                    {diff.removed.map((l) => (
                      <span key={`-${l}`} className="ui-text-12 leading-snug text-muted line-through">{`− ${l}`}</span>
                    ))}
                  </div>
                </Card>
                <div>
                  <Button size="sm" onClick={() => void restoreMemory(host, t.id, night)}>
                    Undo
                  </Button>
                </div>
              </Section>
            )}
            <Section title="Daily log" hint={`What ${t.name} noted while working. The night reads it.`}>
              <Files rows={rows.logs} onOpen={open} none="Nothing logged yet" />
            </Section>
            <Section title="Topic notes" hint={`Longer notes ${t.name} reads when a task needs them.`}>
              <Files rows={rows.notes} onOpen={open} none="No notes yet" />
            </Section>
          </>
        )
      )}
    </aside>
  );
}

export function MemoryDialog({ host, teammate, path }: { host: string; teammate: string; path: string }) {
  const close = () => useStore.setState({ dialog: null });
  const t = useTeam((s) => teamOf(s, host).find((m) => m.id === teammate));
  const nights = useTeam((s) => s.memory[teammate]?.nights);
  const [file, setFile] = useState<FileRead>({ state: "reading" });
  const [text, setText] = useState("");
  const [saving, setSaving] = useState(false);
  // What the editor holds at the moment a save ends; null once this dialog is gone.
  const open = useRef<{ path: string; text: string } | null>(null);
  open.current = { path, text };
  useEffect(() => () => void (open.current = null), []);
  const [night, setNight] = useState("");
  const [earlier, setEarlier] = useState<FileRead>({ state: "reading" });
  useEffect(() => {
    let live = true;
    void readMemory(host, teammate, path).then((read) => {
      if (!live) return;
      setFile(read);
      if (read.state === "read") setText(read.text);
    });
    return () => void (live = false);
  }, [host, teammate, path]);
  useEffect(() => {
    let live = true;
    setEarlier({ state: "reading" });
    if (night) void readMemory(host, teammate, `history/${night}/MEMORY.md`).then((read) => live && setEarlier(read));
    return () => void (live = false);
  }, [host, teammate, night]);
  if (!t) return null;
  const edits = editable(path);
  const note = fileNote(path, t.name);
  const history = path === "MEMORY.md" ? (nights ?? []) : [];
  const saved = file.state === "read" ? file.text : null;
  const shownRead = night ? earlier : file;
  const shown = night ? (earlier.state === "read" ? earlier.text : "") : text;
  const name = path.split("/").pop();
  const save = (sent: string) => {
    setSaving(true);
    void saveMemory(host, teammate, path, sent).then((ok) => {
      if (!open.current) return;
      setSaving(false);
      if (!ok) return;
      const after = afterSave({ path, text: sent }, open.current);
      if (after === "gone") return;
      if (after === "done") close();
      else setFile({ state: "read", text: sent });
    });
  };
  return (
    <Dialog
      title={`${t.name} · ${path}`}
      width={620}
      onClose={close}
      footer={
        <>
          {history.length > 0 && (
            <select aria-label="Version" className={selectCls} style={{ width: 230 }} value={night} onChange={(e) => setNight(e.target.value)}>
              <option value="">Now</option>
              {history.map((d) => (
                <option key={d} value={d}>{`Before the night of ${d}`}</option>
              ))}
            </select>
          )}
          {edits && !night && <span aria-label="Size" className={fits(text) ? "ui-text-12 whitespace-nowrap text-muted" : "ui-text-12 whitespace-nowrap text-[#e5484d]"}>{`${charCount(text).toLocaleString("en-US")} / ${MEMORY_LIMIT.toLocaleString("en-US")}`}</span>}
          <span className="flex-1" />
          <Button variant="ghost" onClick={close}>
            {edits ? "Cancel" : "Close"}
          </Button>
          {night ? (
            <Button variant="primary" onClick={() => void restoreMemory(host, teammate, night).then((ok) => ok && close())}>
              Restore
            </Button>
          ) : (
            edits && (
              <Button variant="primary" disabled={saving || !mayEdit(path, file) || text === saved || !fits(text)} onClick={() => save(text)}>
                {saving ? "Saving…" : "Save"}
              </Button>
            )
          )}
        </>
      }
    >
      <div className="flex flex-col gap-3 p-4">
        {note && <p className="ui-text-12 m-0 leading-snug text-muted">{note}</p>}
        {shownRead.state === "failed" && <p className="ui-text-12 m-0 leading-snug text-[#e5484d]">{`${name} could not be read.`}</p>}
        <textarea aria-label={path} className={`${inputCls} h-[44vh] resize-none font-mono leading-relaxed`} disabled={file.state !== "read"} readOnly={!edits || !!night} value={shown} onChange={(e) => setText(e.target.value)} />
      </div>
    </Dialog>
  );
}
