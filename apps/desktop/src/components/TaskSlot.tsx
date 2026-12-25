// The task of what a dialog starts (X54): New session and New channel (X146)
// draw and link it the same way.
import { Plus, X } from "lucide-react";
import { useEffect, useMemo, useRef, useState } from "react";
import { linkMenu, showsLinkSlot, suggestedTask } from "../lib/composer";
import { hostsApi } from "../lib/daemon";
import type { IssueRef } from "../lib/protocol";
import { useStore } from "../lib/store";
import { pasteLookup, typedTask } from "../lib/taskLinking";
import type { Task, TaskStart } from "../lib/tasks";
import { composerTask, ensureTasks, lookUpPasted, originRepoOf, placedTasks, useTasks } from "../lib/tasksStore";
import { wsKey } from "../lib/workspaces";
import { Menu, type MenuItem } from "./Menu";
import { BoardTile, IconButton } from "./ui";

/** The linked task's chip, else a slot that links one of workspace `target`'s tasks; only the spare width without a task source. */
export function TaskSlot({
  target,
  project,
  task,
  pr = null,
  text,
  worktree = false,
  onLink,
  onUnlink,
}: {
  target: { host: string; id: string } | null;
  /** Where a typed key or URL is asked about, `#12` in its repository. */
  project: { host: string; id: string; path: string } | null;
  task: Pick<TaskStart, "key" | "kind" | "title"> | null;
  /** The picked PR, which can point at a task. */
  pr?: IssueRef | null;
  /** What the user wrote, for the suggested tasks. */
  text: string;
  /** Adopting a worktree: nothing is linked here. */
  worktree?: boolean;
  /** `onBoards`: it is one of the workspace's own tasks, not one found by its key. */
  onLink: (task: TaskStart, onBoards: boolean) => void;
  onUnlink: () => void;
}) {
  const data = useTasks((t) => (target ? t.data[wsKey(target.host, target.id)] : undefined));
  const config = useTasks((t) => t.config);
  const tasks = useMemo(() => (data ? placedTasks(data) : []), [data, config]); // eslint-disable-line react-hooks/exhaustive-deps
  useEffect(() => {
    if (target) ensureTasks(target.host, target.id);
  }, [target?.host, target?.id]); // eslint-disable-line react-hooks/exhaustive-deps
  const [query, setQuery] = useState("");
  // A key or URL typed into Link a task is asked of its tracker when it is not among the
  // loaded tasks, so a task assigned to someone else, or off the boards, links too.
  // The answer is kept with the text it is for, so a newer keystroke never shows the last one's.
  const [typed, setTyped] = useState<{ query: string; task: Task | null } | null>(null);
  const [lookup] = useState(() => pasteLookup());
  const latest = useRef(tasks);
  latest.current = tasks;
  const originRepo = useStore((s) => (project && target && data ? originRepoOf(s, target.host, data, project.host, project.id) : null));
  // What the last lookup was asked with: new tasks, another project or its repository ask again.
  const askedWith = useRef("");
  const loaded = !!data;
  useEffect(() => {
    if (!project || !query.trim()) {
      lookup.cancel();
      askedWith.current = "";
      return;
    }
    const context = `${loaded} ${originRepo} ${project.host} ${project.path}`;
    const force = askedWith.current !== "" && askedWith.current !== context;
    askedWith.current = context;
    void lookup
      .query(query, () => typedTask(query, latest.current, originRepo, { parse: hostsApi.parsePasted, lookUp: (p) => lookUpPasted(project.host, project.path, p, originRepo) }), force)
      .then((found) => found !== undefined && setTyped({ query, task: found }));
  }, [query, project?.host, project?.path, originRepo, loaded]); // eslint-disable-line react-hooks/exhaustive-deps
  useEffect(() => () => lookup.cancel(), [lookup]);

  if (task)
    return (
      // The task chip takes the spare width (X54).
      <span role="group" aria-label={`Task ${task.key}`} className="flex h-[30px] min-w-0 flex-1 items-center gap-2 rounded-lg bg-hover pl-2 pr-1.5 ui-text-13" title={task.title}>
        <BoardTile tracker={task.kind} />
        <span className="shrink-0 font-mono ui-text-12 text-muted">{task.key}</span>
        <span className="min-w-0 truncate">{task.title}</span>
        <IconButton title="Remove the task link" className="shrink-0" onClick={onUnlink}>
          <X size={12} />
        </IconButton>
      </span>
    );
  if (!target || !showsLinkSlot({ task: false, worktree, sources: !!data?.sources.length })) return <span className="flex-1" />;
  const link = (t: Task) => {
    onLink(composerTask(target.host, target.id, t), tasks.includes(t));
    setQuery("");
  };
  const suggestion = suggestedTask({ pr }, tasks);
  const items: MenuItem[] = linkMenu({ pr }, text, tasks, query, typed?.query === query ? typed.task : null).flatMap((section) => [
    { kind: "label" as const, label: section.label },
    ...section.tasks.map(({ task: t, hint }) => ({ label: `${t.key} ${t.title}`, hint: hint ?? undefined, onSelect: () => link(t) })),
  ]);
  return (
    // No task yet: a slot that links one, suggesting the one a pick points at (X54).
    <span role="group" aria-label="Link a task" className="flex h-[30px] min-w-0 flex-1 items-center gap-2 rounded-lg border border-dashed border-border-strong pl-2 pr-1 ui-text-13 text-muted">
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
      {suggestion && (
        <>
          <span className="text-border-strong" aria-hidden="true">·</span>
          <span className="min-w-0 flex-1 truncate text-faint">
            {suggestion.from} {suggestion.verb}{" "}
            <span className="font-mono ui-text-12 text-fg">{suggestion.task.key}</span>
          </span>
          <button
            type="button"
            title={`Link ${suggestion.task.key} ${suggestion.task.title}`}
            className="h-[22px] shrink-0 rounded-[5px] bg-accent/12 px-2 ui-text-12 text-accent-2 hover:bg-accent/20"
            onClick={() => link(suggestion.task)}
          >
            Link
          </button>
        </>
      )}
    </span>
  );
}
