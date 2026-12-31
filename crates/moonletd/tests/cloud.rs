//! X63 end to end: cloud workers' settings, machines made with the fake
//! provider, idle time, limits and the sweep. Needs `moonletd` built
//! (`cargo test --workspace`).

mod common;
use common::logs::KeepLogs;

use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::time::Duration;

use moonlet_core::client::{Client, wait_for_socket};
use moonlet_proto::methods::{DeviceKind, MobilePairing};
use moonlet_proto::{Frame, Message};
use serde_json::{Value, json};

struct Daemon {
    home: tempfile::TempDir,
    socket: PathBuf,
    env: Vec<(String, String)>,
    child: Child,
}

impl Daemon {
    async fn start(home: tempfile::TempDir, env: &[(&str, &str)]) -> Daemon {
        let socket = home.path().join("run").join("d.sock");
        let child = spawn(home.path(), &socket, env).await;
        Daemon {
            home,
            socket,
            env: env
                .iter()
                .map(|(k, v)| (k.to_string(), v.to_string()))
                .collect(),
            child,
        }
    }

    /// Stops the daemon; [`Self::restart`] starts it again.
    fn stop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }

    async fn restart(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
        let env: Vec<(&str, &str)> = self
            .env
            .iter()
            .map(|(k, v)| (k.as_str(), v.as_str()))
            .collect();
        self.child = spawn(self.home.path(), &self.socket, &env).await;
    }

    async fn app(&self) -> Client {
        Client::connect_app(&self.socket, self.home.path()).await.unwrap()
    }

    async fn call<T: serde::de::DeserializeOwned>(&self, method: &str, params: Value) -> T {
        self.app().await.request(method, params).await.unwrap()
    }

    async fn fails(&self, method: &str, params: Value) -> String {
        let e = self
            .app()
            .await
            .request::<_, Value>(method, params)
            .await
            .unwrap_err();
        e.to_string()
    }
}

