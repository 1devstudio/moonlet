//! X68: members linked to one central host share their workspaces and
//! sections. Three daemons run here: the central host listens on 127.0.0.1
//! (`MOONLET_MOBILE_ADDRS`) instead of a Tailscale address, and two Macs
//! pair with it and link, as the desktop app makes them do.

mod common;

use std::time::{Duration, Instant};

use common::*;
use moonlet_core::client::Client;
use moonlet_proto::methods::{DeviceKind, MobilePairing};
use moonlet_proto::types::{Section, Workspace};
use moonlet_proto::{Frame, Message};
use serde_json::{Value, json};

const BOOK: &str = "7d3f1c2a-5b8e-4e61-9a0f-2c4d6e8b1f37";
const AIR: &str = "0b9e4f61-2a7c-4d3e-8f15-6c2a9d0e7b48";

/// What these tests read of a daemon's workspaces.
impl Daemon {
    async fn workspaces(&self) -> Vec<Workspace> {
        self.call("workspace.list", json!({})).await
    }

    async fn names(&self) -> Vec<String> {
        let mut n: Vec<String> = self
            .workspaces()
            .await
            .into_iter()
            .map(|w| w.name)
            .collect();
        n.sort();
        n
    }
}

/// A Mac with a fixed worker id, not linked yet. Its own "Tailscale
/// address" is 127.0.0.2, so linking to 127.0.0.1 is not linking to itself.
async fn mac(id: &str, name: &str) -> Daemon {
    mac_with(id, name, &[]).await
}

/// [`mac`], with more of the daemon's environment.
async fn mac_with(id: &str, name: &str, env: &[(&str, &str)]) -> Daemon {
    let home = tempfile::tempdir().unwrap();
    std::fs::write(
        home.path().join("link.json"),
        json!({ "central": null, "worker": { "id": id, "name": name, "enabled": false } })
            .to_string(),
    )
    .unwrap();
    let mut all = vec![("MOONLET_MOBILE_ADDRS", "127.0.0.2")];
    all.extend_from_slice(env);
    Daemon::start(home, &all).await
}

async fn pair(central: &Daemon, addr: &str, device: &str, kind: DeviceKind) -> String {
    let start = match kind {
        DeviceKind::Desktop => json!({ "kind": "desktop" }),
        _ => json!({}),
    };
    let p: MobilePairing = central.call("mobile.pair_start", start).await;
    moonlet_link::tailnet::pair(&[addr.to_string()], &p.code, device, kind)
        .await
        .unwrap()
        .token
}

/// Makes `central` the Mac's central host. Heavy commands stay off: the
/// account needs the link by itself.
async fn link(mac: &Daemon, central: &Daemon, addr: &str, name: &str) {
    let token = pair(central, addr, name, DeviceKind::Desktop).await;
    let _: Value = mac
        .call(
            "link.set",
            json!({ "central": { "name": "studio-mini", "addrs": [addr], "token": token } }),
        )
        .await;
}

/// Waits up to 5 s for event `name` on `app` whose data `pred` takes,
/// passing over every other frame; gives its data.
async fn next_event(app: &mut Client, name: &str, pred: impl Fn(&Value) -> bool) -> Value {
    let deadline = Instant::now() + Duration::from_secs(5);
    loop {
        let frame = tokio::time::timeout_at(deadline.into(), app.next_frame())
            .await
            .unwrap_or_else(|_| panic!("no {name} that fits within 5 s"))
            .unwrap()
            .unwrap();
        if let Frame::Json(Message::Event { name: heard, data }) = frame
            && heard == name
            && pred(&data)
        {
            return data;
        }
    }
}

/// A change by log `member` that names workspace `id` `name`, stamped now.
fn renamed(member: &str, seq: u64, id: &str, name: &str) -> Value {
    json!({ "stamp": { "ms": now_ms(), "n": 0, "member": member }, "seq": seq, "kind": "workspace", "id": id, "op": { "set": { "field": "name", "value": name } } })
}

async fn rename(d: &Daemon, id: &str, name: &str) {
    let _: Workspace = d
        .call("workspace.update", json!({ "id": id, "name": name }))
        .await;
}

#[tokio::test]
async fn a_rename_on_one_member_reaches_the_others_within_three_seconds() {
    let (mini, addr) = central(&[]).await;
    let book = mac(BOOK, "Alex's MacBook Pro").await;
    let air = mac(AIR, "Alex's MacBook Air").await;
    link(&book, &mini, &addr, "Alex's MacBook Pro").await;
    link(&air, &mini, &addr, "Alex's MacBook Air").await;
    // Each member's "Personal" reaches the others.
    for d in [&mini, &book, &air] {
        within(
            Duration::from_secs(10),
            "every Personal on every member",
            || async { d.names().await == ["Personal", "Personal", "Personal"] },
        )
        .await;
    }
    let books = book.workspaces().await[0].clone();
    rename(&book, &books.id, "Home").await;
    within(
        Duration::from_secs(3),
        "the rename on the other Mac",
        || async { air.names().await == ["Home", "Personal", "Personal"] },
    )
    .await;
    assert_eq!(mini.names().await, ["Home", "Personal", "Personal"]);
}

#[tokio::test]
async fn workspaces_merged_on_one_member_are_one_on_the_others() {
    let (mini, addr) = central(&[]).await;
    let book = mac(BOOK, "Alex's MacBook Pro").await;
    link(&book, &mini, &addr, "Alex's MacBook Pro").await;
    within(
        Duration::from_secs(10),
        "both Personal on the MacBook",
        || async { book.names().await.len() == 2 },
    )
    .await;
    let books = book.workspaces().await;
    let _: Value = book
        .call(
            "workspace.merge",
            json!({ "id": books[1].id, "into": books[0].id }),
        )
        .await;
    within(
        Duration::from_secs(3),
        "one Personal on studio-mini",
        || async {
            let ws = mini.workspaces().await;
            ws.len() == 1 && ws[0].id == books[0].id && ws[0].section_ids.len() == 2
        },
    )
    .await;
}

#[tokio::test]
async fn changes_made_apart_meet_when_a_member_links_again() {
    let (mini, addr) = central(&[]).await;
    let book = mac(BOOK, "Alex's MacBook Pro").await;
    // On the train: the MacBook is not linked yet when it adds a section.
    let books = book.workspaces().await[0].clone();
    let _: Section = book
        .call(
            "section.create",
            json!({ "workspace_id": books.id, "name": "Train notes" }),
        )
        .await;
    let minis = mini.workspaces().await[0].clone();
    rename(&mini, &minis.id, "Studio").await;

    link(&book, &mini, &addr, "Alex's MacBook Pro").await;
    for d in [&mini, &book] {
        within(
            Duration::from_secs(10),
            "both members' changes on both",
            || async {
                let names: Vec<String> = d
                    .call::<Vec<Section>>("section.list", json!({}))
                    .await
                    .into_iter()
                    .map(|s| s.name)
                    .collect();
                d.names().await == ["Personal", "Studio"]
                    && names.contains(&"Train notes".to_string())
            },
        )
        .await;
    }
}

#[tokio::test]
async fn another_members_change_says_workspaces_changed_to_this_macs_app() {
    let (mini, addr) = central(&[]).await;
    let book = mac(BOOK, "Alex's MacBook Pro").await;
    let air = mac(AIR, "Alex's MacBook Air").await;
    link(&book, &mini, &addr, "Alex's MacBook Pro").await;
    link(&air, &mini, &addr, "Alex's MacBook Air").await;
    within(
        Duration::from_secs(10),
        "every Personal on the Air",
        || async { air.names().await.len() == 3 },
    )
    .await;
    let mut app = Client::connect_app(&air.socket, air.home.path()).await.unwrap();
    let books = book.workspaces().await[0].clone();
    rename(&book, &books.id, "Home").await;
    next_event(&mut app, "workspaces.changed", |data| data.as_array().unwrap().iter().any(|w| w["name"] == "Home")).await;
}

/// X122: the model, effort and mode a new Claude session starts with are
/// the account's, so the same in every Mac's app.
#[tokio::test]
async fn claude_defaults_set_in_one_macs_app_reach_the_other_macs_app() {
    let (mini, addr) = central(&[]).await;
    let book = mac(BOOK, "Alex's MacBook Pro").await;
    let air = mac(AIR, "Alex's MacBook Air").await;
    link(&book, &mini, &addr, "Alex's MacBook Pro").await;
    link(&air, &mini, &addr, "Alex's MacBook Air").await;
    within(Duration::from_secs(10), "every Personal on the Air", || async { air.names().await.len() == 3 }).await;
    // Nothing is set at first.
    assert_eq!(air.call::<Value>("claude.defaults", json!({})).await, json!({}));
    let mut app = Client::connect_app(&air.socket, air.home.path()).await.unwrap();
    let mut own = Client::connect_app(&book.socket, book.home.path()).await.unwrap();
    let set: Value = book.call("claude.set_defaults", json!({ "model": "opus", "effort": "xhigh", "mode": "auto" })).await;
    let all = json!({ "model": "opus", "effort": "xhigh", "mode": "auto" });
    assert_eq!(set, all);
    // The MacBook's own app, another window of it, hears it at once; the
    // Air's once the change came through the central host.
    for app in [&mut own, &mut app] {
        next_event(app, "claude.defaults_changed", |data| *data == all).await;
    }
    assert_eq!(air.call::<Value>("claude.defaults", json!({})).await, all);
    assert_eq!(mini.call::<Value>("claude.defaults", json!({})).await, all);
    // One the daemon does not take changes nothing.
    let e = book.try_call("claude.set_defaults", json!({ "mode": "bypassPermissions" })).await.unwrap_err();
    assert!(e.starts_with("invalid_params"), "{e}");
    assert_eq!(book.call::<Value>("claude.defaults", json!({})).await, all);
}

/// X122: the default mode acts as a permission. One a member's log holds
/// without its app having set it is no other Mac's default; the model,
/// written the same way, is.
#[tokio::test]
async fn a_default_mode_written_into_a_members_log_is_not_the_other_macs_default() {
    let (mini, addr) = central(&[]).await;
    let mut book = mac(BOOK, "Alex's MacBook Pro").await;
    let air = mac(AIR, "Alex's MacBook Air").await;
    link(&book, &mini, &addr, "Alex's MacBook Pro").await;
    link(&air, &mini, &addr, "Alex's MacBook Air").await;
    within(Duration::from_secs(10), "every Personal on the Air", || async { air.names().await.len() == 3 }).await;
    let _: Value = mini.call("claude.set_defaults", json!({ "mode": "plan" })).await;
    within(Duration::from_secs(5), "Plan on the Air", || async { air.call::<Value>("claude.defaults", json!({})).await == json!({ "mode": "plan" }) }).await;

    write_into_own_log(&mut book, "claude_defaults", "new_session", "mode", json!("auto")).await;
    write_into_own_log(&mut book, "claude_defaults", "new_session", "model", json!("haiku")).await;
    // The model arrives, so the mode written before it did too: it does not count.
    for d in [&air, &mini] {
        within(Duration::from_secs(15), "the model on the others", || async {
            d.call::<Value>("claude.defaults", json!({})).await["model"] == "haiku"
        })
        .await;
        assert_eq!(d.call::<Value>("claude.defaults", json!({})).await, json!({ "model": "haiku", "mode": "plan" }));
    }
}

/// A host's Git settings as they hold there.
async fn git(d: &Daemon) -> Value {
    d.call("git.settings", json!({})).await
}

/// X55: the branch prefix set in a member's app is the central host's
/// too; an archive field set there counts once the central host made the
/// change its own, and the same field written into the member's log
/// without its app counts nowhere. The other Git settings stay each
/// Mac's own.
#[tokio::test]
async fn account_git_settings_set_in_a_members_app_reach_the_central_host() {
    let (mini, addr) = central(&[]).await;
    let mut book = mac(BOOK, "Alex's MacBook Pro").await;
    link(&book, &mini, &addr, "Alex's MacBook Pro").await;
    within(Duration::from_secs(10), "both Personal on studio-mini", || async { mini.names().await.len() == 2 }).await;

    let set: Value = book.call("git.set_settings", json!({ "branch_prefix": "alex/", "auto_fix_prs": true })).await;
    assert_eq!((&set["branch_prefix"], &set["auto_fix_prs"]), (&json!("alex/"), &json!(true)));
    within(Duration::from_secs(10), "the prefix on studio-mini", || async { git(&mini).await["branch_prefix"] == "alex/" }).await;
    assert_eq!(git(&mini).await["auto_fix_prs"], false);

    // Written into the MacBook's log without its app: never asked, never
    // anyone's. The prefix after it says it arrived.
    write_into_own_log(&mut book, "git_archive", "git", "delete_remote_branch", json!(true)).await;
    write_into_own_log(&mut book, "git_defaults", "git", "branch_prefix", json!("after/")).await;
    within(Duration::from_secs(15), "the later prefix on studio-mini", || async { git(&mini).await["branch_prefix"] == "after/" }).await;
    for d in [&mini, &book] {
        assert_eq!(git(d).await["delete_remote_branch"], false);
    }

    // Set in the MacBook's app: asked of studio-mini, which makes it its
    // own, and then every Mac's. studio-mini's app hears it.
    let mut minis_app = Client::connect_app(&mini.socket, mini.home.path()).await.unwrap();
    // X127: until studio-mini takes it, the MacBook's app sees it asked.
    let asked: Value = book.call("git.set_settings", json!({ "delete_remote_branch": true })).await;
    assert_eq!((&asked["delete_remote_branch"], &asked["asked"]), (&json!(false), &json!({ "delete_remote_branch": true })));
    for d in [&mini, &book] {
        within(Duration::from_secs(15), "the switch once studio-mini took it", || async { git(d).await["delete_remote_branch"] == true }).await;
    }
    within(Duration::from_secs(15), "nothing asked on the MacBook once taken", || async { git(&book).await.get("asked").is_none() }).await;
    // An app's `asked` is no setting of its own.
    let _: Value = book.call("git.set_settings", json!({ "asked": { "warn_unpushed": false } })).await;
    assert!(std::fs::read_to_string(book.home.path().join("git.toml")).is_ok_and(|t| !t.contains("asked")));
    next_event(&mut minis_app, "git.settings_changed", |data| data["delete_remote_branch"] == true).await;
}

/// X55: an archive setting made in the app of a Mac that is its own central
/// host stays that Mac's once it joins one that set nothing, and is no
/// other Mac's.
#[tokio::test]
async fn an_archive_setting_made_before_a_mac_joins_a_central_host_stays_its_own() {
    let (mini, addr) = central(&[]).await;
    let book = mac(BOOK, "Alex's MacBook Pro").await;
    let set: Value = book.call("git.set_settings", json!({ "archive_worktree": "keep" })).await;
    assert_eq!(set["archive_worktree"], "keep");

    link(&book, &mini, &addr, "Alex's MacBook Pro").await;
    for d in [&mini, &book] {
        within(Duration::from_secs(10), "both Personal on both", || async { d.names().await.len() == 2 }).await;
    }
    assert_eq!(git(&book).await["archive_worktree"], "keep");
    assert_eq!(git(&mini).await["archive_worktree"], "remove");
}

/// X55: a central host's Keep outlives a Mac that joins with Always and
/// the delete on origin, set in its app later while it was alone. The
/// branch stays on both, so on origin too; the switch for origin is the
/// Mac's own until the central host sets it.
#[tokio::test]
async fn a_mac_that_joins_brings_no_wider_archive_setting_to_its_central_host() {
    let (mini, addr) = central(&[]).await;
    let book = mac(BOOK, "Alex's MacBook Pro").await;
    let air = mac(AIR, "Alex's MacBook Air").await;
    link(&air, &mini, &addr, "Alex's MacBook Air").await;
    macs_known(&mini, 2).await;
    let _: Value = mini.call("git.set_settings", json!({ "archive_branch": "keep" })).await;
    let _: Value = book.call("git.set_settings", json!({ "archive_branch": "always", "delete_remote_branch": true })).await;

    link(&book, &mini, &addr, "Alex's MacBook Pro").await;
    within(Duration::from_secs(10), "studio-mini's Keep on the MacBook", || async { git(&book).await["archive_branch"] == "keep" }).await;
    // The prefix after it says the MacBook's changes arrived.
    let _: Value = book.call("git.set_settings", json!({ "branch_prefix": "alex/" })).await;
    within(Duration::from_secs(10), "the MacBook's prefix on studio-mini", || async { git(&mini).await["branch_prefix"] == "alex/" }).await;
    let minis = git(&mini).await;
    assert_eq!((&minis["archive_branch"], &minis["delete_remote_branch"]), (&json!("keep"), &json!(false)));
    assert_eq!(git(&book).await["archive_branch"], "keep");

    let _: Value = mini.call("git.set_settings", json!({ "delete_remote_branch": false })).await;
    within(Duration::from_secs(10), "studio-mini's switch on the MacBook", || async { git(&book).await["delete_remote_branch"] == false }).await;
}

/// Until Settings on `d` lists `n` Macs in its account, itself included.
async fn macs_known(d: &Daemon, n: usize) {
    within(Duration::from_secs(15), "the account's Macs in Settings", || async { d.call::<Vec<Value>>("worker.settings", json!({})).await.len() == n }).await;
}

/// `central`'s branch prefix on each of `members`, set now: what it set
/// before has arrived there too.
async fn caught_up(central: &Daemon, members: &[&Daemon], prefix: &str) {
    let _: Value = central.call("git.set_settings", json!({ "branch_prefix": prefix })).await;
    for d in members {
        within(Duration::from_secs(15), "the central host's prefix", || async { git(d).await["branch_prefix"] == prefix }).await;
    }
}

