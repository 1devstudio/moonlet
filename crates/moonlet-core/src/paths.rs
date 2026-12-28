//! Filesystem locations. Everything lives under `~/.moonlet` (or
//! `$MOONLET_HOME`) so the layout is identical on macOS and on remote Linux
//! hosts. Before the rename it was `~/.jaunt`; [`migrate_legacy_home`] moves
//! it (X27).

use std::collections::BTreeMap;
use std::ffi::OsString;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};

pub fn home() -> PathBuf {
    home_in(|k| std::env::var_os(k), &user_home())
}

fn user_home() -> PathBuf {
    dirs::home_dir().unwrap_or_else(|| PathBuf::from("/tmp"))
}

/// `$MOONLET_HOME`, else jaunt's `$JAUNT_HOME`, else `<user_home>/.moonlet`.
fn home_in(var: impl Fn(&str) -> Option<OsString>, user_home: &Path) -> PathBuf {
    var("MOONLET_HOME")
        .or_else(|| var("JAUNT_HOME"))
        .map(PathBuf::from)
        .unwrap_or_else(|| user_home.join(".moonlet"))
}

/// Moves jaunt's `~/.jaunt` to `~/.moonlet` once (X27). Does nothing when a
/// data folder is set through the environment.
pub fn migrate_legacy_home() {
    if std::env::var_os("MOONLET_HOME").is_some() || std::env::var_os("JAUNT_HOME").is_some() {
        return;
    }
    let user = user_home();
    let (legacy, new) = (user.join(".jaunt"), user.join(".moonlet"));
    match migrate_home(&legacy, &new) {
        Ok(true) => tracing::info!("moved {} to {}", legacy.display(), new.display()),
        Ok(false) => {}
        Err(e) => tracing::warn!("cannot move {} to {}: {e}", legacy.display(), new.display()),
    }
}

/// Renames the real folder `legacy` to `new` and leaves a symlink at
/// `legacy`, so absolute paths into it (worktrees in `state.json` and in
/// git's metadata, the working folder of open shells) keep resolving.
/// Returns whether it moved anything: nothing moves when `new` exists or
/// `legacy` is missing or a symlink.
pub fn migrate_home(legacy: &Path, new: &Path) -> std::io::Result<bool> {
    migrate_home_with(legacy, new, |target, link| std::os::unix::fs::symlink(target, link))
}

/// [`migrate_home`] with the symlink step given, so a failing one can be
/// tested. When it fails, the folder goes back to `legacy`.
fn migrate_home_with(
    legacy: &Path,
    new: &Path,
    symlink: impl FnOnce(&Path, &Path) -> std::io::Result<()>,
) -> std::io::Result<bool> {
    if std::fs::symlink_metadata(new).is_ok() {
        return Ok(false);
    }
    match std::fs::symlink_metadata(legacy) {
        Ok(m) if m.file_type().is_dir() => {}
        Ok(_) => return Ok(false),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(false),
        Err(e) => return Err(e),
    }
    std::fs::rename(legacy, new)?;
    if let Err(e) = symlink(new, legacy) {
        let _ = std::fs::rename(new, legacy);
        return Err(e);
    }
    Ok(true)
}

pub fn run_dir() -> PathBuf {
    home().join("run")
}

pub fn socket_path() -> PathBuf {
    if let Some(s) = std::env::var_os("MOONLET_SOCK") {
        return PathBuf::from(s);
    }
    default_socket_path()
}

/// The socket moonlet places itself (ignoring `MOONLET_SOCK`); its directory is
/// owned by moonlet and kept at mode 0700.
pub fn default_socket_path() -> PathBuf {
    let path = run_dir().join("moonletd.sock");
    if path.as_os_str().len() < MAX_SOCKET_PATH {
        return path;
    }
    // Unix socket paths are limited to ~104 bytes on macOS. With a long home
    // directory, fall back to a short per-user directory, like tmux does.
    let mut hash: u64 = 0xcbf29ce484222325;
    for b in home().as_os_str().as_encoded_bytes() {
        hash = (hash ^ u64::from(*b)).wrapping_mul(0x100000001b3);
    }
    PathBuf::from(format!(
        "/tmp/moonlet-{}-{:08x}",
        nix::unistd::getuid(),
        hash as u32
    ))
    .join("moonletd.sock")
}

