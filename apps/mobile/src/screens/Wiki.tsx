// The team wiki on the phone (X142 phase 5): the list, search and a read-only
// page. Grouping, titles, ages and search lines come from the desktop's
// teamWiki.ts. Titles and search lines are teammate-written: text in <bdi>.
import { type ReactNode, useEffect, useLayoutEffect, useMemo, useRef, useState } from "react";
import { AlertTriangle, BookmarkCheck, BookOpen, ChevronLeft, ChevronRight, Clock, Search, Users, X } from "lucide-react";
import { openUrl } from "@tauri-apps/plugin-opener";
import { DaemonError, rpc } from "@desktop/lib/daemon";
import { markParts } from "@desktop/lib/artifacts";
import { openableUrl, renderWikiMarkdown } from "@desktop/lib/markdown";
import type { WikiHits, WikiList, WikiPage, WikiText } from "@desktop/lib/protocol";
import { type WikiCall, hitGroups, isStale, type ListAgain, listAgain, type OpenRead, listAgainAfterFailure, listWiki, longDate, permanentLine, readerStaleSince, pageTitle, readWikiPage, searchLine, searchNote, searchWiki, shortAge, unavailableLine, wikiGroups, wikiLink } from "@desktop/lib/teamWiki";
import { ProjectMarkView } from "@desktop/components/SessionRowView";
import { type Screen, showScreen, useApp } from "../lib/app";
import { errorText } from "../lib/busy";
import { useNow } from "../lib/now";
import { backLabel, hitLabel, hostTrouble, offersWiki, voiceOverLabel, shownTitle, wikiRowText, withoutTitle } from "../lib/wiki";
import { Btn, cx } from "../components/ui";

type WikiScreenRef = Extract<Screen, { kind: "wiki" }>;

const callOn =
  (host: string): WikiCall =>
  (method, params) =>
    rpc(host, method, params);

/** The last list read per host and workspace, shown at once while it is read again. */
const lists = new Map<string, WikiList>();

/** A workspace's wiki list: the one kept, then read again; with `kept`, a list
 *  already read is used as it is (a page needs only its title and History day). */
