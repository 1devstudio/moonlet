//! X127, the lock: what a daemon does while team sync cannot be used yet, as
//! in every release build. Its daemons have no `MOONLET_TEST_TEAM_SYNC` but
//! where a test says so. `MOONLET_TEST_OLD_MOONLETD` names a `moonletd` of
//! 0.2.16 for the tests that update from it; without it they use this one.

mod common;

use std::path::{Path, PathBuf};
use std::time::Duration;

use common::agent::{Agent, CALLER, stand_in};
use common::*;
use moonlet_core::client::Client;
use moonlet_proto::methods::{DeviceKind, MobilePairing};
use serde_json::{Value, json};

const BOOK: &str = "7d3f1c2a-5b8e-4e61-9a0f-2c4d6e8b1f37";
const AIR: &str = "0b9e4f61-2a7c-4d3e-8f15-6c2a9d0e7b48";
const SOON: Duration = Duration::from_secs(20);
const NEW: &str = env!("CARGO_BIN_EXE_moonletd");
/// The kinds team sync keeps on the account log.
const KINDS: [&str; 5] = ["team_sync", "teammate", "teammate_access", "teammate_home", "routine"];

fn old() -> PathBuf {
    std::env::var_os("MOONLET_TEST_OLD_MOONLETD").map_or(NEW.into(), PathBuf::from)
}

fn read(home: &Path, file: &str) -> String {
    std::fs::read_to_string(home.join(file)).unwrap_or_default()
}

/// A repository at `dir` whose first commit is always the same one.
fn repo(dir: &Path) {
    std::fs::create_dir_all(dir).unwrap();
    for args in [vec!["init", "-q", "-b", "main"], vec!["-c", "user.name=t", "-c", "user.email=t@t", "commit", "-q", "--allow-empty", "-m", "init"]] {
        let at = "1798364196 +0100";
        assert!(std::process::Command::new("git").args(&args).envs([("GIT_AUTHOR_DATE", at), ("GIT_COMMITTER_DATE", at)]).current_dir(dir).status().unwrap().success());
    }
}

/// The environment of a daemon whose chats find a stand-in `claude`. It is
/// one at night there, whatever the hour here: two hours before the night's
/// work and eight before the 9:00 of the routines here, so neither falls due
/// while a test runs.
fn env_of(home: &Path, extra: &[(&str, &str)]) -> Vec<(String, String)> {
    let mut env = stand_in(home, CALLER);
    env.push(("MOONLET_TEST_LOAD".into(), "0.5".into()));
    env.push(("TZ".into(), tz_at(3600).0));
    env.extend(extra.iter().map(|(k, v)| (k.to_string(), v.to_string())));
    env
}

fn borrowed(env: &[(String, String)]) -> Vec<(&str, &str)> {
    env.iter().map(|(k, v)| (k.as_str(), v.as_str())).collect()
}

/// The team as `d` lists it.
async fn team(d: &Daemon) -> Vec<Value> {
    d.call("team.list", json!({})).await
}

/// What the account log of `home` says of team sync, by kind and field: the
/// kinds of its own, and which host took another's place.
fn team_sync_in(home: &Path) -> Vec<String> {
    let log: Value = serde_json::from_str(&read(home, "account.json")).unwrap();
    let said = |c: &Value| (c["kind"].as_str().unwrap().to_string(), c["op"]["set"]["field"].as_str().unwrap_or("deleted").to_string());
    let of_it = |(kind, field): &(String, String)| KINDS.contains(&kind.as_str()) || ["replaced_by", "alone", "heard"].contains(&field.as_str());
    log["changes"].as_array().unwrap().iter().map(said).filter(of_it).map(|(kind, field)| format!("{kind}.{field}")).collect()
}

/// Asserts that `d` lists `before`, field by field, and that each runs there
/// with nothing said of a home.
async fn same_team(d: &Daemon, before: &[Value], when: &str) {
    let now = team(d).await;
    assert_eq!(now.len(), before.len(), "{when}");
    for (was, is) in before.iter().zip(&now) {
        for (field, value) in was.as_object().unwrap() {
            assert_eq!(&is[field], value, "{when}: {} of {}", field, was["name"]);
        }
        for field in ["home", "home_name", "home_wait", "same_name"] {
            assert_eq!(is[field], Value::Null, "{when}: {field}");
        }
        assert_ne!(is["runs_here"], json!(false), "{when}");
    }
}

