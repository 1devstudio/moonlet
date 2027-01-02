//! X62: an agent's heavy commands run on a free worker. The central host
//! here is one scratch daemon with project `shop`, whose committed
//! `.moonlet/config.toml` lists its heavy commands, and session `Fix cart`.

mod common;
use common::logs::KeepLogs;

use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::time::Duration;

use moonlet_core::client::{Client, wait_for_socket};
use moonlet_proto::methods::ExecRunStarted;
use moonlet_proto::methods::{DeviceKind, MobilePairing};
use moonlet_proto::{Frame, Message};
use serde_json::{Value, json};

const CONFIG: &str = "[heavy]\ncommands = [\"pnpm test\", \"pnpm build\"]\nenv = [\"CI\"]\n";

struct Daemon {
    home: tempfile::TempDir,
    socket: PathBuf,
    env: Vec<(String, String)>,
    child: Child,
}

impl Daemon {
    async fn start(home: tempfile::TempDir, env: &[(&str, &str)]) -> Daemon {
        let socket = home.path().join("run").join("d.sock");
        let env: Vec<(String, String)> = env
            .iter()
            .map(|(k, v)| (k.to_string(), v.to_string()))
            .collect();
        let child = spawn(home.path(), &socket, &env).await;
        Daemon {
            home,
            socket,
            env,
            child,
        }
    }

    async fn restart(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
        self.child = spawn(self.home.path(), &self.socket, &self.env).await;
    }

    async fn app(&self) -> Client {
        Client::connect_app(&self.socket, self.home.path()).await.unwrap()
    }

    async fn call<T: serde::de::DeserializeOwned>(&self, method: &str, params: Value) -> T {
        self.app().await.request(method, params).await.unwrap()
    }

    async fn fails(&self, method: &str, params: Value) -> String {
        let e = self
            .app()
            .await
            .request::<_, Value>(method, params)
            .await
            .unwrap_err();
        e.to_string()
    }
}

