//! `moonlet design` against a real daemon (X64): what the sync agent runs in
//! its design system's folder. Needs `moonletd` built next to this test
//! binary (`cargo test --workspace`).

#[path = "../../moonletd/tests/common/logs.rs"]
mod logs;
use logs::KeepLogs;

use std::path::{Path, PathBuf};
use std::process::{Command, Output, Stdio};
use std::time::Duration;

use moonlet_core::client::{Client, wait_for_socket};
use moonlet_proto::methods;
use moonlet_proto::types::{Project, Workspace};

fn target_bin(name: &str) -> PathBuf {
    // Built binaries sit in the profile's folder (`target/debug`), a varying
    // number of levels above this test's own executable: Rust 1.100's cargo
    // puts test executables deeper than before.
    let exe = std::env::current_exe().unwrap();
    exe.ancestors()
        .skip(1)
        .map(|dir| dir.join(name))
        .find(|p| p.is_file())
        .unwrap_or_else(|| {
            panic!(
                "{name} missing above {}: run `cargo test --workspace`",
                exe.display()
            )
        })
}

struct Daemon {
    home: tempfile::TempDir,
    socket: PathBuf,
    child: std::process::Child,
}

impl Daemon {
    async fn start() -> Daemon {
        Self::start_in(tempfile::tempdir().unwrap(), &[]).await
    }

    /// A daemon on the scratch folder `home`, with `env` added.
    async fn start_in(home: tempfile::TempDir, env: &[(&str, String)]) -> Daemon {
        let socket = home.path().join("run/d.sock");
        let child = Command::new(target_bin("moonletd"))
            .arg("daemon")
            .env("MOONLET_TEST_APP_EXE", std::env::current_exe().unwrap())
            .env("MOONLET_EXIT_WITH", std::process::id().to_string())
            .env("MOONLET_HOME", home.path())
            .env("MOONLET_SOCK", &socket)
            .envs(env.iter().map(|(k, v)| (*k, v.as_str())))
            .env_remove("CLAUDE_CONFIG_DIR")
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .keep_logs(home.path())
            .spawn()
            .unwrap();
        wait_for_socket(&socket, Duration::from_secs(15))
            .await
            .unwrap();
        Daemon {
            home,
            socket,
            child,
        }
    }

    /// A daemon whose agents find a fake `claude` that answers every message
    /// at once: its HOME is the scratch folder, whose rc files put the fake
    /// first on the login shell's PATH, so no real Claude Code ever starts.
    async fn with_fake_claude() -> Daemon {
        use std::os::unix::fs::PermissionsExt;
        let home = tempfile::tempdir().unwrap();
        let bin = home.path().join("bin");
        std::fs::create_dir_all(&bin).unwrap();
        std::fs::write(
            bin.join("claude"),
            r#"#!/bin/sh
while IFS= read -r line; do
  case "$line" in
    *'"subtype":"initialize"'*) echo '{"type":"system","subtype":"init","session_id":"s1","model":"fake"}' ;;
    *'"type":"user"'*) echo '{"type":"result","subtype":"success","is_error":false,"total_cost_usd":0,"usage":{"input_tokens":1,"output_tokens":1}}' ;;
  esac
done
"#,
        )
        .unwrap();
        std::fs::set_permissions(bin.join("claude"), std::fs::Permissions::from_mode(0o755)).unwrap();
        let first = format!("PATH=\"{}:$PATH\"; export PATH\n", bin.display());
        for rc in [".profile", ".zshenv", ".zprofile", ".zshrc", ".bash_profile"] {
            std::fs::write(home.path().join(rc), &first).unwrap();
        }
        let env = [
            ("HOME", home.path().display().to_string()),
            ("PATH", format!("{}:/usr/bin:/bin", bin.display())),
        ];
        Self::start_in(home, &env).await
    }

    /// `moonlet <args>` in folder `cwd`, outside any moonlet terminal.
    fn moonlet(&self, cwd: &Path, args: &[&str]) -> Output {
        Command::new(env!("CARGO_BIN_EXE_moonlet"))
            .args(args)
            .current_dir(cwd)
            .env("MOONLET_HOME", self.home.path())
            .env("MOONLET_SOCK", &self.socket)
            .env_remove("MOONLET_TERMINAL_ID")
            .output()
            .unwrap()
    }
}

