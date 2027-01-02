//! The daemon's open-file limit: launchd starts it with 256.

mod common;
use common::logs::KeepLogs;

use std::os::unix::net::UnixStream;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::time::Duration;

use moonlet_core::client::{Client, wait_for_socket};
use moonlet_proto::methods::{self, ChatSend, GitCommit, TerminalCreate};
use moonlet_proto::types::{DaemonInfo, TerminalInfo, TerminalKind};

/// A scratch daemon started by a shell that ran `ulimit <limit>` first.
struct Limited {
    home: tempfile::TempDir,
    socket: PathBuf,
    child: Child,
}

impl Limited {
    async fn start(limit: &str) -> Limited {
        let home = tempfile::tempdir().unwrap();
        let socket = home.path().join("run/d.sock");
        let child = moonletd(limit, "daemon", home.path(), &socket).spawn().unwrap();
        wait_for_socket(&socket, Duration::from_secs(15)).await.unwrap();
        Limited { home, socket, child }
    }

    /// What `logs/moonletd.log` says.
    fn log(&self) -> String {
        std::fs::read_to_string(self.home.path().join("logs/moonletd.log")).unwrap_or_default()
    }

    /// A connection the daemon answers, and what it says of itself.
    async fn client(&self) -> (Client, DaemonInfo) {
        answered(&self.socket, self.home.path()).await
    }
}

