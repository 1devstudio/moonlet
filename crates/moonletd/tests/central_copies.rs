//! X72: every session of a member is listed on the central host, with the
//! member that owns it, and the central host keeps a copy of its worktree. A central host listens on 127.0.0.1
//! (`MOONLET_MOBILE_ADDRS`) instead of a Tailscale address, and a Mac pairs
//! with it and links, as the desktop app makes it do.

mod common;

use std::path::{Path, PathBuf};
use std::time::Duration;

use common::*;
use moonlet_proto::methods::{DeviceKind, MobilePairing};
use serde_json::{Value, json};

const BOOK: &str = "7d3f1c2a-5b8e-4e61-9a0f-2c4d6e8b1f37";
const MINI: &str = CENTRAL_ID;
/// studio-max, another central host.
const MAX: &str = "22222222-2222-4222-8222-222222222222";

/// A Mac with a fixed worker id and name, not linked yet. Its own
/// "Tailscale address" is 127.0.0.2, so linking to 127.0.0.1 is not
/// linking to itself.
async fn mac(id: &str, name: &str) -> Daemon {
    mac_with(id, name, &[]).await
}

/// [`mac`], with more of the daemon's environment.
async fn mac_with(id: &str, name: &str, extra: &[(&str, &str)]) -> Daemon {
    let home = tempfile::tempdir().unwrap();
    std::fs::write(
        home.path().join("link.json"),
        json!({ "central": null, "worker": { "id": id, "name": name, "enabled": false } })
            .to_string(),
    )
    .unwrap();
    let mut env = vec![("MOONLET_MOBILE_ADDRS", "127.0.0.2")];
    env.extend_from_slice(extra);
    Daemon::start(home, &env).await
}

/// Makes `central` the Mac's central host.
async fn link(mac: &Daemon, central: &Daemon, addr: &str) {
    link_through(mac, central, addr, addr).await;
}

/// [`link`], the Mac reaching `central` at `through`, which carries its
/// link on to `addr`.
async fn link_through(mac: &Daemon, central: &Daemon, addr: &str, through: &str) {
    let p: MobilePairing = central
        .call("mobile.pair_start", json!({ "kind": "desktop" }))
        .await;
    let token =
        moonlet_link::tailnet::pair(&[addr.to_string()], &p.code, "MacBook", DeviceKind::Desktop)
            .await
            .unwrap()
            .token;
    let _: Value = mac
        .call(
            "link.set",
            json!({ "central": { "name": "studio-mini", "addrs": [through], "token": token } }),
        )
        .await;
}

fn git(dir: &std::path::Path, args: &[&str]) {
    let out = std::process::Command::new("git")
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
}

/// A project `shop` with one commit and an origin, added to `d`; gives its
/// id. Its origin names it the same on every member (X41's identity).
async fn shop(d: &Daemon) -> String {
    let repo = d.home.path().join("src/shop");
    std::fs::create_dir_all(&repo).unwrap();
    git(&repo, &["init", "-q", "-b", "main"]);
    git(
        &repo,
        &[
            "remote",
            "add",
            "origin",
            "https://github.com/acme/shop.git",
        ],
    );
    std::fs::write(repo.join("README.md"), "shop\n").unwrap();
    git(&repo, &["add", "."]);
    git(
        &repo,
        &[
            "-c",
            "user.name=t",
            "-c",
            "user.email=t@t",
            "commit",
            "-q",
            "-m",
            "shop",
        ],
    );
    let project: Value = d.call("project.add", json!({ "path": repo })).await;
    project["id"].as_str().unwrap().to_string()
}

async fn new_session(d: &Daemon, project: &str, name: &str) -> Value {
    d.call(
        "session.create",
        json!({ "project_id": project, "name": name, "agent": "none" }),
    )
    .await
}

/// The central host's list with other members' sessions in it.
async fn with_copies(d: &Daemon) -> Vec<Value> {
    d.call("session.list", json!({ "copies": true })).await
}

#[tokio::test]
async fn a_session_made_on_a_member_is_listed_on_the_central_host_with_its_owner() {
    let (mini, addr) = central(&[]).await;
    let book = mac(BOOK, "MacBook").await;
    link(&book, &mini, &addr).await;
    let project = shop(&book).await;
    let made = new_session(&book, &project, "fix-cart").await;

    let listed = within_value(
        Duration::from_secs(5),
        "fix-cart on studio-mini",
        || async {
            with_copies(&mini)
                .await
                .into_iter()
                .find(|s| s["id"] == made["id"])
        },
    )
    .await;
    assert_eq!(listed["name"], json!("fix-cart"));
    assert_eq!(listed["branch"], made["branch"]);
    assert_eq!(
        listed["owner"],
        json!({ "worker": BOOK, "name": "MacBook", "reachable": true })
    );

    // Without `copies`, the list is the central host's own, as before, so
    // an app that lists every member itself never shows one twice.
    let own: Vec<Value> = mini.call("session.list", json!({})).await;
    assert!(own.iter().all(|s| s["id"] != made["id"]));
}

/// X130: the labels a member puts on its session show on the central
/// host's copy, which the phone lists.
#[tokio::test]
async fn a_members_labels_show_on_the_central_host() {
    let (mini, addr) = central(&[]).await;
    let book = mac(BOOK, "MacBook").await;
    link(&book, &mini, &addr).await;
    let project = shop(&book).await;
    let fix = new_session(&book, &project, "fix-cart").await;

    let labels = json!([{"name": "Release 0.3", "color": "blue"}, {"name": "Spike", "color": "sand"}]);
    let _: Value = book.call("session.update", json!({ "id": fix["id"], "labels": labels })).await;

    let listed = within_value(Duration::from_secs(5), "fix-cart labelled on studio-mini", || async {
        with_copies(&mini).await.into_iter().find(|s| s["id"] == fix["id"] && s.get("labels").is_some())
    })
    .await;
    assert_eq!(listed["labels"], labels);
}

/// X112: a session pinned to the top and nested under another on a member
/// shows so on the central host, which the phone lists.
#[tokio::test]
async fn a_members_pin_to_the_top_and_parent_show_on_the_central_host() {
    let (mini, addr) = central(&[]).await;
    let book = mac(BOOK, "MacBook").await;
    link(&book, &mini, &addr).await;
    let project = shop(&book).await;
    let spike = new_session(&book, &project, "cart-spike").await;
    let fix = new_session(&book, &project, "fix-cart").await;

    let _: Value = book
        .call("session.update", json!({ "id": fix["id"], "pinned_top": true, "parent": spike["id"] }))
        .await;

    let listed = within_value(
        Duration::from_secs(5),
        "fix-cart pinned and nested on studio-mini",
        || async {
            with_copies(&mini)
                .await
                .into_iter()
                .find(|s| s["id"] == fix["id"] && s["pinned_top"] == json!(true))
        },
    )
    .await;
    assert_eq!(listed["parent"], spike["id"]);
}

#[tokio::test]
async fn an_archived_session_leaves_the_central_hosts_list() {
    let (mini, addr) = central(&[]).await;
    let book = mac(BOOK, "MacBook").await;
    link(&book, &mini, &addr).await;
    let project = shop(&book).await;
    let made = new_session(&book, &project, "fix-cart").await;
    within(
        Duration::from_secs(5),
        "fix-cart on studio-mini",
        || async {
            with_copies(&mini)
                .await
                .iter()
                .any(|s| s["id"] == made["id"])
        },
    )
    .await;

    let _: Value = book
        .call("session.archive", json!({ "id": made["id"] }))
        .await;
    within(
        Duration::from_secs(5),
        "fix-cart gone from studio-mini",
        || async {
            with_copies(&mini)
                .await
                .iter()
                .all(|s| s["id"] != made["id"])
        },
    )
    .await;
}

#[tokio::test]
async fn a_session_whose_member_is_gone_is_listed_as_unreachable() {
    let (mini, addr) = central(&[]).await;
    let book = mac(BOOK, "MacBook").await;
    link(&book, &mini, &addr).await;
    let project = shop(&book).await;
    let made = new_session(&book, &project, "fix-cart").await;
    within(
        Duration::from_secs(5),
        "fix-cart on studio-mini",
        || async {
            with_copies(&mini)
                .await
                .iter()
                .any(|s| s["id"] == made["id"])
        },
    )
    .await;

    drop(book);
    within(Duration::from_secs(5), "MacBook unreachable", || async {
        with_copies(&mini)
            .await
            .iter()
            .any(|s| s["id"] == made["id"] && s["owner"]["reachable"] == json!(false))
    })
    .await;
}

/// Milliseconds since the epoch, as the daemon stamps them.
fn epoch_ms() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_millis() as u64
}

#[tokio::test]
async fn a_session_whose_member_is_gone_says_since_when() {
    let (mini, addr) = central(&[]).await;
    let book = mac(BOOK, "MacBook").await;
    link(&book, &mini, &addr).await;
    let project = shop(&book).await;
    let made = new_session(&book, &project, "fix-cart").await;
    let listed = within_value(
        Duration::from_secs(5),
        "fix-cart on studio-mini",
        || async {
            with_copies(&mini)
                .await
                .into_iter()
                .find(|s| s["id"] == made["id"])
        },
    )
    .await;
    // A reachable owner has no time it went away.
    assert!(listed["owner"].get("unreachable_since").is_none(), "{listed}");

    let before = epoch_ms();
    drop(book);
    let owner = within_value(Duration::from_secs(5), "MacBook unreachable", || async {
        with_copies(&mini)
            .await
            .into_iter()
            .find(|s| s["id"] == made["id"] && s["owner"]["reachable"] == json!(false))
            .map(|s| s["owner"].clone())
    })
    .await;
    // The phone waits 30 s from this before it offers Continue.
    let since = owner["unreachable_since"].as_u64().unwrap_or_else(|| panic!("{owner}"));
    assert!(since >= before && since <= epoch_ms(), "{since} not after {before}");
}

/// X127 (6b), X73: a member lists another member's session as reachable
/// while the central host reaches that member, from what the central host
/// pushes, and as unreachable since it went away once it stops.
#[tokio::test]
async fn a_member_lists_another_members_session_as_reachable_while_the_central_host_reaches_it() {
    let (mini, addr) = central(&[]).await;
    let book = mac(BOOK, "MacBook").await;
    let air = mac(AIR, "MacBook Air").await;
    link(&book, &mini, &addr).await;
    link(&air, &mini, &addr).await;
    let project = shop(&book).await;
    let made = new_session(&book, &project, "fix-cart").await;
    let owner_on_air = |reachable: bool| {
        let (air, made) = (&air, &made);
        within_value(Duration::from_secs(20), if reachable { "fix-cart reachable on the Air" } else { "fix-cart unreachable on the Air" }, move || async move {
            with_copies(air)
                .await
                .into_iter()
                .find(|s| s["id"] == made["id"] && s["owner"]["reachable"] == json!(reachable))
                .map(|s| s["owner"].clone())
        })
    };
    let owner = owner_on_air(true).await;
    assert!(owner.get("unreachable_since").is_none(), "{owner}");

    let before = epoch_ms();
    drop(book);
    let owner = owner_on_air(false).await;
    let since = owner["unreachable_since"].as_u64().unwrap_or_else(|| panic!("{owner}"));
    assert!(since >= before && since <= epoch_ms(), "{since} not after {before}");
}

#[tokio::test]
async fn a_member_that_stops_answering_pings_is_unreachable_since_its_last_answer() {
    let (mini, addr) = central(&[]).await;
    let book = mac(BOOK, "MacBook").await;
    link(&book, &mini, &addr).await;
    let project = shop(&book).await;
    let made = new_session(&book, &project, "fix-cart").await;
    within(Duration::from_secs(5), "fix-cart on studio-mini", || async {
        with_copies(&mini).await.iter().any(|s| s["id"] == made["id"])
    })
    .await;
    // Pings answered for a while: the link is up.
    tokio::time::sleep(Duration::from_millis(500)).await;

    // A closed lid: the process stops, its connection stays open, and
    // the central host drops it after three missed pings (200 ms here).
    let pid = nix::unistd::Pid::from_raw(book.child.id() as i32);
    nix::sys::signal::kill(pid, nix::sys::signal::Signal::SIGSTOP).unwrap();
    let stopped = epoch_ms();
    let owner = within_value(Duration::from_secs(5), "MacBook unreachable", || async {
        with_copies(&mini)
            .await
            .into_iter()
            .find(|s| s["id"] == made["id"] && s["owner"]["reachable"] == json!(false))
            .map(|s| s["owner"].clone())
    })
    .await;
    nix::sys::signal::kill(pid, nix::sys::signal::Signal::SIGCONT).unwrap();
    // Since its last answered ping, before the lid closed, not since it
    // was dropped three missed pings (600 ms or more) later: the phone's
    // 30 s count-down starts when the MacBook went away.
    let since = owner["unreachable_since"].as_u64().unwrap_or_else(|| panic!("{owner}"));
    assert!(since < stopped + 300, "unreachable since {since}, {} ms after it stopped", since.saturating_sub(stopped));
    assert!(since + 2_000 > stopped, "unreachable since {since}, {} ms before it stopped", stopped - since);
}

#[tokio::test]
async fn sessions_made_before_the_member_shared_its_account_reach_the_central_host() {
    let (mini, addr) = central(&[]).await;
    let book = mac(BOOK, "MacBook").await;
    let project = shop(&book).await;
    let made = new_session(&book, &project, "older").await;

    link(&book, &mini, &addr).await;
    within(Duration::from_secs(5), "older on studio-mini", || async {
        with_copies(&mini)
            .await
            .iter()
            .any(|s| s["id"] == made["id"])
    })
    .await;
}

// --- The copy of the worktree ------------------------------------------

/// The origin URL every clone of `shop` names, so the project's identity
/// is the same on every member. A `url.insteadOf` rule in each daemon's git
/// config leads it to a local bare repository.
const ORIGIN_URL: &str = "https://github.com/acme/shop.git";

/// A bare origin of `shop` with one commit, and a git config that leads
/// [`ORIGIN_URL`] to it.
struct Origin {
    dir: tempfile::TempDir,
}

impl Origin {
    fn new() -> Origin {
        let dir = tempfile::tempdir().unwrap();
        let bare = dir.path().join("shop.git");
        std::fs::create_dir_all(&bare).unwrap();
        git(&bare, &["init", "-q", "--bare", "-b", "main"]);
        let seed = dir.path().join("seed");
        std::fs::create_dir_all(seed.join("src")).unwrap();
        git(&seed, &["init", "-q", "-b", "main"]);
        std::fs::write(seed.join("src/cart.ts"), "a\n").unwrap();
        git(&seed, &["add", "-A"]);
        git(
            &seed,
            &[
                "-c",
                "user.name=t",
                "-c",
                "user.email=t@t",
                "commit",
                "-qm",
                "init",
            ],
        );
        git(&seed, &["push", "-q", bare.to_str().unwrap(), "main"]);
        std::fs::write(
            dir.path().join("gitconfig"),
            format!(
                "[url \"{}\"]\n\tinsteadOf = {ORIGIN_URL}\n[user]\n\tname = t\n\temail = t@t\n",
                bare.display()
            ),
        )
        .unwrap();
        Origin { dir }
    }

    fn config(&self) -> String {
        self.dir.path().join("gitconfig").display().to_string()
    }

    /// Clones `shop` into `d`'s home and adds it as a project; gives its id.
    async fn add_to(&self, d: &Daemon) -> String {
        let repo = d.home.path().join("src/shop");
        std::fs::create_dir_all(repo.parent().unwrap()).unwrap();
        let out = std::process::Command::new("git")
            .args(["clone", "-q", ORIGIN_URL, repo.to_str().unwrap()])
            .env("GIT_CONFIG_GLOBAL", self.config())
            .output()
            .unwrap();
        assert!(
            out.status.success(),
            "{}",
            String::from_utf8_lossy(&out.stderr)
        );
        let project: Value = d.call("project.add", json!({ "path": repo })).await;
        project["id"].as_str().unwrap().to_string()
    }
}

/// `repo.lookup` of GitHub's `acme/shop` makes the daemon run
/// `git ls-remote` on its https address and then its ssh address. Neither
/// may leave the machine. The error has one line per address; the texts
/// below are git's own words, so a new git may need them changed.
#[tokio::test]
async fn a_scratch_daemons_git_never_reaches_the_network() {
    // `gh` has its own network access, so it is kept off the PATH. The
    // developer's own git config is not read: it could rewrite the address.
    let (d, _) = central(&[("PATH", "/usr/bin:/bin"), ("GIT_CONFIG_GLOBAL", "/dev/null")]).await;
    let began = std::time::Instant::now();
    let refused = d
        .try_call(
            "repo.lookup",
            json!({ "repo": "acme/shop", "origin": "github.com/acme/shop" }),
        )
        .await
        .unwrap_err();
    let line = |address: &str| {
        refused
            .lines()
            .find(|l| l.contains(address))
            .unwrap_or_else(|| panic!("no line for {address}: {refused}"))
            .to_string()
    };
    // https asks the refusing proxy, and git names it.
    let https = line("https://github.com/acme/shop.git");
    assert!(https.contains("Failed to connect to 127.0.0.1 port 9"), "{refused}");
    // ssh runs `/usr/bin/false`, which says nothing, so git only says that
    // it could not read; a real ssh would say why (host, key, timeout).
    let ssh = line("git@github.com:acme/shop.git");
    assert!(ssh.ends_with("git@github.com:acme/shop.git: Could not read from remote repository."), "{refused}");
    assert!(began.elapsed() < Duration::from_secs(10), "{:?}", began.elapsed());
}

fn env_for(origin: &Origin) -> Vec<(String, String)> {
    vec![
        ("GIT_CONFIG_GLOBAL".to_string(), origin.config()),
        ("MOONLET_SYNC_LOCAL_ORIGINS".to_string(), "1".to_string()),
    ]
}

/// [`central`], with `origin`'s git config so it can clone `shop`, and a
/// [`mac`] linked to it. The Mac's own git config is left alone: with the
/// rule in it, git would name the origin by its local folder. Its fetches of
/// the https origin never reach GitHub all the same: every scratch daemon's
/// git asks a proxy that refuses at once (`common::spawn`).
async fn pair_of(origin: &Origin) -> (Daemon, String, Daemon) {
    let env = env_for(origin);
    let env: Vec<(&str, &str)> = env.iter().map(|(k, v)| (k.as_str(), v.as_str())).collect();
    let (mini, addr) = central(&env).await;
    let book = mac(BOOK, "MacBook").await;
    link(&book, &mini, &addr).await;
    (mini, addr, book)
}

/// Where the central host keeps its copy of `session`, once it has one.
async fn copy_of(mini: &Daemon, session: &Value) -> PathBuf {
    within_value(Duration::from_secs(30), "a copy on studio-mini", || async {
        with_copies(mini)
            .await
            .into_iter()
            .find(|s| s["id"] == session["id"])
            .and_then(|s| {
                s["path"]
                    .as_str()
                    .filter(|p| !p.is_empty())
                    .map(PathBuf::from)
            })
    })
    .await
}

fn path_of(session: &Value) -> PathBuf {
    PathBuf::from(session["path"].as_str().unwrap())
}

fn head(dir: &Path) -> String {
    let out = std::process::Command::new("git")
        .args(["rev-parse", "HEAD"])
        .current_dir(dir)
        .output()
        .unwrap();
    String::from_utf8_lossy(&out.stdout).trim().to_string()
}

async fn reads(path: &Path, text: &str) {
    within(
        Duration::from_secs(30),
        &format!("{} reading {text:?}", path.display()),
        || async { std::fs::read_to_string(path).is_ok_and(|t| t == text) },
    )
    .await;
}

#[tokio::test]
async fn an_edit_on_the_member_reaches_the_central_hosts_copy() {
    let origin = Origin::new();
    let (mini, _addr, book) = pair_of(&origin).await;
    origin.add_to(&mini).await;
    let project = origin.add_to(&book).await;
    let made = new_session(&book, &project, "fix-cart").await;
    let copy = copy_of(&mini, &made).await;
    assert_eq!(
        std::fs::read_to_string(copy.join("src/cart.ts")).unwrap(),
        "a\n"
    );

    std::fs::write(path_of(&made).join("src/cart.ts"), "b\n").unwrap();
    std::fs::write(path_of(&made).join("notes.md"), "new\n").unwrap();
    reads(&copy.join("src/cart.ts"), "b\n").await;
    reads(&copy.join("notes.md"), "new\n").await;
}

#[tokio::test]
async fn a_commit_on_the_member_moves_the_copys_branch_to_it() {
    let origin = Origin::new();
    let (mini, _addr, book) = pair_of(&origin).await;
    origin.add_to(&mini).await;
    let project = origin.add_to(&book).await;
    let made = new_session(&book, &project, "fix-cart").await;
    let copy = copy_of(&mini, &made).await;

    let path = path_of(&made);
    std::fs::write(path.join("src/cart.ts"), "c\n").unwrap();
    git(&path, &["add", "-A"]);
    git(
        &path,
        &[
            "-c",
            "user.name=t",
            "-c",
            "user.email=t@t",
            "commit",
            "-qm",
            "cart",
        ],
    );
    let commit = head(&path);
    within(
        Duration::from_secs(30),
        "the copy at the member's commit",
        || async { head(&copy) == commit },
    )
    .await;
}

#[tokio::test]
async fn a_central_host_without_the_project_clones_it_from_its_origin() {
    let origin = Origin::new();
    let (mini, _addr, book) = pair_of(&origin).await;
    let project = origin.add_to(&book).await;
    let made = new_session(&book, &project, "fix-cart").await;
    std::fs::write(path_of(&made).join("src/cart.ts"), "d\n").unwrap();

    let copy = copy_of(&mini, &made).await;
    reads(&copy.join("src/cart.ts"), "d\n").await;
    // The copy's folder says whose session it is (X60's `copies/<host>`).
    assert!(
        copy.starts_with(mini.home.path().join("copies/MacBook/shop")),
        "{}",
        copy.display()
    );
}

#[tokio::test]
async fn an_edit_made_in_the_copy_is_put_back_and_kept_in_leftovers() {
    let origin = Origin::new();
    let (mini, _addr, book) = pair_of(&origin).await;
    origin.add_to(&mini).await;
    let project = origin.add_to(&book).await;
    let made = new_session(&book, &project, "fix-cart").await;
    let copy = copy_of(&mini, &made).await;
    reads(&copy.join("src/cart.ts"), "a\n").await;

    std::fs::write(copy.join("src/cart.ts"), "by hand\n").unwrap();
    std::fs::write(path_of(&made).join("notes.md"), "next\n").unwrap();
    reads(&copy.join("notes.md"), "next\n").await;
    // git puts the files back one by one, in path order: src/cart.ts comes
    // a moment after notes.md.
    reads(&copy.join("src/cart.ts"), "a\n").await;
    let kept: Vec<PathBuf> = std::fs::read_dir(mini.home.path().join("sync-leftovers"))
        .unwrap()
        .map(|e| e.unwrap().path().join("src/cart.ts"))
        .filter(|p| p.exists())
        .collect();
    assert_eq!(kept.len(), 1, "{kept:?}");
    assert_eq!(std::fs::read_to_string(&kept[0]).unwrap(), "by hand\n");
}

#[tokio::test]
async fn an_archived_sessions_copy_is_removed() {
    let origin = Origin::new();
    let (mini, _addr, book) = pair_of(&origin).await;
    origin.add_to(&mini).await;
    let project = origin.add_to(&book).await;
    let made = new_session(&book, &project, "fix-cart").await;
    let copy = copy_of(&mini, &made).await;

    let _: Value = book
        .call("session.archive", json!({ "id": made["id"] }))
        .await;
    within(Duration::from_secs(30), "the copy removed", || async {
        !copy.exists()
    })
    .await;
}

/// A central host that starts with its account log `lost` while the
/// MacBook is away keeps the copy of the MacBook's session, and the session
/// goes on in it once the MacBook is back.
async fn a_lost_log_keeps_the_copy(lose: impl Fn(&Path)) {
    let origin = Origin::new();
    let (mut mini, _addr, mut book) = pair_of(&origin).await;
    origin.add_to(&mini).await;
    let project = origin.add_to(&book).await;
    let made = new_session(&book, &project, "fix-cart").await;
    let copy = copy_of(&mini, &made).await;
    reads(&copy.join("src/cart.ts"), "a\n").await;

    book.stop();
    mini.stop();
    lose(&mini.home.path().join("account.json"));
    mini.restart().await;
    // Whatever it does at start, it has done by now.
    tokio::time::sleep(Duration::from_secs(3)).await;
    assert_eq!(
        std::fs::read_to_string(copy.join("src/cart.ts")).ok().as_deref(),
        Some("a\n"),
        "the copy at {} is gone",
        copy.display()
    );

    book.restart().await;
    std::fs::write(path_of(&made).join("src/cart.ts"), "b\n").unwrap();
    reads(&copy.join("src/cart.ts"), "b\n").await;
}

/// The central host stopped while it made a copy: the copy's worktree is
/// there, but not yet recorded as the session's copy. Once it is back, the
/// next offer takes that worktree as the copy, rather than make a second
/// one on the same branch, which git refuses for good (X72).
#[tokio::test]
async fn a_copy_cut_off_while_it_was_made_follows_the_session_once_the_central_host_is_back() {
    let origin = Origin::new();
    let mut env = env_for(&origin);
    // Tests: the offer waits once its worktree is made.
    env.push(("MOONLET_TEST_OFFER_PAUSE_MS".into(), "5000".into()));
    let env: Vec<(&str, &str)> = env.iter().map(|(k, v)| (k.as_str(), v.as_str())).collect();
    let (mut mini, addr) = central(&env).await;
    let book = mac(BOOK, "MacBook").await;
    link(&book, &mini, &addr).await;
    origin.add_to(&mini).await;
    let project = origin.add_to(&book).await;
    let made = new_session(&book, &project, "fix-cart").await;
    let copy = mini.home.path().join("copies/MacBook/shop/fix-cart");
    reads(&copy.join("src/cart.ts"), "a\n").await;
    mini.stop();
    mini.restart().await;

    std::fs::write(path_of(&made).join("src/cart.ts"), "b\n").unwrap();
    reads(&copy.join("src/cart.ts"), "b\n").await;
    let listed = copy_of(&mini, &made).await;
    assert_eq!(listed.canonicalize().unwrap(), copy.canonicalize().unwrap());
}

/// [`a_copy_cut_off_while_it_was_made_follows_the_session_once_the_central_host_is_back`],
/// the session archived while the central host is down: its cut-off copy
/// goes as any archived session's does.
#[tokio::test]
async fn a_copy_cut_off_while_it_was_made_goes_once_its_session_is_archived() {
    let origin = Origin::new();
    let mut env = env_for(&origin);
    env.push(("MOONLET_TEST_OFFER_PAUSE_MS".into(), "5000".into()));
    let env: Vec<(&str, &str)> = env.iter().map(|(k, v)| (k.as_str(), v.as_str())).collect();
    let (mut mini, addr) = central(&env).await;
    let book = mac(BOOK, "MacBook").await;
    link(&book, &mini, &addr).await;
    origin.add_to(&mini).await;
    let project = origin.add_to(&book).await;
    let made = new_session(&book, &project, "fix-cart").await;
    let copy = mini.home.path().join("copies/MacBook/shop/fix-cart");
    reads(&copy.join("src/cart.ts"), "a\n").await;
    mini.stop();
    let _: Value = book
        .call("session.archive", json!({ "id": made["id"] }))
        .await;
    mini.restart().await;
    within(Duration::from_secs(30), "the copy removed", || async {
        !copy.exists()
    })
    .await;
}

#[tokio::test]
async fn a_central_host_started_without_its_account_log_keeps_its_copies() {
    a_lost_log_keeps_the_copy(|log| std::fs::remove_file(log).unwrap()).await;
}

#[tokio::test]
async fn a_central_host_started_with_an_empty_account_log_keeps_its_copies() {
    a_lost_log_keeps_the_copy(|log| std::fs::write(log, "").unwrap()).await;
}

#[tokio::test]
async fn a_central_host_started_with_a_truncated_account_log_keeps_its_copies() {
    a_lost_log_keeps_the_copy(|log| {
        let whole = std::fs::read(log).unwrap();
        std::fs::write(log, &whole[..whole.len() / 2]).unwrap();
    })
    .await;
}

#[tokio::test]
async fn a_session_archived_while_the_central_host_lost_its_log_has_its_copy_removed() {
    let origin = Origin::new();
    let (mut mini, _addr, book) = pair_of(&origin).await;
    origin.add_to(&mini).await;
    let project = origin.add_to(&book).await;
    let made = new_session(&book, &project, "fix-cart").await;
    let copy = copy_of(&mini, &made).await;

    mini.stop();
    let _: Value = book
        .call("session.archive", json!({ "id": made["id"] }))
        .await;
    std::fs::remove_file(mini.home.path().join("account.json")).unwrap();
    mini.restart().await;
    // The MacBook sends its changes again, the archive among them.
    within(Duration::from_secs(30), "the copy removed", || async {
        !copy.exists()
    })
    .await;
}

#[tokio::test]
async fn an_unreadable_copies_file_is_kept_aside() {
    let origin = Origin::new();
    let (mut mini, _addr, book) = pair_of(&origin).await;
    origin.add_to(&mini).await;
    let project = origin.add_to(&book).await;
    let made = new_session(&book, &project, "fix-cart").await;
    copy_of(&mini, &made).await;

    mini.stop();
    let file = mini.home.path().join("session-copies.json");
    let whole = std::fs::read(&file).unwrap();
    let cut = &whole[..whole.len() / 2];
    std::fs::write(&file, cut).unwrap();
    mini.restart().await;
    // Kept even once the MacBook's next update is saved.
    std::fs::write(path_of(&made).join("src/cart.ts"), "b\n").unwrap();
    let kept = within_value(Duration::from_secs(30), "session-copies.json kept aside", || async {
        std::fs::read_dir(mini.home.path())
            .unwrap()
            .map(|e| e.unwrap().path())
            .find(|p| {
                let name = p.file_name().unwrap().to_string_lossy().into_owned();
                name.starts_with("session-copies.json.") && name.ends_with(".bad")
            })
    })
    .await;
    within(Duration::from_secs(30), "session-copies.json saved again", || async {
        std::fs::read(&file).is_ok_and(|b| b != cut)
    })
    .await;
    assert_eq!(std::fs::read(&kept).unwrap(), cut);
}

#[tokio::test]
async fn a_copy_never_moves_a_branch_of_the_central_hosts_own() {
    let origin = Origin::new();
    let (mini, _addr, book) = pair_of(&origin).await;
    origin.add_to(&mini).await;
    let project = origin.add_to(&book).await;
    let made = new_session(&book, &project, "fix-cart").await;
    let branch = made["branch"].as_str().unwrap().to_string();
    // studio-mini has a branch of that name of its own, ahead of main.
    let own = mini.home.path().join("src/shop");
    git(&own, &["switch", "-q", "-c", &branch]);
    std::fs::write(own.join("mini.txt"), "mini\n").unwrap();
    git(&own, &["add", "-A"]);
    git(
        &own,
        &[
            "-c",
            "user.name=t",
            "-c",
            "user.email=t@t",
            "commit",
            "-qm",
            "mini's own",
        ],
    );
    git(&own, &["switch", "-q", "main"]);
    let mine = String::from_utf8(
        std::process::Command::new("git")
            .args(["rev-parse", &branch])
            .current_dir(&own)
            .output()
            .unwrap()
            .stdout,
    )
    .unwrap();

    let path = path_of(&made);
    std::fs::write(path.join("src/cart.ts"), "e\n").unwrap();
    git(&path, &["add", "-A"]);
    git(
        &path,
        &[
            "-c",
            "user.name=t",
            "-c",
            "user.email=t@t",
            "commit",
            "-qm",
            "cart",
        ],
    );
    let commit = head(&path);
    let copy = copy_of(&mini, &made).await;
    within(
        Duration::from_secs(30),
        "the copy at the member's commit",
        || async { head(&copy) == commit },
    )
    .await;
    let after = String::from_utf8(
        std::process::Command::new("git")
            .args(["rev-parse", &branch])
            .current_dir(&own)
            .output()
            .unwrap()
            .stdout,
    )
    .unwrap();
    assert_eq!(after, mine);
}

#[tokio::test]
async fn a_session_is_copied_while_the_central_host_has_a_commit_the_member_lacks() {
    let origin = Origin::new();
    let (mini, _addr, book) = pair_of(&origin).await;
    let project = origin.add_to(&book).await;
    let first = new_session(&book, &project, "fix-cart").await;
    let copy = copy_of(&mini, &first).await;
    // studio-mini's repository gets a branch with a commit MacBook never saw.
    let out = std::process::Command::new("git")
        .args([
            "-c",
            "user.name=t",
            "-c",
            "user.email=t@t",
            "commit-tree",
            "HEAD^{tree}",
            "-p",
            "HEAD",
            "-m",
            "mini's own",
        ])
        .current_dir(&copy)
        .output()
        .unwrap();
    let own = String::from_utf8(out.stdout).unwrap().trim().to_string();
    git(&copy, &["update-ref", "refs/heads/mini-only", &own]);

    let made = new_session(&book, &project, "fix-tax").await;
    std::fs::write(path_of(&made).join("src/cart.ts"), "f\n").unwrap();
    let copy = copy_of(&mini, &made).await;
    reads(&copy.join("src/cart.ts"), "f\n").await;
}

#[tokio::test]
async fn a_copy_switched_by_hand_to_another_branch_goes_back_without_moving_it() {
    let origin = Origin::new();
    let (mini, _addr, book) = pair_of(&origin).await;
    origin.add_to(&mini).await;
    let project = origin.add_to(&book).await;
    let made = new_session(&book, &project, "fix-cart").await;
    let copy = copy_of(&mini, &made).await;
    reads(&copy.join("src/cart.ts"), "a\n").await;
    git(&copy, &["switch", "-q", "-c", "by-hand"]);
    let before = head(&copy);

    let path = path_of(&made);
    std::fs::write(path.join("src/cart.ts"), "f\n").unwrap();
    git(&path, &["add", "-A"]);
    git(
        &path,
        &[
            "-c",
            "user.name=t",
            "-c",
            "user.email=t@t",
            "commit",
            "-qm",
            "cart",
        ],
    );
    let commit = head(&path);
    within(
        Duration::from_secs(30),
        "the copy at the member's commit",
        || async { head(&copy) == commit },
    )
    .await;
    let after = String::from_utf8(
        std::process::Command::new("git")
            .args(["rev-parse", "by-hand"])
            .current_dir(&copy)
            .output()
            .unwrap()
            .stdout,
    )
    .unwrap();
    assert_eq!(after.trim(), before);
}

// --- The chat, the transcript and checkpoints ---------------------------

/// A fake `claude` speaking stream-json: its conversation id is fixed, and
/// for each message it runs one tool, which writes `src/cart.ts`, and
/// answers. It keeps its transcript where Claude Code does, in
/// `$CLAUDE_CONFIG_DIR/projects/<folder>/<id>.jsonl`. A message with
/// `HOLD` starts a tool call that never ends; one with `PLAN` asks for its
/// plan to be approved, and one with `QUEUE` starts a tool call that never
/// ends: after either, messages wait in its queue, as Claude Code's do
/// until the running step ends, and are only noted (X73). One with `ASK`
/// asks permission to run a command; so does the note of a turn cut off,
/// when `$HOME/ask-again` is there, as Claude Code asks again for the step
/// it was cut off in. The answers to permissions go to
/// `$HOME/claude-control`.
///
/// An agent started while `$HOME/conversation` is there has the id in it.
/// One sent `STREAM` says a word each 0.1 s, 120 of them, then
/// "Stream done.". One sent `LONG` says 18 messages of 1 MB, one sent
/// `HALF` 10 and one sent `MOST` 16, then "Long done.".
const TOOL_CLAUDE: &str = r#"#!/bin/sh
ID=0d6e2a4c-1b3f-4a5e-9c7d-8e1f2a3b4c5d
[ -f "$HOME/conversation" ] && ID=$(cat "$HOME/conversation")
DIR="${CLAUDE_CONFIG_DIR:-$HOME/.claude}/projects/$(pwd -P | sed 's/[^A-Za-z0-9]/-/g')"
mkdir -p "$DIR/$ID/tool-results"
T="$DIR/$ID.jsonl"
echo "$@" >> "$HOME/claude-args"
WAIT=
turn() {
  echo '{"type":"user","message":{"role":"user","content":"Fix the cart"},"sessionId":"'$ID'"}' >> "$T"
  USE='{"type":"assistant","message":{"id":"m1","role":"assistant","content":[{"type":"tool_use","id":"toolu_01","name":"Bash","input":{"command":"printf b > src/cart.ts"}}]},"session_id":"'$ID'"}'
  echo "$USE"; echo "$USE" >> "$T"
  printf 'b\n' > src/cart.ts
  printf 'full output\n' > "$DIR/$ID/tool-results/toolu_01.txt"
  RESULT='{"type":"user","message":{"role":"user","content":[{"tool_use_id":"toolu_01","type":"tool_result","content":"done"}]},"session_id":"'$ID'"}'
  echo "$RESULT"; echo "$RESULT" >> "$T"
  SAID='{"type":"assistant","message":{"id":"m2","role":"assistant","content":[{"type":"text","text":"Fixed."}]},"session_id":"'$ID'"}'
  echo "$SAID"; echo "$SAID" >> "$T"
  echo '{"type":"result","subtype":"success","is_error":false,"total_cost_usd":0,"usage":{"input_tokens":1,"output_tokens":1}}'
}
long() {
  echo '{"type":"user","message":{"role":"user","content":"Go on and on"},"sessionId":"'$ID'"}' >> "$T"
  BIG=$(head -c 1000000 /dev/zero | tr '\0' x)
  N=1
  while [ $N -le $1 ]; do
    SAID='{"type":"assistant","message":{"id":"long'$N'","role":"assistant","content":[{"type":"text","text":"'$BIG'"}]},"session_id":"'$ID'"}'
    echo "$SAID"; echo "$SAID" >> "$T"
    N=$((N + 1))
  done
  SAID='{"type":"assistant","message":{"id":"long-end","role":"assistant","content":[{"type":"text","text":"Long done."}]},"session_id":"'$ID'"}'
  echo "$SAID"; echo "$SAID" >> "$T"
  echo '{"type":"result","subtype":"success","is_error":false,"total_cost_usd":0,"usage":{"input_tokens":1,"output_tokens":1}}'
}
stream() {
  N=1
  while [ $N -le 120 ]; do
    echo '{"type":"assistant","message":{"id":"s'$N'","role":"assistant","content":[{"type":"text","text":"Word '$N'."}]},"session_id":"'$ID'"}'
    sleep 0.1
    N=$((N + 1))
  done
  echo '{"type":"assistant","message":{"id":"s-end","role":"assistant","content":[{"type":"text","text":"Stream done."}]},"session_id":"'$ID'"}'
  echo '{"type":"result","subtype":"success","is_error":false,"total_cost_usd":0,"usage":{"input_tokens":1,"output_tokens":1}}'
}
while IFS= read -r line; do
  if [ -n "$WAIT" ]; then
    case "$line" in *'"type":"user"'*) printf '%s\n' "$line" >> "$HOME/claude-user"; continue ;; esac
  fi
  case "$line" in
    *'"type":"control_response"'*) printf '%s\n' "$line" >> "$HOME/claude-control" ;;
    *'"subtype":"initialize"'*) echo '{"type":"system","subtype":"init","session_id":"'$ID'","model":"fake"}' ;;
    *'"type":"user"'*ASK*|*'"type":"user"'*'was cut off'*)
      printf '%s\n' "$line" >> "$HOME/claude-user"
      case "$line" in *ASK*) N=p2 ;; *) N=p3; [ -f "$HOME/ask-again" ] || N= ;; esac
      if [ -n "$N" ]; then
        USE='{"type":"assistant","message":{"id":"m6","role":"assistant","content":[{"type":"tool_use","id":"toolu_06","name":"Bash","input":{"command":"printf c > src/cart.ts"}}]},"session_id":"'$ID'"}'
        echo "$USE"; echo "$USE" >> "$T"
        echo '{"type":"control_request","request_id":"'$N'","request":{"subtype":"can_use_tool","tool_name":"Bash","tool_use_id":"toolu_06","input":{"command":"printf c > src/cart.ts"}}}'
      else
        turn
      fi ;;
    *'"type":"user"'*PLAN*)
      printf '%s\n' "$line" >> "$HOME/claude-user"
      USE='{"type":"assistant","message":{"id":"m8","role":"assistant","content":[{"type":"tool_use","id":"toolu_08","name":"ExitPlanMode","input":{"plan":"Fix the cart"}}]},"session_id":"'$ID'"}'
      echo "$USE"; echo "$USE" >> "$T"
      echo '{"type":"control_request","request_id":"p1","request":{"subtype":"can_use_tool","tool_name":"ExitPlanMode","tool_use_id":"toolu_08","input":{"plan":"Fix the cart"}}}'
      WAIT=1 ;;
    *'"type":"user"'*QUEUE*)
      printf '%s\n' "$line" >> "$HOME/claude-user"
      USE='{"type":"assistant","message":{"id":"m7","role":"assistant","content":[{"type":"tool_use","id":"toolu_07","name":"Bash","input":{"command":"sleep 600"}}]},"session_id":"'$ID'"}'
      echo "$USE"; echo "$USE" >> "$T"
      WAIT=1 ;;
    *'"type":"user"'*HOLD*)
      printf '%s\n' "$line" >> "$HOME/claude-user"
      USE='{"type":"assistant","message":{"id":"m9","role":"assistant","content":[{"type":"tool_use","id":"toolu_09","name":"Bash","input":{"command":"sleep 600"}}]},"session_id":"'$ID'"}'
      echo "$USE"; echo "$USE" >> "$T" ;;
    *'"type":"user"'*LONG*)
      printf '%s\n' "$line" >> "$HOME/claude-user"
      long 18 ;;
    *'"type":"user"'*HALF*)
      printf '%s\n' "$line" >> "$HOME/claude-user"
      long 10 ;;
    *'"type":"user"'*MOST*)
      printf '%s\n' "$line" >> "$HOME/claude-user"
      long 16 ;;
    *'"type":"user"'*STREAM*) stream ;;
    *'"type":"user"'*)
      printf '%s\n' "$line" >> "$HOME/claude-user"
      turn ;;
  esac
done
"#;

/// The conversation id [`TOOL_CLAUDE`] gives.
const CONVERSATION: &str = "0d6e2a4c-1b3f-4a5e-9c7d-8e1f2a3b4c5d";

/// The environment of a daemon whose agents are [`TOOL_CLAUDE`]: its HOME
/// and shell are its own scratch ones, so its agents' Claude Code folder is
/// that HOME's `.claude`, never the user's.
fn agent_env(home: &Path, origin: Option<&Origin>) -> Vec<(String, String)> {
    use std::os::unix::fs::PermissionsExt;
    let bin = home.join("bin");
    std::fs::create_dir_all(&bin).unwrap();
    std::fs::write(bin.join("claude"), TOOL_CLAUDE).unwrap();
    std::fs::set_permissions(bin.join("claude"), std::fs::Permissions::from_mode(0o755)).unwrap();
    let first = format!("PATH=\"{}:$PATH\"; export PATH\n", bin.display());
    for rc in [
        ".profile",
        ".zshenv",
        ".zprofile",
        ".zshrc",
        ".bash_profile",
    ] {
        std::fs::write(home.join(rc), &first).unwrap();
    }
    let mut env = vec![
        ("HOME".to_string(), home.display().to_string()),
        ("SHELL".to_string(), "/bin/sh".to_string()),
        // `power.simulate` stands in for the Mac's sleep (X73).
        ("MOONLET_TEST_POWER".to_string(), "1".to_string()),
        // The central host stops in the middle of a give once this file
        // is there, as a crash would (X73).
        (
            "MOONLET_TEST_STOP_IN_GIVE".to_string(),
            home.join("stop-in-give").display().to_string(),
        ),
        // Continue here and Take over anyway after 1 s offline instead of
        // 30 (X73).
        (
            "MOONLET_TEST_UNREACHABLE_MS".to_string(),
            "1000".to_string(),
        ),
        (
            "PATH".to_string(),
            format!("{}:/usr/bin:/bin", bin.display()),
        ),
    ];
    if let Some(o) = origin {
        env.extend(env_for(o));
    }
    env
}

/// [`pair_of`], both daemons with [`TOOL_CLAUDE`] for an agent.
async fn pair_with_agents(origin: &Origin) -> (Daemon, Daemon) {
    pair_with_agents_as(origin, true).await
}

/// [`pair_with_agents`]; without `clone_rule`, studio-mini has no git rule
/// that leads the origin to a local folder, so its own project of `shop`
/// has the identity the MacBook's has, as on real Macs.
async fn pair_with_agents_as(origin: &Origin, clone_rule: bool) -> (Daemon, Daemon) {
    let (mini, addr, book) = agents_not_linked(origin, clone_rule).await;
    link(&book, &mini, &addr).await;
    (mini, book)
}

/// [`pair_with_agents_as`] without `clone_rule`, the MacBook's link going
/// through a [`Network`] the test can cut.
async fn pair_with_agents_through_a_network(origin: &Origin) -> (Daemon, Daemon, Network) {
    pair_with_agents_through_a_network_holding(origin, None).await
}

/// [`pair_with_agents_through_a_network`]; with `hold_ms`, the MacBook
/// holds a sleep for at most that long, as it would macOS's sleep for 25 s
/// (X73).
async fn pair_with_agents_through_a_network_holding(
    origin: &Origin,
    hold_ms: Option<&str>,
) -> (Daemon, Daemon, Network) {
    let (mini, addr, book) = agents_not_linked_holding(origin, false, hold_ms).await;
    let network = Network::to(&addr).await;
    link_through(&book, &mini, &addr, &network.addr).await;
    within(Duration::from_secs(30), "the MacBook linked", || async {
        let info: Value = book.call("link.get", json!({})).await;
        info["state"]["kind"] == json!("connected")
    })
    .await;
    (mini, book, network)
}

/// studio-mini, at the address it gives, and the MacBook, not linked yet,
/// both with [`TOOL_CLAUDE`] for an agent.
async fn agents_not_linked(origin: &Origin, clone_rule: bool) -> (Daemon, String, Daemon) {
    agents_not_linked_holding(origin, clone_rule, None).await
}

/// [`agents_not_linked`] without a clone rule, studio-mini with `extra` in
/// its environment.
async fn agents_not_linked_with(origin: &Origin, extra: &[(&str, &str)]) -> (Daemon, String, Daemon) {
    agents_not_linked_as(origin, false, None, extra, &[]).await
}

/// [`agents_not_linked`]; with `hold_ms`, the MacBook holds a sleep for
/// at most that long.
async fn agents_not_linked_holding(
    origin: &Origin,
    clone_rule: bool,
    hold_ms: Option<&str>,
) -> (Daemon, String, Daemon) {
    agents_not_linked_as(origin, clone_rule, hold_ms, &[], &[]).await
}

/// [`agents_not_linked_holding`], studio-mini with `extra` in its
/// environment and the MacBook with `book_extra` in its.
async fn agents_not_linked_as(
    origin: &Origin,
    clone_rule: bool,
    hold_ms: Option<&str>,
    extra: &[(&str, &str)],
    book_extra: &[(&str, &str)],
) -> (Daemon, String, Daemon) {
    let scratch = tempfile::tempdir().unwrap();
    let mini_home = scratch.path().join("mini");
    let book_home = scratch.path().join("book");
    std::fs::create_dir_all(&mini_home).unwrap();
    std::fs::create_dir_all(&book_home).unwrap();
    let mini_env = agent_env(&mini_home, clone_rule.then_some(origin));
    let mut book_env = agent_env(&book_home, None);
    if let Some(ms) = hold_ms {
        book_env.push(("MOONLET_TEST_HOLD_MS".to_string(), ms.to_string()));
    }
    let mut m: Vec<(&str, &str)> = mini_env
        .iter()
        .map(|(k, v)| (k.as_str(), v.as_str()))
        .collect();
    m.extend_from_slice(extra);
    let mut b: Vec<(&str, &str)> = book_env
        .iter()
        .map(|(k, v)| (k.as_str(), v.as_str()))
        .collect();
    b.extend_from_slice(book_extra);
    let (mut mini, addr) = central(&m).await;
    let mut book = mac_with(BOOK, "MacBook", &b).await;
    // The agents' folders, which both daemons use, go with the last of them.
    let scratch = std::sync::Arc::new(scratch);
    mini.also.push(scratch.clone());
    book.also.push(scratch);
    (mini, addr, book)
}

/// The network between the MacBook and studio-mini, which can go down as
/// it does while a Mac sleeps (X73): cut, it carries nothing either way
/// and passes no close on, so each end can go on taking the other for
/// there. Back up, a MacBook writing on a connection studio-mini closed
/// meanwhile has it closed, as studio-mini's reset would; or, back on
/// another network, the connections from before carry nothing ever again.
/// Back up on the same network, a connection that lost bytes while down
/// is closed: TCP delivers what it sent late or breaks, and never goes on
/// without it.
struct Network {
    addr: String,
    cut: std::sync::Arc<std::sync::atomic::AtomicBool>,
    /// Which network it is: a connection made on an earlier one is dead.
    which: std::sync::Arc<std::sync::atomic::AtomicU64>,
    /// Goes down once the MacBook has sent this, as a lid closing right
    /// after a request leaves would make it.
    after: std::sync::Arc<std::sync::Mutex<Option<Vec<u8>>>>,
    /// Drops the connection as the MacBook sends this, which never reaches
    /// studio-mini; the next connection carries everything again.
    lose: std::sync::Arc<std::sync::Mutex<Option<Vec<u8>>>>,
    /// What studio-mini sent that never reached the MacBook, the network
    /// down.
    dropped: std::sync::Arc<std::sync::Mutex<Vec<u8>>>,
    /// Goes down as studio-mini sends this, which never reaches the
    /// MacBook, as a lid closing just as a request leaves would make it.
    before: std::sync::Arc<std::sync::Mutex<Option<Vec<u8>>>>,
    /// How many bytes a second studio-mini's side carries to the MacBook;
    /// 0 for as fast as it can.
    slow: std::sync::Arc<std::sync::atomic::AtomicU64>,
    /// Until when studio-mini's side carries nothing to the MacBook; what
    /// it sends meanwhile arrives after.
    held: std::sync::Arc<std::sync::Mutex<Option<tokio::time::Instant>>>,
    /// How late studio-mini's answers to the MacBook's requests arrive, in
    /// ms, all else it sends carried on at once: 0 on time, `u64::MAX`
    /// never. Only on a network made by [`Network::framed_to`], which reads
    /// what it carries frame by frame.
    answers_late: std::sync::Arc<std::sync::atomic::AtomicU64>,
    /// How many connections the MacBook made through it.
    links: std::sync::Arc<std::sync::atomic::AtomicU64>,
    /// Loses what studio-mini sends with this in it, as a network down
    /// just as it passes and back at once.
    lose_once: std::sync::Arc<std::sync::Mutex<Option<Vec<u8>>>>,
    /// The MacBook's requests, on a network made by [`Network::framed_to`].
    asked: std::sync::Arc<Asked>,
    /// The rest of what it does to what it carries.
    wire: std::sync::Arc<Wire>,
}

/// More of what a [`Network`] does to what it carries.
#[derive(Default)]
struct Wire {
    /// How many bytes a second the MacBook's side carries to studio-mini;
    /// 0 for as fast as it can.
    slow_up: std::sync::atomic::AtomicU64,
    /// Down as a real network goes down: it carries nothing and takes
    /// nothing in either way, so what each end sends fills its sockets'
    /// buffers and stays there, and it passes no close on.
    silent: std::sync::atomic::AtomicBool,
    /// How many bytes it carried to the MacBook.
    to_mac: std::sync::atomic::AtomicU64,
    /// Drops studio-mini's pings, all else carried: a MacBook that takes
    /// what it is sent but never answers a ping. Not on a network made by
    /// [`Network::framed_to`].
    no_pings: std::sync::atomic::AtomicBool,
}

/// What the MacBook asks over a [`Network`].
#[derive(Default)]
struct Asked {
    /// Each request's method, in order.
    methods: std::sync::Mutex<Vec<String>>,
    /// The method whose requests never reach studio-mini.
    unanswered: std::sync::Mutex<Option<&'static str>>,
}

impl Network {
    /// A network that carries each connection made to it on to `addr`.
    async fn to(addr: &str) -> Network {
        Network::carrying(addr, false).await
    }

    /// [`Network::to`], reading what studio-mini sends frame by frame, so
    /// that [`Network::lose_answers`] can drop its answers alone.
    async fn framed_to(addr: &str) -> Network {
        Network::carrying(addr, true).await
    }

    async fn carrying(addr: &str, framed: bool) -> Network {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let network = Network {
            addr: listener.local_addr().unwrap().to_string(),
            cut: Default::default(),
            which: Default::default(),
            after: Default::default(),
            lose: Default::default(),
            dropped: Default::default(),
            before: Default::default(),
            slow: Default::default(),
            held: Default::default(),
            answers_late: Default::default(),
            links: Default::default(),
            lose_once: Default::default(),
            asked: Default::default(),
            wire: Default::default(),
        };
        let asked = network.asked.clone();
        let wire = network.wire.clone();
        let lose_once = network.lose_once.clone();
        let (answers_late, links) = (network.answers_late.clone(), network.links.clone());
        let (addr, cut, which, after, lose, dropped, before, slow, held) = (
            addr.to_string(),
            network.cut.clone(),
            network.which.clone(),
            network.after.clone(),
            network.lose.clone(),
            network.dropped.clone(),
            network.before.clone(),
            network.slow.clone(),
            network.held.clone(),
        );
        tokio::spawn(async move {
            while let Ok((member, _)) = listener.accept().await {
                links.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
                if let Ok(central) = tokio::net::TcpStream::connect(&addr).await {
                    let answers_late = framed.then(|| answers_late.clone());
                    tokio::spawn(carry(member, central, cut.clone(), which.clone(), after.clone(), lose.clone(), dropped.clone(), before.clone(), slow.clone(), held.clone(), answers_late, lose_once.clone(), asked.clone(), wire.clone()));
                }
            }
        });
        network
    }

    fn cut(&self, down: bool) {
        self.cut.store(down, std::sync::atomic::Ordering::SeqCst);
    }

    /// Goes down as soon as the MacBook has sent `what`, which still
    /// reaches studio-mini; its answer does not reach the MacBook.
    fn cut_after(&self, what: &str) {
        *self.after.lock().unwrap() = Some(what.as_bytes().to_vec());
    }

    /// Goes down as studio-mini sends `what`, which never reaches the
    /// MacBook.
    fn cut_before(&self, what: &str) {
        *self.before.lock().unwrap() = Some(what.as_bytes().to_vec());
    }

    /// Drops the connection the MacBook sends `what` on, before it reaches
    /// studio-mini, as a link that fails just then; the MacBook links again.
    fn lose(&self, what: &str) {
        *self.lose.lock().unwrap() = Some(what.as_bytes().to_vec());
    }

    /// Whether something studio-mini sent with `what` in it was dropped,
    /// the network down.
    fn dropped(&self, what: &str) -> bool {
        let dropped = self.dropped.lock().unwrap();
        dropped.windows(what.len()).any(|x| x == what.as_bytes())
    }

    /// Carries what studio-mini sends at `bytes_per_sec` from now on, a
    /// slow link that keeps delivering.
    fn slow_to_the_mac(&self, bytes_per_sec: u64) {
        self.slow.store(bytes_per_sec, std::sync::atomic::Ordering::SeqCst);
    }

    /// Carries what the MacBook sends at `bytes_per_sec` from now on, a slow
    /// link that keeps delivering.
    fn slow_to_studio_mini(&self, bytes_per_sec: u64) {
        self.wire.slow_up.store(bytes_per_sec, std::sync::atomic::Ordering::SeqCst);
    }

    /// Goes down as a real network does: nothing goes either way and each
    /// end's sockets keep what it sent, full, and no close is passed on.
    fn go_silent(&self) {
        self.wire.silent.store(true, std::sync::atomic::Ordering::SeqCst);
    }

    /// From now on, studio-mini's pings never reach the MacBook, all else
    /// does.
    fn lose_pings(&self) {
        self.wire.no_pings.store(true, std::sync::atomic::Ordering::SeqCst);
    }

    /// How many bytes it carried to the MacBook so far.
    fn carried_to_the_mac(&self) -> u64 {
        self.wire.to_mac.load(std::sync::atomic::Ordering::SeqCst)
    }

    /// Carries nothing from studio-mini to the MacBook for `long`, then
    /// all it sent meanwhile: a link silent that long, not down.
    fn hold_to_the_mac(&self, long: Duration) {
        *self.held.lock().unwrap() = Some(tokio::time::Instant::now() + long);
    }

    /// From now on, drops studio-mini's answers to the MacBook's requests
    /// and carries all else it sends, its pings too: a link that keeps
    /// talking but never answers.
    fn lose_answers(&self) {
        self.answers_late.store(u64::MAX, std::sync::atomic::Ordering::SeqCst);
    }

    /// From now on, carries studio-mini's answers to the MacBook's requests
    /// `long` after they were sent, and all else at once, its pings too.
    fn answer_late(&self, long: Duration) {
        self.answers_late.store(long.as_millis() as u64, std::sync::atomic::Ordering::SeqCst);
    }

    /// Loses the next thing studio-mini sends with `what` in it, as the
    /// network down just as it passes and back at once.
    fn lose_once(&self, what: &str) {
        *self.lose_once.lock().unwrap() = Some(what.as_bytes().to_vec());
    }

    /// From now on, the MacBook's requests for `method` never reach
    /// studio-mini and end as the link ends one with no answer, `timeout`,
    /// at once; with `None`, all are carried again.
    fn leave_unanswered(&self, method: Option<&'static str>) {
        *self.asked.unanswered.lock().unwrap() = method;
    }

    /// How often the MacBook asked for `method`.
    fn asked(&self, method: &str) -> usize {
        self.asked.methods.lock().unwrap().iter().filter(|m| *m == method).count()
    }

    /// How many connections the MacBook made through it so far.
    fn links(&self) -> u64 {
        self.links.load(std::sync::atomic::Ordering::SeqCst)
    }

    /// Back up, the same network.
    fn cut_back(&self) {
        self.cut(false);
    }

    /// Back up, as another network: the connections from before stay
    /// silent for good, closing nothing.
    fn back_as_another(&self) {
        self.which.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        self.cut(false);
    }
}

/// Finds studio-mini's pings in what it sends, a piece at a time: a long
/// frame goes on as it comes, a short one once it is whole.
#[derive(Default)]
struct Pings {
    /// The start of a short frame, not whole yet.
    held: Vec<u8>,
    /// How many bytes of a long frame are still to come.
    through: usize,
}

impl Pings {
    /// What of `bytes` goes on: all of it, less studio-mini's pings if
    /// `drop`.
    fn carry(&mut self, bytes: &[u8], drop: bool) -> Vec<u8> {
        const PING: &[u8] = br#""method":"worker.ping""#;
        let mut out = Vec::with_capacity(bytes.len());
        let mut rest = bytes;
        loop {
            if self.through > 0 && !rest.is_empty() {
                let n = self.through.min(rest.len());
                out.extend_from_slice(&rest[..n]);
                self.through -= n;
                rest = &rest[n..];
                continue;
            }
            // A frame's length, then the frame.
            let len = match self.held.get(..4) {
                Some(l) => 4 + u32::from_be_bytes(l.try_into().unwrap()) as usize,
                None => 4,
            };
            if len > 4096 && self.through == 0 {
                // Long: on it goes, as it comes.
                self.through = len - self.held.len();
                out.append(&mut self.held);
                continue;
            }
            if rest.is_empty() {
                return out;
            }
            let n = (len - self.held.len()).min(rest.len());
            self.held.extend_from_slice(&rest[..n]);
            rest = &rest[n..];
            if len > 4 && self.held.len() == len {
                let frame = std::mem::take(&mut self.held);
                if !(drop && frame.windows(PING.len()).any(|w| w == PING)) {
                    out.extend(frame);
                }
            }
        }
    }
}

/// Carries one connection of a [`Network`].
async fn carry(
    member: tokio::net::TcpStream,
    central: tokio::net::TcpStream,
    cut: std::sync::Arc<std::sync::atomic::AtomicBool>,
    which: std::sync::Arc<std::sync::atomic::AtomicU64>,
    after: std::sync::Arc<std::sync::Mutex<Option<Vec<u8>>>>,
    lose: std::sync::Arc<std::sync::Mutex<Option<Vec<u8>>>>,
    dropped: std::sync::Arc<std::sync::Mutex<Vec<u8>>>,
    before: std::sync::Arc<std::sync::Mutex<Option<Vec<u8>>>>,
    slow: std::sync::Arc<std::sync::atomic::AtomicU64>,
    held: std::sync::Arc<std::sync::Mutex<Option<tokio::time::Instant>>>,
    answers_late: Option<std::sync::Arc<std::sync::atomic::AtomicU64>>,
    lose_once: std::sync::Arc<std::sync::Mutex<Option<Vec<u8>>>>,
    asked: std::sync::Arc<Asked>,
    wire: std::sync::Arc<Wire>,
) {
    use std::sync::atomic::Ordering::SeqCst;
    let has = |bytes: &[u8], w: &[u8]| bytes.windows(w.len()).any(|x| x == w);
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    let on = which.load(SeqCst);
    let down = || cut.load(SeqCst) || which.load(SeqCst) != on;
    let (mut from_member, mut to_member) = member.into_split();
    let (mut from_central, mut to_central) = central.into_split();
    let (mut a, mut b) = (vec![0u8; 64 * 1024], vec![0u8; 64 * 1024]);
    let mut central_closed = false;
    // Framed: what studio-mini sends, read whole frames at a time.
    let mut frames = moonlet_proto::FrameDecoder::new();
    // The same for what the MacBook sends.
    let mut requests = moonlet_proto::FrameDecoder::new();
    // Answers held back, each with when it is due.
    let mut late: std::collections::VecDeque<(tokio::time::Instant, Vec<u8>)> = Default::default();
    // Whether bytes either way were lost, the network down.
    let mut lost = false;
    // What studio-mini sends, frame by frame, to drop its pings from.
    let mut pings = Pings::default();
    loop {
        // Back up on the same network, a connection that lost bytes closes.
        if lost && !down() {
            return;
        }
        let next_late = late.front().map(|(due, _)| *due);
        let silent = wire.silent.load(SeqCst);
        tokio::select! {
            // Wakes the check above while nothing else comes.
            () = tokio::time::sleep(Duration::from_millis(20)), if lost || silent => {}
            () = tokio::time::sleep_until(next_late.unwrap_or_else(tokio::time::Instant::now)), if next_late.is_some() => {
                while late.front().is_some_and(|(due, _)| *due <= tokio::time::Instant::now()) {
                    let (_, bytes) = late.pop_front().unwrap();
                    if down() {
                        lost = true;
                    } else if to_member.write_all(&bytes).await.is_err() {
                        return;
                    }
                }
            }
            n = from_member.read(&mut a), if !silent => {
                let n = n.unwrap_or(0);
                // What reaches a connection the central host closed while
                // the network was down gets the member's end closed.
                if n == 0 || (central_closed && !down()) {
                    return;
                }
                {
                    let mut lose = lose.lock().unwrap();
                    if lose.as_ref().is_some_and(|w| has(&a[..n], w)) {
                        *lose = None;
                        return;
                    }
                }
                let mut whole = Vec::new();
                if answers_late.is_some() {
                    requests.push(&a[..n]);
                    while let Ok(Some(frame)) = requests.next_frame() {
                        if let moonlet_proto::Frame::Json(moonlet_proto::Message::Request { id, method, .. }) = &frame {
                            asked.methods.lock().unwrap().push(method.clone());
                            if *asked.unanswered.lock().unwrap() == Some(method.as_str()) {
                                let error = Some(moonlet_proto::RpcError::new("timeout", format!("no answer to {method}")));
                                let none = moonlet_proto::Frame::Json(moonlet_proto::Message::Response { id: *id, result: None, error });
                                if to_member.write_all(&moonlet_proto::encode_frame(&none).unwrap()).await.is_err() {
                                    return;
                                }
                                continue;
                            }
                        }
                        whole.extend(moonlet_proto::encode_frame(&frame).unwrap());
                    }
                } else {
                    whole.extend_from_slice(&a[..n]);
                }
                if down() {
                    lost = true;
                } else {
                    // Slowed, a piece at a time with a pause after each.
                    let rate = wire.slow_up.load(SeqCst);
                    let piece = if rate == 0 { whole.len().max(1) } else { 8 * 1024 };
                    for part in whole.chunks(piece) {
                        if to_central.write_all(part).await.is_err() {
                            return;
                        }
                        if rate > 0 {
                            tokio::time::sleep(Duration::from_micros(part.len() as u64 * 1_000_000 / rate)).await;
                        }
                    }
                }
                let mut after = after.lock().unwrap();
                if after.as_ref().is_some_and(|w| has(&a[..n], w)) {
                    *after = None;
                    cut.store(true, SeqCst);
                }
            }
            n = from_central.read(&mut b), if !central_closed && !silent => match n {
                Ok(n) if n > 0 => {
                    let framed;
                    let b: &[u8] = match &answers_late {
                        None => {
                            framed = pings.carry(&b[..n], wire.no_pings.load(SeqCst));
                            &framed
                        }
                        Some(answers_late) => {
                            frames.push(&b[..n]);
                            let mut out = Vec::new();
                            while let Ok(Some(frame)) = frames.next_frame() {
                                let answer = matches!(&frame, moonlet_proto::Frame::Json(moonlet_proto::Message::Response { id, .. }) if *id != 0);
                                let bytes = moonlet_proto::encode_frame(&frame).unwrap();
                                match answers_late.load(SeqCst) {
                                    ms if answer && ms == u64::MAX => {}
                                    ms if answer && ms > 0 => late.push_back((tokio::time::Instant::now() + Duration::from_millis(ms), bytes)),
                                    _ => out.extend(bytes),
                                }
                            }
                            framed = out;
                            &framed
                        }
                    };
                    let n = b.len();
                    {
                        let mut once = lose_once.lock().unwrap();
                        if once.as_ref().is_some_and(|w| has(&b[..n], w)) {
                            *once = None;
                            dropped.lock().unwrap().extend_from_slice(&b[..n]);
                            lost = true;
                            continue;
                        }
                    }
                    {
                        let mut before = before.lock().unwrap();
                        if before.as_ref().is_some_and(|w| has(&b[..n], w)) {
                            *before = None;
                            cut.store(true, SeqCst);
                        }
                    }
                    if down() {
                        lost = true;
                        let mut dropped = dropped.lock().unwrap();
                        // The latest only: enough to find an answer in.
                        if dropped.len() > 1 << 20 {
                            dropped.clear();
                        }
                        dropped.extend_from_slice(&b[..n]);
                    } else {
                        let until = *held.lock().unwrap();
                        if let Some(until) = until {
                            tokio::time::sleep_until(until).await;
                        }
                        // Slowed, a piece at a time with a pause after each.
                        let rate = slow.load(SeqCst);
                        // Framed, a read can leave nothing to carry yet.
                        let piece = if rate == 0 { n.max(1) } else { 8 * 1024 };
                        for part in b[..n].chunks(piece) {
                            if to_member.write_all(part).await.is_err() {
                                return;
                            }
                            wire.to_mac.fetch_add(part.len() as u64, SeqCst);
                            if rate > 0 {
                                tokio::time::sleep(Duration::from_micros(part.len() as u64 * 1_000_000 / rate)).await;
                            }
                        }
                    }
                }
                _ => {
                    central_closed = true;
                    if !down() {
                        return;
                    }
                }
            },
        }
    }
}

/// A session of `shop` on `book` with a chat agent, after one message.
async fn session_with_a_turn(book: &Daemon, project: &str) -> Value {
    session_with_a_turn_named(book, project, "fix-cart").await
}

/// [`session_with_a_turn`], called `name`.
async fn session_with_a_turn_named(book: &Daemon, project: &str, name: &str) -> Value {
    let made: Value = book
        .call(
            "session.create",
            json!({ "project_id": project, "name": name, "agent": "claude" }),
        )
        .await;
    let agent = made["terminals"][0].clone();
    let _: Value = book
        .call("chat.send", json!({ "id": agent, "text": "Fix the cart" }))
        .await;
    within(Duration::from_secs(30), "the turn to end", || async {
        let st: Value = book.call("chat.state", json!({ "id": agent })).await;
        st["status"] == json!("done")
    })
    .await;
    made
}

fn claude_home(d: &Daemon) -> PathBuf {
    let env: std::collections::HashMap<_, _> = d.env.iter().cloned().collect();
    PathBuf::from(&env["HOME"]).join(".claude")
}

#[tokio::test]
async fn a_members_chat_reaches_the_central_hosts_copy() {
    let origin = Origin::new();
    let (mini, book) = pair_with_agents(&origin).await;
    origin.add_to(&mini).await;
    let project = origin.add_to(&book).await;
    let made = session_with_a_turn(&book, &project).await;

    let chat = within_value(
        Duration::from_secs(30),
        "the chat on studio-mini",
        || async {
            let info: Value = mini
                .try_call("session.copy", json!({ "session": made["id"] }))
                .await
                .ok()?;
            let chat = info["chats"][0]["state"].clone();
            (chat["status"] == json!("done")).then_some(chat)
        },
    )
    .await;
    let kinds: Vec<&str> = chat["items"]
        .as_array()
        .unwrap()
        .iter()
        .map(|i| i["kind"].as_str().unwrap())
        .collect();
    assert_eq!(kinds, ["user", "tool", "assistant"]);
    assert_eq!(chat["items"][0]["text"], json!("Fix the cart"));
    assert_eq!(chat["agent_session"], json!(CONVERSATION));
}

/// Waits until studio-mini's copy has the first chat of session `made` at
/// the end of its turn.
async fn turn_copied(mini: &Daemon, made: &Value) {
    within(Duration::from_secs(30), "the chat on studio-mini", || async {
        mini.try_call("session.copy", json!({ "session": made["id"] }))
            .await
            .is_ok_and(|i| i["chats"][0]["state"]["status"] == json!("done"))
    })
    .await;
}

/// Makes the first chat of session `made` longer than one frame (16 MiB):
/// a message with `LONG` makes [`TOOL_CLAUDE`] say 18 messages of 1 MB,
/// then "Long done.". Gives the agent's whole transcript.
async fn say_long(book: &Daemon, made: &Value) -> String {
    let _: Value = book
        .call("chat.send", json!({ "id": made["terminals"][0], "text": "LONG" }))
        .await;
    let transcript = project_folder(book, &path_of(made)).join(format!("{CONVERSATION}.jsonl"));
    // Not `chat.state`: its answer is as long as the chat. The agent's
    // transcript says when the turn ended.
    within(Duration::from_secs(60), "the long turn to end", || async {
        std::fs::read_to_string(&transcript).is_ok_and(|t| t.contains("Long done."))
    })
    .await;
    let whole = std::fs::read_to_string(&transcript).unwrap();
    assert!(whole.len() > 18_000_000, "{} bytes", whole.len());
    whole
}

/// The file of chat `agent` in `mini`'s copy of session `made`. Read in
/// place of `session.copy`, whose answer would be over one frame as well.
fn chat_file(mini: &Daemon, made: &Value, agent: &Value) -> PathBuf {
    mini.home
        .path()
        .join("session-copies")
        .join(made["id"].as_str().unwrap())
        .join("chats")
        .join(format!("{agent}.json"))
}

/// studio-mini, with `extra` in its environment, and the MacBook linked to
/// it through a [`Network`], for a chat longer than one frame. studio-mini
/// pings each 5 s, not each 200 ms as in the other tests: a debug build
/// that reads or writes 18 MB can answer later than that, and would lose
/// its link. Outside tests it is 10 s. In the background the MacBook sends
/// a long chat again only `again_ms` after the last time, outside tests
/// 30 s.
async fn pair_for_long_chats(origin: &Origin, extra: &[(&str, &str)], again_ms: &str) -> (Daemon, Daemon, Network) {
    let env = [&[("MOONLET_WORKER_PING_MS", "5000")], extra].concat();
    let book_env = [("MOONLET_TEST_LONG_CHAT_MS", again_ms)];
    let (mini, addr, book) = agents_not_linked_as(origin, false, None, &env, &book_env).await;
    let network = Network::to(&addr).await;
    link_through(&book, &mini, &addr, &network.addr).await;
    (mini, book, network)
}

/// studio-mini from before long chats (X72), which does not know
/// `session.chat_pack`.
const BEFORE_LONG_CHATS: &[(&str, &str)] = &[("MOONLET_TEST_BEFORE_CHAT_PACK", "1")];

#[tokio::test]
async fn a_chat_too_long_for_one_frame_still_reaches_the_central_hosts_copy() {
    let origin = Origin::new();
    let (mini, book, _network) = pair_for_long_chats(&origin, &[], "2000").await;
    origin.add_to(&mini).await;
    let project = origin.add_to(&book).await;
    let made = session_with_a_turn(&book, &project).await;
    // The copying works until the long turn.
    turn_copied(&mini, &made).await;
    let copy = copy_of(&mini, &made).await;

    let whole = say_long(&book, &made).await;
    let chat = chat_file(&mini, &made, &made["terminals"][0]);
    within(Duration::from_secs(90), "the last reply in studio-mini's copy of the chat", || async {
        std::fs::read_to_string(&chat).is_ok_and(|c| c.contains("Long done."))
    })
    .await;
    let ours = project_folder(&mini, &copy).join(format!("{CONVERSATION}.jsonl"));
    within(Duration::from_secs(90), "the whole transcript on studio-mini", || async {
        std::fs::read_to_string(&ours).is_ok_and(|t| t == whole)
    })
    .await;
}

/// A link from the MacBook slower than studio-mini's pings: the MacBook's
/// answer to each waits behind what it already handed its socket of the
/// long chat, longer than the 1 s studio-mini waits. The chat's bytes keep
/// coming all the while, so studio-mini keeps the MacBook linked and its
/// copy gets the whole chat over the one link.
#[tokio::test]
async fn a_chat_too_long_for_one_frame_reaches_the_central_host_over_a_link_slower_than_the_pings() {
    let origin = Origin::new();
    let (mini, book, network) = pair_for_long_chats(&origin, &[("MOONLET_WORKER_PING_MS", "1000")], "2000").await;
    origin.add_to(&mini).await;
    let project = origin.add_to(&book).await;
    let made = session_with_a_turn(&book, &project).await;
    turn_copied(&mini, &made).await;
    copy_of(&mini, &made).await;

    let links = network.links();
    network.slow_to_studio_mini(1_500_000);
    say_long(&book, &made).await;
    let chat = chat_file(&mini, &made, &made["terminals"][0]);
    within(Duration::from_secs(120), "the last reply in studio-mini's copy of the chat", || async {
        std::fs::read_to_string(&chat).is_ok_and(|c| c.contains("Long done."))
    })
    .await;
    assert_eq!(network.links(), links, "the MacBook linked again: studio-mini dropped it");
}

#[tokio::test]
async fn a_chat_too_long_for_a_central_host_from_before_holds_up_no_other_chat() {
    const SECOND: &str = "1f7e3b5d-2c4a-4b6f-8d9e-0a1b2c3d4e5f";
    let origin = Origin::new();
    let (mini, book, network) = pair_for_long_chats(&origin, BEFORE_LONG_CHATS, "2000").await;
    origin.add_to(&mini).await;
    let project = origin.add_to(&book).await;
    let made = session_with_a_turn(&book, &project).await;
    turn_copied(&mini, &made).await;
    let copy = copy_of(&mini, &made).await;
    // A second chat, after the long one, with a conversation of its own.
    std::fs::write(home_of(&book).join("conversation"), SECOND).unwrap();
    let second: Value = book
        .call(
            "terminal.create",
            json!({ "cwd": made["path"], "session_id": made["id"], "kind": "agent", "agent": "claude", "chat": true }),
        )
        .await;
    say_long(&book, &made).await;
    let _: Value = book
        .call("chat.send", json!({ "id": second["id"], "text": "Fix the cart" }))
        .await;

    within(Duration::from_secs(90), "the second chat and its checkpoint on studio-mini", || async {
        let Ok(info) = mini.try_call("session.copy", json!({ "session": made["id"] })).await else { return false };
        let chats = info["chats"].as_array().unwrap();
        let points = info["checkpoints"].as_array().unwrap();
        chats.iter().any(|c| c["terminal"] == second["id"] && c["state"]["status"] == json!("done"))
            && points.iter().any(|p| p["terminal"] == second["id"] && p["agent_session"] == json!(SECOND))
    })
    .await;
    let file = format!("{SECOND}.jsonl");
    let theirs = std::fs::read_to_string(project_folder(&book, &path_of(&made)).join(&file)).unwrap();
    assert_eq!(theirs.lines().count(), 4);
    reads(&project_folder(&mini, &copy).join(&file), &theirs).await;

    // The long one is as it last fit.
    let long = std::fs::read_to_string(chat_file(&mini, &made, &made["terminals"][0])).unwrap();
    assert!(long.contains("Fixed.") && !long.contains("Long done."));
    assert!(long.len() < 16 * 1024 * 1024, "{} bytes", long.len());

    // No pack of it goes to a host that would only keep it in memory: the
    // network would go down with the first of its bytes, and it is tried
    // at every round, each 5 s.
    network.cut_after(&"x".repeat(1000));
    tokio::time::sleep(Duration::from_secs(12)).await;
    std::fs::write(path_of(&made).join("src/cart.ts"), "c\n").unwrap();
    reads(&copy.join("src/cart.ts"), "c\n").await;
}

#[tokio::test]
async fn a_busy_session_whose_long_chat_cannot_be_sent_stays_on_the_mac_at_sleep() {
    let origin = Origin::new();
    let (mini, book, _network) = pair_for_long_chats(&origin, BEFORE_LONG_CHATS, "2000").await;
    origin.add_to(&mini).await;
    let project = origin.add_to(&book).await;
    let long = session_with_a_turn_named(&book, &project, "fix-search").await;
    turn_copied(&mini, &long).await;
    copy_of(&mini, &long).await;
    say_long(&book, &long).await;
    // At work, so it would go, were its chat sent.
    let _: Value = book
        .call("chat.send", json!({ "id": long["terminals"][0], "text": "HOLD on" }))
        .await;
    within(Duration::from_secs(30), "the turn running", || async {
        agent_log(&book, "claude-user").contains("HOLD on")
    })
    .await;
    let made = busy_session(&mini, &book, &project).await;

    let _: Value = book
        .call("power.simulate", json!({ "event": "sleep" }))
        .await;
    let theirs: Vec<Value> = mini.call("session.list", json!({})).await;
    assert!(theirs.iter().any(|s| s["id"] == made["id"]), "fix-cart stayed on the MacBook");
    assert!(
        theirs.iter().all(|s| s["id"] != long["id"]),
        "studio-mini continues fix-search from a copy short of its last changes"
    );
    let own: Vec<Value> = book.call("session.list", json!({})).await;
    assert!(own.iter().any(|s| s["id"] == long["id"]), "fix-search is no longer the MacBook's");
}

/// Whether the chat in `file` is at the end of a turn whose last reply is
/// `reply`.
fn ended_with(file: &Path, reply: &str) -> bool {
    let Some(chat) = std::fs::read(file).ok().and_then(|b| serde_json::from_slice::<Value>(&b).ok()) else { return false };
    let said = |i: &&Value| i["kind"] == json!("assistant");
    chat["status"] == json!("done") && chat["items"].as_array().unwrap().iter().rfind(said).is_some_and(|i| i["text"] == json!(reply))
}

#[tokio::test]
async fn a_long_chat_that_keeps_changing_is_sent_again_only_after_a_while_and_ends_up_whole() {
    let origin = Origin::new();
    let (mini, book, _network) = pair_for_long_chats(&origin, &[], "4000").await;
    origin.add_to(&mini).await;
    let project = origin.add_to(&book).await;
    let made = session_with_a_turn(&book, &project).await;
    turn_copied(&mini, &made).await;
    say_long(&book, &made).await;
    let chat = chat_file(&mini, &made, &made["terminals"][0]);
    within(Duration::from_secs(60), "the long chat on studio-mini", || async { ended_with(&chat, "Long done.") }).await;

    let _: Value = book
        .call("chat.send", json!({ "id": made["terminals"][0], "text": "STREAM" }))
        .await;
    // When each version of the chat was written on studio-mini: once for
    // each time it was sent.
    let written = || std::fs::metadata(&chat).unwrap().modified().unwrap();
    let mut sends = vec![written()];
    let start = std::time::Instant::now();
    loop {
        assert!(start.elapsed() < Duration::from_secs(90), "the last state never came: {sends:?}");
        tokio::time::sleep(Duration::from_millis(20)).await;
        let at = written();
        if sends.last() == Some(&at) {
            continue;
        }
        sends.push(at);
        if ended_with(&chat, "Stream done.") {
            break;
        }
    }
    let mut gaps: Vec<Duration> = sends.windows(2).map(|w| w[1].duration_since(w[0]).unwrap()).collect();
    // The end of the turn does not wait.
    gaps.pop();
    assert!(!gaps.is_empty(), "never sent while it changed: {sends:?}");
    assert!(gaps.iter().all(|g| *g >= Duration::from_secs(4)), "sent again too soon: {gaps:?}");
}

/// The MacBook's session with a long chat on studio-mini, which the
/// background does not send again for 10 minutes.
async fn long_chat_just_sent(origin: &Origin) -> (Daemon, Daemon, Network, Value) {
    let (mini, book, network) = pair_for_long_chats(origin, &[], "600000").await;
    origin.add_to(&mini).await;
    let project = origin.add_to(&book).await;
    let made = session_with_a_turn(&book, &project).await;
    turn_copied(&mini, &made).await;
    copy_of(&mini, &made).await;
    say_long(&book, &made).await;
    let chat = chat_file(&mini, &made, &made["terminals"][0]);
    within(Duration::from_secs(60), "the long chat on studio-mini", || async { ended_with(&chat, "Long done.") }).await;
    (mini, book, network, made)
}

#[tokio::test]
async fn a_long_chat_whose_turn_ended_goes_at_once_though_it_was_just_sent() {
    let origin = Origin::new();
    // Sent at the end of a turn, and not again for 10 minutes.
    let (mini, book, _network, made) = long_chat_just_sent(&origin).await;
    let copy = copy_of(&mini, &made).await;
    let file = format!("{CONVERSATION}.jsonl");
    let chat = chat_file(&mini, &made, &made["terminals"][0]);

    // A whole turn, shorter than the time between two sends.
    let _: Value = book
        .call("chat.send", json!({ "id": made["terminals"][0], "text": "Fix it again" }))
        .await;
    within(Duration::from_secs(60), "the next turn's last reply on studio-mini", || async { ended_with(&chat, "Fixed.") }).await;
    let theirs = std::fs::read_to_string(project_folder(&book, &path_of(&made)).join(&file)).unwrap();
    assert_eq!(theirs.matches("Fixed.").count(), 2);
    let ours = project_folder(&mini, &copy).join(&file);
    within(Duration::from_secs(30), "its transcript", || async { std::fs::read_to_string(&ours).is_ok_and(|t| t == theirs) }).await;
}

#[tokio::test]
async fn a_long_chat_sent_a_moment_ago_waits_alone_and_still_goes_at_once_at_sleep() {
    let origin = Origin::new();
    let (mini, book, _network, made) = long_chat_just_sent(&origin).await;
    let copy = copy_of(&mini, &made).await;
    let agent = &made["terminals"][0];
    let file = format!("{CONVERSATION}.jsonl");
    let theirs = project_folder(&book, &path_of(&made)).join(&file);
    let ours = project_folder(&mini, &copy).join(&file);
    let _: Value = book
        .call("chat.send", json!({ "id": agent, "text": "HOLD on" }))
        .await;
    within(Duration::from_secs(30), "the running turn's transcript", || async {
        std::fs::read_to_string(&theirs).is_ok_and(|t| t.contains("toolu_09"))
    })
    .await;

    // A second chat of the session goes meanwhile; the long one and its
    // transcript wait, over more than one round, each 5 s.
    std::fs::write(home_of(&book).join("conversation"), "1f7e3b5d-2c4a-4b6f-8d9e-0a1b2c3d4e5f").unwrap();
    let second: Value = book
        .call(
            "terminal.create",
            json!({ "cwd": made["path"], "session_id": made["id"], "kind": "agent", "agent": "claude", "chat": true }),
        )
        .await;
    let _: Value = book
        .call("chat.send", json!({ "id": second["id"], "text": "Fix the cart" }))
        .await;
    within(Duration::from_secs(30), "the second chat on studio-mini", || async {
        std::fs::read_to_string(chat_file(&mini, &made, &second["id"])).is_ok_and(|c| c.contains("Fixed."))
    })
    .await;
    tokio::time::sleep(Duration::from_secs(6)).await;
    let held = std::fs::read_to_string(chat_file(&mini, &made, agent)).unwrap();
    assert!(!held.contains("HOLD on"), "the long chat was sent again at once");
    assert!(!std::fs::read_to_string(&ours).unwrap().contains("toolu_09"), "its transcript went without it");

    // The lid closes: all of it goes now, and the session with it.
    let _: Value = book
        .call("power.simulate", json!({ "event": "sleep" }))
        .await;
    assert!(!session_on(&mini, &made).await.is_null(), "the session stayed on the MacBook");
    assert!(std::fs::read_to_string(&ours).unwrap().contains("toolu_09"), "short of its last changes");
}

#[tokio::test]
async fn a_long_chat_sent_a_moment_ago_still_goes_at_once_when_its_session_is_moved() {
    let origin = Origin::new();
    let (mini, book, _network, made) = long_chat_just_sent(&origin).await;
    let copy = copy_of(&mini, &made).await;
    let agent = &made["terminals"][0];
    let file = format!("{CONVERSATION}.jsonl");
    let theirs = project_folder(&book, &path_of(&made)).join(&file);
    let ours = project_folder(&mini, &copy).join(&file);
    let _: Value = book
        .call("chat.send", json!({ "id": agent, "text": "HOLD on" }))
        .await;
    within(Duration::from_secs(30), "the running turn's transcript", || async {
        std::fs::read_to_string(&theirs).is_ok_and(|t| t.contains("toolu_09"))
    })
    .await;
    tokio::time::sleep(Duration::from_secs(6)).await;
    let held = std::fs::read_to_string(chat_file(&mini, &made, agent)).unwrap();
    assert!(!held.contains("HOLD on"), "the long chat was sent again at once");

    let _: Value = book
        .call("session.move", json!({ "session": made["id"], "to": MINI, "now": true }))
        .await;
    assert!(!session_on(&mini, &made).await.is_null(), "the session stayed on the MacBook");
    assert!(std::fs::read_to_string(&ours).unwrap().contains("toolu_09"), "short of its last changes");
}

#[tokio::test]
async fn a_long_chat_the_central_host_could_not_keep_is_not_sent_again_at_once() {
    let origin = Origin::new();
    let (mini, book, _network) = pair_for_long_chats(&origin, &[], "600000").await;
    origin.add_to(&mini).await;
    let project = origin.add_to(&book).await;
    let made = session_with_a_turn(&book, &project).await;
    turn_copied(&mini, &made).await;
    let copy = copy_of(&mini, &made).await;
    // A folder in the way of the chat's file: studio-mini cannot write it.
    let chat = chat_file(&mini, &made, &made["terminals"][0]);
    std::fs::remove_file(&chat).unwrap();
    std::fs::create_dir_all(chat.join("in the way")).unwrap();
    say_long(&book, &made).await;
    // The end of the turn was tried: it is there under the name it is
    // written by first, and cannot take the chat's own.
    let first = chat.with_extension("tmp");
    within(Duration::from_secs(90), "the end of the turn tried", || async { ended_with(&first, "Long done.") }).await;
    tokio::time::sleep(Duration::from_secs(1)).await;
    std::fs::remove_dir_all(&chat).unwrap();

    // It could be kept now, and rounds go on, but it waits.
    std::fs::write(path_of(&made).join("src/cart.ts"), "c\n").unwrap();
    reads(&copy.join("src/cart.ts"), "c\n").await;
    tokio::time::sleep(Duration::from_secs(7)).await;
    assert!(!chat.exists(), "the end of the turn was sent again right after it failed");
    // A move sends it at once.
    let _: Value = book
        .call("session.move", json!({ "session": made["id"], "to": MINI, "now": true }))
        .await;
    assert!(!session_on(&mini, &made).await.is_null(), "the session stayed on the MacBook");
}

#[tokio::test]
async fn a_chat_in_a_pack_is_taken_only_from_the_sessions_owner_and_only_when_it_is_a_chat() {
    let origin = Origin::new();
    let (mini, mut book) = pair_with_agents(&origin).await;
    origin.add_to(&mini).await;
    let project = origin.add_to(&book).await;
    let made = session_with_a_turn(&book, &project).await;
    turn_copied(&mini, &made).await;
    let agent = &made["terminals"][0];
    let chat = chat_file(&mini, &made, agent);
    let params = |pack: Option<u32>| json!({ "session": made["id"], "terminal": agent, "pack": pack });
    let idle = br#"{"items":[],"status":"idle"}"#;
    // The MacBook's daemon goes, so only what this test sends arrives.
    book.stop();
    let had = std::fs::read_to_string(&chat).unwrap();

    let air = HandLink::to(&mini, AIR, "MacBook Air").await;
    let refused = air.ask("session.chat_pack", params(None)).await.unwrap_err();
    assert!(refused.starts_with("forbidden"), "{refused}");
    // One more than the packs that may wait on a link (16), which would
    // end it: a refused one is not kept.
    for transfer in 1..=17 {
        air.send_pack(transfer, idle);
        let refused = air.ask("session.chat_pack", params(Some(transfer))).await.unwrap_err();
        assert!(refused.starts_with("forbidden"), "{refused}");
    }
    assert_eq!(std::fs::read_to_string(&chat).unwrap(), had);

    let own = HandLink::of(&mini, &book, BOOK, "MacBook").await;
    assert_eq!(own.ask("session.chat_pack", params(None)).await, Ok(json!(true)));
    own.send_pack(1, b"not a chat");
    for (transfer, what) in [(1, "bytes that are no chat"), (2, "a pack that never came")] {
        let refused = own.ask("session.chat_pack", params(Some(transfer))).await.unwrap_err();
        assert!(refused.starts_with("invalid_params"), "{what}: {refused}");
    }
    assert_eq!(std::fs::read_to_string(&chat).unwrap(), had);

    own.send_pack(3, idle);
    assert_eq!(own.ask("session.chat_pack", params(Some(3))).await, Ok(json!(true)));
    let now: Value = serde_json::from_str(&std::fs::read_to_string(&chat).unwrap()).unwrap();
    assert_eq!((&now["status"], &now["items"]), (&json!("idle"), &json!([])));
}

#[tokio::test]
async fn the_agents_transcript_reaches_the_central_host_where_claude_code_reads_it() {
    let origin = Origin::new();
    let (mini, book) = pair_with_agents(&origin).await;
    origin.add_to(&mini).await;
    let project = origin.add_to(&book).await;
    let made = session_with_a_turn(&book, &project).await;
    let copy = copy_of(&mini, &made).await;

    // Where Claude Code would look on studio-mini for the copy's folder.
    let folder = |home: PathBuf, path: &Path| {
        home.join("projects").join(
            path.canonicalize()
                .unwrap()
                .display()
                .to_string()
                .replace(|c: char| !c.is_ascii_alphanumeric(), "-"),
        )
    };
    let theirs = folder(claude_home(&book), &path_of(&made));
    let ours = folder(claude_home(&mini), &copy);
    let original = std::fs::read_to_string(theirs.join(format!("{CONVERSATION}.jsonl"))).unwrap();
    assert_eq!(original.lines().count(), 4);
    reads(&ours.join(format!("{CONVERSATION}.jsonl")), &original).await;
    reads(
        &ours.join(format!("{CONVERSATION}/tool-results/toolu_01.txt")),
        "full output\n",
    )
    .await;
    use std::os::unix::fs::PermissionsExt;
    let mode = std::fs::metadata(ours.join(format!("{CONVERSATION}.jsonl")))
        .unwrap()
        .permissions()
        .mode();
    assert_eq!(mode & 0o777, 0o600);
}

#[tokio::test]
async fn a_checkpoint_after_the_turn_names_its_files_and_its_whole_transcript() {
    let origin = Origin::new();
    let (mini, book) = pair_with_agents(&origin).await;
    origin.add_to(&mini).await;
    let project = origin.add_to(&book).await;
    let made = session_with_a_turn(&book, &project).await;
    let path = path_of(&made);
    let transcript = std::fs::read(
        claude_home(&book)
            .join("projects")
            .join(
                path.canonicalize()
                    .unwrap()
                    .display()
                    .to_string()
                    .replace(|c: char| !c.is_ascii_alphanumeric(), "-"),
            )
            .join(format!("{CONVERSATION}.jsonl")),
    )
    .unwrap();

    let point = within_value(
        Duration::from_secs(30),
        "a checkpoint at the end of the turn",
        || async {
            let info = mini
                .try_call("session.copy", json!({ "session": made["id"] }))
                .await
                .ok()?;
            let p: Value = info["checkpoint"].clone();
            (p["len"] == json!(transcript.len())).then_some((info, p))
        },
    )
    .await;
    let (info, p) = point;
    assert_eq!(p["agent_session"], json!(CONVERSATION));
    assert_eq!(p["head"], json!(head(&path)));
    assert_eq!(p["tree"], info["tree"]);
    let copy = PathBuf::from(info["path"].as_str().unwrap());
    assert_eq!(
        std::fs::read_to_string(copy.join("src/cart.ts")).unwrap(),
        "b\n"
    );
}

// --- Requests through the central host ----------------------------------

async fn forward(
    mini: &Daemon,
    session: &Value,
    method: &str,
    params: Value,
) -> Result<Value, String> {
    mini.try_call(
        "session.forward",
        json!({ "session": session["id"], "method": method, "params": params }),
    )
    .await
}

#[tokio::test]
async fn a_message_through_the_central_host_reaches_the_owners_agent() {
    let origin = Origin::new();
    let (mini, book) = pair_with_agents(&origin).await;
    origin.add_to(&mini).await;
    let project = origin.add_to(&book).await;
    let made = session_with_a_turn(&book, &project).await;
    let agent = made["terminals"][0].clone();

    forward(
        &mini,
        &made,
        "chat.send",
        json!({ "id": agent, "text": "Again" }),
    )
    .await
    .unwrap();
    within(
        Duration::from_secs(30),
        "the second message on the MacBook",
        || async {
            let st: Value = book.call("chat.state", json!({ "id": agent })).await;
            st["items"]
                .as_array()
                .unwrap()
                .iter()
                .any(|i| i["kind"] == "user" && i["text"] == "Again")
        },
    )
    .await;
}

#[tokio::test]
async fn git_status_through_the_central_host_comes_from_the_owner() {
    let origin = Origin::new();
    let (mini, book) = pair_with_agents(&origin).await;
    origin.add_to(&mini).await;
    let project = origin.add_to(&book).await;
    let made = new_session(&book, &project, "fix-cart").await;
    copy_of(&mini, &made).await;

    // Whatever path the client names, the owner's worktree answers: its
    // branch is the session's, where the copy's is a branch of its own.
    let status = forward(&mini, &made, "git.status", json!({ "path": "/" }))
        .await
        .unwrap();
    assert_eq!(status["branch"], made["branch"]);
}

#[tokio::test]
async fn a_chat_that_is_not_the_sessions_cannot_be_reached_through_it() {
    let origin = Origin::new();
    let (mini, book) = pair_with_agents(&origin).await;
    origin.add_to(&mini).await;
    let project = origin.add_to(&book).await;
    let made = new_session(&book, &project, "fix-cart").await;
    let other = session_with_a_turn(&book, &project).await;
    copy_of(&mini, &made).await;

    let refused = forward(
        &mini,
        &made,
        "chat.send",
        json!({ "id": other["terminals"][0], "text": "x" }),
    )
    .await
    .unwrap_err();
    assert!(refused.starts_with("forbidden"), "{refused}");
    let refused = forward(&mini, &made, "terminal.create", json!({}))
        .await
        .unwrap_err();
    assert!(refused.starts_with("forbidden"), "{refused}");
}

#[tokio::test]
async fn with_the_owner_away_reads_come_from_the_copy_and_the_rest_waits_for_it() {
    let origin = Origin::new();
    let (mini, book) = pair_with_agents(&origin).await;
    origin.add_to(&mini).await;
    let project = origin.add_to(&book).await;
    let made = session_with_a_turn(&book, &project).await;
    let agent = made["terminals"][0].clone();
    within(
        Duration::from_secs(30),
        "the chat on studio-mini",
        || async {
            mini.try_call("session.copy", json!({ "session": made["id"] }))
                .await
                .is_ok_and(|i| i["chats"][0]["state"]["status"] == json!("done"))
        },
    )
    .await;
    copy_of(&mini, &made).await;

    drop(book);
    within(Duration::from_secs(5), "MacBook unreachable", || async {
        with_copies(&mini)
            .await
            .iter()
            .any(|s| s["id"] == made["id"] && s["owner"]["reachable"] == json!(false))
    })
    .await;
    let state = forward(&mini, &made, "chat.state", json!({ "id": agent }))
        .await
        .unwrap();
    assert_eq!(state["items"][0]["text"], json!("Fix the cart"));
    let status = forward(&mini, &made, "git.status", json!({}))
        .await
        .unwrap();
    assert_eq!(
        status["branch"],
        json!(format!("moonlet-copy/{}", made["id"].as_str().unwrap()))
    );
    // A message or an answer continues the session (below); anything
    // else waits for the member.
    let waits = forward(&mini, &made, "chat.interrupt", json!({ "id": agent }))
        .await
        .unwrap_err();
    assert!(waits.starts_with("owner_offline"), "{waits}");
    assert!(waits.contains("MacBook"), "{waits}");
}

/// X81: the copy's chat is answered as the owner's is, with the newest
/// messages that fit one frame.
#[tokio::test]
async fn with_the_owner_away_a_copys_chat_too_long_for_one_frame_opens_with_its_newest_messages() {
    let origin = Origin::new();
    let (mini, book) = pair_with_agents(&origin).await;
    origin.add_to(&mini).await;
    let project = origin.add_to(&book).await;
    let made = session_with_a_turn(&book, &project).await;
    let agent = made["terminals"][0].clone();
    within(Duration::from_secs(30), "the chat on studio-mini", || async {
        mini.try_call("session.copy", json!({ "session": made["id"] }))
            .await
            .is_ok_and(|i| i["chats"][0]["state"]["status"] == json!("done"))
    })
    .await;
    copy_of(&mini, &made).await;
    drop(book);
    within(Duration::from_secs(5), "MacBook unreachable", || async {
        with_copies(&mini)
            .await
            .iter()
            .any(|s| s["id"] == made["id"] && s["owner"]["reachable"] == json!(false))
    })
    .await;

    // The copy as a chat of 18 messages of 1 MB leaves it.
    let file = mini
        .home
        .path()
        .join("session-copies")
        .join(made["id"].as_str().unwrap())
        .join("chats")
        .join(format!("{agent}.json"));
    let big = "x".repeat(1_000_000);
    let items: Vec<Value> = (1..=18).map(|n| json!({ "id": format!("m{n}"), "kind": "assistant", "text": big, "ts": n })).collect();
    std::fs::write(&file, json!({ "items": items, "status": "done" }).to_string()).unwrap();

    let state = forward(&mini, &made, "chat.state", json!({ "id": agent })).await.unwrap();
    assert_eq!(state["left_out"], json!(2));
    assert_eq!(state["items"].as_array().unwrap().len(), 16);
    assert_eq!(state["items"][0]["id"], json!("m3"));
    assert_eq!(state["items"][15]["id"], json!("m18"));
}

#[tokio::test]
async fn the_owners_chat_events_reach_the_central_hosts_clients() {
    let origin = Origin::new();
    let (mini, book) = pair_with_agents(&origin).await;
    origin.add_to(&mini).await;
    let project = origin.add_to(&book).await;
    let made = session_with_a_turn(&book, &project).await;
    let agent = made["terminals"][0].clone();
    copy_of(&mini, &made).await;
    let mut listener = mini.app().await;

    forward(
        &mini,
        &made,
        "chat.send",
        json!({ "id": agent, "text": "Again" }),
    )
    .await
    .unwrap();
    let event = tokio::time::timeout(Duration::from_secs(30), async {
        loop {
            match listener.next_frame().await.unwrap() {
                Some(moonlet_proto::Frame::Json(moonlet_proto::Message::Event { name, data }))
                    if name == "session.event" && data["event"]["name"] == json!("chat.item") =>
                {
                    return data;
                }
                Some(_) => {}
                None => panic!("the connection ended"),
            }
        }
    })
    .await
    .expect("no session.event");
    assert_eq!(event["session"], made["id"]);
    assert_eq!(event["event"]["data"]["id"], agent);
}

/// Audit 2026-11-15: a local process on the central host that proves
/// nothing reaches no member's session, whatever client name it gives: not
/// through `session.forward`, `session.attach` or `session.continue_here`,
/// and it hears none of the session's events.
#[tokio::test]
async fn a_local_process_that_proves_nothing_reaches_no_members_session() {
    let origin = Origin::new();
    let (mini, book) = pair_with_agents(&origin).await;
    origin.add_to(&mini).await;
    let project = origin.add_to(&book).await;
    let made = session_with_a_turn(&book, &project).await;
    let agent = made["terminals"][0].clone();
    copy_of(&mini, &made).await;
    let mut other = moonlet_core::client::Client::connect(&mini.socket, "moonlet-helper")
        .await
        .unwrap();
    let mut listener = mini.app().await;
    for (method, params) in [
        (
            "session.forward",
            json!({ "session": made["id"], "method": "chat.send", "params": { "id": agent, "text": "Not from the app" } }),
        ),
        ("session.attach", json!({ "session": made["id"], "terminal": agent })),
        ("session.continue_here", json!({ "session": made["id"] })),
    ] {
        let e = other.request::<_, Value>(method, params).await.unwrap_err();
        assert_eq!(e.to_string(), "forbidden: only the moonlet app does that", "{method}");
    }

    forward(&mini, &made, "chat.send", json!({ "id": agent, "text": "Again" }))
        .await
        .unwrap();
    tokio::time::timeout(Duration::from_secs(30), async {
        loop {
            match listener.next_frame().await.unwrap() {
                Some(moonlet_proto::Frame::Json(moonlet_proto::Message::Event { name, data }))
                    if name == "session.event" && data["event"]["name"] == json!("chat.item") =>
                {
                    return;
                }
                Some(_) => {}
                None => panic!("the connection ended"),
            }
        }
    })
    .await
    .expect("the app heard no session.event");
    let mut heard: Vec<moonlet_proto::Frame> = std::mem::take(&mut other.backlog);
    while let Ok(Ok(Some(f))) = tokio::time::timeout(Duration::from_secs(1), other.next_frame()).await {
        heard.push(f);
    }
    assert!(
        !heard.iter().any(|f| matches!(f, moonlet_proto::Frame::Json(moonlet_proto::Message::Event { .. }))),
        "it heard {heard:?}"
    );
}

// --- Terminals through the central host ----------------------------------

/// A shell in `session`'s worktree on `d`; gives its terminal id.
async fn shell(d: &Daemon, session: &Value) -> Value {
    let info: Value = d
        .call(
            "terminal.create",
            json!({ "cwd": session["path"], "command": ["/bin/sh"], "session_id": session["id"] }),
        )
        .await;
    info["id"].clone()
}

#[tokio::test]
async fn a_terminal_of_the_owners_session_is_followed_and_typed_into_through_the_central_host() {
    use moonlet_proto::{Frame, Message};
    let origin = Origin::new();
    let (mini, book) = pair_with_agents(&origin).await;
    origin.add_to(&mini).await;
    let project = origin.add_to(&book).await;
    let made = new_session(&book, &project, "fix-cart").await;
    let term = shell(&book, &made).await;
    within(
        Duration::from_secs(10),
        "the shell on studio-mini's list",
        || async {
            mini.try_call("session.list", json!({ "copies": true }))
                .await
                .is_ok()
                && with_copies(&mini)
                    .await
                    .iter()
                    .any(|s| s["id"] == made["id"])
        },
    )
    .await;

    let mut phone = mini.app().await;
    let attached: Value = phone
        .request(
            "session.attach",
            json!({ "session": made["id"], "terminal": term }),
        )
        .await
        .unwrap();
    let relay = attached["info"]["id"].as_u64().unwrap();
    // Not one of studio-mini's own terminals, nor the MacBook's id.
    assert!(relay >= 0x4000_0000, "{relay}");
    assert!(attached["snapshot"].is_string());

    phone
        .send(&Frame::Input {
            terminal: relay as u32,
            data: b"echo relayed-$((40+2))\n".to_vec(),
        })
        .await
        .unwrap();
    let seen = tokio::time::timeout(Duration::from_secs(30), async {
        let mut out = String::new();
        loop {
            match phone.next_frame().await.unwrap() {
                Some(Frame::Output { terminal, data }) if u64::from(terminal) == relay => {
                    out.push_str(&String::from_utf8_lossy(&data));
                    if out.contains("relayed-42") {
                        return out;
                    }
                }
                Some(Frame::Json(Message::Event { .. })) | Some(_) => {}
                None => panic!("the connection ended"),
            }
        }
    })
    .await
    .expect("no relayed output");
    assert!(seen.contains("relayed-42"));
}

#[tokio::test]
async fn a_terminal_that_is_not_the_sessions_is_not_followed_through_it() {
    let origin = Origin::new();
    let (mini, book) = pair_with_agents(&origin).await;
    origin.add_to(&mini).await;
    let project = origin.add_to(&book).await;
    let made = new_session(&book, &project, "fix-cart").await;
    let other = new_session(&book, &project, "other").await;
    let theirs = shell(&book, &other).await;
    within(
        Duration::from_secs(10),
        "fix-cart on studio-mini",
        || async {
            with_copies(&mini)
                .await
                .iter()
                .any(|s| s["id"] == made["id"])
        },
    )
    .await;

    let refused = mini
        .try_call(
            "session.attach",
            json!({ "session": made["id"], "terminal": theirs }),
        )
        .await
        .unwrap_err();
    assert!(refused.starts_with("forbidden"), "{refused}");
}

#[tokio::test]
async fn a_client_cannot_pick_a_relay_through_a_forwarded_request() {
    let origin = Origin::new();
    let (mini, book) = pair_with_agents(&origin).await;
    origin.add_to(&mini).await;
    let project = origin.add_to(&book).await;
    let made = new_session(&book, &project, "fix-cart").await;
    let term = shell(&book, &made).await;
    within(
        Duration::from_secs(10),
        "fix-cart on studio-mini",
        || async {
            with_copies(&mini)
                .await
                .iter()
                .any(|s| s["id"] == made["id"])
        },
    )
    .await;

    for (method, params) in [
        (
            "terminal.attach",
            json!({ "id": term, "relay": 0x4000_0001u32 }),
        ),
        ("terminal.detach", json!({ "relay": 0x4000_0001u32 })),
    ] {
        let refused = forward(&mini, &made, method, params).await.unwrap_err();
        assert!(refused.starts_with("forbidden"), "{method}: {refused}");
    }
}

/// Sends request `id` on a raw tailnet connection and gives its reply,
/// passing over events meanwhile.
async fn ask_on(s: &mut tokio::net::TcpStream, id: u64, method: &str, params: Value) -> moonlet_proto::Message {
    use moonlet_proto::{Frame, Message, read_frame, write_frame};
    write_frame(s, &Frame::Json(Message::Request { id, method: method.into(), params })).await.unwrap();
    let reply = async {
        loop {
            match read_frame(s).await {
                Ok(Some(Frame::Json(m @ Message::Response { id: rid, .. }))) if rid == id => return m,
                Ok(Some(_)) => {}
                other => panic!("the connection ended: {other:?}"),
            }
        }
    };
    tokio::time::timeout(Duration::from_secs(20), reply).await.expect("no reply")
}

/// X40, X72: a paired phone's request for another member's session is
/// checked by a phone's rules on the central host, whatever it says it is.
#[tokio::test]
async fn a_phones_request_through_the_central_host_reaches_only_a_phones_methods() {
    use moonlet_proto::Message;
    let origin = Origin::new();
    let (mini, addr, book) = pair_of(&origin).await;
    origin.add_to(&mini).await;
    let project = origin.add_to(&book).await;
    let made = new_session(&book, &project, "fix-cart").await;
    copy_of(&mini, &made).await;
    let p: MobilePairing = mini.call("mobile.pair_start", json!({})).await;
    let token = moonlet_link::tailnet::pair(&[addr.clone()], &p.code, "Alex's iPhone", DeviceKind::Phone)
        .await
        .unwrap()
        .token;
    let mut phone = raw(&addr, &token, "moonlet-mobile").await;

    // What the phone app sends for a session gets to its owner.
    let status = ask_on(
        &mut phone,
        1,
        "session.forward",
        json!({ "session": made["id"], "method": "git.status", "params": {} }),
    )
    .await;
    let Message::Response { result: Some(status), .. } = status else { panic!("{status:?}") };
    assert_eq!(status["branch"], made["branch"]);
    // Anything else is refused, though the session's owner lets the central
    // host's app read a file's versions; a phone that says it is none too.
    for (id, method, phone_field) in [
        (2, "git.file_versions", None),
        (3, "git.file_versions", Some(Value::Null)),
        (4, "phone.added_later", None),
    ] {
        let mut params = json!({ "session": made["id"], "method": method, "params": { "file": "src/cart.ts" } });
        if let Some(v) = phone_field {
            params["phone"] = v;
        }
        let Message::Response { error: Some(e), .. } = ask_on(&mut phone, id, "session.forward", params).await else {
            panic!("{method} reached the owner from a phone")
        };
        assert_eq!((e.code.as_str(), e.message.as_str()), ("forbidden", "a phone does not do that"), "{method}");
    }
    let versions = forward(&mini, &made, "git.file_versions", json!({ "file": "src/cart.ts" })).await.unwrap();
    assert_eq!(versions["modified"], "a\n");
}

/// A central host played by hand on 127.0.0.1 (X72): it registers the
/// member that links to it, and sends it the `session.forward` requests the
/// test gives, as a central host passes on its clients' requests.
struct HandCentral {
    addr: String,
    asks: tokio::sync::mpsc::UnboundedSender<(Value, tokio::sync::oneshot::Sender<moonlet_proto::Message>)>,
}

impl HandCentral {
    async fn start() -> HandCentral {
        use moonlet_proto::{Frame, Message, read_frame, write_frame};
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap().to_string();
        let (asks, mut asked) = tokio::sync::mpsc::unbounded_channel::<(Value, tokio::sync::oneshot::Sender<Message>)>();
        tokio::spawn(async move {
            let mut waiting = std::collections::HashMap::new();
            let mut next = 1_000u64;
            while let Ok((s, _)) = listener.accept().await {
                let (mut r, mut w) = s.into_split();
                let Ok(Some(Frame::Json(Message::Auth { .. }))) = read_frame(&mut r).await else { continue };
                let authed = Message::Authed { device_id: "book".into(), token: None, protocol: None, daemon_version: None, host: None, os: None };
                write_frame(&mut w, &Frame::Json(authed)).await.unwrap();
                let Ok(Some(Frame::Json(Message::Hello { .. }))) = read_frame(&mut r).await else { continue };
                let welcome = Message::Welcome { protocol: moonlet_proto::PROTOCOL_VERSION, daemon_version: "0.1.45".into(), host: "studio-mini".into(), pid: 1 };
                write_frame(&mut w, &Frame::Json(welcome)).await.unwrap();
                let (frames_tx, mut frames) = tokio::sync::mpsc::unbounded_channel();
                tokio::spawn(async move {
                    while let Ok(Some(f)) = read_frame(&mut r).await {
                        if frames_tx.send(f).is_err() {
                            return;
                        }
                    }
                });
                let mut registered = false;
                loop {
                    tokio::select! {
                        f = frames.recv() => {
                            let Some(f) = f else { break };
                            match f {
                                Frame::Json(Message::Request { id, method, .. }) => {
                                    registered |= method == "worker.register";
                                    let reply = match method.as_str() {
                                        "worker.register" | "worker.ping" => Message::ok(id, true),
                                        "daemon.info" => Message::ok(id, json!({})),
                                        _ => Message::err(id, moonlet_proto::RpcError::new("unknown_method", method)),
                                    };
                                    if write_frame(&mut w, &Frame::Json(reply)).await.is_err() {
                                        break;
                                    }
                                }
                                Frame::Json(m @ Message::Response { .. }) => {
                                    let Message::Response { id, .. } = &m else { unreachable!() };
                                    if let Some(tx) = waiting.remove(id) {
                                        let _: Result<(), _> = tokio::sync::oneshot::Sender::send(tx, m);
                                    }
                                }
                                _ => {}
                            }
                        }
                        ask = asked.recv(), if registered => {
                            let Some((params, tx)) = ask else { return };
                            next += 1;
                            waiting.insert(next, tx);
                            let req = Message::Request { id: next, method: "session.forward".into(), params };
                            if write_frame(&mut w, &Frame::Json(req)).await.is_err() {
                                break;
                            }
                        }
                    }
                }
            }
        });
        HandCentral { addr, asks }
    }

    /// Passes `params` on to the member as `session.forward`; its reply.
    async fn forward(&self, params: Value) -> moonlet_proto::Message {
        let (tx, rx) = tokio::sync::oneshot::channel();
        self.asks.send((params, tx)).unwrap();
        tokio::time::timeout(Duration::from_secs(30), rx).await.expect("no reply from the member").unwrap()
    }
}

/// X40, X72: the owner gives a request its central host says a phone sent
/// a phone's rules, on top of what reaches a session on another member;
/// one from a central host's app, or from a central host from before the
/// mark, keeps what it had.
#[tokio::test]
async fn the_owner_gives_a_phones_forwarded_request_a_phones_rules() {
    use moonlet_proto::Message;
    let central = HandCentral::start().await;
    let origin = Origin::new();
    let home = tempfile::tempdir().unwrap();
    std::fs::write(
        home.path().join("link.json"),
        json!({
            "central": { "name": "studio-mini", "addrs": [central.addr], "token": "t" },
            "worker": { "id": BOOK, "name": "MacBook", "enabled": false }
        })
        .to_string(),
    )
    .unwrap();
    let book = Daemon::start(home, &[("MOONLET_MOBILE_ADDRS", "127.0.0.2")]).await;
    let project = origin.add_to(&book).await;
    let made = new_session(&book, &project, "fix-cart").await;
    let ask = |method: &str, phone: Option<&str>| {
        let mut p = json!({ "session": made["id"], "method": method, "params": { "file": "src/cart.ts" } });
        if let Some(d) = phone {
            p["phone"] = json!(d);
        }
        p
    };

    let from_phone = central.forward(ask("git.file_versions", Some("d-iphone"))).await;
    let Message::Response { error: Some(e), .. } = &from_phone else { panic!("{from_phone:?}") };
    assert_eq!((e.code.as_str(), e.message.as_str()), ("forbidden", "a phone does not do that"));
    let from_phone = central.forward(ask("git.status", Some("d-iphone"))).await;
    let Message::Response { result: Some(status), .. } = &from_phone else { panic!("{from_phone:?}") };
    assert_eq!(status["branch"], made["branch"]);

    let unmarked = central.forward(ask("git.file_versions", None)).await;
    assert!(
        matches!(&unmarked, Message::Response { error: None, .. }),
        "{unmarked:?}"
    );
}

#[tokio::test]
async fn a_terminal_can_be_followed_as_soon_as_its_member_links() {
    use moonlet_proto::{Frame, Message};
    let origin = Origin::new();
    let scratch = tempfile::tempdir().unwrap();
    let (mini_home, book_home) = (scratch.path().join("mini"), scratch.path().join("book"));
    std::fs::create_dir_all(&mini_home).unwrap();
    std::fs::create_dir_all(&book_home).unwrap();
    let m = agent_env(&mini_home, Some(&origin));
    let b = agent_env(&book_home, None);
    let m: Vec<(&str, &str)> = m.iter().map(|(k, v)| (k.as_str(), v.as_str())).collect();
    let b: Vec<(&str, &str)> = b.iter().map(|(k, v)| (k.as_str(), v.as_str())).collect();
    let (mini, addr) = central(&m).await;
    let book = mac_with(BOOK, "MacBook", &b).await;
    origin.add_to(&mini).await;
    let project = origin.add_to(&book).await;
    // Made before the Mac links, so the session is listed on studio-mini
    // as soon as the link is up.
    let made = new_session(&book, &project, "fix-cart").await;
    let term = shell(&book, &made).await;
    link(&book, &mini, &addr).await;
    within(
        Duration::from_secs(30),
        "fix-cart on studio-mini",
        || async {
            with_copies(&mini)
                .await
                .iter()
                .any(|s| s["id"] == made["id"] && s["owner"]["reachable"] == json!(true))
        },
    )
    .await;

    let mut phone = mini.app().await;
    let attached: Value = phone
        .request(
            "session.attach",
            json!({ "session": made["id"], "terminal": term }),
        )
        .await
        .unwrap();
    let relay = attached["info"]["id"].as_u64().unwrap() as u32;
    phone
        .send(&Frame::Input {
            terminal: relay,
            data: b"echo early-$((6*7))\n".to_vec(),
        })
        .await
        .unwrap();
    tokio::time::timeout(Duration::from_secs(30), async {
        let mut out = String::new();
        loop {
            match phone.next_frame().await.unwrap() {
                Some(Frame::Output { terminal, data }) if terminal == relay => {
                    out.push_str(&String::from_utf8_lossy(&data));
                    if out.contains("early-42") {
                        return;
                    }
                }
                Some(Frame::Json(Message::Event { .. })) | Some(_) => {}
                None => panic!("the connection ended"),
            }
        }
    })
    .await
    .expect("no relayed output right after linking");
    drop(scratch);
}

/// Claude Code's project folder on `d` for worktree `path`.
fn project_folder(d: &Daemon, path: &Path) -> PathBuf {
    claude_home(d).join("projects").join(
        path.canonicalize()
            .unwrap()
            .display()
            .to_string()
            .replace(|c: char| !c.is_ascii_alphanumeric(), "-"),
    )
}

#[tokio::test]
async fn a_transcript_made_again_shorter_replaces_the_central_hosts() {
    let origin = Origin::new();
    let (mini, book) = pair_with_agents(&origin).await;
    origin.add_to(&mini).await;
    let project = origin.add_to(&book).await;
    let made = session_with_a_turn(&book, &project).await;
    let copy = copy_of(&mini, &made).await;
    let ours = project_folder(&mini, &copy).join(format!("{CONVERSATION}.jsonl"));
    let theirs = project_folder(&book, &path_of(&made)).join(format!("{CONVERSATION}.jsonl"));
    reads(&ours, &std::fs::read_to_string(&theirs).unwrap()).await;

    std::fs::write(&theirs, "{\"type\":\"user\"}\n").unwrap();
    // A chat change makes the member look at its transcript again.
    let agent = made["terminals"][0].clone();
    let _: Value = book
        .call("chat.send", json!({ "id": agent, "text": "Again" }))
        .await;
    within(Duration::from_secs(30), "the turn to end", || async {
        let st: Value = book.call("chat.state", json!({ "id": agent })).await;
        st["status"] == json!("done")
    })
    .await;
    let now = std::fs::read_to_string(&theirs).unwrap();
    assert!(now.starts_with("{\"type\":\"user\"}\n"), "{now}");
    reads(&ours, &now).await;
}

#[tokio::test]
async fn a_transcript_is_never_written_through_a_link_on_the_central_host() {
    let origin = Origin::new();
    let (mini, book) = pair_with_agents(&origin).await;
    origin.add_to(&mini).await;
    let project = origin.add_to(&book).await;
    let made: Value = book
        .call(
            "session.create",
            json!({ "project_id": project, "name": "fix-cart", "agent": "claude" }),
        )
        .await;
    let copy = copy_of(&mini, &made).await;
    // Something on studio-mini put a link where the transcript goes.
    let folder = project_folder(&mini, &copy);
    std::fs::create_dir_all(&folder).unwrap();
    let elsewhere = tempfile::NamedTempFile::new().unwrap();
    std::os::unix::fs::symlink(
        elsewhere.path(),
        folder.join(format!("{CONVERSATION}.jsonl")),
    )
    .unwrap();

    let agent = made["terminals"][0].clone();
    let _: Value = book
        .call("chat.send", json!({ "id": agent, "text": "Fix the cart" }))
        .await;
    within(
        Duration::from_secs(30),
        "the chat on studio-mini",
        || async {
            mini.try_call("session.copy", json!({ "session": made["id"] }))
                .await
                .is_ok_and(|i| i["chats"][0]["state"]["status"] == json!("done"))
        },
    )
    .await;
    tokio::time::sleep(Duration::from_secs(6)).await;
    assert_eq!(std::fs::read_to_string(elsewhere.path()).unwrap(), "");
}

#[tokio::test]
async fn a_chat_closed_on_the_member_leaves_the_central_hosts_copy() {
    let origin = Origin::new();
    let (mini, book) = pair_with_agents(&origin).await;
    origin.add_to(&mini).await;
    let project = origin.add_to(&book).await;
    let made = session_with_a_turn(&book, &project).await;
    let agent = made["terminals"][0].clone();
    within(
        Duration::from_secs(30),
        "the chat on studio-mini",
        || async {
            mini.try_call("session.copy", json!({ "session": made["id"] }))
                .await
                .is_ok_and(|i| i["chats"].as_array().is_some_and(|c| c.len() == 1))
        },
    )
    .await;

    let _: Value = book
        .call("terminal.kill", json!({ "id": agent, "remove": true }))
        .await;
    within(
        Duration::from_secs(30),
        "no chat on studio-mini",
        || async {
            mini.try_call("session.copy", json!({ "session": made["id"] }))
                .await
                .is_ok_and(|i| i["chats"].as_array().is_some_and(|c| c.is_empty()))
        },
    )
    .await;
}

#[tokio::test]
async fn with_the_owner_away_the_prs_status_is_asked_of_the_copy() {
    let origin = Origin::new();
    let (mini, book) = pair_with_agents(&origin).await;
    origin.add_to(&mini).await;
    let project = origin.add_to(&book).await;
    let made = new_session(&book, &project, "fix-cart").await;
    copy_of(&mini, &made).await;
    drop(book);
    within(Duration::from_secs(10), "MacBook unreachable", || async {
        with_copies(&mini)
            .await
            .iter()
            .any(|s| s["id"] == made["id"] && s["owner"]["reachable"] == json!(false))
    })
    .await;

    // Answered by the copy, as the copy can: no gh here, so gh's own
    // error, never owner_offline.
    let answer = forward(&mini, &made, "gh.pr_status", json!({ "path": "/" })).await;
    assert!(
        answer
            .as_ref()
            .err()
            .is_none_or(|e| !e.starts_with("owner_offline")),
        "{answer:?}"
    );
}

// --- X73: continuing a session on the central host ----------------------

/// What the fake agent on `d` was started with, and the messages it got.
fn agent_log(d: &Daemon, file: &str) -> String {
    let env: std::collections::HashMap<_, _> = d.env.iter().cloned().collect();
    std::fs::read_to_string(PathBuf::from(&env["HOME"]).join(file)).unwrap_or_default()
}

/// Waits until `book` is gone from `mini`'s point of view, and for the
/// 1 s a daemon with [`agent_env`] waits before it continues a session.
async fn unreachable(mini: &Daemon, session: &Value) {
    within(Duration::from_secs(10), "MacBook unreachable", || async {
        with_copies(mini)
            .await
            .iter()
            .any(|s| s["id"] == session["id"] && s["owner"]["reachable"] == json!(false))
    })
    .await;
    tokio::time::sleep(Duration::from_millis(1100)).await;
}

#[tokio::test]
async fn a_session_whose_member_is_away_goes_on_on_the_central_host_from_its_copy() {
    let origin = Origin::new();
    let (mini, book) = pair_with_agents(&origin).await;
    origin.add_to(&mini).await;
    let project = origin.add_to(&book).await;
    let made = session_with_a_turn(&book, &project).await;
    let copy = copy_of(&mini, &made).await;
    within(
        Duration::from_secs(30),
        "the checkpoint on studio-mini",
        || async {
            mini.try_call("session.copy", json!({ "session": made["id"] }))
                .await
                .is_ok_and(|i| !i["checkpoint"].is_null())
        },
    )
    .await;
    drop(book);
    unreachable(&mini, &made).await;

    let continued: Value = mini
        .call("session.continue_here", json!({ "session": made["id"] }))
        .await;
    assert_eq!(continued["id"], made["id"]);
    assert_eq!(continued["branch"], made["branch"]);
    assert_eq!(PathBuf::from(continued["path"].as_str().unwrap()), copy);
    // studio-mini's own now, no longer a copy of another member's.
    let own: Vec<Value> = mini.call("session.list", json!({})).await;
    assert!(own.iter().any(|s| s["id"] == made["id"]));
    assert!(
        with_copies(&mini)
            .await
            .iter()
            .all(|s| s["id"] != made["id"] || s["owner"].is_null())
    );
    // Its agent resumes the same conversation, with the chat so far, with
    // its next message: until then none runs.
    let chat = continued["terminals"][0].clone();
    let st: Value = mini.call("chat.state", json!({ "id": chat })).await;
    assert_eq!(st["items"][0]["text"], json!("Fix the cart"));
    assert!(!agent_log(&mini, "claude-args").contains("--resume"), "an agent started with no message");
    let _: Value = mini
        .call("chat.send", json!({ "id": chat, "text": "Again" }))
        .await;
    within(
        Duration::from_secs(30),
        "the agent resumed on studio-mini",
        || async { agent_log(&mini, "claude-args").contains(&format!("--resume {CONVERSATION}")) },
    )
    .await;
    within(Duration::from_secs(30), "a turn on studio-mini", || async {
        agent_log(&mini, "claude-user").contains("Again")
    })
    .await;
}

/// The central host had no project of its own for the session: the clone it
/// made for the copy becomes one, named after its origin, not its folder.
#[tokio::test]
async fn a_session_continued_from_a_clone_lists_its_project_by_the_origins_name() {
    let origin = Origin::new();
    let (mini, book) = pair_with_agents(&origin).await;
    let project = origin.add_to(&book).await;
    let made = session_with_a_turn(&book, &project).await;
    copy_of(&mini, &made).await;
    within(
        Duration::from_secs(30),
        "the checkpoint on studio-mini",
        || async {
            mini.try_call("session.copy", json!({ "session": made["id"] }))
                .await
                .is_ok_and(|i| !i["checkpoint"].is_null())
        },
    )
    .await;
    drop(book);
    unreachable(&mini, &made).await;

    let _: Value = mini
        .call("session.continue_here", json!({ "session": made["id"] }))
        .await;
    let projects: Vec<Value> = mini.call("project.list", json!({})).await;
    let names: Vec<&str> = projects.iter().map(|p| p["name"].as_str().unwrap()).collect();
    assert_eq!(names, ["shop"]);
}

/// A clone already listed by its folder's name, as when its naming failed
/// once, is named after its origin when a session is continued in it.
#[tokio::test]
async fn a_clone_listed_by_its_folders_name_is_named_after_its_origin_when_a_session_is_continued_in_it() {
    let origin = Origin::new();
    let (mini, book) = pair_with_agents_as(&origin, false).await;
    let clone = mini.home.path().join("clones/git.invalid/4d1d250ce91ee1c7");
    std::fs::create_dir_all(clone.parent().unwrap()).unwrap();
    let out = std::process::Command::new("git")
        .args(["clone", "-q", ORIGIN_URL, clone.to_str().unwrap()])
        .env("GIT_CONFIG_GLOBAL", origin.config())
        .output()
        .unwrap();
    assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
    let listed: Value = mini.call("project.add", json!({ "path": clone })).await;
    assert_eq!(listed["name"], "4d1d250ce91ee1c7");
    let project = origin.add_to(&book).await;
    let made = session_with_a_turn(&book, &project).await;
    copy_of(&mini, &made).await;
    within(
        Duration::from_secs(30),
        "the checkpoint on studio-mini",
        || async {
            mini.try_call("session.copy", json!({ "session": made["id"] }))
                .await
                .is_ok_and(|i| !i["checkpoint"].is_null())
        },
    )
    .await;
    drop(book);
    unreachable(&mini, &made).await;

    let _: Value = mini
        .call("session.continue_here", json!({ "session": made["id"] }))
        .await;
    let projects: Vec<Value> = mini.call("project.list", json!({})).await;
    let names: Vec<&str> = projects.iter().map(|p| p["name"].as_str().unwrap()).collect();
    assert_eq!(names, ["shop"]);
}

#[tokio::test]
async fn a_turn_cut_off_on_the_member_goes_on_with_a_note_to_the_agent() {
    let origin = Origin::new();
    let (mini, book) = pair_with_agents(&origin).await;
    origin.add_to(&mini).await;
    let project = origin.add_to(&book).await;
    let made = session_with_a_turn(&book, &project).await;
    let agent = made["terminals"][0].clone();
    copy_of(&mini, &made).await;
    let _: Value = book
        .call("chat.send", json!({ "id": agent, "text": "HOLD on" }))
        .await;
    within(
        Duration::from_secs(30),
        "the running turn on studio-mini",
        || async {
            mini.try_call("session.copy", json!({ "session": made["id"] }))
                .await
                .is_ok_and(|i| i["chats"][0]["state"]["status"] == json!("working"))
        },
    )
    .await;
    drop(book);
    unreachable(&mini, &made).await;

    let _: Value = mini
        .call("session.continue_here", json!({ "session": made["id"] }))
        .await;
    within(Duration::from_secs(30), "the note on studio-mini", || async {
        agent_log(&mini, "claude-user").contains(
            "This session moved from MacBook to studio-mini because MacBook could not be reached, and your last turn was cut off.",
        )
    })
    .await;
}

#[tokio::test]
async fn a_session_whose_member_is_reachable_is_not_continued_elsewhere() {
    let origin = Origin::new();
    let (mini, book) = pair_with_agents(&origin).await;
    origin.add_to(&mini).await;
    let project = origin.add_to(&book).await;
    let made = new_session(&book, &project, "fix-cart").await;
    copy_of(&mini, &made).await;

    let refused = mini
        .try_call("session.continue_here", json!({ "session": made["id"] }))
        .await
        .unwrap_err();
    assert!(refused.starts_with("reachable"), "{refused}");
}

#[tokio::test]
async fn a_session_whose_member_went_away_less_than_30_s_ago_is_not_continued_yet() {
    let origin = Origin::new();
    // No shorter wait for tests here: the real 30 s.
    let (mini, _addr, book) = pair_of(&origin).await;
    origin.add_to(&mini).await;
    let project = origin.add_to(&book).await;
    let made = new_session(&book, &project, "fix-cart").await;
    copy_of(&mini, &made).await;
    drop(book);
    unreachable(&mini, &made).await;

    let refused = mini
        .try_call("session.continue_here", json!({ "session": made["id"] }))
        .await
        .unwrap_err();
    assert!(refused.starts_with("not_yet"), "{refused}");
    let own: Vec<Value> = mini.call("session.list", json!({})).await;
    assert!(own.iter().all(|s| s["id"] != made["id"]));
}

// --- A message or an answer for a session whose member is away (X73) -----

/// `d`'s scratch HOME.
fn home_of(d: &Daemon) -> PathBuf {
    let env: std::collections::HashMap<_, _> = d.env.iter().cloned().collect();
    PathBuf::from(&env["HOME"])
}

/// Waits until studio-mini holds a checkpoint of `session`'s copy, so it
/// could continue it.
async fn checkpointed(mini: &Daemon, session: &Value) {
    copy_of(mini, session).await;
    within(
        Duration::from_secs(30),
        "the checkpoint on studio-mini",
        || async {
            mini.try_call("session.copy", json!({ "session": session["id"] }))
                .await
                .is_ok_and(|i| !i["checkpoint"].is_null())
        },
    )
    .await;
}

/// The ask the copy of `session`'s first chat waits on, once it shows one
/// for `tool`.
async fn copied_ask(mini: &Daemon, session: &Value, tool: &str) -> String {
    within_value(Duration::from_secs(30), "the ask on studio-mini", || async {
        let info = mini
            .try_call("session.copy", json!({ "session": session["id"] }))
            .await
            .ok()?;
        let ask = &info["chats"][0]["state"]["pending"][0];
        (ask["tool"] == json!(tool)).then(|| ask["id"].as_str().unwrap().to_string())
    })
    .await
}

#[tokio::test]
async fn a_message_for_a_session_whose_member_is_away_continues_it_on_the_central_host_and_runs_there() {
    let origin = Origin::new();
    let (mini, book) = pair_with_agents(&origin).await;
    origin.add_to(&mini).await;
    let project = origin.add_to(&book).await;
    let made = session_with_a_turn(&book, &project).await;
    let agent = made["terminals"][0].clone();
    checkpointed(&mini, &made).await;
    drop(book);
    unreachable(&mini, &made).await;

    // The phone sends it to the MacBook's session, as it always does.
    let sent = forward(&mini, &made, "chat.send", json!({ "id": agent, "text": "Again" }))
        .await
        .unwrap();
    assert_eq!(sent["continued_on"], json!("studio-mini"), "{sent}");
    let own: Vec<Value> = mini.call("session.list", json!({})).await;
    assert!(own.iter().any(|s| s["id"] == made["id"]));
    within(Duration::from_secs(30), "the message on studio-mini's agent", || async {
        agent_log(&mini, "claude-user").contains("Again")
    })
    .await;
    // A phone that has not heard of the move yet sends the next one the
    // same way: it reaches the chat here.
    forward(&mini, &made, "chat.send", json!({ "id": agent, "text": "And more" }))
        .await
        .unwrap();
    within(Duration::from_secs(30), "the next message on studio-mini's agent", || async {
        agent_log(&mini, "claude-user").contains("And more")
    })
    .await;
}

#[tokio::test]
async fn an_answer_to_a_plan_for_a_session_whose_member_is_away_continues_it_and_reaches_the_agent() {
    let origin = Origin::new();
    let (mini, book) = pair_with_agents(&origin).await;
    origin.add_to(&mini).await;
    let project = origin.add_to(&book).await;
    let made = session_with_a_turn(&book, &project).await;
    let agent = made["terminals"][0].clone();
    checkpointed(&mini, &made).await;
    let _: Value = book.call("chat.send", json!({ "id": agent, "text": "PLAN it" })).await;
    let ask = copied_ask(&mini, &made, "ExitPlanMode").await;
    drop(book);
    unreachable(&mini, &made).await;

    let sent = forward(
        &mini,
        &made,
        "chat.permission",
        json!({ "id": agent, "ask": ask, "decision": "allow" }),
    )
    .await
    .unwrap();
    assert_eq!(sent["continued_on"], json!("studio-mini"), "{sent}");
    within(Duration::from_secs(30), "the approval on studio-mini's agent", || async {
        agent_log(&mini, "claude-user").contains("I approve your plan. Go ahead with it.")
    })
    .await;
}

#[tokio::test]
async fn an_answer_to_a_tool_ask_for_a_session_whose_member_is_away_answers_it_when_asked_again() {
    let origin = Origin::new();
    let (mini, book) = pair_with_agents(&origin).await;
    origin.add_to(&mini).await;
    let project = origin.add_to(&book).await;
    let made = session_with_a_turn(&book, &project).await;
    let agent = made["terminals"][0].clone();
    checkpointed(&mini, &made).await;
    let _: Value = book.call("chat.send", json!({ "id": agent, "text": "ASK first" })).await;
    let ask = copied_ask(&mini, &made, "Bash").await;
    // On studio-mini, the agent cut off asks again for the same command.
    std::fs::write(home_of(&mini).join("ask-again"), "").unwrap();
    drop(book);
    unreachable(&mini, &made).await;

    let sent = forward(
        &mini,
        &made,
        "chat.permission",
        json!({ "id": agent, "ask": ask, "decision": "allow" }),
    )
    .await
    .unwrap();
    assert_eq!(sent["continued_on"], json!("studio-mini"), "{sent}");
    within(Duration::from_secs(30), "the permission given on studio-mini", || async {
        let answers = agent_log(&mini, "claude-control");
        answers.contains(r#""request_id":"p3""#) && answers.contains(r#""behavior":"allow""#)
    })
    .await;
}

#[tokio::test]
async fn a_message_for_a_session_whose_member_went_away_less_than_30_s_ago_is_refused_unsent() {
    let origin = Origin::new();
    // No shorter wait for tests here: the real 30 s.
    let (mini, _addr, book) = pair_of(&origin).await;
    origin.add_to(&mini).await;
    let project = origin.add_to(&book).await;
    let made = new_session(&book, &project, "fix-cart").await;
    copy_of(&mini, &made).await;
    drop(book);
    unreachable(&mini, &made).await;

    let refused = forward(&mini, &made, "chat.send", json!({ "id": 1, "text": "Again" }))
        .await
        .unwrap_err();
    assert!(refused.starts_with("not_yet"), "{refused}");
    let own: Vec<Value> = mini.call("session.list", json!({})).await;
    assert!(own.iter().all(|s| s["id"] != made["id"]));
}

#[tokio::test]
async fn a_message_for_a_pinned_session_whose_member_is_away_is_refused_and_never_taken_over() {
    let origin = Origin::new();
    let (mini, book) = pair_with_agents(&origin).await;
    origin.add_to(&mini).await;
    let project = origin.add_to(&book).await;
    let made = session_with_a_turn(&book, &project).await;
    let agent = made["terminals"][0].clone();
    checkpointed(&mini, &made).await;
    let _: Value = book
        .call("session.move", json!({ "session": made["id"], "to": BOOK }))
        .await;
    within(Duration::from_secs(30), "kept on the MacBook", || async {
        with_copies(&mini)
            .await
            .iter()
            .any(|s| s["id"] == made["id"] && s["pinned"] == json!(BOOK))
    })
    .await;
    drop(book);
    unreachable(&mini, &made).await;

    let refused = forward(&mini, &made, "chat.send", json!({ "id": agent, "text": "Again" }))
        .await
        .unwrap_err();
    assert!(refused.starts_with("pinned"), "{refused}");
    let own: Vec<Value> = mini.call("session.list", json!({})).await;
    assert!(own.iter().all(|s| s["id"] != made["id"]));
}

#[tokio::test]
async fn a_message_for_a_member_that_stopped_answering_is_refused_at_once_and_never_sent() {
    let origin = Origin::new();
    // Pings every 5 s, so the MacBook stays linked, silent, for 15 s.
    let (mini, addr, book) = agents_not_linked_with(&origin, &[("MOONLET_WORKER_PING_MS", "5000")]).await;
    let network = Network::to(&addr).await;
    link_through(&book, &mini, &addr, &network.addr).await;
    origin.add_to(&mini).await;
    let project = origin.add_to(&book).await;
    let made = session_with_a_turn(&book, &project).await;
    let agent = made["terminals"][0].clone();
    copy_of(&mini, &made).await;

    // The lid closes: the link goes silent, open.
    network.cut(true);
    let asked = std::time::Instant::now();
    let refused = forward(&mini, &made, "chat.send", json!({ "id": agent, "text": "Again" }))
        .await
        .unwrap_err();
    assert!(refused.starts_with("owner_not_responding"), "{refused}");
    assert!(refused.contains("MacBook"), "{refused}");
    assert!(asked.elapsed() < Duration::from_secs(10), "refused after {:?}", asked.elapsed());

    // Back: the message was never sent, so it can be sent again, once.
    network.cut_back();
    tokio::time::sleep(Duration::from_secs(2)).await;
    assert!(!agent_log(&book, "claude-user").contains("Again"));
    within(Duration::from_secs(30), "the message on the MacBook", || async {
        forward(&mini, &made, "chat.send", json!({ "id": agent, "text": "Again" }))
            .await
            .is_ok()
    })
    .await;
    within(Duration::from_secs(30), "the MacBook's agent got it", || async {
        agent_log(&book, "claude-user").contains("Again")
    })
    .await;
    assert_eq!(agent_log(&book, "claude-user").matches("Again").count(), 1);
}

#[tokio::test]
async fn a_message_whose_member_goes_quiet_before_it_answers_is_said_to_be_maybe_not_got() {
    let origin = Origin::new();
    let (mini, book, network) = pair_with_agents_through_a_network(&origin).await;
    origin.add_to(&mini).await;
    let project = origin.add_to(&book).await;
    let made = session_with_a_turn(&book, &project).await;
    let agent = made["terminals"][0].clone();

    // The lid closes as the message leaves studio-mini.
    network.cut_before("Again");
    let lost = forward(&mini, &made, "chat.send", json!({ "id": agent, "text": "Again" }))
        .await
        .unwrap_err();
    assert!(lost.starts_with("owner_lost"), "{lost}");
    assert!(lost.contains("MacBook stopped answering"), "{lost}");
}

/// studio-mini with the real 30 s wait before it continues a session of
/// an unreachable member, and the MacBook linked to it through a
/// [`Network`], each daemon with its `extra` environment; and an idle
/// session of the MacBook's whose copy and checkpoint studio-mini holds,
/// with its chat agent's terminal.
async fn idle_session_through_a_network(
    origin: &Origin,
    mini_extra: &[(&str, &str)],
    book_extra: &[(&str, &str)],
) -> (Daemon, Daemon, Network, Value, Value) {
    let mut m = vec![("MOONLET_TEST_UNREACHABLE_MS", "30000")];
    m.extend_from_slice(mini_extra);
    let (mini, addr, book) = agents_not_linked_as(origin, false, None, &m, book_extra).await;
    let network = Network::to(&addr).await;
    link_through(&book, &mini, &addr, &network.addr).await;
    origin.add_to(&mini).await;
    let project = origin.add_to(&book).await;
    // Its turn ended: nothing runs, waits or is queued.
    let made = session_with_a_turn(&book, &project).await;
    let agent = made["terminals"][0].clone();
    checkpointed(&mini, &made).await;
    (mini, book, network, made, agent)
}

/// The owner studio-mini lists for `session`, as the phone reads it.
async fn listed_owner(mini: &Daemon, session: &Value) -> Value {
    with_copies(mini)
        .await
        .into_iter()
        .find(|s| s["id"] == session["id"])
        .map(|s| s["owner"].clone())
        .unwrap_or(Value::Null)
}

#[tokio::test]
async fn an_idle_session_whose_mac_said_it_is_going_to_sleep_is_continued_by_a_phone_message_at_once() {
    let origin = Origin::new();
    let (mini, book, network, made, agent) = idle_session_through_a_network(&origin, &[], &[]).await;

    // The lid closes: the idle session stays on the MacBook, which then
    // sleeps.
    let _: Value = book.call("power.simulate", json!({ "event": "sleep" })).await;
    network.cut(true);
    let theirs: Vec<Value> = mini.call("session.list", json!({})).await;
    assert!(theirs.iter().all(|s| s["id"] != made["id"]), "handed to studio-mini at sleep");
    // The phone reads that the MacBook is asleep.
    within(Duration::from_secs(10), "the MacBook listed asleep", || async {
        let owner = listed_owner(&mini, &made).await;
        owner["asleep"] == json!(true) && owner["reachable"] == json!(false)
    })
    .await;

    // A message from the phone continues it on studio-mini at once, with
    // no 30 s wait.
    let asked = std::time::Instant::now();
    let sent = forward(&mini, &made, "chat.send", json!({ "id": agent, "text": "Again" }))
        .await
        .unwrap();
    assert_eq!(sent["continued_on"], json!("studio-mini"), "{sent}");
    assert!(asked.elapsed() < Duration::from_secs(10), "continued after {:?}", asked.elapsed());
    let own: Vec<Value> = mini.call("session.list", json!({})).await;
    assert!(own.iter().any(|s| s["id"] == made["id"]), "studio-mini runs it now");
    within(Duration::from_secs(30), "the message on studio-mini's agent", || async {
        agent_log(&mini, "claude-user").contains("Again")
    })
    .await;
}

/// The MacBook goes to sleep, with `mini_extra` and `book_extra` for
/// each daemon: a phone message for its idle session is refused unsent,
/// as studio-mini never heard the MacBook went to sleep, and the session
/// stays the MacBook's.
async fn with_no_sleep_notice_the_30_s_wait_holds(mini_extra: &[(&str, &str)], book_extra: &[(&str, &str)]) {
    let origin = Origin::new();
    let (mini, book, network, made, agent) = idle_session_through_a_network(&origin, mini_extra, book_extra).await;
    let _: Value = book.call("power.simulate", json!({ "event": "sleep" })).await;
    network.cut(true);
    unreachable(&mini, &made).await;
    let owner = listed_owner(&mini, &made).await;
    assert!(owner.get("asleep").is_none(), "{owner}");

    let refused = forward(&mini, &made, "chat.send", json!({ "id": agent, "text": "Again" }))
        .await
        .unwrap_err();
    assert!(refused.starts_with("not_yet"), "{refused}");
    let own: Vec<Value> = mini.call("session.list", json!({})).await;
    assert!(own.iter().all(|s| s["id"] != made["id"]), "taken over before the 30 s");

    // The MacBook wakes: its session is still its own, and goes on there.
    network.cut_back();
    let _: Value = book.call("power.simulate", json!({ "event": "wake" })).await;
    let own: Vec<Value> = book.call("session.list", json!({})).await;
    assert!(own.iter().any(|s| s["id"] == made["id"]), "no longer the MacBook's own");
    let _: Value = book.call("chat.send", json!({ "id": agent, "text": "After waking" })).await;
    within(Duration::from_secs(30), "a turn after waking", || async {
        agent_log(&book, "claude-user").contains("After waking")
    })
    .await;
}

#[tokio::test]
async fn continue_on_the_central_host_takes_an_idle_session_at_once_after_the_macs_sleep_notice() {
    let origin = Origin::new();
    let (mini, book, network, made, _agent) = idle_session_through_a_network(&origin, &[], &[]).await;
    let _: Value = book.call("power.simulate", json!({ "event": "sleep" })).await;
    network.cut(true);
    within(Duration::from_secs(10), "the MacBook listed asleep", || async {
        listed_owner(&mini, &made).await["asleep"] == json!(true)
    })
    .await;

    let continued = mini
        .try_call("session.continue_here", json!({ "session": made["id"] }))
        .await
        .unwrap();
    assert_eq!(continued["id"], made["id"], "{continued}");
    let own: Vec<Value> = mini.call("session.list", json!({})).await;
    assert!(own.iter().any(|s| s["id"] == made["id"]), "studio-mini runs it now");
}

/// X128: a session handed to another member lives on there, so the member
/// it left keeps the designs it kept in moonlet (X101) and never makes
/// them workspace designs, as it does for a session that ended.
#[tokio::test]
async fn a_session_handed_to_another_member_keeps_its_designs_on_the_member_it_left() {
    let origin = Origin::new();
    let (mini, book, network, made, _agent) = idle_session_through_a_network(&origin, &[], &[]).await;
    let workspace = made["workspace_id"].as_str().expect("a workspace").to_string();
    let session = made["id"].as_str().unwrap().to_string();
    let design = book.home.path().join("design");
    for (path, text) in [
        ("library/systems/moonlet-desktop/styles.css", "@import \"tokens/colors.css\";\n"),
        ("library/systems/moonlet-desktop/tokens/colors.css", ":root { --color-accent: #3b82f6; }\n"),
        (&format!(".sessions/{session}.toml"), &format!("workspace = \"{workspace}\"\n")),
        (&format!(".sessions/{session}/designs/team/design.toml"), "name = \"Team\"\nsystem = \"moonlet-desktop\"\n"),
        (
            &format!(".sessions/{session}/designs/team/pages/index.html"),
            "<link rel=\"stylesheet\" href=\"../system/styles.css\">\n<body data-mid=\"m1\">team</body>\n",
        ),
    ] {
        std::fs::create_dir_all(design.join(path).parent().unwrap()).unwrap();
        std::fs::write(design.join(path), text).unwrap();
    }

    // The MacBook goes to sleep and studio-mini continues the session.
    let _: Value = book.call("power.simulate", json!({ "event": "sleep" })).await;
    network.cut(true);
    within(Duration::from_secs(10), "the MacBook listed asleep", || async {
        listed_owner(&mini, &made).await["asleep"] == json!(true)
    })
    .await;
    let _: Value = mini.call("session.continue_here", json!({ "session": session })).await;
    network.cut_back();
    let _: Value = book.call("power.simulate", json!({ "event": "wake" })).await;
    within(Duration::from_secs(30), "the MacBook no longer running it", || async {
        let own: Vec<Value> = book.call("session.list", json!({})).await;
        own.iter().all(|s| s["id"] != made["id"])
    })
    .await;

    // Archiving another session on the MacBook adopts the designs of the
    // sessions that ended: not those of the one that moved.
    let other: Value = book
        .call("session.create", json!({ "project_id": made["project_id"], "name": "other", "agent": "none" }))
        .await;
    let _: Value = book.call("session.archive", json!({ "id": other["id"] })).await;
    let list: Vec<Value> = book.call("design.list", json!({ "workspace": workspace })).await;
    assert!(list.iter().all(|d| d["name"] != "Team"), "made a workspace design: {list:?}");
    assert_eq!(
        std::fs::read_to_string(design.join(format!(".sessions/{session}/designs/team/design.toml"))).unwrap(),
        "name = \"Team\"\nsystem = \"moonlet-desktop\"\n"
    );
}

/// Writes the design system "moonlet-desktop" into `d`'s library, and gives
/// the folder of session `session`'s own designs (X101), made with the
/// record of its workspace beside it.
fn session_designs_folder(d: &Daemon, session: &str, workspace: &str) -> PathBuf {
    let design = d.home.path().join("design");
    for (path, text) in [
        ("library/systems/moonlet-desktop/styles.css", "@import \"tokens/colors.css\";\n".to_string()),
        ("library/systems/moonlet-desktop/tokens/colors.css", ":root { --color-accent: #3b82f6; }\n".to_string()),
        (&format!(".sessions/{session}.toml"), format!("workspace = \"{workspace}\"\n")),
    ] {
        std::fs::create_dir_all(design.join(path).parent().unwrap()).unwrap();
        std::fs::write(design.join(path), text).unwrap();
    }
    let mine = design.join(".sessions").join(session);
    std::fs::create_dir_all(mine.join("designs")).unwrap();
    std::fs::create_dir_all(mine.join(".moonlet/design")).unwrap();
    mine
}

/// Writes design "Team" into the session designs folder `mine`, its page
/// saying `text`.
fn write_team(mine: &Path, text: &str) {
    for (path, body) in [
        ("designs/team/design.toml", "name = \"Team\"\nsystem = \"moonlet-desktop\"\n".to_string()),
        ("designs/team/pages/index.html", format!("<link rel=\"stylesheet\" href=\"../system/styles.css\">\n<body data-mid=\"m1\">{text}</body>\n")),
        (".moonlet/design/team/comments.json", "[]\n".to_string()),
    ] {
        std::fs::create_dir_all(mine.join(path).parent().unwrap()).unwrap();
        std::fs::write(mine.join(path), body).unwrap();
    }
}

/// `d`'s listing of design "Team" of `workspace`, once it has one.
async fn listed_team(d: &Daemon, workspace: &str) -> Option<Value> {
    let list = d.try_call("design.list", json!({ "workspace": workspace })).await.ok()?;
    list.as_array()?.iter().find(|x| x["name"] == "Team").cloned()
}

/// X128: a session design made on the MacBook is copied to studio-mini, read
/// only there and up to date; once the session moves to studio-mini, the
/// design is the session's own there.
#[tokio::test]
async fn a_session_design_is_copied_to_the_other_member_and_is_its_own_once_the_session_moves_there() {
    let origin = Origin::new();
    let (mini, book, network, made, _agent) = idle_session_through_a_network(&origin, &[], &[]).await;
    let workspace = made["workspace_id"].as_str().expect("a workspace").to_string();
    let session = made["id"].as_str().unwrap().to_string();
    let mine = session_designs_folder(&book, &session, &workspace);
    // The project keeps its session designs in moonlet (X101), on each Mac.
    let projects: Vec<Value> = mini.call("project.list", json!({})).await;
    for p in &projects {
        let config = Path::new(p["path"].as_str().unwrap()).join(".moonlet/config.toml");
        std::fs::create_dir_all(config.parent().unwrap()).unwrap();
        std::fs::write(config, "[design]\nstore = \"moonlet\"\n").unwrap();
    }
    // A design call watches the session's designs (X65).
    let _: Vec<Value> = book.call("design.list", json!({ "workspace": workspace })).await;
    write_team(&mine, "first");

    within(Duration::from_secs(20), "the design copied to studio-mini", || async {
        listed_team(&mini, &workspace).await.is_some_and(|d| d["owner"]["name"].as_str().is_some_and(|n| n.contains("MacBook")))
    })
    .await;
    let team = listed_team(&mini, &workspace).await.unwrap();
    assert_eq!((&team["kind"], &team["session"]), (&json!("session"), &json!(session)), "{team}");

    // An edit on the MacBook reaches the copy.
    write_team(&mine, "second");
    within(Duration::from_secs(20), "the edit in studio-mini's copy", || async {
        let copy = mini.home.path().join(format!("design/.copies/sessions/{session}/designs/team/pages/index.html"));
        std::fs::read_to_string(copy).is_ok_and(|t| t.contains("second"))
    })
    .await;
    // The copy is read only.
    let refused = mini
        .try_call("design.viewport", json!({ "session": session, "slug": "team", "viewport": "390x844" }))
        .await
        .unwrap_err();
    assert!(refused.starts_with("not_owner"), "{refused}");
    let refused = mini
        .try_call("design.check", json!({ "design": { "session": session, "slug": "team" }, "fix": true }))
        .await
        .unwrap_err();
    assert!(refused.starts_with("not_owner"), "{refused}");

    // The MacBook sleeps and studio-mini continues the session: the
    // design is its own there, in the session's own folder.
    let _: Value = book.call("power.simulate", json!({ "event": "sleep" })).await;
    network.cut(true);
    within(Duration::from_secs(10), "the MacBook listed asleep", || async {
        listed_owner(&mini, &made).await["asleep"] == json!(true)
    })
    .await;
    let _: Value = mini.call("session.continue_here", json!({ "session": session })).await;
    let theirs = mini.home.path().join(format!("design/.sessions/{session}/designs/team/pages/index.html"));
    within(Duration::from_secs(40), "the design in the session's own folder on studio-mini", || async {
        std::fs::read_to_string(&theirs).is_ok_and(|t| t.contains("second"))
    })
    .await;
    within(Duration::from_secs(10), "the design listed as studio-mini's own", || async {
        listed_team(&mini, &workspace).await.is_some_and(|t| t["owner"].is_null())
    })
    .await;
    // The copy goes after the design is listed as studio-mini's own.
    let copy = mini.home.path().join(format!("design/.copies/sessions/{session}"));
    within(Duration::from_secs(30), "the copy gone from studio-mini", || async { !copy.exists() }).await;
    let _: Value = mini
        .call("design.viewport", json!({ "session": session, "slug": "team", "viewport": "390x844" }))
        .await;
}

/// SAN-17: a design of a session that runs on another member is that
/// member's, read only here, even while what this member notes of its
/// session design copies cannot be read; the copy stays as it was.
#[tokio::test]
async fn a_session_design_copy_stays_read_only_while_its_notes_cannot_be_read() {
    let origin = Origin::new();
    let (mini, book, _network, made, _agent) = idle_session_through_a_network(&origin, &[], &[]).await;
    let workspace = made["workspace_id"].as_str().expect("a workspace").to_string();
    let session = made["id"].as_str().unwrap().to_string();
    let mine = session_designs_folder(&book, &session, &workspace);
    let projects: Vec<Value> = mini.call("project.list", json!({})).await;
    for p in &projects {
        let config = Path::new(p["path"].as_str().unwrap()).join(".moonlet/config.toml");
        std::fs::create_dir_all(config.parent().unwrap()).unwrap();
        std::fs::write(config, "[design]\nstore = \"moonlet\"\n").unwrap();
    }
    let _: Vec<Value> = book.call("design.list", json!({ "workspace": workspace })).await;
    write_team(&mine, "first");
    let copy = mini.home.path().join(format!("design/.copies/sessions/{session}/designs/team/pages/index.html"));
    within(Duration::from_secs(20), "the design copied to studio-mini", || async {
        std::fs::read_to_string(&copy).is_ok_and(|t| t.contains("first"))
    })
    .await;
    let held = std::fs::read_to_string(&copy).unwrap();
    let notes = mini.home.path().join("design/.store/session-copies.json");
    // What it notes of its copies, its user's alone to read.
    use std::os::unix::fs::PermissionsExt;
    assert_eq!(std::fs::metadata(&notes).unwrap().permissions().mode() & 0o777, 0o600);
    std::fs::write(&notes, "not json").unwrap();
    for (method, params) in [
        ("design.viewport", json!({ "session": session, "slug": "team", "viewport": "390x844" })),
        ("design.check", json!({ "design": { "session": session, "slug": "team" }, "fix": true })),
        ("design.comment.put", json!({ "session": session, "slug": "team", "page": "index", "mid": "m1", "tag": "main", "comment": "Bigger" })),
    ] {
        let refused = mini.try_call(method, params).await.unwrap_err();
        assert!(refused.starts_with("not_owner"), "{method}: {refused}");
        // The account's record still names who runs the session.
        assert!(refused.contains("a copy from MacBook: its session runs there; to change it here, move the session here"), "{method}: {refused}");
    }
    assert_eq!(std::fs::read_to_string(&copy).unwrap(), held);
}

/// X128: archiving a session on its member turns its designs into
/// workspace designs there (X101), and their session design copies go
/// from the other member.
#[tokio::test]
async fn archiving_a_session_removes_its_design_copies_from_the_other_member() {
    let origin = Origin::new();
    let (mini, book, _network, made, _agent) = idle_session_through_a_network(&origin, &[], &[]).await;
    let workspace = made["workspace_id"].as_str().expect("a workspace").to_string();
    let session = made["id"].as_str().unwrap().to_string();
    let mine = session_designs_folder(&book, &session, &workspace);
    let _: Vec<Value> = book.call("design.list", json!({ "workspace": workspace })).await;
    write_team(&mine, "first");
    let copy = mini.home.path().join(format!("design/.copies/sessions/{session}"));
    within(Duration::from_secs(20), "the design copied to studio-mini", || async { copy.join("designs/team/design.toml").is_file() }).await;

    let _: Value = book.call("session.archive", json!({ "id": session })).await;
    within(Duration::from_secs(40), "the copy gone from studio-mini", || async { !copy.exists() }).await;
    let listed = listed_team(&mini, &workspace).await;
    assert!(listed.as_ref().is_none_or(|d| d["kind"] != "session"), "{listed:?}");
}

#[tokio::test]
async fn a_mac_removed_while_it_said_it_sleeps_is_no_longer_listed_asleep() {
    let origin = Origin::new();
    let (mini, book, network, made, agent) = idle_session_through_a_network(&origin, &[], &[]).await;
    let _: Value = book.call("power.simulate", json!({ "event": "sleep" })).await;
    network.cut(true);
    within(Duration::from_secs(10), "the MacBook listed asleep", || async {
        listed_owner(&mini, &made).await["asleep"] == json!(true)
    })
    .await;

    // The user removes the MacBook in studio-mini's settings.
    let status: Value = mini.call("mobile.status", json!({})).await;
    for d in status["devices"].as_array().unwrap() {
        if d["name"].as_str().is_some_and(|n| n.contains("MacBook")) {
            let _: Value = mini.call("mobile.revoke", json!({ "id": d["id"] })).await;
        }
    }
    let owner = listed_owner(&mini, &made).await;
    assert!(owner.get("asleep").is_none(), "{owner}");
    let refused = forward(&mini, &made, "chat.send", json!({ "id": agent, "text": "Again" }))
        .await
        .unwrap_err();
    assert!(refused.starts_with("not_yet"), "{refused}");
}

#[tokio::test]
async fn a_mac_that_wakes_away_from_the_central_host_soon_after_its_notice_keeps_its_agents_stopped_for_the_30_s() {
    let origin = Origin::new();
    // The central host's wait as the MacBook knows it: 12 s here.
    let (_mini, book, network, _made, agent) =
        idle_session_through_a_network(&origin, &[], &[("MOONLET_TEST_UNREACHABLE_MS", "12000")]).await;
    // The notice goes out first thing in the sleep, so the 12 s count
    // from no earlier than this.
    let slept = std::time::Instant::now();
    let _: Value = book.call("power.simulate", json!({ "event": "sleep" })).await;
    network.cut(true);

    // The lid opens at once, away from studio-mini: the agents stay
    // stopped while studio-mini may still take the session over, as long
    // as it would have waited without the notice, not the wake's 5 s.
    let woke = std::time::Instant::now();
    let _: Value = book.call("power.simulate", json!({ "event": "wake" })).await;
    assert!(woke.elapsed() >= Duration::from_secs(6), "agents went on {:?} after the wake", woke.elapsed());
    assert!(slept.elapsed() >= Duration::from_secs(11), "agents went on {:?} after the sleep began", slept.elapsed());
    // Then they go on, as offline work does.
    let _: Value = book.call("chat.send", json!({ "id": agent, "text": "Offline" })).await;
    within(Duration::from_secs(30), "a turn after waking", || async {
        agent_log(&book, "claude-user").contains("Offline")
    })
    .await;
}

#[tokio::test]
async fn a_mac_from_before_says_nothing_at_sleep_and_the_30_s_wait_holds() {
    with_no_sleep_notice_the_30_s_wait_holds(&[], &[("MOONLET_TEST_BEFORE_SLEEP_NOTICE", "1")]).await;
}

#[tokio::test]
async fn a_central_host_from_before_refuses_the_sleep_notice_and_the_30_s_wait_holds() {
    with_no_sleep_notice_the_30_s_wait_holds(&[("MOONLET_TEST_BEFORE_SLEEP_NOTICE", "1")], &[]).await;
}

#[tokio::test]
async fn a_pinned_session_whose_mac_said_it_is_going_to_sleep_is_still_refused() {
    let origin = Origin::new();
    let (mini, book, network, made, agent) = idle_session_through_a_network(&origin, &[], &[]).await;
    let _: Value = book
        .call("session.move", json!({ "session": made["id"], "to": BOOK }))
        .await;
    within(Duration::from_secs(30), "kept on the MacBook", || async {
        with_copies(&mini)
            .await
            .iter()
            .any(|s| s["id"] == made["id"] && s["pinned"] == json!(BOOK))
    })
    .await;
    let _: Value = book.call("power.simulate", json!({ "event": "sleep" })).await;
    network.cut(true);
    within(Duration::from_secs(10), "the MacBook listed asleep", || async {
        listed_owner(&mini, &made).await["asleep"] == json!(true)
    })
    .await;

    let refused = forward(&mini, &made, "chat.send", json!({ "id": agent, "text": "Again" }))
        .await
        .unwrap_err();
    assert!(refused.starts_with("pinned"), "{refused}");
    let refused = mini
        .try_call("session.continue_here", json!({ "session": made["id"] }))
        .await
        .unwrap_err();
    assert!(refused.starts_with("pinned"), "{refused}");
    let own: Vec<Value> = mini.call("session.list", json!({})).await;
    assert!(own.iter().all(|s| s["id"] != made["id"]), "taken over though pinned");
}

#[tokio::test]
async fn a_mac_that_wakes_before_the_phone_acts_keeps_its_session_and_the_message_goes_to_it() {
    let origin = Origin::new();
    let (mini, book, network, made, agent) = idle_session_through_a_network(&origin, &[], &[]).await;
    let _: Value = book.call("power.simulate", json!({ "event": "sleep" })).await;
    network.cut(true);
    within(Duration::from_secs(10), "the MacBook listed asleep", || async {
        listed_owner(&mini, &made).await["asleep"] == json!(true)
    })
    .await;

    // The lid opens before the phone sends anything: studio-mini hears
    // the MacBook is back before the wake lets its agents go on.
    network.cut_back();
    let _: Value = book.call("power.simulate", json!({ "event": "wake" })).await;
    let owner = listed_owner(&mini, &made).await;
    assert!(owner.get("asleep").is_none() && owner["reachable"] == json!(true), "{owner}");

    let sent = forward(&mini, &made, "chat.send", json!({ "id": agent, "text": "Again" }))
        .await
        .unwrap();
    assert!(sent.get("continued_on").is_none(), "{sent}");
    within(Duration::from_secs(30), "the message on the MacBook's agent", || async {
        agent_log(&book, "claude-user").contains("Again")
    })
    .await;
    let theirs: Vec<Value> = mini.call("session.list", json!({})).await;
    assert!(theirs.iter().all(|s| s["id"] != made["id"]), "taken over though the MacBook is back");
    assert!(!agent_log(&mini, "claude-user").contains("Again"));
}

#[tokio::test]
async fn a_continued_chat_never_takes_bypass_permissions_from_the_member() {
    let origin = Origin::new();
    let (mini, book) = pair_with_agents(&origin).await;
    origin.add_to(&mini).await;
    let project = origin.add_to(&book).await;
    let made: Value = book
        .call(
            "session.create",
            json!({ "project_id": project, "name": "fix-cart", "agent": "claude", "mode": "bypassPermissions" }),
        )
        .await;
    let agent = made["terminals"][0].clone();
    let _: Value = book
        .call("chat.send", json!({ "id": agent, "text": "Fix the cart" }))
        .await;
    within(
        Duration::from_secs(30),
        "the chat on studio-mini",
        || async {
            mini.try_call("session.copy", json!({ "session": made["id"] }))
                .await
                .is_ok_and(|i| {
                    i["chats"][0]["state"]["status"] == json!("done")
                        && !i["path"].as_str().unwrap_or("").is_empty()
                })
        },
    )
    .await;
    // The MacBook's own agent did run that way.
    assert!(agent_log(&book, "claude-args").contains("bypassPermissions"));
    drop(book);
    unreachable(&mini, &made).await;

    let continued: Value = mini
        .call("session.continue_here", json!({ "session": made["id"] }))
        .await;
    let st: Value = mini
        .call("chat.state", json!({ "id": continued["terminals"][0] }))
        .await;
    assert_ne!(st["mode"], json!("bypassPermissions"));
    let _: Value = mini
        .call("chat.send", json!({ "id": continued["terminals"][0], "text": "Again" }))
        .await;
    within(
        Duration::from_secs(30),
        "the agent on studio-mini",
        || async { agent_log(&mini, "claude-args").contains("--resume") },
    )
    .await;
    assert!(!agent_log(&mini, "claude-args").contains("bypassPermissions"));
}

#[tokio::test]
async fn a_continued_chat_keeps_its_folders_inside_the_worktree_in_the_copy() {
    let origin = Origin::new();
    let (mini, book) = pair_with_agents(&origin).await;
    origin.add_to(&mini).await;
    let project = origin.add_to(&book).await;
    let made = session_with_a_turn(&book, &project).await;
    let agent = made["terminals"][0].clone();
    let elsewhere = tempfile::tempdir().unwrap();
    for dir in [path_of(&made).join("src"), elsewhere.path().to_path_buf()] {
        let _: Value = book
            .call("chat.add_dir", json!({ "id": agent, "path": dir }))
            .await;
    }
    within(
        Duration::from_secs(30),
        "the folders in studio-mini's copy",
        || async {
            mini.try_call("session.copy", json!({ "session": made["id"] }))
                .await
                .is_ok_and(|i| {
                    i["chats"][0]["state"]["add_dirs"]
                        .as_array()
                        .is_some_and(|d| d.len() == 2)
                        && !i["path"].as_str().unwrap_or("").is_empty()
                })
        },
    )
    .await;
    drop(book);
    unreachable(&mini, &made).await;

    let continued: Value = mini
        .call("session.continue_here", json!({ "session": made["id"] }))
        .await;
    let src = path_of(&continued).join("src").display().to_string();
    let st: Value = mini
        .call("chat.state", json!({ "id": continued["terminals"][0] }))
        .await;
    assert_eq!(st["add_dirs"], json!([src]));
    let _: Value = mini
        .call("chat.send", json!({ "id": continued["terminals"][0], "text": "Again" }))
        .await;
    within(
        Duration::from_secs(30),
        "the agent on studio-mini",
        || async { agent_log(&mini, "claude-args").contains(&format!("--add-dir {src}")) },
    )
    .await;
}

#[tokio::test]
async fn a_continued_session_keeps_its_model_and_effort_for_new_chats() {
    let origin = Origin::new();
    let (mini, book) = pair_with_agents(&origin).await;
    origin.add_to(&mini).await;
    let project = origin.add_to(&book).await;
    let made: Value = book
        .call(
            "session.create",
            json!({ "project_id": project, "name": "fix-cart", "agent": "none", "model": "opus", "effort": "high" }),
        )
        .await;
    copy_of(&mini, &made).await;
    drop(book);
    unreachable(&mini, &made).await;

    let continued: Value = mini
        .call("session.continue_here", json!({ "session": made["id"] }))
        .await;
    assert_eq!(continued["model"], json!("opus"));
    assert_eq!(continued["effort"], json!("high"));
    let _: Value = mini
        .call(
            "terminal.create",
            json!({
                "session_id": made["id"],
                "cwd": continued["path"],
                "kind": "agent",
                "agent": "claude",
                "chat": true,
            }),
        )
        .await;
    within(Duration::from_secs(30), "a new chat on studio-mini", || async {
        agent_log(&mini, "claude-args").contains("--model opus --effort high")
    })
    .await;
}

#[tokio::test]
async fn an_archived_session_is_not_continued_on_the_central_host() {
    let origin = Origin::new();
    let (mini, _addr, book) = pair_of(&origin).await;
    origin.add_to(&mini).await;
    let project = origin.add_to(&book).await;
    let made = new_session(&book, &project, "fix-cart").await;
    let other = new_session(&book, &project, "other").await;
    copy_of(&mini, &made).await;
    copy_of(&mini, &other).await;
    let _: Value = book
        .call("session.archive", json!({ "id": made["id"] }))
        .await;
    within(
        Duration::from_secs(10),
        "fix-cart gone from studio-mini",
        || async {
            with_copies(&mini)
                .await
                .iter()
                .all(|s| s["id"] != made["id"])
        },
    )
    .await;
    drop(book);
    unreachable(&mini, &other).await;

    let refused = mini
        .try_call("session.continue_here", json!({ "session": made["id"] }))
        .await
        .unwrap_err();
    assert!(refused.starts_with("archived"), "{refused}");
}

#[tokio::test]
async fn a_continue_that_cannot_record_the_new_owner_keeps_the_copy_to_try_again() {
    let origin = Origin::new();
    let (mini, book) = pair_with_agents(&origin).await;
    origin.add_to(&mini).await;
    let project = origin.add_to(&book).await;
    let made = session_with_a_turn(&book, &project).await;
    let copy = copy_of(&mini, &made).await;
    within(
        Duration::from_secs(30),
        "the chat on studio-mini",
        || async {
            mini.try_call("session.copy", json!({ "session": made["id"] }))
                .await
                .is_ok_and(|i| i["chats"][0]["state"]["status"] == json!("done"))
        },
    )
    .await;
    drop(book);
    unreachable(&mini, &made).await;
    // studio-mini cannot write its account log for now.
    let log = mini.home.path().join("account.json");
    let aside = mini.home.path().join("account.json.aside");
    std::fs::rename(&log, &aside).unwrap();
    std::fs::create_dir(&log).unwrap();

    let refused = mini
        .try_call("session.continue_here", json!({ "session": made["id"] }))
        .await
        .unwrap_err();
    assert!(refused.starts_with("internal"), "{refused}");
    let own: Vec<Value> = mini.call("session.list", json!({})).await;
    assert!(own.iter().all(|s| s["id"] != made["id"]));

    std::fs::remove_dir(&log).unwrap();
    std::fs::rename(&aside, &log).unwrap();
    let continued: Value = mini
        .call("session.continue_here", json!({ "session": made["id"] }))
        .await;
    assert_eq!(continued["branch"], made["branch"]);
    assert_eq!(PathBuf::from(continued["path"].as_str().unwrap()), copy);
    let st: Value = mini
        .call("chat.state", json!({ "id": continued["terminals"][0] }))
        .await;
    assert_eq!(st["items"][0]["text"], json!("Fix the cart"));
}

#[tokio::test]
async fn a_member_that_lost_its_session_keeps_its_gap_and_follows_the_new_owner() {
    let origin = Origin::new();
    let (mini, mut book) = pair_with_agents(&origin).await;
    origin.add_to(&mini).await;
    let project = origin.add_to(&book).await;
    let made = session_with_a_turn(&book, &project).await;
    let agent = made["terminals"][0].clone();
    let copy = copy_of(&mini, &made).await;
    reads(&copy.join("src/cart.ts"), "b\n").await;
    within(
        Duration::from_secs(30),
        "the checkpoint on studio-mini",
        || async {
            mini.try_call("session.copy", json!({ "session": made["id"] }))
                .await
                .is_ok_and(|i| !i["checkpoint"].is_null())
        },
    )
    .await;

    // The MacBook goes away; meanwhile its worktree changes on its own.
    book.stop();
    std::fs::write(path_of(&made).join("src/cart.ts"), "while away\n").unwrap();
    unreachable(&mini, &made).await;
    let _: Value = mini
        .call("session.continue_here", json!({ "session": made["id"] }))
        .await;

    book.restart().await;
    let_go_of(&book, &made).await;
    // Its agent stopped, and what it did meanwhile is kept.
    let terminals: Vec<Value> = book.call("terminal.list", json!({})).await;
    assert!(terminals.iter().all(|t| t["id"] != agent));
    let kept: Vec<PathBuf> = std::fs::read_dir(book.home.path().join("sync-leftovers"))
        .unwrap()
        .map(|e| e.unwrap().path())
        .collect();
    // Only the changed file: the worktree itself stays where it is.
    assert_eq!(kept.len(), 1, "{kept:?}");
    assert_eq!(
        std::fs::read_to_string(kept[0].join("src/cart.ts")).unwrap(),
        "while away\n"
    );
    // That worktree is its live copy of the session studio-mini runs now
    // (X60): a git worktree still, with studio-mini's files.
    let worktree = path_of(&made);
    within(
        Duration::from_secs(30),
        "the worktree in sync as the MacBook's live copy",
        || async {
            let copies: Vec<Value> = book.call("sync.list", json!({})).await;
            copies.iter().any(|c| {
                c["session"] == made["id"]
                    && c["path"].as_str().map(PathBuf::from) == Some(worktree.clone())
                    && c["state"]["kind"] == json!("in_sync")
            })
        },
    )
    .await;
    assert_eq!(
        std::fs::read_to_string(worktree.join("src/cart.ts")).unwrap(),
        "b\n"
    );
    let status = std::process::Command::new("git")
        .args(["status", "--porcelain"])
        .current_dir(&worktree)
        .output()
        .unwrap();
    assert!(status.status.success(), "{}", String::from_utf8_lossy(&status.stderr));
}

#[tokio::test]
async fn a_lost_session_whose_worktree_is_on_another_branch_pauses_its_copy_and_leaves_its_files() {
    let origin = Origin::new();
    let (mini, mut book) = pair_with_agents(&origin).await;
    origin.add_to(&mini).await;
    let project = origin.add_to(&book).await;
    let made = session_with_a_turn(&book, &project).await;
    let worktree = path_of(&made);
    lost_while_away(&mini, &mut book, &made, || {
        git_in(&worktree, &["checkout", "-q", "-b", "elsewhere"]);
        std::fs::write(worktree.join("src/cart.ts"), "on elsewhere\n").unwrap();
    })
    .await;
    let reason = within_value(Duration::from_secs(30), "the copy paused", || async {
        let copies: Vec<Value> = book.call("sync.list", json!({})).await;
        let c = copies.into_iter().find(|c| c["session"] == made["id"])?;
        (c["state"]["kind"] == json!("paused")).then(|| c["state"]["reason"].as_str().unwrap_or("").to_string())
    })
    .await;
    assert!(reason.contains("elsewhere"), "{reason}");
    // Nothing of studio-mini's replaced what is there.
    assert_eq!(std::fs::read_to_string(worktree.join("src/cart.ts")).unwrap(), "on elsewhere\n");
}

#[tokio::test]
async fn a_lost_session_whose_worktree_has_commits_of_its_own_sends_them_to_the_new_owner() {
    let origin = Origin::new();
    let (mini, mut book) = pair_with_agents(&origin).await;
    origin.add_to(&mini).await;
    let project = origin.add_to(&book).await;
    let made = session_with_a_turn(&book, &project).await;
    let worktree = path_of(&made);
    lost_while_away(&mini, &mut book, &made, || {
        std::fs::write(worktree.join("src/mine.ts"), "committed while away\n").unwrap();
        git_in(&worktree, &["add", "-A"]);
        git_in(&worktree, &["-c", "user.email=t@moonlet.test", "-c", "user.name=t", "commit", "-qm", "while away"]);
        // And an edit not committed, to a file studio-mini changed too.
        std::fs::write(worktree.join("src/cart.ts"), "not committed\n").unwrap();
    })
    .await;
    // Its copy goes on in the worktree, in sync, with the commit and the
    // edit kept: the file both changed differs.
    within(Duration::from_secs(30), "the copy in sync", || async {
        let copies: Vec<Value> = book.call("sync.list", json!({})).await;
        copies.iter().any(|c| {
            c["session"] == made["id"] && c["path"].as_str().map(PathBuf::from) == Some(worktree.clone()) && c["state"]["kind"] == json!("in_sync")
        })
    })
    .await;
    let subject = |dir: &Path| git_out(dir, &["log", "-1", "--format=%s"]);
    assert_eq!(subject(&worktree), "while away");
    assert_eq!(std::fs::read_to_string(worktree.join("src/mine.ts")).unwrap(), "committed while away\n");
    assert_eq!(std::fs::read_to_string(worktree.join("src/cart.ts")).unwrap(), "not committed\n");
    // The commit reaches the session on studio-mini.
    let own: Vec<Value> = mini.call("session.list", json!({})).await;
    let there = PathBuf::from(own.iter().find(|s| s["id"] == made["id"]).unwrap()["path"].as_str().unwrap());
    within(Duration::from_secs(30), "the commit on studio-mini", || async { subject(&there) == "while away" }).await;
}

/// Runs git with `args` in `dir`, which must succeed.
fn git_in(dir: &Path, args: &[&str]) {
    git_out(dir, args);
}

/// What git with `args` in `dir` prints, trimmed; it must succeed.
fn git_out(dir: &Path, args: &[&str]) -> String {
    let out = std::process::Command::new("git").args(args).current_dir(dir).output().unwrap();
    assert!(out.status.success(), "git {args:?}: {}", String::from_utf8_lossy(&out.stderr));
    String::from_utf8_lossy(&out.stdout).trim().to_string()
}

/// The session continued on `mini` while `book` was away, with `book`
/// back and keeping a live copy of it.
async fn continued_and_back(origin: &Origin) -> (Daemon, Daemon, Value) {
    continued_and_back_with(origin, async |_, _| {}).await
}

/// [`continued_and_back`], with `prepare` run on the session's worktree
/// and the central host's copy of it before the MacBook stops.
async fn continued_and_back_with(
    origin: &Origin,
    prepare: impl AsyncFn(&Path, &Path),
) -> (Daemon, Daemon, Value) {
    let (mini, mut book) = pair_with_agents_as(origin, false).await;
    let made = continued_while_away(origin, &mini, &mut book, prepare).await;
    (mini, book, made)
}

/// [`continued_and_back`], the MacBook's link going through a [`Network`]
/// the test can cut.
async fn continued_and_back_through_a_network(origin: &Origin) -> (Daemon, Daemon, Value, Network) {
    let (mini, mut book, network) = pair_with_agents_through_a_network(origin).await;
    let made = continued_while_away(origin, &mini, &mut book, async |_, _| {}).await;
    (mini, book, made, network)
}

/// A session made on `book`, continued on `mini` while `book` was away,
/// with `book` back and keeping a live copy of it; `prepare` runs on the
/// session's worktree and the central host's copy of it before the
/// MacBook stops.
async fn continued_while_away(
    origin: &Origin,
    mini: &Daemon,
    book: &mut Daemon,
    prepare: impl AsyncFn(&Path, &Path),
) -> Value {
    origin.add_to(mini).await;
    let project = origin.add_to(book).await;
    let made = session_with_a_turn(book, &project).await;
    let copy = copy_of(mini, &made).await;
    prepare(&path_of(&made), &copy).await;
    within(
        Duration::from_secs(30),
        "the checkpoint on studio-mini",
        || async {
            mini.try_call("session.copy", json!({ "session": made["id"] }))
                .await
                .is_ok_and(|i| !i["checkpoint"].is_null())
        },
    )
    .await;
    book.stop();
    unreachable(mini, &made).await;
    let _: Value = mini
        .call("session.continue_here", json!({ "session": made["id"] }))
        .await;
    book.restart().await;
    // In sync, so studio-mini serves it: a copy with only its folder yet
    // is not one studio-mini knows.
    within(
        Duration::from_secs(30),
        "a live copy on the MacBook, in sync",
        || async {
            let copies: Vec<Value> = book.call("sync.list", json!({})).await;
            copies.iter().any(|c| {
                c["session"] == made["id"] && !c["path"].as_str().unwrap_or("").is_empty() && c["state"]["kind"] == json!("in_sync")
            })
        },
    )
    .await;
    made
}

#[tokio::test]
async fn a_session_the_central_host_runs_is_reachable_while_the_link_to_it_is_up() {
    let origin = Origin::new();
    let (mut mini, book, made) = continued_and_back(&origin).await;
    let owner = |list: Vec<Value>| list.into_iter().find(|s| s["id"] == made["id"]).map(|s| s["owner"].clone());

    // The central host is never linked to the MacBook as a worker: the
    // MacBook's link to it says.
    let link: Value = book.call("link.get", json!({})).await;
    assert_eq!(link["state"]["kind"], json!("connected"), "{link}");
    let listed = owner(with_copies(&book).await).expect("listed on the MacBook");
    assert_eq!(listed["reachable"], json!(true), "{listed}");
    assert!(listed.get("unreachable_since").is_none(), "{listed}");

    mini.stop();
    let away = within_value(Duration::from_secs(30), "studio-mini unreachable", || async {
        owner(with_copies(&book).await).filter(|o| o["reachable"] == json!(false))
    })
    .await;
    // Offline since the link went down, as the link says.
    let link: Value = book.call("link.get", json!({})).await;
    assert!(link["unreachable_since"].as_u64().is_some(), "{link}");
    assert_eq!(away["unreachable_since"], link["unreachable_since"], "{away} {link}");
}

#[tokio::test]
async fn a_message_typed_for_a_session_already_back_here_runs_here() {
    let origin = Origin::new();
    let (_mini, book, made) = continued_and_back(&origin).await;
    // Back here already, as when it came back by itself while the message
    // waited for studio-mini's turn to end (X73).
    let _: Value = book
        .call("session.bring", json!({ "session": made["id"] }))
        .await;
    let back: Value = book
        .call("session.bring", json!({ "session": made["id"], "message": "Then the tests" }))
        .await;
    assert_eq!(back["id"], made["id"]);
    within(Duration::from_secs(30), "the message on the MacBook", || async {
        agent_log(&book, "claude-user").contains("Then the tests")
    })
    .await;
}

#[tokio::test]
async fn typing_on_the_member_brings_the_session_back_from_the_central_host() {
    let origin = Origin::new();
    let (mini, book, made) = continued_and_back(&origin).await;

    let back: Value = book
        .call(
            "session.bring",
            json!({ "session": made["id"], "message": "Back here" }),
        )
        .await;
    assert_eq!(back["id"], made["id"]);
    assert_eq!(back["branch"], made["branch"]);
    // Git agrees: its worktree here is on the session's own branch.
    let on = std::process::Command::new("git")
        .args(["branch", "--show-current"])
        .current_dir(back["path"].as_str().unwrap())
        .output()
        .unwrap();
    assert_eq!(String::from_utf8_lossy(&on.stdout).trim(), "moonlet/fix-cart");
    let own: Vec<Value> = book.call("session.list", json!({})).await;
    assert!(own.iter().any(|s| s["id"] == made["id"]));
    // The agent resumes the conversation here and gets the message.
    within(
        Duration::from_secs(30),
        "the message on the MacBook",
        || async { agent_log(&book, "claude-user").contains("Back here") },
    )
    .await;
    assert!(agent_log(&book, "claude-args").contains(&format!("--resume {CONVERSATION}")));
    // studio-mini keeps a copy of it again, the MacBook's.
    within(
        Duration::from_secs(30),
        "a copy on studio-mini again",
        || async {
            let own: Vec<Value> = mini.call("session.list", json!({})).await;
            own.iter().all(|s| s["id"] != made["id"])
                && with_copies(&mini)
                    .await
                    .iter()
                    .any(|s| s["id"] == made["id"] && s["owner"]["worker"] == json!(BOOK))
        },
    )
    .await;
}

#[tokio::test]
async fn a_session_in_the_middle_of_a_turn_comes_back_only_when_asked_now() {
    let origin = Origin::new();
    let (mini, book, made) = continued_and_back(&origin).await;
    let own: Vec<Value> = mini.call("session.list", json!({})).await;
    let chat = own.iter().find(|s| s["id"] == made["id"]).unwrap()["terminals"][0].clone();
    let _: Value = mini
        .call("chat.send", json!({ "id": chat, "text": "HOLD there" }))
        .await;
    within(
        Duration::from_secs(30),
        "a turn running on studio-mini",
        || async {
            let st: Value = mini.call("chat.state", json!({ "id": chat })).await;
            st["status"] == json!("working")
        },
    )
    .await;

    let busy = book
        .try_call("session.bring", json!({ "session": made["id"] }))
        .await
        .unwrap_err();
    assert!(busy.starts_with("busy"), "{busy}");
    let back: Value = book
        .call(
            "session.bring",
            json!({ "session": made["id"], "now": true }),
        )
        .await;
    assert_eq!(back["id"], made["id"]);
}

/// X60: studio-mini reads the session's files for an update as the
/// MacBook's link drops, and only then asks for it on the connection that
/// ended. Nobody can answer, so that ends at once: the bring after the
/// MacBook linked again doesn't wait ten minutes for it.
#[tokio::test]
async fn a_bring_does_not_wait_for_an_update_begun_on_a_link_that_ended() {
    let origin = Origin::new();
    let (mini, book, made, network) = continued_and_back_through_a_network(&origin).await;
    let there = path_of(&session_on(&mini, &made).await);
    let gate = tempfile::tempdir().unwrap();
    let (started, go) = (gate.path().join("started"), gate.path().join("go"));
    // studio-mini's read of this file waits for `go`.
    let wait = format!("touch '{}'; n=0; while [ ! -e '{}' ] && [ $n -lt 600 ]; do sleep 0.1; n=$((n+1)); done; cat", started.display(), go.display());
    git(&there, &["config", "filter.gate.clean", &wait]);
    std::fs::write(there.join(".gitattributes"), "*.gate filter=gate\n").unwrap();
    std::fs::write(there.join("notes.gate"), "notes\n").unwrap();
    within(Duration::from_secs(30), "the update begun", || async { started.exists() }).await;

    let links = network.links();
    network.lose("session.take");
    let refused = book.try_call("session.bring", json!({ "session": made["id"] })).await;
    assert!(refused.is_err(), "brought over a lost link: {refused:?}");
    within(Duration::from_secs(30), "the MacBook linked again", || async {
        let linked: Vec<Value> = mini.call("worker.list", json!({})).await;
        network.links() > links && linked.iter().any(|w| w["id"] == json!(BOOK))
    })
    .await;
    std::fs::write(&go, "").unwrap();

    let brought = tokio::time::timeout(Duration::from_secs(60), book.try_call("session.bring", json!({ "session": made["id"] }))).await;
    assert!(matches!(brought, Ok(Ok(_))), "the bring over the new link: {brought:?}");
    assert_eq!(std::fs::read_to_string(path_of(&made).join("notes.gate")).unwrap(), "notes\n");
}

/// Makes git on `worktree`'s repository wait, as a move renames `branch`
/// away, until the test writes the returned `go`; the returned `started`
/// appears once it waits. The hook waits on the rename deleting the old
/// name, the one step every git runs as a transaction; git before 2.46
/// writes the new name and HEAD outside one.
fn gate_the_rename(worktree: &Path, branch: &str) -> (tempfile::TempDir, PathBuf, PathBuf) {
    let common = std::process::Command::new("git")
        .args(["rev-parse", "--path-format=absolute", "--git-common-dir"])
        .current_dir(worktree)
        .output()
        .unwrap();
    let hooks = PathBuf::from(String::from_utf8_lossy(&common.stdout).trim()).join("hooks");
    std::fs::create_dir_all(&hooks).unwrap();
    let gate = tempfile::tempdir().unwrap();
    let (started, go) = (gate.path().join("started"), gate.path().join("go"));
    let hook = hooks.join("reference-transaction");
    std::fs::write(
        &hook,
        format!(
            "#!/bin/sh\n[ \"$1\" = prepared ] || exit 0\ngrep -qE ' 0{{40}} refs/heads/{branch}$' || exit 0\n[ -e '{s}' ] && exit 0\ntouch '{s}'\nn=0\nwhile [ ! -e '{g}' ] && [ $n -lt 300 ]; do sleep 0.1; n=$((n+1)); done\n",
            s = started.display(),
            g = go.display()
        ),
    )
    .unwrap();
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&hook, std::fs::Permissions::from_mode(0o755)).unwrap();
    }
    (gate, started, go)
}

#[tokio::test]
async fn a_session_brought_back_has_the_central_hosts_last_files() {
    let origin = Origin::new();
    let (mini, book, made) = continued_and_back(&origin).await;
    let own: Vec<Value> = mini.call("session.list", json!({})).await;
    let there = PathBuf::from(own.iter().find(|s| s["id"] == made["id"]).unwrap()["path"].as_str().unwrap());
    // The move waits a moment on studio-mini, and its last file is written
    // just then, as an agent's last edit lands while its turn ends.
    let copies: Vec<Value> = book.call("sync.list", json!({})).await;
    let here = PathBuf::from(copies.iter().find(|c| c["session"] == made["id"]).unwrap()["path"].as_str().unwrap());
    let (_gate, started, go) = gate_the_rename(&there, "moonlet/fix-cart");
    let (brought, ()) = tokio::join!(
        book.try_call("session.bring", json!({ "session": made["id"] })),
        async {
            within(Duration::from_secs(30), "the move under way", || async {
                started.exists()
            })
            .await;
            std::fs::write(there.join("src/late.ts"), "late\n").unwrap();
            // And one changed in the MacBook's copy meanwhile.
            std::fs::write(here.join("src/mine.ts"), "mine\n").unwrap();
            // For as long as studio-mini takes to send a change.
            tokio::time::sleep(Duration::from_secs(3)).await;
            std::fs::write(&go, "").unwrap();
        }
    );
    let brought = brought.unwrap();
    assert_eq!(
        std::fs::read_to_string(path_of(&brought).join("src/late.ts")).ok().as_deref(),
        Some("late\n"),
        "the brought worktree lacks studio-mini's last file"
    );
    assert_eq!(
        std::fs::read_to_string(path_of(&brought).join("src/mine.ts")).ok().as_deref(),
        Some("mine\n"),
        "the MacBook's own change in its copy is gone"
    );
}

/// Makes git in `dir`'s repository run `script` each time it writes an index
/// whose path matches `index`. `*moonlet-sync-tmp*` is moonlet working out
/// which files a copy should have, after it read the ones there.
fn when_git_writes(dir: &Path, index: &str, script: &str) {
    use std::os::unix::fs::PermissionsExt;
    let hooks = PathBuf::from(git_out(dir, &["rev-parse", "--path-format=absolute", "--git-common-dir"])).join("hooks");
    std::fs::create_dir_all(&hooks).unwrap();
    let hook = hooks.join("post-index-change");
    std::fs::write(&hook, format!("#!/bin/sh\ncase \"$GIT_INDEX_FILE\" in {index}) ;; *) exit 0 ;; esac\n{script}\n")).unwrap();
    std::fs::set_permissions(&hook, std::fs::Permissions::from_mode(0o755)).unwrap();
}

/// What happens in the copy `here` between moonlet's read of its files and
/// its write: once, `mine.ts` is saved again, `new.ts` is made and
/// `cart.ts` deleted; and an agent writes `busy.ts` over and over.
fn edited_meanwhile(here: &Path, state: &Path) {
    when_git_writes(
        here,
        "*moonlet-sync-tmp*",
        &format!(
            "cd '{h}/src' && echo x >> '{s}/busy' && printf 'agent %s\\n' $(wc -l < '{s}/busy') > busy.ts\n[ -e '{s}/once' ] && exit 0\ntouch '{s}/once'\nprintf 'second, longer\\n' > mine.ts\nprintf 'new\\n' > new.ts\nrm cart.ts",
            h = here.display(),
            s = state.display()
        ),
    );
}

/// The copy after [`edited_meanwhile`]: all of it is there, beside
/// studio-mini's `late.ts`.
fn nothing_lost(here: &Path, state: &Path) {
    let read = |name: &str| std::fs::read_to_string(here.join("src").join(name)).ok();
    let writes = std::fs::read_to_string(state.join("busy")).unwrap().lines().count();
    assert_eq!(read("mine.ts").as_deref(), Some("second, longer\n"), "the file saved again");
    assert_eq!(read("new.ts").as_deref(), Some("new\n"), "the new file");
    assert_eq!(read("cart.ts"), None, "the deleted file");
    assert_eq!(read("busy.ts"), Some(format!("agent {writes}\n")), "the file an agent keeps writing");
    assert_eq!(read("late.ts").as_deref(), Some("late\n"), "studio-mini's file");
}

/// As many files as an edit each time moonlet works out a copy's files can
/// change, in every try it makes.
const MANY: usize = 100;

fn write_many(dir: &Path, text: &str) {
    for n in 1..=MANY {
        std::fs::write(dir.join(format!("src/f{n}.ts")), text).unwrap();
    }
}

/// Each time moonlet works out the files of the copy `here`, one more of the
/// [`write_many`] files is edited there, until `state/stop` is there.
fn edited_without_end(here: &Path, state: &Path) {
    when_git_writes(
        here,
        "*moonlet-sync-tmp*",
        &format!(
            "[ -e '{s}/stop' ] && exit 0\necho x >> '{s}/n'\nprintf 'edited here\\n' > '{h}/src/f'$(($(wc -l < '{s}/n')))'.ts'",
            h = here.display(),
            s = state.display()
        ),
    );
}

/// The copy after [`edited_without_end`]: every edit is there; with
/// `rest`, the other files hold it. Gives how many were edited.
fn every_edit_is_there(here: &Path, state: &Path, rest: Option<&str>) -> usize {
    let edits = std::fs::read_to_string(state.join("n")).unwrap().lines().count();
    assert!(edits < MANY, "{edits} edits");
    for n in 1..=MANY {
        let is = std::fs::read_to_string(here.join(format!("src/f{n}.ts"))).unwrap();
        if n <= edits {
            assert_eq!(is, "edited here\n", "f{n}.ts of {edits} edited");
        } else if let Some(rest) = rest {
            assert_eq!(is, rest, "f{n}.ts");
        }
    }
    edits
}

/// Whether `d` keeps a live copy of session `made`, in sync.
async fn in_sync(d: &Daemon, made: &Value) -> bool {
    let copies: Vec<Value> = d.call("sync.list", json!({})).await;
    copies.iter().any(|c| c["session"] == made["id"] && c["state"]["kind"] == json!("in_sync"))
}

/// The worktree of session `made` on studio-mini, which runs it, and its
/// live copy on the MacBook.
async fn there_and_here(mini: &Daemon, book: &Daemon, made: &Value) -> (PathBuf, PathBuf) {
    let own: Vec<Value> = mini.call("session.list", json!({})).await;
    let copies: Vec<Value> = book.call("sync.list", json!({})).await;
    let path = |v: &Value| PathBuf::from(v["path"].as_str().unwrap());
    (path(own.iter().find(|s| s["id"] == made["id"]).unwrap()), path(copies.iter().find(|c| c["session"] == made["id"]).unwrap()))
}

/// X73: what is saved, made or deleted in the MacBook's copy while a bring
/// writes studio-mini's last files into it is kept.
#[tokio::test]
async fn edits_in_the_copy_while_a_bring_writes_its_files_are_kept() {
    let origin = Origin::new();
    let (mini, book, made) = continued_and_back(&origin).await;
    let (there, here) = there_and_here(&mini, &book, &made).await;
    let state = tempfile::tempdir().unwrap();
    let (_gate, started, go) = gate_the_rename(&there, "moonlet/fix-cart");
    let (brought, ()) = tokio::join!(book.try_call("session.bring", json!({ "session": made["id"] })), async {
        within(Duration::from_secs(30), "the move under way", || async { started.exists() }).await;
        std::fs::write(there.join("src/late.ts"), "late\n").unwrap();
        std::fs::write(there.join("src/busy.ts"), "on studio-mini\n").unwrap();
        std::fs::write(here.join("src/mine.ts"), "first\n").unwrap();
        edited_meanwhile(&here, state.path());
        std::fs::write(&go, "").unwrap();
    });
    nothing_lost(&path_of(&brought.unwrap()), state.path());
}

/// X73: a copy that changes on every try stops the bring, which says so.
/// The session goes on on studio-mini, no edit is lost, and a bring once
/// the copy is quiet takes it.
#[tokio::test]
async fn a_bring_whose_copy_keeps_changing_says_so_and_works_once_it_is_quiet() {
    let origin = Origin::new();
    let (mini, book, made) = continued_and_back(&origin).await;
    let (there, here) = there_and_here(&mini, &book, &made).await;
    write_many(&there, "as it was\n");
    within(Duration::from_secs(30), "the files in the copy", || async { here.join(format!("src/f{MANY}.ts")).exists() }).await;
    within(Duration::from_secs(30), "the copy in sync", || async { in_sync(&book, &made).await }).await;
    let state = tempfile::tempdir().unwrap();
    let (_gate, started, go) = gate_the_rename(&there, "moonlet/fix-cart");
    let (brought, ()) = tokio::join!(book.try_call("session.bring", json!({ "session": made["id"] })), async {
        within(Duration::from_secs(30), "the move under way", || async { started.exists() }).await;
        write_many(&there, "from studio-mini\n");
        std::fs::write(here.join("src/mine.ts"), "mine\n").unwrap();
        edited_without_end(&here, state.path());
        std::fs::write(&go, "").unwrap();
    });
    let refused = brought.expect_err("the copy changed on every try");
    assert!(refused.contains("kept changing"), "{refused}");
    every_edit_is_there(&here, state.path(), None);
    // studio-mini runs the session, and the MacBook doesn't.
    let runs = async |d: &Daemon| {
        let own: Vec<Value> = d.call("session.list", json!({})).await;
        own.iter().any(|s| s["id"] == made["id"])
    };
    assert!(runs(&mini).await, "studio-mini let it go");
    assert!(!runs(&book).await, "the MacBook took it");

    std::fs::write(state.path().join("stop"), "").unwrap();
    let back: Value = book.call("session.bring", json!({ "session": made["id"] })).await;
    every_edit_is_there(&path_of(&back), state.path(), Some("from studio-mini\n"));
    assert_eq!(std::fs::read_to_string(path_of(&back).join("src/mine.ts")).unwrap(), "mine\n");
    assert!(runs(&book).await && !runs(&mini).await);
}

/// X73: a file changed before the MacBook looked at a lost session's files
/// and saved again after it is the MacBook's change alone, so studio-mini
/// gets it. One studio-mini changed too differs, and each keeps its own.
#[tokio::test]
async fn a_file_saved_before_and_after_a_lost_sessions_gap_was_kept_differs_only_if_both_changed_it() {
    let origin = Origin::new();
    let (mini, mut book) = pair_with_agents(&origin).await;
    origin.add_to(&mini).await;
    let project = origin.add_to(&book).await;
    let made = session_with_a_turn(&book, &project).await;
    let here = path_of(&made);
    std::fs::write(here.join("src/changed.ts"), "sent\n").unwrap();
    std::fs::write(here.join("src/both.ts"), "sent\n").unwrap();
    let copy = copy_of(&mini, &made).await;
    reads(&copy.join("src/changed.ts"), "sent\n").await;
    reads(&copy.join("src/both.ts"), "sent\n").await;
    let state = tempfile::tempdir().unwrap();
    let leftovers = book.home.path().join("sync-leftovers");
    // Git reads by name: these before the gate, so the look has them as they
    // were.
    let script = at_each_look(&leftovers, state.path(), "for f in added changed both; do echo again $n > $f.ts; done");
    lost_while_away_then(
        &mini,
        &mut book,
        &made,
        || {
            for name in ["added.ts", "changed.ts", "both.ts"] {
                std::fs::write(here.join("src").join(name), "while away\n").unwrap();
            }
            when_git_reads_the_gate(&here, state.path(), &script);
        },
        |there| std::fs::write(there.join("src/both.ts"), "from studio-mini\n").unwrap(),
    )
    .await;
    within(Duration::from_secs(30), "the worktree in sync as a copy", || async { in_sync(&book, &made).await }).await;
    let (there, _) = there_and_here(&mini, &book, &made).await;
    let n = std::fs::read_to_string(state.path().join("n")).unwrap().lines().count();
    let read = |dir: &Path| ["added.ts", "changed.ts", "both.ts"].map(|name| std::fs::read_to_string(dir.join("src").join(name)).unwrap_or_default());
    let again = format!("again {n}\n");
    let copy = async || {
        let copies: Vec<Value> = book.call("sync.list", json!({})).await;
        copies.into_iter().find(|c| c["session"] == made["id"]).unwrap()
    };
    // The next round takes them there.
    for _ in 0..100 {
        if read(&there)[..2] == [again.clone(), again.clone()] {
            break;
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    assert_eq!(read(&there), [again.clone(), again.clone(), "from studio-mini\n".into()], "{}", copy().await);
    assert_eq!(read(&here), [again.clone(), again.clone(), again]);
    assert_eq!(copy().await["differs"], json!(["src/both.ts"]));
}

/// studio-max, a central host the MacBook isn't linked to yet, with the
/// project.
async fn studio_max(origin: &Origin) -> (Daemon, String) {
    let scratch = tempfile::tempdir().unwrap();
    let env = agent_env(scratch.path(), Some(origin));
    let env: Vec<(&str, &str)> = env.iter().map(|(k, v)| (k.as_str(), v.as_str())).collect();
    let named = json!({ "central": null, "worker": { "id": MAX, "name": "studio-max", "enabled": false } });
    let mut max = central_prepared(|home| std::fs::write(home.join("link.json"), named.to_string()).unwrap(), &env).await;
    max.0.also.push(std::sync::Arc::new(scratch));
    origin.add_to(&max.0).await;
    max
}

/// Links the MacBook to `mini` again, its earlier pairing there removed
/// first (X41).
async fn pair_again(book: &Daemon, mini: &Daemon, addr: &str) {
    let status: Value = mini.call("mobile.status", json!({})).await;
    for d in status["devices"].as_array().unwrap() {
        let _: Value = mini.call("mobile.revoke", json!({ "id": d["id"] })).await;
    }
    link(book, mini, addr).await;
}

/// A session of the MacBook's on studio-mini, then the MacBook linked to
/// studio-max, and only that one has `late.ts` and the last `early.ts`.
/// Gives studio-mini with its address, studio-max, the MacBook and the
/// session.
async fn changed_on_studio_max(origin: &Origin) -> (Daemon, String, Daemon, Daemon, Value) {
    let (mini, addr, book) = agents_not_linked(origin, true).await;
    link(&book, &mini, &addr).await;
    origin.add_to(&mini).await;
    let project = origin.add_to(&book).await;
    let made = session_with_a_turn(&book, &project).await;
    let here = path_of(&made);
    std::fs::write(here.join("src/early.ts"), "for studio-mini\n").unwrap();
    reads(&copy_of(&mini, &made).await.join("src/early.ts"), "for studio-mini\n").await;
    within(Duration::from_secs(30), "the checkpoint on studio-mini", || async {
        mini.try_call("session.copy", json!({ "session": made["id"] })).await.is_ok_and(|i| !i["checkpoint"].is_null())
    })
    .await;

    let (max, max_addr) = studio_max(origin).await;
    link(&book, &max, &max_addr).await;
    std::fs::write(here.join("src/late.ts"), "for studio-max\n").unwrap();
    std::fs::write(here.join("src/early.ts"), "for studio-max\n").unwrap();
    let copy = copy_of(&max, &made).await;
    reads(&copy.join("src/late.ts"), "for studio-max\n").await;
    reads(&copy.join("src/early.ts"), "for studio-max\n").await;
    // The MacBook notes what it sent only once it was answered: stopped
    // before, it would know of neither file.
    let blob = git_out(&here, &["hash-object", "src/late.ts"]);
    within(Duration::from_secs(30), "the MacBook's note of both files sent", || async {
        let kept = std::fs::read(book.home.path().join("session-copies.json")).unwrap_or_default();
        let kept: Value = serde_json::from_slice(&kept).unwrap_or_default();
        let tree = kept["sent"][made["id"].as_str().unwrap()]["tree"].as_str();
        tree.is_some_and(|t| git_out(&here, &["ls-tree", "-r", t, "src/"]).matches(&blob).count() == 2)
    })
    .await;
    (mini, addr, max, book, made)
}

/// studio-mini, to which the MacBook is away, goes on with session `made`
/// from the copy it has.
async fn goes_on_there(mini: &Daemon, made: &Value) {
    unreachable(mini, made).await;
    let _: Value = mini.call("session.continue_here", json!({ "session": made["id"] })).await;
}

/// Once session `made`, lost, is a copy in sync: that what only studio-max
/// got is in leftovers, and the worktree has studio-mini's files.
async fn assert_set_aside(book: &Daemon, made: &Value) {
    within(Duration::from_secs(30), "the worktree in sync as a copy", || async { in_sync(book, made).await }).await;
    let here = path_of(made);
    let kept = named(&book.home.path().join("sync-leftovers"), "fix-cart");
    let read = |dir: &Path, name: &str| std::fs::read_to_string(dir.join("src").join(name)).ok();
    let found = |name: &str| (read(&here, name), kept.iter().find_map(|k| read(k, name)));
    let some = |text: &str| Some(text.to_string());
    // Each in the worktree, and in leftovers.
    assert_eq!(
        [found("late.ts"), found("early.ts")],
        [(None, some("for studio-max\n")), (some("for studio-mini\n"), some("for studio-max\n"))]
    );
}

/// The MacBook's `session-copies.json`, the MacBook stopped, as 0.2.21 wrote
/// it: what was sent of `made` doesn't say to which central host.
fn as_before_the_update(home: &Path, made: &Value) {
    let file = home.join("session-copies.json");
    let mut kept: Value = serde_json::from_str(&std::fs::read_to_string(&file).unwrap()).unwrap();
    let sent = kept["sent"][made["id"].as_str().unwrap()].as_object_mut().unwrap();
    sent.retain(|name, _| ["tree", "head", "branch"].contains(&name.as_str()));
    assert_eq!(sent.len(), 3);
    std::fs::write(&file, kept.to_string()).unwrap();
}

/// X73: the MacBook links to another central host, studio-max, and only that
/// one gets a file made then. Meanwhile studio-mini goes on with the session
/// from the copy it still has. Back with studio-mini, the MacBook has lost
/// the session, and the file studio-mini never got is kept.
#[tokio::test]
async fn a_file_only_another_central_host_got_is_kept_when_the_one_before_took_the_session() {
    let origin = Origin::new();
    let (mini, addr, _max, book, made) = changed_on_studio_max(&origin).await;
    goes_on_there(&mini, &made).await;
    pair_again(&book, &mini, &addr).await;
    assert_set_aside(&book, &made).await;
}

/// X73: the same, with a commit made while studio-max was the central host:
/// the worktree keeps the commit's file, and studio-mini gets both.
#[tokio::test]
async fn a_commit_only_another_central_host_got_keeps_its_files_when_the_session_is_lost() {
    let origin = Origin::new();
    let (mini, addr, _max, book, made) = changed_on_studio_max(&origin).await;
    let here = path_of(&made);
    std::fs::write(here.join("src/mine.ts"), "committed\n").unwrap();
    git_in(&here, &["add", "src/mine.ts"]);
    git_in(&here, &["-c", "user.email=t@moonlet.test", "-c", "user.name=t", "commit", "-qm", "mine"]);
    goes_on_there(&mini, &made).await;
    pair_again(&book, &mini, &addr).await;
    within(Duration::from_secs(30), "the worktree in sync as a copy", || async { in_sync(&book, &made).await }).await;
    let (there, _) = there_and_here(&mini, &book, &made).await;
    within(Duration::from_secs(30), "the commit on studio-mini", || async { git_out(&there, &["log", "-1", "--format=%s"]) == "mine" }).await;
    let read = |dir: &Path| std::fs::read_to_string(dir.join("src/mine.ts")).ok();
    assert_eq!((read(&here).as_deref(), read(&there).as_deref()), (Some("committed\n"), Some("committed\n")));
}

/// X73: the same, all sent before an update: what was sent counts as sent to
/// studio-max, which the MacBook was linked to as it first started after.
/// studio-max is off by then, so nothing is sent again.
#[tokio::test]
async fn a_file_only_another_central_host_got_before_an_update_is_kept_too() {
    let origin = Origin::new();
    let (mini, addr, mut max, mut book, made) = changed_on_studio_max(&origin).await;
    goes_on_there(&mini, &made).await;
    max.stop();
    book.stop();
    as_before_the_update(book.home.path(), &made);
    book.restart().await;
    pair_again(&book, &mini, &addr).await;
    assert_set_aside(&book, &made).await;
}

/// X73: the same, the MacBook started once more before it links back, and
/// again once it has, before it could let go of the session: a file it can't
/// read keeps it from that.
#[tokio::test]
async fn what_was_sent_before_an_update_keeps_its_central_host_through_restarts() {
    use std::os::unix::fs::PermissionsExt;
    let origin = Origin::new();
    let (mini, addr, mut max, mut book, made) = changed_on_studio_max(&origin).await;
    goes_on_there(&mini, &made).await;
    max.stop();
    book.stop();
    as_before_the_update(book.home.path(), &made);
    let locked = path_of(&made).join("src/locked.ts");
    let mode = |m: u32| std::fs::set_permissions(&locked, std::fs::Permissions::from_mode(m)).unwrap();
    std::fs::write(&locked, "locked\n").unwrap();
    mode(0o000);
    book.restart().await;
    book.restart().await;
    pair_again(&book, &mini, &addr).await;
    within(Duration::from_secs(30), "the session lost to studio-mini, not let go of yet", || async {
        let info: Value = book.call("account.get", json!({})).await;
        let log = std::fs::read_to_string(book.home.path().join("logs/moonletd.log")).unwrap();
        info["account"] == MINI && log.contains("cannot keep what was done here meanwhile")
    })
    .await;
    book.restart().await;
    mode(0o644);
    assert_set_aside(&book, &made).await;
}

/// X73: what was sent before an update, and the MacBook linked back to
/// studio-mini with nobody going on with the session: nothing is set aside.
#[tokio::test]
async fn a_session_nobody_took_stays_as_it_is_after_an_update_and_a_change_of_central_host() {
    let origin = Origin::new();
    let (mini, addr, mut max, mut book, made) = changed_on_studio_max(&origin).await;
    max.stop();
    book.stop();
    as_before_the_update(book.home.path(), &made);
    book.restart().await;
    pair_again(&book, &mini, &addr).await;
    reads(&copy_of(&mini, &made).await.join("src/late.ts"), "for studio-max\n").await;
    let own: Vec<Value> = book.call("session.list", json!({})).await;
    assert!(own.iter().any(|s| s["id"] == made["id"]), "no longer the MacBook's own");
    let read = |name: &str| std::fs::read_to_string(path_of(&made).join("src").join(name)).unwrap();
    assert_eq!([read("early.ts"), read("late.ts")], ["for studio-max\n", "for studio-max\n"]);
    assert_eq!(named(&book.home.path().join("sync-leftovers"), ""), Vec::<PathBuf>::new());
}

/// X73: `session-copies.json` as 0.2.21 wrote it doesn't say which central
/// host was sent what. A session lost right after the update sets aside only
/// what studio-mini never got.
#[tokio::test]
async fn a_session_lost_right_after_an_update_sets_aside_only_what_was_never_sent() {
    let origin = Origin::new();
    let (mini, mut book) = pair_with_agents(&origin).await;
    origin.add_to(&mini).await;
    let project = origin.add_to(&book).await;
    let made = session_with_a_turn(&book, &project).await;
    let here = path_of(&made);
    std::fs::write(here.join("src/sent.ts"), "sent\n").unwrap();
    reads(&copy_of(&mini, &made).await.join("src/sent.ts"), "sent\n").await;

    let home = book.home.path().to_path_buf();
    lost_while_away(&mini, &mut book, &made, || {
        as_before_the_update(&home, &made);
        std::fs::write(here.join("src/away.ts"), "while away\n").unwrap();
    })
    .await;
    let_go_of(&book, &made).await;
    let kept = self::named(&book.home.path().join("sync-leftovers"), "fix-cart");
    assert_eq!(kept.len(), 1, "{kept:?}");
    let mut files: Vec<_> = std::fs::read_dir(kept[0].join("src")).unwrap().map(|e| e.unwrap().file_name().into_string().unwrap()).collect();
    files.sort();
    assert_eq!(files, ["away.ts"]);
}

/// X73: linked to another central host and back, with nobody going on with
/// the session elsewhere, the MacBook keeps it with its files as they are.
#[tokio::test]
async fn a_change_of_central_host_and_back_leaves_a_session_nobody_took_as_it_is() {
    let origin = Origin::new();
    let (mini, addr, book) = agents_not_linked(&origin, true).await;
    link(&book, &mini, &addr).await;
    origin.add_to(&mini).await;
    let project = origin.add_to(&book).await;
    let made = session_with_a_turn(&book, &project).await;
    let here = path_of(&made);
    std::fs::write(here.join("src/early.ts"), "for studio-mini\n").unwrap();
    let at_mini = copy_of(&mini, &made).await;
    reads(&at_mini.join("src/early.ts"), "for studio-mini\n").await;

    let (max, max_addr) = studio_max(&origin).await;
    link(&book, &max, &max_addr).await;
    std::fs::write(here.join("src/late.ts"), "for studio-max\n").unwrap();
    reads(&copy_of(&max, &made).await.join("src/late.ts"), "for studio-max\n").await;

    pair_again(&book, &mini, &addr).await;
    reads(&at_mini.join("src/late.ts"), "for studio-max\n").await;
    let own: Vec<Value> = book.call("session.list", json!({})).await;
    assert!(own.iter().any(|s| s["id"] == made["id"]), "no longer the MacBook's own");
    let read = |name: &str| std::fs::read_to_string(here.join("src").join(name)).unwrap();
    assert_eq!([read("early.ts"), read("late.ts")], ["for studio-mini\n", "for studio-max\n"]);
    assert_eq!(self::named(&book.home.path().join("sync-leftovers"), ""), Vec::<PathBuf>::new());
}

/// For [`when_git_reads_the_gate`]: `edit`, with `$n` counting from 1, each
/// time git has listed the files, until `leftovers` is there. The MacBook
/// looks before it hears that the session is lost, too; the last time is the
/// look the leftovers are from. How often is the lines of `state/n`.
fn at_each_look(leftovers: &Path, state: &Path, edit: &str) -> String {
    format!(
        "[ -e '{l}' ] || {{ echo x >> '{s}/n'; n=$(($(wc -l < '{s}/n'))); echo x >> gate.ts; {edit}; }}",
        l = leftovers.display(),
        s = state.display()
    )
}

/// X73: what the MacBook changed before it looked at a lost session's files
/// goes to leftovers. What is saved, made or deleted there after that look
/// keeps its version, also while the worktree isn't a copy yet.
#[tokio::test]
async fn edits_right_after_a_lost_sessions_gap_was_kept_stay_in_its_worktree() {
    let origin = Origin::new();
    let (mini, mut book) = pair_with_agents(&origin).await;
    origin.add_to(&mini).await;
    let project = origin.add_to(&book).await;
    let made = session_with_a_turn(&book, &project).await;
    let here = path_of(&made);
    for i in 1..=9 {
        std::fs::write(here.join(format!("src/mine{i}.ts")), "sent\n").unwrap();
        std::fs::write(here.join(format!("src/old{i}.ts")), "sent\n").unwrap();
    }
    let copy = copy_of(&mini, &made).await;
    for i in 1..=9 {
        reads(&copy.join(format!("src/mine{i}.ts")), "sent\n").await;
        reads(&copy.join(format!("src/old{i}.ts")), "sent\n").await;
    }
    let state = tempfile::tempdir().unwrap();
    let leftovers = book.home.path().join("sync-leftovers");
    // A file saved, one made and one deleted.
    let script = at_each_look(&leftovers, state.path(), "echo after > mine$n.ts; echo after > new$n.ts; rm old$n.ts");
    lost_while_away_then(
        &mini,
        &mut book,
        &made,
        || {
            std::fs::write(here.join("src/before.ts"), "before\n").unwrap();
            when_git_reads_the_gate(&here, state.path(), &script);
        },
        |there| std::fs::write(there.join("src/late.ts"), "late\n").unwrap(),
    )
    .await;
    within(Duration::from_secs(30), "the worktree in sync as a copy", || async { in_sync(&book, &made).await }).await;
    let n = std::fs::read_to_string(state.path().join("n")).unwrap().lines().count();
    let kept = named(&leftovers, "fix-cart");
    assert_eq!(kept.len(), 1, "{kept:?}");
    let read = |dir: &Path, name: &str| std::fs::read_to_string(dir.join("src").join(name)).ok();
    // Each in the worktree, and in leftovers.
    let both = |name: String| (read(&here, &name), read(&kept[0], &name));
    let some = |text: &str| Some(text.to_string());
    assert_eq!((both("before.ts".into()), both("late.ts".into())), ((None, some("before\n")), (some("late\n"), None)));
    assert_eq!(
        [both(format!("mine{n}.ts")), both(format!("new{n}.ts")), both(format!("old{n}.ts"))],
        [(some("after\n"), None), (some("after\n"), None), (None, None)],
        "look {n}"
    );
    // They are the copy's own changes, so studio-mini gets them.
    let (there, _) = there_and_here(&mini, &book, &made).await;
    within(Duration::from_secs(30), "the edits on studio-mini", || async {
        read(&there, &format!("mine{n}.ts")) == some("after\n") && read(&there, &format!("new{n}.ts")) == some("after\n") && read(&there, &format!("old{n}.ts")).is_none()
    })
    .await;
}

/// Makes git run `script` in the copy `here` as it reads `src/gate.ts` for a
/// snapshot: after it listed the files, before it reads the ones that come
/// later by name.
fn when_git_reads_the_gate(here: &Path, state: &Path, script: &str) {
    let filter = state.join("filter.sh");
    std::fs::write(&filter, format!("cd '{}/src' && {{\n{script}\n}}\nexec cat\n", here.display())).unwrap();
    let common = PathBuf::from(git_out(here, &["rev-parse", "--path-format=absolute", "--git-common-dir"]));
    std::fs::create_dir_all(common.join("info")).unwrap();
    std::fs::write(common.join("info/attributes"), "src/gate.ts filter=gate\n").unwrap();
    git_out(here, &["config", "filter.gate.clean", &format!("sh '{}'", filter.display())]);
    std::fs::write(here.join("src/gate.ts"), "gate\n").unwrap();
}

/// X73: a file deleted in the copy after git listed it and before git read
/// it is a change of the copy like any other: the bring succeeds.
#[tokio::test]
async fn a_file_deleted_while_a_bring_reads_the_copy_does_not_stop_it() {
    let origin = Origin::new();
    let (mini, book, made) = continued_and_back(&origin).await;
    let (there, here) = there_and_here(&mini, &book, &made).await;
    let state = tempfile::tempdir().unwrap();
    let once = state.path().join("once");
    let (_gate, started, go) = gate_the_rename(&there, "moonlet/fix-cart");
    let (brought, ()) = tokio::join!(book.try_call("session.bring", json!({ "session": made["id"] })), async {
        within(Duration::from_secs(30), "the move under way", || async { started.exists() }).await;
        std::fs::write(there.join("src/late.ts"), "late\n").unwrap();
        std::fs::write(here.join("src/mine.ts"), "mine\n").unwrap();
        std::fs::write(here.join("src/gone.ts"), "gone\n").unwrap();
        when_git_reads_the_gate(&here, state.path(), &format!("[ -e '{o}' ] || {{ rm gone.ts; touch '{o}'; }}", o = once.display()));
        std::fs::write(&go, "").unwrap();
    });
    let back = path_of(&brought.unwrap());
    let read = |name: &str| std::fs::read_to_string(back.join("src").join(name)).ok();
    assert!(once.exists(), "nothing was deleted");
    assert_eq!(
        (read("gone.ts"), read("mine.ts").as_deref(), read("late.ts").as_deref()),
        (None, Some("mine\n"), Some("late\n"))
    );
}

/// X73: files that go on every try stop the bring with the words of a copy
/// that keeps changing, not git's. A file that cannot be read says so. Once
/// the copy is quiet, a bring takes the session.
#[tokio::test]
async fn a_bring_says_the_copy_kept_changing_when_a_file_goes_on_every_try() {
    use std::os::unix::fs::PermissionsExt;
    let origin = Origin::new();
    let (mini, book, made) = continued_and_back(&origin).await;
    let (there, here) = there_and_here(&mini, &book, &made).await;
    let state = tempfile::tempdir().unwrap();
    let n = state.path().join("n");
    let (_gate, started, go) = gate_the_rename(&there, "moonlet/fix-cart");
    let (brought, ()) = tokio::join!(book.try_call("session.bring", json!({ "session": made["id"] })), async {
        within(Duration::from_secs(30), "the move under way", || async { started.exists() }).await;
        std::fs::write(there.join("src/late.ts"), "late\n").unwrap();
        for i in 1..=MANY {
            std::fs::write(here.join(format!("src/gone{i}.ts")), "gone\n").unwrap();
        }
        when_git_reads_the_gate(
            &here,
            state.path(),
            &format!("[ -e '{s}/stop' ] || {{ echo x >> '{s}/n'; rm gone$(($(wc -l < '{s}/n'))).ts; }}", s = state.path().display()),
        );
        std::fs::write(&go, "").unwrap();
    });
    let refused = brought.expect_err("a file went on every try");
    assert!(refused.contains("files in the copy kept changing; try again once nothing writes there"), "{refused}");
    assert!(!refused.contains("git"), "{refused}");

    std::fs::write(state.path().join("stop"), "").unwrap();
    let locked = here.join("src/locked.ts");
    std::fs::write(&locked, "locked\n").unwrap();
    std::fs::set_permissions(&locked, std::fs::Permissions::from_mode(0o000)).unwrap();
    let refused = book.try_call("session.bring", json!({ "session": made["id"] })).await.expect_err("a file that cannot be read");
    assert!(refused.contains("Permission denied"), "{refused}");

    std::fs::set_permissions(&locked, std::fs::Permissions::from_mode(0o644)).unwrap();
    let back: Value = book.call("session.bring", json!({ "session": made["id"] })).await;
    let read = |name: &str| std::fs::read_to_string(path_of(&back).join("src").join(name)).ok();
    assert_eq!((read("locked.ts").as_deref(), read("late.ts").as_deref()), (Some("locked\n"), Some("late\n")));
    let went = std::fs::read_to_string(&n).unwrap().lines().count();
    assert!(went < MANY, "{went} deleted");
    assert_eq!(read(&format!("gone{}.ts", went + 1)).as_deref(), Some("gone\n"), "a file nobody deleted");
}

/// A session of the MacBook's that studio-mini continued while it was away,
/// with [`write_many`]'s files in it. The MacBook is back and makes the live
/// copy in its own worktree, and waits for studio-mini's files, all changed
/// meanwhile, until `go` is written.
async fn copy_waiting_for_its_files(origin: &Origin, state: &Path) -> (Daemon, Daemon, Value, PathBuf, PathBuf) {
    let (mini, mut book) = pair_with_agents(origin).await;
    origin.add_to(&mini).await;
    let project = origin.add_to(&book).await;
    let made = session_with_a_turn(&book, &project).await;
    let here = path_of(&made);
    write_many(&here, "as it was\n");
    let copy = copy_of(&mini, &made).await;
    within(Duration::from_secs(30), "the files on studio-mini", || async { copy.join(format!("src/f{MANY}.ts")).exists() }).await;
    let go = state.join("go");
    lost_while_away_then(&mini, &mut book, &made, || {}, |there| {
        write_many(there, "from studio-mini\n");
        std::fs::write(there.join("src/late.ts"), "late\n").unwrap();
        std::fs::write(there.join("src/busy.ts"), "on studio-mini\n").unwrap();
        when_git_writes(there, "*moonlet-sync-index", &format!("n=0\nwhile [ ! -e '{}' ] && [ $n -lt 300 ]; do sleep 0.1; n=$((n+1)); done", go.display()));
    })
    .await;
    within(Duration::from_secs(30), "the copy begun", || async {
        let copies: Vec<Value> = book.call("sync.list", json!({})).await;
        copies.iter().any(|c| c["session"] == made["id"] && c["path"].as_str().is_some_and(|p| Path::new(p) == here))
    })
    .await;
    (mini, book, made, here, go)
}

/// X73: what is saved, made or deleted in the MacBook's worktree while it
/// becomes the live copy of a session studio-mini continued is kept.
#[tokio::test]
async fn edits_in_the_worktree_while_it_becomes_a_copy_are_kept() {
    let origin = Origin::new();
    let state = tempfile::tempdir().unwrap();
    let (mini, book, made, here, go) = copy_waiting_for_its_files(&origin, state.path()).await;
    std::fs::write(here.join("src/mine.ts"), "first\n").unwrap();
    edited_meanwhile(&here, state.path());
    std::fs::write(&go, "").unwrap();
    within(Duration::from_secs(30), "the copy made", || async { in_sync(&book, &made).await }).await;
    nothing_lost(&here, state.path());
    // They are the copy's own changes, so studio-mini gets them.
    let (there, _) = there_and_here(&mini, &book, &made).await;
    within(Duration::from_secs(30), "the edits on studio-mini", || async {
        let read = |name: &str| std::fs::read_to_string(there.join("src").join(name)).ok();
        read("mine.ts").as_deref() == Some("second, longer\n") && read("new.ts").as_deref() == Some("new\n") && read("cart.ts").is_none()
    })
    .await;
}

/// X73: a worktree that changes on every try pauses its copy, which says
/// so. No edit is lost, and Retry makes the copy once it is quiet.
#[tokio::test]
async fn a_worktree_that_keeps_changing_pauses_its_copy_until_a_retry() {
    let origin = Origin::new();
    let state = tempfile::tempdir().unwrap();
    let (_mini, book, made, here, go) = copy_waiting_for_its_files(&origin, state.path()).await;
    std::fs::write(here.join("src/mine.ts"), "mine\n").unwrap();
    edited_without_end(&here, state.path());
    std::fs::write(&go, "").unwrap();
    let copy = within_value(Duration::from_secs(30), "the copy made or paused", || async {
        let copies: Vec<Value> = book.call("sync.list", json!({})).await;
        copies.into_iter().find(|c| c["session"] == made["id"] && ["in_sync", "paused"].contains(&c["state"]["kind"].as_str().unwrap_or("")))
    })
    .await;
    assert_eq!(copy["state"]["kind"], json!("paused"), "{copy}");
    assert!(copy["state"].to_string().contains("kept changing"), "{copy}");
    every_edit_is_there(&here, state.path(), None);

    std::fs::write(state.path().join("stop"), "").unwrap();
    let _: Value = book.call("sync.retry", json!({ "copy": copy["id"] })).await;
    within(Duration::from_secs(30), "the copy made", || async { in_sync(&book, &made).await }).await;
    every_edit_is_there(&here, state.path(), Some("from studio-mini\n"));
    assert_eq!(std::fs::read_to_string(here.join("src/mine.ts")).unwrap(), "mine\n");
}

/// X73: brought by the user instead, with its copy still paused: what was
/// edited, made and deleted in the worktree since the session was let go of
/// stays so, and the session's other files come.
#[tokio::test]
async fn a_bring_of_a_copy_paused_before_it_was_made_keeps_the_edits_since() {
    let origin = Origin::new();
    let state = tempfile::tempdir().unwrap();
    let (_mini, book, made, here, go) = copy_waiting_for_its_files(&origin, state.path()).await;
    std::fs::write(here.join("src/mine.ts"), "mine\n").unwrap();
    edited_without_end(&here, state.path());
    std::fs::write(&go, "").unwrap();
    let reason = pause_reason(&book, &made).await;
    assert!(reason.contains("kept changing"), "{reason}");
    std::fs::write(state.path().join("stop"), "").unwrap();
    std::fs::write(here.join("src/f2.ts"), "edited later\n").unwrap();
    std::fs::write(here.join("src/later.ts"), "made later\n").unwrap();
    std::fs::remove_file(here.join("src/cart.ts")).unwrap();

    let back: Value = book.call("session.bring", json!({ "session": made["id"] })).await;
    assert_eq!(back["path"], made["path"]);
    let read = |name: &str| std::fs::read_to_string(here.join("src").join(name)).ok();
    assert_eq!(
        (read("f2.ts").as_deref(), read("later.ts").as_deref(), read("cart.ts").as_deref()),
        (Some("edited later\n"), Some("made later\n"), None),
        "the file edited, made and deleted after the pause"
    );
    assert_eq!((read("f1.ts").as_deref(), read("mine.ts").as_deref()), (Some("edited here\n"), Some("mine\n")), "before the pause");
    assert_eq!((read(&format!("f{MANY}.ts")).as_deref(), read("late.ts").as_deref()), (Some("from studio-mini\n"), Some("late\n")), "studio-mini's");
}

/// A session of the MacBook's that studio-mini continued while it was away,
/// with `late.ts` new there. The MacBook is back and let go of it, and its
/// folder was switched to branch `elsewhere` right after that, so its copy
/// paused before it was made.
async fn paused_on_another_branch(origin: &Origin) -> (Daemon, Daemon, Value, PathBuf) {
    let (mini, mut book) = pair_with_agents(origin).await;
    let go = book.home.path().join("go");
    origin.add_to(&mini).await;
    let project = origin.add_to(&book).await;
    let made = session_with_a_turn(&book, &project).await;
    let here = path_of(&made);
    lost_while_away_then(&mini, &mut book, &made, || {}, |there| {
        std::fs::write(there.join("src/late.ts"), "late\n").unwrap();
        when_git_writes(there, "*moonlet-sync-index", &format!("n=0\nwhile [ ! -e '{}' ] && [ $n -lt 300 ]; do sleep 0.1; n=$((n+1)); done", go.display()));
    })
    .await;
    within(Duration::from_secs(30), "the copy begun", || async {
        let copies: Vec<Value> = book.call("sync.list", json!({})).await;
        copies.iter().any(|c| c["session"] == made["id"] && c["path"].as_str().is_some_and(|p| Path::new(p) == here))
    })
    .await;
    git_in(&here, &["checkout", "-q", "-b", "elsewhere"]);
    std::fs::write(&go, "").unwrap();
    let reason = pause_reason(&book, &made).await;
    assert!(reason.contains("elsewhere"), "{reason}");
    (mini, book, made, here)
}

/// Commits all of `dir`'s files as `message`; gives the commit.
fn commit_all(dir: &Path, message: &str) -> String {
    git_in(dir, &["add", "-A"]);
    git_in(dir, &["-c", "user.name=t", "-c", "user.email=t@t", "commit", "-qm", message]);
    git_out(dir, &["rev-parse", "HEAD"])
}

/// A session whose agent made branch `feature/x` in its folder, committed
/// `agent.ts` and `draft.ts` there and left `draft.ts` edited. The MacBook sleeps, and
/// studio-mini goes on with it. Gives the folders there and here, and the
/// agent's commit.
async fn asleep_on_the_agents_branch(origin: &Origin) -> (Daemon, Daemon, Value, PathBuf, PathBuf, String) {
    let (mini, book) = pair_with_agents(origin).await;
    origin.add_to(&mini).await;
    let project = origin.add_to(&book).await;
    let made = busy_session(&mini, &book, &project).await;
    let here = path_of(&made);
    git_in(&here, &["checkout", "-q", "-b", "feature/x"]);
    std::fs::write(here.join("src/agent.ts"), "committed by the agent\n").unwrap();
    std::fs::write(here.join("src/draft.ts"), "a first draft\n").unwrap();
    let commit = commit_all(&here, "The agent's commit");
    std::fs::write(here.join("src/draft.ts"), "left edited by the agent\n").unwrap();
    let copy = copy_of(&mini, &made).await;
    reads(&copy.join("src/agent.ts"), "committed by the agent\n").await;
    reads(&copy.join("src/draft.ts"), "left edited by the agent\n").await;
    let _: Value = book.call("power.simulate", json!({ "event": "sleep" })).await;
    continued_for_the_sleep(&mini, &made).await;
    within(Duration::from_secs(30), "the MacBook to let go of it", || has_live_copy(&book, &made)).await;
    let (there, _) = there_and_here(&mini, &book, &made).await;
    assert_eq!(git_out(&there, &["rev-parse", "HEAD"]), commit);
    (mini, book, made, there, here, commit)
}

/// X73: a session whose agent switched its folder to a branch of its own
/// comes back by itself after a sleep, on that branch, with what both sides
/// did.
#[tokio::test]
async fn a_session_on_its_agents_own_branch_comes_back_after_a_sleep() {
    let origin = Origin::new();
    let (mini, book, made, there, here, commit) = asleep_on_the_agents_branch(&origin).await;
    std::fs::write(there.join("src/third.ts"), "from studio-mini\n").unwrap();
    let _: Value = book.call("power.simulate", json!({ "event": "wake" })).await;
    back_on_the_mac(&mini, &book, &made).await;
    let read = |name: &str| std::fs::read_to_string(here.join("src").join(name)).unwrap_or_default();
    assert_eq!(
        [read("agent.ts"), read("draft.ts"), read("third.ts")],
        ["committed by the agent\n", "left edited by the agent\n", "from studio-mini\n"]
    );
    assert_eq!(git_out(&here, &["branch", "--show-current"]), "feature/x");
    assert_eq!(git_out(&here, &["rev-parse", "HEAD"]), commit);
}

/// X73: and with a commit made on studio-mini: the agent's branch has it
/// too, on top of the agent's own.
#[tokio::test]
async fn a_session_on_its_agents_own_branch_comes_back_with_the_other_hosts_commit() {
    let origin = Origin::new();
    let (mini, book, made, there, here, commit) = asleep_on_the_agents_branch(&origin).await;
    std::fs::write(there.join("src/third.ts"), "committed on studio-mini\n").unwrap();
    git_in(&there, &["add", "src/third.ts"]);
    git_in(&there, &["-c", "user.name=t", "-c", "user.email=t@t", "commit", "-qm", "studio-mini's commit"]);
    let theirs = git_out(&there, &["rev-parse", "HEAD"]);
    std::fs::write(there.join("src/fourth.ts"), "edited on studio-mini\n").unwrap();
    let _: Value = book.call("power.simulate", json!({ "event": "wake" })).await;
    back_on_the_mac(&mini, &book, &made).await;
    let read = |name: &str| std::fs::read_to_string(here.join("src").join(name)).unwrap_or_default();
    assert_eq!(
        [read("agent.ts"), read("draft.ts"), read("third.ts"), read("fourth.ts")],
        ["committed by the agent\n", "left edited by the agent\n", "committed on studio-mini\n", "edited on studio-mini\n"]
    );
    assert_eq!(git_out(&here, &["branch", "--show-current"]), "feature/x");
    assert_eq!(git_out(&here, &["rev-parse", "HEAD", "HEAD~1"]), format!("{theirs}\n{commit}"));
}

/// X73: with a commit on each side the other lacks, it stays on studio-mini
/// until the user brings it. The MacBook's commit then is on a branch of its
/// own, and what was edited in the folder stays.
#[tokio::test]
async fn a_session_on_its_agents_own_branch_with_commits_on_both_sides_is_brought_by_hand() {
    let origin = Origin::new();
    let (mini, book, made, there, here, commit) = asleep_on_the_agents_branch(&origin).await;
    std::fs::write(there.join("src/third.ts"), "committed on studio-mini\n").unwrap();
    git_in(&there, &["add", "src/third.ts"]);
    git_in(&there, &["-c", "user.name=t", "-c", "user.email=t@t", "commit", "-qm", "studio-mini's commit"]);
    let theirs = git_out(&there, &["rev-parse", "HEAD"]);
    std::fs::write(here.join("src/mine.ts"), "committed on the MacBook\n").unwrap();
    git_in(&here, &["add", "src/mine.ts"]);
    git_in(&here, &["-c", "user.name=t", "-c", "user.email=t@t", "commit", "-qm", "the MacBook's commit"]);
    let mine = git_out(&here, &["rev-parse", "HEAD"]);
    std::fs::write(here.join("src/later.ts"), "edited on the MacBook\n").unwrap();
    let _: Value = book.call("power.simulate", json!({ "event": "wake" })).await;
    let log = || std::fs::read_to_string(book.home.path().join("logs/moonletd.log")).unwrap();
    within(Duration::from_secs(60), "the MacBook to leave it there", || async { log().contains("leaves the session where it runs") }).await;
    let why = log().lines().find(|l| l.contains("leaves the session where it runs")).unwrap().to_string();
    assert!(why.contains("feature/x here and studio-mini's each have commits the other lacks"), "{why}");

    let back: Value = book.call("session.bring", json!({ "session": made["id"] })).await;
    assert_eq!(back["kept_on"], json!("feature/x-this-mac"));
    back_on_the_mac(&mini, &book, &made).await;
    let read = |name: &str| std::fs::read_to_string(here.join("src").join(name)).unwrap_or_default();
    assert_eq!(
        [read("agent.ts"), read("draft.ts"), read("third.ts"), read("later.ts")],
        ["committed by the agent\n", "left edited by the agent\n", "committed on studio-mini\n", "edited on the MacBook\n"]
    );
    assert_eq!(git_out(&here, &["branch", "--show-current"]), "feature/x");
    assert_eq!(git_out(&here, &["rev-parse", "HEAD", "HEAD~1"]), format!("{theirs}\n{commit}"));
    assert_eq!(git_out(&here, &["rev-parse", "feature/x-this-mac"]), mine);
    assert_eq!(git_out(&here, &["show", "feature/x-this-mac:src/mine.ts"]), "committed on the MacBook");
}

/// X73: a bring while the session's folder is on another branch, or on
/// none, is refused and says what to do. What was saved there stays, and
/// the session goes on on studio-mini as it was.
#[tokio::test]
async fn a_bring_with_the_worktree_on_another_branch_leaves_its_files() {
    let origin = Origin::new();
    let (mini, book, made, here) = paused_on_another_branch(&origin).await;
    std::fs::write(here.join("src/cart.ts"), "edited later\n").unwrap();
    std::fs::write(here.join("src/later.ts"), "made later\n").unwrap();
    let theirs = || async {
        let all: Vec<Value> = mini.call("session.list", json!({})).await;
        all.into_iter().find(|s| s["id"] == made["id"]).expect("studio-mini no longer runs it")
    };
    let before = theirs().await;
    let way_out = "Commit or move your edits and switch the folder back to moonlet/fix-cart, then click Bring again.";

    for on in ["branch elsewhere", "no branch"] {
        if on == "no branch" {
            git_in(&here, &["checkout", "-q", "--detach"]);
        }
        let brought = book.try_call("session.bring", json!({ "session": made["id"] })).await;
        let read = |name: &str| std::fs::read_to_string(here.join("src").join(name)).ok();
        assert_eq!((read("cart.ts").as_deref(), read("later.ts").as_deref()), (Some("edited later\n"), Some("made later\n")), "{on}");
        let said = format!("{brought:?}");
        assert!(said.contains(&format!("The folder on this Mac is on {on}, not moonlet/fix-cart. {way_out}")), "{said}");
        assert_eq!(theirs().await, before, "{on}");
        assert_eq!(git_out(&path_of(&before), &["branch", "--show-current"]), "moonlet/fix-cart");
    }
}

/// X73: with the folder back on the session's branch and nothing edited
/// there, the session is brought, with studio-mini's files.
#[tokio::test]
async fn a_bring_with_the_worktree_back_on_the_sessions_branch_takes_its_files() {
    let origin = Origin::new();
    let (_mini, book, made, here) = paused_on_another_branch(&origin).await;
    git_in(&here, &["checkout", "-q", "moonlet/fix-cart"]);
    let back: Value = book.call("session.bring", json!({ "session": made["id"] })).await;
    assert_eq!(back["path"], made["path"]);
    assert_eq!(std::fs::read_to_string(here.join("src/late.ts")).unwrap(), "late\n");
    assert_eq!(git_out(&here, &["branch", "--show-current"]), "moonlet/fix-cart");
}

/// X73: a session let go of on a branch its agent made, or on none. Its
/// copy pauses and asks for the session's own branch: switched to that by
/// hand, the session is brought. The agent's branch keeps its commit, and
/// what was edited in the folder stays.
#[tokio::test]
async fn a_bring_with_the_worktree_switched_to_the_branch_its_pause_asks_for_works() {
    for on_none in [false, true] {
        let origin = Origin::new();
        let (mini, mut book) = pair_with_agents(&origin).await;
        origin.add_to(&mini).await;
        let project = origin.add_to(&book).await;
        let made = session_with_a_turn(&book, &project).await;
        let here = path_of(&made);
        git_in(&here, &["checkout", "-q", "-b", "feature/x"]);
        std::fs::write(here.join("src/agent.ts"), "committed by the agent\n").unwrap();
        let commit = commit_all(&here, "The agent's commit");
        reads(&copy_of(&mini, &made).await.join("src/agent.ts"), "committed by the agent\n").await;
        let left = || {
            std::fs::write(here.join("src/left.ts"), "left edited\n").unwrap();
            if on_none {
                git_in(&here, &["checkout", "-q", "--detach"]);
            }
        };
        lost_while_away_then(&mini, &mut book, &made, left, |there| std::fs::write(there.join("src/late.ts"), "late\n").unwrap()).await;
        let reason = pause_reason(&book, &made).await;
        let on = if on_none { "a detached HEAD" } else { "feature/x" };
        assert_eq!(reason, format!("the copy is on {on}, not moonlet/fix-cart."));

        std::fs::write(here.join("src/later.ts"), "edited later\n").unwrap();
        git_in(&here, &["checkout", "-q", "moonlet/fix-cart"]);
        let brought = book.try_call("session.bring", json!({ "session": made["id"] })).await;
        assert!(brought.is_ok(), "let go of on {on}: {brought:?}");
        back_on_the_mac(&mini, &book, &made).await;
        let read = |name: &str| std::fs::read_to_string(here.join("src").join(name)).unwrap_or_default();
        assert_eq!(
            [read("agent.ts"), read("late.ts"), read("left.ts"), read("later.ts")],
            ["committed by the agent\n", "late\n", "left edited\n", "edited later\n"],
            "let go of on {on}"
        );
        assert_eq!(git_out(&here, &["branch", "--show-current"]), "moonlet/fix-cart");
        assert_eq!(git_out(&here, &["rev-parse", "feature/x"]), commit);
    }
}

/// X73: as the refusal says, the user commits on the other branch and
/// switches back. What that changed in the folder is no edit made there: the
/// session's files come, and a file made since stays.
#[tokio::test]
async fn a_bring_after_committing_elsewhere_and_switching_back_takes_the_sessions_files() {
    let origin = Origin::new();
    let (_mini, book, made, here) = paused_on_another_branch(&origin).await;
    let read = |name: &str| std::fs::read_to_string(here.join("src").join(name)).ok();
    assert_eq!(read("cart.ts").as_deref(), Some("b\n"), "the agent's work, not committed");
    git_in(&here, &["add", "-A"]);
    git_in(&here, &["-c", "user.name=t", "-c", "user.email=t@t", "commit", "-qm", "Keep my edits"]);
    git_in(&here, &["checkout", "-q", "moonlet/fix-cart"]);
    assert_eq!(read("cart.ts").as_deref(), Some("a\n"), "the session's commit");
    std::fs::write(here.join("src/later.ts"), "made later\n").unwrap();
    let _: Value = book.call("session.bring", json!({ "session": made["id"] })).await;
    assert_eq!(
        [read("cart.ts"), read("late.ts"), read("later.ts")].map(|t| t.unwrap_or_default()),
        ["b\n", "late\n", "made later\n"]
    );
}

/// X73: studio-mini lost its list of copies, so the MacBook's is made again
/// and pauses. A file nobody edited on the MacBook is no edit for a bring:
/// studio-mini's newer version comes.
#[tokio::test]
async fn a_bring_of_a_copy_paused_while_it_was_made_again_takes_the_newer_files() {
    let origin = Origin::new();
    let state = tempfile::tempdir().unwrap();
    let (mut mini, book, made) = continued_and_back(&origin).await;
    let (there, here) = there_and_here(&mini, &book, &made).await;
    std::fs::write(there.join("src/plan.ts"), "first\n").unwrap();
    write_many(&there, "as it was\n");
    within(Duration::from_secs(30), "the files in the copy", || async { here.join(format!("src/f{MANY}.ts")).exists() && here.join("src/plan.ts").exists() }).await;
    // One more, which comes only once the copy counts from those.
    std::fs::write(there.join("src/next.ts"), "next\n").unwrap();
    within(Duration::from_secs(30), "the next file in the copy", || async { here.join("src/next.ts").exists() }).await;
    mini.stop();
    std::fs::remove_file(mini.home.path().join("sync/copies.json")).unwrap();
    write_many(&there, "from studio-mini\n");
    std::fs::write(here.join("src/mine.ts"), "mine\n").unwrap();
    edited_without_end(&here, state.path());
    mini.restart().await;
    let reason = pause_reason(&book, &made).await;
    assert!(reason.contains("kept changing"), "{reason}");
    std::fs::write(state.path().join("stop"), "").unwrap();
    std::fs::write(there.join("src/plan.ts"), "second\n").unwrap();

    let _: Value = book.call("session.bring", json!({ "session": made["id"] })).await;
    assert_eq!(std::fs::read_to_string(here.join("src/plan.ts")).unwrap(), "second\n");
    assert_eq!(std::fs::read_to_string(here.join("src/mine.ts")).unwrap(), "mine\n");
    every_edit_is_there(&here, state.path(), Some("from studio-mini\n"));
}

/// X73: a session taken for a sleep does not come back by itself to a
/// folder on another branch: the log says why, and it is not asked for
/// again.
#[tokio::test]
async fn a_session_whose_folder_is_on_another_branch_stays_there_after_a_sleep() {
    let origin = Origin::new();
    let (mini, book, network, made) = asked_back_before_its_copy_was_opened(&origin).await;
    git_in(&path_of(&made), &["checkout", "-q", "-b", "elsewhere"]);
    let asked = network.asked("session.take");
    let log = || std::fs::read_to_string(book.home.path().join("logs/moonletd.log")).unwrap();
    within(Duration::from_secs(60), "the MacBook to stop asking", || async { log().contains("leaves the session where it runs") }).await;
    // Two more looks.
    tokio::time::sleep(Duration::from_secs(12)).await;
    let why: Vec<String> = log().lines().filter(|l| l.contains("leaves the session where it runs")).map(str::to_string).collect();
    assert_eq!(why.len(), 1, "{why:?}");
    assert!(why[0].contains("The folder on this Mac is on branch elsewhere, not moonlet/fix-cart."), "{why:?}");
    assert_eq!(network.asked("session.take"), asked);
    let theirs: Vec<Value> = mini.call("session.list", json!({})).await;
    assert!(theirs.iter().any(|s| s["id"] == made["id"]), "studio-mini no longer runs it");
}

/// A session studio-mini continued and the MacBook keeps a copy of, with
/// three files that differ: `both.ts` changed on each side, `gone-here.ts`
/// deleted on the MacBook and `gone-there.ts` on studio-mini, each changed
/// on the other side. Gives the worktrees there and here.
async fn with_files_that_differ(origin: &Origin) -> (Daemon, Daemon, Value, PathBuf, PathBuf) {
    let (mini, mut book, made) = continued_and_back(origin).await;
    let (there, here) = there_and_here(&mini, &book, &made).await;
    for name in ["both.ts", "gone-here.ts", "gone-there.ts"] {
        std::fs::write(there.join("src").join(name), "as it was\n").unwrap();
    }
    within(Duration::from_secs(30), "the files in the copy", || async { here.join("src/gone-there.ts").exists() }).await;
    // One more, which comes only once the copy counts from those.
    std::fs::write(there.join("src/next.ts"), "next\n").unwrap();
    within(Duration::from_secs(30), "the next file in the copy", || async { here.join("src/next.ts").exists() }).await;
    book.stop();
    std::fs::write(there.join("src/both.ts"), "from studio-mini\n").unwrap();
    std::fs::write(there.join("src/gone-here.ts"), "from studio-mini too\n").unwrap();
    std::fs::remove_file(there.join("src/gone-there.ts")).unwrap();
    std::fs::write(here.join("src/both.ts"), "from the MacBook\n").unwrap();
    std::fs::write(here.join("src/gone-there.ts"), "from the MacBook too\n").unwrap();
    std::fs::remove_file(here.join("src/gone-here.ts")).unwrap();
    book.restart().await;
    within(Duration::from_secs(30), "the three files to differ", || async {
        let copies: Vec<Value> = book.call("sync.list", json!({})).await;
        copies.iter().any(|c| c["session"] == made["id"] && c["differs"] == json!(["src/both.ts", "src/gone-here.ts", "src/gone-there.ts"]))
    })
    .await;
    (mini, book, made, there, here)
}

/// The three files of [`with_files_that_differ`] in `dir`.
fn the_three(dir: &Path) -> [Option<String>; 3] {
    ["both.ts", "gone-here.ts", "gone-there.ts"].map(|name| std::fs::read_to_string(dir.join("src").join(name)).ok())
}

fn texts(of: [Option<&str>; 3]) -> [Option<String>; 3] {
    of.map(|t| t.map(str::to_string))
}

/// X73: of a file both sides changed, a bring keeps the MacBook's version in
/// the worktree and sets studio-mini's aside, in a folder named for the
/// session and studio-mini that only the user can read. So too when one side
/// deleted it.
#[tokio::test]
async fn a_bring_sets_aside_the_other_hosts_version_of_a_file_that_differs() {
    use std::os::unix::fs::PermissionsExt;
    let origin = Origin::new();
    let (_mini, book, made, _there, here) = with_files_that_differ(&origin).await;
    let leftovers = book.home.path().join("sync-leftovers");
    let before = named(&leftovers, "");
    let back: Value = book.call("session.bring", json!({ "session": made["id"] })).await;
    assert_eq!(path_of(&back), here);
    assert_eq!(the_three(&here), texts([Some("from the MacBook\n"), None, Some("from the MacBook too\n")]));
    let new: Vec<PathBuf> = named(&leftovers, "").into_iter().filter(|p| !before.contains(p)).collect();
    assert_eq!(new.len(), 1, "{new:?}");
    assert!(new[0].file_name().unwrap().to_string_lossy().starts_with("fix-cart-studio-mini-"), "{new:?}");
    assert_eq!(the_three(&new[0]), texts([Some("from studio-mini\n"), Some("from studio-mini too\n"), None]));
    let mode = |p: &Path| std::fs::metadata(p).unwrap().permissions().mode() & 0o777;
    assert_eq!((mode(&new[0]), mode(&new[0].join("src/both.ts"))), (0o700, 0o600));
}

/// X73: when studio-mini's version cannot be set aside, the bring says so
/// and nothing is replaced: the session goes on there with its files. It is
/// brought once the version can be kept.
#[tokio::test]
async fn a_bring_that_cannot_set_a_version_aside_leaves_the_session_there() {
    let origin = Origin::new();
    let (mini, book, made, _there, here) = with_files_that_differ(&origin).await;
    let leftovers = book.home.path().join("sync-leftovers");
    std::fs::create_dir_all(&leftovers).unwrap();
    let before = named(&leftovers, "");
    read_only(&leftovers, true);
    let refused = book.try_call("session.bring", json!({ "session": made["id"] })).await;
    read_only(&leftovers, false);
    let refused = refused.expect_err("studio-mini's version is nowhere");
    assert!(refused.contains("cannot set aside studio-mini's version of a file both changed: "), "{refused}");
    assert_eq!(named(&leftovers, ""), before);
    let theirs: Vec<Value> = mini.call("session.list", json!({})).await;
    let theirs = theirs.iter().find(|s| s["id"] == made["id"]).expect("studio-mini no longer runs it");
    assert_eq!(the_three(&path_of(theirs)), texts([Some("from studio-mini\n"), Some("from studio-mini too\n"), None]));
    assert_eq!(the_three(&here), texts([Some("from the MacBook\n"), None, Some("from the MacBook too\n")]));

    let _: Value = book.call("session.bring", json!({ "session": made["id"] })).await;
    assert_eq!(named(&leftovers, "fix-cart-studio-mini-").len(), 1);
}

/// Why the MacBook's copy of session `made` paused, once it has.
async fn pause_reason(book: &Daemon, made: &Value) -> String {
    within_value(Duration::from_secs(30), "the copy paused", || async {
        let copies: Vec<Value> = book.call("sync.list", json!({})).await;
        let c = copies.into_iter().find(|c| c["session"] == made["id"])?;
        (c["state"]["kind"] == json!("paused")).then(|| c["state"]["reason"].as_str().unwrap_or("").to_string())
    })
    .await
}

#[tokio::test]
async fn a_bring_while_each_side_has_commits_the_other_lacks_keeps_this_macs_on_a_branch_of_their_own() {
    let origin = Origin::new();
    let (mini, book, made) = continued_and_back(&origin).await;
    let own: Vec<Value> = mini.call("session.list", json!({})).await;
    let there = PathBuf::from(own.iter().find(|s| s["id"] == made["id"]).unwrap()["path"].as_str().unwrap());
    let copies: Vec<Value> = book.call("sync.list", json!({})).await;
    let here = PathBuf::from(copies.iter().find(|c| c["session"] == made["id"]).unwrap()["path"].as_str().unwrap());
    let commit = |dir: &Path, file: &str, text: &str| {
        std::fs::write(dir.join(file), text).unwrap();
        git_in(dir, &["add", "-A"]);
        git_in(dir, &["-c", "user.email=t@moonlet.test", "-c", "user.name=t", "commit", "-qm", text.trim()]);
    };
    // Each side commits on its own, so neither holds the other's commit.
    commit(&there, "src/mini.ts", "on studio-mini\n");
    commit(&here, "src/book.ts", "on the MacBook\n");

    let back: Value = book
        .call("session.bring", json!({ "session": made["id"] }))
        .await;
    assert_eq!(back["id"], made["id"]);
    assert_eq!(back["kept_on"], json!("moonlet/fix-cart-this-mac"));
    // The session is here at studio-mini's commit, and the MacBook's commit
    // is on its own branch.
    let here = PathBuf::from(back["path"].as_str().unwrap());
    assert_eq!(git_out(&here, &["log", "-1", "--format=%s", "moonlet/fix-cart"]), "on studio-mini");
    assert_eq!(git_out(&here, &["log", "-1", "--format=%s", "moonlet/fix-cart-this-mac"]), "on the MacBook");
    assert_eq!(git_out(&here, &["branch", "--show-current"]), "moonlet/fix-cart");
    let own: Vec<Value> = book.call("session.list", json!({})).await;
    assert!(own.iter().any(|s| s["id"] == made["id"]));
}

#[tokio::test]
async fn a_bring_with_commits_only_this_mac_has_brings_the_session_with_them() {
    let origin = Origin::new();
    let (mini, mut book) = pair_with_agents(&origin).await;
    origin.add_to(&mini).await;
    let project = origin.add_to(&book).await;
    let made = session_with_a_turn(&book, &project).await;
    let worktree = path_of(&made);
    // The MacBook commits while studio-mini runs the session: its copy
    // keeps that commit.
    lost_while_away(&mini, &mut book, &made, || {
        std::fs::write(worktree.join("src/cart.ts"), "committed while away\n").unwrap();
        git_in(&worktree, &["add", "-A"]);
        git_in(&worktree, &["-c", "user.email=t@moonlet.test", "-c", "user.name=t", "commit", "-qm", "while away"]);
    })
    .await;
    within(Duration::from_secs(30), "the copy made", || async {
        let copies: Vec<Value> = book.call("sync.list", json!({})).await;
        copies.iter().any(|c| c["session"] == made["id"] && c["state"]["kind"] == json!("in_sync"))
    })
    .await;
    // studio-mini's session has a file it did not commit.
    let own: Vec<Value> = mini.call("session.list", json!({})).await;
    let there = PathBuf::from(own.iter().find(|s| s["id"] == made["id"]).unwrap()["path"].as_str().unwrap());
    std::fs::write(there.join("src/late.ts"), "late\n").unwrap();

    let back: Value = book
        .call("session.bring", json!({ "session": made["id"] }))
        .await;
    assert_eq!(back["id"], made["id"]);
    assert_eq!(back["kept_on"], Value::Null);
    let here = PathBuf::from(back["path"].as_str().unwrap());
    assert_eq!(git_out(&here, &["log", "-1", "--format=%s"]), "while away");
    // Its commit's file is as committed, not put back to studio-mini's, and
    // studio-mini's uncommitted file came with it.
    assert_eq!(std::fs::read_to_string(here.join("src/cart.ts")).unwrap(), "committed while away\n");
    assert_eq!(std::fs::read_to_string(here.join("src/late.ts")).unwrap(), "late\n");
}

#[tokio::test]
async fn a_message_typed_while_the_session_moves_keeps_it_on_the_central_host() {
    let origin = Origin::new();
    let (mini, book, made) = continued_and_back(&origin).await;
    let own: Vec<Value> = mini.call("session.list", json!({})).await;
    let there = own.iter().find(|s| s["id"] == made["id"]).unwrap().clone();
    let chat = there["terminals"][0].clone();
    // studio-mini's git waits, as the move renames the session's branch,
    // until the test says go: a message comes in just then.
    let worktree = PathBuf::from(there["path"].as_str().unwrap());
    let (_gate, started, go) = gate_the_rename(&worktree, "moonlet/fix-cart");

    let (brought, ()) = tokio::join!(
        book.try_call("session.bring", json!({ "session": made["id"] })),
        async {
            within(Duration::from_secs(30), "the move under way", || async {
                started.exists()
            })
            .await;
            let _: Value = mini
                .call("chat.send", json!({ "id": chat, "text": "Typed meanwhile" }))
                .await;
            std::fs::write(&go, "").unwrap();
        }
    );
    let busy = brought.unwrap_err();
    assert!(busy.starts_with("busy"), "{busy}");
    // It still runs on studio-mini, on its own branch, with the message.
    let own: Vec<Value> = mini.call("session.list", json!({})).await;
    assert!(own.iter().any(|s| s["id"] == made["id"]), "{own:?}");
    let on = std::process::Command::new("git")
        .args(["branch", "--show-current"])
        .current_dir(&worktree)
        .output()
        .unwrap();
    assert_eq!(String::from_utf8_lossy(&on.stdout).trim(), "moonlet/fix-cart");
    let st: Value = mini.call("chat.state", json!({ "id": chat })).await;
    assert!(
        st["items"]
            .as_array()
            .unwrap()
            .iter()
            .any(|i| i["kind"] == json!("user") && i["text"] == json!("Typed meanwhile")),
        "{st}"
    );
}

#[tokio::test]
async fn a_member_that_lost_its_session_lists_the_files_it_deleted_meanwhile() {
    let origin = Origin::new();
    let (mini, mut book) = pair_with_agents(&origin).await;
    origin.add_to(&mini).await;
    let project = origin.add_to(&book).await;
    let made = session_with_a_turn(&book, &project).await;
    let copy = copy_of(&mini, &made).await;
    reads(&copy.join("src/cart.ts"), "b\n").await;
    within(
        Duration::from_secs(30),
        "the checkpoint on studio-mini",
        || async {
            mini.try_call("session.copy", json!({ "session": made["id"] }))
                .await
                .is_ok_and(|i| !i["checkpoint"].is_null())
        },
    )
    .await;

    // The MacBook goes away; meanwhile a file goes from its worktree.
    book.stop();
    std::fs::remove_file(path_of(&made).join("src/cart.ts")).unwrap();
    unreachable(&mini, &made).await;
    let _: Value = mini
        .call("session.continue_here", json!({ "session": made["id"] }))
        .await;

    book.restart().await;
    let_go_of(&book, &made).await;
    // The gap's folder names the file it deleted.
    let gap: Vec<PathBuf> = std::fs::read_dir(book.home.path().join("sync-leftovers"))
        .unwrap()
        .map(|e| e.unwrap().path())
        .collect();
    assert_eq!(gap.len(), 1, "{gap:?}");
    assert_eq!(
        std::fs::read_to_string(gap[0].join("moonlet-deleted.txt")).unwrap(),
        "src/cart.ts\n"
    );
}

#[tokio::test]
async fn the_message_that_brings_a_session_back_goes_to_the_chat_it_was_typed_in_with_its_images() {
    let origin = Origin::new();
    let (mini, book, made) = continued_and_back(&origin).await;
    let own: Vec<Value> = mini.call("session.list", json!({})).await;
    let there = own.iter().find(|s| s["id"] == made["id"]).unwrap().clone();
    // A second chat on studio-mini, the one the user types in.
    let second: Value = mini
        .call(
            "terminal.create",
            json!({ "cwd": there["path"], "session_id": made["id"], "kind": "agent", "agent": "claude", "chat": true }),
        )
        .await;

    let back: Value = book
        .call(
            "session.bring",
            json!({
                "session": made["id"],
                "terminal": second["id"],
                "message": "Back here",
                "images": [{ "name": "cart.png", "media_type": "image/png", "data": "aGVsbG8=" }],
            }),
        )
        .await;
    let chats = back["terminals"].as_array().unwrap().clone();
    assert_eq!(chats.len(), 2);
    within(
        Duration::from_secs(30),
        "the message in the second chat",
        || async {
            let st: Value = book.call("chat.state", json!({ "id": chats[1] })).await;
            st["items"]
                .as_array()
                .is_some_and(|i| i.iter().any(|i| i["kind"] == json!("user") && i["text"] == json!("Back here\n[image: cart.png]")))
        },
    )
    .await;
    let first: Value = book.call("chat.state", json!({ "id": chats[0] })).await;
    assert!(
        first["items"]
            .as_array()
            .unwrap()
            .iter()
            .all(|i| !i["text"].as_str().unwrap_or("").contains("Back here"))
    );
    within(Duration::from_secs(30), "the image to the agent", || async {
        agent_log(&book, "claude-user").contains("aGVsbG8=")
    })
    .await;
}

#[tokio::test]
async fn a_session_whose_new_owner_cannot_be_recorded_stays_on_the_central_host() {
    let origin = Origin::new();
    let (mini, book, made) = continued_and_back(&origin).await;
    // studio-mini cannot save its account log.
    let blocked = Unsaveable::new(mini.home.path().join("account.json"));

    let refused = book
        .try_call("session.bring", json!({ "session": made["id"] }))
        .await
        .unwrap_err();
    assert!(refused.starts_with("internal"), "{refused}");
    // It still runs on studio-mini, on its own branch.
    let own: Vec<Value> = mini.call("session.list", json!({})).await;
    let kept = own.iter().find(|s| s["id"] == made["id"]).expect("still studio-mini's");
    let on = std::process::Command::new("git")
        .args(["branch", "--show-current"])
        .current_dir(kept["path"].as_str().unwrap())
        .output()
        .unwrap();
    assert_eq!(String::from_utf8_lossy(&on.stdout).trim(), made["branch"].as_str().unwrap());
    drop(blocked);
}

#[tokio::test]
async fn a_member_without_a_copy_of_the_session_makes_one_and_brings_it() {
    let origin = Origin::new();
    let (mini, book, made) = continued_and_back(&origin).await;
    let copies: Vec<Value> = book.call("sync.list", json!({})).await;
    let copy = copies.iter().find(|c| c["session"] == made["id"]).unwrap()["id"].clone();
    let _: Value = book.call("sync.stop", json!({ "copy": copy })).await;

    brought_here(&mini, &book, &made).await;
}

#[tokio::test]
async fn a_member_whose_copy_paused_before_it_was_made_makes_it_and_brings_the_session() {
    let origin = Origin::new();
    let (mini, book, made) = continued_and_back(&origin).await;
    let repo = with_a_copy_paused_before_it_was_made(&book, &made).await;
    git_in(&repo, &["checkout", "-q", "main"]);

    brought_here(&mini, &book, &made).await;
}

#[tokio::test]
async fn a_member_whose_copy_folder_is_gone_makes_it_again_and_brings_the_session() {
    let origin = Origin::new();
    let (mini, book, made) = continued_and_back(&origin).await;
    let copies: Vec<Value> = book.call("sync.list", json!({})).await;
    let folder = PathBuf::from(copies.iter().find(|c| c["session"] == made["id"]).unwrap()["path"].as_str().unwrap());
    std::fs::remove_dir_all(&folder).unwrap();

    brought_here(&mini, &book, &made).await;
}

#[tokio::test]
async fn a_bring_whose_copy_cannot_be_made_says_why_and_leaves_the_session_there() {
    let origin = Origin::new();
    let (mini, book, made) = continued_and_back(&origin).await;
    with_a_copy_paused_before_it_was_made(&book, &made).await;

    let refused = book
        .try_call("session.bring", json!({ "session": made["id"], "message": "Back here" }))
        .await
        .unwrap_err();
    assert!(refused.starts_with("copy_failed"), "{refused}");
    assert!(refused.contains("moonlet/fix-cart is checked out in"), "{refused}");
    let own: Vec<Value> = mini.call("session.list", json!({})).await;
    assert!(own.iter().any(|s| s["id"] == made["id"]), "still studio-mini's");
}

/// Stops `book`'s copy of `made` and starts it again while the session's
/// branch is checked out in `book`'s own clone, so the copy pauses before
/// it is made, with no folder. Gives that clone.
async fn with_a_copy_paused_before_it_was_made(book: &Daemon, made: &Value) -> PathBuf {
    let copies: Vec<Value> = book.call("sync.list", json!({})).await;
    let copy = copies.iter().find(|c| c["session"] == made["id"]).unwrap()["id"].clone();
    let _: Value = book.call("sync.stop", json!({ "copy": copy })).await;
    let repo = book.home.path().join("src/shop");
    git_in(&repo, &["checkout", "-q", "moonlet/fix-cart"]);
    let _: Value = book.call("sync.start", json!({ "session": made["id"] })).await;
    within(Duration::from_secs(30), "the copy paused with no folder", || async {
        let copies: Vec<Value> = book.call("sync.list", json!({})).await;
        copies
            .iter()
            .any(|c| c["session"] == made["id"] && c["state"]["kind"] == json!("paused") && c["path"] == json!(""))
    })
    .await;
    repo
}

/// Brings `made` from `mini` to `book` with a message, which must work: the
/// session is `book`'s, on its own branch, and its agent gets the message.
async fn brought_here(mini: &Daemon, book: &Daemon, made: &Value) {
    let back: Value = book
        .call("session.bring", json!({ "session": made["id"], "message": "Back here" }))
        .await;
    assert_eq!(back["id"], made["id"]);
    let on = std::process::Command::new("git")
        .args(["branch", "--show-current"])
        .current_dir(back["path"].as_str().unwrap())
        .output()
        .unwrap();
    assert_eq!(String::from_utf8_lossy(&on.stdout).trim(), "moonlet/fix-cart");
    let own: Vec<Value> = book.call("session.list", json!({})).await;
    assert!(own.iter().any(|s| s["id"] == made["id"]), "{own:?}");
    within(Duration::from_secs(30), "no longer studio-mini's", || async {
        let there: Vec<Value> = mini.call("session.list", json!({})).await;
        there.iter().all(|s| s["id"] != made["id"])
    })
    .await;
    within(Duration::from_secs(30), "the message on the MacBook", || async {
        agent_log(book, "claude-user").contains("Back here")
    })
    .await;
}

#[tokio::test]
async fn a_bring_that_cannot_take_the_session_in_keeps_its_copy() {
    let origin = Origin::new();
    let (_mini, book, made) = continued_and_back(&origin).await;
    let copies: Vec<Value> = book.call("sync.list", json!({})).await;
    let copy = copies.iter().find(|c| c["session"] == made["id"]).unwrap().clone();
    // The MacBook cannot save its sessions.
    let blocked = Unsaveable::new(book.home.path().join("state.json"));

    let refused = book
        .try_call("session.bring", json!({ "session": made["id"] }))
        .await
        .unwrap_err();
    assert!(refused.starts_with("failed"), "{refused}");
    // Its copy is still kept, in the same folder.
    let copies: Vec<Value> = book.call("sync.list", json!({})).await;
    let kept = copies.iter().find(|c| c["id"] == copy["id"]).expect("the copy is kept");
    assert_eq!(kept["path"], copy["path"]);
    drop(blocked);
}

#[tokio::test]
async fn a_bring_whose_mac_fails_after_the_hand_over_leaves_the_session_running_on_the_central_host() {
    let origin = Origin::new();
    let (mini, book, made) = continued_and_back(&origin).await;
    // The MacBook cannot save its sessions, so it fails to take the
    // session in once studio-mini has already given it up.
    let blocked = Unsaveable::new(book.home.path().join("state.json"));

    let refused = book
        .try_call("session.bring", json!({ "session": made["id"] }))
        .await
        .unwrap_err();
    assert!(refused.starts_with("failed"), "{refused}");
    drop(blocked);

    // studio-mini runs it again, on its own branch.
    let own: Vec<Value> = mini.call("session.list", json!({})).await;
    let back = own
        .iter()
        .find(|s| s["id"] == made["id"])
        .unwrap_or_else(|| panic!("studio-mini's again: {own:?}"));
    assert_eq!(back["branch"], json!("moonlet/fix-cart"));
    let on = std::process::Command::new("git")
        .args(["branch", "--show-current"])
        .current_dir(back["path"].as_str().unwrap())
        .output()
        .unwrap();
    assert_eq!(String::from_utf8_lossy(&on.stdout).trim(), "moonlet/fix-cart");
    // Its chat is not paused: a message reaches the agent there.
    let chat = back["terminals"][0].clone();
    let _: Value = mini
        .call("chat.send", json!({ "id": chat, "text": "Still on studio-mini" }))
        .await;
    within(
        Duration::from_secs(30),
        "the message on studio-mini",
        || async { agent_log(&mini, "claude-user").contains("Still on studio-mini") },
    )
    .await;
    // The account names studio-mini its owner, as the MacBook sees it.
    within(
        Duration::from_secs(10),
        "studio-mini's on the MacBook",
        || async {
            with_copies(&book)
                .await
                .iter()
                .any(|s| s["id"] == made["id"] && s["owner"]["worker"] == json!(MINI))
        },
    )
    .await;
}

/// Waits until exactly one of studio-mini `mini` and the MacBook `book`
/// runs session `made`, the one the account names its owner on both, and
/// its chat there takes a message; gives that one's worker id.
async fn one_runs_it(mini: &Daemon, book: &Daemon, made: &Value) -> &'static str {
    let (owner, chat) = within_value(
        Duration::from_secs(150),
        "one host running fix-cart, the one the account names",
        || async {
            // With its chat going on there.
            let own = |list: Vec<Value>| list.into_iter().find(|s| s["id"] == made["id"] && s["terminals"][0].is_u64());
            let named = |list: Vec<Value>| list.into_iter().find(|s| s["id"] == made["id"]).map(|s| s["owner"]["worker"].clone());
            let on_mini = own(mini.call("session.list", json!({})).await);
            let on_book = own(book.call("session.list", json!({})).await);
            match (on_mini, on_book) {
                (Some(s), None) if named(with_copies(book).await) == Some(json!(MINI)) => {
                    Some((MINI, s["terminals"][0].clone()))
                }
                (None, Some(s)) if named(with_copies(mini).await) == Some(json!(BOOK)) => {
                    Some((BOOK, s["terminals"][0].clone()))
                }
                _ => None,
            }
        },
    )
    .await;
    let runs = if owner == MINI { mini } else { book };
    let _: Value = runs
        .call("chat.send", json!({ "id": chat, "text": "Still going" }))
        .await;
    within(Duration::from_secs(30), "the message reaching the agent", || async {
        agent_log(runs, "claude-user").contains("Still going")
    })
    .await;
    owner
}

#[tokio::test]
async fn a_bring_whose_answer_is_lost_ends_with_one_host_running_the_session() {
    let origin = Origin::new();
    let (mini, book, made, network) = continued_and_back_through_a_network(&origin).await;
    // studio-mini gives the session up, and the network goes down before
    // its answer reaches the MacBook; it is back soon after, the answer
    // lost for good. It is back only once studio-mini has closed the
    // MacBook's connection, as it does after missed pings: back sooner, the
    // test's network would carry on that connection with the answer's
    // bytes missing, which a real one never does.
    within(Duration::from_secs(10), "the MacBook linked to studio-mini", || async {
        let linked: Vec<Value> = mini.call("worker.list", json!({})).await;
        linked.iter().any(|w| w["id"] == json!(BOOK))
    })
    .await;
    network.cut_after("session.take");
    let (brought, _) = tokio::join!(
        book.try_call("session.bring", json!({ "session": made["id"], "message": "Back here" })),
        async {
            within(
                Duration::from_secs(30),
                "studio-mini giving fix-cart up, its answer dropped and the MacBook's link closed",
                || async {
                    let theirs: Vec<Value> = mini.call("session.list", json!({})).await;
                    let linked: Vec<Value> = mini.call("worker.list", json!({})).await;
                    theirs.iter().all(|s| s["id"] != made["id"])
                        && network.dropped("\"transcripts\"")
                        && linked.iter().all(|w| w["id"] != json!(BOOK))
                },
            )
            .await;
            network.cut_back();
        }
    );
    assert!(brought.is_err(), "{brought:?}");

    // Without the user doing anything, one host runs it, and the account
    // says which.
    one_runs_it(&mini, &book, &made).await;
    // A bring from here works as ever.
    if !book.call::<Vec<Value>>("session.list", json!({})).await.iter().any(|s| s["id"] == made["id"]) {
        brought_here(&mini, &book, &made).await;
    }
}

#[tokio::test]
async fn a_bring_that_cannot_note_its_take_never_sends_it() {
    let origin = Origin::new();
    let (mini, book, made) = continued_and_back(&origin).await;
    // The MacBook cannot write down the take.
    let blocked = Unsaveable::new(book.home.path().join("takes.json"));
    let refused = book
        .try_call("session.bring", json!({ "session": made["id"] }))
        .await
        .unwrap_err();
    assert!(refused.contains("cannot note the take"), "{refused}");
    // studio-mini never heard of it: it runs the session as before.
    assert!(!session_on(&mini, &made).await.is_null());
    assert_eq!(owner_on(&book, &made).await, json!(MINI));
    drop(blocked);
}

#[tokio::test]
async fn a_bring_cut_off_by_the_macs_daemon_stopping_ends_with_one_host_running_the_session() {
    cut_off_by_the_macs_daemon_stopping(false).await;
}

#[tokio::test]
async fn a_session_an_older_version_left_given_to_the_mac_and_not_taken_in_goes_on_on_the_central_host() {
    cut_off_by_the_macs_daemon_stopping(true).await;
}

/// A bring cut off by the MacBook's daemon stopping, after studio-mini gave
/// the session up and before the MacBook took it in; with `older`, the
/// MacBook kept no note of the take, as a version from before kept none.
async fn cut_off_by_the_macs_daemon_stopping(older: bool) {
    let origin = Origin::new();
    let (mini, mut book, made, network) = continued_and_back_through_a_network(&origin).await;
    // studio-mini gives the session up; its answer never reaches the
    // MacBook, whose daemon stops before it takes the session in.
    network.cut_after("session.take");
    let mut app = book.app().await;
    let bring = {
        let session = made["id"].clone();
        tokio::spawn(async move { app.request::<Value, Value>("session.bring", json!({ "session": session })).await })
    };
    within(Duration::from_secs(30), "studio-mini giving fix-cart up", || async {
        let theirs: Vec<Value> = mini.call("session.list", json!({})).await;
        theirs.iter().all(|s| s["id"] != made["id"])
    })
    .await;
    book.stop();
    assert!(bring.await.unwrap().is_err());
    if older {
        std::fs::remove_file(book.home.path().join("takes.json")).unwrap();
    }

    // It starts again with the network back.
    network.cut_back();
    book.restart().await;
    one_runs_it(&mini, &book, &made).await;
}

#[tokio::test]
async fn a_hand_back_not_delivered_at_first_is_sent_again_and_the_central_host_runs_the_session() {
    let origin = Origin::new();
    let (mini, book, made, network) = continued_and_back_through_a_network(&origin).await;
    // The MacBook cannot save its sessions, so it fails to take the
    // session in once studio-mini has given it up; and the link fails as
    // it hands the session back.
    let blocked = Unsaveable::new(book.home.path().join("state.json"));
    network.lose("session.give_back");
    let refused = book
        .try_call("session.bring", json!({ "session": made["id"] }))
        .await
        .unwrap_err();
    assert!(refused.starts_with("failed"), "{refused}");
    drop(blocked);

    // The MacBook links again and hands it back: studio-mini runs it.
    assert_eq!(one_runs_it(&mini, &book, &made).await, MINI);
}

#[tokio::test]
async fn a_transcript_that_cannot_be_fetched_leaves_the_members_as_it_is() {
    let origin = Origin::new();
    let (mini, book, made) = continued_and_back(&origin).await;
    // studio-mini's transcript is a link, which it never reads through.
    let own: Vec<Value> = mini.call("session.list", json!({})).await;
    let there = own.iter().find(|s| s["id"] == made["id"]).unwrap()["path"].clone();
    let theirs = project_folder(&mini, Path::new(there.as_str().unwrap())).join(format!("{CONVERSATION}.jsonl"));
    let aside = theirs.with_extension("aside");
    std::fs::rename(&theirs, &aside).unwrap();
    std::os::unix::fs::symlink(&aside, &theirs).unwrap();
    // The MacBook already has some of the conversation where it goes.
    let copies: Vec<Value> = book.call("sync.list", json!({})).await;
    let here = PathBuf::from(copies.iter().find(|c| c["session"] == made["id"]).unwrap()["path"].as_str().unwrap());
    within(Duration::from_secs(30), "the copy's folder", || async { here.join(".git").exists() }).await;
    let ours = project_folder(&book, &here);
    std::fs::create_dir_all(&ours).unwrap();
    std::fs::write(ours.join(format!("{CONVERSATION}.jsonl")), "{\"type\":\"user\"}\n").unwrap();

    let _: Value = book
        .call("session.bring", json!({ "session": made["id"] }))
        .await;
    assert_eq!(
        std::fs::read_to_string(ours.join(format!("{CONVERSATION}.jsonl"))).unwrap(),
        "{\"type\":\"user\"}\n"
    );
}

/// Gives the workspace of session `made` on `d` a new Claude profile.
async fn switch_profile(d: &Daemon, made: &Value) {
    let own: Vec<Value> = d.call("session.list", json!({})).await;
    let ws = own.iter().find(|s| s["id"] == made["id"]).unwrap()["workspace_id"].clone();
    let folder = claude_home(d).with_file_name("claude-work");
    let profile: Value = d.call("profile.create", json!({ "name": "Work", "path": folder })).await;
    let _: Value = d
        .call("workspace.update", json!({ "id": ws, "claude_profile": profile["id"] }))
        .await;
}

/// X33: a session whose host switched profiles moves with the conversation
/// its chat had, though no message carried it to the new profile yet.
#[tokio::test]
async fn a_session_brought_right_after_a_profile_switch_keeps_its_conversation() {
    let origin = Origin::new();
    let (mini, book, made) = continued_and_back(&origin).await;
    let own: Vec<Value> = mini.call("session.list", json!({})).await;
    let there = own.iter().find(|s| s["id"] == made["id"]).unwrap()["path"].clone();
    let theirs = project_folder(&mini, Path::new(there.as_str().unwrap())).join(format!("{CONVERSATION}.jsonl"));
    std::fs::write(&theirs, "{\"type\":\"user\",\"uuid\":\"last\"}\n").unwrap();
    switch_profile(&mini, &made).await;

    let _: Value = book.call("session.bring", json!({ "session": made["id"] })).await;

    let own: Vec<Value> = book.call("session.list", json!({})).await;
    let here = project_folder(&book, &path_of(own.iter().find(|s| s["id"] == made["id"]).unwrap()));
    assert_eq!(std::fs::read_to_string(here.join(format!("{CONVERSATION}.jsonl"))).unwrap(), "{\"type\":\"user\",\"uuid\":\"last\"}\n");
}

/// X33: the central host gets a conversation from the profile it is still
/// in, after a switch no message followed yet.
#[tokio::test]
async fn a_transcript_reaches_the_central_host_right_after_a_profile_switch() {
    let origin = Origin::new();
    let (mini, addr, book) = agents_not_linked(&origin, true).await;
    origin.add_to(&mini).await;
    let project = origin.add_to(&book).await;
    let made = session_with_a_turn(&book, &project).await;
    let theirs = project_folder(&book, &path_of(&made)).join(format!("{CONVERSATION}.jsonl"));
    std::fs::write(theirs, "{\"type\":\"user\",\"uuid\":\"last\"}\n").unwrap();
    switch_profile(&book, &made).await;

    link(&book, &mini, &addr).await;

    let copy = copy_of(&mini, &made).await;
    reads(&project_folder(&mini, &copy).join(format!("{CONVERSATION}.jsonl")), "{\"type\":\"user\",\"uuid\":\"last\"}\n").await;
}

#[tokio::test]
async fn a_brought_back_transcript_is_never_written_through_a_link_on_the_member() {
    let origin = Origin::new();
    let (_mini, book, made) = continued_and_back(&origin).await;
    // Something on the MacBook put a link where the conversation's folder goes.
    let copies: Vec<Value> = book.call("sync.list", json!({})).await;
    let here = PathBuf::from(copies.iter().find(|c| c["session"] == made["id"]).unwrap()["path"].as_str().unwrap());
    within(Duration::from_secs(30), "the copy's folder", || async { here.join(".git").exists() }).await;
    let ours = project_folder(&book, &here);
    std::fs::create_dir_all(&ours).unwrap();
    // The copy is the session's own worktree kept where it was (X73), so
    // the conversation's folder from before may be there: the link
    // replaces it.
    let _ = std::fs::remove_dir_all(ours.join(CONVERSATION));
    let elsewhere = tempfile::tempdir().unwrap();
    std::os::unix::fs::symlink(elsewhere.path(), ours.join(CONVERSATION)).unwrap();

    let _: Value = book
        .call("session.bring", json!({ "session": made["id"] }))
        .await;
    assert!(!elsewhere.path().join("tool-results/toolu_01.txt").exists());
    // The resumed agent may make its own empty folders there as it starts;
    // the daemon writes files, and none may go through the link.
    let mut files = Vec::new();
    let mut folders = vec![elsewhere.path().to_path_buf()];
    while let Some(dir) = folders.pop() {
        for e in std::fs::read_dir(&dir).unwrap().flatten() {
            let path = e.path();
            if path.is_dir() {
                folders.push(path);
            } else {
                files.push(path);
            }
        }
    }
    assert_eq!(files, Vec::<PathBuf>::new(), "nothing written through the link");
}

#[tokio::test]
async fn a_member_going_to_sleep_hands_its_running_session_to_the_central_host() {
    let origin = Origin::new();
    let (mini, book) = pair_with_agents_as(&origin, false).await;
    origin.add_to(&mini).await;
    let project = origin.add_to(&book).await;
    let made = session_with_a_turn(&book, &project).await;
    let agent = made["terminals"][0].clone();
    copy_of(&mini, &made).await;
    let _: Value = book
        .call("chat.send", json!({ "id": agent, "text": "HOLD on" }))
        .await;
    within(
        Duration::from_secs(30),
        "the running turn on studio-mini",
        || async {
            mini.try_call("session.copy", json!({ "session": made["id"] }))
                .await
                .is_ok_and(|i| i["chats"][0]["state"]["status"] == json!("working"))
        },
    )
    .await;

    // The lid closes.
    let _: Value = book
        .call("power.simulate", json!({ "event": "sleep" }))
        .await;
    let own: Vec<Value> = mini.call("session.list", json!({})).await;
    assert!(
        own.iter().any(|s| s["id"] == made["id"]),
        "studio-mini runs it now"
    );
    within(Duration::from_secs(30), "the note on studio-mini", || async {
        agent_log(&mini, "claude-user").contains(
            "This session moved from MacBook to studio-mini because MacBook went to sleep, and your last turn was cut off.",
        )
    })
    .await;
    // The MacBook lets go of it and keeps a live copy instead.
    within(
        Duration::from_secs(30),
        "the MacBook following it",
        || async {
            let own: Vec<Value> = book.call("session.list", json!({})).await;
            let copies: Vec<Value> = book.call("sync.list", json!({})).await;
            own.iter().all(|s| s["id"] != made["id"])
                && copies.iter().any(|c| c["session"] == made["id"])
        },
    )
    .await;
    // The cut-off turn ends on studio-mini, and nobody types into it there.
    within(Duration::from_secs(30), "the turn ended on studio-mini", || async {
        let theirs: Vec<Value> = mini.call("session.list", json!({})).await;
        let Some(s) = theirs.iter().find(|s| s["id"] == made["id"]) else { return false };
        let st: Value = mini.call("chat.state", json!({ "id": s["terminals"][0] })).await;
        st["status"] == json!("done")
    })
    .await;

    // Nothing comes back while the MacBook sleeps, for longer than a look
    // or two takes.
    tokio::time::sleep(Duration::from_secs(12)).await;
    let theirs: Vec<Value> = mini.call("session.list", json!({})).await;
    assert!(theirs.iter().any(|s| s["id"] == made["id"]), "brought back while the MacBook sleeps");

    // The MacBook wakes: the session comes back to it, where it was.
    let _: Value = book
        .call("power.simulate", json!({ "event": "wake" }))
        .await;
    within(Duration::from_secs(60), "fix-cart back on the MacBook", || async {
        let own: Vec<Value> = book.call("session.list", json!({})).await;
        let theirs: Vec<Value> = mini.call("session.list", json!({})).await;
        own.iter().any(|s| s["id"] == made["id"] && s["path"] == made["path"])
            && theirs.iter().all(|s| s["id"] != made["id"])
    })
    .await;
}

/// The MacBook's chat in `made`, its turn started with `text`, and
/// `queued` sent during it, once studio-mini's copy of it shows both.
async fn waiting_with_a_queued_message(
    mini: &Daemon,
    book: &Daemon,
    made: &Value,
    text: &str,
    status: &str,
    queued: &str,
) {
    let agent = made["terminals"][0].clone();
    let _: Value = book.call("chat.send", json!({ "id": agent, "text": text })).await;
    within(Duration::from_secs(30), "the turn on the MacBook", || async {
        let st: Value = book.call("chat.state", json!({ "id": agent })).await;
        st["status"] == json!(status)
    })
    .await;
    let _: Value = book.call("chat.send", json!({ "id": agent, "text": queued })).await;
    within(
        Duration::from_secs(30),
        "the queued message in studio-mini's copy",
        || async {
            mini.try_call("session.copy", json!({ "session": made["id"] }))
                .await
                .is_ok_and(|i| {
                    let st = &i["chats"][0]["state"];
                    st["status"] == json!(status) && st["queued"][0]["text"] == json!(queued)
                })
        },
    )
    .await;
}

/// The chat studio-mini continues session `made` with, once it runs it.
async fn continued_chat(mini: &Daemon, made: &Value) -> Value {
    within_value(Duration::from_secs(30), "studio-mini running it", || async {
        let own: Vec<Value> = mini.call("session.list", json!({})).await;
        own.iter().find(|s| s["id"] == made["id"]).map(|s| s["terminals"][0].clone())
    })
    .await
}

/// The texts of the messages `d`'s agents were sent, in order.
fn sent_to_agents(d: &Daemon) -> Vec<String> {
    agent_log(d, "claude-user")
        .lines()
        .filter_map(|l| serde_json::from_str::<Value>(l).ok())
        .map(|v| v["message"]["content"][0]["text"].as_str().unwrap_or_default().to_string())
        .collect()
}

const NOT_DELIVERED: &str = "Not delivered: Claude stopped before reading this message.";

/// How the central host's note begins for a turn a sleep cut off.
const NOTE: &str = "This session moved from MacBook to studio-mini because MacBook went to sleep, and your last turn was cut off. The last tool call may not have finished: check its effects before running it again.";

#[tokio::test]
async fn a_plan_open_as_the_mac_sleeps_is_open_on_the_central_host_and_its_approval_goes_on_there() {
    let origin = Origin::new();
    let (mini, book) = pair_with_agents_as(&origin, false).await;
    origin.add_to(&mini).await;
    let project = origin.add_to(&book).await;
    let made = session_with_a_turn(&book, &project).await;
    copy_of(&mini, &made).await;
    waiting_with_a_queued_message(&mini, &book, &made, "PLAN it", "blocked", "And the tests").await;

    // The lid closes while the plan waits for approval.
    let _: Value = book
        .call("power.simulate", json!({ "event": "sleep" }))
        .await;
    let chat = continued_chat(&mini, &made).await;
    // The plan is open there, the message still queued, and no agent runs
    // until the plan is answered.
    let st: Value = mini.call("chat.state", json!({ "id": chat })).await;
    assert_eq!(st["status"], json!("blocked"));
    assert_eq!(st["pending"][0]["tool"], json!("ExitPlanMode"));
    assert_eq!(st["queued"][0]["text"], json!("And the tests"));
    assert!(st["items"].as_array().unwrap().iter().all(|i| i["text"] != json!(NOT_DELIVERED)));
    assert_eq!(agent_log(&mini, "claude-args"), "", "an agent started before the answer");

    // Approved from the phone, through studio-mini.
    let ask = st["pending"][0]["id"].clone();
    let _: Value = mini
        .call("chat.permission", json!({ "id": chat, "ask": ask, "decision": "allow" }))
        .await;
    within(Duration::from_secs(30), "the approval, then the queued message", || async {
        sent_to_agents(&mini).len() >= 2
    })
    .await;
    let sent = sent_to_agents(&mini);
    assert_eq!(sent.len(), 2, "{sent:?}");
    assert!(sent[0].starts_with(NOTE), "{sent:?}");
    assert!(sent[0].ends_with(".\n\nI approve your plan. Go ahead with it."), "{sent:?}");
    assert_eq!(sent[1], "And the tests");
    assert!(agent_log(&mini, "claude-args").contains(&format!("--resume {CONVERSATION}")));
}

#[tokio::test]
async fn a_message_queued_as_the_mac_sleeps_goes_to_the_agent_on_the_central_host_after_the_note() {
    let origin = Origin::new();
    let (mini, book) = pair_with_agents_as(&origin, false).await;
    origin.add_to(&mini).await;
    let project = origin.add_to(&book).await;
    let made = session_with_a_turn(&book, &project).await;
    copy_of(&mini, &made).await;
    waiting_with_a_queued_message(&mini, &book, &made, "QUEUE on", "working", "And the tests").await;

    let _: Value = book
        .call("power.simulate", json!({ "event": "sleep" }))
        .await;
    let chat = continued_chat(&mini, &made).await;
    within(Duration::from_secs(30), "the note, then the queued message", || async {
        sent_to_agents(&mini).len() >= 2
    })
    .await;
    let sent = sent_to_agents(&mini);
    assert_eq!(sent.len(), 2, "{sent:?}");
    assert!(sent[0].starts_with(NOTE), "{sent:?}");
    assert_eq!(sent[1], "And the tests");
    let st: Value = mini.call("chat.state", json!({ "id": chat })).await;
    assert!(st["items"].as_array().unwrap().iter().all(|i| i["text"] != json!(NOT_DELIVERED)));
}

#[tokio::test]
async fn a_session_someone_typed_into_on_the_central_host_while_the_mac_slept_stays_there() {
    let origin = Origin::new();
    let (mini, book) = pair_with_agents_as(&origin, false).await;
    origin.add_to(&mini).await;
    let project = origin.add_to(&book).await;
    let made = session_with_a_turn(&book, &project).await;
    let agent = made["terminals"][0].clone();
    copy_of(&mini, &made).await;
    let _: Value = book
        .call("chat.send", json!({ "id": agent, "text": "HOLD on" }))
        .await;
    within(
        Duration::from_secs(30),
        "the running turn on studio-mini",
        || async {
            mini.try_call("session.copy", json!({ "session": made["id"] }))
                .await
                .is_ok_and(|i| i["chats"][0]["state"]["status"] == json!("working"))
        },
    )
    .await;
    let _: Value = book
        .call("power.simulate", json!({ "event": "sleep" }))
        .await;
    // On studio-mini, from the phone, the user asks for more.
    let chat = within_value(Duration::from_secs(30), "the turn ended on studio-mini", || async {
        let theirs: Vec<Value> = mini.call("session.list", json!({})).await;
        let s = theirs.iter().find(|s| s["id"] == made["id"])?;
        let st: Value = mini.call("chat.state", json!({ "id": s["terminals"][0] })).await;
        (st["status"] == json!("done")).then(|| s["terminals"][0].clone())
    })
    .await;
    let _: Value = mini
        .call("chat.send", json!({ "id": chat, "text": "And the tests" }))
        .await;
    within(Duration::from_secs(30), "that turn ended on studio-mini", || async {
        let st: Value = mini.call("chat.state", json!({ "id": chat })).await;
        st["status"] == json!("done") && agent_log(&mini, "claude-user").contains("And the tests")
    })
    .await;

    let _: Value = book
        .call("power.simulate", json!({ "event": "wake" }))
        .await;
    // Longer than a look or two takes: it stays on studio-mini.
    tokio::time::sleep(Duration::from_secs(15)).await;
    let theirs: Vec<Value> = mini.call("session.list", json!({})).await;
    assert!(theirs.iter().any(|s| s["id"] == made["id"]), "brought back though used on studio-mini");
    let own: Vec<Value> = book.call("session.list", json!({})).await;
    assert!(own.iter().all(|s| s["id"] != made["id"]));
}

#[tokio::test]
async fn a_session_whose_commits_diverged_while_the_mac_slept_stays_there_until_brought() {
    let origin = Origin::new();
    let (mini, book) = pair_with_agents_as(&origin, false).await;
    origin.add_to(&mini).await;
    let project = origin.add_to(&book).await;
    let made = session_with_a_turn(&book, &project).await;
    let agent = made["terminals"][0].clone();
    copy_of(&mini, &made).await;
    let _: Value = book
        .call("chat.send", json!({ "id": agent, "text": "HOLD on" }))
        .await;
    within(Duration::from_secs(30), "the running turn on studio-mini", || async {
        mini.try_call("session.copy", json!({ "session": made["id"] }))
            .await
            .is_ok_and(|i| i["chats"][0]["state"]["status"] == json!("working"))
    })
    .await;
    let _: Value = book
        .call("power.simulate", json!({ "event": "sleep" }))
        .await;
    let there = within_value(Duration::from_secs(30), "the turn ended on studio-mini", || async {
        let theirs: Vec<Value> = mini.call("session.list", json!({})).await;
        let s = theirs.iter().find(|s| s["id"] == made["id"])?;
        let st: Value = mini.call("chat.state", json!({ "id": s["terminals"][0] })).await;
        (st["status"] == json!("done")).then(|| PathBuf::from(s["path"].as_str().unwrap()))
    })
    .await;
    // Meanwhile each side commits on its own.
    let commit = |dir: &Path, file: &str, text: &str| {
        std::fs::write(dir.join(file), text).unwrap();
        git_in(dir, &["add", "-A"]);
        git_in(dir, &["-c", "user.email=t@moonlet.test", "-c", "user.name=t", "commit", "-qm", text.trim()]);
    };
    commit(&there, "src/mini.ts", "on studio-mini\n");
    commit(&path_of(&made), "src/book.ts", "on the MacBook\n");

    let _: Value = book
        .call("power.simulate", json!({ "event": "wake" }))
        .await;
    // Longer than a look or two takes: it stays on studio-mini, and no
    // branch of this Mac's commits is made behind the user's back.
    tokio::time::sleep(Duration::from_secs(15)).await;
    let theirs: Vec<Value> = mini.call("session.list", json!({})).await;
    assert!(theirs.iter().any(|s| s["id"] == made["id"]), "came back by itself though diverged");
    let repo = book.home.path().join("src/shop");
    assert_eq!(git_out(&repo, &["branch", "--list", "moonlet/fix-cart-this-mac"]), "");

    // Typed into, it comes, with this Mac's commits on their own branch.
    let back: Value = book
        .call("session.bring", json!({ "session": made["id"] }))
        .await;
    assert_eq!(back["kept_on"], json!("moonlet/fix-cart-this-mac"));
}

#[tokio::test]
async fn a_session_pinned_on_the_central_host_while_the_mac_slept_stays_there() {
    let origin = Origin::new();
    let (mini, book) = pair_with_agents_as(&origin, false).await;
    origin.add_to(&mini).await;
    let project = origin.add_to(&book).await;
    let made = session_with_a_turn(&book, &project).await;
    let agent = made["terminals"][0].clone();
    copy_of(&mini, &made).await;
    start_turn(&book, &agent).await;
    let _: Value = book
        .call("power.simulate", json!({ "event": "sleep" }))
        .await;
    within(Duration::from_secs(30), "the turn ended on studio-mini", || async {
        let theirs: Vec<Value> = mini.call("session.list", json!({})).await;
        let Some(s) = theirs.iter().find(|s| s["id"] == made["id"]) else { return false };
        let st: Value = mini.call("chat.state", json!({ "id": s["terminals"][0] })).await;
        st["status"] == json!("done")
    })
    .await;
    // Kept on studio-mini with Run only on…, as the user chose.
    let _: Value = book
        .call("session.move", json!({ "session": made["id"], "to": MINI }))
        .await;
    let _: Value = book
        .call("power.simulate", json!({ "event": "wake" }))
        .await;
    tokio::time::sleep(Duration::from_secs(15)).await;
    let theirs: Vec<Value> = mini.call("session.list", json!({})).await;
    assert!(theirs.iter().any(|s| s["id"] == made["id"]), "brought back though kept on studio-mini");
}

#[tokio::test]
async fn the_first_start_of_this_version_brings_back_the_untouched_sessions_the_central_host_runs() {
    let origin = Origin::new();
    let (mini, mut book, made) = continued_and_back(&origin).await;
    let theirs: Vec<Value> = mini.call("session.list", json!({})).await;
    assert!(theirs.iter().any(|s| s["id"] == made["id"]));
    // As an older version left it: it handed every session over at every
    // sleep, and never looked back.
    book.stop();
    // The file as 0.1.42 left it: no sessions to bring back, no look back.
    std::fs::write(
        book.home.path().join("session-copies.json"),
        r#"{ "sent": {}, "held": {}, "forced": {}, "files": {} }"#,
    )
    .unwrap();
    book.restart().await;
    within(Duration::from_secs(60), "fix-cart back on the MacBook", || async {
        let own: Vec<Value> = book.call("session.list", json!({})).await;
        let theirs: Vec<Value> = mini.call("session.list", json!({})).await;
        own.iter().any(|s| s["id"] == made["id"]) && theirs.iter().all(|s| s["id"] != made["id"])
    })
    .await;
}

#[tokio::test]
async fn a_session_whose_last_copy_cannot_be_sent_stays_on_the_mac_at_sleep() {
    use std::os::unix::fs::PermissionsExt;
    let origin = Origin::new();
    let (mini, book) = pair_with_agents_as(&origin, false).await;
    origin.add_to(&mini).await;
    let project = origin.add_to(&book).await;
    let made = session_with_a_turn(&book, &project).await;
    let agent = made["terminals"][0].clone();
    copy_of(&mini, &made).await;
    // At work, so it would go, were its last copy sent.
    start_turn(&book, &agent).await;
    // A file git cannot read: the session's last copy cannot be made.
    let locked = path_of(&made).join("locked.txt");
    std::fs::write(&locked, "new work").unwrap();
    std::fs::set_permissions(&locked, std::fs::Permissions::from_mode(0o000)).unwrap();

    let _: Value = book
        .call("power.simulate", json!({ "event": "sleep" }))
        .await;
    std::fs::set_permissions(&locked, std::fs::Permissions::from_mode(0o644)).unwrap();
    let theirs: Vec<Value> = mini.call("session.list", json!({})).await;
    assert!(
        theirs.iter().all(|s| s["id"] != made["id"]),
        "studio-mini does not continue from an older copy"
    );
    let own: Vec<Value> = book.call("session.list", json!({})).await;
    assert!(own.iter().any(|s| s["id"] == made["id"]), "the MacBook keeps it");
}

#[tokio::test]
async fn a_session_not_handed_over_before_sleep_goes_on_here_after_waking() {
    let origin = Origin::new();
    let (mini, book) = pair_with_agents_as(&origin, false).await;
    origin.add_to(&mini).await;
    let project = origin.add_to(&book).await;
    let made = session_with_a_turn(&book, &project).await;
    let agent = made["terminals"][0].clone();
    // studio-mini is gone: nothing to hand the session to.
    drop(mini);

    let _: Value = book
        .call("power.simulate", json!({ "event": "sleep" }))
        .await;
    let _: Value = book
        .call("power.simulate", json!({ "event": "wake" }))
        .await;
    let _: Value = book
        .call("chat.send", json!({ "id": agent, "text": "Again" }))
        .await;
    within(Duration::from_secs(30), "a turn after waking", || async {
        let st: Value = book.call("chat.state", json!({ "id": agent })).await;
        st["status"] == json!("done") && agent_log(&book, "claude-user").contains("Again")
    })
    .await;
}

#[tokio::test]
async fn an_idle_session_stays_on_the_mac_through_sleep() {
    let origin = Origin::new();
    let (mini, book) = pair_with_agents_as(&origin, false).await;
    origin.add_to(&mini).await;
    let project = origin.add_to(&book).await;
    // Its turn ended: nothing runs, waits or is queued.
    let made = session_with_a_turn(&book, &project).await;
    let agent = made["terminals"][0].clone();
    copy_of(&mini, &made).await;
    within(
        Duration::from_secs(30),
        "the checkpoint on studio-mini",
        || async {
            mini.try_call("session.copy", json!({ "session": made["id"] }))
                .await
                .is_ok_and(|i| !i["checkpoint"].is_null())
        },
    )
    .await;

    // A short idle sleep, the lid open.
    let _: Value = book
        .call("power.simulate", json!({ "event": "sleep" }))
        .await;
    let theirs: Vec<Value> = mini.call("session.list", json!({})).await;
    assert!(theirs.iter().all(|s| s["id"] != made["id"]), "handed to studio-mini");
    let _: Value = book
        .call("power.simulate", json!({ "event": "wake" }))
        .await;
    // Still the MacBook's, and its agent answers here.
    tokio::time::sleep(Duration::from_secs(2)).await;
    let own: Vec<Value> = book.call("session.list", json!({})).await;
    assert!(own.iter().any(|s| s["id"] == made["id"]), "no longer the MacBook's own");
    let _: Value = book
        .call("chat.send", json!({ "id": agent, "text": "Again" }))
        .await;
    within(Duration::from_secs(30), "a turn after waking", || async {
        let st: Value = book.call("chat.state", json!({ "id": agent })).await;
        st["status"] == json!("done") && agent_log(&book, "claude-user").contains("Again")
    })
    .await;
}

#[tokio::test]
async fn a_session_the_central_host_took_while_the_mac_slept_is_not_resumed_at_wake() {
    taken_while_asleep_then_woken(Network::cut_back).await;
}

#[tokio::test]
async fn a_link_that_stays_silent_after_the_wake_is_made_again_before_agents_go_on() {
    // The MacBook wakes on another network: the link from before the sleep
    // still looks up, but nothing it sends gets an answer, nor is it closed.
    taken_while_asleep_then_woken(Network::back_as_another).await;
}

#[tokio::test]
async fn a_link_that_keeps_sending_but_answers_nothing_for_30_s_is_made_again() {
    let origin = Origin::new();
    // studio-mini pings every second, so the link never goes 2 s without
    // bytes; the MacBook's wake waits up to 45 s for its answer.
    let ping = [("MOONLET_WORKER_PING_MS", "1000")];
    let wait = [("MOONLET_TEST_UNREACHABLE_MS", "45000")];
    let (mini, addr, book) = agents_not_linked_as(&origin, false, None, &ping, &wait).await;
    let network = Network::framed_to(&addr).await;
    link_through(&book, &mini, &addr, &network.addr).await;
    within(Duration::from_secs(30), "the MacBook linked", || async {
        let info: Value = book.call("link.get", json!({})).await;
        info["state"]["kind"] == json!("connected")
    })
    .await;
    let _: Value = book.call("power.simulate", json!({ "event": "sleep" })).await;

    // From now on studio-mini answers nothing, but its pings keep coming.
    let before = network.links();
    network.lose_answers();
    let lost = std::time::Instant::now();
    let made_again = async {
        loop {
            if network.links() > before {
                return Some(lost.elapsed());
            }
            if lost.elapsed() > Duration::from_secs(50) {
                return None;
            }
            tokio::time::sleep(Duration::from_millis(100)).await;
        }
    };
    let (_, took): (Value, _) = tokio::join!(book.call("power.simulate", json!({ "event": "wake" })), made_again);
    let took = took.expect("the link was not made again within 50 s");
    // Not at the first unanswered check 2 s in, as the pings show the link
    // alive, but once the wake's first check, sent as the answers were
    // lost, has waited 30 s with no answer; plus up to one check of 2 s.
    assert!(took >= Duration::from_secs(20) && took < Duration::from_secs(40), "made again after {took:?}");
}

#[tokio::test]
async fn a_link_idle_for_long_whose_next_answer_comes_late_is_not_made_again() {
    let origin = Origin::new();
    // studio-mini pings every half second, so bytes keep coming, even in
    // the wake's last check, cut to what is left of its 5 s; the MacBook
    // asks nothing by itself for 10 minutes.
    let ping = [("MOONLET_WORKER_PING_MS", "500")];
    let quiet = [("MOONLET_ACCOUNT_RESYNC_MS", "600000")];
    let (mini, addr, book) = agents_not_linked_as(&origin, false, None, &ping, &quiet).await;
    let network = Network::framed_to(&addr).await;
    link_through(&book, &mini, &addr, &network.addr).await;
    within(Duration::from_secs(30), "the MacBook linked", || async {
        let info: Value = book.call("link.get", json!({})).await;
        info["state"]["kind"] == json!("connected")
    })
    .await;
    let _: Value = book.call("power.simulate", json!({ "event": "sleep" })).await;
    let before = network.links();

    // Idle for 35 s, with no request waiting, however long since the last
    // answer. Then the wake's checks are each answered 3 s late, past their
    // 2 s, while the pings show the link alive: it is not made again.
    tokio::time::sleep(Duration::from_secs(35)).await;
    network.answer_late(Duration::from_secs(3));
    let _: Value = book.call("power.simulate", json!({ "event": "wake" })).await;
    tokio::time::sleep(Duration::from_secs(3)).await;
    assert_eq!(network.links(), before, "the link was made again");
}

/// The MacBook sleeps with its session's turn over, so it hands nothing
/// over. The network goes down, studio-mini takes the session as from the
/// phone, the network comes back as `back` makes it, and the MacBook
/// wakes: its agent must never go on.
async fn taken_while_asleep_then_woken(back: fn(&Network)) {
    let origin = Origin::new();
    let (mini, book, network) = pair_with_agents_through_a_network(&origin).await;
    origin.add_to(&mini).await;
    let project = origin.add_to(&book).await;
    let made = session_with_a_turn(&book, &project).await;
    copy_of(&mini, &made).await;
    within(
        Duration::from_secs(30),
        "the checkpoint on studio-mini",
        || async {
            mini.try_call("session.copy", json!({ "session": made["id"] }))
                .await
                .is_ok_and(|i| !i["checkpoint"].is_null())
        },
    )
    .await;
    let _: Value = book
        .call("power.simulate", json!({ "event": "sleep" }))
        .await;
    let agents = agent_processes(&book);
    assert!(!agents.is_empty() && agents.iter().all(|(_, stat)| stat.starts_with('T')), "{agents:?}");

    // The MacBook sleeps on with no network, having handed nothing over.
    // studio-mini stops hearing from it, and the user continues the
    // session there, as from the phone.
    network.cut(true);
    unreachable(&mini, &made).await;
    let _: Value = mini
        .call("session.continue_here", json!({ "session": made["id"] }))
        .await;
    // The MacBook wakes with the network back. Its link still looks up,
    // and its record still names it the owner.
    back(&network);
    let _: Value = book
        .call("power.simulate", json!({ "event": "wake" }))
        .await;
    // Its agent never goes on: it stays stopped until the MacBook lets
    // go of the session, which ends it.
    within(
        Duration::from_secs(30),
        "the MacBook to let go of the session",
        || async {
            let agents = agent_processes(&book);
            assert!(
                agents.iter().all(|(_, stat)| stat.starts_with('T') || stat.starts_with('Z')),
                "the MacBook's agent went on: {agents:?}"
            );
            agents.is_empty() && has_live_copy(&book, &made).await
        },
    )
    .await;
    let own: Vec<Value> = book.call("session.list", json!({})).await;
    assert!(own.iter().all(|s| s["id"] != made["id"]), "still the MacBook's own");
}

/// A busy session of the MacBook's, its turn running on the MacBook and
/// in studio-mini's copy.
async fn busy_session(mini: &Daemon, book: &Daemon, project: &str) -> Value {
    busy_session_named(mini, book, project, "fix-cart").await
}

/// [`busy_session`], called `name`.
async fn busy_session_named(mini: &Daemon, book: &Daemon, project: &str, name: &str) -> Value {
    let made = session_with_a_turn_named(book, project, name).await;
    let agent = made["terminals"][0].clone();
    copy_of(mini, &made).await;
    let _: Value = book
        .call("chat.send", json!({ "id": agent, "text": "HOLD on" }))
        .await;
    within(
        Duration::from_secs(30),
        "the running turn on studio-mini",
        || async {
            mini.try_call("session.copy", json!({ "session": made["id"] }))
                .await
                .is_ok_and(|i| i["chats"][0]["state"]["status"] == json!("working"))
        },
    )
    .await;
    made
}

/// Waits until session `made` is back on the MacBook `book`, in its own
/// worktree, and no longer on studio-mini.
async fn back_on_the_mac(mini: &Daemon, book: &Daemon, made: &Value) {
    within(Duration::from_secs(90), "fix-cart back on the MacBook", || async {
        let own: Vec<Value> = book.call("session.list", json!({})).await;
        let theirs: Vec<Value> = mini.call("session.list", json!({})).await;
        own.iter().any(|s| s["id"] == made["id"] && s["path"] == made["path"])
            && theirs.iter().all(|s| s["id"] != made["id"])
    })
    .await;
}

/// Makes every snapshot of `worktree` from now on take `secs` seconds, as
/// a large pack or a slow disk would make its last changes slow to send:
/// a clean filter that sleeps, for a file only this worktree has.
fn slow_to_send(worktree: &Path, secs: u32) {
    git(worktree, &["config", "filter.slow.clean", &format!("sleep {secs}; cat")]);
    std::fs::write(worktree.join(".gitattributes"), "*.slow filter=slow\n").unwrap();
    std::fs::write(worktree.join("notes.slow"), "slow\n").unwrap();
}

#[tokio::test]
async fn a_busy_session_is_handed_over_before_an_idle_one_slow_to_send() {
    let origin = Origin::new();
    let (mini, book, _network) = pair_with_agents_through_a_network_holding(&origin, Some("6000")).await;
    origin.add_to(&mini).await;
    let project = origin.add_to(&book).await;
    let idle = new_session(&book, &project, "notes").await;
    copy_of(&mini, &idle).await;
    let made = busy_session(&mini, &book, &project).await;

    // The lid closes while the idle session's last changes would take
    // longer than the whole hold to send.
    slow_to_send(&path_of(&idle), 20);
    let _: Value = book
        .call("power.simulate", json!({ "event": "sleep" }))
        .await;
    let theirs: Vec<Value> = mini.call("session.list", json!({})).await;
    assert!(theirs.iter().any(|s| s["id"] == made["id"]), "fix-cart stayed on the MacBook");
    assert!(theirs.iter().all(|s| s["id"] != idle["id"]), "the idle session went to studio-mini");
}

#[tokio::test]
async fn a_busy_session_slow_to_send_stays_on_the_mac_and_holds_back_no_other() {
    let origin = Origin::new();
    let (mini, book, _network) = pair_with_agents_through_a_network_holding(&origin, Some("6000")).await;
    origin.add_to(&mini).await;
    let project = origin.add_to(&book).await;
    let slow = busy_session_named(&mini, &book, &project, "fix-search").await;
    let made = busy_session(&mini, &book, &project).await;

    // The lid closes while fix-search's last changes would take longer
    // than the whole hold to send.
    slow_to_send(&path_of(&slow), 20);
    let _: Value = book
        .call("power.simulate", json!({ "event": "sleep" }))
        .await;
    let theirs: Vec<Value> = mini.call("session.list", json!({})).await;
    assert!(theirs.iter().any(|s| s["id"] == made["id"]), "fix-cart stayed on the MacBook");
    // studio-mini never continues fix-search from a copy short of its last
    // changes: it stays the MacBook's, for the next wake.
    assert!(theirs.iter().all(|s| s["id"] != slow["id"]), "fix-search went to studio-mini");
    let own: Vec<Value> = book.call("session.list", json!({})).await;
    assert!(own.iter().any(|s| s["id"] == slow["id"]), "fix-search is no longer the MacBook's");
}

#[tokio::test]
async fn a_session_taken_for_a_sleep_whose_answer_never_came_comes_back_after_the_wake() {
    let origin = Origin::new();
    let (mini, book, network) = pair_with_agents_through_a_network_holding(&origin, Some("4000")).await;
    origin.add_to(&mini).await;
    let project = origin.add_to(&book).await;
    let made = busy_session(&mini, &book, &project).await;

    // The lid closes: the hand-over reaches studio-mini, and the network
    // goes down before its answer reaches the MacBook, which sleeps once
    // its hold runs out.
    network.cut_after("session.yield");
    let _: Value = book
        .call("power.simulate", json!({ "event": "sleep" }))
        .await;
    within(Duration::from_secs(30), "studio-mini running fix-cart", || async {
        let theirs: Vec<Value> = mini.call("session.list", json!({})).await;
        theirs.iter().any(|s| s["id"] == made["id"])
    })
    .await;

    // The MacBook wakes with the network back: once the turn ends on
    // studio-mini, nobody having typed there, the session comes back.
    network.cut_back();
    let _: Value = book
        .call("power.simulate", json!({ "event": "wake" }))
        .await;
    back_on_the_mac(&mini, &book, &made).await;
}

/// The MacBook woke from a sleep studio-mini took session `made` for, and
/// asked for it back while studio-mini had not opened the MacBook's new copy
/// of it: studio-mini answered that it has no such copy, and has the session
/// again. Until [`opens_the_copy`], no copy is opened there.
async fn asked_back_before_its_copy_was_opened(origin: &Origin) -> (Daemon, Daemon, Network, Value) {
    let (mini, addr, book) = agents_not_linked(origin, false).await;
    let network = Network::framed_to(&addr).await;
    link_through(&book, &mini, &addr, &network.addr).await;
    within(Duration::from_secs(30), "the MacBook linked", || async {
        let info: Value = book.call("link.get", json!({})).await;
        info["state"]["kind"] == json!("connected")
    })
    .await;
    origin.add_to(&mini).await;
    let project = origin.add_to(&book).await;
    let made = busy_session(&mini, &book, &project).await;
    let _: Value = book.call("power.simulate", json!({ "event": "sleep" })).await;
    within(Duration::from_secs(30), "studio-mini running fix-cart", || async {
        let theirs: Vec<Value> = mini.call("session.list", json!({})).await;
        theirs.iter().any(|s| s["id"] == made["id"])
    })
    .await;
    network.leave_unanswered(Some("sync.open"));
    let _: Value = book.call("power.simulate", json!({ "event": "wake" })).await;
    within(Duration::from_secs(90), "fix-cart handed back to studio-mini", || async { network.asked("session.give_back") > 0 }).await;
    (mini, book, network, made)
}

/// The MacBook links again, and studio-mini opens its copy of `made`.
async fn opens_the_copy(book: &Daemon, network: &Network, made: &Value) {
    opens_the_copy_leaving(book, network, made, None).await;
}

/// [`opens_the_copy`], the MacBook's requests for `unanswered` left so.
async fn opens_the_copy_leaving(book: &Daemon, network: &Network, made: &Value, unanswered: Option<&'static str>) {
    network.leave_unanswered(unanswered);
    let links = network.links();
    network.cut(true);
    tokio::time::sleep(Duration::from_millis(500)).await;
    network.cut_back();
    within(Duration::from_secs(30), "the MacBook linked again", || async { network.links() > links }).await;
    let opened = || async {
        let own: Vec<Value> = book.call("session.list", json!({})).await;
        own.iter().any(|s| s["id"] == made["id"]) || in_sync(book, made).await
    };
    within(Duration::from_secs(30), "the copy opened", opened).await;
}

/// X73: asked for before studio-mini opened the MacBook's copy of it, a
/// session taken for a sleep is asked for again, and comes back.
#[tokio::test]
async fn a_session_asked_back_before_its_copy_was_opened_comes_back_at_the_next_try() {
    let origin = Origin::new();
    let (mini, book, network, made) = asked_back_before_its_copy_was_opened(&origin).await;
    opens_the_copy(&book, &network, &made).await;
    back_on_the_mac(&mini, &book, &made).await;
}

/// X73: a file the MacBook can't read for a while keeps a session taken for
/// a sleep from coming back, and it comes back once the file can be read.
#[tokio::test]
async fn a_session_whose_copy_cannot_be_read_for_a_while_comes_back_later() {
    use std::os::unix::fs::PermissionsExt;
    let origin = Origin::new();
    let (mini, book, network, made) = asked_back_before_its_copy_was_opened(&origin).await;
    opens_the_copy_leaving(&book, &network, &made, Some("session.take")).await;
    let locked = path_of(&made).join("src/locked.ts");
    let mode = |m: u32| std::fs::set_permissions(&locked, std::fs::Permissions::from_mode(m)).unwrap();
    std::fs::write(&locked, "locked\n").unwrap();
    mode(0o000);
    let before = network.asked("session.give_back");
    network.leave_unanswered(None);
    within(Duration::from_secs(30), "fix-cart handed back again", || async { network.asked("session.give_back") > before }).await;
    mode(0o644);
    back_on_the_mac(&mini, &book, &made).await;
}

/// X73: a session coming back after a sleep whose differing file can't be
/// set aside is not taken again and again: it stays there, and the log says
/// why.
#[tokio::test]
async fn a_session_whose_version_cannot_be_set_aside_stays_there_after_a_sleep() {
    let origin = Origin::new();
    let (mini, book, network, made) = asked_back_before_its_copy_was_opened(&origin).await;
    opens_the_copy_leaving(&book, &network, &made, Some("session.take")).await;
    let (there, here) = there_and_here(&mini, &book, &made).await;
    network.cut(true);
    std::fs::write(there.join("src/both.ts"), "from studio-mini\n").unwrap();
    std::fs::write(here.join("src/both.ts"), "from the MacBook\n").unwrap();
    network.cut_back();
    within(Duration::from_secs(30), "the file to differ", || async {
        let copies: Vec<Value> = book.call("sync.list", json!({})).await;
        copies.iter().any(|c| c["session"] == made["id"] && c["differs"] == json!(["src/both.ts"]))
    })
    .await;
    let leftovers = book.home.path().join("sync-leftovers");
    std::fs::create_dir_all(&leftovers).unwrap();
    read_only(&leftovers, true);
    let back = network.asked("session.give_back");
    network.leave_unanswered(None);
    within(Duration::from_secs(60), "fix-cart handed back", || async { network.asked("session.give_back") > back }).await;
    let asked = network.asked("session.take");
    // Two more looks.
    tokio::time::sleep(Duration::from_secs(12)).await;
    read_only(&leftovers, false);
    assert_eq!(network.asked("session.take"), asked, "taken again");
    let log = std::fs::read_to_string(book.home.path().join("logs/moonletd.log")).unwrap();
    let why = log.lines().find(|l| l.contains("leaves the session where it runs")).unwrap_or_default();
    assert!(why.contains("cannot set aside studio-mini's version"), "{why}");
}

/// X73: a copy studio-mini doesn't have, however often it is asked: the
/// MacBook asks a few times, says why it stops, and asks no more.
#[tokio::test]
async fn a_session_whose_copy_is_never_opened_is_asked_back_a_few_times_only() {
    let origin = Origin::new();
    let (mini, book, network, made) = asked_back_before_its_copy_was_opened(&origin).await;
    let log = || std::fs::read_to_string(book.home.path().join("logs/moonletd.log")).unwrap();
    within(Duration::from_secs(60), "the MacBook to stop asking", || async { log().contains("leaves the session where it runs") }).await;
    let why = log().lines().find(|l| l.contains("leaves the session where it runs")).unwrap().to_string();
    assert!(why.contains("no such copy"), "{why}");
    assert_eq!(network.asked("session.take"), 4);
    // Two more looks.
    tokio::time::sleep(Duration::from_secs(12)).await;
    assert_eq!(network.asked("session.take"), 4);
    let theirs: Vec<Value> = mini.call("session.list", json!({})).await;
    assert!(theirs.iter().any(|s| s["id"] == made["id"]), "studio-mini no longer runs it");
}

/// X73: the user brings the session while it waits to be asked for again:
/// it is taken once, for the user, and the next look leaves it alone.
#[tokio::test]
async fn a_session_brought_by_hand_while_it_waits_for_the_next_try_is_taken_once() {
    let origin = Origin::new();
    let (mini, book, network, made) = asked_back_before_its_copy_was_opened(&origin).await;
    opens_the_copy(&book, &network, &made).await;
    let brought: Value = book.call("session.bring", json!({ "session": made["id"], "message": "Go on" })).await;
    assert_eq!(brought["path"], made["path"]);
    // Two more looks.
    tokio::time::sleep(Duration::from_secs(12)).await;
    back_on_the_mac(&mini, &book, &made).await;
    // The one studio-mini had no copy for, and the user's.
    assert_eq!(network.asked("session.take"), 2);
    assert_eq!(network.asked("session.give_back"), 1);
    let log = std::fs::read_to_string(book.home.path().join("logs/moonletd.log")).unwrap();
    assert!(!log.contains("leaves the session where it runs"), "the MacBook gave up on it");
}

/// Waits until studio-mini `mini` runs session `made`, continued with the
/// note that the MacBook went to sleep.
async fn continued_for_the_sleep(mini: &Daemon, made: &Value) {
    within(Duration::from_secs(60), "studio-mini continuing fix-cart", || async {
        let theirs: Vec<Value> = mini.call("session.list", json!({})).await;
        theirs.iter().any(|s| s["id"] == made["id"])
            && agent_log(mini, "claude-user").contains("because MacBook went to sleep")
    })
    .await;
}

#[tokio::test]
async fn a_hand_over_that_could_not_be_sent_before_the_sleep_is_sent_at_the_wake() {
    let origin = Origin::new();
    let (mini, book, network) = pair_with_agents_through_a_network_holding(&origin, Some("3000")).await;
    origin.add_to(&mini).await;
    let project = origin.add_to(&book).await;
    let made = busy_session(&mini, &book, &project).await;

    // The lid closes with no network: nothing reaches studio-mini.
    network.cut(true);
    let _: Value = book
        .call("power.simulate", json!({ "event": "sleep" }))
        .await;
    let theirs: Vec<Value> = mini.call("session.list", json!({})).await;
    assert!(theirs.iter().all(|s| s["id"] != made["id"]), "studio-mini runs it already");

    // A wake with the network, as a dark wake in a bag: the hand-over goes
    // now, and the session comes back once its turn there ends.
    network.cut_back();
    let _: Value = book
        .call("power.simulate", json!({ "event": "wake" }))
        .await;
    continued_for_the_sleep(&mini, &made).await;
    back_on_the_mac(&mini, &book, &made).await;
}

#[tokio::test]
async fn a_session_taken_for_a_sleep_whose_answer_the_daemon_never_heard_comes_back_after_its_start() {
    let origin = Origin::new();
    let (mini, mut book, network) = pair_with_agents_through_a_network_holding(&origin, Some("4000")).await;
    origin.add_to(&mini).await;
    let project = origin.add_to(&book).await;
    let made = busy_session(&mini, &book, &project).await;
    network.cut_after("session.yield");
    let _: Value = book
        .call("power.simulate", json!({ "event": "sleep" }))
        .await;
    continued_for_the_sleep(&mini, &made).await;

    // The daemon stops before the wake, its agent with it, and starts
    // again with the network back: the session comes back once its turn
    // there ends.
    for (pid, _) in agent_processes(&book) {
        let _ = std::process::Command::new("kill").args(["-9", &pid]).status();
    }
    book.restart().await;
    network.cut_back();
    back_on_the_mac(&mini, &book, &made).await;
}

#[tokio::test]
async fn a_hand_over_still_unsent_when_the_mac_wakes_without_the_central_host_is_dropped_and_its_agent_goes_on() {
    let origin = Origin::new();
    let (mini, book, network) = pair_with_agents_through_a_network_holding(&origin, Some("3000")).await;
    origin.add_to(&mini).await;
    let project = origin.add_to(&book).await;
    let made = busy_session(&mini, &book, &project).await;
    network.cut(true);
    let _: Value = book
        .call("power.simulate", json!({ "event": "sleep" }))
        .await;

    // The Mac wakes with no network: no answer to wait for, so its agent
    // goes on, as offline work does.
    let _: Value = book
        .call("power.simulate", json!({ "event": "wake" }))
        .await;
    let agents = agent_processes(&book);
    assert!(!agents.is_empty() && agents.iter().all(|(_, stat)| !stat.starts_with('T')), "{agents:?}");

    // The network comes back while the user works here: the session is
    // this Mac's again, and the old hand-over never goes.
    network.cut_back();
    within(Duration::from_secs(30), "the MacBook linked again", || async {
        let info: Value = book.call("link.get", json!({})).await;
        info["state"]["kind"] == json!("connected")
    })
    .await;
    tokio::time::sleep(Duration::from_secs(12)).await;
    assert!(
        !agent_log(&mini, "claude-user").contains("because MacBook went to sleep"),
        "handed over after the user went on here"
    );
    let theirs: Vec<Value> = mini.call("session.list", json!({})).await;
    assert!(theirs.iter().all(|s| s["id"] != made["id"]), "studio-mini runs it");
    let own: Vec<Value> = book.call("session.list", json!({})).await;
    assert!(own.iter().any(|s| s["id"] == made["id"]), "no longer the MacBook's own");
}

#[tokio::test]
async fn a_hand_over_whose_turn_a_restart_cut_off_stays_on_the_mac() {
    let origin = Origin::new();
    let (mini, mut book, network) = pair_with_agents_through_a_network_holding(&origin, Some("3000")).await;
    origin.add_to(&mini).await;
    let project = origin.add_to(&book).await;
    let made = busy_session(&mini, &book, &project).await;
    network.cut(true);
    let _: Value = book
        .call("power.simulate", json!({ "event": "sleep" }))
        .await;

    // The daemon stops with the hand-over unsent, cutting the turn off, and
    // starts again with the network back: nothing waits in the session now.
    for (pid, _) in agent_processes(&book) {
        let _ = std::process::Command::new("kill").args(["-9", &pid]).status();
    }
    book.restart().await;
    network.cut_back();
    within(Duration::from_secs(30), "the MacBook linked again", || async {
        let info: Value = book.call("link.get", json!({})).await;
        info["state"]["kind"] == json!("connected")
    })
    .await;
    tokio::time::sleep(Duration::from_secs(12)).await;
    let theirs: Vec<Value> = mini.call("session.list", json!({})).await;
    assert!(theirs.iter().all(|s| s["id"] != made["id"]), "handed over though idle here");
    let own: Vec<Value> = book.call("session.list", json!({})).await;
    assert!(own.iter().any(|s| s["id"] == made["id"]), "no longer the MacBook's own");
}

// --- Move to…, pins and Take over anyway (X73) ---------------------------

#[allow(dead_code)]
fn owner_of_copy<'a>(copies: &'a [Value], session: &Value) -> Option<&'a Value> {
    copies
        .iter()
        .find(|s| s["id"] == session["id"])
        .map(|s| &s["owner"])
}

#[tokio::test]
async fn a_session_moved_to_the_central_host_stays_there() {
    let origin = Origin::new();
    let (mini, book) = pair_with_agents_as(&origin, false).await;
    origin.add_to(&mini).await;
    let project = origin.add_to(&book).await;
    let made = session_with_a_turn(&book, &project).await;
    copy_of(&mini, &made).await;
    within(
        Duration::from_secs(30),
        "the checkpoint on studio-mini",
        || async {
            mini.try_call("session.copy", json!({ "session": made["id"] }))
                .await
                .is_ok_and(|i| !i["checkpoint"].is_null())
        },
    )
    .await;

    let _: Value = book
        .call("session.move", json!({ "session": made["id"], "to": MINI }))
        .await;
    let own: Vec<Value> = mini.call("session.list", json!({})).await;
    assert!(own.iter().any(|s| s["id"] == made["id"]));
    // Pinned there: typing on the MacBook does not bring it back.
    within(
        Duration::from_secs(30),
        "a live copy on the MacBook",
        || async {
            let copies: Vec<Value> = book.call("sync.list", json!({})).await;
            copies
                .iter()
                .any(|c| c["session"] == made["id"] && !c["path"].as_str().unwrap_or("").is_empty())
        },
    )
    .await;
    let refused = book
        .try_call("session.bring", json!({ "session": made["id"] }))
        .await
        .unwrap_err();
    assert!(refused.starts_with("pinned"), "{refused}");
}

#[tokio::test]
async fn a_session_moved_to_this_mac_stays_through_sleep_until_unpinned() {
    let origin = Origin::new();
    let (mini, book, made) = continued_and_back(&origin).await;
    let _: Value = book
        .call("session.move", json!({ "session": made["id"], "to": BOOK }))
        .await;
    let own: Vec<Value> = book.call("session.list", json!({})).await;
    assert!(own.iter().any(|s| s["id"] == made["id"]));
    // Listed as kept here, once the central host's pin arrives.
    within(Duration::from_secs(30), "kept on the MacBook", || async {
        let own: Vec<Value> = book.call("session.list", json!({})).await;
        own.iter()
            .any(|s| s["id"] == made["id"] && s["pinned"] == json!(BOOK))
    })
    .await;
    // At work through both sleeps, so only its pin keeps it.
    let own: Vec<Value> = book.call("session.list", json!({})).await;
    let agent = own.iter().find(|s| s["id"] == made["id"]).unwrap()["terminals"][0].clone();
    start_turn(&book, &agent).await;

    // Pinned here: going to sleep keeps it.
    let _: Value = book
        .call("power.simulate", json!({ "event": "sleep" }))
        .await;
    let mini_own: Vec<Value> = mini.call("session.list", json!({})).await;
    assert!(mini_own.iter().all(|s| s["id"] != made["id"]));
    let _: Value = book
        .call("power.simulate", json!({ "event": "wake" }))
        .await;

    // Unpinned, the next sleep hands it over.
    let _: Value = book
        .call("session.unpin", json!({ "session": made["id"] }))
        .await;
    // The central host's unpin reaches the MacBook with its next news.
    tokio::time::sleep(Duration::from_secs(2)).await;
    let _: Value = book
        .call("power.simulate", json!({ "event": "sleep" }))
        .await;
    let mini_own: Vec<Value> = mini.call("session.list", json!({})).await;
    assert!(mini_own.iter().any(|s| s["id"] == made["id"]));
}

#[tokio::test]
async fn a_session_whose_last_copy_cannot_be_sent_is_not_moved_to_the_central_host() {
    use std::os::unix::fs::PermissionsExt;
    let origin = Origin::new();
    let (mini, book) = pair_with_agents_as(&origin, false).await;
    origin.add_to(&mini).await;
    let project = origin.add_to(&book).await;
    let made = session_with_a_turn(&book, &project).await;
    copy_of(&mini, &made).await;
    // A file git cannot read: the session's last copy cannot be made.
    let locked = path_of(&made).join("locked.txt");
    std::fs::write(&locked, "new work").unwrap();
    std::fs::set_permissions(&locked, std::fs::Permissions::from_mode(0o000)).unwrap();

    let moved = book
        .try_call("session.move", json!({ "session": made["id"], "to": MINI }))
        .await;
    std::fs::set_permissions(&locked, std::fs::Permissions::from_mode(0o644)).unwrap();
    let refused = moved.unwrap_err();
    assert!(refused.starts_with("unsent"), "{refused}");
    let theirs: Vec<Value> = mini.call("session.list", json!({})).await;
    assert!(
        theirs.iter().all(|s| s["id"] != made["id"]),
        "studio-mini does not continue from an older copy"
    );
    let own: Vec<Value> = book.call("session.list", json!({})).await;
    assert!(own.iter().any(|s| s["id"] == made["id"]), "the MacBook keeps it");
}

#[tokio::test]
async fn a_session_kept_on_this_mac_moves_to_the_central_host_when_asked() {
    let origin = Origin::new();
    let (mini, book, made) = continued_and_back(&origin).await;
    let _: Value = book
        .call("session.move", json!({ "session": made["id"], "to": BOOK }))
        .await;

    let _: Value = book
        .call("session.move", json!({ "session": made["id"], "to": MINI }))
        .await;
    let mini_own: Vec<Value> = mini.call("session.list", json!({})).await;
    assert!(
        mini_own.iter().any(|s| s["id"] == made["id"]),
        "studio-mini runs it now"
    );
}

/// The state letters `ps` gives each agent process `d` runs ([`TOOL_CLAUDE`]).
fn agent_processes(d: &Daemon) -> Vec<(String, String)> {
    let script = claude_home(d).parent().unwrap().join("bin").join("claude");
    let out = std::process::Command::new("ps")
        .args(["-axo", "pid=,stat=,command="])
        .output()
        .unwrap();
    String::from_utf8_lossy(&out.stdout)
        .lines()
        .filter(|l| l.contains(&*script.to_string_lossy()))
        .filter_map(|l| {
            let mut f = l.split_whitespace();
            Some((f.next()?.to_string(), f.next()?.to_string()))
        })
        .collect()
}

#[tokio::test]
async fn a_session_brought_here_is_listed_as_this_macs_own_before_the_account_says_so() {
    let origin = Origin::new();
    let (_mini, mut book, made) = continued_and_back(&origin).await;
    // The MacBook hears no account news as it happens: the record naming
    // it the owner comes later.
    book.env.push((
        "MOONLET_TEST_IGNORE_ACCOUNT_EVENTS".to_string(),
        "1".to_string(),
    ));
    book.restart().await;
    within(Duration::from_secs(30), "a live copy on the MacBook", || has_live_copy(&book, &made)).await;
    within(Duration::from_secs(30), "the MacBook linked again", || async {
        let info: Value = book.call("link.get", json!({})).await;
        info["state"]["kind"] == json!("connected")
    })
    .await;
    let _: Value = book
        .call("session.bring", json!({ "session": made["id"] }))
        .await;
    let own: Vec<Value> = book.call("session.list", json!({})).await;
    assert!(own.iter().any(|s| s["id"] == made["id"]), "brought here, yet not listed as the MacBook's own");
}

#[tokio::test]
async fn moving_a_running_session_now_stops_its_agent_on_this_mac() {
    let origin = Origin::new();
    let (mini, mut book) = pair_with_agents_as(&origin, false).await;
    // The MacBook hears no account news as it happens, so it does not
    // let go of the session at once: what its agent does then shows.
    book.env.push((
        "MOONLET_TEST_IGNORE_ACCOUNT_EVENTS".to_string(),
        "1".to_string(),
    ));
    book.restart().await;
    origin.add_to(&mini).await;
    let project = origin.add_to(&book).await;
    let made = session_with_a_turn(&book, &project).await;
    let agent = made["terminals"][0].clone();
    copy_of(&mini, &made).await;
    let _: Value = book
        .call("chat.send", json!({ "id": agent, "text": "HOLD on" }))
        .await;
    within(
        Duration::from_secs(30),
        "the running turn on studio-mini",
        || async {
            mini.try_call("session.copy", json!({ "session": made["id"] }))
                .await
                .is_ok_and(|i| i["chats"][0]["state"]["status"] == json!("working"))
        },
    )
    .await;

    let _: Value = book
        .call(
            "session.move",
            json!({ "session": made["id"], "to": MINI, "now": true }),
        )
        .await;
    let theirs: Vec<Value> = mini.call("session.list", json!({})).await;
    assert!(theirs.iter().any(|s| s["id"] == made["id"]), "studio-mini runs it now");
    let agents = agent_processes(&book);
    for (pid, _) in &agents {
        let _ = std::process::Command::new("kill").args(["-KILL", pid]).status();
    }
    assert!(!agents.is_empty());
    assert!(
        agents.iter().all(|(_, stat)| stat.starts_with('T')),
        "the MacBook's agent goes on: {agents:?}"
    );
}

#[tokio::test]
async fn a_session_kept_on_the_central_host_is_unpinned_from_the_mac() {
    let origin = Origin::new();
    let (_mini, book, made) = continued_and_back(&origin).await;
    let _: Value = book
        .call("session.move", json!({ "session": made["id"], "to": BOOK }))
        .await;
    let _: Value = book
        .call("session.move", json!({ "session": made["id"], "to": MINI }))
        .await;
    within(
        Duration::from_secs(30),
        "the MacBook to hear studio-mini runs it",
        || async {
            let copies = with_copies(&book).await;
            owner_of_copy(&copies, &made).is_some_and(|o| o["worker"] == json!(MINI))
        },
    )
    .await;
    // Choosing where it runs already keeps it there.
    let kept: Value = book
        .call("session.move", json!({ "session": made["id"], "to": MINI }))
        .await;
    assert_eq!(kept["id"], made["id"]);

    let _: Value = book
        .call("session.unpin", json!({ "session": made["id"] }))
        .await;
    // Unpinned, it follows the user again: the MacBook brings it back.
    within(Duration::from_secs(30), "the session brought back", || async {
        book.try_call("session.bring", json!({ "session": made["id"] }))
            .await
            .is_ok()
    })
    .await;
    let own: Vec<Value> = book.call("session.list", json!({})).await;
    assert!(own.iter().any(|s| s["id"] == made["id"]));
}

#[tokio::test]
async fn a_session_kept_on_the_central_host_moves_back_to_the_mac_when_asked() {
    let origin = Origin::new();
    let (_mini, book, made) = continued_and_back(&origin).await;
    let _: Value = book
        .call("session.move", json!({ "session": made["id"], "to": MINI }))
        .await;
    within(
        Duration::from_secs(30),
        "the MacBook to hear studio-mini keeps it",
        || async {
            let copies = with_copies(&book).await;
            owner_of_copy(&copies, &made).is_some_and(|o| o["worker"] == json!(MINI))
        },
    )
    .await;
    within(
        Duration::from_secs(30),
        "a live copy on the MacBook",
        || async {
            let copies: Vec<Value> = book.call("sync.list", json!({})).await;
            copies
                .iter()
                .any(|c| c["session"] == made["id"] && !c["path"].as_str().unwrap_or("").is_empty())
        },
    )
    .await;

    // Move to… another member changes where it is kept.
    let moved: Value = book
        .call("session.move", json!({ "session": made["id"], "to": BOOK }))
        .await;
    assert_eq!(moved["id"], made["id"]);
    let own: Vec<Value> = book.call("session.list", json!({})).await;
    assert!(own.iter().any(|s| s["id"] == made["id"]));
}

#[tokio::test]
async fn a_session_taken_over_while_the_central_host_was_offline_is_kept_when_it_is_back() {
    let origin = Origin::new();
    let (mut mini, book, made) = continued_and_back(&origin).await;
    mini.stop();
    within(Duration::from_secs(30), "studio-mini offline", || async {
        let link: Value = book.call("link.get", json!({})).await;
        link["unreachable_since"].is_u64()
    })
    .await;
    tokio::time::sleep(Duration::from_millis(1200)).await;

    let taken: Value = book
        .call("session.take_anyway", json!({ "session": made["id"] }))
        .await;
    assert_eq!(taken["id"], made["id"]);
    let own: Vec<Value> = book.call("session.list", json!({})).await;
    assert!(own.iter().any(|s| s["id"] == made["id"]));

    mini.restart().await;
    // studio-mini keeps the takeover: the MacBook owns it, studio-mini
    // keeps a copy of it.
    within(
        Duration::from_secs(30),
        "the takeover kept on studio-mini",
        || async {
            let mini_own: Vec<Value> = mini.call("session.list", json!({})).await;
            let copies = with_copies(&mini).await;
            mini_own.iter().all(|s| s["id"] != made["id"])
                && owner_of_copy(&copies, &made).is_some_and(|o| o["worker"] == json!(BOOK))
        },
    )
    .await;
    let own: Vec<Value> = book.call("session.list", json!({})).await;
    assert!(own.iter().any(|s| s["id"] == made["id"]));
}

#[tokio::test]
async fn a_takeover_that_cannot_take_the_session_in_keeps_its_copy_and_is_never_sent() {
    let origin = Origin::new();
    let (mut mini, book, made) = continued_and_back(&origin).await;
    let copies: Vec<Value> = book.call("sync.list", json!({})).await;
    let copy = copies.iter().find(|c| c["session"] == made["id"]).unwrap().clone();
    mini.stop();
    within(Duration::from_secs(30), "studio-mini offline", || async {
        let link: Value = book.call("link.get", json!({})).await;
        link["unreachable_since"].is_u64()
    })
    .await;
    tokio::time::sleep(Duration::from_millis(1200)).await;
    // The MacBook cannot save its sessions.
    let blocked = Unsaveable::new(book.home.path().join("state.json"));

    let refused = book
        .try_call("session.take_anyway", json!({ "session": made["id"] }))
        .await
        .unwrap_err();
    assert!(refused.starts_with("failed"), "{refused}");
    // Its copy is still kept, in the same folder.
    let copies: Vec<Value> = book.call("sync.list", json!({})).await;
    let kept = copies.iter().find(|c| c["id"] == copy["id"]).expect("the copy is kept");
    assert_eq!(kept["path"], copy["path"]);
    drop(blocked);

    // Back, studio-mini still runs it: no takeover was sent.
    mini.restart().await;
    within(Duration::from_secs(30), "the copy in sync again", || async {
        let copies: Vec<Value> = book.call("sync.list", json!({})).await;
        copies
            .iter()
            .any(|c| c["id"] == copy["id"] && c["state"]["kind"] == json!("in_sync"))
    })
    .await;
    tokio::time::sleep(Duration::from_secs(2)).await;
    let mini_own: Vec<Value> = mini.call("session.list", json!({})).await;
    assert!(mini_own.iter().any(|s| s["id"] == made["id"]), "{mini_own:?}");
    let own: Vec<Value> = book.call("session.list", json!({})).await;
    assert!(own.iter().all(|s| s["id"] != made["id"]), "{own:?}");
}

#[tokio::test]
async fn a_kept_takeover_stays_on_the_mac_before_the_account_names_it_the_owner() {
    let origin = Origin::new();
    let (mut mini, mut book, made) = continued_and_back(&origin).await;
    mini.stop();
    within(Duration::from_secs(30), "studio-mini offline", || async {
        let link: Value = book.call("link.get", json!({})).await;
        link["unreachable_since"].is_u64()
    })
    .await;
    tokio::time::sleep(Duration::from_millis(1200)).await;
    let _: Value = book
        .call("session.take_anyway", json!({ "session": made["id"] }))
        .await;
    // From now on the MacBook hears no account news as it happens: it
    // learns that it owns the session only at its next exchange.
    book.env.push((
        "MOONLET_TEST_IGNORE_ACCOUNT_EVENTS".to_string(),
        "1".to_string(),
    ));
    book.restart().await;

    mini.restart().await;
    within(
        Duration::from_secs(30),
        "the takeover kept on studio-mini",
        || async {
            let copies = with_copies(&mini).await;
            owner_of_copy(&copies, &made).is_some_and(|o| o["worker"] == json!(BOOK))
        },
    )
    .await;
    tokio::time::sleep(Duration::from_secs(5)).await;
    let own: Vec<Value> = book.call("session.list", json!({})).await;
    let kept = own
        .iter()
        .find(|s| s["id"] == made["id"])
        .expect("the MacBook goes on running it");
    assert!(path_of(kept).is_dir());
}

#[tokio::test]
async fn a_session_kept_on_the_central_host_can_be_taken_over_anyway_and_is_kept_here_then() {
    let origin = Origin::new();
    let (mut mini, book, made) = continued_and_back(&origin).await;
    // Kept on studio-mini, where it runs.
    let _: Value = book
        .call("session.move", json!({ "session": made["id"], "to": MINI }))
        .await;
    mini.stop();
    within(Duration::from_secs(30), "studio-mini offline", || async {
        let link: Value = book.call("link.get", json!({})).await;
        link["unreachable_since"].is_u64()
    })
    .await;
    tokio::time::sleep(Duration::from_millis(1200)).await;
    let _: Value = book
        .call("session.take_anyway", json!({ "session": made["id"] }))
        .await;

    mini.restart().await;
    within(
        Duration::from_secs(30),
        "the takeover kept on studio-mini",
        || async {
            let copies = with_copies(&mini).await;
            owner_of_copy(&copies, &made).is_some_and(|o| o["worker"] == json!(BOOK))
        },
    )
    .await;
    within(
        Duration::from_secs(30),
        "the MacBook to hear it runs it",
        || async {
            let copies = with_copies(&book).await;
            copies
                .iter()
                .filter(|s| s["id"] == made["id"])
                .all(|s| s["owner"].is_null())
        },
    )
    .await;
    // Kept on the MacBook now: going to sleep keeps it, at work as it is,
    // so only its pin keeps it.
    let own: Vec<Value> = book.call("session.list", json!({})).await;
    let chat = own.iter().find(|s| s["id"] == made["id"]).unwrap()["terminals"][0].clone();
    start_turn(&book, &chat).await;
    let _: Value = book
        .call("power.simulate", json!({ "event": "sleep" }))
        .await;
    let mini_own: Vec<Value> = mini.call("session.list", json!({})).await;
    assert!(mini_own.iter().all(|s| s["id"] != made["id"]));
}

/// Starts a turn on `d`'s chat `agent` that runs until stopped (`HOLD`).
async fn start_turn(d: &Daemon, agent: &Value) {
    let _: Value = d
        .call("chat.send", json!({ "id": agent, "text": "HOLD on" }))
        .await;
    within(Duration::from_secs(30), "the turn running", || async {
        let st: Value = d.call("chat.state", json!({ "id": agent })).await;
        st["status"] == json!("working")
    })
    .await;
}

const AIR: &str = "9e2b4d6f-1a3c-4e5f-8b7d-0c2e4a6b8d1f";

/// The replies a [`HandLink`] waits for, by request id.
type Waiting = std::sync::Arc<
    std::sync::Mutex<std::collections::HashMap<u64, tokio::sync::oneshot::Sender<Result<Value, String>>>>,
>;

/// A member's link to the central host made by hand, as another Mac's
/// daemon would make it: it answers the central host's pings, so it stays
/// linked, and asks what a test sends.
struct HandLink {
    out: tokio::sync::mpsc::UnboundedSender<moonlet_proto::Frame>,
    waiting: Waiting,
    next: std::sync::atomic::AtomicU64,
}

/// The address `mini` listens on for its members.
async fn listening_at(mini: &Daemon) -> String {
    let status: Value = mini.call("mobile.status", json!({})).await;
    status["listening"][0].as_str().unwrap().to_string()
}

impl HandLink {
    /// Pairs as the Mac `name` with the central host `mini` and links as
    /// worker `id`.
    async fn to(mini: &Daemon, id: &str, name: &str) -> HandLink {
        let addr = listening_at(mini).await;
        let p: MobilePairing = mini
            .call("mobile.pair_start", json!({ "kind": "desktop" }))
            .await;
        let token = moonlet_link::tailnet::pair(&[addr.clone()], &p.code, name, DeviceKind::Desktop)
            .await
            .unwrap()
            .token;
        HandLink::over(raw_linked(&addr, &token, id, "moonletd-worker").await, id, name).await
    }

    /// Links as `member`, whose daemon has stopped, with the link it had.
    async fn of(mini: &Daemon, member: &Daemon, id: &str, name: &str) -> HandLink {
        let link: Value = serde_json::from_slice(&std::fs::read(member.home.path().join("link.json")).unwrap()).unwrap();
        let token = link["central"]["token"].as_str().unwrap();
        HandLink::over(raw(&listening_at(mini).await, token, "moonletd-worker").await, id, name).await
    }

    /// Registers as worker `id` on connection `s`.
    async fn over(s: tokio::net::TcpStream, id: &str, name: &str) -> HandLink {
        use moonlet_proto::{Frame, Message, read_frame, write_frame};
        let (mut rd, mut wr) = s.into_split();
        let (out, mut outgoing) = tokio::sync::mpsc::unbounded_channel::<Frame>();
        tokio::spawn(async move {
            while let Some(f) = outgoing.recv().await {
                if write_frame(&mut wr, &f).await.is_err() {
                    return;
                }
            }
        });
        let waiting: Waiting = Default::default();
        let (pongs, replies) = (out.clone(), waiting.clone());
        tokio::spawn(async move {
            loop {
                match read_frame(&mut rd).await {
                    Ok(Some(Frame::Json(Message::Request { id, .. }))) => {
                        let _ = pongs.send(Frame::Json(Message::ok(id, json!({}))));
                    }
                    Ok(Some(Frame::Json(Message::Response { id, result, error }))) => {
                        if let Some(reply) = replies.lock().unwrap().remove(&id) {
                            let _ = reply.send(match error {
                                Some(e) => Err(format!("{}: {}", e.code, e.message)),
                                None => Ok(result.unwrap_or(Value::Null)),
                            });
                        }
                    }
                    Ok(Some(_)) => {}
                    _ => return,
                }
            }
        });
        let link = HandLink { out, waiting, next: 1.into() };
        link.ask("worker.register", registration(id, name)).await.unwrap();
        link
    }

    /// Sends `pack` as transfer `transfer`, for a request to name.
    fn send_pack(&self, transfer: u32, pack: &[u8]) {
        for f in moonlet_proto::pack_frames(transfer, pack) {
            self.out.send(f).unwrap();
        }
    }

    async fn ask(&self, method: &str, params: Value) -> Result<Value, String> {
        let id = self.next.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let (tx, rx) = tokio::sync::oneshot::channel();
        self.waiting.lock().unwrap().insert(id, tx);
        let req = moonlet_proto::Message::Request { id, method: method.to_string(), params };
        self.out.send(moonlet_proto::Frame::Json(req)).unwrap();
        tokio::time::timeout(Duration::from_secs(30), rx)
            .await
            .expect("no reply")
            .unwrap_or_else(|_| Err("the link closed".to_string()))
    }
}

#[tokio::test]
async fn a_takeover_from_a_member_that_never_lost_the_central_host_is_not_forced() {
    let origin = Origin::new();
    let (mini, book) = pair_with_agents_as(&origin, false).await;
    origin.add_to(&mini).await;
    let project = origin.add_to(&book).await;
    let made = session_with_a_turn(&book, &project).await;
    copy_of(&mini, &made).await;
    within(
        Duration::from_secs(30),
        "the checkpoint on studio-mini",
        || async {
            mini.try_call("session.copy", json!({ "session": made["id"] }))
                .await
                .is_ok_and(|i| !i["checkpoint"].is_null())
        },
    )
    .await;
    // The MacBook Air is linked before the session reaches studio-mini, and
    // stays linked.
    let air = HandLink::to(&mini, AIR, "MacBook Air").await;
    let _: Value = book
        .call("session.move", json!({ "session": made["id"], "to": MINI }))
        .await;

    // Made at ownership number 1, moved once: 2. Kept on studio-mini, it
    // is not taken, whatever the Air says.
    let take = json!({ "session": made["id"], "epoch": 2, "now": false, "forced": true });
    let refused = air.ask("session.take", take.clone()).await.unwrap_err();
    assert!(refused.starts_with("pinned"), "{refused}");

    // Unpinned, with a turn running there, it waits for the turn.
    let _: Value = book
        .call("session.unpin", json!({ "session": made["id"] }))
        .await;
    let own: Vec<Value> = mini.call("session.list", json!({})).await;
    let chat = own.iter().find(|s| s["id"] == made["id"]).unwrap()["terminals"][0].clone();
    let _: Value = mini
        .call("chat.send", json!({ "id": chat, "text": "HOLD there" }))
        .await;
    within(
        Duration::from_secs(30),
        "a turn running on studio-mini",
        || async {
            let st: Value = mini.call("chat.state", json!({ "id": chat })).await;
            st["status"] == json!("working")
        },
    )
    .await;
    let busy = air.ask("session.take", take).await.unwrap_err();
    assert!(busy.starts_with("busy"), "{busy}");
    let mini_own: Vec<Value> = mini.call("session.list", json!({})).await;
    assert!(mini_own.iter().any(|s| s["id"] == made["id"]), "studio-mini still runs it");
}

const PRO: &str = "5a7c9e1b-3d5f-4a8c-9e0b-2d4f6a8c0e1a";

/// Session `made` as studio-mini `mini` runs it; null when it does not.
async fn session_on(mini: &Daemon, made: &Value) -> Value {
    let own: Vec<Value> = mini.call("session.list", json!({})).await;
    own.into_iter().find(|s| s["id"] == made["id"]).unwrap_or(Value::Null)
}

/// Who `d` says owns session `made`, from its list with copies.
async fn owner_on(d: &Daemon, made: &Value) -> Value {
    with_copies(d)
        .await
        .into_iter()
        .find(|s| s["id"] == made["id"])
        .map(|s| s["owner"]["worker"].clone())
        .unwrap_or(Value::Null)
}

#[tokio::test]
async fn of_two_takes_at_once_one_gets_the_session_and_the_other_stale() {
    let origin = Origin::new();
    let (mini, _book, made) = continued_and_back(&origin).await;
    assert!(!session_on(&mini, &made).await.is_null());
    let air = HandLink::to(&mini, AIR, "MacBook Air").await;
    let pro = HandLink::to(&mini, PRO, "MacBook Pro").await;

    // Continued on studio-mini at 2: both ask at 2, at once.
    let take = json!({ "session": made["id"], "epoch": 2 });
    let (a, b) = tokio::join!(air.ask("session.take", take.clone()), pro.ask("session.take", take));
    let (won, lost) = match (&a, &b) {
        (Ok(_), Err(e)) => (AIR, e.clone()),
        (Err(e), Ok(_)) => (PRO, e.clone()),
        _ => panic!("one take gets it: {a:?} {b:?}"),
    };
    assert!(lost.starts_with("stale"), "{lost}");
    within(Duration::from_secs(10), "the winner named its owner", || async {
        owner_on(&mini, &made).await == json!(won)
    })
    .await;
}

#[tokio::test]
async fn a_take_or_a_hand_back_sent_twice_has_the_effect_of_one() {
    let origin = Origin::new();
    let (mini, _book, made) = continued_and_back(&origin).await;
    let air = HandLink::to(&mini, AIR, "MacBook Air").await;

    let take = json!({ "session": made["id"], "epoch": 2 });
    let taken = air.ask("session.take", take.clone()).await.unwrap();
    assert_eq!(taken["epoch"], json!(3), "{taken}");
    // The same take again, as when its answer was lost: nothing more.
    let again = air.ask("session.take", take).await.unwrap_err();
    assert!(again.starts_with("stale"), "{again}");
    within(Duration::from_secs(10), "the Air named its owner", || async {
        owner_on(&mini, &made).await == json!(AIR)
    })
    .await;

    // Handed back, and handed back again: studio-mini runs it once.
    let back = json!({ "session": made["id"], "epoch": 3 });
    let first = air.ask("session.give_back", back.clone()).await.unwrap();
    assert_eq!(first["id"], made["id"], "{first}");
    let second = air.ask("session.give_back", back).await.unwrap();
    assert_eq!(second["id"], made["id"], "{second}");
    let own: Vec<Value> = mini.call("session.list", json!({})).await;
    assert_eq!(own.iter().filter(|s| s["id"] == made["id"]).count(), 1, "{own:?}");
    assert_eq!(owner_on(&mini, &made).await, Value::Null, "studio-mini's own");
    // At 4 now: a take at 3 is stale, and one at 4 gets it.
    let stale = air.ask("session.take", json!({ "session": made["id"], "epoch": 3 })).await.unwrap_err();
    assert!(stale.starts_with("stale"), "{stale}");
    let taken = air.ask("session.take", json!({ "session": made["id"], "epoch": 4 })).await.unwrap();
    assert_eq!(taken["epoch"], json!(5), "{taken}");
}

#[tokio::test]
async fn a_give_cut_off_after_its_branch_moved_leaves_the_central_host_able_to_give_again() {
    let origin = Origin::new();
    let (mut mini, book, made) = continued_and_back(&origin).await;
    // studio-mini stopped right after it moved the session's branch to the
    // copy's own, as it gives the session up: it never gave it.
    let worktree = PathBuf::from(session_on(&mini, &made).await["path"].as_str().unwrap());
    let copy_branch = format!("moonlet-copy/{}", made["id"].as_str().unwrap());
    git_in(&worktree, &["branch", "-m", "moonlet/fix-cart", &copy_branch]);
    let before: Value = book.call("link.get", json!({})).await;
    mini.restart().await;
    // Back on the session's own branch as it starts, before any give.
    within(Duration::from_secs(30), "the worktree on moonlet/fix-cart", || async {
        git_out(&worktree, &["branch", "--show-current"]) == "moonlet/fix-cart"
    })
    .await;
    within(Duration::from_secs(60), "studio-mini's again, the MacBook linked to it again", || async {
        let link: Value = book.call("link.get", json!({})).await;
        !session_on(&mini, &made).await.is_null()
            && link["state"]["kind"] == json!("connected")
            && link["state"]["since"] != before["state"]["since"]
    })
    .await;

    brought_here(&mini, &book, &made).await;
}

/// A copy's branch left beside the session's own, as two repairs of a give
/// cut off half way that raced on one worktree leave it (git's rename is
/// not atomic): the left branch, at no commit of its own, is dropped,
/// and the next give goes.
#[tokio::test]
async fn a_copy_branch_left_beside_the_sessions_own_does_not_stop_the_next_give() {
    let origin = Origin::new();
    let (mini, book, made) = continued_and_back(&origin).await;
    let worktree = PathBuf::from(session_on(&mini, &made).await["path"].as_str().unwrap());
    let copy_branch = format!("moonlet-copy/{}", made["id"].as_str().unwrap());
    git_in(&worktree, &["branch", &copy_branch]);

    brought_here(&mini, &book, &made).await;
}

/// The same, with commits on the left branch the session's own lacks: the
/// give is refused, saying so, and the branch keeps them.
#[tokio::test]
async fn a_copy_branch_left_with_commits_of_its_own_is_kept_and_the_give_refused() {
    let origin = Origin::new();
    let (mini, book, made) = continued_and_back(&origin).await;
    let worktree = PathBuf::from(session_on(&mini, &made).await["path"].as_str().unwrap());
    let copy_branch = format!("moonlet-copy/{}", made["id"].as_str().unwrap());
    git_in(&worktree, &["branch", &copy_branch]);
    let tree = format!("{copy_branch}^{{tree}}");
    let tip = git_out(&worktree, &["-c", "user.name=t", "-c", "user.email=t@t", "commit-tree", "-p", &copy_branch, "-m", "only here", &tree]);
    git_in(&worktree, &["update-ref", &format!("refs/heads/{copy_branch}"), &tip]);

    let refused = book
        .try_call("session.bring", json!({ "session": made["id"] }))
        .await
        .unwrap_err();
    assert!(refused.contains(&format!("{copy_branch} has commits")), "{refused}");
    assert_eq!(git_out(&worktree, &["rev-parse", &copy_branch]), tip);
    assert_eq!(git_out(&worktree, &["branch", "--show-current"]), "moonlet/fix-cart");
    assert_eq!(one_runs_it(&mini, &book, &made).await, MINI);
}

#[tokio::test]
async fn a_give_cut_off_after_it_named_the_new_owner_ends_with_one_host_running_the_session() {
    give_cut_off_at("").await;
}

#[tokio::test]
async fn a_give_cut_off_half_way_through_giving_the_session_up_ends_with_one_host_running_it() {
    give_cut_off_at("half-given").await;
}

/// studio-mini stops in the middle of giving the session to the MacBook,
/// at `stage`: none once the account names the MacBook the owner, or
/// `half-given` between the two things it keeps of the give, the session
/// given up and its worktree kept as the MacBook's copy.
async fn give_cut_off_at(stage: &str) {
    let origin = Origin::new();
    let (mut mini, book, made) = continued_and_back(&origin).await;
    let home: std::collections::HashMap<_, _> = mini.env.iter().cloned().collect();
    std::fs::write(PathBuf::from(&home["HOME"]).join("stop-in-give"), stage).unwrap();
    let refused = book
        .try_call("session.bring", json!({ "session": made["id"] }))
        .await
        .unwrap_err();
    assert!(!refused.is_empty());
    mini.restart().await;

    assert_eq!(one_runs_it(&mini, &book, &made).await, MINI);
    brought_here(&mini, &book, &made).await;
}

#[tokio::test]
async fn a_wake_cut_short_by_another_sleep_leaves_the_agents_stopped() {
    let origin = Origin::new();
    let (mini, book) = pair_with_agents_as(&origin, false).await;
    origin.add_to(&mini).await;
    let project = origin.add_to(&book).await;
    let made = session_with_a_turn(&book, &project).await;
    let agent = made["terminals"][0].clone();
    // studio-mini is gone, so a wake waits a while for it.
    drop(mini);
    within(Duration::from_secs(60), "the MacBook missing studio-mini", || async {
        let info: Value = book.call("link.get", json!({})).await;
        info["state"]["kind"] != json!("connected")
    })
    .await;
    let _: Value = book
        .call("power.simulate", json!({ "event": "sleep" }))
        .await;

    // The lid opens, and closes again before the wake is done.
    let (_, _): (Value, Value) = tokio::join!(
        book.call("power.simulate", json!({ "event": "wake" })),
        async {
            tokio::time::sleep(Duration::from_secs(1)).await;
            book.call("power.simulate", json!({ "event": "sleep" }))
                .await
        },
    );
    let _: Value = book
        .call("chat.send", json!({ "id": agent, "text": "Again" }))
        .await;
    tokio::time::sleep(Duration::from_secs(3)).await;
    assert!(
        !agent_log(&book, "claude-user").contains("Again"),
        "the agent stays stopped while the MacBook sleeps"
    );
    let _: Value = book
        .call("power.simulate", json!({ "event": "wake" }))
        .await;
    within(Duration::from_secs(30), "a turn after the last wake", || async {
        agent_log(&book, "claude-user").contains("Again")
    })
    .await;
}

#[tokio::test]
async fn an_agent_started_while_the_mac_sleeps_waits_for_the_wake() {
    let origin = Origin::new();
    let (mini, mut book) = pair_with_agents_as(&origin, false).await;
    origin.add_to(&mini).await;
    let project = origin.add_to(&book).await;
    let made = session_with_a_turn(&book, &project).await;
    let agent = made["terminals"][0].clone();
    drop(mini);
    // After a restart the chat runs no agent until its next message.
    book.restart().await;

    let _: Value = book
        .call("power.simulate", json!({ "event": "sleep" }))
        .await;
    let _: Value = book
        .call("chat.send", json!({ "id": agent, "text": "Again" }))
        .await;
    tokio::time::sleep(Duration::from_secs(3)).await;
    assert!(
        !agent_log(&book, "claude-user").contains("Again"),
        "the agent waits while the MacBook sleeps"
    );
    let _: Value = book
        .call("power.simulate", json!({ "event": "wake" }))
        .await;
    within(Duration::from_secs(30), "a turn after waking", || async {
        agent_log(&book, "claude-user").contains("Again")
    })
    .await;
}

#[tokio::test]
async fn the_central_host_says_whether_it_could_continue_each_copy() {
    let origin = Origin::new();
    let (mini, book) = pair_with_agents_as(&origin, false).await;
    origin.add_to(&mini).await;
    let project = origin.add_to(&book).await;
    // A session with no conversation yet, and one after a turn.
    let quiet = new_session(&book, &project, "quiet").await;
    let talked = session_with_a_turn(&book, &project).await;
    copy_of(&mini, &quiet).await;
    copy_of(&mini, &talked).await;

    let ready = within_value(
        Duration::from_secs(30),
        "both copies ready or not",
        || async {
            let all: Vec<Value> = mini.call("session.ready", json!({})).await;
            let of = |s: &Value| all.iter().find(|r| r["session"] == s["id"]).cloned();
            match (of(&quiet), of(&talked)) {
                (Some(q), Some(t)) if t["ready"] == json!(true) => Some((q, t)),
                _ => None,
            }
        },
    )
    .await;
    assert_eq!(
        ready.0,
        json!({ "session": quiet["id"], "ready": false, "reason": "its conversation has not reached here yet" })
    );
    assert_eq!(ready.1, json!({ "session": talked["id"], "ready": true }));
}

// X74: files git ignores that moonlet copies between members, `.env` by
// default.

async fn copied_files(d: &Daemon, project: &str) -> Value {
    d.call("project.copied_files.get", json!({ "id": project }))
        .await
}

#[tokio::test]
async fn a_project_without_a_list_copies_env_and_env_star() {
    let book = mac(BOOK, "MacBook").await;
    let project = shop(&book).await;
    assert_eq!(
        copied_files(&book, &project).await,
        json!({ "patterns": [".env", ".env.*"], "cloud": false, "default": true })
    );
}

#[tokio::test]
async fn the_list_set_on_one_member_reaches_the_others() {
    // Neither member has a rule that renames the origin, so both name the
    // project alike.
    let origin = Origin::new();
    let (mini, addr) = central(&[]).await;
    let book = mac(BOOK, "MacBook").await;
    link(&book, &mini, &addr).await;
    let on_book = origin.add_to(&book).await;
    let on_mini = origin.add_to(&mini).await;
    let _: Value = book
        .call(
            "project.copied_files.set",
            json!({ "id": on_book, "patterns": [".env", "config/local.yaml"], "cloud": true }),
        )
        .await;
    within(
        Duration::from_secs(10),
        "the list on studio-mini",
        || async {
            copied_files(&mini, &on_mini).await
                == json!({ "patterns": [".env", "config/local.yaml"], "cloud": true, "default": false })
        },
    )
    .await;
}

#[tokio::test]
async fn a_list_a_members_daemon_writes_without_its_app_is_not_taken() {
    let origin = Origin::new();
    let (mini, addr) = central(&[]).await;
    let mut book = mac(BOOK, "MacBook").await;
    link(&book, &mini, &addr).await;
    let on_book = origin.add_to(&book).await;
    let on_mini = origin.add_to(&mini).await;
    let projects: Value = book.call("project.list", json!({})).await;
    let p = projects.as_array().unwrap().iter().find(|p| p["id"] == json!(on_book)).unwrap();
    let key = format!(
        "{}|{}",
        p["identity"]["origin"].as_str().unwrap_or(""),
        p["identity"]["root"].as_str().unwrap()
    );
    // Written into the MacBook's log without its app: every `.pem` file,
    // to every member.
    write_into_own_log(&mut book, "project_files", &key, "patterns", json!(["*.pem"])).await;
    // The MacBook's own slots, changed after: once studio-mini has them, it
    // has the list written before them too.
    let _: Value = book.call("link.set", json!({ "worker": { "slots": 3 } })).await;
    within(Duration::from_secs(15), "the MacBook's slots on studio-mini", || async {
        let list: Vec<Value> = mini.call("worker.settings", json!({})).await;
        list.iter().any(|e| e["worker"] == json!(BOOK) && e["slots"] == json!(3))
    })
    .await;
    assert_eq!(
        copied_files(&mini, &on_mini).await,
        json!({ "patterns": [".env", ".env.*"], "cloud": false, "default": true })
    );
    // On the MacBook, its own word counts.
    assert_eq!(copied_files(&book, &on_book).await["patterns"], json!(["*.pem"]));
    // A list its app sets reaches studio-mini.
    let _: Value = book
        .call(
            "project.copied_files.set",
            json!({ "id": on_book, "patterns": [".env", "config/local.yaml"], "cloud": true }),
        )
        .await;
    within(Duration::from_secs(15), "the app's list on studio-mini", || async {
        copied_files(&mini, &on_mini).await
            == json!({ "patterns": [".env", "config/local.yaml"], "cloud": true, "default": false })
    })
    .await;
}

#[tokio::test]
async fn only_the_macs_app_changes_the_list() {
    let book = mac(BOOK, "MacBook").await;
    let project = shop(&book).await;
    let set = json!({ "id": project, "patterns": ["secrets/*"] });
    let mut cli = moonlet_core::client::Client::connect(&book.socket, "moonlet-cli")
        .await
        .unwrap();
    let e = cli
        .request::<_, Value>("project.copied_files.set", set.clone())
        .await
        .unwrap_err();
    assert!(e.to_string().contains("forbidden"), "{e}");
    // Saying it is the app is not enough: the app sends its credential (X75).
    let mut forged = moonlet_core::client::Client::connect(&book.socket, "moonlet-app")
        .await
        .unwrap();
    let e = forged
        .request::<_, Value>("project.copied_files.set", set.clone())
        .await
        .unwrap_err();
    assert_eq!(e.to_string(), "forbidden: only the moonlet app does that");
    for bad in ["!.env", "../.env"] {
        let e = book
            .try_call(
                "project.copied_files.set",
                json!({ "id": project, "patterns": [bad] }),
            )
            .await
            .unwrap_err();
        assert!(e.contains("invalid_params"), "{bad}: {e}");
    }
    assert_eq!(copied_files(&book, &project).await["default"], json!(true));
}

fn mode(path: &Path) -> u32 {
    use std::os::unix::fs::PermissionsExt;
    std::fs::metadata(path).unwrap().permissions().mode() & 0o777
}

#[tokio::test]
async fn a_new_worktree_starts_with_its_checkouts_env() {
    let book = mac(BOOK, "MacBook").await;
    let project = shop(&book).await;
    let checkout = book.home.path().join("src/shop");
    std::fs::write(
        checkout.join(".env"),
        "DATABASE_URL=postgres://localhost/shop\n",
    )
    .unwrap();
    std::fs::create_dir_all(checkout.join("apps/web")).unwrap();
    std::fs::write(checkout.join("apps/web/.env.local"), "FLAG=1\n").unwrap();
    std::fs::write(checkout.join("notes.txt"), "not on the list\n").unwrap();
    std::fs::create_dir_all(checkout.join(".moonlet")).unwrap();
    std::fs::write(
        checkout.join(".moonlet/config.toml"),
        "setup = \"cp .env setup-saw\"\n",
    )
    .unwrap();
    let session = new_session(&book, &project, "fix-cart").await;
    let tree = path_of(&session);
    assert_eq!(
        std::fs::read_to_string(tree.join(".env")).unwrap(),
        "DATABASE_URL=postgres://localhost/shop\n"
    );
    assert_eq!(mode(&tree.join(".env")), 0o600);
    assert_eq!(
        std::fs::read_to_string(tree.join("apps/web/.env.local")).unwrap(),
        "FLAG=1\n"
    );
    assert!(!tree.join("notes.txt").exists());
    // The setup ran after the files were there.
    reads(
        &tree.join("setup-saw"),
        "DATABASE_URL=postgres://localhost/shop\n",
    )
    .await;
}

/// Where `d` runs session `made`.
async fn worktree_on(d: &Daemon, made: &Value) -> PathBuf {
    let own: Vec<Value> = d.call("session.list", json!({})).await;
    let s = own
        .iter()
        .find(|s| s["id"] == made["id"])
        .expect("the session");
    path_of(s)
}

async fn live_copy_on(d: &Daemon, made: &Value) -> PathBuf {
    let copies: Vec<Value> = d.call("sync.list", json!({})).await;
    let c = copies
        .iter()
        .find(|c| c["session"] == made["id"])
        .expect("a live copy");
    PathBuf::from(c["path"].as_str().unwrap())
}

#[tokio::test]
async fn a_sessions_env_local_reaches_the_central_copy_and_an_edit_comes_back() {
    let origin = Origin::new();
    let (mini, book, made) = continued_and_back_with(&origin, async |tree, copy| {
        std::fs::write(tree.join(".env.local"), "FLAG=book\n").unwrap();
        reads(&copy.join(".env.local"), "FLAG=book\n").await;
        assert_eq!(mode(&copy.join(".env.local")), 0o600);
    })
    .await;
    // The agent on studio-mini, which now runs it, edits the file.
    let on_mini = worktree_on(&mini, &made).await;
    assert_eq!(
        std::fs::read_to_string(on_mini.join(".env.local")).unwrap(),
        "FLAG=book\n"
    );
    std::fs::write(on_mini.join(".env.local"), "FLAG=mini\n").unwrap();
    reads(
        &live_copy_on(&book, &made).await.join(".env.local"),
        "FLAG=mini\n",
    )
    .await;
    let back: Value = book
        .call("session.bring", json!({ "session": made["id"] }))
        .await;
    assert_eq!(
        std::fs::read_to_string(path_of(&back).join(".env.local")).unwrap(),
        "FLAG=mini\n"
    );
}

#[tokio::test]
async fn a_copied_file_no_gitignore_names_never_enters_either_sides_git() {
    let origin = Origin::new();
    let (mini, _addr, book) = pair_of(&origin).await;
    let project = origin.add_to(&book).await;
    let made = new_session(&book, &project, "fix-cart").await;
    let copy = copy_of(&mini, &made).await;
    // The repository ignores nothing, but `.env.*` is on the project's list.
    let tree = path_of(&made);
    std::fs::write(tree.join(".env.development"), "API_KEY=dev-7f3a\n").unwrap();
    reads(&copy.join(".env.development"), "API_KEY=dev-7f3a\n").await;
    std::fs::write(tree.join("notes.md"), "new\n").unwrap();
    reads(&copy.join("notes.md"), "new\n").await;
    // `git hash-object` of the file's bytes.
    let blob = "e397b097b66819499a8395e6dd3e109bbd1d4709";
    for dir in [&tree, &copy] {
        let out = std::process::Command::new("git")
            .args(["cat-file", "-e", blob])
            .current_dir(dir)
            .output()
            .unwrap();
        assert!(!out.status.success(), "{} has the file in git", dir.display());
    }
}

#[tokio::test]
async fn a_file_the_owner_deletes_after_a_live_copys_mac_restarted_goes_there_too() {
    let origin = Origin::new();
    let (mini, mut book, made) = continued_and_back_with(&origin, async |tree, copy| {
        std::fs::write(tree.join(".env.local"), "FLAG=book\n").unwrap();
        reads(&copy.join(".env.local"), "FLAG=book\n").await;
    })
    .await;
    let on_mini = worktree_on(&mini, &made).await;
    std::fs::write(on_mini.join(".env.local"), "FLAG=mini\n").unwrap();
    let live = live_copy_on(&book, &made).await;
    reads(&live.join(".env.local"), "FLAG=mini\n").await;
    // A later round, so the one that brought FLAG=mini has finished.
    std::fs::write(on_mini.join(".env.test"), "TEST=1\n").unwrap();
    reads(&live.join(".env.test"), "TEST=1\n").await;
    book.restart().await;
    live_copy_on(&book, &made).await;
    std::fs::remove_file(on_mini.join(".env.local")).unwrap();
    within(
        Duration::from_secs(30),
        "the live copy's .env.local gone",
        || async { !live.join(".env.local").exists() },
    )
    .await;
}

#[tokio::test]
async fn a_file_the_owner_deletes_while_the_central_host_is_down_goes_from_its_copy() {
    let origin = Origin::new();
    let (mut mini, _addr, book) = pair_of(&origin).await;
    let project = origin.add_to(&book).await;
    let made = new_session(&book, &project, "fix-cart").await;
    let tree = path_of(&made);
    std::fs::write(tree.join(".env"), "SECRET=one\n").unwrap();
    let copy = copy_of(&mini, &made).await;
    reads(&copy.join(".env"), "SECRET=one\n").await;
    mini.stop();
    std::fs::remove_file(tree.join(".env")).unwrap();
    mini.restart().await;
    within(
        Duration::from_secs(30),
        "the copy's .env gone",
        || async { !copy.join(".env").exists() },
    )
    .await;
}

/// Every file under `dir`, by its path in it, with its text.
fn files_under(dir: &Path) -> Vec<(String, String)> {
    let mut out = Vec::new();
    let mut stack = vec![dir.to_path_buf()];
    while let Some(d) = stack.pop() {
        for e in std::fs::read_dir(&d).into_iter().flatten().flatten() {
            let p = e.path();
            if p.is_dir() {
                stack.push(p);
            } else {
                let rel = p.strip_prefix(dir).unwrap().display().to_string();
                out.push((rel, std::fs::read_to_string(&p).unwrap_or_default()));
            }
        }
    }
    out.sort();
    out
}

/// Whether any object in the repository of `dir` holds `text`.
fn in_object_store(dir: &Path, text: &str) -> bool {
    let out = std::process::Command::new("git")
        .args(["cat-file", "--batch-all-objects", "--batch", "--unordered"])
        .current_dir(dir)
        .output()
        .unwrap();
    String::from_utf8_lossy(&out.stdout).contains(text)
}

#[tokio::test]
async fn the_owners_version_wins_and_the_copys_and_a_deleted_one_are_in_leftovers() {
    let origin = Origin::new();
    let (mini, _addr, book) = pair_of(&origin).await;
    let project = origin.add_to(&book).await;
    let made = new_session(&book, &project, "fix-cart").await;
    let tree = path_of(&made);
    std::fs::write(tree.join(".env"), "SECRET=one\n").unwrap();
    let copy = copy_of(&mini, &made).await;
    reads(&copy.join(".env"), "SECRET=one\n").await;
    // Both sides change it: the owner's wins, the copy's is kept.
    std::fs::write(copy.join(".env"), "SECRET=copy\n").unwrap();
    std::fs::write(tree.join(".env"), "SECRET=two\n").unwrap();
    reads(&copy.join(".env"), "SECRET=two\n").await;
    let leftovers = mini.home.path().join("sync-leftovers");
    let kept: Vec<(String, String)> = std::fs::read_dir(&leftovers)
        .unwrap()
        .flat_map(|e| files_under(&e.unwrap().path()))
        .collect();
    assert_eq!(kept, [(".env".to_string(), "SECRET=copy\n".to_string())]);
    // Deleted on the owner, it goes on the copy, its content kept.
    std::fs::remove_file(tree.join(".env")).unwrap();
    within(Duration::from_secs(10), "the copy's .env gone", || async {
        !copy.join(".env").exists()
    })
    .await;
    let mut kept: Vec<(String, String)> = std::fs::read_dir(&leftovers)
        .unwrap()
        .flat_map(|e| files_under(&e.unwrap().path()))
        .collect();
    kept.sort();
    assert_eq!(
        kept,
        [
            (".env".to_string(), "SECRET=copy\n".to_string()),
            (".env".to_string(), "SECRET=two\n".to_string()),
        ]
    );
    for (who, dir) in [("MacBook", &tree), ("studio-mini", &copy)] {
        for secret in ["SECRET=one", "SECRET=two", "SECRET=copy"] {
            assert!(!in_object_store(dir, secret), "{secret} in {who}'s git");
        }
    }
}

/// The central host and the MacBook linked, each with a checkout of `shop`
/// that both name alike; gives the checkouts.
async fn two_checkouts(origin: &Origin) -> (Daemon, String, Daemon, PathBuf, PathBuf) {
    let (mini, addr) = central(&[]).await;
    let book = mac(BOOK, "MacBook").await;
    link(&book, &mini, &addr).await;
    origin.add_to(&mini).await;
    origin.add_to(&book).await;
    let at = |d: &Daemon| d.home.path().join("src/shop");
    let (on_mini, on_book) = (at(&mini), at(&book));
    (mini, addr, book, on_mini, on_book)
}

#[tokio::test]
async fn an_env_in_one_checkout_reaches_the_other_within_three_seconds_mode_0600() {
    let origin = Origin::new();
    let (_mini, _addr, _book, on_mini, on_book) = two_checkouts(&origin).await;
    std::fs::write(on_book.join(".env"), "DATABASE_URL=postgres://book\n").unwrap();
    within(
        Duration::from_secs(3),
        "the MacBook's .env in studio-mini's checkout",
        || async {
            std::fs::read_to_string(on_mini.join(".env"))
                .is_ok_and(|t| t == "DATABASE_URL=postgres://book\n")
        },
    )
    .await;
    assert_eq!(mode(&on_mini.join(".env")), 0o600);
    // And back: an edit on studio-mini reaches the MacBook.
    std::fs::write(on_mini.join(".env"), "DATABASE_URL=postgres://mini\n").unwrap();
    reads(&on_book.join(".env"), "DATABASE_URL=postgres://mini\n").await;
    // A deletion goes too.
    std::fs::remove_file(on_book.join(".env")).unwrap();
    within(
        Duration::from_secs(10),
        "studio-mini's .env gone",
        || async { !on_mini.join(".env").exists() },
    )
    .await;
}

#[tokio::test]
async fn both_checkouts_changed_while_unlinked_the_later_change_wins_and_the_other_is_in_leftovers()
{
    let origin = Origin::new();
    let (mini, _addr, mut book, on_mini, on_book) = two_checkouts(&origin).await;
    std::fs::write(on_book.join(".env"), "A=1\n").unwrap();
    reads(&on_mini.join(".env"), "A=1\n").await;
    let mut mini_app = mini.app().await;
    book.stop();
    std::fs::write(on_mini.join(".env"), "A=mini\n").unwrap();
    // A second later, the MacBook's change is the later one.
    tokio::time::sleep(Duration::from_millis(1100)).await;
    std::fs::write(on_book.join(".env"), "A=book\n").unwrap();
    book.restart().await;
    reads(&on_mini.join(".env"), "A=book\n").await;
    assert_eq!(
        std::fs::read_to_string(on_book.join(".env")).unwrap(),
        "A=book\n"
    );
    let kept: Vec<(String, String)> = std::fs::read_dir(mini.home.path().join("sync-leftovers"))
        .unwrap()
        .flat_map(|e| files_under(&e.unwrap().path()))
        .collect();
    assert_eq!(kept, [(".env".to_string(), "A=mini\n".to_string())]);
    // studio-mini's app hears of it, for its toast.
    let deadline = tokio::time::Instant::now() + Duration::from_secs(10);
    let event = loop {
        let f = tokio::time::timeout_at(deadline, mini_app.next_frame())
            .await
            .expect("no files.kept")
            .unwrap()
            .unwrap();
        if let moonlet_proto::Frame::Json(moonlet_proto::Message::Event { name, data }) = f
            && name == "files.kept"
        {
            break data;
        }
    };
    assert_eq!(event["label"], json!("shop"));
    assert_eq!(event["path"], json!(".env"));
    assert!(
        event["folder"]
            .as_str()
            .unwrap()
            .contains("/sync-leftovers/shop-checkout-"),
        "{event}"
    );
}

#[tokio::test]
async fn a_sessions_copied_files_are_listed_with_those_left_out_and_why() {
    let book = mac(BOOK, "MacBook").await;
    let project = shop(&book).await;
    let made = new_session(&book, &project, "fix-cart").await;
    let tree = path_of(&made);
    std::fs::write(tree.join(".env"), "A=1\n").unwrap();
    std::fs::create_dir_all(tree.join("apps/web")).unwrap();
    std::fs::write(tree.join("apps/web/.env.local"), "B=2\n").unwrap();
    std::fs::write(tree.join(".env.big"), vec![b'x'; 1024 * 1024 + 1]).unwrap();
    let status: Value = book
        .call("session.copied_files", json!({ "session": made["id"] }))
        .await;
    assert_eq!(
        status,
        json!({
            "files": [".env", "apps/web/.env.local"],
            "skipped": [{ "path": ".env.big", "reason": "is over 1 MiB" }],
        })
    );
}

#[tokio::test]
async fn a_copied_file_of_exactly_one_mebibyte_reaches_the_other_checkout() {
    let origin = Origin::new();
    let (_mini, _addr, _book, on_mini, on_book) = two_checkouts(&origin).await;
    let big = "x".repeat(1024 * 1024);
    std::fs::write(on_book.join(".env"), &big).unwrap();
    within(
        Duration::from_secs(10),
        "the MacBook's 1 MiB .env in studio-mini's checkout",
        || async { std::fs::read_to_string(on_mini.join(".env")).is_ok_and(|t| t == big) },
    )
    .await;
}

/// Sets `shop`'s list on the MacBook and waits until studio-mini has it.
async fn list_is(book: &Daemon, mini: &Daemon, patterns: &[&str]) {
    async fn shop_id(d: &Daemon) -> String {
        let projects: Vec<Value> = d.call("project.list", json!({})).await;
        projects[0]["id"].as_str().unwrap().to_string()
    }
    let (on_book, on_mini) = (shop_id(book).await, shop_id(mini).await);
    let _: Value = book
        .call(
            "project.copied_files.set",
            json!({ "id": on_book, "patterns": patterns }),
        )
        .await;
    within(Duration::from_secs(10), "the list on studio-mini", || async {
        copied_files(mini, &on_mini).await["patterns"] == json!(patterns)
    })
    .await;
}

#[tokio::test]
async fn a_pattern_taken_off_the_list_leaves_the_other_files_in_step() {
    let origin = Origin::new();
    let (mini, _addr, book, on_mini, on_book) = two_checkouts(&origin).await;
    list_is(&book, &mini, &[".env", ".env.local"]).await;
    std::fs::write(on_book.join(".env.local"), "FLAG=1\n").unwrap();
    std::fs::write(on_book.join(".env"), "A=1\n").unwrap();
    reads(&on_mini.join(".env.local"), "FLAG=1\n").await;
    reads(&on_mini.join(".env"), "A=1\n").await;
    list_is(&book, &mini, &[".env"]).await;
    std::fs::write(on_book.join(".env"), "A=2\n").unwrap();
    reads(&on_mini.join(".env"), "A=2\n").await;
    // Off the list is not deleted: each side keeps its own.
    assert_eq!(
        std::fs::read_to_string(on_mini.join(".env.local")).unwrap(),
        "FLAG=1\n"
    );
}

#[tokio::test]
async fn a_copied_file_grown_past_one_mebibyte_is_not_deleted_on_the_other_checkout() {
    let origin = Origin::new();
    let (_mini, _addr, _book, on_mini, on_book) = two_checkouts(&origin).await;
    std::fs::write(on_book.join(".env"), "A=1\n").unwrap();
    reads(&on_mini.join(".env"), "A=1\n").await;
    std::fs::write(on_book.join(".env"), "x".repeat(1024 * 1024 + 1)).unwrap();
    // A few rounds go by: it stays on the MacBook, so it is not deleted.
    tokio::time::sleep(Duration::from_secs(3)).await;
    assert_eq!(
        std::fs::read_to_string(on_mini.join(".env")).ok().as_deref(),
        Some("A=1\n")
    );
}

#[tokio::test]
async fn a_file_the_macbooks_git_tracked_reaches_it_once_git_lets_go_of_it() {
    let origin = Origin::new();
    let (_mini, _addr, _book, on_mini, on_book) = two_checkouts(&origin).await;
    std::fs::write(on_mini.join(".env"), "A=1\n").unwrap();
    reads(&on_book.join(".env"), "A=1\n").await;
    git(&on_book, &["add", "-f", ".env"]);
    std::fs::write(on_mini.join(".env"), "A=2\n").unwrap();
    // Tracked by the MacBook's git, it is git's to carry.
    tokio::time::sleep(Duration::from_secs(3)).await;
    assert_eq!(
        std::fs::read_to_string(on_book.join(".env")).unwrap(),
        "A=1\n"
    );
    git(&on_book, &["rm", "-q", "--cached", ".env"]);
    reads(&on_book.join(".env"), "A=2\n").await;
}

#[tokio::test]
async fn an_unarchived_sessions_remade_worktree_starts_with_its_checkouts_env() {
    let book = mac(BOOK, "MacBook").await;
    let project = shop(&book).await;
    let checkout = book.home.path().join("src/shop");
    std::fs::write(checkout.join(".env"), "API_KEY=one\n").unwrap();
    let session = new_session(&book, &project, "fix-cart").await;
    let tree = path_of(&session);
    let _: Value = book
        .call(
            "session.archive",
            json!({ "id": session["id"], "remove_worktree": true }),
        )
        .await;
    assert!(!tree.exists());
    std::fs::write(checkout.join(".env"), "API_KEY=two\n").unwrap();
    let _: Value = book
        .call("session.unarchive", json!({ "id": session["id"] }))
        .await;
    assert_eq!(
        std::fs::read_to_string(tree.join(".env")).unwrap(),
        "API_KEY=two\n"
    );
}

#[tokio::test]
async fn a_closed_chats_conversation_does_not_make_a_new_chat_ready() {
    let origin = Origin::new();
    let (mini, book) = pair_with_agents_as(&origin, false).await;
    origin.add_to(&mini).await;
    let project = origin.add_to(&book).await;
    let made = session_with_a_turn(&book, &project).await;
    copy_of(&mini, &made).await;
    let ready_of = |all: Vec<Value>| all.into_iter().find(|r| r["session"] == made["id"]);
    within(Duration::from_secs(30), "the copy ready", || async {
        ready_of(mini.call("session.ready", json!({})).await)
            .is_some_and(|r| r["ready"] == json!(true))
    })
    .await;

    // The chat that talked closes, and a new one opens.
    let _: Value = book
        .call(
            "terminal.kill",
            json!({ "id": made["terminals"][0], "remove": true }),
        )
        .await;
    let fresh: Value = book
        .call(
            "terminal.create",
            json!({ "cwd": made["path"], "session_id": made["id"], "kind": "agent", "agent": "claude", "chat": true }),
        )
        .await;
    within(
        Duration::from_secs(30),
        "only the new chat on studio-mini",
        || async {
            mini.try_call("session.copy", json!({ "session": made["id"] }))
                .await
                .is_ok_and(|i| {
                    i["chats"]
                        .as_array()
                        .is_some_and(|c| c.len() == 1 && c[0]["terminal"] == fresh["id"])
                })
        },
    )
    .await;

    assert_eq!(
        ready_of(mini.call("session.ready", json!({})).await),
        Some(
            json!({ "session": made["id"], "ready": false, "reason": "its conversation has not reached here yet" })
        )
    );
}

#[tokio::test]
async fn a_member_lets_go_of_a_lost_session_once_its_worktree_is_free_again() {
    let origin = Origin::new();
    let (mini, mut book) = pair_with_agents(&origin).await;
    origin.add_to(&mini).await;
    let project = origin.add_to(&book).await;
    let made = session_with_a_turn(&book, &project).await;
    copy_of(&mini, &made).await;
    within(
        Duration::from_secs(30),
        "the checkpoint on studio-mini",
        || async {
            mini.try_call("session.copy", json!({ "session": made["id"] }))
                .await
                .is_ok_and(|i| !i["checkpoint"].is_null())
        },
    )
    .await;
    book.stop();
    // Another git holds the worktree's snapshot index as the MacBook comes
    // back, as a round of its own can.
    let git_dir = {
        let out = std::process::Command::new("git")
            .args(["rev-parse", "--absolute-git-dir"])
            .current_dir(path_of(&made))
            .output()
            .unwrap();
        PathBuf::from(String::from_utf8_lossy(&out.stdout).trim())
    };
    let lock = git_dir.join("moonlet-sync-index.lock");
    std::fs::write(&lock, "").unwrap();
    unreachable(&mini, &made).await;
    let _: Value = mini
        .call("session.continue_here", json!({ "session": made["id"] }))
        .await;
    book.restart().await;
    // For longer than the first few tries take.
    tokio::time::sleep(Duration::from_secs(45)).await;
    assert!(!has_live_copy(&book, &made).await, "let go of before its gap was kept");
    // Meanwhile it is listed once, as studio-mini's, never as the
    // MacBook's own too (X73).
    let own: Vec<Value> = book.call("session.list", json!({})).await;
    assert!(own.iter().all(|s| s["id"] != made["id"]), "listed as the MacBook's own while studio-mini runs it");
    let all: Vec<Value> = book.call("session.list", json!({ "copies": true })).await;
    let listed: Vec<&Value> = all.iter().filter(|s| s["id"] == made["id"]).collect();
    assert_eq!(listed.len(), 1, "listed {} times", listed.len());
    assert_eq!(listed[0]["owner"]["worker"], json!(MINI));
    // The app hears the same: the MacBook's sessions as they change leave
    // it out.
    let mut app = book.app().await;
    let _: Value = book
        .call("session.create", json!({ "project_id": project, "name": "probe", "agent": "none" }))
        .await;
    let heard = sessions_changed_with(&mut app, "probe").await;
    assert!(heard.iter().all(|s| s["id"] != made["id"]), "sessions.changed lists it as the MacBook's own");
    // Once the worktree is free, the MacBook lets go by itself, and follows
    // studio-mini with a live copy.
    std::fs::remove_file(&lock).unwrap();
    let_go_of(&book, &made).await;
}

/// The next `sessions.changed` that `app` hears listing a session named
/// `name`: the sessions it lists.
async fn sessions_changed_with(app: &mut moonlet_core::client::Client, name: &str) -> Vec<Value> {
    use moonlet_proto::{Frame, Message};
    let deadline = tokio::time::Instant::now() + Duration::from_secs(15);
    loop {
        let frame = tokio::time::timeout_at(deadline, app.next_frame())
            .await
            .unwrap_or_else(|_| panic!("no sessions.changed listing {name}"))
            .unwrap()
            .expect("the daemon closed the connection");
        if let Frame::Json(Message::Event { name: n, data }) = frame
            && n == "sessions.changed"
        {
            let list: Vec<Value> = serde_json::from_value(data).unwrap();
            if list.iter().any(|s| s["name"] == json!(name)) {
                return list;
            }
        }
    }
}

/// Whether `d` keeps a live copy of session `made` (X60).
async fn has_live_copy(d: &Daemon, made: &Value) -> bool {
    let copies: Vec<Value> = d.call("sync.list", json!({})).await;
    copies.iter().any(|c| c["session"] == made["id"])
}

/// Waits until the MacBook `book` has let go of session `made`: it follows
/// it with a live copy then, and no longer lists it as its own (X73).
async fn let_go_of(book: &Daemon, made: &Value) {
    within(Duration::from_secs(30), "the session let go of", || has_live_copy(book, made)).await;
    let own: Vec<Value> = book.call("session.list", json!({})).await;
    assert!(own.iter().all(|s| s["id"] != made["id"]), "still the MacBook's own");
}

/// Sets `dir` read-only (`0o555`), or writable again.
fn read_only(dir: &Path, yes: bool) {
    use std::os::unix::fs::PermissionsExt;
    let mode = if yes { 0o555 } else { 0o755 };
    std::fs::set_permissions(dir, std::fs::Permissions::from_mode(mode)).unwrap();
}

/// A member whose session was continued on studio-mini while it was away,
/// back again: `made` is the session, its record studio-mini's now.
async fn lost_while_away(mini: &Daemon, book: &mut Daemon, made: &Value, meanwhile: impl FnOnce()) {
    lost_while_away_then(mini, book, made, meanwhile, |_| {}).await;
}

/// [`lost_while_away`], with `then` run on studio-mini's worktree of it
/// just before the MacBook is back.
async fn lost_while_away_then(mini: &Daemon, book: &mut Daemon, made: &Value, meanwhile: impl FnOnce(), then: impl FnOnce(&Path)) {
    copy_of(mini, made).await;
    within(
        Duration::from_secs(30),
        "the checkpoint on studio-mini",
        || async {
            mini.try_call("session.copy", json!({ "session": made["id"] }))
                .await
                .is_ok_and(|i| !i["checkpoint"].is_null())
        },
    )
    .await;
    book.stop();
    meanwhile();
    unreachable(mini, made).await;
    let _: Value = mini
        .call("session.continue_here", json!({ "session": made["id"] }))
        .await;
    let own: Vec<Value> = mini.call("session.list", json!({})).await;
    then(&path_of(own.iter().find(|s| s["id"] == made["id"]).unwrap()));
    book.restart().await;
}

/// The files in `dir` whose names hold `part`.
fn named(dir: &Path, part: &str) -> Vec<PathBuf> {
    std::fs::read_dir(dir)
        .map(|entries| {
            entries
                .map(|e| e.unwrap().path())
                .filter(|p| p.file_name().unwrap().to_string_lossy().contains(part))
                .collect()
        })
        .unwrap_or_default()
}

#[tokio::test]
async fn a_member_keeps_a_lost_session_until_its_conversation_is_forked() {
    let origin = Origin::new();
    let (mini, mut book) = pair_with_agents(&origin).await;
    origin.add_to(&mini).await;
    let project = origin.add_to(&book).await;
    let made = session_with_a_turn(&book, &project).await;
    let folder = project_folder(&book, &path_of(&made));
    let transcript = std::fs::read_to_string(folder.join(format!("{CONVERSATION}.jsonl"))).unwrap();
    // Nothing can be written beside the transcript as the MacBook comes back.
    lost_while_away(&mini, &mut book, &made, || read_only(&folder, true)).await;
    tokio::time::sleep(Duration::from_secs(3)).await;
    let copied = has_live_copy(&book, &made).await;
    read_only(&folder, false);
    assert!(!copied, "let go of before its conversation was forked");
    let_go_of(&book, &made).await;
    let forks = named(&folder, ".fork-");
    let jsonl: Vec<&PathBuf> = forks
        .iter()
        .filter(|p| p.extension().is_some_and(|e| e == "jsonl"))
        .collect();
    assert_eq!(jsonl.len(), 1, "{forks:?}");
    assert_eq!(std::fs::read_to_string(jsonl[0]).unwrap(), transcript);
    // The conversation's own files go with it, in a folder of the fork's name.
    let files = jsonl[0].with_extension("");
    assert_eq!(
        std::fs::read_to_string(files.join("tool-results/toolu_01.txt")).unwrap(),
        "full output\n"
    );
}

/// X73: while a file in the worktree of a lost session can't be read, so
/// what goes to leftovers can't be known, nothing there is replaced and the
/// session isn't let go of. It is once the file can be read.
#[tokio::test]
async fn a_lost_session_whose_files_cannot_be_read_keeps_them_until_they_can() {
    use std::os::unix::fs::PermissionsExt;
    let origin = Origin::new();
    let (mini, mut book) = pair_with_agents(&origin).await;
    origin.add_to(&mini).await;
    let project = origin.add_to(&book).await;
    let made = session_with_a_turn(&book, &project).await;
    let here = path_of(&made);
    let locked = here.join("src/locked.ts");
    let mode = |m: u32| std::fs::set_permissions(&locked, std::fs::Permissions::from_mode(m)).unwrap();
    lost_while_away_then(
        &mini,
        &mut book,
        &made,
        || {
            std::fs::write(here.join("src/cart.ts"), "while away\n").unwrap();
            std::fs::write(&locked, "locked\n").unwrap();
            mode(0o000);
        },
        |there| std::fs::write(there.join("src/cart.ts"), "from studio-mini\n").unwrap(),
    )
    .await;
    let cart = || std::fs::read_to_string(here.join("src/cart.ts")).unwrap();
    // Longer than a first look and a later try take.
    tokio::time::sleep(Duration::from_secs(5)).await;
    let (then, copied) = (cart(), has_live_copy(&book, &made).await);
    mode(0o644);
    assert_eq!((then.as_str(), copied), ("while away\n", false));

    within(Duration::from_secs(30), "the worktree in sync as a copy", || async { in_sync(&book, &made).await }).await;
    assert_eq!(cart(), "from studio-mini\n");
    let kept = named(&book.home.path().join("sync-leftovers"), "fix-cart");
    assert_eq!(kept.len(), 1, "{kept:?}");
    let read = |name: &str| std::fs::read_to_string(kept[0].join("src").join(name)).ok();
    assert_eq!((read("cart.ts").as_deref(), read("locked.ts").as_deref()), (Some("while away\n"), Some("locked\n")));
}

#[tokio::test]
async fn a_lost_session_in_a_read_only_folder_is_let_go_of_where_it_is_keeping_its_gap_once() {
    let origin = Origin::new();
    let (mini, mut book) = pair_with_agents(&origin).await;
    origin.add_to(&mini).await;
    let project = origin.add_to(&book).await;
    let made = session_with_a_turn(&book, &project).await;
    let worktree = path_of(&made);
    let parent = worktree.parent().unwrap().to_path_buf();
    let folder = project_folder(&book, &worktree);
    // Its worktree's folder cannot change as the MacBook comes back: the
    // worktree stays where it is all the same (X73).
    lost_while_away(&mini, &mut book, &made, || {
        std::fs::write(worktree.join("src/cart.ts"), "while away\n").unwrap();
        read_only(&parent, true);
    })
    .await;
    let_go_of(&book, &made).await;
    read_only(&parent, false);
    let leftovers = book.home.path().join("sync-leftovers");
    let kept: Vec<PathBuf> = named(&leftovers, "");
    assert_eq!(kept.len(), 1, "{kept:?}");
    let forks = named(&folder, ".fork-");
    let jsonl: Vec<&PathBuf> = forks
        .iter()
        .filter(|p| p.extension().is_some_and(|e| e == "jsonl"))
        .collect();
    assert_eq!(jsonl.len(), 1, "{forks:?}");
}

#[tokio::test]
async fn a_takeover_the_central_host_could_not_take_yet_is_sent_again() {
    let origin = Origin::new();
    let (mut mini, book, made) = continued_and_back(&origin).await;
    let mini_own: Vec<Value> = mini.call("session.list", json!({})).await;
    let on_mini = path_of(mini_own.iter().find(|s| s["id"] == made["id"]).unwrap());
    mini.stop();
    within(Duration::from_secs(30), "studio-mini offline", || async {
        let link: Value = book.call("link.get", json!({})).await;
        link["unreachable_since"].is_u64()
    })
    .await;
    tokio::time::sleep(Duration::from_millis(1200)).await;
    let _: Value = book
        .call("session.take_anyway", json!({ "session": made["id"] }))
        .await;
    // studio-mini comes back while another git holds its worktree's
    // snapshot index, so it cannot keep its own work first yet.
    let git_dir = {
        let out = std::process::Command::new("git")
            .args(["rev-parse", "--absolute-git-dir"])
            .current_dir(&on_mini)
            .output()
            .unwrap();
        PathBuf::from(String::from_utf8_lossy(&out.stdout).trim())
    };
    let lock = git_dir.join("moonlet-sync-index.lock");
    std::fs::write(&lock, "").unwrap();
    mini.restart().await;
    tokio::time::sleep(Duration::from_secs(5)).await;
    std::fs::remove_file(&lock).unwrap();
    // The MacBook sends it again, and studio-mini keeps it then.
    within(
        Duration::from_secs(30),
        "the takeover kept on studio-mini",
        || async {
            let mini_own: Vec<Value> = mini.call("session.list", json!({})).await;
            let copies = with_copies(&mini).await;
            mini_own.iter().all(|s| s["id"] != made["id"])
                && owner_of_copy(&copies, &made).is_some_and(|o| o["worker"] == json!(BOOK))
        },
    )
    .await;
}

// --- A chat too long for one frame, on its way back (X73) ----------------

/// Waits until chat `terminal` of `d` is at the end of its turn. From
/// `chat.summaries`, which has no items, so it is short.
async fn turn_over(d: &Daemon, terminal: &Value) {
    within(Duration::from_secs(60), "the chat's turn to end", || async {
        let all: Vec<Value> = d.call("chat.summaries", json!({})).await;
        all.iter().any(|c| c["id"] == *terminal && c["state"]["status"] == json!("done"))
    })
    .await;
}

/// Sends `text` to chat `terminal` of `d`, which answers with messages of
/// 1 MB, and waits until they are in the transcript of conversation `id` of
/// the session `there`, and the turn is over.
async fn says_much(d: &Daemon, there: &Value, terminal: &Value, text: &str, id: &str) {
    let _: Value = d.call("chat.send", json!({ "id": terminal, "text": text })).await;
    let transcript = project_folder(d, &path_of(there)).join(format!("{id}.jsonl"));
    within(Duration::from_secs(60), "the long turn to end", || async {
        std::fs::read_to_string(&transcript).is_ok_and(|t| t.contains("Long done."))
    })
    .await;
    turn_over(d, terminal).await;
}

/// The session that studio-mini runs after one normal turn and a `LONG`
/// one, idle, its chat there over one frame (16 MiB), with the MacBook
/// keeping a live copy of it.
async fn long_session_on_mini(origin: &Origin) -> (Daemon, Daemon, Value, Network) {
    long_session_on_mini_with(origin, &[]).await
}

/// [`long_session_on_mini`], studio-mini with its `extra` environment.
async fn long_session_on_mini_with(origin: &Origin, extra: &[(&str, &str)]) -> (Daemon, Daemon, Value, Network) {
    let (mini, mut book, network) = pair_for_long_chats(origin, extra, "2000").await;
    let made = continued_while_away(origin, &mini, &mut book, async |_, _| {}).await;
    let there = session_on(&mini, &made).await;
    says_much(&mini, &there, &there["terminals"][0], "LONG", CONVERSATION).await;
    (mini, book, made, network)
}

/// The state of chat `terminal` in daemon `d`'s files, or why it cannot be
/// read: `chat.state` would be over one frame.
fn saved_chat(d: &Daemon, terminal: &Value) -> Result<Value, String> {
    let file = d.home.path().join("chats").join(format!("{terminal}.json"));
    let text = std::fs::read_to_string(&file).map_err(|e| format!("{}: {e}", file.display()))?;
    let saved: Value = serde_json::from_str(&text).map_err(|e| format!("{}: {e}", file.display()))?;
    Ok(saved["state"].clone())
}

/// How many messages of 1 MB the agent said in chat `state`.
fn long_messages(state: &Value) -> usize {
    let long = |i: &&Value| i["kind"] == json!("assistant") && i["text"].as_str().is_some_and(|t| t.len() >= 1_000_000);
    state["items"].as_array().into_iter().flatten().filter(long).count()
}

/// Why the chat `terminal` of daemon `d` is not whole: its first message,
/// its 18 long ones, "Long done." after them and the conversation's id.
fn not_whole_chat(d: &Daemon, terminal: &Value) -> Option<String> {
    let state = match saved_chat(d, terminal) {
        Ok(state) => state,
        Err(why) => return Some(why),
    };
    let items = state["items"].as_array().cloned().unwrap_or_default();
    let first = items.first().map(|i| (&i["kind"], &i["text"]));
    if first != Some((&json!("user"), &json!("Fix the cart"))) {
        return Some(format!("the first message is {:?}", items.first().map(|i| &i["text"])));
    }
    if long_messages(&state) != 18 {
        return Some(format!("{} long messages, not 18", long_messages(&state)));
    }
    // After the long ones; messages typed since may follow.
    let last_long = items.iter().rposition(|i| i["text"].as_str().is_some_and(|t| t.len() >= 1_000_000));
    let done = items.iter().position(|i| i["text"] == json!("Long done."));
    if done.is_none() || done < last_long {
        return Some("no \"Long done.\" after the long messages".to_string());
    }
    if state["agent_session"] != json!(CONVERSATION) {
        return Some(format!("the conversation is {}", state["agent_session"]));
    }
    None
}

/// How many lines the agent's transcript of session `made` has on `d`.
fn transcript_lines(d: &Daemon, session: &Value) -> usize {
    let folder = project_folder(d, &path_of(session));
    std::fs::read_to_string(folder.join(format!("{CONVERSATION}.jsonl"))).map(|t| t.lines().count()).unwrap_or(0)
}

/// Waits until exactly one of studio-mini and the MacBook runs session
/// `made`, the one the account names; its chat there is whole, and takes a
/// message and answers it (the agent's transcript grows by its turn). Gives
/// that host's worker id.
async fn runs_whole_and_answers(mini: &Daemon, book: &Daemon, made: &Value) -> &'static str {
    let owner = one_runs_it(mini, book, made).await;
    let runs = if owner == MINI { mini } else { book };
    let there = session_on(runs, made).await;
    let terminal = there["terminals"][0].clone();
    let mut why = None;
    for _ in 0..60 {
        why = not_whole_chat(runs, &terminal);
        if why.is_none() {
            break;
        }
        tokio::time::sleep(Duration::from_millis(500)).await;
    }
    assert_eq!(why, None, "its chat on {}", if owner == MINI { "studio-mini" } else { "the MacBook" });

    // The turn `one_runs_it` started ends first.
    turn_over(runs, &terminal).await;
    let before = transcript_lines(runs, &there);
    let _: Value = runs.call("chat.send", json!({ "id": terminal, "text": "Next" })).await;
    within(Duration::from_secs(30), "the agent's answer", || async { transcript_lines(runs, &there) >= before + 4 }).await;
    owner
}

#[tokio::test]
async fn a_session_with_a_chat_too_long_for_one_frame_can_be_brought_to_the_mac() {
    let origin = Origin::new();
    let (mini, book, made, _network) = long_session_on_mini(&origin).await;
    let brought = book.try_call("session.bring", json!({ "session": made["id"] })).await;
    assert!(brought.is_ok(), "the bring answered {brought:?}");
    assert_eq!(runs_whole_and_answers(&mini, &book, &made).await, BOOK);
}

/// A link slow enough that the answer to the MacBook's check of it waits
/// over 2 s behind the session's chat, though data keeps arriving all the
/// while: the MacBook keeps the link and the bring completes (X73).
#[tokio::test]
async fn a_session_with_a_chat_too_long_for_one_frame_can_be_brought_over_a_slow_link() {
    let origin = Origin::new();
    let (mini, book, made, network) = long_session_on_mini(&origin).await;
    // About 1.5 MB a second: the chat's 18 MB take some 12 s to come.
    network.slow_to_the_mac(1_500_000);
    let brought = book.try_call("session.bring", json!({ "session": made["id"] })).await;
    assert!(brought.is_ok(), "the bring answered {brought:?}");
    network.slow_to_the_mac(0);
    assert_eq!(runs_whole_and_answers(&mini, &book, &made).await, BOOK);
}

/// A link slower than studio-mini's pings: each one waits behind what
/// studio-mini already handed its socket of the chat, up to 1 MiB in its
/// writer and some 2 MB in the sockets, about 2 s at 1.5 MB a second,
/// while studio-mini waits 1 s for its answer, and the chat's 18 MB take
/// some 12 s. The chat's bytes keep going out all the while, so studio-mini
/// keeps the MacBook linked and the bring completes. The real pings come
/// every 10 s: the same on a link ten times slower.
#[tokio::test]
async fn a_session_with_a_chat_too_long_for_one_frame_can_be_brought_over_a_link_slower_than_the_pings() {
    let origin = Origin::new();
    let (mini, book, made, network) = long_session_on_mini_with(&origin, &[("MOONLET_WORKER_PING_MS", "1000")]).await;
    network.slow_to_the_mac(1_500_000);
    let brought = book.try_call("session.bring", json!({ "session": made["id"] })).await;
    assert!(brought.is_ok(), "the bring answered {brought:?}");
    network.slow_to_the_mac(0);
    assert_eq!(runs_whole_and_answers(&mini, &book, &made).await, BOOK);
}

/// The network goes down for good while studio-mini sends the MacBook a
/// long chat over a slow link, closing nothing: what studio-mini sends
/// stops going out, so its pings count again, and it drops the MacBook as
/// soon as it would with no chat on the way: three missed pings after the
/// one under way, at most four pings' time, 4 s with pings every 1 s; 5 s
/// leaves room for the checks of its list.
#[tokio::test]
async fn a_member_that_goes_silent_while_a_long_chat_goes_to_it_is_dropped_in_the_usual_time() {
    let origin = Origin::new();
    let (mini, book, made, network) = long_session_on_mini_with(&origin, &[("MOONLET_WORKER_PING_MS", "1000")]).await;
    network.slow_to_the_mac(1_500_000);
    let carried = network.carried_to_the_mac();
    let bring = book.try_call("session.bring", json!({ "session": made["id"] }));
    let gone = async {
        // Some 3 MB of the chat's 18 on their way, 2 s at this rate.
        within(Duration::from_secs(60), "the chat on its way", || async {
            network.carried_to_the_mac() > carried + 3_000_000
        })
        .await;
        network.go_silent();
        let cut = std::time::Instant::now();
        within(Duration::from_secs(60), "the MacBook dropped by studio-mini", || async {
            let linked: Vec<Value> = mini.call("worker.list", json!({})).await;
            linked.iter().all(|w| w["id"] != json!(BOOK))
        })
        .await;
        cut.elapsed()
    };
    // The bring goes on meanwhile, and may never end: the MacBook hears no
    // close.
    let took = tokio::select! {
        took = gone => took,
        () = async {
            let _ = bring.await;
            std::future::pending::<()>().await
        } => unreachable!(),
    };
    assert!(took < Duration::from_secs(5), "dropped {took:?} after the network went down");
}

/// A MacBook that takes the long chat studio-mini sends over a slow link
/// but never answers a ping: moving bytes excuse its missed pings only up
/// to the ceiling, 18 pings' time with none answered (3 minutes with the
/// real pings every 10 s, 18 s with these every 1 s). studio-mini drops it
/// then, some 21 s in, while the chat, some 36 s at this rate, is still on
/// its way.
#[tokio::test]
async fn a_member_that_takes_a_long_chat_but_never_answers_a_ping_is_dropped_after_the_ceiling() {
    let origin = Origin::new();
    let (mini, book, made, network) = long_session_on_mini_with(&origin, &[("MOONLET_WORKER_PING_MS", "1000")]).await;
    network.slow_to_the_mac(500_000);
    let carried = network.carried_to_the_mac();
    let bring = book.try_call("session.bring", json!({ "session": made["id"] }));
    let dropped = async {
        within(Duration::from_secs(60), "the chat on its way", || async {
            network.carried_to_the_mac() > carried + 500_000
        })
        .await;
        network.lose_pings();
        within(Duration::from_secs(60), "the MacBook dropped by studio-mini", || async {
            let linked: Vec<Value> = mini.call("worker.list", json!({})).await;
            linked.iter().all(|w| w["id"] != json!(BOOK))
        })
        .await;
        network.carried_to_the_mac() - carried
    };
    // The bring may not end: nothing answers for the MacBook's link.
    let sent = tokio::select! {
        sent = dropped => sent,
        () = async {
            let _ = bring.await;
            std::future::pending::<()>().await
        } => unreachable!(),
    };
    assert!(sent < 15_000_000, "dropped only once {sent} bytes of the chat's 18 MB had gone");
}

/// The central host silent for longer than the MacBook's check of its link
/// (2 s) while it answers the take, as one busy building that answer: the
/// take is still under way, so the MacBook does not check the link for it,
/// and the bring completes (X73). The hold is longer than the MacBook's
/// look at its takes every 5 s plus the check's 2 s, so one such look
/// falls inside it whenever the bring starts.
#[tokio::test]
async fn a_session_with_a_chat_too_long_for_one_frame_can_be_brought_while_the_central_host_is_silent() {
    let origin = Origin::new();
    let (mini, book, made, network) = long_session_on_mini(&origin).await;
    network.hold_to_the_mac(Duration::from_secs(8));
    let brought = book.try_call("session.bring", json!({ "session": made["id"] })).await;
    assert!(brought.is_ok(), "the bring answered {brought:?}");
    assert_eq!(runs_whole_and_answers(&mini, &book, &made).await, BOOK);
}

/// The central host gone for good as it gets the take: the network goes
/// down and passes no close on. The MacBook's link has carried nothing for
/// 30 s, so it is checked and made again, and the bring ends with an error
/// then, rather than wait for ever (X73).
#[tokio::test]
async fn a_bring_whose_central_host_goes_silent_for_good_ends_after_30_s() {
    let origin = Origin::new();
    let (_mini, book, made, network) = long_session_on_mini(&origin).await;
    network.cut_after("session.take");
    let asked = std::time::Instant::now();
    let brought = tokio::time::timeout(Duration::from_secs(60), book.try_call("session.bring", json!({ "session": made["id"] }))).await;
    let took = asked.elapsed();
    assert!(matches!(brought, Ok(Err(_))), "the bring answered {brought:?} after {took:?}");
    // The 30 s count from the last byte the MacBook heard, which can be a
    // ping some seconds before the bring was asked: at least 15 s only
    // shows the bring was not cut off at the 2 s check of the link.
    assert!(took >= Duration::from_secs(15) && took < Duration::from_secs(45), "the bring ended after {took:?}");
}

#[tokio::test]
async fn a_busy_session_with_a_chat_too_long_for_one_frame_comes_back_by_itself_after_a_sleep() {
    let origin = Origin::new();
    let (mini, book, _network, made) = long_chat_just_sent(&origin).await;
    let agent = &made["terminals"][0];
    let _: Value = book.call("chat.send", json!({ "id": agent, "text": "HOLD on" })).await;
    within(Duration::from_secs(30), "the turn running", || async {
        agent_log(&book, "claude-user").contains("HOLD on")
    })
    .await;

    // The lid closes: studio-mini goes on with it, and ends the turn.
    let _: Value = book.call("power.simulate", json!({ "event": "sleep" })).await;
    continued_for_the_sleep(&mini, &made).await;
    let there = session_on(&mini, &made).await;
    turn_over(&mini, &there["terminals"][0]).await;

    let _: Value = book.call("power.simulate", json!({ "event": "wake" })).await;
    back_on_the_mac(&mini, &book, &made).await;
    // With what was added on studio-mini: the note in its chat, and the
    // answer to it in the agent's transcript. The fake agent gives each
    // answer the same id, so the chat has it where the first one was.
    let transcript = project_folder(&book, &path_of(&made)).join(format!("{CONVERSATION}.jsonl"));
    within(Duration::from_secs(30), "what studio-mini added, on the MacBook", || async {
        let Ok(chat) = saved_chat(&book, &session_on(&book, &made).await["terminals"][0]) else { return false };
        let noted = chat["items"].as_array().unwrap().iter().any(|i| i["text"].as_str().is_some_and(|t| t.starts_with(NOTE)));
        noted && std::fs::read_to_string(&transcript).is_ok_and(|t| t.matches("Fixed.").count() == 2)
    })
    .await;
    assert_eq!(runs_whole_and_answers(&mini, &book, &made).await, BOOK);
}

#[tokio::test]
async fn two_chats_too_long_only_together_come_back_in_their_order() {
    const SECOND: &str = "1f7e3b5d-2c4a-4b6f-8d9e-0a1b2c3d4e5f";
    let origin = Origin::new();
    let (mini, mut book, _network) = pair_for_long_chats(&origin, &[], "2000").await;
    let made = continued_while_away(&origin, &mini, &mut book, async |_, _| {}).await;
    let there = session_on(&mini, &made).await;
    says_much(&mini, &there, &there["terminals"][0], "HALF of the first", CONVERSATION).await;
    std::fs::write(home_of(&mini).join("conversation"), SECOND).unwrap();
    let second: Value = mini
        .call(
            "terminal.create",
            json!({ "cwd": there["path"], "session_id": made["id"], "kind": "agent", "agent": "claude", "chat": true }),
        )
        .await;
    says_much(&mini, &there, &second["id"], "HALF of the second", SECOND).await;

    let _: Value = book
        .call("session.bring", json!({ "session": made["id"], "terminal": second["id"], "message": "For the second" }))
        .await;
    let chats = session_on(&book, &made).await["terminals"].as_array().unwrap().clone();
    assert_eq!(chats.len(), 2, "{chats:?}");
    let typed = |t: &Value| -> Option<(usize, Vec<String>)> {
        let state = saved_chat(&book, t).ok()?;
        let typed = state["items"].as_array()?.iter().filter(|i| i["kind"] == json!("user"));
        Some((long_messages(&state), typed.map(|i| i["text"].as_str().unwrap().to_string()).collect()))
    };
    let want = |texts: &[&str]| Some((10, texts.iter().map(|t| t.to_string()).collect::<Vec<_>>()));
    within(Duration::from_secs(30), "the message in the second chat", || async {
        typed(&chats[1]) == want(&["HALF of the second", "For the second"])
    })
    .await;
    assert_eq!(typed(&chats[0]), want(&["Fix the cart", "HALF of the first"]));
}

#[tokio::test]
async fn a_session_whose_long_chat_cannot_be_fetched_goes_on_on_the_central_host_and_comes_later() {
    let origin = Origin::new();
    let (mini, book, made, network) = long_session_on_mini(&origin).await;
    // The link goes down as the MacBook asks for the chat.
    network.lose("session.chat_fetch");
    let refused = book.try_call("session.bring", json!({ "session": made["id"] })).await;
    assert!(refused.is_err(), "brought without its chat: {refused:?}");
    assert_eq!(runs_whole_and_answers(&mini, &book, &made).await, MINI);

    let there = session_on(&mini, &made).await;
    turn_over(&mini, &there["terminals"][0]).await;
    let brought = book.try_call("session.bring", json!({ "session": made["id"] })).await;
    assert!(brought.is_ok(), "the next bring answered {brought:?}");
    assert_eq!(runs_whole_and_answers(&mini, &book, &made).await, BOOK);
}

/// Brings the session of [`long_session_on_mini`] to the MacBook, and
/// loses the network as studio-mini answers the take; with `restart`, that
/// daemon (`mini` or `book`) stops and starts again before it is back.
async fn long_session_taken_and_cut_off(restart: Option<&str>) {
    let origin = Origin::new();
    let (mut mini, mut book, made, network) = long_session_on_mini(&origin).await;
    network.cut_after("session.take");
    let mut app = book.app().await;
    let session = made["id"].clone();
    let bring = tokio::spawn(async move { app.request::<Value, Value>("session.bring", json!({ "session": session })).await });
    within(Duration::from_secs(60), "studio-mini giving the session up", || async {
        session_on(&mini, &made).await.is_null()
    })
    .await;
    match restart {
        Some("mini") => {
            mini.stop();
            mini.restart().await;
        }
        Some("book") => {
            book.stop();
            book.restart().await;
        }
        _ => {}
    }
    network.cut_back();
    runs_whole_and_answers(&mini, &book, &made).await;
    bring.abort();
}

#[tokio::test]
async fn a_session_with_a_chat_too_long_for_one_frame_is_not_lost_when_the_answer_to_its_take_is() {
    long_session_taken_and_cut_off(None).await;
}

/// An update of the session's copy lost on the way to the MacBook as it
/// brings the session, the network down for just that moment: the link
/// breaks, as TCP's would, and the session goes on whole on the central
/// host rather than wait for that update; the next bring brings it (X73).
#[tokio::test]
async fn a_session_whose_copy_update_is_lost_during_its_bring_goes_on_on_the_central_host_and_comes_later() {
    let origin = Origin::new();
    let (mini, book, made, network) = long_session_on_mini(&origin).await;
    network.lose_once("sync.update");
    let mut app = book.app().await;
    let session = made["id"].clone();
    let bring = tokio::spawn(async move { app.request::<Value, Value>("session.bring", json!({ "session": session })).await });
    within(Duration::from_secs(60), "studio-mini giving the session up", || async {
        session_on(&mini, &made).await.is_null()
    })
    .await;
    assert_eq!(runs_whole_and_answers(&mini, &book, &made).await, MINI);
    assert!(network.dropped("sync.update"), "no update of the copy was lost");
    bring.abort();

    let there = session_on(&mini, &made).await;
    turn_over(&mini, &there["terminals"][0]).await;
    let brought = book.try_call("session.bring", json!({ "session": made["id"] })).await;
    assert!(brought.is_ok(), "the next bring answered {brought:?}");
    assert_eq!(runs_whole_and_answers(&mini, &book, &made).await, BOOK);
}

#[tokio::test]
async fn a_session_with_a_chat_too_long_for_one_frame_is_not_lost_when_studio_minis_daemon_restarts_after_the_take() {
    long_session_taken_and_cut_off(Some("mini")).await;
}

#[tokio::test]
async fn a_session_with_a_chat_too_long_for_one_frame_is_not_lost_when_the_macs_daemon_restarts_after_the_take() {
    long_session_taken_and_cut_off(Some("book")).await;
}

#[tokio::test]
async fn a_mac_from_before_is_refused_a_session_with_a_chat_too_long_for_it_and_nothing_changes() {
    let origin = Origin::new();
    let (mini, mut book, made, _network) = long_session_on_mini(&origin).await;
    let there = session_on(&mini, &made).await;
    let agent = &there["terminals"][0];
    let _: Value = mini.call("chat.send", json!({ "id": agent, "text": "HOLD on" })).await;
    within(Duration::from_secs(30), "the turn running", || async {
        agent_log(&mini, "claude-user").contains("HOLD on")
    })
    .await;
    book.stop();
    let old = HandLink::of(&mini, &book, BOOK, "MacBook").await;

    let refused = old.ask("session.take", json!({ "session": made["id"], "epoch": 2, "now": true })).await;
    let text = "too_large: a chat of this session is too long for this Mac's version of moonlet: update it first";
    assert_eq!(refused, Err(text.to_string()));
    // The turn runs on, on studio-mini, and there is nothing to hand back.
    let all: Vec<Value> = mini.call("chat.summaries", json!({})).await;
    let chat = all.iter().find(|c| c["id"] == *agent).unwrap();
    assert_eq!(chat["state"]["status"], json!("working"));
    assert_eq!(session_on(&mini, &made).await["branch"], json!("moonlet/fix-cart"));
    assert_eq!(owner_on(&mini, &made).await, owner_on(&mini, &there).await);
    let none = old.ask("session.give_back", json!({ "session": made["id"], "epoch": 3 })).await.unwrap_err();
    assert!(none.starts_with("elsewhere"), "{none}");

    // Still at the number it had: one that can fetch the chat takes it.
    let taken = old
        .ask("session.take", json!({ "session": made["id"], "epoch": 2, "now": true, "chats_apart": true }))
        .await
        .unwrap();
    assert_eq!((&taken["epoch"], &taken["chats"], &taken["apart"]), (&json!(3), &json!([]), &json!([agent])));
}

#[tokio::test]
async fn a_chat_too_long_only_with_the_paths_of_its_transcript_files_is_given_apart() {
    let origin = Origin::new();
    let (mini, _addr, _book) = agents_not_linked_with(&origin, &[("MOONLET_WORKER_PING_MS", "5000")]).await;
    let air = HandLink::to(&mini, AIR, "MacBook Air").await;
    let project = origin.add_to(&mini).await;
    let made: Value = mini
        .call("session.create", json!({ "project_id": project, "name": "fix-cart", "agent": "claude" }))
        .await;
    let agent = &made["terminals"][0];
    // 16 MB of chat, which fits one frame, and 1 MB of paths.
    says_much(&mini, &made, agent, "MOST", CONVERSATION).await;
    let results = project_folder(&mini, &path_of(&made)).join(CONVERSATION).join("tool-results");
    for n in 0..4_000 {
        std::fs::write(results.join(format!("{n:0>196}.txt")), "").unwrap();
    }

    let take = |apart: bool| json!({ "session": made["id"], "epoch": 1, "chats_apart": apart });
    let refused = air.ask("session.take", take(false)).await.unwrap_err();
    assert!(refused.starts_with("too_large: a chat of this session is too long"), "{refused}");
    assert_eq!(session_on(&mini, &made).await["branch"], made["branch"]);
    let taken = air.ask("session.take", take(true)).await.unwrap();
    assert_eq!((&taken["chats"], &taken["apart"]), (&json!([]), &json!([agent])));
    // The paths stay in the answer, with the conversation's own.
    assert_eq!(taken["transcripts"].as_array().unwrap().len(), 4_001);
}

#[tokio::test]
async fn a_chat_is_fetched_only_by_the_member_its_session_was_given_to() {
    let origin = Origin::new();
    let (mini, mut book, made) = continued_and_back(&origin).await;
    let there = session_on(&mini, &made).await;
    let agent = &there["terminals"][0];
    let fetch = |terminal: &Value| json!({ "session": made["id"], "terminal": terminal });
    book.stop();
    let air = HandLink::to(&mini, AIR, "MacBook Air").await;
    let own = HandLink::of(&mini, &book, BOOK, "MacBook").await;
    // Not while studio-mini runs it.
    let early = own.ask("session.chat_fetch", fetch(agent)).await.unwrap_err();
    assert!(early.starts_with("forbidden"), "{early}");

    let take = json!({ "session": made["id"], "epoch": 2, "chats_apart": true });
    let taken = own.ask("session.take", take).await.unwrap();
    // Short enough, so in the answer, as a member from before reads it.
    assert_eq!(taken["chats"][0]["terminal"], *agent);
    assert!(taken.get("apart").is_none(), "{taken}");
    let other = air.ask("session.chat_fetch", fetch(agent)).await.unwrap_err();
    assert!(other.starts_with("forbidden: only the member"), "{other}");
    let unknown = own.ask("session.chat_fetch", fetch(&json!(4711))).await.unwrap_err();
    assert!(unknown.starts_with("not_given"), "{unknown}");
    let fetched = own.ask("session.chat_fetch", fetch(agent)).await.unwrap();
    assert!(fetched["pack"].is_u64(), "{fetched}");
}

#[tokio::test]
async fn the_chats_of_a_copy_with_a_long_chat_are_listed_without_their_messages_while_its_mac_is_away() {
    let origin = Origin::new();
    let (mini, mut book, _network, made) = long_chat_just_sent(&origin).await;
    book.stop();
    unreachable(&mini, &made).await;
    let chats = forward(&mini, &made, "chat.summaries", json!({})).await.unwrap();
    let chats = chats.as_array().unwrap();
    assert_eq!(chats.len(), 1);
    let state = &chats[0]["state"];
    assert_eq!((&chats[0]["id"], &state["status"], &state["items"]), (&made["terminals"][0], &json!("done"), &json!([])));
}
