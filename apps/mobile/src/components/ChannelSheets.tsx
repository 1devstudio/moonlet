// The channel sheets (X147): a new channel, and closing one with its summary.

import { type ReactNode, useEffect, useState } from "react";
import { ArrowUpRight, Check, Plus, X } from "lucide-react";
import { type ChannelForm, channelSessions, channelSlug, closeView, createParams, inviteMenu } from "@desktop/lib/channels";
import type { Channel } from "@desktop/lib/protocol";
import { teamRows, workspaceProjects } from "@desktop/lib/team";
import { openFromChannel, showScreen, useApp } from "../lib/app";
import { sessionBoards } from "../lib/board";
import { useBusy } from "../lib/busy";
import { closeChannel, createChannel, summaryDraft, updateChannel } from "../lib/channelData";
import { linkable, memberRows } from "../lib/channelView";
import { sessionState } from "../lib/inbox";
import { teamOf, useTeamData } from "../lib/teamData";
import { rowEnd } from "../lib/teamView";
import { TeamMark } from "../screens/Teammate";
import { HireSheet } from "./HireSheet";
import { Markdown } from "./Markdown";
import { Sheet } from "./Sheet";
import { Btn, cx } from "./ui";

const field = "h-11 scaled-text:h-auto scaled-text:min-h-11 scaled-text:py-1 scaled-text:[.flex-col>&]:shrink-0 w-full rounded-[10px] border border-border-strong bg-bg px-3 ui-text-15 outline-none";
const toggle = (list: string[], id: string) => (list.includes(id) ? list.filter((x) => x !== id) : [...list, id]);

function Chip({ on, onClick, children }: { on: boolean; onClick: () => void; children: ReactNode }) {
  return (
    <button type="button" aria-pressed={on} onClick={onClick} className="flex h-11 scaled-text:h-auto scaled-text:min-h-11 items-center">
      <span className={cx("flex h-8 scaled-text:h-auto scaled-text:min-h-8 scaled-text:py-0.5 items-center rounded-full border px-3 ui-text-13", on ? "border-fg bg-fg text-bg" : "border-border-strong")}>{children}</span>
    </button>
  );
}

function Label({ text, note, children }: { text: string; note?: string; children: ReactNode }) {
  return (
    <div className="flex flex-col gap-1.5">
      <span className="ui-text-13 text-muted">{text}</span>
      {children}
      {note && <span className="ui-text-12.5 leading-snug text-faint">{note}</span>}
    </div>
  );
}

