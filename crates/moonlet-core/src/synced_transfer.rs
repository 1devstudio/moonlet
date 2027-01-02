//! How a synced folder's versions travel between hosts (X142 stack B): a
//! bundle carries a manifest and the blobs the other side lacks, each
//! length capped before it is read.

use std::collections::BTreeMap;

use std::collections::BTreeSet;

use crate::account::Log;
use crate::synced_folder::{Aside, Behind, Blob, Checked, Disk, Head, Manifest, Merged, Purges, Refused, Taken, Version};
use crate::synced_disk::FolderDisk;
use crate::synced_store::{Authors, FolderKind, Store};

/// The most a bundle's manifest takes: [`crate::synced_folder::MAX_FILES`]
/// files of at most 1,214 bytes each (path, two stamps, a blob id), with
/// room to spare.
pub const MANIFEST_CAP: u64 = 8 * 1024 * 1024;

/// The most a bundle's bytes take: [`crate::synced_store::WIKI_CAP`] of
/// blobs, a [`MANIFEST_CAP`] manifest, an id and a length (36 bytes) for
/// each of [`crate::synced_folder::MAX_FILES`] blobs, and the magic and the
/// two counts (12 bytes). A member's offer is held to it before any byte
/// of it is read.
pub const FOLDER_BUNDLE_CAP: u64 = crate::synced_store::WIKI_CAP + MANIFEST_CAP + crate::synced_folder::MAX_FILES as u64 * 36 + 12;

const MAGIC: &[u8; 4] = b"MSB1";

/// A bundle as it came: a manifest not yet checked, and its blobs.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Bundle {
    pub manifest: Manifest,
    pub blobs: BTreeMap<Blob, Vec<u8>>,
}

/// The byte form of a bundle: magic, the manifest's length and bytes, the
/// blob count, then each blob's id, length and bytes.
pub fn encode_bundle(m: &Checked, blobs: &BTreeMap<Blob, Vec<u8>>) -> Vec<u8> {
    let manifest = crate::synced_folder::encode(m);
    let mut out = MAGIC.to_vec();
    out.extend_from_slice(&(manifest.len() as u32).to_be_bytes());
    out.extend_from_slice(&manifest);
    out.extend_from_slice(&(blobs.len() as u32).to_be_bytes());
    for (id, bytes) in blobs {
        out.extend_from_slice(&id.0);
        out.extend_from_slice(&(bytes.len() as u32).to_be_bytes());
        out.extend_from_slice(bytes);
    }
    out
}

/// A bundle from its byte form. Each length is checked before what it
/// counts is read: the manifest against [`MANIFEST_CAP`], a blob against
/// [`crate::synced_store::BLOB_CAP`], and the blobs together against
/// [`crate::synced_store::WIKI_CAP`].
pub fn decode_bundle(bytes: &[u8]) -> Result<Bundle, Refused> {
    use crate::synced_store::{BLOB_CAP, WIKI_CAP};
    let mut r = bytes;
    let mut take = |n: u64| -> Result<&[u8], Refused> {
        if (r.len() as u64) < n {
            return Err(Refused::Malformed);
        }
        let (head, rest) = r.split_at(n as usize);
        r = rest;
        Ok(head)
    };
    let len = |b: &[u8]| u64::from(u32::from_be_bytes(b.try_into().expect("four bytes")));
    if take(4)? != MAGIC {
        return Err(Refused::Malformed);
    }
    let manifest_len = len(take(4)?);
    if manifest_len > MANIFEST_CAP {
        return Err(Refused::TooBig);
    }
    let manifest = crate::synced_folder::decode(take(manifest_len)?)?;
    let count = len(take(4)?);
    if count > crate::synced_folder::MAX_FILES as u64 {
        return Err(Refused::TooMany);
    }
    let (mut blobs, mut total) = (BTreeMap::new(), 0u64);
    for _ in 0..count {
        let id = Blob(take(32)?.try_into().expect("32 bytes"));
        let n = len(take(4)?);
        total += n;
        if n > BLOB_CAP || total > WIKI_CAP {
            return Err(Refused::TooBig);
        }
        if blobs.last_key_value().is_some_and(|(last, _)| *last >= id) {
            return Err(Refused::NotCanonical);
        }
        blobs.insert(id, take(n)?.to_vec());
    }
    if !r.is_empty() {
        return Err(Refused::Malformed);
    }
    Ok(Bundle { manifest, blobs })
}

/// One synced folder as the central host sees it.
pub struct Folder<'a> {
    pub kind: &'a str,
    pub workspace: &'a str,
    /// The folder's own rule for a file's path.
    pub is_file: &'a dyn Fn(&str) -> bool,
    /// The account's members, the central host included.
    pub members: &'a BTreeSet<String>,
    /// The purges recorded for the account.
    pub purges: &'a Purges,
    /// The caps an offer is held to: [`crate::synced_store::LIVE_CAP`]
    /// and [`crate::synced_store::STORE_CAP`].
    pub live_cap: u64,
    pub store_cap: u64,
    /// Who writes what (X127), for a kind whose paths are not every
    /// member's to write.
    pub authors: &'a Authors,
}

/// What taking an offer in did.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Received {
    pub merged: Merged,
    /// The purge hashes of the versions dropped as purged: the offering
    /// host had not heard of the purge yet.
    pub purged: Vec<[u8; 32]>,
}

/// The central side of a bundle from `from`: refused whole, leaving
/// nothing behind, or taken into `head` with the blobs it needs kept in
/// `store`. Its blobs wait in a quarantine beside the store and are moved
/// in only once the whole offer is taken.
pub fn receive(store: &Store, head: &mut Head, folder: &Folder, from: &str, bytes: &[u8], clock: &mut Log, now_ms: u64) -> Result<Received, Refused> {
    use crate::synced_folder::{check_bundle, check_shaped, merge_lines, missing_in_offer, offer_merging};
    use sha2::Digest;
    let kind = store.kind();
    let bundle = decode_bundle(bytes)?;
    check_bundle(&check_shaped(bundle.manifest.clone(), &kind.shape, folder.is_file)?, &bundle.blobs)?;
    // Checked whole first: a purged version's blob is the offer's, not a
    // stray, but it is never kept.
    let (mut kept, purged) = unpurged(bundle.manifest, folder);
    // A file past what the kind keeps (a day log older than the days that
    // sync), or of a teammate let go (X127), is left out, as the head drops
    // it below: never set aside, never refused.
    let dropped = |path: &str| (kind.expired)(path, now_ms) || folder.authors.let_go(kind, path);
    kept.retain(|path, _| !dropped(path));
    let sent = check_shaped(kept, &kind.shape, folder.is_file)?;
    let mut taken = head.clone();
    taken.files.retain(|path, _| !dropped(path));
    // What the head holds was offered, and so was what each was changed
    // from and the one each copy set aside is of: a record from this host's
    // time as a member does not say so (X142). Not a stamp the next prune
    // forgets, or each round would write the head.
    let kept_from = now_ms.saturating_sub(crate::synced_folder::KEEP_MS);
    let offered = taken.files.values().flat_map(|v| std::iter::once(&v.stamp).chain(&v.base).chain(v.of.as_ref().map(|a| &a.lost))).filter(|s| s.ms >= kept_from);
    taken.seen.extend(offered.cloned().collect::<Vec<_>>());
    // Each version new to the head is one its author may write (X127): a
    // teammate's folder its home's, the history the central host's. One
    // that is not refuses the whole offer, before anything is kept.
    let new = |path: &String, v: &Version| taken.files.get(path) != Some(v) && !taken.seen.contains(&v.stamp);
    if sent.files().iter().any(|(path, v)| new(path, v) && !folder.authors.may_offer(kind, path, crate::account::log_owner(&v.stamp.member))) {
        return Err(Refused::NotAllowed);
    }
    // The folder's lock from here on: no sweep removes a blob counted as
    // kept before the head that names it is taken.
    let mut quarantine = store.quarantine().map_err(|_| Refused::NotKept)?;
    let needed = missing_in_offer(&taken, &sent, from, folder.members, now_ms, |b| store.len(b).is_some())?;
    if needed.iter().any(|b| !bundle.blobs.contains_key(b)) {
        return Err(Refused::MissingBlob);
    }
    // `index.md` met at once keeps the lines both sides added (X142 7b,
    // U1); a merge past a page's 1 MiB sets the lost text aside instead.
    let mut joined: BTreeMap<Blob, Vec<u8>> = BTreeMap::new();
    let bytes_of = |b: &Blob| bundle.blobs.get(b).cloned().or_else(|| store.get(b));
    let mut merge = |path: &str, kept: &Version, lost: &Version| {
        if !(store.kind().merges_lines)(path) {
            return None;
        }
        let text = merge_lines(&bytes_of(&kept.blob?)?, &bytes_of(&lost.blob?)?)?;
        if text.len() as u64 > crate::synced_store::BLOB_CAP {
            return None;
        }
        let blob = Blob(sha2::Sha256::digest(&text).into());
        joined.insert(blob, text);
        Some(blob)
    };
    let merged = offer_merging(&mut taken, &sent, &kind.shape, from, folder.members, clock, now_ms, &mut merge)?;
    // Each teammate let go is said in the head (X127), so a member that
    // takes it before its log hears of the let-go keeps the files.
    for gone in folder.authors.gone.iter().filter_map(|id| (kind.gone_path)(id)) {
        if !taken.files.contains_key(&gone) {
            let blob = Blob(sha2::Sha256::digest(b"").into());
            joined.insert(blob, Vec::new());
            taken.files.insert(gone, Version { stamp: clock.stamp_now(now_ms), blob: Some(blob), base: None, of: None });
        }
    }
    // Each blob once: a merge can come out as a text the offer carries.
    let needed: BTreeSet<Blob> = needed.into_iter().chain(joined.keys().copied().filter(|b| store.len(b).is_none())).collect();
    // The live files and the copies set aside, each blob once.
    let live: BTreeSet<Blob> = taken.files.values().chain(merged.aside.iter().map(|(_, v)| v)).filter_map(|v| v.blob).collect();
    let size = |b: &Blob| bundle.blobs.get(b).or_else(|| joined.get(b)).map(|bytes| bytes.len() as u64).or_else(|| store.len(b)).unwrap_or(0);
    if live.iter().map(size).sum::<u64>() > folder.live_cap {
        return Err(Refused::Full);
    }
    // Every folder's store on this host together, with the blobs this
    // offer adds: measured before any is written, and taken in under the
    // same host-wide lock (after the folder's, always in that order).
    let _host = store.host_lock().map_err(|_| Refused::NotKept)?;
    if store.host_bytes() + needed.iter().map(size).sum::<u64>() > folder.store_cap {
        return Err(Refused::Full);
    }
    for b in &needed {
        let bytes = bundle.blobs.get(b).or_else(|| joined.get(b)).ok_or(Refused::MissingBlob)?;
        quarantine.hold(b, bytes).map_err(|_| Refused::NotKept)?;
    }
    quarantine.take_in().map_err(|_| Refused::NotKept)?;
    *head = taken;
    Ok(Received { merged, purged })
}

/// The central side of a fetch: the head's files whole, and the blobs
/// of its live files that `have` lacks. A blob the store lost fails the
/// fetch, never goes as nothing, and so do blobs past the kind's
/// [content cap](FolderKind::content_cap) together, which the member would
/// refuse.
pub fn bundle_head(store: &Store, head: &Head, have: &BTreeSet<Blob>, is_file: &dyn Fn(&str) -> bool) -> anyhow::Result<Vec<u8>> {
    use anyhow::Context;
    let checked = crate::synced_folder::check_shaped(head.files.clone(), &store.kind().shape, is_file).map_err(|e| anyhow::anyhow!("the head is not a folder's: {e:?}"))?;
    let wanted: BTreeSet<Blob> = head.files.values().filter_map(|v| v.blob).filter(|b| !have.contains(b)).collect();
    // The member refuses a bundle past the wiki's cap: said here, before
    // any of it is read.
    if wanted.iter().map(|b| store.len(b).unwrap_or(0)).sum::<u64>() > store.kind().content_cap {
        anyhow::bail!("the wiki's pages pass the 64 MiB a fetch carries");
    }
    let mut blobs = BTreeMap::new();
    for b in wanted {
        blobs.insert(b, store.get(&b).context("the store lacks a blob the head names")?);
    }
    Ok(encode_bundle(&checked, &blobs))
}

/// What a member's last rounds read of its pages and wrote of their
/// marks, kept between rounds while its daemon runs.
#[derive(Debug, Clone, Default)]
pub struct Seen {
    /// Each page's stat, its blob without its marker lines, and the marks
    /// whose line it starts with.
    pages: BTreeMap<String, (crate::team_memory::PageStat, Blob, BTreeSet<String>)>,
    /// The marks whose line this host wrote or found on its disk, by page:
    /// only a line shown here can be deleted here.
    shown: BTreeMap<String, BTreeSet<String>>,
    /// The pages its manifest holds but its disk does not (X142 10d), kept
    /// with the manifest in its store.
    behind: Behind,
    /// The projects this host knew at its last round, kept beside `behind`;
    /// none when its store says nothing of them.
    projects: Option<BTreeSet<String>>,
    /// The purges its store was last cleaned by.
    purged: Purges,
    /// The blobs of the versions its last fetch named that a purge removes:
    /// not kept, and not asked for again.
    left_out: BTreeSet<Blob>,
}

impl Seen {
    pub fn new() -> Seen {
        Seen::default()
    }

    /// Forgets what was read, so every page is read again.
    pub fn clear(&mut self) {
        self.pages.clear();
    }

    /// The seen of a host whose daemon starts: nothing read, and the pages
    /// its store's record says it does not write.
    pub fn starting(record: Head) -> Seen {
        Seen { behind: record.behind, projects: record.projects, ..Seen::default() }
    }

    /// `files`, this host's manifest, as its store keeps it.
    pub fn record(&self, files: &Manifest) -> Head {
        Head { files: files.clone(), behind: self.behind.clone(), projects: self.projects.clone(), ..Head::default() }
    }
}

/// The marked pages of a manifest (X142 7a): by page, the ids of the
/// copies of it kept and not cleared.
pub type Marks = BTreeMap<String, BTreeSet<String>>;

/// The marks `m` holds.
pub fn marks(m: &Manifest) -> Marks {
    let mut out = Marks::new();
    for (path, v) in m {
        // In the `conflicts/` folder its kind keeps the page's copies in.
        let id = path.strip_suffix(".md").and_then(|p| p.rsplit_once('/')).filter(|(dir, _)| *dir == "conflicts" || dir.ends_with("/conflicts")).map(|(_, id)| id);
        if let (Some(a), Some(_), Some(id)) = (&v.of, v.blob, id)
            && !a.cleared
        {
            out.entry(a.page.clone()).or_default().insert(id.to_string());
        }
    }
    out
}

/// The line a page marked by copy `id` starts with on each host's disk,
/// written by that host only (X142 7a, option a′): the page the head
/// holds never has it.
pub fn marker(kind: &FolderKind, page: &str, id: &str) -> String {
    format!("> **Changed on two hosts.** The other version is in `conflicts/{id}.md` in {}. Keep what you want from it here, then delete this line.", (kind.called)(page))
}

/// The id of the marker line `line` is, trailing spaces, tabs and a
/// carriage return aside.
fn marker_id(kind: &FolderKind, page: &str, line: &[u8]) -> Option<String> {
    let line = std::str::from_utf8(line).ok()?.trim_end_matches([' ', '\t', '\r']);
    let id = line.strip_prefix("> **Changed on two hosts.** The other version is in `conflicts/")?.get(..16)?;
    (crate::synced_folder::is_set_aside(&format!("conflicts/{id}.md")) && line == marker(kind, page, id)).then(|| id.to_string())
}

/// The copies set aside that `bytes`, page `page` of a folder of `kind`
/// as a host's disk has it, is marked by: the ids of its leading marker
/// lines, in order.
pub fn marked_by(kind: &FolderKind, page: &str, bytes: &[u8]) -> Vec<String> {
    leading_marks(kind, page, bytes).into_iter().map(|(id, _)| id).collect()
}

/// The leading marker lines of `bytes`: each one's id and where it ends.
fn leading_marks(kind: &FolderKind, page: &str, bytes: &[u8]) -> Vec<(String, usize)> {
    let mut out = vec![];
    let mut at = 0;
    while at < bytes.len() {
        let end = bytes[at..].iter().position(|b| *b == b'\n').map_or(bytes.len(), |i| at + i + 1);
        let line = bytes[at..end].strip_suffix(b"\n").unwrap_or(&bytes[at..end]);
        let Some(id) = marker_id(kind, page, line) else { break };
        out.push((id, end));
        at = end;
    }
    out
}

/// A page's bytes as the head holds it: the leading marker lines of the
/// marks in `strip` taken off. Gives too the marks whose line it starts
/// with.
fn unmark<'b>(kind: &FolderKind, page: &str, bytes: &'b [u8], strip: Option<&BTreeSet<String>>) -> (BTreeSet<String>, &'b [u8]) {
    let lines = leading_marks(kind, page, bytes);
    let on_disk = lines.iter().map(|(id, _)| id.clone()).collect();
    let cut = lines.iter().take_while(|(id, _)| strip.is_some_and(|s| s.contains(id))).last().map_or(0, |(_, end)| *end);
    (on_disk, &bytes[cut..])
}

/// `text` with the marker lines of `marks` before it, as many as fit in
/// [`crate::synced_store::MARK_ROOM`]; and the marks whose line it holds.
/// A mark left out is written once one before it is cleared.
fn with_marks(kind: &FolderKind, page: &str, marks: Option<&BTreeSet<String>>, text: &[u8]) -> (Vec<u8>, BTreeSet<String>) {
    let (mut out, mut written) = (Vec::new(), BTreeSet::new());
    for id in marks.into_iter().flatten() {
        let line = format!("{}\n", marker(kind, page, id));
        if (out.len() + line.len()) as u64 > crate::synced_store::MARK_ROOM {
            break;
        }
        out.extend_from_slice(line.as_bytes());
        written.insert(id.clone());
    }
    out.extend_from_slice(text);
    (out, written)
}

/// The member side before it [detects](crate::synced_folder::detect):
/// the folder's files in `place` as they are on disk, each read through
/// no link and kept in `store` without the marker lines of `marks`. A page
/// whose size, change time and inode are as `seen` holds them, its blob
/// still kept, is not read again; `seen` is then what this read saw.
/// Refused whole when a page is past 1 MiB or the pages pass
/// [`crate::synced_store::WIKI_CAP`]: the wiki is over size.
pub fn snapshot(store: &Store, place: &dyn FolderDisk, seen: &mut Seen, marks: &Marks) -> anyhow::Result<Disk> {
    let same = |path: &str, stat| seen.pages.get(path).is_some_and(|(s, b, _)| *s == stat && store.len(b).is_some());
    let files = place.files(&same)?;
    let (mut disk, mut now) = (Disk::new(), BTreeMap::new());
    for (path, (stat, bytes)) in files {
        let (blob, on_disk) = match bytes {
            Some(bytes) => {
                let (on_disk, clean) = unmark(store.kind(), &path, &bytes, marks.get(&path));
                if clean.len() as u64 > crate::synced_store::BLOB_CAP {
                    anyhow::bail!("a page of the wiki is past 1 MiB");
                }
                (store.put(clean)?, on_disk)
            }
            None => {
                let (_, blob, on_disk) = &seen.pages[&path];
                (*blob, on_disk.clone())
            }
        };
        // A mark's line on the disk is shown here, whoever wrote it (a
        // daemon that restarted wrote it before).
        if let Some(m) = marks.get(&path) {
            seen.shown.entry(path.clone()).or_default().extend(on_disk.intersection(m).cloned());
        }
        disk.insert(path.clone(), blob);
        now.insert(path, (stat, blob, on_disk));
    }
    seen.pages = now;
    Ok(disk)
}

/// The marks whose line this host showed and its disk lacks now: the
/// teammate deleted it, so each is cleared on top of what `mine` holds.
fn clears(kind: &FolderKind, seen: &mut Seen, mine: &Manifest, marks: &Marks, clock: &mut Log, now_ms: u64) -> Vec<(String, Version)> {
    let mut out = vec![];
    for (page, ids) in marks {
        let on_disk = seen.pages.get(page).map(|(_, _, d)| d.clone()).unwrap_or_default();
        let shown = seen.shown.entry(page.clone()).or_default();
        for id in ids.iter().filter(|id| shown.contains(*id) && !on_disk.contains(*id)) {
            let path = format!("{}conflicts/{id}.md", (kind.shape.aside_dir)(page));
            if let Some(had) = mine.get(&path) {
                let of = had.of.clone().map(|a| Aside { cleared: true, ..a });
                out.push((path, Version { stamp: clock.stamp_now(now_ms), blob: had.blob, base: Some(had.stamp.clone()), of }));
            }
        }
        shown.retain(|id| on_disk.contains(id));
    }
    out
}

/// The member side after it [took](crate::synced_folder::take) the head:
/// each page `taken` holds that `disk` (what [`snapshot`] read) lacks is
/// written from `store` to `place`, through no link; each page it deletes,
/// and each it [left out](crate::synced_folder::Taken::left_out), is
/// removed, so the next detect does not offer it again as new. A page
/// changed on disk since `disk` was read is left as it is, and
/// skipped where the head changes it: kept at the version the round read,
/// the next round offers the change on top of that, and it meets the
/// head's as two edits do, one set aside. Never recorded at the head's
/// version, which would make it an edit on top of the head's and lose that.
/// A page that cannot be written is skipped too. Gives the paths skipped,
/// for the round to keep at the version on disk (the log says only how many).
pub fn write_taken(store: &Store, place: &dyn FolderDisk, disk: &Disk, taken: &Taken, read: &Marks, seen: &mut Seen) -> anyhow::Result<BTreeSet<String>> {
    use sha2::{Digest, Sha256};
    // A host where no teammate has worked has no wiki folders: without
    // them its wiki is unavailable, however many pages it receives. A
    // folder that cannot be made leaves the pages' own writes to refuse.
    if let Err(e) = place.make_folders() {
        tracing::warn!("{e:#}");
    }
    // A page changed since the round read it keeps the change: it is the
    // next round's to offer.
    let as_read = |path: &str| {
        let now = place.bytes(path).map(|b| Blob(Sha256::digest(unmark(store.kind(), path, &b, read.get(path)).1).into()));
        now.as_ref() == disk.get(path)
    };
    // Each host writes the marks the head holds on its own disk (X142 7a).
    let want = crate::synced_transfer::marks(&taken.files);
    let lines_on_disk = |path: &str| seen.pages.get(path).map(|(_, _, d)| d.clone()).unwrap_or_default();
    // Each blob to write is checked before any page is written: a round
    // that cannot read one writes nothing, so its pages and its manifest
    // stay as they were and none is offered as this host's own edit next
    // round. Read again to write, so the whole wiki is never held at once.
    let blob = |b: &Blob| store.get(b).ok_or_else(|| anyhow::anyhow!("a page's blob is not kept"));
    // A page of a project this host does not know stays off its disk, and
    // what the disk has of one stays as it is (X142 10d).
    let known = |path: &str| place.knows(path);
    for (path, v) in taken.files.iter().filter(|(path, _)| known(path)) {
        if let Some(b) = v.blob.filter(|b| disk.get(path) != Some(b)) {
            blob(&b)?;
        }
    }
    // A page that cannot be written (a link planted at its path) is
    // skipped, and the round goes on.
    let mut skipped = BTreeSet::new();
    let mut shown = vec![];
    // What goes is removed first: on a disk that ignores letter case, a
    // file's new spelling cannot be written while its old one is there.
    for path in taken.left_out.iter().filter(|p| known(p) && !stays(store.kind(), taken, p) && as_read(p)) {
        if place.remove(path).is_err() {
            skipped.insert(path.clone());
        }
    }
    let (gone, files): (Vec<_>, Vec<_>) = taken.files.iter().filter(|(path, _)| known(path)).partition(|(_, v)| v.blob.is_none());
    for (path, v) in gone.into_iter().chain(files) {
        let lines = want.get(path);
        let done = match v.blob {
            Some(b) if disk.get(path) != Some(&b) && as_read(path) => blob(&b).and_then(|bytes| {
                let (page, written) = with_marks(store.kind(), path, lines, &bytes);
                place.put(path, &page).map(|()| Some(written))
            }),
            // The page as it was, its marks changed: its lines only.
            Some(_) if disk.contains_key(path) && lines_on_disk(path) != with_marks(store.kind(), path, lines, b"").1 && as_read(path) => {
                let now = place.bytes(path).ok_or_else(|| anyhow::anyhow!("a page of the wiki cannot be read"));
                now.and_then(|now| {
                    let text = &now[leading_marks(store.kind(), path, &now).last().map_or(0, |(_, end)| *end)..];
                    let (page, written) = with_marks(store.kind(), path, lines, text);
                    place.put(path, &page).map(|()| Some(written))
                })
            }
            None if disk.contains_key(path) && as_read(path) => place.remove(path).map(|()| None),
            // Changed since the round read it, where the head changes it.
            Some(b) if disk.get(path) != Some(&b) => Err(anyhow::anyhow!("changed since it was read")),
            None if disk.contains_key(path) => Err(anyhow::anyhow!("changed since it was read")),
            _ => Ok(None),
        };
        match done {
            Ok(Some(written)) => shown.push((path.clone(), written)),
            Ok(None) => {}
            Err(_) => {
                skipped.insert(path.clone());
            }
        }
    }
    seen.shown.extend(shown);
    Ok(skipped)
}

/// Whether file `path`, left out of `taken`, stays on this host's disk as
/// it is: a file of a teammate the head says was let go (X127), whatever
/// this host's own log says yet.
fn stays(kind: &FolderKind, taken: &Taken, path: &str) -> bool {
    (kind.teammate_of)(path).and_then(kind.gone_path).is_some_and(|gone| taken.files.contains_key(&gone))
}

/// Why a round stopped: a purge reaches a page that cannot be removed
/// (X142 11). In the error's chain, so the daemon can tell it from others.
/// Names the kind of folder that stops.
#[derive(Debug)]
pub struct PurgeStopped(String);

impl std::fmt::Display for PurgeStopped {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "a purge cannot remove a page, so this {} folder stops syncing until it can", self.0)
    }
}

/// Removes file `path` of the folder in `place` for a purge. One that
/// cannot be removed stops the round, so nothing of it is offered; the
/// error the daemon logs says so and names no page (X142 11).
fn remove_purged(place: &dyn FolderDisk, kind: &str, path: &str) -> anyhow::Result<()> {
    use anyhow::Context;
    place.remove(path).with_context(|| PurgeStopped(kind.into()))
}

/// The days' copies of the folder in `place`, held while a purge takes
/// pages out of them and out of the folder (X142 12): a copy made in
/// between would keep a page for good. None for a kind that keeps no days
/// ([`FolderKind::keeps_days`](crate::synced_store::FolderKind::keeps_days)):
/// it has no copy to take a file out of.
fn days_held(place: &dyn FolderDisk, kind: &str) -> anyhow::Result<Option<crate::team_memory::HeldDays>> {
    use anyhow::Context;
    if crate::synced_store::kind(kind).is_some_and(|k| !k.keeps_days) {
        return Ok(None);
    }
    let days = place.hold_days().with_context(|| PurgeStopped(kind.into()))?;
    days.map(Some).context("the wiki is being copied for its day, so a purge is carried out at the next round")
}

/// The member side of the purges this host missed while away (Kevin B1),
/// applied before it detects: each version of `mine` a purge removes is
/// dropped, never set aside, its page removed from the folder in `place`
/// and from what this host keeps beside it ([`FolderDisk::forget`]). Gives
/// the purges' hashes, all the log may say of them. A page of a project this
/// host does not know goes too, and so does the older version of one that
/// its disk still has (`behind`).
///
/// Each page leaves every day's copy of the wiki here too (X142 12): a host
/// that hears of a purge late, or could not remove the page for a while,
/// copied it each night meanwhile. `mine` names the pages until that is
/// done, so a purge stopped on the way is done again. The index is saved
/// without the pages that went by then all the same.
pub fn apply_purges(mine: &mut Manifest, behind: &mut Behind, folder: &Folder, place: &dyn FolderDisk) -> anyhow::Result<Vec<[u8; 32]>> {
    use anyhow::Context;
    let (kept, purged) = unpurged(mine.clone(), folder);
    let old = |(path, held): (&String, &Option<Version>)| {
        let covered = held.as_ref().is_some_and(|v| folder.purges.covering(folder.kind, folder.workspace, path, v).is_some());
        covered.then(|| path.clone())
    };
    let gone: BTreeSet<String> = mine.keys().filter(|p| !kept.contains_key(*p)).cloned().chain(behind.iter().filter_map(old)).collect();
    let mut went = Vec::new();
    let mut remove = || -> anyhow::Result<()> {
        if gone.is_empty() {
            return Ok(());
        }
        let days = days_held(place, folder.kind);
        for path in &gone {
            remove_purged(place, folder.kind, path)?;
            went.push(path.clone());
        }
        // The wiki is rid of them whatever the days do.
        let Some(days) = days? else { return Ok(()) };
        gone.iter().try_for_each(|path| days.remove(path)).with_context(|| PurgeStopped(folder.kind.into()))
    };
    let removed = remove();
    let saved = if went.is_empty() { Ok(()) } else { place.forget(&went) };
    removed?;
    for path in &gone {
        // The disk has none of it now; the manifest may hold a later one.
        match kept.contains_key(path) {
            true => behind.insert(path.clone(), None),
            false => behind.remove(path),
        };
    }
    saved?;
    *mine = kept;
    Ok(purged)
}

/// A synced folder on a member host (X142 6c): its store, and where its
/// files are on this host.
pub struct Member<'a> {
    pub store: &'a mut Store,
    pub place: &'a dyn FolderDisk,
    /// What its last round read, kept between rounds.
    pub seen: &'a mut Seen,
}

/// A round's first half, what the member sends: the disk as it read it,
/// the manifest it offers, that manifest as a bundle with the blobs of
/// the pages changed since its last round, and every blob it holds for
/// the head, for the fetch to leave out.
#[derive(Debug, Clone)]
pub struct Offer {
    pub disk: Disk,
    pub sent: Manifest,
    pub bundle: Vec<u8>,
    pub have: BTreeSet<Blob>,
    /// The purges this host missed and applied first, by hash (Kevin B1).
    pub purged: Vec<[u8; 32]>,
    /// The marks whose lines the read took off its pages.
    pub marks: Marks,
    /// The files it may not offer now, held as its last round left them
    /// (X127): what its disk has of them is kept aside before the head's
    /// version is written over it.
    pub held_back: BTreeSet<String>,
}

/// The purges in `folder` applied to a host's own pages before it detects
/// what changed: to the versions `mine` and its record name
/// ([`apply_purges`]), and, when the purges changed or a project is new to
/// it, to the files neither names (X142 10d). Gives the purges' hashes.
fn purge_pages(m: &mut Member, mine: &mut Manifest, folder: &Folder) -> anyhow::Result<Vec<[u8; 32]>> {
    let mut purged = apply_purges(mine, &mut m.seen.behind, folder, m.place)?;
    let new_project = m.place.keys().iter().any(|p| m.seen.projects.as_ref().is_none_or(|had| !had.contains(p)));
    if m.seen.purged != *folder.purges || new_project {
        let behind = &m.seen.behind;
        // A record of none says no version of what is there, if anything.
        let named = |path: &str| behind.get(path).map_or_else(|| mine.contains_key(path), Option::is_some);
        purged.extend(purge_unnamed(m, folder, &named)?);
    }
    Ok(purged)
}

/// Removes each file in the wiki that no version is known of, as `named`
/// says, and that a purge in `folder` reaches by when it changed (X142
/// 10d): such as a page of a project this host does not know, left by a
/// resync. Offered as new once the project is known, it would come back to
/// every host. It leaves every day's copy first (X142 12), as only the file
/// says that the page was here. Stopped on the way, the index is saved
/// without the files that went all the same. Gives the purges' hashes.
fn purge_unnamed(m: &Member, folder: &Folder, named: &dyn Fn(&str) -> bool) -> anyhow::Result<Vec<[u8; 32]>> {
    use anyhow::Context;
    if folder.purges.is_empty() {
        return Ok(Vec::new());
    }
    let (mut purged, mut went, mut days) = (Vec::new(), Vec::new(), None);
    let place = m.place;
    let mut remove = |path: String| -> anyhow::Result<()> {
        if named(&path) {
            return Ok(());
        }
        let reached = || folder.purges.reaches_file(folder.kind, folder.workspace, &path, place.changed_ms(&path)?);
        if reached().is_none() {
            return Ok(());
        }
        if days.is_none() {
            days = Some(days_held(place, folder.kind)?);
        }
        days.iter().flatten().try_for_each(|d| d.remove(&path)).with_context(|| PurgeStopped(folder.kind.into()))?;
        // Asked just before it is removed: one saved meanwhile stays.
        let Some(hash) = reached() else { return Ok(()) };
        remove_purged(place, folder.kind, &path)?;
        went.push(path);
        purged.push(hash);
        Ok(())
    };
    let removed = place.by_shape()?.into_iter().try_for_each(&mut remove);
    let saved = if went.is_empty() { Ok(()) } else { place.forget(&went) };
    removed?;
    saved?;
    if !purged.is_empty() {
        tracing::info!(removed = purged.len(), "a purge took files of no known version from the wiki");
    }
    Ok(purged)
}

/// A member's manifest as its store kept it, loaded when its daemon
/// starts. Purged versions are kept in it: its next round's
/// [`offer_round`] finds them there and removes their pages from its disk,
/// wiki index and store. Dropped here, their pages would stay on disk and
/// be offered as new.
///
/// Gives it with what the host has seen so far: the pages it does not
/// write.
pub fn load_mine(store: &Store, clock: &mut Log, now_ms: u64) -> anyhow::Result<(Manifest, Seen)> {
    let head = store.load(clock, now_ms, &Purges::default())?;
    // A head that names no projects is from this host's time as the central
    // host, and may name changes its disk does not have yet. What the disk
    // has is in its own record.
    let own = Some(store.load_own()).filter(|own| head.projects.is_none() && own.projects.is_some());
    let mine = own.unwrap_or(head);
    Ok((mine.files.clone(), Seen::starting(mine)))
}

/// A member's round, first half (X142 6c): the purges it missed applied
/// first, so nothing of them is offered; then its pages read and what
/// changed since `mine`, its manifest after the last round, detected. Only
/// the blobs of versions `mine` lacks travel: the central host took the
/// others already.
/// `every_blob` bundles the blob of every page offered, not only of those
/// changed since the last round: for a central host that lost what it
/// took (refused the last offer as missing a blob).
pub fn offer_round(m: &mut Member, mine: &mut Manifest, folder: &Folder, clock: &mut Log, now_ms: u64, every_blob: bool) -> anyhow::Result<Offer> {
    let purged = purge_member(m, mine, folder)?;
    let (disk, sent, bundle, marks, held_back) = offered(m, mine, folder, clock, now_ms, every_blob)?;
    // A text the disk does not have is asked for when the store lost it.
    let lost = |path: &str, b: &Blob| m.place.knows(path) && disk.get(path) != Some(b) && m.store.get(b).is_none();
    let have = held(sent.iter().filter_map(|(path, v)| v.blob.filter(|b| !lost(path, b))).collect(), &m.seen.left_out, crate::synced_folder::MAX_FILES);
    Ok(Offer { bundle, disk, sent, have, purged, marks, held_back })
}

/// The blobs a member tells its central host it needs none of: those it
/// sent, then those a purge left out, up to `most`, past which it refuses
/// the fetch. One not named is sent again, and left out again.
fn held(mut sent: BTreeSet<Blob>, left_out: &BTreeSet<Blob>, most: usize) -> BTreeSet<Blob> {
    let room = most.saturating_sub(sent.len());
    let more: Vec<Blob> = left_out.difference(&sent).take(room).copied().collect();
    sent.extend(more);
    sent
}

/// The purges in `folder` applied to a member's pages, then to its store,
/// its record and nights with it. Gives the purges' hashes.
fn purge_member(m: &mut Member, mine: &mut Manifest, folder: &Folder) -> anyhow::Result<Vec<[u8; 32]>> {
    // The pages first, then the store: until the pages are gone the store
    // still names them, so a round that stops on the way, its daemon
    // started again or not, does it again. Cleaned before anything is sent
    // or taken: no blob of the round is in flight, and a folder's rounds
    // and sweeps take turns. Whenever the purges changed too: a night may
    // hold a version the manifest no longer names.
    let due = m.seen.purged != *folder.purges || unpurged(mine.clone(), folder).0.len() != mine.len();
    if due {
        // Not done until the store is clean too, though `mine` no longer
        // names what is to purge once its pages are gone.
        m.seen.purged = Purges::default();
    }
    let purged = purge_pages(m, mine, folder)?;
    if due {
        m.store.purge(&mut m.seen.record(mine), folder.purges, &BTreeSet::new())?;
        m.seen.purged = folder.purges.clone();
    }
    Ok(purged)
}

