//! Socket server: accepts clients, runs the handshake, dispatches requests
//! and streams events and PTY output back.

use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::collections::HashMap;
use std::sync::atomic::{AtomicU32, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use anyhow::{Context, Result, bail};
use moonlet_core::terminal::{ClientId, ClientTx, dequeued};
use std::sync::atomic::AtomicUsize;
use moonlet_proto::{Frame, Message, PROTOCOL_VERSION, PackAssembler, RpcError, encode_frame, read_frame};
use tokio::io::{AsyncRead, AsyncWrite, AsyncWriteExt};
use tokio::net::{UnixListener, UnixStream};
use serde_json::Value;
use tokio::sync::{Notify, mpsc, oneshot};

use crate::daemon::Daemon;

/// Events a paired device never hears: design systems and designs stay on
/// the Mac (X64, X65). A new Design mode event that names a design or its
/// files goes here.
const MAC_ONLY_EVENTS: [&str; 2] = [moonlet_proto::methods::EV_DESIGN_CHANGED, moonlet_proto::methods::EV_DESIGN_OPEN];

/// Binds the daemon socket. Refuses to start if another daemon answers on it.
pub async fn bind(path: &Path) -> Result<UnixListener> {
    if let Some(dir) = path.parent() {
        // Only moonlet's own directories are created and locked down; a
        // socket elsewhere (`--socket`, `MOONLET_SOCK`) must not change the
        // mode of a directory moonlet does not own, such as `$HOME`.
        let default_dir = moonlet_core::paths::default_socket_path().parent().map(Path::to_path_buf);
        if default_dir.as_deref() == Some(dir) {
            moonlet_core::paths::ensure_private_dir(dir)?;
        } else {
            let mode = std::fs::metadata(dir)
                .with_context(|| format!("socket directory {}", dir.display()))?
                .permissions()
                .mode();
            if mode & 0o022 != 0 && mode & 0o1000 == 0 {
                bail!("socket directory {} is writable by other users", dir.display());
            }
        }
    }
    if path.exists() {
        if UnixStream::connect(path).await.is_ok() {
            bail!("another moonletd is already listening on {}", path.display());
        }
        std::fs::remove_file(path).ok();
    }
    let listener = UnixListener::bind(path).with_context(|| format!("bind {}", path.display()))?;
    std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o600))?;
    Ok(listener)
}

/// How often a failing accept is said.
const SAY_AGAIN_AFTER: Duration = Duration::from_secs(60);

/// Failing accepts, which come ten a second while out of descriptors.
#[derive(Default)]
struct AcceptFailures {
    said_at: Option<std::time::Instant>,
    /// Failed since the last line.
    since: u64,
}

impl AcceptFailures {
    /// Counts one at `now`. When it is to be said, how many there were
    /// since the last line, this one with them.
    fn failed(&mut self, now: std::time::Instant) -> Option<u64> {
        self.since += 1;
        if self.said_at.is_some_and(|at| now.duration_since(at) < SAY_AGAIN_AFTER) {
            return None;
        }
        self.said_at = Some(now);
        Some(std::mem::take(&mut self.since))
    }
}

pub async fn serve(daemon: Arc<Daemon>, listener: UnixListener, socket: PathBuf) -> Result<()> {
    let my_uid = nix::unistd::getuid().as_raw();
    let mut shutdown = daemon.shutdown_signal();
    let mut failures = AcceptFailures::default();
    loop {
        tokio::select! {
            accepted = listener.accept() => {
                let stream = match accepted {
                    Ok((stream, _)) => stream,
                    // Out of descriptors, or a client that left again: the
                    // daemon and its terminals outlive it. Waiting, not
                    // spinning, while there is no room for the connection.
                    Err(e) => {
                        if let Some(times) = failures.failed(std::time::Instant::now()) {
                            tracing::warn!(times, "cannot accept a connection: {e}");
                        }
                        tokio::time::sleep(std::time::Duration::from_millis(100)).await;
                        continue;
                    }
                };
                let peer_pid = match stream.peer_cred() {
                    Ok(cred) if cred.uid() == my_uid => cred.pid().and_then(|p| u32::try_from(p).ok()),
                    other => {
                        tracing::warn!("rejecting connection from foreign peer: {other:?}");
                        continue;
                    }
                };
                let daemon = daemon.clone();
                tokio::spawn(async move {
                    let (r, w) = stream.into_split();
                    if let Err(e) = handle_connection(daemon, r, w, None, peer_pid, false, false, false).await {
                        tracing::debug!("connection ended: {e:#}");
                    }
                });
            }
            // wait_for, not changed: a stop asked for before this loop
            // started (by SIGTERM or a gone owner during startup) still ends it.
            _ = shutdown.wait_for(|stop| *stop) => break,
        }
    }
    // Stopped or handed over (S3): this daemon never holds the Mac awake
    // again; a new one holds it as its own agents need it.
    daemon.awake.stop();
    daemon.chats.shutdown().await;
    // Only remove the socket if it is still ours (an upgraded daemon may own it now).
    // After a handoff the socket path belongs to the new daemon.
    if !daemon.handed_off() {
        std::fs::remove_file(&socket).ok();
        std::fs::remove_file(crate::upgrade::pid_file(&socket)).ok();
    }
    Ok(())
}

