// Hire a teammate from the phone (X134): a role, a name, whom it reports
// to and what it does. It may work in every project of the workspace;
// narrowing that is done on the Mac.

import { useState } from "react";
import { type HireForm, ROLE_TEMPLATES, canHire, hireParams, nextColor, withTemplate } from "@desktop/lib/team";
import { showScreen } from "../lib/app";
import { useBusy } from "../lib/busy";
import { hire, teamOf, updateTeammate, useTeamData } from "../lib/teamData";
import { Sheet } from "./Sheet";
import { Btn, cx } from "./ui";

const field = "h-11 w-full rounded-[10px] border border-border-strong bg-bg px-3 text-[15px] outline-none";

export function HireSheet({ host, workspace, onClose }: { host: string; workspace: string; onClose: () => void }) {
  const team = useTeamData((s) => teamOf(s, host)).filter((t) => t.workspace === workspace);
  const [form, setForm] = useState<HireForm>(() => withTemplate({ name: "", role: "", instructions: "", color: nextColor(team.length), projects: [], mode: "acceptEdits" }, "CTO"));
  const [picked, setPicked] = useState("CTO");
  const [boss, setBoss] = useState("");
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
        <span className="text-[16px] font-semibold">Hire a teammate</span>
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
              className={cx("h-8 rounded-full border px-3 text-[13px]", picked === r.role ? "border-accent bg-selected" : "border-border-strong")}
            >
              {r.role}
            </button>
          ))}
        </div>
        <input aria-label="Name" value={form.name} onChange={(e) => setForm((f) => ({ ...f, name: e.target.value }))} placeholder="Name" className={field} />
        {picked === "Blank" && <input aria-label="Role name" value={form.role} onChange={(e) => setForm((f) => ({ ...f, role: e.target.value }))} placeholder="Role" className={field} />}
        <label className="flex flex-col gap-1.5">
          <span className="text-[13px] text-muted">Reports to</span>
          <select aria-label="Reports to" value={boss} onChange={(e) => setBoss(e.target.value)} className={field}>
            <option value="">You</option>
            {team.map((t) => (
              <option key={t.id} value={t.id}>{`${t.name} · ${t.role}`}</option>
            ))}
          </select>
        </label>
        <label className="flex flex-col gap-1.5">
          <span className="text-[13px] text-muted">{`What ${who} does`}</span>
          <textarea aria-label="Instructions" rows={5} value={form.instructions} onChange={(e) => setForm((f) => ({ ...f, instructions: e.target.value }))} className="rounded-[10px] border border-border-strong bg-bg p-3 text-[14.5px] leading-snug outline-none" />
        </label>
        <span className="text-[12.5px] leading-snug text-muted">{`${who.charAt(0).toUpperCase()}${who.slice(1)} may work in every project of the workspace, and its sessions ask before each change. Pick projects and modes on the Mac, in the teammate's Profile.`}</span>
        {error && <span className="text-[12.5px] text-error">{error}</span>}
        <Btn tone="primary" disabled={busy || !canHire(form)} onClick={submit}>
          {busy ? "Hiring…" : form.name.trim() ? `Hire ${form.name.trim()}` : "Hire"}
        </Btn>
      </div>
    </Sheet>
  );
}
