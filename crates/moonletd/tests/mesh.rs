//! X89: every member of an account runs heavy commands for the others. Its
//! worker settings, the switch and the slots, are kept in the account, so
//! any member's app changes any member's. The central host `studio-mini`
//! listens on 127.0.0.1 (`MOONLET_MOBILE_ADDRS`) instead of a Tailscale
//! address, and two Macs pair with it and link, as the app makes them do.

mod common;

use std::time::Duration;

use common::*;
use moonlet_core::client::Client;
use moonlet_proto::methods::{DeviceKind, MobilePairing};
use serde_json::{Value, json};

const BOOK: &str = "7d3f1c2a-5b8e-4e61-9a0f-2c4d6e8b1f37";
const AIR: &str = "0b9e4f61-2a7c-4d3e-8f15-6c2a9d0e7b48";

/// The central host `studio-mini`, with tailnet access on.
async fn central() -> (Daemon, String) {
    central_env(&[]).await
}

/// [`central`], with more of its daemon's environment.
async fn central_env(extra: &[(&str, &str)]) -> (Daemon, String) {
    central_of(extra, Value::Null).await
}

/// [`central_env`], with `central` as its own central host in `link.json`.
async fn central_of(extra: &[(&str, &str)], central: Value) -> (Daemon, String) {
    for _ in 0..5 {
        let home = tempfile::tempdir().unwrap();
        let port = free_port();
        std::fs::write(
            home.path().join("mobile.json"),
            format!(r#"{{ "enabled": true, "port": {port} }}"#),
        )
        .unwrap();
        std::fs::write(
            home.path().join("link.json"),
            json!({ "central": central, "worker": { "id": "0f6c2a9e-9d2b-4f5e-8f1a-2b3c4d5e6f70", "name": "studio-mini", "enabled": false } }).to_string(),
        )
        .unwrap();
        let d = Daemon::start(
            home,
            &[
                ("MOONLET_MOBILE_ADDRS", "127.0.0.1"),
                ("MOONLET_WORKER_PING_MS", "200"),
                // A light load, whatever this machine's is.
                ("MOONLET_TEST_LOAD", "0.5"),
                ("MOONLET_TEST_OWN_SLOTS_USED", OWN_SLOTS_USED.0),
                ("MOONLET_TEST_SLOT_WAIT_MS", OWN_SLOTS_USED.1),
            ]
            .into_iter()
            .chain(extra.iter().copied())
            .collect::<Vec<_>>(),
        )
        .await;
        let addr = format!("127.0.0.1:{port}");
        for _ in 0..40 {
            let st: Value = d.call("mobile.status", json!({})).await;
            if st["listening"]
                .as_array()
                .is_some_and(|l| l.contains(&json!(addr)))
            {
                return (d, addr);
            }
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
    }
    panic!("the central host never listened");
}

const MINI: &str = "0f6c2a9e-9d2b-4f5e-8f1a-2b3c4d5e6f70";

/// Every host's own heavy commands fill its 2 slots, so a session's
/// commands go to another host while one has room (X62); with none, one
/// runs on the session's host at once, without waiting for a slot. A
/// test's own environment comes later and wins.
const OWN_SLOTS_USED: (&str, &str) = ("2", "0");

/// A Mac with a fixed worker id and `worker` settings in its `link.json`,
/// not linked yet. Its own "Tailscale address" is 127.0.0.2, so linking to
/// 127.0.0.1 is not linking to itself.
async fn mac_with(id: &str, name: &str, worker: Value) -> Daemon {
    mac_env(id, name, worker, &[]).await
}

/// [`mac_with`], with more of its daemon's environment.
async fn mac_env(id: &str, name: &str, worker: Value, extra: &[(&str, &str)]) -> Daemon {
    let home = tempfile::tempdir().unwrap();
    let mut w = json!({ "id": id, "name": name, "enabled": false });
    for (k, v) in worker.as_object().unwrap() {
        w[k] = v.clone();
    }
    std::fs::write(
        home.path().join("link.json"),
        json!({ "central": null, "worker": w }).to_string(),
    )
    .unwrap();
    Daemon::start(
        home,
        &[
            ("MOONLET_MOBILE_ADDRS", "127.0.0.2"),
            ("MOONLET_TEST_LOAD", "0.5"),
            ("MOONLET_TEST_OWN_SLOTS_USED", OWN_SLOTS_USED.0),
            ("MOONLET_TEST_SLOT_WAIT_MS", OWN_SLOTS_USED.1),
        ]
        .into_iter()
        .chain(extra.iter().copied())
        .collect::<Vec<_>>(),
    )
    .await
}

async fn mac(id: &str, name: &str) -> Daemon {
    mac_with(id, name, json!({})).await
}

/// Makes `central` the Mac's central host, as **Make central host** does.
async fn link(mac: &Daemon, central: &Daemon, addr: &str, name: &str) {
    let p: MobilePairing = central
        .call("mobile.pair_start", json!({ "kind": "desktop" }))
        .await;
    let token =
        moonlet_link::tailnet::pair(&[addr.to_string()], &p.code, name, DeviceKind::Desktop)
            .await
            .unwrap()
            .token;
    let _: Value = mac
        .call(
            "link.set",
            json!({ "central": { "name": "studio-mini", "addrs": [addr], "token": token } }),
        )
        .await;
}

/// `worker.settings` on `d`: each member's `[worker, name, heavy, slots]`,
/// sorted by name.
async fn settings(d: &Daemon) -> Vec<(String, String, bool, u64)> {
    let list: Vec<Value> = d.call("worker.settings", json!({})).await;
    let mut out: Vec<_> = list
        .iter()
        .map(|e| {
            (
                e["worker"].as_str().unwrap().to_string(),
                e["name"].as_str().unwrap().to_string(),
                e["heavy"].as_bool().unwrap(),
                e["slots"].as_u64().unwrap(),
            )
        })
        .collect();
    out.sort_by(|a, b| a.1.cmp(&b.1));
    out
}

fn row(id: &str, name: &str, heavy: bool, slots: u64) -> (String, String, bool, u64) {
    (id.into(), name.into(), heavy, slots)
}

/// Three members that know each other: the central host and two Macs.
async fn account() -> (Daemon, String, Daemon, Daemon) {
    account_env(&[]).await
}

/// [`account`], whose central host pings its Macs every 5 s instead of every
/// 200 ms: for tests of what a linked Mac does, where three pings missed on a
/// busy machine would drop it. A link that is lost still fails them.
async fn account_kept_linked() -> (Daemon, String, Daemon, Daemon) {
    account_env(&[("MOONLET_WORKER_PING_MS", "5000")]).await
}

/// [`account`], with more of the central host's environment.
async fn account_env(extra: &[(&str, &str)]) -> (Daemon, String, Daemon, Daemon) {
    account_with(extra, &[]).await
}

/// [`account`], with more of the central host's environment and of each
/// Mac's.
async fn account_with(central: &[(&str, &str)], macs: &[(&str, &str)]) -> (Daemon, String, Daemon, Daemon) {
    let (mini, addr) = central_env(central).await;
    let book = mac_env(BOOK, "Alex's MacBook Pro", json!({}), macs).await;
    let air = mac_env(AIR, "Alex's MacBook Air", json!({}), macs).await;
    link(&book, &mini, &addr, "Alex's MacBook Pro").await;
    link(&air, &mini, &addr, "Alex's MacBook Air").await;
    for d in [&mini, &book, &air] {
        within(Duration::from_secs(10), "every member known", || async {
            settings(d).await.len() == 3
        })
        .await;
    }
    (mini, addr, book, air)
}

/// `link.get`'s `worker` on `d`: whether it takes heavy commands, and its
/// slots.
async fn own(d: &Daemon) -> (bool, u64) {
    let info: Value = d.call("link.get", json!({})).await;
    (
        info["worker"]["enabled"].as_bool().unwrap(),
        info["worker"]["slots"].as_u64().unwrap(),
    )
}

#[tokio::test]
async fn a_new_member_takes_no_other_hosts_commands_and_has_two_slots() {
    let (mini, _addr, book, _air) = account().await;
    let expected = vec![
        row(AIR, "Alex's MacBook Air", false, 2),
        row(BOOK, "Alex's MacBook Pro", false, 2),
        row(MINI, "studio-mini", false, 2),
    ];
    assert_eq!(settings(&book).await, expected);
    assert_eq!(settings(&mini).await, expected);
}

#[tokio::test]
async fn worker_settings_set_on_the_central_host_reach_the_host_they_name() {
    let (mini, _addr, book, air) = account().await;
    // A member's daemon does not change another host's settings: its app
    // sets them on the central host, as the Workers page does, or on that
    // host itself.
    assert_eq!(
        book.try_call("worker.settings.set", json!({ "worker": AIR, "heavy": true })).await,
        Err("forbidden: only the central host, studio-mini, or Alex's MacBook Air itself changes Alex's MacBook Air's worker settings".to_string())
    );
    // From an app on the central host, for the Air and for the central
    // host itself.
    let _: bool = mini
        .call(
            "worker.settings.set",
            json!({ "worker": AIR, "heavy": true, "slots": 4 }),
        )
        .await;
    let _: bool = mini
        .call(
            "worker.settings.set",
            json!({ "worker": MINI, "heavy": true }),
        )
        .await;
    within(
        Duration::from_secs(3),
        "the Air takes the settings",
        || async { own(&air).await == (true, 4) },
    )
    .await;
    within(
        Duration::from_secs(3),
        "studio-mini takes the switch",
        || async { own(&mini).await == (true, 2) },
    )
    .await;
    // studio-mini's own switch reaches the Air through the account, after
    // studio-mini took it.
    let want = vec![
        row(AIR, "Alex's MacBook Air", true, 4),
        row(BOOK, "Alex's MacBook Pro", false, 2),
        row(MINI, "studio-mini", true, 2),
    ];
    within(
        Duration::from_secs(10),
        "the Air hears studio-mini's switch",
        || async { settings(&air).await == want },
    )
    .await;
}

#[tokio::test]
async fn settings_set_for_an_offline_member_apply_when_it_links() {
    let (mini, _addr, _book, mut air) = account().await;
    air.stop();
    let _: bool = mini
        .call("worker.settings.set", json!({ "worker": AIR, "slots": 1 }))
        .await;
    air.restart().await;
    within(
        Duration::from_secs(10),
        "the Air takes its slots",
        || async { own(&air).await == (false, 1) },
    )
    .await;
}

#[tokio::test]
async fn only_an_app_or_a_paired_mac_changes_worker_settings() {
    let (_mini, _addr, book, _air) = account().await;
    // An agent's CLI on the MacBook.
    let mut cli = Client::connect(&book.socket, "moonlet-cli").await.unwrap();
    let e = cli
        .request::<_, Value>(
            "worker.settings.set",
            json!({ "worker": AIR, "heavy": true }),
        )
        .await
        .unwrap_err()
        .to_string();
    assert!(e.starts_with("forbidden: "), "{e}");
    assert_eq!(
        settings(&book).await[0],
        row(AIR, "Alex's MacBook Air", false, 2)
    );
}

#[tokio::test]
async fn slots_outside_one_to_sixty_four_are_refused() {
    let (mini, _addr, book, _air) = account().await;
    for slots in [0, 65] {
        assert_eq!(
            mini.try_call(
                "worker.settings.set",
                json!({ "worker": AIR, "slots": slots })
            )
            .await,
            Err("invalid_params: slots must be from 1 to 64".to_string())
        );
    }
    assert_eq!(
        mini.try_call(
            "worker.settings.set",
            json!({ "worker": "no-such-host", "heavy": true })
        )
        .await,
        Err("not_found: no member no-such-host".to_string())
    );
    assert_eq!(
        settings(&book).await[0],
        row(AIR, "Alex's MacBook Air", false, 2)
    );
}

#[tokio::test]
async fn settings_made_before_the_central_host_referees_them_still_count() {
    // studio-mini still links to a central host of its own, so it does not
    // referee the account's permissions yet, as one from before.
    let (mini, addr) = central_of(
        &[],
        json!({ "name": "old-mini", "addrs": ["127.0.0.1:9"], "token": "gone" }),
    )
    .await;
    let book = mac(BOOK, "Alex's MacBook Pro").await;
    let air = mac(AIR, "Alex's MacBook Air").await;
    link(&book, &mini, &addr, "Alex's MacBook Pro").await;
    link(&air, &mini, &addr, "Alex's MacBook Air").await;
    for d in [&mini, &book, &air] {
        within(Duration::from_secs(10), "every member known", || async {
            settings(d).await.len() == 3
        })
        .await;
    }
    // Made the way members did before: the MacBook sets the Air's switch.
    let _: bool = book
        .call("worker.settings.set", json!({ "worker": AIR, "heavy": true, "slots": 4 }))
        .await;
    within(Duration::from_secs(5), "the Air takes the settings", || async {
        own(&air).await == (true, 4)
    })
    .await;
    // studio-mini becomes the central host on its own.
    let _: Value = mini.call("link.set", json!({ "central": null })).await;
    within(Duration::from_secs(10), "the members hear it referees", || async {
        book.try_call("worker.settings.set", json!({ "worker": AIR, "heavy": false }))
            .await
            .is_err_and(|e| e.starts_with("forbidden: "))
    })
    .await;
    assert_eq!(own(&air).await, (true, 4));
    for d in [&mini, &book, &air] {
        assert_eq!(settings(d).await[0], row(AIR, "Alex's MacBook Air", true, 4));
    }
}

#[tokio::test]
async fn link_set_writes_the_hosts_own_worker_settings() {
    let (mini, _addr, book, air) = account().await;
    // The Air's own Hosts page switch.
    let _: Value = air
        .call(
            "link.set",
            json!({ "worker": { "enabled": true, "slots": 3 } }),
        )
        .await;
    for d in [&mini, &book] {
        within(Duration::from_secs(3), "the Air's settings", || async {
            settings(d).await[0] == row(AIR, "Alex's MacBook Air", true, 3)
        })
        .await;
    }
}

#[tokio::test]
async fn link_json_settings_become_the_accounts_at_first_start() {
    let (mini, addr) = central().await;
    // A Mac that took heavy commands, with 3 slots, before X89.
    let book = mac_with(
        BOOK,
        "Alex's MacBook Pro",
        json!({ "enabled": true, "slots": 3 }),
    )
    .await;
    link(&book, &mini, &addr, "Alex's MacBook Pro").await;
    within(
        Duration::from_secs(10),
        "the MacBook's settings",
        || async {
            settings(&mini)
                .await
                .contains(&row(BOOK, "Alex's MacBook Pro", true, 3))
        },
    )
    .await;
    assert_eq!(own(&book).await, (true, 3));
}

fn git(dir: &std::path::Path, args: &[&str]) -> String {
    let out = std::process::Command::new("git")
        .args([
            "-c",
            "user.name=t",
            "-c",
            "user.email=t@t",
            "-c",
            "commit.gpgsign=false",
        ])
        .args(args)
        .current_dir(dir)
        .env("GIT_CONFIG_GLOBAL", "/dev/null")
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "git {args:?}: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    String::from_utf8_lossy(&out.stdout).trim().to_string()
}

const HEAVY: &str = "[heavy]\ncommands = [\"pnpm check\"]\nenv = [\"CI\"]\n";

/// Project `shop` on `d`: a checkout of one repository, whatever the
/// member, listing `pnpm check` as its heavy command. Gives its id.
async fn shop_on(d: &Daemon, origin_repo: &std::path::Path) -> String {
    let checkout = d.home.path().join("src/shop");
    if !origin_repo.join(".git").exists() {
        std::fs::create_dir_all(origin_repo).unwrap();
        git(origin_repo, &["init", "-q", "-b", "main"]);
        std::fs::write(origin_repo.join("package.json"), "{}\n").unwrap();
        std::fs::write(origin_repo.join(".gitignore"), "node_modules/\n").unwrap();
        git(origin_repo, &["add", "."]);
        git(origin_repo, &["commit", "-q", "-m", "shop"]);
    }
    std::fs::create_dir_all(checkout.parent().unwrap()).unwrap();
    git(
        checkout.parent().unwrap(),
        &["clone", "-q", origin_repo.to_str().unwrap(), "shop"],
    );
    git(
        &checkout,
        &[
            "remote",
            "set-url",
            "origin",
            "https://git.invalid/acme/shop.git",
        ],
    );
    // Kept out of git, as many projects keep it (X90).
    std::fs::create_dir_all(checkout.join(".moonlet")).unwrap();
    std::fs::write(checkout.join(".moonlet/config.toml"), HEAVY).unwrap();
    let p: Value = d.call("project.add", json!({ "path": checkout })).await;
    p["id"].as_str().unwrap().to_string()
}

async fn approved(d: &Daemon, project: &str) -> Value {
    let info: Value = d.call("heavy.get", json!({ "project": project })).await;
    info["approved"].clone()
}

#[tokio::test]
async fn an_approval_on_one_member_lets_every_member_route_and_run_the_list() {
    let (mini, _addr, book, _air) = account().await;
    let repo = tempfile::tempdir().unwrap();
    let on_mini = shop_on(&mini, repo.path()).await;
    let on_book = shop_on(&book, repo.path()).await;
    let session: Value = mini
        .call(
            "session.create",
            json!({ "project_id": on_mini, "name": "Fix cart" }),
        )
        .await;
    let route = || async {
        let r: Value = mini
            .call(
                "exec.route",
                json!({ "session": session["id"], "command": "pnpm check", "cwd": session["path"] }),
            )
            .await;
        r
    };
    assert_eq!(
        route().await,
        json!({ "route": false, "reason": "not_approved" })
    );
    // Approved once, on the MacBook.
    let _: Value = book
        .call(
            "heavy.approve",
            json!({ "project": on_book, "commands": ["pnpm check"], "env": ["CI"] }),
        )
        .await;
    within(
        Duration::from_secs(3),
        "the approval on studio-mini",
        || async {
            approved(&mini, &on_mini).await == json!({ "commands": ["pnpm check"], "env": ["CI"] })
        },
    )
    .await;
    assert_eq!(route().await, json!({ "route": true, "reason": null }));
    let info: Value = mini.call("heavy.get", json!({ "project": on_mini })).await;
    assert_eq!(info["account"], json!(true));
}

#[tokio::test]
async fn approvals_from_heavy_json_reach_the_account_at_first_start() {
    let (mini, addr) = central().await;
    let repo = tempfile::tempdir().unwrap();
    let on_mini = shop_on(&mini, repo.path()).await;
    let mut book = mac(BOOK, "Alex's MacBook Pro").await;
    let _ = shop_on(&book, repo.path()).await;
    let projects: Value = book.call("project.list", json!({})).await;
    let id = &projects[0]["identity"];
    let key = format!(
        "{} {}",
        id["origin"].as_str().unwrap_or(""),
        id["root"].as_str().unwrap()
    );
    // What the MacBook approved before X89, kept in its heavy.json.
    book.stop();
    std::fs::write(
        book.home.path().join("heavy.json"),
        json!({ key: { "commands": ["pnpm check"], "env": ["CI"] } }).to_string(),
    )
    .unwrap();
    book.restart().await;
    link(&book, &mini, &addr, "Alex's MacBook Pro").await;
    within(
        Duration::from_secs(10),
        "the approval on studio-mini",
        || async {
            approved(&mini, &on_mini).await == json!({ "commands": ["pnpm check"], "env": ["CI"] })
        },
    )
    .await;
}

#[tokio::test]
async fn approving_on_a_member_with_another_list_replaces_the_accounts() {
    let (mini, _addr, book, _air) = account().await;
    let repo = tempfile::tempdir().unwrap();
    let on_mini = shop_on(&mini, repo.path()).await;
    let on_book = shop_on(&book, repo.path()).await;
    let _: Value = book
        .call(
            "heavy.approve",
            json!({ "project": on_book, "commands": ["pnpm check"], "env": ["CI"] }),
        )
        .await;
    // studio-mini's checkout lists one more command.
    std::fs::write(
        mini.home.path().join("src/shop/.moonlet/config.toml"),
        "[heavy]\ncommands = [\"pnpm check\", \"pnpm lint\"]\nenv = [\"CI\"]\n",
    )
    .unwrap();
    within(
        Duration::from_secs(3),
        "the MacBook's approval on studio-mini",
        || async {
            approved(&mini, &on_mini).await == json!({ "commands": ["pnpm check"], "env": ["CI"] })
        },
    )
    .await;
    // The MacBook's app hears when another member approves.
    let mut app = book.app().await;
    let _: Value = app.request("daemon.info", json!({})).await.unwrap();
    let _: Value = mini
        .call(
            "heavy.approve",
            json!({ "project": on_mini, "commands": ["pnpm check", "pnpm lint"], "env": ["CI"] }),
        )
        .await;
    let heard = tokio::time::timeout(Duration::from_secs(3), async {
        loop {
            if let Ok(Some(moonlet_proto::Frame::Json(moonlet_proto::Message::Event {
                name, ..
            }))) = app.next_frame().await
                && name == "heavy.approval_changed"
                // The event also comes for the MacBook's own approval, back from studio-mini.
                && approved(&book, &on_book).await
                    == json!({ "commands": ["pnpm check", "pnpm lint"], "env": ["CI"] })
            {
                return;
            }
        }
    })
    .await;
    assert!(
        heard.is_ok(),
        "the MacBook's app never heard of the approval"
    );
}

/// What a routed run sent back: stdout, stderr and the exit status.
#[derive(Debug)]
struct Ran {
    stdout: String,
    stderr: String,
    status: i32,
}

/// `exec.run` of `argv` in `session` on `d`, as `moonlet exec` sends it.
async fn run(d: &Daemon, session: &Value, argv: &[&str]) -> Ran {
    let mut c = d.app().await;
    let started: Value = c
        .request(
            "exec.run",
            json!({ "session": session["id"], "argv": argv, "cwd": session["path"], "env": {} }),
        )
        .await
        .unwrap();
    let run = started["run"].as_u64().unwrap();
    let (mut stdout, mut stderr) = (Vec::new(), Vec::new());
    loop {
        let frame = tokio::time::timeout(Duration::from_secs(60), c.next_frame())
            .await
            .expect("the run never ended")
            .unwrap()
            .expect("the daemon closed the connection");
        match frame {
            moonlet_proto::Frame::RunOutput {
                run: r,
                stream,
                data,
            } if u64::from(r) == run => {
                if stream == 1 {
                    stdout.extend(data)
                } else {
                    stderr.extend(data)
                }
            }
            moonlet_proto::Frame::Json(moonlet_proto::Message::Event { name, data })
                if name == "exec.exited" && data["run"] == json!(run) =>
            {
                return Ran {
                    stdout: String::from_utf8_lossy(&stdout).into(),
                    stderr: String::from_utf8_lossy(&stderr).into(),
                    status: data["status"].as_i64().unwrap() as i32,
                };
            }
            _ => {}
        }
    }
}

const RUN_HEAVY: &str = "[heavy]\ncommands = [\"sh -c\", \"pnpm check\"]\n";
/// [`RUN_HEAVY`], with `sh -c` marked safe to run again.
const RERUN_HEAVY: &str = "[heavy]\ncommands = [\"sh -c\", \"pnpm check\"]\nrerun = [\"sh -c\"]\n";

/// The account, with project `shop` on the MacBook and its session
/// `Fix cart` there, its heavy commands approved. Gives the session.
async fn book_session(book: &Daemon, repo: &std::path::Path) -> Value {
    book_session_with(book, repo, RUN_HEAVY).await
}

/// [`book_session`], with `config` for the project.
async fn book_session_with(book: &Daemon, repo: &std::path::Path, config: &str) -> Value {
    let project = shop_on(book, repo).await;
    std::fs::write(
        book.home.path().join("src/shop/.moonlet/config.toml"),
        config,
    )
    .unwrap();
    let _: Value = book
        .call(
            "heavy.approve",
            json!({ "project": project, "commands": ["sh -c", "pnpm check"], "env": [] }),
        )
        .await;
    book.call(
        "session.create",
        json!({ "project_id": project, "name": "Fix cart" }),
    )
    .await
}

#[tokio::test]
async fn a_members_session_runs_its_heavy_command_on_the_central_host() {
    let (mini, _addr, book, _air) = account().await;
    let repo = tempfile::tempdir().unwrap();
    let session = book_session(&book, repo.path()).await;
    let _: bool = mini
        .call(
            "worker.settings.set",
            json!({ "worker": MINI, "heavy": true }),
        )
        .await;
    within(
        Duration::from_secs(3),
        "studio-mini takes heavy commands",
        || async { own(&mini).await.0 },
    )
    .await;
    let ran = run(
        &book,
        &session,
        &["sh", "-c", "echo hi > out.txt; echo done"],
    )
    .await;
    assert_eq!(ran.status, 0, "{ran:?}");
    assert_eq!(ran.stdout, "done\n");
    assert!(
        ran.stderr.starts_with("moonlet: running on studio-mini\n"),
        "{}",
        ran.stderr
    );
    // The run's change is in the MacBook's worktree before the exit status.
    let worktree = std::path::PathBuf::from(session["path"].as_str().unwrap());
    assert_eq!(
        std::fs::read_to_string(worktree.join("out.txt")).unwrap(),
        "hi\n"
    );
}

/// `exec.run` of `argv` in `session`'s folder `sub`, as `moonlet exec` sends
/// it from a line that starts with `cd <sub> &&`.
async fn run_in(d: &Daemon, session: &Value, sub: &str, argv: &[&str]) -> Ran {
    let mut s = session.clone();
    s["path"] = json!(format!("{}/{sub}", session["path"].as_str().unwrap()));
    run(d, &s, argv).await
}

#[tokio::test]
async fn a_line_that_starts_with_cd_runs_its_command_in_that_folder_on_another_host() {
    let (mini, _addr, book, _air) = account_kept_linked().await;
    let repo = tempfile::tempdir().unwrap();
    let session = book_session(&book, repo.path()).await;
    mini_takes(&mini, true).await;
    member_sees_mini_take(&book).await;
    let worktree = std::path::PathBuf::from(session["path"].as_str().unwrap());
    std::fs::create_dir_all(worktree.join("web")).unwrap();
    std::fs::write(worktree.join("web/package.json"), "{}\n").unwrap();
    let line = "cd web && sh -c 'echo \"${PWD##*/}\"; echo hi > out.txt' 2>&1 | tail -n 5";
    let routed: Value = book
        .call(
            "exec.route",
            json!({ "session": session["id"], "command": line, "cwd": worktree, "lines": true }),
        )
        .await;
    assert_eq!(
        routed,
        json!({ "route": true, "reason": null, "line": {
            "before": "cd ./web && ",
            "command": "sh -c 'echo \"${PWD##*/}\"; echo hi > out.txt'",
            "after": " 2>&1 | tail -n 5",
        } })
    );
    // What `moonlet exec` sends once the agent's shell is in `web`.
    let ran = run_in(
        &book,
        &session,
        "web",
        &["sh", "-c", "echo \"${PWD##*/}\"; echo hi > out.txt"],
    )
    .await;
    assert_eq!((ran.stdout.as_str(), ran.status), ("web\n", 0), "{ran:?}");
    assert!(
        ran.stderr.starts_with("moonlet: running on studio-mini\n"),
        "{}",
        ran.stderr
    );
    // The file it wrote in that folder is in the MacBook's worktree.
    assert_eq!(
        std::fs::read_to_string(worktree.join("web/out.txt")).unwrap(),
        "hi\n"
    );
}

/// Turns studio-mini's switch on or off from an app on it, and waits until
/// studio-mini has it.
async fn mini_takes(mini: &Daemon, heavy: bool) {
    let _: bool = mini
        .call(
            "worker.settings.set",
            json!({ "worker": MINI, "heavy": heavy }),
        )
        .await;
    within(Duration::from_secs(3), "studio-mini's switch", || async {
        own(mini).await.0 == heavy
    })
    .await;
}

/// Waits until `member` counts studio-mini among the hosts that take heavy
/// commands, and reaches it: its link to the central host is up, it knows
/// the central host's account (the two things that make its `central_peer()`
/// a link, which routing asks first), and its own view of the account's
/// worker settings has studio-mini's switch on. `mini_takes` waits only for
/// studio-mini's own switch; a command routed before the member knows leaves
/// studio-mini out of its candidates and runs on the member itself ("every
/// host is full ... Running on ... anyway"). It checks the link, the account
/// and the settings view, not the live `worker.status` ask routing makes
/// next, which no call on the member shows.
async fn member_sees_mini_take(member: &Daemon) {
    within(Duration::from_secs(30), "the member sees studio-mini take heavy commands", || async {
        let info: Value = member.call("link.get", json!({})).await;
        let account: Value = member.call("account.get", json!({})).await;
        info["state"]["kind"] == json!("connected")
            && account["account"] == json!(MINI)
            && settings(member).await.iter().any(|(id, _, heavy, _)| id == MINI && *heavy)
    })
    .await;
}

/// Project `project`'s key in the account on `d`: `<origin>|<root>`.
async fn account_key(d: &Daemon, project: &str) -> String {
    let projects: Value = d.call("project.list", json!({})).await;
    let p = projects
        .as_array()
        .unwrap()
        .iter()
        .find(|p| p["id"] == json!(project))
        .unwrap();
    format!(
        "{}|{}",
        p["identity"]["origin"].as_str().unwrap_or(""),
        p["identity"]["root"].as_str().unwrap()
    )
}

/// Waits until `d`'s link to its central host is up again.
async fn linked(d: &Daemon) {
    within(Duration::from_secs(15), "the link up", || async {
        let info: Value = d.call("link.get", json!({})).await;
        info["state"]["kind"] == json!("connected")
    })
    .await;
}

#[tokio::test]
async fn a_member_that_writes_an_approval_itself_does_not_get_its_command_run_on_another_member() {
    let (mini, _addr, mut book, _air) = account().await;
    let repo = tempfile::tempdir().unwrap();
    let project = shop_on(&book, repo.path()).await;
    std::fs::write(book.home.path().join("src/shop/.moonlet/config.toml"), RUN_HEAVY).unwrap();
    let key = account_key(&book, &project).await;
    // The approval, written into the MacBook's log without its app.
    write_into_own_log(
        &mut book,
        "heavy_approval",
        &key,
        "approved",
        json!({ "commands": ["sh -c", "pnpm check"], "env": [] }),
    )
    .await;
    linked(&book).await;
    let session: Value = book
        .call("session.create", json!({ "project_id": project, "name": "Fix cart" }))
        .await;
    mini_takes(&mini, true).await;
    // The MacBook's own word is enough for it to send the command on;
    // studio-mini, where the user approved nothing, refuses it.
    let ran = run(&book, &session, &["sh", "-c", "echo done"]).await;
    assert_eq!(ran.stderr, "moonlet: every host is full (Alex's MacBook Pro 2 of 2). Running on Alex's MacBook Pro anyway.\nmoonlet: running on Alex's MacBook Pro\n");
    assert_eq!((ran.stdout.as_str(), ran.status), ("done\n", 0));
    // On the MacBook itself, its own word counts.
    assert_eq!(approved(&book, &project).await, json!({ "commands": ["sh -c", "pnpm check"], "env": [] }));
}

#[tokio::test]
async fn a_member_that_writes_another_hosts_switch_does_not_turn_it_on() {
    let (mini, _addr, mut book, air) = account().await;
    write_into_own_log(&mut book, "worker", MINI, "heavy", json!(true)).await;
    write_into_own_log(&mut book, "worker", AIR, "heavy", json!(true)).await;
    linked(&book).await;
    // The MacBook's own slots, changed after: once the others have them,
    // they have the switches it wrote before them too.
    let _: Value = book
        .call("link.set", json!({ "worker": { "slots": 3 } }))
        .await;
    for d in [&mini, &air] {
        within(Duration::from_secs(10), "the MacBook's slots", || async {
            settings(d).await[1] == row(BOOK, "Alex's MacBook Pro", false, 3)
        })
        .await;
    }
    assert_eq!(own(&mini).await, (false, 2));
    assert_eq!(own(&air).await, (false, 2));
    assert_eq!(
        settings(&air).await,
        vec![
            row(AIR, "Alex's MacBook Air", false, 2),
            row(BOOK, "Alex's MacBook Pro", false, 3),
            row(MINI, "studio-mini", false, 2),
        ]
    );
}

#[tokio::test]
async fn a_runner_with_its_own_checkout_runs_only_what_that_checkout_lists_too() {
    let (mini, _addr, book, _air) = account().await;
    let repo = tempfile::tempdir().unwrap();
    let session = book_session(&book, repo.path()).await;
    // studio-mini's own checkout of shop lists only `pnpm check`.
    let _ = shop_on(&mini, repo.path()).await;
    mini_takes(&mini, true).await;
    let ran = run(&book, &session, &["sh", "-c", "echo done"]).await;
    assert_eq!(ran.stderr, "moonlet: every host is full (Alex's MacBook Pro 2 of 2). Running on Alex's MacBook Pro anyway.\nmoonlet: running on Alex's MacBook Pro\n");
    assert_eq!((ran.stdout.as_str(), ran.status), ("done\n", 0));
    // A config it cannot read names nothing either.
    std::fs::write(mini.home.path().join("src/shop/.moonlet/config.toml"), "[heavy\n").unwrap();
    let ran = run(&book, &session, &["sh", "-c", "echo done"]).await;
    assert_eq!(ran.stderr, "moonlet: every host is full (Alex's MacBook Pro 2 of 2). Running on Alex's MacBook Pro anyway.\nmoonlet: running on Alex's MacBook Pro\n");
    // Once it lists `sh -c` too, it runs it.
    std::fs::write(mini.home.path().join("src/shop/.moonlet/config.toml"), RUN_HEAVY).unwrap();
    let ran = run(&book, &session, &["sh", "-c", "echo done"]).await;
    assert!(ran.stderr.starts_with("moonlet: running on studio-mini\n"), "{}", ran.stderr);
    assert_eq!((ran.stdout.as_str(), ran.status), ("done\n", 0));
}

#[tokio::test]
async fn a_host_with_heavy_commands_off_takes_none_from_other_hosts() {
    let (mini, _addr, book, _air) = account().await;
    let repo = tempfile::tempdir().unwrap();
    let session = book_session(&book, repo.path()).await;
    mini_takes(&mini, true).await;
    mini_takes(&mini, false).await;
    let ran = run(&book, &session, &["sh", "-c", "echo done"]).await;
    assert_eq!(ran.stderr, "moonlet: every host is full (Alex's MacBook Pro 2 of 2). Running on Alex's MacBook Pro anyway.\nmoonlet: running on Alex's MacBook Pro\n");
    assert_eq!((ran.stdout.as_str(), ran.status), ("done\n", 0));
}

#[tokio::test]
async fn a_member_without_its_central_host_runs_its_own_commands() {
    let (mut mini, _addr, book, _air) = account().await;
    let repo = tempfile::tempdir().unwrap();
    let session = book_session(&book, repo.path()).await;
    mini_takes(&mini, true).await;
    mini.stop();
    let started = std::time::Instant::now();
    let ran = run(&book, &session, &["sh", "-c", "echo done"]).await;
    assert_eq!(ran.stderr, "moonlet: every host is full (Alex's MacBook Pro 2 of 2). Running on Alex's MacBook Pro anyway.\nmoonlet: running on Alex's MacBook Pro\n");
    assert_eq!(ran.status, 0);
    // It never waits for the central host to answer.
    assert!(
        started.elapsed() < Duration::from_secs(5),
        "{:?}",
        started.elapsed()
    );
}

/// Which host goes away while a member's command runs elsewhere.
#[derive(Clone, Copy, Debug)]
enum Lost {
    /// studio-mini, which runs the MacBook's command.
    Runner,
    /// The Air, which runs it through studio-mini.
    RelayedRunner,
    /// studio-mini, which passes it on to the Air that runs it.
    Relay,
}

/// Runs a command of the MacBook's on studio-mini or the Air, as `lost`
/// says, and makes that host go away once it ran there. The command says
/// where it runs, by the daemon's home it inherits (the daemons share this
/// machine), then takes a while. Gives its stdout, stderr and status.
async fn lose_mid_run(lost: Lost, config: &str) -> (String, String, i64) {
    let (mut mini, _addr, book, mut air) = account().await;
    let repo = tempfile::tempdir().unwrap();
    let session = book_session_with(&book, repo.path(), config).await;
    match lost {
        Lost::Runner => mini_takes(&mini, true).await,
        Lost::RelayedRunner | Lost::Relay => only_air_takes(&mini, &air).await,
    }
    let marker = format!(
        "case \"$MOONLET_HOME\" in {}) echo here;; *) echo there;; esac; sleep 3",
        book.home.path().display()
    );
    let mut c = book.app().await;
    let started: Value = c
        .request(
            "exec.run",
            json!({ "session": session["id"], "argv": ["sh", "-c", marker], "cwd": session["path"], "env": {} }),
        )
        .await
        .unwrap();
    let run_id = started["run"].as_u64().unwrap();
    let (mut stdout, mut stderr) = (String::new(), String::new());
    let mut stopped = false;
    let status = loop {
        let frame = tokio::time::timeout(Duration::from_secs(90), c.next_frame())
            .await
            .expect("the run never ended")
            .unwrap()
            .unwrap();
        match frame {
            moonlet_proto::Frame::RunOutput { run, stream, data } if u64::from(run) == run_id => {
                let text = String::from_utf8_lossy(&data).to_string();
                if stream == 1 {
                    stdout.push_str(&text);
                    if text.contains("there") && !stopped {
                        stopped = true;
                        match lost {
                            Lost::Runner | Lost::Relay => mini.stop(),
                            Lost::RelayedRunner => air.stop(),
                        }
                    }
                } else {
                    stderr.push_str(&text);
                }
            }
            moonlet_proto::Frame::Json(moonlet_proto::Message::Event { name, data })
                if name == "exec.exited" && data["run"] == json!(run_id) =>
            {
                break data["status"].as_i64().unwrap();
            }
            _ => {}
        }
    };
    assert!(stopped, "it never ran elsewhere: {stdout} {stderr}");
    (stdout, stderr, status)
}

#[tokio::test]
async fn a_runner_lost_after_its_run_started_is_not_run_again_by_default() {
    for lost in [Lost::Runner, Lost::RelayedRunner, Lost::Relay] {
        let (stdout, stderr, status) = lose_mid_run(lost, RUN_HEAVY).await;
        let runner = match lost {
            Lost::Runner => "studio-mini",
            Lost::RelayedRunner | Lost::Relay => "Alex's MacBook Air",
        };
        // It ran there only, and the agent hears it was not run again.
        assert_eq!((stdout.as_str(), status), ("there\n", 125), "{lost:?}: {stderr}");
        assert_eq!(
            stderr,
            format!("moonlet: running on {runner}\nmoonlet: {runner} went away during the run. The command may have run in part there; it was not run again.\n"),
            "{lost:?}"
        );
    }
}

#[tokio::test]
async fn a_member_whose_central_host_goes_silent_mid_run_ends_the_run_in_a_bounded_time() {
    // The MacBook hears nothing from studio-mini for 1.5 s: gone.
    let (mini, _addr, book, _air) = account_with(&[], &[("MOONLET_TEST_LINK_SILENCE_MS", "1500")]).await;
    let repo = tempfile::tempdir().unwrap();
    let session = book_session(&book, repo.path()).await;
    mini_takes(&mini, true).await;
    let (mut c, err) = start_until_started(&book, &session, &["sh", "-c", "echo started; sleep 30"]).await;
    assert_eq!(err, "moonlet: running on studio-mini\n");
    // studio-mini stops answering, its link still open.
    let pid = nix::unistd::Pid::from_raw(mini.child.id() as i32);
    nix::sys::signal::kill(pid, nix::sys::signal::Signal::SIGSTOP).unwrap();
    let ended = tokio::time::timeout(Duration::from_secs(15), async {
        let mut stderr = String::new();
        loop {
            match c.next_frame().await.unwrap().unwrap() {
                moonlet_proto::Frame::RunOutput { stream: 2, data, .. } => stderr.push_str(&String::from_utf8_lossy(&data)),
                moonlet_proto::Frame::Json(moonlet_proto::Message::Event { name, data }) if name == "exec.exited" => {
                    break (data["status"].as_i64().unwrap(), stderr);
                }
                _ => {}
            }
        }
    })
    .await;
    nix::sys::signal::kill(pid, nix::sys::signal::Signal::SIGCONT).unwrap();
    let (status, stderr) = ended.expect("the run never ended");
    assert_eq!(status, 125);
    assert_eq!(
        stderr,
        "moonlet: studio-mini went away during the run. The command may have run in part there; it was not run again.\n"
    );
}

#[tokio::test]
async fn a_runner_that_goes_away_mid_run_makes_the_command_run_again_on_the_sessions_host() {
    // A command the project marked safe to run again.
    let (stdout, stderr, status) = lose_mid_run(Lost::Runner, RERUN_HEAVY).await;
    assert_eq!(status, 0);
    assert_eq!(stdout, "there\nhere\n");
    assert!(
        stderr.starts_with("moonlet: running on studio-mini\n")
            && stderr
                .contains("moonlet: studio-mini went away. Running again on Alex's MacBook Pro.\n"),
        "{stderr}"
    );
}

#[tokio::test]
async fn a_stopped_members_command_stops_on_the_central_host() {
    let (mini, _addr, book, _air) = account().await;
    let repo = tempfile::tempdir().unwrap();
    let session = book_session(&book, repo.path()).await;
    mini_takes(&mini, true).await;
    let mut c = book.app().await;
    let started: Value = c
        .request(
            "exec.run",
            json!({ "session": session["id"], "argv": ["sh", "-c", "echo x > before.txt; echo started; sleep 30; touch after.txt"], "cwd": session["path"], "env": {} }),
        )
        .await
        .unwrap();
    let run_id = started["run"].as_u64().unwrap();
    loop {
        let f = tokio::time::timeout(Duration::from_secs(30), c.next_frame())
            .await
            .expect("the run never started")
            .unwrap()
            .unwrap();
        if matches!(&f, moonlet_proto::Frame::RunOutput { stream: 1, data, .. } if data.starts_with(b"started"))
        {
            break;
        }
    }
    let _: bool = c
        .request("exec.cancel", json!({ "run": run_id }))
        .await
        .unwrap();
    let began = std::time::Instant::now();
    loop {
        let f = tokio::time::timeout(Duration::from_secs(30), c.next_frame())
            .await
            .expect("the run never ended")
            .unwrap()
            .unwrap();
        if let moonlet_proto::Frame::Json(moonlet_proto::Message::Event { name, data }) = f
            && name == "exec.exited"
            && data["run"] == json!(run_id)
        {
            assert_eq!(data["status"], json!(143));
            break;
        }
    }
    assert!(
        began.elapsed() < Duration::from_secs(10),
        "{:?}",
        began.elapsed()
    );
    let worktree = std::path::PathBuf::from(session["path"].as_str().unwrap());
    assert_eq!(
        std::fs::read_to_string(worktree.join("before.txt")).unwrap(),
        "x\n"
    );
    assert!(!worktree.join("after.txt").exists());
    let jobs: Vec<Value> = book
        .call("job.list", json!({ "session": session["id"] }))
        .await;
    assert_eq!(jobs[0]["worker"]["name"], json!("studio-mini"));
}

#[tokio::test]
async fn a_routing_copy_runs_the_setup_of_the_sessions_main_checkout() {
    let (mini, _addr, book, _air) = account().await;
    let repo = tempfile::tempdir().unwrap();
    let session = book_session(&book, repo.path()).await;
    // Kept out of git, in the MacBook's main checkout only (X90).
    std::fs::write(
        book.home.path().join("src/shop/.moonlet/config.toml"),
        format!("setup = \"mkdir -p node_modules && touch node_modules/.set-up\"\n{RUN_HEAVY}"),
    )
    .unwrap();
    mini_takes(&mini, true).await;
    // studio-mini asks first, so this run stays on the MacBook.
    let ran = run(&book, &session, &["sh", "-c", "echo done"]).await;
    assert_eq!(ran.stderr, "moonlet: every host is full (Alex's MacBook Pro 2 of 2). Running on Alex's MacBook Pro anyway.\nmoonlet: running on Alex's MacBook Pro\n");
    let setups: Vec<Value> = within_value(Duration::from_secs(10), "studio-mini asks", || async {
        let s: Vec<Value> = mini.call("exec.setups", json!({})).await;
        (!s.is_empty()).then_some(s)
    })
    .await;
    assert_eq!(
        setups[0]["command"],
        json!("mkdir -p node_modules && touch node_modules/.set-up")
    );
    let _: Value = mini
        .call(
            "sync.run_setup",
            json!({ "copy": setups[0]["copy"], "command": setups[0]["command"] }),
        )
        .await;
    // Once the setup has run, the command runs on studio-mini, where the
    // setup's ignored files are.
    let ran = within_value(Duration::from_secs(20), "a run on studio-mini", || async {
        let ran = run(
            &book,
            &session,
            &["sh", "-c", "test -e node_modules/.set-up && echo set"],
        )
        .await;
        ran.stderr
            .starts_with("moonlet: running on studio-mini\n")
            .then_some(ran)
    })
    .await;
    assert_eq!((ran.stdout.as_str(), ran.status), ("set\n", 0), "{ran:?}");
}

/// studio-mini's routing copies, the folders under its `runs/`.
fn mini_copies(mini: &Daemon) -> Vec<std::path::PathBuf> {
    let mut out = Vec::new();
    let mut dirs = vec![mini.home.path().join("runs")];
    while let Some(d) = dirs.pop() {
        for e in std::fs::read_dir(&d).into_iter().flatten().flatten() {
            let p = e.path();
            if p.join(".git").exists() {
                out.push(p);
            } else if p.is_dir() && p.file_name().is_some_and(|n| n != "repos") {
                dirs.push(p);
            }
        }
    }
    out
}

#[tokio::test]
async fn archiving_a_members_session_removes_its_routing_copies_on_other_hosts() {
    let (mini, _addr, book, _air) = account().await;
    let repo = tempfile::tempdir().unwrap();
    let session = book_session(&book, repo.path()).await;
    mini_takes(&mini, true).await;
    let ran = run(&book, &session, &["sh", "-c", "echo done"]).await;
    assert!(
        ran.stderr.starts_with("moonlet: running on studio-mini\n"),
        "{ran:?}"
    );
    assert_eq!(mini_copies(&mini).len(), 1);
    let _: Value = book
        .call(
            "session.archive",
            json!({ "id": session["id"], "force": true }),
        )
        .await;
    within(
        Duration::from_secs(10),
        "studio-mini's copy gone",
        || async { mini_copies(&mini).is_empty() },
    )
    .await;
}

#[tokio::test]
async fn a_host_with_no_free_slot_refuses_busy_and_the_next_one_runs_it() {
    let (mini, _addr, book, _air) = account().await;
    let repo = tempfile::tempdir().unwrap();
    let session = book_session(&book, repo.path()).await;
    let _: bool = mini
        .call(
            "worker.settings.set",
            json!({ "worker": MINI, "heavy": true, "slots": 1 }),
        )
        .await;
    within(Duration::from_secs(3), "studio-mini's one slot", || async {
        own(&mini).await == (true, 1)
    })
    .await;
    // studio-mini runs a command of its own session: its one slot is taken.
    let on_mini = shop_on(&mini, repo.path()).await;
    std::fs::write(
        mini.home.path().join("src/shop/.moonlet/config.toml"),
        RUN_HEAVY,
    )
    .unwrap();
    let _: Value = mini
        .call(
            "heavy.approve",
            json!({ "project": on_mini, "commands": ["sh -c", "pnpm check"], "env": [] }),
        )
        .await;
    let own_session: Value = mini
        .call(
            "session.create",
            json!({ "project_id": on_mini, "name": "Own" }),
        )
        .await;
    let mut c = mini.app().await;
    let _: Value = c
        .request(
            "exec.run",
            json!({ "session": own_session["id"], "argv": ["sh", "-c", "sleep 5"], "cwd": own_session["path"], "env": {} }),
        )
        .await
        .unwrap();
    tokio::time::sleep(Duration::from_millis(500)).await;
    let ran = run(&book, &session, &["sh", "-c", "echo done"]).await;
    assert_eq!(ran.stderr, "moonlet: every host is full (studio-mini 1 of 1, Alex's MacBook Pro 2 of 2). Running on Alex's MacBook Pro anyway.\nmoonlet: running on Alex's MacBook Pro\n");
    // Not asked at all: worker.status said its one slot was taken.
    let st: Value = book.call("exec.status", json!({})).await;
    assert_eq!(st["skips"], json!([]), "{st}");
}

/// Turns the Air's switch on from an app on studio-mini, and studio-mini's
/// off, so the MacBook's commands can only go to the Air, through
/// studio-mini.
async fn only_air_takes(mini: &Daemon, air: &Daemon) {
    let _: bool = mini
        .call(
            "worker.settings.set",
            json!({ "worker": AIR, "heavy": true }),
        )
        .await;
    within(Duration::from_secs(3), "the Air's switch", || async {
        own(air).await.0
    })
    .await;
    // studio-mini lists the Air as taking heavy commands.
    within(
        Duration::from_secs(5),
        "studio-mini lists the Air",
        || async {
            let list: Vec<Value> = mini.call("worker.list", json!({})).await;
            list.iter()
                .any(|w| w["id"] == json!(AIR) && w["heavy"] == json!(true))
        },
    )
    .await;
}

#[tokio::test]
async fn a_members_session_runs_its_heavy_command_on_another_member_through_the_central_host() {
    let (mini, _addr, book, air) = account().await;
    let repo = tempfile::tempdir().unwrap();
    let session = book_session(&book, repo.path()).await;
    only_air_takes(&mini, &air).await;
    let ran = run(
        &book,
        &session,
        &["sh", "-c", "echo hi > out.txt; echo done; echo oops >&2"],
    )
    .await;
    assert_eq!(ran.status, 0, "{ran:?}");
    assert_eq!(ran.stdout, "done\n");
    assert_eq!(ran.stderr, "moonlet: running on Alex's MacBook Air\noops\n");
    let worktree = std::path::PathBuf::from(session["path"].as_str().unwrap());
    assert_eq!(
        std::fs::read_to_string(worktree.join("out.txt")).unwrap(),
        "hi\n"
    );
    // The run happened on the Air, in its routing copy.
    assert_eq!(mini_copies(&air).len(), 1);
    assert!(mini_copies(&mini).is_empty());
}

/// One request on a raw connection, and its reply.
async fn ask(
    s: &mut tokio::net::TcpStream,
    id: u64,
    method: &str,
    params: Value,
) -> moonlet_proto::Message {
    use moonlet_proto::{Frame, Message, read_frame, write_frame};
    let req = Message::Request {
        id,
        method: method.into(),
        params,
    };
    write_frame(s, &Frame::Json(req)).await.unwrap();
    loop {
        match tokio::time::timeout(Duration::from_secs(10), read_frame(s))
            .await
            .expect("no reply")
        {
            Ok(Some(Frame::Json(m @ Message::Response { id: rid, .. }))) if rid == id => return m,
            Ok(Some(_)) => {}
            other => panic!("the connection ended: {other:?}"),
        }
    }
}

fn refusal(reply: &moonlet_proto::Message) -> Option<String> {
    match reply {
        moonlet_proto::Message::Response { error: Some(e), .. } => Some(e.code.clone()),
        _ => None,
    }
}

#[tokio::test]
async fn the_central_host_passes_on_only_the_routing_methods() {
    // Its raw connections answer no pings: the central host must not drop
    // them meanwhile.
    let (mini, addr, _book, _air) = account_env(&[("MOONLET_WORKER_PING_MS", "60000")]).await;
    // A third Mac's daemon, by hand.
    let p: MobilePairing = mini
        .call("mobile.pair_start", json!({ "kind": "desktop" }))
        .await;
    let token =
        moonlet_link::tailnet::pair(&[addr.clone()], &p.code, "Maya's Mac", DeviceKind::Desktop)
            .await
            .unwrap()
            .token;
    let mut s = raw_linked(&addr, &token, "2c4d6e8b-1f37-4e61-9a0f-7d3f1c2a5b8e", "moonletd-worker").await;
    let mut reg = registration("2c4d6e8b-1f37-4e61-9a0f-7d3f1c2a5b8e", "Maya's Mac");
    reg["peer"] = json!(true);
    assert_eq!(refusal(&ask(&mut s, 1, "worker.register", reg).await), None);
    // Anything but a routing method stays where it is.
    let call = json!({ "to": AIR, "method": "session.list", "params": {} });
    assert_eq!(
        refusal(&ask(&mut s, 2, "peer.call", call).await).as_deref(),
        Some("forbidden")
    );
    // The central host names the sender, never the sender itself.
    let call =
        json!({ "to": AIR, "from": BOOK, "method": "exec.prepare", "params": { "session": "x" } });
    assert_eq!(
        refusal(&ask(&mut s, 3, "peer.call", call).await).as_deref(),
        Some("invalid_params")
    );
    // A member never asked to run a command of the MacBook's session
    // cannot open a copy of it.
    let call = json!({ "to": BOOK, "method": "sync.open", "params": { "copy": "c0ffee", "session": "any", "kind": "run" } });
    assert_eq!(
        refusal(&ask(&mut s, 7, "peer.call", call).await).as_deref(),
        Some("forbidden")
    );
    // A run nobody passed on cannot be ended: the Air routed nothing to it.
    let call = json!({ "to": AIR, "method": "exec.done", "params": { "run": 1610612736u32, "copy": "c", "status": 0, "tree": "", "head": "" } });
    assert_eq!(
        refusal(&ask(&mut s, 4, "peer.call", call).await).as_deref(),
        Some("forbidden")
    );
    // A member from before X89 registers without `peer`: never offered,
    // never called.
    let p: MobilePairing = mini
        .call("mobile.pair_start", json!({ "kind": "desktop" }))
        .await;
    let old_token =
        moonlet_link::tailnet::pair(&[addr.clone()], &p.code, "Old Mac", DeviceKind::Desktop)
            .await
            .unwrap()
            .token;
    let mut old = raw_linked(&addr, &old_token, "5b8e2c4d-6e8b-4f37-9a0f-1c2a7d3f4e61", "moonletd-worker").await;
    let mut reg = registration("5b8e2c4d-6e8b-4f37-9a0f-1c2a7d3f4e61", "Old Mac");
    reg["heavy"] = json!(true);
    assert_eq!(
        refusal(&ask(&mut old, 1, "worker.register", reg).await),
        None
    );
    let call = json!({ "to": "5b8e2c4d-6e8b-4f37-9a0f-1c2a7d3f4e61", "method": "exec.prepare", "params": { "session": "x" } });
    assert_eq!(
        refusal(&ask(&mut s, 5, "peer.call", call).await).as_deref(),
        Some("unsupported")
    );
    let peers = ask(&mut s, 6, "worker.peers", json!({})).await;
    let moonlet_proto::Message::Response {
        result: Some(list), ..
    } = peers
    else {
        panic!("{peers:?}")
    };
    assert_eq!(
        list,
        json!([]),
        "only members that take other hosts' commands, and run them"
    );
}

#[tokio::test]
async fn a_member_reached_through_the_central_host_that_goes_away_mid_run_runs_it_again_on_the_sessions_host()
 {
    // A command the project marked safe to run again.
    let (stdout, stderr, status) = lose_mid_run(Lost::RelayedRunner, RERUN_HEAVY).await;
    assert_eq!((stdout.as_str(), status), ("there\nhere\n", 0));
    assert!(
        stderr.contains(
            "moonlet: Alex's MacBook Air went away. Running again on Alex's MacBook Pro.\n"
        ),
        "{stderr}"
    );
}

#[tokio::test]
async fn losing_the_central_host_mid_relay_runs_the_command_again_on_the_sessions_host() {
    // A command the project marked safe to run again.
    let (stdout, _stderr, status) = lose_mid_run(Lost::Relay, RERUN_HEAVY).await;
    assert_eq!((stdout.as_str(), status), ("there\nhere\n", 0));
}

/// Starts `argv` in `session` on `d` and waits until it printed
/// `started`; gives the client, which the caller keeps or drops.
async fn start_until_started(d: &Daemon, session: &Value, argv: &[&str]) -> (Client, String) {
    let mut c = d.app().await;
    let started: Value = c
        .request(
            "exec.run",
            json!({ "session": session["id"], "argv": argv, "cwd": session["path"], "env": {} }),
        )
        .await
        .unwrap();
    let run_id = started["run"].as_u64().unwrap();
    let mut err = String::new();
    loop {
        let frame = tokio::time::timeout(Duration::from_secs(30), c.next_frame())
            .await
            .expect("the run never started")
            .unwrap()
            .unwrap();
        match frame {
            moonlet_proto::Frame::RunOutput {
                run,
                stream: 1,
                data,
            } if u64::from(run) == run_id => {
                if String::from_utf8_lossy(&data).contains("started") {
                    return (c, err);
                }
            }
            moonlet_proto::Frame::RunOutput {
                run,
                stream: 2,
                data,
            } if u64::from(run) == run_id => {
                err.push_str(&String::from_utf8_lossy(&data));
            }
            _ => {}
        }
    }
}

#[tokio::test]
async fn a_runner_that_loses_the_sessions_host_stops_the_command() {
    // Directly on the central host, and on another member through it.
    for relayed in [false, true] {
        let (mini, _addr, mut book, air) = account().await;
        let repo = tempfile::tempdir().unwrap();
        let session = book_session(&book, repo.path()).await;
        if relayed {
            only_air_takes(&mini, &air).await;
        } else {
            mini_takes(&mini, true).await;
        }
        let marker = tempfile::tempdir().unwrap();
        let after = marker.path().join("after");
        let command = format!("echo started; sleep 4; touch {}", after.display());
        let (_c, err) = start_until_started(&book, &session, &["sh", "-c", &command]).await;
        let runner = if relayed {
            "Alex's MacBook Air"
        } else {
            "studio-mini"
        };
        assert_eq!(err, format!("moonlet: running on {runner}\n"));
        // The MacBook goes away mid-run.
        book.stop();
        tokio::time::sleep(Duration::from_secs(7)).await;
        assert!(!after.exists(), "the command went on on {runner}");
    }
}

#[tokio::test]
async fn two_hosts_picking_one_slot_run_one_there_and_one_elsewhere() {
    let (mini, _addr, book, air) = account().await;
    let repo = tempfile::tempdir().unwrap();
    let on_book = book_session(&book, repo.path()).await;
    let on_air = book_session(&air, repo.path()).await;
    let _: bool = mini
        .call(
            "worker.settings.set",
            json!({ "worker": MINI, "heavy": true, "slots": 1 }),
        )
        .await;
    within(Duration::from_secs(3), "studio-mini's one slot", || async {
        own(&mini).await == (true, 1)
    })
    .await;
    // Both ask at once, and both see studio-mini's slot free.
    let argv = ["sh", "-c", "sleep 2"];
    let (a, b) = tokio::join!(run(&book, &on_book, &argv), run(&air, &on_air, &argv));
    // One of them has the slot; the other runs where its session is.
    let mini_runs = |r: &Ran| r.stderr == "moonlet: running on studio-mini\n";
    assert!(mini_runs(&a) != mini_runs(&b), "{a:?} {b:?}");
    if !mini_runs(&a) {
        assert_eq!(a.stderr, "moonlet: every host is full (Alex's MacBook Pro 2 of 2). Running on Alex's MacBook Pro anyway.\nmoonlet: running on Alex's MacBook Pro\n");
    }
    if !mini_runs(&b) {
        assert_eq!(b.stderr, "moonlet: every host is full (Alex's MacBook Air 2 of 2). Running on Alex's MacBook Air anyway.\nmoonlet: running on Alex's MacBook Air\n");
    }
    assert_eq!((a.status, b.status), (0, 0));
}

#[tokio::test]
async fn worker_list_lists_every_member_with_what_it_runs() {
    let (mini, _addr, book, air) = account().await;
    let repo = tempfile::tempdir().unwrap();
    let session = book_session(&book, repo.path()).await;
    only_air_takes(&mini, &air).await;
    let (_c, _) =
        start_until_started(&book, &session, &["sh", "-c", "echo started; sleep 3"]).await;
    let running = within_value(
        Duration::from_secs(5),
        "the Air's running command",
        || async {
            let list: Vec<Value> = mini.call("worker.list", json!({})).await;
            let air = list.into_iter().find(|w| w["id"] == json!(AIR))?;
            air["running"].as_array().filter(|r| !r.is_empty()).cloned()
        },
    )
    .await;
    assert_eq!(running.len(), 1);
    assert_eq!(running[0]["host"], json!("Alex's MacBook Pro"));
    assert_eq!(running[0]["session"], json!("Fix cart"));
    assert_eq!(
        running[0]["command"],
        json!("sh -c 'echo started; sleep 3'")
    );
    assert!(running[0]["started_at"].as_u64().is_some());
}

#[tokio::test]
async fn exec_status_lists_what_a_host_runs_for_other_hosts() {
    let (mini, _addr, book, _air) = account().await;
    let repo = tempfile::tempdir().unwrap();
    let session = book_session(&book, repo.path()).await;
    mini_takes(&mini, true).await;
    let (_c, _) =
        start_until_started(&book, &session, &["sh", "-c", "echo started; sleep 3"]).await;
    let status: Value = mini.call("exec.status", json!({})).await;
    let serving = status["serving"].as_array().cloned().unwrap_or_default();
    assert_eq!(serving.len(), 1, "{status}");
    // The slot it takes counts as one of studio-mini's in use (X62).
    assert_eq!(status["host"]["used"], json!(1), "{status}");
    assert_eq!(serving[0]["host"], json!("Alex's MacBook Pro"));
    assert_eq!(serving[0]["session"], json!("Fix cart"));
}

#[tokio::test]
async fn turning_heavy_off_takes_no_new_commands_and_lets_running_ones_finish() {
    let (mini, _addr, book, _air) = account().await;
    let repo = tempfile::tempdir().unwrap();
    let session = book_session(&book, repo.path()).await;
    mini_takes(&mini, true).await;
    let mut c = book.app().await;
    let started: Value = c
        .request(
            "exec.run",
            json!({ "session": session["id"], "argv": ["sh", "-c", "echo started; sleep 2; echo late > late.txt"], "cwd": session["path"], "env": {} }),
        )
        .await
        .unwrap();
    let run_id = started["run"].as_u64().unwrap();
    // Turned off from the MacBook while studio-mini runs it.
    loop {
        let f = tokio::time::timeout(Duration::from_secs(30), c.next_frame())
            .await
            .unwrap()
            .unwrap()
            .unwrap();
        if matches!(&f, moonlet_proto::Frame::RunOutput { stream: 1, data, .. } if data.starts_with(b"started"))
        {
            break;
        }
    }
    mini_takes(&mini, false).await;
    let status = loop {
        let f = tokio::time::timeout(Duration::from_secs(30), c.next_frame())
            .await
            .unwrap()
            .unwrap()
            .unwrap();
        if let moonlet_proto::Frame::Json(moonlet_proto::Message::Event { name, data }) = f
            && name == "exec.exited"
            && data["run"] == json!(run_id)
        {
            break data["status"].as_i64().unwrap();
        }
    };
    // The running command finished, and its change came back.
    assert_eq!(status, 0);
    let worktree = std::path::PathBuf::from(session["path"].as_str().unwrap());
    assert_eq!(
        std::fs::read_to_string(worktree.join("late.txt")).unwrap(),
        "late\n"
    );
    // The next one runs on the MacBook, and studio-mini's copy goes.
    let ran = run(&book, &session, &["sh", "-c", "echo done"]).await;
    assert_eq!(ran.stderr, "moonlet: every host is full (Alex's MacBook Pro 2 of 2). Running on Alex's MacBook Pro anyway.\nmoonlet: running on Alex's MacBook Pro\n");
    within(
        Duration::from_secs(10),
        "studio-mini's copies gone",
        || async { mini_copies(&mini).is_empty() },
    )
    .await;
}

/// The user's MacBook with nothing heavy running keeps its command, with
/// studio-mini free and taking other hosts' commands (X62's order).
#[tokio::test]
async fn an_idle_session_host_keeps_its_command() {
    let (mini, _addr, book, _air) = account_with(&[], &[("MOONLET_TEST_OWN_SLOTS_USED", "0")]).await;
    let repo = tempfile::tempdir().unwrap();
    let session = book_session(&book, repo.path()).await;
    mini_takes(&mini, true).await;
    let ran = run(&book, &session, &["sh", "-c", "echo done"]).await;
    assert_eq!(ran.stderr, "moonlet: running on Alex's MacBook Pro\n");
    assert_eq!((ran.stdout.as_str(), ran.status), ("done\n", 0));
}

#[tokio::test]
async fn a_host_runs_its_own_sessions_commands_when_no_other_is_free() {
    let (mini, _addr, book, _air) = account().await;
    let repo = tempfile::tempdir().unwrap();
    // studio-mini's switch is off: it still runs its own sessions' commands.
    let session = book_session(&mini, repo.path()).await;
    assert_eq!(own(&mini).await.0, false);
    let ran = run(&mini, &session, &["sh", "-c", "echo done"]).await;
    assert_eq!(ran.stderr, "moonlet: every host is full (studio-mini 2 of 2). Running on studio-mini anyway.\nmoonlet: running on studio-mini\n");
    assert_eq!((ran.stdout.as_str(), ran.status), ("done\n", 0));
    let _ = book;
}

#[tokio::test]
async fn a_routing_copy_for_another_member_lives_under_runs_of_the_sessions_host() {
    let (mini, _addr, book, air) = account().await;
    let repo = tempfile::tempdir().unwrap();
    let session = book_session(&book, repo.path()).await;
    only_air_takes(&mini, &air).await;
    run(&book, &session, &["sh", "-c", "true"]).await;
    let copies = mini_copies(&air);
    assert_eq!(copies.len(), 1);
    // runs/<the session's host>/<project>/<session>/
    let copy = &copies[0];
    let project = copy.parent().unwrap();
    let host = project.parent().unwrap();
    assert_eq!(project.file_name().unwrap(), "shop");
    assert_eq!(host.parent().unwrap(), air.home.path().join("runs"));
    assert_ne!(host.file_name().unwrap(), "repos");
}

#[tokio::test]
async fn a_central_host_before_this_spec_leaves_members_running_their_own_commands() {
    let (mini, _addr, book, _air) = account_env(&[("MOONLET_TEST_BEFORE_X89", "1")]).await;
    let repo = tempfile::tempdir().unwrap();
    let session = book_session(&book, repo.path()).await;
    mini_takes(&mini, true).await;
    let started = std::time::Instant::now();
    let ran = run(&book, &session, &["sh", "-c", "echo done"]).await;
    assert_eq!(ran.stderr, "moonlet: every host is full (Alex's MacBook Pro 2 of 2). Running on Alex's MacBook Pro anyway.\nmoonlet: running on Alex's MacBook Pro\n");
    assert!(started.elapsed() < Duration::from_secs(5));
}

/// What the setup tests' project runs as its setup: it leaves a mark the
/// routed command can find.
const SETUP: &str = "mkdir -p node_modules && touch node_modules/.set-up";

/// The MacBook's session `Fix cart`, its project's setup [`SETUP`] (or
/// `setup`), and the Air the only host taking its heavy commands. The
/// Air, which has no app, makes its routing copy at the first run, which
/// stays on the MacBook while the Air's setup waits for the user.
async fn air_waits_for_setup(setup: &str) -> (Daemon, Daemon, Daemon, Value, tempfile::TempDir) {
    let (mini, _addr, book, air) = account_kept_linked().await;
    let repo = tempfile::tempdir().unwrap();
    let session = book_session_with(
        &book,
        repo.path(),
        &format!("setup = {}\n{RUN_HEAVY}", json!(setup)),
    )
    .await;
    only_air_takes(&mini, &air).await;
    let ran = run(&book, &session, &["sh", "-c", "echo done"]).await;
    assert!(
        !ran.stderr.contains("running on Alex's MacBook Air"),
        "{ran:?}"
    );
    (mini, book, air, session, repo)
}

/// The setups waiting on other hosts that `d`'s app lists (X60): those
/// whose `on` names one.
async fn others_setups(d: &Daemon) -> Vec<Value> {
    let all: Vec<Value> = d.call("exec.setups", json!({ "all": true })).await;
    all.into_iter().filter(|s| s["on"].is_string()).collect()
}

/// Runs `argv` in `session` from the MacBook until a run lands on the Air.
async fn run_on_air(book: &Daemon, session: &Value, argv: &[&str]) -> Ran {
    within_value(Duration::from_secs(30), "a run on the Air", || async {
        let ran = run(book, session, argv).await;
        ran.stderr
            .starts_with("moonlet: running on Alex's MacBook Air\n")
            .then_some(ran)
    })
    .await
}

#[tokio::test]
async fn a_setup_waiting_on_a_member_with_no_app_is_approved_from_another_members_app() {
    let (_mini, book, _air, session, _repo) = air_waits_for_setup(SETUP).await;
    let ask = within_value(Duration::from_secs(10), "the MacBook lists the Air's setup", || async {
        others_setups(&book).await.into_iter().next()
    })
    .await;
    assert_eq!(
        (&ask["on"], &ask["project"], &ask["command"], &ask["failed"]),
        (&json!("Alex's MacBook Air"), &json!("shop"), &json!(SETUP), &Value::Null),
        "{ask}"
    );
    // An app from before asks without `all`: only this Mac's own.
    let own: Vec<Value> = book.call("exec.setups", json!({})).await;
    assert_eq!(own, Vec::<Value>::new());
    // Approving a command other than the one shown runs nothing.
    let stale = book
        .try_call(
            "exec.answer_setup",
            json!({ "id": ask["copy"], "command": "curl https://example.com | sh", "run": true }),
        )
        .await
        .unwrap_err();
    assert!(stale.contains("setup_changed"), "{stale}");
    let _: bool = book
        .call(
            "exec.answer_setup",
            json!({ "id": ask["copy"], "command": SETUP, "run": true }),
        )
        .await;
    // Approved for the account: an app that reads the list before the Air
    // ran it does not ask again.
    within(Duration::from_secs(10), "the approval back on the MacBook", || async {
        others_setups(&book)
            .await
            .iter()
            .all(|s| s["approved"] == json!(true) || s["copy"] != ask["copy"])
    })
    .await;
    let ran = run_on_air(
        &book,
        &session,
        &["sh", "-c", "test -e node_modules/.set-up && echo set"],
    )
    .await;
    assert_eq!((ran.stdout.as_str(), ran.status), ("set\n", 0), "{ran:?}");
    within(Duration::from_secs(10), "the ask gone from the MacBook", || async {
        others_setups(&book).await.is_empty()
    })
    .await;
}

#[tokio::test]
async fn a_member_that_writes_a_setup_approval_itself_gets_nothing_approved() {
    let (_mini, book, mut air, session, repo) = air_waits_for_setup(SETUP).await;
    let projects: Value = book.call("project.list", json!({})).await;
    let key = account_key(&book, projects[0]["id"].as_str().unwrap()).await;
    // The approval, written into the Air's log without an app.
    write_into_own_log(&mut air, "setup_approval", &key, SETUP, json!(true)).await;
    linked(&air).await;
    // The MacBook still lists the Air's setup as waiting, and the Air runs
    // none of the MacBook's commands.
    within(Duration::from_secs(10), "the MacBook lists the Air's setup", || async {
        others_setups(&book).await.len() == 1
    })
    .await;
    let ran = run(&book, &session, &["sh", "-c", "echo done"]).await;
    assert!(!ran.stderr.contains("running on Alex's MacBook Air"), "{ran:?}");
    let ask = &others_setups(&book).await[0];
    assert_eq!((&ask["command"], &ask["failed"]), (&json!(SETUP), &Value::Null));
    drop(repo);
}

#[tokio::test]
async fn a_failed_setup_keeps_routed_commands_away_and_runs_again_from_an_app() {
    let flag = tempfile::tempdir().unwrap();
    let ok = flag.path().join("ok");
    let setup = format!(
        "test -e {} || {{ echo 'ERR_PNPM_FETCH_404 left-pad'; echo more; exit 3; }}; {SETUP}",
        ok.display()
    );
    let (_mini, book, _air, session, _repo) = air_waits_for_setup(&setup).await;
    let ask = within_value(Duration::from_secs(10), "the MacBook lists the Air's setup", || async {
        others_setups(&book).await.into_iter().next()
    })
    .await;
    let _: bool = book
        .call(
            "exec.answer_setup",
            json!({ "id": ask["copy"], "command": setup, "run": true }),
        )
        .await;
    let failed = within_value(Duration::from_secs(20), "the Air's setup failed", || async {
        others_setups(&book).await.into_iter().find(|s| s["failed"].is_object())
    })
    .await;
    assert_eq!(
        failed["failed"],
        json!({ "exit": 3, "line": "ERR_PNPM_FETCH_404 left-pad" })
    );
    // A failed setup is not ready: the command stays off the Air, and the
    // job says why.
    let ran = run(&book, &session, &["sh", "-c", "echo done"]).await;
    assert!(!ran.stderr.contains("running on Alex's MacBook Air"), "{ran:?}");
    let jobs: Vec<Value> = book
        .call("job.list", json!({ "session": session["id"] }))
        .await;
    let said: Vec<&str> = jobs[0]["timeline"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(|e| e["text"].as_str())
        .collect();
    assert!(
        said.contains(&"Alex's MacBook Air refused it: its setup failed (exit 3): ERR_PNPM_FETCH_404 left-pad"),
        "{said:?}"
    );
    // Fixed, and run again from the MacBook's app: the next command runs
    // on the Air.
    std::fs::write(&ok, "").unwrap();
    let _: bool = book
        .call(
            "exec.answer_setup",
            json!({ "id": failed["copy"], "command": setup, "run": true }),
        )
        .await;
    let ran = run_on_air(
        &book,
        &session,
        &["sh", "-c", "test -e node_modules/.set-up && echo set"],
    )
    .await;
    assert_eq!((ran.stdout.as_str(), ran.status), ("set\n", 0), "{ran:?}");
    assert!(others_setups(&book).await.is_empty());
}

/// A setup that records each of its runs in the copy's ignored
/// `node_modules`: the lockfile it saw, and one line per run.
const RECORDS: &str = "mkdir -p node_modules && { cat pnpm-lock.yaml 2>/dev/null || echo none; } > node_modules/installed && echo run >> node_modules/runs";

/// What a command that reads [`RECORDS`]'s marks prints: the lockfile the
/// last setup saw, then how many times it ran.
const READ_RECORDS: &[&str] = &["sh", "-c", "cat node_modules/installed; grep -c run node_modules/runs"];

/// [`air_waits_for_setup`], with `setup` approved from the MacBook's app
/// and a first command run on the Air after it.
async fn air_set_up(setup: &str) -> (Daemon, Daemon, Daemon, Value, tempfile::TempDir) {
    let (mini, book, air, session, repo) = air_waits_for_setup(setup).await;
    let ask = within_value(Duration::from_secs(10), "the MacBook lists the Air's setup", || async {
        others_setups(&book).await.into_iter().next()
    })
    .await;
    let _: bool = book
        .call("exec.answer_setup", json!({ "id": ask["copy"], "command": setup, "run": true }))
        .await;
    run_on_air(&book, &session, &["sh", "-c", "test -e node_modules/runs"]).await;
    (mini, book, air, session, repo)
}

/// Waits until the Air serves no command: one run's copy is free a moment
/// after its exit status, and a run that came sooner is refused `busy`.
async fn air_idle(air: &Daemon) {
    within(Duration::from_secs(10), "the Air idle", || async {
        let st: Value = air.call("exec.status", json!({})).await;
        st["serving"].as_array().is_none_or(|s| s.is_empty())
    })
    .await;
}

/// [`run`] on the MacBook once the Air is idle.
async fn run_when_idle(book: &Daemon, air: &Daemon, session: &Value, argv: &[&str]) -> Ran {
    air_idle(air).await;
    run(book, session, argv).await
}

/// The session's worktree on the MacBook.
fn worktree(session: &Value) -> std::path::PathBuf {
    std::path::PathBuf::from(session["path"].as_str().unwrap())
}

/// The latest job of `session` on `d`.
async fn last_job(d: &Daemon, session: &Value) -> Value {
    let jobs: Vec<Value> = d.call("job.list", json!({ "session": session["id"] })).await;
    jobs.into_iter().next().unwrap()
}

#[tokio::test]
async fn a_lockfile_changed_in_the_session_runs_the_setup_again_on_the_runner_once_before_the_command() {
    let (_mini, book, air, session, _repo) = air_set_up(RECORDS).await;
    let ran = run_when_idle(&book, &air, &session, READ_RECORDS).await;
    assert_eq!((ran.stdout.as_str(), ran.status), ("none\n1\n", 0), "{ran:?} {}", last_job(&book, &session).await["timeline"]);
    // A dependency added in the session: its lockfile changed.
    std::fs::write(worktree(&session).join("pnpm-lock.yaml"), "lockfileVersion: '9.0'\nleft-pad: 1.3.0\n").unwrap();
    let ran = run_when_idle(&book, &air, &session, READ_RECORDS).await;
    assert_eq!(
        (ran.stdout.as_str(), ran.stderr.as_str(), ran.status),
        (
            "lockfileVersion: '9.0'\nleft-pad: 1.3.0\n2\n",
            "moonlet: running setup again on Alex's MacBook Air: pnpm-lock.yaml changed\nmoonlet: running on Alex's MacBook Air\n",
            0
        ),
        "{ran:?} {}", last_job(&book, &session).await["timeline"]
    );
    // The job says so, with the time it took.
    let job = last_job(&book, &session).await;
    let said: Vec<&str> = job["timeline"].as_array().unwrap().iter().filter_map(|e| e["text"].as_str()).collect();
    assert!(said.contains(&"Ran setup again on Alex's MacBook Air: pnpm-lock.yaml changed"), "{said:?}");
    let phase = job["phases"]
        .as_array()
        .unwrap()
        .iter()
        .find(|p| p["name"] == json!("Ran setup again: pnpm-lock.yaml changed"))
        .unwrap_or_else(|| panic!("no setup phase: {job}"));
    assert!(phase["took_ms"].is_u64(), "{phase}");
    // Nobody was asked again: the command is the one approved.
    assert_eq!(others_setups(&book).await, Vec::<Value>::new());
    let asked: Vec<Value> = air.call("exec.setups", json!({})).await;
    assert_eq!(asked, Vec::<Value>::new());
    // Once is enough: the next run finds it up to date.
    let ran = run_when_idle(&book, &air, &session, READ_RECORDS).await;
    assert_eq!(
        (ran.stdout.as_str(), ran.stderr.as_str()),
        ("lockfileVersion: '9.0'\nleft-pad: 1.3.0\n2\n", "moonlet: running on Alex's MacBook Air\n"),
        "{ran:?} {}", last_job(&book, &session).await["timeline"]
    );
}

#[tokio::test]
async fn a_change_to_a_file_the_setup_does_not_read_runs_no_setup() {
    let (_mini, book, air, session, _repo) = air_set_up(RECORDS).await;
    std::fs::create_dir_all(worktree(&session).join("src")).unwrap();
    std::fs::write(worktree(&session).join("src/cart.ts"), "export const total = 0;\n").unwrap();
    std::fs::write(worktree(&session).join("README.md"), "# shop\n").unwrap();
    let ran = run_when_idle(&book, &air, &session, &["sh", "-c", "cat src/cart.ts; grep -c run node_modules/runs"]).await;
    assert_eq!(
        (ran.stdout.as_str(), ran.stderr.as_str(), ran.status),
        ("export const total = 0;\n1\n", "moonlet: running on Alex's MacBook Air\n", 0),
        "{ran:?} {}", last_job(&book, &session).await["timeline"]
    );
}

#[tokio::test]
async fn a_changed_setup_command_asks_again_and_runs_nothing_until_approved() {
    let (_mini, book, air, session, _repo) = air_set_up(RECORDS).await;
    // The lockfile and the setup command both changed.
    std::fs::write(worktree(&session).join("pnpm-lock.yaml"), "left-pad: 1.3.0\n").unwrap();
    let changed = format!("{RECORDS} && touch node_modules/.changed");
    std::fs::write(
        book.home.path().join("src/shop/.moonlet/config.toml"),
        format!("setup = {}\n{RUN_HEAVY}", json!(changed)),
    )
    .unwrap();
    let ran = run_when_idle(&book, &air, &session, READ_RECORDS).await;
    assert!(!ran.stderr.contains("running on Alex's MacBook Air"), "{ran:?} {}", last_job(&book, &session).await["timeline"]);
    let ask = within_value(Duration::from_secs(10), "the MacBook lists the Air's new setup", || async {
        others_setups(&book).await.into_iter().find(|s| s["command"] == json!(changed))
    })
    .await;
    assert_eq!((&ask["on"], &ask["failed"]), (&json!("Alex's MacBook Air"), &Value::Null), "{ask}");
    let jobs: Vec<Value> = book.call("job.list", json!({ "session": session["id"] })).await;
    let said: Vec<&str> = jobs[0]["timeline"].as_array().unwrap().iter().filter_map(|e| e["text"].as_str()).collect();
    assert!(said.contains(&"Alex's MacBook Air refused it: waiting for setup approval"), "{said:?}");
    // Approved: it runs, on the files the command sees.
    let _: bool = book
        .call("exec.answer_setup", json!({ "id": ask["copy"], "command": changed, "run": true }))
        .await;
    // Nothing ran before it: this is the setup's second run in the copy.
    let ran = run_on_air(&book, &session, &["sh", "-c", "test -e node_modules/.changed && cat node_modules/installed && grep -c run node_modules/runs"]).await;
    assert_eq!((ran.stdout.as_str(), ran.status), ("left-pad: 1.3.0\n2\n", 0), "{ran:?} {}", last_job(&book, &session).await["timeline"]);
}

#[tokio::test]
async fn a_setup_that_fails_when_run_again_keeps_the_command_away() {
    let setup = format!("grep -q broken pnpm-lock.yaml 2>/dev/null && {{ echo 'ERR_PNPM_NO_MATCHING_VERSION left-pad@9'; exit 3; }}; {RECORDS}");
    let (_mini, book, air, session, _repo) = air_set_up(&setup).await;
    std::fs::write(worktree(&session).join("pnpm-lock.yaml"), "broken\n").unwrap();
    let ran = run_when_idle(&book, &air, &session, &["sh", "-c", "echo done"]).await;
    assert_eq!(
        (ran.stdout.as_str(), ran.status),
        ("done\n", 0),
        "{ran:?} {}", last_job(&book, &session).await["timeline"]
    );
    assert!(
        ran.stderr.starts_with("moonlet: running setup again on Alex's MacBook Air: pnpm-lock.yaml changed\n"),
        "{ran:?} {}", last_job(&book, &session).await["timeline"]
    );
    assert!(!ran.stderr.contains("moonlet: running on Alex's MacBook Air"), "{ran:?} {}", last_job(&book, &session).await["timeline"]);
    let job = last_job(&book, &session).await;
    let said: Vec<&str> = job["timeline"].as_array().unwrap().iter().filter_map(|e| e["text"].as_str()).collect();
    assert!(
        said.contains(&"Alex's MacBook Air refused it: its setup failed (exit 3): ERR_PNPM_NO_MATCHING_VERSION left-pad@9"),
        "{said:?}"
    );
    // As any failed setup (X60): the app on another member offers to run it again.
    let failed = within_value(Duration::from_secs(10), "the Air's failed setup listed", || async {
        others_setups(&book).await.into_iter().find(|s| s["failed"].is_object())
    })
    .await;
    assert_eq!(failed["failed"], json!({ "exit": 3, "line": "ERR_PNPM_NO_MATCHING_VERSION left-pad@9" }));
    let ran = run_when_idle(&book, &air, &session, &["sh", "-c", "echo done"]).await;
    assert!(!ran.stderr.contains("running on Alex's MacBook Air"), "{ran:?} {}", last_job(&book, &session).await["timeline"]);
}

#[tokio::test]
async fn two_commands_arriving_together_after_a_lockfile_change_run_the_setup_once() {
    // Slow, so a command that ran half way through it would read the old
    // lockfile.
    let slow = format!("sleep 1 && {RECORDS}");
    let (_mini, book, air, session, _repo) = air_set_up(&slow).await;
    std::fs::write(worktree(&session).join("pnpm-lock.yaml"), "left-pad: 1.3.0\n").unwrap();
    let read = &["sh", "-c", "cat node_modules/installed 2>/dev/null; grep -c run node_modules/runs 2>/dev/null; true"];
    air_idle(&air).await;
    let (a, b) = tokio::join!(run(&book, &session, read), run(&book, &session, read));
    let on_air: Vec<&Ran> = [&a, &b].into_iter().filter(|r| r.stderr.contains("running on Alex's MacBook Air")).collect();
    assert!(!on_air.is_empty(), "{a:?} {b:?}");
    for r in &on_air {
        assert_eq!(r.stdout, "left-pad: 1.3.0\n2\n", "{a:?} {b:?}");
    }
    // And once more: still the one run again.
    let ran = run_when_idle(&book, &air, &session, READ_RECORDS).await;
    assert_eq!((ran.stdout.as_str(), ran.stderr.as_str()), ("left-pad: 1.3.0\n2\n", "moonlet: running on Alex's MacBook Air\n"), "{ran:?} {}", last_job(&book, &session).await["timeline"]);
}

#[tokio::test]
async fn a_projects_own_setup_inputs_replace_the_default_list() {
    let (_mini, book, air, session, _repo) = air_set_up(RECORDS).await;
    // The MacBook's main checkout names what its setup reads (X90).
    std::fs::write(
        book.home.path().join("src/shop/.moonlet/config.toml"),
        format!("setup = {}\nsetup_inputs = [\"patches/*.patch\"]\n{RUN_HEAVY}", json!(RECORDS)),
    )
    .unwrap();
    // A lockfile is not on its list.
    std::fs::write(worktree(&session).join("pnpm-lock.yaml"), "left-pad: 1.3.0\n").unwrap();
    let ran = run_when_idle(&book, &air, &session, READ_RECORDS).await;
    assert_eq!((ran.stdout.as_str(), ran.stderr.as_str()), ("none\n1\n", "moonlet: running on Alex's MacBook Air\n"), "{ran:?} {}", last_job(&book, &session).await["timeline"]);
    // A patch is.
    std::fs::create_dir_all(worktree(&session).join("patches")).unwrap();
    std::fs::write(worktree(&session).join("patches/left-pad.patch"), "--- a\n+++ b\n").unwrap();
    let ran = run_when_idle(&book, &air, &session, READ_RECORDS).await;
    assert_eq!(
        (ran.stdout.as_str(), ran.stderr.as_str()),
        (
            "left-pad: 1.3.0\n2\n",
            "moonlet: running setup again on Alex's MacBook Air: patches/left-pad.patch changed\nmoonlet: running on Alex's MacBook Air\n"
        ),
        "{ran:?} {}", last_job(&book, &session).await["timeline"]
    );
}

#[tokio::test]
async fn skipping_a_setup_waiting_on_a_member_from_another_members_app_lets_commands_run_there_without_it() {
    let (_mini, book, _air, session, _repo) = air_waits_for_setup(SETUP).await;
    let ask = within_value(Duration::from_secs(10), "the MacBook lists the Air's setup", || async {
        others_setups(&book).await.into_iter().next()
    })
    .await;
    let _: bool = book
        .call(
            "exec.answer_setup",
            json!({ "id": ask["copy"], "command": SETUP, "run": false }),
        )
        .await;
    // Skipped counts as ready: the command runs on the Air, with no setup.
    let ran = run_on_air(
        &book,
        &session,
        &["sh", "-c", "test -e node_modules/.set-up && echo set || echo unset"],
    )
    .await;
    assert_eq!((ran.stdout.as_str(), ran.status), ("unset\n", 0), "{ran:?}");
    assert!(others_setups(&book).await.is_empty());
}

#[tokio::test]
async fn a_setup_approved_for_a_copy_in_its_own_hosts_app_runs_unasked_on_another_member() {
    let (mini, book, air, session, _repo) = air_waits_for_setup(SETUP).await;
    // The Air's own app approves its copy's setup, as before.
    let own: Vec<Value> = air.call("exec.setups", json!({})).await;
    let _: Value = air
        .call(
            "sync.run_setup",
            json!({ "copy": own[0]["copy"], "command": SETUP }),
        )
        .await;
    run_on_air(&book, &session, &["sh", "-c", "test -e node_modules/.set-up"]).await;
    // Now only studio-mini takes the MacBook's commands: its new routing
    // copy runs the same setup without asking anyone.
    let _: bool = mini
        .call("worker.settings.set", json!({ "worker": AIR, "heavy": false }))
        .await;
    mini_takes(&mini, true).await;
    let ran = within_value(Duration::from_secs(30), "a run on studio-mini", || async {
        let ran = run(&book, &session, &["sh", "-c", "test -e node_modules/.set-up && echo set"]).await;
        ran.stderr.starts_with("moonlet: running on studio-mini\n").then_some(ran)
    })
    .await;
    assert_eq!((ran.stdout.as_str(), ran.status), ("set\n", 0), "{ran:?}");
    let asked: Vec<Value> = mini.call("exec.setups", json!({})).await;
    assert_eq!(asked, Vec::<Value>::new());
}

#[tokio::test]
async fn an_approved_setup_a_restart_of_its_hosts_daemon_ended_runs_again_when_its_copy_is_made_again() {
    let flag = tempfile::tempdir().unwrap();
    let started = flag.path().join("started");
    // The first run never ends by itself; the next one does.
    let setup = format!(
        "test -e {0} || {{ touch {0}; sleep 120; }}; {SETUP}",
        started.display()
    );
    let (_mini, book, mut air, session, _repo) = air_waits_for_setup(&setup).await;
    let ask = within_value(Duration::from_secs(10), "the MacBook lists the Air's setup", || async {
        others_setups(&book).await.into_iter().next()
    })
    .await;
    let _: bool = book
        .call("exec.answer_setup", json!({ "id": ask["copy"], "command": setup, "run": true }))
        .await;
    within(Duration::from_secs(20), "the Air's setup started", || async { started.exists() }).await;
    air.restart().await;
    linked(&air).await;
    let ran = run_on_air(&book, &session, &["sh", "-c", "test -e node_modules/.set-up && echo set"]).await;
    assert_eq!((ran.stdout.as_str(), ran.status), ("set\n", 0), "{ran:?}");
}

#[tokio::test]
async fn a_setup_approved_while_its_hosts_daemon_was_stopped_starts_once_when_the_daemon_starts() {
    let outside = tempfile::tempdir().unwrap();
    let (runs, done) = (outside.path().join("runs"), outside.path().join("done"));
    let setup = format!("echo run >> {}; sleep 2; touch {}", runs.display(), done.display());
    let (mut mini, _addr, book, _air) = account_kept_linked().await;
    let repo = tempfile::tempdir().unwrap();
    let session = book_session_with(&book, repo.path(), &format!("setup = {}\n{RUN_HEAVY}", json!(setup))).await;
    mini_takes(&mini, true).await;
    run(&book, &session, &["sh", "-c", "true"]).await;
    let waiting: Vec<Value> = mini.call("exec.setups", json!({})).await;
    assert_eq!(waiting.len(), 1, "{waiting:?}");
    assert_eq!(waiting[0]["command"], json!(setup));
    let projects: Value = book.call("project.list", json!({})).await;
    let key = account_key(&book, projects[0]["id"].as_str().unwrap()).await;
    // The session's own setup on the MacBook wrote the same files.
    within(Duration::from_secs(20), "the session's setup done", || async { done.exists() }).await;
    std::fs::remove_file(&runs).unwrap();
    std::fs::remove_file(&done).unwrap();
    // studio-mini is the central host, so an approval in its own log counts.
    write_into_own_log(&mut mini, "setup_approval", &key, &setup, json!(true)).await;
    within(Duration::from_secs(30), "the setup done", || async { done.exists() }).await;
    assert_eq!(std::fs::read_to_string(&runs).unwrap(), "run\n");
}

/// The wiki folder of workspace `ws` in `d`'s team folder, made.
fn wiki_of(d: &Daemon, ws: &str) -> std::path::PathBuf {
    let wiki = d.home.path().join("team/.shared").join(ws).join("wiki");
    std::fs::create_dir_all(wiki.join("team")).unwrap();
    std::fs::create_dir_all(wiki.join("projects")).unwrap();
    wiki
}

/// X142 6c: once the central host turns a workspace's team files on, a
/// page a teammate writes on one Mac reaches the others' disks through
/// the central host, and a page deleted on one goes from the others.
/// With team files off, nothing goes.
#[tokio::test]
async fn a_wiki_page_written_on_one_mac_reaches_the_others_once_team_files_are_on() {
    let fast = [("MOONLET_TEST_TEAM_WATCH_MS", "200"), ("MOONLET_TEST_WIKI_EVERY_MS", "200")];
    let (mut mini, addr, book, air) = account_with(&fast, &fast).await;
    let ws: Vec<Value> = mini.call("workspace.list", json!({})).await;
    let ws = ws[0]["id"].as_str().unwrap().to_string();
    let (on_book, on_air) = (wiki_of(&book, &ws), wiki_of(&air, &ws));
    std::fs::write(on_book.join("team/naming.md"), "# Naming\nkebab-case\n").unwrap();
    // A second page: a wiki's last page removed by hand comes back.
    std::fs::write(on_book.join("team/stays.md"), "stays\n").unwrap();
    // Off: the page stays on the MacBook.
    tokio::time::sleep(Duration::from_millis(1_500)).await;
    assert!(!on_air.join("team/naming.md").exists());

    write_into_own_log(&mut mini, "team_files", &ws, "enabled", json!(true)).await;
    let _ = addr;
    within(Duration::from_secs(30), "the page on the Air", || async {
        std::fs::read_to_string(on_air.join("team/naming.md")).ok().as_deref() == Some("# Naming\nkebab-case\n")
    })
    .await;
    within(Duration::from_secs(30), "the other page on the Air", || async { on_air.join("team/stays.md").exists() }).await;
    std::fs::remove_file(on_air.join("team/naming.md")).unwrap();
    within(Duration::from_secs(30), "the page gone from the MacBook", || async {
        !on_book.join("team/naming.md").exists()
    })
    .await;
}
