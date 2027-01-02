//! A restart or upgrade hands the chats over on disk, so one that cannot be
//! saved calls it off.

mod common;

use std::process::{Command, Output};
use std::time::Duration;

use moonlet_core::client::Client;
use moonlet_proto::methods::{self, ChatSend, TerminalCreate};
use moonlet_proto::types::{DaemonInfo, TerminalInfo, TerminalKind};
use moonlet_proto::{Frame, Message};
use serde_json::{Value, json};

fn upgrade(d: &common::Daemon) -> Output {
    moonletd(d, "upgrade")
}

fn moonletd(d: &common::Daemon, verb: &str) -> Output {
    Command::new(env!("CARGO_BIN_EXE_moonletd"))
        .arg(verb)
        .env("MOONLET_HOME", d.home.path())
        .env("MOONLET_SOCK", &d.socket)
        .env("MOONLET_EXIT_WITH", std::process::id().to_string())
        .output()
        .unwrap()
}

async fn connected(d: &common::Daemon) -> (Client, u32) {
    let mut c = Client::connect_app(&d.socket, d.home.path()).await.unwrap();
    let info: DaemonInfo = c.request(methods::DAEMON_INFO, ()).await.unwrap();
    (c, info.pid)
}

#[tokio::test]
async fn an_upgrade_or_restart_is_called_off_while_a_chat_cannot_be_saved() {
    let user = tempfile::tempdir().unwrap();
    let env = common::agent::stand_in(user.path(), common::agent::CALLER);
    let env: Vec<(&str, &str)> = env.iter().map(|(k, v)| (k.as_str(), v.as_str())).collect();
    let d = common::Daemon::start(tempfile::tempdir().unwrap(), &env).await;
    let (mut c, pid) = connected(&d).await;
    let chat: TerminalInfo = c
        .request(methods::TERMINAL_CREATE, TerminalCreate { cwd: user.path().display().to_string(), kind: TerminalKind::Agent, agent: Some("claude".into()), chat: true, ..Default::default() })
        .await
        .unwrap();
    // As running out of descriptors would: the chat's saves fail from here.
    let blocked = d.home.path().join(format!("chats/.{}.tmp", chat.id));
    std::fs::create_dir_all(&blocked).unwrap();
    let _: Value = c.request(methods::CHAT_SEND, ChatSend { id: chat.id, text: "hi".into(), images: vec![] }).await.unwrap();
    common::within_value(Duration::from_secs(15), "the agent answered", || {
        let (socket, home) = (d.socket.clone(), d.home.path().to_path_buf());
        async move {
            let mut c = Client::connect_app(&socket, &home).await.unwrap();
            let state: Value = c.request(methods::CHAT_STATE, json!({"id": chat.id})).await.unwrap();
            (state["status"] == "done").then_some(())
        }
    })
    .await;

    // An app window that is open, as one is while an update runs.
    let mut window = Client::connect_app(&d.socket, d.home.path()).await.unwrap();
    let _: Value = window.request(methods::DAEMON_INFO, ()).await.unwrap();
    let refused = upgrade(&d);
    let reason = tokio::time::timeout(Duration::from_secs(10), async {
        loop {
            if let Some(Frame::Json(Message::Event { name, data })) = window.next_frame().await.unwrap()
                && name == "daemon.called_off"
            {
                return data["reason"].as_str().unwrap_or_default().to_string();
            }
        }
    })
    .await
    .expect("the window is told why");
    assert_eq!(reason, "A chat could not be saved: moonlet will try again");
    // And one that connects afterwards, as after the app's launch.
    let info: Value = connected(&d).await.0.request(methods::DAEMON_INFO, ()).await.unwrap();
    assert_eq!(info["called_off"], "A chat could not be saved: moonlet will try again");
    // Settings › Restart runs this: exit 3 would offer a force restart,
    // which loses the chat.
    let restarted = moonletd(&d, "restart");
    assert_eq!(restarted.status.code(), Some(1), "{}", String::from_utf8_lossy(&restarted.stderr));
    let stderr = String::from_utf8_lossy(&restarted.stderr);
    assert!(stderr.contains("A chat could not be saved: moonlet will try again") && !stderr.contains("cannot save chat"), "{stderr}");
    let said = String::from_utf8_lossy(&refused.stderr);
    assert!(!refused.status.success(), "upgraded with a chat unsaved");
    assert!(said.contains("A chat could not be saved: moonlet will try again") && !said.contains("cannot save chat"), "{said}");
    let restart = c.request::<_, Value>(methods::DAEMON_RESTART, ()).await.expect_err("restarted with a chat unsaved");
    assert!(restart.to_string().contains("A chat could not be saved: moonlet will try again") && !restart.to_string().contains("cannot save chat"), "{restart}");
    let (mut c, after) = connected(&d).await;
    assert_eq!(after, pid, "the same daemon still serves");
    let tabs: Vec<TerminalInfo> = c.request(methods::TERMINAL_LIST, ()).await.unwrap();
    assert!(tabs.iter().any(|t| t.id == chat.id));
    let log = std::fs::read_to_string(d.home.path().join("logs/moonletd.log")).unwrap();
    assert!(log.contains("chat still not saved after 5 tries: Is a directory"), "{log}");

    std::fs::remove_dir(&blocked).unwrap();
    let done = upgrade(&d);
    assert!(done.status.success(), "{}", String::from_utf8_lossy(&done.stderr));
    let (mut c, after) = connected(&d).await;
    assert_ne!(after, pid, "a new daemon serves");
    let state: Value = c.request(methods::CHAT_STATE, json!({"id": chat.id})).await.unwrap();
    assert!(state["items"].as_array().unwrap().iter().any(|i| i["text"] == "hello"), "{state}");
    let _: Value = c.request(methods::DAEMON_SHUTDOWN, ()).await.unwrap();
}
