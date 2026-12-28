// Sessions (X40, X118): the workspace's sessions on every host, drawn as the
// desktop sidebar draws them, with chips for what needs the user, what works
// and what waits.

import { type ReactNode, useCallback, useEffect, useRef, useState } from "react";
import { ArrowDown, ChevronDown, ChevronRight, Hash, HelpCircle, Loader2, MessageCircleQuestion, MoreHorizontal, Plus, Search, Server, ShieldAlert, X } from "lucide-react";
import { rpc } from "@desktop/lib/daemon";
import { M, type Project } from "@desktop/lib/protocol";
import { baseChip } from "@desktop/lib/baseSync";
import { numberColumn, rowStyle, taskGroups } from "@desktop/lib/sessionRows";
import { channelSessionMark } from "@desktop/lib/channels";
import { BADGE_TONE, BranchIcon, cellOf, ProjectMarkView, RowGlyph, RowLabels, RowView, TaskGroupList, type RowCell } from "@desktop/components/SessionRowView";
import { useLargeText } from "../lib/textScale";
import { dropScroll, newSessionIn, showScreen, takeScroll, updateSettings, useApp, useShownWorkspace } from "../lib/app";
import { useBase, useGitStatus, usePr, useSeen } from "../lib/rowDetails";
import { type ChipId, type ProjectGroup, type SessionRow, type SessionSection, chips, filterGroups, foldsAfterTap, rowBadge, rowGlyph, rowPinned, rowTarget, sessionSections } from "../lib/sessionList";
import { useBusy } from "../lib/busy";
import { listKey, useKept, useKeptScroll } from "../lib/keptScroll";
import { sessionHost } from "../lib/copies";
import { Btn, Title, cx } from "../components/ui";
import { WorkspacePill } from "../components/WorkspacePill";
import { SectionSheet, SessionSheet } from "../components/SessionSheets";
import { NewChannelSheet } from "../components/ChannelSheets";
import { HireSheet } from "../components/HireSheet";
import { useTeamData } from "../lib/teamData";
import { rowEnd, shownTeam } from "../lib/teamView";
import { TeamMark } from "./Teammate";
import { WikiRow } from "./Wiki";
import { teamWikis } from "../lib/wiki";
import { useChannelData } from "../lib/channelData";
import { type PhoneChannel, channelHome, shownChannels } from "../lib/channelView";

const CHIP_TONE = { behind: "text-accent", pulling: "text-muted", diverged: "text-error" } as const;

/** The desktop's base chip (X13): `↓ 3` pulls the base branch on a tap. */
function BaseChip({ host, project }: { host: string; project: Project }) {
  const [base, reload] = useBase(host, project);
  const { busy, run } = useBusy();
  const chip = baseChip(base, busy);
  if (!chip) return null;
  return (
    <button
      type="button"
      aria-label={chip.title}
      disabled={busy || chip.kind !== "behind"}
      onClick={(e) => {
        e.stopPropagation();
        void run(() => rpc(host, M.gitPullBase, { path: project.path, branch: project.base_branch }), reload);
      }}
      className={cx("flex h-[26px] scaled-text:h-auto scaled-text:min-h-[26px] scaled-text:py-0.5 shrink-0 items-center gap-1 rounded-md border border-border-strong bg-panel-2 px-2 font-mono ui-text-11.5", CHIP_TONE[chip.kind])}
    >
      {chip.kind === "behind" ? <ArrowDown size={12} strokeWidth={1.75} /> : chip.kind === "pulling" ? <Loader2 size={12} strokeWidth={1.75} className="animate-spin" /> : <ShieldAlert size={12} strokeWidth={1.75} />}
      <span>{chip.text}</span>
    </button>
  );
}

/** Large text wraps a row's name: what starts the row stays level with its
 *  first line. Otherwise it is not there at all (`contents`). */
function FirstLine({ className, children }: { className: string; children: ReactNode }) {
  return <span className={cx("contents large-text:flex large-text:shrink-0 large-text:items-center", className)}>{children}</span>;
}

