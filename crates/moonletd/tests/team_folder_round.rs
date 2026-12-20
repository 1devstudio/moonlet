//! X127 Step 2 (7b) end to end: a teammate's folder goes round the
//! central host `studio-mini` and two Macs, as the wiki does in
//! wiki_round.rs. The teammate's home is the MacBook. Every wait is for a
//! condition, never for a fixed time.

mod common;

use std::path::PathBuf;
use std::time::Duration;

use common::*;
use moonlet_proto::methods::{DeviceKind, MobilePairing};
use moonlet_proto::types::Teammate;
use serde_json::{Value, json};

const BOOK: &str = "7d3f1c2a-5b8e-4e61-9a0f-2c4d6e8b1f37";
const AIR: &str = "0b9e4f61-2a7c-4d3e-8f15-6c2a9d0e7b48";
const MINI: &str = "0f6c2a9e-9d2b-4f5e-8f1a-2b3c4d5e6f70";
const FAST: &[(&str, &str)] = &[("MOONLET_TEST_TEAM_WATCH_MS", "200"), ("MOONLET_TEST_WIKI_EVERY_MS", "200"), ("MOONLET_TEST_WIKI_GAP_MS", "0")];
const SLOW: &[(&str, &str)] = &[("MOONLET_TEST_TEAM_WATCH_MS", "600000"), ("MOONLET_TEST_WIKI_EVERY_MS", "600000"), ("MOONLET_TEST_WIKI_GAP_MS", "0")];
const LONG: Duration = Duration::from_secs(30);
const PAST_TWO_CHECKS: Duration = Duration::from_millis(3_000);

