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
    let deadline = Instant::now() + Duration::from_secs(5);
    loop {
        let frame = tokio::time::timeout_at(deadline.into(), app.next_frame())
            .await
            .expect("no team.changed")
            .unwrap()
            .unwrap();
        if matches!(&frame, Frame::Json(Message::Event { name, .. }) if name == "team.changed") {
            break;
        }
    }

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

    d.restart().await;
    let team: Vec<Teammate> = d.call(methods::TEAM_LIST, json!({})).await;
    assert_eq!(team.len(), 1);
    assert_eq!(
        (team[0].name.as_str(), team[0].role.as_str(), team[0].paused),
        ("Mira", "CTO", true)
    );

    let _: serde_json::Value = d.call(methods::TEAM_LET_GO, json!({"id": mira.id})).await;
    let team: Vec<Teammate> = d.call(methods::TEAM_LIST, json!({})).await;
    assert!(team.is_empty());
}
