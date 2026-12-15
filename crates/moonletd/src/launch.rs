//! Starting the daemon detached from its caller, and capturing the user's
//! login environment so PTYs and git see the same PATH as a terminal would.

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

/// Runs the login shell once, from a clean environment, to read what the
/// user's terminals should get (PATH from `.zprofile`, nvm, Homebrew…).
pub fn login_environment() -> BTreeMap<String, String> {
    login_environment_with(&saved_path_file(), capture_login_environment)
}

/// Where the last good login PATH is kept.
fn saved_path_file() -> std::path::PathBuf {
    moonlet_core::paths::home().join("login-path")
}

fn login_environment_with(
    saved: &Path,
    mut capture: impl FnMut() -> BTreeMap<String, String>,
) -> BTreeMap<String, String> {
    let mut env = capture();
    if !learned_path(&env) {
        tracing::warn!("no PATH from the login shell; trying once more");
        env = capture();
    }
    if learned_path(&env) {
        // The next start whose login shell cannot answer in time uses it.
        if let Err(e) = save_path(saved, &env["PATH"]) {
            tracing::warn!("cannot save the login PATH to {}: {e}", saved.display());
        }
        return env;
    }
    let (path, from) = match saved_path(saved) {
        Some(path) => (path, "the PATH saved from the last good capture"),
        None => (
            fallback_path(std::env::var("PATH").ok().as_deref(), env.get("HOME").map(String::as_str)),
            "the fallback PATH",
        ),
    };
    tracing::warn!(%path, "no PATH from the login shell; terminals and agents use {from}");
    env.insert("PATH".into(), path);
    env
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
/// nobody else can write: a PATH any other user could change would put
/// their programs in front of everything the daemon runs. The file is
/// opened once, never through a link, and what is checked is what is read.
fn saved_path(file: &Path) -> Option<String> {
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
    let path = text.trim();
    // An empty entry means the current folder, a relative one a folder
    // that depends on where a command runs.
    if path.is_empty() || path.contains(['\n', '\0']) || !path.split(':').all(|d| d.starts_with('/')) {
        return reject("not a PATH of absolute folders");
    }
    Some(path.to_string())
}

/// The login shell's environment, without a PATH when the shell did not
/// print one in `CAPTURE_WAIT`.
fn capture_login_environment() -> BTreeMap<String, String> {
    let mut base = passthrough(std::env::vars());
    let shell = moonlet_core::pty::user_shell();
    base.entry("SHELL".into()).or_insert_with(|| shell.clone());
    let child = Command::new(&shell)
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
        return base;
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
            let _ = child.kill();
            // Reaped, so a start that waits twice leaves no shell behind.
            let _ = child.wait();
        }
    }
    for k in SKIP {
        env.remove(*k);
    }
    env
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

    const NVM: &str = "/Users/me/saved-tools/node/v26.12.1/bin:/opt/homebrew/opt/rustup/bin:/usr/bin:/bin";

    fn env_with(path: Option<&str>) -> std::collections::BTreeMap<String, String> {
        let mut env = std::collections::BTreeMap::from([("HOME".to_string(), "/Users/me".to_string())]);
        if let Some(p) = path {
            env.insert("PATH".into(), p.to_string());
        }
        env
    }

    fn save(file: &std::path::Path, path: &str, mode: u32) {
        use std::os::unix::fs::PermissionsExt;
        std::fs::write(file, path).unwrap();
        std::fs::set_permissions(file, std::fs::Permissions::from_mode(mode)).unwrap();
    }

    #[test]
    fn a_failed_capture_uses_the_saved_path() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("login-path");
        save(&file, NVM, 0o600);
        let env = super::login_environment_with(&file, || env_with(None));
        assert_eq!(env["PATH"], NVM);
    }

    #[test]
    fn a_capture_that_fails_once_is_tried_again() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("login-path");
        let mut calls = 0;
        let env = super::login_environment_with(&file, || {
            calls += 1;
            env_with((calls == 2).then_some(NVM))
        });
        assert_eq!((calls, env["PATH"].as_str()), (2, NVM));
    }

    #[test]
    fn a_good_capture_replaces_the_saved_path_and_keeps_it_private() {
        use std::os::unix::fs::PermissionsExt;
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("login-path");
        save(&file, "/old/bin:/usr/bin", 0o644);
        let env = super::login_environment_with(&file, || env_with(Some(NVM)));
        assert_eq!(env["PATH"], NVM);
        assert_eq!(std::fs::read_to_string(&file).unwrap().trim_end(), NVM);
        assert_eq!(std::fs::metadata(&file).unwrap().permissions().mode() & 0o777, 0o600);
    }

    #[test]
    fn a_link_at_the_saved_path_is_neither_used_nor_written_through() {
        let dir = tempfile::tempdir().unwrap();
        let (target, file) = (dir.path().join("elsewhere"), dir.path().join("login-path"));
        save(&target, NVM, 0o600);
        std::os::unix::fs::symlink(&target, &file).unwrap();
        let env = super::login_environment_with(&file, || env_with(None));
        assert!(!env["PATH"].contains("saved-tools"), "{}", env["PATH"]);
        // The fallback's own folder, from the HOME the capture reported.
        assert!(env["PATH"].split(':').any(|d| d == "/Users/me/.local/bin"), "{}", env["PATH"]);
        let env = super::login_environment_with(&file, || env_with(Some("/new/bin:/usr/bin")));
        assert_eq!(env["PATH"], "/new/bin:/usr/bin");
        assert_eq!(std::fs::read_to_string(&target).unwrap(), NVM);
        assert!(!std::fs::symlink_metadata(&file).unwrap().file_type().is_symlink());
    }

    #[test]
    fn a_pipe_at_the_saved_path_is_not_waited_on() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("login-path");
        let name = std::ffi::CString::new(file.to_str().unwrap()).unwrap();
        // SAFETY: a valid C string and a mode.
        assert_eq!(unsafe { libc::mkfifo(name.as_ptr(), 0o600) }, 0);
        let env = super::login_environment_with(&file, || env_with(None));
        assert!(env["PATH"].split(':').any(|d| d == "/Users/me/.local/bin"), "{}", env["PATH"]);
    }

    #[test]
    fn a_capture_that_only_echoes_the_start_path_is_not_a_good_one() {
        // The shell failed in its rc files before it added anything: what
        // it prints is the PATH it was started with.
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("login-path");
        save(&file, NVM, 0o600);
        let mut calls = 0;
        let env = super::login_environment_with(&file, || {
            calls += 1;
            env_with(Some("/usr/local/bin:/usr/bin:/bin:/usr/sbin:/sbin"))
        });
        assert_eq!((calls, env["PATH"].as_str()), (2, NVM));
        assert_eq!(std::fs::read_to_string(&file).unwrap(), NVM);
    }

    #[test]
    fn a_saved_path_with_an_empty_or_relative_entry_is_not_used() {
        let dir = tempfile::tempdir().unwrap();
        for (i, bad) in ["/usr/bin::/bin", ":/usr/bin", "/usr/bin:", "saved-tools/bin:/usr/bin", "./saved-tools:/usr/bin"].iter().enumerate() {
            let file = dir.path().join(format!("login-path-{i}"));
            save(&file, bad, 0o600);
            let env = super::login_environment_with(&file, || env_with(None));
            assert!(!env["PATH"].contains("saved-tools") && env["PATH"] != *bad, "{bad}: {}", env["PATH"]);
        }
    }

    #[test]
    fn a_saved_path_over_the_size_limit_is_not_used() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("login-path");
        save(&file, &format!("/saved-tools/bin:{}", "/usr/bin:".repeat(10_000)), 0o600);
        let env = super::login_environment_with(&file, || env_with(None));
        assert!(!env["PATH"].contains("saved-tools"), "{}", &env["PATH"][..80]);
    }

    #[test]
    fn a_file_others_can_write_is_not_used() {
        let dir = tempfile::tempdir().unwrap();
        for mode in [0o660, 0o606, 0o666] {
            let file = dir.path().join(format!("login-path-{mode:o}"));
            save(&file, NVM, mode);
            let env = super::login_environment_with(&file, || env_with(None));
            assert!(!env["PATH"].contains("saved-tools"), "{mode:o}: {}", env["PATH"]);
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
