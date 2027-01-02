//! X127: teammates over the daemon's RPCs.

mod common;

use std::time::{Duration, Instant};

use common::agent::{Agent, CALLER, stand_in};
use common::{Daemon, tz_at, within, within_value};
use moonlet_proto::methods;
use moonlet_proto::types::{Channel, Project, Teammate, TerminalInfo, Workspace};
use moonlet_proto::{Frame, Message};
use serde_json::json;

#[tokio::test]
async fn a_teammate_is_hired_changed_and_let_go_and_outlives_a_restart() {
    let mut d = Daemon::start(tempfile::tempdir().unwrap(), &[]).await;
    let ws: Vec<Workspace> = d.call(methods::WORKSPACE_LIST, json!({})).await;
    let mut app = d.app().await;

    let mira: Teammate = d
        .call(
            methods::TEAM_HIRE,
            json!({"workspace": ws[0].id, "name": "Mira", "role": "Staff manager"}),
        )
        .await;
    assert_eq!(
        (mira.name.as_str(), mira.role.as_str(), mira.all_projects),
        ("Mira", "Staff manager", true)
    );
    // Every connected app hears of it.
    hears_team_changed(&mut app).await;

    let err = d
        .try_call(
            methods::TEAM_HIRE,
            json!({"workspace": ws[0].id, "name": "mira", "role": "QA"}),
        )
        .await
        .unwrap_err();
    assert!(err.contains("mira is already on the team"), "{err}");

    let changed: Teammate = d
        .call(
            methods::TEAM_UPDATE,
            json!({"id": mira.id, "role": "CTO", "paused": true}),
        )
        .await;
    assert_eq!((changed.role.as_str(), changed.paused), ("CTO", true));
    hears_team_changed(&mut app).await;
    // Each field changes when it is given, and stays when it is not.
    let changed: Teammate = d
        .call(
            methods::TEAM_UPDATE,
            json!({"id": mira.id, "name": "Mia", "instructions": "Keep the board moving.", "color": "blue", "model": "opus", "mode": "manual", "project_ids": [], "all_projects": false}),
        )
        .await;
    let got = serde_json::to_value(&changed).unwrap();
    for (field, value) in [
        ("name", json!("Mia")),
        ("role", json!("CTO")),
        ("instructions", json!("Keep the board moving.")),
        ("color", json!("blue")),
        ("model", json!("opus")),
        ("mode", json!("manual")),
        ("project_ids", json!([])),
        ("all_projects", json!(false)),
        ("paused", json!(true)),
    ] {
        assert_eq!(got[field], value, "{field}");
    }
    let _: Teammate = d.call(methods::TEAM_UPDATE, json!({"id": mira.id, "name": "Mira"})).await;

    d.restart().await;
    let team: Vec<Teammate> = d.call(methods::TEAM_LIST, json!({})).await;
    assert_eq!(team.len(), 1);
    assert_eq!(
        (team[0].name.as_str(), team[0].role.as_str(), team[0].paused),
        ("Mira", "CTO", true)
    );

    let mut app = d.app().await;
    let _: serde_json::Value = d.call(methods::TEAM_LET_GO, json!({"id": mira.id})).await;
    hears_team_changed(&mut app).await;
    let team: Vec<Teammate> = d.call(methods::TEAM_LIST, json!({})).await;
    assert!(team.is_empty());
}

#[tokio::test]
async fn a_teammates_chat_mode_and_write_folders_are_saved() {
    let mut d = Daemon::start(tempfile::tempdir().unwrap(), &[]).await;
    let ws: Vec<Workspace> = d.call(methods::WORKSPACE_LIST, json!({})).await;
    let mira: Teammate = d
        .call(methods::TEAM_HIRE, json!({"workspace": ws[0].id, "name": "Mira", "role": "CTO"}))
        .await;
    assert_eq!((mira.chat_mode.as_deref(), mira.write_dirs.len()), (None, 0));

    let docs = tempfile::tempdir().unwrap();
    let dir = docs.path().canonicalize().unwrap().display().to_string();
    let changed: Teammate = d
        .call(methods::TEAM_UPDATE, json!({"id": mira.id, "chat_mode": "auto", "write_dirs": [dir]}))
        .await;
    assert_eq!(changed.chat_mode.as_deref(), Some("auto"));
    assert_eq!(changed.write_dirs, vec![dir.clone()]);

    let err = d
        .try_call(methods::TEAM_UPDATE, json!({"id": mira.id, "write_dirs": ["notes"]}))
        .await
        .unwrap_err();
    assert!(err.contains("not a folder: notes"), "{err}");

    d.restart().await;
    let team: Vec<Teammate> = d.call(methods::TEAM_LIST, json!({})).await;
    assert_eq!((team[0].chat_mode.as_deref(), &team[0].write_dirs), (Some("auto"), &vec![dir]));
}

/// Waits until `app` is told the team changed.
async fn hears_team_changed(app: &mut moonlet_core::client::Client) {
    let deadline = Instant::now() + Duration::from_secs(5);
    loop {
        let frame = tokio::time::timeout_at(deadline.into(), app.next_frame())
            .await
            .expect("no team.changed")
            .unwrap()
            .unwrap();
        if matches!(&frame, Frame::Json(Message::Event { name, .. }) if name == "team.changed") {
            return;
        }
    }
}

