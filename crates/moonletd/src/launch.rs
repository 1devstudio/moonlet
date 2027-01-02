//! Starting the daemon detached from its caller, and capturing the user's
//! login environment so PTYs and git see the same PATH as a terminal would.

use moonlet_core::open_files::ChildLimit;
use std::collections::BTreeMap;
use std::os::unix::process::CommandExt;
use std::path::Path;
use std::process::{Command, Stdio};
use std::time::Duration;

use anyhow::{Context, Result};
use tokio::net::UnixStream;

/// Spawns `moonletd daemon` in its own session so it survives the caller
/// (the app, a CLI call or an SSH connection) and waits until it listens.
pub async fn ensure_running(socket: &Path) -> Result<()> {
    if UnixStream::connect(socket).await.is_ok() {
        return Ok(());
    }
    let exe = std::env::current_exe().context("cannot locate moonletd binary")?;
    if socket == moonlet_core::paths::default_socket_path() && take_over_jaunt(socket, &exe).await {
        return Ok(());
    }
    let log = moonlet_core::paths::log_file();
    if let Some(dir) = log.parent() {
        moonlet_core::paths::ensure_private_dir(dir)?;
    }
    let mut cmd = Command::new(exe);
    cmd.original_open_files();
    cmd.arg("daemon")
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    if std::env::var_os("MOONLET_SOCK").is_none() {
        cmd.env("MOONLET_SOCK", socket);
    }
    // SAFETY: setsid is async-signal-safe.
    unsafe {
        cmd.pre_exec(|| {
            libc::setsid();
            Ok(())
        });
    }
    cmd.spawn().context("failed to spawn moonletd")?;
    moonlet_core::client::wait_for_socket(&socket.to_path_buf(), Duration::from_secs(10)).await
}

/// Hands the terminals of a jaunt daemon still running on `run/jauntd.sock`
/// to this binary, listening on `socket` (X27). False when there is none, or
/// the handoff failed and a fresh daemon has to start.
async fn take_over_jaunt(socket: &Path, exe: &Path) -> bool {
    let legacy = moonlet_core::paths::legacy_socket_path();
    if UnixStream::connect(&legacy).await.is_err() {
        return false;
    }
    match crate::upgrade::request_upgrade_from(&legacy, socket, exe.to_path_buf()).await {
        Ok(()) => {
            tracing::info!("took over jaunt's daemon");
            // Hooks and CLI calls from jaunt's binary still dial the old
            // socket until the hooks are reinstalled.
            let _ = std::fs::remove_file(&legacy);
            if let Err(e) = std::os::unix::fs::symlink(socket, &legacy) {
                tracing::warn!("cannot link {}: {e}", legacy.display());
            }
            // The launchd agent belongs to the default data folder; a daemon
            // with its own (tests, e2e) leaves the user's agents alone.
            let custom = std::env::var_os("MOONLET_HOME").is_some() || std::env::var_os("JAUNT_HOME").is_some();
            if !custom && let Err(e) = crate::service::replace_jaunt_agent() {
                tracing::warn!("cannot replace jaunt's launchd agent: {e:#}");
            }
            true
        }
        Err(e) => {
            tracing::warn!("cannot take over jaunt's daemon: {e:#}");
            false
        }
    }
}

/// Variables that describe the capturing shell, not the user's environment.
const SKIP: &[&str] = &[
    "PWD",
    "OLDPWD",
    "SHLVL",
    "_",
    "TERM",
    "TERM_PROGRAM",
    "TERM_PROGRAM_VERSION",
    "COLORTERM",
    "PS1",
    "MOONLET_TERMINAL_ID",
    "MOONLET_SESSION",
    // Set in terminals jaunt opened (X27).
    "JAUNT_TERMINAL_ID",
    "JAUNT_SESSION",
];

/// Variables passed from the daemon's own environment into the login shell
/// that builds the terminals' environment. Everything else (tokens and session
/// markers of whatever process started the daemon, e.g. an agent) stays out.
const PASSTHROUGH: &[&str] = &[
    "HOME",
    "USER",
    "LOGNAME",
    "SHELL",
    "TMPDIR",
    "LANG",
    "SSH_AUTH_SOCK",
    "DISPLAY",
    "XDG_RUNTIME_DIR",
    "__CF_USER_TEXT_ENCODING",
];

pub fn passthrough(vars: impl Iterator<Item = (String, String)>) -> BTreeMap<String, String> {
    vars.filter(|(k, _)| PASSTHROUGH.contains(&k.as_str()) || k.starts_with("LC_"))
        .collect()
}

/// How long the login shell has to print its environment: rc files that load
/// nvm or rvm can take several seconds on a cold start.
const CAPTURE_WAIT: Duration = Duration::from_secs(20);

/// The PATH the login shell starts from: it builds the user's own on top.
const SYSTEM_PATH: &str = "/usr/local/bin:/usr/bin:/bin:/usr/sbin:/sbin";