/// X55: studio-max set Always while it was alone, joined studio-mini, and
/// is the central host once studio-mini is off: Always is still its own,
/// and the MacBooks go by theirs.
#[tokio::test]
async fn an_archive_setting_made_while_alone_stays_that_macs_when_it_becomes_the_central_host() {
    let (mut mini, mini_addr) = central(&[]).await;
    let (book, air) = tokio::join!(mac(BOOK, "Alex's MacBook Pro"), mac(AIR, "Alex's MacBook Air"));
    // At an address of its own: a host links to none of its own.
    let (home, port) = (tempfile::tempdir().unwrap(), free_port());
    std::fs::write(home.path().join("link.json"), json!({ "central": null, "worker": { "id": "22222222-2222-4222-8222-222222222222", "name": "studio-max", "enabled": false } }).to_string()).unwrap();
    std::fs::write(home.path().join("mobile.json"), format!(r#"{{ "enabled": true, "port": {port} }}"#)).unwrap();
    let max = Daemon::start(home, &[("MOONLET_MOBILE_ADDRS", "::1"), ("MOONLET_WORKER_PING_MS", "200")]).await;
    let max_addr = format!("[::1]:{port}");
    listening_again(&max, &max_addr).await;
    let _: Value = max.call("git.set_settings", json!({ "archive_branch": "always" })).await;
    for (d, name) in [(&max, "studio-max"), (&book, "Alex's MacBook Pro"), (&air, "Alex's MacBook Air")] {
        link(d, &mini, &mini_addr, name).await;
    }
    for d in [&max, &book, &air] {
        macs_known(d, 4).await;
    }
    mini.stop();
    let _: Value = max.call("link.set", json!({ "central": null })).await;
    link(&book, &max, &max_addr, "Alex's MacBook Pro").await;
    link(&air, &max, &max_addr, "Alex's MacBook Air").await;
    caught_up(&max, &[&book, &air], "max/").await;
    for (d, branch) in [(&max, "always"), (&book, "merged"), (&air, "merged")] {
        assert_eq!(git(d).await["archive_branch"], branch);
    }
}

/// X55: studio-mini set Always and the delete on origin while it was
/// alone. The Macs that join it keep their own, until studio-mini's app sets
/// a field again: then that counts on every Mac.
#[tokio::test]
async fn an_archive_setting_made_while_alone_is_no_joining_macs_until_it_is_set_again() {
    let (mini, addr) = central(&[]).await;
    let (book, air) = tokio::join!(mac(BOOK, "Alex's MacBook Pro"), mac(AIR, "Alex's MacBook Air"));
    std::fs::write(air.home.path().join("git.toml"), "archive_branch = \"keep\"\n").unwrap();
    let wide = json!({ "archive_branch": "always", "delete_remote_branch": true });
    let _: Value = mini.call("git.set_settings", wide.clone()).await;
    link(&book, &mini, &addr, "Alex's MacBook Pro").await;
    link(&air, &mini, &addr, "Alex's MacBook Air").await;
    macs_known(&mini, 3).await;
    caught_up(&mini, &[&book, &air], "one/").await;
    for (d, branch, origin) in [(&mini, "always", true), (&book, "merged", false), (&air, "keep", false)] {
        let g = git(d).await;
        assert_eq!((&g["archive_branch"], &g["delete_remote_branch"]), (&json!(branch), &json!(origin)));
    }
    let _: Value = mini.call("git.set_settings", wide).await;
    caught_up(&mini, &[&book, &air], "two/").await;
    for d in [&mini, &book, &air] {
        let g = git(d).await;
        assert_eq!((&g["archive_branch"], &g["delete_remote_branch"]), (&json!("always"), &json!(true)));
    }
}

#[tokio::test]
async fn a_member_that_missed_a_change_has_it_at_its_next_exchange() {
    let (mini, addr) = central(&[]).await;
    let book = mac(BOOK, "Alex's MacBook Pro").await;
    // The Air hears no account.changed, and exchanges every half second.
    let air = mac_with(
        AIR,
        "Alex's MacBook Air",
        &[
            ("MOONLET_TEST_IGNORE_ACCOUNT_EVENTS", "1"),
            ("MOONLET_ACCOUNT_RESYNC_MS", "500"),
        ],
    )
    .await;
    link(&book, &mini, &addr, "Alex's MacBook Pro").await;
    link(&air, &mini, &addr, "Alex's MacBook Air").await;
    within(
        Duration::from_secs(10),
        "every Personal on the Air",
        || async { air.names().await.len() == 3 },
    )
    .await;
    let books = book.workspaces().await[0].clone();
    rename(&book, &books.id, "Home").await;
    within(Duration::from_secs(3), "the rename on the Air", || async {
        air.names().await.contains(&"Home".to_string())
    })
    .await;
}

/// The MacBook renames its workspace "Home", is backed up, renames it to
/// each of `lost` (which studio-mini takes), comes back from the backup
/// while studio-mini is away, and renames it "Studio": under the number
/// its first lost change had. Both end with "Studio".
async fn a_log_that_went_back_after(lost: &[&str]) {
    let (mut mini, addr) = central(&[]).await;
    let mut book = mac(BOOK, "Alex's MacBook Pro").await;
    let books = book.workspaces().await[0].clone();
    link(&book, &mini, &addr, "Alex's MacBook Pro").await;
    rename(&book, &books.id, "Home").await;
    within(Duration::from_secs(10), "Home on studio-mini", || async {
        mini.names().await == ["Home", "Personal"]
    })
    .await;
    let log = book.home.path().join("account.json");
    let backup = std::fs::read(&log).unwrap();
    for name in lost {
        rename(&book, &books.id, name).await;
        within(Duration::from_secs(10), "the rename on studio-mini", || async {
            mini.names().await.contains(&name.to_string())
        })
        .await;
    }

    mini.stop();
    book.stop();
    std::fs::write(&log, &backup).unwrap();
    book.restart().await;
    rename(&book, &books.id, "Studio").await;
    mini.restart().await;
    listening_again(&mini, &addr).await;
    for d in [&mini, &book] {
        within(Duration::from_secs(20), "Studio on both", || async {
            d.names().await == ["Personal", "Studio"]
        })
        .await;
    }
}

#[tokio::test]
async fn a_change_made_after_a_members_log_went_back_reaches_the_central_host() {
    a_log_that_went_back_after(&["Work"]).await;
}

#[tokio::test]
async fn a_change_made_after_a_member_lost_more_changes_than_it_made_since_reaches_the_central_host() {
    a_log_that_went_back_after(&["Work", "Office"]).await;
}

#[tokio::test]
async fn a_phone_never_hears_the_accounts_changes() {
    use moonlet_proto::read_frame;
    let (mini, addr) = central(&[]).await;
    let book = mac(BOOK, "Alex's MacBook Pro").await;
    let phone = pair(&mini, &addr, "iPhone", DeviceKind::Phone).await;
    let mut s = raw(&addr, &phone, "moonlet-mobile").await;
    link(&book, &mini, &addr, "Alex's MacBook Pro").await;
    let books = book.workspaces().await[0].clone();
    within(
        Duration::from_secs(10),
        "the MacBook's Personal on studio-mini",
        || async { mini.workspaces().await.iter().any(|w| w.id == books.id) },
    )
    .await;
    rename(&book, &books.id, "Home").await;
    // The phone hears that the workspaces changed, never the changes.
    let mut heard = Vec::new();
    let deadline = Instant::now() + Duration::from_secs(5);
    while !heard
        .iter()
        .any(|(n, d): &(String, Value)| n == "workspaces.changed" && d.to_string().contains("Home"))
    {
        let Ok(frame) = tokio::time::timeout_at(deadline.into(), read_frame(&mut s)).await else {
            break;
        };
        if let Some(Frame::Json(Message::Event { name, data })) = frame.unwrap() {
            heard.push((name, data));
        }
    }
    let names: Vec<&str> = heard.iter().map(|(n, _)| n.as_str()).collect();
    assert!(names.contains(&"workspaces.changed"), "{names:?}");
    assert!(!names.contains(&"account.changed"), "{names:?}");
}

/// The error code of request `account.sync` sent on `s`.
async fn sync_refused(s: &mut tokio::net::TcpStream) -> Option<String> {
    use moonlet_proto::{read_frame, write_frame};
    let req = Message::Request {
        id: 1,
        method: "account.sync".into(),
        params: json!({ "version": {}, "changes": [] }),
    };
    write_frame(s, &Frame::Json(req)).await.unwrap();
    loop {
        match tokio::time::timeout(Duration::from_secs(10), read_frame(s))
            .await
            .expect("no reply")
        {
            Ok(Some(Frame::Json(Message::Response { id: 1, error, .. }))) => {
                return error.map(|e| e.code);
            }
            Ok(Some(_)) => {}
            other => panic!("the connection ended: {other:?}"),
        }
    }
}

/// Sends request `id` on `s` and returns its reply, answering the central
/// host's pings meanwhile, as a member's daemon does.
async fn ask(s: &mut tokio::net::TcpStream, id: u64, method: &str, params: Value) -> Message {
    use moonlet_proto::{read_frame, write_frame};
    let req = Message::Request {
        id,
        method: method.into(),
        params,
    };
    write_frame(s, &Frame::Json(req)).await.unwrap();
    loop {
        match tokio::time::timeout(Duration::from_secs(20), read_frame(s))
            .await
            .expect("no reply")
        {
            Ok(Some(Frame::Json(m @ Message::Response { id: rid, .. }))) if rid == id => return m,
            Ok(Some(Frame::Json(Message::Request { id: ping, method, .. }))) if method == "worker.ping" => {
                write_frame(s, &Frame::Json(Message::ok(ping, json!({})))).await.unwrap();
            }
            Ok(Some(_)) => {}
            other => panic!("the connection ended: {other:?}"),
        }
    }
}

#[tokio::test]
async fn a_member_sends_only_its_own_changes() {
    let (mini, addr) = central(&[SLOW_PINGS]).await;
    let token = pair(&mini, &addr, "Alex's MacBook Pro", DeviceKind::Desktop).await;
    let mut s = raw_linked(&addr, &token, BOOK, "moonletd-worker").await;
    let reg = registration(BOOK, "Alex's MacBook Pro");
    assert!(matches!(
        ask(&mut s, 1, "worker.register", reg).await,
        Message::Response { error: None, .. }
    ));
    let w = mini.workspaces().await[0].clone();
    // Stamped now, so it is the latest change to the name.
    let now = now_ms();
    let rename = |member: &str, name: &str| json!({ "stamp": { "ms": now, "n": 0, "member": member }, "seq": 1, "kind": "workspace", "id": w.id, "op": { "set": { "field": "name", "value": name } } });
    // Stamped as another member: dropped, so it cannot take that member's
    // numbers before it does.
    let other = format!("{AIR}.a1b2c3");
    ask(
        &mut s,
        2,
        "account.sync",
        json!({ "version": {}, "changes": [rename(&other, "Forged")] }),
    )
    .await;
    assert_eq!(mini.names().await, ["Personal"]);
    // Nor under a name that only starts like its own.
    for name in [
        format!("{BOOK}.toolongsuffix"),
        format!("{BOOK}."),
        format!("{BOOK}.k3x9q2.extra"),
    ] {
        ask(
            &mut s,
            9,
            "account.sync",
            json!({ "version": {}, "changes": [renamed(&name, 1, &w.id, "Forged")] }),
        )
        .await;
    }
    assert_eq!(mini.names().await, ["Personal"]);
    // Its own change is taken.
    let own = format!("{BOOK}.k3x9q2");
    ask(
        &mut s,
        3,
        "account.sync",
        json!({ "version": {}, "changes": [rename(&own, "Home")] }),
    )
    .await;
    assert_eq!(mini.names().await, ["Home"]);
}

/// For a central host whose stand-in Macs ([`member`]) answer no ping while
/// the test awaits something else: at 200 ms, three pings missed during a
/// slow pairing drop them.
const SLOW_PINGS: (&str, &str) = ("MOONLET_WORKER_PING_MS", "30000");

/// A raw connection of a Mac paired with `central` that registered as
/// worker `id`, as a member's daemon does.
async fn member(central: &Daemon, addr: &str, id: &str, name: &str) -> tokio::net::TcpStream {
    let token = pair(central, addr, name, DeviceKind::Desktop).await;
    let mut s = raw_linked(addr, &token, id, "moonletd-worker").await;
    let reg = registration(id, name);
    assert!(matches!(
        ask(&mut s, 1, "worker.register", reg).await,
        Message::Response { error: None, .. }
    ));
    s
}

/// The changes of the next `account.changed` that `s` hears.
async fn next_account_changed(s: &mut tokio::net::TcpStream) -> Vec<Value> {
    use moonlet_proto::read_frame;
    loop {
        match tokio::time::timeout(Duration::from_secs(10), read_frame(s))
            .await
            .expect("no account.changed")
        {
            Ok(Some(Frame::Json(Message::Event { name, data }))) if name == "account.changed" => {
                return data["changes"].as_array().unwrap().clone();
            }
            Ok(Some(_)) => {}
            other => panic!("the connection ended: {other:?}"),
        }
    }
}

#[tokio::test]
async fn two_changes_sent_under_one_number_reach_the_others_as_the_first_only() {
    let (mini, addr) = central(&[SLOW_PINGS]).await;
    let mut book = member(&mini, &addr, BOOK, "Alex's MacBook Pro").await;
    let mut air = member(&mini, &addr, AIR, "Alex's MacBook Air").await;
    let w = mini.workspaces().await[0].clone();
    let log = format!("{BOOK}.k3x9q2");
    ask(
        &mut book,
        2,
        "account.sync",
        json!({ "version": {}, "changes": [renamed(&log, 1, &w.id, "Home"), renamed(&log, 1, &w.id, "Away")] }),
    )
    .await;
    let heard = next_account_changed(&mut air).await;
    let names: Vec<&Value> = heard.iter().map(|c| &c["op"]["set"]["value"]).collect();
    assert_eq!(names, [&json!("Home")]);
    assert_eq!(mini.names().await, ["Home"]);
}

#[tokio::test]
async fn a_change_the_central_host_already_holds_is_not_passed_on_again() {
    let (mini, addr) = central(&[SLOW_PINGS]).await;
    let mut book = member(&mini, &addr, BOOK, "Alex's MacBook Pro").await;
    let mut air = member(&mini, &addr, AIR, "Alex's MacBook Air").await;
    let w = mini.workspaces().await[0].clone();
    let log = format!("{BOOK}.k3x9q2");
    let home = renamed(&log, 1, &w.id, "Home");
    for id in [2, 3] {
        ask(
            &mut book,
            id,
            "account.sync",
            json!({ "version": {}, "changes": [home] }),
        )
        .await;
    }
    ask(
        &mut book,
        4,
        "account.sync",
        json!({ "version": {}, "changes": [renamed(&log, 2, &w.id, "Away")] }),
    )
    .await;
    // The MacBook Air hears the first and the third, never the second.
    let seqs = |changes: Vec<Value>| -> Vec<u64> {
        changes.iter().map(|c| c["seq"].as_u64().unwrap()).collect()
    };
    assert_eq!(seqs(next_account_changed(&mut air).await), [1]);
    assert_eq!(seqs(next_account_changed(&mut air).await), [2]);
}

#[tokio::test]
async fn a_central_host_whose_account_cannot_be_read_answers_no_account() {
    // A folder where the log should be cannot be read, nor moved aside.
    let (mini, addr) =
        central_prepared(|home| std::fs::create_dir(home.join("account.json")).unwrap(), &[]).await;
    let mut book = member(&mini, &addr, BOOK, "Alex's MacBook Pro").await;
    let reply = ask(
        &mut book,
        2,
        "account.sync",
        json!({ "version": {}, "changes": [] }),
    )
    .await;
    assert_eq!(refused(&reply), Some("no_account"));
}

#[tokio::test]
async fn no_member_sends_changes_as_the_central_host() {
    let (mini, addr) = central(&[]).await;
    // The central host's worker id is no secret: its log is named after it.
    let info: Value = mini.call("link.get", json!({})).await;
    let central_id = info["worker"]["id"].as_str().unwrap().to_string();
    let token = pair(&mini, &addr, "Alex's MacBook Pro", DeviceKind::Desktop).await;
    let mut s = raw_linked(&addr, &token, &central_id, "moonletd-worker").await;
    let reg = registration(&central_id, "studio-mini");
    ask(&mut s, 1, "worker.register", reg).await;
    let w = mini.workspaces().await[0].clone();
    let now = now_ms();
    let change = json!({ "stamp": { "ms": now, "n": 0, "member": format!("{central_id}.k3x9q2") }, "seq": 1, "kind": "workspace", "id": w.id, "op": { "set": { "field": "name", "value": "Forged" } } });
    ask(
        &mut s,
        2,
        "account.sync",
        json!({ "version": {}, "changes": [change] }),
    )
    .await;
    assert_eq!(mini.names().await, ["Personal"]);
}

#[tokio::test]
async fn a_central_host_whose_worker_id_changed_goes_on_under_the_new_one_and_keeps_its_history() {
    // The central host's log was made before its link.json was lost, so it
    // is named after a worker id it no longer has.
    let old = "5e0c2b7d-91a4-4f3e-b6d8-2a7f0c9e1d35";
    let named = |seq: u64, field: &str, value: Value| json!({ "stamp": { "ms": 1_793_000_000_000u64 + seq, "n": 0, "member": format!("{old}.k3x9q2") }, "seq": seq, "kind": "workspace", "id": "w1", "op": { "set": { "field": field, "value": value } } });
    let history = vec![
        named(1, "name", json!("Studio")),
        named(2, "created_at", json!(1)),
    ];
    let (mini, addr) = central_prepared(
        |home| {
            std::fs::write(
                home.join("account.json"),
                json!({ "member": format!("{old}.k3x9q2"), "changes": history }).to_string(),
            )
            .unwrap();
        },
        &[SLOW_PINGS],
    )
    .await;
    assert_eq!(mini.names().await, ["Studio"]);
    // Its new changes go under its current worker id.
    let info: Value = mini.call("link.get", json!({})).await;
    let id = info["worker"]["id"].as_str().unwrap().to_string();
    let w = mini.workspaces().await[0].clone();
    rename(&mini, &w.id, "Studio mini").await;
    // A Mac cannot link under the old id: it is this host's own.
    let token = pair(&mini, &addr, "Alex's MacBook Pro", DeviceKind::Desktop).await;
    let mut own = raw_linked(&addr, &token, old, "moonletd-worker").await;
    let reg = ask(&mut own, 1, "worker.register", registration(old, "studio-mini")).await;
    assert_eq!(refusal(&reg), Some(("forbidden", "that worker id is this host's own")));
    let mut s = member(&mini, &addr, BOOK, "Alex's MacBook Pro").await;
    let got = ask(
        &mut s,
        2,
        "account.sync",
        json!({ "version": {}, "changes": [] }),
    )
    .await;
    let Message::Response {
        result: Some(r), ..
    } = got
    else {
        panic!("{got:?}")
    };
    let version: std::collections::BTreeMap<String, u64> =
        serde_json::from_value(r["version"].clone()).unwrap();
    assert!(
        version.keys().any(|k| k.starts_with(&format!("{id}."))),
        "{version:?}"
    );
    // A Mac under the old id cannot rewrite what the old log said.
    let now = now_ms();
    let mut forged = named(1, "name", json!("Forged"));
    forged["stamp"]["ms"] = json!(now);
    ask(
        &mut s,
        3,
        "account.sync",
        json!({ "version": {}, "changes": [forged] }),
    )
    .await;
    assert_eq!(mini.names().await, ["Studio mini"]);
    // Nor add new changes under it: the name stays this host's.
    let more = renamed(&format!("{old}.k3x9q2"), 3, &w.id, "Forged again");
    ask(
        &mut s,
        4,
        "account.sync",
        json!({ "version": {}, "changes": [more] }),
    )
    .await;
    assert_eq!(mini.names().await, ["Studio mini"]);
}

async fn account(d: &Daemon) -> Value {
    d.call("account.get", json!({})).await
}

#[tokio::test]
async fn a_host_says_which_account_it_shares() {
    let (mini, addr) = central(&[]).await;
    let book = mac(BOOK, "Alex's MacBook Pro").await;
    let mini_id = {
        let info: Value = mini.call("link.get", json!({})).await;
        info["worker"]["id"].as_str().unwrap().to_string()
    };
    // Each is its own account until the MacBook links.
    assert_eq!(account(&mini).await["account"], json!(mini_id));
    assert_eq!(
        account(&book).await,
        json!({ "account": BOOK, "central": null })
    );
    link(&book, &mini, &addr, "Alex's MacBook Pro").await;
    within(
        Duration::from_secs(10),
        "the MacBook in studio-mini's account",
        || async { account(&book).await["account"] == json!(mini_id) },
    )
    .await;
    assert_eq!(account(&book).await["central"], json!("studio-mini"));
    // Without a central host it is its own account again, and keeps the
    // workspaces it shared.
    let _: Value = book.call("link.set", json!({ "central": null })).await;
    assert_eq!(
        account(&book).await,
        json!({ "account": BOOK, "central": null })
    );
    assert_eq!(book.names().await.len(), 2);
}

/// The code and message of a refused `reply`.
fn refusal(reply: &Message) -> Option<(&str, &str)> {
    match reply {
        Message::Response { error: Some(e), .. } => Some((e.code.as_str(), e.message.as_str())),
        _ => None,
    }
}

fn refused(reply: &Message) -> Option<&str> {
    match reply {
        Message::Response { error: Some(e), .. } => Some(e.code.as_str()),
        _ => None,
    }
}

#[tokio::test]
async fn a_worker_id_stays_with_its_mac_across_a_restart_of_the_central_host() {
    let (mut mini, addr) = central(&[]).await;
    let paired = pair(&mini, &addr, "Alex's MacBook Pro", DeviceKind::Desktop).await;
    let book = link_token(&addr, &paired, BOOK).await;
    let mut s = raw(&addr, &book, "moonletd-worker").await;
    assert_eq!(
        refused(
            &ask(
                &mut s,
                1,
                "worker.register",
                registration(BOOK, "Alex's MacBook Pro")
            )
            .await
        ),
        None
    );
    drop(s);
    mini.restart().await;
    listening_again(&mini, &addr).await;
    // Another paired Mac that knows the MacBook's worker id cannot take it,
    // and with it the MacBook's account changes.
    let other = pair(&mini, &addr, "Another Mac", DeviceKind::Desktop).await;
    let mut t = raw_linked(&addr, &other, BOOK, "moonletd-worker").await;
    assert_eq!(
        refused(
            &ask(
                &mut t,
                1,
                "worker.register",
                registration(BOOK, "Another Mac")
            )
            .await
        ),
        Some("forbidden")
    );
    let mut s = raw(&addr, &book, "moonletd-worker").await;
    assert_eq!(
        refused(
            &ask(
                &mut s,
                1,
                "worker.register",
                registration(BOOK, "Alex's MacBook Pro")
            )
            .await
        ),
        None
    );
}

#[tokio::test]
async fn a_phone_never_registers_as_a_worker() {
    let (mini, addr) = central(&[]).await;
    let phone = pair(&mini, &addr, "iPhone", DeviceKind::Phone).await;
    let mut s = raw(&addr, &phone, "moonletd-worker").await;
    assert_eq!(
        refused(&ask(&mut s, 1, "worker.register", registration(BOOK, "iPhone")).await),
        Some("forbidden")
    );
}

#[tokio::test]
async fn edits_made_before_a_macs_worker_id_changed_reach_the_central_host() {
    let (mini, addr) = central(&[]).await;
    let mut book = mac(BOOK, "Alex's MacBook Pro").await;
    let w = book.workspaces().await[0].clone();
    rename(&book, &w.id, "Train").await;
    // link.json is made again, with a new worker id, before it ever links.
    std::fs::write(book.home.path().join("link.json"), json!({ "central": null, "worker": { "id": AIR, "name": "Alex's MacBook Pro", "enabled": false } }).to_string()).unwrap();
    book.restart().await;
    link(&book, &mini, &addr, "Alex's MacBook Pro").await;
    within(
        Duration::from_secs(10),
        "the rename on studio-mini",
        || async { mini.names().await.contains(&"Train".to_string()) },
    )
    .await;
}

#[tokio::test]
async fn only_a_linked_mac_syncs_the_account() {
    let (mini, addr) = central(&[]).await;
    let phone = pair(&mini, &addr, "iPhone", DeviceKind::Phone).await;
    let mut s = raw(&addr, &phone, "moonlet-mobile").await;
    assert_eq!(sync_refused(&mut s).await.as_deref(), Some("forbidden"));
    // Saying it is a worker's daemon is not enough: a phone is no member.
    let mut s = raw(&addr, &phone, "moonletd-worker").await;
    assert_eq!(sync_refused(&mut s).await.as_deref(), Some("forbidden"));
    // Nor a Mac's connection that never registered as a worker.
    let mac = pair(&mini, &addr, "Alex's MacBook Pro", DeviceKind::Desktop).await;
    let mut s = raw(&addr, &mac, "moonletd-worker").await;
    assert_eq!(sync_refused(&mut s).await.as_deref(), Some("forbidden"));
    let mut cli = Client::connect(&mini.socket, "moonlet-cli").await.unwrap();
    let e = cli
        .request::<_, Value>("account.sync", json!({ "version": {}, "changes": [] }))
        .await
        .unwrap_err();
    assert!(e.to_string().contains("forbidden"), "{e}");
}

/// The slugs of workspace `ws`'s design systems on `d` (X64).
/// None while `d` does not know the workspace yet.
async fn systems(d: &Daemon, ws: &str) -> Vec<String> {
    let list: Vec<Value> = d
        .app()
        .await
        .request("design.systems", json!({ "workspace": ws }))
        .await
        .unwrap_or_default();
    list.iter().map(|s| s["slug"].as_str().unwrap().to_string()).collect()
}

#[tokio::test]
async fn design_systems_follow_a_workspace_merged_on_another_member_and_on_start() {
    let (mut mini, addr) = central(&[]).await;
    let book = mac(BOOK, "Alex's MacBook Pro").await;
    link(&book, &mini, &addr, "Alex's MacBook Pro").await;
    let minis = mini.workspaces().await[0].id.clone();
    let _: Value = mini
        .call(
            "design.system.create",
            json!({ "workspace": minis, "name": "Acme web", "sources": [], "cover": "none", "agent": false }),
        )
        .await;
    within(
        Duration::from_secs(10),
        "both Personal on the MacBook",
        || async { book.names().await.len() == 2 },
    )
    .await;
    let books = book.workspaces().await.into_iter().find(|w| w.id != minis).unwrap().id;
    // The MacBook merges studio-mini's "Personal" into its own (X68).
    let _: Value = book
        .call("workspace.merge", json!({ "id": minis, "into": books }))
        .await;
    within(
        Duration::from_secs(5),
        "Acme web under the MacBook's Personal on studio-mini",
        || async { systems(&mini, &books).await == ["acme-web"] },
    )
    .await;
    assert!(!mini.home.path().join("design").join(&minis).exists());

    // A system left under the merged id, as v0.1.33's merges left them,
    // moves when the daemon starts. Written with it stopped: a running one
    // moves the merged id's folders away as it follows the merge.
    mini.stop();
    let left = mini.home.path().join("design").join(&minis).join("systems/billing");
    std::fs::create_dir_all(&left).unwrap();
    std::fs::write(left.join("config.toml"), "name = \"Billing\"\ncreated_at = 1\n").unwrap();
    mini.restart().await;
    within(
        Duration::from_secs(5),
        "Billing under the MacBook's Personal after a restart",
        || async { systems(&mini, &books).await == ["acme-web", "billing"] },
    )
    .await;
}

/// What `d` holds of a design system's file `path` (X71), in the library
/// (X95).
fn design_file(d: &Daemon, slug: &str, path: &str) -> Option<String> {
    std::fs::read_to_string(d.home.path().join("design").join("library").join("systems").join(slug).join(path)).ok()
}

#[tokio::test]
async fn a_design_system_made_on_one_member_is_copied_to_every_member_and_follows_its_edits() {
    let (mini, addr) = central(&[]).await;
    let book = mac(BOOK, "Alex's MacBook Pro").await;
    let air = mac(AIR, "Alex's MacBook Air").await;
    link(&book, &mini, &addr, "Alex's MacBook Pro").await;
    link(&air, &mini, &addr, "Alex's MacBook Air").await;
    let books = book.workspaces().await[0].id.clone();
    let _: Value = book
        .call(
            "design.system.create",
            json!({ "workspace": books, "name": "Acme web", "sources": [], "cover": "none", "agent": false }),
        )
        .await;
    let folder = book.home.path().join("design").join("library").join("systems/acme-web");
    std::fs::write(folder.join("styles.css"), "@import \"tokens/colors.css\";\n").unwrap();
    for d in [&mini, &air] {
        within(Duration::from_secs(10), "Acme web copied", || async {
            design_file(d, "acme-web", "styles.css").as_deref() == Some("@import \"tokens/colors.css\";\n")
        })
        .await;
        assert_eq!(systems(d, &books).await, ["acme-web"]);
    }

    // An edit on the MacBook reaches the Air.
    std::fs::write(folder.join("styles.css"), "@import \"tokens/brand.css\";\n").unwrap();
    // Each Mac waits 0.8 s for its folders to settle, then its round copies:
    // over a second each on a busy Mac.
    within(Duration::from_secs(15), "the edit on the Air", || async {
        design_file(&air, "acme-web", "styles.css").as_deref() == Some("@import \"tokens/brand.css\";\n")
    })
    .await;

    // Removed on the MacBook, it goes from every copy.
    let _: Value = book
        .call("design.system.remove", json!({ "workspace": books, "slug": "acme-web" }))
        .await;
    for d in [&mini, &air] {
        within(Duration::from_secs(5), "Acme web gone", || async { systems(d, &books).await.is_empty() }).await;
    }
}

#[tokio::test]
async fn a_workspace_design_and_its_comments_reach_the_other_members() {
    let (mini, addr) = central(&[]).await;
    let book = mac(BOOK, "Alex's MacBook Pro").await;
    link(&book, &mini, &addr, "Alex's MacBook Pro").await;
    let minis = mini.workspaces().await[0].id.clone();
    let _: Value = mini
        .call(
            "design.system.create",
            json!({ "workspace": minis, "name": "Acme web", "sources": [], "cover": "none", "agent": false }),
        )
        .await;
    let checkout = mini.home.path().join("design").join(&minis).join("designs/checkout");
    std::fs::create_dir_all(checkout.join("pages")).unwrap();
    std::fs::write(checkout.join("design.toml"), "name = \"Checkout\"\nsystem = \"acme-web\"\n").unwrap();
    std::fs::write(checkout.join("pages/index.html"), "<main data-mid=\"m1\">Pay</main>\n").unwrap();
    std::fs::write(
        checkout.join("comments.json"),
        r#"[{"n":1,"page":"index","mid":"m1","tag":"main","text":"Pay","comment":"Bigger button"}]"#,
    )
    .unwrap();
    within(
        Duration::from_secs(10),
        "both Personal on the MacBook",
        || async { book.names().await.len() == 2 },
    )
    .await;
    within(Duration::from_secs(10), "Checkout on the MacBook", || async {
        let list: Vec<Value> = book.call("design.list", json!({ "workspace": minis })).await;
        list.iter().any(|d| d["slug"] == "checkout")
    })
    .await;
    let comments: Vec<Value> = book
        .call("design.comments", json!({ "workspace": minis, "slug": "checkout" }))
        .await;
    assert_eq!(comments.len(), 1);
    assert_eq!(comments[0]["comment"], "Bigger button");
    // The copy is read only, however a call names it.
    for (method, params) in [
        ("design.write_page", json!({ "workspace": minis, "slug": "checkout", "page": "index", "html": "<main>Changed</main>" })),
        ("design.check", json!({ "design": { "workspace": minis, "slug": "checkout" }, "fix": true })),
        ("design.comment.resolve", json!({ "workspace": minis, "slug": "checkout", "n": 1 })),
    ] {
        let refused = try_call(&book, method, params).await.unwrap_err();
        assert!(refused.contains("not_owner"), "{method}: {refused}");
    }
}

/// The MacBook, linked to studio-mini, which holds a design system: each
/// copy then waits between its two writes while the file `gate` is there.
/// Returns studio-mini's workspace.
async fn held_copies(gate: &std::path::Path) -> (Daemon, Daemon, String) {
    let (mini, addr) = central(&[]).await;
    let book = mac_with(BOOK, "Alex's MacBook Pro", &[("MOONLET_TEST_HOLD_COPY", gate.to_str().unwrap())]).await;
    link(&book, &mini, &addr, "Alex's MacBook Pro").await;
    let minis = mini.workspaces().await[0].id.clone();
    let _: Value = mini
        .call(
            "design.system.create",
            json!({ "workspace": minis, "name": "Acme web", "sources": [], "cover": "none", "agent": false }),
        )
        .await;
    within(Duration::from_secs(10), "Acme web copied to the MacBook", || async {
        design_file(&book, "acme-web", "config.toml").is_some()
    })
    .await;
    std::fs::write(gate, "hold").unwrap();
    let checkout = mini.home.path().join("design").join(&minis).join("designs/checkout");
    std::fs::create_dir_all(checkout.join("pages")).unwrap();
    std::fs::write(checkout.join("design.toml"), "name = \"Checkout\"\nsystem = \"acme-web\"\n").unwrap();
    std::fs::write(checkout.join("pages/index.html"), "<main data-mid=\"m1\">Pay</main>\n").unwrap();
    within(Duration::from_secs(10), "the MacBook's copy of Checkout held", || async {
        std::fs::read_to_string(gate).is_ok_and(|s| s == "held")
    })
    .await;
    (mini, book, minis)
}

/// What `d` lists of workspace `ws`'s designs: slug, owner's worker id
/// (null when `d`'s own) and error.
async fn designs_listed(d: &Daemon, ws: &str) -> Vec<(String, Value, Value)> {
    let list: Vec<Value> = d.call("design.list", json!({ "workspace": ws })).await;
    list.iter()
        .filter(|x| x["kind"] == "workspace")
        .map(|x| (x["slug"].as_str().unwrap_or_default().to_string(), x["owner"]["worker"].clone(), x["error"].clone()))
        .collect()
}

#[tokio::test]
async fn a_design_being_copied_is_never_listed_as_this_macs_own_nor_written() {
    let gate = tempfile::tempdir().unwrap();
    let gate = gate.path().join("copy");
    let (_mini, book, minis) = held_copies(&gate).await;
    // Between the copy's two writes: Checkout is not listed yet, so never
    // as the MacBook's own, and a change is refused as the owner's.
    assert_eq!(designs_listed(&book, &minis).await, []);
    let refused = try_call(
        &book,
        "design.write_page",
        json!({ "workspace": minis, "slug": "checkout", "page": "index", "html": "<main>Changed</main>" }),
    )
    .await
    .unwrap_err();
    assert!(refused.contains("not_owner"), "{refused}");
    std::fs::remove_file(&gate).unwrap();
    let listed = within_value(Duration::from_secs(10), "Checkout on the MacBook", || async {
        let l = designs_listed(&book, &minis).await;
        l.iter().any(|(s, _, _)| s == "checkout").then_some(l)
    })
    .await;
    assert_eq!(listed.len(), 1, "{listed:?}");
    assert!(listed[0].1.is_string() && listed[0].2.is_null(), "{listed:?}");
}

#[tokio::test]
async fn a_copy_cut_off_between_its_two_writes_is_copied_again_at_the_next_start() {
    let gate = tempfile::tempdir().unwrap();
    let gate = gate.path().join("copy");
    let (_mini, mut book, minis) = held_copies(&gate).await;
    // moonletd stops between the copy's two writes.
    book.stop();
    std::fs::remove_file(&gate).unwrap();
    book.restart().await;
    let listed = within_value(Duration::from_secs(20), "Checkout on the MacBook after a restart", || async {
        let l = designs_listed(&book, &minis).await;
        for (slug, owner, error) in &l {
            assert!(!owner.is_null(), "{slug} listed as the MacBook's own: {l:?}");
            assert!(error.is_null(), "{slug} listed broken: {l:?}");
        }
        l.iter().any(|(s, _, _)| s == "checkout").then_some(l)
    })
    .await;
    assert_eq!(listed.len(), 1, "{listed:?}");
    assert_eq!(listed[0].0, "checkout");
    // Once fetched, it stays the owner's.
    let refused = try_call(
        &book,
        "design.write_page",
        json!({ "workspace": minis, "slug": "checkout", "page": "index", "html": "<main>Changed</main>" }),
    )
    .await
    .unwrap_err();
    assert!(refused.contains("not_owner"), "{refused}");
}

#[tokio::test]
async fn what_a_member_notes_of_its_copies_only_its_user_can_read() {
    use std::os::unix::fs::PermissionsExt;
    let (mini, addr) = central(&[]).await;
    let book = mac(BOOK, "Alex's MacBook Pro").await;
    link(&book, &mini, &addr, "Alex's MacBook Pro").await;
    let minis = mini.workspaces().await[0].id.clone();
    let _: Value = mini
        .call(
            "design.system.create",
            json!({ "workspace": minis, "name": "Acme web", "sources": [], "cover": "none", "agent": false }),
        )
        .await;
    within(Duration::from_secs(10), "Acme web copied to the MacBook", || async {
        design_file(&book, "acme-web", "config.toml").is_some()
    })
    .await;
    let noted = book.home.path().join("design/.store/copies.json");
    let mode = std::fs::metadata(&noted).unwrap().permissions().mode() & 0o777;
    assert_eq!(mode, 0o600, "{mode:o}");
    // Nor the folder that holds the copies and the folders above them.
    let design = std::fs::metadata(book.home.path().join("design")).unwrap().permissions().mode() & 0o777;
    assert_eq!(design, 0o700, "{design:o}");
}

/// Writes design `slug` of workspace `ws` into `d`'s design folder, with
/// one page saying `text`.
fn design_folder(d: &Daemon, ws: &str, slug: &str, text: &str) {
    let dir = d.home.path().join("design").join(ws).join("designs").join(slug);
    std::fs::create_dir_all(dir.join("pages")).unwrap();
    std::fs::write(dir.join("design.toml"), format!("name = \"{slug}\"\nsystem = \"acme-web\"\n")).unwrap();
    std::fs::write(dir.join("pages/index.html"), format!("<main data-mid=\"m1\">{text}</main>\n")).unwrap();
}

/// Saves `html` as page index of design `slug` on `d`, as the app does.
async fn save_page(d: &Daemon, ws: &str, slug: &str, html: &str) -> Result<Value, String> {
    let page: Value = d.call("design.page", json!({ "workspace": ws, "slug": slug, "page": "index" })).await;
    try_call(
        d,
        "design.write_page",
        json!({ "workspace": ws, "slug": slug, "page": "index", "html": html, "base_version": page["version"] }),
    )
    .await
}

#[tokio::test]
async fn while_what_a_member_notes_of_its_copies_cannot_be_read_copies_are_refused_and_its_own_designs_save() {
    let (mini, addr) = central(&[]).await;
    let book = mac(BOOK, "Alex's MacBook Pro").await;
    link(&book, &mini, &addr, "Alex's MacBook Pro").await;
    let minis = mini.workspaces().await[0].id.clone();
    let _: Value = mini
        .call(
            "design.system.create",
            json!({ "workspace": minis, "name": "Acme web", "sources": [], "cover": "none", "agent": false }),
        )
        .await;
    within(Duration::from_secs(10), "both Personal on the MacBook", || async { book.names().await.len() == 2 }).await;
    design_folder(&mini, &minis, "checkout", "Pay");
    design_folder(&book, &minis, "billing", "Invoices");
    // Checkout is studio-mini's, copied to the MacBook; Billing the MacBook's.
    within(Duration::from_secs(15), "each design on the other member", || async {
        let (on_book, on_mini) = (designs_listed(&book, &minis).await, designs_listed(&mini, &minis).await);
        on_book.iter().any(|(s, o, _)| s == "checkout" && o.is_string())
            && on_mini.iter().any(|(s, o, _)| s == "billing" && *o == json!(BOOK))
    })
    .await;
    std::fs::write(book.home.path().join("design/.store/copies.json"), "not json").unwrap();
    let refused = save_page(&book, &minis, "checkout", "<main data-mid=\"m1\">Changed</main>\n").await.unwrap_err();
    assert!(refused.contains("not_owner"), "{refused}");
    save_page(&book, &minis, "billing", "<main data-mid=\"m1\">Paid</main>\n").await.unwrap();
}

// SAN-17: a member that hit the SAN-13 P9 race holds a copy's folder that
// nothing it keeps names. At its next start that folder becomes the
// owner's copy again, what it held set aside, and never this Mac's own.
#[tokio::test]
async fn a_copys_folder_nothing_names_is_the_owners_copy_again_at_the_next_start() {
    let (mini, addr) = central(&[]).await;
    let mut book = mac(BOOK, "Alex's MacBook Pro").await;
    link(&book, &mini, &addr, "Alex's MacBook Pro").await;
    let minis = mini.workspaces().await[0].id.clone();
    let _: Value = mini
        .call(
            "design.system.create",
            json!({ "workspace": minis, "name": "Acme web", "sources": [], "cover": "none", "agent": false }),
        )
        .await;
    within(Duration::from_secs(10), "both Personal on the MacBook", || async { book.names().await.len() == 2 }).await;
    design_folder(&mini, &minis, "checkout", "Pay");
    within(Duration::from_secs(15), "Checkout copied to the MacBook", || async {
        designs_listed(&book, &minis).await.iter().any(|(s, o, _)| s == "checkout" && o.is_string())
    })
    .await;
    book.stop();
    std::fs::remove_file(book.home.path().join("design/.store/copies.json")).unwrap();
    let page = book.home.path().join("design").join(&minis).join("designs/checkout/pages/index.html");
    std::fs::write(&page, "<main data-mid=\"m1\">Stale</main>\n").unwrap();
    book.restart().await;
    within(Duration::from_secs(20), "Checkout the owner's again on the MacBook", || async {
        std::fs::read_to_string(&page).is_ok_and(|t| t == "<main data-mid=\"m1\">Pay</main>\n")
    })
    .await;
    let listed = designs_listed(&book, &minis).await;
    assert_eq!(listed.len(), 1, "{listed:?}");
    assert_eq!((listed[0].0.as_str(), listed[0].1.is_string()), ("checkout", true), "{listed:?}");
    // What it held is in the leftovers, and studio-mini never got it.
    let aside: Vec<String> = std::fs::read_dir(book.home.path().join("sync-leftovers"))
        .unwrap()
        .filter_map(|e| std::fs::read_to_string(e.ok()?.path().join("pages/index.html")).ok())
        .collect();
    assert_eq!(aside, ["<main data-mid=\"m1\">Stale</main>\n"]);
    tokio::time::sleep(Duration::from_secs(2)).await;
    assert_eq!(designs_listed(&mini, &minis).await, [("checkout".to_string(), Value::Null, Value::Null)]);
}

// SAN-17 (QA D-1): a copy whose folder took a change, as one could while
// its owner could not be told, holds the owner's design again; the change
// is set aside, never kept as if it were the owner's.
#[tokio::test]
async fn a_copy_changed_here_holds_the_owners_design_again_and_the_change_is_set_aside() {
    let (mini, addr) = central(&[]).await;
    let book = mac(BOOK, "Alex's MacBook Pro").await;
    link(&book, &mini, &addr, "Alex's MacBook Pro").await;
    let minis = mini.workspaces().await[0].id.clone();
    let _: Value = mini
        .call(
            "design.system.create",
            json!({ "workspace": minis, "name": "Acme web", "sources": [], "cover": "none", "agent": false }),
        )
        .await;
    within(Duration::from_secs(10), "both Personal on the MacBook", || async { book.names().await.len() == 2 }).await;
    design_folder(&mini, &minis, "checkout", "Pay");
    within(Duration::from_secs(15), "Checkout copied to the MacBook", || async {
        designs_listed(&book, &minis).await.iter().any(|(s, o, _)| s == "checkout" && o.is_string())
    })
    .await;
    let page = book.home.path().join("design").join(&minis).join("designs/checkout/pages/index.html");
    std::fs::write(&page, "<main data-mid=\"m1\">Changed here</main>\n").unwrap();
    within(Duration::from_secs(15), "the owner's Checkout back on the MacBook", || async {
        std::fs::read_to_string(&page).is_ok_and(|t| t == "<main data-mid=\"m1\">Pay</main>\n")
    })
    .await;
    let aside: Vec<String> = std::fs::read_dir(book.home.path().join("sync-leftovers"))
        .unwrap()
        .filter_map(|e| std::fs::read_to_string(e.ok()?.path().join("pages/index.html")).ok())
        .collect();
    assert_eq!(aside, ["<main data-mid=\"m1\">Changed here</main>\n"]);
    // What is set aside can be another member's design: this user's alone.
    {
        use std::os::unix::fs::PermissionsExt;
        let mode = |p: &std::path::Path| std::fs::metadata(p).unwrap().permissions().mode() & 0o777;
        let folder = std::fs::read_dir(book.home.path().join("sync-leftovers")).unwrap().next().unwrap().unwrap().path();
        let modes = [mode(&folder), mode(&folder.join("pages")), mode(&folder.join("pages/index.html"))];
        assert_eq!(modes, [0o700, 0o700, 0o600]);
    }
    // Nothing more goes aside once it holds the owner's design.
    tokio::time::sleep(Duration::from_secs(3)).await;
    assert_eq!(std::fs::read_dir(book.home.path().join("sync-leftovers")).unwrap().count(), 1);
}

// SAN-13 P9 QA D-2: copies.json emptied or gone while moonletd runs. A
// folder in the place another member's record names is never this Mac's
// own, listed or published: it stays that member's copy.
#[tokio::test]
async fn copies_whose_notes_are_emptied_or_gone_stay_the_owners_and_are_never_published() {
    let (mini, addr) = central(&[]).await;
    let book = mac(BOOK, "Alex's MacBook Pro").await;
    link(&book, &mini, &addr, "Alex's MacBook Pro").await;
    let minis = mini.workspaces().await[0].id.clone();
    let _: Value = mini
        .call(
            "design.system.create",
            json!({ "workspace": minis, "name": "Acme web", "sources": [], "cover": "none", "agent": false }),
        )
        .await;
    within(Duration::from_secs(10), "both Personal on the MacBook", || async { book.names().await.len() == 2 }).await;
    design_folder(&mini, &minis, "checkout", "Pay");
    design_folder(&mini, &minis, "cart", "Basket");
    within(Duration::from_secs(15), "both designs copied to the MacBook", || async {
        designs_listed(&book, &minis).await.iter().filter(|(_, o, _)| o.is_string()).count() == 2
    })
    .await;
    let noted = book.home.path().join("design/.store/copies.json");
    for (how, emptied) in [("emptied", Some("{}")), ("gone", None)] {
        match emptied {
            Some(text) => std::fs::write(&noted, text).unwrap(),
            None => std::fs::remove_file(&noted).unwrap(),
        }
        // A change on the MacBook makes it look at its folders again.
        design_folder(&book, &minis, &format!("own-{how}"), "Mine");
        let start = Instant::now();
        while start.elapsed() < Duration::from_secs(6) {
            for (slug, owner, _) in designs_listed(&book, &minis).await {
                assert!(slug.starts_with("own-") || owner.is_string(), "{how}: {slug} listed as the MacBook's own");
            }
            let refused = save_page(&book, &minis, "checkout", "<main data-mid=\"m1\">Changed</main>\n").await.unwrap_err();
            assert!(refused.contains("not_owner"), "{how}: {refused}");
            tokio::time::sleep(Duration::from_millis(100)).await;
        }
        let on_mini: Vec<String> = designs_listed(&mini, &minis).await.into_iter().map(|(s, _, _)| s).collect();
        assert!(!on_mini.iter().any(|s| s.ends_with("-2")), "{how}: published as the MacBook's: {on_mini:?}");
    }
}

/// Every call that changes a design, with its params for design `slug` of
/// workspace `ws`: those that start an agent last, `remove` at the end.
fn design_changes(ws: &str, slug: &str) -> Vec<(&'static str, Value)> {
    let d = |extra: Value| {
        let mut v = json!({ "workspace": ws, "slug": slug });
        v.as_object_mut().unwrap().extend(extra.as_object().unwrap().clone());
        v
    };
    vec![
        ("design.viewport", d(json!({ "viewport": "390x844" }))),
        ("design.comment.put", d(json!({ "page": "index", "mid": "m1", "tag": "main", "comment": "Bigger" }))),
        ("design.comment.resolve", d(json!({ "n": 1 }))),
        ("design.write_page", d(json!({ "page": "index", "html": "<main data-mid=\"m1\">Changed</main>\n", "base_version": "0" }))),
        ("design.snapshot.restore", d(json!({ "n": 1 }))),
        ("design.check", json!({ "design": { "workspace": ws, "slug": slug }, "fix": true })),
        ("design.share", d(json!({}))),
        ("design.unshare", d(json!({ "into": ws }))),
        ("design.agent.start", d(json!({ "fresh": false }))),
        ("design.adopt", d(json!({}))),
        ("design.system.update", d(json!({}))),
        ("design.remove", d(json!({}))),
    ]
}

/// [`design_changes`] for design system `slug`.
fn system_changes(ws: &str, slug: &str) -> Vec<(&'static str, Value)> {
    let s = |extra: Value| {
        let mut v = json!({ "workspace": ws, "slug": slug });
        v.as_object_mut().unwrap().extend(extra.as_object().unwrap().clone());
        v
    };
    vec![
        ("design.system.progress", s(json!({ "step": "tokens", "summary": "Colors" }))),
        ("design.system.synced", s(json!({}))),
        ("design.check", s(json!({}))),
        ("design.settle", s(json!({ "card": "button", "choice": "mine" }))),
        ("design.system.sync", s(json!({}))),
        ("design.system.remove", s(json!({}))),
    ]
}

// SAN-17 G3: every call that changes a design system or a design is
// refused on a copy, and none of them is refused as a copy on this Mac's
// own (those that would start an agent are left out there).
#[tokio::test]
async fn every_call_that_changes_a_design_is_refused_on_a_copy_and_not_on_this_macs_own() {
    let (mini, addr) = central(&[]).await;
    let book = mac(BOOK, "Alex's MacBook Pro").await;
    link(&book, &mini, &addr, "Alex's MacBook Pro").await;
    let minis = mini.workspaces().await[0].id.clone();
    within(Duration::from_secs(10), "both Personal on the MacBook", || async { book.names().await.len() == 2 }).await;
    for (d, name) in [(&mini, "Acme web"), (&book, "Billing web")] {
        let _: Value = d
            .call(
                "design.system.create",
                json!({ "workspace": minis, "name": name, "sources": [], "cover": "none", "agent": false }),
            )
            .await;
    }
    design_folder(&mini, &minis, "checkout", "Pay");
    design_folder(&book, &minis, "billing", "Invoices");
    within(Duration::from_secs(15), "each member's items on the other", || async {
        let (on_book, on_mini) = (designs_listed(&book, &minis).await, designs_listed(&mini, &minis).await);
        on_book.iter().any(|(s, o, _)| s == "checkout" && o.is_string())
            && on_mini.iter().any(|(s, o, _)| s == "billing" && *o == json!(BOOK))
            && owner_of(&mini, &minis, "billing-web").await == json!({ "worker": BOOK, "name": "Alex's MacBook Pro" })
            && owner_of(&book, &minis, "acme-web").await.is_object()
    })
    .await;
    let copies = design_changes(&minis, "checkout").into_iter().chain(system_changes(&minis, "acme-web"));
    for (method, params) in copies {
        let refused = try_call(&book, method, params).await.unwrap_err();
        assert!(refused.contains("not_owner"), "{method} on a copy: {refused}");
    }
    let starts_an_agent = ["design.agent.start", "design.adopt", "design.settle", "design.system.sync", "design.share", "design.unshare"];
    let own = design_changes(&minis, "billing").into_iter().chain(system_changes(&minis, "billing-web"));
    for (method, params) in own.filter(|(m, _)| !starts_an_agent.contains(m)) {
        if let Err(e) = try_call(&book, method, params).await {
            assert!(!e.contains("not_owner"), "{method} on the MacBook's own: {e}");
        }
    }
}

/// The design calls that work on a copy, as the daemon's `ON_COPIES`:
/// they read it, or make a new item of this member's own.
const ON_COPIES: &[&str] = &[
    "design.systems",
    "design.system.create",
    "design.list",
    "design.cards",
    "design.file",
    "design.standalone",
    "design.comments",
    "design.history",
    "design.page",
    "design.kit",
    "design.detect",
    "design.open",
    "design.create",
    "design.copy",
    "design.move",
    "design.snap",
    "design.render.ready",
    "design.render.done",
];

/// The central host's object store for copies, not a design's folder:
/// members' daemons only.
const OBJECT_STORE: &[&str] = &["design.offer", "design.fetch"];

// SAN-17 G3: every design call in the method table is one a copy refuses
// (tested above), one that works on a copy, or the object store, so a new
// one cannot be missed.
#[test]
fn every_design_call_is_refused_on_a_copy_or_left_to_copies_on_purpose() {
    let table = include_str!("../../moonlet-proto/src/methods.rs");
    let methods: Vec<&str> = table
        .lines()
        .filter(|l| l.starts_with("pub const DESIGN_"))
        .filter_map(|l| l.split('"').nth(1))
        .collect();
    assert!(methods.contains(&"design.write_page"), "{methods:?}");
    let tested: Vec<&str> =
        design_changes("w", "s").into_iter().chain(system_changes("w", "s")).map(|(m, _)| m).collect();
    let missed: Vec<&str> = methods
        .into_iter()
        .filter(|m| !tested.contains(m) && !ON_COPIES.contains(m) && !OBJECT_STORE.contains(m))
        .collect();
    assert_eq!(missed, Vec::<&str>::new());
}

/// `method` on `d`, with its error's code when it fails.
async fn try_call(d: &Daemon, method: &str, params: Value) -> Result<Value, String> {
    d.app()
        .await
        .request::<Value, Value>(method, params)
        .await
        .map_err(|e| e.to_string())
}

/// The owner `d` names for design system `slug` of `ws`: null when it is
/// `d`'s own.
async fn owner_of(d: &Daemon, ws: &str, slug: &str) -> Value {
    let list: Vec<Value> = d.call("design.systems", json!({ "workspace": ws })).await;
    list.into_iter().find(|s| s["slug"] == slug).map(|s| s["owner"].clone()).unwrap_or(Value::Null)
}

#[tokio::test]
async fn a_copy_is_read_only_until_moved_here_and_the_old_owner_keeps_a_copy() {
    let (mini, addr) = central(&[]).await;
    let book = mac(BOOK, "Alex's MacBook Pro").await;
    link(&book, &mini, &addr, "Alex's MacBook Pro").await;
    let books = book.workspaces().await[0].id.clone();
    let _: Value = book
        .call(
            "design.system.create",
            json!({ "workspace": books, "name": "Acme web", "sources": [], "cover": "none", "agent": false }),
        )
        .await;
    within(Duration::from_secs(10), "Acme web on studio-mini", || async {
        systems(&mini, &books).await == ["acme-web"]
    })
    .await;
    let check = json!({ "workspace": books, "slug": "acme-web" });
    assert_eq!(owner_of(&book, &books, "acme-web").await, Value::Null);
    assert_eq!(owner_of(&mini, &books, "acme-web").await["name"], "Alex's MacBook Pro");
    let refused = try_call(&mini, "design.check", check.clone()).await.unwrap_err();
    assert!(refused.contains("not_owner"), "{refused}");
    try_call(&book, "design.check", check.clone()).await.unwrap();

    let _: Value = mini
        .call("design.move", json!({ "workspace": books, "kind": "system", "slug": "acme-web" }))
        .await;
    assert_eq!(owner_of(&mini, &books, "acme-web").await, Value::Null);
    try_call(&mini, "design.check", check.clone()).await.unwrap();
    within(Duration::from_secs(5), "the MacBook's folder a copy", || async {
        owner_of(&book, &books, "acme-web").await != Value::Null
    })
    .await;
    let refused = try_call(&book, "design.check", check).await.unwrap_err();
    assert!(refused.contains("not_owner"), "{refused}");
    // An edit on the new owner reaches the old one's copy.
    let folder = mini.home.path().join("design").join("library").join("systems/acme-web");
    std::fs::write(folder.join("styles.css"), "@import \"tokens/brand.css\";\n").unwrap();
    // Two settling waits of 0.8 s and two rounds, as for every edit.
    within(Duration::from_secs(15), "the edit on the MacBook", || async {
        design_file(&book, "acme-web", "styles.css").as_deref() == Some("@import \"tokens/brand.css\";\n")
    })
    .await;
}

#[tokio::test]
async fn a_change_the_old_owner_made_offline_is_never_lost_when_its_item_moved() {
    offline_change_kept(&[]).await;
}

/// The same, with the MacBook's link slow to register, as on a loaded
/// machine: its design copies wait for the link's first account exchange,
/// which says the item moved, and start once it is done.
#[tokio::test]
async fn a_change_the_old_owner_made_offline_is_kept_when_its_link_registers_slowly() {
    offline_change_kept(&[("MOONLET_TEST_REGISTER_DELAY_MS", "2000")]).await;
}

async fn offline_change_kept(book_env: &[(&str, &str)]) {
    let (mini, addr) = central(&[]).await;
    let mut book = mac_with(BOOK, "Alex's MacBook Pro", book_env).await;
    link(&book, &mini, &addr, "Alex's MacBook Pro").await;
    let books = book.workspaces().await[0].id.clone();
    let _: Value = book
        .call(
            "design.system.create",
            json!({ "workspace": books, "name": "Acme web", "sources": [], "cover": "none", "agent": false }),
        )
        .await;
    // A slow link registers twice, 2 s late each time: with the paired
    // token, then with the worker link it is traded for.
    within(Duration::from_secs(30), "Acme web on studio-mini", || async {
        systems(&mini, &books).await == ["acme-web"]
    })
    .await;
    // The MacBook sleeps with an edit not yet sent; studio-mini takes the
    // system over meanwhile.
    book.stop();
    let folder = book.home.path().join("design").join("library").join("systems/acme-web");
    std::fs::write(folder.join("NOTES.md"), "Made on the plane.\n").unwrap();
    let _: Value = mini
        .call("design.move", json!({ "workspace": books, "kind": "system", "slug": "acme-web", "force": true }))
        .await;
    book.restart().await;
    // The edit either reached studio-mini, which had not changed the
    // system since, or waits in the MacBook's leftovers.
    within(Duration::from_secs(10), "the edit kept", || async {
        let on_mini = design_file(&mini, "acme-web", "NOTES.md").as_deref() == Some("Made on the plane.\n");
        let left = std::fs::read_dir(book.home.path().join("sync-leftovers"))
            .map(|d| {
                d.flatten().any(|e| {
                    // A system's workspace is the library (X95).
                    e.file_name().to_string_lossy().starts_with("design-library-acme-web-")
                        && std::fs::read_to_string(e.path().join("NOTES.md")).ok().as_deref() == Some("Made on the plane.\n")
                })
            })
            .unwrap_or(false);
        on_mini || left
    })
    .await;
    within(Duration::from_secs(10), "the MacBook's folder a copy", || async {
        owner_of(&book, &books, "acme-web").await != Value::Null
    })
    .await;
}

#[tokio::test]
async fn a_copies_file_that_cannot_be_read_turns_no_copy_into_a_new_item() {
    let (mini, addr) = central(&[]).await;
    let book = mac(BOOK, "Alex's MacBook Pro").await;
    link(&book, &mini, &addr, "Alex's MacBook Pro").await;
    for d in [&mini, &book] {
        within(Duration::from_secs(10), "both Personal on both", || async { d.names().await.len() == 2 }).await;
    }
    let minis = mini.workspaces().await[0].id.clone();
    let _: Value = mini
        .call(
            "design.system.create",
            json!({ "workspace": minis, "name": "Acme web", "sources": [], "cover": "none", "agent": false }),
        )
        .await;
    within(Duration::from_secs(10), "Acme web on the MacBook", || async {
        systems(&book, &minis).await == ["acme-web"]
    })
    .await;
    std::fs::write(book.home.path().join("design/.store/copies.json"), "{ not json").unwrap();
    // A change to the copy's folder asks for a round.
    std::fs::write(
        book.home.path().join("design").join("library").join("systems/acme-web/NOTES.md"),
        "by hand\n",
    )
    .unwrap();
    tokio::time::sleep(Duration::from_secs(3)).await;
    assert_eq!(systems(&book, &minis).await, ["acme-web"]);
    assert_eq!(systems(&mini, &minis).await, ["acme-web"]);
}

#[tokio::test]
async fn a_central_host_that_lost_its_design_store_gets_every_tree_again_when_the_owner_links() {
    let (mut mini, addr) = central(&[]).await;
    let book = mac(BOOK, "Alex's MacBook Pro").await;
    link(&book, &mini, &addr, "Alex's MacBook Pro").await;
    for d in [&mini, &book] {
        within(Duration::from_secs(10), "both Personal on both", || async { d.names().await.len() == 2 }).await;
    }
    let books = book.workspaces().await[0].id.clone();
    let _: Value = book
        .call(
            "design.system.create",
            json!({ "workspace": books, "name": "Acme web", "sources": [], "cover": "none", "agent": false }),
        )
        .await;
    within(Duration::from_secs(10), "Acme web on studio-mini", || async {
        systems(&mini, &books).await == ["acme-web"]
    })
    .await;
    // studio-mini loses its design folder, store and copy alike, while it
    // is stopped: a running one keeps writing its store.
    mini.stop();
    std::fs::remove_dir_all(mini.home.path().join("design")).unwrap();
    mini.restart().await;
    listening_again(&mini, &addr).await;
    within(Duration::from_secs(20), "Acme web on studio-mini again", || async {
        systems(&mini, &books).await == ["acme-web"]
    })
    .await;
}

const DAY_MS: i64 = 24 * 60 * 60 * 1000;

/// How far ahead of `d`'s clock `d` says host `name`'s clock is, in days,
/// from `account.get`'s `clocks`.
async fn clock_days(d: &Daemon, name: &str) -> Option<i64> {
    let info = account(d).await;
    let entry = info["clocks"].as_array()?.iter().find(|c| c["name"] == name)?.clone();
    Some((entry["ahead_ms"].as_i64()? as f64 / DAY_MS as f64).round() as i64)
}

async fn section_names(d: &Daemon) -> Vec<String> {
    d.call::<Vec<Section>>("section.list", json!({}))
        .await
        .into_iter()
        .map(|s| s.name)
        .collect()
}

#[tokio::test]
async fn a_member_whose_clock_was_a_year_ahead_has_its_changes_taken_once_it_is_right() {
    let (mini, addr) = central(&[]).await;
    let mut book = mac(BOOK, "Alex's MacBook Pro").await;
    let books = book.workspaces().await[0].clone();
    link(&book, &mini, &addr, "Alex's MacBook Pro").await;
    for d in [&mini, &book] {
        within(Duration::from_secs(10), "both Personal on both", || async {
            d.names().await == ["Personal", "Personal"]
        })
        .await;
    }
    // Its clock a year ahead for a while, the MacBook renames its
    // workspace: studio-mini refuses the change, and both say whose clock
    // looks wrong.
    book.stop();
    book.env.push(("MOONLET_TEST_ACCOUNT_CLOCK_MS".into(), (365 * DAY_MS).to_string()));
    book.restart().await;
    rename(&book, &books.id, "Future").await;
    within(Duration::from_secs(10), "each says the other's clock is a year off", || async {
        clock_days(&book, "studio-mini").await == Some(-365)
            && clock_days(&mini, "Alex's MacBook Pro").await == Some(365)
    })
    .await;
    assert_eq!(mini.names().await, ["Personal", "Personal"]);

    // Its clock is right again, and it adds a section.
    book.stop();
    book.env.retain(|(k, _)| k != "MOONLET_TEST_ACCOUNT_CLOCK_MS");
    book.restart().await;
    let _: Section = book
        .call("section.create", json!({ "workspace_id": books.id, "name": "Later" }))
        .await;
    within(Duration::from_secs(20), "both changes on studio-mini", || async {
        mini.names().await == ["Future", "Personal"] && section_names(&mini).await.contains(&"Later".to_string())
    })
    .await;
    for d in [&mini, &book] {
        within(Duration::from_secs(10), "no clock said to be wrong", || async {
            account(d).await.get("clocks").is_none()
        })
        .await;
    }
    // The field it wrote a year ahead changes again, from studio-mini.
    rename(&mini, &books.id, "Studio").await;
    within(Duration::from_secs(10), "studio-mini's rename on the MacBook", || async {
        book.names().await == ["Personal", "Studio"]
    })
    .await;
}

#[tokio::test]
async fn a_member_whose_clock_is_a_week_behind_says_so_and_catches_up_once_it_is_right() {
    let (mini, addr) = central(&[]).await;
    let behind = (-8 * DAY_MS).to_string();
    let mut book = mac_with(BOOK, "Alex's MacBook Pro", &[("MOONLET_TEST_ACCOUNT_CLOCK_MS", &behind)]).await;
    let minis = mini.workspaces().await[0].id.clone();
    link(&book, &mini, &addr, "Alex's MacBook Pro").await;
    // studio-mini's "Personal" was made eight days after the MacBook's
    // clock: the MacBook refuses it, and both say whose clock is off.
    within(Duration::from_secs(10), "the MacBook's Personal on studio-mini", || async {
        mini.names().await == ["Personal", "Personal"]
    })
    .await;
    within(Duration::from_secs(10), "each says the other's clock is eight days off", || async {
        clock_days(&book, "studio-mini").await == Some(8) && clock_days(&mini, "Alex's MacBook Pro").await == Some(-8)
    })
    .await;
    assert_eq!(book.names().await, ["Personal"]);

    // Its clock is right again: it takes what it refused, and what comes.
    book.stop();
    book.env.retain(|(k, _)| k != "MOONLET_TEST_ACCOUNT_CLOCK_MS");
    book.restart().await;
    within(Duration::from_secs(20), "both Personal on the MacBook", || async {
        book.names().await == ["Personal", "Personal"]
    })
    .await;
    rename(&mini, &minis, "Studio").await;
    within(Duration::from_secs(5), "studio-mini's rename on the MacBook", || async {
        book.names().await == ["Personal", "Studio"]
    })
    .await;
    assert!(account(&book).await.get("clocks").is_none());
}

#[tokio::test]
async fn a_central_host_whose_clock_was_a_year_ahead_has_its_changes_taken_once_it_is_right() {
    let (mut mini, addr) = central(&[]).await;
    let minis = mini.workspaces().await[0].id.clone();
    let book = mac_with(BOOK, "Alex's MacBook Pro", &[("MOONLET_ACCOUNT_RESYNC_MS", "500")]).await;
    link(&book, &mini, &addr, "Alex's MacBook Pro").await;
    within(Duration::from_secs(10), "both Personal on the MacBook", || async {
        book.names().await == ["Personal", "Personal"]
    })
    .await;
    // studio-mini's clock a year ahead for a while: the MacBook refuses its
    // rename.
    mini.stop();
    mini.env.push(("MOONLET_TEST_ACCOUNT_CLOCK_MS".into(), (365 * DAY_MS).to_string()));
    mini.restart().await;
    listening_again(&mini, &addr).await;
    rename(&mini, &minis, "Future").await;
    within(Duration::from_secs(20), "the MacBook says studio-mini's clock is a year ahead", || async {
        clock_days(&book, "studio-mini").await == Some(365)
    })
    .await;
    assert_eq!(book.names().await, ["Personal", "Personal"]);

    // Its clock is right again: the MacBook gets the rename, and a later
    // one to the same field.
    mini.stop();
    mini.env.retain(|(k, _)| k != "MOONLET_TEST_ACCOUNT_CLOCK_MS");
    mini.restart().await;
    listening_again(&mini, &addr).await;
    within(Duration::from_secs(20), "the rename on the MacBook", || async {
        book.names().await == ["Future", "Personal"]
    })
    .await;
    rename(&mini, &minis, "Studio").await;
    within(Duration::from_secs(10), "the next rename on the MacBook", || async {
        book.names().await == ["Personal", "Studio"]
    })
    .await;
    assert_eq!(mini.names().await, ["Personal", "Studio"]);
}

/// The central host's worker id, for tests that write its log first.
const MINI: &str = "5a7e0c3d-9b21-4f86-a4d7-3e1b6c8f0a92";

/// The central host's own log, `<MINI>.a1b2c3`, written into `home` before
/// it starts: `n` changes to records of a kind no member reads, about 170
/// bytes each as JSON, then workspace "Studio" made, as its last change.
/// Built here, never kept in the repository.
fn write_central_log(home: &std::path::Path, n: u64) {
    std::fs::write(
        home.join("link.json"),
        json!({ "central": null, "worker": { "id": MINI, "name": "studio-mini", "enabled": false } }).to_string(),
    )
    .unwrap();
    let log = format!("{MINI}.a1b2c3");
    let at = now_ms() - 3_600_000;
    let set = |seq: u64, kind: &str, id: &str, field: &str, value: Value| {
        json!({ "stamp": { "ms": at + seq, "n": 0, "member": log }, "seq": seq, "kind": kind, "id": id, "op": { "set": { "field": field, "value": value } } })
    };
    let mut changes: Vec<Value> = (1..=n)
        .map(|i| set(i, "x68_filler", &format!("{:012x}", i / 13), "branch", json!(format!("moonlet/fix-checkout-total-rounding-{i}"))))
        .collect();
    changes.push(set(n + 1, "workspace", "w-studio", "created_at", json!(at)));
    changes.push(set(n + 2, "workspace", "w-studio", "name", json!("Studio")));
    std::fs::write(home.join("account.json"), json!({ "member": log, "changes": changes }).to_string()).unwrap();
}

/// More changes than one frame holds, 16 MiB, at about 170 bytes each.
const PAST_ONE_FRAME: u64 = 110_000;

/// More than two frames hold: a member from before pages, which gets a
/// second part when it sends its own changes, still lacks the third.
const PAST_TWO_FRAMES: u64 = 220_000;

#[tokio::test]
async fn a_member_catching_up_on_a_log_larger_than_one_frame_gets_all_of_it() {
    // Pings wait behind each part, which a debug build under load takes tens
    // of seconds to write: three missed would drop the MacBook mid-way.
    let (mini, addr) = central_prepared(|home| write_central_log(home, PAST_TWO_FRAMES), &[("MOONLET_WORKER_PING_MS", "30000")]).await;
    assert_eq!(mini.names().await, ["Studio"]);
    // Its catch-up each minute waits an hour here: unless the parts follow
    // at once, in the sync the link starts, "Studio", the last change, does
    // not come within the limit.
    let book = mac_with(BOOK, "Alex's MacBook Pro", &[("MOONLET_ACCOUNT_RESYNC_MS", "3600000")]).await;
    link(&book, &mini, &addr, "Alex's MacBook Pro").await;
    // Only against a hang: a debug build under load takes minutes.
    within(Duration::from_secs(300), "Studio on the MacBook", || async {
        book.names().await.contains(&"Studio".to_string())
    })
    .await;
    // And the MacBook's own changes reach the central host after it.
    let w = book.workspaces().await.into_iter().find(|w| w.name == "Personal").unwrap();
    rename(&book, &w.id, "Laptop").await;
    within(Duration::from_secs(10), "the rename on studio-mini", || async {
        mini.names().await.contains(&"Laptop".to_string())
    })
    .await;
}

/// The changes, `more` and `version` of an `account.sync` reply.
fn synced(reply: Message) -> (Vec<Value>, Option<Value>, Value) {
    let Message::Response { result: Some(r), error: None, .. } = reply else { panic!("account.sync failed: {reply:?}") };
    (r["changes"].as_array().unwrap().clone(), r.get("more").cloned(), r["version"].clone())
}

#[tokio::test]
async fn an_older_member_gets_a_log_larger_than_one_frame_a_part_per_exchange() {
    let (mini, addr) = central_prepared(|home| write_central_log(home, PAST_ONE_FRAME), &[("MOONLET_WORKER_PING_MS", "5000")]).await;
    // A member from before pages sends its version alone, and reads
    // neither `more` nor anything past the changes and the version.
    let mut s = member(&mini, &addr, BOOK, "Alex's MacBook Pro").await;
    let (first, more, version) = synced(ask(&mut s, 2, "account.sync", json!({ "version": {}, "changes": [] })).await);
    assert_eq!(more, Some(json!(true)));
    let log = format!("{MINI}.a1b2c3");
    let total = version[&log].as_u64().unwrap();
    assert!(total > PAST_ONE_FRAME);
    // It takes the part, so its next exchange asks from past it.
    let seen = first.last().unwrap()["seq"].as_u64().unwrap();
    assert!(seen < total);
    let (rest, more, _) = synced(ask(&mut s, 3, "account.sync", json!({ "version": { &log: seen }, "changes": [] })).await);
    assert_eq!(more, None);
    assert_eq!(rest.first().unwrap()["seq"], json!(seen + 1));
    assert!(rest.iter().any(|c| c["op"]["set"]["value"] == json!("Studio")));
    // Every change once, the central host's log being the only one.
    assert_eq!(version.as_object().unwrap().len(), 1);
    assert_eq!(first.len() + rest.len(), total as usize);
}

#[tokio::test]
async fn an_older_member_syncs_a_small_log_in_one_reply_as_before() {
    let (mini, addr) = central(&[]).await;
    let mut s = member(&mini, &addr, BOOK, "Alex's MacBook Pro").await;
    let reply = ask(&mut s, 2, "account.sync", json!({ "version": {}, "changes": [] })).await;
    let Message::Response { result: Some(r), .. } = &reply else { panic!("{reply:?}") };
    // No field a member from before does not know of, other than the clock.
    assert_eq!(r.get("more"), None);
    let (changes, _, version) = synced(reply);
    assert_eq!(changes.len() as u64, version.as_object().unwrap().values().map(|v| v.as_u64().unwrap()).sum::<u64>());
}

/// A central host from before pages, played by hand on 127.0.0.1: it
/// answers `account.sync` with `answer`, given the request's params, in one
/// frame and in the shape it had then, registers every worker, answers
/// `daemon.info`, and knows no other method. It keeps every `account.sync`
/// it gets.
struct OlderCentral {
    addr: String,
    syncs: std::sync::Arc<std::sync::Mutex<Vec<Value>>>,
    links: std::sync::Arc<std::sync::Mutex<Vec<tokio::task::JoinHandle<()>>>>,
}

type Answer = std::sync::Arc<dyn Fn(&Value) -> Result<Value, moonlet_proto::RpcError> + Send + Sync>;

impl OlderCentral {
    async fn start(answer: Answer) -> OlderCentral {
        use moonlet_proto::{read_frame, write_frame};
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap().to_string();
        let syncs = std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));
        let links = std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));
        let (kept, held) = (syncs.clone(), links.clone());
        tokio::spawn(async move {
            while let Ok((mut s, _)) = listener.accept().await {
                let (kept, answer) = (kept.clone(), answer.clone());
                held.lock().unwrap().push(tokio::spawn(async move {
                    let Ok(Some(Frame::Json(Message::Auth { .. }))) = read_frame(&mut s).await else { return };
                    let authed = Message::Authed { device_id: "book".into(), token: None, protocol: None, daemon_version: None, host: None, os: None };
                    write_frame(&mut s, &Frame::Json(authed)).await.unwrap();
                    let Ok(Some(Frame::Json(Message::Hello { .. }))) = read_frame(&mut s).await else { return };
                    let welcome = Message::Welcome { protocol: moonlet_proto::PROTOCOL_VERSION, daemon_version: "0.1.40".into(), host: "studio-mini".into(), pid: 1 };
                    write_frame(&mut s, &Frame::Json(welcome)).await.unwrap();
                    while let Ok(Some(f)) = read_frame(&mut s).await {
                        let Frame::Json(Message::Request { id, method, params }) = f else { continue };
                        let reply = match method.as_str() {
                            "worker.register" => Message::ok(id, true),
                            "daemon.info" => Message::ok(id, json!({})),
                            "account.sync" => {
                                kept.lock().unwrap().push(params.clone());
                                match answer(&params) {
                                    Ok(v) => Message::ok(id, v),
                                    Err(e) => Message::err(id, e),
                                }
                            }
                            _ => Message::err(id, moonlet_proto::RpcError::new("unknown_method", method)),
                        };
                        if write_frame(&mut s, &Frame::Json(reply)).await.is_err() {
                            return;
                        }
                    }
                }));
            }
        });
        OlderCentral { addr, syncs, links }
    }

    fn syncs(&self) -> Vec<Value> {
        self.syncs.lock().unwrap().clone()
    }

    /// Ends every link, as a restart does.
    fn drop_links(&self) {
        for link in self.links.lock().unwrap().drain(..) {
            link.abort();
        }
    }
}

