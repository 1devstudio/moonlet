// The team wiki (X142 phase 4): the pages teammates write, read only here.
// A list column (index, Team-wide, each project, or search hits) and a
// reader. Titles and search lines are teammate-written: text only, in <bdi>.
import { openUrl } from "@tauri-apps/plugin-opener";
import { AlertTriangle, BookmarkCheck, ChevronLeft, ChevronRight, MoreHorizontal, Search } from "lucide-react";
import { useCallback, useEffect, useMemo, useRef, useState } from "react";
import { markParts } from "../lib/artifacts";
import { cx } from "../lib/cx";
import { rpc } from "../lib/daemon";
import { openableUrl, renderWikiMarkdown } from "../lib/markdown";
import { fromOtherDialog } from "../lib/modal";
import type { WikiHits, WikiList, WikiPage, WikiSetAside } from "../lib/protocol";
import { goSettings } from "../lib/settingsNavigation";
import { errorMessage, errorToast, useStore } from "../lib/store";
import { openWiki } from "../lib/teamStore";
import {
  type ListAgain,
  type OpenRead,
  type PageState,
  type Purge,
  type Purged,
  type WikiCall,
  type WikiHistory,
  type WikiReads,
  NO_READS,
  askAgainIn,
  badNames,
  heldOf,
  heldRows,
  pastCapLine,
  removeCopyLabel,
  removeWikiCopy,
  changedLine,
  copiesOf,
  copiesOfMissing,
  copyPage,
  copyPath,
  copyRow,
  firstPage,
  groupLabel,
  headLine,
  historyGo,
  historyStep,
  historyWithout,
  hitGroups,
  latestLine,
  lessPurged,
  listAgain,
  listAgainAfterFailure,
  listWiki,
  pageTitle,
  permanentLine,
  newerChange,
  purgeAction,
  purgeOf,
  purgeRule,
  purgeWiki,
  readFailHint,
  readAgainStarted,
  readFinished,
  readStarted,
  readWikiPage,
  readerStaleSince,
  rowLabel,
  searchLine,
  searchNote,
  searchWiki,
  shownRows,
  splitAtHistory,
  unavailableLine,
  visibleName,
  wikiGroups,
  wikiLink,
  withoutMarker,
} from "../lib/teamWiki";
import { centralHere, openOnCentral, otherHostShown, wikiLabel } from "../lib/wikiSync";
import { Menu, type MenuItem } from "./Menu";
import { PurgeDialog } from "./PurgeDialog";
import { Alert, GroupHead, HistoryCopies, Leftovers, Marks, StaleBadge, Strip, SyncLine, rowCls } from "./WikiParts";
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