/// The PATH terminals and agents get when the login shell cannot tell: the
/// daemon's inherited one first (after an upgrade, the login PATH the old
/// daemon captured), then the system folders and the usual install folders
/// (`~/.local/bin` for Claude, Homebrew) it lacks, so `claude` and `git`
/// are still found.
fn fallback_path(inherited: Option<&str>, home: Option<&str>) -> String {
    let local = home.map(|h| format!("{}/.local/bin", h.trim_end_matches('/')));
    let mut dirs: Vec<&str> = Vec::new();
    let extra = SYSTEM_PATH.split(':').chain(local.as_deref()).chain(["/opt/homebrew/bin"]);
    for dir in inherited.unwrap_or_default().split(':').chain(extra) {
        if !dir.is_empty() && !dirs.contains(&dir) {
            dirs.push(dir);
        }
    }
    dirs.join(":")
}

/// What one run of the login shell gave.
struct Capture {
    env: BTreeMap<String, String>,
    /// It printed nothing within `CAPTURE_WAIT`. Any other failure (the
    /// shell would not start, exited or errored) came at once.
    timed_out: bool,
}

/// Runs the login shell from a clean environment to read what the user's
/// terminals should get (PATH from `.zprofile`, nvm, Homebrew…). Only the
/// daemon calls this, at start and at an upgrade, and so only it writes the
/// saved PATH.
pub fn login_environment() -> BTreeMap<String, String> {
    let barred = barred_folders();
    let inherited = std::env::var("PATH").ok();
    login_environment_with(&saved_path_file(), inherited.as_deref(), &barred, capture_login_environment)
}

/// Where the last good login PATH is kept.
fn saved_path_file() -> std::path::PathBuf {
    moonlet_core::paths::home().join("login-path")
}

/// The login environment, from `capture`. A capture that fails at once is
/// tried once more; one that timed out is not, so a shell that hangs costs
/// `CAPTURE_WAIT` and no more. A good capture is the answer, and its PATH is
/// saved. Only when both fail, the PATH is, in this order: the daemon's
/// `inherited` one when it has anything beyond the bare system folders,
/// else the one saved from a good capture (`saved`, minus the folders
/// `barred` or others can write), else the fallback PATH.
fn login_environment_with(
    saved: &Path,
    inherited: Option<&str>,
    barred: &[std::path::PathBuf],
    mut capture: impl FnMut() -> Capture,
) -> BTreeMap<String, String> {
    let mut got = capture();
    if !learned_path(&got.env) && !got.timed_out {
        tracing::warn!("no PATH from the login shell; trying once more");
        got = capture();
    }
    let mut env = got.env;
    if learned_path(&env) {
        // The next start whose login shell cannot answer in time uses it.
        if let Err(e) = save_path(saved, &env["PATH"]) {
            tracing::warn!("cannot save the login PATH to {}: {e}", saved.display());
        }
        return env;
    }
    let home = env.get("HOME").map(String::as_str);
    // The inherited PATH is used as the daemon got it, less the folders that
    // belong to a project or to temporary files: they can come first when
    // the daemon was started from a project's shell. This prevents that
    // accident; it is not a limit on what a process of the same user can do.
    let inherited = inherited.map(|p| keep_places(p, barred)).filter(|p| !p.is_empty());
    let inherited = inherited.as_deref();
    let (path, source) = match inherited.filter(|p| !bare(p, home)) {
        Some(p) => (p.to_string(), Source::Inherited),
        None => match saved_path(saved, barred) {
            Some(p) => (p, Source::Saved),
            None => (fallback_path(inherited, home), Source::Fallback),
        },
    };
    tracing::warn!("{}", warning(source, saved, &path));
    env.insert("PATH".into(), path);
    env
}

/// Where a PATH came from when the login shell could not give one.
#[derive(Clone, Copy, PartialEq, Debug)]
enum Source {
    Inherited,
    Saved,
    Fallback,
}

/// What the log says of the PATH used. The saved one is named by its file
/// and never printed: the file is read back, not trusted blind.
fn warning(source: Source, saved: &Path, path: &str) -> String {
    let head = "no PATH from the login shell; terminals and agents use";
    match source {
        Source::Saved => format!("{head} the PATH saved in {}", saved.display()),
        Source::Inherited => format!("{head} the PATH the daemon inherited: {path}"),
        Source::Fallback => format!("{head} the fallback PATH: {path}"),
    }
}

/// Whether `path` has no folder beyond the bare ones: the system folders
/// and the usual install folders `fallback_path` adds. A daemon started by
/// launchd inherits such a PATH, and so does one a daemon that fell back
/// started.
fn bare(path: &str, home: Option<&str>) -> bool {
    let local = home.map(|h| format!("{}/.local/bin", h.trim_end_matches('/')));
    path.split(':')
        .filter(|d| !d.is_empty())
        .all(|d| SYSTEM_PATH.split(':').chain(local.as_deref()).chain(["/opt/homebrew/bin"]).any(|b| b == d))
}

/// Whether `env` has a PATH the login shell built: the one it was started
/// with (a shell whose rc files failed before they added anything) is not.
fn learned_path(env: &BTreeMap<String, String>) -> bool {
    env.get("PATH").is_some_and(|p| p != SYSTEM_PATH)
}