/** Half a second's press: the desktop's right-click (X118). A finger that
 * moves scrolls instead, and the click after a long press is dropped. */
function useLongPress(onLong: () => void) {
  const timer = useRef<number | undefined>(undefined);
  const fired = useRef(false);
  const start = useRef<{ x: number; y: number } | null>(null);
  const stop = () => window.clearTimeout(timer.current);
  return {
    onPointerDown: (e: React.PointerEvent) => {
      fired.current = false;
      start.current = { x: e.clientX, y: e.clientY };
      stop();
      timer.current = window.setTimeout(() => {
        fired.current = true;
        onLong();
      }, 500);
    },
    onPointerMove: (e: React.PointerEvent) => {
      const p = start.current;
      if (p && Math.hypot(e.clientX - p.x, e.clientY - p.y) > 8) stop();
    },
    onPointerUp: stop,
    onPointerCancel: stop,
    onPointerLeave: stop,
    onContextMenu: (e: React.MouseEvent) => {
      e.preventDefault();
      if (!fired.current) {
        stop();
        fired.current = true;
        onLong();
      }
    },
    /** True when a long press just opened the menu: the click is not a tap. */
    took: () => {
      const was = fired.current;
      fired.current = false;
      return was;
    },
  };
}

function Row({ r, cell, nested }: { r: SessionRow; cell?: RowCell; nested: boolean }) {
  // git and gh run on the host for each row: only for rows on screen.
  const [ref, seen] = useSeen();
  const [stat] = useGitStatus(r.host, seen ? r.session : undefined);
  const [pr] = usePr(r.host, seen ? r.session : undefined);
  const [menu, setMenu] = useState(false);
  const { took, ...press } = useLongPress(() => setMenu(true));
  // The session the main area shows beside the sidebar (X126).
  const open = useApp((s) => s.screen?.kind === "session" && s.screen.host === sessionHost(r.host, r.session) && s.screen.id === r.session.id);
  // The session the user came Back from, or opened beside the sidebar: scrolled into view (X40).
  const target = useApp((s) => s.scrollTo?.host === sessionHost(r.host, r.session) && s.scrollTo.id === r.session.id);
  const box = useRef<HTMLDivElement | null>(null);
  useEffect(() => {
    if (target && takeScroll(sessionHost(r.host, r.session), r.session.id)) box.current?.scrollIntoView({ block: "nearest" });
  }, [target, r.host, r.session]);
  const boxRef = useCallback(
    (el: HTMLDivElement | null) => {
      box.current = el;
      ref(el);
    },
    [ref],
  );
  const prState = pr?.state.toLowerCase();
  const channel = useChannelData((s) => channelSessionMark(r.session, s.rows[r.host] ?? []));
  const badge = rowBadge(r, stat, pr?.state);
  const large = useLargeText();
  const merged = prState === "merged";
  const marks = (
    <>
      {channel && (
        <span role="img" aria-label={channel} className="flex shrink-0 items-center text-muted">
          <Hash size={12} />
        </span>
      )}
      {/* Where the session runs, when not on its project's member (X68). */}
      {r.on && (
        <span aria-label={`on ${r.on}`} className="flex shrink-0 items-center text-muted">
          <Server size={12} />
        </span>
      )}
    </>
  );
  return (
    <div
      ref={boxRef}
      className={cx("large-text:[&>[role=button]]:h-auto large-text:[&>[role=button]]:items-start large-text:[&>[role=button]]:py-2.5", nested ? "large-text:[&>[role=button]]:min-h-[40px]" : "large-text:[&>[role=button]]:min-h-[44px]")}
    >
      <RowView
        touch
        role="button"
        aria-label={r.session.name}
        {...press}
        style={{ WebkitTouchCallout: "none", WebkitUserSelect: "none" }}
        onClick={() => !took() && !open && showScreen(rowTarget(r))}
        selected={menu || open}
        aria-current={open ? "true" : undefined}
        nested={nested}
        cell={cell}
        glyph={
          <FirstLine className="large-text:h-[calc(21px*var(--ui-scale,1))]">
            <RowGlyph glyph={rowGlyph(r, pr?.state)} pr={prState} />
          </FirstLine>
        }
        pinnedTop={rowPinned(r)}
        // Large text: the labels and badges go under the name, in its column.
        badge={large ? null : badge}
        labels={large ? undefined : r.session.labels}
        merged={!large && merged}
        name={
          large ? (
            <span className="flex min-w-0 flex-1 flex-col gap-1">
              <span className="line-clamp-3 ui-text-14 text-[#cfcfcf] [overflow-wrap:anywhere]">{r.session.name}</span>
              <span className="flex flex-wrap items-center gap-x-2.5 gap-y-1 empty:hidden [&_[data-labels]]:flex-wrap [&_[data-labels]>span:first-child]:h-auto [&_[data-labels]>span:first-child]:max-w-full [&_[data-labels]>span:first-child]:leading-normal [&_[data-labels]>span:first-child]:whitespace-normal">
                {marks}
                <RowLabels labels={r.session.labels} />
                {badge &&
                  (badge.icon ? (
                    <span role="img" aria-label={badge.text} title={badge.text} className={cx("flex shrink-0", BADGE_TONE[badge.tone])}>
                      <MessageCircleQuestion size={13} />
                    </span>
                  ) : (
                    <span className={cx("font-mono ui-text-11.5 tabular-nums", BADGE_TONE[badge.tone])}>{badge.text}</span>
                  ))}
                {merged && (
                  <span role="img" aria-label="merged" title="PR merged" className="shrink-0">
                    <BranchIcon state="merged" />
                  </span>
                )}
              </span>
            </span>
          ) : (
            <>
              <span className="min-w-0 flex-1 truncate ui-text-14 text-[#cfcfcf]">{r.session.name}</span>
              {marks}
            </>
          )
        }
      />
      {menu && <SessionSheet r={r} pr={pr} onClose={() => setMenu(false)} />}
    </div>
  );
}