async fn central(timers: &[(&'static str, &'static str)]) -> (Daemon, String) {
    for _ in 0..5 {
        let home = tempfile::tempdir().unwrap();
        let port = free_port();
        std::fs::write(home.path().join("mobile.json"), format!(r#"{{ "enabled": true, "port": {port} }}"#)).unwrap();
        std::fs::write(home.path().join("link.json"), json!({ "central": null, "worker": { "id": MINI, "name": "studio-mini", "enabled": false } }).to_string()).unwrap();
        let env: Vec<(&str, &str)> = [("MOONLET_MOBILE_ADDRS", "127.0.0.1"), ("MOONLET_WORKER_PING_MS", "200"), ("MOONLET_TEST_LOAD", "0.5")].into_iter().chain(timers.iter().copied()).collect();
        let d = Daemon::start(home, &env).await;
        let addr = format!("127.0.0.1:{port}");
        for _ in 0..40 {
            let st: Value = d.call("mobile.status", json!({})).await;
            if st["listening"].as_array().is_some_and(|l| l.contains(&json!(addr))) {
                return (d, addr);
            }
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
    }
    panic!("the central host never listened");
}

async fn mac(id: &str, name: &str, timers: &[(&'static str, &'static str)]) -> Daemon {
    let home = tempfile::tempdir().unwrap();
    std::fs::write(home.path().join("link.json"), json!({ "central": null, "worker": { "id": id, "name": name, "enabled": false } }).to_string()).unwrap();
    let env: Vec<(&str, &str)> = [("MOONLET_MOBILE_ADDRS", "127.0.0.2"), ("MOONLET_TEST_LOAD", "0.5")].into_iter().chain(timers.iter().copied()).collect();
    Daemon::start(home, &env).await
}

async fn link(mac: &Daemon, central: &Daemon, addr: &str, name: &str) {
    let p: MobilePairing = central.call("mobile.pair_start", json!({ "kind": "desktop" })).await;
    let token = moonlet_link::tailnet::pair(&[addr.to_string()], &p.code, name, DeviceKind::Desktop).await.unwrap().token;
    let _: Value = mac.call("link.set", json!({ "central": { "name": "studio-mini", "addrs": [addr], "token": token } })).await;
}

/// The central host and two Macs in one account with team sync on, and
/// teammate Mira hired on the MacBook, its home, listed on all three.
async fn account(timers: &[(&'static str, &'static str)]) -> (Daemon, Daemon, Daemon, Teammate) {
    let (mini, addr) = central(timers).await;
    let book = mac(BOOK, "Alex's MacBook Pro", timers).await;
    let air = mac(AIR, "Alex's MacBook Air", timers).await;
    link(&book, &mini, &addr, "Alex's MacBook Pro").await;
    link(&air, &mini, &addr, "Alex's MacBook Air").await;
    for d in [&mini, &book, &air] {
        within(LONG, "every member known", || async {
            let rows: Vec<Value> = d.call("worker.settings", json!({})).await;
            rows.len() == 3
        })
        .await;
    }
    let ws: Vec<Value> = mini.call("workspace.list", json!({})).await;
    let ws = ws[0]["id"].as_str().unwrap().to_string();
    for d in [&book, &air] {
        within(LONG, "the workspace on every member", || async {
            let all: Vec<Value> = d.call("workspace.list", json!({})).await;
            all.iter().any(|w| w["id"] == json!(ws))
        })
        .await;
    }
    let _: Value = mini.call("team.set_sync", json!({ "workspace": ws, "enabled": true })).await;
    let mira: Teammate = book.call("team.hire", json!({ "workspace": ws, "name": "Mira", "role": "Reviewer", "instructions": "" })).await;
    for d in [&mini, &air] {
        within(LONG, "Mira listed with her home", || async {
            let team: Vec<Teammate> = d.call("team.list", json!({})).await;
            team.iter().any(|t| t.id == mira.id && t.home.as_deref() == Some(BOOK))
        })
        .await;
    }
    (mini, book, air, mira)
}

/// Mira's folder on host `d`.
fn folder(d: &Daemon, mira: &Teammate) -> PathBuf {
    d.home.path().join("team").join(&mira.id)
}

fn text(d: &Daemon, mira: &Teammate, path: &str) -> Option<String> {
    std::fs::read_to_string(folder(d, mira).join(path)).ok()
}

fn put(d: &Daemon, mira: &Teammate, path: &str, text: &str) {
    let file = folder(d, mira).join(path);
    std::fs::create_dir_all(file.parent().unwrap()).unwrap();
    std::fs::write(file, text).unwrap();
}

/// The copies set aside in Mira's folder on `d`.
fn set_asides(d: &Daemon, mira: &Teammate) -> Vec<String> {
    let mut names: Vec<String> = std::fs::read_dir(folder(d, mira).join("conflicts"))
        .into_iter()
        .flatten()
        .flatten()
        .map(|e| e.file_name().to_string_lossy().into_owned())
        .filter(|name| name.ends_with(".md"))
        .collect();
    names.sort();
    names
}

/// The marker line at the top of a file with a copy set aside, as X142 7a
/// words it for a teammate's folder.
fn marker(copy: &str) -> String {
    format!("> **Changed on two hosts.** The other version is in `conflicts/{copy}` in this teammate's folder. Keep what you want from it here, then delete this line.\n")
}

/// X127 7b: `MEMORY.md` and a note written on Mira's home reach the
/// central host and the Air. A `.claude/settings.json` planted in her
/// folder on the MacBook never leaves it, however long the others wait,
/// and her Memory tab there lists it as not synced.
#[tokio::test]
async fn a_teammates_memory_and_notes_go_round_and_nothing_off_its_list_leaves_its_mac() {
    let (mini, book, air, mira) = account(FAST).await;
    put(&book, &mira, ".claude/settings.json", "{\"permissions\":{\"allow\":[\"Bash\"]}}\n");
    put(&book, &mira, "memory/MEMORY.md", "- Prefers short PRs.\n");
    put(&book, &mira, "notes/releases.md", "# Releases\nTag on Fridays.\n");
    for (d, host) in [(&mini, "the central host"), (&air, "the Air")] {
        within(LONG, &format!("MEMORY.md and the note on {host}"), || async {
            text(d, &mira, "memory/MEMORY.md").as_deref() == Some("- Prefers short PRs.\n") && text(d, &mira, "notes/releases.md").as_deref() == Some("# Releases\nTag on Fridays.\n")
        })
        .await;
    }
    tokio::time::sleep(PAST_TWO_CHECKS).await;
    for d in [&mini, &air] {
        assert!(!folder(d, &mira).join(".claude").exists(), "nothing of .claude/ left the MacBook");
    }
    let overview: Value = book.call("team.memory", json!({ "id": mira.id })).await;
    assert_eq!(overview["not_synced"], json!([".claude/"]));
}

/// X127 7b: the Air is asleep (its daemon stopped, as in team_round.rs)
/// while the MacBook, Mira's home, writes a note and changes her
/// `MEMORY.md`, and `MEMORY.md` is changed on the Air's disk too. As the
/// Air wakes, with every timer ten minutes away, it catches up: the note
/// is there, and `MEMORY.md` ends the same on all three hosts, with the
/// other version set aside in her folder's `conflicts/` and the marker
/// line at its top, on the MacBook from its next round.
#[tokio::test]
async fn a_mac_asleep_through_changes_catches_up_on_wake_and_memory_md_changed_on_two_is_set_aside() {
    let (mini, book, mut air, mira) = account(SLOW).await;
    put(&book, &mira, "memory/MEMORY.md", "- Prefers short PRs.\n");
    within(LONG, "MEMORY.md on the Air", || async { text(&air, &mira, "memory/MEMORY.md").is_some() }).await;

    air.stop();
    let (from_book, from_air) = ("- Prefers short PRs.\n- Reviews before noon.\n", "- Prefers short PRs.\n- Asks before merging.\n");
    put(&book, &mira, "notes/releases.md", "# Releases\nTag on Fridays.\n");
    put(&book, &mira, "memory/MEMORY.md", from_book);
    within(LONG, "the MacBook's changes on the central host", || async {
        text(&mini, &mira, "memory/MEMORY.md").as_deref() == Some(from_book) && text(&mini, &mira, "notes/releases.md").is_some()
    })
    .await;
    put(&air, &mira, "memory/MEMORY.md", from_air);

    air.restart().await;
    within(LONG, "the note on the Air after its wake", || async { text(&air, &mira, "notes/releases.md").as_deref() == Some("# Releases\nTag on Fridays.\n") }).await;
    // The MacBook's next round, which its ten-minute timer would start,
    // started here by a change of its own.
    put(&book, &mira, "notes/after.md", "# After\n");
    within(LONG, "the MacBook's next round on the central host", || async { text(&mini, &mira, "notes/after.md").is_some() }).await;
    let hosts = [&mini, &book, &air];
    let settled = || {
        let copies: Vec<Vec<String>> = hosts.iter().map(|d| set_asides(d, &mira)).collect();
        let texts: Vec<Option<String>> = hosts.iter().map(|d| text(d, &mira, "memory/MEMORY.md")).collect();
        (copies, texts)
    };
    within(LONG, "one copy and one marked MEMORY.md on every host", || async {
        let (copies, texts) = settled();
        copies.iter().all(|c| c.len() == 1 && *c == copies[0]) && texts.iter().all(|t| t.is_some() && *t == texts[0] && t.as_deref().unwrap().starts_with(&marker(&copies[0][0])))
    })
    .await;
    let (copies, texts) = settled();
    let copy = &copies[0][0];
    let won = texts[0].as_deref().unwrap().strip_prefix(&marker(copy)).unwrap();
    assert!(won == from_book || won == from_air, "{won}");
    let lost = if won == from_book { from_air } else { from_book };
    for d in hosts {
        assert_eq!(std::fs::read_to_string(folder(d, &mira).join("conflicts").join(copy)).unwrap(), lost);
    }
}

/// A `TZ` that puts this moment at `at_s` seconds past local midnight,
/// with how far east of UTC it is: what moves a daemon's night hour, as
/// the wiki's tests have no hook for it.
fn tz_at(at_s: i64) -> (String, i64) {
    let now_s = (now_ms() / 1000) as i64;
    let east = (at_s - now_s.rem_euclid(86_400) + 43_200).rem_euclid(86_400) - 43_200;
    // POSIX counts west of UTC.
    let (sign, west) = if east > 0 { ('-', east) } else { ('+', -east) };
    (format!("MLT{sign}{}:{:02}:{:02}", west / 3600, west / 60 % 60, west % 60), east)
}

/// X127 7c: the central host's night rebuilds the workspace's `TEAM.md`
/// from the `TEAM:` lines of Mira's and Ava's logs of the day before,
/// written on their homes, the MacBook and the Air, and keeps the night's
/// copy of Mira's `MEMORY.md`. Both reach both members. The night hour is
/// moved by restarting the central host with a `TZ` that puts it just past
/// three; until then every daemon's is the afternoon.
#[tokio::test]
async fn the_central_hosts_night_rebuilds_team_md_from_both_members_logs_and_it_reaches_both() {
    let afternoon: &'static str = Box::leak(tz_at(15 * 3600).0.into_boxed_str());
    let timers: Vec<(&'static str, &'static str)> = FAST.iter().copied().chain([("TZ", afternoon)]).collect();
    let (mut mini, book, air, mira) = account(&timers).await;
    let ws = mira.workspace.clone();
    let ava: Teammate = air.call("team.hire", json!({ "workspace": ws, "name": "Ava", "role": "Writer", "instructions": "" })).await;
    within(LONG, "Ava listed with her home on the central host", || async {
        let team: Vec<Teammate> = mini.call("team.list", json!({})).await;
        team.iter().any(|t| t.id == ava.id && t.home.as_deref() == Some(AIR))
    })
    .await;
    // Three o'clock is a few seconds after the restart below.
    let (night, east) = tz_at(3 * 3600 + 5);
    let now = now_ms();
    let (today, yesterday) = (moonlet_core::routines::day(now, east), moonlet_core::routines::day(now - 86_400_000, east));
    put(&book, &mira, "memory/MEMORY.md", "- Prefers short PRs.\n");
    put(&book, &mira, &format!("memory/log/{yesterday}.md"), "Shipped ACME-187.\nTEAM: Staging is staging.acme.test\n");
    put(&air, &ava, &format!("memory/log/{yesterday}.md"), "TEAM: Deploys need two reviews\n");
    within(LONG, "both logs on the central host", || async {
        text(&mini, &mira, &format!("memory/log/{yesterday}.md")).is_some() && text(&mini, &ava, &format!("memory/log/{yesterday}.md")).is_some()
    })
    .await;
    mini.env.retain(|(k, _)| k != "TZ");
    mini.env.push(("TZ".into(), night));
    mini.restart().await;
    let team_md = |d: &Daemon| std::fs::read_to_string(d.home.path().join("team/.shared").join(&ws).join("TEAM.md")).ok();
    let want = "- Staging is staging.acme.test (from Mira)\n- Deploys need two reviews (from Ava)\n";
    for (d, host) in [(&book, "the MacBook"), (&air, "the Air")] {
        within(LONG, &format!("the night's TEAM.md and Mira's night copy on {host}"), || async {
            team_md(d).as_deref() == Some(want) && text(d, &mira, &format!("memory/history/{today}/MEMORY.md")).as_deref() == Some("- Prefers short PRs.\n")
        })
        .await;
    }
    assert_eq!(team_md(&mini).as_deref(), Some(want));
}

/// X127: the central host is the one whose link names no central host.
/// The MacBook, on its own, turns team sync on and hires Mira; then it is
/// linked to a central host it cannot reach, so no central host has named
/// it yet. Its night, twenty seconds later, rebuilds no `TEAM.md` and keeps
/// no history, and it cannot turn team sync on for another workspace.
#[tokio::test]
async fn a_host_that_turned_team_sync_on_alone_makes_no_central_night_once_linked_to_a_central_host_it_cannot_reach() {
    let (tz, east) = tz_at(3 * 3600 - 20);
    let tz: &'static str = Box::leak(tz.into_boxed_str());
    let timers: Vec<(&'static str, &'static str)> = FAST.iter().copied().chain([("TZ", tz)]).collect();
    let started = now_ms();
    let book = mac(BOOK, "Alex's MacBook Pro", &timers).await;
    let ws: Vec<Value> = book.call("workspace.list", json!({})).await;
    let ws = ws[0]["id"].as_str().unwrap().to_string();
    let _: Value = book.call("team.set_sync", json!({ "workspace": ws, "enabled": true })).await;
    let mira: Teammate = book.call("team.hire", json!({ "workspace": ws, "name": "Mira", "role": "Reviewer", "instructions": "" })).await;
    let night_at = started + 20_000;
    let (today, yesterday) = (moonlet_core::routines::day(night_at, east), moonlet_core::routines::day(night_at - 86_400_000, east));
    let shared = book.home.path().join("team/.shared").join(&ws);
    std::fs::create_dir_all(&shared).unwrap();
    std::fs::write(shared.join("TEAM.md"), "# Team\n").unwrap();
    put(&book, &mira, &format!("memory/log/{yesterday}.md"), "TEAM: Staging is staging.acme.test\n");
    let nowhere = format!("127.0.0.1:{}", free_port());
    let _: Value = book.call("link.set", json!({ "central": { "name": "studio-mini", "addrs": [nowhere], "token": "0".repeat(64) } })).await;
    let lab: Value = book.call("workspace.create", json!({ "name": "Lab", "color": "blue" })).await;
    let refused = book.try_call("team.set_sync", json!({ "workspace": lab["id"], "enabled": true })).await.unwrap_err();
    assert!(refused.contains("only the central host turns team sync on or off"), "{refused}");
    assert!(now_ms() < night_at, "set up before three");
    tokio::time::sleep(Duration::from_millis(night_at - now_ms()) + PAST_TWO_CHECKS).await;
    assert_eq!(std::fs::read_to_string(shared.join("TEAM.md")).unwrap(), "# Team\n", "no TEAM.md rebuilt");
    assert!(!shared.join("history").join(&today).join("TEAM.md").exists(), "no TEAM.md night kept");
    assert!(!folder(&book, &mira).join("memory/history").join(&today).exists(), "no MEMORY.md night kept");
}