impl Daemon {
    /// `moonlet <args>` in folder `cwd`, as an agent in terminal `terminal`
    /// runs it.
    fn moonlet_as(&self, cwd: &Path, terminal: u32, args: &[&str]) -> Output {
        Command::new(env!("CARGO_BIN_EXE_moonlet"))
            .args(args)
            .current_dir(cwd)
            .env("MOONLET_HOME", self.home.path())
            .env("MOONLET_SOCK", &self.socket)
            .env("MOONLET_TERMINAL_ID", terminal.to_string())
            .output()
            .unwrap()
    }
}

impl Drop for Daemon {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

fn text(o: &Output) -> String {
    String::from_utf8_lossy(&o.stdout).into_owned()
}

#[tokio::test]
async fn the_sync_agent_reports_checks_and_records_from_its_folder() {
    // `design system new` starts the sync agent: a fake claude, never a real one.
    let d = Daemon::with_fake_claude().await;
    let repo = d.home.path().join("repo");
    std::fs::create_dir_all(repo.join("src")).unwrap();
    std::fs::write(
        repo.join("src/ui.tsx"),
        "export const Button = () => null;\n",
    )
    .unwrap();
    for args in [
        vec!["init", "-q", "-b", "main"],
        vec!["add", "-A"],
        vec![
            "-c",
            "user.name=t",
            "-c",
            "user.email=t@t",
            "commit",
            "-q",
            "-m",
            "init",
        ],
    ] {
        assert!(
            Command::new("git")
                .args(&args)
                .current_dir(&repo)
                .output()
                .unwrap()
                .status
                .success()
        );
    }
    let mut c = Client::connect_app(&d.socket, d.home.path()).await.unwrap();
    let ws: Workspace = c
        .request(
            methods::WORKSPACE_CREATE,
            serde_json::json!({"name": "1devstudio", "color": "clay"}),
        )
        .await
        .unwrap();
    let _: Project = c
        .request(methods::PROJECT_ADD, serde_json::json!({"path": repo}))
        .await
        .unwrap();

    let new = d.moonlet(
        d.home.path(),
        &[
            "design",
            "system",
            "new",
            "moonlet desktop",
            "--from",
            "repo",
            "--workspace",
            &ws.id,
        ],
    );
    assert!(
        new.status.success(),
        "{}",
        String::from_utf8_lossy(&new.stderr)
    );
    assert_eq!(text(&new), "moonlet-desktop\n");

    let dir = d
        .home
        .path()
        .join("design")
        .join("library")
        .join("systems/moonlet-desktop");
    for (path, body) in [
        ("styles.css", "@import \"components.css\";\n"),
        ("components.css", ".btn { color: var(--color-fg); }\n"),
        (
            "components/buttons/button/button.html",
            "<!-- @dsCard group=\"Buttons\" source=\"src/ui.tsx\" -->\n<button class=\"btn\">Run</button>\n",
        ),
    ] {
        std::fs::create_dir_all(dir.join(path).parent().unwrap()).unwrap();
        std::fs::write(dir.join(path), body).unwrap();
    }
    let card_dir = dir.join("components/buttons/button");

    // In its folder, the agent's commands need no --workspace or --system.
    assert!(
        d.moonlet(
            &card_dir,
            &["design", "system", "progress", "cards", "1", "of", "1"]
        )
        .status
        .success()
    );
    let list: serde_json::Value =
        serde_json::from_str(&text(&d.moonlet(&dir, &["design", "system", "ls"]))).unwrap();
    assert_eq!(
        (list[0]["step"].as_str(), list[0]["step_summary"].as_str()),
        (Some("cards"), Some("1 of 1"))
    );

    let check = d.moonlet(&dir, &["design", "check"]);
    assert_eq!(check.status.code(), Some(1));
    let problems: serde_json::Value = serde_json::from_str(&text(&check)).unwrap();
    assert_eq!(problems[0]["kind"], "unknown_token");
    assert_eq!(
        problems[0]["message"],
        "var(--color-fg) is not defined in styles.css or the files it imports"
    );

    assert!(
        d.moonlet(&dir, &["design", "system", "synced"])
            .status
            .success()
    );
    let list: serde_json::Value = serde_json::from_str(&text(&d.moonlet(
        d.home.path(),
        &["design", "system", "ls", "--workspace", &ws.id],
    )))
    .unwrap();
    assert_eq!(list[0]["step"], serde_json::Value::Null);
    assert!(
        list[0]["synced_commit"]
            .as_str()
            .is_some_and(|c| !c.is_empty())
    );

    // Outside any design folder or session, it says what it needs.
    let lost = d.moonlet(d.home.path(), &["design", "check"]);
    assert!(!lost.status.success());
    assert!(String::from_utf8_lossy(&lost.stderr).contains("no workspace"));
}

/// The agent's commands act only on the system of the folder they run in:
/// they take no `--system` or `--workspace`, so an agent cannot report a
/// step or record a sync of another system.
#[tokio::test]
async fn the_sync_agents_commands_act_only_on_the_system_of_their_folder() {
    let d = Daemon::start().await;
    let mut c = Client::connect_app(&d.socket, d.home.path()).await.unwrap();
    let ws: Workspace = c
        .request(
            methods::WORKSPACE_CREATE,
            serde_json::json!({"name": "1devstudio", "color": "clay"}),
        )
        .await
        .unwrap();
    for name in ["alpha", "beta"] {
        let _: serde_json::Value = c
            .request(
                methods::DESIGN_SYSTEM_CREATE,
                serde_json::json!({"workspace": ws.id, "name": name, "sources": [], "agent": false}),
            )
            .await
            .unwrap();
    }
    let alpha = d
        .home
        .path()
        .join("design")
        .join("library")
        .join("systems/alpha");
    for args in [
        vec!["design", "system", "progress", "cards", "--system", "beta"],
        vec![
            "design",
            "system",
            "progress",
            "cards",
            "--workspace",
            &ws.id,
        ],
        vec!["design", "system", "synced", "--system", "beta"],
        vec!["design", "system", "synced", "--workspace", &ws.id],
    ] {
        let out = d.moonlet(&alpha, &args);
        assert!(!out.status.success(), "{args:?} was accepted");
    }
    let list: serde_json::Value =
        serde_json::from_str(&text(&d.moonlet(&alpha, &["design", "system", "ls"]))).unwrap();
    let state: Vec<(&str, &serde_json::Value, &serde_json::Value)> = list
        .as_array()
        .unwrap()
        .iter()
        .map(|s| (s["slug"].as_str().unwrap(), &s["step"], &s["synced_at"]))
        .collect();
    assert_eq!(
        state,
        vec![
            ("alpha", &serde_json::Value::Null, &serde_json::Value::Null),
            ("beta", &serde_json::Value::Null, &serde_json::Value::Null),
        ]
    );
    // Outside a system's folder, they say where to run them.
    let lost = d.moonlet(d.home.path(), &["design", "system", "progress", "cards"]);
    assert!(!lost.status.success());
}

/// A design system with a button card of two variants and a field card
/// whose mount is empty, for `--render` and `snap` (X64).
async fn render_system(d: &Daemon) -> PathBuf {
    let mut c = Client::connect_app(&d.socket, d.home.path()).await.unwrap();
    let ws: Workspace = c
        .request(
            methods::WORKSPACE_CREATE,
            serde_json::json!({"name": "1devstudio", "color": "clay"}),
        )
        .await
        .unwrap();
    let _: serde_json::Value = c
        .request(
            methods::DESIGN_SYSTEM_CREATE,
            serde_json::json!({"workspace": ws.id, "name": "storefront", "sources": [], "agent": false}),
        )
        .await
        .unwrap();
    let dir = d
        .home
        .path()
        .join("design")
        .join("library")
        .join("systems/storefront");
    for (path, body) in [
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
        std::fs::write(dir.join(path), body).unwrap();
    }
    dir
}

/// A stand-in for the moonlet app: it renders cards for the daemon, finds
/// the field's empty mount bad, and snaps a 6 KB PNG.
async fn fake_app(d: &Daemon) {
    use moonlet_proto::{Frame, Message};
    let mut app = Client::connect_app(&d.socket, d.home.path()).await.unwrap();
    let _: serde_json::Value = app
        .request(methods::DESIGN_RENDER_READY, serde_json::json!({}))
        .await
        .unwrap();
    tokio::spawn(async move {
        while let Ok(Some(f)) = app.next_frame().await {
            let Frame::Json(Message::Event { name, data }) = f else {
                continue;
            };
            if name != methods::EV_DESIGN_RENDER {
                continue;
            }
            let mut done = serde_json::json!({"id": data["id"]});
            if data["want"] == "png" {
                // The PNG signature, then 6 KB of zeros.
                done["png_base64"] = format!("iVBORw0KGgo{}", "A".repeat(8181)).into();
            } else if data["path"]
                .as_str()
                .is_some_and(|p| p.ends_with("field.html"))
            {
                done["metrics"] = serde_json::json!({"flags": ["rootEmpty", "bad"]});
            } else {
                done["metrics"] = serde_json::json!({"flags": []});
            }
            let _: serde_json::Value = app
                .request(methods::DESIGN_RENDER_DONE, done)
                .await
                .unwrap();
        }
    });
}

// Multi-threaded: the stand-in app answers while the CLI blocks this thread.
#[tokio::test(flavor = "multi_thread")]
async fn the_sync_agent_renders_its_cards_and_snaps_one_from_its_folder() {
    let d = Daemon::start().await;
    let dir = render_system(&d).await;
    fake_app(&d).await;

    let check = d.moonlet(&dir, &["design", "check", "--render"]);
    // A bad card fails the check, as a problem does.
    assert_eq!(check.status.code(), Some(1));
    let out: serde_json::Value = serde_json::from_str(&text(&check)).unwrap();
    assert_eq!(
        out["render"],
        serde_json::json!({"total": 2, "bad": 1, "thin": 0, "variants_identical": 0})
    );
    assert!(dir.join(".cache/render-check.json").is_file());

    let card_dir = dir.join("components/buttons/button");
    let snap = d.moonlet(
        &card_dir,
        &[
            "design",
            "snap",
            "button.html",
            "--variant",
            "ghost",
            "--viewport",
            "600x400",
        ],
    );
    assert!(
        snap.status.success(),
        "{}",
        String::from_utf8_lossy(&snap.stderr)
    );
    let shot: serde_json::Value = serde_json::from_str(&text(&snap)).unwrap();
    assert_eq!(shot["blank"], false);
    let path = PathBuf::from(shot["path"].as_str().unwrap());
    assert!(
        path.ends_with(".cache/screenshots/components/buttons/button/button--ghost-600x400.png"),
        "{path:?}"
    );
    assert!(path.is_file());

    // Only a card of the system the command runs in.
    let other = d.moonlet(&dir, &["design", "snap", "../../../../README.md"]);
    assert!(!other.status.success());
    let bad = d.moonlet(&dir, &["design", "snap", "x.html", "--viewport", "wide"]);
    assert!(!bad.status.success());
}

#[tokio::test]
async fn without_the_app_render_and_snap_say_to_open_moonlet() {
    let d = Daemon::start().await;
    let dir = render_system(&d).await;
    // The check prints its problems, then fails with why nothing rendered.
    let check = d.moonlet(&dir, &["design", "check", "--render"]);
    assert_eq!(check.status.code(), Some(1));
    let out: serde_json::Value = serde_json::from_str(&text(&check)).unwrap();
    assert_eq!(out["problems"], serde_json::json!([]));
    assert_eq!(out["render"], serde_json::Value::Null);
    assert_eq!(
        String::from_utf8_lossy(&check.stderr),
        "moonlet: Open moonlet to render cards\n"
    );
    for args in [vec!["design", "snap", "components/buttons/button/button.html"]] {
        let out = d.moonlet(&dir, &args);
        assert!(!out.status.success(), "{args:?}");
        assert!(
            String::from_utf8_lossy(&out.stderr).contains("Open moonlet to render cards"),
            "{args:?}: {}",
            String::from_utf8_lossy(&out.stderr)
        );
    }
    // The check without --render needs no app.
    let plain = d.moonlet(&dir, &["design", "check"]);
    assert_eq!(plain.status.code(), Some(0), "{}", text(&plain));
}

/// A workspace with the design system `moonlet-desktop` (no sync agent);
/// returns the workspace's id.
async fn workspace_with_system(d: &Daemon) -> String {
    let mut c = Client::connect_app(&d.socket, d.home.path()).await.unwrap();
    let ws: Workspace = c
        .request(
            methods::WORKSPACE_CREATE,
            serde_json::json!({"name": "1devstudio", "color": "clay"}),
        )
        .await
        .unwrap();
    let _: serde_json::Value = c
        .request(
            methods::DESIGN_SYSTEM_CREATE,
            serde_json::json!({"workspace": ws.id, "name": "moonlet desktop", "sources": [], "agent": false}),
        )
        .await
        .unwrap();
    ws.id
}

/// The next event `event` that `c` gets, within 10 s.
async fn next_event(c: &mut Client, event: &str) -> serde_json::Value {
    use moonlet_proto::{Frame, Message};
    let deadline = tokio::time::Instant::now() + Duration::from_secs(10);
    loop {
        let f = tokio::time::timeout_at(deadline, c.next_frame())
            .await
            .unwrap_or_else(|_| panic!("no {event}"))
            .unwrap()
            .unwrap();
        if let Frame::Json(Message::Event { name, data }) = f
            && name == event
        {
            return data;
        }
    }
}

fn json(o: &Output) -> serde_json::Value {
    assert!(
        o.status.success(),
        "{}",
        String::from_utf8_lossy(&o.stderr)
    );
    serde_json::from_str(&text(o)).unwrap()
}

/// X65: `moonlet design new|ls|open|rm` make, list, show and remove a
/// workspace's designs over the daemon's socket, the workspace coming from
/// the folder the command runs in.
#[tokio::test]
async fn designs_are_made_listed_opened_and_removed_from_the_cli() {
    let d = Daemon::with_fake_claude().await;
    let ws = workspace_with_system(&d).await;
    // The workspace's own design folder: its system is the library's (X95).
    let here = d.home.path().join("design").join(&ws);
    std::fs::create_dir_all(&here).unwrap();

    let made = json(&d.moonlet(
        &here,
        &[
            "design",
            "new",
            "--system",
            "moonlet-desktop",
            "--name",
            "Settings page",
            "A settings page with General and Git sections",
        ],
    ));
    assert_eq!(
        (&made["slug"], &made["name"], &made["kind"], &made["system"]),
        (
            &serde_json::json!("settings-page"),
            &serde_json::json!("Settings page"),
            &serde_json::json!("workspace"),
            &serde_json::json!("moonlet-desktop")
        )
    );
    assert!(made["agent"].is_u64(), "{made}");
    // Without --name, the brief's first words name it.
    let unnamed = json(&d.moonlet(
        &here,
        &["design", "new", "--system", "moonlet-desktop", "Pricing table for three plans, monthly and yearly"],
    ));
    assert_eq!(unnamed["name"], "Pricing table for three plans");

    let list = json(&d.moonlet(&here, &["design", "ls"]));
    let slugs: Vec<&str> = list.as_array().unwrap().iter().map(|d| d["slug"].as_str().unwrap()).collect();
    assert_eq!(slugs, vec!["pricing-table-for-three-plans", "settings-page"]);

    let mut app = Client::connect_app(&d.socket, d.home.path()).await.unwrap();
    let opened = d.moonlet(&here, &["design", "open", "settings-page"]);
    assert!(opened.status.success(), "{}", String::from_utf8_lossy(&opened.stderr));
    assert_eq!(
        next_event(&mut app, methods::EV_DESIGN_OPEN).await,
        serde_json::json!({"workspace": ws, "slug": "settings-page", "name": "Settings page"})
    );

    let removed = d.moonlet(&here, &["design", "rm", "settings-page"]);
    assert!(removed.status.success(), "{}", String::from_utf8_lossy(&removed.stderr));
    let list = json(&d.moonlet(d.home.path(), &["design", "ls", "--workspace", &ws]));
    assert_eq!(list.as_array().unwrap().len(), 1, "{list}");
    assert!(!here.join("designs/settings-page").exists());

    // Outside any design folder or session, it says what it needs.
    let lost = d.moonlet(d.home.path(), &["design", "ls"]);
    assert!(!lost.status.success());
    assert!(String::from_utf8_lossy(&lost.stderr).contains("no workspace"));
}

/// X65: in its folder, a design's agent checks its pages with `moonlet design
/// check`, and `--fix` gives the missing ids; from elsewhere the design is
/// named.
#[tokio::test]
async fn a_designs_agent_checks_and_fixes_its_pages_from_its_folder() {
    let d = Daemon::with_fake_claude().await;
    let ws = workspace_with_system(&d).await;
    let mut c = Client::connect_app(&d.socket, d.home.path()).await.unwrap();
    let _: serde_json::Value = c
        .request(
            methods::DESIGN_CREATE,
            serde_json::json!({"workspace": ws, "name": "Settings page", "system": "moonlet-desktop", "brief": "b"}),
        )
        .await
        .unwrap();
    let dir = d.home.path().join("design").join(&ws).join("designs/settings-page");
    std::fs::write(
        dir.join("pages/index.html"),
        "<html><head><link rel=\"stylesheet\" href=\"../../../systems/moonlet-desktop/styles.css\"></head>\n<body data-mid=\"m1\">\n<h1>Settings</h1>\n</body></html>\n",
    )
    .unwrap();

    let check = d.moonlet(&dir.join("pages"), &["design", "check"]);
    assert_eq!(check.status.code(), Some(1), "{}", String::from_utf8_lossy(&check.stderr));
    let problems: serde_json::Value = serde_json::from_str(&text(&check)).unwrap();
    assert_eq!(
        problems,
        serde_json::json!([{"path": "pages/index.html", "line": 3, "kind": "missing_mid", "message": "<h1> has no data-mid"}])
    );
    let fixed = d.moonlet(&dir, &["design", "check", "--fix"]);
    assert_eq!(fixed.status.code(), Some(0), "{}", String::from_utf8_lossy(&fixed.stderr));
    assert_eq!(serde_json::from_str::<serde_json::Value>(&text(&fixed)).unwrap(), serde_json::json!([]));
    assert!(std::fs::read_to_string(dir.join("pages/index.html")).unwrap().contains("<h1 data-mid=\"m2\">Settings</h1>"));
    let named = d.moonlet(d.home.path(), &["design", "check", "settings-page", "--workspace", &ws]);
    assert_eq!(named.status.code(), Some(0), "{}", String::from_utf8_lossy(&named.stderr));
}

/// X65 entry 12: in a session, `moonlet design new --here` makes a session
/// design in the session's worktree on the workspace's design system built
/// from the session's project, prints it, and has the app show it in the
/// session; when several design systems are built from the project it asks
/// for `--system`. `design check --here` checks its pages.
#[tokio::test]
async fn a_sessions_agent_makes_a_session_design_with_design_new_here() {
    use moonlet_proto::types::{Section, Session};
    let d = Daemon::with_fake_claude().await;
    let repo = d.home.path().join("repo");
    std::fs::create_dir_all(&repo).unwrap();
    std::fs::write(repo.join("README.md"), "# moonlet\n").unwrap();
    for args in [vec!["init", "-q", "-b", "main"], vec!["add", "-A"], vec!["-c", "user.name=t", "-c", "user.email=t@t", "commit", "-q", "-m", "init"]] {
        assert!(Command::new("git").args(&args).current_dir(&repo).output().unwrap().status.success());
    }
    let mut c = Client::connect_app(&d.socket, d.home.path()).await.unwrap();
    let ws: Workspace = c.request(methods::WORKSPACE_CREATE, serde_json::json!({"name": "1devstudio", "color": "clay"})).await.unwrap();
    let sec: Section = c.request(methods::SECTION_CREATE, serde_json::json!({"workspace_id": ws.id, "name": "Apps"})).await.unwrap();
    let project: Project = c.request(methods::SECTION_ADD_PROJECT, serde_json::json!({"id": sec.id, "path": repo})).await.unwrap();
    let system = |name: &str, sources: serde_json::Value| {
        serde_json::json!({"workspace": ws.id, "name": name, "sources": sources, "agent": false})
    };
    let _: serde_json::Value = c.request(methods::DESIGN_SYSTEM_CREATE, system("moonlet desktop", serde_json::json!([{"project": project.id}]))).await.unwrap();
    let _: serde_json::Value = c.request(methods::DESIGN_SYSTEM_CREATE, system("storefront", serde_json::json!([]))).await.unwrap();
    let session: Session = c
        .request(methods::SESSION_CREATE, serde_json::json!({"project_id": project.id, "name": "Settings", "agent": "none", "workspace_id": ws.id}))
        .await
        .unwrap();
    let (worktree, terminal) = (PathBuf::from(&session.path), session.terminals[0]);

    let mut app = Client::connect_app(&d.socket, d.home.path()).await.unwrap();
    let made = json(&d.moonlet_as(&worktree, terminal, &["design", "new", "--here", "Prototype the settings page"]));
    let dir = worktree.join("docs/design/prototype-the-settings-page");
    assert_eq!(
        (&made["slug"], &made["kind"], &made["session"], &made["system"], &made["path"]),
        (
            &serde_json::json!("prototype-the-settings-page"),
            &serde_json::json!("session"),
            &serde_json::json!(session.id),
            &serde_json::json!("moonlet-desktop"),
            &serde_json::json!(dir)
        )
    );
    assert_eq!(
        next_event(&mut app, methods::EV_DESIGN_OPEN).await,
        serde_json::json!({"workspace": ws.id, "slug": "prototype-the-settings-page", "name": "Prototype the settings page", "session": session.id, "kind": "session"})
    );

    std::fs::write(
        dir.join("pages/index.html"),
        "<link rel=\"stylesheet\" href=\"../system/styles.css\">\n<body data-mid=\"m1\">\n<h1>Settings</h1>\n</body>\n",
    )
    .unwrap();
    let check = d.moonlet_as(&worktree, terminal, &["design", "check", "--here", "prototype-the-settings-page"]);
    assert_eq!(check.status.code(), Some(1), "{}{}", text(&check), String::from_utf8_lossy(&check.stderr));
    assert_eq!(
        serde_json::from_str::<serde_json::Value>(&text(&check)).unwrap_or_else(|_| panic!("{}", String::from_utf8_lossy(&check.stderr))),
        serde_json::json!([{"path": "pages/index.html", "line": 3, "kind": "missing_mid", "message": "<h1> has no data-mid"}])
    );
    let fixed = d.moonlet_as(&worktree, terminal, &["design", "check", "--here", "--fix", "prototype-the-settings-page"]);
    assert_eq!(fixed.status.code(), Some(0), "{}", String::from_utf8_lossy(&fixed.stderr));

    // A second design system built from the project: which one is asked.
    let _: serde_json::Value = c.request(methods::DESIGN_SYSTEM_CREATE, system("moonlet web", serde_json::json!([{"project": project.id}]))).await.unwrap();
    let asked = d.moonlet_as(&worktree, terminal, &["design", "new", "--here", "Checkout"]);
    assert!(!asked.status.success());
    assert!(
        String::from_utf8_lossy(&asked.stderr)
            .contains("several design systems are built from this project: moonlet-desktop, moonlet-web. Pick one with --system"),
        "{}",
        String::from_utf8_lossy(&asked.stderr)
    );
    let picked = json(&d.moonlet_as(&worktree, terminal, &["design", "new", "--here", "--system", "moonlet-web", "Checkout"]));
    assert_eq!((&picked["slug"], &picked["system"]), (&serde_json::json!("checkout"), &serde_json::json!("moonlet-web")));
    // Outside a session there is no here.
    let nowhere = d.moonlet(&worktree, &["design", "new", "--here", "Checkout"]);
    assert!(String::from_utf8_lossy(&nowhere.stderr).contains("--here runs in a moonlet session"), "{}", String::from_utf8_lossy(&nowhere.stderr));
}

/// X114: a session's agent lists the workspace's artifacts with `moonlet
/// artifact ls`, reads one with `show`, and refers its own session to one
/// with `attach`, which prints the folder of its read-only copy and the
/// line to read it by.
#[tokio::test]
async fn a_sessions_agent_finds_and_attaches_artifacts_with_moonlet_artifact() {
    use moonlet_proto::types::{Section, Session};
    let d = Daemon::with_fake_claude().await;
    let ws = workspace_with_system(&d).await;
    let repo = d.home.path().join("repo");
    std::fs::create_dir_all(&repo).unwrap();
    std::fs::write(repo.join("README.md"), "# shop\n").unwrap();
    for args in [vec!["init", "-q", "-b", "main"], vec!["add", "-A"], vec!["-c", "user.name=t", "-c", "user.email=t@t", "commit", "-q", "-m", "init"]] {
        assert!(Command::new("git").args(&args).current_dir(&repo).output().unwrap().status.success());
    }
    let mut c = Client::connect_app(&d.socket, d.home.path()).await.unwrap();
    let sec: Section = c.request(methods::SECTION_CREATE, serde_json::json!({"workspace_id": ws, "name": "Shop"})).await.unwrap();
    let project: Project = c.request(methods::SECTION_ADD_PROJECT, serde_json::json!({"id": sec.id, "path": repo})).await.unwrap();
    let made: serde_json::Value = c
        .request(methods::DESIGN_CREATE, serde_json::json!({"workspace": ws, "name": "Settings page", "system": "moonlet-desktop", "brief": "b"}))
        .await
        .unwrap();
    let design = PathBuf::from(made["path"].as_str().unwrap());
    std::fs::create_dir_all(design.join("pages")).unwrap();
    std::fs::write(design.join("pages/index.html"), "<p>settings</p>").unwrap();
    let session: Session = c
        .request(methods::SESSION_CREATE, serde_json::json!({"project_id": project.id, "name": "Search results page", "agent": "none", "workspace_id": ws}))
        .await
        .unwrap();
    let (worktree, terminal) = (PathBuf::from(&session.path), session.terminals[0]);
    let id = format!("design:workspace:{ws}:settings-page");

    let list = json(&d.moonlet_as(&worktree, terminal, &["artifact", "ls"]));
    let ids: Vec<&str> = list.as_array().unwrap().iter().map(|a| a["id"].as_str().unwrap()).collect();
    assert_eq!(ids, [id.as_str()]);
    let plans = json(&d.moonlet_as(&worktree, terminal, &["artifact", "ls", "--kind", "plan"]));
    assert_eq!(plans, serde_json::json!([]));

    let shown = json(&d.moonlet_as(&worktree, terminal, &["artifact", "show", &id]));
    assert_eq!((&shown["name"], &shown["kind"]), (&serde_json::json!("Settings page"), &serde_json::json!("design")));

    let attached = json(&d.moonlet_as(&worktree, terminal, &["artifact", "attach", &id]));
    let folder = PathBuf::from(attached["folder"].as_str().unwrap());
    assert_eq!(std::fs::read_to_string(folder.join("pages/index.html")).unwrap(), "<p>settings</p>");
    assert!(attached["line"].as_str().unwrap().starts_with("Artifact \"Settings page\" (design, live, read only): "));

    // Outside a session, a design is shown from the workspace named.
    let named = json(&d.moonlet(d.home.path(), &["artifact", "show", &id, "--workspace", &ws]));
    assert_eq!(named["id"], serde_json::json!(id));
    // A kind that is none is refused, naming the two.
    let wrong = d.moonlet_as(&worktree, terminal, &["artifact", "ls", "--kind", "plans"]);
    assert!(!wrong.status.success());
    assert!(String::from_utf8_lossy(&wrong.stderr).contains("possible values: plan, design"), "{}", String::from_utf8_lossy(&wrong.stderr));

    // Outside a session, attach says what it needs.
    let lost = d.moonlet(d.home.path(), &["artifact", "attach", &id]);
    assert!(!lost.status.success());
    assert!(String::from_utf8_lossy(&lost.stderr).contains("session"), "{}", String::from_utf8_lossy(&lost.stderr));
}

/// X129: a session's agent saves the plan it wrote as a plan artifact of
/// its session with `moonlet artifact save`, keyed by the file's name or
/// `--name`; from stdin it needs `--name`.
#[tokio::test]
async fn a_sessions_agent_saves_its_plan_with_artifact_save() {
    use moonlet_proto::types::{Section, Session};
    let d = Daemon::start().await;
    let repo = d.home.path().join("repo");
    std::fs::create_dir_all(&repo).unwrap();
    std::fs::write(repo.join("README.md"), "# moonlet\n").unwrap();
    for args in [vec!["init", "-q", "-b", "main"], vec!["add", "-A"], vec!["-c", "user.name=t", "-c", "user.email=t@t", "commit", "-q", "-m", "init"]] {
        assert!(Command::new("git").args(&args).current_dir(&repo).output().unwrap().status.success());
    }
    let mut c = Client::connect_app(&d.socket, d.home.path()).await.unwrap();
    let ws: Workspace = c.request(methods::WORKSPACE_CREATE, serde_json::json!({"name": "1devstudio", "color": "clay"})).await.unwrap();
    let sec: Section = c.request(methods::SECTION_CREATE, serde_json::json!({"workspace_id": ws.id, "name": "Apps"})).await.unwrap();
    let project: Project = c.request(methods::SECTION_ADD_PROJECT, serde_json::json!({"id": sec.id, "path": repo})).await.unwrap();
    let session: Session = c
        .request(methods::SESSION_CREATE, serde_json::json!({"project_id": project.id, "name": "Checkout API", "agent": "none", "workspace_id": ws.id}))
        .await
        .unwrap();
    let (worktree, terminal) = (PathBuf::from(&session.path), session.terminals[0]);
    std::fs::create_dir_all(worktree.join("notes")).unwrap();
    std::fs::write(worktree.join("notes/shop-142-plan.md"), "# Checkout writes\n\nStep one.\n").unwrap();

    let saved = json(&d.moonlet_as(&worktree, terminal, &["artifact", "save", "notes/shop-142-plan.md"]));
    let id = format!("plan:{}:shop-142-plan", session.id);
    assert_eq!(saved, serde_json::json!({"id": id, "version": 1}));
    let shown = d.moonlet_as(&worktree, terminal, &["artifact", "show", &id]);
    assert_eq!(text(&shown), "# Checkout writes\n\nStep one.\n");

    let named = json(&d.moonlet_as(&worktree, terminal, &["artifact", "save", "notes/shop-142-plan.md", "--name", "shop-142"]));
    assert_eq!(named, serde_json::json!({"id": format!("plan:{}:shop-142", session.id), "version": 1}));

    let no_name = d.moonlet_as(&worktree, terminal, &["artifact", "save", "-"]);
    assert!(!no_name.status.success());
    assert!(String::from_utf8_lossy(&no_name.stderr).contains("--name"), "{}", String::from_utf8_lossy(&no_name.stderr));

    // Outside a session's terminal it says where it runs.
    let outside = d.moonlet(&worktree, &["artifact", "save", "notes/shop-142-plan.md"]);
    assert!(String::from_utf8_lossy(&outside.stderr).contains("save runs in a moonlet session's terminal"), "{}", String::from_utf8_lossy(&outside.stderr));
}
