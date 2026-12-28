// The team wiki on the phone (X142 phase 5): the list, search and a read-only
// page. Grouping, titles, ages and search lines come from the desktop's
// teamWiki.ts. Titles and search lines are teammate-written: text in <bdi>.
import { type ReactNode, useEffect, useLayoutEffect, useMemo, useRef, useState } from "react";
import { AlertTriangle, BookmarkCheck, BookOpen, ChevronLeft, ChevronRight, Clock, GitCompare, RefreshCw, Search, Server, Users, X } from "lucide-react";
import { openUrl } from "@tauri-apps/plugin-opener";
import { DaemonError, rpc } from "@desktop/lib/daemon";
import { markParts } from "@desktop/lib/artifacts";
import { openableUrl, renderWikiMarkdown } from "@desktop/lib/markdown";
import type { WikiHits, WikiList, WikiPage, WikiSetAside, WikiText } from "@desktop/lib/protocol";
import { BAD_NAME_HINT, type MissingCopy, type WikiCall, askAgainIn, badNameLabel, badNames, changedLine, copiesOf, copiesOfMissing, copyLabel, copyPage, copyPath, copyRow, hitGroups, isStale, type ListAgain, listAgain, type OpenRead, latestLine, listAgainAfterFailure, listWiki, longDate, middleCut, missingCopyLabel, permanentLine, readerStaleSince, pageTitle, readWikiPage, searchLine, searchNote, searchWiki, shortAge, splitAtHistory, unavailableLine, visibleName, wikiGroups, wikiLink, withoutMarker } from "@desktop/lib/teamWiki";
import { useSyncLine } from "@desktop/lib/useSyncLine";
import { ProjectMarkView } from "@desktop/components/SessionRowView";
import { type Screen, showScreen, useApp } from "../lib/app";
import { errorText } from "../lib/busy";
import { useNow } from "../lib/now";
import { backFromCopy, backLabel, hitLabel, hostTrouble, keptVersion, offersWiki, voiceOverLabel, shownTitle, wikiRowText, withoutTitle } from "../lib/wiki";
import { Btn, cx } from "../components/ui";

type WikiScreenRef = Extract<Screen, { kind: "wiki" }>;

const callOn =
  (host: string): WikiCall =>
  (method, params) =>
    rpc(host, method, params);

/** The last list read per host and workspace, shown at once while it is read again. */
const lists = new Map<string, WikiList>();

/** A workspace's wiki list: the one kept, then read again; with `kept`, a list
 *  already read is used as it is (a page needs only its title and History day);
 *  with `watch`, asked for again while it shows (`askAgainIn`), as the sync line
 *  and the marks come and go. */
export function useWikiList(host: string, workspace: string, { kept = false, open = null, watch = false }: { kept?: boolean; open?: OpenRead | null; watch?: boolean } = {}) {
  const key = `${host}/${workspace}`;
  const [list, setList] = useState<WikiList | null>(() => lists.get(key) ?? null);
  const [failed, setFailed] = useState<{ text: string; code: string } | null>(null);
  const [round, setRound] = useState(0);
  useEffect(() => {
    if (kept && lists.has(key)) return;
    let live = true;
    setFailed(null);
    listWiki(callOn(host), workspace).then(
      (l) => {
        lists.set(key, l);
        if (live) setList(l);
      },
      (e) => live && setFailed({ text: errorText(e), code: e instanceof DaemonError ? e.code : "failed" }),
    );
    return () => void (live = false);
  }, [host, workspace, key, round, kept]);
  // A page the host has not indexed yet shows its file name: ask again,
  // less often, until it is read or 2 minutes pass (5f), a failed ask
  // included; opening the wiki again starts again.
  const again = useRef<{ for: WikiList; open: string; next: ListAgain | null; last: ListAgain | null } | null>(null);
  const [failedAsks, setFailedAsks] = useState(0);
  const openKey = open ? `${open.path}\n${open.changed}` : "";
  useEffect(() => {
    if (!list) return;
    if (again.current?.for !== list || again.current.open !== openKey) {
      // `last` outlives a wait given up on: a list read for the sync line does not start it again.
      const last = again.current?.next ?? again.current?.last ?? null;
      const next = listAgain(list, last, Date.now(), open);
      again.current = { for: list, open: openKey, next, last: next ?? last };
    }
    const next = again.current.next;
    const delay = watch ? askAgainIn(list, next) : next?.delay;
    if (delay === undefined) return;
    let live = true;
    const t = setTimeout(
      () =>
        listWiki(callOn(host), workspace).then(
          (l) => {
            lists.set(key, l);
            if (!live) return;
            setList(l);
            // Read after all: an earlier failure no longer stands in its place.
            setFailed(null);
          },
          () => {
            if (!live || !again.current) return;
            if (next) again.current.next = listAgainAfterFailure(next, Date.now());
            setFailedAsks((n) => n + 1);
          },
        ),
      delay,
    );
    return () => {
      live = false;
      clearTimeout(t);
    };
    // `open` is read through `openKey`.
  }, [list, host, workspace, key, failedAsks, openKey, watch]);
  return {
    list,
    error: failed?.text ?? null,
    offered: offersWiki({ listed: list !== null, errorCode: failed?.code ?? null }),
    reload: () => {
      again.current = null;
      setRound((r) => r + 1);
    },
  };
}

