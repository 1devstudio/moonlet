//! X127: teammates over the daemon's RPCs.

mod common;

use std::time::{Duration, Instant};

use common::Daemon;
use moonlet_proto::methods;
use moonlet_proto::types::{Teammate, Workspace};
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
