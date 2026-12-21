// Channels (X146): the sidebar's Channels section, between Team and the
// workspace's sections.
import { ChevronDown, ChevronRight, Hash, Pencil, CheckCheck } from "lucide-react";
import { useState } from "react";
import { channelRowView, sidebarChannels } from "../lib/channels";
import { channelsOf, markChannelRead, openChannel, renameChannel, useChannels } from "../lib/channelStore";
import { cx } from "../lib/cx";
import type { ChannelRow } from "../lib/protocol";
import { shownWorkspace, useStore } from "../lib/store";
import { ContextMenu } from "./Menu";
import { InlineInput } from "./Sidebar";

/** The Channels section: the shown workspace's channels, archived ones
 *  under "Archived (n)" a week after they closed. */
export function ChannelsSection() {
  const shown = useStore((s) => shownWorkspace(s));
  const all = useChannels((s) => channelsOf(s, shown?.host));
  const open = useChannels((s) => s.open);
  const projects = useStore((s) => (shown ? s.projects[shown.host] : undefined)) ?? [];
  const [collapsed, setCollapsed] = useState(false);
  const [archivedOpen, setArchivedOpen] = useState(false);
  const [renaming, setRenaming] = useState<string | null>(null);
  const [menu, setMenu] = useState<{ at: { x: number; y: number }; row: ChannelRow } | null>(null);
  if (!shown) return null;
  const now = Date.now();
  const { inPlace, archived } = sidebarChannels(
    all.filter((c) => c.workspace === shown.id),
    now,
  );
  const selected = open?.host === shown.host ? open.id : null;
  const rowOf = (r: ChannelRow) => {
    const v = channelRowView(r, projects, selected, now);
    return (
      <div
        key={r.id}
        role="button"
        aria-current={v.selected || undefined}
        data-channel={r.slug}
        title={v.projects}
        className={cx("group relative mx-2 flex h-ui-38 cursor-default items-center gap-2.5 rounded-md pl-2 pr-2 text-left transition-colors", v.selected ? "bg-bg" : "hover:bg-tab-hover", v.dimmed && "opacity-60")}
        onClick={() => openChannel(shown.host, r.id)}
        onDoubleClick={() => setRenaming(r.id)}
        onContextMenu={(e) => {
          e.preventDefault();
          setMenu({ at: { x: e.clientX, y: e.clientY }, row: r });
        }}
      >
        <span className="flex w-[18px] shrink-0 justify-center text-faint">
          <Hash size={14} />
        </span>
        {renaming === r.id ? (
          <InlineInput
            initial={r.name}
            onDone={(name) => {
              setRenaming(null);
              if (name && name !== r.name) void renameChannel(shown.host, r.id, name);
            }}
          />
        ) : (
          <>
            <span className={cx("min-w-0 flex-1 truncate ui-text-14", v.selected || v.unread ? "text-fg" : "text-[#cfcfcf]", v.unread > 0 && "font-semibold")}>
              {r.slug} {v.projects && <span className="ui-text-11.5 font-normal text-faint">{v.projects}</span>}
            </span>
            {v.needsYou && <span role="img" aria-label="Needs you" title="Needs you" className="h-1.5 w-1.5 shrink-0 rounded-full bg-blocked" />}
            {v.unread > 0 && (
              <span aria-label={`${v.unread} unread`} className="shrink-0 ui-text-11.5 text-muted">
                {v.unread}
              </span>
            )}
          </>
        )}
      </div>
    );
  };
  return (
    <section aria-label="Channels" className="mb-3">
      <div className="group mx-2 flex h-ui-38 items-center gap-1 rounded-lg bg-bg pl-2.5 pr-1.5">
        <button className="flex min-w-0 flex-1 items-center gap-1.5 text-left" onClick={() => setCollapsed(!collapsed)}>
          <span className="truncate ui-text-14 font-semibold text-muted group-hover:text-fg">Channels</span>
          {collapsed ? <ChevronRight size={13} className="text-faint" /> : <ChevronDown size={13} className="text-faint opacity-0 group-hover:opacity-100" />}
        </button>
      </div>
      {!collapsed && (
        <div className="pt-1">
          {inPlace.length === 0 && archived.length === 0 && <div className="mx-2 px-2 py-1.5 ui-text-13 text-faint">No channels yet.</div>}
          {inPlace.map(rowOf)}
          {archived.length > 0 && (
            <>
              <button className="mx-2 flex h-ui-34 w-[calc(100%-1rem)] items-center gap-1.5 rounded-md pl-2 text-left ui-text-13 text-faint hover:bg-tab-hover" aria-expanded={archivedOpen} onClick={() => setArchivedOpen(!archivedOpen)}>
                {archivedOpen ? <ChevronDown size={13} /> : <ChevronRight size={13} />}
                Archived ({archived.length})
              </button>
              {archivedOpen && archived.map(rowOf)}
            </>
          )}
        </div>
      )}
      {menu && (
        <ContextMenu
          at={menu.at}
          label={`#${menu.row.slug}`}
          onClose={() => setMenu(null)}
          items={[
            { label: "Rename", icon: <Pencil size={14} />, onSelect: () => setRenaming(menu.row.id) },
            { label: "Mark as read", icon: <CheckCheck size={14} />, disabled: menu.row.unread === 0 ? "Nothing unread" : undefined, onSelect: () => void markChannelRead(shown.host, menu.row) },
          ]}
        />
      )}
    </section>
  );
}
