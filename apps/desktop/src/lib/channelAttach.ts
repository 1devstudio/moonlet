/** As the daemon's `channel_files`: 25 MiB a file, 10 a post, parts of 4 MiB (X145). */
const FILE_MAX = 25 * 1024 * 1024;
const FILES_PER_POST = 10;
const PART_MAX = 4 * 1024 * 1024;

/** Of the files `picked`, those the post can take beside the `held` ones, and why the others can't go. */
export function attachable<F extends { name: string; size: number }>(held: readonly F[], picked: readonly F[]): { take: F[]; refused: { file: F; why: string }[] } {
  const take: F[] = [];
  const refused: { file: F; why: string }[] = [];
  for (const f of picked) {
    if (f.size > FILE_MAX) refused.push({ file: f, why: "Over 25 MB" });
    else if (held.length + take.length >= FILES_PER_POST) refused.push({ file: f, why: `${FILES_PER_POST} files a post` });
    else take.push(f);
  }
  return { take, refused };
}

/** The `[start, end)` byte ranges a file of `size` bytes is sent in. */
export function uploadParts(size: number): [number, number][] {
  const parts: [number, number][] = [];
  for (let at = 0; at < size; at += PART_MAX) parts.push([at, Math.min(at + PART_MAX, size)]);
  return parts;
}

/** A file's size as its chip shows it: "182 KB", "1.2 MB", "31 MB". */
export function fileSize(bytes: number): string {
  const mb = bytes / (1024 * 1024);
  if (mb < 1) return `${Math.max(1, Math.round(bytes / 1024))} KB`;
  return mb < 10 ? `${Math.round(mb * 10) / 10} MB` : `${Math.round(mb)} MB`;
}
