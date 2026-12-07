// The team wiki (X142 phase 4): the pages teammates write, read only here.
// A list column (index, Team-wide, each project, or search hits) and a
// reader. Titles and search lines are teammate-written: text only, in <bdi>.
import { openUrl } from "@tauri-apps/plugin-opener";
import { AlertTriangle, BookmarkCheck, ChevronLeft, ChevronRight, Search, Users } from "lucide-react";
import { type ReactNode, useCallback, useEffect, useMemo, useRef, useState } from "react";
import { markParts } from "../lib/artifacts";
import { cx } from "../lib/cx";
import { rpc } from "../lib/daemon";
import { openableUrl, renderWikiMarkdown } from "../lib/markdown";
import type { WikiHits, WikiList, WikiPage } from "../lib/protocol";
import { errorMessage, errorToast, projKey, useStore } from "../lib/store";
import {
  type WikiCall,
  type WikiHistory,
  type WikiReads,
  NO_READS,
  firstPage,
  groupLabel,
  headLine,
  historyGo,
  historyStep,
  hitGroups,
  isStale,
  type ListAgain,
  type OpenRead,
  listAgain,
  listAgainAfterFailure,
  listWiki,
  longDate,
  pageTitle,
  readFailHint,
  permanentLine,
  readFinished,
  readStarted,
  readerStaleSince,
  readWikiPage,
  rowLabel,
  searchLine,
  searchNote,
  searchWiki,
  shortAge,
  shownRows,
  unavailableLine,
  wikiGroups,
  wikiLink,
} from "../lib/teamWiki";
import { ProjectMarkView } from "./SessionRowView";
import { Button, IconButton, Kbd, Pane, fieldRingCls, inputCls, ringCls } from "./ui";

/** The wiki's own keys show the focus rings, as Tab does (`main.tsx` adds `kbd-nav` on Tab, a click takes it off). */
const keyboardNav = () => document.body.classList.add("kbd-nav");

function useNow() {
  const [now, setNow] = useState(Date.now);
  useEffect(() => {
    const tick = setInterval(() => setNow(Date.now()), 60_000);
    return () => clearInterval(tick);
  }, []);
  return now;
}

function Alert({ tone, title, children }: { tone: "warning" | "error"; title: string; children?: ReactNode }) {
  return (
    <div role="alert" className={cx("flex max-w-[720px] items-start gap-2.5 rounded-lg border px-3 py-2.5 ui-text-12.5", tone === "warning" ? "border-[#4a3b17] bg-[#2a2210]" : "border-[#5a2a2a] bg-[#2a1616]")}>
      <AlertTriangle size={14} className={cx("mt-0.5 shrink-0", tone === "warning" ? "text-[#e0b34a]" : "text-error")} />
      <div className="flex min-w-0 flex-col gap-1">
        <span className="text-fg">{title}</span>
        {children && <span className="text-muted">{children}</span>}
      </div>
    </div>
  );
}

function StaleBadge() {
  return <span className="shrink-0 rounded-full border border-border-strong px-1.5 py-px ui-text-11 text-muted">Stale</span>;
}

function Marks({ p, now }: { p: WikiPage; now: number }) {
  return (
    <span className="flex shrink-0 items-center gap-1.5" aria-hidden="true">
      {isStale(p, now) && <StaleBadge />}
      <span className="ui-text-11.5 text-faint">{shortAge(p.changed, now)}</span>
    </span>
  );
}

/** A group's head: Team-wide with the team icon, a project with its mark, as the sidebar shows it. */
function GroupHead({ host, label, project }: { host: string; label: string; project: boolean }) {
  const avatar = useStore((s) => {
    const id = project ? s.projects[host]?.find((p) => p.name === label)?.id : undefined;
    return id ? s.avatars[projKey(host, id)] : null;
  });
  return (
    <div className="mx-2 mt-2 flex h-7 items-center gap-1.5 px-2 ui-text-14 font-semibold text-fg" title={label}>
      {project ? <ProjectMarkView src={avatar} /> : <Users size={15} className="shrink-0 text-muted" />}
      <bdi className="truncate">{label}</bdi>
    </div>
  );
}