/// A Mac whose central host is `central`, by its `link.json`.
async fn mac_linked_to(central: &OlderCentral, env: &[(&str, &str)]) -> Daemon {
    let home = tempfile::tempdir().unwrap();
    std::fs::write(
        home.path().join("link.json"),
        json!({
            "central": { "name": "studio-mini", "addrs": [central.addr], "token": "t" },
            "worker": { "id": BOOK, "name": "Alex's MacBook Pro", "enabled": false }
        })
        .to_string(),
    )
    .unwrap();
    let mut all = vec![("MOONLET_MOBILE_ADDRS", "127.0.0.2")];
    all.extend_from_slice(env);
    Daemon::start(home, &all).await
}

#[tokio::test]
async fn a_newer_member_syncs_a_small_log_with_a_central_host_from_before_pages() {
    let log = format!("{MINI}.a1b2c3");
    let at = now_ms() - 60_000;
    let own = vec![
        json!({ "stamp": { "ms": at, "n": 0, "member": log }, "seq": 1, "kind": "workspace", "id": "w-studio", "op": { "set": { "field": "created_at", "value": at } } }),
        json!({ "stamp": { "ms": at + 1, "n": 0, "member": log }, "seq": 2, "kind": "workspace", "id": "w-studio", "op": { "set": { "field": "name", "value": "Studio" } } }),
    ];
    let held = std::sync::Arc::new(std::sync::Mutex::new(own));
    let kept = held.clone();
    // As a central host from before pages answered: whatever the member
    // lacks, at once, with no `more`.
    let central = OlderCentral::start(std::sync::Arc::new(move |p: &Value| {
        let mut held = kept.lock().unwrap();
        held.extend(p["changes"].as_array().unwrap().iter().cloned());
        let seen = |c: &Value| p["version"][c["stamp"]["member"].as_str().unwrap()].as_u64().unwrap_or(0);
        let lacks: Vec<Value> = held.iter().filter(|c| c["seq"].as_u64().unwrap() > seen(c)).cloned().collect();
        let mut version = serde_json::Map::new();
        for c in held.iter() {
            let n = version.entry(c["stamp"]["member"].as_str().unwrap()).or_insert(json!(0));
            *n = json!(n.as_u64().unwrap().max(c["seq"].as_u64().unwrap()));
        }
        Ok(json!({ "changes": lacks, "version": version, "account": MINI }))
    }))
    .await;
    let book = mac_linked_to(&central, &[]).await;
    within(Duration::from_secs(20), "Studio on the MacBook", || async { book.names().await == ["Personal", "Studio"] }).await;
    // And the MacBook's own workspace reached the central host.
    within(Duration::from_secs(10), "the MacBook's changes on studio-mini", || async {
        held.lock().unwrap().iter().any(|c| c["op"]["set"]["value"] == json!("Personal"))
    })
    .await;
}

