// Hire a teammate from the phone (X134): a role, a name, whom it reports
// to, what it does and the projects it may work in (X136).

import { useState } from "react";
import { type HireForm, ROLE_TEMPLATES, canHire, hireParams, nextColor, withTemplate, workspaceProjects } from "@desktop/lib/team";
import { showScreen, useApp } from "../lib/app";
import { useBusy } from "../lib/busy";
import { hire, teamOf, updateTeammate, useTeamData } from "../lib/teamData";
import { hireProjectPicks, hireProjectsNote, pickHireProject } from "../lib/teamView";
import { Sheet } from "./Sheet";
import { Btn, cx } from "./ui";

const field = "h-11 scaled-text:h-auto scaled-text:min-h-11 scaled-text:py-1 scaled-text:[.flex-col>&]:shrink-0 w-full rounded-[10px] border border-border-strong bg-bg px-3 ui-text-15 outline-none";

export function HireSheet({ host, workspace, onClose }: { host: string; workspace: string; onClose: () => void }) {
  const team = useTeamData((s) => teamOf(s, host)).filter((t) => t.workspace === workspace);
  const [form, setForm] = useState<HireForm>(() => withTemplate({ name: "", role: "", instructions: "", color: nextColor(team.length), projects: [], mode: "acceptEdits" }, "CTO"));
  const [picked, setPicked] = useState("CTO");
  const [boss, setBoss] = useState("");
  const d = useApp((s) => s.data[host]);
  const ws = d?.workspaces.find((w) => w.id === workspace);
  const projects = d && ws ? workspaceProjects(ws, d.sections, d.projects) : [];
  const { busy, error, run } = useBusy();
  const who = form.name.trim() || "the teammate";
  const submit = () =>
    void run(async () => {
      const t = await hire(host, hireParams(workspace, form));
      if (boss) await updateTeammate(host, { id: t.id, reports_to: boss });
      onClose();
      showScreen({ kind: "teammate", host, id: t.id, tab: "chat" });
    });
  return (
    <Sheet label="Hire a teammate" onClose={onClose}>
      <div className="scroll flex flex-col gap-3 px-4 pb-2">
        <span className="chrome-text-16 font-semibold">Hire a teammate</span>
        <div role="radiogroup" aria-label="Role" className="flex flex-wrap gap-1.5">
          {ROLE_TEMPLATES.map((r) => (
            <button
              key={r.role}
              type="button"
              role="radio"
              aria-checked={picked === r.role}
              onClick={() => {
                setPicked(r.role);
                setForm((f) => withTemplate(f, r.role));
              }}
              className={cx("h-8 scaled-text:h-auto scaled-text:min-h-8 scaled-text:py-0.5 rounded-full border px-3 ui-text-13", picked === r.role ? "border-accent bg-selected" : "border-border-strong")}
            >
              {r.role}
            </button>
          ))}
        </div>
        <input aria-label="Name" value={form.name} onChange={(e) => setForm((f) => ({ ...f, name: e.target.value }))} placeholder="Name" className={field} />
        {picked === "Blank" && <input aria-label="Role name" value={form.role} onChange={(e) => setForm((f) => ({ ...f, role: e.target.value }))} placeholder="Role" className={field} />}
        <label className="flex flex-col gap-1.5">
          <span className="ui-text-13 text-muted">Reports to</span>
          <select aria-label="Reports to" value={boss} onChange={(e) => setBoss(e.target.value)} className={field}>
            <option value="">You</option>
            {team.map((t) => (
              <option key={t.id} value={t.id}>{`${t.name} · ${t.role}`}</option>
            ))}
          </select>
        </label>
        <label className="flex flex-col gap-1.5">
          <span className="ui-text-13 text-muted">{`What ${who} does`}</span>
          <textarea aria-label="Instructions" rows={5} value={form.instructions} onChange={(e) => setForm((f) => ({ ...f, instructions: e.target.value }))} className="rounded-[10px] border border-border-strong bg-bg p-3 ui-text-14.5 leading-snug outline-none" />
        </label>
        {projects.length > 0 && (
          <div className="flex flex-col gap-1.5">
            <span className="ui-text-13 text-muted">Projects</span>
            <div role="group" aria-label="Projects" className="flex flex-wrap gap-1.5">
              {hireProjectPicks(form.projects, projects).map((p) => (
                <button key={p.id} type="button" aria-pressed={p.on} onClick={() => setForm((f) => ({ ...f, projects: pickHireProject(f.projects, projects, p.id) }))} className={cx("h-8 scaled-text:h-auto scaled-text:min-h-8 scaled-text:py-0.5 rounded-full border px-3 ui-text-13", p.on ? "border-accent bg-selected" : "border-border-strong")}>
                  {p.label}
                </button>
              ))}
            </div>
          </div>
        )}
        <span className="ui-text-12.5 leading-snug text-muted">{`${hireProjectsNote(form.name, form.projects, projects)} Its sessions ask before each change; pick modes on the Mac, in the teammate's Profile.`}</span>
        {error && <span className="ui-text-12.5 text-error">{error}</span>}
        <Btn tone="primary" disabled={busy || !canHire(form)} onClick={submit}>
          {busy ? "Hiring…" : form.name.trim() ? `Hire ${form.name.trim()}` : "Hire"}
        </Btn>
      </div>
    </Sheet>
  );
}
