import { describe, expect, it } from "vitest";
import { attachable, fileSize, uploadParts } from "./channelAttach";

const f = (name: string, size: number) => ({ name, size });

describe("attachments in the composer (X146)", () => {
  it("25 MB a file and 10 a post", () => {
    const held = Array.from({ length: 8 }, (_, i) => f(`shot-${i}.png`, 1000));
    expect(attachable(held, [f("log.txt", 26_214_401), f("a.png", 10), f("b.png", 10), f("c.png", 10)])).toEqual({
      take: [f("a.png", 10), f("b.png", 10)],
      refused: [
        { file: f("log.txt", 26_214_401), why: "Over 25 MB" },
        { file: f("c.png", 10), why: "10 files a post" },
      ],
    });
    expect(attachable([], [f("ok.zip", 26_214_400)])).toEqual({ take: [f("ok.zip", 26_214_400)], refused: [] });
  });

  it("a file goes in parts of 4 MiB", () => {
    expect(uploadParts(10_000_000)).toEqual([
      [0, 4_194_304],
      [4_194_304, 8_388_608],
      [8_388_608, 10_000_000],
    ]);
    expect(uploadParts(0)).toEqual([]);
  });

  it("a file's size as the chips show it", () => {
    expect([fileSize(300), fileSize(4096), fileSize(186_368), fileSize(1_258_291), fileSize(32_505_856)]).toEqual(["1 KB", "4 KB", "182 KB", "1.2 MB", "31 MB"]);
  });
});