/** Folds or opens what `key` folds, on the phone (X118). */
const tapFold = (key: string) => updateSettings({ collapsed: foldsAfterTap(useApp.getState().settings.collapsed ?? {}, key) });

function Group({ g }: { g: ProjectGroup }) {
  const style = useApp((s) => rowStyle(s.settings.sessionRows));
  // An ungrouped section has no heading to open it again with.
  const folded = useApp((s) => g.heading !== null && !!s.settings.collapsed?.[g.foldKey]);
  // Rows come from several hosts: their task lines are keyed by host and id.
  const lines = Object.fromEntries(g.rows.flatMap((r) => (r.task ? [[r.key, r.task]] : [])));
  const sources = g.rows.some((r) => r.sources);
  const ids = g.rows.map((r) => r.key);
  const column = style === "number" && sources ? numberColumn(ids, lines, { heading: g.heading === "project" }) : null;
  const tasks = style === "task" ? taskGroups(ids, lines, { sources, groupedByTask: g.kind === "task" }) : null;
  const row = (r: SessionRow, nested: boolean) => <Row key={r.key} r={r} nested={nested} cell={cellOf(column, r.key)} />;
  return (
    <div className="mb-1 flex flex-col large-text:[&>div>div[title]:first-child]:h-auto large-text:[&>div>div[title]>span:last-child]:whitespace-normal">
      {g.heading === "project" && g.project && (
        <div role="button" aria-expanded={!folded} aria-label={g.label} onClick={() => tapFold(g.foldKey)} className="flex h-[44px] scaled-text:h-auto scaled-text:min-h-[44px] scaled-text:shrink-0 items-center gap-2 pl-4 pr-1.5 large-text:py-1 large-text:flex-wrap large-text:gap-y-0">
          <ProjectMarkView src={g.avatar} />
          <span className="truncate ui-text-14 font-semibold text-[#d6d6d6] large-text:line-clamp-2 large-text:min-w-0 large-text:basis-[70%] large-text:whitespace-normal large-text:[overflow-wrap:anywhere]">{g.label}</span>
          {g.on && <span className="shrink-0 font-mono ui-text-11 text-faint">on {g.on}</span>}
          {column?.prefix && <span className="shrink-0 font-mono ui-text-11.5 text-faint">{column.prefix}</span>}
          {folded && <ChevronRight size={12} className="shrink-0 text-faint" />}
          <BaseChip host={g.host} project={g.project} />
          <span className="flex-1" />
          <button
            type="button"
            aria-label={`New session in ${g.label}`}
            onClick={(e) => {
              e.stopPropagation();
              newSessionIn(g.host, g.project!.id);
            }}
            className="flex h-10 w-10 items-center justify-center text-muted"
          >
            <Plus size={18} />
          </button>
        </div>
      )}
      {g.heading === "label" && (
        <div role="button" aria-expanded={!folded} aria-label={g.label} onClick={() => tapFold(g.foldKey)} className="flex h-[38px] scaled-text:h-auto scaled-text:min-h-[38px] scaled-text:shrink-0 items-center gap-1.5 pl-4 pr-3 large-text:py-1">
          <span className={cx("truncate ui-text-11.5 font-medium text-muted large-text:line-clamp-2 large-text:whitespace-normal large-text:[overflow-wrap:anywhere]", g.kind === "status" && "uppercase tracking-[0.1em]")}>{g.label}</span>
          {folded && <ChevronRight size={12} className="shrink-0 text-faint" />}
        </div>
      )}
      {!folded && !tasks && g.rows.map((r) => row(r, r.nested))}
      {!folded && tasks && <TaskGroupList tasks={tasks} row={(key) => row(g.rows.find((r) => r.key === key)!, true)} />}
    </div>
  );
}