/** Room under the content, above the home indicator. */
const BELOW = { paddingBottom: "calc(2rem + var(--safe-bottom))" };

/** The phone's box of rows, as a teammate's page draws them. */
const Box = ({ children, label }: { children: ReactNode; label?: string }) => (
  <div role={label ? "group" : undefined} aria-label={label} className="flex flex-col scaled-text:shrink-0 overflow-hidden rounded-[12px] border border-border bg-panel [&>*+*]:border-t [&>*+*]:border-border">
    {children}
  </div>
);

const Stale = () => <span className="flex-none rounded-full border border-border-strong px-1.5 ui-text-11.5 leading-[calc(18px*var(--ui-scale,1))] text-muted">Stale</span>;

function Marked({ text, query }: { text: string; query: string }) {
  return <bdi>{markParts(text, query).map((part, i) => (part.mark ? <mark key={i} className="bg-transparent font-semibold text-accent-2">{part.text}</mark> : part.text))}</bdi>;
}

const TwoHosts = () => (
  <span className="flex flex-none items-center gap-1 rounded-full border border-border-strong px-1.5 ui-text-11.5 leading-[calc(18px*var(--ui-scale,1))] whitespace-nowrap text-muted">
    <GitCompare size={11} />2 hosts
  </span>
);

/** A path as plain text on one line, cut in the middle so its file name shows. */
function CutPath({ path }: { path: string }) {
  const [start, end] = middleCut(visibleName(path));
  return (
    <span className="flex min-w-0 ui-text-15 leading-snug large-text:flex-wrap">
      {start && <bdi className="truncate">{start}</bdi>}
      <bdi className="max-w-full flex-none [overflow-wrap:anywhere]">{end}</bdi>
    </span>
  );
}

/** A name no host sends: text alone, as it may be a planted link. Nothing opens it or follows its path. */
function BadNameRow({ name, label, hint }: { name: string; label: string; hint: string }) {
  return (
    <div className="flex min-h-[46px] flex-col justify-center gap-0.5 px-3.5 py-2">
      <span className="sr-only">{label}</span>
      <span aria-hidden="true" className="flex flex-wrap items-center gap-x-3 gap-y-1">
        <span className="min-w-[min(100%,10em)] flex-[1_1_0]">
          <CutPath path={name} />
        </span>
        <span className="flex flex-none items-center gap-1 rounded-full border border-border-strong px-1.5 ui-text-11.5 leading-[calc(18px*var(--ui-scale,1))] text-muted">
          <AlertTriangle size={11} className="text-blocked" />
          Not synced
        </span>
      </span>
      <span aria-hidden="true" className="ui-text-13 leading-snug text-muted">
        {hint}
      </span>
    </div>
  );
}

function CopyButton({ label, onOpen, children }: { label: string; onOpen: () => void; children: ReactNode }) {
  return (
    <button type="button" aria-label={label} onClick={onOpen} className="flex min-h-[46px] items-center gap-3 px-3.5 py-2 text-left">
      <GitCompare size={16} className="flex-none text-muted" />
      <span className="flex min-w-0 flex-1 flex-col gap-0.5">{children}</span>
      <ChevronRight size={16} className="flex-none text-muted" />
    </button>
  );
}

