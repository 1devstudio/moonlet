//! Where a synced folder's versions are kept on each host (X142 stack B):
//! `team/.store/<kind>/<workspace>/`, outside every teammate's folder and
//! outside the wiki, so no chat reaches it. Blobs live in `objects/ab/<sha>`
//! by their SHA-256; the head in `head.json`, with a copy each night in
//! `nights/`. Folders are 0700 and files 0600; every file is written whole
//! ([`crate::paths::write_whole`]): a blob before the head that names it.

use std::path::{Path, PathBuf};

use anyhow::{Result, bail};

use crate::synced_folder::Blob;

/// The kinds of synced folder.
pub const KINDS: &[&str] = &["wiki"];

/// The largest blob kept: a wiki page's cap.
pub const BLOB_CAP: u64 = 1024 * 1024;

/// A synced folder's store on this host, its lock held while it is open:
/// one writer or prune at a time.
pub struct Store {
    dir: PathBuf,
}

impl Store {
    /// The store of `kind` for `workspace` under `team` (the daemon's team
    /// folder). The workspace comes only from the daemon's list,
    /// `workspaces`; anything else is refused.
    pub fn open(team: &Path, kind: &str, workspace: &str, workspaces: &[String]) -> Result<Store> {
        let plain = !workspace.is_empty() && !workspace.starts_with('.') && !workspace.contains('/');
        if !KINDS.contains(&kind) || !plain || !workspaces.iter().any(|w| w == workspace) {
            bail!("no synced folder of that kind for that workspace");
        }
        let mut dir = team.to_path_buf();
        for part in [".store", kind, workspace] {
            dir.push(part);
            crate::paths::ensure_private_dir(&dir)?;
        }
        Ok(Store { dir })
    }

    fn blob_file(&self, blob: &Blob) -> PathBuf {
        let hex: String = blob.0.iter().map(|b| format!("{b:02x}")).collect();
        self.dir.join("objects").join(&hex[..2]).join(hex)
    }

    pub fn dir(&self) -> &Path {
        &self.dir
    }

    /// Keeps `bytes`, at most [`BLOB_CAP`], and gives its id.
    pub fn put(&self, bytes: &[u8]) -> Result<Blob> {
        use sha2::{Digest, Sha256};
        if bytes.len() as u64 > BLOB_CAP {
            bail!("a file past the 1 MiB cap");
        }
        let blob = Blob(Sha256::digest(bytes).into());
        let file = self.blob_file(&blob);
        if self.get(&blob).is_some() {
            // Used again: a sweep running now keeps it.
            std::fs::File::open(&file)?.set_modified(std::time::SystemTime::now())?;
            return Ok(blob);
        }
        let fan = file.parent().expect("a blob is in its fan-out folder");
        crate::paths::ensure_private_dir(fan.parent().expect("in objects"))?;
        crate::paths::ensure_private_dir(fan)?;
        crate::paths::write_whole(&file, &file.with_extension("tmp"), bytes, 0o600)?;
        Ok(blob)
    }

    /// The bytes of `blob`; none when it is missing, too big, or not what
    /// its id says (a blob cut short by a crash counts as missing).
    pub fn get(&self, blob: &Blob) -> Option<Vec<u8>> {
        use sha2::{Digest, Sha256};
        use std::io::Read;
        use std::os::unix::fs::OpenOptionsExt;
        let f = std::fs::OpenOptions::new().read(true).custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK).open(self.blob_file(blob)).ok()?;
        let meta = f.metadata().ok()?;
        if !meta.is_file() || meta.len() > BLOB_CAP {
            return None;
        }
        let mut bytes = Vec::with_capacity(meta.len() as usize);
        f.take(BLOB_CAP + 1).read_to_end(&mut bytes).ok()?;
        (Sha256::digest(&bytes).as_slice() == blob.0).then_some(bytes)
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
        assert!(store.put(&vec![b'x'; BLOB_CAP as usize + 1]).is_err());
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
}
