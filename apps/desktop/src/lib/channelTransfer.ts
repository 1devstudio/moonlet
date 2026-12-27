// Files to and from a channel's posts (X145), in parts, for the Mac (X146)
// and the phone (X147).

import { uploadParts } from "./channelAttach";
import { rpc } from "./daemon";
import { M } from "./protocol";

/** Sends `file` to the workspace's channel files, in parts unless the host has it already; what a post names it by. */
export async function sendFile(host: string, workspace: string, file: File): Promise<{ sha256: string; name: string }> {
  const bytes = new Uint8Array(await file.arrayBuffer());
  const sha256 = [...new Uint8Array(await crypto.subtle.digest("SHA-256", bytes))].map((b) => b.toString(16).padStart(2, "0")).join("");
  const begun = await rpc<{ upload?: string | null; have: boolean }>(host, M.channelUploadBegin, { workspace, name: file.name, size: file.size, sha256 });
  if (!begun.have && begun.upload) {
    for (const [start, end] of uploadParts(bytes.length)) {
      await rpc(host, M.channelUploadPart, { upload: begun.upload, offset: start, data: base64(bytes.subarray(start, end)) });
    }
    await rpc(host, M.channelUploadFinish, { upload: begun.upload });
  }
  return { sha256, name: file.name };
}

/** The base64 parts of a file one of channel `id`'s posts carries. */
export async function fetchFile(host: string, id: string, file: { sha256: string; name: string; size: number }): Promise<string[]> {
  const parts: string[] = [];
  for (let at = 0; at < file.size; ) {
    const { data } = await rpc<{ data: string; size: number }>(host, M.channelAttachment, { id, sha256: file.sha256, offset: at });
    const got = atob(data).length;
    if (got === 0) throw new Error(`${file.name} did not arrive whole`);
    parts.push(data);
    at += got;
  }
  return parts;
}

function base64(bytes: Uint8Array): string {
  let s = "";
  for (let i = 0; i < bytes.length; i += 0x8000) s += String.fromCharCode(...bytes.subarray(i, i + 0x8000));
  return btoa(s);
}
