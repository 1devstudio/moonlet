//! A folder every host of an account writes (X142 stack B), the pure core:
//! no disk, no store, no network. Each file's version carries the account's
//! hybrid-clock stamp from when this daemon saw the change, never the
//! file's mtime, and the stamp of the version it replaced (`base`). The
//! central host is the one place versions meet: a version on top of the
//! head is a plain update; any other is concurrent, the later stamp wins
//! (ties by member name, the stamp's own order) and the other is handed
//! back to be set aside.

use std::collections::{BTreeMap, BTreeSet};

use moonlet_proto::types::Stamp;

use crate::account::Log;

/// A file's content id: the SHA-256 of its bytes.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, serde::Serialize, serde::Deserialize)]
pub struct Blob(pub [u8; 32]);

/// One version of one file: its blob (`None` for a delete), when its
/// change was seen, and the version it replaced. A copy the central host
/// set aside (X142 7a) says in `of` which page it is a version of.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct Version {
    pub stamp: Stamp,
    pub blob: Option<Blob>,
    pub base: Option<Stamp>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub of: Option<Aside>,
}

/// What a copy set aside is of (X142 7a): its page, the stamp of the
/// version of that page it keeps (the one that lost), and whether the
/// page's mark was cleared. The page is marked while a copy of it is
/// kept and not cleared.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct Aside {
    pub page: String,
    pub lost: Stamp,
    pub cleared: bool,
}

/// Where the version of `page` stamped `stamp` is set aside: named by its
/// page and stamp, so the same lost version gets the same name, in the
/// `conflicts/` folder the folder's `shape` gives the page.
fn set_aside_path(shape: &Shape, page: &str, stamp: &Stamp) -> String {
    use sha2::{Digest, Sha256};
    let id = Sha256::digest(format!("{page}\0{}\0{}\0{}", stamp.ms, stamp.n, stamp.member));
    let hex: String = id[..8].iter().map(|b| format!("{b:02x}")).collect();
    format!("{}conflicts/{hex}.md", (shape.aside_dir)(page))
}

/// Whether `path` is where a copy set aside is kept (X142 7a): exactly
/// `conflicts/<16 hex>.md`, a name only the central host gives.
pub fn is_set_aside(path: &str) -> bool {
    path.strip_prefix("conflicts/")
        .and_then(|p| p.strip_suffix(".md"))
        .is_some_and(|id| id.len() == 16 && id.bytes().all(|c| c.is_ascii_digit() || (b'a'..=b'f').contains(&c)))
}

/// Whether `path` is where a folder of `shape` keeps a copy set aside:
/// [a copy's name](is_set_aside) in the folder the shape gives it.
pub fn is_set_aside_in(shape: &Shape, path: &str) -> bool {
    path.strip_prefix((shape.aside_dir)(path)).is_some_and(is_set_aside)
}

/// What a kind of folder's paths may be, beside its own rule for each
/// (X142): how deep, how many, where a page's lost version is set aside,
/// and whether two names one letter case apart are one file.
#[derive(Debug, Clone, Copy)]
pub struct Shape {
    /// The most parts a path has.
    pub max_depth: usize,
    /// The most files the folder holds, deletes and copies set aside
    /// included.
    pub max_files: usize,
    /// The folder, ending in `/` or empty for the folder's own, whose
    /// `conflicts/` keeps the lost versions of page `path`.
    pub aside_dir: fn(&str) -> &str,
    /// Whether two paths equal in ASCII lower case are refused as one
    /// file: the Mac's disk takes either for the other.
    pub folds_case: bool,
}

/// The wiki's shape: `projects/<project>/<page>` at most, every copy set
/// aside in `conflicts/`.
pub const PLAIN: Shape = Shape { max_depth: MAX_DEPTH, max_files: MAX_FILES, aside_dir: |_| "", folds_case: false };

/// Two texts of one file merged by line (X142 7b, U1): `kept` as it is,
/// each line ending in a newline, and each line only `lost` has put after
/// the line it followed in `lost`, or at the top when it followed none
/// `kept` has. Lines are matched in order, never above the last one
/// matched: a line `kept` has only further up was moved there and is not
/// doubled, while a blank line, which parts sections, is added again. No
/// line is removed, so what either side added stays; a line one side
/// removed and the other kept comes back. `None` when either text has more
/// than [`MAX_MERGED_LINES`] lines: not merged, the lost text is set aside
/// as any page's would be.
pub fn merge_lines(kept: &[u8], lost: &[u8]) -> Option<Vec<u8>> {
    fn lines(t: &[u8]) -> Option<Vec<&[u8]>> {
        // Counted before any is split: the merge runs while the central
        // host holds its folders.
        if t.iter().filter(|b| **b == b'\n').count() > MAX_MERGED_LINES {
            return None;
        }
        let t = t.strip_suffix(b"\n").unwrap_or(t);
        let all: Vec<&[u8]> = if t.is_empty() { vec![] } else { t.split(|b| *b == b'\n').collect() };
        (all.len() <= MAX_MERGED_LINES).then_some(all)
    }
    let (mut out, lost) = (lines(kept)?, lines(lost)?);
    let mut has: std::collections::HashSet<&[u8]> = out.iter().copied().collect();
    let mut at = 0;
    for line in lost {
        if let Some(i) = out[at..].iter().position(|l| *l == line) {
            at += i + 1;
        } else if line.is_empty() || !has.contains(line) {
            out.insert(at, line);
            has.insert(line);
            at += 1;
        }
    }
    let mut text = out.join(&b'\n');
    if !text.is_empty() {
        text.push(b'\n');
    }
    Some(text)
}

/// The most lines either text of a merge by line may have (Kevin a554,
/// M1): a merge of more is not made, so no offer holds the folders for
/// long.
pub const MAX_MERGED_LINES: usize = 5_000;

/// A folder's files by path, deletes kept as versions with no blob.
pub type Manifest = BTreeMap<String, Version>;

/// The most files a folder holds, deletes included.
pub const MAX_FILES: usize = 5_000;
/// The longest path, in bytes.
pub const MAX_PATH: usize = 1_024;
/// The most parts a path has, as the wiki's `projects/<project>/<page>`.
pub const MAX_DEPTH: usize = 3;
/// The longest member name a stamp may carry, in bytes.
pub const MAX_MEMBER: usize = 64;

const MAGIC: &[u8; 4] = b"MSF2";

/// Why a manifest or a bundle is refused, whole. It names no path and no
/// blob: a refused offer is not looked into further.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Refused {
    /// Not a manifest: cut short, bytes after its end.
    Malformed,
    /// A manifest of another format than this one's: a host on another
    /// version of moonlet.
    AnotherFormat,
    /// More than [`MAX_FILES`] files.
    TooMany,
    /// A path or member name past its limit, or empty.
    TooLong,
    /// A path of more than [`MAX_DEPTH`] parts.
    TooDeep,
    /// A path twice, or out of order.
    NotCanonical,
    /// Two paths one letter case apart, in a folder whose disk takes them
    /// as one file.
    Folded,
    /// A version new to the head of a path its author may not write: a
    /// host that is not a teammate's home, or not the central host,
    /// writing that teammate's folder or the history.
    NotAllowed,
    /// A path the folder's check refuses, a delete's included.
    NotAFile,
    /// A blob whose bytes are not what its id says.
    HashMismatch,
    /// A blob the manifest does not name.
    StrayBlob,
    /// A stamp or base naming no member of the account.
    UnknownMember,
    /// A version new to the central host stamped by another member than
    /// the one offering it.
    NotYours,
    /// A blob past its 1 MiB cap, or a bundle past the wiki's.
    TooBig,
    /// A blob the offer needs that is in neither the bundle nor the store.
    MissingBlob,
    /// Taken in, the folder's store would hold more than its cap.
    Full,
    /// The store could not keep it: a disk error, not the offer's fault.
    NotKept,
}

/// The one byte form of a manifest: the same files give the same bytes on
/// every host. Only a checked manifest is written, so every length fits
/// its field and [`decode`] reads back what was written.
pub fn encode(m: &Checked) -> Vec<u8> {
    let m = &m.0;
    fn stamp(out: &mut Vec<u8>, s: &Stamp) {
        out.extend_from_slice(&s.ms.to_be_bytes());
        out.extend_from_slice(&s.n.to_be_bytes());
        out.push(s.member.len() as u8);
        out.extend_from_slice(s.member.as_bytes());
    }
    let mut out = MAGIC.to_vec();
    out.extend_from_slice(&(m.len() as u32).to_be_bytes());
    for (path, v) in m {
        out.extend_from_slice(&(path.len() as u16).to_be_bytes());
        out.extend_from_slice(path.as_bytes());
        stamp(&mut out, &v.stamp);
        match &v.blob {
            Some(b) => {
                out.push(1);
                out.extend_from_slice(&b.0);
            }
            None => out.push(0),
        }
        match &v.base {
            Some(s) => {
                out.push(1);
                stamp(&mut out, s);
            }
            None => out.push(0),
        }
        match &v.of {
            Some(a) => {
                out.push(1);
                out.extend_from_slice(&(a.page.len() as u16).to_be_bytes());
                out.extend_from_slice(a.page.as_bytes());
                stamp(&mut out, &a.lost);
                out.push(a.cleared.into());
            }
            None => out.push(0),
        }
    }
    out
}

/// A manifest from its byte form, refused unless the bytes are exactly
/// what [`encode`] makes of it. Every length is checked against its limit
/// before anything is read or allocated for it.
pub fn decode(bytes: &[u8]) -> Result<Manifest, Refused> {
    let mut r = Reader(bytes);
    let magic = r.take(4)?;
    if magic != MAGIC {
        // Another version's manifest is told apart from bytes that are
        // none: its host needs moonlet updated, not its files mended.
        return Err(if magic.starts_with(&MAGIC[..3]) { Refused::AnotherFormat } else { Refused::Malformed });
    }
    let count = u32::from_be_bytes(r.array()?) as usize;
    if count > MAX_FILES {
        return Err(Refused::TooMany);
    }
    let mut m = Manifest::new();
    for _ in 0..count {
        let len = u16::from_be_bytes(r.array()?) as usize;
        if len == 0 || len > MAX_PATH {
            return Err(Refused::TooLong);
        }
        let path = r.text(len)?;
        let stamp = r.stamp()?;
        let blob = if r.flag()? { Some(Blob(r.array()?)) } else { None };
        let base = if r.flag()? { Some(r.stamp()?) } else { None };
        let of = if r.flag()? {
            let len = u16::from_be_bytes(r.array()?) as usize;
            if len == 0 || len > MAX_PATH {
                return Err(Refused::TooLong);
            }
            Some(Aside { page: r.text(len)?, lost: r.stamp()?, cleared: r.flag()? })
        } else {
            None
        };
        if m.last_key_value().is_some_and(|(last, _)| *last >= path) {
            return Err(Refused::NotCanonical);
        }
        m.insert(path, Version { stamp, blob, base, of });
    }
    if !r.0.is_empty() {
        return Err(Refused::Malformed);
    }
    Ok(m)
}

/// A manifest whose every path, a delete's too, the folder takes as a
/// file. Only a checked manifest is looked into further: a refused one
/// names no blob to fetch.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Checked(Manifest);

impl Checked {
    pub fn files(&self) -> &Manifest {
        &self.0
    }
}

/// Checks the whole tree of `m` with the folder's own rule, `is_file`, as
/// the wiki's [shape](PLAIN).
pub fn check(m: Manifest, is_file: impl Fn(&str) -> bool) -> Result<Checked, Refused> {
    check_shaped(m, &PLAIN, is_file)
}

/// Checks the whole tree of `m` with the folder's own rule, `is_file`, and
/// its `shape`.
pub fn check_shaped(m: Manifest, shape: &Shape, is_file: impl Fn(&str) -> bool) -> Result<Checked, Refused> {
    if m.len() > shape.max_files {
        return Err(Refused::TooMany);
    }
    let named = |s: &Stamp| !s.member.is_empty() && s.member.len() <= MAX_MEMBER;
    if !m.values().all(|v| named(&v.stamp) && v.base.as_ref().is_none_or(named) && v.of.as_ref().is_none_or(|a| named(&a.lost))) {
        return Err(Refused::TooLong);
    }
    for path in m.keys() {
        if path.is_empty() || path.len() > MAX_PATH {
            return Err(Refused::TooLong);
        }
        if path.split('/').count() > shape.max_depth {
            return Err(Refused::TooDeep);
        }
        if !is_file(path) {
            return Err(Refused::NotAFile);
        }
    }
    // A copy set aside is of a page the folder holds, in the folder that
    // page's copies are kept in, never of another copy; nothing else names
    // a page.
    let aside = |p: &str| is_set_aside_in(shape, p);
    let of_a_page = |path: &str, of: &str| aside(path) && !aside(of) && of.len() <= MAX_PATH && is_file(of) && (shape.aside_dir)(path) == (shape.aside_dir)(of);
    if !m.iter().all(|(path, v)| v.of.as_ref().is_none_or(|a| of_a_page(path, &a.page))) {
        return Err(Refused::NotAFile);
    }
    if shape.folds_case && folded(&m) {
        return Err(Refused::Folded);
    }
    Ok(Checked(m))
}

