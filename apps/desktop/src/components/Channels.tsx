// Channels (X146): the sidebar's Channels section, between Team and the
// workspace's sections.
import { ArrowLeft, CheckCheck, ChevronDown, ChevronRight, CornerDownLeft, Hash, Pencil, Plus, UserPlus, X } from "lucide-react";
import { useEffect, useMemo, useRef, useState } from "react";
import { type ChannelForm, channelRowView, channelSessionMark, channelSlug, closeView, createParams, inviteMenu, named, sidebarChannels } from "../lib/channels";
import { channelsOf, closeChannel, createChannel, summaryDraft, markChannelRead, openChannel, renameChannel, useChannels } from "../lib/channelStore";
import { linkMenu } from "../lib/composer";
import { cx } from "../lib/cx";
import { hostsApi } from "../lib/daemon";
import { fromOtherDialog } from "../lib/modal";
import type { ChannelRow, Session } from "../lib/protocol";
import { shownWorkspace, useStore } from "../lib/store";
import { workspaceProjects } from "../lib/team";
import { pasteLookup, typedTask } from "../lib/taskLinking";
import { type Task, trackerOf } from "../lib/tasks";
import { ensureTasks, lookUpPasted, originRepoOf, placedTasks, useTasks } from "../lib/tasksStore";
import { teamOf, useTeam } from "../lib/teamStore";
import { ContextMenu, Menu, type MenuItem } from "./Menu";
import { InlineInput, ProjectMark } from "./Sidebar";
import { BoardTile, Button, Dialog, IconButton, inputCls } from "./ui";
import { WorkspaceMark } from "./WorkspaceSwitcher";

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

/** What was filled in when Hire a teammate… took the New channel dialog's place, by host and workspace, for the next time it opens. */
const setAside = new Map<string, { form: ChannelForm; task: Task | null }>();