impl Drop for Limited {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

fn moonletd(limit: &str, verb: &str, home: &Path, socket: &Path) -> Command {
    let mut c = Command::new("/bin/bash");
    c.args(["-c", &format!("ulimit {limit} && exec \"$0\" \"$@\""), env!("CARGO_BIN_EXE_moonletd"), verb])
        .env("MOONLET_HOME", home)
        .env("MOONLET_SOCK", socket)
        .env("MOONLET_EXIT_WITH", std::process::id().to_string())
        .env("MOONLET_TEST_APP_EXE", std::env::current_exe().unwrap())
        .env("MOONLET_TAILSCALE", "/nonexistent/tailscale")
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .keep_logs(home);
    c
}

async fn answered(socket: &Path, home: &Path) -> (Client, DaemonInfo) {
    tokio::time::timeout(Duration::from_secs(20), async {
        let mut c = Client::connect_app(socket, home).await.expect("the daemon takes the connection");
        let info: DaemonInfo = c.request(methods::DAEMON_INFO, ()).await.expect("the daemon answers");
        (c, info)
    })
    .await
    .expect("the daemon answers in time")
}

#[tokio::test]
async fn the_daemon_survives_running_out_of_descriptors() {
    // Soft and hard: there is nothing to raise the limit to.
    let mut d = Limited::start("-n 64").await;
    let (_, before) = d.client().await;

    let flood: Vec<_> = (0..200).filter_map(|_| UnixStream::connect(&d.socket).ok()).collect();
    assert!(flood.len() > 64, "more connections than the daemon has room for");
    tokio::time::sleep(Duration::from_secs(1)).await;
    // Every try fails meanwhile, ten a second; the log says so once.
    assert_eq!(d.log().matches("cannot accept a connection").count(), 1, "{}", d.log());
    drop(flood);
    if let Some(status) = d.child.try_wait().unwrap() {
        panic!("the daemon ended ({status}) when flooded; its log:\n{}", d.log());
    }

    let (_, after) = d.client().await;
    assert_eq!(after.pid, before.pid, "the same daemon still serves");
}

/// A daemon made to end while serving, and what its log says afterwards.
async fn log_of_a_daemon_that_ends(how: &str) -> String {
    let home = tempfile::tempdir().unwrap();
    let socket = home.path().join("run/d.sock");
    let mut child = moonletd("-n 256", "daemon", home.path(), &socket).env("MOONLET_TEST_END_SERVING", how).spawn().unwrap();
    let status = tokio::time::timeout(Duration::from_secs(20), async {
        loop {
            if let Some(status) = child.try_wait().unwrap() {
                return status;
            }
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
    })
    .await;
    let _ = child.kill();
    assert!(!status.expect("the daemon ends").success());
    std::fs::read_to_string(home.path().join("logs/moonletd.log")).unwrap_or_default()
}

#[tokio::test]
async fn an_error_that_ends_the_daemon_is_in_its_log() {
    let log = log_of_a_daemon_that_ends("error").await;
    assert!(log.contains("ERROR moonletd: moonletd stops: the test ended it"), "{log}");
}

#[tokio::test]
async fn a_panic_that_ends_the_daemon_is_in_its_log() {
    let log = log_of_a_daemon_that_ends("panic").await;
    assert!(log.contains("ERROR moonletd: thread 'main' panicked at crates/moonletd/src/main.rs:"), "{log}");
}

#[tokio::test]
async fn a_daemon_started_with_a_low_soft_limit_serves_more_connections_than_it() {
    let d = Limited::start("-S -n 64").await;
    let mut open = Vec::new();
    for _ in 0..100 {
        open.push(d.client().await);
    }
    assert_eq!(open.len(), 100);
}

/// What the file at `path` says, once a process has written its line.
async fn line_in(path: &Path) -> String {
    tokio::time::timeout(Duration::from_secs(20), async {
        loop {
            if let Ok(text) = std::fs::read_to_string(path)
                && text.ends_with('\n')
            {
                return text.trim().to_string();
            }
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
    })
    .await
    .unwrap_or_else(|_| panic!("nothing was written to {}", path.display()))
}

/// The soft limit a new terminal's program sees.
async fn terminal_limit(c: &mut Client, dir: &Path, name: &str) -> String {
    let out = dir.join(name);
    let command = vec!["/bin/sh".into(), "-c".into(), "ulimit -S -n > \"$0\"".into(), out.display().to_string()];
    let _: TerminalInfo = c.request(methods::TERMINAL_CREATE, TerminalCreate { cwd: dir.display().to_string(), command, ..Default::default() }).await.unwrap();
    line_in(&out).await
}

#[tokio::test]
async fn a_terminal_sees_the_limit_the_daemon_was_started_with() {
    let d = Limited::start("-S -n 200").await;
    let (mut c, _) = d.client().await;
    assert_eq!(terminal_limit(&mut c, d.home.path(), "limit").await, "200");
}

#[tokio::test]
async fn a_chat_agent_sees_the_limit_the_daemon_was_started_with() {
    let user = tempfile::tempdir().unwrap();
    let env = common::agent::stand_in(user.path(), "#!/bin/sh\nulimit -S -n > \"$HOME/limit\"\nexec cat > /dev/null\n");
    let home = tempfile::tempdir().unwrap();
    let socket = home.path().join("run/d.sock");
    let child = moonletd("-S -n 200", "daemon", home.path(), &socket).envs(env).spawn().unwrap();
    wait_for_socket(&socket, Duration::from_secs(15)).await.unwrap();
    let d = Limited { home, socket, child };
    let (mut c, _) = d.client().await;
    let chat: TerminalInfo = c
        .request(methods::TERMINAL_CREATE, TerminalCreate { cwd: user.path().display().to_string(), kind: TerminalKind::Agent, agent: Some("claude".into()), chat: true, ..Default::default() })
        .await
        .unwrap();
    let _: serde_json::Value = c.request(methods::CHAT_SEND, ChatSend { id: chat.id, text: "hi".into(), images: vec![] }).await.unwrap();
    assert_eq!(line_in(&user.path().join("limit")).await, "200");
}

#[tokio::test]
async fn a_git_hook_sees_the_limit_the_daemon_was_started_with() {
    use std::os::unix::fs::PermissionsExt;
    let repo = tempfile::tempdir().unwrap();
    let git = |args: &[&str]| assert!(Command::new("git").args(args).current_dir(repo.path()).status().unwrap().success());
    git(&["init", "-q"]);
    git(&["config", "user.name", "T"]);
    git(&["config", "user.email", "t@example.com"]);
    // Over a hooks folder the user's own git config may set for every repository.
    git(&["config", "core.hooksPath", ".git/hooks"]);
    let hook = repo.path().join(".git/hooks/pre-commit");
    std::fs::write(&hook, "#!/bin/sh\nulimit -S -n > .git/limit\n").unwrap();
    std::fs::set_permissions(&hook, std::fs::Permissions::from_mode(0o755)).unwrap();
    std::fs::write(repo.path().join("a"), "a\n").unwrap();

    let d = Limited::start("-S -n 200").await;
    let (mut c, _) = d.client().await;
    let _: serde_json::Value = c.request(methods::GIT_COMMIT, GitCommit { path: repo.path().display().to_string(), message: "a".into(), all: true }).await.unwrap();
    assert_eq!(line_in(&repo.path().join(".git/limit")).await, "200");
}

/// The daemon `socket` reaches now, which no test holds as a child, then its
/// terminal's limit; it is stopped afterwards.
async fn limit_under_the_next_daemon(socket: &Path, home: &Path) -> String {
    let (mut c, _) = answered(socket, home).await;
    let limit = terminal_limit(&mut c, home, "limit").await;
    let _: serde_json::Value = c.request(methods::DAEMON_SHUTDOWN, ()).await.unwrap();
    limit
}

#[tokio::test]
async fn an_upgraded_daemon_keeps_the_original_limit_for_its_children() {
    let d = Limited::start("-S -n 200").await;
    let (_, before) = d.client().await;
    let status = moonletd("-S -n 4096", "upgrade", d.home.path(), &d.socket).status().unwrap();
    assert!(status.success(), "moonletd upgrade failed");
    let (_, after) = d.client().await;
    assert_ne!(after.pid, before.pid, "a new daemon serves");
    assert_eq!(limit_under_the_next_daemon(&d.socket, d.home.path()).await, "200");
}

#[tokio::test]
async fn a_daemon_moonletd_start_starts_keeps_the_original_limit_for_its_children() {
    let home = tempfile::tempdir().unwrap();
    let socket = home.path().join("run/d.sock");
    assert!(moonletd("-S -n 200", "start", home.path(), &socket).status().unwrap().success());
    assert_eq!(limit_under_the_next_daemon(&socket, home.path()).await, "200");
}
