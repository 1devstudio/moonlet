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
/// Speeds up the team watch and the folder rounds to every 200 ms.
const ROUNDS_EVERY_200_MS: &[(&str, &str)] = &[("MOONLET_TEST_TEAM_WATCH_MS", "200"), ("MOONLET_TEST_WIKI_EVERY_MS", "200"), ("MOONLET_TEST_WIKI_GAP_MS", "0")];
const SLOW: &[(&str, &str)] = &[("MOONLET_TEST_TEAM_WATCH_MS", "600000"), ("MOONLET_TEST_WIKI_EVERY_MS", "600000"), ("MOONLET_TEST_WIKI_GAP_MS", "0")];
/// The most a change may take to go round every host.
const GOES_ROUND_WITHIN: Duration = Duration::from_secs(30);
/// Long enough for the next rounds and team watches, each every 200 ms,
/// to have run: the wait before checking that something did not happen.
const PAST_THE_NEXT_ROUNDS: Duration = Duration::from_millis(3_000);

async fn mac(id: &str, name: &str, timers: &[(&'static str, &'static str)]) -> Daemon {
    let home = tempfile::tempdir().unwrap();
    std::fs::write(home.path().join("link.json"), json!({ "central": null, "worker": { "id": id, "name": name, "enabled": false } }).to_string()).unwrap();
    let env: Vec<(&str, &str)> = [("MOONLET_MOBILE_ADDRS", "127.0.0.2"), ("MOONLET_TEST_LOAD", "0.5"), TEAM_SYNC].into_iter().chain(timers.iter().copied()).collect();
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
    let env: Vec<(&str, &str)> = [("MOONLET_TEST_LOAD", "0.5"), TEAM_SYNC].into_iter().chain(timers.iter().copied()).collect();
    let (mini, addr) = central(&env).await;
    let book = mac(BOOK, "Alex's MacBook Pro", timers).await;
    let air = mac(AIR, "Alex's MacBook Air", timers).await;
    link(&book, &mini, &addr, "Alex's MacBook Pro").await;
    link(&air, &mini, &addr, "Alex's MacBook Air").await;
    for d in [&mini, &book, &air] {
        within(GOES_ROUND_WITHIN, "every member known", || async {
            let rows: Vec<Value> = d.call("worker.settings", json!({})).await;
            rows.len() == 3
        })
        .await;
    }
    let ws: Vec<Value> = mini.call("workspace.list", json!({})).await;
    let ws = ws[0]["id"].as_str().unwrap().to_string();
    for d in [&book, &air] {
        within(GOES_ROUND_WITHIN, "the workspace on every member", || async {
            let all: Vec<Value> = d.call("workspace.list", json!({})).await;
            all.iter().any(|w| w["id"] == json!(ws))
        })
        .await;
    }
    let _: Value = mini.call("team.set_sync", json!({ "workspace": ws, "enabled": true })).await;
    let mira: Teammate = book.call("team.hire", json!({ "workspace": ws, "name": "Mira", "role": "Reviewer", "instructions": "" })).await;
    for d in [&mini, &air] {
        within(GOES_ROUND_WITHIN, "Mira listed with her home", || async {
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

/// How many offers of a round the central host `d` has answered, from its
/// log.
fn offers_answered(d: &Daemon) -> usize {
    std::fs::read_to_string(d.home.path().join("logs/moonletd.log")).unwrap_or_default().matches("method=\"folder.offer\"").count()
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
    let (mini, book, air, mira) = account(ROUNDS_EVERY_200_MS).await;
    put(&book, &mira, ".claude/settings.json", "{\"permissions\":{\"allow\":[\"Bash\"]}}\n");
    put(&book, &mira, "memory/MEMORY.md", "- Prefers short PRs.\n");
    put(&book, &mira, "notes/releases.md", "# Releases\nTag on Fridays.\n");
    for (d, host) in [(&mini, "the central host"), (&air, "the Air")] {
        within(GOES_ROUND_WITHIN, &format!("MEMORY.md and the note on {host}"), || async {
            text(d, &mira, "memory/MEMORY.md").as_deref() == Some("- Prefers short PRs.\n") && text(d, &mira, "notes/releases.md").as_deref() == Some("# Releases\nTag on Fridays.\n")
        })
        .await;
    }
    tokio::time::sleep(PAST_THE_NEXT_ROUNDS).await;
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
    let (mini, mut book, mut air, mira) = account(SLOW).await;
    // The rounds the hosts' start and links began are over, so none of
    // them carries what follows by chance.
    within(GOES_ROUND_WITHIN, "every round done", || async {
        let before = offers_answered(&mini);
        tokio::time::sleep(PAST_THE_NEXT_ROUNDS).await;
        offers_answered(&mini) == before
    })
    .await;
    // With every timer ten minutes away, a host's start begins the rounds
    // that bring the Air her MEMORY.md: the MacBook's sends it, as its
    // folder may be newer than its watch, and the Air's takes it.
    put(&book, &mira, "memory/MEMORY.md", "- Prefers short PRs.\n");
    book.restart().await;
    within(GOES_ROUND_WITHIN, "MEMORY.md on the central host", || async { text(&mini, &mira, "memory/MEMORY.md").is_some() }).await;
    air.restart().await;
    within(GOES_ROUND_WITHIN, "MEMORY.md on the Air", || async { text(&air, &mira, "memory/MEMORY.md").is_some() }).await;

    air.stop();
    let (from_book, from_air) = ("- Prefers short PRs.\n- Reviews before noon.\n", "- Prefers short PRs.\n- Asks before merging.\n");
    put(&book, &mira, "notes/releases.md", "# Releases\nTag on Fridays.\n");
    put(&book, &mira, "memory/MEMORY.md", from_book);
    within(GOES_ROUND_WITHIN, "the MacBook's changes on the central host", || async {
        text(&mini, &mira, "memory/MEMORY.md").as_deref() == Some(from_book) && text(&mini, &mira, "notes/releases.md").is_some()
    })
    .await;
    put(&air, &mira, "memory/MEMORY.md", from_air);

    air.restart().await;
    within(GOES_ROUND_WITHIN, "the note on the Air after its wake", || async { text(&air, &mira, "notes/releases.md").as_deref() == Some("# Releases\nTag on Fridays.\n") }).await;
    // The MacBook's next round, which its ten-minute timer would start,
    // started here by a change of its own.
    put(&book, &mira, "notes/after.md", "# After\n");
    within(GOES_ROUND_WITHIN, "the MacBook's next round on the central host", || async { text(&mini, &mira, "notes/after.md").is_some() }).await;
    let hosts = [&mini, &book, &air];
    let settled = || {
        let copies: Vec<Vec<String>> = hosts.iter().map(|d| set_asides(d, &mira)).collect();
        let texts: Vec<Option<String>> = hosts.iter().map(|d| text(d, &mira, "memory/MEMORY.md")).collect();
        (copies, texts)
    };
    within(GOES_ROUND_WITHIN, "one copy and one marked MEMORY.md on every host", || async {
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

/// X127 7c: the central host's night rebuilds the workspace's `TEAM.md`
/// from the `TEAM:` lines of Mira's and Ava's logs of the day before,
/// written on their homes, the MacBook and the Air, and keeps the night's
/// copy of Mira's `MEMORY.md`. Both reach both members. The night hour is
/// moved by restarting the central host with a `TZ` that puts it just past
/// three; until then every daemon's is one, before any night.
#[tokio::test]
async fn the_central_hosts_night_rebuilds_team_md_from_both_members_logs_and_it_reaches_both() {
    let before_three: &'static str = Box::leak(tz_at(3600).0.into_boxed_str());
    let timers: Vec<(&'static str, &'static str)> = ROUNDS_EVERY_200_MS.iter().copied().chain([("TZ", before_three)]).collect();
    let (mut mini, book, air, mira) = account(&timers).await;
    let ws = mira.workspace.clone();
    let ava: Teammate = air.call("team.hire", json!({ "workspace": ws, "name": "Ava", "role": "Writer", "instructions": "" })).await;
    within(GOES_ROUND_WITHIN, "Ava listed with her home on the central host", || async {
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
    within(GOES_ROUND_WITHIN, "both logs on the central host", || async {
        text(&mini, &mira, &format!("memory/log/{yesterday}.md")).is_some() && text(&mini, &ava, &format!("memory/log/{yesterday}.md")).is_some()
    })
    .await;
    mini.env.retain(|(k, _)| k != "TZ");
    mini.env.push(("TZ".into(), night));
    mini.restart().await;
    let team_md = |d: &Daemon| std::fs::read_to_string(d.home.path().join("team/.shared").join(&ws).join("TEAM.md")).ok();
    let want = "- Staging is staging.acme.test (from Mira)\n- Deploys need two reviews (from Ava)\n";
    for (d, host) in [(&book, "the MacBook"), (&air, "the Air")] {
        within(GOES_ROUND_WITHIN, &format!("the night's TEAM.md and Mira's night copy on {host}"), || async {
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
    let timers: Vec<(&'static str, &'static str)> = ROUNDS_EVERY_200_MS.iter().copied().chain([("TZ", tz)]).collect();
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
    tokio::time::sleep(Duration::from_millis(night_at - now_ms()) + PAST_THE_NEXT_ROUNDS).await;
    assert_eq!(std::fs::read_to_string(shared.join("TEAM.md")).unwrap(), "# Team\n", "no TEAM.md rebuilt");
    assert!(!shared.join("history").join(&today).join("TEAM.md").exists(), "no TEAM.md night kept");
    assert!(!folder(&book, &mira).join("memory/history").join(&today).exists(), "no MEMORY.md night kept");
}

/// The workspace's `TEAM.md` on `d`.
fn team_md(d: &Daemon, ws: &str) -> Option<String> {
    std::fs::read_to_string(d.home.path().join("team/.shared").join(ws).join("TEAM.md")).ok()
}

/// X127, a let-go on one member: Mira, whose home is the MacBook, is let
/// go on the Air. She is gone on all three, her folder no longer syncs,
/// and her files stay on every disk: a note changed on the MacBook after
/// stays there, while `TEAM.md`, changed with it, still goes round.
#[tokio::test]
async fn a_let_go_on_one_member_stops_the_teammates_folder_syncing_and_leaves_its_files_on_every_disk() {
    let (mini, book, air, mira) = account(ROUNDS_EVERY_200_MS).await;
    put(&book, &mira, "memory/MEMORY.md", "- Prefers short PRs.\n");
    put(&book, &mira, "notes/releases.md", "# Releases\n");
    for (d, host) in [(&mini, "the central host"), (&air, "the Air")] {
        within(GOES_ROUND_WITHIN, &format!("her files on {host}"), || async { text(d, &mira, "memory/MEMORY.md").is_some() && text(d, &mira, "notes/releases.md").is_some() }).await;
    }
    let _: Value = air.call("team.let_go", json!({ "id": mira.id })).await;
    for (d, host) in [(&mini, "the central host"), (&book, "the MacBook"), (&air, "the Air")] {
        within(GOES_ROUND_WITHIN, &format!("Mira gone on {host}"), || async {
            let team: Vec<Teammate> = d.call("team.list", json!({})).await;
            team.iter().all(|t| t.id != mira.id)
        })
        .await;
    }
    put(&book, &mira, "notes/releases.md", "# Releases\nAfter the let-go.\n");
    let shared = book.home.path().join("team/.shared").join(&mira.workspace);
    std::fs::create_dir_all(&shared).unwrap();
    std::fs::write(shared.join("TEAM.md"), "# Team\n").unwrap();
    for (d, host) in [(&mini, "the central host"), (&air, "the Air")] {
        within(GOES_ROUND_WITHIN, &format!("TEAM.md on {host}"), || async { team_md(d, &mira.workspace).as_deref() == Some("# Team\n") }).await;
    }
    for (d, note) in [(&mini, "# Releases\n"), (&air, "# Releases\n"), (&book, "# Releases\nAfter the let-go.\n")] {
        assert_eq!(text(d, &mira, "notes/releases.md").as_deref(), Some(note));
        assert_eq!(text(d, &mira, "memory/MEMORY.md").as_deref(), Some("- Prefers short PRs.\n"));
    }
}

/// X142 11 for the team folder: the central host purges one of Mira's
/// notes. It leaves all three hosts, and the folder keeps syncing: a note
/// written on the MacBook after the purge reaches the central host and the
/// Air, and the central host never asks its team folder for days' copies
/// it does not keep.
#[tokio::test]
async fn a_team_purge_of_one_file_leaves_every_host_and_the_team_folder_keeps_syncing() {
    let (mini, book, air, mira) = account(ROUNDS_EVERY_200_MS).await;
    put(&book, &mira, "notes/secret.md", "# A secret\n");
    for (d, host) in [(&mini, "the central host"), (&air, "the Air")] {
        within(GOES_ROUND_WITHIN, &format!("the note on {host}"), || async { text(d, &mira, "notes/secret.md").is_some() }).await;
    }
    let path = format!("{}/notes/secret.md", mira.id);
    let _: Value = mini.call("team.purge_folder", json!({ "kind": "team", "workspace": mira.workspace, "path": path })).await;
    for (d, host) in [(&mini, "the central host"), (&book, "the MacBook"), (&air, "the Air")] {
        within(GOES_ROUND_WITHIN, &format!("the note gone from {host}"), || async { text(d, &mira, "notes/secret.md").is_none() }).await;
    }
    put(&book, &mira, "notes/after.md", "# After the purge\n");
    for (d, host) in [(&mini, "the central host"), (&air, "the Air")] {
        within(GOES_ROUND_WITHIN, &format!("the note written after the purge on {host}"), || async { text(d, &mira, "notes/after.md").as_deref() == Some("# After the purge\n") }).await;
    }
    let log = std::fs::read_to_string(mini.home.path().join("logs/moonletd.log")).unwrap();
    assert!(!log.contains("keeps no days' copies"), "the central host's team round failed on a purge");
}

/// The files under `dir` that hold `words`.
fn holding(dir: &std::path::Path, words: &str) -> Vec<PathBuf> {
    let mut found = Vec::new();
    for e in std::fs::read_dir(dir).into_iter().flatten().flatten() {
        let path = e.path();
        if e.file_type().is_ok_and(|t| t.is_dir()) {
            found.extend(holding(&path, words));
        } else if std::fs::read(&path).is_ok_and(|b| b.windows(words.len()).any(|w| w == words.as_bytes())) {
            found.push(path);
        }
    }
    found
}

/// X142 12 for the team folder: the Air is away while the central host
/// purges one of Mira's notes and turns team sync off. Back, it carries the
/// purge out, though it lists Mira no more: the note leaves her folder there
/// and everything the Air keeps of it. Her other note stays.
#[tokio::test]
async fn a_mac_away_for_a_team_purge_and_off_carries_it_out_once_it_is_back() {
    let (mini, book, mut air, mira) = account(ROUNDS_EVERY_200_MS).await;
    put(&book, &mira, "notes/secret.md", "# never to be kept\n");
    put(&book, &mira, "notes/plain.md", "# Plain\n");
    within(GOES_ROUND_WITHIN, "the notes on the Air", || async { ["notes/secret.md", "notes/plain.md"].iter().all(|n| text(&air, &mira, n).is_some()) }).await;
    air.stop();
    let path = format!("{}/notes/secret.md", mira.id);
    let _: Value = mini.call("team.purge_folder", json!({ "kind": "team", "workspace": mira.workspace, "path": path })).await;
    let _: Value = mini.call("team.set_sync", json!({ "workspace": mira.workspace, "enabled": false })).await;
    for (d, host) in [(&mini, "the central host"), (&book, "the MacBook")] {
        within(GOES_ROUND_WITHIN, &format!("the note gone from {host}"), || async { holding(d.home.path(), "never to be kept").is_empty() }).await;
    }
    air.restart().await;
    within(GOES_ROUND_WITHIN, "the note gone from the Air", || async { holding(air.home.path(), "never to be kept").is_empty() }).await;
    let team: Vec<Teammate> = air.call("team.list", json!({})).await;
    assert_eq!(team, []);
    assert_eq!(text(&air, &mira, "notes/plain.md").as_deref(), Some("# Plain\n"));
}

/// X142 for the team folder: Mira's home is away as the central host purges
/// one of her notes, and the note is changed there meanwhile. Back, its
/// round brings the note back nowhere, and its own copy goes.
#[tokio::test]
async fn a_purged_team_file_changed_on_a_mac_away_comes_back_on_no_host() {
    let (mini, mut book, air, mira) = account(ROUNDS_EVERY_200_MS).await;
    put(&book, &mira, "notes/secret.md", "# A secret, first\n");
    for (d, host) in [(&mini, "the central host"), (&air, "the Air")] {
        within(GOES_ROUND_WITHIN, &format!("the note on {host}"), || async { text(d, &mira, "notes/secret.md").is_some() }).await;
    }
    book.stop();
    let path = format!("{}/notes/secret.md", mira.id);
    let _: Value = mini.call("team.purge_folder", json!({ "kind": "team", "workspace": mira.workspace, "path": path })).await;
    for (d, host) in [(&mini, "the central host"), (&air, "the Air")] {
        within(GOES_ROUND_WITHIN, &format!("the note gone from {host}"), || async { text(d, &mira, "notes/secret.md").is_none() }).await;
    }
    put(&book, &mira, "notes/secret.md", "# A secret, changed while away\n");
    book.restart().await;
    within(GOES_ROUND_WITHIN, "the note gone from the MacBook", || async { text(&book, &mira, "notes/secret.md").is_none() }).await;
    put(&book, &mira, "notes/after.md", "# After the purge\n");
    for (d, host) in [(&mini, "the central host"), (&air, "the Air")] {
        within(GOES_ROUND_WITHIN, &format!("a later note on {host}"), || async { text(d, &mira, "notes/after.md").is_some() }).await;
        assert_eq!((text(d, &mira, "notes/secret.md"), set_asides(d, &mira)), (None, vec![]), "{host}");
    }
}

/// X127: the Air has no teammate in workspace Lab, and has
/// received only one file of its team folder, `TEAM.md` written on the
/// MacBook. It shows Lab's team as synced and available, with the shared
/// folder's own folders made.
#[tokio::test]
async fn a_host_with_no_teammate_that_received_one_team_file_shows_the_kind_available() {
    let (mini, book, air, _) = account(ROUNDS_EVERY_200_MS).await;
    let lab: Value = mini.call("workspace.create", json!({ "name": "Lab", "color": "blue" })).await;
    let lab = lab["id"].as_str().unwrap().to_string();
    let _: Value = mini.call("team.set_sync", json!({ "workspace": lab, "enabled": true })).await;
    for d in [&book, &air] {
        within(GOES_ROUND_WITHIN, "team sync on for Lab", || async {
            match d.try_call("team.wiki", json!({ "workspace": lab })).await {
                Ok(wiki) => wiki["team_sync"] == json!(true),
                // Lab itself has not reached this member yet.
                Err(e) if e.contains("no such workspace") => false,
                Err(e) => panic!("team.wiki: {e}"),
            }
        })
        .await;
    }
    let shared = book.home.path().join("team/.shared").join(&lab);
    std::fs::create_dir_all(&shared).unwrap();
    std::fs::write(shared.join("TEAM.md"), "# Lab\n").unwrap();
    within(GOES_ROUND_WITHIN, "Lab's TEAM.md on the Air", || async { team_md(&air, &lab).as_deref() == Some("# Lab\n") }).await;
    let team: Vec<Teammate> = air.call("team.list", json!({})).await;
    assert!(team.iter().all(|t| t.workspace != lab), "no teammate in Lab");
    let wiki: Value = air.call("team.wiki", json!({ "workspace": lab })).await;
    assert_eq!((&wiki["available"], &wiki["reason"], &wiki["team_sync"]), (&json!(true), &Value::Null, &json!(true)));
    let on_air = air.home.path().join("team/.shared").join(&lab);
    for folder in ["history", "conflicts"] {
        assert!(std::fs::symlink_metadata(on_air.join(folder)).is_ok_and(|m| m.is_dir()), "{folder}/ on the Air");
    }
}

/// X127, the central host away and back: while it is stopped, the MacBook
/// writes a note in Mira's folder, and the Air changes her `MEMORY.md` and
/// her instructions. Once it is back, all of it meets on all three. Its
/// night waits for it: it comes back in the hour of the night, every
/// member's clock at one, and rebuilds `TEAM.md` from Mira's log
/// of the day before, which reaches both members.
#[tokio::test]
async fn the_central_host_away_and_back_meets_the_members_changes_and_its_night_waits_for_it() {
    let before_three: &'static str = Box::leak(tz_at(3600).0.into_boxed_str());
    let timers: Vec<(&'static str, &'static str)> = ROUNDS_EVERY_200_MS.iter().copied().chain([("TZ", before_three)]).collect();
    let (mut mini, book, air, mira) = account(&timers).await;
    let ws = mira.workspace.clone();
    // On the central host's clock after its restart below, three o'clock
    // comes five seconds from now: about when it is back.
    let (night, east) = tz_at(3 * 3600 - 5);
    let yesterday = moonlet_core::routines::day(now_ms() - 86_400_000 + 10_000, east);
    put(&book, &mira, &format!("memory/log/{yesterday}.md"), "TEAM: Staging is staging.acme.test\n");
    within(GOES_ROUND_WITHIN, "the log on the central host", || async { text(&mini, &mira, &format!("memory/log/{yesterday}.md")).is_some() }).await;

    mini.stop();
    put(&book, &mira, "notes/away.md", "# Written while the central host was away\n");
    put(&air, &mira, "memory/MEMORY.md", "- Asks before merging.\n");
    let _: Teammate = air.call("team.update", json!({ "id": mira.id, "instructions": "Review every PR." })).await;
    mini.env.retain(|(k, _)| k != "TZ");
    mini.env.push(("TZ".into(), night));
    mini.restart().await;

    for (d, host) in [(&mini, "the central host"), (&book, "the MacBook"), (&air, "the Air")] {
        within(GOES_ROUND_WITHIN, &format!("every change made while away on {host}"), || async {
            let team: Vec<Teammate> = d.call("team.list", json!({})).await;
            text(d, &mira, "notes/away.md").is_some()
                && text(d, &mira, "memory/MEMORY.md").as_deref() == Some("- Asks before merging.\n")
                && team.iter().any(|t| t.id == mira.id && t.instructions == "Review every PR.")
        })
        .await;
    }
    let want = "- Staging is staging.acme.test (from Mira)\n";
    for (d, host) in [(&mini, "the central host"), (&book, "the MacBook"), (&air, "the Air")] {
        within(GOES_ROUND_WITHIN, &format!("the night's TEAM.md on {host}"), || async { team_md(d, &ws).as_deref() == Some(want) }).await;
    }
}
