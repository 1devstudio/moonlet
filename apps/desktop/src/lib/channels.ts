import type { Channel, ChannelRow, Project, Session } from "./protocol";

/** What a channel's row in the sidebar shows (X146). */
export interface ChannelRowView {
  label: string;
  /** Its projects' names, as "jaunt · reblnc". */
  projects: string;
  needsYou: boolean;
  unread: number;
  selected: boolean;
  /** Archived in the last 7 days: shown dimmed, still in place. */
  dimmed: boolean;
}

/** How long an archived channel keeps its place in the section, dimmed. */
export const ARCHIVED_IN_PLACE_MS = 7 * 24 * 60 * 60 * 1000;

/** Row `row` as the sidebar shows it at `now`, with `selected` the open channel's id. */
export function channelRowView(row: ChannelRow, projects: Pick<Project, "id" | "name">[], selected: string | null, now: number): ChannelRowView {
  const names = row.projects.flatMap((id) => projects.find((p) => p.id === id)?.name ?? []);
  return {
    label: `#${row.slug}`,
    projects: names.join(" · "),
    needsYou: row.needs_you,
    unread: row.unread,
    selected: row.id === selected,
    dimmed: row.state === "archived" && now - (row.at ?? 0) < ARCHIVED_IN_PLACE_MS,
  };
}

/** The rows of the Channels section (X146), and those under "Archived (n)": archived more than 7 days before `now`. */
export function sidebarChannels(rows: ChannelRow[], now: number): { inPlace: ChannelRow[]; archived: ChannelRow[] } {
  const moved = (r: ChannelRow) => r.state === "archived" && now - (r.at ?? 0) >= ARCHIVED_IN_PLACE_MS;
  return { inPlace: rows.filter((r) => !moved(r)), archived: rows.filter(moved) };
}

/** The `#` mark's title on a session's row when it belongs to a channel (X146), such as "in #board-search". */
export function channelSessionMark(session: Pick<Session, "channel">, channels: Pick<Channel, "id" | "slug">[]): string | null {
  const c = session.channel ? channels.find((c) => c.id === session.channel) : undefined;
  return c ? `in #${c.slug}` : null;
}
