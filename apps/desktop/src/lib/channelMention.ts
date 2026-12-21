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
