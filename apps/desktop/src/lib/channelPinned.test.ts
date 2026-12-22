import { describe, expect, it } from "vitest";
import { pinnedGroups } from "./channelPinned";
import type { ChannelPinned, Post } from "./protocol";

const post = (id: string, kind: Post["kind"], who: string | null, text: string, extra: Partial<Post> = {}): Post => ({
  id,
  channel: "c1",
  seq: 1,
  author: who ? { kind: "teammate", id: who } : { kind: "user" },
  kind,
  text,
  at: 0,
  ...extra,
});
const names: Record<string, string> = { bob: "Bob", noa: "Noa" };
const nameOf = (id: string) => names[id] ?? id;
const time = (at: number) => (at === 39_720_000 ? "11:02" : "?");

describe("a channel's pinned state (X146)", () => {
  it("pinned groups", () => {
    const pinned: ChannelPinned = {
      goal: "Filter board search by state and owner.",
      task: "SAN-3",
      decisions: [post("d1", "decision", "bob", "Keep the index in Postgres.", { decision: { state: "recorded", by: { kind: "user" }, at: 39_720_000 } }), post("d2", "decision", null, "Ship behind a flag.", { decision: { state: "recorded", by: { kind: "user" }, at: 39_720_000 } })],
      open: [post("a1", "ask", "bob", "Include archived tasks?"), post("b1", "blocker", "noa", "Staging is down.", { to: ["bob"] })],
      spent_today: 4.125,
    };
    expect(pinnedGroups(pinned, nameOf, time)).toEqual({
      goal: "Filter board search by state and owner.",
      decisions: [
        { id: "d1", text: "Keep the index in Postgres.", line: "Bob · approved by you 11:02" },
        { id: "d2", text: "Ship behind a flag.", line: "You · 11:02" },
      ],
      open: [
        { id: "a1", kind: "Ask", text: "Include archived tasks?", line: "Bob asked you", yours: true },
        { id: "b1", kind: "Blocker", text: "Staging is down.", line: "Noa asked Bob", yours: false },
      ],
      spend: "$4.13 today",
    });
    expect(pinnedGroups({ ...pinned, goal: "", decisions: [], open: [], spent_today: 0 }, nameOf, time)).toEqual({ goal: "No goal yet.", decisions: [], open: [], spend: "Nothing today" });
    // The user's own question is not the user's to answer.
    expect(pinnedGroups({ ...pinned, open: [post("a2", "ask", null, "Who owns the empty state?"), post("a3", "ask", null, "Ready?", { to: ["noa"] })] }, nameOf, time).open).toEqual([
      { id: "a2", kind: "Ask", text: "Who owns the empty state?", line: "You asked", yours: false },
      { id: "a3", kind: "Ask", text: "Ready?", line: "You asked Noa", yours: false },
    ]);
  });
});