function SectionBlock({ s, groups }: { s: SessionSection; groups: ProjectGroup[] }) {
  const folded = useApp((st) => !!st.settings.collapsed?.[s.foldKey]);
  const [menu, setMenu] = useState(false);
  return (
    <div className="mb-3">
      <div className="mx-2 flex h-[40px] scaled-text:h-auto scaled-text:min-h-[40px] items-center gap-1 rounded-lg bg-bg pl-2.5 pr-0.5 large-text:py-1">
        <button type="button" aria-expanded={!folded} onClick={() => tapFold(s.foldKey)} className="flex min-w-0 flex-1 items-center gap-1.5 self-stretch text-left">
          <span className="truncate ui-text-14 font-semibold text-muted large-text:line-clamp-2 large-text:whitespace-normal large-text:[overflow-wrap:anywhere]">{s.name}</span>
          {s.where && <span className="truncate font-mono ui-text-11 text-faint">@{s.where}</span>}
          {folded && <ChevronRight size={13} className="shrink-0 text-faint" />}
        </button>
        <button type="button" aria-label={`${s.name} options`} onClick={() => setMenu(true)} className="flex h-10 w-10 items-center justify-center text-muted">
          <MoreHorizontal size={18} />
        </button>
      </div>
      {!folded && (
        <div className="pt-1">
          {groups.map((g) => (
            <Group key={g.key} g={g} />
          ))}
        </div>
      )}
      {menu && <SectionSheet host={s.host} sec={s.sec} onClose={() => setMenu(false)} />}
    </div>
  );
}

/** The workspace's teammates above its sessions (X134); a tap opens one's
 * page, and + hires into the workspace shown. */
