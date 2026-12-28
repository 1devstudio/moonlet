//! X127 Step 2 end to end: a team the same on every host. The central
//! host `studio-mini` and two Macs share an account, as in wiki_round.rs;
//! the MacBook runs its teammates' chats with a stand-in `claude`.
//! Every wait is for a condition, never for a fixed time.

mod common;

use std::time::Duration;

use common::agent::{Agent, CALLER, stand_in};
use common::*;
use moonlet_proto::methods::{DeviceKind, MobilePairing};
use moonlet_proto::types::Teammate;
use serde_json::{Value, json};

const BOOK: &str = "7d3f1c2a-5b8e-4e61-9a0f-2c4d6e8b1f37";
const AIR: &str = "0b9e4f61-2a7c-4d3e-8f15-6c2a9d0e7b48";
const MINI: &str = CENTRAL_ID;
const BOOK_NAME: &str = "Alex's MacBook Pro";
const AIR_NAME: &str = "Alex's MacBook Air";
/// The most a change may take to reach every host.
const SYNCS_WITHIN: Duration = Duration::from_secs(20);

/// A stand-in for `claude`, enough of stream-json for a teammate's chat:
/// told to run a command it asks first, so its turn stays open, until it
/// is interrupted; any other message it answers. Each start is a line in `claude-starts` in its home.
const CLAUDE: &str = r#"#!/bin/sh
echo "$*" >> "$HOME/claude-starts"
while IFS= read -r line; do
  case "$line" in
    *'"subtype":"initialize"'*) echo '{"type":"system","subtype":"init","session_id":"sess-1","model":"fake","slash_commands":[]}' ;;
    *'"subtype":"cancel_async_message"'*)
      id=$(printf '%s' "$line" | sed 's/.*"message_uuid":"\([^"]*\)".*/\1/')
      echo '{"type":"command_lifecycle","command_uuid":"'"$id"'","state":"cancelled"}' ;;
    *'"subtype":"interrupt"'*)
      echo '{"type":"result","subtype":"error_during_execution","is_error":true,"usage":{}}' ;;
    *'run a command'*)
      echo '{"type":"control_request","request_id":"b1","request":{"subtype":"can_use_tool","tool_name":"Bash","tool_use_id":"t1","input":{"command":"npm test"}}}' ;;
    *'"type":"user"'*)
      echo '{"type":"assistant","message":{"id":"m1","content":[{"type":"text","text":"hello"}]}}'
      echo '{"type":"result","subtype":"success","is_error":false,"usage":{}}' ;;
  esac
done
"#;

/// A Mac called `name`, not linked yet, with `extra` in its environment.
/// With `claude`, its chats find the stand-in, in its own home.
async fn mac(id: &str, name: &str, claude: bool, extra: &[(&str, &str)]) -> Daemon {
    let home = tempfile::tempdir().unwrap();
    std::fs::write(home.path().join("link.json"), json!({ "central": null, "worker": { "id": id, "name": name, "enabled": false } }).to_string()).unwrap();
    let mut env: Vec<(String, String)> = vec![("MOONLET_MOBILE_ADDRS".into(), "127.0.0.2".into()), ("MOONLET_TEST_LOAD".into(), "0.5".into()), (TEAM_SYNC.0.into(), TEAM_SYNC.1.into())];
    env.extend(extra.iter().map(|(k, v)| (k.to_string(), v.to_string())));
    if claude {
        env.extend(stand_in(home.path(), CLAUDE));
    }
    let env: Vec<(&str, &str)> = env.iter().map(|(k, v)| (k.as_str(), v.as_str())).collect();
    Daemon::start(home, &env).await
}

/// How many times the stand-in `claude` started with HOME `home`.
fn claude_starts(home: &std::path::Path) -> usize {
    std::fs::read_to_string(home.join("claude-starts")).map_or(0, |s| s.lines().count())
}

/// Makes the central host at `addr` the Mac's, as **Make central host** does.
async fn link(mac: &Daemon, central: &Daemon, addr: &str, name: &str) {
    let p: MobilePairing = central.call("mobile.pair_start", json!({ "kind": "desktop" })).await;
    let token = moonlet_link::tailnet::pair(&[addr.to_string()], &p.code, name, DeviceKind::Desktop).await.unwrap().token;
    let _: Value = mac.call("link.set", json!({ "central": { "name": "studio-mini", "addrs": [addr], "token": token } })).await;
}

