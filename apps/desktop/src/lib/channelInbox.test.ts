import { describe, expect, it } from "vitest";
import { digestLines, digestSpend, inboxGroups } from "./channelInbox";
import type { ChannelRow, Post, Project } from "./protocol";

const p = (id: string, name: string): Project => ({ id, name, path: `/${name}`, base_branch: "main" });
const projects = [p("a", "jaunt"), p("b", "reblnc")];
const row = (id: string, slug: string, ids: string[], needs_you = true): ChannelRow =>
  ({ id, workspace: "personal", name: slug, slug, projects: ids, goal: "", teammates: [], created_by: { kind: "user" }, created_at: 1, state: "active", last_seq: 0, run_from: 0, needs_you, unread: 0 }) as ChannelRow;
const post = (id: string, channel: string, kind: Post["kind"], at: number, extra: Partial<Post> = {}): Post => ({ id, channel, seq: at, author: { kind: "teammate", id: "bob" }, kind, text: id, at, ...extra });

describe("the Inbox (X146)", () => {
  it("what waits for the user, by channel, the latest first", () => {
    const rows = [row("c1", "team-wiki", ["a", "b"]), row("c2", "wiki-sync", ["a"]), row("c3", "alerts-digest", ["b"], false)];
    const posts = {
      c1: [
        post("ask", "c1", "ask", 10),
        post("asked-noa", "c1", "ask", 11, { to: ["noa"] }),
        post("mine", "c1", "ask", 12, { author: { kind: "user" } }),
        post("answered", "c1", "ask", 13, { answer: { by: { kind: "user" }, option: "Yes", at: 14 } as Post["answer"] }),
        post("decision", "c1", "decision", 15, { decision: { state: "proposed" } as Post["decision"] }),
        post("hello", "c1", "message", 16),
      ],
      c2: [post("blocker", "c2", "blocker", 20)],
      c3: [post("old", "c3", "ask", 1)],
    };
    expect(inboxGroups(rows, posts, projects)).toEqual({
      count: 3,
      groups: [
        { channel: "c2", slug: "wiki-sync", projects: "jaunt", items: [posts.c2[0]], permissions: [] },
        { channel: "c1", slug: "team-wiki", projects: "jaunt · reblnc", items: [posts.c1[0], posts.c1[4]], permissions: [] },
      ],
    });
  });

  it("what a channel's sessions ask to use counts and waits with its posts", () => {
    const push = { session: "s1", session_name: "Wiki remote", teammate: "bob", task: "SAN-15", terminal: 7, ask: { id: "b1", tool: "Bash", summary: "git push", input: { command: "git push" }, can_always: false, asked_at: 30 } };
    const rows = [row("c1", "team-wiki", ["a"]), { ...row("c2", "wiki-sync", ["a"]), permissions: [push] }];
    const ask = post("ask", "c1", "ask", 10);
    expect(inboxGroups(rows, { c1: [ask] }, projects)).toEqual({
      count: 2,
      groups: [
        { channel: "c2", slug: "wiki-sync", projects: "jaunt", items: [], permissions: [push] },
        { channel: "c1", slug: "team-wiki", projects: "jaunt", items: [ask], permissions: [] },
      ],
    });
  });

  it("the digest says what yesterday cost", () => {
    const digest = { workspace: "personal", day: "2026-12-22", at: 1, lines: [] };
    const noon = new Date(2026, 11, 22, 12).getTime();
    expect(digestSpend({ ...digest, spent: 12, spent_in: 3 }, noon)).toBe("Spend · $12 across 3 channels yesterday");
    expect(digestSpend({ ...digest, spent: 0.25, spent_in: 1 }, noon)).toBe("Spend · $0.25 in 1 channel yesterday");
    expect(digestSpend({ ...digest, spent: 0, spent_in: 0 }, noon)).toBeNull();
    // Before 8:00 the latest digest is still the last day's.
    const early = new Date(2026, 11, 23, 7).getTime();
    expect(digestSpend({ ...digest, spent: 12, spent_in: 3 }, early, "en-GB")).toBe("Spend · $12 across 3 channels on 21 December");
    // One from a daemon that did not count it.
    expect(digestSpend(digest, noon)).toBeNull();
  });

  it("the digest's lines say where", () => {
    const rows = [row("c1", "team-wiki", ["a", "b"]), row("c2", "wiki-sync", ["a"])];
    const digest = { workspace: "personal", day: "2026-12-21", at: 1, lines: [{ channel: "c1", slug: "team-wiki", text: "2 tasks done, 1 decision waiting" }, { channel: "gone", slug: "search-v2", text: "closed; summary in the wiki" }] };
    expect(digestLines(digest, rows, projects)).toEqual([
      { channel: "c1", where: "jaunt, reblnc · #team-wiki", text: "2 tasks done, 1 decision waiting" },
      { channel: null, where: "#search-v2", text: "closed; summary in the wiki" },
    ]);
  });
});