/// Where a jaunt daemon listens: next to moonlet's socket once `~/.jaunt`
/// has moved (X27).
pub fn legacy_socket_path() -> PathBuf {
    run_dir().join("jauntd.sock")
}

/// `sun_path` is 104 bytes on macOS (108 on Linux), including the NUL.
const MAX_SOCKET_PATH: usize = 100;

pub fn state_file() -> PathBuf {
    home().join("state.json")
}

pub fn log_file() -> PathBuf {
    home().join("logs").join("moonletd.log")
}

pub fn bin_dir() -> PathBuf {
    home().join("bin")
}

/// Creates `dir` (parents as needed) at mode 0700, or checks an existing
/// one: it must be a real directory (not a symlink) owned by this user.
/// Matters for the socket fallback under world-writable `/tmp`, where
/// another user could pre-create the path.
pub fn ensure_private_dir(dir: &std::path::Path) -> std::io::Result<()> {
    use std::os::unix::fs::{DirBuilderExt, MetadataExt};
    let meta = match std::fs::symlink_metadata(dir) {
        Ok(m) => m,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
            if let Some(parent) = dir.parent() {
                std::fs::create_dir_all(parent)?;
            }
            match std::fs::DirBuilder::new().mode(0o700).create(dir) {
                Ok(()) => {}
                Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => {}
                Err(e) => return Err(e),
            }
            std::fs::symlink_metadata(dir)?
        }
        Err(e) => return Err(e),
    };
    let refuse = |why: &str| {
        Err(std::io::Error::new(
            std::io::ErrorKind::PermissionDenied,
            format!("{}: {why}", dir.display()),
        ))
    };
    if !meta.file_type().is_dir() {
        return refuse("not a directory (or a symlink)");
    }
    if meta.uid() != nix::unistd::getuid().as_raw() {
        return refuse("owned by another user");
    }
    if meta.mode() & 0o077 != 0 {
        std::fs::set_permissions(dir, std::fs::Permissions::from_mode(0o700))?;
    }
    Ok(())
}

/// Writes `bytes` to `path` whole or not at all: into a temp file of its
/// own (created at `mode`, less the umask), flushed to the disk, renamed
/// over `path`, and the folder flushed too, so the rename itself is on the
/// disk. A crash or a power cut leaves the old file or the new one, never
/// half of one.
pub fn write_whole(path: &Path, bytes: &[u8], mode: u32) -> std::io::Result<()> {
    write_flushed(path, bytes, mode)?;
    sync_dir(path)
}

/// [`write_whole`] but for the folder: for a file that is moved again
/// before anything relies on it, whose last move flushes the folder.
///
/// Each write has a temp file of its own, `<file>.<pid>-<32 hex>.tmp`,
/// made new and never through a link. So two writers of one file at once,
/// as an old and a new daemon at an upgrade, each rename only their own
/// whole file: the last one wins, and the file is never torn (SAN-17 L1).
/// A link or a file put at its name is never written through, nor keeps
/// its mode (N-3).
pub fn write_flushed(path: &Path, bytes: &[u8], mode: u32) -> std::io::Result<()> {
    use std::io::Write;
    use std::os::unix::fs::OpenOptionsExt;
    let name = path
        .file_name()
        .ok_or_else(|| std::io::Error::new(std::io::ErrorKind::InvalidInput, format!("{} names no file", path.display())))?
        .to_string_lossy()
        .into_owned();
    clear_left_temps_once(path, &name);
    let tmp = path.with_file_name(format!("{name}.{}-{}.tmp", std::process::id(), uuid::Uuid::new_v4().simple()));
    let mut f = std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .custom_flags(libc::O_NOFOLLOW)
        .mode(mode)
        .open(&tmp)?;
    let written = (|| {
        #[cfg(test)]
        PAUSE.with(|p| p.borrow_mut().as_mut().map(|p| p()));
        f.write_all(bytes)?;
        #[cfg(test)]
        if UNFLUSHED.get() {
            return std::fs::rename(&tmp, path);
        }
        f.sync_all()?;
        drop(f);
        std::fs::rename(&tmp, path)
    })();
    if written.is_err() {
        let _ = std::fs::remove_file(&tmp);
    }
    written
}

