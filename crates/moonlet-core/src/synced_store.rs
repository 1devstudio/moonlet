//! Where a synced folder's versions are kept on each host (X142 stack B):
//! `team/.store/<kind>/<workspace>/`, outside every teammate's folder and
//! outside the wiki, so no chat reaches it. Blobs live in `objects/ab/<sha>`
//! by their SHA-256; the head in `head.json`, with a copy each night in
//! `nights/`. Folders are 0700 and files 0600; every file is written whole
//! ([`crate::paths::write_whole`]): a blob before the head that names it.

use std::path::{Path, PathBuf};

use anyhow::{Result, bail};

use crate::account::Log;
use crate::synced_folder::{Blob, Head, Purges};

/// What a kind of synced folder carries and how (X142): the folder sync
/// itself is the same for every kind.
pub struct FolderKind {
    /// Its name on the wire and in the store's path (`.store/<name>/<ws>`).
    pub name: &'static str,
    /// Whether a relative path is a file this kind carries, its set-aside
    /// copies included, without knowing the workspace's projects.
    pub is_file: fn(&str) -> bool,
    /// The same, knowing what this host knows that names the folder's files
    /// (its [keys](crate::synced_disk::FolderDisk::keys)).
    pub is_known_file: fn(&str, &[String]) -> bool,
    /// The key a file's path names, if any: a file whose key this host did
    /// not know at its last round starts from what its disk has (X142 10d).
    pub key_of: fn(&str) -> Option<&str>,
    /// The most its files may hold together, and so the most a fetch of
    /// its head carries.
    pub content_cap: u64,
    /// Which central-only switch turns the folder on for a workspace.
    pub switch: Switch,
    /// Whether a file met on two hosts at once keeps the lines of both
    /// (X142 7b) instead of setting one version aside.
    pub merges_lines: fn(&str) -> bool,
    /// Whether the central host keeps copies of it by day (X142 9a).
    pub keeps_days: bool,
    /// What the folder that holds a file's copies set aside is called in
    /// the line that marks it changed on two hosts ("this wiki").
    pub called: fn(&str) -> &'static str,
    /// How deep its paths go, how many files it holds, where a lost
    /// version is set aside and whether letter case folds.
    pub shape: crate::synced_folder::Shape,
    /// Who may write a new version of a path (X127): any member, the
    /// central host alone, or a teammate's home.
    pub writer: fn(&str) -> Writer<'_>,
    /// The teammate whose folder a path is in, if the kind holds
    /// teammates' folders: one let go no longer syncs (X127).
    pub teammate_of: fn(&str) -> Option<&str>,
    /// The path that says in the central host's head that a teammate, by
    /// id, was let go, if the kind has one: a member keeps that teammate's
    /// files left out of the head on its disk (X127).
    pub gone_path: fn(&str) -> Option<String>,
    /// Whether a path is past what the folder keeps at `now_ms`, in ms: the
    /// central host drops it from its head, and each host keeps its own
    /// file of it.
    pub expired: fn(&str, u64) -> bool,
}

/// The central-only record that turns a kind of synced folder on for a
/// workspace: each kind has its own, and one never turns another on.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Switch {
    /// `team_files` (X142).
    TeamFiles,
    /// `team_sync` (X127).
    TeamSync,
}

/// Who may write a new version of a path of a synced folder (X127).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Writer<'a> {
    /// Every member.
    Any,
    /// The central host alone: the history.
    Central,
    /// The home of the teammate with this id.
    Home(&'a str),
}

/// Who writes what in an account's synced folders (X127): this host, the
/// central host, and by teammate id its home now and every host the
/// central host ever named its home. All worker ids.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Authors {
    pub me: String,
    pub central: String,
    pub home: std::collections::BTreeMap<String, String>,
    pub ever: std::collections::BTreeMap<String, std::collections::BTreeSet<String>>,
    /// The teammates let go: their folders no longer sync (X127).
    pub gone: std::collections::BTreeSet<String>,
}

/// No author known: enough for a folder every member writes.
pub static NO_AUTHORS: Authors = Authors { me: String::new(), central: String::new(), home: std::collections::BTreeMap::new(), ever: std::collections::BTreeMap::new(), gone: std::collections::BTreeSet::new() };

impl Authors {
    /// Whether `author`, a worker id, may offer a new version of `path` of
    /// a folder of `kind`: its writer, and for a teammate's path only its
    /// home now. A former home's offer after a move is refused; it keeps
    /// such edits back once it hears of the move ([`Authors::offers`]).
    pub fn may_offer(&self, kind: &FolderKind, path: &str, author: Option<&str>) -> bool {
        match (kind.writer)(path) {
            Writer::Any => true,
            Writer::Central => author.is_some_and(|a| !a.is_empty() && a == self.central),
            Writer::Home(id) => author.is_some_and(|a| !a.is_empty() && self.home.get(id).is_some_and(|h| h == a)),
        }
    }

    /// Whether a version of `path` by `author` may be in the central
    /// host's head: one it may offer, the central host's own, as its
    /// merges and copies set aside are, or for a teammate's path one by
    /// any host ever its home, so a version sent before a move still
    /// counts.
    pub fn may_hold(&self, kind: &FolderKind, path: &str, author: Option<&str>) -> bool {
        let former_home = match (kind.writer)(path) {
            Writer::Home(id) => author.is_some_and(|a| self.ever.get(id).is_some_and(|e| e.contains(a))),
            _ => false,
        };
        author.is_some_and(|a| !a.is_empty() && a == self.central) || self.may_offer(kind, path, author) || former_home
    }

    /// Whether `path` of a folder of `kind` is in the folder of a teammate
    /// let go: it no longer syncs, and stays on each host as it is.
    pub fn let_go(&self, kind: &FolderKind, path: &str) -> bool {
        (kind.teammate_of)(path).is_some_and(|id| self.gone.contains(id))
    }

    /// Whether this host offers what it has of `path`: it is the path's
    /// writer now. A host that was a teammate's home before keeps back
    /// what it has, and takes the head's version.
    pub fn offers(&self, kind: &FolderKind, path: &str) -> bool {
        let me = Some(self.me.as_str()).filter(|m| !m.is_empty());
        match (kind.writer)(path) {
            Writer::Any => true,
            Writer::Central => me.is_some_and(|m| m == self.central),
            Writer::Home(id) => me.is_some_and(|m| self.home.get(id).is_some_and(|h| h == m)),
        }
    }
}

