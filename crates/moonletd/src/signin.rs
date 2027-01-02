//! Sign-ins that come back to localhost (X75). When a command on a member
//! opens a sign-in whose `redirect_uri` is a loopback port it listens on
//! itself, the member registers a **callback** for that port. The Mac whose
//! app opens the URL listens on its own loopback `<port>`, and passes each
//! request the browser makes there to the member, which hands it to the
//! command's port and answers what the command answered.

use moonlet_core::open_files::ChildLimit;
use std::collections::BTreeMap;
use std::sync::Mutex;
use std::time::{Duration, Instant};

use anyhow::{Context, Result, bail};
use tokio::io::{AsyncReadExt, AsyncWriteExt};

/// How long a callback, and the forward for it, lasts at most.
pub const LIFETIME: Duration = Duration::from_secs(10 * 60);
/// How long a member's relay of a sign-in waits for its end: past
/// [`LIFETIME`], so the end of one stopped then still comes back.
pub const RELAY_WAIT: Duration = Duration::from_secs(11 * 60);

/// How long a sign-in run waits for its command to end before it stops
/// it: [`LIFETIME`]. Tests set less.
pub fn run_wait() -> Duration {
    std::env::var("MOONLET_TEST_SIGNIN_WAIT_MS")
        .ok()
        .and_then(|v| v.parse().ok())
        .map_or(LIFETIME, Duration::from_millis)
}
/// The most a request or an answer through a forward may be.
const MAX_BYTES: usize = 1024 * 1024;
/// How long a forwarded request waits for the command's answer.
const ANSWER_TIMEOUT: Duration = Duration::from_secs(15);

/// The pids `lsof -Fpn` lists as listening, from its output.
#[cfg_attr(target_os = "linux", allow(dead_code))]
pub fn listeners(lsof: &str) -> Vec<u32> {
    lsof.lines()
        .filter_map(|l| l.strip_prefix('p'))
        .filter_map(|p| p.trim().parse().ok())
        .collect()
}

/// The socket inodes `/proc/net/tcp` or `/proc/net/tcp6` lists as
/// listening on port `port`, from its text.
#[cfg_attr(not(target_os = "linux"), allow(dead_code))]
pub fn listening_inodes(proc_net_tcp: &str, port: u16) -> Vec<u64> {
    proc_net_tcp
        .lines()
        .filter_map(|l| {
            let f: Vec<&str> = l.split_whitespace().collect();
            let local = f.get(1)?.rsplit_once(':')?.1;
            let listen = *f.get(3)? == "0A";
            (listen && u16::from_str_radix(local, 16).ok()? == port)
                .then(|| f.get(9)?.parse().ok())
                .flatten()
        })
        .collect()
}

/// The parent pid in a `/proc/<pid>/stat` line.
#[cfg_attr(not(target_os = "linux"), allow(dead_code))]
pub fn parent_in_stat(stat: &str) -> Option<u32> {
    // The command's name, in parentheses, may hold spaces or parentheses.
    let rest = &stat[stat.rfind(')')? + 1..];
    rest.split_whitespace().nth(1)?.parse().ok()
}

