// Channels (X146): the sidebar's Channels section, between Team and the
// workspace's sections.
import { ArrowLeft, ChevronDown, ChevronRight, Hash, Pencil, CheckCheck, Plus } from "lucide-react";
import { useEffect, useMemo, useState } from "react";
import { type ChannelForm, channelRowView, channelSessionMark, channelSlug, closeView, createParams, inviteMenu, sidebarChannels } from "../lib/channels";
import { channelsOf, closeChannel, createChannel, summaryDraft, markChannelRead, openChannel, renameChannel, useChannels } from "../lib/channelStore";
import { cx } from "../lib/cx";
import type { ChannelRow, Session } from "../lib/protocol";
import { shownWorkspace, useStore } from "../lib/store";
import { workspaceProjects } from "../lib/team";
import { teamOf, useTeam } from "../lib/teamStore";
import { ContextMenu, Menu } from "./Menu";
import { Button, Dialog, Field, IconButton, inputCls, selectCls } from "./ui";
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
  const newChannel = () => useStore.setState({ dialog: { kind: "new-channel", host: shown.host, workspace: shown.id } });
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
        tabIndex={0}
        aria-current={v.selected || undefined}
        data-channel={r.slug}
        title={v.projects}
        className={cx("group relative mx-2 flex h-ui-38 cursor-default items-center gap-2.5 rounded-md pl-2 pr-2 text-left transition-colors", v.selected ? "bg-bg" : "hover:bg-tab-hover", v.dimmed && "opacity-60")}
        onClick={() => openChannel(shown.host, r.id)}
        onKeyDown={(e) => {
          // Not a key typed into the name being changed.
          if (e.target !== e.currentTarget || (e.key !== "Enter" && e.key !== " ")) return;
          e.preventDefault();
          void openChannel(shown.host, r.id);
        }}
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
        <IconButton title="New channel" className="h-7 w-7" onClick={newChannel}>
          <Plus size={16} />
        </IconButton>
      </div>
      {!collapsed && (
        <div className="pt-1">
          {inPlace.length === 0 && archived.length === 0 && (
            <div className="mx-2 flex items-center gap-2 px-2 py-1.5 ui-text-13 text-faint">
              <span className="flex-1">No channels yet.</span>
              <Button size="sm" variant="ghost" onClick={newChannel}>
                New channel
              </Button>
            </div>
          )}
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

/** New channel (X146): projects, an optional task, the name, the goal and the teammates to invite. */
export function NewChannelDialog({ host, workspace }: { host: string; workspace: string }) {
  const close = () => useStore.setState({ dialog: null });
  const ws = useStore((s) => s.workspaces[host]?.find((w) => w.id === workspace));
  const sections = useStore((s) => s.sections[host]);
  const allProjects = useStore((s) => s.projects[host]);
  const team = useTeam((s) => teamOf(s, host));
  const projects = useMemo(() => (ws ? workspaceProjects(ws, sections ?? [], allProjects ?? []) : []), [ws, sections, allProjects]);
  const [form, setForm] = useState<ChannelForm>({ name: "", projects: projects.length === 1 ? [projects[0].id] : [], task: "", goal: "", teammates: [] });
  const [busy, setBusy] = useState(false);
  const made = createParams(workspace, form, team);
  const options = form.projects.length ? inviteMenu(team, workspace, form.projects, projects, form.teammates) : [];
  const toggle = (list: string[], id: string) => (list.includes(id) ? list.filter((x) => x !== id) : [...list, id]);
  const submit = async () => {
    if (!made.ok || busy) return;
    setBusy(true);
    const ok = await createChannel(host, made.params);
    setBusy(false);
    if (ok) close();
  };
  const pickedProjects = form.projects.flatMap((id) => projects.find((p) => p.id === id)?.name ?? []);
  const invited = form.teammates.flatMap((id) => options.find((t) => t.id === id)?.name ?? []);
  return (
    <Dialog
      title="New channel"
      width={560}
      onClose={close}
      footer={
        <>
          {!made.ok && <span className="mr-auto ui-text-12 text-faint">{made.why}</span>}
          <Button variant="ghost" onClick={close}>
            Cancel
          </Button>
          <Button variant="primary" disabled={!made.ok || busy} onClick={() => void submit()}>
            Create channel
          </Button>
        </>
      }
    >
      <div className="grid grid-cols-2 gap-3">
        <div className="mb-3">
          <span className="mb-1 block ui-text-11.5 font-medium text-muted">Projects</span>
          <Menu
            width={260}
            items={projects.map((p) => ({ label: p.name, checked: form.projects.includes(p.id), onSelect: () => setForm({ ...form, projects: toggle(form.projects, p.id) }) }))}
            trigger={(open) => (
              <button type="button" aria-label="Projects" aria-haspopup="menu" className={cx(selectCls, "text-left")} onClick={open}>
                {pickedProjects.length ? pickedProjects.join(", ") : "Pick projects"}
              </button>
            )}
          />
        </div>
        <Field label="Link a task (optional)">
          <input aria-label="Task" className={inputCls} value={form.task} placeholder="SAN-3" onChange={(e) => setForm({ ...form, task: e.target.value })} />
        </Field>
      </div>
      <Field label="Name">
        <input autoFocus aria-label="Name" className={inputCls} value={form.name} placeholder="board search" onChange={(e) => setForm({ ...form, name: e.target.value })} onKeyDown={(e) => e.key === "Enter" && void submit()} />
        {channelSlug(form.name) && <span className="mt-1 block ui-text-11 text-faint">Teammates see it as #{channelSlug(form.name)}</span>}
      </Field>
      <Field label="Goal">
        <textarea aria-label="Goal" rows={3} className={cx(inputCls, "resize-none")} value={form.goal} placeholder="What the channel is for" onChange={(e) => setForm({ ...form, goal: e.target.value })} />
      </Field>
      <div className="mb-1">
        <span className="mb-1 block ui-text-11.5 font-medium text-muted">Invite teammates</span>
        <Menu
          width={260}
          items={
            options.length
              ? options.map((t) => ({ label: t.name, checked: t.checked, disabled: t.why ?? undefined, onSelect: () => setForm({ ...form, teammates: toggle(form.teammates, t.id) }) }))
              : [{ kind: "label" as const, label: form.projects.length ? "No teammates in this workspace" : "Pick a project first" }]
          }
          trigger={(open) => (
            <button type="button" aria-label="Invite teammates" aria-haspopup="menu" className={cx(selectCls, "text-left")} onClick={open}>
              {invited.length ? invited.join(", ") : "Nobody yet"}
            </button>
          )}
        />
        <span className="mt-1 block ui-text-11 text-faint">Only teammates that may work in the channel's projects.</span>
      </div>
    </Dialog>
  );
}

/** Close channel (X146): the summary moonlet drafted, editable or rewritten by a teammate, saved to each project's wiki before the channel is archived. */
export function CloseChannelDialog({ host, id }: { host: string; id: string }) {
  const close = () => useStore.setState({ dialog: null });
  const c = useChannels((s) => channelsOf(s, host).find((r) => r.id === id));
  const projects = useStore((s) => s.projects[host]) ?? [];
  const team = useTeam((s) => teamOf(s, host));
  const [summary, setSummary] = useState<string | null>(null);
  const [busy, setBusy] = useState<string | null>("Drafting the summary…");
  const draft = () => {
    setBusy("Drafting the summary…");
    // Null when it failed: nothing to save yet, and an empty page would
    // replace the one there.
    void summaryDraft(host, id).then((d) => {
      setSummary(d);
      setBusy(null);
    });
  };
  useEffect(draft, [host, id]);
  if (!c) return null;
  const view = closeView(c, projects, team);
  const rewrite = async (mate: { id: string; name: string }) => {
    setBusy(`${mate.name} is rewriting it…`);
    const d = await summaryDraft(host, id, mate.id);
    if (d !== null) setSummary(d);
    setBusy(null);
  };
  const save = async () => {
    if (!summary?.trim() || busy) return;
    setBusy("Saving…");
    if (await closeChannel(host, id, summary)) close();
    else setBusy(null);
  };
  return (
    <Dialog
      title={`Close #${c.slug}`}
      width={600}
      onClose={close}
      footer={
        <>
          {busy && <span className="mr-auto ui-text-12 text-faint">{busy}</span>}
          <Button variant="ghost" onClick={close}>
            Cancel
          </Button>
          <Button variant="primary" disabled={!summary?.trim() || busy !== null} onClick={() => void save()}>
            Save and archive
          </Button>
        </>
      }
    >
      <p className="mb-2 ui-text-12 text-muted">{view.paths.length ? <>The summary is saved to {view.paths.map((path, i) => <span key={path}>{i > 0 && ", "}<code className="text-fg">{path}</code></span>)}.</> : null} {view.taken} {view.unkept} Then the channel is archived: its teammates' channel chats end and nobody is woken.</p>
      <textarea aria-label="Summary" rows={14} className={cx(inputCls, "resize-none font-mono ui-text-12")} value={summary ?? ""} disabled={summary === null || busy !== null} onChange={(e) => setSummary(e.target.value)} />
      {summary === null && busy === null && (
        <div className="mt-2 flex items-center gap-2 ui-text-12 text-muted">
          The summary could not be drafted.
          <Button size="sm" onClick={draft}>
            Try again
          </Button>
        </div>
      )}
      {summary !== null && view.rewriters.length > 0 && (
        <div className="mt-2 flex flex-wrap gap-1.5">
          {view.rewriters.map((m) => (
            <Button key={m.id} size="sm" variant="ghost" disabled={busy !== null} onClick={() => void rewrite(m)}>
              Rewrite with {m.name}
            </Button>
          ))}
        </div>
      )}
    </Dialog>
  );
}

/** The `#` on a session's sidebar row when a channel started it (X146). */
export function ChannelMark({ host, s }: { host: string; s: Session }) {
  const title = useChannels((c) => channelSessionMark(s, channelsOf(c, host)));
  if (!title) return null;
  return (
    <span title={title} aria-label={title} className="flex shrink-0 text-faint">
      <Hash size={13} />
    </span>
  );
}

/** Under a session's tabs when a channel started it: the way back to that channel (X146). */
export function ChannelBar({ host, s }: { host: string; s: Session }) {
  const c = useChannels((st) => channelsOf(st, host).find((r) => r.id === s.channel));
  if (!c) return null;
  return (
    <div aria-label={`In #${c.slug}`} className="flex h-ui-34 shrink-0 items-center border-b border-border px-3 ui-text-12 text-muted">
      <Button size="sm" variant="ghost" onClick={() => void openChannel(host, c.id)}>
        <ArrowLeft size={13} /> Back to #{c.slug}
      </Button>
    </div>
  );
}