/// The central host and two Macs in one account, and its workspace, held
/// by all three. The MacBook has the stand-in `claude`.
async fn account() -> (Daemon, Daemon, Daemon, String) {
    account_with(&[], false).await
}

/// [`account`], with `extra` in every daemon's environment, and with
/// `everywhere` the stand-in `claude` on the central host and the Air too,
/// the central host's in a folder of its own.
async fn account_with(extra: &[(&str, &str)], everywhere: bool) -> (Daemon, Daemon, Daemon, String) {
    let elsewhere = tempfile::tempdir().unwrap();
    let mut env: Vec<(String, String)> = [("MOONLET_TEST_LOAD", "0.5"), TEAM_SYNC].iter().chain(extra).map(|(k, v)| (k.to_string(), v.to_string())).collect();
    if everywhere {
        env.extend(stand_in(elsewhere.path(), CLAUDE));
    }
    let env: Vec<(&str, &str)> = env.iter().map(|(k, v)| (k.as_str(), v.as_str())).collect();
    let (mut mini, addr) = central(&env).await;
    mini.also.push(std::sync::Arc::new(elsewhere));
    let book = mac(BOOK, BOOK_NAME, true, extra).await;
    let air = mac(AIR, AIR_NAME, everywhere, extra).await;
    link(&book, &mini, &addr, BOOK_NAME).await;
    link(&air, &mini, &addr, AIR_NAME).await;
    for d in [&mini, &book, &air] {
        within(SYNCS_WITHIN, "every member known", || async {
            let rows: Vec<Value> = d.call("worker.settings", json!({})).await;
            rows.len() == 3
        })
        .await;
    }
    let ws: Vec<Value> = mini.call("workspace.list", json!({})).await;
    let ws = ws[0]["id"].as_str().unwrap().to_string();
    for d in [&book, &air] {
        within(SYNCS_WITHIN, "the workspace on every member", || async {
            let all: Vec<Value> = d.call("workspace.list", json!({})).await;
            all.iter().any(|w| w["id"] == json!(ws))
        })
        .await;
    }
    (mini, book, air, ws)
}

async fn team(d: &Daemon) -> Vec<Teammate> {
    d.call("team.list", json!({})).await
}

/// Teammate `id` as host `d` lists it, once `ok` holds for it there.
async fn listed_when(d: &Daemon, id: &str, what: &str, ok: impl Fn(&Teammate) -> bool) -> Teammate {
    within_value(SYNCS_WITHIN, what, || async { team(d).await.into_iter().find(|t| t.id == id).filter(|t| ok(t)) }).await
}

async fn hire(d: &Daemon, ws: &str, name: &str, instructions: &str) -> Teammate {
    d.call("team.hire", json!({ "workspace": ws, "name": name, "role": "Reviewer", "instructions": instructions })).await
}

/// The state of chat `chat` on `d`; none once it is gone.
async fn chat_state(d: &Daemon, chat: u32) -> Option<Value> {
    let all: Vec<Value> = d.call("chat.summaries", json!({})).await;
    all.into_iter().find(|c| c["id"] == json!(chat)).map(|c| c["state"].clone())
}

