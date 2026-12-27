//! Files attached to channel posts (X145), kept once by their SHA-256 in
//! `team/.channels/.files/<first two hex>/<sha>`. A file goes up in parts,
//! since one frame holds at most 16 MiB.

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::Mutex;

use anyhow::{Context, Result, bail};
use moonlet_proto::types::ChannelFile;

/// The most bytes of one file.
pub const FILE_MAX: u64 = 25 * 1024 * 1024;
/// The most bytes of one part, up or down.
pub const PART_MAX: usize = 4 * 1024 * 1024;
/// How long an upload may stay unfinished.
pub const UPLOAD_TTL_MS: u64 = 3_600_000;

/// An upload under way.
struct Upload {
    name: String,
    size: u64,
    sha256: String,
    received: u64,
    started: u64,
}

/// What `begin` answers: the upload's id, or none when the file is stored
/// already.
#[derive(Debug, PartialEq, Eq)]
pub struct Begun {
    pub upload: Option<String>,
    pub have: bool,
}

pub struct Files {
    root: PathBuf,
    uploads: Mutex<HashMap<String, Upload>>,
}

impl Files {
    /// The files in `root`. What an earlier daemon had of an unfinished
    /// upload goes: nobody can send the rest of it.
    pub fn new(root: PathBuf) -> Self {
        let files = Files { root, uploads: Mutex::default() };
        for left in std::fs::read_dir(files.uploads_dir()).into_iter().flatten().flatten() {
            if left.path().extension().is_some_and(|e| e == "part") {
                let _ = std::fs::remove_file(left.path());
            }
        }
        files
    }

    /// Starts an upload of file `name`, `size` bytes with SHA-256 `sha256`.
    pub fn begin(&self, name: &str, size: u64, sha256: &str, id: String, now: u64) -> Result<Begun> {
        self.start(name, size, sha256, id, now, false)
    }

    /// As [`Files::begin`], but the bytes are always sent, stored or not:
    /// for a sender that must show it has the file.
    pub fn begin_proving(&self, name: &str, size: u64, sha256: &str, id: String, now: u64) -> Result<Begun> {
        self.start(name, size, sha256, id, now, true)
    }

    fn start(&self, name: &str, size: u64, sha256: &str, id: String, now: u64, prove: bool) -> Result<Begun> {
        if size > FILE_MAX {
            bail!("a file is at most 25 MB");
        }
        if !is_sha256(sha256) {
            bail!("{sha256} is not a SHA-256");
        }
        let name = file_name(name).context("a file needs a name")?;
        if !prove && self.size(sha256).is_some() {
            return Ok(Begun { upload: None, have: true });
        }
        let mut uploads = self.uploads.lock().unwrap();
        self.drop_stale(&mut uploads, now);
        for d in [&self.root, &self.uploads_dir()] {
            crate::paths::ensure_private_dir(d)?;
        }
        // Made new and empty: the parts are added to it.
        create_private(&self.part_file(&id), false)?;
        uploads.insert(id.clone(), Upload { name, size, sha256: sha256.to_string(), received: 0, started: now });
        Ok(Begun { upload: Some(id), have: false })
    }

    /// Adds `bytes` at `offset` of upload `upload`; returns the bytes it has.
    pub fn part(&self, upload: &str, offset: u64, bytes: &[u8], now: u64) -> Result<u64> {
        use std::io::Write;
        let mut uploads = self.uploads.lock().unwrap();
        self.drop_stale(&mut uploads, now);
        let u = uploads.get_mut(upload).with_context(|| format!("no upload {upload}"))?;
        if bytes.len() > PART_MAX {
            bail!("a part is at most 4 MiB");
        }
        if offset != u.received {
            bail!("the upload has {} bytes; the next part starts there", u.received);
        }
        if u.received + bytes.len() as u64 > u.size {
            bail!("the part goes past the file's {} bytes", u.size);
        }
        let mut f = create_private(&self.part_file(upload), true)?;
        f.write_all(bytes)?;
        u.received += bytes.len() as u64;
        Ok(u.received)
    }