/// Whether two files of `m` differ only in letter case. A deleted one is
/// no file: it stays beside its new name when it was renamed.
fn folded(m: &Manifest) -> bool {
    let mut names = BTreeSet::new();
    !m.iter().filter(|(_, v)| v.blob.is_some()).all(|(path, _)| names.insert(path.to_ascii_lowercase()))
}

/// The blobs `m` names that `have` says this host lacks, each once.
///
/// ```compile_fail
/// use moonlet_core::synced_folder::{missing, Manifest};
/// missing(&Manifest::new(), |_| false); // only a checked manifest
/// ```
pub fn missing(m: &Checked, have: impl Fn(&Blob) -> bool) -> Vec<Blob> {
    let named: BTreeSet<Blob> = m.0.values().filter_map(|v| v.blob).collect();
    named.into_iter().filter(|b| !have(b)).collect()
}

/// Checks the blobs sent with `m`: each is what its id says and named by
/// `m`.
pub fn check_bundle(m: &Checked, blobs: &BTreeMap<Blob, Vec<u8>>) -> Result<(), Refused> {
    use sha2::{Digest, Sha256};
    for (id, bytes) in blobs {
        if !m.0.values().any(|v| v.blob == Some(*id)) {
            return Err(Refused::StrayBlob);
        }
        if Sha256::digest(bytes).as_slice() != id.0 {
            return Err(Refused::HashMismatch);
        }
    }
    Ok(())
}

/// What is on disk now: blob by path.
pub type Disk = BTreeMap<String, Blob>;

/// How far past the central host's wall clock an offered stamp may be. One
/// further ahead is taken as made now, so a host whose clock is fast does
/// not win every page from then on. Apart from the account's own one-day
/// limit ([`crate::account::AHEAD_MS`]): a clamped stamp never moves the
/// account's clock.
pub const FUTURE_MS: u64 = 5 * 60 * 1000;

/// The member side: `mine` brought up to `disk`. Each path that differs
/// gets a version stamped now by the account's clock, never by the file's
/// time. `mine` is what this host took from the central host's head at its
/// last round, never a change of its own that was not taken: a round that
/// fails keeps the manifest it had. So each base is a stamp the head has
/// seen, and a change made twice between rounds is one version on top of
/// what the head has (#828: a page made and edited before its first offer,
/// a purge's page edited twice while away).
///
/// An empty file at a path `mine` holds no text of is no file at all, not
/// an edit: such as the empty file a chat start makes as another host's
/// text of it comes in. It is not offered, and the head's version is
/// written over it. A file the head has seen with text and then emptied is
/// an edit.
pub fn detect(clock: &mut Log, now_ms: u64, mine: &Manifest, disk: &Disk) -> Manifest {
    let empty = {
        use sha2::{Digest, Sha256};
        Blob(Sha256::digest(b"").into())
    };
    let mut out = mine.clone();
    let paths: BTreeSet<&String> = mine.keys().chain(disk.keys()).collect();
    for path in paths {
        let had = mine.get(path);
        let now = disk.get(path).copied().filter(|b| *b != empty || had.is_some_and(|v| v.blob.is_some()));
        if had.and_then(|v| v.blob) == now {
            continue;
        }
        let version = Version { stamp: clock.stamp_now(now_ms), blob: now, base: had.map(|v| v.stamp.clone()), of: None };
        out.insert(path.clone(), version);
    }
    out
}

/// What the central host keeps for a folder. The account's clock is not
/// saved with it: a daemon that loads a head witnesses its stamps first,
/// so its next stamp comes after them.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Head {
    pub files: Manifest,
    /// Every stamp offered and taken in, as offered, whether it won or
    /// lost: an offer naming one again (a reply it never got) is old news.
    pub seen: BTreeSet<Stamp>,
    /// Each stamp clamped, by the stamp it was taken as, and each of a text
    /// the head had already, by the stamp of the version it kept (X142 12):
    /// a change made on top of it before its author heard back names the
    /// first as its base. Kept as long as the stamp it was taken as is in
    /// the 30 days: for an older version such a change is set aside, not lost.
    pub taken_as: BTreeMap<Stamp, Stamp>,
    /// The stamp of each version another took the place of, and when (ms):
    /// offered once more it is old news, however old the version is. Kept
    /// 30 days from then.
    pub replaced: BTreeMap<Stamp, u64>,
    /// Of a host's record of its own wiki only, never of the head the
    /// central host hands out: the pages it does not write.
    pub behind: Behind,
    /// The projects this host knew as it wrote `files`, written with
    /// `behind` in one file. None: a file from before either was kept.
    pub projects: Option<BTreeSet<String>>,
}

/// The pages a host's manifest holds but its disk does not, as it knows no
/// such project (X142 10d): the version the disk still has of each, none
/// when it has none. Once the host knows the project its round starts from
/// these, so a page it never wrote is not read as deleted there, nor an
/// old text it kept as its edit.
pub type Behind = BTreeMap<String, Option<Version>>;

/// What an offer did besides changing the head.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Merged {
    /// The versions that lost to a later change of their path, to be set
    /// aside by the caller. A delete or an empty text that loses leaves
    /// nothing to set aside.
    pub aside: Vec<(String, Version)>,
    /// The paths whose offered stamp was too far ahead, with that stamp:
    /// for the log only. The head keeps the stamp it was taken as.
    pub clamped: Vec<(String, Stamp)>,
    /// The versions dropped, with their stamps, for the log only (by path
    /// and stamp, once per host: [`crate::synced_transfer::DropLog`]):
    /// another member's, new to the head and older than
    /// [`KEEP_MS`], so the head cannot tell them from versions whose delete
    /// it forgot. Not taken, not set aside, not seen.
    pub dropped: Vec<(String, Stamp)>,
}

/// What a central host makes of `offered` from `from` before it takes
/// anything: refused whole when a stamp names no member, or when a version
/// new to the head and from inside [`KEEP_MS`] is another member's (a
/// spoof). Another member's version older than that is one the head can
/// no longer tell from a version whose delete it forgot: its path is
/// returned, to be dropped.
fn screen(head: &Head, offered: &Checked, from: &str, members: &BTreeSet<String>, now_ms: u64) -> Result<BTreeSet<String>, Refused> {
    let known = |s: &Stamp| members.contains(&s.member);
    if !offered.0.values().all(|v| known(&v.stamp) && v.base.as_ref().is_none_or(known)) {
        return Err(Refused::UnknownMember);
    }
    // What the member got from the head passes as it is; what is new to
    // the head is the member's own change.
    let new = |path: &String, v: &Version| head.files.get(path) != Some(v) && !head.seen.contains(&v.stamp);
    let mut dropped = BTreeSet::new();
    for (path, v) in offered.0.iter().filter(|(path, v)| new(path, v) && v.stamp.member != from) {
        if v.stamp.ms >= now_ms.saturating_sub(KEEP_MS) {
            return Err(Refused::NotYours);
        }
        dropped.insert(path.clone());
    }
    Ok(dropped)
}

/// The blobs of `offered` the central host lacks: [`missing`] after the
/// same screen as [`offer`], so a refused offer names no blob and a
/// dropped version's blob is never fetched (Kevin a112, C2).
pub fn missing_in_offer(head: &Head, offered: &Checked, from: &str, members: &BTreeSet<String>, now_ms: u64, have: impl Fn(&Blob) -> bool) -> Result<Vec<Blob>, Refused> {
    let dropped = screen(head, offered, from, members, now_ms)?;
    // Nor is the text of a version it has seen and holds no more: nothing is
    // taken of it.
    let past = |path: &String, v: &Version| head.seen.contains(&v.stamp) && head.files.get(path) != Some(v);
    let named: BTreeSet<Blob> = offered.0.iter().filter(|(path, v)| !dropped.contains(*path) && !past(path, v)).filter_map(|(_, v)| v.blob).collect();
    Ok(named.into_iter().filter(|b| !have(b)).collect())
}

/// The central side of an offer: takes `offered` into `head`. A version on
/// top of the head replaces it; any other meets it, and the later stamp
/// wins (ties by member name), unless both are the same text: then the
/// version there stays. A stamp more than [`FUTURE_MS`] ahead of
/// `now_ms` is taken as made now before the central host's clock sees it.
/// `from` is the member offering, `members` the account's members, the
/// central host included.
pub fn offer(head: &mut Head, offered: &Checked, from: &str, members: &BTreeSet<String>, clock: &mut Log, now_ms: u64) -> Result<Merged, Refused> {
    offer_merging(head, offered, &PLAIN, from, members, clock, now_ms, &mut |_, _, _| None)
}

/// [`offer`], where two changes of a path met at once may be merged
/// instead: `merge(path, kept, lost)` gives the blob of the two merged, or
/// `None` to set the lost one aside as usual. A merged version is the
/// central host's, stamped by its clock on top of the one kept. The head
/// is held to the folder's `shape`: where that ignores letter case, a file
/// offered under another spelling of one the head has meets it as a change
/// of it.
#[allow(clippy::too_many_arguments)]
pub fn offer_merging(head: &mut Head, offered: &Checked, shape: &Shape, from: &str, members: &BTreeSet<String>, clock: &mut Log, now_ms: u64, merge: &mut dyn FnMut(&str, &Version, &Version) -> Option<Blob>) -> Result<Merged, Refused> {
    let dropped = screen(head, offered, from, members, now_ms)?;
    // Each limit holds for the head an offer makes, not only for the two
    // apart: a full head takes no new path, so it can still be written.
    let added = offered.0.iter().filter(|(path, v)| !dropped.contains(*path) && !head.files.contains_key(*path) && !head.seen.contains(&v.stamp)).count();
    if head.files.len() + added > shape.max_files {
        return Err(Refused::TooMany);
    }
    // The copies set aside count too: an offer whose copies would take the
    // head past the limit leaves it as it was.
    let before = head.clone();
    let merged = take_offer(head, offered, shape, &dropped, clock, now_ms, merge);
    let refused = match () {
        _ if head.files.len() > shape.max_files => Refused::TooMany,
        _ if shape.folds_case && folded(&head.files) => Refused::Folded,
        _ => return Ok(merged),
    };
    *head = before;
    Err(refused)
}

fn take_offer(head: &mut Head, offered: &Checked, shape: &Shape, dropped: &BTreeSet<String>, clock: &mut Log, now_ms: u64, merge: &mut dyn FnMut(&str, &Version, &Version) -> Option<Blob>) -> Merged {
    let mut merged = Merged::default();
    // The deletes first: a file renamed to another letter case leaves its
    // old name before the new one is looked at.
    let (deletes, files): (Vec<_>, Vec<_>) = offered.0.iter().partition(|(_, v)| v.blob.is_none());
    for (path, o) in deletes.into_iter().chain(files) {
        if dropped.contains(path) {
            merged.dropped.push((path.clone(), o.stamp.clone()));
            continue;
        }
        let current = head.files.get(path);
        if current == Some(o) || head.seen.contains(&o.stamp) || head.replaced.contains_key(&o.stamp) {
            continue;
        }
        // A name the head has in another letter case is that file, changed
        // on two hosts at once: one name stays, and neither text is lost.
        let spelled = head.files.iter().find(|(p, v)| shape.folds_case && o.blob.is_some() && v.blob.is_some() && *p != path && p.eq_ignore_ascii_case(path));
        let path = &spelled.map_or_else(|| path.clone(), |(p, _)| p.clone());
        let current = head.files.get(path);
        let mut o = o.clone();
        let offered_as = o.stamp.clone();
        if o.stamp.ms > now_ms.saturating_add(FUTURE_MS) {
            // The central host's own stamp: one the author makes later can
            // never be the same.
            let original = std::mem::replace(&mut o.stamp, clock.stamp_now(now_ms));
            head.seen.insert(original.clone());
            head.taken_as.insert(original.clone(), o.stamp.clone());
            merged.clamped.push((path.clone(), original));
        } else {
            clock.witness(now_ms, &o.stamp);
        }
        head.seen.insert(o.stamp.clone());
        // A copy set aside is the central host's to make: a member only
        // clears its mark, on top of what the head holds, keeping its
        // text. Anything else there is not taken, nor set aside.
        if is_set_aside_in(shape, path) {
            let cleared = |v: &Version| v.of.as_ref().map(|a| Aside { cleared: true, ..a.clone() });
            let clears = current.is_some_and(|h| h.of.as_ref().is_some_and(|a| !a.cleared) && o.of == cleared(h) && o.blob == h.blob && o.base.as_ref() == Some(&h.stamp));
            if clears {
                // Stamped by the central host: the 30 days it is kept count
                // from now, whatever stamp its member gave it.
                let taken = Version { stamp: clock.stamp_now(now_ms), ..o };
                head.seen.insert(taken.stamp.clone());
                head.files.insert(path.clone(), taken);
            }
            continue;
        }
        let on_top = |h: &Version| o.base.as_ref().is_some_and(|b| *b == h.stamp || head.taken_as.get(b) == Some(&h.stamp));
        // The text the head has already, made apart (X142 12): the version
        // there stays, whichever stamp is later, and a change its author
        // makes on top of its own is one on top of that. Two deletes are
        // no text: they follow the rule below.
        if let Some(h) = current.filter(|h| h.blob.is_some() && h.blob == o.blob && !on_top(h)) {
            let kept = h.stamp.clone();
            head.taken_as.insert(offered_as, kept);
            continue;
        }
        let (winner, loser) = match current {
            // On top of nothing: a file this head never had, or one deleted
            // so long ago that the delete is forgotten. A change from inside
            // the days deletes are kept is later than any such delete, and
            // wins as it does over one still kept. An older one is handed
            // back, never brought back.
            None if o.stamp.ms < now_ms.saturating_sub(KEEP_MS) => (None, Some(o)),
            None => (Some(o), None),
            Some(h) if on_top(h) => (Some(o), None),
            Some(h) if o.stamp > h.stamp => (Some(o), Some(h.clone())),
            Some(_) => (None, Some(o)),
        };
        // Two texts met at once: merged when the folder merges this path,
        // the merge then the central host's own version.
        let kept = winner.as_ref().or(current.filter(|_| winner.is_none()));
        let joined = match (kept, &loser) {
            (Some(k), Some(l)) if k.blob.is_some() && l.blob.is_some() => merge(path, k, l).map(|b| (k.stamp.clone(), b)),
            _ => None,
        };
        if let Some((on, blob)) = joined {
            let v = Version { stamp: clock.stamp_now(now_ms), blob: Some(blob), base: Some(on), of: None };
            head.seen.insert(v.stamp.clone());
            if let Some(old) = head.files.insert(path.clone(), v) {
                head.replaced.insert(old.stamp, now_ms);
            }
            continue;
        }
        // An empty text that loses holds nothing to keep: such as a clear
        // of a file the head has seen, stamped before a change elsewhere.
        let empty = || {
            use sha2::{Digest, Sha256};
            Blob(Sha256::digest(b"").into())
        };
        if let Some(l) = loser.filter(|l| l.blob.is_some() && l.blob != Some(empty())) {
            let of = Aside { page: path.clone(), lost: l.stamp.clone(), cleared: false };
            let copy = Version { stamp: clock.stamp_now(now_ms), blob: l.blob, base: None, of: Some(of) };
            // Seen, as every version the head takes: a member offering it
            // back after the head moved on offers old news.
            head.seen.insert(copy.stamp.clone());
            head.files.insert(set_aside_path(shape, path, &l.stamp), copy);
            merged.aside.push((path.clone(), l));
        }
        if let Some(w) = winner
            && let Some(old) = head.files.insert(path.clone(), w)
        {
            head.replaced.insert(old.stamp, now_ms);
        }
    }
    merged
}

