// The parts of the team wiki's page (X142): its alerts, badges, rows and the
// marks of its sync (10b). Titles, paths and host names are written by
// teammates or hosts: plain text in <bdi>, never Markdown, HTML or a link.
import { AlertTriangle, ChevronRight, GitCompare, RefreshCw, Server, Users } from "lucide-react";
import type { ReactNode } from "react";
import { cx } from "../lib/cx";
import type { WikiList, WikiPage, WikiSetAside } from "../lib/protocol";
import { projKey, useStore } from "../lib/store";
import { BAD_NAME_HINT, type CopyRow, type MissingCopy, badNameLabel, copyLabel, copyPath, isStale, middleCut, missingCopyLabel, shortAge, visibleName } from "../lib/teamWiki";
import { useSyncLine } from "../lib/useSyncLine";
import { ProjectMarkView } from "./SessionRowView";
import { ringCls } from "./ui";

export function Alert({ tone, title, children }: { tone: "warning" | "error"; title: string; children?: ReactNode }) {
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

export function StaleBadge() {
  return <span className="shrink-0 rounded-full border border-border-strong px-1.5 py-px ui-text-11 text-muted">Stale</span>;
}

const TwoHosts = () => (
  <span title="Changed on two hosts" className="flex shrink-0 items-center gap-1 whitespace-nowrap rounded-full border border-border-strong px-1.5 py-px ui-text-11 text-muted">
    <GitCompare size={11} />2 hosts
  </span>
);

export function Marks({ p, now }: { p: WikiPage; now: number }) {
  return (
    <span className="flex shrink-0 items-center gap-1.5" aria-hidden="true">
      {p.two_hosts && <TwoHosts />}
      {isStale(p, now) && <StaleBadge />}
      <span className="ui-text-11.5 text-faint">{shortAge(p.changed, now)}</span>
    </span>
  );
}

/** A group's head: Team-wide with the team icon, a project with its mark, as the sidebar shows it, any other with its `icon`. */
export function GroupHead({ host, label, project = false, icon }: { host: string; label: string; project?: boolean; icon?: ReactNode }) {
  const avatar = useStore((s) => {
    const id = project ? s.projects[host]?.find((p) => p.name === label)?.id : undefined;
    return id ? s.avatars[projKey(host, id)] : null;
  });
  return (
    <div className="mx-2 mt-2 flex h-7 items-center gap-1.5 px-2 ui-text-14 font-semibold text-fg" title={label}>
      {icon ?? (project ? <ProjectMarkView src={avatar} /> : <Users size={15} className="shrink-0 text-muted" />)}
      <bdi className="truncate">{label}</bdi>
    </div>
  );
}

/** A list row; focused by keyboard, it shows the system's ring (2px accent, as `.button--ring`), inside the row. */
export const rowCls = (selected: boolean) =>
  cx("mx-2 flex w-[calc(100%-16px)] items-center gap-2 rounded-md px-2 text-left outline-none focus-visible:outline-2 focus-visible:outline-solid focus-visible:-outline-offset-2 focus-visible:outline-accent", selected ? "bg-raised shadow-[inset_0_0_0_1px_var(--color-border-strong)]" : "hover:bg-tab-hover");

/** The quiet line above the list and the reader: a host offline, or catching up once that has taken a second. Always there, so a screen reader says the line when it comes. */
export function SyncLine({ list, now }: { list: WikiList | null; now: number }) {
  const { text, catching } = useSyncLine(list, now);
  const Icon = catching ? RefreshCw : Server;
  return (
    <div role="status">
      {text && (
        <span className="flex items-center gap-1.5 px-4 pb-1 pt-2 ui-text-12 text-muted">
          <Icon size={12} className="shrink-0" aria-hidden="true" />
          <bdi className="truncate">{text}</bdi>
        </span>
      )}
    </div>
  );
}

/** The bordered strip above a page's text: what is so of it, and where to go from there. */
export function Strip({ title, lines, link }: { title: string; lines: string[]; link?: { text: string; label?: string; onOpen: () => void } }) {
  return (
    <div role="group" aria-label={title} className="mt-3 flex max-w-[720px] items-start gap-3 rounded-lg border border-border-strong bg-panel-2 p-3 ui-text-12.5">
      <GitCompare size={14} className="mt-0.5 shrink-0 text-merged" aria-hidden="true" />
      <div className="flex min-w-0 flex-1 flex-col gap-1 leading-snug text-muted">
        <span className="font-medium text-fg">{title}</span>
        {lines.map((l) => (
          <span key={l} className="[overflow-wrap:anywhere]">
            {l}
          </span>
        ))}
      </div>
      {link && (
        <button type="button" aria-label={link.label} onClick={link.onOpen} className={cx("shrink-0 rounded-sm text-accent-2 hover:underline", ringCls)}>
          {link.text}
        </button>
      )}
    </div>
  );
}

/** A path as plain text on one line, cut in the middle so its file name shows. */
function CutPath({ path }: { path: string }) {
  const [start, end] = middleCut(visibleName(path));
  return (
    <span className="flex min-w-0 flex-1 ui-text-13.5 text-[#cfcfcf]">
      {start && <bdi className="truncate">{start}</bdi>}
      <bdi className="max-w-full shrink-0 truncate">{end}</bdi>
    </span>
  );
}

/** A name no host sends: text alone, as it may be a planted link. Nothing opens it or follows its path, and the arrow keys pass it by. */
function BadNameRow({ name, label, hint }: { name: string; label: string; hint: string }) {
  return (
    <div className="mx-2 px-2 py-1.5">
      <span className="sr-only">{label}</span>
      <span aria-hidden="true" className="flex flex-col gap-0.5">
        <span className="flex items-center gap-2">
          <CutPath path={name} />
          <span className="flex shrink-0 items-center gap-1 rounded-full border border-border-strong px-1.5 py-px ui-text-11 text-muted">
            <AlertTriangle size={11} className="text-blocked" />
            Not synced
          </span>
        </span>
        <span className="ui-text-12 leading-snug text-muted">{hint}</span>
      </span>
    </div>
  );
}

/** The list's last groups, or a search's: the names no host sends, then the copies whose page the list lacks. `shown` is the path open in the reader. */
export function Leftovers({ host, held, bad, copies, shown, onPage, onCopy }: { host: string; held: { path: string; line: string; opens: boolean }[]; bad: string[]; copies: MissingCopy[]; shown: string | null; onPage: (path: string) => void; onCopy: (c: WikiSetAside) => void }) {
  const said = (c: MissingCopy) => `${c.why} · set aside ${c.day} from ${c.host}`;
  return (
    <>
      {(held.length > 0 || bad.length > 0) && (
        <div role="group" aria-label="Not synced">
          <GroupHead host={host} label="Not synced" icon={<AlertTriangle size={15} className="shrink-0 text-muted" />} />
          {held.map((h) =>
            h.opens ? (
              <button key={h.path} type="button" data-row data-held={h.path} aria-label={`${visibleName(h.path)}, ${h.line}`} aria-current={shown === h.path ? "page" : undefined} onClick={() => onPage(h.path)} className={cx(rowCls(shown === h.path), "py-1.5")}>
                <span className="flex min-w-0 flex-1 flex-col gap-0.5">
                  <CutPath path={h.path} />
                  <span className="ui-text-12 leading-snug text-muted">{h.line}</span>
                </span>
                <ChevronRight size={13} className="shrink-0 text-muted" />
              </button>
            ) : (
              <BadNameRow key={h.path} name={h.path} label={`${visibleName(h.path)}, ${h.line}`} hint={h.line} />
            ),
          )}
          {bad.map((name) => (
            <BadNameRow key={name} name={name} label={badNameLabel(name)} hint={BAD_NAME_HINT} />
          ))}
        </div>
      )}
      {copies.length > 0 && (
        <div role="group" aria-label="Set-aside copies">
          <GroupHead host={host} label="Set-aside copies" icon={<GitCompare size={15} className="shrink-0 text-muted" />} />
          {copies.map((c) =>
            c.opens ? (
              <button key={c.copy.id} type="button" role="link" data-row data-copy={c.copy.id} aria-label={missingCopyLabel(c)} aria-current={shown === copyPath(c.copy) ? "page" : undefined} onClick={() => onCopy(c.copy)} className={cx(rowCls(shown === copyPath(c.copy)), "py-1.5")}>
                <GitCompare size={14} className="shrink-0 text-muted" />
                <span className="flex min-w-0 flex-1 flex-col gap-0.5">
                  <CutPath path={c.copy.page} />
                  <span className="ui-text-12 leading-snug text-muted [overflow-wrap:anywhere]">{said(c)}</span>
                </span>
                <ChevronRight size={13} className="shrink-0 text-muted" />
              </button>
            ) : (
              <BadNameRow key={c.copy.id} name={c.copy.page} label={missingCopyLabel(c)} hint={said(c)} />
            ),
          )}
        </div>
      )}
    </>
  );
}

/** A page's copies set aside, as its History shows them, newest first. */
export function HistoryCopies({ copies, onCopy }: { copies: CopyRow[]; onCopy: (c: WikiSetAside) => void }) {
  return (
    <section aria-label="Set-aside copies" className="my-5 ui-text-13">
      <h2 className="m-0 mb-1.5 flex items-center gap-1.5 ui-text-14 font-semibold text-fg">
        <GitCompare size={15} className="shrink-0 text-muted" aria-hidden="true" />
        Set-aside copies
      </h2>
      <div className="flex flex-col overflow-hidden rounded-lg border border-border [&>*+*]:border-t [&>*+*]:border-border">
        {copies.map((c) => (
          <button key={c.copy.id} type="button" data-copy={c.copy.id} aria-label={copyLabel(c)} onClick={() => onCopy(c.copy)} className="flex items-center gap-2.5 px-3 py-2 text-left outline-none hover:bg-tab-hover focus-visible:outline-2 focus-visible:outline-solid focus-visible:-outline-offset-2 focus-visible:outline-accent">
            <GitCompare size={14} className="shrink-0 text-muted" />
            <span className="shrink-0 text-fg">{`Set aside ${c.day}`}</span>
            <bdi className="min-w-0 flex-1 truncate text-muted">{`from ${c.host}`}</bdi>
            <ChevronRight size={13} className="shrink-0 text-muted" />
          </button>
        ))}
      </div>
    </section>
  );
}
