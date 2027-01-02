//! `moonletd`: the moonlet session daemon.
//!
//! * `moonletd daemon` runs the daemon in the foreground (launchd, tests).
//! * `moonletd start` starts it detached if it is not running.
//! * `moonletd proxy` bridges stdio to the daemon socket, starting the daemon
//!   first. Remote hosts are reached with `ssh host moonletd proxy`.
//! * `moonletd restart [--force]` replaces the running daemon (X97).
//! * `moonletd stop` / `moonletd status`.

mod boot;
mod clones;
mod copied_files;
mod copies;
mod cloud;
mod cloud_fake;
mod daemon;
mod exec;
mod heavy;
mod jobs;
mod launch;
mod link;
mod machines;
mod mobile;
mod moves;
mod notify;
mod peer;
mod relay;
mod render;
mod restart;
mod server;
mod service;
mod power;
mod session_copies;
mod signin;
mod sync;
mod takes;
mod team_files;
mod tailnet_cli;
mod update;
mod upgrade;
mod workers;

use std::path::PathBuf;

use anyhow::Result;
use clap::{Parser, Subcommand};
use moonlet_core::client::Client;
use moonlet_proto::methods;
use moonlet_proto::types::DaemonInfo;

#[derive(Parser)]
#[command(name = "moonletd", version, about = "moonlet session daemon")]
struct Cli {
    /// Socket path (defaults to ~/.moonlet/run/moonletd.sock).
    #[arg(long, env = "MOONLET_SOCK", global = true)]
    socket: Option<PathBuf>,
    #[command(subcommand)]
    cmd: Option<Cmd>,
}

#[derive(Subcommand)]
enum ServiceAction {
    Install,
    Uninstall,
    Status,
}

#[derive(Subcommand)]
enum TailnetAction {
    /// Let paired devices connect over the tailnet.
    On,
    /// Stop listening on the tailnet.
    Off,
    /// Print whether and where it listens.
    Status,
}

#[derive(Subcommand)]
enum Cmd {
    /// Run the daemon in the foreground.
    Daemon {
        /// Take over sessions from a running daemon (used by `upgrade`).
        #[arg(long, hide = true)]
        handoff: Option<PathBuf>,
        /// Started at system start by launchd, outside a login session (X113).
        #[arg(long, hide = true)]
        boot: bool,
    },
    /// Replace the running daemon with this binary, keeping every session.
    Upgrade,
    /// Restart the daemon, handing its terminals to a fresh process; exits 3
    /// when it is stuck and only `--force` can restart it (X97).
    Restart {
        /// Kill the running daemon and start a new one; its terminals end.
        #[arg(long)]
        force: bool,
    },
    /// Start the daemon at login: a launchd LaunchAgent (macOS) or a systemd user unit (Linux).
    Service {
        #[command(subcommand)]
        action: ServiceAction,
    },
    /// Start the daemon in the background if needed.
    Start,
    /// Bridge stdin/stdout to the daemon socket.
    Proxy,
    /// Print daemon info as JSON.
    Status,
    /// Stop the daemon and every session it owns.
    Stop,
    /// Tailnet access: other Macs and phones connect over Tailscale (X57).
    Tailnet {
        #[command(subcommand)]
        action: TailnetAction,
    },
    /// Pair this cloud machine with its central host and take heavy
    /// commands (X63); run by the machine's first-boot script.
    Join {
        /// The central host's tailnet addresses, comma-separated.
        addrs: String,
        /// The join code the central host made for this machine.
        code: String,
        /// This machine's name.
        #[arg(long)]
        name: String,
    },
    /// Check a release archive against `<archive>.sig` with moonlet's
    /// updater key (X69); the release workflow runs it.
    #[command(hide = true)]
    VerifyRelease { archive: PathBuf },
    /// Show a one-time code that pairs a Mac or a phone with this host.
    Pair {
        /// The name to type on the other Mac, such as the host's MagicDNS
        /// name (the install script passes it); the host name otherwise.
        #[arg(long)]
        name: Option<String>,
    },
}

