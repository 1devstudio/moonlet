//! What the daemon's end-to-end tests share: scratch daemons and raw
//! tailnet connections. Each test file uses part of it.
#![allow(dead_code)]

pub mod agent;
pub mod logs;

use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::time::{Duration, Instant};

use moonlet_core::client::{Client, wait_for_socket};
use logs::KeepLogs;
use moonlet_proto::{Frame, Message};
use serde_json::{Value, json};

/// A scratch `moonletd` with its own home, killed when dropped.
pub struct Daemon {
    pub home: tempfile::TempDir,
    pub socket: PathBuf,
    pub env: Vec<(String, String)>,
    pub child: Child,
    /// The `moonletd` it runs.
    pub exe: PathBuf,
    /// Scratch folders the daemon uses outside its home, such as its fake
    /// agents' (central_copies.rs): they go with the last daemon that
    /// holds them.
    pub also: Vec<std::sync::Arc<tempfile::TempDir>>,
}

/// The login shell of the tests' daemons: `/bin/sh` with this test's PATH,
/// and never as a login shell, so a start doesn't wait for the rc files of
/// whoever runs the tests: on a busy Mac those took longer than a test waits.
fn small_shell() -> &'static Path {
    static SHELL: std::sync::OnceLock<PathBuf> = std::sync::OnceLock::new();
    SHELL.get_or_init(|| {
        use std::os::unix::fs::PermissionsExt;
        let path = std::env::var("PATH").unwrap_or_default().replace('\'', r"'\''");
        let script = format!(
            "#!/bin/sh\nPATH='{path}'; export PATH\ncase \"$1\" in\n  -l) shift ;;\n  -lic) shift; set -- -ic \"$@\" ;;\n  -lc) shift; set -- -c \"$@\" ;;\nesac\nexec /bin/sh \"$@\"\n"
        );
        // Whole or not at all: test processes run side by side.
        let dir = Path::new(env!("CARGO_TARGET_TMPDIR")).join("small-shell");
        std::fs::create_dir_all(&dir).unwrap();
        let mine = dir.join(format!("sh.{}", std::process::id()));
        std::fs::write(&mine, script).unwrap();
        std::fs::set_permissions(&mine, std::fs::Permissions::from_mode(0o755)).unwrap();
        std::fs::rename(&mine, dir.join("sh")).unwrap();
        dir.join("sh")
    })
}

fn spawn(exe: &Path, home: &Path, socket: &Path, env: &[(String, String)]) -> Child {
    let mut daemon = Command::new(exe);
    // A test that gives any of these is about the login shell, or has rc
    // files or a PATH of its own: its daemon runs the shell it would.
    if !env.iter().any(|(k, _)| ["SHELL", "HOME", "PATH"].contains(&k.as_str())) {
        daemon.env("SHELL", small_shell());
    }
    daemon
        .arg("daemon")
        .env("MOONLET_HOME", home)
        .env("MOONLET_SOCK", socket)
        // This test counts as the app when it sends the credential (X75).
        .env("MOONLET_TEST_APP_EXE", std::env::current_exe().unwrap())
        .env("MOONLET_EXIT_WITH", std::process::id().to_string())
        // Never the real `tailscale` (X39); a test may name a stub.
        .env("MOONLET_TAILSCALE", "/nonexistent/tailscale")
        // Never the real network for git: an https origin asks a proxy that
        // refuses at once (the origin keeps its name, and a `url.insteadOf`
        // rule to a local folder never uses http), and ssh never connects.
        // A test may set its own.
        .env("GIT_CONFIG_COUNT", "1")
        .env("GIT_CONFIG_KEY_0", "http.proxy")
        .env("GIT_CONFIG_VALUE_0", "http://127.0.0.1:9")
        .env("GIT_SSH_COMMAND", "/usr/bin/false")
        .envs(env.iter().map(|(k, v)| (k.as_str(), v.as_str())))
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .keep_logs(home)
        .spawn()
        .unwrap()
}

impl Daemon {
    pub async fn start(home: tempfile::TempDir, env: &[(&str, &str)]) -> Daemon {
        Daemon::start_from(Path::new(env!("CARGO_BIN_EXE_moonletd")), home, env).await
    }

