//! X142 6c end to end: a member Mac's wiki round with its central host,
//! the gates in front of it, and a member whose own head is lost. The
//! central host `studio-mini` and two Macs share an account, as in
//! mesh.rs; the Macs check their team folders every 200 ms
//! (`MOONLET_TEST_TEAM_WATCH_MS`), so a round takes well under a second.

mod common;

use std::path::{Path, PathBuf};
use std::time::Duration;

use common::*;
use moonlet_proto::methods::{DeviceKind, MobilePairing};
use serde_json::{Value, json};

const BOOK: &str = "7d3f1c2a-5b8e-4e61-9a0f-2c4d6e8b1f37";
const AIR: &str = "0b9e4f61-2a7c-4d3e-8f15-6c2a9d0e7b48";
const MINI: &str = "0f6c2a9e-9d2b-4f5e-8f1a-2b3c4d5e6f70";
const FAST: &[(&str, &str)] = &[("MOONLET_TEST_TEAM_WATCH_MS", "200"), ("MOONLET_TEST_WIKI_EVERY_MS", "200"), ("MOONLET_TEST_WIKI_GAP_MS", "0")];
/// Every timer ten minutes away: a round comes only from what triggers one
/// (X142 8), and no gap: a link-up round at start ends before a page is
/// written. Power simulation on, for the wake.
const SLOW: &[(&str, &str)] = &[("MOONLET_TEST_TEAM_WATCH_MS", "600000"), ("MOONLET_TEST_WIKI_EVERY_MS", "600000"), ("MOONLET_TEST_WIKI_GAP_MS", "0"), ("MOONLET_TEST_POWER", "1")];

/// Longer than two team checks several times over.
const PAST_TWO_CHECKS: Duration = Duration::from_millis(3_000);

/// The central host, listening on 127.0.0.1.
async fn central() -> (Daemon, String) {
    central_with(FAST).await
}

