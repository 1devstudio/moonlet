import { describe, expect, it } from "vitest";
import { feedScroll, feedScrolled, putBack } from "./channelCompose";

describe("a channel's composer and feed (X146, X147)", () => {
  it("a message that was not sent goes back before what was typed since", () => {
    expect(putBack("Ship it", "")).toBe("Ship it");
    expect(putBack("Ship it", "and tell Noa")).toBe("Ship it\nand tell Noa");
    expect(putBack("", "and tell Noa")).toBe("and tell Noa");
  });

  it("opens at the newest post, and stays where the user reads", () => {
    const seen = { top: 0, height: 0, client: 500, view: "c1 all", first: 1, last: 0, mine: false };
    // 100 posts, 4000 px in a 500 px window.
    expect(feedScroll(null, { ...seen, height: 4000, last: 100 })).toBe(4000);
    const reading = { ...seen, height: 4000, last: 100, top: 1200 };
    const more = { ...reading, height: 4060, last: 101 };
    expect(feedScroll(reading, more)).toBeNull();
    // The user's own message shows, and so does one that comes as they are at the end.
    expect(feedScroll(reading, { ...more, mine: true })).toBe(4060);
    expect(feedScroll({ ...reading, top: 3480 }, more)).toBe(4060);
    // Another filter starts at its end.
    expect(feedScroll(reading, { ...reading, view: "c1 asks", height: 900 })).toBe(900);
  });

  it("stays where the user reads once work opened in the feed made it taller", () => {
    const at = { top: 1200, height: 2000, client: 800, view: "c1 all", first: 1, last: 9, mine: false };
    const read = feedScrolled(at, { scrollTop: 1250, scrollHeight: 2500, clientHeight: 800 });
    expect(feedScroll(read, { ...at, top: 1250, height: 2500 })).toBeNull();
  });

  it("earlier posts leave the one being read in place", () => {
    const at = { top: 40, height: 4000, client: 500, view: "c1 all", first: 101, last: 200, mine: false };
    expect(feedScroll(at, { ...at, first: 1, height: 7900 })).toBe(3940);
  });
});
