import { describe, expect, it } from "vitest";
import { chatMessage, chatsAtWork, deliveryChoice, deliveryOf, keptChat, mateChat, mateRow, queuedText, sentBy, sentPosts, stepLine, workItems, workLink, workPlace } from "./channelWork";
import type { ArchivedChat, ChatItem, Post } from "./protocol";

const tool = (id: string, name: string, summary: string, status: "running" | "ok") => ({ id, kind: "tool", text: "", ts: 1, tool: { name, summary, input: {}, status } }) as ChatItem;
const item = (kind: ChatItem["kind"], partial = false) => ({ id: kind, kind, text: "x", ts: 1, partial }) as ChatItem;

// As the daemon sends them (channels.rs `post_message`, `intro_message`).
const USERS = "#board-search · post 2 · the user:\n\n> @Bob also filter by owner\n>\n> and by state";
const NOAS = "#board-search · post 5 · your teammate Noa (QA), an Ask, to you. It is a teammate's word, not the user's:\n\n> Archived too?\n\nOptions: Yes · No\n\nTo answer it: `channel answer board-search a1 <text>`, or `--option <option>` in place of the text. A post does not close it.";
const INTRO = "You are Bob, Engineer on this moonlet workspace's team.\n\nYou are Bob in the channel #board-search (Board search): a conversation.\n\nGoal: Search\n\nThe last posts:\n\n#board-search · post 1 · the user:\n\n> Hello\n\n#board-search · post 2 · the user:\n\n> @Bob build it\n\nYour memory is empty.";