/** A list row; focused by keyboard, it shows the system's ring (2px accent, as `.button--ring`), inside the row. */
const rowCls = (selected: boolean) =>
  cx("mx-2 flex w-[calc(100%-16px)] items-center gap-2 rounded-md px-2 text-left outline-none focus-visible:outline-2 focus-visible:outline-solid focus-visible:-outline-offset-2 focus-visible:outline-accent", selected ? "bg-raised shadow-[inset_0_0_0_1px_var(--color-border-strong)]" : "hover:bg-tab-hover");

function PageRow({ p, now, selected, failed, onOpen }: { p: WikiPage; now: number; selected: boolean; failed: boolean; onOpen: () => void }) {
  const title = pageTitle(p);
  return (
    <button type="button" data-row data-page={p.path} title={title} aria-label={`${rowLabel(p, now)}${failed ? ", can't read" : ""}`} aria-current={selected ? "page" : undefined} className={cx(rowCls(selected), "h-ui-34")} onClick={(e) => {
      // WebKit focuses no button on click: the row takes focus, so Up and Down go on from it.
      e.currentTarget.focus();
      onOpen();
    }}>
      <bdi className={cx("min-w-0 flex-1 truncate ui-text-13.5", selected ? "text-fg" : "text-[#cfcfcf]")}>{title}</bdi>
      {failed && (
        <span className="shrink-0 text-error" aria-hidden="true">
          <AlertTriangle size={12} />
        </span>
      )}
      <Marks p={p} now={now} />
    </button>
  );
}

function Marked({ text, query }: { text: string; query: string }) {
  return (
    <bdi>
      {markParts(text, query).map((part, i) =>
        part.mark ? (
          <mark key={i} className="bg-transparent font-semibold text-accent-2">
            {part.text}
          </mark>
        ) : (
          part.text
        ),
      )}
    </bdi>
  );
}

function Skeleton({ rows }: { rows: number }) {
  return (
    <div aria-hidden="true" className="flex flex-col gap-3 pt-2">
      {Array.from({ length: rows }, (_, i) => (
        <span key={i} className="mx-4 block h-2.5 animate-pulse rounded bg-raised" style={{ width: `${55 + ((i * 17) % 40)}%` }} />
      ))}
    </div>
  );
}