/// X127: team sync on lists each host's own teammates on all three, each
/// with its home; a hire on one member, and instructions changed on
/// another, reach every host; what a teammate may spend is refused from a
/// host that is neither its home nor the central host, and written into
/// that host's log by hand it counts nowhere; and a teammate is not
/// started where it does not run.
#[tokio::test]
async fn a_synced_team_is_the_same_on_every_host_and_its_access_is_its_homes() {
    let (mini, book, mut air, ws) = account().await;
    let ivy = hire(&mini, &ws, "Ivy", "").await;
    let mira = hire(&book, &ws, "Mira", "").await;
    let noa = hire(&air, &ws, "Noa", "").await;
    let _: Value = mini.call("team.set_sync", json!({ "workspace": ws, "enabled": true })).await;
    let homes = [(ivy.id.as_str(), MINI, "studio-mini"), (mira.id.as_str(), BOOK, BOOK_NAME), (noa.id.as_str(), AIR, AIR_NAME)];
    for (d, here) in [(&mini, MINI), (&book, BOOK), (&air, AIR)] {
        for (id, home, name) in homes {
            let t = listed_when(d, id, "each teammate with its home", |t| t.home.is_some()).await;
            assert_eq!((t.home.as_deref(), t.home_name.as_deref(), t.runs_here), (Some(home), Some(name), home == here), "{} on {here}", t.name);
        }
        let wiki: Value = d.call("team.wiki", json!({ "workspace": ws })).await;
        assert_eq!(wiki["team_sync"], json!(true));
    }

    // 2. A hire on the MacBook.
    let otto = hire(&book, &ws, "Otto", "").await;
    for d in [&air, &mini] {
        listed_when(d, &otto.id, "the hire everywhere", |t| t.home.as_deref() == Some(BOOK)).await;
    }

    // 3. Instructions changed on the Air reach the MacBook.
    let _: Teammate = air.call("team.update", json!({ "id": mira.id, "instructions": "Review every PR." })).await;
    listed_when(&book, &mira.id, "the instructions on its home", |t| t.instructions == "Review every PR.").await;

    // 4. What it may spend is its home's and the central host's.
    let e = air.try_call("team.update", json!({ "id": mira.id, "spend_per_day": 5.0 })).await.unwrap_err();
    assert!(e.contains(&format!("only {BOOK_NAME}, Mira's home, or the central host studio-mini changes its spend_per_day")), "{e}");
    let e = air.try_call("team.update", json!({ "id": mira.id, "write_dirs": ["/tmp"] })).await.unwrap_err();
    assert!(e.contains(&format!("Mira's write folders are set on its home, {BOOK_NAME}")), "{e}");
    write_into_own_log(&mut air, "teammate_access", &mira.id, "spend_per_day", json!(1)).await;
    // A change the Air makes after it: once it is everywhere, so is the one by hand.
    let _: Teammate = air.call("team.update", json!({ "id": mira.id, "role": "Lead" })).await;
    for d in [&mini, &book, &air] {
        let t = listed_when(d, &mira.id, "the Air's later change", |t| t.role == "Lead").await;
        assert_eq!(t.spend_per_day, Some(20.0), "the Air's own spend counts nowhere");
    }

    // 8. A message to the MacBook's teammate through the Air is refused.
    let e = air.try_call("team.chat", json!({ "id": mira.id })).await.unwrap_err();
    assert!(e.contains(&format!("Mira runs on {BOOK_NAME}")), "{e}");
}

/// X127: the app changes a synced teammate's routines one at a time, by
/// id. A routine made on another host after the app read the list is not
/// deleted by an edit of a different routine, as a whole list from that
/// view would.
#[tokio::test]
async fn a_routine_made_on_another_host_after_the_app_loaded_is_not_deleted_by_an_edit_of_another() {
    let (mini, book, air, ws) = account().await;
    let _: Value = mini.call("team.set_sync", json!({ "workspace": ws, "enabled": true })).await;
    within(SYNCS_WITHIN, "team sync on the MacBook", || async {
        let wiki: Value = book.call("team.wiki", json!({ "workspace": ws })).await;
        wiki["team_sync"] == json!(true)
    })
    .await;
    let mira = hire(&book, &ws, "Mira", "").await;
    let routine = |id: &str, name: &str, at: &str| json!({ "id": id, "name": name, "on": true, "when": { "kind": "schedule", "at": at }, "text": "Post the board.", "working_days": false });
    // The MacBook's app adds a stand-up, and its view is that list.
    let view: Teammate = book.call("team.update", json!({ "id": mira.id, "routine": routine("", "Stand-up", "9:00") })).await;
    let standup = view.routines[0].id.clone();
    listed_when(&air, &mira.id, "the stand-up on the Air", |t| t.routines.len() == 1).await;
    // The Air makes a retro after that, which reaches the MacBook's daemon.
    let _: Teammate = air.call("team.update", json!({ "id": mira.id, "routine": routine("", "Retro", "16:00") })).await;
    listed_when(&book, &mira.id, "the retro on the MacBook", |t| t.routines.len() == 2).await;
    // The MacBook's app, from its old view, changes the stand-up.
    let _: Teammate = book.call("team.update", json!({ "id": mira.id, "routine": routine(&standup, "Stand-up", "10:00") })).await;
    for d in [&mini, &book, &air] {
        let t = listed_when(d, &mira.id, "both routines, the stand-up at 10:00", |t| {
            let got: Vec<(String, String)> = t.routines.iter().map(|r| (r.name.clone(), serde_json::to_value(&r.when).unwrap()["at"].as_str().unwrap_or_default().to_string())).collect();
            got == [("Stand-up".to_string(), "10:00".to_string()), ("Retro".to_string(), "16:00".to_string())]
        })
        .await;
        assert_eq!(t.routines[0].id, standup);
    }
    // A delete by id takes that one routine only.
    let _: Teammate = air.call("team.update", json!({ "id": mira.id, "delete_routine": standup })).await;
    for d in [&mini, &book, &air] {
        listed_when(d, &mira.id, "the retro alone", |t| t.routines.iter().map(|r| r.name.as_str()).collect::<Vec<_>>() == ["Retro"]).await;
    }
}

