//! `moonlet team wiki-check`, the `PreToolUse` hook of a teammate's chat
//! (X142). For a write in the team's wiki it prints Claude's decision: allow
//! for a page by its exact path, deny for any other file there. For a path
//! outside the wiki it prints nothing and exits 0; for a path that reaches
//! the wiki another way, or a call it cannot read, it exits 2 with one line
//! on stderr. It needs no daemon.

use std::io::Write;
use std::process::{Command, Stdio};

fn check(wiki: &str, projects: &[&str], payload: &str) -> (i32, String, String) {
    let mut cmd = Command::new(env!("CARGO_BIN_EXE_moonlet"));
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