/** `asked` is the page to open on, when the list has it. */
export function TeamWiki({ host, workspace, page: asked }: { host: string; workspace: string; page?: string }) {
  const call: WikiCall = useCallback((method, params) => rpc(host, method, params), [host]);
  const name = useStore((s) => s.workspaces[host]?.find((w) => w.id === workspace)?.name ?? "");
  // Another host's wiki says whose it is (10b); this Mac's says nothing of it.
  const label = useStore((s) => s.hosts[host]?.label);
  const on = otherHostShown(host, label);
  const where = on ?? "this Mac";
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
  // The copies set aside that were opened, by the path each is read by: an
  // entry of the history may be one, also once the list lacks it.
  const [opened, setOpened] = useState<ReadonlyMap<string, WikiSetAside>>(new Map());
  const copy = (shown !== null && opened.get(shown)) || null;
  const pagePath = copy ? copy.page : shown;
  const connected = useStore((s) => s.hosts[host]?.status === "connected");
  // New results (or the list again) show from the top.
  useEffect(() => scroller.current?.scrollTo({ top: 0 }), [hits]);

  const again = useRef<{ for: WikiList; open: string; next: ListAgain | null; last: ListAgain | null } | null>(null);
  // The daemon removes what was purged in its next round: until a list comes
  // without it, it is left out here.
  const purges = useRef<Purged[]>([]);
  const take = useCallback((l: WikiList) => {
    const { list: left, waiting } = lessPurged(l, purges.current, Date.now());
    purges.current = waiting;
    setList(left);
  }, []);
  const load = useCallback(() => {
    again.current = null;
    setListError(null);
    setList(null);
    listWiki(call, workspace).then(take, (e) => setListError(errorMessage(e)));
  }, [call, workspace, take]);
  useEffect(load, [load]);
  // With no page open, the first one opens, also when it comes later.
  const first = list && firstPage(list.pages, asked);
  useEffect(() => {
    if (first) setHistory((h) => (h.at >= 0 ? h : historyGo(h, first)));
  }, [first, history]);
  // An open wiki asks for its list again, so the sync line and the marks come
  // and go (10). A page the host has not indexed yet shows its file name, and
  // an open page read at a newer change than the list waits for its line: ask
  // sooner, then less often, until the list has it or 2 minutes pass (5f), a
  // failed ask included; opening the wiki again starts again.
  const [failedAsks, setFailedAsks] = useState(0);
  const openRead: OpenRead | null = page?.read && !opened.has(page.path) ? { path: page.path, changed: page.read.changed } : null;
  const openKey = openRead ? `${openRead.path}\n${openRead.changed}` : "";
  useEffect(() => {
    if (!list) return;
    if (again.current?.for !== list || again.current.open !== openKey) {
      // `last` outlives a wait given up on: a list read for the sync line does not start it again.
      const last = again.current?.next ?? again.current?.last ?? null;
      const next = listAgain(list, last, Date.now(), openRead);
      again.current = { for: list, open: openKey, next, last: next ?? last };
    }
    const next = again.current.next;
    let live = true;
    const failedAsk = () => {
      if (!live || !again.current) return;
      if (next) again.current.next = listAgainAfterFailure(next, Date.now());
      setFailedAsks((n) => n + 1);
    };
    const t = setTimeout(() => listWiki(call, workspace).then((l) => live && take(l), failedAsk), askAgainIn(list, next, purges.current));
    return () => {
      live = false;
      clearTimeout(t);
    };
    // `openRead` is read through `openKey`.
  }, [list, call, workspace, failedAsks, openKey, take]);

  // Back from the settings, where its sync may have been switched (12): asked for again at once.
  const inSettings = useStore((s) => !!s.settingsPage);
  const wasInSettings = useRef(inSettings);
  useEffect(() => {
    const back = wasInSettings.current && !inSettings;
    wasInSettings.current = inSettings;
    if (!back) return;
    let live = true;
    listWiki(call, workspace).then((l) => live && take(l), () => {});
    return () => void (live = false);
  }, [inSettings, call, workspace, take]);

  const readPage = useCallback(
    (path: string, again = false) => {
      const n = ++readCount.current;
      setReads((r) => (again ? readAgainStarted : readStarted)(r, path, n));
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
  // What was pressed in the reader goes away with it, and a copy opened from
  // the list is read next: the focus goes to the reader's title, or the reader.
  const readerBox = useRef<HTMLDivElement>(null);
  const title = useRef<HTMLHeadingElement>(null);
  const toReader = useRef(false);
  const openInReader = (path: string) => {
    toReader.current = path !== shown;
    open(path);
  };
  const openCopy = (c: WikiSetAside) => {
    setOpened((m) => new Map(m).set(copyPath(c), c));
    openInReader(copyPath(c));
  };
  useEffect(() => {
    if (toReader.current) (title.current ?? readerBox.current)?.focus();
    toReader.current = false;
  }, [shown]);
  const back = () => setHistory((h) => historyStep(h, -1));
  const forward = () => setHistory((h) => historyStep(h, 1));

  useEffect(() => {
    const onKey = (e: KeyboardEvent) => {
      // The purge dialog has the keys while it is open.
      if (fromOtherDialog(e, null)) return;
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
  const current = pages.find((p) => p.path === pagePath);
  // The page changed since it was read: its marks are of the new text, so read that.
  const newer = newerChange(page, current);
  useEffect(() => {
    if (newer !== null && shown) readPage(shown, true);
  }, [newer, shown, readPage]);
  const bad = list ? badNames(list, hits?.query) : [];
  const gone = list ? copiesOfMissing(list, hits?.query) : [];
  const empty = !!list && pages.length === 0 && !list.bad_names?.length && !list.set_aside?.length;
  const groups = useMemo(() => wikiGroups(pages), [pages]);
  const asides = list && shown && !copy ? copiesOf(list, shown) : [];
  // The strip says what the marker's lines say, so they are left out under it.
  const marked = !copy && !!current?.two_hosts;
  const parted = asides.length > 0;
  // ponytail: parted in two texts, so a reference link defined in the other half shows as text; pages use inline links.
  const html = useMemo(() => {
    if (!page?.read) return [];
    const text = marked ? withoutMarker(page.read.text) : page.read.text;
    return (parted ? splitAtHistory(text) : [text]).map(renderWikiMarkdown);
  }, [page?.read, marked, parted]);

  const onDocClick = (e: React.MouseEvent) => {
    const a = (e.target as HTMLElement).closest("a");
    if (!a || !pagePath) return;
    e.preventDefault();
    const href = a.getAttribute("href") ?? "";
    const target = wikiLink(href, pagePath, pages);
    if (target) return open(target);
    const url = openableUrl(href);
    if (url) void openUrl(url).catch(errorToast);
  };

  // Purge (10b), the desktop app's alone: in the ⋯ of the wiki and of the page or copy open, never on a row.
  const account = useStore((s) => s.accounts[host]);
  const centralHost = useStore((s) => centralHere(host, workspace, s));
  const [asking, setAsking] = useState<{ path: string | null; from: Element | null } | null>(null);
  const wikiHead = useRef<HTMLHeadingElement>(null);
  const closeAsking = () => {
    if (asking?.from instanceof HTMLElement && asking.from.isConnected) asking.from.focus();
    setAsking(null);
  };
  // As they are once the daemon has answered: the dialog may be closed, or another open, by then.
  const latest = useRef({ asking, opened });
  latest.current = { asking, opened };
  // The copy whose "Remove" was clicked once.
  const [removing, setRemoving] = useState<string | null>(null);
  const removeCopy = (path: string) => {
    if (removing !== path) return setRemoving(path);
    setRemoving(null);
    removeWikiCopy(call, workspace, path).then(
      () => {
        setHistory((h) => historyWithout(h, new Set([path])));
        load();
      },
      (e) => setListError(errorMessage(e)),
    );
  };
  const purge = async (p: Purge) => {
    await purgeWiki(call, workspace, p);
    const path = p.kind === "wiki" ? null : p.path;
    purges.current = [...purges.current, { path, at: Date.now() }];
    setList((l) => l && lessPurged(l, purges.current, Date.now()).list);
    const copies = [...latest.current.opened].filter(([, c]) => path === null || c.page === path).map(([read]) => read);
    setHistory((h) => historyWithout(h, new Set(path === null ? h.paths : [path, ...copies])));
    // Closed while it ran: the focus and a dialog opened since stay.
    if (latest.current.asking !== asking) return;
    // The page's own ⋯ goes with it: the focus goes to the wiki's title.
    wikiHead.current?.focus();
    setAsking(null);
  };
  /** The ⋯ of the page at `path`, or with null of the whole wiki: its purge, and for the wiki the way to its sync's switch (12). None when it would be empty. */
  const moreMenu = (path: string | null) => {
    const items: MenuItem[] = path === null ? [{ label: "Wiki sync settings…", onSelect: () => void goSettings({ page: "workspace", host, id: workspace, focus: "ws-wiki-sync" }) }] : [];
    const rule = list && purgeRule(list, account, path);
    const of = list && rule && purgeOf(list, path);
    if (rule && of) {
      if (items.length) items.push({ kind: "divider" });
      items.push({ label: `${purgeAction(of)}…`, danger: true, disabled: rule.disabled, onSelect: () => setAsking({ path, from: document.activeElement }) });
      const there = openOnCentral(list, account, centralHost);
      if (there) items.push({ label: there.label, onSelect: () => openWiki(there.host, workspace, { page: path ?? undefined }) });
    }
    if (!items.length) return null;
    return (
      <Menu
        align="right"
        trigger={(show) => (
          <IconButton title={path === null ? "More for the wiki" : "More for this page"} aria-haspopup="menu" className={ringCls} onClick={show}>
            <MoreHorizontal size={16} />
          </IconButton>
        )}
        items={items}
      />
    );
  };

  const listBody = () => {
    if (listError) return null;
    if (!list) return <Skeleton rows={9} />;
    const leftovers = <Leftovers host={host} held={heldRows(list, hits?.query)} bad={bad} copies={gone} shown={shown} onPage={open} onCopy={openCopy} />;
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
                <button key={p.path} type="button" data-row data-hit={p.path} aria-current={p.path === pagePath ? "page" : undefined} className={cx(rowCls(p.path === pagePath), "flex-col items-stretch gap-0.5 py-2")} onClick={(e) => {
                  e.currentTarget.focus();
                  open(p.path);
                }}>
                  <span className="flex items-center gap-2">
                    <span className="min-w-0 flex-1 truncate ui-text-13.5 text-fg">
                      <Marked text={pageTitle(p)} query={hits.query} />
                    </span>
                    <Marks p={p} now={now} />
                    {p.two_hosts && <span className="sr-only">, changed on two hosts</span>}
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
          {leftovers}
        </>
      );
    }
    return (
      <>
        {pages.length === 0 && <div className="px-4 py-2 ui-text-13 text-muted">No wiki yet</div>}
        {groups.map((g) => {
          const { rows, showAll } = shownRows(g, expanded.has(g.key));
          return (
            <div key={g.key} role={g.label ? "group" : undefined} aria-label={g.label || undefined}>
              {g.label && <GroupHead host={host} label={g.label} project={g.key !== "team"} />}
              {rows.map((p) => (
                <PageRow key={p.path} p={p} now={now} selected={p.path === pagePath} failed={failed.has(p.path)} onOpen={() => open(p.path)} />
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
        {leftovers}
        {list.more && <div className="px-4 pb-1 pt-2 ui-text-11.5 text-faint">Not everything is shown: the wiki holds more pages than are listed.</div>}
      </>
    );
  };

  const meta = (line: string | null) => (
    <div className="flex flex-wrap items-center gap-2 ui-text-12.5 text-muted">
      {line && (
        <>
          <bdi>{line}</bdi>
          <span className="text-faint">·</span>
        </>
      )}
      <bdi className="font-mono ui-text-11.5 text-faint">{pagePath}</bdi>
    </div>
  );

  /** What stands above an open copy's text: that it is one, and of what. */
  const copyHead = (c: WikiSetAside) => {
    const row = copyRow(list ?? {}, c);
    const of = copyPage(list, c.page);
    if (of === "listed")
      return (
        <>
          {meta(`Set aside ${row.day} on ${row.host}`)}
          <Strip title="Other version, set aside" lines={[`${latestLine({ host: row.host, at: c.at }, now)} · read only`]} link={{ text: "Back to the kept version", onOpen: () => openInReader(c.page) }} />
        </>
      );
    return (
      <>
        <h2 ref={title} tabIndex={-1} className="m-0 ui-text-14 font-semibold text-fg outline-none [overflow-wrap:anywhere]">
          <bdi>{visibleName(c.page)}</bdi>
        </h2>
        <Strip title={of === "deleted" ? "Set-aside copy of a deleted page" : "Set-aside copy of a page that isn't listed"} lines={[`Set aside ${row.day} from ${row.host} · read only`]} />
      </>
    );
  };

  /** What stands above a page's text: its latest change and its marks, `changed` its read's change time. */
  const pageHead = (changed: number | undefined) => {
    // History and Permanent come from the list, and count only while it lists this change.
    const since = changed === undefined ? null : readerStaleSince(changed, current, now);
    const permanent = changed === undefined ? null : permanentLine(changed, current);
    const other = asides.find((c) => c.copy.id === current?.two_hosts);
    const held = list && shown ? heldOf(list, shown) : null;
    return (
      <>
        {meta(changedLine(changed, current))}
        {held && (
          <Strip
            title={held.line}
            lines={[]}
            // The only copy left: a second click removes it.
            link={held.removable && shown ? { text: removeCopyLabel(shown, removing === shown), onOpen: () => removeCopy(shown) } : undefined}
          />
        )}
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
        {current?.two_hosts && (
          <Strip
            title="Changed on two hosts"
            lines={[...(current.latest ? [latestLine(current.latest, now)] : []), "A teammate will merge it."]}
            link={other && { text: "Other version", label: `Other version, set aside from ${other.host}`, onOpen: () => openCopy(other.copy) }}
          />
        )}
      </>
    );
  };

  const reader = () => {
    if (!shown) return null;
    const { read, error }: PageState = page?.path === shown ? page : { path: shown };
    const head = copy ? copyHead(copy) : read || current ? pageHead(read?.changed) : null;
    if (error) {
      return (
        <div>
          {head}
          <div className="mt-4">
            <Alert tone="error" title="Couldn't read this page">
              {readFailHint(error)}
              <span className="mt-1 block font-mono ui-text-11.5 text-faint">{error}</span>
            </Alert>
            <Button size="sm" className={cx("mt-3", ringCls)} onClick={() => readPage(shown)}>
              Try again
            </Button>
          </div>
        </div>
      );
    }
    // Sanitized: markdown-it with HTML disabled, then DOMPurify; images as their alt text.
    const part = (h: string | undefined) => h && <div className="chat-md wiki-doc selectable" dangerouslySetInnerHTML={{ __html: h }} onClick={onDocClick} />;
    const name = current ? pageTitle(current) : visibleName(pagePath ?? shown);
    return (
      <>
        {head}
        {!read ? (
          <Skeleton rows={7} />
        ) : (
          <>
            {read.cut && <p className="m-0 pt-2 ui-text-12.5 text-muted">Only the page's first MiB is shown.</p>}
            <article aria-label={!copy ? name : current ? `Other version of ${name}, set aside` : `Set-aside copy of ${name}`} className="mt-4 max-w-[720px]">
              {part(html[0])}
              {parted && <HistoryCopies copies={asides} onCopy={openCopy} />}
              {part(html[1])}
            </article>
          </>
        )}
      </>
    );
  };

  const synced = connected && !listError ? list : null;
  const past = pastCapLine(synced?.past_cap);
  const group = current ? groupLabel(current) : null;
  const head = list ? headLine(name, pages.length, list.more) : [name];
  return (
    <Pane className="flex h-full flex-col">
      <header data-tauri-drag-region="deep" aria-label={wikiLabel(on)} className="drag flex h-ui-44 shrink-0 items-center gap-3 pl-4 pr-[10px]">
        <div className="flex min-w-0 flex-1 flex-col">
          <h1 ref={wikiHead} tabIndex={-1} className="truncate outline-none ui-text-14 font-semibold leading-tight text-fg">Wiki</h1>
          <span className="truncate ui-text-12 leading-tight text-muted">
            {head[0]}
            {on !== null && (
              <>
                {" · on "}
                <bdi title={on} className="inline-block max-w-[24ch] truncate align-bottom">{on}</bdi>
              </>
            )}
            {head[1]}
          </span>
        </div>
        {moreMenu(null)}
      </header>
      {list && !list.available && (
        <div className="px-3 pt-1">
          <Alert tone="warning" title={unavailableLine(list.reason, where)}>
            Teammates can't read or write it until this is fixed.
          </Alert>
        </div>
      )}
      {past && (
        <div className="px-3 pt-1">
          <Alert tone="warning" title={past} />
        </div>
      )}
      {/* With the host itself out of reach, what it last said of its sync says nothing. */}
      <SyncLine list={synced} now={now} />
      {listError ? (
        <div className="p-5">
          <Alert tone="error" title={`Couldn't read the wiki on ${where}`}>
            {listError}
          </Alert>
          <Button size="sm" className={cx("mt-3", ringCls)} onClick={load}>
            Try again
          </Button>
        </div>
      ) : empty ? (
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
              <nav aria-label="Wiki page path" className="ml-2 flex min-w-0 flex-1 items-center gap-1 ui-text-12.5 text-muted">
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
                    <bdi aria-current={copy ? undefined : "page"} className={cx("truncate", !copy && "text-fg")}>
                      {pageTitle(current)}
                    </bdi>
                  </>
                )}
                {copy && (
                  <>
                    {!current && (
                      <>
                        <ChevronRight size={11} className="shrink-0 text-faint" />
                        <bdi className="truncate">{visibleName(copy.page)}</bdi>
                      </>
                    )}
                    <ChevronRight size={11} className="shrink-0 text-faint" />
                    <span aria-current="page" className="shrink-0 text-fg">
                      {current ? "Other version" : "Set-aside copy"}
                    </span>
                  </>
                )}
              </nav>
              {pagePath && moreMenu(pagePath)}
            </div>
            <div ref={readerBox} tabIndex={-1} className="min-h-0 flex-1 overflow-y-auto px-5 pb-8 pt-4 outline-none">
              {reader()}
            </div>
          </section>
        </div>
      )}
      {asking && list && <PurgeDialog list={list} sync={synced ?? {}} path={asking.path} workspace={name} onPurge={purge} onClose={closeAsking} />}
    </Pane>
  );
}
