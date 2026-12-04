// Attaching images to a message (X40 Attach images): the + beside the text
// box opens iOS's picker (photo library, camera, Files), and the picked
// images show as thumbnails above it until the message goes.

import { useRef, useState } from "react";
import { ImagePlus, X } from "lucide-react";
import type { ChatImage } from "@desktop/lib/attachments";
import { type ChatMessage, cannotRead, readImage, roomFor } from "../lib/attach";
import { cx } from "./ui";

/** The images waiting to go with the next message, and adding and removing them. */
export function useAttachedImages(onError: (text: string) => void) {
  const [images, setImages] = useState<ChatImage[]>([]);
  const add = async (files: File[]) => {
    const room = roomFor(images.length, files.length);
    if (room.note) onError(room.note);
    for (const file of files.slice(0, room.take)) {
      try {
        const image = await readImage(file);
        setImages((cur) => [...cur, image]);
      } catch {
        onError(cannotRead(file.name));
      }
    }
  };
  const remove = (i: number) => setImages((cur) => cur.filter((_, j) => j !== i));
  /** Empties the strip, once its images went with a message. */
  const clear = () => setImages([]);
  /** Puts a message's images back before those picked meanwhile. */
  const restore = (back: ChatMessage["images"]) => setImages((cur) => [...back, ...cur]);
  return { images, add, remove, clear, restore };
}

/** The + that picks images; `onPicked` gets the files chosen. */
export function AttachButton({ onPicked, compact }: { onPicked: (files: File[]) => void; compact?: boolean }) {
  const input = useRef<HTMLInputElement>(null);
  return (
    <>
      <button type="button" aria-label="Attach images" onClick={() => input.current?.click()} className={cx("flex flex-none items-center justify-center text-muted", compact ? "h-9 w-9" : "h-10 w-10 rounded-full bg-raised")}>
        <ImagePlus size={18} />
      </button>
      <input
        ref={input}
        type="file"
        accept="image/*"
        multiple
        hidden
        onChange={(e) => {
          const files = Array.from(e.target.files ?? []);
          // The same image can be picked again after it was removed.
          e.target.value = "";
          if (files.length) onPicked(files);
        }}
      />
    </>
  );
}

/** The attached images as thumbnails, each with × to remove it. */
export function ImageStrip({ images, onRemove }: { images: ChatImage[]; onRemove: (i: number) => void }) {
  if (!images.length) return null;
  return (
    <div className="scroll flex gap-2 overflow-x-auto px-3 pt-2">
      {images.map((img, i) => (
        <div key={`${img.name}-${i}`} className="relative h-16 w-16 flex-none">
          <img src={`data:${img.media_type};base64,${img.data}`} alt={img.name} className="h-16 w-16 rounded-[10px] border border-border object-cover" />
          <button type="button" aria-label={`Remove ${img.name}`} onClick={() => onRemove(i)} className="absolute -top-1.5 -right-1.5 flex h-6 w-6 items-center justify-center rounded-full border border-border-strong bg-panel text-fg">
            <X size={12} />
          </button>
        </div>
      ))}
    </div>
  );
}