/// Queued bytes past which [`Conn::request_after_queue`] waits before its
/// timeout starts: about what a slow link writes in a second or two.
const QUEUED_BEFORE_WAITING: usize = 256 * 1024;

/// What a connection carries either way, as it goes (X73): bytes still on
/// their way are a link that is there, though a ping's answer waits behind
/// them.
#[derive(Default)]
pub struct Carried {
    /// When the writer last got bytes out (ms since the epoch).
    wrote_at: AtomicU64,
    /// Bytes of the frames the writer took that are not out yet.
    unwritten: AtomicUsize,
    /// When bytes last came in (ms since the epoch).
    read_at: AtomicU64,
}

/// A connection's reader that notes in [`Carried`] what comes in.
struct Counted<R> {
    inner: R,
    carried: Arc<Carried>,
}

impl<R: AsyncRead + Unpin> AsyncRead for Counted<R> {
    fn poll_read(
        mut self: std::pin::Pin<&mut Self>,
        cx: &mut std::task::Context<'_>,
        buf: &mut tokio::io::ReadBuf<'_>,
    ) -> std::task::Poll<std::io::Result<()>> {
        let before = buf.filled().len();
        let polled = std::pin::Pin::new(&mut self.inner).poll_read(cx, buf);
        if buf.filled().len() > before {
            self.carried.read_at.store(moonlet_core::paths::now_ms(), Ordering::Relaxed);
        }
        polled
    }
}

/// Per-connection context passed to request handlers.
pub struct Conn {
    pub id: ClientId,
    pub tx: ClientTx,
    /// Frames that go out ahead of everything queued on `tx`: pings, which
    /// must not wait behind a pack (X60).
    urgent: mpsc::UnboundedSender<Frame>,
    pub client: String,
    /// The paired phone's device id on a phone connection (X39).
    pub phone: Option<String>,
    /// A local connection that sent this Mac's app credential in `hello`
    /// from the app's executable (X75): the app, whatever `client` says.
    pub app: bool,
    /// The process at the other end of a local connection, as the kernel
    /// says (X75): never what the client claims.
    pub peer_pid: Option<u32>,
    /// Requests this daemon sent the client, waiting for its reply. Only a
    /// worker gets any (X41).
    pending: Mutex<HashMap<u64, oneshot::Sender<Result<Value, RpcError>>>>,
    /// Ids from 1: 0 is the reply that ends a link.
    next_request: AtomicU64,
    closed: Notify,
    /// Packs the client sent for its requests, by transfer id (X60).
    packs: Mutex<PackAssembler>,
    next_transfer: AtomicU32,
    /// Set once the connection has ended.
    gone: std::sync::atomic::AtomicBool,
    /// When the client last sent a frame (ms): a link that carries frames
    /// is busy, not silent, though a ping's answer is late (X73).
    heard: AtomicU64,
    /// What the connection carries either way, as it goes (X73).
    carried: Arc<Carried>,
    /// A cloud machine's connection (X63).
    pub cloud: std::sync::atomic::AtomicBool,
    /// A member's worker link: decided when it authenticated with its
    /// token, never by the client it says it is. It reaches only a
    /// member's work (`Daemon::handle`).
    pub worker_link: bool,
    /// A paired phone another Mac routes here over SSH (X40): `moonletd
    /// proxy`, run as an SSH session's command, vouched for it as it does
    /// for the app (X75). Not an unproven local process (A6), nor the app.
    pub routed_phone: bool,
    /// A paired phone (X40): over the tailnet, a device that paired as a
    /// phone, decided when it authenticated; or a request a central host
    /// passed on from one (X72). It reaches only a phone's methods
    /// (`Daemon::handle`).
    pub paired_phone: bool,
}

impl Conn {
    /// A connection with no client behind it, for a request this daemon
    /// handles on another's behalf: what it would send goes nowhere.
    pub fn detached(id: ClientId, client: &str, phone: Option<String>) -> Arc<Conn> {
        let (raw_tx, _) = mpsc::unbounded_channel();
        let (urgent, _) = mpsc::unbounded_channel();
        Arc::new(Conn {
            id,
            tx: ClientTx::new(raw_tx),
            urgent,
            client: client.to_string(),
            phone,
            app: false,
            peer_pid: None,
            pending: Mutex::new(HashMap::new()),
            next_request: AtomicU64::new(1),
            closed: Notify::new(),
            packs: Mutex::new(PackAssembler::default()),
            next_transfer: AtomicU32::new(1),
            gone: std::sync::atomic::AtomicBool::new(true),
            heard: AtomicU64::new(0),
            carried: Arc::default(),
            cloud: std::sync::atomic::AtomicBool::new(false),
            worker_link: false,
            routed_phone: false,
            paired_phone: false,
        })
    }

