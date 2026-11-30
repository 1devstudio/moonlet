// A session's Jobs tab on the phone (X62, X63): which tabs a session has,
// and what a job's footer offers. The rows and lines are the desktop's
// (`@desktop/lib/jobs`).

import { jobWaitNote } from "@desktop/lib/jobs";
import type { Job } from "@desktop/lib/protocol";
import type { SessionTab } from "./app";

/** The session's tabs: Task after Chat when its task is on a board (X76),
 * Jobs only while it has jobs. */
export function sessionTabs(jobs: Job[], task = false): SessionTab[] {
  const tabs: SessionTab[] = task ? ["chat", "task", "terminal", "changes", "pr"] : ["chat", "terminal", "changes", "pr"];
  return jobs.length ? [...tabs, "jobs"] : tabs;
}

/** What a job's footer offers: a note above it, **Run on <host> now** for a
 * job waiting for a cloud machine or a free slot, and **Stop** with the line beside it.
 * Null once the job ended. */
export function jobFooter(job: Job, session: string, hostLabel: string): { note: string | null; runHere: string | null; stop: string } | null {
  const s = job.state;
  if (s.kind === "waiting") return { note: jobWaitNote(job, session, hostLabel), runHere: `Run on ${hostLabel} now`, stop: "" };
  if (s.kind === "running" || s.kind === "bringing_back") return { note: null, runHere: null, stop: "Changes made so far still come back." };
  return null;
}

/** The tab shown: the one asked for while the session has it, else Chat, as
 * when a reload lists no jobs any more. */
export const shownTab = (tab: SessionTab, tabs: SessionTab[]): SessionTab => (tabs.includes(tab) ? tab : "chat");

/** Whether an output box is scrolled to its end, give or take a line, so new
 * output keeps it there; a reader scrolled up stays where they are. */
export const atEnd = (el: { scrollTop: number; clientHeight: number; scrollHeight: number }): boolean => el.scrollHeight - el.scrollTop - el.clientHeight <= 24;
