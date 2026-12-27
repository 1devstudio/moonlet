// Files in a channel (X147): picked for a post, shown on one, and opened.

import { useEffect, useRef, useState } from "react";
import { FileText, Image as ImageIcon, Paperclip, X } from "lucide-react";
import { fileSize } from "@desktop/lib/channelAttach";
import type { Post } from "@desktop/lib/protocol";
import { errorText } from "../lib/busy";
import { readFile } from "../lib/channelData";
import { type PickedFile, fileKind } from "../lib/channelView";
import { Markdown } from "./Markdown";
import { Sheet } from "./Sheet";
import { Btn, cx } from "./ui";

type PostFile = NonNullable<Post["files"]>[number];
/** An image up to this size shows in the feed at once; a bigger one waits for a tap, as the phone may be on mobile data. */
const PREVIEW_MAX = 2 * 1024 * 1024;

const icon = (name: string) => (fileKind(name) === "image" ? <ImageIcon size={16} className="flex-none text-muted" /> : <FileText size={16} className="flex-none text-muted" />);

/** The paperclip: iOS asks where from (Photo Library, camera, Files). */
export function AttachFiles({ onPicked }: { onPicked: (files: File[]) => void }) {
  const input = useRef<HTMLInputElement>(null);
  return (
    <>
      <button type="button" aria-label="Attach a photo or file" onClick={() => input.current?.click()} className="flex h-11 w-10 flex-none items-center justify-center text-muted">
        <Paperclip size={19} />
      </button>
      <input
        ref={input}
        type="file"
        aria-label="Files to attach"
        multiple
        hidden
        onChange={(e) => {
          const files = Array.from(e.target.files ?? []);
          // The same file can be picked again after it was removed.
          e.target.value = "";
          if (files.length) onPicked(files);
        }}
      />
    </>
  );
}

/** The files picked, each with its size or why it can't go, and × to remove it. */
export function PickedFiles({ files, onRemove }: { files: PickedFile[]; onRemove: (i: number) => void }) {
  if (!files.length) return null;
  return (
    <div className="scroll flex max-h-40 flex-col gap-1.5 overflow-y-auto pb-2">
      {files.map((f, i) => (
        <div key={`${f.file.name}-${i}`} className={cx("flex min-h-11 flex-none items-center gap-2.5 rounded-[10px] border bg-panel pl-3", f.ok ? "border-border-strong" : "border-error/50")}>
          {icon(f.file.name)}
          <span className="min-w-0 flex-1 truncate text-[14px]">{f.file.name}</span>
          <span className={cx("flex-none text-[12.5px]", f.ok ? "text-muted" : "text-error")}>{f.note}</span>
          <button type="button" aria-label={`Remove ${f.file.name}`} onClick={() => onRemove(i)} className="flex h-11 w-11 flex-none items-center justify-center text-muted">
            <X size={16} />
          </button>
        </div>
      ))}
    </div>
  );
}

/** The address of a file's bytes while it shows; null until it came. */
function useFile(host: string, channel: string, f: PostFile, want: boolean) {
  const [file, setFile] = useState<{ blob: Blob; url: string } | null>(null);
  const [error, setError] = useState<string | null>(null);
  useEffect(() => {
    if (!want) return;
    let url: string | null = null;
    let gone = false;
    readFile(host, channel, f).then(
      (blob) => {
        if (gone) return;
        url = URL.createObjectURL(blob);
        setFile({ blob, url });
      },
      (e) => !gone && setError(errorText(e)),
    );
    return () => {
      gone = true;
      if (url) URL.revokeObjectURL(url);
    };
  }, [host, channel, f.sha256, want]);
  return { file, error };
}

function FileSheet({ host, channel, f, onClose }: { host: string; channel: string; f: PostFile; onClose: () => void }) {
  const { file, error } = useFile(host, channel, f, true);
  const [text, setText] = useState<string | null>(null);
  const [failed, setFailed] = useState<string | null>(null);
  const kind = fileKind(f.name);
  useEffect(() => {
    if (file && kind === "text") void file.blob.text().then(setText);
  }, [file, kind]);
  const shared = file && new File([file.blob], f.name, { type: file.blob.type });
  const canShare = !!shared && !!navigator.canShare?.({ files: [shared] });
  const share = () => shared && void navigator.share({ files: [shared] }).catch((e) => (e as Error).name !== "AbortError" && setFailed(errorText(e)));
  return (
    <Sheet label={f.name} onClose={onClose}>
      <div className="flex flex-none items-center gap-2 px-4 pb-2">
        <h2 className="m-0 min-w-0 flex-1 truncate text-[16px] font-semibold">{f.name}</h2>
        <span className="text-[13px] text-muted">{fileSize(f.size)}</span>
        <button type="button" aria-label="Close" onClick={onClose} className="-mr-2 flex h-11 w-11 flex-none items-center justify-center text-muted">
          <X size={18} />
        </button>
      </div>
      <div className="scroll min-h-0 overflow-y-auto px-4 pb-3">
        {(error ?? failed) && (
          <p role="alert" className="m-0 pb-2 text-[13.5px] text-error">
            {error ?? failed}
          </p>
        )}
        {!file && !error && <p className="m-0 text-[14px] text-muted">Loading…</p>}
        {file && kind === "image" && <img src={file.url} alt={f.name} className="mx-auto block max-w-full rounded-[10px]" />}
        {text !== null && (f.name.toLowerCase().endsWith(".md") ? <Markdown text={text} /> : <pre className="selectable m-0 font-mono text-[12.5px] leading-[1.45] break-words whitespace-pre-wrap">{text}</pre>)}
        {file && kind === "other" && <p className="m-0 text-[14px] text-muted">{canShare ? "moonlet can't show this kind of file. Share it to open it in another app." : "moonlet can't show this kind of file here. Open it on the Mac."}</p>}
      </div>
      {canShare && (
        <div className="flex-none px-4 pt-1">
          <Btn className="w-full" onClick={share}>
            Share…
          </Btn>
        </div>
      )}
    </Sheet>
  );
}

function PostFileView({ host, channel, f }: { host: string; channel: string; f: PostFile }) {
  const [open, setOpen] = useState(false);
  const small = fileKind(f.name) === "image" && f.size <= PREVIEW_MAX;
  const { file } = useFile(host, channel, f, small);
  return (
    <>
      {small && file ? (
        <button type="button" aria-label={`Open ${f.name}`} onClick={() => setOpen(true)} className="overflow-hidden rounded-[10px] border border-border">
          <img src={file.url} alt={f.name} className="block max-h-72 w-full object-cover" />
        </button>
      ) : (
        <button type="button" aria-label={`Open ${f.name}, ${fileSize(f.size)}`} onClick={() => setOpen(true)} className="flex min-h-11 items-center gap-2.5 rounded-[10px] border border-border-strong bg-raised px-3 text-left">
          {icon(f.name)}
          <span className="min-w-0 flex-1 truncate text-[14px]">{f.name}</span>
          <span className="flex-none text-[12.5px] text-muted">{fileSize(f.size)}</span>
        </button>
      )}
      {open && <FileSheet host={host} channel={channel} f={f} onClose={() => setOpen(false)} />}
    </>
  );
}

export const PostFiles = ({ host, p }: { host: string; p: Post }) => (p.files ?? []).map((f) => <PostFileView key={f.sha256} host={host} channel={p.channel} f={f} />);