/// The wiki of X142.
pub const WIKI: FolderKind = FolderKind {
    name: "wiki",
    is_file: crate::team_memory::is_synced_wiki_path,
    is_known_file: crate::team_memory::is_synced_wiki_file,
    key_of: crate::team_memory::project_of,
    content_cap: WIKI_CAP,
    switch: Switch::TeamFiles,
    merges_lines: |path| path == "index.md",
    keeps_days: true,
    called: |_| "this wiki",
    shape: crate::synced_folder::PLAIN,
    writer: |_| Writer::Any,
    teammate_of: |_| None,
    gone_path: |_| None,
    expired: |_, _| false,
};

/// The team folder of a workspace (X127): its `TEAM.md` and each of its
/// teammates' folders, by the allow list of [`crate::team_folder`].
pub const TEAM: FolderKind = FolderKind {
    name: "team",
    is_file: crate::team_folder::is_team_path,
    is_known_file: crate::team_folder::is_known_team_file,
    key_of: crate::team_folder::teammate_of,
    content_cap: TEAM_CAP,
    switch: Switch::TeamSync,
    merges_lines: crate::team_folder::is_day_log,
    keeps_days: false,
    called: crate::team_folder::called,
    shape: crate::synced_folder::Shape { max_depth: 5, max_files: crate::synced_folder::MAX_FILES, aside_dir: crate::team_folder::aside_dir, folds_case: true },
    writer: crate::team_folder::writer,
    teammate_of: crate::team_folder::teammate_of,
    gone_path: crate::team_folder::gone_path,
    expired: crate::team_folder::expired,
};

/// The kinds of synced folder.
pub const KINDS: &[&FolderKind] = &[&WIKI, &TEAM];

/// The kind named `name`, if there is one.
pub fn kind(name: &str) -> Option<&'static FolderKind> {
    KINDS.iter().copied().find(|k| k.name == name)
}

/// The largest blob kept: a wiki page's cap.
pub const BLOB_CAP: u64 = 1024 * 1024;
/// The room past [`BLOB_CAP`] a page on disk may take for its marker lines
/// (X142 7a): what the head holds of it is still at most `BLOB_CAP`.
pub const MARK_ROOM: u64 = 64 * 1024;

/// The most a wiki's pages may hold together, and so the most one bundle
/// carries (Kevin a44 A3): above it the wiki is shown as over size.
pub const WIKI_CAP: u64 = 64 * 1024 * 1024;

/// The most a team folder's files may hold together (X127): as the wiki's.
pub const TEAM_CAP: u64 = WIKI_CAP;

/// The most a folder's store may hold for its live files, set-aside copies
/// included: twice [`WIKI_CAP`], so set-asides and history fit beside a
/// full wiki (Edgar a9: 100-200 MiB).
pub const LIVE_CAP: u64 = 128 * 1024 * 1024;

/// The most the stores of all synced folders on one host may hold
/// together: the central host refuses an offer past it.
pub const STORE_CAP: u64 = 1024 * 1024 * 1024;

/// How many nights' copies of the head a store keeps (9a may revisit it
/// against the 30 days a set-aside copy is kept).
pub const NIGHTS_KEPT: usize = 7;

/// A synced folder's store on this host, its lock held while it is open:
/// one writer or prune at a time.
pub struct Store {
    dir: PathBuf,
    kind: &'static FolderKind,
    workspace: String,
    /// When `head.json` was last written, and a head waiting for its second.
    saved_at: Option<u64>,
    pending: Option<Head>,
}

/// The most of `head.json` or a night's copy that is read.
const HEAD_CAP: u64 = 16 * 1024 * 1024;

/// `head.json`: the head with its clamped and replaced stamps as pairs, as
/// JSON keys are text.
#[derive(serde::Serialize, serde::Deserialize)]
struct HeadFile {
    files: Vec<(String, crate::synced_folder::Version)>,
    seen: Vec<moonlet_proto::types::Stamp>,
    taken_as: Vec<(moonlet_proto::types::Stamp, moonlet_proto::types::Stamp)>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    replaced: Vec<(moonlet_proto::types::Stamp, u64)>,
    #[serde(default, skip_serializing_if = "crate::synced_folder::Behind::is_empty")]
    behind: crate::synced_folder::Behind,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    projects: Option<std::collections::BTreeSet<String>>,
}

/// The bytes of the file at `path`, at most `cap` of them; none when it is
/// missing, a link, no regular file, or longer.
fn read_capped(path: &Path, cap: u64) -> Option<Vec<u8>> {
    use std::io::Read;
    use std::os::unix::fs::OpenOptionsExt;
    let f = std::fs::OpenOptions::new().read(true).custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK).open(path).ok()?;
    let meta = f.metadata().ok()?;
    if !meta.is_file() || meta.len() > cap {
        return None;
    }
    let mut bytes = Vec::with_capacity(meta.len() as usize);
    f.take(cap + 1).read_to_end(&mut bytes).ok()?;
    (bytes.len() as u64 <= cap).then_some(bytes)
}

fn parse_head(bytes: &[u8]) -> Option<Head> {
    let f: HeadFile = serde_json::from_slice(bytes).ok()?;
    Some(Head { files: f.files.into_iter().collect(), seen: f.seen.into_iter().collect(), taken_as: f.taken_as.into_iter().collect(), replaced: f.replaced.into_iter().collect(), behind: f.behind, projects: f.projects })
}

impl Store {
    /// The store of `kind` for `workspace` under `team` (the daemon's team
    /// folder). The workspace comes only from the daemon's list,
    /// `workspaces`; anything else is refused.
    pub fn open(team: &Path, kind: &str, workspace: &str, workspaces: &[String]) -> Result<Store> {
        let plain = !workspace.is_empty() && !workspace.starts_with('.') && !workspace.contains('/');
        let kind = self::kind(kind).filter(|_| plain && workspaces.iter().any(|w| w == workspace));
        let Some(kind) = kind else {
            bail!("no synced folder of that kind for that workspace");
        };
        let mut dir = team.to_path_buf();
        for part in [".store", kind.name, workspace] {
            dir.push(part);
            crate::paths::ensure_private_dir(&dir)?;
        }
        Ok(Store { dir, kind, workspace: workspace.into(), saved_at: None, pending: None })
    }

    fn blob_file(&self, blob: &Blob) -> PathBuf {
        let hex = hex(blob);
        self.dir.join("objects").join(&hex[..2]).join(hex)
    }