export function useWikiList(host: string, workspace: string, kept = false, open: OpenRead | null = null) {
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
  const again = useRef<{ for: WikiList; open: string; next: ListAgain | null } | null>(null);
  const [failedAsks, setFailedAsks] = useState(0);
  const openKey = open ? `${open.path}\n${open.changed}` : "";
  useEffect(() => {
    if (!list) return;
    if (again.current?.for !== list || again.current.open !== openKey) {
      again.current = { for: list, open: openKey, next: listAgain(list, again.current?.next ?? null, Date.now(), open) };
    }
    const next = again.current.next;
    if (!next) return;
    let live = true;
    const t = setTimeout(
      () =>
        listWiki(callOn(host), workspace).then(
          (l) => {
            lists.set(key, l);
            if (live) setList(l);
          },
          () => {
            if (!live || !again.current) return;
            again.current.next = listAgainAfterFailure(next, Date.now());
            setFailedAsks((n) => n + 1);
          },
        ),
      next.delay,
    );
    return () => {
      live = false;
      clearTimeout(t);
    };
    // `open` is read through `openKey`.
  }, [list, host, workspace, key, failedAsks, openKey]);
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

/** The phone's box of rows, as a teammate's page draws them. */
const Box = ({ children, label }: { children: ReactNode; label?: string }) => (
  <div role={label ? "group" : undefined} aria-label={label} className="flex flex-col overflow-hidden rounded-[12px] border border-border bg-panel [&>*+*]:border-t [&>*+*]:border-border">
    {children}
  </div>
);

const Stale = () => <span className="flex-none rounded-full border border-border-strong px-1.5 text-[11.5px] leading-[18px] text-muted">Stale</span>;

function Marked({ text, query }: { text: string; query: string }) {
  return <bdi>{markParts(text, query).map((part, i) => (part.mark ? <mark key={i} className="bg-transparent font-semibold text-accent-2">{part.text}</mark> : part.text))}</bdi>;
}

function GroupHead({ label, project }: { label: string; project: boolean }) {
  return (
    <h2 className="m-0 flex items-center gap-2 px-1 pt-4 pb-1.5 text-[14px] font-semibold text-fg">
      {project ? <ProjectMarkView src={null} size={15} /> : <Users size={15} className="flex-none text-muted" />}
      <bdi className="truncate">{label}</bdi>
    </h2>
  );
}

function Row({ p, now, label, onOpen, children }: { p: WikiPage; now: number; label: string; onOpen: () => void; children?: ReactNode }) {
  return (
    <button type="button" data-page={p.path} aria-label={label} onClick={onOpen} className="flex min-h-[46px] flex-wrap items-center gap-x-3 gap-y-1 px-3.5 py-2 text-left">
      {/* At least 10em for the icon and title: when Stale and the age don't fit beside that, they go under it. */}
      <span className="flex min-w-[min(100%,10em)] flex-[1_1_0] items-center gap-3">
        {p.group === "index" && <BookOpen size={16} className="flex-none text-muted" />}
        <span className="flex min-w-0 flex-1 flex-col gap-0.5">{children ?? <bdi className="line-clamp-2 text-[15px] leading-snug">{pageTitle(p)}</bdi>}</span>
      </span>
      <span className="flex flex-none items-center gap-1.5" aria-hidden="true">
        {isStale(p, now) && <Stale />}
        <span className="text-[12.5px] text-muted">{shortAge(p.changed, now)}</span>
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
      <span className="text-[15px] font-semibold">{title}</span>
      {error && <span className="text-[13.5px] leading-snug text-muted">{error}</span>}
      <Btn className="mt-2 h-10 px-5" onClick={onRetry}>
        Try again
      </Btn>
    </div>
  );
}

function ListView({ screen }: { screen: WikiScreenRef }) {
  const { host, workspace } = screen;
  const { list, error, reload } = useWikiList(host, workspace);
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
  const open = (path: string) => showScreen({ ...screen, path, from: { ...screen, query } });

  // The link's own error names the Mac by its id: say what the phone knows instead.
  const mac = useApp((s) => s.hosts[host]);
  const trouble = hostTrouble(mac);
  const where = mac?.label ?? "the Mac";
  if (error) return trouble ? <Failed title={trouble} error={null} onRetry={reload} /> : <Failed title={`Couldn't read the wiki on ${where}`} error={error} onRetry={reload} />;
  if (!list) return <Skeleton />;
  const found = hits ? hitGroups(hits.found.hits, pages) : null;
  return (
    <div className="flex flex-col pt-2">
      {trouble && (
        <p role="status" className="m-0 mb-3 flex items-center gap-2 rounded-[12px] border border-border bg-panel px-3.5 py-2.5 text-[13.5px] text-muted">
          <AlertTriangle size={16} className="flex-none" />
          {trouble}
        </p>
      )}
      {!list.available && (
        <div role="alert" className="mb-3 flex items-start gap-2.5 rounded-[12px] border border-[#4a3b17] bg-[#2a2210] px-3.5 py-3 text-[13.5px] leading-snug">
          <AlertTriangle size={16} className="mt-0.5 flex-none text-[#e0b34a]" />
          <span className="flex flex-col gap-1">
            <span>{unavailableLine(list.reason, where)}</span>
            <span className="text-muted">Teammates can't read or write it until this is fixed.</span>
          </span>
        </div>
      )}
      {pages.length === 0 ? (
        <div className="flex flex-col items-center gap-2 px-6 pt-16 text-center">
          <BookOpen size={22} className="text-muted" />
          <span className="text-[15px] font-semibold">No wiki yet</span>
          <span className="text-[13.5px] leading-snug text-muted">Teammates write it as they work. Pages show up here when one of them adds the first.</span>
        </div>
      ) : (
        <>
          <label className="relative flex items-center">
            <Search size={16} className="pointer-events-none absolute left-3 text-muted" />
            <input type="search" aria-label="Search the wiki" placeholder="Search the wiki" maxLength={200} value={query} onChange={(e) => setQuery(e.target.value)} className="h-11 w-full rounded-[10px] border border-border-strong bg-bg pr-10 pl-9 text-[16px] outline-none focus:border-accent [&::-webkit-search-cancel-button]:hidden" />
            {query && (
              <button type="button" aria-label="Clear search" onClick={() => setQuery("")} className="absolute right-0 flex h-11 w-11 items-center justify-center text-muted">
                <X size={16} />
              </button>
            )}
          </label>
          {found && hits ? (
            <>
              {hits.error ? (
                <p role="alert" className="m-0 px-1 pt-3 text-[13px] text-error">{`Couldn't search the wiki: ${hits.error}`}</p>
              ) : found.length === 0 && !hits.found.more ? (
                <div role="status" className="flex flex-col items-center gap-2 px-6 pt-16 text-center">
                  <Search size={22} className="text-muted" />
                  <span className="text-[15px] font-semibold [overflow-wrap:anywhere]">{searchLine(hits.query, 0)}</span>
                  <span className="text-[13.5px] leading-snug text-muted">Search reads the titles and text of every page in the wiki.</span>
                </div>
              ) : (
                <p role="status" className="m-0 px-1 pt-3 text-[13px] text-muted">
                  {searchLine(hits.query, found.reduce((n, g) => n + g.pages.length, 0))}
                  {searchNote(hits.found.more) && <span className="block text-[12.5px]">{searchNote(hits.found.more)}</span>}
                </p>
              )}
              {found.map((g) => (
                <div key={g.key}>
                  {g.label && <GroupHead label={g.label} project={g.key !== "team"} />}
                  <Box label={g.label || "Index"}>
                    {g.pages.map(({ page: p, lines }) => (
                      <Row key={p.path} p={p} now={now} label={hitLabel(p, lines.map((l) => l.text), now)} onOpen={() => open(p.path)}>
                        <span className="line-clamp-2 text-[15px] leading-snug">
                          <Marked text={pageTitle(p)} query={hits.query} />
                        </span>
                        {lines.map((l) => (
                          <span key={l.line} className="line-clamp-2 text-[13px] leading-snug text-muted">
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
          {list.more && !hits && <p className="m-0 px-1 pt-3 text-[12.5px] text-muted">Not everything is shown: the wiki holds more pages than are listed.</p>}
        </>
      )}
    </div>
  );
}

function PageView({ screen, path }: { screen: WikiScreenRef; path: string }) {
  const { host, workspace } = screen;
  const trouble = hostTrouble(useApp((s) => s.hosts[host]));
  const now = useNow();
  const [read, setRead] = useState<{ text?: WikiText; error?: string } | null>(null);
  const [round, setRound] = useState(0);
  useEffect(() => {
    let live = true;
    setRead(null);
    readWikiPage(callOn(host), workspace, path).then(
      (text) => live && setRead({ text }),
      (e) => live && setRead({ error: errorText(e) }),
    );
    return () => void (live = false);
  }, [host, workspace, path, round]);
  // A read newer than the list asks for the list again until it has that change.
  const pages = useWikiList(host, workspace, true, read?.text ? { path, changed: read.text.changed } : null).list?.pages ?? [];
  const listed = pages.find((p) => p.path === path);
  const title = shownTitle(path, pages);
  const changed = read?.text?.changed ?? listed?.changed;
  const since = changed === undefined ? null : readerStaleSince(changed, listed, now);
  const permanent = permanentLine(changed, listed);
  const html = useMemo(() => (read?.text ? renderWikiMarkdown(withoutTitle(read.text.text)) : ""), [read?.text]);
  const onClick = (e: React.MouseEvent) => {
    const a = (e.target as HTMLElement).closest("a");
    if (!a) return;
    e.preventDefault();
    const href = a.getAttribute("href") ?? "";
    const target = wikiLink(href, path, pages);
    if (target) return showScreen({ ...screen, path: target, from: screen });
    const url = openableUrl(href);
    if (url) void openUrl(url).catch(console.error);
  };
  return (
    <article aria-label="Wiki page" className="flex flex-col gap-1 pt-1">
      <span className="font-mono text-[12px] leading-snug break-all text-muted">{path}</span>
      <h1 className="m-0 text-[20px] leading-tight font-semibold">
        <bdi>{title}</bdi>
      </h1>
      {changed !== undefined && <span className="text-[13px] text-muted">{`Changed ${longDate(changed)}`}</span>}
      {since && (
        // One element, named by the whole line: a <p> or <span> may not be named.
        <div role="group" className="flex items-center gap-1.5 text-[13px] text-muted" aria-label={`Stale, ${since}`}>
          <Clock size={14} className="flex-none text-blocked" aria-hidden="true" />
          <span aria-hidden="true">{`Stale · ${since}`}</span>
        </div>
      )}
      {permanent && (
        <div role="group" className="flex items-center gap-1.5 text-[13px] text-muted" aria-label={permanent.label}>
          <BookmarkCheck size={14} className="flex-none" aria-hidden="true" />
          <span aria-hidden="true">{permanent.text}</span>
        </div>
      )}
      {read === null && <Skeleton />}
      {read?.error && <Failed title={trouble ?? "Couldn't read this page"} error={trouble ? null : read.error} onRetry={() => setRound((r) => r + 1)} />}
      {read?.text?.cut && <span className="text-[13px] text-muted">Only the page's first MiB is shown.</span>}
      {read?.text && <div className="chat-md wiki-doc selectable pt-2 text-[15px] leading-[1.5] [&_.code-block>pre]:pt-8!" onClick={onClick} dangerouslySetInnerHTML={{ __html: html }} />}
    </article>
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
      className={cx("flex items-center gap-2.5 text-left", memory ? "min-h-[46px] px-3.5 py-2" : "mx-2 h-[44px] w-[calc(100%-1rem)] rounded-lg px-2.5")}
    >
      <BookOpen size={memory ? 16 : 20} className="flex-none text-muted" />
      <span className="flex min-w-0 flex-1 flex-col">
        <span className="truncate text-[15px]">{text.name}</span>
        {memory && <span className="truncate text-[12.5px] text-muted">Shared by the whole team</span>}
      </span>
      {text.count && <span className="flex-none text-[13px] text-muted">{text.count}</span>}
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

export function WikiScreen({ screen }: { screen: WikiScreenRef }) {
  const back = backLabel(screen);
  // The list and a page share one scroller: a page opens at its top, and Back finds the list where it was.
  const scroller = useRef<HTMLDivElement>(null);
  const listTop = useRef(0);
  useLayoutEffect(() => {
    if (scroller.current) scroller.current.scrollTop = screen.path === null ? listTop.current : 0;
  }, [screen.path]);
  return (
    <div className="flex h-full flex-col bg-window">
      <header className="flex flex-none items-center px-1 pb-1" style={{ paddingTop: "calc(var(--safe-top) + 6px)" }}>
        <button type="button" aria-label={back.label} onClick={() => showScreen(screen.from ?? null)} className="flex h-11 items-center gap-0.5 pr-3 text-[16px] text-accent">
          <ChevronLeft size={24} />
          {back.text}
        </button>
      </header>
      <div
        ref={scroller}
        onScroll={(e) => {
          if (screen.path === null) listTop.current = e.currentTarget.scrollTop;
        }}
        className="scroll min-h-0 flex-1 overflow-x-hidden px-4"
        style={{ paddingBottom: "calc(2rem + var(--safe-bottom))" }}
      >
        {screen.path === null ? (
          <>
            <h1 className="m-0 text-[28px] font-semibold tracking-[-0.01em]">Wiki</h1>
            <ListView key={`${screen.host}/${screen.workspace}`} screen={screen} />
          </>
        ) : (
          <PageView key={screen.path} screen={screen} path={screen.path} />
        )}
      </div>
    </div>
  );
}