    /// [`Conn::detached`] still open, for tests that register a worker on it.
    #[cfg(test)]
    pub fn open_for_test(id: ClientId, client: &str) -> Arc<Conn> {
        let conn = Conn::detached(id, client, None);
        conn.gone.store(false, Ordering::Relaxed);
        conn
    }

    /// [`Conn::detached`] for a request a central host passed on from one
    /// of its phones (X72): it gets a phone's rules here too.
    pub fn detached_phone(id: ClientId, client: &str, phone: Option<String>) -> Arc<Conn> {
        let mut conn = Arc::into_inner(Conn::detached(id, client, phone)).expect("a new connection");
        conn.paired_phone = true;
        Arc::new(conn)
    }

    /// Sends the client a request and waits for its reply (X41).
    pub async fn request(&self, method: &str, params: Value, timeout: Duration) -> Result<Value, RpcError> {
        let id = self.next_request.fetch_add(1, Ordering::Relaxed);
        let (tx, rx) = oneshot::channel();
        {
            // One step with `fail_pending`, under its lock: a request is
            // either noted before the connection ends, and failed by it, or
            // refused here. None waits for an answer nobody can give.
            let mut pending = self.pending.lock().unwrap();
            if self.gone.load(Ordering::Relaxed) {
                return Err(RpcError::new("disconnected", "connection closed"));
            }
            pending.insert(id, tx);
        }
        let frame = Frame::Json(Message::Request {
            id,
            method: method.into(),
            params,
        });
        // A ping asks whether the worker is there: it must not wait behind a
        // pack, or a big one on a slow link would drop the worker (X60).
        let sent = if method == moonlet_proto::methods::WORKER_PING {
            self.urgent.send(frame).is_ok()
        } else {
            self.tx.send(frame)
        };
        if !sent {
            self.pending.lock().unwrap().remove(&id);
            return Err(RpcError::new("disconnected", "connection closed"));
        }
        match tokio::time::timeout(timeout, rx).await {
            Ok(Ok(reply)) => reply,
            Ok(Err(_)) => Err(RpcError::new("disconnected", "connection closed")),
            Err(_) => {
                self.pending.lock().unwrap().remove(&id);
                Err(RpcError::new("timeout", format!("{method} timed out")))
            }
        }
    }