fn main() -> Result<()> {
    // Before anything opens a file; logged once the daemon has its log.
    let open_files = moonlet_core::open_files::raise();
    // A release build ignores the test seams, whoever starts it with them.
    // SAFETY: no other thread exists yet.
    unsafe { moonlet_core::seams::drop_in_release() };
    let cli = Cli::parse();
    // The release check needs no home, socket or runtime (X69).
    if let Some(Cmd::VerifyRelease { archive }) = &cli.cmd {
        return update::verify_file(archive);
    }
    if let Some(Cmd::Daemon { boot: true, handoff }) = &cli.cmd {
        // Before the runtime's threads exist: it sets the environment. A
        // handoff keeps serving the terminals it takes, whatever the choice.
        if !boot::start_daemon(handoff.is_none()) {
            return Ok(());
        }
    }
    moonlet_core::paths::migrate_legacy_home();
    let socket = cli.socket.unwrap_or_else(moonlet_core::paths::socket_path);
    let rt = tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .build()?;
    match cli.cmd.unwrap_or(Cmd::Daemon { handoff: None, boot: false }) {
        Cmd::Daemon { handoff, .. } => run_daemon(rt, socket, handoff, open_files),
        Cmd::Upgrade => rt.block_on(upgrade::request_upgrade(&socket, std::env::current_exe()?)),
        Cmd::Restart { force } => match rt.block_on(restart::restart(&socket, std::env::current_exe()?, force))? {
            restart::Outcome::Restarted => Ok(()),
            restart::Outcome::Stuck(why) => {
                eprintln!("{why}");
                std::process::exit(restart::STUCK)
            }
        },
        Cmd::VerifyRelease { .. } => unreachable!("handled before the home is set up"),
        Cmd::Service { action } => {
            match action {
                ServiceAction::Install => service::install()?,
                ServiceAction::Uninstall => service::uninstall()?,
                ServiceAction::Status => {
                    println!("{}", serde_json::to_string_pretty(&service::status()?)?)
                }
            }
            Ok(())
        }
        Cmd::Start => rt.block_on(launch::ensure_running(&socket)),
        Cmd::Proxy => rt.block_on(proxy(socket)),
        Cmd::Status => rt.block_on(async {
            let mut c = Client::connect(&socket, "moonletd-status").await?;
            let info: DaemonInfo = c.request(methods::DAEMON_INFO, ()).await?;
            println!("{}", serde_json::to_string_pretty(&info)?);
            Ok(())
        }),
        Cmd::Tailnet { action } => {
            let enable = match action {
                TailnetAction::On => Some(true),
                TailnetAction::Off => Some(false),
                TailnetAction::Status => None,
            };
            let code = rt.block_on(tailnet_cli::tailnet(&socket, enable))?;
            std::process::exit(code)
        }
        Cmd::Join { addrs, code, name } => rt.block_on(async {
            let mut c = tailnet_cli::connect_as_app(&socket, "moonletd-join").await?;
            let join = methods::LinkJoin {
                addrs: addrs.split(',').map(|a| a.trim().to_string()).filter(|a| !a.is_empty()).collect(),
                code,
                name,
            };
            let _: serde_json::Value = c.request(methods::LINK_JOIN, join).await?;
            Ok(())
        }),
        Cmd::Pair { name } => {
            let code = rt.block_on(tailnet_cli::pair(&socket, name))?;
            std::process::exit(code)
        }
        Cmd::Stop => rt.block_on(async {
            let mut c = Client::connect(&socket, "moonletd-stop").await?;
            let _: bool = c.request(methods::DAEMON_SHUTDOWN, ()).await?;
            Ok(())
        }),
    }
}

fn init_logging() {
    use tracing_subscriber::EnvFilter;
    let filter = EnvFilter::try_from_env("MOONLET_LOG").unwrap_or_else(|_| EnvFilter::new("info"));
    let log = moonlet_core::paths::log_file();
    if let Some(dir) = log.parent() {
        let _ = moonlet_core::paths::ensure_private_dir(dir);
    }
    // A line that cannot be written is dropped. Told on stderr, it would
    // panic where stderr fails too, with the log file locked, and every
    // later line would then panic as well.
    match std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(&log)
    {
        Ok(file) => tracing_subscriber::fmt()
            .with_env_filter(filter)
            .with_ansi(false)
            .log_internal_errors(false)
            .with_writer(std::sync::Mutex::new(file))
            .init(),
        Err(_) => tracing_subscriber::fmt().with_env_filter(filter).log_internal_errors(false).init(),
    }
}