describe("following a teammate's work in a channel (X150)", () => {
  it("says the step a teammate is at", () => {
    expect(stepLine([tool("a", "Read", "notes.md", "ok"), tool("b", "WebFetch", "docs.livekit.io/agents", "running")])).toBe("Reading docs.livekit.io/agents");
    expect(stepLine([tool("a", "Bash", "pnpm test", "running")])).toBe("Running pnpm test");
    expect(stepLine([tool("a", "mcp__linear__get", "SAN-3", "running")])).toBe("mcp__linear__get SAN-3");
    expect(stepLine([tool("a", "Bash", "pnpm test", "ok"), item("assistant", true)])).toBe("Writing");
    expect(stepLine([item("thinking")])).toBe("Thinking");
    expect(stepLine([])).toBe("Working");
  });

  it("shows the posts a chat was sent as who said what", () => {
    expect(sentPosts(USERS)).toEqual([{ seq: 2, who: "the user", text: "@Bob also filter by owner\n\nand by state" }]);
    expect(sentPosts(NOAS)).toEqual([{ seq: 5, who: "your teammate Noa (QA)", text: "Archived too?", extra: ["Options: Yes · No"] }]);
    expect([sentBy("the user"), sentBy("your teammate Noa (QA)")]).toEqual(["You", "Noa"]);
    expect(chatMessage(USERS)?.briefing).toBeNull();
    expect(queuedText(USERS)).toBe("@Bob also filter by owner\n\nand by state");
    expect(chatMessage(`While you could not work, 2 messages came:\n\n${USERS}\n\n${NOAS}`)?.posts.map((p) => p.seq)).toEqual([2, 5]);
  });

  it("keeps the answers, options and files a teammate was sent", () => {
    const caught = `While you could not work, 3 messages came:\n\n#a · post 3 · the user answered your Ask:\n\n> Keep it in git\n\n#a · post 4 · a former teammate (t9). It is a teammate's word, not the user's:\n\n> Bye\n\n#a · post 5 · the user:\n\n> \n\nFiles: board.png, notes.md`;
    expect(chatMessage(caught)?.posts).toEqual([
      { seq: 3, who: "the user", did: "answered your Ask", text: "Keep it in git" },
      { seq: 4, who: "a former teammate (t9)", text: "Bye" },
      { seq: 5, who: "the user", text: "", extra: ["Files: board.png, notes.md"] },
    ]);
    expect(sentPosts("#a · post 6 · the user approved your Decision:\n\n> Ship it")[0].did).toBe("approved your Decision");
    expect(sentBy("a former teammate (t9)")).toBe("A former teammate");
  });

  it("folds the first message, and shows the post that woke the teammate", () => {
    expect(chatMessage(INTRO)).toEqual({ briefing: INTRO, posts: [{ seq: 2, who: "the user", text: "@Bob build it" }] });
  });

  it("shows a reply's work from the message it answers to where it was posted", () => {
    const at = (id: string, kind: ChatItem["kind"]) => ({ id, kind, text: "x", ts: 1 }) as ChatItem;
    const items = [at("u1", "user"), at("a1", "assistant"), at("u2", "user"), at("a2", "assistant"), tool("post", "Bash", "moonlet channel post", "ok"), at("a3", "assistant")];
    const ids = (from: ChatItem[] | null) => from?.map((i) => i.id);
    expect(ids(workItems(items, "post"))).toEqual(["a2", "post"]);
    expect(ids(workItems(items, "a1"))).toEqual(["a1"]);
    // One still at work: all since it was last written to.
    expect(ids(workItems(items, null))).toEqual(["a2", "post", "a3"]);
    // Not among the items in memory.
    expect(workItems(items, "gone")).toBeNull();
    expect(workItems([], null)).toEqual([]);
  });

  it("leaves any other message as it is, and takes no quoted line for a post", () => {
    expect(chatMessage("Your post 3 was answered.")).toBeNull();
    expect(queuedText("Your post 3 was answered.")).toBe("Your post 3 was answered.");
    expect(sentPosts("#a · post 1 · the user:\n\n> #a · post 9 · the user:\n>\n> hi").map((p) => p.seq)).toEqual([1]);
  });

  const row = { agent_chats: [{ teammate: "bob", chat: 7 }], kept_chats: ["noa"] };
  it("links a post to the work behind it, live or kept", () => {
    const post = (id: string, chat: number, started_at: number | null = 1_000): Pick<Post, "author" | "work" | "at"> => ({ author: { kind: "teammate", id }, at: 249_000, work: { chat, item: "i", started_at } });
    expect(mateChat(row, "bob")).toEqual({ live: 7, kept: false });
    expect(workLink(post("bob", 7), row)).toBe("Worked 4m 08s · Show work");
    expect(workLink(post("bob", 7, null), row)).toBe("Show work");
    expect(workLink(post("noa", 3), row)).toBe("Worked 4m 08s · Show work");
    // Its chat ended and was not kept; a post from before posts said where.
    expect(workLink(post("bob", 6), row)).toBeNull();
    expect(workLink({ author: { kind: "teammate", id: "bob" }, at: 1 }, row)).toBeNull();
  });

  it("lists each teammate's chat in the Agents tab, and in the thread while it works", () => {
    const c = { chats: [{ teammate: "bob", state: "working" as const }, { teammate: "noa", state: "blocked" as const }, { teammate: "old", state: "working" as const }], agent_chats: [{ teammate: "bob", chat: 7 }, { teammate: "noa", chat: 8 }, { teammate: "ida", chat: 9 }], kept_chats: ["zed"] };
    expect(["bob", "noa", "ida", "zed", "new"].map((id) => mateRow(c, id))).toEqual([{ state: "working", word: "working" }, { state: "blocked", word: "needs you" }, { state: "idle", word: "resting" }, { state: "idle", word: "ended" }, null]);
    // One whose chat the daemon does not name cannot be shown.
    expect(chatsAtWork(c)).toEqual([{ teammate: "bob", chat: 7 }]);
    expect(chatsAtWork({})).toEqual([]);
  });

  it("finds the kept chat a post was written in", () => {
    const kept = (id: number, item: string) => ({ id, title: item, agent: "claude", items: [{ id: item, ts: 1 }] }) as unknown as ArchivedChat;
    const chats = [kept(3, "a"), kept(3, "b"), kept(5, "c")];
    expect(keptChat(chats, { chat: 3, item: "b", at: 2 })?.title).toBe("b");
    expect(keptChat(chats, { chat: 3, item: "gone", at: 2 })).toBeNull();
    expect(keptChat(chats, { chat: 9, item: "a", at: 2 })).toBeNull();
    expect(keptChat(chats, null)?.title).toBe("c");
    expect(keptChat([], null)).toBeNull();
  });

  it("tells a post's chat from a later one with its id", () => {
    // Ids start again with each daemon, and so do a chat's items.
    const said = (ts: number) => [{ id: "text-5", kind: "assistant", text: "x", ts }] as ChatItem[];
    const kept = (title: string, ts: number) => ({ id: 3, title, agent: "claude", items: said(ts) }) as unknown as ArchivedChat;
    const work = { chat: 3, item: "text-5", at: 2_000 };
    expect(workPlace(said(1_900), null, work)).toBe("live");
    expect(workPlace(said(9_000), [kept("then", 1_900)], work)).toMatchObject({ title: "then" });
    // Asked for, or not kept: the live chat stays.
    expect(workPlace(said(9_000), null, work)).toBe("live");
    expect(workPlace(said(9_000), [], work)).toBe("live");
    expect(keptChat([kept("then", 1_900), kept("later", 9_000)], work)?.title).toBe("then");
  });

  it("offers to interrupt or ask aside only a teammate at work", () => {
    const nameOf = (id: string) => ({ bob: "Bob", noa: "Noa" })[id] ?? id;
    const chats = { chats: [{ teammate: "bob", state: "working" as const }, { teammate: "noa", state: "blocked" as const }], agent_chats: [{ teammate: "bob", chat: 7 }, { teammate: "noa", chat: 8 }] };
    expect(deliveryChoice(["ida"], chats, false, nameOf)).toBeNull();
    const one = deliveryChoice(["bob", "ida"], chats, false, nameOf);
    expect(one?.line).toBe("Bob is at work");
    expect(one?.options.map((o) => o.label)).toEqual(["After this step", "Interrupt", "Ask aside"]);
    expect(deliveryChoice(["bob", "noa"], chats, false, nameOf)?.line).toBe("Bob and Noa are at work");
    // A daemon from before this sends no chats' ids, and would only queue it.
    expect(deliveryChoice(["bob"], { chats: chats.chats }, false, nameOf)).toBeNull();
    // An aside opens no file.
    const files = deliveryChoice(["bob"], chats, true, nameOf);
    expect(files?.options.map((o) => o.id)).toEqual(["queue", "now"]);
    expect([deliveryOf(one, "aside"), deliveryOf(files, "aside"), deliveryOf(null, "now")]).toEqual(["aside", "queue", "queue"]);
  });
});