    /// Checks the upload's size and hash and stores the file.
    pub fn finish(&self, upload: &str, now: u64) -> Result<ChannelFile> {
        let mut uploads = self.uploads.lock().unwrap();
        self.drop_stale(&mut uploads, now);
        let u = uploads.get(upload).with_context(|| format!("no upload {upload}"))?;
        if u.received != u.size {
            bail!("the upload has {} of {} bytes", u.received, u.size);
        }
        let part = self.part_file(upload);
        let bytes = std::fs::read(&part)?;
        if crate::hash::sha256_hex(&bytes) != u.sha256 {
            uploads.remove(upload);
            let _ = std::fs::remove_file(&part);
            bail!("the file's bytes do not have the hash given");
        }
        let kept = self.object(&u.sha256);
        crate::paths::ensure_private_dir(kept.parent().expect("an object has a folder"))?;
        std::fs::File::open(&part)?.sync_all()?;
        std::fs::rename(&part, &kept)?;
        // Only now: until it is stored, it can be finished again.
        let u = uploads.remove(upload).expect("found above");
        Ok(ChannelFile { sha256: u.sha256, name: u.name, size: u.size })
    }

    /// Whether file `sha256` is stored, and its size.
    pub fn size(&self, sha256: &str) -> Option<u64> {
        if !is_sha256(sha256) {
            return None;
        }
        let meta = std::fs::symlink_metadata(self.object(sha256)).ok()?;
        meta.is_file().then(|| meta.len())
    }

    /// Up to [`PART_MAX`] bytes of file `sha256` from `offset`, and its size.
    pub fn read(&self, sha256: &str, offset: u64) -> Result<(Vec<u8>, u64)> {
        use std::io::{Read, Seek, SeekFrom};
        let size = self.size(sha256).with_context(|| format!("no file {sha256}"))?;
        let mut f = std::fs::File::open(self.object(sha256))?;
        f.seek(SeekFrom::Start(offset.min(size)))?;
        let mut out = Vec::new();
        f.take(PART_MAX as u64).read_to_end(&mut out)?;
        Ok((out, size))
    }

    /// A copy of `file` in folder `dir`, for an agent that may read there.
    /// Named by its hash and its extension only: an agent takes files of
    /// some names, such as `CLAUDE.md`, for its own instructions.
    pub fn copy_into(&self, file: &ChannelFile, dir: &std::path::Path) -> Result<PathBuf> {
        let size = self.size(&file.sha256).with_context(|| format!("no file {}", file.sha256))?;
        let ext = file.name.rsplit_once('.').map(|(_, e)| e).filter(|e| !e.is_empty() && e.len() <= 10 && e.bytes().all(|b| b.is_ascii_alphanumeric()));
        let to = dir.join(ext.map_or_else(|| file.sha256.clone(), |e| format!("{}.{}", file.sha256, e.to_lowercase())));
        crate::paths::ensure_private_dir(dir)?;
        if !std::fs::symlink_metadata(&to).is_ok_and(|m| m.is_file() && m.len() == size) {
            crate::paths::write_whole(&to, &std::fs::read(self.object(&file.sha256))?, 0o600)?;
        }
        Ok(to)
    }

    fn object(&self, sha256: &str) -> PathBuf {
        self.root.join(&sha256[..2]).join(sha256)
    }

    fn uploads_dir(&self) -> PathBuf {
        self.root.join(".uploads")
    }

    fn part_file(&self, upload: &str) -> PathBuf {
        self.uploads_dir().join(format!("{upload}.part"))
    }

    /// Drops the uploads started more than [`UPLOAD_TTL_MS`] ago.
    fn drop_stale(&self, uploads: &mut HashMap<String, Upload>, now: u64) {
        let stale: Vec<String> = uploads.iter().filter(|(_, u)| now.saturating_sub(u.started) > UPLOAD_TTL_MS).map(|(id, _)| id.clone()).collect();
        for id in stale {
            uploads.remove(&id);
            let _ = std::fs::remove_file(self.part_file(&id));
        }
    }
}