#[tokio::test]
async fn a_log_too_large_for_a_central_host_from_before_pages_is_said_and_asked_again_only_on_the_next_link() {
    // A central host from before pages, with a log past one frame, answers
    // every `account.sync` so, until it answers that it has no account.
    let lost = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
    let gone = lost.clone();
    let central = OlderCentral::start(std::sync::Arc::new(move |_: &Value| {
        Err(if gone.load(std::sync::atomic::Ordering::SeqCst) {
            moonlet_proto::RpcError::new("no_account", "this host shares no account")
        } else {
            moonlet_proto::RpcError::new("too_large", "frame of 17301504 bytes exceeds the maximum")
        })
    }))
    .await;
    let book = mac_linked_to(&central, &[("MOONLET_ACCOUNT_RESYNC_MS", "100"), ("MOONLET_TEST_POWER", "1")]).await;
    within(Duration::from_secs(20), "the MacBook asks", || async { !central.syncs().is_empty() }).await;
    within(Duration::from_secs(5), "the MacBook says the account is not syncing", || async {
        account(&book).await["not_syncing"] == json!("too_large")
    })
    .await;
    // Not again every minute (here every 100 ms): it cannot succeed.
    tokio::time::sleep(Duration::from_millis(1_500)).await;
    assert_eq!(central.syncs().len(), 1);
    // On the next link it asks again, in case the central host was updated.
    central.drop_links();
    within(Duration::from_secs(20), "the MacBook asks again on its next link", || async { central.syncs().len() == 2 }).await;
    // A wake asks once, not again and again while it waits for an answer.
    let _: Value = book.call("power.simulate", json!({ "event": "sleep" })).await;
    let _: Value = book.call("power.simulate", json!({ "event": "wake" })).await;
    assert_eq!(central.syncs().len(), 3);
    assert_eq!(account(&book).await["not_syncing"], json!("too_large"));
    // A central host that has no account to share any more says nothing of
    // its size: the line goes.
    lost.store(true, std::sync::atomic::Ordering::SeqCst);
    central.drop_links();
    within(Duration::from_secs(20), "the line gone", || async { account(&book).await.get("not_syncing").is_none() }).await;
}