/** The list's last groups, or a search's: the names no host sends, then the copies whose page the list lacks. */
function Leftovers({ bad, copies, onCopy }: { bad: string[]; copies: MissingCopy[]; onCopy: (c: WikiSetAside) => void }) {
  const said = (c: MissingCopy) => `${c.why} · set aside ${c.day} from ${c.host}`;
  return (
    <>
      {bad.length > 0 && (
        <div>
          <GroupHead label="Not synced" icon={<AlertTriangle size={15} className="flex-none text-muted" />} />
          <Box label="Not synced">
            {bad.map((name) => (
              <BadNameRow key={name} name={name} label={badNameLabel(name)} hint={BAD_NAME_HINT} />
            ))}
          </Box>
        </div>
      )}
      {copies.length > 0 && (
        <div>
          <GroupHead label="Set-aside copies" icon={<GitCompare size={15} className="flex-none text-muted" />} />
          <Box label="Set-aside copies">
            {copies.map((c) =>
              c.opens ? (
                <CopyButton key={c.copy.id} label={missingCopyLabel(c)} onOpen={() => onCopy(c.copy)}>
                  <CutPath path={c.copy.page} />
                  <span className="ui-text-13 leading-snug text-muted">{said(c)}</span>
                </CopyButton>
              ) : (
                <BadNameRow key={c.copy.id} name={c.copy.page} label={missingCopyLabel(c)} hint={said(c)} />
              ),
            )}
          </Box>
        </div>
      )}
    </>
  );
}

/** The quiet line above the title: a host offline, or catching up once that has taken a second. */
function SyncLine({ list }: { list: WikiList | null }) {
  const { text, catching } = useSyncLine(list, useNow());
  // Always there, so VoiceOver says the line when it comes.
  return (
    <div role="status">
      {text && (
        <span className="flex items-center gap-1.5 pb-1 ui-text-12 text-muted">
          {catching ? <RefreshCw size={12} className="flex-none" aria-hidden="true" /> : <Server size={12} className="flex-none" aria-hidden="true" />}
          <bdi className="min-w-0 [overflow-wrap:anywhere]">{text}</bdi>
        </span>
      )}
    </div>
  );
}

function GroupHead({ label, project = false, icon }: { label: string; project?: boolean; icon?: ReactNode }) {
  return (
    <h2 className="m-0 flex items-center gap-2 px-1 pt-4 pb-1.5 ui-text-14 font-semibold text-fg">
      {icon ?? (project ? <ProjectMarkView src={null} size={15} /> : <Users size={15} className="flex-none text-muted" />)}
      <bdi className="truncate">{label}</bdi>
    </h2>
  );
}

function Row({ p, now, label, onOpen, children }: { p: WikiPage; now: number; label: string; onOpen: () => void; children?: ReactNode }) {
  return (
    <button type="button" data-page={p.path} aria-label={label} onClick={onOpen} className="flex min-h-[46px] flex-wrap items-center gap-x-3 gap-y-1 px-3.5 py-2 text-left">
      {/* At least 10em for the icon and title: when Stale and the age don't fit beside that, they go under it. */}
      <span className="flex min-w-[min(100%,10em)] flex-[1_1_0] items-center gap-3 large-text:basis-full">
        {p.group === "index" && <BookOpen size={16} className="flex-none text-muted" />}
        <span className="flex min-w-0 flex-1 flex-col gap-0.5">{children ?? <bdi className="line-clamp-2 ui-text-15 leading-snug">{pageTitle(p)}</bdi>}</span>
      </span>
      <span className="flex flex-none items-center gap-1.5" aria-hidden="true">
        {p.two_hosts && <TwoHosts />}
        {isStale(p, now) && <Stale />}
        <span className="ui-text-12.5 text-muted">{shortAge(p.changed, now)}</span>
      </span>
    </button>
  );
}

