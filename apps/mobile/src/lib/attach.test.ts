import { describe, expect, it } from "vitest";
import { MAX_IMAGES, chatMessage, cannotRead, fitImage, givenBack, imagesOnNewSession, jpegName, newSessionAttach, restoredMessage, roomFor } from "./attach";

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

describe("restoredMessage", () => {
  it("gives back the text and the images of a message nothing will send", () => {
    expect(restoredMessage({ id: 4, text: "Why is this cut off?", images: [SHOT] })).toEqual({ text: "Why is this cut off?", images: [SHOT] });
    expect(restoredMessage({ id: 4, text: "Run the tests" })).toEqual({ text: "Run the tests", images: [] });
  });
});

const OTHER = { name: "IMG_0413.jpg", media_type: "image/jpeg", data: "/9j/4BBQ" };

describe("givenBack", () => {
  it("puts a message given back before what the composer holds now", () => {
    expect(givenBack({ text: "And the footer", images: [OTHER] }, { text: "Why is this cut off?", images: [SHOT] })).toEqual({
      text: "Why is this cut off?\n\nAnd the footer",
      images: [SHOT, OTHER],
    });
  });

  it("keeps what is there when the message given back had no text, and takes it whole into an empty composer", () => {
    expect(givenBack({ text: "And the footer", images: [] }, { text: "", images: [SHOT] })).toEqual({ text: "And the footer", images: [SHOT] });
    expect(givenBack({ text: "  ", images: [] }, { text: "Run the tests", images: [] })).toEqual({ text: "Run the tests", images: [] });
  });
});

describe("jpegName", () => {
  it("names a picked image after its file, as a JPEG", () => {
    expect(jpegName("IMG_0412.HEIC")).toBe("IMG_0412.jpg");
    expect(jpegName("Screenshot 2026-12-03 at 09.14.png")).toBe("Screenshot 2026-12-03 at 09.14.jpg");
    expect(jpegName("photo")).toBe("photo.jpg");
    expect(jpegName("")).toBe("image.jpg");
  });
});

describe("cannotRead", () => {
  it("says which image could not be read and what to pick instead", () => {
    expect(cannotRead("scan.tiff")).toBe("Could not read scan.tiff. Pick a photo or a screenshot.");
    expect(cannotRead("")).toBe("Could not read that image. Pick a photo or a screenshot.");
  });
});

describe("roomFor", () => {
  it("takes picked images up to 20 in one message, and says when it left some out", () => {
    expect(MAX_IMAGES).toBe(20);
    expect(roomFor(18, 5)).toEqual({ take: 2, note: "Up to 20 images go in one message: 3 were left out." });
    expect(roomFor(0, 3)).toEqual({ take: 3, note: null });
    expect(roomFor(20, 1)).toEqual({ take: 0, note: "Up to 20 images go in one message: 1 was left out." });
  });
});

describe("newSessionAttach", () => {
  it("offers images on a Mac that takes them, and says to update one that does not", () => {
    expect(newSessionAttach({ version: "0.2.4", hostLabel: "studio-mini", fromTask: false })).toEqual({ button: true, note: null });
    expect(newSessionAttach({ version: "0.2.3", hostLabel: "studio-mini", fromTask: false })).toEqual({ button: false, note: "Update moonlet on studio-mini to attach images to a new session." });
  });

  it("says nothing about updating when starting from a task, whose prompt card has no buttons", () => {
    expect(newSessionAttach({ version: "0.2.3", hostLabel: "studio-mini", fromTask: true })).toEqual({ button: false, note: null });
  });
});