/// Keeps `path`, whole or not at all, for `0600` (nothing follows a link at
/// `file`: the rename replaces it).
fn save_path(file: &Path, path: &str) -> std::io::Result<()> {
    if let Some(dir) = file.parent() {
        std::fs::create_dir_all(dir)?;
    }
    moonlet_core::paths::write_whole(file, path.as_bytes(), 0o600)
}

/// The longest saved PATH read, in bytes.
const SAVED_PATH_MAX: u64 = 64 * 1024;

/// The PATH `file` keeps, when it is a regular file of this user's that
/// no one else can write, with the folders left out that [`folder_ok`]
/// refuses. The file is opened once, never through a link, and what is
/// checked is what is read. `None` when nothing usable is left.
fn saved_path(file: &Path, barred: &[std::path::PathBuf]) -> Option<String> {
    use std::io::Read;
    use std::os::unix::fs::{MetadataExt, OpenOptionsExt};
    let reject = |why: &str| {
        tracing::warn!("not using {}: {why}", file.display());
        None
    };
    // NONBLOCK: a pipe put at the name is refused below, not waited on.
    let opened = std::fs::OpenOptions::new()
        .read(true)
        .custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK)
        .open(file);
    let mut f = match opened {
        Ok(f) => f,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return None,
        Err(e) => return reject(&format!("cannot open it, or it is a link ({e})")),
    };
    let meta = f.metadata().ok()?;
    if !meta.file_type().is_file() {
        return reject("not a regular file");
    }
    // SAFETY: getuid cannot fail.
    if meta.uid() != unsafe { libc::getuid() } {
        return reject("owned by another user");
    }
    if meta.mode() & 0o022 != 0 {
        return reject("others can write it");
    }
    let mut text = String::new();
    if let Err(e) = f.by_ref().take(SAVED_PATH_MAX + 1).read_to_string(&mut text) {
        return reject(&format!("cannot read it ({e})"));
    }
    if text.len() as u64 > SAVED_PATH_MAX {
        return reject("too long for a PATH");
    }
    let text = text.trim();
    if text.is_empty() || text.contains(['\n', '\0']) {
        return reject("not a PATH");
    }
    // The folders that fail are left out, the rest kept in their order.
    let all: Vec<&str> = text.split(':').collect();
    let kept: Vec<&str> = all.iter().copied().filter(|d| folder_ok(d, barred)).collect();
    if kept.len() < all.len() {
        tracing::warn!("{} of the {} folders in {} are left out", all.len() - kept.len(), all.len(), file.display());
    }
    if kept.is_empty() {
        return reject("no folder of it can be trusted");
    }
    Some(kept.join(":"))
}

/// `dir` as a folder of a PATH, less the places it must not be: an absolute
/// folder that exists, outside every one of `barred` (a worktree, a
/// project's checkout, a temporary folder) and without a `node_modules` in
/// it. Links are followed first, so a link into one of them is out too.
/// `None` when it fails; else the folder with its links followed.
fn resolved_place(dir: &str, barred: &[std::path::PathBuf]) -> Option<std::path::PathBuf> {
    if !dir.starts_with('/') {
        return None;
    }
    let real = std::fs::canonicalize(dir).ok()?;
    let out = real.components().any(|c| c.as_os_str() == "node_modules") || barred.iter().any(|b| real.starts_with(b));
    (!out).then_some(real)
}

/// `path` without the entries that fail [`resolved_place`].
fn keep_places(path: &str, barred: &[std::path::PathBuf]) -> String {
    path.split(':').filter(|d| resolved_place(d, barred).is_some()).collect::<Vec<_>>().join(":")
}

/// Whether `dir` may be in the saved PATH: [`resolved_place`], and owned by
/// root or this user, with no write for others, and none for the group
/// unless [`write_bits_ok`] allows it.
fn folder_ok(dir: &str, barred: &[std::path::PathBuf]) -> bool {
    use std::os::unix::fs::MetadataExt;
    let Some(real) = resolved_place(dir, barred) else { return false };
    let Ok(meta) = std::fs::metadata(&real) else { return false };
    // SAFETY: getuid cannot fail.
    let owner_ok = meta.uid() == 0 || meta.uid() == unsafe { libc::getuid() };
    meta.is_dir() && owner_ok && write_bits_ok(meta.mode(), meta.gid())
}

/// Whether a folder with these write bits and group may be in a PATH: no
/// write for others, and none for the group, except on macOS for `admin`
/// (gid 80), the group of Homebrew's folders there.
fn write_bits_ok(mode: u32, gid: u32) -> bool {
    const ADMIN: u32 = 80;
    mode & 0o002 == 0 && (mode & 0o020 == 0 || (cfg!(target_os = "macos") && gid == ADMIN))
}

/// The folders that belong to projects or to temporary files: the worktrees
/// moonlet makes, every project's checkout and session folder in the state
/// file (but not a folder that holds the user's home), and the temporary
/// folders.
fn barred_folders() -> Vec<std::path::PathBuf> {
    let user_home = std::env::var_os("HOME").map(std::path::PathBuf::from).unwrap_or_default();
    barred_in(&moonlet_core::paths::home(), &user_home, &std::env::temp_dir(), &moonlet_core::paths::state_file())
}