/// X127, X132: routines edited on two members are both kept; a pause from
/// the Air stops the teammate's running chat on the MacBook, its home; a
/// resume is its home's; a let-go from the Air removes it everywhere and
/// ends its chat on the MacBook.
#[tokio::test]
async fn a_running_chat_on_its_home_follows_changes_made_on_another_host() {
    let (mini, book, air, ws) = account().await;
    let _: Value = mini.call("team.set_sync", json!({ "workspace": ws, "enabled": true })).await;
    within(SYNCS_WITHIN, "team sync on the MacBook", || async {
        let wiki: Value = book.call("team.wiki", json!({ "workspace": ws })).await;
        wiki["team_sync"] == json!(true)
    })
    .await;
    // Its stand-in asks to run a command, so its first turn stays open.
    let mira = hire(&book, &ws, "Mira", "run a command").await;

    // 5. A routine edited on each member: both kept.
    let routine = |id: &str, name: &str, at: &str| json!({ "id": id, "name": name, "on": true, "when": { "kind": "schedule", "at": at }, "text": "Post the board.", "working_days": false, "since": 0 });
    let t: Teammate = book.call("team.update", json!({ "id": mira.id, "routines": [routine("", "Stand-up", "9:00"), routine("", "Retro", "16:00")] })).await;
    let (standup, retro) = (t.routines[0].id.clone(), t.routines[1].id.clone());
    listed_when(&air, &mira.id, "the routines on the Air", |t| t.routines.len() == 2).await;
    let _: Teammate = book.call("team.update", json!({ "id": mira.id, "routine": routine(&standup, "Stand-up", "10:00") })).await;
    let _: Teammate = air.call("team.update", json!({ "id": mira.id, "routine": routine(&retro, "Retro", "17:00") })).await;
    for d in [&mini, &book, &air] {
        let t = listed_when(d, &mira.id, "both routine edits", |t| {
            let at: Vec<String> = t.routines.iter().map(|r| serde_json::to_value(&r.when).unwrap()["at"].as_str().unwrap_or_default().to_string()).collect();
            at == ["10:00", "17:00"]
        })
        .await;
        assert_eq!(t.routines.iter().map(|r| r.id.as_str()).collect::<Vec<_>>(), [standup.as_str(), retro.as_str()]);
    }

    let chat: Value = book.call("team.chat", json!({ "id": mira.id })).await;
    let chat = chat["chat"].as_u64().unwrap() as u32;
    within(SYNCS_WITHIN, "the chat asks", || async { chat_state(&book, chat).await.is_some_and(|s| s["pending"].as_array().is_some_and(|p| p.len() == 1)) }).await;

    // 7. A pause from the Air stops the chat on the MacBook.
    let _: Teammate = air.call("team.update", json!({ "id": mira.id, "paused": true })).await;
    within(SYNCS_WITHIN, "the turn stops on the MacBook", || async {
        chat_state(&book, chat).await.is_some_and(|s| s["pending"].as_array().is_none_or(Vec::is_empty) && s["status"] != json!("working") && s["status"] != json!("blocked"))
    })
    .await;
    let e = air.try_call("team.update", json!({ "id": mira.id, "paused": false })).await.unwrap_err();
    assert!(e.contains(&format!("only {BOOK_NAME}, Mira's home, or the central host studio-mini changes its resumed_at")), "{e}");
    let _: Teammate = book.call("team.update", json!({ "id": mira.id, "paused": false })).await;
    listed_when(&air, &mira.id, "resumed on the Air", |t| !t.paused).await;

    // 6. A let-go from the Air: gone everywhere, its chat ended on the MacBook.
    let _: Value = air.call("team.let_go", json!({ "id": mira.id })).await;
    for d in [&mini, &book, &air] {
        within(SYNCS_WITHIN, "gone everywhere", || async { team(d).await.is_empty() }).await;
    }
    within(SYNCS_WITHIN, "its chat ended on the MacBook", || async { chat_state(&book, chat).await.is_none() }).await;
}

