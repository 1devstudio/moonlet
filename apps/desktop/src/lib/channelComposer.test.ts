import { describe, expect, it } from "vitest";
import { composers } from "./channelComposer";

/** Composers over a plain store of texts, and a send the test ends. */
function setup(texts: Record<string, string> = {}) {
  const boxes = composers<string>({ read: (key) => texts[key] ?? "", write: (key, text) => void (texts[key] = text) });
  let end!: (sent: boolean | Error) => void;
  const deliver = () => new Promise<boolean>((yes, no) => (end = (r) => (r instanceof Error ? no(r) : yes(r))));
  return { boxes, texts, deliver, end: (r: boolean | Error) => end(r) };
}

describe("a channel's composer (X146, X147)", () => {
  it("a send that fails puts its text and files back, before what was typed since", async () => {
    const { boxes, texts, deliver, end } = setup({ "mac:c1": "Ship it" });
    boxes.setFiles("mac:c1", ["notes.md"]);
    const sent = boxes.send("mac:c1", ["notes.md"], deliver);
    expect(boxes.of("mac:c1")).toEqual({ text: "", files: [], sending: true, error: null });
    // Typed after leaving the channel and coming back.
    boxes.setText("mac:c1", "and tell Noa");
    boxes.setFiles("mac:c1", ["plan.pdf"]);
    end(new Error("the host is offline"));
    expect(await sent).toBe(false);
    expect(boxes.of("mac:c1")).toEqual({ text: "Ship it\nand tell Noa", files: ["notes.md", "plan.pdf"], sending: false, error: "the host is offline" });
    expect(texts["mac:c1"]).toBe("Ship it\nand tell Noa");
    expect(boxes.of("mac:c2")).toEqual({ text: "", files: [], sending: false, error: null });
  });

  it("a full disk loses nothing of a message that failed", async () => {
    const boxes = composers<string>({
      read: () => "",
      write: () => {
        throw new Error("QuotaExceededError");
      },
    });
    boxes.setText("mac:c1", "Ship it");
    expect(await boxes.send("mac:c1", ["notes.md"], () => Promise.resolve(false))).toBe(false);
    expect(boxes.of("mac:c1")).toEqual({ text: "Ship it", files: ["notes.md"], sending: false, error: null });
  });

  it("holds unsent work while it has text, files or a send under way", async () => {
    const { boxes, deliver, end } = setup();
    expect(boxes.unsent()).toBe(false);
    boxes.setText("mac:c1", "Ship it");
    expect(boxes.unsent()).toBe(true);
    const sent = boxes.send("mac:c1", [], deliver);
    expect(boxes.unsent()).toBe(true);
    end(true);
    expect(await sent).toBe(true);
    expect(boxes.unsent()).toBe(false);
    boxes.setFiles("mac:c1", ["notes.md"]);
    expect(boxes.unsent()).toBe(true);
    boxes.setFiles("mac:c1", []);
    expect(boxes.unsent()).toBe(false);
  });

  it("sends one message at a time, and nothing when there is nothing", async () => {
    const { boxes, deliver, end } = setup({ "mac:c1": "  " });
    expect(await boxes.send("mac:c1", [], deliver)).toBe(false);
    boxes.setText("mac:c1", "Ship it");
    const first = boxes.send("mac:c1", [], deliver);
    boxes.setText("mac:c1", "Again");
    expect(await boxes.send("mac:c1", [], () => Promise.resolve(true))).toBe(false);
    expect(boxes.of("mac:c1").text).toBe("Again");
    end(true);
    expect(await first).toBe(true);
  });
});