/// What a member holds after a fetch.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Taken {
    /// This host's manifest now.
    pub files: Manifest,
    /// The files this host still has on disk that the manifest no longer
    /// lists, as the head dropped them: to be cleared from the disk before
    /// the next [`detect`], or they come back as new (Kevin a112, B6).
    pub left_out: Vec<String>,
}

/// The member side of a fetch: the head becomes this host's, its stamps
/// move the clock, and what this host changed since `offered` stays a
/// change on top. A member never clamps: the central host did.
pub fn take(clock: &mut Log, now_ms: u64, mine: &Manifest, offered: &Manifest, head: &Manifest) -> Taken {
    let mut out = head.clone();
    for v in head.values() {
        clock.witness(now_ms, &v.stamp);
    }
    for (path, v) in mine {
        if offered.get(path) != Some(v) {
            out.insert(path.clone(), v.clone());
        }
    }
    let left_out = mine.iter().filter(|(path, v)| v.blob.is_some() && !out.contains_key(*path)).map(|(path, _)| path.clone()).collect();
    Taken { files: out, left_out }
}

/// How long deletes and seen stamps are kept: a host away longer replaces
/// its tree rather than offer it.
pub const KEEP_MS: u64 = 30 * 24 * 60 * 60 * 1000;

/// Forgets the deletes and seen stamps older than [`KEEP_MS`], and the
/// copies set aside whose mark was cleared longer ago (X142 7a), or whose
/// page was deleted longer ago and not made again: no host has a page to
/// clear that mark on (X142 10d). A replaced stamp goes by when it was
/// replaced.
pub fn prune(head: &mut Head, now_ms: u64) {
    let cut = now_ms.saturating_sub(KEEP_MS);
    let cleared = |v: &Version| v.of.as_ref().is_some_and(|a| a.cleared);
    let live: BTreeSet<String> = head.files.iter().filter(|(_, v)| v.blob.is_some() || v.stamp.ms >= cut).map(|(path, _)| path.clone()).collect();
    let marks_a_page = |v: &Version| v.of.as_ref().is_none_or(|a| live.contains(&a.page));
    head.files.retain(|_, v| (v.blob.is_some() && !cleared(v) && marks_a_page(v)) || v.stamp.ms >= cut);
    head.seen.retain(|s| s.ms >= cut);
    head.taken_as.retain(|_, s| s.ms >= cut);
    head.replaced.retain(|_, at| *at >= cut);
}

/// A file removed from every host for good: the hash of its folder kind,
/// workspace and path, so the record names no path, and the latest stamp it
/// removes. A later version of the path is a new file.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Purge {
    pub hash: [u8; 32],
    pub through: Stamp,
}

impl Purge {
    pub fn new(kind: &str, workspace: &str, path: &str, through: Stamp) -> Purge {
        Purge { hash: purge_hash(kind, workspace, path), through }
    }

    /// Whether this purge removes `v`, a version of `path` in the folder
    /// of `kind` in `workspace`: one up to its stamp, or one made on top of
    /// such a version by a host that did not hear of the purge yet.
    pub fn covers(&self, kind: &str, workspace: &str, path: &str, v: &Version) -> bool {
        let removed = |s: &Stamp| *s <= self.through;
        (removed(&v.stamp) || v.base.as_ref().is_some_and(removed)) && purge_hash(kind, workspace, path) == self.hash
    }
}

impl Purge {
    /// A purge of every page of the folder of `kind` in `workspace`, the
    /// bulk one: its hash is the folder's with an empty path.
    pub fn folder(kind: &str, workspace: &str, through: Stamp) -> Purge {
        Purge::new(kind, workspace, "", through)
    }
}

/// The account's purges by hash, the latest stamp of each: built once, then
/// each file looked up in it, never the purges scanned (Edgar a9).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Purges(BTreeMap<[u8; 32], Stamp>);

impl Purges {
    pub fn new(purges: impl IntoIterator<Item = Purge>) -> Purges {
        let mut out = BTreeMap::new();
        for p in purges {
            let through = out.entry(p.hash).or_insert_with(|| p.through.clone());
            if p.through > *through {
                *through = p.through;
            }
        }
        Purges(out)
    }

    /// The hash of the purge that removes `v`, a version of `path` in the
    /// folder of `kind` in `workspace`: the path's own, else the folder's.
    /// A copy set aside (X142 7a) goes with its page, by the stamp of the
    /// version it keeps.
    pub fn covering(&self, kind: &str, workspace: &str, path: &str, v: &Version) -> Option<[u8; 32]> {
        if let Some(a) = &v.of {
            return [purge_hash(kind, workspace, &a.page), purge_hash(kind, workspace, "")]
                .into_iter()
                .find(|h| self.0.get(h).is_some_and(|s| a.lost <= *s));
        }
        let removed = |s: &Stamp| v.stamp <= *s || v.base.as_ref().is_some_and(|b| b <= s);
        [purge_hash(kind, workspace, path), purge_hash(kind, workspace, "")]
            .into_iter()
            .find(|h| self.0.get(h).is_some_and(removed))
    }

    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    /// The hash of the purge that reaches the file of `path`, last changed
    /// at `changed_ms`, of which no version is known.
    pub fn reaches_file(&self, kind: &str, workspace: &str, path: &str, changed_ms: u64) -> Option<[u8; 32]> {
        [purge_hash(kind, workspace, path), purge_hash(kind, workspace, "")].into_iter().find(|h| self.0.get(h).is_some_and(|s| s.ms >= changed_ms))
    }

    /// Whether a purge removes `path` from day `day`'s copy of the folder
    /// of `kind` in `workspace` (X142 9a): a day's pages carry no stamps,
    /// so any purge of the path, or of the folder, reaching to the start
    /// of that day anywhere (its midnight in the earliest time zone, UTC+14)
    /// or later. A page made again after its purge is in the days after.
    /// `written` is when the day's copy was written, when known: a copy
    /// written before the purge is reached too, whatever date it is named
    /// by (a host's clock set far ahead names its days late).
    pub fn reaches_day(&self, kind: &str, workspace: &str, path: &str, day: &str, written: Option<u64>) -> bool {
        let Some(start) = day_start_ms(day) else { return true };
        [purge_hash(kind, workspace, path), purge_hash(kind, workspace, "")]
            .iter()
            .any(|h| self.0.get(h).is_some_and(|s| s.ms >= start || written.is_some_and(|w| s.ms >= w)))
    }
}

/// The start of day `day` (`YYYY-MM-DD`) anywhere: its midnight at UTC+14,
/// in ms.
pub(crate) fn day_start_ms(day: &str) -> Option<u64> {
    let (y, rest) = day.split_once('-')?;
    let (m, d) = rest.split_once('-')?;
    let (y, m, d): (i64, i64, i64) = (y.parse().ok()?, m.parse().ok()?, d.parse().ok()?);
    // Days from 1970-01-01 to the date (Howard Hinnant's days_from_civil).
    let y = if m <= 2 { y - 1 } else { y };
    let era = y.div_euclid(400);
    let yoe = y - era * 400;
    let doy = (153 * (m + if m > 2 { -3 } else { 9 }) + 2) / 5 + d - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    let days = era * 146_097 + doe - 719_468;
    u64::try_from(days * 86_400_000 - 14 * 3_600_000).ok()
}

fn purge_hash(kind: &str, workspace: &str, path: &str) -> [u8; 32] {
    use sha2::{Digest, Sha256};
    Sha256::digest(format!("{kind}\0{workspace}\0{path}")).into()
}

struct Reader<'a>(&'a [u8]);

