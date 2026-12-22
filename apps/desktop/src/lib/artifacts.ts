// The Artifacts list (X114): a workspace's plans, from `artifact.list`,
// and its designs, from the designs Design mode lists, as one list.

import { shortAge } from "./design";
import type { ArtifactInfo, ArtifactMatch, ArtifactText, ArtifactVersion, Design } from "./protocol";

export type ArtifactKind = "all" | "plan" | "design";

/** One row of the Artifacts list. */
export interface ArtifactRow {
  host: string;
  info: ArtifactInfo;
  /** `storefront`, `storefront · archived`, `storefront · merged` or `Workspace`. */
  home: string;
  /** "12m", "3d". */
  age: string;
  /** `used by 2`, or none. */
  usedBy: string | null;
  /** The line a search found its text on. */
  snippet: string | null;
}

/** A design's artifact id: where it is, then its slug. */
export function designArtifactId(d: Design, workspace: string): string {
  if (d.kind === "session") return `design:session:${d.session ?? ""}:${d.slug}`;
  if (d.kind === "project") return `design:project:${d.project ?? ""}:${d.slug}`;
  return d.shared ? `design:library:${d.slug}` : `design:workspace:${workspace}:${d.slug}`;
}

/** A design as an artifact of `workspace`. */
export function designArtifact(d: Design, workspace: string): ArtifactInfo {
  const home =
    d.kind === "session" ? { workspace, session: d.session, project: d.project } : d.kind === "project" ? { workspace, project: d.project, merged: true } : { workspace };
  return { id: designArtifactId(d, workspace), kind: "design", name: d.name, home, updated_at: d.updated_at, used_by: [] };
}

/** Where a row says its artifact lives. */
export function homeLine(info: ArtifactInfo, host: string, projectName: (host: string, id: string) => string | undefined): string {
  const project = info.home.project ? (projectName(host, info.home.project) ?? "project") : null;
  if (!project) return "Workspace";
  if (info.home.archived) return `${project} · archived`;
  if (info.home.merged) return `${project} · merged`;
  return project;
}

/** Whether a design has `query` in its name, brief or page labels, and where. */
export function designMatch(d: Design, query: string): Omit<ArtifactMatch, "id"> | null {
  const q = query.trim().toLowerCase();
  if (!q) return null;
  if (d.name.toLowerCase().includes(q)) return { field: "name" };
  if (d.brief?.toLowerCase().includes(q)) return { field: "brief", snippet: `Brief: ${d.brief.trim()}` };
  const label = d.pages.find((p) => p.label?.toLowerCase().includes(q))?.label;
  return label ? { field: "label", snippet: `Page: ${label}` } : null;
}

export interface ListInput {
  /** Each host's plans, from `artifact.list`. */
  plans: Record<string, ArtifactInfo[] | undefined>;
  /** Each host's designs of the workspace: its own, shared, session and project designs. */
  designs: Record<string, Design[] | undefined>;
  workspace: string;
  /** A project's name on a host: project ids are unique per host only. */
  projectName: (host: string, id: string) => string | undefined;
  now: number;
  /** Each host's artifacts referred to, with the sessions referring to each (`artifact.used`). */
  used?: Record<string, Record<string, string[]> | undefined>;
}

/**
 * The rows the Artifacts list shows: of `kind`, newest change first, and
 * while `query` is typed, only those found, with the line they were found
 * on. `matches` are each host's plans `artifact.search` found.
 */
export function artifactRows(input: ListInput, kind: ArtifactKind, query: string, matches: Record<string, ArtifactMatch[] | undefined>): ArtifactRow[] {
  const searching = query.trim() !== "";
  const rows: ArtifactRow[] = [];
  const add = (host: string, info: ArtifactInfo, snippet: string | null) =>
    rows.push({
      host,
      info,
      home: homeLine(info, host, input.projectName),
      age: shortAge(Math.max(0, input.now - info.updated_at)),
      usedBy: info.used_by.length > 0 ? `used by ${info.used_by.length}` : null,
      snippet,
    });
  for (const [host, plans] of Object.entries(input.plans)) {
    if (kind === "design") continue;
    for (const p of plans ?? []) {
      if (!searching) add(host, p, null);
      else {
        const m = matches[host]?.find((x) => x.id === p.id);
        if (m) add(host, p, m.snippet ?? null);
      }
    }
  }
  // A design copied to every member (X71, X128) is listed once, from the
  // Mac that owns it: the copy that names no other owner.
  const owned = new Set<string>();
  for (const designs of Object.values(input.designs)) for (const d of designs ?? []) if (!d.owner) owned.add(designArtifactId(d, input.workspace));
  // With its owner away, one copy (X128).
  const copied = new Set<string>();
  for (const [host, designs] of Object.entries(input.designs)) {
    if (kind === "plan") continue;
    for (const d of designs ?? []) {
      const id = designArtifactId(d, input.workspace);
      if (d.owner && (owned.has(id) || copied.has(id))) continue;
      if (d.owner) copied.add(id);
      const plain = designArtifact(d, input.workspace);
      // The sessions referring to it, its own left out.
      const used = (input.used?.[host]?.[plain.id] ?? []).filter((s) => s !== plain.home.session);
      const info = used.length ? { ...plain, used_by: used } : plain;
      if (!searching) add(host, info, null);
      else {
        const m = designMatch(d, query);
        if (m) add(host, info, m.snippet ?? null);
      }
    }
  }
  rows.sort((a, b) => b.info.updated_at - a.info.updated_at || a.info.name.localeCompare(b.info.name));
  return rows;
}