async fn central_with(timers: &[(&'static str, &'static str)]) -> (Daemon, String) {
    for _ in 0..5 {
        let home = tempfile::tempdir().unwrap();
        let port = free_port();
        std::fs::write(home.path().join("mobile.json"), format!(r#"{{ "enabled": true, "port": {port} }}"#)).unwrap();
        std::fs::write(
            home.path().join("link.json"),
            json!({ "central": null, "worker": { "id": MINI, "name": "studio-mini", "enabled": false } }).to_string(),
        )
        .unwrap();
        let env: Vec<(&str, &str)> = [("MOONLET_MOBILE_ADDRS", "127.0.0.1"), ("MOONLET_WORKER_PING_MS", "200"), ("MOONLET_TEST_LOAD", "0.5")]
            .into_iter()
            .chain(timers.iter().copied())
            .collect();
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

/// Where the central host `d` listens.
fn mini_addr(d: &Daemon) -> String {
    let mobile: Value = serde_json::from_slice(&std::fs::read(d.home.path().join("mobile.json")).unwrap()).unwrap();
    format!("127.0.0.1:{}", mobile["port"])
}

/// A Mac with `worker` settings added to its `link.json`, not linked yet.
async fn mac(id: &str, name: &str, worker: Value) -> Daemon {
    mac_with(id, name, worker, FAST).await
}

async fn mac_with(id: &str, name: &str, worker: Value, timers: &[(&'static str, &'static str)]) -> Daemon {
    let home = tempfile::tempdir().unwrap();
    let mut w = json!({ "id": id, "name": name, "enabled": false });
    for (k, v) in worker.as_object().unwrap() {
        w[k] = v.clone();
    }
    std::fs::write(home.path().join("link.json"), json!({ "central": null, "worker": w }).to_string()).unwrap();
    let env: Vec<(&str, &str)> = [("MOONLET_MOBILE_ADDRS", "127.0.0.2"), ("MOONLET_TEST_LOAD", "0.5")].into_iter().chain(timers.iter().copied()).collect();
    Daemon::start(home, &env).await
}

/// Makes the central host at `addr` the Mac's, as **Make central host** does.
async fn link(mac: &Daemon, central: &Daemon, addr: &str, name: &str) {
    let p: MobilePairing = central.call("mobile.pair_start", json!({ "kind": "desktop" })).await;
    let token = moonlet_link::tailnet::pair(&[addr.to_string()], &p.code, name, DeviceKind::Desktop).await.unwrap().token;
    let _: Value = mac
        .call("link.set", json!({ "central": { "name": "studio-mini", "addrs": [addr], "token": token } }))
        .await;
}

/// How many members `d` knows.
async fn known(d: &Daemon) -> usize {
    let rows: Vec<Value> = d.call("worker.settings", json!({})).await;
    rows.len()
}

/// The central host and two Macs in one account.
async fn account_of() -> (Daemon, Daemon, Daemon) {
    account_with(FAST).await
}

async fn account_with(timers: &[(&'static str, &'static str)]) -> (Daemon, Daemon, Daemon) {
    let (mini, addr) = central_with(timers).await;
    let book = mac_with(BOOK, "Alex's MacBook Pro", json!({}), timers).await;
    let air = mac_with(AIR, "Alex's MacBook Air", json!({}), timers).await;
    link(&book, &mini, &addr, "Alex's MacBook Pro").await;
    link(&air, &mini, &addr, "Alex's MacBook Air").await;
    for d in [&mini, &book, &air] {
        within(Duration::from_secs(10), "every member known", || async { known(d).await == 3 }).await;
    }
    (mini, book, air)
}

/// The account's workspace ids.
async fn workspaces(d: &Daemon) -> Vec<String> {
    let ws: Vec<Value> = d.call("workspace.list", json!({})).await;
    ws.iter().map(|w| w["id"].as_str().unwrap().to_string()).collect()
}

/// Turns workspace `ws`'s team files on, as the central host's owner does.
async fn on(mini: &mut Daemon, ws: &str) {
    write_into_own_log(mini, "team_files", ws, "enabled", json!(true)).await;
}

/// The wiki folder of workspace `ws` in `d`'s team folder, made.
fn wiki_of(d: &Daemon, ws: &str) -> PathBuf {
    let wiki = d.home.path().join("team/.shared").join(ws).join("wiki");
    std::fs::create_dir_all(wiki.join("team")).unwrap();
    std::fs::create_dir_all(wiki.join("projects")).unwrap();
    wiki
}

/// The pages under a wiki's `team/` folder, by name.
fn pages(wiki: &Path) -> Vec<String> {
    let mut names: Vec<String> = std::fs::read_dir(wiki.join("team"))
        .into_iter()
        .flatten()
        .flatten()
        .map(|e| e.file_name().to_string_lossy().into_owned())
        .collect();
    names.sort();
    names
}

fn text(wiki: &Path, page: &str) -> Option<String> {
    std::fs::read_to_string(wiki.join("team").join(page)).ok()
}

/// A member's own store of workspace `ws`'s wiki heads, which a round makes.
fn store_of(d: &Daemon, ws: &str) -> PathBuf {
    d.home.path().join("team/.store/wiki").join(ws)
}

/// A page written on the MacBook's wiki reaches the Air's wiki through the
/// central host.
#[tokio::test]
async fn a_page_written_on_one_members_wiki_reaches_the_other_members_wiki() {
    let (mut mini, book, air) = account_of().await;
    let ws = workspaces(&mini).await.remove(0);
    let (on_book, on_air) = (wiki_of(&book, &ws), wiki_of(&air, &ws));
    on(&mut mini, &ws).await;
    std::fs::write(on_book.join("team/naming.md"), "# Naming\nkebab-case\n").unwrap();
    within(Duration::from_secs(30), "the page on the Air", || async {
        text(&on_air, "naming.md").as_deref() == Some("# Naming\nkebab-case\n")
    })
    .await;
}

/// A central host that comes back without what it took (its head and the
/// pages' text gone, as when it stops before its head is written) gets
/// the pages again from its members: their next offer, refused as naming
/// text the host does not hold, is followed by one carrying every page.
#[tokio::test]
async fn a_central_host_that_lost_what_it_took_gets_the_pages_again_from_its_members() {
    let (mut mini, book, air) = account_of().await;
    let ws = workspaces(&mini).await.remove(0);
    let (on_mini, on_book, on_air) = (wiki_of(&mini, &ws), wiki_of(&book, &ws), wiki_of(&air, &ws));
    on(&mut mini, &ws).await;
    std::fs::write(on_book.join("team/naming.md"), "# Naming\nkebab-case\n").unwrap();
    for (wiki, name) in [(&on_air, "the Air"), (&on_mini, "the mini")] {
        within(Duration::from_secs(30), &format!("the page on {name}"), || async { text(wiki, "naming.md").is_some() }).await;
    }
    mini.stop();
    std::fs::remove_dir_all(store_of(&mini, &ws)).unwrap();
    std::fs::remove_file(on_mini.join("team/naming.md")).unwrap();
    mini.restart().await;
    within(Duration::from_secs(60), "the page back on the mini", || async {
        text(&on_mini, "naming.md").as_deref() == Some("# Naming\nkebab-case\n")
    })
    .await;
}

/// A put the central host answered is in the head on its disk already. It
/// is stopped the moment the MacBook's round that put a page is answered,
/// and the MacBook is stopped too, so the page cannot be offered again.
/// The Air is off from before that page until the central host is back, so
/// it can only get it from that head; and the MacBook's next round, back
/// again, is taken.
#[tokio::test]
async fn a_put_the_central_host_answered_is_in_its_head_when_it_stops_at_once() {
    use nix::sys::signal::{Signal, kill};
    use nix::unistd::Pid;
    let (mut mini, mut book, mut air) = account_of().await;
    let ws = workspaces(&mini).await.remove(0);
    let (on_book, on_air) = (wiki_of(&book, &ws), wiki_of(&air, &ws));
    on(&mut mini, &ws).await;
    std::fs::write(on_book.join("team/first.md"), "first\n").unwrap();
    within(Duration::from_secs(30), "the first page on the Air", || async { text(&on_air, "first.md").is_some() }).await;
    air.stop();
    std::fs::write(on_book.join("team/second.md"), "second\n").unwrap();
    // The MacBook lists the page's change once the round that put it is
    // answered and the head fetched.
    let start = std::time::Instant::now();
    while !listed_page(&listed(&book, &ws).await, "team/second.md")["latest"].is_object() {
        assert!(start.elapsed() < Duration::from_secs(30), "the MacBook's put of the second page was not answered");
        tokio::time::sleep(Duration::from_millis(1)).await;
    }
    kill(Pid::from_raw(mini.child.id() as i32), Signal::SIGSTOP).unwrap();
    book.stop();
    mini.restart().await;
    air.restart().await;
    within(Duration::from_secs(30), "the second page on the Air", || async { text(&on_air, "second.md").as_deref() == Some("second\n") }).await;
    book.restart().await;
    std::fs::write(on_book.join("team/third.md"), "third\n").unwrap();
    within(Duration::from_secs(30), "the MacBook's next page on the Air", || async { text(&on_air, "third.md").as_deref() == Some("third\n") }).await;
}

/// How a daemon is stopped on purpose: SIGTERM, as the Mac shuts down, or
/// `moonletd stop`.
const STOPS: [&str; 2] = ["SIGTERM", "stop"];

/// Asks for it, and waits for no answer.
async fn ask_to_stop(d: &Daemon, how: &str) {
    if how == "SIGTERM" {
        return signal(d, nix::sys::signal::Signal::SIGTERM);
    }
    let mut c = moonlet_core::client::Client::connect(&d.socket, "moonletd-stop").await.unwrap();
    tokio::spawn(async move { c.request::<_, bool>("daemon.shutdown", json!({})).await });
    tokio::time::sleep(Duration::from_millis(50)).await;
}

fn signal(d: &Daemon, signal: nix::sys::signal::Signal) {
    nix::sys::signal::kill(nix::unistd::Pid::from_raw(d.child.id() as i32), signal).unwrap();
}

/// Waits until `d`, asked to stop, has ended.
async fn ended(d: &mut Daemon, limit: Duration) -> Duration {
    let start = std::time::Instant::now();
    while d.child.try_wait().unwrap().is_none() {
        assert!(start.elapsed() < limit, "the daemon did not end within {limit:?}");
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    start.elapsed()
}

/// The account of [`account_of`], the page `plan.md` on every host; then the
/// central host is held still and the MacBook changes the page, so its round
/// waits for an answer.
async fn a_round_that_waits() -> (Daemon, Daemon, Daemon, [PathBuf; 3]) {
    a_round_that_waits_with(&[]).await
}

/// The same, every daemon with `env` too.
async fn a_round_that_waits_with(env: &[(&'static str, &'static str)]) -> (Daemon, Daemon, Daemon, [PathBuf; 3]) {
    // Held still it answers no ping, and no host is to take it for gone.
    let timers = [FAST, &[("MOONLET_WORKER_PING_MS", "10000")], env].concat();
    let (mut mini, book, air) = account_with(&timers).await;
    let ws = workspaces(&mini).await.remove(0);
    let wikis = [&mini, &book, &air].map(|d| wiki_of(d, &ws));
    on(&mut mini, &ws).await;
    std::fs::write(wikis[1].join("team/plan.md"), "first\n").unwrap();
    within(Duration::from_secs(30), "the page on every host", || async { wikis.iter().all(|w| text(w, "plan.md").is_some()) }).await;
    tokio::time::sleep(Duration::from_secs(1)).await;
    signal(&mini, nix::sys::signal::Signal::SIGSTOP);
    std::fs::write(wikis[1].join("team/plan.md"), "second\n").unwrap();
    tokio::time::sleep(Duration::from_secs(1)).await;
    (mini, book, air, wikis)
}

/// X142 6c: a member stopped on purpose in the middle of a round ends it
/// first, so after the restart it knows what it sent: a later change of the
/// page is one change, with nothing set aside.
#[tokio::test]
async fn a_member_stopped_on_purpose_ends_its_round_first() {
    for how in STOPS {
        let (mini, mut book, _air, wikis) = a_round_that_waits().await;
        ask_to_stop(&book, how).await;
        tokio::time::sleep(Duration::from_millis(500)).await;
        signal(&mini, nix::sys::signal::Signal::SIGCONT);
        ended(&mut book, Duration::from_secs(8)).await;
        within(Duration::from_secs(30), "the change on the mini", || async { text(&wikis[0], "plan.md").as_deref() == Some("second\n") }).await;
        std::fs::write(wikis[0].join("team/plan.md"), "third\n").unwrap();
        within(Duration::from_secs(30), "the last text on the Air", || async { text(&wikis[2], "plan.md").as_deref() == Some("third\n") }).await;
        book.restart().await;
        within(Duration::from_secs(30), "the last text on the MacBook", || async { text(&wikis[1], "plan.md").is_some_and(|t| t.ends_with("third\n")) }).await;
        tokio::time::sleep(PAST_TWO_CHECKS).await;
        for wiki in &wikis {
            assert_eq!((text(wiki, "plan.md").as_deref(), set_asides(wiki)), (Some("third\n"), vec![]), "{how}");
        }
    }
}

/// X142 6c: the same for the central host's round of its own wiki: every
/// page it was writing is there once it has ended.
#[tokio::test]
async fn the_central_host_stopped_on_purpose_ends_its_own_round_first() {
    const PAGES: usize = 120;
    for how in STOPS {
        let (mut mini, book, _air) = account_of().await;
        let ws = workspaces(&mini).await.remove(0);
        let (on_mini, on_book) = (wiki_of(&mini, &ws), wiki_of(&book, &ws));
        for n in 0..PAGES {
            std::fs::write(on_book.join(format!("team/page-{n}.md")), format!("page {n}\n")).unwrap();
        }
        on(&mut mini, &ws).await;
        let start = std::time::Instant::now();
        while pages(&on_mini).is_empty() {
            assert!(start.elapsed() < Duration::from_secs(30), "no page on the mini");
            tokio::time::sleep(Duration::from_millis(1)).await;
        }
        let when_asked = pages(&on_mini).len();
        ask_to_stop(&mini, how).await;
        ended(&mut mini, Duration::from_secs(8)).await;
        assert!(when_asked < PAGES, "the round was over already");
        assert_eq!(pages(&on_mini).len(), PAGES, "{how}, {when_asked} when it was asked to stop");
    }
}

/// X142 6c: a central host that does not answer holds a stop up for no more
/// than its limit, 1.5 s for SIGTERM and 5 s else, and no round starts once a
/// stop was asked for: a page written since goes nowhere.
#[tokio::test]
async fn a_central_host_that_does_not_answer_holds_a_stop_up_for_its_limit_at_most() {
    for (how, limit) in STOPS.into_iter().zip([1_500, 5_000]) {
        let (mini, mut book, _air, wikis) = a_round_that_waits().await;
        ask_to_stop(&book, how).await;
        std::fs::write(wikis[1].join("team/late.md"), "late\n").unwrap();
        let took = ended(&mut book, Duration::from_millis(limit + 1_500)).await;
        assert!(took >= Duration::from_millis(limit - 500), "{how}: it ended after {took:?}");
        signal(&mini, nix::sys::signal::Signal::SIGCONT);
        tokio::time::sleep(PAST_TWO_CHECKS).await;
        assert_eq!(text(&wikis[0], "late.md"), None, "{how}");
    }
}

/// X142 6c: asked to stop twice, a daemon lets the round end all the same,
/// and starts no update meanwhile.
#[tokio::test]
async fn a_daemon_asked_to_stop_twice_still_ends_its_round() {
    for again in STOPS {
        let (mini, mut book, _air, _) = a_round_that_waits().await;
        ask_to_stop(&book, "stop").await;
        tokio::time::sleep(Duration::from_millis(300)).await;
        let update: Result<bool, _> = book.app().await.request("daemon.upgrade", json!({ "binary": env!("CARGO_BIN_EXE_moonletd") })).await;
        assert!(update.is_err(), "an update started");
        ask_to_stop(&book, again).await;
        tokio::time::sleep(Duration::from_secs(1)).await;
        assert!(book.child.try_wait().unwrap().is_none(), "{again}: the round was cut short");
        signal(&mini, nix::sys::signal::Signal::SIGCONT);
        ended(&mut book, Duration::from_secs(3)).await;
    }
}

/// A `claude` that answers the handshake, writes its pid to its folder and
/// waits.
const IDLE_CLAUDE: &str = r#"#!/bin/sh
echo $$ > agent.pid.new; mv agent.pid.new agent.pid
while IFS= read -r line; do
  case "$line" in
    *'"subtype":"initialize"'*) echo '{"type":"system","subtype":"init","session_id":"s1","model":"fake"}' ;;
  esac
done
"#;

/// X142 6c: as a Mac shuts down, or systemd stops moonlet, the agents are told
/// to end with the daemon. One that ends while the daemon waits for a round
/// was stopped, and has not failed.
#[tokio::test]
async fn an_agent_that_ends_while_a_stop_waits_for_a_round_has_not_failed() {
    let user = tempfile::tempdir().unwrap();
    let env: Vec<(&'static str, &'static str)> = agent::stand_in(user.path(), IDLE_CLAUDE).into_iter().map(|(k, v)| (&*k.leak(), &*v.leak())).collect();
    let (mini, mut book, _air, _) = a_round_that_waits_with(&env).await;
    let chat: Value = book.call("terminal.create", json!({ "cwd": user.path(), "kind": "agent", "agent": "claude", "chat": true })).await;
    let pid_file = user.path().join("agent.pid");
    within(Duration::from_secs(20), "the agent", || async { pid_file.exists() }).await;
    tokio::time::sleep(Duration::from_millis(500)).await;
    let agent: i32 = std::fs::read_to_string(&pid_file).unwrap().trim().parse().unwrap();
    ask_to_stop(&book, "SIGTERM").await;
    tokio::time::sleep(Duration::from_millis(100)).await;
    let _ = nix::sys::signal::kill(nix::unistd::Pid::from_raw(agent), nix::sys::signal::Signal::SIGTERM);
    ended(&mut book, Duration::from_secs(8)).await;
    signal(&mini, nix::sys::signal::Signal::SIGCONT);
    book.restart().await;
    let state: Value = book.call("chat.state", json!({ "id": chat["id"] })).await;
    assert_ne!(state["status"], "error", "{state}");
    assert!(!state.to_string().contains("The agent exited"), "{state}");
}

/// X142 6c: `moonletd stop` is answered once the round has ended, so what
/// starts moonlet again next does not find the old daemon.
#[tokio::test]
async fn a_stop_is_answered_when_the_round_has_ended() {
    let (mini, mut book, _air, _) = a_round_that_waits().await;
    let mut c = moonlet_core::client::Client::connect(&book.socket, "moonletd-stop").await.unwrap();
    let answer = tokio::spawn(async move { c.request::<_, bool>("daemon.shutdown", json!({})).await });
    tokio::time::sleep(Duration::from_secs(1)).await;
    assert!(!answer.is_finished(), "answered while the round went on");
    signal(&mini, nix::sys::signal::Signal::SIGCONT);
    assert!(answer.await.unwrap().unwrap());
    ended(&mut book, Duration::from_secs(1)).await;
}

/// X142 6c: once a stop was asked for, the wiki of another workspace does
/// not start its round after the one that runs.
#[tokio::test]
async fn no_other_workspaces_round_starts_after_a_stop() {
    let timers = [FAST, &[("MOONLET_WORKER_PING_MS", "10000")]].concat();
    let (mut mini, mut book, _air) = account_with(&timers).await;
    let first = workspaces(&mini).await.remove(0);
    let other: moonlet_proto::types::Workspace = mini.call("workspace.create", json!({ "name": "Acme", "color": "clay" })).await;
    within(Duration::from_secs(10), "the second workspace on the MacBook", || async { workspaces(&book).await.contains(&other.id) }).await;
    let all = [first, other.id];
    for ws in &all {
        on(&mut mini, ws).await;
    }
    let wikis: Vec<[PathBuf; 2]> = all.iter().map(|ws| [wiki_of(&mini, ws), wiki_of(&book, ws)]).collect();
    let all_have = async |page: &str| {
        within(Duration::from_secs(30), page, || async { wikis.iter().all(|w| text(&w[0], page).is_some()) }).await;
    };
    wikis.iter().for_each(|w| std::fs::write(w[1].join("team/first.md"), "first\n").unwrap());
    all_have("first.md").await;
    tokio::time::sleep(Duration::from_secs(1)).await;
    signal(&mini, nix::sys::signal::Signal::SIGSTOP);
    wikis.iter().for_each(|w| std::fs::write(w[1].join("team/second.md"), "second\n").unwrap());
    tokio::time::sleep(Duration::from_secs(1)).await;
    ask_to_stop(&book, "stop").await;
    signal(&mini, nix::sys::signal::Signal::SIGCONT);
    ended(&mut book, Duration::from_secs(8)).await;
    tokio::time::sleep(Duration::from_secs(1)).await;
    let got: Vec<bool> = wikis.iter().map(|w| text(&w[0], "second.md").is_some()).collect();
    assert_eq!(got.iter().filter(|there| **there).count(), 1, "{got:?}");
    book.restart().await;
    all_have("second.md").await;
}

/// X142 6c: while the central host waits for its update, its members' pages
/// still go round.
#[tokio::test]
async fn members_pages_go_round_while_the_central_hosts_update_is_under_way() {
    let (mut mini, book, air) = account_of().await;
    let ws = workspaces(&mini).await.remove(0);
    let (on_book, on_air) = (wiki_of(&book, &ws), wiki_of(&air, &ws));
    on(&mut mini, &ws).await;
    std::fs::write(on_book.join("team/before.md"), "before\n").unwrap();
    within(Duration::from_secs(30), "the page on the Air", || async { text(&on_air, "before.md").is_some() }).await;
    let _: bool = mini.app().await.request("daemon.upgrade", json!({ "binary": fails_late(&mini) })).await.unwrap();
    tokio::time::sleep(Duration::from_millis(500)).await;
    std::fs::write(on_book.join("team/meanwhile.md"), "meanwhile\n").unwrap();
    within(Duration::from_secs(4), "the page on the Air during the update", || async { text(&on_air, "meanwhile.md").is_some() }).await;
}

/// A new daemon for `d` that never takes over, and ends after 6 s.
fn fails_late(d: &Daemon) -> PathBuf {
    use std::os::unix::fs::PermissionsExt;
    let fails = d.home.path().join("fails-late");
    std::fs::write(&fails, "#!/bin/sh\nsleep 6\nexit 1\n").unwrap();
    std::fs::set_permissions(&fails, std::fs::Permissions::from_mode(0o700)).unwrap();
    fails
}

/// The pid of the daemon that answers on `d`'s socket.
async fn pid(d: &Daemon) -> Option<u32> {
    let c = moonlet_core::client::Client::connect(&d.socket, "test").await.ok()?;
    match c.welcome {
        moonlet_proto::Message::Welcome { pid, .. } => Some(pid),
        _ => None,
    }
}

/// X142 6c: an update waits for a round in the same way, and the new daemon
/// goes on with the rounds.
#[tokio::test]
async fn an_update_waits_for_the_round_that_runs() {
    let (mini, book, _air, wikis) = a_round_that_waits().await;
    let before = pid(&book).await;
    let _: bool = book.app().await.request("daemon.upgrade", json!({ "binary": env!("CARGO_BIN_EXE_moonletd") })).await.unwrap();
    tokio::time::sleep(Duration::from_secs(1)).await;
    assert_eq!(pid(&book).await, before, "the update did not wait for the round");
    signal(&mini, nix::sys::signal::Signal::SIGCONT);
    within(Duration::from_secs(10), "the new daemon", || async { pid(&book).await.is_some_and(|p| Some(p) != before) }).await;
    std::fs::write(wikis[1].join("team/last.md"), "last\n").unwrap();
    within(Duration::from_secs(30), "a page from the new daemon on the mini", || async { text(&wikis[0], "last.md").is_some() }).await;
}

/// X142 6c: no round starts while an update is under way, and when it fails
/// they go on.
#[tokio::test]
async fn rounds_wait_for_an_update_and_go_on_when_it_fails() {
    let (mut mini, book, _air) = account_of().await;
    let ws = workspaces(&mini).await.remove(0);
    let (on_mini, on_book) = (wiki_of(&mini, &ws), wiki_of(&book, &ws));
    on(&mut mini, &ws).await;
    std::fs::write(on_book.join("team/before.md"), "before\n").unwrap();
    within(Duration::from_secs(30), "the page on the mini", || async { text(&on_mini, "before.md").is_some() }).await;
    let before = pid(&book).await;
    let _: bool = book.app().await.request("daemon.upgrade", json!({ "binary": fails_late(&book) })).await.unwrap();
    tokio::time::sleep(Duration::from_secs(1)).await;
    std::fs::write(on_book.join("team/meanwhile.md"), "meanwhile\n").unwrap();
    tokio::time::sleep(PAST_TWO_CHECKS).await;
    assert_eq!(text(&on_mini, "meanwhile.md"), None, "a round started during the update");
    within(Duration::from_secs(30), "the page on the mini after the update failed", || async { text(&on_mini, "meanwhile.md").is_some() }).await;
    assert_eq!(pid(&book).await, before);
}

/// A chat on `d` that has answered "hello" while its saves fail, as running
/// out of descriptors would make them: its file, and the folder that blocks
/// the saves until it is removed.
async fn a_chat_not_saved(d: &Daemon, cwd: &Path, until: &str) -> (PathBuf, PathBuf) {
    let chat: Value = d.call("terminal.create", json!({ "cwd": cwd, "kind": "agent", "agent": "claude", "chat": true })).await;
    let chats = d.home.path().join("chats");
    let blocked = chats.join(format!(".{}.tmp", chat["id"]));
    std::fs::create_dir_all(&blocked).unwrap();
    let _: Value = d.call("chat.send", json!({ "id": chat["id"], "text": "hi", "images": [] })).await;
    within(Duration::from_secs(20), until, || async {
        let state: Value = d.call("chat.state", json!({ "id": chat["id"] })).await;
        state["status"] == until
    })
    .await;
    (chats.join(format!("{}.json", chat["id"])), blocked)
}

/// The stand-in `claude` of `user` that answers "hello", as daemons' `env`.
fn answering(user: &Path) -> Vec<(&'static str, &'static str)> {
    agent::stand_in(user, agent::CALLER).into_iter().map(|(k, v)| (&*k.leak(), &*v.leak())).collect()
}

/// Whether `d` says it called an update or a takeover off.
async fn called_off(d: &Daemon) -> bool {
    let info: Value = d.call("daemon.info", json!({})).await;
    info["called_off"].is_string()
}

/// X142 6c: an update called off because a chat cannot be saved lets the
/// rounds go on, in the daemon that stays.
#[tokio::test]
async fn rounds_go_on_after_an_update_called_off_for_an_unsaved_chat() {
    let user = tempfile::tempdir().unwrap();
    let (mut mini, book, _air) = account_with(&[FAST, &answering(user.path())].concat()).await;
    let ws = workspaces(&mini).await.remove(0);
    let (on_mini, on_book) = (wiki_of(&mini, &ws), wiki_of(&book, &ws));
    on(&mut mini, &ws).await;
    a_chat_not_saved(&book, user.path(), "done").await;
    let before = pid(&book).await;
    let _: bool = book.app().await.request("daemon.upgrade", json!({ "binary": env!("CARGO_BIN_EXE_moonletd") })).await.unwrap();
    within(Duration::from_secs(15), "the update called off", || called_off(&book)).await;
    std::fs::write(on_book.join("team/after.md"), "after\n").unwrap();
    within(Duration::from_secs(30), "the page on the mini", || async { text(&on_mini, "after.md").is_some() }).await;
    assert_eq!(pid(&book).await, before);
}

/// X142 6c, X113: the same for the daemon started at system start, while the
/// one a login starts asks again and again; once the chat is saved, the new
/// daemon goes on with the rounds.
#[tokio::test]
async fn rounds_go_on_while_a_takeover_at_login_is_called_off() {
    use std::os::unix::fs::PermissionsExt;
    let user = tempfile::tempdir().unwrap();
    let (mut mini, mut book, _air) = account_with(&[FAST, &answering(user.path())].concat()).await;
    let ws = workspaces(&mini).await.remove(0);
    let (on_mini, on_book) = (wiki_of(&mini, &ws), wiki_of(&book, &ws));
    on(&mut mini, &ws).await;
    // Started at system start, which the user turned on.
    let plain = book.exe.clone();
    let boot = book.home.path().join("at-boot");
    std::fs::write(&boot, format!("#!/bin/sh\nexec '{}' \"$@\" --boot\n", plain.display())).unwrap();
    std::fs::set_permissions(&boot, std::fs::Permissions::from_mode(0o700)).unwrap();
    std::fs::write(book.home.path().join("app.toml"), "start_daemon_at_login = true\nstart_daemon_at_boot = true\n").unwrap();
    book.exe = boot;
    book.restart().await;
    let (_, blocked) = a_chat_not_saved(&book, user.path(), "waiting_for_login").await;
    let before = pid(&book).await;

    let mut login = book.beside(&plain);
    within(Duration::from_secs(15), "the takeover called off", || called_off(&book)).await;
    std::fs::write(on_book.join("team/meanwhile.md"), "meanwhile\n").unwrap();
    within(Duration::from_secs(30), "the page on the mini", || async { text(&on_mini, "meanwhile.md").is_some() }).await;
    assert_eq!(pid(&book).await, before);

    std::fs::remove_dir(blocked).unwrap();
    within(Duration::from_secs(30), "the daemon a login starts", || async { pid(&book).await.is_some_and(|p| Some(p) != before) }).await;
    std::fs::write(on_book.join("team/after.md"), "after\n").unwrap();
    within(Duration::from_secs(30), "the new daemon's page on the mini", || async { text(&on_mini, "after.md").is_some() }).await;
    let _ = login.kill();
    let _ = login.wait();
}

/// X142 6c: a chat that cannot be saved as a stop begins, but can before the
/// round has ended, is on the disk once the daemon has ended.
#[tokio::test]
async fn a_chat_that_can_be_saved_again_while_a_stop_waits_for_a_round_is_saved() {
    for how in STOPS {
        let user = tempfile::tempdir().unwrap();
        let (mini, mut book, _air, _) = a_round_that_waits_with(&answering(user.path())).await;
        let (file, blocked) = a_chat_not_saved(&book, user.path(), "done").await;
        assert!(!std::fs::read_to_string(&file).unwrap().contains("hello"), "the save failed");
        ask_to_stop(&book, how).await;
        // Past the first tries, which take 0.4 s.
        tokio::time::sleep(Duration::from_millis(800)).await;
        assert!(book.child.try_wait().unwrap().is_none(), "{how}: it ended before the round");
        std::fs::remove_dir(blocked).unwrap();
        signal(&mini, nix::sys::signal::Signal::SIGCONT);
        ended(&mut book, Duration::from_secs(8)).await;
        assert!(std::fs::read_to_string(&file).unwrap().contains("hello"), "{how}: the answer is lost");
    }
}

/// A page a teammate writes in the central host's own wiki folder reaches a
/// member's wiki: the central host runs a round of its own wiki on the
/// team's tick, into the head it keeps for the members.
#[tokio::test]
async fn a_page_a_teammate_writes_on_the_central_host_reaches_a_member() {
    let (mut mini, book, _air) = account_of().await;
    let ws = workspaces(&mini).await.remove(0);
    let (on_mini, on_book) = (wiki_of(&mini, &ws), wiki_of(&book, &ws));
    on(&mut mini, &ws).await;
    std::fs::write(on_mini.join("team/central.md"), "# Central\nwritten on the mini\n").unwrap();
    within(Duration::from_secs(30), "the page on the MacBook", || async {
        text(&on_book, "central.md").as_deref() == Some("# Central\nwritten on the mini\n")
    })
    .await;
}

/// A page a member writes reaches the central host's own wiki folder, and
/// stays as written: the central host does not offer it back or change it
/// over the next team checks.
#[tokio::test]
async fn a_members_page_reaches_the_central_hosts_own_wiki() {
    let (mut mini, book, _air) = account_of().await;
    let ws = workspaces(&mini).await.remove(0);
    let (on_mini, on_book) = (wiki_of(&mini, &ws), wiki_of(&book, &ws));
    on(&mut mini, &ws).await;
    std::fs::write(on_book.join("team/naming.md"), "# Naming\nkebab-case\n").unwrap();
    within(Duration::from_secs(30), "the page on the central host", || async {
        text(&on_mini, "naming.md").as_deref() == Some("# Naming\nkebab-case\n")
    })
    .await;
    tokio::time::sleep(PAST_TWO_CHECKS).await;
    assert_eq!(text(&on_mini, "naming.md").as_deref(), Some("# Naming\nkebab-case\n"));
    assert_eq!(pages(&on_mini), vec!["naming.md".to_string()]);
}

/// A Mac made a cloud machine (its `link.json` says so) links again to a
/// central host that says it keeps synced folders, and runs no round: the
/// page it has never reaches the other member, however long they wait, and
/// no round is even started. Before, its page went. (A cloud machine has no
/// account at start, which already keeps it out; the check in
/// `keep_team_folders` is a second one that only a machine that joins while
/// it runs reaches, and that needs a cloud provider's join code.)
#[tokio::test]
async fn a_cloud_machine_never_sends_its_wiki_pages() {
    let (mut mini, mut book, air) = account_of().await;
    let says_so = host_saying(mini_addr(&mini), Some(true)).await;
    let ws = workspaces(&mini).await.remove(0);
    let (on_book, on_air) = (wiki_of(&book, &ws), wiki_of(&air, &ws));
    on(&mut mini, &ws).await;
    std::fs::write(on_book.join("team/before.md"), "# Before\n").unwrap();
    within(Duration::from_secs(30), "the page on the Air", || async { text(&on_air, "before.md").is_some() }).await;

    book.stop();
    let link_json = book.home.path().join("link.json");
    let mut link: Value = serde_json::from_slice(&std::fs::read(&link_json).unwrap()).unwrap();
    link["worker"]["cloud"] = json!(true);
    link["worker"]["enabled"] = json!(true);
    link["central"]["addrs"] = json!([says_so]);
    std::fs::write(&link_json, link.to_string()).unwrap();
    std::fs::remove_dir_all(store_of(&book, &ws)).unwrap();
    std::fs::write(on_book.join("team/after.md"), "# After\n").unwrap();
    book.restart().await;
    within(Duration::from_secs(10), "the cloud machine linked", || async {
        let info: Value = book.call("link.get", json!({})).await;
        info["worker"]["cloud"] == json!(true) && info["state"]["kind"] == json!("connected")
    })
    .await;

    tokio::time::sleep(PAST_TWO_CHECKS).await;
    assert_eq!(pages(&on_air), ["before.md"]);
    assert!(!store_of(&book, &ws).exists(), "a cloud machine started a round");
}

/// A workspace whose team files are off has no round: its page stays on
/// the Mac that wrote it, while another workspace whose team files are on
/// goes between the Macs in the same checks.
#[tokio::test]
async fn a_workspace_with_team_files_off_has_no_round() {
    let (mut mini, book, air) = account_of().await;
    let first = workspaces(&mini).await.remove(0);
    let other: moonlet_proto::types::Workspace = mini.call("workspace.create", json!({ "name": "Acme", "color": "clay" })).await;
    let off = other.id;
    for d in [&book, &air] {
        within(Duration::from_secs(10), "the second workspace on every Mac", || async {
            workspaces(d).await.contains(&off)
        })
        .await;
    }
    let (on_book, on_air) = (wiki_of(&book, &first), wiki_of(&air, &first));
    let (off_book, off_air) = (wiki_of(&book, &off), wiki_of(&air, &off));
    on(&mut mini, &first).await;
    std::fs::write(on_book.join("team/on.md"), "# On\n").unwrap();
    std::fs::write(off_book.join("team/off.md"), "# Off\n").unwrap();
    within(Duration::from_secs(30), "the page of the workspace that is on", || async {
        text(&on_air, "on.md").is_some()
    })
    .await;
    tokio::time::sleep(PAST_TWO_CHECKS).await;
    assert_eq!(pages(&off_air), Vec::<String>::new());
    assert!(!store_of(&book, &off).exists(), "a round was made for a workspace that is off");
    assert!(store_of(&book, &first).exists());
}

/// A stand-in for the central host at `to`: forwards each connection,
/// frame by frame, and sets what the host answers about `synced_folders`
/// to `says`, or takes it out (a host from before 6c). Gives its address.
async fn host_saying(to: String, says: Option<bool>) -> String {
    use moonlet_proto::{Frame, Message, read_frame, write_frame};
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap().to_string();
    tokio::spawn(async move {
        loop {
            let Ok((client, _)) = listener.accept().await else { return };
            let Ok(host) = tokio::net::TcpStream::connect(&to).await else { continue };
            let (mut from_client, mut to_client) = client.into_split();
            let (mut from_host, mut to_host) = host.into_split();
            tokio::spawn(async move {
                while let Ok(Some(frame)) = read_frame(&mut from_client).await {
                    if write_frame(&mut to_host, &frame).await.is_err() {
                        return;
                    }
                }
            });
            tokio::spawn(async move {
                while let Ok(Some(mut frame)) = read_frame(&mut from_host).await {
                    if let Frame::Json(Message::Response { result: Some(Value::Object(r)), .. }) = &mut frame {
                        match says {
                            Some(v) => r.get_mut("synced_folders").map(|f| *f = json!(v)).unwrap_or(()),
                            None => drop(r.remove("synced_folders")),
                        }
                    }
                    if write_frame(&mut to_client, &frame).await.is_err() {
                        return;
                    }
                }
            });
        }
    });
    addr
}

/// A central host whose `worker.register` reply says nothing of synced
/// folders (one from before 6c) gets no round: the page the MacBook has
/// never reaches the Air, while a central host that answers does.
#[tokio::test]
async fn a_central_host_from_before_synced_folders_gets_no_round() {
    let (mini, addr) = central().await;
    let old = host_saying(addr.clone(), None).await;
    let book = mac(BOOK, "Alex's MacBook Pro", json!({})).await;
    let air = mac(AIR, "Alex's MacBook Air", json!({})).await;
    link(&book, &mini, &old, "Alex's MacBook Pro").await;
    link(&air, &mini, &addr, "Alex's MacBook Air").await;
    for d in [&mini, &book, &air] {
        within(Duration::from_secs(10), "every member known", || async { known(d).await == 3 }).await;
    }
    let mut mini = mini;
    let ws = workspaces(&mini).await.remove(0);
    let (on_book, on_air) = (wiki_of(&book, &ws), wiki_of(&air, &ws));
    on(&mut mini, &ws).await;
    std::fs::write(on_book.join("team/naming.md"), "# Naming\nkebab-case\n").unwrap();
    // Both Macs are linked again after the central host's restart: only then
    // does the MacBook know that team files are on, and could make a round.
    // The Air, whose central host answers, does make one.
    within(Duration::from_secs(30), "the MacBook linked again, with team files on", || async {
        let link: Value = book.call("link.get", json!({})).await;
        link["state"]["kind"] == json!("connected") && listed(&book, &ws).await["team_files"] == json!(true)
    })
    .await;
    within(Duration::from_secs(30), "a round of the Air", || async { store_of(&air, &ws).exists() }).await;
    tokio::time::sleep(PAST_TWO_CHECKS).await;
    assert_eq!(pages(&on_air), Vec::<String>::new());
    assert!(!store_of(&book, &ws).exists(), "a round was made with a central host that keeps no folders");
    // The MacBook is linked, only to a central host that keeps no folders:
    // its list says nothing of a sync, never that it is offline.
    assert_eq!(listed(&book, &ws).await.get("sync"), None);
}

/// A member whose own head cannot be read (nor any night's copy) takes
/// the central host's tree at its next round: its wiki then holds the
/// central host's pages, and the page only it had is gone, not offered to
/// the others.
#[tokio::test]
async fn a_member_whose_head_is_lost_takes_the_central_hosts_pages() {
    let (mut mini, mut book, air) = account_of().await;
    let ws = workspaces(&mini).await.remove(0);
    let (on_book, on_air) = (wiki_of(&book, &ws), wiki_of(&air, &ws));
    on(&mut mini, &ws).await;
    std::fs::write(on_book.join("team/shared.md"), "# Shared\n").unwrap();
    within(Duration::from_secs(30), "the shared page on the Air", || async { text(&on_air, "shared.md").is_some() }).await;
    let head = store_of(&book, &ws).join("head.json");
    within(Duration::from_secs(10), "the MacBook's head on disk", || async { head.exists() }).await;

    // The MacBook is off; its head is lost, and the Air writes a page.
    book.stop();
    std::fs::write(&head, "{").unwrap();
    for night in std::fs::read_dir(store_of(&book, &ws).join("nights")).into_iter().flatten().flatten() {
        std::fs::write(night.path(), "{").unwrap();
    }
    std::fs::write(on_book.join("team/only-book.md"), "# Only here\n").unwrap();
    std::fs::write(on_air.join("team/from-air.md"), "# From the Air\n").unwrap();
    book.restart().await;

    within(Duration::from_secs(30), "the MacBook's wiki as the central host's", || async {
        pages(&on_book) == ["from-air.md", "shared.md"]
    })
    .await;
    assert_eq!(text(&on_book, "from-air.md").as_deref(), Some("# From the Air\n"));
    // Not offered to the others.
    tokio::time::sleep(PAST_TWO_CHECKS).await;
    assert_eq!(pages(&on_air), ["from-air.md", "shared.md"]);
    assert_eq!(pages(&on_book), ["from-air.md", "shared.md"]);
}

/// The copies in a wiki's `conflicts/` folder, by name: not one still
/// being written, under a name of its own until it is whole.
fn set_asides(wiki: &Path) -> Vec<String> {
    let mut names: Vec<String> = std::fs::read_dir(wiki.join("conflicts"))
        .into_iter()
        .flatten()
        .flatten()
        .map(|e| e.file_name().to_string_lossy().into_owned())
        .filter(|name| name.ends_with(".md"))
        .collect();
    names.sort();
    names
}

/// The marker line each host writes at the top of a page with a copy set
/// aside, as X142 7a words it.
fn marker(copy: &str) -> String {
    format!("> **Changed on two hosts.** The other version is in `conflicts/{copy}` in this wiki. Keep what you want from it here, then delete this line.\n")
}

/// X142 6d: only the wiki's pages go round. A text file, a dot name, a
/// `CLAUDE.md`, a name with capitals, a link, and a copy a member names in
/// `conflicts/` itself stay on the Mac that has them, however long the
/// other member waits.
#[tokio::test]
async fn only_the_wikis_pages_go_round() {
    let (mut mini, book, air) = account_of().await;
    let ws = workspaces(&mini).await.remove(0);
    let (on_book, on_air) = (wiki_of(&book, &ws), wiki_of(&air, &ws));
    on(&mut mini, &ws).await;
    std::fs::write(on_book.join("team/notes.txt"), "a note\n").unwrap();
    std::fs::write(on_book.join("team/.hidden.md"), "hidden\n").unwrap();
    std::fs::write(on_book.join("CLAUDE.md"), "rules\n").unwrap();
    std::fs::write(on_book.join("team/Bad.md"), "capitals\n").unwrap();
    std::fs::write(on_book.join("team/real.md"), "# Real\n").unwrap();
    std::os::unix::fs::symlink(on_book.join("team/real.md"), on_book.join("team/link.md")).unwrap();
    std::fs::create_dir_all(on_book.join("conflicts")).unwrap();
    std::fs::write(on_book.join("conflicts/0123456789abcdef.md"), "named by a member\n").unwrap();
    std::fs::write(on_book.join("team/naming.md"), "# Naming\n").unwrap();
    within(Duration::from_secs(30), "the page on the Air", || async {
        text(&on_air, "naming.md").as_deref() == Some("# Naming\n")
    })
    .await;
    tokio::time::sleep(PAST_TWO_CHECKS).await;
    assert_eq!(pages(&on_air), vec!["naming.md".to_string(), "real.md".to_string()]);
    assert!(!on_air.join("CLAUDE.md").exists());
    assert_eq!(set_asides(&on_air), Vec::<String>::new());
}

/// X142 7a with three daemons: the MacBook and the Air change one page
/// while apart. Every host ends with the same winning text, the losing one
/// set aside as `conflicts/<16 hex>.md`, and the marker line at the top of
/// the page on its own disk. Deleting the line on the MacBook clears the
/// mark on every host; the copy itself stays, kept 30 days.
#[tokio::test]
async fn two_members_changing_one_page_apart_end_with_the_page_a_copy_and_the_mark_everywhere() {
    let (mut mini, book, air) = account_of().await;
    let ws = workspaces(&mini).await.remove(0);
    let (on_mini, on_book, on_air) = (wiki_of(&mini, &ws), wiki_of(&book, &ws), wiki_of(&air, &ws));
    let (from_book, from_air) = ("# Naming\nkebab-case\n", "# Naming\nsnake_case\n");
    std::fs::write(on_book.join("team/naming.md"), from_book).unwrap();
    std::fs::write(on_air.join("team/naming.md"), from_air).unwrap();
    on(&mut mini, &ws).await;

    let hosts = [&on_mini, &on_book, &on_air];
    let settled = || {
        let copies: Vec<Vec<String>> = hosts.iter().map(|w| set_asides(w)).collect();
        let pages: Vec<Option<String>> = hosts.iter().map(|w| text(w, "naming.md")).collect();
        (copies, pages)
    };
    within(Duration::from_secs(30), "one copy and one marked page on every host", || async {
        let (copies, pages) = settled();
        copies.iter().all(|c| c.len() == 1 && *c == copies[0])
            && pages.iter().all(|p| p.is_some() && *p == pages[0] && p.as_deref().unwrap().starts_with(&marker(&copies[0][0])))
    })
    .await;
    let (copies, pages) = settled();
    let copy = &copies[0][0];
    assert_eq!(copy.len(), 19, "{copy}");
    assert!(copy.strip_suffix(".md").unwrap().bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f')), "{copy}");
    let won = pages[0].as_deref().unwrap().strip_prefix(&marker(copy)).unwrap().to_string();
    let lost = if won == from_book { from_air } else { from_book };
    assert!(won == from_book || won == from_air, "{won}");
    for w in hosts {
        assert_eq!(std::fs::read_to_string(w.join("conflicts").join(copy)).unwrap(), lost);
    }

    std::fs::write(on_book.join("team/naming.md"), &won).unwrap();
    within(Duration::from_secs(30), "the mark cleared on every host", || async {
        hosts.iter().all(|w| text(w, "naming.md").as_deref() == Some(won.as_str()))
    })
    .await;
    tokio::time::sleep(PAST_TWO_CHECKS).await;
    for w in hosts {
        assert_eq!(text(w, "naming.md").as_deref(), Some(won.as_str()));
        assert_eq!(set_asides(w), vec![copy.clone()], "the copy stays, kept 30 days");
    }
}

/// X142 12: team files go on where every host already has the same page,
/// made on each apart. It stays as it is on every host: no copy is set
/// aside, and no marker line is written.
#[tokio::test]
async fn a_page_the_same_on_every_host_before_the_first_sync_gets_no_copy() {
    let (mut mini, book, air) = account_of().await;
    let ws = workspaces(&mini).await.remove(0);
    let hosts = [wiki_of(&mini, &ws), wiki_of(&book, &ws), wiki_of(&air, &ws)];
    for w in &hosts {
        std::fs::write(w.join("team/naming.md"), "# Naming\nkebab-case\n").unwrap();
    }
    std::fs::write(hosts[1].join("team/after.md"), "# After\n").unwrap();
    on(&mut mini, &ws).await;
    within(Duration::from_secs(30), "the MacBook's other page on every host", || async { hosts.iter().all(|w| text(w, "after.md").is_some()) }).await;
    tokio::time::sleep(PAST_TWO_CHECKS).await;
    for w in &hosts {
        assert_eq!(text(w, "naming.md").as_deref(), Some("# Naming\nkebab-case\n"));
        assert_eq!(set_asides(w), Vec::<String>::new());
    }
}

/// X142 7b with three daemons: the MacBook and the Air each add a line to
/// `index.md` while apart. Every host ends with both lines, nothing set
/// aside and no marker line.
#[tokio::test]
async fn two_members_adding_to_the_index_apart_end_with_both_lines_everywhere() {
    let (mut mini, book, air) = account_of().await;
    let ws = workspaces(&mini).await.remove(0);
    let (on_mini, on_book, on_air) = (wiki_of(&mini, &ws), wiki_of(&book, &ws), wiki_of(&air, &ws));
    std::fs::write(on_book.join("index.md"), "# Team wiki\n- [Naming](team/naming.md)\n").unwrap();
    std::fs::write(on_air.join("index.md"), "# Team wiki\n- [Deploys](team/deploys.md)\n").unwrap();
    on(&mut mini, &ws).await;
    let index = |w: &Path| std::fs::read_to_string(w.join("index.md")).ok();
    let hosts = [&on_mini, &on_book, &on_air];
    within(Duration::from_secs(30), "both lines on every host", || async {
        hosts.iter().all(|w| index(w).is_some_and(|t| t.contains("- [Naming](team/naming.md)\n") && t.contains("- [Deploys](team/deploys.md)\n")))
    })
    .await;
    tokio::time::sleep(PAST_TWO_CHECKS).await;
    let first = index(&on_mini).unwrap();
    assert!(first == "# Team wiki\n- [Naming](team/naming.md)\n- [Deploys](team/deploys.md)\n" || first == "# Team wiki\n- [Deploys](team/deploys.md)\n- [Naming](team/naming.md)\n", "{first}");
    for w in hosts {
        assert_eq!(index(w).as_deref(), Some(first.as_str()));
        assert_eq!(set_asides(w), Vec::<String>::new());
    }
}

/// X142 8: a page written on a member reaches the central host's own wiki
/// within seconds, with every timer ten minutes away: the member's watcher
/// starts a round once its wiki has been quiet 800 ms, and the central host
/// writes what it took out at once.
#[tokio::test]
async fn a_page_change_starts_a_round_with_no_timer() {
    let (mut mini, book, _air) = account_with(SLOW).await;
    let ws = workspaces(&mini).await.remove(0);
    let (on_mini, on_book) = (wiki_of(&mini, &ws), wiki_of(&book, &ws));
    on(&mut mini, &ws).await;
    tokio::time::sleep(PAST_TWO_CHECKS).await;
    std::fs::write(on_book.join("team/naming.md"), "# Naming\nkebab-case\n").unwrap();
    within(Duration::from_secs(10), "the page on the central host", || async {
        text(&on_mini, "naming.md").as_deref() == Some("# Naming\nkebab-case\n")
    })
    .await;
}

/// X142 10c: a member's round that panics ends only that round: the next
/// ones take its page to the central host, and the log says a round ended
/// early without the panic's words, which may name a page; nor does its
/// stderr.
#[tokio::test]
async fn a_round_that_panics_leaves_the_next_rounds_and_its_words_out_of_the_log() {
    let (mut mini, addr) = central().await;
    let book = mac_with(BOOK, "Alex's MacBook Pro", json!({}), &[("MOONLET_TEST_TEAM_WATCH_MS", "200"), ("MOONLET_TEST_WIKI_EVERY_MS", "200"), ("MOONLET_TEST_WIKI_GAP_MS", "0"), ("MOONLET_TEST_WIKI_PANIC_ONCE", "stopped at team/secret-plans.md")]).await;
    link(&book, &mini, &addr, "Alex's MacBook Pro").await;
    for d in [&mini, &book] {
        within(Duration::from_secs(10), "both known", || async { known(d).await == 2 }).await;
    }
    let ws = workspaces(&mini).await.remove(0);
    let (on_mini, on_book) = (wiki_of(&mini, &ws), wiki_of(&book, &ws));
    std::fs::write(on_book.join("team/naming.md"), "# Naming\n").unwrap();
    on(&mut mini, &ws).await;
    within(Duration::from_secs(30), "the page on the central host", || async { text(&on_mini, "naming.md").is_some() }).await;
    let log = std::fs::read_to_string(book.home.path().join("logs/moonletd.log")).unwrap();
    assert!(log.contains("a wiki round ended early"), "the panic happened");
    assert!(!log.contains("secret-plans"), "the panic's words are not logged");
    let err = std::fs::read_to_string(book.home.path().join("logs/stderr.log")).unwrap();
    assert!(err.contains("panicked"), "the panic is told on stderr: {err}");
    assert!(!err.contains("secret-plans"), "with no words of it: {err}");
}

/// X142 10c: a panic whose line cannot be written to stderr still ends
/// only its round: the daemon goes on, and the next round sends the page.
#[tokio::test]
async fn a_round_that_panics_with_stderr_gone_leaves_the_daemon_running() {
    let (mut mini, addr) = central().await;
    let home = tempfile::tempdir().unwrap();
    std::fs::write(home.path().join("link.json"), json!({ "central": null, "worker": { "id": BOOK, "name": "Alex's MacBook Pro", "enabled": false } }).to_string()).unwrap();
    // The daemon's stderr is a pipe whose only reader goes once it runs:
    // every write to it fails from then on.
    let stderr = home.path().join("logs/stderr.log");
    std::fs::create_dir_all(stderr.parent().unwrap()).unwrap();
    assert!(std::process::Command::new("mkfifo").arg(&stderr).status().unwrap().success());
    let reader = std::fs::OpenOptions::new().read(true).write(true).open(&stderr).unwrap();
    let env: Vec<(&str, &str)> = [("MOONLET_MOBILE_ADDRS", "127.0.0.2"), ("MOONLET_TEST_LOAD", "0.5"), ("MOONLET_TEST_WIKI_PANIC_ONCE", "stopped")].into_iter().chain(FAST.iter().copied()).collect();
    let book = Daemon::start(home, &env).await;
    std::fs::remove_file(&stderr).unwrap();
    drop(reader);
    link(&book, &mini, &addr, "Alex's MacBook Pro").await;
    for d in [&mini, &book] {
        within(Duration::from_secs(10), "both known", || async { known(d).await == 2 }).await;
    }
    let ws = workspaces(&mini).await.remove(0);
    let (on_mini, on_book) = (wiki_of(&mini, &ws), wiki_of(&book, &ws));
    std::fs::write(on_book.join("team/naming.md"), "# Naming\n").unwrap();
    on(&mut mini, &ws).await;
    within(Duration::from_secs(30), "the page on the central host", || async { text(&on_mini, "naming.md").is_some() }).await;
    let log = std::fs::read_to_string(book.home.path().join("logs/moonletd.log")).unwrap();
    assert!(log.contains("a wiki round ended early"), "the panic happened");
}

/// A process reading a pipe until this is dropped.
struct ReadBy(std::process::Child);
impl Drop for ReadBy {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

/// X142 10d: log lines that can be written neither to the log file nor to
/// stderr, as on a full disk, end nothing: the wiki's rounds go on, and
/// lines are kept again once the log file takes them.
#[tokio::test]
async fn lines_that_cannot_be_logged_leave_the_wiki_going_round() {
    let (mut mini, addr) = central().await;
    let home = tempfile::tempdir().unwrap();
    std::fs::write(home.path().join("link.json"), json!({ "central": null, "worker": { "id": BOOK, "name": "Alex's MacBook Pro", "enabled": false } }).to_string()).unwrap();
    // Both are pipes read by a `cat` until the daemon runs: every write to
    // them fails from then on.
    let (log, stderr) = (home.path().join("logs/moonletd.log"), home.path().join("logs/stderr.log"));
    std::fs::create_dir_all(log.parent().unwrap()).unwrap();
    // Opened to write as well, so a `cat` ends only when it is killed.
    let read = |pipe: &Path, to: std::process::Stdio| {
        let pipe = std::fs::OpenOptions::new().read(true).write(true).open(pipe).unwrap();
        ReadBy(std::process::Command::new("cat").stdin(pipe).stdout(to).spawn().unwrap())
    };
    let readers = [&log, &stderr].map(|pipe| {
        assert!(std::process::Command::new("mkfifo").arg(pipe).status().unwrap().success());
        read(pipe, std::process::Stdio::null())
    });
    let env: Vec<(&str, &str)> = [("MOONLET_MOBILE_ADDRS", "127.0.0.2"), ("MOONLET_TEST_LOAD", "0.5"), ("MOONLET_TEST_WIKI_PANIC_ONCE", "stopped")].into_iter().chain(FAST.iter().copied()).collect();
    let book = Daemon::start(home, &env).await;
    drop(readers);
    link(&book, &mini, &addr, "Alex's MacBook Pro").await;
    for d in [&mini, &book] {
        within(Duration::from_secs(10), "both known", || async { known(d).await == 2 }).await;
    }
    let ws = workspaces(&mini).await.remove(0);
    let (on_mini, on_book) = (wiki_of(&mini, &ws), wiki_of(&book, &ws));
    std::fs::write(on_book.join("team/naming.md"), "# Naming\n").unwrap();
    // The first round panics, so the loop itself logs a line.
    on(&mut mini, &ws).await;
    within(Duration::from_secs(30), "the page on the central host", || async { text(&on_mini, "naming.md").is_some() }).await;

    let kept = tempfile::NamedTempFile::new().unwrap();
    let _reader = read(&log, kept.reopen().unwrap().into());
    mini.restart().await;
    within(Duration::from_secs(30), "a line logged again", || async { std::fs::metadata(kept.path()).unwrap().len() > 0 }).await;
}

/// The member's puts `d`, the central host, has answered.
fn puts_answered(d: &Daemon) -> usize {
    std::fs::read_to_string(d.home.path().join("logs/moonletd.log")).unwrap_or_default().matches("method=\"folder.put\"").count()
}

/// X142 10c: a page changed every tenth of a second for three seconds
/// starts rounds at least the gap apart, never one per change.
#[tokio::test]
async fn rounds_on_a_page_changing_all_the_time_run_at_least_the_gap_apart() {
    const GAP: &[(&str, &str)] = &[("MOONLET_TEST_TEAM_WATCH_MS", "600000"), ("MOONLET_TEST_WIKI_EVERY_MS", "600000"), ("MOONLET_TEST_WIKI_QUIET_MS", "50"), ("MOONLET_TEST_WIKI_GAP_MS", "1500")];
    let (mut mini, book, mut air) = account_with(GAP).await;
    let ws = workspaces(&mini).await.remove(0);
    let (on_mini, on_book) = (wiki_of(&mini, &ws), wiki_of(&book, &ws));
    on(&mut mini, &ws).await;
    tokio::time::sleep(PAST_TWO_CHECKS).await;
    // Off: only the MacBook's rounds are counted.
    air.stop();
    let before = puts_answered(&mini);
    for n in 0..30 {
        std::fs::write(on_book.join("team/naming.md"), format!("# Naming\n{n}\n")).unwrap();
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    within(Duration::from_secs(10), "the last change on the central host", || async { text(&on_mini, "naming.md").as_deref() == Some("# Naming\n29\n") }).await;
    let puts = puts_answered(&mini) - before;
    assert!((1..=4).contains(&puts), "{puts} rounds in about three seconds");
}

/// X142 8: a Mac asleep while another member changed the wiki catches up
/// as it wakes, with no step of the user's and every timer ten minutes
/// away. (Its sleep here is `power.simulate`; how long it slept does not
/// matter, two days or a minute.)
#[tokio::test]
async fn a_mac_waking_catches_up_with_the_wiki() {
    let (mut mini, book, air) = account_with(SLOW).await;
    let ws = workspaces(&mini).await.remove(0);
    let (on_mini, on_book, on_air) = (wiki_of(&mini, &ws), wiki_of(&book, &ws), wiki_of(&air, &ws));
    std::fs::write(on_mini.join("team/first.md"), "# First\n").unwrap();
    on(&mut mini, &ws).await;
    // The Air's sleep here stops no round of its own, so one still on its
    // way would bring it the page: it has had its first round, and every
    // round after that is done.
    within(Duration::from_secs(30), "the first page on both members", || async { text(&on_air, "first.md").is_some() && text(&on_book, "first.md").is_some() }).await;
    within(Duration::from_secs(30), "every round done", || async {
        let before = puts_answered(&mini);
        tokio::time::sleep(PAST_TWO_CHECKS).await;
        puts_answered(&mini) == before
    })
    .await;
    let _: Value = air.call("power.simulate", json!({ "event": "sleep" })).await;
    std::fs::write(on_book.join("team/naming.md"), "# Naming\nkebab-case\n").unwrap();
    within(Duration::from_secs(10), "the page on the central host", || async { text(&on_mini, "naming.md").is_some() }).await;
    tokio::time::sleep(PAST_TWO_CHECKS).await;
    assert_eq!(text(&on_air, "naming.md"), None, "nothing reached the Air while it slept");
    let _: Value = air.call("power.simulate", json!({ "event": "wake" })).await;
    within(Duration::from_secs(10), "the page on the Air after its wake", || async {
        text(&on_air, "naming.md").as_deref() == Some("# Naming\nkebab-case\n")
    })
    .await;
}

/// X142 8: a member whose link to the central host dropped catches up as
/// it comes back: the central host restarts while the Air holds nothing of
/// a page the MacBook wrote, and once the Air is linked again the page is
/// there, with every timer ten minutes away.
#[tokio::test]
async fn a_member_catches_up_with_the_wiki_when_its_link_comes_back() {
    let (mut mini, book, air) = account_with(SLOW).await;
    let ws = workspaces(&mini).await.remove(0);
    let (on_mini, on_book, on_air) = (wiki_of(&mini, &ws), wiki_of(&book, &ws), wiki_of(&air, &ws));
    std::fs::write(on_mini.join("team/first.md"), "# First\n").unwrap();
    on(&mut mini, &ws).await;
    // A round the relink started would bring the page to the Air, so the
    // first page has reached both members and every round is done.
    within(Duration::from_secs(30), "the first page on both members", || async { text(&on_air, "first.md").is_some() && text(&on_book, "first.md").is_some() }).await;
    within(Duration::from_secs(30), "every round done", || async {
        let before = puts_answered(&mini);
        tokio::time::sleep(PAST_TWO_CHECKS).await;
        puts_answered(&mini) == before
    })
    .await;
    std::fs::write(on_book.join("team/naming.md"), "# Naming\nkebab-case\n").unwrap();
    within(Duration::from_secs(10), "the page on the central host", || async { text(&on_mini, "naming.md").is_some() }).await;
    tokio::time::sleep(PAST_TWO_CHECKS).await;
    assert_eq!(text(&on_air, "naming.md"), None, "nothing reached the Air yet");
    mini.restart().await;
    within(Duration::from_secs(30), "the page on the Air once linked again", || async {
        text(&on_air, "naming.md").as_deref() == Some("# Naming\nkebab-case\n")
    })
    .await;
}

/// X142 11: the central host turned team files on while a member was off:
/// back, the member hears of it with its first account exchange, which
/// starts a round, with every timer ten minutes away. Its rounds wait for
/// nothing here, so the one its link's return starts is over before that.
#[tokio::test]
async fn a_switch_on_made_while_a_member_was_off_is_caught_up_with_no_timer() {
    let timers: Vec<(&'static str, &'static str)> = SLOW.iter().copied().chain([("MOONLET_TEST_WIKI_QUIET_MS", "0"), ("MOONLET_TEST_WIKI_GAP_MS", "0")]).collect();
    let (mut mini, mut book, _air) = account_with(&timers).await;
    let ws = workspaces(&mini).await.remove(0);
    let (on_mini, on_book) = (wiki_of(&mini, &ws), wiki_of(&book, &ws));
    book.stop();
    on(&mut mini, &ws).await;
    tokio::time::sleep(PAST_TWO_CHECKS).await;
    std::fs::write(on_mini.join("team/naming.md"), "# Naming\nkebab-case\n").unwrap();
    let head = store_of(&mini, &ws).join("head.json");
    within(Duration::from_secs(15), "the page in the central host's head", || async {
        std::fs::read_to_string(&head).is_ok_and(|h| h.contains("team/naming.md"))
    })
    .await;
    book.restart().await;
    within(Duration::from_secs(20), "the page on the MacBook", || async {
        text(&on_book, "naming.md").as_deref() == Some("# Naming\nkebab-case\n")
    })
    .await;
}

/// Every timer short, and the wiki read again every second, so a day's
/// copy edited by hand is found soon.
const DAYS: &[(&str, &str)] = &[("MOONLET_TEST_TEAM_WATCH_MS", "200"), ("MOONLET_TEST_WIKI_EVERY_MS", "200"), ("MOONLET_TEST_WIKI_GAP_MS", "0"), ("MOONLET_TEST_WIKI_REREAD_MS", "1000")];

/// X142 8: every page is read again once the re-read time is over, though
/// nothing of it changed: the text a Mac keeps of a page for the rounds,
/// damaged on its disk, is whole again.
#[tokio::test]
async fn every_page_is_read_again_in_time_though_none_changed() {
    let (mut mini, book, _air) = account_with(DAYS).await;
    let ws = workspaces(&mini).await.remove(0);
    let (on_mini, on_book) = (wiki_of(&mini, &ws), wiki_of(&book, &ws));
    on(&mut mini, &ws).await;
    let page = "# Naming\nkebab-case\n";
    std::fs::write(on_book.join("team/naming.md"), page).unwrap();
    within(Duration::from_secs(30), "the page on the central host", || async { text(&on_mini, "naming.md").as_deref() == Some(page) }).await;
    let folders = std::fs::read_dir(store_of(&book, &ws).join("objects")).unwrap();
    let kept = folders
        .flat_map(|f| std::fs::read_dir(f.unwrap().path()).unwrap())
        .map(|f| f.unwrap().path())
        .find(|f| std::fs::read_to_string(f).is_ok_and(|t| t == page))
        .expect("the page's text in the MacBook's store");
    std::fs::write(&kept, "# Naming\nkebab-cas_\n").unwrap();
    within(Duration::from_secs(15), "the text whole again", || async { std::fs::read_to_string(&kept).is_ok_and(|t| t == page) }).await;
}

/// Writes `text` as page `team/<page>` of day `day`'s copy of the wiki
/// beside `wiki`.
fn day_page(wiki: &Path, day: &str, page: &str, text: &str) {
    let dir = wiki.parent().unwrap().join("history").join(day).join("wiki/team");
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join(page), text).unwrap();
}

/// A page of day `day`'s copy beside `wiki`.
fn day_text(wiki: &Path, day: &str, page: &str) -> Option<String> {
    std::fs::read_to_string(wiki.parent().unwrap().join("history").join(day).join("wiki/team").join(page)).ok()
}

/// Day `day`'s copy beside `wiki` with `gone` out of it and `kept` still
/// there as `text`. A member replaces a day with two renames, so for an
/// instant the day has no folder and `gone` is gone from it: a wait for
/// "gone" alone is also true then, and a read of the day right after it
/// finds nothing. This is the whole state to wait for.
fn day_without(wiki: &Path, day: &str, gone: &str, kept: &str, text: &str) -> bool {
    day_text(wiki, day, gone).is_none() && day_text(wiki, day, kept).as_deref() == Some(text)
}

/// X142 9a: the days of a member's copies of the wiki are the central
/// host's: a day it keeps reaches every member whole, read-only, over
/// what the member had for that day; a day it keeps none of goes from
/// the member; a member's copy edited by hand is replaced; and a page
/// put back from a day on one member reaches the others.
#[tokio::test]
async fn a_members_days_of_the_wiki_are_the_central_hosts() {
    use std::os::unix::fs::PermissionsExt;
    let (mut mini, book, air) = account_with(DAYS).await;
    let ws = workspaces(&mini).await.remove(0);
    let (on_mini, on_book, on_air) = (wiki_of(&mini, &ws), wiki_of(&book, &ws), wiki_of(&air, &ws));
    day_page(&on_mini, "2026-12-10", "rules.md", "# Rules\nthe central host's\n");
    day_page(&on_book, "2026-12-10", "rules.md", "# Rules\nthe MacBook's own\n");
    day_page(&on_book, "2026-12-01", "old.md", "# Old\n");
    on(&mut mini, &ws).await;
    let central = Some("# Rules\nthe central host's\n");
    within(Duration::from_secs(30), "the central host's day on both members", || async {
        day_text(&on_book, "2026-12-10", "rules.md").as_deref() == central && day_text(&on_air, "2026-12-10", "rules.md").as_deref() == central
    })
    .await;
    within(Duration::from_secs(10), "the MacBook's day the central host lacks gone", || async { !on_book.parent().unwrap().join("history/2026-12-01").exists() }).await;
    let copy = on_book.parent().unwrap().join("history/2026-12-10/wiki/team/rules.md");
    assert_eq!(std::fs::metadata(&copy).unwrap().permissions().mode() & 0o777, 0o400);
    // Edited by hand: the central host's copy again.
    std::fs::set_permissions(&copy, std::fs::Permissions::from_mode(0o600)).unwrap();
    std::fs::write(&copy, "edited\n").unwrap();
    within(Duration::from_secs(15), "the edited copy replaced", || async { day_text(&on_book, "2026-12-10", "rules.md").as_deref() == central }).await;
    // Put back from that day on the MacBook: on the Air too.
    std::fs::copy(&copy, on_book.join("team/rules.md")).unwrap();
    within(Duration::from_secs(15), "the page put back on the Air", || async { text(&on_air, "rules.md").as_deref() == central }).await;
}

/// X142 9a (Kevin a596 D1): a page purged after a day was copied leaves
/// that day on every host: the central host neither lists nor sends it,
/// and the copies already on the members lose it; the day's other pages
/// stay.
#[tokio::test]
async fn a_page_purged_after_a_day_was_copied_is_in_no_hosts_days() {
    use sha2::{Digest, Sha256};
    let (mut mini, book, air) = account_with(DAYS).await;
    let ws = workspaces(&mini).await.remove(0);
    let (on_mini, on_book, on_air) = (wiki_of(&mini, &ws), wiki_of(&book, &ws), wiki_of(&air, &ws));
    day_page(&on_mini, "2026-12-10", "rules.md", "# Rules\n");
    day_page(&on_mini, "2026-12-10", "secret.md", "# Secret\n");
    on(&mut mini, &ws).await;
    within(Duration::from_secs(30), "the day on both members", || async {
        day_text(&on_book, "2026-12-10", "secret.md").is_some() && day_text(&on_air, "2026-12-10", "secret.md").is_some()
    })
    .await;
    let account: Value = serde_json::from_slice(&std::fs::read(mini.home.path().join("account.json")).unwrap()).unwrap();
    let member = account["member"].as_str().unwrap().to_string();
    let id = Sha256::digest(format!("wiki\0{ws}\0team/secret.md")).iter().map(|b| format!("{b:02x}")).collect::<String>();
    write_into_own_log(&mut mini, "folder_purge", &id, "through", json!({ "ms": now_ms(), "n": 0, "member": member })).await;
    within(Duration::from_secs(30), "the purged page gone from every host's day", || async {
        [&on_mini, &on_book, &on_air].iter().all(|w| day_without(w, "2026-12-10", "secret.md", "rules.md", "# Rules\n"))
    })
    .await;
    for w in [&on_mini, &on_book, &on_air] {
        assert_eq!(day_text(w, "2026-12-10", "rules.md").as_deref(), Some("# Rules\n"));
    }
}

/// X142 9b: the central host's app turns a workspace's team files on, and
/// a page goes round; it purges the page, and it leaves every host. A
/// member's app is told only the central host does either.
#[tokio::test]
async fn the_apps_switch_and_purge_reach_every_host() {
    let (mini, book, air) = account_of().await;
    let ws = workspaces(&mini).await.remove(0);
    let (on_mini, on_book, on_air) = (wiki_of(&mini, &ws), wiki_of(&book, &ws), wiki_of(&air, &ws));
    let on_err = book.try_call("team.set_files", json!({ "workspace": ws, "enabled": true })).await.unwrap_err();
    assert!(on_err.contains("only the central host"), "{on_err}");
    let purge_err = book.try_call("team.purge_folder", json!({ "workspace": ws, "path": "team/naming.md" })).await.unwrap_err();
    assert!(purge_err.contains("only the central host"), "{purge_err}");
    let _: Value = mini.call("team.set_files", json!({ "workspace": ws, "enabled": true })).await;
    std::fs::write(on_book.join("team/naming.md"), "# Naming\nkebab-case\n").unwrap();
    within(Duration::from_secs(30), "the page on every host", || async {
        [&on_mini, &on_air].iter().all(|w| text(w, "naming.md").is_some())
    })
    .await;
    let _: Value = mini.call("team.purge_folder", json!({ "workspace": ws, "path": "team/naming.md" })).await;
    within(Duration::from_secs(30), "the page purged from every host", || async {
        [&on_mini, &on_book, &on_air].iter().all(|w| text(w, "naming.md").is_none())
    })
    .await;
    tokio::time::sleep(PAST_TWO_CHECKS).await;
    assert!([&on_mini, &on_book, &on_air].iter().all(|w| text(w, "naming.md").is_none()), "never back");
}

/// Every file under `dir`, with its bytes.
fn files_under(dir: &Path) -> Vec<(PathBuf, Vec<u8>)> {
    let mut out = vec![];
    for e in std::fs::read_dir(dir).into_iter().flatten().flatten() {
        match e.file_type() {
            Ok(t) if t.is_dir() => out.extend(files_under(&e.path())),
            _ => out.extend(std::fs::read(e.path()).ok().map(|b| (e.path(), b))),
        }
    }
    out
}

/// Where `d` still has `page` of workspace `ws`'s wiki, its text `text`:
/// its wiki, its day's copy, its store's text or a list of its store.
fn left_of(d: &Daemon, ws: &str, page: &str, text: &str) -> Vec<String> {
    let (wiki, store) = (wiki_of(d, ws), store_of(d, ws));
    let mut out = vec![];
    if wiki.join("team").join(page).exists() {
        out.push("wiki".to_string());
    }
    if day_text(&wiki, "2026-12-10", page).is_some() {
        out.push("day".to_string());
    }
    for (file, bytes) in files_under(&store) {
        let says = String::from_utf8_lossy(&bytes);
        if says.contains(text) || says.contains(page) {
            out.push(file.strip_prefix(&store).unwrap().display().to_string());
        }
    }
    out
}

const SECRET: &str = "# Secret\nnever to be kept\n";

/// Three Macs in step with a page `secret.md`, a page `naming.md`, both in
/// a day's copy too, and the head as it is now kept as a night's copy.
async fn in_step_with_a_secret() -> (Daemon, Daemon, Daemon, String) {
    let (mini, book, air) = account_with(DAYS).await;
    let ws = workspaces(&mini).await.remove(0);
    let on_mini = wiki_of(&mini, &ws);
    for (page, words) in [("secret.md", SECRET), ("naming.md", "# Naming\n")] {
        std::fs::write(on_mini.join("team").join(page), words).unwrap();
        day_page(&on_mini, "2026-12-10", page, words);
    }
    switch(&mini, &ws, true).await;
    let all = [&mini, &book, &air];
    within(Duration::from_secs(30), "the pages, their day and their heads on every host", || async {
        all.iter().all(|d| {
            let w = wiki_of(d, &ws);
            let there = |page: &str| text(&w, page).is_some() && day_text(&w, "2026-12-10", page).is_some();
            there("secret.md") && there("naming.md") && std::fs::read_to_string(store_of(d, &ws).join("head.json")).is_ok_and(|h| h.contains("secret.md"))
        })
    })
    .await;
    for d in all {
        let store = store_of(d, &ws);
        std::fs::create_dir_all(store.join("nights")).unwrap();
        std::fs::copy(store.join("head.json"), store.join("nights/2026-12-10.json")).unwrap();
    }
    (mini, book, air, ws)
}

/// The warnings in `d`'s log with `words` that name workspace `ws`.
fn warned(d: &Daemon, ws: &str, words: &str) -> usize {
    let log = std::fs::read_to_string(d.home.path().join("logs/moonletd.log")).unwrap();
    log.lines().filter(|l| l.contains("WARN") && l.contains(words) && l.contains(&format!("workspace={ws}"))).count()
}

/// Damages the head in `store` and each night's copy of it.
fn lose_head(store: &Path) {
    std::fs::write(store.join("head.json"), "{").unwrap();
    for night in std::fs::read_dir(store.join("nights")).into_iter().flatten().flatten() {
        std::fs::write(night.path(), "{").unwrap();
    }
}

/// Turns workspace `ws`'s team files on or off, as the central host's app.
async fn switch(mini: &Daemon, ws: &str, on: bool) {
    let _: Value = mini.call("team.set_files", json!({ "workspace": ws, "enabled": on })).await;
}

async fn purge(mini: &Daemon, ws: &str, path: &str) {
    let _: Value = mini.call("team.purge_folder", json!({ "workspace": ws, "path": path })).await;
}

/// X142 12: a page is purged and team files go off at once. Every host
/// still carries the purge out, on its own: the page leaves its wiki, its
/// store, the store's nights and its days. The other page stays in each.
/// On again, the purged page comes back nowhere.
#[tokio::test]
async fn a_purge_followed_by_off_is_carried_out_on_every_host() {
    let (mini, book, air, ws) = in_step_with_a_secret().await;
    let all = [&mini, &book, &air];
    purge(&mini, &ws, "team/secret.md").await;
    switch(&mini, &ws, false).await;
    within(Duration::from_secs(20), "the page gone from every host", || async { all.iter().all(|d| left_of(d, &ws, "secret.md", "never to be kept").is_empty() && day_text(&wiki_of(d, &ws), "2026-12-10", "naming.md").is_some()) }).await;
    for d in all {
        let left = left_of(d, &ws, "naming.md", "# Naming");
        assert!(["wiki", "day", "head.json", "nights/2026-12-10.json"].iter().all(|at| left.iter().any(|l| l == at)), "{left:?}");
    }
    switch(&mini, &ws, true).await;
    std::fs::write(wiki_of(&book, &ws).join("team/after.md"), "# After\n").unwrap();
    within(Duration::from_secs(30), "a new page on every host", || async { all.iter().all(|d| text(&wiki_of(d, &ws), "after.md").is_some()) }).await;
    tokio::time::sleep(PAST_TWO_CHECKS).await;
    for d in all {
        assert_eq!(left_of(d, &ws, "secret.md", "never to be kept"), Vec::<String>::new());
    }
}

/// X142 12: a Mac is away for the purge and for off. It carries the purge
/// out once the account's records reach it, team files still off. The page
/// was changed there after the purge, before the Mac heard of it: it goes
/// all the same, as its record names the version purged.
#[tokio::test]
async fn a_mac_away_for_a_purge_and_off_carries_the_purge_out_once_it_is_back() {
    let (mini, mut book, air, ws) = in_step_with_a_secret().await;
    book.stop();
    purge(&mini, &ws, "team/secret.md").await;
    switch(&mini, &ws, false).await;
    within(Duration::from_secs(20), "the page gone from the hosts that are there", || async { [&mini, &air].iter().all(|d| left_of(d, &ws, "secret.md", "never to be kept").is_empty()) }).await;
    std::fs::write(wiki_of(&book, &ws).join("team/secret.md"), "# Secret\nnever to be kept, changed\n").unwrap();
    book.restart().await;
    within(Duration::from_secs(20), "the page gone from the Mac that is back", || async { left_of(&book, &ws, "secret.md", "never to be kept").is_empty() }).await;
    assert_eq!(text(&wiki_of(&book, &ws), "naming.md").as_deref(), Some("# Naming\n"));
}

/// X142: the MacBook's second text of a page is with the old central host
/// alone, its third is not sent yet, and studio-max, which has the first, is
/// the central host now. Its app purges the page: back, the MacBook brings
/// it back nowhere, and the rest of the wiki goes round.
#[tokio::test]
async fn a_page_purged_on_a_new_central_host_with_an_older_text_of_it_comes_back_on_no_host() {
    let (mut mini, addr) = central().await;
    let mut max = mac("22222222-2222-4222-8222-222222222222", "studio-max", json!({})).await;
    let mut book = mac(BOOK, "Alex's MacBook Pro", json!({})).await;
    link(&max, &mini, &addr, "studio-max").await;
    link(&book, &mini, &addr, "Alex's MacBook Pro").await;
    for d in [&mini, &max, &book] {
        within(Duration::from_secs(10), "every member known", || async { known(d).await == 3 }).await;
    }
    let ws = workspaces(&mini).await[0].clone();
    for d in [&max, &book] {
        within(Duration::from_secs(10), "the workspace on every host", || async { workspaces(d).await.contains(&ws) }).await;
    }
    switch(&mini, &ws, true).await;
    std::fs::write(wiki_of(&book, &ws).join("team/plan.md"), "# Plan, first\n").unwrap();
    within(Duration::from_secs(30), "the first text on every host", || async { [&mini, &max].iter().all(|d| text(&wiki_of(d, &ws), "plan.md").as_deref() == Some("# Plan, first\n")) }).await;
    max.stop();
    std::fs::write(wiki_of(&book, &ws).join("team/plan.md"), "# Plan, second\n").unwrap();
    within(Duration::from_secs(30), "the second text on the old central host", || async { text(&wiki_of(&mini, &ws), "plan.md").as_deref() == Some("# Plan, second\n") }).await;
    book.stop();
    mini.stop();
    std::fs::write(wiki_of(&book, &ws).join("team/plan.md"), "# Plan, third\n").unwrap();

    // It listens from now on, where the old one did: a test has one address.
    std::fs::write(max.home.path().join("mobile.json"), format!(r#"{{ "enabled": true, "port": {} }}"#, free_port())).unwrap();
    max.env.iter_mut().filter(|(k, _)| k == "MOONLET_MOBILE_ADDRS").for_each(|(_, v)| *v = "127.0.0.1".into());
    max.restart().await;
    let _: Value = max.call("link.set", json!({ "central": null })).await;
    let max_addr = mini_addr(&max);
    within(Duration::from_secs(10), "the new central host listening", || async { max.call::<Value>("mobile.status", json!({})).await["listening"] == json!([max_addr]) }).await;
    switch(&max, &ws, true).await;
    assert_eq!(text(&wiki_of(&max, &ws), "plan.md").as_deref(), Some("# Plan, first\n"));
    purge(&max, &ws, "team/plan.md").await;
    within(Duration::from_secs(20), "the page gone from the new central host", || async { left_of(&max, &ws, "plan.md", "# Plan").is_empty() }).await;
    book.restart().await;
    assert_eq!(text(&wiki_of(&book, &ws), "plan.md").as_deref(), Some("# Plan, third\n"));
    link(&book, &max, &max_addr, "Alex's MacBook Pro").await;
    within(Duration::from_secs(30), "the page gone from the MacBook", || async { text(&wiki_of(&book, &ws), "plan.md").is_none() }).await;
    std::fs::write(wiki_of(&book, &ws).join("team/after.md"), "# After\n").unwrap();
    within(Duration::from_secs(30), "a new page on the new central host", || async { text(&wiki_of(&max, &ws), "after.md").is_some() }).await;
    tokio::time::sleep(PAST_TWO_CHECKS).await;
    for (d, host) in [(&max, "the new central host"), (&book, "the MacBook")] {
        assert_eq!((text(&wiki_of(d, &ws), "plan.md"), set_asides(&wiki_of(d, &ws))), (None, vec![]), "{host}");
    }
}

/// X142: a Mac that was the central host for a while and is a member again,
/// its daemon running all along, goes by what its wiki had last: a page
/// written there then, and deleted on another Mac since, comes back on no
/// host.
#[tokio::test]
async fn a_mac_that_was_the_central_host_for_a_while_brings_back_no_page_deleted_since() {
    let (mut mini, book, air) = account_of().await;
    let ws = workspaces(&mini).await.remove(0);
    let wikis = [&mini, &book, &air].map(|d| wiki_of(d, &ws));
    let [_, on_book, on_air] = &wikis;
    on(&mut mini, &ws).await;
    for page in ["plan.md", "other.md"] {
        std::fs::write(on_book.join("team").join(page), "first\n").unwrap();
        within(Duration::from_secs(30), "the page on every host", || async { wikis.iter().all(|w| text(w, page).is_some()) }).await;
    }
    let link: Value = serde_json::from_slice(&std::fs::read(book.home.path().join("link.json")).unwrap()).unwrap();
    let latest = || async { listed_page(&listed(&book, &ws).await, "team/plan.md")["latest"].clone() };
    let first = latest().await;
    let _: Value = book.call("link.set", json!({ "central": null })).await;
    std::fs::write(on_book.join("team/plan.md"), "second\n").unwrap();
    within(Duration::from_secs(30), "the change in the MacBook's own round", || async { ![&first, &Value::Null].contains(&&latest().await) }).await;

    std::fs::remove_file(on_air.join("team/plan.md")).unwrap();
    within(Duration::from_secs(30), "the page gone from the mini", || async { text(&wikis[0], "plan.md").is_none() }).await;
    let _: Value = book.call("link.set", json!({ "central": link["central"] })).await;
    std::fs::write(on_book.join("team/after.md"), "after\n").unwrap();
    within(Duration::from_secs(30), "the MacBook's next page on the Air", || async { text(on_air, "after.md").is_some() }).await;
    tokio::time::sleep(PAST_TWO_CHECKS).await;
    for (wiki, host) in wikis.iter().zip(["the mini", "the MacBook", "the Air"]) {
        assert_eq!(pages(wiki), ["after.md", "other.md"], "{host}");
    }
}

/// X142 12: a Mac hears of a purge days after it was made, team files off,
/// and copied the page at night meanwhile: the page leaves that day's copy
/// too, and the day's other page stays.
#[tokio::test]
async fn a_mac_that_hears_of_a_purge_days_later_keeps_the_page_in_no_day() {
    let (mini, mut book, _air, ws) = in_step_with_a_secret().await;
    book.stop();
    purge(&mini, &ws, "team/secret.md").await;
    switch(&mini, &ws, false).await;
    let on_book = wiki_of(&book, &ws);
    // Named by a later day and written after the purge.
    for (page, words) in [("secret.md", SECRET), ("naming.md", "# Naming\n")] {
        day_page(&on_book, "2126-12-10", page, words);
    }
    book.restart().await;
    within(Duration::from_secs(20), "the page gone from the Mac and its later day", || async {
        left_of(&book, &ws, "secret.md", "never to be kept").is_empty() && day_text(&on_book, "2126-12-10", "secret.md").is_none()
    })
    .await;
    assert_eq!(day_text(&on_book, "2126-12-10", "naming.md").as_deref(), Some("# Naming\n"));
}

/// X142 12: the central host cannot remove a purged page for some days and
/// copies it at night meanwhile, and its members take that day from it.
/// Once the page can be removed, it leaves that day on every host, long
/// before every page is read again.
#[tokio::test]
async fn a_page_the_central_host_could_not_remove_for_days_leaves_every_hosts_days() {
    use std::os::unix::fs::PermissionsExt;
    let (mini, book, air) = account_of().await;
    let ws = workspaces(&mini).await.remove(0);
    let wikis = [&mini, &book, &air].map(|d| wiki_of(d, &ws));
    std::fs::write(wikis[0].join("team/secret.md"), SECRET).unwrap();
    switch(&mini, &ws, true).await;
    within(Duration::from_secs(30), "the page on every host", || async { wikis.iter().all(|w| text(w, "secret.md").is_some()) }).await;
    let mode = |m: u32| std::fs::set_permissions(wikis[0].join("team"), std::fs::Permissions::from_mode(m)).unwrap();
    mode(0o500);
    purge(&mini, &ws, "team/secret.md").await;
    within(Duration::from_secs(20), "the page gone from the members", || async { wikis[1..].iter().all(|w| text(w, "secret.md").is_none()) }).await;
    for (page, words) in [("naming.md", "# Naming\n"), ("secret.md", SECRET)] {
        day_page(&wikis[0], "being-made", page, words);
    }
    // Whole at once, as a night's copy is.
    let history = wikis[0].parent().unwrap().join("history");
    std::fs::rename(history.join("being-made"), history.join("2126-12-10")).unwrap();
    within(Duration::from_secs(20), "the day on the members", || async { wikis[1..].iter().all(|w| day_text(w, "2126-12-10", "secret.md").is_some()) }).await;
    mode(0o700);
    within(Duration::from_secs(20), "the page in no host's day", || async { wikis.iter().all(|w| day_without(w, "2126-12-10", "secret.md", "naming.md", "# Naming\n")) }).await;
    for w in &wikis {
        assert_eq!((text(w, "secret.md"), day_text(w, "2126-12-10", "naming.md").as_deref()), (None, Some("# Naming\n")));
    }
}

/// X142 12: the central host's round takes a purged page out of its wiki
/// and one day, then fails at a day it cannot change. What it holds of its
/// days in memory is read again all the same: the members lose the page
/// from the day it left, long before every page is read again.
#[tokio::test]
async fn a_round_that_removes_a_page_and_then_fails_still_takes_it_from_the_members_days() {
    use std::os::unix::fs::PermissionsExt;
    let (mini, book, air) = account_of().await;
    let ws = workspaces(&mini).await.remove(0);
    let wikis = [&mini, &book, &air].map(|d| wiki_of(d, &ws));
    std::fs::write(wikis[0].join("team/secret.md"), SECRET).unwrap();
    switch(&mini, &ws, true).await;
    within(Duration::from_secs(30), "the page on every host", || async { wikis.iter().all(|w| text(w, "secret.md").is_some()) }).await;
    let mode = |dir: PathBuf, m: u32| std::fs::set_permissions(dir, std::fs::Permissions::from_mode(m)).unwrap();
    mode(wikis[0].join("team"), 0o500);
    purge(&mini, &ws, "team/secret.md").await;
    let history = wikis[0].parent().unwrap().join("history");
    for day in ["2126-12-10", "2126-12-11"] {
        for (page, words) in [("naming.md", "# Naming\n"), ("secret.md", SECRET)] {
            day_page(&wikis[0], "being-made", page, words);
        }
        // Whole at once, as a night's copy is.
        std::fs::rename(history.join("being-made"), history.join(day)).unwrap();
    }
    within(Duration::from_secs(20), "both days on the members", || async {
        wikis[1..].iter().all(|w| ["2126-12-10", "2126-12-11"].iter().all(|d| day_text(w, d, "secret.md").is_some()))
    })
    .await;
    let stays = history.join("2126-12-11/wiki/team");
    mode(stays.clone(), 0o500);
    mode(wikis[0].join("team"), 0o700);
    within(Duration::from_secs(20), "the page gone from the day it left on the central host", || async { wikis.iter().all(|w| day_without(w, "2126-12-10", "secret.md", "naming.md", "# Naming\n")) }).await;
    for w in &wikis {
        assert_eq!((text(w, "secret.md"), day_text(w, "2126-12-10", "naming.md").as_deref()), (None, Some("# Naming\n")));
    }
    // The round did fail: the other day still has it.
    assert_eq!(day_text(&wikis[0], "2126-12-11", "secret.md").as_deref(), Some(SECRET));
    mode(stays, 0o700);
}

/// X142 12: once a purge is carried out while team files are off, a page
/// made again under that name is a new page on the central host and on a
/// member alike: it stays, after each daemon started again too.
#[tokio::test]
async fn a_page_made_again_after_a_purge_carried_out_while_off_stays() {
    let (mut mini, mut book, _air, ws) = in_step_with_a_secret().await;
    purge(&mini, &ws, "team/secret.md").await;
    switch(&mini, &ws, false).await;
    within(Duration::from_secs(20), "the page gone", || async { [&mini, &book].iter().all(|d| left_of(d, &ws, "secret.md", "never to be kept").is_empty()) }).await;
    let wikis = [wiki_of(&mini, &ws), wiki_of(&book, &ws)];
    for w in &wikis {
        std::fs::write(w.join("team/secret.md"), "# Made again\n").unwrap();
    }
    tokio::time::sleep(PAST_TWO_CHECKS).await;
    mini.stop();
    book.stop();
    mini.restart().await;
    book.restart().await;
    tokio::time::sleep(PAST_TWO_CHECKS).await;
    for w in &wikis {
        assert_eq!(text(w, "secret.md").as_deref(), Some("# Made again\n"));
    }
}

/// X142 12: carrying purges out while team files are off sends and takes
/// nothing: a page changed on one Mac meanwhile changes on no other.
#[tokio::test]
async fn nothing_goes_round_while_team_files_are_off_though_purges_are_carried_out() {
    let (mini, book, air, ws) = in_step_with_a_secret().await;
    purge(&mini, &ws, "team/secret.md").await;
    switch(&mini, &ws, false).await;
    within(Duration::from_secs(20), "the page gone from every host", || async { [&mini, &book, &air].iter().all(|d| left_of(d, &ws, "secret.md", "never to be kept").is_empty()) }).await;
    std::fs::write(wiki_of(&book, &ws).join("team/naming.md"), "# Naming\nchanged on the MacBook\n").unwrap();
    std::fs::write(wiki_of(&book, &ws).join("team/new.md"), "# New\n").unwrap();
    tokio::time::sleep(PAST_TWO_CHECKS).await;
    for d in [&mini, &air] {
        assert_eq!(text(&wiki_of(d, &ws), "naming.md").as_deref(), Some("# Naming\n"));
        assert_eq!(pages(&wiki_of(d, &ws)), ["naming.md"]);
    }
    assert_eq!(text(&wiki_of(&book, &ws), "naming.md").as_deref(), Some("# Naming\nchanged on the MacBook\n"));
}

/// X142 12: a Mac whose head is lost carries a purge out too while team
/// files are off, by when each file changed. It still waits for the
/// central host's tree: on again, it takes that and offers nothing.
#[tokio::test]
async fn a_mac_whose_head_is_lost_carries_a_purge_out_and_still_takes_the_central_hosts_tree() {
    let (mini, mut book, air, ws) = in_step_with_a_secret().await;
    book.stop();
    lose_head(&store_of(&book, &ws));
    purge(&mini, &ws, "team/secret.md").await;
    switch(&mini, &ws, false).await;
    book.restart().await;
    within(Duration::from_secs(20), "the page gone from the Mac", || async { left_of(&book, &ws, "secret.md", "never to be kept").is_empty() }).await;
    assert_eq!(text(&wiki_of(&book, &ws), "naming.md").as_deref(), Some("# Naming\n"));
    assert_eq!(warned(&book, &ws, "a copy set aside of a purged page may still be there"), 1);
    std::fs::write(wiki_of(&book, &ws).join("team/only-book.md"), "# Only here\n").unwrap();
    switch(&mini, &ws, true).await;
    within(Duration::from_secs(30), "the MacBook's wiki as the central host's", || async { pages(&wiki_of(&book, &ws)) == ["naming.md"] }).await;
    assert_eq!(pages(&wiki_of(&air, &ws)), ["naming.md"]);
}

/// X142 12: so does a central host whose own head is lost: its pages and
/// days go, and the head stays as it is, still to be seen to.
#[tokio::test]
async fn a_central_host_whose_head_is_lost_carries_a_purge_out_on_its_pages() {
    let (mut mini, _book, _air, ws) = in_step_with_a_secret().await;
    mini.stop();
    let store = store_of(&mini, &ws);
    lose_head(&store);
    mini.restart().await;
    purge(&mini, &ws, "team/secret.md").await;
    switch(&mini, &ws, false).await;
    let wiki = wiki_of(&mini, &ws);
    within(Duration::from_secs(20), "the page and its day gone", || async { text(&wiki, "secret.md").is_none() && day_text(&wiki, "2026-12-10", "secret.md").is_none() }).await;
    assert_eq!(text(&wiki, "naming.md").as_deref(), Some("# Naming\n"));
    assert_eq!(std::fs::read_to_string(store.join("head.json")).unwrap(), "{");
    assert_eq!(warned(&mini, &ws, "its store may still hold a purged page's text"), 1);
}

/// X142 12: a page that cannot be removed keeps the purge open while team
/// files are off: the log warns of it once, and the page goes once it can.
#[tokio::test]
async fn a_purge_stopped_while_team_files_are_off_is_tried_until_it_is_done() {
    use std::os::unix::fs::PermissionsExt;
    let (mini, _book, _air, ws) = in_step_with_a_secret().await;
    let team = wiki_of(&mini, &ws).join("team");
    std::fs::set_permissions(&team, std::fs::Permissions::from_mode(0o500)).unwrap();
    purge(&mini, &ws, "team/secret.md").await;
    switch(&mini, &ws, false).await;
    let warnings = || warned(&mini, &ws, "a purge cannot remove a page");
    within(Duration::from_secs(20), "a warning", || async { warnings() > 0 }).await;
    tokio::time::sleep(PAST_TWO_CHECKS).await;
    assert_eq!(warnings(), 1);
    assert!(team.join("secret.md").exists());
    std::fs::set_permissions(&team, std::fs::Permissions::from_mode(0o700)).unwrap();
    within(Duration::from_secs(20), "the page gone", || async { left_of(&mini, &ws, "secret.md", "never to be kept").is_empty() }).await;
}

/// X142 12: a purge asked for while team files are off is refused, with
/// the reason, and leaves no record: on again, the page stays everywhere.
#[tokio::test]
async fn a_purge_asked_for_while_team_files_are_off_is_refused_and_leaves_no_record() {
    let (mini, book, air, ws) = in_step_with_a_secret().await;
    switch(&mini, &ws, false).await;
    for path in [json!("team/secret.md"), Value::Null] {
        let refused = mini.try_call("team.purge_folder", json!({ "workspace": ws, "path": path })).await.unwrap_err();
        assert!(refused.contains("Purge works only while wiki sync is on"), "{refused}");
    }
    switch(&mini, &ws, true).await;
    std::fs::write(wiki_of(&book, &ws).join("team/after.md"), "# After\n").unwrap();
    let all = [&mini, &book, &air];
    within(Duration::from_secs(30), "a new page on every host", || async { all.iter().all(|d| text(&wiki_of(d, &ws), "after.md").is_some()) }).await;
    tokio::time::sleep(PAST_TWO_CHECKS).await;
    for d in all {
        assert_eq!(text(&wiki_of(d, &ws), "secret.md").as_deref(), Some(SECRET));
    }
}

/// X142 11: a purge of the whole wiki takes a file no version is known of,
/// such as a page of a project the Mac does not know; the Mac's log says
/// how many it took, and names none.
#[tokio::test]
async fn the_log_counts_the_files_of_no_known_version_a_purge_took() {
    let (mini, book, _air) = account_of().await;
    let ws = workspaces(&mini).await.remove(0);
    let on_book = wiki_of(&book, &ws);
    let _: Value = mini.call("team.set_files", json!({ "workspace": ws, "enabled": true })).await;
    let old = on_book.join("projects/ghost/old.md");
    std::fs::create_dir_all(old.parent().unwrap()).unwrap();
    std::fs::write(&old, "# Old\n").unwrap();
    tokio::time::sleep(PAST_TWO_CHECKS).await;
    assert!(old.exists());
    let _: Value = mini.call("team.purge_folder", json!({ "workspace": ws })).await;
    within(Duration::from_secs(30), "the file gone", || async { !old.exists() }).await;
    let log = || std::fs::read_to_string(book.home.path().join("logs/moonletd.log")).unwrap();
    within(Duration::from_secs(10), "the count in the log", || async { log().contains("a purge took files of no known version from the wiki removed=1") }).await;
    assert!(!log().contains("ghost"), "{}", log());
}

/// Adds project `shop`, a repository made in `code`, to `d`.
async fn knows_shop(d: &Daemon, code: &Path) {
    let shop = code.join("shop");
    std::fs::create_dir(&shop).unwrap();
    for args in [&["init", "-q"][..], &["-c", "user.name=t", "-c", "user.email=t@t", "commit", "-q", "--allow-empty", "-m", "first"]] {
        assert!(std::process::Command::new("git").args(args).current_dir(&shop).status().unwrap().success());
    }
    let _: Value = d.call("project.add", json!({ "path": shop })).await;
}

/// X142 11: a page a purge cannot remove stops its wiki's rounds, on a
/// member and on the central host alike: the log warns of it once for the
/// purge, not at every round, and again for the next purge. It names the
/// workspace by its id, and no page.
#[tokio::test]
async fn the_log_warns_once_of_a_purge_that_stops_a_wiki() {
    use std::os::unix::fs::PermissionsExt;
    let (mini, book, _air) = account_of().await;
    let ws = workspaces(&mini).await.remove(0);
    let wikis = [wiki_of(&mini, &ws), wiki_of(&book, &ws)];
    let _: Value = mini.call("team.set_files", json!({ "workspace": ws, "enabled": true })).await;
    for page in ["naming.md", "release.md"] {
        std::fs::write(wikis[1].join("team").join(page), "# Page\n").unwrap();
    }
    // By name: one still being written has a name of its own until whole.
    within(Duration::from_secs(30), "the pages on the central host", || async { pages(&wikis[0]) == ["naming.md", "release.md"] }).await;
    let mode = |m: u32| wikis.iter().for_each(|w| std::fs::set_permissions(w.join("team"), std::fs::Permissions::from_mode(m)).unwrap());
    mode(0o500);
    let warnings = |d: &Daemon| {
        let log = std::fs::read_to_string(d.home.path().join("logs/moonletd.log")).unwrap();
        let said: Vec<&str> = log.lines().filter(|l| l.contains("WARN") && l.contains("this wiki folder stops syncing until it can")).collect();
        assert!(said.iter().all(|l| l.contains(&format!("workspace={ws}")) && !l.contains(".md")), "{said:?}");
        said.len()
    };
    for (n, page) in ["team/naming.md", "team/release.md"].into_iter().enumerate() {
        let _: Value = mini.call("team.purge_folder", json!({ "workspace": ws, "path": page })).await;
        within(Duration::from_secs(20), "a warning on both hosts", || async { [&mini, &book].iter().all(|d| warnings(d) > n) }).await;
        tokio::time::sleep(PAST_TWO_CHECKS).await;
        assert_eq!([warnings(&mini), warnings(&book)], [n + 1, n + 1], "once for each purge");
    }
    mode(0o700);
    within(Duration::from_secs(30), "the pages gone", || async { wikis.iter().all(|w| pages(w).is_empty()) }).await;
}

/// X142 11: what a Mac keeps of a workspace's days of the wiki goes once
/// the workspace is removed; another workspace's stays.
#[tokio::test]
async fn a_removed_workspaces_record_of_its_days_goes() {
    let home = tempfile::tempdir().unwrap();
    let d = Daemon::start(home, &[("MOONLET_TEST_WIKI_EVERY_MS", "200"), ("MOONLET_TEST_WIKI_GAP_MS", "0")]).await;
    let made: Value = d.call("workspace.create", json!({ "name": "Side project", "color": "blue" })).await;
    let gone = made["id"].as_str().unwrap().to_string();
    let stays = workspaces(&d).await.into_iter().find(|w| *w != gone).unwrap();
    let record = |ws: &str| d.home.path().join(format!("wiki-days/{ws}.json"));
    std::fs::create_dir_all(d.home.path().join("wiki-days")).unwrap();
    for ws in [&gone, &stays] {
        std::fs::write(record(ws), "{}").unwrap();
    }
    tokio::time::sleep(PAST_TWO_CHECKS).await;
    assert!(record(&gone).exists() && record(&stays).exists());
    let _: Value = d.call("workspace.delete", json!({ "id": gone })).await;
    within(Duration::from_secs(10), "the removed workspace's record gone", || async { !record(&gone).exists() }).await;
    assert!(record(&stays).exists());
}

/// X142 11: the index a Mac keeps of a workspace's wiki goes once the
/// workspace is removed; another workspace's stays.
#[tokio::test]
async fn a_removed_workspaces_wiki_index_goes() {
    let home = tempfile::tempdir().unwrap();
    let d = Daemon::start(home, &[("MOONLET_TEST_WIKI_EVERY_MS", "200"), ("MOONLET_TEST_WIKI_GAP_MS", "0")]).await;
    let made: Value = d.call("workspace.create", json!({ "name": "Side project", "color": "blue" })).await;
    let gone = made["id"].as_str().unwrap().to_string();
    let stays = workspaces(&d).await.into_iter().find(|w| *w != gone).unwrap();
    let index = |ws: &str| d.home.path().join(format!("wiki-index/{ws}.json"));
    std::fs::create_dir_all(d.home.path().join("wiki-index")).unwrap();
    for ws in [&gone, &stays] {
        std::fs::write(index(ws), "{}").unwrap();
    }
    tokio::time::sleep(PAST_TWO_CHECKS).await;
    assert!(index(&gone).exists() && index(&stays).exists());
    let _: Value = d.call("workspace.delete", json!({ "id": gone })).await;
    within(Duration::from_secs(10), "the removed workspace's index gone", || async { !index(&gone).exists() }).await;
    assert!(index(&stays).exists());
}

/// The days `d`, the central host, has sent.
fn days_sent(d: &Daemon) -> usize {
    std::fs::read_to_string(d.home.path().join("logs/moonletd.log")).unwrap_or_default().matches("method=\"folder.day\"").count()
}

/// X142 10d: a member that does not know a project takes a day without
/// that project's pages, once: neither the re-read (each second here) nor a
/// restart fetches it again. A hand edit is still replaced and a purge
/// still reaches the day; the project added later brings its pages.
#[tokio::test]
async fn a_member_takes_a_day_without_the_pages_of_a_project_it_does_not_know() {
    // One at night there, whatever the hour here: no day of the wiki's own is
    // made while the days sent are counted.
    let night: &'static str = Box::leak(tz_at(3600).0.into_boxed_str());
    let timers: Vec<(&'static str, &'static str)> = DAYS.iter().copied().chain([("TZ", night)]).collect();
    let (mut mini, addr) = central_with(&timers).await;
    let mut book = mac_with(BOOK, "Alex's MacBook Pro", json!({}), &timers).await;
    link(&book, &mini, &addr, "Alex's MacBook Pro").await;
    for d in [&mini, &book] {
        within(Duration::from_secs(10), "both known", || async { known(d).await == 2 }).await;
    }
    let ws = workspaces(&mini).await.remove(0);
    let (on_mini, on_book) = (wiki_of(&mini, &ws), wiki_of(&book, &ws));
    let (code, code_too) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
    knows_shop(&mini, code.path()).await;
    let day = "2026-12-10";
    day_page(&on_mini, day, "rules.md", "# Rules\n");
    day_page(&on_mini, day, "secret.md", "# Secret\n");
    let till = |wiki: &Path| wiki.parent().unwrap().join("history").join(day).join("wiki/projects/shop/till.md");
    std::fs::create_dir_all(till(&on_mini).parent().unwrap()).unwrap();
    std::fs::write(till(&on_mini), "# Till\n").unwrap();
    on(&mut mini, &ws).await;
    within(Duration::from_secs(30), "the day without the project's page", || async { day_text(&on_book, day, "rules.md").is_some() }).await;
    assert_eq!(day_text(&on_book, day, "secret.md").as_deref(), Some("# Secret\n"));
    assert!(!till(&on_book).exists());
    let sent = days_sent(&mini);
    tokio::time::sleep(PAST_TWO_CHECKS).await;
    book.restart().await;
    tokio::time::sleep(PAST_TWO_CHECKS).await;
    assert_eq!(days_sent(&mini), sent, "not fetched again");

    let rules = on_book.parent().unwrap().join("history").join(day).join("wiki/team/rules.md");
    std::fs::remove_file(&rules).unwrap();
    std::fs::write(&rules, "edited\n").unwrap();
    within(Duration::from_secs(15), "the edited copy replaced", || async { day_text(&on_book, day, "rules.md").as_deref() == Some("# Rules\n") }).await;

    let _: Value = mini.call("team.purge_folder", json!({ "workspace": ws, "path": "team/secret.md" })).await;
    within(Duration::from_secs(15), "the purged page gone from the day", || async { day_without(&on_book, day, "secret.md", "rules.md", "# Rules\n") }).await;
    assert!(!till(&on_book).exists());

    knows_shop(&book, code_too.path()).await;
    within(Duration::from_secs(15), "the project's page once it is known", || async { till(&on_book).exists() }).await;
    assert_eq!(std::fs::read_to_string(till(&on_book)).unwrap(), "# Till\n");
    assert_eq!((day_text(&on_book, day, "rules.md").as_deref(), day_text(&on_book, day, "secret.md")), (Some("# Rules\n"), None));
}

/// X142 10d: a project only one Mac knows: its page goes to no other
/// host's disk and is deleted on none, every other page goes round both
/// ways, and a purge of the whole wiki takes both from every host.
#[tokio::test]
async fn a_project_only_one_mac_knows_leaves_the_wiki_going_round() {
    let (mut mini, book, air) = account_of().await;
    let ws = workspaces(&mini).await.remove(0);
    let (on_mini, on_book, on_air) = (wiki_of(&mini, &ws), wiki_of(&book, &ws), wiki_of(&air, &ws));
    let code = tempfile::tempdir().unwrap();
    knows_shop(&book, code.path()).await;
    std::fs::create_dir_all(on_book.join("projects/shop")).unwrap();
    std::fs::write(on_book.join("projects/shop/till.md"), "# Till\n").unwrap();
    std::fs::write(on_book.join("team/from-book.md"), "# From book\n").unwrap();
    std::fs::write(on_air.join("team/from-air.md"), "# From air\n").unwrap();
    on(&mut mini, &ws).await;
    within(Duration::from_secs(30), "the team's pages on every host", || async {
        [&on_mini, &on_book, &on_air].iter().all(|w| text(w, "from-book.md").is_some() && text(w, "from-air.md").is_some())
    })
    .await;
    tokio::time::sleep(PAST_TWO_CHECKS).await;
    assert_eq!(std::fs::read_to_string(on_book.join("projects/shop/till.md")).unwrap(), "# Till\n");
    assert!(!on_mini.join("projects/shop").exists() && !on_air.join("projects/shop").exists());
    let _: Value = mini.call("team.purge_folder", json!({ "workspace": ws })).await;
    within(Duration::from_secs(30), "every page purged", || async {
        !on_book.join("projects/shop/till.md").exists() && [&on_mini, &on_book, &on_air].iter().all(|w| text(w, "from-book.md").is_none() && text(w, "from-air.md").is_none())
    })
    .await;
}

/// The wiki of workspace `ws` as `d`'s app lists it.
async fn listed(d: &Daemon, ws: &str) -> Value {
    d.call("team.wiki", json!({ "workspace": ws })).await
}

/// The page `path` in a wiki list.
fn listed_page<'a>(list: &'a Value, path: &str) -> &'a Value {
    list["pages"].as_array().unwrap().iter().find(|p| p["path"] == path).unwrap_or(&Value::Null)
}

/// X142 12: the wiki's list says whether team files are on, off included,
/// on the central host and on a member.
#[tokio::test]
async fn the_wiki_list_says_whether_team_files_are_on() {
    let (mini, book, _air) = account_of().await;
    let ws = workspaces(&mini).await.remove(0);
    let said = async || [listed(&mini, &ws).await["team_files"].clone(), listed(&book, &ws).await["team_files"].clone()];
    assert_eq!(said().await, [json!(false), json!(false)]);
    for on in [true, false] {
        switch(&mini, &ws, on).await;
        within(Duration::from_secs(20), "both lists to say so", || async { said().await == [json!(on), json!(on)] }).await;
    }
}

/// X142 10a: with team files on, a page's entry says which host changed
/// it last; a page changed on two hosts names its copy set aside, and the
/// list names that copy, of which page and from which host, for the
/// app's history (U3); a name no host sends is flagged.
#[tokio::test]
async fn the_wiki_list_says_who_changed_a_page_its_copy_set_aside_and_names_no_host_sends() {
    let (mut mini, book, air) = account_of().await;
    let ws = workspaces(&mini).await.remove(0);
    let (on_mini, on_book, on_air) = (wiki_of(&mini, &ws), wiki_of(&book, &ws), wiki_of(&air, &ws));
    std::fs::write(on_book.join("team/naming.md"), "# Naming\nkebab-case\n").unwrap();
    std::fs::write(on_air.join("team/naming.md"), "# Naming\nsnake_case\n").unwrap();
    std::fs::write(on_book.join("team/rules.md"), "# Rules\n").unwrap();
    std::fs::write(on_book.join("team/Draft.md"), "# Draft\n").unwrap();
    on(&mut mini, &ws).await;
    within(Duration::from_secs(30), "the copy set aside on every host", || async {
        [&on_mini, &on_book, &on_air].iter().all(|w| set_asides(w).len() == 1) && text(&on_air, "rules.md").is_some()
    })
    .await;
    let copy = set_asides(&on_book).remove(0).strip_suffix(".md").unwrap().to_string();
    let macs = ["Alex's MacBook Pro", "Alex's MacBook Air"];
    within(Duration::from_secs(10), "the marks in every host's list", || async {
        let mut all = true;
        for d in [&mini, &book, &air] {
            let list = listed(d, &ws).await;
            let naming = listed_page(&list, "team/naming.md");
            let aside = &list["set_aside"][0];
            all &= naming["two_hosts"] == json!(copy)
                && aside["id"] == json!(copy)
                && aside["page"] == "team/naming.md"
                && macs.contains(&aside["host"].as_str().unwrap_or(""))
                && listed_page(&list, "team/rules.md")["latest"]["host"] == "Alex's MacBook Pro";
        }
        all
    })
    .await;
    assert_eq!(listed(&book, &ws).await["bad_names"], json!(["team/Draft.md"]));
}

/// X142 11: the central host's list names each paired Mac that is offline
/// and since when, and nothing while all are linked; a Mac paired no more
/// is not waited for.
#[tokio::test]
async fn the_central_hosts_list_names_its_offline_macs() {
    let (mut mini, mut book, _air) = account_of().await;
    let ws = workspaces(&mini).await.remove(0);
    wiki_of(&mini, &ws);
    on(&mut mini, &ws).await;
    let linked = || async { mini.call::<Vec<Value>>("worker.list", json!({})).await.len() };
    within(Duration::from_secs(30), "both Macs linked", || async { linked().await == 2 }).await;
    assert_eq!(listed(&mini, &ws).await.get("offline_hosts"), None);
    let before = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_millis() as u64;
    book.stop();
    within(Duration::from_secs(30), "the MacBook named", || async { listed(&mini, &ws).await.get("offline_hosts").is_some() }).await;
    let list = listed(&mini, &ws).await;
    assert_eq!(list["offline_hosts"].as_array().unwrap().len(), 1, "{list}");
    assert_eq!(list["offline_hosts"][0]["host"], "Alex's MacBook Pro");
    assert!(list["offline_hosts"][0]["since"].as_u64().is_some_and(|t| t + 1_000 >= before), "{list}");
    assert_eq!(list.get("sync"), None, "the central host is in step with itself");
    book.restart().await;
    within(Duration::from_secs(60), "nobody named", || async { listed(&mini, &ws).await.get("offline_hosts").is_none() }).await;

    book.stop();
    within(Duration::from_secs(30), "the MacBook named again", || async { listed(&mini, &ws).await.get("offline_hosts").is_some() }).await;
    let status: Value = mini.call("mobile.status", json!({})).await;
    let device = status["devices"].as_array().unwrap().iter().find(|d| d["name"] == "Alex's MacBook Pro").unwrap()["id"].clone();
    let _: Value = mini.call("mobile.revoke", json!({ "id": device })).await;
    assert_eq!(listed(&mini, &ws).await.get("offline_hosts"), None);
}

/// X142 11: `team.wiki_read` opens a copy set aside by the name the list
/// gives it, on every host; a file there the list does not name is no page,
/// and a search finds no copy.
#[tokio::test]
async fn a_copy_set_aside_is_read_only_while_the_list_has_it() {
    let (mut mini, book, air) = account_of().await;
    let ws = workspaces(&mini).await.remove(0);
    let (on_book, on_air) = (wiki_of(&book, &ws), wiki_of(&air, &ws));
    let on_mini = wiki_of(&mini, &ws);
    std::fs::write(on_book.join("team/naming.md"), "kebab-case\n").unwrap();
    std::fs::write(on_air.join("team/naming.md"), "snake_case\n").unwrap();
    on(&mut mini, &ws).await;
    for (d, wiki) in [(&mini, &on_mini), (&book, &on_book), (&air, &on_air)] {
        within(Duration::from_secs(30), "the copy in the list and on the disk", || async {
            let marked = text(wiki, "naming.md").is_some_and(|t| t.contains("Changed on two hosts"));
            marked && set_asides(wiki).len() == 1 && listed(d, &ws).await["set_aside"].as_array().is_some_and(|a| a.len() == 1)
        })
        .await;
        let path = format!("conflicts/{}.md", listed(d, &ws).await["set_aside"][0]["id"].as_str().unwrap());
        let copy: Value = d.call("team.wiki_read", json!({ "workspace": ws, "path": path })).await;
        let page: Value = d.call("team.wiki_read", json!({ "workspace": ws, "path": "team/naming.md" })).await;
        let lost = copy["text"].as_str().unwrap().trim_end().to_string();
        assert!(["kebab-case", "snake_case"].contains(&lost.as_str()), "{lost}");
        assert!(!page["text"].as_str().unwrap().contains(&lost), "the page is the other version: {page}");
        let hits: Value = d.call("team.wiki_search", json!({ "workspace": ws, "query": lost })).await;
        assert_eq!(hits["hits"], json!([]), "a search finds no copy");
    }
    let conflicts = on_book.join("conflicts");
    std::fs::write(conflicts.join("0123456789abcdef.md"), "by hand\n").unwrap();
    for path in ["conflicts/0123456789abcdef.md", "conflicts/../team/naming.md", "conflicts/notes.md"] {
        let refused = book.try_call("team.wiki_read", json!({ "workspace": ws, "path": path })).await.unwrap_err();
        assert!(refused.contains("not a page of the team's wiki"), "{path}: {refused}");
    }
}

/// X142 10a: a member's list says it is offline while its central host is
/// away, and nothing once it is back in step.
#[tokio::test]
async fn a_members_list_says_offline_while_its_central_host_is_away_and_nothing_once_in_step() {
    let (mut mini, book, _air) = account_of().await;
    let ws = workspaces(&mini).await.remove(0);
    let on_book = wiki_of(&book, &ws);
    std::fs::write(on_book.join("team/naming.md"), "# Naming\n").unwrap();
    on(&mut mini, &ws).await;
    within(Duration::from_secs(30), "in step", || async { listed(&book, &ws).await.get("sync").is_none() && listed_page(&listed(&book, &ws).await, "team/naming.md")["latest"].is_object() }).await;
    mini.stop();
    within(Duration::from_secs(60), "offline in the MacBook's list", || async {
        let list = listed(&book, &ws).await;
        list["sync"]["state"] == "offline" && list["sync"]["since"].as_u64().is_some() && list["sync"]["host"] == "studio-mini"
    })
    .await;
    mini.restart().await;
    within(Duration::from_secs(60), "in step again", || async { listed(&book, &ws).await.get("sync").is_none() }).await;
}