/// A synced folder's bundle of one page, stamped by `member`.
fn wiki_bundle(member: &str, text: &[u8]) -> Vec<u8> {
    use moonlet_core::synced_folder::{Blob, Version, check};
    use sha2::{Digest, Sha256};
    let blob = Blob(Sha256::digest(text).into());
    let stamp = moonlet_proto::types::Stamp { ms: now_ms(), n: 0, member: member.into() };
    let mut files = std::collections::BTreeMap::new();
    files.insert("team/naming.md".to_string(), Version { stamp, blob: Some(blob), base: None, of: None });
    let checked = check(files, |_| true).unwrap();
    moonlet_core::synced_transfer::encode_bundle(&checked, &std::collections::BTreeMap::from([(blob, text.to_vec())]))
}

/// Sends `pack` as transfer `transfer` over `s`, as a member's daemon does.
async fn send_pack(s: &mut tokio::net::TcpStream, transfer: u32, pack: &[u8]) {
    for f in moonlet_proto::pack_frames(transfer, pack) {
        moonlet_proto::write_frame(s, &f).await.unwrap();
    }
}

/// [`ask`], with the pack its reply names in `pack`.
async fn ask_pack(s: &mut tokio::net::TcpStream, id: u64, method: &str, params: Value) -> (Message, Vec<u8>) {
    use moonlet_proto::{read_frame, write_frame};
    write_frame(s, &Frame::Json(Message::Request { id, method: method.into(), params })).await.unwrap();
    let mut packs: std::collections::HashMap<u32, Vec<u8>> = Default::default();
    loop {
        match tokio::time::timeout(Duration::from_secs(20), read_frame(s)).await.expect("no reply") {
            Ok(Some(Frame::Pack { transfer, data })) => packs.entry(transfer).or_default().extend(data),
            Ok(Some(Frame::Json(m @ Message::Response { id: rid, .. }))) if rid == id => {
                let pack = match &m {
                    Message::Response { result: Some(r), .. } => r["pack"].as_u64().and_then(|t| packs.remove(&(t as u32))).unwrap_or_default(),
                    _ => Vec::new(),
                };
                return (m, pack);
            }
            Ok(Some(Frame::Json(Message::Request { id: ping, method, .. }))) if method == "worker.ping" => {
                write_frame(s, &Frame::Json(Message::ok(ping, json!({})))).await.unwrap();
            }
            Ok(Some(_)) => {}
            other => panic!("the connection ended: {other:?}"),
        }
    }
}