fn run_daemon(
    rt: tokio::runtime::Runtime,
    socket: PathBuf,
    handoff: Option<PathBuf>,
    open_files: std::io::Result<Option<(u64, u64)>>,
) -> Result<()> {
    init_logging();
    match open_files {
        Ok(Some((old, new))) => tracing::info!(old, new, "raised the open-file limit"),
        Ok(None) => {}
        Err(e) => tracing::warn!("cannot raise the open-file limit: {e}"),
    }
    // A panic says where it happened, never its words: they may quote a
    // page of the team's wiki or another file (X142 10c).
    std::panic::set_hook(Box::new(|info| {
        let thread = std::thread::current();
        let at = info.location().map_or_else(|| "an unknown place".to_string(), |l| format!("{}:{}:{}", l.file(), l.line(), l.column()));
        // Not `eprintln!`: it panics itself when stderr cannot be written,
        // and a panic in here ends the daemon.
        use std::io::Write;
        let thread = thread.name().unwrap_or("<unnamed>");
        let _ = writeln!(std::io::stderr(), "thread '{thread}' panicked at {at}");
        // And in moonletd.log: a daemon launchd started has no stderr.
        tracing::error!("thread '{thread}' panicked at {at}");
    }));
    // A dead client must never kill the daemon.
    unsafe {
        libc::signal(libc::SIGPIPE, libc::SIG_IGN);
        libc::signal(libc::SIGHUP, libc::SIG_IGN);
    }
    let served: Result<()> = rt.block_on(async move {
        let handoff = handoff;
        let mut bound = None;
        // The terminals of the daemon started at system start, once it gave them.
        let mut from_boot = None;
        if handoff.is_none() {
            // The app credential exists before anyone can connect, so the
            // app never reads a missing one (X75).
            if let Err(e) = moonlet_core::app_token::load_or_create(&moonlet_core::app_token::file()) {
                tracing::error!("cannot keep the app credential: {e}");
            }
            // Bind first so clients waiting for the socket never time out;
            // they queue in the backlog while the login env is captured.
            loop { match server::bind(&socket).await {
                Ok(l) => bound = Some(l),
                Err(e) if e.to_string().contains("already listening") => {
                    // A daemon started at system start hands its terminals
                    // to the one a login starts, which can read the
                    // Keychain (X113).
                    match boot::take_over_from_boot(&socket).await {
                        Ok(Some(given)) => {
                            tracing::info!("taking over from the daemon started at system start");
                            let path = PathBuf::from(given.path);
                            match tokio::task::spawn_blocking(move || upgrade::receive(&path, Some(&given.secret))).await? {
                                Ok(incoming) => from_boot = Some(incoming),
                                Err(e) => {
                                    // It kept a chat it could not save: ask again,
                                    // or that chat waits for another login.
                                    if boot::called_off(&socket).await {
                                        tracing::warn!("the daemon started at system start called the takeover off; asking again in {}s", boot::TAKE_OVER_AGAIN.as_secs());
                                        tokio::time::sleep(boot::TAKE_OVER_AGAIN).await;
                                        continue;
                                    }
                                    // It keeps serving; launchd must not keep
                                    // restarting us (X113).
                                    tracing::warn!("the daemon started at system start did not hand over, and keeps serving: {e:#}; exiting");
                                    std::process::exit(0);
                                }
                            }
                        }
                        result => {
                            if let Err(e) = result {
                                tracing::warn!("cannot take over from the daemon started at system start: {e:#}");
                            }
                            // Not a failure: launchd must not keep restarting us.
                            tracing::info!("{e:#}; exiting");
                            std::process::exit(0);
                        }
                    }
                }
                Err(e) => {
                    tracing::error!("cannot listen: {e:#}");
                    return Err(e);
                }
            }
            break;
            }
        }
        let fresh = handoff.is_none() && from_boot.is_none();
        let incoming = match (from_boot, handoff) {
            (Some(incoming), _) => Some(incoming),
            (None, Some(path)) => match tokio::task::spawn_blocking(move || upgrade::receive(&path, None)).await? {
                Ok(incoming) => Some(incoming),
                Err(e) => {
                    tracing::error!("handoff failed: {e:#}");
                    return Err(e);
                }
            },
            (None, None) => None,
        };
        let (listener, daemon) = match (bound, incoming) {
            (Some(listener), _) => {
                tracing::info!(pid = std::process::id(), socket = %socket.display(), "moonletd listening");
                let env = tokio::task::spawn_blocking(launch::login_environment).await?;
                set_path(&env);
                (listener, daemon::Daemon::new(socket.clone(), env))
            }
            (None, None) => unreachable!("either bound or handed a socket"),
            (None, Some(incoming)) => {
                // Upgrade: take the PTYs first, then the socket once the old
                // daemon lets go of it.
                // Terminals get a freshly captured login environment, never
                // the old daemon's: an older daemon may have inherited
                // credentials from whatever started it.
                let env = tokio::task::spawn_blocking(launch::login_environment).await?;
                set_path(&env);
                let daemon = daemon::Daemon::new(socket.clone(), env);
                let sessions = daemon.terminals.clone();
                tokio::task::spawn_blocking(move || upgrade::adopt(incoming, &sessions)).await??;
                let mut attempt = 0;
                let listener = loop {
                    match server::bind(&socket).await {
                        Ok(l) => break l,
                        Err(e) if attempt < 200 => {
                            attempt += 1;
                            tracing::debug!("waiting for the old daemon to release the socket: {e:#}");
                            tokio::time::sleep(std::time::Duration::from_millis(50)).await;
                        }
                        Err(e) => return Err(e),
                    }
                };
                tracing::info!(pid = std::process::id(), "moonletd listening after upgrade");
                (listener, daemon)
            }
        };
        // As soon as there is a daemon to stop: startup can take a while.
        stop_with_owner(&daemon);
        upgrade::write_pid(&socket);
        update::clean_leftovers();
        // Outside a login session Claude cannot read its sign-in: chats
        // hold their messages for the daemon a login starts (X113).
        if boot::started_at_boot() {
            daemon.chats.wait_for_login();
        }
        let chats = daemon.chats.restore();
        if chats > 0 {
            tracing::info!(chats, "restored structured agent conversations");
        }
        // Before anything is given a terminal's id (X127).
        daemon.sessions.check_chat_records();
        // A daemon that crashed left its agents' processes and its terminals'
        // jobs running; after a handoff the terminals are this daemon's own,
        // and what the old one recorded stays recorded while it runs: jobs
        // of exited shells, which are not handed over, among it (X79).
        let leftovers = moonlet_core::leftovers::file(&socket);
        let inherited = if fresh { moonlet_core::leftovers::reap(&leftovers) } else { moonlet_core::leftovers::load(&leftovers) };
        daemon.chats.record_leftovers(leftovers, inherited);
        daemon.sessions.relink_terminals();
        // Before anything can ask, phones and the socket alike, so
        // `project.list` never lacks one (X41).
        daemon.sessions.fill_identities().await;
        // Clones made for copies before they were named by their origin.
        if let Err(e) = daemon.sessions.name_clone_projects(&moonlet_core::paths::home().join("clones")) {
            tracing::warn!("cannot name the projects of clones: {e:#}");
        }
        // Workspaces shared with the account's other members (X68), once
        // projects have the identities its sections name them by.
        link::attach_account(&daemon);
        let restored = daemon.sessions.restore_after_restart();
        if restored > 0 {
            tracing::info!(restored, "restarted workspace sessions after daemon restart");
        }
        let d = daemon.clone();
        // Registered before the daemon says it is ready, so an upgrade asked
        // for right after finds the handler.
        use tokio::signal::unix::{SignalKind, signal};
        let mut term = signal(SignalKind::terminate())?;
        let mut usr2 = signal(SignalKind::user_defined2())?;
        tokio::spawn(async move {
            loop {
                tokio::select! {
                    _ = term.recv() => {
                        // launchd kills this daemon 5 s after the signal, and
                        // its agents may take 3 s to end. macOS, as it shuts
                        // down, waits 3 s. The agents may get the signal too:
                        // the chats are told at once, so none counts as failed.
                        tokio::join!(d.finish_wiki_round(std::time::Duration::from_millis(1_500)), d.chats.shutdown());
                        d.request_shutdown();
                        return;
                    }
                    _ = usr2.recv() => {
                        if let Err(e) = upgrade::hand_off(d.clone(), None).await {
                            tracing::error!("upgrade failed, still serving: {e:#}");
                        }
                    }
                }
            }
        });
        // Phones over Tailscale, when the user allows them (X39).
        mobile::spawn(daemon.clone());
        // A design's snapshot when its agent ends a turn (X65).
        daemon.snapshot_agent_turns();
        // No idle sleep while an agent is in the middle of a turn (X73).
        daemon.keep_awake_for_turns();
        // Design systems kept per workspace move into the library (X95),
        // before their copies are looked at.
        daemon.move_systems_to_library().await;
        // Designs follow a merged workspace (X71).
        daemon.follow_merges();
        // Sessions archived once their PR merges (X116).
        daemon.follow_prs();
        // Teammates' spending and scheduled routines (X132).
        daemon.follow_team();
        daemon.sessions.watch_channel_asks();
        // Design systems and designs on every member of the account (X71).
        daemon.keep_design_copies();
        // Each workspace's wiki between the Macs (X142 8).
        daemon.follow_wiki();
        daemon.keep_session_copies();
        // The Mac's sleep hands its sessions to the central host (X73).
        power::spawn(daemon.clone());
        // Copies of the artifacts sessions refer to follow their homes (X114).
        daemon.follow_artifacts();
        // The session designs saved before a restart, watched again at once.
        daemon.watch_saved_session_designs();
        // Designs of sessions archived meanwhile become workspace designs (X101).
        daemon.adopt_session_designs().await;
        // Cloud machines: the sweep and the startup deadlines (X63).
        daemon.machines.start();
        // Live copies, before the link they may open (X60).
        sync::spawn(daemon.clone());
        // This Mac's link to its central host, when one is set (X41).
        link::spawn(daemon.clone());
        // A daemon that took over already told systemd (X58).
        if fresh {
            notify::ready();
        }
        // What chats held while the daemon started at system start ran
        // goes to their agents now (X113).
        if !boot::started_at_boot() {
            daemon.chats.start_waiting();
        }
        // Tests: a daemon that ends by itself while serving.
        match std::env::var("MOONLET_TEST_END_SERVING").as_deref() {
            Ok("error") => anyhow::bail!("the test ended it"),
            Ok("panic") => panic!("the test ended it"),
            _ => {}
        }
        server::serve(daemon, listener, socket).await
    });
    // In moonletd.log too, not only on the stderr `main` prints it to.
    if let Err(e) = &served {
        tracing::error!("moonletd stops: {e:#}");
    }
    served?;
    tracing::info!("moonletd stopped");
    // After a handoff the PTYs live on in the new daemon; otherwise exiting
    // drops every PTY master and sessions end with SIGHUP.
    std::process::exit(0);
}

