//! `moonlet team wiki-check`, the `PreToolUse` hook of a teammate's chat
//! (X142). For a write in the team's wiki it prints Claude's decision: allow
//! for a page by its exact path, deny for any other file there. For a path
//! outside the wiki it prints nothing and exits 0; for a path that reaches
//! the wiki another way, or a call it cannot read, it exits 2 with one line
//! on stderr. It needs no daemon.

use std::io::Write;
use std::process::{Command, Stdio};

/// The check, for a test of its decision. Its 8 s limit is set to two
/// minutes: on a loaded test machine a check can wait past 8 s for its
/// turn and answer "took too long" instead (seen on CI). The limit itself
/// is the hung check's test, which keeps it.
fn moonlet() -> Command {
    let mut cmd = Command::new(env!("CARGO_BIN_EXE_moonlet"));
    cmd.env("MOONLET_TEST_WIKI_CHECK_MOST_MS", "120000");
    cmd
}

fn check(wiki: &str, projects: &[&str], payload: &str) -> (i32, String, String) {
    let mut cmd = moonlet();
    cmd.args(["team", "wiki-check", "--wiki", wiki]);
    for p in projects {
        cmd.args(["--project", p]);
    }
    let mut child = cmd
        .env("MOONLET_SOCK", "/nonexistent/moonlet.sock")
        .env_remove("MOONLET_TERMINAL")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    child.stdin.take().unwrap().write_all(payload.as_bytes()).unwrap();
    let out = child.wait_with_output().unwrap();
    (out.status.code().unwrap(), String::from_utf8(out.stdout).unwrap(), String::from_utf8(out.stderr).unwrap())
}

