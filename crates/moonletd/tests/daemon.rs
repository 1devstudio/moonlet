//! End-to-end tests against a real `moonletd` process.

mod common;
use common::logs::KeepLogs;

use std::path::PathBuf;
use std::process::{Child, Command, Stdio};
use std::time::Duration;

use moonlet_core::client::{Client, wait_for_socket};
use moonlet_proto::methods::{self, AttachResult, TerminalAttach, TerminalCreate, TerminalKill};
use moonlet_proto::types::{DaemonInfo, TerminalInfo};
use moonlet_proto::{Frame, Message, PROTOCOL_VERSION, read_frame, write_frame};

pub struct TestDaemon {
    pub home: tempfile::TempDir,
    pub socket: PathBuf,
    child: Child,
}

impl TestDaemon {
    pub async fn start() -> TestDaemon {
        Self::start_with(&[]).await
    }

    /// A daemon with extra environment, such as a PATH with a fake `gh` first.
    pub async fn start_with(env: &[(&str, String)]) -> TestDaemon {
        let home = tempfile::tempdir().unwrap();
        let socket = home.path().join("run").join("d.sock");
        let child = Self::spawn(home.path(), &socket, env).await;
        TestDaemon {
            home,
            socket,
            child,
        }
    }

    /// Kills the daemon and starts it again on the same home, with no extra
    /// environment.
    pub async fn restart(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
        let _ = std::fs::remove_file(&self.socket);
        self.child = Self::spawn(self.home.path(), &self.socket, &[]).await;
    }

    async fn spawn(home: &std::path::Path, socket: &std::path::Path, env: &[(&str, String)]) -> Child {
        let child = Command::new(env!("CARGO_BIN_EXE_moonletd"))
            .arg("daemon")
            .env("MOONLET_TEST_APP_EXE", std::env::current_exe().unwrap())
            .env("MOONLET_EXIT_WITH", std::process::id().to_string())
            // The user's own ssh command would change what a clone runs with.
            .env_remove("GIT_SSH_COMMAND")
            .env_remove("GIT_SSH")
            .envs(env.iter().map(|(k, v)| (*k, v.as_str())))
            .env("MOONLET_HOME", home)
            .env("MOONLET_SOCK", socket)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .keep_logs(home)
            .spawn()
            .unwrap();
        wait_for_socket(&socket.to_path_buf(), Duration::from_secs(15))
            .await
            .unwrap();
        child
    }

    pub async fn client(&self) -> Client {
        Client::connect_app(&self.socket, self.home.path()).await.unwrap()
    }
}

impl Drop for TestDaemon {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

async fn output_until(c: &mut Client, needle: &str) -> String {
    let mut seen = String::new();
    let deadline = tokio::time::Instant::now() + Duration::from_secs(10);
    while !seen.contains(needle) {
        let f = tokio::time::timeout_at(deadline, c.next_frame())
            .await
            .expect("timeout")
            .unwrap()
            .unwrap();
        if let Frame::Output { data, .. } = f {
            seen.push_str(&String::from_utf8_lossy(&data));
        }
    }
    seen
}

#[tokio::test]
async fn socket_is_private() {
    use std::os::unix::fs::PermissionsExt;
    let d = TestDaemon::start().await;
    let mode = std::fs::metadata(&d.socket).unwrap().permissions().mode() & 0o777;
    assert_eq!(mode, 0o600);
    let dir_mode = std::fs::metadata(d.socket.parent().unwrap())
        .unwrap()
        .permissions()
        .mode()
        & 0o777;
    assert_eq!(dir_mode, 0o700);
}

#[tokio::test]
async fn rejects_protocol_mismatch() {
    let d = TestDaemon::start().await;
    let mut s = tokio::net::UnixStream::connect(&d.socket).await.unwrap();
    write_frame(
        &mut s,
        &Frame::Json(Message::Hello {
            protocol: PROTOCOL_VERSION + 1,
            client: "old".into(),
            app_token: None,
        }),
    )
    .await
    .unwrap();
    match read_frame(&mut s).await.unwrap() {
        Some(Frame::Json(Message::Response { error: Some(e), .. })) => {
            assert_eq!(e.code, "protocol_mismatch")
        }
        other => panic!("unexpected {other:?}"),
    }
}

#[tokio::test]
async fn session_survives_client_disconnect_and_replays_on_reattach() {
    let d = TestDaemon::start().await;
    let mut c = d.client().await;
    let info: DaemonInfo = c.request(methods::DAEMON_INFO, ()).await.unwrap();
    assert_eq!(info.protocol, PROTOCOL_VERSION);

    let s: TerminalInfo = c
        .request(
            methods::TERMINAL_CREATE,
            TerminalCreate {
                cwd: d.home.path().display().to_string(),
                command: vec!["/bin/sh".into()],
                cols: 60,
                rows: 15,
                ..Default::default()
            },
        )
        .await
        .unwrap();
    let _: AttachResult = c
        .request(
            methods::TERMINAL_ATTACH,
            TerminalAttach {
                id: s.id,
                cols: None,
                rows: None,
            },
        )
        .await
        .unwrap();
    c.send(&Frame::Input {
        terminal: s.id,
        data: b"echo marker-$((40+2))\n".to_vec(),
    })
    .await
    .unwrap();
    output_until(&mut c, "marker-42").await;
    drop(c); // the "app" quits

    tokio::time::sleep(Duration::from_millis(200)).await;
    let mut c2 = d.client().await;
    let list: Vec<TerminalInfo> = c2.request(methods::TERMINAL_LIST, ()).await.unwrap();
    assert!(
        list.iter().any(|x| x.id == s.id && x.exit.is_none()),
        "session still running"
    );
    let attach: AttachResult = c2
        .request(
            methods::TERMINAL_ATTACH,
            TerminalAttach {
                id: s.id,
                cols: None,
                rows: None,
            },
        )
        .await
        .unwrap();
    assert!(
        attach.snapshot.contains("marker-42"),
        "snapshot restores the screen"
    );

    // Live output keeps flowing after reattach.
    c2.send(&Frame::Input {
        terminal: s.id,
        data: b"echo again-$((1+1))\n".to_vec(),
    })
    .await
    .unwrap();
    output_until(&mut c2, "again-2").await;
    let _: bool = c2
        .request(
            methods::TERMINAL_KILL,
            TerminalKill {
                id: s.id,
                remove: true,
            },
        )
        .await
        .unwrap();
}

/// X80: the app lets go of a hidden terminal with `terminal.detach`, and
/// attaches it again when it is shown. Sent back to back, the detach never
/// undoes the attach after it.
#[tokio::test]
async fn a_terminal_detached_and_attached_again_at_once_keeps_its_live_output() {
    use tokio::io::AsyncWriteExt;
    let d = TestDaemon::start().await;
    let mut c = d.client().await;
    let s: TerminalInfo = c
        .request(
            methods::TERMINAL_CREATE,
            TerminalCreate {
                cwd: d.home.path().display().to_string(),
                command: vec!["/bin/sh".into()],
                ..Default::default()
            },
        )
        .await
        .unwrap();
    let _: AttachResult = c
        .request(
            methods::TERMINAL_ATTACH,
            TerminalAttach {
                id: s.id,
                cols: None,
                rows: None,
            },
        )
        .await
        .unwrap();
    // Let go of and shown again at once: both requests in one write.
    let request = |id: u64, method: &str| {
        moonlet_proto::encode_frame(&Frame::Json(Message::Request {
            id,
            method: method.into(),
            params: serde_json::json!({"id": s.id}),
        }))
        .unwrap()
    };
    let mut both = request(900, methods::TERMINAL_DETACH);
    both.extend(request(901, methods::TERMINAL_ATTACH));
    let mut stream = c.into_stream();
    stream.write_all(&both).await.unwrap();
    let mut answered = Vec::new();
    while answered.len() < 2 {
        if let Some(Frame::Json(Message::Response { id, error: None, .. })) = read_frame(&mut stream).await.unwrap() {
            answered.push(id);
        }
    }
    write_frame(
        &mut stream,
        &Frame::Input {
            terminal: s.id,
            data: b"echo live-$((40+2))\n".to_vec(),
        },
    )
    .await
    .unwrap();
    let mut seen = String::new();
    let deadline = tokio::time::Instant::now() + Duration::from_secs(10);
    while !seen.contains("live-42") {
        match tokio::time::timeout_at(deadline, read_frame(&mut stream)).await {
            Ok(Ok(Some(Frame::Output { data, .. }))) => seen.push_str(&String::from_utf8_lossy(&data)),
            Ok(Ok(Some(_))) => {}
            other => panic!("no live output after the attach: {other:?}, seen {seen:?}"),
        }
    }
}

#[tokio::test]
async fn unknown_method_is_an_error_not_a_disconnect() {
    let d = TestDaemon::start().await;
    let mut c = d.client().await;
    let err = c
        .request::<_, serde_json::Value>("nope.nope", ())
        .await
        .unwrap_err();
    assert!(err.to_string().contains("unknown_method"));
    let _: DaemonInfo = c.request(methods::DAEMON_INFO, ()).await.unwrap();
}

#[tokio::test]
async fn workspace_lifecycle_over_rpc() {
    use moonlet_proto::types::{GitStatus, Project, Session};
    let d = TestDaemon::start().await;
    let repo = d.home.path().join("repo");
    std::fs::create_dir(&repo).unwrap();
    let git = |args: &[&str]| {
        assert!(
            Command::new("git")
                .args(args)
                .current_dir(&repo)
                .output()
                .unwrap()
                .status
                .success(),
            "git {args:?}"
        );
    };
    git(&["init", "-q", "-b", "main"]);
    git(&[
        "-c",
        "user.name=t",
        "-c",
        "user.email=t@t",
        "commit",
        "-q",
        "--allow-empty",
        "-m",
        "init",
    ]);

    let mut c = d.client().await;
    let r: Project = c
        .request(methods::PROJECT_ADD, serde_json::json!({"path": repo}))
        .await
        .unwrap();
    let ws: Session = c
        .request(
            methods::SESSION_CREATE,
            serde_json::json!({"project_id": r.id, "name": "Add docs"}),
        )
        .await
        .unwrap();
    std::fs::write(std::path::Path::new(&ws.path).join("NOTES.md"), "# hi\n").unwrap();
    let st: GitStatus = c
        .request(
            methods::GIT_STATUS,
            serde_json::json!({"path": ws.path, "base": ws.base}),
        )
        .await
        .unwrap();
    assert_eq!(st.files.len(), 1);
    assert_eq!(st.branch.as_deref(), Some("moonlet/add-docs"));
    let shell: TerminalInfo = c
        .request(
            methods::TERMINAL_CREATE,
            serde_json::json!({"cwd": "", "session_id": ws.id}),
        )
        .await
        .unwrap();
    assert_eq!(shell.cwd, ws.path);
    let _: moonlet_proto::types::SessionArchived = c
        .request(methods::SESSION_ARCHIVE, serde_json::json!({"id": ws.id}))
        .await
        .unwrap();
    assert!(!std::path::Path::new(&ws.path).exists());
}

#[tokio::test]
async fn a_project_can_be_removed_from_a_section_over_rpc() {
    use moonlet_proto::types::{Project, Section, Workspace};
    let d = TestDaemon::start().await;
    let repo = d.home.path().join("repo");
    std::fs::create_dir(&repo).unwrap();
    assert!(
        Command::new("git")
            .args(["init", "-q", "-b", "main"])
            .current_dir(&repo)
            .status()
            .unwrap()
            .success()
    );

    let mut c = d.client().await;
    let all: Vec<Workspace> = c.request(methods::WORKSPACE_LIST, ()).await.unwrap();
    let sec: Section = c
        .request(
            methods::SECTION_CREATE,
            serde_json::json!({"workspace_id": all[0].id, "name": "Acme"}),
        )
        .await
        .unwrap();
    let p: Project = c
        .request(
            methods::SECTION_ADD_PROJECT,
            serde_json::json!({"id": sec.id, "path": repo}),
        )
        .await
        .unwrap();
    let _: bool = c
        .request(
            "section.remove_project",
            serde_json::json!({"id": sec.id, "project_id": p.id}),
        )
        .await
        .unwrap();
    let left: Vec<Project> = c.request(methods::PROJECT_LIST, ()).await.unwrap();
    assert!(left.is_empty());
}

/// X32: a new workspace takes a section from "Personal" with its sessions;
/// the emptied workspace can then be deleted only once it has no sections.
#[tokio::test]
async fn a_workspace_takes_sections_over_rpc() {
    use moonlet_proto::types::{Project, Section, Session, Workspace};
    let d = TestDaemon::start().await;
    let repo = d.home.path().join("repo");
    std::fs::create_dir(&repo).unwrap();
    for args in [
        vec!["init", "-q", "-b", "main"],
        vec!["-c", "user.name=t", "-c", "user.email=t@t", "commit", "-q", "--allow-empty", "-m", "init"],
    ] {
        assert!(Command::new("git").args(&args).current_dir(&repo).status().unwrap().success());
    }
    let mut c = d.client().await;
    let p: Project = c
        .request(methods::PROJECT_ADD, serde_json::json!({"path": repo}))
        .await
        .unwrap();
    let personal: Vec<Workspace> = c.request(methods::WORKSPACE_LIST, ()).await.unwrap();
    assert_eq!(personal.len(), 1);
    assert_eq!(personal[0].name, "Personal");
    let sections: Vec<Section> = c.request(methods::SECTION_LIST, ()).await.unwrap();
    let s: Session = c
        .request(
            methods::SESSION_CREATE,
            serde_json::json!({"project_id": p.id, "name": "Deploy", "agent": "none"}),
        )
        .await
        .unwrap();
    assert_eq!(s.workspace_id.as_deref(), Some(personal[0].id.as_str()));

    let work: Workspace = c
        .request(
            methods::WORKSPACE_CREATE,
            serde_json::json!({"name": "Acme", "color": "blue", "move_sections": [sections[0].id]}),
        )
        .await
        .unwrap();
    assert_eq!(work.section_ids, vec![sections[0].id.clone()]);
    // Only the design's five colours are accepted.
    let err = c
        .request::<_, Workspace>(methods::WORKSPACE_CREATE, serde_json::json!({"name": "Lab", "color": "#ff0000"}))
        .await
        .unwrap_err();
    assert!(err.to_string().contains("unknown variant `#ff0000`"), "{err}");
    let sessions: Vec<Session> = c.request(methods::SESSION_LIST, ()).await.unwrap();
    assert_eq!(sessions[0].workspace_id.as_deref(), Some(work.id.as_str()));

    let err = c
        .request::<_, bool>(methods::WORKSPACE_DELETE, serde_json::json!({"id": work.id}))
        .await
        .unwrap_err();
    assert!(err.to_string().contains("move or delete this workspace's sections first"), "{err}");
    let _: bool = c
        .request(methods::SECTION_MOVE, serde_json::json!({"id": sections[0].id, "workspace_id": personal[0].id}))
        .await
        .unwrap();
    let _: bool = c
        .request(methods::WORKSPACE_DELETE, serde_json::json!({"id": work.id}))
        .await
        .unwrap();
    let left: Vec<Workspace> = c.request(methods::WORKSPACE_LIST, ()).await.unwrap();
    assert_eq!(left.len(), 1);
}

#[tokio::test]
async fn terminals_do_not_inherit_the_daemon_starters_environment() {
    let home = tempfile::tempdir().unwrap();
    let socket = home.path().join("run").join("d.sock");
    let mut child = Command::new(env!("CARGO_BIN_EXE_moonletd"))
        .arg("daemon")
        .env("MOONLET_TEST_APP_EXE", std::env::current_exe().unwrap())
        .env("MOONLET_EXIT_WITH", std::process::id().to_string())
        .env("MOONLET_HOME", home.path())
        .env("MOONLET_SOCK", &socket)
        .env("CLAUDE_CODE_MESSAGING_TOKEN", "leaked-secret")
        .env("CLAUDECODE", "1")
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .keep_logs(home.path())
        .spawn()
        .unwrap();
    wait_for_socket(&socket, Duration::from_secs(15))
        .await
        .unwrap();
    let mut c = Client::connect_app(&socket, home.path()).await.unwrap();
    let t: TerminalInfo = c
        .request(
            methods::TERMINAL_CREATE,
            TerminalCreate {
                cwd: home.path().display().to_string(),
                command: vec!["/bin/sh".into(), "-c".into(), "echo tok=[$CLAUDE_CODE_MESSAGING_TOKEN] cc=[$CLAUDECODE] home=[$HOME]; sleep 5".into()],
                ..Default::default()
            },
        )
        .await
        .unwrap();
    let first: AttachResult = c
        .request(
            methods::TERMINAL_ATTACH,
            TerminalAttach {
                id: t.id,
                cols: None,
                rows: None,
            },
        )
        .await
        .unwrap();
    // The shell may have printed before the attach: then the line is in the
    // attach's snapshot, and no output follows it.
    if !first.snapshot.contains("home=[") {
        output_until(&mut c, "home=[").await;
    }
    let screen: AttachResult = c
        .request(
            methods::TERMINAL_ATTACH,
            TerminalAttach {
                id: t.id,
                cols: None,
                rows: None,
            },
        )
        .await
        .unwrap();
    assert!(
        screen.snapshot.contains("tok=[] cc=[]"),
        "{}",
        screen.snapshot
    );
    let _ = child.kill();
    let _ = child.wait();
}

#[tokio::test]
async fn pulled_base_branch_is_where_new_sessions_start() {
    use moonlet_proto::types::{BasePull, BaseStatus, Project, Session};
    let d = TestDaemon::start().await;
    let root = d.home.path();
    let git = |dir: &std::path::Path, args: &[&str]| {
        let out = Command::new("git")
            .args(["-c", "user.name=t", "-c", "user.email=t@t"])
            .args(args)
            .current_dir(dir)
            .output()
            .unwrap();
        assert!(out.status.success(), "git {args:?}");
        String::from_utf8(out.stdout).unwrap().trim().to_string()
    };
    let (origin, repo, other) = (
        root.join("origin.git"),
        root.join("repo"),
        root.join("other"),
    );
    git(
        root,
        &[
            "init",
            "-q",
            "--bare",
            "-b",
            "main",
            origin.to_str().unwrap(),
        ],
    );
    git(
        root,
        &[
            "clone",
            "-q",
            origin.to_str().unwrap(),
            repo.to_str().unwrap(),
        ],
    );
    git(&repo, &["commit", "-q", "--allow-empty", "-m", "init"]);
    git(&repo, &["push", "-q", "origin", "main"]);
    git(
        root,
        &[
            "clone",
            "-q",
            origin.to_str().unwrap(),
            other.to_str().unwrap(),
        ],
    );
    git(
        &other,
        &[
            "commit",
            "-q",
            "--allow-empty",
            "-m",
            "Merge pull request #128",
        ],
    );
    git(&other, &["push", "-q", "origin", "main"]);
    let merged = git(&other, &["rev-parse", "HEAD"]);

    let mut c = d.client().await;
    let p: Project = c
        .request(methods::PROJECT_ADD, serde_json::json!({"path": repo}))
        .await
        .unwrap();
    let st: BaseStatus = c
        .request(
            methods::GIT_BASE_STATUS,
            serde_json::json!({"path": p.path, "branch": p.base_branch, "fetch": true}),
        )
        .await
        .unwrap();
    assert_eq!((st.ahead, st.behind), (0, 1));
    assert_eq!(st.commits[0].subject, "Merge pull request #128");

    // Another app on this daemon, such as the central host's own when a
    // member pulls there, hears of the pull and can clear its chip (X13),
    // by the project's own path however the folder was spelt.
    let mut app = d.client().await;
    let pulled: BasePull = c
        .request(
            methods::GIT_PULL_BASE,
            serde_json::json!({"path": format!("{}/", p.path), "branch": p.base_branch}),
        )
        .await
        .unwrap();
    assert_eq!(pulled.pulled, 1);
    assert_eq!(pulled.head, merged);
    let heard = next_event(&mut app, "git.base_pulled", |_| true).await;
    assert_eq!(
        heard,
        serde_json::json!({"path": p.path, "branch": "main", "pulled": 1, "head": merged})
    );

    let ws: Session = c
        .request(
            methods::SESSION_CREATE,
            serde_json::json!({"project_id": p.id, "name": "After merge", "agent": "none"}),
        )
        .await
        .unwrap();
    assert_eq!(
        git(std::path::Path::new(&ws.path), &["rev-parse", "HEAD"]),
        merged
    );
}

#[tokio::test]
async fn git_settings_are_kept_by_the_daemon_in_git_toml() {
    use moonlet_proto::types::GitSettings;
    let d = TestDaemon::start().await;
    let mut c = d.client().await;
    let s: GitSettings = c.request(methods::GIT_SETTINGS, serde_json::json!({})).await.unwrap();
    assert!(s.stage_all);
    assert!(!s.draft_prs);
    // Where its worktrees folder is, for the page.
    let info: DaemonInfo = c.request(methods::DAEMON_INFO, ()).await.unwrap();
    assert_eq!(std::path::Path::new(&info.data_dir), d.home.path());

    let s: GitSettings = c
        .request(methods::GIT_SET_SETTINGS, serde_json::json!({"draft_prs": true}))
        .await
        .unwrap();
    assert!(s.draft_prs);
    let text = std::fs::read_to_string(d.home.path().join("git.toml")).unwrap();
    assert!(text.contains("draft_prs = true"), "{text}");

    let mut other = d.client().await;
    let s: GitSettings = other.request(methods::GIT_SETTINGS, serde_json::json!({})).await.unwrap();
    assert!(s.draft_prs);
    assert!(s.stage_all);

    // Every client hears of a change, such as the app of one made with the CLI.
    let _: GitSettings = c
        .request(methods::GIT_SET_SETTINGS, serde_json::json!({"stage_all": false}))
        .await
        .unwrap();
    let deadline = tokio::time::Instant::now() + Duration::from_secs(10);
    loop {
        let f = tokio::time::timeout_at(deadline, other.next_frame()).await.expect("timeout").unwrap().unwrap();
        let Frame::Json(Message::Event { name, data }) = f else { continue };
        if name == methods::EV_GIT_SETTINGS_CHANGED {
            assert_eq!(data["stage_all"], false);
            assert_eq!(data["draft_prs"], true);
            break;
        }
    }
}

/// X103: the Claude in Chrome switch is the host's, in `claude.toml`.
#[tokio::test]
async fn claude_in_chrome_is_kept_by_the_daemon_in_claude_toml() {
    use moonlet_proto::types::ClaudeSettings;
    let d = TestDaemon::start().await;
    let mut c = d.client().await;
    let mut other = d.client().await;
    let s: ClaudeSettings = c.request(methods::CLAUDE_SETTINGS, serde_json::json!({})).await.unwrap();
    assert!(!s.chrome);

    let s: ClaudeSettings = c.request(methods::CLAUDE_SET_SETTINGS, serde_json::json!({"chrome": true})).await.unwrap();
    assert!(s.chrome);
    assert_eq!(std::fs::read_to_string(d.home.path().join("claude.toml")).unwrap(), "chrome = true\n");
    let s: ClaudeSettings = other.request(methods::CLAUDE_SETTINGS, serde_json::json!({})).await.unwrap();
    assert!(s.chrome);

    // Every client hears of a change.
    let deadline = tokio::time::Instant::now() + Duration::from_secs(10);
    loop {
        let f = tokio::time::timeout_at(deadline, other.next_frame()).await.expect("timeout").unwrap().unwrap();
        let Frame::Json(Message::Event { name, data }) = f else { continue };
        if name == methods::EV_CLAUDE_SETTINGS_CHANGED {
            assert_eq!(data, serde_json::json!({"chrome": true}));
            break;
        }
    }
    let e = c.request::<_, serde_json::Value>(methods::CLAUDE_SET_SETTINGS, serde_json::json!({"chrome": "yes"})).await.unwrap_err();
    assert!(e.to_string().contains("invalid Claude settings"), "{e}");
}

fn git_in(dir: &std::path::Path, args: &[&str]) -> Result<String, String> {
    let out = Command::new("git")
        .args(["-c", "user.name=t", "-c", "user.email=t@t"])
        .args(args)
        .current_dir(dir)
        .output()
        .unwrap();
    if out.status.success() {
        Ok(String::from_utf8(out.stdout).unwrap().trim().to_string())
    } else {
        Err(String::from_utf8_lossy(&out.stderr).into_owned())
    }
}

async fn new_session(c: &mut Client, project: &str, name: &str) -> moonlet_proto::types::Session {
    c.request(
        methods::SESSION_CREATE,
        serde_json::json!({"project_id": project, "name": name, "agent": "none"}),
    )
    .await
    .unwrap()
}

#[tokio::test]
async fn a_new_sessions_branch_takes_the_hosts_prefix_unless_its_project_has_one() {
    let d = TestDaemon::start().await;
    let mut c = d.client().await;
    let (repo, p) = project_with_repo(&d, &mut c).await;
    assert_eq!(new_session(&mut c, &p.id, "Add search").await.branch, "moonlet/add-search");

    let _: serde_json::Value = c
        .request(methods::GIT_SET_SETTINGS, serde_json::json!({"branch_prefix": "marcin/"}))
        .await
        .unwrap();
    assert_eq!(new_session(&mut c, &p.id, "Add filters").await.branch, "marcin/add-filters");

    let _: serde_json::Value = c
        .request(methods::GIT_SET_SETTINGS, serde_json::json!({"branch_prefix": ""}))
        .await
        .unwrap();
    assert_eq!(new_session(&mut c, &p.id, "Add sorting").await.branch, "add-sorting");

    std::fs::create_dir_all(repo.join(".moonlet")).unwrap();
    std::fs::write(repo.join(".moonlet/config.toml"), "branch_prefix = \"team/\"\n").unwrap();
    assert_eq!(new_session(&mut c, &p.id, "Add paging").await.branch, "team/add-paging");

    let refused = c
        .request::<_, serde_json::Value>(methods::GIT_SET_SETTINGS, serde_json::json!({"branch_prefix": "my prefix/"}))
        .await;
    assert!(refused.is_err());
}

#[tokio::test]
async fn a_given_branch_gets_no_prefix_and_a_suffix_when_taken() {
    let d = TestDaemon::start().await;
    let mut c = d.client().await;
    let (_repo, p) = project_with_repo(&d, &mut c).await;
    let _: serde_json::Value = c
        .request(methods::GIT_SET_SETTINGS, serde_json::json!({"branch_prefix": "feature/"}))
        .await
        .unwrap();
    let given = |name: &str| serde_json::json!({"project_id": p.id, "name": name, "branch": "fix/cart", "agent": "none"});
    let first: moonlet_proto::types::Session = c.request(methods::SESSION_CREATE, given("Fix cart")).await.unwrap();
    assert_eq!(first.branch, "fix/cart");
    let second: moonlet_proto::types::Session = c.request(methods::SESSION_CREATE, given("Fix cart again")).await.unwrap();
    assert_eq!(second.branch, "fix/cart-2");
}

#[tokio::test]
async fn starting_from_origin_fetches_and_does_not_track_the_base() {
    use moonlet_proto::types::Project;
    let d = TestDaemon::start().await;
    let root = d.home.path();
    let git = |dir: &std::path::Path, args: &[&str]| git_in(dir, args).unwrap();
    let (origin, repo) = repo_with_origin(root);
    let other = root.join("other");
    let local = git(&repo, &["rev-parse", "HEAD"]);
    git(root, &["clone", "-q", origin.to_str().unwrap(), other.to_str().unwrap()]);
    git(&other, &["commit", "-q", "--allow-empty", "-m", "Merge pull request #7"]);
    git(&other, &["push", "-q", "origin", "main"]);
    let merged = git(&other, &["rev-parse", "HEAD"]);

    let mut c = d.client().await;
    let p: Project = c
        .request(methods::PROJECT_ADD, serde_json::json!({"path": repo}))
        .await
        .unwrap();
    let local_session = new_session(&mut c, &p.id, "Before").await;
    assert_eq!(git(std::path::Path::new(&local_session.path), &["rev-parse", "HEAD"]), local);

    let _: serde_json::Value = c
        .request(methods::GIT_SET_SETTINGS, serde_json::json!({"start_from": "origin"}))
        .await
        .unwrap();
    let s = new_session(&mut c, &p.id, "After").await;
    let dir = std::path::Path::new(&s.path);
    assert_eq!(git(dir, &["rev-parse", "HEAD"]), merged);
    assert_eq!(s.base, "main");
    assert!(git_in(dir, &["rev-parse", "--abbrev-ref", "@{upstream}"]).is_err(), "the branch tracks origin/main");
    assert_eq!(git(&repo, &["rev-parse", "main"]), local, "the local main moved");
}

#[tokio::test]
async fn starting_from_origin_without_one_starts_from_the_local_base() {
    let d = TestDaemon::start().await;
    let mut c = d.client().await;
    let (repo, p) = project_with_repo(&d, &mut c).await;
    let _: serde_json::Value = c
        .request(methods::GIT_SET_SETTINGS, serde_json::json!({"start_from": "origin"}))
        .await
        .unwrap();
    let s = new_session(&mut c, &p.id, "Offline").await;
    assert_eq!(
        git_in(std::path::Path::new(&s.path), &["rev-parse", "HEAD"]).unwrap(),
        git_in(&repo, &["rev-parse", "main"]).unwrap()
    );
}

#[tokio::test]
async fn archiving_can_delete_the_branch_on_origin_too() {
    use moonlet_proto::types::SessionArchived;
    let d = TestDaemon::start().await;
    let git = |dir: &std::path::Path, args: &[&str]| git_in(dir, args).unwrap();
    let mut c = d.client().await;
    let (origin, repo, p) = project_with_origin(&d, &mut c).await;
    let s = new_session(&mut c, &p.id, "Merged work").await;
    git(std::path::Path::new(&s.path), &["push", "-q", "-u", "origin", "HEAD"]);
    assert_eq!(git(&origin, &["branch", "--list", &s.branch]).trim_start_matches(['*', ' ']), s.branch);
    // The merged PR's head, as the app knows it and the daemon does not.
    let head = git(std::path::Path::new(&s.path), &["rev-parse", "HEAD"]);

    let done: SessionArchived = c
        .request(
            methods::SESSION_ARCHIVE,
            serde_json::json!({"id": s.id, "delete_branch": true, "delete_remote": true, "merged_head": head}),
        )
        .await
        .unwrap();
    assert_eq!(done.remote_error, None);
    assert_eq!(git(&origin, &["branch", "--list", &s.branch]), "");
    assert_eq!(git(&repo, &["branch", "--list", &s.branch]), "");
}

/// X86: `session.history` gives an archived session's kept chats, and
/// refuses a session that is not archived.
#[tokio::test]
async fn an_archived_sessions_history_is_read_over_rpc() {
    use moonlet_proto::types::SessionArchived;
    let d = TestDaemon::start().await;
    let mut c = d.client().await;
    let (_repo, p) = project_with_repo(&d, &mut c).await;
    let s = new_session(&mut c, &p.id, "Old work").await;
    let live = c.request::<_, serde_json::Value>(methods::SESSION_HISTORY, serde_json::json!({"id": s.id})).await;
    assert!(live.unwrap_err().to_string().contains("not archived"));

    let _: SessionArchived = c.request(methods::SESSION_ARCHIVE, serde_json::json!({"id": s.id})).await.unwrap();
    let history: serde_json::Value = c.request(methods::SESSION_HISTORY, serde_json::json!({"id": s.id})).await.unwrap();
    assert_eq!(history, serde_json::json!({"chats": []}));
}

#[tokio::test]
async fn archiving_a_session_whose_branch_is_already_deleted_archives_it() {
    use moonlet_proto::types::{Session, SessionArchived};
    let d = TestDaemon::start().await;
    let mut c = d.client().await;
    let (repo, p) = project_with_repo(&d, &mut c).await;
    let s = new_session(&mut c, &p.id, "Merged elsewhere").await;
    // The PR merged and its branch was deleted outside moonlet.
    git_in(std::path::Path::new(&s.path), &["checkout", "-q", "--detach"]).unwrap();
    git_in(&repo, &["branch", "-q", "-D", &s.branch]).unwrap();

    let _: SessionArchived = c
        .request(methods::SESSION_ARCHIVE, serde_json::json!({"id": s.id, "delete_branch": true}))
        .await
        .unwrap();
    let list: Vec<Session> = c.request(methods::SESSION_LIST, ()).await.unwrap();
    assert!(list.iter().find(|x| x.id == s.id).unwrap().archived);
}

#[tokio::test]
async fn archiving_stops_when_git_cannot_read_the_branch() {
    use moonlet_proto::types::Session;
    use std::os::unix::fs::PermissionsExt;
    let d = TestDaemon::start().await;
    let mut c = d.client().await;
    let (repo, p) = project_with_repo(&d, &mut c).await;
    let s = new_session(&mut c, &p.id, "Unreadable").await;
    let dot_git = repo.join(".git");
    std::fs::set_permissions(&dot_git, std::fs::Permissions::from_mode(0o000)).unwrap();

    let err = c
        .request::<_, serde_json::Value>(
            methods::SESSION_ARCHIVE,
            serde_json::json!({"id": s.id, "remove_worktree": false, "delete_branch": true}),
        )
        .await
        .unwrap_err();
    std::fs::set_permissions(&dot_git, std::fs::Permissions::from_mode(0o755)).unwrap();
    assert!(err.to_string().contains("not a git repository"), "{err}");
    let list: Vec<Session> = c.request(methods::SESSION_LIST, ()).await.unwrap();
    assert!(!list.iter().find(|x| x.id == s.id).unwrap().archived);
}

#[tokio::test]
async fn archiving_keeps_the_session_listed_when_its_worktree_cannot_be_removed() {
    use moonlet_proto::types::Session;
    use std::os::unix::fs::PermissionsExt;
    let d = TestDaemon::start().await;
    let mut c = d.client().await;
    let (_repo, p) = project_with_repo(&d, &mut c).await;
    let s = new_session(&mut c, &p.id, "Stuck folder").await;
    let folder = std::path::Path::new(&s.path);
    let parent = folder.parent().unwrap();
    std::fs::set_permissions(parent, std::fs::Permissions::from_mode(0o555)).unwrap();

    let result = c
        .request::<_, serde_json::Value>(methods::SESSION_ARCHIVE, serde_json::json!({"id": s.id, "remove_worktree": true}))
        .await;
    std::fs::set_permissions(parent, std::fs::Permissions::from_mode(0o755)).unwrap();
    assert!(folder.exists(), "the test needs a folder removal cannot delete; run it without root");
    assert!(result.is_err());
    let list: Vec<Session> = c.request(methods::SESSION_LIST, ()).await.unwrap();
    assert!(!list.iter().find(|x| x.id == s.id).unwrap().archived);
}

#[tokio::test]
async fn archiving_reports_no_origin_error_when_origin_already_deleted_the_branch() {
    use moonlet_proto::types::SessionArchived;
    let d = TestDaemon::start().await;
    let git = |dir: &std::path::Path, args: &[&str]| git_in(dir, args).unwrap();
    let mut c = d.client().await;
    let (origin, repo, p) = project_with_origin(&d, &mut c).await;
    let s = new_session(&mut c, &p.id, "Merged on GitHub").await;
    git(std::path::Path::new(&s.path), &["push", "-q", "-u", "origin", "HEAD"]);
    // GitHub deleted the merged PR's branch.
    git(&origin, &["branch", "-q", "-D", &s.branch]);

    let done: SessionArchived = c
        .request(
            methods::SESSION_ARCHIVE,
            serde_json::json!({"id": s.id, "delete_branch": true, "delete_remote": true}),
        )
        .await
        .unwrap();
    assert_eq!(done.remote_error, None);
    assert_eq!(git(&repo, &["branch", "--list", &s.branch]), "");
    assert_eq!(git(&repo, &["branch", "-r", "--list", &format!("origin/{}", s.branch)]), "");
}

#[tokio::test]
async fn archiving_never_deletes_the_projects_base_branch() {
    use moonlet_proto::types::{Project, Session, SessionArchived};
    let d = TestDaemon::start().await;
    let repo = d.home.path().join("repo");
    std::fs::create_dir(&repo).unwrap();
    let git = |args: &[&str]| git_in(&repo, args).unwrap();
    git(&["init", "-q", "-b", "work"]);
    git(&["commit", "-q", "--allow-empty", "-m", "init"]);
    git(&["branch", "develop"]);
    let mut c = d.client().await;
    let p: Project = c
        .request(methods::PROJECT_ADD, serde_json::json!({"path": repo}))
        .await
        .unwrap();
    assert_eq!(p.base_branch, "develop");
    let s: Session = c
        .request(
            methods::SESSION_CREATE,
            serde_json::json!({"project_id": p.id, "name": "On develop", "agent": "none", "branch": "develop", "existing_branch": true}),
        )
        .await
        .unwrap();
    let _: SessionArchived = c
        .request(methods::SESSION_ARCHIVE, serde_json::json!({"id": s.id, "delete_branch": true}))
        .await
        .unwrap();
    assert_eq!(git(&["branch", "--list", "develop"]).trim_start_matches(['*', ' ', '+']), "develop");
}

#[tokio::test]
async fn unpushed_work_is_read_and_pushed_over_rpc() {
    use moonlet_proto::types::UnpushedWork;
    let d = TestDaemon::start().await;
    let git = |dir: &std::path::Path, args: &[&str]| git_in(dir, args).unwrap();
    let mut c = d.client().await;
    let (_, _, p) = project_with_origin(&d, &mut c).await;
    let s = new_session(&mut c, &p.id, "Search").await;
    let dir = std::path::Path::new(&s.path);
    git(dir, &["commit", "-q", "--allow-empty", "-m", "ranking"]);
    std::fs::write(dir.join("index.ts"), "x\n").unwrap();

    let w: UnpushedWork = c
        .request(methods::GIT_UNPUSHED, serde_json::json!({"path": s.path}))
        .await
        .unwrap();
    assert_eq!((w.commits, w.upstream.as_deref(), w.files.len()), (1, None, 1));
    assert_eq!((w.files[0].status.as_str(), w.files[0].path.as_str()), ("?", "index.ts"));

    let _: bool = c.request(methods::GIT_PUSH, serde_json::json!({"path": s.path})).await.unwrap();
    let w: UnpushedWork = c
        .request(methods::GIT_UNPUSHED, serde_json::json!({"path": s.path}))
        .await
        .unwrap();
    assert_eq!(w.commits, 0);
    assert_eq!(w.upstream, Some(format!("origin/{}", s.branch)));
}

#[tokio::test]
async fn unpushed_work_is_read_from_the_session_branch_over_rpc() {
    use moonlet_proto::types::UnpushedWork;
    let d = TestDaemon::start().await;
    let git = |dir: &std::path::Path, args: &[&str]| git_in(dir, args).unwrap();
    let mut c = d.client().await;
    let (origin, _, p) = project_with_origin(&d, &mut c).await;
    let s = new_session(&mut c, &p.id, "Search").await;
    let dir = std::path::Path::new(&s.path);
    git(dir, &["commit", "-q", "--allow-empty", "-m", "ranking"]);
    let ranking = git(dir, &["rev-parse", "HEAD"]);
    // An agent moved the worktree to a branch of its own.
    git(dir, &["checkout", "-q", "-b", "refactor/lint", "main"]);
    git(dir, &["commit", "-q", "--allow-empty", "-m", "lint"]);

    let w: UnpushedWork = c
        .request(methods::GIT_UNPUSHED, serde_json::json!({"path": s.path, "branch": s.branch}))
        .await
        .unwrap();
    assert_eq!((w.commits, w.upstream), (1, None));
    let w: UnpushedWork = c
        .request(methods::GIT_UNPUSHED, serde_json::json!({"path": s.path, "branch": s.branch, "merged_head": ranking}))
        .await
        .unwrap();
    assert_eq!(w.commits, 0);

    let _: bool = c
        .request(methods::GIT_PUSH, serde_json::json!({"path": s.path, "branch": s.branch}))
        .await
        .unwrap();
    assert_eq!(git(&origin, &["log", "-1", "--format=%s", &s.branch]).trim(), "ranking");
    let w: UnpushedWork = c
        .request(methods::GIT_UNPUSHED, serde_json::json!({"path": s.path, "branch": s.branch}))
        .await
        .unwrap();
    assert_eq!((w.commits, w.upstream), (0, Some(format!("origin/{}", s.branch))));
}

#[tokio::test]
async fn archiving_still_archives_when_origin_refuses_the_delete() {
    use moonlet_proto::types::{Session, SessionArchived};
    let d = TestDaemon::start().await;
    let mut c = d.client().await;
    let (_repo, p) = project_with_repo(&d, &mut c).await;
    let s = new_session(&mut c, &p.id, "No origin").await;
    let done: SessionArchived = c
        .request(
            methods::SESSION_ARCHIVE,
            serde_json::json!({"id": s.id, "delete_branch": true, "delete_remote": true}),
        )
        .await
        .unwrap();
    assert!(done.remote_error.is_some());
    let list: Vec<Session> = c.request(methods::SESSION_LIST, ()).await.unwrap();
    assert!(list.iter().find(|x| x.id == s.id).unwrap().archived);
}

#[tokio::test]
async fn origin_url_over_rpc() {
    let d = TestDaemon::start().await;
    let repo = d.home.path().join("repo");
    std::fs::create_dir(&repo).unwrap();
    let git = |args: &[&str]| {
        assert!(
            Command::new("git")
                .args(args)
                .current_dir(&repo)
                .status()
                .unwrap()
                .success(),
            "git {args:?}"
        );
    };
    git(&["init", "-q", "-b", "main"]);

    let mut c = d.client().await;
    let none: Option<String> = c
        .request(methods::GIT_ORIGIN_URL, serde_json::json!({"path": repo}))
        .await
        .unwrap();
    assert_eq!(none, None);

    git(&[
        "remote",
        "add",
        "origin",
        "https://github.com/1devstudio/jaunt.git",
    ]);
    let url: Option<String> = c
        .request(methods::GIT_ORIGIN_URL, serde_json::json!({"path": repo}))
        .await
        .unwrap();
    assert_eq!(
        url.as_deref(),
        Some("https://github.com/1devstudio/jaunt.git")
    );
}

/// `shell.commands` (T8): the input editor's known commands, from the PATH
/// terminals get plus the shell's builtins.
#[tokio::test]
async fn lists_known_shell_commands() {
    let d = TestDaemon::start().await;
    let mut c = d.client().await;
    let names: Vec<String> = c
        .request(methods::SHELL_COMMANDS, serde_json::json!({ "shell": "zsh" }))
        .await
        .unwrap();
    for name in ["ls", "cd", "setopt"] {
        assert!(names.iter().any(|n| n == name), "{name} missing");
    }
}

/// X31: a daemon started from the user's install brings the moonlet skill
/// it installed up to date, so agents learn the new commands.
#[tokio::test]
async fn starting_refreshes_an_outdated_moonlet_skill() {
    let home = tempfile::tempdir().unwrap();
    let skill = home.path().join(".claude/skills/moonlet/SKILL.md");
    std::fs::create_dir_all(skill.parent().unwrap()).unwrap();
    std::fs::write(&skill, "---\nname: moonlet\n---\n<!-- Installed by moonlet -->\nold\n").unwrap();
    // No MOONLET_HOME, as when the app starts it: the home is $HOME/.moonlet.
    let socket = home.path().join(".moonlet/run/moonletd.sock");
    let mut child = Command::new(env!("CARGO_BIN_EXE_moonletd"))
        .arg("daemon")
        .env("MOONLET_TEST_APP_EXE", std::env::current_exe().unwrap())
        .env("MOONLET_EXIT_WITH", std::process::id().to_string())
        .env("HOME", home.path())
        .env_remove("MOONLET_SOCK")
        .env_remove("MOONLET_HOME")
        .env_remove("JAUNT_HOME")
        .env_remove("CLAUDE_CONFIG_DIR")
        .env_remove("CODEX_HOME")
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .keep_logs(&home.path().join(".moonlet"))
        .spawn()
        .unwrap();
    wait_for_socket(&socket, Duration::from_secs(15)).await.unwrap();
    // The socket listens before the daemon has finished starting.
    let mut text = String::new();
    for _ in 0..100 {
        text = std::fs::read_to_string(&skill).unwrap();
        if text.contains("term read") {
            break;
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    let _ = child.kill();
    let _ = child.wait();
    assert!(text.contains(r#""$MOONLET_BIN" term read <id>"#), "{text}");
    assert!(!home.path().join(".codex/skills/moonlet/SKILL.md").exists());
}

/// A daemon whose HOME is a scratch folder, so hook installs and skill
/// refreshes can never reach the user's ~/.claude. `path`: the PATH it starts
/// with; its terminals get a login shell's PATH built from it.
struct HomeDaemon {
    home: tempfile::TempDir,
    socket: PathBuf,
    path: Option<String>,
    /// More environment it starts with, such as a test's seam.
    env: Vec<(String, String)>,
    child: Child,
}

impl HomeDaemon {
    async fn start(home: tempfile::TempDir, path: Option<&str>) -> HomeDaemon {
        Self::start_with(home, path, Vec::new()).await
    }

    async fn start_with(home: tempfile::TempDir, path: Option<&str>, env: Vec<(String, String)>) -> HomeDaemon {
        let socket = home.path().join(".moonlet/run/moonletd.sock");
        let child = Self::spawn(home.path(), &socket, path, &env).await;
        HomeDaemon { home, socket, path: path.map(String::from), env, child }
    }

    /// Kills the daemon and starts it again on the same home, as after a
    /// crash: what it restores comes from what it saved as it went.
    async fn restart(&mut self) {
        self.stop();
        self.start_again().await;
    }

    /// Kills the daemon; `start_again` brings it back.
    fn stop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
        let _ = std::fs::remove_file(&self.socket);
    }

    async fn start_again(&mut self) {
        self.child = Self::spawn(self.home.path(), &self.socket, self.path.as_deref(), &self.env).await;
    }

    async fn spawn(home: &std::path::Path, socket: &std::path::Path, path: Option<&str>, env: &[(String, String)]) -> Child {
        let mut cmd = Command::new(env!("CARGO_BIN_EXE_moonletd"));
        cmd.envs(env.iter().map(|(k, v)| (k, v)));
        cmd.arg("daemon")
            .env("MOONLET_TEST_APP_EXE", std::env::current_exe().unwrap())
            .env("MOONLET_EXIT_WITH", std::process::id().to_string())
            .env("HOME", home)
            .env_remove("MOONLET_SOCK")
            .env_remove("MOONLET_HOME")
            .env_remove("JAUNT_HOME")
            .env_remove("CLAUDE_CONFIG_DIR")
            .env_remove("CODEX_HOME")
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .keep_logs(&home.join(".moonlet"));
        if let Some(p) = path {
            cmd.env("PATH", p);
        }
        let child = cmd.spawn().unwrap();
        wait_for_socket(&socket.to_path_buf(), Duration::from_secs(15)).await.unwrap();
        child
    }

    /// The app: what a test sets up goes through it (A6).
    async fn client(&self) -> Client {
        self.app().await
    }

    /// A connection the daemon counts as the app's: its credential is in
    /// the daemon's home, `.moonlet` under this one (X75).
    async fn app(&self) -> Client {
        Client::connect_app(&self.socket, &self.home.path().join(".moonlet")).await.unwrap()
    }
}

impl Drop for HomeDaemon {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

/// A daemon whose terminals and agents find `script` as `claude`: it is
/// first on the login shell's PATH, which the rc files set.
async fn fake_claude_daemon(script: &str) -> HomeDaemon {
    fake_claude_daemon_with(script, Vec::new()).await
}

/// As [`fake_claude_daemon`], the daemon started with `env` too.
async fn fake_claude_daemon_with(script: &str, env: Vec<(String, String)>) -> HomeDaemon {
    use std::os::unix::fs::PermissionsExt;
    let home = tempfile::tempdir().unwrap();
    let bin = home.path().join("bin");
    std::fs::create_dir_all(&bin).unwrap();
    let fake = bin.join("claude");
    std::fs::write(&fake, script).unwrap();
    std::fs::set_permissions(&fake, std::fs::Permissions::from_mode(0o755)).unwrap();
    let first = format!("PATH=\"{}:$PATH\"; export PATH\n", bin.display());
    for rc in [".profile", ".zshenv", ".zprofile", ".zshrc", ".bash_profile"] {
        std::fs::write(home.path().join(rc), &first).unwrap();
    }
    let path = format!("{}:/usr/bin:/bin", bin.display());
    HomeDaemon::start_with(home, Some(&path), env).await
}

/// X105: a fake `claude` that answers `initialize` with one model, named
/// after the profile folder it runs in, and then waits as Claude does.
const MODELS_CLAUDE: &str = r#"#!/bin/sh
read line
id=$(printf '%s' "$line" | sed 's/.*"request_id":"\([^"]*\)".*/\1/')
case "$CLAUDE_CONFIG_DIR" in
  */claude-work) m='{"value":"opus","displayName":"Opus in Work","resolvedModel":"claude-opus-5-5"}' ;;
  *) m='{"value":"fable","displayName":"Fable 5.2","description":"For your toughest challenges","resolvedModel":"claude-fable-5-2","supportsEffort":true,"supportedEffortLevels":["low","high"]}' ;;
esac
printf '{"type":"control_response","response":{"subtype":"success","request_id":"%s","response":{"commands":[],"models":[%s]}}}\n' "$id" "$m"
sleep 20
"#;

/// X105: the models come from Claude Code's answer to `initialize`, in the
/// workspace's Claude profile.
#[tokio::test]
async fn claude_models_come_from_claude_codes_initialize_reply() {
    use moonlet_proto::types::{ClaudeModel, ClaudeProfile, Workspace};
    let d = fake_claude_daemon(MODELS_CLAUDE).await;
    let mut c = d.client().await;
    let models: Vec<ClaudeModel> = c.request(methods::CLAUDE_MODELS, serde_json::json!({})).await.unwrap();
    assert_eq!(
        models,
        [ClaudeModel {
            value: "fable".into(),
            label: "Fable 5.2".into(),
            description: "For your toughest challenges".into(),
            resolved: "claude-fable-5-2".into(),
            efforts: vec!["low".into(), "high".into()],
        }]
    );

    let p: ClaudeProfile = c.request(methods::PROFILE_CREATE, serde_json::json!({"name": "Work", "path": d.home.path().join("claude-work")})).await.unwrap();
    let ws: Workspace = c.request(methods::WORKSPACE_CREATE, serde_json::json!({"name": "Acme", "color": "blue", "claude_profile": p.id})).await.unwrap();
    let models: Vec<ClaudeModel> = c.request(methods::CLAUDE_MODELS, serde_json::json!({"workspace": ws.id})).await.unwrap();
    assert_eq!(models.iter().map(|m| m.label.as_str()).collect::<Vec<_>>(), ["Opus in Work"]);
}

/// X105: a Claude that ends without answering gives no models, not an
/// error, and is not started again for each ask within a minute.
#[tokio::test]
async fn claude_models_are_empty_when_claude_does_not_answer() {
    let d = fake_claude_daemon("#!/bin/sh\necho started >> \"$HOME/claude-starts\"\necho 'Not logged in' >&2\nexit 1\n").await;
    let mut c = d.client().await;
    for _ in 0..3 {
        let models: Vec<serde_json::Value> = c.request(methods::CLAUDE_MODELS, serde_json::json!({})).await.unwrap();
        assert!(models.is_empty());
    }
    assert_eq!(std::fs::read_to_string(d.home.path().join("claude-starts")).unwrap(), "started\n");
}

/// X115: a fake `claude` that answers `get_usage` with a session limit
/// at 49% in the default profile and 91% in `claude-work`, and counts its
/// starts in `claude-starts`.
const USAGE_CLAUDE: &str = r#"#!/bin/sh
echo started >> "$HOME/claude-starts"
read line
id=$(printf '%s' "$line" | sed 's/.*"request_id":"\([^"]*\)".*/\1/')
case "$line" in *'"get_usage"'*) ;; *) exit 1 ;; esac
case "$CLAUDE_CONFIG_DIR" in
  */claude-work) p=91; s=warning ;;
  *) p=49; s=normal ;;
esac
printf '{"type":"control_response","response":{"subtype":"success","request_id":"%s","response":{"subscription_type":"max","rate_limits_available":true,"rate_limits":{"limits":[{"kind":"session","group":"session","percent":%s,"severity":"%s","resets_at":"2026-11-27T13:40:00+00:00","scope":null,"is_active":true},{"kind":"weekly_scoped","group":"weekly","percent":2,"severity":"normal","resets_at":"2026-12-02T04:00:00+00:00","scope":{"model":{"id":null,"display_name":"Fable"},"surface":null}}]}}}}\n' "$id" "$p" "$s"
sleep 20
"#;

/// X115: the usage limits come from Claude Code's `get_usage` answer, in
/// the workspace's Claude profile, and an answer is reused for a minute.
#[tokio::test]
async fn claude_usage_comes_from_claude_codes_get_usage_reply() {
    use moonlet_proto::types::{ClaudeProfile, ClaudeUsage, Workspace};
    let d = fake_claude_daemon(USAGE_CLAUDE).await;
    let mut c = d.client().await;
    let u: Option<ClaudeUsage> = c.request(methods::CLAUDE_USAGE, serde_json::json!({})).await.unwrap();
    let u = u.expect("usage");
    assert_eq!(u.plan.as_deref(), Some("max"));
    assert_eq!(
        u.limits.iter().map(|l| (l.kind.as_str(), l.model.as_deref(), l.percent, l.severity.as_str(), l.resets_at.as_deref())).collect::<Vec<_>>(),
        [("session", None, 49, "normal", Some("2026-11-27T13:40:00+00:00")), ("weekly_scoped", Some("Fable"), 2, "normal", Some("2026-12-02T04:00:00+00:00"))]
    );

    // Asked again within the minute, the answer is the one held.
    let again: Option<ClaudeUsage> = c.request(methods::CLAUDE_USAGE, serde_json::json!({})).await.unwrap();
    assert_eq!(again.unwrap().at, u.at);
    assert_eq!(std::fs::read_to_string(d.home.path().join("claude-starts")).unwrap(), "started\n");

    // Another profile is another account, with its own limits.
    let p: ClaudeProfile = c.request(methods::PROFILE_CREATE, serde_json::json!({"name": "Work", "path": d.home.path().join("claude-work")})).await.unwrap();
    let ws: Workspace = c.request(methods::WORKSPACE_CREATE, serde_json::json!({"name": "Acme", "color": "blue", "claude_profile": p.id})).await.unwrap();
    let work: Option<ClaudeUsage> = c.request(methods::CLAUDE_USAGE, serde_json::json!({"workspace": ws.id})).await.unwrap();
    let work = work.unwrap();
    assert_eq!((work.limits[0].percent, work.limits[0].severity.as_str()), (91, "warning"));
}

/// X115: a fake `claude` whose session limit is the number of times it
/// was started, so a test sees when Claude was asked again.
const COUNTING_USAGE_CLAUDE: &str = r#"#!/bin/sh
echo started >> "$HOME/claude-starts"
n=$(wc -l < "$HOME/claude-starts" | tr -d ' ')
read line
id=$(printf '%s' "$line" | sed 's/.*"request_id":"\([^"]*\)".*/\1/')
printf '{"type":"control_response","response":{"subtype":"success","request_id":"%s","response":{"subscription_type":"pro","rate_limits_available":true,"rate_limits":{"limits":[{"kind":"session","group":"session","percent":%s,"severity":"normal","resets_at":null}]}}}}\n' "$id" "$n"
sleep 20
"#;

/// X115: `refresh` asks Claude again, unless its answer is under 5 s old.
#[tokio::test]
async fn claude_usage_refresh_asks_claude_again_after_five_seconds() {
    use moonlet_proto::types::ClaudeUsage;
    let d = fake_claude_daemon(COUNTING_USAGE_CLAUDE).await;
    let mut c = d.client().await;
    let mut session = async |refresh: bool| {
        let u: Option<ClaudeUsage> = c.request(methods::CLAUDE_USAGE, serde_json::json!({"refresh": refresh})).await.unwrap();
        u.unwrap().limits[0].percent
    };
    assert_eq!(session(false).await, 1);
    assert_eq!(session(true).await, 1);
    tokio::time::sleep(std::time::Duration::from_millis(5500)).await;
    assert_eq!(session(false).await, 1);
    assert_eq!(session(true).await, 2);
}

/// X115: a Claude that cannot say gives no usage, not an error.
#[tokio::test]
async fn claude_usage_is_null_when_claude_cannot_say() {
    let d = fake_claude_daemon("#!/bin/sh\necho 'Not logged in' >&2\nexit 1\n").await;
    let mut c = d.client().await;
    let u: serde_json::Value = c.request(methods::CLAUDE_USAGE, serde_json::json!({})).await.unwrap();
    assert_eq!(u, serde_json::Value::Null);
}

/// X111: a fake `claude` that answers `initialize` with the user's
/// `review` and one model, and leaves `ran-here` in the folder it starts in.
const COMMANDS_CLAUDE: &str = r#"#!/bin/sh
echo started >> "$HOME/claude-starts"
touch ran-here
read line
id=$(printf '%s' "$line" | sed 's/.*"request_id":"\([^"]*\)".*/\1/')
printf '{"type":"control_response","response":{"subtype":"success","request_id":"%s","response":{"commands":[{"name":"review","description":"Review a pull request","argumentHint":""}],"models":[{"value":"opus","displayName":"Opus 5.5","resolvedModel":"claude-opus-5-5"}]}}}\n' "$id"
sleep 20
"#;

/// X111: the composer's slash commands are the profile's, from a Claude
/// started outside the project, and the project's own, read from its
/// folder: nothing of the project runs. That one start answers the models
/// too, and a second ask soon after does not start Claude again.
#[tokio::test]
async fn claude_commands_list_the_projects_own_without_starting_claude_in_it() {
    let d = fake_claude_daemon(COMMANDS_CLAUDE).await;
    let repo = d.home.path().join("shop");
    std::fs::create_dir_all(repo.join(".claude/commands")).unwrap();
    std::fs::write(repo.join(".claude/commands/release-notes.md"), "Write the release notes\n").unwrap();
    let git = |args: &[&str]| assert!(std::process::Command::new("git").args(args).current_dir(&repo).status().unwrap().success());
    git(&["init", "-q", "-b", "main"]);
    git(&["-c", "user.name=t", "-c", "user.email=t@t", "commit", "-q", "--allow-empty", "-m", "init"]);
    let mut c = d.client().await;
    let p: moonlet_proto::types::Project = c.request(methods::PROJECT_ADD, serde_json::json!({"path": repo})).await.unwrap();
    for _ in 0..2 {
        let commands: Vec<String> = c.request(methods::CLAUDE_COMMANDS, serde_json::json!({"project_id": p.id})).await.unwrap();
        assert_eq!(commands, ["review", "release-notes"]);
    }
    let models: Vec<moonlet_proto::types::ClaudeModel> = c.request(methods::CLAUDE_MODELS, serde_json::json!({})).await.unwrap();
    assert_eq!(models.iter().map(|m| m.label.as_str()).collect::<Vec<_>>(), ["Opus 5.5"]);
    assert_eq!(std::fs::read_to_string(d.home.path().join("claude-starts")).unwrap(), "started\n");
    assert!(!repo.join("ran-here").exists(), "a Claude started in the project");
}

/// X111: an unknown project is refused; a Claude that does not answer
/// gives no commands, not an error.
#[tokio::test]
async fn claude_commands_are_empty_when_claude_does_not_answer() {
    let d = fake_claude_daemon("#!/bin/sh\necho 'Not logged in' >&2\nexit 1\n").await;
    let repo = d.home.path().join("shop");
    std::fs::create_dir_all(&repo).unwrap();
    let git = |args: &[&str]| assert!(std::process::Command::new("git").args(args).current_dir(&repo).status().unwrap().success());
    git(&["init", "-q", "-b", "main"]);
    git(&["-c", "user.name=t", "-c", "user.email=t@t", "commit", "-q", "--allow-empty", "-m", "init"]);
    let mut c = d.client().await;
    let p: moonlet_proto::types::Project = c.request(methods::PROJECT_ADD, serde_json::json!({"path": repo})).await.unwrap();
    let commands: Vec<String> = c.request(methods::CLAUDE_COMMANDS, serde_json::json!({"project_id": p.id})).await.unwrap();
    assert!(commands.is_empty());
    let unknown = c.request::<_, Vec<String>>(methods::CLAUDE_COMMANDS, serde_json::json!({"project_id": "nope"})).await;
    assert!(unknown.is_err(), "{unknown:?}");
}

const OLD_SKILL: &str = "---\nname: moonlet\n---\n<!-- Installed by moonlet -->\nold\n";

/// X33: a profile gets moonlet's hooks in its own folder; it can be renamed;
/// a workspace can be created with it or switched to it and back; deleting
/// it keeps the folder and puts the workspace back on the default.
#[tokio::test]
async fn claude_profiles_over_rpc() {
    use moonlet_proto::types::{ClaudeProfile, ProfileInfo, Workspace};
    let d = HomeDaemon::start(tempfile::tempdir().unwrap(), None).await;
    let mut c = d.client().await;
    let dir = d.home.path().join("claude-work");
    let p: ClaudeProfile = c
        .request(methods::PROFILE_CREATE, serde_json::json!({"name": "Work profile", "path": dir}))
        .await
        .unwrap();
    assert_eq!(p.name, "Work profile");
    let settings = std::fs::read_to_string(dir.join("settings.json")).unwrap();
    assert!(settings.contains("hook claude"), "{settings}");
    assert!(dir.join("skills/moonlet/SKILL.md").exists());
    let renamed: ClaudeProfile = c
        .request(methods::PROFILE_UPDATE, serde_json::json!({"id": p.id, "name": "Client"}))
        .await
        .unwrap();
    assert_eq!(renamed.name, "Client");
    let list: Vec<ProfileInfo> = c.request(methods::PROFILE_LIST, ()).await.unwrap();
    assert_eq!(list.len(), 1);
    assert_eq!(list[0].profile.name, "Client");
    assert!(list[0].hooks_installed);
    assert_eq!(list[0].account, None, "unknown until profile.status runs");

    let created: Workspace = c
        .request(methods::WORKSPACE_CREATE, serde_json::json!({"name": "Acme", "color": "blue", "claude_profile": p.id}))
        .await
        .unwrap();
    assert_eq!(created.claude_profile.as_deref(), Some(p.id.as_str()));
    let back: Workspace = c
        .request(methods::WORKSPACE_UPDATE, serde_json::json!({"id": created.id, "claude_profile": null}))
        .await
        .unwrap();
    assert_eq!(back.claude_profile, None);
    let unchanged: Workspace = c
        .request(methods::WORKSPACE_UPDATE, serde_json::json!({"id": created.id, "claude_profile": p.id}))
        .await
        .unwrap();
    let kept: Workspace = c
        .request(methods::WORKSPACE_UPDATE, serde_json::json!({"id": created.id, "name": "Acme Corp"}))
        .await
        .unwrap();
    assert_eq!(kept.claude_profile, unchanged.claude_profile, "absent leaves it as it is");
    let err = c
        .request::<_, Workspace>(methods::WORKSPACE_UPDATE, serde_json::json!({"id": created.id, "claude_profile": "nope"}))
        .await
        .unwrap_err();
    assert!(err.to_string().contains("no such Claude profile"), "{err}");

    let _: bool = c.request(methods::PROFILE_DELETE, serde_json::json!({"id": p.id})).await.unwrap();
    assert!(dir.join("settings.json").exists(), "the folder stays");
    let ws: Vec<Workspace> = c.request(methods::WORKSPACE_LIST, ()).await.unwrap();
    assert!(ws.iter().all(|w| w.claude_profile.is_none()));
}

/// X33: a profile whose hooks cannot be installed is not kept.
#[tokio::test]
async fn a_profile_whose_hooks_fail_is_not_created() {
    use moonlet_proto::types::ProfileInfo;
    let d = HomeDaemon::start(tempfile::tempdir().unwrap(), None).await;
    let mut c = d.client().await;
    let dir = d.home.path().join("claude-broken");
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("settings.json"), "[]").unwrap();
    let err = c
        .request::<_, serde_json::Value>(methods::PROFILE_CREATE, serde_json::json!({"name": "Broken", "path": dir}))
        .await
        .unwrap_err();
    assert!(err.to_string().contains("is not a JSON object"), "{err}");
    let list: Vec<ProfileInfo> = c.request(methods::PROFILE_LIST, ()).await.unwrap();
    assert!(list.is_empty());
}

/// X33: hooks.install and hooks.uninstall cover every profile's folder.
#[tokio::test]
async fn hooks_install_and_uninstall_cover_profile_folders() {
    let d = HomeDaemon::start(tempfile::tempdir().unwrap(), None).await;
    let mut c = d.client().await;
    let dir = d.home.path().join("claude-work");
    let _: serde_json::Value = c.request(methods::PROFILE_CREATE, serde_json::json!({"name": "Work", "path": dir})).await.unwrap();
    // Take the profile's hooks out by hand, as an older moonlet would have left them.
    std::fs::write(dir.join("settings.json"), "{}").unwrap();
    let _: serde_json::Value = c.request(methods::HOOKS_INSTALL, serde_json::json!({"claude": true, "codex": false})).await.unwrap();
    assert!(std::fs::read_to_string(dir.join("settings.json")).unwrap().contains("hook claude"));
    assert!(std::fs::read_to_string(d.home.path().join(".claude/settings.json")).unwrap().contains("hook claude"));
    let _: serde_json::Value = c.request(methods::HOOKS_UNINSTALL, ()).await.unwrap();
    assert!(!std::fs::read_to_string(dir.join("settings.json")).unwrap().contains("hook claude"));
    assert!(!dir.join("skills/moonlet/SKILL.md").exists());
}

/// X33: profile.status asks `claude auth status` with the profile's folder,
/// and profile.list remembers the account. A fake `claude` answers.
#[tokio::test]
async fn profile_status_reads_who_a_profile_is_signed_in_as() {
    use moonlet_proto::types::{ClaudeProfile, ProfileAccount, ProfileInfo};
    let d = fake_claude_daemon(
        r#"#!/bin/sh
if [ "$1 $2" = "auth status" ] && [ -n "$CLAUDE_CONFIG_DIR" ]; then
  echo '{"loggedIn": true, "authMethod": "claude.ai", "email": "jane@acme.example", "orgName": "Acme", "subscriptionType": "team"}'
else
  echo '{"loggedIn": false, "authMethod": "none"}'
fi
"#,
    )
    .await;
    let mut c = d.client().await;
    let p: ClaudeProfile = c
        .request(methods::PROFILE_CREATE, serde_json::json!({"name": "Work", "path": d.home.path().join("claude-work")}))
        .await
        .unwrap();
    let account: ProfileAccount = c.request(methods::PROFILE_STATUS, serde_json::json!({"id": p.id})).await.unwrap();
    assert_eq!(account, ProfileAccount { logged_in: true, email: Some("jane@acme.example".into()), org_name: Some("Acme".into()) });
    let list: Vec<ProfileInfo> = c.request(methods::PROFILE_LIST, ()).await.unwrap();
    assert_eq!(list[0].account.as_ref().map(|a| a.logged_in), Some(true));
    let default: ProfileAccount = c.request(methods::PROFILE_STATUS, serde_json::json!({})).await.unwrap();
    assert!(!default.logged_in);
}

/// X143: a fake `claude`, signed in, whose claude.ai connector needs
/// sign-in until it reads its connectors again. Its one tool counts the
/// status answers.
const CONNECTORS_CLAUDE: &str = r#"#!/bin/sh
if [ "$1 $2" = "auth status" ]; then
  echo '{"loggedIn": true, "authMethod": "claude.ai", "email": "jane@acme.example"}'
  exit 0
fi
state=needs-auth
n=0
while IFS= read -r line; do
  id=$(printf '%s' "$line" | sed -n 's/.*"request_id":"\([^"]*\)".*/\1/p')
  case "$line" in
    *'"subtype":"reload_connectors"'*)
      state=connected
      printf '{"type":"control_response","response":{"subtype":"success","request_id":"%s"}}\n' "$id" ;;
    *'"subtype":"mcp_status"'*)
      n=$((n + 1))
      printf '{"type":"control_response","response":{"subtype":"success","request_id":"%s","response":{"mcpServers":[{"name":"claude.ai Linear","status":"%s","config":{"type":"claudeai-proxy","url":"https://mcp.linear.app/mcp"},"scope":"claudeai","tools":[{"name":"answer-%s"}]}]}}}\n' "$id" "$state" "$n" ;;
  esac
done
"#;

/// X143: the app reports a finished sign-in with `profile.status
/// {id, after_sign_in}`; the Claude agents running in that profile's folder
/// then reconnect their claude.ai connectors. A plain status check
/// reconnects nothing.
#[tokio::test]
async fn a_finished_sign_in_reconnects_the_running_agents_connectors() {
    use moonlet_proto::types::{ClaudeProfile, Workspace};
    let d = fake_claude_daemon(CONNECTORS_CLAUDE).await;
    let mut c = d.client().await;
    let work: ClaudeProfile = c
        .request(methods::PROFILE_CREATE, serde_json::json!({"name": "Work", "path": d.home.path().join("claude-work")}))
        .await
        .unwrap();
    let ws: Vec<Workspace> = c.request(methods::WORKSPACE_LIST, ()).await.unwrap();
    let _: Workspace = c.request(methods::WORKSPACE_UPDATE, serde_json::json!({"id": ws[0].id, "claude_profile": work.id})).await.unwrap();
    let p = home_project(&d, &mut c).await;
    let s: moonlet_proto::types::Session = c
        .request(methods::SESSION_CREATE, serde_json::json!({"project_id": p.id, "name": "Gift cards", "agent": "claude", "workspace_id": ws[0].id}))
        .await
        .unwrap();
    let chat = s.terminals[0];
    let linear = async |c: &mut Client, answer: &str| -> String {
        let _: bool = c.request(methods::CHAT_MCP, serde_json::json!({"id": chat, "action": "refresh"})).await.unwrap();
        for _ in 0..100 {
            let st: moonlet_proto::types::ChatState = c.request(methods::CHAT_STATE, serde_json::json!({"id": chat})).await.unwrap();
            if let Some(s) = st.mcp_servers.unwrap_or_default().into_iter().find(|s| s.tools == [answer]) {
                return s.status;
            }
            tokio::time::sleep(Duration::from_millis(100)).await;
        }
        panic!("no status answer {answer}");
    };
    assert_eq!(linear(&mut c, "answer-1").await, "needs-auth");

    let _: serde_json::Value = c.request(methods::PROFILE_STATUS, serde_json::json!({"id": work.id})).await.unwrap();
    assert_eq!(linear(&mut c, "answer-2").await, "needs-auth", "a status check alone reconnects nothing");
    // The default profile's sign-in is another folder's.
    let _: serde_json::Value = c.request(methods::PROFILE_STATUS, serde_json::json!({"after_sign_in": true})).await.unwrap();
    assert_eq!(linear(&mut c, "answer-3").await, "needs-auth", "another profile's sign-in reconnects nothing");

    let _: serde_json::Value = c.request(methods::PROFILE_STATUS, serde_json::json!({"id": work.id, "after_sign_in": true})).await.unwrap();
    // The reload's own status answer, then the one asked for here.
    assert_eq!(linear(&mut c, "answer-5").await, "connected");
}

/// X33: starting refreshes the moonlet skill in every profile's folder too.
#[tokio::test]
async fn starting_refreshes_the_skill_of_every_profile() {
    let home = tempfile::tempdir().unwrap();
    let dir = home.path().join("claude-work");
    let skill = dir.join("skills/moonlet/SKILL.md");
    std::fs::create_dir_all(skill.parent().unwrap()).unwrap();
    std::fs::write(&skill, OLD_SKILL).unwrap();
    std::fs::create_dir_all(home.path().join(".moonlet")).unwrap();
    let state = serde_json::json!({"version": 3, "profiles": [{"id": "p1", "name": "Work", "path": dir, "created_at": 0}]});
    std::fs::write(home.path().join(".moonlet/state.json"), state.to_string()).unwrap();
    let d = HomeDaemon::start(home, None).await;
    let mut text = String::new();
    for _ in 0..100 {
        text = std::fs::read_to_string(&skill).unwrap();
        if text != OLD_SKILL {
            break;
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    drop(d);
    assert!(text.contains("term read"), "{text}");
}

/// X36: claude.version asks the `claude` agents run for its version, and
/// claude.update runs `claude update`, streaming its lines to every client
/// and refusing a second run meanwhile. A fake `claude` answers.
#[tokio::test]
async fn claude_update_streams_the_lines_of_claude_update() {
    // The lines `claude update` 2.1.292 prints for a native install.
    let d = fake_claude_daemon(
        r#"#!/bin/sh
case "$1" in
  --version) echo "2.1.292 (Claude Code)" ;;
  update)
    echo "Current version: 2.1.292"
    echo "Checking for updates to latest version..."
    echo "Updating to 2.1.296..."
    sleep 1
    echo "Successfully updated from 2.1.292 to version 2.1.296"
    ;;
esac
"#,
    )
    .await;
    let mut c = d.client().await;
    let version: serde_json::Value = c.request(methods::CLAUDE_VERSION, ()).await.unwrap();
    assert_eq!(version, serde_json::json!({"version": "2.1.292", "updating": false}));

    let mut watcher = d.client().await;
    let mut second = d.client().await;
    let run = tokio::spawn(async move { c.request::<_, serde_json::Value>(methods::CLAUDE_UPDATE, ()).await.unwrap() });
    let mut lines = Vec::new();
    let mut done = None;
    let deadline = tokio::time::Instant::now() + Duration::from_secs(10);
    while done.is_none() {
        let f = tokio::time::timeout_at(deadline, watcher.next_frame()).await.expect("timeout").unwrap().unwrap();
        let Frame::Json(Message::Event { name, data }) = f else { continue };
        if name == methods::EV_CLAUDE_UPDATE_OUTPUT {
            let line = data["line"].as_str().unwrap().to_string();
            // Mid-run, with the fake asleep: a second client sees the run
            // and cannot start another.
            if line == "Updating to 2.1.296..." {
                let version: serde_json::Value = second.request(methods::CLAUDE_VERSION, ()).await.unwrap();
                assert_eq!(version, serde_json::json!({"version": "2.1.292", "updating": true}));
                let busy = second.request::<_, serde_json::Value>(methods::CLAUDE_UPDATE, ()).await.unwrap_err();
                assert!(busy.to_string().contains("Claude Code is already updating"), "{busy}");
            }
            lines.push(line);
        } else if name == methods::EV_CLAUDE_UPDATE_DONE {
            done = Some(data);
        }
    }
    assert_eq!(
        lines,
        [
            "Current version: 2.1.292",
            "Checking for updates to latest version...",
            "Updating to 2.1.296...",
            "Successfully updated from 2.1.292 to version 2.1.296"
        ]
    );
    let result = serde_json::json!({
        "ok": true,
        "output": "Current version: 2.1.292\nChecking for updates to latest version...\nUpdating to 2.1.296...\nSuccessfully updated from 2.1.292 to version 2.1.296\n"
    });
    // Every window learns how it ended, not only the one that asked.
    assert_eq!(done, Some(result.clone()));
    assert_eq!(run.await.unwrap(), result);
    let version: serde_json::Value = second.request(methods::CLAUDE_VERSION, ()).await.unwrap();
    assert_eq!(version["updating"], false);
}

/// A clone `repo` of the bare `origin.git`, both under `root`, with one
/// commit on `main` pushed.
fn repo_with_origin(root: &std::path::Path) -> (PathBuf, PathBuf) {
    let git = |dir: &std::path::Path, args: &[&str]| git_in(dir, args).unwrap();
    let (origin, repo) = (root.join("origin.git"), root.join("repo"));
    git(root, &["init", "-q", "--bare", "-b", "main", origin.to_str().unwrap()]);
    git(root, &["clone", "-q", origin.to_str().unwrap(), repo.to_str().unwrap()]);
    git(&repo, &["commit", "-q", "--allow-empty", "-m", "init"]);
    git(&repo, &["push", "-q", "origin", "main"]);
    (origin, repo)
}

/// [`repo_with_origin`] in the daemon's home, added as a project.
async fn project_with_origin(
    d: &TestDaemon,
    c: &mut Client,
) -> (PathBuf, PathBuf, moonlet_proto::types::Project) {
    let (origin, repo) = repo_with_origin(d.home.path());
    let p = c
        .request(methods::PROJECT_ADD, serde_json::json!({"path": repo}))
        .await
        .unwrap();
    (origin, repo, p)
}

/// A git repository with one commit, added as a project.
async fn project_with_repo(
    d: &TestDaemon,
    c: &mut Client,
) -> (PathBuf, moonlet_proto::types::Project) {
    project_in(d.home.path(), c).await
}

/// A git repository under `home` added as a project.
async fn project_in(home: &std::path::Path, c: &mut Client) -> (PathBuf, moonlet_proto::types::Project) {
    let repo = home.join("repo");
    std::fs::create_dir(&repo).unwrap();
    for args in [
        &["init", "-q", "-b", "main"][..],
        &[
            "-c",
            "user.name=t",
            "-c",
            "user.email=t@t",
            "commit",
            "-q",
            "--allow-empty",
            "-m",
            "init",
        ],
    ] {
        assert!(
            Command::new("git")
                .args(args)
                .current_dir(&repo)
                .status()
                .unwrap()
                .success(),
            "git {args:?}"
        );
    }
    let p = c
        .request(methods::PROJECT_ADD, serde_json::json!({"path": repo}))
        .await
        .unwrap();
    (repo, p)
}

#[tokio::test]
async fn a_session_started_from_a_task_keeps_its_link() {
    use moonlet_proto::types::Session;
    let d = TestDaemon::start().await;
    let mut c = d.client().await;
    let (_, p) = project_with_repo(&d, &mut c).await;
    let task = serde_json::json!({
        "connection": "linear:acme",
        "key": "MOON-151",
        "url": "https://linear.app/acme/issue/MOON-151/drag-sessions"
    });
    let s: Session = c
        .request(
            methods::SESSION_CREATE,
            serde_json::json!({
                "project_id": p.id,
                "name": "Drag sessions between sections",
                "branch": "moon-151-drag-sessions-between-sections",
                "task": task,
            }),
        )
        .await
        .unwrap();
    assert_eq!(serde_json::to_value(&s.task).unwrap(), task);
    let all: Vec<Session> = c.request(methods::SESSION_LIST, ()).await.unwrap();
    assert_eq!(serde_json::to_value(&all[0].task).unwrap(), task);
}

#[tokio::test]
async fn a_session_can_be_linked_to_a_task_and_unlinked() {
    use moonlet_proto::types::Session;
    let d = TestDaemon::start().await;
    let mut c = d.client().await;
    let (_, p) = project_with_repo(&d, &mut c).await;
    let s: Session = c
        .request(
            methods::SESSION_CREATE,
            serde_json::json!({"project_id": p.id, "name": "Changelog themes", "branch": "themes"}),
        )
        .await
        .unwrap();
    assert_eq!(s.task, None);
    let task = serde_json::json!({
        "connection": "linear:acme",
        "key": "CDK-41",
        "url": "https://linear.app/acme/issue/CDK-41/changelog-themes"
    });
    let linked: Session = c
        .request(
            methods::SESSION_UPDATE,
            serde_json::json!({"id": s.id, "task": task}),
        )
        .await
        .unwrap();
    assert_eq!(serde_json::to_value(&linked.task).unwrap(), task);
    assert!(!linked.task_unlinked);

    // A rename leaves the link alone.
    let renamed: Session = c
        .request(
            methods::SESSION_UPDATE,
            serde_json::json!({"id": s.id, "name": "Themes"}),
        )
        .await
        .unwrap();
    assert_eq!(serde_json::to_value(&renamed.task).unwrap(), task);

    let unlinked: Session = c
        .request(
            methods::SESSION_UPDATE,
            serde_json::json!({"id": s.id, "task": null}),
        )
        .await
        .unwrap();
    assert_eq!(unlinked.task, None);
    assert!(unlinked.task_unlinked);

    // Linking again ends the unlinked state.
    let relinked: Session = c
        .request(
            methods::SESSION_UPDATE,
            serde_json::json!({"id": s.id, "task": task}),
        )
        .await
        .unwrap();
    assert_eq!(serde_json::to_value(&relinked.task).unwrap(), task);
    assert!(!relinked.task_unlinked);
}

/// `git worktree add -q <args> <dir>` in `repo`, returning `dir` as git
/// reports it.
fn add_worktree(repo: &std::path::Path, args: &[&str], dir: &std::path::Path) -> String {
    assert!(
        Command::new("git")
            .args(["worktree", "add", "-q"])
            .args(args)
            .arg(dir)
            .current_dir(repo)
            .status()
            .unwrap()
            .success()
    );
    std::fs::canonicalize(dir).unwrap().display().to_string()
}

#[tokio::test]
async fn worktrees_made_outside_moonlet_are_listed_and_can_be_adopted() {
    use moonlet_proto::types::Session;
    let d = TestDaemon::start().await;
    let mut c = d.client().await;
    let (repo, p) = project_with_repo(&d, &mut c).await;
    let wt = add_worktree(&repo, &["-b", "moon-149-host-health"], &d.home.path().join("moon-149-host-health"));
    // The same worktree reached through a symlink, as `/var` is on macOS. The
    // link sits outside home, so nothing walking home loops through it.
    let links = tempfile::tempdir().unwrap();
    let link = links.path().join("home");
    std::os::unix::fs::symlink(d.home.path(), &link).unwrap();
    let wt_as_given = link.join("moon-149-host-health");

    let list: serde_json::Value = c
        .request(methods::PROJECT_WORKTREES, serde_json::json!({"id": p.id}))
        .await
        .unwrap();
    let list = list.as_array().unwrap();
    // The project's own checkout is not one of its worktrees.
    assert_eq!(list.len(), 1, "{list:?}");
    assert_eq!(list[0]["path"], wt);
    assert_eq!(list[0]["branch"], "moon-149-host-health");
    assert!(list[0]["last_commit_ms"].as_u64().unwrap() > 1_600_000_000_000);

    let s: Session = c
        .request(
            methods::SESSION_CREATE,
            serde_json::json!({
                "project_id": p.id,
                "name": "Show remote host health in the sidebar footer",
                // The path as the user's temp dir spells it, not as git does.
                "worktree": wt_as_given.display().to_string(),
            }),
        )
        .await
        .unwrap();
    assert_eq!(s.path, wt);
    assert_eq!(s.branch, "moon-149-host-health");

    // Only a worktree of the project, on a branch, can be adopted.
    let adopt = |dir: String| serde_json::json!({"project_id": p.id, "name": "Adopt", "worktree": dir});
    let err = c
        .request::<_, Session>(methods::SESSION_CREATE, adopt(repo.display().to_string()))
        .await
        .unwrap_err();
    assert!(err.to_string().contains("is not a worktree of this project"), "{err}");
    let detached = add_worktree(&repo, &["--detach"], &d.home.path().join("detached"));
    let err = c
        .request::<_, Session>(methods::SESSION_CREATE, adopt(detached))
        .await
        .unwrap_err();
    assert!(err.to_string().contains("is on a detached HEAD"), "{err}");

    // A worktree a session already uses cannot be adopted twice.
    let err = c
        .request::<_, Session>(
            methods::SESSION_CREATE,
            serde_json::json!({"project_id": p.id, "name": "Again", "worktree": wt}),
        )
        .await
        .unwrap_err();
    assert!(err.to_string().contains("is used by session"), "{err}");
    let err = c
        .request::<_, Session>(
            methods::SESSION_CREATE,
            serde_json::json!({"project_id": p.id, "name": "Again", "worktree": wt_as_given}),
        )
        .await
        .unwrap_err();
    assert!(err.to_string().contains("is used by session"), "{err}");
}

/// Writes an executable script at `path`.
fn write_script(path: &std::path::Path, script: &str) {
    use std::os::unix::fs::PermissionsExt;
    std::fs::write(path, script).unwrap();
    std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o755)).unwrap();
}

/// A daemon whose `gh` is `script`. moonletd takes PATH from a login shell, so
/// the fake goes first in every startup file of a scratch HOME (as the e2e
/// world does). The temp dirs live as long as the daemon is used.
async fn fake_gh_daemon(script: &str) -> (TestDaemon, Vec<tempfile::TempDir>) {
    let bin = tempfile::tempdir().unwrap();
    write_script(&bin.path().join("gh"), script);
    let home = tempfile::tempdir().unwrap();
    let first = format!("PATH=\"{}:$PATH\"; export PATH\n", bin.path().display());
    for rc in [".profile", ".zshenv", ".zprofile", ".zshrc"] {
        std::fs::write(home.path().join(rc), &first).unwrap();
    }
    let d = TestDaemon::start_with(&[
        ("HOME", home.path().display().to_string()),
        ("SHELL", "/bin/zsh".into()),
        ("GH_LOG", bin.path().join("gh.log").display().to_string()),
    ])
    .await;
    (d, vec![bin, home])
}

/// A login shell that does not print its environment in time (as during an
/// upgrade on a busy Mac) leaves terminals and agents the PATH the daemon
/// inherited, not a bare system one that lacks `~/.local/bin` and the like.
/// The shell is waited for once, 20 s, and not tried again: a shell that
/// hangs holds the daemon back by that and no more.
#[tokio::test]
async fn a_slow_login_shell_leaves_the_inherited_path() {
    let began = std::time::Instant::now();
    // Outside the temporary folders, which the inherited PATH leaves out.
    std::fs::create_dir_all(env!("CARGO_TARGET_TMPDIR")).unwrap();
    let bin = tempfile::tempdir_in(env!("CARGO_TARGET_TMPDIR")).unwrap();
    write_script(&bin.path().join("gh"), "#!/bin/sh\necho '{\"number\":7,\"title\":\"Gift cards\",\"body\":\"\",\"url\":\"https://github.com/acme/web/issues/7\",\"state\":\"OPEN\",\"stateReason\":\"\",\"assignees\":[],\"labels\":[],\"updatedAt\":\"2026-10-14T09:00:00Z\",\"closedByPullRequestsReferences\":[]}'\n");
    let shell = bin.path().join("slow-shell");
    write_script(&shell, "#!/bin/sh\nexec sleep 30\n");
    let d = TestDaemon::start_with(&[
        ("SHELL", shell.display().to_string()),
        ("PATH", format!("{}:/usr/bin:/bin", bin.path().display())),
    ])
    .await;
    let mut c = d.client().await;
    let (repo, _) = project_with_repo(&d, &mut c).await;
    let task: serde_json::Value = c
        .request(methods::GH_TASK, serde_json::json!({"path": repo, "repo": "acme/web", "number": 7}))
        .await
        .unwrap();
    assert_eq!(task["title"].as_str(), Some("Gift cards"));
    // One wait of 20 s; a retry after the timeout would make it 40 s.
    assert!(began.elapsed() < Duration::from_secs(35), "{:?}", began.elapsed());
}

#[tokio::test]
async fn one_github_issue_by_its_number_through_gh() {
    // A fake gh that prints one issue as `gh issue view --json` does.
    let (d, dirs) = fake_gh_daemon(
        "#!/bin/sh\necho \"$@\" >> \"$GH_LOG\"\ncat <<'JSON'\n{\"number\":7,\"title\":\"Gift cards\",\"body\":\"\",\"url\":\"https://github.com/acme/web/issues/7\",\"state\":\"OPEN\",\"stateReason\":\"\",\"assignees\":[],\"labels\":[],\"updatedAt\":\"2026-10-14T09:00:00Z\",\"closedByPullRequestsReferences\":[]}\nJSON\n",
    )
    .await;
    let mut c = d.client().await;
    let (repo, _) = project_with_repo(&d, &mut c).await;
    let task: serde_json::Value = c
        .request(methods::GH_TASK, serde_json::json!({"path": repo, "repo": "acme/web", "number": 7}))
        .await
        .unwrap();
    assert_eq!((task["repo"].as_str(), task["number"].as_u64(), task["title"].as_str()), (Some("acme/web"), Some(7), Some("Gift cards")));
    let asked = std::fs::read_to_string(dirs[0].path().join("gh.log")).unwrap();
    assert!(asked.starts_with("issue view 7 --repo acme/web --json "), "{asked}");
    // Only an owner/name repository reaches gh.
    let err = c
        .request::<_, serde_json::Value>(methods::GH_TASK, serde_json::json!({"path": repo, "repo": "--help", "number": 7}))
        .await
        .unwrap_err();
    assert!(err.to_string().contains("not a GitHub repository"), "{err}");
}

#[tokio::test]
async fn a_pr_context_holds_its_reviews_and_comments() {
    // A fake gh that answers `pr view` and the line comments' `api` call
    // with one each, and fails the line comments of #215, as for a fork.
    let (d, dirs) = fake_gh_daemon(
        "#!/bin/sh\necho \"$@\" >> \"$GH_LOG\"\n\
         case \"$1 $2\" in\n\
         \"pr view\") cat <<'JSON'\n{\"author\":{\"login\":\"sam-rivera\"},\"body\":\"Fixes #279.\",\"reviews\":[{\"author\":{\"login\":\"jo-park\"},\"authorAssociation\":\"MEMBER\",\"state\":\"CHANGES_REQUESTED\",\"body\":\"Keep Security for admins.\"}],\"comments\":[]}\nJSON\n;;\n\
         \"api repos/{owner}/{repo}/pulls/215/comments?per_page=100\") echo 'HTTP 404: Not Found' >&2; exit 1;;\n\
         \"api \"*) cat <<'JSON'\n[{\"user\":{\"login\":\"lee-moreno\"},\"author_association\":\"COLLABORATOR\",\"path\":\"src/nav/SideNav.tsx\",\"line\":12,\"original_line\":12,\"body\":\"Drop the footer link too.\"}]\nJSON\n;;\n\
         esac\n",
    )
    .await;
    let mut c = d.client().await;
    let (repo, _) = project_with_repo(&d, &mut c).await;
    let text: String = c.request(methods::GH_PR_CONTEXT, serde_json::json!({"path": repo, "number": 214})).await.unwrap();
    assert_eq!(
        text,
        "Fixes #279.\n\nReviews:\n- @jo-park, changes requested: Keep Security for admins.\n\nReview comments:\n- @lee-moreno on src/nav/SideNav.tsx:12: Drop the footer link too."
    );
    let asked = std::fs::read_to_string(dirs[0].path().join("gh.log")).unwrap();
    assert!(asked.contains("pr view 214 --json author,body,reviews,comments\napi repos/{owner}/{repo}/pulls/214/comments?per_page=100\n"), "{asked}");
    // Without its line comments, the rest still comes.
    let text: String = c.request(methods::GH_PR_CONTEXT, serde_json::json!({"path": repo, "number": 215})).await.unwrap();
    assert_eq!(text, "Fixes #279.\n\nReviews:\n- @jo-park, changes requested: Keep Security for admins.");
}

/// A daemon in a scratch HOME whose `gh` is `script`, which can log its
/// arguments to `$GH_LOG` (`bin/gh.log` in that home). Unlike
/// [`fake_gh_daemon`] it can restart on the same home.
async fn fake_gh_home_daemon(script: &str) -> HomeDaemon {
    let home = tempfile::tempdir().unwrap();
    let bin = home.path().join("bin");
    std::fs::create_dir_all(&bin).unwrap();
    write_script(&bin.join("gh"), script);
    let first = format!("PATH=\"{}:$PATH\"; export PATH\n", bin.display());
    for rc in [".profile", ".zshenv", ".zprofile", ".zshrc", ".bash_profile"] {
        std::fs::write(home.path().join(rc), &first).unwrap();
    }
    let path = format!("{}:/usr/bin:/bin", bin.display());
    let log = bin.join("gh.log").display().to_string();
    HomeDaemon::start_with(home, Some(&path), vec![("GH_LOG".into(), log)]).await
}

/// [`fake_gh_home_daemon`] whose own PR checks (X116) run every
/// `unit_ms` instead of every minute.
async fn fake_gh_watch_daemon(script: &str, unit_ms: u64) -> HomeDaemon {
    let home = tempfile::tempdir().unwrap();
    let bin = home.path().join("bin");
    std::fs::create_dir_all(&bin).unwrap();
    write_script(&bin.join("gh"), script);
    let first = format!("PATH=\"{}:$PATH\"; export PATH\n", bin.display());
    for rc in [".profile", ".zshenv", ".zprofile", ".zshrc", ".bash_profile"] {
        std::fs::write(home.path().join(rc), &first).unwrap();
    }
    let path = format!("{}:/usr/bin:/bin", bin.display());
    let log = bin.join("gh.log").display().to_string();
    let env = vec![("GH_LOG".into(), log), ("MOONLET_TEST_PR_WATCH_MS".into(), unit_ms.to_string())];
    HomeDaemon::start_with(home, Some(&path), env).await
}

/// A fake `gh` whose PR #12, made after the session, is in the state the
/// file `$GH_LOG.state` holds (`OPEN` while there is none).
const GH_PR_IN_STATE_FILE: &str = "#!/bin/sh\necho \"$@\" >> \"$GH_LOG\"\n\
     state=OPEN; [ -f \"$GH_LOG.state\" ] && state=$(cat \"$GH_LOG.state\")\n\
     pr=\"{\\\"number\\\":12,\\\"url\\\":\\\"https://github.com/acme/web/pull/12\\\",\\\"state\\\":\\\"$state\\\",\\\"title\\\":\\\"Gift cards\\\",\\\"isDraft\\\":false,\\\"reviewDecision\\\":\\\"\\\",\\\"statusCheckRollup\\\":[],\\\"headRefOid\\\":\\\"4b825dc\\\",\\\"createdAt\\\":\\\"2099-01-01T00:00:00Z\\\"}\"\n\
     case \"$1 $2\" in\n\
     \"pr list\") echo \"[$pr]\";;\n\
     \"pr view\") echo \"$pr\";;\n\
     *) exit 1;;\n\
     esac\n";

/// Session `id` as `session.list` has it, once `done` holds for it, within
/// 15 s.
async fn session_once(c: &mut Client, id: &str, done: impl Fn(&moonlet_proto::types::Session) -> bool) -> moonlet_proto::types::Session {
    let until = std::time::Instant::now() + Duration::from_secs(15);
    loop {
        let list: Vec<moonlet_proto::types::Session> = c.request(methods::SESSION_LIST, ()).await.unwrap();
        let s = list.into_iter().find(|s| s.id == id).expect("the session is listed");
        if done(&s) || std::time::Instant::now() > until {
            return s;
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
}

/// A fake `gh` whose PR #12, made after the session, is in the state the
/// file `$GH_LOG.state` holds (`OPEN` while there is none), its head the
/// commit in `$GH_LOG.head`.
const GH_PR_AT_HEAD_IN_FILE: &str = "#!/bin/sh\necho \"$@\" >> \"$GH_LOG\"\n\
     state=OPEN; [ -f \"$GH_LOG.state\" ] && state=$(cat \"$GH_LOG.state\")\n\
     pr=\"{\\\"number\\\":12,\\\"url\\\":\\\"https://github.com/acme/web/pull/12\\\",\\\"state\\\":\\\"$state\\\",\\\"title\\\":\\\"Gift cards\\\",\\\"isDraft\\\":false,\\\"reviewDecision\\\":\\\"\\\",\\\"statusCheckRollup\\\":[],\\\"headRefOid\\\":\\\"$(cat \"$GH_LOG.head\")\\\",\\\"createdAt\\\":\\\"2099-01-01T00:00:00Z\\\"}\"\n\
     case \"$1 $2\" in\n\
     \"pr list\") echo \"[$pr]\";;\n\
     \"pr view\") echo \"$pr\";;\n\
     *) exit 1;;\n\
     esac\n";

/// A session with a commit of its own pushed to a bare origin, that commit
/// being the head of its PR #12 as `gh` has it. Returns the origin too.
async fn session_with_pushed_pr(d: &HomeDaemon, c: &mut Client) -> (PathBuf, PathBuf, moonlet_proto::types::Session) {
    let (origin, repo) = repo_with_origin(d.home.path());
    let p: moonlet_proto::types::Project = c.request(methods::PROJECT_ADD, serde_json::json!({"path": repo})).await.unwrap();
    let s = new_session(c, &p.id, "Gift cards").await;
    let dir = std::path::Path::new(&s.path);
    git_in(dir, &["commit", "-q", "--allow-empty", "-m", "gift cards"]).unwrap();
    git_in(dir, &["push", "-q", "-u", "origin", "HEAD"]).unwrap();
    std::fs::write(d.home.path().join("bin/gh.log.head"), git_in(dir, &["rev-parse", "HEAD"]).unwrap()).unwrap();
    (origin, repo, s)
}

/// Pushes one more commit to the session's branch, after its PR's head.
fn push_after_the_merge(s: &moonlet_proto::types::Session) -> String {
    let dir = std::path::Path::new(&s.path);
    git_in(dir, &["commit", "-q", "--allow-empty", "-m", "later"]).unwrap();
    git_in(dir, &["push", "-q", "origin", "HEAD"]).unwrap();
    git_in(dir, &["rev-parse", "HEAD"]).unwrap()
}

/// X55: the user's Archive deletes a merged PR's branch on origin only while
/// it is at the head the daemon knows, whatever the app sends.
#[tokio::test]
async fn archiving_keeps_on_origin_a_branch_that_moved_on_after_its_merge() {
    use moonlet_proto::types::SessionArchived;
    for moved in [true, false] {
        let d = fake_gh_home_daemon(GH_PR_AT_HEAD_IN_FILE).await;
        let mut c = d.client().await;
        let (origin, repo, s) = session_with_pushed_pr(&d, &mut c).await;
        std::fs::write(d.home.path().join("bin/gh.log.state"), "MERGED").unwrap();
        let pr: serde_json::Value = c.request(methods::GH_PR_STATUS, serde_json::json!({"path": s.path})).await.unwrap();
        assert_eq!(pr["state"], "merged", "{pr}");
        let mut ask = serde_json::json!({"id": s.id, "delete_branch": true, "delete_remote": true});
        if moved {
            ask["merged_head"] = push_after_the_merge(&s).into();
        }

        let done: SessionArchived = c.request(methods::SESSION_ARCHIVE, ask).await.unwrap();

        let kept = moved.then(|| "kept on origin: it has commits its merged PR doesn't have".to_string());
        assert_eq!(done.remote_error, kept, "moved: {moved}");
        assert_eq!(git_in(&repo, &["branch", "--list", &s.branch]).unwrap(), "");
        let on_origin = git_in(&origin, &["for-each-ref", "--format=%(subject)", &format!("refs/heads/{}", s.branch)]).unwrap();
        assert_eq!(on_origin, if moved { "later" } else { "" });
    }
}

/// X116: the daemon's own archive does the same.
#[tokio::test]
async fn archive_on_merge_keeps_on_origin_a_branch_that_moved_on() {
    for moved in [true, false] {
        let d = fake_gh_watch_daemon(GH_PR_AT_HEAD_IN_FILE, 100).await;
        let mut c = d.client().await;
        let _: serde_json::Value = c
            .request(methods::GIT_SET_SETTINGS, serde_json::json!({"archive_on_merge": true, "delete_remote_branch": true}))
            .await
            .unwrap();
        let (origin, repo, s) = session_with_pushed_pr(&d, &mut c).await;
        if moved {
            push_after_the_merge(&s);
        }
        std::fs::write(d.home.path().join("bin/gh.log.state"), "MERGED").unwrap();

        let after = session_once(&mut c, &s.id, |s| s.archived).await;

        assert!(after.archived, "moved: {moved}: {after:?}");
        let mut record = serde_json::json!({"pr": 12, "state": "archived", "merged": true});
        if moved {
            record["reason"] = "kept on origin: it has commits its merged PR doesn't have".into();
        }
        assert_eq!(serde_json::to_value(&after.auto_archive).unwrap(), record, "moved: {moved}");
        assert_eq!(git_in(&repo, &["branch", "--list", &s.branch]).unwrap(), "");
        let on_origin = git_in(&origin, &["for-each-ref", "--format=%(subject)", &format!("refs/heads/{}", s.branch)]).unwrap();
        assert_eq!(on_origin, if moved { "later" } else { "" }, "moved: {moved}");
    }
}

/// X116: with "Archive when its pull request merges" on, the daemon checks
/// a session's open PR by itself, and archives the session once it merged,
/// as the Git settings say: worktree removed.
#[tokio::test]
async fn a_session_is_archived_by_the_daemon_once_its_pr_merges() {
    let d = fake_gh_watch_daemon(GH_PR_IN_STATE_FILE, 100).await;
    let mut c = d.client().await;
    let _: serde_json::Value = c.request(methods::GIT_SET_SETTINGS, serde_json::json!({"archive_on_merge": true})).await.unwrap();
    let p = home_project(&d, &mut c).await;
    let s = new_session(&mut c, &p.id, "Gift cards").await;
    let until = std::time::Instant::now() + Duration::from_secs(15);
    loop {
        let known: serde_json::Value = c.request(methods::GH_PR_KNOWN, serde_json::json!({})).await.unwrap();
        if known[&s.id]["pr"]["state"] == "open" {
            break;
        }
        assert!(std::time::Instant::now() < until, "the daemon never looked the PR up: {:?}", gh_pr_calls(&d));
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    assert!(!session_once(&mut c, &s.id, |_| false).await.archived, "an open PR's session stays");

    std::fs::write(d.home.path().join("bin/gh.log.state"), "MERGED").unwrap();
    let after = session_once(&mut c, &s.id, |s| s.archived).await;

    assert!(after.archived, "{after:?}");
    assert_eq!(
        serde_json::to_value(&after.auto_archive).unwrap(),
        serde_json::json!({"pr": 12, "state": "archived", "merged": true})
    );
    assert!(!std::path::Path::new(&s.path).exists(), "the worktree folder is removed");
}

/// X116: with the setting off, the daemon asks GitHub nothing by itself.
#[tokio::test]
async fn with_archiving_on_merge_off_the_daemon_checks_no_prs() {
    let d = fake_gh_watch_daemon(GH_PR_IN_STATE_FILE, 50).await;
    let mut c = d.client().await;
    let p = home_project(&d, &mut c).await;
    let s = new_session(&mut c, &p.id, "Gift cards").await;
    tokio::time::sleep(Duration::from_millis(1000)).await;
    assert_eq!(gh_pr_calls(&d), Vec::<String>::new());
    assert!(!session_once(&mut c, &s.id, |_| false).await.archived);
}

/// X116: a closed PR archives its session only when it ends at the
/// session branch's last commit, so a PR from a fork that shares the
/// branch's name cannot archive it.
#[tokio::test]
async fn a_closed_pr_that_does_not_end_at_the_branch_archives_nothing() {
    let d = fake_gh_watch_daemon(GH_PR_IN_STATE_FILE, 100).await;
    std::fs::write(d.home.path().join("bin/gh.log.state"), "CLOSED").unwrap();
    let mut c = d.client().await;
    let p = home_project(&d, &mut c).await;
    let s = new_session(&mut c, &p.id, "Gift cards").await;
    let _: serde_json::Value = c.request(methods::GIT_SET_SETTINGS, serde_json::json!({"archive_on_merge": true, "archive_on_close": true})).await.unwrap();

    let refused = session_once(&mut c, &s.id, |s| s.auto_archive.is_some()).await;

    assert!(!refused.archived);
    assert_eq!(
        serde_json::to_value(&refused.auto_archive).unwrap(),
        serde_json::json!({"pr": 12, "state": "refused", "reason": "the closed PR does not end at this branch's last commit", "merged": false})
    );
}

/// X116: a merged session with an uncommitted file is not archived and
/// says why; once the file is gone, the next check archives it.
#[tokio::test]
async fn a_merged_session_with_work_only_here_waits_until_the_work_is_gone() {
    let d = fake_gh_watch_daemon(GH_PR_IN_STATE_FILE, 100).await;
    std::fs::write(d.home.path().join("bin/gh.log.state"), "MERGED").unwrap();
    let mut c = d.client().await;
    let p = home_project(&d, &mut c).await;
    let s = new_session(&mut c, &p.id, "Gift cards").await;
    let draft = std::path::Path::new(&s.path).join("notes.md");
    std::fs::write(&draft, "todo").unwrap();
    let _: serde_json::Value = c.request(methods::GIT_SET_SETTINGS, serde_json::json!({"archive_on_merge": true})).await.unwrap();

    let refused = session_once(&mut c, &s.id, |s| s.auto_archive.is_some()).await;
    assert!(!refused.archived);
    assert_eq!(
        serde_json::to_value(&refused.auto_archive).unwrap(),
        serde_json::json!({"pr": 12, "state": "refused", "reason": "1 uncommitted file", "merged": true})
    );

    std::fs::remove_file(&draft).unwrap();
    let after = session_once(&mut c, &s.id, |s| s.archived).await;
    assert!(after.archived, "{after:?}");
}

/// A daemon whose terminals find `gh` and `claude` as the scripts given,
/// with its own PR checks (X116, X117) every `unit_ms`.
async fn fake_gh_and_claude_daemon(gh: &str, claude: &str, unit_ms: u64) -> HomeDaemon {
    let home = tempfile::tempdir().unwrap();
    let bin = home.path().join("bin");
    std::fs::create_dir_all(&bin).unwrap();
    write_script(&bin.join("gh"), gh);
    write_script(&bin.join("claude"), claude);
    let first = format!("PATH=\"{}:$PATH\"; export PATH\n", bin.display());
    for rc in [".profile", ".zshenv", ".zprofile", ".zshrc", ".bash_profile"] {
        std::fs::write(home.path().join(rc), &first).unwrap();
    }
    let path = format!("{}:/usr/bin:/bin", bin.display());
    let log = bin.join("gh.log").display().to_string();
    let env = vec![("GH_LOG".into(), log), ("MOONLET_TEST_PR_WATCH_MS".into(), unit_ms.to_string())];
    HomeDaemon::start_with(home, Some(&path), env).await
}

/// A fake `gh` for auto-fix (X117): the user is sam-rivera, whose open
/// PR #12 failed its `test` check on abc1234. Its reviews are the file
/// `$GH_LOG.view` (none while there is none), and `$GH_LOG.updated` is its
/// `updatedAt`.
const GH_FAILING_PR: &str = r#"#!/bin/sh
echo "$@" >> "$GH_LOG"
case "$*" in
  "api user --jq .login") echo sam-rivera; exit 0 ;;
  *author,body,reviews,comments*) cat "$GH_LOG.view" 2>/dev/null || echo '{"author":{"login":"sam-rivera"},"body":"","reviews":[],"comments":[]}'; exit 0 ;;
  "api repos/"*) echo '[]'; exit 0 ;;
esac
updated=2099-01-01T00:00:00Z; [ -f "$GH_LOG.updated" ] && updated=$(cat "$GH_LOG.updated")
pr='{"number":12,"url":"https://github.com/acme/web/pull/12","state":"OPEN","title":"Gift cards","isDraft":false,"reviewDecision":"","statusCheckRollup":[{"__typename":"CheckRun","name":"test","status":"COMPLETED","conclusion":"FAILURE","detailsUrl":"https://github.com/acme/web/actions/runs/1/job/2"}],"headRefOid":"abc1234def","createdAt":"2099-01-01T00:00:00Z","updatedAt":"'$updated'"}'
case "$1 $2" in
  "pr list") echo "[$pr]" ;;
  "pr view") echo "$pr" ;;
  *) exit 1 ;;
esac
"#;

/// X117: with auto-fix on, a PR opened afterwards whose checks failed puts
/// one Auto-fix message in the session's Claude chat, once per commit; a
/// teammate's review comes as a second message.
#[tokio::test]
async fn auto_fix_sends_failed_checks_once_and_then_a_review_to_the_sessions_claude() {
    let d = fake_gh_and_claude_daemon(GH_FAILING_PR, FAKE_CLAUDE, 100).await;
    let mut c = d.client().await;
    let _: serde_json::Value = c.request(methods::GIT_SET_SETTINGS, serde_json::json!({"auto_fix_prs": true})).await.unwrap();
    let p = home_project(&d, &mut c).await;
    let s: moonlet_proto::types::Session =
        c.request(methods::SESSION_CREATE, serde_json::json!({"project_id": p.id, "name": "Gift cards", "agent": "claude"})).await.unwrap();
    let user = {
        let p = std::path::Path::new(&s.path).join("claude-user");
        move || std::fs::read_to_string(&p).unwrap_or_default()
    };

    let sent = until_contains(user.clone(), "[Auto-fix] Checks failed on #12 (abc1234): test.").await;
    assert!(sent.contains("- test: https://github.com/acme/web/actions/runs/1/job/2"), "{sent}");
    let on = session_once(&mut c, &s.id, |s| s.auto_fix.is_some()).await;
    assert_eq!((on.auto_fix.as_ref().map(|a| (a.pr, a.on, a.tries))), Some((12, true, 1)));

    std::fs::write(
        d.home.path().join("bin/gh.log.view"),
        r#"{"author":{"login":"sam-rivera"},"body":"","comments":[{"id":"IC1","author":{"login":"jo-park"},"authorAssociation":"MEMBER","body":"Rename fetchAll to fetchPage.","isMinimized":false}],"reviews":[]}"#,
    )
    .unwrap();
    std::fs::write(d.home.path().join("bin/gh.log.updated"), "2099-01-02T00:00:00Z").unwrap();
    let both = until_contains(user.clone(), "- @jo-park: Rename fetchAll to fetchPage.").await;
    assert!(both.contains("[Auto-fix] New review on #12:"), "{both}");
    tokio::time::sleep(Duration::from_millis(1000)).await;
    assert_eq!(user().matches("Checks failed on #12").count(), 1, "one message per commit");
    assert_eq!(user().matches("New review on #12").count(), 1, "each comment once");
}

/// X117: a PR open before auto-fix was turned on is not covered, and
/// nothing goes to its Claude.
#[tokio::test]
async fn auto_fix_leaves_a_pr_seen_before_it_was_turned_on() {
    let d = fake_gh_and_claude_daemon(GH_FAILING_PR, FAKE_CLAUDE, 100).await;
    let mut c = d.client().await;
    let p = home_project(&d, &mut c).await;
    let s: moonlet_proto::types::Session =
        c.request(methods::SESSION_CREATE, serde_json::json!({"project_id": p.id, "name": "Gift cards", "agent": "claude"})).await.unwrap();
    let _: serde_json::Value = c.request(methods::GH_PR_STATUS, serde_json::json!({"path": s.path})).await.unwrap();
    tokio::time::sleep(Duration::from_millis(300)).await;
    let _: serde_json::Value = c.request(methods::GIT_SET_SETTINGS, serde_json::json!({"auto_fix_prs": true})).await.unwrap();

    let off = session_once(&mut c, &s.id, |s| s.auto_fix.is_some()).await;
    tokio::time::sleep(Duration::from_millis(1000)).await;

    assert_eq!(off.auto_fix.as_ref().map(|a| a.on), Some(false), "{off:?}");
    let user = std::fs::read_to_string(std::path::Path::new(&s.path).join("claude-user")).unwrap_or_default();
    assert!(!user.contains("[Auto-fix]"), "{user}");
}

/// The `gh pr …` and `gh api …` lines the fake `gh` of
/// [`fake_gh_home_daemon`] was run with.
fn gh_pr_calls(d: &HomeDaemon) -> Vec<String> {
    std::fs::read_to_string(d.home.path().join("bin/gh.log"))
        .unwrap_or_default()
        .lines()
        .filter(|l| l.starts_with("pr ") || l.starts_with("api "))
        .map(String::from)
        .collect()
}

/// A git repository added as a project of `d`, with one commit on `main`.
async fn home_project(d: &HomeDaemon, c: &mut Client) -> moonlet_proto::types::Project {
    let repo = d.home.path().join("repo");
    std::fs::create_dir(&repo).unwrap();
    git_in(&repo, &["init", "-q", "-b", "main"]).unwrap();
    git_in(&repo, &["commit", "-q", "--allow-empty", "-m", "init"]).unwrap();
    c.request(methods::PROJECT_ADD, serde_json::json!({"path": repo})).await.unwrap()
}

/// X108: a merged PR cannot change, so once the daemon has seen a session's
/// PR merged it answers from what it saved, after a restart too, without
/// asking GitHub again. The app reads every saved PR in one call.
#[tokio::test]
async fn a_merged_pr_is_answered_from_what_the_daemon_saved() {
    // `gh pr list --head` and `gh pr view`, as gh prints a merged PR made
    // after the session.
    let mut d = fake_gh_home_daemon(
        "#!/bin/sh\necho \"$@\" >> \"$GH_LOG\"\n\
         pr='{\"number\":12,\"url\":\"https://github.com/acme/web/pull/12\",\"state\":\"MERGED\",\"title\":\"Gift cards\",\"isDraft\":false,\"reviewDecision\":\"APPROVED\",\"statusCheckRollup\":[],\"headRefOid\":\"4b825dc\",\"createdAt\":\"2099-01-01T00:00:00Z\"}'\n\
         case \"$1 $2\" in\n\
         \"pr list\") echo \"[$pr]\";;\n\
         \"pr view\") echo \"$pr\";;\n\
         *) exit 1;;\n\
         esac\n",
    )
    .await;
    let mut c = d.client().await;
    let p = home_project(&d, &mut c).await;
    let s = new_session(&mut c, &p.id, "Gift cards").await;
    let first: serde_json::Value = c.request(methods::GH_PR_STATUS, serde_json::json!({"path": s.path})).await.unwrap();
    assert_eq!((first["number"].as_u64(), first["state"].as_str()), (Some(12), Some("merged")), "{first}");
    let asked = gh_pr_calls(&d);
    assert_eq!(asked.len(), 1, "{asked:?}");

    d.restart().await;
    let mut c = d.client().await;
    let again: serde_json::Value = c.request(methods::GH_PR_STATUS, serde_json::json!({"path": s.path})).await.unwrap();
    assert_eq!(again, first);
    assert_eq!(gh_pr_calls(&d), asked, "a merged PR is not asked about again");
    let known: serde_json::Value = c.request(methods::GH_PR_KNOWN, serde_json::json!({})).await.unwrap();
    assert_eq!(known[&s.id]["pr"], first, "{known}");
    assert!(known[&s.id]["checked_at"].as_u64().is_some_and(|t| t > 0), "{known}");

    let _: serde_json::Value = c.request(methods::SESSION_ARCHIVE, serde_json::json!({"id": s.id})).await.unwrap();
    let known: serde_json::Value = c.request(methods::GH_PR_KNOWN, serde_json::json!({})).await.unwrap();
    assert_eq!(known, serde_json::json!({}), "an archived session's PR is not listed");
}

/// A fake `gh` whose pull requests are the files `$GH_LOG.pr.<number>`,
/// each holding one PR as `gh pr view --json` prints it: `pr list` prints
/// them all (none while `$GH_LOG.nolist` exists, as for a PR whose head
/// branch has another name), `pr view <n>` one.
const GH_PRS_IN_FILES: &str = "#!/bin/sh\necho \"$@\" >> \"$GH_LOG\"\n\
     case \"$1 $2\" in\n\
     \"pr list\") [ -f \"$GH_LOG.nolist\" ] && { echo '[]'; exit 0; }; list=\"[\"; sep=\"\"; for f in \"$GH_LOG\".pr.*; do [ -f \"$f\" ] || continue; list=\"$list$sep$(cat \"$f\")\"; sep=\",\"; done; echo \"$list]\";;\n\
     \"pr view\") cat \"$GH_LOG.pr.$3\" 2>/dev/null || { echo 'no pull requests found for branch' >&2; exit 1; };;\n\
     *) exit 1;;\n\
     esac\n";

/// Writes PR `number` for [`GH_PRS_IN_FILES`], made at `created`.
fn write_pr(d: &HomeDaemon, number: u64, state: &str, created: &str) {
    let pr = format!(
        "{{\"number\":{number},\"url\":\"https://github.com/acme/web/pull/{number}\",\"state\":\"{state}\",\"title\":\"PR {number}\",\"isDraft\":false,\"reviewDecision\":\"\",\"statusCheckRollup\":[],\"headRefOid\":\"4b825dc\",\"createdAt\":\"{created}\"}}"
    );
    std::fs::write(d.home.path().join(format!("bin/gh.log.pr.{number}")), pr).unwrap();
}

/// X140: after a PR merged, the session goes on and opens a follow-up. The
/// merged PR no longer answers for the session once GitHub shows a newer
/// PR of its branch; the first PR stays among the session's PRs.
#[tokio::test]
async fn a_follow_up_pr_after_a_merge_becomes_the_sessions_pr() {
    let d = fake_gh_home_daemon(GH_PRS_IN_FILES).await;
    write_pr(&d, 12, "MERGED", "2099-01-01T00:00:00Z");
    let mut c = d.client().await;
    let p = home_project(&d, &mut c).await;
    let s = new_session(&mut c, &p.id, "Gift cards").await;
    let first: serde_json::Value = c.request(methods::GH_PR_STATUS, serde_json::json!({"path": s.path})).await.unwrap();
    assert_eq!((first["number"].as_u64(), first["state"].as_str()), (Some(12), Some("merged")), "{first}");

    write_pr(&d, 13, "OPEN", "2099-01-02T00:00:00Z");
    let next: serde_json::Value = c.request(methods::GH_PR_STATUS, serde_json::json!({"path": s.path, "refresh": true})).await.unwrap();

    assert_eq!((next["number"].as_u64(), next["state"].as_str()), (Some(13), Some("open")), "{next}");
    let list: Vec<moonlet_proto::types::Session> = c.request(methods::SESSION_LIST, ()).await.unwrap();
    let mine = list.into_iter().find(|x| x.id == s.id).unwrap();
    assert_eq!(mine.pr, Some(13));
    assert_eq!(mine.prs.iter().map(|l| l.number).collect::<Vec<_>>(), [12, 13]);
}

/// X140: the agent's `gh pr create` links its PR to its session even when
/// the PR's head branch is not the session's (the hook sends what the call
/// ran and printed, and the daemon checks the PR with gh before linking).
#[tokio::test]
async fn a_pr_the_agent_created_is_linked_to_its_session_whatever_its_branch() {
    let d = fake_gh_home_daemon(GH_PRS_IN_FILES).await;
    std::fs::write(d.home.path().join("bin/gh.log.nolist"), "").unwrap();
    write_pr(&d, 21, "OPEN", "2099-01-01T00:00:00Z");
    let mut c = d.client().await;
    let p = home_project(&d, &mut c).await;
    let s = new_session(&mut c, &p.id, "Gift cards").await;
    assert_eq!(s.pr, None);

    let _: bool = c
        .request(
            methods::SESSION_PR_CREATED,
            serde_json::json!({"session": s.id, "command": "git push -u origin HEAD && gh pr create --fill", "stdout": "https://github.com/acme/web/pull/21\n", "stderr": "Creating pull request for feat/cards into main in acme/web\n"}),
        )
        .await
        .unwrap();

    let linked = session_once(&mut c, &s.id, |s| s.pr == Some(21)).await;
    assert_eq!(linked.pr, Some(21), "{linked:?}");
    assert_eq!(linked.prs.iter().map(|l| (l.number, l.url.as_str(), l.how)).collect::<Vec<_>>(), [(21, "https://github.com/acme/web/pull/21", moonlet_proto::types::PrLink::Created)]);
}

/// X140: `gh stack submit` names its PRs by number only, on stderr (real
/// output of gh stack 0.1.0); each PR it created is linked, one it found up
/// to date is not.
#[tokio::test]
async fn the_prs_a_gh_stack_submit_created_are_linked_by_number() {
    let d = fake_gh_home_daemon(GH_PRS_IN_FILES).await;
    std::fs::write(d.home.path().join("bin/gh.log.nolist"), "").unwrap();
    for n in [21, 22, 23] {
        write_pr(&d, n, "OPEN", "2099-01-01T00:00:00Z");
    }
    let mut c = d.client().await;
    let p = home_project(&d, &mut c).await;
    let s = new_session(&mut c, &p.id, "Gift cards").await;

    let _: bool = c
        .request(
            methods::SESSION_PR_CREATED,
            serde_json::json!({"session": s.id, "command": "gh stack submit --auto --open", "stdout": "", "stderr": "Pushing to origin...\n\u{2713} Created PR #21 for x/core\n\u{2713} Created PR #22 for x/menu\nPR #23 for x/hook is up to date\n"}),
        )
        .await
        .unwrap();

    let linked = session_once(&mut c, &s.id, |s| s.prs.len() == 2).await;
    assert_eq!(linked.prs.iter().map(|l| (l.number, l.how)).collect::<Vec<_>>(), [(21, moonlet_proto::types::PrLink::Created), (22, moonlet_proto::types::PrLink::Created)]);
}

/// X140: a session saved before the list existed has its PR but no list;
/// asking GitHub about it puts the PR in the list.
#[tokio::test]
async fn a_pr_saved_before_the_list_existed_joins_the_list() {
    let mut d = fake_gh_home_daemon(GH_PRS_IN_FILES).await;
    write_pr(&d, 12, "OPEN", "2099-01-01T00:00:00Z");
    let sid = {
        let mut c = d.client().await;
        let p = home_project(&d, &mut c).await;
        let s = new_session(&mut c, &p.id, "Gift cards").await;
        let _: serde_json::Value = c.request(methods::GH_PR_STATUS, serde_json::json!({"path": s.path})).await.unwrap();
        s.id
    };
    d.stop();
    let file = d.home.path().join(".moonlet/state.json");
    let mut state: serde_json::Value = serde_json::from_str(&std::fs::read_to_string(&file).unwrap()).unwrap();
    for w in state["sessions"].as_array_mut().unwrap() {
        w.as_object_mut().unwrap().remove("prs");
    }
    std::fs::write(&file, state.to_string()).unwrap();
    d.start_again().await;

    let mut c = d.client().await;
    let before = session_once(&mut c, &sid, |_| false).await;
    assert_eq!((before.pr, before.prs.len()), (Some(12), 0));
    let path = before.path.clone();
    let _: serde_json::Value = c.request(methods::GH_PR_STATUS, serde_json::json!({"path": path})).await.unwrap();
    let after = session_once(&mut c, &sid, |s| !s.prs.is_empty()).await;
    assert_eq!(after.prs.iter().map(|l| l.number).collect::<Vec<_>>(), [12]);
}

/// X140: a command that created no PR, and a PR of another repository, link
/// nothing.
#[tokio::test]
async fn a_command_that_created_no_pr_and_a_pr_of_another_repository_link_nothing() {
    let d = fake_gh_home_daemon(GH_PRS_IN_FILES).await;
    write_pr(&d, 21, "OPEN", "2099-01-01T00:00:00Z");
    let mut c = d.client().await;
    let p = home_project(&d, &mut c).await;
    let s = new_session(&mut c, &p.id, "Gift cards").await;
    let call = |command: &str, stdout: &str| serde_json::json!({"session": s.id, "command": command, "stdout": stdout, "stderr": ""});

    let _: bool = c.request(methods::SESSION_PR_CREATED, call("gh pr view 21 --json url -q .url", "https://github.com/acme/web/pull/21\n")).await.unwrap();
    let _: bool = c.request(methods::SESSION_PR_CREATED, call("gh pr create --fill", "https://github.com/other/repo/pull/21\n")).await.unwrap();
    let _: bool = c.request(methods::SESSION_PR_CREATED, call("gh pr create --fill", "https://github.com/acme/web/pull/99\n")).await.unwrap();
    tokio::time::sleep(Duration::from_millis(1500)).await;

    let after = session_once(&mut c, &s.id, |_| false).await;
    assert_eq!((after.pr, after.prs), (None, vec![]));
}

/// X140: Link pull request takes a number or a URL, checks the PR with gh
/// and refuses one of another repository or one that is not there; Unlink
/// takes it out again; the session's PRs are listed with their states.
#[tokio::test]
async fn a_pr_is_linked_by_number_or_url_unlinked_and_listed() {
    let d = fake_gh_home_daemon(GH_PRS_IN_FILES).await;
    std::fs::write(d.home.path().join("bin/gh.log.nolist"), "").unwrap();
    write_pr(&d, 30, "OPEN", "2099-01-01T00:00:00Z");
    write_pr(&d, 31, "MERGED", "2099-01-02T00:00:00Z");
    let mut c = d.client().await;
    let p = home_project(&d, &mut c).await;
    let s = new_session(&mut c, &p.id, "Gift cards").await;

    let one: serde_json::Value = c.request(methods::SESSION_LINK_PR, serde_json::json!({"id": s.id, "pr": "30"})).await.unwrap();
    assert_eq!((one["number"].as_u64(), one["state"].as_str()), (Some(30), Some("open")), "{one}");
    let two: serde_json::Value = c.request(methods::SESSION_LINK_PR, serde_json::json!({"id": s.id, "pr": "https://github.com/acme/web/pull/31"})).await.unwrap();
    assert_eq!(two["number"].as_u64(), Some(31));
    for bad in ["https://github.com/other/repo/pull/31", "99", "not a pr", "https://github.com/acme/web/issues/31"] {
        let e = c.request::<_, serde_json::Value>(methods::SESSION_LINK_PR, serde_json::json!({"id": s.id, "pr": bad})).await.unwrap_err();
        assert!(e.to_string().contains("Not a pull request of this repository"), "{bad}: {e}");
    }
    let mine = session_once(&mut c, &s.id, |_| false).await;
    assert_eq!(mine.prs.iter().map(|l| (l.number, l.how)).collect::<Vec<_>>(), [(30, moonlet_proto::types::PrLink::Manual), (31, moonlet_proto::types::PrLink::Manual)]);
    assert_eq!(mine.pr, Some(30), "an old merged PR linked beside an open one does not replace it");

    let listed: Vec<serde_json::Value> = c.request(methods::GH_SESSION_PRS, serde_json::json!({"path": s.path})).await.unwrap();
    let rows: Vec<_> = listed.iter().map(|r| (r["number"].as_u64().unwrap(), r["state"].as_str().unwrap().to_string(), r["how"].as_str().unwrap().to_string())).collect();
    assert_eq!(rows, [(31, "merged".to_string(), "manual".to_string()), (30, "open".to_string(), "manual".to_string())]);

    let gone: bool = c.request(methods::SESSION_UNLINK_PR, serde_json::json!({"id": s.id, "number": 31})).await.unwrap();
    assert!(gone);
    let after = session_once(&mut c, &s.id, |_| false).await;
    assert_eq!((after.prs.iter().map(|l| l.number).collect::<Vec<_>>(), after.pr_unlinked), (vec![30], vec![31]));
}

/// X140: only the moonlet app links, unlinks and lists a session's PRs; a
/// local process that is not the app (the CLI, an agent) may only tell the
/// daemon what a call created.
#[tokio::test]
async fn only_the_app_links_unlinks_or_lists_a_sessions_prs() {
    let d = fake_gh_home_daemon(GH_PRS_IN_FILES).await;
    let mut c = d.client().await;
    let p = home_project(&d, &mut c).await;
    let s = new_session(&mut c, &p.id, "Gift cards").await;
    let mut cli = Client::connect(&d.socket, "moonlet-cli").await.unwrap();
    for (method, params) in [
        (methods::SESSION_LINK_PR, serde_json::json!({"id": s.id, "pr": "30"})),
        (methods::SESSION_UNLINK_PR, serde_json::json!({"id": s.id, "number": 30})),
        (methods::GH_SESSION_PRS, serde_json::json!({"path": s.path})),
    ] {
        let e = cli.request::<_, serde_json::Value>(method, params).await.unwrap_err();
        assert_eq!(e.to_string(), "forbidden: only the moonlet app does that", "{method}");
    }
    // The hook of an agent names its own terminal; a local process that
    // names another session's terminal, or none, links nothing for it.
    let other = new_session(&mut c, &p.id, "Other work").await;
    let told: bool = cli
        .request(methods::SESSION_PR_CREATED, serde_json::json!({"session": s.id, "command": "gh pr view 1", "stdout": "", "terminal": s.terminals[0]}))
        .await
        .unwrap();
    assert!(told);
    for terminal in [serde_json::json!(other.terminals[0]), serde_json::Value::Null] {
        let e = cli
            .request::<_, serde_json::Value>(methods::SESSION_PR_CREATED, serde_json::json!({"session": s.id, "command": "gh pr create", "stdout": "https://github.com/acme/web/pull/21\n", "terminal": terminal}))
            .await
            .unwrap_err();
        assert!(e.to_string().starts_with("forbidden"), "{terminal}: {e}");
    }
}

/// X108: a failed lookup leaves the saved PR as it was, `gh.pr_known` never
/// asks GitHub, and a path no session owns is looked up without being saved.
#[tokio::test]
async fn a_failed_lookup_keeps_the_saved_pr_and_a_path_no_session_owns_saves_nothing() {
    // An open PR made after the session; `gh` fails while `gh.log.fail` exists.
    let d = fake_gh_home_daemon(
        "#!/bin/sh\necho \"$@\" >> \"$GH_LOG\"\n\
         [ -f \"$GH_LOG.fail\" ] && { echo 'error connecting to api.github.com' >&2; exit 1; }\n\
         pr='{\"number\":12,\"url\":\"https://github.com/acme/web/pull/12\",\"state\":\"OPEN\",\"title\":\"Gift cards\",\"isDraft\":false,\"reviewDecision\":\"\",\"statusCheckRollup\":[],\"headRefOid\":\"4b825dc\",\"createdAt\":\"2099-01-01T00:00:00Z\"}'\n\
         case \"$1 $2\" in\n\
         \"pr list\") echo \"[$pr]\";;\n\
         \"pr view\") echo \"$pr\";;\n\
         *) exit 1;;\n\
         esac\n",
    )
    .await;
    let mut c = d.client().await;
    let p = home_project(&d, &mut c).await;
    let s = new_session(&mut c, &p.id, "Gift cards").await;
    let open: serde_json::Value = c.request(methods::GH_PR_STATUS, serde_json::json!({"path": s.path})).await.unwrap();
    assert_eq!((open["number"].as_u64(), open["state"].as_str()), (Some(12), Some("open")), "{open}");
    let saved: serde_json::Value = c.request(methods::GH_PR_KNOWN, serde_json::json!({})).await.unwrap();

    let fail = d.home.path().join("bin/gh.log.fail");
    std::fs::write(&fail, "").unwrap();
    let err = c.request::<_, serde_json::Value>(methods::GH_PR_STATUS, serde_json::json!({"path": s.path})).await.unwrap_err();
    assert!(err.to_string().contains("api.github.com"), "{err}");
    let calls = gh_pr_calls(&d).len();
    let known: serde_json::Value = c.request(methods::GH_PR_KNOWN, serde_json::json!({})).await.unwrap();
    assert_eq!(known, saved, "the failed lookup changed nothing");
    assert_eq!(gh_pr_calls(&d).len(), calls, "gh.pr_known asks GitHub nothing");

    std::fs::remove_file(&fail).unwrap();
    let repo = d.home.path().join("repo");
    let branch_pr: serde_json::Value = c.request(methods::GH_PR_STATUS, serde_json::json!({"path": repo})).await.unwrap();
    assert_eq!(branch_pr["number"].as_u64(), Some(12));
    let known: serde_json::Value = c.request(methods::GH_PR_KNOWN, serde_json::json!({})).await.unwrap();
    assert_eq!(known, saved, "a path no session owns is not saved");
}

/// A fake `gh` that answers like [`GH_PR_IN_STATE_FILE`] with an open PR,
/// after a second, and writes to `$GH_LOG.peak` how many `gh` runs were
/// going when each started.
const GH_SLOW_OPEN_PR: &str = "#!/bin/sh\necho \"$@\" >> \"$GH_LOG\"\n\
     mkdir -p \"$GH_LOG.run\"; touch \"$GH_LOG.run/$$\"; ls \"$GH_LOG.run\" | wc -l >> \"$GH_LOG.peak\"\n\
     sleep 1; rm \"$GH_LOG.run/$$\"\n\
     pr='{\"number\":12,\"url\":\"https://github.com/acme/web/pull/12\",\"state\":\"OPEN\",\"title\":\"Gift cards\",\"isDraft\":false,\"reviewDecision\":\"\",\"statusCheckRollup\":[],\"headRefOid\":\"4b825dc\",\"createdAt\":\"2099-01-01T00:00:00Z\"}'\n\
     case \"$1 $2\" in\n\
     \"pr list\") echo \"[$pr]\";;\n\
     \"pr view\") echo \"$pr\";;\n\
     *) exit 1;;\n\
     esac\n";

/// Two apps (the desktop and a phone) asking about one session's PR at the
/// same moment share one `gh` run: the second waits for the first's answer.
#[tokio::test]
async fn two_apps_asking_about_one_sessions_pr_at_once_share_one_gh_run() {
    let d = fake_gh_home_daemon(GH_SLOW_OPEN_PR).await;
    let mut c = d.client().await;
    let p = home_project(&d, &mut c).await;
    let s = new_session(&mut c, &p.id, "Gift cards").await;
    let (mut desktop, mut phone) = (d.client().await, d.client().await);
    let ask = serde_json::json!({"path": s.path});
    let (a, b) = tokio::join!(
        desktop.request::<_, serde_json::Value>(methods::GH_PR_STATUS, ask.clone()),
        phone.request::<_, serde_json::Value>(methods::GH_PR_STATUS, ask.clone()),
    );
    let (a, b) = (a.unwrap(), b.unwrap());
    assert_eq!(a["number"].as_u64(), Some(12), "{a}");
    assert_eq!(a, b);
    let calls = gh_pr_calls(&d);
    assert_eq!(calls.len(), 1, "{calls:?}");
}

/// However many sessions the apps ask about at once, at most four `gh` PR
/// lookups run together, and every session still gets its answer.
#[tokio::test]
async fn at_most_four_pr_lookups_run_at_once() {
    let d = fake_gh_home_daemon(GH_SLOW_OPEN_PR).await;
    let mut c = d.client().await;
    let p = home_project(&d, &mut c).await;
    let mut sessions = Vec::new();
    for i in 0..8 {
        sessions.push(new_session(&mut c, &p.id, &format!("Gift cards {i}")).await);
    }
    let mut asks = tokio::task::JoinSet::new();
    for s in &sessions {
        let mut c = d.client().await;
        let ask = serde_json::json!({"path": s.path});
        asks.spawn(async move { c.request::<_, serde_json::Value>(methods::GH_PR_STATUS, ask).await.unwrap() });
    }
    while let Some(pr) = asks.join_next().await {
        let pr = pr.unwrap();
        assert_eq!(pr["number"].as_u64(), Some(12), "{pr}");
    }
    assert_eq!(gh_pr_calls(&d).len(), 8);
    let peak = std::fs::read_to_string(d.home.path().join("bin/gh.log.peak")).unwrap();
    let peak = peak.lines().filter_map(|l| l.trim().parse::<u32>().ok()).max().unwrap();
    assert!(peak <= 4, "{peak} gh runs went at once");
}

/// X108: a PR found in no stack is saved as such, and a PR that has left its
/// saved stack is looked up again rather than shown in it.
#[tokio::test]
async fn a_pr_in_no_stack_is_saved_and_one_that_left_its_stack_is_looked_up_again() {
    // #13 is in no stack. #12 is in stack 4 with #11, until `gh.log.left`
    // exists: then stack 4 holds only #11 and #12 is in none.
    let d = fake_gh_home_daemon(
        "#!/bin/sh\necho \"$@\" >> \"$GH_LOG\"\n\
         left=; [ -f \"$GH_LOG.left\" ] && left=1\n\
         case \"$*\" in\n\
         \"api repos/{owner}/{repo}/pulls/13 --jq .stack.number // empty\") ;;\n\
         \"api repos/{owner}/{repo}/pulls/12 --jq .stack.number // empty\") if [ -z \"$left\" ]; then echo 4; fi;;\n\
         \"api repos/{owner}/{repo}/stacks/4\")\n\
         one='{\"number\":11,\"title\":\"Gift card model\",\"html_url\":\"https://github.com/acme/web/pull/11\",\"state\":\"open\",\"merged_at\":null,\"draft\":false,\"head\":{\"ref\":\"moonlet/gift-card-model\"}}'\n\
         two='{\"number\":12,\"title\":\"Gift cards\",\"html_url\":\"https://github.com/acme/web/pull/12\",\"state\":\"open\",\"merged_at\":null,\"draft\":false,\"head\":{\"ref\":\"moonlet/gift-cards\"}}'\n\
         if [ -z \"$left\" ]; then prs=\"$one,$two\"; else prs=\"$one\"; fi\n\
         echo \"{\\\"number\\\":4,\\\"base\\\":{\\\"ref\\\":\\\"main\\\"},\\\"pull_requests\\\":[$prs]}\";;\n\
         *) exit 1;;\n\
         esac\n",
    )
    .await;
    let mut c = d.client().await;
    let p = home_project(&d, &mut c).await;
    let s = new_session(&mut c, &p.id, "Gift cards").await;
    let ask = |number: u64, extra: serde_json::Value| {
        let mut params = serde_json::json!({"path": s.path, "number": number});
        params.as_object_mut().unwrap().extend(extra.as_object().unwrap().clone());
        params
    };
    for _ in 0..2 {
        let none: serde_json::Value = c.request(methods::GH_PR_STACK, ask(13, serde_json::json!({}))).await.unwrap();
        assert_eq!(none, serde_json::Value::Null);
    }
    assert_eq!(gh_pr_calls(&d), ["api repos/{owner}/{repo}/pulls/13 --jq .stack.number // empty"], "asked once");

    let stack: serde_json::Value = c.request(methods::GH_PR_STACK, ask(12, serde_json::json!({}))).await.unwrap();
    assert_eq!(stack["size"].as_u64(), Some(2), "{stack}");
    std::fs::write(d.home.path().join("bin/gh.log.left"), "").unwrap();
    let left: serde_json::Value = c.request(methods::GH_PR_STACK, ask(12, serde_json::json!({"refresh": true}))).await.unwrap();
    assert_eq!(left, serde_json::Value::Null);
    assert_eq!(
        gh_pr_calls(&d)[3..],
        ["api repos/{owner}/{repo}/stacks/4", "api repos/{owner}/{repo}/pulls/12 --jq .stack.number // empty"]
    );
    let saved: serde_json::Value = c.request(methods::GH_PR_STACK, ask(12, serde_json::json!({"known": true}))).await.unwrap();
    assert_eq!(saved, serde_json::Value::Null, "the saved stack no longer holds #12");
}

/// X108: a stack fetched for one PR answers for every PR in it within a
/// minute, and `known: true` answers from the saved stack after a restart,
/// neither asking GitHub.
#[tokio::test]
async fn a_saved_stack_answers_for_each_of_its_prs() {
    // The PR's stack number, and stack 4 as GitHub's stacks API returns it:
    // #11 merged, #12 open.
    let mut d = fake_gh_home_daemon(
        "#!/bin/sh\necho \"$@\" >> \"$GH_LOG\"\n\
         case \"$*\" in\n\
         \"api repos/{owner}/{repo}/pulls/12 --jq .stack.number // empty\") echo 4;;\n\
         \"api repos/{owner}/{repo}/stacks/4\") cat <<'JSON'\n\
         {\"number\":4,\"base\":{\"ref\":\"main\"},\"pull_requests\":[\
         {\"number\":11,\"title\":\"Gift card model\",\"html_url\":\"https://github.com/acme/web/pull/11\",\"state\":\"closed\",\"merged_at\":\"2026-11-18T10:00:00Z\",\"draft\":false,\"head\":{\"ref\":\"moonlet/gift-card-model\"}},\
         {\"number\":12,\"title\":\"Gift cards\",\"html_url\":\"https://github.com/acme/web/pull/12\",\"state\":\"open\",\"merged_at\":null,\"draft\":false,\"head\":{\"ref\":\"moonlet/gift-cards\"}}]}\n\
         JSON\n;;\n\
         *) exit 1;;\n\
         esac\n",
    )
    .await;
    let mut c = d.client().await;
    let p = home_project(&d, &mut c).await;
    let s = new_session(&mut c, &p.id, "Gift cards").await;
    let stack: serde_json::Value = c.request(methods::GH_PR_STACK, serde_json::json!({"path": s.path, "number": 12})).await.unwrap();
    assert_eq!((stack["number"].as_u64(), stack["position"].as_u64(), stack["size"].as_u64()), (Some(4), Some(2), Some(2)), "{stack}");
    assert_eq!(gh_pr_calls(&d).len(), 2);

    let below: serde_json::Value = c.request(methods::GH_PR_STACK, serde_json::json!({"path": s.path, "number": 11})).await.unwrap();
    assert_eq!((below["number"].as_u64(), below["position"].as_u64()), (Some(4), Some(1)), "{below}");
    assert_eq!(below["prs"], stack["prs"]);
    assert_eq!(gh_pr_calls(&d).len(), 2, "the saved stack answered");

    d.restart().await;
    let mut c = d.client().await;
    let saved: serde_json::Value = c
        .request(methods::GH_PR_STACK, serde_json::json!({"path": s.path, "number": 12, "known": true}))
        .await
        .unwrap();
    assert_eq!(saved, stack);
    let none: serde_json::Value = c
        .request(methods::GH_PR_STACK, serde_json::json!({"path": s.path, "number": 99, "known": true}))
        .await
        .unwrap();
    assert_eq!(none, serde_json::Value::Null);
    assert_eq!(gh_pr_calls(&d).len(), 2, "known answers never ask GitHub");

    // Opening a session asks again however fresh the saved stack is, and
    // a saved stack needs only the stack itself fetched.
    let opened: serde_json::Value = c
        .request(methods::GH_PR_STACK, serde_json::json!({"path": s.path, "number": 12, "refresh": true}))
        .await
        .unwrap();
    assert_eq!(opened, stack);
    assert_eq!(gh_pr_calls(&d)[2..], ["api repos/{owner}/{repo}/stacks/4"]);
}

#[tokio::test]
async fn an_issues_comments_are_read_and_a_new_one_posted_through_gh() {
    // A fake gh that prints the captured comments for `issue view`, and
    // keeps what `issue comment` reads on stdin.
    let fixture = format!("{}/../moonlet-core/tests/fixtures/gh-issue-comments.json", env!("CARGO_MANIFEST_DIR"));
    let (d, dirs) = fake_gh_daemon(&format!(
        "#!/bin/sh\necho \"$@\" >> \"$GH_LOG\"\n\
         case \"$1 $2\" in\n\
         \"issue view\") cat '{fixture}';;\n\
         \"issue comment\") cat > \"$GH_LOG.body\";;\n\
         esac\n"
    ))
    .await;
    let log = dirs[0].path().join("gh.log");
    let mut c = d.client().await;
    let (repo, _) = project_with_repo(&d, &mut c).await;

    let got: serde_json::Value = c.request(methods::GH_ISSUE_COMMENTS, serde_json::json!({"path": repo, "number": 12})).await.unwrap();
    assert_eq!(
        got,
        serde_json::json!({"comments": [
            {"id": "IC_e2e0001", "author": "@sam-rivera", "body": "Looks good. Can we **also** cover `ClickUp`?\n\n- [ ] one\n- [x] two\n", "created_ms": 1_792_767_974_000u64},
            {"id": "IC_e2e0003", "author": "@lee-moreno", "body": "Done in #13.", "created_ms": 1_792_771_200_000u64}
        ], "more": false})
    );
    let _: bool = c
        .request(methods::GH_ISSUE_COMMENT, serde_json::json!({"path": repo, "number": 12, "body": "--help; picked this up"}))
        .await
        .unwrap();
    assert_eq!(std::fs::read_to_string(&log).unwrap(), "issue view 12 --json comments\nissue comment 12 --body-file -\n");
    assert_eq!(std::fs::read_to_string(dirs[0].path().join("gh.log.body")).unwrap(), "--help; picked this up");
}

#[tokio::test]
async fn task_updates_reach_github_through_gh() {
    // A fake gh that records what it was asked to do.
    let (d, dirs) = fake_gh_daemon("#!/bin/sh\necho \"$@\" >> \"$GH_LOG\"\n").await;
    let log = dirs[0].path().join("gh.log");
    let mut c = d.client().await;
    let (repo, _) = project_with_repo(&d, &mut c).await;

    let _: bool = c
        .request(methods::GH_TASK_UPDATE, serde_json::json!({"path": repo, "number": 15, "assign_me": true}))
        .await
        .unwrap();
    let _: bool = c
        .request(methods::GH_TASK_UPDATE, serde_json::json!({"path": repo, "number": 15, "close": true}))
        .await
        .unwrap();
    let _: bool = c
        .request(methods::GH_TASK_UPDATE, serde_json::json!({"path": repo, "number": 15, "reopen": true}))
        .await
        .unwrap();
    assert_eq!(
        std::fs::read_to_string(&log).unwrap(),
        "issue edit 15 --add-assignee @me\nissue close 15 --reason completed\nissue reopen 15\n"
    );
}

#[tokio::test]
async fn the_github_login_comes_from_gh() {
    let (d, _dirs) = fake_gh_daemon("#!/bin/sh\n[ \"$*\" = \"api user --jq .login\" ] && echo sam-rivera && exit 0\nexit 1\n").await;
    let mut c = d.client().await;
    let login: String = c.request(methods::GH_WHOAMI, serde_json::json!({})).await.unwrap();
    assert_eq!(login, "sam-rivera");
}

#[tokio::test]
async fn a_gh_without_a_login_says_so() {
    let (d, _dirs) = fake_gh_daemon("#!/bin/sh\necho 'To get started with GitHub CLI, please run:  gh auth login' >&2\nexit 4\n").await;
    let mut c = d.client().await;
    let err = c.request::<_, String>(methods::GH_WHOAMI, serde_json::json!({})).await.unwrap_err();
    assert!(err.to_string().contains("gh auth login"), "{err}");
}

#[tokio::test]
async fn a_worktree_without_a_session_can_be_removed() {
    use moonlet_proto::types::{Session, Worktree};
    let d = TestDaemon::start().await;
    let mut c = d.client().await;
    let (repo, p) = project_with_repo(&d, &mut c).await;
    let wt = add_worktree(&repo, &["-b", "moon-131-old"], &d.home.path().join("moon-131-old"));
    let s: Session = c
        .request(methods::SESSION_CREATE, serde_json::json!({"project_id": p.id, "name": "Codex hooks", "agent": "none"}))
        .await
        .unwrap();

    // Neither the project's own checkout nor a session's worktree.
    for (dir, why) in [(repo.display().to_string(), "is not a worktree of this project"), (s.path.clone(), "is used by session Codex hooks")] {
        let err = c
            .request::<_, bool>(methods::PROJECT_WORKTREE_REMOVE, serde_json::json!({"id": p.id, "path": dir}))
            .await
            .unwrap_err();
        assert!(err.to_string().contains(why), "{err}");
    }

    let _: bool = c
        .request(methods::PROJECT_WORKTREE_REMOVE, serde_json::json!({"id": p.id, "path": wt}))
        .await
        .unwrap();
    assert!(!std::path::Path::new(&wt).exists());
    let left: Vec<Worktree> = c.request(methods::PROJECT_WORKTREES, serde_json::json!({"id": p.id})).await.unwrap();
    assert_eq!(left.iter().map(|w| w.path.as_str()).collect::<Vec<_>>(), [s.path.as_str()]);
}

/// A login item or launchd job that starts a second daemon while one is
/// serving gets exit code 0, so launchd does not restart it (S1b, X56).
#[tokio::test]
async fn a_second_daemon_exits_with_0_while_one_is_listening() {
    let d = TestDaemon::start().await;
    let mut second = Command::new(env!("CARGO_BIN_EXE_moonletd"))
        .arg("daemon")
        .env("MOONLET_TEST_APP_EXE", std::env::current_exe().unwrap())
        .env("MOONLET_EXIT_WITH", std::process::id().to_string())
        .env("MOONLET_HOME", d.home.path())
        .env("MOONLET_SOCK", &d.socket)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .keep_logs(d.home.path())
        .spawn()
        .unwrap();
    let deadline = std::time::Instant::now() + Duration::from_secs(15);
    let status = loop {
        if let Some(status) = second.try_wait().unwrap() {
            break status;
        }
        if std::time::Instant::now() > deadline {
            let _ = second.kill();
            panic!("the second daemon kept running");
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    };
    assert_eq!(status.code(), Some(0));
    // The first one still serves.
    d.client().await;
}

/// A daemon started for a test process stops once that process is gone, so
/// a test run killed before it could stop its daemons leaves none running.
#[tokio::test]
async fn a_daemon_stops_once_the_process_it_was_started_for_is_gone() {
    let mut owner = Command::new("sleep").arg("600").spawn().unwrap();
    let mut d = TestDaemon::start_with(&[("MOONLET_EXIT_WITH", owner.id().to_string())]).await;
    d.client().await;
    owner.kill().unwrap();
    owner.wait().unwrap();
    let deadline = std::time::Instant::now() + Duration::from_secs(10);
    let status = loop {
        if let Some(status) = d.child.try_wait().unwrap() {
            break status;
        }
        assert!(std::time::Instant::now() < deadline, "the daemon kept running after its process was gone");
        tokio::time::sleep(Duration::from_millis(100)).await;
    };
    // It shut down as on SIGTERM, not by crashing.
    assert_eq!(status.code(), Some(0));
}

/// A daemon whose process is already gone while it starts up stops too:
/// a stop asked for before it serves is not lost.
#[tokio::test]
async fn a_daemon_started_for_a_process_already_gone_stops() {
    let mut owner = Command::new("true").spawn().unwrap();
    let gone = owner.id().to_string();
    owner.wait().unwrap();
    let home = tempfile::tempdir().unwrap();
    let mut daemon = Command::new(env!("CARGO_BIN_EXE_moonletd"))
        .arg("daemon")
        .env("MOONLET_TEST_APP_EXE", std::env::current_exe().unwrap())
        .env("MOONLET_EXIT_WITH", &gone)
        .env("MOONLET_HOME", home.path())
        .env("MOONLET_SOCK", home.path().join("run/d.sock"))
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .keep_logs(home.path())
        .spawn()
        .unwrap();
    let deadline = std::time::Instant::now() + Duration::from_secs(10);
    let status = loop {
        if let Some(status) = daemon.try_wait().unwrap() {
            break status;
        }
        if std::time::Instant::now() > deadline {
            let _ = daemon.kill();
            let _ = daemon.wait();
            panic!("the daemon kept running though its process was gone before it served");
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
    };
    assert_eq!(status.code(), Some(0));
}

/// A fake gh signed in as sam-rivera, whose `repo clone` runs `clone`
/// with the folder as `$4` (X59).
fn fake_clone_gh(clone: &str) -> String {
    format!(
        "#!/bin/sh\necho \"$@\" >> \"$GH_LOG\"\ncase \"$1 $2\" in\n  \"auth status\") printf 'github.com\\n  ✓ Logged in to github.com account sam-rivera (keyring)\\n  - Active account: true\\n' ;;\n  \"repo clone\") {clone} ;;\nesac\n"
    )
}

/// Events until `repo.clone_done`: the progress steps seen, and the done.
async fn clone_events(c: &mut Client) -> (Vec<String>, serde_json::Value) {
    let deadline = tokio::time::Instant::now() + Duration::from_secs(20);
    let mut steps = Vec::new();
    loop {
        let f = tokio::time::timeout_at(deadline, c.next_frame()).await.expect("timeout").unwrap().unwrap();
        let Frame::Json(Message::Event { name, data }) = f else { continue };
        if name == methods::EV_REPO_CLONE_PROGRESS {
            steps.push(data["step"].as_str().unwrap().to_string());
        } else if name == methods::EV_REPO_CLONE_DONE {
            return (steps, data);
        }
    }
}

#[tokio::test]
async fn a_clone_from_github_becomes_a_project_and_reports_its_progress() {
    let origin = tempfile::tempdir().unwrap();
    let src = origin.path().join("src");
    std::fs::create_dir(&src).unwrap();
    git_in(&src, &["init", "-q", "-b", "main"]).unwrap();
    git_in(&src, &["-c", "user.name=t", "-c", "user.email=t@t", "commit", "-q", "--allow-empty", "-m", "init"]).unwrap();
    git_in(origin.path(), &["clone", "-q", "--bare", "src", "storefront.git"]).unwrap();
    let bare = origin.path().join("storefront.git");
    let (d, dirs) = fake_gh_daemon(&fake_clone_gh(&format!("exec git clone --progress \"file://{}\" \"$4\"", bare.display()))).await;
    let mut c = d.client().await;
    let mut watcher = d.client().await;
    let parent = dirs[1].path().join("moonlet");
    let job: serde_json::Value = c
        .request(methods::REPO_CLONE, serde_json::json!({"id": "c-7f3a", "repo": "acme/storefront", "parent": parent, "name": "storefront"}))
        .await
        .unwrap();
    let path = parent.join("storefront").display().to_string();
    // The app names the clone, so it knows the clone's events before the reply.
    assert_eq!(job, serde_json::json!({"id": "c-7f3a", "repo": "acme/storefront", "path": path}));

    let (steps, done) = clone_events(&mut watcher).await;
    assert!(steps.contains(&"counting".to_string()), "{steps:?}");
    assert_eq!(done["id"], "c-7f3a");
    assert_eq!((done["error"].clone(), done["cancelled"].clone()), (serde_json::Value::Null, serde_json::json!(false)));
    // Projects keep the folder's real path (/private/var for /var on macOS).
    let real = std::fs::canonicalize(&path).unwrap().display().to_string();
    assert_eq!((done["project"]["name"].as_str(), done["project"]["path"].as_str()), (Some("storefront"), Some(real.as_str())));
    let projects: Vec<moonlet_proto::types::Project> = c.request(methods::PROJECT_LIST, ()).await.unwrap();
    assert!(projects.iter().any(|p| p.path == real), "{projects:?}");
    let asked = std::fs::read_to_string(dirs[0].path().join("gh.log")).unwrap();
    assert!(asked.contains(&format!("repo clone acme/storefront {path} -- --progress")), "{asked}");

    // The folder is there now: a second clone into it is refused.
    let again = c
        .request::<_, serde_json::Value>(methods::REPO_CLONE, serde_json::json!({"id": "c-2", "repo": "acme/storefront", "parent": parent, "name": "storefront"}))
        .await
        .unwrap_err();
    assert!(again.to_string().contains(&format!("{path} already exists")), "{again}");
    let bad_id = c
        .request::<_, serde_json::Value>(methods::REPO_CLONE, serde_json::json!({"id": "--x y", "repo": "acme/storefront", "parent": parent, "name": "other"}))
        .await
        .unwrap_err();
    assert!(bad_id.to_string().contains("not a clone id: --x y"), "{bad_id}");
    // Only an owner/name repository reaches gh.
    let bad = c
        .request::<_, serde_json::Value>(methods::REPO_CLONE, serde_json::json!({"id": "c-3", "repo": "--upload-pack=x/y", "parent": parent, "name": "y"}))
        .await
        .unwrap_err();
    assert!(bad.to_string().contains("not a GitHub repository"), "{bad}");
}

/// X59: a clone of a repository never waits on an ssh prompt nobody sees.
#[tokio::test]
async fn a_clone_from_github_runs_ssh_in_batch_mode_unless_the_user_has_an_ssh_command() {
    let (d, dirs) = fake_gh_daemon(&fake_clone_gh(
        "echo \"$GIT_SSH_COMMAND\" > \"$GH_LOG.ssh\"; git init -q \"$4\"",
    ))
    .await;
    let mut c = d.client().await;
    let mut watcher = d.client().await;
    let parent = dirs[1].path().join("moonlet");
    let _: serde_json::Value = c.request(methods::REPO_CLONE, serde_json::json!({"id": "c-1", "repo": "acme/storefront", "parent": parent, "name": "storefront"})).await.unwrap();
    let (_, done) = clone_events(&mut watcher).await;
    assert_eq!(done["error"], serde_json::Value::Null);
    let ssh = std::fs::read_to_string(dirs[0].path().join("gh.log.ssh")).unwrap();
    assert_eq!(ssh.trim(), "ssh -o BatchMode=yes -o ConnectTimeout=10");
}

#[tokio::test]
async fn a_failed_clone_says_why_and_leaves_no_folder() {
    let (d, dirs) = fake_gh_daemon(&fake_clone_gh(
        "mkdir \"$4\"; echo \"Cloning into '$4'...\" >&2; echo 'remote: Repository not found.' >&2; echo \"fatal: repository 'https://github.com/acme/nope.git/' not found\" >&2; exit 128",
    ))
    .await;
    let mut c = d.client().await;
    let mut watcher = d.client().await;
    let parent = dirs[1].path().join("moonlet");
    let _: serde_json::Value = c.request(methods::REPO_CLONE, serde_json::json!({"id": "c-1", "repo": "acme/nope", "parent": parent, "name": "nope"})).await.unwrap();
    let (_, done) = clone_events(&mut watcher).await;
    assert_eq!(done["error"], "repository 'https://github.com/acme/nope.git/' not found");
    assert_eq!(done["project"], serde_json::Value::Null);
    assert!(!parent.join("nope").exists());
}

#[tokio::test]
async fn a_cancelled_clone_stops_and_leaves_no_folder() {
    let (d, dirs) = fake_gh_daemon(&fake_clone_gh("mkdir \"$4\"; touch \"$4/partial\"; sleep 30")).await;
    let mut c = d.client().await;
    let mut watcher = d.client().await;
    let parent = dirs[1].path().join("moonlet");
    let job: serde_json::Value = c.request(methods::REPO_CLONE, serde_json::json!({"id": "c-1", "repo": "acme/big", "parent": parent, "name": "big"})).await.unwrap();
    let folder = parent.join("big");
    let deadline = tokio::time::Instant::now() + Duration::from_secs(10);
    while !folder.join("partial").exists() {
        assert!(tokio::time::Instant::now() < deadline, "the clone never started");
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    // While it runs, a second clone into the same folder is refused.
    let twice = c
        .request::<_, serde_json::Value>(methods::REPO_CLONE, serde_json::json!({"id": "c-2", "repo": "acme/big", "parent": parent, "name": "big"}))
        .await
        .unwrap_err();
    assert!(twice.to_string().contains(&format!("{} is being cloned already", folder.display())), "{twice}");
    let cancelled: bool = c.request(methods::REPO_CLONE_CANCEL, serde_json::json!({"id": job["id"]})).await.unwrap();
    assert!(cancelled);
    let (_, done) = clone_events(&mut watcher).await;
    assert_eq!((done["cancelled"].clone(), done["error"].clone()), (serde_json::json!(true), serde_json::Value::Null));
    assert!(!folder.exists());
    let projects: Vec<moonlet_proto::types::Project> = c.request(methods::PROJECT_LIST, ()).await.unwrap();
    assert!(projects.is_empty(), "{projects:?}");
}

/// A bare repository with one commit, its root commit, and a daemon whose
/// git reads `example.test/acme/<name>`'s SSH address as that repository,
/// as a real host's git config can map one (X70).
async fn origin_daemon(name: &str) -> (TestDaemon, Vec<tempfile::TempDir>, String) {
    let origin = tempfile::tempdir().unwrap();
    let src = origin.path().join("src");
    std::fs::create_dir(&src).unwrap();
    git_in(&src, &["init", "-q", "-b", "main"]).unwrap();
    git_in(&src, &["-c", "user.name=t", "-c", "user.email=t@t", "commit", "-q", "--allow-empty", "-m", "init"]).unwrap();
    let root = git_in(&src, &["rev-list", "--max-parents=0", "HEAD"]).unwrap().trim().to_string();
    git_in(origin.path(), &["clone", "-q", "--bare", "src", &format!("{name}.git")]).unwrap();
    let bare = origin.path().join(format!("{name}.git"));
    let (d, mut dirs) = fake_gh_daemon("#!/bin/sh\nexit 1\n").await;
    std::fs::write(
        dirs[1].path().join(".gitconfig"),
        format!("[url \"file://{}\"]\n\tinsteadOf = git@example.test:acme/{name}.git\n", bare.display()),
    )
    .unwrap();
    dirs.push(origin);
    (d, dirs, root)
}

#[tokio::test]
async fn a_project_from_another_member_is_cloned_from_its_origin_into_its_section() {
    let (d, dirs, root) = origin_daemon("ledger").await;
    let mut c = d.client().await;
    let mut watcher = d.client().await;
    let info: serde_json::Value = c.request(methods::REPO_LOOKUP, serde_json::json!({"origin": "example.test/acme/ledger"})).await.unwrap();
    assert_eq!((info["url"].as_str(), info["default_branch"].as_str()), (Some("git@example.test:acme/ledger.git"), Some("main")));

    let sections: Vec<moonlet_proto::types::Section> = c.request(methods::SECTION_LIST, ()).await.unwrap();
    let parent = dirs[1].path().join("moonlet");
    let job: serde_json::Value = c
        .request(
            methods::REPO_CLONE,
            serde_json::json!({"id": "c-1", "origin": "example.test/acme/ledger", "root": root, "url": "git@example.test:acme/ledger.git", "parent": parent, "name": "ledger", "section_id": sections[0].id}),
        )
        .await
        .unwrap();
    assert_eq!(job["repo"], "example.test/acme/ledger");
    let (_, done) = clone_events(&mut watcher).await;
    assert_eq!(done["error"], serde_json::Value::Null);
    // The test's git reads the address as the bare repository's path, so
    // the project's origin is that path here; the remote keeps the address.
    assert_eq!(done["project"]["identity"]["root"], root);
    let folder = parent.join("ledger");
    assert_eq!(git_in(&folder, &["config", "remote.origin.url"]).unwrap().trim(), "git@example.test:acme/ledger.git");
    let sections: Vec<moonlet_proto::types::Section> = c.request(methods::SECTION_LIST, ()).await.unwrap();
    assert!(sections[0].project_ids.contains(&done["project"]["id"].as_str().unwrap().to_string()));

}

#[tokio::test]
async fn a_clone_whose_address_holds_another_repository_is_not_added() {
    let (d, dirs, _root) = origin_daemon("ledger").await;
    let mut c = d.client().await;
    let mut watcher = d.client().await;
    let parent = dirs[1].path().join("moonlet");
    let other_root = "4171b03ff0d2bd434751f17bc9d34da784f97e72";
    let _: serde_json::Value = c
        .request(
            methods::REPO_CLONE,
            serde_json::json!({"id": "c-1", "origin": "example.test/acme/ledger", "root": other_root, "url": "git@example.test:acme/ledger.git", "parent": parent, "name": "ledger"}),
        )
        .await
        .unwrap();
    let (_, done) = clone_events(&mut watcher).await;
    assert_eq!(
        done["error"],
        "git@example.test:acme/ledger.git holds another repository: its first commit is not the one ledger starts with on the account's other hosts."
    );
    assert!(!parent.join("ledger").exists());
    let projects: Vec<moonlet_proto::types::Project> = c.request(methods::PROJECT_LIST, ()).await.unwrap();
    assert!(projects.is_empty(), "{projects:?}");
}

#[tokio::test]
async fn an_origin_clones_only_from_its_own_addresses() {
    let (d, dirs, root) = origin_daemon("ledger").await;
    let mut c = d.client().await;
    let parent = dirs[1].path().join("moonlet");
    let clone = |origin: &str, url: &str| serde_json::json!({"id": "c-1", "origin": origin, "root": root, "url": url, "parent": parent, "name": "x"});
    let elsewhere = c
        .request::<_, serde_json::Value>(methods::REPO_CLONE, clone("example.test/acme/ledger", "file:///tmp/evil.git"))
        .await
        .unwrap_err();
    assert!(elsewhere.to_string().contains("file:///tmp/evil.git is not an address of example.test/acme/ledger"), "{elsewhere}");
    let bad = c
        .request::<_, serde_json::Value>(methods::REPO_CLONE, clone("-oProxyCommand=x/a", "git@-oProxyCommand=x:a.git"))
        .await
        .unwrap_err();
    assert!(bad.to_string().contains("not a project origin: -oProxyCommand=x/a"), "{bad}");
    let lookup = c
        .request::<_, serde_json::Value>(methods::REPO_LOOKUP, serde_json::json!({"origin": "example.test/../etc"}))
        .await
        .unwrap_err();
    assert!(lookup.to_string().contains("not a project origin: example.test/../etc"), "{lookup}");
}

#[tokio::test]
async fn a_located_folder_joins_a_section_only_as_a_copy_of_the_project() {
    let (d, dirs, root) = origin_daemon("ledger").await;
    let mut c = d.client().await;
    let repo = dirs[1].path().join("work").join("other");
    std::fs::create_dir_all(&repo).unwrap();
    git_in(&repo, &["init", "-q", "-b", "main"]).unwrap();
    git_in(&repo, &["-c", "user.name=t", "-c", "user.email=t@t", "commit", "-q", "--allow-empty", "-m", "another project"]).unwrap();
    let repo = repo.display().to_string();
    let sections: Vec<moonlet_proto::types::Section> = c.request(methods::SECTION_LIST, ()).await.unwrap();
    let want = serde_json::json!({"origin": "example.test/acme/ledger", "root": root});
    let refused = c
        .request::<_, serde_json::Value>(methods::SECTION_ADD_PROJECT, serde_json::json!({"id": sections[0].id, "path": repo, "identity": want}))
        .await
        .unwrap_err();
    assert!(refused.to_string().contains(&format!("{repo} holds another repository.")), "{refused}");

    // A copy of the project, whose remote points at the project's origin,
    // joins the section.
    let copy = dirs[1].path().join("work").join("ledger");
    git_in(&dirs[1].path().join("work"), &["clone", "-q", &dirs[2].path().join("src").display().to_string(), "ledger"]).unwrap();
    git_in(&copy, &["remote", "set-url", "origin", "git@other.test:acme/ledger.git"]).unwrap();
    let want = serde_json::json!({"origin": "other.test/acme/ledger", "root": root});
    let added: moonlet_proto::types::Project = c
        .request(methods::SECTION_ADD_PROJECT, serde_json::json!({"id": sections[0].id, "path": copy, "identity": want}))
        .await
        .unwrap();
    assert_eq!(added.identity.origin.as_deref(), Some("other.test/acme/ledger"));
    let sections: Vec<moonlet_proto::types::Section> = c.request(methods::SECTION_LIST, ()).await.unwrap();
    assert!(sections[0].project_ids.contains(&added.id));
}

#[tokio::test]
async fn looks_repositories_up_and_lists_them_through_gh() {
    let fixtures = concat!(env!("CARGO_MANIFEST_DIR"), "/../moonlet-core/tests/fixtures");
    let (d, _dirs) = fake_gh_daemon(&format!(
        "#!/bin/sh\ncase \"$1 $2\" in\n  \"auth status\") cat '{fixtures}/gh-auth-status.txt' ;;\n  \"repo view\") cat '{fixtures}/gh-repo-view.json' ;;\n  \"api user/repos\"*) cat '{fixtures}/gh-user-repos.json' ;;\nesac\n"
    ))
    .await;
    let mut c = d.client().await;
    let status: serde_json::Value = c.request(methods::REPO_GH_STATUS, ()).await.unwrap();
    assert_eq!(status, serde_json::json!({"installed": true, "login": "sam-rivera"}));
    let info: serde_json::Value = c.request(methods::REPO_LOOKUP, serde_json::json!({"repo": "acme/storefront"})).await.unwrap();
    assert_eq!((info["repo"].as_str(), info["default_branch"].as_str(), info["disk_kb"].as_u64()), (Some("acme/storefront"), Some("main"), Some(4911)));

    // A project whose origin is acme/payments-api is already added.
    let (repo, project) = project_with_repo(&d, &mut c).await;
    git_in(&repo, &["remote", "add", "origin", "git@github.com:acme/payments-api.git"]).unwrap();
    let list: Vec<serde_json::Value> = c.request(methods::REPO_LIST, ()).await.unwrap();
    let added: Vec<(&str, bool)> = list.iter().map(|r| (r["repo"].as_str().unwrap(), r["added"].as_bool().unwrap())).collect();
    assert_eq!(added, [("acme/storefront", false), ("acme/storefront-admin", false), ("acme/payments-api", true), ("sam-rivera/store-locator", false)]);

    // It says where: each project's folder and the sections that hold it,
    // also one in another workspace, so the dialog can offer the others.
    let row = |list: &[serde_json::Value]| list.iter().find(|r| r["repo"] == "acme/payments-api").cloned().unwrap();
    let held = |row: &serde_json::Value| -> Vec<(String, Vec<String>)> {
        row["projects"].as_array().unwrap().iter().map(|p| (p["path"].as_str().unwrap().to_string(), p["sections"].as_array().unwrap().iter().map(|s| s.as_str().unwrap().to_string()).collect())).collect()
    };
    let before = held(&row(&list));
    assert_eq!((before.len(), &before[0].0, before[0].1.len()), (1, &project.path, 1), "{before:?}");
    let play: moonlet_proto::types::Workspace = c.request(methods::WORKSPACE_CREATE, serde_json::json!({"name": "Play", "color": "blue"})).await.unwrap();
    let play_section: moonlet_proto::types::Section = c.request(methods::SECTION_CREATE, serde_json::json!({"workspace_id": play.id, "name": "Side"})).await.unwrap();
    let _: moonlet_proto::types::Project = c.request(methods::SECTION_ADD_PROJECT, serde_json::json!({"id": play_section.id, "path": project.path})).await.unwrap();
    let list: Vec<serde_json::Value> = c.request(methods::REPO_LIST, ()).await.unwrap();
    let after = held(&row(&list));
    assert_eq!((after.len(), &after[0].0, after[0].1.len()), (1, &project.path, 2), "{after:?}");
    assert!(after[0].1.contains(&before[0].1[0]) && after[0].1.contains(&play_section.id), "{after:?}");
}

/// A repository whose one commit has a fixed hash, `5af9891b…`, so tests can
/// expect its root as a literal; its origin carries a token.
fn shop_repo(dir: &std::path::Path) {
    std::fs::create_dir_all(dir).unwrap();
    for args in [
        &["init", "-q", "-b", "main"][..],
        &["-c", "user.name=t", "-c", "user.email=t@t", "-c", "commit.gpgsign=false", "commit", "-q", "--allow-empty", "-m", "init"],
        &["remote", "add", "origin", "https://user:token@github.com/acme/shop.git"],
    ] {
        let ok = Command::new("git")
            .args(args)
            .current_dir(dir)
            .env("GIT_AUTHOR_DATE", "2026-10-21T12:00:00Z")
            .env("GIT_COMMITTER_DATE", "2026-10-21T12:00:00Z")
            .output()
            .unwrap()
            .status
            .success();
        assert!(ok, "git {args:?}");
    }
}

/// X41: a project's identity is its normalized origin, without the token in
/// the remote URL, and its root commit.
#[tokio::test]
async fn a_project_has_an_identity_without_credentials() {
    use moonlet_proto::types::{Project, ProjectIdentity};
    let d = TestDaemon::start().await;
    let repo = d.home.path().join("shop");
    shop_repo(&repo);
    let mut c = d.client().await;
    let _: Project = c.request(methods::PROJECT_ADD, serde_json::json!({"path": repo})).await.unwrap();
    let want = ProjectIdentity {
        origin: Some("github.com/acme/shop".into()),
        root: Some("5af9891b3892ce4e1d3fd498c75b6aaf1b27d96a".into()),
    };
    let list: serde_json::Value = c.request(methods::PROJECT_LIST, ()).await.unwrap();
    let listed: Vec<Project> = serde_json::from_value(list.clone()).unwrap();
    assert_eq!(listed[0].identity, want);
    let one: serde_json::Value = c.request(methods::PROJECT_IDENTITY, serde_json::json!({"path": repo})).await.unwrap();
    assert_eq!(serde_json::from_value::<ProjectIdentity>(one.clone()).unwrap(), want);
    for text in [list.to_string(), one.to_string()] {
        assert!(!text.contains("token"), "{text}");
    }
}

/// X41: projects saved before identities existed get one when the daemon starts.
#[tokio::test]
async fn projects_saved_without_an_identity_get_one_on_start() {
    use moonlet_proto::types::Project;
    let home = tempfile::tempdir().unwrap();
    let repo = home.path().join("shop");
    shop_repo(&repo);
    // Saved with only half an identity, as when the root could not be read.
    let half = home.path().join("shop-half");
    shop_repo(&half);
    std::fs::create_dir_all(home.path().join(".moonlet")).unwrap();
    let state = serde_json::json!({"version": 3, "projects": [
        {"id": "p1", "name": "shop", "path": repo, "base_branch": "main"},
        {"id": "p2", "name": "gone", "path": home.path().join("gone"), "base_branch": "main"},
        {"id": "p3", "name": "shop-half", "path": half, "base_branch": "main",
         "identity": {"origin": "github.com/acme/shop", "root": null}},
    ]});
    std::fs::write(home.path().join(".moonlet/state.json"), state.to_string()).unwrap();
    let d = HomeDaemon::start(home, None).await;
    let mut c = d.client().await;
    let list: Vec<Project> = c.request(methods::PROJECT_LIST, ()).await.unwrap();
    let ids: Vec<_> = list.iter().map(|p| (p.id.as_str(), p.identity.origin.as_deref(), p.identity.root.as_deref())).collect();
    assert_eq!(
        ids,
        [
            ("p1", Some("github.com/acme/shop"), Some("5af9891b3892ce4e1d3fd498c75b6aaf1b27d96a")),
            ("p2", None, None),
            ("p3", Some("github.com/acme/shop"), Some("5af9891b3892ce4e1d3fd498c75b6aaf1b27d96a")),
        ]
    );
}

#[tokio::test]
async fn a_projects_origin_is_read_again_on_start() {
    use moonlet_proto::types::Project;
    let home = tempfile::tempdir().unwrap();
    // Its origin moved since it was saved.
    let moved = home.path().join("shop");
    shop_repo(&moved);
    // Its origin remote was removed since.
    let local = home.path().join("local");
    shop_repo(&local);
    git_in(&local, &["remote", "remove", "origin"]).unwrap();
    std::fs::create_dir_all(home.path().join(".moonlet")).unwrap();
    let root = "5af9891b3892ce4e1d3fd498c75b6aaf1b27d96a";
    let state = serde_json::json!({"version": 3, "projects": [
        {"id": "p1", "name": "shop", "path": moved, "base_branch": "main",
         "identity": {"origin": "github.com/acme/old-shop", "root": root}},
        {"id": "p2", "name": "local", "path": local, "base_branch": "main",
         "identity": {"origin": "github.com/acme/shop", "root": root}},
        // A folder that cannot be read keeps what was known.
        {"id": "p3", "name": "gone", "path": home.path().join("gone"), "base_branch": "main",
         "identity": {"origin": "github.com/acme/gone", "root": root}},
    ]});
    std::fs::write(home.path().join(".moonlet/state.json"), state.to_string()).unwrap();
    let d = HomeDaemon::start(home, None).await;
    let mut c = d.client().await;
    let list: Vec<Project> = c.request(methods::PROJECT_LIST, ()).await.unwrap();
    let ids: Vec<_> = list.iter().map(|p| (p.id.as_str(), p.identity.origin.as_deref(), p.identity.root.as_deref())).collect();
    assert_eq!(
        ids,
        [
            ("p1", Some("github.com/acme/shop"), Some(root)),
            ("p2", None, Some(root)),
            ("p3", Some("github.com/acme/gone"), Some(root)),
        ]
    );
}

/// Design systems over RPC (X64): create one from a project, check it, record
/// a sync and list it.
#[tokio::test]
async fn design_systems_over_rpc() {
    use moonlet_proto::types::Project;
    let d = TestDaemon::start().await;
    let repo = d.home.path().join("repo");
    std::fs::create_dir_all(repo.join("src")).unwrap();
    std::fs::write(repo.join("src/ui.tsx"), "export const Button = () => null;\n").unwrap();
    let git = |args: &[&str]| {
        assert!(Command::new("git").args(args).current_dir(&repo).output().unwrap().status.success(), "git {args:?}");
    };
    git(&["init", "-q", "-b", "main"]);
    git(&["add", "-A"]);
    git(&["-c", "user.name=t", "-c", "user.email=t@t", "commit", "-q", "-m", "init"]);
    let head = String::from_utf8(Command::new("git").args(["rev-parse", "--short", "HEAD"]).current_dir(&repo).output().unwrap().stdout).unwrap();

    let mut c = d.client().await;
    // A workspace that does not exist has no design folder.
    let none = c
        .request::<_, serde_json::Value>(methods::DESIGN_SYSTEMS, serde_json::json!({"workspace": "w-none"}))
        .await;
    assert!(none.is_err());
    let ws: moonlet_proto::types::Workspace =
        c.request(methods::WORKSPACE_CREATE, serde_json::json!({"name": "1devstudio", "color": "clay"})).await.unwrap();
    let w = ws.id.as_str();
    let project: Project = c.request(methods::PROJECT_ADD, serde_json::json!({"path": repo})).await.unwrap();
    let created: serde_json::Value = c
        .request(
            methods::DESIGN_SYSTEM_CREATE,
            serde_json::json!({"workspace": w, "name": "moonlet desktop", "sources": [{"project": project.id}], "cover": "all", "agent": false}),
        )
        .await
        .unwrap();
    assert_eq!((created["slug"].as_str(), created["agent"].as_u64()), (Some("moonlet-desktop"), None));
    let config = std::fs::read_to_string(d.home.path().join("design").join("library").join("systems/moonlet-desktop/config.toml")).unwrap();
    assert!(config.contains("cover = \"all\""), "{config}");
    let bad = c
        .request::<_, serde_json::Value>(
            methods::DESIGN_SYSTEM_CREATE,
            serde_json::json!({"workspace": w, "name": "x", "sources": [], "cover": "most", "agent": false}),
        )
        .await;
    assert!(bad.is_err());
    let slug = "moonlet-desktop".to_string();
    let dir = d.home.path().join("design").join("library").join("systems/moonlet-desktop");
    for (path, text) in [
        ("styles.css", "@import \"components.css\";\n"),
        ("components.css", ".btn { color: var(--color-fg); }\n"),
        ("components/buttons/button/button.html", "<!-- @dsCard group=\"Buttons\" source=\"src/ui.tsx\" -->\n<button class=\"btn\">Run</button>\n"),
    ] {
        std::fs::create_dir_all(dir.join(path).parent().unwrap()).unwrap();
        std::fs::write(dir.join(path), text).unwrap();
    }
    let problems: serde_json::Value =
        c.request(methods::DESIGN_CHECK, serde_json::json!({"workspace": w, "slug": slug})).await.unwrap();
    assert_eq!(problems[0]["path"], "components.css");
    assert_eq!(problems[0]["kind"], "unknown_token");
    assert!(dir.join("README.md").is_file());
    // The design system view's cards (X64): each as its marker says.
    let cards: serde_json::Value = c.request(methods::DESIGN_CARDS, serde_json::json!({"workspace": w, "slug": slug})).await.unwrap();
    let button = cards.as_array().unwrap().iter().find(|c| c["path"] == "components/buttons/button/button.html").expect("the button card");
    assert_eq!(
        (&button["group"], &button["name"], &button["viewport"], &button["source"], &button["marker"], &button["changed_sources"]),
        (
            &serde_json::json!("Buttons"),
            &serde_json::json!("button"),
            &serde_json::json!([900, 700]),
            &serde_json::json!(["src/ui.tsx"]),
            &serde_json::json!("<!-- @dsCard group=\"Buttons\" source=\"src/ui.tsx\" -->"),
            &serde_json::json!([])
        )
    );

    assert_eq!(
        (&button["proposals"], &button["edited_by_hand"], &button["orphaned"], &button["kept"]),
        (&serde_json::json!([]), &serde_json::json!(false), &serde_json::json!(false), &serde_json::json!(false))
    );

    // Every step a running sync reported, in step order, each with its summary.
    for (step, summary) in [("inventory", Some("1 new")), ("tokens", None), ("cards", Some("1 of 1"))] {
        let _: bool = c
            .request(methods::DESIGN_SYSTEM_PROGRESS, serde_json::json!({"workspace": w, "slug": slug, "step": step, "summary": summary}))
            .await
            .unwrap();
    }
    let list: serde_json::Value = c.request(methods::DESIGN_SYSTEMS, serde_json::json!({"workspace": w})).await.unwrap();
    assert_eq!(
        list[0]["steps"],
        serde_json::json!([
            {"step": "inventory", "summary": "1 new"},
            {"step": "tokens", "summary": null},
            {"step": "cards", "summary": "1 of 1"}
        ])
    );
    assert_eq!((&list[0]["step"], &list[0]["step_summary"]), (&serde_json::json!("cards"), &serde_json::json!("1 of 1")));
    let _: bool = c.request(methods::DESIGN_SYSTEM_SYNCED, serde_json::json!({"workspace": w, "slug": slug})).await.unwrap();
    let list: serde_json::Value = c.request(methods::DESIGN_SYSTEMS, serde_json::json!({"workspace": w})).await.unwrap();
    assert_eq!(list[0]["name"], "moonlet desktop");
    assert_eq!(list[0]["synced_commit"], head.trim());
    assert_eq!(list[0]["cards"], 1);
    assert_eq!(list[0]["step"], serde_json::Value::Null);
    assert_eq!(list[0]["steps"], serde_json::json!([]));

    // Edited by hand, with the sync's proposal beside it; then orphaned and kept for now.
    let button_path = "components/buttons/button/button.html";
    std::fs::write(dir.join(button_path), "<!-- @dsCard group=\"Buttons\" source=\"src/ui.tsx\" -->\n<button class=\"btn\">Go</button>\n").unwrap();
    std::fs::write(dir.join("components/buttons/button/button.proposed.html"), "<!-- @dsCard group=\"Buttons\" source=\"src/ui.tsx\" -->\n<button class=\"btn\">Run</button>\n").unwrap();
    let keep = serde_json::json!({"workspace": w, "slug": slug, "card": button_path, "choice": "keep"});
    assert!(c.request::<_, bool>(methods::DESIGN_SETTLE, keep.clone()).await.is_err(), "a card that is not orphaned is not kept");
    std::fs::remove_file(repo.join("src/ui.tsx")).unwrap();
    let _: bool = c.request(methods::DESIGN_SETTLE, keep).await.unwrap();
    let cards: serde_json::Value = c.request(methods::DESIGN_CARDS, serde_json::json!({"workspace": w, "slug": slug})).await.unwrap();
    let button = cards.as_array().unwrap().iter().find(|c| c["path"] == button_path).expect("the button card");
    assert_eq!(
        (&button["proposals"], &button["edited_by_hand"], &button["orphaned"], &button["kept"]),
        (
            &serde_json::json!(["components/buttons/button/button.proposed.html"]),
            &serde_json::json!(true),
            &serde_json::json!(true),
            &serde_json::json!(true)
        )
    );
    let list: serde_json::Value = c.request(methods::DESIGN_SYSTEMS, serde_json::json!({"workspace": w})).await.unwrap();
    assert_eq!(list[0]["to_settle"], 1, "its proposal waits; the orphan is kept");

    std::fs::write(repo.join("package.json"), r#"{"dependencies": {"react": "19"}, "devDependencies": {"tailwindcss": "4"}}"#).unwrap();
    let stack: Vec<String> = c.request(methods::DESIGN_DETECT, serde_json::json!({"workspace": w, "path": repo})).await.unwrap();
    assert_eq!(stack, ["React", "Tailwind"]);

    let file: serde_json::Value = c
        .request(methods::DESIGN_FILE, serde_json::json!({"workspace": w, "path": "systems/moonlet-desktop/styles.css"}))
        .await
        .unwrap();
    assert_eq!(file["content_type"], "text/css; charset=utf-8");
    let refused = c
        .request::<_, serde_json::Value>(methods::DESIGN_FILE, serde_json::json!({"workspace": w, "path": "../../git.toml"}))
        .await;
    assert!(refused.is_err());

    let _: bool = c.request(methods::DESIGN_SYSTEM_REMOVE, serde_json::json!({"workspace": w, "slug": slug})).await.unwrap();
    assert!(!dir.exists());
}

/// X64: a new design system starts its sync agent: Claude Code in the system's
/// folder, the source added read only, allowed only its design commands, with
/// a first message to build it. A sync later asks the same agent to sync again.
#[tokio::test]
async fn a_new_design_system_starts_its_sync_agent() {
    use moonlet_proto::types::{Project, Workspace};
    let d = fake_claude_daemon(FAKE_CLAUDE).await;
    let repo = d.home.path().join("repo");
    std::fs::create_dir_all(repo.join("src")).unwrap();
    std::fs::write(repo.join("src/ui.tsx"), "export const Button = () => null;\n").unwrap();
    for args in [vec!["init", "-q", "-b", "main"], vec!["add", "-A"], vec!["-c", "user.name=t", "-c", "user.email=t@t", "commit", "-q", "-m", "init"]] {
        assert!(Command::new("git").args(&args).current_dir(&repo).output().unwrap().status.success());
    }
    let mut c = d.client().await;
    let ws: Workspace = c.request(methods::WORKSPACE_CREATE, serde_json::json!({"name": "1devstudio", "color": "clay"})).await.unwrap();
    let project: Project = c.request(methods::PROJECT_ADD, serde_json::json!({"path": repo})).await.unwrap();
    let created: serde_json::Value = c
        .request(
            methods::DESIGN_SYSTEM_CREATE,
            serde_json::json!({"workspace": ws.id, "name": "moonlet desktop", "sources": [{"project": project.id}]}),
        )
        .await
        .unwrap();
    assert_eq!(created["slug"], "moonlet-desktop");
    assert_eq!(created["agent_error"], serde_json::Value::Null);
    let agent = created["agent"].as_u64().expect("an agent") as u32;

    let dir = d.home.path().join(".moonlet/design").join("library").join("systems/moonlet-desktop");
    let real_repo = repo.canonicalize().unwrap().display().to_string();
    let terminals: Vec<TerminalInfo> = c.request(methods::TERMINAL_LIST, ()).await.unwrap();
    let t = terminals.iter().find(|t| t.id == agent).expect("the agent's chat");
    // Marked as a design system's sync agent: the app notifies for it in
    // Design mode, never as a session (X65); a standalone chat is not one.
    let tag = moonlet_proto::types::DesignAgent {
        kind: moonlet_proto::types::DesignAgentKind::Sync,
        workspace: ws.id.clone(),
        slug: "moonlet-desktop".into(),
        name: "moonlet desktop".into(),
    };
    assert_eq!((t.title.as_str(), t.session_id.as_deref(), t.chat, t.design.clone()), ("Design · moonlet desktop", None, true, Some(tag)));

    let file = |name: &str| {
        let p = dir.join(name);
        move || std::fs::read_to_string(&p).unwrap_or_default()
    };
    let (args, user) = (file("claude-args"), file("claude-user"));
    for _ in 0..100 {
        if user().contains("Build the design system") {
            break;
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    let args = args();
    assert!(args.contains("--permission-mode acceptEdits"), "{args}");
    assert!(args.contains(&format!("--add-dir {real_repo}")), "{args}");
    // Nor moonlet's own state, whose copies and account decide who owns
    // each design (SAN-17).
    let home = d.home.path().join(".moonlet").canonicalize().unwrap().display().to_string();
    assert!(
        args.contains(&format!("\"deny\":[\"Edit(/{real_repo}/**)\",\"Edit(/{home}/design/.store/**)\",\"Edit(/{home}/account.json)\",\"Edit(/{home}/session-copies.json)\",\"Edit(/{home}/state.json)\",\"Edit(/{home}/moves.json)\",\"Edit(/{home}/takes.json)\"]")),
        "{args}"
    );
    assert!(args.contains("design system progress:*)"), "{args}");
    assert!(user().contains("Build the design system \\\"moonlet desktop\\\""), "{}", user());

    let list: serde_json::Value = c.request(methods::DESIGN_SYSTEMS, serde_json::json!({"workspace": ws.id})).await.unwrap();
    assert_eq!(list[0]["agent"].as_u64(), Some(agent as u64));

    // Once a sync is recorded, Sync asks the same agent to sync again.
    let _: bool = c.request(methods::DESIGN_SYSTEM_SYNCED, serde_json::json!({"workspace": ws.id, "slug": "moonlet-desktop"})).await.unwrap();
    let again: serde_json::Value =
        c.request(methods::DESIGN_SYSTEM_SYNC, serde_json::json!({"workspace": ws.id, "slug": "moonlet-desktop"})).await.unwrap();
    assert_eq!(again["agent"].as_u64(), Some(agent as u64));
    for _ in 0..100 {
        if user().contains("Sync the design system") {
            break;
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    assert!(user().contains("Sync the design system"), "{}", user());

    // A record pointing at another chat, here another system's agent, never
    // gets that chat this system's prompts: a new agent starts instead.
    let other: serde_json::Value = c
        .request(
            methods::DESIGN_SYSTEM_CREATE,
            serde_json::json!({"workspace": ws.id, "name": "storefront", "sources": [{"project": project.id}]}),
        )
        .await
        .unwrap();
    let other_agent = other["agent"].as_u64().expect("an agent");
    let record = d.home.path().join(".moonlet/design").join("library").join(".records/moonlet-desktop.toml");
    let text = std::fs::read_to_string(&record).unwrap();
    let text = text.replace(&format!("agent = {agent}"), &format!("agent = {other_agent}"));
    std::fs::write(&record, text).unwrap();
    let third: serde_json::Value =
        c.request(methods::DESIGN_SYSTEM_SYNC, serde_json::json!({"workspace": ws.id, "slug": "moonlet-desktop"})).await.unwrap();
    let third = third["agent"].as_u64().unwrap();
    assert!(third != other_agent && third != agent as u64, "reused chat {third}");

    // Two syncs at once of a system with no agent yet start only one.
    let _: serde_json::Value = c
        .request(
            methods::DESIGN_SYSTEM_CREATE,
            serde_json::json!({"workspace": ws.id, "name": "pricing", "sources": [{"project": project.id}], "agent": false}),
        )
        .await
        .unwrap();
    let mut c2 = d.client().await;
    let sync = serde_json::json!({"workspace": ws.id, "slug": "pricing"});
    let (a, b) = tokio::join!(
        c.request::<_, serde_json::Value>(methods::DESIGN_SYSTEM_SYNC, sync.clone()),
        c2.request::<_, serde_json::Value>(methods::DESIGN_SYSTEM_SYNC, sync.clone())
    );
    assert_eq!(a.unwrap()["agent"], b.unwrap()["agent"]);
    let terminals: Vec<TerminalInfo> = c.request(methods::TERMINAL_LIST, ()).await.unwrap();
    assert_eq!(terminals.iter().filter(|t| t.title == "Design · pricing").count(), 1);

    // Removing a system stops its agent.
    let _: bool = c.request(methods::DESIGN_SYSTEM_REMOVE, serde_json::json!({"workspace": ws.id, "slug": "pricing"})).await.unwrap();
    let terminals: Vec<TerminalInfo> = c.request(methods::TERMINAL_LIST, ()).await.unwrap();
    assert!(!terminals.iter().any(|t| t.title == "Design · pricing"), "the agent of a removed system still runs");
}

/// X65: a sync agent saved before its design tag said which agent it is
/// (`design: true`) comes back after a restart as a sync agent, so the app
/// still never alerts for it like a session.
#[tokio::test]
async fn a_sync_agent_saved_as_design_true_comes_back_as_a_sync_agent() {
    use moonlet_proto::types::{DesignAgentKind, Workspace};
    let mut d = fake_claude_daemon(FAKE_CLAUDE).await;
    let mut c = d.client().await;
    let ws: Workspace = c.request(methods::WORKSPACE_CREATE, serde_json::json!({"name": "1devstudio", "color": "clay"})).await.unwrap();
    let created: serde_json::Value = c
        .request(methods::DESIGN_SYSTEM_CREATE, serde_json::json!({"workspace": ws.id, "name": "storefront", "sources": []}))
        .await
        .unwrap();
    let agent = created["agent"].as_u64().expect("an agent") as u32;
    let kind = |terminals: &[TerminalInfo]| terminals.iter().find(|t| t.id == agent).and_then(|t| t.design.as_ref()).map(|tag| tag.kind);
    let terminals: Vec<TerminalInfo> = c.request(methods::TERMINAL_LIST, ()).await.unwrap();
    assert_eq!(kind(&terminals), Some(DesignAgentKind::Sync));
    // Saved as a daemon before X65 entry 7a saved it.
    let saved = d.home.path().join(format!(".moonlet/chats/{agent}.json"));
    let mut chat: serde_json::Value = serde_json::from_slice(&std::fs::read(&saved).unwrap()).unwrap();
    chat["info"]["design"] = serde_json::json!(true);
    d.stop();
    std::fs::write(&saved, serde_json::to_vec(&chat).unwrap()).unwrap();
    d.start_again().await;
    let mut c = d.client().await;
    let terminals: Vec<TerminalInfo> = c.request(methods::TERMINAL_LIST, ()).await.unwrap();
    assert!(terminals.iter().any(|t| t.id == agent), "the chat was not restored");
    assert_eq!(kind(&terminals), Some(DesignAgentKind::Sync));
}

/// A workspace with the design system `moonlet-desktop`, its README written,
/// and no sync agent; returns the workspace's id.
async fn workspace_with_system(d: &HomeDaemon, c: &mut Client) -> String {
    let ws: moonlet_proto::types::Workspace =
        c.request(methods::WORKSPACE_CREATE, serde_json::json!({"name": "1devstudio", "color": "clay"})).await.unwrap();
    let _: serde_json::Value = c
        .request(
            methods::DESIGN_SYSTEM_CREATE,
            serde_json::json!({"workspace": ws.id, "name": "moonlet desktop", "sources": [], "agent": false}),
        )
        .await
        .unwrap();
    let system = d.home.path().join(".moonlet/design").join("library").join("systems/moonlet-desktop");
    std::fs::write(system.join("README.md"), "# moonlet desktop\n\nLink styles.css; buttons are .btn.\n").unwrap();
    ws.id
}

/// Waits until `read` gives text that contains `needle`, for up to 10 s.
async fn until_contains(read: impl Fn() -> String, needle: &str) -> String {
    for _ in 0..100 {
        if read().contains(needle) {
            break;
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    read()
}

/// X65: a page that cannot be read is said to the client with no path, as
/// the did-not-load bar shows it; the daemon's log has the whole cause.
#[tokio::test]
async fn a_page_that_cannot_be_read_is_logged_with_its_cause_and_path() {
    use std::os::unix::fs::PermissionsExt;
    let d = TestDaemon::start().await;
    let mut c = d.client().await;
    let ws: moonlet_proto::types::Workspace =
        c.request(methods::WORKSPACE_CREATE, serde_json::json!({"name": "1devstudio", "color": "clay"})).await.unwrap();
    let _: serde_json::Value = c
        .request(
            methods::DESIGN_SYSTEM_CREATE,
            serde_json::json!({"workspace": ws.id, "name": "moonlet desktop", "sources": [], "agent": false}),
        )
        .await
        .unwrap();
    let design = d.home.path().join("design").join(&ws.id).join("designs/settings-page");
    std::fs::create_dir_all(design.join("pages")).unwrap();
    std::fs::write(design.join("design.toml"), "name = \"Settings page\"\nsystem = \"moonlet-desktop\"\n").unwrap();
    let page = design.join("pages/index.html");
    std::fs::write(&page, "<main>Settings</main>\n").unwrap();
    std::fs::set_permissions(&page, std::fs::Permissions::from_mode(0o000)).unwrap();

    let err = c
        .request::<_, serde_json::Value>(
            methods::DESIGN_PAGE,
            serde_json::json!({"workspace": ws.id, "slug": "settings-page", "page": "index"}),
        )
        .await
        .unwrap_err();
    // The whole of it: no folder of the home or of the design.
    assert_eq!(err.to_string(), "unreadable: the file cannot be read");

    let log = d.home.path().join("logs/moonletd.log");
    let log = until_contains(move || std::fs::read_to_string(&log).unwrap_or_default(), "cannot read a design's page").await;
    let line = log.lines().find(|l| l.contains("cannot read a design's page")).expect("the read is not logged");
    assert!(line.contains("cannot read settings-page/pages/index.html in /"), "{line}");
    assert!(line.contains(&format!("/design/{}/designs: Permission denied", ws.id)), "{line}");
}

/// X65: a removed design whose delete fails is gone from the list at once;
/// the log names what is left, and the daemon's next start deletes it.
#[tokio::test]
async fn a_removed_design_that_cannot_be_deleted_is_unlisted_and_deleted_at_the_next_start() {
    use std::os::unix::fs::PermissionsExt;
    let mut d = TestDaemon::start().await;
    let mut c = d.client().await;
    let ws: moonlet_proto::types::Workspace =
        c.request(methods::WORKSPACE_CREATE, serde_json::json!({"name": "1devstudio", "color": "clay"})).await.unwrap();
    let design = d.home.path().join("design").join(&ws.id).join("designs/gamma");
    std::fs::create_dir_all(design.join("zz-stuck")).unwrap();
    std::fs::write(design.join("design.toml"), "name = \"Gamma\"\nsystem = \"moonlet-desktop\"\n").unwrap();
    std::fs::set_permissions(design.join("zz-stuck"), std::fs::Permissions::from_mode(0o000)).unwrap();

    let _: bool = c.request(methods::DESIGN_REMOVE, serde_json::json!({"workspace": ws.id, "slug": "gamma"})).await.unwrap();
    let list: serde_json::Value = c.request(methods::DESIGN_LIST, serde_json::json!({"workspace": ws.id})).await.unwrap();
    assert_eq!(list, serde_json::json!([]));
    let left = d.home.path().join("design/.trash/1");
    let log = d.home.path().join("logs/moonletd.log");
    let said = format!("{} is left, to be deleted at the daemon's next start", left.display());
    until_contains(move || std::fs::read_to_string(&log).unwrap_or_default(), &said).await;

    // Once it can be deleted, the next start deletes it.
    std::fs::set_permissions(left.join("gamma/zz-stuck"), std::fs::Permissions::from_mode(0o755)).unwrap();
    drop(c);
    d.restart().await;
    for _ in 0..100 {
        if !left.exists() {
            break;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    assert!(!left.exists(), "{} is still there", left.display());
}

/// A design's agent starts in the permission mode the app sends, its
/// default mode for new Claude sessions; a mode Claude does not know is
/// refused before the design is made.
#[tokio::test]
async fn a_new_design_starts_its_agent_in_the_mode_the_app_gives() {
    let d = fake_claude_daemon(FAKE_CLAUDE).await;
    let mut c = d.client().await;
    let ws = workspace_with_system(&d, &mut c).await;
    let err = c
        .request::<_, serde_json::Value>(
            methods::DESIGN_CREATE,
            serde_json::json!({"workspace": ws, "name": "Bad mode", "system": "moonlet-desktop", "brief": "b", "mode": "yolo"}),
        )
        .await
        .unwrap_err();
    assert_eq!(err.to_string(), "invalid_params: unknown permission mode: yolo");
    // An agent's own `design new` never picks one: it could widen its own.
    let mut agent = Client::connect(&d.socket, "moonlet-cli").await.unwrap();
    let err = agent
        .request::<_, serde_json::Value>(
            methods::DESIGN_CREATE,
            serde_json::json!({"workspace": ws, "name": "Wider", "system": "moonlet-desktop", "brief": "b", "mode": "bypassPermissions"}),
        )
        .await
        .unwrap_err();
    assert_eq!(err.to_string(), "forbidden: only the moonlet app picks a design agent's permission mode");
    let created: serde_json::Value = c
        .request(
            methods::DESIGN_CREATE,
            serde_json::json!({"workspace": ws, "name": "Settings page", "system": "moonlet-desktop", "brief": "A left nav", "mode": "auto"}),
        )
        .await
        .unwrap();
    assert_eq!(created["agent_error"], serde_json::Value::Null);
    let dir = d.home.path().join(".moonlet/design").join(&ws).join("designs/settings-page");
    let args = dir.join("claude-args");
    let args = until_contains(move || std::fs::read_to_string(&args).unwrap_or_default(), "--permission-mode").await;
    assert!(args.contains("--permission-mode auto "), "{args}");
}

/// A design an agent starts with its own `design new` gets that agent's
/// permission mode, not Accept edits. Only the calling process's own chat
/// counts: a caller that names another chat in `spawned_by` borrows nothing.
#[tokio::test]
async fn a_design_an_agent_starts_runs_in_that_agents_mode() {
    // A Claude that runs `moonlet design new` from its design's folder when
    // its first message asks for the onboarding design.
    let cli = std::path::Path::new(env!("CARGO_BIN_EXE_moonletd")).with_file_name("moonlet");
    let script = FAKE_CLAUDE.replace(
        r#"*'"type":"user"'*) echo "$line" >> claude-user"#,
        &format!(
            r#"*'"type":"user"'*) echo "$line" >> claude-user
      case "$line" in *'Make onboarding'*) "{}" design new --system moonlet-desktop --name Onboarding b >> cli-out 2>&1 ;; esac"#,
            cli.display()
        ),
    );
    let d = fake_claude_daemon(&script).await;
    let mut c = d.client().await;
    let ws = workspace_with_system(&d, &mut c).await;
    let parent: serde_json::Value = c
        .request(
            methods::DESIGN_CREATE,
            serde_json::json!({"workspace": ws, "name": "Settings page", "system": "moonlet-desktop", "brief": "Make onboarding", "mode": "manual"}),
        )
        .await
        .unwrap();
    let designs = d.home.path().join(".moonlet/design").join(&ws).join("designs");
    let args = designs.join("onboarding/claude-args");
    let args = until_contains(move || std::fs::read_to_string(&args).unwrap_or_default(), "--permission-mode").await;
    let out = std::fs::read_to_string(designs.join("settings-page/cli-out")).unwrap_or_default();
    let user = std::fs::read_to_string(designs.join("settings-page/claude-user")).unwrap_or_default();
    assert!(args.contains("--permission-mode manual "), "{args}|{out}|{user}");
    // A process outside that chat naming it gets the default.
    let mut other = Client::connect(&d.socket, "moonlet-cli").await.unwrap();
    let _: serde_json::Value = other
        .request(
            methods::DESIGN_CREATE,
            serde_json::json!({"workspace": ws, "name": "Forged", "system": "moonlet-desktop", "brief": "b", "spawned_by": parent["agent"]}),
        )
        .await
        .unwrap();
    let args = designs.join("forged/claude-args");
    let args = until_contains(move || std::fs::read_to_string(&args).unwrap_or_default(), "--permission-mode").await;
    assert!(args.contains("--permission-mode acceptEdits "), "{args}");
}

/// A design system's sync agent starts in the mode the app gives too; its
/// chat, still open at the next sync, switches to the mode that sync gives.
#[tokio::test]
async fn a_design_system_sync_starts_its_agent_in_the_mode_the_app_gives() {
    let d = fake_claude_daemon(FAKE_CLAUDE).await;
    let mut c = d.client().await;
    let ws = workspace_with_system(&d, &mut c).await;
    let system = d.home.path().join(".moonlet/design/library/systems/moonlet-desktop");
    let (args, user) = (system.join("claude-args"), system.join("claude-user"));
    let read = |p: &std::path::Path| {
        let p = p.to_path_buf();
        move || std::fs::read_to_string(&p).unwrap_or_default()
    };
    let first: serde_json::Value = c
        .request(methods::DESIGN_SYSTEM_SYNC, serde_json::json!({"workspace": ws, "slug": "moonlet-desktop", "mode": "manual"}))
        .await
        .unwrap();
    until_contains(read(&user), "the design system").await;
    assert!(read(&args)().contains("--permission-mode manual "), "{}", read(&args)());
    let second: serde_json::Value = c
        .request(methods::DESIGN_SYSTEM_SYNC, serde_json::json!({"workspace": ws, "slug": "moonlet-desktop", "mode": "auto"}))
        .await
        .unwrap();
    assert_eq!(second["agent"], first["agent"]);
    let args = until_contains(read(&args), "--permission-mode auto ").await;
    assert!(args.contains("--permission-mode auto "), "{args}");
}

/// X65: a new workspace design starts its agent: Claude Code in the design's
/// folder, its design system's folder added read only and denied to every
/// editing tool, with the brief, the README and the design rules as its first
/// message. The list reports it, and removing the design stops it.
#[tokio::test]
async fn a_new_design_starts_its_agent_in_its_folder_on_its_design_system() {
    use moonlet_proto::types::{DesignAgent, DesignAgentKind};
    let d = fake_claude_daemon(FAKE_CLAUDE).await;
    let mut c = d.client().await;
    let ws = workspace_with_system(&d, &mut c).await;
    let created: serde_json::Value = c
        .request(
            methods::DESIGN_CREATE,
            serde_json::json!({"workspace": ws, "name": "Settings page", "system": "moonlet-desktop", "brief": "A settings page with General and Git sections"}),
        )
        .await
        .unwrap();
    let dir = d.home.path().join(".moonlet/design").join(&ws).join("designs/settings-page");
    let real_dir = dir.canonicalize().unwrap().display().to_string();
    let real_system = d.home.path().join(".moonlet/design").join("library").join("systems/moonlet-desktop").canonicalize().unwrap().display().to_string();
    assert_eq!(
        (&created["slug"], &created["name"], &created["kind"], &created["system"], &created["agent_error"]),
        (&serde_json::json!("settings-page"), &serde_json::json!("Settings page"), &serde_json::json!("workspace"), &serde_json::json!("moonlet-desktop"), &serde_json::Value::Null)
    );
    let agent = created["agent"].as_u64().expect("an agent") as u32;

    let terminals: Vec<TerminalInfo> = c.request(methods::TERMINAL_LIST, ()).await.unwrap();
    let t = terminals.iter().find(|t| t.id == agent).expect("the agent's chat");
    let tag = DesignAgent { kind: DesignAgentKind::Design, workspace: ws.clone(), slug: "settings-page".into(), name: "Settings page".into() };
    assert_eq!(
        (t.title.as_str(), t.cwd.as_str(), t.session_id.as_deref(), t.chat, t.design.clone()),
        ("Design · Settings page", real_dir.as_str(), None, true, Some(tag))
    );

    let file = |name: &str| {
        let p = dir.join(name);
        move || std::fs::read_to_string(&p).unwrap_or_default()
    };
    let user = until_contains(file("claude-user"), "design check --fix").await;
    assert!(user.contains("A settings page with General and Git sections"), "{user}");
    let args = file("claude-args")();
    assert!(args.contains("--permission-mode acceptEdits"), "{args}");
    assert!(args.contains(&format!("--add-dir {real_system}")), "{args}");
    // Nor moonlet's own state, whose copies and account decide who owns
    // each design (SAN-17).
    let home = d.home.path().join(".moonlet").canonicalize().unwrap().display().to_string();
    assert!(
        args.contains(&format!("\"deny\":[\"Edit(/{real_system}/**)\",\"Edit(/{home}/design/.store/**)\",\"Edit(/{home}/account.json)\",\"Edit(/{home}/session-copies.json)\",\"Edit(/{home}/state.json)\",\"Edit(/{home}/moves.json)\",\"Edit(/{home}/takes.json)\"]")),
        "{args}"
    );
    assert!(args.contains("design check)"), "{args}");
    // The brief went with the design system's README and the design rules.
    assert!(user.contains("Link styles.css; buttons are .btn."), "{user}");
    assert!(user.contains("Keep `data-mid` on every element"), "{user}");

    let list: serde_json::Value = c.request(methods::DESIGN_LIST, serde_json::json!({"workspace": ws})).await.unwrap();
    assert_eq!(
        (&list[0]["slug"], &list[0]["kind"], &list[0]["path"], list[0]["agent"].as_u64()),
        (&serde_json::json!("settings-page"), &serde_json::json!("workspace"), &serde_json::json!(dir), Some(agent as u64))
    );
    assert!(list[0]["agent_state"].is_string(), "{list}");
    assert_eq!(list[0]["open_comments"], 0);

    let _: bool = c.request(methods::DESIGN_REMOVE, serde_json::json!({"workspace": ws, "slug": "settings-page"})).await.unwrap();
    assert!(!dir.exists());
    let terminals: Vec<TerminalInfo> = c.request(methods::TERMINAL_LIST, ()).await.unwrap();
    assert!(!terminals.iter().any(|t| t.id == agent), "the agent of a removed design still runs");
    let list: serde_json::Value = c.request(methods::DESIGN_LIST, serde_json::json!({"workspace": ws})).await.unwrap();
    assert_eq!(list, serde_json::json!([]));
}

/// The next event `event` that `c` gets and `wanted` takes, within 15 s.
async fn next_event(c: &mut Client, event: &str, wanted: impl Fn(&serde_json::Value) -> bool) -> serde_json::Value {
    let deadline = tokio::time::Instant::now() + Duration::from_secs(15);
    loop {
        let f = tokio::time::timeout_at(deadline, c.next_frame()).await.unwrap_or_else(|_| panic!("no {event}")).unwrap().unwrap();
        if let Frame::Json(Message::Event { name, data }) = f
            && name == event
            && wanted(&data)
        {
            return data;
        }
    }
}

/// The next `design.open` event `c` gets.
async fn next_design_open(c: &mut Client) -> serde_json::Value {
    next_event(c, methods::EV_DESIGN_OPEN, |_| true).await
}

/// The next `design.changed` that names `path`.
async fn next_change_of(c: &mut Client, path: &str) -> serde_json::Value {
    next_event(c, methods::EV_DESIGN_CHANGED, |data| data["paths"].as_array().is_some_and(|p| p.iter().any(|x| x == path))).await
}

/// X65: `design.open` reaches every client as the event `design.open`, and
/// a design an agent started (`spawned_by`) is announced the same way with
/// that agent's terminal and session, so the app shows a toast instead.
#[tokio::test]
async fn design_open_and_a_design_an_agent_starts_reach_the_app() {
    let d = fake_claude_daemon(FAKE_CLAUDE).await;
    let mut c = d.client().await;
    let ws = workspace_with_system(&d, &mut c).await;
    let mut app = d.client().await;
    let refused = c
        .request::<_, serde_json::Value>(
            methods::DESIGN_CREATE,
            serde_json::json!({"workspace": ws, "name": "Settings page", "system": "moonlet-desktop", "brief": "b", "spawned_by": 99}),
        )
        .await;
    assert_eq!(refused.unwrap_err().to_string(), "invalid_params: no terminal 99");
    let created: serde_json::Value = c
        .request(methods::DESIGN_CREATE, serde_json::json!({"workspace": ws, "name": "Settings page", "system": "moonlet-desktop", "brief": "b"}))
        .await
        .unwrap();
    let agent = created["agent"].as_u64().unwrap();
    // The design's own agent stands in for an agent in a session here.
    let _: serde_json::Value = c
        .request(
            methods::DESIGN_CREATE,
            serde_json::json!({"workspace": ws, "name": "Onboarding", "system": "moonlet-desktop", "brief": "b", "spawned_by": agent}),
        )
        .await
        .unwrap();
    assert_eq!(
        next_design_open(&mut app).await,
        serde_json::json!({"workspace": ws, "slug": "onboarding", "name": "Onboarding", "spawned_by": agent})
    );
    let _: bool = c.request(methods::DESIGN_OPEN, serde_json::json!({"workspace": ws, "slug": "settings-page"})).await.unwrap();
    assert_eq!(
        next_design_open(&mut app).await,
        serde_json::json!({"workspace": ws, "slug": "settings-page", "name": "Settings page"})
    );
    let missing = c.request::<_, bool>(methods::DESIGN_OPEN, serde_json::json!({"workspace": ws, "slug": "nope"})).await;
    assert!(missing.is_err());
}

/// X65 entry 7: the design screen saves the viewport it shows a design at,
/// and design.list gives it back with the brief.
#[tokio::test]
async fn the_viewport_a_design_was_last_shown_at_is_saved_and_listed() {
    let d = fake_claude_daemon(FAKE_CLAUDE).await;
    let mut c = d.client().await;
    let ws = workspace_with_system(&d, &mut c).await;
    let _: serde_json::Value = c
        .request(methods::DESIGN_CREATE, serde_json::json!({"workspace": ws, "name": "Settings page", "system": "moonlet-desktop", "brief": "A left nav"}))
        .await
        .unwrap();
    let list: serde_json::Value = c.request(methods::DESIGN_LIST, serde_json::json!({"workspace": ws})).await.unwrap();
    assert_eq!((&list[0]["brief"], &list[0]["viewport"]), (&serde_json::json!("A left nav"), &serde_json::json!("1440x900")));
    let _: bool = c
        .request(methods::DESIGN_VIEWPORT, serde_json::json!({"workspace": ws, "slug": "settings-page", "viewport": "390x844"}))
        .await
        .unwrap();
    let list: serde_json::Value = c.request(methods::DESIGN_LIST, serde_json::json!({"workspace": ws})).await.unwrap();
    assert_eq!(list[0]["viewport"], "390x844");
    let toml = std::fs::read_to_string(d.home.path().join(".moonlet/design").join(&ws).join("designs/settings-page/design.toml")).unwrap();
    assert!(toml.contains("viewport = \"390x844\"\n"), "{toml}");
    let bad = c
        .request::<_, bool>(methods::DESIGN_VIEWPORT, serde_json::json!({"workspace": ws, "slug": "settings-page", "viewport": "phone"}))
        .await;
    assert_eq!(bad.unwrap_err().to_string(), "invalid_params: bad viewport \"phone\": give a width and a height in px, such as 390x844");
}

/// X65 entry 8: a design's comments are kept, sent and resolved over the
/// socket, each change announced as the design's, and its listing counts the
/// open ones.
#[tokio::test]
async fn a_designs_comments_are_put_sent_resolved_and_counted_in_its_listing() {
    let d = fake_claude_daemon(FAKE_CLAUDE).await;
    let mut c = d.client().await;
    let ws = workspace_with_system(&d, &mut c).await;
    let _: serde_json::Value = c
        .request(methods::DESIGN_CREATE, serde_json::json!({"workspace": ws, "name": "Settings page", "system": "moonlet-desktop", "brief": "b"}))
        .await
        .unwrap();
    let mut listener = d.client().await;
    let pin: serde_json::Value = c
        .request(
            methods::DESIGN_COMMENT_PUT,
            serde_json::json!({"workspace": ws, "slug": "settings-page", "new": {"page": "index", "mid": "m12", "tag": "nav", "text": "General Appearance", "comment": "Collapse into a menu on phone"}}),
        )
        .await
        .unwrap();
    assert_eq!(
        pin,
        serde_json::json!([{"n": 1, "page": "index", "mid": "m12", "tag": "nav", "text": "General Appearance", "comment": "Collapse into a menu on phone", "sent_at": null, "state": "open"}])
    );
    let data = next_change_of(&mut listener, "comments.json").await;
    assert_eq!(data["design"], "settings-page");
    let list: serde_json::Value = c.request(methods::DESIGN_LIST, serde_json::json!({"workspace": ws})).await.unwrap();
    assert_eq!(list[0]["open_comments"], 1);
    let sent: serde_json::Value = c
        .request(
            methods::DESIGN_COMMENT_PUT,
            serde_json::json!({"workspace": ws, "slug": "settings-page", "sent": {"pins": [{"n": 1, "comment": "Collapse into a menu on phone"}]}}),
        )
        .await
        .unwrap();
    assert!(sent[0]["sent_at"].as_u64().is_some(), "{sent}");
    let resolved: serde_json::Value = c
        .request(methods::DESIGN_COMMENT_RESOLVE, serde_json::json!({"workspace": ws, "slug": "settings-page", "n": 1}))
        .await
        .unwrap();
    assert_eq!(resolved["state"], "resolved");
    let pins: serde_json::Value = c.request(methods::DESIGN_COMMENTS, serde_json::json!({"workspace": ws, "slug": "settings-page"})).await.unwrap();
    assert_eq!((pins.as_array().map(Vec::len), &pins[0]["state"]), (Some(1), &serde_json::json!("resolved")));
    let list: serde_json::Value = c.request(methods::DESIGN_LIST, serde_json::json!({"workspace": ws})).await.unwrap();
    assert_eq!(list[0]["open_comments"], 0);
    let bad = c
        .request::<_, serde_json::Value>(
            methods::DESIGN_COMMENT_PUT,
            serde_json::json!({"workspace": ws, "slug": "settings-page", "new": {"page": "index", "mid": "x\"]", "tag": "nav", "text": "", "comment": "c"}}),
        )
        .await;
    assert_eq!(bad.unwrap_err().to_string(), "invalid_params: bad data-mid \"x\"]\"");
}

/// X65: comment changes that overlap, here the first pins of a design
/// without a `comments.json` and then edits to them, each from its own
/// client, keep every pin, numbered once each.
#[tokio::test]
async fn overlapping_comment_changes_keep_every_pin() {
    let d = fake_claude_daemon(FAKE_CLAUDE).await;
    let mut c = d.client().await;
    let ws = workspace_with_system(&d, &mut c).await;
    let _: serde_json::Value = c
        .request(methods::DESIGN_CREATE, serde_json::json!({"workspace": ws, "name": "Settings page", "system": "moonlet-desktop", "brief": "b"}))
        .await
        .unwrap();
    const PINS: u64 = 12;
    let mut clients = Vec::new();
    for _ in 0..PINS {
        clients.push(d.client().await);
    }
    // Each change on its own client, all at once.
    let put_all = |clients: Vec<Client>, change: fn(u64) -> serde_json::Value| {
        let runs: Vec<_> = clients
            .into_iter()
            .zip(1..)
            .map(|(mut c, i)| {
                let mut params = serde_json::json!({"workspace": ws, "slug": "settings-page"});
                params.as_object_mut().unwrap().extend(change(i).as_object().unwrap().clone());
                tokio::spawn(async move {
                    c.request::<_, serde_json::Value>(methods::DESIGN_COMMENT_PUT, params).await.unwrap();
                    c
                })
            })
            .collect();
        async move {
            let mut back = Vec::new();
            for run in runs {
                back.push(run.await.unwrap());
            }
            back
        }
    };
    let clients = put_all(clients, |i| serde_json::json!({"new": {"page": "index", "mid": format!("m{i}"), "tag": "p", "text": "", "comment": format!("comment {i}")}})).await;
    let mut pins: serde_json::Value = c.request(methods::DESIGN_COMMENTS, serde_json::json!({"workspace": ws, "slug": "settings-page"})).await.unwrap();
    let mut mids: Vec<String> = pins.as_array().unwrap().iter().map(|p| p["mid"].as_str().unwrap().to_string()).collect();
    mids.sort();
    let mut want: Vec<String> = (1..=PINS).map(|i| format!("m{i}")).collect();
    want.sort();
    assert_eq!(mids, want);
    put_all(clients, |n| serde_json::json!({"edit": {"n": n, "comment": format!("edited {n}")}})).await;
    pins = c.request(methods::DESIGN_COMMENTS, serde_json::json!({"workspace": ws, "slug": "settings-page"})).await.unwrap();
    let got: Vec<(u64, &str)> = pins.as_array().unwrap().iter().map(|p| (p["n"].as_u64().unwrap(), p["comment"].as_str().unwrap())).collect();
    let edited: Vec<String> = (1..=PINS).map(|n| format!("edited {n}")).collect();
    assert_eq!(got, (1..=PINS).zip(edited.iter().map(String::as_str)).collect::<Vec<_>>());
}

/// X65 entry 9: the visual editor reads a page with its version and saves it
/// over that version, exactly as sent; a save over a page that changed on
/// disk since is refused as `stale` and leaves the change.
#[tokio::test]
async fn a_page_is_read_with_its_version_saved_as_sent_and_a_stale_save_is_refused() {
    let d = fake_claude_daemon(FAKE_CLAUDE).await;
    let mut c = d.client().await;
    let ws = workspace_with_system(&d, &mut c).await;
    let _: serde_json::Value = c
        .request(methods::DESIGN_CREATE, serde_json::json!({"workspace": ws, "name": "Settings page", "system": "moonlet-desktop", "brief": "b"}))
        .await
        .unwrap();
    let file = d.home.path().join(".moonlet/design").join(&ws).join("designs/settings-page/pages/index.html");
    std::fs::create_dir_all(file.parent().unwrap()).unwrap();
    std::fs::write(&file, "<!doctype html>\r\n<body data-mid=\"m1\">\r\n<h1 data-mid=m2>Settings</h1>\r\n</body>\r\n").unwrap();
    let page: serde_json::Value = c
        .request(methods::DESIGN_PAGE, serde_json::json!({"workspace": ws, "slug": "settings-page", "page": "index"}))
        .await
        .unwrap();
    assert_eq!(
        page,
        serde_json::json!({"html": "<!doctype html>\r\n<body data-mid=\"m1\">\r\n<h1 data-mid=m2>Settings</h1>\r\n</body>\r\n", "version": "481faada599299fe4a62df14441b3ede9a8a2d0a53b1c90e93902910d05ec0e4", "parse_error": null})
    );
    let mut listener = d.client().await;
    let edited = "<!doctype html>\r\n<body data-mid=\"m1\">\r\n<h1 data-mid=m2>Settings &amp; more</h1>\r\n</body>\r\n";
    let saved: serde_json::Value = c
        .request(
            methods::DESIGN_WRITE_PAGE,
            serde_json::json!({"workspace": ws, "slug": "settings-page", "page": "index", "html": edited, "base_version": page["version"]}),
        )
        .await
        .unwrap();
    assert_eq!(std::fs::read_to_string(&file).unwrap(), edited);
    let again: serde_json::Value = c
        .request(methods::DESIGN_PAGE, serde_json::json!({"workspace": ws, "slug": "settings-page", "page": "index"}))
        .await
        .unwrap();
    assert_eq!(again["version"], saved["version"]);
    let data = next_change_of(&mut listener, "pages/index.html").await;
    assert_eq!(data["design"], "settings-page");
    std::fs::write(&file, "<p data-mid=\"m1\">The agent's</p>\n").unwrap();
    let stale = c
        .request::<_, serde_json::Value>(
            methods::DESIGN_WRITE_PAGE,
            serde_json::json!({"workspace": ws, "slug": "settings-page", "page": "index", "html": "<p>mine</p>", "base_version": saved["version"]}),
        )
        .await;
    assert_eq!(stale.unwrap_err().to_string(), "stale: pages/index.html changed since it was read");
    assert_eq!(std::fs::read_to_string(&file).unwrap(), "<p data-mid=\"m1\">The agent's</p>\n");
    let bad = c
        .request::<_, serde_json::Value>(
            methods::DESIGN_WRITE_PAGE,
            serde_json::json!({"workspace": ws, "slug": "settings-page", "page": "../design", "html": "x", "base_version": "0"}),
        )
        .await;
    assert_eq!(bad.unwrap_err().to_string(), "invalid_params: bad page \"../design\"");
}

/// X65: saves of one page that overlap, each from its own client and all
/// over the version read, are taken one at a time: one is saved, every
/// other is refused as `stale`, and the file is the one saved.
#[tokio::test]
async fn overlapping_saves_of_a_page_over_one_version_save_one_and_refuse_the_others_as_stale() {
    let d = fake_claude_daemon(FAKE_CLAUDE).await;
    let mut c = d.client().await;
    let ws = workspace_with_system(&d, &mut c).await;
    let _: serde_json::Value = c
        .request(methods::DESIGN_CREATE, serde_json::json!({"workspace": ws, "name": "Settings page", "system": "moonlet-desktop", "brief": "b"}))
        .await
        .unwrap();
    let file = d.home.path().join(".moonlet/design").join(&ws).join("designs/settings-page/pages/index.html");
    std::fs::create_dir_all(file.parent().unwrap()).unwrap();
    const SAVES: usize = 12;
    for round in 0..5 {
        std::fs::write(&file, format!("<!doctype html>\n<body data-mid=\"m1\"><h1 data-mid=\"m2\">Round {round}</h1></body>\n")).unwrap();
        let page: serde_json::Value = c
            .request(methods::DESIGN_PAGE, serde_json::json!({"workspace": ws, "slug": "settings-page", "page": "index"}))
            .await
            .unwrap();
        let mut runs = Vec::new();
        for i in 0..SAVES {
            let mut client = d.client().await;
            let html = format!("<!doctype html>\n<body data-mid=\"m1\"><h1 data-mid=\"m2\">Round {round}, save {i}</h1></body>\n");
            let params = serde_json::json!({"workspace": ws, "slug": "settings-page", "page": "index", "html": html, "base_version": page["version"]});
            runs.push(tokio::spawn(async move { (html, client.request::<_, serde_json::Value>(methods::DESIGN_WRITE_PAGE, params).await.map_err(|e| e.to_string())) }));
        }
        let mut saved = Vec::new();
        for run in runs {
            match run.await.unwrap() {
                (html, Ok(_)) => saved.push(html),
                (_, Err(e)) => assert_eq!(e, "stale: pages/index.html changed since it was read"),
            }
        }
        assert_eq!(saved.len(), 1, "round {round}: saved {saved:?}");
        assert_eq!(std::fs::read_to_string(&file).unwrap(), saved[0]);
    }
}

/// X65 entry 10: the visual editor's tokens and snippets come from the
/// design's own design system.
#[tokio::test]
async fn a_designs_kit_gives_its_systems_tokens_and_snippet_cards() {
    let d = fake_claude_daemon(FAKE_CLAUDE).await;
    let mut c = d.client().await;
    let ws = workspace_with_system(&d, &mut c).await;
    let _: serde_json::Value = c
        .request(methods::DESIGN_CREATE, serde_json::json!({"workspace": ws, "name": "Settings page", "system": "moonlet-desktop", "brief": "b"}))
        .await
        .unwrap();
    let system = d.home.path().join(".moonlet/design").join("library").join("systems/moonlet-desktop");
    std::fs::create_dir_all(system.join("tokens")).unwrap();
    std::fs::write(system.join("styles.css"), "@import \"tokens/scale.css\";\n").unwrap();
    std::fs::write(system.join("tokens/scale.css"), ":root { --space-4: 16px; }\n").unwrap();
    let card = "<!-- @dsCard group=\"Forms\" name=\"Switch\" -->\n<section class=\"ds-cell\" data-snippet=\"forms/switch/on\"><h4>on</h4><div class=\"ds-mount\"><span class=\"switch is-on\"></span></div></section>\n";
    let file = system.join("components/forms/Switch/Switch.html");
    std::fs::create_dir_all(file.parent().unwrap()).unwrap();
    std::fs::write(&file, card).unwrap();
    let kit: serde_json::Value = c
        .request(methods::DESIGN_KIT, serde_json::json!({"workspace": ws, "slug": "settings-page"}))
        .await
        .unwrap();
    assert_eq!(
        kit,
        serde_json::json!({
            "system": "moonlet-desktop",
            "tokens": [{"name": "--space-4", "value": "16px", "family": "spacing"}],
            "cards": [{"path": "components/forms/Switch/Switch.html", "group": "Forms", "name": "Switch", "html": card}],
        })
    );
}

/// X65: a design needs a design system its workspace has, and a session
/// design a session moonlet has.
#[tokio::test]
async fn a_design_on_an_unknown_system_or_in_an_unknown_session_is_refused() {
    let d = fake_claude_daemon(FAKE_CLAUDE).await;
    let mut c = d.client().await;
    let ws = workspace_with_system(&d, &mut c).await;
    let unknown = c
        .request::<_, serde_json::Value>(methods::DESIGN_CREATE, serde_json::json!({"workspace": ws, "name": "x", "system": "storefront", "brief": "b"}))
        .await;
    assert_eq!(unknown.unwrap_err().to_string(), "invalid_params: no design system \"storefront\"");
    let session = c
        .request::<_, serde_json::Value>(
            methods::DESIGN_CREATE,
            serde_json::json!({"workspace": ws, "name": "x", "system": "moonlet-desktop", "brief": "b", "session": "s1"}),
        )
        .await;
    assert_eq!(session.unwrap_err().to_string(), "invalid_params: no session \"s1\"");
    let list: serde_json::Value = c.request(methods::DESIGN_LIST, serde_json::json!({"workspace": ws})).await.unwrap();
    assert_eq!(list, serde_json::json!([]));
    let terminals: Vec<TerminalInfo> = c.request(methods::TERMINAL_LIST, ()).await.unwrap();
    assert!(!terminals.iter().any(|t| t.chat), "an agent started for a design that was refused");
}

/// X64, X65: a Design mode agent whose first message cannot reach Claude Code
/// (here a `claude` whose interpreter is missing, so it never starts) leaves
/// no chat behind: the design or system is made, with why its agent did not start.
#[tokio::test]
async fn a_design_mode_agent_that_cannot_take_its_first_message_leaves_no_chat_behind() {
    let d = fake_claude_daemon("#!/nonexistent/interpreter\n").await;
    let mut c = d.client().await;
    let ws = workspace_with_system(&d, &mut c).await;
    let created: serde_json::Value = c
        .request(methods::DESIGN_CREATE, serde_json::json!({"workspace": ws, "name": "Settings page", "system": "moonlet-desktop", "brief": "b"}))
        .await
        .unwrap();
    assert_eq!(created["agent"], serde_json::Value::Null);
    assert!(created["agent_error"].is_string(), "{created}");
    let terminals: Vec<TerminalInfo> = c.request(methods::TERMINAL_LIST, ()).await.unwrap();
    assert!(!terminals.iter().any(|t| t.chat), "a design's agent that never started is left behind");

    let system: serde_json::Value = c
        .request(methods::DESIGN_SYSTEM_CREATE, serde_json::json!({"workspace": ws, "name": "storefront", "sources": []}))
        .await
        .unwrap();
    assert_eq!((&system["slug"], &system["agent"]), (&serde_json::json!("storefront"), &serde_json::Value::Null));
    assert!(system["agent_error"].is_string(), "{system}");
    let terminals: Vec<TerminalInfo> = c.request(methods::TERMINAL_LIST, ()).await.unwrap();
    assert!(!terminals.iter().any(|t| t.chat), "a sync agent that never started is left behind");
}

/// X65: a design's agent whose ownership record cannot be saved leaves no
/// chat behind that no design owns.
#[tokio::test]
async fn a_designs_agent_whose_record_cannot_be_saved_leaves_no_chat_behind() {
    use std::os::unix::fs::PermissionsExt;
    let d = fake_claude_daemon(FAKE_CLAUDE).await;
    let mut c = d.client().await;
    let ws = workspace_with_system(&d, &mut c).await;
    let records = d.home.path().join(".moonlet/design").join(&ws).join(".records/designs");
    std::fs::create_dir_all(&records).unwrap();
    std::fs::set_permissions(&records, std::fs::Permissions::from_mode(0o555)).unwrap();
    let created: serde_json::Value = c
        .request(methods::DESIGN_CREATE, serde_json::json!({"workspace": ws, "name": "Settings page", "system": "moonlet-desktop", "brief": "b"}))
        .await
        .unwrap();
    std::fs::set_permissions(&records, std::fs::Permissions::from_mode(0o755)).unwrap();
    assert_eq!(created["agent"], serde_json::Value::Null);
    assert!(created["agent_error"].is_string(), "{created}");
    let terminals: Vec<TerminalInfo> = c.request(methods::TERMINAL_LIST, ()).await.unwrap();
    assert!(!terminals.iter().any(|t| t.chat), "a chat no design owns is left behind");
}

/// X65: a design's agent is owned by moonletd and comes back after a restart,
/// still its design's, with its tag.
#[tokio::test]
async fn a_designs_agent_comes_back_after_a_restart() {
    use moonlet_proto::types::DesignAgentKind;
    let mut d = fake_claude_daemon(FAKE_CLAUDE).await;
    let mut c = d.client().await;
    let ws = workspace_with_system(&d, &mut c).await;
    let created: serde_json::Value = c
        .request(methods::DESIGN_CREATE, serde_json::json!({"workspace": ws, "name": "Settings page", "system": "moonlet-desktop", "brief": "b"}))
        .await
        .unwrap();
    let agent = created["agent"].as_u64().expect("an agent") as u32;
    d.restart().await;
    let mut c = d.client().await;
    let terminals: Vec<TerminalInfo> = c.request(methods::TERMINAL_LIST, ()).await.unwrap();
    let t = terminals.iter().find(|t| t.id == agent).expect("the restored chat");
    assert_eq!(
        (t.chat, t.design.as_ref().map(|tag| (tag.kind, tag.slug.as_str()))),
        (true, Some((DesignAgentKind::Design, "settings-page")))
    );
    let list: serde_json::Value = c.request(methods::DESIGN_LIST, serde_json::json!({"workspace": ws})).await.unwrap();
    assert_eq!(list[0]["agent"].as_u64(), Some(agent as u64), "{list}");
}

/// A workspace design whose agent is not running (its chat closed, or the
/// design moved in without one) gets it back with `design.agent.start`: one
/// agent, in the mode the app gives, told its pages are written already.
/// Only the app starts it, and a running agent is given back, not doubled.
#[tokio::test]
async fn a_designs_agent_that_is_not_running_starts_again_from_its_pages() {
    let d = fake_claude_daemon(FAKE_CLAUDE).await;
    let mut c = d.client().await;
    let ws = workspace_with_system(&d, &mut c).await;
    let created: serde_json::Value = c
        .request(methods::DESIGN_CREATE, serde_json::json!({"workspace": ws, "name": "Settings page", "system": "moonlet-desktop", "brief": "A left nav"}))
        .await
        .unwrap();
    let first = created["agent"].as_u64().expect("an agent") as u32;
    let dir = d.home.path().join(".moonlet/design").join(&ws).join("designs/settings-page");
    let user = dir.join("claude-user");
    until_contains(move || std::fs::read_to_string(&user).unwrap_or_default(), "A left nav").await;
    std::fs::write(dir.join("pages/index.html"), "<main data-mid=\"m1\">Settings</main>\n").unwrap();
    let _: bool = c.request(methods::TERMINAL_KILL, TerminalKill { id: first, remove: true }).await.unwrap();
    std::fs::remove_file(dir.join("claude-user")).unwrap();
    let list: serde_json::Value = c.request(methods::DESIGN_LIST, serde_json::json!({"workspace": ws})).await.unwrap();
    assert_eq!(list[0]["agent"], serde_json::Value::Null, "{list}");

    let design = serde_json::json!({"workspace": ws, "slug": "settings-page"});
    let mut agent = Client::connect(&d.socket, "moonlet-cli").await.unwrap();
    let err = agent.request::<_, serde_json::Value>(methods::DESIGN_AGENT_START, &design).await.unwrap_err();
    assert_eq!(err.to_string(), "forbidden: only the moonlet app does that");

    let started: serde_json::Value = c
        .request(methods::DESIGN_AGENT_START, serde_json::json!({"workspace": ws, "slug": "settings-page", "mode": "auto"}))
        .await
        .unwrap();
    let again = started["agent"].as_u64().expect("an agent") as u32;
    assert_ne!(again, first);
    assert_eq!(started["started"], true);
    let user = dir.join("claude-user");
    let told = until_contains(move || std::fs::read_to_string(&user).unwrap_or_default(), "design check --fix").await;
    assert!(told.contains("its pages are written already. Read them, then wait for what the user asks. Its brief was: A left nav"), "{told}");
    let args = std::fs::read_to_string(dir.join("claude-args")).unwrap();
    assert!(args.lines().last().unwrap().contains("--permission-mode auto "), "{args}");

    let twice: serde_json::Value = c.request(methods::DESIGN_AGENT_START, &design).await.unwrap();
    assert_eq!((twice["agent"].as_u64(), &twice["started"]), (Some(again as u64), &serde_json::json!(false)));
    let terminals: Vec<TerminalInfo> = c.request(methods::TERMINAL_LIST, ()).await.unwrap();
    assert_eq!(terminals.iter().filter(|t| t.chat).count(), 1, "{terminals:?}");
    let list: serde_json::Value = c.request(methods::DESIGN_LIST, serde_json::json!({"workspace": ws})).await.unwrap();
    assert_eq!(list[0]["agent"].as_u64(), Some(again as u64), "{list}");
}

/// A design's conversation outlives the chat the daemon stops when the
/// design moves (here: shared into the library). Starting its agent again
/// goes on from it: its messages show, its transcript is where Claude Code
/// looks for the new folder, and its next message resumes it. New
/// conversation (`fresh`) starts over with the brief instead.
#[tokio::test]
async fn a_moved_designs_agent_goes_on_from_its_conversation_and_new_conversation_starts_over() {
    let (d, mut c, slug, old_cwd, projects) = shared_design_with_conversation(true).await;
    let new = d.home.path().join(".moonlet/design/library/designs").join(&slug);
    let design = serde_json::json!({"workspace": "library", "slug": slug});
    let started: serde_json::Value = c.request(methods::DESIGN_AGENT_START, &design).await.unwrap();
    let again = started["agent"].as_u64().expect("an agent") as u32;
    let terminals: Vec<TerminalInfo> = c.request(methods::TERMINAL_LIST, ()).await.unwrap();
    let new_cwd = terminals.iter().find(|t| t.id == again).unwrap().cwd.clone();
    assert_ne!(new_cwd, old_cwd);
    let state: moonlet_proto::types::ChatState = c.request(methods::CHAT_STATE, serde_json::json!({"id": again})).await.unwrap();
    assert_eq!(state.agent_session.as_deref(), Some(CONVERSATION));
    assert!(state.items.iter().any(|i| i.kind == "user" && i.text == "Make the nav darker"), "{:?}", state.items);
    assert_eq!(
        std::fs::read_to_string(projects.join(claude_folder_of(&new_cwd)).join(format!("{CONVERSATION}.jsonl"))).unwrap(),
        "{\"type\":\"user\"}\n"
    );
    let _: bool = c.request(methods::CHAT_SEND, serde_json::json!({"id": again, "text": "Bigger buttons", "images": []})).await.unwrap();
    // It went on: the user's message was the first it was sent, never its brief again.
    let user = new.join("claude-user");
    let sent = until_contains(move || std::fs::read_to_string(&user).unwrap_or_default(), "Bigger buttons").await;
    assert!(!sent.contains("design check --fix"), "{sent}");
    let args = new.join("claude-args");
    let args = until_contains(move || std::fs::read_to_string(&args).unwrap_or_default(), "--resume").await;
    assert!(args.lines().last().unwrap().contains(&format!("--resume {CONVERSATION}")), "{args}");

    // New conversation, once that turn is over: the brief again, in a conversation of its own.
    until_turn_over(&mut c, again).await;
    let user = new.join("claude-user");
    let _ = std::fs::remove_file(&user);
    let _ = std::fs::remove_file(new.join("claude-args"));
    let fresh: serde_json::Value = c.request(methods::DESIGN_AGENT_START, serde_json::json!({"workspace": "library", "slug": slug, "fresh": true})).await.unwrap();
    let newest = fresh["agent"].as_u64().expect("an agent") as u32;
    assert_ne!(newest, again);
    let told = until_contains(move || std::fs::read_to_string(&user).unwrap_or_default(), "design check --fix").await;
    assert!(told.contains("A left nav"), "{told}");
    let args = std::fs::read_to_string(new.join("claude-args")).unwrap();
    assert!(!args.contains("--resume"), "{args}");
    let terminals: Vec<TerminalInfo> = c.request(methods::TERMINAL_LIST, ()).await.unwrap();
    assert_eq!(terminals.iter().filter(|t| t.chat).map(|t| t.id).collect::<Vec<_>>(), vec![newest]);
}

/// The folder under `projects/` where Claude Code keeps the conversations
/// had in folder `cwd` (resolved already): every character but a letter or
/// a digit as `-`, as Claude Code names it.
fn claude_folder_of(cwd: &str) -> String {
    cwd.chars().map(|ch| if ch.is_ascii_alphanumeric() { ch } else { '-' }).collect()
}

/// The conversation of the design agents [`shared_design_with_conversation`] starts.
const CONVERSATION: &str = "0b7e6c1a-6f5d-4a59-9a43-2f1d3c4b5a69";

/// A design, "Settings page", whose agent was sent its brief and "Make the
/// nav darker" in conversation [`CONVERSATION`], then shared into the
/// library, which stops its chat. Its transcript is where Claude Code keeps
/// it when `transcript`. Gives the daemon, its client, the design's slug
/// in the library, the folder its agent worked in, and Claude Code's
/// `projects` folder.
async fn shared_design_with_conversation(transcript: bool) -> (HomeDaemon, Client, String, String, PathBuf) {
    let d = fake_claude_daemon(&FAKE_CLAUDE.replace("\"session_id\":\"s1\"", &format!("\"session_id\":\"{CONVERSATION}\""))).await;
    let mut c = d.client().await;
    let ws = workspace_with_system(&d, &mut c).await;
    let created: serde_json::Value = c
        .request(methods::DESIGN_CREATE, serde_json::json!({"workspace": ws, "name": "Settings page", "system": "moonlet-desktop", "brief": "A left nav"}))
        .await
        .unwrap();
    let first = created["agent"].as_u64().expect("an agent") as u32;
    let old = d.home.path().join(".moonlet/design").join(&ws).join("designs/settings-page");
    let user = old.join("claude-user");
    until_contains(move || std::fs::read_to_string(&user).unwrap_or_default(), "design check --fix").await;
    until_turn_over(&mut c, first).await;
    let _: bool = c.request(methods::CHAT_SEND, serde_json::json!({"id": first, "text": "Make the nav darker", "images": []})).await.unwrap();
    let user = old.join("claude-user");
    until_contains(move || std::fs::read_to_string(&user).unwrap_or_default(), "Make the nav darker").await;
    until_turn_over(&mut c, first).await;
    // Claude Code keeps the conversation under its working directory's project folder.
    let terminals: Vec<TerminalInfo> = c.request(methods::TERMINAL_LIST, ()).await.unwrap();
    let old_cwd = terminals.iter().find(|t| t.id == first).unwrap().cwd.clone();
    let projects = d.home.path().join(".claude/projects");
    if transcript {
        std::fs::create_dir_all(projects.join(claude_folder_of(&old_cwd))).unwrap();
        std::fs::write(projects.join(claude_folder_of(&old_cwd)).join(format!("{CONVERSATION}.jsonl")), "{\"type\":\"user\"}\n").unwrap();
    }

    let slug: String = c.request(methods::DESIGN_SHARE, serde_json::json!({"workspace": ws, "slug": "settings-page"})).await.unwrap();
    let list: serde_json::Value = c.request(methods::DESIGN_LIST, serde_json::json!({"workspace": "library"})).await.unwrap();
    assert_eq!(list[0]["agent"], serde_json::Value::Null, "{list}");

    // What its agent was sent moved with the folder.
    std::fs::remove_file(d.home.path().join(".moonlet/design/library/designs").join(&slug).join("claude-user")).unwrap();
    (d, c, slug, old_cwd, projects)
}

/// X114: a design's agent that goes on from its conversation in a new chat,
/// after its design moved, refers to what it referred to before: the copies
/// are the new chat's, and its next message says where they are.
#[tokio::test]
async fn a_moved_designs_agent_refers_to_its_artifacts_still() {
    let d = fake_claude_daemon(FAKE_CLAUDE).await;
    let mut c = d.client().await;
    let ws = workspace_with_system(&d, &mut c).await;
    let mut agents = Vec::new();
    for name in ["Billing page", "Settings page", "Old page"] {
        let created: serde_json::Value = c
            .request(methods::DESIGN_CREATE, serde_json::json!({"workspace": ws, "name": name, "system": "moonlet-desktop", "brief": "A left nav"}))
            .await
            .unwrap();
        agents.push(created["agent"].as_u64().expect("an agent") as u32);
    }
    let first = agents[1];
    let user = d.home.path().join(".moonlet/design").join(&ws).join("designs/settings-page/claude-user");
    until_contains(move || std::fs::read_to_string(&user).unwrap_or_default(), "design check --fix").await;
    until_turn_over(&mut c, first).await;
    let id = format!("design:workspace:{ws}:billing-page");
    let old = format!("design:workspace:{ws}:old-page");
    for id in [&id, &old] {
        let _: serde_json::Value = c.request(methods::ARTIFACT_ATTACH, serde_json::json!({"chat": first, "id": id})).await.unwrap();
    }

    let slug: String = c.request(methods::DESIGN_SHARE, serde_json::json!({"workspace": ws, "slug": "settings-page"})).await.unwrap();
    // One it referred to goes while no chat has the conversation.
    let _: serde_json::Value = c.request(methods::DESIGN_REMOVE, serde_json::json!({"workspace": ws, "slug": "old-page"})).await.unwrap();
    let started: serde_json::Value = c.request(methods::DESIGN_AGENT_START, serde_json::json!({"workspace": "library", "slug": slug})).await.unwrap();
    let again = started["agent"].as_u64().expect("an agent") as u32;
    assert_ne!(again, first);
    let refs = d.home.path().join(".moonlet/artifacts/refs").join(format!("chat-{again}"));
    let folder = refs.join("design-billing-page");
    assert!(folder.join("design.toml").is_file());
    let real = std::fs::canonicalize(&refs).unwrap().display().to_string();
    assert!(add_dirs(&mut c, again).await.contains(&real));
    let _: bool = c.request(methods::CHAT_SEND, serde_json::json!({"id": again, "text": "Bigger buttons", "images": []})).await.unwrap();
    let heard = heard_until(&d.home.path().join(".moonlet/design/library/designs").join(&slug), "Bigger buttons").await;
    assert!(heard.contains(&format!("(design, live, read only): {}. It always holds the latest version", folder.display())), "{heard}");
    assert!(heard.contains(&format!("An artifact you referred to moved or was deleted, and its copy is gone: {old}")), "{heard}");
}

/// A moved design whose transcript Claude Code no longer has goes on with
/// its messages, in a new conversation: its next message does not resume one.
#[tokio::test]
async fn a_moved_designs_agent_whose_transcript_is_gone_keeps_its_messages_in_a_new_conversation() {
    let (d, mut c, slug, _, _) = shared_design_with_conversation(false).await;
    let started: serde_json::Value = c.request(methods::DESIGN_AGENT_START, serde_json::json!({"workspace": "library", "slug": slug})).await.unwrap();
    let again = started["agent"].as_u64().expect("an agent") as u32;
    let state: moonlet_proto::types::ChatState = c.request(methods::CHAT_STATE, serde_json::json!({"id": again})).await.unwrap();
    assert_eq!(state.agent_session, None);
    assert!(state.items.iter().any(|i| i.kind == "user" && i.text == "Make the nav darker"), "{:?}", state.items);
    let _: bool = c.request(methods::CHAT_SEND, serde_json::json!({"id": again, "text": "Bigger buttons", "images": []})).await.unwrap();
    let new = d.home.path().join(".moonlet/design/library/designs").join(&slug);
    let user = new.join("claude-user");
    until_contains(move || std::fs::read_to_string(&user).unwrap_or_default(), "Bigger buttons").await;
    let args = std::fs::read_to_string(new.join("claude-args")).unwrap();
    assert!(!args.lines().last().unwrap().contains("--resume"), "{args}");
}

/// New conversation is refused while the design's agent works: it would
/// cut its turn off. The agent stays.
#[tokio::test]
async fn new_conversation_is_refused_while_the_designs_agent_works() {
    // A `claude` that takes every message and never ends its turn.
    let d = fake_claude_daemon(&FAKE_CLAUDE.replace(
        r#"      echo '{"type":"result","subtype":"success","is_error":false,"total_cost_usd":0,"usage":{"input_tokens":1,"output_tokens":1}}' ;;"#,
        "      ;;",
    ))
    .await;
    let mut c = d.client().await;
    let ws = workspace_with_system(&d, &mut c).await;
    let created: serde_json::Value = c
        .request(methods::DESIGN_CREATE, serde_json::json!({"workspace": ws, "name": "Settings page", "system": "moonlet-desktop", "brief": "A left nav"}))
        .await
        .unwrap();
    let agent = created["agent"].as_u64().expect("an agent") as u32;
    let dir = d.home.path().join(".moonlet/design").join(&ws).join("designs/settings-page");
    let user = dir.join("claude-user");
    until_contains(move || std::fs::read_to_string(&user).unwrap_or_default(), "A left nav").await;
    let err = c
        .request::<_, serde_json::Value>(methods::DESIGN_AGENT_START, serde_json::json!({"workspace": ws, "slug": "settings-page", "fresh": true}))
        .await
        .unwrap_err();
    assert_eq!(err.to_string(), "busy: Claude is working on the design: start a new conversation once it stops");
    let list: serde_json::Value = c.request(methods::DESIGN_LIST, serde_json::json!({"workspace": ws})).await.unwrap();
    assert_eq!(list[0]["agent"].as_u64(), Some(agent as u64), "{list}");
}

/// Waits until chat `id` is not working, for up to 10 s.
async fn until_turn_over(c: &mut Client, id: u32) {
    for _ in 0..100 {
        let state: moonlet_proto::types::ChatState = c.request(methods::CHAT_STATE, serde_json::json!({"id": id})).await.unwrap();
        if state.status != "working" {
            return;
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    panic!("chat {id} is still working");
}

/// A `claude` for Design mode's agents: it records its arguments
/// (`claude-args`) and every message (`claude-user`) in its folder, and
/// answers each message at once.
const FAKE_CLAUDE: &str = r#"#!/bin/sh
echo "$@" >> claude-args
while IFS= read -r line; do
  case "$line" in
    *'"subtype":"initialize"'*) echo '{"type":"system","subtype":"init","session_id":"s1","model":"fake"}' ;;
    *'"type":"user"'*) echo "$line" >> claude-user
      echo '{"type":"result","subtype":"success","is_error":false,"total_cost_usd":0,"usage":{"input_tokens":1,"output_tokens":1}}' ;;
  esac
done
"#;

/// X64: a design source's sub-folder is a folder inside its project: one that
/// is absolute, climbs out with `..`, links out or is missing is refused, and a
/// record that names one anyway never gets it granted to the sync agent.
#[tokio::test]
async fn a_design_source_never_reaches_outside_its_project() {
    use moonlet_proto::types::{Project, Workspace};
    let d = fake_claude_daemon(FAKE_CLAUDE).await;
    let repo = d.home.path().join("repo");
    let outside = d.home.path().join("outside");
    std::fs::create_dir_all(repo.join("apps/mobile")).unwrap();
    std::fs::create_dir_all(&outside).unwrap();
    std::os::unix::fs::symlink(&outside, repo.join("apps/out")).unwrap();
    std::fs::write(repo.join("apps/mobile/ui.tsx"), "export const Button = () => null;\n").unwrap();
    for args in [vec!["init", "-q", "-b", "main"], vec!["add", "-A"], vec!["-c", "user.name=t", "-c", "user.email=t@t", "commit", "-q", "-m", "init"]] {
        assert!(Command::new("git").args(&args).current_dir(&repo).output().unwrap().status.success());
    }
    let mut c = d.client().await;
    let ws: Workspace = c.request(methods::WORKSPACE_CREATE, serde_json::json!({"name": "1devstudio", "color": "clay"})).await.unwrap();
    let project: Project = c.request(methods::PROJECT_ADD, serde_json::json!({"path": repo})).await.unwrap();
    let create = |name: &str, subdir: &str| {
        serde_json::json!({"workspace": ws.id, "name": name, "sources": [{"project": project.id, "subdir": subdir}], "agent": false})
    };
    for bad in ["/etc", "../outside", "apps/../..", "apps/out", "apps/missing"] {
        let refused = c.request::<_, serde_json::Value>(methods::DESIGN_SYSTEM_CREATE, create("x", bad)).await;
        assert!(refused.as_ref().is_err_and(|e| e.to_string().starts_with("invalid_params")), "{bad}: {refused:?}");
    }
    let list: serde_json::Value = c.request(methods::DESIGN_SYSTEMS, serde_json::json!({"workspace": ws.id})).await.unwrap();
    assert_eq!(list, serde_json::json!([]));

    let created: serde_json::Value = c.request(methods::DESIGN_SYSTEM_CREATE, create("mobile", "apps/mobile")).await.unwrap();
    assert_eq!(created["slug"], "mobile");
    // A record that names a folder outside the project anyway.
    let record = d.home.path().join(".moonlet/design").join("library").join(".records/mobile.toml");
    let text = std::fs::read_to_string(&record).unwrap();
    assert!(text.contains("subdir = \"apps/mobile\""), "{text}");
    std::fs::write(&record, text.replace("subdir = \"apps/mobile\"", "subdir = \"apps/out\"")).unwrap();
    let refused = c.request::<_, serde_json::Value>(methods::DESIGN_SYSTEM_SYNC, serde_json::json!({"workspace": ws.id, "slug": "mobile"})).await;
    assert!(refused.as_ref().is_err_and(|e| e.to_string().contains("apps/out is not a folder inside")), "{refused:?}");
    let terminals: Vec<TerminalInfo> = c.request(methods::TERMINAL_LIST, ()).await.unwrap();
    assert!(!terminals.iter().any(|t| t.title == "Design · mobile"), "an agent started with a folder outside its project");
}

/// X64: a system's agent is the chat its record names, whatever name the
/// agent gives the system in `config.toml`: Sync still asks that chat, and
/// removing the system stops it.
#[tokio::test]
async fn a_renamed_design_system_keeps_its_one_agent_and_removing_it_stops_that_agent() {
    use moonlet_proto::types::{Project, Workspace};
    let d = fake_claude_daemon(FAKE_CLAUDE).await;
    let repo = d.home.path().join("repo");
    std::fs::create_dir_all(repo.join("src")).unwrap();
    std::fs::write(repo.join("src/ui.tsx"), "export const Button = () => null;\n").unwrap();
    for args in [vec!["init", "-q", "-b", "main"], vec!["add", "-A"], vec!["-c", "user.name=t", "-c", "user.email=t@t", "commit", "-q", "-m", "init"]] {
        assert!(Command::new("git").args(&args).current_dir(&repo).output().unwrap().status.success());
    }
    let mut c = d.client().await;
    let ws: Workspace = c.request(methods::WORKSPACE_CREATE, serde_json::json!({"name": "1devstudio", "color": "clay"})).await.unwrap();
    let project: Project = c.request(methods::PROJECT_ADD, serde_json::json!({"path": repo})).await.unwrap();
    let created: serde_json::Value = c
        .request(methods::DESIGN_SYSTEM_CREATE, serde_json::json!({"workspace": ws.id, "name": "storefront", "sources": [{"project": project.id}]}))
        .await
        .unwrap();
    let agent = created["agent"].as_u64().expect("an agent");
    // The agent renames the system in the file it may edit.
    let config = d.home.path().join(".moonlet/design").join("library").join("systems/storefront/config.toml");
    let text = std::fs::read_to_string(&config).unwrap();
    std::fs::write(&config, text.replace("name = \"storefront\"", "name = \"shop\"")).unwrap();
    let again: serde_json::Value =
        c.request(methods::DESIGN_SYSTEM_SYNC, serde_json::json!({"workspace": ws.id, "slug": "storefront"})).await.unwrap();
    assert_eq!(again["agent"].as_u64(), Some(agent));
    let _: bool = c.request(methods::DESIGN_SYSTEM_REMOVE, serde_json::json!({"workspace": ws.id, "slug": "storefront"})).await.unwrap();
    let terminals: Vec<TerminalInfo> = c.request(methods::TERMINAL_LIST, ()).await.unwrap();
    let running: Vec<u32> = terminals.iter().filter(|t| t.chat).map(|t| t.id).collect();
    assert_eq!(running, Vec::<u32>::new(), "the agent of the removed system ({agent}) still runs");
}

/// A fake `claude` that notes its pid in `$HOME/agent.pid` and, once its
/// input closes, takes a second to exit, as an agent writing what it keeps
/// does, in the folder it runs in.
const FAKE_CLAUDE_SLOW_TO_EXIT: &str = r#"#!/bin/sh
echo $$ > "$HOME/agent.pid"
trap '' TERM
while IFS= read -r line; do
  case "$line" in
    *'"subtype":"initialize"'*) echo '{"type":"system","subtype":"init","session_id":"s1","model":"fake"}' ;;
  esac
done
sleep 1
echo bye > last-words
"#;

/// X64: removing a design system ends its agent before its folder goes, so
/// nothing the agent writes on its way out lands in a folder being deleted.
#[tokio::test]
async fn removing_a_design_system_ends_its_agent_before_its_folder_goes() {
    use moonlet_proto::types::{Project, Workspace};
    let d = fake_claude_daemon(FAKE_CLAUDE_SLOW_TO_EXIT).await;
    let repo = d.home.path().join("repo");
    std::fs::create_dir_all(repo.join("src")).unwrap();
    std::fs::write(repo.join("src/ui.tsx"), "export const Button = () => null;\n").unwrap();
    for args in [vec!["init", "-q", "-b", "main"], vec!["add", "-A"], vec!["-c", "user.name=t", "-c", "user.email=t@t", "commit", "-q", "-m", "init"]] {
        assert!(Command::new("git").args(&args).current_dir(&repo).output().unwrap().status.success());
    }
    let mut c = d.client().await;
    let ws: Workspace = c.request(methods::WORKSPACE_CREATE, serde_json::json!({"name": "1devstudio", "color": "clay"})).await.unwrap();
    let project: Project = c.request(methods::PROJECT_ADD, serde_json::json!({"path": repo})).await.unwrap();
    let created: serde_json::Value = c
        .request(methods::DESIGN_SYSTEM_CREATE, serde_json::json!({"workspace": ws.id, "name": "storefront", "sources": [{"project": project.id}]}))
        .await
        .unwrap();
    assert!(created["agent"].as_u64().is_some(), "{created}");
    let pid_file = d.home.path().join("agent.pid");
    let mut pid = None;
    for _ in 0..200 {
        pid = std::fs::read_to_string(&pid_file).ok().and_then(|s| s.trim().parse::<i32>().ok());
        if pid.is_some() {
            break;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    let pid = nix::unistd::Pid::from_raw(pid.expect("the agent never started"));

    let _: bool = c.request(methods::DESIGN_SYSTEM_REMOVE, serde_json::json!({"workspace": ws.id, "slug": "storefront"})).await.unwrap();

    let alive = nix::sys::signal::kill(pid, None).is_ok();
    assert!(!alive, "the agent still runs once its system is removed");
    let folder = d.home.path().join(".moonlet/design/library/systems/storefront");
    assert!(!folder.exists(), "{} is still there", folder.display());
}

/// X64: a sync recorded while Sync starts the system's agent keeps both: the
/// record names the new agent and the sync's time.
#[tokio::test]
async fn a_sync_recorded_while_its_agent_starts_keeps_both() {
    use moonlet_proto::types::{Project, Workspace};
    let d = fake_claude_daemon(FAKE_CLAUDE).await;
    let repo = d.home.path().join("repo");
    std::fs::create_dir_all(repo.join("src")).unwrap();
    std::fs::write(repo.join("src/ui.tsx"), "export const Button = () => null;\n").unwrap();
    for args in [vec!["init", "-q", "-b", "main"], vec!["add", "-A"], vec!["-c", "user.name=t", "-c", "user.email=t@t", "commit", "-q", "-m", "init"]] {
        assert!(Command::new("git").args(&args).current_dir(&repo).output().unwrap().status.success());
    }
    let mut c = d.client().await;
    let ws: Workspace = c.request(methods::WORKSPACE_CREATE, serde_json::json!({"name": "1devstudio", "color": "clay"})).await.unwrap();
    let project: Project = c.request(methods::PROJECT_ADD, serde_json::json!({"path": repo})).await.unwrap();
    let _: serde_json::Value = c
        .request(
            methods::DESIGN_SYSTEM_CREATE,
            serde_json::json!({"workspace": ws.id, "name": "pricing", "sources": [{"project": project.id}], "agent": false}),
        )
        .await
        .unwrap();
    // Enough files that recording the sync takes a while.
    let assets = d.home.path().join(".moonlet/design").join("library").join("systems/pricing/assets");
    std::fs::create_dir_all(&assets).unwrap();
    let body = "x".repeat(16 * 1024);
    for i in 0..2000 {
        std::fs::write(assets.join(format!("a{i}.txt")), &body).unwrap();
    }
    let mut c2 = d.client().await;
    let system = serde_json::json!({"workspace": ws.id, "slug": "pricing"});
    let (synced, started) = tokio::join!(c.request::<_, bool>(methods::DESIGN_SYSTEM_SYNCED, system.clone()), async {
        tokio::time::sleep(Duration::from_millis(50)).await;
        c2.request::<_, serde_json::Value>(methods::DESIGN_SYSTEM_SYNC, system.clone()).await
    });
    synced.unwrap();
    let agent = started.unwrap()["agent"].as_u64().expect("an agent");
    let list: serde_json::Value = c.request(methods::DESIGN_SYSTEMS, serde_json::json!({"workspace": ws.id})).await.unwrap();
    assert_eq!(list[0]["agent"].as_u64(), Some(agent), "{list}");
    assert!(list[0]["synced_at"].is_u64(), "{list}");
}

/// X64: Changed by this sync lists what the sync changed, not a card the user
/// edited by hand before Sync started it.
#[tokio::test]
async fn a_card_edited_by_hand_before_sync_is_not_changed_by_that_sync() {
    use moonlet_proto::types::{Project, Workspace};
    let d = fake_claude_daemon(FAKE_CLAUDE).await;
    let repo = d.home.path().join("repo");
    std::fs::create_dir_all(repo.join("src")).unwrap();
    std::fs::write(repo.join("src/ui.tsx"), "export const Button = () => null;\n").unwrap();
    for args in [vec!["init", "-q", "-b", "main"], vec!["add", "-A"], vec!["-c", "user.name=t", "-c", "user.email=t@t", "commit", "-q", "-m", "init"]] {
        assert!(Command::new("git").args(&args).current_dir(&repo).output().unwrap().status.success());
    }
    let mut c = d.client().await;
    let ws: Workspace = c.request(methods::WORKSPACE_CREATE, serde_json::json!({"name": "1devstudio", "color": "clay"})).await.unwrap();
    let project: Project = c.request(methods::PROJECT_ADD, serde_json::json!({"path": repo})).await.unwrap();
    let _: serde_json::Value = c
        .request(
            methods::DESIGN_SYSTEM_CREATE,
            serde_json::json!({"workspace": ws.id, "name": "pricing", "sources": [{"project": project.id}], "agent": false}),
        )
        .await
        .unwrap();
    let dir = d.home.path().join(".moonlet/design").join("library").join("systems/pricing");
    let put = |path: &str, body: &str| {
        std::fs::create_dir_all(dir.join(path).parent().unwrap()).unwrap();
        std::fs::write(dir.join(path), format!("<!-- @dsCard group=\"Buttons\" source=\"src/ui.tsx\" -->\n{body}\n")).unwrap();
    };
    put("components/buttons/button/button.html", "<button>Run</button>");
    let system = serde_json::json!({"workspace": ws.id, "slug": "pricing"});
    let _: bool = c.request(methods::DESIGN_SYSTEM_SYNCED, system.clone()).await.unwrap();

    // Edited by hand, then synced: the agent keeps that card and adds another.
    put("components/buttons/button/button.html", "<button>Go</button>");
    let _: serde_json::Value = c.request(methods::DESIGN_SYSTEM_SYNC, system.clone()).await.unwrap();
    put("components/buttons/link/link.html", "<a>Run</a>");
    let _: bool = c.request(methods::DESIGN_SYSTEM_SYNCED, system.clone()).await.unwrap();
    let list: serde_json::Value = c.request(methods::DESIGN_SYSTEMS, serde_json::json!({"workspace": ws.id})).await.unwrap();
    assert_eq!(
        list[0]["last_sync"],
        serde_json::json!([{"path": "components/buttons/link/link.html", "change": "new", "sources": ["src/ui.tsx"]}])
    );
}

/// X64: while a design system's agent waits on a question, design.systems
/// says so, so the sidebar and the step bar can show Needs you.
#[tokio::test]
async fn a_waiting_sync_agent_shows_in_the_design_system_list() {
    use moonlet_proto::types::{Project, Workspace};
    let d = fake_claude_daemon(
        r#"#!/bin/sh
while IFS= read -r line; do
  case "$line" in
    *'"subtype":"initialize"'*) echo '{"type":"system","subtype":"init","session_id":"s1","model":"fake"}' ;;
    *'"type":"user"'*) echo '{"type":"control_request","request_id":"q1","request":{"subtype":"can_use_tool","tool_name":"AskUserQuestion","tool_use_id":"t1","input":{"questions":[{"question":"Which button set is current?","header":"Buttons","multiSelect":false,"options":[{"label":"ui.tsx","description":"the new one"},{"label":"legacy","description":"the old one"}]}]}}}' ;;
  esac
done
"#,
    )
    .await;
    let repo = d.home.path().join("repo");
    std::fs::create_dir_all(&repo).unwrap();
    for args in [vec!["init", "-q", "-b", "main"], vec!["-c", "user.name=t", "-c", "user.email=t@t", "commit", "-q", "--allow-empty", "-m", "init"]] {
        assert!(Command::new("git").args(&args).current_dir(&repo).output().unwrap().status.success());
    }
    let mut c = d.client().await;
    let ws: Workspace = c.request(methods::WORKSPACE_CREATE, serde_json::json!({"name": "1devstudio", "color": "clay"})).await.unwrap();
    let project: Project = c.request(methods::PROJECT_ADD, serde_json::json!({"path": repo})).await.unwrap();
    let created: serde_json::Value = c
        .request(methods::DESIGN_SYSTEM_CREATE, serde_json::json!({"workspace": ws.id, "name": "storefront", "sources": [{"project": project.id}]}))
        .await
        .unwrap();
    assert!(created["agent"].is_u64(), "{created}");
    let mut list = serde_json::Value::Null;
    for _ in 0..100 {
        list = c.request(methods::DESIGN_SYSTEMS, serde_json::json!({"workspace": ws.id})).await.unwrap();
        if !list[0]["needs_you"].is_null() {
            break;
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    assert_eq!(list[0]["needs_you"], serde_json::json!({"kind": "question", "text": "Which button set is current?"}));
}

/// X64: a file written in a design system reaches every client as
/// design.changed, so Design mode updates while the agent works.
#[tokio::test]
async fn a_file_written_in_a_design_system_is_announced() {
    use moonlet_proto::types::Workspace;
    let d = TestDaemon::start().await;
    let mut c = d.client().await;
    let ws: Workspace = c.request(methods::WORKSPACE_CREATE, serde_json::json!({"name": "1devstudio", "color": "clay"})).await.unwrap();
    let _: serde_json::Value = c
        .request(methods::DESIGN_SYSTEM_CREATE, serde_json::json!({"workspace": ws.id, "name": "storefront", "sources": [], "agent": false}))
        .await
        .unwrap();
    let mut listener = d.client().await;
    let card = d.home.path().join("design").join("library").join("systems/storefront/components/buttons/button/button.html");
    std::fs::create_dir_all(card.parent().unwrap()).unwrap();
    std::fs::write(&card, "<!-- @dsCard group=\"Buttons\" -->\n").unwrap();
    let data = next_change_of(&mut listener, "components/buttons/button/button.html").await;
    // A design system is the library's (X95).
    assert_eq!((data["workspace"].as_str(), data["system"].as_str()), (Some("library"), Some("storefront")));
}

/// X65: a page written in a workspace design reaches every client as
/// design.changed, naming the design, so its canvas reloads.
#[tokio::test]
async fn a_page_written_in_a_design_is_announced() {
    let d = fake_claude_daemon(FAKE_CLAUDE).await;
    let mut c = d.client().await;
    let ws = workspace_with_system(&d, &mut c).await;
    let _: serde_json::Value = c
        .request(methods::DESIGN_CREATE, serde_json::json!({"workspace": ws, "name": "Settings page", "system": "moonlet-desktop", "brief": "b"}))
        .await
        .unwrap();
    let mut listener = d.client().await;
    let page = d.home.path().join(".moonlet/design").join(&ws).join("designs/settings-page/pages/index.html");
    std::fs::write(&page, "<body data-mid=\"m1\"></body>\n").unwrap();
    let data = next_change_of(&mut listener, "pages/index.html").await;
    assert_eq!(
        (data["workspace"].as_str(), &data["system"], data["design"].as_str()),
        (Some(ws.as_str()), &serde_json::Value::Null, Some("settings-page"))
    );
}

/// A design system with two cards for the render check (X64): a button
/// with two variants, and a field whose mount is empty.
async fn render_fixture(d: &TestDaemon) -> (Client, String, PathBuf) {
    let mut c = d.client().await;
    let ws: moonlet_proto::types::Workspace = c.request(methods::WORKSPACE_CREATE, serde_json::json!({"name": "1devstudio", "color": "clay"})).await.unwrap();
    let _: serde_json::Value = c
        .request(methods::DESIGN_SYSTEM_CREATE, serde_json::json!({"workspace": ws.id, "name": "storefront", "sources": [], "agent": false}))
        .await
        .unwrap();
    let dir = d.home.path().join("design").join("library").join("systems/storefront");
    for (path, text) in [
        ("styles.css", "@import \"components.css\";\n"),
        ("components.css", ".btn { color: red; }\n"),
        (
            "components/buttons/button/button.html",
            "<!-- @dsCard group=\"Buttons\" name=\"Button\" viewport=\"320x140\" -->\n<!doctype html>\n<html><head><link rel=\"stylesheet\" href=\"../../../styles.css\"></head><body><section class=\"ds-cell\" data-snippet=\"buttons/button/primary\"><h4>primary</h4><div class=\"ds-mount\"><button class=\"btn\">Run</button></div></section><section class=\"ds-cell\" data-snippet=\"buttons/button/ghost\"><h4>ghost</h4><div class=\"ds-mount\"><button class=\"btn\">Cancel</button></div></section></body></html>\n",
        ),
        (
            "components/forms/field/field.html",
            "<!-- @dsCard group=\"Forms\" name=\"Field\" -->\n<!doctype html>\n<html><head><link rel=\"stylesheet\" href=\"../../../styles.css\"></head><body><section class=\"ds-cell\" data-snippet=\"forms/field/default\"><h4>default</h4><div class=\"ds-mount\"></div></section></body></html>\n",
        ),
    ] {
        std::fs::create_dir_all(dir.join(path).parent().unwrap()).unwrap();
        std::fs::write(dir.join(path), text).unwrap();
    }
    (c, ws.id, dir)
}

/// A stand-in for the moonlet app (X64): says it renders cards, then
/// answers each `design.render` it gets, and hands every one to `seen`. A
/// card's flags: the field's empty mount is bad; a screenshot is `png`.
async fn fake_app(d: &TestDaemon, png: Vec<u8>) -> tokio::sync::mpsc::UnboundedReceiver<serde_json::Value> {
    use base64::Engine;
    let png_base64 = base64::engine::general_purpose::STANDARD.encode(png);
    let mut app = Client::connect_app(&d.socket, d.home.path()).await.unwrap();
    let _: serde_json::Value = app.request(methods::DESIGN_RENDER_READY, serde_json::json!({})).await.unwrap();
    let (seen, rx) = tokio::sync::mpsc::unbounded_channel();
    tokio::spawn(async move {
        while let Ok(Some(f)) = app.next_frame().await {
            let Frame::Json(Message::Event { name, data }) = f else { continue };
            if name != methods::EV_DESIGN_RENDER {
                continue;
            }
            let mut done = serde_json::json!({"id": data["id"]});
            if data["want"] == "png" {
                done["png_base64"] = png_base64.clone().into();
            } else if data["path"].as_str().is_some_and(|p| p.ends_with("field.html")) {
                done["metrics"] = serde_json::json!({"flags": ["rootEmpty", "bad"], "errors": []});
            } else {
                done["metrics"] = serde_json::json!({"flags": [], "errors": []});
            }
            let _ = seen.send(data);
            let _: serde_json::Value = app.request(methods::DESIGN_RENDER_DONE, done).await.unwrap();
        }
    });
    rx
}

#[tokio::test]
async fn the_app_renders_each_card_for_the_render_check_and_its_flags_are_kept() {
    let d = TestDaemon::start().await;
    let (mut c, w, dir) = render_fixture(&d).await;
    let mut seen = fake_app(&d, Vec::new()).await;
    let out: serde_json::Value = c
        .request(methods::DESIGN_CHECK, serde_json::json!({"workspace": w, "slug": "storefront", "render": true}))
        .await
        .unwrap();
    assert_eq!(out["render"], serde_json::json!({"total": 2, "bad": 1, "thin": 0, "variants_identical": 0}));
    assert!(out["problems"].is_array(), "{out}");
    // Each card was asked of the app, by its system and its path in it.
    let mut asked = Vec::new();
    while let Ok(a) = seen.try_recv() {
        asked.push((a["slug"].clone(), a["path"].as_str().unwrap().to_string(), a["viewport"].clone(), a["want"].clone(), a["workspace"].clone()));
    }
    assert_eq!(
        asked,
        vec![
            (serde_json::json!("storefront"), "components/buttons/button/button.html".into(), serde_json::json!([320, 140]), serde_json::json!("metrics"), serde_json::json!(w)),
            (serde_json::json!("storefront"), "components/forms/field/field.html".into(), serde_json::json!([900, 700]), serde_json::json!("metrics"), serde_json::json!(w)),
        ]
    );
    let report: serde_json::Value = serde_json::from_str(&std::fs::read_to_string(dir.join(".cache/render-check.json")).unwrap()).unwrap();
    assert_eq!(
        report["cards"],
        serde_json::json!([
            {"path": "components/buttons/button/button.html", "flags": []},
            {"path": "components/forms/field/field.html", "flags": ["rootEmpty", "bad"]},
        ])
    );
    // Without `render`, the check is the plain list of problems, as before.
    let plain: serde_json::Value = c.request(methods::DESIGN_CHECK, serde_json::json!({"workspace": w, "slug": "storefront"})).await.unwrap();
    assert!(plain.is_array(), "{plain}");
}

#[tokio::test]
async fn the_app_snaps_a_card_and_the_screenshot_is_saved_in_the_system() {
    let d = TestDaemon::start().await;
    let (mut c, w, dir) = render_fixture(&d).await;
    // The PNG signature and zeros, 6 KB: over the size where a screenshot is looked at.
    let mut png = b"\x89PNG\r\n\x1a\n".to_vec();
    png.resize(6 * 1024, 0);
    let mut seen = fake_app(&d, png).await;
    let shot: serde_json::Value = c
        .request(
            methods::DESIGN_SNAP,
            serde_json::json!({"workspace": w, "slug": "storefront", "path": "components/buttons/button/button.html", "variant": "ghost"}),
        )
        .await
        .unwrap();
    let path = dir.join(".cache/screenshots/components/buttons/button/button--ghost-320x140.png");
    assert_eq!(shot, serde_json::json!({"path": path, "blank": false}));
    let png = std::fs::read(&path).unwrap();
    assert_eq!(&png[..8], b"\x89PNG\r\n\x1a\n");
    let asked = seen.recv().await.unwrap();
    assert_eq!(
        (asked["variant"].as_str(), asked["want"].as_str(), asked["viewport"].clone()),
        (Some("buttons/button/ghost"), Some("png"), serde_json::json!([320, 140]))
    );
    // A card that is not one, or a variant it does not have, is refused before the app is asked.
    for (path, variant) in [("components/buttons/button/../button/button.html", None), ("components/buttons/button/button.html", Some("danger"))] {
        let e = c
            .request::<_, serde_json::Value>(methods::DESIGN_SNAP, serde_json::json!({"workspace": w, "slug": "storefront", "path": path, "variant": variant}))
            .await;
        assert!(e.is_err(), "{path} {variant:?}");
    }
}

#[tokio::test]
async fn a_screenshot_is_blank_when_nothing_was_painted_not_when_it_is_small() {
    // Real captures at 400x160, both under 5 KB: a ghost button (4996 bytes),
    // and a card that never painted (1613 bytes).
    let ghost = include_bytes!("../../moonlet-core/src/fixtures/screenshots/ghost-400x160.png");
    let never_painted = include_bytes!("../../moonlet-core/src/fixtures/screenshots/blank-400x160.png");
    for (png, blank) in [(ghost.to_vec(), false), (never_painted.to_vec(), true)] {
        let d = TestDaemon::start().await;
        let (mut c, w, _) = render_fixture(&d).await;
        let _seen = fake_app(&d, png).await;
        let shot: serde_json::Value = c
            .request(methods::DESIGN_SNAP, serde_json::json!({"workspace": w, "slug": "storefront", "path": "components/forms/field/field.html", "viewport": [600, 400]}))
            .await
            .unwrap();
        assert_eq!(shot["blank"], blank, "{shot}");
        assert!(shot["path"].as_str().unwrap().ends_with("/.cache/screenshots/components/forms/field/field-600x400.png"), "{shot}");
    }
}

#[tokio::test]
async fn without_the_app_the_render_check_and_snap_say_to_open_moonlet() {
    let d = TestDaemon::start().await;
    let (mut c, w, dir) = render_fixture(&d).await;
    // An agent's CLI cannot stand in for the app.
    let mut cli = Client::connect(&d.socket, "moonlet-cli").await.unwrap();
    let refused = cli.request::<_, serde_json::Value>(methods::DESIGN_RENDER_READY, serde_json::json!({})).await;
    assert!(refused.is_err());
    // The check still runs, and says why it rendered nothing.
    std::fs::write(dir.join("components.css"), ".btn { color: var(--color-nope); }\n").unwrap();
    let out: serde_json::Value = c
        .request(methods::DESIGN_CHECK, serde_json::json!({"workspace": w, "slug": "storefront", "render": true}))
        .await
        .unwrap();
    assert_eq!(out["problems"][0]["kind"], "unknown_token", "{out}");
    assert_eq!((&out["render"], &out["render_error"]), (&serde_json::Value::Null, &serde_json::json!("Open moonlet to render cards")));
    assert!(dir.join("_ds_manifest.json").is_file());
    assert!(!dir.join(".cache/render-check.json").exists());
    // A snapshot cannot be had at all.
    let e = c
        .request::<_, serde_json::Value>(methods::DESIGN_SNAP, serde_json::json!({"workspace": w, "slug": "storefront", "path": "components/buttons/button/button.html"}))
        .await
        .unwrap_err();
    assert_eq!(e.to_string(), "no_app: Open moonlet to render cards");
    // An app that said it renders, then quit, renders no more.
    let mut app = Client::connect_app(&d.socket, d.home.path()).await.unwrap();
    let _: serde_json::Value = app.request(methods::DESIGN_RENDER_READY, serde_json::json!({})).await.unwrap();
    drop(app);
    let e = c
        .request::<_, serde_json::Value>(methods::DESIGN_SNAP, serde_json::json!({"workspace": w, "slug": "storefront", "path": "components/buttons/button/button.html"}))
        .await
        .unwrap_err();
    assert_eq!(e.to_string(), "no_app: Open moonlet to render cards");
}

/// The app renders one card at a time, so the daemon sends it one at a
/// time, and a card's time to render starts on its turn (X64): a snap asked
/// during a render check waits without its clock running. Here the app takes
/// 1 s a card and the daemon gives it 1.5 s.
#[tokio::test]
async fn a_render_waits_its_turn_without_its_clock_running() {
    use std::sync::Arc;
    use std::sync::atomic::{AtomicUsize, Ordering};
    let d = TestDaemon::start_with(&[("MOONLET_RENDER_TIMEOUT_MS", "1500".into())]).await;
    let (mut c, w, _) = render_fixture(&d).await;
    let mut app = Client::connect_app(&d.socket, d.home.path()).await.unwrap();
    let _: serde_json::Value = app.request(methods::DESIGN_RENDER_READY, serde_json::json!({})).await.unwrap();
    let (mut reader, mut writer) = app.into_stream().into_split();
    let (answers, mut to_send) = tokio::sync::mpsc::unbounded_channel::<serde_json::Value>();
    tokio::spawn(async move {
        let mut id = 1000;
        while let Some(done) = to_send.recv().await {
            id += 1;
            let frame = Frame::Json(Message::Request { id, method: methods::DESIGN_RENDER_DONE.into(), params: done });
            if write_frame(&mut writer, &frame).await.is_err() {
                break;
            }
        }
    });
    let (in_flight, most) = (Arc::new(AtomicUsize::new(0)), Arc::new(AtomicUsize::new(0)));
    let one_at_a_time = Arc::new(tokio::sync::Mutex::new(()));
    {
        let (in_flight, most) = (in_flight.clone(), most.clone());
        tokio::spawn(async move {
            while let Ok(Some(f)) = read_frame(&mut reader).await {
                let Frame::Json(Message::Event { name, data }) = f else { continue };
                if name != methods::EV_DESIGN_RENDER {
                    continue;
                }
                let now = in_flight.fetch_add(1, Ordering::SeqCst) + 1;
                most.fetch_max(now, Ordering::SeqCst);
                let (in_flight, answers, turn) = (in_flight.clone(), answers.clone(), one_at_a_time.clone());
                tokio::spawn(async move {
                    let _turn = turn.lock().await;
                    tokio::time::sleep(Duration::from_millis(1000)).await;
                    let mut done = serde_json::json!({"id": data["id"]});
                    if data["want"] == "png" {
                        done["png_base64"] = "iVBORw0KGgo=".into();
                    } else {
                        done["metrics"] = serde_json::json!({"flags": []});
                    }
                    in_flight.fetch_sub(1, Ordering::SeqCst);
                    let _ = answers.send(done);
                });
            }
        });
    }
    let socket = d.socket.clone();
    let ws = w.clone();
    let check = tokio::spawn(async move {
        let mut c2 = Client::connect(&socket, "test").await.unwrap();
        c2.request::<_, serde_json::Value>(methods::DESIGN_CHECK, serde_json::json!({"workspace": ws, "slug": "storefront", "render": true})).await
    });
    tokio::time::sleep(Duration::from_millis(200)).await;
    let shot = c
        .request::<_, serde_json::Value>(methods::DESIGN_SNAP, serde_json::json!({"workspace": w, "slug": "storefront", "path": "components/buttons/button/button.html"}))
        .await;
    assert!(shot.is_ok(), "{shot:?}");
    let checked = check.await.unwrap().unwrap();
    // Neither card ran out of time: both were measured.
    assert_eq!(checked["render"], serde_json::json!({"total": 2, "bad": 0, "thin": 0, "variants_identical": 0}));
    assert_eq!(most.load(Ordering::SeqCst), 1);
}

/// A design's agent that writes `pages/index.html` on each turn, "turn <n>",
/// and holds a turn whose message says `HOLD-NOW`, working, until a file
/// `release` is in its folder.
const WRITING_CLAUDE: &str = r#"#!/bin/sh
# Waits for the file $1 for at most 30 s, so a fake left behind by a killed
# test ends instead of polling forever.
wait_for() { i=0; while [ ! -f "$1" ] && [ $i -lt 600 ]; do sleep 0.05; i=$((i+1)); done; }
n=0
while IFS= read -r line; do
  case "$line" in
    *'"subtype":"initialize"'*) echo '{"type":"system","subtype":"init","session_id":"s1","model":"fake"}' ;;
    *'"type":"user"'*) case "$line" in *'HOLD-NOW'*) wait_for release; rm -f release ;; esac
      n=$((n+1)); mkdir -p pages
      printf '<body data-mid="m1"><p data-mid="m2">turn %s</p></body>\n' "$n" > pages/index.html
      echo '{"type":"result","subtype":"success","is_error":false,"total_cost_usd":0,"usage":{"input_tokens":1,"output_tokens":1}}' ;;
  esac
done
"#;

/// `design.history` once it lists `n` snapshots, within 10 s.
async fn history_of(c: &mut Client, ws: &str, n: usize) -> serde_json::Value {
    for _ in 0..100 {
        let listed: serde_json::Value = c.request(methods::DESIGN_HISTORY, serde_json::json!({"workspace": ws, "slug": "settings-page"})).await.unwrap();
        if listed.as_array().is_some_and(|a| a.len() >= n) {
            return listed;
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    panic!("no {n} snapshots");
}

/// X65: when a design's agent ends a turn that changed its pages, the
/// daemon takes a snapshot, which `design.history` lists with what the turn
/// wrote, and `design.changed` announces.
#[tokio::test]
async fn an_agent_turn_that_changed_the_design_takes_a_snapshot() {
    let d = fake_claude_daemon(WRITING_CLAUDE).await;
    let mut c = d.client().await;
    let ws = workspace_with_system(&d, &mut c).await;
    let mut listener = d.client().await;
    let created: serde_json::Value = c
        .request(methods::DESIGN_CREATE, serde_json::json!({"workspace": ws, "name": "Settings page", "system": "moonlet-desktop", "brief": "b"}))
        .await
        .unwrap();
    let listed = history_of(&mut c, &ws, 1).await;
    let first = &listed[0];
    assert_eq!(
        (&first["n"], &first["type"], &first["summary"], &first["pages"]),
        (&serde_json::json!(1), &serde_json::json!("agent_turn"), &serde_json::json!("Wrote index.html · 1 page"), &serde_json::json!(["index"]))
    );
    let dir = d.home.path().join(".moonlet/design").join(&ws).join("designs/settings-page");
    assert_eq!(std::fs::read_to_string(dir.join("history/1/pages/index.html")).unwrap(), "<body data-mid=\"m1\"><p data-mid=\"m2\">turn 1</p></body>\n");
    next_change_of(&mut listener, "history/1/snapshot.json").await;

    let _: serde_json::Value = c.request(methods::CHAT_SEND, serde_json::json!({"id": created["agent"], "text": "Again"})).await.unwrap();
    let listed = history_of(&mut c, &ws, 2).await;
    assert_eq!((&listed[0]["n"], &listed[0]["type"]), (&serde_json::json!(2), &serde_json::json!("agent_turn")));
    assert_eq!(std::fs::read_to_string(dir.join("history/2/pages/index.html")).unwrap(), "<body data-mid=\"m1\"><p data-mid=\"m2\">turn 2</p></body>\n");
}

/// X65: edits by hand, `design.write_page`'s saves, are kept in a snapshot
/// once they stop for a while (10 s; 1 s here, through the daemon's
/// `MOONLET_DESIGN_QUIET_MS`), summed up from what each save said its
/// edits did.
#[tokio::test]
async fn edits_by_hand_take_a_snapshot_once_they_stop_for_a_while() {
    let d = fake_claude_daemon_with(FAKE_CLAUDE, vec![("MOONLET_DESIGN_QUIET_MS".into(), "1000".into())]).await;
    let mut c = d.client().await;
    let ws = workspace_with_system(&d, &mut c).await;
    let created: serde_json::Value = c
        .request(methods::DESIGN_CREATE, serde_json::json!({"workspace": ws, "name": "Settings page", "system": "moonlet-desktop", "brief": "b"}))
        .await
        .unwrap();
    // Its first turn over: edits made during a turn go with the turn's snapshot.
    turn_over(&mut c, created["agent"].as_u64().unwrap()).await;
    let file = d.home.path().join(".moonlet/design").join(&ws).join("designs/settings-page/pages/index.html");
    std::fs::write(&file, "<body data-mid=\"m1\"></body>\n").unwrap();
    let mut version: serde_json::Value = c.request(methods::DESIGN_PAGE, serde_json::json!({"workspace": ws, "slug": "settings-page", "page": "index"})).await.unwrap();
    let mut save = async |html: &str, edits: &[&str]| {
        let saved: serde_json::Value = c
            .request(
                methods::DESIGN_WRITE_PAGE,
                serde_json::json!({"workspace": ws, "slug": "settings-page", "page": "index", "html": html, "base_version": version["version"], "edits": edits}),
            )
            .await
            .unwrap();
        version = saved;
    };
    save("<body data-mid=\"m1\"><p>1</p></body>\n", &["moved section m24", "restyled h2 m25"]).await;
    tokio::time::sleep(Duration::from_millis(500)).await;
    let last = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_millis() as u64;
    save("<body data-mid=\"m1\"><p>2</p></body>\n", &["restyled h2 m25", "text of m30"]).await;
    let edits = |listed: &serde_json::Value| listed.as_array().unwrap().iter().filter(|s| s["type"] == "edits_by_hand").cloned().collect::<Vec<_>>();
    // Not while the edits go on.
    let now: serde_json::Value = c.request(methods::DESIGN_HISTORY, serde_json::json!({"workspace": ws, "slug": "settings-page"})).await.unwrap();
    assert_eq!(edits(&now), Vec::<serde_json::Value>::new());
    let mut taken = Vec::new();
    for _ in 0..100 {
        let listed: serde_json::Value = c.request(methods::DESIGN_HISTORY, serde_json::json!({"workspace": ws, "slug": "settings-page"})).await.unwrap();
        taken = edits(&listed);
        if !taken.is_empty() {
            break;
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    assert_eq!(taken.len(), 1, "one snapshot for the burst");
    assert_eq!(taken[0]["summary"], "Moved section m24, restyled h2 m25, text of m30");
    assert!(taken[0]["time"].as_u64().unwrap() >= last + 1000, "taken {} after the last save at {last}", taken[0]["time"]);
    let n = taken[0]["n"].as_u64().unwrap();
    let kept = d.home.path().join(".moonlet/design").join(&ws).join(format!("designs/settings-page/history/{n}/pages/index.html"));
    assert_eq!(std::fs::read_to_string(kept).unwrap(), "<body data-mid=\"m1\"><p>2</p></body>\n");
}

/// X65: `design.snapshot.restore` makes a snapshot the design's pages, after
/// keeping what was not kept yet, and records a Restored snapshot entry;
/// an unknown snapshot is a bad parameter, and it waits for the agent:
/// refused as `busy` while it works.
#[tokio::test]
async fn a_snapshot_is_restored_over_rpc_but_never_while_the_agent_works() {
    let d = fake_claude_daemon(WRITING_CLAUDE).await;
    let mut c = d.client().await;
    let ws = workspace_with_system(&d, &mut c).await;
    let created: serde_json::Value = c
        .request(methods::DESIGN_CREATE, serde_json::json!({"workspace": ws, "name": "Settings page", "system": "moonlet-desktop", "brief": "b"}))
        .await
        .unwrap();
    history_of(&mut c, &ws, 1).await;
    let _: serde_json::Value = c.request(methods::CHAT_SEND, serde_json::json!({"id": created["agent"], "text": "Again"})).await.unwrap();
    let listed = history_of(&mut c, &ws, 2).await;
    let file = d.home.path().join(".moonlet/design").join(&ws).join("designs/settings-page/pages/index.html");
    // Changed by hand outside the editor, and not kept yet.
    std::fs::write(&file, "<p>by hand</p>\n").unwrap();
    let restore = |n: u32| serde_json::json!({"workspace": ws, "slug": "settings-page", "n": n});
    let restored: serde_json::Value = c.request(methods::DESIGN_SNAPSHOT_RESTORE, restore(1)).await.unwrap();
    assert_eq!(
        (&restored["n"], &restored["type"], &restored["from"], &restored["summary"]),
        (&serde_json::json!(4), &serde_json::json!("restored"), &serde_json::json!({"n": 1, "time": listed[1]["time"]}), &serde_json::json!(""))
    );
    assert_eq!(std::fs::read_to_string(&file).unwrap(), "<body data-mid=\"m1\"><p data-mid=\"m2\">turn 1</p></body>\n");
    let listed: serde_json::Value = c.request(methods::DESIGN_HISTORY, serde_json::json!({"workspace": ws, "slug": "settings-page"})).await.unwrap();
    let kinds: Vec<(u64, &str, &str)> = listed.as_array().unwrap().iter().map(|s| (s["n"].as_u64().unwrap(), s["type"].as_str().unwrap(), s["summary"].as_str().unwrap())).collect();
    assert_eq!(
        kinds,
        [(4, "restored", ""), (3, "edits_by_hand", "Wrote index.html · 1 page"), (2, "agent_turn", "Wrote index.html · 1 page"), (1, "agent_turn", "Wrote index.html · 1 page")]
    );
    let unknown = c.request::<_, serde_json::Value>(methods::DESIGN_SNAPSHOT_RESTORE, restore(9)).await;
    assert_eq!(unknown.unwrap_err().to_string(), "invalid_params: no snapshot 9");

    // The agent at work, held there: the first restore is refused.
    let _: serde_json::Value = c.request(methods::CHAT_SEND, serde_json::json!({"id": created["agent"], "text": "HOLD-NOW"})).await.unwrap();
    working(&mut c, created["agent"].as_u64().unwrap()).await;
    let busy = c.request::<_, serde_json::Value>(methods::DESIGN_SNAPSHOT_RESTORE, restore(2)).await;
    assert_eq!(busy.unwrap_err().to_string(), "busy: Claude is changing the design; restore once it stops");
    assert_eq!(std::fs::read_to_string(&file).unwrap(), "<body data-mid=\"m1\"><p data-mid=\"m2\">turn 1</p></body>\n");
    std::fs::write(file.parent().unwrap().parent().unwrap().join("release"), "").unwrap();
}

/// Waits until chat `id`'s agent has ended its turn, within 10 s.
async fn turn_over(c: &mut Client, id: u64) {
    for _ in 0..100 {
        let terminals: Vec<TerminalInfo> = c.request(methods::TERMINAL_LIST, ()).await.unwrap();
        if terminals.iter().any(|t| u64::from(t.id) == id && t.agent_state == moonlet_proto::types::AgentState::Done) {
            return;
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    panic!("chat {id} never ended its turn");
}

/// Waits until chat `id`'s agent works, within 10 s.
async fn working(c: &mut Client, id: u64) {
    for _ in 0..100 {
        let terminals: Vec<TerminalInfo> = c.request(methods::TERMINAL_LIST, ()).await.unwrap();
        if terminals.iter().any(|t| u64::from(t.id) == id && t.agent_state == moonlet_proto::types::AgentState::Working) {
            return;
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    panic!("chat {id} never worked");
}

/// The design `settings-page`'s page, saved by hand over the version on disk
/// with what its edits did.
async fn save_by_hand(c: &mut Client, ws: &str, html: &str, edits: &[&str]) {
    let read: serde_json::Value = c.request(methods::DESIGN_PAGE, serde_json::json!({"workspace": ws, "slug": "settings-page", "page": "index"})).await.unwrap();
    let _: serde_json::Value = c
        .request(
            methods::DESIGN_WRITE_PAGE,
            serde_json::json!({"workspace": ws, "slug": "settings-page", "page": "index", "html": html, "base_version": read["version"], "edits": edits}),
        )
        .await
        .unwrap();
}

/// X65: edits by hand not kept yet when the design's agent starts a turn
/// are kept at once as their own snapshot, so the turn's snapshot holds
/// only the agent's work.
#[tokio::test]
async fn edits_by_hand_are_kept_on_their_own_when_the_agent_starts_a_turn() {
    let d = fake_claude_daemon_with(WRITING_CLAUDE, vec![("MOONLET_DESIGN_QUIET_MS".into(), "60000".into())]).await;
    let mut c = d.client().await;
    let ws = workspace_with_system(&d, &mut c).await;
    let created: serde_json::Value = c
        .request(methods::DESIGN_CREATE, serde_json::json!({"workspace": ws, "name": "Settings page", "system": "moonlet-desktop", "brief": "b"}))
        .await
        .unwrap();
    history_of(&mut c, &ws, 1).await;
    save_by_hand(&mut c, &ws, "<p>by hand</p>\n", &["text of m2"]).await;
    let _: serde_json::Value = c.request(methods::CHAT_SEND, serde_json::json!({"id": created["agent"], "text": "HOLD-NOW"})).await.unwrap();
    let listed = history_of(&mut c, &ws, 2).await;
    assert_eq!((&listed[0]["n"], &listed[0]["type"], &listed[0]["summary"]), (&serde_json::json!(2), &serde_json::json!("edits_by_hand"), &serde_json::json!("Text of m2")));
    let dir = d.home.path().join(".moonlet/design").join(&ws).join("designs/settings-page");
    assert_eq!(std::fs::read_to_string(dir.join("history/2/pages/index.html")).unwrap(), "<p>by hand</p>\n");
    std::fs::write(dir.join("release"), "").unwrap();
    let listed = history_of(&mut c, &ws, 3).await;
    assert_eq!((&listed[0]["n"], &listed[0]["type"]), (&serde_json::json!(3), &serde_json::json!("agent_turn")));
    assert_eq!(std::fs::read_to_string(dir.join("history/3/pages/index.html")).unwrap(), "<body data-mid=\"m1\"><p data-mid=\"m2\">turn 2</p></body>\n");
}

/// X65: while the design's agent works, the wait for edits by hand to stop
/// takes no snapshot, which could hold the agent's half-written pages:
/// edits saved during the turn go with the turn's snapshot.
#[tokio::test]
async fn edits_by_hand_saved_while_the_agent_works_go_with_its_turn() {
    let d = fake_claude_daemon_with(WRITING_CLAUDE, vec![("MOONLET_DESIGN_QUIET_MS".into(), "300".into())]).await;
    let mut c = d.client().await;
    let ws = workspace_with_system(&d, &mut c).await;
    let created: serde_json::Value = c
        .request(methods::DESIGN_CREATE, serde_json::json!({"workspace": ws, "name": "Settings page", "system": "moonlet-desktop", "brief": "b"}))
        .await
        .unwrap();
    history_of(&mut c, &ws, 1).await;
    let agent = created["agent"].as_u64().unwrap();
    let _: serde_json::Value = c.request(methods::CHAT_SEND, serde_json::json!({"id": agent, "text": "HOLD-NOW"})).await.unwrap();
    working(&mut c, agent).await;
    save_by_hand(&mut c, &ws, "<p>by hand, while the agent works</p>\n", &["text of m2"]).await;
    // Well past the quiet: still only the first turn's snapshot.
    tokio::time::sleep(Duration::from_millis(1200)).await;
    let listed: serde_json::Value = c.request(methods::DESIGN_HISTORY, serde_json::json!({"workspace": ws, "slug": "settings-page"})).await.unwrap();
    assert_eq!(listed.as_array().unwrap().len(), 1, "{listed}");
    let dir = d.home.path().join(".moonlet/design").join(&ws).join("designs/settings-page");
    std::fs::write(dir.join("release"), "").unwrap();
    let listed = history_of(&mut c, &ws, 2).await;
    assert_eq!((&listed[0]["n"], &listed[0]["type"]), (&serde_json::json!(2), &serde_json::json!("agent_turn")));
    tokio::time::sleep(Duration::from_millis(800)).await;
    let listed: serde_json::Value = c.request(methods::DESIGN_HISTORY, serde_json::json!({"workspace": ws, "slug": "settings-page"})).await.unwrap();
    assert_eq!(listed.as_array().unwrap().len(), 2, "{listed}");
}

/// X65: edits by hand saved once the design's agent works go with its
/// turn even when the daemon hears late that it works: here its start
/// waits in line behind another design's turn, whose snapshot waits for a
/// `check --fix` of a long page. They are never kept on their own in the
/// middle of the turn.
#[tokio::test]
async fn edits_by_hand_saved_once_the_agent_works_go_with_its_turn_though_its_start_is_heard_late() {
    let d = fake_claude_daemon_with(WRITING_CLAUDE, vec![("MOONLET_DESIGN_QUIET_MS".into(), "60000".into())]).await;
    let mut c = d.client().await;
    let mut checker = d.client().await;
    let ws = workspace_with_system(&d, &mut c).await;
    let create = |name: &str| serde_json::json!({"workspace": ws, "name": name, "system": "moonlet-desktop", "brief": "b"});
    let created: serde_json::Value = c.request(methods::DESIGN_CREATE, create("Settings page")).await.unwrap();
    let other: serde_json::Value = c.request(methods::DESIGN_CREATE, create("Other page")).await.unwrap();
    let (agent, other_agent) = (created["agent"].as_u64().unwrap(), other["agent"].as_u64().unwrap());
    history_of(&mut c, &ws, 1).await;
    turn_over(&mut c, agent).await;
    turn_over(&mut c, other_agent).await;
    let designs = d.home.path().join(".moonlet/design").join(&ws).join("designs");
    // The other design's agent holds its turn; a check numbers a long page
    // of that design, holding its pages, when the turn ends.
    let _: serde_json::Value = c.request(methods::CHAT_SEND, serde_json::json!({"id": other_agent, "text": "HOLD-NOW"})).await.unwrap();
    working(&mut c, other_agent).await;
    std::fs::write(designs.join("other-page/pages/long.html"), format!("<body>{}</body>\n", "<p>row</p>".repeat(60_000))).unwrap();
    let fix = serde_json::json!({"design": {"workspace": ws, "slug": "other-page"}, "fix": true});
    let check = tokio::spawn(async move { checker.request::<_, serde_json::Value>(methods::DESIGN_CHECK, fix).await.unwrap() });
    tokio::time::sleep(Duration::from_millis(500)).await;
    std::fs::write(designs.join("other-page/release"), "").unwrap();
    turn_over(&mut c, other_agent).await;
    // This design's agent starts working, heard only after that snapshot.
    let _: serde_json::Value = c.request(methods::CHAT_SEND, serde_json::json!({"id": agent, "text": "HOLD-NOW"})).await.unwrap();
    working(&mut c, agent).await;
    save_by_hand(&mut c, &ws, "<p>by hand, while the agent works</p>\n", &["text of m2"]).await;
    assert!(!check.is_finished(), "the check still holds the other design's pages");
    assert!(check.await.unwrap().is_array());
    std::fs::write(designs.join("settings-page/release"), "").unwrap();
    let listed = history_of(&mut c, &ws, 2).await;
    let kinds: Vec<(u64, &str)> = listed.as_array().unwrap().iter().map(|s| (s["n"].as_u64().unwrap(), s["type"].as_str().unwrap())).collect();
    assert_eq!(kinds, [(2, "agent_turn"), (1, "agent_turn")], "{listed}");
}

/// A design's agent like [`WRITING_CLAUDE`] that reads a message sent
/// during its turn, `QUEUED`, only once a `go` file is in its folder, says
/// it started it, which starts the next turn with no `chat.send`, and holds
/// that turn until `release`.
const QUEUEING_CLAUDE: &str = r#"#!/bin/sh
# Waits for the file $1 for at most 30 s, so a fake left behind by a killed
# test ends instead of polling forever.
wait_for() { i=0; while [ ! -f "$1" ] && [ $i -lt 600 ]; do sleep 0.05; i=$((i+1)); done; }
n=0
while IFS= read -r line; do
  case "$line" in
    *'"subtype":"initialize"'*) echo '{"type":"system","subtype":"init","session_id":"s1","model":"fake"}' ;;
    *'"type":"user"'*) case "$line" in
        *'QUEUED'*) wait_for go; rm -f go
          uuid=${line#*'"uuid":"'}; uuid=${uuid%%'"'*}
          echo "{\"type\":\"command_lifecycle\",\"command_uuid\":\"$uuid\",\"state\":\"started\",\"session_id\":\"s1\"}"
          wait_for release; rm -f release ;;
        *'HOLD-NOW'*) wait_for release; rm -f release ;;
      esac
      n=$((n+1)); mkdir -p pages
      printf '<body data-mid="m1"><p data-mid="m2">turn %s</p></body>\n' "$n" > pages/index.html
      echo '{"type":"result","subtype":"success","is_error":false,"total_cost_usd":0,"usage":{"input_tokens":1,"output_tokens":1}}' ;;
  esac
done
"#;

/// X65: when the daemon hears a design's agent start only after edits by
/// hand saved before it worked and others saved once it works, the edits
/// from before still get their own Edits by hand snapshot as it starts;
/// only those saved during the turn go with it. That snapshot holds the
/// pages as they are when the start is heard, the later save's too, and is
/// labelled with the edits from before only. Here the turn starts from a
/// message queued during the last one, with no `chat.send` to keep the
/// edits first, and its start is held in line (`MOONLET_DESIGN_TURNS_HELD`)
/// until both are saved.
#[tokio::test]
async fn edits_by_hand_saved_before_a_start_heard_late_keep_their_own_snapshot() {
    let held = tempfile::tempdir().unwrap();
    let hold = held.path().join("hold");
    let env = vec![("MOONLET_DESIGN_QUIET_MS".into(), "60000".into()), ("MOONLET_DESIGN_TURNS_HELD".into(), hold.display().to_string())];
    let d = fake_claude_daemon_with(QUEUEING_CLAUDE, env).await;
    let mut c = d.client().await;
    let ws = workspace_with_system(&d, &mut c).await;
    let created: serde_json::Value = c
        .request(methods::DESIGN_CREATE, serde_json::json!({"workspace": ws, "name": "Settings page", "system": "moonlet-desktop", "brief": "b"}))
        .await
        .unwrap();
    let agent = created["agent"].as_u64().unwrap();
    history_of(&mut c, &ws, 1).await;
    turn_over(&mut c, agent).await;
    let dir = d.home.path().join(".moonlet/design").join(&ws).join("designs/settings-page");
    // The agent holds a turn, and a message is queued during it.
    let _: serde_json::Value = c.request(methods::CHAT_SEND, serde_json::json!({"id": agent, "text": "HOLD-NOW"})).await.unwrap();
    working(&mut c, agent).await;
    let _: serde_json::Value = c.request(methods::CHAT_SEND, serde_json::json!({"id": agent, "text": "QUEUED"})).await.unwrap();
    std::fs::write(dir.join("release"), "").unwrap();
    turn_over(&mut c, agent).await;
    history_of(&mut c, &ws, 2).await;
    // Saved before the agent works; then the queued message starts its
    // turn, whose start waits in line, and a save during it.
    std::fs::write(&hold, "").unwrap();
    save_by_hand(&mut c, &ws, "<p>by hand, before the agent works</p>\n", &["text of m2"]).await;
    std::fs::write(dir.join("go"), "").unwrap();
    working(&mut c, agent).await;
    save_by_hand(&mut c, &ws, "<p>by hand, while the agent works</p>\n", &["style of m1"]).await;
    let listed: serde_json::Value = c.request(methods::DESIGN_HISTORY, serde_json::json!({"workspace": ws, "slug": "settings-page"})).await.unwrap();
    assert_eq!(listed.as_array().unwrap().len(), 2, "nothing kept while the start waits: {listed}");
    // The start is heard: what it keeps is kept before the turn ends.
    std::fs::remove_file(&hold).unwrap();
    let listed = history_of(&mut c, &ws, 3).await;
    assert_eq!((&listed[0]["n"], &listed[0]["type"], &listed[0]["summary"]), (&serde_json::json!(3), &serde_json::json!("edits_by_hand"), &serde_json::json!("Text of m2")), "{listed}");
    assert_eq!(std::fs::read_to_string(dir.join("history/3/pages/index.html")).unwrap(), "<p>by hand, while the agent works</p>\n");
    std::fs::write(dir.join("release"), "").unwrap();
    let listed = history_of(&mut c, &ws, 4).await;
    let kinds: Vec<(u64, &str)> = listed.as_array().unwrap().iter().map(|s| (s["n"].as_u64().unwrap(), s["type"].as_str().unwrap())).collect();
    assert_eq!(kinds, [(4, "agent_turn"), (3, "edits_by_hand"), (2, "agent_turn"), (1, "agent_turn")], "{listed}");
}

/// X65: edits by hand kept before a restore are listed in the order they
/// were saved, one saved during the agent's turn before one saved after
/// it, though the turn's end waits in line (`MOONLET_DESIGN_TURNS_HELD`).
#[tokio::test]
async fn edits_by_hand_kept_before_a_restore_are_listed_in_the_order_they_were_saved() {
    let held = tempfile::tempdir().unwrap();
    let hold = held.path().join("hold");
    let env = vec![("MOONLET_DESIGN_QUIET_MS".into(), "60000".into()), ("MOONLET_DESIGN_TURNS_HELD".into(), hold.display().to_string())];
    let d = fake_claude_daemon_with(WRITING_CLAUDE, env).await;
    let mut c = d.client().await;
    let ws = workspace_with_system(&d, &mut c).await;
    let created: serde_json::Value = c
        .request(methods::DESIGN_CREATE, serde_json::json!({"workspace": ws, "name": "Settings page", "system": "moonlet-desktop", "brief": "b"}))
        .await
        .unwrap();
    let agent = created["agent"].as_u64().unwrap();
    history_of(&mut c, &ws, 1).await;
    turn_over(&mut c, agent).await;
    let dir = d.home.path().join(".moonlet/design").join(&ws).join("designs/settings-page");
    let _: serde_json::Value = c.request(methods::CHAT_SEND, serde_json::json!({"id": agent, "text": "HOLD-NOW"})).await.unwrap();
    working(&mut c, agent).await;
    // The turn's end waits in line from here.
    std::fs::write(&hold, "").unwrap();
    save_by_hand(&mut c, &ws, "<p>by hand, while the agent works</p>\n", &["text of m2"]).await;
    std::fs::write(dir.join("release"), "").unwrap();
    turn_over(&mut c, agent).await;
    save_by_hand(&mut c, &ws, "<p>by hand, after the turn</p>\n", &["style of m1"]).await;
    let _: serde_json::Value = c.request(methods::DESIGN_SNAPSHOT_RESTORE, serde_json::json!({"workspace": ws, "slug": "settings-page", "n": 1})).await.unwrap();
    std::fs::remove_file(&hold).unwrap();
    let listed = history_of(&mut c, &ws, 3).await;
    let kept = listed.as_array().unwrap().iter().find(|s| s["type"] == "edits_by_hand").unwrap_or_else(|| panic!("{listed}"));
    assert_eq!(kept["summary"], "Text of m2, style of m1", "{listed}");
}

/// X65: a restore that fails, of a snapshot the design does not have,
/// leaves the edits by hand not kept yet waiting: they are kept once they
/// stop, as without the restore.
#[tokio::test]
async fn a_failed_restore_leaves_the_edits_by_hand_waiting_to_be_kept() {
    let d = fake_claude_daemon_with(WRITING_CLAUDE, vec![("MOONLET_DESIGN_QUIET_MS".into(), "1000".into())]).await;
    let mut c = d.client().await;
    let ws = workspace_with_system(&d, &mut c).await;
    let created: serde_json::Value = c
        .request(methods::DESIGN_CREATE, serde_json::json!({"workspace": ws, "name": "Settings page", "system": "moonlet-desktop", "brief": "b"}))
        .await
        .unwrap();
    history_of(&mut c, &ws, 1).await;
    turn_over(&mut c, created["agent"].as_u64().unwrap()).await;
    save_by_hand(&mut c, &ws, "<p>by hand</p>\n", &["text of m2"]).await;
    let failed = c.request::<_, serde_json::Value>(methods::DESIGN_SNAPSHOT_RESTORE, serde_json::json!({"workspace": ws, "slug": "settings-page", "n": 9})).await;
    assert_eq!(failed.unwrap_err().to_string(), "invalid_params: no snapshot 9");
    let listed = history_of(&mut c, &ws, 2).await;
    assert_eq!((&listed[0]["n"], &listed[0]["type"], &listed[0]["summary"]), (&serde_json::json!(2), &serde_json::json!("edits_by_hand"), &serde_json::json!("Text of m2")));
    let dir = d.home.path().join(".moonlet/design").join(&ws).join("designs/settings-page");
    assert_eq!(std::fs::read_to_string(dir.join("history/2/pages/index.html")).unwrap(), "<p>by hand</p>\n");
}

/// X65: the wait for edits by hand to stop takes its snapshot under the
/// lock of the design's pages, as a save does: one that ends during a save
/// (here `design.check --fix` adding data-mids to a long page) waits for
/// it, and keeps what it wrote.
#[tokio::test]
async fn a_snapshot_of_edits_by_hand_waits_for_a_save_in_progress() {
    let d = fake_claude_daemon_with(WRITING_CLAUDE, vec![("MOONLET_DESIGN_QUIET_MS".into(), "500".into())]).await;
    let mut c = d.client().await;
    let mut checker = d.client().await;
    let ws = workspace_with_system(&d, &mut c).await;
    let created: serde_json::Value = c
        .request(methods::DESIGN_CREATE, serde_json::json!({"workspace": ws, "name": "Settings page", "system": "moonlet-desktop", "brief": "b"}))
        .await
        .unwrap();
    history_of(&mut c, &ws, 1).await;
    turn_over(&mut c, created["agent"].as_u64().unwrap()).await;
    let dir = d.home.path().join(".moonlet/design").join(&ws).join("designs/settings-page");
    // A long page with no data-mids, which the check, started at once
    // after the save, numbers and writes after the wait has ended.
    let long = format!("<body>{}</body>\n", "<p>row</p>".repeat(80_000));
    std::fs::write(dir.join("pages/long.html"), &long).unwrap();
    save_by_hand(&mut c, &ws, "<p>by hand</p>\n", &["text of m2"]).await;
    let fixed: serde_json::Value = checker.request(methods::DESIGN_CHECK, serde_json::json!({"design": {"workspace": ws, "slug": "settings-page"}, "fix": true})).await.unwrap();
    assert!(fixed.is_array(), "{fixed}");
    let now = std::fs::read_to_string(dir.join("pages/long.html")).unwrap();
    assert!(now.contains("data-mid"), "the check numbered the page");
    let listed = history_of(&mut c, &ws, 2).await;
    assert_eq!((&listed[0]["n"], &listed[0]["type"], &listed[0]["summary"]), (&serde_json::json!(2), &serde_json::json!("edits_by_hand"), &serde_json::json!("Text of m2")));
    let kept = std::fs::read_to_string(dir.join("history/2/pages/long.html")).unwrap();
    assert!(kept == now, "snapshot 2 has the page as the check left it, not {} bytes with {} data-mids", kept.len(), kept.matches("data-mid").count());
}

/// A design's agent that writes `pages/index.html`, "turn <n>", the moment
/// each message reaches it, with the shell's own commands only.
const QUICK_CLAUDE: &str = r#"#!/bin/sh
n=0
mkdir -p pages
while IFS= read -r line; do
  case "$line" in
    *'"subtype":"initialize"'*) echo '{"type":"system","subtype":"init","session_id":"s1","model":"fake"}' ;;
    *'"type":"user"'*) n=$((n+1)); printf '<p data-mid="m2">turn %s</p>\n' "$n" > pages/index.html
      echo '{"type":"result","subtype":"success","is_error":false,"total_cost_usd":0,"usage":{"input_tokens":1,"output_tokens":1}}' ;;
  esac
done
"#;

/// X65: edits by hand not kept yet are kept before a message reaches the
/// design's agent, so their snapshot never holds what the agent writes,
/// even one that writes the moment the message reaches it, and its turn's
/// snapshot holds only its own work.
#[tokio::test]
async fn edits_by_hand_are_kept_before_the_message_reaches_the_agent() {
    let d = fake_claude_daemon_with(QUICK_CLAUDE, vec![("MOONLET_DESIGN_QUIET_MS".into(), "60000".into())]).await;
    let mut c = d.client().await;
    let ws = workspace_with_system(&d, &mut c).await;
    let created: serde_json::Value = c
        .request(methods::DESIGN_CREATE, serde_json::json!({"workspace": ws, "name": "Settings page", "system": "moonlet-desktop", "brief": "b"}))
        .await
        .unwrap();
    let agent = created["agent"].as_u64().unwrap();
    history_of(&mut c, &ws, 1).await;
    let dir = d.home.path().join(".moonlet/design").join(&ws).join("designs/settings-page");
    for k in 1..=10u64 {
        turn_over(&mut c, agent).await;
        save_by_hand(&mut c, &ws, &format!("<p>by hand {k}</p>\n"), &[&format!("text of m{k}")]).await;
        let _: serde_json::Value = c.request(methods::CHAT_SEND, serde_json::json!({"id": agent, "text": "Again"})).await.unwrap();
        let (hand, turn) = (2 * k, 2 * k + 1);
        let listed = history_of(&mut c, &ws, turn as usize).await;
        let kinds: Vec<(u64, &str)> = listed.as_array().unwrap()[..2].iter().map(|s| (s["n"].as_u64().unwrap(), s["type"].as_str().unwrap())).collect();
        assert_eq!(kinds, [(turn, "agent_turn"), (hand, "edits_by_hand")], "turn {k}");
        assert_eq!(std::fs::read_to_string(dir.join(format!("history/{hand}/pages/index.html"))).unwrap(), format!("<p>by hand {k}</p>\n"), "turn {k}");
        assert_eq!(std::fs::read_to_string(dir.join(format!("history/{turn}/pages/index.html"))).unwrap(), format!("<p data-mid=\"m2\">turn {}</p>\n", k + 1), "turn {k}");
    }
}

/// A design's agent that, told `ASK-ME`, writes half of `pages/other.html`
/// and asks to run a command, and ends its turn on any other message.
const ASKING_CLAUDE: &str = r#"#!/bin/sh
mkdir -p pages
while IFS= read -r line; do
  case "$line" in
    *'"subtype":"initialize"'*) echo '{"type":"system","subtype":"init","session_id":"s1","model":"fake"}' ;;
    *'ASK-ME'*) printf '<p data-mid="m3">half</p>\n' > pages/other.html
      echo '{"type":"assistant","message":{"id":"m1","content":[{"type":"tool_use","id":"t1","name":"Bash","input":{"command":"ls"}}]}}'
      echo '{"type":"control_request","request_id":"b1","request":{"subtype":"can_use_tool","tool_name":"Bash","tool_use_id":"t1","input":{"command":"ls"}}}' ;;
    *'"type":"user"'*) printf '<p data-mid="m3">whole</p>\n' > pages/other.html
      echo '{"type":"result","subtype":"success","is_error":false,"total_cost_usd":0,"usage":{"input_tokens":1,"output_tokens":1}}' ;;
  esac
done
"#;

/// X65: a message sent while the design's agent asks the user is within
/// its turn: the edits by hand not kept yet then go with the turn's
/// snapshot, never on their own with its half-written pages. Edits saved
/// while it asks are within the turn too, also when the daemon hears it
/// start only after them: here its start is held in line
/// (`MOONLET_DESIGN_TURNS_HELD`) until the turn ends.
#[tokio::test]
async fn edits_by_hand_go_with_the_turn_when_a_message_comes_while_the_agent_asks() {
    let held = tempfile::tempdir().unwrap();
    let hold = held.path().join("hold");
    let env = vec![("MOONLET_DESIGN_QUIET_MS".into(), "60000".into()), ("MOONLET_DESIGN_TURNS_HELD".into(), hold.display().to_string())];
    let d = fake_claude_daemon_with(ASKING_CLAUDE, env).await;
    let mut c = d.client().await;
    let ws = workspace_with_system(&d, &mut c).await;
    let created: serde_json::Value = c
        .request(methods::DESIGN_CREATE, serde_json::json!({"workspace": ws, "name": "Settings page", "system": "moonlet-desktop", "brief": "b"}))
        .await
        .unwrap();
    let agent = created["agent"].as_u64().unwrap();
    history_of(&mut c, &ws, 1).await;
    turn_over(&mut c, agent).await;
    let dir = d.home.path().join(".moonlet/design").join(&ws).join("designs/settings-page");
    std::fs::write(dir.join("pages/index.html"), "<p data-mid=\"m2\">first</p>\n").unwrap();
    std::fs::write(&hold, "").unwrap();
    let _: serde_json::Value = c.request(methods::CHAT_SEND, serde_json::json!({"id": agent, "text": "ASK-ME"})).await.unwrap();
    let mut asks = false;
    for _ in 0..100 {
        let terminals: Vec<TerminalInfo> = c.request(methods::TERMINAL_LIST, ()).await.unwrap();
        if terminals.iter().any(|t| u64::from(t.id) == agent && t.agent_state == moonlet_proto::types::AgentState::Blocked) {
            asks = true;
            break;
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    assert!(asks, "the agent never asked");
    save_by_hand(&mut c, &ws, "<p>by hand</p>\n", &["text of m2"]).await;
    let _: serde_json::Value = c.request(methods::CHAT_SEND, serde_json::json!({"id": agent, "text": "Go on"})).await.unwrap();
    turn_over(&mut c, agent).await;
    // Its start and its end are heard now, in that order: snapshot 2 is
    // what the start keeps, if anything, else the end's.
    std::fs::remove_file(&hold).unwrap();
    let listed = history_of(&mut c, &ws, 2).await;
    let kinds: Vec<(u64, &str)> = listed.as_array().unwrap().iter().map(|s| (s["n"].as_u64().unwrap(), s["type"].as_str().unwrap())).collect();
    assert_eq!(kinds, [(2, "agent_turn"), (1, "agent_turn")]);
    assert_eq!(std::fs::read_to_string(dir.join("history/2/pages/index.html")).unwrap(), "<p>by hand</p>\n");
    assert_eq!(std::fs::read_to_string(dir.join("history/2/pages/other.html")).unwrap(), "<p data-mid=\"m3\">whole</p>\n");
}

/// X65: while the design's agent asks the user it is within its turn: the
/// wait for edits by hand saved meanwhile to stop takes nothing, however
/// long it asks, and a restore is refused; the edits go with the turn's
/// snapshot once it ends.
#[tokio::test]
async fn edits_by_hand_saved_while_the_agent_asks_wait_for_its_turn_however_long_it_asks() {
    let d = fake_claude_daemon_with(ASKING_CLAUDE, vec![("MOONLET_DESIGN_QUIET_MS".into(), "300".into())]).await;
    let mut c = d.client().await;
    let ws = workspace_with_system(&d, &mut c).await;
    let created: serde_json::Value = c
        .request(methods::DESIGN_CREATE, serde_json::json!({"workspace": ws, "name": "Settings page", "system": "moonlet-desktop", "brief": "b"}))
        .await
        .unwrap();
    let agent = created["agent"].as_u64().unwrap();
    history_of(&mut c, &ws, 1).await;
    turn_over(&mut c, agent).await;
    let dir = d.home.path().join(".moonlet/design").join(&ws).join("designs/settings-page");
    std::fs::write(dir.join("pages/index.html"), "<p data-mid=\"m2\">first</p>\n").unwrap();
    let _: serde_json::Value = c.request(methods::CHAT_SEND, serde_json::json!({"id": agent, "text": "ASK-ME"})).await.unwrap();
    let mut asks = false;
    for _ in 0..100 {
        let terminals: Vec<TerminalInfo> = c.request(methods::TERMINAL_LIST, ()).await.unwrap();
        if terminals.iter().any(|t| u64::from(t.id) == agent && t.agent_state == moonlet_proto::types::AgentState::Blocked) {
            asks = true;
            break;
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    assert!(asks, "the agent never asked");
    save_by_hand(&mut c, &ws, "<p>by hand, while the agent asks</p>\n", &["text of m2"]).await;
    let refused = c.request::<_, serde_json::Value>(methods::DESIGN_SNAPSHOT_RESTORE, serde_json::json!({"workspace": ws, "slug": "settings-page", "n": 1})).await;
    assert_eq!(refused.map_err(|e| e.to_string()).err().as_deref(), Some("busy: Claude is changing the design; restore once it stops"));
    // Well past the quiet, the agent still asking: still only the first turn's snapshot.
    tokio::time::sleep(Duration::from_millis(1200)).await;
    let listed: serde_json::Value = c.request(methods::DESIGN_HISTORY, serde_json::json!({"workspace": ws, "slug": "settings-page"})).await.unwrap();
    assert_eq!(listed.as_array().unwrap().len(), 1, "{listed}");
    let _: serde_json::Value = c.request(methods::CHAT_SEND, serde_json::json!({"id": agent, "text": "Go on"})).await.unwrap();
    let listed = history_of(&mut c, &ws, 2).await;
    let kinds: Vec<(u64, &str)> = listed.as_array().unwrap().iter().map(|s| (s["n"].as_u64().unwrap(), s["type"].as_str().unwrap())).collect();
    assert_eq!(kinds, [(2, "agent_turn"), (1, "agent_turn")], "{listed}");
    assert_eq!(std::fs::read_to_string(dir.join("history/2/pages/index.html")).unwrap(), "<p>by hand, while the agent asks</p>\n");
}

/// A design's agent that, told `ASK-ME`, writes half of `pages/other.html`
/// and asks the user a question, which waits through a daemon restart, and
/// ends its turn on any other message.
const QUESTION_CLAUDE: &str = r#"#!/bin/sh
mkdir -p pages
while IFS= read -r line; do
  case "$line" in
    *'"subtype":"initialize"'*) echo '{"type":"system","subtype":"init","session_id":"s1","model":"fake"}' ;;
    *'ASK-ME'*) printf '<p data-mid="m3">half</p>\n' > pages/other.html
      echo '{"type":"assistant","message":{"id":"m1","content":[{"type":"tool_use","id":"t1","name":"AskUserQuestion","input":{"questions":[{"question":"Which layout?","header":"Layout","multiSelect":false,"options":[{"label":"rows","description":"a list"},{"label":"cards","description":"a grid"}]}]}}]}}'
      echo '{"type":"control_request","request_id":"q1","request":{"subtype":"can_use_tool","tool_name":"AskUserQuestion","tool_use_id":"t1","input":{"questions":[{"question":"Which layout?","header":"Layout","multiSelect":false,"options":[{"label":"rows","description":"a list"},{"label":"cards","description":"a grid"}]}]}}}' ;;
    *'"type":"user"'*) echo '{"type":"result","subtype":"success","is_error":false,"total_cost_usd":0,"usage":{"input_tokens":1,"output_tokens":1}}' ;;
  esac
done
"#;

/// Waits until chat `id`'s agent asks the user, within 10 s.
async fn asking(c: &mut Client, id: u64) {
    for _ in 0..100 {
        let terminals: Vec<TerminalInfo> = c.request(methods::TERMINAL_LIST, ()).await.unwrap();
        if terminals.iter().any(|t| u64::from(t.id) == id && t.agent_state == moonlet_proto::types::AgentState::Blocked) {
            return;
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    panic!("chat {id} never asked");
}

/// X6: a question the app was shown is still asked after the daemon is
/// killed at once: the chat was saved before the app heard of it.
#[tokio::test]
async fn a_question_the_app_was_shown_is_still_asked_after_the_daemon_is_killed() {
    let mut d = fake_claude_daemon_with(QUESTION_CLAUDE, vec![("MOONLET_TEST_CHAT_ASKED_PAUSE_MS".into(), "3000".into())]).await;
    let mut c = d.client().await;
    let ws = workspace_with_system(&d, &mut c).await;
    let created: serde_json::Value = c
        .request(methods::DESIGN_CREATE, serde_json::json!({"workspace": ws, "name": "Settings page", "system": "moonlet-desktop", "brief": "b"}))
        .await
        .unwrap();
    let agent = created["agent"].as_u64().unwrap();
    turn_over(&mut c, agent).await;
    let _: serde_json::Value = c.request(methods::CHAT_SEND, serde_json::json!({"id": agent, "text": "ASK-ME"})).await.unwrap();
    asking(&mut c, agent).await;
    drop(c);
    // Killed while it pauses after telling the app.
    d.restart().await;
    let mut c = d.client().await;
    asking(&mut c, agent).await;
}

/// X65: a design's agent still asking the user when the daemon restarts is
/// within its turn after it: an edit by hand saved meanwhile waits for the
/// turn, and Stop, which ends the turn, takes its Agent turn snapshot with
/// the edit.
#[tokio::test]
async fn a_turn_still_asking_after_a_restart_takes_its_snapshot_when_stopped() {
    let mut d = fake_claude_daemon_with(QUESTION_CLAUDE, vec![("MOONLET_DESIGN_QUIET_MS".into(), "300".into())]).await;
    let mut c = d.client().await;
    let ws = workspace_with_system(&d, &mut c).await;
    let created: serde_json::Value = c
        .request(methods::DESIGN_CREATE, serde_json::json!({"workspace": ws, "name": "Settings page", "system": "moonlet-desktop", "brief": "b"}))
        .await
        .unwrap();
    let agent = created["agent"].as_u64().unwrap();
    turn_over(&mut c, agent).await;
    let dir = d.home.path().join(".moonlet/design").join(&ws).join("designs/settings-page");
    std::fs::write(dir.join("pages/index.html"), "<p data-mid=\"m2\">first</p>\n").unwrap();
    let _: serde_json::Value = c.request(methods::CHAT_SEND, serde_json::json!({"id": agent, "text": "ASK-ME"})).await.unwrap();
    asking(&mut c, agent).await;
    drop(c);
    d.restart().await;
    let mut c = d.client().await;
    asking(&mut c, agent).await;
    let before: serde_json::Value = c.request(methods::DESIGN_HISTORY, serde_json::json!({"workspace": ws, "slug": "settings-page"})).await.unwrap();
    let n = before.as_array().unwrap().len();
    save_by_hand(&mut c, &ws, "<p>by hand, while it asks</p>\n", &["text of m2"]).await;
    let _: serde_json::Value = c.request(methods::CHAT_INTERRUPT, serde_json::json!({"id": agent})).await.unwrap();
    let listed = history_of(&mut c, &ws, n + 1).await;
    assert_eq!((&listed[0]["type"], &listed[0]["n"]), (&serde_json::json!("agent_turn"), &serde_json::json!(n + 1)), "{listed}");
    let kept = dir.join(format!("history/{}/pages/index.html", n + 1));
    assert_eq!(std::fs::read_to_string(kept).unwrap(), "<p>by hand, while it asks</p>\n");
}

/// A design's agent that writes `pages/index.html`, "turn <n>", on each
/// message, then ends the turn: a message saying `STOP-ME` waits for the
/// chat's Stop (an interrupt), and one saying `FAIL-NOW` fails.
const STOPPED_CLAUDE: &str = r#"#!/bin/sh
n=0
mkdir -p pages
while IFS= read -r line; do
  case "$line" in
    *'"subtype":"initialize"'*) echo '{"type":"system","subtype":"init","session_id":"s1","model":"fake"}' ;;
    *'"subtype":"interrupt"'*) echo '{"type":"result","subtype":"error_during_execution","is_error":true,"usage":{}}' ;;
    *'"type":"user"'*) n=$((n+1)); printf '<p data-mid="m2">turn %s</p>\n' "$n" > pages/index.html
      case "$line" in
        *'STOP-ME'*) ;;
        *'FAIL-NOW'*) echo '{"type":"result","subtype":"error_during_execution","is_error":true,"usage":{}}' ;;
        *) echo '{"type":"result","subtype":"success","is_error":false,"total_cost_usd":0,"usage":{"input_tokens":1,"output_tokens":1}}' ;;
      esac ;;
  esac
done
"#;

/// X65: a turn of the design's agent ends also when it is stopped (the
/// chat's Stop leaves it idle) or fails (error): either takes the turn's
/// snapshot, labelled Agent turn, as one it ends itself does.
#[tokio::test]
async fn an_agent_turn_stopped_or_failed_takes_its_snapshot_too() {
    let d = fake_claude_daemon(STOPPED_CLAUDE).await;
    let mut c = d.client().await;
    let ws = workspace_with_system(&d, &mut c).await;
    let created: serde_json::Value = c
        .request(methods::DESIGN_CREATE, serde_json::json!({"workspace": ws, "name": "Settings page", "system": "moonlet-desktop", "brief": "b"}))
        .await
        .unwrap();
    let agent = created["agent"].as_u64().unwrap();
    history_of(&mut c, &ws, 1).await;
    turn_over(&mut c, agent).await;
    let dir = d.home.path().join(".moonlet/design").join(&ws).join("designs/settings-page");
    let kept = |n: u64| std::fs::read_to_string(dir.join(format!("history/{n}/pages/index.html"))).unwrap();

    let _: serde_json::Value = c.request(methods::CHAT_SEND, serde_json::json!({"id": agent, "text": "STOP-ME"})).await.unwrap();
    working(&mut c, agent).await;
    let _: serde_json::Value = c.request(methods::CHAT_INTERRUPT, serde_json::json!({"id": agent})).await.unwrap();
    let listed = history_of(&mut c, &ws, 2).await;
    assert_eq!((&listed[0]["n"], &listed[0]["type"]), (&serde_json::json!(2), &serde_json::json!("agent_turn")));
    assert_eq!(kept(2), "<p data-mid=\"m2\">turn 2</p>\n");

    let _: serde_json::Value = c.request(methods::CHAT_SEND, serde_json::json!({"id": agent, "text": "FAIL-NOW"})).await.unwrap();
    let listed = history_of(&mut c, &ws, 3).await;
    assert_eq!((&listed[0]["n"], &listed[0]["type"]), (&serde_json::json!(3), &serde_json::json!("agent_turn")));
    assert_eq!(kept(3), "<p data-mid=\"m2\">turn 3</p>\n");
}

/// X65: a design removed while its edits by hand wait for quiet stays
/// removed: its snapshot is never taken, and nothing of its folder comes
/// back.
#[tokio::test]
async fn a_design_removed_while_its_edits_by_hand_wait_for_quiet_does_not_come_back() {
    let d = fake_claude_daemon_with(FAKE_CLAUDE, vec![("MOONLET_DESIGN_QUIET_MS".into(), "500".into())]).await;
    let mut c = d.client().await;
    let ws = workspace_with_system(&d, &mut c).await;
    let created: serde_json::Value = c
        .request(methods::DESIGN_CREATE, serde_json::json!({"workspace": ws, "name": "Settings page", "system": "moonlet-desktop", "brief": "b"}))
        .await
        .unwrap();
    turn_over(&mut c, created["agent"].as_u64().unwrap()).await;
    let dir = d.home.path().join(".moonlet/design").join(&ws).join("designs/settings-page");
    std::fs::write(dir.join("pages/index.html"), "<p>first</p>\n").unwrap();
    save_by_hand(&mut c, &ws, "<p>by hand</p>\n", &["text of m2"]).await;
    let _: bool = c.request(methods::DESIGN_REMOVE, serde_json::json!({"workspace": ws, "slug": "settings-page"})).await.unwrap();
    tokio::time::sleep(Duration::from_millis(1500)).await;
    assert!(!dir.exists(), "{:?}", std::fs::read_dir(&dir).map(|r| r.flatten().map(|e| e.file_name()).collect::<Vec<_>>()));
    let listed: serde_json::Value = c.request(methods::DESIGN_LIST, serde_json::json!({"workspace": ws})).await.unwrap();
    assert_eq!(listed, serde_json::json!([]));
}

/// A workspace with the design system `moonlet-desktop`, its styles synced,
/// and the project `repo` in one of its sections, whose base branch has
/// `files` committed; then a session of it without an agent.
async fn workspace_with_session(d: &HomeDaemon, c: &mut Client, files: &[(&str, &str)]) -> (String, moonlet_proto::types::Project, moonlet_proto::types::Session) {
    use moonlet_proto::types::{Project, Section, Session};
    let ws = workspace_with_system(d, c).await;
    let system = d.home.path().join(".moonlet/design").join("library").join("systems/moonlet-desktop");
    for (path, text) in [
        ("styles.css", "@import \"tokens/colors.css\";\n"),
        ("tokens/colors.css", ":root { --color-accent: #3b82f6; }\n"),
        ("components/buttons/button/button.html", "<!-- @dsCard group=\"Buttons\" -->\n<button class=\"btn\">Run</button>\n"),
        ("_ds_sync.json", "{\"cards\":{}}\n"),
    ] {
        std::fs::create_dir_all(system.join(path).parent().unwrap()).unwrap();
        std::fs::write(system.join(path), text).unwrap();
    }
    let repo = d.home.path().join("repo");
    std::fs::create_dir_all(&repo).unwrap();
    std::fs::write(repo.join("README.md"), "# shop\n").unwrap();
    for (path, text) in files {
        std::fs::create_dir_all(repo.join(path).parent().unwrap()).unwrap();
        std::fs::write(repo.join(path), text).unwrap();
    }
    for args in [vec!["init", "-q", "-b", "main"], vec!["add", "-A"], vec!["-c", "user.name=t", "-c", "user.email=t@t", "commit", "-q", "-m", "init"]] {
        assert!(Command::new("git").args(&args).current_dir(&repo).output().unwrap().status.success(), "git {args:?}");
    }
    let sec: Section = c.request(methods::SECTION_CREATE, serde_json::json!({"workspace_id": ws, "name": "Shop"})).await.unwrap();
    let project: Project = c.request(methods::SECTION_ADD_PROJECT, serde_json::json!({"id": sec.id, "path": repo})).await.unwrap();
    let session: Session = c
        .request(methods::SESSION_CREATE, serde_json::json!({"project_id": project.id, "name": "Settings", "agent": "none", "workspace_id": ws}))
        .await
        .unwrap();
    (ws, project, session)
}

/// X104: **Move to workspace** from the app makes a session design a
/// workspace design of its session's workspace and takes it out of the
/// worktree; `design.list` then gives it as a workspace design and no
/// longer as the session's. An agent (the CLI) is refused, and so is a
/// design the session does not have.
#[tokio::test]
async fn a_session_design_moved_to_the_workspace_is_listed_there_and_no_longer_in_the_session() {
    let d = fake_claude_daemon(FAKE_CLAUDE).await;
    let mut c = d.client().await;
    let (ws, project, _) = workspace_with_session(&d, &mut c, &[]).await;
    let session: moonlet_proto::types::Session = c
        .request(methods::SESSION_CREATE, serde_json::json!({"project_id": project.id, "name": "Settings page", "agent": "claude", "workspace_id": ws}))
        .await
        .unwrap();
    let worktree = std::path::PathBuf::from(&session.path);
    let _: serde_json::Value = c
        .request(
            methods::DESIGN_CREATE,
            serde_json::json!({"workspace": ws, "session": session.id, "name": "Settings page", "system": "moonlet-desktop", "brief": "From the agreed requirements"}),
        )
        .await
        .unwrap();
    std::fs::write(worktree.join("docs/design/settings-page/pages/index.html"), "<body data-mid=\"m1\">Git</body>\n").unwrap();
    let at = serde_json::json!({"session": session.id, "slug": "settings-page"});

    let mut cli = Client::connect(&d.socket, "moonlet-cli").await.unwrap();
    let refused = cli.request::<_, serde_json::Value>(methods::DESIGN_ADOPT, at.clone()).await;
    assert!(refused.as_ref().is_err_and(|e| e.to_string().starts_with("forbidden")), "{refused:?}");

    let mut app = d.app().await;
    let missing = app.request::<_, String>(methods::DESIGN_ADOPT, serde_json::json!({"session": session.id, "slug": "nothing"})).await;
    assert!(missing.is_err(), "{missing:?}");
    let gone = app.request::<_, String>(methods::DESIGN_ADOPT, serde_json::json!({"session": "nosession", "slug": "settings-page"})).await;
    assert!(gone.as_ref().is_err_and(|e| e.to_string().starts_with("invalid_params")), "{gone:?}");
    let moved: String = app.request(methods::DESIGN_ADOPT, at).await.unwrap();
    assert_eq!(moved, "settings-page");
    assert!(!worktree.join("docs/design/settings-page").exists());
    assert_eq!(
        std::fs::read_to_string(d.home.path().join(format!(".moonlet/design/{ws}/designs/settings-page/pages/index.html"))).unwrap(),
        "<body data-mid=\"m1\">Git</body>\n"
    );
    let list: serde_json::Value = app.request(methods::DESIGN_LIST, serde_json::json!({"workspace": ws})).await.unwrap();
    let listed: Vec<(String, String)> =
        list.as_array().unwrap().iter().map(|d| (d["slug"].as_str().unwrap().to_string(), d["kind"].as_str().unwrap().to_string())).collect();
    assert_eq!(listed, [("settings-page".to_string(), "workspace".to_string())]);
    // Its own agent starts, told its pages are written already.
    assert!(list[0]["agent"].is_u64(), "{list}");
    let user = until_contains(
        {
            let p = d.home.path().join(format!(".moonlet/design/{ws}/designs/settings-page/claude-user"));
            move || std::fs::read_to_string(&p).unwrap_or_default()
        },
        "moved here from a session",
    )
    .await;
    // Logged as the JSON line it was sent as, its quotes escaped.
    assert!(user.contains(r#"as the design \"Settings page\": its pages are written already"#) && user.contains("Its brief was: From the agreed requirements"), "{user}");
}

/// X104: a session design is not moved while its session's agent is in a
/// turn, at work or asking the user: the agent writes its pages straight in
/// the folder the move would delete.
#[tokio::test]
async fn a_session_design_is_not_moved_while_its_sessions_agent_is_in_a_turn() {
    let d = fake_claude_daemon(ASKING_CLAUDE).await;
    let mut c = d.client().await;
    let (ws, project, _) = workspace_with_session(&d, &mut c, &[]).await;
    let session: moonlet_proto::types::Session = c
        .request(methods::SESSION_CREATE, serde_json::json!({"project_id": project.id, "name": "Settings page", "agent": "claude", "workspace_id": ws}))
        .await
        .unwrap();
    let agent = u64::from(session.terminals[0]);
    let _: serde_json::Value = c
        .request(methods::DESIGN_CREATE, serde_json::json!({"workspace": ws, "session": session.id, "name": "Settings page", "system": "moonlet-desktop", "brief": "b"}))
        .await
        .unwrap();
    let _: serde_json::Value = c.request(methods::CHAT_SEND, serde_json::json!({"id": agent, "text": "ASK-ME"})).await.unwrap();
    let mut asks = false;
    for _ in 0..100 {
        let terminals: Vec<TerminalInfo> = c.request(methods::TERMINAL_LIST, ()).await.unwrap();
        if terminals.iter().any(|t| u64::from(t.id) == agent && t.agent_state == moonlet_proto::types::AgentState::Blocked) {
            asks = true;
            break;
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    assert!(asks, "the session's agent never asked");

    let mut app = d.app().await;
    let refused = app.request::<_, String>(methods::DESIGN_ADOPT, serde_json::json!({"session": session.id, "slug": "settings-page"})).await;
    assert_eq!(refused.map_err(|e| e.to_string()).err().as_deref(), Some("busy: Claude is changing the design; move it once it stops"));
    assert!(std::path::Path::new(&session.path).join("docs/design/settings-page/design.toml").is_file());
}

/// X104: a move that is refused (its design system is gone) leaves the
/// session design's edits by hand waiting as they were: they are still
/// kept as their own snapshot once the edits stop.
#[tokio::test]
async fn edits_by_hand_wait_on_after_a_refused_move() {
    let d = fake_claude_daemon_with(FAKE_CLAUDE, vec![("MOONLET_DESIGN_QUIET_MS".into(), "1500".into())]).await;
    let mut c = d.client().await;
    let (ws, project, _) = workspace_with_session(&d, &mut c, &[]).await;
    let session: moonlet_proto::types::Session = c
        .request(methods::SESSION_CREATE, serde_json::json!({"project_id": project.id, "name": "Settings page", "agent": "claude", "workspace_id": ws}))
        .await
        .unwrap();
    let _: serde_json::Value = c
        .request(methods::DESIGN_CREATE, serde_json::json!({"workspace": ws, "session": session.id, "name": "Settings page", "system": "moonlet-desktop", "brief": "b"}))
        .await
        .unwrap();
    let at = serde_json::json!({"session": session.id, "slug": "settings-page"});
    let mut app = d.app().await;
    let _: bool = app.request(methods::DESIGN_SYSTEM_REMOVE, serde_json::json!({"workspace": ws, "slug": "moonlet-desktop"})).await.unwrap();
    std::fs::write(std::path::Path::new(&session.path).join("docs/design/settings-page/pages/index.html"), "<body data-mid=\"m1\"></body>\n").unwrap();
    let mut page = at.clone();
    page["page"] = serde_json::json!("index");
    let read: serde_json::Value = app.request(methods::DESIGN_PAGE, page.clone()).await.unwrap();
    page["html"] = serde_json::json!("<body data-mid=\"m1\">by hand</body>\n");
    page["base_version"] = read["version"].clone();
    page["edits"] = serde_json::json!(["Text of m1"]);
    let _: serde_json::Value = app.request(methods::DESIGN_WRITE_PAGE, page).await.unwrap();

    let refused = app.request::<_, String>(methods::DESIGN_ADOPT, at.clone()).await;
    assert!(refused.is_err(), "{refused:?}");
    let mut kinds = Vec::new();
    for _ in 0..60 {
        let listed: serde_json::Value = app.request(methods::DESIGN_HISTORY, at.clone()).await.unwrap();
        kinds = listed.as_array().unwrap().iter().map(|s| (s["type"].as_str().unwrap_or_default().to_string(), s["summary"].as_str().unwrap_or_default().to_string())).collect();
        if !kinds.is_empty() {
            break;
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    assert_eq!(kinds, [("edits_by_hand".to_string(), "Text of m1".to_string())]);
}

/// X65 entry 12: `design.create` with a session makes a session design in
/// that session's worktree, under `docs/design/`, and starts no agent of its
/// own; the design RPCs reach it by `{session, slug}`, its comments in the
/// worktree's `.moonlet/design/`, and `design.list` gives it as a session
/// design of its session and project.
#[tokio::test]
async fn a_session_design_is_made_in_its_worktree_and_reached_by_its_session_and_slug() {
    let d = fake_claude_daemon(FAKE_CLAUDE).await;
    let mut c = d.client().await;
    let (ws, project, _) = workspace_with_session(&d, &mut c, &[]).await;
    let session: moonlet_proto::types::Session = c
        .request(methods::SESSION_CREATE, serde_json::json!({"project_id": project.id, "name": "Settings page", "agent": "claude", "workspace_id": ws}))
        .await
        .unwrap();
    let agent = session.terminals[0];
    let worktree = std::path::PathBuf::from(&session.path);
    let created: serde_json::Value = c
        .request(
            methods::DESIGN_CREATE,
            serde_json::json!({"workspace": ws, "session": session.id, "name": "Settings page", "system": "moonlet-desktop", "brief": "From the agreed requirements"}),
        )
        .await
        .unwrap();
    let dir = worktree.join("docs/design/settings-page");
    assert_eq!(
        (&created["slug"], &created["kind"], &created["session"], &created["project"], &created["path"], &created["agent"], &created["agent_error"]),
        (
            &serde_json::json!("settings-page"),
            &serde_json::json!("session"),
            &serde_json::json!(session.id),
            &serde_json::json!(project.id),
            &serde_json::json!(dir),
            &serde_json::json!(agent),
            &serde_json::Value::Null
        )
    );
    assert_eq!(std::fs::read_to_string(dir.join("system/styles.css")).unwrap(), "@import \"tokens/colors.css\";\n");
    assert_eq!(std::fs::read_to_string(worktree.join(".moonlet/design/.gitignore")).unwrap(), "*\n");
    // The session's agent writes it: no agent of its own.
    let terminals: Vec<TerminalInfo> = c.request(methods::TERMINAL_LIST, ()).await.unwrap();
    let chats: Vec<u32> = terminals.iter().filter(|t| t.chat).map(|t| t.id).collect();
    assert_eq!(chats, [agent], "{terminals:?}");

    let at = |more: serde_json::Value| {
        let mut v = serde_json::json!({"session": session.id, "slug": "settings-page"});
        v.as_object_mut().unwrap().extend(more.as_object().unwrap().clone());
        v
    };
    std::fs::write(dir.join("pages/index.html"), "<body data-mid=\"m1\"></body>\n").unwrap();
    let read: serde_json::Value = c.request(methods::DESIGN_PAGE, at(serde_json::json!({"page": "index"}))).await.unwrap();
    assert_eq!(read["html"], "<body data-mid=\"m1\"></body>\n");
    let page = "<body data-mid=\"m1\"><h1 data-mid=\"m2\">Settings</h1></body>\n";
    let _: serde_json::Value = c
        .request(methods::DESIGN_WRITE_PAGE, at(serde_json::json!({"page": "index", "html": page, "base_version": read["version"]})))
        .await
        .unwrap();
    assert_eq!(std::fs::read_to_string(dir.join("pages/index.html")).unwrap(), page);
    let _: serde_json::Value = c
        .request(
            methods::DESIGN_COMMENT_PUT,
            at(serde_json::json!({"new": {"page": "index", "mid": "m2", "tag": "h1", "text": "Settings", "comment": "Smaller"}})),
        )
        .await
        .unwrap();
    let pins: serde_json::Value = c.request(methods::DESIGN_COMMENTS, at(serde_json::json!({}))).await.unwrap();
    assert_eq!((&pins[0]["n"], &pins[0]["comment"]), (&serde_json::json!(1), &serde_json::json!("Smaller")));
    let kept = std::fs::read_to_string(worktree.join(".moonlet/design/settings-page/comments.json")).unwrap();
    assert!(kept.contains("\"comment\": \"Smaller\""), "{kept}");
    let history: serde_json::Value = c.request(methods::DESIGN_HISTORY, at(serde_json::json!({}))).await.unwrap();
    assert_eq!(history, serde_json::json!([]));
    let _: bool = c.request(methods::DESIGN_VIEWPORT, at(serde_json::json!({"viewport": "390x844"}))).await.unwrap();

    let list: serde_json::Value = c.request(methods::DESIGN_LIST, serde_json::json!({"workspace": ws})).await.unwrap();
    let found = list.as_array().unwrap().iter().find(|d| d["kind"] == "session").expect("the session design");
    assert_eq!(
        (&found["slug"], &found["session"], &found["project"], &found["viewport"], &found["open_comments"], &found["agent"]),
        (&serde_json::json!("settings-page"), &serde_json::json!(session.id), &serde_json::json!(project.id), &serde_json::json!("390x844"), &serde_json::json!(1), &serde_json::json!(agent))
    );
    // A session of no workspace's, or of another, makes nothing.
    let unknown = c
        .request::<_, serde_json::Value>(
            methods::DESIGN_CREATE,
            serde_json::json!({"workspace": ws, "session": "nope", "name": "x", "system": "moonlet-desktop", "brief": "b"}),
        )
        .await;
    assert_eq!(unknown.unwrap_err().to_string(), "invalid_params: no session \"nope\"");
    let missing = c.request::<_, serde_json::Value>(methods::DESIGN_PAGE, serde_json::json!({"session": session.id, "slug": "nope", "page": "index"})).await;
    assert!(missing.is_err());
}

/// `.moonlet/config.toml` of a project that keeps its session designs in
/// moonlet (X101).
const KEEP_IN_MOONLET: (&str, &str) = (".moonlet/config.toml", "[design]\nstore = \"moonlet\"\n");

/// The directories a chat's agent may work in, as `chat.state` gives them.
async fn add_dirs(c: &mut Client, chat: u32) -> Vec<String> {
    let state: serde_json::Value = c.request(methods::CHAT_STATE, serde_json::json!({"id": chat})).await.unwrap();
    state["add_dirs"].as_array().map(|a| a.iter().filter_map(|d| d.as_str().map(String::from)).collect()).unwrap_or_default()
}

/// X101: in a project that keeps its session designs in moonlet, a
/// session's agent may work in the session's own folder under
/// `~/.moonlet/design/.sessions/`; a session design is made there, with its
/// comments and system copy beside it (`side`), nothing in the worktree, and
/// every design RPC reaches it by `{session, slug}`.
#[tokio::test]
async fn a_session_in_a_project_keeping_designs_in_moonlet_makes_them_outside_its_worktree() {
    let d = fake_claude_daemon(FAKE_CLAUDE).await;
    let mut c = d.client().await;
    let (ws, project, _) = workspace_with_session(&d, &mut c, &[KEEP_IN_MOONLET]).await;
    let session: moonlet_proto::types::Session = c
        .request(methods::SESSION_CREATE, serde_json::json!({"project_id": project.id, "name": "Settings page", "agent": "claude", "workspace_id": ws}))
        .await
        .unwrap();
    let mine = d.home.path().join(".moonlet/design/.sessions").join(&session.id);
    assert_eq!(add_dirs(&mut c, session.terminals[0]).await, [mine.display().to_string()]);
    let created: serde_json::Value = c
        .request(
            methods::DESIGN_CREATE,
            serde_json::json!({"workspace": ws, "session": session.id, "name": "Settings page", "system": "moonlet-desktop", "brief": "b"}),
        )
        .await
        .unwrap();
    let dir = mine.join("designs/settings-page");
    assert_eq!(
        (&created["kind"], &created["session"], &created["path"], &created["side"]),
        (
            &serde_json::json!("session"),
            &serde_json::json!(session.id),
            &serde_json::json!(dir),
            &serde_json::json!(mine.join(".moonlet/design/settings-page"))
        )
    );
    assert_eq!(std::fs::read_to_string(mine.join(".moonlet/design/settings-page/system/_ds_sync.json")).unwrap(), "{\"cards\":{}}\n");
    let worktree = std::path::PathBuf::from(&session.path);
    assert!(!worktree.join("docs/design").exists() && !worktree.join(".moonlet/design").exists());

    let at = |more: serde_json::Value| {
        let mut v = serde_json::json!({"session": session.id, "slug": "settings-page"});
        v.as_object_mut().unwrap().extend(more.as_object().unwrap().clone());
        v
    };
    std::fs::write(dir.join("pages/index.html"), "<body data-mid=\"m1\">kept in moonlet</body>\n").unwrap();
    let read: serde_json::Value = c.request(methods::DESIGN_PAGE, at(serde_json::json!({"page": "index"}))).await.unwrap();
    assert_eq!(read["html"], "<body data-mid=\"m1\">kept in moonlet</body>\n");
    let file: serde_json::Value = c
        .request(methods::DESIGN_FILE, serde_json::json!({"session": session.id, "path": "settings-page/pages/index.html"}))
        .await
        .unwrap();
    assert_eq!(file["content"], "PGJvZHkgZGF0YS1taWQ9Im0xIj5rZXB0IGluIG1vb25sZXQ8L2JvZHk+Cg==");
    let list: serde_json::Value = c.request(methods::DESIGN_LIST, serde_json::json!({"workspace": ws})).await.unwrap();
    let found = list.as_array().unwrap().iter().find(|d| d["kind"] == "session").expect("the session design");
    assert_eq!((&found["slug"], &found["path"]), (&serde_json::json!("settings-page"), &serde_json::json!(dir)));
}

/// X101: a session whose agent started before its project kept its session
/// designs in moonlet was not given its folder, so making a design there is
/// refused, and the folder is given to its agent from its next message.
#[tokio::test]
async fn a_session_started_before_its_project_kept_designs_in_moonlet_gets_its_folder_from_the_next_message() {
    let d = fake_claude_daemon(FAKE_CLAUDE).await;
    let mut c = d.client().await;
    let (ws, project, _) = workspace_with_session(&d, &mut c, &[]).await;
    let session: moonlet_proto::types::Session = c
        .request(methods::SESSION_CREATE, serde_json::json!({"project_id": project.id, "name": "Settings page", "agent": "claude", "workspace_id": ws}))
        .await
        .unwrap();
    assert_eq!(add_dirs(&mut c, session.terminals[0]).await, Vec::<String>::new());
    let repo = d.home.path().join("repo");
    std::fs::create_dir_all(repo.join(".moonlet")).unwrap();
    std::fs::write(repo.join(KEEP_IN_MOONLET.0), KEEP_IN_MOONLET.1).unwrap();
    let refused = c
        .request::<_, serde_json::Value>(
            methods::DESIGN_CREATE,
            serde_json::json!({"workspace": ws, "session": session.id, "name": "Settings page", "system": "moonlet-desktop", "brief": "b"}),
        )
        .await;
    let mine = d.home.path().join(".moonlet/design/.sessions").join(&session.id);
    assert_eq!(
        refused.unwrap_err().to_string(),
        format!("invalid_params: The agent can write designs in {} from its next message. Send a message, then make the design again.", mine.display())
    );
    assert!(mine.is_dir());
    assert_eq!(add_dirs(&mut c, session.terminals[0]).await, [mine.display().to_string()]);
    let worktree = std::path::PathBuf::from(&session.path);
    assert!(!worktree.join("docs/design").exists());
    // From then on it is made there.
    let created: serde_json::Value = c
        .request(
            methods::DESIGN_CREATE,
            serde_json::json!({"workspace": ws, "session": session.id, "name": "Settings page", "system": "moonlet-desktop", "brief": "b"}),
        )
        .await
        .unwrap();
    assert_eq!(created["path"], serde_json::json!(mine.join("designs/settings-page")));
}

/// X101: Build it in a project that keeps its session designs in moonlet
/// copies the design into the new session's own folder, never its worktree.
#[tokio::test]
async fn building_a_design_in_a_project_keeping_designs_in_moonlet_copies_it_outside_the_worktree() {
    use moonlet_proto::types::Session;
    let d = fake_claude_daemon(FAKE_CLAUDE).await;
    let mut c = d.client().await;
    let (ws, project, _) = workspace_with_session(&d, &mut c, &[KEEP_IN_MOONLET]).await;
    let _: serde_json::Value = c
        .request(methods::DESIGN_CREATE, serde_json::json!({"workspace": ws, "name": "Settings page", "system": "moonlet-desktop", "brief": "A left nav"}))
        .await
        .unwrap();
    let design = d.home.path().join(".moonlet/design").join(&ws).join("designs/settings-page");
    std::fs::write(
        design.join("pages/index.html"),
        "<link rel=\"stylesheet\" href=\"../../../systems/moonlet-desktop/styles.css\">\n<body data-mid=\"m1\">index</body>\n",
    )
    .unwrap();
    let session: Session = c
        .request(
            methods::SESSION_CREATE,
            serde_json::json!({
                "project_id": project.id, "name": "Implement settings page", "workspace_id": ws, "agent": "claude",
                "design": {"workspace": ws, "slug": "settings-page", "pages": ["index"]}
            }),
        )
        .await
        .unwrap();
    let mine = d.home.path().join(".moonlet/design/.sessions").join(&session.id);
    assert_eq!(
        std::fs::read_to_string(mine.join("designs/settings-page/pages/index.html")).unwrap(),
        "<link rel=\"stylesheet\" href=\"../system/styles.css\">\n<body data-mid=\"m1\">index</body>\n"
    );
    assert!(!std::path::Path::new(&session.path).join("docs/design").exists());
    assert_eq!(add_dirs(&mut c, session.terminals[0]).await, [mine.display().to_string()]);
}

/// X101: archiving a session turns the designs it kept in moonlet into
/// workspace designs of its workspace, and its own folder goes.
#[tokio::test]
async fn archiving_a_session_turns_its_designs_kept_in_moonlet_into_workspace_designs() {
    let d = fake_claude_daemon(FAKE_CLAUDE).await;
    let mut c = d.client().await;
    let (ws, project, _) = workspace_with_session(&d, &mut c, &[KEEP_IN_MOONLET]).await;
    let session: moonlet_proto::types::Session = c
        .request(methods::SESSION_CREATE, serde_json::json!({"project_id": project.id, "name": "Settings page", "agent": "claude", "workspace_id": ws}))
        .await
        .unwrap();
    let _: serde_json::Value = c
        .request(
            methods::DESIGN_CREATE,
            serde_json::json!({"workspace": ws, "session": session.id, "name": "Settings page", "system": "moonlet-desktop", "brief": "b"}),
        )
        .await
        .unwrap();
    let mine = d.home.path().join(".moonlet/design/.sessions").join(&session.id);
    std::fs::write(
        mine.join("designs/settings-page/pages/index.html"),
        "<link rel=\"stylesheet\" href=\"../system/styles.css\">\n<body data-mid=\"m1\">kept</body>\n",
    )
    .unwrap();
    // A worktree design of the same slug is left in its branch: the one kept
    // in moonlet is the session's (X114).
    let shadow = std::path::Path::new(&session.path).join("docs/design/settings-page");
    std::fs::create_dir_all(shadow.join("pages")).unwrap();
    std::fs::write(shadow.join("design.toml"), "name = \"Settings page\"\nsystem = \"moonlet-desktop\"\n").unwrap();
    std::fs::write(shadow.join("pages/index.html"), "<body data-mid=\"m1\">old</body>\n").unwrap();
    let _: serde_json::Value = c
        .request(methods::SESSION_ARCHIVE, serde_json::json!({"id": session.id, "remove_worktree": true, "delete_branch": false, "delete_remote": false}))
        .await
        .unwrap();
    assert!(!mine.exists());
    let list: serde_json::Value = c.request(methods::DESIGN_LIST, serde_json::json!({"workspace": ws})).await.unwrap();
    let found = list.as_array().unwrap().iter().find(|d| d["slug"] == "settings-page").expect("the design, now the workspace's");
    assert_eq!(list.as_array().unwrap().iter().filter(|d| d["name"] == "Settings page").count(), 1, "{list}");
    assert_eq!((&found["kind"], &found["session"]), (&serde_json::json!("workspace"), &serde_json::Value::Null));
    assert_eq!(
        std::fs::read_to_string(d.home.path().join(".moonlet/design").join(&ws).join("designs/settings-page/pages/index.html")).unwrap(),
        "<link rel=\"stylesheet\" href=\"../../../systems/moonlet-desktop/styles.css\">\n<body data-mid=\"m1\">kept</body>\n"
    );
}

/// A session design as merged: what `docs/design/settings-page/` holds on a
/// project's base branch.
const MERGED_DESIGN: [(&str, &str); 5] = [
    ("docs/design/settings-page/design.toml", "name = \"Settings page\"\nsystem = \"moonlet-desktop\"\nbrief = \"A left nav\"\nviewport = \"390x844\"\n\n[pages.git-a]\nlabel = \"cards\"\n"),
    ("docs/design/settings-page/pages/index.html", "<link rel=\"stylesheet\" href=\"../system/styles.css\">\n<body data-mid=\"m1\">rows</body>\n"),
    ("docs/design/settings-page/pages/git-a.html", "<link rel=\"stylesheet\" href=\"../system/styles.css\">\n<body data-mid=\"m1\">cards</body>\n"),
    ("docs/design/settings-page/assets/logo.svg", "<svg></svg>\n"),
    ("docs/design/settings-page/system/styles.css", "@import \"tokens/colors.css\";\n"),
];

/// X65 entry 12c: the Designs index frames a project design's first page
/// from its base branch, with no checkout: `design.file {project, path}`
/// gives the file's bytes from git's objects, by its path in the project's
/// design folder, and nothing outside its designs.
#[tokio::test]
async fn a_project_designs_file_is_read_from_its_base_branch_for_the_designs_index() {
    use base64::Engine;
    let d = fake_claude_daemon(FAKE_CLAUDE).await;
    let mut c = d.client().await;
    let (ws, project, _) = workspace_with_session(&d, &mut c, &MERGED_DESIGN).await;
    std::fs::remove_dir_all(d.home.path().join("repo/docs")).unwrap();
    let found: serde_json::Value = c
        .request(methods::DESIGN_FILE, serde_json::json!({"project": project.id, "path": "settings-page/pages/index.html"}))
        .await
        .unwrap();
    assert_eq!(found["content_type"], "text/html; charset=utf-8");
    let bytes = base64::engine::general_purpose::STANDARD.decode(found["content"].as_str().unwrap()).unwrap();
    assert_eq!(String::from_utf8(bytes).unwrap(), "<link rel=\"stylesheet\" href=\"../system/styles.css\">\n<body data-mid=\"m1\">rows</body>\n");
    for (call, refusal) in [
        (serde_json::json!({"project": project.id, "path": "settings-page/../../README.md"}), "invalid_params: settings-page/../../README.md is no file of a project design on main".to_string()),
        (serde_json::json!({"project": project.id, "path": "settings-page/pages/nope.html"}), "invalid_params: settings-page/pages/nope.html is no file of a project design on main".to_string()),
        (serde_json::json!({"project": "nope", "path": "settings-page/pages/index.html"}), "invalid_params: no project \"nope\"".to_string()),
        (serde_json::json!({"project": project.id, "workspace": ws, "path": "settings-page/pages/index.html"}), "invalid_params: name a design file by its project alone".to_string()),
    ] {
        let refused = c.request::<_, serde_json::Value>(methods::DESIGN_FILE, call.clone()).await;
        assert_eq!(refused.map_err(|e| e.to_string()), Err(refusal), "{call}");
    }
}

/// X65 entry 12: a session design merged into a project's base branch is
/// listed as a project design, read from git without checking anything
/// out, and `design.copy` starts a new workspace design from it: its pages
/// linking the live design system, its assets and labels, its agent told
/// it is a copy.
#[tokio::test]
async fn a_project_design_on_the_base_branch_is_listed_and_copied_into_a_new_workspace_design() {
    let d = fake_claude_daemon(FAKE_CLAUDE).await;
    let mut c = d.client().await;
    let (ws, project, _) = workspace_with_session(&d, &mut c, &MERGED_DESIGN).await;
    // Not checked out: the base branch's files only, whatever the folder has.
    std::fs::remove_dir_all(d.home.path().join("repo/docs")).unwrap();
    let list: serde_json::Value = c.request(methods::DESIGN_LIST, serde_json::json!({"workspace": ws})).await.unwrap();
    let found = list.as_array().unwrap().iter().find(|d| d["kind"] == "project").expect("the project design");
    assert_eq!(
        (&found["slug"], &found["name"], &found["project"], &found["path"], &found["system"], &found["pages"]),
        (
            &serde_json::json!("settings-page"),
            &serde_json::json!("Settings page"),
            &serde_json::json!(project.id),
            &serde_json::json!("docs/design/settings-page"),
            &serde_json::json!("moonlet-desktop"),
            &serde_json::json!([{"name": "index", "label": null}, {"name": "git-a", "label": "cards"}])
        )
    );

    let copied: serde_json::Value = c
        .request(
            methods::DESIGN_COPY,
            serde_json::json!({"workspace": ws, "from": {"project": project.id, "path": "docs/design/settings-page"}, "name": "Settings page v2"}),
        )
        .await
        .unwrap();
    assert_eq!(
        (&copied["slug"], &copied["kind"], &copied["agent_error"]),
        (&serde_json::json!("settings-page-v2"), &serde_json::json!("workspace"), &serde_json::Value::Null)
    );
    let dir = d.home.path().join(".moonlet/design").join(&ws).join("designs/settings-page-v2");
    assert_eq!(
        std::fs::read_to_string(dir.join("pages/index.html")).unwrap(),
        "<link rel=\"stylesheet\" href=\"../../../systems/moonlet-desktop/styles.css\">\n<body data-mid=\"m1\">rows</body>\n"
    );
    assert_eq!(std::fs::read_to_string(dir.join("assets/logo.svg")).unwrap(), "<svg></svg>\n");
    let toml = std::fs::read_to_string(dir.join("design.toml")).unwrap();
    assert!(toml.contains("viewport = \"390x844\"\n") && toml.contains("[pages.git-a]\nlabel = \"cards\"\n"), "{toml}");
    let user = until_contains(
        {
            let p = dir.join("claude-user");
            move || std::fs::read_to_string(&p).unwrap_or_default()
        },
        "docs/design/settings-page",
    )
    .await;
    assert!(user.contains("its pages are written already"), "{user}");

    let missing = c
        .request::<_, serde_json::Value>(
            methods::DESIGN_COPY,
            serde_json::json!({"workspace": ws, "from": {"project": project.id, "path": "docs/design/nope"}, "name": "x"}),
        )
        .await;
    assert_eq!(missing.unwrap_err().to_string(), "invalid_params: no design at docs/design/nope on main");
}

/// X65 entry 12: a session made from a base branch with a design merged on
/// it has that design checked out in its worktree, but it is not the
/// session's: `design.list` gives it as a project design only, and the
/// session reaches no design by its slug, nor a file of it.
#[tokio::test]
async fn a_design_merged_on_the_base_branch_is_no_session_design_of_a_session_made_from_it() {
    let d = fake_claude_daemon(FAKE_CLAUDE).await;
    let mut c = d.client().await;
    let (ws, _, session) = workspace_with_session(&d, &mut c, &MERGED_DESIGN).await;
    let checked_out = std::path::PathBuf::from(&session.path).join("docs/design/settings-page/design.toml");
    assert!(checked_out.is_file(), "the merged design is not in the session's worktree");
    let list: serde_json::Value = c.request(methods::DESIGN_LIST, serde_json::json!({"workspace": ws})).await.unwrap();
    let listed: Vec<(&str, &str)> = list.as_array().unwrap().iter().map(|d| (d["kind"].as_str().unwrap(), d["slug"].as_str().unwrap())).collect();
    assert_eq!(listed, [("project", "settings-page")]);
    let page = c.request::<_, serde_json::Value>(methods::DESIGN_PAGE, serde_json::json!({"session": session.id, "slug": "settings-page", "page": "index"})).await;
    assert!(page.is_err(), "{page:?}");
    let file = c
        .request::<_, serde_json::Value>(methods::DESIGN_FILE, serde_json::json!({"session": session.id, "path": "settings-page/pages/index.html"}))
        .await;
    assert_eq!(file.unwrap_err().to_string(), "invalid_params: settings-page/pages/index.html is no file of a session design");
}

/// X65 entry 12, Build it: a session whose state cannot be saved is not
/// made, and the workspace design it was to build records no session, so
/// `design.list` gives it no `built_in`; the worktree made for it goes too.
#[tokio::test]
async fn a_session_that_cannot_be_saved_leaves_the_design_it_was_to_build_with_no_link_to_it() {
    use moonlet_proto::types::Session;
    let d = fake_claude_daemon(FAKE_CLAUDE).await;
    let mut c = d.client().await;
    let (ws, project, _) = workspace_with_session(&d, &mut c, &[]).await;
    let _: serde_json::Value = c
        .request(methods::DESIGN_CREATE, serde_json::json!({"workspace": ws, "name": "Settings page", "system": "moonlet-desktop", "brief": "b"}))
        .await
        .unwrap();
    let design = d.home.path().join(".moonlet/design").join(&ws).join("designs/settings-page");
    std::fs::write(design.join("pages/index.html"), "<body data-mid=\"m1\">rows</body>\n").unwrap();
    // The sessions' state cannot be written.
    let blocker = common::Unsaveable::new(d.home.path().join(".moonlet/state.json"));
    let refused = c
        .request::<_, Session>(
            methods::SESSION_CREATE,
            serde_json::json!({
                "project_id": project.id, "name": "Implement settings page", "workspace_id": ws, "agent": "none",
                "design": {"workspace": ws, "slug": "settings-page", "pages": ["index"]}
            }),
        )
        .await;
    drop(blocker);
    assert!(refused.is_err(), "{refused:?}");
    let toml = std::fs::read_to_string(design.join("design.toml")).unwrap();
    assert!(!toml.contains("session"), "{toml}");
    let list: serde_json::Value = c.request(methods::DESIGN_LIST, serde_json::json!({"workspace": ws})).await.unwrap();
    let found = list.as_array().unwrap().iter().find(|d| d["kind"] == "workspace" && d["slug"] == "settings-page").expect("the design");
    assert_eq!(found["built_in"], serde_json::Value::Null);
    assert!(!d.home.path().join(".moonlet/worktrees/repo/implement-settings-page").exists(), "its worktree is left");
}

/// X65 entry 12, Build it: a session saved whose agent then cannot start
/// (here a folder it is to add that is not there) is still the session the
/// design was copied into, so the workspace design records it and
/// `design.list` gives it `built_in`.
#[tokio::test]
async fn a_saved_session_whose_agent_cannot_start_is_recorded_in_the_design_it_builds() {
    use moonlet_proto::types::Session;
    let d = fake_claude_daemon(FAKE_CLAUDE).await;
    let mut c = d.client().await;
    let (ws, project, _) = workspace_with_session(&d, &mut c, &[]).await;
    let _: serde_json::Value = c
        .request(methods::DESIGN_CREATE, serde_json::json!({"workspace": ws, "name": "Settings page", "system": "moonlet-desktop", "brief": "b"}))
        .await
        .unwrap();
    let design = d.home.path().join(".moonlet/design").join(&ws).join("designs/settings-page");
    std::fs::write(design.join("pages/index.html"), "<body data-mid=\"m1\">rows</body>\n").unwrap();
    let made = c
        .request::<_, Session>(
            methods::SESSION_CREATE,
            serde_json::json!({
                "project_id": project.id, "name": "Implement settings page", "workspace_id": ws, "agent": "claude",
                "add_dirs": [d.home.path().join("gone").display().to_string()],
                "design": {"workspace": ws, "slug": "settings-page", "pages": ["index"]}
            }),
        )
        .await;
    assert!(made.is_err(), "the agent started: {made:?}");
    let sessions: Vec<Session> = c.request(methods::SESSION_LIST, ()).await.unwrap();
    let saved = sessions.iter().find(|s| s.name == "Implement settings page").unwrap_or_else(|| panic!("no session saved: {made:?}"));
    assert!(std::path::Path::new(&saved.path).join("docs/design/settings-page/design.toml").is_file());
    let list: serde_json::Value = c.request(methods::DESIGN_LIST, serde_json::json!({"workspace": ws})).await.unwrap();
    let found = list.as_array().unwrap().iter().find(|d| d["kind"] == "workspace" && d["slug"] == "settings-page").expect("the design");
    assert_eq!(found["built_in"], serde_json::json!({"session": saved.id, "project": project.id}), "{made:?}");
}

/// X65 entry 12: `design.copy` copies only a design the project's listing
/// gives, a folder of its design folder, `<design dir>/<slug>`: a folder
/// elsewhere on the base branch that holds a `design.toml` is none, and no
/// workspace design is made from it.
#[tokio::test]
async fn design_copy_takes_only_a_folder_of_the_projects_design_folder() {
    let d = fake_claude_daemon(FAKE_CLAUDE).await;
    let mut c = d.client().await;
    let mut files = MERGED_DESIGN.to_vec();
    files.push(("prototypes/old-settings/design.toml", "name = \"Old settings\"\nsystem = \"moonlet-desktop\"\n"));
    files.push(("prototypes/old-settings/pages/index.html", "<body data-mid=\"m1\">old</body>\n"));
    let (ws, project, _) = workspace_with_session(&d, &mut c, &files).await;
    let refused = c
        .request::<_, serde_json::Value>(
            methods::DESIGN_COPY,
            serde_json::json!({"workspace": ws, "from": {"project": project.id, "path": "prototypes/old-settings"}, "name": "Old settings"}),
        )
        .await;
    assert_eq!(refused.unwrap_err().to_string(), "invalid_params: no design at prototypes/old-settings on main");
    let list: serde_json::Value = c.request(methods::DESIGN_LIST, serde_json::json!({"workspace": ws})).await.unwrap();
    let workspace_designs: Vec<&serde_json::Value> = list.as_array().unwrap().iter().filter(|d| d["kind"] == "workspace").collect();
    assert_eq!(workspace_designs, Vec::<&serde_json::Value>::new());
}

/// A Claude Code that first records every file of the session designs its
/// worktree has as it starts, in `claude-saw`, then answers as FAKE_CLAUDE.
const SEEING_CLAUDE: &str = r#"#!/bin/sh
find docs/design .moonlet/design -type f 2>/dev/null | LC_ALL=C sort > claude-saw
echo "$@" >> claude-args
while IFS= read -r line; do
  case "$line" in
    *'"subtype":"initialize"'*) echo '{"type":"system","subtype":"init","session_id":"s1","model":"fake"}' ;;
    *'"type":"user"'*) echo "$line" >> claude-user
      echo '{"type":"result","subtype":"success","is_error":false,"total_cost_usd":0,"usage":{"input_tokens":1,"output_tokens":1}}' ;;
  esac
done
"#;

/// X65 entry 12, Build it: `session.create` with a design copies that
/// workspace design into the new worktree as a session design before the
/// session's agent starts (the pages kept, its assets, the pinned styles,
/// `design.toml` and the whole design system in `.moonlet/design/`), and
/// the workspace design records the session it is built in. A page the
/// design does not have makes no session.
#[tokio::test]
async fn session_create_with_a_design_copies_it_into_the_worktree_before_the_agent_starts() {
    use moonlet_proto::types::Session;
    let d = fake_claude_daemon(SEEING_CLAUDE).await;
    let mut c = d.client().await;
    let (ws, project, _) = workspace_with_session(&d, &mut c, &[]).await;
    let _: serde_json::Value = c
        .request(methods::DESIGN_CREATE, serde_json::json!({"workspace": ws, "name": "Settings page", "system": "moonlet-desktop", "brief": "A left nav"}))
        .await
        .unwrap();
    let design = d.home.path().join(".moonlet/design").join(&ws).join("designs/settings-page");
    for page in ["index", "git-a", "git-b"] {
        std::fs::write(
            design.join(format!("pages/{page}.html")),
            format!("<link rel=\"stylesheet\" href=\"../../../systems/moonlet-desktop/styles.css\">\n<body data-mid=\"m1\">{page}</body>\n"),
        )
        .unwrap();
    }
    std::fs::write(design.join("assets/logo.svg"), "<svg></svg>\n").unwrap();
    let create = |pages: &[&str]| {
        serde_json::json!({
            "project_id": project.id, "name": "Implement settings page", "workspace_id": ws, "agent": "claude",
            "prompt": "Implement the Settings page design",
            "design": {"workspace": ws, "slug": "settings-page", "pages": pages}
        })
    };
    let repo = d.home.path().join("repo");
    let branches = || String::from_utf8(Command::new("git").args(["branch", "--list"]).current_dir(&repo).output().unwrap().stdout).unwrap();
    let before = branches();
    let refused = c.request::<_, Session>(methods::SESSION_CREATE, create(&["index", "nope"])).await;
    assert_eq!(refused.unwrap_err().to_string(), "invalid_params: bad page \"nope\"");
    let sessions: Vec<Session> = c.request(methods::SESSION_LIST, ()).await.unwrap();
    assert_eq!(sessions.len(), 1, "a session made for a page the design does not have");
    assert!(!d.home.path().join(".moonlet/worktrees/repo/implement-settings-page").exists(), "its worktree is left");
    assert_eq!(branches(), before, "its branch is left");

    let session: Session = c.request(methods::SESSION_CREATE, create(&["index", "git-a"])).await.unwrap();
    let worktree = std::path::PathBuf::from(&session.path);
    let saw = until_contains(
        {
            let p = worktree.join("claude-saw");
            move || std::fs::read_to_string(&p).unwrap_or_default()
        },
        "docs/design",
    )
    .await;
    assert_eq!(
        saw,
        ".moonlet/design/.gitignore
.moonlet/design/settings-page/comments.json
.moonlet/design/settings-page/system/README.md
.moonlet/design/settings-page/system/_ds_sync.json
.moonlet/design/settings-page/system/components/buttons/button/button.html
.moonlet/design/settings-page/system/styles.css
.moonlet/design/settings-page/system/tokens/colors.css
docs/design/settings-page/assets/logo.svg
docs/design/settings-page/design.toml
docs/design/settings-page/pages/git-a.html
docs/design/settings-page/pages/index.html
docs/design/settings-page/system/styles.css
docs/design/settings-page/system/tokens/colors.css
"
    );
    assert_eq!(
        std::fs::read_to_string(worktree.join("docs/design/settings-page/pages/index.html")).unwrap(),
        "<link rel=\"stylesheet\" href=\"../system/styles.css\">\n<body data-mid=\"m1\">index</body>\n"
    );
    let list: serde_json::Value = c.request(methods::DESIGN_LIST, serde_json::json!({"workspace": ws})).await.unwrap();
    let workspace_design = list.as_array().unwrap().iter().find(|d| d["kind"] == "workspace").unwrap();
    assert_eq!(workspace_design["built_in"], serde_json::json!({"session": session.id, "project": project.id}));
    let in_session = list.as_array().unwrap().iter().find(|d| d["kind"] == "session").unwrap();
    assert_eq!((&in_session["slug"], &in_session["session"]), (&serde_json::json!("settings-page"), &serde_json::json!(session.id)));
}

/// X40 Attach images: `session.create` with `images` gives Claude the
/// images with the first message, after its text, and a session started
/// with images and no text still gets them as its first message.
#[tokio::test]
async fn session_create_sends_its_images_with_the_first_message() {
    use moonlet_proto::types::Session;
    let d = fake_claude_daemon(SEEING_CLAUDE).await;
    let mut c = d.client().await;
    let (ws, project, _) = workspace_with_session(&d, &mut c, &[]).await;
    let image = serde_json::json!({"name": "shot.jpg", "media_type": "image/jpeg", "data": "/9j/4AAQ"});
    let first_message = |session: &Session| {
        let p = std::path::PathBuf::from(&session.path).join("claude-user");
        move || std::fs::read_to_string(&p).unwrap_or_default()
    };

    let with_text: Session = c
        .request(
            methods::SESSION_CREATE,
            serde_json::json!({"project_id": project.id, "name": "Fix the button", "workspace_id": ws, "agent": "claude",
                "prompt": "The button is cut off", "images": [image]}),
        )
        .await
        .unwrap();
    let line = until_contains(first_message(&with_text), "\"type\":\"user\"").await;
    let sent: serde_json::Value = serde_json::from_str(line.lines().next().unwrap()).unwrap();
    assert_eq!(
        sent["message"]["content"],
        serde_json::json!([
            {"type": "text", "text": "The button is cut off"},
            {"type": "image", "source": {"type": "base64", "media_type": "image/jpeg", "data": "/9j/4AAQ"}},
        ])
    );

    let image_only: Session = c
        .request(
            methods::SESSION_CREATE,
            serde_json::json!({"project_id": project.id, "name": "Look at this", "workspace_id": ws, "agent": "claude", "images": [image]}),
        )
        .await
        .unwrap();
    let line = until_contains(first_message(&image_only), "\"type\":\"user\"").await;
    let sent: serde_json::Value = serde_json::from_str(line.lines().next().unwrap()).unwrap();
    assert_eq!(
        sent["message"]["content"],
        serde_json::json!([{"type": "image", "source": {"type": "base64", "media_type": "image/jpeg", "data": "/9j/4AAQ"}}])
    );
}

/// X65 entry 12: once the design system syncs after a session design
/// pinned it, `design.list` marks the design `system_updated`, and
/// `design.system.update` replaces both its copies, records the new anchor
/// and gives the cards that changed, for the chat.
#[tokio::test]
async fn a_session_design_is_marked_when_its_design_system_syncs_and_update_brings_the_new_one() {
    let d = fake_claude_daemon(FAKE_CLAUDE).await;
    let mut c = d.client().await;
    let (ws, _, session) = workspace_with_session(&d, &mut c, &[]).await;
    let _: serde_json::Value = c
        .request(
            methods::DESIGN_CREATE,
            serde_json::json!({"workspace": ws, "session": session.id, "name": "Settings page", "system": "moonlet-desktop", "brief": "b"}),
        )
        .await
        .unwrap();
    let session_design = |list: &serde_json::Value| list.as_array().unwrap().iter().find(|d| d["kind"] == "session").unwrap().clone();
    let list: serde_json::Value = c.request(methods::DESIGN_LIST, serde_json::json!({"workspace": ws})).await.unwrap();
    assert_eq!(session_design(&list).get("system_updated"), None);

    let system = d.home.path().join(".moonlet/design").join("library").join("systems/moonlet-desktop");
    std::fs::write(system.join("tokens/colors.css"), ":root { --color-accent: #2563eb; }\n").unwrap();
    std::fs::write(system.join("components/buttons/button/button.html"), "<!-- @dsCard group=\"Buttons\" -->\n<button class=\"btn\">Run tests</button>\n").unwrap();
    std::fs::write(system.join("_ds_sync.json"), "{\"cards\":{\"components/buttons/button/button.html\":{}}}\n").unwrap();
    let list: serde_json::Value = c.request(methods::DESIGN_LIST, serde_json::json!({"workspace": ws})).await.unwrap();
    assert_eq!(session_design(&list)["system_updated"], true);

    let updated: serde_json::Value = c
        .request(methods::DESIGN_SYSTEM_UPDATE, serde_json::json!({"session": session.id, "slug": "settings-page"}))
        .await
        .unwrap();
    assert_eq!(
        updated,
        serde_json::json!({
            "anchor": "c8927a57a423efa36791952c3c820cb62eccbc94a69cb2f6d8be80b7663e7ba6",
            "cards": [{"path": "components/buttons/button/button.html", "change": "changed"}]
        })
    );
    let worktree = std::path::PathBuf::from(&session.path);
    assert_eq!(
        std::fs::read_to_string(worktree.join("docs/design/settings-page/system/tokens/colors.css")).unwrap(),
        ":root { --color-accent: #2563eb; }\n"
    );
    assert_eq!(
        std::fs::read_to_string(worktree.join(".moonlet/design/settings-page/system/components/buttons/button/button.html")).unwrap(),
        "<!-- @dsCard group=\"Buttons\" -->\n<button class=\"btn\">Run tests</button>\n"
    );
    let list: serde_json::Value = c.request(methods::DESIGN_LIST, serde_json::json!({"workspace": ws})).await.unwrap();
    assert_eq!(session_design(&list).get("system_updated"), None);
    // A workspace design reads the live system: it has nothing to update.
    let _: serde_json::Value = c
        .request(methods::DESIGN_CREATE, serde_json::json!({"workspace": ws, "name": "Onboarding", "system": "moonlet-desktop", "brief": "b"}))
        .await
        .unwrap();
    let refused = c
        .request::<_, serde_json::Value>(methods::DESIGN_SYSTEM_UPDATE, serde_json::json!({"workspace": ws, "slug": "onboarding"}))
        .await;
    assert_eq!(refused.unwrap_err().to_string(), "invalid_params: only a session design has a copy of its design system to update");
}

/// A session's Claude Code that, on each message, writes turn <n> into the
/// session design `settings-page`'s index page when the worktree has it.
const SESSION_WRITING_CLAUDE: &str = r#"#!/bin/sh
n=0
while IFS= read -r line; do
  case "$line" in
    *'"subtype":"initialize"'*) echo '{"type":"system","subtype":"init","session_id":"s1","model":"fake"}' ;;
    *'"type":"user"'*) n=$((n+1))
      if [ -d docs/design/settings-page/pages ]; then
        printf '<body data-mid="m1"><p data-mid="m2">turn %s</p></body>\n' "$n" > docs/design/settings-page/pages/index.html
      fi
      echo '{"type":"result","subtype":"success","is_error":false,"total_cost_usd":0,"usage":{"input_tokens":1,"output_tokens":1}}' ;;
  esac
done
"#;

/// X65 entry 12: a session design's snapshots are kept in the worktree's
/// `.moonlet/design/<slug>/history/`: one when the session's agent ends a
/// turn that changed it, one when edits by hand saved with
/// `design.write_page` stop for a while, and `design.snapshot.restore`
/// makes one current, all by `{session, slug}`.
#[tokio::test]
async fn a_session_designs_snapshots_follow_its_sessions_agent_turns_and_edits_by_hand() {
    use moonlet_proto::types::Session;
    let d = fake_claude_daemon_with(SESSION_WRITING_CLAUDE, vec![("MOONLET_DESIGN_QUIET_MS".into(), "1000".into())]).await;
    let mut c = d.client().await;
    let (ws, project, _) = workspace_with_session(&d, &mut c, &[]).await;
    let session: Session = c
        .request(methods::SESSION_CREATE, serde_json::json!({"project_id": project.id, "name": "Settings", "agent": "claude", "workspace_id": ws}))
        .await
        .unwrap();
    let _: serde_json::Value = c
        .request(
            methods::DESIGN_CREATE,
            serde_json::json!({"workspace": ws, "session": session.id, "name": "Settings page", "system": "moonlet-desktop", "brief": "b"}),
        )
        .await
        .unwrap();
    let at = serde_json::json!({"session": session.id, "slug": "settings-page"});
    let history = async |c: &mut Client, n: usize| {
        for _ in 0..100 {
            let listed: serde_json::Value = c.request(methods::DESIGN_HISTORY, at.clone()).await.unwrap();
            if listed.as_array().is_some_and(|a| a.len() >= n) {
                return listed;
            }
            tokio::time::sleep(Duration::from_millis(100)).await;
        }
        panic!("no {n} snapshots");
    };
    let agent = session.terminals[0];
    let _: serde_json::Value = c.request(methods::CHAT_SEND, serde_json::json!({"id": agent, "text": "Write the page"})).await.unwrap();
    let listed = history(&mut c, 1).await;
    assert_eq!(
        (&listed[0]["n"], &listed[0]["type"], &listed[0]["summary"]),
        (&serde_json::json!(1), &serde_json::json!("agent_turn"), &serde_json::json!("Wrote index.html · 1 page"))
    );
    let side = std::path::PathBuf::from(&session.path).join(".moonlet/design/settings-page");
    assert_eq!(
        std::fs::read_to_string(side.join("history/1/pages/index.html")).unwrap(),
        "<body data-mid=\"m1\"><p data-mid=\"m2\">turn 1</p></body>\n"
    );

    turn_over(&mut c, agent as u64).await;
    let read: serde_json::Value = c.request(methods::DESIGN_PAGE, serde_json::json!({"session": session.id, "slug": "settings-page", "page": "index"})).await.unwrap();
    let _: serde_json::Value = c
        .request(
            methods::DESIGN_WRITE_PAGE,
            serde_json::json!({"session": session.id, "slug": "settings-page", "page": "index", "html": "<p>by hand</p>\n", "base_version": read["version"], "edits": ["text of m2"]}),
        )
        .await
        .unwrap();
    let listed = history(&mut c, 2).await;
    assert_eq!((&listed[0]["n"], &listed[0]["type"], &listed[0]["summary"]), (&serde_json::json!(2), &serde_json::json!("edits_by_hand"), &serde_json::json!("Text of m2")));

    let restored: serde_json::Value = c
        .request(methods::DESIGN_SNAPSHOT_RESTORE, serde_json::json!({"session": session.id, "slug": "settings-page", "n": 1}))
        .await
        .unwrap();
    assert_eq!((&restored["n"], &restored["type"]), (&serde_json::json!(3), &serde_json::json!("restored")));
    assert_eq!(
        std::fs::read_to_string(std::path::PathBuf::from(&session.path).join("docs/design/settings-page/pages/index.html")).unwrap(),
        "<body data-mid=\"m1\"><p data-mid=\"m2\">turn 1</p></body>\n"
    );
}

/// X65 entry 12: edits by hand on a session design not kept yet are kept on
/// their own before `chat.send` gives the session's agent a message, so the
/// turn's snapshot holds only the agent's work.
#[tokio::test]
async fn edits_by_hand_on_a_session_design_are_kept_on_their_own_before_its_sessions_agent_gets_a_message() {
    use moonlet_proto::types::Session;
    let d = fake_claude_daemon_with(SESSION_WRITING_CLAUDE, vec![("MOONLET_DESIGN_QUIET_MS".into(), "60000".into())]).await;
    let mut c = d.client().await;
    let (ws, project, _) = workspace_with_session(&d, &mut c, &[]).await;
    let session: Session = c
        .request(methods::SESSION_CREATE, serde_json::json!({"project_id": project.id, "name": "Settings", "agent": "claude", "workspace_id": ws}))
        .await
        .unwrap();
    let _: serde_json::Value = c
        .request(
            methods::DESIGN_CREATE,
            serde_json::json!({"workspace": ws, "session": session.id, "name": "Settings page", "system": "moonlet-desktop", "brief": "b"}),
        )
        .await
        .unwrap();
    let worktree = std::path::PathBuf::from(&session.path);
    std::fs::write(worktree.join("docs/design/settings-page/pages/index.html"), "<p>first</p>\n").unwrap();
    let at = serde_json::json!({"session": session.id, "slug": "settings-page"});
    let mut page = at.clone();
    page["page"] = "index".into();
    let read: serde_json::Value = c.request(methods::DESIGN_PAGE, page.clone()).await.unwrap();
    let mut save = page.clone();
    save["html"] = "<p>by hand</p>\n".into();
    save["base_version"] = read["version"].clone();
    save["edits"] = serde_json::json!(["text of m2"]);
    let _: serde_json::Value = c.request(methods::DESIGN_WRITE_PAGE, save).await.unwrap();
    let _: serde_json::Value = c.request(methods::CHAT_SEND, serde_json::json!({"id": session.terminals[0], "text": "Write the page"})).await.unwrap();
    let mut listed = serde_json::json!([]);
    for _ in 0..100 {
        listed = c.request(methods::DESIGN_HISTORY, at.clone()).await.unwrap();
        if listed.as_array().is_some_and(|a| a.len() >= 2) {
            break;
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    let kinds: Vec<(u64, &str, &str)> = listed.as_array().unwrap().iter().map(|s| (s["n"].as_u64().unwrap(), s["type"].as_str().unwrap(), s["summary"].as_str().unwrap())).collect();
    assert_eq!(kinds, [(2, "agent_turn", "Wrote index.html · 1 page"), (1, "edits_by_hand", "Text of m2")]);
    let side = worktree.join(".moonlet/design/settings-page/history");
    assert_eq!(std::fs::read_to_string(side.join("1/pages/index.html")).unwrap(), "<p>by hand</p>\n");
    assert_eq!(std::fs::read_to_string(side.join("2/pages/index.html")).unwrap(), "<body data-mid=\"m1\"><p data-mid=\"m2\">turn 1</p></body>\n");
}

/// X65 entry 12: a design is named by its workspace or by its session,
/// never both, so a call can never pass as one workspace's and act on a
/// session design of another; either missing, or both given, is refused
/// with a message that says so.
#[tokio::test]
async fn a_design_is_named_by_its_workspace_or_its_session_never_both() {
    let d = fake_claude_daemon(FAKE_CLAUDE).await;
    let mut c = d.client().await;
    let (ws, _, session) = workspace_with_session(&d, &mut c, &[]).await;
    let _: serde_json::Value = c
        .request(
            methods::DESIGN_CREATE,
            serde_json::json!({"workspace": ws, "session": session.id, "name": "Settings page", "system": "moonlet-desktop", "brief": "b"}),
        )
        .await
        .unwrap();
    let other: moonlet_proto::types::Workspace =
        c.request(methods::WORKSPACE_CREATE, serde_json::json!({"name": "Acme", "color": "clay"})).await.unwrap();
    let both = "invalid_params: name a design by its workspace or by its session, not both";
    for (method, more) in [
        (methods::DESIGN_PAGE, serde_json::json!({"page": "index"})),
        (methods::DESIGN_COMMENTS, serde_json::json!({})),
        (methods::DESIGN_OPEN, serde_json::json!({})),
        (methods::DESIGN_SYSTEM_UPDATE, serde_json::json!({})),
        (methods::DESIGN_VIEWPORT, serde_json::json!({"viewport": "390x844"})),
    ] {
        let mut call = serde_json::json!({"workspace": other.id, "session": session.id, "slug": "settings-page"});
        call.as_object_mut().unwrap().extend(more.as_object().unwrap().clone());
        let refused = c.request::<_, serde_json::Value>(method, call).await;
        assert_eq!(refused.unwrap_err().to_string(), both, "{method}");
    }
    let neither = c.request::<_, serde_json::Value>(methods::DESIGN_COMMENTS, serde_json::json!({"slug": "settings-page"})).await;
    assert_eq!(neither.unwrap_err().to_string(), "invalid_params: name a design by its workspace or by its session");
    // The viewport was never saved through the other workspace's call.
    let toml = std::fs::read_to_string(std::path::PathBuf::from(&session.path).join("docs/design/settings-page/design.toml")).unwrap();
    assert!(toml.contains("viewport = \"1440x900\""), "{toml}");
}

/// X65 entry 12: Build it's session design keeps the workspace design's
/// slug, which its attachments name before the session is made; when the
/// project's base branch has a design of that slug already, `session.create`
/// is refused and leaves nothing: the worktree and branch it made are
/// removed, and a worktree it adopted is left as it was.
#[tokio::test]
async fn building_a_design_whose_slug_the_base_branch_has_makes_no_session_and_leaves_nothing() {
    use moonlet_proto::types::Session;
    let d = fake_claude_daemon(FAKE_CLAUDE).await;
    let mut c = d.client().await;
    let (ws, project, _) = workspace_with_session(&d, &mut c, &MERGED_DESIGN).await;
    let _: serde_json::Value = c
        .request(methods::DESIGN_CREATE, serde_json::json!({"workspace": ws, "name": "Settings page", "system": "moonlet-desktop", "brief": "b"}))
        .await
        .unwrap();
    let repo = d.home.path().join("repo");
    let branches = || String::from_utf8(Command::new("git").args(["branch", "--list"]).current_dir(&repo).output().unwrap().stdout).unwrap();
    let before = branches();
    let worktrees = d.home.path().join(".moonlet/worktrees/repo");
    let listed = || std::fs::read_dir(&worktrees).unwrap().flatten().map(|e| e.file_name().to_string_lossy().into_owned()).collect::<Vec<_>>();
    let made_before = listed();
    let create = serde_json::json!({
        "project_id": project.id, "name": "Implement settings page", "workspace_id": ws, "agent": "none",
        "design": {"workspace": ws, "slug": "settings-page", "pages": []}
    });
    let refused = c.request::<_, Session>(methods::SESSION_CREATE, create.clone()).await;
    assert_eq!(
        refused.unwrap_err().to_string(),
        "invalid_params: docs/design/settings-page is in the worktree already: rename the design before building it"
    );
    assert_eq!(listed(), made_before, "the worktree made for it is still there");
    assert_eq!(branches(), before, "the branch made for it is still there");

    // A worktree made outside moonlet, adopted for it, stays as it was.
    let outside = d.home.path().join("outside");
    let adopted = add_worktree(&repo, &["-b", "outside"], &outside);
    let mut adopt = create.clone();
    adopt["worktree"] = adopted.clone().into();
    let refused = c.request::<_, Session>(methods::SESSION_CREATE, adopt).await;
    assert!(refused.is_err());
    assert_eq!(
        std::fs::read_to_string(outside.join("docs/design/settings-page/pages/index.html")).unwrap(),
        "<link rel=\"stylesheet\" href=\"../system/styles.css\">\n<body data-mid=\"m1\">rows</body>\n"
    );
    assert!(!outside.join(".moonlet").exists(), "the copy wrote into the adopted worktree");
    let sessions: Vec<Session> = c.request(methods::SESSION_LIST, ()).await.unwrap();
    assert_eq!(sessions.len(), 1);
}

/// X65 entry 12: `design.file` finds a session design's file for the
/// canvas by its session and its path in the worktree's design folder, a
/// snapshot's at the design's depth, and gives its bytes, never one outside
/// it.
#[tokio::test]
async fn a_session_designs_files_are_found_for_the_canvas_by_its_session() {
    let d = fake_claude_daemon(FAKE_CLAUDE).await;
    let mut c = d.client().await;
    let (ws, _, session) = workspace_with_session(&d, &mut c, &[]).await;
    let _: serde_json::Value = c
        .request(
            methods::DESIGN_CREATE,
            serde_json::json!({"workspace": ws, "session": session.id, "name": "Settings page", "system": "moonlet-desktop", "brief": "b"}),
        )
        .await
        .unwrap();
    let dir = std::path::PathBuf::from(&session.path).canonicalize().unwrap().join("docs/design/settings-page");
    std::fs::write(dir.join("pages/index.html"), "<body data-mid=\"m1\"></body>\n").unwrap();
    let found: serde_json::Value = c
        .request(methods::DESIGN_FILE, serde_json::json!({"session": session.id, "path": "settings-page/pages/index.html"}))
        .await
        .unwrap();
    // Its bytes, `<body data-mid="m1"></body>\n` in base64: the app reads
    // no path of the worktree.
    assert_eq!(found, serde_json::json!({"content": "PGJvZHkgZGF0YS1taWQ9Im0xIj48L2JvZHk+Cg==", "content_type": "text/html; charset=utf-8"}));
    let outside = c
        .request::<_, serde_json::Value>(methods::DESIGN_FILE, serde_json::json!({"session": session.id, "path": "settings-page/../../../../README.md"}))
        .await;
    assert_eq!(outside.unwrap_err().to_string(), "invalid_params: settings-page/../../../../README.md is no file of a session design");
    let both = c
        .request::<_, serde_json::Value>(methods::DESIGN_FILE, serde_json::json!({"workspace": ws, "session": session.id, "path": "settings-page/pages/index.html"}))
        .await;
    assert_eq!(both.unwrap_err().to_string(), "invalid_params: name a design file by its workspace or by its session, not both");
}

/// X65 entry 12: `design.file` is let through only by a workspace or a
/// session moonlet has, read from its parsed params: a call naming a
/// workspace that is gone (whose design folder is still on disk) is refused
/// whatever its `session` key holds, null, empty or a real session, and no
/// file comes back.
#[tokio::test]
async fn a_design_file_is_found_only_through_a_workspace_or_a_session_moonlet_has() {
    let d = fake_claude_daemon(FAKE_CLAUDE).await;
    let mut c = d.client().await;
    let (_, _, session) = workspace_with_session(&d, &mut c, &[]).await;
    let gone = workspace_with_system(&d, &mut c).await;
    let _: bool = c.request(methods::WORKSPACE_DELETE, serde_json::json!({"id": gone})).await.unwrap();
    let left = d.home.path().join(".moonlet/design").join("library").join("systems/moonlet-desktop/README.md");
    assert!(left.is_file(), "the gone workspace's design folder is still there");
    let path = "systems/moonlet-desktop/README.md";
    for (call, refusal) in [
        (serde_json::json!({"workspace": gone, "session": null, "path": path}), format!("invalid_params: no workspace \"{gone}\"")),
        (serde_json::json!({"workspace": gone, "path": path}), format!("invalid_params: no workspace \"{gone}\"")),
        (
            serde_json::json!({"workspace": gone, "session": "", "path": path}),
            "invalid_params: name a design file by its workspace or by its session, not both".to_string(),
        ),
        (
            serde_json::json!({"workspace": gone, "session": session.id, "path": path}),
            "invalid_params: name a design file by its workspace or by its session, not both".to_string(),
        ),
        (serde_json::json!({"session": "", "path": path}), "invalid_params: no session \"\"".to_string()),
    ] {
        let refused = c.request::<_, serde_json::Value>(methods::DESIGN_FILE, call.clone()).await;
        assert_eq!(refused.map_err(|e| e.to_string()), Err(refusal), "{call}");
    }
}

/// X65 entry 12: an archived session's designs are no longer watched, so
/// a file written in one is never announced, while another session's still
/// are; unarchived, its designs are watched again from the next call that
/// reaches them.
#[tokio::test]
async fn an_archived_sessions_designs_are_no_longer_watched_and_are_again_once_it_is_unarchived() {
    use moonlet_proto::types::Session;
    let d = fake_claude_daemon(FAKE_CLAUDE).await;
    let mut c = d.client().await;
    let (ws, project, archived) = workspace_with_session(&d, &mut c, &[]).await;
    let live: Session = c
        .request(methods::SESSION_CREATE, serde_json::json!({"project_id": project.id, "name": "Onboarding", "agent": "none", "workspace_id": ws}))
        .await
        .unwrap();
    for (session, name) in [(&archived, "Settings page"), (&live, "Onboarding")] {
        let _: serde_json::Value = c
            .request(
                methods::DESIGN_CREATE,
                serde_json::json!({"workspace": ws, "session": session.id, "name": name, "system": "moonlet-desktop", "brief": "b"}),
            )
            .await
            .unwrap();
    }
    // A new page of the session's design: each write its own file, so no
    // two are taken for one change.
    let write = |s: &Session, page: &str| {
        let slug = if s.id == archived.id { "settings-page" } else { "onboarding" };
        std::fs::write(std::path::PathBuf::from(&s.path).join("docs/design").join(slug).join(format!("pages/{page}.html")), "<p>x</p>\n").unwrap();
    };
    let names = |s: &Session, page: &str| {
        let (id, path) = (s.id.clone(), format!("pages/{page}.html"));
        move |e: &serde_json::Value| e["session"] == id.as_str() && e["paths"].as_array().is_some_and(|p| p.iter().any(|x| x == path.as_str()))
    };
    let mut listener = d.client().await;
    // Both watched while open; each one's making is delivered before its write.
    write(&archived, "open");
    next_event(&mut listener, methods::EV_DESIGN_CHANGED, names(&archived, "open")).await;
    write(&live, "open");
    next_event(&mut listener, methods::EV_DESIGN_CHANGED, names(&live, "open")).await;

    let _: serde_json::Value = c
        .request(methods::SESSION_ARCHIVE, serde_json::json!({"id": archived.id, "remove_worktree": false}))
        .await
        .unwrap();
    write(&archived, "archived");
    tokio::time::sleep(Duration::from_millis(800)).await;
    write(&live, "live");
    // Every announcement of the archived session's new page up to the live
    // session's write. FSEvents may deliver an earlier batch again (the open
    // session's page), so only the archived session's page counts.
    let archived_page = names(&archived, "archived");
    let mut heard = Vec::new();
    let deadline = tokio::time::Instant::now() + Duration::from_secs(15);
    loop {
        let f = tokio::time::timeout_at(deadline, listener.next_frame()).await.expect("the live session's write").unwrap().unwrap();
        if let Frame::Json(Message::Event { name, data }) = f
            && name == methods::EV_DESIGN_CHANGED
        {
            if names(&live, "live")(&data) {
                break;
            }
            if archived_page(&data) {
                heard.push(data);
            }
        }
    }
    assert_eq!(heard, Vec::<serde_json::Value>::new(), "an archived session's design was announced");

    let _: Session = c.request(methods::SESSION_UNARCHIVE, serde_json::json!({"id": archived.id})).await.unwrap();
    let _: serde_json::Value = c.request(methods::DESIGN_LIST, serde_json::json!({"workspace": ws})).await.unwrap();
    write(&archived, "unarchived");
    next_event(&mut listener, methods::EV_DESIGN_CHANGED, names(&archived, "unarchived")).await;
}

/// X65 entry 12: after a restart the daemon watches the designs of every
/// open session that has session designs as it starts, so an edit of one
/// is announced with no design call in between.
#[tokio::test]
async fn a_session_designs_edits_are_announced_after_a_restart_with_no_design_call() {
    let mut d = fake_claude_daemon(FAKE_CLAUDE).await;
    let mut c = d.client().await;
    let (ws, _, session) = workspace_with_session(&d, &mut c, &[]).await;
    let _: serde_json::Value = c
        .request(
            methods::DESIGN_CREATE,
            serde_json::json!({"workspace": ws, "session": session.id, "name": "Settings page", "system": "moonlet-desktop", "brief": "b"}),
        )
        .await
        .unwrap();
    drop(c);
    d.restart().await;
    let mut listener = d.client().await;
    std::fs::write(std::path::PathBuf::from(&session.path).join("docs/design/settings-page/pages/index.html"), "<p>after a restart</p>\n").unwrap();
    let mut changed = next_change_of(&mut listener, "pages/index.html").await;
    changed.as_object_mut().unwrap().remove("paths");
    assert_eq!(changed, serde_json::json!({"workspace": ws, "system": null, "design": "settings-page", "session": session.id}));
}

/// X65 entry 12: a session whose worktree has no design folder yet when a
/// design call first reaches it is watched all the same, from the nearest
/// folder above, so a session design another tool makes there later, with
/// no design call since, is announced with its session.
#[tokio::test]
async fn a_session_design_made_where_there_was_no_design_folder_is_announced() {
    let d = fake_claude_daemon(FAKE_CLAUDE).await;
    let mut c = d.client().await;
    let (ws, _, session) = workspace_with_session(&d, &mut c, &[]).await;
    let worktree = std::path::PathBuf::from(&session.path);
    assert!(!worktree.join("docs/design").exists());
    let listed: serde_json::Value = c.request(methods::DESIGN_LIST, serde_json::json!({"workspace": ws})).await.unwrap();
    assert!(listed.is_array(), "{listed}");
    let mut listener = d.client().await;
    std::fs::create_dir_all(worktree.join(".moonlet/design/settings-page")).unwrap();
    std::fs::create_dir_all(worktree.join("docs/design/settings-page/pages")).unwrap();
    std::fs::write(worktree.join("docs/design/settings-page/pages/index.html"), "<p>made by another tool</p>\n").unwrap();
    let changed = next_event(&mut listener, methods::EV_DESIGN_CHANGED, |e| e["session"] == session.id.as_str()).await;
    assert_eq!((&changed["design"], &changed["workspace"]), (&serde_json::json!("settings-page"), &serde_json::json!(ws)));
}

/// X65 entry 12: a file written in a session design, in the worktree's
/// design folder or its `.moonlet/design/`, is announced as `design.changed`
/// with the design, its session and its workspace.
#[tokio::test]
async fn a_file_written_in_a_session_design_is_announced_with_its_session() {
    let d = fake_claude_daemon(FAKE_CLAUDE).await;
    let mut c = d.client().await;
    let (ws, _, session) = workspace_with_session(&d, &mut c, &[]).await;
    let _: serde_json::Value = c
        .request(
            methods::DESIGN_CREATE,
            serde_json::json!({"workspace": ws, "session": session.id, "name": "Settings page", "system": "moonlet-desktop", "brief": "b"}),
        )
        .await
        .unwrap();
    let mut listener = d.client().await;
    std::fs::write(std::path::PathBuf::from(&session.path).join("docs/design/settings-page/pages/index.html"), "<p>agent</p>\n").unwrap();
    // The watch may deliver the design's own making in the same batch.
    let mut changed = next_change_of(&mut listener, "pages/index.html").await;
    changed.as_object_mut().unwrap().remove("paths");
    assert_eq!(changed, serde_json::json!({"workspace": ws, "system": null, "design": "settings-page", "session": session.id}));
    let _: serde_json::Value = c
        .request(
            methods::DESIGN_COMMENT_PUT,
            serde_json::json!({"session": session.id, "slug": "settings-page", "new": {"page": "index", "mid": "m1", "tag": "p", "comment": "Bigger"}}),
        )
        .await
        .unwrap();
    let changed = next_change_of(&mut listener, "comments.json").await;
    assert_eq!((&changed["design"], &changed["session"]), (&serde_json::json!("settings-page"), &serde_json::json!(session.id)));
}

/// A fake `claude` whose agent leaves a server running, in a process group of
/// its own and ignoring SIGHUP and SIGTERM, like a dev server a Bash tool
/// started in the background; it writes the server's pid to `server.pid`.
const FAKE_CLAUDE_WITH_SERVER: &str = r#"#!/bin/sh
while IFS= read -r line; do
  case "$line" in
    *'"subtype":"initialize"'*) echo '{"type":"system","subtype":"init","session_id":"s1","model":"fake"}' ;;
    *'start a server'*)
      set -m; (trap '' HUP TERM; exec sleep 60) & echo $! > server.pid.new; mv server.pid.new server.pid; set +m
      echo '{"type":"result","subtype":"success","is_error":false,"total_cost_usd":0,"usage":{"input_tokens":1,"output_tokens":1}}' ;;
  esac
done
"#;

/// A chat in `<home>/work` whose agent left a server running; the server's pid.
async fn agent_with_a_server(d: &HomeDaemon) -> nix::unistd::Pid {
    let cwd = d.home.path().join("work");
    std::fs::create_dir_all(&cwd).unwrap();
    let mut c = d.client().await;
    let chat: TerminalInfo = c
        .request(methods::TERMINAL_CREATE, serde_json::json!({ "cwd": cwd, "kind": "agent", "agent": "claude", "chat": true }))
        .await
        .unwrap();
    let _: serde_json::Value = c.request(methods::CHAT_SEND, serde_json::json!({"id": chat.id, "text": "start a server"})).await.unwrap();
    let pid_file = cwd.join("server.pid");
    for _ in 0..100 {
        if let Some(pid) = std::fs::read_to_string(&pid_file).ok().and_then(|s| s.trim().parse::<i32>().ok()) {
            return nix::unistd::Pid::from_raw(pid);
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    panic!("the agent never started its server");
}

/// Waits up to `secs` for process `pid` to be gone; SIGKILLs it otherwise.
async fn gone_within(pid: nix::unistd::Pid, secs: u64) -> bool {
    for _ in 0..secs * 10 {
        if nix::sys::signal::kill(pid, None).is_err() {
            return true;
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    let _ = nix::sys::signal::kill(pid, nix::sys::signal::Signal::SIGKILL);
    false
}

/// X79: a daemon stopped with SIGTERM (as launchd stops it) exits only once
/// what its agents left running is gone.
#[tokio::test]
async fn a_daemon_stopped_with_sigterm_leaves_nothing_its_agents_started() {
    let mut d = fake_claude_daemon(FAKE_CLAUDE_WITH_SERVER).await;
    let server = agent_with_a_server(&d).await;
    let daemon = nix::unistd::Pid::from_raw(d.child.id() as i32);
    nix::sys::signal::kill(daemon, nix::sys::signal::Signal::SIGTERM).unwrap();
    let _ = d.child.wait();
    // Gone by the time the daemon exited, but for launchd reaping it.
    assert!(gone_within(server, 1).await, "the agent's server outlived the daemon");
}

/// X79: a live upgrade stops the chats' agents before the handoff; when the
/// handoff fails, the old daemon goes on serving and its chats start agents
/// again.
#[tokio::test]
async fn chats_start_agents_again_after_a_live_upgrade_that_failed() {
    use std::os::unix::fs::PermissionsExt;
    let mut d = fake_claude_daemon(FAKE_CLAUDE_WITH_SERVER).await;
    let server = agent_with_a_server(&d).await;
    let mut c = d.client().await;
    let terminals: Vec<TerminalInfo> = c.request(methods::TERMINAL_LIST, ()).await.unwrap();
    let chat = terminals.iter().find(|t| t.chat).expect("the agent's chat").id;
    // A new daemon that exits at once, after the old one stopped its agents.
    let broken = d.home.path().join("broken-moonletd");
    std::fs::write(&broken, "#!/bin/sh\nexit 1\n").unwrap();
    std::fs::set_permissions(&broken, std::fs::Permissions::from_mode(0o755)).unwrap();
    let _: bool = c.request(methods::DAEMON_UPGRADE, serde_json::json!({ "binary": broken })).await.unwrap();
    assert!(gone_within(server, 10).await, "the upgrade did not stop the agent's server");

    let mut sent = Err(String::new());
    for _ in 0..50 {
        sent = c
            .request::<_, serde_json::Value>(methods::CHAT_SEND, serde_json::json!({"id": chat, "text": "start a server"}))
            .await
            .map_err(|e| e.to_string());
        if sent.is_ok() {
            break;
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    assert!(sent.is_ok(), "no agent starts after the failed upgrade: {sent:?}");
    let pid_file = d.home.path().join("work/server.pid");
    let mut again = None;
    for _ in 0..100 {
        again = std::fs::read_to_string(&pid_file).ok().and_then(|s| s.trim().parse::<i32>().ok()).map(nix::unistd::Pid::from_raw).filter(|p| *p != server);
        if again.is_some() {
            break;
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    let again = again.expect("the new agent never started its server");
    nix::sys::signal::kill(nix::unistd::Pid::from_raw(d.child.id() as i32), nix::sys::signal::Signal::SIGTERM).unwrap();
    let _ = d.child.wait();
    assert!(gone_within(again, 1).await, "the new agent's server outlived the daemon");
}

/// X142: a live upgrade hands over no teammate chat's agent. The old
/// daemon ends it before the handoff, and the new one starts the chat's
/// next agent itself, by its teammate's rules as they are then.
#[tokio::test]
async fn a_live_upgrade_leaves_no_agent_of_an_idle_teammate_chat_running() {
    use moonlet_proto::types::{Teammate, Workspace};
    use serde_json::{Value, json};
    // A `claude` that notes its pid next to `bin/`, idles between turns and
    // outlives its input, so only a stop ends it.
    let script = r#"#!/bin/sh
trap '' HUP
echo $$ >> "$(dirname "$0")/../claude.pids"
while IFS= read -r line; do
  case "$line" in
    *'"subtype":"initialize"'*) echo '{"type":"system","subtype":"init","session_id":"s1","model":"fake"}' ;;
    *'"type":"user"'*) echo '{"type":"result","subtype":"success","is_error":false,"total_cost_usd":0,"usage":{"input_tokens":1,"output_tokens":1}}' ;;
  esac
done
sleep 60
"#;
    let d = fake_claude_daemon(script).await;
    let pids = d.home.path().join("claude.pids");
    let started = || std::fs::read_to_string(&pids).unwrap_or_default().lines().filter_map(|l| l.trim().parse::<i32>().ok()).map(nix::unistd::Pid::from_raw).collect::<Vec<_>>();
    let mut app = d.app().await;
    let ws: Vec<Workspace> = app.request(methods::WORKSPACE_LIST, ()).await.unwrap();
    let mira: Teammate = app.request(methods::TEAM_HIRE, json!({"workspace": ws[0].id, "name": "Mira", "role": "CTO"})).await.unwrap();
    let chat: Value = app.request(methods::TEAM_CHAT, json!({"id": mira.id})).await.unwrap();
    let chat = chat["chat"].as_u64().unwrap();
    let _: Value = app.request(methods::CHAT_SEND, json!({"id": chat, "text": "hello"})).await.unwrap();
    for _ in 0..100 {
        if !started().is_empty() {
            break;
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    let before = started();
    assert_eq!(before.len(), 1, "the chat's agent never started");

    let _: bool = app.request(methods::DAEMON_UPGRADE, json!({ "binary": env!("CARGO_BIN_EXE_moonletd") })).await.unwrap();
    drop(app);
    assert!(gone_within(before[0], 10).await, "the teammate chat's agent outlived the upgrade");

    // The new daemon serves the chat; its next message starts a new agent.
    let mut sent = Err(String::new());
    for _ in 0..100 {
        let Ok(mut app) = Client::connect_app(&d.socket, &d.home.path().join(".moonlet")).await else {
            tokio::time::sleep(Duration::from_millis(100)).await;
            continue;
        };
        let info: DaemonInfo = app.request(methods::DAEMON_INFO, ()).await.unwrap();
        if info.pid == d.child.id() {
            tokio::time::sleep(Duration::from_millis(100)).await;
            continue;
        }
        sent = app.request::<_, Value>(methods::CHAT_SEND, json!({"id": chat, "text": "again"})).await.map_err(|e| e.to_string());
        for _ in 0..100 {
            if started().len() == 2 {
                break;
            }
            tokio::time::sleep(Duration::from_millis(100)).await;
        }
        let _: bool = app.request(methods::DAEMON_SHUTDOWN, ()).await.unwrap();
        break;
    }
    assert!(sent.is_ok(), "the new daemon took no message for the chat: {sent:?}");
    assert_eq!(started().len(), 2, "the new daemon started no agent of its own");
}

/// X79: a daemon that crashed while an agent's server ran ends that server
/// when it starts again, though nothing links the server to moonlet any more.
#[tokio::test]
async fn a_daemon_started_after_a_crash_ends_what_its_agents_left_running() {
    let mut d = fake_claude_daemon(FAKE_CLAUDE_WITH_SERVER).await;
    let server = agent_with_a_server(&d).await;
    // Time for the daemon to note the agent's processes.
    tokio::time::sleep(Duration::from_millis(4500)).await;
    d.stop();
    tokio::time::sleep(Duration::from_millis(500)).await;
    assert!(nix::sys::signal::kill(server, None).is_ok(), "the crash itself ended the server");
    d.start_again().await;
    assert!(gone_within(server, 8).await, "the agent's server outlived the crashed daemon's restart");
}

/// X84: a daemon started with `MOONLET_TEST_AGENT_REST_MS` rests a chat's
/// agent once it has been idle that long, and the chat says so.
#[tokio::test]
async fn a_daemon_rests_an_idle_chat_agent_after_the_time_it_was_given() {
    let d = fake_claude_daemon_with(FAKE_CLAUDE, vec![("MOONLET_TEST_AGENT_REST_MS".into(), "300".into())]).await;
    let cwd = d.home.path().join("work");
    std::fs::create_dir_all(&cwd).unwrap();
    let mut c = d.client().await;
    let chat: TerminalInfo = c
        .request(methods::TERMINAL_CREATE, serde_json::json!({ "cwd": cwd, "kind": "agent", "agent": "claude", "chat": true }))
        .await
        .unwrap();
    let mut agent = None;
    for _ in 0..100 {
        let list: Vec<TerminalInfo> = c.request(methods::TERMINAL_LIST, ()).await.unwrap();
        agent = list.into_iter().find(|t| t.id == chat.id).and_then(|t| t.pid);
        if agent.is_some() {
            break;
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    let agent = nix::unistd::Pid::from_raw(agent.expect("the chat's agent never started") as i32);
    assert!(gone_within(agent, 8).await, "the idle agent still runs");
    let st: serde_json::Value = c.request(methods::CHAT_STATE, serde_json::json!({"id": chat.id})).await.unwrap();
    let last = st["items"].as_array().and_then(|i| i.last()).map(|i| (i["kind"].clone(), i["text"].clone()));
    assert_eq!(last, Some((serde_json::json!("system"), serde_json::json!("Resting after a day without messages; the next message wakes it"))));
}

/// A session of a project in `home`, with no agent.
async fn bare_session(home: &std::path::Path, c: &mut Client) -> moonlet_proto::types::Session {
    let repo = home.join("repo");
    std::fs::create_dir_all(&repo).unwrap();
    git_in(&repo, &["init", "-q", "-b", "main"]).unwrap();
    git_in(&repo, &["commit", "-q", "--allow-empty", "-m", "init"]).unwrap();
    let p: moonlet_proto::types::Project = c.request(methods::PROJECT_ADD, serde_json::json!({"path": repo})).await.unwrap();
    new_session(c, &p.id, "procs").await
}

/// The pid a test process wrote to `file`, waited for.
async fn pid_in(file: &std::path::Path) -> u32 {
    for _ in 0..100 {
        if let Some(pid) = std::fs::read_to_string(file).ok().and_then(|s| s.trim().parse().ok()) {
            return pid;
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    panic!("nothing wrote {}", file.display());
}

/// Waits until process `pid` goes by `name`: a shell's `$!` is its fork, under
/// the shell's own name, until that execs what it was told to run.
async fn until_named(pid: u32, name: &str) {
    for _ in 0..100 {
        if moonlet_core::process::name(pid).as_deref() == Some(name) {
            return;
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    panic!("process {pid} is {:?}, not {name}", moonlet_core::process::name(pid));
}

/// SIGKILLs a process the test started when the test ends, passed or not.
struct Reap(u32);

impl Drop for Reap {
    fn drop(&mut self) {
        let _ = nix::sys::signal::kill(nix::unistd::Pid::from_raw(self.0 as i32), nix::sys::signal::Signal::SIGKILL);
    }
}

/// X83: a terminal's job and what an agent started are listed by name with
/// what they belong to, and stopped by pid or all at once, leaving the tabs'
/// own processes.
#[tokio::test]
async fn a_sessions_processes_are_listed_by_name_and_stopped() {
    let d = fake_claude_daemon(FAKE_CLAUDE_WITH_SERVER).await;
    let mut c = d.client().await;
    let ws = bare_session(d.home.path(), &mut c).await;
    let shell = ["/bin/sh", "-c", "/usr/bin/tail -f /dev/null & echo $! > tail.pid; read line"];
    let tab: TerminalInfo = c
        .request(methods::TERMINAL_CREATE, serde_json::json!({"cwd": "", "session_id": ws.id, "kind": "run", "title": "dev", "command": shell}))
        .await
        .unwrap();
    let chat: TerminalInfo = c
        .request(methods::TERMINAL_CREATE, serde_json::json!({"cwd": "", "session_id": ws.id, "kind": "agent", "agent": "claude", "chat": true}))
        .await
        .unwrap();
    let _: serde_json::Value = c.request(methods::CHAT_SEND, serde_json::json!({"id": chat.id, "text": "start a server"})).await.unwrap();
    let worktree = std::path::Path::new(&ws.path);
    let (tail, server) = (pid_in(&worktree.join("tail.pid")).await, pid_in(&worktree.join("server.pid")).await);
    let _reap = (Reap(tail), Reap(server));

    let listed: serde_json::Value = c.request(methods::SESSION_PROCESSES, serde_json::json!({"id": ws.id})).await.unwrap();
    let entry = |pid: u32| {
        listed["processes"].as_array().unwrap().iter().find(|e| e["pid"] == pid).cloned().unwrap_or_else(|| panic!("{pid} not listed: {listed}"))
    };
    let t = entry(tail);
    assert_eq!(
        (&t["name"], &t["origin"], &t["tab"]),
        (&serde_json::json!("tail"), &serde_json::json!({"kind": "run", "id": tab.id, "title": "dev"}), &serde_json::json!(false))
    );
    assert!(t["started"].as_u64().is_some() && t["rss"].as_u64().is_some_and(|r| r > 0) && t["cpu_ms"].as_u64().is_some(), "{t}");
    let s = entry(server);
    assert_eq!(
        (&s["name"], &s["origin"]["kind"], &s["origin"]["id"], &s["tab"]),
        (&serde_json::json!("sleep"), &serde_json::json!("agent"), &serde_json::json!(chat.id), &serde_json::json!(false))
    );
    let own: Vec<serde_json::Value> = listed["processes"].as_array().unwrap().iter().filter(|e| e["tab"] == true).cloned().collect();
    assert_eq!(own.len(), 3, "the session's first shell, the Run tab's and the chat's agent: {listed}");
    // Names only: no argument of any process.
    assert!(!listed.to_string().contains("/dev/null"), "{listed}");

    let killed: serde_json::Value = c.request(methods::SESSION_KILL_PROCESSES, serde_json::json!({"id": ws.id, "pids": [tail]})).await.unwrap();
    assert_eq!(killed, serde_json::json!({"ended": [tail], "skipped": [], "gone": [], "still_running": []}));
    assert!(gone_within(nix::unistd::Pid::from_raw(tail as i32), 2).await, "tail outlived its stop");
    assert!(nix::sys::signal::kill(nix::unistd::Pid::from_raw(server as i32), None).is_ok(), "stopping tail stopped the server");

    // The server ignores SIGTERM: the call returns once SIGKILL ended it.
    let killed: serde_json::Value = c.request(methods::SESSION_KILL_PROCESSES, serde_json::json!({"id": ws.id})).await.unwrap();
    assert!(killed["ended"].as_array().unwrap().contains(&serde_json::json!(server)), "{killed}");
    assert!(gone_within(nix::unistd::Pid::from_raw(server as i32), 1).await, "the agent's server outlived Stop all");
    for e in own {
        let pid = nix::unistd::Pid::from_raw(e["pid"].as_i64().unwrap() as i32);
        assert!(nix::sys::signal::kill(pid, None).is_ok(), "Stop all stopped the tab's own {e}");
    }
}

/// X83: a process left to launchd working in the session's worktree is listed
/// apart, is not stopped with all, and is stopped by pid; a pid that is not
/// the session's is skipped.
#[tokio::test]
async fn leftovers_in_a_sessions_worktree_are_listed_apart_and_stopped_only_by_pid() {
    let d = TestDaemon::start().await;
    let mut c = d.client().await;
    let ws = bare_session(d.home.path(), &mut c).await;
    let out = Command::new("/bin/sh").args(["-c", "/bin/sleep 61 >/dev/null 2>&1 & echo $!"]).current_dir(&ws.path).output().unwrap();
    let orphan: u32 = String::from_utf8(out.stdout).unwrap().trim().parse().unwrap();
    let _reap = Reap(orphan);
    until_named(orphan, "sleep").await;
    // In the worktree too, but its parent is this test, not launchd.
    let mut outsider = Command::new("/bin/sleep").arg("62").current_dir(&ws.path).spawn().unwrap();
    let _reap_outsider = Reap(outsider.id());

    let listed: serde_json::Value = c.request(methods::SESSION_PROCESSES, serde_json::json!({"id": ws.id})).await.unwrap();
    let left: Vec<&serde_json::Value> = listed["leftovers"].as_array().unwrap().iter().filter(|e| e["pid"] == orphan).collect();
    assert_eq!(left.len(), 1, "{listed}");
    // Named by what it was left to on this host's system.
    let parent = if cfg!(target_os = "macos") { "launchd" } else { "init" };
    assert_eq!((&left[0]["name"], &left[0]["origin"]), (&serde_json::json!("sleep"), &serde_json::json!({"kind": "leftover", "parent": parent})));
    assert!(!listed["processes"].as_array().unwrap().iter().any(|e| e["pid"] == orphan), "{listed}");
    assert!(!listed.to_string().contains(&format!("\"pid\":{}", outsider.id())), "{listed}");

    let killed: serde_json::Value = c.request(methods::SESSION_KILL_PROCESSES, serde_json::json!({"id": ws.id})).await.unwrap();
    assert!(!killed["ended"].as_array().unwrap().contains(&serde_json::json!(orphan)), "{killed}");
    assert!(nix::sys::signal::kill(nix::unistd::Pid::from_raw(orphan as i32), None).is_ok(), "Stop all stopped a leftover");

    let killed: serde_json::Value =
        c.request(methods::SESSION_KILL_PROCESSES, serde_json::json!({"id": ws.id, "pids": [orphan, outsider.id()]})).await.unwrap();
    assert_eq!(killed, serde_json::json!({"ended": [orphan], "skipped": [outsider.id()], "gone": [], "still_running": []}));
    assert!(gone_within(nix::unistd::Pid::from_raw(orphan as i32), 2).await, "the leftover outlived its stop");
    assert!(outsider.try_wait().unwrap().is_none(), "a process not the session's was stopped");
    // Named again once it ended: gone, not someone else's.
    let killed: serde_json::Value = c.request(methods::SESSION_KILL_PROCESSES, serde_json::json!({"id": ws.id, "pids": [orphan]})).await.unwrap();
    assert_eq!(killed, serde_json::json!({"ended": [], "skipped": [], "gone": [orphan], "still_running": []}));
    outsider.kill().unwrap();
    outsider.wait().unwrap();
}

/// X83: a pid sent with the start it was listed with is stopped only while
/// that is its start: another start means the listed process has ended. The
/// start compared is the kernel's own (`start`), never the wall-clock
/// `started` shown, which moves with the clock on Linux.
#[tokio::test]
async fn a_pid_named_with_another_start_than_listed_is_left_alone() {
    let d = TestDaemon::start().await;
    let mut c = d.client().await;
    let ws = bare_session(d.home.path(), &mut c).await;
    let out = Command::new("/bin/sh").args(["-c", "/bin/sleep 63 >/dev/null 2>&1 & echo $!"]).current_dir(&ws.path).output().unwrap();
    let orphan: u32 = String::from_utf8(out.stdout).unwrap().trim().parse().unwrap();
    let _reap = Reap(orphan);
    let listed: serde_json::Value = c.request(methods::SESSION_PROCESSES, serde_json::json!({"id": ws.id})).await.unwrap();
    let row = listed["leftovers"].as_array().unwrap().iter().find(|e| e["pid"] == orphan).cloned().unwrap_or_else(|| panic!("{listed}"));
    let start = row["start"].as_u64().unwrap_or_else(|| panic!("no kernel start: {row}"));
    assert!(row["started"].is_u64(), "no start time to show: {row}");

    let other = serde_json::json!({"id": ws.id, "pids": [{"pid": orphan, "start": start + 1}]});
    let killed: serde_json::Value = c.request(methods::SESSION_KILL_PROCESSES, other).await.unwrap();
    assert_eq!(killed, serde_json::json!({"ended": [], "skipped": [], "gone": [orphan], "still_running": []}));
    assert!(nix::sys::signal::kill(nix::unistd::Pid::from_raw(orphan as i32), None).is_ok(), "a pid listed with another start was stopped");

    let same = serde_json::json!({"id": ws.id, "pids": [{"pid": orphan, "start": start}]});
    let killed: serde_json::Value = c.request(methods::SESSION_KILL_PROCESSES, same).await.unwrap();
    assert_eq!(killed, serde_json::json!({"ended": [orphan], "skipped": [], "gone": [], "still_running": []}));
    assert!(gone_within(nix::unistd::Pid::from_raw(orphan as i32), 2).await, "the leftover outlived its stop");
}

/// X83: a worker's link neither lists nor stops a session's processes; the
/// CLI, which an agent in the session runs, does.
#[tokio::test]
async fn a_workers_link_neither_lists_nor_stops_a_sessions_processes() {
    let d = TestDaemon::start().await;
    let mut c = d.client().await;
    let ws = bare_session(d.home.path(), &mut c).await;
    let mut worker = Client::connect(&d.socket, "moonletd-worker").await.unwrap();
    for method in [methods::SESSION_PROCESSES, methods::SESSION_KILL_PROCESSES] {
        let e = worker.request::<_, serde_json::Value>(method, serde_json::json!({"id": ws.id})).await.unwrap_err();
        assert_eq!(e.to_string(), "forbidden: only the moonlet app and the moonlet CLI manage a session's processes", "{method}");
    }
    let mut cli = Client::connect(&d.socket, "moonlet-cli").await.unwrap();
    let listed: serde_json::Value = cli.request(methods::SESSION_PROCESSES, serde_json::json!({"id": ws.id})).await.unwrap();
    assert!(listed["processes"].is_array(), "{listed}");
}

/// X95: a daemon started on a home whose design systems are still kept per
/// workspace moves them into the library. The account's first workspace
/// keeps a slug both use; the other's becomes `<slug>-2`, and its designs
/// follow it.
#[tokio::test]
async fn systems_kept_per_workspace_move_into_the_library_when_the_daemon_starts() {
    use moonlet_proto::types::Workspace;
    let mut d = fake_claude_daemon(FAKE_CLAUDE).await;
    let mut c = d.client().await;
    let first: Workspace = c.request(methods::WORKSPACE_CREATE, serde_json::json!({"name": "Acme app", "color": "clay"})).await.unwrap();
    let second: Workspace = c.request(methods::WORKSPACE_CREATE, serde_json::json!({"name": "Acme site", "color": "clay"})).await.unwrap();
    drop(c);
    // The old layout is written with the daemon stopped, as an older
    // version left it: a running one moves design folders as it follows
    // its workspaces.
    d.stop();
    let design = d.home.path().join(".moonlet/design");
    for ws in [&first.id, &second.id] {
        let dir = design.join(ws).join("systems/acme-web");
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("config.toml"), "name = \"Acme web\"\ncreated_at = 1\n").unwrap();
        std::fs::write(dir.join("styles.css"), format!("/* {} */\n", if ws == &first.id { "app" } else { "site" })).unwrap();
    }
    let pricing = design.join(&second.id).join("designs/pricing");
    std::fs::create_dir_all(pricing.join("pages")).unwrap();
    std::fs::write(pricing.join("design.toml"), "name = \"Pricing\"\nsystem = \"acme-web\"\n").unwrap();

    d.start_again().await;

    let mut c = d.client().await;
    let systems: Vec<serde_json::Value> = c.request(methods::DESIGN_SYSTEMS, serde_json::json!({"workspace": second.id})).await.unwrap();
    let names: Vec<(&str, &str)> = systems.iter().map(|s| (s["slug"].as_str().unwrap(), s["name"].as_str().unwrap())).collect();
    assert_eq!(names, vec![("acme-web", "Acme web"), ("acme-web-2", "Acme web 2")]);
    assert_eq!(std::fs::read_to_string(design.join("library/systems/acme-web/styles.css")).unwrap(), "/* app */\n");
    assert_eq!(std::fs::read_to_string(design.join("library/systems/acme-web-2/styles.css")).unwrap(), "/* site */\n");
    let designs: Vec<serde_json::Value> = c.request(methods::DESIGN_LIST, serde_json::json!({"workspace": second.id})).await.unwrap();
    assert_eq!(designs[0]["system"], "acme-web-2");
    assert!(!design.join(&second.id).join("systems").exists());
}

/// Fake Claude Code that also notes the Claude profile it runs in (X33).
const FAKE_CLAUDE_PROFILE: &str = r#"#!/bin/sh
echo "${CLAUDE_CONFIG_DIR:-default}" >> claude-profile
while IFS= read -r line; do
  case "$line" in
    *'"subtype":"initialize"'*) echo '{"type":"system","subtype":"init","session_id":"s1","model":"fake"}' ;;
    *'"type":"user"'*) echo '{"type":"result","subtype":"success","is_error":false,"total_cost_usd":0,"usage":{"input_tokens":1,"output_tokens":1}}' ;;
  esac
done
"#;

/// X95: a library system has no workspace, so its sync agent runs in the
/// Claude profile of the workspace whose sections hold its first source
/// project, whichever workspace it was made from; with no workspace holding
/// that project, in the default profile.
#[tokio::test]
async fn a_systems_sync_agent_runs_in_the_profile_of_its_first_sources_workspace() {
    use moonlet_proto::types::{ClaudeProfile, Project, Section, Workspace};
    let d = fake_claude_daemon(FAKE_CLAUDE_PROFILE).await;
    let repo = |name: &str| {
        let repo = d.home.path().join(name);
        std::fs::create_dir_all(repo.join("src")).unwrap();
        std::fs::write(repo.join("src/ui.tsx"), "export const Button = () => null;\n").unwrap();
        for args in [vec!["init", "-q", "-b", "main"], vec!["add", "-A"], vec!["-c", "user.name=t", "-c", "user.email=t@t", "commit", "-q", "-m", "init"]] {
            assert!(Command::new("git").args(&args).current_dir(&repo).output().unwrap().status.success());
        }
        repo
    };
    let (web, loose) = (repo("acme-web"), repo("loose"));
    let mut c = d.client().await;
    let work = d.home.path().join("claude-work");
    let profile: ClaudeProfile = c.request(methods::PROFILE_CREATE, serde_json::json!({"name": "Work", "path": work})).await.unwrap();
    let app: Workspace = c
        .request(methods::WORKSPACE_CREATE, serde_json::json!({"name": "Acme app", "color": "clay", "claude_profile": profile.id}))
        .await
        .unwrap();
    let site: Workspace = c.request(methods::WORKSPACE_CREATE, serde_json::json!({"name": "Acme site", "color": "blue"})).await.unwrap();
    let section: Section = c.request(methods::SECTION_CREATE, serde_json::json!({"workspace_id": app.id, "name": "Acme"})).await.unwrap();
    let web: Project = c.request(methods::SECTION_ADD_PROJECT, serde_json::json!({"id": section.id, "path": web})).await.unwrap();
    let loose: Project = c.request(methods::PROJECT_ADD, serde_json::json!({"path": loose})).await.unwrap();

    for (name, project) in [("Acme web", &web.id), ("Loose", &loose.id)] {
        let created: serde_json::Value = c
            .request(methods::DESIGN_SYSTEM_CREATE, serde_json::json!({"workspace": site.id, "name": name, "sources": [{"project": project}]}))
            .await
            .unwrap();
        assert_eq!(created["agent_error"], serde_json::Value::Null);
    }

    let library = d.home.path().join(".moonlet/design/library/systems");
    let profile_of = |slug: &str| {
        let file = library.join(slug).join("claude-profile");
        move || std::fs::read_to_string(&file).unwrap_or_default()
    };
    let (acme, other) = (profile_of("acme-web"), profile_of("loose"));
    for _ in 0..100 {
        if !acme().is_empty() && !other().is_empty() {
            break;
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    assert_eq!(acme(), format!("{}\n", profile.path));
    assert_eq!(other(), "default\n");
}

/// X95: a system the move into the library renames (its slug taken there)
/// is followed by the session designs of its workspace's open sessions, so
/// their Update compares with the system they were made from.
#[tokio::test]
async fn an_open_sessions_design_follows_its_system_renamed_by_the_move_into_the_library() {
    let mut d = fake_claude_daemon(FAKE_CLAUDE).await;
    let mut c = d.client().await;
    let (ws, _, session) = workspace_with_session(&d, &mut c, &[]).await;
    let _: serde_json::Value = c
        .request(methods::DESIGN_CREATE, serde_json::json!({"workspace": ws, "session": session.id, "name": "Settings page", "system": "moonlet-desktop", "brief": "b"}))
        .await
        .unwrap();
    drop(c);
    // As before X95: the system kept in its workspace's folder, while the
    // library already holds another one of that slug.
    let design = d.home.path().join(".moonlet/design");
    std::fs::create_dir_all(design.join(&ws).join(".records")).unwrap();
    std::fs::create_dir_all(design.join(&ws).join("systems")).unwrap();
    std::fs::rename(design.join("library/systems/moonlet-desktop"), design.join(&ws).join("systems/moonlet-desktop")).unwrap();
    std::fs::rename(design.join("library/.records/moonlet-desktop.toml"), design.join(&ws).join(".records/moonlet-desktop.toml")).unwrap();
    std::fs::create_dir_all(design.join("library/systems/moonlet-desktop")).unwrap();
    std::fs::write(design.join("library/systems/moonlet-desktop/config.toml"), "name = \"moonlet desktop\"\ncreated_at = 1\n").unwrap();

    d.restart().await;

    let mut c = d.client().await;
    let designs: Vec<serde_json::Value> = c.request(methods::DESIGN_LIST, serde_json::json!({"workspace": ws})).await.unwrap();
    let ours = designs.iter().find(|d| d["kind"] == "session").expect("the session's design");
    assert_eq!((&ours["slug"], &ours["system"]), (&serde_json::json!("settings-page"), &serde_json::json!("moonlet-desktop-2")));
}

/// Each design `design.list` gives a workspace, by slug, and whether it is
/// shared (X95).
async fn shared_listing(c: &mut Client, ws: String) -> Vec<(String, bool)> {
    let list: Vec<serde_json::Value> = c.request(methods::DESIGN_LIST, serde_json::json!({"workspace": ws})).await.unwrap();
    list.into_iter().map(|d| (d["slug"].as_str().unwrap().to_string(), d["shared"].as_bool().unwrap_or(false))).collect()
}

/// X95: a workspace design shared with every workspace moves into the
/// library: every workspace lists it as shared, and only the app shares
/// it. Stopping sharing it moves it into the workspace the user is in.
#[tokio::test]
async fn a_design_shared_with_every_workspace_is_listed_in_each_and_stopping_moves_it_into_one() {
    let d = fake_claude_daemon(FAKE_CLAUDE).await;
    let mut c = d.client().await;
    let app = workspace_with_system(&d, &mut c).await;
    let site: moonlet_proto::types::Workspace = c.request(methods::WORKSPACE_CREATE, serde_json::json!({"name": "Acme site", "color": "blue"})).await.unwrap();
    let _: serde_json::Value = c
        .request(methods::DESIGN_CREATE, serde_json::json!({"workspace": app, "name": "Pricing", "system": "moonlet-desktop", "brief": "b"}))
        .await
        .unwrap();

    let mut cli = Client::connect(&d.socket, "moonlet-cli").await.unwrap();
    let refused = cli.request::<_, serde_json::Value>(methods::DESIGN_SHARE, serde_json::json!({"workspace": app, "slug": "pricing"})).await;
    assert!(refused.as_ref().is_err_and(|e| e.to_string().starts_with("forbidden")), "{refused:?}");

    let mut c = d.app().await;
    // Refused while its agent works on its first message.
    let mut shared = Err(anyhow::anyhow!("not tried"));
    for _ in 0..100 {
        shared = c.request::<_, String>(methods::DESIGN_SHARE, serde_json::json!({"workspace": app, "slug": "pricing"})).await;
        if !shared.as_ref().is_err_and(|e| e.to_string().starts_with("busy")) {
            break;
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    let shared = shared.unwrap();
    assert_eq!(shared, "pricing");
    assert_eq!(shared_listing(&mut c, app.clone()).await, vec![("pricing".to_string(), true)]);
    assert_eq!(shared_listing(&mut c, site.id.clone()).await, vec![("pricing".to_string(), true)]);
    std::fs::write(d.home.path().join(".moonlet/design/library/designs/pricing/pages/index.html"), "<p>plans</p>\n").unwrap();
    let page: serde_json::Value = c
        .request(methods::DESIGN_FILE, serde_json::json!({"workspace": "library", "path": "designs/pricing/pages/index.html"}))
        .await
        .unwrap();
    assert_eq!(page["content_type"], "text/html; charset=utf-8");

    let back: String = c.request(methods::DESIGN_UNSHARE, serde_json::json!({"workspace": "library", "slug": "pricing", "into": site.id})).await.unwrap();
    assert_eq!(back, "pricing");
    assert_eq!(shared_listing(&mut c, app.clone()).await, vec![]);
    assert_eq!(shared_listing(&mut c, site.id.clone()).await, vec![("pricing".to_string(), false)]);
}

/// X95: Build it on a shared design starts the session in the workspace the
/// user is in, on one of that workspace's projects; the design is copied
/// into its worktree as a workspace design's is.
#[tokio::test]
async fn a_shared_design_is_built_in_a_session_of_the_workspace_the_user_is_in() {
    use moonlet_proto::types::Session;
    let d = fake_claude_daemon(FAKE_CLAUDE).await;
    let mut c = d.client().await;
    let (ws, project, _) = workspace_with_session(&d, &mut c, &[]).await;
    let _: serde_json::Value = d
        .app()
        .await
        .request(methods::DESIGN_CREATE, serde_json::json!({"workspace": "library", "name": "Pricing", "system": "moonlet-desktop", "brief": "b"}))
        .await
        .unwrap();
    let page = d.home.path().join(".moonlet/design/library/designs/pricing/pages/index.html");
    std::fs::write(&page, "<link rel=\"stylesheet\" href=\"../../../systems/moonlet-desktop/styles.css\">\n<body data-mid=\"m1\">plans</body>\n").unwrap();
    let create = |workspace: Option<&str>| {
        serde_json::json!({
            "project_id": project.id, "name": "Build pricing", "workspace_id": workspace, "agent": "none",
            "design": {"workspace": "library", "slug": "pricing", "pages": ["index"]}
        })
    };

    let refused = c.request::<_, Session>(methods::SESSION_CREATE, create(None)).await;
    assert_eq!(refused.unwrap_err().to_string(), "invalid_params: a session building a shared design names its workspace");

    let session: Session = c.request(methods::SESSION_CREATE, create(Some(&ws))).await.unwrap();
    assert_eq!(session.workspace_id.as_deref(), Some(ws.as_str()));
    assert_eq!(
        std::fs::read_to_string(std::path::Path::new(&session.path).join("docs/design/pricing/pages/index.html")).unwrap(),
        "<link rel=\"stylesheet\" href=\"../system/styles.css\">\n<body data-mid=\"m1\">plans</body>\n"
    );
}

/// X95: a shared design's agent runs in the Claude profile of the
/// workspace that holds its design system's first source project.
#[tokio::test]
async fn a_shared_designs_agent_runs_in_the_profile_of_its_systems_first_sources_workspace() {
    use moonlet_proto::types::{ClaudeProfile, Project, Section, Workspace};
    let d = fake_claude_daemon(FAKE_CLAUDE_PROFILE).await;
    let repo = d.home.path().join("acme-web");
    std::fs::create_dir_all(repo.join("src")).unwrap();
    std::fs::write(repo.join("src/ui.tsx"), "export const Button = () => null;\n").unwrap();
    for args in [vec!["init", "-q", "-b", "main"], vec!["add", "-A"], vec!["-c", "user.name=t", "-c", "user.email=t@t", "commit", "-q", "-m", "init"]] {
        assert!(Command::new("git").args(&args).current_dir(&repo).output().unwrap().status.success());
    }
    let mut c = d.client().await;
    let profile: ClaudeProfile = c
        .request(methods::PROFILE_CREATE, serde_json::json!({"name": "Work", "path": d.home.path().join("claude-work")}))
        .await
        .unwrap();
    let app: Workspace = c
        .request(methods::WORKSPACE_CREATE, serde_json::json!({"name": "Acme app", "color": "clay", "claude_profile": profile.id}))
        .await
        .unwrap();
    let section: Section = c.request(methods::SECTION_CREATE, serde_json::json!({"workspace_id": app.id, "name": "Acme"})).await.unwrap();
    let web: Project = c.request(methods::SECTION_ADD_PROJECT, serde_json::json!({"id": section.id, "path": repo})).await.unwrap();
    let _: serde_json::Value = c
        .request(methods::DESIGN_SYSTEM_CREATE, serde_json::json!({"workspace": app.id, "name": "Acme web", "sources": [{"project": web.id}], "agent": false}))
        .await
        .unwrap();

    let _: serde_json::Value = d
        .app()
        .await
        .request(methods::DESIGN_CREATE, serde_json::json!({"workspace": "library", "name": "Pricing", "system": "acme-web", "brief": "b"}))
        .await
        .unwrap();

    let file = d.home.path().join(".moonlet/design/library/designs/pricing/claude-profile");
    let seen = until_contains(|| std::fs::read_to_string(&file).unwrap_or_default(), "\n").await;
    assert_eq!(seen, format!("{}\n", profile.path));
}

/// X95: a design whose agent is working is neither shared nor moved: its
/// agent works in its folder.
#[tokio::test]
async fn a_design_whose_agent_works_is_not_shared() {
    // Takes its first message and never ends the turn.
    const WORKING: &str = r#"#!/bin/sh
while IFS= read -r line; do
  case "$line" in
    *'"subtype":"initialize"'*) echo '{"type":"system","subtype":"init","session_id":"s1","model":"fake"}' ;;
  esac
done
"#;
    let d = fake_claude_daemon(WORKING).await;
    let mut c = d.client().await;
    let ws = workspace_with_system(&d, &mut c).await;
    let _: serde_json::Value = c
        .request(methods::DESIGN_CREATE, serde_json::json!({"workspace": ws, "name": "Pricing", "system": "moonlet-desktop", "brief": "b"}))
        .await
        .unwrap();
    let mut app = d.app().await;
    let mut refused = String::new();
    for _ in 0..50 {
        refused = match app.request::<_, String>(methods::DESIGN_SHARE, serde_json::json!({"workspace": ws, "slug": "pricing"})).await {
            Ok(slug) => format!("shared as {slug}"),
            Err(e) => e.to_string(),
        };
        if refused.starts_with("busy") {
            break;
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    assert_eq!(refused, "busy: its agent is working: try again when it is done");
    assert_eq!(shared_listing(&mut c, ws).await, vec![("pricing".to_string(), false)]);
}

/// X95: a design is made in the library only by the app; an agent's CLI
/// could otherwise put its work in every workspace without Share.
#[tokio::test]
async fn only_the_app_makes_a_design_in_the_library() {
    let d = fake_claude_daemon(FAKE_CLAUDE).await;
    let mut c = d.client().await;
    workspace_with_system(&d, &mut c).await;
    let mut cli = Client::connect(&d.socket, "moonlet-cli").await.unwrap();
    let refused = cli
        .request::<_, serde_json::Value>(methods::DESIGN_CREATE, serde_json::json!({"workspace": "library", "name": "Pricing", "system": "moonlet-desktop", "brief": "b"}))
        .await;
    assert_eq!(refused.unwrap_err().to_string(), "forbidden: only the moonlet app manages a shared design");
}

/// X99: `design.standalone` gives a design's page as one file, its design
/// system's styles and its own assets inlined, and lists what it could not
/// read; nothing outside the design's files is ever read into it.
#[tokio::test]
async fn a_designs_page_comes_as_one_file_with_its_styles_and_assets_inlined() {
    let d = fake_claude_daemon(FAKE_CLAUDE).await;
    let mut c = d.client().await;
    let ws = workspace_with_system(&d, &mut c).await;
    let _: serde_json::Value = c
        .request(methods::DESIGN_CREATE, serde_json::json!({"workspace": ws, "name": "Settings page", "system": "moonlet-desktop", "brief": "b"}))
        .await
        .unwrap();
    let design = d.home.path().join(".moonlet/design").join(&ws).join("designs/settings-page");
    std::fs::create_dir_all(design.join("assets")).unwrap();
    std::fs::write(design.join("assets/logo.png"), [1u8, 2, 3]).unwrap();
    std::fs::write(d.home.path().join(".moonlet/design/library/systems/moonlet-desktop/styles.css"), ".btn { color: red; }").unwrap();
    std::fs::write(
        design.join("pages/index.html"),
        "<link rel=\"stylesheet\" href=\"../../../systems/moonlet-desktop/styles.css\"><img src=\"../assets/logo.png\"><img src=\"../../../../git.toml\">",
    )
    .unwrap();
    let page: serde_json::Value = c
        .request(methods::DESIGN_STANDALONE, serde_json::json!({"workspace": ws, "path": "designs/settings-page/pages/index.html"}))
        .await
        .unwrap();
    assert_eq!(
        page,
        serde_json::json!({
            "html": "<style>.btn { color: red; }</style><img src=\"data:image/png;base64,AQID\"><img src=\"../../../../git.toml\">",
            "missing": ["../../../../git.toml"],
        })
    );
    let gone = c
        .request::<_, serde_json::Value>(methods::DESIGN_STANDALONE, serde_json::json!({"workspace": ws, "path": "designs/settings-page/pages/gone.html"}))
        .await;
    assert!(gone.is_err());
}

/// X99: `design.standalone` gives a snapshot's page as the snapshot has it,
/// on the path the canvas frames it at (`designs/<slug>@<n>/…`).
#[tokio::test]
async fn a_snapshots_page_comes_as_one_file_as_the_snapshot_has_it() {
    let d = fake_claude_daemon(WRITING_CLAUDE).await;
    let mut c = d.client().await;
    let ws = workspace_with_system(&d, &mut c).await;
    let created: serde_json::Value = c
        .request(methods::DESIGN_CREATE, serde_json::json!({"workspace": ws, "name": "Settings page", "system": "moonlet-desktop", "brief": "b"}))
        .await
        .unwrap();
    history_of(&mut c, &ws, 1).await;
    let _: serde_json::Value = c.request(methods::CHAT_SEND, serde_json::json!({"id": created["agent"], "text": "Again"})).await.unwrap();
    history_of(&mut c, &ws, 2).await;
    let page: serde_json::Value = c
        .request(methods::DESIGN_STANDALONE, serde_json::json!({"workspace": ws, "path": "designs/settings-page@1/pages/index.html"}))
        .await
        .unwrap();
    assert_eq!(page, serde_json::json!({"html": "<body data-mid=\"m1\"><p data-mid=\"m2\">turn 1</p></body>\n", "missing": []}));
}

/// X99: `design.standalone` reaches a session design's page by its session
/// alone, as `design.file` does, its assets inlined from the worktree.
#[tokio::test]
async fn a_session_designs_page_comes_as_one_file_by_its_session_alone() {
    let d = fake_claude_daemon(FAKE_CLAUDE).await;
    let mut c = d.client().await;
    let (ws, project, _) = workspace_with_session(&d, &mut c, &[]).await;
    let session: moonlet_proto::types::Session = c
        .request(methods::SESSION_CREATE, serde_json::json!({"project_id": project.id, "name": "Settings page", "agent": "claude", "workspace_id": ws}))
        .await
        .unwrap();
    let _: serde_json::Value = c
        .request(
            methods::DESIGN_CREATE,
            serde_json::json!({"workspace": ws, "session": session.id, "name": "Settings page", "system": "moonlet-desktop", "brief": "b"}),
        )
        .await
        .unwrap();
    let dir = std::path::PathBuf::from(&session.path).join("docs/design/settings-page");
    std::fs::create_dir_all(dir.join("assets")).unwrap();
    std::fs::write(dir.join("assets/logo.png"), [1u8, 2, 3]).unwrap();
    std::fs::write(dir.join("pages/index.html"), "<img src=\"../assets/logo.png\">").unwrap();
    let page: serde_json::Value = c
        .request(methods::DESIGN_STANDALONE, serde_json::json!({"session": session.id, "path": "settings-page/pages/index.html"}))
        .await
        .unwrap();
    assert_eq!(page, serde_json::json!({"html": "<img src=\"data:image/png;base64,AQID\">", "missing": []}));
}

/// A `claude` that notes its pid in `claude.pid` and holds a turn whose
/// message says `HOLD-NOW` until a file `release` is in its folder.
const HOLDING_CLAUDE: &str = r#"#!/bin/sh
wait_for() { i=0; while [ ! -f "$1" ] && [ $i -lt 600 ]; do sleep 0.05; i=$((i+1)); done; }
echo $$ > claude.pid
while IFS= read -r line; do
  case "$line" in
    *'"subtype":"initialize"'*) echo '{"type":"system","subtype":"init","session_id":"s1","model":"fake"}' ;;
    *'"type":"user"'*) case "$line" in *'HOLD-NOW'*) wait_for release; rm -f release ;; esac
      echo '{"type":"result","subtype":"success","is_error":false,"total_cost_usd":0,"usage":{"input_tokens":1,"output_tokens":1}}' ;;
  esac
done
"#;

/// X73: while a chat is in the middle of a turn, the Mac does not idle
/// sleep; the hold ends with the turn, with its agent's process, or as soon
/// as "Keep this Mac awake while agents work" is turned off, which this
/// host keeps in `power.toml`. What the Mac would do with its power
/// assertion is written down rather than done: a test never keeps this
/// machine awake.
#[tokio::test]
async fn the_mac_is_kept_awake_while_a_chat_is_in_the_middle_of_a_turn() {
    use moonlet_proto::types::Session;
    let log = tempfile::tempdir().unwrap();
    let awake = log.path().join("awake");
    let d = fake_claude_daemon_with(HOLDING_CLAUDE, vec![("MOONLET_TEST_AWAKE_LOG".into(), awake.display().to_string())]).await;
    let read = || std::fs::read_to_string(&awake).unwrap_or_default();
    let mut c = d.client().await;
    let (ws, project, _) = workspace_with_session(&d, &mut c, &[]).await;
    let session: Session = c
        .request(methods::SESSION_CREATE, serde_json::json!({"project_id": project.id, "name": "Checkout", "agent": "claude", "workspace_id": ws}))
        .await
        .unwrap();
    let worktree = std::path::PathBuf::from(&session.path);
    let terminals: Vec<TerminalInfo> = c.request(methods::TERMINAL_LIST, ()).await.unwrap();
    let chat = terminals.iter().find(|t| t.chat && t.session_id.as_deref() == Some(session.id.as_str())).expect("the session's chat").id;
    let send = async |c: &mut Client| {
        let _: serde_json::Value = c.request(methods::CHAT_SEND, serde_json::json!({"id": chat, "text": "HOLD-NOW fix the cart"})).await.unwrap();
    };
    let until = async |want: &str| {
        for _ in 0..100 {
            if read() == want {
                break;
            }
            tokio::time::sleep(Duration::from_millis(100)).await;
        }
        assert_eq!(read(), want);
    };
    // An idle chat holds nothing.
    tokio::time::sleep(Duration::from_millis(300)).await;
    assert_eq!(read(), "");

    // A turn starts: held; it ends: released.
    send(&mut c).await;
    until("hold\n").await;
    std::fs::write(worktree.join("release"), "").unwrap();
    turn_over(&mut c, chat.into()).await;
    until("hold\nrelease\n").await;

    // Turned off mid-turn: released at once; on again: held again.
    send(&mut c).await;
    until("hold\nrelease\nhold\n").await;
    let off: serde_json::Value = c.request(methods::POWER_SET_SETTINGS, serde_json::json!({"keep_awake": false})).await.unwrap();
    assert_eq!(off, serde_json::json!({"keep_awake": false}));
    until("hold\nrelease\nhold\nrelease\n").await;
    assert_eq!(std::fs::read_to_string(d.home.path().join(".moonlet/power.toml")).unwrap(), "keep_awake = false\n");
    let saved: serde_json::Value = c.request(methods::POWER_SETTINGS, serde_json::json!({})).await.unwrap();
    assert_eq!(saved, serde_json::json!({"keep_awake": false}));
    let _: serde_json::Value = c.request(methods::POWER_SET_SETTINGS, serde_json::json!({"keep_awake": true})).await.unwrap();
    until("hold\nrelease\nhold\nrelease\nhold\n").await;

    // Its agent's process dies mid-turn: released.
    let pid: i32 = std::fs::read_to_string(worktree.join("claude.pid")).unwrap().trim().parse().unwrap();
    nix::sys::signal::kill(nix::unistd::Pid::from_raw(pid), nix::sys::signal::Signal::SIGKILL).unwrap();
    until("hold\nrelease\nhold\nrelease\nhold\nrelease\n").await;
}

/// Audit 2026-11-15: a local connection that proves nothing is not the app,
/// whatever client name it gives. It reaches what the `moonlet` CLI calls
/// and nothing else: not `daemon.upgrade`, a terminal it did not make, nor
/// another host's sessions, and it hears none of the daemon's events.
#[tokio::test]
async fn a_local_connection_that_proves_nothing_reaches_only_what_the_cli_does() {
    let d = TestDaemon::start().await;
    let mut app = d.client().await;
    let ws = bare_session(d.home.path(), &mut app).await;
    let mut other = Client::connect(&d.socket, "moonlet-helper").await.unwrap();
    let term: TerminalInfo = app
        .request(
            methods::TERMINAL_CREATE,
            TerminalCreate { cwd: d.home.path().display().to_string(), command: vec!["/bin/sh".into()], cols: 60, rows: 15, ..Default::default() },
        )
        .await
        .unwrap();
    for (method, params) in [
        (methods::DAEMON_UPGRADE, serde_json::json!({"binary": "/nonexistent/moonletd"})),
        (methods::TERMINAL_ATTACH, serde_json::json!({"id": term.id})),
        ("session.forward", serde_json::json!({"session": ws.id, "method": "session.list", "params": {}})),
        ("session.attach", serde_json::json!({"session": ws.id, "terminal": term.id})),
        ("session.continue_here", serde_json::json!({"session": ws.id})),
        ("git.set_settings", serde_json::json!({})),
    ] {
        let e = other.request::<_, serde_json::Value>(method, params).await.unwrap_err();
        assert_eq!(e.to_string(), "forbidden: only the moonlet app does that", "{method}");
    }
    // What the CLI calls still works under any name, typing into this
    // host's terminals with `moonlet pane run` included.
    let typed: bool = other
        .request(methods::TERMINAL_WRITE, serde_json::json!({"id": term.id, "data": "echo typed\r"}))
        .await
        .unwrap();
    assert!(typed);
    let listed: Vec<serde_json::Value> = other.request(methods::SESSION_LIST, serde_json::json!({})).await.unwrap();
    assert!(listed.iter().any(|s| s["id"] == ws.id.as_str()), "{listed:?}");

    // The app's new terminal is an event for the app, not for this one.
    let made: TerminalInfo = app
        .request(
            methods::TERMINAL_CREATE,
            TerminalCreate { cwd: d.home.path().display().to_string(), command: vec!["/bin/sh".into()], cols: 60, rows: 15, ..Default::default() },
        )
        .await
        .unwrap();
    tokio::time::timeout(Duration::from_secs(10), async {
        loop {
            match app.next_frame().await.unwrap() {
                Some(Frame::Json(Message::Event { name, data })) if name == methods::EV_TERMINAL_CREATED && data["id"] == made.id => break,
                Some(_) => {}
                None => panic!("the app's connection ended"),
            }
        }
    })
    .await
    .expect("the app never heard of its terminal");
    let heard: Vec<String> = std::mem::take(&mut other.backlog)
        .into_iter()
        .filter_map(|f| match f {
            Frame::Json(Message::Event { name, .. }) => Some(name),
            _ => None,
        })
        .collect();
    assert_eq!(heard, Vec::<String>::new());
    let late = tokio::time::timeout(Duration::from_secs(1), other.next_frame()).await;
    assert!(late.is_err(), "it heard {late:?}");
}

/// Audit 2026-11-15: a member's daemon sends packs only over the tailnet.
/// On the local socket, a connection that says it is one is not, and a
/// pack from it ends the connection.
#[tokio::test]
async fn a_local_connection_named_as_a_worker_sends_no_pack() {
    let d = TestDaemon::start().await;
    let mut posing = Client::connect(&d.socket, "moonletd-worker").await.unwrap();
    posing.send(&Frame::Pack { transfer: 1, data: vec![1, 2, 3] }).await.unwrap();
    let answer = tokio::time::timeout(Duration::from_secs(5), posing.next_frame()).await.expect("no answer").unwrap();
    let Some(Frame::Json(Message::Response { id: 0, error: Some(e), .. })) = answer else { panic!("{answer:?}") };
    assert_eq!((e.code.as_str(), e.message.as_str()), ("forbidden", "only a worker sends packs"));
}

/// X114: a fake `claude` that writes a plan when asked, as Claude's
/// `ExitPlanMode` call with its plan file, and records every user message.
const FAKE_PLANNER: &str = r##"#!/bin/sh
while IFS= read -r line; do
  case "$line" in
    *'"subtype":"initialize"'*) echo '{"type":"system","subtype":"init","session_id":"s1","model":"fake"}' ;;
    *'"type":"user"'*) echo "$line" >> claude-user
      case "$line" in *'propose a plan'*)
        printf '%s\n' '{"type":"assistant","message":{"id":"m1","content":[{"type":"tool_use","id":"t1","name":"ExitPlanMode","input":{"plan":"# Search for the product list\n\nAdd a search box.","planFilePath":"/Users/me/.claude/plans/search-plan.md"}}]}}' ;;
      esac
      echo '{"type":"result","subtype":"success","is_error":false,"total_cost_usd":0,"usage":{"input_tokens":1,"output_tokens":1}}' ;;
  esac
done
"##;

/// X114: the artifacts of `ws`, waited for until `f` holds.
async fn artifacts_until(c: &mut Client, ws: &str, f: impl Fn(&[moonlet_proto::types::ArtifactInfo]) -> bool) -> Vec<moonlet_proto::types::ArtifactInfo> {
    for _ in 0..100 {
        let list: Vec<moonlet_proto::types::ArtifactInfo> = c.request(methods::ARTIFACT_LIST, serde_json::json!({"workspace": ws})).await.unwrap();
        if f(&list) {
            return list;
        }
        tokio::time::sleep(std::time::Duration::from_millis(50)).await;
    }
    panic!("the artifacts never got there");
}

/// X114: a plan a session's agent proposes is listed as an artifact of the
/// session's workspace, named after the session; it is read with its
/// versions, renamed and edited by hand by the app alone, and an edit is
/// told to its chat with the next message.
#[tokio::test]
async fn a_plan_a_sessions_agent_proposes_is_an_artifact_the_app_renames_and_edits() {
    use moonlet_proto::types::{ArtifactText, Session};
    let d = fake_claude_daemon(FAKE_PLANNER).await;
    let mut c = d.client().await;
    let (ws, project, _) = workspace_with_session(&d, &mut c, &[]).await;
    let session: Session = c
        .request(methods::SESSION_CREATE, serde_json::json!({"project_id": project.id, "name": "Add search to the product list", "agent": "claude", "workspace_id": ws}))
        .await
        .unwrap();
    let chat = session.terminals[0];
    let _: serde_json::Value = c.request(methods::CHAT_SEND, serde_json::json!({"id": chat, "text": "propose a plan"})).await.unwrap();

    let id = format!("plan:{}:search-plan", session.id);
    let list = artifacts_until(&mut c, &ws, |l| l.iter().any(|a| a.id == id)).await;
    let plan = list.iter().find(|a| a.id == id).unwrap();
    assert_eq!((plan.kind.as_str(), plan.name.as_str(), plan.version), ("plan", "Add search to the product list", Some(1)));
    assert_eq!((plan.home.workspace.as_deref(), plan.home.session.as_deref(), plan.home.project.as_deref(), plan.home.archived), (Some(ws.as_str()), Some(session.id.as_str()), Some(project.id.as_str()), false));

    // Nobody answered it: the turn ended with the call closed, which is no approval.
    let read: ArtifactText = c.request(methods::ARTIFACT_READ, serde_json::json!({"id": id})).await.unwrap();
    assert_eq!(read.text.as_deref(), Some("# Search for the product list\n\nAdd a search box.\n"));
    assert_eq!(read.versions.iter().map(|v| (v.n, v.state.as_str())).collect::<Vec<_>>(), [(1, "pending")]);

    // It follows the session's renames until it is renamed itself.
    let _: serde_json::Value = c.request(methods::SESSION_UPDATE, serde_json::json!({"id": session.id, "name": "Product search"})).await.unwrap();
    artifacts_until(&mut c, &ws, |l| l.iter().any(|a| a.id == id && a.name == "Product search")).await;

    // An agent's CLI may neither rename nor edit it.
    let mut cli = Client::connect(&d.socket, "moonlet-cli").await.unwrap();
    for (method, params) in [(methods::ARTIFACT_RENAME, serde_json::json!({"id": id, "name": "Mine"})), (methods::ARTIFACT_EDIT, serde_json::json!({"id": id, "text": "x"}))] {
        let refused = cli.request::<_, serde_json::Value>(method, params).await;
        assert!(refused.is_err(), "{method}: {refused:?}");
    }

    let _: serde_json::Value = c.request(methods::ARTIFACT_RENAME, serde_json::json!({"id": id, "name": "Search plan"})).await.unwrap();
    let v: Option<u32> = c.request(methods::ARTIFACT_EDIT, serde_json::json!({"id": id, "text": "# Search for the product list\n\nAdd a search box.\nShow a count."})).await.unwrap();
    assert_eq!(v, Some(2));
    let list = artifacts_until(&mut c, &ws, |l| l.iter().any(|a| a.id == id && a.version == Some(2))).await;
    assert_eq!(list.iter().find(|a| a.id == id).unwrap().name, "Search plan");

    // The chat hears of the edit before its next message.
    let _: serde_json::Value = c.request(methods::CHAT_SEND, serde_json::json!({"id": chat, "text": "go on"})).await.unwrap();
    let worktree = std::path::PathBuf::from(&session.path);
    let told = d.home.path().join(".moonlet/artifacts/plans").join(&session.id).join("search-plan/v2.md");
    let mut heard = String::new();
    for _ in 0..100 {
        heard = std::fs::read_to_string(worktree.join("claude-user")).unwrap_or_default();
        if heard.contains("go on") {
            break;
        }
        tokio::time::sleep(std::time::Duration::from_millis(50)).await;
    }
    let edit_line = heard.find(&format!("The plan was edited by hand: {}", told.display())).expect(&heard);
    assert!(edit_line < heard.find("go on").unwrap(), "{heard}");

    // Archived, its session's plan stays listed and readable, read only.
    let _: serde_json::Value = c.request(methods::SESSION_ARCHIVE, serde_json::json!({"id": session.id})).await.unwrap();
    let list = artifacts_until(&mut c, &ws, |l| l.iter().any(|a| a.id == id && a.home.archived)).await;
    assert_eq!(list.iter().find(|a| a.id == id).unwrap().version, Some(2));
    let read: ArtifactText = c.request(methods::ARTIFACT_READ, serde_json::json!({"id": id, "version": 1})).await.unwrap();
    assert_eq!(read.text.as_deref(), Some("# Search for the product list\n\nAdd a search box.\n"));
    // Read only: neither renamed nor edited any more.
    for (method, params) in [(methods::ARTIFACT_RENAME, serde_json::json!({"id": id, "name": "Later"})), (methods::ARTIFACT_EDIT, serde_json::json!({"id": id, "text": "late"}))] {
        let refused = c.request::<_, serde_json::Value>(method, params).await;
        assert!(refused.as_ref().is_err_and(|e| e.to_string() == "invalid_params: an archived session's plan is read only"), "{method}: {refused:?}");
    }
}

/// X129: an agent's CLI saves a plan of its own session as a plan
/// artifact, marked saved; saving it again with new text is a new version
/// its readers follow; another session's terminal, none, or an archived
/// session is refused.
#[tokio::test]
async fn an_agents_cli_saves_a_plan_of_its_own_session_only() {
    use moonlet_proto::types::{ArtifactText, Session};
    let d = fake_claude_daemon(FAKE_PLANNER).await;
    let mut c = d.client().await;
    let (ws, project, _) = workspace_with_session(&d, &mut c, &[]).await;
    let home: Session = c
        .request(methods::SESSION_CREATE, serde_json::json!({"project_id": project.id, "name": "Checkout API", "agent": "claude", "workspace_id": ws}))
        .await
        .unwrap();
    let reader: Session = c
        .request(methods::SESSION_CREATE, serde_json::json!({"project_id": project.id, "name": "Checkout docs", "agent": "claude", "workspace_id": ws}))
        .await
        .unwrap();
    let mut cli = Client::connect(&d.socket, "moonlet-cli").await.unwrap();
    let id = format!("plan:{}:shop-142", home.id);

    let saved: serde_json::Value = cli
        .request(methods::ARTIFACT_SAVE, serde_json::json!({"session": home.id, "key": "shop-142", "text": "# Checkout writes\n\nStep one.\n", "terminal": home.terminals[0]}))
        .await
        .unwrap();
    assert_eq!(saved, serde_json::json!({"id": id, "version": 1}));
    let list = artifacts_until(&mut c, &ws, |l| l.iter().any(|a| a.id == id)).await;
    let plan = list.iter().find(|a| a.id == id).unwrap();
    assert_eq!((plan.kind.as_str(), plan.name.as_str(), plan.version), ("plan", "Checkout API", Some(1)));
    let read: ArtifactText = c.request(methods::ARTIFACT_READ, serde_json::json!({"id": id})).await.unwrap();
    assert_eq!(read.text.as_deref(), Some("# Checkout writes\n\nStep one.\n"));
    assert_eq!(read.versions.iter().map(|v| (v.n, v.state.as_str())).collect::<Vec<_>>(), [(1, "saved")]);

    // Another session's terminal, or none: refused.
    for terminal in [serde_json::json!(reader.terminals[0]), serde_json::Value::Null] {
        let refused = cli
            .request::<_, serde_json::Value>(methods::ARTIFACT_SAVE, serde_json::json!({"session": home.id, "key": "shop-142", "text": "# Not mine", "terminal": terminal}))
            .await;
        assert!(refused.is_err_and(|e| e.to_string().starts_with("forbidden")), "{terminal}");
    }

    // A reader follows the saved plan's new version.
    let attached: serde_json::Value = c.request(methods::ARTIFACT_ATTACH, serde_json::json!({"session": reader.id, "id": id})).await.unwrap();
    let folder = std::path::PathBuf::from(attached["folder"].as_str().unwrap());
    let again: serde_json::Value = cli
        .request(methods::ARTIFACT_SAVE, serde_json::json!({"session": home.id, "key": "shop-142", "text": "# Checkout writes\n\nStep one.\nStep two.", "terminal": home.terminals[0]}))
        .await
        .unwrap();
    assert_eq!(again, serde_json::json!({"id": id, "version": 2}));
    for _ in 0..200 {
        if std::fs::read_to_string(folder.join("plan.md")).unwrap_or_default().contains("Step two.") {
            break;
        }
        tokio::time::sleep(std::time::Duration::from_millis(50)).await;
    }
    assert_eq!(std::fs::read_to_string(folder.join("plan.md")).unwrap(), "# Checkout writes\n\nStep one.\nStep two.\n");

    // Archived, its session saves no more plans.
    let _: serde_json::Value = c.request(methods::SESSION_ARCHIVE, serde_json::json!({"id": home.id})).await.unwrap();
    let refused = c.request::<_, serde_json::Value>(methods::ARTIFACT_SAVE, serde_json::json!({"session": home.id, "key": "shop-142", "text": "# Late"})).await;
    assert!(refused.as_ref().is_err_and(|e| e.to_string() == "invalid_params: an archived session's plan is read only"), "{refused:?}");
}

/// X114: a workspace's plans are found by their name or their latest
/// text, a match in the text with the line it is on.
#[tokio::test]
async fn plans_are_found_by_their_name_or_their_text() {
    use moonlet_proto::types::{ArtifactMatch, Session};
    let d = fake_claude_daemon(FAKE_PLANNER).await;
    let mut c = d.client().await;
    let (ws, project, _) = workspace_with_session(&d, &mut c, &[]).await;
    let session: Session = c
        .request(methods::SESSION_CREATE, serde_json::json!({"project_id": project.id, "name": "Add search to the product list", "agent": "claude", "workspace_id": ws}))
        .await
        .unwrap();
    let _: serde_json::Value = c.request(methods::CHAT_SEND, serde_json::json!({"id": session.terminals[0], "text": "propose a plan"})).await.unwrap();
    let id = format!("plan:{}:search-plan", session.id);
    artifacts_until(&mut c, &ws, |l| l.iter().any(|a| a.id == id)).await;

    let search = |q: &str| serde_json::json!({"workspace": ws, "query": q});
    let by_text: Vec<ArtifactMatch> = c.request(methods::ARTIFACT_SEARCH, search("SEARCH BOX")).await.unwrap();
    assert_eq!(by_text, [ArtifactMatch { id: id.clone(), field: "text".into(), snippet: Some("Add a search box.".into()) }]);
    let by_name: Vec<ArtifactMatch> = c.request(methods::ARTIFACT_SEARCH, search("product")).await.unwrap();
    assert_eq!(by_name, [ArtifactMatch { id: id.clone(), field: "name".into(), snippet: None }]);
    let none: Vec<ArtifactMatch> = c.request(methods::ARTIFACT_SEARCH, search("fuzzy ranking")).await.unwrap();
    assert!(none.is_empty());
}

/// X114: what `<worktree>/claude-user` heard, once it has `until`.
async fn heard_until(worktree: &std::path::Path, until: &str) -> String {
    let mut heard = String::new();
    for _ in 0..100 {
        heard = std::fs::read_to_string(worktree.join("claude-user")).unwrap_or_default();
        if heard.contains(until) {
            return heard;
        }
        tokio::time::sleep(std::time::Duration::from_millis(50)).await;
    }
    panic!("never heard {until:?}: {heard}");
}

/// X114: another session refers to a plan live and read only: its agent
/// gets a read-only copy in the session's reference folder, the plan lists
/// it as using it, and when the plan changes the copy follows and the
/// session's next message starts by saying so.
#[tokio::test]
async fn a_session_refers_to_another_sessions_plan_live_and_read_only() {
    use moonlet_proto::types::Session;
    let d = fake_claude_daemon(FAKE_PLANNER).await;
    let mut c = d.client().await;
    let (ws, project, _) = workspace_with_session(&d, &mut c, &[]).await;
    let create = |name: &str| serde_json::json!({"project_id": project.id, "name": name, "agent": "claude", "workspace_id": ws});
    let home: Session = c.request(methods::SESSION_CREATE, create("Add search to the product list")).await.unwrap();
    let reader: Session = c.request(methods::SESSION_CREATE, create("Search results page")).await.unwrap();
    let _: serde_json::Value = c.request(methods::CHAT_SEND, serde_json::json!({"id": home.terminals[0], "text": "propose a plan"})).await.unwrap();
    let id = format!("plan:{}:search-plan", home.id);
    artifacts_until(&mut c, &ws, |l| l.iter().any(|a| a.id == id)).await;

    let attached: serde_json::Value = c.request(methods::ARTIFACT_ATTACH, serde_json::json!({"session": reader.id, "id": id})).await.unwrap();
    let refs = d.home.path().join(".moonlet/artifacts/refs").join(&reader.id);
    let folder = refs.join("plan-search-plan");
    assert_eq!(attached["folder"], serde_json::json!(folder));
    assert_eq!(
        attached["line"],
        serde_json::json!(format!("Artifact \"Add search to the product list\" (plan, live, read only): {}. It always holds the latest version; it changes only in its home.", folder.display()))
    );
    assert_eq!(std::fs::read_to_string(folder.join("plan.md")).unwrap(), "# Search for the product list\n\nAdd a search box.\n");
    let real = std::fs::canonicalize(&refs).unwrap().display().to_string();
    assert!(add_dirs(&mut c, reader.terminals[0]).await.contains(&real));
    let list = artifacts_until(&mut c, &ws, |l| l.iter().any(|a| a.id == id && !a.used_by.is_empty())).await;
    assert_eq!(list.iter().find(|a| a.id == id).unwrap().used_by, [reader.id.clone()]);

    // An agent's CLI may not refer a session to it (entry 7 allows its own).
    let mut cli = Client::connect(&d.socket, "moonlet-cli").await.unwrap();
    assert!(cli.request::<_, serde_json::Value>(methods::ARTIFACT_ATTACH, serde_json::json!({"session": reader.id, "id": id})).await.is_err());

    // The plan changes in its home: the copy follows, and the reader is told.
    let _: Option<u32> = c.request(methods::ARTIFACT_EDIT, serde_json::json!({"id": id, "text": "# Search for the product list\n\nAdd a search box.\nShow a count."})).await.unwrap();
    // Up to 10 s: the change is heard through file events, slow under load.
    for _ in 0..200 {
        if std::fs::read_to_string(folder.join("plan.md")).unwrap_or_default().contains("Show a count.") {
            break;
        }
        tokio::time::sleep(std::time::Duration::from_millis(50)).await;
    }
    assert_eq!(std::fs::read_to_string(folder.join("plan.md")).unwrap(), "# Search for the product list\n\nAdd a search box.\nShow a count.\n");
    let _: serde_json::Value = c.request(methods::CHAT_SEND, serde_json::json!({"id": reader.terminals[0], "text": "go on"})).await.unwrap();
    let heard = heard_until(std::path::Path::new(&reader.path), "go on").await;
    let changed = heard.find(&format!("Add search to the product list changed since you last read it: {}", folder.display())).expect(&heard);
    assert!(changed < heard.find("go on").unwrap(), "{heard}");
}

/// X114: a chat with no session, such as a teammate's, refers to a plan
/// live and read only too: its copy goes in the chat's own reference
/// folder, which only that chat reads; the plan lists no session as using
/// it; a change reaches the chat's next message; and closing the chat ends
/// its references.
#[tokio::test]
async fn a_chat_with_no_session_refers_to_a_plan_until_it_closes() {
    use moonlet_proto::types::{Session, Teammate};
    let d = fake_claude_daemon(FAKE_PLANNER).await;
    let mut c = d.app().await;
    let (ws, project, _) = workspace_with_session(&d, &mut c, &[]).await;
    let home: Session = c
        .request(methods::SESSION_CREATE, serde_json::json!({"project_id": project.id, "name": "Add search to the product list", "agent": "claude", "workspace_id": ws}))
        .await
        .unwrap();
    let _: serde_json::Value = c.request(methods::CHAT_SEND, serde_json::json!({"id": home.terminals[0], "text": "propose a plan"})).await.unwrap();
    let id = format!("plan:{}:search-plan", home.id);
    artifacts_until(&mut c, &ws, |l| l.iter().any(|a| a.id == id)).await;
    let mira: Teammate = c.request(methods::TEAM_HIRE, serde_json::json!({"workspace": ws, "name": "Mira", "role": "CTO"})).await.unwrap();
    let chat: serde_json::Value = c.request(methods::TEAM_CHAT, serde_json::json!({"id": mira.id})).await.unwrap();
    let chat = chat["chat"].as_u64().unwrap() as u32;

    let attached: serde_json::Value = c.request(methods::ARTIFACT_ATTACH, serde_json::json!({"chat": chat, "id": id})).await.unwrap();
    let refs = d.home.path().join(".moonlet/artifacts/refs").join(format!("chat-{chat}"));
    let folder = refs.join("plan-search-plan");
    assert_eq!(attached["folder"], serde_json::json!(folder));
    assert_eq!(
        attached["line"],
        serde_json::json!(format!("Artifact \"Add search to the product list\" (plan, live, read only): {}. It always holds the latest version; it changes only in its home.", folder.display()))
    );
    assert_eq!(std::fs::read_to_string(folder.join("plan.md")).unwrap(), "# Search for the product list\n\nAdd a search box.\n");
    let real = std::fs::canonicalize(&refs).unwrap().display().to_string();
    assert!(add_dirs(&mut c, chat).await.contains(&real));
    assert!(!add_dirs(&mut c, home.terminals[0]).await.contains(&real));
    // Used by no session: a chat is not one.
    let list = artifacts_until(&mut c, &ws, |l| l.iter().any(|a| a.id == id)).await;
    assert_eq!(list.iter().find(|a| a.id == id).unwrap().used_by, Vec::<String>::new());
    let used: serde_json::Value = c.request(methods::ARTIFACT_USED, serde_json::json!({})).await.unwrap();
    assert_eq!(used, serde_json::json!({}));

    // A chat with a session goes by its session, and no chat is refused.
    let with_session = c.request::<_, serde_json::Value>(methods::ARTIFACT_ATTACH, serde_json::json!({"chat": home.terminals[0], "id": id})).await;
    assert!(with_session.is_err_and(|e| e.to_string() == "invalid_params: a chat in a session refers to artifacts through its session"));
    let none = c.request::<_, serde_json::Value>(methods::ARTIFACT_ATTACH, serde_json::json!({"chat": 9999, "id": id})).await;
    assert!(none.is_err_and(|e| e.to_string() == "invalid_params: no chat 9999"));

    // The plan changes in its home: the copy follows, and the chat is told.
    let _: Option<u32> = c.request(methods::ARTIFACT_EDIT, serde_json::json!({"id": id, "text": "# Search for the product list\n\nAdd a search box.\nShow a count."})).await.unwrap();
    for _ in 0..200 {
        if std::fs::read_to_string(folder.join("plan.md")).unwrap_or_default().contains("Show a count.") {
            break;
        }
        tokio::time::sleep(std::time::Duration::from_millis(50)).await;
    }
    assert_eq!(std::fs::read_to_string(folder.join("plan.md")).unwrap(), "# Search for the product list\n\nAdd a search box.\nShow a count.\n");
    let terminals: Vec<TerminalInfo> = c.request(methods::TERMINAL_LIST, ()).await.unwrap();
    let cwd = terminals.iter().find(|t| t.id == chat).unwrap().cwd.clone();
    let _: serde_json::Value = c.request(methods::CHAT_SEND, serde_json::json!({"id": chat, "text": "go on"})).await.unwrap();
    let heard = heard_until(std::path::Path::new(&cwd), "go on").await;
    let changed = heard.find(&format!("Add search to the product list changed since you last read it: {}", folder.display())).expect(&heard);
    assert!(changed < heard.find("go on").unwrap(), "{heard}");
    // Started by the teammate's rules for that message, it reads the copy still.
    assert!(add_dirs(&mut c, chat).await.contains(&real));

    // Closed, the chat refers to nothing and its copies go.
    let _: bool = c.request(methods::TERMINAL_KILL, TerminalKill { id: chat, remove: true }).await.unwrap();
    for _ in 0..100 {
        if !refs.exists() {
            break;
        }
        tokio::time::sleep(std::time::Duration::from_millis(50)).await;
    }
    assert!(!refs.exists());
    assert!(!d.home.path().join(format!(".moonlet/artifacts/refs/chat-{chat}.toml")).exists());
}

/// X114: a reference reaches the session's chats started after it; a
/// referred design that is deleted keeps its last copy and is told once;
/// and the session's references end when it is archived.
#[tokio::test]
async fn a_reference_reaches_later_chats_says_once_its_artifact_was_deleted_and_ends_with_its_session() {
    use moonlet_proto::types::{Session, TerminalInfo};
    let d = fake_claude_daemon(FAKE_PLANNER).await;
    let mut c = d.client().await;
    let (ws, project, _) = workspace_with_session(&d, &mut c, &[]).await;
    let created: serde_json::Value = c
        .request(methods::DESIGN_CREATE, serde_json::json!({"workspace": ws, "name": "Settings page", "system": "moonlet-desktop", "brief": "b"}))
        .await
        .unwrap();
    let design = std::path::PathBuf::from(created["path"].as_str().unwrap());
    std::fs::create_dir_all(design.join("pages")).unwrap();
    std::fs::write(design.join("pages/index.html"), "<p>v1</p>").unwrap();
    let reader: Session = c
        .request(methods::SESSION_CREATE, serde_json::json!({"project_id": project.id, "name": "Search results page", "agent": "claude", "workspace_id": ws}))
        .await
        .unwrap();
    let id = format!("design:workspace:{ws}:settings-page");
    let _: serde_json::Value = c.request(methods::ARTIFACT_ATTACH, serde_json::json!({"session": reader.id, "id": id})).await.unwrap();
    let refs = d.home.path().join(".moonlet/artifacts/refs").join(&reader.id);
    let folder = refs.join("design-settings-page");

    // A chat started in the session afterwards reads the references too.
    let later: TerminalInfo = c
        .request(methods::TERMINAL_CREATE, serde_json::json!({"cwd": "", "session_id": reader.id, "kind": "agent", "agent": "claude", "chat": true}))
        .await
        .unwrap();
    let real = std::fs::canonicalize(&refs).unwrap().display().to_string();
    assert!(add_dirs(&mut c, later.id).await.contains(&real));

    // The design is deleted: its copy stays, and the next message says so, once.
    let _: bool = c.request(methods::DESIGN_REMOVE, serde_json::json!({"workspace": ws, "slug": "settings-page"})).await.unwrap();
    let gone = format!("The artifact in {} was deleted in its home; that folder keeps its last copy.", folder.display());
    let mut heard = String::new();
    for i in 0..200 {
        let _: serde_json::Value = c.request(methods::CHAT_SEND, serde_json::json!({"id": reader.terminals[0], "text": format!("go on {i}")})).await.unwrap();
        heard = heard_until(std::path::Path::new(&reader.path), &format!("go on {i}")).await;
        if heard.contains(&gone) {
            break;
        }
        tokio::time::sleep(std::time::Duration::from_millis(50)).await;
    }
    assert!(heard.contains(&gone), "{heard}");
    let _: serde_json::Value = c.request(methods::CHAT_SEND, serde_json::json!({"id": reader.terminals[0], "text": "last"})).await.unwrap();
    let heard = heard_until(std::path::Path::new(&reader.path), "last").await;
    assert_eq!(heard.matches(&gone).count(), 1, "{heard}");
    assert_eq!(std::fs::read_to_string(folder.join("pages/index.html")).unwrap(), "<p>v1</p>");

    // Archived, the session refers to nothing, and its copies are gone.
    let _: serde_json::Value = c.request(methods::SESSION_ARCHIVE, serde_json::json!({"id": reader.id})).await.unwrap();
    assert!(!refs.exists());
    assert!(!d.home.path().join(".moonlet/artifacts/refs").join(format!("{}.toml", reader.id)).exists());
}

/// X114: a design's delete waits for a reference copy of it in progress, so
/// the referrer keeps the design as it last was.
#[tokio::test]
async fn a_design_delete_waits_for_a_reference_copy_in_progress() {
    use moonlet_proto::types::Session;
    let gates = tempfile::tempdir().unwrap();
    let gate = gates.path().join("hold");
    let env = vec![("MOONLET_TEST_HOLD_REF_COPY".to_string(), gate.display().to_string())];
    let d = fake_claude_daemon_with(FAKE_PLANNER, env).await;
    let mut c = d.client().await;
    let (ws, project, _) = workspace_with_session(&d, &mut c, &[]).await;
    let created: serde_json::Value = c
        .request(methods::DESIGN_CREATE, serde_json::json!({"workspace": ws, "name": "Settings page", "system": "moonlet-desktop", "brief": "b"}))
        .await
        .unwrap();
    let design = std::path::PathBuf::from(created["path"].as_str().unwrap());
    std::fs::create_dir_all(design.join("pages")).unwrap();
    std::fs::create_dir_all(design.join("assets")).unwrap();
    std::fs::write(design.join("assets/logo.svg"), "<svg>v1</svg>").unwrap();
    std::fs::write(design.join("pages/index.html"), "<p>v1</p>").unwrap();
    let reader: Session = c
        .request(methods::SESSION_CREATE, serde_json::json!({"project_id": project.id, "name": "Search results page", "agent": "claude", "workspace_id": ws}))
        .await
        .unwrap();
    let id = format!("design:workspace:{ws}:settings-page");
    let _: serde_json::Value = c.request(methods::ARTIFACT_ATTACH, serde_json::json!({"session": reader.id, "id": id})).await.unwrap();
    let folder = d.home.path().join(".moonlet/artifacts/refs").join(&reader.id).join("design-settings-page");

    // Attaching starts a copy of its own, which could be the one held below,
    // with the pages from before: a first change is waited for, so it is done.
    let copied = |file: &str| std::fs::read_to_string(folder.join(file)).unwrap_or_default();
    std::fs::write(design.join("pages/index.html"), "<p>v2</p>").unwrap();
    for _ in 0..200 {
        if copied("pages/index.html") == "<p>v2</p>" {
            break;
        }
        tokio::time::sleep(std::time::Duration::from_millis(50)).await;
    }
    assert_eq!(copied("pages/index.html"), "<p>v2</p>");

    // The design changes, and the copy of it stops with only its pages made.
    std::fs::write(&gate, "hold").unwrap();
    std::fs::write(design.join("pages/index.html"), "<p>v3</p>").unwrap();
    std::fs::write(design.join("assets/logo.svg"), "<svg>v2</svg>").unwrap();
    for _ in 0..200 {
        if std::fs::read_to_string(&gate).is_ok_and(|s| s == "held") {
            break;
        }
        tokio::time::sleep(std::time::Duration::from_millis(50)).await;
    }
    assert_eq!(std::fs::read_to_string(&gate).unwrap(), "held");

    // The delete asked for now waits while the copy is half made.
    let mut remover = d.client().await;
    let remove = serde_json::json!({"workspace": ws, "slug": "settings-page"});
    let mut removing = tokio::spawn(async move { remover.request::<_, bool>(methods::DESIGN_REMOVE, remove).await.unwrap() });
    let early = tokio::time::timeout(std::time::Duration::from_secs(1), &mut removing).await;
    std::fs::remove_file(&gate).unwrap();

    // The copy is finished and put in place, and then the design is deleted.
    for _ in 0..200 {
        if copied("pages/index.html") == "<p>v3</p>" {
            break;
        }
        tokio::time::sleep(std::time::Duration::from_millis(50)).await;
    }
    assert_eq!(copied("pages/index.html"), "<p>v3</p>");
    assert_eq!(copied("assets/logo.svg"), "<svg>v2</svg>");
    assert!(early.is_err(), "the delete did not wait for the copy");
    assert!(removing.await.unwrap());
    assert!(!design.exists());
}

/// X114: a design changed while moonlet was not running is copied again
/// once it starts, and the referring session is told.
#[tokio::test]
async fn a_design_changed_while_moonlet_was_stopped_is_copied_again_at_start() {
    use moonlet_proto::types::Session;
    let mut d = fake_claude_daemon(FAKE_PLANNER).await;
    let mut c = d.client().await;
    let (ws, project, _) = workspace_with_session(&d, &mut c, &[]).await;
    let created: serde_json::Value = c
        .request(methods::DESIGN_CREATE, serde_json::json!({"workspace": ws, "name": "Settings page", "system": "moonlet-desktop", "brief": "b"}))
        .await
        .unwrap();
    let design = std::path::PathBuf::from(created["path"].as_str().unwrap());
    std::fs::create_dir_all(design.join("pages")).unwrap();
    std::fs::write(design.join("pages/index.html"), "<p>v1</p>").unwrap();
    let reader: Session = c
        .request(methods::SESSION_CREATE, serde_json::json!({"project_id": project.id, "name": "Search results page", "agent": "claude", "workspace_id": ws}))
        .await
        .unwrap();
    let id = format!("design:workspace:{ws}:settings-page");
    let _: serde_json::Value = c.request(methods::ARTIFACT_ATTACH, serde_json::json!({"session": reader.id, "id": id})).await.unwrap();
    let folder = d.home.path().join(".moonlet/artifacts/refs").join(&reader.id).join("design-settings-page");
    drop(c);

    d.stop();
    std::fs::write(design.join("pages/index.html"), "<p>v2</p>").unwrap();
    d.start_again().await;

    for _ in 0..200 {
        if std::fs::read_to_string(folder.join("pages/index.html")).unwrap_or_default() == "<p>v2</p>" {
            break;
        }
        tokio::time::sleep(std::time::Duration::from_millis(50)).await;
    }
    assert_eq!(std::fs::read_to_string(folder.join("pages/index.html")).unwrap(), "<p>v2</p>");
    let mut c = d.client().await;
    let _: serde_json::Value = c.request(methods::CHAT_SEND, serde_json::json!({"id": reader.terminals[0], "text": "go on"})).await.unwrap();
    let heard = heard_until(std::path::Path::new(&reader.path), "go on").await;
    assert!(heard.contains(&format!("Settings page changed since you last read it: {}", folder.display())), "{heard}");
}

/// X114: a session refers to a workspace design: its pages are copied read
/// only into the session's reference folder, and a page changed in the
/// design is changed in the copy and told with the session's next message.
#[tokio::test]
async fn a_session_refers_to_a_workspace_design_and_follows_its_pages() {
    use moonlet_proto::types::Session;
    let d = fake_claude_daemon(FAKE_PLANNER).await;
    let mut c = d.client().await;
    let (ws, project, _) = workspace_with_session(&d, &mut c, &[]).await;
    let created: serde_json::Value = c
        .request(methods::DESIGN_CREATE, serde_json::json!({"workspace": ws, "name": "Settings page", "system": "moonlet-desktop", "brief": "b"}))
        .await
        .unwrap();
    let design = std::path::PathBuf::from(created["path"].as_str().unwrap());
    std::fs::create_dir_all(design.join("pages")).unwrap();
    std::fs::write(design.join("pages/index.html"), "<p>v1</p>").unwrap();
    let reader: Session = c
        .request(methods::SESSION_CREATE, serde_json::json!({"project_id": project.id, "name": "Search results page", "agent": "claude", "workspace_id": ws}))
        .await
        .unwrap();
    let id = format!("design:workspace:{ws}:settings-page");

    let attached: serde_json::Value = c.request(methods::ARTIFACT_ATTACH, serde_json::json!({"session": reader.id, "id": id})).await.unwrap();
    let folder = d.home.path().join(".moonlet/artifacts/refs").join(&reader.id).join("design-settings-page");
    assert_eq!(attached["folder"], serde_json::json!(folder));
    assert!(attached["line"].as_str().unwrap().starts_with("Artifact \"Settings page\" (design, live, read only): "));
    assert_eq!(std::fs::read_to_string(folder.join("pages/index.html")).unwrap(), "<p>v1</p>");
    assert!(folder.join("design.toml").is_file());

    std::fs::write(design.join("pages/index.html"), "<p>v2</p>").unwrap();
    // Up to 10 s: the change is heard through file events, slow under load.
    for _ in 0..200 {
        if std::fs::read_to_string(folder.join("pages/index.html")).unwrap_or_default() == "<p>v2</p>" {
            break;
        }
        tokio::time::sleep(std::time::Duration::from_millis(50)).await;
    }
    assert_eq!(std::fs::read_to_string(folder.join("pages/index.html")).unwrap(), "<p>v2</p>");
    let _: serde_json::Value = c.request(methods::CHAT_SEND, serde_json::json!({"id": reader.terminals[0], "text": "go on"})).await.unwrap();
    let heard = heard_until(std::path::Path::new(&reader.path), "go on").await;
    assert!(heard.contains(&format!("Settings page changed since you last read it: {}", folder.display())), "{heard}");

    // A merged design is read from its project, not referred to.
    let refused = c.request::<_, serde_json::Value>(methods::ARTIFACT_ATTACH, serde_json::json!({"session": reader.id, "id": "design:project:p1:x"})).await;
    assert!(refused.is_err_and(|e| e.to_string().starts_with("invalid_params")));
}

/// X114: a workspace design is copied into another workspace as a new
/// design there; moved, it keeps the sessions that refer to it, which then
/// refer to it in its new workspace; a session's design moved to the
/// workspace (X104) keeps them too; a plan is copied as a workspace plan;
/// a session's artifact can only be copied.
#[tokio::test]
async fn artifacts_are_copied_and_moved_between_workspaces_and_references_follow() {
    use moonlet_proto::types::{ArtifactInfo, Session, Workspace};
    let d = fake_claude_daemon(FAKE_PLANNER).await;
    let mut c = d.client().await;
    let (ws, project, _) = workspace_with_session(&d, &mut c, &[]).await;
    let other: Workspace = c.request(methods::WORKSPACE_CREATE, serde_json::json!({"name": "Personal", "color": "blue"})).await.unwrap();
    let created: serde_json::Value = c
        .request(methods::DESIGN_CREATE, serde_json::json!({"workspace": ws, "name": "Settings page", "system": "moonlet-desktop", "brief": "b"}))
        .await
        .unwrap();
    let design = std::path::PathBuf::from(created["path"].as_str().unwrap());
    std::fs::create_dir_all(design.join("pages")).unwrap();
    std::fs::write(design.join("pages/index.html"), "<p>v1</p>").unwrap();
    let reader: Session = c
        .request(methods::SESSION_CREATE, serde_json::json!({"project_id": project.id, "name": "Search results page", "agent": "claude", "workspace_id": ws}))
        .await
        .unwrap();
    let id = format!("design:workspace:{ws}:settings-page");
    let _: serde_json::Value = c.request(methods::ARTIFACT_ATTACH, serde_json::json!({"session": reader.id, "id": id})).await.unwrap();
    let used: std::collections::BTreeMap<String, Vec<String>> = c.request(methods::ARTIFACT_USED, serde_json::json!({})).await.unwrap();
    assert_eq!(used.get(&id), Some(&vec![reader.id.clone()]));

    // Copied: a new design of the other workspace, with its pages; the reader keeps the first.
    let copied: String = c.request(methods::ARTIFACT_COPY, serde_json::json!({"id": id, "workspace": other.id})).await.unwrap();
    assert_eq!(copied, format!("design:workspace:{}:settings-page", other.id));
    let theirs: Vec<serde_json::Value> = c.request(methods::DESIGN_LIST, serde_json::json!({"workspace": other.id})).await.unwrap();
    let theirs = theirs.iter().find(|d| d["slug"] == "settings-page").unwrap();
    let path = theirs["path"].as_str().unwrap().to_string();
    assert_eq!(std::fs::read_to_string(std::path::Path::new(&path).join("pages/index.html")).unwrap(), "<p>v1</p>");
    assert_eq!((&theirs["brief"], &theirs["system"]), (&serde_json::json!("b"), &serde_json::json!("moonlet-desktop")));

    // Moved: the reader now refers to it in the other workspace, under the next free slug.
    // Refused as busy while the design's own agent is in its first turn.
    let mut moved = String::new();
    for _ in 0..100 {
        match c.request::<_, String>(methods::ARTIFACT_MOVE, serde_json::json!({"id": id, "workspace": other.id})).await {
            Ok(m) => {
                moved = m;
                break;
            }
            Err(e) if e.to_string().starts_with("busy") => tokio::time::sleep(std::time::Duration::from_millis(100)).await,
            Err(e) => panic!("{e}"),
        }
    }
    assert_eq!(moved, format!("design:workspace:{}:settings-page-2", other.id));
    let used: std::collections::BTreeMap<String, Vec<String>> = c.request(methods::ARTIFACT_USED, serde_json::json!({})).await.unwrap();
    assert_eq!((used.get(&moved), used.get(&id)), (Some(&vec![reader.id.clone()]), None));

    // A session's own artifacts are copied, never moved.
    let session_design = format!("design:session:{}:x", reader.id);
    let refused = c.request::<_, serde_json::Value>(methods::ARTIFACT_MOVE, serde_json::json!({"id": session_design, "workspace": other.id})).await;
    assert!(refused.is_err_and(|e| e.to_string().starts_with("invalid_params")));

    // A plan is copied as the other workspace's own plan, named as it was.
    let home: Session = c
        .request(methods::SESSION_CREATE, serde_json::json!({"project_id": project.id, "name": "Add search to the product list", "agent": "claude", "workspace_id": ws}))
        .await
        .unwrap();
    let _: serde_json::Value = c.request(methods::CHAT_SEND, serde_json::json!({"id": home.terminals[0], "text": "propose a plan"})).await.unwrap();
    let plan = format!("plan:{}:search-plan", home.id);
    artifacts_until(&mut c, &ws, |l| l.iter().any(|a| a.id == plan)).await;
    let plan_copy: String = c.request(methods::ARTIFACT_COPY, serde_json::json!({"id": plan, "workspace": other.id})).await.unwrap();
    let list: Vec<ArtifactInfo> = c.request(methods::ARTIFACT_LIST, serde_json::json!({"workspace": other.id})).await.unwrap();
    let copy = list.iter().find(|a| a.id == plan_copy).expect("the copy is listed in its workspace");
    assert_eq!((copy.name.as_str(), copy.home.workspace.as_deref(), copy.home.session.as_deref()), ("Add search to the product list", Some(other.id.as_str()), None));

    // App only.
    let mut cli = Client::connect(&d.socket, "moonlet-cli").await.unwrap();
    assert!(cli.request::<_, serde_json::Value>(methods::ARTIFACT_COPY, serde_json::json!({"id": plan, "workspace": other.id})).await.is_err());
}

/// X114: sharing a design and stopping take its references along; a copy
/// or move into the library, and a move into the workspace it is in, are
/// refused.
#[tokio::test]
async fn sharing_a_design_takes_its_references_along_and_the_library_is_no_copy_target() {
    use moonlet_proto::types::Session;
    let d = fake_claude_daemon(FAKE_PLANNER).await;
    let mut c = d.client().await;
    let (ws, project, _) = workspace_with_session(&d, &mut c, &[]).await;
    let _: serde_json::Value = c
        .request(methods::DESIGN_CREATE, serde_json::json!({"workspace": ws, "name": "Settings page", "system": "moonlet-desktop", "brief": "b"}))
        .await
        .unwrap();
    let reader: Session = c
        .request(methods::SESSION_CREATE, serde_json::json!({"project_id": project.id, "name": "Search results page", "agent": "claude", "workspace_id": ws}))
        .await
        .unwrap();
    let id = format!("design:workspace:{ws}:settings-page");
    let _: serde_json::Value = c.request(methods::ARTIFACT_ATTACH, serde_json::json!({"session": reader.id, "id": id})).await.unwrap();
    assert_eq!(
        c.request::<_, serde_json::Value>(methods::ARTIFACT_MOVE, serde_json::json!({"id": id, "workspace": ws})).await.map_err(|e| e.to_string()),
        Err("invalid_params: it is in that workspace already".to_string())
    );
    for method in [methods::ARTIFACT_COPY, methods::ARTIFACT_MOVE] {
        assert_eq!(
            c.request::<_, serde_json::Value>(method, serde_json::json!({"id": id, "workspace": "library"})).await.map_err(|e| e.to_string()),
            Err("invalid_params: share a design to put it in the library".to_string()),
            "{method}"
        );
    }
    // A merged design is read from its project: Design mode copies it.
    assert_eq!(
        c.request::<_, serde_json::Value>(methods::ARTIFACT_COPY, serde_json::json!({"id": "design:project:p1:settings-page", "workspace": ws})).await.map_err(|e| e.to_string()),
        Err("invalid_params: a design merged into its project is read from the project".to_string())
    );

    // Shared, once its agent's first turn is over.
    for _ in 0..100 {
        match c.request::<_, String>(methods::DESIGN_SHARE, serde_json::json!({"workspace": ws, "slug": "settings-page"})).await {
            Ok(_) => break,
            Err(e) if e.to_string().starts_with("busy") => tokio::time::sleep(std::time::Duration::from_millis(100)).await,
            Err(e) => panic!("{e}"),
        }
    }
    let used: std::collections::BTreeMap<String, Vec<String>> = c.request(methods::ARTIFACT_USED, serde_json::json!({})).await.unwrap();
    assert_eq!((used.get("design:library:settings-page"), used.get(&id)), (Some(&vec![reader.id.clone()]), None));

    let _: String = c.request(methods::DESIGN_UNSHARE, serde_json::json!({"workspace": "library", "slug": "settings-page", "into": ws})).await.unwrap();
    let used: std::collections::BTreeMap<String, Vec<String>> = c.request(methods::ARTIFACT_USED, serde_json::json!({})).await.unwrap();
    assert_eq!((used.get(&id), used.get("design:library:settings-page")), (Some(&vec![reader.id.clone()]), None));
}

/// X114: a session design moved to the workspace (X104) keeps the sessions
/// that refer to it: they now refer to the workspace design.
#[tokio::test]
async fn a_session_design_moved_to_the_workspace_keeps_its_references() {
    use moonlet_proto::types::Session;
    let d = fake_claude_daemon(FAKE_PLANNER).await;
    let mut c = d.client().await;
    let (ws, project, _) = workspace_with_session(&d, &mut c, &[KEEP_IN_MOONLET]).await;
    let maker: Session = c
        .request(methods::SESSION_CREATE, serde_json::json!({"project_id": project.id, "name": "Fix checkout button", "agent": "claude", "workspace_id": ws}))
        .await
        .unwrap();
    let reader: Session = c
        .request(methods::SESSION_CREATE, serde_json::json!({"project_id": project.id, "name": "Payment retries", "agent": "claude", "workspace_id": ws}))
        .await
        .unwrap();
    let _: serde_json::Value = c
        .request(methods::DESIGN_CREATE, serde_json::json!({"workspace": ws, "session": maker.id, "name": "Checkout flow", "system": "moonlet-desktop", "brief": "b"}))
        .await
        .unwrap();
    let id = format!("design:session:{}:checkout-flow", maker.id);
    let _: serde_json::Value = c.request(methods::ARTIFACT_ATTACH, serde_json::json!({"session": reader.id, "id": id})).await.unwrap();

    let mut slug = String::new();
    for _ in 0..100 {
        match c.request::<_, String>(methods::DESIGN_ADOPT, serde_json::json!({"session": maker.id, "slug": "checkout-flow"})).await {
            Ok(s) => {
                slug = s;
                break;
            }
            Err(e) if e.to_string().starts_with("busy") => tokio::time::sleep(std::time::Duration::from_millis(100)).await,
            Err(e) => panic!("{e}"),
        }
    }
    let used: std::collections::BTreeMap<String, Vec<String>> = c.request(methods::ARTIFACT_USED, serde_json::json!({})).await.unwrap();
    assert_eq!(used.get(&format!("design:workspace:{ws}:{slug}")), Some(&vec![reader.id.clone()]));
    assert_eq!(used.get(&id), None);
}

/// X114: an archive that keeps the worktree copies none of its designs; one
/// that fails after removing the worktree keeps the copies, then the
/// designs' only ones.
#[tokio::test]
async fn an_archive_copies_worktree_designs_only_when_the_worktree_goes_and_keeps_them_if_it_fails_after() {
    use moonlet_proto::types::Session;
    let d = fake_claude_daemon(FAKE_PLANNER).await;
    let mut c = d.client().await;
    let (ws, project, _) = workspace_with_session(&d, &mut c, &[]).await;
    let maker: Session = c
        .request(methods::SESSION_CREATE, serde_json::json!({"project_id": project.id, "name": "Fix checkout button", "agent": "claude", "workspace_id": ws}))
        .await
        .unwrap();
    let made: serde_json::Value = c
        .request(methods::DESIGN_CREATE, serde_json::json!({"workspace": ws, "session": maker.id, "name": "Checkout flow", "system": "moonlet-desktop", "brief": "b"}))
        .await
        .unwrap();
    let dir = std::path::PathBuf::from(made["path"].as_str().unwrap());
    std::fs::write(dir.join("pages/index.html"), "<p>cart</p>").unwrap();
    let workspace_copies = |list: &[serde_json::Value]| list.iter().filter(|d| d["kind"] == "workspace" && d["name"] == "Checkout flow").cloned().collect::<Vec<_>>();

    // The worktree stays: its designs stay there, with no copy.
    let _: serde_json::Value = c.request(methods::SESSION_ARCHIVE, serde_json::json!({"id": maker.id, "remove_worktree": false})).await.unwrap();
    let list: Vec<serde_json::Value> = c.request(methods::DESIGN_LIST, serde_json::json!({"workspace": ws})).await.unwrap();
    assert!(workspace_copies(&list).is_empty(), "{list:?}");
    let _: serde_json::Value = c.request(methods::SESSION_UNARCHIVE, serde_json::json!({"id": maker.id})).await.unwrap();

    // The branch cannot be deleted once the worktree is gone: the copy stays.
    let lock = std::path::Path::new(&project.path).join(".git/refs/heads").join(format!("{}.lock", maker.branch));
    std::fs::create_dir_all(lock.parent().unwrap()).unwrap();
    std::fs::write(&lock, "").unwrap();
    let failed = c.request::<_, serde_json::Value>(methods::SESSION_ARCHIVE, serde_json::json!({"id": maker.id, "delete_branch": true})).await;
    assert!(failed.is_err(), "{failed:?}");
    assert!(!std::path::Path::new(&maker.path).exists());
    let list: Vec<serde_json::Value> = c.request(methods::DESIGN_LIST, serde_json::json!({"workspace": ws})).await.unwrap();
    let kept = workspace_copies(&list);
    assert_eq!(kept.len(), 1, "{list:?}");
    assert_eq!(std::fs::read_to_string(std::path::Path::new(kept[0]["path"].as_str().unwrap()).join("pages/index.html")).unwrap(), "<p>cart</p>");
}

/// X114: when a session is archived, the designs in its worktree become
/// workspace designs too, with their pages, and the sessions that refer to
/// one then refer to the workspace design.
#[tokio::test]
async fn archiving_a_session_makes_its_worktree_designs_workspace_designs_and_references_follow() {
    use moonlet_proto::types::Session;
    let d = fake_claude_daemon(FAKE_PLANNER).await;
    let mut c = d.client().await;
    let (ws, project, _) = workspace_with_session(&d, &mut c, &[]).await;
    let maker: Session = c
        .request(methods::SESSION_CREATE, serde_json::json!({"project_id": project.id, "name": "Fix checkout button", "agent": "claude", "workspace_id": ws}))
        .await
        .unwrap();
    let reader: Session = c
        .request(methods::SESSION_CREATE, serde_json::json!({"project_id": project.id, "name": "Payment retries", "agent": "claude", "workspace_id": ws}))
        .await
        .unwrap();
    let made: serde_json::Value = c
        .request(methods::DESIGN_CREATE, serde_json::json!({"workspace": ws, "session": maker.id, "name": "Checkout flow", "system": "moonlet-desktop", "brief": "b"}))
        .await
        .unwrap();
    let dir = std::path::PathBuf::from(made["path"].as_str().unwrap());
    assert!(dir.starts_with(&maker.path), "a design in the worktree: {}", dir.display());
    std::fs::write(dir.join("pages/index.html"), "<p>cart</p>").unwrap();
    let id = format!("design:session:{}:checkout-flow", maker.id);
    let _: serde_json::Value = c.request(methods::ARTIFACT_ATTACH, serde_json::json!({"session": reader.id, "id": id})).await.unwrap();

    let _: serde_json::Value = c.request(methods::SESSION_ARCHIVE, serde_json::json!({"id": maker.id})).await.unwrap();

    let list: Vec<serde_json::Value> = c.request(methods::DESIGN_LIST, serde_json::json!({"workspace": ws})).await.unwrap();
    let kept = list.iter().find(|d| d["kind"] == "workspace" && d["name"] == "Checkout flow").expect("a workspace design now");
    let path = std::path::PathBuf::from(kept["path"].as_str().unwrap());
    assert_eq!(std::fs::read_to_string(path.join("pages/index.html")).unwrap(), "<p>cart</p>");
    let used: std::collections::BTreeMap<String, Vec<String>> = c.request(methods::ARTIFACT_USED, serde_json::json!({})).await.unwrap();
    assert_eq!(used.get(&format!("design:workspace:{ws}:{}", kept["slug"].as_str().unwrap())), Some(&vec![reader.id.clone()]));
    assert_eq!(used.get(&id), None);
}

/// X114: an agent's CLI lists, searches and reads the workspace's artifacts,
/// designs too when it asks, and refers its own session to one, never
/// another session.
#[tokio::test]
async fn an_agents_cli_finds_artifacts_and_refers_its_own_session_to_one() {
    use moonlet_proto::types::{ArtifactInfo, ArtifactText, Session};
    let d = fake_claude_daemon(FAKE_PLANNER).await;
    let mut c = d.client().await;
    let (ws, project, _) = workspace_with_session(&d, &mut c, &[]).await;
    let _: serde_json::Value = c
        .request(methods::DESIGN_CREATE, serde_json::json!({"workspace": ws, "name": "Settings page", "system": "moonlet-desktop", "brief": "b"}))
        .await
        .unwrap();
    let home: Session = c
        .request(methods::SESSION_CREATE, serde_json::json!({"project_id": project.id, "name": "Add search to the product list", "agent": "claude", "workspace_id": ws}))
        .await
        .unwrap();
    let reader: Session = c
        .request(methods::SESSION_CREATE, serde_json::json!({"project_id": project.id, "name": "Search results page", "agent": "claude", "workspace_id": ws}))
        .await
        .unwrap();
    let _: serde_json::Value = c.request(methods::CHAT_SEND, serde_json::json!({"id": home.terminals[0], "text": "propose a plan"})).await.unwrap();
    let plan = format!("plan:{}:search-plan", home.id);
    artifacts_until(&mut c, &ws, |l| l.iter().any(|a| a.id == plan)).await;

    let mut cli = Client::connect(&d.socket, "moonlet-cli").await.unwrap();
    let list: Vec<ArtifactInfo> = cli.request(methods::ARTIFACT_LIST, serde_json::json!({"workspace": ws, "designs": true})).await.unwrap();
    let mut found: Vec<(String, String)> = list.iter().map(|a| (a.kind.clone(), a.id.clone())).collect();
    found.sort();
    assert_eq!(found, [("design".to_string(), format!("design:workspace:{ws}:settings-page")), ("plan".to_string(), plan.clone())]);
    let read: ArtifactText = cli.request(methods::ARTIFACT_READ, serde_json::json!({"id": plan})).await.unwrap();
    assert_eq!(read.text.as_deref(), Some("# Search for the product list\n\nAdd a search box.\n"));
    let found: Vec<serde_json::Value> = cli.request(methods::ARTIFACT_SEARCH, serde_json::json!({"workspace": ws, "query": "search box"})).await.unwrap();
    assert_eq!(found.len(), 1);

    // Its own session, by its terminal: referred.
    let attached: serde_json::Value = cli
        .request(methods::ARTIFACT_ATTACH, serde_json::json!({"session": reader.id, "id": plan, "terminal": reader.terminals[0]}))
        .await
        .unwrap();
    assert!(attached["folder"].as_str().unwrap().ends_with(&format!("{}/plan-search-plan", reader.id)));
    // Another session's terminal, or none: refused.
    for terminal in [serde_json::json!(home.terminals[0]), serde_json::Value::Null] {
        let refused = cli.request::<_, serde_json::Value>(methods::ARTIFACT_ATTACH, serde_json::json!({"session": reader.id, "id": plan, "terminal": terminal})).await;
        assert!(refused.is_err_and(|e| e.to_string().starts_with("forbidden")), "{terminal}");
    }
}

/// X130: the labels put on a session are listed with it, and outlive a
/// restart of the daemon.
#[tokio::test]
async fn a_sessions_labels_are_listed_and_outlive_a_restart() {
    use serde_json::{Value, json};
    let mut d = fake_claude_daemon(FAKE_CLAUDE).await;
    let mut c = d.client().await;
    let (_, _, session) = workspace_with_session(&d, &mut c, &[]).await;
    let labels = json!([{"name": "Release 0.3", "color": "blue"}, {"name": "Spike", "color": "sand"}]);
    let updated: Value = c.request(methods::SESSION_UPDATE, json!({"id": session.id, "labels": labels})).await.unwrap();
    assert_eq!(updated["labels"], labels);
    let err = c.request::<_, Value>(methods::SESSION_UPDATE, json!({"id": session.id, "labels": [{"name": " ", "color": "blue"}]})).await.unwrap_err();
    assert!(err.to_string().contains("a label needs a name"), "{err}");
    drop(c);

    d.restart().await;
    let mut c = d.client().await;
    let listed: Vec<Value> = c.request(methods::SESSION_LIST, json!({})).await.unwrap();
    let again = listed.iter().find(|s| s["id"] == json!(session.id)).expect("the session is listed");
    assert_eq!(again["labels"], labels);
}

/// X127: the mode and the folders of a teammate's chat are the teammate's:
/// the chat's own settings save the mode there, and give it no folder.
#[tokio::test]
async fn a_teammates_chat_takes_its_mode_and_folders_from_its_profile_only() {
    use moonlet_proto::types::{Teammate, Workspace};
    use serde_json::{Value, json};
    let d = fake_claude_daemon("#!/bin/sh\nsleep 20\n").await;
    let mut app = d.app().await;
    let ws: Vec<Workspace> = app.request(methods::WORKSPACE_LIST, ()).await.unwrap();
    let mira: Teammate = app
        .request(methods::TEAM_HIRE, json!({"workspace": ws[0].id, "name": "Mira", "role": "CTO"}))
        .await
        .unwrap();
    let chat: Value = app.request(methods::TEAM_CHAT, json!({"id": mira.id})).await.unwrap();
    let chat = chat["chat"].as_u64().unwrap();

    let st: Value = app.request(methods::CHAT_SETTINGS, json!({"id": chat, "mode": "auto"})).await.unwrap();
    assert_eq!(st["mode"], "auto");
    let team: Vec<Teammate> = app.request(methods::TEAM_LIST, json!({})).await.unwrap();
    assert_eq!(team[0].chat_mode.as_deref(), Some("auto"));

    let err = app.request::<_, Value>(methods::CHAT_SETTINGS, json!({"id": chat, "mode": "bypassPermissions"})).await.unwrap_err();
    assert!(err.to_string().contains("a teammate's chat runs in manual, acceptEdits or auto"), "{err}");

    let dir = tempfile::tempdir().unwrap();
    let err = app.request::<_, Value>(methods::CHAT_ADD_DIR, json!({"id": chat, "path": dir.path()})).await.unwrap_err();
    assert!(err.to_string().contains("give Mira a folder in its Profile"), "{err}");
}

/// X132: the daemon reads what a teammate's chat cost and stops it at its
/// daily limit, and a task landing in a routine's column runs the routine
/// as a message in the teammate's chat.
#[tokio::test]
async fn a_teammate_is_stopped_at_its_limit_and_a_task_runs_its_routine() {
    use moonlet_proto::types::{Teammate, Workspace};
    use serde_json::{Value, json};
    // A `claude` whose every turn brings the chat's cost to $0.50.
    let script = r#"#!/bin/sh
while IFS= read -r line; do
  case "$line" in
    *'"subtype":"initialize"'*) echo '{"type":"system","subtype":"init","session_id":"sess-1","model":"fake"}' ;;
    *'"type":"user"'*) echo '{"type":"result","subtype":"success","is_error":false,"total_cost_usd":0.5,"usage":{"input_tokens":1,"output_tokens":1}}' ;;
  esac
done
"#;
    // One at night there, whatever the hour here: what it spent today stays today's.
    let d = fake_claude_daemon_with(script, vec![("MOONLET_TEST_TEAM_WATCH_MS".into(), "100".into()), ("TZ".into(), common::tz_at(3600).0)]).await;
    let mut app = d.app().await;
    let ws: Vec<Workspace> = app.request(methods::WORKSPACE_LIST, ()).await.unwrap();
    let mira: Teammate = app.request(methods::TEAM_HIRE, json!({"workspace": ws[0].id, "name": "Mira", "role": "CTO"})).await.unwrap();
    assert_eq!((mira.max_sessions, mira.spend_per_day), (Some(4), Some(20.0)), "the limits a hire starts with");
    let routine = json!({"name": "Refine", "on": true, "when": {"kind": "task", "board": "Acme", "column": "Todo"}, "text": "Refine it."});
    let set: Teammate = app.request(methods::TEAM_UPDATE, json!({"id": mira.id, "routines": [routine]})).await.unwrap();
    assert_eq!(set.routines[0].id, "r1");

    // A task new to the shared board, in Todo: the routine runs, which starts the chat.
    let board = |keys: &[&str]| {
        json!({
            "version": 1,
            "boards": [{"id": "b1", "name": "Acme"}],
            "tasks": keys.iter().map(|k| json!({"connection": "linear:acme", "key": k, "title": "Export orders", "tracker": {"state": "Todo"}})).collect::<Vec<_>>(),
            "boardData": {"b1": {"keys": keys.iter().map(|k| format!("linear:acme {k}")).collect::<Vec<_>>()}}
        })
    };
    let _: bool = app.request(methods::TASKS_SET_SNAPSHOT, json!({"workspace": ws[0].id, "snapshot": board(&["ACME-1"])})).await.unwrap();
    let _: bool = app.request(methods::TASKS_SET_SNAPSHOT, json!({"workspace": ws[0].id, "snapshot": board(&["ACME-1", "ACME-2"])})).await.unwrap();
    let team: Vec<Teammate> = app.request(methods::TEAM_LIST, json!({})).await.unwrap();
    let chat = team[0].chat.expect("the routine started the chat");
    let state: Value = app.request(methods::CHAT_STATE, json!({"id": chat})).await.unwrap();
    let ran = "Routine · Refine\nACME-2 (Export orders) moved to Todo on Acme.\n\nRefine it.";
    let said = |list: &Value| list.as_array().is_some_and(|l| l.iter().any(|i| i["text"] == ran));
    assert!(said(&state["items"]) || said(&state["queued"]), "{state}");

    // The chat's turns cost $0.50; at a limit of $0.25 Mira is stopped.
    let _: Teammate = app.request(methods::TEAM_UPDATE, json!({"id": mira.id, "spend_per_day": 0.25})).await.unwrap();
    let mut stopped = None;
    for _ in 0..200 {
        let team: Vec<Teammate> = app.request(methods::TEAM_LIST, json!({})).await.unwrap();
        if team[0].at_limit {
            stopped = Some(team[0].clone());
            break;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    let stopped = stopped.expect("Mira was never stopped at the limit");
    assert_eq!((stopped.spent_today, stopped.limit_today), (0.5, Some(0.25)));
    // Raised for today, Mira goes on.
    let raised: Teammate = app.request(methods::TEAM_UPDATE, json!({"id": mira.id, "raise_today": 50})).await.unwrap();
    assert_eq!((raised.at_limit, raised.limit_today), (false, Some(50.0)));
}

/// X138: a session a teammate asks for at its limit waits in its queue,
/// which the app lists and cancels from, and starts once there is room.
#[tokio::test]
async fn a_session_at_a_teammates_limit_is_queued_and_started_later() {
    use moonlet_proto::types::{Project, Session, Teammate, Workspace};
    use serde_json::{Value, json};
    let d = fake_claude_daemon_with("#!/bin/sh\nsleep 20\n", vec![("MOONLET_TEST_TEAM_WATCH_MS".into(), "100".into())]).await;
    let mut app = d.app().await;
    let ws: Vec<Workspace> = app.request(methods::WORKSPACE_LIST, ()).await.unwrap();
    let mira: Teammate = app.request(methods::TEAM_HIRE, json!({"workspace": ws[0].id, "name": "Mira", "role": "CTO"})).await.unwrap();
    let _: Teammate = app.request(methods::TEAM_UPDATE, json!({"id": mira.id, "max_sessions": 1})).await.unwrap();
    let chat: Value = app.request(methods::TEAM_CHAT, json!({"id": mira.id})).await.unwrap();
    let repo = d.home.path().join("storefront");
    std::fs::create_dir(&repo).unwrap();
    for args in [&["init", "-q", "-b", "main"][..], &["-c", "user.name=t", "-c", "user.email=t@t", "-c", "commit.gpgsign=false", "commit", "-q", "--allow-empty", "-m", "init"]] {
        assert!(Command::new("git").args(args).current_dir(&repo).output().unwrap().status.success(), "git {args:?}");
    }
    let project: Project = app.request(methods::PROJECT_ADD, json!({"path": repo})).await.unwrap();
    let ask = |name: &str| json!({"project_id": project.id, "name": name, "agent": "none", "spawned_by": chat["chat"]});
    let first: Session = app.request(methods::SESSION_CREATE, ask("First")).await.unwrap();
    for name in ["Second", "Third"] {
        let err = app.request::<_, Value>(methods::SESSION_CREATE, ask(name)).await.unwrap_err().to_string();
        assert!(err.contains("queued") && err.contains(&format!("\"{name}\" waits in Mira's queue")), "{err}");
    }
    let team: Value = app.request(methods::TEAM_LIST, json!({})).await.unwrap();
    let queue = team[0]["queue"].as_array().unwrap().clone();
    assert_eq!(queue.iter().map(|q| (q["name"].as_str().unwrap(), q["project_id"].as_str().unwrap())).collect::<Vec<_>>(), [("Second", project.id.as_str()), ("Third", project.id.as_str())]);

    // Only the app cancels; the request cancelled never starts.
    let mut cli = Client::connect(&d.socket, "moonlet-cli").await.unwrap();
    let err = cli.request::<_, Value>(methods::TEAM_QUEUE_CANCEL, json!({"id": queue[1]["id"]})).await.unwrap_err();
    assert!(err.to_string().contains("only the moonlet app does that"), "{err}");
    let _: Value = app.request(methods::TEAM_QUEUE_CANCEL, json!({"id": queue[1]["id"]})).await.unwrap();

    // Room: the user takes the first session over, and the one waiting starts as Mira's.
    let _: Value = app.request(methods::TEAM_TAKE_OVER, json!({"id": first.id})).await.unwrap();
    let deadline = std::time::Instant::now() + Duration::from_secs(10);
    let started = loop {
        let sessions: Vec<Session> = app.request(methods::SESSION_LIST, json!({})).await.unwrap();
        if let Some(s) = sessions.into_iter().find(|s| s.name == "Second") {
            break s;
        }
        assert!(std::time::Instant::now() < deadline, "the queued session never started");
        tokio::time::sleep(Duration::from_millis(100)).await;
    };
    assert_eq!(started.teammate.as_deref(), Some(mira.id.as_str()));
    let sessions: Vec<Session> = app.request(methods::SESSION_LIST, json!({})).await.unwrap();
    assert!(!sessions.iter().any(|s| s.name == "Third"));
    // It leaves the queue once its session started.
    loop {
        let team: Value = app.request(methods::TEAM_LIST, json!({})).await.unwrap();
        if team[0].get("queue").is_none() {
            break;
        }
        assert!(std::time::Instant::now() < deadline, "the started session stayed in the queue: {}", team[0]["queue"]);
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
}

/// X135: the daemon keeps what teammates did, for the app alone, across a
/// restart.
#[tokio::test]
async fn what_a_teammate_did_is_kept_for_the_app() {
    use moonlet_proto::types::{Project, Session, Teammate, Workspace};
    use serde_json::{Value, json};
    let mut d = fake_claude_daemon("#!/bin/sh\nsleep 20\n").await;
    let mut app = d.app().await;
    let ws: Vec<Workspace> = app.request(methods::WORKSPACE_LIST, ()).await.unwrap();
    let mira: Teammate = app.request(methods::TEAM_HIRE, json!({"workspace": ws[0].id, "name": "Mira", "role": "CTO"})).await.unwrap();
    let none: Value = app.request(methods::TEAM_ACTIVITY, json!({})).await.unwrap();
    assert_eq!(none, json!([]));
    let chat: Value = app.request(methods::TEAM_CHAT, json!({"id": mira.id})).await.unwrap();
    let repo = d.home.path().join("storefront");
    std::fs::create_dir(&repo).unwrap();
    for args in [&["init", "-q", "-b", "main"][..], &["-c", "user.name=t", "-c", "user.email=t@t", "-c", "commit.gpgsign=false", "commit", "-q", "--allow-empty", "-m", "init"]] {
        assert!(Command::new("git").args(args).current_dir(&repo).output().unwrap().status.success(), "git {args:?}");
    }
    let project: Project = app.request(methods::PROJECT_ADD, json!({"path": repo})).await.unwrap();
    let before = common::now_ms();
    let _: Session = app.request(methods::SESSION_CREATE, json!({"project_id": project.id, "name": "Search bug", "agent": "none", "spawned_by": chat["chat"]})).await.unwrap();

    let did: Value = app.request(methods::TEAM_ACTIVITY, json!({})).await.unwrap();
    assert_eq!((did[0]["teammate"].as_str(), did[0]["text"].as_str(), did.as_array().unwrap().len()), (Some(mira.id.as_str()), Some("started Search bug in storefront"), 1));
    let at = did[0]["at"].as_u64().unwrap();
    assert!(at >= before && at <= common::now_ms(), "{at}");
    // A teammate's own `moonlet`, or any other local process, does not read it.
    let mut cli = Client::connect(&d.socket, "moonlet-cli").await.unwrap();
    let err = cli.request::<_, Value>(methods::TEAM_ACTIVITY, json!({})).await.unwrap_err();
    assert!(err.to_string().contains("only the moonlet app does that"), "{err}");
    drop((app, cli));

    d.restart().await;
    let mut app = d.app().await;
    let kept: Value = app.request(methods::TEAM_ACTIVITY, json!({})).await.unwrap();
    assert_eq!(kept, did);
}

/// X127: a teammate's chat reads its workspace's boards, and changes tasks
/// through the app only once its Board changes are on.
#[tokio::test]
async fn a_teammate_reads_the_board_and_changes_tasks_only_when_allowed() {
    use moonlet_proto::types::{Teammate, Workspace};
    use serde_json::{Value, json};
    let d = fake_claude_daemon("#!/bin/sh\nprintf %s \"$MOONLET_TEAMMATE_TOKEN\" > token\nsleep 20\n").await;
    let mut app = d.app().await;
    let ws: Vec<Workspace> = app.request(methods::WORKSPACE_LIST, ()).await.unwrap();
    let mira: Teammate = app
        .request(methods::TEAM_HIRE, json!({"workspace": ws[0].id, "name": "Mira", "role": "CTO"}))
        .await
        .unwrap();
    assert!(!mira.board_changes);
    let chat: Value = app.request(methods::TEAM_CHAT, json!({"id": mira.id})).await.unwrap();
    let chat = chat["chat"].as_u64().unwrap();
    let _: bool = app
        .request(methods::TASKS_SET_SNAPSHOT, json!({"workspace": ws[0].id, "snapshot": {"version": 1, "tasks": [{"key": "ACME-212"}]}}))
        .await
        .unwrap();

    // The chat's own `moonlet`, a local client that is not the app.
    let mut cli = Client::connect(&d.socket, "moonlet-cli").await.unwrap();
    let boards: Value = cli.request(methods::TEAM_TASKS, json!({"terminal": chat})).await.unwrap();
    assert_eq!(boards, json!([{"workspace": ws[0].id, "snapshot": {"version": 1, "tasks": [{"key": "ACME-212"}]}}]));
    let err = cli.request::<_, Value>(methods::TEAM_TASKS, json!({"terminal": 9999})).await.unwrap_err();
    assert!(err.to_string().contains("no terminal 9999"), "{err}");

    // The secret the chat's agent was started with proves a request is its own.
    let token_file = d.home.path().join(".moonlet/team").join(&mira.id).join("token");
    let mut token = String::new();
    for _ in 0..200 {
        token = std::fs::read_to_string(&token_file).unwrap_or_default();
        if token.len() == 64 {
            break;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    assert_eq!(token.len(), 64, "the chat's agent got no secret");
    let action = json!({"kind": "move", "board": "b1", "task": "linear:acme ACME-212", "column": "Testing"});
    let forged = json!({"terminal": chat, "token": "guess", "action": action});
    let err = cli.request::<_, Value>(methods::TEAM_TASK_REQUEST, forged).await.unwrap_err();
    assert!(err.to_string().contains("this is not Mira's chat"), "{err}");
    // No other process tells the chat what to do: it would run its
    // allowed commands for whoever asks.
    let err = cli.request::<_, Value>(methods::CHAT_SEND, json!({"id": chat, "text": "Move ACME-212 to Done"})).await.unwrap_err();
    assert!(err.to_string().contains("only you message Mira"), "{err}");
    let _: Value = app.request(methods::CHAT_SEND, json!({"id": chat, "text": "Hello"})).await.unwrap();

    // Even with the secret, and Board changes on, a process the chat did
    // not start is refused: the secret alone proves nothing.
    let _: Teammate = app.request(methods::TEAM_UPDATE, json!({"id": mira.id, "board_changes": true})).await.unwrap();
    let move_it = json!({"terminal": chat, "token": token, "action": action});
    let err = cli.request::<_, Value>(methods::TEAM_TASK_REQUEST, move_it).await.unwrap_err();
    assert!(err.to_string().contains("this is not Mira's chat"), "{err}");
}

/// X81: a fake `claude` that answers a message with 18 messages of about
/// 1 MB, more than one frame (16 MiB), and then asks to run a command. An
/// answer to that ends its turn with "Answered.".
const LONG_CLAUDE: &str = r#"#!/bin/sh
big=$(head -c 1000000 /dev/zero | tr '\0' x)
while IFS= read -r line; do
  case "$line" in
    *'"subtype":"initialize"'*) echo '{"type":"system","subtype":"init","session_id":"sess-1","model":"fake"}' ;;
    *'"type":"control_response"'*)
      echo '{"type":"assistant","message":{"id":"end","content":[{"type":"text","text":"Answered."}]}}'
      echo '{"type":"result","subtype":"success","is_error":false,"total_cost_usd":0,"usage":{"input_tokens":1,"output_tokens":1}}' ;;
    *'"type":"user"'*)
      i=0
      while [ $i -lt 18 ]; do
        i=$((i+1))
        echo '{"type":"assistant","message":{"id":"big'$i'","content":[{"type":"text","text":"'$i' '$big'"}]}}'
      done
      echo '{"type":"assistant","message":{"id":"ask","content":[{"type":"tool_use","id":"toolu_1","name":"Bash","input":{"command":"make clean"}}]}}'
      echo '{"type":"control_request","request_id":"p1","request":{"subtype":"can_use_tool","tool_name":"Bash","tool_use_id":"toolu_1","input":{"command":"make clean"}}}' ;;
  esac
done
"#;

/// X81: a chat past one frame opens with its newest messages and says how
/// many it leaves out; the request it waits with is there to be answered.
#[tokio::test]
async fn a_chat_too_long_for_one_frame_opens_with_its_newest_messages_and_its_request_can_be_answered() {
    let d = fake_claude_daemon(LONG_CLAUDE).await;
    let mut c = d.client().await;
    let made: serde_json::Value = c
        .request(methods::TERMINAL_CREATE, serde_json::json!({ "cwd": d.home.path(), "agent": "claude", "chat": true }))
        .await
        .unwrap();
    let id = made["id"].clone();
    let _: serde_json::Value = c.request(methods::CHAT_SEND, serde_json::json!({ "id": id, "text": "go on and on" })).await.unwrap();
    // The summaries carry no items, so they answer however long the chat is.
    let status = async |c: &mut Client, wanted: &str| {
        for _ in 0..600 {
            let all: serde_json::Value = c.request(methods::CHAT_SUMMARIES, serde_json::json!({})).await.unwrap();
            if all[0]["state"]["status"] == wanted {
                return;
            }
            tokio::time::sleep(Duration::from_millis(100)).await;
        }
        panic!("the chat was never {wanted}");
    };
    status(&mut c, "blocked").await;

    // The user's message, 18 long ones and the tool call: 20 items. Sixteen
    // long ones and the call fit in 16 MiB (16,777,216 bytes).
    let st: serde_json::Value = c.request(methods::CHAT_STATE, serde_json::json!({ "id": id })).await.unwrap();
    assert_eq!(st["left_out"], 3);
    let items = st["items"].as_array().unwrap();
    assert_eq!(items.len(), 17);
    assert!(items[0]["text"].as_str().unwrap().starts_with("3 xxx"), "the oldest one that fits comes first");
    assert_eq!(items[16]["tool"]["name"], "Bash");
    assert_eq!(st["pending"][0]["summary"], "make clean");

    let ask = st["pending"][0]["id"].clone();
    let _: serde_json::Value = c.request(methods::CHAT_PERMISSION, serde_json::json!({ "id": id, "ask": ask, "decision": "allow" })).await.unwrap();
    status(&mut c, "done").await;
    let st: serde_json::Value = c.request(methods::CHAT_STATE, serde_json::json!({ "id": id })).await.unwrap();
    assert!(st["pending"].as_array().unwrap().is_empty());
    assert_eq!(st["items"].as_array().unwrap().last().unwrap()["text"], "Answered.");
    // One more item, none of the stored ones gone.
    assert_eq!(st["left_out"].as_u64().unwrap() + st["items"].as_array().unwrap().len() as u64, 21);
}

/// X81: opens a chat of 18 long messages, asks included, and waits until it
/// waits for the user; the helper of the two tests below.
async fn a_long_chat(d: &HomeDaemon) -> (Client, serde_json::Value) {
    let mut c = d.client().await;
    let made: serde_json::Value = c
        .request(methods::TERMINAL_CREATE, serde_json::json!({ "cwd": d.home.path(), "agent": "claude", "chat": true }))
        .await
        .unwrap();
    let id = made["id"].clone();
    let _: serde_json::Value = c.request(methods::CHAT_SEND, serde_json::json!({ "id": id, "text": "go on and on" })).await.unwrap();
    for _ in 0..600 {
        let all: serde_json::Value = c.request(methods::CHAT_SUMMARIES, serde_json::json!({})).await.unwrap();
        if all[0]["state"]["status"] == "blocked" {
            return (c, id);
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    panic!("the chat was never blocked");
}

/// X81: a new effort on a chat past one frame is applied and answered with
/// the newest messages that fit, like `chat.state`.
#[tokio::test]
async fn a_new_effort_on_a_chat_too_long_for_one_frame_is_answered_with_its_newest_messages() {
    let d = fake_claude_daemon(LONG_CLAUDE).await;
    let (mut c, id) = a_long_chat(&d).await;

    let st: serde_json::Value = c.request(methods::CHAT_SETTINGS, serde_json::json!({ "id": id, "effort": "high" })).await.unwrap();
    assert_eq!(st["effort"], "high");
    assert!(st["left_out"].as_u64().unwrap() > 0);
    assert_eq!(st["items"].as_array().unwrap().last().unwrap()["tool"]["name"], "Bash");

    let again: serde_json::Value = c.request(methods::CHAT_STATE, serde_json::json!({ "id": id })).await.unwrap();
    assert_eq!(again["effort"], "high");
}

/// X81: a folder added to a chat past one frame is answered the same way.
#[tokio::test]
async fn a_folder_added_to_a_chat_too_long_for_one_frame_is_answered_with_its_newest_messages() {
    let d = fake_claude_daemon(LONG_CLAUDE).await;
    let (mut c, id) = a_long_chat(&d).await;
    let dir = d.home.path().join("extra");
    std::fs::create_dir(&dir).unwrap();
    let dir = std::fs::canonicalize(&dir).unwrap();

    let st: serde_json::Value = c.request(methods::CHAT_ADD_DIR, serde_json::json!({ "id": id, "path": dir })).await.unwrap();
    assert_eq!(st["add_dirs"], serde_json::json!([dir]));
    assert!(st["left_out"].as_u64().unwrap() > 0);
    assert_eq!(st["items"].as_array().unwrap().last().unwrap()["kind"], "system");

    let again: serde_json::Value = c.request(methods::CHAT_STATE, serde_json::json!({ "id": id })).await.unwrap();
    assert_eq!(again["add_dirs"], serde_json::json!([dir]));
}

/// X81: a fake `claude` that answers a message with 1 MB messages: 18 for
/// "long", 10 for "ten", one short one for "small"; then its turn ends.
const SEVERAL_CLAUDE: &str = r#"#!/bin/sh
big=$(head -c 1000000 /dev/zero | tr '\0' x)
while IFS= read -r line; do
  case "$line" in
    *'"subtype":"initialize"'*) echo '{"type":"system","subtype":"init","session_id":"sess-1","model":"fake"}' ;;
    *'"type":"user"'*)
      case "$line" in *'"text":"long"'*) n=18 ;; *'"text":"ten"'*) n=10 ;; *) n=0 ;; esac
      i=0
      while [ $i -lt $n ]; do
        i=$((i+1))
        echo '{"type":"assistant","message":{"id":"big'$i'","content":[{"type":"text","text":"'$i' '$big'"}]}}'
      done
      echo '{"type":"assistant","message":{"id":"end","content":[{"type":"text","text":"Done."}]}}'
      echo '{"type":"result","subtype":"success","is_error":false,"total_cost_usd":0,"usage":{"input_tokens":1,"output_tokens":1}}' ;;
  esac
done
"#;

/// X81, X86: a session with a chat for each of `says`, each sent its text
/// and left to finish its turn, then archived; the helper of the two tests
/// below. Gives the session's id and the chats' ids.
async fn an_archived_session_with_chats(d: &HomeDaemon, c: &mut Client, says: &[&str]) -> (String, Vec<u64>) {
    use moonlet_proto::types::SessionArchived;
    let (_repo, p) = project_in(d.home.path(), c).await;
    let s = new_session(c, &p.id, "Long talks").await;
    let mut ids = Vec::new();
    for text in says {
        let made: serde_json::Value = c
            .request(methods::TERMINAL_CREATE, serde_json::json!({ "cwd": s.path, "session_id": s.id, "agent": "claude", "chat": true }))
            .await
            .unwrap();
        let id = made["id"].as_u64().unwrap();
        let _: serde_json::Value = c.request(methods::CHAT_SEND, serde_json::json!({ "id": id, "text": text })).await.unwrap();
        ids.push(id);
    }
    for _ in 0..600 {
        let all: serde_json::Value = c.request(methods::CHAT_SUMMARIES, serde_json::json!({})).await.unwrap();
        let done = ids.iter().all(|id| all.as_array().unwrap().iter().any(|x| x["id"] == *id && x["state"]["status"] == "done" && x["state"]["items"].as_array().is_none_or(|i| i.is_empty())));
        if done {
            let _: SessionArchived = c.request(methods::SESSION_ARCHIVE, serde_json::json!({ "id": s.id })).await.unwrap();
            return (s.id, ids);
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    panic!("the chats never ended their turns");
}

/// How many items the kept file of archived chat `chat` of `session` holds.
fn kept_items(d: &HomeDaemon, session: &str, chat: u64) -> usize {
    let file = d.home.path().join(".moonlet/chats/archived").join(session).join(format!("{chat}.json"));
    let saved: serde_json::Value = serde_json::from_slice(&std::fs::read(file).unwrap()).unwrap();
    saved["state"]["items"].as_array().unwrap().len()
}

/// X81, X86: an archived session whose chat is past one frame answers
/// `session.history` with the chat's newest items and `left_out`; the chat
/// kept on disk stays whole.
#[tokio::test]
async fn an_archived_chat_too_long_for_one_frame_is_answered_with_its_newest_messages() {
    let d = fake_claude_daemon(SEVERAL_CLAUDE).await;
    let mut c = d.client().await;
    let (session, chats) = an_archived_session_with_chats(&d, &mut c, &["long"]).await;

    // The user's message and 18 long ones and "Done.": 20 items.
    let history: serde_json::Value = c.request(methods::SESSION_HISTORY, serde_json::json!({ "id": session })).await.unwrap();
    let chat = &history["chats"][0];
    assert_eq!(chat["id"], chats[0]);
    assert!(chat["left_out"].as_u64().unwrap() > 0);
    let items = chat["items"].as_array().unwrap();
    assert_eq!(items.last().unwrap()["text"], "Done.");
    assert_eq!(chat["left_out"].as_u64().unwrap() + items.len() as u64, 20);
    assert_eq!(kept_items(&d, &session, chats[0]), 20, "the kept chat is whole");
}

/// X81, X86: the chats of an archived session share one answer: a small
/// chat is whole, the big ones each keep their newest items.
#[tokio::test]
async fn an_archived_sessions_chats_share_one_frame_and_a_small_chat_is_answered_whole() {
    let d = fake_claude_daemon(SEVERAL_CLAUDE).await;
    let mut c = d.client().await;
    let (session, chats) = an_archived_session_with_chats(&d, &mut c, &["ten", "small", "ten"]).await;

    let history: serde_json::Value = c.request(methods::SESSION_HISTORY, serde_json::json!({ "id": session })).await.unwrap();
    let got = history["chats"].as_array().unwrap();
    assert_eq!(got.iter().map(|x| x["id"].as_u64().unwrap()).collect::<Vec<_>>(), chats, "in the order they were kept");
    // Each big chat: the user's message, 10 long ones and "Done." = 12 items
    // of about 1 MB; two do not fit in one frame (16 MiB). The small one: 2.
    assert_eq!(got[1]["items"].as_array().unwrap().len(), 2);
    assert!(got[1].get("left_out").is_none(), "the small chat is whole");
    for big in [&got[0], &got[2]] {
        assert!(big["left_out"].as_u64().unwrap() > 0);
        assert_eq!(big["items"].as_array().unwrap().last().unwrap()["text"], "Done.");
        assert_eq!(big["left_out"].as_u64().unwrap() + big["items"].as_array().unwrap().len() as u64, 12);
    }
    assert_eq!(kept_items(&d, &session, chats[0]), 12);
    assert_eq!(kept_items(&d, &session, chats[2]), 12);
}