/// X127 (the lock): a home as 0.2.16 left it, with two teammates, their
/// access, a routine, a chat, a channel and a memory, is the same after this
/// daemon's start and a second one, and the account log says no more than
/// before.
#[tokio::test]
async fn a_home_of_0_2_16_stays_as_it_is() {
    let home = tempfile::tempdir().unwrap();
    let at = home.path().canonicalize().unwrap();
    let files: std::collections::BTreeMap<String, String> = serde_json::from_str(include_str!("fixtures/home-0.2.16.json")).unwrap();
    let files: Vec<(String, String)> = files.into_iter().map(|(f, text)| (f, text.replace("{HOME}", at.to_str().unwrap()))).collect();
    for (file, text) in &files {
        std::fs::create_dir_all(at.join(file).parent().unwrap()).unwrap();
        std::fs::write(at.join(file), text).unwrap();
    }
    repo(&at.join("jaunt"));
    let env = env_of(&at, &[]);
    let mut d = Daemon::start(home, &borrowed(&env)).await;
    for when in ["the first start", "the second start"] {
        let listed: Vec<(Value, Value, Value, Value)> = team(&d).await.iter().map(|t| (t["name"].clone(), t["paused"].clone(), t["connectors"].clone(), t["chat"].clone())).collect();
        assert_eq!(listed, [(json!("Mira"), json!(false), json!(["linear"]), json!(1)), (json!("Noa"), json!(true), Value::Null, Value::Null)], "{when}");
        let chats: Vec<Value> = d.call("chat.summaries", json!({})).await;
        assert!(chats.iter().any(|c| c["id"] == json!(1)), "{when}: {chats:?}");
        d.stop();
        let json = |text: &str| serde_json::from_str::<Value>(text).unwrap();
        for (file, text) in files.iter().filter(|(f, _)| f.starts_with("team/") || f == "link.json") {
            assert_eq!(&read(&at, file), text, "{when}: {file}");
        }
        // But for what a day's spend adds, and `runs_here`, which it now says.
        let mut now = json(&read(&at, "team.json"));
        let mut was = json(&files.iter().find(|(f, _)| f == "team.json").unwrap().1);
        for t in now["teammates"].as_array_mut().unwrap() {
            assert_ne!(t.as_object_mut().unwrap().remove("runs_here"), Some(json!(false)), "{when}");
        }
        for saved in [&mut now, &mut was] {
            saved.as_object_mut().unwrap().retain(|f, _| !["spend", "channel_spend"].contains(&f.as_str()));
        }
        assert_eq!(now, was, "{when}");
        let (state, account) = (&files.iter().find(|(f, _)| f == "state.json").unwrap().1, &files.iter().find(|(f, _)| f == "account.json").unwrap().1);
        assert_eq!(json(&read(&at, "state.json")), json(state), "{when}");
        assert_eq!(json(&read(&at, "account.json")), json(account), "{when}");
        d.restart().await;
    }
}