/** A snippet cut into its parts, each marked where `query` is in it,
 *  ignoring case. Each character is lowercased on its own, so a match maps
 *  back to whole characters whatever lowercasing does to their length. */
export function markParts(text: string, query: string): { text: string; mark: boolean }[] {
  const q = query.trim().toLowerCase();
  if (!q) return [{ text, mark: false }];
  const chars = Array.from(text);
  let folded = "";
  const starts: number[] = [];
  for (const c of chars) {
    starts.push(folded.length);
    folded += c.toLowerCase();
  }
  const charAt = (i: number) => {
    let k = 0;
    while (k + 1 < starts.length && starts[k + 1] <= i) k++;
    return k;
  };
  const out: { text: string; mark: boolean }[] = [];
  let at = 0;
  for (let i = folded.indexOf(q); i !== -1; i = folded.indexOf(q, i + q.length)) {
    const from = charAt(i);
    const to = i + q.length >= folded.length ? chars.length : charAt(i + q.length);
    if (from > at) out.push({ text: chars.slice(at, from).join(""), mark: false });
    out.push({ text: chars.slice(from, to).join(""), mark: true });
    at = to;
  }
  if (at < chars.length) out.push({ text: chars.slice(at).join(""), mark: false });
  return out;
}

/** What a plan's view says of the version shown: "v3, approved 12m ago". */
export function versionLine(read: Pick<ArtifactText, "version" | "versions">, now: number): string {
  const v = read.versions.find((x) => x.n === read.version) ?? read.versions.at(-1);
  if (!v) return "";
  const state = stateLabel(v.state);
  const age = shortAge(Math.max(0, now - v.at));
  return `v${v.n}, ${state} ${age === "now" ? "just now" : `${age} ago`}`;
}

/** The design an artifact id names, of those listed: never another design
 *  of the same slug elsewhere. */
export function designFor(designs: readonly Design[], id: string, workspace: string): Design | undefined {
  return designs.find((d) => designArtifactId(d, workspace) === id);
}

/** Whether a plan's view is read only: its session is archived, or an
 *  older version is shown. */
export function planReadOnly(home: { archived?: boolean }, shown: number | null, latest: number | null): boolean {
  return !!home.archived || (shown !== null && shown !== latest);
}

/** A version's state as the view says it. */
export function stateLabel(state: ArtifactVersion["state"]): string {
  if (state === "edited") return "edited by you";
  return state === "saved" ? "saved by the agent" : state;
}

/** Which hosts' artifacts are missing because they cannot be reached; null
 *  when every host answers. */
export function unreachableLine(hosts: Record<string, { label: string; status: string }>): string | null {
  const away = Object.values(hosts).filter((h) => h.status !== "connected").map((h) => h.label);
  if (!away.length) return null;
  return `Not listed from ${away.join(", ")}: ${away.length === 1 ? "it" : "they"} can't be reached`;
}

/** A plan's artifact id from its plan file (X114), as the daemon keys it:
 *  the file's name without `.md`, only letters, digits, `_` and `-`. None
 *  for a plan without a file. */
export function planArtifactId(session: string, planFile: string | null | undefined): string | null {
  if (!planFile || !planFile.startsWith("/") || /\n/.test(planFile)) return null;
  const name = planFile.slice(planFile.lastIndexOf("/") + 1);
  const dot = name.lastIndexOf(".");
  const stem = dot > 0 ? name.slice(0, dot) : name;
  return stem ? `plan:${session}:${stem.replace(/[^A-Za-z0-9_-]/gu, "-")}` : null;
}

/** The message sent with artifacts attached: one line per artifact, in the
 *  order attached, then what the user typed. */
export function withArtifactLines(text: string, lines: string[]): string {
  if (!lines.length) return text;
  return text.trim() ? `${lines.join("\n")}\n\n${text}` : lines.join("\n");
}

/** A message's artifact lines, from `withArtifactLines`, and the text after
 *  them; no lines for a message sent with no artifact. */
export function splitArtifactLines(message: string): { lines: string[]; text: string } {
  const all = message.split("\n");
  const end = all.findIndex((l) => !REF_LINE.test(l));
  if (end === -1) return { lines: all, text: "" };
  if (end === 0 || all[end] !== "") return { lines: [], text: message };
  return { lines: all.slice(0, end), text: all.slice(end + 1).join("\n") };
}

