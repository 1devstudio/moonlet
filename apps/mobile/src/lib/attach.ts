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

/** `chat.send`'s text and images for what the composer holds; null when
 * there is nothing to send. Images go without text too. */
export function chatMessage(text: string, images: ChatImage[]): { text: string; images: ChatImage[] } | null {
  const t = text.trim();
  return t || images.length ? { text: t, images } : null;
}

/** The text and images of a held message nothing will send (X73), for the composer. */
export function sentBack(params: Record<string, unknown>): { text: string; images: ChatImage[] } {
  return {
    text: typeof params.text === "string" ? params.text : "",
    images: Array.isArray(params.images) ? (params.images as ChatImage[]) : [],
  };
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
  const dot = file.name.lastIndexOf(".");
  const name = `${dot > 0 ? file.name.slice(0, dot) : file.name || "image"}.jpg`;
  return { name, media_type: "image/jpeg", data: base64(await blob.arrayBuffer()) };
}
