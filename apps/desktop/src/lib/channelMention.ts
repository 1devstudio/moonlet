// The composer's @ menu (X146): when it opens, whom it lists, and what
// picking one writes.

/** The @word the caret is in, or null: its @ starts the text or follows something other than a letter, a digit, "." or "@". */
export function mentionAt(text: string, caret: number): { at: number; query: string } | null {
  const m = /(?:^|[^\p{L}\p{N}_.@])@([\p{L}\p{N}_]*)$/u.exec(text.slice(0, caret));
  return m ? { at: caret - m[1].length - 1, query: m[1] } : null;
}

export interface MentionMember {
  id: string;
  name: string;
  role: string;
  paused: boolean;
  atLimit: boolean;
}

/** The channel's teammates whose name starts with `query`, each with its state; `working` are their sessions at work. */
export function mentionRows(query: string, members: readonly MentionMember[], working: readonly { teammate?: string | null; name: string }[]): { id: string; name: string; role: string; state: string }[] {
  const q = query.toLowerCase();
  return members
    .filter((m) => m.name.toLowerCase().startsWith(q))
    .map((m) => {
      const at = working.filter((s) => s.teammate === m.id);
      const state = m.paused ? "paused" : m.atLimit ? "at its daily limit" : at.length > 1 ? `working on ${at.length} sessions` : at.length === 1 ? `working on ${at[0].name}` : "resting";
      return { id: m.id, name: m.name, role: m.role, state };
    });
}

/** `text` with `@name` and a space in place of the @word from `at` to the caret, and where the caret goes. */
export function insertMention(text: string, caret: number, at: number, name: string): { text: string; caret: number } {
  const rest = text.slice(caret);
  const put = `@${name} `;
  return { text: text.slice(0, at) + put + rest.replace(/^ /, ""), caret: at + put.length };
}

/** The @ menu in New channel's goal, or null while it is closed: the
 *  teammates the channel may have (no `why` against them) whose name starts
 *  with the @word at the caret, or a note while no project is picked. */
export function goalMentions(text: string, caret: number, team: readonly { id: string; name: string; role: string; checked: boolean; why: string | null }[], hasProject: boolean): { at: number; rows: { id: string; name: string; role: string; state: string }[]; note: string | null } | null {
  const typed = mentionAt(text, caret);
  if (!typed) return null;
  if (!hasProject) return { at: typed.at, rows: [], note: "Pick a project first" };
  const q = typed.query.toLowerCase();
  const rows = team.filter((t) => !t.why && t.name.toLowerCase().startsWith(q)).map((t) => ({ id: t.id, name: t.name, role: t.role, state: t.checked ? "invited" : "" }));
  return rows.length ? { at: typed.at, rows, note: null } : null;
}
