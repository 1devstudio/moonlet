import { describe, expect, it } from "vitest";
import { channelRowView, channelSessionMark, sidebarChannels } from "./channels";
import type { ChannelRow, Project } from "./protocol";

const p = (id: string, name: string): Project => ({ id, name, path: `/${name}`, base_branch: "main" });
const row = (id: string, slug: string, extra: Partial<ChannelRow> = {}): ChannelRow => ({
  id,
  workspace: "personal",
  name: slug,
  slug,
  projects: ["a"],
  goal: "",
  teammates: [],
  created_by: { kind: "user" },
  created_at: 1,
  state: "active",
  last_seq: 0,
  run_from: 0,
  needs_you: false,
  unread: 0,
  ...extra,
});

describe("channels in the sidebar (X146)", () => {
  const projects = [p("a", "jaunt"), p("b", "reblnc")];

  it("row text and state", () => {
    const wiki = row("c2", "wiki-sync", { projects: ["a", "b"], needs_you: true, unread: 3 });
    expect(channelRowView(wiki, projects, "c2", 10)).toEqual({ label: "#wiki-sync", projects: "jaunt · reblnc", needsYou: true, unread: 3, selected: true, dimmed: false });
    // A project this Mac does not know shows as nothing rather than an id.
    expect(channelRowView(row("c1", "board-search", { projects: ["a", "zz"] }), projects, "c2", 10)).toEqual({ label: "#board-search", projects: "jaunt", needsYou: false, unread: 0, selected: false, dimmed: false });
  });

  it("archived rows move after 7 days", () => {
    const day = 86_400_000;
    const now = 30 * day;
    const rows = [
      row("c1", "board-search"),
      row("c2", "old-launch", { state: "archived", at: now - 8 * day }),
      row("c3", "wiki-sync", { state: "archived", at: now - 6 * day }),
      row("c4", "onboarding-copy"),
    ];
    const { inPlace, archived } = sidebarChannels(rows, now);
    // Six days after it closed, a channel keeps its place, dimmed.
    expect(inPlace.map((r) => r.slug)).toEqual(["board-search", "wiki-sync", "onboarding-copy"]);
    expect(channelRowView(inPlace[1], projects, null, now).dimmed).toBe(true);
    // Eight days after, it is under "Archived (1)".
    expect(archived.map((r) => r.slug)).toEqual(["old-launch"]);
  });

  it("a channel's session row is marked", () => {
    const rows = [row("c1", "board-search"), row("c2", "wiki-sync")];
    expect(channelSessionMark({ channel: "c2" }, rows)).toBe("in #wiki-sync");
    expect(channelSessionMark({ channel: null }, rows)).toBeNull();
    expect(channelSessionMark({}, rows)).toBeNull();
    // A channel this Mac has not listed yet marks nothing.
    expect(channelSessionMark({ channel: "c9" }, rows)).toBeNull();
  });
});