#[test]
fn the_wiki_check_allows_pages_denies_the_rest_and_leaves_other_paths_alone() {
    let root = tempfile::tempdir().unwrap();
    let root = std::fs::canonicalize(root.path()).unwrap();
    let w = root.join("wiki");
    std::fs::create_dir_all(w.join("team")).unwrap();
    let ws = w.display().to_string();
    let write = |path: String| format!(r#"{{"hook_event_name":"PreToolUse","tool_name":"Write","cwd":"/","tool_input":{{"file_path":{path:?},"content":"x"}}}}"#);
    let allow = r#"{"hookSpecificOutput":{"hookEventName":"PreToolUse","permissionDecision":"allow","permissionDecisionReason":"moonlet: a page of the team's wiki"}}"#.to_string() + "\n";
    assert_eq!(check(&ws, &["storefront"], &write(format!("{ws}/team/naming.md"))), (0, allow.clone(), String::new()));
    assert_eq!(check(&ws, &["storefront"], &write(format!("{ws}/index.md"))), (0, allow.clone(), String::new()));
    assert_eq!(check(&ws, &["storefront"], &write(format!("{ws}/projects/storefront/checkout.md"))), (0, allow, String::new()));
    let deny = r#"{"hookSpecificOutput":{"hookEventName":"PreToolUse","permissionDecision":"deny","permissionDecisionReason":"moonlet: team/Naming.md is no page of the team's wiki: its pages are index.md, team/<name>.md and projects/<project>/<name>.md, named in lowercase letters, digits and -"}}"#.to_string() + "\n";
    assert_eq!(check(&ws, &["storefront"], &write(format!("{ws}/team/Naming.md"))), (0, deny, String::new()));
    let deny = check(&ws, &[], &write(format!("{ws}/projects/storefront/checkout.md")));
    assert_eq!((deny.0, deny.1.contains(r#""permissionDecision":"deny""#)), (0, true), "no such project: {deny:?}");
    // Outside the wiki: nothing printed, so Claude's own rules decide.
    assert_eq!(check(&ws, &["storefront"], &write(format!("{}/notes.md", root.display()))), (0, String::new(), String::new()));
    // Another way into the wiki, or a call it cannot read: refused outright.
    let upper = ws.replace("/wiki", "/WIKI");
    assert_eq!(
        check(&ws, &[], &write(format!("{upper}/team/naming.md"))),
        (2, String::new(), format!("moonlet: this path reaches the team's wiki another way: write it by its path {ws}\n"))
    );
    assert_eq!(check(&ws, &[], "not json"), (2, String::new(), "moonlet: the team's wiki check could not read the tool call\n".to_string()));
    let no_path = r#"{"hook_event_name":"PreToolUse","tool_name":"Write","cwd":"/","tool_input":{}}"#;
    assert_eq!(check(&ws, &[], no_path), (2, String::new(), "moonlet: no file path to check against the team's wiki\n".to_string()));
}

fn check_bash(wiki: &str, command: &str) -> (i32, String, String) {
    check_bash_in(wiki, "/", command)
}

fn check_bash_in(wiki: &str, cwd: &str, command: &str) -> (i32, String, String) {
    let mut child = moonlet()
        .args(["team", "wiki-check", "--bash", "--wiki", wiki])
        .env("MOONLET_SOCK", "/nonexistent/moonlet.sock")
        .env_remove("MOONLET_TERMINAL")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    let payload = serde_json::json!({ "hook_event_name": "PreToolUse", "tool_name": "Bash", "cwd": cwd, "tool_input": { "command": command } });
    child.stdin.take().unwrap().write_all(payload.to_string().as_bytes()).unwrap();
    let out = child.wait_with_output().unwrap();
    (out.status.code().unwrap(), String::from_utf8(out.stdout).unwrap(), String::from_utf8(out.stderr).unwrap())
}

/// QA N1: a Bash redirect wrote a page in another letter case. The chat's
/// Bash hook refuses any command whose text names the wiki, in any letter
/// case, by any of its paths; it parses nothing.
#[test]
fn the_bash_check_refuses_every_command_that_names_the_wiki() {
    let root = tempfile::tempdir().unwrap();
    let real = std::fs::canonicalize(root.path()).unwrap();
    let w = real.join("team/.shared/w1/wiki");
    std::fs::create_dir_all(w.join("team")).unwrap();
    // The wiki as the chat is given it, through a link to its folder.
    std::os::unix::fs::symlink(real.join("team"), real.join("home")).unwrap();
    let given = real.join("home/.shared/w1/wiki").display().to_string();
    let refused = (2, String::new(), "moonlet: use Read on the team's wiki, by the paths index.md lists; never Bash\n".to_string());
    let ws = w.display().to_string();
    for command in [
        format!("echo x > {given}/team/Naming.md"),
        format!("printf x > {}/team/naming.md", given.to_uppercase()),
        format!("cp a.md {ws}/team/copy.md"),
        format!("mv {ws}/team/naming.md {ws}/team/Naming.md"),
        format!("cat {}/index.md", ws.replace("/team/", "/TEAM/")),
        format!("cd {ws} && rm team/naming.md"),
        "printf x > ../.shared/w1/wiki/team/Bad.md".to_string(),
        "ls ../.SHARED/".to_string(),
    ] {
        assert_eq!(check_bash(&given, &command), refused, "{command}");
    }
    // The /tmp and /private/tmp forms of a path are one folder on a Mac.
    let tmp = "/tmp/team/.shared/w1/wiki";
    assert_eq!(check_bash(tmp, "echo x > /private/tmp/team/.shared/w1/wiki/team/x.md"), refused);
    assert_eq!(check_bash("/private/tmp/w/wiki", "cat /tmp/w/wiki/index.md"), refused);
    assert_eq!(check_bash("/private/tmp/w/wiki", "cat /TMP/W/WIKI/index.md"), refused);
    // Any other command: nothing printed, so Claude's rules decide.
    assert_eq!(check_bash(&given, "cargo test -p moonlet-core"), (0, String::new(), String::new()));
    assert_eq!(check_bash(&given, &format!("ls {}/home", real.display())), (0, String::new(), String::new()));
    // What it cannot read, it refuses.
    let mut child = moonlet()
        .args(["team", "wiki-check", "--bash", "--wiki", &given])
        .stdin(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    child.stdin.take().unwrap().write_all(b"not json").unwrap();
    let out = child.wait_with_output().unwrap();
    assert_eq!((out.status.code(), String::from_utf8(out.stderr).unwrap()), (Some(2), "moonlet: the team's wiki check could not read the tool call\n".to_string()));
}

/// Security review B1: a command run inside the team's `.shared` folder
/// names no wiki path, so where it runs is checked too, and `.shared`
/// is matched without its slash.
#[test]
fn the_bash_check_refuses_every_command_run_in_the_teams_shared_folder() {
    let root = tempfile::tempdir().unwrap();
    let root = std::fs::canonicalize(root.path()).unwrap();
    let w = root.join("team/.shared/w1/wiki");
    std::fs::create_dir_all(w.join("team")).unwrap();
    let own = root.join("team/t1");
    std::fs::create_dir_all(&own).unwrap();
    let ws = w.display().to_string();
    let refused = (2, String::new(), "moonlet: use Read on the team's wiki, by the paths index.md lists; never Bash\n".to_string());
    // Run there, the shell stays there: the teammate is told to ask for a new chat.
    let stuck = (2, String::new(), "moonlet: your shell is in the team's shared folder; ask the user to start a new chat\n".to_string());
    assert_eq!(check_bash_in(&ws, &format!("{ws}/team"), "printf x > Naming.md"), stuck);
    assert_eq!(check_bash_in(&ws, &root.join("team/.shared/w1").display().to_string(), "printf x > wiki/team/Naming.md"), stuck);
    assert_eq!(check_bash_in(&ws, &root.join("team/.shared").display().to_string(), &format!("cat {ws}/index.md")), stuck);
    // The folder by another letter case, or through a link, is the same folder.
    std::os::unix::fs::symlink(root.join("team/.shared"), root.join("s")).unwrap();
    assert_eq!(check_bash_in(&ws, &root.join("s/W1/WIKI").display().to_string(), "ls"), stuck);
    assert_eq!(check_bash_in(&ws, &own.display().to_string(), "cd ../.shared"), refused);
    assert_eq!(check_bash_in(&ws, &own.display().to_string(), "ls ../.SHARED"), refused);
    assert_eq!(check_bash_in(&ws, &own.display().to_string(), "ls"), (0, String::new(), String::new()));
}

/// Security review: past Claude's 10 s hook timeout a hung check would let
/// the call through, so the check refuses it itself after about 8 s.
#[test]
fn a_hung_wiki_check_refuses_the_call_before_claudes_timeout() {
    for args in [vec!["--wiki", "/tmp/w/wiki"], vec!["--bash", "--wiki", "/tmp/w/wiki"]] {
        let started = std::time::Instant::now();
        let mut child = Command::new(env!("CARGO_BIN_EXE_moonlet"))
            .args(["team", "wiki-check"])
            .args(&args)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .unwrap();
        // A call that never ends: stdin stays open.
        let mut stdin = child.stdin.take().unwrap();
        stdin.write_all(br#"{"tool_input":"#).unwrap();
        let out = child.wait_with_output().unwrap();
        drop(stdin);
        let took = started.elapsed();
        assert_eq!(
            (out.status.code(), String::from_utf8(out.stdout).unwrap(), String::from_utf8(out.stderr).unwrap()),
            (Some(2), String::new(), "moonlet: the team's wiki check took too long\n".to_string()),
            "{args:?}"
        );
        assert!(took >= std::time::Duration::from_secs(7) && took < std::time::Duration::from_secs(10), "{took:?}");
    }
}

/// Bob 2026-12-05: where a Bash call runs is part of the check, so a call
/// that does not say where is refused (fail closed).
#[test]
fn the_bash_check_refuses_a_call_with_no_cwd() {
    let mut child = moonlet()
        .args(["team", "wiki-check", "--bash", "--wiki", "/tmp/w/wiki"])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    child.stdin.take().unwrap().write_all(br#"{"hook_event_name":"PreToolUse","tool_name":"Bash","tool_input":{"command":"ls"}}"#).unwrap();
    let out = child.wait_with_output().unwrap();
    assert_eq!(
        (out.status.code(), String::from_utf8(out.stdout).unwrap(), String::from_utf8(out.stderr).unwrap()),
        (Some(2), String::new(), "moonlet: the team's wiki check got no folder the command runs in\n".to_string())
    );
}
