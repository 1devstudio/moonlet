//! Where a synced folder's files are on one host (X142), and how the sync
//! reads and writes them there: each kind of folder has its own place and
//! its own rules on disk, while the sync itself is the same for all.

use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;

use anyhow::{Context, Result};

use crate::team_memory::{HeldDays, PageStat};

/// A folder past a cap on all of it, so none of it syncs.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PastCap {
    /// More than 64 MiB together.
    Content,
    /// More entries than a folder holds.
    Files,
}

impl std::fmt::Display for PastCap {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            PastCap::Content => f.write_str("the wiki is past 64 MiB"),
            PastCap::Files => f.write_str("the wiki holds more than 5000 entries"),
        }
    }
}

impl std::error::Error for PastCap {}

/// What a read of a folder's files found.
#[derive(Debug, Default)]
pub struct Files {
    /// Each file's stat and its bytes, none for one not read again.
    pub read: BTreeMap<String, (PageStat, Option<Vec<u8>>)>,
    /// The files past the size one may sync at, whose bytes are not given.
    pub over: BTreeSet<String>,
}

/// A synced folder's files on this host, by their path in the folder.
/// Every read and write goes through no link, and only to a file the
/// folder's kind carries.
pub trait FolderDisk {
    /// What this host knows that names the folder's files: for the wiki,
    /// its projects. The kind's [`is_known_file`] is asked with them.
    ///
    /// [`is_known_file`]: crate::synced_store::FolderKind::is_known_file
    fn keys(&self) -> &[String];

    /// Whether this host reads and writes file `path` of the folder: one
    /// the kind carries, named by what this host knows. One it does not is
    /// left as it is on its disk, and offered as the host last held it.
    fn knows(&self, path: &str) -> bool;

    /// Whether this host keeps file `path` to itself for good, not only
    /// until it knows it: nothing is held for it beside its disk.
    fn kept_back(&self, _path: &str) -> bool {
        false
    }

    /// Keeps `bytes`, what this host's disk has of file `path` and may not
    /// offer, aside where no sync reaches, before the head's version is
    /// written over it (X127).
    fn keep_unsent(&self, _path: &str, _bytes: &[u8]) -> Result<()> {
        anyhow::bail!("this folder keeps no text it may not offer")
    }

    /// Every file of the folder, its stat and its bytes. A file `same` says
    /// is unchanged since its stat is not read (its bytes are none). A file
    /// past a file's size with its marker lines, or whose bytes `fits` says
    /// are too long, is listed as over and counts toward no cap. Refused
    /// whole, naming no file, when the rest are past the folder's caps.
    fn files(&self, same: &dyn Fn(&str, PageStat) -> bool, fits: &dyn Fn(&str, &[u8]) -> bool) -> Result<Files>;

    /// The size of file `path` on disk; none when it is no file.
    fn len(&self, path: &str) -> Option<u64>;

    /// The bytes of file `path`, its marker lines included; none when it is
    /// missing, no file or longer than a file may be.
    fn bytes(&self, path: &str) -> Option<Vec<u8>>;

    /// Writes file `path` as `bytes`, making its folders.
    fn put(&self, path: &str, bytes: &[u8]) -> Result<()>;

    /// Makes the folders the kind needs on this host before a round writes
    /// what it took: for the wiki, its own folders, so a host where no
    /// teammate has worked has its wiki too. A file where one belongs is
    /// an error, never replaced.
    fn make_folders(&self) -> Result<()> {
        Ok(())
    }

    /// Removes file `path` when it is a file.
    fn remove(&self, path: &str) -> Result<()>;

    /// Every file of a synced file's shape, whatever this host knows: what
    /// a purge may reach (X142 10d). No file is read.
    fn by_shape(&self) -> Result<Vec<String>>;

    /// When file `path` last changed, in ms; none when it is no file.
    fn changed_ms(&self, path: &str) -> Option<u64>;

    /// The days' copies of the folder held while a purge takes files out
    /// of them (X142 12); none while a copy is under way. Asked only of a
    /// kind that [keeps days](crate::synced_store::FolderKind::keeps_days).
    fn hold_days(&self) -> Result<Option<HeldDays>>;

    /// What this host keeps beside the files no longer lists `gone`,
    /// removed by a purge: for the wiki, its index.
    fn forget(&self, gone: &[String]) -> Result<()>;
}

/// The wiki of a workspace on this host (X142): its pages in `shared`
/// (the folder the workspace's teammates share, holding `wiki/`), named by
/// the projects this host knows, and where this host keeps its index, if
/// anywhere.
pub struct WikiDisk<'a> {
    pub shared: &'a Path,
    pub projects: &'a [String],
    /// The index's folder and file name.
    pub index: Option<(&'a Path, &'a str)>,
}

impl FolderDisk for WikiDisk<'_> {
    fn keys(&self) -> &[String] {
        self.projects
    }

    fn knows(&self, path: &str) -> bool {
        crate::team_memory::is_synced_wiki_file(path, self.projects)
    }

    fn files(&self, same: &dyn Fn(&str, PageStat) -> bool, fits: &dyn Fn(&str, &[u8]) -> bool) -> Result<Files> {
        crate::team_memory::wiki_files(self.shared, self.projects, same, fits)
    }

    fn len(&self, path: &str) -> Option<u64> {
        crate::team_memory::wiki_len(self.shared, path)
    }

    fn bytes(&self, path: &str) -> Option<Vec<u8>> {
        crate::team_memory::wiki_bytes(self.shared, path, self.projects)
    }

    fn put(&self, path: &str, bytes: &[u8]) -> Result<()> {
        crate::team_memory::wiki_put(self.shared, path, bytes, self.projects)
    }

    fn make_folders(&self) -> Result<()> {
        crate::team_memory::ensure_wiki_folders(self.shared).with_context(|| format!("the wiki's folders in {}", self.shared.display()))
    }

    fn remove(&self, path: &str) -> Result<()> {
        crate::team_memory::wiki_remove(self.shared, path)
    }

    fn by_shape(&self) -> Result<Vec<String>> {
        crate::team_memory::wiki_files_by_shape(self.shared)
    }

    fn changed_ms(&self, path: &str) -> Option<u64> {
        crate::team_memory::wiki_changed_ms(self.shared, path)
    }

    fn hold_days(&self) -> Result<Option<HeldDays>> {
        crate::team_memory::hold_days(self.shared)
    }

    fn forget(&self, gone: &[String]) -> Result<()> {
        let Some((dir, name)) = self.index else { return Ok(()) };
        let mut index = crate::team_memory::WikiIndex::load(dir, name);
        let mut forgot = false;
        for path in gone {
            forgot |= index.forget(path);
        }
        if forgot { index.save(dir, name) } else { Ok(()) }
    }
}
