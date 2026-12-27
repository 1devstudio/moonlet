// The demo's channels (X147): one of every kind of post, with an Ask, a
// Blocker and a Decision that wait, and one a teammate made with none yet.
import { channelSlug } from "@desktop/lib/channels";
import type { Author, Channel, ChannelDigest, ChannelPermission, ChannelPinned, ChannelRow, ChannelTaskRow, Post } from "@desktop/lib/protocol";

const MIN = 60_000;

export interface DemoChannels {
  channels: Channel[];
  posts: Post[];
  /** The user's read position in each, by channel id. */
  read: Record<string, number>;
  tasks: Record<string, ChannelTaskRow[]>;
}

export const noChannels = (): DemoChannels => ({ channels: [], posts: [], read: {}, tasks: {} });

export function demoChannels(now: number, mates: { mira: string; quinn: string }, projects: string[]): DemoChannels {
  const made = (id: string, slug: string, name: string, created_by: Author, over: Partial<Channel>): Channel => ({ id, workspace: "personal", name, slug, projects, goal: "", teammates: [mates.mira, mates.quinn], created_by, created_at: now - 5 * 60 * MIN, state: "active", last_seq: 0, run_from: 0, ...over });
  const mira: Author = { kind: "teammate", id: mates.mira };
  const quinn: Author = { kind: "teammate", id: mates.quinn };
  let seq = 0;
  const post = (min: number, author: Author, kind: Post["kind"], text: string, over: Partial<Post> = {}): Post => ({ id: `demo-post-${++seq}`, channel: "demo-board-search", seq, author, kind, text, at: now - min * MIN, ...over });
  const posts = [
    post(95, { kind: "user" }, "message", "Let's get board search in this week. @Mira takes the API, @Quinn tests it."),
    post(88, mira, "decision", "Search runs on the host, not the phone.", { decision: { state: "recorded", by: { kind: "user" }, at: now - 86 * MIN } as Post["decision"] }),
    post(70, { kind: "moonlet" }, "system", 'Mira started the session "Search API".'),
    post(52, mira, "handoff", "The search API is up on `mira/board-search`. Please test empty results and a board of 500 tasks.", { to: [mates.quinn] }),
    post(50, quinn, "side_talk", "Running the 500-task board now."),
    post(47, mira, "side_talk", "Ranking favours titles over descriptions."),
    post(43, quinn, "side_talk", "One search returns duplicates."),
    post(39, mira, "side_talk", "Fixed and pushed."),
    post(30, quinn, "done", "Empty results and 500 tasks both pass."),
    post(21, mira, "decision", "Leave archived tasks out of the index.", { id: "demo-decision", decision: { state: "proposed" } }),
    post(12, quinn, "blocker", "Can't run the browser tests: the staging host is asleep.", { id: "demo-blocker", options: ["Wake staging", "Skip them today"] }),
    post(4, mira, "ask", "Should search include archived tasks?", { id: "demo-ask", options: ["Active tasks only", "Include archived"] }),
  ];
  return {
    channels: [
      made("demo-board-search", "board-search", "Board search", { kind: "user" }, { goal: "Find any task on the board by title, state or owner.", task: "SHOP-224", last_seq: seq }),
      made("demo-wiki-sync", "wiki-sync", "Wiki sync", mira, { goal: "Keep the team wiki in step with merged pull requests.", created_at: now - 35 * MIN }),
    ],
    posts,
    read: { "demo-board-search": 10 },
    tasks: {
      "demo-board-search": [
        { id: "linear:acme SHOP-224", key: "SHOP-224", title: "Search the board", state: "ready" },
        { id: "linear:acme SHOP-225", key: "SHOP-225", title: "Rank titles first", owner: mates.mira, state: "completed" },
        { id: "linear:acme SHOP-226", key: "SHOP-226", title: "Index task titles on the host", owner: mates.mira, after: ["linear:acme SHOP-225"], state: "claimed", session: "search-api" },
        { id: "linear:acme SHOP-227", key: "SHOP-227", title: "Test a board of 500 tasks", owner: mates.quinn, after: ["linear:acme SHOP-226"], state: "waiting" },
      ],
    },
  };
}