/// The wiki of workspace `id` as `team.wiki` lists it once the team check
/// has indexed every page (5f), within 5 s.
async fn indexed_wiki(d: &Daemon, id: &str) -> serde_json::Value {
    let started = Instant::now();
    loop {
        let list: serde_json::Value = d.call(methods::TEAM_WIKI, json!({"workspace": id})).await;
        let pending = list["pages"].as_array().is_some_and(|p| p.iter().any(|p| p["pending"] == json!(true)));
        if !pending || started.elapsed() > Duration::from_secs(5) {
            return list;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
}

/// X142 5f: `team.wiki` answers from the index the team check keeps: a
/// new page is listed pending, by its file name with no History day, until
/// a check reads it; a change is read at a later check.
#[tokio::test]
async fn team_wiki_lists_from_the_index_the_team_check_keeps() {
    let d = Daemon::start(tempfile::tempdir().unwrap(), &[("MOONLET_TEST_TEAM_WATCH_MS", "100")]).await;
    let ws: Vec<Workspace> = d.call(methods::WORKSPACE_LIST, json!({})).await;
    let id = ws[0].id.clone();
    let page = d.home.path().join("team/.shared").join(&id).join("wiki/team/release.md");
    std::fs::create_dir_all(page.parent().unwrap()).unwrap();
    std::fs::write(&page, "# Release process\n\n## History\n\n- 2026-08-02: two approvals.\n").unwrap();
    let row = |list: &serde_json::Value| list["pages"].as_array().unwrap().iter().find(|p| p["path"] == "team/release.md").cloned();
    let list = indexed_wiki(&d, &id).await;
    assert_eq!(row(&list).map(|p| (p["title"].clone(), p["history"].clone(), p.get("pending").cloned())), Some((json!("Release process"), json!("2026-08-02"), None)));
    // A change is read at a later check.
    std::fs::write(&page, "# Release process\n\n## History\n\n- 2026-08-02: two approvals.\n- 2026-11-20: weekly.\n").unwrap();
    let started = Instant::now();
    let mut seen = json!(null);
    while started.elapsed() < Duration::from_secs(5) {
        seen = row(&d.call::<serde_json::Value>(methods::TEAM_WIKI, json!({"workspace": id})).await).unwrap()["history"].clone();
        if seen == json!("2026-11-20") {
            break;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    assert_eq!(seen, json!("2026-11-20"));
}

/// X142 phase 3: the app lists, reads and searches a workspace's wiki by
/// its exact id; a path that is no page and an unknown workspace are
/// refused with no path in the error, and a local caller that is not the
/// app (a teammate's `moonlet`, the CLI) reads no wiki.
#[tokio::test]
async fn the_app_lists_reads_and_searches_a_workspaces_wiki() {
    use serde_json::Value;
    // The team check, which indexes the wiki (5f), every 100 ms.
    let d = Daemon::start(tempfile::tempdir().unwrap(), &[("MOONLET_TEST_TEAM_WATCH_MS", "100")]).await;
    let ws: Vec<Workspace> = d.call(methods::WORKSPACE_LIST, json!({})).await;
    let id = ws[0].id.clone();
    let none: Value = d.call(methods::TEAM_WIKI, json!({"workspace": id})).await;
    assert_eq!(none, json!({"available": true, "pages": [], "more": false, "team_files": false, "team_sync": false, "team_sync_available": false}));

    let w = d.home.path().join("team/.shared").join(&id).join("wiki");
    std::fs::create_dir_all(w.join("team")).unwrap();
    std::fs::create_dir_all(w.join("projects")).unwrap();
    std::fs::write(w.join("index.md"), "# Team wiki\n- [Naming](team/naming.md)\n").unwrap();
    std::fs::write(w.join("team/naming.md"), "# Naming\nUse kebab-case for slugs.\n").unwrap();
    let list = indexed_wiki(&d, &id).await;
    let rows: Vec<(&str, &str, &str)> = list["pages"].as_array().unwrap().iter().map(|p| (p["path"].as_str().unwrap(), p["group"].as_str().unwrap(), p["title"].as_str().unwrap())).collect();
    assert_eq!((list["available"].clone(), rows), (json!(true), vec![("index.md", "index", "Team wiki"), ("team/naming.md", "team", "Naming")]));
    let page: Value = d.call(methods::TEAM_WIKI_READ, json!({"workspace": id, "path": "team/naming.md"})).await;
    assert_eq!((page["text"].clone(), page["cut"].clone()), (json!("# Naming\nUse kebab-case for slugs.\n"), json!(false)));
    let hits: Value = d.call(methods::TEAM_WIKI_SEARCH, json!({"workspace": id, "query": "KEBAB"})).await;
    assert_eq!(hits, json!({"hits": [{"path": "team/naming.md", "line": 2, "text": "Use kebab-case for slugs."}], "more": false}));

    let home = d.home.path().display().to_string();
    for path in ["../TEAM.md", "/etc/hosts", "notes.txt", "projects/storefront/x.md"] {
        let err = d.try_call(methods::TEAM_WIKI_READ, json!({"workspace": id, "path": path})).await.unwrap_err();
        assert!(err.contains("not a page of the team's wiki") && !err.contains(&home), "{path}: {err}");
    }
    for (method, params) in [(methods::TEAM_WIKI, json!({"workspace": "nope"})), (methods::TEAM_WIKI_READ, json!({"workspace": "nope", "path": "index.md"})), (methods::TEAM_WIKI_SEARCH, json!({"workspace": "nope", "query": "x"}))] {
        let err = d.try_call(method, params).await.unwrap_err();
        assert!(err.contains("no such workspace"), "{method}: {err}");
    }
    let mut cli = moonlet_core::client::Client::connect(&d.socket, "moonlet-cli").await.unwrap();
    for (method, params) in [(methods::TEAM_WIKI, json!({"workspace": id})), (methods::TEAM_WIKI_READ, json!({"workspace": id, "path": "index.md"})), (methods::TEAM_WIKI_SEARCH, json!({"workspace": id, "query": "naming"}))] {
        let err = cli.request::<_, Value>(method, params).await.unwrap_err();
        assert!(err.to_string().contains("only the moonlet app does that"), "{method}: {err}");
    }
}

/// X133: the Memory tab's RPCs: the user reads and edits a teammate's
/// notes and the team's file, which outlive a restart; a path outside the
/// memory folder and a caller that is not the app are refused.
#[tokio::test]
async fn a_teammates_memory_is_read_edited_and_kept() {
    use serde_json::Value;
    // One at night there, whatever the hour here: no night is due while this runs.
    let mut d = Daemon::start(tempfile::tempdir().unwrap(), &[("TZ", &tz_at(3600).0)]).await;
    let ws: Vec<Workspace> = d.call(methods::WORKSPACE_LIST, json!({})).await;
    let mira: Teammate = d.call(methods::TEAM_HIRE, json!({"workspace": ws[0].id, "name": "Mira", "role": "CTO"})).await;
    let quinn: Teammate = d.call(methods::TEAM_HIRE, json!({"workspace": ws[0].id, "name": "Quinn", "role": "QA"})).await;

    let empty: Value = d.call(methods::TEAM_MEMORY, json!({"id": mira.id})).await;
    assert_eq!(empty, json!({"files": [{"path": "MEMORY.md", "chars": 0, "limit": 2500}, {"path": "TEAM.md", "chars": 0, "limit": 2500}], "logs": [], "notes": [], "nights": []}));
    let saved: Value = d.call(methods::TEAM_MEMORY_WRITE, json!({"id": mira.id, "path": "MEMORY.md", "text": "Deploys go out on Tuesdays.\n"})).await;
    assert_eq!(saved["files"][0], json!({"path": "MEMORY.md", "chars": 28, "limit": 2500}));
    let _: Value = d.call(methods::TEAM_MEMORY_WRITE, json!({"id": mira.id, "path": "TEAM.md", "text": "- Ship small PRs (from you)\n"})).await;
    let theirs: Value = d.call(methods::TEAM_MEMORY_READ, json!({"id": quinn.id, "path": "TEAM.md"})).await;
    assert_eq!(theirs, json!({"text": "- Ship small PRs (from you)\n"}));
    let hits: Value = d.call(methods::TEAM_MEMORY_SEARCH, json!({"id": mira.id, "query": "tuesdays"})).await;
    assert_eq!(hits, json!([{"path": "MEMORY.md", "line": 1, "text": "Deploys go out on Tuesdays."}]));

    let err = d.try_call(methods::TEAM_MEMORY_READ, json!({"id": mira.id, "path": "../../team.json"})).await.unwrap_err();
    assert!(err.contains("../../team.json is no memory file"), "{err}");
    let err = d.try_call(methods::TEAM_MEMORY_WRITE, json!({"id": mira.id, "path": "MEMORY.md", "text": "x".repeat(2501)})).await.unwrap_err();
    assert!(err.contains("2501 characters; 2500 at most"), "{err}");
    // A teammate's own `moonlet`, or any other local process, reads no memory this way.
    let mut cli = moonlet_core::client::Client::connect(&d.socket, "moonlet-cli").await.unwrap();
    let err = cli.request::<_, Value>(methods::TEAM_MEMORY_READ, json!({"id": quinn.id, "path": "MEMORY.md"})).await.unwrap_err();
    assert!(err.to_string().contains("only the moonlet app does that"), "{err}");

    d.restart().await;
    let kept: Value = d.call(methods::TEAM_MEMORY_READ, json!({"id": mira.id, "path": "MEMORY.md"})).await;
    assert_eq!(kept, json!({"text": "Deploys go out on Tuesdays.\n"}));
}

/// X133: a `MEMORY.md` the daemon cannot read as text stays as it is when the
/// Memory tab opens, and reading it is an error, not an empty text.
#[tokio::test]
async fn a_memory_file_that_cannot_be_read_is_left_as_it_is() {
    use serde_json::Value;
    let mut d = Daemon::start(tempfile::tempdir().unwrap(), &[]).await;
    let ws: Vec<Workspace> = d.call(methods::WORKSPACE_LIST, json!({})).await;
    let mira: Teammate = d.call(methods::TEAM_HIRE, json!({"workspace": ws[0].id, "name": "Mira", "role": "CTO"})).await;
    let _: Value = d.call(methods::TEAM_MEMORY, json!({"id": mira.id})).await;

    let file = d.home.path().join("team").join(&mira.id).join("memory/MEMORY.md");
    let bytes = b"GOOD-LINE\n\xff\xfe\x00\x01binary\x80\n".to_vec();
    std::fs::write(&file, &bytes).unwrap();

    let _: Value = d.call(methods::TEAM_MEMORY, json!({"id": mira.id})).await;
    assert_eq!(std::fs::read(&file).unwrap(), bytes);
    let err = d.try_call(methods::TEAM_MEMORY_READ, json!({"id": mira.id, "path": "MEMORY.md"})).await.unwrap_err();
    assert!(err.contains("MEMORY.md"), "{err}");
}

/// A daemon with teammate Mira, whose memory folder is made.
async fn with_mira() -> (Daemon, Teammate) {
    let d = Daemon::start(tempfile::tempdir().unwrap(), &[]).await;
    let ws: Vec<Workspace> = d.call(methods::WORKSPACE_LIST, json!({})).await;
    let mira: Teammate = d.call(methods::TEAM_HIRE, json!({"workspace": ws[0].id, "name": "Mira", "role": "CTO"})).await;
    let _: serde_json::Value = d.call(methods::TEAM_MEMORY, json!({"id": mira.id})).await;
    (d, mira)
}

/// X133: a save sent with the text its editor started from is kept while the
/// file still holds that text.
#[tokio::test]
async fn a_save_over_the_text_it_was_read_from_is_kept() {
    use serde_json::Value;
    let (d, mira) = with_mira().await;
    let _: Value = d.call(methods::TEAM_MEMORY_WRITE, json!({"id": mira.id, "path": "MEMORY.md", "text": "First.\n"})).await;
    let _: Value = d.call(methods::TEAM_MEMORY_WRITE, json!({"id": mira.id, "path": "MEMORY.md", "text": "Second.\n", "base": "First.\n"})).await;
    let read: Value = d.call(methods::TEAM_MEMORY_READ, json!({"id": mira.id, "path": "MEMORY.md"})).await;
    assert_eq!(read, json!({"text": "Second.\n"}));
}

/// X133: a save whose file changed since its editor read it writes nothing
/// and is refused as "stale"; the file's bytes stay as they are.
#[tokio::test]
async fn a_save_over_a_file_changed_since_it_was_read_is_refused_as_stale() {
    use serde_json::Value;
    let (d, mira) = with_mira().await;
    let file = d.home.path().join("team").join(&mira.id).join("memory/MEMORY.md");
    std::fs::write(&file, "Mira wrote this meanwhile.\n").unwrap();
    let err = d.try_call(methods::TEAM_MEMORY_WRITE, json!({"id": mira.id, "path": "MEMORY.md", "text": "Mine.\n", "base": ""})).await.unwrap_err();
    assert_eq!(err, "stale: MEMORY.md changed since it was read");
    assert_eq!(std::fs::read(&file).unwrap(), b"Mira wrote this meanwhile.\n");
    let read: Value = d.call(methods::TEAM_MEMORY_READ, json!({"id": mira.id, "path": "MEMORY.md"})).await;
    assert_eq!(read, json!({"text": "Mira wrote this meanwhile.\n"}));
}

/// X133: an app that sends no `base` (an older one) saves as before, over
/// whatever the file holds.
#[tokio::test]
async fn a_save_without_a_base_replaces_the_file_as_before() {
    use serde_json::Value;
    let (d, mira) = with_mira().await;
    let file = d.home.path().join("team").join(&mira.id).join("memory/MEMORY.md");
    std::fs::write(&file, "Mira wrote this meanwhile.\n").unwrap();
    let _: Value = d.call(methods::TEAM_MEMORY_WRITE, json!({"id": mira.id, "path": "MEMORY.md", "text": "Mine.\n"})).await;
    assert_eq!(std::fs::read_to_string(&file).unwrap(), "Mine.\n");
}

/// X133: a file that is not there counts as empty.
#[tokio::test]
async fn a_missing_memory_file_counts_as_empty_for_a_save() {
    use serde_json::Value;
    let (d, mira) = with_mira().await;
    let file = d.home.path().join("team").join(&mira.id).join("memory/MEMORY.md");
    std::fs::remove_file(&file).unwrap();
    let err = d.try_call(methods::TEAM_MEMORY_WRITE, json!({"id": mira.id, "path": "MEMORY.md", "text": "Mine.\n", "base": "Gone.\n"})).await.unwrap_err();
    assert_eq!(err, "stale: MEMORY.md changed since it was read");
    assert!(!file.exists());
    let _: Value = d.call(methods::TEAM_MEMORY_WRITE, json!({"id": mira.id, "path": "MEMORY.md", "text": "Mine.\n", "base": ""})).await;
    assert_eq!(std::fs::read_to_string(&file).unwrap(), "Mine.\n");
}

/// X133: a save of `TEAM.md` is compared with the team's file as it is now,
/// the file `team.memory_read` answers, not with a teammate's copy, which the
/// check leaves as it is; after a refusal a new read shows the text that was
/// compared.
#[tokio::test]
async fn a_team_file_save_is_compared_with_the_teams_file_as_it_is_now() {
    use serde_json::Value;
    let (d, mira) = with_mira().await;
    let copy = d.home.path().join("team").join(&mira.id).join("memory/TEAM.md");
    let team = d.home.path().join("team/.shared").join(&mira.workspace).join("TEAM.md");
    let read: Value = d.call(methods::TEAM_MEMORY_READ, json!({"id": mira.id, "path": "TEAM.md"})).await;
    assert_eq!(read, json!({"text": ""}));
    std::fs::write(&team, "- Changed by hand\n").unwrap();
    // The editor read "", and Mira's copy still says so.
    let err = d.try_call(methods::TEAM_MEMORY_WRITE, json!({"id": mira.id, "path": "TEAM.md", "text": "- Mine\n", "base": ""})).await.unwrap_err();
    assert_eq!(err, "stale: TEAM.md changed since it was read");
    assert_eq!(std::fs::read(&team).unwrap(), b"- Changed by hand\n");
    assert_eq!(std::fs::read_to_string(&copy).unwrap(), "");
    let read: Value = d.call(methods::TEAM_MEMORY_READ, json!({"id": mira.id, "path": "TEAM.md"})).await;
    assert_eq!(read, json!({"text": "- Changed by hand\n"}));
    let _: Value = d.call(methods::TEAM_MEMORY_WRITE, json!({"id": mira.id, "path": "TEAM.md", "text": "- Mine\n", "base": "- Changed by hand\n"})).await;
    assert_eq!(std::fs::read_to_string(&team).unwrap(), "- Mine\n");
}

/// X133: `TEAM.md` is read from the team's file itself, so an open editor
/// sees a change of it (the night, another device, another teammate's
/// save); the teammate's copy is left as it is.
#[tokio::test]
async fn the_team_file_is_read_from_the_teams_file_not_the_teammates_copy() {
    use serde_json::Value;
    let (d, mira) = with_mira().await;
    let copy = d.home.path().join("team").join(&mira.id).join("memory/TEAM.md");
    let team = d.home.path().join("team/.shared").join(&mira.workspace).join("TEAM.md");
    std::fs::write(&team, "- Changed on another device\n").unwrap();
    let read: Value = d.call(methods::TEAM_MEMORY_READ, json!({"id": mira.id, "path": "TEAM.md"})).await;
    assert_eq!(read, json!({"text": "- Changed on another device\n"}));
    assert_eq!(std::fs::read_to_string(&copy).unwrap(), "");
}

/// X133: a team's `TEAM.md` that cannot be read as text is a read error,
/// whatever the teammate's copy holds.
#[tokio::test]
async fn a_team_file_that_cannot_be_read_is_a_read_error() {
    let (d, mira) = with_mira().await;
    let team = d.home.path().join("team/.shared").join(&mira.workspace).join("TEAM.md");
    std::fs::write(&team, b"GOOD-LINE\n\xff\xfe\x00\x01binary\x80\n").unwrap();
    let err = d.try_call(methods::TEAM_MEMORY_READ, json!({"id": mira.id, "path": "TEAM.md"})).await.unwrap_err();
    assert!(err.contains("TEAM.md cannot be read as text"), "{err}");
}

/// A daemon whose chats run [`CALLER`], and its workspace.
async fn with_callers() -> (Daemon, String) {
    let home = tempfile::tempdir().unwrap();
    let env = stand_in(home.path(), CALLER);
    let env: Vec<(&str, &str)> = env.iter().map(|(k, v)| (k.as_str(), v.as_str())).collect();
    let d = Daemon::start(home, &env).await;
    let ws: Vec<Workspace> = d.call(methods::WORKSPACE_LIST, json!({})).await;
    (d, ws[0].id.clone())
}

/// Mira, hired into `workspace`, and the agent of her chat.
async fn mira_at_work(d: &Daemon, workspace: &str) -> (Teammate, Agent) {
    let mira: Teammate = d.call(methods::TEAM_HIRE, json!({"workspace": workspace, "name": "Mira", "role": "CTO"})).await;
    let chat: serde_json::Value = d.call(methods::TEAM_CHAT, json!({"id": mira.id})).await;
    let agent = Agent::of(d.home.path(), chat["chat"].as_u64().unwrap()).await;
    (mira, agent)
}

async fn jaunt(d: &Daemon) -> Project {
    project(d, "jaunt").await
}

/// A project with one commit.
async fn project(d: &Daemon, name: &str) -> Project {
    let dir = d.home.path().join(name);
    std::fs::create_dir_all(&dir).unwrap();
    for args in [vec!["init", "-q", "-b", "main"], vec!["-c", "user.name=t", "-c", "user.email=t@t", "commit", "-q", "--allow-empty", "-m", "init"]] {
        assert!(std::process::Command::new("git").args(&args).current_dir(&dir).status().unwrap().success());
    }
    d.call(methods::PROJECT_ADD, json!({"path": dir})).await
}

/// The agent, and a process it starts, list `workspace`'s artifacts.
async fn both_list(agent: &Agent, workspace: &str) -> [Result<serde_json::Value, String>; 2] {
    let p = json!({"workspace": workspace});
    [agent.calls(methods::ARTIFACT_LIST, p.clone()).await, agent.child_calls(methods::ARTIFACT_LIST, p).await]
}

fn being_ended() -> [Result<serde_json::Value, String>; 2] {
    ["this agent is being ended", "this agent is being ended"].map(|e| Err(e.to_string()))
}

/// X127: once its teammate is let go, an agent that has not ended yet is
/// refused, itself and what it started, also as the last of the team. Other
/// agents and the user's own terminal go on.
#[tokio::test]
async fn an_agent_being_ended_is_refused_after_its_teammate_is_let_go() {
    let (d, ws) = with_callers().await;
    let (mira, agent) = mira_at_work(&d, &ws).await;
    let other: TerminalInfo = d.call(methods::TERMINAL_CREATE, json!({"cwd": d.home.path(), "kind": "agent", "agent": "claude", "chat": true})).await;
    let other = Agent::of(d.home.path(), other.id.into()).await;
    assert_eq!(both_list(&agent, &ws).await, [Ok(json!([])), Ok(json!([]))]);

    let _: serde_json::Value = d.call(methods::TEAM_LET_GO, json!({"id": mira.id})).await;
    assert_eq!(both_list(&agent, &ws).await, being_ended());
    assert!(agent.lives(), "it was asked too late");
    assert_eq!(both_list(&other, &ws).await, [Ok(json!([])), Ok(json!([]))]);
    let mut terminal = moonlet_core::client::Client::connect(&d.socket, "moonlet-cli").await.unwrap();
    let listed: serde_json::Value = terminal.request(methods::ARTIFACT_LIST, json!({"workspace": ws})).await.unwrap();
    assert_eq!(listed, json!([]));
    within(Duration::from_secs(10), "the agent ended", || async { !agent.lives() }).await;
}

/// X127: the same once its workspace is deleted.
#[tokio::test]
async fn an_agent_being_ended_is_refused_after_its_workspace_is_deleted() {
    let (d, ws) = with_callers().await;
    let studio: Workspace = d.call(methods::WORKSPACE_CREATE, json!({"name": "Studio", "color": "blue"})).await;
    let (_mira, agent) = mira_at_work(&d, &studio.id).await;
    assert_eq!(both_list(&agent, &studio.id).await, [Ok(json!([])), Ok(json!([]))]);

    let _: bool = d.call(methods::WORKSPACE_DELETE, json!({"id": studio.id})).await;
    assert_eq!(both_list(&agent, &ws).await, being_ended());
    assert!(agent.lives(), "it was asked too late");
}

/// Bob, #board-search, and the agent of his chat there.
async fn bob_in_a_channel(d: &Daemon, ws: &str) -> (Teammate, Channel, Agent) {
    let jaunt = jaunt(d).await;
    let bob: Teammate = d.call(methods::TEAM_HIRE, json!({"workspace": ws, "name": "Bob", "role": "Engineer"})).await;
    let c: Channel = d.call(methods::CHANNEL_CREATE, json!({"workspace": ws, "name": "Board search", "projects": [jaunt.id], "teammates": [bob.id]})).await;
    let _: serde_json::Value = d.call(methods::CHANNEL_POST, json!({"id": c.id, "text": "@Bob build it"})).await;
    let chats: Vec<TerminalInfo> = d.call(methods::TERMINAL_LIST, json!({})).await;
    let chat = chats.iter().find(|t| t.title == "Bob · #board-search").expect("Bob's chat in the channel");
    let agent = Agent::of(d.home.path(), chat.id.into()).await;
    (bob, c, agent)
}

/// X145: the same for a channel's chat once the channel is closed.
#[tokio::test]
async fn an_agent_being_ended_is_refused_after_its_channel_is_closed() {
    let (d, ws) = with_callers().await;
    let (_bob, c, agent) = bob_in_a_channel(&d, &ws).await;
    assert_eq!(both_list(&agent, &ws).await, [Ok(json!([])), Ok(json!([]))]);

    let _: serde_json::Value = d.call(methods::CHANNEL_CLOSE, json!({"id": c.id, "summary": "Built."})).await;
    assert_eq!(both_list(&agent, &ws).await, being_ended());
    assert!(agent.lives(), "it was asked too late");
}

/// X127, X145: once its teammate is let go, a channel chat posts nothing
/// more, while its agent still runs: it is no teammate's chat any more,
/// whatever secret it shows.
#[tokio::test]
async fn a_channel_chat_is_refused_once_its_teammate_is_let_go() {
    let (d, ws) = with_callers().await;
    let (bob, _c, agent) = bob_in_a_channel(&d, &ws).await;
    let say = json!({"terminal": agent.terminal, "token": agent.token, "channel": "board-search", "text": "Built."});
    agent.calls(methods::CHANNEL_TEAMMATE_POST, say.clone()).await.unwrap();
    let _: serde_json::Value = d.call(methods::TEAM_LET_GO, json!({"id": bob.id})).await;
    assert_eq!(agent.calls(methods::CHANNEL_TEAMMATE_POST, say).await, Err("only a teammate's chat does this".to_string()));
    assert!(agent.lives(), "it was asked too late");
}

/// X127: a daemon that starts again while the agent still runs goes on
/// ending it, refuses it too, and never starts its chat again.
#[tokio::test]
async fn an_agent_being_ended_is_refused_by_a_daemon_that_started_again() {
    let (mut d, ws) = with_callers().await;
    let (mira, agent) = mira_at_work(&d, &ws).await;
    // Noted every few seconds, for the daemon after a crash.
    let noted = d.socket.with_file_name("d.leftovers.json");
    within(Duration::from_secs(10), "the running agent noted", || async {
        let noted: serde_json::Value = std::fs::read(&noted).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default();
        noted["processes"].as_array().is_some_and(|all| all.iter().any(|p| p["pid"] == json!(agent.pid)))
    })
    .await;

    let _: serde_json::Value = d.call(methods::TEAM_LET_GO, json!({"id": mira.id})).await;
    d.restart().await;
    assert_eq!(both_list(&agent, &ws).await, being_ended());
    assert!(agent.lives(), "it was asked too late");
    within(Duration::from_secs(10), "the agent ended", || async { !agent.lives() }).await;
    let left: Vec<TerminalInfo> = d.call(methods::TERMINAL_LIST, json!({})).await;
    assert_eq!(left.into_iter().map(|t| t.title).collect::<Vec<_>>(), Vec::<String>::new());
    assert_eq!(Agent::started(d.home.path()).len(), 1);
}

/// X127: the same through a live upgrade.
#[tokio::test]
async fn an_agent_being_ended_is_refused_while_its_daemon_is_upgraded() {
    let (d, ws) = with_callers().await;
    let (mira, agent) = mira_at_work(&d, &ws).await;
    let _: serde_json::Value = d.call(methods::TEAM_LET_GO, json!({"id": mira.id})).await;
    let _: bool = d.call(methods::DAEMON_UPGRADE, json!({"binary": env!("CARGO_BIN_EXE_moonletd")})).await;
    assert_eq!(both_list(&agent, &ws).await, being_ended());
    assert!(agent.lives(), "it was asked too late");

    let old = d.child.id();
    within(Duration::from_secs(20), "the new daemon serving", || async {
        let Ok(mut app) = moonlet_core::client::Client::connect_app(&d.socket, d.home.path()).await else { return false };
        app.request::<_, serde_json::Value>(methods::DAEMON_INFO, ()).await.is_ok_and(|i| i["pid"] != json!(old))
    })
    .await;
    assert!(!agent.lives(), "the agent outlived the upgrade");
    let left: Vec<TerminalInfo> = d.call(methods::TERMINAL_LIST, json!({})).await;
    assert_eq!(left.into_iter().map(|t| t.title).collect::<Vec<_>>(), Vec::<String>::new());
    assert_eq!(Agent::started(d.home.path()).len(), 1);
}

/// X127: chat records are checked at start. The daemon stopped between the
/// end of Mira's chat and the end of its record: a terminal the user opens
/// next has the chat's id, and is not hers.
#[tokio::test]
async fn a_terminal_opened_after_a_restart_is_never_taken_for_a_teammates_chat() {
    let (mut d, ws) = with_callers().await;
    let (_mira, agent) = mira_at_work(&d, &ws).await;
    d.stop();
    std::fs::remove_file(d.home.path().join(format!("chats/{}.json", agent.terminal))).unwrap();
    d.restart().await;
    let opened: TerminalInfo = d.call(methods::TERMINAL_CREATE, json!({"cwd": d.home.path()})).await;
    assert_eq!(u64::from(opened.id), agent.terminal);
    let team: Vec<Teammate> = d.call(methods::TEAM_LIST, json!({})).await;
    assert_eq!(team[0].chat, None);
}

/// X127, X145: a channel chat keeps its record over a restart and a live
/// upgrade: the next post naming its teammate goes to it.
#[tokio::test]
async fn a_channel_chat_goes_on_after_a_restart_and_after_an_upgrade() {
    let (mut d, ws) = with_callers().await;
    let (_bob, c, agent) = bob_in_a_channel(&d, &ws).await;
    let ids = async |d: &Daemon| d.call::<Vec<TerminalInfo>>(methods::TERMINAL_LIST, json!({})).await.into_iter().map(|t| u64::from(t.id)).collect::<Vec<_>>();
    d.restart().await;
    let _: serde_json::Value = d.call(methods::CHANNEL_POST, json!({"id": c.id, "text": "@Bob go on"})).await;
    assert_eq!(ids(&d).await, [agent.terminal]);

    let old: serde_json::Value = d.call(methods::DAEMON_INFO, json!({})).await;
    let _: bool = d.call(methods::DAEMON_UPGRADE, json!({"binary": env!("CARGO_BIN_EXE_moonletd")})).await;
    within(Duration::from_secs(20), "the new daemon serving", || async {
        let Ok(mut app) = moonlet_core::client::Client::connect_app(&d.socket, d.home.path()).await else { return false };
        app.request::<_, serde_json::Value>(methods::DAEMON_INFO, ()).await.is_ok_and(|i| i["pid"] != old["pid"])
    })
    .await;
    let _: serde_json::Value = d.call(methods::CHANNEL_POST, json!({"id": c.id, "text": "@Bob and ship it"})).await;
    assert_eq!(ids(&d).await, [agent.terminal]);
}

/// The agent chat `terminal` runs after a restart, for the user's next
/// message to it. `before` ran it until then.
async fn next_agent(d: &Daemon, before: &Agent) -> Agent {
    let _: serde_json::Value = d.call(methods::CHAT_SEND, json!({"id": before.terminal, "text": "go on"})).await;
    within_value(Duration::from_secs(15), "the restored chat's agent started", || async {
        Agent::started(d.home.path()).into_iter().find(|a| a.terminal == before.terminal && a.pid != before.pid)
    })
    .await
}

/// `agent`, whose chat's teammate is not known, and what it starts are
/// refused, while the user's own agent, terminal and app go on.
async fn only_it_is_refused(d: &Daemon, agent: &Agent, project: &Project) {
    let refused = Err("this chat's teammate is not known here".to_string());
    let new = |name: &str| json!({"project_id": project.id, "name": name});
    assert_eq!(agent.calls(methods::SESSION_CREATE, new("Search")).await, refused);
    assert_eq!(agent.calls(methods::PROJECT_LIST, json!({})).await, refused);
    assert_eq!(agent.calls(methods::SESSION_LIST, json!({})).await, refused);
    assert_eq!(agent.child_calls(methods::SESSION_LIST, json!({})).await, refused);
    let asked = json!({"terminal": agent.terminal, "token": agent.token});
    assert_eq!(agent.calls(methods::TEAM_ROSTER, asked.clone()).await, refused);
    assert_eq!(agent.calls(methods::TEAM_ROUTINES, asked.clone()).await, refused);

    let own: TerminalInfo = d.call(methods::TERMINAL_CREATE, json!({"cwd": d.home.path(), "kind": "agent", "agent": "claude", "chat": true})).await;
    let own = Agent::of(d.home.path(), own.id.into()).await;
    assert_eq!(own.calls(methods::SESSION_LIST, json!({})).await, Ok(json!([])));
    let mut terminal = moonlet_core::client::Client::connect(&d.socket, "moonlet-cli").await.unwrap();
    let made: serde_json::Value = terminal.request(methods::SESSION_CREATE, new("Filters")).await.unwrap();
    assert_eq!(made["name"], json!("Filters"));
    // Named by a process no terminal started, the chat shows no team (X148).
    let named = terminal.request::<_, serde_json::Value>(methods::TEAM_ROSTER, asked).await.unwrap_err().to_string();
    assert!(named.contains("only a teammate's chat lists its team"), "{named}");
    // The hook that links a PR gets its usual answer: the chat has no session.
    let pr = json!({"session": made["id"], "terminal": agent.terminal, "command": "gh pr view", "stdout": ""});
    assert_eq!(agent.child_calls(methods::SESSION_PR_CREATED, pr).await, Err("an agent's PRs are linked to its own session only".to_string()));
    let projects: Vec<Project> = d.call(methods::PROJECT_LIST, json!({})).await;
    assert_eq!(projects.into_iter().map(|p| p.id).collect::<Vec<_>>(), [project.id.clone()]);
    let chats: Vec<TerminalInfo> = d.call(methods::TERMINAL_LIST, json!({})).await;
    assert!(chats.iter().any(|t| u64::from(t.id) == agent.terminal), "the app does not list the chat");
}

/// X127: a chat whose teammate is not known is refused, here as the team's
/// file cannot be read.
#[tokio::test]
async fn a_chat_is_refused_while_the_team_cannot_be_read() {
    let (mut d, ws) = with_callers().await;
    let jaunt = jaunt(&d).await;
    let (_mira, agent) = mira_at_work(&d, &ws).await;
    d.stop();
    std::fs::write(d.home.path().join("team.json"), "{").unwrap();
    d.restart().await;
    let agent = next_agent(&d, &agent).await;
    only_it_is_refused(&d, &agent, &jaunt).await;
}

/// X127: the same when the daemon stopped between the let go of the last
/// teammate and the end of its chat.
#[tokio::test]
async fn a_chat_is_refused_whose_teammate_was_the_last_and_is_let_go() {
    let (mut d, ws) = with_callers().await;
    let jaunt = jaunt(&d).await;
    let (mira, agent) = mira_at_work(&d, &ws).await;
    let chat = d.home.path().join(format!("chats/{}.json", agent.terminal));
    let saved = std::fs::read(&chat).unwrap();
    let _: serde_json::Value = d.call(methods::TEAM_LET_GO, json!({"id": mira.id})).await;
    d.stop();
    std::fs::write(&chat, saved).unwrap();
    d.restart().await;
    let agent = next_agent(&d, &agent).await;
    only_it_is_refused(&d, &agent, &jaunt).await;
}

/// X127: after an ordinary restart a teammate's chat still answers as that
/// teammate: it sees the project it may work in, and not the other.
#[tokio::test]
async fn a_teammates_chat_answers_as_that_teammate_after_a_restart() {
    let (mut d, ws) = with_callers().await;
    let (jaunt, _site) = (jaunt(&d).await, project(&d, "site").await);
    let (mira, agent) = mira_at_work(&d, &ws).await;
    let _: Teammate = d.call(methods::TEAM_UPDATE, json!({"id": mira.id, "project_ids": [jaunt.id], "all_projects": false})).await;
    d.restart().await;
    let agent = next_agent(&d, &agent).await;
    let seen = agent.calls(methods::PROJECT_LIST, json!({})).await.unwrap();
    assert_eq!(seen.as_array().unwrap().iter().map(|p| p["name"].clone()).collect::<Vec<_>>(), [json!("jaunt")]);
    assert_eq!(agent.calls(methods::SESSION_LIST, json!({})).await, Ok(json!([])));
}

/// X127: an agent being ended starts no session and lists none, with a
/// teammate left on the team and with none.
#[tokio::test]
async fn an_agent_being_ended_starts_and_lists_no_session() {
    let (d, ws) = with_callers().await;
    let jaunt = jaunt(&d).await;
    let noa: Teammate = d.call(methods::TEAM_HIRE, json!({"workspace": ws, "name": "Noa", "role": "QA"})).await;
    let (mira, agent) = mira_at_work(&d, &ws).await;
    let new = json!({"project_id": jaunt.id, "name": "Search"});

    let _: serde_json::Value = d.call(methods::TEAM_LET_GO, json!({"id": mira.id})).await;
    let refused = Err("this agent is being ended".to_string());
    assert_eq!(agent.calls(methods::SESSION_CREATE, new.clone()).await, refused);
    assert_eq!(agent.calls(methods::SESSION_LIST, json!({})).await, refused);
    assert!(agent.lives(), "it was asked too late");
    let _: serde_json::Value = d.call(methods::TEAM_LET_GO, json!({"id": noa.id})).await;
    assert_eq!(agent.calls(methods::SESSION_CREATE, new).await, refused);
    assert_eq!(agent.calls(methods::TERMINAL_LIST, json!({})).await, refused);
    assert!(agent.lives(), "it was asked too late");
    let made: Vec<serde_json::Value> = d.call(methods::SESSION_LIST, json!({})).await;
    assert_eq!(made, Vec::<serde_json::Value>::new());
}

/// X127, X148: an agent being ended reads neither the team nor its
/// routines, itself and what it started, also when it names the chat of a
/// teammate still on the team, and when its teammate was the last.
#[tokio::test]
async fn an_agent_being_ended_reads_neither_the_team_nor_its_routines() {
    let (d, ws) = with_callers().await;
    let noa: Teammate = d.call(methods::TEAM_HIRE, json!({"workspace": ws, "name": "Noa", "role": "QA"})).await;
    let noas: serde_json::Value = d.call(methods::TEAM_CHAT, json!({"id": noa.id})).await;
    let (mira, agent) = mira_at_work(&d, &ws).await;
    let team = json!({"terminal": noas["chat"]});
    let routines = json!({"terminal": agent.terminal, "token": agent.token});
    let seen = agent.calls(methods::TEAM_ROSTER, team.clone()).await.unwrap();
    assert_eq!(seen.as_array().unwrap().iter().map(|m| (m["name"].clone(), m["you"].clone())).collect::<Vec<_>>(), [(json!("Noa"), json!(false)), (json!("Mira"), json!(true))]);
    assert_eq!(agent.calls(methods::TEAM_ROUTINES, routines.clone()).await, Ok(json!([{"teammate": "Mira", "routines": []}])));

    let refused = Err("this agent is being ended".to_string());
    for left in [&mira, &noa] {
        let _: serde_json::Value = d.call(methods::TEAM_LET_GO, json!({"id": left.id})).await;
        assert_eq!(agent.calls(methods::TEAM_ROSTER, team.clone()).await, refused);
        assert_eq!(agent.child_calls(methods::TEAM_ROSTER, team.clone()).await, refused);
        assert_eq!(agent.calls(methods::TEAM_ROUTINES, routines.clone()).await, refused);
        assert!(agent.lives(), "it was asked too late");
    }
}

/// X3, X140: the hooks of an agent that ends to start again by new settings
/// still say what it did.
#[tokio::test]
async fn the_hooks_of_an_agent_being_ended_are_still_heard() {
    let (d, _ws) = with_callers().await;
    let jaunt = jaunt(&d).await;
    let session: serde_json::Value = d.call(methods::SESSION_CREATE, json!({"project_id": jaunt.id, "name": "Search"})).await;
    let chat: TerminalInfo = d.call(methods::TERMINAL_CREATE, json!({"cwd": session["path"], "session_id": session["id"], "kind": "agent", "agent": "claude", "chat": true})).await;
    let agent = Agent::of(d.home.path(), chat.id.into()).await;
    let _: serde_json::Value = d.call(methods::CHAT_SETTINGS, json!({"id": chat.id, "model": "opus"})).await;
    let _: serde_json::Value = d.call(methods::CHAT_SEND, json!({"id": chat.id, "text": "go on"})).await;

    let list = json!({});
    assert_eq!(agent.calls(methods::SESSION_LIST, list).await, Err("this agent is being ended".to_string()));
    assert_eq!(agent.calls(methods::AGENT_REPORT, json!({"terminal": chat.id, "state": "working"})).await, Ok(json!(true)));
    let pr = json!({"session": session["id"], "terminal": chat.id, "command": "gh pr view", "stdout": ""});
    assert_eq!(agent.child_calls(methods::SESSION_PR_CREATED, pr).await, Ok(json!(true)));
    assert!(agent.lives(), "it was asked too late");
}

/// Mira, hired into `workspace` for `project` alone, and the agent of a
/// session her chat's agent started there.
async fn miras_session(d: &Daemon, workspace: &str, project: &Project) -> (Teammate, serde_json::Value, Agent) {
    let mira: Teammate = d.call(methods::TEAM_HIRE, json!({"workspace": workspace, "name": "Mira", "role": "CTO", "project_ids": [project.id], "all_projects": false})).await;
    let chat: serde_json::Value = d.call(methods::TEAM_CHAT, json!({"id": mira.id})).await;
    let chat = Agent::of(d.home.path(), chat["chat"].as_u64().unwrap()).await;
    let session = chat.calls(methods::SESSION_CREATE, json!({"project_id": project.id, "name": "Search", "agent": "claude"})).await.unwrap();
    assert_eq!(session["teammate"], json!(mira.id));
    let agent = Agent::of(d.home.path(), session["terminals"][0].as_u64().unwrap()).await;
    (mira, session, agent)
}

/// What the session's `agent` reaches: whether it may start a session in
/// `site`, and the names of the sessions it lists.
async fn reaches(agent: &Agent, site: &Project) -> (Result<serde_json::Value, String>, Vec<serde_json::Value>) {
    let made = agent.calls(methods::SESSION_CREATE, json!({"project_id": site.id, "name": "Elsewhere"})).await.map(|s| s["name"].clone());
    let sessions = agent.calls(methods::SESSION_LIST, json!({})).await.unwrap();
    (made, sessions.as_array().unwrap().iter().map(|s| s["name"].clone()).collect())
}

/// A session keeps its teammate's rules after the teammate is let go: its
/// agent, not being ended, reaches the teammate's projects alone, its
/// hook still links its PR, no agent takes it over, and once the user
/// does, it reaches every project.
#[tokio::test]
async fn a_sessions_agent_keeps_its_teammates_rules_after_the_teammate_is_let_go() {
    let (d, ws) = with_callers().await;
    let (jaunt, site) = (jaunt(&d).await, project(&d, "site").await);
    let noa: Teammate = d.call(methods::TEAM_HIRE, json!({"workspace": ws, "name": "Noa", "role": "QA"})).await;
    let noas: serde_json::Value = d.call(methods::TEAM_CHAT, json!({"id": noa.id})).await;
    let noas = Agent::of(d.home.path(), noas["chat"].as_u64().unwrap()).await;
    let (mira, session, agent) = miras_session(&d, &ws, &jaunt).await;
    let users: serde_json::Value = d.call(methods::SESSION_CREATE, json!({"project_id": site.id, "name": "Filters", "agent": "claude"})).await;
    let users = Agent::of(d.home.path(), users["terminals"][0].as_u64().unwrap()).await;
    let held = (Err("Mira may not work in site".to_string()), vec![json!("Search")]);
    assert_eq!(reaches(&agent, &site).await, held);

    let _: serde_json::Value = d.call(methods::TEAM_LET_GO, json!({"id": mira.id})).await;
    assert_eq!(reaches(&agent, &site).await, held);
    let made = agent.calls(methods::SESSION_CREATE, json!({"project_id": jaunt.id, "name": "Search tests"})).await.unwrap();
    assert_eq!((made["name"].clone(), made["teammate"].clone()), (json!("Search tests"), json!(mira.id)));
    let pr = json!({"session": session["id"], "terminal": agent.terminal, "command": "gh pr view", "stdout": ""});
    assert_eq!(agent.child_calls(methods::SESSION_PR_CREATED, pr).await, Ok(json!(true)));
    let take = json!({"id": session["id"]});
    for other in [&agent, &noas, &users] {
        assert_eq!(other.calls(methods::TEAM_TAKE_OVER, take.clone()).await, Err("only the moonlet app does that".to_string()));
    }
    assert!(agent.lives());

    let _: serde_json::Value = d.call(methods::TEAM_TAKE_OVER, take).await;
    let (made, sessions) = reaches(&agent, &site).await;
    assert_eq!((made, sessions.contains(&json!("Filters"))), (Ok(json!("Elsewhere")), true));
}

/// The same when the teammate let go was the last of the team.
#[tokio::test]
async fn a_sessions_agent_keeps_its_teammates_rules_after_the_last_teammate_is_let_go() {
    let (d, ws) = with_callers().await;
    let (jaunt, site) = (jaunt(&d).await, project(&d, "site").await);
    let (mira, _session, agent) = miras_session(&d, &ws, &jaunt).await;
    let _: serde_json::Value = d.call(methods::TEAM_LET_GO, json!({"id": mira.id})).await;
    let team: Vec<Teammate> = d.call(methods::TEAM_LIST, json!({})).await;
    assert!(team.is_empty());
    assert_eq!(reaches(&agent, &site).await, (Err("Mira may not work in site".to_string()), vec![json!("Search")]));
}

/// Once a teammate is let go, its rules kept for its sessions answer for
/// no chat and no secret: its chat restored with its old secret is
/// refused, while its session's agent keeps the rules.
#[tokio::test]
async fn a_restored_chat_with_the_old_secret_is_refused_while_its_sessions_keep_the_rules() {
    let (mut d, ws) = with_callers().await;
    let (jaunt, site) = (jaunt(&d).await, project(&d, "site").await);
    let mira: Teammate = d.call(methods::TEAM_HIRE, json!({"workspace": ws, "name": "Mira", "role": "CTO", "project_ids": [jaunt.id], "all_projects": false})).await;
    let chat: serde_json::Value = d.call(methods::TEAM_CHAT, json!({"id": mira.id})).await;
    let chat = Agent::of(d.home.path(), chat["chat"].as_u64().unwrap()).await;
    let session = chat.calls(methods::SESSION_CREATE, json!({"project_id": jaunt.id, "name": "Search", "agent": "claude"})).await.unwrap();
    let saved_chat = d.home.path().join(format!("chats/{}.json", chat.terminal));
    let saved = std::fs::read(&saved_chat).unwrap();
    let _: serde_json::Value = d.call(methods::TEAM_LET_GO, json!({"id": mira.id})).await;
    d.stop();
    std::fs::write(&saved_chat, saved).unwrap();
    d.restart().await;
    let chat = next_agent(&d, &chat).await;
    assert!(!chat.token.is_empty());
    let refused = Err("this chat's teammate is not known here".to_string());
    let asked = json!({"terminal": chat.terminal, "token": chat.token});
    assert_eq!(chat.calls(methods::TEAM_ROSTER, asked.clone()).await, refused);
    assert_eq!(chat.calls(methods::TEAM_ROUTINES, asked).await, refused);
    assert_eq!(chat.calls(methods::SESSION_CREATE, json!({"project_id": jaunt.id, "name": "More"})).await, refused);

    let opened: TerminalInfo = d.call(methods::TERMINAL_CREATE, json!({"cwd": session["path"], "session_id": session["id"], "kind": "agent", "agent": "claude", "chat": true})).await;
    let agent = Agent::of(d.home.path(), opened.id.into()).await;
    assert_eq!(reaches(&agent, &site).await, (Err("Mira may not work in site".to_string()), vec![json!("Search")]));
}

/// The names of the projects `agent` lists.
async fn listed_projects(agent: &Agent) -> Vec<serde_json::Value> {
    let seen = agent.calls(methods::PROJECT_LIST, json!({})).await.unwrap();
    seen.as_array().unwrap().iter().map(|p| p["name"].clone()).collect()
}

/// X127: a session a teammate started lists the projects the teammate may
/// work in, and hands work on to another of them; once the teammate is let
/// go, those its kept rules allow. The user's own session lists them all.
#[tokio::test]
async fn a_teammates_session_lists_only_the_projects_its_teammate_may_work_in() {
    let (d, ws) = with_callers().await;
    let (jaunt, site, _docs) = (jaunt(&d).await, project(&d, "site").await, project(&d, "docs").await);
    let noa: Teammate = d.call(methods::TEAM_HIRE, json!({"workspace": ws, "name": "Noa", "role": "QA", "project_ids": [jaunt.id, site.id], "all_projects": false})).await;
    let chat: serde_json::Value = d.call(methods::TEAM_CHAT, json!({"id": noa.id})).await;
    let chat = Agent::of(d.home.path(), chat["chat"].as_u64().unwrap()).await;
    let made = chat.calls(methods::SESSION_CREATE, json!({"project_id": jaunt.id, "name": "Search", "agent": "claude"})).await.unwrap();
    let noas = Agent::of(d.home.path(), made["terminals"][0].as_u64().unwrap()).await;
    assert_eq!(listed_projects(&noas).await, [json!("jaunt"), json!("site")]);
    let handed = noas.calls(methods::SESSION_CREATE, json!({"project_id": site.id, "name": "Site search"})).await.unwrap();
    assert_eq!((handed["name"].clone(), handed["teammate"].clone()), (json!("Site search"), json!(noa.id)));

    let (mira, _session, miras) = miras_session(&d, &ws, &jaunt).await;
    let _: serde_json::Value = d.call(methods::TEAM_LET_GO, json!({"id": mira.id})).await;
    assert_eq!(listed_projects(&miras).await, [json!("jaunt")]);

    let own: serde_json::Value = d.call(methods::SESSION_CREATE, json!({"project_id": jaunt.id, "name": "Mine", "agent": "claude"})).await;
    let own = Agent::of(d.home.path(), own["terminals"][0].as_u64().unwrap()).await;
    assert_eq!(listed_projects(&own).await, [json!("jaunt"), json!("site"), json!("docs")]);
}

/// Run by [`the_app_lists_every_project_from_a_teammates_session_terminal`]
/// inside a terminal: connects as the app (this test binary is the app the
/// daemon trusts in tests) and writes what `project.list` answers.
#[tokio::test]
#[ignore = "run inside a terminal by another test"]
async fn the_app_in_a_terminal_lists_projects() {
    let (Ok(sock), Ok(home), Ok(out)) = (std::env::var("HELPER_SOCK"), std::env::var("HELPER_HOME"), std::env::var("HELPER_OUT")) else { return };
    let mut app = moonlet_core::client::Client::connect_app(std::path::Path::new(&sock), std::path::Path::new(&home)).await.unwrap();
    let answer = match app.request::<_, serde_json::Value>(methods::PROJECT_LIST, json!({})).await {
        Ok(v) => json!({"names": v.as_array().unwrap().iter().map(|p| p["name"].clone()).collect::<Vec<_>>()}),
        Err(e) => json!({"error": e.to_string()}),
    };
    std::fs::write(format!("{out}.tmp"), answer.to_string()).unwrap();
    std::fs::rename(format!("{out}.tmp"), out).unwrap();
}

/// X127: the app lists every project, also when it runs from a terminal of
/// a session a teammate started.
#[tokio::test]
async fn the_app_lists_every_project_from_a_teammates_session_terminal() {
    let (d, ws) = with_callers().await;
    let (jaunt, _site) = (jaunt(&d).await, project(&d, "site").await);
    let (_mira, session, _agent) = miras_session(&d, &ws, &jaunt).await;
    let out = d.home.path().join("app-answer.json");
    let command = [std::env::current_exe().unwrap().display().to_string(), "--exact".into(), "the_app_in_a_terminal_lists_projects".into(), "--ignored".into()];
    let env = json!({"HELPER_SOCK": d.socket, "HELPER_HOME": d.home.path(), "HELPER_OUT": out});
    let _: TerminalInfo = d.call(methods::TERMINAL_CREATE, json!({"cwd": session["path"], "session_id": session["id"], "command": command, "env": env})).await;
    let answer: serde_json::Value = within_value(Duration::from_secs(20), "the app's answer", || async { serde_json::from_slice(&std::fs::read(&out).ok()?).ok() }).await;
    assert_eq!(answer, json!({"names": ["jaunt", "site"]}));
}