export function NewChannelSheet({ host, workspace, onClose }: { host: string; workspace: string; onClose: () => void }) {
  const hosts = useApp((s) => s.hosts);
  const data = useApp((s) => s.data);
  const team = useTeamData((s) => teamOf(s, host));
  const d = data[host];
  const ws = d?.workspaces.find((w) => w.id === workspace);
  const projects = d && ws ? workspaceProjects(ws, d.sections, d.projects) : [];
  const [form, setForm] = useState<ChannelForm>({ name: "", projects: projects.length === 1 ? [projects[0].id] : [], goal: "", teammates: [], task: "" });
  const { busy, error, run } = useBusy();
  const tasks = linkable(sessionBoards(hosts, data, host, { workspace_id: workspace }).flatMap((b) => b.snapshot.tasks));
  const mates = inviteMenu(team, workspace, form.projects, projects, form.teammates);
  const made = createParams(workspace, form, team);
  const slug = channelSlug(form.name);
  const create = () =>
    made.ok &&
    void run(async () => {
      const id = await createChannel(host, made.params);
      onClose();
      showScreen({ kind: "channel", host, id });
    });
  return (
    <Sheet label="New channel" onClose={onClose}>
      <div className="grid flex-none grid-cols-[1fr_auto_1fr] items-center px-2 pb-1 large-text:flex large-text:flex-wrap large-text:justify-between">
        <Btn tone="ghost" className="justify-self-start" onClick={onClose}>
          Cancel
        </Btn>
        <h2 className="m-0 chrome-text-16 font-semibold large-text:-order-1 large-text:basis-full large-text:text-center">New channel</h2>
        <Btn tone="ghost" className="justify-self-end font-semibold !text-fg" disabled={busy || !made.ok} onClick={create}>
          {busy ? "Creating…" : "Create"}
        </Btn>
      </div>
      <div className="scroll flex flex-col gap-4 px-4 pb-4">
        {error && (
          <p role="alert" className="m-0 ui-text-13 text-error">
            {error}
          </p>
        )}
        <Label text="Name" note={slug ? `Any name. Teammates see it as #${slug}.` : "Any name."}>
          <input aria-label="Name" value={form.name} onChange={(e) => setForm({ ...form, name: e.target.value })} className={field} />
        </Label>
        <Label text="Projects" note={projects.length ? "Optional. A channel can cover several projects, or none." : "This workspace has no projects yet."}>
          <div role="group" aria-label="Projects" className="flex flex-wrap gap-x-1.5">
            {projects.map((p) => (
              <Chip key={p.id} on={form.projects.includes(p.id)} onClick={() => setForm({ ...form, projects: toggle(form.projects, p.id) })}>
                {p.name}
              </Chip>
            ))}
          </div>
        </Label>
        <Label text="Goal">
          <textarea aria-label="Goal" rows={2} value={form.goal} onChange={(e) => setForm({ ...form, goal: e.target.value })} placeholder="What the channel is for" className="rounded-[10px] border border-border-strong bg-bg p-3 ui-text-15 outline-none" />
        </Label>
        <Label text="Teammates" note={mates.length ? undefined : "No teammates in this workspace."}>
          {mates.length > 0 && (
            <div role="group" aria-label="Teammates" className="flex flex-wrap gap-x-1.5">
              {mates.map((m) => (
                <Chip key={m.id} on={m.checked} onClick={() => setForm({ ...form, teammates: toggle(form.teammates, m.id) })}>
                  {m.name}
                </Chip>
              ))}
            </div>
          )}
          {mates.filter((m) => m.why).map((m) => (
            <span key={m.id} className="ui-text-12.5 text-faint">{`${m.name}: ${m.why}`}</span>
          ))}
        </Label>
        {tasks.length > 0 && (
          <Label text="Link a board task (optional)" note="Tasks made in the channel go on the board either way.">
            <select aria-label="Link a board task" value={form.task} onChange={(e) => setForm({ ...form, task: e.target.value })} className={field}>
              <option value="">None</option>
              {tasks.map((t) => (
                <option key={t.key} value={t.key}>
                  {t.label}
                </option>
              ))}
            </select>
          </Label>
        )}
      </div>
    </Sheet>
  );
}