fn barred_in(home: &Path, user_home: &Path, temp: &Path, state: &Path) -> Vec<std::path::PathBuf> {
    let mut roots = vec![home.join("worktrees"), temp.to_path_buf()];
    roots.extend(["/tmp", "/var/tmp", "/private/tmp", "/private/var/tmp", "/var/folders", "/private/var/folders"].map(Into::into));
    // A project registered at the home folder, or above it, would bar every
    // tool in it: it is a place to work from, not a checkout to keep out.
    roots.extend(checkouts(state).into_iter().filter(|c| !user_home.starts_with(c)));
    // Compared with canonical folders, so a link to one cannot get round it.
    roots.into_iter().map(|r| std::fs::canonicalize(&r).unwrap_or(r)).collect()
}

/// The folders of the projects and sessions `state` (moonlet's state file)
/// names.
fn checkouts(state: &Path) -> Vec<std::path::PathBuf> {
    let Ok(bytes) = std::fs::read(state) else { return Vec::new() };
    let Ok(json) = serde_json::from_slice::<serde_json::Value>(&bytes) else { return Vec::new() };
    ["projects", "sessions"]
        .iter()
        .filter_map(|k| json.get(k)?.as_array())
        .flatten()
        .filter_map(|e| e.get("path")?.as_str())
        .filter(|p| p.starts_with('/'))
        .map(Into::into)
        .collect()
}

/// The login shell's environment, without a PATH when the shell did not
/// print one, and whether it was `CAPTURE_WAIT` it did not print in.
fn capture_login_environment() -> Capture {
    let mut base = passthrough(std::env::vars());
    let shell = moonlet_core::pty::user_shell();
    base.entry("SHELL".into()).or_insert_with(|| shell.clone());
    let child = Command::new(&shell)
        .original_open_files()
        .args(["-l", "-i", "-c", "/usr/bin/env -0"])
        .env_clear()
        .envs(&base)
        .env("PATH", SYSTEM_PATH)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn();
    let Ok(mut child) = child else {
        tracing::warn!("cannot run the login shell {shell}");
        return Capture { env: base, timed_out: false };
    };
    let (tx, rx) = std::sync::mpsc::channel();
    let stdout = child.stdout.take();
    std::thread::spawn(move || {
        use std::io::Read;
        let mut buf = Vec::new();
        if let Some(mut out) = stdout {
            let _ = out.read_to_end(&mut buf);
        }
        let _ = tx.send(buf);
    });
    let mut env = base.clone();
    let mut timed_out = false;
    match rx.recv_timeout(CAPTURE_WAIT) {
        Ok(buf) => {
            let _ = child.wait();
            for entry in buf.split(|b| *b == 0) {
                let entry = String::from_utf8_lossy(entry);
                if let Some((k, v)) = entry.split_once('=')
                    && !k.is_empty()
                {
                    env.insert(k.to_string(), v.to_string());
                }
            }
        }
        Err(_) => {
            tracing::warn!("login shell did not print its environment in time");
            timed_out = true;
            let _ = child.kill();
            // Reaped, so a start that waits twice leaves no shell behind.
            let _ = child.wait();
        }
    }
    for k in SKIP {
        env.remove(*k);
    }
    Capture { env, timed_out }
}

#[cfg(test)]
mod tests {
    #[test]
    fn fallback_path_keeps_the_inherited_path_after_an_upgrade() {
        // A daemon started by the old one during an upgrade inherits the
        // login PATH that daemon captured.
        let path = super::fallback_path(Some("/Users/me/.local/bin:/opt/homebrew/bin:/usr/bin:/bin"), Some("/Users/me"));
        assert_eq!(path, "/Users/me/.local/bin:/opt/homebrew/bin:/usr/bin:/bin:/usr/local/bin:/usr/sbin:/sbin");
    }

    #[test]
    fn fallback_path_adds_the_usual_install_folders_to_launchds_path() {
        let path = super::fallback_path(Some("/usr/bin:/bin:/usr/sbin:/sbin"), Some("/Users/me"));
        assert_eq!(path, "/usr/bin:/bin:/usr/sbin:/sbin:/usr/local/bin:/Users/me/.local/bin:/opt/homebrew/bin");
    }

    #[test]
    fn fallback_path_without_an_inherited_path_or_home() {
        assert_eq!(super::fallback_path(None, None), "/usr/local/bin:/usr/bin:/bin:/usr/sbin:/sbin:/opt/homebrew/bin");
    }

    use std::collections::BTreeMap;
    use std::os::unix::fs::PermissionsExt;
    use std::path::{Path, PathBuf};

    use super::Capture;