/// A host called `name`, worker `id`, that others can link to, run by `exe`,
/// with its address. Its chats find a stand-in `claude`.
async fn host(exe: &Path, id: &str, name: &str, extra: &[(&str, &str)]) -> (Daemon, String) {
    let home = tempfile::tempdir().unwrap();
    std::fs::write(home.path().join("link.json"), json!({ "central": null, "worker": { "id": id, "name": name, "enabled": false } }).to_string()).unwrap();
    let port = free_port();
    std::fs::write(home.path().join("mobile.json"), format!(r#"{{ "enabled": true, "port": {port} }}"#)).unwrap();
    // Each at an address of its own: a host links to none of its own.
    let at = if id == CENTRAL_ID { "127.0.0.1" } else { "::1" };
    let env = env_of(home.path(), &[&[("MOONLET_MOBILE_ADDRS", at), ("MOONLET_WORKER_PING_MS", "200")], extra].concat());
    let d = Daemon::start_from(exe, home, &borrowed(&env)).await;
    let addr = if id == CENTRAL_ID { format!("{at}:{port}") } else { format!("[{at}]:{port}") };
    listening_again(&d, &addr).await;
    (d, addr)
}

/// Makes `central`, at `addr`, the central host of `d`, and waits until each
/// knows the other.
async fn link(d: &Daemon, central: &Daemon, addr: &str, name: &str) {
    let p: MobilePairing = central.call("mobile.pair_start", json!({ "kind": "desktop" })).await;
    let token = moonlet_link::tailnet::pair(&[addr.to_string()], &p.code, name, DeviceKind::Desktop).await.unwrap().token;
    let _: Value = d.call("link.set", json!({ "central": { "name": "studio-mini", "addrs": [addr], "token": token } })).await;
    in_step(d, central).await;
}

/// Waits until a name given to a new section on each host reached the other:
/// all that was written before it did too.
async fn in_step(a: &Daemon, b: &Daemon) {
    for (from, to) in [(a, b), (b, a)] {
        let ws: Vec<Value> = from.call("workspace.list", json!({})).await;
        let made: Value = from.call("section.create", json!({ "workspace_id": ws[0]["id"], "name": "In step" })).await;
        within(SOON, "a section on the other host", || async { read(to.home.path(), "account.json").contains(made["id"].as_str().unwrap()) }).await;
    }
}

/// The reply to `method` asked over connection `s`, as it came.
async fn ask(s: &mut tokio::net::TcpStream, id: u64, method: &str, params: Value) -> String {
    use moonlet_proto::{Frame, Message, read_frame, write_frame};
    write_frame(s, &Frame::Json(Message::Request { id, method: method.into(), params })).await.unwrap();
    loop {
        let frame = tokio::time::timeout(SOON, read_frame(s)).await.expect("no reply").unwrap().expect("the connection ended");
        if let Frame::Json(m @ Message::Response { .. }) = frame {
            return format!("{m:?}");
        }
    }
}

async fn hire(d: &Daemon, name: &str) -> Value {
    let ws: Vec<Value> = d.call("workspace.list", json!({})).await;
    let t: Value = d.call("team.hire", json!({ "workspace": ws[0]["id"], "name": name, "role": "Reviewer", "instructions": "" })).await;
    let _: Value = d.call("team.update", json!({ "id": t["id"], "connectors": ["linear"], "routines": [{ "id": "", "name": "Stand-up", "on": true, "when": { "kind": "schedule", "at": "9:00" }, "text": "Say what you do." }] })).await;
    let _: Value = d.call("team.chat", json!({ "id": t["id"] })).await;
    t
}

/// X127 (the lock): two linked Macs, each with a teammate of its own, are
/// updated from 0.2.16 one after the other, the central host first or last,
/// and then change which of them is the central host: no teammate asks,
/// waits or stops being its host's own, and neither writes of it.
#[tokio::test]
async fn two_linked_macs_keep_their_teams_through_the_update_and_a_change_of_central_host() {
    for central_first in [true, false] {
        let (mut mini, mini_at) = host(&old(), CENTRAL_ID, "studio-mini", &[]).await;
        let (mut book, book_at) = host(&old(), BOOK, "Alex's MacBook Pro", &[]).await;
        hire(&mini, "Noa").await;
        hire(&book, "Mira").await;
        link(&book, &mini, &mini_at, "Alex's MacBook Pro").await;
        let before = [team(&mini).await, team(&book).await];
        assert_eq!([before[0].len(), before[1].len()], [1, 1]);

        for update_central in [central_first, !central_first] {
            let d = if update_central { &mut mini } else { &mut book };
            d.exe = NEW.into();
            d.restart().await;
            listening_again(&mini, &mini_at).await;
            in_step(&book, &mini).await;
            let when = format!("central first: {central_first}, updated now: {update_central}");
            same_team(&mini, &before[0], &when).await;
            same_team(&book, &before[1], &when).await;
        }
        let _: Value = book.call("link.set", json!({ "central": null })).await;
        link(&mini, &book, &book_at, "studio-mini").await;
        for d in [&mut mini, &mut book] {
            d.restart().await;
        }
        listening_again(&book, &book_at).await;
        in_step(&mini, &book).await;
        same_team(&mini, &before[0], "the MacBook is the central host").await;
        same_team(&book, &before[1], "the MacBook is the central host").await;
        for d in [&mini, &book] {
            assert_eq!(team_sync_in(d.home.path()), Vec::<String>::new());
            // Each still answers in its chat.
            let t = &team(d).await[0];
            let chat = t["chat"].as_u64().unwrap();
            let _: Value = d.call("chat.send", json!({ "id": chat, "text": "Hello" })).await;
            Agent::of(d.home.path(), chat).await;
        }
    }
}

/// The `git.toml` 0.2.16 wrote with every archive setting at the value that
/// removes the most.
const WIDE: &str = r#"branch_prefix = "moonlet/"
start_from = "local"
archive_worktree = "remove"
archive_branch = "always"
delete_remote_branch = true
warn_unpushed = false
stage_all = true
draft_prs = false
fetch_minutes = 5
fast_forward_base = false
archive_on_merge = true
archive_on_close = true
auto_fix_prs = false
"#;
/// And with a kept folder and branch.
const KEEP: &str = r#"branch_prefix = "moonlet/"
start_from = "local"
archive_worktree = "keep"
archive_branch = "keep"
delete_remote_branch = false
warn_unpushed = true
stage_all = true
draft_prs = false
fetch_minutes = 5
fast_forward_base = false
archive_on_merge = false
archive_on_close = false
auto_fix_prs = false
"#;

/// X55: three linked Macs with a `git.toml` as 0.2.16 wrote it are updated.
/// The central host's removes the most, one is the defaults, one keeps all:
/// each goes on by its own, also after a restart, until the user sets a
/// field on the central host, which then counts on every Mac.
#[tokio::test]
async fn each_mac_archives_as_its_own_git_toml_says_after_the_update_from_0_2_16() {
    let (mini, addr) = host(&old(), CENTRAL_ID, "studio-mini", &[]).await;
    let (book, _) = host(&old(), BOOK, "Alex's MacBook Pro", &[]).await;
    let (air, _) = host(&old(), AIR, "Alex's MacBook Air", &[]).await;
    link(&book, &mini, &addr, "Alex's MacBook Pro").await;
    link(&air, &mini, &addr, "Alex's MacBook Air").await;
    let mut macs = [mini, book, air];
    for (d, own) in macs.iter_mut().zip([Some(WIDE), None, Some(KEEP)]) {
        d.stop();
        d.exe = NEW.into();
        if let Some(own) = own {
            std::fs::write(d.home.path().join("git.toml"), own).unwrap();
        }
    }
    let archiving = async |d: &Daemon| {
        let g: Value = d.call("git.settings", json!({})).await;
        ["archive_worktree", "archive_branch", "delete_remote_branch", "warn_unpushed", "archive_on_merge", "archive_on_close"].map(|f| g[f].clone())
    };
    let wide = json!(["remove", "always", true, false, true, true]);
    for when in ["the update", "a restart"] {
        for d in &mut macs {
            d.restart().await;
        }
        listening_again(&macs[0], &addr).await;
        for d in &macs[1..] {
            in_step(d, &macs[0]).await;
        }
        for (d, own) in macs.iter().zip([wide.clone(), json!(["remove", "merged", false, true, false, false]), json!(["keep", "keep", false, true, false, false])]) {
            assert_eq!(json!(archiving(d).await), own, "{when}");
        }
    }
    let _: Value = macs[0].call("git.set_settings", json!({ "archive_on_merge": true })).await;
    for d in &macs[1..] {
        in_step(d, &macs[0]).await;
    }
    for (d, now) in macs.iter().zip([wide, json!(["remove", "merged", false, true, true, false]), json!(["keep", "keep", false, true, true, false])]) {
        assert_eq!(json!(archiving(d).await), now);
    }
}

/// X127 (the lock): team sync is turned on by nobody: the app, the CLI, also
/// one told otherwise in its own shell, a phone, a paired Mac or a linked one.
/// Off is taken and changes nothing. The list the app's row reads says that
/// it is not available, also with the switch on in the account's log.
#[tokio::test]
async fn nobody_turns_team_sync_on_while_it_is_locked() {
    let (mut mini, addr) = host(Path::new(NEW), CENTRAL_ID, "studio-mini", &[]).await;
    let ws: Vec<Value> = mini.call("workspace.list", json!({})).await;
    let ws = ws[0]["id"].as_str().unwrap().to_string();
    let on = json!({ "workspace": ws, "enabled": true });
    let refused = |e: String| assert!(e.contains("Team sync is not available yet"), "{e}");
    refused(mini.try_call("team.set_sync", on.clone()).await.unwrap_err());
    refused(Client::connect(&mini.socket, "moonlet-cli").await.unwrap().request::<_, Value>("team.set_sync", on.clone()).await.unwrap_err().to_string());
    for (kind, client) in [(DeviceKind::Phone, "moonlet-mobile"), (DeviceKind::Desktop, "moonlet-app")] {
        let p: MobilePairing = mini.call("mobile.pair_start", json!({ "kind": kind })).await;
        let token = moonlet_link::tailnet::pair(&[addr.clone()], &p.code, "Alex's", kind).await.unwrap().token;
        let mut s = raw(&addr, &token, client).await;
        refused(ask(&mut s, 1, "team.set_sync", on.clone()).await);
    }
    let cli = Path::new(NEW).with_file_name("moonlet");
    let out = std::process::Command::new(cli).args(["rpc", "team.set_sync", &on.to_string()]).envs([("MOONLET_SOCK", mini.socket.as_os_str()), ("MOONLET_HOME", mini.home.path().as_os_str()), ("MOONLET_TEST_TEAM_SYNC", "1".as_ref())]).output().unwrap();
    assert!(!out.status.success());
    refused(String::from_utf8_lossy(&out.stderr).into_owned());

    write_into_own_log(&mut mini, "team_sync", &ws, "enabled", json!(true)).await;
    let log = read(mini.home.path(), "account.json");
    let _: Value = mini.call("team.set_sync", json!({ "workspace": ws, "enabled": false })).await;
    assert_eq!(read(mini.home.path(), "account.json"), log);
    let list: Value = mini.call("team.wiki", json!({ "workspace": ws })).await;
    assert_eq!((&list["team_sync"], &list["team_sync_available"]), (&json!(false), &json!(false)));
}

/// X127 (the lock), X148: a routine an agent sets up, changes or deletes,
/// at once from a session or allowed by the user from the teammate's own
/// chat, is its Mac's own, numbered there, and the account log says nothing
/// of it.
#[tokio::test]
async fn a_routine_an_agent_sets_up_says_nothing_of_the_team_on_the_account_log() {
    let (mut d, _) = host(Path::new(NEW), CENTRAL_ID, "studio-mini", &[]).await;
    let at = d.home.path().canonicalize().unwrap();
    repo(&at.join("jaunt"));
    let project: Value = d.call("project.add", json!({ "path": at.join("jaunt") })).await;
    let ws: Vec<Value> = d.call("workspace.list", json!({})).await;
    let mira: Value = d.call("team.hire", json!({ "workspace": ws[0]["id"], "name": "Mira", "role": "Reviewer" })).await;
    let session: Value = d.call("session.create", json!({ "project_id": project["id"], "name": "Search" })).await;
    let chat: Value = d.call("terminal.create", json!({ "cwd": session["path"], "session_id": session["id"], "kind": "agent", "agent": "claude", "chat": true })).await;
    let of_session = Agent::of(&at, chat["id"].as_u64().unwrap()).await;
    let chat: Value = d.call("team.chat", json!({ "id": mira["id"] })).await;
    let miras = Agent::of(&at, chat["chat"].as_u64().unwrap()).await;
    let routine = |id: &str, name: &str, at: &str| json!({ "id": "", "routine": { "id": id, "name": name, "on": true, "when": { "kind": "schedule", "at": at }, "text": "Say what you do." } });
    let asks = |agent: &Agent, changes: Value| json!({ "terminal": agent.terminal, "token": agent.token, "teammate": "Mira", "changes": changes });

    for changes in [routine("", "Stand-up", "9:00"), routine("", "Retro", "16:00"), routine("r1", "Stand-up", "10:00"), json!({ "id": "", "delete_routine": "r2" })] {
        let done = of_session.calls("team.set", asks(&of_session, changes)).await.unwrap();
        assert_eq!(done["ask"], Value::Null);
    }
    let waits = miras.calls("team.set", asks(&miras, routine("", "Triage", "11:00"))).await.unwrap();
    let _: Value = d.call("team.settings_answer", json!({ "id": waits["ask"]["id"], "allow": true })).await;

    for when in ["as set up", "after a restart"] {
        let set_up: Vec<(Value, Value, Value)> = team(&d).await[0]["routines"].as_array().unwrap().iter().map(|r| (r["id"].clone(), r["name"].clone(), r["when"]["at"].clone())).collect();
        assert_eq!(set_up, [(json!("r1"), json!("Stand-up"), json!("10:00")), (json!("r3"), json!("Triage"), json!("11:00"))], "{when}");
        assert_eq!(team_sync_in(&at), Vec::<String>::new(), "{when}");
        d.restart().await;
    }
}

/// X127 (the lock), X145: a message that names nobody goes to whom the user
/// last talked with as without team sync, also with the switch on in the
/// account's log: it wakes that teammate, waits while it is paused, and ends
/// with it. The channel says nothing of a home, and the log gains nothing.
#[tokio::test]
async fn a_message_naming_nobody_goes_on_as_without_team_sync_while_it_is_locked() {
    let (mut d, _) = host(Path::new(NEW), CENTRAL_ID, "studio-mini", &[]).await;
    let ws: Vec<Value> = d.call("workspace.list", json!({})).await;
    let ws = ws[0]["id"].as_str().unwrap().to_string();
    write_into_own_log(&mut d, "team_sync", &ws, "enabled", json!(true)).await;
    let at = d.home.path().to_path_buf();
    let mira: Value = d.call("team.hire", json!({ "workspace": ws, "name": "Mira", "role": "Reviewer" })).await;
    let noa: Value = d.call("team.hire", json!({ "workspace": ws, "name": "Noa", "role": "QA" })).await;
    let c: Value = d.call("channel.create", json!({ "workspace": ws, "name": "Board search", "projects": [], "teammates": [mira["id"], noa["id"]] })).await;
    let post = async |text: &str| d.call::<Value>("channel.post", json!({ "id": c["id"], "text": text })).await;
    let chats = async || {
        let all: Vec<Value> = d.call("terminal.list", json!({})).await;
        all.into_iter().filter(|t| t["chat"] == json!(true)).map(|t| (t["title"].as_str().unwrap().to_string(), t["id"].clone())).collect::<Vec<_>>()
    };

    post("@Mira is it up?").await;
    let miras = chats().await;
    assert_eq!(miras.iter().map(|(title, _)| title.as_str()).collect::<Vec<_>>(), ["Mira · #board-search"]);
    let heard = async |text: &str| d.call::<Value>("chat.state", json!({ "id": miras[0].1 })).await.to_string().contains(text);
    post("Does it filter by owner?").await;
    assert!(heard("Does it filter by owner?").await);
    let rows: Vec<Value> = d.call("channel.list", json!({})).await;
    assert_eq!(rows[0]["follow_up"], json!([mira["id"]]));
    for paused in [true, false] {
        if !paused {
            assert!(!heard("And by state?").await);
        }
        let _: Value = d.call("team.update", json!({ "id": mira["id"], "paused": paused })).await;
        if paused {
            post("And by state?").await;
        }
    }
    assert!(heard("And by state?").await);
    let _: Value = d.call("team.let_go", json!({ "id": mira["id"] })).await;
    post("Anyone there?").await;

    let posts: Vec<Value> = d.call("channel.read", json!({ "id": c["id"] })).await;
    let says: Vec<&str> = posts.iter().filter(|p| p["kind"] == json!("system")).map(|p| p["text"].as_str().unwrap()).collect();
    assert_eq!(says, ["Mira was let go and left the channel."]);
    assert_eq!(chats().await.iter().map(|(title, _)| title.as_str()).collect::<Vec<_>>(), ["Noa · #board-search"]);
    assert_eq!(team_sync_in(&at), ["team_sync.enabled"]);
}

/// The folders of teammates in `d`'s home, by id.
fn folders(d: &Daemon) -> Vec<String> {
    let all = std::fs::read_dir(d.home.path().join("team")).into_iter().flatten().flatten();
    all.map(|e| e.file_name().to_string_lossy().into_owned()).filter(|n| !n.starts_with('.')).collect()
}

/// X127 (the lock): a teammate's folder goes neither way between a host team
/// sync can be used on and one it is locked on, whichever of them is the
/// central host, with the switch on in the log both hold. The locked one
/// refuses an offer and a fetch as of a kind it doesn't know.
#[tokio::test]
async fn a_teammates_folder_goes_neither_way_with_a_host_team_sync_is_locked_on() {
    let quick = [("MOONLET_TEST_TEAM_WATCH_MS", "200"), ("MOONLET_TEST_WIKI_EVERY_MS", "200"), ("MOONLET_TEST_WIKI_GAP_MS", "0")];
    let unlocked = [&quick[..], &[TEAM_SYNC]].concat();
    for central_locked in [true, false] {
        let (of_mini, of_book) = if central_locked { (&quick[..], &unlocked[..]) } else { (&unlocked[..], &quick[..]) };
        let (mut mini, addr) = host(Path::new(NEW), CENTRAL_ID, "studio-mini", of_mini).await;
        let (book, _) = host(Path::new(NEW), BOOK, "Alex's MacBook Pro", of_book).await;
        let ws: Vec<Value> = mini.call("workspace.list", json!({})).await;
        let ws = ws[0]["id"].as_str().unwrap().to_string();
        let (noa, mira) = (hire(&mini, "Noa").await, hire(&book, "Mira").await);
        write_into_own_log(&mut mini, "team_sync", &ws, "enabled", json!(true)).await;
        listening_again(&mini, &addr).await;
        link(&book, &mini, &addr, "Alex's MacBook Pro").await;
        for (d, t) in [(&mini, &noa), (&book, &mira)] {
            std::fs::write(d.home.path().join("team").join(t["id"].as_str().unwrap()).join("memory/MEMORY.md"), "- Prefers short PRs.\n").unwrap();
        }
        in_step(&book, &mini).await;
        let (open, locked) = if central_locked { (&book, &mini) } else { (&mini, &book) };
        // The one that can offers or keeps its own by now.
        within(SOON, "a store of team folders", || async { open.home.path().join("team/.store/team").exists() }).await;
        tokio::time::sleep(Duration::from_secs(3)).await;
        assert_eq!(folders(&mini), [noa["id"].as_str().unwrap()], "central locked: {central_locked}");
        assert_eq!(folders(&book), [mira["id"].as_str().unwrap()], "central locked: {central_locked}");
        assert!(!locked.home.path().join("team/.store/team").exists());
        assert_eq!(team(locked).await.len(), 1);
        if central_locked {
            let p: MobilePairing = mini.call("mobile.pair_start", json!({ "kind": "desktop" })).await;
            let token = moonlet_link::tailnet::pair(&[addr.clone()], &p.code, "Alex's MacBook Air", DeviceKind::Desktop).await.unwrap().token;
            let mut air = raw_linked(&addr, &token, AIR, "moonletd-worker").await;
            ask(&mut air, 1, "worker.register", registration(AIR, "Alex's MacBook Air")).await;
            for (method, params) in [("folder.offer", json!({ "kind": "team", "workspace": ws, "size": 10, "transfer": 1 })), ("folder.fetch", json!({ "kind": "team", "workspace": ws, "transfer": 0x8000_0001u32 }))] {
                let reply = ask(&mut air, 2, method, params).await;
                assert!(reply.contains("invalid_params") && reply.contains("no synced folder of that kind"), "{method}: {reply}");
            }
            let purge = json!({ "kind": "team", "workspace": ws, "path": format!("{}/memory/MEMORY.md", noa["id"].as_str().unwrap()) });
            assert!(mini.try_call("team.purge_folder", purge).await.unwrap_err().contains("no synced folder team"));
        }
    }
}