function TeamSection() {
  const hosts = useApp((s) => s.hosts);
  const data = useApp((s) => s.data);
  const team = useTeamData((s) => s.team);
  const boardAsks = useTeamData((s) => s.boardAsks);
  const shown = useShownWorkspace();
  const [hiring, setHiring] = useState(false);
  const open = useApp((s) => (s.screen?.kind === "teammate" ? s.screen.id : null));
  const rows = shownTeam(
    Object.fromEntries(
      Object.values(hosts).map((h) => [
        h.id,
        { status: h.status, account: data[h.id]?.account, team: team[h.id] ?? [], boardAsks: boardAsks[h.id] ?? [], states: Object.fromEntries(Object.values(data[h.id]?.terminals ?? {}).map((t) => [t.id, t.agent_state])) },
      ]),
    ),
    shown,
  );
  const canHire = !!shown && hosts[shown.host]?.status === "connected";
  const wikis = teamWikis(shown, team, (h) => hosts[h]?.status === "connected");
  if (rows.length === 0 && !canHire) return null;
  return (
    <section aria-label="Team" className="mb-3">
      <div className="mx-2 flex h-[40px] scaled-text:h-auto scaled-text:min-h-[40px] items-center gap-1 pl-2.5 pr-0.5">
        <span className="flex-1 ui-text-14 font-semibold text-muted">Team</span>
        {canHire && (
          <button type="button" aria-label="Hire a teammate" onClick={() => setHiring(true)} className="flex h-10 w-10 items-center justify-center text-muted">
            <Plus size={18} />
          </button>
        )}
      </div>
      {wikis.map((w) => (
        <WikiRow key={`${w.host}/${w.workspace}`} host={w.host} workspace={w.workspace} name={wikis.length > 1 ? (data[w.host]?.workspaces.find((x) => x.id === w.workspace)?.name ?? w.workspace) : undefined} />
      ))}
      {rows.map(({ host, row }) => {
        const end = rowEnd(row.end);
        return (
          <button
            key={`${host}/${row.id}`}
            type="button"
            data-teammate={row.name}
            onClick={() => showScreen({ kind: "teammate", host, id: row.id, tab: "chat" })}
            className={cx("mx-2 flex h-[44px] scaled-text:h-auto scaled-text:min-h-[44px] scaled-text:py-1 w-[calc(100%-1rem)] items-center gap-2.5 rounded-lg px-2.5 text-left", "large-text:items-start large-text:py-2.5", open === row.id && "bg-selected")}
          >
            <FirstLine className="large-text:h-[calc(22.5px*var(--ui-scale,1))]">
              <TeamMark name={row.name} color={row.color} size={22} />
            </FirstLine>
            <span className="contents large-text:flex large-text:min-w-0 large-text:flex-1 large-text:flex-col large-text:gap-1">
              <span className="truncate ui-text-15 large-text:line-clamp-3 large-text:whitespace-normal large-text:[overflow-wrap:anywhere]">{row.name}</span>
              <span className="contents large-text:flex large-text:flex-wrap large-text:items-center large-text:gap-x-2.5 large-text:gap-y-1">
                <span className="min-w-0 flex-1 truncate ui-text-13 text-muted large-text:flex-none large-text:max-w-full large-text:whitespace-normal">{row.role}</span>
                {end.needs ? <span aria-label={end.label} className="h-2 w-2 flex-none rounded-full bg-blocked" /> : row.end !== "rest" && <span className="flex-none ui-text-12 text-faint">{end.label}</span>}
              </span>
            </span>
          </button>
        );
      })}
      {rows.length === 0 && <div className="px-4.5 pb-1 ui-text-13.5 text-muted">No teammates yet.</div>}
      {hiring && shown && <HireSheet host={shown.host} workspace={shown.id} onClose={() => setHiring(false)} />}
    </section>
  );
}