function Skeleton() {
  return (
    <>
      <p role="status" className="sr-only">
        Reading the wiki…
      </p>
      <div aria-hidden="true" className="flex flex-col gap-4 pt-3">
        {[3, 2].map((n, g) => (
          <Box key={g}>
            {Array.from({ length: n }, (_, i) => (
              <span key={i} className="flex min-h-[46px] items-center px-3.5">
                <span className="h-2.5 animate-pulse rounded bg-raised" style={{ width: `${40 + ((i * 17 + g * 9) % 35)}%` }} />
              </span>
            ))}
          </Box>
        ))}
      </div>
    </>
  );
}

function Failed({ title, error, onRetry }: { title: string; error: string | null; onRetry: () => void }) {
  return (
    <div role="alert" className="flex flex-col items-center gap-2 px-6 pt-16 text-center">
      <AlertTriangle size={22} className="text-muted" />
      <span className="ui-text-15 font-semibold">{title}</span>
      {error && <span className="ui-text-13.5 leading-snug text-muted">{error}</span>}
      <Btn className="mt-2 h-10 scaled-text:h-auto scaled-text:min-h-10 px-5" onClick={onRetry}>
        Try again
      </Btn>
    </div>
  );
}

function ListView({ screen }: { screen: WikiScreenRef }) {
  const { list, error, reload } = useWikiList(screen.host, screen.workspace, { watch: true });
  // With the Mac itself out of reach, what it last said of its sync says nothing.
  const reached = hostTrouble(useApp((s) => s.hosts[screen.host])) === null && !error;
  return (
    <>
      <SyncLine list={reached ? list : null} />
      <h1 className="m-0 chrome-text-28 font-semibold tracking-[-0.01em]">Wiki</h1>
      <ListBody screen={screen} list={list} error={error} reload={reload} />
    </>
  );
}