/** New channel (X146), laid out as New session: the projects and an optional task on top, the name in the branch row's place, the goal as the prompt, then the teammates to invite. */
export function NewChannelDialog({ host, workspace }: { host: string; workspace: string }) {
  const close = () => useStore.setState({ dialog: null });
  const ws = useStore((s) => s.workspaces[host]?.find((w) => w.id === workspace));
  const sections = useStore((s) => s.sections[host]);
  const allProjects = useStore((s) => s.projects[host]);
  const team = useTeam((s) => teamOf(s, host));
  const projects = useMemo(() => (ws ? workspaceProjects(ws, sections ?? [], allProjects ?? []) : []), [ws, sections, allProjects]);
  const key = `${host}/${workspace}`;
  const [kept] = useState(() => setAside.get(key));
  const [form, setForm] = useState<ChannelForm>(kept?.form ?? { name: "", projects: projects.length === 1 ? [projects[0].id] : [], task: "", goal: "", teammates: [] });
  const [task, setTask] = useState<Task | null>(kept?.task ?? null);
  const [busy, setBusy] = useState(false);
  const [projectQuery, setProjectQuery] = useState("");
  const [mateQuery, setMateQuery] = useState("");
  const panel = useRef<HTMLDivElement>(null);
  const made = createParams(workspace, { ...form, task: task?.key ?? "" }, team);
  const options = form.projects.length ? inviteMenu(team, workspace, form.projects, projects, form.teammates) : [];
  const picked = form.projects.flatMap((id) => projects.find((p) => p.id === id) ?? []);
  const invited = options.filter((t) => t.checked && !t.why);
  const mate = (id: string) => team.find((t) => t.id === id);
  const toggle = (list: string[], id: string) => (list.includes(id) ? list.filter((x) => x !== id) : [...list, id]);
  const slug = channelSlug(form.name);

  useEffect(() => void setAside.delete(key), [key]);
  // As New session: menus stop their own Escape before it bubbles here.
  useEffect(() => {
    const onKey = (e: KeyboardEvent) => {
      if (e.key === "Escape" && !fromOtherDialog(e, panel.current)) close();
    };
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
  }, []);

  const submit = async () => {
    if (!made.ok || busy) return;
    setBusy(true);
    const ok = await createChannel(host, made.params);
    setBusy(false);
    if (ok) close();
  };
  const onEnter = (e: React.KeyboardEvent) => {
    if (e.key !== "Enter" || e.shiftKey || e.nativeEvent.isComposing) return;
    e.preventDefault();
    void submit();
  };

  const projectItems: MenuItem[] = named(projects, projectQuery).map((p) => ({
    label: p.name,
    icon: <ProjectMark host={host} projectId={p.id} />,
    checked: form.projects.includes(p.id),
    keepOpen: true,
    onSelect: () => setForm((f) => ({ ...f, projects: toggle(f.projects, p.id) })),
  }));
  const mateItems: MenuItem[] = named(options, mateQuery).map((t) => ({
    label: t.name,
    icon: <WorkspaceMark name={t.name} color={mate(t.id)?.color ?? "blue"} size={18} />,
    aside: <span className="max-w-[60%] shrink-0 truncate ui-text-11.5 text-faint">{t.why ?? mate(t.id)?.role}</span>,
    checked: t.checked && !t.why,
    disabled: t.why ?? undefined,
    keepOpen: true,
    onSelect: () => setForm((f) => ({ ...f, teammates: toggle(f.teammates, t.id) })),
  }));

  return (
    <div className="fixed inset-0 z-50 flex flex-col items-center bg-black/60 pt-[12vh]" onMouseDown={close}>
      <div ref={panel} role="dialog" aria-modal="true" aria-label="New channel" className="w-[min(720px,90vw)] rounded-2xl border border-border-strong bg-[#1f1f1f] shadow-2xl" onMouseDown={(e) => e.stopPropagation()}>
        <div role="group" aria-label="Projects and task" className="flex items-center gap-2.5 border-b border-border py-3 pl-6 pr-4">
          <Menu
            items={projectItems.length ? projectItems : [{ kind: "label", label: "No project matches" }]}
            width={288}
            search={{ placeholder: "Find a project", query: projectQuery, onQuery: setProjectQuery }}
            note="Pick one or more. A channel can cover several projects."
            trigger={(open) => (
              <button type="button" aria-label={`Projects: ${picked.map((p) => p.name).join(", ") || "none"}`} aria-haspopup="menu" className="-ml-1 flex max-w-[280px] items-center gap-2 rounded-md px-1 py-1 ui-text-14 font-medium hover:bg-hover" onClick={open}>
                {picked.length ? <span className="truncate">{picked.map((p) => p.name).join(", ")}</span> : <span className="text-muted">Choose projects</span>}
                <ChevronDown size={14} className="shrink-0 text-muted" />
              </button>
            )}
          />
          <ChannelTaskSlot host={host} workspace={workspace} project={picked[0] ?? null} goal={form.goal} task={task} onTask={setTask} />
          <IconButton title="Close" className="shrink-0" onClick={close}>
            <X size={14} />
          </IconButton>
        </div>
        <div role="group" aria-label="Channel name" className="flex h-[38px] items-center gap-2 border-b border-border bg-panel-2 pl-6 pr-4 ui-text-12.5 text-muted">
          <Hash size={13} className="shrink-0" />
          <input
            autoFocus
            aria-label="Channel name"
            className="w-[220px] min-w-0 bg-transparent font-mono text-fg outline-none placeholder:text-faint"
            value={form.name}
            placeholder="board search"
            onChange={(e) => setForm({ ...form, name: e.target.value })}
            onKeyDown={onEnter}
          />
          <span className="min-w-0 truncate text-faint">{slug ? `Teammates see it as #${slug}` : "any name · new channel"}</span>
        </div>
        <div className="flex min-h-[168px] flex-col px-6 pb-2 pt-4">
          <textarea
            aria-label="Goal"
            className="block min-h-[52px] w-full flex-1 resize-none bg-transparent ui-text-14 leading-[1.6] text-fg outline-none placeholder:text-faint"
            value={form.goal}
            placeholder="What is this channel for?"
            onChange={(e) => setForm({ ...form, goal: e.target.value })}
            onKeyDown={onEnter}
          />
        </div>
        <div className="flex items-center gap-2.5 px-5 pb-4">
          <Menu
            items={mateItems.length ? mateItems : [{ kind: "label", label: !form.projects.length ? "Pick a project first" : options.length ? "No teammate matches" : "No teammates yet" }]}
            width={336}
            side="top"
            search={{ placeholder: "Find a teammate", query: mateQuery, onQuery: setMateQuery }}
            footer={[
              {
                label: "Hire a teammate…",
                icon: <Plus size={14} className="shrink-0 text-muted" />,
                onSelect: () => {
                  setAside.set(key, { form, task });
                  useStore.setState({ dialog: { kind: "hire", host, workspace } });
                },
              },
            ]}
            note="They wake only when @mentioned or assigned. Invite more at any time from the channel header."
            trigger={(open) => (
              <button type="button" aria-label={`Invite teammates: ${invited.map((t) => t.name).join(", ") || "nobody yet"}`} aria-haspopup="menu" className="flex max-w-[420px] items-center gap-2 rounded-md px-2 py-1.5 ui-text-14 hover:bg-hover" onClick={open}>
                {invited.length ? (
                  <>
                    <span className="flex shrink-0 gap-0.5">
                      {invited.map((t) => (
                        <WorkspaceMark key={t.id} name={t.name} color={mate(t.id)?.color ?? "blue"} size={14} />
                      ))}
                    </span>
                    <span className="truncate">{invited.map((t) => t.name).join(", ")}</span>
                    <span className="shrink-0 text-faint">invited</span>
                  </>
                ) : (
                  <>
                    <UserPlus size={14} className="text-muted" />
                    <span className="text-muted">Invite teammates</span>
                  </>
                )}
                <ChevronDown size={14} className="shrink-0 text-muted" />
              </button>
            )}
          />
          <span className="flex-1" />
          <button
            type="button"
            disabled={!made.ok || busy}
            title={made.ok ? undefined : made.why}
            className="flex shrink-0 items-center gap-2 rounded-lg bg-fg px-3 py-1.5 ui-text-14 font-medium text-bg hover:bg-white disabled:opacity-50"
            onClick={() => void submit()}
          >
            {busy ? "Creating…" : "Create channel"} <CornerDownLeft size={14} />
          </button>
        </div>
      </div>
    </div>
  );
}