function ChannelLine({ c, open }: { c: PhoneChannel; open: boolean }) {
  return (
    <button
      type="button"
      data-channel={c.slug}
      aria-label={c.label}
      onClick={() => showScreen({ kind: "channel", host: c.host, id: c.id })}
      className={cx("mx-2 flex h-[44px] scaled-text:h-auto scaled-text:min-h-[44px] scaled-text:py-1 w-[calc(100%-1rem)] items-center gap-2.5 rounded-lg px-2.5 text-left", "large-text:items-start large-text:py-2.5", open && "bg-selected", c.dimmed && "opacity-55")}
    >
      <FirstLine className="large-text:h-[calc(22.5px*var(--ui-scale,1))]">
        <Hash size={18} className="flex-none text-muted" />
      </FirstLine>
      <span className="contents large-text:flex large-text:min-w-0 large-text:flex-1 large-text:flex-col large-text:gap-1">
        <span className="truncate ui-text-15 large-text:line-clamp-3 large-text:whitespace-normal large-text:[overflow-wrap:anywhere]">{c.slug}</span>
        <span className="contents large-text:flex large-text:flex-wrap large-text:items-center large-text:gap-x-2.5 large-text:gap-y-1">
          <span className="min-w-0 flex-1 truncate ui-text-13 text-faint large-text:flex-none large-text:max-w-full large-text:whitespace-normal large-text:empty:hidden">{[c.workspace, c.projects].filter(Boolean).join(" · ")}</span>
          {c.needsYou ? <HelpCircle size={16} className="flex-none text-blocked" /> : c.state && <span className="flex-none ui-text-12 text-faint">{c.state}</span>}
          {c.unread > 0 && <span className="flex h-5 scaled-text:h-auto scaled-text:min-h-5 min-w-5 flex-none items-center justify-center rounded-full bg-raised px-1.5 ui-text-12">{c.unread}</span>}
          {c.needsYou && <span className="h-2 w-2 flex-none rounded-full bg-blocked" />}
        </span>
      </span>
    </button>
  );
}

/** The workspace's channels after its sessions (X147). */
function ChannelsSection() {
  const hosts = useApp((s) => s.hosts);
  const data = useApp((s) => s.data);
  const channels = useChannelData((s) => s.rows);
  const open = useApp((s) => (s.screen?.kind === "channel" ? s.screen : null));
  const [unfolded, setUnfolded] = useState(false);
  const [making, setMaking] = useState(false);
  const shown = useShownWorkspace();
  const known = Object.fromEntries(Object.values(hosts).map((h) => [h.id, { status: h.status, account: data[h.id]?.account, projects: data[h.id]?.projects ?? [], workspaces: data[h.id]?.workspaces ?? [], channels: channels[h.id] }]));
  const list = shownChannels(known, shown, Date.now());
  const home = channelHome(known, shown);
  if (!list) return null;
  const line = (c: PhoneChannel) => <ChannelLine key={`${c.host}/${c.id}`} c={c} open={open?.host === c.host && open.id === c.id} />;
  return (
    <section aria-label="Channels" className="mt-3">
      <div className="mx-2 flex h-[40px] scaled-text:h-auto scaled-text:min-h-[40px] items-center pl-2.5 pr-0.5">
        <h2 className="m-0 flex-1 ui-text-14 font-semibold text-muted">Channels</h2>
        {home && (
          <button type="button" aria-label="New channel" onClick={() => setMaking(true)} className="flex h-10 w-10 items-center justify-center text-muted">
            <Plus size={18} />
          </button>
        )}
      </div>
      {making && home && <NewChannelSheet host={home.host} workspace={home.workspace} onClose={() => setMaking(false)} />}
      {list.rows.map(line)}
      {list.rows.length === 0 && list.archived.length === 0 && <p className="m-0 px-4.5 pb-1 ui-text-13.5 text-muted">No channels yet. Start one for a feature to keep its talk, tasks and decisions together.</p>}
      {list.rows.length === 0 && list.archived.length === 0 && home && (
        <Btn className="mx-4.5 mt-1" onClick={() => setMaking(true)}>
          New channel
        </Btn>
      )}
      {list.archived.length > 0 && (
        <button type="button" aria-expanded={unfolded} onClick={() => setUnfolded(!unfolded)} className="flex h-[44px] scaled-text:h-auto scaled-text:min-h-[44px] scaled-text:py-1 w-full items-center gap-2 px-4.5 text-left ui-text-13.5 text-muted">
          {unfolded ? <ChevronDown size={16} /> : <ChevronRight size={16} />}
          Archived ({list.archived.length})
        </button>
      )}
      {unfolded && list.archived.map(line)}
    </section>
  );
}

/** The Sessions tab; or, given the sidebar's `nav`, the iPad's sidebar (X126):
 * the workspace and search on top, then `nav`, then the list. */