/// X127: a Mac asleep while a teammate is hired and another edited
/// catches up when it wakes. (Asleep here is its daemon stopped: it hears
/// nothing, and starting again is its wake.)
#[tokio::test]
async fn a_mac_asleep_through_a_hire_and_an_edit_catches_up_on_wake() {
    let (mini, book, mut air, ws) = account().await;
    let _: Value = mini.call("team.set_sync", json!({ "workspace": ws, "enabled": true })).await;
    let mira = hire(&book, &ws, "Mira", "").await;
    listed_when(&air, &mira.id, "Mira on the Air", |_| true).await;
    air.stop();
    let noa = hire(&book, &ws, "Noa", "").await;
    let _: Teammate = mini.call("team.update", json!({ "id": mira.id, "instructions": "Review every PR." })).await;
    listed_when(&mini, &noa.id, "the hire on the central host", |_| true).await;
    air.restart().await;
    listed_when(&air, &noa.id, "the hire on the Air after its wake", |t| t.home.as_deref() == Some(BOOK)).await;
    listed_when(&air, &mira.id, "the edit on the Air after its wake", |t| t.instructions == "Review every PR.").await;
}

/// X127 (decisions 1, 4, 5 and 7): the central host moves a teammate's
/// home at the user's choice while its old home is offline (its daemon
/// stopped, its chat left running). A stale home number is refused. The
/// move's answer says the old Mac may still run the teammate until it next
/// links; the new home waits for the user's confirmation on that Mac, with
/// no write folders. As the old home links again, its chat there stops at
/// once, and it lists the teammate as running on the new home.
#[tokio::test]
async fn a_home_moved_while_its_old_home_is_offline_stops_there_as_it_links_again() {
    use nix::sys::signal::{Signal, kill};
    use nix::unistd::Pid;
    let (mini, book, air, ws) = account().await;
    let _: Value = mini.call("team.set_sync", json!({ "workspace": ws, "enabled": true })).await;
    within(SYNCS_WITHIN, "team sync on the MacBook", || async {
        let wiki: Value = book.call("team.wiki", json!({ "workspace": ws })).await;
        wiki["team_sync"] == json!(true)
    })
    .await;
    let mira = hire(&book, &ws, "Mira", "run a command").await;
    listed_when(&book, &mira.id, "Mira's home confirmed on the MacBook", |t| t.runs_here && t.home_epoch == 1).await;
    listed_when(&mini, &mira.id, "Mira on the central host", |t| t.home.as_deref() == Some(BOOK)).await;
    let chat: Value = book.call("team.chat", json!({ "id": mira.id })).await;
    let chat = chat["chat"].as_u64().unwrap() as u32;
    within(SYNCS_WITHIN, "the chat asks", || async { chat_state(&book, chat).await.is_some_and(|s| s["pending"].as_array().is_some_and(|p| p.len() == 1)) }).await;

    let pid = Pid::from_raw(book.child.id() as i32);
    kill(pid, Signal::SIGSTOP).unwrap();
    within(SYNCS_WITHIN, "the MacBook offline on the central host", || async {
        let linked: Vec<Value> = mini.call("worker.list", json!({})).await;
        !linked.iter().any(|w| w["id"] == json!(BOOK))
    })
    .await;
    let e = mini.try_call("team.move_home", json!({ "teammate": mira.id, "to": AIR, "epoch": 2 })).await.unwrap_err();
    assert!(e.starts_with("stale") && e.contains("Mira's home moved meanwhile"), "{e}");
    let moved: moonlet_proto::methods::TeamMoved = mini.call("team.move_home", json!({ "teammate": mira.id, "to": AIR, "epoch": 1 })).await;
    assert_eq!((moved.teammate.home.as_deref(), moved.teammate.home_epoch), (Some(AIR), 2));
    assert_eq!(moved.note.as_deref(), Some("Alex's MacBook Pro is offline: it may still run Mira until it next links."));

    let t = listed_when(&air, &mira.id, "the move on the Air", |t| t.home.as_deref() == Some(AIR)).await;
    assert_eq!((t.home_wait.clone(), t.runs_here, t.write_dirs.len()), (Some(moonlet_proto::types::HomeWait::Confirm), false, 0));
    let shown = t.home_access();
    let e = air.try_call("team.chat", json!({ "id": mira.id })).await.unwrap_err();
    assert!(e.contains("Mira waits for your confirmation on this Mac"), "{e}");

    kill(pid, Signal::SIGCONT).unwrap();
    within(SYNCS_WITHIN, "its chat on the MacBook stops as it links again", || async { chat_state(&book, chat).await.is_none() }).await;
    let t = listed_when(&book, &mira.id, "the new home on the MacBook", |t| t.home.as_deref() == Some(AIR)).await;
    assert_eq!((t.runs_here, t.home_name.as_deref()), (false, Some(AIR_NAME)));

    let t: Teammate = air.call("team.confirm_home", json!({ "id": mira.id, "epoch": 2, "access": shown })).await;
    assert_eq!((t.home_wait, t.runs_here), (None, true));
}