    /// The PATH launchd gives a process, and the one a daemon that fell back
    /// started: nothing beyond the bare folders.
    const LAUNCHD: &str = "/usr/bin:/bin:/usr/sbin:/sbin";
    const FELL_BACK: &str = "/usr/bin:/bin:/usr/sbin:/sbin:/usr/local/bin:/Users/me/.local/bin:/opt/homebrew/bin";
    /// What the login shell was started with.
    const START: &str = "/usr/local/bin:/usr/bin:/bin:/usr/sbin:/sbin";

    fn capture_of(path: Option<&str>, timed_out: bool) -> Capture {
        let mut env = BTreeMap::from([("HOME".to_string(), "/Users/me".to_string())]);
        if let Some(p) = path {
            env.insert("PATH".into(), p.to_string());
        }
        Capture { env, timed_out }
    }

    fn failed() -> Capture {
        capture_of(None, false)
    }

    fn make_dir(path: &Path, mode: u32) -> String {
        std::fs::create_dir_all(path).unwrap();
        std::fs::set_permissions(path, std::fs::Permissions::from_mode(mode)).unwrap();
        path.display().to_string()
    }

    fn save(file: &Path, path: &str, mode: u32) {
        std::fs::write(file, path).unwrap();
        std::fs::set_permissions(file, std::fs::Permissions::from_mode(mode)).unwrap();
    }

    /// A folder with a saved PATH of its own folders: two tools folders and
    /// the system's.
    struct Saved {
        dir: tempfile::TempDir,
        file: PathBuf,
        path: String,
    }

    fn saved() -> Saved {
        let dir = tempfile::tempdir().unwrap();
        let tools = dir.path().join("saved-tools");
        let path = format!("{}:{}:/usr/bin:/bin", make_dir(&tools.join("node/bin"), 0o755), make_dir(&tools.join("cargo/bin"), 0o755));
        let file = dir.path().join("login-path");
        save(&file, &path, 0o600);
        Saved { dir, file, path }
    }

    fn run(file: &Path, inherited: Option<&str>, capture: impl FnMut() -> Capture) -> BTreeMap<String, String> {
        super::login_environment_with(file, inherited, &[], capture)
    }

    #[test]
    fn a_failed_capture_uses_the_saved_path_when_the_inherited_one_is_bare() {
        let s = saved();
        assert_eq!(run(&s.file, Some(LAUNCHD), failed)["PATH"], s.path);
        assert_eq!(run(&s.file, Some(FELL_BACK), failed)["PATH"], s.path);
        assert_eq!(run(&s.file, None, failed)["PATH"], s.path);
    }

    #[test]
    fn a_rich_inherited_path_beats_the_saved_one() {
        let s = saved();
        let d = s.dir.path();
        let inherited = format!(
            "{}:{}:/usr/bin:/bin",
            make_dir(&d.join("inherited-tools/node/bin"), 0o755),
            make_dir(&d.join("inherited-tools/cargo/bin"), 0o755)
        );
        assert_eq!(run(&s.file, Some(&inherited), failed)["PATH"], inherited);
    }

    /// A folder of the user's with `mode`, in a group that is not `admin`
    /// (a new folder takes its parent's group).
    fn make_dir_in_my_group(path: &Path, mode: u32) -> String {
        let made = make_dir(path, mode);
        // SAFETY: getgid cannot fail.
        std::os::unix::fs::chown(path, None, Some(unsafe { libc::getgid() })).unwrap();
        std::fs::set_permissions(path, std::fs::Permissions::from_mode(mode)).unwrap();
        made
    }

    /// Folders for the inherited PATH tests: a checkout (barred), a
    /// `node_modules` inside and outside it, and two good folders.
    struct Places {
        dir: tempfile::TempDir,
        work: PathBuf,
        in_work: String,
        in_nm: String,
        elsewhere_nm: String,
        good: String,
        other: String,
    }

    fn places() -> Places {
        let dir = tempfile::tempdir().unwrap();
        let d = std::fs::canonicalize(dir.path()).unwrap();
        let work = d.join("work");
        Places {
            in_work: make_dir(&work.join("bin"), 0o755),
            in_nm: make_dir(&work.join("node_modules/.bin"), 0o755),
            elsewhere_nm: make_dir(&d.join("other/node_modules/.bin"), 0o755),
            good: make_dir(&d.join("tools/node/bin"), 0o755),
            other: make_dir(&d.join("tools/cargo/bin"), 0o755),
            work,
            dir,
        }
    }

    #[test]
    fn an_inherited_path_loses_empty_relative_missing_barred_and_node_modules_folders_and_nothing_else() {
        let (s, p) = (saved(), places());
        let inherited = format!(
            "{}::relative/bin:./bin:{}/missing:{}:{}:{}:{}:/usr/bin",
            p.good, p.dir.path().display(), p.in_work, p.in_nm, p.elsewhere_nm, p.other
        );
        let env = super::login_environment_with(&s.file, Some(&inherited), &[p.work.clone()], failed);
        assert_eq!(env["PATH"], format!("{}:{}:/usr/bin", p.good, p.other));
    }