    /// The kind of folder this store keeps.
    pub fn kind(&self) -> &'static FolderKind {
        self.kind
    }

    /// The store's folder, `team/.store/<kind>/<workspace>`.
    pub fn dir(&self) -> &Path {
        &self.dir
    }

    /// The lock of every synced folder's store on this host, held while an
    /// offer is measured against [`STORE_CAP`] and taken in, so two
    /// folders' offers cannot pass it together.
    pub fn host_lock(&self) -> Result<FolderLock> {
        let root = self.dir.parent().and_then(Path::parent).expect("a store is .store/<kind>/<workspace>");
        lock_file(&root.join("lock"))
    }

    /// The bytes the blobs of every synced folder's store on this host
    /// hold: what [`STORE_CAP`] counts.
    pub fn host_bytes(&self) -> u64 {
        // `team/.store/<kind>/<workspace>/objects/<fan>/<blob>`, no link
        // followed.
        let dirs = |p: &Path| -> Vec<PathBuf> {
            std::fs::read_dir(p).into_iter().flatten().flatten().filter(|e| e.file_type().is_ok_and(|t| t.is_dir())).map(|e| e.path()).collect()
        };
        let root = self.dir.parent().and_then(Path::parent).expect("a store is .store/<kind>/<workspace>");
        let mut total = 0;
        for folder in dirs(root).iter().flat_map(|k| dirs(k)) {
            for fan in dirs(&folder.join("objects")) {
                for e in std::fs::read_dir(fan).into_iter().flatten().flatten() {
                    total += e.metadata().ok().filter(|m| m.is_file()).map_or(0, |m| m.len());
                }
            }
        }
        total
    }

    /// Keeps `bytes`, at most [`BLOB_CAP`], and gives its id. A blob no head
    /// names yet is kept by a sweep only when the caller lists it as in
    /// flight.
    pub fn put(&self, bytes: &[u8]) -> Result<Blob> {
        use sha2::{Digest, Sha256};
        if bytes.len() as u64 > BLOB_CAP {
            bail!("a file past the 1 MiB cap");
        }
        let blob = Blob(Sha256::digest(bytes).into());
        let file = self.blob_file(&blob);
        let _lock = self.lock()?;
        if self.get(&blob).is_some() {
            return Ok(blob);
        }
        let fan = file.parent().expect("a blob is in its fan-out folder");
        crate::paths::ensure_private_dir(fan.parent().expect("in objects"))?;
        crate::paths::ensure_private_dir(fan)?;
        crate::paths::write_whole(&file, bytes, 0o600)?;
        Ok(blob)
    }

    /// The bytes of `blob`; none when it is missing, too big, or not what
    /// its id says (a blob cut short by a crash counts as missing).
    pub fn get(&self, blob: &Blob) -> Option<Vec<u8>> {
        use sha2::{Digest, Sha256};
        let bytes = read_capped(&self.blob_file(blob), BLOB_CAP)?;
        (Sha256::digest(&bytes).as_slice() == blob.0).then_some(bytes)
    }
}

/// Whether `e`, an error of [`Store::load`], says the folder's head and
/// every night are lost, so it needs a resync; any other error (its lock
/// not taken) passes and is tried again.
pub fn needs_resync(e: &anyhow::Error) -> bool {
    e.downcast_ref::<NeedsResync>().is_some()
}

/// The error of a folder whose head and every night are lost.
#[derive(Debug)]
struct NeedsResync;

impl std::fmt::Display for NeedsResync {
    fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
        f.write_str("this synced folder's head cannot be read: it needs a resync")
    }
}

impl std::error::Error for NeedsResync {}

impl Store {
    /// The central host's record of what its own wiki holds (X142
    /// 6c-central), `own.json`: none, or one that does not read, is empty.
    pub fn load_own(&self) -> Head {
        read_capped(&self.dir.join("own.json"), HEAD_CAP).and_then(|b| parse_head(&b)).unwrap_or_default()
    }

    /// The wiki's `head.json` while it names the projects this host knew, as
    /// a member's record does.
    fn naming_projects(&self) -> Option<Head> {
        let head = read_capped(&self.dir.join("head.json"), HEAD_CAP).and_then(|b| parse_head(&b));
        head.filter(|h| self.kind.name == WIKI.name && h.projects.is_some())
    }

    /// This host's record of its wiki from its time as a member, while
    /// `head.json` still is that (X142): it names the projects this host
    /// knew, and no version as offered. Never a night's: that may be older
    /// than what the disk has.
    pub fn member_record(&self) -> Option<Head> {
        self.naming_projects().filter(|r| r.seen.is_empty())
    }

    /// Before this host loads the folder as the central host's: its record
    /// as a member, if it has one, becomes the record of its own wiki, so
    /// its first round tells what changed here from what changed elsewhere
    /// since (X142). Saved first, and done again when stopped between the
    /// two files. The head then names no projects, also one that took offers
    /// before: quiet for 30 days it would read as a member's record.
    pub fn start_as_central(&mut self) -> Result<()> {
        let Some(mut head) = self.naming_projects() else { return Ok(()) };
        if head.seen.is_empty() {
            // Else this host's own rounds kept it since, in step with the
            // head; but its last round as a member may have left pages
            // unwritten. Not those of a project it did not know then: its own
            // rounds may have written them since.
            let mut own = self.load_own();
            if head.files != own.files {
                own = head.clone();
            }
            let knew = |path: &str| (self.kind.key_of)(path).is_none_or(|p| head.projects.as_ref().is_some_and(|had| had.contains(p)));
            for (path, held) in head.behind.iter().filter(|(path, _)| knew(path)) {
                own.behind.entry(path.clone()).or_insert(held.clone());
            }
            self.save_own(&own)?;
        }
        (head.projects, head.behind) = Default::default();
        self.keep_head(&head)
    }

    /// Keeps `own` as the central host's record of its own wiki.
    pub fn save_own(&self, own: &Head) -> Result<()> {
        let _lock = self.lock()?;
        crate::paths::write_whole(&self.dir.join("own.json"), &head_bytes(own)?, 0o600)?;
        Ok(())
    }
}

impl Store {
    /// Writes `head` as `head.json` now, whole: what the central host
    /// answers a member with, or keeps in its own record, is on its disk
    /// first, so no member and no record is ever ahead of the head a
    /// restart reads. A head that cannot be written is an error; nothing
    /// waits to be written later.
    pub fn keep_head(&mut self, head: &Head) -> Result<()> {
        let _lock = self.lock()?;
        crate::paths::write_whole(&self.dir.join("head.json"), &head_bytes(head)?, 0o600)?;
        self.pending = None;
        Ok(())
    }