/// The channel chat of Mira in #board-search on `d`, once it runs.
async fn channel_chat(d: &Daemon) -> Option<u64> {
    let all: Vec<Value> = d.call("terminal.list", json!({})).await;
    all.iter().find(|t| t["title"] == "Mira · #board-search").and_then(|t| t["id"].as_u64())
}

/// X127, ADR 0017: a channel chat on the MacBook, Mira's home, follows what
/// other hosts change. Access narrowed on the central host ends its agent,
/// and its next message starts another. Her home moved to the Air ends the
/// chat, whose agent is refused while it still runs; a post there wakes
/// nobody and says where she runs.
#[tokio::test]
async fn a_channel_chat_on_its_home_follows_narrowed_access_and_ends_as_the_home_moves() {
    let (mini, book, _air, ws) = account().await;
    // Its agents end only by SIGKILL, and make the calls the test asks for.
    std::fs::write(book.home.path().join("bin/claude"), CALLER).unwrap();
    let _: Value = mini.call("team.set_sync", json!({ "workspace": ws, "enabled": true })).await;
    within(SYNCS_WITHIN, "team sync on the MacBook", || async {
        let wiki: Value = book.call("team.wiki", json!({ "workspace": ws })).await;
        wiki["team_sync"] == json!(true)
    })
    .await;
    let dir = book.home.path().join("shop");
    std::fs::create_dir_all(&dir).unwrap();
    for args in [vec!["init", "-q", "-b", "main"], vec!["-c", "user.name=t", "-c", "user.email=t@t", "commit", "-q", "--allow-empty", "-m", "init"]] {
        assert!(std::process::Command::new("git").args(&args).current_dir(&dir).status().unwrap().success());
    }
    let shop: Value = book.call("project.add", json!({ "path": dir })).await;
    let mira = hire(&book, &ws, "Mira", "").await;
    listed_when(&book, &mira.id, "Mira's home confirmed", |t| t.home.as_deref() == Some(BOOK) && t.runs_here).await;
    let _: Teammate = book.call("team.update", json!({ "id": mira.id, "edits_team": true })).await;
    listed_when(&mini, &mira.id, "Mira on the central host", |t| t.edits_team).await;
    let c: Value = book.call("channel.create", json!({ "workspace": ws, "name": "Board search", "projects": [shop["id"]], "teammates": [mira.id] })).await;
    let _: Value = book.call("channel.post", json!({ "id": c["id"], "text": "@Mira build it" })).await;
    let chat = channel_chat(&book).await.expect("Mira's chat in the channel");
    let agent = Agent::of(book.home.path(), chat).await;
    let show = |a: &Agent| json!({ "terminal": chat, "token": a.token, "teammate": "Mira" });
    let say = |a: &Agent| json!({ "terminal": chat, "token": a.token, "channel": "board-search", "text": "Built." });
    agent.calls("team.show", show(&agent)).await.unwrap();
    agent.calls("channel.teammate_post", say(&agent)).await.unwrap();

    let _: Teammate = mini.call("team.update", json!({ "id": mira.id, "edits_team": false })).await;
    listed_when(&book, &mira.id, "the narrowed access on its home", |t| !t.edits_team).await;
    agent.calls("team.show", show(&agent)).await.unwrap_err();
    within(SYNCS_WITHIN, "its agent ended", || async { !agent.lives() }).await;
    assert_eq!(channel_chat(&book).await, Some(chat));
    let _: Value = book.call("channel.post", json!({ "id": c["id"], "text": "@Mira go on" })).await;
    let next = within_value(SYNCS_WITHIN, "its next agent", || async { Agent::started(book.home.path()).into_iter().find(|a| a.pid != agent.pid) }).await;
    next.calls("channel.teammate_post", say(&next)).await.unwrap();

    let _: Value = mini.call("team.move_home", json!({ "teammate": mira.id, "to": AIR, "epoch": 1 })).await;
    within(SYNCS_WITHIN, "its chat on the MacBook ended", || async { channel_chat(&book).await.is_none() }).await;
    next.calls("channel.teammate_post", say(&next)).await.unwrap_err();
    assert_eq!(next.calls("session.list", json!({})).await, Err("this agent is being ended".to_string()));
    assert!(next.lives(), "it was asked too late");
    listed_when(&book, &mira.id, "the new home on the MacBook", |t| t.home.as_deref() == Some(AIR)).await;
    let _: Value = book.call("channel.post", json!({ "id": c["id"], "text": "@Mira are you there?" })).await;
    let posts: Vec<Value> = book.call("channel.read", json!({ "id": c["id"] })).await;
    assert_eq!(posts.last().unwrap()["text"], json!(format!("Mira was not woken: it runs on {AIR_NAME}.")));
    assert_eq!((channel_chat(&book).await, Agent::started(book.home.path()).len()), (None, 2));
}