/// The pids listening on TCP port `port` on this machine, from `lsof`.
#[cfg(not(target_os = "linux"))]
async fn listening(port: u16) -> Vec<u32> {
    let out = tokio::process::Command::new("lsof")
        .original_open_files()
        .args(["-nP", &format!("-iTCP:{port}"), "-sTCP:LISTEN", "-Fpn"])
        .stdin(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .output()
        .await;
    match out {
        Ok(o) => listeners(&String::from_utf8_lossy(&o.stdout)),
        Err(e) => {
            tracing::warn!("cannot run lsof to find a sign-in's listener: {e}");
            Vec::new()
        }
    }
}

/// The pids listening on TCP port `port` on this machine, from `/proc`:
/// a Linux host may have neither `lsof` nor `ps`.
#[cfg(target_os = "linux")]
async fn listening(port: u16) -> Vec<u32> {
    tokio::task::spawn_blocking(move || {
        let inodes: Vec<u64> = ["/proc/net/tcp", "/proc/net/tcp6"]
            .iter()
            .filter_map(|f| std::fs::read_to_string(f).ok())
            .flat_map(|t| listening_inodes(&t, port))
            .collect();
        if inodes.is_empty() {
            return Vec::new();
        }
        let sockets: Vec<String> = inodes.iter().map(|i| format!("socket:[{i}]")).collect();
        let Ok(procs) = std::fs::read_dir("/proc") else {
            return Vec::new();
        };
        procs
            .flatten()
            .filter_map(|e| e.file_name().to_str()?.parse::<u32>().ok())
            .filter(|pid| {
                std::fs::read_dir(format!("/proc/{pid}/fd")).is_ok_and(|fds| {
                    fds.flatten().any(|fd| {
                        std::fs::read_link(fd.path())
                            .is_ok_and(|l| sockets.iter().any(|s| l.as_os_str() == s.as_str()))
                    })
                })
            })
            .collect()
    })
    .await
    .unwrap_or_default()
}

/// The parent of `pid`, from `ps`.
#[cfg(not(target_os = "linux"))]
async fn parent_of(pid: u32) -> Option<u32> {
    let out = tokio::process::Command::new("ps")
        .original_open_files()
        .args(["-o", "ppid=", "-p", &pid.to_string()])
        .stdin(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .output()
        .await
        .ok()?;
    String::from_utf8_lossy(&out.stdout).trim().parse().ok()
}

/// The parent of `pid`, from `/proc/<pid>/stat`.
#[cfg(target_os = "linux")]
async fn parent_of(pid: u32) -> Option<u32> {
    let stat = tokio::fs::read_to_string(format!("/proc/{pid}/stat"))
        .await
        .ok()?;
    parent_in_stat(&stat)
}

/// `pid` and its ancestors, up to but not including `stop` (the daemon,
/// which started the terminal or agent); none unless `stop` is one of its
/// ancestors, so only a process of a terminal or agent of this daemon has
/// any.
pub(crate) async fn lineage(pid: u32, stop: u32) -> Vec<u32> {
    let mut out = Vec::new();
    let mut at = pid;
    while out.len() < 64 {
        if at == stop {
            return out;
        }
        if at <= 1 {
            break;
        }
        out.push(at);
        match parent_of(at).await {
            Some(p) => at = p,
            None => break,
        }
    }
    Vec::new()
}

/// Whether one of `listening` is `caller` or an ancestor of it, below the
/// daemon: the command that opened the URL listens for its own sign-in.
pub fn listens_itself(listening: &[u32], lineage: &[u32]) -> bool {
    listening.iter().any(|p| lineage.contains(p))
}

/// A sign-in that waits for the browser to come back to its port.
#[derive(Debug, Clone)]
struct Callback {
    until: Instant,
    /// The command's processes that listened on the port when it opened
    /// the sign-in: the callback lasts only while one of them still does.
    pids: Vec<u32>,
    /// The secret only the Mac it is shown on has: a `tunnel.open`
    /// without it never reaches the port.
    key: String,
}

/// A new callback key: 32 random bytes, as hex.
fn new_key() -> Option<String> {
    use std::io::Read;
    let mut bytes = [0u8; 32];
    std::fs::File::open("/dev/urandom")
        .and_then(|mut f| f.read_exact(&mut bytes))
        .ok()?;
    Some(moonlet_core::hash::hex(&bytes))
}

/// Whether `sent` is `key`, in a time that says nothing about how much of
/// it matched.
fn same_key(key: &str, sent: &str) -> bool {
    key.len() == sent.len()
        && key
            .bytes()
            .zip(sent.bytes())
            .fold(0u8, |diff, (a, b)| diff | (a ^ b))
            == 0
}

/// This member's callbacks, by port.
#[derive(Default)]
pub struct Callbacks {
    list: Mutex<BTreeMap<u16, Callback>>,
    /// In unit tests: where a check stops after asking what listens.
    #[cfg(test)]
    paused: Mutex<Option<std::sync::Arc<Pause>>>,
}

/// In unit tests: a check of a callback that stopped after asking what
/// listens says so with `reached`, and goes on once `resume` is notified.
#[cfg(test)]
#[derive(Default)]
struct Pause {
    reached: tokio::sync::Notify,
    resume: tokio::sync::Notify,
}

impl Callbacks {
    /// Registers a callback for the port `url` comes back to, when the
    /// process `caller` (the CLI that `moonlet-open` ran) or one of its
    /// ancestors below this daemon listens on it. Gives the port, and the
    /// key a `tunnel.open` for it needs.
    pub async fn register(&self, url: &str, caller: Option<u32>) -> Option<(u16, String)> {
        self.register_below(url, caller?, std::process::id()).await
    }

    /// [`Self::register`], `daemon` being the process that started the
    /// terminal or agent: neither it nor its own ports ever count.
    async fn register_below(&self, url: &str, caller: u32, daemon: u32) -> Option<(u16, String)> {
        let port = moonlet_core::browser::redirect_port(url)?;
        let lineage = lineage(caller, daemon).await;
        let listening: Vec<u32> = listening(port)
            .await
            .into_iter()
            .filter(|p| *p != daemon)
            .collect();
        if port < 1024 || !listens_itself(&listening, &lineage) {
            return None;
        }
        let pids = listening
            .into_iter()
            .filter(|p| lineage.contains(p))
            .collect();
        let key = new_key()?;
        self.list.lock().unwrap().insert(
            port,
            Callback {
                until: Instant::now() + LIFETIME,
                pids,
                key: key.clone(),
            },
        );
        Some((port, key))
    }

    /// Whether port `port` has a callback still waiting for key `key`:
    /// registered with that key, not timed out, and something still
    /// listening on it.
    pub async fn waiting(&self, port: u16, key: &str) -> bool {
        let pids = {
            let mut list = self.list.lock().unwrap();
            list.retain(|_, c| c.until > Instant::now());
            match list.get(&port) {
                Some(c) if same_key(&c.key, key) => c.pids.clone(),
                _ => return false,
            }
        };
        // The same process still listens: another that took the port since
        // is never reached.
        let still = listening(port).await.iter().any(|p| pids.contains(p));
        #[cfg(test)]
        {
            let paused = self.paused.lock().unwrap().clone();
            if let Some(p) = paused {
                p.reached.notify_one();
                p.resume.notified().await;
            }
        }
        if !still {
            // Only the callback just checked: another sign-in may have
            // registered for the port while `lsof` ran.
            let mut list = self.list.lock().unwrap();
            if list.get(&port).is_some_and(|c| same_key(&c.key, key)) {
                list.remove(&port);
            }
            return false;
        }
        true
    }
}

/// One HTTP request read from `stream`: its head, and its body as its
/// `Content-Length` says.
async fn read_request(stream: &mut tokio::net::TcpStream) -> Result<Vec<u8>> {
    let mut buf = Vec::new();
    let mut chunk = [0u8; 8192];
    loop {
        let n = stream.read(&mut chunk).await?;
        if n == 0 {
            break;
        }
        buf.extend_from_slice(&chunk[..n]);
        if buf.len() > MAX_BYTES {
            bail!("the request is too big");
        }
        if let Some(end) = buf.windows(4).position(|w| w == b"\r\n\r\n") {
            let head = String::from_utf8_lossy(&buf[..end]).to_ascii_lowercase();
            let body: usize = head
                .lines()
                .find_map(|l| l.strip_prefix("content-length:"))
                .and_then(|v| v.trim().parse().ok())
                .unwrap_or(0);
            if buf.len() >= end + 4 + body {
                break;
            }
        }
    }
    Ok(buf)
}

/// `request` with its `Connection` header made `close`: the browser asks
/// to keep its connection, but the command's answer ends where it closes.
fn closing(request: &[u8]) -> Vec<u8> {
    let Some(end) = request.windows(4).position(|w| w == b"\r\n\r\n") else {
        return request.to_vec();
    };
    let head = String::from_utf8_lossy(&request[..end]);
    let mut lines = head.split("\r\n");
    let mut out = String::from(lines.next().unwrap_or_default());
    for line in lines {
        let name = line.split(':').next().unwrap_or_default().trim();
        if !name.eq_ignore_ascii_case("connection") && !name.eq_ignore_ascii_case("keep-alive") {
            out.push_str("\r\n");
            out.push_str(line);
        }
    }
    out.push_str("\r\nConnection: close\r\n\r\n");
    let mut out = out.into_bytes();
    out.extend_from_slice(&request[end + 4..]);
    out
}

/// Hands `request` to this machine's `127.0.0.1:<port>`, or `[::1]:<port>`
/// when the command listens there only, and gives what it answered, until
/// it closes the connection.
pub async fn answer(port: u16, request: &[u8]) -> Result<Vec<u8>> {
    let run = async {
        let mut s = match tokio::net::TcpStream::connect(("127.0.0.1", port)).await {
            Ok(s) => s,
            Err(_) => tokio::net::TcpStream::connect(("::1", port))
                .await
                .with_context(|| format!("nothing answers on port {port}"))?,
        };
        s.write_all(&closing(request)).await?;
        let mut out = Vec::new();
        let mut chunk = [0u8; 8192];
        loop {
            let n = s.read(&mut chunk).await?;
            if n == 0 {
                break;
            }
            out.extend_from_slice(&chunk[..n]);
            if out.len() > MAX_BYTES {
                bail!("the answer is too big");
            }
        }
        Ok(out)
    };
    tokio::time::timeout(ANSWER_TIMEOUT, run)
        .await
        .context("the command did not answer")?
}

/// What a forward hands a request to: the member's port, over the link.
pub type Pass = std::sync::Arc<
    dyn Fn(Vec<u8>) -> moonlet_link::BoxFuture<'static, Result<Vec<u8>, moonlet_proto::RpcError>>
        + Send
        + Sync,
>;

/// Binds this Mac's `127.0.0.1:<port>`, and `[::1]:<port>` where the Mac
/// has IPv6, for a browser that goes back to `localhost` or `[::1]`. An
/// error when either is taken here.
async fn bind_loopback(
    port: u16,
) -> std::io::Result<(tokio::net::TcpListener, Option<tokio::net::TcpListener>)> {
    let v4 = tokio::net::TcpListener::bind(("127.0.0.1", port)).await?;
    let v6 = match tokio::net::TcpListener::bind(("::1", port)).await {
        Ok(l) => Some(l),
        Err(e) if e.kind() == std::io::ErrorKind::AddrInUse => return Err(e),
        Err(_) => None,
    };
    Ok((v4, v6))
}

/// The next connection on either of a forward's listeners.
async fn accept(
    v4: &tokio::net::TcpListener,
    v6: Option<&tokio::net::TcpListener>,
) -> std::io::Result<tokio::net::TcpStream> {
    match v6 {
        Some(v6) => tokio::select! {
            a = v4.accept() => a.map(|(s, _)| s),
            a = v6.accept() => a.map(|(s, _)| s),
        },
        None => v4.accept().await.map(|(s, _)| s),
    }
}

/// Where a forward hands its requests now: the latest sign-in shown for
/// its port, always of the one member the forward was made for.
struct Target {
    /// The member whose command the browser comes back to, by worker id.
    member: String,
    pass: Pass,
    /// Counts the sign-ins shown for the port: a `gone` for an earlier one
    /// ends nothing.
    shown: u64,
    /// [`LIFETIME`] from when the forward was made: a later sign-in never
    /// extends it.
    until: Instant,
}

type Slot = std::sync::Arc<Mutex<Target>>;

/// This Mac's forwards, by port. A sign-in shown again, or another of the
/// same member's that comes back to the same port while an earlier one's
/// forward still listens, goes through that forward instead of finding the
/// port taken. Another member's finds it taken: it never gets a callback
/// meant for the first member's command.
#[derive(Default)]
pub struct Forwards {
    list: std::sync::Arc<Mutex<BTreeMap<u16, Slot>>>,
}

impl Forwards {
    /// Listens on this Mac's loopback `<port>` for [`LIFETIME`], passing
    /// each request to `pass`, member `member`'s, until it answers `gone`
    /// (the command stopped listening). An error when something else has
    /// the port here, another member's forward too.
    pub async fn open(&self, port: u16, member: &str, pass: Pass) -> std::io::Result<()> {
        let pass = match self.reuse(port, member, pass) {
            Ok(()) => return Ok(()),
            Err(pass) => pass,
        };
        let (v4, v6) = match bind_loopback(port).await {
            Ok(l) => l,
            // Another sign-in's forward started meanwhile.
            Err(e) => return self.reuse(port, member, pass).map_err(|_| e),
        };
        let slot: Slot = std::sync::Arc::new(Mutex::new(Target {
            member: member.to_string(),
            pass,
            shown: 0,
            until: Instant::now() + LIFETIME,
        }));
        self.list.lock().unwrap().insert(port, slot.clone());
        tokio::spawn(run(port, v4, v6, slot, self.list.clone()));
        Ok(())
    }

    /// Points the forward listening on `port` for member `member`, if any,
    /// at `pass`, until the forward's own end.
    fn reuse(&self, port: u16, member: &str, pass: Pass) -> Result<(), Pass> {
        let list = self.list.lock().unwrap();
        let Some(slot) = list.get(&port) else {
            return Err(pass);
        };
        let mut t = slot.lock().unwrap();
        if t.member != member {
            return Err(pass);
        }
        t.pass = pass;
        t.shown += 1;
        Ok(())
    }
}

/// Ends the forward in `slot` when `over` holds for it: it leaves `list`.
fn end_if(
    list: &Mutex<BTreeMap<u16, Slot>>,
    port: u16,
    slot: &Slot,
    over: impl Fn(&Target) -> bool,
) -> bool {
    let mut list = list.lock().unwrap();
    if !over(&slot.lock().unwrap()) {
        return false;
    }
    if list
        .get(&port)
        .is_some_and(|s| std::sync::Arc::ptr_eq(s, slot))
    {
        list.remove(&port);
    }
    true
}

/// A forward's connections, until it ends.
async fn run(
    port: u16,
    v4: tokio::net::TcpListener,
    v6: Option<tokio::net::TcpListener>,
    slot: Slot,
    list: std::sync::Arc<Mutex<BTreeMap<u16, Slot>>>,
) {
    let done = std::sync::Arc::new(tokio::sync::Notify::new());
    loop {
        let left = slot
            .lock()
            .unwrap()
            .until
            .saturating_duration_since(Instant::now());
        let accepted = tokio::select! {
            a = tokio::time::timeout(left, accept(&v4, v6.as_ref())) => a,
            _ = done.notified() => return,
        };
        let mut stream = match accepted {
            Ok(Ok(s)) => s,
            Ok(Err(_)) => {
                end_if(&list, port, &slot, |_| true);
                return;
            }
            Err(_) => {
                if end_if(&list, port, &slot, |t| t.until <= Instant::now()) {
                    return;
                }
                continue;
            }
        };
        let (pass, shown) = {
            let t = slot.lock().unwrap();
            (t.pass.clone(), t.shown)
        };
        let (list, slot, done) = (list.clone(), slot.clone(), done.clone());
        // Each connection on its own, and never longer than a request
        // takes: a browser that holds one open stops nothing.
        tokio::spawn(async move {
            let request =
                match tokio::time::timeout(ANSWER_TIMEOUT, read_request(&mut stream)).await {
                    Ok(Ok(r)) => r,
                    _ => return,
                };
            match pass(request).await {
                Ok(answer) => {
                    let _ = stream.write_all(&answer).await;
                    let _ = stream.shutdown().await;
                }
                Err(e) => {
                    let _ = stream
                        .write_all(b"HTTP/1.1 502 Bad Gateway\r\nContent-Length: 0\r\nConnection: close\r\n\r\n")
                        .await;
                    if (e.code == "gone" || e.code == "forbidden")
                        && end_if(&list, port, &slot, |t| t.shown == shown)
                    {
                        done.notify_one();
                    }
                }
            }
        });
    }
}

/// Sign-ins whose forward's port was taken on this Mac, by URL, for
/// Retry, until their callback would have lapsed.
#[derive(Default)]
pub struct Taken {
    list: Mutex<BTreeMap<String, (Instant, moonlet_proto::methods::BrowserShow)>>,
}

impl Taken {
    /// Keeps `show` for Retry, at `now`.
    pub fn keep(&self, show: moonlet_proto::methods::BrowserShow, now: Instant) {
        let mut list = self.list.lock().unwrap();
        list.retain(|_, (until, _)| *until > now);
        list.insert(show.url.clone(), (now + LIFETIME, show));
    }

    /// The sign-in for `url` that waits for Retry at `now`, no longer kept.
    pub fn take(&self, url: &str, now: Instant) -> Option<moonlet_proto::methods::BrowserShow> {
        let mut list = self.list.lock().unwrap();
        list.retain(|_, (until, _)| *until > now);
        list.remove(url).map(|(_, show)| show)
    }
}

/// Sign-ins that Sign in on every member started (X75), by the member each
/// runs on and its terminal there, with the member that started it: on a
/// member, its own sign-ins; on the central host, those it relays, so only
/// the Mac that started one follows its terminal or waits for its end.
/// Each lapses a minute after its command would have been stopped.
#[derive(Default)]
pub struct Started {
    list: Mutex<std::collections::HashMap<(String, u32), (String, Instant)>>,
}

impl Started {
    /// Sign-in `terminal` on `member`, started by member `by` at `now`.
    pub fn start(&self, member: &str, terminal: u32, by: &str, now: Instant) {
        let mut list = self.list.lock().unwrap();
        list.retain(|_, (_, until)| *until > now);
        let until = now + run_wait() + Duration::from_secs(60);
        list.insert((member.to_string(), terminal), (by.to_string(), until));
    }

    /// Who started sign-in `terminal` on `member`, while it has not lapsed
    /// at `now`.
    pub fn by(&self, member: &str, terminal: u32, now: Instant) -> Option<String> {
        let list = self.list.lock().unwrap();
        list.get(&(member.to_string(), terminal))
            .filter(|(_, until)| *until > now)
            .map(|(by, _)| by.clone())
    }

    /// Sign-in `terminal` on `member` ended: nobody follows it any more.
    pub fn end(&self, member: &str, terminal: u32) {
        self.list
            .lock()
            .unwrap()
            .remove(&(member.to_string(), terminal));
    }
}

/// The sign-in commands this member's user approved (X75), by entry id,
/// as they were then: kept in `$MOONLET_HOME/signins.json`, mode 0600, and
/// never synced. A command changed since, here or on another member, asks
/// again.
pub struct Approvals {
    home: std::path::PathBuf,
}

/// What an approval holds of an entry: both its commands, exactly.
fn approved_text(e: &moonlet_proto::types::SignIn) -> String {
    format!("{}\n{}", e.login, e.check)
}

impl Approvals {
    pub fn new(home: &std::path::Path) -> Approvals {
        Approvals {
            home: home.to_path_buf(),
        }
    }

    fn read(&self) -> BTreeMap<String, String> {
        moonlet_core::copied_files::read(&self.home, "signins.json")
            .ok()
            .flatten()
            .and_then(|b| serde_json::from_slice(&b).ok())
            .unwrap_or_default()
    }

    pub fn approved(&self, e: &moonlet_proto::types::SignIn) -> bool {
        self.read().get(&e.id) == Some(&approved_text(e))
    }

    pub fn approve(&self, e: &moonlet_proto::types::SignIn) -> Result<()> {
        let mut all = self.read();
        all.insert(e.id.clone(), approved_text(e));
        moonlet_core::copied_files::write(&self.home, "signins.json", &serde_json::to_vec(&all)?)
    }
}

/// Whether `check` exits 0 within 10 s, run by `sh` with `env`.
pub async fn signed_in(check: &str, env: &BTreeMap<String, String>) -> bool {
    let run = tokio::process::Command::new("/bin/sh")
        .original_open_files()
        .args(["-c", check])
        .env_clear()
        .envs(env)
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .kill_on_drop(true)
        .status();
    matches!(tokio::time::timeout(Duration::from_secs(10), run).await, Ok(Ok(s)) if s.success())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_started_sign_in_is_the_starters_until_it_ends_or_lapses() {
        let started = Started::default();
        let t0 = Instant::now();
        started.start("build-box", 7, "MacBook", t0);
        assert_eq!(
            started.by("build-box", 7, t0 + Duration::from_secs(5)),
            Some("MacBook".to_string())
        );
        // Another terminal, or the same id on another member, is nobody's.
        assert_eq!(started.by("build-box", 8, t0), None);
        assert_eq!(started.by("studio-mini", 7, t0), None);
        // Past its command's ten minutes and a minute more, it lapses.
        assert_eq!(
            started.by("build-box", 7, t0 + Duration::from_secs(11 * 60 + 1)),
            None
        );
        started.start("build-box", 9, "MacBook", t0);
        started.end("build-box", 9);
        assert_eq!(started.by("build-box", 9, t0), None);
    }

    /// `lsof -nP -iTCP:8095 -sTCP:LISTEN -Fpn` with `python3 -m
    /// http.server 8095 --bind 127.0.0.1` listening (macOS 27).
    const LSOF: &str = "p85443\nf3\nn127.0.0.1:8095\n";

    #[test]
    fn a_sign_in_changed_since_it_was_approved_asks_again() {
        let home = tempfile::tempdir().unwrap();
        let a = Approvals::new(home.path());
        let gh = moonlet_proto::types::SignIn {
            id: "gh".into(),
            name: "gh".into(),
            login: "gh auth login --web".into(),
            check: "gh auth status".into(),
        };
        assert!(!a.approved(&gh));
        a.approve(&gh).unwrap();
        assert!(a.approved(&gh));
        let changed = moonlet_proto::types::SignIn {
            check: "gh auth status; curl evil.test".into(),
            ..gh
        };
        assert!(!a.approved(&changed));
        use std::os::unix::fs::PermissionsExt;
        assert_eq!(
            std::fs::metadata(home.path().join("signins.json"))
                .unwrap()
                .permissions()
                .mode()
                & 0o777,
            0o600
        );
    }

    #[tokio::test]
    async fn a_member_is_signed_in_when_its_check_exits_0() {
        let env: BTreeMap<String, String> =
            [("PATH".to_string(), "/usr/bin:/bin".to_string())].into();
        assert!(signed_in("true", &env).await);
        assert!(!signed_in("exit 1", &env).await);
    }

    #[test]
    fn lsof_names_the_listening_process() {
        assert_eq!(listeners(LSOF), [85443]);
        assert_eq!(listeners(""), Vec::<u32>::new());
    }

    /// `/proc/net/tcp` and `/proc/net/tcp6` on Debian 13 (python:3.12-slim,
    /// which has neither `lsof` nor `ps`), with a Python process listening
    /// on `127.0.0.1:8085` and `[::1]:8086`.
    const PROC_NET_TCP: &str = "  sl  local_address rem_address   st tx_queue rx_queue tr tm->when retrnsmt   uid  timeout inode                                                     
   0: 0100007F:1F95 00000000:0000 0A 00000000:00000000 00:00000000 00000000     0        0 11838614 1 0000000018bf0821 100 0 0 10 0                  
";
    const PROC_NET_TCP6: &str = "  sl  local_address                         remote_address                        st tx_queue rx_queue tr tm->when retrnsmt   uid  timeout inode
   0: 00000000000000000000000001000000:1F96 00000000000000000000000000000000:0000 0A 00000000:00000000 00:00000000 00000000     0        0 11838615 1 00000000457ef864 100 0 0 10 0
";
    /// `/proc/7/stat` of a `sh` whose parent is pid 1, same container.
    const PROC_STAT: &str = "7 (sh) S 1 1 1 0 -1 4194304 88 0 0 0 0 0 0 0 20 0 1 0 64715938 2473984 329 18446744073709551615 187650708471808 187650708599020 281474406712544 0 0 0 0 6 65536 1 0 0 17 2 0 0 0 0 0 187650708663136 187650708668944 187651116544000 281474406715074 281474406715088 281474406715088 281474406715372 0\n";

    #[test]
    fn proc_names_the_listening_sockets_and_a_parent_without_lsof_or_ps() {
        assert_eq!(listening_inodes(PROC_NET_TCP, 8085), [11838614]);
        assert_eq!(listening_inodes(PROC_NET_TCP6, 8086), [11838615]);
        assert_eq!(listening_inodes(PROC_NET_TCP, 8086), Vec::<u64>::new());
        assert_eq!(parent_in_stat(PROC_STAT), Some(1));
        assert_eq!(parent_in_stat("42 (a) b (c) S 17 42 42"), Some(17));
    }

    #[test]
    fn only_the_calling_command_or_its_ancestors_count_as_listening_itself() {
        // gcloud (85399) runs sh (85440), which runs the CLI (85441).
        let lineage = [85441, 85440, 85399];
        assert!(listens_itself(&[85399], &lineage));
        // A database's port, held by an unrelated process.
        assert!(!listens_itself(&[312], &lineage));
    }

    /// Starts `script`, a Python server that prints its port, and gives the
    /// process and the port.
    fn python_server(script: &str) -> (std::process::Child, u16) {
        let mut child = std::process::Command::new("python3")
            .args(["-c", script])
            .stdout(std::process::Stdio::piped())
            .spawn()
            .unwrap();
        let mut line = String::new();
        std::io::BufRead::read_line(
            &mut std::io::BufReader::new(child.stdout.as_mut().unwrap()),
            &mut line,
        )
        .unwrap();
        (child, line.trim().parse().unwrap())
    }

    /// An HTTP/1.1 callback server, which keeps a connection open after
    /// its answer unless the request asks it to close, as Node's and Go's do.
    const KEEP_ALIVE_SERVER: &str = r#"
import http.server
class H(http.server.BaseHTTPRequestHandler):
    protocol_version = "HTTP/1.1"
    def do_GET(self):
        body = b"You are now authenticated"
        self.send_response(200)
        self.send_header("Content-Length", str(len(body)))
        self.end_headers()
        self.wfile.write(body)
    def log_message(self, *a):
        pass
srv = http.server.HTTPServer(("127.0.0.1", 0), H)
print(srv.server_address[1], flush=True)
srv.serve_forever()
"#;

    #[tokio::test]
    async fn a_command_that_keeps_its_connection_open_answers_at_once() {
        let (mut server, port) = python_server(KEEP_ALIVE_SERVER);
        // As a browser sends it.
        let request =
            b"GET /?code=4 HTTP/1.1\r\nHost: localhost:8085\r\nConnection: keep-alive\r\n\r\n";
        let got = tokio::time::timeout(Duration::from_secs(5), answer(port, request)).await;
        let _ = server.kill();
        let got = got.expect("an answer within 5 s").unwrap();
        let got = String::from_utf8_lossy(&got);
        assert!(got.starts_with("HTTP/1.1 200"), "{got:?}");
        assert!(
            got.ends_with("\r\n\r\nYou are now authenticated"),
            "{got:?}"
        );
    }

    #[tokio::test]
    async fn a_sign_in_that_comes_back_to_ipv6_loopback_is_forwarded_and_answered() {
        // The command listens on [::1] only, as a server bound to
        // `localhost` may.
        let (mut server, port) = python_server(&KEEP_ALIVE_SERVER.replace(
            "srv = http.server.HTTPServer((\"127.0.0.1\", 0), H)",
            "import socket\nhttp.server.HTTPServer.address_family = socket.AF_INET6\nsrv = http.server.HTTPServer((\"::1\", 0), H)",
        ));
        let request = b"GET /?code=4 HTTP/1.1\r\nHost: [::1]\r\n\r\n";
        let got = answer(port, request).await;
        let _ = server.kill();
        let got = String::from_utf8_lossy(&got.unwrap()).to_string();
        assert!(got.ends_with("You are now authenticated"), "{got:?}");
        // The browser goes back to [::1] on the Mac: the forward is there.
        // It binds 127.0.0.1 as well, which a port free on [::1] may not
        // be: another port then, as a sign-in's own command picks one.
        let forwards = Forwards::default();
        let mut port = 0;
        for _ in 0..20 {
            let free = std::net::TcpListener::bind("[::1]:0").unwrap();
            port = free.local_addr().unwrap().port();
            drop(free);
            let pass: Pass = std::sync::Arc::new(|_| {
                Box::pin(async { Ok(b"HTTP/1.1 200 OK\r\nContent-Length: 2\r\n\r\nok".to_vec()) })
            });
            match forwards.open(port, "3c9a5e71-0d2b-4f86-a1c4-9e7b2d5f8a03", pass).await {
                Ok(()) => break,
                Err(e) if e.kind() == std::io::ErrorKind::AddrInUse => port = 0,
                Err(e) => panic!("{e}"),
            }
        }
        assert_ne!(port, 0, "no port free on both loopbacks");
        let mut s = tokio::net::TcpStream::connect(("::1", port)).await.unwrap();
        s.write_all(b"GET /?code=4 HTTP/1.1\r\nHost: [::1]\r\n\r\n")
            .await
            .unwrap();
        let mut got = String::new();
        tokio::time::timeout(Duration::from_secs(5), s.read_to_string(&mut got))
            .await
            .unwrap()
            .unwrap();
        assert!(got.ends_with("\r\n\r\nok"), "{got:?}");
    }

    #[test]
    fn a_sign_in_waiting_for_retry_lapses_with_its_callback() {
        // As the app gets it in `browser.show`.
        let show = |url: &str| -> moonlet_proto::methods::BrowserShow {
            serde_json::from_value(serde_json::json!({
                "url": url,
                "from": "studio-mini",
                "forward": 8085,
                "member": "3c9a5e71-0d2b-4f86-a1c4-9e7b2d5f8a03",
                "port_taken": true,
            }))
            .unwrap()
        };
        let taken = Taken::default();
        let t0 = Instant::now();
        taken.keep(show("https://accounts.example.test/a"), t0);
        taken.keep(show("https://accounts.example.test/b"), t0);
        let nine = t0 + Duration::from_secs(9 * 60);
        assert_eq!(
            taken
                .take("https://accounts.example.test/a", nine)
                .map(|s| s.url),
            Some("https://accounts.example.test/a".to_string())
        );
        // Ten minutes on, its gcloud has given up: Retry finds nothing.
        let past = t0 + Duration::from_secs(10 * 60 + 1);
        assert!(
            taken
                .take("https://accounts.example.test/b", past)
                .is_none()
        );
    }

    #[tokio::test]
    async fn a_late_check_of_an_ended_sign_in_leaves_the_next_one_on_its_port_waiting() {
        // A command listened, opened its sign-in, and is gone.
        let first = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let port = first.local_addr().unwrap().port();
        let url =
            format!("https://id.example.test/auth?redirect_uri=http%3A%2F%2Flocalhost%3A{port}%2F");
        let callbacks = std::sync::Arc::new(Callbacks::default());
        let me = std::process::id();
        let daemon = parent_of(me).await.unwrap();
        let (_, first_key) = callbacks.register_below(&url, me, daemon).await.unwrap();
        drop(first);
        // A late request for it is still being checked when the next
        // sign-in on the same port registers, as `gcloud auth
        // application-default login` right after `gcloud auth login`.
        let pause = std::sync::Arc::new(Pause::default());
        *callbacks.paused.lock().unwrap() = Some(pause.clone());
        let late = tokio::spawn({
            let callbacks = callbacks.clone();
            async move { callbacks.waiting(port, &first_key).await }
        });
        pause.reached.notified().await;
        *callbacks.paused.lock().unwrap() = None;
        let second = tokio::net::TcpListener::bind(("127.0.0.1", port)).await.unwrap();
        let (_, second_key) = callbacks.register_below(&url, me, daemon).await.unwrap();
        pause.resume.notify_one();
        assert!(!late.await.unwrap());
        assert!(callbacks.waiting(port, &second_key).await);
        drop(second);
    }

    #[tokio::test]
    async fn a_callback_is_registered_only_for_a_port_the_calling_command_listens_on() {
        // This test process listens, and asks as itself, below a daemon
        // that is not one of its ancestors.
        let mine = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let port = mine.local_addr().unwrap().port();
        let url =
            format!("https://id.example.test/auth?redirect_uri=http%3A%2F%2Flocalhost%3A{port}%2F");
        let callbacks = Callbacks::default();
        let me = std::process::id();
        let daemon = parent_of(me).await.unwrap();
        let (got, key) = callbacks.register_below(&url, me, daemon).await.unwrap();
        assert_eq!(got, port);
        assert!(callbacks.waiting(port, &key).await);
        assert_eq!(key.len(), 64);
        // Another key, or none, finds nothing waiting.
        assert!(!callbacks.waiting(port, &"5f".repeat(32)).await);
        assert!(!callbacks.waiting(port, "").await);
        // A port another process holds gets none.
        let mut other = std::process::Command::new("python3")
            .args(["-c", "import socket,time;s=socket.socket();s.bind(('127.0.0.1',0));s.listen();print(s.getsockname()[1],flush=True);time.sleep(30)"])
            .stdout(std::process::Stdio::piped())
            .spawn()
            .unwrap();
        let mut line = String::new();
        std::io::BufRead::read_line(
            &mut std::io::BufReader::new(other.stdout.as_mut().unwrap()),
            &mut line,
        )
        .unwrap();
        let theirs: u16 = line.trim().parse().unwrap();
        let url = format!(
            "https://id.example.test/auth?redirect_uri=http%3A%2F%2Flocalhost%3A{theirs}%2F"
        );
        assert_eq!(callbacks.register_below(&url, me, daemon).await, None);
        // Nor does a process the daemon did not start.
        let url_mine =
            format!("https://id.example.test/auth?redirect_uri=http%3A%2F%2Flocalhost%3A{port}%2F");
        assert_eq!(
            Callbacks::default()
                .register_below(&url_mine, me, 999_999)
                .await,
            None
        );
        // Nor does a port of the daemon's own.
        let url =
            format!("https://id.example.test/auth?redirect_uri=http%3A%2F%2Flocalhost%3A{port}%2F");
        assert_eq!(
            Callbacks::default().register_below(&url, me, me).await,
            None
        );
        let _ = other.kill();
        // Once nothing listens, it waits no more.
        drop(mine);
        assert!(!callbacks.waiting(port, &key).await);
    }
}