/// Tests start their daemons with `MOONLET_EXIT_WITH` set to the test
/// process's pid. Once that process is gone, the daemon shuts down as on
/// SIGTERM, stopping its agents too, so a test run killed before it could
/// stop its daemons leaves none running.
fn stop_with_owner(daemon: &std::sync::Arc<daemon::Daemon>) {
    let Some(pid) = std::env::var("MOONLET_EXIT_WITH").ok().and_then(|v| v.parse::<libc::pid_t>().ok()).filter(|p| *p > 0) else {
        return;
    };
    let d = daemon.clone();
    tokio::spawn(async move {
        loop {
            // SAFETY: signal 0 only checks that the process exists.
            let gone = unsafe { libc::kill(pid, 0) } != 0
                && std::io::Error::last_os_error().raw_os_error() == Some(libc::ESRCH);
            if gone {
                tracing::info!(pid, "the process this daemon was started for is gone; stopping");
                d.request_shutdown();
                return;
            }
            tokio::time::sleep(std::time::Duration::from_secs(1)).await;
        }
    });
}

fn set_path(env: &std::collections::BTreeMap<String, String>) {
    if let Some(path) = env.get("PATH") {
        // SAFETY: called before any task reads the environment.
        unsafe { std::env::set_var("PATH", path) };
    }
}

