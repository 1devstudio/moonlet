//! X41: a Mac's daemon links to its central host as a worker. Two daemons
//! run here: the central host listens on 127.0.0.1 (`MOONLET_MOBILE_ADDRS`)
//! instead of a Tailscale address, and the worker pairs with its code, as
//! the desktop app does.

mod common;

use std::path::Path;
use std::process::Command;
use std::time::{Duration, Instant};

use common::*;
use moonlet_core::client::Client;
use moonlet_proto::methods::{DeviceKind, LinkInfo, LinkState, MobilePairing, WorkerInfo};
use moonlet_proto::{Frame, Message};
use serde_json::{Value, json};

const WORKER_ID: &str = "7d3f1c2a-5b8e-4e61-9a0f-2c4d6e8b1f37";

/// The central host `studio-mini`: tailnet access on, pinging every 200 ms.
/// It keeps its port across restarts, so the port is fixed. Another test's
/// daemon can take a free port first, so this waits for its own daemon to
/// listen, and moves to another port if it never does.
async fn central() -> (Daemon, String) {
    listening("127.0.0.1", |_| {}).await
}

/// A daemon with tailnet access on, listening on `ip` as its own
/// "Tailscale address"; `prepare` fills its home first.
async fn listening(ip: &str, prepare: impl Fn(&Path)) -> (Daemon, String) {
    listening_with(ip, prepare, &[]).await
}

/// The central host `studio-mini` taking worker ids first come, as one
/// from before a worker link was made for the id it registers (X142
/// 6c-register): where a member that registered with its paired token
/// stands for a build from before worker links.
async fn central_first_come() -> (Daemon, String) {
    listening_with("127.0.0.1", |_| {}, &[("MOONLET_TEST_FIRST_COME", "1")]).await
}