    /// Saves `head` as `head.json`, at most once a second: a save sooner
    /// waits for the next one or for [`Self::flush`]. A member's own
    /// record of what it took; the central host's head is written at once
    /// ([`Self::keep_head`]).
    pub fn save_head(&mut self, head: &Head, now_ms: u64) -> Result<()> {
        if self.saved_at.is_some_and(|at| now_ms < at.saturating_add(1000)) {
            self.pending = Some(head.clone());
            return Ok(());
        }
        self.write_head(head)?;
        self.saved_at = Some(now_ms);
        Ok(())
    }

    /// Writes a head that waits for its second, at `now_ms`: the next save
    /// waits a second from then.
    pub fn flush(&mut self, now_ms: u64) -> Result<()> {
        match self.pending.take() {
            Some(head) => {
                self.write_head(&head)?;
                self.saved_at = Some(now_ms);
                Ok(())
            }
            None => Ok(()),
        }
    }

    /// A head that cannot be written waits as the pending one, for the
    /// next flush to try again.
    fn write_head(&mut self, head: &Head) -> Result<()> {
        let written = (|| -> Result<()> {
            let _lock = self.lock()?;
            crate::paths::write_whole(&self.dir.join("head.json"), &head_bytes(head)?, 0o600)?;
            Ok(())
        })();
        self.pending = written.is_err().then(|| head.clone());
        written
    }

    /// Keeps `head` as the copy of night `day` (`2026-12-06`), and only the
    /// last [`NIGHTS_KEPT`] nights.
    pub fn save_night(&self, head: &Head, day: &str) -> Result<()> {
        if day.len() != 10 || !day.chars().all(|c| c.is_ascii_digit() || c == '-') {
            bail!("no day: {day}");
        }
        let _lock = self.lock()?;
        let nights = self.dir.join("nights");
        crate::paths::ensure_private_dir(&nights)?;
        crate::paths::write_whole(&nights.join(format!("{day}.json")), &head_bytes(head)?, 0o600)?;
        for old in self.nights().into_iter().skip(NIGHTS_KEPT) {
            let _ = std::fs::remove_file(old);
        }
        Ok(())
    }

    /// The nights kept, newest first.
    fn nights(&self) -> Vec<PathBuf> {
        let mut found: Vec<PathBuf> = std::fs::read_dir(self.dir.join("nights")).into_iter().flatten().flatten().map(|e| e.path()).filter(|p| p.extension().is_some_and(|x| x == "json")).collect();
        found.sort();
        found.reverse();
        found
    }

    /// Removes the files a crash left half written: `*.tmp` in the store,
    /// and the quarantines of offers never taken in.
    ///
    /// Every `*.tmp` goes, however new, and a write's own temporary file is
    /// named `*.tmp` too ([`crate::paths::write_whole`]). That is safe only
    /// because every write to the store holds the folder lock ([`Self::put`],
    /// `write_head`, [`Self::save_night`], [`Self::purge`] and a quarantine's
    /// [`Quarantine::hold`]) and this runs under it: keep both so.
    fn remove_tmp(&self) {
        let _ = std::fs::remove_dir_all(self.dir.join("quarantine"));
        let mut folders = vec![self.dir.clone(), self.dir.join("nights")];
        folders.extend(std::fs::read_dir(self.dir.join("objects")).into_iter().flatten().flatten().map(|e| e.path()));
        for folder in folders {
            for entry in std::fs::read_dir(&folder).into_iter().flatten().flatten() {
                let tmp = entry.path().extension().is_some_and(|x| x == "tmp");
                if tmp && entry.file_type().is_ok_and(|t| t.is_file() || t.is_symlink()) {
                    let _ = std::fs::remove_file(entry.path());
                }
            }
        }
    }

    /// The head this host kept, its stamps witnessed by `clock` so the next
    /// stamp comes after them. Files left half written by a crash are
    /// removed first, quarantines too. A head that cannot be read gives way
    /// to the newest night's; with none either, the folder needs a resync:
    /// it never starts again from nothing. A store never saved starts empty.
    /// The versions `purges` remove are dropped from whichever copy is read
    /// (Kevin a127, P1).
    pub fn load(&self, clock: &mut Log, now_ms: u64, purges: &Purges) -> Result<Head> {
        let lock = self.lock()?;
        self.remove_tmp();
        drop(lock);
        let file = self.dir.join("head.json");
        let nights = self.nights();
        let head = match read_capped(&file, HEAD_CAP).and_then(|b| parse_head(&b)) {
            Some(head) => head,
            None => match nights.iter().find_map(|n| read_capped(n, HEAD_CAP).and_then(|b| parse_head(&b))) {
                Some(head) => head,
                None if std::fs::symlink_metadata(&file).is_err() && nights.is_empty() => Head::default(),
                None => return Err(NeedsResync.into()),
            },
        };
        // Whichever copy it is, a purge recorded since it was written
        // removes its versions: a night never brings a purged page back.
        let mut head = head;
        self.unpurged(&mut head, purges);
        // The files' stamps only: `seen` holds the stamps clamped, which
        // must never move the clock.
        for v in head.files.values() {
            clock.witness(now_ms, &v.stamp);
        }
        Ok(head)
    }
}

impl Store {
    /// Applies `purges` to this host's copies of the folder: drops the
    /// versions they remove from `head`, writes it, and writes every night
    /// again without them, then sweeps, so their blobs leave the store at
    /// once (`in_flight` as for [`Self::sweep`]).
    pub fn purge(&mut self, head: &mut Head, purges: &Purges, in_flight: &std::collections::BTreeSet<Blob>) -> Result<()> {
        {
            let _lock = self.lock()?;
            self.unpurged(head, purges);
            self.pending = None;
            crate::paths::write_whole(&self.dir.join("head.json"), &head_bytes(head)?, 0o600)?;
            for night in self.nights() {
                // A night that does not read is never loaded either.
                let Some(mut kept) = read_capped(&night, HEAD_CAP).and_then(|b| parse_head(&b)) else { continue };
                if self.unpurged(&mut kept, purges) {
                    crate::paths::write_whole(&night, &head_bytes(&kept)?, 0o600)?;
                }
            }
        }
        self.sweep(head, in_flight)?;
        Ok(())
    }

    /// Drops from `head` the versions `purges` remove; whether any was.
    fn unpurged(&self, head: &mut Head, purges: &Purges) -> bool {
        let before = head.files.len();
        head.files.retain(|path, v| purges.covering(self.kind.name, &self.workspace, path, v).is_none());
        for (path, held) in head.behind.iter_mut() {
            if held.as_ref().is_some_and(|v| purges.covering(self.kind.name, &self.workspace, path, v).is_some()) {
                *held = None;
            }
        }
        let files = &head.files;
        head.behind.retain(|path, held| held.is_some() || files.contains_key(path));
        head.files.len() != before
    }
}

