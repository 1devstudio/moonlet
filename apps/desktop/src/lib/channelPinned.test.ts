import { describe, expect, it } from "vitest";
import { pinnedGroups, summaryBar } from "./channelPinned";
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
    expect(pinnedGroups(pinned, nameOf, time, false)).toEqual({
      goal: "Filter board search by state and owner.",
      decisions: [
        { id: "d1", text: "Keep the index in Postgres.", line: "Bob · approved by you 11:02" },
        { id: "d2", text: "Ship behind a flag.", line: "You · 11:02" },
      ],
      // Noa's Blocker is Bob's to answer, so it does not wait for the user.
      open: [{ id: "a1", kind: "Ask", text: "Include archived tasks?", line: "Bob asked you" }],
      spend: "$4.13 today",
    });
    expect(pinnedGroups({ ...pinned, goal: "", decisions: [], open: [], spent_today: 0 }, nameOf, time, false)).toEqual({ goal: "No goal yet.", decisions: [], open: [], spend: "Nothing today" });
    // A closed channel waits for nobody.
    expect(pinnedGroups(pinned, nameOf, time, true).open).toEqual([]);
    // Nor does the user's own question.
    expect(pinnedGroups({ ...pinned, open: [post("a2", "ask", null, "Who owns the empty state?"), post("a3", "ask", null, "Ready?", { to: ["noa"] })] }, nameOf, time, false).open).toEqual([]);
  });

  it("the bar that stands in for the closed panel", () => {
    const row = (key: string, state: "completed" | "claimed") => ({ id: `linear:acme ${key}`, key, title: key, state });
    const pinned: ChannelPinned = { goal: " One wiki per project.\nRead first. ", decisions: [post("d1", "decision", "bob", "x"), post("d2", "decision", "bob", "y")], open: [post("a1", "ask", "bob", "?"), post("a2", "ask", "bob", "?", { to: ["noa"] })], tasks: [row("SAN-1", "completed"), row("SAN-2", "claimed"), row("SAN-3", "claimed")] };
    expect(summaryBar(pinned)).toEqual({ goal: "One wiki per project.", decisions: "2 decisions", open: "1 question for you", tasks: "1/3 tasks" });
    // What teammates ask each other is not counted.
    expect(summaryBar({ goal: "", decisions: [], open: [post("a2", "ask", "bob", "?", { to: ["noa"] })] }).open).toBeNull();
    expect(summaryBar({ goal: "", decisions: [], open: [] })).toEqual({ goal: "No goal yet.", decisions: null, open: null, tasks: null });
  });
});
