import { describe, expect, it } from "vitest";
import { askedOf, feedItems, filterNote, foldLabel, handoffLine, justCreated, markMentions, postActions, postOutcome, shortWhen } from "./channelFeed";
import type { Post } from "./protocol";

const post = (seq: number, kind: Post["kind"], who: string | null, at: number): Post => ({
  id: `p${seq}`,
  channel: "c1",
  seq,
  author: who ? { kind: "teammate", id: who } : { kind: "user" },
  kind,
  text: `post ${seq}`,
  at,
});
const names: Record<string, string> = { bob: "Bob", noa: "Noa", ida: "Ida" };
const nameOf = (id: string) => names[id] ?? id;
// Days as the caller formats them: each 1,000 ms is a day here.
const day = (at: number) => `day ${Math.floor(at / 1000)}`;

describe("a channel's feed (X146)", () => {
  it("side talk folds into one line", () => {
    const posts = [post(1, "message", null, 100), post(2, "side_talk", "bob", 110), post(3, "side_talk", "noa", 120), post(4, "side_talk", "bob", 130), post(5, "handoff", "bob", 140), post(6, "side_talk", "noa", 150)];
    const items = feedItems(posts, "all", day);
    expect(items.map((i) => (i.kind === "post" ? i.post.seq : i.kind === "fold" ? `fold ${i.posts.map((p) => p.seq).join(",")}` : i.label))).toEqual(["day 0", 1, "fold 2,3,4", 5, "fold 6"]);
    const fold = items[2];
    if (fold.kind !== "fold") throw new Error("not a fold");
    expect(foldLabel(fold, nameOf)).toBe("3 messages between Bob and Noa");
    expect([fold.from, fold.to]).toEqual([110, 130]);
    expect(foldLabel({ kind: "fold", posts: [posts[5]], between: ["noa"], from: 150, to: 150 }, nameOf)).toBe("1 message from Noa");
  });

  it("filters", () => {
    const posts = [post(1, "ask", "bob", 100), post(2, "side_talk", "bob", 110), post(3, "decision", "noa", 120), post(4, "message", null, 1100), post(5, "blocker", "noa", 1200), post(6, "decision", "bob", 2100)];
    const shown = (f: Parameters<typeof feedItems>[1]) => feedItems(posts, f, day).map((i) => (i.kind === "post" ? i.post.seq : i.kind === "day" ? i.label : "fold"));
    // Only that kind, under the days that have one; side talk is not shown.
    expect(shown("decisions")).toEqual(["day 0", 3, "day 2", 6]);
    expect(shown("asks")).toEqual(["day 0", 1]);
    expect(shown("blockers")).toEqual(["day 1", 5]);
    expect(shown("all")).toEqual(["day 0", 1, "fold", 3, "day 1", 4, 5, "day 2", 6]);
    expect(filterNote("decisions")).toBe("Side talk is folded");
    expect(filterNote("all")).toBeNull();
  });

  it("whom an Ask or a Blocker is put to", () => {
    expect(askedOf(post(1, "ask", "bob", 100), nameOf)).toEqual({ user: true, to: null });
    expect(askedOf({ ...post(2, "ask", "bob", 100), to: ["noa"] }, nameOf)).toEqual({ user: false, to: "to Noa" });
    expect(askedOf({ ...post(3, "blocker", "bob", 100), to: ["noa", "ida"] }, nameOf)).toEqual({ user: false, to: "to Noa and Ida" });
    // The user's own Ask is not the user's to answer.
    expect(askedOf(post(4, "ask", null, 100), nameOf)).toEqual({ user: false, to: null });
    // Nothing else is asked of anyone.
    expect(askedOf({ ...post(5, "handoff", "bob", 100), to: ["noa"] }, nameOf)).toBeNull();
  });

  it("what a post asks of the user, and how it was answered", () => {
    const ask: Post = { ...post(7, "ask", "bob", 100), options: ["Keep history in git", "Squash it"] };
    const time = (at: number) => (at === 39_720_000 ? "11:02" : "?");
    expect(postActions(ask, false)).toEqual({ options: ["Keep history in git", "Squash it"], answer: true, decide: false });
    // Asked of a teammate, or in an archived channel, the user has nothing to do.
    expect(postActions({ ...ask, to: ["noa"] }, false)).toEqual({ options: [], answer: false, decide: false });
    expect(postActions(ask, true)).toEqual({ options: [], answer: false, decide: false });
    // Nor does the user answer its own Ask.
    expect(postActions({ ...ask, author: { kind: "user" } }, false)).toEqual({ options: [], answer: false, decide: false });
    const blocker: Post = { ...post(8, "blocker", "noa", 100), options: ["Wake staging", "Skip e2e today"] };
    expect(postActions(blocker, false)).toEqual({ options: ["Wake staging", "Skip e2e today"], answer: true, decide: false });
    const proposed: Post = { ...post(9, "decision", "bob", 100), decision: { state: "proposed" } };
    expect(postActions(proposed, false)).toEqual({ options: [], answer: false, decide: true });

    const answered: Post = { ...ask, answer: { by: { kind: "user" }, option: "Keep history in git", at: 39_720_000 } };
    expect(postActions(answered, false)).toEqual({ options: [], answer: false, decide: false });
    expect(postOutcome(answered, nameOf, time)).toBe("Answered: Keep history in git");
    expect(postOutcome({ ...blocker, to: ["bob"], answer: { by: { kind: "teammate", id: "bob" }, text: "Staging is up.", at: 39_720_000 } }, nameOf, time)).toBe("Bob answered: Staging is up.");
    expect(postOutcome({ ...proposed, decision: { state: "recorded", by: { kind: "user" }, at: 39_720_000 } }, nameOf, time)).toBe("Approved by you · 11:02");
    expect(postOutcome({ ...proposed, decision: { state: "rejected", by: { kind: "user" }, at: 39_720_000 } }, nameOf, time)).toBe("Rejected by you · 11:02");
    expect(postOutcome(proposed, nameOf, time)).toBeNull();
  });

  it("a Handoff names its tasks and who has them now", () => {
    const handoff: Post = { ...post(10, "handoff", "ida", 100), to: ["bob", "noa"], task_keys: ["SAN-14", "SAN-16"] };
    expect(handoffLine(handoff, nameOf)).toEqual({ tasks: "SAN-14, SAN-16", to: "to Bob and Noa" });
    expect(handoffLine({ ...handoff, task_keys: [] }, nameOf)).toEqual({ tasks: "", to: "to Bob and Noa" });
    // Handed to nobody, or no Handoff.
    expect(handoffLine({ ...handoff, to: [] }, nameOf)).toBeNull();
    expect(handoffLine({ ...handoff, kind: "message" }, nameOf)).toBeNull();
  });

  it("the channel's teammates stand out where a post @mentions them", () => {
    expect(markMentions("<p>Nice. @Bob and @noa, not @Bobby or me@Bob.</p>", ["Bob", "Noa"])).toBe('<p>Nice. <span class="channel-mention">@Bob</span> and <span class="channel-mention">@noa</span>, not @Bobby or me@Bob.</p>');
    // Never inside code, a link or a tag.
    expect(markMentions('<p><code>@Bob</code> <a href="x@Bob" title="@Bob">see @Bob</a></p>', ["Bob"])).toBe('<p><code>@Bob</code> <a href="x@Bob" title="@Bob">see @Bob</a></p>');
    // The longest name wins, and a name's own signs are only text.
    expect(markMentions("<p>@Bob Lee @C.</p>", ["Bob", "Bob Lee", "C."])).toBe('<p><span class="channel-mention">@Bob Lee</span> <span class="channel-mention">@C.</span></p>');
    expect(markMentions("<p>@Bob</p>", [])).toBe("<p>@Bob</p>");
    // Only A to Z match in any case, as the daemon compares.
    expect(markMentions("<p>@émile @Émile @ÉMILE</p>", ["Émile"])).toBe('<p>@émile <span class="channel-mention">@Émile</span> <span class="channel-mention">@ÉMILE</span></p>');
  });

  it("never writes into a tag whose title holds < and >", () => {
    // WebKit before Safari 26 leaves them as they are in an attribute.
    const link = '<p><a href="https://x.y" title="></a> @Bob <img src=x onerror=alert(1)>">a link</a></p>';
    expect(markMentions(link, ["Bob"])).toBe(link);
    expect(markMentions(`${link}<p>@Bob</p>`, ["Bob"])).toBe(`${link}<p><span class="channel-mention">@Bob</span></p>`);
  });

  it("a channel nobody has written in yet", () => {
    const notice = { ...post(1, "system", null, 1), author: { kind: "moonlet" } } as Post;
    expect(justCreated(0, [])).toBe(true);
    expect(justCreated(1, [notice])).toBe(true);
    // Not read yet, written in, or only its latest notices are read.
    expect(justCreated(4, [])).toBe(false);
    expect(justCreated(2, [notice, post(2, "message", null, 2)])).toBe(false);
    expect(justCreated(140, [{ ...notice, seq: 140 }])).toBe(false);
  });

  it("when something happened, as short as it can be said", () => {
    const now = new Date(2026, 11, 23, 15, 0).getTime();
    const said = (...at: [number, number, number, number, number]) => shortWhen(new Date(...at).getTime(), now, "en-GB");
    expect(said(2026, 11, 23, 10, 12)).toBe("10:12");
    expect(said(2026, 11, 22, 23, 59)).toBe("Tue");
    expect(said(2026, 11, 17, 0, 1)).toBe("Thu");
    expect(said(2026, 11, 16, 23, 59)).toBe("16 Dec");
  });
});