    #[test]
    fn a_link_into_a_barred_folder_is_left_out_of_the_inherited_path() {
        let (s, p) = (saved(), places());
        let link = p.dir.path().join("link");
        std::os::unix::fs::symlink(&p.in_work, &link).unwrap();
        let inherited = format!("{}:{}:/usr/bin", link.display(), p.good);
        let env = super::login_environment_with(&s.file, Some(&inherited), &[p.work.clone()], failed);
        assert_eq!(env["PATH"], format!("{}:/usr/bin", p.good));
    }

    #[test]
    fn an_inherited_folder_a_group_can_write_stays() {
        let (s, p) = (saved(), places());
        let group = make_dir_in_my_group(&p.dir.path().join("group-writable"), 0o775);
        let inherited = format!("{group}:{}:/usr/bin", p.good);
        let env = super::login_environment_with(&s.file, Some(&inherited), &[p.work.clone()], failed);
        assert_eq!(env["PATH"], inherited);
    }

    #[test]
    fn an_inherited_path_that_is_bare_once_filtered_gives_the_saved_one() {
        let (s, p) = (saved(), places());
        let inherited = format!("{}:{}:/usr/bin:/bin", p.in_nm, p.in_work);
        let env = super::login_environment_with(&s.file, Some(&inherited), &[p.work.clone()], failed);
        assert_eq!(env["PATH"], s.path);
    }

    #[test]
    fn the_fallback_path_does_not_bring_a_dropped_folder_back() {
        let (s, p) = (saved(), places());
        let none = s.dir.path().join("none");
        let inherited = format!("{}:{}:/usr/bin", p.in_work, p.in_nm);
        let env = super::login_environment_with(&none, Some(&inherited), &[p.work.clone()], failed);
        assert_eq!(env["PATH"], "/usr/bin:/usr/local/bin:/bin:/usr/sbin:/sbin:/Users/me/.local/bin:/opt/homebrew/bin");
    }

    #[test]
    fn group_write_is_allowed_only_for_admin_on_macos() {
        const ADMIN: u32 = 80;
        const STAFF: u32 = 20;
        assert!(super::write_bits_ok(0o755, STAFF));
        assert!(super::write_bits_ok(0o755, ADMIN));
        assert!(!super::write_bits_ok(0o775, STAFF));
        assert!(!super::write_bits_ok(0o777, ADMIN));
        assert!(!super::write_bits_ok(0o757, ADMIN));
        assert!(!super::write_bits_ok(0o777, STAFF));
        // Homebrew's folders on a Mac; Linux has no such group.
        assert_eq!(super::write_bits_ok(0o775, ADMIN), cfg!(target_os = "macos"));
    }

    #[test]
    fn a_bare_inherited_path_and_a_saved_file_that_cannot_be_used_gives_the_fallback_path() {
        let s = saved();
        std::fs::set_permissions(&s.file, std::fs::Permissions::from_mode(0o660)).unwrap();
        assert_eq!(run(&s.file, Some(LAUNCHD), failed)["PATH"], FELL_BACK);
        // No file at all, as on a first start.
        let none = s.dir.path().join("none");
        assert_eq!(run(&none, Some(LAUNCHD), failed)["PATH"], FELL_BACK);
    }

    #[test]
    fn a_capture_that_fails_at_once_is_tried_again() {
        let s = saved();
        let mut calls = 0;
        let env = run(&s.file, Some(LAUNCHD), || {
            calls += 1;
            if calls == 2 { capture_of(Some("/second/bin:/usr/bin"), false) } else { failed() }
        });
        assert_eq!((calls, env["PATH"].as_str()), (2, "/second/bin:/usr/bin"));
    }

    #[test]
    fn a_capture_that_timed_out_is_not_tried_again() {
        let s = saved();
        let mut calls = 0;
        let env = run(&s.file, Some(LAUNCHD), || {
            calls += 1;
            capture_of(None, true)
        });
        assert_eq!((calls, env["PATH"].as_str()), (1, s.path.as_str()));
    }

    #[test]
    fn a_retry_that_times_out_is_the_last() {
        let s = saved();
        let mut calls = 0;
        let env = run(&s.file, Some(LAUNCHD), || {
            calls += 1;
            capture_of(None, calls == 2)
        });
        assert_eq!((calls, env["PATH"].as_str()), (2, s.path.as_str()));
    }

    #[test]
    fn a_capture_that_only_echoes_the_start_path_is_not_a_good_one() {
        // The shell failed in its rc files before it added anything: what
        // it prints is the PATH it was started with. It came at once, so it
        // is tried again.
        let s = saved();
        let mut calls = 0;
        let env = run(&s.file, Some(LAUNCHD), || {
            calls += 1;
            capture_of(Some(START), false)
        });
        assert_eq!((calls, env["PATH"].as_str()), (2, s.path.as_str()));
        assert_eq!(std::fs::read_to_string(&s.file).unwrap(), s.path);
    }

    #[test]
    fn a_good_capture_replaces_the_saved_path_and_keeps_it_private() {
        let s = saved();
        std::fs::set_permissions(&s.file, std::fs::Permissions::from_mode(0o644)).unwrap();
        let env = run(&s.file, Some(LAUNCHD), || capture_of(Some("/good/bin:/usr/bin"), false));
        assert_eq!(env["PATH"], "/good/bin:/usr/bin");
        assert_eq!(std::fs::read_to_string(&s.file).unwrap().trim_end(), "/good/bin:/usr/bin");
        assert_eq!(std::fs::metadata(&s.file).unwrap().permissions().mode() & 0o777, 0o600);
    }