#[cfg(test)]
std::thread_local! {
    /// For tests: run by a write on this thread once its temp file is made,
    /// before anything is written into it.
    static PAUSE: std::cell::RefCell<Option<Box<dyn FnMut()>>> = std::cell::RefCell::new(None);
    /// For tests: set, this thread's writes are not flushed to the disk, as
    /// for one of many thousand writes into a folder that goes with it.
    pub(crate) static UNFLUSHED: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

/// How old a temp file of a save is before it counts as one a save cut
/// off left, rather than another writer's in progress.
const LEFT_AFTER: std::time::Duration = std::time::Duration::from_secs(10);

/// Once per file and process: removes the temp files that saves of `path`
/// (named `name`) cut off left beside it, as a kill -9 or a power cut
/// does: `<name>.<pid>-<32 hex>.tmp`, and the fixed names of before,
/// `<name>.tmp` and `<stem>.tmp`. Only those older than [`LEFT_AFTER`],
/// and only files and links, a link itself and never what it leads to; a
/// folder is left, and logged.
fn clear_left_temps_once(path: &Path, name: &str) {
    static CLEARED: std::sync::Mutex<Option<std::collections::HashSet<PathBuf>>> = std::sync::Mutex::new(None);
    let first = CLEARED
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .get_or_insert_with(Default::default)
        .insert(path.to_path_buf());
    if !first {
        return;
    }
    let Some(dir) = path.parent() else { return };
    let fixed = [Some(format!("{name}.tmp")), path.extension().and(path.file_stem()).map(|s| format!("{}.tmp", s.to_string_lossy()))];
    let ours = |n: &str| {
        n.strip_prefix(name)
            .and_then(|r| r.strip_prefix('.'))
            .and_then(|r| r.strip_suffix(".tmp"))
            .and_then(|r| r.split_once('-'))
            .is_some_and(|(pid, hex)| {
                !pid.is_empty()
                    && pid.bytes().all(|b| b.is_ascii_digit())
                    && hex.len() == 32
                    && hex.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'))
            })
    };
    let Ok(entries) = std::fs::read_dir(dir) else { return };
    for e in entries.flatten() {
        let n = e.file_name().to_string_lossy().into_owned();
        if !ours(&n) && !fixed.iter().flatten().any(|f| *f == n) {
            continue;
        }
        // Of the entry itself: a link is never followed.
        let Ok(meta) = e.metadata() else { continue };
        if meta.is_dir() {
            tracing::warn!("{} is a folder where a save's temp file goes: left as it is", e.path().display());
            continue;
        }
        let old = meta.modified().ok().and_then(|t| t.elapsed().ok()).is_some_and(|age| age >= LEFT_AFTER);
        if old && (meta.is_file() || meta.is_symlink()) {
            let _ = std::fs::remove_file(e.path());
        }
    }
}

/// Flushes the folder `path` is in, so a rename into it is on the disk.
pub fn sync_dir(path: &Path) -> std::io::Result<()> {
    match path.parent() {
        #[cfg(test)]
        Some(_) if UNFLUSHED.get() => Ok(()),
        Some(dir) => std::fs::File::open(dir)?.sync_all(),
        None => Ok(()),
    }
}

/// Moves `path`, a file that cannot be read, aside to
/// `<path>.<ms>.bad`, never over an earlier one, and gives where it went.
pub fn keep_aside(path: &Path) -> std::io::Result<PathBuf> {
    let ms = now_ms();
    let name = path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
    let bad = (1..)
        .map(|n| {
            path.with_file_name(if n == 1 {
                format!("{name}.{ms}.bad")
            } else {
                format!("{name}.{ms}-{n}.bad")
            })
        })
        .find(|p| !p.exists())
        .unwrap();
    std::fs::rename(path, &bad)?;
    Ok(bad)
}

pub fn now_ms() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0)
}

pub fn hostname() -> String {
    nix::unistd::gethostname()
        .ok()
        .and_then(|h| h.into_string().ok())
        .unwrap_or_else(|| "localhost".into())
}

/// Finds `program` on the PATH the agent will get (the login environment),
/// not the daemon's own.
pub fn find_program(program: &str, env: &BTreeMap<String, String>) -> Option<PathBuf> {
    if program.contains('/') {
        return Some(PathBuf::from(program));
    }
    let path = env.get("PATH").cloned().or_else(|| std::env::var("PATH").ok())?;
    std::env::split_paths(&path).map(|d| d.join(program)).find(|p| {
        use std::os::unix::fs::PermissionsExt;
        p.metadata().is_ok_and(|m| m.is_file() && m.permissions().mode() & 0o111 != 0)
    })
}

