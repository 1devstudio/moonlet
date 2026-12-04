// Images attached on the phone (X40 Attach images): picked from the
// photo library, the camera or Files, made small enough to send, and sent
// to the agent with the message.

import { type ChatImage, base64 } from "@desktop/lib/attachments";
import { older } from "@desktop/lib/versions";

/** The long edge Claude reads an image at; a larger one only costs more to send. */
export const MAX_EDGE = 1568;

/** The size to send an image of `width` × `height` at: its long edge at
 * most {@link MAX_EDGE}, its shape kept, never made larger. */
export function fitImage(width: number, height: number): { width: number; height: number } {
  const scale = Math.min(1, MAX_EDGE / Math.max(width, height));
  return { width: Math.round(width * scale), height: Math.round(height * scale) };
}

/** The first moonletd whose `session.create` takes `images`; an older one
 * starts the session without them. */
export const NEW_SESSION_IMAGES_SINCE = "0.2.4";

/** Can a new session on a Mac running moonletd `version` start with images? */
export function imagesOnNewSession(version: string | null): boolean {
  return !!version && !older(version, NEW_SESSION_IMAGES_SINCE);
}

/** A message's text and its images, as `chat.send` takes them. */
export interface ChatMessage {
  text: string;
  images: ChatImage[];
}

/** `chat.send`'s text and images for what the composer holds; null when
 * there is nothing to send. Images go without text too. */
export function chatMessage(text: string, images: ChatImage[]): ChatMessage | null {
  const t = text.trim();
  return t || images.length ? { text: t, images } : null;
}

/** The text and images of a held message nothing will send (X73), for the composer. */
export function restoredMessage(params: Record<string, unknown>): ChatMessage {
  return {
    text: typeof params.text === "string" ? params.text : "",
    images: Array.isArray(params.images) ? (params.images as ChatImage[]) : [],
  };
}

/** What the composer holds once message `back` is given back to it:
 * `back` first, then what was typed and picked meanwhile. */
export function givenBack(current: ChatMessage, back: ChatMessage): ChatMessage {
  const text = back.text && current.text.trim() ? `${back.text}\n\n${current.text}` : back.text || current.text;
  return { text, images: [...back.images, ...current.images] };
}

/** The name a picked image is sent under: its file's, as a JPEG. */
export function jpegName(file: string): string {
  const dot = file.lastIndexOf(".");
  return `${(dot > 0 ? file.slice(0, dot) : file) || "image"}.jpg`;
}

/** What the composer says of an image it could not read. */
export function cannotRead(file: string): string {
  return `Could not read ${file || "that image"}. Pick a photo or a screenshot.`;
}

/** The most images one message takes, well inside the link's frame. */
export const MAX_IMAGES = 20;

/** How many of `picked` new images fit beside the `have` already
 * attached, and what to say of those left out. */
export function roomFor(have: number, picked: number): { take: number; note: string | null } {
  const take = Math.max(0, Math.min(picked, MAX_IMAGES - have));
  const left = picked - take;
  return { take, note: left ? `Up to ${MAX_IMAGES} images go in one message: ${left} ${left === 1 ? "was" : "were"} left out.` : null };
}

/** New session's image button and its note, for a Mac on moonletd
 * `version`: a task's prompt card has no buttons, so it says nothing. */
export function newSessionAttach(o: { version: string | null; hostLabel: string; fromTask: boolean }): { button: boolean; note: string | null } {
  if (o.fromTask) return { button: false, note: null };
  if (imagesOnNewSession(o.version)) return { button: true, note: null };
  return { button: false, note: `Update moonlet on ${o.hostLabel} to attach images to a new session.` };
}

/** A picked image as it is sent: drawn at {@link fitImage}'s size and
 * encoded as JPEG, so any image WebKit can show (HEIC included) goes, and
 * a 12 MP photo goes as a few hundred KB. */
export async function readImage(file: File): Promise<ChatImage> {
  const bitmap = await createImageBitmap(file);
  const { width, height } = fitImage(bitmap.width, bitmap.height);
  const canvas = document.createElement("canvas");
  canvas.width = width;
  canvas.height = height;
  const ctx = canvas.getContext("2d");
  if (!ctx) throw new Error(`Could not read ${file.name}`);
  // JPEG has no transparency: a transparent screenshot shows on white, as on a page.
  ctx.fillStyle = "#fff";
  ctx.fillRect(0, 0, width, height);
  ctx.drawImage(bitmap, 0, 0, width, height);
  bitmap.close();
  const blob = await new Promise<Blob | null>((done) => canvas.toBlob(done, "image/jpeg", 0.85));
  if (!blob) throw new Error(`Could not read ${file.name}`);
  return { name: jpegName(file.name), media_type: "image/jpeg", data: base64(await blob.arrayBuffer()) };
}