function ListBody({ screen, list, error, reload }: { screen: WikiScreenRef; list: WikiList | null; error: string | null; reload: () => void }) {
  const { host, workspace } = screen;
  const now = useNow();
  const [query, setQuery] = useState(screen.query ?? "");
  const [hits, setHits] = useState<{ query: string; found: WikiHits; error?: string } | null>(null);
  useEffect(() => {
    const q = query.trim();
    if (!q) return setHits(null);
    let live = true;
    const wait = setTimeout(() => void searchWiki(callOn(host), workspace, q).then((found) => live && setHits({ query: q, found }), (e) => live && setHits({ query: q, found: { hits: [], more: false }, error: errorText(e) })), 200);
    return () => {
      live = false;
      clearTimeout(wait);
    };
  }, [host, workspace, query]);
  const pages = list?.pages ?? [];
  const groups = useMemo(() => wikiGroups(pages), [pages]);
  const open = (path: string, copy?: WikiSetAside) => showScreen({ ...screen, path, copy, from: { ...screen, query } });

  // The link's own error names the Mac by its id: say what the phone knows instead.
  const mac = useApp((s) => s.hosts[host]);
  const trouble = hostTrouble(mac);
  const where = mac?.label ?? "the Mac";
  if (error) return trouble ? <Failed title={trouble} error={null} onRetry={reload} /> : <Failed title={`Couldn't read the wiki on ${where}`} error={error} onRetry={reload} />;
  if (!list) return <Skeleton />;
  const found = hits ? hitGroups(hits.found.hits, pages) : null;
  const bad = badNames(list, hits?.query);
  const copies = copiesOfMissing(list, hits?.query);
  const leftovers = <Leftovers bad={bad} copies={copies} onCopy={(c) => open(c.page, c)} />;
  return (
    <div className="flex flex-col pt-2">
      {trouble && (
        <p role="status" className="m-0 mb-3 flex items-center gap-2 rounded-[12px] border border-border bg-panel px-3.5 py-2.5 ui-text-13.5 text-muted">
          <AlertTriangle size={16} className="flex-none" />
          {trouble}
        </p>
      )}
      {!list.available && (
        <div role="alert" className="mb-3 flex items-start gap-2.5 rounded-[12px] border border-[#4a3b17] bg-[#2a2210] px-3.5 py-3 ui-text-13.5 leading-snug">
          <AlertTriangle size={16} className="mt-0.5 flex-none text-[#e0b34a]" />
          <span className="flex flex-col gap-1">
            <span>{unavailableLine(list.reason, where)}</span>
            <span className="text-muted">Teammates can't read or write it until this is fixed.</span>
          </span>
        </div>
      )}
      {pages.length === 0 ? (
        <>
          <div className="flex flex-col items-center gap-2 px-6 pt-16 text-center">
            <BookOpen size={22} className="text-muted" />
            <span className="ui-text-15 font-semibold">No wiki yet</span>
            <span className="ui-text-13.5 leading-snug text-muted">Teammates write it as they work. Pages show up here when one of them adds the first.</span>
          </div>
          {leftovers}
        </>
      ) : (
        <>
          <label className="relative flex items-center">
            <Search size={16} className="pointer-events-none absolute left-3 text-muted" />
            <input type="search" aria-label="Search the wiki" placeholder="Search the wiki" maxLength={200} value={query} onChange={(e) => setQuery(e.target.value)} className="h-11 scaled-text:h-auto scaled-text:min-h-11 scaled-text:py-1 w-full rounded-[10px] border border-border-strong bg-bg pr-10 pl-9 ui-text-16 outline-none focus:border-accent [&::-webkit-search-cancel-button]:hidden" />
            {query && (
              <button type="button" aria-label="Clear search" onClick={() => setQuery("")} className="absolute right-0 flex h-11 w-11 items-center justify-center text-muted">
                <X size={16} />
              </button>
            )}
          </label>
          {found && hits ? (
            <>
              {hits.error ? (
                <p role="alert" className="m-0 px-1 pt-3 ui-text-13 text-error">{`Couldn't search the wiki: ${hits.error}`}</p>
              ) : found.length + bad.length + copies.length === 0 && !hits.found.more ? (
                <div role="status" className="flex flex-col items-center gap-2 px-6 pt-16 text-center">
                  <Search size={22} className="text-muted" />
                  <span className="ui-text-15 font-semibold [overflow-wrap:anywhere]">{searchLine(hits.query, 0)}</span>
                  <span className="ui-text-13.5 leading-snug text-muted">Search reads the titles and text of every page in the wiki.</span>
                </div>
              ) : (
                <p role="status" className="m-0 px-1 pt-3 ui-text-13 text-muted">
                  {searchLine(hits.query, found.reduce((n, g) => n + g.pages.length, 0))}
                  {searchNote(hits.found.more) && <span className="block ui-text-12.5">{searchNote(hits.found.more)}</span>}
                </p>
              )}
              {found.map((g) => (
                <div key={g.key}>
                  {g.label && <GroupHead label={g.label} project={g.key !== "team"} />}
                  <Box label={g.label || "Index"}>
                    {g.pages.map(({ page: p, lines }) => (
                      <Row key={p.path} p={p} now={now} label={hitLabel(p, lines.map((l) => l.text), now)} onOpen={() => open(p.path)}>
                        <span className="line-clamp-2 ui-text-15 leading-snug">
                          <Marked text={pageTitle(p)} query={hits.query} />
                        </span>
                        {lines.map((l) => (
                          <span key={l.line} className="line-clamp-2 ui-text-13 leading-snug text-muted">
                            <Marked text={l.text} query={hits.query} />
                          </span>
                        ))}
                      </Row>
                    ))}
                  </Box>
                </div>
              ))}
            </>
          ) : (
            groups.map((g) => (
              <div key={g.key} className={g.key === "index" ? "pt-3" : undefined}>
                {g.label && <GroupHead label={g.label} project={g.key !== "team"} />}
                <Box label={g.label || "Index"}>
                  {g.pages.map((p) => (
                    <Row key={p.path} p={p} now={now} label={voiceOverLabel(p, now)} onOpen={() => open(p.path)} />
                  ))}
                </Box>
              </div>
            ))
          )}
          {leftovers}
          {list.more && !hits && <p className="m-0 px-1 pt-3 ui-text-12.5 text-muted">Not everything is shown: the wiki holds more pages than are listed.</p>}
        </>
      )}
    </div>
  );
}

