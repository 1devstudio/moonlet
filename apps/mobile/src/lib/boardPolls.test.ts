import { describe, expect, it } from "vitest";
import { detailsCache } from "./detailsCache";
import { duePrs, fewAtATime } from "./boardPolls";

const open = { number: 147, state: "open" };
const merged = { number: 148, state: "merged" };

describe("duePrs", () => {
  it("asks about open PRs and sessions never asked about, never merged ones, and no-PR sessions every 5 minutes", async () => {
    let now = 0;
    const cache = detailsCache(60_000, () => now);
    await cache.load("pr:mac:s-open", async () => open);
    await cache.load("pr:mac:s-merged", async () => merged);
    await cache.load("pr:mac:s-none", async () => null);
    const sessions = [
      { id: "s-open", archived: false },
      { id: "s-merged", archived: false },
      { id: "s-none", archived: false },
      { id: "s-new", archived: false },
      { id: "s-gone", archived: true },
    ];
    now = 60_000;
    expect(duePrs("mac", sessions, cache, now)).toEqual(["s-open", "s-new"]);
    now = 300_000;
    expect(duePrs("mac", sessions, cache, now)).toEqual(["s-open", "s-none", "s-new"]);
  });
});

describe("fewAtATime", () => {
  it("runs every job, no more than the given number at once", async () => {
    let running = 0;
    let most = 0;
    const done: number[] = [];
    const job = (i: number) => async () => {
      running++;
      most = Math.max(most, running);
      await new Promise((r) => setTimeout(r, 5));
      running--;
      done.push(i);
    };
    await fewAtATime([1, 2, 3, 4, 5, 6, 7, 8, 9, 10].map(job), 4);
    expect(most).toBe(4);
    expect(done.sort((a, b) => a - b)).toEqual([1, 2, 3, 4, 5, 6, 7, 8, 9, 10]);
  });

  it("goes on after a job fails", async () => {
    const done: string[] = [];
    await fewAtATime(
      [
        async () => {
          throw new Error("no gh");
        },
        async () => void done.push("second"),
      ],
      1,
    );
    expect(done).toEqual(["second"]);
  });
});
