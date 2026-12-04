import { describe, expect, it } from "vitest";
import { chatMessage, fitImage, imagesOnNewSession, sentBack } from "./attach";

describe("fitImage", () => {
  it("shrinks a photo so its long edge is 1568 px, keeping its shape", () => {
    // An iPhone's 12 MP photo, landscape and portrait.
    expect(fitImage(4032, 3024)).toEqual({ width: 1568, height: 1176 });
    expect(fitImage(1170, 2532)).toEqual({ width: 725, height: 1568 });
  });

  it("keeps an image already that small as it is", () => {
    expect(fitImage(800, 600)).toEqual({ width: 800, height: 600 });
    expect(fitImage(1568, 1568)).toEqual({ width: 1568, height: 1568 });
  });
});

describe("imagesOnNewSession", () => {
  it("lets a Mac on moonletd 0.2.4 or later start a session with images", () => {
    expect(imagesOnNewSession("0.2.4")).toBe(true);
    expect(imagesOnNewSession("0.3.0")).toBe(true);
  });

  it("does not on an older moonletd, which would drop them, nor on one whose version is unknown", () => {
    expect(imagesOnNewSession("0.2.3")).toBe(false);
    expect(imagesOnNewSession("0.1.42")).toBe(false);
    expect(imagesOnNewSession(null)).toBe(false);
  });
});

const SHOT = { name: "IMG_0412.jpg", media_type: "image/jpeg", data: "/9j/4AAQ" };

describe("chatMessage", () => {
  it("sends the trimmed text with the images", () => {
    expect(chatMessage("  Why is this cut off?\n", [SHOT])).toEqual({ text: "Why is this cut off?", images: [SHOT] });
    expect(chatMessage("Run the tests", [])).toEqual({ text: "Run the tests", images: [] });
  });

  it("sends images with no text, and nothing when there is neither", () => {
    expect(chatMessage(" ", [SHOT])).toEqual({ text: "", images: [SHOT] });
    expect(chatMessage("  \n", [])).toBeNull();
  });
});

describe("sentBack", () => {
  it("gives back the text and the images of a message nothing will send", () => {
    expect(sentBack({ id: 4, text: "Why is this cut off?", images: [SHOT] })).toEqual({ text: "Why is this cut off?", images: [SHOT] });
    expect(sentBack({ id: 4, text: "Run the tests" })).toEqual({ text: "Run the tests", images: [] });
  });
});
