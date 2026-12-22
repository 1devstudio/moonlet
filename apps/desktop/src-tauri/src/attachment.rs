//! Opening a file a channel's post carries (X146). A teammate chose it, so
//! only a kind that cannot run anything opens in its default app; any other
//! is shown in Finder, for the user to decide.

use std::io::Write;
use std::os::unix::fs::{DirBuilderExt, OpenOptionsExt};
use std::path::{Path, PathBuf};

use anyhow::{Context, Result, bail};
use base64::Engine;
use sha2::{Digest, Sha256};

/// The kinds that open. Not HTML, SVG, archives, or Office's macro kinds.
const OPENS: &[&str] = &[
    "md", "markdown", "txt", "log", "csv", "tsv", "json", "yaml", "yml", "toml", "pdf", "rtf", "docx", "xlsx", "pptx", "pages", "numbers", "key",
    "png", "jpg", "jpeg", "gif", "webp", "heic", "tiff", "bmp", "mp3", "m4a", "wav", "aac", "flac", "mp4", "mov", "m4v", "webm",
];

/// The most a post's file holds (X145).
const MAX: usize = 25 * 1024 * 1024;

/// Whether a file of this name may open in its default app.
pub fn opens(name: &str) -> bool {
    Path::new(name).extension().and_then(|e| e.to_str()).is_some_and(|e| OPENS.contains(&e.to_lowercase().as_str()))
}

/// The name to keep a file under: no folder, no leading dot, and none of the
/// marks that make a name read as another.
fn safe_name(name: &str) -> String {
    let last = name.rsplit('/').next().unwrap_or_default();
    let shown: String = last
        .chars()
        .filter(|c| !c.is_control() && !matches!(c, '\u{061c}' | '\u{200b}'..='\u{200f}' | '\u{2028}'..='\u{202e}' | '\u{2060}'..='\u{2069}' | '\u{feff}'))
        .collect();
    match shown.trim().trim_start_matches('.').trim() {
        "" => "file".into(),
        n => n.into(),
    }
}

/// Writes the file under `root`, in a folder named by its hash, and returns
/// where. One already there stays: the user may have edited it.
pub fn keep(root: &Path, name: &str, sha256: &str, parts: &[String]) -> Result<PathBuf> {
    if sha256.len() != 64 || !sha256.bytes().all(|b| b.is_ascii_hexdigit()) {
        bail!("{name} has no valid hash");
    }
    let mut bytes = Vec::new();
    for part in parts {
        bytes.extend(base64::engine::general_purpose::STANDARD.decode(part).with_context(|| format!("{name} did not arrive whole"))?);
        if bytes.len() > MAX {
            bail!("{name} is over 25 MB");
        }
    }
    let got: String = Sha256::digest(&bytes).iter().map(|b| format!("{b:02x}")).collect();
    if !got.eq_ignore_ascii_case(sha256) {
        bail!("{name} is not the file that was posted");
    }
    let dir = root.join(&got);
    std::fs::DirBuilder::new().recursive(true).mode(0o700).create(&dir)?;
    let at = dir.join(safe_name(name));
    if at.exists() {
        return Ok(at);
    }
    // Whole or not at all: written beside it, then renamed.
    // Each open writes its own: two of one file may run at once.
    static OPENS: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
    let part = dir.join(format!(".{}-{}.part", std::process::id(), OPENS.fetch_add(1, std::sync::atomic::Ordering::Relaxed)));
    let mut f = std::fs::OpenOptions::new().write(true).create(true).truncate(true).mode(0o600).open(&part)?;
    f.write_all(&bytes)?;
    quarantine(&part)?;
    std::fs::rename(&part, &at)?;
    Ok(at)
}

/// Marks a file as one from elsewhere, so macOS checks it before it runs.
#[cfg(target_os = "macos")]
fn quarantine(at: &Path) -> Result<()> {
    use std::os::unix::ffi::OsStrExt;
    let path = std::ffi::CString::new(at.as_os_str().as_bytes())?;
    let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH)?.as_secs();
    let value = format!("0081;{now:x};moonlet;");
    // SAFETY: both strings end in NUL, and `value` outlives the call.
    let r = unsafe { libc::setxattr(path.as_ptr(), c"com.apple.quarantine".as_ptr(), value.as_ptr().cast(), value.len(), 0, 0) };
    if r != 0 {
        return Err(std::io::Error::last_os_error()).context("could not mark the file as downloaded");
    }
    Ok(())
}