/** A page's text, or a copy's, read once and again on `again`. */
function useRead(host: string, workspace: string, file: string) {
  const [read, setRead] = useState<{ text?: WikiText; error?: string } | null>(null);
  const [round, setRound] = useState(0);
  useEffect(() => {
    let live = true;
    setRead(null);
    readWikiPage(callOn(host), workspace, file).then(
      (text) => live && setRead({ text }),
      (e) => live && setRead({ error: errorText(e) }),
    );
    return () => void (live = false);
  }, [host, workspace, file, round]);
  return { read, again: () => setRound((r) => r + 1) };
}

/** What was read, under the page's head: loading, why not, or its text, with `aside` above its History or after the text when it has none. */
function PageBody({ screen, path, read, pages, onRetry, aside }: { screen: WikiScreenRef; path: string; read: { text?: WikiText; error?: string } | null; pages: WikiPage[]; onRetry: () => void; aside?: ReactNode }) {
  const trouble = hostTrouble(useApp((s) => s.hosts[screen.host]));
  const text = read?.text?.text;
  const parted = !!aside;
  // ponytail: parted in two texts, so a reference link defined in the other half shows as text; pages use inline links.
  const html = useMemo(() => {
    if (text === undefined) return [];
    const shown = withoutTitle(withoutMarker(text));
    return (parted ? splitAtHistory(shown) : [shown]).map(renderWikiMarkdown);
  }, [text, parted]);
  const onClick = (e: React.MouseEvent) => {
    const a = (e.target as HTMLElement).closest("a");
    if (!a) return;
    e.preventDefault();
    const href = a.getAttribute("href") ?? "";
    const target = wikiLink(href, path, pages);
    if (target) return showScreen({ ...screen, path: target, copy: undefined, from: screen });
    const url = openableUrl(href);
    if (url) void openUrl(url).catch(console.error);
  };
  const part = (h: string | undefined) => h && <div className="chat-md wiki-doc selectable pt-2 ui-text-15 leading-[1.5] [&_.code-block>pre]:pt-8!" onClick={onClick} dangerouslySetInnerHTML={{ __html: h }} />;
  return (
    <>
      {read === null && <Skeleton />}
      {read?.error && <Failed title={trouble ?? "Couldn't read this page"} error={trouble ? null : read.error} onRetry={onRetry} />}
      {read?.text?.cut && <span className="ui-text-13 text-muted">Only the page's first MiB is shown.</span>}
      {part(html[0])}
      {read !== null && aside}
      {part(html[1])}
    </>
  );
}

const PathLine = ({ path }: { path: string }) => <span className="font-mono ui-text-12 leading-snug break-all text-muted">{path}</span>;

function PageView({ screen, path }: { screen: WikiScreenRef; path: string }) {
  const { host, workspace } = screen;
  const now = useNow();
  const { read, again } = useRead(host, workspace, path);
  // A read newer than the list asks for the list again until it has that change.
  const { list } = useWikiList(host, workspace, { kept: true, open: read?.text ? { path, changed: read.text.changed } : null, watch: true });
  const pages = list?.pages ?? [];
  const listed = pages.find((p) => p.path === path);
  const changed = read?.text?.changed ?? listed?.changed;
  const changedText = changedLine(read?.text?.changed, listed);
  const since = changed === undefined ? null : readerStaleSince(changed, listed, now);
  const permanent = permanentLine(changed, listed);
  const copies = list ? copiesOf(list, path) : [];
  const other = copies.find((c) => c.copy.id === listed?.two_hosts);
  const openCopy = (copy: WikiSetAside) => showScreen({ ...screen, copy, from: screen });
  return (
    <article aria-label="Wiki page" className="flex flex-col gap-1 pt-1">
      <PathLine path={path} />
      <h1 className="m-0 ui-text-20 leading-tight font-semibold">
        <bdi>{shownTitle(path, pages)}</bdi>
      </h1>
      {changedText && <span className="ui-text-13 text-muted [overflow-wrap:anywhere]">{changedText}</span>}
      {since && (
        // One element, named by the whole line: a <p> or <span> may not be named.
        <div role="group" className="flex items-center gap-1.5 ui-text-13 text-muted" aria-label={`Stale, ${since}`}>
          <Clock size={14} className="flex-none text-blocked" aria-hidden="true" />
          <span aria-hidden="true">{`Stale · ${since}`}</span>
        </div>
      )}
      {permanent && (
        <div role="group" className="flex items-center gap-1.5 ui-text-13 text-muted" aria-label={permanent.label}>
          <BookmarkCheck size={14} className="flex-none" aria-hidden="true" />
          <span aria-hidden="true">{permanent.text}</span>
        </div>
      )}
      {listed?.two_hosts && (
        <section aria-label="Changed on two hosts" className="mt-2 flex flex-col rounded-[12px] border border-border-strong bg-panel-2">
          <div className="flex flex-col gap-0.5 px-3.5 py-2.5">
            <span className="flex items-center gap-2 ui-text-13.5 font-medium">
              <GitCompare size={15} className="flex-none text-muted" aria-hidden="true" />
              Changed on two hosts
            </span>
            {listed.latest && <span className="pl-[23px] ui-text-12.5 text-muted [overflow-wrap:anywhere]">{latestLine(listed.latest, now)}</span>}
            <span className="pl-[23px] ui-text-12.5 text-muted">A teammate will merge it.</span>
          </div>
          {other && (
            <button type="button" aria-label={`Other version, set aside from ${other.host}`} onClick={() => openCopy(other.copy)} className="flex min-h-[44px] items-center justify-between border-t border-border px-3.5 text-left ui-text-13.5 text-accent-2">
              Other version
              <ChevronRight size={16} className="flex-none" />
            </button>
          )}
        </section>
      )}
      <PageBody
        screen={screen}
        path={path}
        read={read}
        pages={pages}
        onRetry={again}
        aside={
          copies.length > 0 && (
            <section aria-label="Set-aside copies">
              <GroupHead label="Set-aside copies" icon={<GitCompare size={15} className="flex-none text-muted" />} />
              <Box>
                {copies.map((c) => (
                  <CopyButton key={c.copy.id} label={copyLabel(c)} onOpen={() => openCopy(c.copy)}>
                    <span className="ui-text-15 leading-snug">{`Set aside ${c.day}`}</span>
                    <span className="ui-text-13 leading-snug text-muted [overflow-wrap:anywhere]">{`from ${c.host}`}</span>
                  </CopyButton>
                ))}
              </Box>
            </section>
          )
        }
      />
    </article>
  );
}

/** A copy set aside, read only, under a bar that says so: of a page that is listed, or of one deleted or not listed. */
function CopyView({ screen, path, copy }: { screen: WikiScreenRef; path: string; copy: WikiSetAside }) {
  const { host, workspace } = screen;
  const { read, again } = useRead(host, workspace, copyPath(copy));
  const { list } = useWikiList(host, workspace, { kept: true, watch: true });
  const pages = list?.pages ?? [];
  const of = copyPage(list, path);
  const missing = of !== "listed";
  const row = copyRow(list ?? {}, copy);
  const title = useRef<HTMLHeadingElement>(null);
  useEffect(() => title.current?.focus(), []);
  return (
    <>
      <BackBar screen={{ ...screen, from: backFromCopy(screen, missing) }} />
      <div className="flex min-h-[44px] flex-none flex-wrap items-center gap-x-2 border-y border-[#4a3b17] bg-[#2a2210] px-4 ui-text-13.5">
        <GitCompare size={15} className="flex-none text-blocked" aria-hidden="true" />
        {missing ? (
          <span className="flex min-w-0 flex-1 flex-col gap-0.5 py-2">
            <span>{of === "deleted" ? "Set-aside copy of a deleted page" : "Set-aside copy of a page that isn't listed"}</span>
            <span className="ui-text-12.5 text-muted [overflow-wrap:anywhere]">{`Set aside ${row.day} from ${row.host} · read only`}</span>
          </span>
        ) : (
          <>
            <span>Other version, set aside</span>
            <span aria-hidden="true" className="text-muted">
              ·
            </span>
            <button type="button" onClick={() => showScreen(keptVersion(screen))} className="min-h-[44px] text-accent-2">
              Back to the kept version
            </button>
          </>
        )}
      </div>
      <div className="scroll min-h-0 flex-1 overflow-x-hidden px-4" style={BELOW}>
        <article aria-label="Set-aside copy" className="flex flex-col gap-1 pt-3">
          {!missing && <PathLine path={path} />}
          <h1 ref={title} tabIndex={-1} className="m-0 ui-text-20 leading-tight font-semibold outline-none [overflow-wrap:anywhere]">
            <bdi>{missing ? visibleName(path) : shownTitle(path, pages)}</bdi>
          </h1>
          {!missing && <span className="ui-text-13 text-muted [overflow-wrap:anywhere]">{`Changed ${longDate(copy.at)} on ${row.host}`}</span>}
          <PageBody screen={screen} path={path} read={read} pages={pages} onRetry={again} />
        </article>
      </div>
    </>
  );
}

/** The Wiki row of the Team section, or with `memory` a teammate's Memory tab's; `workspace` names one of several. Shown once the list is read (`offersWiki`). */
export function WikiRow({ host, workspace, from, memory = false, name }: { host: string; workspace: string; from?: Screen; memory?: boolean; name?: string }) {
  const { list, offered } = useWikiList(host, workspace);
  if (!offered) return null;
  const text = wikiRowText({ pages: list?.pages.length ?? 0, more: list?.more ?? false, workspace: name, memory });
  const row = (
    <button
      type="button"
      data-wiki-row
      aria-label={text.label}
      onClick={() => showScreen({ kind: "wiki", host, workspace, path: null, from })}
      className={cx("flex items-center gap-2.5 text-left large-text:flex-wrap", memory ? "min-h-[46px] px-3.5 py-2" : "mx-2 h-[44px] scaled-text:h-auto scaled-text:min-h-[44px] scaled-text:py-1 scaled-text:[.flex-col>&]:shrink-0 w-[calc(100%-1rem)] rounded-lg px-2.5")}
    >
      <BookOpen size={memory ? 16 : 20} className="flex-none text-muted" />
      <span className="flex min-w-0 flex-1 flex-col large-text:basis-[70%]">
        <span className="truncate ui-text-15">{text.name}</span>
        {memory && <span className="truncate ui-text-12.5 text-muted">Shared by the whole team</span>}
      </span>
      {text.count && <span className="flex-none ui-text-13 text-muted">{text.count}</span>}
      <ChevronRight size={16} className="flex-none text-muted" />
    </button>
  );
  return memory ? (
    <div className="pt-3">
      <Box>{row}</Box>
    </div>
  ) : (
    row
  );
}

function BackBar({ screen }: { screen: WikiScreenRef }) {
  const back = backLabel(screen);
  return (
    <header className="flex flex-none items-center px-1 pb-1" style={{ paddingTop: "calc(var(--safe-top) + 6px)" }}>
      <button type="button" aria-label={back.label} onClick={() => showScreen(screen.from ?? null)} className="flex h-11 scaled-text:h-auto scaled-text:min-h-11 scaled-text:py-1 items-center gap-0.5 pr-3 chrome-text-16 text-accent">
        <ChevronLeft size={24} />
        {back.text}
      </button>
    </header>
  );
}

export function WikiScreen({ screen }: { screen: WikiScreenRef }) {
  // The list and a page share one scroller: a page opens at its top, and Back finds the list where it was.
  const scroller = useRef<HTMLDivElement>(null);
  const listTop = useRef(0);
  useLayoutEffect(() => {
    if (scroller.current) scroller.current.scrollTop = screen.path === null ? listTop.current : 0;
  }, [screen.path]);
  return (
    <div className="flex h-full flex-col bg-window">
      {screen.path !== null && screen.copy ? (
        <CopyView key={screen.copy.id} screen={screen} path={screen.path} copy={screen.copy} />
      ) : (
        <>
          <BackBar screen={screen} />
          <div
            ref={scroller}
            onScroll={(e) => {
              if (screen.path === null) listTop.current = e.currentTarget.scrollTop;
            }}
            className="scroll min-h-0 flex-1 overflow-x-hidden px-4"
            style={BELOW}
          >
            {screen.path === null ? (
              <ListView key={`${screen.host}/${screen.workspace}`} screen={screen} />
            ) : (
              <PageView key={screen.path} screen={screen} path={screen.path} />
            )}
          </div>
        </>
      )}
    </div>
  );
}