async fn proxy(socket: PathBuf) -> Result<()> {
    launch::ensure_running(&socket).await?;
    // A freshly installed helper takes over from an older running daemon
    // before bridging, so remote upgrades never cost sessions (S3).
    let outdated = match Client::connect(&socket, "moonletd-proxy").await {
        Ok(c) => {
            !matches!(&c.welcome, moonlet_proto::Message::Welcome { daemon_version, .. } if daemon_version == env!("CARGO_PKG_VERSION"))
        }
        Err(_) => true,
    };
    if outdated
        && upgrade::pid_file(&socket).exists()
        && let Err(e) = upgrade::request_upgrade(&socket, std::env::current_exe()?).await
    {
        eprintln!("moonletd: upgrade of the running daemon failed: {e:#}");
    }
    let stream = tokio::net::UnixStream::connect(&socket).await?;
    let (mut sr, mut sw) = stream.into_split();
    // Stdin EOF only half-closes the socket: replies still in flight reach
    // stdout, and the proxy exits when the daemon closes the stream.
    let vouch = ssh_session_command();
    let up = tokio::spawn(async move {
        let mut stdin = tokio::io::stdin();
        if forward_hello(&mut stdin, &mut sw, vouch).await.is_ok() {
            let _ = tokio::io::copy(&mut stdin, &mut sw).await;
        }
        let _ = tokio::io::AsyncWriteExt::shutdown(&mut sw).await;
    });
    let mut stdout = tokio::io::stdout();
    let _ = tokio::io::copy(&mut sr, &mut stdout).await;
    let _ = tokio::io::AsyncWriteExt::flush(&mut stdout).await;
    up.abort();
    Ok(())
}