/// Whose record [`purge_alone`] goes by.
pub enum Alone<'a> {
    /// A member's manifest.
    Member(&'a mut Manifest),
    /// What the central host last wrote to or read from its own disk. The
    /// caller applied the purges to its head and store.
    Central(&'a mut Manifest),
    /// A member whose head cannot be read: no version is known, so each
    /// file goes by when it changed. Its head is left as it is, so it
    /// still takes the central host's tree later.
    Unread,
}

/// The purges in `folder` carried out by a host on its own, while the
/// folder is not synced (X142 12): its pages, in the wiki and in its days,
/// then its store, in a round's order, and what is left recorded, so a page
/// made again later stays. Nothing is read to be sent, sent or taken. Once
/// for each change of the purges and at the daemon's start; one that stops
/// is done again. Gives whether it took a page.
pub fn purge_alone(m: &mut Member, of: Alone, folder: &Folder) -> anyhow::Result<bool> {
    if m.seen.purged == *folder.purges {
        return Ok(false);
    }
    let purged = match of {
        Alone::Member(mine) => purge_member(m, mine, folder)?,
        Alone::Central(own) => {
            let purged = purge_pages(m, own, folder)?;
            m.store.save_own(&m.seen.record(own))?;
            purged
        }
        Alone::Unread => {
            let purged = purge_unnamed(m, folder, &|_| false)?;
            // Only the head says which page a copy set aside is of. They
            // are the central host's again with its tree.
            tracing::warn!(workspace = %folder.workspace, "a purge went by when each file of a wiki changed, as its head cannot be read: a copy set aside of a purged page may still be there");
            // No head or night says which text is of which page; the
            // central host sends each again with its tree.
            m.store.sweep(&Head::default(), &BTreeSet::new())?;
            purged
        }
    };
    m.seen.purged = folder.purges.clone();
    Ok(!purged.is_empty())
}

/// The pages read, what changed since `mine` detected, and the bundle of
/// that manifest with the blobs of the changed versions only; the marks
/// whose lines the read took off its pages; and the files it held back,
/// as it may not offer them now.
///
/// A page of a project this host does not know is offered as `mine` holds
/// it: the disk was not read for it, so nothing is detected there, neither
/// a delete of the page nor of its marker line (X142 10d). One whose
/// project it did not know at its last round starts from the version its
/// disk has, and is never read as deleted: a page not there may be one it
/// never wrote, whatever the record says or lacks.
///
/// A file this host may not offer now (X127: a teammate's whose home is
/// another host, the history on a member) is held as `mine` has it, so
/// nothing of its disk is offered and the head's version is written over
/// it.
#[allow(clippy::type_complexity)]
fn offered(m: &mut Member, mine: &Manifest, folder: &Folder, clock: &mut Log, now_ms: u64, every_blob: bool) -> anyhow::Result<(Disk, Manifest, Vec<u8>, Marks, BTreeSet<String>)> {
    use anyhow::Context;
    let kind = m.store.kind();
    let known = |path: &str| m.place.knows(path);
    let mut read = marks(mine);
    read.retain(|page, _| known(page));
    for path in m.seen.behind.keys().filter(|path| known(path)) {
        // The lines of its marks then, cleared since or not.
        let lines = m.place.bytes(path).map(|b| leading_marks(m.store.kind(), path, &b)).unwrap_or_default();
        if !lines.is_empty() {
            read.entry(path.clone()).or_default().extend(lines.into_iter().map(|(id, _)| id));
        }
    }
    let disk = snapshot(m.store, m.place, m.seen, &read)?;
    let mut mine = mine.clone();
    let new_here = |path: &str| (kind.key_of)(path).is_some_and(|p| known(path) && m.seen.projects.as_ref().is_none_or(|had| !had.contains(p)));
    let back: BTreeSet<String> = mine.keys().chain(m.seen.behind.keys()).filter(|path| known(path) && (m.seen.behind.contains_key(*path) || new_here(path))).cloned().collect();
    let text = |b: &Blob| m.store.len(b) != Some(0);
    for path in back {
        let there = disk.get(&path);
        // Written before a stop, the record not yet: the manifest's page.
        if there.is_some() && there == mine.get(&path).and_then(|v| v.blob.as_ref()) {
            continue;
        }
        let held = match m.seen.behind.get(&path) {
            Some(held) => held.clone(),
            // No record at all: what the disk has is of no version known.
            None => mine.get(&path).filter(|_| m.seen.projects.is_some()).cloned(),
        };
        // An empty file where a text waits to be written is no edit, but the
        // one a chat's start makes.
        let edited = |v: &Version| there.is_some_and(text) || there.is_some() && (new_here(&path) || !v.blob.as_ref().is_some_and(text));
        match held.filter(edited) {
            Some(v) => mine.insert(path, v),
            None => mine.remove(&path),
        };
    }
    let mine = &mine;
    let mut as_held = disk.clone();
    as_held.extend(mine.iter().filter(|(path, _)| !known(path)).filter_map(|(path, v)| Some((path.clone(), v.blob?))));
    let held_back: BTreeSet<String> = disk.keys().chain(mine.keys()).filter(|path| known(path) && !folder.authors.offers(kind, path)).cloned().collect();
    for path in &held_back {
        match mine.get(path).and_then(|v| v.blob) {
            Some(b) => as_held.insert(path.clone(), b),
            None => as_held.remove(path),
        };
    }
    // A wiki folder with none of the pages recorded of it is gone, not
    // emptied page by page (X142 6c): each is held as recorded, so none is
    // offered as deleted, no mark counts as cleared, and the head's version
    // is written there again. A page new to the folder is offered. Empty
    // pages do not say whether it is gone, but are held with the others.
    let recorded: Disk = mine.iter().filter(|(path, _)| known(path)).filter_map(|(path, v)| Some((path.clone(), v.blob?))).collect();
    let gone = kind.name == "wiki" && recorded.values().any(text) && !recorded.keys().any(|path| disk.get(path).is_some_and(text));
    as_held.extend(recorded.into_iter().filter(|_| gone));
    let mut sent = crate::synced_folder::detect(clock, now_ms, mine, &as_held);
    // Nor does a page not written there yet clear its marks.
    let mut unmarked = read.clone();
    unmarked.retain(|page, _| !gone && mine.contains_key(page));
    sent.extend(clears(kind, m.seen, mine, &unmarked, clock, now_ms));
    let checked = crate::synced_folder::check_shaped(sent.clone(), &kind.shape, folder.is_file).map_err(|e| anyhow::anyhow!("the wiki cannot be offered: {e:?}"))?;
    let mut blobs = BTreeMap::new();
    for v in sent.iter().filter(|(path, v)| every_blob || mine.get(*path) != Some(*v)).map(|(_, v)| v) {
        if let Some(b) = v.blob {
            blobs.insert(b, m.store.get(&b).context("a page's blob is not kept")?);
        }
    }
    Ok((disk, sent, encode_bundle(&checked, &blobs), read, held_back))
}

/// Before the head is written over this host's disk (X127): each file it
/// held back whose text on disk the round did not send, and which the
/// head now changes or removes, is kept aside by the folder's disk first.
/// An old home's edits it did not send before the move are never lost.
fn keep_unsent(place: &dyn FolderDisk, disk: &Disk, sent: &Manifest, taken: &Taken, held_back: &BTreeSet<String>) -> anyhow::Result<()> {
    for path in held_back {
        let Some(there) = disk.get(path) else { continue };
        if sent.get(path).and_then(|v| v.blob) == Some(*there) {
            continue;
        }
        let touched = match taken.files.get(path) {
            Some(v) => v.blob != Some(*there),
            None => taken.left_out.contains(path),
        };
        if let Some(bytes) = place.bytes(path).filter(|_| touched) {
            place.keep_unsent(path, &bytes)?;
        }
    }
    Ok(())
}

/// A member's round, second half (X142 6c): the head the central host
/// sent (`fetched`, a bundle), checked by the folder's rule and each blob
/// against its id, its blobs kept, then taken over what `offer` sent and
/// written out, without what the purges in `folder` remove. Gives the member's manifest now, kept as its head, and how
/// many pages could not be written.
pub fn take_round(m: &mut Member, offer: &Offer, fetched: &[u8], folder: &Folder, clock: &mut Log, now_ms: u64) -> anyhow::Result<(Manifest, usize)> {
    let head = checked_head(m, fetched, folder)?;
    let taken = crate::synced_folder::take(clock, now_ms, &offer.sent, &offer.sent, &head);
    keep_unsent(m.place, &offer.disk, &offer.sent, &taken, &offer.held_back)?;
    write_round(m, &offer.disk, &offer.sent, taken, &offer.marks, now_ms)
}

/// A member whose head cannot be read (it needs a resync) takes the
/// central host's head `fetched` as its tree, offering nothing: each page
/// the head holds is written, and each page on its disk the head lacks is
/// removed. Gives its manifest now, how many pages could not be written,
/// and whether a purge in `folder` took a page, which is then kept nowhere:
/// the index changed.
pub fn adopt_round(m: &mut Member, fetched: &[u8], folder: &Folder, clock: &mut Log, now_ms: u64, leftovers: &dyn Fn() -> std::io::Result<std::path::PathBuf>) -> anyhow::Result<(Manifest, usize, bool)> {
    let head = checked_head(m, fetched, folder)?;
    for v in head.values() {
        clock.witness(now_ms, &v.stamp);
    }
    // The version of no file here is known: what a purge reaches goes, but
    // for the pages the head has and this host writes over below.
    let written = |path: &str| head.contains_key(path) && m.place.knows(path);
    let purged = !purge_unnamed(m, folder, &written)?.is_empty();
    let disk = snapshot(m.store, m.place, m.seen, &Marks::new())?;
    let left_out: Vec<String> = disk.keys().filter(|p| !head.contains_key(*p)).cloned().collect();
    // Each page the head lacks is copied to the folder `leftovers` makes
    // before it leaves the wiki, as a copy's leftovers are (X60): a lost
    // head never costs a page. None is removed unless all were copied.
    // But a copy set aside: nothing says which page it is of, so whether a
    // purge reaches it.
    let kept: Vec<&String> = left_out.iter().filter(|p| !crate::synced_folder::is_set_aside_in(&m.store.kind().shape, p)).collect();
    if !kept.is_empty() {
        let folder = leftovers()?;
        crate::paths::ensure_private_dir(&folder)?;
        for path in kept {
            let Some(bytes) = m.place.bytes(path) else { continue };
            let to = folder.join(path);
            let mut dir = folder.clone();
            for part in std::path::Path::new(path).parent().into_iter().flat_map(|p| p.components()) {
                dir.push(part);
                crate::paths::ensure_private_dir(&dir)?;
            }
            crate::paths::write_whole(&to, &bytes, 0o600)?;
        }
    }
    let (mine, skipped) = write_round(m, &disk, &Manifest::new(), crate::synced_folder::Taken { files: head, left_out }, &Marks::new(), now_ms)?;
    Ok((mine, skipped, purged))
}

/// The central host's head as `fetched` brought it: checked by the
/// folder's rule, each version by who may have written it (X127), and
/// each blob against its id, its blobs kept. A version a purge in `folder`
/// removes is left out, its blob never kept: a central host new to the
/// account may not know the purge (X89).
fn checked_head(m: &mut Member, fetched: &[u8], folder: &Folder) -> anyhow::Result<Manifest> {
    let kind = m.store.kind();
    let refused = |e: Refused| anyhow::anyhow!("the central host's head was refused: {e:?}");
    let bundle = decode_bundle(fetched).map_err(refused)?;
    let head = crate::synced_folder::check_shaped(bundle.manifest, &kind.shape, folder.is_file).map_err(refused)?;
    // The central host's own versions, its merges and copies set aside
    // included, and each other one by a host that may write its path.
    if !head.files().iter().all(|(path, v)| folder.authors.may_hold(kind, path, crate::account::log_owner(&v.stamp.member))) {
        return Err(refused(Refused::NotAllowed));
    }
    crate::synced_folder::check_bundle(&head, &bundle.blobs).map_err(refused)?;
    let (kept, _) = unpurged(head.files().clone(), folder);
    let named: BTreeSet<Blob> = kept.values().filter_map(|v| v.blob).collect();
    for (_, bytes) in bundle.blobs.iter().filter(|(b, _)| named.contains(*b)) {
        m.store.put(bytes)?;
    }
    // A text left out before that a page has again now comes with the next.
    m.seen.left_out = head.files().values().filter_map(|v| v.blob).filter(|b| !named.contains(b)).collect();
    if named.iter().any(|b| m.store.len(b).is_none()) {
        anyhow::bail!("the central host's head names a page this host does not hold");
    }
    Ok(kept)
}

/// Whether `disk` has nothing of page `path`: no file, or an empty one where
/// `base` holds a text, as a chat's start makes.
fn lacks(store: &Store, disk: &Disk, base: &Manifest, path: &str) -> bool {
    let had = base.get(path).and_then(|v| v.blob);
    disk.get(path).is_none_or(|b| store.len(b) == Some(0) && had.is_some_and(|had| had != *b))
}

/// What a host records before it writes `taken` out, when `disk` lacks a
/// page `base` holds, as in a wiki folder that is gone (X142 6c): each page
/// to be written, as one its disk may not have yet (`behind`), with the
/// version the disk had. Stopped on the way, its next round offers none of
/// them as deleted, nor one it did write as its own edit, and an edit made
/// there meanwhile is one of the version the disk had. None when no such page
/// is to be written.
fn before_written(m: &Member, disk: &Disk, base: &Manifest, taken: &Taken) -> Option<Head> {
    let lacks = |path: &str| m.place.knows(path) && lacks(m.store, disk, base, path);
    let to_write = taken.files.iter().filter(|(path, v)| v.blob.is_some() && lacks(path)).map(|(path, v)| (path.clone(), v.clone()));
    to_write.clone().find(|(path, _)| base.get(path).is_some_and(|v| v.blob.is_some()))?;
    let mut files = base.clone();
    files.retain(|path, _| !lacks(path));
    files.extend(to_write.clone());
    let mut record = m.seen.record(&files);
    record.projects = Some(m.place.keys().iter().cloned().collect());
    record.behind.extend(to_write.map(|(path, _)| (path.clone(), base.get(&path).filter(|v| v.blob.is_some()).cloned())));
    Some(record)
}

/// Writes `taken` out over `disk` and keeps it as the member's head. Once
/// the pages are written the manifest is the member's, though its head
/// waits to be saved: a save that fails is logged and tried again, never
/// leaves the pages to be detected as this host's edits.
fn write_round(m: &mut Member, disk: &Disk, base: &Manifest, taken: crate::synced_folder::Taken, read: &Marks, now_ms: u64) -> anyhow::Result<(Manifest, usize)> {
    if let Some(record) = before_written(m, disk, base, &taken) {
        m.store.keep_head(&record)?;
    }
    let (files, skipped) = write_out(m, disk, base, taken, read)?;
    if let Err(e) = m.store.save_head(&m.seen.record(&files), now_ms) {
        tracing::warn!("a synced folder's head cannot be saved yet: {e:#}");
    }
    Ok((files, skipped))
}

/// Writes `taken` out over `disk`: gives the manifest of what the disk
/// holds now and how many pages could not be written.
fn write_out(m: &mut Member, disk: &Disk, base: &Manifest, mut taken: crate::synced_folder::Taken, read: &Marks) -> anyhow::Result<(Manifest, usize)> {
    // A blob that does not read stops the round before any page is
    // written. The next round reads every page again, not only those
    // whose stat moved, so a damaged blob of a page this host holds is
    // put whole again.
    let skipped = write_taken(m.store, m.place, disk, &taken, read, m.seen).inspect_err(|_| m.seen.clear())?;
    // A page not written stays at the version its disk holds (`base`, what
    // the round offered), so the next round writes the head's version
    // again rather than offer the old text as this host's edit.
    for path in &skipped {
        match base.get(path) {
            Some(v) => taken.files.insert(path.clone(), v.clone()),
            None => taken.files.remove(path),
        };
    }
    // Nor are its marks cleared here yet: its disk still has their lines,
    // which would read as its text (X142 7a).
    let marks = base.iter().filter(|(_, v)| v.of.as_ref().is_some_and(|a| skipped.contains(&a.page)));
    taken.files.extend(marks.map(|(path, v)| (path.clone(), v.clone())));
    // A let-go teammate's file kept on disk stays at the version it holds,
    // so it is not offered again as new.
    let kept: Vec<String> = taken.left_out.iter().filter(|p| stays(m.store.kind(), &taken, p)).cloned().collect();
    for path in kept {
        if let Some(v) = base.get(&path) {
            taken.files.insert(path, v.clone());
        }
    }
    // What the disk has of a page this host does not write is what it had
    // when the page first went on without it (X142 10d).
    // Not of a file it keeps to itself for good: that one is never known.
    let known = |path: &str| m.place.knows(path);
    let waits = |path: &str| !known(path) && !m.place.kept_back(path);
    let behind = &mut m.seen.behind;
    for path in base.keys().chain(taken.files.keys()).filter(|path| waits(path)) {
        if base.get(path) != taken.files.get(path) && !behind.contains_key(path) {
            behind.insert(path.clone(), base.get(path).filter(|v| v.blob.is_some()).cloned());
        }
    }
    behind.retain(|path, held| waits(path) && (held.is_some() || taken.files.contains_key(path)));
    // A page of a folder that was gone, not written this time: its disk has
    // none, so it is no delete, and an edit there is one of that version.
    let absent = base.iter().filter(|(path, v)| v.blob.is_some() && skipped.contains(*path) && known(path) && lacks(m.store, disk, base, path));
    behind.extend(absent.map(|(path, v)| (path.clone(), Some(v.clone()))));
    m.seen.projects = Some(m.place.keys().iter().cloned().collect());
    Ok((taken.files, skipped.len()))
}

/// What the central host's round of its own wiki did.
#[derive(Debug, Default, PartialEq)]
pub struct OwnRound {
    /// What taking its own changes into the head did.
    pub received: Received,
    /// Pages it could not write (a count, never a path).
    pub skipped: usize,
    /// Whether purges were applied to its own pages, so the index changed.
    pub purged: bool,
}

/// The central host's round of its own wiki (X142 6c-central), its
/// teammates' pages in `m.place`: a member's round with no link. `own` is
/// what it last wrote to or read from its own disk, kept apart from the
/// `head` it holds for every member, so a member's page it wrote out is
/// not detected as its edit. What changed is taken into `head` as `me`'s
/// offer, by the same rule as a member's; the head is then kept on the
/// store's disk, before it is written out and before `own` is kept, so
/// `own` never names a version the head on the disk lacks. The caller
/// applied the account's purges to `head` and the store already; they
/// are applied to its own pages here. `own` is kept in the store's own
/// record.
pub fn own_round(m: &mut Member, own: &mut Manifest, head: &mut Head, folder: &Folder, me: &str, clock: &mut Log, now_ms: u64) -> anyhow::Result<OwnRound> {
    let due = m.seen.purged != *folder.purges;
    let purged = purge_pages(m, own, folder)?;
    if due {
        // Kept before the purges count as done: what follows may fail, and
        // a record that still names a purged page would take one made again
        // later for it.
        m.store.save_own(&m.seen.record(own))?;
        m.seen.purged = folder.purges.clone();
    }
    let (disk, sent, bundle, read, held_back) = offered(m, own, folder, clock, now_ms, false)?;
    let kind = m.store.kind().name;
    let before = head.clone();
    // A version the last round left here that the head moved on from is old
    // news, not another host's change, though a head from this host's time
    // as a member does not say so (X142). Only one a later version stands
    // on, or a copy set aside keeps: a head read from a night may lack a
    // version, whose text would be lost. The same of one the disk had before
    // its pages were to be written again (`behind`). Never of an edit made
    // since: a Mac whose clock is ahead gives a base later than that.
    let had = m.seen.behind.iter().filter_map(|(path, v)| Some((path, v.as_ref()?)));
    let moved_on = |path: &String, v: &Version| {
        let set_aside = || before.files.values().any(|c| c.of.as_ref().is_some_and(|a| a.lost == v.stamp));
        before.files.get(path).is_some_and(|h| h != v && (h.base.as_ref() >= Some(&v.stamp) || set_aside()))
    };
    head.seen.extend(own.iter().chain(had).filter(|(path, v)| moved_on(path, v)).map(|(_, v)| v.stamp.clone()));
    let received = receive(m.store, head, folder, me, &bundle, clock, now_ms).map_err(|e| anyhow::anyhow!("the central host's own {kind} folder was refused: {e:?}"))?;
    // On the disk before anything is written out or kept from it: a head
    // that cannot be written takes nothing. One unchanged is there already.
    if *head != before
        && let Err(e) = m.store.keep_head(head)
    {
        *head = before;
        return Err(e);
    }
    let taken = crate::synced_folder::take(clock, now_ms, &sent, &sent, &head.files);
    keep_unsent(m.place, &disk, &sent, &taken, &held_back)?;
    if let Some(record) = before_written(m, &disk, &sent, &taken) {
        m.store.save_own(&record)?;
    }
    let (files, skipped) = write_out(m, &disk, &sent, taken, &read)?;
    *own = files;
    if let Err(e) = m.store.save_own(&m.seen.record(own)) {
        tracing::warn!("the central host's record of its own wiki cannot be saved yet: {e:#}");
    }
    Ok(OwnRound { received, skipped, purged: !purged.is_empty() })
}

/// What was dropped from offers and already logged, by host: each path
/// and purge once while the daemon runs (Kevin a112, C1), not on every
/// round a host offers it again.
#[derive(Debug, Default)]
pub struct DropLog(BTreeSet<(String, String)>);

impl DropLog {
    /// The lines to log for `got`, an offer from `from`, not logged yet.
    pub fn lines(&mut self, kind: &str, workspace: &str, from: &str, got: &Received) -> Vec<String> {
        let mut out = Vec::new();
        let mut once = |what: String, line: String| {
            if self.0.insert((from.to_string(), format!("{kind}\0{workspace}\0{what}"))) {
                out.push(line);
            }
        };
        for (path, s) in &got.merged.dropped {
            let line = format!("{kind} of {workspace}: dropped {path} from {from}, stamped {}.{} by {}, older than the 30 days kept", s.ms, s.n, s.member);
            once(format!("path {path}"), line);
        }
        for hash in &got.purged {
            let hex: String = hash.iter().map(|b| format!("{b:02x}")).collect();
            once(format!("purge {hex}"), format!("{kind} of {workspace}: dropped a purged file ({hex}) from {from}"));
        }
        out
    }
}

/// `m` without the versions a purge in `folder` removes, and the hash of
/// each purge that removed one, once. Applied before anything is taken,
/// on either side: what it drops is never set aside.
pub fn unpurged(mut m: Manifest, folder: &Folder) -> (Manifest, Vec<[u8; 32]>) {
    let mut purged = Vec::new();
    m.retain(|path, v| match folder.purges.covering(folder.kind, folder.workspace, path, v) {
        Some(hash) => {
            if !purged.contains(&hash) {
                purged.push(hash);
            }
            false
        }
        None => true,
    });
    (m, purged)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::synced_disk::WikiDisk;
    use crate::synced_folder::{Purge, Version, check};
    /// 1 MiB, the spec's cap on a page.
    const MIB: u64 = 1_048_576;
    use moonlet_proto::types::Stamp;

    const T0: u64 = 1_794_823_200_000;

    fn stamp(ms: u64, n: u32, member: &str) -> Stamp {
        Stamp { ms, n, member: member.into() }
    }

    fn page(stamp: Stamp, blob: Option<Blob>) -> Version {
        Version { stamp, blob, base: None, of: None }
    }

    fn sha(bytes: &[u8]) -> Blob {
        use sha2::{Digest, Sha256};
        Blob(Sha256::digest(bytes).into())
    }

    /// A central host `central` of an account with member `lap`.
    struct Central {
        _team: tempfile::TempDir,
        store: Store,
        head: Head,
        clock: Log,
        members: BTreeSet<String>,
        purges: Purges,
        live_cap: u64,
        store_cap: u64,
        own: Manifest,
        own_seen: Seen,
        /// The projects this host knows.
        projects: Vec<String>,
        /// Where its rounds are cut short.
        cut: Option<Cut>,
    }

    /// How a round is cut short once it has written so many pages: there is
    /// no room on the disk for more, or the daemon stops there. Or a chat
    /// starts there just before the first, which makes an empty index.
    #[derive(Debug, Clone, Copy)]
    enum Cut {
        NoRoom(usize),
        Stop(usize),
        ChatStarts,
    }

    /// The wiki on a disk where a round is cut short.
    struct CutShort<'a> {
        disk: WikiDisk<'a>,
        cut: Option<Cut>,
        written: std::cell::Cell<usize>,
    }

    impl CutShort<'_> {
        fn new(disk: WikiDisk<'_>, cut: Option<Cut>) -> CutShort<'_> {
            CutShort { disk, cut, written: Default::default() }
        }
    }

    impl FolderDisk for CutShort<'_> {
        fn put(&self, path: &str, bytes: &[u8]) -> anyhow::Result<()> {
            match self.cut {
                Some(Cut::NoRoom(after)) if self.written.get() >= after => anyhow::bail!("no space left on device"),
                // Unwinds as a stop ends the round: nothing after it runs.
                Some(Cut::Stop(after)) if self.written.get() >= after => std::panic::resume_unwind(Box::new("stopped")),
                _ => {}
            }
            self.written.set(self.written.get() + 1);
            self.disk.put(path, bytes)
        }

        fn keys(&self) -> &[String] {
            self.disk.keys()
        }
        fn knows(&self, path: &str) -> bool {
            self.disk.knows(path)
        }
        #[allow(clippy::type_complexity)]
        fn files(&self, same: &dyn Fn(&str, crate::team_memory::PageStat) -> bool) -> anyhow::Result<BTreeMap<String, (crate::team_memory::PageStat, Option<Vec<u8>>)>> {
            self.disk.files(same)
        }
        fn bytes(&self, path: &str) -> Option<Vec<u8>> {
            self.disk.bytes(path)
        }
        fn make_folders(&self) -> anyhow::Result<()> {
            self.disk.make_folders()?;
            if let Some(Cut::ChatStarts) = self.cut {
                std::fs::write(self.disk.shared.join("wiki/index.md"), "")?;
            }
            Ok(())
        }
        fn remove(&self, path: &str) -> anyhow::Result<()> {
            self.disk.remove(path)
        }
        fn by_shape(&self) -> anyhow::Result<Vec<String>> {
            self.disk.by_shape()
        }
        fn changed_ms(&self, path: &str) -> Option<u64> {
            self.disk.changed_ms(path)
        }
        fn hold_days(&self) -> anyhow::Result<Option<crate::team_memory::HeldDays>> {
            self.disk.hold_days()
        }
        fn forget(&self, gone: &[String]) -> anyhow::Result<()> {
            self.disk.forget(gone)
        }
    }

    /// The folder a member takes the central host's tree for.
    fn adopting<'a>(members: &'a BTreeSet<String>, purges: &'a Purges) -> Folder<'a> {
        Folder { kind: "wiki", workspace: "ws-1", is_file: WIKI_RULE, members, purges, live_cap: 0, store_cap: 0, authors: &crate::synced_store::NO_AUTHORS }
    }

    /// The wiki's rule for a path, as the daemon gives it to a round.
    const WIKI_RULE: &dyn Fn(&str) -> bool = &crate::team_memory::is_synced_wiki_path;

    impl Central {
        fn new() -> Central {
            let team = tempfile::tempdir().unwrap();
            std::fs::create_dir_all(team.path().join(".shared/ws-1/wiki/team")).unwrap();
            std::fs::create_dir_all(team.path().join(".shared/ws-1/wiki/projects")).unwrap();
            let store = Store::open(team.path(), "wiki", "ws-1", &["ws-1".to_string()]).unwrap();
            let members = BTreeSet::from(["central".to_string(), "lap".to_string()]);
            Central { _team: team, store, head: Head::default(), clock: Log::new("central"), members, purges: Purges::default(), live_cap: crate::synced_store::LIVE_CAP, store_cap: crate::synced_store::STORE_CAP, own: Manifest::new(), own_seen: Seen::new(), projects: vec![], cut: None }
        }

        /// The wiki of the central host's own teammates.
        fn shared(&self) -> std::path::PathBuf {
            self._team.path().join(".shared/ws-1")
        }

        fn page(&self, path: &str) -> Option<String> {
            std::fs::read_to_string(self.shared().join("wiki").join(path)).ok()
        }

        fn write(&self, path: &str, text: &str) {
            let file = self.shared().join("wiki").join(path);
            std::fs::create_dir_all(file.parent().unwrap()).unwrap();
            std::fs::write(file, text).unwrap();
        }

        /// The central host's round of its own wiki.
        fn own_round(&mut self, now: u64) -> OwnRound {
            self.try_own_round(now).unwrap()
        }

        fn try_own_round(&mut self, now: u64) -> anyhow::Result<OwnRound> {
            let shared = self.shared();
            let mut member = Member { store: &mut self.store, place: &CutShort::new(WikiDisk { shared: &shared, projects: &self.projects, index: Some((&shared, "index.json")) }, self.cut), seen: &mut self.own_seen };
            let folder = Folder { kind: "wiki", workspace: "ws-1", is_file: WIKI_RULE, members: &self.members, purges: &self.purges, live_cap: self.live_cap, store_cap: self.store_cap, authors: &crate::synced_store::NO_AUTHORS };
            let me = self.clock.member().to_string();
            own_round(&mut member, &mut self.own, &mut self.head, &folder, &me, &mut self.clock, now)
        }

        /// Its daemon starts, with only what its store kept.
        fn start(&mut self, now: u64) {
            self.store.start_as_central().unwrap();
            self.head = self.store.load(&mut self.clock, now, &self.purges).unwrap();
            self.restart_own();
        }

        /// The purges carried out on its own wiki while the folder is not
        /// synced.
        fn purge_alone(&mut self) -> anyhow::Result<bool> {
            let shared = self.shared();
            let mut member = Member { store: &mut self.store, place: &WikiDisk { shared: &shared, projects: &self.projects, index: Some((&shared, "index.json")) }, seen: &mut self.own_seen };
            let folder = Folder { kind: "wiki", workspace: "ws-1", is_file: WIKI_RULE, members: &self.members, purges: &self.purges, live_cap: self.live_cap, store_cap: self.store_cap, authors: &crate::synced_store::NO_AUTHORS };
            purge_alone(&mut member, Alone::Central(&mut self.own), &folder)
        }

        /// Its daemon starts again: of its own wiki it knows what its
        /// store's record says.
        fn restart_own(&mut self) {
            let kept = self.store.load_own();
            self.own = kept.files.clone();
            self.own_seen = Seen::starting(kept);
        }

        /// A purge of `path`, or of the whole wiki, made now by the clock
        /// the files are written by: nothing is written within 20 ms of it.
        /// Gives a time after it, for the rounds that follow.
        fn purge_now(&mut self, path: Option<&str>) -> u64 {
            std::thread::sleep(std::time::Duration::from_millis(20));
            let through = stamp(crate::account::now_ms(), 0, "central");
            std::thread::sleep(std::time::Duration::from_millis(20));
            self.purges = Purges::new([path.map_or_else(|| Purge::folder("wiki", "ws-1", through.clone()), |p| Purge::new("wiki", "ws-1", p, through.clone()))]);
            self.store.purge(&mut self.head, &self.purges, &BTreeSet::new()).unwrap();
            crate::account::now_ms() + 1_000
        }

        fn receive(&mut self, from: &str, m: Manifest, blobs: &[&[u8]]) -> Result<Received, Refused> {
            let bytes = encode_bundle(&check(m, |_| true).unwrap(), &blobs.iter().map(|b| (sha(b), b.to_vec())).collect());
            let folder = Folder { kind: "wiki", workspace: "ws-1", is_file: &|_| true, members: &self.members, purges: &self.purges, live_cap: self.live_cap, store_cap: self.store_cap, authors: &crate::synced_store::NO_AUTHORS };
            receive(&self.store, &mut self.head, &folder, from, &bytes, &mut self.clock, T0)
        }

        /// Every file under the store's folder but its lock.
        fn files(&self) -> Vec<String> {
            fn walk(at: &std::path::Path, root: &std::path::Path, out: &mut Vec<String>) {
                for e in std::fs::read_dir(at).unwrap().flatten() {
                    if e.file_type().unwrap().is_dir() {
                        walk(&e.path(), root, out);
                    } else {
                        out.push(e.path().strip_prefix(root).unwrap().display().to_string());
                    }
                }
            }
            let mut out = Vec::new();
            walk(self.store.dir(), self.store.dir(), &mut out);
            out.retain(|f| f != "lock");
            out.sort();
            out
        }
    }

    fn hex(s: &str) -> Vec<u8> {
        let s: String = s.split_whitespace().collect();
        (0..s.len()).step_by(2).map(|i| u8::from_str_radix(&s[i..i + 2], 16).unwrap()).collect()
    }

    /// SHA-256 of `abc`, from FIPS 180-2's worked example.
    const ABC: &str = "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad";

    fn one_page() -> Checked {
        let v = Version { stamp: Stamp { ms: T0, n: 1, member: "mini".into() }, blob: Some(Blob(hex(ABC).try_into().unwrap())), base: None, of: None };
        check(Manifest::from([("index.md".to_string(), v)]), |_| true).unwrap()
    }

    /// The spec's cap on a bundle's bytes: 64 MiB of blobs, an 8 MiB
    /// manifest, 5,000 blob ids and lengths, the magic and two counts.
    #[test]
    fn a_folder_bundle_is_capped_at_its_parts_together() {
        assert_eq!(FOLDER_BUNDLE_CAP, 75_677_484);
    }

    /// A fetch hands the head's files whole, and only the blobs of live
    /// files the member lacks: it holds "abc" already, so only "xyz" goes.
    #[test]
    fn a_fetch_bundles_the_head_and_only_the_blobs_the_member_lacks() {
        let mut c = Central::new();
        let mut m = Manifest::new();
        m.insert("team/a.md".into(), page(stamp(T0, 0, "lap"), Some(sha(b"abc"))));
        m.insert("team/b.md".into(), page(stamp(T0, 1, "lap"), Some(sha(b"xyz"))));
        m.insert("team/c.md".into(), page(stamp(T0, 2, "lap"), None));
        c.receive("lap", m.clone(), &[b"abc", b"xyz"]).unwrap();
        let bytes = bundle_head(&c.store, &c.head, &BTreeSet::from([sha(b"abc")]), &|_| true).unwrap();
        let got = decode_bundle(&bytes).unwrap();
        assert_eq!(got.manifest, m);
        assert_eq!(got.blobs, BTreeMap::from([(sha(b"xyz"), b"xyz".to_vec())]));
        // A blob the store lost is not sent as nothing: the fetch fails.
        std::fs::remove_file(c.store.dir().join("objects").join(&BLOB_XYZ[..2]).join(BLOB_XYZ)).unwrap();
        assert!(bundle_head(&c.store, &c.head, &BTreeSet::new(), &|_| true).is_err());
    }

    /// A head whose live pages pass the 64 MiB a bundle carries (two
    /// members each added pages) is not fetched whole: the member would
    /// refuse it. What the member holds already is not counted.
    #[test]
    fn a_fetch_past_the_wikis_cap_is_refused_before_it_is_bundled() {
        let c = Central::new();
        let mut head = Head::default();
        let mut blobs = BTreeSet::new();
        for n in 0..65u8 {
            let b = c.store.put(&vec![n; MIB as usize]).unwrap();
            head.files.insert(format!("team/p{n}.md"), page(stamp(T0, n.into(), "lap"), Some(b)));
            blobs.insert(b);
        }
        let err = bundle_head(&c.store, &head, &BTreeSet::new(), &|_| true).err().map(|e| format!("{e:#}"));
        assert!(err.as_deref().is_some_and(|e| e.contains("64 MiB")), "{err:?}");
        let one = BTreeSet::from([*blobs.first().unwrap()]);
        let bytes = bundle_head(&c.store, &head, &one, &|_| true).unwrap();
        assert_eq!(decode_bundle(&bytes).unwrap().blobs.len(), 64);
    }

    /// `printf xyz | shasum -a 256`
    const BLOB_XYZ: &str = "3608bca1e44ea6c4d268eb6db02260269892c0b42b86bbf1e77a6fa16c3c9282";

    /// One page and its blob, as bytes worked out by hand.
    #[test]
    fn a_bundle_has_one_byte_form() {
        let id = Blob(hex(ABC).try_into().unwrap());
        let bytes = encode_bundle(&one_page(), &BTreeMap::from([(id, b"abc".to_vec())]));
        let manifest = format!(
            "4d534632 00000001 0008 696e6465782e6d64 {:016x} 00000001 04 6d696e69 01 {ABC} 00 00",
            T0
        );
        let want = hex(&format!("4d534231 {:08x} {manifest} 00000001 {ABC} 00000003 616263", hex(&manifest).len()));
        assert_eq!(bytes, want);
        let back = decode_bundle(&bytes).unwrap();
        assert_eq!(back.manifest, one_page().files().clone());
        assert_eq!(back.blobs, BTreeMap::from([(id, b"abc".to_vec())]));
    }

    /// Lengths past their caps are refused from the length alone: none of
    /// these bundles holds the bytes it claims.
    #[test]
    fn a_bundle_is_refused_by_its_lengths_before_their_bytes_are_read() {
        let head = |manifest_len: u64| [b"MSB1".as_slice(), &(manifest_len as u32).to_be_bytes()].concat();
        assert_eq!(decode_bundle(&head(8_388_609)), Err(Refused::TooBig));
        let m = encode_bundle(&one_page(), &BTreeMap::new());
        let blob = |len: u64| [&m[..m.len() - 4], &1u32.to_be_bytes(), &[7u8; 32], &(len as u32).to_be_bytes()].concat();
        assert_eq!(decode_bundle(&blob(MIB + 1)), Err(Refused::TooBig));
        assert_eq!(decode_bundle(&blob(MIB)), Err(Refused::Malformed), "at the cap, only cut short");
        // 65 blobs of 1 MiB pass 64 MiB, refused at the 65th's length.
        let mut many = [&m[..m.len() - 4], &65u32.to_be_bytes()].concat();
        for n in 0..64u8 {
            many.extend_from_slice(&[n; 32]);
            many.extend_from_slice(&(MIB as u32).to_be_bytes());
            many.extend(std::iter::repeat_n(n, MIB as usize));
        }
        many.extend_from_slice(&[64u8; 32]);
        many.extend_from_slice(&1u32.to_be_bytes());
        assert_eq!(decode_bundle(&many), Err(Refused::TooBig));
        assert_eq!(decode_bundle(&[&m[..], b"x"].concat()), Err(Refused::Malformed), "bytes after its end");
        let mut twice = [&m[..m.len() - 4], &2u32.to_be_bytes()].concat();
        for _ in 0..2 {
            twice.extend_from_slice(&[1u8; 32]);
            twice.extend_from_slice(&1u32.to_be_bytes());
            twice.push(b'x');
        }
        assert_eq!(decode_bundle(&twice), Err(Refused::NotCanonical), "a blob twice");
    }

    #[test]
    fn an_offer_taken_in_keeps_its_blobs_in_the_store_and_leaves_no_quarantine() {
        let mut c = Central::new();
        let v = page(stamp(T0, 0, "lap"), Some(sha(b"abc")));
        let got = c.receive("lap", Manifest::from([("index.md".to_string(), v.clone())]), &[b"abc"]).unwrap();
        assert_eq!(got, Received::default());
        assert_eq!(c.head.files, Manifest::from([("index.md".to_string(), v)]));
        assert_eq!(c.store.get(&sha(b"abc")), Some(b"abc".to_vec()));
        assert_eq!(c.files(), [format!("objects/ba/{ABC}")]);
    }

    #[test]
    fn a_refused_offer_leaves_nothing_in_the_store_or_the_head() {
        let mut c = Central::new();
        let m = |blob: Blob| Manifest::from([("index.md".to_string(), page(stamp(T0, 0, "lap"), Some(blob)))]);
        // Its blob neither sent nor kept.
        assert_eq!(c.receive("lap", m(sha(b"abc")), &[]), Err(Refused::MissingBlob));
        // Sent with a blob the manifest does not name.
        assert_eq!(c.receive("lap", m(sha(b"abc")), &[b"abc", b"other"]), Err(Refused::StrayBlob));
        // Another member's change, inside the 30 days.
        let theirs = Manifest::from([("index.md".to_string(), page(stamp(T0, 0, "central"), Some(sha(b"abc"))))]);
        assert_eq!(c.receive("lap", theirs, &[b"abc"]), Err(Refused::NotYours));
        assert_eq!(c.head, Head::default());
        assert_eq!(c.files(), Vec::<String>::new());
    }

    /// A crash while an offer is held leaves its quarantine: the next load
    /// removes it.
    #[test]
    fn a_quarantine_left_by_a_crash_is_removed_on_load() {
        let c = Central::new();
        // What a daemon killed while it held an offer leaves: its lock goes
        // with the process, its quarantine stays.
        let left = c.store.dir().join("quarantine/0123456789abcdef0123456789abcdef");
        std::fs::create_dir_all(&left).unwrap();
        std::fs::write(left.join(ABC), b"abc").unwrap();
        assert_eq!(c.files().len(), 1);
        c.store.load(&mut Log::new("central"), T0, &Purges::default()).unwrap();
        assert_eq!(c.files(), Vec::<String>::new());
        assert!(!c.store.dir().join("quarantine").exists());
    }

    /// Two pages fill a folder held to 8 bytes; a byte more is refused,
    /// and the head keeps what it had.
    #[test]
    fn an_offer_that_would_pass_the_folders_cap_is_refused_whole() {
        let mut c = Central::new();
        c.live_cap = 8;
        let m = |name: &str, n: u32, blob: &[u8]| Manifest::from([(name.to_string(), page(stamp(T0, n, "lap"), Some(sha(blob))))]);
        c.receive("lap", m("team/a.md", 0, b"abcd"), &[b"abcd"]).unwrap();
        c.receive("lap", m("team/b.md", 1, b"efgh"), &[b"efgh"]).unwrap();
        let full = c.head.clone();
        assert_eq!(full.files.len(), 2);
        assert_eq!(c.receive("lap", m("team/one.md", 2, b"x"), &[b"x"]), Err(Refused::Full));
        assert_eq!(c.head, full);
        assert_eq!(c.store.get(&sha(b"x")), None);
    }

    /// `sha256("wiki\0ws-1\0team/x.md")`, worked out with `shasum`.
    const X_HASH: &str = "db91162cc93bf67cdf1f910c1a2743a179d76687bb9116852b7b20c2e8d1b04e";

    /// A host that missed a purge offers the page again, and an edit made
    /// on top of it: both are dropped, never set aside, their blobs never
    /// kept, and only the purge's hash is said.
    #[test]
    fn an_offer_from_a_host_that_missed_a_purge_brings_nothing_of_the_page_back() {
        let mut c = Central::new();
        let old = stamp(T0 - 10, 0, "lap");
        c.purges = Purges::new([Purge::new("wiki", "ws-1", "team/x.md", old.clone())]);
        let edited = Version { stamp: stamp(T0, 0, "lap"), blob: Some(sha(b"edit")), base: Some(old.clone()), of: None };
        for v in [page(old, Some(sha(b"x"))), edited] {
            let blob = v.blob.unwrap();
            let bytes: &[u8] = if blob == sha(b"x") { b"x" } else { b"edit" };
            let got = c.receive("lap", Manifest::from([("team/x.md".to_string(), v)]), &[bytes]).unwrap();
            assert_eq!(got, Received { merged: Merged::default(), purged: vec![hex(X_HASH).try_into().unwrap()] });
            assert_eq!(c.store.get(&blob), None);
        }
        assert_eq!(c.head, Head::default());
        assert_eq!(c.files(), Vec::<String>::new());
    }

    /// lap and mini in step with `page.md` and `naming.md`, both now
    /// linked to a new central host that lap gave its pages, and mini
    /// knowing a purge of `page.md` that host was never told of.
    fn a_purge_only_a_member_knows() -> (Central, Host, Host) {
        let mut before = Central::new();
        before.members.insert("mini".into());
        let (mut lap, mut mini) = (Host::new("lap"), Host::new("mini"));
        lap.write("team/page.md", "a text");
        lap.write("team/naming.md", "kebab-case");
        lap.round(&mut before, T0).unwrap();
        mini.round(&mut before, T0 + 1).unwrap();
        assert_eq!(mini.page("team/page.md").as_deref(), Some("a text"));
        mini.purges = Some(Purges::new([Purge::new("wiki", "ws-1", "team/page.md", stamp(T0 + 50, 0, "central"))]));
        let mut c = Central::new();
        c.members.insert("mini".into());
        lap.every_blob = true;
        lap.round(&mut c, T0 + 100).unwrap();
        lap.every_blob = false;
        (c, lap, mini)
    }

    /// X142: a page a new central host still has is not taken by a member
    /// that knows its purge, in no round, nor kept in its store.
    #[test]
    fn a_page_offered_again_is_not_taken_by_a_member_that_knows_its_purge() {
        let (mut c, _lap, mut mini) = a_purge_only_a_member_knows();
        for at in [T0 + 110, T0 + 120] {
            mini.round(&mut c, at).unwrap();
            assert_eq!(mini.page("team/page.md"), None);
            assert_eq!(mini.store.get(&sha(b"a text")), None);
        }
        assert_eq!(mini.page("team/naming.md").as_deref(), Some("kebab-case"));
        // Nor when its head is lost and it takes the central host's tree.
        mini.resync(&c, T0 + 130);
        assert_eq!((mini.page("team/page.md"), mini.page("team/naming.md").as_deref()), (None, Some("kebab-case")));
        assert_eq!(mini.store.get(&sha(b"a text")), None);
    }

    /// X142: with such a page still on the central host, a member's rounds
    /// settle: it sends nothing of the page, no delete either, is not sent
    /// its text again, and the folder's other pages go round.
    #[test]
    fn rounds_settle_with_a_purged_page_still_on_the_central_host() {
        let (mut c, mut lap, mut mini) = a_purge_only_a_member_knows();
        mini.round(&mut c, T0 + 110).unwrap();
        let settled = (c.head.clone(), mini.mine.clone());
        for at in [T0 + 120, T0 + 130] {
            let (got, sent) = mini.round_sent(&mut c, at).unwrap();
            assert_eq!(got, Received::default());
            assert_eq!(sent.manifest.keys().collect::<Vec<_>>(), ["team/naming.md"]);
            assert_eq!((sent.blobs.len(), mini.fetched.clone()), (0, vec![]));
            assert_eq!((&c.head, &mini.mine), (&settled.0, &settled.1));
        }
        assert_eq!(c.head.files["team/page.md"].blob, Some(sha(b"a text")));
        mini.write("team/b.md", "from mini");
        lap.write("team/naming.md", "snake_case");
        lap.round(&mut c, T0 + 140).unwrap();
        mini.round(&mut c, T0 + 141).unwrap();
        lap.round(&mut c, T0 + 142).unwrap();
        assert_eq!((mini.page("team/naming.md").as_deref(), lap.page("team/b.md").as_deref()), (Some("snake_case"), Some("from mini")));
        assert_eq!((mini.page("team/page.md"), lap.page("team/page.md").as_deref()), (None, Some("a text")));
    }

    /// X142: a central host refuses a member that names more blobs than a
    /// folder has files, so those left out go only as far as there is room
    /// beside the pages sent.
    #[test]
    fn the_blobs_a_member_names_are_never_more_than_a_folder_has_files() {
        let of = |n: &[u8]| n.iter().map(|n| Blob([*n; 32])).collect::<BTreeSet<_>>();
        assert_eq!(held(of(&[7, 8]), &of(&[1, 2, 8]), 3), of(&[1, 7, 8]));
        assert_eq!(held(of(&[7, 8]), &of(&[1, 2, 8]), 2), of(&[7, 8]));
        assert_eq!(held(of(&[7, 8]), &of(&[1, 2, 8]), 5), of(&[1, 2, 7, 8]));
    }

    /// X142: a page written anew under a purged page's name arrives as any
    /// other, also with the very text that was purged.
    #[test]
    fn a_page_written_anew_after_its_purge_arrives_at_the_member_that_knows_it() {
        for text in ["written anew", "a text"] {
            let (mut c, mut lap, mut mini) = a_purge_only_a_member_knows();
            mini.round(&mut c, T0 + 110).unwrap();
            std::fs::remove_file(lap.shared().join("wiki/team/page.md")).unwrap();
            lap.round(&mut c, T0 + 120).unwrap();
            mini.round(&mut c, T0 + 121).unwrap();
            lap.write("team/page.md", text);
            lap.round(&mut c, T0 + 130).unwrap();
            mini.round(&mut c, T0 + 131).unwrap();
            assert_eq!(mini.page("team/page.md").as_deref(), Some(text));
        }

        // The same with no round of mini's in between: the central host is
        // told that mini needs no such text, so mini gets it a round later.
        let (mut c, mut lap, mut mini) = a_purge_only_a_member_knows();
        mini.round(&mut c, T0 + 110).unwrap();
        std::fs::remove_file(lap.shared().join("wiki/team/page.md")).unwrap();
        lap.round(&mut c, T0 + 120).unwrap();
        lap.write("team/page.md", "a text");
        lap.round(&mut c, T0 + 130).unwrap();
        let shared = mini.shared();
        let mut member = Member { store: &mut mini.store, place: &WikiDisk { shared: &shared, projects: &[], index: Some((&shared, "index.json")) }, seen: &mut mini.seen };
        let folder = adopting(&c.members, mini.purges.as_ref().unwrap());
        let offer = offer_round(&mut member, &mut mini.mine, &folder, &mut mini.clock, T0 + 131, false).unwrap();
        let fetched = bundle_head(&c.store, &c.head, &offer.have, WIKI_RULE).unwrap();
        assert!(take_round(&mut member, &offer, &fetched, &folder, &mut mini.clock, T0 + 131).is_err());
        mini.round(&mut c, T0 + 132).unwrap();
        assert_eq!(mini.page("team/page.md").as_deref(), Some("a text"));
    }

    /// The same dropped version offered on every round is logged once per
    /// host and path; a purged one names only the purge's hash.
    #[test]
    fn a_dropped_version_is_logged_once_per_path_and_host() {
        let old = stamp(T0 - 31 * 86_400_000, 2, "central");
        let got = Received {
            merged: Merged { dropped: vec![("team/a.md".into(), old.clone())], ..Merged::default() },
            purged: vec![hex(X_HASH).try_into().unwrap()],
        };
        let mut log = DropLog::default();
        assert_eq!(
            log.lines("wiki", "ws-1", "lap", &got),
            [
                "wiki of ws-1: dropped team/a.md from lap, stamped 1792144800000.2 by central, older than the 30 days kept".to_string(),
                format!("wiki of ws-1: dropped a purged file ({X_HASH}) from lap"),
            ]
        );
        assert_eq!(log.lines("wiki", "ws-1", "lap", &got), Vec::<String>::new());
        assert_eq!(log.lines("wiki", "ws-1", "mini", &got).len(), 2, "another host");
    }

    /// A member host with its own team folder and wiki.
    struct Host {
        team: tempfile::TempDir,
        store: Store,
        clock: Log,
        mine: Manifest,
        seen: Seen,
        every_blob: bool,
        /// The projects this host knows.
        projects: Vec<String>,
        /// The purges it knows, when not those of its central host: it had
        /// another before.
        purges: Option<Purges>,
        /// The texts its last fetch brought.
        fetched: Vec<Vec<u8>>,
        /// Where its rounds are cut short.
        cut: Option<Cut>,
    }

    impl Host {
        fn new(name: &str) -> Host {
            let team = tempfile::tempdir().unwrap();
            std::fs::create_dir_all(team.path().join(".shared/ws-1/wiki/team")).unwrap();
            std::fs::create_dir_all(team.path().join(".shared/ws-1/wiki/projects")).unwrap();
            let store = Store::open(team.path(), "wiki", "ws-1", &["ws-1".to_string()]).unwrap();
            Host { team, store, clock: Log::new(name), mine: Manifest::new(), seen: Seen::new(), every_blob: false, projects: vec![], purges: None, fetched: vec![], cut: None }
        }

        fn shared(&self) -> std::path::PathBuf {
            self.team.path().join(".shared/ws-1")
        }

        fn page(&self, path: &str) -> Option<String> {
            std::fs::read_to_string(self.shared().join("wiki").join(path)).ok()
        }

        fn write(&self, path: &str, text: &str) {
            let file = self.shared().join("wiki").join(path);
            std::fs::create_dir_all(file.parent().unwrap()).unwrap();
            std::fs::write(file, text).unwrap();
        }

        /// One round with `c`, as a member's daemon runs it over its link:
        /// offer, put, fetch, take. Gives what the central host did, and
        /// the bundle the round sent.
        fn round_sent(&mut self, c: &mut Central, now: u64) -> Result<(Received, Bundle), Refused> {
            self.round_of(c, now).unwrap()
        }

        /// The same; an error when this host's own half stops it.
        fn round_of(&mut self, c: &mut Central, now: u64) -> anyhow::Result<Result<(Received, Bundle), Refused>> {
            let shared = self.shared();
            let mut member = Member { store: &mut self.store, place: &CutShort::new(WikiDisk { shared: &shared, projects: &self.projects, index: Some((&shared, "index.json")) }, self.cut), seen: &mut self.seen };
            let folder = Folder { kind: "wiki", workspace: "ws-1", is_file: WIKI_RULE, members: &c.members, purges: &c.purges, live_cap: c.live_cap, store_cap: c.store_cap, authors: &crate::synced_store::NO_AUTHORS };
            let mine = Folder { purges: self.purges.as_ref().unwrap_or(&c.purges), ..folder };
            let offer = offer_round(&mut member, &mut self.mine, &mine, &mut self.clock, now, self.every_blob)?;
            let me = self.clock.member().to_string();
            let got = match receive(&c.store, &mut c.head, &folder, &me, &offer.bundle, &mut c.clock, now) {
                Ok(got) => got,
                Err(refused) => return Ok(Err(refused)),
            };
            let fetched = bundle_head(&c.store, &c.head, &offer.have, WIKI_RULE).unwrap();
            let (mine, _) = take_round(&mut member, &offer, &fetched, &mine, &mut self.clock, now).unwrap();
            self.fetched = decode_bundle(&fetched).unwrap().blobs.into_values().collect();
            self.mine = mine;
            Ok(Ok((got, decode_bundle(&offer.bundle).unwrap())))
        }

        /// Its daemon starts again, with only what its store kept.
        fn restart(&mut self, now: u64) {
            self.store.flush(now).unwrap();
            (self.mine, self.seen) = load_mine(&self.store, &mut self.clock, now).unwrap();
        }

        /// The purges `c` has carried out here while the folder is not
        /// synced.
        fn purge_alone(&mut self, c: &Central) -> anyhow::Result<bool> {
            let shared = self.shared();
            let mut member = Member { store: &mut self.store, place: &WikiDisk { shared: &shared, projects: &self.projects, index: Some((&shared, "index.json")) }, seen: &mut self.seen };
            purge_alone(&mut member, Alone::Member(&mut self.mine), &adopting(&c.members, &c.purges))
        }

        fn round(&mut self, c: &mut Central, now: u64) -> Result<Received, Refused> {
            self.round_sent(c, now).map(|(got, _)| got)
        }

        /// Its head and nights are lost: it takes the central host's tree.
        /// Gives the folder its leftovers went to.
        fn resync(&mut self, c: &Central, now: u64) -> tempfile::TempDir {
            let (shared, leftovers) = (self.shared(), tempfile::tempdir().unwrap());
            self.seen = Seen::new();
            let mut member = Member { store: &mut self.store, place: &WikiDisk { shared: &shared, projects: &self.projects, index: Some((&shared, "index.json")) }, seen: &mut self.seen };
            let fetched = bundle_head(&c.store, &c.head, &BTreeSet::new(), WIKI_RULE).unwrap();
            (self.mine, ..) = adopt_round(&mut member, &fetched, &adopting(&c.members, self.purges.as_ref().unwrap_or(&c.purges)), &mut self.clock, now, &|| Ok(leftovers.path().to_path_buf())).unwrap();
            leftovers
        }
    }

    /// A central host that lost what it took (stopped before its head was
    /// written) refuses the member's next offer as missing a blob; the
    /// offer after that carries every page's blob, and the page reaches
    /// the other hosts again.
    #[test]
    fn a_member_whose_central_host_lost_what_it_took_sends_every_page_again() {
        let mut c = Central::new();
        let mut lap = Host::new("lap");
        lap.write("team/a.md", "from lap");
        lap.round(&mut c, T0).unwrap();
        let mut c = Central::new();
        c.members.insert("mini".into());
        assert_eq!(lap.round(&mut c, T0 + 1).err(), Some(Refused::MissingBlob));
        lap.every_blob = true;
        lap.round(&mut c, T0 + 2).unwrap();
        let mut mini = Host::new("mini");
        mini.round(&mut c, T0 + 3).unwrap();
        assert_eq!(mini.page("team/a.md").as_deref(), Some("from lap"));
    }

    /// A member whose head and nights cannot be read takes the central
    /// host's head as its tree, offering nothing: what its disk holds that
    /// the head does not goes, and its next round goes on as any other.
    #[test]
    fn a_member_that_lost_its_head_takes_the_central_hosts_tree_and_offers_nothing() {
        let mut c = Central::new();
        c.members.insert("mini".into());
        let (mut lap, mut mini) = (Host::new("lap"), Host::new("mini"));
        lap.write("team/a.md", "from lap");
        lap.round(&mut c, T0).unwrap();
        mini.write("team/stale.md", "only here");
        std::fs::write(mini.store.dir().join("head.json"), b"{").unwrap();
        assert!(mini.store.load(&mut mini.clock, T0, &Purges::default()).is_err(), "it needs a resync");
        let shared = mini.shared();
        let mut member = Member { store: &mut mini.store, place: &WikiDisk { shared: &shared, projects: &[], index: Some((&shared, "index.json")) }, seen: &mut Seen::new() };
        let fetched = bundle_head(&c.store, &c.head, &BTreeSet::new(), &|_| true).unwrap();
        // Its pages the head lacks are set aside, never deleted (Kevin a500).
        let leftovers = tempfile::tempdir().unwrap();
        let aside = leftovers.path().join("wiki-ws-1");
        let (mine, skipped, purged) = adopt_round(&mut member, &fetched, &adopting(&c.members, &c.purges), &mut mini.clock, T0 + 1, &|| Ok(aside.clone())).unwrap();
        assert_eq!((skipped, purged, mine.keys().map(String::as_str).collect::<Vec<_>>()), (0, false, vec!["team/a.md"]));
        assert_eq!((mini.page("team/a.md").as_deref(), mini.page("team/stale.md")), (Some("from lap"), None));
        let kept = aside.join("team/stale.md");
        assert_eq!(std::fs::read_to_string(&kept).unwrap(), "only here");
        use std::os::unix::fs::PermissionsExt;
        assert_eq!(std::fs::metadata(&kept).unwrap().permissions().mode() & 0o777, 0o600);
        assert!(!c.head.files.contains_key("team/stale.md"));
        mini.mine = mine;
        mini.write("team/b.md", "from mini");
        mini.round(&mut c, T0 + 2).unwrap();
        assert_eq!(c.head.files["team/b.md"].stamp.member, "mini");
    }

    /// Kevin a531: a page the head lacks that cannot be read (mode 0000)
    /// is never removed by a member taking the central host's tree: the
    /// round stops before any page is written or removed, and the page
    /// stays as it is.
    #[test]
    fn a_member_taking_the_central_hosts_tree_never_removes_a_page_it_cannot_read() {
        use std::os::unix::fs::PermissionsExt;
        let mut c = Central::new();
        c.members.insert("mini".into());
        let (mut lap, mut mini) = (Host::new("lap"), Host::new("mini"));
        lap.write("team/a.md", "from lap");
        lap.round(&mut c, T0).unwrap();
        mini.write("team/locked.md", "only here");
        let locked = mini.shared().join("wiki/team/locked.md");
        std::fs::set_permissions(&locked, std::fs::Permissions::from_mode(0o000)).unwrap();
        let shared = mini.shared();
        let mut member = Member { store: &mut mini.store, place: &WikiDisk { shared: &shared, projects: &[], index: Some((&shared, "index.json")) }, seen: &mut Seen::new() };
        let fetched = bundle_head(&c.store, &c.head, &BTreeSet::new(), &|_| true).unwrap();
        let leftovers = tempfile::tempdir().unwrap();
        let aside = leftovers.path().join("wiki-ws-1");
        assert!(adopt_round(&mut member, &fetched, &adopting(&c.members, &c.purges), &mut mini.clock, T0 + 1, &|| Ok(aside.clone())).is_err());
        std::fs::set_permissions(&locked, std::fs::Permissions::from_mode(0o600)).unwrap();
        assert_eq!(mini.page("team/locked.md").as_deref(), Some("only here"));
        assert_eq!(mini.page("team/a.md"), None, "nothing written");
    }

    /// A round bundles only the blobs of the pages changed since the
    /// round before: what the central host took already is not sent again.
    #[test]
    fn a_round_sends_only_the_blobs_of_pages_changed_since_the_last() {
        let mut c = Central::new();
        let mut lap = Host::new("lap");
        lap.write("team/a.md", "abc");
        lap.write("team/b.md", "xyz");
        let (_, sent) = lap.round_sent(&mut c, T0).unwrap();
        assert_eq!(sent.blobs.len(), 2);
        let (_, sent) = lap.round_sent(&mut c, T0 + 1).unwrap();
        assert_eq!(sent.blobs, BTreeMap::new());
        lap.write("team/b.md", "xyz, again");
        let (_, sent) = lap.round_sent(&mut c, T0 + 2).unwrap();
        assert_eq!(sent.blobs.into_values().collect::<Vec<_>>(), [b"xyz, again".to_vec()]);
        assert_eq!(sent.manifest.len(), 2, "the manifest is whole");
    }

    /// A round reads only the pages whose size, change time or inode moved
    /// since the round before: an unchanged wiki reads no page, so one that
    /// no longer opens goes on as it was, and a changed one is read again.
    #[test]
    fn a_round_of_an_unchanged_wiki_sends_no_blob() {
        let mut c = Central::new();
        let mut lap = Host::new("lap");
        lap.write("team/a.md", "abc");
        lap.write("team/b.md", "xyz");
        lap.round(&mut c, T0).unwrap();
        let (_, sent) = lap.round_sent(&mut c, T0 + 1).unwrap();
        assert_eq!((sent.manifest.len(), sent.blobs.len()), (2, 0));
        lap.write("team/b.md", "xyz, again");
        let (_, sent) = lap.round_sent(&mut c, T0 + 2).unwrap();
        assert_eq!(sent.blobs.into_values().collect::<Vec<_>>(), [b"xyz, again".to_vec()]);
    }

    /// A page rewritten in place at the same size, its modification time
    /// set back (`cp -p`, `touch -r`), is read again: the change time
    /// moved (#832 review).
    #[test]
    fn a_round_offers_a_page_rewritten_in_place_at_the_same_size() {
        let mut c = Central::new();
        let mut lap = Host::new("lap");
        lap.write("team/a.md", "abc");
        lap.round(&mut c, T0).unwrap();
        let a = lap.shared().join("wiki/team/a.md");
        let modified = std::fs::metadata(&a).unwrap().modified().unwrap();
        std::fs::write(&a, "abd").unwrap();
        std::fs::File::options().write(true).open(&a).unwrap().set_modified(modified).unwrap();
        let (_, sent) = lap.round_sent(&mut c, T0 + 1).unwrap();
        assert_eq!(sent.blobs.into_values().collect::<Vec<_>>(), [b"abd".to_vec()]);
    }

    /// A round that cannot read one of the head's blobs writes no page:
    /// a page written before it would stay on disk while the manifest
    /// stays old, and the next round would offer it as this host's own
    /// edit (#832 review).
    #[test]
    fn a_round_with_a_damaged_blob_writes_no_page_and_offers_none_as_its_own() {
        use sha2::{Digest, Sha256};
        let mut c = Central::new();
        c.members.insert("mini".into());
        let (mut lap, mut mini) = (Host::new("lap"), Host::new("mini"));
        mini.write("team/a.md", "two");
        mini.write("team/b.md", "one");
        mini.round(&mut c, T0).unwrap();
        // lap holds b's blob already, damaged, so the head comes without it.
        let one = Blob(Sha256::digest(b"one").into());
        lap.store.put(b"one").unwrap();
        let name: String = one.0.iter().map(|b| format!("{b:02x}")).collect();
        std::fs::write(lap.store.dir().join("objects").join(&name[..2]).join(&name), b"oNe").unwrap();
        let shared = lap.shared();
        let mut member = Member { store: &mut lap.store, place: &WikiDisk { shared: &shared, projects: &[], index: Some((&shared, "index.json")) }, seen: &mut lap.seen };
        let folder = Folder { kind: "wiki", workspace: "ws-1", is_file: &|_| true, members: &c.members, purges: &c.purges, live_cap: c.live_cap, store_cap: c.store_cap, authors: &crate::synced_store::NO_AUTHORS };
        let offer = offer_round(&mut member, &mut lap.mine, &folder, &mut lap.clock, T0 + 1, false).unwrap();
        let fetched = bundle_head(&c.store, &c.head, &BTreeSet::from([one]), &|_| true).unwrap();
        assert!(take_round(&mut member, &offer, &fetched, &folder, &mut lap.clock, T0 + 1).is_err());
        assert_eq!((lap.page("team/a.md"), lap.page("team/b.md")), (None, None), "no page written");
        let got = lap.round(&mut c, T0 + 2).unwrap();
        assert_eq!(got.merged.aside, vec![]);
        assert_eq!((c.head.files["team/a.md"].stamp.member.as_str(), c.head.files["team/b.md"].stamp.member.as_str()), ("mini", "mini"));
        assert_eq!((lap.page("team/a.md").as_deref(), lap.page("team/b.md").as_deref()), (Some("two"), Some("one")));
    }

    /// A blob of this host's own page damaged in its store, which a page
    /// from another host shares, stops one round only: the next reads its
    /// pages again, so the store holds the blob whole and the page is
    /// written (#832).
    #[test]
    fn a_damaged_blob_of_a_page_this_host_holds_is_read_again_after_the_round_it_stopped() {
        let mut c = Central::new();
        c.members.insert("mini".into());
        let (mut lap, mut mini) = (Host::new("lap"), Host::new("mini"));
        lap.write("team/a.md", "one");
        lap.round(&mut c, T0).unwrap();
        let name: String = sha(b"one").0.iter().map(|b| format!("{b:02x}")).collect();
        std::fs::write(lap.store.dir().join("objects").join(&name[..2]).join(&name), b"oNe").unwrap();
        mini.write("team/b.md", "one");
        mini.round(&mut c, T0 + 1).unwrap();
        let shared = lap.shared();
        let mut member = Member { store: &mut lap.store, place: &WikiDisk { shared: &shared, projects: &[], index: Some((&shared, "index.json")) }, seen: &mut lap.seen };
        let folder = Folder { kind: "wiki", workspace: "ws-1", is_file: &|_| true, members: &c.members, purges: &c.purges, live_cap: c.live_cap, store_cap: c.store_cap, authors: &crate::synced_store::NO_AUTHORS };
        let offer = offer_round(&mut member, &mut lap.mine, &folder, &mut lap.clock, T0 + 2, false).unwrap();
        let fetched = bundle_head(&c.store, &c.head, &offer.have, &|_| true).unwrap();
        assert!(take_round(&mut member, &offer, &fetched, &folder, &mut lap.clock, T0 + 2).is_err());
        lap.round(&mut c, T0 + 3).unwrap();
        assert_eq!(lap.page("team/b.md").as_deref(), Some("one"));
    }

    /// A page the round could not write stays at the version its disk
    /// holds: once it can be written, the next round writes the head's
    /// version, and never offers the old text back as this host's edit
    /// (#832).
    #[test]
    fn a_page_a_round_could_not_write_is_written_later_and_never_offered_back() {
        use std::os::unix::fs::PermissionsExt;
        let mut c = Central::new();
        c.members.insert("mini".into());
        let (mut lap, mut mini) = (Host::new("lap"), Host::new("mini"));
        lap.write("team/a.md", "A");
        lap.round(&mut c, T0).unwrap();
        mini.round(&mut c, T0 + 1).unwrap();
        mini.write("team/a.md", "B");
        mini.round(&mut c, T0 + 2).unwrap();
        let team = lap.shared().join("wiki/team");
        std::fs::set_permissions(&team, std::fs::Permissions::from_mode(0o500)).unwrap();
        let skipped = lap.round(&mut c, T0 + 3);
        std::fs::set_permissions(&team, std::fs::Permissions::from_mode(0o700)).unwrap();
        skipped.unwrap();
        assert_eq!(lap.page("team/a.md").as_deref(), Some("A"), "not written yet");
        lap.round(&mut c, T0 + 4).unwrap();
        assert_eq!(lap.page("team/a.md").as_deref(), Some("B"));
        assert_eq!((c.head.files["team/a.md"].blob, c.head.files["team/a.md"].stamp.member.as_str()), (Some(sha(b"B")), "mini"));
    }

    /// X142 6c-central: a page a teammate writes on the central host
    /// reaches a member, and a member's page reaches the central host's
    /// own wiki.
    #[test]
    fn a_page_written_on_the_central_host_reaches_a_member_and_back() {
        let mut c = Central::new();
        let mut lap = Host::new("lap");
        c.write("team/central.md", "from the central host");
        c.own_round(T0);
        lap.write("team/lap.md", "from lap");
        lap.round(&mut c, T0 + 1).unwrap();
        assert_eq!(lap.page("team/central.md").as_deref(), Some("from the central host"));
        c.own_round(T0 + 2);
        assert_eq!(c.page("team/lap.md").as_deref(), Some("from lap"));
        assert_eq!(c.head.files["team/central.md"].stamp.member, "central");
    }

    /// X142 6c-central: a member's page the central host wrote to its own
    /// wiki is not taken back as the central host's edit.
    #[test]
    fn a_members_page_the_central_host_wrote_out_is_not_its_own_edit() {
        let mut c = Central::new();
        let mut lap = Host::new("lap");
        lap.write("team/a.md", "from lap");
        lap.round(&mut c, T0).unwrap();
        c.own_round(T0 + 1);
        assert_eq!(c.page("team/a.md").as_deref(), Some("from lap"));
        let got = c.own_round(T0 + 2);
        assert_eq!(got, OwnRound::default());
        assert_eq!(c.head.files["team/a.md"].stamp.member, "lap");
    }

    /// X142 6c-central: the central host's round applies a purge to its own
    /// wiki first: the page leaves its disk and is not offered back.
    #[test]
    fn the_central_hosts_own_round_removes_a_purged_page() {
        let mut c = Central::new();
        let mut lap = Host::new("lap");
        lap.write("team/x.md", "# Secret plan\n");
        lap.round(&mut c, T0).unwrap();
        c.own_round(T0 + 1);
        assert_eq!(c.page("team/x.md").as_deref(), Some("# Secret plan\n"));
        let through = c.head.files["team/x.md"].stamp.clone();
        c.purges = Purges::new([Purge::new("wiki", "ws-1", "team/x.md", through)]);
        c.head.files.remove("team/x.md");
        let got = c.own_round(T0 + 2);
        assert!(got.purged);
        assert_eq!(c.page("team/x.md"), None);
        assert!(!c.head.files.contains_key("team/x.md"));
    }

    /// X142 6c-central: with its record of its own wiki lost (`own.json`
    /// gone or unreadable), the central host's edit of a member's page is
    /// taken whole and the member's version set aside: nothing is lost.
    #[test]
    fn a_central_host_that_lost_its_own_record_sets_aside_and_loses_no_page() {
        let mut c = Central::new();
        let mut lap = Host::new("lap");
        lap.write("team/a.md", "from lap");
        lap.round(&mut c, T0).unwrap();
        c.own_round(T0 + 1);
        use std::os::unix::fs::PermissionsExt;
        let mode = std::fs::metadata(c.store.dir().join("own.json")).unwrap().permissions().mode() & 0o777;
        assert_eq!(mode, 0o600);
        std::fs::write(c.store.dir().join("own.json"), b"not json").unwrap();
        c.own = c.store.load_own().files;
        assert!(c.own.is_empty(), "an unreadable record counts as empty");
        c.write("team/a.md", "central's edit");
        let got = c.own_round(T0 + 2);
        let aside: Vec<Option<Blob>> = got.received.merged.aside.iter().map(|(_, v)| v.blob).collect();
        assert_eq!(aside, [Some(sha(b"from lap"))]);
        assert_eq!(c.head.files["team/a.md"].blob, Some(sha(b"central's edit")));
        let copy = c.head.files.keys().find(|p| p.starts_with("conflicts/")).unwrap().clone();
        assert_eq!(c.page("team/a.md"), Some(marked(&copy, "central's edit")));
    }

    /// The central host stopped before its head was written: its own record
    /// still names a page the head and the store lost. Its next round takes
    /// the page in again, and a member gets it.
    #[test]
    fn a_central_host_that_lost_its_head_takes_its_own_pages_in_again() {
        let mut c = Central::new();
        c.write("team/a.md", "central's page");
        c.own_round(T0);
        c.head = Head::default();
        c.store.sweep(&c.head, &BTreeSet::new()).unwrap();
        c.own_round(T0 + 1);
        let mut lap = Host::new("lap");
        lap.round(&mut c, T0 + 2).unwrap();
        assert_eq!(lap.page("team/a.md").as_deref(), Some("central's page"));
    }

    /// X142: a host that was a member takes its record along as it becomes
    /// the central host: a page from then, changed by a member, reaches its
    /// own wiki.
    #[test]
    fn a_central_host_that_was_a_member_before_takes_a_change_to_a_page_from_then() {
        let mut mini = Central::new();
        mini.members.insert("studio".into());
        let (mut lap, mut before) = (Host::new("lap"), Host::new("studio"));
        mini.write("team/naming.md", "kebab-case");
        mini.own_round(T0);
        lap.round(&mut mini, T0).unwrap();
        before.round(&mut mini, T0).unwrap();

        before.restart(T0 + 1);
        let Host { team, store, mut clock, .. } = before;
        let head = store.load(&mut clock, T0 + 1, &Purges::default()).unwrap();
        let members = ["central", "lap", "studio"].map(String::from).into();
        let mut studio = Central { _team: team, store, head, clock, members, ..Central::new() };
        studio.own_round(T0 + 2);
        lap.write("team/naming.md", "snake_case, always");
        lap.round(&mut studio, T0 + 3).unwrap();
        studio.own_round(T0 + 4);
        assert_eq!(studio.page("team/naming.md").as_deref(), Some("snake_case, always"));
    }

    /// `mini` was the central host, `lap`, `air` and `studio` its members,
    /// each with its page `team/naming.md`; now studio is the central host,
    /// with its record as a member for a head.
    fn a_former_member() -> (Central, Host, Host) {
        a_former_member_with("team/naming.md", "kebab-case")
    }

    /// The same with page `path` in place of that one.
    fn a_former_member_with(path: &str, text: &str) -> (Central, Host, Host) {
        let mut mini = Central::new();
        mini.members.extend(["air", "studio"].map(String::from));
        let (mut lap, mut air, mut before) = (Host::new("lap"), Host::new("air"), Host::new("studio"));
        mini.write(path, text);
        mini.write("team/stays.md", "stays");
        mini.own_round(T0);
        for host in [&mut lap, &mut air, &mut before] {
            host.round(&mut mini, T0).unwrap();
        }
        (now_central(before), lap, air)
    }

    /// Member `before` starts again as the central host, on its own store.
    fn now_central(mut before: Host) -> Central {
        before.store.flush(T0 + 1).unwrap();
        as_central(before)
    }

    /// The same, with what its store has now.
    fn as_central(before: Host) -> Central {
        let Host { team, store, clock, projects, .. } = before;
        let members = ["central", "lap", "air", "studio"].map(String::from).into();
        let mut studio = Central { _team: team, store, clock, members, projects, ..Central::new() };
        studio.start(T0 + 1);
        studio
    }

    /// [`a_former_member`], `change` made on lap since studio's first round
    /// of its own wiki, as moonlet 0.2.21 left it: the head does not say it
    /// had the version changed, and studio's daemon starts again.
    fn a_stuck_former_member(change: impl FnOnce(&mut Host)) -> (Central, Host, Host) {
        let (mut studio, mut lap, air) = a_former_member();
        let old = studio.head.files["team/naming.md"].stamp.clone();
        studio.own_round(T0 + 2);
        change(&mut lap);
        lap.round(&mut studio, T0 + 3).unwrap();
        studio.head.seen.remove(&old);
        studio.store.keep_head(&studio.head).unwrap();
        studio.head = studio.store.load(&mut studio.clock, T0 + 3, &studio.purges).unwrap();
        studio.restart_own();
        (studio, lap, air)
    }

    /// The texts set aside, as the central host holds them.
    fn texts_set_aside(c: &Central) -> Vec<String> {
        let copies = c.head.files.iter().filter(|(path, _)| path.starts_with("conflicts/"));
        copies.map(|(_, v)| String::from_utf8(c.store.get(&v.blob.unwrap()).unwrap()).unwrap()).collect()
    }

    /// X142: a central host stuck so already goes on at its next round, and
    /// what was written on it meanwhile reaches the members.
    #[test]
    fn a_central_host_stuck_on_a_page_from_its_time_as_a_member_goes_on_with_its_edits() {
        let (mut studio, mut lap, _) = a_stuck_former_member(|lap| lap.write("team/naming.md", "snake_case, always"));
        studio.write("team/new.md", "written on studio");
        studio.own_round(T0 + 4);
        lap.round(&mut studio, T0 + 5).unwrap();
        assert_eq!(studio.page("team/naming.md").as_deref(), Some("snake_case, always"));
        assert_eq!(lap.page("team/new.md").as_deref(), Some("written on studio"));
        assert_eq!(texts_set_aside(&studio), Vec::<String>::new());
    }

    /// X142: the same where the old page lost to one made apart, on a Mac
    /// set up anew, and is kept as a copy set aside.
    #[test]
    fn a_central_host_stuck_on_a_page_that_is_set_aside_goes_on() {
        let (mut studio, _, _) = a_stuck_former_member(|lap| {
            *lap = Host::new("lap");
            lap.write("team/naming.md", "made apart");
        });
        studio.own_round(T0 + 4);
        assert!(studio.page("team/naming.md").unwrap().ends_with("\nmade apart"));
        assert_eq!(texts_set_aside(&studio), ["kebab-case"]);
    }

    /// X142: the page changed was edited on the stuck host too: a change on
    /// two hosts as any other, neither text lost.
    #[test]
    fn an_edit_of_the_page_a_central_host_was_stuck_on_meets_the_members_edit() {
        let (mut studio, _, _) = a_stuck_former_member(|lap| lap.write("team/naming.md", "snake_case, always"));
        studio.write("team/naming.md", "studio's edit");
        studio.own_round(T0 + 4);
        assert!(studio.page("team/naming.md").unwrap().ends_with("\nstudio's edit"));
        assert_eq!(texts_set_aside(&studio), ["snake_case, always"]);
    }

    /// X142: an edit on the new central host between two of its rounds
    /// reaches the members, on a page from its time as a member too.
    #[test]
    fn an_edit_between_two_rounds_of_a_former_member_reaches_the_members() {
        let (mut studio, mut lap, _) = a_former_member();
        studio.own_round(T0 + 2);
        studio.write("team/naming.md", "studio's edit");
        studio.own_round(T0 + 3);
        lap.round(&mut studio, T0 + 4).unwrap();
        assert_eq!(lap.page("team/naming.md").as_deref(), Some("studio's edit"));
        assert_eq!(texts_set_aside(&studio), Vec::<String>::new());
    }

    /// X142: a third Mac that still has the version changed gets its whole
    /// offer through once the stuck host went on.
    #[test]
    fn a_member_that_still_has_the_old_page_of_a_stuck_central_host_gets_its_offer_through() {
        let (mut studio, mut lap, mut air) = a_stuck_former_member(|lap| lap.write("team/naming.md", "snake_case, always"));
        let _ = studio.try_own_round(T0 + 4);
        air.write("team/air.md", "written on air");
        air.round(&mut studio, T0 + 5).unwrap();
        lap.round(&mut studio, T0 + 6).unwrap();
        assert_eq!(air.page("team/naming.md").as_deref(), Some("snake_case, always"));
        assert_eq!(lap.page("team/air.md").as_deref(), Some("written on air"));
        assert_eq!(texts_set_aside(&studio), Vec::<String>::new());
    }

    /// X142: the same where the page changed before the new central host's
    /// first round of its own wiki.
    #[test]
    fn a_member_that_still_has_a_page_changed_before_the_new_central_hosts_first_round_is_not_refused() {
        let (mut studio, mut lap, mut air) = a_former_member();
        lap.write("team/naming.md", "snake_case, always");
        lap.round(&mut studio, T0 + 2).unwrap();
        air.write("team/air.md", "written on air");
        air.round(&mut studio, T0 + 3).unwrap();
        lap.round(&mut studio, T0 + 4).unwrap();
        assert_eq!(air.page("team/naming.md").as_deref(), Some("snake_case, always"));
        assert_eq!(lap.page("team/air.md").as_deref(), Some("written on air"));
    }

    /// X142: a page a member changed before the new central host's first
    /// round of its own wiki keeps the member's text.
    #[test]
    fn a_page_changed_before_the_new_central_hosts_first_round_keeps_the_change() {
        let (mut studio, mut lap, _) = a_former_member();
        lap.write("team/naming.md", "snake_case, always");
        lap.round(&mut studio, T0 + 2).unwrap();
        studio.own_round(T0 + 3);
        assert_eq!(studio.page("team/naming.md").as_deref(), Some("snake_case, always"));
        assert_eq!(texts_set_aside(&studio), Vec::<String>::new());
    }

    /// X142: a page a member deleted before that round comes back on no
    /// host.
    #[test]
    fn a_page_deleted_before_the_new_central_hosts_first_round_comes_back_on_no_host() {
        let (mut studio, mut lap, mut air) = a_former_member();
        std::fs::remove_file(lap.shared().join("wiki/team/naming.md")).unwrap();
        lap.round(&mut studio, T0 + 2).unwrap();
        studio.own_round(T0 + 3);
        air.round(&mut studio, T0 + 4).unwrap();
        lap.round(&mut studio, T0 + 5).unwrap();
        assert_eq!([studio.page("team/naming.md"), air.page("team/naming.md"), lap.page("team/naming.md")], [None, None, None]);
        assert_eq!(texts_set_aside(&studio), Vec::<String>::new());
    }

    /// X142 7b: a line a member removed from the index before that round
    /// stays removed.
    #[test]
    fn an_index_line_removed_before_the_new_central_hosts_first_round_stays_removed() {
        let (mut studio, mut lap, _) = a_former_member_with("index.md", "- [A](team/a.md)\n- [B](team/b.md)\n");
        lap.write("index.md", "- [A](team/a.md)\n");
        lap.round(&mut studio, T0 + 2).unwrap();
        studio.own_round(T0 + 3);
        lap.round(&mut studio, T0 + 4).unwrap();
        assert_eq!([studio.page("index.md"), lap.page("index.md")].map(Option::unwrap), ["- [A](team/a.md)\n", "- [A](team/a.md)\n"]);
    }

    /// X142: the same as for a page changed where the new central host was
    /// one before, and has its record from then.
    #[test]
    fn a_page_changed_before_the_first_round_of_a_central_host_again_keeps_the_change() {
        let (mut studio, mut lap) = a_central_host_again();
        lap.write("team/naming.md", "the third text");
        lap.round(&mut studio, T0 + 2).unwrap();
        studio.own_round(T0 + 3);
        assert_eq!(studio.page("team/naming.md").as_deref(), Some("the third text"));
        assert_eq!(texts_set_aside(&studio), Vec::<String>::new());
    }

    /// X142: an edit made on the new central host's own disk before that
    /// round meets a member's as any change on two hosts: both texts stay.
    #[test]
    fn an_edit_on_the_new_central_hosts_disk_before_its_first_round_loses_neither_text() {
        let (mut studio, mut lap, _) = a_former_member();
        studio.write("team/naming.md", "studio's edit");
        lap.write("team/naming.md", "snake_case, always");
        lap.round(&mut studio, T0 + 2).unwrap();
        studio.own_round(T0 + 3);
        assert!(studio.page("team/naming.md").unwrap().ends_with("\nstudio's edit"));
        assert_eq!(texts_set_aside(&studio), ["snake_case, always"]);
    }

    /// Hosts lap, air and studio, members of mini, each with the pages of
    /// [`PAGES`].
    fn members_with_pages() -> (Host, Host, Host) {
        members_of_mini().1
    }

    /// The same, with mini.
    fn members_of_mini() -> (Central, (Host, Host, Host)) {
        let mut mini = Central::new();
        mini.members.extend(["air", "studio"].map(String::from));
        for (path, text) in PAGES {
            mini.write(path, text);
        }
        mini.own_round(T0);
        let mut hosts = ["lap", "air", "studio"].map(Host::new);
        for host in &mut hosts {
            host.round(&mut mini, T0).unwrap();
        }
        (mini, hosts.into())
    }

    /// Every host's texts of [`PAGES`] after two rounds of each, studio the
    /// central host.
    fn pages_after_rounds(studio: &mut Central, lap: &mut Host, air: &mut Host, from: u64) -> [Vec<Option<String>>; 3] {
        for at in [from, from + 10] {
            for host in [&mut *lap, &mut *air] {
                host.round(studio, at).unwrap();
            }
            studio.own_round(at + 1);
        }
        assert_eq!(texts_set_aside(studio), Vec::<String>::new());
        let paths = PAGES.map(|(path, _)| path);
        [paths.map(|p| studio.page(p)).into(), paths.map(|p| lap.page(p)).into(), paths.map(|p| air.page(p)).into()]
    }

    fn texts(of: [Option<&str>; 3]) -> [Vec<Option<String>>; 3] {
        let one: Vec<_> = of.map(|t| t.map(str::to_string)).into();
        [one.clone(), one.clone(), one]
    }

    /// X142: a new central host whose wiki folder is gone, or cannot be
    /// listed, at its first round deletes no page.
    #[test]
    fn a_new_central_hosts_wiki_folder_that_is_gone_deletes_no_page() {
        for gone in [no_wiki_folder, an_empty_wiki_folder, a_wiki_folder_a_chat_made] {
            let (mut lap, mut air, before) = members_with_pages();
            gone(&before.shared());
            let mut studio = now_central(before);
            assert_eq!(pages_after_rounds(&mut studio, &mut lap, &mut air, T0 + 2), texts([Some("# Wiki\n"), Some("a\n"), Some("b\n")]));
        }
    }

    /// X142: the same where the pages are written there again only in part:
    /// at its first round, or at its last one as a member.
    #[test]
    fn a_new_central_hosts_wiki_folder_written_again_in_part_deletes_no_page() {
        let stopped = |round: &mut dyn FnMut()| std::panic::catch_unwind(std::panic::AssertUnwindSafe(round)).is_err();
        for (as_member, cut) in each_way(2) {
            let mut mini = Central::new();
            mini.members.extend(["air", "studio"].map(String::from));
            for (path, text) in PAGES {
                mini.write(path, text);
            }
            mini.own_round(T0);
            let [mut lap, mut air, mut before] = ["lap", "air", "studio"].map(Host::new);
            for host in [&mut lap, &mut air, &mut before] {
                host.round(&mut mini, T0).unwrap();
            }
            before.store.flush(T0).unwrap();
            no_wiki_folder(&before.shared());
            let mut studio = if as_member {
                before.cut = Some(cut);
                assert_eq!(stopped(&mut || drop(before.round(&mut mini, T0 + 1).unwrap())), matches!(cut, Cut::Stop(_)));
                now_central(before)
            } else {
                let mut studio = now_central(before);
                studio.cut = Some(cut);
                assert_eq!(stopped(&mut || drop(studio.own_round(T0 + 1))), matches!(cut, Cut::Stop(_)));
                studio.cut = None;
                studio
            };
            if matches!(cut, Cut::Stop(_)) {
                studio.start(T0 + 2);
            }
            let all = pages_after_rounds(&mut studio, &mut lap, &mut air, T0 + 3);
            assert_eq!(all, texts([Some("# Wiki\n"), Some("a\n"), Some("b\n")]), "{cut:?}, as a member: {as_member}");
        }
    }

    #[test]
    fn a_new_central_host_that_cannot_list_a_wiki_folder_deletes_no_page() {
        use std::os::unix::fs::PermissionsExt;
        let (mut lap, mut air, before) = members_with_pages();
        let mut studio = now_central(before);
        let team = studio.shared().join("wiki/team");
        std::fs::set_permissions(&team, std::fs::Permissions::from_mode(0o000)).unwrap();
        let stopped = studio.try_own_round(T0 + 2).err();
        air.round(&mut studio, T0 + 3).unwrap();
        std::fs::set_permissions(&team, std::fs::Permissions::from_mode(0o700)).unwrap();
        assert_eq!(stopped.map(|e| e.to_string()).as_deref(), Some("a folder of the wiki cannot be listed"));
        assert_eq!(pages_after_rounds(&mut studio, &mut lap, &mut air, T0 + 4), texts([Some("# Wiki\n"), Some("a\n"), Some("b\n")]));
    }

    /// X142: with a night's in place of its record as a member, or one from
    /// before a record named the projects, a page missing from the new central host's disk is written
    /// there again, not deleted.
    #[test]
    fn a_page_missing_where_a_new_central_host_has_no_whole_record_is_written_again() {
        type Lose = fn(&mut Host);
        let cases: [(&str, Lose); 3] = [
            ("no record, a night", |h| {
                h.store.save_night(&h.seen.record(&h.mine), "2026-12-01").unwrap();
                std::fs::remove_file(h.store.dir().join("head.json")).unwrap();
            }),
            ("not read, a night", |h| {
                h.store.save_night(&h.seen.record(&h.mine), "2026-12-01").unwrap();
                std::fs::write(h.store.dir().join("head.json"), b"{").unwrap();
            }),
            ("no projects", |h| h.store.keep_head(&Head { files: h.mine.clone(), ..Head::default() }).unwrap()),
        ];
        for (case, lose) in cases {
            let (mut lap, mut air, mut before) = members_with_pages();
            before.store.flush(T0 + 1).unwrap();
            lose(&mut before);
            std::fs::remove_file(before.shared().join("wiki/team/b.md")).unwrap();
            let mut studio = as_central(before);
            assert_eq!(pages_after_rounds(&mut studio, &mut lap, &mut air, T0 + 2), texts([Some("# Wiki\n"), Some("a\n"), Some("b\n")]), "{case}");
        }
    }

    /// X142: with no record at all it deletes no page either.
    #[test]
    fn a_new_central_host_with_no_record_deletes_no_page() {
        let (mut lap, mut air, mut before) = members_with_pages();
        before.store.flush(T0 + 1).unwrap();
        std::fs::remove_file(before.store.dir().join("head.json")).unwrap();
        std::fs::remove_file(before.shared().join("wiki/team/b.md")).unwrap();
        let mut studio = as_central(before);
        for at in [T0 + 2, T0 + 10] {
            studio.own_round(at);
            // Refused or not: who takes the pages over is another matter.
            let _ = (lap.round(&mut studio, at + 1), air.round(&mut studio, at + 2));
        }
        for host in [&lap, &air] {
            assert_eq!(PAGES.map(|(path, _)| host.page(path)).map(Option::unwrap), ["# Wiki\n", "a\n", "b\n"]);
        }
    }

    /// X142: what a teammate changed or deleted on the new central host
    /// while it was a member, not sent yet, goes out as that change.
    #[test]
    fn an_edit_and_a_delete_a_new_central_host_had_not_sent_go_out() {
        let (mut lap, mut air, before) = members_with_pages();
        before.write("team/a.md", "a, edited\n");
        std::fs::remove_file(before.shared().join("wiki/team/b.md")).unwrap();
        let mut studio = now_central(before);
        assert_eq!(pages_after_rounds(&mut studio, &mut lap, &mut air, T0 + 2), texts([Some("# Wiki\n"), Some("a, edited\n"), None]));
    }

    /// X142: a new central host stopped before its first round, before or
    /// after it took a member's offer, or between its two files, goes on as
    /// one that was not.
    #[test]
    fn a_new_central_host_stopped_before_its_first_round_brings_no_deleted_page_back() {
        for stopped in ["before an offer", "between its files", "after an offer"] {
            let (mut lap, mut air, mut before) = members_with_pages();
            before.store.flush(T0 + 1).unwrap();
            let head = before.store.dir().join("head.json");
            let as_member = std::fs::read(&head).unwrap();
            let mut studio = as_central(before);
            if stopped == "between its files" {
                std::fs::write(&head, as_member).unwrap();
            }
            std::fs::remove_file(lap.shared().join("wiki/team/b.md")).unwrap();
            if stopped == "after an offer" {
                lap.round(&mut studio, T0 + 2).unwrap();
                studio.store.keep_head(&studio.head).unwrap();
            }
            studio.start(T0 + 3);
            assert_eq!(pages_after_rounds(&mut studio, &mut lap, &mut air, T0 + 4), texts([Some("# Wiki\n"), Some("a\n"), None]), "{stopped}");
        }
    }

    /// studio, its wiki folder gone, stops in its last round as a member
    /// before it writes `team/a.md`, which lap changed meanwhile. That page
    /// is `there` on its disk as it becomes the central host.
    fn stopped_before_a_change(there: &str) -> (Central, Host, Host) {
        let (mut mini, (mut lap, mut air, mut before)) = members_of_mini();
        lap.write("team/a.md", "a, from lap\n");
        lap.round(&mut mini, T0 + 1).unwrap();
        air.round(&mut mini, T0 + 1).unwrap();
        before.store.flush(T0 + 1).unwrap();
        no_wiki_folder(&before.shared());
        before.cut = Some(Cut::Stop(1));
        assert!(std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| before.round(&mut mini, T0 + 2))).is_err());
        before.write("team/a.md", there);
        (now_central(before), lap, air)
    }

    /// X142: an edit made there meets lap's text, never written there, as
    /// one made at once: both are kept.
    #[test]
    fn an_edit_on_a_new_central_host_stopped_as_a_member_keeps_a_text_not_written_yet() {
        let (mut studio, mut lap, mut air) = stopped_before_a_change("a, from studio\n");
        for at in [T0 + 3, T0 + 13] {
            studio.own_round(at);
            lap.round(&mut studio, at + 1).unwrap();
            air.round(&mut studio, at + 2).unwrap();
        }
        for page in [studio.page("team/a.md"), lap.page("team/a.md"), air.page("team/a.md")] {
            assert!(page.as_ref().is_some_and(|a| a.ends_with("a, from studio\n")), "{page:?}");
        }
        assert_eq!([studio.page("team/b.md"), lap.page("team/b.md"), air.page("team/b.md")], some(["b\n"; 3]));
        assert_eq!(texts_set_aside(&studio), ["a, from lap\n"]);
    }

    /// X142: its old text put back there, as with the folder from the Trash,
    /// is no change: lap's text is written over it on studio too.
    #[test]
    fn an_old_page_put_back_on_a_new_central_host_stopped_as_a_member_is_no_edit() {
        let (mut studio, mut lap, mut air) = stopped_before_a_change("a\n");
        let all = pages_after_rounds(&mut studio, &mut lap, &mut air, T0 + 3);
        assert_eq!(all, texts([Some("# Wiki\n"), Some("a, from lap\n"), Some("b\n")]));
        assert_eq!(texts_set_aside(&studio), Vec::<String>::new());
    }

    /// X142: a central host again, its own record from then naming the same
    /// pages as its record as a member: those not written there again in its
    /// last round as a member are no deletes.
    #[test]
    fn a_central_host_again_stopped_as_a_member_deletes_no_page() {
        for cut in [Cut::Stop(0), Cut::Stop(1), Cut::Stop(2), Cut::NoRoom(1)] {
            let (mut mini, (mut lap, mut air, mut before)) = members_of_mini();
            before.store.save_own(&before.seen.record(&before.mine)).unwrap();
            before.store.flush(T0 + 1).unwrap();
            no_wiki_folder(&before.shared());
            before.cut = Some(cut);
            let round = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| drop(before.round(&mut mini, T0 + 2).unwrap())));
            assert_eq!(round.is_err(), matches!(cut, Cut::Stop(_)));
            let mut studio = now_central(before);
            let all = pages_after_rounds(&mut studio, &mut lap, &mut air, T0 + 3);
            assert_eq!(all, texts([Some("# Wiki\n"), Some("a\n"), Some("b\n")]), "{cut:?}");
        }
    }

    /// X142 6c: an empty index a chat's start made, which the new central
    /// host could not write again, at its first round or at its last one as
    /// a member, is no edit.
    #[test]
    fn an_empty_index_on_a_new_central_host_is_no_edit_when_it_could_not_be_written() {
        for as_member in [false, true] {
            let (mut mini, (mut lap, mut air, mut before)) = members_of_mini();
            let wiki = before.shared().join("wiki");
            a_wiki_folder_a_chat_made(&before.shared());
            chmod(&wiki, 0o500);
            let mut studio = if as_member {
                before.round(&mut mini, T0 + 1).unwrap();
                now_central(before)
            } else {
                let mut studio = now_central(before);
                studio.own_round(T0 + 2);
                studio
            };
            chmod(&wiki, 0o700);
            assert_eq!([studio.page("index.md").as_deref(), studio.page("team/a.md").as_deref()], [Some(""), Some("a\n")]);
            let all = pages_after_rounds(&mut studio, &mut lap, &mut air, T0 + 3);
            assert_eq!(all, texts([Some("# Wiki\n"), Some("a\n"), Some("b\n")]), "as a member: {as_member}");
        }
    }

    /// The central host `mini`, a member of another from now on, with what
    /// its store kept.
    fn now_a_member(c: Central) -> Host {
        let Central { _team: team, mut store, head, mut clock, projects, .. } = c;
        store.keep_head(&head).unwrap();
        let (mine, seen) = load_mine(&store, &mut clock, T0 + 3).unwrap();
        Host { team, store, clock, mine, seen, projects, ..Host::new("central") }
    }

    /// A round of `host` with `c`, done again with every text when `c` lacks
    /// one, as the daemon does.
    fn round_again(host: &mut Host, c: &mut Central, at: u64) -> Result<(), Refused> {
        let first = host.round(c, at).map(|_| ());
        host.every_blob = first == Err(Refused::MissingBlob);
        if host.every_blob { host.round(c, at).map(|_| ()) } else { first }
    }

    /// X142: a central host made a member before its own round wrote a
    /// member's change to its wiki: the change stands.
    #[test]
    fn a_central_host_made_a_member_before_its_own_round_undoes_no_change() {
        let (mut mini, (mut lap, _, before)) = members_of_mini();
        mini.own_round(T0 + 1);
        lap.write("team/a.md", "changed on lap");
        lap.round(&mut mini, T0 + 2).unwrap();
        let (mut studio, mut mini) = (now_central(before), now_a_member(mini));
        for at in [T0 + 4, T0 + 14] {
            round_again(&mut lap, &mut studio, at).unwrap();
            round_again(&mut mini, &mut studio, at + 1).unwrap();
        }
        lap.round(&mut studio, T0 + 24).unwrap();
        assert_eq!([lap.page("team/a.md"), mini.page("team/a.md")], ["changed on lap"; 2].map(|t| Some(t.to_string())));
        assert_eq!(texts_set_aside(&studio), Vec::<String>::new());
    }

    /// X142: a Mac away as a page was changed, and since then the central
    /// host is another: what it still has of the page, its own text or
    /// another's, is old news there. It gets the change, its other edits go
    /// out, and nothing is set aside.
    #[test]
    fn a_mac_one_change_behind_as_the_central_host_changes_is_not_refused() {
        let (mut mini, (mut lap, mut air, mut before)) = members_of_mini();
        air.write("team/air.md", "from air");
        for host in [&mut air, &mut lap] {
            host.round(&mut mini, T0 + 1).unwrap();
        }
        for page in ["team/a.md", "team/air.md"] {
            lap.write(page, "changed on lap");
        }
        for host in [&mut lap, &mut before] {
            host.round(&mut mini, T0 + 2).unwrap();
        }
        let mut studio = now_central(before);
        air.write("team/b.md", "b, changed on air");
        for at in [T0 + 3, T0 + 13] {
            air.round(&mut studio, at).unwrap();
            lap.round(&mut studio, at + 1).unwrap();
            studio.own_round(at + 2);
        }
        for host in [&air, &lap] {
            assert_eq!(["team/a.md", "team/air.md", "team/b.md"].map(|p| host.page(p)), some(["changed on lap", "changed on lap", "b, changed on air"]));
        }
        assert_eq!(texts_set_aside(&studio), Vec::<String>::new());
    }

    /// X142: the same where the version it still has lost to one made at
    /// once: the new central host has it as a copy set aside.
    #[test]
    fn a_mac_with_a_version_set_aside_as_the_central_host_changes_is_not_refused() {
        let (mut mini, (mut lap, mut air, mut before)) = members_of_mini();
        lap.write("team/a.md", "changed on lap");
        for host in [&mut lap, &mut air] {
            host.round(&mut mini, T0 + 1).unwrap();
        }
        before.write("team/a.md", "changed on studio");
        before.round(&mut mini, T0 + 2).unwrap();
        let mut studio = now_central(before);
        for at in [T0 + 3, T0 + 13] {
            for host in [&mut air, &mut lap] {
                round_again(host, &mut studio, at).unwrap();
            }
        }
        assert!(air.page("team/a.md").unwrap().ends_with("\nchanged on studio"));
        assert_eq!(texts_set_aside(&studio), ["changed on lap"]);
    }

    /// X142: a page made and then changed on one Mac while the next central
    /// host was away stays a page of every wiki.
    #[test]
    fn a_page_made_and_changed_before_the_central_host_changes_stays_in_every_wiki() {
        let (mut mini, (mut lap, mut air, before)) = members_of_mini();
        for (text, at) in [("made", T0 + 1), ("changed", T0 + 2)] {
            lap.write("team/new.md", text);
            lap.round(&mut mini, at).unwrap();
        }
        let mut studio = now_central(before);
        for at in [T0 + 4, T0 + 14] {
            round_again(&mut lap, &mut studio, at).unwrap();
            studio.own_round(at + 1);
            round_again(&mut air, &mut studio, at + 2).unwrap();
        }
        assert_eq!([studio.page("team/new.md"), lap.page("team/new.md"), air.page("team/new.md")], some(["changed"; 3]));
    }

    /// X142: a page deleted over 30 days ago and written again on a Mac that
    /// was away since is a page of every wiki.
    #[test]
    fn a_page_written_again_over_30_days_after_its_delete_is_in_every_wiki() {
        let (mut mini, (mut lap, mut air, _)) = members_of_mini();
        std::fs::remove_file(lap.shared().join("wiki/team/a.md")).unwrap();
        lap.round(&mut mini, T0 + 1).unwrap();
        air.round(&mut mini, T0 + 2).unwrap();
        mini.own_round(T0 + 3);
        let later = T0 + 31 * 86_400_000;
        crate::synced_folder::prune(&mut mini.head, later);
        air.write("team/a.md", "written again");
        for at in [later, later + 10] {
            air.round(&mut mini, at).unwrap();
            mini.own_round(at + 1);
            lap.round(&mut mini, at + 2).unwrap();
        }
        assert_eq!([mini.page("team/a.md"), lap.page("team/a.md"), air.page("team/a.md")], some(["written again"; 3]));
    }

    /// `page` removed for good on `c`, up to `at`.
    fn purge_up_to(c: &mut Central, page: &str, at: u64) {
        c.purges = Purges::new([Purge::new("wiki", "ws-1", page, stamp(at, 0, "studio"))]);
        c.store.purge(&mut c.head, &c.purges, &BTreeSet::new()).unwrap();
    }

    /// lap made `team/new.md`, and changed it when `changed`, and air has
    /// it, all while studio was away.
    fn a_page_studio_never_had(changed: bool) -> (Central, Host, Host, Host) {
        let (mut mini, (mut lap, mut air, studio)) = members_of_mini();
        for (text, at) in [("made", T0 + 1), ("changed", T0 + 2)].into_iter().take(1 + usize::from(changed)) {
            lap.write("team/new.md", text);
            lap.round(&mut mini, at).unwrap();
        }
        air.round(&mut mini, T0 + 3).unwrap();
        (mini, lap, air, studio)
    }

    /// X142: a purged page a Mac changed before it heard of the purge comes
    /// back nowhere, on a central host that had it or never did, and not
    /// 31 days later either.
    #[test]
    fn a_change_on_top_of_a_purged_page_brings_it_back_on_no_central_host() {
        for later in [T0 + 20, T0 + 31 * 86_400_000] {
            for (had, changed, edited) in [(true, false, true), (false, false, false), (false, false, true), (false, true, false), (false, true, true)] {
                let page = if had { "team/a.md" } else { "team/new.md" };
                let (mut lap, studio) = if had {
                    let (lap, _, studio) = members_of_mini().1;
                    (lap, studio)
                } else {
                    let (_, lap, _, studio) = a_page_studio_never_had(changed);
                    (lap, studio)
                };
                let mut studio = now_central(studio);
                purge_up_to(&mut studio, page, T0 + 10);
                lap.purges = Some(Purges::default());
                if edited {
                    lap.write(page, "changed since");
                }
                crate::synced_folder::prune(&mut studio.head, later);
                for at in [later, later + 10] {
                    round_again(&mut lap, &mut studio, at).unwrap();
                    studio.own_round(at + 1);
                }
                assert_eq!((studio.page(page), lap.page(page), texts_set_aside(&studio)), (None, None, vec![]), "had {had}, changed {changed}, edited {edited}, {later}");
            }
        }
    }

    /// X142: a page every host has is purged, and a Mac that has not heard
    /// of it changes the page, once or again after a round that was cut
    /// short before the purge or after it: the page comes back nowhere, and
    /// that Mac's own copy goes.
    #[test]
    fn a_purged_page_changed_by_a_mac_that_has_not_heard_comes_back_on_no_host() {
        let cuts = [None, Some((false, Cut::Stop(0))), Some((true, Cut::Stop(0))), Some((false, Cut::NoRoom(0))), Some((true, Cut::NoRoom(0)))];
        for cut in cuts {
            let (mut mini, (mut lap, mut air, _)) = members_of_mini();
            lap.purges = Some(Purges::default());
            // A page for lap to write, so the round has where to stop.
            mini.write("team/other.md", "other");
            mini.own_round(T0 + 1);
            let purge = |mini: &mut Central| purge_up_to(mini, "team/a.md", T0 + 10);
            let before = matches!(cut, Some((true, _)));
            if !before {
                purge(&mut mini);
            }
            lap.write("team/a.md", "v2");
            if let Some((_, cut)) = cut {
                lap.store.flush(T0 + 4).unwrap();
                lap.cut = Some(cut);
                let round = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| lap.round(&mut mini, T0 + 5).unwrap()));
                assert_eq!(round.is_err(), matches!(cut, Cut::Stop(_)), "the round was cut short");
                assert_eq!(lap.page("team/other.md"), None, "the round was cut short");
                lap.cut = None;
                if round.is_err() {
                    (lap.mine, lap.seen) = load_mine(&lap.store, &mut lap.clock, T0 + 6).unwrap();
                }
                if before {
                    purge(&mut mini);
                }
                if matches!(cut, Cut::NoRoom(_)) && !before {
                    // That round took the page off its disk already, so there
                    // is none to change again.
                    assert_eq!(lap.page("team/a.md"), None);
                } else {
                    lap.write("team/a.md", "v3");
                }
            }
            for at in [T0 + 20, T0 + 30] {
                lap.round(&mut mini, at).unwrap();
                mini.own_round(at + 1);
                air.round(&mut mini, at + 2).unwrap();
                assert_eq!([mini.page("team/a.md"), lap.page("team/a.md"), air.page("team/a.md")], [None, None, None], "{cut:?}");
                assert_eq!(texts_set_aside(&mini), Vec::<String>::new(), "{cut:?}");
                // Heard of by the second round.
                lap.purges = None;
            }
            assert_eq!(lap.page("team/other.md").as_deref(), Some("other"));
        }
    }

    /// X142: a Mac's change of a page is with the old central host alone, and
    /// its next one is not sent yet, as the new one, which has the page as it
    /// was before both, purges it. A purge is stamped as the daemon does it,
    /// by the purging host's clock at that moment: the page comes back
    /// nowhere.
    #[test]
    fn a_page_purged_on_a_new_central_host_with_an_older_text_of_it_comes_back_on_no_host() {
        let (mut mini, (mut lap, _, studio)) = members_of_mini();
        lap.write("team/a.md", "v2");
        lap.round(&mut mini, T0 + 2).unwrap();
        let v2 = mini.head.files["team/a.md"].stamp.clone();
        lap.write("team/a.md", "v3");
        let mut studio = now_central(studio);
        assert_eq!(studio.page("team/a.md").as_deref(), Some("a\n"));
        let through = studio.clock.stamp_now(T0 + 10);
        assert!(through > v2);
        studio.purges = Purges::new([Purge::new("wiki", "ws-1", "team/a.md", through)]);
        studio.store.purge(&mut studio.head, &studio.purges, &BTreeSet::new()).unwrap();
        lap.purges = Some(Purges::default());
        for at in [T0 + 20, T0 + 30] {
            round_again(&mut lap, &mut studio, at).unwrap();
            studio.own_round(at + 1);
            assert_eq!((studio.page("team/a.md"), lap.page("team/a.md"), texts_set_aside(&studio)), (None, None, vec![]));
            lap.purges = None;
        }
    }

    /// X142: the same on the central host's own disk, changed since its last
    /// round of its own wiki, before the purge or after it.
    #[test]
    fn a_purged_page_changed_on_the_central_hosts_disk_comes_back_on_no_host() {
        for before in [true, false] {
            let (mut mini, (mut lap, _, _)) = members_of_mini();
            if before {
                mini.write("team/a.md", "v2");
            }
            purge_up_to(&mut mini, "team/a.md", T0 + 10);
            if !before {
                mini.write("team/a.md", "v2");
            }
            for at in [T0 + 20, T0 + 30] {
                mini.own_round(at);
                lap.round(&mut mini, at + 1).unwrap();
                assert_eq!((mini.page("team/a.md"), lap.page("team/a.md"), texts_set_aside(&mini)), (None, None, vec![]), "changed before the purge: {before}");
            }
        }
    }

    /// X142: the same where the page came in before the purge was heard.
    #[test]
    fn a_purge_heard_after_a_page_came_in_removes_it() {
        let (_, mut lap, _, studio) = a_page_studio_never_had(true);
        let mut studio = now_central(studio);
        round_again(&mut lap, &mut studio, T0 + 20).unwrap();
        studio.own_round(T0 + 21);
        assert_eq!(studio.page("team/new.md").as_deref(), Some("changed"));
        purge_up_to(&mut studio, "team/new.md", T0 + 30);
        assert!(!studio.head.files.contains_key("team/new.md"));
        assert_eq!(texts_set_aside(&studio), Vec::<String>::new());
    }

    /// X142: a page made and deleted while the next central host was away
    /// stays deleted, whichever Mac syncs first. Only while the Mac that
    /// deleted it is away is it a page, as the central host knows no better.
    #[test]
    fn a_page_deleted_before_the_central_host_changes_stays_deleted_once_its_mac_syncs() {
        for changed in [false, true] {
            for order in [vec!["air", "lap"], vec!["lap", "air"], vec!["lap"]] {
                let (mut mini, mut lap, mut air, studio) = a_page_studio_never_had(changed);
                std::fs::remove_file(air.shared().join("wiki/team/new.md")).unwrap();
                air.round(&mut mini, T0 + 5).unwrap();
                let mut studio = now_central(studio);
                for at in [T0 + 20, T0 + 30] {
                    for name in &order {
                        round_again(if *name == "air" { &mut air } else { &mut lap }, &mut studio, at).unwrap();
                    }
                    studio.own_round(at + 5);
                }
                let there = (order == ["lap"]).then(|| if changed { "changed" } else { "made" }.to_string());
                assert_eq!((studio.page("team/new.md"), texts_set_aside(&studio)), (there, vec![]), "changed {changed}, {order:?}");
            }
        }
    }

    /// X142: a page a former member, central host since before 0.2.22, could
    /// not write yet is written later too: its head, quiet for 30 days, is
    /// taken for no member's record, so its old text is not offered.
    #[test]
    fn a_page_a_former_member_from_before_could_not_write_is_written_after_quiet_days() {
        let (mut lap, _, before) = members_with_pages();
        let mut studio = now_central(before);
        studio.own_round(T0 + 2);
        lap.write("team/a.md", "a, changed\n");
        lap.round(&mut studio, T0 + 3).unwrap();
        // Its head as 0.2.21 left it, naming the projects still.
        studio.store.keep_head(&Head { projects: Some(BTreeSet::new()), ..studio.head.clone() }).unwrap();
        studio.start(T0 + 4);
        let team = studio.shared().join("wiki/team");
        chmod(&team, 0o500);
        let skipped = studio.own_round(T0 + 5).skipped;
        chmod(&team, 0o700);
        assert_eq!((skipped, studio.page("team/a.md").as_deref()), (1, Some("a\n")));
        let later = T0 + 31 * 86_400_000;
        crate::synced_folder::prune(&mut studio.head, later);
        studio.store.keep_head(&studio.head).unwrap();
        studio.start(later);
        studio.own_round(later + 1);
        assert_eq!(studio.page("team/a.md").as_deref(), Some("a, changed\n"));
        assert_eq!(texts_set_aside(&studio), Vec::<String>::new());
    }

    /// X142: a page a former member could not write as it did not know the
    /// project, written by its own rounds as the central host before 0.2.22
    /// and deleted there since, is deleted.
    #[test]
    fn a_page_a_former_member_from_before_wrote_and_deleted_comes_back_on_no_host() {
        let mut mini = Central::new();
        mini.members.insert("studio".into());
        let (mut lap, mut before) = (Host::new("lap"), Host::new("studio"));
        lap.projects.push("shop".into());
        lap.write("index.md", "# Wiki\n");
        lap.write(SHOP, "shop's page");
        lap.round(&mut mini, T0).unwrap();
        before.round(&mut mini, T0).unwrap();
        let as_member = before.seen.record(&before.mine);
        before.projects.push("shop".into());
        let mut studio = now_central(before);
        studio.own_round(T0 + 2);
        assert_eq!(studio.page(SHOP).as_deref(), Some("shop's page"));
        // Nothing changed the head, so its file is the member's still.
        studio.store.keep_head(&as_member).unwrap();
        std::fs::remove_file(studio.shared().join("wiki").join(SHOP)).unwrap();
        studio.start(T0 + 3);
        studio.own_round(T0 + 4);
        lap.round(&mut studio, T0 + 5).unwrap();
        assert_eq!([studio.page(SHOP), lap.page(SHOP)], [None, None]);
    }

    /// X142: an edit on the central host stands on the text it has, also of
    /// a Mac whose clock is an hour ahead: the text it changed is based on a
    /// later time than the edit.
    #[test]
    fn an_edit_on_the_central_host_stays_after_a_text_of_a_mac_whose_clock_is_ahead() {
        let mut c = Central::new();
        let ahead = T0 + 3_600_000;
        let first = page(stamp(ahead, 0, "lap"), Some(sha(b"first")));
        let second = Version { base: Some(first.stamp.clone()), ..page(stamp(ahead + 1, 0, "lap"), Some(sha(b"second"))) };
        for (v, text) in [(first, b"first".as_slice()), (second, b"second")] {
            c.receive("lap", Manifest::from([("team/a.md".to_string(), v)]), &[text]).unwrap();
        }
        c.own_round(T0 + 1);
        assert_eq!(c.page("team/a.md").as_deref(), Some("second"));
        c.write("team/a.md", "from central");
        c.own_round(T0 + 60_000);
        assert_eq!(c.page("team/a.md").as_deref(), Some("from central"));
        assert_eq!(c.head.files["team/a.md"].blob, Some(sha(b"from central")));
    }

    /// X142 10d: a page the new central host's record names and its disk
    /// never had, as it did not know the project, is written once it does,
    /// not deleted.
    #[test]
    fn a_page_a_new_central_host_never_wrote_is_no_delete() {
        let mut mini = Central::new();
        mini.members.extend(["air", "studio"].map(String::from));
        let (mut lap, mut before) = (Host::new("lap"), Host::new("studio"));
        lap.projects.push("shop".into());
        lap.write("index.md", "# Wiki\n");
        lap.write(SHOP, "shop's page");
        lap.round(&mut mini, T0).unwrap();
        before.round(&mut mini, T0).unwrap();
        assert_eq!(before.page(SHOP), None);
        before.projects.push("shop".into());
        let mut studio = now_central(before);
        studio.own_round(T0 + 2);
        lap.round(&mut studio, T0 + 3).unwrap();
        assert_eq!([studio.page(SHOP), lap.page(SHOP)].map(Option::unwrap), ["shop's page", "shop's page"]);
    }

    /// X142: a central host that was a member before 0.2.22 has a record of
    /// its own wiki already. Its head, quiet for 30 days, looks like a
    /// member's record again; what its own record says of its disk stays.
    #[test]
    fn a_quiet_former_members_own_record_is_kept() {
        let (_, _, mut before) = members_with_pages();
        before.projects.push("shop".into());
        before.write(SHOP, "shop's page");
        let as_member = |c: &Central| Head { projects: Some(["shop".to_string()].into()), seen: BTreeSet::new(), ..c.head.clone() };
        let mut studio = now_central(before);
        studio.own_round(T0 + 2);
        // The project goes, its folder with it, then the daemon restarts.
        studio.projects.clear();
        studio.own_round(T0 + 3);
        std::fs::remove_dir_all(studio.shared().join("wiki/projects/shop")).unwrap();
        studio.store.keep_head(&as_member(&studio)).unwrap();
        studio.start(T0 + 4);
        studio.projects.push("shop".into());
        studio.own_round(T0 + 5);
        assert_eq!(studio.page(SHOP).as_deref(), Some("shop's page"));
    }

    /// X142: a former member that took over up to 0.2.21 has a head that
    /// names its projects still, and offers taken since: it goes on from its
    /// own record, so a change taken before a restart is no edit undone.
    #[test]
    fn a_former_member_that_took_offers_already_goes_on_from_its_own_record() {
        let (mut lap, _, before) = members_with_pages();
        let mut studio = now_central(before);
        studio.own_round(T0 + 2);
        lap.write("team/a.md", "a, changed\n");
        lap.round(&mut studio, T0 + 3).unwrap();
        studio.store.keep_head(&Head { projects: Some(BTreeSet::new()), ..studio.head.clone() }).unwrap();
        studio.start(T0 + 4);
        studio.own_round(T0 + 5);
        assert_eq!(studio.page("team/a.md").as_deref(), Some("a, changed\n"));
        assert_eq!(texts_set_aside(&studio), Vec::<String>::new());
    }

    /// X142: once a former member's rounds have gone through, its head is
    /// taken for a member's record no more, though quiet for 30 days: a
    /// page it could not write is written later, its old text not offered.
    #[test]
    fn a_page_a_quiet_former_member_could_not_write_is_written_later() {
        use std::os::unix::fs::PermissionsExt;
        let (mut lap, _, before) = members_with_pages();
        let mut studio = now_central(before);
        studio.own_round(T0 + 2);
        lap.write("team/a.md", "a, changed\n");
        lap.round(&mut studio, T0 + 3).unwrap();
        let team = studio.shared().join("wiki/team");
        std::fs::set_permissions(&team, std::fs::Permissions::from_mode(0o500)).unwrap();
        let skipped = studio.own_round(T0 + 4).skipped;
        std::fs::set_permissions(&team, std::fs::Permissions::from_mode(0o700)).unwrap();
        assert_eq!((skipped, studio.page("team/a.md").as_deref()), (1, Some("a\n")));
        let later = T0 + 31 * 86_400_000;
        crate::synced_folder::prune(&mut studio.head, later);
        studio.store.keep_head(&studio.head).unwrap();
        studio.start(later);
        studio.own_round(later + 1);
        assert_eq!(studio.page("team/a.md").as_deref(), Some("a, changed\n"));
        assert_eq!(texts_set_aside(&studio), Vec::<String>::new());
    }

    /// X142: a page deleted on a member leaves the stuck host too, and no
    /// host that still has it brings it back.
    #[test]
    fn a_page_deleted_while_a_central_host_was_stuck_on_it_comes_back_on_no_host() {
        let (mut studio, mut lap, mut air) = a_stuck_former_member(|lap| std::fs::remove_file(lap.shared().join("wiki/team/naming.md")).unwrap());
        studio.own_round(T0 + 4);
        air.round(&mut studio, T0 + 5).unwrap();
        studio.own_round(T0 + 6);
        lap.round(&mut studio, T0 + 7).unwrap();
        assert_eq!([studio.page("team/naming.md"), air.page("team/naming.md"), lap.page("team/naming.md")], [None, None, None]);
        assert_eq!(texts_set_aside(&studio), Vec::<String>::new());
    }

    /// X142: nor does a purged one come back.
    #[test]
    fn a_page_purged_while_a_central_host_was_stuck_on_it_comes_back_on_no_host() {
        let (mut studio, mut lap, mut air) = a_stuck_former_member(|lap| lap.write("team/naming.md", "snake_case, always"));
        studio.purges = Purges::new([Purge::new("wiki", "ws-1", "team/naming.md", stamp(T0 + 4, 0, "studio"))]);
        studio.store.purge(&mut studio.head, &studio.purges, &BTreeSet::new()).unwrap();
        studio.own_round(T0 + 5);
        air.round(&mut studio, T0 + 6).unwrap();
        studio.own_round(T0 + 7);
        lap.round(&mut studio, T0 + 8).unwrap();
        assert_eq!([studio.page("team/naming.md"), air.page("team/naming.md"), lap.page("team/naming.md")], [None, None, None]);
        assert!(!studio.head.files.contains_key("team/naming.md"));
    }

    /// studio was the central host once before it was a member, and is again
    /// now: its record from then names the first text of `team/naming.md`,
    /// its disk has the second, as lap's.
    fn a_central_host_again() -> (Central, Host) {
        let mut mini = Central::new();
        mini.members.insert("studio".into());
        let (mut lap, mut before) = (Host::new("lap"), Host::new("studio"));
        mini.write("team/naming.md", "the first text");
        mini.own_round(T0);
        before.round(&mut mini, T0).unwrap();
        before.store.save_own(&before.seen.record(&before.mine)).unwrap();
        mini.write("team/naming.md", "the second text");
        mini.own_round(T0 + 1);
        before.round(&mut mini, T0 + 1).unwrap();
        lap.round(&mut mini, T0 + 1).unwrap();
        (now_central(before), lap)
    }

    /// X142: a record from an earlier time as the central host brings no old
    /// text back, and the text taken as a member since is not lost.
    #[test]
    fn an_old_record_from_an_earlier_time_as_central_host_brings_no_old_text_back() {
        let (mut studio, mut lap) = a_central_host_again();
        studio.own_round(T0 + 2);
        assert_eq!(studio.page("team/naming.md").as_deref(), Some("the second text"));
        lap.write("team/naming.md", "the third text");
        lap.round(&mut studio, T0 + 3).unwrap();
        studio.own_round(T0 + 4);
        assert_eq!(studio.page("team/naming.md").as_deref(), Some("the third text"));
        assert_eq!(texts_set_aside(&studio), Vec::<String>::new());
    }

    /// X142: the head was read from a night and lacks lap's last text, which
    /// the central host's own record still names. Air changed the page from
    /// the text before: lap's is set aside when lap offers it, not lost.
    #[test]
    fn a_text_the_head_lost_is_set_aside_though_the_central_hosts_record_names_it() {
        let mut c = Central::new();
        c.members.insert("air".into());
        let (mut lap, mut air) = (Host::new("lap"), Host::new("air"));
        lap.write("team/naming.md", "the first text");
        lap.round(&mut c, T0).unwrap();
        air.round(&mut c, T0).unwrap();
        c.own_round(T0);
        let night = c.head.clone();
        lap.write("team/naming.md", "lap's text");
        lap.round(&mut c, T0 + 1).unwrap();
        c.own_round(T0 + 2);
        c.head = night;
        air.write("team/naming.md", "air's text");
        air.round(&mut c, T0 + 3).unwrap();
        let _ = c.try_own_round(T0 + 4);
        lap.round(&mut c, T0 + 5).unwrap();
        c.own_round(T0 + 6);
        assert!(c.page("team/naming.md").unwrap().ends_with("\nair's text"));
        assert_eq!(texts_set_aside(&c), ["lap's text"]);
    }

    /// X142: a round with no change writes no head, with a page older than
    /// the 30 days a head keeps stamps too.
    #[test]
    fn rounds_with_no_change_leave_the_head_with_an_old_page_as_it_was() {
        let (mut studio, _, _) = a_former_member();
        let later = T0 + 31 * 86_400_000;
        studio.own_round(later);
        crate::synced_folder::prune(&mut studio.head, later);
        studio.store.keep_head(&studio.head).unwrap();
        let head = std::fs::read(studio.store.dir().join("head.json")).unwrap();
        studio.own_round(later + 1);
        studio.own_round(later + 2);
        assert!(std::fs::read(studio.store.dir().join("head.json")).unwrap() == head, "the head was written again");
    }

    /// X142 6c-central: the central host's teammate and a member edit one
    /// page at once: one edit wins, the other is set aside, nothing lost.
    #[test]
    fn a_central_edit_and_a_member_edit_at_once_end_as_one_winner_and_one_set_aside() {
        let mut c = Central::new();
        let mut lap = Host::new("lap");
        lap.write("team/a.md", "v0");
        lap.round(&mut c, T0).unwrap();
        c.own_round(T0 + 1);
        lap.write("team/a.md", "lap's edit");
        c.write("team/a.md", "central's edit");
        lap.round(&mut c, T0 + 2).unwrap();
        let got = c.own_round(T0 + 3);
        let aside: Vec<Option<Blob>> = got.received.merged.aside.iter().map(|(_, v)| v.blob).collect();
        assert_eq!(aside, [Some(sha(b"lap's edit"))]);
        assert_eq!(c.head.files["team/a.md"].blob, Some(sha(b"central's edit")));
        let copy = c.head.files.keys().find(|p| p.starts_with("conflicts/")).unwrap().clone();
        assert_eq!(c.page("team/a.md"), Some(marked(&copy, "central's edit")));
    }

    /// Two members edit one page at once and both go round; the central
    /// host goes round too. Gives the path of the copy set aside.
    fn two_edits_at_once(c: &mut Central, lap: &mut Host, mini: &mut Host) -> String {
        c.members.insert("mini".into());
        lap.write("team/a.md", "v0");
        lap.round(c, T0).unwrap();
        mini.round(c, T0 + 1).unwrap();
        lap.write("team/a.md", "lap's edit");
        mini.write("team/a.md", "mini's edit");
        lap.round(c, T0 + 2).unwrap();
        mini.round(c, T0 + 3).unwrap();
        lap.round(c, T0 + 4).unwrap();
        c.own_round(T0 + 5);
        c.head.files.keys().find(|p| p.starts_with("conflicts/")).expect("a copy set aside").clone()
    }

    /// X142 7a: a marked page settled on another host that could not be
    /// written once, on a member or the central host, is written at the next
    /// round.
    #[test]
    fn a_marked_page_changed_elsewhere_that_could_not_be_written_once_is_written_next() {
        use std::os::unix::fs::PermissionsExt;
        for on_central in [false, true] {
            let mut c = Central::new();
            let (mut lap, mut mini) = (Host::new("lap"), Host::new("mini"));
            two_edits_at_once(&mut c, &mut lap, &mut mini);
            mini.round(&mut c, T0 + 6).unwrap();
            lap.round(&mut c, T0 + 7).unwrap();
            let shared = if on_central { c.shared() } else { lap.shared() };
            let page = || std::fs::read_to_string(shared.join("wiki/team/a.md")).unwrap();
            assert!(page().starts_with("> **Changed on two hosts.**"));
            mini.write("team/a.md", "settled on mini");
            mini.round(&mut c, T0 + 8).unwrap();
            for (mode, at) in [(0o500, T0 + 9), (0o700, T0 + 20), (0o700, T0 + 30)] {
                std::fs::set_permissions(shared.join("wiki/team"), std::fs::Permissions::from_mode(mode)).unwrap();
                lap.round(&mut c, at).unwrap();
                c.own_round(at + 1);
            }
            mini.round(&mut c, T0 + 40).unwrap();
            assert_eq!([page(), mini.page("team/a.md").unwrap()], ["settled on mini"; 2], "on the central host: {on_central}");
        }
    }

    /// Three hosts that know project `shop`, whose page two members changed
    /// at once: its copy set aside is on every host. Gives the copy's path.
    fn shop_everywhere() -> (Central, Host, Host, String) {
        let mut c = Central::new();
        c.members.insert("mini".into());
        let (mut lap, mut mini) = (Host::new("lap"), Host::new("mini"));
        for projects in [&mut c.projects, &mut lap.projects, &mut mini.projects] {
            projects.push("shop".into());
        }
        lap.write(SHOP, "v0");
        lap.write("team/a.md", "v0");
        lap.round(&mut c, T0).unwrap();
        mini.round(&mut c, T0 + 1).unwrap();
        lap.write(SHOP, "lap's edit");
        mini.write(SHOP, "mini's edit");
        for at in [2, 10] {
            lap.round(&mut c, T0 + at).unwrap();
            mini.round(&mut c, T0 + at + 1).unwrap();
            c.own_round(T0 + at + 2);
        }
        let copy = c.head.files.keys().find(|p| p.starts_with("conflicts/")).expect("a copy set aside").clone();
        (c, lap, mini, copy)
    }

    const SHOP: &str = "projects/shop/a.md";

    /// X142 10d: the central host no longer knows a project that has a page
    /// and a copy set aside: every other page goes on both ways, and the
    /// project's own page between the members that know it.
    #[test]
    fn a_project_the_central_host_no_longer_knows_leaves_every_page_syncing() {
        let (mut c, mut lap, mut mini, _) = shop_everywhere();
        c.projects.clear();
        lap.write("team/a.md", "from lap");
        c.write("team/b.md", "from central");
        lap.write(SHOP, "lap's next");
        c.own_round(T0 + 20);
        lap.round(&mut c, T0 + 21).unwrap();
        mini.round(&mut c, T0 + 22).unwrap();
        c.own_round(T0 + 23);
        assert_eq!(mini.page("team/a.md").as_deref(), Some("from lap"));
        assert_eq!(c.page("team/a.md").as_deref(), Some("from lap"));
        assert_eq!(lap.page("team/b.md").as_deref(), Some("from central"));
        assert_eq!(mini.page("team/b.md").as_deref(), Some("from central"));
        assert_eq!(mini.page(SHOP).as_deref(), Some("lap's next"));
    }

    /// X142 10d: a member that does not know a project takes no page of it
    /// onto its disk and deletes none; once it knows the project, even
    /// after its daemon started again, it has the page as the others do.
    #[test]
    fn a_member_that_learns_a_project_late_gets_its_pages_and_deletes_none() {
        let mut c = Central::new();
        c.members.insert("mini".into());
        let (mut lap, mut mini) = (Host::new("lap"), Host::new("mini"));
        c.projects.push("shop".into());
        lap.projects.push("shop".into());
        lap.write(SHOP, "from lap");
        mini.write("team/a.md", "from mini");
        for at in [0, 10] {
            lap.round(&mut c, T0 + at).unwrap();
            mini.round(&mut c, T0 + at + 1).unwrap();
            c.own_round(T0 + at + 2);
        }
        assert_eq!(mini.page(SHOP), None);
        assert_eq!(lap.page("team/a.md").as_deref(), Some("from mini"));
        mini.restart(T0 + 2_000);
        mini.projects.push("shop".into());
        mini.round(&mut c, T0 + 2_001).unwrap();
        lap.round(&mut c, T0 + 2_002).unwrap();
        c.own_round(T0 + 2_003);
        assert_eq!([mini.page(SHOP), lap.page(SHOP), c.page(SHOP)], [(); 3].map(|()| Some("from lap".to_string())));
    }

    /// X142 10d: a project gone from one host and back there: the page
    /// changed meanwhile elsewhere replaces the old text that host kept,
    /// which is not offered as its edit; no copy is set aside.
    #[test]
    fn a_project_back_on_a_host_takes_what_changed_meanwhile() {
        for central in [false, true] {
            let mut c = Central::new();
            c.members.insert("mini".into());
            let (mut lap, mut mini) = (Host::new("lap"), Host::new("mini"));
            for projects in [&mut c.projects, &mut lap.projects, &mut mini.projects] {
                projects.push("shop".into());
            }
            let all = |c: &mut Central, lap: &mut Host, mini: &mut Host, at: u64| {
                lap.round(c, T0 + at).unwrap();
                mini.round(c, T0 + at + 1).unwrap();
                c.own_round(T0 + at + 2);
            };
            lap.write(SHOP, "v1");
            all(&mut c, &mut lap, &mut mini, 0);
            if central { c.projects.clear() } else { mini.projects.clear() }
            all(&mut c, &mut lap, &mut mini, 10);
            lap.write(SHOP, "v2");
            all(&mut c, &mut lap, &mut mini, 20);
            all(&mut c, &mut lap, &mut mini, 30);
            if central { c.projects.push("shop".into()) } else { mini.projects.push("shop".into()) }
            all(&mut c, &mut lap, &mut mini, 40);
            all(&mut c, &mut lap, &mut mini, 50);
            assert_eq!([mini.page(SHOP), lap.page(SHOP), c.page(SHOP)], [(); 3].map(|()| Some("v2".to_string())), "central: {central}");
            assert!(!c.head.files.keys().any(|p| p.starts_with("conflicts/")), "central: {central}");
        }
    }

    /// X142 10d: a host that stops knowing a project whose page is marked
    /// clears no mark: the marker line it no longer reads was not deleted.
    #[test]
    fn a_project_no_longer_known_clears_no_mark() {
        let (mut c, mut lap, mut mini, copy) = shop_everywhere();
        mini.projects.clear();
        mini.round(&mut c, T0 + 20).unwrap();
        lap.round(&mut c, T0 + 21).unwrap();
        let line = format!("> **Changed on two hosts.** The other version is in `{copy}` in this wiki.");
        assert!(lap.page(SHOP).unwrap().starts_with(&line), "{:?}", lap.page(SHOP));
    }

    /// X142 10d: a purge of a page of a project no host knows any more takes
    /// the page and its copy from every host's disk.
    #[test]
    fn a_purge_reaches_a_page_of_a_project_no_longer_known() {
        for whole in [false, true] {
            let (mut c, mut lap, mut mini, copy) = shop_everywhere();
            for projects in [&mut c.projects, &mut lap.projects, &mut mini.projects] {
                projects.clear();
            }
            c.own_round(T0 + 20);
            lap.round(&mut c, T0 + 21).unwrap();
            let through = stamp(T0 + 30, 0, "central");
            let purge = if whole { Purge::folder("wiki", "ws-1", through) } else { Purge::new("wiki", "ws-1", SHOP, through) };
            c.purges = Purges::new([purge]);
            c.store.purge(&mut c.head, &c.purges, &BTreeSet::new()).unwrap();
            for at in [40, 50] {
                c.own_round(T0 + at);
                lap.round(&mut c, T0 + at + 1).unwrap();
                mini.round(&mut c, T0 + at + 2).unwrap();
            }
            let team = (!whole).then(|| "v0".to_string());
            for (who, page) in [("central", c.page(SHOP)), ("lap", lap.page(SHOP)), ("mini", mini.page(SHOP)), ("central's copy", c.page(&copy)), ("lap's copy", lap.page(&copy)), ("mini's copy", mini.page(&copy))] {
                assert_eq!(page, None, "{who}, whole: {whole}");
            }
            assert_eq!([c.page("team/a.md"), lap.page("team/a.md"), mini.page("team/a.md")], [(); 3].map(|()| team.clone()), "whole: {whole}");
        }
    }

    /// X142 10d: a host whose record of what its disk has is missing (`own`
    /// and `lap` keep it in the file their manifest is in) and that now
    /// knows a project whose page it never wrote: the page is not read as
    /// deleted, and it is written there.
    #[test]
    fn a_missing_record_of_the_disk_never_reads_as_a_delete() {
        let (mut c, mut lap, mut mini) = shop_at_lap_only();
        mini.store.flush(T0 + 2_000).unwrap();
        for file in [mini.store.dir().join("head.json"), c.store.dir().join("own.json")] {
            let mut kept: serde_json::Value = serde_json::from_slice(&std::fs::read(&file).unwrap()).unwrap();
            let kept = kept.as_object_mut().unwrap();
            assert!(kept.remove("behind").is_some() && kept.remove("projects").is_some());
            std::fs::write(&file, serde_json::to_vec(&kept).unwrap()).unwrap();
        }
        shop_learned(&mut c, &mut lap, &mut mini);
    }

    /// X142 10d: a host with no record of what its disk has, whose text of
    /// a page of a project it knows again is an older one: that text is not
    /// taken for an edit of the newer one, and neither is lost.
    #[test]
    fn a_text_of_no_recorded_version_meets_the_heads_and_neither_is_lost() {
        let (mut c, mut lap, mut mini) = shop_at_lap_only();
        mini.store.flush(T0 + 2_000).unwrap();
        let file = mini.store.dir().join("head.json");
        let mut kept: serde_json::Value = serde_json::from_slice(&std::fs::read(&file).unwrap()).unwrap();
        kept.as_object_mut().unwrap().retain(|k, _| k != "behind" && k != "projects");
        std::fs::write(&file, serde_json::to_vec(&kept).unwrap()).unwrap();
        mini.restart(T0 + 2_000);
        mini.write(SHOP, "from before");
        mini.projects.push("shop".into());
        for at in [3_000, 4_000] {
            mini.round(&mut c, T0 + at).unwrap();
            lap.round(&mut c, T0 + at + 1).unwrap();
        }
        let copy = c.head.files.keys().find(|p| p.starts_with("conflicts/")).expect("a copy set aside").clone();
        for (who, host) in [("lap", &lap), ("mini", &mini)] {
            let both = host.page(SHOP).unwrap() + &host.page(&copy).unwrap();
            assert!(both.contains("from lap") && both.contains("from before"), "{who}: {both}");
        }
    }

    /// X142 10d: a host stopped after it wrote a page of a project it just
    /// learned, before its record was: the page, there or not, is neither
    /// read as deleted nor set aside as a change of its own.
    #[test]
    fn a_record_older_than_the_disk_never_reads_as_a_delete() {
        for written in [true, false] {
            let (mut c, mut lap, mut mini) = shop_at_lap_only();
            if written {
                mini.write(SHOP, "from lap");
                c.write(SHOP, "from lap");
            }
            shop_learned(&mut c, &mut lap, &mut mini);
            assert!(!c.head.files.keys().any(|p| p.starts_with("conflicts/")), "written: {written}");
        }
    }

    /// X142 10d: a page of a project removed from a host's disk while the
    /// host did not know the project comes back with it.
    #[test]
    fn a_page_gone_from_the_disk_while_its_project_was_unknown_comes_back() {
        let (mut c, mut lap, mut mini, _) = shop_everywhere();
        mini.projects.clear();
        mini.round(&mut c, T0 + 20).unwrap();
        std::fs::remove_dir_all(mini.shared().join("wiki/projects/shop")).unwrap();
        mini.round(&mut c, T0 + 21).unwrap();
        mini.projects.push("shop".into());
        mini.round(&mut c, T0 + 22).unwrap();
        lap.round(&mut c, T0 + 23).unwrap();
        assert!(mini.page(SHOP).is_some_and(|p| p.ends_with("mini's edit")));
        assert!(lap.page(SHOP).is_some_and(|p| p.ends_with("mini's edit")));
    }

    /// Project `shop` known to `lap` alone, its page in every manifest.
    fn shop_at_lap_only() -> (Central, Host, Host) {
        let mut c = Central::new();
        c.members.insert("mini".into());
        let (mut lap, mut mini) = (Host::new("lap"), Host::new("mini"));
        lap.projects.push("shop".into());
        lap.write(SHOP, "from lap");
        lap.round(&mut c, T0).unwrap();
        mini.round(&mut c, T0 + 1).unwrap();
        c.own_round(T0 + 2);
        assert_eq!((mini.page(SHOP), c.page(SHOP)), (None, None));
        (c, lap, mini)
    }

    /// `mini` and the central host start again, knowing `shop`: its page is
    /// on every disk after their rounds.
    fn shop_learned(c: &mut Central, lap: &mut Host, mini: &mut Host) {
        mini.restart(T0 + 2_000);
        let own = c.store.load_own();
        c.own = own.files.clone();
        c.own_seen = Seen::starting(own);
        mini.projects.push("shop".into());
        c.projects.push("shop".into());
        for at in [3_000, 4_000] {
            c.own_round(T0 + at);
            mini.round(c, T0 + at + 1).unwrap();
            lap.round(c, T0 + at + 2).unwrap();
        }
        assert_eq!([mini.page(SHOP), lap.page(SHOP), c.page(SHOP)], [(); 3].map(|()| Some("from lap".to_string())));
    }

    /// X142 10d: a mark cleared elsewhere while a host did not know the
    /// project: once it knows it again its marker line goes, and is sent to
    /// no host as a part of the page.
    #[test]
    fn a_mark_cleared_while_a_project_was_unknown_leaves_no_line_behind() {
        let (mut c, mut lap, mut mini, _) = shop_everywhere();
        mini.projects.clear();
        mini.round(&mut c, T0 + 20).unwrap();
        lap.write(SHOP, "merged");
        lap.round(&mut c, T0 + 21).unwrap();
        mini.round(&mut c, T0 + 22).unwrap();
        mini.projects.push("shop".into());
        for at in [30, 40] {
            mini.round(&mut c, T0 + at).unwrap();
            lap.round(&mut c, T0 + at + 1).unwrap();
            c.own_round(T0 + at + 2);
        }
        assert_eq!([mini.page(SHOP), lap.page(SHOP), c.page(SHOP)], [(); 3].map(|()| Some("merged".to_string())));
    }

    /// X142 10d: a purge leaves a member's nights too when its manifest no
    /// longer names the page: the next round after the purge, no blob and
    /// no night of it is left.
    #[test]
    fn a_purge_cleans_a_night_that_still_holds_a_page_the_manifest_dropped() {
        let mut c = Central::new();
        let mut lap = Host::new("lap");
        lap.write("team/a.md", "a secret");
        lap.round(&mut c, T0).unwrap();
        lap.store.save_night(&lap.seen.record(&lap.mine), "2026-12-01").unwrap();
        let blob = sha(b"a secret");
        std::fs::remove_file(lap.shared().join("wiki/team/a.md")).unwrap();
        lap.round(&mut c, T0 + 1).unwrap();
        crate::synced_folder::prune(&mut c.head, T0 + 40 * 86_400_000);
        lap.round(&mut c, T0 + 40 * 86_400_000).unwrap();
        assert!(lap.store.get(&blob).is_some(), "the night keeps it");
        c.purges = Purges::new([Purge::new("wiki", "ws-1", "team/a.md", stamp(T0 + 50, 0, "central"))]);
        lap.round(&mut c, T0 + 40 * 86_400_000 + 1).unwrap();
        assert!(lap.store.get(&blob).is_none());
    }

    /// X142 10d: a member taking the central host's tree keeps no copy of a
    /// page purged since it was last changed, and one of any other page.
    #[test]
    fn a_member_taking_the_central_hosts_tree_keeps_no_copy_of_a_purged_page() {
        let mut c = Central::new();
        let mut mini = Host::new("mini");
        mini.write("team/purged.md", "purged");
        mini.write("team/again.md", "made again after its purge");
        let shared = mini.shared();
        let mut member = Member { store: &mut mini.store, place: &WikiDisk { shared: &shared, projects: &[], index: Some((&shared, "index.json")) }, seen: &mut Seen::new() };
        let fetched = bundle_head(&c.store, &c.head, &BTreeSet::new(), WIKI_RULE).unwrap();
        // The files were written by this machine's clock, after T0.
        let later = stamp(u64::MAX / 2, 0, "central");
        c.purges = Purges::new([Purge::new("wiki", "ws-1", "team/purged.md", later), Purge::new("wiki", "ws-1", "team/again.md", stamp(1, 0, "central"))]);
        let leftovers = tempfile::tempdir().unwrap();
        let aside = leftovers.path().join("wiki-ws-1");
        let (_, _, purged) = adopt_round(&mut member, &fetched, &adopting(&c.members, &c.purges), &mut mini.clock, T0 + 1, &|| Ok(aside.clone())).unwrap();
        assert!(purged, "the index is to be read again");
        assert_eq!((mini.page("team/purged.md"), mini.page("team/again.md")), (None, None));
        assert!(!aside.join("team/purged.md").exists());
        assert_eq!(std::fs::read_to_string(aside.join("team/again.md")).unwrap(), "made again after its purge");
    }

    /// Two rounds of every host, then: `path` is on no disk and not in the
    /// head.
    fn gone_everywhere(c: &mut Central, lap: &mut Host, mini: &mut Host, at: u64, path: &str, case: &str) {
        for at in [at, at + 10] {
            c.own_round(at);
            mini.round(c, at + 1).unwrap();
            lap.round(c, at + 2).unwrap();
        }
        c.own_round(at + 20);
        assert_eq!([c.page(path), lap.page(path), mini.page(path)], [None, None, None], "{case}: {path}");
        assert!(c.head.files.get(path).is_none_or(|v| v.blob.is_none()), "{case}: {path} in the head");
    }

    /// X142 10d: a host that does not know a project takes the central
    /// host's tree after a page of it, or the whole wiki, was purged: the
    /// file it still has goes, and once it knows the project again the page
    /// comes back on no host.
    #[test]
    fn a_page_purged_before_a_resync_leaves_a_host_that_does_not_know_its_project() {
        for whole in [false, true] {
            let case = format!("whole: {whole}");
            let (mut c, mut lap, mut mini, copy) = shop_everywhere();
            mini.projects.clear();
            let after = c.purge_now((!whole).then_some(SHOP));
            mini.resync(&c, after);
            assert_eq!(mini.page(SHOP), None, "{case}");
            mini.projects.push("shop".into());
            gone_everywhere(&mut c, &mut lap, &mut mini, after + 30, SHOP, &case);
            gone_everywhere(&mut c, &mut lap, &mut mini, after + 60, &copy, &case);
            assert_eq!(mini.page("team/a.md"), (!whole).then(|| "v0".to_string()), "{case}");
        }
    }

    /// X142 10d: the same when the page was only deleted before the resync,
    /// its record kept or too old to be, and purged after it.
    #[test]
    fn a_page_purged_after_a_resync_leaves_a_host_that_does_not_know_its_project() {
        for (whole, kept) in [(false, true), (false, false), (true, true), (true, false)] {
            let case = format!("whole: {whole}, its delete kept: {kept}");
            let (mut c, mut lap, mut mini, _) = shop_everywhere();
            mini.projects.clear();
            std::fs::remove_file(lap.shared().join("wiki").join(SHOP)).unwrap();
            lap.round(&mut c, T0 + 20).unwrap();
            c.own_round(T0 + 21);
            if !kept {
                c.head.files.remove(SHOP);
            }
            mini.resync(&c, T0 + 22);
            assert!(mini.page(SHOP).is_some(), "{case}: no purge reaches it yet");
            let after = c.purge_now((!whole).then_some(SHOP));
            mini.round(&mut c, after).unwrap();
            assert_eq!(mini.page(SHOP), None, "{case}");
            mini.projects.push("shop".into());
            gone_everywhere(&mut c, &mut lap, &mut mini, after + 30, SHOP, &case);
        }
    }

    /// X142 10d: the central host with no record of its own wiki that reads,
    /// not knowing the project either.
    #[test]
    fn a_purged_page_leaves_a_central_host_that_lost_the_record_of_its_own_wiki() {
        let (mut c, mut lap, mut mini, _) = shop_everywhere();
        c.projects.clear();
        let after = c.purge_now(Some(SHOP));
        (c.own, c.own_seen) = (Manifest::new(), Seen::new());
        c.own_round(after);
        assert_eq!(c.page(SHOP), None);
        c.projects.push("shop".into());
        gone_everywhere(&mut c, &mut lap, &mut mini, after + 30, SHOP, "own record lost");
    }

    /// X142 10d: a file changed after the purge of its path is a new page:
    /// it stays, and goes round once its project is known again.
    #[test]
    fn a_page_changed_after_its_purge_stays_through_a_resync() {
        let (mut c, mut lap, mut mini, _) = shop_everywhere();
        mini.projects.clear();
        let after = c.purge_now(Some(SHOP));
        mini.write(SHOP, "made after the purge");
        mini.resync(&c, after);
        assert_eq!(mini.page(SHOP).as_deref(), Some("made after the purge"));
        mini.projects.push("shop".into());
        for at in [30, 40] {
            mini.round(&mut c, after + at).unwrap();
            lap.round(&mut c, after + at + 1).unwrap();
        }
        assert_eq!([lap.page(SHOP), mini.page(SHOP)], [(); 2].map(|()| Some("made after the purge".to_string())));
    }

    /// X142 10d: a page purged and made again elsewhere: the old text a
    /// host that does not know the project still has at its resync is set
    /// aside nowhere once it knows it.
    #[test]
    fn a_purged_text_is_not_set_aside_when_its_page_was_made_again() {
        let (mut c, mut lap, mut mini, _) = shop_everywhere();
        mini.projects.clear();
        let after = c.purge_now(Some(SHOP));
        lap.round(&mut c, after).unwrap();
        lap.write(SHOP, "made again");
        lap.round(&mut c, after + 1).unwrap();
        mini.resync(&c, after + 2);
        mini.projects.push("shop".into());
        for at in [10, 20] {
            mini.round(&mut c, after + at).unwrap();
            lap.round(&mut c, after + at + 1).unwrap();
        }
        assert_eq!([lap.page(SHOP), mini.page(SHOP)], [(); 2].map(|()| Some("made again".to_string())));
        assert!(!c.head.files.iter().any(|(p, v)| p.starts_with("conflicts/") && v.blob.is_some()), "nothing set aside");
    }

    /// X142 10d: the same when the host hears of the purge only after its
    /// resync: the head names the page made again, not the old text.
    #[test]
    fn a_purge_heard_after_a_resync_reaches_the_old_text_of_a_page_made_again() {
        let (mut c, mut lap, mut mini, _) = shop_everywhere();
        mini.projects.clear();
        let after = c.purge_now(Some(SHOP));
        lap.round(&mut c, after).unwrap();
        lap.write(SHOP, "made again");
        lap.round(&mut c, after + 1).unwrap();
        let purges = std::mem::take(&mut c.purges);
        mini.resync(&c, after + 2);
        c.purges = purges;
        mini.round(&mut c, after + 3).unwrap();
        mini.projects.push("shop".into());
        for at in [10, 20] {
            mini.round(&mut c, after + at).unwrap();
            lap.round(&mut c, after + at + 1).unwrap();
        }
        assert_eq!([lap.page(SHOP), mini.page(SHOP)], [(); 2].map(|()| Some("made again".to_string())));
        assert!(!c.head.files.iter().any(|(p, v)| p.starts_with("conflicts/") && v.blob.is_some()), "nothing set aside");
    }

    /// X142 10d: a page whose version a purge does not reach stays, though
    /// its file is older than the purge: a known version counts, never the
    /// file's time.
    #[test]
    fn a_page_of_a_known_version_stays_whatever_its_files_time() {
        let (mut c, mut lap, mut mini, _) = shop_everywhere();
        let now = crate::account::now_ms();
        lap.write("team/b.md", "stamped after the purge");
        for at in [10_000, 10_010] {
            lap.round(&mut c, now + at).unwrap();
            mini.round(&mut c, now + at + 1).unwrap();
        }
        c.purges = Purges::new([Purge::folder("wiki", "ws-1", stamp(now + 5_000, 0, "central"))]);
        c.store.purge(&mut c.head, &c.purges, &BTreeSet::new()).unwrap();
        for at in [20_000, 20_010] {
            lap.round(&mut c, now + at).unwrap();
            mini.round(&mut c, now + at + 1).unwrap();
        }
        assert_eq!([lap.page("team/a.md"), mini.page("team/a.md")], [None, None]);
        assert_eq!([lap.page("team/b.md"), mini.page("team/b.md")], [(); 2].map(|()| Some("stamped after the purge".to_string())));
    }

    /// X142 10d: a file older than its purge put back under a project this
    /// host does not know, after the purge was applied here (its stamp is
    /// from a clock ahead): it goes as the project is known again, before
    /// it is offered.
    #[test]
    fn a_purged_file_put_back_goes_before_a_project_known_again_is_offered() {
        let (mut c, mut lap, mut mini, _) = shop_everywhere();
        mini.projects.clear();
        let through = crate::account::now_ms() + 60_000;
        c.purges = Purges::new([Purge::new("wiki", "ws-1", SHOP, stamp(through, 0, "central"))]);
        c.store.purge(&mut c.head, &c.purges, &BTreeSet::new()).unwrap();
        mini.round(&mut c, through + 1).unwrap();
        mini.round(&mut c, through + 2).unwrap();
        mini.write(SHOP, "the old text");
        mini.projects.push("shop".into());
        gone_everywhere(&mut c, &mut lap, &mut mini, through + 10, SHOP, "put back");
    }

    /// X142 10d: a page of a project every host knows, written on one before
    /// a purge of it or of the whole wiki and never sent: the purge takes it
    /// as any other, and no host keeps its text. Written again after the
    /// purge it is a new page, which stays and reaches every host.
    #[test]
    fn a_page_never_sent_goes_with_a_purge_made_after_it_was_written() {
        const NEW: &str = "projects/shop/new.md";
        for whole in [false, true] {
            let case = format!("whole: {whole}");
            let (mut c, mut lap, mut mini, _) = shop_everywhere();
            lap.write(NEW, "never sent");
            let after = c.purge_now((!whole).then_some(NEW));
            gone_everywhere(&mut c, &mut lap, &mut mini, after, NEW, &case);
            assert!([&c.store, &lap.store, &mini.store].iter().all(|s| s.get(&sha(b"never sent")).is_none()), "{case}");
            lap.write(NEW, "written after the purge");
            for at in [30, 40] {
                lap.round(&mut c, after + at).unwrap();
                mini.round(&mut c, after + at + 1).unwrap();
                c.own_round(after + at + 2);
            }
            assert_eq!([c.page(NEW), lap.page(NEW), mini.page(NEW)], [(); 3].map(|()| Some("written after the purge".to_string())), "{case}");
        }
    }

    /// X142 10d: the copy set aside of a purged page is kept in no
    /// leftovers: its path does not say which page it is of.
    #[test]
    fn a_resync_keeps_no_leftover_of_a_copy_set_aside() {
        let (mut c, _lap, mut mini, copy) = shop_everywhere();
        let after = c.purge_now(Some(SHOP));
        let leftovers = mini.resync(&c, after);
        assert_eq!((mini.page(&copy), mini.page(SHOP)), (None, None));
        assert!(!leftovers.path().join(&copy).exists());
    }

    /// X142 12: a host comes with the text of a page marked as changed on
    /// two hosts, without its marker line. It takes the version the head
    /// kept, with the line, and at its next round offers that one, with no
    /// text: nothing of its own again.
    #[test]
    fn a_host_with_the_same_text_takes_the_version_kept_and_offers_no_own_one_again() {
        let mut c = Central::new();
        let (mut lap, mut mini, mut air) = (Host::new("lap"), Host::new("mini"), Host::new("air"));
        let path = two_edits_at_once(&mut c, &mut lap, &mut mini);
        c.members.insert("air".into());
        let before = c.head.files.clone();
        air.write("team/a.md", "mini's edit");
        air.round(&mut c, T0 + 6).unwrap();
        assert_eq!(air.page("team/a.md"), Some(marked(&path, "mini's edit")));
        let (_, sent) = air.round_sent(&mut c, T0 + 7).unwrap();
        assert_eq!((&sent.manifest, sent.blobs.len()), (&before, 0));
        assert_eq!(c.head.files, before);
    }

    /// X142 12: two hosts have the same index before they first sync: the
    /// version the head has stays, and so does its text on both.
    #[test]
    fn an_index_the_same_on_two_hosts_is_left_as_it_is() {
        let mut c = Central::new();
        c.members.insert("mini".into());
        let (mut lap, mut mini) = (Host::new("lap"), Host::new("mini"));
        let index = "# Team wiki\n- [A](team/a.md)\n";
        lap.write("index.md", index);
        mini.write("index.md", index);
        lap.round(&mut c, T0).unwrap();
        let before = c.head.files.clone();
        mini.round(&mut c, T0 + 1).unwrap();
        assert_eq!(c.head.files, before);
        assert_eq!((lap.page("index.md").as_deref(), mini.page("index.md").as_deref()), (Some(index), Some(index)));
    }

    /// X142 12: a page is purged while another host has the same text of
    /// its own, never sent. Written before the purge, it goes; written
    /// again after it, it is a new page on every host, with no copy.
    #[test]
    fn an_equal_text_meets_a_purge_as_any_text_does() {
        let mut c = Central::new();
        c.members.insert("mini".into());
        let (mut lap, mut mini) = (Host::new("lap"), Host::new("mini"));
        lap.write("team/a.md", "same\n");
        mini.write("team/a.md", "same\n");
        lap.round(&mut c, crate::account::now_ms()).unwrap();
        let at = c.purge_now(Some("team/a.md"));
        mini.round(&mut c, at).unwrap();
        lap.round(&mut c, at + 1).unwrap();
        assert_eq!((lap.page("team/a.md"), mini.page("team/a.md")), (None, None));
        assert!(c.head.files.is_empty(), "{:?}", c.head.files.keys());
        mini.write("team/a.md", "same\n");
        mini.round(&mut c, at + 2).unwrap();
        lap.round(&mut c, at + 3).unwrap();
        assert_eq!((lap.page("team/a.md").as_deref(), mini.page("team/a.md").as_deref()), (Some("same\n"), Some("same\n")));
        assert_eq!(c.head.files.keys().collect::<Vec<_>>(), ["team/a.md"]);
    }

    /// X142 7b (U1): `index.md` changed on two hosts at once keeps the lines
    /// both added: the later change's text, each line only the other has
    /// after the line it followed there. Nothing is set aside and no page
    /// is marked.
    #[test]
    fn an_index_changed_on_two_hosts_at_once_keeps_both_hosts_added_lines() {
        let mut c = Central::new();
        c.members.insert("mini".into());
        let (mut lap, mut mini) = (Host::new("lap"), Host::new("mini"));
        lap.write("index.md", "# Team wiki\n- [A](team/a.md)\n");
        lap.round(&mut c, T0).unwrap();
        mini.round(&mut c, T0 + 1).unwrap();
        lap.write("index.md", "# Team wiki\n- [A](team/a.md)\n- [B](team/b.md)\n");
        mini.write("index.md", "# Team wiki\n- [A](team/a.md)\n- [C](team/c.md)\n");
        lap.round(&mut c, T0 + 2).unwrap();
        mini.round(&mut c, T0 + 3).unwrap();
        lap.round(&mut c, T0 + 4).unwrap();
        c.own_round(T0 + 5);
        mini.round(&mut c, T0 + 6).unwrap();
        let both = "# Team wiki\n- [A](team/a.md)\n- [B](team/b.md)\n- [C](team/c.md)\n";
        for (who, text) in [("lap", lap.page("index.md")), ("mini", mini.page("index.md")), ("central", c.page("index.md"))] {
            assert_eq!(text.as_deref(), Some(both), "{who}");
        }
        assert!(!c.head.files.keys().any(|p| p.starts_with("conflicts/")), "{:?}", c.head.files.keys());
    }

    /// X142 7b: a merge that comes out as the offered text itself (the
    /// other side only removed a line) is taken like any other: the blob
    /// is kept once, the offer is not refused.
    #[test]
    fn an_index_merge_equal_to_the_offered_text_is_taken() {
        let mut c = Central::new();
        c.members.insert("mini".into());
        let (mut lap, mut mini) = (Host::new("lap"), Host::new("mini"));
        lap.write("index.md", "a\nb\n");
        lap.round(&mut c, T0).unwrap();
        mini.round(&mut c, T0 + 1).unwrap();
        lap.write("index.md", "a\n");
        mini.write("index.md", "a\nb\nc\n");
        lap.round(&mut c, T0 + 2).unwrap();
        mini.round(&mut c, T0 + 3).unwrap();
        c.own_round(T0 + 4);
        lap.round(&mut c, T0 + 5).unwrap();
        for (who, text) in [("lap", lap.page("index.md")), ("mini", mini.page("index.md")), ("central", c.page("index.md"))] {
            assert_eq!(text.as_deref(), Some("a\nb\nc\n"), "{who}");
        }
    }

    /// X142 7b (Kevin a554, M1): two indexes of many short lines meeting at
    /// once are not merged line by line, which would hold every folder
    /// request while it ran: past 5,000 lines the later text is kept and
    /// the other set aside, at once.
    #[test]
    fn two_indexes_of_many_lines_meeting_at_once_are_set_aside_at_once() {
        let (done, got) = std::sync::mpsc::channel();
        std::thread::spawn(move || {
            let mut c = Central::new();
            c.members.insert("mini".into());
            let (mut lap, mut mini) = (Host::new("lap"), Host::new("mini"));
            // Just under 1 MiB each, every line its own.
            let many = |who: char| -> String { (0..150_000).map(|i| format!("{who}{i:x}\n")).collect() };
            lap.write("index.md", "a\n");
            lap.round(&mut c, T0).unwrap();
            mini.round(&mut c, T0 + 1).unwrap();
            lap.write("index.md", &many('l'));
            mini.write("index.md", &many('m'));
            lap.round(&mut c, T0 + 2).unwrap();
            mini.round(&mut c, T0 + 3).unwrap();
            let lost: Vec<String> = c.head.files.values().filter_map(|v| v.of.as_ref()).filter(|a| a.page == "index.md").map(|a| a.lost.member.clone()).collect();
            let _ = done.send(lost);
        });
        let lost = match got.recv_timeout(std::time::Duration::from_secs(10)) {
            Ok(lost) => lost,
            Err(std::sync::mpsc::RecvTimeoutError::Timeout) => panic!("the offer took past 10 s"),
            Err(std::sync::mpsc::RecvTimeoutError::Disconnected) => panic!("a round failed"),
        };
        // The earlier change, lap's, set aside; mini's later one kept.
        assert_eq!(lost, ["lap"]);
    }

    /// X142 7b: an `index.md` whose merge would pass a page's 1 MiB is not
    /// merged: the later change is kept and the other set aside, as any
    /// page's.
    #[test]
    fn an_index_whose_merge_would_pass_a_mib_is_set_aside_instead() {
        let mut c = Central::new();
        c.members.insert("mini".into());
        let (mut lap, mut mini) = (Host::new("lap"), Host::new("mini"));
        let many = |who: &str| -> String { (0..20_000).map(|i| format!("- [{who} {i:05}](team/{who}-{i:05}.md)\n")).collect() };
        lap.write("index.md", "# Team wiki\n");
        lap.round(&mut c, T0).unwrap();
        mini.round(&mut c, T0 + 1).unwrap();
        lap.write("index.md", &format!("# Team wiki\n{}", many("lap")));
        mini.write("index.md", &format!("# Team wiki\n{}", many("mini")));
        lap.round(&mut c, T0 + 2).unwrap();
        mini.round(&mut c, T0 + 3).unwrap();
        c.own_round(T0 + 4);
        let asides: Vec<&String> = c.head.files.iter().filter(|(_, v)| v.of.as_ref().is_some_and(|a| a.page == "index.md")).map(|(p, _)| p).collect();
        assert_eq!(asides.len(), 1, "{:?}", c.head.files.keys().collect::<Vec<_>>());
        assert_eq!(c.page(asides[0]), Some(format!("# Team wiki\n{}", many("lap"))));
    }

    /// X142 7a: the copy set aside reaches every host's wiki as a file at
    /// the path the central host named, holding the losing text.
    #[test]
    fn the_copy_set_aside_is_written_in_every_hosts_wiki() {
        let mut c = Central::new();
        let (mut lap, mut mini) = (Host::new("lap"), Host::new("mini"));
        let path = two_edits_at_once(&mut c, &mut lap, &mut mini);
        for (who, text) in [("lap", lap.page(&path)), ("mini", mini.page(&path)), ("central", c.page(&path))] {
            assert_eq!(text.as_deref(), Some("lap's edit"), "{who}");
        }
        for (who, text) in [("lap", lap.page("team/a.md")), ("mini", mini.page("team/a.md")), ("central", c.page("team/a.md"))] {
            assert!(text.as_deref().is_some_and(|t| t.ends_with("mini's edit")), "{who}: {text:?}");
        }
    }

    /// The line a marked page starts with on each host's disk, as a
    /// teammate reads it.
    fn marked(path: &str, text: &str) -> String {
        format!("> **Changed on two hosts.** The other version is in `{path}` in this wiki. Keep what you want from it here, then delete this line.\n{text}")
    }

    /// X142 7a, option a′: each host writes the marker line on its own
    /// disk only; the page the head holds stays clean, and the line is
    /// never offered as an edit.
    #[test]
    fn a_marked_page_starts_with_the_marker_line_on_every_host_and_the_line_never_syncs() {
        let mut c = Central::new();
        let (mut lap, mut mini) = (Host::new("lap"), Host::new("mini"));
        let path = two_edits_at_once(&mut c, &mut lap, &mut mini);
        mini.round(&mut c, T0 + 6).unwrap();
        let want = marked(&path, "mini's edit");
        for (who, text) in [("lap", lap.page("team/a.md")), ("mini", mini.page("team/a.md")), ("central", c.page("team/a.md"))] {
            assert_eq!(text.as_deref(), Some(want.as_str()), "{who}");
        }
        let head = c.head.files["team/a.md"].clone();
        assert_eq!(head.blob, Some(sha(b"mini's edit")));
        lap.round(&mut c, T0 + 7).unwrap();
        mini.round(&mut c, T0 + 8).unwrap();
        c.own_round(T0 + 9);
        assert_eq!(c.head.files["team/a.md"], head, "the line was offered as an edit");
    }

    /// X142 7a: a page of the full 1 MiB that is marked still goes round
    /// on every host: its marker line is room the cap leaves for it.
    #[test]
    fn a_marked_page_of_a_full_mib_still_goes_round() {
        let mut c = Central::new();
        c.members.insert("mini".into());
        let (mut lap, mut mini) = (Host::new("lap"), Host::new("mini"));
        let full = "m".repeat(crate::synced_store::BLOB_CAP as usize);
        lap.write("team/a.md", "v0");
        lap.round(&mut c, T0).unwrap();
        mini.round(&mut c, T0 + 1).unwrap();
        lap.write("team/a.md", "lap's edit");
        mini.write("team/a.md", &full);
        lap.round(&mut c, T0 + 2).unwrap();
        mini.round(&mut c, T0 + 3).unwrap();
        lap.round(&mut c, T0 + 4).unwrap();
        let path = c.head.files.keys().find(|p| p.starts_with("conflicts/")).unwrap().clone();
        assert_eq!(lap.page("team/a.md"), Some(marked(&path, &full)));
        let head = c.head.files["team/a.md"].clone();
        lap.round(&mut c, T0 + 5).unwrap();
        assert_eq!(c.head.files["team/a.md"], head);
    }

    /// X142 7a: the teammate on one host deletes the marker line, keeping
    /// the page; every host's mark clears, the line leaves every disk, and
    /// the copy stays where it was, its mark cleared.
    #[test]
    fn deleting_the_marker_line_on_one_host_clears_the_mark_on_every_host() {
        let mut c = Central::new();
        let (mut lap, mut mini) = (Host::new("lap"), Host::new("mini"));
        let path = two_edits_at_once(&mut c, &mut lap, &mut mini);
        mini.round(&mut c, T0 + 6).unwrap();
        lap.write("team/a.md", "mini's edit");
        lap.round(&mut c, T0 + 7).unwrap();
        mini.round(&mut c, T0 + 8).unwrap();
        c.own_round(T0 + 9);
        lap.round(&mut c, T0 + 10).unwrap();
        assert!(c.head.files[&path].of.as_ref().is_some_and(|a| a.cleared), "{:?}", c.head.files[&path]);
        for (who, text) in [("lap", lap.page("team/a.md")), ("mini", mini.page("team/a.md")), ("central", c.page("team/a.md"))] {
            assert_eq!(text.as_deref(), Some("mini's edit"), "{who}");
        }
        assert_eq!(mini.page(&path).as_deref(), Some("lap's edit"));
    }

    /// Deleting a marked page on one host deletes it everywhere and clears
    /// its mark: the copy stays, cleared, and a page made again at that
    /// path later starts with no marker line.
    #[test]
    fn deleting_a_marked_page_clears_its_mark_and_keeps_the_copy() {
        let mut c = Central::new();
        let (mut lap, mut mini) = (Host::new("lap"), Host::new("mini"));
        let path = two_edits_at_once(&mut c, &mut lap, &mut mini);
        mini.round(&mut c, T0 + 6).unwrap();
        std::fs::remove_file(lap.shared().join("wiki/team/a.md")).unwrap();
        lap.round(&mut c, T0 + 7).unwrap();
        mini.round(&mut c, T0 + 8).unwrap();
        assert_eq!(mini.page("team/a.md"), None);
        assert!(c.head.files[&path].of.as_ref().is_some_and(|a| a.cleared), "{:?}", c.head.files[&path]);
        assert_eq!(mini.page(&path).as_deref(), Some("lap's edit"));
        mini.write("team/a.md", "new page");
        mini.round(&mut c, T0 + 9).unwrap();
        lap.round(&mut c, T0 + 10).unwrap();
        assert_eq!(lap.page("team/a.md").as_deref(), Some("new page"));
    }

    #[test]
    fn a_page_written_on_one_host_reaches_the_others_disk_through_the_central_host() {
        use std::os::unix::fs::PermissionsExt;
        let mut c = Central::new();
        c.members.insert("mini".into());
        let (mut lap, mut mini) = (Host::new("lap"), Host::new("mini"));
        lap.write("team/naming.md", "# Naming\nkebab-case\n");
        lap.write("team/stays.md", "stays\n");
        lap.round(&mut c, T0).unwrap();
        mini.round(&mut c, T0 + 1).unwrap();
        assert_eq!(mini.page("team/naming.md").as_deref(), Some("# Naming\nkebab-case\n"));
        let mode = std::fs::metadata(mini.shared().join("wiki/team/naming.md")).unwrap().permissions().mode() & 0o777;
        assert_eq!(mode, 0o600);
        // Deleted on mini, gone from lap after its next round.
        std::fs::remove_file(mini.shared().join("wiki/team/naming.md")).unwrap();
        mini.round(&mut c, T0 + 2).unwrap();
        lap.round(&mut c, T0 + 3).unwrap();
        assert_eq!(lap.page("team/naming.md"), None);
    }

    /// A link in the wiki is never read or written through: a page made a
    /// link is not sent, and a folder made a link refuses the write.
    #[test]
    fn a_round_reads_and_writes_no_page_through_a_link() {
        let outside = tempfile::tempdir().unwrap();
        std::fs::write(outside.path().join("secret"), "token").unwrap();
        let lap = Host::new("lap");
        std::os::unix::fs::symlink(outside.path().join("secret"), lap.shared().join("wiki/team/leak.md")).unwrap();
        assert_eq!(snapshot(&lap.store, &WikiDisk { shared: &lap.shared(), projects: &[], index: None }, &mut Seen::new(), &Marks::new()).unwrap(), Disk::new());

        let mini = Host::new("mini");
        std::fs::remove_dir(mini.shared().join("wiki/team")).unwrap();
        std::os::unix::fs::symlink(outside.path(), mini.shared().join("wiki/team")).unwrap();
        let b = mini.store.put(b"planted").unwrap();
        let taken = Taken { files: Manifest::from([("team/x.md".to_string(), page(stamp(T0, 0, "lap"), Some(b)))]), left_out: Vec::new() };
        assert_eq!(write_taken(&mini.store, &WikiDisk { shared: &mini.shared(), projects: &[], index: None }, &Disk::new(), &taken, &Marks::new(), &mut Seen::new()).unwrap(), BTreeSet::from(["team/x.md".to_string()]));
        assert!(!outside.path().join("x.md").exists());
    }

    #[test]
    fn a_wiki_with_a_page_past_1_mib_or_past_64_mib_in_all_is_not_read_for_a_round() {
        let lap = Host::new("lap");
        lap.write("team/big.md", &"x".repeat(MIB as usize + 1));
        assert!(snapshot(&lap.store, &WikiDisk { shared: &lap.shared(), projects: &[], index: None }, &mut Seen::new(), &Marks::new()).is_err());
        std::fs::remove_file(lap.shared().join("wiki/team/big.md")).unwrap();
        for n in 0..65 {
            lap.write(&format!("team/p{n}.md"), &"x".repeat(MIB as usize));
        }
        assert!(snapshot(&lap.store, &WikiDisk { shared: &lap.shared(), projects: &[], index: None }, &mut Seen::new(), &Marks::new()).is_err());
        std::fs::remove_file(lap.shared().join("wiki/team/p64.md")).unwrap();
        assert_eq!(snapshot(&lap.store, &WikiDisk { shared: &lap.shared(), projects: &[], index: None }, &mut Seen::new(), &Marks::new()).unwrap().len(), 64);
    }

    /// Kevin a112, B6: the head forgot the delete while mini was away, so
    /// mini's copy is left out of what it takes, and removed from its disk
    /// before its next detect: it never comes back as a new page.
    #[test]
    fn a_page_deleted_while_a_host_was_away_31_days_exists_on_no_host_after_its_next_round() {
        const DAY: u64 = 86_400_000;
        let mut c = Central::new();
        c.members.insert("mini".into());
        let (mut lap, mut mini) = (Host::new("lap"), Host::new("mini"));
        lap.write("team/x.md", "x\n");
        lap.write("team/stays.md", "stays\n");
        lap.round(&mut c, T0).unwrap();
        mini.round(&mut c, T0 + 1).unwrap();
        assert_eq!(mini.page("team/x.md").as_deref(), Some("x\n"));
        std::fs::remove_file(lap.shared().join("wiki/team/x.md")).unwrap();
        lap.round(&mut c, T0 + 2).unwrap();
        let back = T0 + 31 * DAY;
        crate::synced_folder::prune(&mut c.head, back);
        mini.round(&mut c, back).unwrap();
        assert_eq!(mini.page("team/x.md"), None);
        mini.round(&mut c, back + 1).unwrap();
        lap.round(&mut c, back + 2).unwrap();
        assert_eq!((lap.page("team/x.md"), mini.page("team/x.md")), (None, None));
        assert!(!c.head.files.contains_key("team/x.md"));
    }

    /// lap's page `path` has been on every host for 31 days, and the central
    /// host forgot its stamp. Gives the hosts and the time now.
    fn an_old_page(path: &str, text: &str) -> (Central, Host, Host, u64) {
        let mut c = Central::new();
        c.members.insert("mini".into());
        let (mut lap, mut mini) = (Host::new("lap"), Host::new("mini"));
        lap.write(path, text);
        lap.round(&mut c, T0).unwrap();
        mini.round(&mut c, T0).unwrap();
        let later = T0 + 31 * 86_400_000;
        crate::synced_folder::prune(&mut c.head, later);
        (c, lap, mini, later)
    }

    /// The copies set aside the central host holds.
    fn copies(c: &Central) -> Vec<&str> {
        c.head.files.keys().filter(|path| path.starts_with("conflicts/")).map(String::as_str).collect()
    }

    /// X142: the central host forgets stamps after 30 days, but not that it
    /// had a version: its author offering it once more is no conflict.
    #[test]
    fn a_page_older_than_30_days_changed_on_another_host_leaves_no_copy_set_aside() {
        let (mut c, mut lap, mut mini, later) = an_old_page("team/naming.md", "kebab-case");
        mini.write("team/naming.md", "snake_case, always");
        mini.round(&mut c, later + 1).unwrap();
        lap.round(&mut c, later + 2).unwrap();
        assert_eq!(lap.page("team/naming.md").as_deref(), Some("snake_case, always"));
        assert_eq!(copies(&c), Vec::<&str>::new());
    }

    /// X142: as above, the page deleted on the other host.
    #[test]
    fn a_page_older_than_30_days_deleted_on_another_host_leaves_no_copy_set_aside() {
        let (mut c, mut lap, mut mini, later) = an_old_page("team/naming.md", "kebab-case");
        // A second page: a wiki's last page removed by hand comes back.
        mini.write("team/stays.md", "stays");
        mini.round(&mut c, later).unwrap();
        std::fs::remove_file(mini.shared().join("wiki/team/naming.md")).unwrap();
        mini.round(&mut c, later + 1).unwrap();
        lap.round(&mut c, later + 2).unwrap();
        assert_eq!(lap.page("team/naming.md"), None);
        assert_eq!(copies(&c), Vec::<&str>::new());
    }

    /// X142 7b: only one host changed the index, so there is nothing to
    /// merge: the line it removed does not come back.
    #[test]
    fn a_line_removed_from_an_index_older_than_30_days_stays_removed() {
        let (mut c, mut lap, mut mini, later) = an_old_page("index.md", "- [A](team/a.md)\n- [B](team/b.md)\n");
        mini.write("index.md", "- [A](team/a.md)\n");
        mini.round(&mut c, later + 1).unwrap();
        lap.round(&mut c, later + 2).unwrap();
        mini.round(&mut c, later + 3).unwrap();
        for (who, host) in [("lap", &lap), ("mini", &mini)] {
            assert_eq!(host.page("index.md").as_deref(), Some("- [A](team/a.md)\n"), "{who}");
        }
    }

    /// X142 6c-central: the central host's own page goes the same way,
    /// through its round of its own wiki.
    #[test]
    fn the_central_hosts_own_page_older_than_30_days_changed_on_a_member_leaves_no_copy_set_aside() {
        let mut c = Central::new();
        let mut lap = Host::new("lap");
        c.write("team/naming.md", "kebab-case");
        c.own_round(T0);
        lap.round(&mut c, T0).unwrap();
        let later = T0 + 31 * 86_400_000;
        crate::synced_folder::prune(&mut c.head, later);
        lap.write("team/naming.md", "snake_case, always");
        lap.round(&mut c, later + 1).unwrap();
        c.own_round(later + 2);
        assert_eq!(c.page("team/naming.md").as_deref(), Some("snake_case, always"));
        assert_eq!(copies(&c), Vec::<&str>::new());
    }

    /// X142: the 30 days count from when the version was replaced, not from
    /// when it was made: its author may be away meanwhile.
    #[test]
    fn a_host_away_ten_days_after_its_old_page_was_changed_leaves_no_copy_set_aside() {
        const DAY: u64 = 86_400_000;
        let (mut c, mut lap, mut mini, later) = an_old_page("team/naming.md", "kebab-case");
        mini.write("team/naming.md", "snake_case, always");
        mini.round(&mut c, later + 1).unwrap();
        for night in 1..=10 {
            crate::synced_folder::prune(&mut c.head, later + night * DAY);
        }
        lap.round(&mut c, later + 10 * DAY + 1).unwrap();
        assert_eq!(lap.page("team/naming.md").as_deref(), Some("snake_case, always"));
        assert_eq!(copies(&c), Vec::<&str>::new());
    }

    /// X142: the central host's daemon starts again before the author's
    /// round: what it replaced is in the head on its disk.
    #[test]
    fn an_old_page_changed_before_the_central_host_restarts_leaves_no_copy_set_aside() {
        let (mut c, mut lap, mut mini, later) = an_old_page("team/naming.md", "kebab-case");
        mini.write("team/naming.md", "snake_case, always");
        mini.round(&mut c, later + 1).unwrap();
        c.store.keep_head(&c.head).unwrap();
        c.clock = Log::new("central");
        c.head = c.store.load(&mut c.clock, later + 2, &c.purges).unwrap();
        lap.round(&mut c, later + 3).unwrap();
        assert_eq!(lap.page("team/naming.md").as_deref(), Some("snake_case, always"));
        assert_eq!(copies(&c), Vec::<&str>::new());
    }

    /// X142: after a change of central host the new one may never have had
    /// lap's old page: the copy set aside is all that keeps its text.
    #[test]
    fn an_old_page_the_central_host_never_had_is_set_aside_not_lost() {
        let (_, mut lap, _, later) = an_old_page("team/naming.md", "kebab-case");
        let mut c = Central::new();
        c.members.insert("mini".into());
        let mut mini = Host::new("mini");
        mini.write("team/naming.md", "snake_case, always");
        mini.round(&mut c, later + 1).unwrap();
        // As its daemon does once the new central host lacks a text.
        lap.every_blob = true;
        lap.round(&mut c, later + 2).unwrap();
        let [copy] = copies(&c)[..] else { panic!("one copy set aside: {:?}", copies(&c)) };
        assert_eq!(lap.page(copy).as_deref(), Some("kebab-case"));
        assert_eq!(lap.page("team/naming.md"), Some(marked(copy, "snake_case, always")));
    }

    /// X142: lap's wiki folder is gone when another host has changed or
    /// deleted its old page: lap gets what that host made of it, and no copy
    /// of the text it had is set aside.
    #[test]
    fn an_old_page_changed_elsewhere_leaves_no_copy_on_a_host_whose_folder_is_gone() {
        for gone in [no_wiki_folder, an_empty_wiki_folder, a_wiki_folder_a_chat_made] {
            for change in [Some("snake_case, always"), None] {
                let (mut c, mut lap, mut mini, later) = an_old_page("team/naming.md", "kebab-case");
                mini.write("team/stays.md", "stays");
                mini.round(&mut c, later).unwrap();
                match change {
                    Some(text) => mini.write("team/naming.md", text),
                    None => std::fs::remove_file(mini.shared().join("wiki/team/naming.md")).unwrap(),
                }
                mini.round(&mut c, later + 1).unwrap();
                gone(&lap.shared());
                lap.round(&mut c, later + 2).unwrap();
                mini.round(&mut c, later + 3).unwrap();
                assert_eq!([lap.page("team/naming.md").as_deref(), mini.page("team/naming.md").as_deref()], [change, change]);
                assert_eq!(copies(&c), Vec::<&str>::new());
            }
        }
    }

    /// X142: lap's old page is changed on mini, and a host whose wiki folder
    /// is gone stops before it writes the change. The old text put back there
    /// is no edit: the change stands, and nothing is set aside.
    #[test]
    fn an_old_page_put_back_after_a_stop_leaves_no_copy_set_aside() {
        for on_central in [false, true] {
            let (mut c, mut lap, mut mini, later) = an_old_page("team/naming.md", "kebab-case");
            mini.write("index.md", "# Wiki\n");
            for at in [later, later + 10] {
                mini.round(&mut c, at).unwrap();
                lap.round(&mut c, at + 1).unwrap();
                c.own_round(at + 2);
            }
            mini.write("team/naming.md", "snake_case, always");
            mini.round(&mut c, later + 20).unwrap();
            cut_short(&mut c, &mut lap, on_central, Cut::Stop(1), later + 30);
            if on_central { c.write("team/naming.md", "kebab-case") } else { lap.write("team/naming.md", "kebab-case") }
            for at in [later + 40, later + 50] {
                lap.round(&mut c, at).unwrap();
                c.own_round(at + 1);
                mini.round(&mut c, at + 2).unwrap();
            }
            for page in [c.page("team/naming.md"), lap.page("team/naming.md"), mini.page("team/naming.md")] {
                assert_eq!(page.as_deref(), Some("snake_case, always"), "on the central host: {on_central}");
            }
            assert_eq!(copies(&c), Vec::<&str>::new(), "on the central host: {on_central}");
        }
    }

    /// X142: air's old page is changed or deleted on lap after studio became
    /// the central host and before its first round, its wiki folder there or
    /// gone: air offering the page once more sets nothing aside.
    #[test]
    fn an_old_page_changed_before_a_new_central_hosts_first_round_leaves_no_copy_set_aside() {
        let there: fn(&std::path::Path) = |_| ();
        for folder in [there, no_wiki_folder, an_empty_wiki_folder, a_wiki_folder_a_chat_made] {
            for change in [Some("snake_case, always"), None] {
                let mut mini = Central::new();
                mini.members.extend(["air", "studio"].map(String::from));
                let (mut lap, mut air, mut before) = (Host::new("lap"), Host::new("air"), Host::new("studio"));
                air.write("team/naming.md", "kebab-case");
                air.write("team/stays.md", "stays");
                for host in [&mut air, &mut lap, &mut before] {
                    host.round(&mut mini, T0).unwrap();
                }
                folder(&before.shared());
                let mut studio = now_central(before);
                let later = T0 + 31 * 86_400_000;
                match change {
                    Some(text) => lap.write("team/naming.md", text),
                    None => std::fs::remove_file(lap.shared().join("wiki/team/naming.md")).unwrap(),
                }
                lap.round(&mut studio, later).unwrap();
                air.round(&mut studio, later + 1).unwrap();
                studio.own_round(later + 2);
                for page in [studio.page("team/naming.md"), air.page("team/naming.md")] {
                    assert_eq!(page.as_deref(), change);
                }
                assert_eq!(studio.page("team/stays.md").as_deref(), Some("stays"));
                assert_eq!(copies(&studio), Vec::<&str>::new());
            }
        }
    }

    /// Kevin B1: a page is purged while mini is offline, and mini edited it
    /// meanwhile. Back, mini drops both before its round: the page is gone
    /// from its disk and its wiki index, nothing of it reaches the central
    /// host, and only the purge's hash is said.
    #[test]
    fn a_purge_made_while_a_host_was_offline_removes_its_page_there_before_its_next_round() {
        let mut c = Central::new();
        c.members.insert("mini".into());
        let (mut lap, mut mini) = (Host::new("lap"), Host::new("mini"));
        lap.write("team/x.md", "# Secret plan\n");
        lap.round(&mut c, T0).unwrap();
        mini.round(&mut c, T0 + 1).unwrap();
        let state = mini.team.path().join("state");
        let mut index = crate::team_memory::WikiIndex::default();
        index.refresh(&mini.shared(), &[], &mut u64::MAX.clone());
        index.save(&state, "wiki-index/ws-1.json").unwrap();
        assert!(std::fs::read_to_string(state.join("wiki-index/ws-1.json")).unwrap().contains("Secret plan"));
        // mini goes offline and edits the page; the purge is made meanwhile.
        mini.write("team/x.md", "# Secret plan, v2\n");
        let through = c.head.files["team/x.md"].stamp.clone();
        c.purges = Purges::new([Purge::new("wiki", "ws-1", "team/x.md", through)]);
        c.head.files.remove("team/x.md");

        let folder = Folder { kind: "wiki", workspace: "ws-1", is_file: &|_| true, members: &c.members, purges: &c.purges, live_cap: c.live_cap, store_cap: c.store_cap, authors: &crate::synced_store::NO_AUTHORS };
        let shared = mini.shared();
        let said = apply_purges(&mut mini.mine, &mut Behind::new(), &folder, &WikiDisk { shared: &shared, projects: &[], index: Some((&state, "wiki-index/ws-1.json")) }).unwrap();
        assert_eq!(said, [<[u8; 32]>::try_from(hex(X_HASH)).unwrap()]);
        assert_eq!(mini.page("team/x.md"), None);
        let kept = std::fs::read_to_string(state.join("wiki-index/ws-1.json")).unwrap();
        assert!(!kept.contains("team/x.md") && !kept.contains("Secret plan"), "{kept}");
        let got = mini.round(&mut c, T0 + 2).unwrap();
        assert_eq!(got, Received::default());
        assert!(!c.head.files.contains_key("team/x.md"));
        assert_eq!(c.store.get(&sha(b"# Secret plan, v2\n")), None);
    }

    /// X142 12: a page a host had when it was purged goes there by the
    /// version its record names, not by the disk: changed after the purge,
    /// or deleted and made again, before the host heard of it, it goes too.
    #[test]
    fn a_page_changed_after_a_purge_its_host_had_not_heard_of_goes_too() {
        for made_again in [false, true] {
            let mut c = Central::new();
            let mut lap = Host::new("lap");
            lap.write("team/a.md", "first\n");
            lap.round(&mut c, crate::account::now_ms()).unwrap();
            let at = c.purge_now(Some("team/a.md"));
            if made_again {
                std::fs::remove_file(lap.shared().join("wiki/team/a.md")).unwrap();
            }
            lap.write("team/a.md", "after the purge\n");
            lap.round(&mut c, at).unwrap();
            assert_eq!(lap.page("team/a.md"), None, "made again: {made_again}");
            assert!(c.head.files.is_empty(), "{:?}", c.head.files.keys());
        }
    }

    /// A purge this host missed takes the page's content out of its own
    /// store too, not only off its disk, at its next round.
    #[test]
    fn a_purge_a_host_missed_leaves_nothing_of_the_page_in_its_store() {
        let mut c = Central::new();
        c.members.insert("mini".into());
        let (mut lap, mut mini) = (Host::new("lap"), Host::new("mini"));
        lap.write("team/x.md", "# Secret plan\n");
        lap.round(&mut c, T0).unwrap();
        mini.round(&mut c, T0 + 1).unwrap();
        assert!(mini.store.get(&sha(b"# Secret plan\n")).is_some());
        let through = c.head.files["team/x.md"].stamp.clone();
        c.purges = Purges::new([Purge::new("wiki", "ws-1", "team/x.md", through)]);
        c.head.files.remove("team/x.md");
        mini.round(&mut c, T0 + 2).unwrap();
        assert_eq!((mini.page("team/x.md"), mini.store.get(&sha(b"# Secret plan\n"))), (None, None));
    }

    /// A member that restarts after it heard of a purge, before its next
    /// round, still removes the page from its disk at that round and
    /// offers nothing of it (#832).
    #[test]
    fn a_member_that_restarts_after_a_purge_removes_the_page_at_its_next_round() {
        let mut c = Central::new();
        c.members.insert("mini".into());
        let (mut lap, mut mini) = (Host::new("lap"), Host::new("mini"));
        lap.write("team/x.md", "# Secret plan\n");
        lap.round(&mut c, T0).unwrap();
        mini.round(&mut c, T0 + 1).unwrap();
        mini.store.flush(T0 + 5_000).unwrap();
        let through = c.head.files["team/x.md"].stamp.clone();
        c.purges = Purges::new([Purge::new("wiki", "ws-1", "team/x.md", through)]);
        c.head.files.remove("team/x.md");
        // mini's daemon starts again.
        mini.store = Store::open(mini.team.path(), "wiki", "ws-1", &["ws-1".to_string()]).unwrap();
        mini.mine = load_mine(&mini.store, &mut mini.clock, T0 + 2).unwrap().0;
        mini.seen = Seen::new();
        let got = mini.round(&mut c, T0 + 3).unwrap();
        assert_eq!(got, Received::default());
        assert_eq!(mini.page("team/x.md"), None);
        assert!(!c.head.files.contains_key("team/x.md"));
    }

    /// A purge whose store cleanup fails is applied again at the next
    /// round, until the page's content has left the store too (#832), its
    /// daemon started again meanwhile or not.
    #[test]
    fn a_purge_whose_store_cleanup_failed_is_applied_again_next_round() {
        for restarted in [false, true] {
            let mut c = Central::new();
            c.members.insert("mini".into());
            let (mut lap, mut mini) = (Host::new("lap"), Host::new("mini"));
            lap.write("team/x.md", "# Secret plan\n");
            lap.round(&mut c, T0).unwrap();
            mini.round(&mut c, T0 + 1).unwrap();
            let through = c.head.files["team/x.md"].stamp.clone();
            c.purges = Purges::new([Purge::new("wiki", "ws-1", "team/x.md", through)]);
            c.head.files.remove("team/x.md");
            // A folder where the store's lock goes: its cleanup fails.
            let lock = mini.store.dir().join("lock");
            let _ = std::fs::remove_file(&lock);
            std::fs::create_dir_all(lock.join("x")).unwrap();
            let shared = mini.shared();
            let folder = Folder { kind: "wiki", workspace: "ws-1", is_file: &|_| true, members: &c.members, purges: &c.purges, live_cap: c.live_cap, store_cap: c.store_cap, authors: &crate::synced_store::NO_AUTHORS };
            let mut member = Member { store: &mut mini.store, place: &WikiDisk { shared: &shared, projects: &[], index: Some((&shared, "index.json")) }, seen: &mut mini.seen };
            assert!(offer_round(&mut member, &mut mini.mine, &folder, &mut mini.clock, T0 + 2, false).is_err());
            std::fs::remove_dir_all(&lock).unwrap();
            if restarted {
                mini.restart(T0 + 2);
            }
            mini.round(&mut c, T0 + 3).unwrap();
            assert_eq!((mini.page("team/x.md"), mini.store.get(&sha(b"# Secret plan\n"))), (None, None));
        }
    }

    /// X142 10d: a purge applied at a round that learns a project and
    /// cannot remove another file a purge reaches: once it can, the next
    /// round cleans the store too, though the manifest no longer names the
    /// page.
    #[test]
    fn a_round_stopped_between_its_pages_and_its_store_cleans_the_store_next() {
        use std::os::unix::fs::PermissionsExt;
        let mut c = Central::new();
        c.members.insert("mini".into());
        let (mut lap, mut mini) = (Host::new("lap"), Host::new("mini"));
        mini.write("projects/shop/old.md", "# Old\n");
        lap.write("team/x.md", "# Secret plan\n");
        lap.round(&mut c, T0).unwrap();
        mini.round(&mut c, T0 + 1).unwrap();
        let old = mini.shared().join("wiki/projects/shop");
        let of_old = Purge::new("wiki", "ws-1", "projects/shop/old.md", stamp(u64::MAX / 2, 0, "central"));
        c.purges = Purges::new([of_old.clone()]);
        mini.round(&mut c, T0 + 2).unwrap();
        assert_eq!(mini.page("projects/shop/old.md"), None);
        // mini hears of the page's purge.
        c.purges = Purges::new([Purge::new("wiki", "ws-1", "team/x.md", c.head.files["team/x.md"].stamp.clone()), of_old]);
        c.store.purge(&mut c.head, &c.purges, &BTreeSet::new()).unwrap();
        mini.write("projects/shop/old.md", "# Old\n");
        mini.projects.push("shop".into());
        std::fs::set_permissions(&old, std::fs::Permissions::from_mode(0o500)).unwrap();
        let shared = mini.shared();
        let folder = Folder { kind: "wiki", workspace: "ws-1", is_file: WIKI_RULE, members: &c.members, purges: &c.purges, live_cap: c.live_cap, store_cap: c.store_cap, authors: &crate::synced_store::NO_AUTHORS };
        let mut member = Member { store: &mut mini.store, place: &WikiDisk { shared: &shared, projects: &mini.projects, index: Some((&shared, "index.json")) }, seen: &mut mini.seen };
        assert!(offer_round(&mut member, &mut mini.mine, &folder, &mut mini.clock, T0 + 3, false).is_err());
        std::fs::set_permissions(&old, std::fs::Permissions::from_mode(0o700)).unwrap();
        mini.round(&mut c, T0 + 4).unwrap();
        assert_eq!((mini.page("team/x.md"), mini.page("projects/shop/old.md")), (None, None));
        assert_eq!(mini.store.get(&sha(b"# Secret plan\n")), None);
    }

    /// X142 10d: a purge whose page could not be removed, its host's daemon
    /// then started again: the store still names the page, so the purge
    /// removes it once it can, and it is offered to no host as new.
    #[test]
    fn a_purge_stopped_before_its_page_was_removed_is_applied_after_a_restart() {
        use std::os::unix::fs::PermissionsExt;
        let mut c = Central::new();
        c.members.insert("mini".into());
        let (mut lap, mut mini) = (Host::new("lap"), Host::new("mini"));
        lap.write("team/x.md", "# Secret plan\n");
        lap.round(&mut c, T0).unwrap();
        mini.round(&mut c, T0 + 1).unwrap();
        // Older than the file's own time: only the store says what it is.
        let through = c.head.files["team/x.md"].stamp.clone();
        c.purges = Purges::new([Purge::new("wiki", "ws-1", "team/x.md", through)]);
        c.head.files.remove("team/x.md");
        lap.round(&mut c, T0 + 2).unwrap();
        let shared = mini.shared();
        let team = shared.join("wiki/team");
        std::fs::set_permissions(&team, std::fs::Permissions::from_mode(0o500)).unwrap();
        let folder = Folder { kind: "wiki", workspace: "ws-1", is_file: WIKI_RULE, members: &c.members, purges: &c.purges, live_cap: c.live_cap, store_cap: c.store_cap, authors: &crate::synced_store::NO_AUTHORS };
        let mut member = Member { store: &mut mini.store, place: &WikiDisk { shared: &shared, projects: &[], index: Some((&shared, "index.json")) }, seen: &mut mini.seen };
        assert!(offer_round(&mut member, &mut mini.mine, &folder, &mut mini.clock, T0 + 3, false).is_err());
        std::fs::set_permissions(&team, std::fs::Permissions::from_mode(0o700)).unwrap();
        mini.restart(T0 + 4);
        for at in [5, 10] {
            mini.round(&mut c, T0 + at).unwrap();
            lap.round(&mut c, T0 + at + 1).unwrap();
        }
        assert_eq!([mini.page("team/x.md"), lap.page("team/x.md")], [None, None]);
        assert!(!c.head.files.contains_key("team/x.md"));
        assert_eq!(mini.store.get(&sha(b"# Secret plan\n")), None);
    }

    /// X142 11: a page a purge reaches that cannot be removed, its version
    /// known or not, stops its wiki's rounds until it can be; the error says
    /// so, and names no page.
    #[test]
    fn a_purge_that_cannot_remove_a_page_says_it_stops_the_wiki() {
        use std::os::unix::fs::PermissionsExt;
        for known in [true, false] {
            let (mut c, _lap, mut mini, _) = shop_everywhere();
            if !known {
                (mini.mine, mini.seen) = (Manifest::new(), Seen::new());
            }
            c.purge_now(Some(SHOP));
            let shared = mini.shared();
            let shop = shared.join("wiki/projects/shop");
            std::fs::set_permissions(&shop, std::fs::Permissions::from_mode(0o500)).unwrap();
            let folder = Folder { kind: "wiki", workspace: "ws-1", is_file: WIKI_RULE, members: &c.members, purges: &c.purges, live_cap: c.live_cap, store_cap: c.store_cap, authors: &crate::synced_store::NO_AUTHORS };
            let mut member = Member { store: &mut mini.store, place: &WikiDisk { shared: &shared, projects: &mini.projects, index: Some((&shared, "index.json")) }, seen: &mut mini.seen };
            let err = offer_round(&mut member, &mut mini.mine, &folder, &mut mini.clock, T0 + 3, false).unwrap_err();
            std::fs::set_permissions(&shop, std::fs::Permissions::from_mode(0o700)).unwrap();
            assert_eq!(format!("{err:#}"), "a purge cannot remove a page, so this wiki folder stops syncing until it can: a page of the wiki cannot be removed", "known: {known}");
        }
    }

    /// The central host's own round writes the head on its disk before its
    /// own record: a host stopped right after the round never starts again
    /// with a record that names a version its head lacks.
    #[test]
    fn the_central_hosts_own_round_writes_its_head_before_its_own_record() {
        let mut c = Central::new();
        c.write("team/naming.md", "kebab-case");
        c.own_round(T0);
        let own = c.store.load_own();
        assert_eq!(own.files.keys().map(String::as_str).collect::<Vec<_>>(), ["team/naming.md"]);
        let on_disk = c.store.load(&mut Log::new("again"), T0, &Purges::default()).unwrap();
        assert_eq!(on_disk.files, own.files);
    }

    /// The central host's own round whose head cannot be written fails and
    /// takes nothing: the head it holds for the members and its own record
    /// stay as they were.
    #[test]
    fn an_own_round_whose_head_cannot_be_written_takes_nothing() {
        let mut c = Central::new();
        c.write("team/naming.md", "kebab-case");
        c.own_round(T0);
        let head_file = c.store.dir().join("head.json");
        std::fs::remove_file(&head_file).unwrap();
        std::fs::create_dir_all(head_file.join("x")).unwrap();
        c.write("team/later.md", "not kept");
        assert!(c.try_own_round(T0 + 1).is_err());
        assert_eq!(c.head.files.keys().map(String::as_str).collect::<Vec<_>>(), ["team/naming.md"]);
        assert_eq!(c.store.load_own().files.keys().map(String::as_str).collect::<Vec<_>>(), ["team/naming.md"]);
    }

    /// The central host's own round that its head refuses names the kind
    /// of folder refused, as the daemon logs it for each kind.
    #[test]
    fn a_refused_own_round_names_its_folders_kind() {
        let mut c = Central::new();
        c.write("team/large.md", "more than the folder takes");
        c.live_cap = 1;
        let err = c.try_own_round(T0).unwrap_err();
        assert_eq!(format!("{err:#}"), "the central host's own wiki folder was refused: Full");
    }

    /// X142 12: the central host's round carried a purge out and then
    /// failed, and team files went off before one went through. A page made
    /// again under that name is a new one, and stays through a restart.
    #[test]
    fn a_page_made_again_after_a_round_that_failed_past_its_purge_stays_through_a_restart() {
        let mut c = Central::new();
        c.write("team/secret.md", "to be purged");
        c.own_round(T0);
        let after = c.purge_now(Some("team/secret.md"));
        c.write("team/large.md", "more than the folder takes");
        c.live_cap = 1;
        assert!(c.try_own_round(after).is_err(), "the folder is full");
        assert_eq!(c.page("team/secret.md"), None);
        c.purge_alone().unwrap();
        c.write("team/secret.md", "made again");
        c.restart_own();
        c.purge_alone().unwrap();
        assert_eq!(c.page("team/secret.md").as_deref(), Some("made again"));
    }

    /// The wiki in `shared` copied for each of `days`, as at night.
    fn copy_nights(shared: &std::path::Path, projects: &[String], days: &[&str]) {
        for day in days {
            assert!(crate::team_memory::copy_wiki(shared, day, projects).unwrap().is_some(), "a copy of {day}");
        }
    }

    /// Page `path` of day `day`'s copy of the wiki in `shared`.
    fn day_page(shared: &std::path::Path, day: &str, path: &str) -> Option<String> {
        std::fs::read_to_string(shared.join("history").join(day).join("wiki").join(path)).ok()
    }

    fn chmod(at: &std::path::Path, mode: u32) {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(at, std::fs::Permissions::from_mode(mode)).unwrap();
    }

    /// X142 12: a host hears of a purge days after it was made, its wiki
    /// synced or not, and copied the page each night meanwhile. The page
    /// leaves every day's copy, whatever the day's date; a page that stays
    /// keeps its days.
    #[test]
    fn a_purge_heard_of_days_later_takes_the_page_out_of_every_days_copy() {
        for synced in [true, false] {
            let (mut c, _lap, mut mini, _) = shop_everywhere();
            let after = c.purge_now(Some(SHOP));
            let (shared, days) = (mini.shared(), ["2126-12-10", "2126-12-11"]);
            copy_nights(&shared, &mini.projects, &days);
            assert!(day_page(&shared, days[1], SHOP).is_some());
            if synced {
                mini.round(&mut c, after).unwrap();
            } else {
                assert!(mini.purge_alone(&c).unwrap());
            }
            for day in days {
                assert_eq!(day_page(&shared, day, SHOP), None, "synced: {synced}, {day}");
                assert_eq!(day_page(&shared, day, "team/a.md").as_deref(), Some("v0"), "synced: {synced}, {day}");
            }
        }
    }

    /// X142 12: of a purge of the whole wiki too: a page made after it
    /// stays by its time, and so do its days.
    #[test]
    fn a_page_made_after_a_purge_of_the_whole_wiki_keeps_its_days() {
        let (mut c, _lap, mut mini, _) = shop_everywhere();
        c.purge_now(None);
        mini.write("team/new.md", "made after it");
        let shared = mini.shared();
        copy_nights(&shared, &mini.projects, &["2126-12-10"]);
        assert!(mini.purge_alone(&c).unwrap());
        assert_eq!(mini.page("team/new.md").as_deref(), Some("made after it"));
        assert_eq!(day_page(&shared, "2126-12-10", "team/new.md").as_deref(), Some("made after it"));
        assert_eq!([SHOP, "team/a.md"].map(|path| day_page(&shared, "2126-12-10", path)), [None, None]);
    }

    /// X142 12: a page that cannot be removed for some days is copied each
    /// night meanwhile. Once it can be, it leaves those days with the wiki.
    #[test]
    fn a_page_a_purge_could_not_remove_for_days_leaves_the_days_copied_meanwhile() {
        let mut c = Central::new();
        c.write("team/secret.md", "to be purged");
        c.write("projects/shop/a.md", "stays");
        c.projects.push("shop".into());
        c.own_round(T0);
        let after = c.purge_now(Some("team/secret.md"));
        let shared = c.shared();
        chmod(&shared.join("wiki/team"), 0o500);
        for (n, day) in ["2126-12-10", "2126-12-11"].into_iter().enumerate() {
            assert!(c.try_own_round(after + n as u64).is_err());
            copy_nights(&shared, &c.projects, &[day]);
            assert!(day_page(&shared, day, "team/secret.md").is_some());
        }
        chmod(&shared.join("wiki/team"), 0o700);
        c.own_round(after + 10);
        assert_eq!(c.page("team/secret.md"), None);
        for day in ["2126-12-10", "2126-12-11"] {
            assert_eq!(day_page(&shared, day, "team/secret.md"), None, "{day}");
            assert_eq!(day_page(&shared, day, "projects/shop/a.md").as_deref(), Some("stays"), "{day}");
        }
    }

    /// X142 12: a purge stopped at a day's copy has left the wiki, and is
    /// not done: the host's record still names the page, so it is done
    /// again after a restart, on the central host and on a member alike.
    #[test]
    fn a_purge_stopped_at_a_days_copy_is_done_again_after_a_restart() {
        let (mut c, _lap, mut mini, _) = shop_everywhere();
        c.purge_now(Some(SHOP));
        let day = "2126-12-10";
        let folder = |shared: &std::path::Path| shared.join("history").join(day).join("wiki/projects/shop");
        for (shared, projects) in [(c.shared(), &c.projects), (mini.shared(), &mini.projects)] {
            copy_nights(&shared, projects, &[day]);
            chmod(&folder(&shared), 0o500);
        }
        for err in [c.purge_alone().unwrap_err(), mini.purge_alone(&c).unwrap_err()] {
            assert_eq!(format!("{err:#}"), "a purge cannot remove a page, so this wiki folder stops syncing until it can: a page of a day's copy of the wiki cannot be removed");
        }
        assert_eq!([c.page(SHOP), mini.page(SHOP)], [None, None]);
        c.restart_own();
        mini.restart(T0 + 100);
        assert!(c.purge_alone().is_err() && mini.purge_alone(&c).is_err());
        for shared in [c.shared(), mini.shared()] {
            chmod(&folder(&shared), 0o700);
        }
        c.purge_alone().unwrap();
        mini.purge_alone(&c).unwrap();
        for shared in [c.shared(), mini.shared()] {
            assert_eq!(day_page(&shared, day, SHOP), None);
            assert_eq!(day_page(&shared, day, "team/a.md").as_deref(), Some("v0"));
        }
    }

    /// X142 12: until a purge stopped at a day's copy is done, the host's
    /// record still names the page, so one made again meanwhile goes too,
    /// on the central host and on a member alike; one made after it stays.
    #[test]
    fn a_page_made_again_while_its_purge_is_stopped_at_a_days_copy_goes_too() {
        let (mut c, _lap, mut mini, _) = shop_everywhere();
        c.purge_now(Some(SHOP));
        let folder = |shared: &std::path::Path| shared.join("history/2126-12-10/wiki/projects/shop");
        for (shared, projects) in [(c.shared(), &c.projects), (mini.shared(), &mini.projects)] {
            copy_nights(&shared, projects, &["2126-12-10"]);
            chmod(&folder(&shared), 0o500);
        }
        assert!(c.purge_alone().is_err() && mini.purge_alone(&c).is_err());
        assert_eq!([c.page(SHOP), mini.page(SHOP)], [None, None]);
        c.write(SHOP, "made again");
        mini.write(SHOP, "made again");
        for shared in [c.shared(), mini.shared()] {
            chmod(&folder(&shared), 0o700);
        }
        c.purge_alone().unwrap();
        mini.purge_alone(&c).unwrap();
        assert_eq!([c.page(SHOP), mini.page(SHOP)], [None, None]);
        c.write(SHOP, "made after it");
        mini.write(SHOP, "made after it");
        c.purge_alone().unwrap();
        mini.purge_alone(&c).unwrap();
        assert_eq!([c.page(SHOP), mini.page(SHOP)].map(|p| p.as_deref() == Some("made after it")), [true, true]);
    }

    /// X142 12: a purge that removed a page and then stopped at a day's copy
    /// takes the page's title out of the host's index file all the same; a
    /// page that stays keeps its own. So also for files no version is known
    /// of.
    #[test]
    fn a_purge_stopped_at_a_days_copy_leaves_no_title_of_a_page_it_removed() {
        for known in [true, false] {
            let (mut c, _lap, mut mini, _) = shop_everywhere();
            mini.write("team/a.md", "# Secret plan\n");
            c.purge_now(None);
            mini.write("team/new.md", "# Made after it\n");
            let shared = mini.shared();
            let mut index = crate::team_memory::WikiIndex::default();
            index.refresh(&shared, &mini.projects, &mut u64::MAX.clone());
            index.save(&shared, "index.json").unwrap();
            let titles = || std::fs::read_to_string(shared.join("index.json")).unwrap();
            assert!(titles().contains("Secret plan") && titles().contains("Made after it"));
            if !known {
                (mini.mine, mini.seen) = (Manifest::new(), Seen::new());
            }
            copy_nights(&shared, &mini.projects, &["2126-12-10"]);
            chmod(&shared.join("history/2126-12-10/wiki/projects/shop"), 0o500);
            assert!(mini.purge_alone(&c).is_err(), "known: {known}");
            assert_eq!(mini.page("team/a.md"), None, "known: {known}");
            assert!(!titles().contains("Secret plan"), "known: {known}");
            assert!(titles().contains("Made after it"), "known: {known}");
            chmod(&shared.join("history/2126-12-10/wiki/projects/shop"), 0o700);
        }
    }

    /// X142 12: a file no version is known of is named by the wiki alone,
    /// so it leaves the wiki only once its days are clean.
    #[test]
    fn a_file_of_no_known_version_stays_until_its_days_are_clean() {
        let (mut c, _lap, mut mini, _) = shop_everywhere();
        (mini.mine, mini.seen) = (Manifest::new(), Seen::new());
        c.purge_now(Some(SHOP));
        let shared = mini.shared();
        copy_nights(&shared, &mini.projects, &["2126-12-10"]);
        let folder = shared.join("history/2126-12-10/wiki/projects/shop");
        chmod(&folder, 0o500);
        assert!(mini.purge_alone(&c).is_err());
        assert!(mini.page(SHOP).is_some());
        chmod(&folder, 0o700);
        assert!(mini.purge_alone(&c).unwrap());
        assert_eq!((mini.page(SHOP), day_page(&shared, "2126-12-10", SHOP)), (None, None));
    }

    /// X142 12: a night's copy under way may have read the page already:
    /// the purge is not done until the copy is.
    #[test]
    fn a_purge_during_a_copy_of_the_wiki_is_done_after_it() {
        use std::os::unix::io::AsRawFd;
        let (mut c, _lap, mut mini, _) = shop_everywhere();
        c.purge_now(Some(SHOP));
        let shared = mini.shared();
        copy_nights(&shared, &mini.projects, &["2126-12-10"]);
        let lock = std::fs::File::open(shared.join("history/.copy.lock")).unwrap();
        assert_eq!(unsafe { libc::flock(lock.as_raw_fd(), libc::LOCK_EX | libc::LOCK_NB) }, 0);
        let err = mini.purge_alone(&c).unwrap_err();
        assert!(!err.is::<PurgeStopped>(), "nothing to warn of: {err:#}");
        assert!(day_page(&shared, "2126-12-10", SHOP).is_some());
        // Let go outright, as the lock does: closing the file would not
        // while a process forked meanwhile, by a test running beside this
        // one, still holds it until it runs its program.
        assert_eq!(unsafe { libc::flock(lock.as_raw_fd(), libc::LOCK_UN) }, 0);
        drop(lock);
        mini.purge_alone(&c).unwrap();
        assert_eq!((mini.page(SHOP), day_page(&shared, "2126-12-10", SHOP)), (None, None));
    }

    /// X142 10d: a host an earlier build stopped after its store was
    /// cleaned and before the page was removed: no version of the file is
    /// known, and its purge is later than the file, so it goes.
    #[test]
    fn a_purge_stopped_after_the_store_was_cleaned_still_removes_the_page() {
        let mut c = Central::new();
        c.members.insert("mini".into());
        let (mut lap, mut mini) = (Host::new("lap"), Host::new("mini"));
        lap.write("team/x.md", "# Secret plan\n");
        lap.round(&mut c, T0).unwrap();
        mini.round(&mut c, T0 + 1).unwrap();
        let after = c.purge_now(Some("team/x.md"));
        mini.store.purge(&mut mini.seen.record(&mini.mine), &c.purges, &BTreeSet::new()).unwrap();
        mini.restart(after);
        for at in [1, 10] {
            mini.round(&mut c, after + at).unwrap();
            lap.round(&mut c, after + at + 1).unwrap();
        }
        assert_eq!([mini.page("team/x.md"), lap.page("team/x.md")], [None, None]);
        assert!(!c.head.files.contains_key("team/x.md"));
    }

    /// A page whose blob left this host's store (a sweep) is read again at
    /// the next round, though its file did not change: the round still
    /// holds every blob it names.
    #[test]
    fn a_page_whose_blob_left_the_store_is_read_again_and_the_round_goes_on() {
        let mut c = Central::new();
        let mut lap = Host::new("lap");
        lap.write("team/a.md", "abc");
        lap.round(&mut c, T0).unwrap();
        let name: String = sha(b"abc").0.iter().map(|b| format!("{b:02x}")).collect();
        std::fs::remove_file(lap.store.dir().join("objects").join(&name[..2]).join(&name)).unwrap();
        let (_, sent) = lap.round_sent(&mut c, T0 + 1).unwrap();
        assert_eq!(sent.blobs, BTreeMap::new(), "nothing changed to send");
        assert_eq!(lap.store.get(&sha(b"abc")), Some(b"abc".to_vec()));
    }

    /// A head that cannot be saved does not undo the round: the pages it
    /// wrote are the member's, and the next round offers none of them as
    /// its own edit.
    #[test]
    fn a_round_that_cannot_save_its_head_keeps_its_new_manifest() {
        let mut c = Central::new();
        c.members.insert("mini".into());
        let (mut lap, mut mini) = (Host::new("lap"), Host::new("mini"));
        mini.write("team/b.md", "from mini");
        mini.round(&mut c, T0).unwrap();
        // A folder where the head's file goes: no save of it can succeed.
        std::fs::create_dir_all(lap.store.dir().join("head.json/x")).unwrap();
        lap.write("team/a.md", "from lap");
        lap.round(&mut c, T0 + 1).unwrap();
        assert_eq!(lap.page("team/b.md").as_deref(), Some("from mini"));
        let (_, sent) = lap.round_sent(&mut c, T0 + 2).unwrap();
        assert_eq!(sent.blobs, BTreeMap::new());
        assert_eq!((c.head.files["team/a.md"].stamp.member.as_str(), c.head.files["team/b.md"].stamp.member.as_str()), ("lap", "mini"));
    }

    /// The host's stores together are held to their cap: another
    /// workspace's store counts too.
    #[test]
    fn an_offer_that_would_take_the_hosts_stores_past_their_cap_is_refused_whole() {
        let mut c = Central::new();
        c.store_cap = 10;
        let other = Store::open(c._team.path(), "wiki", "ws-2", &["ws-2".to_string()]).unwrap();
        other.put(b"1234567").unwrap();
        let m = |name: &str, n: u32, blob: &[u8]| Manifest::from([(name.to_string(), page(stamp(T0, n, "lap"), Some(sha(blob))))]);
        c.receive("lap", m("team/a.md", 0, b"abc"), &[b"abc"]).unwrap();
        let before = c.head.clone();
        assert_eq!(c.receive("lap", m("team/b.md", 1, b"d"), &[b"d"]), Err(Refused::Full));
        assert_eq!((c.head == before, c.store.get(&sha(b"d"))), (true, None));
    }

    /// A page edited after the round read the wiki is not written over or
    /// removed: the edit is the next round's change.
    #[test]
    fn a_page_edited_during_a_round_keeps_its_edit() {
        let lap = Host::new("lap");
        lap.write("team/a.md", "read\n");
        lap.write("team/b.md", "read\n");
        let disk = snapshot(&lap.store, &WikiDisk { shared: &lap.shared(), projects: &[], index: None }, &mut Seen::new(), &Marks::new()).unwrap();
        lap.write("team/a.md", "edited meanwhile\n");
        lap.write("team/b.md", "edited meanwhile\n");
        let theirs = lap.store.put(b"theirs\n").unwrap();
        let taken = Taken {
            files: Manifest::from([("team/a.md".to_string(), page(stamp(T0, 0, "mini"), Some(theirs)))]),
            left_out: vec!["team/b.md".to_string()],
        };
        write_taken(&lap.store, &WikiDisk { shared: &lap.shared(), projects: &[], index: None }, &disk, &taken, &Marks::new(), &mut Seen::new()).unwrap();
        assert_eq!(lap.page("team/a.md").as_deref(), Some("edited meanwhile\n"));
        assert_eq!(lap.page("team/b.md").as_deref(), Some("edited meanwhile\n"));
    }

    /// The errors of writing or removing a page name no page: they reach
    /// the app.
    #[test]
    fn a_rounds_errors_name_no_page() {
        use crate::team_memory::{wiki_put, wiki_remove};
        let outside = tempfile::tempdir().unwrap();
        let mini = Host::new("mini");
        std::fs::remove_dir(mini.shared().join("wiki/team")).unwrap();
        std::os::unix::fs::symlink(outside.path(), mini.shared().join("wiki/team")).unwrap();
        let err = wiki_put(&mini.shared(), "team/secret-plan.md", b"x", &[]).unwrap_err().to_string();
        assert!(!err.contains("secret-plan"), "{err}");
        let err = wiki_remove(&mini.shared(), "team/secret-plan.md").unwrap_err().to_string();
        assert!(!err.contains("secret-plan"), "{err}");
    }

    /// A host where no teammate has worked has no wiki folders: a round
    /// that brings it one team page leaves the wiki available there.
    #[test]
    fn a_round_on_a_host_with_no_teammate_leaves_the_wiki_available() {
        let team = tempfile::tempdir().unwrap();
        let store = Store::open(team.path(), "wiki", "ws-1", &["ws-1".to_string()]).unwrap();
        let shared = team.path().join(".shared/ws-1");
        let b = store.put(b"# Naming\n").unwrap();
        let taken = Taken { files: Manifest::from([("team/naming.md".to_string(), page(stamp(T0, 0, "lap"), Some(b)))]), left_out: Vec::new() };
        assert_eq!(write_taken(&store, &WikiDisk { shared: &shared, projects: &[], index: None }, &Disk::new(), &taken, &Marks::new(), &mut Seen::new()).unwrap(), BTreeSet::new());
        assert_eq!(std::fs::read_to_string(shared.join("wiki/team/naming.md")).unwrap(), "# Naming\n");
        assert_eq!(crate::team_memory::wiki_ready(&shared), Some(shared.join("wiki")));
    }

    #[test]
    fn a_link_at_one_pages_path_skips_that_page_and_the_round_goes_on() {
        let outside = tempfile::tempdir().unwrap();
        let mini = Host::new("mini");
        std::os::unix::fs::symlink(outside.path().join("x"), mini.shared().join("wiki/team/a.md")).unwrap();
        let (a, b) = (mini.store.put(b"a\n").unwrap(), mini.store.put(b"b\n").unwrap());
        let taken = Taken {
            files: Manifest::from([
                ("team/a.md".to_string(), page(stamp(T0, 0, "lap"), Some(a))),
                ("team/b.md".to_string(), page(stamp(T0, 1, "lap"), Some(b))),
            ]),
            left_out: Vec::new(),
        };
        let skipped = write_taken(&mini.store, &WikiDisk { shared: &mini.shared(), projects: &[], index: None }, &Disk::new(), &taken, &Marks::new(), &mut Seen::new()).unwrap();
        assert_eq!(skipped.len(), 1);
        assert_eq!(mini.page("team/b.md").as_deref(), Some("b\n"));
        assert!(!outside.path().join("x").exists());
    }

    /// Three hosts in step, their wiki an index and two pages.
    fn three_in_step() -> (Central, Host, Host) {
        let mut c = Central::new();
        c.members.insert("mini".into());
        let (mut lap, mut mini) = (Host::new("lap"), Host::new("mini"));
        for (path, text) in PAGES {
            lap.write(path, text);
        }
        lap.round(&mut c, T0).unwrap();
        mini.round(&mut c, T0 + 1).unwrap();
        c.own_round(T0 + 2);
        (c, lap, mini)
    }

    const PAGES: [(&str, &str); 3] = [("index.md", "# Wiki\n"), ("team/a.md", "a\n"), ("team/b.md", "b\n")];

    /// Two more rounds of every host, then each one's texts of `paths`.
    fn after_more_rounds(c: &mut Central, lap: &mut Host, mini: &mut Host, paths: &[&str]) -> Vec<(&'static str, Vec<Option<String>>)> {
        for at in [T0 + 20, T0 + 30] {
            lap.round(c, at).unwrap();
            mini.round(c, at + 1).unwrap();
            c.own_round(at + 2);
        }
        assert!(!c.head.files.keys().any(|p| p.starts_with("conflicts/")), "nothing is set aside");
        let texts = |page: &dyn Fn(&str) -> Option<String>| paths.iter().map(|p| page(p)).collect::<Vec<_>>();
        vec![("central", texts(&|p| c.page(p))), ("lap", texts(&|p| lap.page(p))), ("mini", texts(&|p| mini.page(p)))]
    }

    /// `change` made to the wiki of a host in step, the member `lap` or the
    /// central host, before its next round: what every host has of `paths`
    /// after it.
    fn after_a_change(on_central: bool, change: &dyn Fn(&std::path::Path), paths: &[&str]) -> Vec<(&'static str, Vec<Option<String>>)> {
        let (mut c, mut lap, mut mini) = three_in_step();
        change(&if on_central { c.shared() } else { lap.shared() });
        if on_central {
            c.own_round(T0 + 10);
        } else {
            lap.round(&mut c, T0 + 10).unwrap();
        }
        after_more_rounds(&mut c, &mut lap, &mut mini, paths)
    }

    /// Every host has the pages of [`PAGES`] as they were.
    fn every_page_is_everywhere(on_central: bool, change: &dyn Fn(&std::path::Path)) {
        for (host, texts) in after_a_change(on_central, change, &["index.md", "team/a.md", "team/b.md"]) {
            assert_eq!(texts, [Some("# Wiki\n".to_string()), Some("a\n".into()), Some("b\n".into())], "{host}");
        }
    }

    fn no_wiki_folder(shared: &std::path::Path) {
        std::fs::remove_dir_all(shared.join("wiki")).unwrap();
    }

    fn an_empty_wiki_folder(shared: &std::path::Path) {
        no_wiki_folder(shared);
        crate::team_memory::ensure_wiki_folders(shared).unwrap();
    }

    /// As a chat's start makes it again: an empty index beside the folders.
    fn a_wiki_folder_a_chat_made(shared: &std::path::Path) {
        no_wiki_folder(shared);
        crate::team_memory::ensure_on(&shared.join("../../0123456789ab"), shared, true).unwrap();
        assert_eq!(std::fs::read_to_string(shared.join("wiki/index.md")).unwrap(), "");
    }

    /// X142 6c: a wiki folder that is gone is no delete of its pages: they
    /// are written again on that host and stay on every other.
    #[test]
    fn a_members_missing_wiki_folder_deletes_no_page_and_is_written_again() {
        every_page_is_everywhere(false, &no_wiki_folder);
    }

    #[test]
    fn the_central_hosts_missing_wiki_folder_deletes_no_page_and_is_written_again() {
        every_page_is_everywhere(true, &no_wiki_folder);
    }

    #[test]
    fn a_members_empty_wiki_folder_deletes_no_page_and_is_written_again() {
        every_page_is_everywhere(false, &an_empty_wiki_folder);
    }

    #[test]
    fn the_central_hosts_empty_wiki_folder_deletes_no_page_and_is_written_again() {
        every_page_is_everywhere(true, &an_empty_wiki_folder);
    }

    #[test]
    fn a_members_wiki_folder_made_again_by_a_chat_deletes_no_page() {
        every_page_is_everywhere(false, &a_wiki_folder_a_chat_made);
    }

    #[test]
    fn the_central_hosts_wiki_folder_made_again_by_a_chat_deletes_no_page() {
        every_page_is_everywhere(true, &a_wiki_folder_a_chat_made);
    }

    /// X142 6c: a round over a folder that cannot be listed stops with that
    /// as its reason, and nothing is deleted or sent. It goes on by itself
    /// once the folder can be listed.
    fn an_unlisted_folder_stops_the_round(on_central: bool, folder: &str, put: Unlisted, why: &str) {
        use std::os::unix::fs::PermissionsExt;
        let (mut c, mut lap, mut mini) = three_in_step();
        (c.projects, lap.projects) = (vec!["shop".into()], vec!["shop".into()]);
        let wiki = if on_central { c.shared() } else { lap.shared() }.join("wiki");
        std::fs::write(wiki.join("team/a.md"), "a, changed\n").unwrap();
        for sub in ["projects/shop", "conflicts"] {
            std::fs::create_dir_all(wiki.join(sub)).unwrap();
        }
        let at = if folder.is_empty() { wiki.clone() } else { wiki.join(folder) };
        // Beside the wiki, with the pages in it.
        let away = wiki.parent().unwrap().join("away");
        match put {
            Unlisted::Mode(mode) => std::fs::set_permissions(&at, std::fs::Permissions::from_mode(mode)).unwrap(),
            Unlisted::Link | Unlisted::File => std::fs::rename(&at, &away).unwrap(),
        }
        match put {
            Unlisted::Mode(_) => {}
            Unlisted::Link => std::os::unix::fs::symlink(&away, &at).unwrap(),
            Unlisted::File => std::fs::write(&at, "a file\n").unwrap(),
        }
        let stopped = if on_central { c.try_own_round(T0 + 10).err() } else { lap.round_of(&mut c, T0 + 10).err() };
        mini.round(&mut c, T0 + 11).unwrap();
        match put {
            Unlisted::Mode(_) => std::fs::set_permissions(&at, std::fs::Permissions::from_mode(0o700)).unwrap(),
            Unlisted::Link | Unlisted::File => {
                std::fs::remove_file(&at).unwrap();
                std::fs::rename(&away, &at).unwrap();
            }
        }
        let case = format!("{folder}, {put:?}");
        assert_eq!(stopped.map(|e| e.to_string()).as_deref(), Some(why), "{case}");
        assert_eq!((mini.page("team/a.md").as_deref(), mini.page("team/b.md").as_deref()), (Some("a\n"), Some("b\n")), "{case}");
        for (host, texts) in after_more_rounds(&mut c, &mut lap, &mut mini, &["index.md", "team/a.md", "team/b.md"]) {
            assert_eq!(texts, [Some("# Wiki\n".to_string()), Some("a, changed\n".into()), Some("b\n".into())], "{host}, {case}");
        }
    }

    /// Why a folder of the wiki cannot be listed: its mode, or a link or a
    /// file in its place.
    #[derive(Debug, Clone, Copy)]
    enum Unlisted {
        Mode(u32),
        Link,
        File,
    }

    /// Each folder of the wiki that cannot be opened, whose entries cannot
    /// be looked at (0600), or that is no folder, and the reason its round
    /// gives.
    const UNLISTED: [(&str, Unlisted, &str); 17] = [
        ("team", Unlisted::Link, "a folder of the wiki is not a folder"),
        ("team", Unlisted::File, "a folder of the wiki is not a folder"),
        ("", Unlisted::Link, "a folder of the wiki is not a folder"),
        ("", Unlisted::File, "a folder of the wiki is not a folder"),
        ("projects", Unlisted::Link, "a folder of the wiki is not a folder"),
        ("projects", Unlisted::File, "a folder of the wiki is not a folder"),
        ("projects/shop", Unlisted::Link, "a folder of the wiki is not a folder"),
        ("projects/shop", Unlisted::File, "a folder of the wiki is not a folder"),
        ("conflicts", Unlisted::Link, "a folder of the wiki is not a folder"),
        ("conflicts", Unlisted::File, "a folder of the wiki is not a folder"),
        ("", Unlisted::Mode(0o000), "a folder of the wiki cannot be listed"),
        ("team", Unlisted::Mode(0o000), "a folder of the wiki cannot be listed"),
        ("team", Unlisted::Mode(0o600), "a page of the wiki cannot be read"),
        ("projects", Unlisted::Mode(0o000), "a folder of the wiki cannot be listed"),
        ("projects", Unlisted::Mode(0o600), "a folder of the wiki cannot be listed"),
        ("projects/shop", Unlisted::Mode(0o000), "a folder of the wiki cannot be listed"),
        ("conflicts", Unlisted::Mode(0o000), "a folder of the wiki cannot be listed"),
    ];

    #[test]
    fn a_member_that_cannot_list_a_wiki_folder_stops_its_round_and_deletes_no_page() {
        for (folder, put, why) in UNLISTED {
            an_unlisted_folder_stops_the_round(false, folder, put, why);
        }
    }

    #[test]
    fn a_central_host_that_cannot_list_a_wiki_folder_stops_its_round_and_deletes_no_page() {
        for (folder, put, why) in UNLISTED {
            an_unlisted_folder_stops_the_round(true, folder, put, why);
        }
    }

    /// X142 6c: a file in `projects/` whose name no project has, such as
    /// the Finder's, stops no round.
    #[test]
    fn a_stray_file_among_the_projects_stops_no_round() {
        let stray = |shared: &std::path::Path| std::fs::write(shared.join("wiki/projects/.DS_Store"), "x").unwrap();
        every_page_is_everywhere(false, &stray);
        every_page_is_everywhere(true, &stray);
    }

    /// X142 6c: nor does a file or a link there named as a project could
    /// be, when this host knows no such project. The link is not followed.
    #[test]
    fn a_stray_file_named_like_an_unknown_project_stops_no_round() {
        let file = |shared: &std::path::Path| std::fs::write(shared.join("wiki/projects/todo"), "x").unwrap();
        let link = |shared: &std::path::Path| std::os::unix::fs::symlink(shared.join("elsewhere"), shared.join("wiki/projects/todo")).unwrap();
        for on_central in [false, true] {
            every_page_is_everywhere(on_central, &file);
            every_page_is_everywhere(on_central, &link);
        }
    }

    /// X142 10d: a project this host knew and no longer knows deletes no
    /// page, whatever is where its folder was; known again, it is written.
    #[test]
    fn a_project_no_longer_known_deletes_no_page_whatever_is_in_its_place() {
        for (on_central, a_file) in [(false, false), (false, true), (true, false), (true, true)] {
            let about = format!("on the central host: {on_central}, a file: {a_file}");
            let (mut c, mut lap, mut mini) = three_in_step();
            for projects in [&mut c.projects, &mut lap.projects, &mut mini.projects] {
                projects.push("shop".into());
            }
            mini.write(SHOP, "from mini");
            mini.round(&mut c, T0 + 3).unwrap();
            lap.round(&mut c, T0 + 4).unwrap();
            c.own_round(T0 + 5);
            if on_central { c.projects.clear() } else { lap.projects.clear() }
            let folder = if on_central { c.shared() } else { lap.shared() }.join("wiki/projects/shop");
            std::fs::remove_dir_all(&folder).unwrap();
            if a_file {
                std::fs::write(&folder, "x").unwrap();
            }
            for (host, texts) in after_more_rounds(&mut c, &mut lap, &mut mini, &[SHOP]) {
                let without = host == if on_central { "central" } else { "lap" };
                assert_eq!(texts, [(!without).then(|| "from mini".to_string())], "{host}, {about}");
            }
            if a_file {
                std::fs::remove_file(&folder).unwrap();
            }
            if on_central { c.projects.push("shop".into()) } else { lap.projects.push("shop".into()) }
            for (host, texts) in after_more_rounds(&mut c, &mut lap, &mut mini, &[SHOP]) {
                assert_eq!(texts, [Some("from mini".to_string())], "known again: {host}, {about}");
            }
        }
    }

    /// X142 6c: `team/` or `index.md` in another letter case is the same
    /// folder or page where the disk takes it so, as a Mac's does.
    #[test]
    fn a_wiki_folder_in_another_letter_case_deletes_no_page() {
        let probe = tempfile::tempdir().unwrap();
        std::fs::write(probe.path().join("a"), "").unwrap();
        if !probe.path().join("A").exists() {
            return;
        }
        for (from, to) in [("team", "Team"), ("index.md", "Index.md")] {
            let renamed = |shared: &std::path::Path| std::fs::rename(shared.join("wiki").join(from), shared.join("wiki").join(to)).unwrap();
            every_page_is_everywhere(false, &renamed);
            every_page_is_everywhere(true, &renamed);
        }
    }

    /// The same of a known project's folder.
    #[test]
    fn a_project_folder_in_another_letter_case_deletes_no_page() {
        let probe = tempfile::tempdir().unwrap();
        std::fs::write(probe.path().join("a"), "").unwrap();
        if !probe.path().join("A").exists() {
            return;
        }
        for on_central in [false, true] {
            let (mut c, mut lap, mut mini) = three_in_step();
            for projects in [&mut c.projects, &mut lap.projects, &mut mini.projects] {
                projects.push("shop".into());
            }
            mini.write(SHOP, "from mini");
            mini.round(&mut c, T0 + 3).unwrap();
            lap.round(&mut c, T0 + 4).unwrap();
            c.own_round(T0 + 5);
            let projects = if on_central { c.shared() } else { lap.shared() }.join("wiki/projects");
            std::fs::rename(projects.join("shop"), projects.join("Shop")).unwrap();
            for (host, texts) in after_more_rounds(&mut c, &mut lap, &mut mini, &[SHOP]) {
                assert_eq!(texts, [Some("from mini".to_string())], "{host}, on the central host: {on_central}");
            }
        }
    }

    /// X142 6c: a page missing from a folder that still has pages is
    /// deleted on every host.
    #[test]
    fn a_page_deleted_beside_others_is_deleted_on_every_host() {
        for on_central in [false, true] {
            let gone = |shared: &std::path::Path| std::fs::remove_file(shared.join("wiki/team/a.md")).unwrap();
            for (host, texts) in after_a_change(on_central, &gone, &["index.md", "team/a.md", "team/b.md"]) {
                assert_eq!(texts, [Some("# Wiki\n".to_string()), None, Some("b\n".into())], "{host}, on the central host: {on_central}");
            }
        }
    }

    /// X142 6c: a wiki whose last page is removed by hand reads as a folder
    /// that is gone, so the page comes back; a purge of the wiki removes it
    /// for good.
    #[test]
    fn the_last_page_removed_by_hand_comes_back_and_a_purge_of_the_wiki_removes_it() {
        for on_central in [false, true] {
            let mut c = Central::new();
            c.members.insert("mini".into());
            let (mut lap, mut mini) = (Host::new("lap"), Host::new("mini"));
            lap.write("team/only.md", "only\n");
            lap.round(&mut c, T0).unwrap();
            c.own_round(T0 + 1);
            let shared = if on_central { c.shared() } else { lap.shared() };
            std::fs::remove_file(shared.join("wiki/team/only.md")).unwrap();
            for (host, texts) in after_more_rounds(&mut c, &mut lap, &mut mini, &["team/only.md"]) {
                assert_eq!(texts, [Some("only\n".to_string())], "{host}, on the central host: {on_central}");
            }
            let after = c.purge_now(None);
            for at in [after, after + 10] {
                lap.round(&mut c, at).unwrap();
                mini.round(&mut c, at + 1).unwrap();
                c.own_round(at + 2);
            }
            assert_eq!((c.page("team/only.md"), lap.page("team/only.md"), mini.page("team/only.md")), (None, None, None));
        }
    }

    /// A wiki with no page yet goes round as before, and a host new to it
    /// gets the pages of the others.
    #[test]
    fn a_wiki_with_no_page_yet_goes_round_and_takes_the_first_one() {
        let mut c = Central::new();
        c.members.insert("mini".into());
        let (mut lap, mut mini) = (Host::new("lap"), Host::new("mini"));
        lap.write("index.md", "");
        assert_eq!(after_more_rounds(&mut c, &mut lap, &mut mini, &["index.md"]), [("central", vec![None]), ("lap", vec![Some(String::new())]), ("mini", vec![None])]);
        mini.write("team/first.md", "first\n");
        for (host, texts) in after_more_rounds(&mut c, &mut lap, &mut mini, &["team/first.md"]) {
            assert_eq!(texts, [Some("first\n".to_string())], "{host}");
        }
    }

    /// X142 6c: a page a teammate adds to a wiki folder made again is kept
    /// and goes to every host, beside the pages written there again.
    #[test]
    fn a_page_added_to_a_wiki_folder_made_again_is_kept_beside_the_others() {
        for on_central in [false, true] {
            let added = |shared: &std::path::Path| {
                a_wiki_folder_a_chat_made(shared);
                std::fs::write(shared.join("wiki/team/new.md"), "new\n").unwrap();
            };
            for (host, texts) in after_a_change(on_central, &added, &["index.md", "team/a.md", "team/b.md", "team/new.md"]) {
                assert_eq!(texts, [Some("# Wiki\n".to_string()), Some("a\n".into()), Some("b\n".into()), Some("new\n".into())], "{host}, on the central host: {on_central}");
            }
        }
    }

    /// The same for an edit of a page there: it is kept on every host.
    #[test]
    fn an_edit_in_a_wiki_folder_made_again_is_kept() {
        for on_central in [false, true] {
            let edited = |shared: &std::path::Path| {
                an_empty_wiki_folder(shared);
                std::fs::write(shared.join("wiki/team/a.md"), "a, edited\n").unwrap();
            };
            for (host, texts) in after_a_change(on_central, &edited, &["team/a.md"]) {
                assert_eq!(texts, [Some("a, edited\n".to_string())], "{host}, on the central host: {on_central}");
            }
        }
    }

    /// X142 7a: a wiki folder that is gone clears no mark: the page comes
    /// back with its line, and its copy with it.
    #[test]
    fn a_wiki_folder_that_is_gone_clears_no_mark() {
        let mut c = Central::new();
        let (mut lap, mut mini) = (Host::new("lap"), Host::new("mini"));
        let path = two_edits_at_once(&mut c, &mut lap, &mut mini);
        mini.round(&mut c, T0 + 6).unwrap();
        no_wiki_folder(&lap.shared());
        lap.round(&mut c, T0 + 10).unwrap();
        mini.round(&mut c, T0 + 11).unwrap();
        for host in [&lap, &mini] {
            assert_eq!(host.page("team/a.md"), Some(marked(&path, "mini's edit")));
            assert_eq!(host.page(&path).as_deref(), Some("lap's edit"));
        }
    }

    /// The hosts of [`three_in_step`], the wiki folder of the member `lap`
    /// or of the central host gone, and its round that writes the pages there
    /// again cut short. A daemon that stopped starts again, with only what
    /// its store kept.
    fn written_again_in_part(on_central: bool, cut: Cut) -> (Central, Host, Host) {
        let (mut c, mut lap, mini) = three_in_step();
        cut_short(&mut c, &mut lap, on_central, cut, T0 + 10);
        (c, lap, mini)
    }

    /// The wiki folder of `lap` or of the central host gone, and its next
    /// round, at `at`, cut short, as [`written_again_in_part`] says.
    fn cut_short(c: &mut Central, lap: &mut Host, on_central: bool, cut: Cut, at: u64) {
        no_wiki_folder(&if on_central { c.shared() } else { lap.shared() });
        lap.store.flush(at - 1).unwrap();
        (c.cut, lap.cut) = if on_central { (Some(cut), None) } else { (None, Some(cut)) };
        let round = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            if on_central {
                c.own_round(at);
            } else {
                lap.round(c, at).unwrap();
            }
        }));
        assert_eq!(round.is_err(), matches!(cut, Cut::Stop(_)));
        (c.cut, lap.cut) = (None, None);
        match cut {
            Cut::Stop(_) if on_central => c.restart_own(),
            Cut::Stop(_) => (lap.mine, lap.seen) = load_mine(&lap.store, &mut lap.clock, at + 1).unwrap(),
            Cut::NoRoom(_) | Cut::ChatStarts => {}
        }
    }

    /// X142 6c: a central host whose wiki folder is gone goes on, though a
    /// purge took the text of a version only its own record still names.
    #[test]
    fn a_central_host_whose_wiki_folder_is_gone_goes_on_after_a_purge() {
        let (mut c, mut lap, mut mini) = three_in_step();
        lap.write("team/a.md", "a, from lap\n");
        lap.round(&mut c, T0 + 3).unwrap();
        let after = c.purge_now(Some("team/b.md"));
        c.store.purge(&mut c.head, &c.purges, &BTreeSet::new()).unwrap();
        no_wiki_folder(&c.shared());
        for at in [after, after + 10] {
            c.own_round(at);
            lap.round(&mut c, at + 1).unwrap();
            mini.round(&mut c, at + 2).unwrap();
        }
        for (host, a, b) in [("central", c.page("team/a.md"), c.page("team/b.md")), ("lap", lap.page("team/a.md"), lap.page("team/b.md")), ("mini", mini.page("team/a.md"), mini.page("team/b.md"))] {
            assert_eq!((a.as_deref(), b), (Some("a, from lap\n"), None), "{host}");
        }
    }

    /// X142 6c: the same of a page of its own older than 30 days, which the
    /// head keeps as replaced, no longer as seen.
    #[test]
    fn a_central_host_whose_wiki_folder_is_gone_goes_on_without_the_text_of_an_old_page() {
        let (mut c, mut lap, _) = three_in_step();
        c.write("team/old.md", "old");
        c.own_round(T0 + 3);
        lap.round(&mut c, T0 + 4).unwrap();
        let later = T0 + 31 * 86_400_000;
        crate::synced_folder::prune(&mut c.head, later);
        lap.write("team/old.md", "changed on lap");
        lap.round(&mut c, later).unwrap();
        c.store.sweep(&c.head, &BTreeSet::new()).unwrap();
        no_wiki_folder(&c.shared());
        c.own_round(later + 1);
        assert_eq!(c.page("team/old.md").as_deref(), Some("changed on lap"));
        assert_eq!(texts_set_aside(&c), Vec::<String>::new());
    }

    /// X142 6c, 10d: pages of a project this host did not know as its wiki
    /// folder was written again in part, and knows again after the stop, are
    /// deleted on no host.
    #[test]
    fn pages_of_a_project_known_again_after_a_stop_are_deleted_on_no_host() {
        for on_central in [false, true] {
            let (mut c, mut lap, mut mini) = three_in_step();
            for projects in [&mut c.projects, &mut lap.projects, &mut mini.projects] {
                *projects = vec!["shop".into()];
            }
            mini.write("projects/shop/notes.md", "v1");
            mini.round(&mut c, T0 + 3).unwrap();
            lap.round(&mut c, T0 + 4).unwrap();
            c.own_round(T0 + 5);
            *if on_central { &mut c.projects } else { &mut lap.projects } = vec![];
            cut_short(&mut c, &mut lap, on_central, Cut::Stop(1), T0 + 10);
            *if on_central { &mut c.projects } else { &mut lap.projects } = vec!["shop".into()];
            for (host, texts) in after_more_rounds(&mut c, &mut lap, &mut mini, &["team/a.md", "projects/shop/notes.md"]) {
                assert_eq!(texts, [Some("a\n".to_string()), Some("v1".into())], "{host}, on the central host: {on_central}");
            }
        }
    }

    /// Every way [`written_again_in_part`] leaves the first `most` pages at
    /// most, for the member and for the central host.
    fn each_way(most: usize) -> impl Iterator<Item = (bool, Cut)> {
        let cuts = (0..=most).flat_map(|n| [Cut::NoRoom(n), Cut::Stop(n)]);
        cuts.flat_map(|cut| [(false, cut), (true, cut)])
    }

    fn some(texts: [&str; 3]) -> [Option<String>; 3] {
        texts.map(|t| Some(t.to_string()))
    }

    const PATHS: [&str; 3] = ["index.md", "team/a.md", "team/b.md"];

    /// X142 6c: a wiki folder that is gone and is written again only in part
    /// deletes no page: the rest is written at the next round.
    #[test]
    fn pages_not_written_again_yet_are_deleted_on_no_host() {
        for (on_central, cut) in each_way(2) {
            let (mut c, mut lap, mut mini) = written_again_in_part(on_central, cut);
            for (host, texts) in after_more_rounds(&mut c, &mut lap, &mut mini, &PATHS) {
                assert_eq!(texts, some(["# Wiki\n", "a\n", "b\n"]), "{host}, {cut:?}, on the central host: {on_central}");
            }
        }
    }

    /// The same where a folder of the wiki cannot be written for a round.
    #[test]
    fn pages_of_a_folder_that_could_not_be_written_again_are_deleted_on_no_host() {
        for on_central in [false, true] {
            let (mut c, mut lap, mut mini) = three_in_step();
            let shared = if on_central { c.shared() } else { lap.shared() };
            an_empty_wiki_folder(&shared);
            chmod(&shared.join("wiki/team"), 0o500);
            if on_central {
                c.own_round(T0 + 10);
            } else {
                lap.round(&mut c, T0 + 10).unwrap();
            }
            chmod(&shared.join("wiki/team"), 0o700);
            assert_eq!(std::fs::read_to_string(shared.join("wiki/index.md")).unwrap(), "# Wiki\n");
            for (host, texts) in after_more_rounds(&mut c, &mut lap, &mut mini, &PATHS) {
                assert_eq!(texts, some(["# Wiki\n", "a\n", "b\n"]), "{host}, on the central host: {on_central}");
            }
        }
    }

    /// X142 6c: an empty index that a chat's start makes while the round
    /// writes the pages again is no edit of the index.
    #[test]
    fn an_empty_index_a_chat_makes_while_pages_are_written_again_is_no_edit() {
        for on_central in [false, true] {
            let (mut c, mut lap, mut mini) = written_again_in_part(on_central, Cut::ChatStarts);
            for (host, texts) in after_more_rounds(&mut c, &mut lap, &mut mini, &PATHS) {
                assert_eq!(texts, some(["# Wiki\n", "a\n", "b\n"]), "{host}, on the central host: {on_central}");
            }
        }
    }

    /// An index emptied by hand in a folder that was there all along is an
    /// edit: it is empty on every host.
    #[test]
    fn an_index_emptied_by_hand_is_empty_on_every_host() {
        for on_central in [false, true] {
            let empty = |shared: &std::path::Path| std::fs::write(shared.join("wiki/index.md"), "").unwrap();
            for (host, texts) in after_a_change(on_central, &empty, &PATHS) {
                assert_eq!(texts, some(["", "a\n", "b\n"]), "{host}, on the central host: {on_central}");
            }
        }
    }

    /// X142 10d: so is a page emptied while its project was not known there.
    #[test]
    fn a_page_emptied_while_its_project_was_unknown_is_empty_on_every_host() {
        for on_central in [false, true] {
            let (mut c, mut lap, mut mini) = three_in_step();
            for projects in [&mut c.projects, &mut lap.projects, &mut mini.projects] {
                projects.push("shop".into());
            }
            mini.write(SHOP, "from mini");
            mini.round(&mut c, T0 + 3).unwrap();
            after_more_rounds(&mut c, &mut lap, &mut mini, &[]);
            if on_central { c.projects.clear() } else { lap.projects.clear() }
            after_more_rounds(&mut c, &mut lap, &mut mini, &[]);
            if on_central { c.write(SHOP, "") } else { lap.write(SHOP, "") }
            if on_central { c.projects.push("shop".into()) } else { lap.projects.push("shop".into()) }
            for (host, texts) in after_more_rounds(&mut c, &mut lap, &mut mini, &[SHOP]) {
                assert_eq!(texts, [Some(String::new())], "{host}, on the central host: {on_central}");
            }
        }
    }

    /// X142 6c: an index a chat's start made empty is no edit of the index
    /// when it could not be written again for a round.
    #[test]
    fn an_empty_index_a_chat_made_is_no_edit_when_it_could_not_be_written_again() {
        for on_central in [false, true] {
            let (mut c, mut lap, mut mini) = three_in_step();
            let shared = if on_central { c.shared() } else { lap.shared() };
            a_wiki_folder_a_chat_made(&shared);
            chmod(&shared.join("wiki"), 0o500);
            if on_central {
                c.own_round(T0 + 10);
            } else {
                lap.round(&mut c, T0 + 10).unwrap();
            }
            chmod(&shared.join("wiki"), 0o700);
            assert_eq!(std::fs::read_to_string(shared.join("wiki/index.md")).unwrap(), "");
            assert_eq!(std::fs::read_to_string(shared.join("wiki/team/a.md")).unwrap(), "a\n");
            for (host, texts) in after_more_rounds(&mut c, &mut lap, &mut mini, &PATHS) {
                assert_eq!(texts, some(["# Wiki\n", "a\n", "b\n"]), "{host}, on the central host: {on_central}");
            }
        }
    }

    /// Nor when the daemon stops before it is written, another page with
    /// text there already.
    #[test]
    fn an_empty_index_a_chat_made_is_no_edit_after_a_stop() {
        for on_central in [false, true] {
            let mut c = Central::new();
            let (mut lap, mut mini) = (Host::new("lap"), Host::new("mini"));
            lap.write("index.md", "# Wiki\n");
            let copy = two_edits_at_once(&mut c, &mut lap, &mut mini);
            lap.store.flush(T0 + 9).unwrap();
            let shared = if on_central { c.shared() } else { lap.shared() };
            a_wiki_folder_a_chat_made(&shared);
            // The copy set aside is the first written.
            (c.cut, lap.cut) = if on_central { (Some(Cut::Stop(1)), None) } else { (None, Some(Cut::Stop(1))) };
            let round = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                if on_central {
                    c.own_round(T0 + 10);
                } else {
                    lap.round(&mut c, T0 + 10).unwrap();
                }
            }));
            assert!(round.is_err() && shared.join("wiki").join(&copy).is_file());
            (c.cut, lap.cut) = (None, None);
            if on_central {
                c.restart_own();
            } else {
                (lap.mine, lap.seen) = load_mine(&lap.store, &mut lap.clock, T0 + 11).unwrap();
            }
            for at in [T0 + 20, T0 + 30] {
                lap.round(&mut c, at).unwrap();
                mini.round(&mut c, at + 1).unwrap();
                c.own_round(at + 2);
            }
            assert_eq!([c.page("index.md"), lap.page("index.md"), mini.page("index.md")], some(["# Wiki\n"; 3]), "on the central host: {on_central}");
        }
    }

    /// X142 6c: a member whose wiki folder is gone and whose store lost or
    /// cut short a page's text gets that text from the central host.
    #[test]
    fn a_member_whose_wiki_folder_is_gone_gets_a_text_its_store_lost() {
        for cut_short in [false, true] {
            let (mut c, mut lap, mut mini) = three_in_step();
            no_wiki_folder(&lap.shared());
            let id: String = sha(b"a\n").0.iter().map(|b| format!("{b:02x}")).collect();
            let kept = lap.store.dir().join("objects").join(&id[..2]).join(&id);
            if cut_short { std::fs::write(&kept, "a").unwrap() } else { std::fs::remove_file(&kept).unwrap() }
            for (host, texts) in after_more_rounds(&mut c, &mut lap, &mut mini, &PATHS) {
                assert_eq!(texts, some(["# Wiki\n", "a\n", "b\n"]), "{host}, cut short: {cut_short}");
            }
        }
    }

    /// X142 6c: another host's newer text, not written before a stop, is no
    /// text an edit made there then stands on: both are kept.
    #[test]
    fn an_edit_after_a_stop_keeps_another_hosts_text_not_written_yet() {
        for (on_central, cut) in [(false, Cut::Stop(0)), (false, Cut::Stop(1)), (true, Cut::Stop(0)), (true, Cut::Stop(1))] {
            let about = format!("{cut:?}, on the central host: {on_central}");
            let (mut c, mut lap, mut mini) = three_in_step();
            mini.write("team/a.md", "a, from mini\n");
            mini.round(&mut c, T0 + 3).unwrap();
            cut_short(&mut c, &mut lap, on_central, cut, T0 + 10);
            if on_central { c.write("team/a.md", "a, from here\n") } else { lap.write("team/a.md", "a, from here\n") }
            for at in [T0 + 20, T0 + 30] {
                lap.round(&mut c, at).unwrap();
                mini.round(&mut c, at + 1).unwrap();
                c.own_round(at + 2);
            }
            let aside: Vec<String> = c.head.files.keys().filter(|p| p.starts_with("conflicts/")).cloned().collect();
            assert_eq!(aside.len(), 1, "one text is set aside: {about}");
            for (host, page, copy) in [("central", c.page("team/a.md"), c.page(&aside[0])), ("lap", lap.page("team/a.md"), lap.page(&aside[0])), ("mini", mini.page("team/a.md"), mini.page(&aside[0]))] {
                assert!(page.is_some_and(|p| p.ends_with("a, from here\n")), "{host}, {about}");
                assert_eq!(copy.as_deref(), Some("a, from mini\n"), "{host}, {about}");
            }
        }
    }

    /// What another host makes of a page meanwhile stands, whether the page
    /// was written again or not: its change, its delete, a purge.
    #[test]
    fn what_another_host_did_to_a_page_not_written_again_yet_stands() {
        for (on_central, cut) in each_way(2) {
            let about = format!("{cut:?}, on the central host: {on_central}");
            let (mut c, mut lap, mut mini) = written_again_in_part(on_central, cut);
            mini.write("team/a.md", "a, from mini\n");
            mini.round(&mut c, T0 + 12).unwrap();
            for (host, texts) in after_more_rounds(&mut c, &mut lap, &mut mini, &PATHS) {
                assert_eq!(texts, some(["# Wiki\n", "a, from mini\n", "b\n"]), "changed: {host}, {about}");
            }
            let (mut c, mut lap, mut mini) = written_again_in_part(on_central, cut);
            std::fs::remove_file(mini.shared().join("wiki/team/a.md")).unwrap();
            mini.round(&mut c, T0 + 12).unwrap();
            for (host, texts) in after_more_rounds(&mut c, &mut lap, &mut mini, &PATHS) {
                assert_eq!(texts, [Some("# Wiki\n".to_string()), None, Some("b\n".into())], "deleted: {host}, {about}");
            }
            let (mut c, mut lap, mut mini) = written_again_in_part(on_central, cut);
            let after = c.purge_now(Some("team/a.md"));
            for at in [after, after + 10] {
                lap.round(&mut c, at).unwrap();
                mini.round(&mut c, at + 1).unwrap();
                c.own_round(at + 2);
            }
            for (host, page) in [("central", c.page("team/a.md")), ("lap", lap.page("team/a.md")), ("mini", mini.page("team/a.md"))] {
                assert_eq!(page, None, "purged: {host}, {about}");
            }
            assert_eq!([c.page("team/b.md"), lap.page("team/b.md"), mini.page("team/b.md")], some(["b\n", "b\n", "b\n"]), "purged: {about}");
        }
    }

    /// An edit made there before the next round, of a page written again or
    /// of one that was not, goes to every host beside the others, and
    /// nothing is set aside.
    #[test]
    fn an_edit_in_a_folder_written_again_in_part_is_kept() {
        for (on_central, cut) in each_way(2) {
            let (mut c, mut lap, mut mini) = written_again_in_part(on_central, cut);
            if on_central { c.write("team/a.md", "a, edited\n") } else { lap.write("team/a.md", "a, edited\n") }
            for (host, texts) in after_more_rounds(&mut c, &mut lap, &mut mini, &PATHS) {
                assert_eq!(texts, some(["# Wiki\n", "a, edited\n", "b\n"]), "{host}, {cut:?}, on the central host: {on_central}");
            }
        }
    }

    /// Once its pages are written again, one deleted there is a delete.
    #[test]
    fn a_page_deleted_once_the_folder_is_written_again_is_deleted_on_every_host() {
        for (on_central, cut) in each_way(1) {
            let (mut c, mut lap, mut mini) = written_again_in_part(on_central, cut);
            after_more_rounds(&mut c, &mut lap, &mut mini, &[]);
            let shared = if on_central { c.shared() } else { lap.shared() };
            std::fs::remove_file(shared.join("wiki/team/a.md")).unwrap();
            for at in [T0 + 40, T0 + 50] {
                c.own_round(at);
                lap.round(&mut c, at + 1).unwrap();
                mini.round(&mut c, at + 2).unwrap();
            }
            for (host, page) in [("central", c.page("team/a.md")), ("lap", lap.page("team/a.md")), ("mini", mini.page("team/a.md"))] {
                assert_eq!(page, None, "{host}, {cut:?}, on the central host: {on_central}");
            }
        }
    }

    /// An empty page recorded beside pages with text comes back with them.
    #[test]
    fn an_empty_page_of_a_wiki_folder_that_is_gone_is_deleted_on_no_host() {
        for on_central in [false, true] {
            let (mut c, mut lap, mut mini) = three_in_step();
            mini.write("team/a.md", "");
            mini.round(&mut c, T0 + 3).unwrap();
            lap.round(&mut c, T0 + 4).unwrap();
            c.own_round(T0 + 5);
            no_wiki_folder(&if on_central { c.shared() } else { lap.shared() });
            for (host, texts) in after_more_rounds(&mut c, &mut lap, &mut mini, &PATHS) {
                assert_eq!(texts, some(["# Wiki\n", "", "b\n"]), "{host}, on the central host: {on_central}");
            }
        }
    }

    /// A wiki of empty pages alone never reads as gone: one deleted by hand
    /// is a delete.
    #[test]
    fn an_empty_page_deleted_in_a_wiki_of_empty_pages_is_deleted_on_every_host() {
        for on_central in [false, true] {
            let (mut c, mut lap, mut mini) = three_in_step();
            mini.write("index.md", "");
            mini.write("team/a.md", "");
            let round = |c: &mut Central, lap: &mut Host, mini: &mut Host, at: u64| {
                mini.round(c, at).unwrap();
                lap.round(c, at + 1).unwrap();
                c.own_round(at + 2);
            };
            round(&mut c, &mut lap, &mut mini, T0 + 3);
            // The last page with text, purged.
            let after = c.purge_now(Some("team/b.md"));
            round(&mut c, &mut lap, &mut mini, after);
            std::fs::remove_file(if on_central { c.shared() } else { lap.shared() }.join("wiki/team/a.md")).unwrap();
            round(&mut c, &mut lap, &mut mini, after + 10);
            round(&mut c, &mut lap, &mut mini, after + 20);
            for (host, pages) in [("central", PATHS.map(|p| c.page(p))), ("lap", PATHS.map(|p| lap.page(p))), ("mini", PATHS.map(|p| mini.page(p)))] {
                assert_eq!(pages, [Some(String::new()), None, None], "{host}, on the central host: {on_central}");
            }
        }
    }

    /// X142 10d: a page of a project lap does not know now stays on its disk
    /// as it was, and is no edit of lap's once it knows the project again,
    /// though the round that wrote the others again was stopped.
    #[test]
    fn a_page_of_an_unknown_project_is_no_edit_after_a_folder_was_written_again_in_part() {
        let (mut c, mut lap, mut mini) = three_in_step();
        for projects in [&mut c.projects, &mut lap.projects, &mut mini.projects] {
            *projects = vec!["shop".into()];
        }
        mini.write("projects/shop/notes.md", "v1");
        mini.round(&mut c, T0 + 3).unwrap();
        lap.round(&mut c, T0 + 4).unwrap();
        lap.projects = vec![];
        lap.round(&mut c, T0 + 5).unwrap();
        lap.store.flush(T0 + 5).unwrap();
        mini.write("projects/shop/notes.md", "v2");
        mini.round(&mut c, T0 + 6).unwrap();
        for (path, _) in PAGES {
            std::fs::remove_file(lap.shared().join("wiki").join(path)).unwrap();
        }
        lap.cut = Some(Cut::Stop(1));
        assert!(std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| lap.round(&mut c, T0 + 10))).is_err());
        lap.cut = None;
        (lap.mine, lap.seen) = load_mine(&lap.store, &mut lap.clock, T0 + 11).unwrap();
        lap.projects = vec!["shop".into()];
        for (host, texts) in after_more_rounds(&mut c, &mut lap, &mut mini, &["team/a.md", "projects/shop/notes.md"]) {
            assert_eq!(texts, [Some("a\n".to_string()), Some("v2".into())], "{host}");
        }
    }

    /// X142 7a: a marked page that is not written again yet clears no mark.
    #[test]
    fn a_marked_page_not_written_again_yet_clears_no_mark() {
        let mut c = Central::new();
        let (mut lap, mut mini) = (Host::new("lap"), Host::new("mini"));
        let path = two_edits_at_once(&mut c, &mut lap, &mut mini);
        mini.round(&mut c, T0 + 6).unwrap();
        no_wiki_folder(&lap.shared());
        // Its copy, not the page.
        lap.cut = Some(Cut::NoRoom(1));
        lap.round(&mut c, T0 + 10).unwrap();
        lap.cut = None;
        assert_eq!((lap.page(&path).as_deref(), lap.page("team/a.md")), (Some("lap's edit"), None));
        lap.round(&mut c, T0 + 11).unwrap();
        mini.round(&mut c, T0 + 12).unwrap();
        for host in [&lap, &mini] {
            assert_eq!(host.page("team/a.md"), Some(marked(&path, "mini's edit")));
        }
    }
}