    /// [`Self::start`] with the `moonletd` at `exe`, such as a copy of the
    /// built one where an installed daemon would be.
    pub async fn start_from(exe: &Path, home: tempfile::TempDir, env: &[(&str, &str)]) -> Daemon {
        let socket = home.path().join("run").join("d.sock");
        let env: Vec<(String, String)> = env
            .iter()
            .map(|(k, v)| (k.to_string(), v.to_string()))
            .collect();
        let child = spawn(exe, home.path(), &socket, &env);
        wait_for_socket(&socket, Duration::from_secs(15))
            .await
            .unwrap();
        Daemon {
            home,
            socket,
            env,
            child,
            exe: exe.to_path_buf(),
            also: Vec::new(),
        }
    }

    /// Stops the daemon; [`Self::restart`] starts it again.
    pub fn stop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }

    /// Stops the daemon and starts it again on the same home.
    pub async fn restart(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
        let _ = std::fs::remove_file(&self.socket);
        self.child = spawn(&self.exe, self.home.path(), &self.socket, &self.env);
        wait_for_socket(&self.socket, Duration::from_secs(15))
            .await
            .unwrap();
    }

    /// Another daemon, the `moonletd` at `exe`, started on the same home
    /// while this one runs.
    pub fn beside(&self, exe: &Path) -> Child {
        spawn(exe, self.home.path(), &self.socket, &self.env)
    }

    /// This Mac's app: it sends the credential its daemon wrote (X75).
    pub async fn app(&self) -> Client {
        Client::connect_app(&self.socket, self.home.path())
            .await
            .unwrap()
    }

    pub async fn call<T: serde::de::DeserializeOwned>(&self, method: &str, params: Value) -> T {
        self.app().await.request(method, params).await.unwrap()
    }

    /// [`Self::call`], giving the daemon's error instead of panicking.
    pub async fn try_call(&self, method: &str, params: Value) -> Result<Value, String> {
        self.app()
            .await
            .request::<Value, Value>(method, params)
            .await
            .map_err(|e| e.to_string())
    }
}