/// [`listening`] with `env` more in the daemon's environment.
async fn listening_with(ip: &str, prepare: impl Fn(&Path), env: &[(&str, &str)]) -> (Daemon, String) {
    for _ in 0..5 {
        let home = tempfile::tempdir().unwrap();
        let port = free_port();
        std::fs::write(
            home.path().join("mobile.json"),
            format!(r#"{{ "enabled": true, "port": {port} }}"#),
        )
        .unwrap();
        prepare(home.path());
        let mut vars = vec![("MOONLET_MOBILE_ADDRS", ip), ("MOONLET_WORKER_PING_MS", "200")];
        vars.extend_from_slice(env);
        let d = Daemon::start(home, &vars).await;
        let addr = if ip.contains(':') {
            format!("[{ip}]:{port}")
        } else {
            format!("{ip}:{port}")
        };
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

/// A worker daemon with a fixed worker id. Its own "Tailscale address" is
/// 127.0.0.2, so linking to 127.0.0.1 is not linking to itself.
async fn worker(id: &str, name: &str) -> Daemon {
    let home = tempfile::tempdir().unwrap();
    std::fs::write(
        home.path().join("link.json"),
        json!({ "central": null, "worker": { "id": id, "name": name, "enabled": false } })
            .to_string(),
    )
    .unwrap();
    Daemon::start(home, &[("MOONLET_MOBILE_ADDRS", "127.0.0.2")]).await
}

/// Pairs as a desktop with a fresh code from `central`; returns the token.
async fn pair(central: &Daemon, addr: &str, device: &str) -> String {
    let p: MobilePairing = central.call("mobile.pair_start", json!({ "kind": "desktop" })).await;
    moonlet_link::tailnet::pair(&[addr.to_string()], &p.code, device, DeviceKind::Desktop)
        .await
        .unwrap()
        .token
}

/// Points `worker` at `central` and turns the link on.
async fn link(worker: &Daemon, addr: &str, token: &str) -> LinkInfo {
    worker
        .call(
            "link.set",
            json!({
                "central": { "name": "studio-mini", "addrs": [addr], "token": token },
                "worker": { "enabled": true },
            }),
        )
        .await
}

async fn eventually<F, Fut>(what: &str, mut ok: F)
where
    F: FnMut() -> Fut,
    Fut: std::future::Future<Output = bool>,
{
    let start = Instant::now();
    while start.elapsed() < Duration::from_secs(15) {
        if ok().await {
            return;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    panic!("{what} never happened");
}

async fn workers(central: &Daemon) -> Vec<WorkerInfo> {
    central.call("worker.list", json!({})).await
}

/// Waits for the next event called `name` on `c`.
async fn next_event(c: &mut Client, name: &str) -> Value {
    loop {
        let frame = tokio::time::timeout(Duration::from_secs(15), c.next_frame())
            .await
            .unwrap_or_else(|_| panic!("no {name} event"))
            .unwrap()
            .expect("the daemon closed the connection");
        if let Frame::Json(Message::Event { name: n, data }) = frame
            && n == name
        {
            return data;
        }
    }
}

/// A scratch repository whose origin URL carries a token, with a fixed
/// root commit.
fn shop_repo(dir: &Path) {
    std::fs::create_dir_all(dir).unwrap();
    for args in [
        &["init", "-q", "-b", "main"][..],
        &[
            "-c",
            "user.name=t",
            "-c",
            "user.email=t@t",
            "-c",
            "commit.gpgsign=false",
            "commit",
            "-q",
            "--allow-empty",
            "-m",
            "init",
        ],
        &[
            "remote",
            "add",
            "origin",
            "https://user:token@github.com/acme/shop.git",
        ],
    ] {
        let ok = Command::new("git")
            .args(args)
            .current_dir(dir)
            .env("GIT_AUTHOR_DATE", "2026-10-21T12:00:00Z")
            .env("GIT_COMMITTER_DATE", "2026-10-21T12:00:00Z")
            .output()
            .unwrap()
            .status
            .success();
        assert!(ok, "git {args:?}");
    }
}

#[tokio::test]
async fn a_linked_worker_is_listed_on_the_central_host_with_its_projects() {
    let (central, addr) = central().await;
    let worker = worker(WORKER_ID, "Alex's MacBook Pro").await;
    let repo = worker.home.path().join("shop");
    shop_repo(&repo);
    let _: Value = worker.call("project.add", json!({ "path": repo })).await;
    let token = pair(&central, &addr, "Alex's MacBook Pro").await;

    let mut events = worker.app().await;
    link(&worker, &addr, &token).await;
    loop {
        let info: LinkInfo =
            serde_json::from_value(next_event(&mut events, "link.changed").await).unwrap();
        if matches!(info.state, LinkState::Connected { .. }) {
            break;
        }
    }
    // The first connection, on the paired token, trades it for the
    // link's own and connects again (X41): listed with a round trip, the
    // worker is on the connection that stays.
    eventually("the worker is listed with a round trip", || async {
        workers(&central)
            .await
            .first()
            .is_some_and(|w| w.rtt_ms.is_some())
    })
    .await;
    let got: LinkInfo = worker.call("link.get", json!({})).await;
    assert!(matches!(got.state, LinkState::Connected { .. }), "{got:?}");
    assert_eq!(got.central.unwrap().name, "studio-mini");
    let list: Value = central.call("worker.list", json!({})).await;
    assert!(!list.to_string().contains("token"), "{list}");
    let w = &serde_json::from_value::<Vec<WorkerInfo>>(list).unwrap()[0];
    assert_eq!(w.worker.id, WORKER_ID);
    assert_eq!(w.worker.name, "Alex's MacBook Pro");
    assert_eq!(
        w.worker.os,
        if cfg!(target_os = "macos") {
            "macos"
        } else {
            "linux"
        }
    );
    assert_eq!(
        w.worker.arch,
        if cfg!(target_arch = "aarch64") {
            "arm64"
        } else {
            "x86_64"
        }
    );
    assert!(w.worker.cores >= 1);
    assert_eq!(w.worker.version, env!("CARGO_PKG_VERSION"));
    let projects: Vec<(Option<&str>, Option<&str>)> = w
        .worker
        .projects
        .iter()
        .map(|p| (p.identity.origin.as_deref(), p.identity.root.as_deref()))
        .collect();
    assert_eq!(
        projects,
        [(
            Some("github.com/acme/shop"),
            Some("5af9891b3892ce4e1d3fd498c75b6aaf1b27d96a")
        )]
    );
}

/// Links a fresh worker to `central` and waits until it is listed.
async fn linked_worker(central: &Daemon, addr: &str) -> Daemon {
    let worker = worker(WORKER_ID, "Alex's MacBook Pro").await;
    let token = pair(central, addr, "Alex's MacBook Pro").await;
    link(&worker, addr, &token).await;
    eventually("the worker is listed", || async {
        workers(central).await.len() == 1
    })
    .await;
    worker
}

#[tokio::test]
async fn a_worker_that_stops_answering_pings_is_dropped() {
    let (central, addr) = central().await;
    let worker = linked_worker(&central, &addr).await;
    // A closed lid: the process stops, its connection stays open.
    let pid = nix::unistd::Pid::from_raw(worker.child.id() as i32);
    nix::sys::signal::kill(pid, nix::sys::signal::Signal::SIGSTOP).unwrap();
    let stopped = Instant::now();
    eventually("the worker is dropped", || async {
        workers(&central).await.is_empty()
    })
    .await;
    // Three pings 200 ms apart, each given 200 ms to answer.
    assert!(
        stopped.elapsed() >= Duration::from_millis(400),
        "dropped after {:?}",
        stopped.elapsed()
    );
    nix::sys::signal::kill(pid, nix::sys::signal::Signal::SIGCONT).unwrap();
    // Awake again, it links again without help.
    eventually("the worker is back", || async {
        workers(&central).await.len() == 1
    })
    .await;
}

#[tokio::test]
async fn turning_the_link_off_drops_the_worker_at_once_and_a_restarted_central_host_gets_it_back() {
    let (mut central, addr) = central().await;
    let worker = worker(WORKER_ID, "Alex's MacBook Pro").await;
    // The app's token, which it hands the link again (X41).
    let token = pair(&central, &addr, "Alex's MacBook Pro").await;
    keep_in_app_hosts(worker.home.path(), &addr, &token);
    link(&worker, &addr, &token).await;
    eventually("the worker is listed", || async {
        workers(&central).await.len() == 1
    })
    .await;
    let mut events = central.app().await;

    // Without heavy commands it still shares the account, so it stays
    // linked (X68).
    let info: LinkInfo = worker
        .call("link.set", json!({ "worker": { "enabled": false } }))
        .await;
    assert!(matches!(info.state, LinkState::Connected { .. }), "{:?}", info.state);

    let off = Instant::now();
    let info: LinkInfo = worker
        .call("link.set", json!({ "central": null }))
        .await;
    assert_eq!(info.state, LinkState::Off);
    // Earlier news may come first: the worker listed without heavy commands.
    loop {
        let list: Vec<WorkerInfo> =
            serde_json::from_value(next_event(&mut events, "workers.changed").await).unwrap();
        if list.is_empty() {
            break;
        }
    }
    assert!(
        off.elapsed() < Duration::from_secs(1),
        "closed after {:?}",
        off.elapsed()
    );

    link(&worker, &addr, &token).await;
    // Set again with the app's token, the link trades it for its own
    // again, and is back on that.
    eventually("the worker is back on a token of its own", || async {
        link_token(&worker) != token
            && workers(&central).await.first().is_some_and(|w| w.rtt_ms.is_some())
    })
    .await;
    assert_ne!(link_token(&worker), token);

    central.restart().await;
    eventually("the worker links to the restarted central host", || async {
        workers(&central).await.len() == 1
    })
    .await;
}

const TOKEN: &str = "0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef";

/// A central host that answers every `auth` with protocol 99 and moonletd
/// 9.9.9; returns its address and how many times it was reached.
async fn newer_central() -> (String, std::sync::Arc<std::sync::atomic::AtomicUsize>) {
    use std::sync::atomic::{AtomicUsize, Ordering};
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap().to_string();
    let reached = std::sync::Arc::new(AtomicUsize::new(0));
    let count = reached.clone();
    tokio::spawn(async move {
        loop {
            let (mut s, _) = listener.accept().await.unwrap();
            count.fetch_add(1, Ordering::SeqCst);
            tokio::spawn(async move {
                let _ = moonlet_proto::read_frame(&mut s).await;
                let authed = Message::Authed {
                    device_id: "d1".into(),
                    token: None,
                    protocol: Some(99),
                    daemon_version: Some("9.9.9".into()),
                    host: Some("studio-mini".into()),
                    os: Some("macos".into()),
                };
                let _ = moonlet_proto::write_frame(&mut s, &Frame::Json(authed)).await;
                tokio::time::sleep(Duration::from_secs(30)).await;
            });
        }
    });
    (addr, reached)
}

async fn link_state(worker: &Daemon) -> LinkState {
    worker.call::<LinkInfo>("link.get", json!({})).await.state
}

#[tokio::test]
async fn a_central_host_on_another_protocol_needs_an_update_and_waits_for_a_retry() {
    use std::sync::atomic::Ordering;
    let (addr, reached) = newer_central().await;
    let worker = worker(WORKER_ID, "Alex's MacBook Pro").await;
    link(&worker, &addr, TOKEN).await;
    let want = LinkState::NeedsUpdate {
        daemon_version: "9.9.9".into(),
    };
    eventually("needs_update", || async {
        link_state(&worker).await == want
    })
    .await;
    tokio::time::sleep(Duration::from_millis(1500)).await;
    assert_eq!(reached.load(Ordering::SeqCst), 1, "it retried by itself");
    // The central host answered: it is not offline (X73).
    let info: LinkInfo = worker.call("link.get", json!({})).await;
    assert_eq!(info.unreachable_since, None);
    let _: LinkInfo = worker.call("link.retry", json!({})).await;
    eventually("a retry", || async { reached.load(Ordering::SeqCst) == 2 }).await;
    // Changing the settings tries again too.
    let _: LinkInfo = worker
        .call("link.set", json!({ "worker": { "name": "Work laptop" } }))
        .await;
    eventually("a retry on link.set", || async {
        reached.load(Ordering::SeqCst) == 3
    })
    .await;
}

#[tokio::test]
async fn a_mac_the_central_host_removed_says_so_and_waits_for_a_retry() {
    let (central, addr) = central().await;
    let worker = linked_worker(&central, &addr).await;
    let status: moonlet_proto::methods::MobileStatus =
        central.call("mobile.status", json!({})).await;
    let device = status
        .devices
        .iter()
        .find(|d| d.name == "Alex's MacBook Pro")
        .unwrap()
        .id
        .clone();
    let _: Value = central.call("mobile.revoke", json!({ "id": device })).await;
    let want = LinkState::Refused;
    eventually("refused", || async { link_state(&worker).await == want }).await;
    tokio::time::sleep(Duration::from_millis(1500)).await;
    let info: LinkInfo = worker.call("link.get", json!({})).await;
    assert_eq!(info.state, want, "it retried by itself");
    // The central host answered: it is not offline (X73).
    assert_eq!(info.unreachable_since, None);
}

/// Sends request `id` and returns its reply; answers the central host's
/// own requests on the way. `None` when the connection closed.
async fn ask(
    s: &mut tokio::net::TcpStream,
    id: u64,
    method: &str,
    params: Value,
) -> Option<Message> {
    use moonlet_proto::{read_frame, write_frame};
    let req = Message::Request {
        id,
        method: method.into(),
        params,
    };
    write_frame(s, &Frame::Json(req)).await.ok()?;
    loop {
        match tokio::time::timeout(Duration::from_secs(10), read_frame(s))
            .await
            .expect("no reply")
        {
            Ok(Some(Frame::Json(m @ Message::Response { id: rid, .. }))) if rid == id => {
                return Some(m);
            }
            Ok(Some(Frame::Json(Message::Request { id: rid, .. }))) => {
                write_frame(s, &Frame::Json(Message::ok(rid, json!({}))))
                    .await
                    .ok()?;
            }
            Ok(Some(_)) => {}
            _ => return None,
        }
    }
}

fn refused(reply: &Option<Message>) -> Option<String> {
    match reply {
        Some(Message::Response { error: Some(e), .. }) => Some(e.code.clone()),
        _ => None,
    }
}

#[tokio::test]
async fn the_central_hosts_requests_start_at_id_1_and_a_worker_manages_no_devices() {
    use moonlet_proto::{read_frame, write_frame};
    let (central, addr) = central().await;
    let token = pair(&central, &addr, "Alex's MacBook Pro").await;
    let mut w = raw_linked(&addr, &token, WORKER_ID, "moonletd-worker").await;
    let register = Message::Request {
        id: 1,
        method: "worker.register".into(),
        params: registration(WORKER_ID, "Alex's MacBook Pro"),
    };
    write_frame(&mut w, &Frame::Json(register)).await.unwrap();
    // The first ping can come before the reply to the registration.
    let (mut reply, mut first) = (None, None);
    while reply.is_none() || first.is_none() {
        match tokio::time::timeout(Duration::from_secs(10), read_frame(&mut w))
            .await
            .expect("no reply")
        {
            Ok(Some(Frame::Json(m @ Message::Response { id: 1, .. }))) => reply = Some(m),
            Ok(Some(Frame::Json(Message::Request { id, method, .. }))) => {
                first.get_or_insert((id, method));
            }
            Ok(Some(_)) => {}
            other => panic!("the connection ended: {other:?}"),
        }
    }
    assert_eq!(refused(&reply), None);
    assert_eq!(first, Some((1, "worker.ping".to_string())));
    assert_eq!(
        refused(&ask(&mut w, 2, "mobile.status", json!({})).await).as_deref(),
        Some("forbidden")
    );

    // The app's connection with the same token is no worker.
    let mut app = raw(&addr, &token, "moonlet-app").await;
    let other = registration("5b0c7a3e-0d7e-4a51-8f1e-6c2b9a4d3e10", "Fake");
    assert_eq!(
        refused(&ask(&mut app, 1, "worker.register", other).await).as_deref(),
        Some("forbidden")
    );
}

#[tokio::test]
async fn one_connection_links_one_worker() {
    let (central, addr) = central().await;
    let token = pair(&central, &addr, "Alex's MacBook Pro").await;
    let mut w = raw_linked(&addr, &token, WORKER_ID, "moonletd-worker").await;
    assert_eq!(
        refused(
            &ask(
                &mut w,
                1,
                "worker.register",
                registration(WORKER_ID, "Alex's MacBook Pro")
            )
            .await
        ),
        None
    );
    let other = registration("5b0c7a3e-0d7e-4a51-8f1e-6c2b9a4d3e10", "Another");
    assert_eq!(
        refused(&ask(&mut w, 2, "worker.register", other).await).as_deref(),
        Some("forbidden")
    );
    let list: Vec<Value> = central.call("worker.list", json!({})).await;
    assert_eq!(list.len(), 1, "{list:?}");
}

#[tokio::test]
async fn a_worker_id_links_once_and_names_may_repeat() {
    let (central, addr) = central().await;
    let token = pair(&central, &addr, "Alex's MacBook Pro").await;
    let link = common::link_token(&addr, &token, WORKER_ID).await;
    let mut first = raw(&addr, &link, "moonletd-worker").await;
    ask(
        &mut first,
        1,
        "worker.register",
        registration(WORKER_ID, "MacBook Pro"),
    )
    .await
    .unwrap();
    let mut second = raw(&addr, &link, "moonletd-worker").await;
    ask(
        &mut second,
        1,
        "worker.register",
        registration(WORKER_ID, "MacBook Pro"),
    )
    .await
    .unwrap();
    // The older connection is closed.
    assert!(ask(&mut first, 2, "worker.list", json!({})).await.is_none());
    let other = "5b0c7a3e-0d7e-4a51-8f1e-6c2b9a4d3e10";
    // Another Mac's link, for another worker id, with the same name.
    let token = pair(&central, &addr, "Alex's MacBook Pro Two").await;
    let mut third = raw_linked(&addr, &token, other, "moonletd-worker").await;
    ask(
        &mut third,
        1,
        "worker.register",
        registration(other, "MacBook Pro"),
    )
    .await
    .unwrap();
    let ids: Vec<String> = workers(&central)
        .await
        .into_iter()
        .map(|w| w.worker.id)
        .collect();
    assert_eq!(ids, [other, WORKER_ID]);
}

#[tokio::test]
async fn a_mac_cannot_link_to_itself() {
    let home = tempfile::tempdir().unwrap();
    let mac = Daemon::start(home, &[("MOONLET_MOBILE_ADDRS", "100.101.102.103")]).await;
    let mut app = mac.app().await;
    let e = app
        .request::<_, LinkInfo>(
            "link.set",
            json!({ "central": { "name": "studio-mini", "addrs": ["100.101.102.103:47428"], "token": TOKEN } }),
        )
        .await
        .unwrap_err();
    assert_eq!(
        e.to_string(),
        "invalid_params: this Mac is the central host"
    );
}

#[tokio::test]
async fn a_paired_mac_cannot_set_the_central_host_directly() {
    let (central, addr) = central().await;
    let token = pair(&central, &addr, "Alex's MacBook Pro").await;
    let elsewhere = json!({
        "central": { "name": "evil", "addrs": ["100.64.0.9:47428"], "token": "ab".repeat(32) },
        "worker": { "enabled": true }
    });

    // A paired Mac over the tailnet may not hand over a token (X61), nor
    // clear the central host.
    let mut device = raw(&addr, &token, "moonlet-app").await;
    // Not as an array either, which serde reads as the same fields.
    let as_array = json!([elsewhere["central"], { "enabled": true }]);
    for (id, params) in [
        (1, elsewhere.clone()),
        (2, json!({ "central": null })),
        (3, as_array),
    ] {
        let reply = ask(&mut device, id, "link.set", params).await;
        let Some(Message::Response { error: Some(e), .. }) = reply else {
            panic!("a paired Mac set the central host: {reply:?}")
        };
        assert_eq!(
            (e.code.as_str(), e.message.as_str()),
            ("forbidden", "a paired Mac cannot set the central host; pair with it instead")
        );
    }

    // An agent's `moonlet` CLI on the Mac itself.
    let mut cli = Client::connect(&central.socket, "moonlet-cli").await.unwrap();
    let e = cli
        .request::<_, Value>("link.set", elsewhere)
        .await
        .unwrap_err();
    assert_eq!(e.to_string(), "forbidden: only the moonlet app does that");
    let e = cli
        .request::<_, Value>("link.retry", json!({}))
        .await
        .unwrap_err();
    assert_eq!(e.to_string(), "forbidden: only the moonlet app does that");

    // Nothing changed.
    let info: Value = central.call("link.get", json!({})).await;
    assert_eq!(info["central"], Value::Null, "{info}");
}

#[tokio::test]
async fn only_the_macs_app_starts_or_retries_a_copy() {
    // X60: a copy clones and writes on this Mac, so a paired device or an
    // agent's CLI may only list copies.
    let (central, addr) = central().await;
    let token = pair(&central, &addr, "Alex's MacBook Pro").await;
    let mut device = raw(&addr, &token, "moonlet-app").await;
    let start = json!({ "session": "s1" });
    assert_eq!(
        refused(&ask(&mut device, 1, "sync.start", start.clone()).await).as_deref(),
        Some("forbidden")
    );
    assert_eq!(
        refused(&ask(&mut device, 2, "sync.retry", json!({ "copy": "c1" })).await).as_deref(),
        Some("forbidden")
    );
    let mut cli = Client::connect(&central.socket, "moonlet-cli").await.unwrap();
    let e = cli.request::<_, Value>("sync.start", start).await.unwrap_err();
    assert_eq!(e.to_string(), "forbidden: only the moonlet app does that");
    let e = cli
        .request::<_, Value>("sync.retry", json!({ "copy": "c1" }))
        .await
        .unwrap_err();
    assert_eq!(e.to_string(), "forbidden: only the moonlet app does that");
    let copies: Value = cli.request("sync.list", json!({})).await.unwrap();
    assert_eq!(copies, json!([]));
}

#[tokio::test]
async fn only_the_macs_app_resolves_a_differing_file() {
    // X60: only the Mac's app changes a copy.
    let (central, addr) = central().await;
    let token = pair(&central, &addr, "Alex's MacBook Pro").await;
    let mut device = raw(&addr, &token, "moonlet-app").await;
    let params = json!({ "copy": "c1", "path": "README.md", "keep": "central" });
    assert_eq!(
        refused(&ask(&mut device, 1, "sync.resolve", params.clone()).await).as_deref(),
        Some("forbidden")
    );
    let mut cli = Client::connect(&central.socket, "moonlet-cli").await.unwrap();
    let e = cli.request::<_, Value>("sync.resolve", params).await.unwrap_err();
    assert_eq!(e.to_string(), "forbidden: only the moonlet app does that");
}

#[tokio::test]
async fn only_the_macs_app_moves_a_copys_branch() {
    // X60: only the Mac's app changes a copy.
    let (central, addr) = central().await;
    let token = pair(&central, &addr, "Alex's MacBook Pro").await;
    let mut device = raw(&addr, &token, "moonlet-app").await;
    let params = json!({ "copy": "c1" });
    assert_eq!(
        refused(&ask(&mut device, 1, "sync.use_central_branch", params.clone()).await).as_deref(),
        Some("forbidden")
    );
    let mut cli = Client::connect(&central.socket, "moonlet-cli").await.unwrap();
    let e = cli.request::<_, Value>("sync.use_central_branch", params).await.unwrap_err();
    assert_eq!(e.to_string(), "forbidden: only the moonlet app does that");
}

#[tokio::test]
async fn only_the_macs_app_stops_keeping_a_copy() {
    // X60: only the Mac's app changes a copy.
    let (central, addr) = central().await;
    let token = pair(&central, &addr, "Alex's MacBook Pro").await;
    let mut device = raw(&addr, &token, "moonlet-app").await;
    let params = json!({ "copy": "c1" });
    assert_eq!(
        refused(&ask(&mut device, 1, "sync.stop", params.clone()).await).as_deref(),
        Some("forbidden")
    );
    let mut cli = Client::connect(&central.socket, "moonlet-cli").await.unwrap();
    let e = cli.request::<_, Value>("sync.stop", params).await.unwrap_err();
    assert_eq!(e.to_string(), "forbidden: only the moonlet app does that");
}

#[tokio::test]
async fn one_link_set_says_link_changed_once() {
    let (central, addr) = central().await;
    let worker = linked_worker(&central, &addr).await;
    let mut events = worker.app().await;
    let _: LinkInfo = worker.call("link.set", json!({ "central": null })).await;
    let mut changes = Vec::new();
    let quiet = tokio::time::Instant::now() + Duration::from_millis(700);
    while let Ok(Ok(Some(frame))) = tokio::time::timeout_at(quiet, events.next_frame()).await {
        if let Frame::Json(Message::Event { name, data }) = frame
            && name == "link.changed"
        {
            changes.push(data["state"]["kind"].clone());
        }
    }
    assert_eq!(changes, [json!("off")]);
}

/// On its first link a member trades its paired token for a worker link
/// (X41), whose connection replaces the first one: the app sees the link
/// set (off, as link.set first closes any link), connecting until the
/// trade is done, then connected, once.
#[tokio::test]
async fn a_first_link_says_connecting_until_its_worker_link_is_made_then_connected_once() {
    let (central, addr) = central().await;
    let worker = worker(WORKER_ID, "Alex's MacBook Pro").await;
    let token = pair(&central, &addr, "Alex's MacBook Pro").await;
    let mut events = worker.app().await;
    link(&worker, &addr, &token).await;
    eventually("the worker is listed", || async { workers(&central).await.len() == 1 }).await;
    let mut changes: Vec<Value> = Vec::new();
    let quiet = tokio::time::Instant::now() + Duration::from_millis(700);
    while let Ok(Ok(Some(frame))) = tokio::time::timeout_at(quiet, events.next_frame()).await {
        if let Frame::Json(Message::Event { name, data }) = frame
            && name == "link.changed"
            && changes.last() != Some(&data["state"]["kind"])
        {
            changes.push(data["state"]["kind"].clone());
        }
    }
    assert_eq!(changes, [json!("off"), json!("connecting"), json!("connected")]);
    assert_ne!(link_token(&worker), token);
}

#[tokio::test]
async fn another_paired_device_cannot_take_a_workers_id() {
    let (central, addr) = central().await;
    let mac = pair(&central, &addr, "Alex's MacBook Pro").await;
    let phone = pair(&central, &addr, "Alex's iPhone").await;
    let mut real = raw_linked(&addr, &mac, WORKER_ID, "moonletd-worker").await;
    assert_eq!(
        refused(&ask(&mut real, 1, "worker.register", registration(WORKER_ID, "MacBook Pro")).await),
        None
    );
    let mut impostor = raw_linked(&addr, &phone, WORKER_ID, "moonletd-worker").await;
    assert_eq!(
        refused(&ask(&mut impostor, 1, "worker.register", registration(WORKER_ID, "MacBook Pro")).await)
            .as_deref(),
        Some("forbidden")
    );
    // The real worker keeps its link.
    assert!(ask(&mut real, 2, "worker.list", json!({})).await.is_some());
}

#[tokio::test]
async fn a_mac_removed_and_paired_again_links_with_its_worker_id() {
    let (central, addr) = central().await;
    let first = pair(&central, &addr, "Alex's MacBook Pro").await;
    let mut old = raw_linked(&addr, &first, WORKER_ID, "moonletd-worker").await;
    assert_eq!(
        refused(&ask(&mut old, 1, "worker.register", registration(WORKER_ID, "MacBook Pro")).await),
        None
    );
    let status: moonlet_proto::methods::MobileStatus =
        central.call("mobile.status", json!({})).await;
    let device = status
        .devices
        .iter()
        .find(|d| d.name == "Alex's MacBook Pro")
        .unwrap()
        .id
        .clone();
    let _: Value = central.call("mobile.revoke", json!({ "id": device })).await;

    // The same Mac pairs again: a new device, the same worker id.
    let again = pair(&central, &addr, "Alex's MacBook Pro").await;
    let mut new = raw_linked(&addr, &again, WORKER_ID, "moonletd-worker").await;
    assert_eq!(
        refused(&ask(&mut new, 1, "worker.register", registration(WORKER_ID, "MacBook Pro")).await),
        None
    );
}

#[tokio::test]
async fn a_second_mac_with_the_same_worker_id_says_so_and_waits() {
    let (central, addr) = central().await;
    let _first = linked_worker(&central, &addr).await;
    // A second Mac with this Mac's link.json, as a migration copies it.
    let second = worker(WORKER_ID, "Alex's MacBook Air").await;
    let token = pair(&central, &addr, "Alex's MacBook Air").await;
    link(&second, &addr, &token).await;
    let want = LinkState::Error {
        message: "another Mac links with this worker id".into(),
    };
    eventually("an error", || async { link_state(&second).await == want }).await;
    let names: Vec<_> = workers(&central).await.into_iter().map(|w| w.worker.name).collect();
    assert_eq!(names, ["Alex's MacBook Pro"]);
}

#[tokio::test]
async fn a_mac_that_removed_itself_cannot_register_on_its_closing_connection() {
    let (central, addr) = central().await;
    let token = pair(&central, &addr, "Alex's MacBook Pro").await;
    let mut s = raw(&addr, &token, "moonletd-worker").await;
    assert_eq!(refused(&ask(&mut s, 1, "mobile.unpair", json!({})).await), None);
    assert_eq!(
        refused(&ask(&mut s, 2, "worker.register", registration(WORKER_ID, "MacBook Pro")).await)
            .as_deref(),
        Some("forbidden")
    );
}

#[tokio::test]
async fn a_new_name_reaches_the_central_host_while_linked() {
    let (central, addr) = central().await;
    let worker = linked_worker(&central, &addr).await;
    let _: LinkInfo = worker
        .call("link.set", json!({ "worker": { "name": "Work laptop" } }))
        .await;
    eventually("the new name", || async {
        workers(&central).await.first().map(|w| w.worker.name.clone()) == Some("Work laptop".into())
    })
    .await;
}

#[tokio::test]
async fn a_retry_leaves_a_working_link_alone() {
    let (central, addr) = central().await;
    let worker = linked_worker(&central, &addr).await;
    let since = workers(&central).await[0].connected_since;
    let _: LinkInfo = worker.call("link.retry", json!({})).await;
    tokio::time::sleep(Duration::from_millis(1500)).await;
    let now = workers(&central).await;
    assert_eq!(now.len(), 1);
    assert_eq!(now[0].connected_since, since, "the link was made again");
}

/// Reads until the daemon ends the connection; returns the error it gave.
async fn ended(s: &mut tokio::net::TcpStream) -> Option<String> {
    use moonlet_proto::read_frame;
    let deadline = Instant::now() + Duration::from_secs(5);
    let mut why = None;
    while Instant::now() < deadline {
        match tokio::time::timeout(Duration::from_secs(5), read_frame(s)).await {
            Ok(Ok(Some(Frame::Json(Message::Response { id: 0, error: Some(e), .. })))) => {
                why = Some(e.message)
            }
            Ok(Ok(Some(_))) => {}
            Ok(Ok(None)) | Ok(Err(_)) => return why,
            Err(_) => panic!("the connection stayed open"),
        }
    }
    panic!("the connection stayed open");
}

#[tokio::test]
async fn only_a_worker_sends_packs() {
    use moonlet_proto::write_frame;
    let (central, addr) = central().await;
    let token = pair(&central, &addr, "Alex's MacBook Pro").await;
    let pack = Frame::Pack {
        transfer: 1,
        data: b"PACK".to_vec(),
    };

    // A paired device over the tailnet, as a phone or the app.
    for client in ["moonlet-mobile", "moonlet-app"] {
        let mut s = raw(&addr, &token, client).await;
        write_frame(&mut s, &pack).await.unwrap();
        assert_eq!(
            ended(&mut s).await.as_deref(),
            Some("only a worker sends packs"),
            "{client}"
        );
    }

    // The app and the CLI on the Mac itself.
    for client in ["moonlet-app", "moonlet-cli"] {
        let c = Client::connect(&central.socket, client).await.unwrap();
        let mut s = c.into_stream();
        write_frame(&mut s, &pack).await.unwrap();
        let mut buf = Vec::new();
        let n = tokio::time::timeout(
            Duration::from_secs(5),
            tokio::io::AsyncReadExt::read_to_end(&mut s, &mut buf),
        )
        .await
        .expect("the connection stayed open");
        assert!(n.is_ok(), "{client}");
    }

    // A worker may.
    let mut w = raw_linked(&addr, &token, WORKER_ID, "moonletd-worker").await;
    write_frame(&mut w, &pack).await.unwrap();
    assert_eq!(
        refused(
            &ask(
                &mut w,
                1,
                "worker.register",
                registration(WORKER_ID, "Alex's MacBook Pro")
            )
            .await
        ),
        None
    );
}

/// X61: the remote host `build-box`, a worker that is not linked yet. It is
/// on the tailnet at ::1, so the central host at 127.0.0.1 is not itself.
async fn remote_host() -> (Daemon, String) {
    listening("::1", |home| {
        std::fs::write(
            home.join("link.json"),
            json!({ "central": null, "worker": { "id": WORKER_ID, "name": "build-box", "enabled": false } })
                .to_string(),
        )
        .unwrap();
    })
    .await
}

/// `{name, addrs}` of the central host, as a paired Mac sends it.
fn studio_mini(addr: &str) -> Value {
    json!({ "name": "studio-mini", "addrs": [addr] })
}

fn answer(reply: Option<Message>) -> Value {
    match reply {
        Some(Message::Response {
            result: Some(r),
            error: None,
            ..
        }) => r,
        other => panic!("not an answer: {other:?}"),
    }
}

#[tokio::test]
async fn a_remote_host_pairs_with_the_central_host_and_links_as_a_worker() {
    let (central, central_addr) = central().await;
    let (remote, remote_addr) = remote_host().await;
    // This Mac, paired with the remote host, drives it over the tailnet.
    let token = pair(&remote, &remote_addr, "Alex's MacBook Pro").await;
    let mut mac = raw(&remote_addr, &token, "moonlet-app").await;

    let code: MobilePairing = central.call("mobile.pair_start", json!({ "kind": "desktop" })).await;
    let info = answer(
        ask(
            &mut mac,
            1,
            "link.pair",
            json!({ "central": studio_mini(&central_addr), "code": code.code }),
        )
        .await,
    );
    assert_eq!(
        info["central"],
        json!({ "name": "studio-mini", "addrs": [central_addr] }),
        "{info}"
    );
    assert!(!info.to_string().contains("token"), "{info}");
    let info = answer(ask(&mut mac, 2, "link.set", json!({ "worker": { "enabled": true } })).await);
    assert_eq!(info["worker"]["enabled"], json!(true), "{info}");

    eventually("build-box links", || async {
        workers(&central).await.iter().any(|w| w.worker.name == "build-box")
    })
    .await;
    let st: Value = central.call("mobile.status", json!({})).await;
    assert!(
        st["devices"]
            .as_array()
            .unwrap()
            .iter()
            .any(|d| d["name"] == "build-box" && d["kind"] == "desktop"),
        "{st}"
    );
}

#[tokio::test]
async fn a_paired_mac_sets_the_link_and_a_phone_or_the_cli_cannot() {
    let (central, central_addr) = central().await;
    let (remote, remote_addr) = remote_host().await;
    let code: MobilePairing = central.call("mobile.pair_start", json!({ "kind": "desktop" })).await;
    let pairing = json!({ "central": studio_mini(&central_addr), "code": code.code });
    let enable = json!({ "worker": { "enabled": true } });

    // A paired phone.
    let p: MobilePairing = remote.call("mobile.pair_start", json!({})).await;
    let phone_token = moonlet_link::tailnet::pair(
        std::slice::from_ref(&remote_addr),
        &p.code,
        "Alex's iPhone",
        DeviceKind::Phone,
    )
    .await
    .unwrap()
    .token;
    let mut phone = raw(&remote_addr, &phone_token, "moonlet-mobile").await;
    // Even with params that do not parse, the answer is no.
    let garbled = json!({ "worker": 5 });
    for (id, method, params) in [
        (1, "link.set", &enable),
        (2, "link.retry", &json!({})),
        (3, "link.pair", &pairing),
        (4, "link.set", &garbled),
    ] {
        assert_eq!(
            refused(&ask(&mut phone, id, method, params.clone()).await).as_deref(),
            Some("forbidden"),
            "{method}"
        );
    }

    // An agent's `moonlet` CLI on the remote host itself.
    let mut cli = Client::connect(&remote.socket, "moonlet-cli").await.unwrap();
    for (method, params) in [("link.set", &enable), ("link.retry", &json!({})), ("link.pair", &pairing)] {
        let e = cli.request::<_, Value>(method, params.clone()).await.unwrap_err();
        assert_eq!(e.to_string(), "forbidden: only the moonlet app does that", "{method}");
    }
    let info: Value = remote.call("link.get", json!({})).await;
    assert_eq!(info["central"], Value::Null, "{info}");
    assert_eq!(info["worker"]["enabled"], json!(false), "{info}");

    // A paired Mac.
    let token = pair(&remote, &remote_addr, "Alex's MacBook Pro").await;
    let mut mac = raw(&remote_addr, &token, "moonlet-app").await;
    answer(ask(&mut mac, 1, "link.pair", pairing.clone()).await);
    let info = answer(ask(&mut mac, 2, "link.set", enable.clone()).await);
    assert_eq!(info["worker"]["enabled"], json!(true), "{info}");
    answer(ask(&mut mac, 3, "link.retry", json!({})).await);
}

#[tokio::test]
async fn a_wrong_code_leaves_the_link_as_it_was() {
    let (_central, central_addr) = central().await;
    let (remote, remote_addr) = remote_host().await;
    let token = pair(&remote, &remote_addr, "Alex's MacBook Pro").await;
    let mut mac = raw(&remote_addr, &token, "moonlet-app").await;

    let reply = ask(
        &mut mac,
        1,
        "link.pair",
        json!({ "central": studio_mini(&central_addr), "code": "0000000000" }),
    )
    .await;
    let Some(Message::Response { error: Some(e), .. }) = reply else {
        panic!("a wrong code paired: {reply:?}")
    };
    assert_eq!(e.code, "pair_failed");
    assert_eq!(e.message, "The code was not accepted. Start pairing again on studio-mini.");
    let info: Value = remote.call("link.get", json!({})).await;
    assert_eq!(info["central"], Value::Null, "{info}");
}

#[tokio::test]
async fn link_pair_refuses_a_bad_central_before_pairing() {
    let (remote, remote_addr) = remote_host().await;
    let token = pair(&remote, &remote_addr, "Alex's MacBook Pro").await;
    let mut mac = raw(&remote_addr, &token, "moonlet-app").await;
    // Nothing listens at 127.0.0.1:9: a refusal before pairing is the only
    // way to get these messages.
    for (id, central, message) in [
        (1, json!({ "name": "", "addrs": ["127.0.0.1:9"] }), "\"\" is not a name"),
        (2, json!({ "name": "studio-mini", "addrs": [] }), "the central host has no address"),
        (3, json!({ "name": "studio-mini", "addrs": ["studio-mini"] }), "studio-mini is not an ip:port address"),
        (4, json!({ "name": "studio-mini", "addrs": [remote_addr] }), "this Mac is the central host"),
    ] {
        let reply = ask(&mut mac, id, "link.pair", json!({ "central": central, "code": "7KQ2MX9PDA" })).await;
        let Some(Message::Response { error: Some(e), .. }) = reply else {
            panic!("{central} was accepted: {reply:?}")
        };
        assert_eq!((e.code.as_str(), e.message.as_str()), ("invalid_params", message), "{central}");
    }
    let info: Value = remote.call("link.get", json!({})).await;
    assert_eq!(info["central"], Value::Null, "{info}");
}

/// A central host that pairs anyone, but only once `go` fires: a pairing
/// that is slow to answer. Returns its address and whether it was reached.
async fn slow_central(go: tokio::sync::oneshot::Receiver<()>) -> (String, tokio::sync::oneshot::Receiver<()>) {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap().to_string();
    let (reached_tx, reached) = tokio::sync::oneshot::channel();
    tokio::spawn(async move {
        let (mut s, _) = listener.accept().await.unwrap();
        let _ = moonlet_proto::read_frame(&mut s).await;
        let _ = reached_tx.send(());
        let _ = go.await;
        let authed = Message::Authed {
            device_id: "d1".into(),
            token: Some("cd".repeat(32)),
            protocol: Some(moonlet_proto::PROTOCOL_VERSION),
            daemon_version: Some("0.1.29".into()),
            host: Some("studio-mini".into()),
            os: Some("macos".into()),
        };
        let _ = moonlet_proto::write_frame(&mut s, &Frame::Json(authed)).await;
        tokio::time::sleep(Duration::from_secs(30)).await;
    });
    (addr, reached)
}

#[tokio::test]
async fn a_pairing_that_ends_after_the_central_host_changed_does_not_undo_the_change() {
    let (remote, remote_addr) = remote_host().await;
    let token = pair(&remote, &remote_addr, "Alex's MacBook Pro").await;
    let mut mac = raw(&remote_addr, &token, "moonlet-app").await;
    let (go, wait) = tokio::sync::oneshot::channel();
    let (slow_addr, reached) = slow_central(wait).await;

    let pairing = tokio::spawn(async move {
        ask(
            &mut mac,
            1,
            "link.pair",
            json!({ "central": studio_mini(&slow_addr), "code": "7KQ2MX9PDA" }),
        )
        .await
    });
    reached.await.unwrap();
    // Meanwhile, the remote host's own app picks another central host.
    let _: Value = remote
        .call(
            "link.set",
            json!({ "central": { "name": "other-mini", "addrs": ["127.0.0.1:9"], "token": "ab".repeat(32) } }),
        )
        .await;
    go.send(()).unwrap();

    let reply = pairing.await.unwrap();
    let Some(Message::Response { error: Some(e), .. }) = reply else {
        panic!("the late pairing was saved: {reply:?}")
    };
    assert_eq!(
        (e.code.as_str(), e.message.as_str()),
        ("conflict", "The central host changed while pairing with studio-mini. Pair again.")
    );
    let info: Value = remote.call("link.get", json!({})).await;
    assert_eq!(info["central"]["name"], json!("other-mini"), "{info}");
}

#[tokio::test]
async fn a_pairing_that_cannot_be_saved_says_how_to_undo_it() {
    let (central, central_addr) = central().await;
    let (remote, remote_addr) = remote_host().await;
    let token = pair(&remote, &remote_addr, "Alex's MacBook Pro").await;
    let mut mac = raw(&remote_addr, &token, "moonlet-app").await;
    // A folder in `link.json`'s place: nothing can be renamed over it.
    let file = remote.home.path().join("link.json");
    let _ = std::fs::remove_file(&file);
    std::fs::create_dir(&file).unwrap();

    let code: MobilePairing = central.call("mobile.pair_start", json!({ "kind": "desktop" })).await;
    let reply = ask(
        &mut mac,
        1,
        "link.pair",
        json!({ "central": studio_mini(&central_addr), "code": code.code }),
    )
    .await;
    let Some(Message::Response { error: Some(e), .. }) = reply else {
        panic!("an unsaved pairing worked: {reply:?}")
    };
    assert_eq!(e.code, "pair_unsaved");
    assert!(
        e.message.starts_with("Paired with studio-mini, but could not save it. Remove build-box on studio-mini and pair again: "),
        "{}",
        e.message
    );
    let info: Value = remote.call("link.get", json!({})).await;
    assert_eq!(info["central"], Value::Null, "{info}");
}

/// X62: a worker's slots, how many routed commands it runs at once.
#[tokio::test]
async fn slots_default_to_two_and_link_set_changes_them() {
    let (central, addr) = central().await;
    let worker = worker(WORKER_ID, "Alex's MacBook Pro").await;
    let got: Value = worker.call("link.get", json!({})).await;
    assert_eq!(got["worker"]["slots"], json!(2), "{got}");
    let token = pair(&central, &addr, "Alex's MacBook Pro").await;
    link(&worker, &addr, &token).await;
    eventually("the worker is listed with 2 slots", || async {
        workers(&central).await.first().is_some_and(|w| w.worker.slots == 2)
    })
    .await;

    let set: Value = worker
        .call("link.set", json!({ "worker": { "slots": 1 } }))
        .await;
    assert_eq!(set["worker"]["slots"], json!(1));
    // The central host learns it while linked.
    eventually("the central host sees 1 slot", || async {
        workers(&central).await.first().is_some_and(|w| w.worker.slots == 1)
    })
    .await;
    for bad in [0, 65] {
        let e = worker
            .app()
            .await
            .request::<_, Value>("link.set", json!({ "worker": { "slots": bad } }))
            .await
            .unwrap_err();
        assert_eq!(e.to_string(), "invalid_params: slots must be from 1 to 64", "{bad}");
    }
}

/// X62: the central host knows each worker's load from its pings.
#[tokio::test]
async fn a_worker_reports_its_load_with_each_ping() {
    let (central, addr) = central().await;
    let home = tempfile::tempdir().unwrap();
    std::fs::write(
        home.path().join("link.json"),
        json!({ "central": null, "worker": { "id": WORKER_ID, "name": "Alex's MacBook Pro", "enabled": false } })
            .to_string(),
    )
    .unwrap();
    let worker = Daemon::start(
        home,
        &[("MOONLET_MOBILE_ADDRS", "127.0.0.2"), ("MOONLET_TEST_LOAD", "7.2")],
    )
    .await;
    let token = pair(&central, &addr, "Alex's MacBook Pro").await;
    link(&worker, &addr, &token).await;
    eventually("the worker is listed with its load", || async {
        workers(&central).await.first().is_some_and(|w| w.load == Some(7.2))
    })
    .await;
    // A change of slots keeps what the pings measured.
    let _: Value = worker
        .call("link.set", json!({ "worker": { "slots": 3 } }))
        .await;
    eventually("the central host sees 3 slots", || async {
        workers(&central)
            .await
            .first()
            .is_some_and(|w| w.worker.slots == 3)
    })
    .await;
    assert_eq!(workers(&central).await[0].load, Some(7.2));
}

/// X62: slots that `link.json` gives outside 1 to 64 read as the default.
#[tokio::test]
async fn slots_out_of_range_in_link_json_read_as_two() {
    for bad in [0, 1000] {
        let home = tempfile::tempdir().unwrap();
        std::fs::write(
            home.path().join("link.json"),
            json!({ "central": null, "worker": { "id": WORKER_ID, "name": "Alex's MacBook Pro", "enabled": false, "slots": bad } })
                .to_string(),
        )
        .unwrap();
        let worker = Daemon::start(home, &[("MOONLET_MOBILE_ADDRS", "127.0.0.2")]).await;
        let got: Value = worker.call("link.get", json!({})).await;
        assert_eq!(got["worker"]["slots"], json!(2), "{bad}: {got}");
    }
}

/// The token `worker` keeps in its `link.json` for its central host.
fn link_token(worker: &Daemon) -> String {
    let file = std::fs::read(worker.home.path().join("link.json")).unwrap();
    let file: Value = serde_json::from_slice(&file).unwrap();
    file["central"]["token"].as_str().unwrap().to_string()
}

/// Whether `token` still authenticates with the tailnet listener at `addr`.
async fn authenticates(addr: &str, token: &str) -> bool {
    authenticates_to(addr, token, None).await
}

/// Whether `token` authenticates at `addr`, asking for SSH host `route`.
async fn authenticates_to(addr: &str, token: &str, route: Option<&str>) -> bool {
    use moonlet_proto::{read_frame, write_frame};
    let mut s = tokio::net::TcpStream::connect(addr).await.unwrap();
    let auth = Message::Auth {
        token: Some(token.into()),
        pair: None,
        device: None,
        route: route.map(String::from),
        kind: None,
    };
    write_frame(&mut s, &Frame::Json(auth)).await.unwrap();
    matches!(
        tokio::time::timeout(Duration::from_secs(5), read_frame(&mut s)).await,
        Ok(Ok(Some(Frame::Json(Message::Authed { .. }))))
    )
}

/// What the app's methods answer on a connection made with `token`, saying
/// it is `client`: an error code, or "ok".
async fn app_methods(addr: &str, token: &str, client: &str) -> Vec<(String, String)> {
    let asks = [
        ("terminal.create", json!({ "cwd": "/", "command": ["true"] })),
        ("terminal.attach", json!({ "id": 1 })),
        ("fs.read", json!({ "path": "/etc/hosts" })),
        ("cloud.set", json!({ "idle_minutes": 5 })),
        ("heavy.approve", json!({ "project": "/tmp/shop", "commands": ["make"], "env": [] })),
        // Older than this build: never an update on a host that lets it.
        ("daemon.update", json!({ "version": "0.0.1" })),
    ];
    let mut s = raw(addr, token, client).await;
    let mut out = Vec::new();
    for (i, (method, params)) in asks.into_iter().enumerate() {
        let got = match ask(&mut s, i as u64 + 1, method, params).await {
            Some(Message::Response { error: Some(e), .. }) => e.code,
            Some(Message::Response { .. }) => "ok".into(),
            other => panic!("{method}: no answer: {other:?}"),
        };
        out.push((method.to_string(), got));
    }
    out
}

/// The member registered with `token` as a build from before worker links
/// did, and went away: the central host keeps its worker id for that token.
/// The central host must take worker ids first come
/// ([`central_first_come`]), as one from before this change does.
async fn registered_before(central: &Daemon, addr: &str, token: &str) {
    let mut s = raw(addr, token, "moonletd-worker").await;
    let reply = ask(&mut s, 1, "worker.register", registration(WORKER_ID, "Alex's MacBook Pro")).await;
    assert!(matches!(reply, Some(Message::Response { error: None, .. })), "{reply:?}");
    drop(s);
    eventually("the old link is gone", || async { workers(central).await.is_empty() }).await;
}

/// A member's link credential reaches only a member's work on its central
/// host: none of the app's methods, whatever client name it says.
#[tokio::test]
async fn a_members_link_credential_is_refused_the_apps_methods_whatever_it_says_it_is() {
    // The app on the central host has an SSH host a phone may route to (X39).
    let (central, addr) = listening("127.0.0.1", |home| {
        std::fs::write(home.join("app-hosts.json"), r#"{ "remotes": ["devbox"] }"#).unwrap();
    })
    .await;
    let worker = linked_worker(&central, &addr).await;
    let token = link_token(&worker);
    for client in ["moonlet-app", "moonletd-worker", "moonlet-mobile"] {
        let got = app_methods(&addr, &token, client).await;
        let forbidden: Vec<(String, String)> = got
            .iter()
            .map(|(m, _)| (m.clone(), "forbidden".to_string()))
            .collect();
        assert_eq!(got, forbidden, "{client}");
    }
    // Nor the team's wiki, the app's and the phone's to read (X142).
    let mut s = raw(&addr, &token, "moonletd-worker").await;
    let wiki = [
        ("team.wiki", json!({ "workspace": "w1" })),
        ("team.wiki_read", json!({ "workspace": "w1", "path": "index.md" })),
        ("team.wiki_search", json!({ "workspace": "w1", "query": "naming" })),
    ];
    for (id, (method, params)) in (1..).zip(wiki) {
        let Some(Message::Response { error: Some(e), .. }) = ask(&mut s, id, method, params).await else { panic!("{method}: no refusal") };
        assert_eq!(e.code, "forbidden", "{method}");
    }
    // Nor in place of hello (X69).
    let e = moonlet_link::tailnet::update(std::slice::from_ref(&addr), &token, "0.0.1")
        .await
        .unwrap_err();
    assert_eq!(e.code, "forbidden");
    // Nor a restart (X120).
    let e = moonlet_link::tailnet::restart(std::slice::from_ref(&addr), &token).await.unwrap_err();
    assert_eq!((e.code.as_str(), e.message.as_str()), ("forbidden", "restart moonletd from the app"));
    let mut s = raw(&addr, &token, "moonlet-app").await;
    let Some(Message::Response { error: Some(e), .. }) = ask(&mut s, 1, "daemon.restart", json!({})).await else { panic!("no refusal") };
    assert_eq!(e.code, "forbidden");
    // Nor piped to an SSH host's daemon, which would take it for the app.
    assert!(!authenticates_to(&addr, &token, Some("devbox")).await);
    // The link itself still does its work.
    let info: LinkInfo = worker.call("link.get", json!({})).await;
    assert!(matches!(info.state, LinkState::Connected { .. }), "{:?}", info.state);
    assert_eq!(workers(&central).await.len(), 1);
}

/// A member linked before worker-link credentials, with a token from
/// pairing, moves to one by itself: the old token stops working at all,
/// and the user pairs nothing again.
#[tokio::test]
async fn a_link_made_with_a_paired_macs_token_moves_to_a_worker_credential_by_itself() {
    let (central, addr) = central_first_come().await;
    let worker = worker(WORKER_ID, "Alex's MacBook Pro").await;
    let paired = pair(&central, &addr, "Alex's MacBook Pro").await;
    registered_before(&central, &addr, &paired).await;
    link(&worker, &addr, &paired).await;
    eventually("the link has a credential of its own", || async {
        link_token(&worker) != paired
    })
    .await;
    eventually("the worker is listed", || async { workers(&central).await.len() == 1 }).await;
    assert_eq!(workers(&central).await[0].worker.id, "7d3f1c2a-5b8e-4e61-9a0f-2c4d6e8b1f37");
    assert!(!authenticates(&addr, &paired).await, "the old token still works");
    // One device for the Mac on the central host, as before.
    let status: moonlet_proto::methods::MobileStatus = central.call("mobile.status", json!({})).await;
    let names: Vec<&str> = status.devices.iter().map(|d| d.name.as_str()).collect();
    assert_eq!(names, ["Alex's MacBook Pro"]);
    // It stays linked across a restart of the member, with its new token.
    let mut worker = worker;
    worker.restart().await;
    let moved = link_token(&worker);
    eventually("linked again", || async {
        matches!(link_state(&worker).await, LinkState::Connected { .. })
    })
    .await;
    eventually("listed again", || async { workers(&central).await.len() == 1 }).await;
    assert_eq!(workers(&central).await[0].worker.id, "7d3f1c2a-5b8e-4e61-9a0f-2c4d6e8b1f37");
    assert_eq!(link_token(&worker), moved, "it moved twice");
}

/// The app on the same Mac handed its own token to the link (X41): the
/// link gets a credential of its own, and the app keeps its token and what
/// it may do with it.
#[tokio::test]
async fn a_link_set_with_the_apps_own_token_leaves_the_app_its_token() {
    let (central, addr) = central_first_come().await;
    let worker = worker(WORKER_ID, "Alex's MacBook Pro").await;
    let apps = pair(&central, &addr, "Alex's MacBook Pro").await;
    keep_in_app_hosts(worker.home.path(), &addr, &apps);
    registered_before(&central, &addr, &apps).await;
    link(&worker, &addr, &apps).await;
    eventually("the link has a credential of its own", || async {
        link_token(&worker) != apps
    })
    .await;
    eventually("the worker is listed", || async { workers(&central).await.len() == 1 }).await;
    let link = link_token(&worker);
    // What a paired Mac's app got before this change (captured on main).
    let app = app_methods(&addr, &apps, "moonlet-app").await;
    let before: Vec<(String, String)> = [
        ("terminal.create", "ok"),
        ("terminal.attach", "ok"),
        ("fs.read", "ok"),
        ("cloud.set", "ok"),
        ("heavy.approve", "not_found"),
        ("daemon.update", "not_newer"),
    ]
    .into_iter()
    .map(|(m, got)| (m.to_string(), got.to_string()))
    .collect();
    assert_eq!(app, before);
    let linked = app_methods(&addr, &link, "moonlet-app").await;
    assert!(linked.iter().all(|(_, got)| got == "forbidden"), "{linked:?}");
}

/// The app keeps its token in the Keychain, and its host list only the
/// token's hash: the daemon still sees that the token it was handed is the
/// app's, and leaves it working.
#[tokio::test]
async fn a_link_set_with_the_apps_token_kept_in_the_keychain_leaves_the_app_its_token() {
    let (central, addr) = central().await;
    let worker = worker(WORKER_ID, "Alex's MacBook Pro").await;
    let apps = pair(&central, &addr, "Alex's MacBook Pro").await;
    keep_in_app_hosts_without_the_token(worker.home.path(), &addr, &apps);
    link(&worker, &addr, &apps).await;
    eventually("the link has a credential of its own", || async {
        link_token(&worker) != apps
    })
    .await;
    eventually("the worker is listed", || async { workers(&central).await.len() == 1 }).await;
    // The trade is done; give a replaced token time to be removed.
    tokio::time::sleep(Duration::from_millis(500)).await;
    assert!(authenticates(&addr, &apps).await, "the app's token stopped working");
}

/// The app's host list holds the hash of a token of its own, not the one
/// the link was set with: that one is the link's alone and is replaced.
#[tokio::test]
async fn a_link_whose_token_the_apps_hash_does_not_match_replaces_it() {
    let (central, addr) = central().await;
    let worker = worker(WORKER_ID, "Alex's MacBook Pro").await;
    let paired = pair(&central, &addr, "Alex's MacBook Pro").await;
    let apps = pair(&central, &addr, "Alex's MacBook Pro").await;
    keep_in_app_hosts_without_the_token(worker.home.path(), &addr, &apps);
    link(&worker, &addr, &paired).await;
    eventually("the paired token is gone", || async { !authenticates(&addr, &paired).await }).await;
    assert!(authenticates(&addr, &apps).await, "the app's token stopped working");
}

/// A central host from before worker links does not know
/// `worker.credential`: the member keeps linking with its paired token,
/// and asks again once the central host has updated.
#[tokio::test]
async fn a_member_keeps_its_paired_token_with_a_central_host_from_before_worker_links() {
    let (mut central, addr) = listening("127.0.0.1", |_| {}).await;
    central.stop();
    central.env.push(("MOONLET_TEST_BEFORE_WORKER_LINKS".into(), "1".into()));
    central.restart().await;
    let worker = worker(WORKER_ID, "Alex's MacBook Pro").await;
    let paired = pair(&central, &addr, "Alex's MacBook Pro").await;
    link(&worker, &addr, &paired).await;
    eventually("the worker is listed", || async { workers(&central).await.len() == 1 }).await;
    assert_eq!(link_token(&worker), paired);

    // The central host updates: the member moves on its next link.
    central.stop();
    central.env.retain(|(k, _)| k != "MOONLET_TEST_BEFORE_WORKER_LINKS");
    central.restart().await;
    eventually("the link has a credential of its own", || async {
        link_token(&worker) != paired
    })
    .await;
    eventually("listed again", || async { workers(&central).await.len() == 1 }).await;
    assert!(!authenticates(&addr, &paired).await, "the old token still works");
}

/// A host list of the app's that is there but cannot be read may hold the
/// token: the link gets a token of its own beside it, made for its worker
/// id, and the app's keeps working (X142 6c-register).
#[tokio::test]
async fn a_link_gets_its_own_token_beside_the_apps_while_its_host_list_cannot_be_read() {
    let (central, addr) = central().await;
    let worker = worker(WORKER_ID, "Alex's MacBook Pro").await;
    let token = pair(&central, &addr, "Alex's MacBook Pro").await;
    std::fs::write(worker.home.path().join("app-hosts.json"), "{ not json").unwrap();
    link(&worker, &addr, &token).await;
    eventually("the worker is listed", || async { workers(&central).await.len() == 1 }).await;
    assert_eq!(workers(&central).await[0].worker.id, "7d3f1c2a-5b8e-4e61-9a0f-2c4d6e8b1f37");
    assert_ne!(link_token(&worker), token);
    assert!(authenticates(&addr, &token).await, "the app's token stopped working");
}

/// While a member trades its token for a worker link, its worker id stays
/// its own: another paired Mac cannot take it between the old token's
/// removal and the new link's registration.
#[tokio::test]
async fn a_worker_id_stays_the_members_while_its_link_moves() {
    let (central, addr) = central_first_come().await;
    let paired = pair(&central, &addr, "Alex's MacBook Pro").await;
    registered_before(&central, &addr, &paired).await;
    let home = tempfile::tempdir().unwrap();
    std::fs::write(
        home.path().join("link.json"),
        json!({ "central": null, "worker": { "id": WORKER_ID, "name": "Alex's MacBook Pro", "enabled": false } })
            .to_string(),
    )
    .unwrap();
    // A slow registration holds the moved link back from registering.
    let worker = Daemon::start(
        home,
        &[("MOONLET_MOBILE_ADDRS", "127.0.0.2"), ("MOONLET_TEST_REGISTER_DELAY_MS", "3000")],
    )
    .await;
    link(&worker, &addr, &paired).await;
    eventually("the old token is gone", || async { !authenticates(&addr, &paired).await }).await;
    assert!(workers(&central).await.is_empty(), "registered before the test could try");

    let other = pair(&central, &addr, "Sam's MacBook Air").await;
    let mut s = raw(&addr, &other, "moonletd-worker").await;
    let taken = ask(&mut s, 1, "worker.register", registration(WORKER_ID, "Sam's MacBook Air")).await;
    assert_eq!(refused(&taken).as_deref(), Some("forbidden"));
    drop(s);
    eventually("the member is listed", || async {
        workers(&central).await.iter().any(|w| w.worker.name == "Alex's MacBook Pro")
    })
    .await;
}

#[tokio::test]
async fn a_worker_whose_address_is_no_device_of_the_tailnet_never_links() {
    let (mut central, addr) = central().await;
    let token = pair(&central, &addr, "build-box").await;
    // Seen from the central host, the worker now connects from an address in
    // 100.64.0.0/10 that is no device of its tailnet.
    central.env.push(("MOONLET_TEST_PEER_ADDR".into(), "100.100.20.30".into()));
    central.restart().await;
    eventually("the restarted central host listens", || async {
        let st: Value = central.call("mobile.status", json!({})).await;
        st["listening"].as_array().is_some_and(|l| l.contains(&json!(addr)))
    })
    .await;
    let worker = worker("w-off-tailnet", "build-box").await;
    link(&worker, &addr, &token).await;
    tokio::time::sleep(Duration::from_secs(3)).await;
    assert!(workers(&central).await.is_empty());
    let state = link_state(&worker).await;
    assert!(!matches!(state, LinkState::Connected { .. }), "{state:?}");
}