export function SessionsScreen({ nav }: { nav?: ReactNode } = {}) {
  const hosts = useApp((s) => s.hosts);
  const data = useApp((s) => s.data);
  const workspace = useShownWorkspace();
  // Opening a session unmounts the tab: coming back shows the same rows,
  // filtered as they were.
  const list = listKey(nav ? "sidebar" : "sessions", workspace);
  const [chip, setChip] = useKept<ChipId>(`${list}:chip`, "all");
  const [query, setQuery] = useKept<string | null>(`${list}:query`, null);
  const scroll = useKeptScroll<HTMLDivElement>(list);
  // Only a search the user just opened takes focus: one kept open must not pop the keyboard up on Back.
  const [typing, setTyping] = useState(false);
  const sections = sessionSections(hosts, data, workspace);
  const all = sections.flatMap((s) => s.groups);
  const rows = all.flatMap((g) => g.rows);
  const filtered = filterGroups(all, chip, query ?? "");
  // Rows take their scroll target first (a child's effects run before its
  // parent's); one no row took, as in a folded group, is dropped, so a
  // later unfold does not jump to it.
  const scrollTo = useApp((st) => st.scrollTo);
  useEffect(() => dropScroll(), [scrollTo]);
  const search = (
    <button
      type="button"
      aria-label="Search sessions"
      onClick={() => {
        setTyping(query === null);
        setQuery(query === null ? "" : null);
      }}
      className="pointer-hover flex h-9 w-9 items-center justify-center rounded-md text-muted"
    >
      {query === null ? <Search size={20} /> : <X size={20} />}
    </button>
  );
  return (
      <div {...scroll} className={cx("scroll h-full", nav ? "bg-panel" : "bg-window")}>
        {nav ? (
          <>
            <div className="flex items-center gap-1 pr-1 pl-3 pb-2" style={{ paddingTop: "calc(var(--safe-top) + 8px)" }}>
              <WorkspacePill />
              <span className="flex-1" />
              {search}
            </div>
            {nav}
          </>
        ) : (
          <Title
            right={
              <>
                {search}
                <WorkspacePill />
              </>
            }
          >
            Sessions
          </Title>
        )}
        {query !== null && (
          <div className="px-4 pt-3">
            <input autoFocus={typing} value={query} onChange={(e) => setQuery(e.target.value)} placeholder="Title, branch or project" className="h-10 scaled-text:h-auto scaled-text:min-h-10 scaled-text:py-1 w-full rounded-[10px] border border-border-strong bg-panel px-3 ui-text-15 outline-none" />
          </div>
        )}
        <div className="flex gap-2 overflow-x-auto px-4 pt-3 pb-3 large-text:flex-wrap">
          {chips(all).map((c) => (
            <button
              key={c.id}
              type="button"
              onClick={() => setChip(c.id)}
              className={cx("flex h-8 scaled-text:h-auto scaled-text:min-h-8 scaled-text:py-0.5 flex-none items-center gap-1.5 rounded-full border px-3 ui-text-13", chip === c.id ? "border-fg bg-fg text-bg" : "border-border-strong bg-panel text-fg")}
            >
              {c.label} <span className={chip === c.id ? "text-[#555]" : "text-faint"}>{c.count}</span>
            </button>
          ))}
        </div>
        <div className="flex flex-col pb-6">
          {chip === "all" && !query && <TeamSection />}
          {filtered.length === 0 && <div className="px-4 pt-3 ui-text-14 text-muted">{rows.length ? "No sessions match." : "No sessions yet. Start one with New."}</div>}
          {sections.map((s) => {
            const groups = filtered.filter((g) => g.sectionKey === s.key);
            // A section shows under All with nothing searched even without rows, as on the Mac.
            return groups.length || (chip === "all" && !query) ? <SectionBlock key={s.key} s={s} groups={groups} /> : null;
          })}
          {chip === "all" && !query && <ChannelsSection />}
        </div>
      </div>
  );
}