fn head_bytes(head: &Head) -> Result<Vec<u8>> {
    let file = HeadFile {
        files: head.files.clone().into_iter().collect(),
        seen: head.seen.iter().cloned().collect(),
        taken_as: head.taken_as.clone().into_iter().collect(),
        replaced: head.replaced.clone().into_iter().collect(),
        behind: head.behind.clone(),
        projects: head.projects.clone(),
    };
    Ok(serde_json::to_vec(&file)?)
}

/// A synced folder's lock, held by a writer or a sweep while it works.
pub struct FolderLock(std::fs::File);

impl Store {
    /// Waits for the folder's lock.
    pub fn lock(&self) -> Result<FolderLock> {
        lock_file(&self.dir.join("lock"))
    }

    /// Removes every blob that neither `head`, a night's copy, nor a
    /// transfer under way (`in_flight`) names; gives how many. It holds the
    /// folder lock, as every write does: a put's temporary file in its fan
    /// folder (`objects/ab/`) is never there while a sweep looks.
    pub fn sweep(&self, head: &Head, in_flight: &std::collections::BTreeSet<Blob>) -> Result<usize> {
        let _lock = self.lock()?;
        let nights = self.nights().iter().filter_map(|n| read_capped(n, HEAD_CAP).and_then(|b| parse_head(&b))).collect::<Vec<_>>();
        let named = |h: &Head| h.files.values().filter_map(|v| v.blob).collect::<Vec<_>>();
        let keep: std::collections::BTreeSet<PathBuf> =
            std::iter::once(head).chain(&nights).flat_map(named).chain(in_flight.iter().copied()).map(|b| self.blob_file(&b)).collect();
        let mut removed = 0;
        for fan in std::fs::read_dir(self.dir.join("objects")).into_iter().flatten().flatten() {
            for entry in std::fs::read_dir(fan.path()).into_iter().flatten().flatten() {
                let file = entry.file_type().is_ok_and(|t| t.is_file() || t.is_symlink());
                if file && !keep.contains(&entry.path()) && std::fs::remove_file(entry.path()).is_ok() {
                    removed += 1;
                }
            }
        }
        Ok(removed)
    }
}

/// The blobs of one offer, held beside the store (on the same disk) until
/// the offer is taken: [`Quarantine::take_in`] moves each into the store by
/// a rename; dropped, it leaves nothing.
pub struct Quarantine<'a> {
    store: &'a Store,
    dir: PathBuf,
    held: Vec<Blob>,
    /// The folder's lock, held until the offer is taken in or dropped: no
    /// sweep or load works on the folder meanwhile.
    _lock: FolderLock,
}

impl Store {
    /// A new quarantine for one offer.
    pub fn quarantine(&self) -> Result<Quarantine<'_>> {
        let lock = self.lock()?;
        let root = self.dir.join("quarantine");
        crate::paths::ensure_private_dir(&root)?;
        let dir = root.join(uuid::Uuid::new_v4().simple().to_string());
        crate::paths::ensure_private_dir(&dir)?;
        Ok(Quarantine { store: self, dir, held: Vec::new(), _lock: lock })
    }

    /// How many bytes `blob` holds; none when it is not kept.
    pub fn len(&self, blob: &Blob) -> Option<u64> {
        std::fs::symlink_metadata(self.blob_file(blob)).ok().filter(|m| m.is_file()).map(|m| m.len())
    }
}

impl Quarantine<'_> {
    /// Holds `bytes`, which must be `blob` and at most [`BLOB_CAP`].
    pub fn hold(&mut self, blob: &Blob, bytes: &[u8]) -> Result<()> {
        use sha2::{Digest, Sha256};
        if bytes.len() as u64 > BLOB_CAP || Sha256::digest(bytes).as_slice() != blob.0 {
            bail!("not the blob it is held as");
        }
        let file = self.dir.join(hex(blob));
        crate::paths::write_whole(&file, bytes, 0o600)?;
        self.held.push(*blob);
        Ok(())
    }

    /// Moves every blob held into the store.
    pub fn take_in(self) -> Result<()> {
        for blob in &self.held {
            let file = self.store.blob_file(blob);
            let fan = file.parent().expect("a blob is in its fan-out folder");
            crate::paths::ensure_private_dir(fan.parent().expect("in objects"))?;
            crate::paths::ensure_private_dir(fan)?;
            std::fs::rename(self.dir.join(hex(blob)), &file)?;
            // Flushed before the head that names it is written.
            crate::paths::sync_dir(&file)?;
        }
        Ok(())
    }
}

impl Drop for Quarantine<'_> {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

fn hex(blob: &Blob) -> String {
    blob.0.iter().map(|b| format!("{b:02x}")).collect()
}

/// Waits for the lock of `file`, made 0600 if missing, never through a
/// link.
fn lock_file(file: &Path) -> Result<FolderLock> {
    use std::os::unix::fs::OpenOptionsExt;
    use std::os::unix::io::AsRawFd;
    let f = std::fs::OpenOptions::new().read(true).write(true).create(true).mode(0o600).custom_flags(libc::O_NOFOLLOW | libc::O_CLOEXEC).open(file)?;
    if unsafe { libc::flock(f.as_raw_fd(), libc::LOCK_EX) } != 0 {
        return Err(std::io::Error::last_os_error().into());
    }
    Ok(FolderLock(f))
}