impl Drop for Daemon {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

/// A port nothing listens on yet, so a restarted daemon keeps its address.
pub fn free_port() -> u16 {
    std::net::TcpListener::bind("127.0.0.1:0")
        .unwrap()
        .local_addr()
        .unwrap()
        .port()
}

/// The worker id of the central host [`central`] starts.
pub const CENTRAL_ID: &str = "0f6c2a9e-9d2b-4f5e-8f1a-2b3c4d5e6f70";

/// What lets a daemon use team sync, which it can't without (X127).
pub const TEAM_SYNC: (&str, &str) = ("MOONLET_TEST_TEAM_SYNC", "1");

/// The central host `studio-mini`, worker [`CENTRAL_ID`], with tailnet
/// access on 127.0.0.1 (`MOONLET_MOBILE_ADDRS`) instead of a Tailscale
/// address, pinging its workers every 200 ms. `extra_env` adds to its
/// environment, a name given again winning. Gives it and its address.
pub async fn central(extra_env: &[(&str, &str)]) -> (Daemon, String) {
    central_prepared(|_| {}, extra_env).await
}

/// [`central`], with `prepare` filling its home first: a `link.json` it
/// writes names the host instead.
pub async fn central_prepared(prepare: impl Fn(&Path), extra_env: &[(&str, &str)]) -> (Daemon, String) {
    for _ in 0..5 {
        let home = tempfile::tempdir().unwrap();
        // A fixed name, as members call it, never this Mac's.
        std::fs::write(home.path().join("link.json"), json!({ "central": null, "worker": { "id": CENTRAL_ID, "name": "studio-mini", "enabled": false } }).to_string()).unwrap();
        prepare(home.path());
        let port = free_port();
        std::fs::write(home.path().join("mobile.json"), format!(r#"{{ "enabled": true, "port": {port} }}"#)).unwrap();
        let env: Vec<(&str, &str)> = [("MOONLET_MOBILE_ADDRS", "127.0.0.1"), ("MOONLET_WORKER_PING_MS", "200")].into_iter().chain(extra_env.iter().copied()).collect();
        let d = Daemon::start(home, &env).await;
        let addr = format!("127.0.0.1:{port}");
        for _ in 0..40 {
            if listens(&d, &addr).await {
                return (d, addr);
            }
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
    }
    panic!("the central host never listened");
}

/// Whether `d` listens for paired devices on `addr`.
pub async fn listens(d: &Daemon, addr: &str) -> bool {
    let st: Value = d.call("mobile.status", json!({})).await;
    st["listening"].as_array().is_some_and(|l| l.contains(&json!(addr)))
}

/// Waits until `d`, started again, listens on `addr` again.
pub async fn listening_again(d: &Daemon, addr: &str) {
    within(Duration::from_secs(10), "listening again", || listens(d, addr)).await;
}

/// A connection by hand to a tailnet listener: authenticated with `token`,
/// saying hello as `client`.
pub async fn raw(addr: &str, token: &str, client: &str) -> tokio::net::TcpStream {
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
    assert!(matches!(
        read_frame(&mut s).await.unwrap(),
        Some(Frame::Json(Message::Authed { .. }))
    ));
    let hello = Message::Hello {
        protocol: moonlet_proto::PROTOCOL_VERSION,
        client: client.into(),
        app_token: None,
    };
    write_frame(&mut s, &Frame::Json(hello)).await.unwrap();
    assert!(matches!(
        read_frame(&mut s).await.unwrap(),
        Some(Frame::Json(Message::Welcome { .. }))
    ));
    s
}

/// A worker link made for worker id `id`, asked over a connection of the
/// Mac's plain paired token `token` (`replace: false`: the paired token
/// keeps working). A Mac registers `id` with this token on a new
/// connection, as a member's daemon does.
pub async fn link_token(addr: &str, token: &str, id: &str) -> String {
    use moonlet_proto::{read_frame, write_frame};
    let mut s = raw(addr, token, "moonletd-worker").await;
    let req = Message::Request {
        id: 1,
        method: "worker.credential".into(),
        params: json!({ "replace": false, "worker": id }),
    };
    write_frame(&mut s, &Frame::Json(req)).await.unwrap();
    loop {
        match tokio::time::timeout(Duration::from_secs(20), read_frame(&mut s))
            .await
            .expect("no reply")
        {
            Ok(Some(Frame::Json(Message::Response { id: 1, result: Some(r), .. }))) => {
                return r["token"].as_str().expect("a token").to_string();
            }
            Ok(Some(Frame::Json(Message::Response { id: 1, error, .. }))) => {
                panic!("worker.credential refused: {error:?}")
            }
            Ok(Some(Frame::Json(Message::Request { id: ping, method, .. }))) if method == "worker.ping" => {
                write_frame(&mut s, &Frame::Json(Message::ok(ping, json!({})))).await.unwrap();
            }
            Ok(Some(_)) => {}
            other => panic!("the connection ended: {other:?}"),
        }
    }
}

/// [`raw`] with the worker link made for `id` from the paired `token`: the
/// connection a Mac registers `id` on.
pub async fn raw_linked(addr: &str, token: &str, id: &str, client: &str) -> tokio::net::TcpStream {
    let link = link_token(addr, token, id).await;
    raw(addr, &link, client).await
}

/// Puts `token` for studio-mini at `addr` in the host list of the app
/// whose home is `home` (X57), as the app keeps the token it paired with
/// before it hands it to its daemon's link (X41).
pub fn keep_in_app_hosts(home: &Path, addr: &str, token: &str) {
    std::fs::write(
        home.join("app-hosts.json"),
        json!({ "remotes": [], "tailnet": [{ "id": "studio-mini", "device_id": "d1", "addrs": [addr], "token": token }] })
            .to_string(),
    )
    .unwrap();
}

/// Puts studio-mini at `addr` in the app's host list as the app keeps it
/// once its token is in the Keychain: no token, only the token's SHA-256
/// in hex (X57).
pub fn keep_in_app_hosts_without_the_token(home: &Path, addr: &str, token: &str) {
    use sha2::Digest;
    let digest: String = sha2::Sha256::digest(token.as_bytes()).iter().map(|b| format!("{b:02x}")).collect();
    std::fs::write(
        home.join("app-hosts.json"),
        json!({ "remotes": [], "tailnet": [{ "id": "studio-mini", "device_id": "d1", "addrs": [addr], "token": "", "token_sha256": digest }] })
            .to_string(),
    )
    .unwrap();
}

/// What a worker's daemon sends to register as `id`.
pub fn registration(id: &str, name: &str) -> Value {
    json!({ "id": id, "name": name, "os": "macos", "arch": "arm64", "cores": 10, "version": "0.1.32", "projects": [] })
}

pub fn now_ms() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_millis() as u64
}

/// A `TZ` that puts this moment at `at_s` seconds past local midnight,
/// with how far east of UTC it is: what moves a daemon's night hour and
/// its routines' times, as no test hook does.
pub fn tz_at(at_s: i64) -> (String, i64) {
    let now_s = (now_ms() / 1000) as i64;
    let east = (at_s - now_s.rem_euclid(86_400) + 43_200).rem_euclid(86_400) - 43_200;
    // POSIX counts west of UTC.
    let (sign, west) = if east > 0 { ('-', east) } else { ('+', -east) };
    (format!("MLT{sign}{}:{:02}:{:02}", west / 3600, west / 60 % 60, west % 60), east)
}

/// Waits up to `limit` for `get` to give a value; returns it.
pub async fn within_value<T, F, Fut>(limit: Duration, what: &str, mut get: F) -> T
where
    F: FnMut() -> Fut,
    Fut: std::future::Future<Output = Option<T>>,
{
    let start = Instant::now();
    while start.elapsed() < limit {
        if let Some(v) = get().await {
            return v;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    panic!("{what} did not happen within {limit:?}");
}

/// Waits up to `limit` for `ok`; returns how long it took.
pub async fn within<F, Fut>(limit: Duration, what: &str, mut ok: F) -> Duration
where
    F: FnMut() -> Fut,
    Fut: std::future::Future<Output = bool>,
{
    let start = Instant::now();
    while start.elapsed() < limit {
        if ok().await {
            return start.elapsed();
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    panic!("{what} did not happen within {limit:?}");
}

/// Writes a change to record `id` of `kind` into `d`'s own account log,
/// as any process of the user's on that member could while its daemon is
/// stopped, then starts the daemon again: a change its app never asked for,
/// which the daemon sends its central host as its own (X68).
pub async fn write_into_own_log(d: &mut Daemon, kind: &str, id: &str, field: &str, value: Value) {
    d.stop();
    let path = d.home.path().join("account.json");
    let mut log: Value = serde_json::from_slice(&std::fs::read(&path).unwrap()).unwrap();
    let member = log["member"].as_str().unwrap().to_string();
    let seq = log["changes"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|c| c["stamp"]["member"] == json!(member))
        .filter_map(|c| c["seq"].as_u64())
        .max()
        .unwrap_or(0)
        + 1;
    log["changes"].as_array_mut().unwrap().push(json!({
        "stamp": { "ms": now_ms(), "n": 0, "member": member },
        "seq": seq,
        "kind": kind,
        "id": id,
        "op": { "set": { "field": field, "value": value } },
    }));
    std::fs::write(&path, serde_json::to_vec(&log).unwrap()).unwrap();
    d.restart().await;
}

/// A file the daemon cannot save while this is held: made immutable
/// (`chflags uchg`), so a rename over it fails whatever temp file the save
/// went through. Made, as `{}`, if it is not there yet. Dropping it lets
/// the daemon save again, even when the test fails.
pub struct Unsaveable(PathBuf);

impl Unsaveable {
    pub fn new(file: PathBuf) -> Unsaveable {
        if !file.exists() {
            std::fs::write(&file, "{}").unwrap();
        }
        let set = Command::new("chflags").arg("uchg").arg(&file).status().unwrap();
        assert!(set.success(), "chflags uchg {}", file.display());
        Unsaveable(file)
    }
}

impl Drop for Unsaveable {
    fn drop(&mut self) {
        let _ = Command::new("chflags").arg("nouchg").arg(&self.0).status();
    }
}
