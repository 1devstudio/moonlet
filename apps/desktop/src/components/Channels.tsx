// Channels (X146): the sidebar's Channels section, between Team and the
// workspace's sections.
import { ArrowLeft, CheckCheck, ChevronDown, ChevronRight, CornerDownLeft, FileText, Hash, Pencil, Plus, UserPlus, X } from "lucide-react";
import { useEffect, useMemo, useRef, useState } from "react";
import { type ChannelForm, channelRowView, channelSessionMark, channelSlug, closeView, createParams, inviteMenu, named, sidebarChannels } from "../lib/channels";
import { channelsOf, closeChannel, createChannel, summaryDraft, markChannelRead, openChannel, renameChannel, useChannels } from "../lib/channelStore";
import { goalMentions, insertMention } from "../lib/channelMention";
import { slashKey } from "../lib/composer";
import { cx } from "../lib/cx";
import { fromOtherDialog } from "../lib/modal";
import type { ChannelRow, Session } from "../lib/protocol";
import { shownWorkspace, useStore } from "../lib/store";
import { workspaceProjects } from "../lib/team";
import { composerPick } from "../lib/workspaces";
import type { TaskStart } from "../lib/tasks";
import { teamOf, useTeam } from "../lib/teamStore";
import { Markdown } from "./AgentView";
import { mateItems } from "./ChannelPost";
import { ContextMenu, Menu, type MenuItem } from "./Menu";
import { MentionMenu } from "./MentionMenu";
import { Segmented } from "./settings/controls";
import { InlineInput, ProjectMark } from "./Sidebar";
import { TaskSlot } from "./TaskSlot";
import { Button, Dialog, IconButton, inputCls, StateGlyph } from "./ui";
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
        <span className="flex w-[18px] shrink-0 justify-center">
          <StateGlyph state={v.glyph} size={15} />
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
              <span aria-hidden="true" className="mr-0.5 font-normal text-faint">#</span>
              {r.slug}
            </span>
            {v.projects && <span className="max-w-[45%] shrink-0 truncate ui-text-11.5 text-muted">{v.projects}</span>}
            {v.needsYou && <span role="img" aria-label="Needs you" title="Needs you" className="h-2 w-2 shrink-0 rounded-full bg-blocked" />}
            {v.unread > 0 && (
              <span aria-label={`${v.unread} unread`} className="min-w-4 shrink-0 rounded-full bg-raised px-1 text-center ui-text-11 tabular-nums text-fg">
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
const setAside = new Map<string, { form: ChannelForm; task: TaskStart | null }>();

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
  const [task, setTask] = useState<TaskStart | null>(kept?.task ?? null);
  const [busy, setBusy] = useState(false);
  const [projectQuery, setProjectQuery] = useState("");
  const [mateQuery, setMateQuery] = useState("");
  const panel = useRef<HTMLDivElement>(null);
  const made = createParams(workspace, { ...form, task: task?.key ?? "" }, team);
  const options = form.projects.length ? inviteMenu(team, workspace, form.projects, projects, form.teammates) : [];
  const picked = form.projects.flatMap((id) => projects.find((p) => p.id === id) ?? []);
  // Before a project is picked, a typed task is asked about in the one New session would start on.
  const selected = useStore((s) => s.selected);
  const selectedProject = useStore((s) => (s.selected ? s.sessions[s.selected.host]?.find((x) => x.id === s.selected!.session)?.project_id : undefined));
  const asked = picked[0] ?? composerPick(projects.map((project) => ({ host, project })), { current: selected && selectedProject ? { host: selected.host, id: selectedProject } : null })?.project;
  const invited = options.filter((t) => t.checked && !t.why);
  const mate = (id: string) => team.find((t) => t.id === id);
  const toggle = (list: string[], id: string) => (list.includes(id) ? list.filter((x) => x !== id) : [...list, id]);
  const slug = channelSlug(form.name);
  // @ in the goal lists the teammates it may have; picking one invites it too.
  const goal = useRef<HTMLTextAreaElement>(null);
  const [caret, setCaret] = useState(0);
  const [mentionSel, setMentionSel] = useState(0);
  const [mentionShut, setMentionShut] = useState(false);
  const mentions = mentionShut ? null : goalMentions(form.goal, caret, options.map((t) => ({ ...t, role: mate(t.id)?.role ?? "" })), form.projects.length > 0);
  const mention = (m: { id: string; name: string }) => {
    if (!mentions) return;
    const put = insertMention(form.goal, caret, mentions.at, m.name);
    setForm((f) => ({ ...f, goal: put.text, teammates: f.teammates.includes(m.id) ? f.teammates : [...f.teammates, m.id] }));
    setCaret(put.caret);
    setMentionSel(0);
    requestAnimationFrame(() => {
      goal.current?.focus();
      goal.current?.setSelectionRange(put.caret, put.caret);
    });
  };
  const onGoalKey = (e: React.KeyboardEvent) => {
    if (e.nativeEvent.isComposing) return;
    const rows = mentions?.rows ?? [];
    const act = mentions && e.key === "Escape" ? ({ dismiss: true } as const) : slashKey(e, rows.map((r) => r.id), Math.min(mentionSel, rows.length - 1));
    if (!act) return onEnter(e);
    e.preventDefault();
    // Escape closes the menu, not the dialog.
    e.stopPropagation();
    if ("move" in act) setMentionSel(act.move);
    else if ("accept" in act) mention(rows.find((r) => r.id === act.accept)!);
    else setMentionShut(true);
  };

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
  const invitees = mateItems(team, named(options, mateQuery), (id) => setForm((f) => ({ ...f, teammates: toggle(f.teammates, id) })));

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
          <span className="text-border-strong" aria-hidden="true">|</span>
          <TaskSlot target={{ host, id: workspace }} project={asked ? { host, id: asked.id, path: asked.path } : null} task={task} text={form.goal} onLink={setTask} onUnlink={() => setTask(null)} />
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
        <div className="relative flex min-h-[168px] flex-col px-6 pb-2 pt-4">
          {mentions && (
            <div className="absolute inset-x-6 top-full z-30">
              <MentionMenu id="goal-mentions" label="Teammates" team={team} hint="mention and invite" rows={mentions.rows} note={mentions.note} sel={mentionSel} onSel={setMentionSel} onPick={mention} className="top-0" />
            </div>
          )}
          <textarea
            ref={goal}
            aria-label="Goal"
            aria-expanded={!!mentions}
            aria-controls="goal-mentions"
            className="block min-h-[52px] w-full flex-1 resize-none bg-transparent ui-text-14 leading-[1.6] text-fg outline-none placeholder:text-faint"
            value={form.goal}
            placeholder="What is this channel for?"
            onChange={(e) => {
              setForm({ ...form, goal: e.target.value });
              setCaret(e.target.selectionStart);
              setMentionSel(0);
              setMentionShut(false);
            }}
            onSelect={(e) => setCaret(e.currentTarget.selectionStart)}
            onBlur={(e) => {
              // Not when the whole window loses the focus: the goal keeps it then.
              if (mentions && document.activeElement !== e.currentTarget) setMentionShut(true);
            }}
            onKeyDown={onGoalKey}
          />
        </div>
        <div className="flex items-center gap-2.5 px-5 pb-4">
          <Menu
            items={invitees.length ? invitees : [{ kind: "label", label: !form.projects.length ? "Pick a project first" : options.length ? "No teammate matches" : "No teammates yet" }]}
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

const SUMMARY_VIEWS = [
  { id: "edit", label: "Edit" },
  { id: "preview", label: "Preview" },
] as const;

/** Close channel (X146): the summary moonlet drafted, editable or rewritten by a teammate, saved to each project's wiki before the channel is archived. */
export function CloseChannelDialog({ host, id }: { host: string; id: string }) {
  const close = () => useStore.setState({ dialog: null });
  const c = useChannels((s) => channelsOf(s, host).find((r) => r.id === id));
  const projects = useStore((s) => s.projects[host]) ?? [];
  const team = useTeam((s) => teamOf(s, host));
  const [summary, setSummary] = useState<string | null>(null);
  const [busy, setBusy] = useState<string | null>("Drafting the summary…");
  const [shownAs, setShownAs] = useState<"edit" | "preview">("edit");
  const [writer, setWriter] = useState("moonlet");
  const draft = () => {
    setBusy("Drafting the summary…");
    // Null when it failed: nothing to save yet, and an empty page would
    // replace the one there.
    void summaryDraft(host, id).then((d) => {
      setSummary(d);
      setWriter("moonlet");
      setBusy(null);
    });
  };
  useEffect(draft, [host, id]);
  if (!c) return null;
  const view = closeView(c, projects, team);
  const rewrite = async (mate: { id: string; name: string }) => {
    setBusy(`${mate.name} is rewriting it…`);
    const d = await summaryDraft(host, id, mate.id);
    if (d !== null) {
      setSummary(d);
      setWriter(mate.name);
    }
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
      <div className="mb-3 flex flex-col gap-3">
        <p className="ui-text-12.5 text-muted">Teammates leave the channel and it turns read-only. The summary stays where they look first.</p>
        {view.paths.length > 0 && (
          <div className="flex flex-wrap items-center gap-1.5 ui-text-12.5 text-muted">
            <FileText size={13} className="shrink-0" />
            {view.paths.length > 1 ? "Saved to each project's wiki:" : "Saved to the project's wiki:"}
            {view.paths.map((path) => (
              <code key={path} className="font-mono ui-text-12 text-fg">
                {path}
              </code>
            ))}
          </div>
        )}
        {(view.taken || view.unkept) && (
          <p className="ui-text-12 text-faint">
            {view.taken} {view.unkept && <span className="text-blocked">{view.unkept}</span>}
          </p>
        )}
        <div className="flex items-center gap-3">
          <Segmented label="Summary view" value={shownAs} options={SUMMARY_VIEWS} onChange={setShownAs} />
          {summary !== null && (
            <span className="flex min-w-0 items-center gap-1.5 ui-text-12 text-faint">
              <Pencil size={12} className="shrink-0" />
              Written by {writer} from the channel. Edit before saving.
            </span>
          )}
        </div>
      </div>
      {shownAs === "preview" ? (
        <div aria-label="Summary preview" className="h-[336px] overflow-y-auto rounded-md border border-border-strong bg-panel-2 px-3 py-2 ui-text-13">
          <Markdown text={summary ?? ""} />
        </div>
      ) : (
        <textarea aria-label="Summary" className={cx(inputCls, "h-[336px] resize-none font-mono ui-text-12 leading-normal")} value={summary ?? ""} disabled={summary === null || busy !== null} onChange={(e) => setSummary(e.target.value)} />
      )}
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