/// X127 (6b): the central host pushes to its members which members it
/// does not reach now. So the Air lists Mira, whose home is the MacBook,
/// as away from the moment the MacBook stops, since then, as does the
/// central host; a message to her from the Air is refused with that
/// wording. Once the MacBook links again she is back on both.
#[tokio::test]
async fn a_member_sees_another_member_away_and_back() {
    use moonlet_proto::types::HomeWait;
    let (mini, mut book, air, ws) = account().await;
    let _: Value = mini.call("team.set_sync", json!({ "workspace": ws, "enabled": true })).await;
    within(SYNCS_WITHIN, "team sync on the MacBook", || async {
        let wiki: Value = book.call("team.wiki", json!({ "workspace": ws })).await;
        wiki["team_sync"] == json!(true)
    })
    .await;
    let mira = hire(&book, &ws, "Mira", "").await;
    for d in [&mini, &air] {
        listed_when(d, &mira.id, "Mira at home on the MacBook", |t| t.home.as_deref() == Some(BOOK) && t.home_wait.is_none()).await;
    }

    let before = epoch_ms();
    book.stop();
    for d in [&mini, &air] {
        let t = listed_when(d, &mira.id, "the MacBook away", |t| matches!(t.home_wait, Some(HomeWait::Away { .. }))).await;
        let Some(HomeWait::Away { since, asleep }) = t.home_wait else { unreachable!() };
        assert!(!asleep && since >= before && since <= epoch_ms(), "{since} not after {before}");
    }
    let e = air.try_call("team.chat", json!({ "id": mira.id })).await.unwrap_err();
    assert!(e.contains("Mira runs on Alex's MacBook Pro, offline since "), "{e}");

    book.restart().await;
    for d in [&mini, &air] {
        listed_when(d, &mira.id, "the MacBook back", |t| t.home_wait.is_none()).await;
    }
}

/// Milliseconds since the epoch, as the daemon stamps them.
fn epoch_ms() -> u64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_millis() as u64
}