#[cfg(not(target_os = "macos"))]
fn quarantine(_at: &Path) -> Result<()> {
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::unix::fs::PermissionsExt;

    const HELLO: &str = "185f8db32271fe25f561a6fc938b2e264306ec304eda518007d1764826381969";
    fn hello() -> Vec<String> {
        // "Hel" and "lo": parts end where the host cut them, not on a base64 border.
        vec!["SGVs".into(), "bG8=".into()]
    }

    #[test]
    fn only_kinds_that_run_nothing_open() {
        for name in ["notes.md", "shot.PNG", "spec.pdf", "data.csv", "talk.mov", "plan.docx"] {
            assert!(opens(name), "{name}");
        }
        for name in ["setup.sh", "run.command", "Tool.app", "a.dmg", "a.pkg", "a.zip", "page.html", "logo.svg", "macro.docm", "link.webloc", "x.terminal", "a.py", "notes.md.sh", "README", "md", ".md"] {
            assert!(!opens(name), "{name}");
        }
    }

    #[test]
    fn a_file_is_kept_whole_under_its_own_name() {
        let root = tempfile::tempdir().unwrap();
        let at = keep(root.path(), "notes.md", HELLO, &hello()).unwrap();
        assert_eq!(std::fs::read_to_string(&at).unwrap(), "Hello");
        assert_eq!(at.file_name().unwrap(), "notes.md");
        assert_eq!(std::fs::metadata(&at).unwrap().permissions().mode() & 0o777, 0o600);
        #[cfg(target_os = "macos")]
        {
            let mark = std::process::Command::new("/usr/bin/xattr").args(["-p", "com.apple.quarantine"]).arg(&at).output().unwrap();
            assert!(String::from_utf8_lossy(&mark.stdout).contains(";moonlet;"));
        }
        // Opened again.
        assert_eq!(keep(root.path(), "notes.md", HELLO, &hello()).unwrap(), at);
        // The user's own edits to it stay.
        std::fs::write(&at, "Hello, edited").unwrap();
        keep(root.path(), "notes.md", HELLO, &hello()).unwrap();
        assert_eq!(std::fs::read_to_string(&at).unwrap(), "Hello, edited");
        // Not what the post named.
        let err = keep(root.path(), "notes.md", HELLO, &["SGVs".to_string()]).unwrap_err();
        assert_eq!(err.to_string(), "notes.md is not the file that was posted");
        assert!(keep(root.path(), "notes.md", "../../etc", &hello()).is_err());
    }

    #[test]
    fn one_file_opened_many_times_at_once_opens_each_time() {
        for _ in 0..20 {
            let root = tempfile::tempdir().unwrap();
            let start = std::sync::Barrier::new(8);
            std::thread::scope(|s| {
                let opens: Vec<_> = (0..8).map(|_| s.spawn(|| (start.wait(), keep(root.path(), "notes.md", HELLO, &hello())).1)).collect();
                for open in opens {
                    assert_eq!(std::fs::read_to_string(open.join().unwrap().unwrap()).unwrap(), "Hello");
                }
            });
        }
    }

    #[test]
    fn a_name_never_leaves_its_folder_or_hides_its_kind() {
        let root = tempfile::tempdir().unwrap();
        let named = |name: &str| {
            let at = keep(root.path(), name, HELLO, &hello()).unwrap();
            assert_eq!(at.parent().unwrap().parent().unwrap(), root.path(), "{name}");
            at.file_name().unwrap().to_str().unwrap().to_string()
        };
        assert_eq!(named("../../.zshrc"), "zshrc");
        assert_eq!(named("a/b.md"), "b.md");
        assert_eq!(named(".."), "file");
        // A right-to-left mark would show "hs.md" for "dm.sh".
        assert_eq!(named("notes\u{202e}dm.sh\n"), "notesdm.sh");
    }
}