/// What a sender sends of file `bytes`: each part's offset and its bytes in
/// base64, at most [`PART_MAX`] bytes each.
pub fn send_parts(bytes: &[u8]) -> Vec<(u64, String)> {
    use base64::Engine;
    bytes.chunks(PART_MAX).enumerate().map(|(i, part)| ((i * PART_MAX) as u64, base64::engine::general_purpose::STANDARD.encode(part))).collect()
}

fn is_sha256(s: &str) -> bool {
    s.len() == 64 && s.bytes().all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
}

/// The last part of `name` as a file name, at most 255 characters; none
/// when nothing is left.
pub(crate) fn file_name(name: &str) -> Option<String> {
    let last = name.rsplit(['/', '\\']).next().unwrap_or("").trim();
    let last: String = last.chars().filter(|c| !c.is_control()).take(255).collect();
    (!last.is_empty() && last != "." && last != "..").then_some(last)
}

/// Opens `path` 0600, never through a link: made new and empty, or opened
/// to add to.
fn create_private(path: &std::path::Path, append: bool) -> std::io::Result<std::fs::File> {
    use std::os::unix::fs::OpenOptionsExt;
    let mut o = std::fs::OpenOptions::new();
    if append {
        o.append(true);
    } else {
        o.write(true).create(true).truncate(true);
    }
    o.custom_flags(libc::O_NOFOLLOW).mode(0o600).open(path)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::hash::sha256_hex;

    fn files() -> (tempfile::TempDir, Files) {
        let dir = tempfile::tempdir().unwrap();
        let f = Files::new(dir.path().join(".files"));
        (dir, f)
    }

    #[test]
    fn a_sender_cuts_a_file_into_parts_of_4_mib() {
        let bytes = vec![b'a'; PART_MAX + 3];
        let cut = send_parts(&bytes);
        assert_eq!(cut.iter().map(|(offset, data)| (*offset, data.len())).collect::<Vec<_>>(), [(0, 5_592_408), (4_194_304, 4)]);
        assert_eq!(cut[1].1, "YWFh");
        assert!(send_parts(b"").is_empty());
    }

    #[test]
    fn an_upload_a_restart_cut_off_leaves_nothing_behind() {
        let (dir, f) = files();
        f.begin("notes.md", 10, &sha256_hex(b"0123456789"), "u1".into(), 1).unwrap();
        f.part("u1", 0, b"01234", 2).unwrap();
        drop(f);
        Files::new(dir.path().join(".files"));
        assert_eq!(std::fs::read_dir(dir.path().join(".files/.uploads")).unwrap().count(), 0);
    }

    #[test]
    fn an_upload_that_could_not_be_stored_is_finished_later() {
        let (dir, f) = files();
        let sha = sha256_hex(b"0123456789");
        f.begin("notes.md", 10, &sha, "u1".into(), 1).unwrap();
        f.part("u1", 0, b"0123456789", 2).unwrap();
        // A file where its folder belongs.
        let blocked = dir.path().join(".files").join(&sha[..2]);
        std::fs::write(&blocked, "").unwrap();
        assert!(f.finish("u1", 3).is_err());
        std::fs::remove_file(&blocked).unwrap();
        assert_eq!(f.finish("u1", 4).unwrap().name, "notes.md");
        assert_eq!(f.read(&sha, 0).unwrap().0, b"0123456789");
    }

    #[test]
    fn a_file_goes_up_in_parts() {
        let (dir, f) = files();
        let bytes: Vec<u8> = (0..10_000u32).map(|i| (i % 251) as u8).collect();
        let sha = sha256_hex(&bytes);
        let begun = f.begin("empty-result.png", bytes.len() as u64, &sha, "u1".into(), 1).unwrap();
        assert_eq!(begun, Begun { upload: Some("u1".into()), have: false });
        assert_eq!(f.part("u1", 0, &bytes[..6_000], 2).unwrap(), 6_000);
        assert_eq!(f.part("u1", 6_000, &bytes[6_000..], 3).unwrap(), 10_000);
        let file = f.finish("u1", 4).unwrap();
        assert_eq!(file, ChannelFile { sha256: sha.clone(), name: "empty-result.png".into(), size: 10_000 });
        assert_eq!(f.size(&sha), Some(10_000));
        let (back, size) = f.read(&sha, 0).unwrap();
        assert_eq!((back, size), (bytes.clone(), 10_000));
        assert_eq!(f.read(&sha, 9_990).unwrap().0, bytes[9_990..].to_vec());
        // It is kept 0600 in a 0700 folder, and the upload is gone.
        use std::os::unix::fs::PermissionsExt;
        let kept = dir.path().join(".files").join(&sha[..2]).join(&sha);
        assert_eq!(std::fs::metadata(&kept).unwrap().permissions().mode() & 0o777, 0o600);
        assert_eq!(std::fs::metadata(kept.parent().unwrap()).unwrap().permissions().mode() & 0o777, 0o700);
        assert_eq!(f.part("u1", 10_000, b"x", 5).unwrap_err().to_string(), "no upload u1");
        // A new daemon has it.
        assert_eq!(Files::new(dir.path().join(".files")).size(&sha), Some(10_000));
    }

    #[test]
    fn a_stored_file_is_not_sent_again() {
        let (_dir, f) = files();
        let sha = sha256_hex(b"hello");
        f.begin("a.txt", 5, &sha, "u1".into(), 1).unwrap();
        f.part("u1", 0, b"hello", 1).unwrap();
        f.finish("u1", 1).unwrap();
        assert_eq!(f.begin("b.txt", 5, &sha, "u2".into(), 2).unwrap(), Begun { upload: None, have: true });
    }

    #[test]
    fn an_upload_whose_hash_differs_is_refused() {
        let (_dir, f) = files();
        let sha = sha256_hex(b"hello");
        f.begin("a.txt", 5, &sha, "u1".into(), 1).unwrap();
        f.part("u1", 0, b"jello", 1).unwrap();
        assert_eq!(f.finish("u1", 2).unwrap_err().to_string(), "the file's bytes do not have the hash given");
        assert_eq!(f.size(&sha), None);
        assert_eq!(f.finish("u1", 2).unwrap_err().to_string(), "no upload u1");
    }

    #[test]
    fn an_upload_keeps_to_its_size_offsets_and_limits() {
        let (_dir, f) = files();
        let sha = sha256_hex(b"hello");
        let err = |r: Result<u64>| r.unwrap_err().to_string();
        assert_eq!(f.begin("a.txt", FILE_MAX + 1, &sha, "u0".into(), 1).unwrap_err().to_string(), "a file is at most 25 MB");
        assert_eq!(f.begin("a.txt", 5, "beef", "u0".into(), 1).unwrap_err().to_string(), "beef is not a SHA-256");
        assert_eq!(f.begin(" / ", 5, &sha, "u0".into(), 1).unwrap_err().to_string(), "a file needs a name");
        // A name is a name, never a path.
        f.begin("../../etc/passwd", 5, &sha, "u1".into(), 1).unwrap();
        assert_eq!(err(f.part("u1", 2, b"llo", 1)), "the upload has 0 bytes; the next part starts there");
        assert_eq!(err(f.part("u1", 0, b"hello!", 1)), "the part goes past the file's 5 bytes");
        assert_eq!(err(f.part("u1", 0, &vec![0; PART_MAX + 1], 1)), "a part is at most 4 MiB");
        f.part("u1", 0, b"hel", 1).unwrap();
        assert_eq!(f.finish("u1", 1).unwrap_err().to_string(), "the upload has 3 of 5 bytes");
        f.part("u1", 3, b"lo", 1).unwrap();
        assert_eq!(f.finish("u1", 1).unwrap().name, "passwd");
    }

    #[test]
    fn an_upload_not_finished_within_an_hour_is_dropped() {
        let (_dir, f) = files();
        let sha = sha256_hex(b"hello");
        f.begin("a.txt", 5, &sha, "u1".into(), 1_000).unwrap();
        assert_eq!(f.part("u1", 0, b"hello", 1_000 + UPLOAD_TTL_MS + 1).unwrap_err().to_string(), "no upload u1");
    }
}