/** What leads a message sent with artifacts (X114): the artifacts referred
 *  to, and the notes of what changed, before what the user typed. */
export interface SentArtifacts {
  refs: { name: string; kind: "plan" | "design"; folder: string }[];
  notes: { text: string; kind: "changed" | "edited" | "deleted" }[];
  rest: string;
}

/** The artifact lines a message starts with, from `withArtifactLines` and
 *  the daemon's notes, and what follows them; null for a message with none.
 *  The agent gets the daemon's notes, a blank line, the artifact lines, a
 *  blank line, then what the user typed (`deliver` in chat/runtime.rs). */
const REF_LINE = /^Artifact "(.+)" \((plan|design), live, read only\): (\/.+)\. It always holds the latest version; it changes only in its home\.$/;
const CHANGED_LINE = /^(.+ changed since you last read it): \/.+$/;
const EDITED_LINE = /^(The plan was edited by hand): \/.+$/;
const DELETED_LINE = /^The artifact in \/.+ was deleted in its home; that folder keeps its last copy\.$/;
const LOST_LINE = /^An artifact you referred to moved or was deleted, and its copy is gone: (plan|design):\S+$/;

function readLine(l: string, out: SentArtifacts): boolean {
  const ref = REF_LINE.exec(l);
  if (ref) out.refs.push({ name: ref[1], kind: ref[2] as "plan" | "design", folder: ref[3] });
  else if (EDITED_LINE.test(l)) out.notes.push({ kind: "edited", text: EDITED_LINE.exec(l)![1] });
  else if (CHANGED_LINE.test(l)) out.notes.push({ kind: "changed", text: CHANGED_LINE.exec(l)![1] });
  else if (DELETED_LINE.test(l)) out.notes.push({ kind: "deleted", text: "An artifact was deleted in its home; its last copy stays" });
  else if (LOST_LINE.test(l)) out.notes.push({ kind: "deleted", text: "An artifact moved or was deleted; its copy is gone" });
  else return false;
  return true;
}

export function sentArtifacts(text: string): SentArtifacts | null {
  const lines = text.split("\n");
  const out: SentArtifacts = { refs: [], notes: [], rest: "" };
  let i = 0;
  while (i < lines.length && readLine(lines[i], out)) {
    i++;
    // A blank line between the notes and the artifact lines.
    if (lines[i] === "" && i + 1 < lines.length && readLine(lines[i + 1], { refs: [], notes: [], rest: "" })) i++;
  }
  if (i === 0) return null;
  // The lines end with a blank line before what the user typed.
  if (i < lines.length && lines[i] !== "") return null;
  out.rest = lines.slice(i + 1).join("\n");
  return out;
}

/** Each kind's word, as the app shows it. */
export const KIND_WORDS = { plan: "Plan", design: "Design" } as const satisfies Record<"plan" | "design", string>;

/** Why a session cannot start from `artifact` on `host` with `agent`; null
 *  when it can. Only Claude's and Codex's chats are sent the reference, and
 *  a session refers to its own host's artifacts for now. Asked before the
 *  session is made, so none is made for nothing. */
export function startRefusal(artifact: { host: string; name: string; kind: "plan" | "design" }, host: string, agent: string | null | undefined): string | null {
  if (artifact.host !== host) return `${artifact.name} is on another host: a session refers to the artifacts of its own host for now`;
  if (agent !== "claude" && agent !== "codex") return `Start a session from a ${artifact.kind} with Claude or Codex: only their chats are sent its reference`;
  return null;
}

/** A session started from an artifact (X114): named for what it does with it. */
export function artifactSessionName(a: { kind: "plan" | "design"; name: string }): string {
  return `${a.kind === "plan" ? "Implement" : "Build"} ${a.name}`;
}

/** What a session started from an artifact is first asked: what was typed,
 *  else to implement the plan or build the design. */
export function startMessage(kind: "plan" | "design", typed: string): string {
  return typed.trim() || (kind === "plan" ? "Implement the plan." : "Build the design.");
}

/** The composer's prompt placeholder while it starts from an artifact. */
export function startPlaceholder(kind: "plan" | "design"): string {
  return `Anything to add? Leave empty to ${kind === "plan" ? "implement the plan" : "build the design"}.`;
}

/** Why an artifact cannot move to another workspace; null when it can.
 *  Only a workspace's own moves (X114). */
export function moveRefusal(info: Pick<ArtifactInfo, "id" | "kind" | "home">): string | null {
  if (info.id.startsWith("design:library:")) return "A shared design moves with Stop sharing";
  if (info.id.startsWith("design:project:")) return "A merged design stays in its project";
  if (info.home.session) return `A session's ${info.kind} can only be copied`;
  return null;
}

/** Why an artifact cannot be copied to another workspace; null when it can.
 *  A merged design is read from its project: Design mode copies it (X65). */
export function copyRefusal(info: Pick<ArtifactInfo, "id">): string | null {
  return info.id.startsWith("design:project:") ? "Copy a merged design from Design mode" : null;
}