    #[test]
    fn a_good_capture_is_never_merged_with_the_saved_path() {
        let s = saved();
        let env = run(&s.file, Some("/Users/me/.nvm/bin:/usr/bin"), || capture_of(Some("/good/bin:/usr/bin"), false));
        assert_eq!(env["PATH"], "/good/bin:/usr/bin");
        assert!(!env["PATH"].contains("saved-tools"));
    }

    #[test]
    fn a_link_at_the_saved_path_is_neither_used_nor_written_through() {
        let s = saved();
        let (target, link) = (s.dir.path().join("elsewhere"), s.dir.path().join("link"));
        save(&target, &s.path, 0o600);
        std::os::unix::fs::symlink(&target, &link).unwrap();
        let env = run(&link, Some(LAUNCHD), failed);
        assert_eq!(env["PATH"], FELL_BACK);
        let env = run(&link, Some(LAUNCHD), || capture_of(Some("/new/bin:/usr/bin"), false));
        assert_eq!(env["PATH"], "/new/bin:/usr/bin");
        assert_eq!(std::fs::read_to_string(&target).unwrap(), s.path);
        assert!(!std::fs::symlink_metadata(&link).unwrap().file_type().is_symlink());
    }

    #[test]
    fn a_pipe_at_the_saved_path_is_not_waited_on() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("login-path");
        let name = std::ffi::CString::new(file.to_str().unwrap()).unwrap();
        // SAFETY: a valid C string and a mode.
        assert_eq!(unsafe { libc::mkfifo(name.as_ptr(), 0o600) }, 0);
        assert_eq!(run(&file, Some(LAUNCHD), failed)["PATH"], FELL_BACK);
    }

    #[test]
    fn a_file_others_can_write_is_not_used() {
        let s = saved();
        for mode in [0o660, 0o606, 0o666] {
            std::fs::set_permissions(&s.file, std::fs::Permissions::from_mode(mode)).unwrap();
            assert_eq!(run(&s.file, Some(LAUNCHD), failed)["PATH"], FELL_BACK, "{mode:o}");
        }
    }

    #[test]
    fn a_saved_path_over_the_size_limit_is_not_used() {
        let s = saved();
        save(&s.file, &format!("{}:{}", s.path, "/usr/bin:".repeat(10_000)), 0o600);
        assert_eq!(run(&s.file, Some(LAUNCHD), failed)["PATH"], FELL_BACK);
    }

    #[test]
    fn a_saved_path_leaves_out_folders_others_can_write() {
        let s = saved();
        let d = s.dir.path();
        let (group, world) = (make_dir_in_my_group(&d.join("group"), 0o775), make_dir(&d.join("world"), 0o777));
        let good = make_dir(&d.join("saved-tools/good"), 0o755);
        save(&s.file, &format!("{group}:{good}:{world}:/usr/bin"), 0o600);
        assert_eq!(run(&s.file, Some(LAUNCHD), failed)["PATH"], format!("{good}:/usr/bin"));
    }

    #[test]
    fn a_saved_path_leaves_out_worktrees_checkouts_temp_folders_and_node_modules() {
        let s = saved();
        let d = std::fs::canonicalize(s.dir.path()).unwrap();
        let (work, temp) = (d.join("work"), d.join("temp"));
        let in_work = make_dir(&work.join("bin"), 0o755);
        let nm = make_dir(&work.join("node_modules/.bin"), 0o755);
        let elsewhere_nm = make_dir(&d.join("other/node_modules/.bin"), 0o755);
        let in_temp = make_dir(&temp.join("tools"), 0o755);
        let good = make_dir(&d.join("saved-tools/good"), 0o755);
        save(&s.file, &format!("{in_work}:{nm}:{elsewhere_nm}:{in_temp}:{good}:/usr/bin"), 0o600);
        let barred = [work, temp];
        let env = super::login_environment_with(&s.file, Some(LAUNCHD), &barred, failed);
        assert_eq!(env["PATH"], format!("{good}:/usr/bin"));
    }

    #[test]
    fn a_link_to_a_barred_folder_is_left_out() {
        let s = saved();
        let d = std::fs::canonicalize(s.dir.path()).unwrap();
        let work = d.join("work");
        let inside = make_dir(&work.join("bin"), 0o755);
        let link = d.join("link");
        std::os::unix::fs::symlink(&inside, &link).unwrap();
        let good = make_dir(&d.join("saved-tools/good"), 0o755);
        save(&s.file, &format!("{}:{good}", link.display()), 0o600);
        let env = super::login_environment_with(&s.file, Some(LAUNCHD), &[work], failed);
        assert_eq!(env["PATH"], good);
    }

    #[test]
    fn a_saved_path_leaves_out_empty_relative_and_missing_folders() {
        let s = saved();
        let good = make_dir(&s.dir.path().join("saved-tools/good"), 0o755);
        save(&s.file, &format!(":relative/bin:./bin:{}/missing::{good}:", s.dir.path().display()), 0o600);
        assert_eq!(run(&s.file, Some(LAUNCHD), failed)["PATH"], good);
    }

    #[test]
    fn a_saved_path_with_no_folder_to_trust_is_not_used() {
        let s = saved();
        let world = make_dir(&s.dir.path().join("world"), 0o777);
        save(&s.file, &format!("{world}:relative/bin"), 0o600);
        assert_eq!(run(&s.file, Some(LAUNCHD), failed)["PATH"], FELL_BACK);
    }

    #[test]
    fn the_log_names_the_saved_file_and_never_prints_its_path() {
        let file = Path::new("/Users/me/.moonlet/login-path");
        let path = "/Users/me/secret-tools/bin:/usr/bin";
        let said = super::warning(super::Source::Saved, file, path);
        assert_eq!(said, "no PATH from the login shell; terminals and agents use the PATH saved in /Users/me/.moonlet/login-path");
        assert!(!said.contains("secret-tools"));
        assert_eq!(
            super::warning(super::Source::Inherited, file, path),
            "no PATH from the login shell; terminals and agents use the PATH the daemon inherited: /Users/me/secret-tools/bin:/usr/bin"
        );
        assert_eq!(
            super::warning(super::Source::Fallback, file, "/usr/bin"),
            "no PATH from the login shell; terminals and agents use the fallback PATH: /usr/bin"
        );
    }

    #[test]
    fn barred_folders_are_the_worktrees_the_checkouts_and_the_temp_folders() {
        let dir = tempfile::tempdir().unwrap();
        let state = dir.path().join("state.json");
        // The shape of moonlet's state file: projects and sessions with paths.
        std::fs::write(
            &state,
            r#"{"version":9,"projects":[{"id":"p1","name":"shop","path":"/Users/me/src/shop","base_branch":"main"}],"sessions":[{"id":"s1","path":"/Users/me/.moonlet/worktrees/shop/fix-cart"},{"id":"s2","path":"relative"}]}"#,
        )
        .unwrap();
        let barred = super::barred_in(Path::new("/Users/me/.moonlet"), Path::new("/Users/me"), Path::new("/var/folders/ab/T"), &state);
        for want in ["/Users/me/.moonlet/worktrees", "/Users/me/src/shop", "/Users/me/.moonlet/worktrees/shop/fix-cart"] {
            assert!(barred.contains(&PathBuf::from(want)), "{want} in {barred:?}");
        }
        assert!(barred.iter().any(|b| b.ends_with("tmp")), "{barred:?}");
        assert!(!barred.iter().any(|b| b.ends_with("relative")), "{barred:?}");
        // No state file, nothing from it.
        assert!(super::barred_in(Path::new("/h"), Path::new("/Users/me"), Path::new("/t"), &dir.path().join("none")).len() >= 2);
    }

    #[test]
    fn a_project_at_the_users_home_or_above_does_not_bar_the_tools_in_it() {
        let dir = tempfile::tempdir().unwrap();
        let state = dir.path().join("state.json");
        std::fs::write(
            &state,
            r#"{"projects":[{"path":"/Users/me"},{"path":"/Users"},{"path":"/Users/me/src/shop"}],"sessions":[]}"#,
        )
        .unwrap();
        let barred = super::barred_in(Path::new("/Users/me/.moonlet"), Path::new("/Users/me"), Path::new("/t"), &state);
        assert!(barred.contains(&PathBuf::from("/Users/me/src/shop")), "{barred:?}");
        assert!(!barred.contains(&PathBuf::from("/Users/me")) && !barred.contains(&PathBuf::from("/Users")), "{barred:?}");
    }

    #[test]
    fn bare_means_nothing_beyond_the_system_and_install_folders() {
        for bare in ["", LAUNCHD, FELL_BACK, "/usr/bin::/bin"] {
            assert!(super::bare(bare, Some("/Users/me")), "{bare}");
        }
        for rich in ["/Users/me/.nvm/bin:/usr/bin", "/usr/bin:/Users/other/.local/bin", "/opt/homebrew/opt/rustup/bin"] {
            assert!(!super::bare(rich, Some("/Users/me")), "{rich}");
        }
    }

    #[test]
    fn passthrough_keeps_only_safe_basics() {
        let vars = [
            ("HOME", "/Users/me"),
            ("SSH_AUTH_SOCK", "/tmp/agent"),
            ("LC_CTYPE", "UTF-8"),
            ("CLAUDE_CODE_MESSAGING_TOKEN", "secret"),
            ("CLAUDECODE", "1"),
            ("AWS_SECRET_ACCESS_KEY", "x"),
        ]
        .map(|(k, v)| (k.to_string(), v.to_string()));
        let kept = super::passthrough(vars.into_iter());
        assert_eq!(
            kept.keys().cloned().collect::<Vec<_>>(),
            vec!["HOME", "LC_CTYPE", "SSH_AUTH_SOCK"]
        );
    }
}