impl<'a> Reader<'a> {
    fn take(&mut self, n: usize) -> Result<&'a [u8], Refused> {
        if self.0.len() < n {
            return Err(Refused::Malformed);
        }
        let (head, rest) = self.0.split_at(n);
        self.0 = rest;
        Ok(head)
    }

    fn array<const N: usize>(&mut self) -> Result<[u8; N], Refused> {
        Ok(self.take(N)?.try_into().expect("took N bytes"))
    }

    fn text(&mut self, n: usize) -> Result<String, Refused> {
        std::str::from_utf8(self.take(n)?).map(str::to_owned).map_err(|_| Refused::Malformed)
    }

    fn flag(&mut self) -> Result<bool, Refused> {
        match self.array::<1>()?[0] {
            0 => Ok(false),
            1 => Ok(true),
            _ => Err(Refused::Malformed),
        }
    }

    fn stamp(&mut self) -> Result<Stamp, Refused> {
        let ms = u64::from_be_bytes(self.array()?);
        let n = u32::from_be_bytes(self.array()?);
        let len = self.array::<1>()?[0] as usize;
        if len == 0 || len > MAX_MEMBER {
            return Err(Refused::TooLong);
        }
        Ok(Stamp { ms, n, member: self.text(len)? })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const T0: u64 = 1_794_823_200_000;

    fn stamp(ms: u64, n: u32, member: &str) -> Stamp {
        Stamp { ms, n, member: member.into() }
    }

    fn hex(s: &str) -> Vec<u8> {
        let s: String = s.split_whitespace().collect();
        (0..s.len()).step_by(2).map(|i| u8::from_str_radix(&s[i..i + 2], 16).unwrap()).collect()
    }

    /// One page, one delete and one copy set aside, as bytes worked out by
    /// hand: magic, count, then per file its path, stamp, blob, base and the
    /// page a set-aside copy is of.
    #[test]
    fn a_manifest_has_one_byte_form() {
        let m = Manifest::from([
            ("conflicts/0123456789abcdef.md".into(), Version { stamp: stamp(T0, 2, "mini"), blob: Some(Blob([0xcd; 32])), base: None, of: Some(Aside { page: "index.md".into(), lost: stamp(T0, 0, "lap"), cleared: false }) }),
            ("index.md".into(), Version { stamp: stamp(T0, 1, "mini"), blob: Some(Blob([0xab; 32])), base: None, of: None }),
            ("team/a.md".into(), Version { stamp: stamp(T0 + 1, 0, "lap"), blob: None, base: Some(stamp(T0, 1, "mini")), of: None }),
        ]);
        let want = hex(
            "4d534632 00000003
             001d 636f6e666c696374732f303132333435363738396162636465662e6d64 000001a1e3cc9d00 00000002 04 6d696e69
               01 cdcdcdcdcdcdcdcdcdcdcdcdcdcdcdcdcdcdcdcdcdcdcdcdcdcdcdcdcdcdcdcd 00
               01 0008 696e6465782e6d64 000001a1e3cc9d00 00000000 03 6c6170 00
             0008 696e6465782e6d64 000001a1e3cc9d00 00000001 04 6d696e69
               01 abababababababababababababababababababababababababababababababab 00 00
             0009 7465616d2f612e6d64 000001a1e3cc9d01 00000000 03 6c6170
               00 01 000001a1e3cc9d00 00000001 04 6d696e69 00",
        );
        assert_eq!(encode(&check(m.clone(), wiki).unwrap()), want);
        assert_eq!(decode(&want), Ok(m));
    }

    /// A length is checked against its limit before anything is read or
    /// allocated for it.
    #[test]
    fn a_length_past_its_limit_is_refused_before_it_is_read() {
        // A path said to be 1,025 bytes long, with none of them sent.
        assert_eq!(decode(&hex("4d534632 00000001 0401")), Err(Refused::TooLong));
        // A member name said to be 65 bytes.
        assert_eq!(decode(&hex("4d534632 00000001 0001 61 000001a1e3cc9d00 00000000 41")), Err(Refused::TooLong));
        // 5,001 files, with none sent.
        assert_eq!(decode(&hex("4d534632 00001389")), Err(Refused::TooMany));
    }

    #[test]
    fn a_manifest_holding_a_path_twice_or_out_of_order_is_refused() {
        let page = "0008 696e6465782e6d64 000001a1e3cc9d00 00000000 01 61 00 00 00";
        let other = "0009 7465616d2f612e6d64 000001a1e3cc9d00 00000000 01 61 00 00 00";
        assert_eq!(decode(&hex(&format!("4d534632 00000002 {page} {page}"))), Err(Refused::NotCanonical));
        assert_eq!(decode(&hex(&format!("4d534632 00000002 {other} {page}"))), Err(Refused::NotCanonical));
        assert!(decode(&hex(&format!("4d534632 00000002 {page} {other}"))).is_ok());
    }

    /// A manifest from a host on another version of moonlet (`MSF1`, from
    /// before 7a) is refused as another format, never read as this one's
    /// and never as damaged bytes; so is a bundle carrying it (Kevin a551).
    #[test]
    fn a_manifest_of_another_format_is_refused_as_such() {
        let old = "4d534631 00000001 0008 696e6465782e6d64 000001a1e3cc9d00 00000000 01 61 00 00";
        assert_eq!(decode(&hex(old)), Err(Refused::AnotherFormat));
        assert_eq!(decode(&hex("4d534639 00000000")), Err(Refused::AnotherFormat));
        let bundle = format!("4d534231 {:08x} {old} 00000000", hex(old).len());
        assert_eq!(crate::synced_transfer::decode_bundle(&hex(&bundle)).err(), Some(Refused::AnotherFormat));
    }

    #[test]
    fn bytes_that_are_not_exactly_a_manifest_are_refused() {
        let page = "0008 696e6465782e6d64 000001a1e3cc9d00 00000000 01 61 00 00 00";
        for bad in [
            String::new(),
            "4e4f5045 00000000".into(),                        // not a manifest at all
            format!("4d534632 00000001 {page} 00"),             // a byte after its end
            "4d534632 00000001 0008 696e6465".into(),           // cut short
            format!("4d534632 00000001 {}", page.replace("01 61 00 00 00", "01 61 02 00")), // a flag that is not 0 or 1
            "4d534632 00000001 0002 c328 000001a1e3cc9d00 00000000 01 61 00 00 00".into(), // not UTF-8
        ] {
            assert_eq!(decode(&hex(&bad)), Err(Refused::Malformed), "{bad}");
        }
    }

    fn page(path: &str, stamp_ms: u64, blob: Option<Blob>) -> (String, Version) {
        (path.into(), Version { stamp: stamp(stamp_ms, 0, "mini"), blob, base: None, of: None })
    }

    fn wiki(p: &str) -> bool {
        crate::team_memory::is_wiki_page(p, &["shop".into()]) || is_set_aside(p)
    }

    #[test]
    fn a_manifest_is_checked_whole_with_the_folders_own_rule_deletes_included() {
        let fine = Manifest::from([page("index.md", T0, Some(Blob([1; 32]))), page("projects/shop/naming.md", T0, None)]);
        assert_eq!(check(fine.clone(), wiki).map(|c| c.files().clone()), Ok(fine));
        // A write and a delete of a file the wiki holds no page as.
        for bad in ["team/AGENTS.md", "team/Naming.md", "projects/other/naming.md", "notes.txt"] {
            for blob in [Some(Blob([1; 32])), None] {
                let m = Manifest::from([page("index.md", T0, None), page(bad, T0, blob)]);
                assert_eq!(check(m, wiki), Err(Refused::NotAFile), "{bad} {blob:?}");
            }
        }
    }

    #[test]
    fn a_path_of_more_than_three_parts_is_refused_whatever_the_folder_takes() {
        let m = Manifest::from([page("a/b/c/d.md", T0, None)]);
        assert_eq!(check(m, |_| true), Err(Refused::TooDeep));
        assert!(check(Manifest::from([page("a/b/c.md", T0, None)]), |_| true).is_ok());
    }

    #[test]
    fn only_the_blobs_this_host_lacks_are_missing_each_once() {
        let m = Manifest::from([
            page("index.md", T0, Some(Blob([1; 32]))),
            page("team/a.md", T0, Some(Blob([2; 32]))),
            page("team/b.md", T0, Some(Blob([2; 32]))),
            page("team/c.md", T0, None),
        ]);
        let m = check(m, wiki).unwrap();
        assert_eq!(missing(&m, |b| *b == Blob([1; 32])), vec![Blob([2; 32])]);
    }

    /// SHA-256 of `abc`, from FIPS 180-2's worked example.
    const ABC: [u8; 32] = [
        0xba, 0x78, 0x16, 0xbf, 0x8f, 0x01, 0xcf, 0xea, 0x41, 0x41, 0x40, 0xde, 0x5d, 0xae, 0x22, 0x23, 0xb0, 0x03, 0x61, 0xa3, 0x96, 0x17,
        0x7a, 0x9c, 0xb4, 0x10, 0xff, 0x61, 0xf2, 0x00, 0x15, 0xad,
    ];

    #[test]
    fn a_bundle_is_refused_for_a_blob_that_is_not_what_its_id_says_or_that_no_file_names() {
        let m = check(Manifest::from([page("index.md", T0, Some(Blob(ABC)))]), wiki).unwrap();
        assert_eq!(check_bundle(&m, &BTreeMap::from([(Blob(ABC), b"abc".to_vec())])), Ok(()));
        assert_eq!(check_bundle(&m, &BTreeMap::from([(Blob(ABC), b"abd".to_vec())])), Err(Refused::HashMismatch));
        let stray = BTreeMap::from([(Blob(ABC), b"abc".to_vec()), (Blob([9; 32]), Vec::new())]);
        assert_eq!(check_bundle(&m, &stray), Err(Refused::StrayBlob));
    }

    const MIN: u64 = 60_000;

    struct Host {
        clock: Log,
        mine: Manifest,
    }

    struct Central {
        head: Head,
        clock: Log,
    }

    fn central() -> Central {
        Central { head: Head::default(), clock: Log::new("central.zzzzzz") }
    }

    fn members() -> BTreeSet<String> {
        ["central.zzzzzz", "laptop.aaaaaa", "mini.bbbbbb"].map(String::from).into()
    }

    fn b(text: &str) -> Blob {
        use sha2::Digest;
        Blob(sha2::Sha256::digest(text).into())
    }

    impl Host {
        fn new(name: &str) -> Host {
            Host { clock: Log::new(name), mine: Manifest::new() }
        }
        fn disk(&self) -> Disk {
            self.mine.iter().filter_map(|(p, v)| v.blob.map(|o| (p.clone(), o))).collect()
        }
        fn edit(&mut self, at: u64, path: &str, text: &str) {
            let mut disk = self.disk();
            disk.insert(path.into(), b(text));
            self.mine = detect(&mut self.clock, at, &self.mine, &disk);
        }
        fn delete(&mut self, at: u64, path: &str) {
            let mut disk = self.disk();
            disk.remove(path);
            self.mine = detect(&mut self.clock, at, &self.mine, &disk);
        }
        /// One round: offer, then take the head.
        fn sync(&mut self, at: u64, c: &mut Central) -> Merged {
            let offered = self.mine.clone();
            let merged = offer(&mut c.head, &check(offered.clone(), wiki).unwrap(), self.clock.member(), &members(), &mut c.clock, at).unwrap();
            self.mine = take(&mut self.clock, at, &self.mine, &offered, &c.head.files).files;
            merged
        }
    }

    /// The pages `m` holds, its copies set aside left out.
    fn live(m: &Manifest) -> BTreeMap<String, Blob> {
        m.iter().filter(|(p, _)| !is_set_aside(p)).filter_map(|(p, v)| v.blob.map(|o| (p.clone(), o))).collect()
    }

    fn blobs_aside(aside: &[(String, Version)]) -> Vec<(String, Option<Blob>)> {
        aside.iter().map(|(p, v)| (p.clone(), v.blob)).collect()
    }

    /// The copies set aside in `m`: path, text, page, and whether its mark
    /// was cleared.
    fn set_asides(m: &Manifest) -> Vec<(String, Option<Blob>, Option<(String, bool)>)> {
        m.iter().filter(|(p, _)| p.starts_with("conflicts/")).map(|(p, v)| (p.clone(), v.blob, v.of.as_ref().map(|a| (a.page.clone(), a.cleared)))).collect()
    }

    /// X142 7a: two edits of one page while apart. The later stays the
    /// page; the other is kept in the head as `conflicts/<16 hex>.md`, of
    /// that page, named by the central host the same whichever offer came
    /// first, and reaches every member.
    #[test]
    fn the_losing_edit_is_kept_as_a_copy_set_aside_of_its_page_in_the_head() {
        let mut names = vec![];
        for laptop_first in [true, false] {
            let mut c = central();
            let (mut laptop, mut mini) = (Host::new("laptop.aaaaaa"), Host::new("mini.bbbbbb"));
            laptop.edit(T0, "team/a.md", "laptop");
            mini.edit(T0 + MIN, "team/a.md", "mini");
            if laptop_first {
                laptop.sync(T0 + 2 * MIN, &mut c);
                mini.sync(T0 + 3 * MIN, &mut c);
            } else {
                mini.sync(T0 + 2 * MIN, &mut c);
                laptop.sync(T0 + 3 * MIN, &mut c);
            }
            laptop.sync(T0 + 4 * MIN, &mut c);
            mini.sync(T0 + 5 * MIN, &mut c);
            assert_eq!(c.head.files["team/a.md"].blob, Some(b("mini")));
            let aside = set_asides(&c.head.files);
            assert_eq!(aside.len(), 1, "{aside:?}");
            let (path, blob, of) = aside[0].clone();
            assert!(is_set_aside(&path), "{path}");
            assert_eq!((blob, of), (Some(b("laptop")), Some(("team/a.md".to_string(), false))));
            assert_eq!(set_asides(&laptop.mine), aside);
            assert_eq!(set_asides(&mini.mine), aside);
            names.push(path);
        }
        assert_eq!(names[0], names[1]);
    }

    /// X142 12: two hosts made one page with the same text apart. The head
    /// keeps the version it has, whichever stamp is later: nothing of it
    /// changes, nothing is set aside, and both hosts hold that version.
    #[test]
    fn an_equal_text_made_apart_keeps_the_version_already_there() {
        for (laptop_at, mini_at) in [(T0, T0 + MIN), (T0 + MIN, T0)] {
            let mut c = central();
            let (mut laptop, mut mini) = (Host::new("laptop.aaaaaa"), Host::new("mini.bbbbbb"));
            laptop.edit(laptop_at, "team/a.md", "same");
            mini.edit(mini_at, "team/a.md", "same");
            laptop.sync(T0 + 2 * MIN, &mut c);
            let before = c.head.files.clone();
            let merged = mini.sync(T0 + 3 * MIN, &mut c);
            laptop.sync(T0 + 4 * MIN, &mut c);
            assert_eq!(blobs_aside(&merged.aside), vec![], "mini at {mini_at}");
            assert_eq!(before["team/a.md"].stamp, stamp(laptop_at, 0, "laptop.aaaaaa"));
            assert_eq!((&c.head.files, &laptop.mine, &mini.mine), (&before, &before, &before), "mini at {mini_at}");
        }
    }

    /// X142 12: the mini changes such a page before it heard that the head
    /// kept the laptop's version: its change names its own version as its
    /// base, and replaces the page plainly, its clock right or too far ahead.
    #[test]
    fn a_change_on_top_of_an_equal_text_whose_reply_was_lost_is_no_conflict() {
        for mini_at in [T0 + MIN, T0 + 120 * MIN] {
            let mut c = central();
            let (mut laptop, mut mini) = (Host::new("laptop.aaaaaa"), Host::new("mini.bbbbbb"));
            laptop.edit(T0, "team/a.md", "same");
            laptop.sync(T0, &mut c);
            mini.edit(mini_at, "team/a.md", "same");
            offer(&mut c.head, &check(mini.mine.clone(), wiki).unwrap(), "mini.bbbbbb", &members(), &mut c.clock, T0 + 2 * MIN).unwrap();
            mini.edit(mini_at + MIN, "team/a.md", "changed");
            let merged = mini.sync(T0 + 3 * MIN, &mut c);
            assert_eq!(blobs_aside(&merged.aside), vec![], "mini at {mini_at}");
            assert_eq!(live(&c.head.files), BTreeMap::from([("team/a.md".to_string(), b("changed"))]));
        }
    }

    /// X142 12: a page deleted on one host and made with the same text on
    /// another follows the latest rule, as any text does: the later wins,
    /// and the text that loses to the delete is set aside.
    #[test]
    fn an_equal_text_and_a_delete_follow_the_latest_rule() {
        for (delete_at, page_kept) in [(10, true), (20, false)] {
            let mut c = central();
            let (mut laptop, mut mini) = (Host::new("laptop.aaaaaa"), Host::new("mini.bbbbbb"));
            laptop.edit(T0, "team/a.md", "same");
            laptop.sync(T0, &mut c);
            laptop.delete(T0 + delete_at * MIN, "team/a.md");
            laptop.sync(T0 + 21 * MIN, &mut c);
            mini.edit(T0 + 15 * MIN, "team/a.md", "same");
            let merged = mini.sync(T0 + 22 * MIN, &mut c);
            let page = ("team/a.md".to_string(), b("same"));
            let want = if page_kept { BTreeMap::from([page]) } else { BTreeMap::new() };
            assert_eq!(live(&c.head.files), want, "delete at {delete_at}");
            let want_aside = if page_kept { vec![] } else { vec![("team/a.md".to_string(), Some(b("same")))] };
            assert_eq!(blobs_aside(&merged.aside), want_aside, "delete at {delete_at}");
        }
    }

    /// X142 12: the text being the one the head has changes nothing in what
    /// an offer is checked for: another member's name is refused, and
    /// another member's version from before the 30 days kept is dropped.
    #[test]
    fn an_equal_text_is_checked_as_any_offer_is() {
        let mut c = central();
        let mut laptop = Host::new("laptop.aaaaaa");
        laptop.edit(T0 + 40 * DAY, "team/a.md", "same");
        laptop.sync(T0 + 40 * DAY, &mut c);
        let before = c.head.clone();
        let minis = |ms: u64| check(Manifest::from([("team/a.md".to_string(), Version { stamp: stamp(ms, 0, "mini.bbbbbb"), blob: Some(b("same")), base: None, of: None })]), wiki).unwrap();
        let spoofed = offer(&mut c.head, &minis(T0 + 40 * DAY), "laptop.aaaaaa", &members(), &mut c.clock, T0 + 40 * DAY);
        assert_eq!(spoofed, Err(Refused::NotYours));
        let old = offer(&mut c.head, &minis(T0), "laptop.aaaaaa", &members(), &mut c.clock, T0 + 40 * DAY).unwrap();
        assert_eq!(old.dropped, vec![("team/a.md".to_string(), stamp(T0, 0, "mini.bbbbbb"))]);
        assert_eq!(c.head, before);
    }

    /// X142 12: a host brings the text a page marked as changed on two
    /// hosts has already: the page, its copy and its mark stay as they are.
    #[test]
    fn an_equal_text_leaves_a_marked_page_and_its_copy_as_they_are() {
        let mut c = central();
        let (mut laptop, mut mini, mut own) = (Host::new("laptop.aaaaaa"), Host::new("mini.bbbbbb"), Host::new("central.zzzzzz"));
        laptop.edit(T0, "team/a.md", "lost");
        mini.edit(T0 + MIN, "team/a.md", "kept");
        laptop.sync(T0 + 2 * MIN, &mut c);
        mini.sync(T0 + 3 * MIN, &mut c);
        let before = c.head.files.clone();
        own.edit(T0 + 4 * MIN, "team/a.md", "kept");
        own.sync(T0 + 5 * MIN, &mut c);
        assert_eq!(c.head.files, before);
        let marked: Vec<_> = set_asides(&own.mine).into_iter().map(|(_, text, of)| (text, of)).collect();
        assert_eq!(marked, [(Some(b("lost")), Some(("team/a.md".to_string(), false)))]);
    }

    impl Host {
        /// Clears the mark of the copy set aside at `path`: its text kept,
        /// its page named no more, on top of what this host holds.
        fn clear(&mut self, at: u64, path: &str) {
            let had = self.mine[path].clone();
            let of = had.of.map(|a| Aside { cleared: true, ..a });
            let v = Version { stamp: self.clock.stamp_now(at), blob: had.blob, base: Some(had.stamp), of };
            self.mine.insert(path.into(), v);
        }
    }

    /// One host clears a page's mark, another clears it at once: the copy
    /// stays, marking no page, on every host, and nothing more is set aside.
    #[test]
    fn a_mark_cleared_on_two_hosts_at_once_is_cleared_everywhere_and_sets_nothing_aside() {
        let mut c = central();
        let (mut laptop, mut mini) = (Host::new("laptop.aaaaaa"), Host::new("mini.bbbbbb"));
        laptop.edit(T0, "team/a.md", "laptop");
        mini.edit(T0 + MIN, "team/a.md", "mini");
        laptop.sync(T0 + 2 * MIN, &mut c);
        mini.sync(T0 + 3 * MIN, &mut c);
        laptop.sync(T0 + 4 * MIN, &mut c);
        let path = set_asides(&c.head.files)[0].0.clone();
        laptop.clear(T0 + 5 * MIN, &path);
        mini.clear(T0 + 5 * MIN, &path);
        laptop.sync(T0 + 6 * MIN, &mut c);
        mini.sync(T0 + 7 * MIN, &mut c);
        laptop.sync(T0 + 8 * MIN, &mut c);
        let want = vec![(path, Some(b("laptop")), Some(("team/a.md".to_string(), true)))];
        assert_eq!(set_asides(&c.head.files), want);
        assert_eq!(set_asides(&laptop.mine), want);
        assert_eq!(set_asides(&mini.mine), want);
    }

    /// X142 10d: a copy whose page is deleted has no page to clear its mark
    /// on: it goes 30 days after the later of the copy and the delete. One
    /// whose page was made again before that stays, and marks it.
    #[test]
    fn a_copy_of_a_deleted_page_goes_thirty_days_after_the_later_of_the_two() {
        let copy = |ms| Version { stamp: stamp(ms, 0, "central"), blob: Some(Blob([1; 32])), base: None, of: Some(Aside { page: "team/a.md".into(), lost: stamp(T0, 0, "lap"), cleared: false }) };
        let path = "conflicts/0123456789abcdef.md";
        let kept = |copy_at: u64, page: Option<(u64, Option<Blob>)>, now: u64| {
            let mut head = Head { files: Manifest::from([(path.to_string(), copy(copy_at))]), ..Head::default() };
            if let Some((at, blob)) = page {
                head.files.insert("team/a.md".into(), Version { stamp: stamp(at, 0, "lap"), blob, base: None, of: None });
            }
            prune(&mut head, now);
            head.files.contains_key(path)
        };
        // The delete the later of the two, then the copy.
        assert!(kept(T0, Some((T0 + 5 * DAY, None)), T0 + 35 * DAY));
        assert!(!kept(T0, Some((T0 + 5 * DAY, None)), T0 + 35 * DAY + 1));
        assert!(kept(T0 + 5 * DAY, Some((T0, None)), T0 + 35 * DAY));
        assert!(!kept(T0 + 5 * DAY, Some((T0, None)), T0 + 35 * DAY + 1));
        // The delete forgotten already, and the page made again.
        assert!(!kept(T0, None, T0 + 30 * DAY + 1));
        assert!(kept(T0, Some((T0 + 5 * DAY, Some(Blob([2; 32])))), T0 + 90 * DAY));
    }

    /// X142 7a: a copy set aside is kept while its page is marked, and for
    /// 30 days after its mark is cleared, so a page cleared by mistake can
    /// be found again; then it leaves the head, and every host with it.
    #[test]
    fn a_cleared_copy_is_kept_thirty_days_and_a_marked_one_until_cleared() {
        let mut c = central();
        let (mut laptop, mut mini) = (Host::new("laptop.aaaaaa"), Host::new("mini.bbbbbb"));
        laptop.edit(T0, "team/a.md", "laptop");
        mini.edit(T0 + MIN, "team/a.md", "mini");
        laptop.sync(T0 + 2 * MIN, &mut c);
        mini.sync(T0 + 3 * MIN, &mut c);
        laptop.sync(T0 + 4 * MIN, &mut c);
        let path = set_asides(&c.head.files)[0].0.clone();
        prune(&mut c.head, T0 + 40 * DAY);
        assert!(c.head.files.contains_key(&path), "a marked copy stays");
        laptop.clear(T0 + 40 * DAY, &path);
        laptop.sync(T0 + 40 * DAY + 1, &mut c);
        // Taken at 40 days and 1 ms: kept to 70 days and 1 ms.
        prune(&mut c.head, T0 + 70 * DAY + 1);
        assert!(c.head.files.contains_key(&path), "30 days after its clear");
        prune(&mut c.head, T0 + 70 * DAY + 2);
        assert!(!c.head.files.contains_key(&path));
        laptop.sync(T0 + 70 * DAY + 3, &mut c);
        assert!(!laptop.mine.contains_key(&path));
    }

    /// A clear is kept 30 days from when the central host took it, never
    /// from a stamp its member chose: a clear stamped long ago keeps its
    /// copy all the same.
    #[test]
    fn a_clear_stamped_long_ago_keeps_its_copy_thirty_days_from_when_it_was_taken() {
        let mut c = central();
        let (mut laptop, mut mini) = (Host::new("laptop.aaaaaa"), Host::new("mini.bbbbbb"));
        laptop.edit(T0, "team/a.md", "laptop");
        mini.edit(T0 + MIN, "team/a.md", "mini");
        laptop.sync(T0 + 2 * MIN, &mut c);
        mini.sync(T0 + 3 * MIN, &mut c);
        laptop.sync(T0 + 4 * MIN, &mut c);
        let path = set_asides(&c.head.files)[0].0.clone();
        // Cleared, stamped at once; taken 40 days on.
        laptop.clear(T0 + 5 * MIN, &path);
        laptop.sync(T0 + 40 * DAY, &mut c);
        assert!(c.head.files[&path].of.as_ref().is_some_and(|a| a.cleared));
        prune(&mut c.head, T0 + 41 * DAY);
        assert!(c.head.files.contains_key(&path), "pruned at once");
    }

    /// A member makes no copy set aside of its own, nor changes one's text
    /// or page: only the central host sets a copy aside.
    #[test]
    fn a_member_makes_no_copy_set_aside_and_changes_none() {
        let mut c = central();
        let (mut laptop, mut mini) = (Host::new("laptop.aaaaaa"), Host::new("mini.bbbbbb"));
        laptop.edit(T0, "team/a.md", "laptop");
        mini.edit(T0 + MIN, "team/a.md", "mini");
        laptop.sync(T0 + 2 * MIN, &mut c);
        mini.sync(T0 + 3 * MIN, &mut c);
        laptop.sync(T0 + 4 * MIN, &mut c);
        let path = set_asides(&c.head.files)[0].0.clone();
        let before = c.head.files[&path].clone();
        // Its text changed, and another page marked.
        laptop.edit(T0 + 5 * MIN, &path, "forged");
        laptop.mine.insert("conflicts/0123456789abcdef.md".into(), Version { stamp: laptop.clock.stamp_now(T0 + 5 * MIN), blob: Some(b("x")), base: None, of: Some(Aside { page: "team/b.md".into(), lost: stamp(T0, 0, "laptop.aaaaaa"), cleared: false }) });
        laptop.sync(T0 + 6 * MIN, &mut c);
        assert_eq!(c.head.files[&path], before);
        assert!(!c.head.files.contains_key("conflicts/0123456789abcdef.md"));
    }

    /// X142 7b (U1): the kept text as it is, each line only the lost one
    /// has after the line it followed there, at the top when it followed
    /// none; a removed line the other side kept comes back.
    #[test]
    fn two_texts_merged_by_line_keep_every_line_either_added() {
        let cases: [(&str, &str, &str, &str); 9] = [
            ("each adds one at the end", "a\nb\nc\n", "a\nb\nd\n", "a\nb\nd\nc\n"),
            ("added at the top", "a\nb\n", "z\na\nb\n", "z\na\nb\n"),
            ("added in the middle", "h\n- x\n- y\n", "h\n- x\n- new\n- y\n", "h\n- x\n- new\n- y\n"),
            ("no last newline", "a\nb", "a\nc", "a\nc\nb\n"),
            ("one empty", "", "a\n", "a\n"),
            ("a removed line comes back", "a\nc\n", "a\nb\nc\n", "a\nb\nc\n"),
            ("a section added after a blank line", "# T\n\n## A\n- a\n", "# T\n\n## A\n- a\n\n## B\n- b\n", "# T\n\n## A\n- a\n\n## B\n- b\n"),
            ("never placed above what it followed", "a\n\nb\n", "a\n\nx\n\nc\n", "a\n\nx\n\nc\nb\n"),
            ("a line moved is not doubled", "b\na\n", "a\nb\n", "b\na\n"),
        ];
        for (what, kept, lost, want) in cases {
            assert_eq!(String::from_utf8(merge_lines(kept.as_bytes(), lost.as_bytes()).unwrap()).unwrap(), want, "{what}");
        }
    }

    /// Kevin a554, M1: a text of 5,000 lines is merged; one of 5,001,
    /// on either side, is not.
    #[test]
    fn texts_past_five_thousand_lines_are_not_merged() {
        let lines = |n: usize, who: &str| -> String { (0..n).map(|i| format!("{who}{i}\n")).collect() };
        let merged = String::from_utf8(merge_lines(lines(5_000, "k").as_bytes(), b"new\n").unwrap()).unwrap();
        assert!(merged.starts_with("new\nk0\nk1\n") && merged.ends_with("k4998\nk4999\n") && merged.lines().count() == 5_001, "{}", &merged[..40]);
        assert!(merge_lines(b"new\n", lines(5_000, "l").as_bytes()).is_some());
        assert!(merge_lines(b"new\n", lines(5_000, "l").trim_end().as_bytes()).is_some(), "no last newline");
        assert_eq!(merge_lines(lines(5_001, "k").as_bytes(), b"new\n"), None);
        assert_eq!(merge_lines(b"new\n", lines(5_001, "l").as_bytes()), None);
        assert_eq!(merge_lines(lines(5_001, "k").trim_end().as_bytes(), b"new\n"), None, "no last newline");
        assert_eq!(merge_lines(b"new\n", lines(5_001, "l").trim_end().as_bytes()), None, "no last newline");
    }

    #[test]
    fn only_conflicts_and_sixteen_lowercase_hex_name_a_copy_set_aside() {
        assert!(is_set_aside("conflicts/0123456789abcdef.md"));
        for no in ["conflicts/0123456789ABCDEF.md", "conflicts/0123456789abcde.md", "conflicts/0123456789abcdef0.md", "conflicts/0123456789abcdeg.md", "team/0123456789abcdef.md", "conflicts/0123456789abcdef.txt", "conflicts/x/0123456789abcdef.md"] {
            assert!(!is_set_aside(no), "{no}");
        }
    }

    /// A copy set aside names a page the folder holds, never another copy;
    /// no other file names a page.
    #[test]
    fn only_a_copy_set_aside_names_a_page_and_only_a_page() {
        let v = |of: &str| Version { stamp: stamp(T0, 0, "mini"), blob: Some(Blob([1; 32])), base: None, of: Some(Aside { page: of.into(), lost: stamp(T0, 0, "lap"), cleared: false }) };
        let fine = Manifest::from([("conflicts/0123456789abcdef.md".into(), v("team/a.md"))]);
        assert!(check(fine, wiki).is_ok());
        for (path, of) in [("team/b.md", "team/a.md"), ("conflicts/0123456789abcdef.md", "conflicts/fedcba9876543210.md"), ("conflicts/0123456789abcdef.md", "team/A.md")] {
            assert_eq!(check(Manifest::from([(path.to_string(), v(of))]), wiki), Err(Refused::NotAFile), "{path} of {of}");
        }
    }

    #[test]
    fn a_change_is_stamped_by_the_accounts_clock_on_top_of_what_it_replaced() {
        let mut laptop = Host::new("laptop.aaaaaa");
        laptop.edit(T0, "index.md", "v1");
        laptop.edit(T0 + MIN, "index.md", "v2");
        assert_eq!(laptop.mine["index.md"], Version { stamp: stamp(T0 + MIN, 0, "laptop.aaaaaa"), blob: Some(b("v2")), base: Some(stamp(T0, 0, "laptop.aaaaaa")), of: None });
        laptop.delete(T0 + 2 * MIN, "index.md");
        assert_eq!(laptop.mine["index.md"], Version { stamp: stamp(T0 + 2 * MIN, 0, "laptop.aaaaaa"), blob: None, base: Some(stamp(T0 + MIN, 0, "laptop.aaaaaa")), of: None });
    }

    /// The laptop edits `team/a.md` offline at 10:10; the mini edits it at
    /// 10:15 and syncs; the laptop is back at 11:00. The mini's text wins
    /// and the laptop's is handed back to be set aside, whichever offer the
    /// central host takes first, and every host holds the same files.
    #[test]
    fn an_offline_edit_made_earlier_loses_to_a_later_one_on_every_host() {
        for laptop_first in [false, true] {
            let mut c = central();
            let (mut laptop, mut mini) = (Host::new("laptop.aaaaaa"), Host::new("mini.bbbbbb"));
            laptop.edit(T0, "team/a.md", "v0");
            laptop.sync(T0, &mut c);
            mini.sync(T0 + 1, &mut c);
            laptop.edit(T0 + 10 * MIN, "team/a.md", "laptop-offline");
            mini.edit(T0 + 15 * MIN, "team/a.md", "mini-later");
            let aside = if laptop_first {
                let a = laptop.sync(T0 + 60 * MIN, &mut c).aside;
                [a, mini.sync(T0 + 61 * MIN, &mut c).aside].concat()
            } else {
                let a = mini.sync(T0 + 16 * MIN, &mut c).aside;
                [a, laptop.sync(T0 + 60 * MIN, &mut c).aside].concat()
            };
            assert_eq!(blobs_aside(&aside), vec![("team/a.md".to_string(), Some(b("laptop-offline")))], "laptop first: {laptop_first}");
            laptop.sync(T0 + 62 * MIN, &mut c);
            let want = BTreeMap::from([("team/a.md".to_string(), b("mini-later"))]);
            assert_eq!((live(&laptop.mine), live(&mini.mine)), (want.clone(), want), "laptop first: {laptop_first}");
        }
    }

    #[test]
    fn an_edit_on_top_of_the_latest_replaces_it_whenever_it_is_offered() {
        let mut c = central();
        let (mut laptop, mut mini) = (Host::new("laptop.aaaaaa"), Host::new("mini.bbbbbb"));
        mini.edit(T0, "index.md", "v1");
        mini.sync(T0, &mut c);
        laptop.sync(T0 + MIN, &mut c);
        laptop.edit(T0 + 2 * MIN, "index.md", "v2");
        assert_eq!(laptop.sync(T0 + 30 * MIN, &mut c), Merged::default());
        mini.sync(T0 + 31 * MIN, &mut c);
        assert_eq!(live(&mini.mine), BTreeMap::from([("index.md".to_string(), b("v2"))]));
    }

    /// The mini's clock is 3 minutes behind the laptop's: its edit of what
    /// it took still comes after it.
    #[test]
    fn a_host_whose_clock_is_behind_still_stamps_after_what_it_took() {
        let mut c = central();
        let (mut laptop, mut mini) = (Host::new("laptop.aaaaaa"), Host::new("mini.bbbbbb"));
        laptop.edit(T0 + 10 * MIN, "team/a.md", "laptop");
        laptop.sync(T0 + 10 * MIN, &mut c);
        mini.sync(T0 + 7 * MIN, &mut c);
        mini.edit(T0 + 8 * MIN, "team/a.md", "mini");
        assert_eq!(mini.mine["team/a.md"].stamp, stamp(T0 + 10 * MIN, 1, "mini.bbbbbb"));
    }

    #[test]
    fn an_offer_sent_again_after_a_lost_reply_is_old_news() {
        let mut c = central();
        let (mut laptop, mut mini) = (Host::new("laptop.aaaaaa"), Host::new("mini.bbbbbb"));
        laptop.edit(T0, "team/a.md", "v1");
        let lost = check(laptop.mine.clone(), wiki).unwrap();
        offer(&mut c.head, &lost, "laptop.aaaaaa", &members(), &mut c.clock, T0).unwrap();
        mini.sync(T0 + MIN, &mut c);
        mini.edit(T0 + 2 * MIN, "team/a.md", "v2");
        mini.sync(T0 + 2 * MIN, &mut c);
        assert_eq!(offer(&mut c.head, &lost, "laptop.aaaaaa", &members(), &mut c.clock, T0 + 3 * MIN), Ok(Merged::default()));
        assert_eq!(live(&c.head.files), BTreeMap::from([("team/a.md".to_string(), b("v2"))]));
    }

    /// Deleted on the laptop, changed on the mini at 10:15 without seeing
    /// the delete: the later of the two wins. A delete that loses leaves
    /// nothing to set aside; a change that loses to a delete is set aside.
    #[test]
    fn a_delete_and_a_change_follow_the_latest_rule() {
        for (delete_at, page_kept) in [(10, true), (20, false)] {
            let mut c = central();
            let (mut laptop, mut mini) = (Host::new("laptop.aaaaaa"), Host::new("mini.bbbbbb"));
            laptop.edit(T0, "team/a.md", "v0");
            laptop.sync(T0, &mut c);
            mini.sync(T0, &mut c);
            laptop.delete(T0 + delete_at * MIN, "team/a.md");
            mini.edit(T0 + 15 * MIN, "team/a.md", "mini");
            let a = laptop.sync(T0 + 30 * MIN, &mut c).aside;
            let aside = [a, mini.sync(T0 + 31 * MIN, &mut c).aside].concat();
            laptop.sync(T0 + 32 * MIN, &mut c);
            let want = if page_kept { BTreeMap::from([("team/a.md".to_string(), b("mini"))]) } else { BTreeMap::new() };
            assert_eq!((live(&laptop.mine), live(&mini.mine)), (want.clone(), want), "delete at {delete_at}");
            let want_aside = if page_kept { vec![] } else { vec![("team/a.md".to_string(), Some(b("mini")))] };
            assert_eq!(blobs_aside(&aside), want_aside, "delete at {delete_at}");
        }
    }

    /// The laptop's clock is an hour fast. Its edit, stamped 11:00, reaches
    /// the central host at 10:00 and is kept as made then: the head holds
    /// the central host's stamp, the original goes to the log only, and the
    /// central host's next stamp is still 10:00, so the mini's 10:30 edit,
    /// made without seeing it, wins.
    #[test]
    fn a_stamp_too_far_ahead_is_taken_as_made_now_before_the_clock_sees_it() {
        let mut c = central();
        let (mut laptop, mut mini) = (Host::new("laptop.aaaaaa"), Host::new("mini.bbbbbb"));
        laptop.edit(T0, "team/a.md", "v0");
        laptop.sync(T0, &mut c);
        mini.sync(T0, &mut c);
        laptop.edit(T0 + 120 * MIN, "team/a.md", "laptop-fast");
        let merged = laptop.sync(T0 + 60 * MIN, &mut c);
        assert_eq!(merged.clamped, vec![("team/a.md".to_string(), stamp(T0 + 120 * MIN, 0, "laptop.aaaaaa"))]);
        assert_eq!(c.head.files["team/a.md"].stamp, stamp(T0 + 60 * MIN, 0, "central.zzzzzz"));
        assert_eq!(c.clock.stamp_now(T0 + 60 * MIN), stamp(T0 + 60 * MIN, 1, "central.zzzzzz"));
        mini.edit(T0 + 90 * MIN, "team/a.md", "mini");
        mini.sync(T0 + 90 * MIN, &mut c);
        laptop.sync(T0 + 91 * MIN, &mut c);
        assert_eq!(live(&laptop.mine), BTreeMap::from([("team/a.md".to_string(), b("mini"))]));
    }

    #[test]
    fn a_stamp_up_to_five_minutes_ahead_is_kept_and_moves_the_central_clock() {
        let mut c = central();
        let mut laptop = Host::new("laptop.aaaaaa");
        laptop.edit(T0 + 5 * MIN, "team/a.md", "v0");
        assert_eq!(laptop.sync(T0, &mut c).clamped, vec![]);
        assert_eq!(c.head.files["team/a.md"].stamp, stamp(T0 + 5 * MIN, 0, "laptop.aaaaaa"));
        assert_eq!(c.clock.stamp_now(T0), stamp(T0 + 5 * MIN, 1, "central.zzzzzz"));
    }

    /// Two hosts stamp one page in the same ms with the same counter: the
    /// member name picks the same winner, whichever offer comes first.
    #[test]
    fn an_equal_stamp_tie_goes_to_the_later_member_name_everywhere() {
        for mini_first in [false, true] {
            let mut c = central();
            let (mut laptop, mut mini) = (Host::new("laptop.aaaaaa"), Host::new("mini.bbbbbb"));
            laptop.edit(T0, "team/a.md", "v0");
            laptop.sync(T0, &mut c);
            mini.sync(T0, &mut c);
            laptop.edit(T0 + MIN, "team/a.md", "laptop");
            mini.edit(T0 + MIN, "team/a.md", "mini");
            let mut aside = vec![];
            for h in if mini_first { [&mut mini, &mut laptop] } else { [&mut laptop, &mut mini] } {
                aside.extend(h.sync(T0 + 2 * MIN, &mut c).aside);
            }
            laptop.sync(T0 + 3 * MIN, &mut c);
            mini.sync(T0 + 3 * MIN, &mut c);
            assert_eq!(live(&c.head.files), BTreeMap::from([("team/a.md".to_string(), b("mini"))]), "mini first: {mini_first}");
            assert_eq!(blobs_aside(&aside), vec![("team/a.md".to_string(), Some(b("laptop")))], "mini first: {mini_first}");
            assert_eq!(live(&laptop.mine), live(&mini.mine));
        }
    }

    const DAY: u64 = 24 * 60 * MIN;

    #[test]
    fn a_delete_is_forgotten_after_thirty_days_and_a_live_file_never_is() {
        let mut c = central();
        let mut laptop = Host::new("laptop.aaaaaa");
        laptop.edit(T0, "team/a.md", "a");
        laptop.edit(T0, "team/b.md", "b");
        laptop.sync(T0, &mut c);
        laptop.delete(T0 + MIN, "team/b.md");
        laptop.sync(T0 + MIN, &mut c);
        prune(&mut c.head, T0 + MIN + 30 * DAY);
        assert!(c.head.files.contains_key("team/b.md"), "30 days to the ms: kept");
        prune(&mut c.head, T0 + MIN + 30 * DAY + 1);
        assert_eq!(c.head.files.keys().collect::<Vec<_>>(), ["team/a.md"]);
    }

    /// A page deleted, its delete forgotten, and a host away all that time
    /// offers its old edit: handed back to be set aside, not brought back.
    #[test]
    fn a_host_away_past_the_kept_days_does_not_bring_back_a_deleted_page() {
        let mut c = central();
        let (mut laptop, mut mini) = (Host::new("laptop.aaaaaa"), Host::new("mini.bbbbbb"));
        laptop.edit(T0, "team/a.md", "v0");
        laptop.sync(T0, &mut c);
        mini.sync(T0, &mut c);
        laptop.edit(T0 + MIN, "team/a.md", "laptop-away");
        mini.delete(T0 + 2 * MIN, "team/a.md");
        mini.sync(T0 + 2 * MIN, &mut c);
        prune(&mut c.head, T0 + 31 * DAY);
        let merged = laptop.sync(T0 + 40 * DAY, &mut c);
        assert_eq!(blobs_aside(&merged.aside), vec![("team/a.md".to_string(), Some(b("laptop-away")))]);
        assert_eq!(live(&laptop.mine), BTreeMap::new());
    }

    /// A change and a delete the head still has: the later one wins, to the
    /// last of the 30 days.
    #[test]
    fn a_change_against_a_delete_still_kept_wins_only_when_it_is_later() {
        for (changed, pages) in [(T0 + 2 * MIN, vec![]), (T0 + 9 * MIN, vec!["team/a.md"])] {
            for now in [T0 + 10 * MIN, T0 + 5 * MIN + 30 * DAY] {
                let mut c = central();
                let (mut laptop, mut mini) = (Host::new("laptop.aaaaaa"), Host::new("mini.bbbbbb"));
                laptop.edit(T0, "team/a.md", "v0");
                laptop.sync(T0, &mut c);
                mini.sync(T0, &mut c);
                laptop.edit(changed, "team/a.md", "v1");
                mini.delete(T0 + 5 * MIN, "team/a.md");
                mini.sync(T0 + 5 * MIN, &mut c);
                prune(&mut c.head, now);
                assert!(c.head.files.contains_key("team/a.md"), "the delete is kept");
                laptop.sync(now, &mut c);
                assert_eq!(live(&c.head.files).into_keys().collect::<Vec<_>>(), pages, "changed {} min after T0, now {now}", (changed - T0) / MIN);
            }
        }
    }

    /// A page deleted, its delete forgotten, and a host that did not change
    /// it since: however far its clock is ahead, the page stays deleted.
    #[test]
    fn a_clock_far_ahead_brings_back_no_page_whose_delete_is_forgotten() {
        for ahead in [0, 20, 400] {
            let mut c = central();
            let (mut laptop, mut mini) = (Host::new("laptop.aaaaaa"), Host::new("mini.bbbbbb"));
            for (at, text) in [(T0, "v0"), (T0 + MIN, "v1")] {
                laptop.edit(at + ahead * DAY, "team/a.md", text);
                laptop.sync(at, &mut c);
            }
            mini.sync(T0 + MIN, &mut c);
            mini.delete(T0 + 2 * MIN, "team/a.md");
            mini.sync(T0 + 2 * MIN, &mut c);
            prune(&mut c.head, T0 + 33 * DAY);
            laptop.edit(T0 + (33 + ahead) * DAY, "team/b.md", "new");
            laptop.sync(T0 + 33 * DAY, &mut c);
            assert_eq!(live(&c.head.files), BTreeMap::from([("team/b.md".to_string(), b("new"))]), "{ahead} days ahead");
        }
    }

    /// A copy set aside the head does not have is not taken, whatever it
    /// stands on.
    #[test]
    fn a_copy_set_aside_the_head_does_not_have_is_taken_from_no_member() {
        for base in [None, Some(stamp(T0, 0, "laptop.aaaaaa"))] {
            let mut c = central();
            let of = Aside { page: "team/a.md".into(), lost: stamp(T0, 0, "laptop.aaaaaa"), cleared: false };
            let copy = Version { stamp: stamp(T0 + 1, 0, "laptop.aaaaaa"), blob: Some(b("x")), base, of: Some(of) };
            let path = set_aside_path(&PLAIN, "team/a.md", &stamp(T0, 0, "laptop.aaaaaa"));
            offer(&mut c.head, &check([(path, copy)].into(), |_| true).unwrap(), "laptop.aaaaaa", &members(), &mut c.clock, T0 + MIN).unwrap();
            assert_eq!(c.head.files, Manifest::new());
        }
    }

    #[test]
    fn a_purge_names_no_path_and_removes_the_versions_up_to_its_stamp() {
        // `printf 'wiki\0ws-1\0team/a.md' | shasum -a 256`
        let purge = Purge::new("wiki", "ws-1", "team/a.md", stamp(T0, 2, "mini"));
        assert_eq!(purge.hash.to_vec(), hex("a0e912a89b3f8e0f748d129fbc82a355a229b9aea36836bd5701dd1f65931c73"));
        let at = |ms, n| Version { stamp: stamp(ms, n, "lap"), blob: Some(Blob([1; 32])), base: None, of: None };
        assert!(purge.covers("wiki", "ws-1", "team/a.md", &at(T0, 1)));
        assert!(purge.covers("wiki", "ws-1", "team/a.md", &at(T0, 2)), "lap's stamp sorts before mini's at the same ms and counter");
        assert!(!purge.covers("wiki", "ws-1", "team/a.md", &at(T0, 3)));
        assert!(!purge.covers("wiki", "ws-1", "team/b.md", &at(T0, 1)));
        assert!(!purge.covers("wiki", "ws-2", "team/a.md", &at(T0, 1)));
    }

    /// Edgar a9: purges are one map by hash, each file looked up in it,
    /// never scanned; a whole folder's purge, the bulk one, is one record
    /// that covers each of its pages.
    /// X142 9a: a purge reaches a day's copy made on or after the day it
    /// was made anywhere, never one made before; a folder's purge reaches
    /// each of its pages.
    #[test]
    fn a_purge_reaches_the_days_copies_made_after_it() {
        // 2026-12-10 12:00 UTC.
        let through = Stamp { ms: 1_796_904_000_000, n: 0, member: "mini".into() };
        let purges = Purges::new([Purge::new("wiki", "ws-1", "team/a.md", through.clone())]);
        assert!(purges.reaches_day("wiki", "ws-1", "team/a.md", "2026-12-10", None));
        assert!(purges.reaches_day("wiki", "ws-1", "team/a.md", "2026-12-11", None));
        assert!(!purges.reaches_day("wiki", "ws-1", "team/a.md", "2026-12-12", None), "made again after its purge");
        assert!(!purges.reaches_day("wiki", "ws-1", "team/b.md", "2026-12-10", None));
        assert!(!purges.reaches_day("wiki", "ws-2", "team/a.md", "2026-12-10", None));
        let folder = Purges::new([Purge::folder("wiki", "ws-1", through)]);
        assert!(folder.reaches_day("wiki", "ws-1", "projects/shop/x.md", "2026-12-11", None));
    }

    /// A day named by a date after the purge, but whose copy was written
    /// before it (its host's clock set far ahead), is reached; one written
    /// after the purge is not.
    #[test]
    fn a_purge_reaches_a_day_copy_written_before_it_whatever_its_date() {
        // 2026-12-10 12:00 UTC.
        let purges = Purges::new([Purge::new("wiki", "ws-1", "team/a.md", Stamp { ms: 1_796_904_000_000, n: 0, member: "mini".into() })]);
        // 2026-12-09 12:00 UTC and 2026-12-11 12:00 UTC.
        assert!(purges.reaches_day("wiki", "ws-1", "team/a.md", "2027-03-01", Some(1_796_817_600_000)));
        assert!(!purges.reaches_day("wiki", "ws-1", "team/a.md", "2027-03-01", Some(1_796_990_400_000)));
        assert!(!purges.reaches_day("wiki", "ws-1", "team/a.md", "2027-03-01", None));
    }

    #[test]
    fn purges_are_looked_up_by_hash_and_a_folders_purge_covers_each_page() {
        let page = Purge::new("wiki", "ws-1", "team/a.md", stamp(T0, 2, "mini"));
        let folder = Purge::folder("wiki", "ws-1", stamp(T0, 5, "mini"));
        // `printf 'wiki\0ws-1\0' | shasum -a 256`
        assert_eq!(folder.hash.to_vec(), hex("d80d45756ddf8978732e22ccd3e8af35bfd85aea927781bbc66d405a2ac23fb9"));
        let at = |ms, n| Version { stamp: stamp(ms, n, "lap"), blob: Some(Blob([1; 32])), base: None, of: None };
        let purges = Purges::new([page.clone(), folder.clone()]);
        assert_eq!(purges.covering("wiki", "ws-1", "team/a.md", &at(T0, 1)), Some(page.hash));
        // The version stamped at the purge's own stamp is purged too.
        let own = Version { stamp: stamp(T0, 2, "mini"), ..at(T0, 2) };
        assert_eq!(purges.covering("wiki", "ws-1", "team/a.md", &own), Some(page.hash));
        assert_eq!(purges.covering("wiki", "ws-1", "team/a.md", &at(T0, 3)), Some(folder.hash));
        assert_eq!(purges.covering("wiki", "ws-1", "team/b.md", &at(T0, 4)), Some(folder.hash));
        assert_eq!(purges.covering("wiki", "ws-1", "team/b.md", &at(T0, 6)), None);
        assert_eq!(purges.covering("wiki", "ws-2", "team/b.md", &at(T0, 4)), None);
        // Two purges of one path: the later one counts.
        let purges = Purges::new([page.clone(), Purge::new("wiki", "ws-1", "team/a.md", stamp(T0, 1, "mini"))]);
        assert_eq!(purges.covering("wiki", "ws-1", "team/a.md", &at(T0, 2)), Some(page.hash));
        assert_eq!(Purges::default().covering("wiki", "ws-1", "team/a.md", &at(T0, 1)), None);
    }

    /// X142 7a: a purge of a page removes its copies set aside, marked or
    /// cleared, by the stamp of the version each keeps, whenever it was set
    /// aside; a copy of a version made after the purge stays.
    #[test]
    fn a_purge_of_a_page_covers_its_copies_set_aside_by_the_version_they_keep() {
        let purge = Purge::new("wiki", "ws-1", "team/a.md", stamp(T0, 2, "mini"));
        let purges = Purges::new([purge.clone()]);
        let copy = |lost: u32, cleared| Version { stamp: stamp(T0 + DAY, 0, "central"), blob: Some(Blob([1; 32])), base: None, of: Some(Aside { page: "team/a.md".into(), lost: stamp(T0, lost, "lap"), cleared }) };
        let at = "conflicts/0123456789abcdef.md";
        let page = purge.hash;
        assert_eq!(purges.covering("wiki", "ws-1", at, &copy(1, false)), Some(page));
        assert_eq!(purges.covering("wiki", "ws-1", at, &copy(1, true)), Some(page));
        assert_eq!(purges.covering("wiki", "ws-1", at, &copy(3, false)), None);
    }

    /// Only the central host clamps: a member whose clock is 10 minutes
    /// behind takes the head's stamps as they are, and stamps after them.
    #[test]
    fn a_member_takes_the_heads_stamps_as_they_are() {
        let mut c = central();
        let (mut laptop, mut mini) = (Host::new("laptop.aaaaaa"), Host::new("mini.bbbbbb"));
        laptop.edit(T0 + 10 * MIN, "team/a.md", "v0");
        laptop.sync(T0 + 10 * MIN, &mut c);
        mini.sync(T0, &mut c);
        assert_eq!(mini.mine["team/a.md"].stamp, stamp(T0 + 10 * MIN, 0, "laptop.aaaaaa"));
        mini.edit(T0, "team/a.md", "v1");
        assert_eq!(mini.mine["team/a.md"].stamp, stamp(T0 + 10 * MIN, 1, "mini.bbbbbb"));
    }

    /// A full head takes no new path: the offer is refused whole and the
    /// head stays as it was, so it can still be written and fetched; a
    /// change to a path it holds is taken (#828).
    #[test]
    fn an_offer_that_would_take_the_head_past_its_file_limit_is_refused_whole() {
        let mut c = central();
        let laptop = |i: usize| Version { stamp: stamp(T0, i as u32, "laptop.aaaaaa"), blob: Some(b(&format!("p{i}"))), base: None, of: None };
        c.head.files = (0..5_000).map(|i| (format!("team/p{i}.md"), laptop(i))).collect();
        let full = c.head.clone();
        let new = Manifest::from([("team/new.md".into(), Version { stamp: stamp(T0 + 1, 0, "mini.bbbbbb"), blob: Some(b("new")), base: None, of: None })]);
        assert_eq!(offer(&mut c.head, &check(new, wiki).unwrap(), "mini.bbbbbb", &members(), &mut c.clock, T0 + 1), Err(Refused::TooMany));
        assert_eq!(c.head, full);
        let edit = Manifest::from([("team/p7.md".into(), Version { stamp: stamp(T0 + 1, 0, "mini.bbbbbb"), blob: Some(b("edit")), base: Some(laptop(7).stamp), of: None })]);
        assert!(offer(&mut c.head, &check(edit, wiki).unwrap(), "mini.bbbbbb", &members(), &mut c.clock, T0 + 1).is_ok());
        assert_eq!(c.head.files["team/p7.md"].blob, Some(b("edit")));
        assert_eq!(c.head.files.len(), 5_000);
        // An edit at once with another's, whose copy set aside would be
        // the 5,001st file (X142 7a).
        let after = c.head.clone();
        let at_once = Manifest::from([("team/p8.md".into(), Version { stamp: stamp(T0 + 2, 0, "mini.bbbbbb"), blob: Some(b("at once")), base: None, of: None })]);
        assert_eq!(offer(&mut c.head, &check(at_once, wiki).unwrap(), "mini.bbbbbb", &members(), &mut c.clock, T0 + 2), Err(Refused::TooMany));
        assert_eq!(c.head, after);
    }

    /// A manifest made here is held to the limits a peer's is: what
    /// [`encode`] writes, [`decode`] reads back.
    #[test]
    fn a_manifest_past_the_byte_forms_limits_is_refused_before_it_is_written() {
        let many: Manifest = (0..5_001).map(|i| page(&format!("team/p{i}.md"), T0, None)).collect();
        assert_eq!(check(many, |_| true), Err(Refused::TooMany));
        let long = "m".repeat(65);
        let named = Manifest::from([("index.md".into(), Version { stamp: stamp(T0, 0, &long), blob: None, base: None, of: None })]);
        assert_eq!(check(named, wiki), Err(Refused::TooLong));
        let based = Manifest::from([("index.md".into(), Version { stamp: stamp(T0, 0, "mini"), blob: None, base: Some(stamp(T0, 0, "")), of: None })]);
        assert_eq!(check(based, wiki), Err(Refused::TooLong));
    }

    /// A clamped stamp is the central host's own, so it never stands for a
    /// stamp the author makes later: the laptop's daemon, started again,
    /// stamps another page just as the central host clamped its first.
    #[test]
    fn a_clamped_stamp_never_hides_a_later_change_of_its_author() {
        let mut c = central();
        let mut laptop = Host::new("laptop.aaaaaa");
        laptop.edit(T0 + 120 * MIN, "team/a.md", "fast");
        laptop.sync(T0 + 60 * MIN, &mut c);
        let mut again = Host::new("laptop.aaaaaa");
        again.edit(T0 + 60 * MIN, "team/b.md", "b");
        again.sync(T0 + 60 * MIN, &mut c);
        assert_eq!(live(&c.head.files), BTreeMap::from([("team/a.md".to_string(), b("fast")), ("team/b.md".to_string(), b("b"))]));
    }

    /// The reply to a clamped offer is lost: the laptop's next edit names
    /// its own first stamp as its base, and still replaces it plainly.
    #[test]
    fn an_edit_on_top_of_a_clamped_version_whose_reply_was_lost_is_no_conflict() {
        let mut c = central();
        let mut laptop = Host::new("laptop.aaaaaa");
        laptop.edit(T0 + 120 * MIN, "team/a.md", "v1");
        offer(&mut c.head, &check(laptop.mine.clone(), wiki).unwrap(), "laptop.aaaaaa", &members(), &mut c.clock, T0 + 60 * MIN).unwrap();
        laptop.edit(T0 + 121 * MIN, "team/a.md", "v2");
        let merged = laptop.sync(T0 + 61 * MIN, &mut c);
        assert_eq!(blobs_aside(&merged.aside), vec![]);
        assert_eq!(live(&c.head.files), BTreeMap::from([("team/a.md".to_string(), b("v2"))]));
    }

    /// A page deleted, its delete forgotten, and a host away all that time
    /// still holds the page as first made, with no base: not brought back.
    /// Made by the host itself, it is handed back to be set aside; made by
    /// another member, the head no longer knows it, so the whole offer is
    /// refused and the host replaces its tree.
    #[test]
    fn a_host_away_past_the_kept_days_does_not_bring_back_a_page_it_never_changed() {
        let mut c = central();
        let (mut laptop, mut mini) = (Host::new("laptop.aaaaaa"), Host::new("mini.bbbbbb"));
        mini.edit(T0, "team/a.md", "v0");
        mini.sync(T0, &mut c);
        laptop.sync(T0, &mut c);
        mini.delete(T0 + MIN, "team/a.md");
        mini.sync(T0 + MIN, &mut c);
        prune(&mut c.head, T0 + 31 * DAY);
        laptop.edit(T0 + 40 * DAY, "team/b.md", "new");
        let offered = check(laptop.mine.clone(), wiki).unwrap();
        let merged = offer(&mut c.head, &offered, "laptop.aaaaaa", &members(), &mut c.clock, T0 + 40 * DAY).unwrap();
        assert_eq!(merged.dropped, vec![("team/a.md".to_string(), stamp(T0, 0, "mini.bbbbbb"))]);
        assert_eq!(blobs_aside(&merged.aside), vec![]);
        assert_eq!(live(&c.head.files), BTreeMap::from([("team/b.md".to_string(), b("new"))]));
        // Not taken as seen either: offered again, it is dropped again.
        let again = offer(&mut c.head, &offered, "laptop.aaaaaa", &members(), &mut c.clock, T0 + 40 * DAY + 1).unwrap();
        assert_eq!(again.dropped, vec![("team/a.md".to_string(), stamp(T0, 0, "mini.bbbbbb"))]);
    }

    /// Bob: another member's version new to the head but stamped inside the
    /// kept days is a spoof, not a forgotten page: the whole offer is
    /// refused.
    #[test]
    fn another_members_version_new_to_the_head_from_inside_the_kept_days_is_refused_whole() {
        let mut c = central();
        let mut laptop = Host::new("laptop.aaaaaa");
        laptop.edit(T0 + 40 * DAY, "team/b.md", "new");
        let mut offered = laptop.mine.clone();
        offered.insert("team/a.md".into(), Version { stamp: stamp(T0 + 10 * DAY + 1, 0, "mini.bbbbbb"), blob: Some(b("x")), base: None, of: None });
        let refused = offer(&mut c.head, &check(offered, wiki).unwrap(), "laptop.aaaaaa", &members(), &mut c.clock, T0 + 40 * DAY);
        assert_eq!(refused, Err(Refused::NotYours));
        assert_eq!(c.head, Head::default());
    }

    #[test]
    fn a_host_away_past_the_kept_days_does_not_bring_back_its_own_page_it_never_changed() {
        let mut c = central();
        let (mut laptop, mut mini) = (Host::new("laptop.aaaaaa"), Host::new("mini.bbbbbb"));
        laptop.edit(T0, "team/a.md", "v0");
        laptop.sync(T0, &mut c);
        mini.sync(T0, &mut c);
        mini.delete(T0 + MIN, "team/a.md");
        mini.sync(T0 + MIN, &mut c);
        prune(&mut c.head, T0 + 31 * DAY);
        let merged = laptop.sync(T0 + 40 * DAY, &mut c);
        assert_eq!(blobs_aside(&merged.aside), vec![("team/a.md".to_string(), Some(b("v0")))]);
        assert_eq!((live(&c.head.files), live(&laptop.mine)), (BTreeMap::new(), BTreeMap::new()));
    }

    /// Kevin a109 M1: a member offers a new version only under its own
    /// name, so it cannot win a tie, take another's credit, or make another
    /// member's real change old news. The whole offer is refused.
    #[test]
    fn a_new_version_under_another_members_name_is_refused_whole() {
        for name in ["mini.bbbbbb", "central.zzzzzz"] {
            let mut c = central();
            let mut laptop = Host::new("laptop.aaaaaa");
            laptop.edit(T0, "index.md", "mine");
            let mut offered = laptop.mine.clone();
            offered.insert("team/a.md".into(), Version { stamp: stamp(T0, 0, name), blob: Some(b("spoofed")), base: None, of: None });
            let refused = offer(&mut c.head, &check(offered, wiki).unwrap(), "laptop.aaaaaa", &members(), &mut c.clock, T0);
            assert_eq!(refused, Err(Refused::NotYours), "{name}");
            assert_eq!(c.head, Head::default(), "{name}");
        }
    }

    #[test]
    fn a_stamp_or_base_naming_no_member_is_refused_whole() {
        let mut c = central();
        let own = |base| Version { stamp: stamp(T0, 0, "laptop.aaaaaa"), blob: Some(b("x")), base, of: None };
        for v in [Version { stamp: stamp(T0, 0, "stranger.cccccc"), blob: None, base: None, of: None }, own(Some(stamp(T0 - 1, 0, "stranger.cccccc")))] {
            let offered = Manifest::from([("index.md".to_string(), own(None)), ("team/a.md".to_string(), v.clone())]);
            let refused = offer(&mut c.head, &check(offered, wiki).unwrap(), "laptop.aaaaaa", &members(), &mut c.clock, T0);
            assert_eq!(refused, Err(Refused::UnknownMember), "{v:?}");
            assert_eq!(c.head, Head::default());
        }
    }

    /// What a member took from the head, it offers back under its author's
    /// name, the central host's clamped stamps included.
    #[test]
    fn a_head_version_offered_back_under_its_author_passes() {
        let mut c = central();
        let (mut laptop, mut mini) = (Host::new("laptop.aaaaaa"), Host::new("mini.bbbbbb"));
        mini.edit(T0, "index.md", "by mini");
        mini.edit(T0 + 120 * MIN, "team/a.md", "fast");
        mini.sync(T0, &mut c);
        laptop.sync(T0 + MIN, &mut c);
        laptop.edit(T0 + 2 * MIN, "team/b.md", "by laptop");
        let offered = check(laptop.mine.clone(), wiki).unwrap();
        assert_eq!(offer(&mut c.head, &offered, "laptop.aaaaaa", &members(), &mut c.clock, T0 + 3 * MIN), Ok(Merged::default()));
        assert_eq!(live(&c.head.files).len(), 3);
    }

    /// Kevin a109 M2: a host offline during the purge edits the purged page
    /// later. Its edit is stamped after the purge, but stands on the purged
    /// version, so it is covered too. A new page made after the purge,
    /// with no base or on the purge's own delete, is not.
    #[test]
    fn an_edit_on_top_of_a_purged_version_is_purged_too() {
        let purged = stamp(T0, 2, "mini");
        let purge = Purge::new("wiki", "ws-1", "team/a.md", purged.clone());
        let later = |base| Version { stamp: stamp(T0 + DAY, 0, "lap"), blob: Some(Blob([1; 32])), base, of: None };
        assert!(purge.covers("wiki", "ws-1", "team/a.md", &later(Some(purged.clone()))));
        assert!(purge.covers("wiki", "ws-1", "team/a.md", &later(Some(stamp(T0, 1, "mini")))));
        assert!(!purge.covers("wiki", "ws-1", "team/a.md", &later(None)));
        assert!(!purge.covers("wiki", "ws-1", "team/a.md", &later(Some(stamp(T0, 3, "mini")))), "on the purge's delete");
    }

    /// Kevin a112 C2: the blob of a version the central host drops is
    /// never asked for, and a refused offer asks for none.
    #[test]
    fn an_offer_asks_only_for_the_blobs_of_versions_it_takes() {
        let mut c = central();
        let (mut laptop, mut mini) = (Host::new("laptop.aaaaaa"), Host::new("mini.bbbbbb"));
        mini.edit(T0, "team/a.md", "old");
        mini.sync(T0, &mut c);
        laptop.sync(T0, &mut c);
        mini.delete(T0 + MIN, "team/a.md");
        mini.sync(T0 + MIN, &mut c);
        prune(&mut c.head, T0 + 31 * DAY);
        laptop.edit(T0 + 40 * DAY, "team/b.md", "new");
        let offered = check(laptop.mine.clone(), wiki).unwrap();
        assert_eq!(missing_in_offer(&c.head, &offered, "laptop.aaaaaa", &members(), T0 + 40 * DAY, |_| false), Ok(vec![b("new")]));
        assert_eq!(missing_in_offer(&c.head, &offered, "mini.bbbbbb", &members(), T0 + 40 * DAY, |_| false), Err(Refused::NotYours));
    }

    /// Kevin a112 B6: the page the head dropped is no longer in the away
    /// host's manifest, but still on its disk: `take` names it, so it is
    /// cleared before the next round makes it a new version.
    #[test]
    fn a_fetch_names_the_files_the_head_dropped_that_this_host_still_holds() {
        let mut c = central();
        let (mut laptop, mut mini) = (Host::new("laptop.aaaaaa"), Host::new("mini.bbbbbb"));
        mini.edit(T0, "team/a.md", "old");
        mini.sync(T0, &mut c);
        laptop.sync(T0, &mut c);
        mini.delete(T0 + MIN, "team/a.md");
        mini.sync(T0 + MIN, &mut c);
        prune(&mut c.head, T0 + 31 * DAY);
        laptop.edit(T0 + 40 * DAY, "team/b.md", "new");
        let offered = laptop.mine.clone();
        offer(&mut c.head, &check(offered.clone(), wiki).unwrap(), "laptop.aaaaaa", &members(), &mut c.clock, T0 + 40 * DAY).unwrap();
        let taken = take(&mut laptop.clock, T0 + 40 * DAY, &laptop.mine, &offered, &c.head.files);
        assert_eq!(taken.left_out, vec!["team/a.md".to_string()]);
        assert_eq!(live(&taken.files), BTreeMap::from([("team/b.md".to_string(), b("new"))]));
    }
}
