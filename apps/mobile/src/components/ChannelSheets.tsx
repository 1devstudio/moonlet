// The channel sheets (X147): a new channel, and closing one with its summary.

import { type ReactNode, useEffect, useState } from "react";
import { type ChannelForm, channelSlug, closeView, createParams, inviteMenu } from "@desktop/lib/channels";
import type { Channel } from "@desktop/lib/protocol";
import { workspaceProjects } from "@desktop/lib/team";
import { showScreen, useApp } from "../lib/app";
import { sessionBoards } from "../lib/board";
import { useBusy } from "../lib/busy";
import { closeChannel, createChannel, summaryDraft } from "../lib/channelData";
import { linkable } from "../lib/channelView";
import { teamOf, useTeamData } from "../lib/teamData";
import { Markdown } from "./Markdown";
import { Sheet } from "./Sheet";
import { Btn, cx } from "./ui";

const field = "h-11 w-full rounded-[10px] border border-border-strong bg-bg px-3 text-[15px] outline-none";
const toggle = (list: string[], id: string) => (list.includes(id) ? list.filter((x) => x !== id) : [...list, id]);

function Chip({ on, off, onClick, children }: { on: boolean; off?: string | null; onClick: () => void; children: ReactNode }) {
  return (
    <button type="button" aria-pressed={on} disabled={!!off} onClick={onClick} className="flex h-11 items-center disabled:opacity-40">
      <span className={cx("flex h-8 items-center rounded-full border px-3 text-[13px]", on ? "border-fg bg-fg text-bg" : "border-border-strong")}>{children}</span>
    </button>
  );
}

function Label({ text, note, children }: { text: string; note?: string; children: ReactNode }) {
  return (
    <div className="flex flex-col gap-1.5">
      <span className="text-[13px] text-muted">{text}</span>
      {children}
      {note && <span className="text-[12.5px] leading-snug text-faint">{note}</span>}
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
  const mates = form.projects.length ? inviteMenu(team, workspace, form.projects, projects, form.teammates) : [];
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
      <div className="grid flex-none grid-cols-[1fr_auto_1fr] items-center px-2 pb-1">
        <Btn tone="ghost" className="justify-self-start" onClick={onClose}>
          Cancel
        </Btn>
        <h2 className="m-0 text-[16px] font-semibold">New channel</h2>
        <Btn tone="ghost" className="justify-self-end font-semibold !text-fg" disabled={busy || !made.ok} onClick={create}>
          {busy ? "Creating…" : "Create"}
        </Btn>
      </div>
      <div className="scroll flex flex-col gap-4 px-4 pb-4">
        {error && (
          <p role="alert" className="m-0 text-[13px] text-error">
            {error}
          </p>
        )}
        <Label text="Name" note={slug ? `Any name. Teammates see it as #${slug}.` : "Any name."}>
          <input aria-label="Name" value={form.name} onChange={(e) => setForm({ ...form, name: e.target.value })} className={field} />
        </Label>
        <Label text="Projects" note={projects.length ? "Pick one or more. Teammates can work in any of them." : "This workspace has no projects yet."}>
          <div role="group" aria-label="Projects" className="flex flex-wrap gap-x-1.5">
            {projects.map((p) => (
              <Chip key={p.id} on={form.projects.includes(p.id)} onClick={() => setForm({ ...form, projects: toggle(form.projects, p.id) })}>
                {p.name}
              </Chip>
            ))}
          </div>
        </Label>
        <Label text="Goal">
          <textarea aria-label="Goal" rows={2} value={form.goal} onChange={(e) => setForm({ ...form, goal: e.target.value })} placeholder="What the channel is for" className="rounded-[10px] border border-border-strong bg-bg p-3 text-[15px] outline-none" />
        </Label>
        <Label text="Teammates" note={!form.projects.length ? "Pick a project first." : mates.length ? undefined : "No teammates in this workspace."}>
          {mates.length > 0 && (
            <div role="group" aria-label="Teammates" className="flex flex-wrap gap-x-1.5">
              {mates.map((m) => (
                <Chip key={m.id} on={m.checked && !m.why} off={m.why} onClick={() => setForm({ ...form, teammates: toggle(form.teammates, m.id) })}>
                  {m.name}
                </Chip>
              ))}
            </div>
          )}
          {mates.filter((m) => m.why).map((m) => (
            <span key={m.id} className="text-[12.5px] text-faint">{`${m.name}: ${m.why}`}</span>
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
        <h2 className="m-0 text-[17px] font-semibold">Close channel</h2>
        {view.paths.length > 0 && <span className="text-[13px] text-muted">{`Saved to the project${view.paths.length > 1 ? "s'" : "'s"} wiki:`}</span>}
        {view.paths.map((p) => (
          <code key={p} className="font-mono text-[12.5px] break-all">
            {p}
          </code>
        ))}
      </div>
      <div className="scroll flex min-h-0 flex-col gap-3 px-4 pb-3">
        <div className="flex items-center">
          <h3 className="m-0 flex-1 text-[13px] font-semibold text-muted">{editing ? "Summary" : "Summary preview"}</h3>
          <Btn tone="ghost" className="!px-1" disabled={summary === null || busy} onClick={() => setEditing(!editing)}>
            {editing ? "Preview" : "Edit"}
          </Btn>
        </div>
        {summary !== null &&
          (editing ? (
            <textarea aria-label="Summary" rows={12} value={summary} disabled={busy} onChange={(e) => setSummary(e.target.value)} className="resize-none rounded-[10px] border border-border-strong bg-bg p-3 font-mono text-[13px] outline-none" />
          ) : (
            <div className="rounded-[12px] border border-border bg-bg px-3.5 py-3 text-[14.5px]">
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
          <span role="status" className="text-[13px] text-muted">
            {doing}
          </span>
        )}
        {error && (
          <p role="alert" className="m-0 text-[13px] text-error">
            {error}
          </p>
        )}
        {error && summary === null && <Btn onClick={() => draft("Drafting the summary…")}>Try again</Btn>}
      </div>
      <div className="flex flex-none flex-col gap-1 border-t border-border px-4 pt-3">
        <Btn tone="primary" disabled={summary === null || busy} onClick={save}>
          Save and archive
        </Btn>
        <Btn tone="ghost" onClick={onClose}>
          Cancel
        </Btn>
      </div>
    </Sheet>
  );
}