impl Drop for Daemon {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

async fn spawn(home: &Path, socket: &Path, env: &[(String, String)]) -> Child {
    let child = Command::new(env!("CARGO_BIN_EXE_moonletd"))
        .arg("daemon")
        .env("MOONLET_TEST_APP_EXE", std::env::current_exe().unwrap())
        .env("MOONLET_EXIT_WITH", std::process::id().to_string())
        .env("MOONLET_HOME", home)
        .env("MOONLET_SOCK", socket)
        // The user's own Claude Code settings never reach a test.
        .env("CLAUDE_CONFIG_DIR", home.join("claude"))
        .envs(env.iter().map(|(k, v)| (k.as_str(), v.as_str())))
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

fn git(dir: &Path, args: &[&str]) -> String {
    let out = Command::new("git")
        .args([
            "-c",
            "user.name=t",
            "-c",
            "user.email=t@t",
            "-c",
            "commit.gpgsign=false",
        ])
        .args(args)
        .current_dir(dir)
        .env("GIT_CONFIG_GLOBAL", "/dev/null")
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "git {args:?}: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    String::from_utf8_lossy(&out.stdout).trim().to_string()
}

fn write(path: &Path, text: &str) {
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(path, text).unwrap();
}

/// The central host with project `shop` and its session `Fix cart`.
struct Central {
    daemon: Daemon,
    project: String,
    session: String,
    /// The session's worktree.
    worktree: PathBuf,
    /// The project's main checkout, whose `.moonlet/config.toml` lists the
    /// heavy commands (X90).
    checkout: PathBuf,
    /// The daemon's `HOME`, when a test gave it one: it goes after the
    /// daemon.
    tools: Option<tempfile::TempDir>,
}

async fn central_with(config: &str, env: &[(&str, &str)]) -> Central {
    central_in(tempfile::tempdir().unwrap(), config, env).await
}

async fn central_in(home: tempfile::TempDir, config: &str, env: &[(&str, &str)]) -> Central {
    // This machine's name, as the first line of a run says it.
    write(
        &home.path().join("link.json"),
        r#"{ "central": null, "worker": { "id": "0f6c2a9e-9d2b-4f5e-8f1a-2b3c4d5e6f70", "name": "studio-mini", "enabled": false } }"#,
    );
    let repo = home.path().join("src").join("shop");
    std::fs::create_dir_all(&repo).unwrap();
    git(&repo, &["init", "-q", "-b", "main"]);
    git(
        &repo,
        &[
            "remote",
            "add",
            "origin",
            "https://git.invalid/acme/shop.git",
        ],
    );
    write(&repo.join("package.json"), "{}\n");
    // `coverage` without a slash: a link of that name is ignored too.
    write(&repo.join(".gitignore"), "coverage\nnode_modules/\n");
    // A command the run tests use: prints to both streams, then exits with
    // its first argument.
    write(
        &repo.join("run.sh"),
        "echo out\necho err >&2\nexit \"${1:-0}\"\n",
    );
    write(&repo.join(".moonlet/config.toml"), config);
    git(&repo, &["add", "."]);
    git(&repo, &["commit", "-q", "-m", "shop"]);
    let daemon = Daemon::start(home, env).await;
    let project: Value = daemon.call("project.add", json!({ "path": repo })).await;
    let session: Value = daemon
        .call(
            "session.create",
            json!({ "project_id": project["id"], "name": "Fix cart" }),
        )
        .await;
    Central {
        daemon,
        project: project["id"].as_str().unwrap().into(),
        session: session["id"].as_str().unwrap().into(),
        worktree: PathBuf::from(session["path"].as_str().unwrap()),
        checkout: repo,
        tools: None,
    }
}

async fn central() -> Central {
    central_with(CONFIG, &[]).await
}

impl Central {
    /// `exec.route` for `command` run at the top of the session's worktree.
    async fn route(&self, command: &str) -> Value {
        self.route_in(command, &self.worktree.clone()).await
    }

    async fn route_in(&self, command: &str, cwd: &Path) -> Value {
        self.daemon
            .call(
                "exec.route",
                json!({ "session": self.session, "command": command, "cwd": cwd }),
            )
            .await
    }

    async fn approve(&self, commands: &[&str], env: &[&str]) {
        let _: Value = self
            .daemon
            .call(
                "heavy.approve",
                json!({ "project": self.project, "commands": commands, "env": env }),
            )
            .await;
    }
}

#[tokio::test]
async fn an_unapproved_entry_is_not_routed() {
    let c = central().await;
    assert_eq!(
        c.route("pnpm test").await,
        json!({ "route": false, "reason": "not_approved" })
    );
    c.approve(&["pnpm test", "pnpm build"], &["CI"]).await;
    assert_eq!(
        c.route("pnpm test --run").await,
        json!({ "route": true, "reason": null })
    );
    assert_eq!(
        c.route("pnpm lint").await,
        json!({ "route": false, "reason": "not_heavy" })
    );
    assert_eq!(
        c.route("pnpm test && git status").await,
        json!({ "route": false, "reason": "form" })
    );
}

impl Central {
    /// `exec.route` from a hook that rewrites whole lines, in `cwd`.
    async fn route_line(&self, command: &str, cwd: &Path) -> Value {
        self.daemon
            .call(
                "exec.route",
                json!({ "session": self.session, "command": command, "cwd": cwd, "lines": true }),
            )
            .await
    }
}

/// The note the agent gets once per session for each reason a line with a
/// heavy command stays here.
fn note(why: &str) -> String {
    format!(
        "moonlet: this line runs here, not on a worker: {why}. moonlet sends a heavy command to a worker when the line is the command alone, or with `cd <folder> &&`, `NAME=value` (names in [heavy] env) or `timeout <n>` before it, and `2>&1`, `> file` in the worktree, `| tail`, `| head` or `| grep` after it."
    )
}

#[tokio::test]
async fn a_wrapped_line_routes_with_what_runs_around_its_command() {
    let c = central().await;
    c.approve(&["pnpm test", "pnpm build"], &["CI"]).await;
    std::fs::create_dir_all(c.worktree.join("web/log")).unwrap();
    let top = c.worktree.clone();
    let routed = |before: &str, command: &str, after: &str| {
        json!({ "route": true, "reason": null, "line": { "before": before, "command": command, "after": after } })
    };
    let rows = [
        (
            "cd web && pnpm test 2>&1 | tail -n 50",
            routed("cd ./web && ", "pnpm test", " 2>&1 | tail -n 50"),
        ),
        // The variables go to the command alone, through `moonlet exec`.
        (
            "CI=1 pnpm test --run",
            json!({ "route": true, "reason": null, "line": { "before": "", "args": "--env CI=1 ", "command": "pnpm test --run", "after": "" } }),
        ),
        (
            "env CI=1 timeout 600 pnpm test",
            json!({ "route": true, "reason": null, "line": { "before": "timeout 600 ", "args": "--env CI=1 ", "command": "pnpm test", "after": "" } }),
        ),
        ("timeout 600 pnpm build", routed("timeout 600 ", "pnpm build", "")),
        (
            "pnpm test 2>/dev/null | grep -E 'FAIL|Error'",
            routed("", "pnpm test", " 2> /dev/null | grep -E 'FAIL|Error'"),
        ),
        (
            "cd web && pnpm test > log/out.txt 2>&1",
            routed("cd ./web && ", "pnpm test", " > log/out.txt 2>&1"),
        ),
        // The command alone keeps the hook's rewrite of X62: no line.
        ("pnpm test", json!({ "route": true, "reason": null })),
        // X144: `MOONLET_HOST` names the host, needs no [heavy] env entry
        // and never reaches the command.
        (
            "MOONLET_HOST=\"Alex's MacBook Pro\" CI=1 pnpm test",
            json!({ "route": true, "reason": null, "line": { "before": "", "args": "--on='Alex'\\''s MacBook Pro' --env CI=1 ", "command": "pnpm test", "after": "" } }),
        ),
    ];
    for (command, want) in rows {
        assert_eq!(c.route_line(command, &top).await, want, "{command}");
    }
}

#[tokio::test]
async fn a_wrapped_line_that_leaves_the_worktree_or_passes_other_variables_stays_here() {
    let c = central().await;
    c.approve(&["pnpm test", "pnpm build"], &["CI"]).await;
    std::fs::create_dir_all(c.worktree.join("web")).unwrap();
    let top = c.worktree.clone();
    let rows = [
        ("cd .. && pnpm test", "`cd` takes a folder without `..`"),
        ("cd missing && pnpm test", "`cd missing` leaves the session's worktree"),
        ("pnpm test > /tmp/out.txt", "`/tmp/out.txt` is outside the session's worktree"),
        ("pnpm test > ../out.txt", "`../out.txt` is outside the session's worktree"),
        ("pnpm test > .git/hooks/pre-commit", "`.git/hooks/pre-commit` is git's, moonlet's or Claude Code's own"),
        ("pnpm test 2> .claude/settings.json", "`.claude/settings.json` is git's, moonlet's or Claude Code's own"),
        ("pnpm test > web", "`web` is a folder"),
        ("NODE_OPTIONS=--inspect pnpm test", "`NODE_OPTIONS` is not one of the project's [heavy] env names"),
        ("pnpm test; git push", "it runs a second command"),
        ("pnpm test | sh", "`sh` is not a filter moonlet runs after a command: use tail, head or grep"),
    ];
    for (command, why) in rows {
        assert_eq!(
            c.route_line(command, &top).await,
            json!({ "route": false, "reason": "form", "note": note(why) }),
            "{command}"
        );
    }
    // A link in the worktree that leads into one of those folders, or out.
    std::fs::create_dir_all(c.worktree.join(".claude")).unwrap();
    std::os::unix::fs::symlink(c.worktree.join(".claude"), c.worktree.join("conf")).unwrap();
    std::os::unix::fs::symlink("/tmp", c.worktree.join("tmp")).unwrap();
    for (command, why) in [
        ("pnpm test > conf/settings.json", "`conf/settings.json` is git's, moonlet's or Claude Code's own"),
        ("pnpm test > tmp/out.txt", "`tmp/out.txt` is outside the session's worktree"),
        ("cd tmp && pnpm test", "`cd tmp` leaves the session's worktree"),
    ] {
        assert_eq!(
            c.route_line(command, &top).await,
            json!({ "route": false, "reason": "form", "note": note(why) }),
            "{command}"
        );
    }
    // A line with no heavy command in it is not one.
    assert_eq!(
        c.route_line("git status; ls", &top).await,
        json!({ "route": false, "reason": "not_heavy" })
    );
}

#[tokio::test]
async fn a_line_whose_heavy_command_is_not_approved_tells_the_agent_nothing() {
    let c = central().await;
    let top = c.worktree.clone();
    // Reshaping it would not route it: it stays here as not approved.
    assert_eq!(
        c.route_line("pnpm test; git status", &top).await,
        json!({ "route": false, "reason": "not_approved" })
    );
    let stayed: Value = c
        .daemon
        .call("job.stayed", json!({ "session": c.session }))
        .await;
    assert_eq!(stayed[0]["why"], json!("the project's heavy commands are not approved"));
}

#[tokio::test]
async fn a_hook_that_rewrites_only_bare_commands_never_gets_a_wrapped_line() {
    let c = central().await;
    c.approve(&["pnpm test", "pnpm build"], &["CI"]).await;
    std::fs::create_dir_all(c.worktree.join("web")).unwrap();
    // A hook from before X62's lines puts the whole text after `moonlet
    // exec --`: `cd` would be the command.
    assert_eq!(
        c.route("cd web && pnpm test").await,
        json!({ "route": false, "reason": "form" })
    );
    assert_eq!(
        c.route("pnpm test").await,
        json!({ "route": true, "reason": null })
    );
}

#[tokio::test]
async fn a_line_that_writes_a_file_stays_here_when_claude_code_guards_edits() {
    let c = central().await;
    c.approve(&["pnpm test", "pnpm build"], &["CI"]).await;
    let top = c.worktree.clone();
    write(
        &c.worktree.join(".claude/settings.local.json"),
        r#"{"permissions": {"ask": ["Edit(./src/**)"]}}"#,
    );
    // Claude Code would ask before a file is written: the line keeps it.
    assert_eq!(
        c.route_line("pnpm test > out.txt", &top).await,
        json!({ "route": false, "reason": "claude_rule" })
    );
    // Writing nowhere, or nothing, still routes.
    assert_eq!(
        c.route_line("pnpm test 2>/dev/null | tail -5", &top).await,
        json!({ "route": true, "reason": null, "line": { "before": "", "command": "pnpm test", "after": " 2> /dev/null | tail -5" } })
    );
}

#[tokio::test]
async fn the_agent_is_told_once_and_the_jobs_tab_lists_each_line_that_stayed_here() {
    let c = central().await;
    c.approve(&["pnpm test", "pnpm build"], &["CI"]).await;
    let top = c.worktree.clone();
    assert_eq!(
        c.route_line("pnpm test; git status", &top).await,
        json!({ "route": false, "reason": "form", "note": note("it runs a second command") })
    );
    assert_eq!(
        c.route_line("pnpm build && git status", &top).await,
        json!({ "route": false, "reason": "form" })
    );
    // An approved command a deny rule covers stays here too, said once.
    write(
        &c.worktree.join(".claude/settings.json"),
        r#"{"permissions": {"deny": ["Bash(tail:*)"]}}"#,
    );
    assert_eq!(
        c.route_line("pnpm test | tail -5", &top).await,
        json!({ "route": false, "reason": "claude_rule" })
    );
    let stayed: Value = c
        .daemon
        .call("job.stayed", json!({ "session": c.session }))
        .await;
    let stayed: Vec<(&str, &str)> = stayed
        .as_array()
        .unwrap()
        .iter()
        .map(|s| (s["command"].as_str().unwrap(), s["why"].as_str().unwrap()))
        .collect();
    assert_eq!(
        stayed,
        [
            ("pnpm test | tail -5", "a deny or ask rule in Claude Code's settings matches it"),
            ("pnpm build && git status", "it runs a second command"),
            ("pnpm test; git status", "it runs a second command"),
        ]
    );
}

/// Edits the project's `.moonlet/config.toml` in its main checkout, the
/// list routing reads (X90).
fn edit_config(c: &Central, text: &str) {
    write(&c.checkout.join(".moonlet/config.toml"), text);
}

#[tokio::test]
async fn a_changed_entry_needs_approving_again() {
    let c = central().await;
    c.approve(&["pnpm test", "pnpm build"], &["CI"]).await;
    edit_config(
        &c,
        "[heavy]\ncommands = [\"pnpm vitest\", \"pnpm build\"]\nenv = [\"CI\"]\n",
    );
    assert_eq!(
        c.route("pnpm vitest").await,
        json!({ "route": false, "reason": "not_approved" })
    );
    // The old entry is no longer in the config.
    assert_eq!(
        c.route("pnpm test").await,
        json!({ "route": false, "reason": "not_heavy" })
    );
    assert_eq!(c.route("pnpm build").await["route"], json!(true));
}

#[tokio::test]
async fn a_new_env_name_stops_routing_until_approved() {
    let c = central().await;
    c.approve(&["pnpm test", "pnpm build"], &["CI"]).await;
    edit_config(
        &c,
        "[heavy]\ncommands = [\"pnpm test\", \"pnpm build\"]\nenv = [\"CI\", \"NPM_TOKEN\"]\n",
    );
    assert_eq!(
        c.route("pnpm test").await,
        json!({ "route": false, "reason": "env_not_approved" })
    );
}

#[tokio::test]
async fn removing_an_entry_needs_no_approval() {
    let c = central().await;
    c.approve(&["pnpm test", "pnpm build"], &["CI"]).await;
    edit_config(&c, "[heavy]\ncommands = [\"pnpm test\"]\n");
    assert_eq!(c.route("pnpm test").await["route"], json!(true));
}

#[tokio::test]
async fn approving_records_the_commands_and_env_names_together() {
    let mut c = central().await;
    let before: Value = c
        .daemon
        .call("heavy.get", json!({ "project": c.project }))
        .await;
    assert_eq!(
        before,
        json!({
            "config": { "commands": ["pnpm test", "pnpm build"], "os": "any", "env": ["CI"], "outputs": [] },
            "approved": null,
            "error": null,
            // Kept in the account, for every member (X89).
            "account": true,
        })
    );
    c.approve(&["pnpm build", "pnpm test"], &["CI"]).await;
    // Kept across a restart of the daemon.
    c.daemon.restart().await;
    let after: Value = c
        .daemon
        .call("heavy.get", json!({ "project": c.project }))
        .await;
    assert_eq!(
        after["approved"],
        json!({ "commands": ["pnpm build", "pnpm test"], "env": ["CI"] })
    );
}

#[tokio::test]
async fn approving_a_list_that_changed_meanwhile_fails() {
    let c = central().await;
    for (commands, env) in [
        (vec!["pnpm test"], vec!["CI"]),
        (vec!["pnpm test", "pnpm build"], vec![]),
        (vec!["pnpm test", "pnpm build", "rm -rf ~"], vec!["CI"]),
    ] {
        assert_eq!(
            c.daemon
                .fails(
                    "heavy.approve",
                    json!({ "project": c.project, "commands": commands, "env": env }),
                )
                .await,
            "changed: shop's heavy commands changed since they were shown"
        );
    }
    let info: Value = c
        .daemon
        .call("heavy.get", json!({ "project": c.project }))
        .await;
    assert_eq!(info["approved"], Value::Null);
}

#[tokio::test]
async fn a_call_outside_the_sessions_worktree_is_not_routed() {
    let c = central().await;
    c.approve(&["pnpm test", "pnpm build"], &["CI"]).await;
    let elsewhere = tempfile::tempdir().unwrap();
    assert_eq!(
        c.route_in("pnpm test", elsewhere.path()).await,
        json!({ "route": false, "reason": "outside_worktree" })
    );
    let sub = c.worktree.join("web");
    std::fs::create_dir_all(&sub).unwrap();
    assert_eq!(c.route_in("pnpm test", &sub).await["route"], json!(true));
    // A path that leads out of the worktree through `..` is outside too.
    let out = c.worktree.join("web/../..");
    assert_eq!(
        c.route_in("pnpm test", &out).await,
        json!({ "route": false, "reason": "outside_worktree" })
    );
}

#[tokio::test]
async fn a_terminal_outside_a_session_is_not_routed() {
    let c = central().await;
    c.approve(&["pnpm test", "pnpm build"], &["CI"]).await;
    let none: Value = c
        .daemon
        .call(
            "exec.route",
            json!({ "session": "nope", "command": "pnpm test", "cwd": c.worktree }),
        )
        .await;
    assert_eq!(none, json!({ "route": false, "reason": "no_session" }));
    let _: Value = c
        .daemon
        .call("session.archive", json!({ "id": c.session, "force": true }))
        .await;
    assert_eq!(
        c.route("pnpm test").await,
        json!({ "route": false, "reason": "no_session" })
    );
}

#[tokio::test]
async fn a_deny_rule_in_the_worktree_keeps_the_command_here() {
    let c = central().await;
    c.approve(&["pnpm test", "pnpm build"], &["CI"]).await;
    write(
        &c.worktree.join(".claude/settings.json"),
        r#"{"permissions": {"deny": ["Bash(pnpm build:*)"]}}"#,
    );
    assert_eq!(
        c.route("pnpm build").await,
        json!({ "route": false, "reason": "claude_rule" })
    );
    assert_eq!(c.route("pnpm test").await["route"], json!(true));
}

#[tokio::test]
async fn a_worktree_without_a_moonlet_folder_routes_the_main_checkouts_list() {
    let c = central().await;
    c.approve(&["pnpm test", "pnpm build"], &["CI"]).await;
    // A project that keeps `.moonlet/` out of git: a worktree made from git
    // has none.
    std::fs::remove_dir_all(c.worktree.join(".moonlet")).unwrap();
    assert_eq!(
        c.route("pnpm test").await,
        json!({ "route": true, "reason": null })
    );
}

#[tokio::test]
async fn an_entry_only_the_worktree_lists_is_not_routed() {
    let c = central_with("[heavy]\ncommands = [\"pnpm test\", \"pnpm lint\"]\n", &[]).await;
    c.approve(&["pnpm test", "pnpm lint"], &[]).await;
    // Taken off the main checkout's list, which needs no approval; the
    // worktree still lists it.
    edit_config(&c, "[heavy]\ncommands = [\"pnpm test\"]\n");
    assert_eq!(
        c.route("pnpm lint").await,
        json!({ "route": false, "reason": "not_heavy" })
    );
    assert_eq!(c.route("pnpm test").await["route"], json!(true));
}

#[tokio::test]
async fn an_unreadable_main_checkout_config_routes_nothing() {
    let c = central().await;
    c.approve(&["pnpm test", "pnpm build"], &["CI"]).await;
    edit_config(&c, "[heavy\n");
    assert_eq!(
        c.route("pnpm test").await,
        json!({ "route": false, "reason": "invalid_config" })
    );
}

/// The central host with tailnet access on, listening on 127.0.0.1 as its
/// own "Tailscale address".
async fn central_listening() -> (Central, String) {
    central_listening_with(CONFIG, &[]).await
}

async fn central_listening_with(config: &str, env: &[(&str, &str)]) -> (Central, String) {
    let home = tempfile::tempdir().unwrap();
    let port = std::net::TcpListener::bind("127.0.0.1:0")
        .unwrap()
        .local_addr()
        .unwrap()
        .port();
    std::fs::write(
        home.path().join("mobile.json"),
        format!(r#"{{ "enabled": true, "port": {port} }}"#),
    )
    .unwrap();
    let mut all = vec![("MOONLET_MOBILE_ADDRS", "127.0.0.1")];
    all.extend_from_slice(env);
    let c = central_in(home, config, &all).await;
    let addr = format!("127.0.0.1:{port}");
    for _ in 0..100 {
        let st: Value = c.daemon.call("mobile.status", json!({})).await;
        if st["listening"]
            .as_array()
            .is_some_and(|l| l.contains(&json!(addr)))
        {
            return (c, addr);
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    panic!("the central host never listened");
}

async fn pair(c: &Central, addr: &str, device: &str, kind: DeviceKind) -> String {
    let p: MobilePairing = c.daemon.call("mobile.pair_start", json!({ "kind": kind })).await;
    moonlet_link::tailnet::pair(&[addr.to_string()], &p.code, device, kind)
        .await
        .unwrap()
        .token
}

/// A paired device's connection over the tailnet.
async fn device(addr: &str, token: &str, client: &str) -> tokio::net::TcpStream {
    use moonlet_proto::{read_frame, write_frame};
    let mut s = tokio::net::TcpStream::connect(addr).await.unwrap();
    let auth = Message::Auth {
        token: Some(token.into()),
        pair: None,
        device: None,
        route: None,
        kind: None,
    };
    write_frame(&mut s, &Frame::Json(auth)).await.unwrap();
    assert!(matches!(
        read_frame(&mut s).await.unwrap(),
        Some(Frame::Json(Message::Authed { .. }))
    ));
    let hello = Message::Hello {
        protocol: moonlet_proto::PROTOCOL_VERSION,
        client: client.into(),
        app_token: None,
    };
    write_frame(&mut s, &Frame::Json(hello)).await.unwrap();
    assert!(matches!(
        read_frame(&mut s).await.unwrap(),
        Some(Frame::Json(Message::Welcome { .. }))
    ));
    s
}

/// The error code of `method`'s answer over `s`, or `None` when it worked.
async fn refusal(
    s: &mut tokio::net::TcpStream,
    id: u64,
    method: &str,
    params: Value,
) -> Option<String> {
    use moonlet_proto::{read_frame, write_frame};
    let req = Message::Request {
        id,
        method: method.into(),
        params,
    };
    write_frame(s, &Frame::Json(req)).await.unwrap();
    loop {
        let frame = tokio::time::timeout(Duration::from_secs(10), read_frame(s))
            .await
            .expect("no reply")
            .unwrap();
        if let Some(Frame::Json(Message::Response { id: rid, error, .. })) = frame
            && rid == id
        {
            return error.map(|e| e.code);
        }
    }
}

#[tokio::test]
async fn only_the_app_or_a_paired_mac_approves_heavy_commands() {
    let (c, addr) = central_listening().await;
    let approve =
        json!({ "project": c.project, "commands": ["pnpm test", "pnpm build"], "env": ["CI"] });

    // An agent's `moonlet` CLI.
    let mut cli = Client::connect(&c.daemon.socket, "moonlet-cli")
        .await
        .unwrap();
    let e = cli
        .request::<_, Value>("heavy.approve", approve.clone())
        .await
        .unwrap_err();
    assert_eq!(
        e.to_string(),
        "forbidden: only the moonlet app does that"
    );

    // A paired phone.
    let token = pair(&c, &addr, "Alex's iPhone", DeviceKind::Phone).await;
    let mut phone = device(&addr, &token, "moonlet-mobile").await;
    assert_eq!(
        refusal(&mut phone, 1, "heavy.approve", approve.clone())
            .await
            .as_deref(),
        Some("forbidden")
    );
    let info: Value = c
        .daemon
        .call("heavy.get", json!({ "project": c.project }))
        .await;
    assert_eq!(info["approved"], Value::Null);

    // A paired Mac's daemon linked as a worker is not its app.
    let token = pair(&c, &addr, "Alex's MacBook Pro", DeviceKind::Desktop).await;
    let mut worker = device(&addr, &token, "moonletd-worker").await;
    assert_eq!(
        refusal(&mut worker, 1, "heavy.approve", approve.clone())
            .await
            .as_deref(),
        Some("forbidden")
    );

    // A paired Mac.
    let mut mac = device(&addr, &token, "moonlet-app").await;
    assert_eq!(refusal(&mut mac, 1, "heavy.approve", approve).await, None);
    assert_eq!(c.route("pnpm test").await["route"], json!(true));
}

#[tokio::test]
async fn heavy_set_writes_the_projects_config_and_never_approves() {
    let c = central().await;
    c.approve(&["pnpm test", "pnpm build"], &["CI"]).await;
    let info: Value = c
        .daemon
        .call(
            "heavy.set",
            json!({ "project": c.project, "heavy": { "commands": ["pnpm test", "cargo test"], "os": "any", "env": ["CI"], "outputs": [] } }),
        )
        .await;
    assert_eq!(
        info["config"]["commands"],
        json!(["pnpm test", "cargo test"])
    );
    // The approval stays the list the user saw before.
    assert_eq!(
        info["approved"],
        json!({ "commands": ["pnpm build", "pnpm test"], "env": ["CI"] })
    );
    let project: Value = c
        .daemon
        .call("project.config_file", json!({ "id": c.project }))
        .await;
    let text = std::fs::read_to_string(project["path"].as_str().unwrap()).unwrap();
    assert!(
        text.ends_with("[heavy]\ncommands = [\"pnpm test\", \"cargo test\"]\nenv = [\"CI\"]\n"),
        "{text}"
    );
    assert_eq!(
        c.daemon
            .fails(
                "heavy.set",
                json!({ "project": c.project, "heavy": { "commands": [], "outputs": ["."] } }),
            )
            .await,
        "failed: outputs: `.` is the whole worktree; name a folder or file in it"
    );
}

#[tokio::test]
async fn a_managed_deny_rule_keeps_the_command_here() {
    let scratch = tempfile::tempdir().unwrap();
    let managed = scratch.path().join("managed-settings.json");
    write(
        &managed,
        r#"{"permissions": {"deny": ["Bash(pnpm test:*)"]}}"#,
    );
    let c = central_with(
        CONFIG,
        &[("MOONLET_CLAUDE_MANAGED_SETTINGS", managed.to_str().unwrap())],
    )
    .await;
    c.approve(&["pnpm test", "pnpm build"], &["CI"]).await;
    assert_eq!(
        c.route("pnpm test").await,
        json!({ "route": false, "reason": "claude_rule" })
    );
    assert_eq!(c.route("pnpm build").await["route"], json!(true));
}

const RUN_CONFIG: &str = "[heavy]\ncommands = [\"sh run.sh\", \"sh -c\", \"cat\", \"env\", \"pwd\", \"printf\", \"shop-tool\"]\nenv = [\"CI\"]\noutputs = [\"coverage\"]\n";

/// What a run sent back: its stdout, its stderr and its exit status.
#[derive(Debug, PartialEq)]
struct Ran {
    stdout: String,
    stderr: String,
    status: i32,
}

impl Central {
    async fn approve_runs(&self) {
        let info: Value = self
            .daemon
            .call("heavy.get", json!({ "project": self.project }))
            .await;
        let _: Value = self
            .daemon
            .call(
                "heavy.approve",
                json!({ "project": self.project, "commands": info["config"]["commands"], "env": info["config"]["env"] }),
            )
            .await;
    }

    /// Starts `argv` with `exec.run` in `cwd` and returns the client that
    /// gets its output.
    async fn start(&self, argv: &[&str], cwd: &Path, env: Value) -> (Client, u32) {
        let mut c = self.daemon.app().await;
        let started: ExecRunStarted = c
            .request(
                "exec.run",
                json!({ "session": self.session, "argv": argv, "cwd": cwd, "env": env }),
            )
            .await
            .unwrap();
        (c, started.run)
    }

    async fn run(&self, argv: &[&str]) -> Ran {
        let (c, run) = self.start(argv, &self.worktree.clone(), json!({})).await;
        collect(c, run).await
    }
}

async fn collect(mut c: Client, run: u32) -> Ran {
    let (mut stdout, mut stderr) = (Vec::new(), Vec::new());
    loop {
        let frame = tokio::time::timeout(Duration::from_secs(20), c.next_frame())
            .await
            .expect("the run never ended")
            .unwrap()
            .expect("the daemon closed the connection");
        match frame {
            Frame::RunOutput {
                run: r,
                stream,
                data,
            } if r == run => {
                if stream == 1 {
                    stdout.extend(data)
                } else {
                    stderr.extend(data)
                }
            }
            Frame::Json(Message::Event { name, data })
                if name == "exec.exited" && data["run"] == json!(run) =>
            {
                return Ran {
                    stdout: String::from_utf8_lossy(&stdout).into(),
                    stderr: String::from_utf8_lossy(&stderr).into(),
                    status: data["status"].as_i64().unwrap() as i32,
                };
            }
            _ => {}
        }
    }
}

#[tokio::test]
async fn a_routed_commands_output_and_exit_status_come_back() {
    let c = central_with(RUN_CONFIG, &[]).await;
    c.approve_runs().await;
    assert_eq!(
        c.run(&["sh", "run.sh", "3"]).await,
        Ran {
            stdout: "out\n".into(),
            stderr: "moonlet: running on studio-mini\nerr\n".into(),
            status: 3,
        }
    );
    assert_eq!(c.run(&["sh", "run.sh"]).await.status, 0);
}

#[tokio::test]
async fn a_command_killed_by_a_signal_exits_with_128_plus_it() {
    let c = central_with(RUN_CONFIG, &[]).await;
    c.approve_runs().await;
    assert_eq!(c.run(&["sh", "-c", "kill -9 $$"]).await.status, 137);
}

#[tokio::test]
async fn a_command_that_leaves_a_background_process_still_ends() {
    let c = central_with(RUN_CONFIG, &[]).await;
    c.approve_runs().await;
    let started = std::time::Instant::now();
    let ran = tokio::time::timeout(
        Duration::from_secs(10),
        c.run(&["sh", "-c", "sleep 30 & echo hi"]),
    )
    .await
    .expect("the run waited for the background process");
    assert_eq!((ran.stdout.as_str(), ran.status), ("hi\n", 0));
    assert!(started.elapsed() < Duration::from_secs(5));
}

#[tokio::test]
async fn a_client_that_stops_reading_holds_the_command_back() {
    let c = central_with(RUN_CONFIG, &[]).await;
    c.approve_runs().await;
    let worktree = c.worktree.clone();
    // 100 MB of output the client never reads: the command waits for it,
    // rather than the daemon keeping it all.
    let (client, _run) = c
        .start(
            &["sh", "-c", "head -c 100000000 /dev/zero; touch done"],
            &worktree,
            json!({}),
        )
        .await;
    tokio::time::sleep(Duration::from_secs(3)).await;
    assert!(
        !worktree.join("done").exists(),
        "the command ran ahead of its reader"
    );
    drop(client);
}

#[tokio::test]
async fn a_routed_command_reads_an_empty_stdin() {
    let c = central_with(RUN_CONFIG, &[]).await;
    c.approve_runs().await;
    let ran = tokio::time::timeout(Duration::from_secs(5), c.run(&["cat"]))
        .await
        .expect("cat waited for input");
    assert_eq!((ran.stdout.as_str(), ran.status), ("", 0));
    // It is /dev/null, a character device, not a pipe left open.
    let ran = c
        .run(&["sh", "-c", "[ -c /dev/stdin ] && echo null || echo other"])
        .await;
    assert_eq!(ran.stdout, "null\n");
}

#[tokio::test]
async fn only_approved_env_names_reach_the_worker() {
    let c = central_with(RUN_CONFIG, &[]).await;
    c.approve_runs().await;
    let (client, run) = c
        .start(
            &["env"],
            &c.worktree.clone(),
            json!({ "CI": "1", "NPM_TOKEN": "secret", "HOME_GROWN": "x" }),
        )
        .await;
    let ran = collect(client, run).await;
    let lines: Vec<&str> = ran.stdout.lines().collect();
    assert!(lines.contains(&"CI=1"), "{lines:?}");
    assert!(lines.contains(&"MOONLET_ROUTED=1"), "{lines:?}");
    assert!(
        lines.contains(&format!("MOONLET_SESSION={}", c.session).as_str()),
        "{lines:?}"
    );
    assert!(!ran.stdout.contains("secret"), "{lines:?}");
    assert!(!ran.stdout.contains("HOME_GROWN"), "{lines:?}");
}

/// A folder, outside the temporary ones (a saved PATH leaves those out),
/// with one tool, `shop-tool`, which prints `word`.
fn tool_folder(word: &str) -> tempfile::TempDir {
    std::fs::create_dir_all(env!("CARGO_TARGET_TMPDIR")).unwrap();
    let tools = tempfile::tempdir_in(env!("CARGO_TARGET_TMPDIR")).unwrap();
    write(&tools.path().join("bin/shop-tool"), &format!("#!/bin/sh\necho {word}\n"));
    std::fs::set_permissions(
        tools.path().join("bin/shop-tool"),
        std::os::unix::fs::PermissionsExt::from_mode(0o755),
    )
    .unwrap();
    tools
}

/// A daemon whose login shell prints nothing (it is `false`), as when it
/// takes too long, and that inherited the bare PATH launchd gives.
const NO_LOGIN_SHELL: [(&str, &str); 2] = [("SHELL", "/usr/bin/false"), ("PATH", "/usr/bin:/bin")];

/// A data folder whose saved login PATH is `path`.
fn home_saving(path: &str) -> tempfile::TempDir {
    let home = tempfile::tempdir().unwrap();
    let saved = home.path().join("login-path");
    write(&saved, path);
    std::fs::set_permissions(&saved, std::os::unix::fs::PermissionsExt::from_mode(0o600)).unwrap();
    home
}

#[tokio::test]
async fn a_program_only_the_saved_login_path_reaches_is_found() {
    // The daemon starts with the PATH the last good start saved.
    let tools = tool_folder("tool");
    let home = home_saving(&format!("{}/bin:/usr/bin:/bin", tools.path().display()));
    let c = central_in(home, RUN_CONFIG, &NO_LOGIN_SHELL).await;
    c.approve_runs().await;
    assert_eq!(
        c.run(&["shop-tool"]).await,
        Ran {
            stdout: "tool\n".into(),
            stderr: "moonlet: running on studio-mini\n".into(),
            status: 0,
        }
    );
}

#[tokio::test]
async fn a_rich_inherited_path_runs_before_the_saved_one() {
    let (saved, inherited) = (tool_folder("saved"), tool_folder("inherited"));
    let home = home_saving(&format!("{}/bin:/usr/bin:/bin", saved.path().display()));
    let path = format!("{}/bin:/usr/bin:/bin", inherited.path().display());
    let c = central_in(home, RUN_CONFIG, &[("SHELL", "/usr/bin/false"), ("PATH", &path)]).await;
    c.approve_runs().await;
    assert_eq!(c.run(&["shop-tool"]).await.stdout, "inherited\n");
}

#[tokio::test]
async fn a_saved_folder_others_can_write_is_not_searched() {
    let tools = tool_folder("tool");
    // In a group that is not `admin`, whatever group the parent folder has.
    // SAFETY: getgid cannot fail.
    std::os::unix::fs::chown(tools.path().join("bin"), None, Some(unsafe { libc::getgid() })).unwrap();
    std::fs::set_permissions(tools.path().join("bin"), std::os::unix::fs::PermissionsExt::from_mode(0o775)).unwrap();
    let home = home_saving(&format!("{}/bin:/usr/bin:/bin", tools.path().display()));
    let c = central_in(home, RUN_CONFIG, &NO_LOGIN_SHELL).await;
    c.approve_runs().await;
    let ran = c.run(&["shop-tool"]).await;
    assert_eq!(ran.status, 127);
    assert!(ran.stderr.contains("cannot run shop-tool: No such file or directory (os error 2); PATH searched: "), "{}", ran.stderr);
    assert!(!ran.stderr.contains(&tools.path().display().to_string()), "{}", ran.stderr);
}

#[tokio::test]
async fn a_program_that_is_not_executable_does_not_blame_the_path() {
    let tools = tool_folder("tool");
    std::fs::set_permissions(
        tools.path().join("bin/shop-tool"),
        std::os::unix::fs::PermissionsExt::from_mode(0o644),
    )
    .unwrap();
    let home = home_saving(&format!("{}/bin:/usr/bin:/bin", tools.path().display()));
    let c = central_in(home, RUN_CONFIG, &NO_LOGIN_SHELL).await;
    c.approve_runs().await;
    let ran = c.run(&["shop-tool"]).await;
    assert_eq!(ran.status, 127);
    assert_eq!(
        ran.stderr,
        "moonlet: running on studio-mini\nmoonlet: cannot run shop-tool: Permission denied (os error 13)\n"
    );
}

#[tokio::test]
async fn a_program_whose_interpreter_is_missing_does_not_blame_the_path() {
    let tools = tool_folder("tool");
    write(&tools.path().join("bin/shop-tool"), "#!/nonexistent/interpreter\n");
    let home = home_saving(&format!("{}/bin:/usr/bin:/bin", tools.path().display()));
    let c = central_in(home, RUN_CONFIG, &NO_LOGIN_SHELL).await;
    c.approve_runs().await;
    let ran = c.run(&["shop-tool"]).await;
    assert_eq!(ran.status, 127);
    assert_eq!(
        ran.stderr,
        "moonlet: running on studio-mini\nmoonlet: cannot run shop-tool: No such file or directory (os error 2)\n"
    );
}

#[tokio::test]
async fn a_program_given_with_a_folder_does_not_blame_the_path() {
    let c = central_with("[heavy]\ncommands = [\"./missing-tool\"]\n", &NO_LOGIN_SHELL).await;
    c.approve_runs().await;
    let ran = c.run(&["./missing-tool"]).await;
    assert_eq!(ran.status, 127);
    assert_eq!(
        ran.stderr,
        "moonlet: running on studio-mini\nmoonlet: cannot run ./missing-tool: No such file or directory (os error 2)\n"
    );
}

#[tokio::test]
async fn a_program_not_found_says_which_path_was_searched() {
    let c = central_in(tempfile::tempdir().unwrap(), RUN_CONFIG, &NO_LOGIN_SHELL).await;
    c.approve_runs().await;
    let ran = c.run(&["shop-tool"]).await;
    assert_eq!(ran.status, 127);
    let want = "moonlet: cannot run shop-tool: No such file or directory (os error 2); PATH searched: ";
    let line = ran.stderr.lines().find(|l| l.starts_with(want)).unwrap_or_else(|| panic!("{}", ran.stderr));
    // Without a saved PATH the fallback's folders, which end at Homebrew's.
    assert!(line[want.len()..].split(':').any(|d| d == "/opt/homebrew/bin"), "{line}");
}

#[tokio::test]
async fn a_routed_command_runs_without_a_shell_from_the_same_folder() {
    let c = central_with(RUN_CONFIG, &[]).await;
    c.approve_runs().await;
    assert_eq!(
        c.run(&["printf", "%s|", "a b", "$HOME", "*"]).await.stdout,
        "a b|$HOME|*|"
    );
    let web = c.worktree.join("web");
    std::fs::create_dir_all(&web).unwrap();
    let (client, run) = c.start(&["pwd"], &web, json!({})).await;
    let ran = collect(client, run).await;
    assert_eq!(
        ran.stdout.trim(),
        std::fs::canonicalize(&web).unwrap().to_str().unwrap()
    );
}

#[tokio::test]
async fn cancelling_stops_the_command_and_brings_its_changes_back() {
    let c = central_with(RUN_CONFIG, &[]).await;
    c.approve_runs().await;
    let (mut client, run) = c
        .start(
            &["sh", "-c", "echo x > done.txt; echo started; sleep 30"],
            &c.worktree.clone(),
            json!({}),
        )
        .await;
    loop {
        let f = client.next_frame().await.unwrap().unwrap();
        if matches!(&f, Frame::RunOutput { stream: 1, data, .. } if data.starts_with(b"started")) {
            break;
        }
    }
    let started = std::time::Instant::now();
    let _: bool = client
        .request("exec.cancel", json!({ "run": run }))
        .await
        .unwrap();
    let ran = collect(client, run).await;
    assert_eq!(ran.status, 143);
    assert!(started.elapsed() < Duration::from_secs(4));
    assert_eq!(
        std::fs::read_to_string(c.worktree.join("done.txt")).unwrap(),
        "x\n"
    );
}

#[tokio::test]
async fn an_unapproved_moonlet_exec_is_refused() {
    let c = central_with(RUN_CONFIG, &[]).await;
    let refuse = |argv: Value| {
        let c = &c;
        async move {
            c.daemon
                .fails(
                    "exec.run",
                    json!({ "session": c.session, "argv": argv, "cwd": c.worktree }),
                )
                .await
        }
    };
    assert_eq!(
        refuse(json!(["sh", "run.sh"])).await,
        "not_routable: not_approved"
    );
    c.approve_runs().await;
    assert_eq!(
        refuse(json!(["rm", "-rf", "."])).await,
        "not_routable: not_heavy"
    );
}

const MAC_ID: &str = "7d3f1c2a-5b8e-4e61-9a0f-2c4d6e8b1f37";

/// The central host and Alex's MacBook Pro linked to it with heavy
/// commands on, both approving [`RUN_CONFIG`]'s commands. Both report a
/// light load: this machine's own may be anything.
async fn linked() -> (Central, Daemon) {
    linked_as(&[]).await
}

async fn linked_as(worker_env: &[(&str, &str)]) -> (Central, Daemon) {
    linked_with(RUN_CONFIG, worker_env, true).await
}

/// [`linked_as`] with `config` for the project, and the Mac approving its
/// heavy commands only when `mac_approves`. A Mac that does not approve is
/// one from before X89: it keeps its own approval, not the account's.
async fn linked_with(
    config: &str,
    worker_env: &[(&str, &str)],
    mac_approves: bool,
) -> (Central, Daemon) {
    linked_in(config, worker_env, mac_approves, None, !mac_approves).await
}

/// [`linked_with`], the Mac letting paired devices in on `phones`'s port.
/// A Mac `before_x89` shares no account's approvals: its `account.json`
/// cannot be read, so it keeps only what it approved itself, as a worker
/// from before X89 does.
async fn linked_in(
    config: &str,
    worker_env: &[(&str, &str)],
    mac_approves: bool,
    phones: Option<u16>,
    before_x89: bool,
) -> (Central, Daemon) {
    linked_on(config, BUSY_CENTRAL, worker_env, mac_approves, phones, before_x89).await
}

/// The central host's own heavy commands fill its 2 slots, so its
/// session's commands go to the Mac while the Mac has room; with none
/// anywhere, one runs on the central host at once, without waiting for a
/// slot.
const BUSY_CENTRAL: &[(&str, &str)] = &[
    ("MOONLET_TEST_OWN_SLOTS_USED", "2"),
    ("MOONLET_TEST_SLOT_WAIT_MS", "0"),
];

/// [`linked_in`], with `central_env` for the central host's daemon.
async fn linked_on(
    config: &str,
    central_env: &[(&str, &str)],
    worker_env: &[(&str, &str)],
    mac_approves: bool,
    phones: Option<u16>,
    before_x89: bool,
) -> (Central, Daemon) {
    let tools_dir = tempfile::tempdir().unwrap();
    let tools = tools_dir.path().to_path_buf();
    // A tool only the central host has, on its login shell's PATH.
    write(&tools.join("bin/shop-tool"), "#!/bin/sh\necho tool\n");
    std::fs::set_permissions(
        tools.join("bin/shop-tool"),
        std::os::unix::fs::PermissionsExt::from_mode(0o755),
    )
    .unwrap();
    write(
        &tools.join(".profile"),
        &format!("PATH=\"{}/bin:$PATH\"\n", tools.display()),
    );
    let mut env = vec![
        ("MOONLET_TEST_LOAD", "0.5"),
        ("MOONLET_WORKER_PING_MS", "200"),
        ("SHELL", "/bin/sh"),
        ("HOME", tools.to_str().unwrap()),
    ];
    env.extend_from_slice(central_env);
    let (mut c, addr) = central_listening_with(config, &env).await;
    c.tools = Some(tools_dir);
    c.approve_runs().await;
    let home = tempfile::tempdir().unwrap();
    write(
        &home.path().join("link.json"),
        &json!({ "central": null, "worker": { "id": MAC_ID, "name": "Alex's MacBook Pro", "enabled": true } })
            .to_string(),
    );
    if before_x89 {
        std::fs::create_dir_all(home.path().join("account.json")).unwrap();
    }
    if let Some(port) = phones {
        write(
            &home.path().join("mobile.json"),
            &format!(r#"{{ "enabled": true, "port": {port} }}"#),
        );
    }
    let mac_home = home.path().to_str().unwrap().to_string();
    let mut env = vec![
        ("MOONLET_MOBILE_ADDRS", "127.0.0.2"),
        ("MOONLET_TEST_LOAD", "0.5"),
        ("SHELL", "/bin/sh"),
        ("HOME", mac_home.as_str()),
    ];
    // Later settings win: a test's own load replaces the light one.
    env.retain(|(k, _)| !worker_env.iter().any(|(w, _)| w == k));
    env.extend_from_slice(worker_env);
    let mac = Daemon::start(home, &env).await;
    let token = pair(&c, &addr, "Alex's MacBook Pro", DeviceKind::Desktop).await;
    let _: Value = mac
        .call(
            "link.set",
            json!({ "central": { "name": "studio-mini", "addrs": [addr], "token": token } }),
        )
        .await;
    if mac_approves {
        approve_on(&c, &mac).await;
    }
    for _ in 0..200 {
        let list: Value = c.daemon.call("worker.list", json!({})).await;
        if list[0]["load"].is_number() {
            return (c, mac);
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    panic!("the Mac never linked");
}

/// Approves the project's heavy commands on `mac` too, as the app does.
async fn approve_on(c: &Central, mac: &Daemon) {
    let projects: Value = c.daemon.call("project.list", json!({})).await;
    let info: Value = c
        .daemon
        .call("heavy.get", json!({ "project": c.project }))
        .await;
    let _: Value = mac
        .call(
            "heavy.approve",
            json!({ "identity": projects[0]["identity"], "commands": info["config"]["commands"], "env": info["config"]["env"] }),
        )
        .await;
}

/// The worker starts the command before it answers the start: whatever
/// the command prints by then still comes after "running on".
#[tokio::test]
async fn running_on_comes_before_what_the_command_printed_before_its_start_was_answered() {
    let (c, _mac) = linked_as(&[("MOONLET_TEST_EXEC_START_REPLY_MS", "1500")]).await;
    assert_eq!(
        c.run(&["sh", "run.sh", "3"]).await,
        Ran {
            stdout: "out\n".into(),
            stderr: "moonlet: running on Alex's MacBook Pro\nerr\n".into(),
            status: 3,
        }
    );
}

#[tokio::test]
async fn a_routing_copy_lives_under_runs_and_not_in_sync_list() {
    let (c, mac) = linked().await;
    assert_eq!(
        c.run(&["sh", "run.sh", "3"]).await,
        Ran {
            stdout: "out\n".into(),
            stderr: "moonlet: running on Alex's MacBook Pro\nerr\n".into(),
            status: 3,
        }
    );
    let dir = c.worktree.file_name().unwrap();
    let copy = mac.home.path().join("runs/studio-mini/shop").join(dir);
    assert_eq!(
        std::fs::read_to_string(copy.join("run.sh")).unwrap(),
        "echo out\necho err >&2\nexit \"${1:-0}\"\n"
    );
    let listed: Value = mac.call("sync.list", json!({})).await;
    assert_eq!(listed, json!([]));
}

/// The routing copy on the Mac.
fn routing_copy(c: &Central, mac: &Daemon) -> PathBuf {
    mac.home
        .path()
        .join("runs/studio-mini/shop")
        .join(c.worktree.file_name().unwrap())
}

#[tokio::test]
async fn a_file_written_by_the_run_is_on_the_central_host_before_the_exit_status() {
    let (c, _mac) = linked().await;
    let ran = c
        .run(&["sh", "-c", "echo hi > out.txt; rm package.json"])
        .await;
    assert_eq!(ran.stderr, "moonlet: running on Alex's MacBook Pro\n");
    assert_eq!(
        std::fs::read_to_string(c.worktree.join("out.txt")).unwrap(),
        "hi\n"
    );
    assert!(!c.worktree.join("package.json").exists());
}

/// A background Bash call's `moonlet exec` can be killed outright when
/// Claude Code stops it (X90): its connection closes, and the run on the
/// worker stops and still brings its changes back.
#[tokio::test]
async fn a_killed_moonlet_exec_stops_its_run_and_brings_its_changes_back() {
    let (c, _mac) = linked().await;
    let (mut client, _run) = c
        .start(
            &[
                "sh",
                "-c",
                "echo x > before.txt; echo started; sleep 30; touch after.txt",
            ],
            &c.worktree.clone(),
            json!({}),
        )
        .await;
    loop {
        let f = tokio::time::timeout(Duration::from_secs(20), client.next_frame())
            .await
            .expect("the run never started")
            .unwrap()
            .unwrap();
        if matches!(&f, Frame::RunOutput { stream: 1, data, .. } if data.starts_with(b"started")) {
            break;
        }
    }
    drop(client);
    let mut job = Value::Null;
    for _ in 0..200 {
        job = jobs(&c).await[0].clone();
        if ["done", "stopped"].contains(&job["state"]["kind"].as_str().unwrap_or_default()) {
            break;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    // Well before the command's 30 s sleep would have ended.
    assert!(
        ["done", "stopped"].contains(&job["state"]["kind"].as_str().unwrap_or_default()),
        "the run went on: {job}"
    );
    assert_eq!(
        std::fs::read_to_string(c.worktree.join("before.txt")).unwrap(),
        "x\n"
    );
    assert!(!c.worktree.join("after.txt").exists());
}

#[tokio::test]
async fn a_commit_made_by_the_run_moves_the_sessions_branch() {
    let (c, _mac) = linked().await;
    let ran = c
        .run(&[
            "sh",
            "-c",
            "echo x > c.txt && git add c.txt && git -c user.name=t -c user.email=t@t -c commit.gpgsign=false commit -qm 'from the run'",
        ])
        .await;
    assert_eq!(ran.status, 0, "{ran:?}");
    assert_eq!(
        git(&c.worktree, &["log", "-1", "--format=%s"]),
        "from the run"
    );
    assert_eq!(git(&c.worktree, &["status", "--porcelain"]), "");
}

#[tokio::test]
async fn a_run_whose_changes_cannot_come_back_still_ends() {
    let (c, _mac) = linked().await;
    // The central host cannot write the run's file: its folder is read-only.
    write(&c.worktree.join("locked/keep.txt"), "kept\n");
    git(&c.worktree, &["add", "locked"]);
    git(
        &c.worktree,
        &[
            "-c",
            "user.name=t",
            "-c",
            "user.email=t@t",
            "-c",
            "commit.gpgsign=false",
            "commit",
            "-qm",
            "locked",
        ],
    );
    let locked = c.worktree.join("locked");
    let mode = |m: u32| {
        std::fs::set_permissions(&locked, std::os::unix::fs::PermissionsExt::from_mode(m)).unwrap()
    };
    mode(0o555);
    let ran = c.run(&["sh", "-c", "echo hi > locked/out.txt"]).await;
    mode(0o755);
    assert_eq!(ran_on(&ran), "Alex's MacBook Pro");
    assert!(
        ran.stderr
            .contains("moonlet: cannot bring back the run's changes"),
        "{ran:?}"
    );
}

#[tokio::test]
async fn a_command_on_a_worker_knows_its_session() {
    let (c, _mac) = linked().await;
    let ran = c.run(&["env"]).await;
    assert_eq!(ran_on(&ran), "Alex's MacBook Pro");
    let lines: Vec<&str> = ran.stdout.lines().collect();
    assert!(
        lines.contains(&format!("MOONLET_SESSION={}", c.session).as_str()),
        "{ran:?}"
    );
    assert!(lines.contains(&"MOONLET_ROUTED=1"), "{ran:?}");
}

#[tokio::test]
async fn two_commands_of_one_session_never_share_a_routing_copy() {
    let (c, _mac) = linked().await;
    // The copy exists already, so both would be ready at once.
    c.run(&["sh", "run.sh"]).await;
    // The Mac has two slots, but one copy of the session: one of them
    // runs there, the others here.
    let (a, b, d) = tokio::join!(
        c.run(&["sh", "-c", "sleep 1"]),
        c.run(&["sh", "-c", "echo b > b.txt; sleep 1.5; cat b.txt"]),
        c.run(&["sh", "-c", "sleep 1"])
    );
    assert_eq!((b.stdout.as_str(), b.status), ("b\n", 0), "{b:?}");
    let on_mac = [&a, &b, &d]
        .iter()
        .filter(|r| ran_on(r) == "Alex's MacBook Pro")
        .count();
    assert_eq!(on_mac, 1, "{a:?} {b:?} {d:?}");
}

#[tokio::test]
async fn cancelling_while_the_worker_prepares_never_runs_the_command() {
    let (c, _mac) = linked().await;
    let worktree = c.worktree.clone();
    // The first run makes the routing copy: cancelled meanwhile.
    let (mut client, run) = c
        .start(&["sh", "-c", "echo ran > ran.txt"], &worktree, json!({}))
        .await;
    let _: Value = client
        .request("exec.cancel", json!({ "run": run }))
        .await
        .unwrap();
    let ran = collect(client, run).await;
    assert_eq!(ran.status, 130, "{ran:?}");
    assert!(!worktree.join("ran.txt").exists());
}

#[tokio::test]
async fn a_command_starts_only_once_the_copy_matches_the_session() {
    let (c, mac) = linked().await;
    assert_eq!(c.run(&["cat", "package.json"]).await.stdout, "{}\n");
    // Edited on the central host between runs: the copy waits for the
    // next run to get it.
    write(&c.worktree.join("package.json"), "{\"name\":\"shop\"}\n");
    tokio::time::sleep(Duration::from_secs(2)).await;
    assert_eq!(
        std::fs::read_to_string(routing_copy(&c, &mac).join("package.json")).unwrap(),
        "{}\n"
    );
    assert_eq!(
        c.run(&["cat", "package.json"]).await.stdout,
        "{\"name\":\"shop\"}\n"
    );
}

#[tokio::test]
async fn a_file_changed_on_both_sides_during_a_run_keeps_the_central_version_and_saves_the_runs() {
    let (c, _mac) = linked().await;
    let (mut client, run) = c
        .start(
            &[
                "sh",
                "-c",
                "echo started; sleep 2; echo run > run.sh; echo run > other.txt",
            ],
            &c.worktree.clone(),
            json!({}),
        )
        .await;
    loop {
        let f = client.next_frame().await.unwrap().unwrap();
        if matches!(&f, Frame::RunOutput { stream: 1, data, .. } if data.starts_with(b"started")) {
            break;
        }
    }
    write(&c.worktree.join("run.sh"), "central\n");
    write(&c.worktree.join("notes.md"), "kept\n");
    let ran = collect(client, run).await;
    assert_eq!(ran.status, 0);
    assert_eq!(
        std::fs::read_to_string(c.worktree.join("run.sh")).unwrap(),
        "central\n"
    );
    assert_eq!(
        std::fs::read_to_string(c.worktree.join("other.txt")).unwrap(),
        "run\n"
    );
    assert_eq!(
        std::fs::read_to_string(c.worktree.join("notes.md")).unwrap(),
        "kept\n"
    );
    let last = ran.stderr.lines().last().unwrap().to_string();
    let prefix = "moonlet: run.sh changed on studio-mini during the run; the run's version is in ";
    assert!(last.starts_with(prefix), "{last}");
    let folder = PathBuf::from(&last[prefix.len()..]);
    assert_eq!(
        std::fs::read_to_string(folder.join("run.sh")).unwrap(),
        "run\n"
    );
    assert!(
        folder.starts_with(c.daemon.home.path().join("sync-leftovers")),
        "{}",
        folder.display()
    );
}

#[tokio::test]
async fn outputs_bring_back_an_ignored_coverage_folder() {
    let (c, _mac) = linked().await;
    // Last run's report, which this run's replaces.
    write(&c.worktree.join("coverage/old.txt"), "stale\n");
    let ran = c
        .run(&[
            "sh",
            "-c",
            "mkdir -p coverage/lcov && echo 87 > coverage/lcov/index.txt",
        ])
        .await;
    assert_eq!(ran.stderr, "moonlet: running on Alex's MacBook Pro\n");
    assert_eq!(
        std::fs::read_to_string(c.worktree.join("coverage/lcov/index.txt")).unwrap(),
        "87\n"
    );
    assert!(!c.worktree.join("coverage/old.txt").exists());
    // Ignored, so nothing of it shows as a change in the session.
    assert_eq!(git(&c.worktree, &["status", "--porcelain"]), "");
}

#[tokio::test]
async fn outputs_come_from_the_main_checkouts_list() {
    let (c, _mac) = linked().await;
    // The worktree's own list has no `outputs`; the main checkout's has
    // `coverage`.
    write(
        &c.worktree.join(".moonlet/config.toml"),
        "[heavy]\ncommands = [\"sh run.sh\", \"sh -c\", \"cat\", \"env\", \"pwd\", \"printf\", \"shop-tool\"]\nenv = [\"CI\"]\n",
    );
    let ran = c
        .run(&[
            "sh",
            "-c",
            "mkdir -p coverage && echo 87 > coverage/index.txt",
        ])
        .await;
    assert_eq!(ran.stderr, "moonlet: running on Alex's MacBook Pro\n");
    assert_eq!(
        std::fs::read_to_string(c.worktree.join("coverage/index.txt")).unwrap(),
        "87\n"
    );
}

#[tokio::test]
async fn a_symbolic_link_in_outputs_is_never_followed() {
    let (c, _mac) = linked().await;
    c.run(&[
        "sh",
        "-c",
        "mkdir -p coverage && echo 1 > coverage/a.txt && ln -s /etc coverage/etc",
    ])
    .await;
    let link = c.worktree.join("coverage/etc");
    let meta = std::fs::symlink_metadata(&link).unwrap();
    assert!(meta.file_type().is_symlink());
    assert_eq!(std::fs::read_link(&link).unwrap(), PathBuf::from("/etc"));
    // On the central host, a folder that leads elsewhere is never written
    // through.
    let elsewhere = tempfile::tempdir().unwrap();
    std::fs::remove_dir_all(c.worktree.join("coverage")).unwrap();
    std::os::unix::fs::symlink(elsewhere.path(), c.worktree.join("coverage")).unwrap();
    let ran = c
        .run(&["sh", "-c", "mkdir -p coverage && echo 2 > coverage/a.txt"])
        .await;
    assert_eq!(
        ran.stderr.lines().last().unwrap(),
        "moonlet: coverage is a symbolic link on studio-mini; not brought back"
    );
    assert!(!elsewhere.path().join("a.txt").exists());
}

#[tokio::test]
async fn an_outputs_path_that_is_a_symbolic_link_is_skipped() {
    let (c, _mac) = linked().await;
    let ran = c.run(&["sh", "-c", "ln -s /etc coverage"]).await;
    assert_eq!(
        ran.stderr.lines().last().unwrap(),
        "moonlet: coverage is a symbolic link; not brought back"
    );
    assert!(!c.worktree.join("coverage").exists());
}

#[tokio::test]
async fn outputs_over_one_gib_stay_on_the_worker_and_say_so() {
    let (c, _mac) = linked_as(&[("MOONLET_TEST_OUTPUTS_LIMIT", "10")]).await;
    let ran = c
        .run(&[
            "sh",
            "-c",
            "mkdir -p coverage && printf 01234567890123456789 > coverage/big.txt",
        ])
        .await;
    assert_eq!(
        ran.stderr.lines().last().unwrap(),
        "moonlet: outputs are 20 B, over the 10 B limit; not brought back"
    );
    assert!(!c.worktree.join("coverage").exists());
}

/// Where the run ran: its last "running on" line, as after a wait.
fn ran_on(ran: &Ran) -> &str {
    ran.stderr
        .lines()
        .filter_map(|l| l.strip_prefix("moonlet: running on "))
        .next_back()
        .unwrap_or("")
}

#[tokio::test]
async fn a_worker_that_has_not_approved_refuses_and_the_next_one_runs_it() {
    let (c, mac) = linked_with(RUN_CONFIG, &[], false).await;
    assert_eq!(ran_on(&c.run(&["sh", "run.sh"]).await), "studio-mini");
    // The Mac approved other commands of the project: not this one.
    let projects: Value = c.daemon.call("project.list", json!({})).await;
    let _: Value = mac
        .call(
            "heavy.approve",
            json!({ "identity": projects[0]["identity"], "commands": ["cat"], "env": ["CI"] }),
        )
        .await;
    assert_eq!(ran_on(&c.run(&["sh", "run.sh"]).await), "studio-mini");
    assert_eq!(
        ran_on(&c.run(&["cat", "package.json"]).await),
        "Alex's MacBook Pro"
    );
    approve_on(&c, &mac).await;
    assert_eq!(
        ran_on(&c.run(&["sh", "run.sh"]).await),
        "Alex's MacBook Pro"
    );
}

/// X89: the central host's approval is the account's, so a member runs the
/// project's commands without approving them itself.
#[tokio::test]
async fn a_worker_runs_what_the_account_approved_without_approving_itself() {
    let (c, _mac) = linked_in(RUN_CONFIG, &[], false, None, false).await;
    assert_eq!(
        ran_on(&c.run(&["sh", "run.sh"]).await),
        "Alex's MacBook Pro"
    );
}

impl Central {
    /// [`Central::run`] with `exec.run`'s `on`: the host the command names
    /// (X144).
    async fn run_on(&self, on: &str, argv: &[&str]) -> Ran {
        let (c, run) = self.start_on(on, argv).await;
        collect(c, run).await
    }

    /// [`Central::start`] in the worktree, with `exec.run`'s `on`.
    async fn start_on(&self, on: &str, argv: &[&str]) -> (Client, u32) {
        let mut c = self.daemon.app().await;
        let started: ExecRunStarted = c
            .request(
                "exec.run",
                json!({ "session": self.session, "argv": argv, "cwd": self.worktree, "env": {}, "on": on }),
            )
            .await
            .unwrap();
        (c, started.run)
    }
}

/// X144: a command that names a host runs there, though the session's
/// host has room; a name no host has runs it where it would have run,
/// saying so first.
#[tokio::test]
async fn a_named_host_runs_the_command() {
    let (c, _mac) = linked_on(RUN_CONFIG, &[("MOONLET_TEST_SLOT_WAIT_MS", "0")], &[], true, None, false).await;
    assert_eq!(ran_on(&c.run(&["sh", "run.sh"]).await), "studio-mini");
    assert_eq!(
        ran_on(&c.run_on("alex's  macbook pro", &["sh", "run.sh"]).await),
        "Alex's MacBook Pro"
    );
    let ran = c.run_on("Mac mini", &["sh", "run.sh"]).await;
    assert_eq!(ran_on(&ran), "studio-mini");
    assert!(
        ran.stderr.contains(
            "moonlet: no host named Mac mini takes heavy commands for shop (studio-mini, Alex's MacBook Pro do). Picking one by load.\n"
        ),
        "{}",
        ran.stderr
    );
    assert_eq!(ran_on(&c.run_on("any", &["sh", "run.sh"]).await), "studio-mini");
}

/// X144: a named host with no free slot keeps the command waiting for it,
/// up to the time a command waits (none here), then picks one by load.
#[tokio::test]
async fn a_named_host_that_is_full_waits_then_picks_by_load() {
    let (c, _mac) = linked().await;
    let ran = c.run_on("studio-mini", &["sh", "run.sh"]).await;
    assert_eq!(ran_on(&ran), "Alex's MacBook Pro");
    assert!(
        ran.stderr.contains("moonlet: studio-mini had no free slot for 0:00. Picking one by load.\n"),
        "{}",
        ran.stderr
    );
}

/// X144: a named host that refuses the command is named in a line, and
/// the command runs where it would have run.
#[tokio::test]
async fn a_named_host_that_refuses_is_named_in_a_line_and_the_command_runs_elsewhere() {
    let (c, _mac) = linked_with(RUN_CONFIG, &[], false).await;
    let ran = c.run_on("Alex's MacBook Pro", &["sh", "run.sh"]).await;
    assert_eq!(ran_on(&ran), "studio-mini");
    assert!(
        ran.stderr.contains("moonlet: Alex's MacBook Pro refused it ("),
        "{}",
        ran.stderr
    );
    assert!(ran.stderr.contains("). Picking one by load.\n"), "{}", ran.stderr);
}

/// X144: a session's host for heavy commands takes the commands that name
/// none; a line's own host wins; `null` clears it.
#[tokio::test]
async fn a_sessions_host_takes_its_commands() {
    let (c, _mac) = linked_on(RUN_CONFIG, &[("MOONLET_TEST_SLOT_WAIT_MS", "0")], &[], true, None, false).await;
    let set = |host: Value| {
        let c = &c;
        async move {
            let _: Value = c
                .daemon
                .call("session.set_heavy_host", json!({ "session": c.session, "host": host }))
                .await;
        }
    };
    set(json!("Alex's MacBook Pro")).await;
    let sessions: Value = c.daemon.call("session.list", json!({})).await;
    let me = sessions.as_array().unwrap().iter().find(|s| s["id"] == json!(c.session)).unwrap();
    assert_eq!(me["heavy_host"], json!("Alex's MacBook Pro"));
    assert_eq!(ran_on(&c.run(&["sh", "run.sh"]).await), "Alex's MacBook Pro");
    assert_eq!(ran_on(&c.run_on("this", &["sh", "run.sh"]).await), "studio-mini");
    // `any` names no host, as a line without `MOONLET_HOST`.
    assert_eq!(ran_on(&c.run_on("any", &["sh", "run.sh"]).await), "Alex's MacBook Pro");
    set(Value::Null).await;
    assert_eq!(ran_on(&c.run(&["sh", "run.sh"]).await), "studio-mini");
}

/// X144: only the app, a paired desktop or a phone chooses a session's
/// host: an agent names one per command, where the user sees it.
#[tokio::test]
async fn only_an_app_sets_a_sessions_heavy_host() {
    let c = central().await;
    let mut cli = Client::connect(&c.daemon.socket, "moonlet-cli").await.unwrap();
    let e = cli
        .request::<_, Value>("session.set_heavy_host", json!({ "session": c.session, "host": "devbox" }))
        .await
        .unwrap_err();
    assert_eq!(e.to_string(), "forbidden: only the moonlet app does that");
}

/// X144: a waiting job moved to another host starts there.
#[tokio::test]
async fn a_waiting_job_moved_to_another_host_starts_there() {
    let (c, _mac) = linked_on(
        RUN_CONFIG,
        &[("MOONLET_TEST_OWN_SLOTS_USED", "2"), ("MOONLET_TEST_SLOT_WAIT_MS", "20000")],
        &[],
        true,
        None,
        false,
    )
    .await;
    let (client, run) = c.start_on("studio-mini", &["sh", "run.sh"]).await;
    let mut id = None;
    for _ in 0..100 {
        let j = c.job_of(&c.session, "sh run.sh").await;
        if j["state"]["kind"] == json!("waiting") {
            id = j["id"].as_str().map(String::from);
            break;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    let id = id.expect("the job never waited");
    let moved: bool = c
        .daemon
        .call("job.run_on", json!({ "job": id, "host": "Alex's MacBook Pro" }))
        .await;
    assert!(moved);
    let ran = collect(client, run).await;
    assert_eq!(ran_on(&ran), "Alex's MacBook Pro");
    assert_eq!(ran.status, 0);
}

#[tokio::test]
async fn a_missing_tool_sends_the_command_to_the_next_worker() {
    let (c, _mac) = linked().await;
    let ran = c.run(&["shop-tool"]).await;
    assert_eq!(ran_on(&ran), "studio-mini");
    assert_eq!(ran.stdout, "tool\n");
}

#[tokio::test]
async fn a_worker_waiting_for_setup_approval_is_skipped() {
    let config = format!("setup = \"true\"\n{RUN_CONFIG}");
    let (c, _mac) = linked_with(&config, &[], true).await;
    assert_eq!(ran_on(&c.run(&["sh", "run.sh"]).await), "studio-mini");
}

/// The first `exec.setup` a paired device hears within `wait`.
async fn heard_setup(s: &mut tokio::net::TcpStream, wait: Duration) -> Option<Value> {
    let start = std::time::Instant::now();
    while start.elapsed() < wait {
        match tokio::time::timeout(wait - start.elapsed(), moonlet_proto::read_frame(s)).await {
            Ok(Ok(Some(Frame::Json(Message::Event { name, data })))) if name == "exec.setup" => return Some(data),
            Ok(Ok(Some(_))) => {}
            _ => return None,
        }
    }
    None
}

#[tokio::test]
async fn a_paired_phone_hears_and_runs_a_routing_copys_setup_and_a_paired_mac_does_not() {
    let config = format!("setup = \"touch set-up\"\n{RUN_CONFIG}");
    let port = std::net::TcpListener::bind("[::1]:0").unwrap().local_addr().unwrap().port();
    // The Mac listens on ::1: one on the central host's 127.0.0.1 takes
    // itself for its central host.
    let (c, mac) = linked_in(&config, &[("MOONLET_MOBILE_ADDRS", "::1")], true, Some(port), false).await;
    let addr = format!("[::1]:{port}");
    let mut listening = false;
    for _ in 0..100 {
        let st: Value = mac.call("mobile.status", json!({})).await;
        if st["listening"].as_array().is_some_and(|l| l.contains(&json!(addr))) {
            listening = true;
            break;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    assert!(listening, "the Mac never listened for paired devices");
    let token_for = async |name: &str, kind: DeviceKind| {
        let p: MobilePairing = mac.call("mobile.pair_start", json!({ "kind": kind })).await;
        moonlet_link::tailnet::pair(&[addr.clone()], &p.code, name, kind).await.unwrap().token
    };
    let mut phone = device(&addr, &token_for("Alex's iPhone", DeviceKind::Phone).await, "moonlet-mobile").await;
    let mut other_mac = device(&addr, &token_for("Sam's MacBook Air", DeviceKind::Desktop).await, "moonlet-app").await;
    assert_eq!(ran_on(&c.run(&["sh", "run.sh"]).await), "studio-mini");
    let asked = heard_setup(&mut phone, Duration::from_secs(10)).await.expect("the phone was never asked");
    assert_eq!(asked["command"], "touch set-up");
    assert_eq!(heard_setup(&mut other_mac, Duration::from_millis(500)).await, None, "a paired Mac heard it");
    // The phone answers it, and the Mac runs the command from then on.
    let copy = asked["copy"].clone();
    assert_eq!(refusal(&mut phone, 7, "sync.run_setup", json!({ "copy": copy, "command": "touch set-up" })).await, None);
    let mut on = String::new();
    for _ in 0..50 {
        on = ran_on(&c.run(&["sh", "run.sh"]).await).to_string();
        if on == "Alex's MacBook Pro" {
            break;
        }
        tokio::time::sleep(Duration::from_millis(200)).await;
    }
    assert_eq!(on, "Alex's MacBook Pro");
    assert!(routing_copy(&c, &mac).join("set-up").exists(), "setup did not run");
}

#[tokio::test]
async fn a_routing_copy_on_a_mac_waits_for_setup_approval() {
    let config = format!("setup = \"touch set-up\"\n{RUN_CONFIG}");
    let (c, mac) = linked_with(&config, &[], true).await;
    let mut app = mac.app().await;
    // An agent's CLI on the Mac never hears what only the app answers.
    let mut cli = Client::connect(&mac.socket, "moonlet-cli").await.unwrap();
    // Until the user approves the setup, the Mac refuses and the central host runs it.
    assert_eq!(ran_on(&c.run(&["sh", "run.sh"]).await), "studio-mini");
    // The Mac's app is asked, as for a live copy (X60).
    let asked = loop {
        let frame = tokio::time::timeout(Duration::from_secs(10), app.next_frame())
            .await
            .expect("the app was never asked")
            .unwrap()
            .unwrap();
        if let Frame::Json(Message::Event { name, data }) = frame
            && name == "exec.setup"
        {
            break data;
        }
    };
    while let Ok(Ok(Some(frame))) =
        tokio::time::timeout(Duration::from_millis(300), cli.next_frame()).await
    {
        if let Frame::Json(Message::Event { name, .. }) = frame {
            assert_ne!(name, "exec.setup", "the CLI heard it");
        }
    }
    // The session's own setup first, on the central host: the copy goes back
    // to the session's files after its setup, and keeps only what the session
    // has too.
    for _ in 0..300 {
        if c.worktree.join("set-up").exists() {
            break;
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    assert!(c.worktree.join("set-up").exists(), "the session's own setup did not run");
    let copy = asked["copy"].as_str().unwrap().to_string();
    assert_eq!(
        asked,
        json!({ "copy": copy, "host": "studio-mini", "project": "shop", "command": "touch set-up" })
    );
    // An app that starts later asks too.
    let waiting: Value = mac.call("exec.setups", json!({})).await;
    assert_eq!(waiting, json!([asked]));
    let _: Value = mac
        .call(
            "sync.run_setup",
            json!({ "copy": copy, "command": "touch set-up" }),
        )
        .await;
    let mut on = String::new();
    for _ in 0..50 {
        on = ran_on(&c.run(&["sh", "run.sh"]).await).to_string();
        if on == "Alex's MacBook Pro" {
            break;
        }
        tokio::time::sleep(Duration::from_millis(200)).await;
    }
    assert_eq!(on, "Alex's MacBook Pro");
    assert!(
        routing_copy(&c, &mac).join("set-up").exists(),
        "setup did not run"
    );
    let waiting: Value = mac.call("exec.setups", json!({})).await;
    assert_eq!(waiting, json!([]));
}

/// X62: a setup started while a command runs in the same routing copy, as
/// from a question answered late on another device, waits for the command:
/// all it changed goes back to the session. Asked for twice, it runs once.
#[tokio::test]
async fn a_setup_started_beside_a_command_waits_for_it_and_then_runs_once() {
    let told = tempfile::tempdir().unwrap();
    let log = told.path().join("setups");
    // Each run of the setup says where: the session's own too, on
    // studio-mini.
    let setup = format!("pwd >> {}", log.display());
    let (c, mac) = linked_with(&format!("setup = \"{setup}\"\n{RUN_CONFIG}"), &[], true).await;
    let on_the_mac = || std::fs::read_to_string(&log).unwrap_or_default().lines().filter(|l| l.contains("/runs/")).count();
    assert_eq!(ran_on(&c.run(&["sh", "run.sh"]).await), "studio-mini");
    let waiting: Value = mac.call("exec.setups", json!({})).await;
    let ask = json!({ "copy": waiting[0]["copy"], "command": setup });
    let _: Value = mac.call("sync.run_setup", ask.clone()).await;
    let mut on = String::new();
    for _ in 0..50 {
        on = ran_on(&c.run(&["sh", "run.sh"]).await).to_string();
        if on == "Alex's MacBook Pro" {
            break;
        }
        tokio::time::sleep(Duration::from_millis(200)).await;
    }
    assert_eq!(on, "Alex's MacBook Pro");
    assert_eq!(on_the_mac(), 1);

    let go = told.path().join("go");
    let command = format!("echo fixed > run.sh; echo made > made.txt; echo started; while [ ! -e {} ]; do sleep 0.1; done; echo end > end.txt", go.display());
    let (mut client, run) = c.start(&["sh", "-c", &command], &c.worktree.clone(), json!({})).await;
    loop {
        match client.next_frame().await.unwrap().unwrap() {
            Frame::RunOutput { stream: 1, data, .. } if data.starts_with(b"started") => break,
            _ => {}
        }
    }
    for _ in 0..2 {
        let _: Value = mac.call("sync.run_setup", ask.clone()).await;
    }
    // Longer than the setup takes.
    tokio::time::sleep(Duration::from_secs(2)).await;
    assert_eq!(on_the_mac(), 1, "the setup ran beside the command");
    std::fs::write(&go, "").unwrap();
    let ran = collect(client, run).await;
    assert_eq!(ran.status, 0, "{ran:?}");
    let read = |name: &str| std::fs::read_to_string(c.worktree.join(name)).ok();
    assert_eq!(
        (read("run.sh").as_deref(), read("made.txt").as_deref(), read("end.txt").as_deref()),
        (Some("fixed\n"), Some("made\n"), Some("end\n"))
    );
    // Then it runs, with no new question, and the next command runs there.
    for _ in 0..100 {
        if on_the_mac() > 1 {
            break;
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    for _ in 0..50 {
        on = ran_on(&c.run(&["sh", "-c", "true"]).await).to_string();
        if on == "Alex's MacBook Pro" {
            break;
        }
        tokio::time::sleep(Duration::from_millis(200)).await;
    }
    assert_eq!(on, "Alex's MacBook Pro");
    assert_eq!(on_the_mac(), 2, "the setup, asked for twice, runs once after the command");
}

/// X62: the central host goes away in the middle of the command a setup
/// waits for: the command stops, and the setup runs then, with no question.
#[tokio::test]
async fn a_setup_that_waits_for_a_command_runs_when_the_central_host_goes_away() {
    let told = tempfile::tempdir().unwrap();
    let log = told.path().join("setups");
    let setup = format!("pwd >> {}", log.display());
    // The Mac hears nothing from its central host for 1.5 s: gone.
    let silence = [("MOONLET_TEST_LINK_SILENCE_MS", "1500")];
    let (c, mac) = linked_with(&format!("setup = \"{setup}\"\n{RUN_CONFIG}"), &silence, true).await;
    let on_the_mac = || std::fs::read_to_string(&log).unwrap_or_default().lines().filter(|l| l.contains("/runs/")).count();
    assert_eq!(ran_on(&c.run(&["sh", "run.sh"]).await), "studio-mini");
    let waiting: Value = mac.call("exec.setups", json!({})).await;
    let ask = json!({ "copy": waiting[0]["copy"], "command": setup });
    let _: Value = mac.call("sync.run_setup", ask.clone()).await;
    let mut on = String::new();
    for _ in 0..50 {
        on = ran_on(&c.run(&["sh", "run.sh"]).await).to_string();
        if on == "Alex's MacBook Pro" {
            break;
        }
        tokio::time::sleep(Duration::from_millis(200)).await;
    }
    assert_eq!((on.as_str(), on_the_mac()), ("Alex's MacBook Pro", 1));

    let (mut client, _run) = c.start(&["sh", "-c", "echo started; sleep 60"], &c.worktree.clone(), json!({})).await;
    loop {
        match client.next_frame().await.unwrap().unwrap() {
            Frame::RunOutput { stream: 1, data, .. } if data.starts_with(b"started") => break,
            _ => {}
        }
    }
    let _: Value = mac.call("sync.run_setup", ask).await;
    let pid = nix::unistd::Pid::from_raw(c.daemon.child.id() as i32);
    nix::sys::signal::kill(pid, nix::sys::signal::Signal::SIGSTOP).unwrap();
    for _ in 0..200 {
        if on_the_mac() > 1 {
            break;
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    let ran = on_the_mac();
    nix::sys::signal::kill(pid, nix::sys::signal::Signal::SIGCONT).unwrap();
    assert_eq!(ran, 2);
}

#[tokio::test]
async fn a_worker_with_no_free_slot_is_skipped() {
    let (c, mac) = linked().await;
    let _: Value = mac
        .call("link.set", json!({ "worker": { "slots": 1 } }))
        .await;
    for _ in 0..100 {
        let list: Value = c.daemon.call("worker.list", json!({})).await;
        if list[0]["slots"] == json!(1) {
            break;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    let (mut first, run) = c
        .start(
            &["sh", "-c", "echo started; sleep 3"],
            &c.worktree.clone(),
            json!({}),
        )
        .await;
    let mut said = Vec::new();
    loop {
        match first.next_frame().await.unwrap().unwrap() {
            Frame::RunOutput {
                stream: 2, data, ..
            } => said.extend(data),
            Frame::RunOutput {
                stream: 1, data, ..
            } if data.starts_with(b"started") => break,
            _ => {}
        }
    }
    assert_eq!(
        String::from_utf8_lossy(&said),
        "moonlet: running on Alex's MacBook Pro\n"
    );
    assert_eq!(ran_on(&c.run(&["sh", "run.sh"]).await), "studio-mini");
    assert_eq!(collect(first, run).await.status, 0);
    // Once the Mac says its slot is free again.
    for _ in 0..100 {
        let list: Value = c.daemon.call("worker.list", json!({})).await;
        if list[0]["used"] == json!(0) {
            break;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    // Two at once: the Mac takes one, whatever the central host thought.
    // Long enough to overlap however slow preparing the other one is.
    let (a, b) = tokio::join!(
        c.run(&["sh", "-c", "sleep 4"]),
        c.run(&["sh", "-c", "sleep 4"])
    );
    let mut on = vec![ran_on(&a).to_string(), ran_on(&b).to_string()];
    on.sort();
    assert_eq!(on, ["Alex's MacBook Pro", "studio-mini"]);
}

/// The user's Macs sit at a load average of 25 to 45 with agent sessions
/// running: a free slot is room whatever the load.
#[tokio::test]
async fn a_host_at_a_high_load_average_with_a_free_slot_takes_the_command() {
    let (c, _mac) = linked_as(&[("MOONLET_TEST_LOAD", "1000")]).await;
    assert_eq!(ran_on(&c.run(&["sh", "run.sh"]).await), "Alex's MacBook Pro");
    // The session's host too, with nowhere else to send it.
    let alone = central_with(RUN_CONFIG, &[("MOONLET_TEST_LOAD", "1000")]).await;
    alone.approve_runs().await;
    let ran = alone.run(&["sh", "run.sh"]).await;
    assert_eq!(ran.stderr, "moonlet: running on studio-mini\nerr\n");
}

/// A session's host with a free slot keeps its command, however free the
/// other hosts are: no copy, fence or bringing back.
#[tokio::test]
async fn an_idle_session_host_keeps_its_command() {
    let (c, _mac) = linked_on(RUN_CONFIG, &[], &[], true, None, false).await;
    let ran = c.run(&["sh", "run.sh"]).await;
    assert_eq!(ran.stderr, "moonlet: running on studio-mini\nerr\n");
    let jobs = jobs(&c).await;
    assert_eq!(jobs[0]["worker"]["kind"], json!("central"));
    assert_eq!(jobs[0]["worker"]["slot"], json!(1));
}

impl Central {
    /// Gives this host `n` slots, as its This Mac page does.
    async fn set_slots(&self, n: u32) {
        let _: Value = self
            .daemon
            .call("link.set", json!({ "worker": { "slots": n } }))
            .await;
    }

    /// Another session of the project, its id.
    async fn another_session(&self, name: &str) -> String {
        let s: Value = self
            .daemon
            .call(
                "session.create",
                json!({ "project_id": self.project, "name": name }),
            )
            .await;
        s["id"].as_str().unwrap().into()
    }

    /// Starts `argv` in session `session`, at the top of its worktree.
    async fn start_in(&self, session: &str, argv: &[&str]) -> (Client, u32) {
        let mut c = self.daemon.app().await;
        let sessions: Value = c.request("session.list", json!({})).await.unwrap();
        let path = sessions
            .as_array()
            .unwrap()
            .iter()
            .find(|s| s["id"] == json!(session))
            .map(|s| s["path"].as_str().unwrap().to_string())
            .unwrap();
        let started: ExecRunStarted = c
            .request(
                "exec.run",
                json!({ "session": session, "argv": argv, "cwd": path, "env": {} }),
            )
            .await
            .unwrap();
        (c, started.run)
    }

    /// The job of the command whose stderr starts `moonlet: ` lines, by
    /// its command.
    async fn job_of(&self, session: &str, command: &str) -> Value {
        let list: Vec<Value> = self
            .daemon
            .call("job.list", json!({ "session": session }))
            .await;
        list.into_iter()
            .find(|j| j["command"] == json!(command))
            .unwrap_or_else(|| panic!("no job {command}"))
    }
}

/// Reads `client`'s output until stdout has `text`.
async fn until_printed(client: &mut Client, text: &[u8]) {
    let mut out = Vec::new();
    while !out.windows(text.len()).any(|w| w == text) {
        if let Frame::RunOutput { stream: 1, data, .. } = client.next_frame().await.unwrap().unwrap() {
            out.extend(data);
        }
    }
}

/// The timeline's lines of `job`.
fn timeline(job: &Value) -> Vec<String> {
    job["timeline"]
        .as_array()
        .unwrap()
        .iter()
        .map(|e| e["text"].as_str().unwrap().to_string())
        .collect()
}

#[tokio::test]
async fn with_every_slot_taken_a_command_waits_and_starts_when_one_frees() {
    let c = central_with(RUN_CONFIG, &[]).await;
    c.approve_runs().await;
    c.set_slots(1).await;
    let (mut first, run) = c
        .start(&["sh", "-c", "echo started; sleep 2"], &c.worktree.clone(), json!({}))
        .await;
    until_printed(&mut first, b"started").await;
    let (next, next_run) = c.start(&["sh", "run.sh"], &c.worktree.clone(), json!({})).await;
    // It waits, and its job says for what.
    let mut waiting = Value::Null;
    for _ in 0..50 {
        waiting = c.job_of(&c.session, "sh run.sh").await;
        if waiting["state"]["kind"] == json!("waiting") {
            break;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    assert_eq!(waiting["state"], json!({ "kind": "waiting", "for": "a free slot", "slot": true }));
    let (first, next) = tokio::join!(collect(first, run), collect(next, next_run));
    assert_eq!(first.status, 0);
    assert_eq!(next.status, 0);
    let lines: Vec<&str> = next.stderr.lines().collect();
    assert_eq!(
        lines[0],
        "moonlet: every host is full (studio-mini 1 of 1). Waiting for a free slot, up to 1:00 (0:00)"
    );
    assert!(lines[1].starts_with("moonlet: waited 0:0"), "{lines:?}");
    assert!(lines[1].ends_with(" for a slot on studio-mini"), "{lines:?}");
    assert_eq!(&lines[2..], ["moonlet: running on studio-mini", "err"]);
    let job = c.job_of(&c.session, "sh run.sh").await;
    let said = timeline(&job);
    assert_eq!(said[0], "Waiting for a free slot");
    assert_eq!(job["timeline"][0]["detail"], json!("Every host is full: studio-mini 1 of 1."));
    assert!(said[1].starts_with("Waited ") && said[1].ends_with(" s for a slot on studio-mini"), "{said:?}");
    assert_eq!(said[2], "Started on studio-mini");
}

#[tokio::test]
async fn a_command_waits_a_bounded_time_then_runs_on_its_own_host() {
    let c = central_with(RUN_CONFIG, &[("MOONLET_TEST_SLOT_WAIT_MS", "1500")]).await;
    c.approve_runs().await;
    c.set_slots(1).await;
    let (mut first, run) = c
        .start(&["sh", "-c", "echo started; sleep 20"], &c.worktree.clone(), json!({}))
        .await;
    until_printed(&mut first, b"started").await;
    let waited = std::time::Instant::now();
    let next = c.run(&["sh", "run.sh"]).await;
    assert!(waited.elapsed() >= Duration::from_millis(1500));
    assert_eq!(
        next.stderr,
        "moonlet: every host is full (studio-mini 1 of 1). Waiting for a free slot, up to 0:01 (0:00)\n\
         moonlet: every host was still full after 0:01. Running on studio-mini anyway.\n\
         moonlet: running on studio-mini\nerr\n"
    );
    let job = c.job_of(&c.session, "sh run.sh").await;
    assert_eq!(timeline(&job)[1], "Ran on studio-mini: every host was full");
    assert_eq!(
        job["timeline"][1]["detail"],
        json!("It waited 0:01 for a slot, the longest a command waits.")
    );
    // Both ran at once: the first is still going.
    assert_eq!(c.job_of(&c.session, "sh -c 'echo started; sleep 20'").await["state"]["kind"], json!("running"));
    let _: bool = first.request("exec.cancel", json!({ "run": run })).await.unwrap();
}

#[tokio::test]
async fn commands_waiting_from_two_sessions_are_served_in_the_order_they_came() {
    let c = central_with(RUN_CONFIG, &[]).await;
    c.approve_runs().await;
    c.set_slots(1).await;
    let other = c.another_session("Fix search").await;
    let order = tempfile::tempdir().unwrap();
    let log = order.path().join("order");
    let step = |name: &str| format!("echo {name} >> '{}'", log.display());
    let (mut first, run) = c.start_in(&c.session, &["sh", "-c", "echo started; sleep 1"]).await;
    until_printed(&mut first, b"started").await;
    // Fix search's command waits for the slot.
    let (b, b_run) = c.start_in(&other, &["sh", "-c", &step("b")]).await;
    assert_eq!(collect(first, run).await.status, 0);
    // Fix cart's next comes as the slot frees: it goes behind Fix search's.
    let (cc, c_run) = c.start_in(&c.session, &["sh", "-c", &step("c")]).await;
    let (b, cc) = tokio::join!(collect(b, b_run), collect(cc, c_run));
    assert_eq!((b.status, cc.status), (0, 0));
    assert_eq!(std::fs::read_to_string(&log).unwrap(), "b\nc\n");
}

#[tokio::test]
async fn a_waiting_command_can_run_here_now_or_be_stopped() {
    let c = central_with(RUN_CONFIG, &[]).await;
    c.approve_runs().await;
    c.set_slots(1).await;
    let (mut first, run) = c
        .start(&["sh", "-c", "echo started; sleep 20"], &c.worktree.clone(), json!({}))
        .await;
    until_printed(&mut first, b"started").await;
    let waiting = |command: &'static str| {
        let c = &c;
        async move {
            for _ in 0..100 {
                let j = c.job_of(&c.session, command).await;
                if j["state"]["kind"] == json!("waiting") {
                    return j["id"].as_str().unwrap().to_string();
                }
                tokio::time::sleep(Duration::from_millis(50)).await;
            }
            panic!("{command} never waited");
        }
    };
    let (now, now_run) = c.start(&["sh", "run.sh"], &c.worktree.clone(), json!({})).await;
    let id = waiting("sh run.sh").await;
    let _: bool = c.daemon.call("job.run_here", json!({ "job": id })).await;
    let ran = collect(now, now_run).await;
    assert_eq!(ran.status, 0);
    assert!(
        ran.stderr.ends_with(
            "moonlet: running on studio-mini instead, as asked from the Jobs panel\nmoonlet: running on studio-mini\nerr\n"
        ),
        "{}",
        ran.stderr
    );
    let (stop, stop_run) = c.start(&["cat", "package.json"], &c.worktree.clone(), json!({})).await;
    let id = waiting("cat package.json").await;
    let _: bool = c.daemon.call("job.stop", json!({ "job": id })).await;
    let stopped = collect(stop, stop_run).await;
    assert_eq!(stopped.status, 143);
    assert_eq!(c.job_of(&c.session, "cat package.json").await["state"]["kind"], json!("stopped"));
    let _: bool = first.request("exec.cancel", json!({ "run": run })).await.unwrap();
}

#[tokio::test]
async fn a_copy_that_cannot_match_in_time_refuses_not_fenced() {
    let (c, _mac) = linked().await;
    assert_eq!(
        ran_on(&c.run(&["sh", "run.sh"]).await),
        "Alex's MacBook Pro"
    );
    // Off its branch, the session cannot be fenced: the command stays.
    git(&c.worktree, &["checkout", "-q", "--detach"]);
    assert_eq!(ran_on(&c.run(&["sh", "run.sh"]).await), "studio-mini");
}

/// [`RUN_CONFIG`], with `sh -c` marked safe to run again.
const RERUN_CONFIG: &str = "[heavy]\ncommands = [\"sh run.sh\", \"sh -c\", \"cat\", \"env\", \"pwd\", \"printf\", \"shop-tool\"]\nenv = [\"CI\"]\noutputs = [\"coverage\"]\nrerun = [\"sh -c\"]\n";

/// Starts `argv` on the Mac, waits for its `started` line, then stops the
/// Mac's daemon (SIGSTOP) until the central host gives the run up. Gives
/// what came back after `started`, and the Mac's pid to SIGCONT.
async fn lose_the_mac_mid_run(c: &Central, mac: &Daemon, argv: &[&str]) -> (Ran, nix::unistd::Pid) {
    let (mut client, run) = c.start(argv, &c.worktree.clone(), json!({})).await;
    let mut said = Vec::new();
    loop {
        match client.next_frame().await.unwrap().unwrap() {
            Frame::RunOutput {
                stream: 2, data, ..
            } => said.extend(data),
            Frame::RunOutput {
                stream: 1, data, ..
            } if data.starts_with(b"started") => break,
            _ => {}
        }
    }
    assert_eq!(
        String::from_utf8_lossy(&said),
        "moonlet: running on Alex's MacBook Pro\n"
    );
    let pid = nix::unistd::Pid::from_raw(mac.child.id() as i32);
    nix::sys::signal::kill(pid, nix::sys::signal::Signal::SIGSTOP).unwrap();
    (collect(client, run).await, pid)
}

#[tokio::test]
async fn a_worker_lost_after_its_run_started_is_not_run_again_and_the_agent_hears_so() {
    let (c, mac) = linked().await;
    let (ran, pid) = lose_the_mac_mid_run(
        &c,
        &mac,
        &["sh", "-c", "echo started; sleep 3; echo finished"],
    )
    .await;
    nix::sys::signal::kill(pid, nix::sys::signal::Signal::SIGCONT).unwrap();
    assert_eq!(
        ran,
        Ran {
            stdout: "".into(),
            stderr: "moonlet: Alex's MacBook Pro went away during the run. The command may have run in part there; it was not run again.\n".into(),
            status: 125,
        }
    );
    let job = jobs(&c).await[0].clone();
    let texts: Vec<&str> = job["timeline"]
        .as_array()
        .unwrap()
        .iter()
        .map(|e| e["text"].as_str().unwrap())
        .collect();
    assert_eq!(
        texts,
        [
            "Started on Alex's MacBook Pro",
            "Alex's MacBook Pro went away",
            "Exited 125 · status went to Claude",
        ]
    );
    assert_eq!(
        job["timeline"][1]["detail"],
        json!("It missed 3 pings. The command may have run in part there; it was not run again. That run's changes were dropped.")
    );
    assert_eq!(job["state"], json!({ "kind": "done", "exit": 125 }));
}

#[tokio::test]
async fn a_command_marked_safe_to_run_again_runs_again_on_the_central_host() {
    let (c, mac) = linked_with(RERUN_CONFIG, &[], true).await;
    // On the Mac the run leaves a mark in its copy; on the central host
    // it does not.
    let (ran, pid) = lose_the_mac_mid_run(
        &c,
        &mac,
        &[
            "sh",
            "-c",
            "case \"$PWD\" in */runs/*) echo mac > from-mac.txt;; esac; echo started; sleep 3; echo finished",
        ],
    )
    .await;
    nix::sys::signal::kill(pid, nix::sys::signal::Signal::SIGCONT).unwrap();
    assert_eq!(ran.status, 0);
    assert_eq!(
        ran.stderr,
        "moonlet: Alex's MacBook Pro went away. Running again on studio-mini.\nmoonlet: running on studio-mini\n"
    );
    assert_eq!(ran.stdout, "started\nfinished\n");
}

#[tokio::test]
async fn a_worker_that_comes_back_stops_a_run_its_central_host_gave_up_on() {
    let (c, mac) = linked().await;
    let marker = tempfile::tempdir().unwrap();
    let after = marker.path().join("after");
    let command = format!("echo started; sleep 3; touch {}", after.display());
    // The command goes on while the Mac's daemon is stopped, and the
    // central host gives the run up.
    let (ran, pid) = lose_the_mac_mid_run(&c, &mac, &["sh", "-c", &command]).await;
    assert_eq!(ran.status, 125, "{ran:?}");
    // The Mac comes back before the command's end: it stops it.
    nix::sys::signal::kill(pid, nix::sys::signal::Signal::SIGCONT).unwrap();
    tokio::time::sleep(Duration::from_secs(5)).await;
    assert!(!after.exists(), "the given-up command went on on the Mac");
}

#[tokio::test]
async fn a_worker_whose_central_host_is_gone_stops_the_command_in_a_bounded_time() {
    // The Mac hears nothing from its central host for 1.5 s: gone.
    let (c, _mac) = linked_as(&[("MOONLET_TEST_LINK_SILENCE_MS", "1500")]).await;
    let marker = tempfile::tempdir().unwrap();
    let after = marker.path().join("after");
    let command = format!("echo started; sleep 5; touch {}", after.display());
    let (mut client, _run) = c.start(&["sh", "-c", &command], &c.worktree.clone(), json!({})).await;
    loop {
        if let Frame::RunOutput {
            stream: 1, data, ..
        } = client.next_frame().await.unwrap().unwrap()
            && data.starts_with(b"started")
        {
            break;
        }
    }
    // The central host stops answering, its link still open: nothing can
    // tell the Mac it gave up.
    let pid = nix::unistd::Pid::from_raw(c.daemon.child.id() as i32);
    nix::sys::signal::kill(pid, nix::sys::signal::Signal::SIGSTOP).unwrap();
    tokio::time::sleep(Duration::from_secs(7)).await;
    let went_on = after.exists();
    nix::sys::signal::kill(pid, nix::sys::signal::Signal::SIGCONT).unwrap();
    assert!(!went_on, "the command went on on the Mac");
}

#[tokio::test]
async fn a_mac_running_another_hosts_command_is_kept_awake_until_it_ends() {
    // What the Mac would do with its power assertion, written down rather
    // than done: a test never keeps this machine awake.
    let log = tempfile::tempdir().unwrap();
    let awake = log.path().join("awake");
    let (c, _mac) = linked_as(&[("MOONLET_TEST_AWAKE_LOG", awake.to_str().unwrap())]).await;
    let read = || std::fs::read_to_string(&awake).unwrap_or_default();
    assert_eq!(read(), "");
    let (mut client, run) = c
        .start(&["sh", "-c", "echo started; sleep 1"], &c.worktree.clone(), json!({}))
        .await;
    loop {
        if let Frame::RunOutput {
            stream: 1, data, ..
        } = client.next_frame().await.unwrap().unwrap()
            && data.starts_with(b"started")
        {
            break;
        }
    }
    assert_eq!(read(), "hold\n");
    assert_eq!(collect(client, run).await.status, 0);
    for _ in 0..100 {
        if read() == "hold\nrelease\n" {
            break;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    assert_eq!(read(), "hold\nrelease\n");
}

#[tokio::test]
async fn an_abandoned_runs_changes_never_reach_the_session() {
    let (c, mac) = linked().await;
    let (mut client, run) = c
        .start(
            &["sh", "-c", "echo mac > from-mac.txt; echo started; sleep 3"],
            &c.worktree.clone(),
            json!({}),
        )
        .await;
    loop {
        if let Frame::RunOutput {
            stream: 1, data, ..
        } = client.next_frame().await.unwrap().unwrap()
            && data.starts_with(b"started")
        {
            break;
        }
    }
    let pid = nix::unistd::Pid::from_raw(mac.child.id() as i32);
    nix::sys::signal::kill(pid, nix::sys::signal::Signal::SIGSTOP).unwrap();
    // Given up, and not run again.
    let ran = collect(client, run).await;
    assert_eq!(ran.status, 125);
    assert!(!c.worktree.join("from-mac.txt").exists());
    nix::sys::signal::kill(pid, nix::sys::signal::Signal::SIGCONT).unwrap();
    // The Mac links again; the abandoned run's file goes with its copy's
    // return to the fence, and never reaches the session.
    let copy = routing_copy(&c, &mac);
    for _ in 0..200 {
        if !copy.join("from-mac.txt").exists() {
            break;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    assert!(!copy.join("from-mac.txt").exists());
    tokio::time::sleep(Duration::from_secs(2)).await;
    assert!(!c.worktree.join("from-mac.txt").exists());
    // And the Mac runs the next command from the session's files.
    assert_eq!(
        ran_on(&c.run(&["sh", "run.sh"]).await),
        "Alex's MacBook Pro"
    );
    assert!(!c.worktree.join("from-mac.txt").exists());
}

#[tokio::test]
async fn the_copys_path_reads_as_the_sessions_in_output() {
    let (c, _mac) = linked().await;
    let ran = c.run(&["sh", "-c", "pwd; echo \"$PWD/run.sh\" >&2"]).await;
    assert_eq!(ran_on(&ran), "Alex's MacBook Pro");
    let session = c.worktree.display().to_string();
    assert_eq!(ran.stdout, format!("{session}\n"));
    assert!(
        ran.stderr.ends_with(&format!("{session}/run.sh\n")),
        "{}",
        ran.stderr
    );
}

async fn gone(path: &Path) -> bool {
    for _ in 0..200 {
        if !path.exists() {
            return true;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    false
}

#[tokio::test]
async fn archiving_the_session_removes_its_routing_copies() {
    let (c, mac) = linked().await;
    assert_eq!(
        ran_on(&c.run(&["sh", "run.sh"]).await),
        "Alex's MacBook Pro"
    );
    let copy = routing_copy(&c, &mac);
    assert!(copy.exists());
    let _: Value = c
        .daemon
        .call("session.archive", json!({ "id": c.session, "force": true }))
        .await;
    assert!(gone(&copy).await, "the routing copy stayed");
    assert!(!mac.home.path().join("sync-leftovers").exists());
}

#[tokio::test]
async fn turning_heavy_commands_off_removes_the_routing_copies() {
    let (c, mac) = linked().await;
    assert_eq!(
        ran_on(&c.run(&["sh", "run.sh"]).await),
        "Alex's MacBook Pro"
    );
    let copy = routing_copy(&c, &mac);
    let _: Value = mac
        .call("link.set", json!({ "worker": { "enabled": false } }))
        .await;
    assert!(gone(&copy).await, "the routing copy stayed");
}

#[tokio::test]
async fn a_routing_copy_unused_for_seven_days_is_removed() {
    let (c, mac) = linked_as(&[
        ("MOONLET_TEST_RUN_COPY_TTL_MS", "1500"),
        ("MOONLET_TEST_RUN_COPY_SWEEP_MS", "100"),
    ])
    .await;
    assert_eq!(
        ran_on(&c.run(&["sh", "run.sh"]).await),
        "Alex's MacBook Pro"
    );
    assert!(
        gone(&routing_copy(&c, &mac)).await,
        "the routing copy stayed"
    );
    // And the next run makes it again.
    assert_eq!(
        ran_on(&c.run(&["sh", "run.sh"]).await),
        "Alex's MacBook Pro"
    );
}

async fn jobs(c: &Central) -> Vec<Value> {
    c.daemon
        .call("job.list", json!({ "session": c.session }))
        .await
}

/// A job's stored output, as one text per stream.
async fn stored(c: &Central, job: &str) -> (String, String) {
    let (mut out, mut err, mut from) = (String::new(), String::new(), 0u64);
    loop {
        let got: Value = c
            .daemon
            .call("job.output", json!({ "job": job, "from": from }))
            .await;
        for chunk in got["chunks"].as_array().unwrap() {
            let text = chunk["text"].as_str().unwrap();
            if chunk["stream"] == json!(1) {
                out.push_str(text)
            } else {
                err.push_str(text)
            }
        }
        from = got["next"].as_u64().unwrap();
        if got["more"] != json!(true) {
            return (out, err);
        }
    }
}

#[tokio::test]
async fn jobs_outlive_a_daemon_restart_and_keep_the_last_fifty() {
    let mut c = central_with(RUN_CONFIG, &[("MOONLET_TEST_JOBS_KEPT", "3")]).await;
    c.approve_runs().await;
    for n in ["1", "2", "3", "4"] {
        c.run(&["sh", "run.sh", n]).await;
    }
    let commands = |list: &[Value]| -> Vec<String> {
        list.iter()
            .map(|j| j["command"].as_str().unwrap().to_string())
            .collect()
    };
    let before = jobs(&c).await;
    assert_eq!(
        commands(&before),
        ["sh run.sh 4", "sh run.sh 3", "sh run.sh 2"]
    );
    assert_eq!(before[0]["state"], json!({ "kind": "done", "exit": 4 }));
    c.daemon.restart().await;
    let after = jobs(&c).await;
    assert_eq!(
        commands(&after),
        ["sh run.sh 4", "sh run.sh 3", "sh run.sh 2"]
    );
    let id = after[0]["id"].as_str().unwrap();
    assert_eq!(
        stored(&c, id).await,
        (
            "out\n".to_string(),
            "moonlet: running on studio-mini\nerr\n".to_string()
        )
    );
}

#[tokio::test]
async fn archiving_the_session_removes_its_jobs() {
    let c = central_with(RUN_CONFIG, &[]).await;
    c.approve_runs().await;
    c.run(&["sh", "run.sh"]).await;
    assert_eq!(jobs(&c).await.len(), 1);
    let _: Value = c
        .daemon
        .call("session.archive", json!({ "id": c.session, "force": true }))
        .await;
    assert_eq!(jobs(&c).await, Vec::<Value>::new());
    assert!(!c.daemon.home.path().join("jobs").join(&c.session).exists());
}

#[tokio::test]
async fn a_character_split_across_two_writes_reads_whole() {
    let c = central_with(RUN_CONFIG, &[]).await;
    c.approve_runs().await;
    // "é" is two bytes, written apart.
    let mut events = c.daemon.app().await;
    c.run(&["sh", "-c", "printf '\\303'; sleep 0.3; printf '\\251\\n'"])
        .await;
    let id = jobs(&c).await[0]["id"].as_str().unwrap().to_string();
    assert_eq!(stored(&c, &id).await.0, "é\n");
    // As it came, too.
    let mut heard = String::new();
    while let Ok(Ok(Some(frame))) =
        tokio::time::timeout(Duration::from_millis(300), events.next_frame()).await
    {
        if let Frame::Json(Message::Event { name, data }) = frame
            && name == "job.output"
        {
            for chunk in data["chunks"].as_array().unwrap() {
                if chunk["stream"] == json!(1) {
                    heard.push_str(chunk["text"].as_str().unwrap());
                }
            }
        }
    }
    assert_eq!(heard, "é\n");
}

#[tokio::test]
async fn a_job_lists_what_came_back_and_the_env_names_only() {
    let (c, _mac) = linked().await;
    let (client, run) = c
        .start(
            &["sh", "-c", "echo one > out.txt; printf 'a\\nb\\n' > run.sh; mkdir -p coverage; printf 12345 > coverage/x"],
            &c.worktree.clone(),
            json!({ "CI": "secret-value" }),
        )
        .await;
    assert_eq!(collect(client, run).await.status, 0);
    let list = jobs(&c).await;
    let job = &list[0];
    assert!(!job.to_string().contains("secret-value"), "{job}");
    assert_eq!(job["env"], json!(["CI"]));
    assert_eq!(job["state"], json!({ "kind": "done", "exit": 0 }));
    assert_eq!(
        job["brought"],
        json!([
            { "path": "out.txt", "added": 1, "removed": 0 },
            { "path": "run.sh", "added": 2, "removed": 3 },
        ])
    );
    assert_eq!(job["outputs"], json!([{ "path": "coverage", "bytes": 5 }]));
    assert_eq!(job["worker"]["name"], json!("Alex's MacBook Pro"));
    assert_eq!(job["worker"]["slot"], json!(1));
    assert_eq!(job["worker"]["slots"], json!(2));
    assert!(
        job["worker"]["copy"].as_str().unwrap().ends_with(&format!(
            "runs/studio-mini/shop/{}",
            c.worktree.file_name().unwrap().to_str().unwrap()
        )),
        "{job}"
    );
    let phases: Vec<&str> = job["phases"]
        .as_array()
        .unwrap()
        .iter()
        .map(|p| p["name"].as_str().unwrap())
        .collect();
    assert_eq!(
        phases,
        [
            "Copy matched the session",
            "Ran on Alex's MacBook Pro",
            "Brought back",
            "Exit status to Claude"
        ]
    );
    assert!(job["phases"][1]["took_ms"].is_u64(), "{job}");
}

#[tokio::test]
async fn output_over_ten_mib_keeps_its_start_and_end() {
    let c = central_with(RUN_CONFIG, &[("MOONLET_TEST_JOB_OUTPUT_MAX", "1000")]).await;
    c.approve_runs().await;
    let ran = c
        .run(&[
            "sh",
            "-c",
            "i=0; while [ $i -lt 300 ]; do echo line$i; i=$((i+1)); done",
        ])
        .await;
    assert_eq!(ran.stdout.lines().count(), 300);
    let id = jobs(&c).await[0]["id"].as_str().unwrap().to_string();
    let (out, err) = stored(&c, &id).await;
    assert!(out.starts_with("line0\nline1\n"), "{out}");
    assert!(out.ends_with("line298\nline299\n"), "{out}");
    assert!(out.len() < 1100, "{}", out.len());
    assert!(
        err.lines()
            .any(|l| l.starts_with("moonlet: ") && l.ends_with(" of output dropped here")),
        "{err}"
    );
}

/// The log file `exec.exited` names when run `run` ends (X90).
async fn exited_log(mut c: Client, run: u32) -> PathBuf {
    loop {
        let frame = tokio::time::timeout(Duration::from_secs(20), c.next_frame())
            .await
            .expect("the run never ended")
            .unwrap()
            .expect("the daemon closed the connection");
        if let Frame::Json(Message::Event { name, data }) = frame
            && name == "exec.exited"
            && data["run"] == json!(run)
        {
            return PathBuf::from(data["log"].as_str().expect("no log in exec.exited"));
        }
    }
}

#[tokio::test]
async fn a_jobs_whole_output_is_in_its_log_file() {
    use std::os::unix::fs::PermissionsExt;
    let c = central_with(RUN_CONFIG, &[]).await;
    c.approve_runs().await;
    let (client, run) = c
        .start(
            &[
                "sh",
                "-c",
                "echo one; sleep 0.3; echo two >&2; sleep 0.3; printf '\\033[31mthree\\033[0m\\n'",
            ],
            &c.worktree.clone(),
            json!({}),
        )
        .await;
    let log = exited_log(client, run).await;
    let id = jobs(&c).await[0]["id"].as_str().unwrap().to_string();
    assert_eq!(
        log,
        c.daemon
            .home
            .path()
            .join("jobs")
            .join(&c.session)
            .join(format!("{id}.log"))
    );
    assert_eq!(
        std::fs::read_to_string(&log).unwrap(),
        "moonlet: running on studio-mini\none\ntwo\n\u{1b}[31mthree\u{1b}[0m\n"
    );
    assert_eq!(
        std::fs::metadata(&log).unwrap().permissions().mode() & 0o777,
        0o600
    );
}

#[tokio::test]
async fn a_log_over_ten_mib_keeps_its_start_and_end() {
    let c = central_with(RUN_CONFIG, &[("MOONLET_TEST_JOB_OUTPUT_MAX", "1000")]).await;
    c.approve_runs().await;
    let (client, run) = c
        .start(
            &[
                "sh",
                "-c",
                "i=0; while [ $i -lt 300 ]; do echo line$i; i=$((i+1)); done",
            ],
            &c.worktree.clone(),
            json!({}),
        )
        .await;
    let log = std::fs::read_to_string(exited_log(client, run).await).unwrap();
    assert!(
        log.starts_with("moonlet: running on studio-mini\nline0\nline1\n"),
        "{log}"
    );
    assert!(log.ends_with("line298\nline299\n"), "{log}");
    assert!(log.len() < 1200, "{}", log.len());
    assert!(
        log.lines()
            .any(|l| l.starts_with("moonlet: ") && l.ends_with(" of output dropped here")),
        "{log}"
    );
}

#[tokio::test]
async fn a_jobs_log_goes_with_the_job() {
    let c = central_with(RUN_CONFIG, &[("MOONLET_TEST_JOBS_KEPT", "1")]).await;
    c.approve_runs().await;
    let (client, run) = c
        .start(&["sh", "run.sh"], &c.worktree.clone(), json!({}))
        .await;
    let first = exited_log(client, run).await;
    assert!(first.exists());
    let (client, run) = c
        .start(&["sh", "run.sh"], &c.worktree.clone(), json!({}))
        .await;
    let second = exited_log(client, run).await;
    assert!(!first.exists(), "the dropped job's log stayed");
    assert!(second.exists());
    let _: Value = c
        .daemon
        .call("session.archive", json!({ "id": c.session, "force": true }))
        .await;
    assert!(!second.exists(), "the archived session's log stayed");
}

#[tokio::test]
async fn a_jobs_phases_and_timeline_after_a_rerun() {
    let (c, mac) = linked_with(RERUN_CONFIG, &[], true).await;
    let (mut client, run) = c
        .start(
            &["sh", "-c", "echo started; sleep 3"],
            &c.worktree.clone(),
            json!({}),
        )
        .await;
    loop {
        if let Frame::RunOutput {
            stream: 1, data, ..
        } = client.next_frame().await.unwrap().unwrap()
            && data.starts_with(b"started")
        {
            break;
        }
    }
    let pid = nix::unistd::Pid::from_raw(mac.child.id() as i32);
    nix::sys::signal::kill(pid, nix::sys::signal::Signal::SIGSTOP).unwrap();
    let ran = collect(client, run).await;
    nix::sys::signal::kill(pid, nix::sys::signal::Signal::SIGCONT).unwrap();
    assert_eq!(ran.status, 0);
    let job = jobs(&c).await[0].clone();
    let texts: Vec<&str> = job["timeline"]
        .as_array()
        .unwrap()
        .iter()
        .map(|e| e["text"].as_str().unwrap())
        .collect();
    assert_eq!(
        texts,
        [
            "Started on Alex's MacBook Pro",
            "Alex's MacBook Pro went away",
            "Ran again on studio-mini, from the same files",
            "Exited 0 · status went to Claude",
        ]
    );
    assert_eq!(
        job["timeline"][1]["detail"],
        json!("It missed 3 pings. That run's changes were dropped.")
    );
    let (_, err) = stored(&c, job["id"].as_str().unwrap()).await;
    assert!(err.contains("──── run 2 · studio-mini ────\n"), "{err}");
}

#[tokio::test]
async fn stopping_a_job_gives_exit_143_and_brings_its_changes_back() {
    let (c, _mac) = linked().await;
    let (mut client, run) = c
        .start(
            &["sh", "-c", "echo x > done.txt; echo started; sleep 30"],
            &c.worktree.clone(),
            json!({}),
        )
        .await;
    loop {
        if let Frame::RunOutput {
            stream: 1, data, ..
        } = client.next_frame().await.unwrap().unwrap()
            && data.starts_with(b"started")
        {
            break;
        }
    }
    let id = jobs(&c).await[0]["id"].as_str().unwrap().to_string();
    let stopped: bool = c.daemon.call("job.stop", json!({ "job": id })).await;
    assert!(stopped);
    let ran = collect(client, run).await;
    assert_eq!(ran.status, 143);
    assert!(
        ran.stderr
            .contains("moonlet: stopped from the Jobs panel\n"),
        "{}",
        ran.stderr
    );
    assert_eq!(
        std::fs::read_to_string(c.worktree.join("done.txt")).unwrap(),
        "x\n"
    );
    assert_eq!(
        jobs(&c).await[0]["state"],
        json!({ "kind": "stopped", "exit": 143 })
    );
}

#[tokio::test]
async fn stop_all_stops_every_running_and_waiting_job() {
    let c = central_with(RUN_CONFIG, &[]).await;
    c.approve_runs().await;
    let mut started = Vec::new();
    for _ in 0..2 {
        let (mut client, run) = c
            .start(
                &["sh", "-c", "echo started; sleep 30"],
                &c.worktree.clone(),
                json!({}),
            )
            .await;
        loop {
            if let Frame::RunOutput {
                stream: 1, data, ..
            } = client.next_frame().await.unwrap().unwrap()
                && data.starts_with(b"started")
            {
                break;
            }
        }
        started.push((client, run));
    }
    let n: u32 = c
        .daemon
        .call("job.stop_all", json!({ "session": c.session }))
        .await;
    assert_eq!(n, 2);
    for (client, run) in started {
        assert_eq!(collect(client, run).await.status, 143);
    }
}

#[tokio::test]
async fn job_run_here_needs_a_waiting_job() {
    let c = central_with(RUN_CONFIG, &[]).await;
    c.approve_runs().await;
    c.run(&["sh", "run.sh"]).await;
    let id = jobs(&c).await[0]["id"].as_str().unwrap().to_string();
    assert_eq!(
        c.daemon.fails("job.run_here", json!({ "job": id })).await,
        "not_waiting: the job is not waiting for a machine"
    );
}

#[tokio::test]
async fn a_job_going_on_when_the_daemon_stops_is_lost() {
    let mut c = central_with(RUN_CONFIG, &[]).await;
    c.approve_runs().await;
    let (mut client, _run) = c
        .start(
            &["sh", "-c", "echo started; sleep 30"],
            &c.worktree.clone(),
            json!({}),
        )
        .await;
    loop {
        if let Frame::RunOutput {
            stream: 1, data, ..
        } = client.next_frame().await.unwrap().unwrap()
            && data.starts_with(b"started")
        {
            break;
        }
    }
    c.daemon.restart().await;
    assert_eq!(jobs(&c).await[0]["state"], json!({ "kind": "lost" }));
    // It ended when the daemon stopped, whatever later restarts say.
    let ended = jobs(&c).await[0]["ended_at"].clone();
    tokio::time::sleep(Duration::from_millis(50)).await;
    c.daemon.restart().await;
    assert_eq!(jobs(&c).await[0]["ended_at"], ended);
}

/// Reads `client`'s output until its first stdout; gives that and the
/// stderr before it.
async fn first_stdout(client: &mut Client) -> (String, String) {
    let mut stderr = Vec::new();
    loop {
        match client.next_frame().await.unwrap().unwrap() {
            Frame::RunOutput { stream: 1, data, .. } => {
                return (String::from_utf8_lossy(&data).into(), String::from_utf8_lossy(&stderr).into());
            }
            Frame::RunOutput { data, .. } => stderr.extend(data),
            _ => {}
        }
    }
}

/// A job's stored output as the user reads it: every stream, in order.
async fn stored_as_read(c: &Central, job: &str) -> String {
    let (mut text, mut from) = (String::new(), 0u64);
    loop {
        let got: Value = c
            .daemon
            .call("job.output", json!({ "job": job, "from": from }))
            .await;
        for chunk in got["chunks"].as_array().unwrap() {
            text.push_str(chunk["text"].as_str().unwrap());
        }
        from = got["next"].as_u64().unwrap();
        if got["more"] != json!(true) {
            return text;
        }
    }
}

const STOPPED_LINE: &str = "moonlet: stopped from the Jobs panel\n";

/// Runs `script` until it prints `started`, stops its job from the Jobs
/// panel and collects the run: gives that and the job's id.
async fn stopped_once_started(c: &Central, script: &str) -> (Ran, String) {
    let (mut client, run) = c.start(&["sh", "-c", script], &c.worktree.clone(), json!({})).await;
    until_printed(&mut client, b"started").await;
    let id = jobs(c).await[0]["id"].as_str().unwrap().to_string();
    let stopped: bool = c.daemon.call("job.stop", json!({ "job": id })).await;
    assert!(stopped);
    (collect(client, run).await, id)
}

#[tokio::test]
async fn a_job_stopped_twice_or_then_by_stop_all_says_it_was_stopped_once() {
    let c = central_with(RUN_CONFIG, &[]).await;
    c.approve_runs().await;
    for again in ["job.stop", "job.stop_all"] {
        let (mut client, run) = c
            .start(&["sh", "-c", "echo started; sleep 30"], &c.worktree.clone(), json!({}))
            .await;
        until_printed(&mut client, b"started").await;
        let id = jobs(&c).await[0]["id"].as_str().unwrap().to_string();
        let stopped: bool = c.daemon.call("job.stop", json!({ "job": id })).await;
        assert!(stopped);
        let params = if again == "job.stop" {
            json!({ "job": id })
        } else {
            json!({ "session": c.session })
        };
        let _: Value = c.daemon.call(again, params).await;
        let ran = collect(client, run).await;
        assert_eq!(ran.status, 143);
        assert_eq!(ran.stderr.matches(STOPPED_LINE).count(), 1, "{again}: {}", ran.stderr);
        assert_eq!(stored_as_read(&c, &id).await.matches(STOPPED_LINE).count(), 1, "{again}");
    }
}

#[tokio::test]
async fn a_command_that_ignores_sigterm_says_it_was_stopped_after_its_output_and_exits_137() {
    let c = central_with(RUN_CONFIG, &[]).await;
    c.approve_runs().await;
    // It goes on until it is killed after the grace period.
    let (ran, id) = stopped_once_started(&c, "trap '' TERM; echo started; while :; do echo tick; sleep 0.1; done").await;
    assert_eq!(ran.status, 137);
    assert!(ran.stdout.matches("tick\n").count() > 10, "{}", ran.stdout);
    assert!(ran.stderr.ends_with(STOPPED_LINE), "{}", ran.stderr);
    let read = stored_as_read(&c, &id).await;
    assert!(read.ends_with(&format!("tick\n{STOPPED_LINE}")), "{read}");
    assert_eq!(read.matches(STOPPED_LINE).count(), 1, "{read}");
    assert_eq!(jobs(&c).await[0]["state"], json!({ "kind": "stopped", "exit": 137 }));
}

#[tokio::test]
async fn a_command_that_handles_sigterm_and_exits_1_is_still_stopped() {
    let c = central_with(RUN_CONFIG, &[]).await;
    c.approve_runs().await;
    let (ran, _) = stopped_once_started(&c, "trap 'exit 1' TERM; echo started; while :; do sleep 0.1; done").await;
    assert_eq!(ran.status, 1);
    assert!(ran.stderr.ends_with(STOPPED_LINE), "{}", ran.stderr);
    assert_eq!(jobs(&c).await[0]["state"], json!({ "kind": "stopped", "exit": 1 }));
}

#[tokio::test]
async fn a_job_stopped_before_the_daemon_stops_still_shows_the_stop_after_a_restart() {
    let mut c = central_with(RUN_CONFIG, &[]).await;
    c.approve_runs().await;
    let (mut client, _run) = c
        .start(
            &["sh", "-c", "trap '' TERM; echo started; sleep 30"],
            &c.worktree.clone(),
            json!({}),
        )
        .await;
    until_printed(&mut client, b"started").await;
    let id = jobs(&c).await[0]["id"].as_str().unwrap().to_string();
    let stopped: bool = c.daemon.call("job.stop", json!({ "job": id })).await;
    assert!(stopped);
    // The daemon stops within the command's grace period, before the run
    // ends.
    c.daemon.restart().await;
    let job = jobs(&c).await[0].clone();
    assert_eq!(job["state"], json!({ "kind": "lost" }));
    assert_eq!(timeline(&job), ["Started on studio-mini", "Asked to stop from the Jobs panel"]);
}

#[tokio::test]
async fn a_command_that_exits_0_on_sigterm_is_stopped_with_the_line_last() {
    let c = central_with(RUN_CONFIG, &[]).await;
    c.approve_runs().await;
    let (ran, _) = stopped_once_started(&c, "trap 'exit 0' TERM; echo started; while :; do sleep 0.1; done").await;
    assert_eq!(ran.status, 0);
    assert!(ran.stderr.ends_with(STOPPED_LINE), "{}", ran.stderr);
    assert_eq!(jobs(&c).await[0]["state"], json!({ "kind": "stopped", "exit": 0 }));
}

#[tokio::test]
async fn a_stop_after_the_command_ended_by_itself_leaves_it_done_without_the_line() {
    let c = central_with(RUN_CONFIG, &[("MOONLET_TEST_DRAIN_MS", "5000")]).await;
    c.approve_runs().await;
    // Its shell exits at once; what it left in the background holds the
    // output open while the run waits for it.
    let (mut client, run) = c
        .start(&["sh", "-c", "echo $$; sleep 30 & exit 0"], &c.worktree.clone(), json!({}))
        .await;
    let shell = nix::unistd::Pid::from_raw(first_stdout(&mut client).await.0.trim().parse().unwrap());
    while nix::sys::signal::kill(shell, None).is_ok() {
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    let id = jobs(&c).await[0]["id"].as_str().unwrap().to_string();
    // The run is still going while its output drains: the Stop is taken.
    let stopped: bool = c.daemon.call("job.stop", json!({ "job": id })).await;
    assert!(stopped);
    let ran = collect(client, run).await;
    assert_eq!(ran.status, 0);
    assert!(!ran.stderr.contains(STOPPED_LINE), "{}", ran.stderr);
    let job = jobs(&c).await[0].clone();
    assert_eq!(job["state"], json!({ "kind": "done", "exit": 0 }));
    assert!(!stored_as_read(&c, &id).await.contains(STOPPED_LINE));
}

#[tokio::test]
async fn a_stop_after_the_command_exited_before_it_was_reaped_leaves_it_done() {
    // The run leaves the exited command unreaped a while: the Stop comes
    // in after the exit and before the run sees it.
    let c = central_with(RUN_CONFIG, &[("MOONLET_TEST_REAP_LATE_MS", "10000")]).await;
    c.approve_runs().await;
    let (mut client, run) = c
        .start(&["sh", "-c", "echo $$; exit 3"], &c.worktree.clone(), json!({}))
        .await;
    let shell = first_stdout(&mut client).await.0.trim().to_string();
    // Exited: a zombie until it is reaped.
    loop {
        let stat = Command::new("ps").args(["-o", "stat=", "-p", &shell]).output().unwrap().stdout;
        assert!(!stat.is_empty(), "reaped before the Stop");
        if stat.starts_with(b"Z") {
            break;
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    let id = jobs(&c).await[0]["id"].as_str().unwrap().to_string();
    let stopped: bool = c.daemon.call("job.stop", json!({ "job": id })).await;
    assert!(stopped);
    let ran = collect(client, run).await;
    assert_eq!(ran.status, 3);
    assert!(!ran.stderr.contains(STOPPED_LINE), "{}", ran.stderr);
    assert_eq!(jobs(&c).await[0]["state"], json!({ "kind": "done", "exit": 3 }));
}

#[tokio::test]
async fn the_stopped_line_starts_on_its_own_line_after_partial_output_on_its_stream() {
    let c = central_with(RUN_CONFIG, &[]).await;
    c.approve_runs().await;
    let (mut client, run) = c
        .start(
            &["sh", "-c", "printf partial >&2; sleep 0.3; printf 'out\\n'; sleep 30"],
            &c.worktree.clone(),
            json!({}),
        )
        .await;
    let (_, stderr) = first_stdout(&mut client).await;
    let id = jobs(&c).await[0]["id"].as_str().unwrap().to_string();
    let stopped: bool = c.daemon.call("job.stop", json!({ "job": id })).await;
    assert!(stopped);
    let ran = collect(client, run).await;
    assert_eq!(stderr + &ran.stderr, format!("moonlet: running on studio-mini\npartial\n{STOPPED_LINE}"));
}

#[tokio::test]
async fn the_stopped_line_starts_on_its_own_line_after_output_without_one() {
    let c = central_with(RUN_CONFIG, &[]).await;
    c.approve_runs().await;
    let (mut client, run) = c
        .start(&["sh", "-c", "printf partial; sleep 30"], &c.worktree.clone(), json!({}))
        .await;
    until_printed(&mut client, b"partial").await;
    let id = jobs(&c).await[0]["id"].as_str().unwrap().to_string();
    let stopped: bool = c.daemon.call("job.stop", json!({ "job": id })).await;
    assert!(stopped);
    let ran = collect(client, run).await;
    assert_eq!(ran.status, 143);
    let read = stored_as_read(&c, &id).await;
    assert!(read.ends_with(&format!("partial\n{STOPPED_LINE}")), "{read:?}");
}

#[tokio::test]
async fn a_job_still_going_on_is_kept_past_the_limit() {
    let c = central_with(RUN_CONFIG, &[("MOONLET_TEST_JOBS_KEPT", "1")]).await;
    c.approve_runs().await;
    let (client, run) = c
        .start(&["sh", "-c", "sleep 2"], &c.worktree.clone(), json!({}))
        .await;
    c.run(&["sh", "run.sh"]).await;
    let commands = |list: Vec<Value>| -> Vec<String> {
        list.iter()
            .map(|j| j["command"].as_str().unwrap().to_string())
            .collect()
    };
    assert_eq!(commands(jobs(&c).await), ["sh run.sh", "sh -c 'sleep 2'"]);
    assert_eq!(collect(client, run).await.status, 0);
    // Once it has ended, the next job drops it.
    c.run(&["sh", "run.sh"]).await;
    assert_eq!(commands(jobs(&c).await), ["sh run.sh"]);
}

#[tokio::test]
async fn a_stopped_job_whose_worker_goes_away_does_not_run_again() {
    // Even a command marked safe to run again.
    let (c, mac) = linked_with(RERUN_CONFIG, &[], true).await;
    let (mut client, run) = c
        .start(
            &["sh", "-c", "echo started; sleep 3; echo finished"],
            &c.worktree.clone(),
            json!({}),
        )
        .await;
    loop {
        if let Frame::RunOutput {
            stream: 1, data, ..
        } = client.next_frame().await.unwrap().unwrap()
            && data.starts_with(b"started")
        {
            break;
        }
    }
    let id = jobs(&c).await[0]["id"].as_str().unwrap().to_string();
    let pid = nix::unistd::Pid::from_raw(mac.child.id() as i32);
    nix::sys::signal::kill(pid, nix::sys::signal::Signal::SIGSTOP).unwrap();
    let app = c.daemon.app().await;
    let stop = tokio::spawn(async move {
        let mut app = app;
        app.request::<_, Value>("job.stop", json!({ "job": id }))
            .await
    });
    let ran = collect(client, run).await;
    nix::sys::signal::kill(pid, nix::sys::signal::Signal::SIGCONT).unwrap();
    assert_eq!(stop.await.unwrap().unwrap(), json!(true));
    assert_eq!(ran.status, 143, "{ran:?}");
    // It never ran again: no second "started", nor "finished".
    assert_eq!(ran.stdout, "");
    assert!(!ran.stderr.contains("Running again"), "{ran:?}");
    assert_eq!(
        jobs(&c).await[0]["state"],
        json!({ "kind": "stopped", "exit": 143 })
    );
}

#[tokio::test]
async fn stopping_a_job_while_its_worker_prepares_never_runs_it() {
    let (c, _mac) = linked().await;
    let worktree = c.worktree.clone();
    // The first run makes the routing copy: stopped meanwhile.
    let (client, run) = c
        .start(&["sh", "-c", "echo ran > ran.txt"], &worktree, json!({}))
        .await;
    let id = jobs(&c).await[0]["id"].as_str().unwrap().to_string();
    let stopped: Value = c.daemon.call("job.stop", json!({ "job": id })).await;
    assert_eq!(stopped, json!(true));
    let ran = collect(client, run).await;
    assert_eq!(ran.status, 143, "{ran:?}");
    assert!(!worktree.join("ran.txt").exists());
    assert_eq!(
        jobs(&c).await[0]["state"],
        json!({ "kind": "stopped", "exit": 143 })
    );
}

#[tokio::test]
async fn an_agents_cli_neither_reads_nor_stops_jobs() {
    let c = central_with(RUN_CONFIG, &[]).await;
    c.approve_runs().await;
    c.run(&["sh", "run.sh"]).await;
    let id = jobs(&c).await[0]["id"].as_str().unwrap().to_string();
    let mut cli = Client::connect(&c.daemon.socket, "moonlet-cli")
        .await
        .unwrap();
    for (method, params) in [
        ("job.list", json!({ "session": c.session })),
        ("job.output", json!({ "job": id })),
        ("job.stop", json!({ "job": id })),
        ("job.stop_all", json!({ "session": c.session })),
        ("job.run_here", json!({ "job": id })),
    ] {
        let e = cli.request::<_, Value>(method, params).await.unwrap_err();
        assert_eq!(
            e.to_string(),
            "forbidden: only the moonlet app does that",
            "{method}"
        );
    }
    // Nor does it hear a job's output as it comes.
    let mut listening = Client::connect(&c.daemon.socket, "moonlet-cli")
        .await
        .unwrap();
    c.run(&["sh", "run.sh"]).await;
    while let Ok(Ok(Some(frame))) =
        tokio::time::timeout(Duration::from_millis(500), listening.next_frame()).await
    {
        if let Frame::Json(Message::Event { name, .. }) = frame {
            assert!(!name.starts_with("job."), "the CLI heard {name}");
        }
    }
}

#[tokio::test]
async fn approving_on_a_worker_clears_its_not_approved_line() {
    let (c, mac) = linked_with(RUN_CONFIG, &[], false).await;
    assert_eq!(ran_on(&c.run(&["sh", "run.sh"]).await), "studio-mini");
    let status: Value = c.daemon.call("exec.status", json!({})).await;
    assert_eq!(
        status["skips"][0]["reason"],
        json!("not_approved"),
        "{status}"
    );
    approve_on(&c, &mac).await;
    for _ in 0..100 {
        let status: Value = c.daemon.call("exec.status", json!({})).await;
        if status["skips"] == json!([]) {
            return;
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    panic!("the central host still says the Mac has not approved");
}

#[tokio::test]
async fn exec_status_lists_the_central_host_its_runs_and_why_workers_were_skipped() {
    let (c, _mac) = linked_with(RUN_CONFIG, &[], false).await;
    // Not approved on the Mac: it is skipped, and the command runs here.
    let (mut client, run) = c
        .start(
            &["sh", "-c", "echo started; sleep 30"],
            &c.worktree.clone(),
            json!({}),
        )
        .await;
    loop {
        if let Frame::RunOutput {
            stream: 1, data, ..
        } = client.next_frame().await.unwrap().unwrap()
            && data.starts_with(b"started")
        {
            break;
        }
    }
    let status: Value = c.daemon.call("exec.status", json!({})).await;
    assert_eq!(status["host"]["name"], json!("studio-mini"));
    assert_eq!(status["host"]["slots"], json!(2));
    assert_eq!(status["host"]["load"], json!(0.5));
    let running = status["running"].as_array().unwrap();
    assert_eq!(running.len(), 1);
    assert_eq!(running[0]["worker"], json!("studio-mini"));
    assert_eq!(
        running[0]["command"],
        json!("sh -c 'echo started; sleep 30'")
    );
    assert_eq!(running[0]["session"], json!(c.session));
    assert_eq!(
        status["skips"],
        json!([{
            "worker": MAC_ID,
            "project": "shop",
            "reason": "not_approved",
            "detail": "this machine has not approved the project's heavy commands",
        }])
    );
    let _: bool = client
        .request("exec.cancel", json!({ "run": run }))
        .await
        .unwrap();
    collect(client, run).await;
    let status: Value = c.daemon.call("exec.status", json!({})).await;
    assert_eq!(status["running"], json!([]));
    // Other sessions' commands are not for an agent's CLI.
    let mut cli = Client::connect(&c.daemon.socket, "moonlet-cli")
        .await
        .unwrap();
    let e = cli
        .request::<_, Value>("exec.status", json!({}))
        .await
        .unwrap_err();
    assert_eq!(
        e.to_string(),
        "forbidden: only the moonlet app does that"
    );
}