/** The New channel dialog's task: the linked one, or a Link a task menu over the workspace's tasks, as New session has (X54). Empty without a task source. */
function ChannelTaskSlot({ host, workspace, project, goal, task, onTask }: { host: string; workspace: string; project: { id: string; path: string } | null; goal: string; task: Task | null; onTask: (t: Task | null) => void }) {
  const data = useTasks((t) => t.data[`${host}/${workspace}`]);
  const config = useTasks((t) => t.config);
  const tasks = useMemo(() => (data ? placedTasks(data) : []), [data, config]); // eslint-disable-line react-hooks/exhaustive-deps
  const [query, setQuery] = useState("");
  // A key or URL typed here is asked of its tracker when it is not among the loaded tasks.
  const [typed, setTyped] = useState<{ query: string; task: Task | null } | null>(null);
  const [lookup] = useState(() => pasteLookup());
  const originRepo = useStore((s) => (project && data ? originRepoOf(s, host, data, host, project.id) : null));
  useEffect(() => ensureTasks(host, workspace), [host, workspace]);
  useEffect(() => {
    if (!project || !query.trim()) return lookup.cancel();
    void lookup
      .query(query, () => typedTask(query, tasks, originRepo, { parse: hostsApi.parsePasted, lookUp: (p) => lookUpPasted(host, project.path, p, originRepo) }), true)
      .then((found) => found !== undefined && setTyped({ query, task: found }));
  }, [query, host, project?.path, originRepo, tasks]); // eslint-disable-line react-hooks/exhaustive-deps
  useEffect(() => () => lookup.cancel(), [lookup]);

  if (task)
    return (
      <>
        <Divider />
        <span role="group" aria-label={`Task ${task.key}`} title={task.title} className="flex h-[30px] min-w-0 flex-1 items-center gap-2 rounded-lg bg-hover pl-2 pr-1.5 ui-text-13">
          <BoardTile tracker={trackerOf(task.connection)} />
          <span className="shrink-0 font-mono ui-text-12 text-muted">{task.key}</span>
          <span className="min-w-0 truncate">{task.title}</span>
          <IconButton title="Remove the task link" className="shrink-0" onClick={() => onTask(null)}>
            <X size={12} />
          </IconButton>
        </span>
      </>
    );
  if (!data?.sources.length) return <span className="flex-1" />;
  const items: MenuItem[] = linkMenu({ pr: null }, goal, tasks, query, typed?.query === query ? typed.task : null).flatMap((section) => [
    { kind: "label" as const, label: section.label },
    ...section.tasks.map(({ task: t, hint }) => ({ label: `${t.key} ${t.title}`, hint: hint ?? undefined, onSelect: () => onTask(t) })),
  ]);
  return (
    <>
      <Divider />
      <span role="group" aria-label="Link a board task" className="flex h-[30px] min-w-0 flex-1 items-center gap-2 rounded-lg border border-dashed border-border-strong pl-2 pr-1 ui-text-13 text-muted">
        <Menu
          items={items}
          width={420}
          search={{ placeholder: "Search tasks by key or title", query, onQuery: setQuery }}
          trigger={(open) => (
            <button type="button" className="flex shrink-0 items-center gap-2 hover:text-fg" onClick={open}>
              <Plus size={13} />
              Link a task
            </button>
          )}
        />
        <span aria-hidden className="text-border-strong">
          ·
        </span>
        <span className="text-faint">optional</span>
      </span>
      <span className="flex-1" />
    </>
  );
}

const Divider = () => (
  <span aria-hidden className="text-border-strong">
    |
  </span>
);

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