    /// [`Conn::request`] whose `timeout` starts once everything queued
    /// before it, such as a pack, has been written: a big pack on a slow
    /// link doesn't eat the time the client has to answer (X60).
    pub async fn request_after_queue(
        &self,
        method: &str,
        params: Value,
        timeout: Duration,
    ) -> Result<Value, RpcError> {
        // A small pack goes out at once; only a big one is waited for.
        while self.tx.queued() > QUEUED_BEFORE_WAITING {
            if self.gone.load(Ordering::Relaxed) {
                return Err(RpcError::new("disconnected", "connection closed"));
            }
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
        self.request(method, params, timeout).await
    }

    /// Sends `pack` in [`Frame::Pack`] chunks and returns its transfer id,
    /// for the request that uses it to name (X60). Frames go out in order,
    /// so the pack is whole before that request arrives.
    pub fn send_pack(&self, pack: &[u8]) -> Result<u32, RpcError> {
        // Never an id the client names ([`moonlet_proto::RECEIVER_NAMED`]).
        let transfer = self.next_transfer.fetch_add(1, Ordering::Relaxed) & !moonlet_proto::RECEIVER_NAMED;
        self.send_pack_as(transfer, pack)?;
        Ok(transfer)
    }

    /// Sends `pack` as transfer `transfer`, one the client named.
    pub fn send_pack_as(&self, transfer: u32, pack: &[u8]) -> Result<(), RpcError> {
        for f in moonlet_proto::pack_frames(transfer, pack) {
            if !self.tx.send(f) {
                return Err(RpcError::new("disconnected", "connection closed"));
            }
        }
        Ok(())
    }

    /// Holds the client's transfer `transfer` to `size` bytes from its first
    /// chunk, as a request declared it before sending (X142 6c): false when
    /// the transfer already began or too many wait. A chunk past the size
    /// ends the connection.
    pub fn expect_pack(&self, transfer: u32, size: usize) -> bool {
        self.packs.lock().unwrap().expect(transfer, size)
    }

    /// The pack of transfer `transfer` once whole, only if a request
    /// declared it ([`Self::expect_pack`]); once.
    pub fn take_expected_pack(&self, transfer: u32) -> Option<Vec<u8>> {
        self.packs.lock().unwrap().take_expected(transfer)
    }

    /// The pack the client sent as `transfer`, once it is whole; once.
    pub fn take_pack(&self, transfer: u32) -> Option<Vec<u8>> {
        self.packs.lock().unwrap().take(transfer)
    }

    /// When the client last sent a frame (ms since the epoch, X73).
    pub fn heard_at(&self) -> u64 {
        self.heard.load(Ordering::Relaxed)
    }

    /// Whether the connection has moved bytes since `since` (ms since the
    /// epoch), with a ping's answer late behind them (X73): bytes came in,
    /// or went out with more this host sends still not written. A client
    /// that is gone sends nothing and takes nothing once the socket's
    /// buffer is full, so its connection stops moving; a trickle that fits
    /// in the buffer, written at once, is not movement.
    pub fn moving_since(&self, since: u64) -> bool {
        let c = &self.carried;
        let out = c.wrote_at.load(Ordering::Relaxed) >= since
            && (c.unwritten.load(Ordering::Relaxed) > 0 || self.tx.queued() > 0);
        out || c.read_at.load(Ordering::Relaxed) >= since
    }

    /// The connection has ended.
    pub fn is_gone(&self) -> bool {
        self.gone.load(Ordering::Relaxed)
    }

    /// Ends the connection, as if the client had closed it.
    pub fn close(&self) {
        self.closed.notify_one();
    }

    /// Fails every request still waiting for this client's reply: it is
    /// gone. Both under the lock of `pending`, as [`Self::request`] looks.
    fn fail_pending(&self) {
        let mut pending = self.pending.lock().unwrap();
        self.gone.store(true, Ordering::Relaxed);
        for (_, tx) in pending.drain() {
            let _ = tx.send(Err(RpcError::new("disconnected", "connection closed")));
        }
    }

    fn reply(&self, id: u64, reply: Result<Value, RpcError>) {
        if let Some(tx) = self.pending.lock().unwrap().remove(&id) {
            let _ = tx.send(reply);
        }
    }
}

/// Serves one client. `phone` is the device id of a phone connection (X39).
pub async fn handle_connection<R, W>(
    daemon: Arc<Daemon>,
    reader: R,
    writer: W,
    phone: Option<String>,
    peer_pid: Option<u32>,
    cloud: bool,
    worker_link: bool,
    paired_phone: bool,
) -> Result<()>
where
    R: AsyncRead + Unpin,
    W: AsyncWrite + Unpin + Send + 'static,
{
    let (raw_tx, rx) = mpsc::unbounded_channel::<Frame>();
    let tx = ClientTx::new(raw_tx);
    let (urgent, urgent_rx) = mpsc::unbounded_channel::<Frame>();
    let carried = Arc::<Carried>::default();
    let writer_task = tokio::spawn(write_loop(writer, urgent_rx, rx, tx.counter(), carried.clone()));
    let mut reader = Counted { inner: reader, carried: carried.clone() };

    let (client, app_token) = match read_frame(&mut reader).await? {
        Some(Frame::Json(Message::Hello { protocol, client, app_token })) => {
            if protocol != PROTOCOL_VERSION {
                let _ = tx.send(Frame::Json(Message::err(
                    0,
                    RpcError::new(
                        "protocol_mismatch",
                        format!(
                            "daemon speaks protocol {PROTOCOL_VERSION}, client speaks {protocol}"
                        ),
                    ),
                )));
                drop(tx);
                let _ = writer_task.await;
                return Ok(());
            }
            if phone.is_some() && client == crate::daemon::CLI_CLIENT {
                // A phone is the app, never an agent's CLI (X39).
                let _ = tx.send(Frame::Json(Message::err(
                    0,
                    RpcError::new("forbidden", "a phone cannot connect as the moonlet CLI"),
                )));
                drop(tx);
                let _ = writer_task.await;
                return Ok(());
            }
            (client, app_token)
        }
        // A paired Mac may ask for an update in place of `hello`, whatever
        // protocol it speaks (X69). This exchange never changes.
        Some(Frame::Json(Message::Request { id, method, params }))
            if method == moonlet_proto::methods::DAEMON_UPDATE && phone.is_some() =>
        {
            let device = phone.as_deref().unwrap_or_default();
            let (reply, handoff) = match daemon.update_from(None, Some(device), worker_link, params).await {
                Ok((v, handoff)) => (Message::ok(id, v), Some(handoff)),
                Err(e) => (Message::err(id, e), None),
            };
            let _ = tx.send(Frame::Json(reply));
            drop(tx);
            // The reply is written and the connection closed: only now may
            // the old daemon hand over and exit.
            let _ = writer_task.await;
            if let Some(handoff) = handoff {
                handoff.start();
            }
            return Ok(());
        }
        // And a restart, the same way (X120).
        Some(Frame::Json(Message::Request { id, method, .. }))
            if method == moonlet_proto::methods::DAEMON_RESTART && phone.is_some() =>
        {
            let device = phone.as_deref().unwrap_or_default();
            let (reply, handoff) = match daemon.restart_from(None, Some(device), worker_link) {
                Ok((v, handoff)) => (Message::ok(id, v), Some(handoff)),
                Err(e) => (Message::err(id, e), None),
            };
            let _ = tx.send(Frame::Json(reply));
            drop(tx);
            let _ = writer_task.await;
            if let Some(handoff) = handoff {
                handoff.start();
            }
            return Ok(());
        }
        _ => bail!("expected hello"),
    };
    let _ = tx.send(Frame::Json(Message::Welcome {
        protocol: PROTOCOL_VERSION,
        daemon_version: env!("CARGO_PKG_VERSION").into(),
        host: moonlet_core::paths::hostname(),
        pid: std::process::id(),
    }));

    // Only on the local socket: over the tailnet a device proves itself
    // with its own token.
    let proved = phone.is_none() && daemon.proves_app(app_token.as_deref(), peer_pid);
    // A phone's hello a vouching proxy carried (X40): the SSH login proved
    // it is the user's, but it is not this host's app (A6).
    let routed_phone = proved && client == crate::daemon::MOBILE_CLIENT;
    let app = proved && !routed_phone;
    let conn = Arc::new(Conn {
        id: daemon.terminals.new_client_id(),
        tx: tx.clone(),
        urgent,
        client,
        phone,
        app,
        peer_pid,
        pending: Mutex::new(HashMap::new()),
        next_request: AtomicU64::new(1),
        closed: Notify::new(),
        packs: Mutex::new(PackAssembler::default()),
        next_transfer: AtomicU32::new(1),
        gone: std::sync::atomic::AtomicBool::new(false),
        heard: AtomicU64::new(moonlet_core::paths::now_ms()),
        carried: carried.clone(),
        cloud: std::sync::atomic::AtomicBool::new(false),
        worker_link,
        routed_phone,
        paired_phone,
    });
    tracing::debug!(client = %conn.client, id = conn.id, "client connected");
    daemon.on_connect(&conn);

    // Fan daemon events out to this client.
    let mut events = daemon.terminals.subscribe_events();
    // A URL for this Mac's app waits while none is connected (X75); from
    // now on this one hears it.
    let app = conn.app && conn.client == crate::daemon::APP_CLIENT;
    if app {
        daemon.app_connection(true);
    }
    let ev_tx = tx.clone();
    // A local connection that did not prove it is the app (X75): an agent's
    // `moonlet` CLI or any other process of the user's. The text an agent
    // asks to read is for the app alone (X31), and so are a URL to open and
    // a setup question.
    // A member's worker link hears what a worker does, whatever it says.
    let unproven = crate::daemon::unproven_local(&conn);
    let not_app = (conn.phone.is_none() && !conn.app) || worker_link;
    let worker = crate::daemon::tailnet_worker(&conn);
    // A job's output is for the app and paired devices, as `job.output` is
    // (X62): no worker hears it.
    let no_jobs = conn.client == crate::link::WORKER_CLIENT || worker_link;
    let phone = conn.phone.is_some();
    let device = conn.phone.clone();
    let routed_phone = conn.routed_phone;
    // A paired phone answers setup questions too (X40); a paired Mac does not.
    let approves_setup = conn.phone.as_deref().is_some_and(|d| daemon.is_phone(d));
    // A URL that came for this phone while it was away is shown now (X75).
    let paired_phone = device.clone().filter(|_| approves_setup);
    if let Some(d) = &paired_phone {
        for show in daemon.phone_connection(d, true) {
            let _ = tx.send(Frame::Json(Message::event(moonlet_proto::methods::EV_BROWSER_SHOW, show)));
        }
    }
    // A cloud machine (X63) reaches only what a worker needs: no terminal,
    // and none of the central host's events. Decided when it authenticated,
    // so a hello sent after removal forgot its device changes nothing.
    conn.cloud.store(cloud, Ordering::Relaxed);
    let event_task = tokio::spawn(async move {
        loop {
            match events.recv().await {
                Ok(_) if cloud => {}
                // A local process that did not prove it is the app, such as
                // an agent's `moonlet` CLI, hears no event: what the CLI
                // waits for comes to its own connection (X75).
                Ok(_) if unproven => {}
                Ok(Message::Event { name, .. })
                    if not_app && name == moonlet_proto::methods::EV_TERMINAL_READ_REQUEST => {}
                Ok(Message::Event { name, .. })
                    if no_jobs
                        && (name == moonlet_proto::methods::EV_JOB_OUTPUT
                            || name == moonlet_proto::methods::EV_JOB_CHANGED
                            || name == moonlet_proto::methods::EV_JOB_STAYED) => {}
                // Setup questions go where they are answered: the app and
                // paired phones (X62, X40).
                Ok(Message::Event { name, .. })
                    if (no_jobs || not_app || (phone && !approves_setup))
                        && (name == moonlet_proto::methods::EV_EXEC_SETUP
                            || name == moonlet_proto::methods::EV_EXEC_SETUPS_CHANGED) => {}
                // A URL to open goes to where the user is: this Mac's app or
                // a paired phone (X75), never an agent or another Mac.
                Ok(Message::Event { name, .. })
                    if (no_jobs || not_app || (phone && !approves_setup))
                        && name == moonlet_proto::methods::EV_BROWSER_SHOW => {}
                // One for the phone goes to the phone the user used last
                // alone, not every paired phone (X75).
                Ok(Message::Event { name, data })
                    if phone
                        && name == moonlet_proto::methods::EV_BROWSER_SHOW
                        && data.get("device").and_then(Value::as_str).is_some_and(|d| Some(d) != device.as_deref()) => {}
                // Where a secret's other version went is for this Mac's
                // app alone (X74).
                Ok(Message::Event { name, .. })
                    if (no_jobs || not_app || phone)
                        && (name == moonlet_proto::methods::EV_FILES_KEPT
                            || name == moonlet_proto::methods::EV_SIGNIN_RUNNING) => {}
                // A channel's posts go to this Mac's app and the user's
                // phones (X145, X147), never to an agent, a worker or
                // another Mac.
                Ok(Message::Event { name, .. })
                    if (no_jobs || (not_app && !routed_phone) || (phone && !approves_setup))
                        && (name == moonlet_proto::methods::EV_CHANNEL_POST
                            || name == moonlet_proto::methods::EV_CHANNEL_CHANGED) => {}
                // Design systems and designs stay on the Mac (X64, X65): a
                // paired device hears none of the Mac-only events.
                Ok(Message::Event { name, .. }) if phone && MAC_ONLY_EVENTS.contains(&name.as_str()) => {}
                // Another member's session events are for the central host's
                // apps and phones (X72), never an agent's CLI or a worker.
                Ok(Message::Event { name, .. })
                    if no_jobs && name == moonlet_proto::methods::EV_SESSION_EVENT => {}
                Ok(m) => {
                    if !ev_tx.send(Frame::Json(m)) {
                        break;
                    }
                }
                Err(tokio::sync::broadcast::error::RecvError::Lagged(n)) => {
                    tracing::warn!("client lagged by {n} events");
                    let _ = ev_tx.send(Frame::Json(Message::event("events.lagged", n)));
                }
                Err(_) => break,
            }
        }
    });

    let result = async {
        loop {
            let frame = tokio::select! {
                frame = read_frame(&mut reader) => match frame? {
                    Some(frame) => frame,
                    None => break,
                },
                _ = conn.closed.notified() => break,
            };
            conn.heard.store(moonlet_core::paths::now_ms(), Ordering::Relaxed);
            match frame {
                Frame::Input { terminal, data } => {
                    // A terminal of another member this client follows
                    // through this host (X72), else one of this host's.
                    // Neither for a cloud machine nor a member's link.
                    if !cloud && !worker_link && !daemon.session_copies.relay_input(conn.id, terminal, data.clone()) {
                        let _ = daemon.terminals.write(terminal, data);
                    }
                }
                // Output of a member's terminal this host relays (X72).
                Frame::Output { terminal, data } if worker => {
                    daemon.session_copies.relay_output(conn.id, terminal, data);
                }
                // A worker's routed command's output, for `moonlet exec`
                // (X62); from anyone else, nothing.
                Frame::RunOutput { run, stream, data } => {
                    if worker {
                        // A command one member runs for another (X89),
                        // else one this host routed.
                        if let Err(data) = daemon.relay.output(&daemon.workers, conn.id, run, stream, data) {
                            daemon.runs.forward(conn.id, run, stream, data);
                        }
                    }
                }
                // Before the request that names it is read (X60). Only a
                // worker's daemon sends packs; from anyone else, or over the
                // limits, they end the connection.
                Frame::Pack { transfer, data } => {
                    let refused = if !worker {
                        Some(RpcError::new("forbidden", "only a worker sends packs"))
                    } else {
                        let pushed = conn.packs.lock().unwrap().push(transfer, data);
                        pushed.err().map(|e| RpcError::new("too_large", e.to_string()))
                    };
                    if let Some(e) = refused {
                        let _ = conn.tx.send(Frame::Json(Message::err(0, e)));
                        break;
                    }
                }
                Frame::Json(Message::Request { id, method, .. })
                    if cloud && method == moonlet_proto::methods::TERMINAL_ATTACH =>
                {
                    let e = RpcError::new("forbidden", "a cloud machine only runs heavy commands");
                    let _ = conn.tx.send(Frame::Json(Message::err(id, e)));
                }
                Frame::Json(Message::Request { id, method, .. })
                    if worker_link && method == moonlet_proto::methods::TERMINAL_ATTACH =>
                {
                    let e = RpcError::new("forbidden", crate::daemon::WORKER_LINK_ONLY);
                    let _ = conn.tx.send(Frame::Json(Message::err(id, e)));
                }
                // A terminal is attached to by the app (X75): a local process
                // that proved nothing types into this host's terminals with
                // `moonlet pane run`, and never reads them.
                Frame::Json(Message::Request { id, method, .. })
                    if unproven && method == moonlet_proto::methods::TERMINAL_ATTACH =>
                {
                    let e = RpcError::new("forbidden", crate::daemon::LOCAL_APP_ONLY);
                    let _ = conn.tx.send(Frame::Json(Message::err(id, e)));
                }
                // Another member's terminal (X72), or sign-in (X75): its
                // reply, with the snapshot, goes before any of its output.
                Frame::Json(Message::Request { id, method, params })
                    if method == moonlet_proto::methods::SESSION_ATTACH
                        || method == moonlet_proto::methods::SIGNINS_ATTACH =>
                {
                    let daemon = daemon.clone();
                    let conn = conn.clone();
                    tokio::spawn(async move {
                        let reply = daemon.handle(&conn, &method, params).await;
                        let relay = reply
                            .as_ref()
                            .ok()
                            .and_then(|v| v["info"]["id"].as_u64())
                            .and_then(|i| u32::try_from(i).ok());
                        let _ = conn.tx.send(Frame::Json(match reply {
                            Ok(value) => Message::Response { id, result: Some(value), error: None },
                            Err(e) => Message::err(id, e),
                        }));
                        if let Some(relay) = relay {
                            daemon.session_copies.relay_ready(relay);
                        }
                    });
                }
                Frame::Json(Message::Request { id, method, params })
                    if method == moonlet_proto::methods::TERMINAL_ATTACH =>
                {
                    // Inline, so the reply is queued before live output (S2).
                    let result = serde_json::from_value::<moonlet_proto::methods::TerminalAttach>(params)
                        .map_err(|e| RpcError::new("invalid_params", e.to_string()))
                        .and_then(|a| {
                            daemon
                                .terminals
                                .attach_with(a.id, conn.id, conn.tx.clone(), a.cols.zip(a.rows), |info, snapshot| {
                                    Some(Frame::Json(Message::ok(
                                        id,
                                        moonlet_proto::methods::AttachResult {
                                            info,
                                            snapshot: String::from_utf8_lossy(&snapshot).into_owned(),
                                        },
                                    )))
                                })
                                .map_err(|e| RpcError::new("failed", format!("{e:#}")))
                        });
                    if let Err(e) = result {
                        let _ = conn.tx.send(Frame::Json(Message::err(id, e)));
                    }
                }
                // Inline too, in frame order with `terminal.attach`: a detach
                // sent before an attach of the same terminal never undoes it
                // (X80). `handle` still refuses a cloud machine.
                Frame::Json(Message::Request { id, method, params })
                    if method == moonlet_proto::methods::TERMINAL_DETACH =>
                {
                    let _ = conn.tx.send(Frame::Json(match daemon.handle(&conn, &method, params).await {
                        Ok(value) => Message::Response { id, result: Some(value), error: None },
                        Err(e) => Message::err(id, e),
                    }));
                }
                Frame::Json(Message::Request { id, method, params }) => {
                    let daemon = daemon.clone();
                    let conn = conn.clone();
                    // Requests run concurrently; slow git calls must not block typing.
                    tokio::spawn(async move {
                        let reply = match daemon.handle(&conn, &method, params).await {
                            Ok(value) => Message::Response {
                                id,
                                result: Some(value),
                                error: None,
                            },
                            Err(e) => Message::err(id, e),
                        };
                        let _ = conn.tx.send(Frame::Json(reply));
                    });
                }
                Frame::Json(Message::Response { id, result, error }) => {
                    conn.reply(id, match error {
                        Some(e) => Err(e),
                        None => Ok(result.unwrap_or(Value::Null)),
                    });
                }
                other => tracing::debug!("ignoring unexpected frame {other:?}"),
            }
        }
        Ok::<_, anyhow::Error>(())
    }
    .await;

    conn.fail_pending();
    daemon.terminals.detach_all(conn.id);
    daemon.session_copies.detach(conn.id, None);
    daemon.on_disconnect(conn.id);
    if app {
        daemon.app_connection(false);
    }
    if let Some(d) = &paired_phone {
        daemon.phone_connection(d, false);
    }
    event_task.abort();
    drop(conn);
    drop(tx);
    let _ = writer_task.await;
    result
}

/// Encodes a frame. A reply too large for one frame becomes an error reply,
/// so the client is not disconnected; other oversized frames are dropped.
fn push_frame(buf: &mut Vec<u8>, frame: Frame) {
    match encode_frame(&frame) {
        Ok(bytes) => buf.extend_from_slice(&bytes),
        Err(e) => {
            tracing::warn!("dropping frame: {e}");
            if let Frame::Json(Message::Response { id, .. }) = frame
                && let Ok(bytes) = encode_frame(&Frame::Json(Message::err(
                    id,
                    RpcError::new("too_large", e.to_string()),
                )))
            {
                buf.extend_from_slice(&bytes);
            }
        }
    }
}

/// Writes queued frames, coalescing whatever is already queued into one
/// syscall so bursts of PTY output cost one write. `urgent` frames go out
/// first, and between any two pack chunks (each up to 1 MiB) on `rx`.
async fn write_loop<W: AsyncWrite + Unpin>(
    mut writer: W,
    mut urgent: mpsc::UnboundedReceiver<Frame>,
    mut rx: mpsc::UnboundedReceiver<Frame>,
    queued: Arc<AtomicUsize>,
    carried: Arc<Carried>,
) {
    let mut buf = Vec::with_capacity(64 * 1024);
    let mut urgent_open = true;
    loop {
        buf.clear();
        while let Ok(f) = urgent.try_recv() {
            push_frame(&mut buf, f);
        }
        if buf.is_empty() {
            tokio::select! {
                biased;
                f = urgent.recv(), if urgent_open => match f {
                    Some(f) => push_frame(&mut buf, f),
                    None => {
                        urgent_open = false;
                        continue;
                    }
                },
                f = rx.recv() => match f {
                    Some(f) => {
                        dequeued(&queued, &f);
                        push_frame(&mut buf, f);
                    }
                    None => return,
                },
            }
        }
        while buf.len() < 256 * 1024 {
            if let Ok(f) = urgent.try_recv() {
                push_frame(&mut buf, f);
                continue;
            }
            match rx.try_recv() {
                Ok(f) => {
                    dequeued(&queued, &f);
                    push_frame(&mut buf, f)
                }
                Err(_) => break,
            }
        }
        // A piece at a time, noting each as it goes out (X73).
        let mut out = 0;
        carried.unwritten.store(buf.len(), Ordering::Relaxed);
        while out < buf.len() {
            match writer.write(&buf[out..]).await {
                Ok(n) if n > 0 => {
                    out += n;
                    carried.wrote_at.store(moonlet_core::paths::now_ms(), Ordering::Relaxed);
                    carried.unwritten.store(buf.len() - out, Ordering::Relaxed);
                }
                _ => return,
            }
        }
        if writer.flush().await.is_err() {
            return;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_failing_accept_is_said_at_once_then_once_a_minute_with_how_often_it_failed() {
        let start = std::time::Instant::now();
        let at = |ms: u64| start + Duration::from_millis(ms);
        let mut failures = AcceptFailures::default();
        assert_eq!(failures.failed(at(0)), Some(1));
        assert_eq!(failures.failed(at(100)), None);
        assert_eq!(failures.failed(at(59_900)), None);
        assert_eq!(failures.failed(at(60_000)), Some(3));
        assert_eq!(failures.failed(at(60_100)), None);
    }

    /// X41: an update's sender found the connection open and reads files
    /// for it; the connection ends; then the request is made, while frames
    /// can still be queued on it. It fails at once rather than wait for an
    /// answer nobody can give, as one made just before the end does.
    #[tokio::test]
    async fn a_request_fails_at_once_whether_its_connection_ends_just_before_or_after_it() {
        for ends_first in [true, false] {
            for after_queue in [true, false] {
                let (tx, _frames) = mpsc::unbounded_channel();
                let (urgent, _pings) = mpsc::unbounded_channel();
                let mut conn = Arc::into_inner(Conn::open_for_test(1, "moonletd-worker")).unwrap();
                conn.tx = ClientTx::new(tx);
                conn.urgent = urgent;
                let ten_minutes = Duration::from_secs(600);
                let ask = async {
                    let params = serde_json::json!({});
                    if after_queue {
                        conn.request_after_queue("sync.update", params, ten_minutes).await
                    } else {
                        conn.request("sync.update", params, ten_minutes).await
                    }
                };
                assert!(!conn.is_gone());
                let answer = tokio::time::timeout(Duration::from_secs(5), async {
                    if ends_first {
                        conn.fail_pending();
                        ask.await
                    } else {
                        tokio::join!(biased; ask, async { conn.fail_pending() }).0
                    }
                })
                .await;
                let code = answer.map(|a| a.unwrap_err().code);
                assert_eq!(code.as_deref(), Ok("disconnected"), "ends first: {ends_first}, after the queue: {after_queue}");
            }
        }
    }

    /// What went out, in order: pings, pack chunks and the pack's end.
    async fn written(mut out: tokio::io::DuplexStream) -> Vec<&'static str> {
        let mut order = Vec::new();
        while let Some(f) = read_frame(&mut out).await.unwrap() {
            order.push(match f {
                Frame::Pack { data, .. } if data.is_empty() => "end",
                Frame::Pack { .. } => "chunk",
                Frame::Json(Message::Request { .. }) => "ping",
                _ => "other",
            });
        }
        order
    }

    #[tokio::test]
    async fn a_ping_never_waits_behind_a_pack_queued_before_it() {
        // X60: a 3 MiB pack to a worker, then the central host's ping.
        let (tx, rx) = mpsc::unbounded_channel();
        let (urgent_tx, urgent) = mpsc::unbounded_channel();
        for f in moonlet_proto::pack_frames(7, &vec![0u8; 3 * 1024 * 1024]) {
            tx.send(f).unwrap();
        }
        urgent_tx
            .send(Frame::Json(Message::Request {
                id: 1,
                method: moonlet_proto::methods::WORKER_PING.into(),
                params: serde_json::json!({}),
            }))
            .unwrap();
        drop((tx, urgent_tx));
        let (ours, theirs) = tokio::io::duplex(64 * 1024);
        tokio::spawn(write_loop(ours, urgent, rx, Arc::new(AtomicUsize::new(0)), Arc::default()));
        assert_eq!(written(theirs).await, ["ping", "chunk", "chunk", "chunk", "end"]);
    }
}