#[cfg(test)]
mod tests {
    use super::PAUSE;

    // SAN-17 L1: two writers of one file at once, as an old and a new
    // daemon at an upgrade: A's temp file is made, then B's, then A goes
    // on. A rename only ever moves its own writer's whole file, so the
    // file holds A's write once A is done, then B's; never an empty or
    // half-written one.
    #[test]
    fn two_writers_of_one_file_at_once_never_leave_it_torn() {
        use std::sync::mpsc::channel;
        let t = tempfile::tempdir().unwrap();
        let file = t.path().join("state.json");
        std::fs::write(&file, "{\"by\":\"old\"}").unwrap();
        let writer = |bytes: &'static [u8], made: std::sync::mpsc::Sender<()>, go: std::sync::mpsc::Receiver<()>| {
            let file = file.clone();
            std::thread::spawn(move || {
                PAUSE.with(|p| {
                    *p.borrow_mut() = Some(Box::new(move || {
                        made.send(()).unwrap();
                        go.recv().unwrap();
                    }))
                });
                super::write_whole(&file, bytes, 0o600)
            })
        };
        let (a_made, a_is_made) = channel();
        let (go_a, a_goes) = channel();
        let a = writer(b"{\"by\":\"a\"}", a_made, a_goes);
        a_is_made.recv().unwrap();
        let (b_made, b_is_made) = channel();
        let (go_b, b_goes) = channel();
        let b = writer(b"{\"by\":\"b\"}", b_made, b_goes);
        b_is_made.recv().unwrap();
        go_a.send(()).unwrap();
        a.join().unwrap().unwrap();
        assert_eq!(std::fs::read_to_string(&file).unwrap(), "{\"by\":\"a\"}");
        go_b.send(()).unwrap();
        b.join().unwrap().unwrap();
        assert_eq!(std::fs::read_to_string(&file).unwrap(), "{\"by\":\"b\"}");
    }

    #[test]
    fn a_file_written_whole_replaces_the_old_one_and_one_that_cannot_be_written_leaves_it() {
        use std::os::unix::fs::PermissionsExt;
        let t = tempfile::tempdir().unwrap();
        let file = t.path().join("account.json");
        std::fs::write(&file, "old").unwrap();
        super::write_whole(&file, b"{\"member\":\"book.k3x9q2\"}", 0o600).unwrap();
        assert_eq!(std::fs::read_to_string(&file).unwrap(), "{\"member\":\"book.k3x9q2\"}");
        assert_eq!(std::fs::metadata(&file).unwrap().permissions().mode() & 0o777, 0o600);
        assert_eq!(names(t.path()), ["account.json"]);
        // A folder no temp file can be made in: the old file stays whole.
        std::fs::set_permissions(t.path(), std::fs::Permissions::from_mode(0o500)).unwrap();
        assert!(super::write_whole(&file, b"new", 0o600).is_err());
        std::fs::set_permissions(t.path(), std::fs::Permissions::from_mode(0o700)).unwrap();
        assert_eq!(std::fs::read_to_string(&file).unwrap(), "{\"member\":\"book.k3x9q2\"}");
        // One that cannot be renamed into place leaves no temp file.
        std::fs::remove_file(&file).unwrap();
        std::fs::create_dir_all(file.join("in-the-way")).unwrap();
        assert!(super::write_whole(&file, b"new", 0o600).is_err());
        assert_eq!(names(t.path()), ["account.json"]);
    }

    fn names(dir: &std::path::Path) -> Vec<String> {
        let mut n: Vec<String> = std::fs::read_dir(dir).unwrap().map(|e| e.unwrap().file_name().to_string_lossy().into_owned()).collect();
        n.sort();
        n
    }

    /// Sets when `path` itself, a link or not, was last changed to
    /// `secs_ago` seconds ago.
    fn changed_ago(path: &std::path::Path, secs_ago: i64) {
        use std::os::unix::ffi::OsStrExt;
        let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_secs() as i64;
        let at = libc::timeval { tv_sec: now - secs_ago, tv_usec: 0 };
        let c = std::ffi::CString::new(path.as_os_str().as_bytes()).unwrap();
        // SAFETY: `c` is a valid C string, `at` two valid timevals' worth.
        assert_eq!(unsafe { libc::lutimes(c.as_ptr(), [at, at].as_ptr()) }, 0);
    }

    // SAN-17 N-3 and L1: what saves cut off left beside the file, at the
    // fixed names of before or at a temp name of today's, goes at the first
    // write: a link itself, never what it leads to. A temp file younger
    // than a few seconds is another writer's in progress and stays, and so
    // does a folder, and a file of another name.
    #[test]
    fn temp_files_saves_cut_off_left_go_and_never_take_the_write_elsewhere() {
        use std::os::unix::fs::PermissionsExt;
        let t = tempfile::tempdir().unwrap();
        let elsewhere = tempfile::tempdir().unwrap();
        let file = t.path().join("account.json");
        let victim = elsewhere.path().join("victim.txt");
        std::fs::write(&victim, "keep me").unwrap();
        let at = |n: &str| t.path().join(n);
        std::fs::write(at("account.json.tmp"), "cut off").unwrap();
        std::fs::set_permissions(at("account.json.tmp"), std::fs::Permissions::from_mode(0o644)).unwrap();
        std::os::unix::fs::symlink(&victim, at("account.tmp")).unwrap();
        std::fs::write(at("account.json.4120-0f9a1c2b3d4e5f60718293a4b5c6d7e8.tmp"), "cut off").unwrap();
        std::fs::write(at("account.json.4121-11112222333344445555666677778888.tmp"), "in progress").unwrap();
        std::fs::create_dir(at("account.json.4122-aaaabbbbccccddddeeeeffff00001111.tmp")).unwrap();
        std::fs::write(at("team.json.tmp"), "another file's").unwrap();
        for n in ["account.json.tmp", "account.tmp", "account.json.4120-0f9a1c2b3d4e5f60718293a4b5c6d7e8.tmp", "account.json.4122-aaaabbbbccccddddeeeeffff00001111.tmp", "team.json.tmp"] {
            changed_ago(&at(n), 60);
        }
        super::write_whole(&file, b"{}", 0o600).unwrap();
        assert_eq!(
            names(t.path()),
            [
                "account.json",
                "account.json.4121-11112222333344445555666677778888.tmp",
                "account.json.4122-aaaabbbbccccddddeeeeffff00001111.tmp",
                "team.json.tmp",
            ]
        );
        assert_eq!(std::fs::read_to_string(&victim).unwrap(), "keep me");
        assert_eq!(std::fs::read_to_string(&file).unwrap(), "{}");
        assert_eq!(std::fs::metadata(&file).unwrap().permissions().mode() & 0o777, 0o600);
    }

    #[test]
    fn an_unreadable_file_is_kept_aside_never_over_an_earlier_one() {
        let t = tempfile::tempdir().unwrap();
        let file = t.path().join("session-copies.json");
        std::fs::write(&file, "{\"held\": tru").unwrap();
        let first = super::keep_aside(&file).unwrap();
        std::fs::write(&file, "{").unwrap();
        let second = super::keep_aside(&file).unwrap();
        assert_ne!(first, second);
        assert!(!file.exists());
        assert_eq!(std::fs::read_to_string(&first).unwrap(), "{\"held\": tru");
        assert_eq!(std::fs::read_to_string(&second).unwrap(), "{");
        let name = first.file_name().unwrap().to_string_lossy().into_owned();
        assert!(name.starts_with("session-copies.json.") && name.ends_with(".bad"), "{name}");
    }

    #[test]
    fn private_dirs_refuse_symlinks_and_tighten_modes() {
        use std::os::unix::fs::PermissionsExt;
        let t = tempfile::tempdir().unwrap();
        let d = t.path().join("a/b");
        super::ensure_private_dir(&d).unwrap();
        assert_eq!(std::fs::metadata(&d).unwrap().permissions().mode() & 0o777, 0o700);
        std::fs::set_permissions(&d, std::fs::Permissions::from_mode(0o755)).unwrap();
        super::ensure_private_dir(&d).unwrap();
        assert_eq!(std::fs::metadata(&d).unwrap().permissions().mode() & 0o777, 0o700);
        let link = t.path().join("link");
        std::os::unix::fs::symlink(&d, &link).unwrap();
        assert!(super::ensure_private_dir(&link).is_err());
    }

    #[test]
    fn the_data_folder_is_moonlet_home_then_jaunt_home_then_dot_moonlet() {
        use std::ffi::OsString;
        use std::path::Path;
        let user = Path::new("/Users/me");
        let both = |k: &str| match k {
            "MOONLET_HOME" => Some(OsString::from("/m")),
            "JAUNT_HOME" => Some(OsString::from("/j")),
            _ => None,
        };
        let jaunt_only = |k: &str| (k == "JAUNT_HOME").then(|| OsString::from("/j"));
        assert_eq!(super::home_in(both, user), Path::new("/m"));
        assert_eq!(super::home_in(jaunt_only, user), Path::new("/j"));
        assert_eq!(super::home_in(|_| None, user), Path::new("/Users/me/.moonlet"));
    }

    #[test]
    fn the_jaunt_folder_moves_once_and_leaves_a_symlink() {
        let t = tempfile::tempdir().unwrap();
        let legacy = t.path().join(".jaunt");
        let new = t.path().join(".moonlet");
        std::fs::create_dir_all(legacy.join("worktrees/web/fix")).unwrap();
        std::fs::write(legacy.join("state.json"), "{}").unwrap();

        assert!(super::migrate_home(&legacy, &new).unwrap());
        assert_eq!(std::fs::read_to_string(new.join("state.json")).unwrap(), "{}");
        assert!(std::fs::symlink_metadata(&legacy).unwrap().file_type().is_symlink());
        assert!(legacy.join("worktrees/web/fix").is_dir(), "old paths still resolve");

        assert!(!super::migrate_home(&legacy, &new).unwrap(), "second run changes nothing");
    }

    #[test]
    fn the_jaunt_folder_stays_when_moonlet_exists_or_it_is_a_symlink() {
        let t = tempfile::tempdir().unwrap();
        let legacy = t.path().join(".jaunt");
        let new = t.path().join(".moonlet");
        std::fs::create_dir(&legacy).unwrap();
        std::fs::create_dir(&new).unwrap();
        assert!(!super::migrate_home(&legacy, &new).unwrap());
        assert!(std::fs::symlink_metadata(&legacy).unwrap().is_dir());

        let elsewhere = t.path().join("elsewhere");
        std::fs::create_dir(&elsewhere).unwrap();
        let link = t.path().join(".jaunt-link");
        std::os::unix::fs::symlink(&elsewhere, &link).unwrap();
        let fresh = t.path().join(".moonlet-2");
        assert!(!super::migrate_home(&link, &fresh).unwrap());
        assert!(!fresh.exists());
        assert!(!super::migrate_home(&t.path().join("missing"), &fresh).unwrap());
    }

    #[test]
    fn a_failed_symlink_puts_the_jaunt_folder_back() {
        let t = tempfile::tempdir().unwrap();
        let legacy = t.path().join(".jaunt");
        let new = t.path().join(".moonlet");
        std::fs::create_dir(&legacy).unwrap();
        std::fs::write(legacy.join("state.json"), "{}").unwrap();

        let failing = |_: &std::path::Path, _: &std::path::Path| -> std::io::Result<()> {
            Err(std::io::Error::from(std::io::ErrorKind::AlreadyExists))
        };
        assert!(super::migrate_home_with(&legacy, &new, failing).is_err());
        assert_eq!(std::fs::read_to_string(legacy.join("state.json")).unwrap(), "{}");
        assert!(!new.exists());
    }

    #[test]
    fn long_homes_get_a_short_socket_path() {
        // SAFETY: test-only env mutation, no concurrent env readers in this test binary's case.
        unsafe {
            std::env::remove_var("MOONLET_SOCK");
            std::env::set_var("MOONLET_HOME", format!("/tmp/{}", "x".repeat(120)));
        }
        let p = super::socket_path();
        assert!(
            p.as_os_str().len() < super::MAX_SOCKET_PATH,
            "{}",
            p.display()
        );
        assert!(p.to_string_lossy().starts_with("/tmp/moonlet-"));
        unsafe { std::env::remove_var("MOONLET_HOME") };
    }
}