impl Drop for FolderLock {
    fn drop(&mut self) {
        use std::os::unix::io::AsRawFd;
        unsafe { libc::flock(self.0.as_raw_fd(), libc::LOCK_UN) };
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::unix::fs::PermissionsExt;

    fn ws() -> Vec<String> {
        vec!["ws-1".into()]
    }

    fn mode(p: &Path) -> u32 {
        std::fs::symlink_metadata(p).unwrap().permissions().mode() & 0o777
    }

    /// SHA-256 of `abc`, from FIPS 180-2's worked example.
    const ABC: &str = "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad";

    #[test]
    fn a_store_lives_in_the_team_folders_dot_store_outside_every_teammate_and_the_wiki() {
        let team = tempfile::tempdir().unwrap();
        let store = Store::open(team.path(), "wiki", "ws-1", &ws()).unwrap();
        assert_eq!(store.dir(), team.path().join(".store/wiki/ws-1"));
        // A teammate's folder is `team/<12 hex>` and the wiki
        // `team/.shared/<ws>/wiki`: neither holds `team/.store`.
        assert!(!store.dir().starts_with(team.path().join(".shared")));
        for d in [team.path().join(".store"), team.path().join(".store/wiki"), store.dir().to_path_buf()] {
            assert_eq!(mode(&d), 0o700, "{}", d.display());
        }
    }

    #[test]
    fn a_store_is_opened_only_for_a_known_kind_and_one_of_the_daemons_workspaces() {
        let team = tempfile::tempdir().unwrap();
        // Even when the list holds them, a name that is no plain folder name.
        for w in ["../ws-1", "", ".", "a/b"] {
            assert!(Store::open(team.path(), "wiki", w, &[w.to_string()]).is_err(), "{w:?}");
        }
        assert!(Store::open(team.path(), "wiki", "ws-2", &ws()).is_err());
        assert!(Store::open(team.path(), "notes", "ws-1", &ws()).is_err());
        assert!(!team.path().join(".store/notes").exists());
    }

    #[test]
    fn a_blob_is_kept_by_its_sha_in_a_fanned_out_file_of_mode_0600() {
        let team = tempfile::tempdir().unwrap();
        let store = Store::open(team.path(), "wiki", "ws-1", &ws()).unwrap();
        let id = store.put(b"abc").unwrap();
        let file = store.dir().join("objects/ba").join(ABC);
        assert_eq!(std::fs::read(&file).unwrap(), b"abc");
        assert_eq!(mode(&file), 0o600);
        assert_eq!(mode(file.parent().unwrap()), 0o700);
        assert_eq!(store.get(&id), Some(b"abc".to_vec()));
        assert_eq!(store.put(b"abc").unwrap(), id, "kept once");
    }

    #[test]
    fn a_blob_whose_bytes_are_not_its_id_or_past_the_cap_is_missing() {
        let team = tempfile::tempdir().unwrap();
        let store = Store::open(team.path(), "wiki", "ws-1", &ws()).unwrap();
        let id = store.put(b"abc").unwrap();
        std::fs::write(store.dir().join("objects/ba").join(ABC), b"ab").unwrap();
        assert_eq!(store.get(&id), None, "cut short by a crash");
        assert!(store.put(&vec![b'x'; 1_048_577]).is_err(), "1 MiB and a byte");
        assert_eq!(store.get(&id), None);
        assert_eq!(store.put(b"abc").unwrap(), id, "written again whole");
        assert_eq!(store.get(&id), Some(b"abc".to_vec()));
    }

    #[test]
    fn a_link_in_place_of_a_blob_is_missing() {
        let team = tempfile::tempdir().unwrap();
        let store = Store::open(team.path(), "wiki", "ws-1", &ws()).unwrap();
        let elsewhere = team.path().join("elsewhere");
        std::fs::write(&elsewhere, b"abc").unwrap();
        std::fs::create_dir_all(store.dir().join("objects/ba")).unwrap();
        std::os::unix::fs::symlink(&elsewhere, store.dir().join("objects/ba").join(ABC)).unwrap();
        let id = Blob(std::array::from_fn(|i| u8::from_str_radix(&ABC[2 * i..2 * i + 2], 16).unwrap()));
        assert_eq!(store.get(&id), None);
    }

    use crate::synced_folder::{Purge, Version};
    use moonlet_proto::types::Stamp;

    const T0: u64 = 1_794_823_200_000;

    fn stamp(ms: u64, n: u32, member: &str) -> Stamp {
        Stamp { ms, n, member: member.into() }
    }

    fn a_head(store: &Store, text: &[u8], ms: u64) -> Head {
        let blob = store.put(text).unwrap();
        let mut head = Head::default();
        head.files.insert("team/a.md".into(), Version { stamp: stamp(ms, 0, "lap.aaaaaa"), blob: Some(blob), base: None, of: None });
        head.seen.insert(stamp(ms, 0, "lap.aaaaaa"));
        head.taken_as.insert(stamp(ms + 600_000, 0, "lap.aaaaaa"), stamp(ms, 0, "lap.aaaaaa"));
        head
    }

    fn open(team: &Path) -> Store {
        Store::open(team, "wiki", "ws-1", &ws()).unwrap()
    }

    #[test]
    fn a_head_saved_is_loaded_back_and_its_stamps_move_the_clock() {
        let team = tempfile::tempdir().unwrap();
        let mut store = open(team.path());
        let mut head = a_head(&store, b"v1", T0 + 60_000);
        // A stamp clamped an hour ahead, kept as offered: never witnessed.
        head.seen.insert(stamp(T0 + 3_600_000, 0, "lap.aaaaaa"));
        store.save_head(&head, T0).unwrap();
        assert_eq!(mode(&store.dir().join("head.json")), 0o600);
        let mut clock = Log::new("mini.bbbbbb");
        assert_eq!(open(team.path()).load(&mut clock, T0, &Purges::default()).unwrap(), head);
        assert_eq!(clock.stamp_now(T0), stamp(T0 + 60_000, 1, "mini.bbbbbb"));
    }

    /// A `head.json` from before the head kept what it replaced (X142).
    #[test]
    fn a_head_from_before_replaced_versions_were_kept_is_read() {
        let team = tempfile::tempdir().unwrap();
        let store = open(team.path());
        let old = r#"{"files":[["team/a.md",{"stamp":{"ms":1794823200000,"n":0,"member":"lap.aaaaaa"},"blob":null,"base":null}]],"seen":[],"taken_as":[]}"#;
        std::fs::write(store.dir().join("head.json"), old).unwrap();
        let head = store.load(&mut Log::new("mini.bbbbbb"), T0, &Purges::default()).unwrap();
        assert_eq!(head.files.keys().collect::<Vec<_>>(), ["team/a.md"]);
    }

    #[test]
    fn a_head_is_written_at_most_once_a_second() {
        let team = tempfile::tempdir().unwrap();
        let mut store = open(team.path());
        let (first, second) = (a_head(&store, b"v1", T0), a_head(&store, b"v2", T0));
        let load = || open(team.path()).load(&mut Log::new("mini.bbbbbb"), T0, &Purges::default()).unwrap();
        store.save_head(&first, T0).unwrap();
        store.save_head(&second, T0 + 999).unwrap();
        assert_eq!(load(), first);
        store.flush(T0 + 1_500).unwrap();
        assert_eq!(load(), second);
        store.save_head(&first, T0 + 1_999).unwrap();
        assert_eq!(load(), second, "half a second after the flush wrote");
        store.save_head(&first, T0 + 2_500).unwrap();
        assert_eq!(load(), first, "a second after the last write");
    }

    /// A head whose write fails waits for the next flush, as one saved
    /// within its second does: the failure is not the last word (#832).
    #[test]
    fn a_head_that_cannot_be_written_is_written_by_the_next_flush() {
        let team = tempfile::tempdir().unwrap();
        let mut store = open(team.path());
        let head = a_head(&store, b"v1", T0);
        let load = || open(team.path()).load(&mut Log::new("mini.bbbbbb"), T0, &Purges::default()).unwrap();
        // A folder where the head's file goes: its write fails.
        std::fs::create_dir_all(store.dir().join("head.json/x")).unwrap();
        assert!(store.save_head(&head, T0).is_err());
        std::fs::remove_dir_all(store.dir().join("head.json")).unwrap();
        store.flush(T0 + 1).unwrap();
        assert_eq!(load(), head);
    }

    /// A crash after a blob is in place but before the head names it: the
    /// last head is loaded, and the half-written head left by the crash is
    /// removed.
    #[test]
    fn a_crash_between_a_blobs_rename_and_the_head_leaves_the_last_head() {
        let team = tempfile::tempdir().unwrap();
        let mut store = open(team.path());
        let head = a_head(&store, b"v1", T0);
        store.save_head(&head, T0).unwrap();
        store.put(b"v2").unwrap();
        std::fs::write(store.dir().join("head.tmp"), b"{\"files\": [[\"team/a").unwrap();
        std::fs::create_dir_all(store.dir().join("objects/ba")).unwrap();
        std::fs::write(store.dir().join("objects/ba/cut.tmp"), b"ab").unwrap();
        assert_eq!(open(team.path()).load(&mut Log::new("mini.bbbbbb"), T0, &Purges::default()).unwrap(), head);
        assert!(!store.dir().join("head.tmp").exists());
        assert!(!store.dir().join("objects/ba/cut.tmp").exists());
    }

    #[test]
    fn a_head_that_cannot_be_read_gives_way_to_the_newest_night_and_never_to_nothing() {
        let team = tempfile::tempdir().unwrap();
        let mut store = open(team.path());
        let (older, newer) = (a_head(&store, b"v1", T0), a_head(&store, b"v2", T0 + 1));
        store.save_night(&older, "2026-12-05").unwrap();
        store.save_night(&newer, "2026-12-06").unwrap();
        store.save_head(&a_head(&store, b"v3", T0 + 2), T0).unwrap();
        std::fs::write(store.dir().join("head.json"), b"not json").unwrap();
        let load = || open(team.path()).load(&mut Log::new("mini.bbbbbb"), T0, &Purges::default());
        assert_eq!(load().unwrap(), newer);
        for night in ["2026-12-05", "2026-12-06"] {
            std::fs::write(store.dir().join("nights").join(format!("{night}.json")), b"").unwrap();
        }
        assert!(load().is_err_and(|e| needs_resync(&e)), "needs a resync");
        // A store whose lock cannot be taken is not lost: it is tried
        // again, never taken over by the central host's tree (#832).
        std::fs::write(store.dir().join("head.json"), head_bytes(&newer).unwrap()).unwrap();
        let _ = std::fs::remove_file(store.dir().join("lock"));
        std::fs::create_dir_all(store.dir().join("lock/x")).unwrap();
        assert!(load().is_err_and(|e| !needs_resync(&e)));
        let fresh = tempfile::tempdir().unwrap();
        assert_eq!(open(fresh.path()).load(&mut Log::new("mini.bbbbbb"), T0, &Purges::default()).unwrap(), Head::default());
    }

    #[test]
    fn a_sweep_keeps_the_blobs_the_head_a_night_or_a_transfer_names() {
        let team = tempfile::tempdir().unwrap();
        let store = open(team.path());
        let head = a_head(&store, b"in the head", T0);
        store.save_night(&a_head(&store, b"in a night", T0), "2026-12-05").unwrap();
        let coming = store.put(b"coming").unwrap();
        let orphan = store.put(b"left by a crash").unwrap();
        assert_eq!(store.sweep(&head, &[coming].into()).unwrap(), 1);
        assert_eq!(store.get(&orphan), None);
        for kept in [&b"in the head"[..], b"in a night", b"coming"] {
            use sha2::Digest;
            assert!(store.get(&Blob(sha2::Sha256::digest(kept).into())).is_some(), "{kept:?}");
        }
    }

    /// One writer or sweep at a time: a blob put while another holds the
    /// folder's lock waits for it.
    #[test]
    fn a_write_waits_for_the_folders_lock() {
        let team = tempfile::tempdir().unwrap();
        let store = open(team.path());
        let held = store.lock().unwrap();
        let dir = team.path().to_path_buf();
        let writer = std::thread::spawn(move || open(&dir).put(b"abc").unwrap());
        std::thread::sleep(std::time::Duration::from_millis(300));
        assert!(!store.dir().join("objects/ba").join(ABC).exists());
        drop(held);
        let id = writer.join().unwrap();
        assert_eq!(store.get(&id), Some(b"abc".to_vec()));
    }

    #[test]
    fn a_hosts_store_size_counts_the_blobs_of_every_folder() {
        let team = tempfile::tempdir().unwrap();
        let both = vec!["ws-1".to_string(), "ws-2".to_string()];
        let one = Store::open(team.path(), "wiki", "ws-1", &both).unwrap();
        let mut two = Store::open(team.path(), "wiki", "ws-2", &both).unwrap();
        one.put(b"abc").unwrap();
        two.put(&[7u8; 1000]).unwrap();
        two.save_head(&Head::default(), 0).unwrap();
        assert_eq!(one.host_bytes(), 1003);
        assert_eq!(two.host_bytes(), 1003);
    }

    /// Eight nights saved: the oldest goes, seven are kept.
    #[test]
    fn a_store_keeps_its_last_seven_nights() {
        let team = tempfile::tempdir().unwrap();
        let store = Store::open(team.path(), "wiki", "ws-1", &ws()).unwrap();
        for d in 1..=8 {
            store.save_night(&Head::default(), &format!("2026-12-0{d}")).unwrap();
        }
        let mut kept: Vec<String> = std::fs::read_dir(store.dir().join("nights")).unwrap().flatten().map(|e| e.file_name().into_string().unwrap()).collect();
        kept.sort();
        assert_eq!(kept, ["2026-12-02.json", "2026-12-03.json", "2026-12-04.json", "2026-12-05.json", "2026-12-06.json", "2026-12-07.json", "2026-12-08.json"]);
    }

    /// Kevin a127, P1: a purge reaches the nights too. A head that cannot
    /// be read gives way to a night, which then holds no purged page, and
    /// the page's blob has left the store.
    #[test]
    fn a_purged_page_comes_back_from_no_night_and_its_blob_leaves_at_once() {
        let team = tempfile::tempdir().unwrap();
        let mut store = open(team.path());
        let mut head = a_head(&store, b"secret plan", T0);
        let blob = head.files["team/a.md"].blob.unwrap();
        store.save_head(&head, T0).unwrap();
        store.save_night(&head, "2026-12-05").unwrap();
        store.save_night(&head, "2026-12-06").unwrap();
        let purge = Purge::new("wiki", "ws-1", "team/a.md", stamp(T0, 0, "lap.aaaaaa"));
        store.purge(&mut head, &Purges::new([purge.clone()]), &Default::default()).unwrap();
        assert!(head.files.is_empty());
        std::fs::write(store.dir().join("head.json"), b"{").unwrap();
        let loaded = open(team.path()).load(&mut Log::new("mini.bbbbbb"), T0, &Purges::new([purge.clone()])).unwrap();
        assert!(loaded.files.is_empty(), "{loaded:?}");
        for night in ["2026-12-05", "2026-12-06"] {
            let text = std::fs::read_to_string(store.dir().join(format!("nights/{night}.json"))).unwrap();
            assert!(!text.contains("team/a.md"), "{night}: {text}");
        }
        assert_eq!(store.get(&blob), None);
    }

    /// A purge this host never applied (it was off) still keeps a night
    /// from bringing the page back when the head cannot be read.
    #[test]
    fn a_head_loaded_from_a_night_drops_what_a_purge_removed() {
        let team = tempfile::tempdir().unwrap();
        let mut store = open(team.path());
        let head = a_head(&store, b"secret plan", T0);
        store.save_head(&head, T0).unwrap();
        store.save_night(&head, "2026-12-05").unwrap();
        std::fs::write(store.dir().join("head.json"), b"{").unwrap();
        let purge = Purge::new("wiki", "ws-1", "team/a.md", stamp(T0, 0, "lap.aaaaaa"));
        let loaded = open(team.path()).load(&mut Log::new("mini.bbbbbb"), T0, &Purges::new([purge])).unwrap();
        assert!(loaded.files.is_empty(), "{loaded:?}");
    }

    /// A daemon loading the folder while an offer is held waits for it: the
    /// quarantine is a crash's to clear, not a live offer's.
    #[test]
    fn a_load_waits_for_an_offer_held_in_quarantine() {
        let team = tempfile::tempdir().unwrap();
        let store = open(team.path());
        let bytes: Vec<u8> = (0..64).step_by(2).map(|i| u8::from_str_radix(&ABC[i..i + 2], 16).unwrap()).collect();
        let blob = Blob(bytes.try_into().unwrap());
        let mut q = store.quarantine().unwrap();
        q.hold(&blob, b"abc").unwrap();
        std::thread::scope(|s| {
            let loading = s.spawn(|| open(team.path()).load(&mut Log::new("mini.bbbbbb"), T0, &Purges::default()).unwrap());
            std::thread::sleep(std::time::Duration::from_millis(300));
            q.take_in().unwrap();
            loading.join().unwrap();
        });
        assert_eq!(store.get(&blob), Some(b"abc".to_vec()));
    }

    #[test]
    fn a_kind_is_found_by_its_exact_name() {
        assert_eq!(kind("wiki").map(|k| k.name), Some("wiki"));
        assert_eq!(kind("team").map(|k| k.name), Some("team"));
        for name in ["", "Wiki", "wiki ", "wiki/", "Team", "teams"] {
            assert!(kind(name).is_none(), "{name:?}");
        }
    }

    #[test]
    fn the_wiki_merges_the_lines_of_its_root_index_only() {
        for (path, merges) in [("index.md", true), ("team/index.md", false), ("INDEX.md", false), ("team/a.md", false), ("projects/shop/index.md", false), ("", false)] {
            assert_eq!((WIKI.merges_lines)(path), merges, "{path:?}");
        }
    }

    #[test]
    fn the_wiki_carries_pages_and_set_aside_copies_and_no_other_file() {
        let aside = "conflicts/0123456789abcdef.md";
        let shop = vec!["shop".to_string()];
        // (path, carried whatever the projects, carried when `shop` is known, carried when no project is)
        for (path, any, with_shop, with_none) in [
            ("index.md", true, true, true),
            ("team/a.md", true, true, true),
            ("projects/shop/a.md", true, true, false),
            (aside, true, true, true),
            ("team/.hidden.md", false, false, false),
            (".git/config", false, false, false),
            ("team/a/b.md", false, false, false),
            ("team/a.txt", false, false, false),
            ("conflicts/short.md", false, false, false),
            ("", false, false, false),
        ] {
            assert_eq!((WIKI.is_file)(path), any, "is_file {path:?}");
            assert_eq!((WIKI.is_known_file)(path, &shop), with_shop, "is_known_file with shop {path:?}");
            assert_eq!((WIKI.is_known_file)(path, &[]), with_none, "is_known_file with none {path:?}");
        }
    }

    #[test]
    fn the_wiki_keeps_days_and_is_called_this_wiki() {
        assert!(WIKI.keeps_days);
        assert_eq!((WIKI.called)("index.md"), "this wiki");
    }

    /// X142: only the wiki starts from the record as a member. A team
    /// folder's own record stays as it is: a missing file there still
    /// counts as deleted when the whole folder is gone.
    #[test]
    fn a_team_folder_does_not_start_from_the_record_as_a_member() {
        let team = tempfile::tempdir().unwrap();
        let record = Head { files: crate::synced_folder::Manifest::from([("TEAM.md".to_string(), Version { stamp: Stamp { ms: 1, n: 0, member: "mini".into() }, blob: Some(Blob([7; 32])), base: None, of: None })]), projects: Some(Default::default()), ..Head::default() };
        for (kind, starts) in [("wiki", true), ("team", false)] {
            let mut store = Store::open(team.path(), kind, "ws-1", &["ws-1".to_string()]).unwrap();
            store.keep_head(&record).unwrap();
            store.start_as_central().unwrap();
            assert_eq!(store.load_own().files == record.files, starts, "{kind}");
        }
    }
}