export function CloseChannelSheet({ host, c, onClose }: { host: string; c: Channel; onClose: () => void }) {
  const projects = useApp((s) => s.data[host]?.projects) ?? [];
  const team = useTeamData((s) => teamOf(s, host));
  const [summary, setSummary] = useState<string | null>(null);
  const [editing, setEditing] = useState(false);
  const [doing, setDoing] = useState("Drafting the summary…");
  const { busy, error, run } = useBusy();
  const draft = (what: string, mate?: string) => {
    setDoing(what);
    void run(async () => setSummary(await summaryDraft(host, c.id, mate)));
  };
  useEffect(() => draft("Drafting the summary…"), [host, c.id]);
  const view = closeView(c, projects, team);
  const save = () => {
    setDoing("Saving…");
    void run(async () => {
      await closeChannel(host, c.id, summary ?? "");
      onClose();
    });
  };
  return (
    <Sheet label={`Close #${c.slug}`} onClose={onClose}>
      <div className="flex flex-none flex-col gap-1 px-4 pt-1 pb-3">
        <h2 className="m-0 chrome-text-17 font-semibold">Close channel</h2>
        {view.paths.length > 0 && <span className="ui-text-13 text-muted">{!c.projects.length ? "Saved to the team's wiki:" : `Saved to the project${view.paths.length > 1 ? "s'" : "'s"} wiki:`}</span>}
        {view.paths.map((p) => (
          <code key={p} className="font-mono ui-text-12.5 break-all">
            {p}
          </code>
        ))}
        {view.taken && <span className="ui-text-13 text-muted">{view.taken}</span>}
        {view.unkept && <span className="ui-text-13 text-muted">{view.unkept}</span>}
      </div>
      <div className="scroll flex min-h-0 flex-col gap-3 px-4 pb-3">
        <div className="flex items-center">
          <h3 className="m-0 flex-1 ui-text-13 font-semibold text-muted">{editing ? "Summary" : "Summary preview"}</h3>
          <Btn tone="ghost" className="!px-1" disabled={summary === null || busy} onClick={() => setEditing(!editing)}>
            {editing ? "Preview" : "Edit"}
          </Btn>
        </div>
        {summary !== null &&
          (editing ? (
            <textarea aria-label="Summary" rows={12} value={summary} disabled={busy} onChange={(e) => setSummary(e.target.value)} className="resize-none rounded-[10px] border border-border-strong bg-bg p-3 font-mono ui-text-13 outline-none" />
          ) : (
            <div className="rounded-[12px] border border-border bg-bg px-3.5 py-3 ui-text-14.5">
              <Markdown text={summary} />
            </div>
          ))}
        {summary !== null && (
          <div className="flex flex-wrap gap-2">
            {view.rewriters.map((m) => (
              <Btn key={m.id} disabled={busy} onClick={() => draft(`${m.name} is rewriting it…`, m.id)}>
                Rewrite with {m.name}
              </Btn>
            ))}
          </div>
        )}
        {busy && (
          <span role="status" className="ui-text-13 text-muted">
            {doing}
          </span>
        )}
        {error && (
          <p role="alert" className="m-0 ui-text-13 text-error">
            {error}
          </p>
        )}
        {error && summary === null && <Btn onClick={() => draft("Drafting the summary…")}>Try again</Btn>}
      </div>
      <div className="flex flex-none flex-col gap-1 border-t border-border px-4 pt-3">
        <Btn tone="primary" disabled={!summary?.trim() || busy} onClick={save}>
          Save and archive
        </Btn>
        <Btn tone="ghost" onClick={onClose}>
          Cancel
        </Btn>
      </div>
    </Sheet>
  );
}

const SheetHead = ({ title, onClose }: { title: string; onClose: () => void }) => (
  <div className="flex flex-none items-center px-4 pb-1">
    <h2 className="m-0 min-w-0 flex-1 truncate chrome-text-17 font-semibold">{title}</h2>
    <button type="button" aria-label="Close" onClick={onClose} className="-mr-2 flex h-11 w-11 flex-none items-center justify-center text-muted">
      <X size={18} />
    </button>
  </div>
);

const row = "flex min-h-14 w-full items-center gap-3 border-b border-border text-left last:border-b-0";

/** Who is in the channel (X147): a tap adds or takes out. */
export function TeammatesSheet({ host, c, onClose }: { host: string; c: Channel; onClose: () => void }) {
  const team = useTeamData((s) => teamOf(s, host));
  const projects = useApp((s) => s.data[host]?.projects) ?? [];
  const terminals = useApp((s) => s.data[host]?.terminals);
  const [hiring, setHiring] = useState(false);
  const { busy, error, run } = useBusy();
  const states = Object.fromEntries(Object.values(terminals ?? {}).map((t) => [t.id, t.agent_state]));
  const ends = teamRows(team, c.workspace, states);
  const rows = memberRows(c, team, projects, (id) => {
    const end = ends.find((r) => r.id === id)?.end;
    return end ? rowEnd(end).label : "Resting";
  });
  if (hiring) return <HireSheet host={host} workspace={c.workspace} onClose={onClose} />;
  return (
    <Sheet label="Teammates" onClose={onClose}>
      <SheetHead title="Teammates" onClose={onClose} />
      <div className="scroll flex flex-col px-4 pb-3">
        <p className="m-0 pb-2 ui-text-13 text-muted">Checked teammates are in #{c.slug}. Tap one to add or remove them.</p>
        {error && (
          <p role="alert" className="m-0 pb-2 ui-text-13 text-error">
            {error}
          </p>
        )}
        {rows.map((m) => (
          <button key={m.id} type="button" role="checkbox" aria-checked={m.on} aria-label={`${m.name}, ${m.line}`} disabled={busy} onClick={() => void run(() => updateChannel(host, c.id, { teammates: toggle(c.teammates, m.id) }))} className={row}>
            <span className="flex">
              <TeamMark name={m.name} color={team.find((t) => t.id === m.id)?.color ?? "clay"} size={26} />
            </span>
            <span className="flex min-w-0 flex-1 flex-col">
              <span className="ui-text-15">{m.name}</span>
              <span className="truncate ui-text-13 text-muted">{m.line}</span>
            </span>
            <span className={cx("flex h-6 w-6 flex-none items-center justify-center rounded-full border", m.on ? "border-fg bg-fg text-bg" : "border-border-strong")}>{m.on && <Check size={14} />}</span>
          </button>
        ))}
        <Btn className="mt-3" onClick={() => setHiring(true)}>
          <Plus size={16} /> Hire a teammate…
        </Btn>
      </div>
    </Sheet>
  );
}