/// Whether this proxy runs as an SSH session's command (X75), so the SSH
/// login proved who the user is: sshd started it, directly or through the
/// login shell, and it is not in a moonlet terminal. The daemon checks the
/// same for itself before it takes the proxy for the app.
fn ssh_session_command() -> bool {
    let parent = std::os::unix::process::parent_id();
    // Linux hides sshd's executable from the user, so its kernel name
    // stands in; the daemon checks the session again itself.
    let name = |pid| moonlet_core::process::name(pid).or_else(|| moonlet_core::process::kernel_name(pid));
    let mut names = Vec::new();
    if let Some(n) = name(parent) {
        names.push(n);
        if let Some(n) = moonlet_core::process::parent(parent).and_then(name) {
            names.push(n);
        }
    }
    let names: Vec<&str> = names.iter().map(String::as_str).collect();
    moonlet_core::app_token::ssh_session_command(|var| std::env::var_os(var).is_some(), &names)
}

/// Forwards the client's first frame. The Mac's app cannot read this host's
/// app credential (X75), so when the proxy runs as an SSH session's command
/// (`vouch`), a `hello` from `moonlet-app` gets it here, and so does one
/// from a phone the Mac routes here (`moonlet-mobile`), which the daemon
/// then takes for a routed phone, not the app (A6). A credential the
/// client sent never goes through: the daemon would take the proxy for the
/// app. Any other first frame goes on unchanged.
async fn forward_hello(
    from: &mut (impl tokio::io::AsyncRead + Unpin),
    to: &mut (impl tokio::io::AsyncWrite + Unpin),
    vouch: bool,
) -> std::io::Result<()> {
    use moonlet_proto::{Frame, Message};
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    let mut raw = vec![0u8; 4];
    from.read_exact(&mut raw).await?;
    let len = u32::from_be_bytes([raw[0], raw[1], raw[2], raw[3]]) as usize;
    if (1..=moonlet_proto::MAX_FRAME_LEN).contains(&len) {
        raw.resize(4 + len, 0);
        from.read_exact(&mut raw[4..]).await?;
    }
    let mut frames = moonlet_proto::FrameDecoder::new();
    frames.push(&raw);
    if let Ok(Some(Frame::Json(Message::Hello { protocol, client, app_token: sent }))) = frames.next_frame() {
        let token = if vouch && (client == daemon::APP_CLIENT || client == daemon::MOBILE_CLIENT) {
            moonlet_core::app_token::read(&moonlet_core::app_token::file())
        } else {
            None
        };
        if sent.is_some() || token.is_some() {
            let hello = Frame::Json(Message::Hello { protocol, client, app_token: token });
            raw = moonlet_proto::encode_frame(&hello).map_err(std::io::Error::other)?;
        }
    }
    to.write_all(&raw).await
}