/// X127: a workspace's team folder goes by its own switch, team sync, and
/// its wiki by its team files: each turns on its own kind only. With a
/// workspace's team files on and its team sync off, an offer of its team
/// folder is refused before any byte of it; another workspace with team
/// sync on and team files off has its team folder's offer waited for and
/// its wiki's refused.
#[tokio::test]
async fn a_team_folder_offer_is_refused_while_team_sync_is_off_though_the_wiki_is_on() {
    let (mut mini, addr) = central(&[TEAM_SYNC]).await;
    let ws = mini.workspaces().await[0].id.clone();
    let lab: Value = mini.call("workspace.create", json!({ "name": "Lab", "color": "blue" })).await;
    let lab = lab["id"].as_str().unwrap().to_string();
    write_into_own_log(&mut mini, "team_files", &ws, "enabled", json!(true)).await;
    write_into_own_log(&mut mini, "team_sync", &lab, "enabled", json!(true)).await;
    listening_again(&mini, &addr).await;
    let offer = |kind: &str, ws: &str, transfer: u32| json!({ "kind": kind, "workspace": ws, "size": 100, "transfer": transfer });
    let mut book = member(&mini, &addr, BOOK, "Alex's MacBook Pro").await;
    ask(&mut book, 2, "account.sync", json!({ "version": {}, "changes": [renamed(&format!("{BOOK}.k3x9q2"), 1, &ws, "Home")] })).await;
    assert_eq!(refused(&ask(&mut book, 3, "folder.offer", offer("team", &ws, 1)).await), Some("forbidden"));
    assert_eq!(refused(&ask(&mut book, 4, "folder.offer", offer("wiki", &ws, 2)).await), None, "its wiki's offer is waited for");
    assert_eq!(refused(&ask(&mut book, 5, "folder.offer", offer("team", &lab, 3)).await), None, "the Lab's team folder's offer is waited for");
    assert_eq!(refused(&ask(&mut book, 6, "folder.offer", offer("wiki", &lab, 4)).await), Some("forbidden"));
}

/// X142 6c: a member's synced folder reaches its central host only over
/// its worker link, for a workspace whose team files are on, declared
/// whole before any byte of it arrives and held to that size. The page is
/// taken as the linked worker's, never as another member's it names.
#[tokio::test]
async fn a_folder_offer_is_held_to_its_gate_its_switch_and_its_size_before_any_byte() {
    // Not SLOW_PINGS: a refused link's connection closes at its next ping.
    let (mut mini, addr) = central(&[("MOONLET_WORKER_PING_MS", "2000")]).await;
    let ws = mini.workspaces().await[0].id.clone();
    write_into_own_log(&mut mini, "team_files", &ws, "enabled", json!(true)).await;
    listening_again(&mini, &addr).await;
    let wiki = |transfer: u32, size: usize| json!({ "kind": "wiki", "workspace": ws, "size": size, "transfer": transfer });
    let book_log = format!("{BOOK}.k3x9q2");
    let air_log = format!("{AIR}.p7m2c4");
    let pack = wiki_bundle(&book_log, b"# Naming\n");

    // A Mac that paired but never linked as a worker.
    let token = pair(&mini, &addr, "Unlinked Mac", DeviceKind::Desktop).await;
    let mut unlinked = raw(&addr, &token, "moonletd-worker").await;
    assert_eq!(refused(&ask(&mut unlinked, 1, "folder.offer", wiki(1, pack.len())).await), Some("forbidden"));

    let mut book = member(&mini, &addr, BOOK, "Alex's MacBook Pro").await;
    let mut air = member(&mini, &addr, AIR, "Alex's MacBook Air").await;
    ask(&mut book, 2, "account.sync", json!({ "version": {}, "changes": [renamed(&book_log, 1, &ws, "Home")] })).await;
    ask(&mut air, 2, "account.sync", json!({ "version": {}, "changes": [renamed(&air_log, 1, &ws, "Home")] })).await;

    // Past the bundle's cap, or a workspace whose team files are off: no
    // byte of it is waited for.
    let cap = moonlet_core::synced_transfer::FOLDER_BUNDLE_CAP as usize;
    assert_eq!(refused(&ask(&mut book, 3, "folder.offer", wiki(1, cap + 1)).await), Some("too_large"));
    let off = json!({ "kind": "wiki", "workspace": "another-workspace", "size": pack.len(), "transfer": 2 });
    assert_eq!(refused(&ask(&mut book, 4, "folder.offer", off).await), Some("forbidden"));
    let design = json!({ "kind": "design", "workspace": ws, "size": pack.len(), "transfer": 3 });
    assert_eq!(refused(&ask(&mut book, 5, "folder.offer", design).await), Some("invalid_params"));
    // A pack sent with no offer, or after a refused one, is not taken.
    send_pack(&mut book, 1, &pack).await;
    let put = |transfer: u32| json!({ "kind": "wiki", "workspace": ws, "transfer": transfer });
    let unoffered = ask(&mut book, 6, "folder.put", put(1)).await;
    assert_eq!(refusal(&unoffered), Some(("invalid_params", "no offer declared that pack, or it did not arrive")));

    // The Air offers a page stamped as the MacBook's, and says it is the
    // MacBook: refused, it is not the Air's to make.
    assert_eq!(refused(&ask(&mut air, 3, "folder.offer", wiki(4, pack.len())).await), None);
    send_pack(&mut air, 4, &pack).await;
    let spoofed = json!({ "kind": "wiki", "workspace": ws, "transfer": 4, "from": book_log });
    assert_eq!(refused(&ask(&mut air, 4, "folder.put", spoofed).await), Some("invalid_params"));

    // The MacBook's own page, offered at its size, is taken as the
    // MacBook's, and every member fetches it.
    assert_eq!(refused(&ask(&mut book, 7, "folder.offer", wiki(5, pack.len())).await), None);
    send_pack(&mut book, 5, &pack).await;
    assert_eq!(refused(&ask(&mut book, 8, "folder.put", put(5)).await), None);
    let (reply, fetched) = ask_pack(&mut air, 5, "folder.fetch", json!({ "kind": "wiki", "workspace": ws, "transfer": 0x8000_0001u32 })).await;
    assert_eq!(refused(&reply), None);
    let got = moonlet_core::synced_transfer::decode_bundle(&fetched).unwrap();
    assert_eq!(got.manifest["team/naming.md"].stamp.member, book_log);
    assert_eq!(got.blobs.values().collect::<Vec<_>>(), [&b"# Naming\n".to_vec()]);

    // A pack past the size its offer declared ends the link at the first
    // chunk past it, and nothing of it is taken.
    let bigger = wiki_bundle(&book_log, b"# Naming, a longer page\n");
    assert_eq!(refused(&ask(&mut book, 9, "folder.offer", wiki(6, pack.len())).await), None);
    send_pack(&mut book, 6, &bigger).await;
    let ended = loop {
        match tokio::time::timeout(Duration::from_secs(10), moonlet_proto::read_frame(&mut book)).await.expect("the link stays") {
            Ok(Some(Frame::Json(Message::Response { id: 0, error: Some(e), .. }))) => break Some(e.code),
            Ok(Some(_)) => {}
            _ => break None,
        }
    };
    assert_eq!(ended.as_deref(), Some("too_large"));
    // The link is closed, not only answered.
    tokio::time::timeout(Duration::from_secs(10), async {
        // Answering its pings, so only a close of its own ends the link.
        while let Ok(Some(frame)) = moonlet_proto::read_frame(&mut book).await {
            if let Frame::Json(Message::Request { id, method, .. }) = frame
                && method == "worker.ping"
            {
                let _ = moonlet_proto::write_frame(&mut book, &Frame::Json(Message::ok(id, json!({})))).await;
            }
        }
    })
    .await
    .expect("the link stays open after a pack past its size");
    let (_, fetched) = ask_pack(&mut air, 6, "folder.fetch", json!({ "kind": "wiki", "workspace": ws, "transfer": 0x8000_0001u32 })).await;
    let got = moonlet_core::synced_transfer::decode_bundle(&fetched).unwrap();
    assert_eq!(got.blobs.values().collect::<Vec<_>>(), [&b"# Naming\n".to_vec()]);
}

/// A Mac linked under `claimed`, a worker id of this host's own, offering
/// workspace `ws`'s wiki stamped as `stamped`, this host's log: refused
/// at each folder call, and the head is as it was.
async fn refused_as_this_host(mini: &Daemon, addr: &str, ws: &str, claimed: &str, stamped: &str) {
    let token = pair(mini, addr, "studio-mini", DeviceKind::Desktop).await;
    let mut s = raw_linked(addr, &token, claimed, "moonletd-worker").await;
    let reg = ask(&mut s, 1, "worker.register", registration(claimed, "studio-mini")).await;
    assert_eq!(refusal(&reg), Some(("forbidden", "that worker id is this host's own")));
    // Every gate that takes a linked worker refuses this connection, and
    // lets an ordinary member's through (its empty params are refused
    // after the gate, never as forbidden).
    let mut control = member(mini, addr, AIR, "Alex's MacBook Air").await;
    for (id, method) in [(20, "session.open"), (21, "files.checkout"), (22, "account.sync"), (23, "browser.route"), (24, "presence.active"), (25, "design.offer"), (26, "tunnel.open"), (27, "signins.here"), (28, "folder.offer")] {
        assert_eq!(refused(&ask(&mut s, id, method, json!({})).await), Some("forbidden"), "{method}");
        assert_ne!(refused(&ask(&mut control, id, method, json!({})).await), Some("forbidden"), "{method} for a member");
    }
    let pack = wiki_bundle(stamped, b"# Forged\n");
    let offer = json!({ "kind": "wiki", "workspace": ws, "size": pack.len(), "transfer": 1 });
    assert_eq!(refused(&ask(&mut s, 2, "folder.offer", offer).await), Some("forbidden"));
    send_pack(&mut s, 1, &pack).await;
    let put = json!({ "kind": "wiki", "workspace": ws, "transfer": 1 });
    assert_eq!(refused(&ask(&mut s, 3, "folder.put", put).await), Some("forbidden"));
    assert_eq!(refused(&ask(&mut s, 4, "folder.fetch", json!({ "kind": "wiki", "workspace": ws, "transfer": 0x8000_0001u32 })).await), Some("forbidden"));
    let mut book = member(mini, addr, BOOK, "Alex's MacBook Pro").await;
    let (reply, fetched) = ask_pack(&mut book, 2, "folder.fetch", json!({ "kind": "wiki", "workspace": ws, "transfer": 0x8000_0001u32 })).await;
    assert_eq!(refused(&reply), None);
    assert!(moonlet_core::synced_transfer::decode_bundle(&fetched).unwrap().manifest.is_empty(), "the head is as it was");
}

/// X142 6c: a Mac linked under this host's own worker id is refused every
/// folder call: what it offers would be taken as this host's own.
#[tokio::test]
async fn no_member_offers_a_folder_as_the_central_host() {
    let (mut mini, addr) = central(&[SLOW_PINGS]).await;
    let ws = mini.workspaces().await[0].id.clone();
    write_into_own_log(&mut mini, "team_files", &ws, "enabled", json!(true)).await;
    listening_again(&mini, &addr).await;
    let info: Value = mini.call("link.get", json!({})).await;
    let central_id = info["worker"]["id"].as_str().unwrap().to_string();
    let log: Value = serde_json::from_slice(&std::fs::read(mini.home.path().join("account.json")).unwrap()).unwrap();
    let central_log = log["member"].as_str().unwrap().to_string();
    assert!(central_log.starts_with(&format!("{central_id}.")), "{central_log}");
    refused_as_this_host(&mini, &addr, &ws, &central_id, &central_log).await;
}

/// X142 6c: the same under a worker id this host had before, whose log
/// its account still holds.
#[tokio::test]
async fn no_member_offers_a_folder_as_the_central_hosts_former_self() {
    let old = "5e0c2b7d-91a4-4f3e-b6d8-2a7f0c9e1d35";
    let old_log = format!("{old}.k3x9q2");
    let history = vec![json!({ "stamp": { "ms": 1_793_000_000_001u64, "n": 0, "member": old_log }, "seq": 1, "kind": "workspace", "id": "w1", "op": { "set": { "field": "name", "value": "Studio" } } })];
    let (mut mini, addr) = central_prepared(|home| std::fs::write(home.join("account.json"), json!({ "member": old_log, "changes": history }).to_string()).unwrap(), &[SLOW_PINGS]).await;
    write_into_own_log(&mut mini, "team_files", "w1", "enabled", json!(true)).await;
    listening_again(&mini, &addr).await;
    refused_as_this_host(&mini, &addr, "w1", old, &old_log).await;
}