export function TeamWiki({ host, workspace }: { host: string; workspace: string }) {
  const call: WikiCall = useCallback((method, params) => rpc(host, method, params), [host]);
  const name = useStore((s) => s.workspaces[host]?.find((w) => w.id === workspace)?.name ?? "");
  const now = useNow();
  const [list, setList] = useState<WikiList | null>(null);
  const [listError, setListError] = useState<string | null>(null);
  const [history, setHistory] = useState<WikiHistory>({ at: -1, paths: [] });
  const [reads, setReads] = useState<WikiReads>(NO_READS);
  const readCount = useRef(0);
  const { page, failed } = reads;
  const [query, setQuery] = useState("");
  const [hits, setHits] = useState<{ query: string; found: WikiHits } | null>(null);
  const [expanded, setExpanded] = useState<Set<string>>(new Set());
  const search = useRef<HTMLInputElement>(null);
  const shown = history.paths[history.at] ?? null;
  const scroller = useRef<HTMLDivElement>(null);
  // New results (or the list again) show from the top.
  useEffect(() => scroller.current?.scrollTo({ top: 0 }), [hits]);

  const again = useRef<{ for: WikiList; open: string; next: ListAgain | null } | null>(null);
  const load = useCallback(() => {
    again.current = null;
    setListError(null);
    setList(null);
    listWiki(call, workspace).then(
      (l) => {
        setList(l);
        const first = firstPage(l.pages);
        setHistory((h) => (h.at >= 0 || !first ? h : historyGo(h, first)));
      },
      (e) => setListError(errorMessage(e)),
    );
  }, [call, workspace]);
  useEffect(load, [load]);
  // A page the host has not indexed yet shows its file name, and an open
  // page read at a newer change than the list waits for its line: ask
  // again, less often, until the list has it or 2 minutes pass (5f), a
  // failed ask included; opening the wiki again starts again.
  const [failedAsks, setFailedAsks] = useState(0);
  const openRead: OpenRead | null = page?.read ? { path: page.path, changed: page.read.changed } : null;
  const openKey = openRead ? `${openRead.path}\n${openRead.changed}` : "";
  useEffect(() => {
    if (!list) return;
    if (again.current?.for !== list || again.current.open !== openKey) {
      again.current = { for: list, open: openKey, next: listAgain(list, again.current?.next ?? null, Date.now(), openRead) };
    }
    const next = again.current.next;
    if (!next) return;
    let live = true;
    const failedAsk = () => {
      if (!live || !again.current) return;
      again.current.next = listAgainAfterFailure(next, Date.now());
      setFailedAsks((n) => n + 1);
    };
    const t = setTimeout(() => listWiki(call, workspace).then((l) => live && setList(l), failedAsk), next.delay);
    return () => {
      live = false;
      clearTimeout(t);
    };
    // `openRead` is read through `openKey`.
  }, [list, call, workspace, failedAsks, openKey]);

  const readPage = useCallback(
    (path: string) => {
      const n = ++readCount.current;
      setReads((r) => readStarted(r, path, n));
      readWikiPage(call, workspace, path).then(
        (read) => setReads((r) => readFinished(r, path, n, { read })),
        (e) => setReads((r) => readFinished(r, path, n, { error: errorMessage(e) })),
      );
    },
    [call, workspace],
  );
  useEffect(() => {
    if (shown) readPage(shown);
  }, [shown, readPage]);

  useEffect(() => {
    const q = query.trim();
    if (!q) return setHits(null);
    let live = true;
    const timer = setTimeout(() => void searchWiki(call, workspace, q).then((found) => live && setHits({ query: q, found }), errorToast), 200);
    return () => {
      live = false;
      clearTimeout(timer);
    };
  }, [call, workspace, query]);

  const open = (path: string) => setHistory((h) => historyGo(h, path));
  const back = () => setHistory((h) => historyStep(h, -1));
  const forward = () => setHistory((h) => historyStep(h, 1));

  useEffect(() => {
    const onKey = (e: KeyboardEvent) => {
      const typing = e.target instanceof HTMLElement && (e.target.closest("input, textarea, [contenteditable]") !== null);
      if (e.key === "/" && !typing && !e.metaKey && !e.ctrlKey) {
        e.preventDefault();
        keyboardNav();
        search.current?.focus();
      } else if (e.metaKey && e.key === "[") {
        keyboardNav();
        back();
      } else if (e.metaKey && e.key === "]") {
        keyboardNav();
        forward();
      }
    };
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
  }, []);

  /** Up and down move between the list's rows. */
  const moveFocus = (e: React.KeyboardEvent<HTMLElement>) => {
    if (e.key !== "ArrowDown" && e.key !== "ArrowUp") return;
    const rows = [...e.currentTarget.querySelectorAll<HTMLElement>("[data-row]")];
    const at = rows.indexOf(document.activeElement as HTMLElement);
    const next = rows[at < 0 ? 0 : Math.max(0, Math.min(rows.length - 1, at + (e.key === "ArrowDown" ? 1 : -1)))];
    if (next) {
      e.preventDefault();
      keyboardNav();
      next.focus();
    }
  };

  const pages = list?.pages ?? [];
  const current = pages.find((p) => p.path === shown);
  const groups = useMemo(() => wikiGroups(pages), [pages]);
  const html = useMemo(() => (page?.read ? renderWikiMarkdown(page.read.text) : ""), [page?.read]);

  const onDocClick = (e: React.MouseEvent) => {
    const a = (e.target as HTMLElement).closest("a");
    if (!a || !shown) return;
    e.preventDefault();
    const href = a.getAttribute("href") ?? "";
    const target = wikiLink(href, shown, pages);
    if (target) return open(target);
    const url = openableUrl(href);
    if (url) void openUrl(url).catch(errorToast);
  };

  const listBody = () => {
    if (listError) return null;
    if (!list) return <Skeleton rows={9} />;
    if (hits) {
      const found = hitGroups(hits.found.hits, pages);
      const count = found.reduce((n, g) => n + g.pages.length, 0);
      return (
        <>
          <div role="status" className="truncate px-4 pb-1 pt-2 ui-text-12 text-muted">
            {searchLine(hits.query, count)}
          </div>
          {searchNote(hits.found.more) && <div className="px-4 pb-1 ui-text-12 text-faint">{searchNote(hits.found.more)}</div>}
          {found.map((g) => (
            <div key={g.key} role="group" aria-label={g.label || "Index"}>
              {g.label && <GroupHead host={host} label={g.label} project={g.key !== "team"} />}
              {g.pages.map(({ page: p, lines }) => (
                <button key={p.path} type="button" data-row data-hit={p.path} aria-current={p.path === shown ? "page" : undefined} className={cx(rowCls(p.path === shown), "flex-col items-stretch gap-0.5 py-2")} onClick={(e) => {
                  e.currentTarget.focus();
                  open(p.path);
                }}>
                  <span className="flex items-center gap-2">
                    <span className="min-w-0 flex-1 truncate ui-text-13.5 text-fg">
                      <Marked text={pageTitle(p)} query={hits.query} />
                    </span>
                    <Marks p={p} now={now} />
                  </span>
                  {lines.map((l) => (
                    <span key={l.line} className="truncate ui-text-12 text-muted">
                      <Marked text={l.text} query={hits.query} />
                    </span>
                  ))}
                </button>
              ))}
            </div>
          ))}
        </>
      );
    }
    if (pages.length === 0) return null;
    return (
      <>
        {groups.map((g) => {
          const { rows, showAll } = shownRows(g, expanded.has(g.key));
          return (
            <div key={g.key} role={g.label ? "group" : undefined} aria-label={g.label || undefined}>
              {g.label && <GroupHead host={host} label={g.label} project={g.key !== "team"} />}
              {rows.map((p) => (
                <PageRow key={p.path} p={p} now={now} selected={p.path === shown} failed={failed.has(p.path)} onOpen={() => open(p.path)} />
              ))}
              {showAll > 0 && (
                <Button variant="ghost" size="sm" className={cx("ml-4 mt-1", ringCls)} onClick={() => setExpanded(new Set(expanded).add(g.key))}>
                  {`Show all ${showAll}`}
                </Button>
              )}
            </div>
          );
        })}
        {groups.length === 1 && groups[0].key === "index" && <div className="px-4 py-2 ui-text-13 text-muted">No topic pages yet.</div>}
        {list.more && <div className="px-4 pb-1 pt-2 ui-text-11.5 text-faint">Not everything is shown: the wiki holds more pages than are listed.</div>}
      </>
    );
  };

  const reader = () => {
    if (!shown || !page) return null;
    const meta = (changed: number) => (
      <div className="flex flex-wrap items-center gap-2 ui-text-12.5 text-muted">
        <span>{`Changed ${longDate(changed)}`}</span>
        <span className="text-faint">·</span>
        <bdi className="font-mono ui-text-11.5 text-faint">{shown}</bdi>
      </div>
    );
    if (page.error) {
      return (
        <div>
          {current && meta(current.changed)}
          <div className="mt-4">
          <Alert tone="error" title="Couldn't read this page">
            {readFailHint(page.error)}
            <span className="mt-1 block font-mono ui-text-11.5 text-faint">{page.error}</span>
          </Alert>
          <Button size="sm" className={cx("mt-3", ringCls)} onClick={() => readPage(shown)}>
            Try again
          </Button>
          </div>
        </div>
      );
    }
    if (!page.read) return <Skeleton rows={7} />;
    const changed = page.read.changed;
    // History and Permanent come from the list, and count only while it lists this change.
    const since = readerStaleSince(changed, current, now);
    const permanent = permanentLine(changed, current);
    return (
      <>
        {meta(changed)}
        {since && (
          // One element, named by the whole line: a <p> may not be named.
          <div role="group" className="flex items-center gap-2 pt-2 ui-text-12.5 text-muted" aria-label={`Stale, ${since}`}>
            <span aria-hidden="true" className="contents">
              <StaleBadge />
              <span>{`· ${since}`}</span>
            </span>
          </div>
        )}
        {permanent && (
          <div role="group" className="flex items-center gap-2 pt-2 ui-text-12.5 text-muted" aria-label={permanent.label}>
            <BookmarkCheck size={14} className="shrink-0" aria-hidden="true" />
            <span aria-hidden="true">{permanent.text}</span>
          </div>
        )}
        {page.read.cut && <p className="m-0 pt-2 ui-text-12.5 text-muted">Only the page's first MiB is shown.</p>}
        <article
          aria-label={current ? pageTitle(current) : shown}
          className="chat-md wiki-doc selectable mt-4 max-w-[720px]"
          // Sanitized: markdown-it with HTML disabled, then DOMPurify; images as their alt text.
          dangerouslySetInnerHTML={{ __html: html }}
          onClick={onDocClick}
        />
      </>
    );
  };

  const group = current ? groupLabel(current) : null;
  return (
    <Pane className="flex h-full flex-col">
      <header data-tauri-drag-region="deep" aria-label="Wiki" className="drag flex h-ui-44 shrink-0 items-center gap-3 pl-4 pr-[10px]">
        <div className="flex min-w-0 flex-1 flex-col">
          <h1 className="truncate ui-text-14 font-semibold leading-tight text-fg">Wiki</h1>
          <span className="truncate ui-text-12 leading-tight text-muted">{list ? headLine(name, pages.length, list.more) : name}</span>
        </div>
      </header>
      {list && !list.available && (
        <div className="px-3 pt-1">
          <Alert tone="warning" title={unavailableLine(list.reason)}>
            Teammates can't read or write it until this is fixed.
          </Alert>
        </div>
      )}
      {listError ? (
        <div className="p-5">
          <Alert tone="error" title="Couldn't read the wiki on this Mac">
            {listError}
          </Alert>
          <Button size="sm" className={cx("mt-3", ringCls)} onClick={load}>
            Try again
          </Button>
        </div>
      ) : list && pages.length === 0 ? (
        <div className="flex flex-1 flex-col items-center justify-center gap-2 p-6 text-center">
          <div className="ui-text-13 font-medium text-fg">No wiki yet</div>
          <div className="max-w-sm ui-text-12 text-muted">Teammates write it as they work. Pages show up here when one of them adds the first.</div>
        </div>
      ) : (
        <div className="flex min-h-0 flex-1 pt-2">
          <nav aria-label="Wiki pages" className="flex w-[280px] shrink-0 flex-col border-r border-border">
            <label className="relative mx-3 mb-2 flex items-center">
              <Search size={13} className="pointer-events-none absolute left-2.5 text-faint" />
              <span className="sr-only">Search the wiki</span>
              <input ref={search} type="search" maxLength={200} aria-keyshortcuts="/" placeholder="Search the wiki" className={cx(inputCls, "pl-8 pr-8", fieldRingCls)} value={query} onChange={(e) => setQuery(e.target.value)} />
              {!query && (
                <span className="absolute right-2" aria-hidden="true">
                  <Kbd>/</Kbd>
                </span>
              )}
            </label>
            <div ref={scroller} className="min-h-0 flex-1 overflow-y-auto pb-3" aria-busy={!list} onKeyDown={moveFocus}>
              {listBody()}
            </div>
          </nav>
          <section aria-label="Wiki page" className="flex min-w-0 flex-1 flex-col">
            <div className="flex h-ui-38 shrink-0 items-center gap-1 border-b border-border pl-3 pr-5">
              <IconButton title="Back (⌘[)" className={ringCls} disabled={history.at <= 0} onClick={back}>
                <ChevronLeft size={14} />
              </IconButton>
              <IconButton title="Forward (⌘])" className={ringCls} disabled={history.at >= history.paths.length - 1} onClick={forward}>
                <ChevronRight size={14} />
              </IconButton>
              <nav aria-label="Wiki page path" className="ml-2 flex min-w-0 items-center gap-1 ui-text-12.5 text-muted">
                <span className="shrink-0">Wiki</span>
                {group && (
                  <>
                    <ChevronRight size={11} className="shrink-0 text-faint" />
                    <bdi className="truncate">{group}</bdi>
                  </>
                )}
                {current && (
                  <>
                    <ChevronRight size={11} className="shrink-0 text-faint" />
                    <bdi aria-current="page" className="truncate text-fg">
                      {pageTitle(current)}
                    </bdi>
                  </>
                )}
              </nav>
            </div>
            <div className="min-h-0 flex-1 overflow-y-auto px-5 pb-8 pt-4">{reader()}</div>
          </section>
        </div>
      )}
    </Pane>
  );
}
