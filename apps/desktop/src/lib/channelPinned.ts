// What a channel keeps pinned (X146), as its right panel's Channel tab
// shows it: the goal, the recorded Decisions and the open questions.

import type { Author, ChannelPinned } from "./protocol";
import { dollars } from "./team";

export interface PinnedGroups {
  goal: string;
  decisions: { id: string; text: string; line: string }[];
  /** `yours` when asked of the user, who may answer it. */
  open: { id: string; kind: "Ask" | "Blocker"; text: string; line: string; yours: boolean }[];
  /** What its chats and sessions cost today: shown, never limited. */
  spend: string;
}

export function pinnedGroups(p: ChannelPinned, nameOf: (id: string) => string, time: (at: number) => string): PinnedGroups {
  const who = (a: Author) => (a.kind === "teammate" ? nameOf(a.id) : a.kind === "user" ? "You" : "moonlet");
  return {
    goal: p.goal.trim() || "No goal yet.",
    decisions: p.decisions.map((d) => {
      const at = d.decision && d.decision.state !== "proposed" ? time(d.decision.at) : "";
      // A teammate's Decision stands once the user approved it.
      return { id: d.id, text: d.text, line: d.author.kind === "teammate" ? `${who(d.author)} · approved by you ${at}` : `${who(d.author)} · ${at}` };
    }),
    open: p.open.map((q) => {
      const to = q.to ?? [];
      const mine = q.author.kind === "user";
      const whom = to.length ? ` ${to.map(nameOf).join(", ")}` : mine ? "" : " you";
      return { id: q.id, kind: q.kind === "blocker" ? "Blocker" : "Ask", text: q.text, line: `${who(q.author)} asked${whom}`, yours: to.length === 0 && !mine };
    }),
    spend: p.spent_today ? `${dollars(p.spent_today)} today` : "Nothing today",
  };
}

/** The bar over the feed while the panel is closed: the goal's first line, then what there is of the rest. */
export function summaryBar(p: ChannelPinned): { goal: string; decisions: string | null; open: string | null; tasks: string | null } {
  const count = (n: number, one: string) => (n ? `${n} ${one}${n === 1 ? "" : "s"}` : null);
  const tasks = p.tasks ?? [];
  return {
    goal: p.goal.trim().split("\n")[0] || "No goal yet.",
    decisions: count(p.decisions.length, "decision"),
    open: count(p.open.length, "open question"),
    tasks: tasks.length ? `${tasks.filter((t) => t.state === "completed").length}/${tasks.length} tasks` : null,
  };
}