const waits = (p: Post) => ((p.kind === "ask" || p.kind === "blocker") && p.author.kind !== "user" && !p.to?.length && !p.answer) || p.decision?.state === "proposed";

/** The rows `channel.list` answers. */
export function demoRows(d: DemoChannels, asks: (channel: string) => ChannelPermission[]): ChannelRow[] {
  return d.channels.map((c) => {
    const posts = d.posts.filter((p) => p.channel === c.id);
    const over = c.state === "archived";
    const permissions = over ? [] : asks(c.id);
    const needs_you = !over && (posts.some(waits) || permissions.length > 0);
    return { ...c, permissions, needs_you, state_word: over ? "done" : needs_you ? "waiting_on_you" : null, unread: posts.filter((p) => p.seq > (d.read[c.id] ?? 0) && p.author.kind !== "user").length };
  });
}

/** What `channel.pinned` answers; a task whose session asks is blocked. */
export function demoPinned(d: DemoChannels, id: string, asks: ChannelPermission[]): ChannelPinned {
  const c = d.channels.find((x) => x.id === id);
  const posts = d.posts.filter((p) => p.channel === id);
  return {
    goal: c?.goal ?? "",
    task: c?.task,
    decisions: posts.filter((p) => p.decision?.state === "recorded"),
    open: posts.filter((p) => (p.kind === "ask" || p.kind === "blocker") && !p.answer),
    spent_today: d.tasks[id] ? 3.4 : 0,
    tasks: (d.tasks[id] ?? []).map((t) => (asks.some((a) => a.session === t.session) ? { ...t, state: "blocked" } : t)),
  };
}

/** A channel the user makes, or null when one has its slug. */
export function demoMade(d: DemoChannels, p: Pick<Channel, "workspace" | "name" | "projects" | "goal" | "teammates" | "task">, now: number): Channel | null {
  const slug = channelSlug(p.name);
  if (d.channels.some((c) => c.workspace === p.workspace && c.slug === slug)) return null;
  const { workspace, name, projects, goal, teammates, task } = p;
  // Another workspace, or a channel since renamed, may have the plain one.
  const ids = new Set(d.channels.map((c) => c.id));
  let id = `demo-${slug}`;
  for (let n = 2; ids.has(id); n++) id = `demo-${slug}-${n}`;
  return { id, workspace, name, slug, projects, goal, teammates, task, created_by: { kind: "user" }, created_at: now, state: "active", last_seq: 0, run_from: 0 };
}

/** The draft `channel.summary` answers, as the daemon lays it out; `by` is the teammate that rewrote it. */
export function demoSummary(d: DemoChannels, id: string, by: string | null): string {
  const c = d.channels.find((x) => x.id === id);
  const decisions = d.posts.filter((p) => p.channel === id && p.decision?.state === "recorded");
  const tasks = d.tasks[id] ?? [];
  const part = (heading: string, lines: string[]) => (lines.length ? `## ${heading}\n\n${lines.map((l) => `- ${l}`).join("\n")}\n` : "");
  const line = (t: ChannelTaskRow) => `${t.key} ${t.title}`;
  return [
    `# #${c?.slug}\n`,
    by && `${by} read the channel again and kept what still holds.\n`,
    c?.goal && `**Goal.** ${c.goal}\n`,
    part("Decisions", decisions.map((p) => p.text)),
    part("Shipped", tasks.filter((t) => t.state === "completed").map(line)),
    part("Left", tasks.filter((t) => t.state !== "completed").map(line)),
  ]
    .filter(Boolean)
    .join("\n");
}

/** This morning's digest of the demo's channels, or null for a workspace with none. */
export function demoDigest(d: DemoChannels, workspace: string, now: number): ChannelDigest | null {
  const mine = d.channels.filter((c) => c.workspace === workspace);
  if (mine.length === 0) return null;
  const said: Record<string, string> = { "demo-board-search": "1 task done, 1 decision waiting", "demo-wiki-sync": "created by Mira" };
  const at = new Date(now);
  at.setHours(8, 0, 0, 0);
  return { workspace, day: at.toLocaleDateString("en-CA"), at: at.getTime(), lines: mine.flatMap((c) => (said[c.id] ? [{ channel: c.id, slug: c.slug, text: said[c.id] }] : [])), spent: 11.2, spent_in: 2 };
}