/// X127, the switch from per-host rosters: before team sync each host has
/// its own teammates, and the MacBook and the Air each hired a Mira. Once
/// it is on, all three list all four, each with the host that had it as
/// its home, none lost, and the two Miras are marked as a pair; nothing is
/// renamed.
#[tokio::test]
async fn the_switch_from_per_host_rosters_lists_the_union_on_every_host_and_marks_a_same_name_pair() {
    let (mini, book, air, ws) = account().await;
    let ivy = hire(&mini, &ws, "Ivy", "").await;
    let mira_book = hire(&book, &ws, "Mira", "").await;
    let mira_air = hire(&air, &ws, "Mira", "").await;
    let otto = hire(&air, &ws, "Otto", "").await;
    let _: Value = mini.call("team.set_sync", json!({ "workspace": ws, "enabled": true })).await;
    let want = [
        (ivy.id.as_str(), "Ivy", MINI, None),
        (mira_book.id.as_str(), "Mira", BOOK, Some(mira_air.id.as_str())),
        (mira_air.id.as_str(), "Mira", AIR, Some(mira_book.id.as_str())),
        (otto.id.as_str(), "Otto", AIR, None),
    ];
    for (d, host) in [(&mini, "the central host"), (&book, "the MacBook"), (&air, "the Air")] {
        let listed = within_value(SYNCS_WITHIN, &format!("all four with their homes on {host}"), || async {
            let all = team(d).await;
            (all.len() == 4 && all.iter().all(|t| t.home.is_some())).then_some(all)
        })
        .await;
        for (id, name, home, pair) in want {
            let t = listed.iter().find(|t| t.id == id).unwrap_or_else(|| panic!("{name} {id} lost on {host}"));
            assert_eq!((t.name.as_str(), t.home.as_deref(), t.same_name.as_deref()), (name, Some(home), pair), "{name} {id} on {host}");
        }
    }
}

/// X127, the home host away: the MacBook, Mira's home, stops before her
/// stand-up is due. The central host and the Air, each with a `claude` of
/// its own, start neither her chat nor the stand-up, and a message to her
/// from either is refused with the reason. Back within the hour, the
/// MacBook runs the stand-up itself. Every clock says 08:59:30 as the
/// daemons start.
#[tokio::test]
async fn while_its_home_is_away_no_other_host_starts_a_teammates_chat_or_routine() {
    let (tz, east) = tz_at(9 * 3600 - 30);
    let tz: &'static str = Box::leak(tz.into_boxed_str());
    let (mini, mut book, air, ws) = account_with(&[("TZ", tz), ("MOONLET_TEST_TEAM_WATCH_MS", "200")], true).await;
    let _: Value = mini.call("team.set_sync", json!({ "workspace": ws, "enabled": true })).await;
    within(SYNCS_WITHIN, "team sync on the MacBook", || async {
        let wiki: Value = book.call("team.wiki", json!({ "workspace": ws })).await;
        wiki["team_sync"] == json!(true)
    })
    .await;
    let mira = hire(&book, &ws, "Mira", "").await;
    // The stand-up at the next minute on every clock, fifteen seconds off at least.
    let minute = ((now_ms() / 1000) as i64 + east + 15) / 60 + 1;
    let due = ((minute * 60 - east) * 1000) as u64;
    let at = format!("{}:{:02}", minute / 60 % 24, minute % 60);
    let standup = json!({ "id": "", "name": "Stand-up", "on": true, "when": { "kind": "schedule", "at": at }, "text": "Post the board.", "working_days": false });
    let _: Teammate = book.call("team.update", json!({ "id": mira.id, "routine": standup })).await;
    for d in [&mini, &air] {
        listed_when(d, &mira.id, "the stand-up, Mira at home on the MacBook", |t| t.routines.len() == 1 && t.home.as_deref() == Some(BOOK) && t.home_wait.is_none()).await;
    }

    book.stop();
    assert!(now_ms() < due, "the MacBook stopped before the stand-up was due");
    for d in [&mini, &air] {
        listed_when(d, &mira.id, "the MacBook away", |t| matches!(t.home_wait, Some(moonlet_proto::types::HomeWait::Away { .. }))).await;
        let e = d.try_call("team.chat", json!({ "id": mira.id })).await.unwrap_err();
        assert!(e.contains("Mira runs on Alex's MacBook Pro, offline since "), "{e}");
    }
    within(Duration::from_secs(90), "the stand-up due, and a second of checks past it", || async { now_ms() > due + 1_000 }).await;

    book.restart().await;
    within(SYNCS_WITHIN, "the stand-up run on the MacBook, back within the hour", || async { claude_starts(book.home.path()) == 1 }).await;
    for (d, home, host) in [(&mini, mini.also[0].path(), "the central host"), (&air, air.home.path(), "the Air")] {
        assert_eq!(claude_starts(home), 0, "no chat started on {host}");
        let t = team(d).await.into_iter().find(|t| t.id == mira.id).unwrap();
        assert_eq!((t.chat, t.routines[0].last_ran), (None, None), "{host}");
    }
}