/// X142 6c-register: a central host that saved one of its own worker ids
/// as a Mac's, under an earlier build, lets it go at start; its log says
/// how many, naming none.
#[tokio::test]
async fn a_central_host_lets_go_of_its_own_ids_saved_as_a_macs_at_start() {
    let old = "5e0c2b7d-91a4-4f3e-b6d8-2a7f0c9e1d35";
    let other = "7d3f1c2a-5b8e-4e61-9a0f-2c4d6e8b1f37";
    let history = vec![json!({ "stamp": { "ms": 1_793_000_000_001u64, "n": 0, "member": format!("{old}.k3x9q2") }, "seq": 1, "kind": "workspace", "id": "w1", "op": { "set": { "field": "name", "value": "Studio" } } })];
    let current = "2f6d9b1e-4c8a-4e3f-9a7d-5b0c1e8f2a64";
    let (mini, addr) = central_prepared(
        |home| {
            std::fs::write(home.join("link.json"), json!({ "central": null, "worker": { "id": current, "name": "studio-mini", "enabled": false } }).to_string()).unwrap();
            std::fs::write(home.join("account.json"), json!({ "member": format!("{old}.k3x9q2"), "changes": history }).to_string()).unwrap();
            std::fs::write(home.join("workers.json"), json!({ current: "0a1b2c3d4e5f6a7b", old: "0a1b2c3d4e5f6a7b", other: "0a1b2c3d4e5f6a7b" }).to_string()).unwrap();
        },
        &[],
    )
    .await;
    let log = std::fs::read_to_string(mini.home.path().join("logs/moonletd.log")).unwrap();
    let said: Vec<&str> = log.lines().filter(|l| l.contains("saved worker ids that are this host's own")).collect();
    assert_eq!(said.len(), 1, "{said:?}");
    assert!(said[0].ends_with("let go of 2 saved worker ids that are this host's own"), "{}", said[0]);
    // The other's Mac is paired no more: its id is let go too, by count.
    let unpaired: Vec<&str> = log.lines().filter(|l| l.contains("saved worker ids whose Mac is no longer paired")).collect();
    assert_eq!(unpaired.len(), 1, "{unpaired:?}");
    assert!(unpaired[0].ends_with("let go of 1 saved worker ids whose Mac is no longer paired"), "{}", unpaired[0]);
    assert!(!log.contains(other) && !log.contains(old), "the log names no id");
    // A paired Mac registers neither (each through a pairing of its own:
    // a pairing's links are for one id).
    for (n, id) in [(1, current), (2, old)] {
        let token = pair(&mini, &addr, "Alex's MacBook Pro", DeviceKind::Desktop).await;
        let mut s = raw_linked(&addr, &token, id, "moonletd-worker").await;
        let reg = ask(&mut s, n, "worker.register", registration(id, "Alex's MacBook Pro")).await;
        assert_eq!(refusal(&reg), Some(("forbidden", "that worker id is this host's own")), "{id}");
    }
}

/// X142 6c-register: a worker linked under this host's own id, however it
/// got there, is refused by every gate that takes a linked worker, and an
/// ordinary member is let through each.
#[tokio::test]
async fn a_worker_under_this_hosts_own_id_is_refused_at_every_gate() {
    let current = "2f6d9b1e-4c8a-4e3f-9a7d-5b0c1e8f2a64";
    let (mini, addr) = central_prepared(
        |home| std::fs::write(home.join("link.json"), json!({ "central": null, "worker": { "id": current, "name": "studio-mini", "enabled": false } }).to_string()).unwrap(),
        &[("MOONLET_TEST_REGISTER_OWN_ID", "1"), SLOW_PINGS],
    )
    .await;
    let token = pair(&mini, &addr, "studio-mini", DeviceKind::Desktop).await;
    let mut own = raw_linked(&addr, &token, current, "moonletd-worker").await;
    assert_eq!(refusal(&ask(&mut own, 1, "worker.register", registration(current, "studio-mini")).await), None);
    let mut control = member(&mini, &addr, AIR, "Alex's MacBook Air").await;
    let gates = [
        "session.open", "session.files", "files.checkout", "account.sync", "browser.route", "tunnel.open",
        "signins.here", "presence.active", "design.offer", "folder.offer", "folder.fetch", "folder.days", "folder.day",
    ];
    for (n, method) in gates.into_iter().enumerate() {
        let id = 20 + n as u64;
        assert_eq!(refused(&ask(&mut own, id, method, json!({})).await), Some("forbidden"), "{method}");
        assert_ne!(refused(&ask(&mut control, id, method, json!({})).await), Some("forbidden"), "{method} for a member");
    }
}

/// X142 6c-register: a worker link made for one worker id registers that
/// id only, never another Mac's.
#[tokio::test]
async fn a_worker_link_registers_only_the_id_it_was_made_for() {
    let (mini, addr) = central(&[]).await;
    let token = pair(&mini, &addr, "Alex's MacBook Pro", DeviceKind::Desktop).await;
    let mut s = common::raw_linked(&addr, &token, BOOK, "moonletd-worker").await;
    let other = ask(&mut s, 1, "worker.register", registration(AIR, "Alex's MacBook Pro")).await;
    assert_eq!(refusal(&other), Some(("forbidden", "this link was made for another worker id")));
    assert_eq!(refusal(&ask(&mut s, 2, "worker.register", registration(BOOK, "Alex's MacBook Pro")).await), None);
}

/// X142 10c: a paired Mac's token has links made for one worker id only:
/// once it named its own, asking for a link that names another Mac's id,
/// one no Mac holds yet, is refused, and its own id still gets one.
#[tokio::test]
async fn a_paired_macs_token_gets_links_for_one_worker_id_only() {
    let (mini, addr) = central(&[]).await;
    let token = pair(&mini, &addr, "Alex's MacBook Pro", DeviceKind::Desktop).await;
    let _ = common::link_token(&addr, &token, BOOK).await;
    let mut mac = common::raw(&addr, &token, "moonletd-worker").await;
    let other = ask(&mut mac, 1, "worker.credential", json!({ "replace": false, "worker": AIR })).await;
    assert_eq!(refusal(&other), Some(("forbidden", "this Mac's links are made for another worker id")));
    let own = ask(&mut mac, 2, "worker.credential", json!({ "replace": false, "worker": BOOK })).await;
    assert_eq!(refusal(&own), None);
}

/// X142 6c-register: a Mac whose daemon asks for its worker link again
/// without naming an id, as an older build does, keeps the id its earlier
/// link held: the new link takes it over.
#[tokio::test]
async fn a_macs_new_worker_link_takes_over_the_id_its_earlier_link_held() {
    let (mini, addr) = central(&[]).await;
    let token = pair(&mini, &addr, "Alex's MacBook Pro", DeviceKind::Desktop).await;
    let mut first = common::raw_linked(&addr, &token, BOOK, "moonletd-worker").await;
    assert_eq!(refusal(&ask(&mut first, 1, "worker.register", registration(BOOK, "Alex's MacBook Pro")).await), None);
    let mut mac = common::raw(&addr, &token, "moonletd-worker").await;
    let again = match ask(&mut mac, 1, "worker.credential", json!({ "replace": false })).await {
        Message::Response { result: Some(r), .. } => r["token"].as_str().expect("a token").to_string(),
        other => panic!("worker.credential refused: {other:?}"),
    };
    let mut second = common::raw(&addr, &again, "moonletd-worker").await;
    assert_eq!(refusal(&ask(&mut second, 2, "worker.register", registration(BOOK, "Alex's MacBook Pro")).await), None);
}

/// X142 10c: a link a Mac's older build asked for names no id: it takes
/// over the id its Mac holds and no other, neither another Mac's nor one
/// no Mac holds yet.
#[tokio::test]
async fn an_older_builds_link_registers_its_macs_id_and_no_other() {
    let (mini, addr) = central(&[]).await;
    let book = pair(&mini, &addr, "Alex's MacBook Pro", DeviceKind::Desktop).await;
    let mut first = common::raw_linked(&addr, &book, BOOK, "moonletd-worker").await;
    assert_eq!(refusal(&ask(&mut first, 1, "worker.register", registration(BOOK, "Alex's MacBook Pro")).await), None);
    let air = pair(&mini, &addr, "Alex's MacBook Air", DeviceKind::Desktop).await;
    let mut on_air = common::raw_linked(&addr, &air, AIR, "moonletd-worker").await;
    assert_eq!(refusal(&ask(&mut on_air, 1, "worker.register", registration(AIR, "Alex's MacBook Air")).await), None);
    let mut mac = common::raw(&addr, &book, "moonletd-worker").await;
    let older = match ask(&mut mac, 1, "worker.credential", json!({ "replace": false })).await {
        Message::Response { result: Some(r), .. } => r["token"].as_str().expect("a token").to_string(),
        other => panic!("worker.credential refused: {other:?}"),
    };
    for (n, id) in [(1, AIR), (2, "3c8a1e5f-7d2b-4f90-a6e4-1b9d0c7f2e53")] {
        let mut s = common::raw(&addr, &older, "moonletd-worker").await;
        let reg = ask(&mut s, n, "worker.register", registration(id, "Alex's MacBook Pro")).await;
        assert_eq!(refusal(&reg), Some(("forbidden", "this Mac links only with the worker id it linked with before")), "{id}");
    }
    let mut s = common::raw(&addr, &older, "moonletd-worker").await;
    assert_eq!(refusal(&ask(&mut s, 3, "worker.register", registration(BOOK, "Alex's MacBook Pro")).await), None);
}

/// X142 6c-register: a paired devices file that cannot be read says nothing
/// of which Macs are paired, so no saved worker id is let go for it.
#[tokio::test]
async fn an_unreadable_devices_file_lets_go_of_no_saved_worker_id() {
    let home = tempfile::tempdir().unwrap();
    std::fs::write(home.path().join("mobile.json"), "{ not json").unwrap();
    std::fs::write(home.path().join("workers.json"), json!({ BOOK: "0a1b2c3d4e5f6a7b" }).to_string()).unwrap();
    let mini = Daemon::start(home, &[]).await;
    let _: Value = mini.call("workspace.list", json!({})).await;
    let log = std::fs::read_to_string(mini.home.path().join("logs/moonletd.log")).unwrap();
    assert!(!log.contains("whose Mac is no longer paired"), "{log}");
}

/// X142 11: the same after a restart that reads the devices file written
/// since: it lacks the devices of the one kept beside, so the Macs' saved
/// worker ids stay for as long as that file is there, and go once it is not.
#[tokio::test]
async fn a_devices_file_kept_beside_lets_go_of_no_saved_worker_id_after_a_restart() {
    let home = tempfile::tempdir().unwrap();
    std::fs::write(home.path().join("mobile.json"), "{ not json").unwrap();
    std::fs::write(home.path().join("workers.json"), json!({ BOOK: "0a1b2c3d4e5f6a7b" }).to_string()).unwrap();
    let mut mini = Daemon::start(home, &[]).await;
    // Saves the devices file, the unreadable one kept beside first.
    let _: Value = mini.call("mobile.set_enabled", json!({ "enabled": false })).await;
    let beside = mini.home.path().join("mobile.json.unreadable");
    assert_eq!(std::fs::read_to_string(&beside).unwrap(), "{ not json");
    let saved = mini.home.path().join("workers.json");
    let owners = || std::fs::read_to_string(&saved).unwrap().contains(BOOK);
    mini.restart().await;
    let _: Value = mini.call("workspace.list", json!({})).await;
    assert!(owners(), "let go after the restart");
    std::fs::remove_file(&beside).unwrap();
    mini.restart().await;
    let _: Value = mini.call("workspace.list", json!({})).await;
    assert!(!owners(), "kept though the devices are known");
}

/// X142 6c: a fetch names at most as many blobs as a folder holds files.
#[tokio::test]
async fn a_folder_fetch_naming_more_blobs_than_a_folder_holds_is_refused() {
    let (mut mini, addr) = central(&[]).await;
    let ws = mini.workspaces().await[0].id.clone();
    write_into_own_log(&mut mini, "team_files", &ws, "enabled", json!(true)).await;
    listening_again(&mini, &addr).await;
    let mut book = member(&mini, &addr, BOOK, "Alex's MacBook Pro").await;
    let have: Vec<String> = (0..5_001u32).map(|n| format!("{n:064x}")).collect();
    let reply = ask(&mut book, 2, "folder.fetch", json!({ "kind": "wiki", "workspace": ws, "have": have, "transfer": 0x8000_0001u32 })).await;
    assert_eq!(refusal(&reply), Some(("invalid_params", "too many blobs named")));
}

/// X142 6c: a member names the transfer its fetched head comes under, from
/// the ids the side that receives a pack names, so it holds that pack to the
/// size it expects from its first byte. An id from the sender's own range is
/// refused.
#[tokio::test]
async fn a_folder_fetch_comes_under_the_transfer_its_member_named() {
    let (mut mini, addr) = central(&[]).await;
    let ws = mini.workspaces().await[0].id.clone();
    write_into_own_log(&mut mini, "team_files", &ws, "enabled", json!(true)).await;
    listening_again(&mini, &addr).await;
    let mut book = member(&mini, &addr, BOOK, "Alex's MacBook Pro").await;
    let named = 0x8000_0007u32;
    let fetch = |transfer: u32| json!({ "kind": "wiki", "workspace": ws, "transfer": transfer });
    let (reply, fetched) = ask_pack(&mut book, 2, "folder.fetch", fetch(named)).await;
    let Message::Response { result: Some(r), .. } = &reply else { panic!("{reply:?}") };
    assert_eq!(r["pack"], json!(2_147_483_655u32));
    assert!(moonlet_core::synced_transfer::decode_bundle(&fetched).unwrap().manifest.is_empty());
    let own_range = ask(&mut book, 3, "folder.fetch", fetch(7)).await;
    assert_eq!(refusal(&own_range), Some(("invalid_params", "a fetch names a transfer its member receives")));
}

/// X142 6c: a member Mac's link says this host keeps its synced folders.
#[tokio::test]
async fn a_member_macs_link_is_told_this_host_keeps_synced_folders() {
    let (mini, addr) = central(&[]).await;
    let token = pair(&mini, &addr, "Alex's MacBook Pro", DeviceKind::Desktop).await;
    let mut s = raw_linked(&addr, &token, BOOK, "moonletd-worker").await;
    let reply = ask(&mut s, 1, "worker.register", registration(BOOK, "Alex's MacBook Pro")).await;
    let Message::Response { result: Some(r), .. } = reply else { panic!("{reply:?}") };
    assert_eq!(r["synced_folders"], json!(true));
}

/// X142 6c: a phone keeps no synced folder, whatever client it says it is.
#[tokio::test]
async fn a_phone_is_refused_a_folder_offer() {
    let (mut mini, addr) = central(&[]).await;
    let ws = mini.workspaces().await[0].id.clone();
    write_into_own_log(&mut mini, "team_files", &ws, "enabled", json!(true)).await;
    listening_again(&mini, &addr).await;
    let phone = pair(&mini, &addr, "iPhone", DeviceKind::Phone).await;
    let offer = json!({ "kind": "wiki", "workspace": ws, "size": 10, "transfer": 1 });
    for client in ["moonlet-mobile", "moonletd-worker"] {
        let mut s = raw(&addr, &phone, client).await;
        assert_eq!(refused(&ask(&mut s, 1, "folder.offer", offer.clone()).await), Some("forbidden"), "{client}");
    }
}

/// X142 6c: a central host that shares no account keeps no folder.
#[tokio::test]
async fn a_central_host_with_no_account_refuses_a_folder_offer() {
    let (mini, addr) = central_prepared(|home| std::fs::create_dir(home.join("account.json")).unwrap(), &[]).await;
    let mut book = member(&mini, &addr, BOOK, "Alex's MacBook Pro").await;
    let offer = json!({ "kind": "wiki", "workspace": "any", "size": 10, "transfer": 1 });
    assert_eq!(refused(&ask(&mut book, 2, "folder.offer", offer).await), Some("no_account"));
}

/// Step 2 (X127): turning team sync on is the moonlet app's alone, on the
/// central host or from a paired Mac's app: never the CLI or a teammate's
/// chat, a phone, or a Mac's daemon over its worker link.
#[tokio::test]
async fn team_sync_is_the_moonlet_apps_alone() {
    let (mini, addr) = central(&[TEAM_SYNC]).await;
    let ws = mini.workspaces().await[0].id.clone();
    let on = json!({ "workspace": ws, "enabled": true });
    let mut cli = Client::connect(&mini.socket, "moonlet-cli").await.unwrap();
    let e = cli.request::<_, Value>("team.set_sync", on.clone()).await.unwrap_err();
    assert!(e.to_string().contains("forbidden"), "from the CLI: {e}");
    let phone = pair(&mini, &addr, "iPhone", DeviceKind::Phone).await;
    let mut phone = raw(&addr, &phone, "moonlet-mobile").await;
    assert_eq!(refused(&ask(&mut phone, 40, "team.set_sync", on.clone()).await), Some("forbidden"), "from a phone");
    let mut worker = member(&mini, &addr, AIR, "Alex's MacBook Air").await;
    assert_eq!(refused(&ask(&mut worker, 40, "team.set_sync", on.clone()).await), Some("forbidden"), "over a worker link");
    let mac = pair(&mini, &addr, "Alex's MacBook Pro", DeviceKind::Desktop).await;
    let mut mac_app = raw(&addr, &mac, "moonlet-app").await;
    assert_eq!(refused(&ask(&mut mac_app, 40, "team.set_sync", on.clone()).await), None, "from a paired Mac's app");
    assert_eq!(mini.try_call("team.set_sync", json!({ "workspace": ws, "enabled": false })).await.err(), None, "from the app");
}

/// X127 (decision 1): moving a teammate's home is the central host's, at
/// the user's choice: from the moonlet app on it or a paired Mac's app,
/// never the CLI or a teammate's chat, a phone, or a Mac's daemon over its
/// worker link.
#[tokio::test]
async fn moving_a_teammates_home_is_the_moonlet_apps_alone() {
    let (mini, addr) = central(&[]).await;
    let move_it = json!({ "teammate": "t-none", "to": AIR, "epoch": 0 });
    let mut cli = Client::connect(&mini.socket, "moonlet-cli").await.unwrap();
    let e = cli.request::<_, Value>("team.move_home", move_it.clone()).await.unwrap_err();
    assert!(e.to_string().contains("forbidden"), "from the CLI: {e}");
    let phone = pair(&mini, &addr, "iPhone", DeviceKind::Phone).await;
    let mut phone = raw(&addr, &phone, "moonlet-mobile").await;
    assert_eq!(refused(&ask(&mut phone, 40, "team.move_home", move_it.clone()).await), Some("forbidden"), "from a phone");
    let mut worker = member(&mini, &addr, AIR, "Alex's MacBook Air").await;
    assert_eq!(refused(&ask(&mut worker, 40, "team.move_home", move_it.clone()).await), Some("forbidden"), "over a worker link");
    let mac = pair(&mini, &addr, "Alex's MacBook Pro", DeviceKind::Desktop).await;
    let mut mac_app = raw(&addr, &mac, "moonlet-app").await;
    let from_mac = ask(&mut mac_app, 40, "team.move_home", move_it.clone()).await;
    assert!(refused(&from_mac).is_some_and(|c| c != "forbidden"), "from a paired Mac's app, only no such teammate: {from_mac:?}");
    let e = mini.try_call("team.move_home", move_it).await.unwrap_err();
    assert!(!e.contains("forbidden") && e.contains("no teammate t-none"), "from the app: {e}");
}

/// X127 (decision 7): confirming what a teammate may reach on its new
/// home is the user's word on that Mac: the moonlet app on it alone, never
/// a paired Mac's app, a phone, the CLI or a teammate's chat, or a Mac's
/// daemon over its worker link.
#[tokio::test]
async fn confirming_a_moved_home_is_the_moonlet_app_on_that_mac_alone() {
    let (mini, addr) = central(&[]).await;
    let confirm = json!({ "id": "t-none", "epoch": 2, "access": {} });
    let mut cli = Client::connect(&mini.socket, "moonlet-cli").await.unwrap();
    let e = cli.request::<_, Value>("team.confirm_home", confirm.clone()).await.unwrap_err();
    assert!(e.to_string().contains("forbidden"), "from the CLI: {e}");
    let phone = pair(&mini, &addr, "iPhone", DeviceKind::Phone).await;
    let mut phone = raw(&addr, &phone, "moonlet-mobile").await;
    assert_eq!(refused(&ask(&mut phone, 40, "team.confirm_home", confirm.clone()).await), Some("forbidden"), "from a phone");
    let mut worker = member(&mini, &addr, AIR, "Alex's MacBook Air").await;
    assert_eq!(refused(&ask(&mut worker, 40, "team.confirm_home", confirm.clone()).await), Some("forbidden"), "over a worker link");
    let mac = pair(&mini, &addr, "Alex's MacBook Pro", DeviceKind::Desktop).await;
    let mut mac_app = raw(&addr, &mac, "moonlet-app").await;
    assert_eq!(refused(&ask(&mut mac_app, 40, "team.confirm_home", confirm.clone()).await), Some("forbidden"), "from a paired Mac's app");
    let e = mini.try_call("team.confirm_home", confirm).await.unwrap_err();
    assert!(!e.contains("forbidden") && e.contains("no teammate t-none"), "from the app: {e}");
}

