// What the channel panel's Agents and Changes tabs and the header's task
// chip show (X146).

import { CATEGORY_LABEL, statusLabel } from "./boards";
import type { AgentState, ChannelChatState, GitStatus, Project, Session, Teammate } from "./protocol";
import { type Task, taskId } from "./tasks";
import type { TeamRow } from "./team";

const of = (sessions: readonly Session[], channel: string) => sessions.filter((s) => s.channel === channel && !s.archived);
const count = (n: number, one: string) => `${n} ${one}${n === 1 ? "" : "s"}`;

/** "+212 -30", without the side that is none. */
export const diffText = (g: Pick<GitStatus, "additions" | "deletions">) => [g.additions > 0 && `+${g.additions}`, g.deletions > 0 && `-${g.deletions}`].filter(Boolean).join(" ");

/** The Changes tab: the channel's sessions that changed files, and their total. */
export function channelChanges(sessions: readonly Session[], channel: string, projects: Pick<Project, "id" | "name">[], git: (session: string) => GitStatus | undefined): { summary: string; rows: { id: string; name: string; project: string; files: string; diff: string }[] } {
  const changed = of(sessions, channel).flatMap((s) => {
    const g = git(s.id);
    return g && g.files.length > 0 ? [{ s, g }] : [];
  });
  if (changed.length === 0) return { summary: "No changes yet", rows: [] };
  const sum = (f: (g: GitStatus) => number) => changed.reduce((n, { g }) => n + f(g), 0);
  const total = diffText({ additions: sum((g) => g.additions), deletions: sum((g) => g.deletions) });
  return {
    summary: [`${count(sum((g) => g.files.length), "file")} in ${count(changed.length, "session")}`, total].filter(Boolean).join(" · "),
    rows: changed.map(({ s, g }) => ({ id: s.id, name: s.name, project: projects.find((p) => p.id === s.project_id)?.name ?? "", files: count(g.files.length, "file"), diff: diffText(g) })),
  };
}

const WORD = (s: AgentState | null) => (s === "working" ? "working" : s === "blocked" ? "needs you" : "resting");

const chatOf = (chats: readonly ChannelChatState[], teammate: string) => chats.find((c) => c.teammate === teammate)?.state;

/** The Agents tab: the channel's teammates, each with its state, in its chat there (`chats`) or its sessions, and its sessions there. */
export function channelAgents(team: readonly Teammate[], members: readonly string[], sessions: readonly Session[], channel: string, state: (session: string) => AgentState | null, chats: readonly ChannelChatState[] = []): { id: string; name: string; role: string; state: string; sessions: { id: string; name: string; state: string }[] }[] {
  const all = of(sessions, channel);
  return members.flatMap((id) => {
    const t = team.find((x) => x.id === id);
    if (!t) return [];
    const mine = all.filter((s) => s.teammate === id).map((s) => ({ id: s.id, name: s.name, state: WORD(state(s.id)) }));
    const at = [WORD(chatOf(chats, id) ?? null), ...mine.map((s) => s.state)];
    const word = t.paused ? "paused" : t.at_limit ? "at its daily limit" : at.includes("working") ? "working" : at.includes("needs you") ? "needs you" : "resting";
    return [{ id: t.id, name: t.name, role: t.role, state: word, sessions: mine }];
  });
}

/** The strip over a channel's composer: which of its teammates are at work, in their own chat, in their chat in the channel (`chats`) or in one of its sessions (`working`), and which wait or cannot; those that rest go unsaid. What one does in the channel goes before what its own chat does. */
export function agentsLine(members: readonly Pick<TeamRow, "id" | "name" | "end">[], working: readonly { teammate?: string | null }[], chats: readonly ChannelChatState[] = []): { text: string; working: number } {
  const here = (id: string): TeamRow["end"] => {
    const chat = chatOf(chats, id);
    return chat === "working" || working.some((s) => s.teammate === id) ? "working" : chat === "blocked" ? "ask" : "rest";
  };
  const doing = (m: Pick<TeamRow, "id" | "end">) => (m.end === "paused" || m.end === "limit" || here(m.id) === "rest" ? m.end : here(m.id));
  const said = members.map((m) => ({ name: m.name, end: doing(m) })).filter((m) => m.end !== "rest");
  const word = { working: "is working", ask: "needs you", paused: "is paused", limit: "is at its daily limit", rest: "" };
  return { text: said.map((m) => `${m.name} ${word[m.end]}`).join(" · ") || "No one is working", working: said.filter((m) => m.end === "working").length };
}

/** A task's state as its board names it, or empty for one the app does not have. */
export const boardState = (t: Task | undefined): string => statusLabel((t && (t.tracker?.state ?? t.github?.project?.status ?? CATEGORY_LABEL[t.column as keyof typeof CATEGORY_LABEL])) || "");

/** The header's chip of the linked task `key`, with its state on the board and its id there, when `tasks` has it. */
export function taskChip(key: string, tasks: readonly Task[]): { text: string; id: string | null } {
  const t = tasks.find((x) => x.key === key);
  if (!t) return { text: `Task ${key}`, id: null };
  return { text: [`Task ${key}`, boardState(t)].filter(Boolean).join(" · "), id: taskId(t) };
}