impl Drop for Daemon {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

async fn spawn(home: &Path, socket: &Path, env: &[(&str, &str)]) -> Child {
    let child = Command::new(env!("CARGO_BIN_EXE_moonletd"))
        .arg("daemon")
        .env("MOONLET_TEST_APP_EXE", std::env::current_exe().unwrap())
        .env("MOONLET_EXIT_WITH", std::process::id().to_string())
        .env("MOONLET_HOME", home)
        .env("MOONLET_SOCK", socket)
        .env("CLAUDE_CONFIG_DIR", home.join("claude"))
        .envs(env.iter().copied())
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .keep_logs(home)
        .spawn()
        .unwrap();
    wait_for_socket(&socket.to_path_buf(), Duration::from_secs(15))
        .await
        .unwrap();
    child
}

/// A central host listening on the loopback for paired devices.
async fn listening() -> (Daemon, String) {
    let home = tempfile::tempdir().unwrap();
    let port = std::net::TcpListener::bind("127.0.0.1:0")
        .unwrap()
        .local_addr()
        .unwrap()
        .port();
    std::fs::write(
        home.path().join("mobile.json"),
        format!(r#"{{ "enabled": true, "port": {port} }}"#),
    )
    .unwrap();
    let d = Daemon::start(home, &[("MOONLET_MOBILE_ADDRS", "127.0.0.1")]).await;
    let addr = format!("127.0.0.1:{port}");
    for _ in 0..100 {
        let st: Value = d.call("mobile.status", json!({})).await;
        if st["listening"]
            .as_array()
            .is_some_and(|l| l.contains(&json!(addr)))
        {
            return (d, addr);
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    panic!("never listened on {addr}");
}

async fn pair(d: &Daemon, addr: &str, device: &str, kind: DeviceKind) -> String {
    let p: MobilePairing = d.call("mobile.pair_start", json!({ "kind": kind })).await;
    moonlet_link::tailnet::pair(&[addr.to_string()], &p.code, device, kind)
        .await
        .unwrap()
        .token
}

/// The error code a paired device gets for `method`, or None.
async fn as_device(addr: &str, token: &str, method: &str, params: Value) -> Option<String> {
    as_device_client(addr, token, "moonlet-app", method, params).await
}

/// [`as_device`], as connection `client`.
async fn as_device_client(
    addr: &str,
    token: &str,
    client: &str,
    method: &str,
    params: Value,
) -> Option<String> {
    use moonlet_proto::{read_frame, write_frame};
    let mut s = tokio::net::TcpStream::connect(addr).await.unwrap();
    let auth = Message::Auth {
        token: Some(token.into()),
        pair: None,
        device: None,
        route: None,
        kind: None,
    };
    write_frame(&mut s, &Frame::Json(auth)).await.unwrap();
    read_frame(&mut s).await.unwrap();
    let hello = Message::Hello {
        protocol: moonlet_proto::PROTOCOL_VERSION,
        client: client.into(),
        app_token: None,
    };
    write_frame(&mut s, &Frame::Json(hello)).await.unwrap();
    read_frame(&mut s).await.unwrap();
    let req = Message::Request {
        id: 7,
        method: method.into(),
        params,
    };
    write_frame(&mut s, &Frame::Json(req)).await.unwrap();
    loop {
        let frame = tokio::time::timeout(Duration::from_secs(10), read_frame(&mut s))
            .await
            .expect("no reply")
            .unwrap();
        if let Some(Frame::Json(Message::Response { id: 7, error, .. })) = frame {
            return error.map(|e| e.code);
        }
    }
}

fn settings() -> Value {
    json!({
        "providers": { "hetzner": { "token": "hc-secret-token" } },
        "tailscale": { "client_id": "kQ7cLient1CNTRL", "client_secret": "tskey-client-secret", "tag": "tag:moonlet-worker" },
        "idle_minutes": 15,
        "max_machines": 2,
        "max_hours_month": 40
    })
}

#[tokio::test]
async fn cloud_get_names_where_machines_reach_the_central_host() {
    // A paired Mac may not ask mobile.status, and its policy snippet needs the address.
    let c = cloud().await;
    let info: Value = c.d.call("cloud.get", json!({})).await;
    assert_eq!(info["listening"], json!([c.addr]));
    // The port also while tailnet connections are off, for the policy to name.
    let port: u16 = c.addr.rsplit(':').next().unwrap().parse().unwrap();
    assert_eq!(info["port"], json!(port));
    // Saving answers the same, so the page keeps the address.
    let saved: Value = c.d.call("cloud.set", json!({ "idle_minutes": 20 })).await;
    assert_eq!(saved["listening"], json!([c.addr]));
    assert_eq!(saved["port"], json!(port));
}

#[tokio::test]
async fn cloud_get_returns_no_secrets() {
    let d = Daemon::start(tempfile::tempdir().unwrap(), &[]).await;
    let _: Value = d.call("cloud.set", settings()).await;
    let got: Value = d.call("cloud.get", json!({})).await;
    assert_eq!(
        got["providers"],
        json!({ "hetzner": { "has_token": true } })
    );
    assert_eq!(
        got["tailscale"],
        json!({ "mode": "oauth", "client_id": "kQ7cLient1CNTRL", "has_client_secret": true, "has_auth_key": false, "tag": "tag:moonlet-worker" })
    );
    assert_eq!(
        (
            got["idle_minutes"].clone(),
            got["max_machines"].clone(),
            got["max_hours_month"].clone()
        ),
        (json!(15), json!(2), json!(40))
    );
    let text = got.to_string();
    assert!(
        !text.contains("hc-secret-token") && !text.contains("tskey-client-secret"),
        "{text}"
    );
    // Kept for the central host alone.
    let file = d.home.path().join("cloud.json");
    use std::os::unix::fs::PermissionsExt;
    assert_eq!(
        std::fs::metadata(&file).unwrap().permissions().mode() & 0o777,
        0o600
    );
    assert!(
        std::fs::read_to_string(&file)
            .unwrap()
            .contains("hc-secret-token")
    );
    // A field left out keeps its value; Hetzner is the provider on offer.
    let _: Value = d.call("cloud.set", json!({ "idle_minutes": 0 })).await;
    let got: Value = d.call("cloud.get", json!({})).await;
    assert_eq!(got["idle_minutes"], json!(0));
    assert_eq!(got["providers"]["hetzner"]["has_token"], json!(true));
    assert_eq!(got["kinds"][0]["id"], json!("hetzner"));
    assert_eq!(got["kinds"][0]["fields"][0]["secret"], json!(true));
    assert_eq!(
        d.fails("cloud.set", json!({ "idle_minutes": 1441 })).await,
        "invalid_params: the idle time is from 0 to 1440 minutes"
    );
}

/// The join code and name in machine `dir`'s first-boot script.
fn join_of(dir: &Path) -> Option<(String, String)> {
    let script = std::fs::read_to_string(dir.join("user_data")).ok()?;
    let line = script.lines().find(|l| l.contains("moonletd join"))?;
    let mut parts = line.split("'\\''").skip(1).step_by(2);
    let (_, code, name) = (parts.next()?, parts.next()?, parts.next()?);
    Some((code.to_string(), name.to_string()))
}

/// Whether join code `code` pairs as `name` with the central host at `addr`.
async fn joins(addr: &str, code: &str, name: &str) -> bool {
    use moonlet_proto::{read_frame, write_frame};
    let mut s = tokio::net::TcpStream::connect(addr).await.unwrap();
    let auth = Message::Auth {
        token: None,
        pair: Some(code.into()),
        device: Some(name.into()),
        route: None,
        kind: None,
    };
    write_frame(&mut s, &Frame::Json(auth)).await.unwrap();
    matches!(
        read_frame(&mut s).await,
        Ok(Some(Frame::Json(Message::Authed { .. })))
    )
}

/// A machine that never joins on its own, and its join code and name.
async fn unjoined(c: &Cloud) -> (Value, String, String) {
    c.steer("no-join", "");
    let m = c.up().await;
    for _ in 0..50 {
        if let Some((code, name)) = c.fake_dirs().first().and_then(|d| join_of(d)) {
            return (m, code, name);
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    panic!("no join line");
}

#[tokio::test]
async fn a_removed_machines_join_code_no_longer_pairs() {
    let c = cloud().await;
    let (m, code, name) = unjoined(&c).await;
    let _: Value = c.d.call("cloud.down", json!({ "machine": m["id"] })).await;
    c.until(m["id"].as_str().unwrap(), "removed").await;
    assert!(!joins(&c.addr, &code, &name).await);
}

#[tokio::test]
async fn a_machine_joins_after_the_central_host_restarts() {
    let mut c = cloud().await;
    let (_, code, name) = unjoined(&c).await;
    c.d.restart().await;
    // The listener comes back with the daemon.
    let mut ok = false;
    for _ in 0..50 {
        if tokio::net::TcpStream::connect(&c.addr).await.is_ok() {
            ok = joins(&c.addr, &code, &name).await;
            break;
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    assert!(ok);
}

#[tokio::test]
async fn cloud_get_shows_the_tailscale_mode_and_never_the_auth_key() {
    let c = cloud().await;
    let info: Value =
        c.d.call(
            "cloud.set",
            json!({ "tailscale": { "mode": "auth_key", "auth_key": "fake-tailscale-pasted-key" } }),
        )
        .await;
    assert_eq!(
        info["tailscale"],
        json!({ "mode": "auth_key", "client_id": "", "has_client_secret": false, "has_auth_key": true, "tag": "tag:moonlet-worker" })
    );
    assert!(!info.to_string().contains("fake-tailscale-pasted-key"));
}

#[tokio::test]
async fn a_machine_joins_the_tailnet_with_the_pasted_auth_key() {
    let c = cloud().await;
    // A provider whose machines need a Tailscale key, as Hetzner's do.
    c.steer("tailnet-key", "");
    let _: Value =
        c.d.call(
            "cloud.set",
            json!({ "tailscale": { "mode": "auth_key", "auth_key": "fake-tailscale-pasted-key" } }),
        )
        .await;
    c.up().await;
    let mut script = String::new();
    for _ in 0..50 {
        script = c
            .fake_dirs()
            .first()
            .and_then(|d| std::fs::read_to_string(d.join("user_data")).ok())
            .unwrap_or_default();
        if !script.is_empty() {
            break;
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    assert!(
        script.contains("tailscale up --auth-key='fake-tailscale-pasted-key'"),
        "{script}"
    );
}

#[tokio::test]
async fn without_a_tailscale_credential_a_machine_fails_and_says_why() {
    let c = cloud().await;
    c.steer("tailnet-key", "");
    let m = c.up().await;
    let failed = c.until(m["id"].as_str().unwrap(), "failed").await;
    assert_eq!(
        failed["reason"],
        json!(
            "could not be made: Set a Tailscale OAuth client or auth key in Settings › Cloud workers."
        )
    );
    assert!(c.fake_dirs().is_empty());
}

#[tokio::test]
async fn cloud_check_needs_an_oauth_client() {
    let c = cloud().await;
    let e = c.d.fails("cloud.check", json!({})).await;
    assert_eq!(
        e,
        "invalid_params: Set the OAuth client's ID and secret first."
    );
}

#[tokio::test]
async fn cloud_set_from_the_cli_or_a_phone_is_forbidden() {
    let (d, addr) = listening().await;
    let mut cli = Client::connect(&d.socket, "moonlet-cli").await.unwrap();
    let e = cli
        .request::<_, Value>("cloud.set", settings())
        .await
        .unwrap_err();
    assert_eq!(
        e.to_string(),
        "forbidden: only the moonlet app does that"
    );
    // Check uses the OAuth client's secret too.
    let e = cli
        .request::<_, Value>("cloud.check", json!({}))
        .await
        .unwrap_err();
    assert_eq!(
        e.to_string(),
        "forbidden: only the moonlet app does that"
    );
    let phone = pair(&d, &addr, "Alex's iPhone", DeviceKind::Phone).await;
    assert_eq!(
        as_device(&addr, &phone, "cloud.set", settings())
            .await
            .as_deref(),
        Some("forbidden")
    );
    let desktop = pair(&d, &addr, "Alex's MacBook Pro", DeviceKind::Desktop).await;
    // A paired Mac's daemon, linked as a worker, speaks for no one.
    assert_eq!(
        as_device_client(&addr, &desktop, "moonletd-worker", "cloud.set", settings())
            .await
            .as_deref(),
        Some("forbidden")
    );
    assert_eq!(
        as_device(&addr, &desktop, "cloud.set", settings()).await,
        None
    );
}

fn git(dir: &Path, args: &[&str]) {
    let out = Command::new("git")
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
}

/// A project `shop` with one commit, added to `d`; gives its id.
async fn shop(d: &Daemon) -> String {
    let repo = d.home.path().join("src/shop");
    std::fs::create_dir_all(&repo).unwrap();
    git(&repo, &["init", "-q", "-b", "main"]);
    std::fs::write(repo.join("README.md"), "shop\n").unwrap();
    git(&repo, &["add", "."]);
    git(&repo, &["commit", "-q", "-m", "shop"]);
    let project: Value = d.call("project.add", json!({ "path": repo })).await;
    project["id"].as_str().unwrap().to_string()
}

#[tokio::test]
async fn a_session_asks_for_the_cloud_when_it_is_made() {
    let d = Daemon::start(tempfile::tempdir().unwrap(), &[]).await;
    let project = shop(&d).await;
    let cloudy: Value = d
        .call(
            "session.create",
            json!({ "project_id": project, "name": "big-refactor", "agent": "none", "cloud": true }),
        )
        .await;
    let plain: Value = d
        .call(
            "session.create",
            json!({ "project_id": project, "name": "fix-cart", "agent": "none" }),
        )
        .await;
    let listed: Vec<Value> = d.call("session.list", json!({})).await;
    let cloud_of = |id: &Value| {
        listed
            .iter()
            .find(|s| s["id"] == *id)
            .map(|s| s["cloud"].clone())
            .unwrap()
    };
    assert_eq!(cloud_of(&cloudy["id"]), json!(true));
    assert_eq!(cloud_of(&plain["id"]), Value::Null);
}

/// A central host `studio-mini` listening on the loopback, with the fake
/// provider making its machines in `fake`.
struct Cloud {
    d: Daemon,
    addr: String,
    fake: tempfile::TempDir,
    project: String,
    key: String,
}

const SHOP_CONFIG: &str = "[heavy]\ncommands = [\"sh run.sh\"]\nmachine_setup = \"ci.sh\"\n";

impl Drop for Cloud {
    /// The fake machines' daemons go with the test.
    fn drop(&mut self) {
        for e in std::fs::read_dir(self.fake.path())
            .into_iter()
            .flatten()
            .flatten()
        {
            if let Some(pid) = std::fs::read_to_string(e.path().join("pid"))
                .ok()
                .and_then(|p| p.trim().parse::<i32>().ok())
            {
                let _ = nix::sys::signal::kill(
                    nix::unistd::Pid::from_raw(pid),
                    nix::sys::signal::Signal::SIGKILL,
                );
            }
        }
    }
}

async fn cloud_with(config: &str, env: &[(&str, &str)]) -> Cloud {
    let home = tempfile::tempdir().unwrap();
    let fake = tempfile::tempdir().unwrap();
    let port = std::net::TcpListener::bind("127.0.0.1:0")
        .unwrap()
        .local_addr()
        .unwrap()
        .port();
    std::fs::write(
        home.path().join("mobile.json"),
        format!(r#"{{ "enabled": true, "port": {port} }}"#),
    )
    .unwrap();
    std::fs::write(
        home.path().join("link.json"),
        r#"{ "central": null, "worker": { "id": "c0ffee00-0000-4000-8000-000000000001", "name": "studio-mini", "enabled": false } }"#,
    )
    .unwrap();
    let fake_dir = fake.path().to_str().unwrap().to_string();
    let mut all = vec![
        ("MOONLET_MOBILE_ADDRS", "127.0.0.1"),
        ("MOONLET_CLOUD_FAKE", fake_dir.as_str()),
        ("MOONLET_TEST_LOAD", "0.5"),
        ("SHELL", "/bin/sh"),
    ];
    all.extend_from_slice(env);
    let d = Daemon::start(home, &all).await;
    common::logs::machines_in(fake.path());
    let addr = format!("127.0.0.1:{port}");
    for _ in 0..100 {
        let st: Value = d.call("mobile.status", json!({})).await;
        if st["listening"]
            .as_array()
            .is_some_and(|l| l.contains(&json!(addr)))
        {
            break;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    let repo = d.home.path().join("src/shop");
    std::fs::create_dir_all(repo.join(".moonlet")).unwrap();
    git(&repo, &["init", "-q", "-b", "main"]);
    std::fs::write(repo.join(".moonlet/config.toml"), config).unwrap();
    std::fs::write(repo.join("ci.sh"), "echo deps installed\n").unwrap();
    std::fs::write(repo.join("run.sh"), "echo out\n").unwrap();
    git(&repo, &["add", "."]);
    git(&repo, &["commit", "-q", "-m", "shop"]);
    let project: Value = d.call("project.add", json!({ "path": repo })).await;
    let root = project["identity"]["root"].as_str().unwrap();
    let key = format!(" {root}");
    let _: Value = d
        .call(
            "cloud.set",
            json!({
                "providers": { "fake": {} },
                "projects": { key.clone(): { "overflow": false, "provider": "fake", "type": "small", "location": "here", "image": "none" } }
            }),
        )
        .await;
    Cloud {
        d,
        addr,
        fake,
        project: project["id"].as_str().unwrap().to_string(),
        key,
    }
}

async fn cloud() -> Cloud {
    cloud_with(SHOP_CONFIG, &[]).await
}

impl Cloud {
    async fn machines(&self) -> Value {
        self.d.call("cloud.machines", json!({})).await
    }

    /// Waits until machine `id` is in `state`; gives it.
    async fn until(&self, id: &str, state: &str) -> Value {
        for _ in 0..600 {
            let all = self.machines().await;
            let found = all["machines"]
                .as_array()
                .into_iter()
                .chain(all["removed"].as_array())
                .flatten()
                .find(|m| m["id"] == id)
                .cloned();
            if let Some(m) = found
                && m["state"] == state
            {
                return m;
            }
            tokio::time::sleep(Duration::from_millis(100)).await;
        }
        panic!("machine {id} never {state}: {}", self.machines().await);
    }

    async fn up(&self) -> Value {
        self.d
            .call("cloud.up", json!({ "project": self.project }))
            .await
    }
}

#[tokio::test]
async fn the_fake_provider_is_off_without_its_setting() {
    let d = Daemon::start(tempfile::tempdir().unwrap(), &[]).await;
    let got: Value = d.call("cloud.get", json!({})).await;
    let ids: Vec<&str> = got["kinds"]
        .as_array()
        .unwrap()
        .iter()
        .map(|k| k["id"].as_str().unwrap())
        .collect();
    assert_eq!(ids, ["hetzner", "gcp"]);
    let c = cloud().await;
    let got: Value = c.d.call("cloud.get", json!({})).await;
    let ids: Vec<&str> = got["kinds"]
        .as_array()
        .unwrap()
        .iter()
        .map(|k| k["id"].as_str().unwrap())
        .collect();
    assert_eq!(ids, ["hetzner", "gcp", "fake"]);
}

#[tokio::test]
async fn cloud_get_lists_google_cloud_after_hetzner() {
    let d = Daemon::start(tempfile::tempdir().unwrap(), &[]).await;
    let got: Value = d.call("cloud.get", json!({})).await;
    let gcp = &got["kinds"][1];
    assert_eq!(gcp["id"], json!("gcp"));
    assert_eq!(gcp["label"], json!("Google Cloud"));
    assert_eq!(gcp["billing_unit_secs"], json!(1));
    let fields: Vec<(&str, bool)> = gcp["fields"]
        .as_array()
        .unwrap()
        .iter()
        .map(|f| (f["name"].as_str().unwrap(), f["secret"].as_bool().unwrap()))
        .collect();
    assert_eq!(fields, [("key", true), ("max_hours", false)]);
}

/// A service-account key for the test key, as Google Cloud's console
/// downloads it.
fn gcp_key() -> String {
    json!({
        "type": "service_account",
        "project_id": "acme-moonlet",
        "private_key_id": "0f1e2d3c4b5a69788796a5b4c3d2e1f00f1e2d3c",
        "private_key": include_str!("../../moonlet-cloud/src/fixtures/gcp/test_key.pem"),
        "client_email": "moonlet@acme-moonlet.iam.gserviceaccount.com",
    })
    .to_string()
}

#[tokio::test]
async fn cloud_set_refuses_a_bad_google_cloud_key() {
    let d = Daemon::start(tempfile::tempdir().unwrap(), &[]).await;
    assert_eq!(
        d.fails(
            "cloud.set",
            json!({ "providers": { "gcp": { "key": "hc_7Kq2mXw9pD" } } })
        )
        .await,
        "invalid_params: That is not a Google Cloud service-account key: it is not JSON."
    );
    assert_eq!(
        d.fails(
            "cloud.set",
            json!({ "providers": { "gcp": { "key": gcp_key(), "max_hours": "0" } } })
        )
        .await,
        "invalid_params: Longest a machine lives must be a whole number of hours from 1 to 2880."
    );
    // Nothing was saved.
    let got: Value = d.call("cloud.get", json!({})).await;
    assert_eq!(got["providers"], json!({}));
    let _: Value = d
        .call(
            "cloud.set",
            json!({ "providers": { "gcp": { "key": gcp_key(), "max_hours": "24" } } }),
        )
        .await;
    let got: Value = d.call("cloud.get", json!({})).await;
    assert_eq!(
        got["providers"],
        json!({ "gcp": { "has_key": true, "max_hours": "24" } })
    );
    assert!(!got.to_string().contains("PRIVATE KEY"), "{got}");
    // A key of spaces is no key: never shown as saved.
    let d2 = Daemon::start(tempfile::tempdir().unwrap(), &[]).await;
    let _: Value = d2
        .call(
            "cloud.set",
            json!({ "providers": { "gcp": { "key": "   " } } }),
        )
        .await;
    let got2: Value = d2.call("cloud.get", json!({})).await;
    assert_eq!(got2["providers"], json!({ "gcp": {} }));
    // An empty max_hours is 12, and keeps the saved key.
    let _: Value = d
        .call(
            "cloud.set",
            json!({ "providers": { "gcp": { "max_hours": "" } } }),
        )
        .await;
    let got: Value = d.call("cloud.get", json!({})).await;
    assert_eq!(got["providers"]["gcp"]["has_key"], json!(true));
}

#[tokio::test]
async fn startup_steps_arrive_in_order_with_durations() {
    let c = cloud().await;
    let m = c.up().await;
    assert_eq!(m["state"], json!("creating"));
    assert!(
        m["name"].as_str().unwrap().starts_with("moonlet-shop-"),
        "{m}"
    );
    let ready = c.until(m["id"].as_str().unwrap(), "ready").await;
    let steps: Vec<(String, String)> = ready["steps"]
        .as_array()
        .unwrap()
        .iter()
        .map(|s| {
            (
                s["label"].as_str().unwrap().to_string(),
                s["state"].as_str().unwrap().to_string(),
            )
        })
        .collect();
    let version = env!("CARGO_PKG_VERSION");
    assert_eq!(
        steps,
        [
            ("Created at Fake cloud".to_string(), "done".to_string()),
            ("Joined your tailnet".into(), "done".into()),
            (format!("Installed moonlet {version}"), "done".into()),
            ("Paired with studio-mini".into(), "done".into()),
            ("Machine setup ci.sh".into(), "done".into()),
        ]
    );
    assert!(
        ready["steps"]
            .as_array()
            .unwrap()
            .iter()
            .all(|s| s["took_ms"].is_u64()),
        "{ready}"
    );
    // It is a worker of the central host, taking heavy commands.
    let workers: Vec<Value> = c.d.call("worker.list", json!({})).await;
    assert_eq!(workers.len(), 1, "{workers:?}");
    assert_eq!(workers[0]["name"], ready["name"]);
    assert_eq!(workers[0]["heavy"], json!(true));
}

impl Cloud {
    /// The fake machines' folders, oldest first.
    fn fake_dirs(&self) -> Vec<PathBuf> {
        let mut dirs: Vec<PathBuf> = std::fs::read_dir(self.fake.path())
            .unwrap()
            .flatten()
            .map(|e| e.path())
            .filter(|p| p.join("meta.json").exists())
            .collect();
        dirs.sort();
        dirs
    }

    /// The device token the first fake machine paired with.
    /// The worker id the fake machine registers with, the one its record
    /// keeps.
    fn machine_worker(&self) -> String {
        let link: Value = serde_json::from_slice(&std::fs::read(self.fake_dirs()[0].join("home/link.json")).unwrap()).unwrap();
        link["worker"]["id"].as_str().unwrap().to_string()
    }

    fn machine_token(&self) -> String {
        let link: Value = serde_json::from_slice(
            &std::fs::read(self.fake_dirs()[0].join("home/link.json")).unwrap(),
        )
        .unwrap();
        link["central"]["token"].as_str().unwrap().to_string()
    }

    async fn ready(&self) -> Value {
        let m = self.up().await;
        self.until(m["id"].as_str().unwrap(), "ready").await
    }

    fn steer(&self, file: &str, value: &str) {
        std::fs::write(self.fake.path().join(file), value).unwrap();
    }
}

/// Whether `token` still opens a connection.
async fn authed(addr: &str, token: &str) -> bool {
    use moonlet_proto::{read_frame, write_frame};
    let mut s = tokio::net::TcpStream::connect(addr).await.unwrap();
    let auth = Message::Auth {
        token: Some(token.into()),
        pair: None,
        device: None,
        route: None,
        kind: None,
    };
    write_frame(&mut s, &Frame::Json(auth)).await.unwrap();
    matches!(
        read_frame(&mut s).await,
        Ok(Some(Frame::Json(Message::Authed { .. })))
    )
}

#[tokio::test]
async fn a_cloud_device_opens_copies_of_its_own_project_only() {
    let c = cloud().await;
    c.ready().await;
    let token = c.machine_token();
    let other = c.d.home.path().join("src/other");
    std::fs::create_dir_all(&other).unwrap();
    git(&other, &["init", "-q", "-b", "main"]);
    std::fs::write(other.join("secret.txt"), "theirs\n").unwrap();
    git(&other, &["add", "."]);
    git(&other, &["commit", "-q", "-m", "other"]);
    let project: Value = c.d.call("project.add", json!({ "path": other })).await;
    let theirs: Value =
        c.d.call(
            "session.create",
            json!({ "project_id": project["id"], "name": "theirs", "agent": "none" }),
        )
        .await;
    let mine: Value =
        c.d.call(
            "session.create",
            json!({ "project_id": c.project, "name": "mine", "agent": "none" }),
        )
        .await;
    // As the machine's link: registered as a worker, then opening a copy.
    let theirs = theirs["id"].as_str().unwrap();
    let mine = mine["id"].as_str().unwrap();
    assert_eq!(
        open_as_worker(&c.addr, &token, &c.machine_worker(), theirs, "c-1")
            .await
            .as_deref(),
        Some("forbidden")
    );
    assert_eq!(
        open_as_worker(&c.addr, &token, &c.machine_worker(), mine, "c-2")
            .await
            .as_deref(),
        None
    );
}

#[tokio::test]
async fn a_machine_being_removed_opens_no_copy_over_its_open_connection() {
    let c = cloud().await;
    c.ready().await;
    let mut link = worker_link(&c.addr, &c.machine_token(), &c.machine_worker()).await;
    let mine: Value =
        c.d.call(
            "session.create",
            json!({ "project_id": c.project, "name": "mine", "agent": "none" }),
        )
        .await;
    let pid = remove_while_stalled(&c).await;
    let refused = ask_link(
        &mut link,
        2,
        "sync.open",
        json!({ "copy": "c-1", "session": mine["id"], "kind": "run" }),
    )
    .await;
    nix::sys::signal::kill(pid, nix::sys::signal::Signal::SIGCONT).unwrap();
    assert_eq!(
        refused,
        Some(("forbidden".into(), "this machine is being removed".into()))
    );
}

#[tokio::test]
async fn a_machine_being_removed_calls_only_worker_methods_over_its_open_connection() {
    // Its device is forgotten while the retire waits; the connection is still
    // a cloud machine's.
    let c = cloud().await;
    c.ready().await;
    let mut link = worker_link(&c.addr, &c.machine_token(), &c.machine_worker()).await;
    let pid = remove_while_stalled(&c).await;
    let mut refused = Vec::new();
    for (id, method) in [(2, "session.list"), (3, "terminal.list"), (4, "mobile.status")] {
        refused.push(ask_link(&mut link, id, method, json!({})).await);
    }
    nix::sys::signal::kill(pid, nix::sys::signal::Signal::SIGCONT).unwrap();
    let forbidden = Some((
        "forbidden".to_string(),
        "a cloud machine only runs heavy commands".to_string(),
    ));
    assert_eq!(refused, vec![forbidden.clone(), forbidden.clone(), forbidden]);
}

#[tokio::test]
async fn a_connection_that_says_hello_after_its_machine_began_removal_calls_only_worker_methods() {
    // It authenticated as the cloud machine before its device was forgotten,
    // and says hello only after.
    use moonlet_proto::{read_frame, write_frame};
    let c = cloud().await;
    c.ready().await;
    let mut s = tokio::net::TcpStream::connect(&c.addr).await.unwrap();
    let auth = Message::Auth {
        token: Some(c.machine_token()),
        pair: None,
        device: None,
        route: None,
        kind: None,
    };
    write_frame(&mut s, &Frame::Json(auth)).await.unwrap();
    assert!(matches!(
        read_frame(&mut s).await,
        Ok(Some(Frame::Json(Message::Authed { .. })))
    ));
    let pid = remove_while_stalled(&c).await;
    let hello = Message::Hello {
        protocol: moonlet_proto::PROTOCOL_VERSION,
        client: "moonletd-worker".into(),
        app_token: None,
    };
    write_frame(&mut s, &Frame::Json(hello)).await.unwrap();
    read_frame(&mut s).await.unwrap();
    let refused = ask_link(&mut s, 1, "session.list", json!({})).await;
    nix::sys::signal::kill(pid, nix::sys::signal::Signal::SIGCONT).unwrap();
    assert_eq!(
        refused,
        Some((
            "forbidden".into(),
            "a cloud machine only runs heavy commands".into()
        ))
    );
}

/// Removes the first machine while it answers nothing, so its retire waits
/// with its connections open, and returns once its device token no longer
/// opens a connection. The caller resumes the returned process.
async fn remove_while_stalled(c: &Cloud) -> nix::unistd::Pid {
    let token = c.machine_token();
    let pid = nix::unistd::Pid::from_raw(
        std::fs::read_to_string(c.fake_dirs()[0].join("pid"))
            .unwrap()
            .trim()
            .parse()
            .unwrap(),
    );
    nix::sys::signal::kill(pid, nix::sys::signal::Signal::SIGSTOP).unwrap();
    let m = &c.machines().await["machines"][0];
    let _: Value = c.d.call("cloud.down", json!({ "machine": m["id"] })).await;
    let deadline = std::time::Instant::now() + Duration::from_secs(5);
    while authed(&c.addr, &token).await {
        assert!(std::time::Instant::now() < deadline, "the device token still works");
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    pid
}

/// The worker id `worker_link` registers: a Mac's link for it is made for
/// this id.
const INTRUDER_ID: &str = "8d0f6b1e-0000-4000-8000-00000000c10d";

/// A connection with `token`, registered as a worker, as a machine's link is.
async fn worker_link(addr: &str, token: &str, id: &str) -> tokio::net::TcpStream {
    member_link(addr, token, false, id).await
}

/// [`worker_link`], registered as a member that takes other members' calls
/// (`peer`, X89) when `peer` is set.
async fn member_link(addr: &str, token: &str, peer: bool, id: &str) -> tokio::net::TcpStream {
    use moonlet_proto::{read_frame, write_frame};
    let mut s = tokio::net::TcpStream::connect(addr).await.unwrap();
    let auth = Message::Auth {
        token: Some(token.into()),
        pair: None,
        device: None,
        route: None,
        kind: None,
    };
    write_frame(&mut s, &Frame::Json(auth)).await.unwrap();
    read_frame(&mut s).await.unwrap();
    let hello = Message::Hello {
        protocol: moonlet_proto::PROTOCOL_VERSION,
        client: "moonletd-worker".into(),
        app_token: None,
    };
    write_frame(&mut s, &Frame::Json(hello)).await.unwrap();
    read_frame(&mut s).await.unwrap();
    let registered = ask_link(
        &mut s,
        1,
        "worker.register",
        json!({ "id": id, "name": "intruder", "os": "linux", "arch": "x86_64", "cores": 2, "version": "0.1.29", "projects": [], "heavy": true, "peer": peer }),
    )
    .await;
    assert_eq!(registered, None);
    s
}

/// Request `method` over `s`: its error's code and message, None when it
/// succeeded.
async fn ask_link(
    s: &mut tokio::net::TcpStream,
    id: u64,
    method: &str,
    params: Value,
) -> Option<(String, String)> {
    use moonlet_proto::{read_frame, write_frame};
    write_frame(
        s,
        &Frame::Json(Message::Request {
            id,
            method: method.into(),
            params,
        }),
    )
    .await
    .unwrap();
    loop {
        let frame = tokio::time::timeout(Duration::from_secs(10), read_frame(s))
            .await
            .expect("no reply")
            .unwrap();
        if let Some(Frame::Json(Message::Response { id: got, error, .. })) = frame
            && got == id
        {
            return error.map(|e| (e.code, e.message));
        }
    }
}

/// `sync.open` of copy `copy` for session `session`, over a connection with
/// `token` that registered as a worker first, as a machine's link does.
async fn open_as_worker(addr: &str, token: &str, id: &str, session: &str, copy: &str) -> Option<String> {
    let mut s = worker_link(addr, token, id).await;
    ask_link(
        &mut s,
        2,
        "sync.open",
        json!({ "copy": copy, "session": session, "kind": "run" }),
    )
    .await
    .map(|(code, _)| code)
}

#[tokio::test]
async fn cloud_up_takes_only_a_session_of_its_project() {
    // Its machine setup would come from the other project's worktree.
    let c = cloud().await;
    let other = c.d.home.path().join("src/other");
    std::fs::create_dir_all(&other).unwrap();
    git(&other, &["init", "-q", "-b", "main"]);
    git(&other, &["commit", "-q", "--allow-empty", "-m", "other"]);
    let project: Value = c.d.call("project.add", json!({ "path": other })).await;
    let theirs: Value =
        c.d.call(
            "session.create",
            json!({ "project_id": project["id"], "name": "theirs", "agent": "none" }),
        )
        .await;
    let e =
        c.d.fails(
            "cloud.up",
            json!({ "project": c.project, "session": theirs["id"] }),
        )
        .await;
    assert_eq!(e, "invalid_params: theirs is not a session of shop");
}

#[tokio::test]
async fn a_cloud_device_cannot_take_a_route_to_a_remote_host() {
    // A route would go straight to the remote daemon, past the worker-only
    // methods.
    let c = cloud().await;
    c.ready().await;
    let token = c.machine_token();
    std::fs::write(
        c.d.home.path().join("app-hosts.json"),
        r#"{ "remotes": ["devbox"] }"#,
    )
    .unwrap();
    use moonlet_proto::{read_frame, write_frame};
    let mut s = tokio::net::TcpStream::connect(&c.addr).await.unwrap();
    let auth = Message::Auth {
        token: Some(token.clone()),
        pair: None,
        device: None,
        route: Some("devbox".into()),
        kind: None,
    };
    write_frame(&mut s, &Frame::Json(auth)).await.unwrap();
    let answer = read_frame(&mut s).await;
    assert!(
        !matches!(answer, Ok(Some(Frame::Json(Message::Authed { .. })))),
        "{answer:?}"
    );
    // The same token, without a route, still works.
    assert!(authed(&c.addr, &token).await);
}

#[tokio::test]
async fn a_cloud_device_may_call_only_worker_methods() {
    let c = cloud().await;
    c.ready().await;
    let token = c.machine_token();
    for method in [
        "session.list",
        "terminal.list",
        "terminal.attach",
        "cloud.set",
        "heavy.approve",
        "mobile.status",
        // A cloud machine is a worker, never a member of the account (X68).
        "account.sync",
        // Nor does it read the team's wiki (X142).
        "team.wiki",
        "team.wiki_read",
        "team.wiki_search",
    ] {
        assert_eq!(
            as_device_client(&c.addr, &token, "moonletd-worker", method, json!({}))
                .await
                .as_deref(),
            Some("forbidden"),
            "{method}"
        );
    }
    // Nor does it hear the central host's events.
    use moonlet_proto::{read_frame, write_frame};
    let mut s = tokio::net::TcpStream::connect(&c.addr).await.unwrap();
    let auth = Message::Auth {
        token: Some(token.clone()),
        pair: None,
        device: None,
        route: None,
        kind: None,
    };
    write_frame(&mut s, &Frame::Json(auth)).await.unwrap();
    read_frame(&mut s).await.unwrap();
    let hello = Message::Hello {
        protocol: moonlet_proto::PROTOCOL_VERSION,
        client: "moonletd-worker".into(),
        app_token: None,
    };
    write_frame(&mut s, &Frame::Json(hello)).await.unwrap();
    read_frame(&mut s).await.unwrap();
    let _: Value =
        c.d.call(
            "session.create",
            json!({ "project_id": c.project, "name": "fix-cart", "agent": "none" }),
        )
        .await;
    while let Ok(Ok(Some(frame))) =
        tokio::time::timeout(Duration::from_millis(500), read_frame(&mut s)).await
    {
        assert!(
            !matches!(frame, Frame::Json(Message::Event { .. })),
            "{frame:?}"
        );
    }
}

#[tokio::test]
async fn a_cloud_device_goes_away_with_its_machine() {
    let c = cloud().await;
    let m = c.ready().await;
    // Listed under its machine, never as a paired device.
    let status: Value = c.d.call("mobile.status", json!({})).await;
    assert_eq!(status["devices"], json!([]));
    let token = c.machine_token();
    assert!(authed(&c.addr, &token).await);
    let _: Value =
        c.d.call("cloud.down", json!({ "machine": m["name"] }))
            .await;
    c.until(m["id"].as_str().unwrap(), "removed").await;
    assert!(!authed(&c.addr, &token).await);
}

#[tokio::test]
async fn removing_revokes_the_device_retires_and_destroys() {
    let c = cloud().await;
    let m = c.ready().await;
    let dir = c.fake_dirs()[0].clone();
    let _: Value = c.d.call("cloud.down", json!({ "machine": m["id"] })).await;
    let removed = c.until(m["id"].as_str().unwrap(), "removed").await;
    assert_eq!(removed["reason"], json!("removed on request"));
    assert!(!dir.exists(), "the provider still has it");
    let workers: Vec<Value> = c.d.call("worker.list", json!({})).await;
    for _ in 0..50 {
        let workers: Vec<Value> = c.d.call("worker.list", json!({})).await;
        if workers.is_empty() {
            return;
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    panic!("still a worker: {workers:?}");
}

#[tokio::test]
async fn removing_logs_the_machine_out_of_the_tailnet() {
    let c = cloud().await;
    let m = c.ready().await;
    let _: Value = c.d.call("cloud.down", json!({ "machine": m["id"] })).await;
    c.until(m["id"].as_str().unwrap(), "removed").await;
    // The fake machine's `tailscale` notes its arguments here.
    let calls = std::fs::read_to_string(c.fake.path().join("tailscale-calls")).unwrap_or_default();
    assert_eq!(calls, "logout\n");
}

#[tokio::test]
async fn a_ready_machine_names_its_worker() {
    let c = cloud().await;
    let m = c.ready().await;
    let workers: Vec<Value> = c.d.call("worker.list", json!({})).await;
    assert_eq!(workers.len(), 1, "{workers:?}");
    assert_eq!(m["worker"], workers[0]["id"]);
}

#[tokio::test]
async fn a_slow_create_call_still_comes_up() {
    let c = cloud().await;
    c.steer("slow-create", "1000");
    let m = c.ready().await;
    assert_eq!(m["steps"][0]["state"], json!("done"), "{m}");
}

#[tokio::test]
async fn remove_now_removes_an_idle_machine_at_once() {
    let c = cloud().await;
    let m = c.ready().await;
    let started = std::time::Instant::now();
    let _: Value =
        c.d.call("cloud.down", json!({ "machine": m["name"] }))
            .await;
    c.until(m["id"].as_str().unwrap(), "removed").await;
    assert!(started.elapsed() < Duration::from_secs(5));
    let all = c.machines().await;
    assert_eq!(all["machines"], json!([]));
    assert_eq!(all["removed"][0]["name"], m["name"]);
}

#[tokio::test]
async fn a_failing_destroy_is_retried_and_reported_after_three_tries() {
    let c = cloud_with(SHOP_CONFIG, &[("MOONLET_TEST_CLOUD_BACKOFF_MS", "200")]).await;
    let m = c.ready().await;
    let id = m["id"].as_str().unwrap().to_string();
    c.steer("fail-destroy", "4");
    let _: Value = c.d.call("cloud.down", json!({ "machine": id })).await;
    let mut reported = Value::Null;
    for _ in 0..100 {
        let all = c.machines().await;
        if let Some(m) = all["machines"]
            .as_array()
            .unwrap()
            .iter()
            .find(|m| m["id"] == id.as_str())
            && m["error"].is_string()
        {
            reported = m.clone();
            break;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    assert_eq!(reported["state"], json!("removing"), "{reported}");
    assert_eq!(reported["error"], json!("503 Service Unavailable"));
    assert!(reported["error_since"].is_u64());
    assert!(reported["error_at"].as_u64() >= reported["error_since"].as_u64());
    let removed = c.until(&id, "removed").await;
    assert_eq!(removed["error"], Value::Null);
}

#[tokio::test]
async fn retry_tries_a_failing_removal_again_at_once() {
    // Tries at 0 s, 1 s and 3 s; the next would be at 7 s.
    let c = cloud_with(SHOP_CONFIG, &[("MOONLET_TEST_CLOUD_BACKOFF_MS", "1000")]).await;
    let m = c.ready().await;
    let id = m["id"].as_str().unwrap().to_string();
    c.steer("fail-destroy", "3");
    let _: Value = c.d.call("cloud.down", json!({ "machine": id })).await;
    let mut reported = false;
    for _ in 0..100 {
        let all = c.machines().await;
        if all["machines"][0]["error"].is_string() {
            reported = true;
            break;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    assert!(reported);
    // Retry is `cloud.down` again.
    let _: Value = c.d.call("cloud.down", json!({ "machine": id })).await;
    for _ in 0..30 {
        if c.machines().await["removed"][0]["id"] == id.as_str() {
            return;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    panic!("not removed within 1.5 s of Retry");
}

#[tokio::test]
async fn retry_tries_a_failing_removal_again_after_the_central_host_restarts() {
    // The next try would be a minute away.
    let mut c = cloud_with(SHOP_CONFIG, &[("MOONLET_TEST_CLOUD_BACKOFF_MS", "60000")]).await;
    let m = c.ready().await;
    let id = m["id"].as_str().unwrap().to_string();
    let fails_left =
        |c: &Cloud| std::fs::read_to_string(c.fake.path().join("fail-destroy")).unwrap();
    // Every destroy fails, the removal's and the sweep's: after the
    // restart both call it, and which of them takes a failure is not fixed.
    c.steer("fail-destroy", "1000");
    let _: Value = c.d.call("cloud.down", json!({ "machine": id })).await;
    for _ in 0..100 {
        if fails_left(&c) != "1000" {
            break;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    assert_ne!(fails_left(&c), "1000");
    // Read once the daemon is stopped: a call can still be under way.
    c.d.stop();
    let at_restart: u32 = fails_left(&c).parse().unwrap();
    c.d.restart().await;
    // The removal goes on after the restart, and so does the sweep: both
    // fail once.
    for _ in 0..100 {
        if fails_left(&c).parse::<u32>().unwrap() <= at_restart - 2 {
            break;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    assert!(fails_left(&c).parse::<u32>().unwrap() <= at_restart - 2);
    c.steer("fail-destroy", "0");
    let _: Value = c.d.call("cloud.down", json!({ "machine": id })).await;
    for _ in 0..30 {
        if c.machines().await["removed"][0]["id"] == id.as_str() {
            return;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    panic!("not removed within 1.5 s of Retry");
}

#[tokio::test]
async fn a_machine_removed_while_it_waits_for_the_listener_stays_removed() {
    // Tailnet access is on, but nothing can listen on this address.
    let c = cloud_with(SHOP_CONFIG, &[("MOONLET_MOBILE_ADDRS", "192.0.2.1")]).await;
    let m = c.up().await;
    let id = m["id"].as_str().unwrap();
    let _: Value = c.d.call("cloud.down", json!({ "machine": id })).await;
    // Past the create step's 10 s wait for the listener.
    tokio::time::sleep(Duration::from_secs(11)).await;
    let all = c.machines().await;
    assert_eq!(all["removed"][0]["id"], id, "{all}");
    assert_eq!(all["removed"][0]["state"], "removed", "{all}");
    assert_eq!(all["removed"][0]["reason"], "removed on request", "{all}");
    assert!(c.fake_dirs().is_empty());
}

#[tokio::test]
async fn a_machine_that_never_joins_is_removed_at_the_deadline() {
    let c = cloud_with(SHOP_CONFIG, &[("MOONLET_TEST_CLOUD_DEADLINE_MS", "1500")]).await;
    c.steer("no-join", "");
    let m = c.up().await;
    let removed = c.until(m["id"].as_str().unwrap(), "removed").await;
    let reason = removed["reason"].as_str().unwrap();
    assert!(
        reason.starts_with(&format!(
            "{} did not come up in ",
            m["name"].as_str().unwrap()
        )),
        "{reason}"
    );
    assert!(
        reason.ends_with("; last: Created at Fake cloud"),
        "{reason}"
    );
    assert!(c.fake_dirs().is_empty());
}

#[tokio::test]
async fn a_machine_whose_link_stays_down_is_removed() {
    let c = cloud_with(
        SHOP_CONFIG,
        &[
            ("MOONLET_TEST_CLOUD_LINK_DOWN_MS", "1000"),
            ("MOONLET_WORKER_PING_MS", "200"),
        ],
    )
    .await;
    let m = c.ready().await;
    let pid: i32 = std::fs::read_to_string(c.fake_dirs()[0].join("pid"))
        .unwrap()
        .trim()
        .parse()
        .unwrap();
    nix::sys::signal::kill(
        nix::unistd::Pid::from_raw(pid),
        nix::sys::signal::Signal::SIGSTOP,
    )
    .unwrap();
    let removed = c.until(m["id"].as_str().unwrap(), "removed").await;
    assert!(
        removed["reason"]
            .as_str()
            .unwrap()
            .starts_with("its link was down"),
        "{removed}"
    );
}

#[tokio::test]
async fn two_cloud_up_calls_at_once_never_pass_the_limit() {
    let c = cloud().await;
    c.ready().await;
    let (mut x, mut y) = (c.d.app().await, c.d.app().await);
    let (a, b) = tokio::join!(
        x.request::<_, Value>("cloud.up", json!({ "project": c.project })),
        y.request::<_, Value>("cloud.up", json!({ "project": c.project }))
    );
    let mut errors: Vec<String> = [&a, &b]
        .iter()
        .filter_map(|r| r.as_ref().err().map(|e| e.to_string()))
        .collect();
    errors.sort();
    assert_eq!(
        errors,
        ["cloud_limit: Cloud limit reached: 2 of 2 machines"],
        "{a:?} {b:?}"
    );
}

#[tokio::test]
async fn a_creating_machine_counts_against_the_limit() {
    let c = cloud().await;
    let _: Value = c.d.call("cloud.set", json!({ "max_machines": 1 })).await;
    c.steer("slow-create", "3000");
    let m = c.up().await;
    assert_eq!(m["state"], json!("creating"));
    assert_eq!(
        c.d.fails("cloud.up", json!({ "project": c.project })).await,
        "cloud_limit: Cloud limit reached: 1 of 1 machines"
    );
}

#[tokio::test]
async fn a_limit_refuses_cloud_up_with_the_message() {
    let mut c = cloud().await;
    let month = String::from_utf8(
        Command::new("date")
            .args(["-u", "+%Y-%m"])
            .output()
            .unwrap()
            .stdout,
    )
    .unwrap();
    std::fs::create_dir_all(c.d.home.path().join("cloud")).unwrap();
    std::fs::write(
        c.d.home.path().join("cloud/usage.json"),
        json!({ month.trim(): 40 * 3600 }).to_string(),
    )
    .unwrap();
    c.d.restart().await;
    assert_eq!(
        c.d.fails("cloud.up", json!({ "project": c.project })).await,
        "cloud_limit: Cloud limit reached: 40 of 40 machine-hours this month"
    );
    let all = c.machines().await;
    assert_eq!(
        (
            all["hours_this_month"].clone(),
            all["max_hours_month"].clone()
        ),
        (json!(40.0), json!(40))
    );
}

#[tokio::test]
async fn a_machine_is_recorded_before_the_create_call() {
    let c = cloud().await;
    c.steer("slow-create", "3000");
    let m = c.up().await;
    let recorded: Value = serde_json::from_slice(
        &std::fs::read(c.d.home.path().join("cloud/machines.json")).unwrap(),
    )
    .unwrap();
    assert_eq!(recorded[0]["id"], m["id"]);
    assert_eq!(recorded[0]["state"], json!("creating"));
    assert_eq!(recorded[0]["provider_id"], Value::Null);
}

impl Cloud {
    fn repo(&self) -> PathBuf {
        self.d.home.path().join("src/shop")
    }
}

#[tokio::test]
async fn machine_setup_without_a_session_comes_from_the_projects_folder() {
    let c = cloud_with(SHOP_CONFIG, &[]).await;
    // The project's folder, not what was committed.
    std::fs::write(c.repo().join("ci.sh"), "echo from-folder > marker\n").unwrap();
    c.ready().await;
    assert_eq!(
        std::fs::read_to_string(c.fake_dirs()[0].join("marker")).unwrap(),
        "from-folder\n"
    );
}

#[tokio::test]
async fn machine_setup_comes_from_the_sessions_worktree() {
    let c = cloud().await;
    let session: Value =
        c.d.call(
            "session.create",
            json!({ "project_id": c.project, "name": "big-refactor", "agent": "none" }),
        )
        .await;
    let worktree = PathBuf::from(session["path"].as_str().unwrap());
    std::fs::write(worktree.join("ci.sh"), "echo from-session > marker\n").unwrap();
    let m: Value =
        c.d.call(
            "cloud.up",
            json!({ "project": c.project, "session": session["id"] }),
        )
        .await;
    assert_eq!(m["for_session"], session["id"]);
    c.until(m["id"].as_str().unwrap(), "starting").await;
    for _ in 0..100 {
        if let Ok(text) = std::fs::read_to_string(c.fake_dirs()[0].join("marker")) {
            assert_eq!(text, "from-session\n");
            return;
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    panic!("the machine setup never ran");
}

#[tokio::test]
async fn a_machine_setup_over_16_kib_makes_no_machine() {
    let c = cloud().await;
    std::fs::write(c.repo().join("ci.sh"), "#".repeat(16 * 1024 + 1)).unwrap();
    assert_eq!(
        c.d.fails("cloud.up", json!({ "project": c.project })).await,
        "machine_setup: ci.sh is over 16 KiB"
    );
    assert_eq!(c.machines().await["machines"], json!([]));
}

#[tokio::test]
async fn a_machine_setup_outside_the_folder_makes_no_machine() {
    let c = cloud().await;
    let outside = c.d.home.path().join("secret.sh");
    std::fs::write(&outside, "echo secret\n").unwrap();
    std::fs::remove_file(c.repo().join("ci.sh")).unwrap();
    std::os::unix::fs::symlink(&outside, c.repo().join("ci.sh")).unwrap();
    assert_eq!(
        c.d.fails("cloud.up", json!({ "project": c.project })).await,
        "machine_setup: ci.sh is outside the repository"
    );
    assert!(c.fake_dirs().is_empty());
}

#[tokio::test]
async fn a_missing_machine_setup_makes_no_machine() {
    let c = cloud().await;
    std::fs::remove_file(c.repo().join("ci.sh")).unwrap();
    assert_eq!(
        c.d.fails("cloud.up", json!({ "project": c.project })).await,
        "machine_setup: ci.sh is missing"
    );
}

#[tokio::test]
async fn a_project_config_that_cannot_be_read_makes_no_machine() {
    // Its machine setup would be skipped without a word.
    let c = cloud().await;
    std::fs::write(c.repo().join(".moonlet/config.toml"), "[heavy\n").unwrap();
    let e = c.d.fails("cloud.up", json!({ "project": c.project })).await;
    assert!(
        e.starts_with("machine_setup: .moonlet/config.toml cannot be read: "),
        "{e}"
    );
    assert!(c.fake_dirs().is_empty());
}

#[tokio::test]
async fn a_machine_without_machine_setup_skips_that_step() {
    let c = cloud_with("[heavy]\ncommands = [\"sh run.sh\"]\n", &[]).await;
    let ready = c.ready().await;
    let steps: Vec<&str> = ready["steps"]
        .as_array()
        .unwrap()
        .iter()
        .map(|s| s["step"].as_str().unwrap())
        .collect();
    assert_eq!(steps, ["created", "tailnet", "installed", "paired"]);
}

#[tokio::test]
async fn a_failing_machine_setup_fails_and_removes_the_machine() {
    let c = cloud().await;
    std::fs::write(c.repo().join("ci.sh"), "echo nope; exit 3\n").unwrap();
    let m = c.up().await;
    let removed = c.until(m["id"].as_str().unwrap(), "removed").await;
    assert_eq!(
        removed["reason"],
        json!(
            "Machine setup ci.sh failed: exit 3; its output is in /var/log/moonlet/machine-setup.log"
        )
    );
    let step = removed["steps"]
        .as_array()
        .unwrap()
        .iter()
        .find(|s| s["step"] == "machine_setup")
        .cloned()
        .unwrap();
    assert_eq!(step["state"], json!("failed"));
}

#[tokio::test]
async fn the_sweep_destroys_a_machine_moonlet_lost_track_of() {
    let c = cloud_with(SHOP_CONFIG, &[("MOONLET_TEST_CLOUD_SWEEP_MS", "300")]).await;
    let info: Value = c.d.call("cloud.get", json!({})).await;
    let host = info["host_id"].as_str().unwrap();
    // Labelled for this central host, with no record: left by a crash.
    let ghost = c.fake.path().join("f9");
    std::fs::create_dir_all(&ghost).unwrap();
    let meta = json!({
        "name": "moonlet-shop-gh05",
        "labels": { "moonlet-host": host, "moonlet-machine": "mgh05", "moonlet-project": "x" },
        "created_at": 1
    });
    std::fs::write(ghost.join("meta.json"), meta.to_string()).unwrap();
    // Another central host's machine is left alone.
    let other = c.fake.path().join("f8");
    std::fs::create_dir_all(&other).unwrap();
    let meta =
        json!({ "name": "theirs", "labels": { "moonlet-host": "someone-else" }, "created_at": 1 });
    std::fs::write(other.join("meta.json"), meta.to_string()).unwrap();
    for _ in 0..50 {
        if !ghost.exists() {
            assert!(other.exists());
            return;
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    panic!("the sweep left the machine");
}

#[tokio::test]
async fn cloud_up_needs_the_central_host_to_take_tailnet_connections() {
    // Without a listener the machine could never pair, and would be billed
    // until its deadline.
    let c = cloud().await;
    let _: Value =
        c.d.call("mobile.set_enabled", json!({ "enabled": false }))
            .await;
    let e = c.d.fails("cloud.up", json!({ "project": c.project })).await;
    assert_eq!(
        e,
        "no_listener: studio-mini takes no connections from your tailnet, so a cloud machine cannot pair with it. Turn on Allow connections from my tailnet in Hosts."
    );
    assert!(c.fake_dirs().is_empty());
}

#[tokio::test]
async fn running_machines_count_toward_the_monthly_limit() {
    let mut c = cloud().await;
    let month = String::from_utf8(
        Command::new("date")
            .args(["-u", "+%Y-%m"])
            .output()
            .unwrap()
            .stdout,
    )
    .unwrap();
    let month = month.trim();
    // One second short of the limit.
    std::fs::create_dir_all(c.d.home.path().join("cloud")).unwrap();
    std::fs::write(
        c.d.home.path().join("cloud/usage.json"),
        json!({ month: 40 * 3600 - 1 }).to_string(),
    )
    .unwrap();
    c.d.restart().await;
    c.ready().await;
    tokio::time::sleep(Duration::from_millis(1500)).await;
    let e = c.d.fails("cloud.up", json!({ "project": c.project })).await;
    assert_eq!(
        e,
        "cloud_limit: Cloud limit reached: 40 of 40 machine-hours this month"
    );
}

#[tokio::test]
async fn a_machine_removed_during_its_create_call_is_destroyed_when_it_returns() {
    let c = cloud().await;
    c.steer("slow-create", "1000");
    let m = c.up().await;
    let _: Value = c.d.call("cloud.down", json!({ "machine": m["id"] })).await;
    c.until(m["id"].as_str().unwrap(), "removed").await;
    // The create call answers after the removal: what it made goes too.
    for _ in 0..60 {
        if !c.fake_dirs().is_empty() && c.fake_dirs().iter().all(|d| !d.join("meta.json").exists())
        {
            break;
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    tokio::time::sleep(Duration::from_millis(500)).await;
    assert!(
        c.fake_dirs().iter().all(|d| !d.join("meta.json").exists()),
        "{:?}",
        c.fake_dirs()
    );
}

#[tokio::test]
async fn the_sweep_books_the_time_of_a_machine_the_provider_lost() {
    let c = cloud_with(SHOP_CONFIG, &[("MOONLET_TEST_CLOUD_SWEEP_MS", "300")]).await;
    let m = c.ready().await;
    // Usage counts whole seconds: rented for more than one.
    tokio::time::sleep(Duration::from_millis(1500)).await;
    // Gone at the provider without moonlet removing it: its daemon stops
    // as the fake's destroy stops it, and the fake knows a machine only by
    // its meta.json. Its folder stays, since the daemon may still be writing
    // under it when killed.
    let dir = c.fake_dirs()[0].clone();
    let pid: i32 = std::fs::read_to_string(dir.join("pid")).unwrap().trim().parse().unwrap();
    let _ = nix::sys::signal::kill(nix::unistd::Pid::from_raw(pid), nix::sys::signal::Signal::SIGKILL);
    // Its pid goes too, so the test's end does not kill it again once the
    // number may belong to another process.
    std::fs::remove_file(dir.join("pid")).unwrap();
    std::fs::remove_file(dir.join("meta.json")).unwrap();
    for _ in 0..100 {
        let all = c.machines().await;
        if all["machines"].as_array().unwrap().is_empty() {
            assert!(all["hours_this_month"].as_f64().unwrap() > 0.0, "{all}");
            return;
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    panic!("{} was never dropped: {}", m["name"], c.machines().await);
}

#[tokio::test]
async fn retry_tries_only_its_own_machine_again() {
    // Tries at 0 s, 5 s and 15 s; the next would be at 35 s.
    let c = cloud_with(SHOP_CONFIG, &[("MOONLET_TEST_CLOUD_BACKOFF_MS", "5000")]).await;
    let _: Value = c.d.call("cloud.set", json!({ "max_machines": 3 })).await;
    let a = c.ready().await;
    let b = c.ready().await;
    // Every attempt fails until the provider is let go.
    c.steer("fail-destroy", "1000");
    for m in [&a, &b] {
        let _: Value = c.d.call("cloud.down", json!({ "machine": m["id"] })).await;
    }
    // Both have failed three times: well before their next tries.
    let mut both = false;
    for _ in 0..600 {
        let all = c.machines().await;
        if all["machines"]
            .as_array()
            .unwrap()
            .iter()
            .all(|m| m["error"].is_string())
        {
            both = true;
            break;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    assert!(both, "{}", c.machines().await);
    std::fs::remove_file(c.fake.path().join("fail-destroy")).unwrap();
    let _: Value = c.d.call("cloud.down", json!({ "machine": a["id"] })).await;
    tokio::time::sleep(Duration::from_millis(1000)).await;
    let all = c.machines().await;
    assert_eq!(all["removed"][0]["id"], a["id"], "{all}");
    assert_eq!(all["machines"][0]["id"], b["id"], "{all}");
}

#[tokio::test]
async fn a_machine_left_creating_by_a_restart_is_destroyed() {
    let mut c = cloud_with(SHOP_CONFIG, &[("MOONLET_TEST_CLOUD_SWEEP_MS", "300")]).await;
    c.steer("slow-create", "60000");
    let m = c.up().await;
    for _ in 0..50 {
        if !c.fake_dirs().is_empty() {
            break;
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    assert_eq!(c.fake_dirs().len(), 1);
    // The daemon restarts during the create call.
    c.d.restart().await;
    for _ in 0..100 {
        let all = c.machines().await;
        let recorded = all["machines"]
            .as_array()
            .unwrap()
            .iter()
            .any(|x| x["id"] == m["id"]);
        if c.fake_dirs().is_empty() && !recorded {
            return;
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    let info: Value = c.d.call("cloud.get", json!({})).await;
    let metas: Vec<String> = c
        .fake_dirs()
        .iter()
        .map(|d| std::fs::read_to_string(d.join("meta.json")).unwrap_or_default())
        .collect();
    panic!(
        "left: {metas:?} {} host {}",
        c.machines().await,
        info["host_id"]
    );
}

#[tokio::test]
async fn cloud_types_lists_the_providers_machine_types() {
    let c = cloud().await;
    let types: Value =
        c.d.call(
            "cloud.types",
            json!({ "provider": "fake", "location": "here" }),
        )
        .await;
    assert_eq!(types[0]["name"], json!("small"));
    assert_eq!(types[0]["cores"], json!(2));
}

#[tokio::test]
async fn cloud_locations_and_images_list_the_providers() {
    let c = cloud().await;
    let locations: Value =
        c.d.call("cloud.locations", json!({ "provider": "fake" }))
            .await;
    assert_eq!(
        locations,
        json!([{ "name": "here", "label": "This machine" }])
    );
    let images: Value =
        c.d.call("cloud.images", json!({ "provider": "fake" }))
            .await;
    // The fake's machine type is this machine's, so its image is too.
    let arch = if cfg!(target_arch = "aarch64") {
        "arm64"
    } else {
        "x86_64"
    };
    assert_eq!(
        images,
        json!([{ "name": "none", "label": "No image: the machine runs here", "arch": arch }])
    );
    // A provider moonlet does not have.
    assert_eq!(
        c.d.fails("cloud.locations", json!({ "provider": "nowhere" }))
            .await,
        "no_provider: no provider nowhere"
    );
}

const ROUTE_CONFIG: &str =
    "[heavy]\ncommands = [\"sh run.sh\", \"sh -c\"]\nmachine_setup = \"ci.sh\"\n";

/// What a run sent back: its stdout, its stderr and its exit status.
#[derive(Debug)]
struct Ran {
    stdout: String,
    stderr: String,
    status: i32,
}

fn ran_on(r: &Ran) -> String {
    r.stderr
        .lines()
        .filter_map(|l| l.strip_prefix("moonlet: running on "))
        .last()
        .unwrap_or("")
        .to_string()
}

impl Cloud {
    /// Approves the project's heavy commands on the central host.
    async fn approve(&self) {
        let info: Value = self
            .d
            .call("heavy.get", json!({ "project": self.project }))
            .await;
        let _: Value = self
            .d
            .call(
                "heavy.approve",
                json!({ "project": self.project, "commands": info["config"]["commands"], "env": info["config"]["env"] }),
            )
            .await;
    }

    async fn set_project(&self, patch: Value) {
        let mut p = json!({ "overflow": false, "provider": "fake", "type": "small", "location": "here", "image": "none" });
        for (k, v) in patch.as_object().unwrap() {
            p[k] = v.clone();
        }
        let _: Value = self
            .d
            .call("cloud.set", json!({ "projects": { self.key.clone(): p } }))
            .await;
    }

    async fn session(&self, name: &str, cloud: bool) -> Value {
        self.d
            .call(
                "session.create",
                json!({ "project_id": self.project, "name": name, "agent": "none", "cloud": cloud }),
            )
            .await
    }

    /// Starts `argv` routed for `session`; gives the client and the run.
    async fn start(&self, session: &Value, argv: &[&str]) -> (Client, u32) {
        let mut c = self.d.app().await;
        let started: Value = c
            .request(
                "exec.run",
                json!({ "session": session["id"], "argv": argv, "cwd": session["path"], "env": {} }),
            )
            .await
            .unwrap();
        (c, started["run"].as_u64().unwrap() as u32)
    }

    async fn run(&self, session: &Value, argv: &[&str]) -> Ran {
        let (c, run) = self.start(session, argv).await;
        collect(c, run).await
    }
}

async fn collect(mut c: Client, run: u32) -> Ran {
    let (mut stdout, mut stderr) = (Vec::new(), Vec::new());
    loop {
        let frame = tokio::time::timeout(Duration::from_secs(30), c.next_frame())
            .await
            .expect("the run never ended")
            .unwrap()
            .expect("the daemon closed the connection");
        match frame {
            Frame::RunOutput {
                run: r,
                stream,
                data,
            } if r == run => {
                if stream == 1 {
                    stdout.extend(data)
                } else {
                    stderr.extend(data)
                }
            }
            Frame::Json(Message::Event { name, data })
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

/// The central host's own heavy commands fill its slots: none is free
/// anywhere, and a command runs there at once without waiting for one.
const FULL: &[(&str, &str)] = &[
    ("MOONLET_TEST_OWN_SLOTS_USED", "2"),
    ("MOONLET_TEST_SLOT_WAIT_MS", "0"),
];

/// A central host whose project routes `sh run.sh` and `sh -c`, approved.
async fn routing(env: &[(&str, &str)]) -> Cloud {
    let c = cloud_with(ROUTE_CONFIG, env).await;
    c.approve().await;
    c
}

#[tokio::test]
async fn overflow_starts_a_machine_and_the_next_command_runs_there() {
    // The central host has no free slot.
    let c = routing(FULL).await;
    c.set_project(json!({ "overflow": true })).await;
    let s = c.session("fix-cart", false).await;
    // No worker is free: it runs here, and a machine starts.
    let first = c.run(&s, &["sh", "run.sh"]).await;
    assert_eq!(ran_on(&first), "studio-mini");
    assert_eq!(first.stdout, "out\n");
    let machines = c.machines().await;
    let m = machines["machines"][0].clone();
    assert_eq!(m["project"], json!("shop"));
    let ready = c.until(m["id"].as_str().unwrap(), "ready").await;
    let next = c.run(&s, &["sh", "run.sh"]).await;
    assert_eq!(ran_on(&next), ready["name"].as_str().unwrap(), "{next:?}");
    assert_eq!((next.stdout.as_str(), next.status), ("out\n", 0));
}

/// X63's overflow on X62's room: a light load, but the one slot taken.
/// The command waits for a slot, and the machine it started is the first.
#[tokio::test]
async fn overflow_starts_a_machine_once_every_slot_is_taken_whatever_the_load() {
    let c = routing(&[("MOONLET_TEST_SLOT_WAIT_MS", "20000")]).await;
    c.set_project(json!({ "overflow": true })).await;
    let _: Value = c.d.call("link.set", json!({ "worker": { "slots": 1 } })).await;
    let s = c.session("fix-cart", false).await;
    let (mut long, long_run) = c.start(&s, &["sh", "-c", "echo started; sleep 30"]).await;
    loop {
        if let Frame::RunOutput { stream: 1, data, .. } = long.next_frame().await.unwrap().unwrap()
            && data.starts_with(b"started")
        {
            break;
        }
    }
    assert_eq!(c.machines().await["machines"], json!([]));
    let next = c.run(&s, &["sh", "run.sh"]).await;
    let m = c.machines().await["machines"][0].clone();
    assert_eq!(m["project"], json!("shop"));
    let name = m["name"].as_str().unwrap();
    assert_eq!(ran_on(&next), name, "{next:?}");
    let lines: Vec<&str> = next.stderr.lines().collect();
    assert_eq!(
        lines[0],
        "moonlet: every host is full (studio-mini 1 of 1). Waiting for a free slot, up to 0:20 (0:00)"
    );
    assert!(lines.iter().any(|l| l.starts_with("moonlet: waited 0:") && l.ends_with(&format!(" for a slot on {name}"))), "{lines:?}");
    assert_eq!((next.stdout.as_str(), next.status), ("out\n", 0));
    let _: bool = long.request("exec.cancel", json!({ "run": long_run })).await.unwrap();
}

#[tokio::test]
async fn overflow_starts_no_machine_while_the_central_host_is_free() {
    // Its other Macs are busy or absent, but studio-mini has room, at
    // whatever load.
    let c = routing(&[("MOONLET_TEST_LOAD", "100")]).await;
    c.set_project(json!({ "overflow": true })).await;
    let s = c.session("fix-cart", false).await;
    let ran = c.run(&s, &["sh", "run.sh"]).await;
    assert_eq!(ran_on(&ran), "studio-mini");
    tokio::time::sleep(Duration::from_millis(500)).await;
    assert_eq!(c.machines().await["machines"], json!([]));
}

#[tokio::test]
async fn overflow_starts_no_second_machine_while_one_is_starting() {
    // The central host has no free slot.
    let c = routing(FULL).await;
    c.set_project(json!({ "overflow": true })).await;
    c.steer("slow-create", "5000");
    let s = c.session("fix-cart", false).await;
    c.run(&s, &["sh", "run.sh"]).await;
    c.run(&s, &["sh", "run.sh"]).await;
    assert_eq!(c.machines().await["machines"].as_array().unwrap().len(), 1);
}

impl Cloud {
    /// Machines that could not be made, removed ones included.
    async fn failed(&self) -> usize {
        let all = self.machines().await;
        all["machines"]
            .as_array()
            .into_iter()
            .chain(all["removed"].as_array())
            .flatten()
            .filter(|m| m["state"] == "failed")
            .count()
    }
}

#[tokio::test]
async fn a_machine_that_could_not_be_made_is_not_tried_again_on_every_busy_command() {
    // The central host has no free slot, and a minute lasts 5 s here.
    let c = routing(&[FULL[0], FULL[1], ("MOONLET_TEST_CLOUD_MINUTE_MS", "5000")]).await;
    c.set_project(json!({ "overflow": true })).await;
    // No Tailscale credential: every machine fails before it is made.
    c.steer("tailnet-key", "");
    let s = c.session("fix-cart", false).await;
    c.run(&s, &["sh", "run.sh"]).await;
    for _ in 0..50 {
        if c.failed().await == 1 {
            break;
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    assert_eq!(c.failed().await, 1);
    // The next busy commands run here and leave the cloud alone.
    for _ in 0..3 {
        let ran = c.run(&s, &["sh", "run.sh"]).await;
        assert_eq!(ran_on(&ran), "studio-mini");
    }
    assert_eq!(c.failed().await, 1);
    // A minute after the failure it is tried once more, then two minutes.
    tokio::time::sleep(Duration::from_millis(5500)).await;
    c.run(&s, &["sh", "run.sh"]).await;
    for _ in 0..50 {
        if c.failed().await == 2 {
            break;
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    assert_eq!(c.failed().await, 2);
    tokio::time::sleep(Duration::from_millis(5500)).await;
    c.run(&s, &["sh", "run.sh"]).await;
    tokio::time::sleep(Duration::from_millis(500)).await;
    assert_eq!(c.failed().await, 2);
}

#[tokio::test]
async fn a_machine_removed_on_request_before_it_was_ready_does_not_hold_overflow_back() {
    // The central host has no free slot.
    let c = routing(FULL).await;
    c.set_project(json!({ "overflow": true })).await;
    c.steer("slow-create", "3000");
    let first = c.up().await;
    let _: Value = c.d.call("cloud.down", json!({ "machine": first["id"] })).await;
    let s = c.session("fix-cart", false).await;
    c.run(&s, &["sh", "run.sh"]).await;
    let all = c.machines().await;
    assert!(
        all["machines"].as_array().unwrap().iter().any(|m| m["id"] != first["id"] && m["state"] == "creating"),
        "{all}"
    );
}

impl Cloud {
    async fn jobs(&self, session: &Value) -> Vec<Value> {
        self.d
            .call("job.list", json!({ "session": session["id"] }))
            .await
    }
}

#[tokio::test]
async fn a_cloud_session_waits_for_its_machine_and_runs_there() {
    let c = routing(&[]).await;
    let s = c.session("big-refactor", true).await;
    let ran = c.run(&s, &["sh", "run.sh"]).await;
    let m = c.machines().await["machines"][0].clone();
    let name = m["name"].as_str().unwrap();
    assert!(
        ran.stderr
            .starts_with(&format!("moonlet: waiting for {name} to start (0:00)\n")),
        "{ran:?}"
    );
    assert_eq!(ran_on(&ran), name, "{ran:?}");
    assert_eq!((ran.stdout.as_str(), ran.status), ("out\n", 0));
    assert_eq!(m["for_session"], s["id"]);
}

#[tokio::test]
async fn a_cloud_session_runs_on_the_central_host_when_no_machine_can_start() {
    let c = routing(&[("MOONLET_TEST_CLOUD_DEADLINE_MS", "1500")]).await;
    c.steer("no-join", "");
    let s = c.session("big-refactor", true).await;
    let ran = c.run(&s, &["sh", "run.sh"]).await;
    let line = ran
        .stderr
        .lines()
        .find(|l| l.starts_with("moonlet: no cloud machine ("))
        .unwrap_or_default()
        .to_string();
    assert!(line.ends_with(". Running on studio-mini."), "{ran:?}");
    assert!(line.contains("did not come up in "), "{line}");
    assert_eq!(ran_on(&ran), "studio-mini");
    assert_eq!(ran.status, 0);
    // At a limit, at once.
    let month = String::from_utf8(
        Command::new("date")
            .args(["-u", "+%Y-%m"])
            .output()
            .unwrap()
            .stdout,
    )
    .unwrap();
    std::fs::write(
        c.d.home.path().join("cloud/usage.json"),
        json!({ month.trim(): 40 * 3600 }).to_string(),
    )
    .unwrap();
    let mut c = c;
    c.d.restart().await;
    let ran = c.run(&s, &["sh", "run.sh"]).await;
    assert!(
        ran.stderr.starts_with(
            "moonlet: no cloud machine (Cloud limit reached: 40 of 40 machine-hours this month). Running on studio-mini.\n"
        ),
        "{ran:?}"
    );
    assert_eq!(ran.status, 0);
}

#[tokio::test]
async fn run_here_runs_a_job_waiting_for_a_cloud_machine_on_the_central_host() {
    let c = routing(&[]).await;
    c.steer("slow-create", "60000");
    let s = c.session("big-refactor", true).await;
    let (client, run) = c.start(&s, &["sh", "run.sh"]).await;
    let mut job = Value::Null;
    for _ in 0..100 {
        job = c.jobs(&s).await[0].clone();
        if job["state"]["kind"] == "waiting" {
            break;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    assert_eq!(job["state"]["kind"], json!("waiting"), "{job}");
    let here: Value = c.d.call("job.run_here", json!({ "job": job["id"] })).await;
    assert_eq!(here, json!(true));
    let ran = collect(client, run).await;
    assert!(
        ran.stderr
            .contains("moonlet: running on studio-mini instead, as asked from the Jobs panel\n"),
        "{ran:?}"
    );
    assert_eq!((ran.stdout.as_str(), ran.status), ("out\n", 0));
    // The machine keeps starting, for the next command.
    let m = &c.machines().await["machines"][0];
    assert_eq!(m["state"], json!("creating"));
}

#[tokio::test]
async fn two_first_commands_at_once_share_one_machine() {
    let c = routing(&[]).await;
    let _: Value = c.d.call("cloud.set", json!({ "max_machines": 4 })).await;
    c.steer("slow-create", "60000");
    let s = c.session("big-refactor", true).await;
    let (a, b) = tokio::join!(
        c.start(&s, &["sh", "run.sh"]),
        c.start(&s, &["sh", "run.sh"])
    );
    drop((a, b));
    tokio::time::sleep(Duration::from_millis(1500)).await;
    let all = c.machines().await;
    assert_eq!(all["machines"].as_array().unwrap().len(), 1, "{all}");
}

#[tokio::test]
async fn stop_ends_a_job_waiting_for_a_cloud_machine() {
    // The Stop comes in after the job shows as waiting but before it says
    // so, as it can at any time: the "stopped" line still comes last.
    let c = routing(&[("MOONLET_TEST_CLOUD_SAY_MS", "1500")]).await;
    c.steer("slow-create", "60000");
    let s = c.session("big-refactor", true).await;
    let (client, run) = c.start(&s, &["sh", "run.sh"]).await;
    let mut job = Value::Null;
    for _ in 0..100 {
        job = c.jobs(&s).await[0].clone();
        if job["state"]["kind"] == "waiting" {
            break;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    assert_eq!(job["state"]["kind"], json!("waiting"), "{job}");
    let stopped: Value = c.d.call("job.stop", json!({ "job": job["id"] })).await;
    assert_eq!(stopped, json!(true));
    let ran = tokio::time::timeout(Duration::from_secs(5), collect(client, run))
        .await
        .expect("the waiting command never ended");
    assert!(
        ran.stderr
            .ends_with("moonlet: stopped from the Jobs panel\n"),
        "{ran:?}"
    );
    assert_eq!(ran.stdout, "");
    assert_eq!(ran.status, 143);
}

/// The routing copies on the first fake machine.
fn copies_on(c: &Cloud) -> Vec<PathBuf> {
    let runs = c.fake_dirs()[0].join("home/runs");
    let mut out = Vec::new();
    for host in std::fs::read_dir(&runs).into_iter().flatten().flatten() {
        // `repos` holds the routing copies' repositories, not copies.
        if host.file_name() == "repos" {
            continue;
        }
        for project in std::fs::read_dir(host.path())
            .into_iter()
            .flatten()
            .flatten()
        {
            for copy in std::fs::read_dir(project.path())
                .into_iter()
                .flatten()
                .flatten()
            {
                out.push(copy.path());
            }
        }
    }
    out
}

#[tokio::test]
async fn a_machine_made_for_a_session_is_ready_with_its_copy_and_setup() {
    let config = format!("setup = \"echo set > setup-ran\"\n\n{ROUTE_CONFIG}");
    let c = cloud_with(&config, &[]).await;
    c.approve().await;
    let s = c.session("big-refactor", false).await;
    // The session's own setup first, on the central host: the machine's copy
    // goes back to the session's files after its setup, and keeps only what
    // the session has too.
    let made = PathBuf::from(s["path"].as_str().unwrap()).join("setup-ran");
    common::within(Duration::from_secs(30), "the session's own setup", || async { made.exists() }).await;
    let m: Value =
        c.d.call(
            "cloud.up",
            json!({ "project": c.project, "session": s["id"] }),
        )
        .await;
    let ready = c.until(m["id"].as_str().unwrap(), "ready").await;
    let last = ready["steps"].as_array().unwrap().last().cloned().unwrap();
    assert_eq!(
        last["label"],
        json!("Copied big-refactor and ran echo set > setup-ran")
    );
    assert_eq!(last["state"], json!("done"));
    let copies = copies_on(&c);
    assert_eq!(copies.len(), 1, "{copies:?}");
    assert!(
        copies[0].join("setup-ran").exists(),
        "setup did not run in {copies:?}"
    );
}

#[tokio::test]
async fn a_machine_made_without_a_session_copies_on_its_first_command() {
    let c = routing(&[]).await;
    c.ready().await;
    assert!(copies_on(&c).is_empty());
    let s = c.session("fix-cart", true).await;
    let ran = c.run(&s, &["sh", "run.sh"]).await;
    let name = c.machines().await["machines"][0]["name"]
        .as_str()
        .unwrap()
        .to_string();
    assert!(
        ran.stderr
            .starts_with(&format!("moonlet: Copying fix-cart to {name}…\n")),
        "{ran:?}"
    );
    assert_eq!(ran_on(&ran), name);
    assert_eq!(copies_on(&c).len(), 1);
}

#[tokio::test]
async fn an_idle_machine_is_removed_after_the_idle_time() {
    // A minute lasts 200 ms here.
    let c = routing(&[("MOONLET_TEST_CLOUD_MINUTE_MS", "200")]).await;
    let _: Value = c.d.call("cloud.set", json!({ "idle_minutes": 5 })).await;
    let s = c.session("fix-cart", true).await;
    let ran = c.run(&s, &["sh", "-c", "sleep 1.5; echo done"]).await;
    let m = c.machines().await["machines"][0].clone();
    assert_eq!(ran_on(&ran), m["name"].as_str().unwrap());
    // Idle from the command's end: removed 1 s later, not before.
    assert!(m["idle_until"].is_u64(), "{m}");
    let removed = c.until(m["id"].as_str().unwrap(), "removed").await;
    assert_eq!(removed["reason"], json!("removed after 5 min idle"));
}

#[tokio::test]
async fn with_idle_zero_an_unused_machine_stays_five_minutes() {
    // A "minute" here is 200 ms: five of them are a second.
    let c = cloud_with(SHOP_CONFIG, &[("MOONLET_TEST_CLOUD_MINUTE_MS", "200")]).await;
    let _: Value = c.d.call("cloud.set", json!({ "idle_minutes": 0 })).await;
    let m = c.ready().await;
    tokio::time::sleep(Duration::from_millis(500)).await;
    assert_eq!(c.machines().await["machines"][0]["state"], json!("ready"));
    let removed = c.until(m["id"].as_str().unwrap(), "removed").await;
    // The time it really waited, not the idle setting.
    assert_eq!(removed["reason"], json!("removed after 5 min idle"));
}

#[tokio::test]
async fn an_idle_machine_stays_until_its_paid_hour_ends() {
    // A provider billing every started hour, as Hetzner does.
    let c = cloud().await;
    c.steer("billing", "3600");
    let m = c.ready().await;
    let shown = c.machines().await["machines"][0].clone();
    // Idle 15 minutes would be 10:15; the hour is paid until 11:00, and
    // the removal starts 3 minutes before.
    let until = shown["idle_until"].as_u64().unwrap() - m["since"].as_u64().unwrap();
    assert!(
        (56 * 60_000..=57 * 60_000).contains(&until),
        "{until} ms after ready"
    );
}

#[tokio::test]
async fn usage_counts_every_started_hour() {
    let c = cloud().await;
    c.steer("billing", "3600");
    let m = c.ready().await;
    let _: Value = c.d.call("cloud.down", json!({ "machine": m["id"] })).await;
    c.until(m["id"].as_str().unwrap(), "removed").await;
    assert_eq!(c.machines().await["hours_this_month"], json!(1.0));
}

#[tokio::test]
async fn a_machine_that_goes_while_its_removal_retries_is_booked_once() {
    // Tries at 0 s, 0.5 s, 1.5 s, 3.5 s.
    let c = cloud_with(
        SHOP_CONFIG,
        &[
            ("MOONLET_TEST_CLOUD_SWEEP_MS", "200"),
            ("MOONLET_TEST_CLOUD_BACKOFF_MS", "500"),
        ],
    )
    .await;
    c.steer("billing", "3600");
    let m = c.ready().await;
    // Every destroy fails, the removal's and the sweep's.
    c.steer("fail-destroy", "1000");
    let _: Value = c.d.call("cloud.down", json!({ "machine": m["id"] })).await;
    let fails_left = || std::fs::read_to_string(c.fake.path().join("fail-destroy")).unwrap();
    for _ in 0..100 {
        if fails_left() != "1000" {
            break;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    assert_ne!(fails_left(), "1000");
    // Gone at the provider anyway: sweeps see it missing.
    let dir = c.fake_dirs()[0].clone();
    let pid: i32 = std::fs::read_to_string(dir.join("pid"))
        .unwrap()
        .trim()
        .parse()
        .unwrap();
    let _ = nix::sys::signal::kill(
        nix::unistd::Pid::from_raw(pid),
        nix::sys::signal::Signal::SIGKILL,
    );
    std::fs::remove_dir_all(&dir).unwrap();
    tokio::time::sleep(Duration::from_millis(600)).await;
    // The removal's next try finds it gone.
    c.steer("fail-destroy", "0");
    for _ in 0..100 {
        if c.machines().await["removed"][0]["id"] == m["id"] {
            break;
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    let all = c.machines().await;
    assert_eq!(all["hours_this_month"], json!(1.0), "{all}");
    assert_eq!(all["removed"][0]["id"], m["id"], "{all}");
}

#[tokio::test]
async fn with_idle_zero_a_machine_goes_when_its_command_ends() {
    let c = routing(&[]).await;
    let _: Value = c.d.call("cloud.set", json!({ "idle_minutes": 0 })).await;
    let s = c.session("fix-cart", true).await;
    let (client, run) = c.start(&s, &["sh", "-c", "sleep 1; echo done"]).await;
    // While it runs, it stays.
    let mut m = Value::Null;
    for _ in 0..100 {
        m = c.machines().await["machines"][0].clone();
        if m["running"] == json!(1) {
            break;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    assert_eq!(m["state"], json!("ready"), "{m}");
    collect(client, run).await;
    let removed = c.until(m["id"].as_str().unwrap(), "removed").await;
    assert_eq!(removed["reason"], json!("removed after 0 min idle"));
}

#[tokio::test]
async fn cloud_down_waits_for_running_commands() {
    let c = routing(&[]).await;
    let s = c.session("fix-cart", true).await;
    let (client, run) = c.start(&s, &["sh", "-c", "sleep 1.5; echo done"]).await;
    let mut m = Value::Null;
    for _ in 0..100 {
        m = c.machines().await["machines"][0].clone();
        if m["running"] == json!(1) {
            break;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    let _: Value =
        c.d.call("cloud.down", json!({ "machine": m["name"] }))
            .await;
    let ran = collect(client, run).await;
    assert_eq!((ran.stdout.as_str(), ran.status), ("done\n", 0), "{ran:?}");
    // It ran to its end there, not again here.
    assert_eq!(ran_on(&ran), m["name"].as_str().unwrap(), "{ran:?}");
    let removed = c.until(m["id"].as_str().unwrap(), "removed").await;
    assert_eq!(removed["reason"], json!("removed on request"));
}

#[tokio::test]
async fn turning_a_projects_cloud_off_removes_its_machines_after_their_commands() {
    let c = routing(&[]).await;
    let m = c.ready().await;
    let _: Value =
        c.d.call("cloud.set", json!({ "projects": { c.key.clone(): null } }))
            .await;
    let removed = c.until(m["id"].as_str().unwrap(), "removed").await;
    assert_eq!(
        removed["reason"],
        json!("shop no longer uses cloud machines")
    );
}

#[tokio::test]
async fn removing_a_provider_removes_its_machines_first() {
    let c = routing(&[("MOONLET_TEST_CLOUD_BACKOFF_MS", "300")]).await;
    let m = c.ready().await;
    c.steer("fail-destroy", "2");
    let info: Value =
        c.d.call("cloud.set", json!({ "providers": { "fake": null } }))
            .await;
    // The setting stays until its machines are gone.
    assert_eq!(info["providers"]["fake"], json!({}));
    let removed = c.until(m["id"].as_str().unwrap(), "removed").await;
    assert_eq!(removed["reason"], json!("its provider was removed"));
    for _ in 0..50 {
        let info: Value = c.d.call("cloud.get", json!({})).await;
        if info["providers"].get("fake").is_none() {
            return;
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    panic!("the provider stayed");
}

#[tokio::test]
async fn archiving_a_session_leaves_its_machine_to_the_idle_time() {
    let c = routing(&[]).await;
    let s = c.session("big-refactor", true).await;
    c.run(&s, &["sh", "run.sh"]).await;
    let _: Value =
        c.d.call("session.archive", json!({ "id": s["id"], "force": true }))
            .await;
    tokio::time::sleep(Duration::from_secs(1)).await;
    assert_eq!(c.machines().await["machines"][0]["state"], json!("ready"));
}

fn git_out(dir: &Path, args: &[&str]) -> String {
    let out = Command::new("git")
        .args(args)
        .current_dir(dir)
        .env("GIT_CONFIG_GLOBAL", "/dev/null")
        .output()
        .unwrap();
    String::from_utf8_lossy(&out.stdout).trim().to_string()
}

/// A project whose first commit held a secret, removed and ignored since.
async fn with_old_secret() -> (Cloud, String) {
    let c = routing(&[]).await;
    let repo = c.repo();
    std::fs::write(repo.join("secret.txt"), "sk-live-123\n").unwrap();
    git(&repo, &["add", "secret.txt"]);
    git(&repo, &["commit", "-q", "-m", "add the key"]);
    let blob = git_out(&repo, &["rev-parse", "HEAD:secret.txt"]);
    git(&repo, &["rm", "-q", "--cached", "secret.txt"]);
    std::fs::write(repo.join(".gitignore"), "secret.txt\n").unwrap();
    git(&repo, &["add", ".gitignore"]);
    git(&repo, &["commit", "-q", "-m", "drop the key"]);
    (c, blob)
}

#[tokio::test]
async fn a_cloud_machine_gets_no_older_history() {
    let (c, _) = with_old_secret().await;
    let s = c.session("big-refactor", true).await;
    let ran = c.run(&s, &["sh", "-c", "git log --format=%s"]).await;
    let name = c.machines().await["machines"][0]["name"]
        .as_str()
        .unwrap()
        .to_string();
    assert_eq!(ran_on(&ran), name, "{ran:?}");
    assert_eq!(
        (ran.stdout.as_str(), ran.status),
        ("drop the key\n", 0),
        "{ran:?}"
    );
}

#[tokio::test]
async fn a_secret_removed_from_the_files_never_reaches_a_cloud_machine() {
    let (c, blob) = with_old_secret().await;
    let s = c.session("big-refactor", true).await;
    let ran = c.run(&s, &["sh", "-c", "ls"]).await;
    let name = c.machines().await["machines"][0]["name"]
        .as_str()
        .unwrap()
        .to_string();
    assert_eq!(ran_on(&ran), name, "{ran:?}");
    assert!(!ran.stdout.contains("secret.txt"), "{ran:?}");
    // Not in the machine's repository either.
    let repos = c.fake_dirs()[0].join("home/runs/repos");
    let mut found = false;
    for host in std::fs::read_dir(&repos).unwrap().flatten() {
        for repo in std::fs::read_dir(host.path()).unwrap().flatten() {
            let out = Command::new("git")
                .args(["cat-file", "-e", &blob])
                .current_dir(repo.path())
                .output()
                .unwrap();
            found |= out.status.success();
        }
    }
    assert!(!found, "the old secret reached the machine");
}

#[tokio::test]
async fn a_cloud_machine_never_contacts_origin() {
    let c = routing(&[]).await;
    // An origin no one can reach: the machine never asks it.
    git(
        &c.repo(),
        &[
            "remote",
            "add",
            "origin",
            "https://git.invalid/acme/shop.git",
        ],
    );
    let s = c.session("big-refactor", true).await;
    let ran = c.run(&s, &["sh", "run.sh"]).await;
    let name = c.machines().await["machines"][0]["name"]
        .as_str()
        .unwrap()
        .to_string();
    assert_eq!(ran_on(&ran), name, "{ran:?}");
    assert_eq!((ran.stdout.as_str(), ran.status), ("out\n", 0));
}

#[tokio::test]
async fn a_cloud_machine_gets_copied_files_only_when_the_switch_is_on() {
    let c = routing(&[]).await;
    c.ready().await;
    let s = c.session("fix-cart", true).await;
    let tree = PathBuf::from(s["path"].as_str().unwrap());
    std::fs::write(tree.join(".env"), "API_KEY=secret\n").unwrap();
    c.run(&s, &["sh", "run.sh"]).await;
    let copy = copies_on(&c)[0].clone();
    // Off by default: a few rounds go by and the copy has none.
    tokio::time::sleep(Duration::from_secs(3)).await;
    assert!(!copy.join(".env").exists());
    let _: Value =
        c.d.call(
            "project.copied_files.set",
            json!({ "id": c.project, "patterns": [".env"], "cloud": true }),
        )
        .await;
    let start = std::time::Instant::now();
    while std::fs::read_to_string(copy.join(".env")).ok().as_deref() != Some("API_KEY=secret\n") {
        assert!(
            start.elapsed() < Duration::from_secs(10),
            "no .env on the cloud machine"
        );
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
}

/// Waits until `ok` holds, for up to 10 s.
async fn until_true(what: &str, ok: impl Fn() -> bool) {
    let start = std::time::Instant::now();
    while !ok() {
        assert!(start.elapsed() < Duration::from_secs(10), "{what}");
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
}

#[tokio::test]
async fn a_file_taken_off_the_list_leaves_the_cloud_machine() {
    let c = routing(&[]).await;
    c.ready().await;
    let s = c.session("fix-cart", true).await;
    let tree = PathBuf::from(s["path"].as_str().unwrap());
    std::fs::write(tree.join(".env"), "API_KEY=secret\n").unwrap();
    std::fs::write(tree.join(".env.local"), "TOKEN=t0k3n\n").unwrap();
    c.run(&s, &["sh", "run.sh"]).await;
    let copy = copies_on(&c)[0].clone();
    let _: Value =
        c.d.call(
            "project.copied_files.set",
            json!({ "id": c.project, "patterns": [".env", ".env.local"], "cloud": true }),
        )
        .await;
    until_true("no .env.local on the cloud machine", || {
        std::fs::read_to_string(copy.join(".env.local")).ok().as_deref() == Some("TOKEN=t0k3n\n")
    })
    .await;
    let _: Value =
        c.d.call(
            "project.copied_files.set",
            json!({ "id": c.project, "patterns": [".env"], "cloud": true }),
        )
        .await;
    until_true(".env.local still on the cloud machine", || {
        !copy.join(".env.local").exists()
    })
    .await;
    assert_eq!(
        std::fs::read_to_string(copy.join(".env")).unwrap(),
        "API_KEY=secret\n"
    );
}

#[tokio::test]
async fn turning_the_switch_off_takes_the_copied_files_off_the_cloud_machine() {
    let c = routing(&[]).await;
    c.ready().await;
    let s = c.session("fix-cart", true).await;
    let tree = PathBuf::from(s["path"].as_str().unwrap());
    std::fs::write(tree.join(".env"), "API_KEY=secret\n").unwrap();
    c.run(&s, &["sh", "run.sh"]).await;
    let copy = copies_on(&c)[0].clone();
    let _: Value =
        c.d.call(
            "project.copied_files.set",
            json!({ "id": c.project, "patterns": [".env"], "cloud": true }),
        )
        .await;
    until_true("no .env on the cloud machine", || {
        std::fs::read_to_string(copy.join(".env")).ok().as_deref() == Some("API_KEY=secret\n")
    })
    .await;
    let _: Value =
        c.d.call(
            "project.copied_files.set",
            json!({ "id": c.project, "patterns": [".env"], "cloud": false }),
        )
        .await;
    until_true(".env still on the cloud machine", || !copy.join(".env").exists()).await;
}

/// X89: a member linked to the central host `c`, with a clone of `shop`
/// whose heavy commands it approved, and session `Fix cart`. Its own
/// heavy commands fill its slots, so nothing runs on it while another
/// machine has room, and with none it runs there at once.
async fn busy_member(c: &Cloud) -> (Daemon, Value) {
    let home = tempfile::tempdir().unwrap();
    std::fs::write(
        home.path().join("link.json"),
        r#"{ "central": null, "worker": { "id": "7d3f1c2a-5b8e-4e61-9a0f-2c4d6e8b1f37", "name": "Alex's MacBook Pro", "enabled": false } }"#,
    )
    .unwrap();
    let book = Daemon::start(
        home,
        &[
            ("MOONLET_MOBILE_ADDRS", "127.0.0.2"),
            ("MOONLET_TEST_OWN_SLOTS_USED", "2"),
            ("MOONLET_TEST_SLOT_WAIT_MS", "0"),
            ("SHELL", "/bin/sh"),
        ],
    )
    .await;
    // The same repository, so the same project identity.
    let checkout = book.home.path().join("src/shop");
    std::fs::create_dir_all(checkout.parent().unwrap()).unwrap();
    git(
        checkout.parent().unwrap(),
        &[
            "clone",
            "-q",
            c.d.home.path().join("src/shop").to_str().unwrap(),
            "shop",
        ],
    );
    git(&checkout, &["remote", "remove", "origin"]);
    std::fs::write(
        checkout.join(".moonlet/config.toml"),
        "[heavy]\ncommands = [\"sh -c\"]\n",
    )
    .unwrap();
    let project: Value = book.call("project.add", json!({ "path": checkout })).await;
    let _: Value = book
        .call(
            "heavy.approve",
            json!({ "project": project["id"], "commands": ["sh -c"], "env": [] }),
        )
        .await;
    let token = pair(&c.d, &c.addr, "Alex's MacBook Pro", DeviceKind::Desktop).await;
    let _: Value = book
        .call(
            "link.set",
            json!({ "central": { "name": "studio-mini", "addrs": [c.addr], "token": token } }),
        )
        .await;
    for _ in 0..200 {
        let list: Value = c.d.call("worker.list", json!({})).await;
        if list
            .as_array()
            .is_some_and(|l| l.iter().any(|w| w["name"] == "Alex's MacBook Pro"))
        {
            break;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    let session: Value = book
        .call(
            "session.create",
            json!({ "project_id": project["id"], "name": "Fix cart", "agent": "none" }),
        )
        .await;
    (book, session)
}

/// `exec.run` of `argv` in `session` on `d`; gives stdout, stderr, status.
async fn run_in(d: &Daemon, session: &Value, argv: &[&str]) -> (String, String, i64) {
    let mut c = d.app().await;
    let started: Value = c
        .request(
            "exec.run",
            json!({ "session": session["id"], "argv": argv, "cwd": session["path"], "env": {} }),
        )
        .await
        .unwrap();
    let run = started["run"].as_u64().unwrap();
    let (mut out, mut err) = (Vec::new(), Vec::new());
    loop {
        let frame = tokio::time::timeout(Duration::from_secs(90), c.next_frame())
            .await
            .expect("the run never ended")
            .unwrap()
            .unwrap();
        match frame {
            Frame::RunOutput {
                run: r,
                stream,
                data,
            } if u64::from(r) == run => {
                if stream == 1 {
                    out.extend(data)
                } else {
                    err.extend(data)
                }
            }
            Frame::Json(Message::Event { name, data })
                if name == "exec.exited" && data["run"] == json!(run) =>
            {
                return (
                    String::from_utf8_lossy(&out).into(),
                    String::from_utf8_lossy(&err).into(),
                    data["status"].as_i64().unwrap(),
                );
            }
            _ => {}
        }
    }
}

#[tokio::test]
async fn a_members_session_runs_on_the_projects_cloud_machine() {
    let c = cloud().await;
    let machine = c.ready().await;
    let (book, session) = busy_member(&c).await;
    let (out, err, status) = run_in(
        &book,
        &session,
        &["sh", "-c", "echo hi > out.txt; echo done"],
    )
    .await;
    assert_eq!((out.as_str(), status), ("done\n", 0), "{err}");
    let name = machine["name"].as_str().unwrap();
    assert!(
        err.starts_with(&format!("moonlet: running on {name}\n")),
        "{err}"
    );
    let worktree = PathBuf::from(session["path"].as_str().unwrap());
    assert_eq!(
        std::fs::read_to_string(worktree.join("out.txt")).unwrap(),
        "hi\n"
    );
}

#[tokio::test]
async fn a_machine_running_a_members_command_outlives_its_idle_time_and_goes_after_it() {
    // A minute lasts a second here: idle 1 s, and 5 s for a machine that
    // has run nothing yet.
    let c = cloud_with(SHOP_CONFIG, &[("MOONLET_TEST_CLOUD_MINUTE_MS", "1000")]).await;
    let _: Value = c.d.call("cloud.set", json!({ "idle_minutes": 1 })).await;
    let (book, session) = busy_member(&c).await;
    let machine = c.ready().await;
    let name = machine["name"].as_str().unwrap();
    // The MacBook's build outlasts every idle time the machine was given.
    let (out, err, status) = run_in(&book, &session, &["sh", "-c", "sleep 7; echo built"]).await;
    assert_eq!((out.as_str(), status), ("built\n", 0), "{err}");
    assert_eq!(err, format!("moonlet: running on {name}\n"));
    // Its idle time starts when the build ends.
    assert_eq!(c.machines().await["machines"][0]["state"], json!("ready"));
    let removed = c.until(machine["id"].as_str().unwrap(), "removed").await;
    assert_eq!(removed["reason"], json!("removed after 1 min idle"));
}

#[tokio::test]
async fn a_members_command_stops_counting_on_its_machine_once_the_member_goes_silent() {
    // The central host drops a member after three missed 500 ms pings.
    let c = cloud_with(SHOP_CONFIG, &[("MOONLET_WORKER_PING_MS", "500")]).await;
    let (book, session) = busy_member(&c).await;
    let machine = c.ready().await;
    let mut app = book.app().await;
    let _: Value = app
        .request(
            "exec.run",
            json!({ "session": session["id"], "argv": ["sh", "-c", "sleep 60"], "cwd": session["path"], "env": {} }),
        )
        .await
        .unwrap();
    // The machine names the MacBook's command while it runs.
    let mut shown = Value::Null;
    for _ in 0..300 {
        shown = c.machines().await["machines"][0].clone();
        if shown["runs"][0]["command"].is_string() {
            break;
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    assert_eq!(shown["id"], machine["id"]);
    assert_eq!(shown["running"], json!(1), "{shown}");
    assert_eq!(shown["runs"][0]["session"], json!("Fix cart"), "{shown}");
    assert_eq!(shown["runs"][0]["host"], json!("Alex's MacBook Pro"), "{shown}");
    assert_eq!(shown["runs"][0]["command"], json!("sh -c 'sleep 60'"), "{shown}");
    // The MacBook freezes, as a crashed or sleeping Mac's link goes silent.
    let book_pid = nix::unistd::Pid::from_raw(book.child.id() as i32);
    nix::sys::signal::kill(book_pid, nix::sys::signal::Signal::SIGSTOP).unwrap();
    let mut left = Value::Null;
    for _ in 0..100 {
        left = c.machines().await["machines"][0].clone();
        if left["running"] == json!(0) {
            break;
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    let _ = nix::sys::signal::kill(book_pid, nix::sys::signal::Signal::SIGCONT);
    assert_eq!((left["running"].clone(), left["runs"].clone()), (json!(0), json!([])), "{left}");
    assert!(left["idle_until"].is_u64(), "{left}");
}

#[tokio::test]
async fn a_members_command_counts_on_its_machine_while_its_copy_is_prepared() {
    let c = cloud().await;
    // With 0, a machine that has run something goes as soon as it is idle.
    let _: Value = c.d.call("cloud.set", json!({ "idle_minutes": 0 })).await;
    let machine = c.ready().await;
    let worker = machine["worker"].as_str().unwrap().to_string();
    // A member's daemon, by hand, that never answers the machine's calls
    // back for the session's files: the prepare goes on. It registers as
    // the worker "intruder", one that takes calls, or the central host
    // would refuse the machine's call back and the prepare end at once.
    let token = pair(&c.d, &c.addr, "Maya's Mac", DeviceKind::Desktop).await;
    let token = common::link_token(&c.addr, &token, INTRUDER_ID).await;
    let mut s = member_link(&c.addr, &token, true, INTRUDER_ID).await;
    let identity = json!({ "origin": null, "root": c.key.trim() });
    let call = json!({ "to": worker, "method": "exec.prepare", "params": {
        "session": "s1", "identity": identity, "session_name": "big-refactor"
    } });
    moonlet_proto::write_frame(
        &mut s,
        &Frame::Json(Message::Request { id: 2, method: "peer.call".into(), params: call }),
    )
    .await
    .unwrap();
    let mut shown = Value::Null;
    for _ in 0..100 {
        shown = c.machines().await["machines"][0].clone();
        if shown["running"] == json!(1) {
            break;
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    let run = &shown["runs"][0];
    assert_eq!((&run["session"], &run["host"]), (&json!("big-refactor"), &json!("intruder")), "{shown}");
    // No command yet: its copy is being prepared.
    assert_eq!(run["command"], Value::Null, "{shown}");
    assert!(run["since"].as_u64().unwrap() >= machine["since"].as_u64().unwrap(), "{shown}");
    assert_eq!(shown["idle_until"], Value::Null, "{shown}");
    // The member goes: its prepare no longer counts.
    drop(s);
    let mut left = Value::Null;
    for _ in 0..100 {
        left = c.machines().await["machines"][0].clone();
        if left["running"] == json!(0) {
            break;
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    assert_eq!(left["runs"], json!([]), "{left}");
    // It ran nothing: it keeps the 5 minutes a machine gets for its first
    // command, from now.
    tokio::time::sleep(Duration::from_millis(500)).await;
    let kept = c.machines().await["machines"][0].clone();
    assert_eq!(kept["state"], json!("ready"), "{kept}");
    let until = kept["idle_until"].as_u64().unwrap();
    let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_millis() as u64;
    assert!(until > now + 4 * 60_000, "{kept}");
}

#[tokio::test]
async fn a_cloud_machine_takes_a_members_command_of_its_own_project_only() {
    let c = cloud().await;
    let machine = c.ready().await;
    let worker = machine["worker"].as_str().unwrap().to_string();
    // A member's daemon, by hand.
    let token = pair(&c.d, &c.addr, "Maya's Mac", DeviceKind::Desktop).await;
    let token = common::link_token(&c.addr, &token, INTRUDER_ID).await;
    let mut s = worker_link(&c.addr, &token, INTRUDER_ID).await;
    let other = json!({ "origin": null, "root": "0123456789abcdef0123456789abcdef01234567" });
    for (id, identity) in [(2, other), (3, Value::Null)] {
        let call = json!({ "to": worker, "method": "exec.prepare", "params": { "session": "s", "identity": identity } });
        assert_eq!(
            ask_link(&mut s, id, "peer.call", call)
                .await
                .map(|(code, _)| code),
            Some("forbidden".to_string())
        );
    }
    // Nor a command the account did not approve for the project.
    let call = json!({ "to": worker, "method": "exec.start", "params": {
        "run": 1, "copy": "x", "argv": ["sh", "run.sh"], "cwd": "", "env": {}, "tree": "", "head": "", "session_path": "", "outputs": []
    } });
    assert_eq!(
        ask_link(&mut s, 4, "peer.call", call)
            .await
            .map(|(code, _)| code),
        Some("not_approved".to_string())
    );
}

#[tokio::test]
async fn a_members_busy_command_starts_an_overflow_machine() {
    let c = cloud().await;
    let _: Value = c
        .d
        .call(
            "cloud.set",
            json!({ "projects": { c.key.clone(): { "overflow": true, "provider": "fake", "type": "small", "location": "here", "image": "none" } } }),
        )
        .await;
    let (book, session) = busy_member(&c).await;
    // No machine yet: it runs on the full MacBook, and one starts.
    let (_, err, status) = run_in(&book, &session, &["sh", "-c", "true"]).await;
    assert_eq!(
        (err.as_str(), status),
        ("moonlet: every host is full (Alex's MacBook Pro 2 of 2). Running on Alex's MacBook Pro anyway.\nmoonlet: running on Alex's MacBook Pro\n", 0)
    );
    for _ in 0..100 {
        if c.machines().await["machines"]
            .as_array()
            .is_some_and(|m| !m.is_empty())
        {
            return;
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    panic!("no overflow machine started: {}", c.machines().await);
}

#[tokio::test]
async fn a_members_cloud_session_waits_for_the_central_hosts_machine() {
    let c = cloud().await;
    let (book, plain) = busy_member(&c).await;
    // A session made with Run heavy commands in the cloud.
    let projects: Value = book.call("project.list", json!({})).await;
    let session: Value = book
        .call(
            "session.create",
            json!({ "project_id": projects[0]["id"], "name": "big-refactor", "agent": "none", "cloud": true }),
        )
        .await;
    let _ = plain;
    let (out, err, status) = run_in(&book, &session, &["sh", "-c", "echo done"]).await;
    assert_eq!((out.as_str(), status), ("done\n", 0), "{err}");
    let machines = c.machines().await;
    let name = machines["machines"][0]["name"].as_str().unwrap();
    let lines: Vec<&str> = err.lines().collect();
    assert_eq!(
        lines[0],
        format!("moonlet: waiting for {name} to start (0:00)"),
        "{err}"
    );
    assert_eq!(
        lines.last().copied(),
        Some(format!("moonlet: running on {name}").as_str()),
        "{err}"
    );
}

#[tokio::test]
async fn the_central_host_checks_a_members_command_for_a_cloud_machine_against_the_accounts_approval()
 {
    let c = cloud().await;
    let machine = c.ready().await;
    let worker = machine["worker"].as_str().unwrap().to_string();
    // The MacBook approved `sh -c` for the account.
    let (_book, _session) = busy_member(&c).await;
    for _ in 0..100 {
        let info: Value = c.d.call("heavy.get", json!({ "project": c.project })).await;
        if info["approved"]["commands"] == json!(["sh -c"]) {
            break;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    // A member's daemon, by hand, that skips its own check.
    let token = pair(&c.d, &c.addr, "Maya's Mac", DeviceKind::Desktop).await;
    let token = common::link_token(&c.addr, &token, INTRUDER_ID).await;
    let mut s = worker_link(&c.addr, &token, INTRUDER_ID).await;
    let start = |argv: Value| {
        json!({ "to": worker, "method": "exec.start", "params": {
            "run": 1, "copy": "x", "argv": argv, "cwd": "", "env": {}, "tree": "", "head": "", "session_path": "", "outputs": []
        } })
    };
    assert_eq!(
        ask_link(
            &mut s,
            2,
            "peer.call",
            start(json!(["rm", "-rf", "/tmp/x"]))
        )
        .await
        .map(|(code, _)| code),
        Some("not_approved".to_string())
    );
    // An approved one still needs the machine prepared for it first.
    assert_eq!(
        ask_link(&mut s, 3, "peer.call", start(json!(["sh", "-c", "true"])))
            .await
            .map(|(code, _)| code),
        Some("forbidden".to_string())
    );
}

#[tokio::test]
async fn a_cloud_machine_gets_a_members_copied_files_when_the_switch_is_on() {
    let c = cloud().await;
    c.ready().await;
    let (book, session) = busy_member(&c).await;
    let tree = PathBuf::from(session["path"].as_str().unwrap());
    std::fs::write(tree.join(".env"), "API_KEY=secret\n").unwrap();
    // The project's files go to cloud machines (X74), set on the MacBook.
    let projects: Value = book.call("project.list", json!({})).await;
    let _: Value = book
        .call(
            "project.copied_files.set",
            json!({ "id": projects[0]["id"], "patterns": [".env"], "cloud": true }),
        )
        .await;
    let (out, err, status) = run_in(&book, &session, &["sh", "-c", "echo ran"]).await;
    assert_eq!((out.as_str(), status), ("ran\n", 0), "{err}");
    let copy = copies_on(&c)[0].clone();
    until_true("the MacBook's .env on the cloud machine", || {
        std::fs::read_to_string(copy.join(".env")).ok().as_deref() == Some("API_KEY=secret\n")
    })
    .await;
}

/// Sends request `id` on `s` and returns its reply, answering pings.
async fn worker_ask(s: &mut tokio::net::TcpStream, id: u64, method: &str, params: Value) -> Message {
    use moonlet_proto::{read_frame, write_frame};
    write_frame(s, &Frame::Json(Message::Request { id, method: method.into(), params })).await.unwrap();
    loop {
        match tokio::time::timeout(Duration::from_secs(20), read_frame(s)).await.expect("no reply") {
            Ok(Some(Frame::Json(m @ Message::Response { id: rid, .. }))) if rid == id => return m,
            Ok(Some(Frame::Json(Message::Request { id: ping, method, .. }))) if method == "worker.ping" => {
                write_frame(s, &Frame::Json(Message::ok(ping, json!({})))).await.unwrap();
            }
            Ok(Some(_)) => {}
            other => panic!("the connection ended: {other:?}"),
        }
    }
}

/// X142 6c: a cloud machine's link is told this host keeps no synced folder
/// for it, and its offer of one is refused. (In `cloud.rs`: the fake
/// provider's join code is how a test makes a cloud machine's token.)
#[tokio::test]
async fn a_cloud_machines_link_is_told_no_synced_folders_and_is_refused_a_folder_offer() {
    use moonlet_proto::{read_frame, write_frame};
    let c = cloud().await;
    let (_, code, name) = unjoined(&c).await;
    let mut s = tokio::net::TcpStream::connect(&c.addr).await.unwrap();
    let auth = Message::Auth { token: None, pair: Some(code), device: Some(name), route: None, kind: None };
    write_frame(&mut s, &Frame::Json(auth)).await.unwrap();
    let Ok(Some(Frame::Json(Message::Authed { token: Some(token), .. }))) = read_frame(&mut s).await else {
        panic!("the join code did not pair")
    };
    let mut s = common::raw(&c.addr, &token, "moonletd-worker").await;
    let reg = common::registration("c0ffee00-0000-4000-8000-0000000000aa", "shop-1");
    let Message::Response { result: Some(r), .. } = worker_ask(&mut s, 1, "worker.register", reg).await else {
        panic!("a cloud machine did not register")
    };
    assert_eq!(r["synced_folders"], json!(false));
    let offer = json!({ "kind": "wiki", "workspace": "any", "size": 10, "transfer": 1 });
    let Message::Response { error: Some(e), .. } = worker_ask(&mut s, 2, "folder.offer", offer).await else {
        panic!("a cloud machine's folder offer was taken")
    };
    assert_eq!(e.code, "forbidden");
}

/// X142 10c: a cloud machine links with the worker id its record keeps,
/// the one it registered first: never another one, which could be a Mac's
/// that has not linked yet.
#[tokio::test]
async fn a_cloud_machine_registers_only_the_worker_id_its_record_keeps() {
    use moonlet_proto::{read_frame, write_frame};
    let c = cloud().await;
    let (_, code, name) = unjoined(&c).await;
    let mut s = tokio::net::TcpStream::connect(&c.addr).await.unwrap();
    let auth = Message::Auth { token: None, pair: Some(code), device: Some(name), route: None, kind: None };
    write_frame(&mut s, &Frame::Json(auth)).await.unwrap();
    let Ok(Some(Frame::Json(Message::Authed { token: Some(token), .. }))) = read_frame(&mut s).await else {
        panic!("the join code did not pair")
    };
    let own = "c0ffee00-0000-4000-8000-0000000000aa";
    let mut first = common::raw(&c.addr, &token, "moonletd-worker").await;
    assert!(matches!(worker_ask(&mut first, 1, "worker.register", common::registration(own, "shop-1")).await, Message::Response { result: Some(_), .. }));
    drop(first);
    let mut other = common::raw(&c.addr, &token, "moonletd-worker").await;
    let Message::Response { error: Some(e), .. } = worker_ask(&mut other, 1, "worker.register", common::registration("7d3f1c2a-5b8e-4e61-9a0f-2c4d6e8b1f37", "shop-1")).await else {
        panic!("a cloud machine took another worker id")
    };
    assert_eq!((e.code.as_str(), e.message.as_str()), ("forbidden", "this link was made for another worker id"));
    let mut again = common::raw(&c.addr, &token, "moonletd-worker").await;
    assert!(matches!(worker_ask(&mut again, 1, "worker.register", common::registration(own, "shop-1")).await, Message::Response { result: Some(_), .. }));
}

/// X142 9b (Kevin a500 item 1): a cloud machine, as its app or its link,
/// neither turns team files on nor purges a page; nor turns team sync on
/// (X127).
#[tokio::test]
async fn a_cloud_machine_never_sets_team_files_or_purges() {
    let c = cloud_with(SHOP_CONFIG, &[common::TEAM_SYNC]).await;
    c.ready().await;
    let token = c.machine_token();
    let ws: Vec<Value> = c.d.call("workspace.list", json!({})).await;
    let ws = ws[0]["id"].as_str().unwrap().to_string();
    for (method, params) in [
        ("team.set_files", json!({ "workspace": ws, "enabled": true })),
        ("team.purge_folder", json!({ "workspace": ws, "path": "team/a.md" })),
        ("team.set_sync", json!({ "workspace": ws, "enabled": true })),
    ] {
        for client in ["moonlet-app", "moonletd-worker"] {
            assert_eq!(as_device_client(&c.addr, &token, client, method, params.clone()).await.as_deref(), Some("forbidden"), "{method} as {client}");
        }
    }
}