/** The channel's sessions, by project (X147). */
export function ChannelSessionsSheet({ host, c, onClose }: { host: string; c: Channel; onClose: () => void }) {
  const d = useApp((s) => s.data[host]);
  const team = useTeamData((s) => teamOf(s, host));
  if (!d) return null;
  const nameOf = (id: string) => team.find((t) => t.id === id)?.name ?? "A former teammate";
  const list = channelSessions(d.sessions, c.id, d.projects, nameOf, (id) => {
    const s = d.sessions.find((x) => x.id === id);
    return s ? sessionState(d, s) : null;
  });
  return (
    <Sheet label="Sessions" onClose={onClose}>
      <SheetHead title="Sessions" onClose={onClose} />
      <div className="scroll flex flex-col gap-4 px-4 pb-4">
        <p className="m-0 ui-text-13 text-muted">{list.summary}</p>
        {list.groups.map((g) => (
          <section key={g.project} aria-label={g.project} className="flex flex-col">
            <h3 className="m-0 ui-text-13 font-semibold text-muted">{g.project}</h3>
            {g.rows.map((s) => (
              <button key={s.id} type="button" onClick={() => openFromChannel(host, s.id, { kind: "channel", host, id: c.id })} className={cx(row, "py-2")}>
                <span className="flex min-w-0 flex-1 flex-col">
                  <span className="truncate ui-text-15">{s.name}</span>
                  <span className="truncate ui-text-13 text-muted">{[s.who, s.task, s.agent].filter(Boolean).join(" · ")}</span>
                  {s.needsYou && <span className="ui-text-13 text-blocked">Needs you</span>}
                </span>
                <ArrowUpRight size={16} className="flex-none text-faint" />
              </button>
            ))}
          </section>
        ))}
      </div>
    </Sheet>
  );
}

export function RenameChannelSheet({ host, c, onClose }: { host: string; c: Channel; onClose: () => void }) {
  const [name, setName] = useState(c.name);
  const { busy, error, setError, run } = useBusy();
  const slug = channelSlug(name);
  const save = () =>
    void run(async () => {
      if (name.trim() !== c.name) await updateChannel(host, c.id, { name: name.trim() });
      onClose();
    });
  return (
    <Sheet label="Rename channel" onClose={onClose}>
      <form
        className="flex flex-col gap-2 pb-3"
        onSubmit={(e) => {
          e.preventDefault();
          if (slug && !busy) save();
        }}
      >
        <div className="grid grid-cols-[1fr_auto_1fr] items-center px-2 large-text:flex large-text:flex-wrap large-text:justify-between">
          <Btn tone="ghost" className="justify-self-start" onClick={onClose}>
            Cancel
          </Btn>
          <h2 className="m-0 chrome-text-16 font-semibold large-text:-order-1 large-text:basis-full large-text:text-center">Rename channel</h2>
          <Btn type="submit" tone="ghost" className="justify-self-end font-semibold !text-fg" disabled={busy || !slug}>
            Save
          </Btn>
        </div>
        <div className="flex flex-col gap-1.5 px-4">
          <input
            autoFocus
            aria-label="Name"
            aria-invalid={!!error}
            value={name}
            onChange={(e) => {
              setName(e.target.value);
              setError(null);
            }}
            className={field}
          />
          {error ? (
            <span role="alert" className="ui-text-13 text-error">
              {error}
            </span>
          ) : (
            <span className="ui-text-13 text-faint">{slug ? `Teammates see it as #${slug}.` : "A channel's name needs a letter or a digit."}</span>
          )}
        </div>
      </form>
    </Sheet>
  );
}