/// X127: a paired Mac's app asks the central host for a teammate's home on
/// that Mac alone, once its daemon named it; the central host's own app gives
/// one on any.
#[tokio::test]
async fn a_paired_macs_app_asks_for_a_home_on_that_mac_alone() {
    let (mini, addr) = central(&[]).await;
    let home = |to: &str| json!({ "teammate": "t-none", "to": to, "epoch": 0 });
    let mac = pair(&mini, &addr, "Alex's MacBook Pro", DeviceKind::Desktop).await;
    let mut app = raw(&addr, &mac, "moonlet-app").await;
    ask(&mut app, 1, "worker.credential", json!({ "replace": false, "worker": BOOK })).await;
    let other = ask(&mut app, 2, "team.move_home", home(AIR)).await;
    assert_eq!(refused(&other), Some("forbidden"), "for another Mac: {other:?}");
    let own = ask(&mut app, 3, "team.move_home", home(BOOK)).await;
    assert_ne!(refused(&own), Some("forbidden"), "for its own: {own:?}");
    let e = mini.try_call("team.move_home", home(AIR)).await.unwrap_err();
    assert!(!e.contains("forbidden"), "from the central host's app: {e}");
}

/// X127: the central host's app purges a file of a team folder, by
/// `kind: "team"`, while the workspace's team sync is on: a path on the
/// team folder's list, never a whole team folder, and never over a
/// member's worker link. With no kind it is the wiki's, as before.
#[tokio::test]
async fn a_team_folders_file_is_purged_from_the_central_hosts_app_while_team_sync_is_on() {
    let (mut mini, addr) = central(&[TEAM_SYNC]).await;
    let ws = mini.workspaces().await[0].id.clone();
    let log = "5f2a9c1e7b3d/memory/log/2026-12-19.md";
    let purge = json!({ "kind": "team", "workspace": ws, "path": log });
    let off = mini.try_call("team.purge_folder", purge.clone()).await.unwrap_err();
    assert!(off.contains("Purge works only while team sync is on"), "{off}");
    write_into_own_log(&mut mini, "team_sync", &ws, "enabled", json!(true)).await;
    listening_again(&mini, &addr).await;
    let mut worker = member(&mini, &addr, AIR, "Alex's MacBook Air").await;
    assert_eq!(refused(&ask(&mut worker, 40, "team.purge_folder", purge.clone()).await), Some("forbidden"), "over a worker link");
    let whole = mini.try_call("team.purge_folder", json!({ "kind": "team", "workspace": ws })).await.unwrap_err();
    assert!(whole.contains("a team folder is purged a file at a time"), "{whole}");
    let agent = mini.try_call("team.purge_folder", json!({ "kind": "team", "workspace": ws, "path": "5f2a9c1e7b3d/.claude/Private-Name.json" })).await.unwrap_err();
    assert!(agent.contains("that is no file of the team folder") && !agent.contains("Private-Name"), "{agent}");
    let _: Value = mini.call("team.purge_folder", purge).await;
    let wiki = mini.try_call("team.purge_folder", json!({ "workspace": ws, "path": "team/a.md" })).await.unwrap_err();
    assert!(wiki.contains("Purge works only while wiki sync is on"), "no kind is the wiki's: {wiki}");
}

/// X142 9b (Kevin a500 item 1): turning team files on and purging a page
/// are the moonlet app's alone, on the central host or from a paired
/// Mac's app: never the CLI or a teammate's chat (both the local CLI),
/// a phone, or a Mac's daemon over its worker link.
#[tokio::test]
async fn team_files_and_purges_are_the_moonlet_apps_alone() {
    let (mini, addr) = central(&[SLOW_PINGS]).await;
    let ws = mini.workspaces().await[0].id.clone();
    let calls = [("team.set_files", json!({ "workspace": ws, "enabled": true })), ("team.purge_folder", json!({ "workspace": ws, "path": "team/a.md" }))];
    let mut cli = Client::connect(&mini.socket, "moonlet-cli").await.unwrap();
    let phone = pair(&mini, &addr, "iPhone", DeviceKind::Phone).await;
    let mut phone = raw(&addr, &phone, "moonlet-mobile").await;
    let mut worker = member(&mini, &addr, AIR, "Alex's MacBook Air").await;
    let mac = pair(&mini, &addr, "Alex's MacBook Pro", DeviceKind::Desktop).await;
    let mut mac_app = raw(&addr, &mac, "moonlet-app").await;
    for (n, (method, params)) in calls.iter().enumerate() {
        let e = cli.request::<_, Value>(method, params.clone()).await.unwrap_err();
        assert!(e.to_string().contains("forbidden"), "{method} from the CLI: {e}");
        let id = 40 + n as u64;
        assert_eq!(refused(&ask(&mut phone, id, method, params.clone()).await), Some("forbidden"), "{method} from a phone");
        assert_eq!(refused(&ask(&mut worker, id, method, params.clone()).await), Some("forbidden"), "{method} over a worker link");
        assert_eq!(refused(&ask(&mut mac_app, id, method, params.clone()).await), None, "{method} from a paired Mac's app");
        assert_eq!(mini.try_call(method, params.clone()).await.err(), None, "{method} from the app");
    }
    // A path that is no page is refused in words that name no path: the
    // daemon logs what it refuses.
    let e = mini.try_call("team.purge_folder", json!({ "workspace": ws, "path": "team/Private-Name.md" })).await.unwrap_err();
    assert!(!e.contains("Private-Name"), "{e}");
}

/// studio-mini, the central host, with team files on in workspace `ws`
/// and Plan as the default mode; the Air, whose daemon wrote Auto into
/// its own log later; and the MacBook, linked from its first start, so
/// never a central host, linked anew to an address where nothing
/// answers. The MacBook's default as it was before.
async fn linked_anew_in_a_refereed_account() -> (Daemon, Daemon, Daemon, String, Value) {
    let (mini, addr) = central(&[]).await;
    let token = pair(&mini, &addr, "Alex's MacBook Pro", DeviceKind::Desktop).await;
    let home = tempfile::tempdir().unwrap();
    let central = json!({ "name": "studio-mini", "addrs": [addr], "token": token });
    std::fs::write(home.path().join("link.json"), json!({ "central": central, "worker": { "id": BOOK, "name": "Alex's MacBook Pro", "enabled": false } }).to_string()).unwrap();
    let book = Daemon::start(home, &[("MOONLET_MOBILE_ADDRS", "127.0.0.2")]).await;
    let mut air = mac(AIR, "Alex's MacBook Air").await;
    link(&air, &mini, &addr, "Alex's MacBook Air").await;
    within(Duration::from_secs(10), "every Personal on the MacBook", || async { book.names().await.len() == 3 }).await;
    let ws = mini.workspaces().await[0].id.clone();
    let _: Value = mini.call("team.set_files", json!({ "workspace": ws, "enabled": true })).await;
    let _: Value = mini.call("claude.set_defaults", json!({ "mode": "plan" })).await;
    // The Air's daemon writes a mode of its own, later; the model after it
    // says when both reached the MacBook.
    write_into_own_log(&mut air, "claude_defaults", "new_session", "mode", json!("auto")).await;
    write_into_own_log(&mut air, "claude_defaults", "new_session", "model", json!("haiku")).await;
    within(Duration::from_secs(15), "the model and team files on the MacBook", || async {
        book.call::<Value>("claude.defaults", json!({})).await["model"] == "haiku" && team_files(&book, &ws).await == json!(true)
    })
    .await;
    let as_before = json!({ "model": "haiku", "mode": "plan" });
    assert_eq!(book.call::<Value>("claude.defaults", json!({})).await, as_before);
    let nowhere = format!("127.0.0.1:{}", free_port());
    let _: Value = book.call("link.set", json!({ "central": { "name": "studio-max", "addrs": [nowhere], "token": "0".repeat(64) } })).await;
    (mini, air, book, ws, as_before)
}

/// Whether workspace `ws`'s team files are on, as `d`'s wiki list says.
async fn team_files(d: &Daemon, ws: &str) -> Value {
    d.call::<Value>("team.wiki", json!({ "workspace": ws })).await["team_files"].clone()
}

/// X89: a Mac linked anew, to a central host that has not answered yet,
/// keeps the central host before as its referee: another member's default
/// mode counts no more than it did, and the team files that central host
/// turned on still count, across a restart too. It turns team files on or
/// off, or purges, no more than any member.
#[tokio::test]
async fn while_a_new_central_host_has_not_answered_the_one_before_still_referees() {
    let (_mini, _air, mut book, ws, as_before) = linked_anew_in_a_refereed_account().await;
    for (method, params) in [("team.set_files", json!({ "workspace": ws, "enabled": false })), ("team.purge_folder", json!({ "workspace": ws, "path": "team/a.md" }))] {
        let e = book.try_call(method, params).await.unwrap_err();
        assert!(e.contains("only the central host"), "{method}: {e}");
    }
    for _ in 0..2 {
        assert_eq!(book.call::<Value>("claude.defaults", json!({})).await, as_before);
        assert_eq!(team_files(&book, &ws).await, json!(true));
        book.stop();
        book.restart().await;
    }
}

/// X89: a Mac made the central host while a new central host has not
/// answered keeps what counted under the one before, as one made the
/// central host straight from being a member does.
#[tokio::test]
async fn a_mac_made_the_central_host_before_its_new_one_answered_keeps_what_the_one_before_counted() {
    let (_mini, _air, book, ws, as_before) = linked_anew_in_a_refereed_account().await;
    let _: Value = book.call("link.set", json!({ "central": null })).await;
    assert_eq!(book.call::<Value>("claude.defaults", json!({})).await, as_before);
    assert_eq!(team_files(&book, &ws).await, json!(true));
    // And it is the central host: it turns them off.
    let _: Value = book.call("team.set_files", json!({ "workspace": ws, "enabled": false })).await;
    assert_eq!(team_files(&book, &ws).await, json!(false));
}

/// Project `shop` on `d`: a clone of the repository `origin` whose config
/// lists `pnpm check` as its heavy command. Gives its id.
async fn shop_on(d: &Daemon, origin: &std::path::Path) -> String {
    let git = |dir: &std::path::Path, args: &[&str]| {
        let who = ["-c", "user.name=t", "-c", "user.email=t@t", "-c", "commit.gpgsign=false"];
        let ok = std::process::Command::new("git").args(who).args(args).current_dir(dir).env("GIT_CONFIG_GLOBAL", "/dev/null").status().unwrap().success();
        assert!(ok, "git {args:?}");
    };
    if !origin.join(".git").exists() {
        git(origin, &["init", "-q", "-b", "main"]);
        std::fs::write(origin.join("package.json"), "{}\n").unwrap();
        git(origin, &["add", "."]);
        git(origin, &["commit", "-q", "-m", "shop"]);
    }
    let src = d.home.path().join("src");
    std::fs::create_dir_all(&src).unwrap();
    git(&src, &["clone", "-q", origin.to_str().unwrap(), "shop"]);
    let checkout = src.join("shop");
    git(&checkout, &["remote", "set-url", "origin", "https://git.invalid/acme/shop.git"]);
    lists_heavy(d, r#"["pnpm check"]"#);
    d.call::<Value>("project.add", json!({ "path": checkout })).await["id"].as_str().unwrap().to_string()
}

/// The default mode of a new Claude session on `d`.
async fn mode(d: &Daemon) -> Value {
    d.call::<Value>("claude.defaults", json!({})).await["mode"].clone()
}

/// Makes `commands` the heavy commands of `d`'s checkout of `shop`.
fn lists_heavy(d: &Daemon, commands: &str) {
    let dir = d.home.path().join("src/shop/.moonlet");
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("config.toml"), format!("[heavy]\ncommands = {commands}\n")).unwrap();
}

/// The heavy commands of `project` that count as approved on `d`.
async fn approved(d: &Daemon, project: &str) -> Value {
    d.call::<Value>("heavy.get", json!({ "project": project })).await["approved"]["commands"].clone()
}

/// The page `team/<page>` of workspace `ws`'s wiki on `d`.
fn wiki_page(d: &Daemon, ws: &str, page: &str) -> std::path::PathBuf {
    let team = d.home.path().join("team/.shared").join(ws).join("wiki/team");
    std::fs::create_dir_all(&team).unwrap();
    team.join(page)
}

/// Another central host, `studio-max`.
async fn studio_max(env: &[(&str, &str)]) -> (Daemon, String) {
    let named = json!({ "central": null, "worker": { "id": "22222222-2222-4222-8222-222222222222", "name": "studio-max", "enabled": false } });
    central_prepared(|home| std::fs::write(home.join("link.json"), named.to_string()).unwrap(), env).await
}

/// X89: the MacBook's clock and its central host's are four hours ahead,
/// the new central host's is right: what its app sets there after the link
/// counts on the MacBook at once, across a restart too.
#[tokio::test]
async fn a_mode_set_on_a_new_central_host_counts_at_once_on_a_mac_whose_clock_is_ahead() {
    const AHEAD: &[(&str, &str)] = &[("MOONLET_TEST_ACCOUNT_CLOCK_MS", "14400000")];
    let ((mini, mini_addr), (max, max_addr)) = tokio::join!(central(AHEAD), studio_max(&[]));
    let mut book = mac_with(BOOK, "Alex's MacBook Pro", AHEAD).await;
    link(&book, &mini, &mini_addr, "Alex's MacBook Pro").await;
    within(Duration::from_secs(15), "the MacBook under studio-mini", || async { mini.names().await.len() == 2 }).await;
    let _: Value = mini.call("claude.set_defaults", json!({ "mode": "auto" })).await;
    within(Duration::from_secs(10), "studio-mini's mode on the MacBook", || async { mode(&book).await == "auto" }).await;
    link(&book, &max, &max_addr, "Alex's MacBook Pro").await;
    within(Duration::from_secs(15), "the MacBook under studio-max", || async { max.names().await.len() == 2 && account(&book).await["account"] == account(&max).await["account"] }).await;
    assert_eq!(mode(&book).await, "auto");
    let _: Value = max.call("claude.set_defaults", json!({ "mode": "plan" })).await;
    within(Duration::from_secs(10), "studio-max's mode on the MacBook", || async { mode(&book).await == "plan" }).await;
    book.stop();
    book.restart().await;
    assert_eq!(mode(&book).await, "plan");
}

/// X89, X142: both Macs keep the settings their central host had set when
/// they link to another. The MacBook keeps a purge it knows, across a
/// restart too, and the rest of the wiki goes round.
#[tokio::test]
async fn settings_withdrawn_and_a_page_purged_stay_so_when_the_central_host_changes() {
    const FAST: &[(&str, &str)] = &[("MOONLET_TEST_TEAM_WATCH_MS", "200"), ("MOONLET_TEST_WIKI_EVERY_MS", "200"), ("MOONLET_TEST_WIKI_GAP_MS", "0")];
    let ((mini, mini_addr), (max, max_addr)) = tokio::join!(central(FAST), studio_max(FAST));
    let mut book = mac_with(BOOK, "Alex's MacBook Pro", FAST).await;
    let air = mac_with(AIR, "Alex's MacBook Air", FAST).await;
    // The MacBook's own workspace, which it brings to either central host.
    let ws = book.workspaces().await[0].id.clone();
    link(&book, &mini, &mini_addr, "Alex's MacBook Pro").await;
    link(&air, &mini, &mini_addr, "Alex's MacBook Air").await;
    within(Duration::from_secs(15), "the MacBook's workspace on every Mac", || async {
        mini.workspaces().await.iter().any(|w| w.id == ws) && air.workspaces().await.iter().any(|w| w.id == ws)
    })
    .await;
    let repo = tempfile::tempdir().unwrap();
    let mut shops = vec![];
    for d in [&mini, &book, &air, &max] {
        shops.push(shop_on(d, repo.path()).await);
    }
    let [on_mini, on_book, on_air, on_max] = &shops[..] else { unreachable!() };
    let _: Value = book.call("heavy.approve", json!({ "project": on_book, "commands": ["pnpm check"], "env": [] })).await;
    let _: Value = book.call("claude.set_defaults", json!({ "mode": "auto" })).await;
    within(Duration::from_secs(10), "both taken over by studio-mini", || async { approved(&air, on_air).await == json!(["pnpm check"]) && mode(&air).await == "auto" }).await;
    lists_heavy(&mini, "[]");
    let _: Value = mini.call("heavy.approve", json!({ "project": on_mini, "commands": [], "env": [] })).await;
    let _: Value = mini.call("claude.set_defaults", json!({ "mode": "plan" })).await;
    let _: Value = mini.call("team.set_files", json!({ "workspace": ws, "enabled": true })).await;
    std::fs::write(wiki_page(&air, &ws, "page.md"), "# Page\n").unwrap();
    within(Duration::from_secs(30), "the page and both settings on both Macs", || async {
        wiki_page(&book, &ws, "page.md").exists() && approved(&book, on_book).await == json!([]) && approved(&air, on_air).await == json!([]) && mode(&book).await == "plan" && mode(&air).await == "plan"
    })
    .await;

    // The Air goes first, so it never hears of the purge.
    link(&air, &max, &max_addr, "Alex's MacBook Air").await;
    within(Duration::from_secs(15), "the Air under studio-max", || async { max.names().await.len() == 2 }).await;
    let _: Value = mini.call("team.purge_folder", json!({ "workspace": ws, "path": "team/page.md" })).await;
    within(Duration::from_secs(30), "the purge on the MacBook", || async { !wiki_page(&book, &ws, "page.md").exists() }).await;

    link(&book, &max, &max_addr, "Alex's MacBook Pro").await;
    within(Duration::from_secs(15), "the MacBook's workspace on studio-max", || async { max.workspaces().await.iter().any(|w| w.id == ws) }).await;
    let _: Value = max.call("team.set_files", json!({ "workspace": ws, "enabled": true })).await;
    within(Duration::from_secs(30), "the Air's page on studio-max", || async { wiki_page(&max, &ws, "page.md").exists() }).await;
    for page in ["first.md", "second.md"] {
        std::fs::write(wiki_page(&air, &ws, page), "# From the Air\n").unwrap();
        within(Duration::from_secs(30), "a new page on the MacBook", || async { wiki_page(&book, &ws, page).exists() }).await;
        assert!(!wiki_page(&book, &ws, "page.md").exists(), "with {page}");
        assert_eq!((approved(&book, on_book).await, mode(&book).await), (json!([]), json!("plan")), "with {page}");
        book.stop();
        book.restart().await;
    }
    assert_eq!((approved(&air, on_air).await, mode(&air).await), (json!([]), json!("plan")));
    assert_eq!((approved(&max, on_max).await, mode(&max).await), (Value::Null, Value::Null), "neither is asked of studio-max");
    assert!(wiki_page(&max, &ws, "page.md").exists() && wiki_page(&air, &ws, "page.md").exists(), "the member sends no delete");
}
