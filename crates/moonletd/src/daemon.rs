//! Daemon state and request dispatch.

use moonlet_core::account::log_owner;
use std::collections::{BTreeMap, HashMap};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::sync::atomic::{AtomicBool, Ordering};

use moonlet_core::design::history::Take;
use moonlet_core::design::library::LIBRARY;
use moonlet_core::design::place::{DesignAt, Place};
use moonlet_core::fs::Watchers;
use moonlet_core::hooks::{self, HookPaths};
use moonlet_core::paths::{hostname, now_ms};
use moonlet_core::chat::runtime::{ChatCreate, ChatManager, chats_dir};
use moonlet_core::session::SessionManager;
use moonlet_core::terminal::TerminalManager;
use moonlet_core::terminal_read::{self, TerminalReads};
use moonlet_core::tasks::{TaskRelay, TaskSnapshots};
use moonlet_core::synced_store::{TEAM, WIKI};
use moonlet_core::synced_disk::PastCap;
use moonlet_core::synced_transfer::HELD_LISTED;
use moonlet_core::{file_actions, fs, git, git_settings, tasks};
use moonlet_proto::methods as m;
use moonlet_proto::types::DaemonInfo;
use moonlet_proto::{Message, PROTOCOL_VERSION, RpcError};
use serde::Serialize;
use serde::de::DeserializeOwned;
use serde_json::Value;
use tokio::sync::watch;

use crate::server::Conn;

/// How often a member looks again for sessions to bring back (X73).
const BRING_BACK_EVERY: std::time::Duration = std::time::Duration::from_secs(5);

/// How long a link may carry nothing during a bring before it is checked
/// and made again: the central host's wait for an unreachable member (X73).
const BRING_SILENCE: std::time::Duration = std::time::Duration::from_secs(30);

/// How long a wake waits for the central host to answer a hand-over sent
/// again, its agents stopped meanwhile (X73): it takes each session in one
/// after another.
const RESEND_WAIT: std::time::Duration = std::time::Duration::from_secs(120);

/// How many times a session waiting to come back is tried (X73): about
/// ten minutes at [`BRING_BACK_EVERY`].
const BRING_BACK_TRIES: u32 = 120;

/// What the Mac's last sleep left to its wake (X73).
#[derive(Default)]
struct Asleep {
    /// The chats it froze.
    frozen: Vec<moonlet_proto::TerminalId>,
    /// The sessions the central host answered it took.
    taken: std::collections::HashSet<String>,
    /// The `epoch` of each session this member owned as it went to sleep.
    epochs: std::collections::HashMap<String, u64>,
    /// How many sleeps began: a wake that a newer sleep overtook leaves
    /// what it holds to that sleep's wake.
    sleeps: u64,
    /// Between a sleep and its wake: no session comes back meanwhile.
    sleeping: bool,
}

/// A session's `epoch` in its account record: 1 for a record from before
/// X73, which had none (X73).
fn epoch_of(record: Option<&moonlet_core::account::Record>) -> u64 {
    record.and_then(|r| r.get("epoch")).and_then(Value::as_u64).unwrap_or(1)
}

/// What looks for sessions another member now owns keep between them (X73).
#[derive(Default)]
struct LettingGo {
    /// Sessions whose gap is kept already, not let go of yet: a later try
    /// never keeps it again.
    kept: std::collections::HashSet<String>,
    /// Set while later tries are on their way.
    later: bool,
}

pub struct Daemon {
    pub terminals: Arc<TerminalManager>,
    pub chats: Arc<ChatManager>,
    pub sessions: Arc<SessionManager>,
    /// Design systems and designs under `~/.moonlet/design` (X64, X65).
    design: moonlet_core::design::store::Store,
    /// The plans sessions' chats proposed (X114).
    plans: Arc<moonlet_core::artifact::Plans>,
    /// The artifacts sessions refer to, and their copies (X114).
    refs: Arc<moonlet_core::artifact::refs::Refs>,
    /// One per session's reference (X114): its copy is built, noted and
    /// put in place by one task at a time, so an older copy never lands
    /// after a newer one.
    ref_locks: Mutex<HashMap<String, Arc<tokio::sync::Mutex<()>>>>,
    /// Design systems and workspace designs on every member (X71).
    pub copies: Arc<crate::copies::DesignCopies>,
    /// Synced folders this host keeps as the central host (X142 6c).
    team_folders: Arc<crate::team_files::TeamFolders>,
    /// This host's own copy of each synced folder, as a member (X142 6c).
    member_folders: Arc<crate::team_files::MemberFolders>,
    /// Rung for a wiki round soon (X142 8): a page changed, the Mac woke,
    /// the link came up, or the central host took a member's change.
    wiki_kick: Arc<tokio::sync::Notify>,
    /// The digests of the wiki's days this host has read (X142 9a).
    wiki_days: Arc<crate::team_files::DayDigests>,
    /// The purges a warning was logged for that stopped a wiki's rounds.
    wiki_stopped: crate::team_files::OncePerPurges,
    /// Each member's folder requests this minute (X142 10c).
    folder_rate: crate::team_files::FolderRate,
    /// Copies of every member's sessions on the central host (X72).
    pub session_copies: Arc<crate::session_copies::SessionCopies>,
    /// One look at a time for sessions another member now owns (X73).
    letting_go: tokio::sync::Mutex<LettingGo>,
    /// One look at a time for sessions to bring back (X73).
    bringing_back: tokio::sync::Mutex<()>,
    /// How often each session waiting to come back was tried (X73).
    bring_tries: Mutex<HashMap<String, u32>>,
    /// On the central host: the user items each session's chats held as
    /// it took the session in (X73), so only one typed here since counts
    /// as using it.
    took_with: Mutex<HashMap<String, std::collections::HashSet<String>>>,
    /// The chats and asks of each session this host took in from a copy
    /// (X73), by the ids its member gave them, so a message or an answer
    /// sent for the member's session still reaches it here.
    took_chats: Mutex<HashMap<String, TookChats>>,
    /// One take-over for a message or an answer of a session at a time
    /// (X73): the next one finds it taken and delivers here.
    continuing: Mutex<HashMap<String, Arc<tokio::sync::Mutex<()>>>>,
    /// The copied files of this member's checkouts (X74).
    checkouts: crate::copied_files::Checkouts,
    /// Where the user was last active (X75).
    presence: Mutex<Presence>,
    /// URLs that came for this Mac's app while it was not connected, and
    /// how many of its connections are open (X75). Not `apps`, the app
    /// connections a phone's task requests go to (X76).
    waiting_shows: Mutex<moonlet_core::browser::Waiting<m::BrowserShow>>,
    local_apps: std::sync::atomic::AtomicUsize,
    /// On the central host, the same for each paired phone (X75).
    phone_shows: Mutex<PhoneShows>,
    /// What this Mac's app sends in `hello` to prove it is the app (X75).
    app_token: String,
    /// The executable a test connects from as the app (X75), from
    /// `MOONLET_TEST_APP_EXE`.
    test_app_exe: Option<std::path::PathBuf>,
    /// sshd's executable for a test (X75), from `MOONLET_TEST_SSHD_EXE`.
    test_sshd_exe: Option<std::path::PathBuf>,
    /// Sign-ins on this member that wait for the browser to come back (X75).
    callbacks: crate::signin::Callbacks,
    /// URLs whose forward's port was taken here, by URL, for Retry (X75).
    taken: crate::signin::Taken,
    /// The ports this Mac forwards to other members' sign-ins (X75).
    forwards: crate::signin::Forwards,
    /// The sign-in commands the user approved on this member (X75).
    approvals: crate::signin::Approvals,
    /// On the central host: sign-ins shown on the phone that have to finish
    /// on a Mac, for the next Mac app the user touches, until they lapse.
    for_next_mac: Mutex<Vec<(std::time::Instant, m::BrowserShow)>>,
    /// Whether a Sign in on every member runs (X75): one at a time, so
    /// their browsers never compete.
    signing_in: Arc<std::sync::atomic::AtomicBool>,
    /// This member's sign-ins that Sign in on every member started, for
    /// the central host to wait for and relay (X75).
    signins_here: crate::signin::Started,
    /// On the central host: the sign-ins it relays, with the member that
    /// started each, the only one that follows or waits for it (X75).
    signins_relayed: crate::signin::Started,
    /// What the Mac's last sleep left to its wake (X73).
    asleep: Mutex<Asleep>,
    /// Sessions handed to the central host before a sleep and not
    /// answered yet, in `moves.json` (X73).
    moves: crate::moves::Moves,
    /// One sending of [`Self::moves`] again at a time (X73).
    handing_over: tokio::sync::Mutex<()>,
    /// Sessions this member asked the central host for and has neither
    /// taken in nor handed back yet, in `takes.json` (X73).
    takes: crate::takes::Takes,
    /// One bring of each session at a time, settling a take in flight
    /// included (X73).
    bringing: Mutex<HashMap<String, Arc<tokio::sync::Mutex<()>>>>,
    /// One settling of [`Self::takes`] at a time (X73).
    settling_takes: tokio::sync::Mutex<()>,
    /// On the central host: one give or hand-back of each session at a
    /// time (X73).
    giving: Mutex<HashMap<String, Arc<tokio::sync::Mutex<()>>>>,
    /// Hand-backs of sessions the account gives this member that the
    /// central host refused, each at its ownership number, or tried too
    /// often: not sent again until the daemon starts again (X73).
    backs_refused: Mutex<HashMap<(String, u64), u32>>,
    /// On the central host: how many hand-overs each member sent, so an
    /// older one leaves what it has not taken yet to a newer one (X73).
    yields: Mutex<HashMap<String, u64>>,
    /// On the central host: one hand-over of each member taken in at a
    /// time (X73).
    yielding: Mutex<HashMap<String, Arc<tokio::sync::Mutex<()>>>>,
    /// Per design system (X64): one start of its agent, or one change of its
    /// record or folder, at a time.
    design_locks: Mutex<HashMap<String, Arc<tokio::sync::Mutex<()>>>>,
    /// Announces changes under `~/.moonlet/design` as `design.changed` (X64).
    _design_watch: Option<moonlet_core::design::watch::Watching>,
    /// Each workspace design's edits by hand saved since its last snapshot
    /// (X65): what they did, and how many saves, so only the last save's
    /// wait takes the snapshot.
    hand_edits: Mutex<HashMap<String, HandEdits>>,
    /// On the central host: when it took each session in since it started
    /// (ms, X73), so it knows whether a member was cut off from it since.
    mine_since: Mutex<HashMap<String, u64>>,
    /// The watches of the sessions' worktrees that hold session designs,
    /// by session, which announce their changes as `design.changed` (X65).
    session_watches: Mutex<HashMap<(String, PathBuf), moonlet_core::design::watch::Watching>>,
    /// How long edits by hand stop before their snapshot is taken: 10 s, or
    /// `MOONLET_DESIGN_QUIET_MS` (tests).
    edits_quiet: std::time::Duration,
    /// Tests only, `MOONLET_DESIGN_TURNS_HELD`: while the file it names is
    /// there, the snapshots of design agents' steps wait in line, as one
    /// waits behind another design's slow snapshot, so a start is heard late.
    turns_held: Option<PathBuf>,
    /// The app that renders design cards, and the cards it is rendering (X64).
    renders: crate::render::Renders,
    reads: TerminalReads,
    watchers: Arc<Watchers>,
    started_at: u64,
    shutdown: watch::Sender<bool>,
    handed_off: AtomicBool,
    upgrading: AtomicBool,
    /// Last `claude auth status` per profile id (`None`: the default), X33.
    accounts: Mutex<HashMap<Option<String>, moonlet_proto::types::ProfileAccount>>,
    /// A `claude update` is running (X36).
    claude_updating: AtomicBool,
    /// Phone access over Tailscale (X39).
    pub mobile: Arc<crate::mobile::Mobile>,
    /// Clones started from Add project (X59).
    clones: Arc<crate::clones::Clones>,
    /// This Mac's link to its central host (X41).
    pub link: Arc<crate::link::WorkerLink>,
    /// The workers linked to this daemon as their central host (X41).
    pub workers: Arc<crate::workers::Workers>,
    /// Live copies: this Mac's of sessions on its central host, and the
    /// ones this daemon serves as a central host (X60).
    pub sync: Arc<crate::sync::LiveCopies>,
    /// Approved heavy commands and routing decisions (X62).
    pub(crate) heavy: Arc<crate::heavy::Heavy>,
    /// Cloud workers' settings and machines (X63).
    cloud: Arc<crate::cloud::CloudSettings>,
    pub machines: Arc<crate::machines::Machines>,
    /// Heavy commands running on this machine or routed to its workers (X62).
    pub runs: Arc<crate::exec::Runs>,
    /// Keeps this Mac from idle sleep while heavy commands run on it or its
    /// agents are in the middle of a turn (X62, X73).
    pub awake: Arc<crate::power::KeepAwake>,
    /// Routed commands passed between two members (X89).
    pub relay: Arc<crate::relay::Relay>,
    /// Every session's routed commands, with their output (X62).
    jobs: Arc<crate::jobs::Jobs>,
    /// Sessions whose archive when their PR merged is being looked at
    /// (X116), so the daemon's check and the app's poll do not race.
    auto_archiving: Mutex<std::collections::HashSet<String>>,
    /// What auto-fix keeps about each session's PR (X117).
    autofix: moonlet_core::autofix::Store,
    /// Sessions whose auto-fix is being looked at (X117).
    auto_fixing: Mutex<std::collections::HashSet<String>>,
    /// The `gh` login, read once (X117): its own comments are never sent.
    gh_viewer: tokio::sync::Mutex<Option<String>>,
    /// Board snapshots the app shares, and the phone's requests to it (X76).
    task_snapshots: Arc<TaskSnapshots>,
    task_relay: TaskRelay,
    /// Connections of the moonlet app, oldest first, to send a phone's task requests to (X76).
    apps: Mutex<BTreeMap<u64, moonlet_core::terminal::ClientTx>>,
}

pub type HandlerResult = Result<Value, RpcError>;

/// A request this daemon answered, at debug: enough to follow a link, a
/// sync round, a routed run or a session move in a test's kept log. What
/// only reads, which apps and tests ask for many times a second, only when
/// refused.
fn log_call(conn: &Conn, method: &str, r: &HandlerResult) {
    let reads = method.rsplit('.').next().is_some_and(|v| {
        ["status", "info", "list", "get", "read", "ping"]
            .iter()
            .any(|r| v == *r || v.strip_prefix(r).is_some_and(|rest| rest.starts_with('_')))
    });
    match r {
        Err(e) => tracing::debug!(client = %conn.client, conn = conn.id, method, "refused: {}: {}", e.code, e.message),
        Ok(_) if !reads => tracing::debug!(client = %conn.client, conn = conn.id, method, "answered"),
        Ok(_) => {}
    }
}

/// How long edits by hand stop before their snapshot is taken (X65).
const EDITS_QUIET: std::time::Duration = std::time::Duration::from_secs(10);

/// A design's edits by hand saved since its last snapshot (X65).
#[derive(Default)]
struct HandEdits {
    /// What each save did, as the app said with it, in the order they were
    /// saved, each with whether the design's agent worked as it was saved:
    /// those go with its turn, also when the daemon hears it start only
    /// after them.
    edits: Vec<(bool, String)>,
    /// One was saved while the agent did not work.
    before: bool,
    /// One was saved while the agent worked.
    in_turn: bool,
    /// Saves so far: a wait that ends after a later save takes nothing.
    saves: u64,
    /// The wait for them to stop, the latest save's: a later save cancels it.
    quiet: Option<tokio::task::AbortHandle>,
}

impl HandEdits {
    /// What all of them did, in the order they were saved.
    fn all(&self) -> Vec<String> {
        self.edits.iter().map(|(_, e)| e.clone()).collect()
    }
}

/// A design's locks (X65), each guarding one thing.
#[derive(Debug, Clone, Copy)]
enum DesignLock {
    /// One start of its agent, or one removal, at a time.
    Agent,
    /// One change of its `comments.json` at a time, so two never read the
    /// same pins and the later write drops the earlier one's; its own, so a
    /// comment never waits for an agent to start.
    Comments,
    /// One save of its pages by moonlet at a time, `design.write_page` or
    /// `check --fix`, so a save's check of the version it was made over and
    /// its replace are never split by another of moonlet's (another writer,
    /// such as the design's agent, does not take it: see
    /// `Store::write_page`). Taken before [`DesignLock::History`].
    Pages,
    /// One snapshot or restore at a time, so two never take the same number.
    History,
    /// One update of a session design's copies of its design system.
    System,
}

/// Whose turn a design's snapshots follow (X65): a workspace design's own
/// agent's, or a session's agent's for its session designs (entry 12).
#[derive(Debug, Clone, PartialEq, Eq)]
enum TurnOf {
    Design { workspace: String, slug: String },
    Session(String),
}

/// The turn an agent's terminal works in for the design snapshots, if any:
/// a workspace design's agent (its tag), or a session's structured agent.
fn turn_of(t: &moonlet_proto::types::TerminalInfo) -> Option<TurnOf> {
    use moonlet_proto::types::{DesignAgentKind, TerminalKind};
    match &t.design {
        Some(d) if d.kind == DesignAgentKind::Design => Some(TurnOf::Design { workspace: d.workspace.clone(), slug: d.slug.clone() }),
        Some(_) => None,
        None => t.session_id.clone().filter(|_| t.chat && t.kind == TerminalKind::Agent).map(TurnOf::Session),
    }
}

/// What a design's agent does, for the design's snapshots (X65).
#[derive(Debug, Clone, Copy)]
enum AgentStep {
    /// It starts working: the edits by hand not kept yet are kept first.
    Starts,
    /// It ends a turn: the turn's snapshot.
    EndsTurn,
}

/// A raised flag, lowered when dropped: also when the request that raised
/// it ends early.
struct Flag<'a>(&'a AtomicBool);

impl<'a> Flag<'a> {
    /// None when the flag is already up.
    fn raise(flag: &'a AtomicBool) -> Option<Self> {
        (!flag.swap(true, Ordering::SeqCst)).then_some(Flag(flag))
    }
}

impl Drop for Flag<'_> {
    fn drop(&mut self) {
        self.0.store(false, Ordering::SeqCst);
    }
}

/// How a workspace design's agent begins (X65).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Conversation {
    /// From the design's kept conversation, when there is one.
    Last,
    /// A new one, the brief its first message (New conversation).
    New,
}

/// New conversation within the agent's turn, which it would cut off.
#[derive(Debug)]
struct DesignBusy;

impl std::fmt::Display for DesignBusy {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Claude is working on the design: start a new conversation once it stops")
    }
}

impl std::error::Error for DesignBusy {}

/// The chat of a Design mode agent (X64, X65): Claude Code, with no
/// session, in the Claude profile of workspace `profile` (the default one
/// without), started as `launch` says, in `mode` when given, and tagged so.
fn agent_chat_create(launch: &moonlet_core::design::agent::Launch, mode: Option<String>, tag: moonlet_proto::types::DesignAgent, profile: Option<String>) -> anyhow::Result<ChatCreate> {
    Ok(ChatCreate {
        cwd: launch.cwd.clone(),
        agent: "claude".into(),
        model: None,
        effort: None,
        mode: Some(mode.unwrap_or_else(|| launch.mode.clone())),
        name: launch.title.clone(),
        title: Some(launch.title.clone()),
        session_id: None,
        env: Default::default(),
        add_dirs: launch.add_dirs.clone(),
        // Never moonlet's own state, whatever the agent's mode (SAN-17).
        settings: Some(moonlet_core::design::agent::deny_state(&launch.settings, &real_home())?),
        workspace: profile,
        design: Some(tag),
    })
}

/// moonlet's home as a real path, as Claude's rules match paths.
fn real_home() -> PathBuf {
    let home = moonlet_core::paths::home();
    home.canonicalize().unwrap_or(home)
}

/// A design system's or a workspace design's key in the daemon's maps.
fn design_key(workspace: &str, slug: &str) -> String {
    format!("{workspace}/{slug}")
}

/// The design calls that name one design (X65), as a [`m::DesignRef`]:
/// the design they name lets them through, not a workspace they claim.
const DESIGN_ADDRESSED: &[&str] = &[
    m::DESIGN_REMOVE,
    m::DESIGN_ADOPT,
    m::DESIGN_OPEN,
    m::DESIGN_VIEWPORT,
    m::DESIGN_COMMENTS,
    m::DESIGN_COMMENT_PUT,
    m::DESIGN_COMMENT_RESOLVE,
    m::DESIGN_PAGE,
    m::DESIGN_WRITE_PAGE,
    m::DESIGN_KIT,
    m::DESIGN_HISTORY,
    m::DESIGN_SNAPSHOT_RESTORE,
    m::DESIGN_SYSTEM_UPDATE,
];

/// The design calls that gate what their own parsed params name (X65):
/// `design.check`, a design system's workspace or a design, and
/// `design.file` and `design.standalone`, a workspace's file or a session
/// design's.
const DESIGN_SELF_GATED: &[&str] = &[m::DESIGN_CHECK, m::DESIGN_FILE, m::DESIGN_STANDALONE];

/// The name the `moonlet` CLI gives in its hello; agents reach the daemon
/// through it.
pub const CLI_CLIENT: &str = "moonlet-cli";

/// Refuses what only the Mac's own app may do, such as managing `what`:
/// never a paired device over the tailnet, nor an agent's `moonlet` CLI, nor
/// any local connection that did not prove it is the app (X75).
pub(crate) fn app_only(conn: &Conn, what: &str) -> Result<(), RpcError> {
    if conn.phone.is_some() {
        return Err(RpcError::new("forbidden", format!("manage {what} from the Mac")));
    }
    if !conn.app {
        return Err(RpcError::new("forbidden", format!("only the moonlet app manages {what}")));
    }
    Ok(())
}

/// What a cloud machine may call on its central host (X63).
const CLOUD_METHODS: &[&str] = &[
    m::WORKER_REGISTER,
    // Calls back the member whose command it runs (X89).
    m::PEER_CALL,
    m::WORKER_STEP,
    m::SYNC_OPEN,
    m::SYNC_FETCH,
    m::SYNC_OFFER,
    m::SYNC_CLOSE,
    m::EXEC_DONE,
    m::SESSION_FILES_FETCH,
];

/// What a member's worker link may call on its central host: what a
/// member's daemon sends over its link, and nothing else, whatever client
/// it says it is. A method added later is refused to links until it is
/// added here (docs/specs/X41-worker-link-and-project-identity.md).
const WORKER_LINK_METHODS: &[&str] = &[
    // The link (X41, X68): liveness, registration, the account.
    m::DAEMON_INFO,
    m::WORKER_REGISTER,
    m::ACCOUNT_SYNC,
    // Going to sleep, and awake again (X73).
    m::WORKER_SLEEP,
    // Keeping projects in sync (X60), and routing copies (X89).
    m::SESSION_LIST,
    m::PROJECT_LIST,
    m::SYNC_OPEN,
    m::SYNC_FETCH,
    m::SYNC_OFFER,
    m::SYNC_CLOSE,
    m::SYNC_CLOSING,
    m::SYNC_UPDATE,
    // The member's sessions in the account (X72), and their files (X74).
    m::SESSION_OPEN,
    m::SESSION_OFFER,
    m::SESSION_CHAT,
    m::SESSION_CHAT_PACK,
    m::SESSION_TRANSCRIPT,
    m::SESSION_CHECKPOINT,
    m::SESSION_EVENT,
    m::SESSION_TAKE,
    m::SESSION_GIVE_BACK,
    m::SESSION_TRANSCRIPT_FETCH,
    m::SESSION_CHAT_FETCH,
    m::SESSION_YIELD,
    m::SESSION_PIN,
    m::SESSION_FILES,
    m::SESSION_FILES_FETCH,
    m::FILES_CHECKOUT,
    // Design copies (X71).
    m::DESIGN_OFFER,
    m::DESIGN_FETCH,
    // Synced folders: the team's wiki (X142 6c).
    m::FOLDER_OFFER,
    m::FOLDER_PUT,
    m::FOLDER_FETCH,
    m::FOLDER_DAYS,
    m::FOLDER_DAY,
    // Where the user is, URLs and sign-ins between members (X75).
    m::PRESENCE_ACTIVE,
    m::BROWSER_ROUTE,
    m::TUNNEL_OPEN,
    m::SIGNINS_HERE,
    // Heavy commands between members (X89).
    m::PEER_CALL,
    m::WORKER_STATUS,
    m::WORKER_PEERS,
    m::CLOUD_OVERFLOW,
    m::EXEC_PREPARE,
    m::EXEC_START,
    m::EXEC_CANCEL,
    m::EXEC_DONE,
];

/// What a member's worker link hears when it asks for anything else.
pub(crate) const WORKER_LINK_ONLY: &str = "a member's link only does a member's work here";

/// What a local connection that did not prove it is the app (X75) may
/// call: the `moonlet` CLI an agent or the user runs, its hooks, `moonletd`'s
/// own commands, and any other process of the user's, whatever client name
/// it gives. What the CLI's commands send, and this host's lists that
/// scripts read with `moonlet rpc`; nothing else. A method added later is
/// refused to them until it is added here
/// (docs/specs/A6-cli-and-socket-api.md, "Local callers").
const LOCAL_METHODS: &[&str] = &[
    // `moonletd status`, `stop`, `restart`, `upgrade` and `proxy`.
    m::DAEMON_INFO,
    m::DAEMON_SHUTDOWN,
    // The daemon a login starts, taking over from one started at system
    // start (X113).
    m::DAEMON_HAND_OVER,
    // `moonlet notify` and the agents' hooks; `moonlet open-url` (X75).
    m::AGENT_REPORT,
    m::BROWSER_OPEN,
    // `moonlet ls`, `project ls`, `session …`, `agent start`, `pane run`.
    m::PROJECT_LIST,
    m::SESSION_LIST,
    m::SESSION_CREATE,
    m::CHAT_SEND,
    m::CHAT_STATE,
    m::TERMINAL_LIST,
    m::TERMINAL_CREATE,
    m::TERMINAL_WRITE,
    // `moonlet term ls` and `term read`, which the user approves (X31).
    m::TERMINAL_READ_LIST,
    m::TERMINAL_READ,
    // `moonlet ps` and `kill` (X83).
    m::SESSION_PROCESSES,
    m::SESSION_KILL_PROCESSES,
    // `moonlet session archive` (X22): another session of this host, its
    // branch kept, never work only in its folder.
    m::SESSION_ARCHIVE,
    // `moonlet session restore` (X22): an archived session of this host.
    m::SESSION_UNARCHIVE,
    // `moonlet exec` and the hook that routes heavy commands (X62).
    m::EXEC_RUN,
    m::EXEC_ROUTE,
    m::EXEC_CANCEL,
    // The hook that links the PRs an agent created to its session (X140).
    m::SESSION_PR_CREATED,
    // `moonlet worker cloud …` (X63).
    m::CLOUD_MACHINES,
    m::CLOUD_UP,
    m::CLOUD_DOWN,
    // `moonlet design …` (X64, X65).
    m::DESIGN_SYSTEMS,
    m::DESIGN_SYSTEM_CREATE,
    m::DESIGN_SYSTEM_SYNC,
    m::DESIGN_SYSTEM_SYNCED,
    m::DESIGN_SYSTEM_PROGRESS,
    m::DESIGN_SYSTEM_REMOVE,
    m::DESIGN_LIST,
    m::DESIGN_CREATE,
    m::DESIGN_OPEN,
    m::DESIGN_CHECK,
    m::DESIGN_SNAP,
    m::DESIGN_REMOVE,
    // `moonlet artifact …` (X114): attach for the agent's own session only.
    m::ARTIFACT_LIST,
    m::ARTIFACT_SEARCH,
    m::ARTIFACT_READ,
    m::ARTIFACT_ATTACH,
    // `moonlet artifact save` (X129): for the agent's own session only.
    m::ARTIFACT_SAVE,
    // This host's lists, read by scripts through `moonlet rpc`.
    m::WORKSPACE_LIST,
    m::REPO_LIST,
    m::PROJECT_IDENTITY,
    m::WORKER_LIST,
    m::SYNC_LIST,
    // `moonlet task …` from a teammate's chat or a session's agent (X127).
    m::TEAM_TASKS,
    m::TEAM_TASK_REQUEST,
    // `moonlet team …` from a teammate's chat (X131).
    m::TEAM_ROSTER,
    m::TEAM_ASK,
    m::TEAM_ANSWER,
    m::CHANNEL_TEAMMATE_POST,
    m::CHANNEL_TEAMMATE_ANSWER,
    m::CHANNEL_TEAMMATE_READ,
    m::CHANNEL_TEAMMATE_CREATE,
    m::CHANNEL_TEAMMATE_UPLOAD_BEGIN,
    m::CHANNEL_TEAMMATE_UPLOAD_PART,
    m::CHANNEL_TEAMMATE_UPLOAD_FINISH,
    // `moonlet team allow|deny` from the chat of a teammate that approves
    // what its sessions ask (X137).
    m::TEAM_PERMISSION,
    // `moonlet team show|set` from a session's agent, or the chat of a
    // teammate that may change profiles (X141). Proven by the caller's
    // processes; what widens a teammate's reach waits for the app.
    m::TEAM_SHOW,
    m::TEAM_ROUTINES,
    m::TEAM_SET,
    m::TEAM_HIRE_ASK,
];

/// The local methods that name a session, a chat or a terminal: a
/// teammate's processes reach only those of its projects' sessions (X127).
/// `session.create` checks the project itself; the lists are filtered.
const TEAMMATE_SCOPED: &[&str] = &[
    m::CHAT_SEND,
    m::CHAT_STATE,
    m::TERMINAL_CREATE,
    m::TERMINAL_WRITE,
    m::TERMINAL_READ_LIST,
    m::TERMINAL_READ,
    m::SESSION_PROCESSES,
    m::SESSION_KILL_PROCESSES,
    m::SESSION_ARCHIVE,
    m::SESSION_UNARCHIVE,
    // Heavy commands and cloud machines, by the session or project they run for.
    m::EXEC_RUN,
    m::EXEC_ROUTE,
    m::SESSION_PR_CREATED,
    m::CLOUD_UP,
    m::CLOUD_DOWN,
    // Design mode, by workspace, session and the projects a system reads.
    m::DESIGN_SYSTEMS,
    m::DESIGN_SYSTEM_CREATE,
    m::DESIGN_SYSTEM_SYNC,
    m::DESIGN_SYSTEM_SYNCED,
    m::DESIGN_SYSTEM_PROGRESS,
    m::DESIGN_SYSTEM_REMOVE,
    m::DESIGN_LIST,
    m::DESIGN_CREATE,
    m::DESIGN_OPEN,
    m::DESIGN_CHECK,
    m::DESIGN_SNAP,
    m::DESIGN_REMOVE,
    // Artifacts, by workspace or by the artifact's home.
    m::ARTIFACT_LIST,
    m::ARTIFACT_SEARCH,
    m::ARTIFACT_READ,
];

/// What a teammate's processes may do with the shared design library
/// (X95): read it, as its workspace's own designs build on it. Not
/// `design.snap`, which saves its screenshot there.
const TEAMMATE_LIBRARY_READS: &[&str] = &[m::DESIGN_SYSTEMS, m::DESIGN_LIST, m::ARTIFACT_LIST, m::ARTIFACT_SEARCH, m::ARTIFACT_READ];

/// What a local connection that did not prove it is the app hears when it
/// asks for anything else.
pub(crate) const LOCAL_APP_ONLY: &str = "only the moonlet app does that";

/// What a paired phone may call (X40): what the phone app sends, its own
/// screens' calls and those of the desktop code it shares, and nothing
/// else. The same list holds on the host it paired with, on an SSH host
/// the Mac routes it to, and on the member a central host forwards its
/// request to. A method added later is refused to phones until it is
/// added here (docs/specs/X40-mobile-app.md, "What a phone may call").
pub(crate) const PHONE_METHODS: &[&str] = &[
    // The host, its lists, and where the user is (Hosts, the session list).
    m::DAEMON_INFO,
    m::MOBILE_HOSTS,
    m::ACCOUNT_GET,
    m::WORKSPACE_LIST,
    m::WORKSPACE_MERGE,
    m::PROFILE_LIST,
    m::PROJECT_LIST,
    m::PROJECT_CONFIG,
    m::SECTION_LIST,
    m::SESSION_LIST,
    m::SYNC_LIST,
    m::GIT_SETTINGS,
    m::CLAUDE_MODELS,
    // What New session starts with (X122).
    m::CLAUDE_DEFAULTS,
    m::PRESENCE_ACTIVE,
    // Sessions: new session, linking a task, archive, continue here, and
    // another member's sessions through the central host (X72); a session's
    // Fork and a section's view from Sessions (X118).
    m::SESSION_CREATE,
    m::SESSION_FORK,
    m::SECTION_UPDATE,
    m::SESSION_UPDATE,
    m::SESSION_ARCHIVE,
    m::SESSION_CONTINUE_HERE,
    m::SESSION_FORWARD,
    m::SESSION_ATTACH,
    m::SESSION_DETACH,
    // Chat, asks and the plan.
    m::CHAT_SUMMARIES,
    m::CHAT_STATE,
    m::CHAT_SEND,
    m::CHAT_SEND_NOW,
    m::CHAT_UNQUEUE,
    m::CHAT_INTERRUPT,
    m::CHAT_PERMISSION,
    m::CHAT_ASIDE,
    m::CHAT_STOP_AGENT,
    m::CHAT_SETTINGS,
    // Terminals, and the agents' requests to read one (X31).
    m::TERMINAL_LIST,
    m::TERMINAL_CREATE,
    m::TERMINAL_ATTACH,
    m::TERMINAL_DETACH,
    m::TERMINAL_READ_REQUESTS,
    m::TERMINAL_READ_ANSWER,
    // Changes and the PR.
    m::GIT_STATUS,
    m::GIT_BASE_STATUS,
    m::GIT_DIFF,
    m::GIT_LOG,
    m::GIT_STAGE,
    m::GIT_UNSTAGE,
    m::GIT_REVERT,
    m::GIT_APPLY_PATCH,
    m::GIT_COMMIT,
    m::GIT_BRANCHES,
    m::GIT_PULL_BASE,
    m::GIT_UNPUSHED,
    m::GIT_PUSH,
    m::GH_PRS,
    m::GH_PR_CONTEXT,
    m::GH_PR_STATUS,
    m::GH_PR_STACK,
    m::GH_PR_CREATE,
    m::GH_WHOAMI,
    // Jobs (X62).
    m::JOB_LIST,
    m::JOB_STAYED,
    m::JOB_OUTPUT,
    m::JOB_STOP,
    m::JOB_STOP_ALL,
    m::JOB_RUN_HERE,
    // X144: moving a waiting job, and a session's host for heavy commands.
    m::JOB_RUN_ON,
    m::SESSION_SET_HEAVY_HOST,
    // Setup approvals (X40's setup approvers, X60, X62).
    m::EXEC_SETUPS,
    m::SYNC_RUN_SETUP,
    m::SYNC_SKIP_SETUP,
    // Tasks, through the Mac's app (X76).
    m::TASKS_APP,
    m::TASKS_SNAPSHOT,
    m::TASKS_REQUEST,
    // Teammates (X134): the Team section, a teammate's page and its tabs,
    // hiring, and answering what a teammate asks to change on a board.
    m::TEAM_LIST,
    m::TEAM_HIRE,
    m::TEAM_UPDATE,
    m::TEAM_CHAT,
    m::TEAM_ASKS,
    m::TEAM_BOARD_ASKS,
    m::TEAM_BOARD_ANSWER,
    m::TEAM_MEMORY,
    m::TEAM_MEMORY_READ,
    m::TEAM_MEMORY_RESTORE,
    // X136: editing and searching a teammate's memory, letting it go and
    // taking a session over. A phone already tells a teammate's chat what
    // to do, so its notes are no wider a reach.
    m::TEAM_MEMORY_WRITE,
    m::TEAM_MEMORY_SEARCH,
    m::TEAM_LET_GO,
    m::TEAM_TAKE_OVER,
    // X138: cancelling what waits in a teammate's queue.
    m::TEAM_QUEUE_CANCEL,
    // X142: reading the team's wiki, which has no write method.
    m::TEAM_WIKI,
    m::TEAM_WIKI_READ,
    m::TEAM_WIKI_SEARCH,
    // Channels (X147), as the user on the Mac's app: never the
    // `channel.teammate_*` methods, which are a teammate's chat's.
    m::CHANNEL_LIST,
    m::CHANNEL_READ,
    m::CHANNEL_PINNED,
    m::CHANNEL_CREATE,
    m::CHANNEL_UPDATE,
    m::CHANNEL_POST,
    m::CHANNEL_ANSWER,
    m::CHANNEL_DECIDE,
    m::CHANNEL_MARK_READ,
    m::CHANNEL_ATTACHMENT,
    m::CHANNEL_UPLOAD_BEGIN,
    m::CHANNEL_UPLOAD_PART,
    m::CHANNEL_UPLOAD_FINISH,
    m::CHANNEL_STOP,
    m::CHANNEL_RESUME,
    m::CHANNEL_SUMMARY,
    m::CHANNEL_CLOSE,
    m::CHANNEL_REOPEN,
    m::CHANNEL_DIGEST,
];

/// What a phone's `team.hire` and `team.update` carry (X134): what the
/// phone's Hire sheet and a teammate's page set. Anything else, a field
/// added later included, is the Mac's app to set: the modes of the
/// teammate's chat and of its sessions, the folders it writes in, its
/// connectors, its projects once hired, and who it is.
const PHONE_TEAM_HIRE: &[&str] = &["workspace", "name", "role", "instructions", "color", "project_ids", "all_projects"];
const PHONE_TEAM_UPDATE: &[&str] = &["id", "paused", "routines", "routine", "delete_routine", "max_sessions", "spend_per_day", "raise_today", "board_changes", "reports_to"];
/// What a phone's `channel.update` carries (X147): not the channel's
/// projects, nor a field added later.
const PHONE_CHANNEL_UPDATE: &[&str] = &["id", "name", "goal", "teammates"];

/// A phone's `team.hire`, `team.update` or `channel.update` cut down to what
/// a phone sets; any other request as it is.
pub(crate) fn phone_params(method: &str, mut p: Value) -> Value {
    let kept = match method {
        m::TEAM_HIRE => PHONE_TEAM_HIRE,
        m::TEAM_UPDATE => PHONE_TEAM_UPDATE,
        m::CHANNEL_UPDATE => PHONE_CHANNEL_UPDATE,
        _ => return p,
    };
    if let Some(o) = p.as_object_mut() {
        o.retain(|key, _| kept.contains(&key.as_str()));
    }
    p
}

/// What a phone hears when it asks for anything else.
pub(crate) const PHONE_REFUSED: &str = "a phone does not do that";

/// What a paired Mac hears when it asks for a channel.
const NO_CHANNELS: &str = "channels are for this Mac's app and your phones";

/// Whether `conn` is a paired phone's, decided when it connected: over the
/// tailnet from its device's kind, routed here over SSH by the proxy's
/// vouching (A6), or a request a central host passed on from one (X72).
pub(crate) fn phone_caller(conn: &Conn) -> bool {
    conn.paired_phone || conn.routed_phone
}

/// Whether `conn` is a local connection that did not prove it is the app
/// (X75), nor a phone an SSH login vouched for: decided when it connected,
/// never from the name it gives.
pub(crate) fn unproven_local(conn: &Conn) -> bool {
    conn.phone.is_none() && !conn.app && !conn.routed_phone
}

/// Whether `conn` is a member's daemon: one says so only over the
/// tailnet; on the local socket, saying so proves nothing.
pub(crate) fn tailnet_worker(conn: &Conn) -> bool {
    conn.client == crate::link::WORKER_CLIENT && conn.phone.is_some()
}

/// Jobs hold commands' output: the app and paired devices read and stop
/// them, never an agent's CLI nor a worker (X62).
fn jobs_reader(conn: &Conn) -> Result<(), RpcError> {
    if conn.client == CLI_CLIENT || conn.client == crate::link::WORKER_CLIENT {
        return Err(RpcError::new("forbidden", "only the moonlet app manages jobs"));
    }
    Ok(())
}
/// A session's processes are listed and stopped by the app and the `moonlet`
/// CLI (`moonlet ps`, `moonlet kill`), never by a worker's link (X83).
fn processes_manager(conn: &Conn) -> Result<(), RpcError> {
    if conn.client == crate::link::WORKER_CLIENT {
        return Err(RpcError::new("forbidden", "only the moonlet app and the moonlet CLI manage a session's processes"));
    }
    Ok(())
}

/// The name the moonlet app gives in its hello.
pub const APP_CLIENT: &str = "moonlet-app";

/// The name the phone app gives in its hello (X40).
pub const MOBILE_CLIENT: &str = "moonlet-mobile";

fn params<T: DeserializeOwned>(v: Value) -> Result<T, RpcError> {
    serde_json::from_value(v).map_err(|e| RpcError::new("invalid_params", e.to_string()))
}

fn ok<T: Serialize>(v: T) -> HandlerResult {
    serde_json::to_value(v).map_err(|e| RpcError::new("internal", e.to_string()))
}

/// Design calls that work on a copy of another member's item (X71): they
/// read it, or make a new item of this member's own. Every other call that
/// names a design system or workspace design is refused on a copy.
const ON_COPIES: &[&str] = &[
    m::DESIGN_SYSTEMS,
    m::DESIGN_SYSTEM_CREATE,
    m::DESIGN_LIST,
    m::DESIGN_CARDS,
    m::DESIGN_FILE,
    m::DESIGN_STANDALONE,
    m::DESIGN_COMMENTS,
    m::DESIGN_HISTORY,
    m::DESIGN_PAGE,
    m::DESIGN_KIT,
    m::DESIGN_DETECT,
    m::DESIGN_OPEN,
    m::DESIGN_CREATE,
    m::DESIGN_COPY,
    m::DESIGN_MOVE,
    // A card's screenshot for the app, in the folder's `.cache/`, which
    // copies leave out.
    m::DESIGN_SNAP,
    m::DESIGN_RENDER_READY,
    m::DESIGN_RENDER_DONE,
];

/// The design system or workspace design a design call changes, when the
/// call is one a copy refuses (X71): none for a call that only reads, or
/// one that names a session design (its own gate, [`changed_session`]). A
/// call that changes a design it does not place is refused (SAN-17).
fn changed_item(method: &str, p: &Value) -> Result<Option<moonlet_core::design::replica::Item>, RpcError> {
    use moonlet_core::design::replica::Item;
    if ON_COPIES.contains(&method) {
        return Ok(None);
    }
    let text = |v: &Value, f: &str| {
        v.get(f)
            .and_then(Value::as_str)
            .map(String::from)
            .ok_or_else(|| RpcError::new("invalid_params", format!("{method}: which design it changes is not named")))
    };
    // A session's design is left to the session gate only when that gate
    // names its session: one predicate for both, so no call passes neither.
    let sessions = changed_session(method, p).is_some();
    let session = |v: &Value| sessions && v.get("workspace").is_none_or(Value::is_null);
    // A design's check names it in `design`, and reads it unless it fixes
    // its ids; a design system's check rewrites its generated files.
    if method == m::DESIGN_CHECK {
        if let Some(design) = p.get("design").filter(|d| !d.is_null()) {
            let fix = p.get("fix").and_then(Value::as_bool).unwrap_or(false);
            if !fix || session(design) {
                return Ok(None);
            }
            return Ok(Some(Item::design(&text(design, "workspace")?, &text(design, "slug")?)));
        }
        return Ok(Some(Item::system("", &text(p, "slug")?)));
    }
    if session(p) {
        return Ok(None);
    }
    let (workspace, slug) = (text(p, "workspace")?, text(p, "slug")?);
    // `design.system.update` updates a session design's copy of its system.
    let system = (method.starts_with("design.system.") && method != m::DESIGN_SYSTEM_UPDATE) || method == m::DESIGN_SETTLE;
    Ok(Some(if system { Item::system(&workspace, &slug) } else { Item::design(&workspace, &slug) }))
}

/// The session whose design a design call names, when the call is one a
/// copy refuses (X128): `session` beside `slug`, as the call's handler
/// reads it, or in `design` for a design's check that fixes its ids, the
/// one call that names its design there.
fn changed_session(method: &str, p: &Value) -> Option<String> {
    if ON_COPIES.contains(&method) {
        return None;
    }
    let session = |v: &Value| v.get("session").and_then(Value::as_str).map(String::from);
    if method == m::DESIGN_CHECK {
        let design = p.get("design").filter(|d| !d.is_null())?;
        let fix = p.get("fix").and_then(Value::as_bool).unwrap_or(false);
        return fix.then(|| session(design)).flatten();
    }
    // Every other call names its design at the top, as its handler reads it.
    p.get("slug").and_then(|_| session(p))
}

/// Adds who owns an item to its listing (X71): `owner` is null for this
/// member's own, else `{worker, name}`, and `owner_agent` says whether
/// the owner's agent works on it.
fn add_owner(v: &mut Value, owner: Option<(String, String, bool)>) {
    match owner {
        Some((worker, name, agent)) => {
            v["owner"] = serde_json::json!({ "worker": worker, "name": name });
            v["owner_agent"] = Value::Bool(agent);
        }
        None => {
            v["owner"] = Value::Null;
            v["owner_agent"] = Value::Bool(false);
        }
    }
}

/// The chat of a design system's sync agent, while it still is that
/// system's: the chat its record names, still a sessionless chat in its
/// folder (X64). Never found through its title, which comes from the name the
/// agent may change in `config.toml`.
fn system_agent(
    store: &moonlet_core::design::store::Store,
    terminals: &[moonlet_proto::types::TerminalInfo],
    workspace: &str,
    slug: &str,
) -> Option<u32> {
    let record = store.record(workspace, slug).ok()?;
    let dir = store.system_dir(workspace, slug).ok()?;
    folder_agent(terminals, record.agent, &dir)
}

/// The recorded chat of a design system's or a design's agent, while it is
/// still a sessionless chat in that folder (X64, X65).
fn folder_agent(terminals: &[moonlet_proto::types::TerminalInfo], recorded: Option<u32>, dir: &Path) -> Option<u32> {
    let id = recorded?;
    let dir = dir.canonicalize().unwrap_or_else(|_| dir.to_path_buf());
    terminals
        .iter()
        .any(|t| t.id == id && t.chat && t.session_id.is_none() && Path::new(&t.cwd) == dir)
        .then_some(id)
}

/// A session's structured agent: the chat its session design's
/// edits and snapshots wait for (X65).
fn session_agent(terminals: &[moonlet_proto::types::TerminalInfo], session: &str) -> Option<u32> {
    terminals
        .iter()
        .find(|t| t.chat && t.kind == moonlet_proto::types::TerminalKind::Agent && t.session_id.as_deref() == Some(session))
        .map(|t| t.id)
}

/// How often the teammates' spending is read and their routines looked at
/// (X132), in ms; tests shorten it with `MOONLET_TEST_TEAM_WATCH_MS`.
fn team_watch_unit() -> u64 {
    std::env::var("MOONLET_TEST_TEAM_WATCH_MS").ok().and_then(|v| v.parse().ok()).unwrap_or(15_000)
}

fn test_ms(name: &str, default_ms: u64) -> std::time::Duration {
    std::time::Duration::from_millis(std::env::var(name).ok().and_then(|v| v.parse().ok()).unwrap_or(default_ms))
}

/// Whether a test asked for `name`, which takes a check of this host's
/// away: in debug builds only, so nothing set in a release build's
/// environment does (X142 11).
fn test_skips(name: &str) -> bool {
    cfg!(debug_assertions) && std::env::var_os(name).is_some()
}

/// How often a wiki round runs with nothing to start one (X142 8); tests
/// set `MOONLET_TEST_WIKI_EVERY_MS`.
fn wiki_every() -> std::time::Duration {
    test_ms("MOONLET_TEST_WIKI_EVERY_MS", 30_000)
}

/// The name of the host whose log is `log`, of `names` by worker id.
fn host_of(names: &std::collections::BTreeMap<String, String>, log: &str) -> String {
    moonlet_core::account::log_owner(log).and_then(|id| names.get(id)).cloned().unwrap_or_else(|| "another host".into())
}

/// The copies set aside in `files` that the app's list has (X142 10a):
/// those of a page this host lists, as its project may be one only other
/// hosts know (10d).
fn copies_set_aside(files: &moonlet_core::synced_folder::Manifest, projects: &[String], names: &std::collections::BTreeMap<String, String>) -> Vec<moonlet_proto::types::WikiSetAside> {
    files
        .iter()
        .filter(|(_, v)| v.blob.is_some())
        .filter_map(|(path, v)| {
            let id = path.strip_prefix("conflicts/")?.strip_suffix(".md")?.to_string();
            let a = v.of.as_ref().filter(|a| moonlet_core::team_memory::is_wiki_page(&a.page, projects))?;
            Some(moonlet_proto::types::WikiSetAside { id, page: a.page.clone(), host: host_of(names, &a.lost.member), at: a.lost.ms, cleared: a.cleared })
        })
        .collect()
}

/// How long after a change its round starts. A fixed wait, not a wait for
/// quiet: what changes meanwhile joins the round, so a page changed all the
/// time holds none off.
fn wiki_quiet() -> std::time::Duration {
    test_ms("MOONLET_TEST_WIKI_QUIET_MS", 800)
}

/// The least time between the starts of two wiki rounds, however often a
/// page changes (X142 10c).
fn wiki_gap() -> std::time::Duration {
    test_ms("MOONLET_TEST_WIKI_GAP_MS", 2_000)
}

/// How often every page is read again, its size and times aside.
fn wiki_reread() -> std::time::Duration {
    test_ms("MOONLET_TEST_WIKI_REREAD_MS", 600_000)
}

/// The watchers' client id for the wiki folders.
const WIKI_WATCH_CLIENT: u64 = u64::MAX - 42;

/// How long a teammate's command waits for the user to allow a change to a
/// task (X132); tests shorten it with `MOONLET_TEST_BOARD_ASK_MS`.
fn board_ask_wait() -> std::time::Duration {
    std::time::Duration::from_millis(std::env::var("MOONLET_TEST_BOARD_ASK_MS").ok().and_then(|v| v.parse().ok()).unwrap_or(600_000))
}

/// The minute of the daemon's own PR checks (X116), in ms; tests shorten
/// it with `MOONLET_TEST_PR_WATCH_MS`.
fn pr_watch_unit() -> u64 {
    std::env::var("MOONLET_TEST_PR_WATCH_MS").ok().and_then(|v| v.parse().ok()).unwrap_or(60_000)
}

/// Runs synchronous filesystem work off the async workers, so a large
/// directory walk does not stall other connections.
async fn blocking<T: Send + 'static>(
    f: impl FnOnce() -> anyhow::Result<T> + Send + 'static,
) -> Result<T, RpcError> {
    tokio::task::spawn_blocking(f).await.map_err(internal)?.map_err(store_error)
}

/// A session's worktree design copied into its workspace for an archive
/// (X114): its slug in the session, and in the workspace.
struct DesignCopy {
    workspace: String,
    from: String,
    to: String,
}

/// Artifacts as they are listed (X114): newest change first, by id on a tie.
fn newest_first(list: &mut [moonlet_proto::types::ArtifactInfo]) {
    list.sort_by(|a, b| b.updated_at.cmp(&a.updated_at).then_with(|| a.id.cmp(&b.id)));
}

/// Refuses the library as where an artifact is copied or moved (X114): a
/// design goes there by being shared (X95), a plan never.
fn refuse_library(workspace: &str) -> Result<(), RpcError> {
    if workspace == LIBRARY {
        return Err(RpcError::new("invalid_params", "share a design to put it in the library"));
    }
    Ok(())
}

/// The artifact id of design `slug` of workspace `workspace`, the library's
/// when that is the library (X95).
fn workspace_design_id(workspace: &str, slug: &str) -> String {
    use moonlet_core::artifact::{DesignHome, design_id};
    let home = if workspace == LIBRARY { DesignHome::Library } else { DesignHome::Workspace(workspace.to_string()) };
    design_id(&home, slug)
}

/// The version a referrer is noted to have seen once its artifact is gone
/// (X114), so it is told so once.
const GONE: &str = "gone";

/// The design an artifact id names (X114), as the design RPCs take it. A
/// design merged into its project is read from the project, never here.
fn design_ref_of(id: &str) -> Result<m::DesignRef, RpcError> {
    use moonlet_core::artifact::DesignHome;
    match moonlet_core::artifact::parse_design_id(id) {
        Some((DesignHome::Workspace(workspace), slug)) => Ok(m::DesignRef::Workspace { workspace, slug }),
        Some((DesignHome::Library, slug)) => Ok(m::DesignRef::Workspace { workspace: moonlet_core::design::library::LIBRARY.to_string(), slug }),
        Some((DesignHome::Session(session), slug)) => Ok(m::DesignRef::Session { session, slug }),
        Some((DesignHome::Project(_), _)) => Err(RpcError::new("invalid_params", "a design merged into its project is read from the project")),
        None => Err(RpcError::new("invalid_params", format!("no artifact {id}"))),
    }
}

/// What the design store's error means to the caller: a design system the
/// workspace does not have, a viewport that is none, a comment that names
/// no element or pin, a page name that names no page, or a snapshot the
/// design does not have, is a bad parameter
/// (X65); a page saved over a version no longer on disk is `stale`;
/// anything else failed.
fn store_error(e: anyhow::Error) -> RpcError {
    use moonlet_core::design::{comments, designs, history, pages, project, session};
    if e.is::<designs::NoSystem>()
        || e.is::<designs::BadViewport>()
        || e.is::<comments::BadComment>()
        || e.is::<pages::BadPage>()
        || e.is::<history::NoSnapshot>()
        || e.is::<project::NoProjectDesign>()
        || e.is::<session::DesignTaken>()
    {
        return RpcError::new("invalid_params", e.to_string());
    }
    if e.is::<pages::Stale>() || e.is::<moonlet_core::team_memory::Stale>() || e.is::<moonlet_core::team::StaleHome>() {
        return RpcError::new("stale", e.to_string());
    }
    // Said plainly, with no path: the canvas's did-not-load bar shows it,
    // and the design's agent is sent it (X65). Its cause goes to the log.
    if e.is::<pages::Unreadable>() {
        tracing::warn!("cannot read a design's page: {e:#}");
        return RpcError::new("unreadable", e.to_string());
    }
    internal(e)
}

/// moonlet's hook and skill paths with Claude's in profile folder `dir` (X33).
fn profile_hooks(dir: &str) -> HookPaths {
    HookPaths::default_paths().with_claude_dir(Path::new(dir))
}

/// Where the user was last active (X75): this Mac's app, when it was last
/// passed on to the central host, and on the central host, the client the
/// user used last. Kept in memory only.
#[derive(Default)]
struct Presence {
    app_at: Option<u64>,
    sent_at: u64,
    last: Option<(moonlet_core::browser::Client, u64)>,
}

/// URLs for each paired phone, by device, that came while it was not
/// connected, and how many of its connections are open (X75).
#[derive(Default)]
struct PhoneShows {
    open: HashMap<String, usize>,
    waiting: HashMap<String, moonlet_core::browser::Waiting<m::BrowserShow>>,
}

fn wall_ms() -> u64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_millis() as u64)
}

pub fn internal(e: impl std::fmt::Display) -> RpcError {
    RpcError::new("failed", format!("{e:#}"))
}

/// The chats a session taken in from a copy goes on with here (X73): each
/// chat's id here by the id its member gave it, and the asks they were
/// waiting on there, by id, with that chat's member id.
#[derive(Default)]
struct TookChats {
    chats: HashMap<moonlet_proto::TerminalId, moonlet_proto::TerminalId>,
    asks: HashMap<String, (moonlet_proto::TerminalId, moonlet_proto::types::PermissionAsk)>,
}

/// The requests through the central host that take a session over when its
/// member is away, and are refused unsent while it is silent (X73): a
/// message and an answer to an ask.
fn takes_over(method: &str) -> bool {
    method == m::CHAT_SEND || method == m::CHAT_PERMISSION
}

/// The lock of `key` in `locks`, made when there is none. Locks nobody
/// holds or waits for are dropped as it goes, so the map stays small.
fn lock_of(locks: &Mutex<HashMap<String, Arc<tokio::sync::Mutex<()>>>>, key: &str) -> Arc<tokio::sync::Mutex<()>> {
    let mut locks = locks.lock().unwrap();
    locks.retain(|k, l| k == key || Arc::strong_count(l) > 1);
    locks.entry(key.to_string()).or_default().clone()
}

/// Stops the daemon at `stage` of a give, once, as a crash would there
/// (X73): for tests, when the file `MOONLET_TEST_STOP_IN_GIVE` names holds
/// `stage`.
fn stop_in_give(stage: &str) {
    let Some(stop) = std::env::var_os("MOONLET_TEST_STOP_IN_GIVE").map(std::path::PathBuf::from) else { return };
    if std::fs::read_to_string(&stop).is_ok_and(|s| s.trim() == stage) && std::fs::remove_file(&stop).is_ok() {
        std::process::exit(9);
    }
}

/// Puts session `s`'s worktree back on the session's own branch when a
/// give cut off half way (X73) left it on the copy's (`moonlet-copy/<id>`)
/// and no branch of the session's name is left. A copy's branch left
/// beside the session's own, checked out nowhere, is dropped when the
/// session's branch has all its commits; with commits of its own it is
/// kept, and the error says so: a give cannot move the branch onto it.
/// Run under the session's `giving` lock: git's rename is not atomic, and
/// two at once on one worktree leave both branches.
async fn own_branch_back(s: &moonlet_proto::types::Session) -> Result<(), String> {
    let path = Path::new(&s.path);
    let copy_branch = crate::session_copies::copy_branch(&s.id);
    if s.branch.is_empty() || s.branch == copy_branch {
        return Ok(());
    }
    let on_copy = moonlet_core::git::current_branch(path).await.is_ok_and(|b| b == copy_branch);
    if on_copy && !moonlet_core::sync::branch_exists(path, &s.branch).await {
        match moonlet_core::git::git(path, &["branch", "-m", &copy_branch, &s.branch]).await {
            Ok(_) => tracing::info!(session = %s.id, "put the worktree back on {} after a give cut off", s.branch),
            Err(e) => tracing::warn!(session = %s.id, "cannot put the worktree back on {}: {e:#}", s.branch),
        }
        return Ok(());
    }
    if on_copy
        || !moonlet_core::sync::branch_exists(path, &copy_branch).await
        || moonlet_core::sync::checked_out(path, &copy_branch).await.is_some()
    {
        return Ok(());
    }
    let tip = |b: String| async move {
        let out = moonlet_core::git::git(path, &["rev-parse", "--verify", &format!("refs/heads/{b}")]).await.ok()?;
        Some(String::from_utf8_lossy(&out).trim().to_string())
    };
    let (Some(left), Some(own)) = (tip(copy_branch.clone()).await, tip(s.branch.clone()).await) else {
        return Ok(());
    };
    if moonlet_core::sync::is_ancestor(path, &left, &own).await.unwrap_or(false) {
        match moonlet_core::git::git(path, &["branch", "-D", &copy_branch]).await {
            Ok(_) => tracing::info!(session = %s.id, "dropped {copy_branch}, left beside {}", s.branch),
            Err(e) => tracing::warn!(session = %s.id, "cannot drop {copy_branch}: {e:#}"),
        }
        Ok(())
    } else {
        Err(format!("{copy_branch} has commits {} does not: merge or delete it first", s.branch))
    }
}

impl Daemon {
    pub fn new(socket: PathBuf, mut base_env: BTreeMap<String, String>) -> Arc<Self> {
        // Agents call the CLI as "$MOONLET_BIN" (X22): it is not on PATH.
        if let Ok(bin) = moonlet_cli_path() {
            base_env.insert("MOONLET_BIN".into(), bin.display().to_string());
            // A browser any of them opens opens where the user is (X75).
            match moonlet_core::browser::install_here(&moonlet_core::paths::home(), &bin) {
                Ok(opener) => {
                    let path = base_env.get("PATH").cloned().or_else(|| std::env::var("PATH").ok());
                    base_env.extend(moonlet_core::browser::env(&opener, path.as_deref()));
                }
                Err(e) => tracing::warn!("cannot write moonlet-open: {e:#}"),
            }
        }
        // A daemon with its own data folder (tests, e2e, a custom setup)
        // passes it on, so `moonlet` in its terminals uses the same one and
        // never moves the user's ~/.jaunt (X27).
        let own_home = std::env::var_os("MOONLET_HOME").is_some() || std::env::var_os("JAUNT_HOME").is_some();
        if own_home {
            base_env.insert("MOONLET_HOME".into(), moonlet_core::paths::home().display().to_string());
        } else {
            // A new moonlet teaches agents its new commands (X31). A daemon
            // with its own data folder leaves the user's skills alone.
            match hooks::refresh_skills(&HookPaths::default_paths()) {
                Ok(updated) => {
                    for path in updated {
                        tracing::info!("updated the moonlet skill at {}", path.display());
                    }
                }
                Err(e) => tracing::warn!("cannot update the moonlet skill: {e:#}"),
            }
        }
        let (shutdown, _) = watch::channel(false);
        // Where agents without a workspace profile keep their conversations:
        // the terminals' environment decides, not the daemon's own (X72).
        let claude_dir = base_env
            .get(moonlet_core::profiles::CONFIG_DIR_VAR)
            .filter(|d| !d.is_empty())
            .map(PathBuf::from)
            .unwrap_or_else(|| PathBuf::from(base_env.get("HOME").cloned().unwrap_or_default()).join(".claude"));
        let terminals = TerminalManager::new(socket.clone(), base_env);
        let sessions = SessionManager::load(
            moonlet_core::paths::state_file(),
            moonlet_core::paths::home().join("worktrees"),
            terminals.clone(),
        );
        let chats = ChatManager::new(terminals.clone(), chats_dir(&moonlet_core::paths::home()));
        sessions.set_chats(chats.clone());
        // A teammate's chat is allowed this binary by its real path (X127).
        if let Ok(bin) = moonlet_cli_path() {
            sessions.set_cli(&bin);
        }
        // Every plan a session's chat proposes is a plan artifact (X114).
        let plans = Arc::new(moonlet_core::artifact::Plans::new(&moonlet_core::paths::home()));
        chats.keep_plans(plans.clone());
        let refs = Arc::new(moonlet_core::artifact::refs::Refs::new(&moonlet_core::paths::home()));
        sessions.set_refs(refs.clone());
        // A session's agent gets its design folder there (X101).
        sessions.set_design_store(moonlet_core::design::store::Store::new(&moonlet_core::paths::home()));
        // Profiles' skills too (X33), under the same rule as the default's.
        if !own_home {
            for p in sessions.list_profiles() {
                match hooks::refresh_skills(&profile_hooks(&p.path)) {
                    Ok(updated) => updated.iter().for_each(|path| tracing::info!("updated the moonlet skill at {}", path.display())),
                    Err(e) => tracing::warn!("cannot update the moonlet skill in {}: {e:#}", p.path),
                }
            }
        }
        let emitter = terminals.clone();
        let watchers = Watchers::new(Arc::new(move |m| emitter.emit(m)));
        // Tests shorten how long a read waits for the user (X31).
        let read_timeout = std::env::var("MOONLET_TERMINAL_READ_TIMEOUT_MS")
            .ok()
            .and_then(|v| v.parse().ok())
            .map_or(terminal_read::DEFAULT_TIMEOUT, std::time::Duration::from_millis);
        let reads = TerminalReads::new(terminals.clone(), read_timeout);
        // Tests shorten how long a phone's task request waits for the app (X76).
        let tasks_timeout = std::env::var("MOONLET_TASKS_REQUEST_TIMEOUT_MS")
            .ok()
            .and_then(|v| v.parse().ok())
            .map_or(tasks::REQUEST_TIMEOUT, std::time::Duration::from_millis);
        let emitter = terminals.clone();
        let mobile = Arc::new(crate::mobile::Mobile::load(crate::mobile::Mobile::default_file(), move |m| emitter.emit(m)));
        let clones = crate::clones::Clones::new(sessions.clone(), terminals.clone());
        let emitter = terminals.clone();
        let link = crate::link::WorkerLink::new(
            crate::link::LinkStore::load(moonlet_core::paths::home().join("link.json"), &crate::link::computer_name()),
            sessions.clone(),
            move |m| emitter.emit(m),
        );
        let emitter = terminals.clone();
        let workers = Arc::new(crate::workers::Workers::new(moonlet_core::paths::home().join("workers.json"), move |m| emitter.emit(m)));
        // A member that ran another's command went away: that member runs
        // it again (X89).
        let relay = crate::relay::Relay::new();
        {
            let (r, w) = (Arc::downgrade(&relay), Arc::downgrade(&workers));
            workers.on_gone(move |id| {
                if let (Some(r), Some(w)) = (r.upgrade(), w.upgrade()) {
                    r.runner_gone(&w, id);
                    r.router_gone(&w, id);
                }
            });
        }
        {
            // A member's clock is said only while it is linked (X68).
            let l = Arc::downgrade(&link);
            workers.on_gone(move |id| {
                if let Some(l) = l.upgrade() {
                    l.member_gone(id);
                }
            });
        }
        {
            // The central host's team knows which members are away as its
            // workers say (X127); a member's, as its central host pushes.
            let (l, w, s) = (Arc::downgrade(&link), Arc::downgrade(&workers), sessions.clone());
            let tell = move || {
                if let (Some(l), Some(w)) = (l.upgrade(), w.upgrade())
                    && l.info().central.is_none()
                {
                    s.set_members_away(w.away_members());
                }
            };
            // Members not linked since this host started are away since then.
            tell();
            workers.on_changed(tell);
        }
        let emitter = terminals.clone();
        let sync = crate::sync::LiveCopies::new(
            moonlet_core::paths::home(),
            sessions.clone(),
            link.clone(),
            workers.clone(),
            terminals.base_env().clone(),
            move |m| emitter.emit(m),
        );
        link.set_sync(Arc::downgrade(&sync));
        let heavy = crate::heavy::Heavy::new(&moonlet_core::paths::home(), sessions.clone());
        let emitter = terminals.clone();
        let jobs = Arc::new(crate::jobs::Jobs::load(
            moonlet_core::paths::home().join("jobs"),
            move |m| emitter.emit(m),
        ));
        let keep_awake = moonlet_core::power_settings::load(&moonlet_core::power_settings::path()).keep_awake;
        let awake = Arc::new(crate::power::KeepAwake::from_env(keep_awake));
        let runs = crate::exec::Runs::new(terminals.base_env().clone(), jobs.clone(), awake.clone());
        let cloud = Arc::new(crate::cloud::CloudSettings::load(&moonlet_core::paths::home()));
        let emitter = terminals.clone();
        let machines = crate::machines::Machines::new(
            &moonlet_core::paths::home(),
            cloud.clone(),
            mobile.clone(),
            link.clone(),
            workers.clone(),
            sessions.clone(),
            move |m| emitter.emit(m),
        );
        runs.set_machines(Arc::downgrade(&machines));
        relay.set_machines(Arc::downgrade(&machines));
        link.set_runs(Arc::downgrade(&runs));
        // Announces changes under `~/.moonlet/design` as `design.changed` (X64).
        let design_watch = {
            let store = moonlet_core::design::store::Store::new(&moonlet_core::paths::home());
            let terms = terminals.clone();
            store
                .root()
                .and_then(|root| {
                    moonlet_core::design::watch::start(root, move |changes| {
                        for change in changes {
                            terms.emit(Message::event(m::EV_DESIGN_CHANGED, change));
                        }
                    })
                })
                .inspect_err(|e| tracing::warn!("cannot watch the design folder: {e:#}"))
                .ok()
        };
        let copies = crate::copies::DesignCopies::new(&moonlet_core::paths::home(), sessions.clone(), link.clone());
        let session_copies = crate::session_copies::SessionCopies::new(
            &moonlet_core::paths::home(),
            sessions.clone(),
            link.clone(),
            chats.clone(),
            claude_dir,
            terminals.clone(),
        );
        let daemon = Arc::new(Self {
            copies,
            team_folders: Default::default(),
            member_folders: Default::default(),
            wiki_kick: Default::default(),
            wiki_days: Default::default(),
            wiki_stopped: Default::default(),
            folder_rate: Default::default(),
            session_copies,
            letting_go: Default::default(),
            bringing_back: Default::default(),
            bring_tries: Mutex::new(HashMap::new()),
            took_with: Mutex::new(HashMap::new()),
            took_chats: Mutex::new(HashMap::new()),
            continuing: Default::default(),
            checkouts: crate::copied_files::Checkouts::new(&moonlet_core::paths::home()),
            presence: Mutex::new(Presence::default()),
            waiting_shows: Default::default(),
            local_apps: Default::default(),
            phone_shows: Default::default(),
            app_token: moonlet_core::app_token::load_or_create(&moonlet_core::app_token::file()).unwrap_or_else(|e| {
                // No app can prove itself then: app-only methods are refused.
                tracing::error!("cannot keep the app credential: {e}");
                String::new()
            }),
            test_app_exe: std::env::var_os(moonlet_core::app_token::TEST_APP_EXE)
                .filter(|v| !v.is_empty())
                .map(std::path::PathBuf::from),
            test_sshd_exe: std::env::var_os(moonlet_core::app_token::TEST_SSHD_EXE)
                .filter(|v| !v.is_empty())
                .map(std::path::PathBuf::from),
            callbacks: crate::signin::Callbacks::default(),
            taken: crate::signin::Taken::default(),
            forwards: crate::signin::Forwards::default(),
            approvals: crate::signin::Approvals::new(&moonlet_core::paths::home()),
            for_next_mac: Mutex::new(Vec::new()),
            signing_in: Default::default(),
            signins_here: Default::default(),
            signins_relayed: Default::default(),
            asleep: Default::default(),
            moves: crate::moves::Moves::open(&moonlet_core::paths::home()),
            handing_over: Default::default(),
            takes: crate::takes::Takes::open(&moonlet_core::paths::home()),
            bringing: Default::default(),
            settling_takes: Default::default(),
            giving: Default::default(),
            backs_refused: Default::default(),
            yields: Default::default(),
            yielding: Default::default(),
            heavy,
            cloud,
            machines,
            runs,
            awake,
            relay,
            jobs,
            auto_archiving: Default::default(),
            autofix: moonlet_core::autofix::Store::load(moonlet_core::paths::home().join("autofix.json")),
            auto_fixing: Default::default(),
            gh_viewer: Default::default(),
            clones,
            terminals,
            chats,
            sessions,
            design: moonlet_core::design::store::Store::new(&moonlet_core::paths::home()),
            plans,
            refs,
            design_locks: Mutex::new(HashMap::new()),
            ref_locks: Mutex::new(HashMap::new()),
            _design_watch: design_watch,
            hand_edits: Mutex::new(HashMap::new()),
            mine_since: Mutex::new(HashMap::new()),
            session_watches: Mutex::new(HashMap::new()),
            edits_quiet: std::env::var("MOONLET_DESIGN_QUIET_MS")
                .ok()
                .and_then(|v| v.parse().ok())
                .map_or(EDITS_QUIET, std::time::Duration::from_millis),
            turns_held: std::env::var_os("MOONLET_DESIGN_TURNS_HELD").map(PathBuf::from),
            renders: Default::default(),
            reads,
            watchers,
            started_at: now_ms(),
            shutdown,
            handed_off: AtomicBool::new(false),
            upgrading: AtomicBool::new(false),
            accounts: Mutex::new(HashMap::new()),
            claude_updating: AtomicBool::new(false),
            mobile,
            link,
            workers,
            sync,
            task_snapshots: Arc::new(TaskSnapshots::load(tasks::dir())),
            task_relay: TaskRelay::new(tasks_timeout),
            apps: Mutex::new(BTreeMap::new()),
        });
        let own = Arc::downgrade(&daemon);
        daemon.workers.set_own(move |id| own.upgrade().is_some_and(|d| d.claims_this_host(id)));
        daemon
    }

    /// Lets go of the worker ids saved as a Mac's that are this host's own,
    /// once its account's log is read (a build that took any id first come
    /// may have saved one), and those of Macs paired no more. Only counts
    /// are logged.
    pub(crate) fn let_go_own_worker_ids(&self) {
        let gone = self.workers.let_go(|id, _| self.claims_this_host(id));
        if gone > 0 {
            tracing::info!("let go of {gone} saved worker ids that are this host's own");
        }
        // A Mac paired no more holds no id: paired again, it links anew.
        // A devices file that could not be read says nothing of that.
        if !self.mobile.devices_read() {
            return;
        }
        let gone = self.workers.let_go(|_, owner| !self.mobile.holds_ids_of(owner));
        if gone > 0 {
            tracing::info!("let go of {gone} saved worker ids whose Mac is no longer paired");
        }
    }

    /// Refuses to message the agent of a design system or design another
    /// member owns now (X71): until this member's round stops it, its
    /// turns would change a copy.
    fn not_a_copys_agent(&self, id: u32) -> Result<(), RpcError> {
        use moonlet_core::design::replica::Item;
        let Some(t) = self.terminals.list().into_iter().find(|t| t.id == id) else { return Ok(()) };
        let Some(d) = t.design else { return Ok(()) };
        let item = match d.kind {
            moonlet_proto::types::DesignAgentKind::Design => Item::design(&d.workspace, &d.slug),
            _ => Item::system(&d.workspace, &d.slug),
        };
        match self.copies.owner_of(&item) {
            Ok(Some((_, owner, _))) => Err(RpcError::new("not_owner", format!("{} is a copy from {owner}: its agent runs there", d.slug))),
            Ok(None) => Ok(()),
            Err(e) => Err(RpcError::new("not_owner", format!("{e:#}"))),
        }
    }

    /// Profiles with their last known account and hook state (X33).
    fn profile_infos(&self) -> Vec<moonlet_proto::types::ProfileInfo> {
        let accounts = self.accounts.lock().unwrap().clone();
        self.sessions
            .list_profiles()
            .into_iter()
            .map(|p| {
                let hooks_installed = hooks::status(&profile_hooks(&p.path)).is_ok_and(|s| s.claude_installed);
                moonlet_proto::types::ProfileInfo { account: accounts.get(&Some(p.id.clone())).cloned(), hooks_installed, profile: p }
            })
            .collect()
    }

    /// Cloud settings with where the central host's machines reach it: its
    /// tailnet addresses and port, for the page's policy snippet (X63).
    fn reached(&self, mut info: m::CloudInfo) -> m::CloudInfo {
        info.listening = self.mobile.listening();
        info.port = self.mobile.status().port;
        info
    }

    /// Whether paired device `device` is a phone, not a Mac or a cloud machine.
    pub(crate) fn is_phone(&self, device: &str) -> bool {
        self.mobile.kind_of(device) == Some(m::DeviceKind::Phone)
    }

    /// Refuses all but who approves what runs on this Mac (X60, X62): its
    /// app, or a paired phone, where the user confirms with Face ID (X40).
    /// Never a paired Mac, a worker, nor an agent through the CLI.
    fn app_or_paired_phone(&self, conn: &Conn) -> Result<(), RpcError> {
        match conn.phone.as_deref() {
            Some(device) if self.is_phone(device) => Ok(()),
            _ => app_only(conn, "setup"),
        }
    }

    /// Refuses all but the Mac's app and a paired Mac over the tailnet
    /// (X61): never a phone, nor an agent's CLI.
    fn app_or_paired_mac(&self, conn: &Conn, what: &str) -> Result<(), RpcError> {
        // A paired Mac's daemon linked as a worker is not its app; with a
        // worker link's token, nor is anything that says it is.
        if conn.client == crate::link::WORKER_CLIENT || conn.worker_link {
            return Err(RpcError::new("forbidden", format!("only the moonlet app manages {what}")));
        }
        let Some(device) = conn.phone.as_deref() else {
            return app_only(conn, what);
        };
        let mac = self
            .mobile
            .status()
            .devices
            .iter()
            .any(|d| d.id == device && d.kind == m::DeviceKind::Desktop);
        if !mac {
            return app_only(conn, what);
        }
        Ok(())
    }

    /// After `teammate` moved to its home from `old` (X127), what
    /// the user is told when the old home is a member this central host
    /// does not reach now, or that said it is going to sleep: it hears of
    /// the move only when it next links, and may run the teammate until
    /// then.
    fn old_home_offline(&self, old: Option<&str>, teammate: &moonlet_proto::types::Teammate) -> Option<String> {
        let old = old.filter(|o| teammate.home.as_deref() != Some(*o) && *o != self.link.info().worker.id)?;
        if self.workers.conn(old).is_some() && self.workers.said_asleep_at(old).is_none() {
            return None;
        }
        let name = self.sessions.member_names().get(old).cloned().unwrap_or_else(|| old.to_string());
        Some(format!("{name} is offline: it may still run {} until it next links.", teammate.name))
    }

    /// Refuses all but those who may change the worker link: the Mac's app,
    /// or a paired Mac over the tailnet (X61), which may not set `central`,
    /// as that hands over a token. A phone and an agent's CLI may not.
    fn link_managers_only(&self, conn: &Conn, sets_central: bool) -> Result<(), RpcError> {
        self.app_or_paired_mac(conn, "the link")?;
        if sets_central && conn.phone.is_some() {
            return Err(RpcError::new(
                "forbidden",
                "a paired Mac cannot set the central host; pair with it instead",
            ));
        }
        Ok(())
    }

    /// Tests only: a central host from before X89, which knows none of the
    /// methods members route through.
    fn before_x89(method: &str) -> Result<(), RpcError> {
        if std::env::var_os("MOONLET_TEST_BEFORE_X89").is_some() {
            return Err(RpcError::new("unknown_method", format!("unknown method {method}")));
        }
        Ok(())
    }

    /// The member linked on `conn`, by worker id and name (X89): a paired
    /// Mac's daemon registered as a worker, never a cloud machine, a phone
    /// or an agent's CLI.
    fn member_on(&self, conn: &Conn) -> Result<(String, String), RpcError> {
        let refused = || RpcError::new("forbidden", "only a member routes commands here");
        if conn.client != crate::link::WORKER_CLIENT || conn.cloud.load(std::sync::atomic::Ordering::Relaxed) {
            return Err(refused());
        }
        let id = self.workers.worker_on(conn.id).ok_or_else(refused)?;
        let name = self
            .workers
            .list()
            .into_iter()
            .find(|w| w.worker.id == id)
            .map(|w| w.worker.name)
            .ok_or_else(refused)?;
        Ok((id, name))
    }

    /// This host's Git settings as they hold here (X55): its own
    /// `git.toml`, with the account's fields on top where it has them.
    /// On a member, with the archive fields its app asked of the central
    /// host and that wait for it.
    pub fn git_settings(&self) -> moonlet_proto::types::GitSettings {
        let mut s = self.sessions.git_settings_over(git_settings::load(&git_settings::path()));
        s.asked = self.sessions.git_asked().into_iter().collect();
        s
    }

    /// Every member's worker settings, this host's first (X89): off and 2
    /// slots until set.
    pub fn worker_settings(&self) -> Vec<m::WorkerSettingsEntry> {
        let me = self.link.info().worker;
        let kept = self.sessions.worker_settings();
        let mut names = self.sessions.member_names();
        names.insert(me.id.clone(), me.name.clone());
        let mut out: Vec<m::WorkerSettingsEntry> = names
            .into_iter()
            .map(|(worker, name)| {
                let s = kept.get(&worker).copied().unwrap_or_default();
                let (heavy, slots) = if worker == me.id {
                    (me.enabled, me.slots)
                } else {
                    (s.heavy.unwrap_or(false), s.slots.unwrap_or_else(m::default_slots))
                };
                m::WorkerSettingsEntry {
                    worker,
                    name,
                    heavy,
                    slots,
                }
            })
            .collect();
        out.sort_by_key(|e| (e.worker != me.id, e.name.clone(), e.worker.clone()));
        out
    }

    /// Tells the apps every member's worker settings (X89).
    pub fn worker_settings_changed(&self) {
        self.terminals.emit(Message::event(
            m::EV_WORKER_SETTINGS_CHANGED,
            self.worker_settings(),
        ));
    }

    /// Every change to profiles or their accounts sends the full list, as
    /// `profile.list` returns it.
    fn emit_profiles(&self) {
        self.terminals.emit(Message::event(m::EV_PROFILES_CHANGED, self.profile_infos()));
    }

    pub fn shutdown_signal(&self) -> watch::Receiver<bool> {
        self.shutdown.subscribe()
    }

    pub fn request_shutdown(&self) {
        // send_replace, not send: send drops the value while nothing
        // subscribes yet, so a stop asked for during startup was lost.
        self.shutdown.send_replace(true);
    }

    pub fn handed_off(&self) -> bool {
        self.handed_off.load(Ordering::SeqCst)
    }

    /// False if another upgrade is already running.
    pub fn begin_upgrade(&self) -> bool {
        !self.upgrading.swap(true, Ordering::SeqCst)
    }

    pub fn end_upgrade(&self) {
        self.upgrading.store(false, Ordering::SeqCst);
    }

    pub fn set_handed_off(&self) {
        self.handed_off.store(true, Ordering::SeqCst);
    }

    /// Whether `conn` is the moonlet app, which acts for the user: on this
    /// Mac, or on a Mac paired with it over the tailnet (X76). On this Mac
    /// it must have proved it is the app with its credential (X75).
    pub fn is_app(&self, conn: &Conn) -> bool {
        conn.client == APP_CLIENT
            && !conn.worker_link
            && match conn.phone.as_deref() {
                None => conn.app,
                Some(d) => self.mobile.kind_of(d) == Some(m::DeviceKind::Desktop),
            }
    }

    /// The permission mode a call starting a Design mode agent gives as
    /// `mode`: the app's default mode for new Claude sessions. None without
    /// it, when the agent starts in Accept edits. Only the app names one, so
    /// an agent's own `design` command never widens what the new agent may do.
    fn design_agent_mode(&self, conn: &Conn, p: &Value) -> Result<Option<String>, RpcError> {
        let Some(mode) = p.get("mode").filter(|m| !m.is_null()) else {
            return Ok(None);
        };
        if !self.is_app(conn) {
            return Err(RpcError::new("forbidden", "only the moonlet app picks a design agent's permission mode"));
        }
        let Some(mode) = mode.as_str() else {
            return Err(RpcError::new("invalid_params", "mode is a string"));
        };
        moonlet_core::chat::check_mode(Some(mode)).map_err(|e| RpcError::new("invalid_params", e.to_string()))?;
        Ok(Some(mode.to_string()))
    }

    pub fn on_connect(&self, conn: &Conn) {
        if self.is_app(conn) {
            // Under the lock, so phones hear opens and closes in their order.
            let mut apps = self.apps.lock().unwrap();
            apps.insert(conn.id, conn.tx.clone());
            // The phone's waiting moves go once moonlet is open (X76).
            if apps.len() == 1 {
                self.terminals.emit(Message::event(m::EV_TASKS_APP, &m::TasksApp { open: true }));
            }
        }
    }

    pub fn on_disconnect(&self, client: u64) {
        self.watchers.release_client(client);
        self.workers.disconnected(client);
        self.renders.disconnected(client);
        let mut apps = self.apps.lock().unwrap();
        if apps.remove(&client).is_some() {
            // Its requests end now, not at the timeout.
            self.task_relay.closed(client);
            if apps.is_empty() {
                self.terminals.emit(Message::event(m::EV_TASKS_APP, &m::TasksApp { open: false }));
            }
        }
    }

    /// Forgets the boards of workspaces gone by any way, an account's
    /// changes from another member included (X68, X76).
    /// One that cannot be removed is kept, and logged: it hides no other.
    fn prune_boards(&self) {
        let live: std::collections::HashSet<String> = self.sessions.list_workspaces().into_iter().map(|w| w.id).collect();
        for ws in self.task_snapshots.workspaces() {
            if !live.contains(&ws)
                && let Err(e) = self.forget_boards(&ws)
            {
                tracing::warn!("cannot remove the boards of workspace {ws}: {}", e.message);
            }
        }
    }

    /// Removes a deleted or merged workspace's boards, and tells the phones (X76).
    fn forget_boards(&self, workspace: &str) -> Result<(), RpcError> {
        if self.task_snapshots.remove(workspace).map_err(internal)? {
            self.terminals.emit(Message::event(m::EV_TASKS_CHANGED, serde_json::json!({ "workspace": workspace, "snapshot": null })));
        }
        Ok(())
    }

    pub fn info(&self) -> DaemonInfo {
        DaemonInfo {
            version: env!("CARGO_PKG_VERSION").into(),
            protocol: PROTOCOL_VERSION,
            pid: std::process::id(),
            host: hostname(),
            home: dirs_home(),
            data_dir: moonlet_core::paths::home().display().to_string(),
            started_at: self.started_at,
            terminals: self.terminals.len(),
            started_at_boot: crate::boot::started_at_boot(),
        }
    }

    /// `daemon.update` (X69) from `client` (unknown before `hello`) on paired
    /// `device`'s connection, or on the local socket without one. Only the
    /// Mac's own app and a paired Mac may ask: never a phone, an agent's CLI
    /// or a worker's link, whether it says so or authenticated as one
    /// (`worker_link`). The caller starts the handoff once its reply is on
    /// its way.
    pub async fn update_from(
        self: &Arc<Self>,
        client: Option<&str>,
        device: Option<&str>,
        worker_link: bool,
        p: Value,
    ) -> Result<(moonlet_proto::types::DaemonUpdated, crate::update::Handoff), RpcError> {
        self.manages_daemon(client, device, worker_link, "update moonlet")?;
        let r: m::DaemonUpdate = params(p)?;
        crate::update::update(self, &r.version).await
    }

    /// `daemon.restart` (X120), from the same callers as `daemon.update`.
    pub fn restart_from(
        self: &Arc<Self>,
        client: Option<&str>,
        device: Option<&str>,
        worker_link: bool,
    ) -> Result<(moonlet_proto::types::DaemonRestarted, crate::update::Handoff), RpcError> {
        self.manages_daemon(client, device, worker_link, "restart moonletd")?;
        crate::update::restart(self)
    }

    /// Whether the caller may update or restart this daemon (X69, X120): the
    /// app, or a paired Mac; never an agent's CLI, a worker's link, a phone
    /// or a cloud machine. `what` starts the refusal ("update moonlet").
    fn manages_daemon(&self, client: Option<&str>, device: Option<&str>, worker_link: bool, what: &str) -> Result<(), RpcError> {
        if worker_link || client.is_some_and(|c| c == CLI_CLIENT || c == crate::link::WORKER_CLIENT) {
            return Err(RpcError::new("forbidden", format!("{what} from the app")));
        }
        if device.is_some_and(|d| self.mobile.kind_of(d) != Some(moonlet_proto::methods::DeviceKind::Desktop)) {
            return Err(RpcError::new("forbidden", format!("{what} from a Mac")));
        }
        Ok(())
    }

    pub async fn handle(self: &Arc<Self>, conn: &Arc<Conn>, method: &str, p: Value) -> HandlerResult {
        let r = Box::pin(self.handle_call(conn, method, p)).await;
        log_call(conn, method, &r);
        r
    }

    /// What an artifact's copy is made from (X114): its name, its kind, its
    /// copy's folder name, what is copied and the version it is.
    async fn artifact_source(&self, id: &str) -> Result<ArtifactSource, RpcError> {
        if let Some((_, key)) = moonlet_core::artifact::parse_id(id) {
            let plan = self.plans.plan(id).map_err(internal)?.ok_or_else(|| RpcError::new("invalid_params", format!("no artifact {id}")))?;
            let n = plan.latest().map(|v| v.n).ok_or_else(|| RpcError::new("invalid_params", "the plan has no version"))?;
            let text = self.plans.text(id, n).map_err(internal)?;
            let name = self.plan_info(&plan).name;
            return Ok(ArtifactSource { name, kind: "plan", folder: format!("plan-{key}"), from: ArtifactFrom::Plan(text), version: format!("v{n}") });
        }
        let at = self.locate(&design_ref_of(id)?).await?;
        let store = self.design.clone();
        let (info, at) = blocking(move || store.design(&at).map(|info| (info, at))).await?;
        Ok(ArtifactSource {
            name: info.name.clone(),
            kind: "design",
            folder: format!("design-{}", info.slug),
            from: ArtifactFrom::Design(Box::new(at), PathBuf::from(&info.path)),
            // A design's version is that of the copy made of it.
            version: String::new(),
        })
    }

    /// Whether artifact `id` is gone from its home (X114): a plan with no
    /// record, a design with no folder; not one that cannot be read now.
    async fn artifact_gone(&self, id: &str) -> bool {
        if moonlet_core::artifact::parse_id(id).is_some() {
            return matches!(self.plans.plan(id), Ok(None));
        }
        let Ok(r) = design_ref_of(id) else { return false };
        // The design store's word for a design it does not have.
        self.locate(&r).await.is_err_and(|e| e.message.contains("no design \""))
    }

    /// Copies artifact `id` into workspace `workspace` as its own (X114).
    async fn copy_artifact_to(&self, id: &str, workspace: &str) -> Result<String, RpcError> {
        refuse_library(workspace)?;
        self.workspace_exists(workspace)?;
        if moonlet_core::artifact::parse_id(id).is_some() {
            let plan = self.plans.plan(id).map_err(internal)?.ok_or_else(|| RpcError::new("invalid_params", format!("no artifact {id}")))?;
            let name = self.plan_info(&plan).name;
            let copy = self.plans.copy_to_workspace(id, workspace, &name, now_ms()).map_err(|e| RpcError::new("invalid_params", format!("{e:#}")))?;
            self.terminals.emit(Message::event(m::EV_ARTIFACT_CHANGED, serde_json::json!({ "id": copy })));
            return Ok(copy);
        }
        let at = self.locate(&design_ref_of(id)?).await?;
        let (store, ws) = (self.design.clone(), workspace.to_string());
        let slug = blocking(move || store.copy_design_to(&at, &ws, now_ms())).await?;
        Ok(moonlet_core::artifact::design_id(&moonlet_core::artifact::DesignHome::Workspace(workspace.to_string()), &slug))
    }

    /// Moves workspace artifact `id` into workspace `workspace`; the
    /// sessions that refer to it follow it (X114).
    async fn move_artifact_to(&self, id: &str, workspace: &str) -> Result<String, RpcError> {
        refuse_library(workspace)?;
        self.workspace_exists(workspace)?;
        let session_owned = || RpcError::new("invalid_params", "a session's artifact can only be copied");
        let there = || RpcError::new("invalid_params", "it is in that workspace already");
        let to = if let Some((home, _)) = moonlet_core::artifact::parse_id(id) {
            match moonlet_core::artifact::workspace_of_home(home) {
                None => return Err(session_owned()),
                Some(from) if from == workspace => return Err(there()),
                Some(_) => {}
            }
            let to = self.plans.move_to_workspace(id, workspace).map_err(|e| RpcError::new("invalid_params", format!("{e:#}")))?;
            self.refs.rename_id(id, &to).map_err(internal)?;
            to
        } else {
            match design_ref_of(id)? {
                m::DesignRef::Workspace { workspace: from, .. } if from == workspace => return Err(there()),
                m::DesignRef::Workspace { workspace: from, slug } if from != LIBRARY => {
                    // Its references follow it there (`move_design_to`).
                    let slug = self.move_design_to(&from, &slug, workspace).await?;
                    moonlet_core::artifact::design_id(&moonlet_core::artifact::DesignHome::Workspace(workspace.to_string()), &slug)
                }
                m::DesignRef::Workspace { .. } => return Err(RpcError::new("invalid_params", "a shared design moves with Stop sharing")),
                m::DesignRef::Session { .. } => return Err(session_owned()),
            }
        };
        self.terminals.emit(Message::event(m::EV_ARTIFACT_CHANGED, serde_json::json!({ "id": to })));
        Ok(to)
    }

    /// Refers `session` to artifact `id`, live and read only (X114): its
    /// copy in the referrer's reference folder, which the session's agents,
    /// or the one chat a chat key names, get to read. `session` is a
    /// session's id or a chat's key (`refs::chat_key`). Returns `{folder, line}`.
    async fn attach_artifact(&self, session: &str, id: &str) -> Result<Value, RpcError> {
        let src = self.artifact_source(id).await?;
        let folder = self.refs.add(session, id, &src.folder, moonlet_core::paths::now_ms()).map_err(internal)?;
        let lock = lock_of(&self.ref_locks, &format!("{session}\n{id}"));
        let held = lock.lock().await;
        let staged = self.stage_copy(&src, &folder).await?;
        let version = staged.version.clone();
        self.commit_copy(staged, &folder).await?;
        self.refs.see(session, id, &version).map_err(internal)?;
        drop(held);
        let dir = self.refs.session_dir(session).display().to_string();
        let chat = moonlet_core::artifact::refs::chat_of(session);
        for t in self.terminals.list() {
            let referring = match chat {
                Some(chat) => t.id == chat,
                None => t.session_id.as_deref() == Some(session),
            };
            if referring
                && self.chats.is_chat(t.id)
                && t.agent.as_deref() == Some("claude")
                && let Err(e) = self.chats.refer_dir(t.id, &dir)
            {
                tracing::warn!(chat = t.id, "giving a chat its reference folder failed: {e:#}");
            }
        }
        self.terminals.emit(Message::event(m::EV_ARTIFACT_CHANGED, serde_json::json!({ "id": id })));
        let line = format!("Artifact \"{}\" ({}, live, read only): {}. It always holds the latest version; it changes only in its home.", src.name, src.kind, folder.display());
        Ok(serde_json::json!({ "folder": folder, "line": line }))
    }

    /// Refers chat `chat`, which has no session, to artifact `id` (X114).
    /// One closed while the copy was made refers to nothing: closing it
    /// ended its references before the copy was in place.
    async fn attach_to_chat(&self, chat: moonlet_proto::TerminalId, id: &str) -> Result<Value, RpcError> {
        let attached = self.attach_artifact(&moonlet_core::artifact::refs::chat_key(chat), id).await;
        if !self.chats.is_chat(chat) {
            self.forget_chat_refs(chat);
            return Err(RpcError::new("invalid_params", format!("no chat {chat}")));
        }
        attached
    }

    /// Builds artifact `src`'s next copy beside `folder`, with the version
    /// it holds (X114); [`Self::commit_copy`] puts it in place.
    async fn stage_copy(&self, src: &ArtifactSource, folder: &Path) -> Result<moonlet_core::artifact::refs::Staged, RpcError> {
        let folder = folder.to_path_buf();
        match &src.from {
            ArtifactFrom::Plan(text) => {
                let (text, version) = (text.clone(), src.version.clone());
                blocking(move || moonlet_core::artifact::refs::stage_plan(&folder, &text, &version)).await
            }
            ArtifactFrom::Design(at, path) => {
                // Not while moonlet deletes, moves or saves it: half of it
                // is never copied.
                let pages = self.lock_of(at, DesignLock::Pages);
                let _pages = pages.lock().await;
                let path = path.clone();
                blocking(move || moonlet_core::artifact::refs::stage_design(&path, &folder)).await
            }
        }
    }

    async fn commit_copy(&self, staged: moonlet_core::artifact::refs::Staged, folder: &Path) -> Result<(), RpcError> {
        let folder = folder.to_path_buf();
        blocking(move || moonlet_core::artifact::refs::commit(&staged, &folder)).await
    }

    /// Brings artifact `id`'s copies up to date in every session that
    /// refers to it, and tells each whose agent has not seen this version
    /// (X114).
    async fn refresh_artifact(&self, id: &str) {
        let referrers = self.refs.referrers(id);
        if referrers.is_empty() {
            return;
        }
        let src = match self.artifact_source(id).await {
            Ok(s) => s,
            Err(e) if self.artifact_gone(id).await => {
                tracing::debug!(id, "an artifact referred to is gone: {e:?}");
                // Its copy stays as it was; each referrer is told once.
                for session in referrers {
                    let Some(r) = self.refs.of(&session).into_iter().find(|r| r.id == id) else { continue };
                    if self.refs.see(&session, id, GONE).unwrap_or(false) {
                        let folder = self.refs.session_dir(&session).join(&r.name);
                        self.tell_referrer(&session, &format!("The artifact in {} was deleted in its home; that folder keeps its last copy.", folder.display()));
                    }
                }
                return;
            }
            Err(e) => {
                tracing::warn!(id, "reading an artifact referred to failed: {e:?}");
                return;
            }
        };
        for session in referrers {
            let lock = lock_of(&self.ref_locks, &format!("{session}\n{id}"));
            let _held = lock.lock().await;
            let Some(r) = self.refs.of(&session).into_iter().find(|r| r.id == id) else { continue };
            let folder = self.refs.session_dir(&session).join(&r.name);
            // The next copy is built first, so its version is that of what
            // it holds; the session is told before it is put in place, so a
            // message sent meanwhile never goes without the line, and its
            // agent reads the copy only once the message arrives.
            let staged = match self.stage_copy(&src, &folder).await {
                Ok(s) => s,
                Err(e) => {
                    tracing::warn!(id, session, "updating an artifact's copy failed: {e:?}");
                    continue;
                }
            };
            // A version the session has seen is in its copy already: the
            // staged one is thrown away, so the copy is never swapped for
            // nothing while its agent may be reading it.
            if !self.refs.see(&session, id, &staged.version).unwrap_or(false) {
                if let Err(e) = blocking(move || moonlet_core::artifact::refs::discard(staged)).await {
                    tracing::warn!(id, session, "throwing away an unneeded copy failed: {e:?}");
                }
                continue;
            }
            self.tell_referrer(&session, &format!("{} changed since you last read it: {}", src.name, folder.display()));
            if let Err(e) = self.commit_copy(staged, &folder).await {
                tracing::warn!(id, session, "putting an artifact's copy in place failed: {e:?}");
                // Not in place, so not seen: the next change copies it again.
                let _ = self.refs.unsee(&session, id, r.seen.as_deref());
            }
        }
    }

    /// Tells the chats of referrer `key` `line` before their next message
    /// (X114): a session's chats, or the one chat a chat key names.
    fn tell_referrer(&self, key: &str, line: &str) {
        match moonlet_core::artifact::refs::chat_of(key) {
            Some(chat) => {
                if let Err(e) = self.chats.tell_chat(chat, line) {
                    tracing::debug!(chat, "telling a chat of its artifact failed: {e:#}");
                }
            }
            None => {
                self.chats.tell_session(key, line);
            }
        }
    }

    /// Ends the references of chat `chat`, which has closed, and removes
    /// its copies (X114): a chat id can come back after a restart.
    fn forget_chat_refs(&self, chat: moonlet_proto::TerminalId) {
        if let Err(e) = self.refs.forget_session(&moonlet_core::artifact::refs::chat_key(chat)) {
            tracing::warn!(chat, "ending a closed chat's references failed: {e:#}");
        }
    }

    /// Ends the references of every chat that has closed (X114).
    fn forget_closed_chats_refs(&self) {
        for chat in self.refs.chats().into_iter().filter(|c| !self.chats.is_chat(*c)) {
            self.forget_chat_refs(chat);
        }
    }

    /// Brings every artifact's copies up to date (X114): a refresh finds a
    /// copy that holds its latest version already, and leaves it.
    async fn refresh_every_artifact(&self) {
        for id in self.refs.ids() {
            self.refresh_artifact(&id).await;
        }
    }

    /// Keeps the copies of artifacts sessions refer to up to date as their
    /// homes change (X114).
    pub fn follow_artifacts(self: &Arc<Self>) {
        let mut events = self.terminals.subscribe_events();
        let d = self.clone();
        tokio::spawn(async move {
            // A chat that closed while moonlet was not running refers to
            // nothing; what changed meanwhile is copied first.
            d.forget_closed_chats_refs();
            d.refresh_every_artifact().await;
            loop {
                let msg = match events.recv().await {
                    Ok(m) => m,
                    // Changes were missed: every copy is checked again.
                    Err(tokio::sync::broadcast::error::RecvError::Lagged(_)) => {
                        d.forget_closed_chats_refs();
                        d.refresh_every_artifact().await;
                        continue;
                    }
                    Err(_) => return,
                };
                let Message::Event { name, data } = msg else { continue };
                if name == m::EV_TERMINAL_REMOVED {
                    if let Ok(r) = serde_json::from_value::<m::TerminalRef>(data) {
                        d.forget_chat_refs(r.id);
                    }
                    continue;
                }
                let id = match name.as_str() {
                    m::EV_ARTIFACT_CHANGED => data["id"].as_str().map(String::from),
                    m::EV_DESIGN_CHANGED => {
                        use moonlet_core::artifact::{DesignHome, design_id};
                        match (data["design"].as_str(), data["session"].as_str(), data["workspace"].as_str()) {
                            (Some(slug), Some(session), _) => Some(design_id(&DesignHome::Session(session.into()), slug)),
                            (Some(slug), None, Some(moonlet_core::design::library::LIBRARY)) => Some(design_id(&DesignHome::Library, slug)),
                            (Some(slug), None, Some(ws)) => Some(design_id(&DesignHome::Workspace(ws.into()), slug)),
                            _ => None,
                        }
                    }
                    _ => None,
                };
                if let Some(id) = id {
                    d.refresh_artifact(&id).await;
                }
            }
        });
    }

    /// The artifact methods (X114); `None` for any other.
    fn artifact_call(&self, conn: &Arc<Conn>, method: &str, p: &Value) -> Option<HandlerResult> {
        use moonlet_proto::types::{ArtifactText, ArtifactVersion};
        let p = p.clone();
        let not_found = |e: anyhow::Error| RpcError::new("not_found", format!("{e:#}"));
        Some(match method {
            m::ARTIFACT_READ => (|| {
                let r: m::ArtifactRead = params(p)?;
                let plan = self.plans.plan(&r.id).map_err(internal)?.ok_or_else(|| RpcError::new("not_found", format!("no artifact {}", r.id)))?;
                let n = r.version.or(plan.latest().map(|v| v.n)).ok_or_else(|| RpcError::new("not_found", "the plan has no version"))?;
                let text = self.plans.text(&r.id, n).map_err(not_found)?;
                let versions = plan.versions.iter().map(|v| ArtifactVersion { n: v.n, state: v.state.as_str().into(), at: v.at }).collect();
                ok(ArtifactText { info: self.plan_info(&plan), text: Some(text), version: Some(n), versions })
            })(),
            m::ARTIFACT_SEARCH => (|| {
                let r: m::ArtifactSearch = params(p)?;
                let query = r.query.trim().to_lowercase();
                if query.is_empty() {
                    return ok(Vec::<moonlet_proto::types::ArtifactMatch>::new());
                }
                let matches: Vec<_> = self
                    .artifacts_of(&r.workspace)
                    .into_iter()
                    .filter_map(|a| {
                        if a.name.to_lowercase().contains(&query) {
                            return Some(moonlet_proto::types::ArtifactMatch { id: a.id, field: "name".into(), snippet: None });
                        }
                        let text = self.plans.text(&a.id, a.version?).ok()?;
                        let snippet = moonlet_core::artifact::snippet(&text, &query)?;
                        Some(moonlet_proto::types::ArtifactMatch { id: a.id, field: "text".into(), snippet: Some(snippet) })
                    })
                    .collect();
                ok(matches)
            })(),
            m::ARTIFACT_RENAME => (|| {
                app_only(conn, "renaming an artifact")?;
                let r: m::ArtifactRename = params(p)?;
                self.refuse_archived_plan(&r.id)?;
                self.plans.rename(&r.id, r.name.as_deref()).map_err(not_found)?;
                self.terminals.emit(Message::event(m::EV_ARTIFACT_CHANGED, serde_json::json!({ "id": r.id })));
                ok(())
            })(),
            m::ARTIFACT_EDIT => (|| {
                app_only(conn, "editing a plan")?;
                let r: m::ArtifactEdit = params(p)?;
                self.refuse_archived_plan(&r.id)?;
                let n = self.plans.edit(&r.id, &r.text, moonlet_core::paths::now_ms()).map_err(not_found)?;
                if let (Some(n), Some((session, key))) = (n, moonlet_core::artifact::parse_id(&r.id)) {
                    let path = self.plans.version_path(&r.id, n).unwrap_or_default();
                    self.chats.tell_plan(session, key, &format!("The plan was edited by hand: {}", path.display()));
                    self.terminals.emit(Message::event(m::EV_ARTIFACT_CHANGED, serde_json::json!({ "id": r.id })));
                }
                ok(n)
            })(),
            _ => return None,
        })
    }

    /// The artifacts of `workspace` on this host, newest change first (X114).
    fn artifacts_of(&self, workspace: &str) -> Vec<moonlet_proto::types::ArtifactInfo> {
        let sessions: Vec<_> = self.sessions.list_sessions().into_iter().filter(|s| s.workspace_id.as_deref() == Some(workspace)).collect();
        // The workspace's own plans too, copied from another (X114).
        let own = moonlet_core::artifact::workspace_home(workspace);
        let ids: Vec<&str> = sessions.iter().map(|s| s.id.as_str()).chain([own.as_str()]).collect();
        // Each session's plans counted once, so a plan is named after its chat
        // only when its session has several.
        let plans = self.plans.list(Some(&ids));
        let mut per_session: std::collections::HashMap<&str, usize> = std::collections::HashMap::new();
        for p in &plans {
            *per_session.entry(p.session.as_str()).or_default() += 1;
        }
        let mut list: Vec<_> = plans.iter().map(|p| self.plan_info_of(p, per_session.get(p.session.as_str()).copied().unwrap_or(0) > 1)).collect();
        newest_first(&mut list);
        list
    }

    /// A workspace's designs as artifacts (X114), for the CLI: its own, the
    /// shared ones and its sessions'.
    async fn design_artifacts(&self, workspace: &str) -> Result<Vec<moonlet_proto::types::ArtifactInfo>, RpcError> {
        use moonlet_proto::types::{ArtifactHome, ArtifactInfo, DesignKind};
        let (store, ws) = (self.design.clone(), workspace.to_string());
        let mut designs = blocking(move || {
            let mut designs = store.designs(&ws)?;
            designs.extend(store.designs(LIBRARY)?.into_iter().map(|d| moonlet_proto::types::DesignInfo { shared: true, ..d }));
            Ok(designs)
        })
        .await?;
        designs.extend(self.session_designs_of_workspace(workspace).await);
        let used = self.refs.used();
        Ok(designs
            .into_iter()
            .filter(|d| d.kind != DesignKind::Project)
            .map(|d| {
                use moonlet_core::artifact::{DesignHome, design_id};
                let home = match (&d.kind, &d.session, d.shared) {
                    (DesignKind::Session, Some(s), _) => DesignHome::Session(s.clone()),
                    (_, _, true) => DesignHome::Library,
                    _ => DesignHome::Workspace(workspace.to_string()),
                };
                let id = design_id(&home, &d.slug);
                let used_by = used.get(&id).cloned().unwrap_or_default().into_iter().filter(|s| Some(s) != d.session.as_ref()).collect();
                ArtifactInfo {
                    id,
                    kind: "design".into(),
                    name: d.name.clone(),
                    home: ArtifactHome { workspace: Some(workspace.to_string()), session: d.session.clone(), project: d.project.clone(), archived: false },
                    updated_at: d.updated_at,
                    version: None,
                    used_by,
                }
            })
            .collect())
    }

    /// How the Artifacts list shows plan `plan` (X114).
    fn plan_info(&self, plan: &moonlet_core::artifact::Plan) -> moonlet_proto::types::ArtifactInfo {
        let several = self.plans.list(Some(&[plan.session.as_str()])).len() > 1;
        self.plan_info_of(plan, several)
    }

    /// Plan `plan` as listed, `several` saying its session has plans from
    /// several chats.
    fn plan_info_of(&self, plan: &moonlet_core::artifact::Plan, several: bool) -> moonlet_proto::types::ArtifactInfo {
        // A workspace's own plan has no session.
        if let Some(workspace) = moonlet_core::artifact::workspace_of_home(&plan.session) {
            return moonlet_proto::types::ArtifactInfo {
                id: plan.id(),
                kind: "plan".into(),
                name: moonlet_core::artifact::display_name(plan, None, false),
                home: moonlet_proto::types::ArtifactHome { workspace: Some(workspace.to_string()), ..Default::default() },
                updated_at: plan.updated_at(),
                version: plan.latest().map(|v| v.n),
                used_by: self.refs.sessions_referring(&plan.id()),
            };
        }
        let session = self.sessions.session(&plan.session).ok();
        moonlet_proto::types::ArtifactInfo {
            id: plan.id(),
            kind: "plan".into(),
            name: moonlet_core::artifact::display_name(plan, session.as_ref().map(|s| s.name.as_str()), several),
            home: moonlet_proto::types::ArtifactHome {
                workspace: session.as_ref().and_then(|s| s.workspace_id.clone()),
                session: Some(plan.session.clone()),
                project: session.as_ref().map(|s| s.project_id.clone()),
                archived: session.as_ref().is_some_and(|s| s.archived),
            },
            updated_at: plan.updated_at(),
            version: plan.latest().map(|v| v.n),
            used_by: self.refs.sessions_referring(&plan.id()).into_iter().filter(|s| *s != plan.session).collect(),
        }
    }

    /// An archived session's plan is read only (X114).
    /// An agent's CLI acts on its own session only, named by its terminal
    /// (X114 entry 7, X129); anyone else must be the app.
    fn own_session_or_app(&self, conn: &Conn, terminal: Option<moonlet_proto::TerminalId>, session: &str, refused: &str, what: &str) -> Result<(), RpcError> {
        if !unproven_local(conn) {
            return app_only(conn, what);
        }
        let of = terminal.and_then(|t| self.terminals.list().into_iter().find(|i| i.id == t)).and_then(|i| i.session_id);
        if of.as_deref() != Some(session) {
            return Err(RpcError::new("forbidden", refused));
        }
        Ok(())
    }

    fn refuse_archived_plan(&self, id: &str) -> Result<(), RpcError> {
        let archived = moonlet_core::artifact::parse_id(id).and_then(|(session, _)| self.sessions.session(session).ok()).is_some_and(|s| s.archived);
        if archived {
            return Err(RpcError::new("invalid_params", "an archived session's plan is read only"));
        }
        Ok(())
    }

    /// Asks the app to act on a task of `workspace` and waits for its
    /// answer (X76). One app does it, the longest connected: two would
    /// create two issues. Registered under the apps' lock, so the app
    /// leaving ends it.
    async fn ask_app_for_task(&self, workspace: String, action: Value) -> HandlerResult {
        let started = {
            let apps = self.apps.lock().unwrap();
            apps.iter().next().map(|(id, tx)| (*id, tx.clone(), self.task_relay.start(*id, workspace, action)))
        };
        let Some((app, tx, waiting)) = started else {
            return Err(RpcError::new("failed", "Open moonlet on the Mac to change tasks."));
        };
        if !tx.send(moonlet_proto::Frame::Json(Message::event(m::EV_TASKS_REQUEST, &waiting.event))) {
            self.task_relay.closed(app);
        }
        let result = self.task_relay.wait(waiting).await.map_err(|e| RpcError::new("failed", e.to_string()))?;
        ok(result)
    }

    async fn handle_call(self: &Arc<Self>, conn: &Arc<Conn>, method: &str, p: Value) -> HandlerResult {
        // Whoever asks, while it cannot be used yet (X127).
        if method == m::TEAM_SET_SYNC && !self.sessions.team_sync_available() && params::<m::TeamSetSync>(p.clone())?.enabled {
            return Err(RpcError::new("unavailable", moonlet_core::session::TEAM_SYNC_LOCKED));
        }
        // A cloud machine reaches only what a worker needs (X63), for the
        // whole life of its connection: its device is forgotten while its
        // machine is being removed, but the connection stays a cloud one.
        if conn.cloud.load(Ordering::Relaxed) && !CLOUD_METHODS.contains(&method) {
            return Err(RpcError::new("forbidden", "a cloud machine only runs heavy commands"));
        }
        // A member's worker link reaches only a member's work, decided when
        // it authenticated: never the app's methods, whatever it says it is.
        if conn.worker_link && !WORKER_LINK_METHODS.contains(&method) {
            return Err(RpcError::new("forbidden", WORKER_LINK_ONLY));
        }
        // A local process that did not prove it is the app reaches what the
        // `moonlet` CLI does, whatever client name it gives (X75).
        if unproven_local(conn) && !LOCAL_METHODS.contains(&method) {
            return Err(RpcError::new("forbidden", LOCAL_APP_ONLY));
        }
        // A teammate's chat, and its sessions' agents, reach only the
        // sessions of its projects, by every method that names one (X127).
        if TEAMMATE_SCOPED.contains(&method) {
            self.check_teammate_reach(conn, method, &p).await?;
        }
        // A paired phone reaches what the phone app sends (X40), here, on
        // an SSH host the Mac routes it to, and on a member a central host
        // passes its request on to (X72).
        if phone_caller(conn) && !PHONE_METHODS.contains(&method) {
            return Err(RpcError::new("forbidden", PHONE_REFUSED));
        }
        // Another of the user's Macs has channels of its own: here it would
        // post and approve as the user (X145).
        if conn.phone.is_some() && !phone_caller(conn) && method.starts_with("channel.") {
            return Err(RpcError::new("forbidden", NO_CHANNELS));
        }
        let p = if phone_caller(conn) { phone_params(method, p) } else { p };
        if let Some(r) = self.artifact_call(conn, method, &p) {
            return r;
        }
        let s = &self.terminals;
        match method {
            m::ARTIFACT_LIST => {
                let r: m::ArtifactWorkspace = params(p)?;
                let mut list = self.artifacts_of(&r.workspace);
                if r.designs {
                    list.extend(self.design_artifacts(&r.workspace).await?);
                    newest_first(&mut list);
                }
                ok(list)
            }
            m::ARTIFACT_ATTACH => {
                let r: m::ArtifactAttach = params(p)?;
                match (r.session, r.chat) {
                    (Some(session), None) => {
                        self.own_session_or_app(conn, r.terminal, &session, "an agent refers only its own session to an artifact", "referring a session to an artifact")?;
                        self.sessions.session(&session).map_err(|_| RpcError::new("invalid_params", format!("no session \"{session}\"")))?;
                        ok(self.attach_artifact(&session, &r.id).await?)
                    }
                    (None, Some(chat)) => {
                        if !unproven_local(conn) {
                            app_only(conn, "referring a chat to an artifact")?;
                        } else if r.terminal != Some(chat) {
                            return Err(RpcError::new("forbidden", "an agent refers only its own chat to an artifact"));
                        }
                        let info = self.terminals.list().into_iter().find(|t| t.id == chat && t.chat).ok_or_else(|| RpcError::new("invalid_params", format!("no chat {chat}")))?;
                        if info.session_id.is_some() {
                            return Err(RpcError::new("invalid_params", "a chat in a session refers to artifacts through its session"));
                        }
                        ok(self.attach_to_chat(chat, &r.id).await?)
                    }
                    _ => Err(RpcError::new("invalid_params", "name a session or a chat")),
                }
            }
            m::ARTIFACT_SAVE => {
                let r: m::ArtifactSave = params(p)?;
                self.own_session_or_app(conn, r.terminal, &r.session, "an agent saves plans of its own session only", "saving a plan")?;
                self.sessions.session(&r.session).map_err(|e| RpcError::new("not_found", format!("{e:#}")))?;
                self.refuse_archived_plan(&moonlet_core::artifact::plan_id(&r.session, &r.key))?;
                let (id, version) = self
                    .plans
                    .save(&r.session, &r.key, &r.text, moonlet_core::paths::now_ms())
                    .map_err(|e| RpcError::new("invalid_params", format!("{e:#}")))?;
                if version.is_some() {
                    self.terminals.emit(Message::event(m::EV_ARTIFACT_CHANGED, serde_json::json!({ "id": id })));
                }
                ok(serde_json::json!({ "id": id, "version": version }))
            }
            m::ARTIFACT_COPY => {
                app_only(conn, "copying an artifact")?;
                let r: m::ArtifactTo = params(p)?;
                ok(self.copy_artifact_to(&r.id, &r.workspace).await?)
            }
            m::ARTIFACT_MOVE => {
                app_only(conn, "moving an artifact")?;
                let r: m::ArtifactTo = params(p)?;
                ok(self.move_artifact_to(&r.id, &r.workspace).await?)
            }
            m::ARTIFACT_USED => ok(self.refs.used()),
            m::DAEMON_INFO => ok(self.info()),
            m::DAEMON_SHUTDOWN => {
                // Only the host itself: a paired device would end every
                // session here.
                if conn.phone.is_some() || conn.routed_phone {
                    return Err(RpcError::new("forbidden", "stop moonletd on its own machine"));
                }
                // Stopping mid-handoff would drop the sessions on their way
                // to the new daemon (X69, S3).
                if self.upgrading.load(Ordering::SeqCst) {
                    return Err(RpcError::new("busy", "an update is handing this daemon's sessions over"));
                }
                let me = self.clone();
                tokio::spawn(async move {
                    tokio::time::sleep(std::time::Duration::from_millis(50)).await;
                    me.request_shutdown();
                });
                ok(true)
            }
            m::DAEMON_UPGRADE => {
                // Only the host itself: `binary` is any program on this machine.
                if conn.phone.is_some() || conn.routed_phone {
                    return Err(RpcError::new("forbidden", "upgrade moonletd on its own machine"));
                }
                #[derive(serde::Deserialize)]
                struct Req {
                    binary: PathBuf,
                }
                let r: Req = params(p)?;
                // Claim the upgrade here, so a refused request is reported.
                if !self.begin_upgrade() {
                    return Err(RpcError::new("busy", "an upgrade is already in progress"));
                }
                let me = self.clone();
                tokio::spawn(async move {
                    if let Err(e) = crate::upgrade::hand_off_claimed(me, Some(r.binary)).await {
                        tracing::error!("upgrade failed, still serving: {e:#}");
                    }
                });
                ok(true)
            }
            m::DAEMON_HAND_OVER => {
                // Only the host itself, and only a daemon outside any login
                // session: the one a login starts can read the Keychain.
                if conn.phone.is_some() || conn.routed_phone {
                    return Err(RpcError::new("forbidden", "hand over on moonletd's own machine"));
                }
                if !crate::boot::started_at_boot() {
                    return Err(RpcError::new("refused", "only a daemon started at system start hands over"));
                }
                // Every terminal goes to the caller: only this daemon's own
                // executable, showing the app credential, may ask.
                let r: m::HandOverRequest = params(p).unwrap_or_default();
                let Some(pid) = conn.peer_pid.filter(|_| self.proves_own_daemon(&r.token, conn.peer_pid)) else {
                    tracing::warn!(peer = ?conn.peer_pid, client = %conn.client, "refused a hand-over: not this moonletd with the app credential");
                    return Err(RpcError::new("forbidden", "only moonletd started at login takes the terminals over"));
                };
                if !self.begin_upgrade() {
                    return Err(RpcError::new("busy", "an upgrade is already in progress"));
                }
                let (path, secret) = crate::upgrade::hand_over(self.clone(), pid).await.map_err(internal)?;
                ok(m::HandOver { path: path.display().to_string(), secret })
            }
            m::DAEMON_UPDATE => {
                // On the local socket, the app that proved it is (X75).
                if conn.phone.is_none() && !conn.app {
                    return Err(RpcError::new("forbidden", "update moonlet from the app"));
                }
                let (reply, handoff) = self.update_from(Some(&conn.client), conn.phone.as_deref(), conn.worker_link, p).await?;
                // The connection's writer sends the reply after this returns.
                handoff.start_after(crate::update::REPLY_GRACE);
                ok(reply)
            }
            m::DAEMON_RESTART => {
                // On the local socket, the app that proved it is (X75).
                if conn.phone.is_none() && !conn.app {
                    return Err(RpcError::new("forbidden", "restart moonletd from the app"));
                }
                let (reply, handoff) = self.restart_from(Some(&conn.client), conn.phone.as_deref(), conn.worker_link)?;
                handoff.start_after(crate::update::REPLY_GRACE);
                ok(reply)
            }
            m::TERMINAL_CREATE => {
                let req: m::TerminalCreate = params(p)?;
                moonlet_core::chat::check_mode(req.mode.as_deref()).map_err(internal)?;
                match req.session_id.clone() {
                    Some(id) => {
                        let ws = self.sessions.session(&id).map_err(internal)?;
                        ok(self.sessions.spawn_in(&ws, req).map_err(internal)?)
                    }
                    None if req.chat => ok(self
                        .chats
                        .create(ChatCreate {
                            cwd: req.cwd,
                            agent: req.agent.unwrap_or_default(),
                            model: req.model,
                            effort: req.effort,
                            mode: req.mode,
                            name: req.title.clone().unwrap_or_default(),
                            title: req.title,
                            session_id: None,
                            env: req.env,
                            add_dirs: req.add_dirs,
                            settings: None,
                            workspace: None,
                            design: None,
                        })
                        .map_err(internal)?),
                    None => ok(s.create(req).map_err(internal)?),
                }
            }
            m::CHAT_STATE => {
                let r: m::ChatStateAsk = params(p)?;
                let state = if r.last_reply { self.chats.state_with_last_reply(r.id) } else { self.chats.state(r.id) };
                ok(state.map_err(internal)?.newest_within(m::CHAT_STATE_BYTES))
            }
            m::CHAT_SUMMARIES => ok(self
                .chats
                .summaries()
                .into_iter()
                .map(|(id, state)| serde_json::json!({ "id": id, "state": state }))
                .collect::<Vec<_>>()),
            m::CHAT_SEND => {
                let r: m::ChatSend = params(p)?;
                self.not_a_copys_agent(r.id)?;
                self.only_the_user_messages_a_teammate(conn, r.id)?;
                self.sessions.check_teammate_takes_messages(r.id).map_err(internal)?;
                self.keep_before_message(r.id).await;
                self.chats.send(r.id, &r.text, &r.images).map_err(internal)?;
                ok(true)
            }
            m::CHAT_PERMISSION => {
                let r: m::ChatPermission = params(p)?;
                self.chats
                    .permission(r.id, &r.ask, &r.decision, r.message.as_deref(), r.answers.as_ref(), r.mode.as_deref())
                    .map_err(internal)?;
                ok(true)
            }
            m::CHAT_INTERRUPT => {
                let r: m::TerminalRef = params(p)?;
                self.chats.interrupt(r.id).map_err(internal)?;
                ok(true)
            }
            m::CHAT_SEND_NOW => {
                let r: m::ChatSendNow = params(p)?;
                self.sessions.check_teammate_takes_messages(r.id).map_err(internal)?;
                self.chats.send_now(r.id, r.message.as_deref()).map_err(internal)?;
                ok(true)
            }
            m::CHAT_UNQUEUE => {
                let r: m::ChatUnqueue = params(p)?;
                self.chats.unqueue(r.id, &r.message).map_err(internal)?;
                ok(true)
            }
            m::CHAT_ASIDE => {
                let r: m::ChatAside = params(p)?;
                ok(self.chats.aside(r.id, &r.text).await.map_err(internal)?)
            }
            m::CHAT_STOP_AGENT => {
                let r: m::ChatStopAgent = params(p)?;
                self.chats.stop_agent(r.id, &r.agent).map_err(internal)?;
                ok(true)
            }
            m::CHAT_SETTINGS => {
                let mut r: m::ChatSettings = params(p)?;
                // The mode of a teammate's chat is the teammate's (X127):
                // it is saved there, checked, and shown in its Profile.
                if let (Some(mode), Some(t)) = (r.mode.take_if(|_| self.sessions.teammate_of(r.id).is_some()), self.sessions.teammate_of(r.id)) {
                    let bin = moonlet_cli_path().map_err(internal)?;
                    let change = m::TeamUpdate { id: t.id, chat_mode: Some(mode), ..Default::default() };
                    self.sessions.update_teammate(change, &bin).map_err(internal)?;
                }
                ok(self.chats.settings(r.id, r.model, r.effort, r.mode).map_err(internal)?.newest_within(m::CHAT_STATE_BYTES))
            }
            m::CHAT_MCP => {
                let r: m::ChatMcp = params(p)?;
                self.chats.mcp(r.id, &r.action, r.server.as_deref()).map_err(internal)?;
                ok(true)
            }
            m::CHAT_ADD_DIR => {
                let r: m::ChatAddDir = params(p)?;
                // A teammate's folders are given in its Profile, where they
                // are checked (X127).
                if let Some(t) = self.sessions.teammate_of(r.id) {
                    return Err(RpcError::new("forbidden", format!("give {} a folder in its Profile", t.name)));
                }
                ok(self.chats.add_dir(r.id, &r.path).map_err(internal)?.newest_within(m::CHAT_STATE_BYTES))
            }
            m::TERMINAL_LIST => {
                let mut list = s.list();
                // A teammate's processes see its chat and its projects' sessions (X127).
                if let Some(t) = self.teammate_caller(conn).await? {
                    list.retain(|i| self.sessions.teammate_reaches_terminal(&t, i.id).is_ok());
                }
                ok(list)
            }
            m::TERMINAL_DETACH => {
                let r: m::TerminalRef = params(p)?;
                s.detach(r.id, conn.id);
                ok(true)
            }
            m::TERMINAL_RESIZE => {
                let r: m::TerminalResize = params(p)?;
                s.resize(r.id, r.cols, r.rows).map_err(internal)?;
                ok(true)
            }
            m::TERMINAL_KILL => {
                let r: m::TerminalKill = params(p)?;
                s.kill(r.id, r.remove).map_err(internal)?;
                ok(true)
            }
            m::TERMINAL_SET_CLASSIC => {
                let r: m::TerminalSetClassic = params(p)?;
                ok(s.set_classic(r.id, r.classic).map_err(internal)?)
            }
            m::TERMINAL_WRITE => {
                let r: m::TerminalWrite = params(p)?;
                s.write(r.id, r.data.into_bytes()).map_err(internal)?;
                ok(true)
            }
            m::TERMINAL_SEARCH => {
                let r: m::TerminalSearch = params(p)?;
                ok(s.search(r.id, &r.query, r.regex, r.case_sensitive)
                    .map_err(internal)?)
            }
            m::TERMINAL_READ => {
                let r: m::TerminalRead = params(p)?;
                ok(self.reads.read(r).await.map_err(internal)?)
            }
            m::TERMINAL_READ_LIST => {
                let r: m::TerminalRef = params(p)?;
                ok(self.reads.readable(r.id).map_err(internal)?.1)
            }
            m::TERMINAL_READ_ANSWER | m::TERMINAL_READ_REQUESTS if conn.phone.is_none() && !conn.app => {
                // An agent must not approve its own read, nor see the waiting
                // text, with `moonlet rpc` (X31), whatever client name it
                // gives (X75).
                Err(RpcError::new("forbidden", "only the moonlet app answers read requests"))
            }
            m::TERMINAL_READ_ANSWER => {
                let r: m::ReadAnswer = params(p)?;
                self.reads.answer(r).map_err(internal)?;
                ok(true)
            }
            m::TERMINAL_READ_REQUESTS => ok(self.reads.requests()),
            m::TERMINAL_READ_GRANTS => ok(self.reads.grants()),
            m::TERMINAL_READ_GRANT_CLEAR => {
                let r: m::ReadGrantClear = params(p)?;
                self.reads.clear_grant(&r.session_id);
                ok(true)
            }
            m::AGENT_REPORT => {
                let r: m::AgentReport = params(p)?;
                s.report(r.terminal, r.state, r.source, r.message, r.agent)
                    .map_err(internal)?;
                ok(true)
            }
            m::HOOKS_STATUS => ok(hooks::status(&HookPaths::default_paths()).map_err(internal)?),
            m::HOOKS_INSTALL => {
                let r: m::HooksInstall = params(p)?;
                let bin = moonlet_cli_path().map_err(internal)?;
                let status = hooks::install(&HookPaths::default_paths(), &bin, r.claude, r.codex).map_err(internal)?;
                // And into every Claude profile's folder (X33).
                if r.claude {
                    for p in self.sessions.list_profiles() {
                        hooks::install(&profile_hooks(&p.path), &bin, true, false).map_err(internal)?;
                    }
                }
                ok(status)
            }
            m::HOOKS_UNINSTALL => {
                let status = hooks::uninstall(&HookPaths::default_paths()).map_err(internal)?;
                for p in self.sessions.list_profiles() {
                    hooks::uninstall(&profile_hooks(&p.path)).map_err(internal)?;
                }
                ok(status)
            }
            m::MOBILE_HOSTS => ok(self.mobile.hosts()),
            m::MOBILE_UNPAIR => match &conn.phone {
                Some(device) => {
                    for gone in self.mobile.unpair(device)? {
                        self.workers.forget_device(&gone);
                    }
                    ok(true)
                }
                None => Err(RpcError::new("invalid_params", "not a paired device")),
            },
            method if method.starts_with("mobile.") => self.handle_mobile(conn, method, p),
            m::SESSION_ATTACH | m::SESSION_DETACH => {
                if conn.client == crate::link::WORKER_CLIENT || conn.client == CLI_CLIENT || conn.cloud.load(std::sync::atomic::Ordering::Relaxed) {
                    return Err(RpcError::new("forbidden", "only an app or a phone follows another member's session"));
                }
                if method == m::SESSION_DETACH {
                    let r: m::SessionDetach = params(p)?;
                    self.session_copies.detach(conn.id, Some(r.relay));
                    return ok(true);
                }
                let r: m::SessionAttach = params(p)?;
                let owner = self
                    .sessions
                    .session_records()
                    .remove(&r.session)
                    .and_then(|rec| rec.get("owner").and_then(Value::as_str).map(str::to_string))
                    .ok_or_else(|| RpcError::new("not_found", "no such session in the account"))?;
                let member = self.workers.conn(&owner).ok_or_else(|| {
                    let name = self.sessions.member_names().remove(&owner).unwrap_or(owner.clone());
                    RpcError::new("owner_offline", format!("{name} is not reachable"))
                })?;
                self.session_copies.attach(conn, &member, r, false).await
            }
            m::SIGNINS_ATTACH => {
                if conn.client == crate::link::WORKER_CLIENT || (conn.phone.is_none() && !conn.app) || conn.cloud.load(std::sync::atomic::Ordering::Relaxed) {
                    return Err(RpcError::new("forbidden", "only the Mac that started a sign-in follows it"));
                }
                let r: m::SignInAttach = params(p)?;
                ok(self.follow_sign_in(conn, r).await?)
            }
            m::POWER_SIMULATE => {
                app_only(conn, "power")?;
                if std::env::var_os("MOONLET_TEST_POWER").is_none_or(|v| v != "1") {
                    return Err(RpcError::new("unknown_method", "power.simulate is for tests"));
                }
                let r: m::PowerSimulate = params(p)?;
                if r.event == "sleep" {
                    // Held as the Mac's sleep is: what is not done by then
                    // is cut off.
                    let _ = tokio::time::timeout(crate::power::test_hold(), self.power(crate::power::Power::Sleep)).await;
                } else {
                    self.power(crate::power::Power::Wake).await;
                }
                ok(true)
            }
            m::SESSION_MOVE => {
                app_only(conn, "sessions")?;
                ok(self.move_session(params(p)?).await?)
            }
            m::SESSION_UNPIN => {
                app_only(conn, "sessions")?;
                let r: m::SessionRef = params(p)?;
                self.pin_at_central(&r.session, None).await?;
                ok(true)
            }
            m::SESSION_TAKE_ANYWAY => {
                app_only(conn, "sessions")?;
                let r: m::SessionRef = params(p)?;
                ok(self.take_anyway(&r.session).await?)
            }
            m::SESSION_BRING => {
                app_only(conn, "sessions")?;
                ok(self.bring(params(p)?).await?)
            }
            m::SESSION_CONTINUE_HERE => {
                if conn.client == crate::link::WORKER_CLIENT || conn.client == CLI_CLIENT || conn.cloud.load(std::sync::atomic::Ordering::Relaxed) {
                    return Err(RpcError::new("forbidden", "only an app or a phone continues a session here"));
                }
                let r: m::SessionContinueHere = params(p)?;
                self.hear_if_asleep(&r.session).await;
                ok(self.continue_here(&r.session, "could not be reached", true).await?)
            }
            m::SESSION_FORWARD => {
                // The central host's apps and phones (X72): never a worker,
                // a cloud machine or an agent's CLI.
                if conn.client == crate::link::WORKER_CLIENT || conn.client == CLI_CLIENT || conn.cloud.load(std::sync::atomic::Ordering::Relaxed) {
                    return Err(RpcError::new("forbidden", "only an app or a phone follows another member's session"));
                }
                Box::pin(self.forward(conn, params(p)?)).await
            }
            m::SESSION_OPEN | m::SESSION_OFFER | m::SESSION_CHAT | m::SESSION_CHAT_PACK | m::SESSION_TRANSCRIPT | m::SESSION_CHECKPOINT | m::SESSION_EVENT | m::SESSION_TAKE | m::SESSION_GIVE_BACK | m::SESSION_TRANSCRIPT_FETCH | m::SESSION_CHAT_FETCH | m::SESSION_YIELD | m::SESSION_PIN | m::SESSION_FILES => {
                // Tests only: a central host from before long chats.
                if method == m::SESSION_CHAT_PACK && std::env::var_os("MOONLET_TEST_BEFORE_CHAT_PACK").is_some() {
                    return Err(RpcError::new("forbidden", WORKER_LINK_ONLY));
                }
                // Taken before any check, so a refused one is dropped.
                let chat = p.get("pack").filter(|_| method == m::SESSION_CHAT_PACK).and_then(Value::as_u64);
                let chat = chat.and_then(|t| conn.take_pack(u32::try_from(t).ok()?));
                // Only a linked Mac's daemon, as for `design.offer` (X72).
                let refused = || RpcError::new("forbidden", "only a member of the account sends its sessions");
                let device = conn.phone.as_deref().ok_or_else(refused)?;
                let mac = self.mobile.kind_of(device) == Some(m::DeviceKind::Desktop);
                let cloud = conn.cloud.load(std::sync::atomic::Ordering::Relaxed);
                let worker = self.workers.worker_on(conn.id).filter(|_| mac && !cloud).ok_or_else(refused)?;
                if !self.sessions.has_account() {
                    return Err(RpcError::new("no_account", "this host shares no account"));
                }
                if method == m::SESSION_OPEN {
                    ok(self.session_copies.opened(&worker, params(p)?).await?)
                } else if method == m::SESSION_CHAT {
                    ok(self.session_copies.chat_offered(&worker, params(p)?)?)
                } else if method == m::SESSION_CHAT_PACK {
                    ok(self.session_copies.chat_pack_offered(&worker, params(p)?, chat)?)
                } else if method == m::SESSION_TRANSCRIPT {
                    let r: m::SessionTranscript = params(p)?;
                    let bytes = conn.take_pack(r.pack).ok_or_else(|| RpcError::new("invalid_params", "the bytes did not arrive"))?;
                    ok(self.session_copies.transcript_offered(&worker, r, &bytes)?)
                } else if method == m::SESSION_PIN {
                    let r: m::SessionPin = params(p)?;
                    let rec = self
                        .sessions
                        .session_records()
                        .remove(&r.session)
                        .ok_or_else(|| RpcError::new("not_found", "no such session in the account"))?;
                    let owner = rec.get("owner").and_then(Value::as_str).unwrap_or_default().to_string();
                    // Any member unpins it (Unpin), or keeps it where it
                    // runs (Move to… its owner); moving it is a take.
                    if r.pinned.as_deref().is_some_and(|p| p != owner) {
                        return Err(RpcError::new("elsewhere", "a session is kept only where it runs"));
                    }
                    let epoch = rec.get("epoch").and_then(Value::as_u64).unwrap_or(1);
                    if !self.sessions.set_session_owner(&r.session, &owner, epoch, r.pinned.as_deref()) {
                        return Err(RpcError::new("internal", "cannot record where the session is kept"));
                    }
                    ok(true)
                } else if method == m::SESSION_YIELD {
                    let r: m::SessionYield = params(p)?;
                    // A newer hand-over from this member ends what an older
                    // one has not taken yet, as its link made again does.
                    let seq = {
                        let mut all = self.yields.lock().unwrap();
                        let n = all.entry(worker.clone()).or_insert(0);
                        *n += 1;
                        *n
                    };
                    let one = self.yielding.lock().unwrap().entry(worker.clone()).or_default().clone();
                    let _one = one.lock().await;
                    let here = self.link.info().worker.id;
                    let mut taken = Vec::new();
                    for id in r.sessions {
                        // Only what the member owns, at the ownership number
                        // it named, and nothing pinned; a move (Move to…)
                        // also takes one pinned to it.
                        let Some(rec) = self.sessions.session_records().remove(&id) else { continue };
                        let superseded = self.yields.lock().unwrap().get(&worker) != Some(&seq)
                            || self.workers.conn(&worker).is_some_and(|c| c.id != conn.id);
                        let yielded = crate::power::Yielded {
                            owner: rec.get("owner").and_then(Value::as_str),
                            epoch: epoch_of(Some(&rec)),
                            pinned: rec.get("pinned").and_then(Value::as_str),
                            from: &worker,
                            here: &here,
                            named: r.epochs.get(&id).copied(),
                            moving: r.pin,
                            superseded,
                        };
                        match crate::power::on_yield(&yielded) {
                            crate::power::OnYield::Take => {}
                            crate::power::OnYield::Taken => {
                                taken.push(id);
                                continue;
                            }
                            crate::power::OnYield::Leave => continue,
                        }
                        // A reason by name, in this host's own words: never
                        // the member's text in the agent's note.
                        let why = match r.why.as_deref() {
                            Some("moved") => "moved it there",
                            _ => "went to sleep",
                        };
                        match self.continue_here_as(&id, why, false, r.pin).await {
                            Ok(_) => taken.push(id),
                            Err(e) => tracing::warn!(session = %id, "cannot continue a sleeping member's session: {}", e.message),
                        }
                    }
                    ok(taken)
                } else if method == m::SESSION_TAKE {
                    ok(self.give(&worker, params(p)?).await?)
                } else if method == m::SESSION_GIVE_BACK {
                    ok(self.take_back(&worker, params(p)?).await?)
                } else if method == m::SESSION_FILES {
                    ok(self.session_copies.files_offered(&worker, params(p)?).await?)

                } else if method == m::SESSION_TRANSCRIPT_FETCH {
                    let r: m::SessionTranscriptFetch = params(p)?;
                    let bytes = self.session_copies.transcript_bytes(&worker, &r)?;
                    let pack = if bytes.is_empty() { None } else { Some(conn.send_pack(&bytes)?) };
                    ok(m::SessionTranscriptFetched { pack })
                } else if method == m::SESSION_CHAT_FETCH {
                    let r = params(p)?;
                    // Many megabytes: built off the runtime (X73).
                    let pack = crate::session_copies::off_the_runtime(|| conn.send_pack(&self.session_copies.given_chat(&worker, &r)?))?;
                    ok(m::SessionChatFetched { pack })
                } else if method == m::SESSION_EVENT {
                    ok(self.session_copies.event_offered(&worker, params(p)?)?)
                } else if method == m::SESSION_CHECKPOINT {
                    ok(self.session_copies.checkpoint_offered(&worker, params(p)?).await?)
                } else {
                    let r: m::SessionOffer = params(p)?;
                    let pack = match r.pack {
                        Some(t) => Some(conn.take_pack(t).ok_or_else(|| RpcError::new("invalid_params", "the pack did not arrive"))?),
                        None => None,
                    };
                    ok(self.session_copies.offered(&worker, r, pack).await?)
                }
            }
            m::SESSION_FILES_FETCH => {
                // A linked Mac's daemon for its live copies, or a cloud
                // machine for its routed copies when the project's files go
                // to cloud machines (X74).
                let refused = || RpcError::new("forbidden", "only a member of the account fetches copied files");
                let cloud = conn.cloud.load(std::sync::atomic::Ordering::Relaxed);
                if !cloud {
                    let device = conn.phone.as_deref().ok_or_else(refused)?;
                    let mac = self.mobile.kind_of(device) == Some(m::DeviceKind::Desktop);
                    if !mac || self.workers.worker_on(conn.id).is_none() {
                        return Err(refused());
                    }
                }
                if !self.sessions.has_account() {
                    return Err(RpcError::new("no_account", "this host shares no account"));
                }
                let r: m::SessionFilesFetch = params(p)?;
                if cloud {
                    // Only for a session the machine may hold a copy of,
                    // as for `sync.open`.
                    let machine = conn.phone.as_deref().and_then(|d| self.machines.machine_of(d)).ok_or_else(refused)?;
                    self.machines.may_open(&machine, &r.session)?;
                }
                ok(self.files_fetched(r, cloud).await?)
            }
            m::PRESENCE_ACTIVE => {
                let now = wall_ms();
                if conn.cloud.load(std::sync::atomic::Ordering::Relaxed) {
                    return Err(RpcError::new("forbidden", "a cloud machine has no user"));
                }
                if conn.client == crate::link::WORKER_CLIENT {
                    // A member's app, passed on by its daemon.
                    let worker = self.workers.worker_on(conn.id).ok_or_else(|| RpcError::new("forbidden", "only a member says where the user is"))?;
                    self.presence.lock().unwrap().last = Some((moonlet_core::browser::Client::Member(worker.clone()), now));
                    self.hand_to_mac(&worker);
                } else if let Some(device) = conn.phone.as_deref() {
                    if !self.is_phone(device) {
                        return Err(RpcError::new("forbidden", "a paired Mac says where the user is through its own daemon"));
                    }
                    self.presence.lock().unwrap().last = Some((moonlet_core::browser::Client::Phone(device.to_string()), now));
                } else if !conn.app {
                    // Any local process may say it is the app; only the app
                    // has its credential (X75).
                    return Err(RpcError::new("forbidden", "only the app says where the user is"));
                } else {
                    self.app_active(now);
                }
                ok(true)
            }
            m::BROWSER_ROUTE => {
                // A member's terminal or agent opened a URL (X75).
                let refused = || RpcError::new("forbidden", "only a member of the account opens URLs here");
                if conn.client != crate::link::WORKER_CLIENT || conn.cloud.load(std::sync::atomic::Ordering::Relaxed) {
                    return Err(refused());
                }
                let worker = self.workers.worker_on(conn.id).ok_or_else(refused)?;
                let r: m::BrowserRoute = params(p)?;
                moonlet_core::browser::check_url(&r.url).map_err(|e| RpcError::new("invalid_params", e.to_string()))?;
                // Named as this host knows it, never as it calls itself.
                let from = self.sessions.member_names().remove(&worker).unwrap_or_else(|| worker.clone());
                // Nobody said where they are yet: it waits here with Open.
                let unknown = self.presence.lock().unwrap().last.is_none();
                self.show_where_the_user_is(m::BrowserShow {
                    url: r.url,
                    from,
                    session: r.session,
                    session_name: r.session_name,
                    forward: r.forward,
                    forward_key: r.forward_key,
                    to: None,
                    device: None,
                    waiting: unknown,
                    member: Some(worker),
                    port_taken: false,
                    code: r.code,
                })
                .await;
                ok(true)
            }
            m::BROWSER_PENDING => {
                // This Mac's own app takes what came while it was away (X75).
                if !conn.app || conn.client != APP_CLIENT {
                    return Err(RpcError::new("forbidden", "only this Mac's app shows its sign-ins"));
                }
                ok(self.waiting_shows.lock().unwrap().take(wall_ms()))
            }
            m::TUNNEL_OPEN => {
                // The browser came back to a forwarded port on a member's
                // Mac (X75): for this host's own sign-in, or passed on to
                // the member whose it is.
                let refused = || RpcError::new("forbidden", "only a member of the account forwards sign-ins");
                if conn.client != crate::link::WORKER_CLIENT || conn.cloud.load(std::sync::atomic::Ordering::Relaxed) {
                    return Err(refused());
                }
                self.workers.worker_on(conn.id).ok_or_else(refused)?;
                let r: m::TunnelOpen = params(p)?;
                if r.member == self.link.info().worker.id {
                    return ok(self.tunnel_here(r).await?);
                }
                let to = self.workers.conn(&r.member).ok_or_else(|| RpcError::new("gone", "that member is away"))?;
                let answer = to.request(m::TUNNEL_OPEN, serde_json::to_value(&r).map_err(internal)?, std::time::Duration::from_secs(20)).await?;
                ok(answer)
            }
            m::SIGNINS_LIST => ok(self.sessions.sign_ins()),
            m::SIGNINS_SET => {
                // They run on every member: only this Mac's app changes them.
                app_only(conn, "sign-ins")?;
                let r: m::SignInsSet = params(p)?;
                self.sessions.set_sign_ins(&r.entries).map_err(|e| RpcError::new("invalid_params", format!("{e:#}")))?;
                ok(true)
            }
            m::SIGNINS_APPROVE => {
                app_only(conn, "sign-ins")?;
                let r: m::SignInApprove = params(p)?;
                let entry = self.sign_in_entry(&r.entry)?;
                // Only the commands the user saw: an entry changed meanwhile,
                // here or on another member, is shown again first.
                if entry.login != r.login || entry.check != r.check {
                    return Err(RpcError::new("changed", "this sign-in's commands changed: look at them again"));
                }
                self.approvals.approve(&entry).map_err(internal)?;
                ok(true)
            }
            m::SIGNINS_CHECK => {
                app_only(conn, "sign-ins")?;
                let r: m::SignInRef = params(p)?;
                ok(self.sign_ins_checked(&r.entry).await?)
            }
            m::SIGNINS_RUN => {
                app_only(conn, "sign-ins")?;
                let r: m::SignInsRun = params(p)?;
                self.sign_in_entry(&r.entry)?;
                use std::sync::atomic::Ordering;
                if self.signing_in.swap(true, Ordering::SeqCst) {
                    return Err(RpcError::new("busy", "a sign-in on every member is running: wait until it ends"));
                }
                // One after the other, so each browser opens in turn.
                let d = self.clone();
                tokio::spawn(async move {
                    struct Done(Arc<std::sync::atomic::AtomicBool>);
                    impl Drop for Done {
                        fn drop(&mut self) {
                            self.0.store(false, Ordering::SeqCst);
                        }
                    }
                    let _done = Done(d.signing_in.clone());
                    for member in r.members {
                        if let Err(e) = d.sign_in_on(&member, &r.entry).await {
                            tracing::info!(%member, "cannot sign in there: {}", e.message);
                        }
                    }
                });
                ok(true)
            }
            m::SIGNINS_HERE => {
                // Between members, through the central host (X75).
                let refused = || RpcError::new("forbidden", "only a member of the account asks this");
                if conn.client != crate::link::WORKER_CLIENT || conn.cloud.load(std::sync::atomic::Ordering::Relaxed) {
                    return Err(refused());
                }
                let worker = self.workers.worker_on(conn.id).ok_or_else(refused)?;
                let r: m::SignInsHere = params(p)?;
                ok(self.sign_ins_relayed(&worker, r).await?)
            }
            m::BROWSER_RETRY => {
                app_only(conn, "sign-ins")?;
                let r: m::BrowserRetry = params(p)?;
                let show = self.taken.take(&r.url, std::time::Instant::now()).ok_or_else(|| RpcError::new("not_found", "no sign-in waits for that"))?;
                self.present(show).await;
                ok(true)
            }
            m::BROWSER_OPEN => {
                // From this Mac's own terminals and agents, through the CLI
                // (X75).
                if conn.phone.is_some() || conn.client == crate::link::WORKER_CLIENT {
                    return Err(RpcError::new("forbidden", "only this Mac's terminals open URLs here"));
                }
                let r: m::BrowserOpen = params(p)?;
                moonlet_core::browser::check_url(&r.url).map_err(|e| RpcError::new("invalid_params", e.to_string()))?;
                self.open_url(r, conn.peer_pid).await?;
                ok(true)
            }
            m::SESSION_COPIED_FILES => {
                let r: m::SessionCopiedFiles = params(p)?;
                // This Mac's own session, or its live copy of the central
                // host's.
                let (path, identity) = match self.sessions.session(&r.session) {
                    Ok(s) if s.owner.is_none() => {
                        let identity = self.sessions.list_projects().into_iter().find(|p| p.id == s.project_id).map(|p| p.identity);
                        (std::path::PathBuf::from(s.path), identity)
                    }
                    _ => {
                        let (_, path, identity) = self
                            .sync
                            .live_copies()
                            .into_iter()
                            .find(|(id, _, _)| *id == r.session)
                            .ok_or_else(|| RpcError::new("not_found", "no such session here"))?;
                        (path, identity)
                    }
                };
                let patterns = self.copied_patterns(identity.as_ref());
                let m = moonlet_core::copied_files::in_worktree(&path, &patterns).await.map_err(internal)?;
                ok(m::CopiedFilesStatus {
                    files: m.files.into_iter().map(|(p, _)| p).collect(),
                    skipped: m.skipped.into_iter().map(|(path, reason)| m::SkippedFile { path, reason }).collect(),
                })
            }
            m::FILES_CHECKOUT => {
                // Only a linked Mac's daemon, as for `session.files` (X74).
                let refused = || RpcError::new("forbidden", "only a member of the account keeps its checkouts in step");
                let device = conn.phone.as_deref().ok_or_else(refused)?;
                let mac = self.mobile.kind_of(device) == Some(m::DeviceKind::Desktop);
                let cloud = conn.cloud.load(std::sync::atomic::Ordering::Relaxed);
                let worker = self.workers.worker_on(conn.id).filter(|_| mac && !cloud).ok_or_else(refused)?;
                if !self.sessions.has_account() {
                    return Err(RpcError::new("no_account", "this host shares no account"));
                }
                let r: m::FilesCheckout = params(p)?;
                let project = self
                    .sessions
                    .list_projects()
                    .into_iter()
                    .find(|p| moonlet_core::identity::same_project(&p.identity, &r.identity))
                    .ok_or_else(|| RpcError::new("no_project", "this host has no checkout of that project"))?;
                let me = self.link.info().worker.id;
                let patterns = self.copied_patterns(Some(&project.identity));
                let answer = self
                    .checkouts
                    .take(&worker, &me, r, &project.name, Path::new(&project.path), &patterns)
                    .await
                    .map_err(|e| RpcError::new("invalid_params", format!("{e:#}")))?;
                ok(answer)
            }
            m::DESIGN_OFFER | m::DESIGN_FETCH => {
                // Only a linked Mac's daemon, as for `account.sync` (X71).
                let refused = || RpcError::new("forbidden", "only a member of the account keeps design copies");
                let device = conn.phone.as_deref().ok_or_else(refused)?;
                let mac = self.mobile.kind_of(device) == Some(m::DeviceKind::Desktop);
                let cloud = conn.cloud.load(std::sync::atomic::Ordering::Relaxed);
                if !mac || cloud || self.workers.worker_on(conn.id).is_none() {
                    return Err(refused());
                }
                // A linked Mac is a member of this host's account (X68), and
                // a host sharing none keeps no copies.
                if !self.sessions.has_account() {
                    return Err(RpcError::new("no_account", "this host shares no account"));
                }
                if method == m::DESIGN_OFFER {
                    let r: m::DesignOffer = params(p)?;
                    let pack = match r.pack {
                        Some(t) => Some(conn.take_pack(t).ok_or_else(|| RpcError::new("invalid_params", "the pack did not arrive"))?),
                        None => None,
                    };
                    ok(self.copies.offered(&r.tree, pack).await?)
                } else {
                    let r: m::DesignFetch = params(p)?;
                    let pack = self.copies.pack_for(&r.tree, &r.have).await?;
                    let pack = if pack.is_empty() { None } else { Some(conn.send_pack(&pack)?) };
                    ok(m::DesignFetched { pack })
                }
            }
            m::FOLDER_OFFER | m::FOLDER_PUT | m::FOLDER_FETCH | m::FOLDER_DAYS | m::FOLDER_DAY => self.handle_folder(conn, method, p).await,
            method if method.starts_with("design.") => self.handle_design(conn, method, p).await,
            m::REPO_GH_STATUS => ok(moonlet_core::repo_clone::gh_status().await),
            m::REPO_LOOKUP => {
                let r: m::RepoRef = params(p)?;
                let found = match &r.origin {
                    Some(origin) => moonlet_core::repo_clone::lookup_origin(origin).await,
                    None => moonlet_core::repo_clone::lookup(&r.repo, r.ssh.as_deref()).await,
                };
                ok(found.map_err(internal)?)
            }
            m::REPO_LIST => {
                let projects = self.sessions.list_projects();
                let folders: Vec<String> = projects.iter().map(|p| p.path.clone()).collect();
                let sections = self.sessions.list_sections();
                let held: Vec<moonlet_core::repo_clone::RepoProject> = moonlet_core::repo_clone::folder_repos(&folders)
                    .await
                    .into_iter()
                    .filter_map(|(repo, path)| {
                        let id = &projects.iter().find(|p| p.path == path)?.id;
                        let sections = sections.iter().filter(|s| s.project_ids.contains(id)).map(|s| s.id.clone()).collect();
                        Some(moonlet_core::repo_clone::RepoProject { repo, path, sections })
                    })
                    .collect();
                ok(moonlet_core::repo_clone::user_repos(&held).await.map_err(internal)?)
            }
            m::REPO_CLONE_TARGET => {
                let r: m::RepoCloneTarget = params(p)?;
                let target = match &r.origin {
                    Some(origin) => {
                        moonlet_core::repo_clone::Origin::parse(origin).map_err(internal)?;
                        let root = moonlet_core::repo_clone::checked_root(r.root.as_deref().unwrap_or_default()).map_err(internal)?;
                        let want = moonlet_proto::types::ProjectIdentity { origin: Some(origin.clone()), root: Some(root.to_string()) };
                        moonlet_core::repo_clone::origin_clone_target(&want, &r.parent, &r.name).await
                    }
                    None => moonlet_core::repo_clone::clone_target(&r.repo, &r.parent, &r.name).await,
                };
                ok(target.map_err(internal)?)
            }
            m::REPO_CLONE => ok(self.clones.start(params(p)?).map_err(internal)?),
            m::REPO_CLONE_CANCEL => {
                let r: m::IdRef = params(p)?;
                self.clones.cancel(&r.id).map_err(internal)?;
                ok(true)
            }
            m::LINK_GET => ok(self.link.info()),
            // A phone or an agent's CLI could otherwise point this Mac's link
            // at a host of its choosing. A paired Mac may, as it can already
            // run commands here (X61), but never hands over a token.
            m::LINK_SET => {
                // Checked before the params are read, so a phone learns
                // nothing from them, and again on what was read: serde also
                // takes the params as an array, which has no "central" key.
                self.link_managers_only(conn, false)?;
                let r: m::LinkSet = params(p)?;
                self.link_managers_only(conn, r.central.is_some())?;
                let settings = r.worker.as_ref().is_some_and(|w| w.enabled.is_some() || w.slots.is_some());
                let info = self.link.set(r, &crate::mobile::own_range_addresses())?;
                if settings {
                    self.worker_settings_changed();
                }
                ok(info)
            }
            m::LINK_RETRY => {
                self.link_managers_only(conn, false)?;
                self.link.retry();
                ok(self.link.info())
            }
            m::LINK_JOIN => {
                // `moonletd join` on a fresh cloud machine (X63).
                app_only(conn, "the link")?;
                let r: m::LinkJoin = params(p)?;
                ok(self.link.join(r, &crate::mobile::own_range_addresses()).await?)
            }
            m::LINK_PAIR => {
                self.link_managers_only(conn, false)?;
                let r: m::LinkPair = params(p)?;
                ok(self.link.pair(r, &crate::mobile::own_range_addresses()).await?)
            }
            m::HEAVY_GET => {
                let r: m::HeavyGet = params(p)?;
                ok(self.heavy.get(&r.project)?)
            }
            m::HEAVY_SET => {
                let r: m::HeavySet = params(p)?;
                ok(self.heavy.set(&r.project, &r.heavy)?)
            }
            // An agent could otherwise approve the commands it adds (X62).
            // The team's wiki between the Macs (X142 9b): the moonlet app's
            // alone, never a cloud machine's.
            m::TEAM_SET_FILES | m::TEAM_PURGE_FOLDER => {
                self.app_or_paired_mac(conn, "the team's files")?;
                if conn.cloud.load(std::sync::atomic::Ordering::Relaxed) {
                    return Err(RpcError::new("forbidden", "only the moonlet app manages the team's files"));
                }
                let sessions = self.sessions.clone();
                if method == m::TEAM_SET_FILES {
                    let r: m::TeamSetFiles = params(p)?;
                    blocking(move || sessions.set_team_files(&r.workspace, r.enabled)).await?;
                } else {
                    let r: m::TeamPurgeFolder = params(p)?;
                    let Some(mut clock) = self.sessions.clock_fork() else {
                        return Err(RpcError::new("no_account", "this host shares no account"));
                    };
                    let through = clock.stamp_now(now_ms());
                    self.sessions.clock_join(&clock);
                    blocking(move || {
                        // Refuses a workspace this host does not have.
                        sessions.wiki_shared(&r.workspace)?;
                        sessions.purge_folder(r.kind.as_deref().unwrap_or(WIKI.name), &r.workspace, r.path.as_deref(), through)
                    })
                    .await?;
                }
                // A round takes it in at once.
                self.wiki_kick.notify_one();
                ok(true)
            }
            // Whether a workspace's team is the same on every host (X127):
            // the moonlet app's alone, never a cloud machine's.
            m::TEAM_SET_SYNC => {
                self.app_or_paired_mac(conn, "team sync")?;
                if conn.cloud.load(std::sync::atomic::Ordering::Relaxed) {
                    return Err(RpcError::new("forbidden", "only the moonlet app turns team sync on or off"));
                }
                let r: m::TeamSetSync = params(p)?;
                let sessions = self.sessions.clone();
                blocking(move || sessions.set_team_sync(&r.workspace, r.enabled)).await?;
                ok(true)
            }
            // Where a teammate runs (X127): the central host's, at the
            // user's choice in the moonlet app, never a cloud machine's.
            m::TEAM_MOVE_HOME => {
                self.app_or_paired_mac(conn, "where a teammate runs")?;
                if conn.cloud.load(std::sync::atomic::Ordering::Relaxed) {
                    return Err(RpcError::new("forbidden", "only the moonlet app moves a teammate's home"));
                }
                let r: m::TeamMoveHome = params(p)?;
                if conn.phone.as_deref().and_then(|d| self.mobile.mac_of(d)).is_some_and(|mac| mac != r.to) {
                    return Err(RpcError::new("forbidden", "another Mac's app gives a teammate a home on that Mac alone"));
                }
                let old = self.sessions.team_on_log().teammates.into_iter().find(|t| t.id == r.teammate).and_then(|t| t.home);
                let sessions = self.sessions.clone();
                let teammate = blocking(move || sessions.move_teammate_home(&r.teammate, &r.to, r.epoch)).await?;
                ok(m::TeamMoved { note: self.old_home_offline(old.as_deref(), &teammate), teammate })
            }
            // What a teammate may reach on its new home (X127): the word
            // of the user on that Mac, so its own app alone.
            m::TEAM_CONFIRM_HOME => {
                app_only(conn, "what a teammate may reach on this Mac")?;
                let r: m::TeamConfirmHome = params(p)?;
                let sessions = self.sessions.clone();
                ok(blocking(move || sessions.confirm_teammate_home(&r.id, r.epoch, &r.access)).await?)
            }
            m::HEAVY_APPROVE => {
                self.app_or_paired_mac(conn, "heavy commands")?;
                let r: m::HeavyApprove = params(p)?;
                match (&r.project, &r.identity) {
                    (Some(_), _) => ok(self.heavy.approve(r)?),
                    // On a worker: a project of its central host (X62).
                    (None, Some(identity)) => {
                        let approval = m::HeavyApproval {
                            commands: crate::heavy::sorted(&r.commands),
                            env: crate::heavy::sorted(&r.env),
                        };
                        // Only this worker's own, which a worker from
                        // before X89 runs by; the account's approval is the
                        // project page's, checked against its config (X89).
                        self.sync.approve_heavy(identity, approval)?;
                        // Its central host no longer says it has not approved.
                        self.link.register_again();
                        ok(true)
                    }
                    (None, None) => Err(RpcError::new("invalid_params", "give project or identity")),
                }
            }
            m::EXEC_RUN => {
                let r: m::ExecRun = params(p)?;
                let checked = self
                    .heavy
                    .check_run(&r.session, &r.argv, &r.cwd, &r.env)
                    .map_err(crate::exec::refused)?;
                let mut env = self.terminals.base_env().clone();
                env.extend(checked.env.clone());
                env.insert("MOONLET_ROUTED".into(), "1".into());
                env.insert("MOONLET_SESSION".into(), r.session.clone());
                let me = self.link.info().worker;
                let session = self.sessions.session(&r.session).ok();
                let plan = crate::exec::Plan {
                    session: r.session,
                    worktree: checked.worktree.display().to_string(),
                    project: checked.project.clone(),
                    project_id: session.as_ref().map(|s| s.project_id.clone()).unwrap_or_default(),
                    session_name: session.as_ref().map(|s| s.name.clone()).unwrap_or_default(),
                    cloud: session.as_ref().is_some_and(|s| s.cloud),
                    tool_use_id: r.tool_use_id.clone(),
                    // A line's host wins over the session's; `any` names
                    // none, as a line without one (X144).
                    on: r
                        .on
                        .clone()
                        .filter(|v| moonlet_core::heavy::chosen_host(v).is_some())
                        .or_else(|| session.as_ref().and_then(|s| s.heavy_host.clone())),
                    argv: r.argv.clone(),
                    cwd_rel: checked.cwd_rel,
                    env: checked.env,
                    local: crate::exec::Command { argv: r.argv, cwd: checked.cwd, env },
                    os: checked.os,
                    outputs: checked.outputs,
                    setup: checked.setup,
                    setup_inputs: checked.setup_inputs,
                    rerun: checked.rerun,
                    identity: session
                        .as_ref()
                        .and_then(|s| self.sessions.list_projects().into_iter().find(|p| p.id == s.project_id))
                        .map(|p| p.identity),
                    host: me.name,
                    host_id: me.id,
                    slots: me.slots,
                };
                ok(self.runs.start(conn.clone(), plan, self.workers.clone(), self.sync.clone()))
            }
            m::CLOUD_GET => ok(self.reached(self.cloud.info(self.machines.provider_infos()))),
            m::CLOUD_TYPES => {
                let r: m::CloudTypes = params(p)?;
                ok(self.machines.types(&r.provider, &r.location).await?)
            }
            m::CLOUD_LOCATIONS => {
                let r: m::CloudProvider = params(p)?;
                ok(self.machines.locations(&r.provider).await?)
            }
            m::CLOUD_IMAGES => {
                let r: m::CloudProvider = params(p)?;
                ok(self.machines.images(&r.provider).await?)
            }
            m::CLOUD_MACHINES => ok(self.machines.list()),
            // Agents may start and remove machines: the limits bound them.
            m::CLOUD_UP => {
                let r: m::CloudUp = params(p)?;
                ok(self.machines.up(&r.project, r.session)?)
            }
            m::CLOUD_DOWN => {
                let r: m::CloudDown = params(p)?;
                ok(self.machines.down(&r.machine)?)
            }
            m::WORKER_STEP => {
                let machine = conn.phone.as_deref().and_then(|d| self.machines.machine_of(d));
                let Some(machine) = machine else {
                    return Err(RpcError::new("forbidden", "only a cloud machine reports its steps"));
                };
                let r: m::WorkerStep = params(p)?;
                self.machines.step(&machine, r);
                ok(true)
            }
            // It uses the OAuth client's secret: as cloud.set.
            m::CLOUD_CHECK => {
                self.app_or_paired_mac(conn, "cloud workers")?;
                ok(self.machines.check_tailscale().await?)
            }
            m::CLOUD_SET => {
                // Tokens and limits: never an agent's CLI nor a phone.
                self.app_or_paired_mac(conn, "cloud workers")?;
                let r: m::CloudSet = params(p)?;
                // Projects turned off and providers removed: their machines go.
                let off: Vec<String> = r
                    .projects
                    .iter()
                    .flatten()
                    .filter(|(_, p)| p.is_none())
                    .map(|(k, _)| k.clone())
                    .collect();
                let gone: Vec<String> = r
                    .providers
                    .iter()
                    .flatten()
                    .filter(|(_, p)| p.is_none())
                    .map(|(k, _)| k.clone())
                    .collect();
                let machines = self.machines.clone();
                let info = self.cloud.set(r, self.machines.provider_infos(), &|p| machines.has_machines(p))?;
                for key in off {
                    self.machines.project_off(&key);
                }
                for provider in gone {
                    self.machines.provider_off(&provider);
                }
                ok(self.reached(info))
            }
            m::EXEC_SETUPS => {
                self.app_or_paired_phone(conn)?;
                let r: m::ExecSetups = serde_json::from_value(p).unwrap_or_default();
                ok(self.sync.run_setups(r.all))
            }
            m::EXEC_ANSWER_SETUP => {
                // The user answers in this Mac's app (the phone app does not
                // send it), and the approval is this member's, which its
                // central host makes its own (X60).
                self.app_or_paired_phone(conn)?;
                app_only(conn, "setups")?;
                let r: m::ExecAnswerSetup = params(p)?;
                ok(self.sync.answer_setup(&r.id, &r.command, r.run)?)
            }
            m::EXEC_STATUS => {
                jobs_reader(conn)?;
                let me = self.link.info().worker;
                let host = m::ExecHost {
                    name: me.name,
                    os: crate::link::os().into(),
                    cores: std::thread::available_parallelism().map_or(1, |n| n.get() as u32),
                    load: crate::link::load(),
                    slots: me.slots,
                    used: 0,
                };
                ok(self.runs.status(host))
            }
            m::EXEC_CANCEL => {
                let r: m::ExecCancel = params(p)?;
                // A member stops a command this central host runs for it
                // (X89), over the tailnet.
                if tailnet_worker(conn) {
                    return ok(self.runs.cancel_here(conn.id, r.run));
                }
                ok(self.runs.cancel(conn.id, r.run).await)
            }
            // A routing call from one member to another (X89).
            m::PEER_CALL => {
                Self::before_x89(method)?;
                // A member, or a cloud machine calling back the member whose
                // command it runs (X89).
                let cloud = conn.cloud.load(std::sync::atomic::Ordering::Relaxed);
                let from = if cloud && conn.client == crate::link::WORKER_CLIENT {
                    // Not once its machine is being removed (X63).
                    conn.phone
                        .as_deref()
                        .and_then(|d| self.machines.machine_of(d))
                        .ok_or_else(|| RpcError::new("forbidden", "this machine is being removed"))?;
                    self.workers
                        .worker_on(conn.id)
                        .ok_or_else(|| RpcError::new("forbidden", "only a member routes commands here"))?
                } else {
                    self.member_on(conn)?.0
                };
                let mut r: m::PeerCall = params(p)?;
                // A cloud machine runs what its central host passes on
                // without an approval of its own (X63): the central host
                // checks a member's command against the account's approval
                // of the machine's project, and gives its own setup (X89).
                if let Some(to) = r.to.as_deref()
                    && let Some(key) = self.machines.key_of_worker(to)
                {
                    let project = self
                        .sessions
                        .list_projects()
                        .into_iter()
                        .find(|p| crate::heavy::key(&p.identity).as_deref() == Some(key.as_str()))
                        .ok_or_else(|| RpcError::new("forbidden", "this host does not have the machine's project"))?;
                    match r.method.as_str() {
                        m::EXEC_START => {
                            let start: m::ExecStart = serde_json::from_value(r.params.clone())
                                .map_err(|e| RpcError::new("invalid_params", e.to_string()))?;
                            let approved = self.heavy.approval(&project.identity).map_err(internal)?;
                            if !crate::heavy::runs_approved(&start.argv, &start.env, approved.as_ref()) {
                                return Err(RpcError::new("not_approved", "not an approved heavy command of the machine's project"));
                            }
                        }
                        m::EXEC_PREPARE => {
                            let config = moonlet_core::project_config::load(Path::new(&project.path), project.base_branch.clone());
                            r.params["setup"] = config
                                .config
                                .setup
                                .filter(|c| !c.trim().is_empty())
                                .map_or(Value::Null, Value::from);
                            // And the files that setup reads, from the same file.
                            r.params["setup_inputs"] = config.config.setup_inputs.map_or(Value::Null, Value::from);
                        }
                        _ => {}
                    }
                }
                ok(self.relay.call(&self.workers, &self.machines, conn, from, cloud, r).await?)
            }
            // The members a member may route a command to through this
            // central host: those that take other hosts' commands (X89).
            m::WORKER_PEERS => {
                Self::before_x89(method)?;
                let (member, _) = self.member_on(conn)?;
                let r: m::WorkerPeers = params(p).unwrap_or_default();
                let status = |w: m::WorkerInfo, cloud: bool| m::WorkerStatus {
                    id: w.worker.id,
                    name: w.worker.name,
                    heavy: true,
                    os: w.worker.os,
                    cores: w.worker.cores,
                    load: w.load.unwrap_or(0.0),
                    slots: w.worker.slots,
                    used: w.used.unwrap_or(0),
                    rtt_ms: w.rtt_ms,
                    cloud,
                };
                let not_cloud = |id: &str| {
                    self.workers
                        .conn(id)
                        .is_some_and(|c| !c.cloud.load(std::sync::atomic::Ordering::Relaxed))
                };
                let mut peers: Vec<m::WorkerStatus> = self
                    .workers
                    .list()
                    .into_iter()
                    .filter(|w| w.worker.id != member && w.worker.heavy && w.worker.peer && not_cloud(&w.worker.id))
                    .map(|w| status(w, false))
                    .collect();
                // The project's ready cloud machines, under its own rules
                // (X63), for a member's session as for this host's own.
                if let Some(project) = r.identity.as_ref().and_then(|i| self.machines.project_with(i)) {
                    let ready = self.machines.workers_for(&project);
                    peers.extend(
                        self.workers
                            .list()
                            .into_iter()
                            .filter(|w| ready.contains(&w.worker.id))
                            .map(|w| status(w, true)),
                    );
                }
                ok(peers)
            }
            // A member's command found no free machine: the project's
            // cloud machine starts when its overflow is on (X89, X63).
            m::CLOUD_OVERFLOW => {
                self.member_on(conn)?;
                let r: m::CloudOverflow = params(p)?;
                let project = self.machines.project_with(&r.identity);
                if r.asked {
                    // The member's session asked for the cloud (X63's
                    // composer checkbox): the machine on its way, or a new one.
                    let project = project.ok_or_else(|| RpcError::new("not_found", "this host does not have the project"))?;
                    let (id, name) = self.machines.for_member(&project)?;
                    return ok(serde_json::json!({ "id": id, "name": name }));
                }
                if let Some(project) = project {
                    self.machines.overflow(&project);
                }
                ok(true)
            }
            // A member asks whether this central host takes its heavy
            // commands, then has it run one in a routing copy of its
            // session (X89).
            m::WORKER_STATUS => {
                Self::before_x89(method)?;
                self.member_on(conn)?;
                ok(self.runs.status_for_members(&self.link.info().worker))
            }
            m::EXEC_PREPARE => {
                let member = self.member_on(conn)?;
                if !self.link.info().worker.enabled {
                    return Err(RpcError::new("not_approved", "heavy commands are off here"));
                }
                let r: m::ExecPrepare = params(p)?;
                ok(self.sync.prepare_run(r.session, Some(member), r.setup, r.setup_inputs, r.fence).await?)
            }
            // A member archived the session: its routing copy here goes
            // (X89).
            m::SYNC_CLOSING if conn.client == crate::link::WORKER_CLIENT => {
                let (member, _) = self.member_on(conn)?;
                let r: m::SyncClosing = params(p)?;
                if self.sync.copy_member(&r.copy).as_deref() != Some(member.as_str()) {
                    return Err(RpcError::new("not_found", "no such routing copy"));
                }
                ok(self.sync.closing(r).await?)
            }
            m::EXEC_START | m::SYNC_UPDATE => {
                let (member, _) = self.member_on(conn)?;
                let me = self.link.info().worker;
                if !me.enabled {
                    return Err(RpcError::new("not_approved", "heavy commands are off here"));
                }
                let copy = p["copy"].as_str().unwrap_or_default().to_string();
                // Only a routing copy this member's commands run in.
                if self.sync.copy_member(&copy).as_deref() != Some(member.as_str()) {
                    return Err(RpcError::new("not_found", "no such routing copy"));
                }
                if method == m::EXEC_START {
                    let r: m::ExecStart = params(p)?;
                    let peer = crate::peer::Peer::Conn(conn.clone());
                    return ok(self.runs.clone().start_here(r, self.sync.clone(), peer, me.slots, false).await?);
                }
                let r: m::SyncUpdate = params(p)?;
                let pack = match r.pack {
                    Some(t) => Some(conn.take_pack(t).ok_or_else(|| RpcError::new("invalid_params", "the pack did not arrive"))?),
                    None => None,
                };
                ok(self.sync.update(r, pack).await?)
            }
            // A worker's run ended: its changes come into the session
            // before `moonlet exec` hears the exit status (X62).
            m::EXEC_DONE => {
                if conn.client != crate::link::WORKER_CLIENT || conn.phone.is_none() {
                    return Err(RpcError::new("forbidden", "only a worker ends a run"));
                }
                let r: m::ExecDone = params(p)?;
                let host = self.link.info().worker.name;
                ok(self.runs.take_done(&self.sync, &crate::peer::Peer::Conn(conn.clone()), r, &host).await?)
            }
            m::JOB_LIST => {
                jobs_reader(conn)?;
                let r: m::JobList = params(p)?;
                ok(self.jobs.list(&r.session))
            }
            m::JOB_STAYED => {
                jobs_reader(conn)?;
                let r: m::JobList = params(p)?;
                ok(self.jobs.stayed_list(&r.session))
            }
            m::JOB_OUTPUT => {
                jobs_reader(conn)?;
                let r: m::JobOutputGet = params(p)?;
                ok(self.jobs.read(&r.job, r.from).ok_or_else(|| RpcError::new("not_found", "no such job"))?)
            }
            m::JOB_STOP => {
                jobs_reader(conn)?;
                let r: m::JobRef = params(p)?;
                ok(self.runs.stop_job(&r.job).await)
            }
            m::JOB_STOP_ALL => {
                jobs_reader(conn)?;
                let r: m::JobList = params(p)?;
                ok(self.runs.stop_session(&r.session).await)
            }
            // A job waits for a machine only once cloud workers come (X63).
            m::JOB_RUN_HERE => {
                jobs_reader(conn)?;
                let r: m::JobRef = params(p)?;
                ok(self.runs.run_here(&r.job)?)
            }
            m::JOB_RUN_ON => {
                jobs_reader(conn)?;
                let r: m::JobRunOn = params(p)?;
                ok(self.runs.run_on(&r.job, &r.host)?)
            }
            m::SESSION_SET_HEAVY_HOST => {
                jobs_reader(conn)?;
                let r: m::SessionSetHeavyHost = params(p)?;
                self.sessions
                    .set_heavy_host(&r.session, r.host)
                    .map_err(|e| RpcError::new("not_found", format!("{e:#}")))?;
                ok(true)
            }
            m::EXEC_ROUTE => {
                let r: m::ExecRoute = params(p)?;
                let (routed, stayed) = self.heavy.route(&r);
                if let Some(s) = stayed {
                    self.jobs.stayed(s);
                }
                ok(routed)
            }
            // A paired Mac's daemon trades the token it links with for one
            // that is only a worker link.
            m::WORKER_CREDENTIAL => {
                // Tests only: a central host from before worker links.
                if test_skips("MOONLET_TEST_BEFORE_WORKER_LINKS") {
                    return Err(RpcError::new("unknown_method", format!("unknown method {method}")));
                }
                let refused = || RpcError::new("forbidden", "only a paired Mac's daemon asks for a worker link");
                let device = conn.phone.as_deref().ok_or_else(refused)?;
                if conn.cloud.load(Ordering::Relaxed) {
                    return Err(refused());
                }
                let r: m::WorkerCredential = params(p)?;
                let (token, gone) = self.mobile.worker_credential(device, r.replace, r.worker)?;
                // The ids the Mac's earlier links held stay the Mac's, for
                // its new link to take over.
                self.workers.hand_over(&gone, device);
                ok(m::WorkerCredentialGiven { token })
            }
            m::WORKER_LIST => ok(self.workers.list()),
            m::WORKER_SETTINGS => ok(self.worker_settings()),
            // Turning a host on lets it run other hosts' agents' commands:
            // never an agent's CLI nor a phone (X89).
            m::WORKER_SETTINGS_SET => {
                self.app_or_paired_mac(conn, "worker settings")?;
                let r: m::WorkerSettingsSet = params(p)?;
                if r.slots.is_some_and(|n| !(1..=64).contains(&n)) {
                    return Err(RpcError::new("invalid_params", "slots must be from 1 to 64"));
                }
                let link = self.link.info();
                // A member's daemon never changes another host's settings:
                // they count only from that host and the central host,
                // where the app sets them (X89).
                if r.worker != link.worker.id
                    && let Some(central) = link.central.as_ref().filter(|_| self.sessions.permissions_refereed())
                {
                    let name = self.sessions.member_names().remove(&r.worker).unwrap_or_else(|| r.worker.clone());
                    return Err(RpcError::new(
                        "forbidden",
                        format!("only the central host, {}, or {name} itself changes {name}'s worker settings", central.name),
                    ));
                }
                if r.worker == link.worker.id {
                    let req = m::LinkSet {
                        central: None,
                        worker: Some(m::LinkWorkerSet {
                            enabled: r.heavy,
                            slots: r.slots,
                            name: None,
                        }),
                    };
                    self.link.set(req, &[])?;
                } else {
                    if !self.sessions.member_names().contains_key(&r.worker) {
                        return Err(RpcError::new("not_found", format!("no member {}", r.worker)));
                    }
                    let set = moonlet_core::session::WorkerSettings {
                        heavy: r.heavy,
                        slots: r.slots,
                    };
                    self.sessions.set_worker_settings(&r.worker, set).map_err(internal)?;
                }
                self.worker_settings_changed();
                ok(true)
            }
            m::ACCOUNT_SYNC => {
                // Only a linked Mac's daemon: a paired Mac's connection that
                // registered as a worker, never a phone, nor an agent's CLI,
                // whatever client name they give (X68). Cloud machines never
                // get here (`CLOUD_METHODS`).
                let refused = || RpcError::new("forbidden", "only a member of the account syncs it");
                let device = conn.phone.as_deref().ok_or_else(refused)?;
                let mac = self.mobile.kind_of(device) == Some(m::DeviceKind::Desktop);
                let Some(worker) = self.workers.worker_on(conn.id).filter(|_| mac) else {
                    return Err(refused());
                };
                if !self.sessions.has_account() {
                    return Err(RpcError::new("no_account", "this host shares no account"));
                }
                let mut r: m::AccountSync = params(p)?;
                let now = moonlet_core::account::now_ms();
                if let Some(theirs) = r.now_ms {
                    self.link.member_clock(&worker, theirs, now);
                }
                // A central host's own changes from while its clock was
                // wrong, which its members refused, are stamped again by
                // its clock once it is right (X68): no member referees it.
                if self.link.info().central.is_none()
                    && let Err(e) = self.sessions.restamp_own(0, &[])
                {
                    tracing::warn!("cannot stamp this host's account changes again: {e:#}");
                }
                // A member sends the changes it made, whose logs are named
                // after its worker id: never another member's, whose numbers
                // it could otherwise take first. A central host that lost its
                // log has every member's work in its state already.
                // Names are read whole, `<worker id>.<6 letters or digits>`,
                // and no worker id this host's own logs ever had is one a
                // member may claim: they are no secret, as every version
                // names them.
                let sent = r.changes.len();
                let claims_this_host = self.claims_this_host(&worker);
                r.changes.retain(|c| !claims_this_host && log_owner(&c.stamp.member) == Some(worker.as_str()));
                if r.changes.len() < sent {
                    tracing::warn!(worker = %worker, "dropped {} account changes stamped as another member", sent - r.changes.len());
                }
                // The other members take what this host newly kept from
                // here; the one that sent them already has them.
                let taken = self.sessions.apply_account(r.changes);
                // A project's approval or copied files the member's app
                // made, or the default mode of a new session (X122), count
                // on the others once this host makes them its own; any other change of the member's to them counts on
                // that member alone (X89, X74).
                if !r.asks.is_empty() {
                    let made = self.sessions.take_over(&worker, &r.asks);
                    if made > 0 {
                        tracing::info!(worker = %worker, "took over {made} of a member's changes to a project's approval or copied files, or the default mode");
                    }
                }
                // A workspace another member removed or merged takes its boards along (X76).
                self.prune_boards();
                if !taken.is_empty() {
                    self.workers.send_to_members(Message::event(m::EV_ACCOUNT_CHANGED, m::AccountChanged { changes: taken }), Some(conn.id));
                }
                // A part at a time once all of it would not fit one frame:
                // a member from before pages takes the part and gets the
                // rest at its next exchanges.
                let (changes, more) = self.sessions.account_page(&r.version, m::ACCOUNT_PAGE_BYTES);
                ok(m::AccountSynced {
                    changes,
                    version: self.sessions.account_version(),
                    account: Some(self.link.account_info().account),
                    now_ms: Some(now),
                    more,
                })
            }
            m::ACCOUNT_GET => ok(self.link.account_info()),
            m::WORKER_SLEEP => {
                // A central host from before knows no such method (tests).
                if std::env::var_os("MOONLET_TEST_BEFORE_SLEEP_NOTICE").is_some() {
                    return Err(RpcError::new("forbidden", WORKER_LINK_ONLY));
                }
                // Only a member's daemon, for itself, on the link it is
                // linked on now; never a cloud machine, which owns no
                // session.
                let refused = || RpcError::new("forbidden", "only a member says it is going to sleep");
                let device = conn.phone.as_deref().ok_or_else(refused)?;
                if self.mobile.kind_of(device) != Some(m::DeviceKind::Desktop) || conn.cloud.load(std::sync::atomic::Ordering::Relaxed) {
                    return Err(refused());
                }
                let r: m::WorkerSleep = params(p)?;
                if !self.workers.said_sleep(conn.id, r.asleep) {
                    return Err(refused());
                }
                ok(true)
            }
            m::WORKER_REGISTER => {
                // Only a worker's daemon, over the tailnet with a paired
                // device's token, registers.
                let Some(device) = conn.phone.as_deref().filter(|_| conn.client == crate::link::WORKER_CLIENT) else {
                    return Err(RpcError::new("forbidden", "only a worker registers"));
                };
                // A Mac's daemon or a cloud machine: never a phone, which
                // could otherwise take a Mac's worker id first.
                match self.mobile.kind_of(device) {
                    None => return Err(RpcError::new("forbidden", "this Mac is no longer paired")),
                    Some(m::DeviceKind::Phone) => return Err(RpcError::new("forbidden", "only a Mac or a cloud machine registers")),
                    Some(_) => {}
                }
                let mut r: m::WorkerRegister = params(p)?;
                // A worker id of this host's own, now or before, is never
                // another Mac's: every gate that takes a linked worker
                // would take it for this host.
                // Tests only: links a worker under this host's own id, so the
                // gates behind it can be shown to refuse one.
                let skip = test_skips("MOONLET_TEST_REGISTER_OWN_ID");
                if !skip && self.claims_this_host(&r.id) {
                    return Err(RpcError::new("forbidden", "that worker id is this host's own"));
                }
                // Only a member of the account runs other members' commands:
                // never a cloud machine, whatever it says (X89).
                let cloud = conn.cloud.load(std::sync::atomic::Ordering::Relaxed)
                    || self.machines.machine_of(device).is_some()
                    || self.mobile.kind_of(device) != Some(m::DeviceKind::Desktop);
                if cloud {
                    r.peer = false;
                    r.synced_folders = false;
                }
                let id = r.id.clone();
                let mobile = self.mobile.clone();
                // A Mac's worker link takes over the worker ids its paired
                // token registered: they are the same Mac's.
                let mac = self.mobile.minted_by(device);
                // A Mac registers only the id its link was made for, or one
                // it holds already; a cloud machine the one its record keeps.
                // Tests only: a central host from before this rule, which
                // took any id first come.
                let first_come = test_skips("MOONLET_TEST_FIRST_COME") || test_skips("MOONLET_TEST_BEFORE_WORKER_LINKS");
                let bind = if first_come {
                    crate::workers::Bind::Any
                } else if let Some(machine) = self.machines.machine_of(device) {
                    // A cloud machine: the id its record keeps, once it has one.
                    self.machines.worker_of(&machine).map_or(crate::workers::Bind::Any, crate::workers::Bind::To)
                } else if self.mobile.kind_of(device) != Some(m::DeviceKind::Desktop) {
                    crate::workers::Bind::Any
                } else {
                    self.mobile.link_made_for(device).map_or_else(|| crate::workers::Bind::Held(mac.clone()), crate::workers::Bind::To)
                };
                self.workers
                    .register(conn.clone(), device, r, bind, |owner| mobile.holds_ids_of(owner) && mac.as_deref() != Some(owner))?;
                self.sync.worker_linked(&id);
                if let Some(machine) = self.machines.machine_of(device) {
                    self.machines.registered(&machine, &id);
                }
                // It may have approved meanwhile: the next run asks again.
                self.runs.forget_not_approved(&id);
                // This host keeps synced folders for a member's Mac (X142 6c).
                ok(serde_json::json!({ "synced_folders": !cloud }))
            }
            // A copy clones and writes on this Mac: only its app starts one
            // (X60). Anyone may list them.
            m::SYNC_START => {
                app_only(conn, "sync")?;
                let r: m::SyncStart = params(p)?;
                ok(self.sync.start(r.session)?)
            }
            m::SYNC_LIST => ok(self.sync.list()),
            m::SYNC_PROJECT_GET => {
                let r: m::SyncProject = params(p)?;
                ok(self.sync.project_get(&r.identity))
            }
            m::SYNC_DECLINE => {
                app_only(conn, "sync")?;
                let r: m::SyncStart = params(p)?;
                self.sync.decline(r.session);
                ok(true)
            }
            m::SYNC_PROJECT_SET => {
                // Like the link itself: from this Mac's app only.
                app_only(conn, "sync")?;
                let r: m::SyncProjectSet = params(p)?;
                ok(self.sync.project_set(&r.identity, r.keep_new)?)
            }
            m::SYNC_RUN_SETUP | m::SYNC_SKIP_SETUP => {
                // The user approves what runs on this Mac: from its app or
                // a paired phone, not a paired Mac, nor an agent through
                // the CLI.
                self.app_or_paired_phone(conn)?;
                if method == m::SYNC_RUN_SETUP {
                    let r: m::SyncRunSetup = params(p)?;
                    ok(self.sync.run_setup(&r.copy, &r.command).await?)
                } else {
                    let r: m::CopyRef = params(p)?;
                    ok(self.sync.skip_setup(&r.copy)?)
                }
            }
            m::SYNC_RETRY => {
                app_only(conn, "sync")?;
                let r: m::CopyRef = params(p)?;
                ok(self.sync.retry(&r.copy)?)
            }
            m::SYNC_RESOLVE => {
                app_only(conn, "sync")?;
                let r: m::SyncResolve = params(p)?;
                ok(self.sync.resolve(r).await?)
            }
            m::SYNC_USE_CENTRAL_BRANCH => {
                app_only(conn, "sync")?;
                let r: m::CopyRef = params(p)?;
                ok(self.sync.use_central_branch(&r.copy).await?)
            }
            m::SYNC_STOP => {
                app_only(conn, "sync")?;
                let r: m::CopyRef = params(p)?;
                ok(self.sync.stop(&r.copy).await?)
            }
            m::SYNC_OPEN | m::SYNC_FETCH | m::SYNC_OFFER | m::SYNC_CLOSE => {
                // Only a worker's daemon, over the tailnet (X60).
                if conn.phone.is_none() || conn.client != crate::link::WORKER_CLIENT {
                    return Err(RpcError::new("forbidden", "only a worker keeps copies"));
                }
                match method {
                    m::SYNC_OPEN => {
                        let r: m::SyncOpen = params(p)?;
                        // A cloud machine (X63) opens copies of its own project only.
                        let machine = conn.phone.as_deref().and_then(|d| self.machines.machine_of(d));
                        match machine {
                            Some(machine) => self.machines.may_open(&machine, &r.session)?,
                            // A cloud connection whose device is gone (its
                            // machine is being removed) opens nothing.
                            None if conn.cloud.load(std::sync::atomic::Ordering::Relaxed) => {
                                return Err(RpcError::new("forbidden", "this machine is being removed"));
                            }
                            None => {}
                        }
                        ok(self.sync.open(&crate::peer::Peer::Conn(conn.clone()), r).await?)
                    }
                    m::SYNC_FETCH => ok(self.sync.fetch(&crate::peer::Peer::Conn(conn.clone()), params(p)?).await?),
                    m::SYNC_CLOSE => {
                        let r: m::CopyRef = params(p)?;
                        ok(self.sync.close(&crate::peer::Peer::Conn(conn.clone()), &r.copy).await?)
                    }
                    _ => {
                        let r: m::SyncOffer = params(p)?;
                        let pack = match r.pack {
                            Some(t) => Some(conn.take_pack(t).ok_or_else(|| {
                                RpcError::new("invalid_params", "the pack did not arrive")
                            })?),
                            None => None,
                        };
                        ok(self.sync.reconcile_offer(&crate::peer::Peer::Conn(conn.clone()), r, pack).await?)
                    }
                }
            }
            _ => self.handle_project(conn, method, p).await,
        }
    }

    /// Phone access (X39): managed from the Mac's app only, never from a
    /// phone or an agent's `moonlet` CLI.
    fn handle_mobile(self: &Arc<Self>, conn: &Conn, method: &str, p: Value) -> HandlerResult {
        app_only(conn, "phones")?;
        match method {
            m::MOBILE_STATUS => ok(self.mobile.status()),
            m::MOBILE_SET_ENABLED => {
                let r: m::MobileSetEnabled = params(p)?;
                self.mobile.set_enabled(r.enabled);
                ok(self.mobile.status())
            }
            m::MOBILE_PAIR_START => {
                let r = params::<Option<m::MobilePairStart>>(p)?.unwrap_or_default();
                ok(self.mobile.pair_start(r.kind)?)
            }
            m::MOBILE_PAIR_CANCEL => {
                self.mobile.pair_cancel();
                ok(true)
            }
            m::MOBILE_REVOKE => {
                let r: m::IdRef = params(p)?;
                for gone in self.mobile.revoke(&r.id)? {
                    self.workers.forget_device(&gone);
                }
                ok(true)
            }
            _ => Err(RpcError::new("unknown_method", format!("unknown method {method}"))),
        }
    }

    /// What a synced folder's request of `workspace` needs of the account,
    /// with a fork of its clock: an account gone meanwhile stamps nothing.
    fn folder_account(&self) -> Result<crate::team_files::Account, RpcError> {
        Ok(crate::team_files::Account {
            team: self.sessions.team_root(),
            workspaces: self.sessions.list_workspaces().into_iter().map(|w| w.id).collect(),
            purges: self.sessions.folder_purges(),
            clock: self.sessions.clock_fork().ok_or_else(|| RpcError::new("no_account", "this host shares no account"))?,
            authors: self.sessions.folder_authors(),
        })
    }

    /// Where workspace `ws`'s team folder is on this host (X127): the team
    /// folder and the workspace's teammates it lists.
    fn team_spot(&self, ws: &str) -> crate::team_files::Spot {
        let ids = self.sessions.list_team().into_iter().filter(|t| t.workspace == ws && moonlet_core::team::is_team_id(&t.id)).map(|t| t.id).collect();
        crate::team_files::Spot::Team { root: self.sessions.team_root(), ids }
    }

    /// Makes the folders of workspace `ws`'s team folder before a round
    /// writes there (X127): folders only. Gives where they are, or none
    /// when a link is on the way.
    fn team_folders_made(&self, ws: &str) -> Option<crate::team_files::Spot> {
        let spot = self.team_spot(ws);
        let crate::team_files::Spot::Team { root, ids } = &spot else { return None };
        match moonlet_core::team_folder::ensure_folders(root, ws, ids) {
            Ok(()) => Some(spot),
            Err(e) => {
                // A workspace's id says no file.
                tracing::info!(workspace = %ws, "a team folder's folders cannot be made: {e:#}");
                None
            }
        }
    }

    /// Whether `worker`, a linked worker's id, is one of this host's own:
    /// its current id, or one its account's logs were named after. Those
    /// ids are no secret, as every version names them, so no member may
    /// claim one.
    fn claims_this_host(&self, worker: &str) -> bool {
        worker == self.link.info().worker.id || self.sessions.account_names().iter().any(|n| log_owner(n) == Some(worker))
    }

    /// A member's synced folder on its central host (X142 6c): `folder.*`
    /// from a linked Mac's daemon only, as design copies (X71), for a
    /// workspace this host knows with team files on. An offer is checked
    /// whole before any byte of its pack arrives, and holds the pack to the
    /// size it declared; a put takes only a pack an offer declared. The
    /// offer is the linked worker's, under its latest log: never a name it
    /// gives.
    async fn handle_folder(self: &Arc<Self>, conn: &Conn, method: &str, p: Value) -> HandlerResult {
        use moonlet_core::synced_transfer::FOLDER_BUNDLE_CAP;
        let refused = || RpcError::new("forbidden", "only a member of the account keeps synced folders");
        let device = conn.phone.as_deref().ok_or_else(refused)?;
        let mac = self.mobile.kind_of(device) == Some(m::DeviceKind::Desktop);
        let cloud = conn.cloud.load(std::sync::atomic::Ordering::Relaxed);
        let worker = self.workers.worker_on(conn.id).filter(|_| mac && !cloud).ok_or_else(refused)?;
        // A worker id of this host's own is never a member's: what it
        // offered would count as this host's.
        if self.claims_this_host(&worker) {
            return Err(refused());
        }
        if !self.folder_rate.allow(&worker, method, moonlet_core::account::now_ms()) {
            return Err(RpcError::new("busy", "too many synced folder requests from this Mac; it tries again shortly"));
        }
        if !self.sessions.has_account() {
            return Err(RpcError::new("no_account", "this host shares no account"));
        }
        let folder: m::FolderRef = params(p.clone())?;
        let Some(kind) = self.sessions.folder_kind(&folder.kind) else {
            return Err(RpcError::new("invalid_params", "no synced folder of that kind"));
        };
        // An unknown workspace has its team files off too. Each kind goes
        // by its own switch.
        if !self.sessions.folder_on(kind, &folder.workspace) {
            return Err(RpcError::new("forbidden", "team files are off for that workspace"));
        }
        // Stamped on a fork of the account's clock: an account gone since
        // the check above stamps nothing.
        let account = || self.folder_account();
        match method {
            m::FOLDER_OFFER => {
                let r: m::FolderOffer = params(p)?;
                if r.size > FOLDER_BUNDLE_CAP {
                    return Err(RpcError::new("too_large", format!("a synced folder's bundle is at most {FOLDER_BUNDLE_CAP} bytes")));
                }
                if !conn.expect_pack(r.transfer, r.size as usize) {
                    return Err(RpcError::new("invalid_params", "that transfer is under way already"));
                }
                ok(true)
            }
            m::FOLDER_PUT => {
                let r: m::FolderPut = params(p)?;
                let pack = conn
                    .take_expected_pack(r.transfer)
                    .ok_or_else(|| RpcError::new("invalid_params", "no offer declared that pack, or it did not arrive"))?;
                let (members, from) = self
                    .sessions
                    .folder_members(&worker)
                    .ok_or_else(|| RpcError::new("forbidden", "the account has not heard from this Mac yet"))?;
                let join = |clock: &moonlet_core::account::Log| self.sessions.clock_join(clock);
                let out = self.team_folders.put(&folder.kind, &folder.workspace, account, join, from, members, pack).await;
                // Its own wiki takes the change in at once.
                if out.is_ok() {
                    self.wiki_kick.notify_one();
                }
                out?;
                ok(true)
            }
            // The central host's copies of the wiki by day (X142 9a).
            m::FOLDER_DAYS | m::FOLDER_DAY => {
                if !kind.keeps_days {
                    return Err(RpcError::new("invalid_params", "no days are kept of that folder"));
                }
                let (shared, projects) = self.sessions.wiki_shared(&folder.workspace).map_err(|_| RpcError::new("invalid_params", "this synced folder cannot be opened"))?;
                let digests = self.wiki_days.clone();
                let ws = folder.workspace.clone();
                let purges = self.sessions.folder_purges();
                if method == m::FOLDER_DAYS {
                    let days = tokio::task::spawn_blocking(move || {
                        let days = moonlet_core::team_memory::wiki_days(&shared);
                        days.into_iter()
                            .take(moonlet_core::team_memory::NIGHTS_KEPT)
                            // A day it cannot read is listed with no digest,
                            // so no member drops its copy of it.
                            .map(|day| m::FolderDay { digest: digests.of(&ws, &shared, &projects, &day, Some(&purges)).unwrap_or_default(), day })
                            .collect::<Vec<_>>()
                    })
                    .await
                    .map_err(|e| RpcError::new("internal", e.to_string()))?;
                    return ok(m::FolderDays { days });
                }
                let r: m::FolderDayFetch = params(p)?;
                if r.transfer & moonlet_proto::RECEIVER_NAMED == 0 {
                    return Err(RpcError::new("invalid_params", "a fetch names a transfer its member receives"));
                }
                if !moonlet_core::team_memory::is_day(&r.day) {
                    return Err(RpcError::new("invalid_params", "no such day"));
                }
                let bundle = tokio::task::spawn_blocking(move || crate::team_files::day_bundle(&shared, &projects, &r.day, &ws, &purges))
                    .await
                    .map_err(|e| RpcError::new("internal", e.to_string()))?
                    // Fixed words: the error may name this host's paths.
                    .map_err(|_| RpcError::new("invalid_params", "no copy of that day"))?;
                if bundle.len() as u64 > FOLDER_BUNDLE_CAP {
                    return Err(RpcError::new("too_large", format!("a synced folder's bundle is at most {FOLDER_BUNDLE_CAP} bytes")));
                }
                conn.send_pack_as(r.transfer, &bundle)?;
                ok(m::FolderFetched { pack: r.transfer })
            }
            _ => {
                let r: m::FolderFetch = params(p)?;
                if r.transfer & moonlet_proto::RECEIVER_NAMED == 0 {
                    return Err(RpcError::new("invalid_params", "a fetch names a transfer its member receives"));
                }
                if r.have.len() > moonlet_core::synced_folder::MAX_FILES {
                    return Err(RpcError::new("invalid_params", "too many blobs named"));
                }
                let have = r
                    .have
                    .iter()
                    .map(|h| moonlet_core::hash::sha256_from_hex(h).map(moonlet_core::synced_folder::Blob).ok_or_else(|| RpcError::new("invalid_params", "a blob is named by its SHA-256 in hex")))
                    .collect::<Result<_, _>>()?;
                let join = |clock: &moonlet_core::account::Log| self.sessions.clock_join(clock);
                let bundle = self.team_folders.fetch(&folder.kind, &folder.workspace, account, join, have).await?;
                if bundle.len() as u64 > FOLDER_BUNDLE_CAP {
                    return Err(RpcError::new("too_large", format!("a synced folder's bundle is at most {FOLDER_BUNDLE_CAP} bytes")));
                }
                conn.send_pack_as(r.transfer, &bundle)?;
                ok(m::FolderFetched { pack: r.transfer })
            }
        }
    }

    /// Whether the app is shown the sync of workspace `ws`'s wiki (X142
    /// 10a): its team files are on, and this is no cloud machine.
    fn shows_wiki_sync(&self, ws: &str) -> bool {
        self.sessions.has_account() && self.sessions.folder_on(&WIKI, ws) && !self.link.info().worker.cloud
    }

    /// The manifest this host holds of workspace `ws`'s wiki: a member's
    /// after its last round, or the central host's head.
    fn wiki_manifest(&self, ws: &str) -> moonlet_core::synced_folder::Manifest {
        match self.link.info().central.is_some() {
            true => self.member_folders.view(WIKI.name, ws).unwrap_or_default().files,
            false => self.team_folders.view(WIKI.name, ws).unwrap_or_default(),
        }
    }

    /// This central host's paired Macs that are not linked now, by name
    /// (X142 11): never a cloud machine, nor a Mac paired no more, whose
    /// record the account keeps.
    fn offline_macs(&self, names: &std::collections::BTreeMap<String, String>) -> Vec<moonlet_proto::types::WikiOffline> {
        let away = self.workers.away().into_iter().filter(|(id, device, _)| self.mobile.kind_of(device) == Some(m::DeviceKind::Desktop) && !self.claims_this_host(id));
        let mut out: Vec<_> = away.filter_map(|(id, _, since)| Some(moonlet_proto::types::WikiOffline { host: names.get(&id)?.clone(), since })).collect();
        out.sort_by(|a, b| a.host.cmp(&b.host));
        out
    }

    /// The copies set aside the app's list of workspace `ws`'s wiki has, by
    /// id (X142 11).
    fn listed_copies(&self, ws: &str, projects: &[String]) -> Vec<String> {
        if !self.shows_wiki_sync(ws) {
            return Vec::new();
        }
        copies_set_aside(&self.wiki_manifest(ws), projects, &Default::default()).into_iter().map(|a| a.id).collect()
    }

    /// Removes this host's copy of page `path` of workspace `ws`'s wiki,
    /// one a purge left, through the folder as this daemon holds it, so its
    /// note goes at once.
    async fn remove_wiki_copy(&self, ws: &str, path: String) -> Result<(), RpcError> {
        let (shared, projects) = self.sessions.wiki_shared(ws).map_err(store_error)?;
        let (index_dir, index_name) = self.sessions.wiki_index_place(ws);
        let leftovers = index_dir.join("sync-leftovers");
        let spot = crate::team_files::Spot::Wiki { shared, projects, index_dir, index_name };
        if self.link.info().central.is_none() {
            let join = |clock: &moonlet_core::account::Log| self.sessions.clock_join(clock);
            return self.team_folders.remove_copy(&WIKI, ws, || self.folder_account(), join, crate::team_files::OwnPlace { spot }, path).await;
        }
        let Some(clock) = self.sessions.clock_fork() else { return Err(RpcError::new("no_account", "this host shares no account")) };
        let workspaces = self.sessions.list_workspaces().into_iter().map(|w| w.id).collect();
        let place = crate::team_files::Place { leftovers, team: self.sessions.team_root(), workspaces, spot, authors: Default::default(), purges: self.sessions.folder_purges(), clock };
        let (out, clock) = self.member_folders.remove_copy(&WIKI, ws, place, path).await;
        self.sessions.clock_join(&clock);
        // Fixed words: the error may name a page.
        out.map_err(|_| RpcError::new("invalid_params", "that copy cannot be removed"))
    }

    /// The pages of workspace `ws`'s wiki this host holds back from the
    /// sync, as its store's record has them (X142).
    async fn held_wiki_pages(&self, ws: &str) -> Vec<moonlet_proto::types::WikiHeld> {
        let Ok((shared, _)) = self.sessions.wiki_shared(ws) else { return Vec::new() };
        let own = self.link.info().central.is_none();
        let held = tokio::task::spawn_blocking(move || moonlet_core::synced_store::held_record(&shared, own)).await.unwrap_or_default();
        let reason = |purged| if purged { "purged" } else { "size" };
        held.into_iter().take(HELD_LISTED).map(|(path, purged)| moonlet_proto::types::WikiHeld { path, reason: reason(purged).into() }).collect()
    }

    /// Adds to the app's list of workspace `ws`'s wiki whether its team
    /// files are on (X142 12), and what its sync knows
    /// with them on (X142 10a): who changed each page last, a page
    /// changed on two hosts and its copy set aside, the copies set aside,
    /// the names no host sends, and, on a member not in step, the line
    /// saying so.
    async fn wiki_marks(self: &Arc<Self>, ws: &str, list: &mut moonlet_proto::types::WikiList) {
        use moonlet_proto::types::{WikiChange, WikiSync};
        let on = self.shows_wiki_sync(ws);
        list.team_files = Some(on);
        list.team_sync = Some(self.sessions.team_sync_enabled(ws));
        list.team_sync_available = Some(self.sessions.team_sync_available());
        // Said with team files off too: a purge leaves a page held back on
        // this Mac's disk either way.
        list.held = self.held_wiki_pages(ws).await;
        if !on {
            return;
        }
        let past = match self.link.info().central {
            Some(_) => self.member_folders.past_caps.get(WIKI.name, ws),
            None => self.team_folders.past_caps.get(WIKI.name, ws),
        };
        list.past_cap = past.map(|cap| match cap {
            PastCap::Content => "content".into(),
            PastCap::Files => "files".into(),
        });
        let names = self.sessions.member_names();
        if let Some(central) = self.link.info().central {
            let view = self.member_folders.view(WIKI.name, ws).unwrap_or_default();
            // Linked to a central host that keeps no folders (before 6c):
            // no sync to speak of, not offline.
            let state = match (self.link.connected(), self.link.folders_host().is_some()) {
                (false, _) => Some("offline"),
                (true, true) if !view.in_step => Some("catching_up"),
                _ => None,
            };
            if let Some(state) = state {
                list.sync = Some(WikiSync { state: state.into(), since: view.in_step_at, host: central.name });
            }
        } else {
            list.offline_hosts = self.offline_macs(&names);
        }
        let files = self.wiki_manifest(ws);
        let marks = moonlet_core::synced_transfer::marks(&files);
        let Ok((shared, projects)) = self.sessions.wiki_shared(ws) else { return };
        for page in &mut list.pages {
            if let Some(v) = files.get(&page.path) {
                page.latest = Some(WikiChange { host: host_of(&names, &v.stamp.member), at: v.stamp.ms });
            }
            page.two_hosts = marks.get(&page.path).and_then(|ids| ids.iter().next().cloned());
        }
        list.set_aside = copies_set_aside(&files, &projects, &names);
        list.bad_names = tokio::task::spawn_blocking(move || moonlet_core::team_memory::wiki_bad_names(&shared, &projects)).await.unwrap_or_default();
    }

    /// Design systems (X64).
    async fn handle_design(self: &Arc<Self>, conn: &Conn, method: &str, p: Value) -> HandlerResult {
        // The app and the agents' CLI on this Mac, never a paired device.
        if conn.phone.is_some() {
            return Err(RpcError::new("forbidden", "manage design systems from the Mac"));
        }
        use moonlet_core::design::store::{self, Settle, Source};
        // The app renders cards for the render check and snapshots (X64).
        match method {
            m::DESIGN_RENDER_READY => {
                app_only(conn, "design rendering")?;
                self.renders.ready(conn.id, conn.tx.clone());
                return ok(true);
            }
            m::DESIGN_RENDER_DONE => {
                let done: m::DesignRenderDone = params(p)?;
                self.renders.done(conn.id, done)?;
                return ok(true);
            }
            _ => {}
        }
        let store = self.design.clone();
        // Design folders belong to a moonlet workspace (ADR 0013). Which
        // gate a call meets is its method's, never a key it carries: a call
        // that names a design is let through by the design it names, which
        // `locate` finds once (a session design's workspace is its
        // session's, never one the call claims), and `design.check` and
        // `design.file` gate what their parsed params name (X65).
        let workspace = p.get("workspace").and_then(Value::as_str).unwrap_or_default().to_string();
        if !DESIGN_ADDRESSED.contains(&method) && !DESIGN_SELF_GATED.contains(&method) {
            self.workspace_exists(&workspace)?;
        }
        // Another member's session's design is read only here (X128).
        if let Some(session) = changed_session(method, &p)
            && let Some((worker, owner, _)) = self.session_copy_owner(&session)
        {
            return Err(RpcError::new("not_owner", crate::copies::sessions::session_copy_refusal(&worker, &owner)));
        }
        // Another member's design system or design is read only here (X71),
        // and so is one whose owner cannot be told.
        if let Some(item) = changed_item(method, &p)? {
            match self.copies.owner_of(&item) {
                Ok(None) => {}
                Ok(Some((_, owner, _))) => {
                    return Err(RpcError::new(
                        "not_owner",
                        format!("{} is a copy from {owner}: change it there, or move it here", item.slug),
                    ));
                }
                Err(e) => return Err(RpcError::new("not_owner", format!("{e:#}"))),
            }
        }
        match method {
            m::DESIGN_MOVE => {
                // The user's choice, never an agent's.
                app_only(conn, "moving a design")?;
                let r: m::DesignMove = params(p)?;
                let item = match r.kind.as_str() {
                    "system" => moonlet_core::design::replica::Item::system(&r.workspace, &r.slug),
                    "design" => moonlet_core::design::replica::Item::design(&r.workspace, &r.slug),
                    _ => return Err(RpcError::new("invalid_params", "kind is system or design")),
                };
                self.copies.move_here(&item, r.force).await?;
                ok(true)
            }
            m::DESIGN_SYSTEMS => {
                let r: m::DesignWorkspace = params(p)?;
                // The store reads (the list, each system's record and config)
                // run off the async workers; the chats give only their pending asks.
                let terminals = self.terminals.list();
                let ws = r.workspace.clone();
                let systems = blocking(move || {
                    let list = store.systems(&r.workspace)?;
                    Ok(list
                        .into_iter()
                        .map(|sys| {
                            let agent = system_agent(&store, &terminals, &r.workspace, &sys.slug);
                            (sys, agent)
                        })
                        .collect::<Vec<_>>())
                })
                .await?;
                // Who owns each copy, read once for the list, off the async workers.
                let copies = self.copies.clone();
                let owners = tokio::task::spawn_blocking(move || copies.owners()).await.map_err(internal)?;
                let list: Vec<Value> = systems
                    .into_iter()
                    .map(|(sys, agent)| {
                        let waiting = agent
                            .and_then(|id| self.chats.pending(id).ok())
                            .and_then(|pending| moonlet_core::design::agent::needs_you(&pending));
                        let mut v = serde_json::to_value(&sys).unwrap_or_default();
                        v["needs_you"] = serde_json::to_value(waiting).unwrap_or_default();
                        let item = moonlet_core::design::replica::Item::system(&ws, &sys.slug);
                        add_owner(&mut v, owners.get(&item).cloned());
                        v
                    })
                    .collect();
                ok(list)
            }
            m::DESIGN_SYSTEM_CREATE => {
                let mode = self.design_agent_mode(conn, &p)?;
                let r: m::DesignSystemCreate = params(p)?;
                let projects = self.sessions.list_projects();
                let mut sources = Vec::new();
                for pick in &r.sources {
                    let Some(p) = projects.iter().find(|p| p.id == pick.project) else {
                        return Err(RpcError::new("invalid_params", format!("no project {}", pick.project)));
                    };
                    let source = Source {
                        project: p.id.clone(),
                        path: p.path.clone(),
                        identity: p.identity.clone(),
                        subdir: pick.subdir.clone(),
                        commit: None,
                    };
                    // A sub-folder only inside the project, never one out of it.
                    store::source_root(&source).map_err(|e| RpcError::new("invalid_params", format!("{e:#}")))?;
                    sources.push(source);
                }
                let cover: store::Cover = serde_json::from_value(Value::String(r.cover.clone().unwrap_or_else(|| "core".into())))
                    .map_err(|_| RpcError::new("invalid_params", "cover is core, all or none"))?;
                let (workspace, start) = (r.workspace.clone(), r.agent);
                let slug = blocking(move || store.create_system(&r.workspace, &r.name, sources, cover, now_ms())).await?;
                let (agent, agent_error) = match start {
                    // The system exists either way; the app shows why its agent did not start.
                    true => match self.start_sync_agent(&workspace, &slug, mode).await {
                        Ok(id) => (Some(id), None),
                        Err(e) => (None, Some(format!("{e:#}"))),
                    },
                    false => (None, None),
                };
                ok(serde_json::json!({"slug": slug, "agent": agent, "agent_error": agent_error}))
            }
            m::DESIGN_SYSTEM_SYNC => {
                let mode = self.design_agent_mode(conn, &p)?;
                let r: m::DesignSystemRef = params(p)?;
                let agent = self.start_sync_agent(&r.workspace, &r.slug, mode).await.map_err(internal)?;
                ok(serde_json::json!({"agent": agent}))
            }
            m::DESIGN_SYSTEM_REMOVE => {
                let r: m::DesignSystemRef = params(p)?;
                // After a start running now, so its agent is the one stopped.
                let lock = self.design_lock(&r.workspace, &r.slug);
                let _held = lock.lock().await;
                // Gone before its folder is: an agent on its way out may
                // still write there.
                if let Some(id) = self.agent_of(&r.workspace, &r.slug) {
                    self.chats.stop_until_gone(id).await;
                    // Drops the terminal record; its chat is already gone.
                    let _ = self.terminals.kill(id, true);
                }
                blocking(move || store.remove_system(&r.workspace, &r.slug)).await?;
                ok(true)
            }
            m::DESIGN_SYSTEM_PROGRESS => {
                let r: m::DesignProgress = params(p)?;
                let lock = self.design_lock(&r.workspace, &r.slug);
                let _held = lock.lock().await;
                blocking(move || store.progress(&r.workspace, &r.slug, &r.step, r.summary.as_deref())).await?;
                ok(true)
            }
            m::DESIGN_SYSTEM_SYNCED => {
                let r: m::DesignSystemRef = params(p)?;
                // The record is read, changed and written whole: never while
                // a start writes its agent into it.
                let lock = self.design_lock(&r.workspace, &r.slug);
                let _held = lock.lock().await;
                let record = self.design.record(&r.workspace, &r.slug).map_err(internal)?;
                // Every source gets an entry: one whose HEAD cannot be read
                // gets none, so no stale commit stays recorded.
                let mut commits = Vec::new();
                for s in &record.sources {
                    commits.push((s.project.clone(), git::head(Path::new(&s.path)).await.ok()));
                }
                blocking(move || store.synced(&r.workspace, &r.slug, &commits, now_ms())).await?;
                ok(true)
            }
            m::DESIGN_CHECK => {
                let r: m::DesignCheck = params(p)?;
                // A design's pages (X65): their ids and stylesheets.
                if let Some(design) = r.design.clone() {
                    if r.render {
                        return Err(RpcError::new("invalid_params", "render checks a design system's cards"));
                    }
                    let at = self.locate(&design).await?;
                    // `--fix` saves pages: never between a save's check of
                    // its version and its replace.
                    let lock = self.lock_of(&at, DesignLock::Pages);
                    let _held = if r.fix { Some(lock.lock().await) } else { None };
                    return ok(blocking(move || store.check_design(&at, r.fix)).await?);
                }
                if r.fix {
                    return Err(RpcError::new("invalid_params", "fix checks a design's pages"));
                }
                let workspace = r.workspace.clone().unwrap_or_default();
                self.workspace_exists(&workspace)?;
                let (ws, slug) = (workspace.clone(), r.slug.clone());
                let problems = {
                    let store = store.clone();
                    blocking(move || store.check_system(&ws, &slug)).await?
                };
                if !r.render {
                    return ok(problems);
                }
                // Without the app, the problems still come, with why nothing rendered.
                match self.render_check(&workspace, &r.slug).await {
                    Ok(counts) => ok(serde_json::json!({"problems": problems, "render": counts, "render_error": null})),
                    Err(crate::render::RenderError::NoApp) => {
                        ok(serde_json::json!({"problems": problems, "render": null, "render_error": moonlet_core::design::render::NO_APP}))
                    }
                    Err(e) => Err(e.into()),
                }
            }
            m::DESIGN_SNAP => {
                let r: m::DesignSnap = params(p)?;
                let (ws, slug, path, variant) = (r.workspace.clone(), r.slug.clone(), r.path.clone(), r.variant.clone());
                let target = {
                    let store = store.clone();
                    blocking(move || store.snap_target(&ws, &slug, &path, variant.as_deref(), r.viewport)).await?
                };
                let done = self
                    .renders
                    .render(crate::render::Ask {
                        workspace: r.workspace.clone(),
                        slug: r.slug.clone(),
                        path: target.path.clone(),
                        viewport: target.viewport,
                        variant: target.variant.clone(),
                        want: m::RenderWant::Png,
                    })
                    .await?;
                if let Some(e) = done.error {
                    return Err(RpcError::new("failed", e));
                }
                use base64::Engine;
                let png = base64::engine::general_purpose::STANDARD
                    .decode(done.png_base64.unwrap_or_default())
                    .map_err(|e| RpcError::new("failed", format!("the app sent no PNG: {e}")))?;
                let blank = moonlet_core::design::render::is_blank(&png);
                let path = blocking(move || store.write_screenshot(&r.workspace, &r.slug, &target, &png)).await?;
                ok(serde_json::json!({"path": path, "blank": blank}))
            }
            m::DESIGN_CARDS => {
                let r: m::DesignSystemRef = params(p)?;
                ok(blocking(move || store.cards(&r.workspace, &r.slug)).await?)
            }
            m::DESIGN_FILE => {
                let r: m::DesignFile = params(p)?;
                // A project design's (X65 entry 12c): its bytes from the base
                // branch, as there is no file on disk.
                if let Some(id) = r.project {
                    if r.workspace.is_some() || r.session.is_some() {
                        return Err(RpcError::new("invalid_params", "name a design file by its project alone"));
                    }
                    let Some(project) = self.sessions.list_projects().into_iter().find(|p| p.id == id) else {
                        return Err(RpcError::new("invalid_params", format!("no project \"{id}\"")));
                    };
                    let repo = Path::new(&project.path);
                    let folder = moonlet_core::design::session::design_folder(&moonlet_core::session::read_config(repo))
                        .map_err(|e| RpcError::new("invalid_params", format!("{e:#}")))?;
                    let bytes = moonlet_core::design::project::project_file(repo, &project.base_branch, &folder, &r.path)
                        .await
                        .map_err(|e| match e.downcast_ref::<moonlet_core::design::project::NoProjectFile>() {
                            Some(no) => RpcError::new("invalid_params", no.to_string()),
                            None => store_error(e),
                        })?;
                    use base64::Engine;
                    let content = base64::engine::general_purpose::STANDARD.encode(bytes);
                    return ok(serde_json::json!({"content": content, "content_type": store::content_type(Path::new(&r.path))}));
                }
                match (r.workspace, r.session) {
                    (Some(workspace), None) => {
                        self.workspace_exists(&workspace)?;
                        let path = blocking(move || store.resolve(&workspace, &r.path)).await?;
                        ok(serde_json::json!({"path": path, "content_type": store::content_type(&path)}))
                    }
                    // A session design's (X65): its bytes, read through its
                    // folder opened once, as its worktree is writable and a
                    // folder swapped for a link after a path was given
                    // would lead the reader out of it.
                    (None, Some(session)) => {
                        let (s, shelves) = self.design_session(&session)?;
                        self.workspace_exists(s.workspace_id.as_deref().unwrap_or_default())?;
                        let rel = r.path.clone();
                        let bytes = blocking(move || moonlet_core::design::session::session_file_on(&shelves, &rel))
                            .await
                            .map_err(|_| RpcError::new("invalid_params", format!("{} is no file of a session design", r.path)))?;
                        use base64::Engine;
                        let content = base64::engine::general_purpose::STANDARD.encode(bytes);
                        ok(serde_json::json!({"content": content, "content_type": store::content_type(Path::new(&r.path))}))
                    }
                    (Some(_), Some(_)) => Err(RpcError::new("invalid_params", "name a design file by its workspace or by its session, not both")),
                    (None, None) => Err(RpcError::new("invalid_params", "name a design file by its workspace or by its session")),
                }
            }
            m::DESIGN_STANDALONE => {
                let r: m::DesignFile = params(p)?;
                let page = r.path.clone();
                // Every file read as design.file reads it: nothing outside
                // the workspace's design folder (and the library's systems)
                // or the session's design folder.
                let read: Box<dyn FnMut(&str) -> Option<Vec<u8>> + Send> = match (r.workspace, r.session, r.project) {
                    (Some(workspace), None, None) => {
                        self.workspace_exists(&workspace)?;
                        let store = store.clone();
                        Box::new(move |path: &str| store.resolve(&workspace, path).ok().and_then(|real| std::fs::read(real).ok()))
                    }
                    (None, Some(session), None) => {
                        let (s, shelves) = self.design_session(&session)?;
                        self.workspace_exists(s.workspace_id.as_deref().unwrap_or_default())?;
                        Box::new(move |path: &str| moonlet_core::design::session::session_file_on(&shelves, path).ok())
                    }
                    _ => return Err(RpcError::new("invalid_params", "name a design's page by its workspace or by its session")),
                };
                ok(blocking(move || {
                    let mut read = read;
                    let html = read(&page).ok_or_else(|| anyhow::anyhow!(RpcError::new("invalid_params", format!("{page} is no page of a design"))))?;
                    let out = moonlet_core::design::standalone::inline(&page, &String::from_utf8_lossy(&html), read);
                    Ok(serde_json::json!({"html": out.html, "missing": out.missing}))
                })
                .await?)
            }
            m::DESIGN_DETECT => {
                let r: m::DesignDetect = params(p)?;
                ok(blocking(move || Ok(moonlet_core::design::stack::detect(&path(&r.path)))).await?)
            }
            m::DESIGN_LIST => {
                let r: m::DesignWorkspace = params(p)?;
                let ws = r.workspace.clone();
                let mut designs = blocking(move || {
                    let mut designs = store.designs(&ws)?;
                    // Then the designs shared with every workspace (X95).
                    if ws != LIBRARY {
                        designs.extend(store.designs(LIBRARY)?.into_iter().map(|d| moonlet_proto::types::DesignInfo { shared: true, ..d }));
                    }
                    Ok(designs)
                })
                .await?;
                // A workspace design built in a session: that session's project.
                for d in &mut designs {
                    if let Some(built) = &mut d.built_in {
                        built.project = self.sessions.session(&built.session).ok().map(|s| s.project_id);
                    }
                }
                designs.extend(self.session_designs_of_workspace(&r.workspace).await);
                designs.extend(self.project_designs_of_workspace(&r.workspace).await);
                let terminals = self.terminals.list();
                let copies = self.copies.clone();
                let owners = tokio::task::spawn_blocking(move || copies.owners()).await.map_err(internal)?;
                let list: Vec<Value> = designs
                    .into_iter()
                    .map(|d| {
                        let d = self.design_info(d, &terminals);
                        let place = if d.shared { LIBRARY } else { r.workspace.as_str() };
                        let owner = match (&d.kind, &d.session) {
                            (moonlet_proto::types::DesignKind::Workspace, _) => owners.get(&moonlet_core::design::replica::Item::design(place, &d.slug)).cloned(),
                            (moonlet_proto::types::DesignKind::Session, Some(s)) => self.session_copy_owner(s),
                            _ => None,
                        };
                        let mut v = serde_json::to_value(&d).unwrap_or_default();
                        add_owner(&mut v, owner);
                        v
                    })
                    .collect();
                ok(list)
            }
            m::DESIGN_CREATE => {
                let mode = self.design_agent_mode(conn, &p)?;
                let r: m::DesignCreate = params(p)?;
                // A shared design is the user's choice (X95), as Share is.
                if r.workspace == LIBRARY {
                    app_only(conn, "a shared design")?;
                }
                // A session design: the session's agent writes it (X65).
                if let Some(session) = r.session.clone() {
                    let (s, _) = self.design_session(&session)?;
                    if s.workspace_id.as_deref() != Some(r.workspace.as_str()) {
                        return Err(RpcError::new("invalid_params", format!("session \"{session}\" is not in workspace \"{}\"", r.workspace)));
                    }
                    let shelf = self.new_design_shelf(&s)?;
                    let (made, r, watched) = (store.clone(), r.clone(), session.clone());
                    let at = blocking(move || {
                        made.create_session_design(&r.workspace, &r.system, &session, &shelf.root, &shelf.folder, &r.name, &r.brief, now_ms())
                    })
                    .await?;
                    // Its folders are there now: watch them.
                    let _ = self.design_session(&watched);
                    let design = self.session_design_info(at).await?;
                    return ok(moonlet_proto::types::DesignCreated { design, agent_error: None });
                }
                // The agent that asked for it (X22), and its session.
                let spawner = match r.spawned_by {
                    Some(t) => match self.terminals.list().into_iter().find(|i| i.id == t) {
                        Some(i) => Some((t, i.session_id)),
                        None => return Err(RpcError::new("invalid_params", format!("no terminal {t}"))),
                    },
                    None => None,
                };
                // An agent's own `design new` runs in that agent's mode. The
                // agent is the calling process's own chat, never the one the
                // request names, so no caller borrows a wider chat's mode.
                let mode = match mode {
                    Some(m) => Some(m),
                    None => match self.calling_terminal(conn).await? {
                        Some(t) => self.chats.state(t).ok().and_then(|s| s.mode),
                        None => None,
                    },
                };
                let slug = {
                    let (store, r) = (store.clone(), r.clone());
                    blocking(move || store.create_design(&r.workspace, &r.name, &r.system, &r.brief, now_ms())).await?
                };
                let at = self.locate(&m::DesignRef::Workspace { workspace: r.workspace.clone(), slug: slug.clone() }).await?;
                // The design exists either way; the app shows why its agent did not start.
                let agent_error = self.start_design_agent(&at, None, mode).await.err().map(|e| format!("{e:#}"));
                let design = blocking(move || store.design(&at)).await?;
                let name = design.name.clone();
                let created = moonlet_proto::types::DesignCreated { design: self.design_info(design, &self.terminals.list()), agent_error };
                // An agent's `design new`: the app shows a toast, the focus stays (X22).
                if let Some((t, session)) = spawner {
                    let opened = m::DesignOpened { workspace: r.workspace, slug, name, spawned_by: Some(t), session, kind: None };
                    self.terminals.emit(Message::event(m::EV_DESIGN_OPEN, opened));
                }
                ok(created)
            }
            m::DESIGN_SYSTEM_UPDATE => {
                let r: m::DesignRef = params(p)?;
                let at = self.locate(&r).await?;
                if !matches!(at.place, Place::Session(_)) {
                    return Err(RpcError::new("invalid_params", "only a session design has a copy of its design system to update"));
                }
                // One update of its copies at a time.
                let lock = self.lock_of(&at, DesignLock::System);
                let _held = lock.lock().await;
                let workspace = self.workspace_of(&at);
                ok(blocking(move || store.update_session_system(&at, &workspace)).await?)
            }
            m::DESIGN_COPY => {
                let mode = self.design_agent_mode(conn, &p)?;
                let r: m::DesignCopy = params(p)?;
                let Some(project) = self.workspace_projects(&r.workspace).into_iter().find(|p| p.id == r.from.project) else {
                    return Err(RpcError::new("invalid_params", format!("no project \"{}\" in the workspace", r.from.project)));
                };
                let (repo, base, path) = (Path::new(&project.path), project.base_branch.clone(), r.from.path.clone());
                // Only a design the project's listing gives: one of its design folder's.
                let folder = moonlet_core::design::session::design_folder(&moonlet_core::session::read_config(repo))
                    .map_err(|e| RpcError::new("invalid_params", format!("{e:#}")))?;
                let from = moonlet_core::design::project::read_project_design(repo, &base, &folder, &path).await.map_err(store_error)?;
                // Its agent starts from the pages it has, never over them.
                let intro = format!(
                    "This design starts as a copy of the design \"{}\" at {path} on {base} of the project {}: its pages are written already. Read them, then wait for what the user asks. Its brief was: {}",
                    from.config.name,
                    project.name,
                    from.config.brief.trim()
                );
                let (made, ws, name) = (store.clone(), r.workspace.clone(), r.name.clone());
                let slug = blocking(move || made.create_from_project(&ws, &name, &from, now_ms())).await?;
                let at = self.locate(&m::DesignRef::Workspace { workspace: r.workspace.clone(), slug }).await?;
                // The design exists either way; the app shows why its agent did not start.
                let agent_error = self.start_design_agent(&at, Some(intro), mode).await.err().map(|e| format!("{e:#}"));
                let design = blocking(move || store.design(&at)).await?;
                ok(moonlet_proto::types::DesignCreated { design: self.design_info(design, &self.terminals.list()), agent_error })
            }
            m::DESIGN_SHARE => {
                // The user's choice, never an agent's: an agent could move its
                // own design into every workspace.
                app_only(conn, "sharing a design")?;
                let r: m::DesignShare = params(p)?;
                if r.workspace == LIBRARY {
                    return Err(RpcError::new("invalid_params", "the design is shared already"));
                }
                ok(self.move_design_to(&r.workspace, &r.slug, LIBRARY).await?)
            }
            m::DESIGN_UNSHARE => {
                app_only(conn, "sharing a design")?;
                let r: m::DesignUnshare = params(p)?;
                if r.workspace != LIBRARY {
                    return Err(RpcError::new("invalid_params", "only a shared design stops being shared"));
                }
                if r.into == LIBRARY {
                    return Err(RpcError::new("invalid_params", "name the workspace it moves into"));
                }
                self.workspace_exists(&r.into)?;
                ok(self.move_design_to(LIBRARY, &r.slug, &r.into).await?)
            }
            m::DESIGN_ADOPT => {
                // The user's choice, never an agent's: an agent could move its
                // session's designs out of the branch.
                app_only(conn, "moving a design to the workspace")?;
                let mode = self.design_agent_mode(conn, &p)?;
                let r: m::DesignRef = params(p)?;
                if !matches!(r, m::DesignRef::Session { .. }) {
                    return Err(RpcError::new("invalid_params", "only a session design moves to the workspace"));
                }
                // Found as every {session, slug} design is; its workspace is its session's.
                let at = self.locate(&r).await?;
                let workspace = self.workspace_of(&at);
                // No save, snapshot, restore or comment of it meanwhile.
                let pages = self.lock_of(&at, DesignLock::Pages);
                let _pages = pages.lock().await;
                let history = self.lock_of(&at, DesignLock::History);
                let _history = history.lock().await;
                let comments = self.lock_of(&at, DesignLock::Comments);
                let _comments = comments.lock().await;
                // Never within the session agent's turn: it writes the pages
                // straight in the folder the move deletes.
                if self.design_agent_in_turn(&at).await? {
                    return Err(RpcError::new("busy", "Claude is changing the design; move it once it stops"));
                }
                let (name, brief) = {
                    let (store, at) = (store.clone(), at.clone());
                    let config = blocking(move || store.design_config(&at)).await?;
                    (config.name, config.brief)
                };
                let (moved, ws, from) = (store.clone(), workspace.clone(), at.clone());
                let slug = blocking(move || moved.adopt_session_design(&from, &ws, now_ms())).await?;
                // The sessions that refer to it follow it (X114).
                if let m::DesignRef::Session { session, slug: old } = &r
                    && let Err(e) = self.refs.rename_id(
                        &moonlet_core::artifact::design_id(&moonlet_core::artifact::DesignHome::Session(session.clone()), old),
                        &workspace_design_id(&workspace, &slug),
                    )
                {
                    tracing::warn!("references to design {old} did not follow it to the workspace: {e:#}");
                }
                // Its edits by hand not kept yet go with it only once it moved:
                // a refused move leaves them, and their wait, as they were.
                self.take_hand_edits(&at);
                drop((_pages, _history, _comments));
                // Its own agent starts from the pages it has, as Use as a start's.
                let intro = format!(
                    "This design was moved here from a session as the design \"{name}\": its pages are written already. Read them, then wait for what the user asks. Its brief was: {}",
                    brief.trim()
                );
                let at = self.locate(&m::DesignRef::Workspace { workspace, slug: slug.clone() }).await?;
                if let Err(e) = self.start_design_agent(&at, Some(intro), mode).await {
                    tracing::warn!("the agent of design {slug} moved to the workspace did not start: {e:#}");
                }
                ok(slug)
            }
            m::DESIGN_AGENT_START => {
                // The user's choice, as making a design is: an agent could
                // start agents of its own.
                app_only(conn, "a design's agent")?;
                let mode = self.design_agent_mode(conn, &p)?;
                let m::DesignAgentStart { design: r, fresh } = params(p)?;
                if !matches!(r, m::DesignRef::Workspace { .. }) {
                    return Err(RpcError::new("invalid_params", "a session design's agent is its session's"));
                }
                let at = self.locate(&r).await?;
                let (info, read) = (store.clone(), at.clone());
                let design = blocking(move || info.design(&read)).await?;
                // Its pages are there already: it reads them, never starts over.
                let intro = (!design.pages.is_empty()).then(|| {
                    format!(
                        "This design's agent starts again: its pages are written already. Read them, then wait for what the user asks. Its brief was: {}",
                        design.brief.trim()
                    )
                });
                let conversation = if fresh { Conversation::New } else { Conversation::Last };
                let (_, started) = self.start_design_agent_with(&at, intro, mode, conversation).await.map_err(|e| match e.downcast_ref::<DesignBusy>() {
                    Some(busy) => RpcError::new("busy", busy.to_string()),
                    None => RpcError::new("agent", format!("{e:#}")),
                })?;
                let design = blocking(move || store.design(&at)).await?;
                ok(moonlet_proto::types::DesignAgentStarted { design: self.design_info(design, &self.terminals.list()), started })
            }
            m::DESIGN_REMOVE => {
                let r: m::DesignRef = params(p)?;
                let at = self.locate(&r).await?;
                // After a start running now, so its agent is the one stopped.
                let lock = self.lock_of(&at, DesignLock::Agent);
                let _held = lock.lock().await;
                // No save, snapshot or restore of it meanwhile, and none to come.
                let pages = self.lock_of(&at, DesignLock::Pages);
                let _pages = pages.lock().await;
                let history = self.lock_of(&at, DesignLock::History);
                let _history = history.lock().await;
                self.take_hand_edits(&at);
                // A session design's agent is the session's: it stays.
                if matches!(at.place, Place::Workspace(_))
                    && let Some(agent) = self.design_agent(&at).await?
                {
                    let _ = self.terminals.kill(agent.id, true);
                }
                blocking(move || store.remove_design(&at)).await?;
                ok(true)
            }
            m::DESIGN_OPEN => {
                let r: m::DesignRef = params(p)?;
                let at = self.locate(&r).await?;
                let (session, kind) = match &at.place {
                    Place::Session(s) => (Some(s.clone()), Some(at.kind())),
                    Place::Workspace(_) => (None, None),
                };
                let workspace = self.workspace_of(&at);
                let config = blocking(move || store.design_config(&at)).await?;
                let opened = m::DesignOpened { workspace, slug: r.slug().to_string(), name: config.name, spawned_by: None, session, kind };
                self.terminals.emit(Message::event(m::EV_DESIGN_OPEN, opened));
                ok(true)
            }
            m::DESIGN_VIEWPORT => {
                let r: m::DesignViewport = params(p)?;
                let at = self.locate(&r.design).await?;
                blocking(move || store.set_design_viewport(&at, &r.viewport)).await?;
                ok(true)
            }
            m::DESIGN_COMMENTS => {
                let at = self.locate(&params(p)?).await?;
                ok(blocking(move || store.comments(&at)).await?)
            }
            m::DESIGN_COMMENT_PUT => {
                let r: m::DesignCommentPut = params(p)?;
                let at = self.locate(&r.design).await?;
                let lock = self.lock_of(&at, DesignLock::Comments);
                let _held = lock.lock().await;
                ok(blocking(move || store.put_comment(&at, &r.change, now_ms())).await?)
            }
            m::DESIGN_COMMENT_RESOLVE => {
                let r: m::DesignCommentRef = params(p)?;
                let at = self.locate(&r.design).await?;
                let lock = self.lock_of(&at, DesignLock::Comments);
                let _held = lock.lock().await;
                ok(blocking(move || store.resolve_comment(&at, r.n)).await?)
            }
            m::DESIGN_PAGE => {
                let r: m::DesignPageRef = params(p)?;
                let at = self.locate(&r.design).await?;
                ok(blocking(move || store.page(&at, &r.page, r.parse)).await?)
            }
            m::DESIGN_WRITE_PAGE => {
                let r: m::DesignWritePage = params(p)?;
                let at = self.locate(&r.design).await?;
                let lock = self.lock_of(&at, DesignLock::Pages);
                let _held = lock.lock().await;
                let (written, edits) = (at.clone(), r.edits.clone());
                let version = blocking(move || store.write_page(&written, &r.page, &r.html, &r.base_version)).await?;
                // Saved while the agent works, or asks the user: within its turn.
                let in_turn = self.design_agent_in_turn(&at).await.unwrap_or(false);
                self.edited_by_hand(&at, edits, in_turn);
                ok(m::DesignPageWritten { version })
            }
            m::DESIGN_KIT => {
                let at = self.locate(&params(p)?).await?;
                ok(blocking(move || store.design_kit(&at)).await?)
            }
            m::DESIGN_HISTORY => {
                let at = self.locate(&params(p)?).await?;
                ok(blocking(move || store.history(&at)).await?)
            }
            m::DESIGN_SNAPSHOT_RESTORE => {
                let r: m::DesignSnapshotRef = params(p)?;
                let at = self.locate(&r.design).await?;
                // No save of a page, and no other snapshot, meanwhile.
                let pages = self.lock_of(&at, DesignLock::Pages);
                let _pages = pages.lock().await;
                let history = self.lock_of(&at, DesignLock::History);
                let _history = history.lock().await;
                // Never within the agent's turn, at work or asking the user,
                // its pages maybe half written.
                if self.design_agent_in_turn(&at).await? {
                    return Err(RpcError::new("busy", "Claude is changing the design; restore once it stops"));
                }
                // What is not kept yet is kept first, as edits by hand. They
                // are taken only once the restore is done: one that fails
                // leaves them, and their wait, as they were.
                let edits = self.pending_hand_edits(&at);
                let restoring = at.clone();
                let restored = blocking(move || store.restore_snapshot(&restoring, r.n, Take::EditsByHand(edits), now_ms())).await?;
                self.take_hand_edits(&at);
                ok(restored)
            }
            m::DESIGN_SETTLE => {
                let r: m::DesignSettle = params(p)?;
                let choice: Settle = serde_json::from_value(Value::String(r.choice.clone()))
                    .map_err(|_| RpcError::new("invalid_params", format!("unknown choice {}", r.choice)))?;
                let lock = self.design_lock(&r.workspace, &r.slug);
                let _held = lock.lock().await;
                blocking(move || store.settle(&r.workspace, &r.slug, &r.card, choice)).await?;
                ok(true)
            }
            _ => Err(RpcError::new("unknown_method", format!("unknown method {method}"))),
        }
    }

    /// Asks a design system's sync agent to build it, or to sync it again
    /// (X64). Its chat is reused while it exists; otherwise a new one starts,
    /// with the sources read only, in the Claude profile of the workspace
    /// that holds its first source (X95). A new chat starts in `mode`, or
    /// Accept edits without; a reused one keeps its own.
    async fn start_sync_agent(&self, workspace: &str, slug: &str, mode: Option<String>) -> anyhow::Result<u32> {
        use moonlet_core::design::{agent, anchor, store};
        // One start or sync at a time per system, so two never make two agents.
        let lock = self.design_lock(workspace, slug);
        let _held = lock.lock().await;
        // The folders and the chat come from the record moonlet keeps outside
        // the system's folder, never from files the agent can edit. Reading and
        // hashing the sources runs off the async workers.
        let (store, ws, sl) = (self.design.clone(), workspace.to_string(), slug.to_string());
        let (record, launch, name) = blocking(move || {
            let dir = store.system_dir(&ws, &sl)?.canonicalize()?;
            let config = store.config(&ws, &sl)?;
            let record = store.record(&ws, &sl)?;
            let mut sources = Vec::new();
            // Each a real folder inside its project, whatever the record says.
            for s in &record.sources {
                sources.push(store::source_root(s)?.display().to_string());
            }
            let bin = moonlet_cli_path()?;
            let synced = dir.join(anchor::FILE).is_file();
            let status = if synced { anchor::status(&dir, &store::source_roots(&record), &config.exceptions())? } else { Vec::new() };
            let task = if synced { agent::Task::Resync(&status) } else { agent::Task::Build };
            let launch = agent::sync_launch(&dir, &config, &sources, &bin, task)?;
            // The cards as they are now: what the user changed before this
            // sync is not among the changes it records.
            store.begin_sync(&ws, &sl)?;
            Ok((record, launch, config.name))
        })
        .await
        .map_err(|e| anyhow::anyhow!("{}", e.message))?;
        // What the chat starts with: a chat started with other folders or
        // rules (a source moved) is replaced, not reused.
        let fingerprint = format!("{}\n{}", launch.settings, launch.add_dirs.join("\n"));
        if let Some(id) = self.agent_of(workspace, slug) {
            if record.agent_launch.as_deref() == Some(fingerprint.as_str()) {
                // In the mode this sync gives, from this message on.
                if let Some(mode) = mode.filter(|m| self.chats.state(id).ok().and_then(|s| s.mode).as_deref() != Some(m.as_str())) {
                    self.chats.settings(id, None, None, Some(mode))?;
                }
                self.chats.send(id, &launch.prompt, &[])?;
                return Ok(id);
            }
            let _ = self.terminals.kill(id, true);
        }
        let tag = moonlet_proto::types::DesignAgent {
            kind: moonlet_proto::types::DesignAgentKind::Sync,
            workspace: workspace.to_string(),
            slug: slug.to_string(),
            name,
        };
        let profile = record.sources.first().and_then(|s| self.workspace_holding(&s.project));
        self.agent_chat(&launch, mode, tag, profile, |id| match id {
            Some(id) => self.design.set_agent(workspace, slug, id, &fingerprint),
            None => self.design.clear_agent(workspace, slug),
        })
    }

    /// The first workspace, in the account's order, whose sections hold
    /// `project`: whose Claude profile a library system's agent runs in
    /// (X95). None when no workspace holds it.
    fn workspace_holding(&self, project: &str) -> Option<String> {
        let sections = self.sessions.list_sections();
        self.sessions
            .list_workspaces()
            .into_iter()
            .find(|w| sections.iter().any(|s| w.section_ids.contains(&s.id) && s.project_ids.iter().any(|p| p == project)))
            .map(|w| w.id)
    }

    /// A design as `design.list` gives it (X65): its agent only while that
    /// chat is still its design's, with the agent's state and what it waits
    /// for from the user.
    fn design_info(&self, mut d: moonlet_proto::types::DesignInfo, terminals: &[moonlet_proto::types::TerminalInfo]) -> moonlet_proto::types::DesignInfo {
        use moonlet_proto::types::DesignKind;
        d.agent = match d.kind {
            DesignKind::Workspace => folder_agent(terminals, d.agent, Path::new(&d.path)),
            // A session design's agent is its session's (X65).
            DesignKind::Session => d.session.as_deref().and_then(|s| session_agent(terminals, s)),
            DesignKind::Project => None,
        };
        d.agent_state = d.agent.and_then(|id| terminals.iter().find(|t| t.id == id)).map(|t| t.agent_state);
        d.needs_you = d
            .agent
            .and_then(|id| self.chats.pending(id).ok())
            .and_then(|pending| moonlet_core::design::agent::needs_you(&pending));
        d
    }

    /// Starts a workspace design's agent (X65): Claude Code in the design's
    /// folder, in the workspace's Claude profile, with its design system's
    /// folder read only, and the brief with the design system's README and the
    /// design rules as its first message.
    /// `intro`, when given, is the first message's opening in place of the
    /// brief, such as what a copied design starts from. It starts in `mode`,
    /// or Accept edits without. A running agent is given back; a design
    /// whose last conversation was kept goes on from it instead (see
    /// [`Self::start_design_agent_with`]).
    async fn start_design_agent(&self, at: &DesignAt, intro: Option<String>, mode: Option<String>) -> anyhow::Result<u32> {
        Ok(self.start_design_agent_with(at, intro, mode, Conversation::Last).await?.0)
    }

    /// [`Self::start_design_agent`], which `conversation` says how to begin:
    /// `Last` goes on from the conversation kept for the design, if any,
    /// sending nothing until the user's next message; `New` (New
    /// conversation) stops a running agent, refused within its turn
    /// ([`DesignBusy`]), and forgets a kept conversation first. Gives the
    /// agent, and whether it started: not when it was running already.
    async fn start_design_agent_with(&self, at: &DesignAt, intro: Option<String>, mode: Option<String>, conversation: Conversation) -> anyhow::Result<(u32, bool)> {
        use moonlet_core::design::agent;
        use moonlet_proto::types::{DesignAgent, DesignAgentKind};
        let lock = self.lock_of(at, DesignLock::Agent);
        let _held = lock.lock().await;
        let Place::Workspace(workspace) = at.place.clone() else {
            anyhow::bail!("a session design's agent is its session's");
        };
        // One agent a design: a start racing another gives the one running.
        let fresh = conversation == Conversation::New;
        if let Some(running) = self.design_agent(at).await.map_err(|e| anyhow::anyhow!("{}", e.message))? {
            if !fresh {
                return Ok((running.id, false));
            }
            // Under the lock, so no turn starts between the look and the stop.
            if matches!(running.agent_state, moonlet_proto::types::AgentState::Working | moonlet_proto::types::AgentState::Blocked) {
                return Err(DesignBusy.into());
            }
            let _ = self.terminals.kill(running.id, true);
        }
        let kept = {
            let (store, design) = (self.design.clone(), at.clone());
            blocking(move || {
                if fresh {
                    store.forget_conversation(&design)?;
                    return Ok(None);
                }
                // One that cannot be read is not gone on from: a new one starts.
                Ok(store.kept_conversation(&design).unwrap_or_else(|e| {
                    tracing::warn!("design {}'s kept conversation cannot be read, so a new one starts: {e:#}", design.slug);
                    None
                }))
            })
            .await
            .map_err(|e| anyhow::anyhow!("{}", e.message))?
        };
        let slug = at.slug.clone();
        // The folders come from the store, never from what the agent edits:
        // `design.toml` names the design system, the library's (X95).
        let (store, ws, design) = (self.design.clone(), workspace.clone(), at.clone());
        let (launch, name, source) = blocking(move || {
            let dir = design.folder().canonicalize()?;
            let mut config = store.design_config(&design)?;
            if let Some(intro) = intro {
                config.brief = intro;
            }
            let system = store.system_dir(&ws, &config.system)?.canonicalize()?;
            let readme = store.readme(&ws, &config.system)?;
            let source = store.record(&ws, &config.system)?.sources.first().map(|s| s.project.clone());
            let launch = agent::design_launch(&dir, &config, &system, &readme, &moonlet_cli_path()?)?;
            Ok((launch, config.name, source))
        })
        .await
        .map_err(|e| anyhow::anyhow!("{}", e.message))?;
        let tag = DesignAgent { kind: DesignAgentKind::Design, workspace: workspace.clone(), slug: slug.clone(), name };
        // A shared design has no workspace (X95): its system's first source's.
        let profile = if workspace == LIBRARY { source.and_then(|p| self.workspace_holding(&p)) } else { Some(workspace.clone()) };
        let Some(kept) = kept else {
            return self.agent_chat(&launch, mode, tag, profile, |id| self.design.set_design_agent(at, id)).map(|id| (id, true));
        };
        // Its kept conversation, in the folder it is in now.
        let info = self.chats.create_moved(agent_chat_create(&launch, mode, tag, profile)?, kept.state, &kept.cwd, kept.claude.as_deref().map(Path::new))?;
        // The chat has it now: a kept one left behind would be gone on from again later.
        if let Err(e) = self.design.set_design_agent(at, Some(info.id)).and_then(|()| self.design.forget_conversation(at)) {
            let _ = self.design.set_design_agent(at, None);
            let _ = self.terminals.kill(info.id, true);
            return Err(e);
        }
        // What it referred to, it refers to still (X114): the copies are
        // this chat's now, and its next message says where.
        let (mut lost, mut found) = (Vec::new(), Vec::new());
        for artifact in kept.refs {
            let line = match self.attach_to_chat(info.id, &artifact).await {
                Ok(v) => v["line"].as_str().unwrap_or_default().to_string(),
                // It moved or was deleted while no chat had the conversation.
                Err(e) => {
                    tracing::warn!(chat = info.id, artifact, "a design's agent no longer refers to an artifact: {}", e.message);
                    lost.push(format!("An artifact you referred to moved or was deleted, and its copy is gone: {artifact}"));
                    continue;
                }
            };
            found.push(line);
        }
        // The notes lead, as the app reads a message (`sentArtifacts`).
        for line in lost.iter().chain(&found) {
            self.tell_referrer(&moonlet_core::artifact::refs::chat_key(info.id), line);
        }
        Ok((info.id, true))
    }

    /// Stops the chat `agent` of workspace design `at`, keeping its
    /// conversation for the design's next agent to go on from (X65).
    fn stop_design_chat(&self, at: &DesignAt, agent: &moonlet_proto::types::TerminalInfo) {
        match self.chats.state(agent.id) {
            Ok(state) => {
                // Resolved while the folder is there, as Claude Code named its transcript's folder.
                let cwd = std::fs::canonicalize(&agent.cwd).map(|p| p.display().to_string()).unwrap_or_else(|_| agent.cwd.clone());
                let claude = self.chats.claude_folder(agent.id).ok().map(|p| p.display().to_string());
                let refs = self.refs.of(&moonlet_core::artifact::refs::chat_key(agent.id)).into_iter().map(|r| r.id).collect();
                let kept = moonlet_core::design::designs::KeptConversation { cwd, claude, refs, state };
                if let Err(e) = self.design.keep_conversation(at, &kept) {
                    tracing::warn!("design {}'s conversation is not kept: {e:#}", at.slug);
                }
            }
            Err(e) => tracing::warn!("design {}'s conversation is not kept: {e:#}", at.slug),
        }
        let _ = self.terminals.kill(agent.id, true);
    }

    /// Starts the chat of a Design mode agent (X64, X65): Claude Code, with
    /// no session, in the Claude profile of workspace `profile` (the default
    /// one without), started as `launch` says, in `mode` when given, and tagged so. `record` saves the chat as its
    /// system's or design's agent (`Some`), or forgets it (`None`); then the
    /// chat gets `launch.prompt` as its first message. When saving the record
    /// or sending that message fails, the chat is stopped and removed and the
    /// record forgotten, so a failed start leaves no agent behind.
    fn agent_chat(
        &self,
        launch: &moonlet_core::design::agent::Launch,
        mode: Option<String>,
        tag: moonlet_proto::types::DesignAgent,
        profile: Option<String>,
        record: impl Fn(Option<u32>) -> anyhow::Result<()>,
    ) -> anyhow::Result<u32> {
        let info = self.chats.create(agent_chat_create(launch, mode, tag, profile)?)?;
        let id = info.id;
        let started = record(Some(id)).and_then(|()| {
            self.chats.send(id, &launch.prompt, &[]).inspect_err(|_| {
                let _ = record(None);
            })
        });
        if started.is_err() {
            let _ = self.terminals.kill(id, true);
        }
        started.map(|()| id)
    }

    /// Has the app render every card of a design system, one at a time, and
    /// writes what it found to `.cache/render-check.json` (X64). A card the
    /// app could not render is `bad`, with why; without the app, nothing is
    /// written and it fails with `NoApp`.
    async fn render_check(&self, workspace: &str, slug: &str) -> Result<moonlet_core::design::render::RenderCounts, crate::render::RenderError> {
        use crate::render::{Ask, RenderError};
        use moonlet_core::design::render::RenderResult;
        if !self.renders.has_app() {
            return Err(RenderError::NoApp);
        }
        let (store, ws, sl) = (self.design.clone(), workspace.to_string(), slug.to_string());
        let cards = blocking(move || store.render_cards(&ws, &sl)).await.map_err(RenderError::Failed)?;
        let mut results = Vec::new();
        for card in cards {
            let ask = Ask {
                workspace: workspace.to_string(),
                slug: slug.to_string(),
                path: card.path.clone(),
                viewport: card.viewport,
                variant: None,
                want: m::RenderWant::Metrics,
            };
            let answer = match self.renders.render(ask).await {
                Ok(done) => done.metrics(),
                Err(RenderError::NoApp) => return Err(RenderError::NoApp),
                Err(e) => Err(e.to_string()),
            };
            results.push(RenderResult::new(card.path, answer));
        }
        let (store, ws, sl) = (self.design.clone(), workspace.to_string(), slug.to_string());
        blocking(move || store.write_render_check(&ws, &sl, &results)).await.map_err(RenderError::Failed)
    }

    /// The lock of one design system (see `design_locks`): the library's
    /// (X95), one lock whatever workspace a call names.
    fn design_lock(&self, _workspace: &str, slug: &str) -> Arc<tokio::sync::Mutex<()>> {
        self.design_locks.lock().unwrap().entry(design_key(LIBRARY, slug)).or_default().clone()
    }

    /// One of a design's locks (X65), by what it guards (see [`DesignLock`]).
    /// A design's key has a `w/` or `s/` and two `/`s more than a design
    /// system's `<workspace>/<slug>`, so the two never meet.
    fn lock_of(&self, at: &DesignAt, what: DesignLock) -> Arc<tokio::sync::Mutex<()>> {
        self.design_locks.lock().unwrap().entry(format!("{}#{what:?}", at.key())).or_default().clone()
    }

    /// Finds a design (X65): the one resolver every design RPC goes
    /// through, which gives its folders and its key.
    async fn locate(&self, r: &m::DesignRef) -> Result<DesignAt, RpcError> {
        let store = self.design.clone();
        match r.clone() {
            m::DesignRef::Workspace { workspace, slug } => {
                self.workspace_exists(&workspace)?;
                blocking(move || store.workspace_design(&workspace, &slug)).await
            }
            m::DesignRef::Session { session, slug } => {
                // Another member's session: this member's copy, read only (X128).
                if self.session_copy_owner(&session).is_some() {
                    return blocking(move || {
                        let shelf = store.copy_shelf(&session)?;
                        moonlet_core::design::session::session_design_on(&session, &[shelf], &slug)
                    })
                    .await;
                }
                let (s, shelves) = self.design_session(&session)?;
                self.workspace_exists(s.workspace_id.as_deref().unwrap_or_default())?;
                blocking(move || moonlet_core::design::session::session_design_on(&session, &shelves, &slug)).await
            }
        }
    }

    /// Refuses a workspace moonlet does not have. The library (X95) is one:
    /// its systems' agents run in its folders and name it.
    fn workspace_exists(&self, workspace: &str) -> Result<(), RpcError> {
        if workspace != LIBRARY && !self.sessions.list_workspaces().iter().any(|w| w.id == workspace) {
            return Err(RpcError::new("invalid_params", format!("no workspace \"{workspace}\"")));
        }
        Ok(())
    }

    /// Moves design `slug` of `from` into `into` (X95): into the library to
    /// share it, out of it to stop sharing it. Refused while its agent
    /// works; otherwise its agent stops, and its next message starts it in
    /// the new place. This member's copy entry and its record follow it
    /// (X71). Gives its slug there.
    async fn move_design_to(&self, from: &str, slug: &str, into: &str) -> Result<String, RpcError> {
        use moonlet_core::design::replica::Item;
        use moonlet_proto::types::AgentState;
        let at = self
            .locate(&m::DesignRef::Workspace { workspace: from.to_string(), slug: slug.to_string() })
            .await?;
        let lock = self.lock_of(&at, DesignLock::Agent);
        let _held = lock.lock().await;
        let pages = self.lock_of(&at, DesignLock::Pages);
        let _pages = pages.lock().await;
        let history = self.lock_of(&at, DesignLock::History);
        let _history = history.lock().await;
        if let Some(agent) = self.design_agent(&at).await? {
            if matches!(agent.agent_state, AgentState::Working | AgentState::Blocked) {
                return Err(RpcError::new("busy", "its agent is working: try again when it is done"));
            }
            self.stop_design_chat(&at, &agent);
        }
        self.take_hand_edits(&at);
        let (store, f, s, i) = (self.design.clone(), from.to_string(), slug.to_string(), into.to_string());
        let to = blocking(move || store.move_design_between(&f, &i, &s)).await?;
        if let Err(e) = self.copies.moved(&Item::design(from, slug), &Item::design(into, &to)).await {
            tracing::warn!("cannot note where design {slug} moved: {e:#}");
        }
        // The sessions that refer to it follow it (X114).
        if let Err(e) = self.refs.rename_id(&workspace_design_id(from, slug), &workspace_design_id(into, &to)) {
            tracing::warn!("references to design {slug} did not follow it: {e:#}");
        }
        Ok(to)
    }

    /// The workspace a design is in: a workspace design's own, a session
    /// design's session's.
    fn workspace_of(&self, at: &DesignAt) -> String {
        match &at.place {
            Place::Workspace(w) => w.clone(),
            Place::Session(s) => self.sessions.session(s).ok().and_then(|s| s.workspace_id).unwrap_or_default(),
        }
    }

    /// A session that may hold session designs (X65), and where they are:
    /// its own folder under `~/.moonlet/design/.sessions/` when it has one
    /// (X101), then its worktree's design folder, from the worktree's own
    /// config. Each is watched.
    fn design_session(&self, id: &str) -> Result<(moonlet_proto::types::Session, Vec<moonlet_core::design::session::Shelf>), RpcError> {
        let s = self.sessions.session(id).map_err(|_| RpcError::new("invalid_params", format!("no session \"{id}\"")))?;
        let config = moonlet_core::session::read_config(Path::new(&s.path));
        let folder = moonlet_core::design::session::design_folder(&config).map_err(|e| RpcError::new("invalid_params", format!("{e:#}")))?;
        let shelves = self.design.session_shelves(&s.id, Path::new(&s.path), &folder);
        for shelf in &shelves {
            self.watch_session_designs(&s, shelf);
        }
        Ok((s, shelves))
    }

    /// Where a new session design of `s` is made (X101): its own folder
    /// when its project keeps its session designs in moonlet, else its
    /// worktree's design folder. A session whose agent was not given its
    /// folder as it started gets it from its next message, and is told so.
    fn new_design_shelf(&self, s: &moonlet_proto::types::Session) -> Result<moonlet_core::design::session::Shelf, RpcError> {
        let project = self.sessions.list_projects().into_iter().find(|p| p.id == s.project_id);
        let in_moonlet = project
            .is_some_and(|p| moonlet_core::design::session::keeps_in_moonlet(&moonlet_core::session::read_config(Path::new(&p.path))));
        let folder = moonlet_core::design::session::design_folder(&moonlet_core::session::read_config(Path::new(&s.path)))
            .map_err(|e| RpcError::new("invalid_params", format!("{e:#}")))?;
        match self.design.new_design_shelf(&s.id, Path::new(&s.path), &folder, in_moonlet) {
            Ok(shelf) => Ok(shelf),
            Err(e) if e.is::<moonlet_core::design::session::NoSessionDir>() => {
                let dir = self.design.make_session_dir(&s.id, s.workspace_id.as_deref().unwrap_or_default()).map_err(internal)?;
                for t in self.terminals.list() {
                    if t.session_id.as_deref() == Some(s.id.as_str()) && t.chat && t.agent.as_deref() == Some("claude") {
                        let _ = self.chats.add_dir(t.id, &dir.display().to_string());
                    }
                }
                Err(RpcError::new("invalid_params", e.to_string()))
            }
            Err(e) => Err(RpcError::new("invalid_params", format!("{e:#}"))),
        }
    }

    /// Watches where an open session keeps its session designs, a shelf of
    /// its worktree or its own folder (X101), for their changes, and
    /// announces them as `design.changed` with the design, its session and
    /// its workspace (X65). A design folder not there yet is watched for
    /// from the nearest folder above it, so a design another tool makes
    /// there later is announced too. Every design call that reaches a
    /// session's designs, and their listing, starts it, so once the session
    /// is unarchived it starts again as the app lists the designs; after a
    /// restart the daemon starts it (see `watch_saved_session_designs`). An
    /// archived session's designs are not watched (see
    /// `prune_session_watches`).
    fn watch_session_designs(&self, s: &moonlet_proto::types::Session, shelf: &moonlet_core::design::session::Shelf) {
        let (worktree, folder) = (shelf.root.as_path(), shelf.folder.as_str());
        let roots = [worktree.join(folder), worktree.join(moonlet_core::design::session::SIDE_DIR)];
        let mut watches = self.session_watches.lock().unwrap();
        let key = (s.id.clone(), shelf.root.clone());
        // A watch started while a folder was not there arms it only once
        // the watch hears it made; a design call coming once both are there
        // while it has not armed them yet starts the watch again, armed on
        // them before it returns.
        let there = roots.iter().all(|r| r.is_dir());
        if s.archived || watches.get(&key).is_some_and(|w| !there || roots.iter().all(|r| w.watches_whole(r))) {
            return;
        }
        let (terminals, workspace, session) = (self.terminals.clone(), s.workspace_id.clone(), s.id.clone());
        let copies = self.copies.clone();
        let watching = moonlet_core::design::watch::start_session(worktree, folder, move |changes| {
            // Its copies on the other members follow (X128).
            if !changes.is_empty() {
                copies.session_changed(&session);
                copies.kick();
            }
            for c in changes {
                let data = serde_json::json!({"workspace": workspace, "system": null, "design": c.design, "session": session, "paths": c.paths});
                terminals.emit(Message::event(m::EV_DESIGN_CHANGED, data));
            }
        });
        match watching {
            Ok(watching) => {
                watches.insert(key, watching);
            }
            Err(e) => tracing::warn!("cannot watch the designs of session {}: {e:#}", s.id),
        }
    }

    /// Watches the designs of every open session that has session designs,
    /// a `.moonlet/design/` in its worktree (X65), as the daemon starts, so
    /// after a restart their edits are announced before any design call.
    pub fn watch_saved_session_designs(&self) {
        for s in self.sessions.list_sessions() {
            if !s.archived
                && (Path::new(&s.path).join(moonlet_core::design::session::SIDE_DIR).is_dir()
                    || self.design.session_dir(&s.id).is_ok_and(|d| d.is_dir()))
                && let Err(e) = self.design_session(&s.id)
            {
                tracing::warn!("cannot watch the designs of session {}: {}", s.id, e.message);
            }
        }
    }

    /// Turns the designs kept in moonlet by sessions that are archived or
    /// gone into workspace designs (X101); one that cannot be moved yet is
    /// logged and tried again at the next archive or start.
    pub async fn adopt_session_designs(&self) {
        let store = self.design.clone();
        let Ok(dirs) = blocking(move || store.session_dirs()).await else { return };
        let ended = self.sessions.ended_sessions();
        for id in dirs {
            match self.sessions.session(&id) {
                Ok(s) if !s.archived => continue,
                // One handed to another member lives on there (X128): its
                // designs stay until the account says it ended.
                Err(_) if self.sessions.session_record(&id).is_some() && !ended.contains(&id) => continue,
                _ => {}
            }
            let (store, session) = (self.design.clone(), id.clone());
            match blocking(move || store.adopt_session_designs(&session, now_ms())).await {
                Ok(done) => {
                    // The sessions that refer to them follow them (X114).
                    let moved: Vec<DesignCopy> = done.moved.iter().map(|(from, to)| DesignCopy { workspace: done.workspace.clone(), from: from.clone(), to: to.clone() }).collect();
                    self.follow_design_copies(&id, &moved);
                    for (slug, error) in &done.left {
                        tracing::warn!("cannot move design {slug} of session {id} into its workspace: {error}");
                    }
                }
                Err(e) => tracing::warn!("cannot move the designs of session {id}: {}", e.message),
            }
        }
    }

    /// Copies the designs in session `id`'s worktree into its workspace as
    /// workspace designs (X114). One that cannot be copied is logged and
    /// stays in the branch.
    async fn copy_worktree_designs(&self, id: &str) -> Vec<DesignCopy> {
        let Ok((s, shelves)) = self.design_session(id) else { return Vec::new() };
        let Some(workspace) = s.workspace_id.clone() else { return Vec::new() };
        // Only the worktree's: those kept in moonlet move on their own (X101).
        let shelves: Vec<_> = shelves.into_iter().filter(|sh| sh.root == Path::new(&s.path)).collect();
        let (store, sid, ws) = (self.design.clone(), s.id.clone(), workspace.clone());
        let copied = blocking(move || {
            let mut copied = Vec::new();
            for d in store.session_designs_on(&sid, &shelves, &ws)? {
                let at = match moonlet_core::design::session::session_design_on(&sid, &shelves, &d.slug) {
                    Ok(at) => at,
                    Err(e) => {
                        tracing::warn!("cannot find design {} of session {sid}: {e:#}", d.slug);
                        continue;
                    }
                };
                match store.copy_design_to(&at, &ws, now_ms()) {
                    Ok(to) => copied.push(DesignCopy { workspace: ws.clone(), from: d.slug.clone(), to }),
                    Err(e) => tracing::warn!("cannot make design {} of session {sid} a workspace design: {e:#}", d.slug),
                }
            }
            Ok(copied)
        })
        .await;
        copied.unwrap_or_else(|e| {
            tracing::warn!("cannot list the designs of session {id}: {}", e.message);
            Vec::new()
        })
    }

    /// Removes copies made for an archive that then failed (X114).
    async fn drop_design_copies(&self, copied: &[DesignCopy]) {
        for c in copied {
            let (store, ws, slug) = (self.design.clone(), c.workspace.clone(), c.to.clone());
            let removed = blocking(move || {
                let at = store.workspace_design(&ws, &slug)?;
                store.remove_design(&at)
            })
            .await;
            if let Err(e) = removed {
                tracing::warn!("cannot remove a design copied for an archive that failed: {}", e.message);
            }
        }
    }

    /// The sessions that refer to session `session`'s designs now refer to
    /// their workspace designs (X114).
    fn follow_design_copies(&self, session: &str, copied: &[DesignCopy]) {
        for DesignCopy { workspace: ws, from, to } in copied {
            use moonlet_core::artifact::{DesignHome, design_id};
            if let Err(e) = self.refs.rename_id(&design_id(&DesignHome::Session(session.to_string()), from), &design_id(&DesignHome::Workspace(ws.clone()), to)) {
                tracing::warn!("references to design {from} did not follow it to the workspace: {e:#}");
            }
        }
    }

    /// Stops watching the designs of sessions that are archived or gone
    /// (X65): their watches end with them.
    fn prune_session_watches(&self) {
        let open: std::collections::HashSet<String> =
            self.sessions.list_sessions().into_iter().filter(|s| !s.archived).map(|s| s.id).collect();
        self.session_watches.lock().unwrap().retain(|(id, _), _| open.contains(id));
    }

    /// A session design as `design.list` gives it: with its session and
    /// project, and whether its design system was synced since it pinned it.
    async fn session_design_info(&self, at: DesignAt) -> Result<moonlet_proto::types::DesignInfo, RpcError> {
        let Place::Session(session) = at.place.clone() else {
            return Err(internal("not a session design"));
        };
        let s = self.sessions.session(&session).map_err(internal)?;
        let (store, ws) = (self.design.clone(), s.workspace_id.clone().unwrap_or_default());
        let mut d = blocking(move || Ok(store.session_design_info(&at, &ws))).await?;
        d.project = Some(s.project_id);
        Ok(self.design_info(d, &self.terminals.list()))
    }

    /// The session designs of a workspace's open sessions (X65). A session
    /// whose designs cannot be listed is left out, and logged.
    async fn session_designs_of_workspace(&self, workspace: &str) -> Vec<moonlet_proto::types::DesignInfo> {
        let mut out = Vec::new();
        for s in self.sessions.list_sessions() {
            if s.archived || s.workspace_id.as_deref() != Some(workspace) {
                continue;
            }
            let Ok((_, shelves)) = self.design_session(&s.id) else { continue };
            let id = s.id.clone();
            let (store, ws) = (self.design.clone(), workspace.to_string());
            let listed = blocking(move || {
                let mut out = store.session_designs_on(&s.id, &shelves, &ws)?;
                for d in &mut out {
                    d.project = Some(s.project_id.clone());
                }
                Ok(out)
            })
            .await;
            match listed {
                Ok(list) => out.extend(list),
                Err(e) => tracing::warn!("cannot list the designs of session {id}: {}", e.message),
            }
        }
        // Then the copies of other members' sessions' designs (X128).
        let copies = self.copies.clone();
        let owners = tokio::task::spawn_blocking(move || copies.session_copy_owners()).await.unwrap_or_default();
        for (session, (ws, _, _)) in owners {
            if ws != workspace || self.sessions.session(&session).is_ok() {
                continue;
            }
            let project = self.copied_session_project(&session);
            let (store, ws, id) = (self.design.clone(), workspace.to_string(), session.clone());
            let listed = blocking(move || {
                let shelf = store.copy_shelf(&session)?;
                let mut out = store.session_designs(&session, &shelf.root, &shelf.folder, &ws)?;
                for d in &mut out {
                    d.project = project.clone();
                }
                Ok(out)
            })
            .await;
            match listed {
                Ok(list) => out.extend(list),
                Err(e) => tracing::warn!("cannot list the copied designs of session {id}: {}", e.message),
            }
        }
        out
    }

    /// This member's project of another member's session (X128): the one
    /// with the identity its account record names.
    fn copied_session_project(&self, session: &str) -> Option<String> {
        let record = self.sessions.session_record(session)?;
        let project = record.get("project")?;
        let identity = moonlet_proto::types::ProjectIdentity {
            origin: project.get("origin").and_then(Value::as_str).map(String::from),
            root: project.get("root").and_then(Value::as_str).map(String::from),
        };
        self.sessions
            .list_projects()
            .into_iter()
            .find(|p| moonlet_core::identity::same_project(&p.identity, &identity))
            .map(|p| p.id)
    }

    /// Who runs a session this member holds copies of the designs of
    /// (X128), when it runs elsewhere: `{worker, name}`.
    /// A session this member does not run, whose designs the account's
    /// records name, is another member's: its designs here are copies even
    /// when what this member notes of them cannot be read (SAN-17), then
    /// from "another member".
    fn session_copy_owner(&self, session: &str) -> Option<(String, String, bool)> {
        if self.sessions.session(session).is_ok() {
            return None;
        }
        if let Some((_, worker, name)) = self.copies.session_copy_owners().remove(session) {
            return Some((worker, name, false));
        }
        if !self.copies.session_records().values().any(|r| r.session == session) {
            return None;
        }
        // What this member notes of its copies cannot tell: the account's
        // record of the session can, unless it names this Mac, whose own
        // session is then gone from here.
        let me = self.link.info().worker.id;
        let owner = self
            .sessions
            .session_record(session)
            .and_then(|r| r.get("owner").and_then(Value::as_str).map(String::from))
            .filter(|o| *o != me);
        Some(match owner {
            Some(o) => {
                let name = self.sessions.member_names().remove(&o).unwrap_or_else(|| o.clone());
                (o, name, false)
            }
            None => (String::new(), "another member".into(), false),
        })
    }

    /// The projects in a workspace's sections, each once.
    fn workspace_projects(&self, workspace: &str) -> Vec<moonlet_proto::types::Project> {
        let Some(ws) = self.sessions.list_workspaces().into_iter().find(|w| w.id == workspace) else { return Vec::new() };
        let ids: std::collections::BTreeSet<String> = self
            .sessions
            .list_sections()
            .into_iter()
            .filter(|s| ws.section_ids.contains(&s.id))
            .flat_map(|s| s.project_ids)
            .collect();
        self.sessions.list_projects().into_iter().filter(|p| ids.contains(&p.id)).collect()
    }

    /// The project designs of a workspace's projects (X65): their session
    /// designs merged into their base branches, read from git's objects. A
    /// project whose designs cannot be read is left out, and logged.
    async fn project_designs_of_workspace(&self, workspace: &str) -> Vec<moonlet_proto::types::DesignInfo> {
        let mut out = Vec::new();
        for p in self.workspace_projects(workspace) {
            let repo = Path::new(&p.path);
            let Ok(folder) = moonlet_core::design::session::design_folder(&moonlet_core::session::read_config(repo)) else { continue };
            match moonlet_core::design::project::project_designs(repo, &p.base_branch, &folder, &p.id).await {
                Ok(list) => out.extend(list),
                Err(e) => tracing::debug!("no designs of project {}: {e:#}", p.id),
            }
        }
        out
    }

    /// Takes a snapshot of a design's pages and assets, if they changed
    /// since its last (X65), by one that holds the locks of its pages and
    /// history, so no save falls in it. A failure is logged: it never fails
    /// what took it.
    async fn snapshot(&self, at: &DesignAt, take: Take) {
        let (store, design) = (self.design.clone(), at.clone());
        if let Err(e) = blocking(move || store.take_snapshot(&design, take, now_ms())).await {
            tracing::warn!("cannot take a snapshot of {}: {}", at.key(), e.message);
        }
    }

    /// The terminal of a workspace design's agent, while that chat is
    /// still the design's (X65).
    async fn design_agent(&self, at: &DesignAt) -> Result<Option<moonlet_proto::types::TerminalInfo>, RpcError> {
        // A session design's agent is its session's (X65).
        let terminals = self.terminals.list();
        let agent = match &at.place {
            Place::Session(session) => session_agent(&terminals, session),
            Place::Workspace(_) => {
                let (store, design) = (self.design.clone(), at.clone());
                let recorded = blocking(move || Ok(store.design_record(&design)?.agent)).await?;
                folder_agent(&terminals, recorded, &at.folder())
            }
        };
        Ok(agent.and_then(|id| terminals.into_iter().find(|t| t.id == id)))
    }

    /// Whether a design's agent is within a turn: at work, or asking the
    /// user, as the snapshots' watch counts a turn (X65).
    async fn design_agent_in_turn(&self, at: &DesignAt) -> Result<bool, RpcError> {
        use moonlet_proto::types::AgentState;
        Ok(self.design_agent(at).await?.is_some_and(|t| matches!(t.agent_state, AgentState::Working | AgentState::Blocked)))
    }

    /// What a design's edits by hand not kept yet did, leaving them and
    /// their wait in place.
    fn pending_hand_edits(&self, at: &DesignAt) -> Vec<String> {
        self.hand_edits.lock().unwrap().get(&at.key()).map(HandEdits::all).unwrap_or_default()
    }

    /// Takes a design's edits by hand not kept yet, with what they did, and
    /// cancels the wait for them to stop; `None` when there are none.
    fn take_hand_edits(&self, at: &DesignAt) -> Option<Vec<String>> {
        let taken = self.hand_edits.lock().unwrap().remove(&at.key())?;
        if let Some(quiet) = &taken.quiet {
            quiet.abort();
        }
        Some(taken.all())
    }

    /// Takes the edits by hand a design's agent did not work during, as it
    /// starts a turn; `None` when there are none. Those saved while it
    /// worked stay, with their wait: the daemon heard it start after them,
    /// and they go with the turn's snapshot.
    fn take_hand_edits_before_turn(&self, at: &DesignAt) -> Option<Vec<String>> {
        let key = at.key();
        let mut all = self.hand_edits.lock().unwrap();
        let pending = all.get_mut(&key)?;
        if !pending.before {
            return None;
        }
        if pending.in_turn {
            let (during, before): (Vec<_>, Vec<_>) = std::mem::take(&mut pending.edits).into_iter().partition(|(in_turn, _)| *in_turn);
            pending.edits = during;
            pending.before = false;
            return Some(before.into_iter().map(|(_, e)| e).collect());
        }
        let taken = all.remove(&key)?;
        if let Some(quiet) = &taken.quiet {
            quiet.abort();
        }
        Some(taken.all())
    }

    /// A design's page saved by its editor (X65): what its edits did is
    /// kept for the snapshot, taken once its saves stop for
    /// [`EDITS_QUIET`], each save's wait cancelling the one before. The
    /// daemon sees every save, so the snapshot comes also when the app
    /// closes meanwhile. While the design's agent is within a turn, at work
    /// or asking the user, the wait takes nothing: the edits were kept as the agent started (see
    /// [`Self::snapshot_agent_turns`]), and any made since go with the
    /// turn's own snapshot, `in_turn`, even when the daemon hears the
    /// agent start only after them.
    fn edited_by_hand(self: &Arc<Self>, at: &DesignAt, edits: Vec<String>, in_turn: bool) {
        let key = at.key();
        let mut all = self.hand_edits.lock().unwrap();
        let pending = all.entry(key.clone()).or_default();
        pending.edits.extend(edits.into_iter().map(|e| (in_turn, e)));
        match in_turn {
            true => pending.in_turn = true,
            false => pending.before = true,
        }
        pending.saves += 1;
        if let Some(quiet) = pending.quiet.take() {
            quiet.abort();
        }
        let (d, at, saves) = (self.clone(), at.clone(), pending.saves);
        let quiet = tokio::spawn(async move {
            tokio::time::sleep(d.edits_quiet).await;
            // As a save holds them: one in progress ends first, its edits
            // with it, and the edits are read and taken only under them.
            let (pages, history) = (d.lock_of(&at, DesignLock::Pages), d.lock_of(&at, DesignLock::History));
            let _pages = pages.lock().await;
            let _history = history.lock().await;
            // Within the agent's turn, at work or asking the user, its pages
            // may be half written: the turn keeps them.
            if d.design_agent_in_turn(&at).await.unwrap_or(false) {
                return;
            }
            let edits = {
                let mut all = d.hand_edits.lock().unwrap();
                // A later save waits on.
                if all.get(&key).is_none_or(|e| e.saves != saves) {
                    return;
                }
                all.remove(&key).map(|e| e.all()).unwrap_or_default()
            };
            d.snapshot(&at, Take::EditsByHand(edits)).await;
        });
        pending.quiet = Some(quiet.abort_handle());
    }

    /// What `moonlet session archive` may archive (X22): another live
    /// session of this host whose agent is not at work, as the host's Git
    /// settings keep or remove its folder, its branch always kept so
    /// Restore brings it back, and never when that would lose work found
    /// only in its folder. Returns the archive it may do, whatever the
    /// request asked of the folder and branch; refused otherwise, for the
    /// user to archive it in moonlet.
    async fn agent_archive(&self, conn: &Conn, id: String) -> Result<m::SessionArchive, RpcError> {
        use moonlet_core::auto_archive::{Plan, lost_work};
        let forbidden = |why: String| Err(RpcError::new("forbidden", why));
        let s = self.sessions.session(&id).map_err(|e| RpcError::new("not_found", format!("{e:#}")))?;
        if s.archived {
            return Err(RpcError::new("invalid_params", format!("{} is already archived", s.name)));
        }
        if s.owner.is_some() {
            return forbidden(format!("{} runs on another Mac; archive it there", s.name));
        }
        let own = match self.calling_terminal(conn).await? {
            Some(t) => self.terminals.list().into_iter().find(|i| i.id == t).and_then(|i| i.session_id),
            None => None,
        };
        if own.as_deref() == Some(s.id.as_str()) {
            return forbidden("an agent does not archive its own session; tell the user it is done".into());
        }
        if self.busy_reason(&s.id).is_some() {
            return forbidden(format!("{} is still working; wait with `moonlet session wait {}`, then archive it", s.name, s.id));
        }
        let settings = self.git_settings();
        let remove_worktree = settings.archive_worktree == moonlet_proto::types::WorktreeOnArchive::Remove;
        if remove_worktree && Path::new(&s.path).exists() {
            let work = git::unpushed(Path::new(&s.path), Some(&s.branch), None).await.map_err(internal)?;
            let plan = Plan { pr: 0, merged: false, remove_worktree: true, delete_branch: false, delete_remote: false };
            if let Some(lost) = lost_work(&plan, &work) {
                return forbidden(format!(
                    "archiving {} would lose {lost}; commit and push it first, or ask the user to archive it in moonlet",
                    s.name
                ));
            }
        }
        Ok(m::SessionArchive { id, remove_worktree, delete_branch: false, delete_remote: false, merged_head: None })
    }

    /// What `moonlet session restore` may restore (X22): an archived
    /// session of this host, as the app's Restore does. A live session is
    /// refused, since restoring one would open a new tab in it, and so is a
    /// copy another Mac runs.
    fn agent_may_unarchive(&self, id: &str) -> Result<(), RpcError> {
        let s = self.sessions.session(id).map_err(|e| RpcError::new("not_found", format!("{e:#}")))?;
        if !s.archived {
            return Err(RpcError::new("invalid_params", format!("{} is not archived", s.name)));
        }
        if s.owner.is_some() {
            return Err(RpcError::new("forbidden", format!("{} runs on another Mac; restore it there", s.name)));
        }
        Ok(())
    }

    /// Archives a session as `session.archive` does: its copies, routed
    /// commands, reads and designs follow.
    async fn archive_session(&self, r: m::SessionArchive) -> anyhow::Result<moonlet_proto::types::SessionArchived> {
        let id = r.id.clone();
        // Its live copies go once it is archived, never holding the
        // archive up; what they need is read first (X60).
        let archiving = self.sync.archiving(&id).await;
        // The designs in its worktree become workspace designs too,
        // copied before the worktree goes; the committed ones stay in
        // its branch (X114).
        // Only when the worktree goes: one kept keeps its designs.
        let worktree = self.sessions.session(&id).ok().map(|s| PathBuf::from(s.path));
        let copied = if r.remove_worktree { self.copy_worktree_designs(&id).await } else { Vec::new() };
        let done = match self.sessions.archive(r).await {
            Ok(done) => done,
            Err(e) => {
                // A worktree removed before the failure took its
                // designs with it: the copies are theirs now.
                if worktree.as_deref().is_some_and(Path::exists) {
                    self.drop_design_copies(&copied).await;
                } else {
                    self.follow_design_copies(&id, &copied);
                }
                return Err(e);
            }
        };
        self.follow_design_copies(&id, &copied);
        self.sync.archived(archiving);
        self.jobs.forget(&id);
        self.reads.clear_grant(&id);
        // It refers to nothing any more, and its copies go (X114).
        if let Err(e) = self.refs.forget_session(&id) {
            tracing::warn!(session = id, "ending an archived session's references failed: {e:#}");
        }
        // Its designs are watched again once it is unarchived.
        self.prune_session_watches();
        // Those it kept in moonlet become workspace designs (X101).
        self.adopt_session_designs().await;
        Ok(done)
    }

    /// Reads what the teammates spent and runs their scheduled routines
    /// (X132), every 15 seconds for the daemon's life.
    pub fn follow_team(self: &Arc<Self>) {
        let d = self.clone();
        tokio::spawn(async move {
            let mut tick = tokio::time::interval(std::time::Duration::from_millis(team_watch_unit()));
            loop {
                tick.tick().await;
                let sessions = d.sessions.clone();
                // A member's wiki of a workspace with team files on takes
                // its days from its central host, not from its own copy (X142 9a).
                let from_central: std::collections::HashSet<String> = if d.link.folders_host().is_some() && !d.link.info().worker.cloud && sessions.has_account() {
                    sessions.list_workspaces().into_iter().map(|w| w.id).filter(|ws| sessions.folder_on(&WIKI, ws)).collect()
                } else {
                    Default::default()
                };
                // Chats are read and files written: off the async workers.
                let _ = tokio::task::spawn_blocking(move || {
                    // A team from the account that could not be saved (X127).
                    sessions.save_team_again();
                    sessions.sample_team_spend();
                    let now = now_ms();
                    let offset = moonlet_core::team::local_offset_s(now);
                    sessions.run_due_routines(now, offset);
                    // Memory is gone through at night (X133).
                    sessions.run_nightly(now, offset);
                    // Each workspace's channels get a digest at 8:00 (X145).
                    sessions.make_digests(now, offset);
                    // Each workspace's wiki is copied once a day (X142).
                    sessions.copy_wikis(now, offset, &|ws| from_central.contains(ws));
                    // And its index catches up with its pages (X142 5f).
                    sessions.index_wikis();
                    // What a teammate's sessions ask goes to the teammate that approves it (X137).
                    if let Ok(bin) = moonlet_cli_path() {
                        // A new day ends a limit: what waited is sent (X145).
                        sessions.catch_up(&bin);
                        sessions.hand_session_asks(&bin);
                    }
                })
                .await;
                // What waits in a teammate's queue starts once it has room (X138).
                // On a task of its own: making a session takes a while, and
                // the tick's other work does not wait for it.
                if let Ok(bin) = moonlet_cli_path() {
                    let d = d.clone();
                    tokio::spawn(async move {
                        d.sessions.start_queued(&bin).await;
                    });
                }
            }
        });
    }

    /// Each workspace's wiki goes between the Macs (X142 8): a round
    /// [`wiki_quiet`] after a page change, every [`wiki_every`], at once
    /// after a wake, when the link comes up and when its first account
    /// exchange is done, and on the central host when it took a member's
    /// change. Every [`wiki_reread`] each page
    /// is read again, not only those whose size or times changed. Runs for
    /// the daemon's life, one round at a time.
    pub fn follow_wiki(self: &Arc<Self>) {
        let kick = self.wiki_kick.clone();
        let watch = moonlet_core::fs::Watchers::new(Arc::new({
            let kick = kick.clone();
            move |msg| {
                // Only a change a round can send: not a `.DS_Store`, an
                // editor's swap file or a file outside a wiki.
                if let Message::Event { name, data } = msg
                    && name == m::EV_FS_CHANGED
                    && let Ok(changed) = serde_json::from_value::<m::FsChanged>(data)
                    && changed.paths.iter().any(|p| {
                        std::path::Path::new(p).strip_prefix(&changed.root).is_ok_and(|rel| {
                            let rel = rel.to_string_lossy();
                            // The wiki below `.shared/`, and the team folders (X127).
                            rel.strip_prefix(".shared/").is_some_and(moonlet_core::team_memory::touches_wiki) || moonlet_core::team_folder::touches(&rel)
                        })
                    })
                {
                    kick.notify_one();
                }
            }
        }));
        // Back on the link: what changed meanwhile, at once.
        self.link.on_link_up({
            let (kick, folders) = (kick.clone(), self.member_folders.clone());
            move || {
                // Catching up until its next round is done (X142 10a).
                folders.link_back();
                kick.notify_one()
            }
        });
        // What the account's other hosts changed meanwhile, such as team
        // files turned on (X142 11): known only after the round the link's
        // return started.
        self.link.on_account_in_step({
            let kick = kick.clone();
            move || kick.notify_one()
        });
        let d = self.clone();
        tokio::spawn(async move {
            // Every workspace's wiki and team folder is under one folder:
            // watched once it is there, looked for every 2 s until then.
            let shared = d.sessions.team_root();
            let mut watching = false;
            // The Mac's steady clock: a wall clock set back never holds
            // the next full read off.
            let mut read_all_at = tokio::time::Instant::now();
            loop {
                if read_all_at.elapsed() >= wiki_reread() {
                    d.member_folders.read_all_again().await;
                    d.team_folders.read_all_again().await;
                    d.wiki_days.clear();
                    read_all_at = tokio::time::Instant::now();
                }
                let started = tokio::time::Instant::now();
                // On a task of its own: a panic ends that round, never the
                // wiki's loop.
                let round = d.clone();
                // Never the panic's words: they may name a page.
                if let Err(e) = tokio::spawn(async move { round.keep_team_folders().await }).await {
                    let how = if e.is_panic() { "it panicked" } else { "it was cancelled" };
                    tracing::warn!("a wiki round ended early: {how}");
                }
                let next = tokio::time::Instant::now() + wiki_every();
                loop {
                    if !watching {
                        watching = shared.is_dir() && watch.watch(&shared.display().to_string(), WIKI_WATCH_CLIENT).is_ok();
                    }
                    let until = if watching { next } else { next.min(tokio::time::Instant::now() + std::time::Duration::from_secs(2)) };
                    if tokio::time::timeout_at(until, kick.notified()).await.is_ok() || until >= next {
                        break;
                    }
                }
                // Whatever else changes meanwhile joins this round, and
                // rounds stay the gap apart.
                tokio::time::sleep(wiki_quiet()).await;
                tokio::time::sleep_until(started + wiki_gap()).await;
            }
        });
    }

    /// Warns that a purge stopped workspace `ws`'s wiki, once for each
    /// change of the purges: it stays so round after round (X142 11). Named
    /// by the workspace's id, which says no page.
    fn warn_of_stopped_wiki(&self, ws: &str, why: &str) {
        if self.wiki_stopped.first(ws, &self.sessions.folder_purges()) {
            tracing::warn!(workspace = %ws, "a wiki round did not complete: {why}");
        }
    }

    /// Reads workspace `ws`'s wiki index again, and its days, when a purge
    /// took pages of its wiki, which left them too (X142 12). `took` says
    /// whether one did, of a round or a purge alone: none for one that
    /// failed, which may have removed pages first, so any purge counts.
    fn wiki_purged(&self, ws: &str, took: Option<bool>) {
        if took.unwrap_or_else(|| !self.sessions.folder_purges().is_empty()) {
            self.sessions.reload_wiki_index(ws);
            self.wiki_days.clear();
        }
    }

    /// The purges this host knows, carried out on each workspace's wiki
    /// whose team files were turned off (X142 12), and on its team folder
    /// whose team sync was (X127): on its pages, store and days, with no
    /// round, its central host linked or not. In the wiki's loop, so never
    /// beside a round.
    async fn purge_folders_off(self: &Arc<Self>) {
        let purges = self.sessions.folder_purges();
        if purges.is_empty() {
            return;
        }
        let workspaces: Vec<String> = self.sessions.list_workspaces().into_iter().map(|w| w.id).collect();
        for ws in workspaces.iter().filter(|ws| self.sessions.folder_turned_off(&WIKI, ws)) {
            let Ok((shared, projects)) = self.sessions.wiki_shared(ws) else { continue };
            let (index_dir, index_name) = self.sessions.wiki_index_place(ws);
            let days_of = shared.clone();
            let spot = crate::team_files::Spot::Wiki { shared, projects, index_dir, index_name };
            let Some(went) = self.purge_folder_off(&WIKI, ws, spot, &workspaces, &purges).await else { continue };
            self.wiki_purged(ws, went);
            let (purges, days, ws) = (purges.clone(), self.wiki_days.clone(), ws.clone());
            let _ = tokio::task::spawn_blocking(move || days.apply_purges(&ws, &days_of, &purges)).await;
        }
        for ws in workspaces.iter().filter(|ws| self.sessions.folder_turned_off(&TEAM, ws)) {
            // Those whose home is another host too, which this one lists no
            // more: their folders are still here.
            let ids = self.sessions.team_on_log().teammates.into_iter().filter(|t| &t.workspace == ws && moonlet_core::team::is_team_id(&t.id)).map(|t| t.id).collect();
            let spot = crate::team_files::Spot::Team { root: self.sessions.team_root(), ids };
            self.purge_folder_off(&TEAM, ws, spot, &workspaces, &purges).await;
        }
    }

    /// [`Self::purge_folders_off`] on workspace `ws`'s folder of `kind`, at
    /// `spot`. Gives whether a page went, `Some(None)` when a page that stays
    /// or an error stopped it, or none when this host shares no account.
    async fn purge_folder_off(self: &Arc<Self>, kind: &'static moonlet_core::synced_store::FolderKind, ws: &str, spot: crate::team_files::Spot, workspaces: &[String], purges: &Arc<moonlet_core::synced_folder::Purges>) -> Option<Option<bool>> {
        let out = if self.link.info().central.is_some() {
            let clock = self.sessions.clock_fork()?;
            let leftovers = self.sessions.wiki_index_place(ws).0.join("sync-leftovers");
            let place = crate::team_files::Place { leftovers, team: self.sessions.team_root(), workspaces: workspaces.to_vec(), spot, authors: Default::default(), purges: purges.clone(), clock };
            let (out, clock) = self.member_folders.purge_alone(kind, ws, place).await;
            self.sessions.clock_join(&clock);
            out.map_err(|e| (e.is::<moonlet_core::synced_transfer::PurgeStopped>(), format!("{e:#}")))
        } else {
            let join = |clock: &moonlet_core::account::Log| self.sessions.clock_join(clock);
            let out = self.team_folders.purge_alone(kind, ws, || self.folder_account(), join, crate::team_files::OwnPlace { spot }).await;
            out.map_err(|e| (e.code == crate::team_files::PURGE_STOPPED, e.message))
        };
        let once = if kind.name == WIKI.name { ws.to_string() } else { format!("{}/{ws}", kind.name) };
        match &out {
            Ok(_) => {}
            // Named by the workspace's id, which says no page.
            Err((true, _)) if self.wiki_stopped.first(&once, purges) => {
                tracing::warn!(workspace = %ws, kind = kind.name, "a purge cannot remove a page of a wiki or team folder that does not sync now; tried again until it can");
            }
            Err((true, _)) => {}
            Err((false, why)) => tracing::info!(kind = kind.name, "the purges of a folder that does not sync now were not carried out: {why}"),
        }
        Some(out.ok())
    }

    /// One round of each workspace's wiki whose team files are on, with
    /// the central host, when this Mac is a member whose central host keeps
    /// synced folders; then every head waiting for its second is written
    /// and, after the night hour, each kept as the night's copy (X142 6c).
    async fn keep_team_folders(self: &Arc<Self>) {
        let live: Vec<String> = self.sessions.list_workspaces().into_iter().map(|w| w.id).collect();
        self.wiki_days.keep_workspaces(&moonlet_core::paths::home().join("wiki-days"), &live);
        self.sessions.keep_wiki_indexes(&live);
        crate::team_files::keep_records(&moonlet_core::paths::home().join("wiki-index"), &live);
        let cloud = self.link.info().worker.cloud;
        if let Some(host) = self.link.folders_host().filter(|_| !cloud && self.sessions.has_account()) {
            let workspaces: Vec<String> = self.sessions.list_workspaces().into_iter().map(|w| w.id).collect();
            for ws in workspaces.iter().filter(|ws| self.sessions.folder_on(&WIKI, ws)) {
                let Ok((shared, projects)) = self.sessions.wiki_shared(ws) else { continue };
                ensure_wiki_folders(&shared).await;
                // Test builds only: the first member round panics once, with
                // the message given (X142 10c).
                #[cfg(debug_assertions)]
                if let Ok(message) = std::env::var("MOONLET_TEST_WIKI_PANIC_ONCE") {
                    static PANICKED: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
                    if !PANICKED.swap(true, std::sync::atomic::Ordering::SeqCst) {
                        panic!("{message}");
                    }
                }
                let Some(clock) = self.sessions.clock_fork() else { continue };
                let (index_dir, index_name) = self.sessions.wiki_index_place(ws);
                let leftovers = index_dir.join("sync-leftovers");
                let day_records = index_dir.join(format!("wiki-days/{ws}.json"));
                let days_place = (shared.clone(), projects.clone());
                let place = crate::team_files::Place {
                    leftovers,
                    team: self.sessions.team_root(),
                    workspaces: workspaces.clone(),
                    spot: crate::team_files::Spot::Wiki { shared, projects, index_dir, index_name },
                    authors: Default::default(),
                    purges: self.sessions.folder_purges(),
                    clock,
                };
                let (out, clock) = self.member_folders.round(&WIKI, ws, place, host.clone()).await;
                self.sessions.clock_join(&clock);
                self.wiki_purged(ws, out.as_ref().ok().map(|round| round.purged));
                match out {
                    Ok(round) => {
                        if round.skipped > 0 {
                            tracing::warn!(skipped = round.skipped, "a wiki round could not write some pages");
                        }
                    }
                    // A workspace name says no page; the error names none.
                    Err(e) if e.is::<moonlet_core::synced_transfer::PurgeStopped>() => self.warn_of_stopped_wiki(ws, &format!("{e:#}")),
                    Err(e) => tracing::info!("a wiki round did not complete: {e:#}"),
                }
                // Its copies by day are the central host's (X142 9a).
                let (shared, projects) = days_place;
                let purges = self.sessions.folder_purges();
                {
                    let (shared, purges, days, ws) = (shared.clone(), purges.clone(), self.wiki_days.clone(), ws.clone());
                    let _ = tokio::task::spawn_blocking(move || days.apply_purges(&ws, &shared, &purges)).await;
                }
                if let Err(e) = crate::team_files::follow_days(ws, day_records, shared, projects, purges, &host, &self.wiki_days).await {
                    tracing::info!("the wiki's days did not catch up: {e:#}");
                }
            }
            // Each workspace's team folder with team sync on (X127).
            for ws in workspaces.iter().filter(|ws| self.sessions.folder_on(&TEAM, ws)) {
                let Some(spot) = self.team_folders_made(ws) else { continue };
                let Some(clock) = self.sessions.clock_fork() else { continue };
                let leftovers = self.sessions.wiki_index_place(ws).0.join("sync-leftovers");
                let place = crate::team_files::Place { leftovers, team: self.sessions.team_root(), workspaces: workspaces.clone(), spot, authors: self.sessions.folder_authors(), purges: self.sessions.folder_purges(), clock };
                let (out, clock) = self.member_folders.round(&TEAM, ws, place, host.clone()).await;
                self.sessions.clock_join(&clock);
                match out {
                    Ok(round) if round.skipped > 0 => tracing::warn!(skipped = round.skipped, "a team folder round could not write some files"),
                    Ok(_) => {}
                    // A workspace's id says no file; the error names none.
                    Err(e) => tracing::info!(workspace = %ws, "a team folder round did not complete: {e:#}"),
                }
            }
        }
        // The central host's own wiki, its teammates' pages, in the head
        // it holds for the members (X142 6c-central).
        if self.link.info().central.is_none() && !cloud && self.sessions.has_account() {
            for ws in self.sessions.list_workspaces().into_iter().map(|w| w.id).filter(|ws| self.sessions.folder_on(&WIKI, ws)) {
                let Ok((shared, projects)) = self.sessions.wiki_shared(&ws) else { continue };
                ensure_wiki_folders(&shared).await;
                let Some((members, me)) = self.sessions.folder_logs() else { continue };
                let (index_dir, index_name) = self.sessions.wiki_index_place(&ws);
                {
                    let (shared, purges, days, ws) = (shared.clone(), self.sessions.folder_purges(), self.wiki_days.clone(), ws.clone());
                    let _ = tokio::task::spawn_blocking(move || days.apply_purges(&ws, &shared, &purges)).await;
                }
                let place = crate::team_files::OwnPlace { spot: crate::team_files::Spot::Wiki { shared, projects, index_dir, index_name } };
                let join = |clock: &moonlet_core::account::Log| self.sessions.clock_join(clock);
                let out = self.team_folders.own_round(&WIKI, &ws, || self.folder_account(), join, place, members, me).await;
                self.wiki_purged(&ws, out.as_ref().ok().map(|round| round.purged));
                match out {
                    Ok(round) => {
                        if round.skipped > 0 {
                            tracing::warn!(skipped = round.skipped, "a wiki round could not write some pages");
                        }
                    }
                    // A workspace name says no page; the error names none.
                    Err(e) if e.code == crate::team_files::PURGE_STOPPED => self.warn_of_stopped_wiki(&ws, &e.message),
                    Err(e) => tracing::info!("the central host's own wiki round did not complete: {}", e.message),
                }
            }
            // Its own team folders, in the heads it holds for the members (X127).
            for ws in self.sessions.list_workspaces().into_iter().map(|w| w.id).filter(|ws| self.sessions.folder_on(&TEAM, ws)) {
                let Some(spot) = self.team_folders_made(&ws) else { continue };
                let Some((members, me)) = self.sessions.folder_logs() else { continue };
                let join = |clock: &moonlet_core::account::Log| self.sessions.clock_join(clock);
                let out = self.team_folders.own_round(&TEAM, &ws, || self.folder_account(), join, crate::team_files::OwnPlace { spot }, members, me).await;
                match out {
                    Ok(round) if round.skipped > 0 => tracing::warn!(skipped = round.skipped, "a team folder round could not write some files"),
                    Ok(_) => {}
                    Err(e) => tracing::info!(workspace = %ws, "the central host's own team folder round did not complete: {}", e.message),
                }
            }
        }
        if !cloud && self.sessions.has_account() {
            self.purge_folders_off().await;
        }
        let now = now_ms();
        let night = moonlet_core::team_memory::wiki_copy_due(now, moonlet_core::team::local_offset_s(now));
        self.member_folders.tick(night.as_deref()).await;
        if let Some(day) = night {
            self.team_folders.night(&day).await;
        }
    }

    /// Follows this host's sessions' PRs: archives a session once its PR
    /// merges, or closes, when the Git settings say so (X116), and sends
    /// its Claude what auto-fix covers (X117). Looks every minute: an open PR is
    /// asked about every 5 minutes, a session with no PR or a closed one
    /// every 15, and a merged one is answered from what was saved (X108).
    /// With the setting off it asks nothing. Runs for the daemon's life.
    pub fn follow_prs(self: &Arc<Self>) {
        let unit = pr_watch_unit();
        let d = self.clone();
        tokio::spawn(async move {
            let mut tick = tokio::time::interval(std::time::Duration::from_millis(unit));
            loop {
                tick.tick().await;
                // Auto-fix forgets archived and deleted sessions (X117).
                let live = d.sessions.list_sessions().into_iter().filter(|s| !s.archived).map(|s| s.id).collect();
                d.autofix.keep_only(&live);
                let settings = d.git_settings();
                let fix_any = settings.auto_fix_prs || d.autofix.any_on();
                if !settings.archive_on_merge && !fix_any {
                    continue;
                }
                let known = d.sessions.known_prs();
                let now = now_ms();
                let due: Vec<(moonlet_proto::types::Session, Option<moonlet_proto::types::PullRequest>, bool)> = d
                    .sessions
                    .list_sessions()
                    .into_iter()
                    .filter(|s| !s.archived && s.owner.is_none())
                    .map(|s| {
                        let saved = known.get(&s.id);
                        let pr = saved.and_then(|k| k.pr.clone());
                        let every = match pr.as_ref().map(|p| p.state.as_str()) {
                            Some("merged") => None,
                            // Auto-fix answers within minutes (X117).
                            Some("open") if fix_any => Some(2 * unit),
                            Some("open") => Some(5 * unit),
                            _ => Some(15 * unit),
                        };
                        let ask = every.is_some_and(|e| saved.is_none_or(|k| now.saturating_sub(k.checked_at) >= e));
                        (s, pr, ask)
                    })
                    .collect();
                // A few at a time, as the app's background polls.
                let queue = Arc::new(Mutex::new(due));
                let mut workers = tokio::task::JoinSet::new();
                for _ in 0..4 {
                    let d = d.clone();
                    let queue = queue.clone();
                    workers.spawn(async move {
                        loop {
                            let next = queue.lock().unwrap().pop();
                            let Some((s, saved, ask)) = next else { return };
                            let pr = if ask {
                                match d.sessions.pr_status(Path::new(&s.path)).await {
                                    Ok(pr) => pr,
                                    // Offline or no gh: tried again next time.
                                    Err(e) => {
                                        tracing::debug!(session = %s.id, "PR check failed: {e:#}");
                                        continue;
                                    }
                                }
                            } else {
                                saved
                            };
                            d.check_auto_archive(s.clone(), pr.clone()).await;
                            d.check_auto_fix(s, pr).await;
                        }
                    });
                }
                while workers.join_next().await.is_some() {}
            }
        });
    }

    /// Why session `id` cannot be archived now, if something in it still
    /// runs (X116).
    fn busy_reason(&self, id: &str) -> Option<&'static str> {
        use moonlet_proto::types::AgentState;
        let tabs: Vec<_> = self.terminals.list().into_iter().filter(|t| t.session_id.as_deref() == Some(id)).collect();
        if tabs.iter().any(|t| matches!(t.agent_state, AgentState::Working | AgentState::Blocked)) {
            return Some("archives when the agent is done");
        }
        let chats: std::collections::HashSet<_> = tabs.iter().filter(|t| t.chat).map(|t| t.id).collect();
        if self
            .chats
            .summaries()
            .into_iter()
            .any(|(c, st)| chats.contains(&c) && (!st.queued.is_empty() || !st.pending.is_empty()))
        {
            return Some("archives when its chat has no queued messages or questions");
        }
        if self
            .jobs
            .list(id)
            .iter()
            .any(|j| matches!(j.state, m::JobState::Waiting { .. } | m::JobState::Running { .. } | m::JobState::BringingBack))
        {
            return Some("archives when its heavy command ends");
        }
        None
    }

    /// Sends session `s`'s Claude what its open PR `pr` needs, if auto-fix
    /// covers it: failed checks once per head commit, and new reviews and
    /// comments from people with a role in the repository, gathered for
    /// two minutes (X117). Records how it goes on the session.
    async fn check_auto_fix(&self, s: moonlet_proto::types::Session, pr: Option<moonlet_proto::types::PullRequest>) {
        let Some(pr) = pr.filter(|p| p.state == "open") else { return };
        if s.archived || s.owner.is_some() || !self.auto_fixing.lock().unwrap().insert(s.id.clone()) {
            return;
        }
        self.auto_fix_step(&s, &pr).await;
        self.auto_fixing.lock().unwrap().remove(&s.id);
    }

    async fn auto_fix_step(&self, s: &moonlet_proto::types::Session, pr: &moonlet_proto::types::PullRequest) {
        use moonlet_core::autofix::{ChecksStep, Record, after_step, checks_step, covered, review_message};
        use moonlet_proto::types::{AutoFixKind, AutoFixSent};
        let unit = pr_watch_unit();
        let now = now_ms();
        let mut rec = self
            .autofix
            .update(&s.id, |r| {
                if r.as_ref().is_none_or(|r| r.pr != pr.number) {
                    *r = Some(Record::new(pr, now));
                }
            })
            .expect("just set");
        // What the step started from: the user may turn it off meanwhile.
        let start = rec.clone();
        let save = |rec: &Record| self.autofix.update(&s.id, |r| *r = Some(after_step(r.as_ref(), &start, rec.clone()))).expect("just set");
        // Turned off while the step read GitHub: send nothing.
        let still_on = || self.autofix.get(&s.id).is_none_or(|r| r.on != Some(false));
        let settings = self.git_settings();
        let show = |rec: &Record, on: bool, note: &str, last: Option<AutoFixSent>| moonlet_proto::types::AutoFix {
            pr: rec.pr,
            on,
            tries: rec.tries,
            stopped: rec.stopped,
            note: note.into(),
            last: last.or_else(|| s.auto_fix.as_ref().filter(|a| a.pr == rec.pr).and_then(|a| a.last.clone())),
        };
        if !covered(&rec, settings.auto_fix_prs, self.autofix.since()) {
            let _ = self.sessions.set_auto_fix(&s.id, Some(show(&rec, false, "", None)));
            return;
        }
        let dir = Path::new(&s.path);
        // Its reviews, read when the PR changed, or to send what waits.
        let reviews = if rec.updated_at != pr.updated_at || rec.new_since.is_some() || rec.author.is_none() {
            match git::pr_reviews(dir, pr.number).await {
                Ok(r) => Some(r),
                Err(e) => {
                    tracing::debug!(session = %s.id, "cannot read the PR's reviews: {e:#}");
                    None
                }
            }
        } else {
            None
        };
        let viewer = {
            let mut v = self.gh_viewer.lock().await;
            if v.is_none() {
                *v = git::gh_whoami().await.ok().filter(|l| !l.is_empty());
            }
            v.clone()
        };
        if let Some((view, _)) = &reviews {
            rec.author = view["author"]["login"].as_str().map(String::from);
        }
        // Only the user's own PRs: a fork's PR can share the branch's name.
        let Some(viewer) = viewer.clone().filter(|v| rec.author.as_deref() == Some(v.as_str())) else {
            let rec = save(&rec);
            let note = match (&viewer, &rec.author) {
                (None, _) => "Cannot read your GitHub login (gh api user)",
                (Some(_), Some(_)) => "Only your own pull requests are auto-fixed",
                (Some(_), None) => "",
            };
            let _ = self.sessions.set_auto_fix(&s.id, Some(show(&rec, true, note, None)));
            return;
        };
        let Some(chat) = self.session_claude_chat(&s.id) else {
            let rec = save(&rec);
            let _ = self.sessions.set_auto_fix(&s.id, Some(show(&rec, true, "Needs a Claude chat in this session", None)));
            return;
        };
        let mut last = None;
        match checks_step(&mut rec, pr) {
            ChecksStep::Send { .. } if !still_on() => {}
            // Counted only once the chat took it: a failed send is tried again.
            ChecksStep::Send { head, text } => match self.chats.send(chat, &text, &[]) {
                Ok(()) => {
                    rec.checks_sent(head);
                    last = Some(AutoFixSent { kind: AutoFixKind::Checks, at: now });
                }
                Err(e) => tracing::warn!(session = %s.id, "auto-fix could not send: {e:#}"),
            },
            ChecksStep::Stop | ChecksStep::Nothing => {}
        }
        if let Some((view, lines)) = &reviews {
            let scan = review_message(pr.number, view, lines, &rec.sent, &viewer);
            match scan.message {
                // Those arriving together go as one message.
                Some(_) if rec.new_since.is_none() => rec.new_since = Some(now),
                Some(text) if now.saturating_sub(rec.new_since.unwrap_or(now)) >= 2 * unit && still_on() => match self.chats.send(chat, &text, &[]) {
                    Ok(()) => {
                        rec.sent.extend(scan.ids);
                        rec.new_since = None;
                        rec.updated_at = pr.updated_at.clone();
                        last = Some(AutoFixSent { kind: AutoFixKind::Review, at: now });
                    }
                    Err(e) => tracing::warn!(session = %s.id, "auto-fix could not send: {e:#}"),
                },
                Some(_) => {}
                // Nothing for the agent: what was looked at is seen.
                None => {
                    rec.sent.extend(scan.ids);
                    rec.new_since = None;
                    rec.updated_at = pr.updated_at.clone();
                }
            }
        }
        let rec = save(&rec);
        let _ = self.sessions.set_auto_fix(&s.id, Some(show(&rec, rec.on != Some(false), "", last)));
    }

    /// The Claude chat of session `id` that last worked (X117).
    fn session_claude_chat(&self, id: &str) -> Option<u32> {
        self.terminals
            .list()
            .into_iter()
            .filter(|t| t.chat && t.session_id.as_deref() == Some(id) && t.agent.as_deref() == Some("claude") && t.exit.is_none())
            .max_by_key(|t| t.last_output_at)
            .map(|t| t.id)
    }

    /// Whether `pr` ends at the last commit of session `s`'s branch.
    async fn ends_at_branch(&self, s: &moonlet_proto::types::Session, pr: Option<&moonlet_proto::types::PullRequest>) -> bool {
        let Some(head) = pr.and_then(|p| p.head_oid.as_deref()) else { return false };
        let repo = self.sessions.project(&s.project_id).map(|p| p.path).unwrap_or_else(|_| s.path.clone());
        git::git_text(Path::new(&repo), &["rev-parse", "--verify", "-q", &format!("refs/heads/{}^{{commit}}", s.branch)])
            .await
            .is_ok_and(|tip| tip.trim() == head)
    }

    /// Archives session `s` if its PR `pr` merged (or closed) and the Git
    /// settings say so, never losing work only on this host, and records
    /// what it did or why it waits (X116).
    async fn check_auto_archive(&self, s: moonlet_proto::types::Session, pr: Option<moonlet_proto::types::PullRequest>) {
        use moonlet_core::auto_archive::{Step, lost_work, step};
        use moonlet_proto::types::{AutoArchive, AutoArchiveState};
        if !self.auto_archiving.lock().unwrap().insert(s.id.clone()) {
            return;
        }
        let settings = self.git_settings();
        // The latest record: another check may have changed it.
        let Some(s) = self.sessions.list_sessions().into_iter().find(|x| x.id == s.id) else {
            self.auto_archiving.lock().unwrap().remove(&s.id);
            return;
        };
        let record = |state, reason: String, plan_pr: u64, merged| Some(AutoArchive { pr: plan_pr, state, reason, merged });
        let busy = if settings.archive_on_merge { self.busy_reason(&s.id) } else { None };
        let next = match step(&settings, &s, pr.as_ref(), busy) {
            // A wait or refusal no longer holds: the setting went off, or
            // the PR was reopened. What was done stays recorded.
            Step::Nothing => s
                .auto_archive
                .as_ref()
                .filter(|a| matches!(a.state, AutoArchiveState::Waiting | AutoArchiveState::Refused))
                .map(|_| None),
            Step::Wait { pr, merged, reason } => Some(record(AutoArchiveState::Waiting, reason, pr, merged)),
            // Anyone can open and close a PR from a fork whose branch has
            // this branch's name: a closed one counts only when it ends at
            // this branch's last commit. A merge needs write access.
            Step::Archive(plan) if !plan.merged && !self.ends_at_branch(&s, pr.as_ref()).await => Some(record(
                AutoArchiveState::Refused,
                "the closed PR does not end at this branch's last commit".into(),
                plan.pr,
                plan.merged,
            )),
            Step::Archive(plan) => {
                let merged_head = pr.as_ref().filter(|_| plan.merged).and_then(|p| p.head_oid.clone());
                match git::unpushed(Path::new(&s.path), Some(&s.branch), merged_head.as_deref()).await {
                    Err(e) => Some(record(AutoArchiveState::Waiting, format!("cannot read its unpushed work: {e:#}"), plan.pr, plan.merged)),
                    Ok(work) => match (lost_work(&plan, &work), self.busy_reason(&s.id)) {
                        (Some(lost), _) => Some(record(AutoArchiveState::Refused, lost, plan.pr, plan.merged)),
                        // An agent may have started while git was read.
                        (None, Some(busy)) => Some(record(AutoArchiveState::Waiting, busy.into(), plan.pr, plan.merged)),
                        (None, None) => {
                            let req = m::SessionArchive {
                                id: s.id.clone(),
                                remove_worktree: plan.remove_worktree,
                                delete_branch: plan.delete_branch,
                                delete_remote: plan.delete_remote,
                                merged_head,
                            };
                            // Recorded first, so the change that archives it
                            // already says why: the app's toast reads both at once.
                            let archived = record(AutoArchiveState::Archived, String::new(), plan.pr, plan.merged);
                            if let Err(e) = self.sessions.set_auto_archive(&s.id, archived.clone()) {
                                tracing::warn!(session = %s.id, "cannot record its archive: {e:#}");
                            }
                            match self.archive_session(req).await {
                                Ok(done) => Some(record(AutoArchiveState::Archived, done.remote_error.unwrap_or_default(), plan.pr, plan.merged)),
                                Err(e) => Some(record(AutoArchiveState::Failed, format!("{e:#}"), plan.pr, plan.merged)),
                            }
                        }
                    },
                }
            }
        };
        // None: the record stays as it is.
        if let Some(next) = next
            && let Err(e) = self.sessions.set_auto_archive(&s.id, next)
        {
            tracing::warn!(session = %s.id, "cannot record its archive: {e:#}");
        }
        self.auto_archiving.lock().unwrap().remove(&s.id);
    }

    /// Moves the designs of each merged workspace into the one it merged
    /// into (X71), after any design system still kept per workspace moved
    /// into the library (X95): now, and whenever the workspaces
    /// change, as they do when a merge comes from another member. Runs for
    /// the daemon's life.
    pub fn follow_merges(self: &Arc<Self>) {
        let mut events = self.terminals.subscribe_events();
        let d = self.clone();
        tokio::spawn(async move {
            d.move_merged_designs().await;
            // Again every minute, for a move that failed.
            let mut retry = tokio::time::interval(std::time::Duration::from_secs(60));
            retry.tick().await;
            loop {
                tokio::select! {
                    event = events.recv() => match event {
                        // A lagged watch may have missed the change: look again.
                        Ok(Message::Event { name, .. }) if name == m::EV_WORKSPACES_CHANGED => {}
                        Err(tokio::sync::broadcast::error::RecvError::Lagged(_)) => {}
                        Ok(_) => continue,
                        Err(_) => return,
                    },
                    _ = retry.tick() => {}
                }
                d.move_merged_designs().await;
            }
        });
    }

    /// Moves the design systems kept under workspaces before X95 into the
    /// library (X95), in the account's order of workspaces, and stops the
    /// sync agent each one's record named: it ran in the folder that moved.
    /// Its next Sync starts a new one in the library. Nothing to move is
    /// quick, so it runs again with each look at merges, for a move that
    /// failed.
    pub async fn move_systems_to_library(&self) {
        let order: Vec<String> = self.sessions.list_workspaces().into_iter().map(|w| w.id).collect();
        let root = moonlet_core::paths::home().join("design");
        let root = root.canonicalize().unwrap_or(root);
        match self.copies.to_library(order).await {
            Ok(moved) if !moved.is_empty() => {
                let terminals = self.terminals.list();
                for mv in &moved {
                    let old = root.join(&mv.workspace).join("systems").join(&mv.from);
                    if let Some(id) = folder_agent(&terminals, mv.agent, &old) {
                        let _ = self.terminals.kill(id, true);
                    }
                    if mv.to != mv.from {
                        self.follow_renamed_system(mv).await;
                    }
                }
                // Only once each moved system's agent stopped and the open
                // sessions' designs followed it: until then, the next look
                // gives these moves again, and each step is safe to repeat.
                let store = self.design.clone();
                if let Err(e) = blocking(move || store.library_move_done()).await {
                    tracing::warn!("cannot end the move into the library: {}", e.message);
                }
                tracing::info!("moved {} design systems into the library", moved.len());
                self.copies.kick();
            }
            Ok(_) => {}
            Err(e) => tracing::warn!("cannot move design systems into the library: {e:#}"),
        }
    }

    /// Points the session designs of workspace `mv.workspace`'s open
    /// sessions at the slug its system took in the library (X95). One that
    /// cannot be changed is logged, and keeps the old slug.
    async fn follow_renamed_system(&self, mv: &moonlet_core::design::library::ToLibrary) {
        for s in self.sessions.list_sessions() {
            if s.archived || s.workspace_id.as_deref() != Some(mv.workspace.as_str()) {
                continue;
            }
            for at in self.session_designs_at(&s.id).await {
                let (store, from, to, slug) = (self.design.clone(), mv.from.clone(), mv.to.clone(), at.slug.clone());
                if let Err(e) = blocking(move || store.follow_renamed_system(&at, &from, &to)).await {
                    tracing::warn!("cannot point design {slug} of session {} at {}: {}", s.id, mv.to, e.message);
                }
            }
        }
    }

    async fn move_merged_designs(&self) {
        self.move_systems_to_library().await;
        for (from, into) in self.sessions.merged_workspaces() {
            self.stop_agents_in(&from).await;
            match self.copies.merge(&from, &into).await {
                Ok(moved) if !moved.is_empty() => {
                    tracing::info!(%from, %into, "moved {} design items of a merged workspace", moved.len());
                    self.copies.kick();
                }
                Ok(_) => {}
                Err(e) => tracing::warn!(%from, %into, "cannot move a merged workspace's designs: {e:#}"),
            }
        }
    }

    /// Stops the agents of workspace `from`'s designs, whose folders a
    /// merge is about to move: their records forget them, and a new one
    /// starts in the new place. Design systems are the library's (X95) and
    /// stay, with their agents.
    async fn stop_agents_in(&self, from: &str) {
        let store = self.design.clone();
        let ws = from.to_string();
        let designs = blocking(move || Ok(store.designs(&ws).unwrap_or_default().into_iter().map(|d| d.slug).collect::<Vec<String>>()))
            .await
            .unwrap_or_default();
        // Each only while it is still that design's agent, as its terminal
        // says: a record's id may name a terminal since given to another.
        for slug in designs {
            let store = self.design.clone();
            let (ws, s) = (from.to_string(), slug.clone());
            let Ok(at) = blocking(move || store.workspace_design(&ws, &s)).await else { continue };
            if let Ok(Some(agent)) = self.design_agent(&at).await {
                self.stop_design_chat(&at, &agent);
            }
        }
    }

    /// Continues another member's session on this host, the central host,
    /// from its copy (X73): this host becomes its owner, its copy becomes
    /// its worktree on the session's own branch, and each copied chat goes
    /// on, resuming its conversation. A turn the member had running when it
    /// went away goes on with a note to the agent. `why` says why it moved.
    async fn continue_here(self: &Arc<Self>, session: &str, why: &str, only_unreachable: bool) -> Result<moonlet_proto::types::Session, RpcError> {
        self.continue_here_as(session, why, only_unreachable, false).await
    }

    /// [`Self::continue_here`]; with `pin`, the session is kept here after.
    async fn continue_here_as(self: &Arc<Self>, session: &str, why: &str, only_unreachable: bool, pin: bool) -> Result<moonlet_proto::types::Session, RpcError> {
        let record = self.continuable(session, only_unreachable, pin)?;
        let info = self.session_copies.copy_info(session)?;
        if info.path.is_empty() {
            return Err(RpcError::new("no_copy", "this host has no copy of that session yet"));
        }
        self.take_in(session, &record, info.chats, Some(why), only_unreachable, pin).await
    }

    /// Pings the member running `session` when it said it is going to
    /// sleep and is still linked, so [`Self::continuable`] knows whether it
    /// is asleep now or still answers (X73).
    async fn hear_if_asleep(&self, session: &str) {
        let owner = self.sessions.session_records().get(session).and_then(|r| r.get("owner")).and_then(Value::as_str).map(str::to_string);
        if let Some(owner) = owner {
            self.workers.asleep_now(&owner).await;
        }
    }

    /// The record of another member's session this host may continue
    /// (X73), as [`Self::continue_here_as`] asks: with `only_unreachable`,
    /// only once its member has been away for 30 s; with `pin`, even when
    /// it is kept on its member.
    fn continuable(&self, session: &str, only_unreachable: bool, pin: bool) -> Result<moonlet_core::account::Record, RpcError> {
        let me = self.link.info().worker;
        let record = self
            .sessions
            .session_records()
            .remove(session)
            .ok_or_else(|| RpcError::new("not_found", "no such session in the account"))?;
        let text = |f: &str| record.get(f).and_then(Value::as_str).map(str::to_string);
        let owner = text("owner").unwrap_or_default();
        if owner == me.id {
            return Err(RpcError::new("invalid_params", "that session is this host's own"));
        }
        // An archived session is over, and its copy on its way out.
        if record.get("archived").and_then(Value::as_bool).unwrap_or(false) {
            return Err(RpcError::new("archived", "that session is archived"));
        }
        if only_unreachable {
            self.away_for_now(&owner)?;
        }
        // A move (`pin`) pins it here instead.
        if !pin && text("pinned").is_some_and(|p| p != me.id) {
            return Err(RpcError::new("pinned", "that session is kept on its member"));
        }
        if self.sessions.session(session).is_ok() {
            return Err(RpcError::new("invalid_params", "this host already has that session"));
        }
        Ok(record)
    }

    /// Whether member `owner` is away so that this host may continue its
    /// sessions (X73): asleep, its hold given so it stays asleep until the
    /// hold is dropped; or not linked, for 30 s (tests set a shorter
    /// wait), so a short drop never moves a session. Otherwise `reachable`
    /// or `not_yet`.
    fn away_for_now(&self, owner: &str) -> Result<Option<crate::workers::SleepHold<'_>>, RpcError> {
        let asleep = self.workers.hold_asleep(owner);
        if asleep.is_some() {
            return Ok(asleep);
        }
        if self.workers.conn(owner).is_some() {
            return Err(RpcError::new("reachable", "the member running that session is reachable"));
        }
        let wait: u64 = std::env::var("MOONLET_TEST_UNREACHABLE_MS").ok().and_then(|v| v.parse().ok()).unwrap_or(30_000);
        if self.workers.unreachable_since(owner).is_some_and(|t| now_ms().saturating_sub(t) < wait) {
            let name = self.sessions.member_names().remove(owner).unwrap_or_else(|| owner.to_string());
            return Err(RpcError::new("not_yet", format!("{name} has been unreachable for less than 30 s")));
        }
        Ok(None)
    }

    /// `session.give_back` from member `worker` (X73): the session this
    /// host gave it, which it could not take in, goes on here again, its
    /// chats as they were when it was given.
    ///
    /// The same hand-back sent again, its answer lost, answers the session
    /// as it runs here. A give cut off after it named the member, before
    /// it gave the session up, leaves it here: this host is its owner
    /// again.
    async fn take_back(self: &Arc<Self>, worker: &str, r: m::SessionGiveBack) -> Result<moonlet_proto::types::Session, RpcError> {
        let one = lock_of(&self.giving, &r.session);
        let _one = one.lock().await;
        let me = self.link.info().worker.id;
        let record = self
            .sessions
            .session_records()
            .remove(&r.session)
            .ok_or_else(|| RpcError::new("not_found", "no such session in the account"))?;
        let owner = record.get("owner").and_then(Value::as_str);
        let epoch = epoch_of(Some(&record));
        if owner == Some(me.as_str())
            && epoch == r.epoch + 1
            && let Ok(s) = self.sessions.session(&r.session)
        {
            return Ok(s);
        }
        if owner != Some(worker) {
            return Err(RpcError::new("elsewhere", "that session is not that member's"));
        }
        if epoch != r.epoch {
            return Err(RpcError::new("stale", "that session moved meanwhile"));
        }
        if let Ok(s) = self.sessions.session(&r.session) {
            if let Err(e) = own_branch_back(&s).await {
                tracing::warn!(session = %r.session, "{e}");
            }
            self.session_copies.forget_given(&r.session, worker);
            if !self.sessions.set_session_owner(&r.session, &me, epoch + 1, None) {
                return Err(RpcError::new("internal", "cannot record this host as the session's owner"));
            }
            self.mine_since.lock().unwrap().insert(r.session.clone(), moonlet_core::paths::now_ms());
            tracing::info!(session = %r.session, "a give cut off before it gave the session up: it stays here");
            return Ok(s);
        }
        // Only a session this host gave and its member has not opened yet.
        let chats = self
            .session_copies
            .given(&r.session, worker)
            .ok_or_else(|| RpcError::new("not_given", "this host did not give that session to be handed back"))?;
        self.take_in(&r.session, &record, chats, None, false, false).await
    }

    /// Makes the copy of `session` this host holds the session's own
    /// worktree again, with this host its owner, and goes on with `chats`
    /// there (X73). `why` says why its owner's running turn was cut off,
    /// for continuing it with a note; none when the owner handed it back.
    /// With `only_unreachable`, only while its owner is still away; with
    /// `pin`, it is kept here after.
    #[allow(clippy::too_many_arguments)]
    async fn take_in(
        self: &Arc<Self>,
        session: &str,
        record: &moonlet_core::account::Record,
        chats: Vec<m::SessionCopyChat>,
        why: Option<&str>,
        only_unreachable: bool,
        pin: bool,
    ) -> Result<moonlet_proto::types::Session, RpcError> {
        let me = self.link.info().worker;
        let text = |f: &str| record.get(f).and_then(Value::as_str).map(str::to_string);
        let owner = text("owner").unwrap_or_default();
        let branch = text("branch").unwrap_or_default();
        let info = self.session_copies.copy_info(session)?;
        // The copy's branch becomes the session's own, unless this host has
        // a branch of that name of its own: that one is never touched.
        let copy_path = Path::new(&info.path);
        let copy_branch = crate::session_copies::copy_branch(session);
        let rename = !branch.is_empty() && branch != copy_branch;
        if rename {
            // The name comes from the member: only one git takes as a branch.
            let valid = !branch.starts_with('-')
                && moonlet_core::git::git(copy_path, &["check-ref-format", "--branch", &branch]).await.is_ok();
            if !valid {
                return Err(RpcError::new("invalid_params", "the session's branch is not a branch name"));
            }
            if moonlet_core::sync::branch_exists(copy_path, &branch).await {
                return Err(RpcError::new("branch_taken", format!("{branch} is a branch of this host's own")));
            }
        }
        // From here no offer moves the copy. Until the session is this
        // host's, a step that fails gives the copy back, to try again.
        let taken = self.session_copies.take_copy(session, rename.then_some(branch.as_str())).await?;
        let adopted = match self.adopt_copy(session, record, &taken, &me.id, only_unreachable, pin).await {
            Ok(adopted) => adopted,
            Err(e) => {
                self.session_copies.give_back(session, taken).await;
                return Err(e);
            }
        };
        self.session_copies.forget_copy(session, &taken).await;
        let from = self.sessions.member_names().remove(&owner).unwrap_or(owner);
        let mut took = TookChats::default();
        for mut chat in chats {
            let (was, asks) = (chat.terminal, chat.state.pending.clone());
            let cut_off = matches!(chat.state.status.as_str(), "working" | "blocked");
            // Folders it was given inside the member's worktree are the
            // same ones in the copy.
            chat.state.add_dirs = moonlet_core::chat::moved_dirs(&chat.state.add_dirs, &taken.from_path, &adopted.path);
            // One chat that cannot go on never holds back the others.
            let started = match self.sessions.continue_chat(&adopted, chat.state) {
                Ok(started) => started,
                Err(e) => {
                    tracing::warn!(%session, terminal = chat.terminal, "cannot continue a copied chat: {e:#}");
                    continue;
                }
            };
            took.chats.insert(was, started.id);
            took.asks.extend(asks.into_iter().map(|a| (a.id.clone(), (was, a))));
            // The cut-off turn goes on with a note, then the messages it
            // had queued; an ask kept open waits for its answer instead.
            let note = why
                .filter(|_| cut_off)
                .map(|why| crate::session_copies::cut_off_note(&from, &me.name, why, &taken.from_path, &adopted.path));
            if let Err(e) = self.chats.go_on(started.id, note.as_deref()) {
                tracing::warn!(%session, "cannot go on with a continued chat: {e:#}");
            }
        }
        self.took_chats.lock().unwrap().insert(session.to_string(), took);
        let s = self.sessions.session(session).map_err(internal)?;
        // What its chats hold now never counts as typed here (X73), the
        // messages queued as it moved included: each keeps its id.
        let held = s
            .terminals
            .iter()
            .filter_map(|t| self.chats.state(*t).ok())
            .flat_map(|st| {
                let typed = st.items.into_iter().filter(|i| i.kind == "user").map(|i| i.id);
                typed.chain(st.queued.into_iter().map(|q| q.id)).collect::<Vec<_>>()
            })
            .collect();
        self.took_with.lock().unwrap().insert(session.to_string(), held);
        // Its designs' copies here become its own (X128).
        self.copies.kick();
        Ok(s)
    }

    /// The project of `repo`, the repository of a copy of the session
    /// `record` describes, added when it is not one yet. A clone made for it
    /// that is still named by its folder, new or left so by a rename that
    /// failed, is named after the origin it was cloned from.
    async fn copy_project(&self, repo: &Path, record: &moonlet_core::account::Record) -> Result<moonlet_proto::types::Project, RpcError> {
        let listed = self.sessions.list_projects().into_iter().find(|p| Path::new(&p.path) == repo);
        let project = match listed {
            Some(p) => p,
            None => self.sessions.add_project(&repo.display().to_string()).await.map_err(internal)?,
        };
        let clones = moonlet_core::paths::home().join("clones");
        let clones = clones.canonicalize().unwrap_or(clones);
        let path = Path::new(&project.path);
        let by_folder = path.starts_with(&clones) && path.file_name().is_some_and(|n| n == project.name.as_str());
        let origin = record.get("project").and_then(|p| p.get("origin")).and_then(Value::as_str);
        match origin.and_then(moonlet_core::identity::origin_name) {
            Some(name) if by_folder && name != project.name => self.sessions.rename_project(&project.id, name).map_err(internal),
            _ => Ok(project),
        }
    }

    /// Makes the copy [`Self::take_in`] took session `session` of this
    /// host, owned by `me`, as `record` describes it (X73). The session is
    /// in this host's state before its record names this host, so no
    /// change ends that record meanwhile; one whose new owner cannot be
    /// recorded leaves the state again. With `only_unreachable`, only while
    /// its owner is still away; with `pin`, it is kept here after.
    async fn adopt_copy(
        self: &Arc<Self>,
        session: &str,
        record: &moonlet_core::account::Record,
        taken: &crate::session_copies::TakenCopy,
        me: &str,
        only_unreachable: bool,
        pin: bool,
    ) -> Result<moonlet_proto::types::Session, RpcError> {
        let text = |f: &str| record.get(f).and_then(Value::as_str).map(str::to_string);
        // The copy's repository is a project here; a clone made for copies
        // is added as one.
        let project = self.copy_project(&taken.repo, record).await?;
        // The member came back, or the session moved, meanwhile.
        let now = self.sessions.session_records().remove(session);
        let epoch = record.get("epoch").and_then(Value::as_u64).unwrap_or(1);
        let still = now.as_ref().is_some_and(|r| {
            r.get("owner") == record.get("owner") && r.get("epoch").and_then(Value::as_u64).unwrap_or(1) == epoch
        });
        if !still {
            return Err(RpcError::new("stale", "that session moved meanwhile"));
        }
        // Checked again with no wait before the record changes: a member
        // that linked again, or said it is awake, meanwhile keeps it. One
        // asleep stays so until the record names this host: its word that
        // it is back waits for that, so the account it asks for next says
        // the session moved (X73).
        let owner = text("owner").unwrap_or_default();
        let _asleep = if only_unreachable { self.away_for_now(&owner)? } else { None };
        let adopted = self
            .sessions
            .adopt_session(moonlet_proto::types::Session {
                id: session.to_string(),
                project_id: project.id.clone(),
                name: text("name").unwrap_or_default(),
                branch: text("branch").unwrap_or_default(),
                base: project.base_branch.clone(),
                path: taken.path.display().to_string(),
                agent: Some("claude".into()),
                archived: false,
                created_at: record.get("created_at").and_then(Value::as_u64).unwrap_or(0),
                workspace_id: text("workspace"),
                // The member's word: a name as agents take them, or none.
                model: text("model").filter(|m| moonlet_core::chat::plain_setting(m)),
                effort: text("effort").filter(|e| moonlet_core::chat::plain_setting(e)),
                mode: None,
                pr: None,
                prs: moonlet_core::session::prs_of_record(record.get("prs")),
                pr_unlinked: moonlet_core::session::unlinked_of_record(record.get("pr_unlinked")),
                spawned_by: None,
                teammate: None,
                channel: None,
                taken_from: None,
                task: None,
                task_unlinked: false,
                cloud: false,
                heavy_host: None,
                terminals: Vec::new(),
                layout: Value::Null,
                restore: Vec::new(),
                archived_at: None,
                archived_restore: Vec::new(),
                owner: None,
                pinned: None,
                // Its place in the sidebar, as the account keeps it (X112).
                pinned_top: record.get("pinned_top").and_then(Value::as_bool).unwrap_or(false),
                labels: moonlet_core::session::labels_of_record(record.get("labels")),
                parent: text("parent"),
                auto_archive: None,
                auto_fix: None,
            })
            .map_err(internal)?;
        if !self.sessions.set_session_owner(session, me, epoch + 1, pin.then_some(me)) {
            if let Err(e) = self.sessions.unadopt_session(session) {
                tracing::warn!(%session, "cannot undo taking the session in: {e:#}");
            }
            return Err(RpcError::new("internal", "cannot record this host as the session's owner"));
        }
        self.mine_since.lock().unwrap().insert(session.to_string(), moonlet_core::paths::now_ms());
        Ok(adopted)
    }

    /// `session.take` from member `worker` on the central host (X73): it
    /// takes a session this host runs, at ownership number `r.epoch`. A
    /// running turn answers `busy`, unless `now`, which stops it. This host
    /// becomes the session's copy-keeper and the member its owner.
    async fn give(self: &Arc<Self>, worker: &str, r: m::SessionTake) -> Result<m::SessionTaken, RpcError> {
        // One at a time: of two takes at once, the second finds the
        // session moved, and the same take sent again changes nothing.
        let one = lock_of(&self.giving, &r.session);
        let _one = one.lock().await;
        let me = self.link.info().worker.id;
        let record = self
            .sessions
            .session_records()
            .remove(&r.session)
            .ok_or_else(|| RpcError::new("not_found", "no such session in the account"))?;
        let text = |f: &str| record.get(f).and_then(Value::as_str).map(str::to_string);
        let epoch = record.get("epoch").and_then(Value::as_u64).unwrap_or(1);
        // A takeover kept already, sent again (its answer was lost, or
        // the member has not heard yet): kept.
        if r.forced && text("owner").as_deref() == Some(worker) {
            return Ok(m::SessionTaken { epoch, chats: Vec::new(), transcripts: Vec::new(), apart: Vec::new() });
        }
        if epoch != r.epoch {
            return Err(RpcError::new("stale", "that session moved meanwhile"));
        }
        if text("owner").as_deref() != Some(me.as_str()) {
            return Err(RpcError::new("elsewhere", "that session runs on another member"));
        }
        let s = self.sessions.session(&r.session).map_err(internal)?;
        // A give cut off after it moved the branch left the worktree on the
        // copy's own: on the session's again first.
        own_branch_back(&s).await.map_err(|e| RpcError::new("refused", e))?;
        // Taken while this host was offline only if the member was cut off
        // from it since the session became this host's: this host started
        // since, or the member's link was made since. A session made here
        // became this host's when it was made. Otherwise it is an ordinary
        // take, which a pin or a running turn stops.
        let mine_since = self.mine_since.lock().unwrap().get(&r.session).copied().unwrap_or(s.created_at);
        let forced = r.forced && self.workers.away_since(worker, mine_since);
        // Take over anyway takes a pinned session too, and keeps it on the
        // member that took it; so does a move (Move to…, `pin`).
        let pinned = text("pinned").is_some();
        if pinned && !forced && !r.pin && text("pinned").as_deref() != Some(worker) {
            return Err(RpcError::new("pinned", "that session is kept where it is"));
        }
        let pin = r.pin || (forced && pinned);
        let chats: Vec<moonlet_proto::TerminalId> = s.terminals.iter().copied().filter(|t| self.chats.is_chat(*t)).collect();
        let read_chats = || -> Vec<m::SessionCopyChat> {
            let state = |t: &moonlet_proto::TerminalId| self.chats.state(*t).ok().map(|state| m::SessionCopyChat { terminal: *t, state });
            chats.iter().filter_map(state).collect()
        };
        // A member from before cannot get chats too long for the answer:
        // refused while nothing has changed. A takeover reads no chats from
        // the answer, so any member may make it.
        let needs_answer = !r.chats_apart && !r.forced;
        let too_large = || RpcError::new("too_large", "a chat of this session is too long for this Mac's version of moonlet: update it first");
        if needs_answer {
            let states = read_chats();
            if crate::session_copies::too_long(&states, &self.session_copies.transcripts_of(&s, &states)) {
                return Err(too_large());
            }
        }
        let running = chats
            .iter()
            .any(|t| self.chats.state(*t).is_ok_and(|st| matches!(st.status.as_str(), "working" | "blocked")));
        if running && !r.now && !forced {
            return Err(RpcError::new("busy", "a turn is running; it moves when the turn ends"));
        }
        // Coming back to the member whose sleep it was taken for (X73):
        // only while nothing here is at work, and nobody typed into it here.
        if r.returning {
            let states: Vec<_> = chats.iter().filter_map(|t| self.chats.state(*t).ok()).collect();
            let moved_at = self.sessions.session_moved_at(&r.session).unwrap_or(0);
            let took_with = self.took_with.lock().unwrap().get(&r.session).cloned();
            crate::session_copies::may_return(&states, moved_at, took_with.as_ref())?;
        }
        // Taken while this host was offline: what it did meanwhile is kept
        // before the member's work replaces it.
        if forced {
            match self.session_copies.keep_gap(&s).await {
                Ok(Some(folder)) => tracing::info!(session = %r.session, "kept what this host did while it was offline in {}", folder.display()),
                Ok(None) => {}
                Err(e) => return Err(RpcError::new("internal", format!("cannot keep this host's work first: {e:#}"))),
            }
        }
        if running {
            // An ask kept from an earlier move has no turn to cut off: it
            // moves on open (X73).
            for t in &chats {
                let _ = self.chats.cut_off(*t);
            }
        }
        let states = read_chats();
        let transcripts = self.session_copies.transcripts_of(&s, &states);
        // A turn that ran on can have made them too long since.
        let apart = crate::session_copies::too_long(&states, &transcripts);
        if apart && needs_answer {
            return Err(too_large());
        }
        // Its worktree is the member's copy from now on, on the copy's own
        // branch, so no branch of the session's name stays checked out here.
        let path = Path::new(&s.path);
        let copy_branch = crate::session_copies::copy_branch(&r.session);
        moonlet_core::git::git(path, &["branch", "-m", &s.branch, &copy_branch]).await.map_err(internal)?;
        let back = || async {
            if let Err(e) = moonlet_core::git::git(path, &["branch", "-m", &copy_branch, &s.branch]).await {
                tracing::warn!(session = %r.session, "cannot put the session's branch back: {e:#}");
            }
        };
        let Some(project) = self.sessions.list_projects().into_iter().find(|p| p.id == s.project_id) else {
            back().await;
            return Err(RpcError::new("not_found", "the session's project is gone"));
        };
        // A message that came in while the branch moved would end with the
        // chats here: the session stays, and moves when that turn ends.
        let typed = |st: &moonlet_proto::types::ChatState| st.items.iter().filter(|i| i.kind == "user").count() + st.queued.len();
        let came_in = states
            .iter()
            .any(|c| self.chats.state(c.terminal).is_ok_and(|now| typed(&now) > typed(&c.state)));
        if came_in {
            back().await;
            return Err(RpcError::new("busy", "a message came in as it moved; it moves when the turn ends"));
        }
        // The member fetches the conversations from the profile the workspace
        // uses now (X33).
        for t in &chats {
            self.chats.carry_to_current_profile(*t);
        }
        // Given up only once the account names its new owner: otherwise it
        // stays this host's, as it was.
        if !self.sessions.set_session_owner(&r.session, worker, epoch + 1, pin.then_some(worker)) {
            back().await;
            return Err(RpcError::new("internal", "cannot record the session's new owner"));
        }
        stop_in_give("");
        // Its copy is kept before the session is given up: cut off between
        // the two, the session is still here, and the member's hand-back
        // keeps it here.
        self.session_copies.hold(&r.session, worker, Path::new(&project.path), path, &s.path, &project.name, states.clone());
        stop_in_give("half-given");
        self.sessions.give_up_session(&r.session).map_err(internal)?;
        self.took_with.lock().unwrap().remove(&r.session);
        // Its designs here become copies (X128).
        self.copies.kick();
        let (chats, apart) = if apart { (Vec::new(), states.iter().map(|c| c.terminal).collect()) } else { (states, Vec::new()) };
        Ok(m::SessionTaken { epoch: epoch + 1, chats, transcripts, apart })
    }

    /// `session.bring` on a member (X73): takes the session the central
    /// host runs to this Mac. Its live copy here becomes the session's own
    /// worktree, its transcript is fetched, and each chat goes on here,
    /// resuming its conversation. `busy` while a turn runs there, unless
    /// `now`.
    async fn bring(self: &Arc<Self>, r: m::SessionBring) -> Result<m::SessionBrought, RpcError> {
        self.bring_as(r, false, false).await
    }

    /// [`Self::bring`]; with `pin`, the session is kept here after. With
    /// `returning`, it comes back only while idle and untouched there (X73).
    /// Gives the session, and the branch this Mac's own commits went on
    /// when each side had commits the other lacked; coming back by itself,
    /// such a session stays there instead, until the user brings it.
    async fn bring_as(self: &Arc<Self>, r: m::SessionBring, pin: bool, returning: bool) -> Result<m::SessionBrought, RpcError> {
        // One bring of a session at a time: a second waits, and then finds
        // it here, or brings it afresh.
        let one = self.bring_lock(&r.session);
        let _one = one.lock().await;
        let me = self.link.info().worker.id;
        let record = self
            .sessions
            .session_records()
            .remove(&r.session)
            .ok_or_else(|| RpcError::new("not_found", "no such session in the account"))?;
        let text = |f: &str| record.get(f).and_then(Value::as_str).map(str::to_string);
        if text("owner").as_deref() == Some(me.as_str()) {
            // Back here already, as when it came back by itself while the
            // message waited for the turn there to end (X73): it runs here.
            if let (Some(message), Ok(s)) = (r.message.as_deref(), self.sessions.session(&r.session))
                && let Some(chat) = s.terminals.iter().copied().find(|t| self.chats.is_chat(*t))
            {
                self.chats.send(chat, message, &r.images).map_err(internal)?;
                return Ok(m::SessionBrought { session: s, kept_on: None });
            }
            return Err(RpcError::new("invalid_params", "that session is this Mac's own"));
        }
        // A move (`pin`) keeps it here instead.
        if !pin && text("pinned").is_some_and(|p| p != me) {
            return Err(RpcError::new("pinned", "that session is kept where it is"));
        }
        // Its live copy becomes its worktree here: without one, the central
        // host keeps it rather than give it up to nowhere. Typed into or
        // moved, a copy with no folder is made first; coming back by
        // itself, it waits for one. It is held from now on, so nothing
        // stops it while the central host gives it up.
        let held = if returning { self.sync.hold(&r.session).await? } else { self.sync.hold_or_make(&r.session).await? };
        let host = self.link.host().ok_or_else(|| RpcError::new("unreachable", "the central host is not connected"))?;
        let epoch = epoch_of(Some(&record));
        let ask = serde_json::to_value(m::SessionTake { session: r.session.clone(), epoch, now: r.now, pin, forced: false, returning, chats_apart: true })
            .map_err(internal)?;
        // Written down before it is sent: a take whose answer is lost, or
        // cut off by a sleep or the daemon stopping, is finished or handed
        // back once the central host is heard from (`settle_takes`).
        self.takes
            .add(&r.session, epoch, moonlet_core::paths::now_ms())
            .map_err(|e| RpcError::new("failed", format!("cannot note the take before sending it: {e}")))?;
        let taken = match host.request(m::SESSION_TAKE, ask).await {
            Ok(taken) => taken,
            Err(e) => {
                // Refused while the session was still the central host's
                // at that number: over. Anything else may have given it up
                // all the same, to this take or an earlier one of this
                // Mac's (`stale`): `settle_takes` looks.
                if crate::takes::refused(&e.code) {
                    self.takes.remove(&r.session);
                }
                return Err(e);
            }
        };
        let taken: m::SessionTaken = serde_json::from_value(taken).map_err(internal)?;
        // The central host gave it up: should this Mac fail to take it in,
        // it hands the session back, so it goes on there as it was. One
        // that cannot be handed back now stays noted, to be handed back
        // once the central host is heard from again.
        let give_back = |e: RpcError| async {
            let back = m::SessionGiveBack { session: r.session.clone(), epoch: taken.epoch };
            match host.request(m::SESSION_GIVE_BACK, serde_json::to_value(back).map_err(internal)?).await {
                Ok(_) => {
                    tracing::info!(session = %r.session, "handed the session back after failing to take it in: {}", e.message);
                    self.takes.remove(&r.session);
                }
                Err(back) => tracing::warn!(session = %r.session, "cannot hand the session back yet: {}", back.message),
            }
            Err::<m::SessionBrought, _>(e)
        };
        // Chats too long for the answer are fetched before anything changes
        // here: without all of them the session goes on there.
        let mut chats = taken.chats;
        for terminal in taken.apart {
            match Self::fetch_chat(&host, &r.session, terminal).await {
                Ok(chat) => chats.push(chat),
                Err(e) => return give_back(e).await,
            }
        }
        // The central host's last files first: what it sent while the copy
        // was held never landed.
        let kept_on = match self.sync.catch_up(&held, !returning).await {
            Ok(kept_on) => kept_on,
            Err(e) => return give_back(e).await,
        };
        let told = |e: RpcError| crate::sync::told(e, kept_on.as_deref());
        let released = match self.sync.let_go(held) {
            Ok(released) => released,
            Err(e) => return give_back(told(e)).await,
        };
        let path = released.path.clone();
        // This Mac's own from now on, before the account's news of it comes
        // (X73): listed as such until then.
        self.sessions.keep_listed(&r.session, true);
        let adopted = self.adopt_brought(&r.session, &record, &released.repo, &path).await;
        let adopted = match adopted {
            Ok(adopted) => {
                // Taken in: this Mac runs it now.
                self.takes.remove(&r.session);
                self.sync.hand_over(released).await;
                // The news may have come already, before the answer did.
                self.settle_kept_listed();
                adopted
            }
            // Its copy stays a copy, rather than a folder no one keeps.
            Err(e) => {
                self.sessions.keep_listed(&r.session, false);
                self.sync.restore(released);
                return give_back(told(e)).await;
            }
        };
        for file in &taken.transcripts {
            let fetched = host
                .request(
                    m::SESSION_TRANSCRIPT_FETCH,
                    serde_json::json!({ "session": r.session, "file": file }),
                )
                .await;
            // Written only as fetched: no pack is an empty file, and a fetch
            // that failed leaves what is here as it is.
            let bytes = fetched
                .map_err(|e| e.message)
                .and_then(|v| serde_json::from_value::<m::SessionTranscriptFetched>(v).map_err(|e| e.to_string()))
                .and_then(|f| match f.pack {
                    None => Ok(Vec::new()),
                    Some(t) => host.take_pack(t).ok_or_else(|| "the bytes did not arrive".to_string()),
                });
            let bytes = match bytes {
                Ok(b) => b,
                Err(e) => {
                    tracing::warn!(session = %r.session, "cannot fetch transcript {file}: {e}");
                    continue;
                }
            };
            if let Err(e) = self.session_copies.write_transcript(&r.session, &path, file, &bytes) {
                tracing::warn!(session = %r.session, "cannot keep transcript {file}: {e:#}");
            }
        }
        // The message goes to the chat it was typed in, else the first.
        let mut first = None;
        let mut typed_in = None;
        for chat in chats {
            let started = self.sessions.continue_chat(&adopted, chat.state).map_err(internal)?;
            first.get_or_insert(started.id);
            if r.terminal == Some(chat.terminal) {
                typed_in = Some(started.id);
            }
            // The messages it had queued there go on here, before the one
            // typed; an ask kept open waits for its answer (X73).
            if let Err(e) = self.chats.go_on(started.id, None) {
                tracing::warn!(session = %r.session, "cannot go on with a brought chat: {e:#}");
            }
        }
        if let (Some(id), Some(message)) = (typed_in.or(first), r.message.as_deref().filter(|m| !m.trim().is_empty()))
            && let Err(e) = self.chats.send(id, message, &r.images)
        {
            tracing::warn!(session = %r.session, "cannot send the message it was brought for: {e:#}");
        }
        Ok(m::SessionBrought { session: self.sessions.session(&r.session).map_err(internal)?, kept_on })
    }

    /// Chat `terminal` of `session`, which the central host `host` just gave
    /// this Mac, fetched from it (X73).
    async fn fetch_chat(host: &moonlet_link::Host, session: &str, terminal: moonlet_proto::TerminalId) -> Result<m::SessionCopyChat, RpcError> {
        let ask = m::SessionChatFetch { session: session.to_string(), terminal };
        let fetched = host.request(m::SESSION_CHAT_FETCH, serde_json::to_value(ask).map_err(internal)?).await?;
        let failed = |e: String| RpcError::new("failed", format!("cannot fetch a chat of the session: {e}"));
        let fetched: m::SessionChatFetched = serde_json::from_value(fetched).map_err(|e| failed(e.to_string()))?;
        let bytes = host.take_pack(fetched.pack).ok_or_else(|| failed("it did not arrive".to_string()))?;
        let state = serde_json::from_slice(&bytes).map_err(|e| failed(format!("not a chat: {e}")))?;
        Ok(m::SessionCopyChat { terminal, state })
    }

    /// Takes in `session`, with account record `record`, at worktree
    /// `path` of repository `repo`, its project's, added when it is not
    /// one yet (X73).
    async fn adopt_brought(
        &self,
        session: &str,
        record: &moonlet_core::account::Record,
        repo: &Path,
        path: &Path,
    ) -> Result<moonlet_proto::types::Session, RpcError> {
        let text = |f: &str| record.get(f).and_then(Value::as_str).map(str::to_string);
        let project = self.copy_project(repo, record).await?;
        self.sessions
            .adopt_session(moonlet_proto::types::Session {
                id: session.to_string(),
                project_id: project.id.clone(),
                name: text("name").unwrap_or_default(),
                branch: text("branch").unwrap_or_default(),
                base: project.base_branch.clone(),
                path: path.display().to_string(),
                agent: Some("claude".into()),
                archived: false,
                created_at: record.get("created_at").and_then(Value::as_u64).unwrap_or(0),
                workspace_id: text("workspace"),
                model: None,
                effort: None,
                mode: None,
                pr: None,
                prs: moonlet_core::session::prs_of_record(record.get("prs")),
                pr_unlinked: moonlet_core::session::unlinked_of_record(record.get("pr_unlinked")),
                spawned_by: None,
                teammate: None,
                channel: None,
                taken_from: None,
                task: None,
                task_unlinked: false,
                cloud: false,
                heavy_host: None,
                terminals: Vec::new(),
                layout: Value::Null,
                restore: Vec::new(),
                archived_at: None,
                archived_restore: Vec::new(),
                owner: None,
                pinned: None,
                // Its place in the sidebar, as the account keeps it (X112).
                pinned_top: record.get("pinned_top").and_then(Value::as_bool).unwrap_or(false),
                labels: moonlet_core::session::labels_of_record(record.get("labels")),
                parent: text("parent"),
                auto_archive: None,
                auto_fix: None,
            })
            .map_err(internal)
    }

    /// The Mac goes to sleep or woke (X73). Going to sleep, this member
    /// freezes the agents of the sessions it runs, sends the last changes
    /// of the sessions at work that are not pinned, and hands each to the
    /// central host, which continues it, as soon as its own are sent; then
    /// it sends the rest. An idle one stays. Waking, it asks the central
    /// host first, and lets an agent go on only while its session is still
    /// this member's at the epoch it slept at; one handed over is let go of.
    pub async fn power(self: &Arc<Self>, event: crate::power::Power) {
        use crate::power::Power;
        let info = self.link.info();
        // A wake always ends what a sleep began, even after unlinking.
        if event == Power::Sleep && (info.central.is_none() || info.worker.cloud) {
            return;
        }
        let me = info.worker.id;
        match event {
            Power::Sleep => {
                let records = self.sessions.session_records();
                let own: Vec<_> = self
                    .sessions
                    .list_sessions()
                    .into_iter()
                    .filter(|s| s.owner.is_none() && !s.archived)
                    .filter(|s| records.get(&s.id).and_then(|r| r.get("owner")).and_then(Value::as_str) == Some(me.as_str()))
                    .collect();
                {
                    let mut asleep = self.asleep.lock().unwrap();
                    asleep.sleeps += 1;
                    asleep.sleeping = true;
                    // After a wake a newer sleep overtook, the first sleep's
                    // epochs stay: its agents froze at them.
                    for s in &own {
                        asleep.epochs.entry(s.id.clone()).or_insert(epoch_of(records.get(&s.id)));
                    }
                    // An agent that starts from now on starts stopped too.
                    self.chats.hold();
                }
                // First the agents stop, whatever happens next.
                let mut frozen = Vec::new();
                for s in &own {
                    for t in s.terminals.iter().filter(|t| self.chats.is_chat(**t)) {
                        if self.chats.freeze(*t, true) {
                            frozen.push(*t);
                        }
                    }
                }
                self.asleep.lock().unwrap().frozen.extend(frozen);
                // Then, in one small message before anything else, the
                // central host hears this Mac is going to sleep: a session
                // left here goes on there as soon as the user acts on it
                // from elsewhere, with no 30 s wait (X73).
                self.link.say_going_to_sleep().await;
                // Only one at work or waiting on something: an idle one
                // stays, so a short idle sleep moves nothing.
                let at_work = |s: &moonlet_proto::types::Session| crate::power::hand_over_at_sleep(&self.chat_states(s));
                let busy: Vec<(String, u64)> = own
                    .iter()
                    .filter(|s| records.get(&s.id).and_then(|r| r.get("pinned")).is_none_or(Value::is_null))
                    .filter(|s| at_work(s))
                    .map(|s| (s.id.clone(), epoch_of(records.get(&s.id))))
                    .collect();
                // Written down before anything is sent: a hand-over cut off
                // by the end of the hold, or by the daemon stopping, is sent
                // again. This sleep decides afresh what of this Mac's own
                // goes; one an earlier hand-over named that is not this
                // Mac's any more stays noted, to come back.
                let earlier = self.moves.pending();
                self.moves.remove(earlier.keys().map(String::as_str).filter(|id| own.iter().any(|s| s.id == *id)));
                self.moves.add(&busy);
                // The busy sessions' last changes go first, each on its
                // own, and each is handed over as soon as all of them are
                // sent; the idle ones' after that, with the time left. A
                // session the central host would continue from an older
                // copy stays here for now, as when the hand-over cannot be
                // sent: it goes at the next wake.
                let first: Vec<String> = busy.iter().map(|(id, _)| id.clone()).collect();
                let epochs: std::collections::BTreeMap<String, u64> = busy.into_iter().collect();
                let me = self.clone();
                let unsent = self
                    .session_copies
                    .send_for_sleep(&first, move |ids| {
                        let handed: Vec<(String, u64)> = ids.into_iter().filter_map(|id| epochs.get(&id).map(|e| (id, *e))).collect();
                        let d = me.clone();
                        async move {
                            if let Some(taken) = d.yield_sessions(&handed).await {
                                tracing::info!("handed {taken:?} to the central host before sleep");
                                d.asleep.lock().unwrap().taken.extend(taken);
                            }
                        }
                    })
                    .await;
                if !unsent.is_empty() {
                    tracing::info!("kept {unsent:?} here for the next wake: their last changes did not reach the central host in time");
                }
            }
            Power::Wake => {
                // The wiki catches up on what it missed asleep (X142 8).
                self.wiki_kick.notify_one();
                let sleeps = self.asleep.lock().unwrap().sleeps;
                if sleeps == 0 {
                    return;
                }
                // Who owns each session, as the central host says after the
                // wake, up to 5 s: never the link's state or records from
                // before the sleep, when it may have taken a session. What
                // it gave another member is let go of, not woken. With no
                // answer, the agents go on, as offline work does (ADR 0014),
                // but not before the central host, which heard this Mac
                // was going to sleep, would have waited 30 s (X73).
                let heard = self.link.sync_now(self.link.wake_wait(), true).await;
                if !heard {
                    tracing::info!("no word from the central host after the wake; agents go on by this Mac's records");
                }
                let _one = self.handing_over.lock().await;
                let (frozen, mut taken, epochs) = {
                    let mut asleep = self.asleep.lock().unwrap();
                    if asleep.sleeps != sleeps {
                        return;
                    }
                    asleep.sleeping = false;
                    asleep.frozen.extend(self.chats.release());
                    (std::mem::take(&mut asleep.frozen), std::mem::take(&mut asleep.taken), std::mem::take(&mut asleep.epochs))
                };
                // The hand-over not answered yet: one the central host took
                // meanwhile comes back as any; the rest is sent again, its
                // agents stopped until the central host answers. With no
                // word from it, there is no answer to wait for: they go on
                // with the rest, and the next sleep hands over afresh.
                let again = if heard {
                    let (took, again) = self.settle_moves(&me);
                    taken.extend(took);
                    again
                } else {
                    let all = self.moves.pending();
                    self.moves.withdraw(all.keys().map(String::as_str));
                    Vec::new()
                };
                let records = self.sessions.session_records();
                let sessions = self.sessions.list_sessions();
                let mut waiting = Vec::new();
                let frozen: Vec<_> = frozen
                    .into_iter()
                    .filter_map(|chat| {
                        let Some(s) = sessions.iter().find(|s| s.terminals.contains(&chat)) else {
                            // A chat of no session started while asleep.
                            self.chats.freeze(chat, false);
                            return None;
                        };
                        if again.iter().any(|(id, _)| *id == s.id) {
                            waiting.push((chat, s.id.clone()));
                            return None;
                        }
                        let record = records.get(&s.id);
                        let owner = record.and_then(|r| r.get("owner")).and_then(Value::as_str);
                        Some(crate::power::Frozen { chat, session: &s.id, owner, epoch: epoch_of(record), slept_at: epochs.get(&s.id).copied() })
                    })
                    .collect();
                for t in crate::power::to_thaw(&frozen, &taken, &me) {
                    self.chats.freeze(t, false);
                }
                // Never a step of a turn from before a move: the next
                // message resumes the conversation with a new agent.
                for t in crate::power::to_end(&frozen, &taken, &me) {
                    self.chats.stop(t, false);
                }
                if !again.is_empty() {
                    let unsent = self.session_copies.send_now().await;
                    let (send, kept): (Vec<_>, Vec<_>) = again.into_iter().partition(|(id, _)| !unsent.contains(id));
                    // What cannot be sent now stays here, awake.
                    self.moves.remove(kept.iter().map(|(id, _)| id.as_str()));
                    let answer = tokio::time::timeout(RESEND_WAIT, self.yield_sessions(&send)).await.ok().flatten();
                    let took = answer.unwrap_or_else(|| {
                        tracing::info!("no answer to the hand-over sent again; its agents go on here");
                        if self.asleep.lock().unwrap().sleeps == sleeps {
                            self.moves.withdraw(send.iter().map(|(id, _)| id.as_str()));
                        }
                        // An empty hand-over ends what the central host has
                        // not taken yet of the one sent (a central host from
                        // before takes nothing for it).
                        if let Some(host) = self.link.host() {
                            let none = serde_json::json!({ "sessions": [] });
                            tokio::spawn(async move { host.request(m::SESSION_YIELD, none).await });
                        }
                        Vec::new()
                    });
                    let mut asleep = self.asleep.lock().unwrap();
                    for (chat, session) in waiting {
                        if took.contains(&session) {
                            // Ended as the session is let go of.
                            continue;
                        }
                        if asleep.sleeps != sleeps {
                            // Asleep again meanwhile: that sleep's wake decides.
                            asleep.frozen.push(chat);
                        } else {
                            self.chats.freeze(chat, false);
                        }
                    }
                }
                // What the central host took for this sleep comes back once
                // idle there and untouched.
                let d = self.clone();
                tokio::spawn(async move { d.bring_back().await });
            }
        }
    }

    /// Asks the central host to take `sessions` (X73), each at the
    /// ownership number given, for this Mac's sleep. Once it answers, the
    /// hand-over is no longer noted in `moves.json`, and what it took
    /// comes back once idle there and untouched. None with no answer: the
    /// hand-over stays noted.
    async fn yield_sessions(&self, sessions: &[(String, u64)]) -> Option<Vec<String>> {
        if sessions.is_empty() {
            return Some(Vec::new());
        }
        let host = self.link.host()?;
        let ask = m::SessionYield {
            sessions: sessions.iter().map(|(id, _)| id.clone()).collect(),
            epochs: sessions.iter().cloned().collect(),
            why: None,
            pin: false,
        };
        let sleeps = self.asleep.lock().unwrap().sleeps;
        match host.request(m::SESSION_YIELD, serde_json::to_value(ask).ok()?).await {
            Ok(taken) => {
                let taken: Vec<String> = serde_json::from_value(taken).unwrap_or_default();
                // A sleep that began meanwhile noted its own hand-over of
                // what was not taken: it stays noted for that sleep.
                let newer = self.asleep.lock().unwrap().sleeps != sleeps;
                self.moves.remove(sessions.iter().map(|(id, _)| id.as_str()).filter(|id| !newer || taken.iter().any(|t| t == id)));
                let back: Vec<(String, u64)> = sessions.iter().filter(|(id, _)| taken.contains(id)).cloned().collect();
                self.session_copies.add_returning(&back);
                Some(taken)
            }
            Err(e) => {
                tracing::warn!("cannot hand sessions over for sleep: {}", e.message);
                None
            }
        }
    }

    /// The states of session `s`'s structured chats on this Mac.
    fn chat_states(&self, s: &moonlet_proto::types::Session) -> Vec<moonlet_proto::types::ChatState> {
        s.terminals.iter().filter(|t| self.chats.is_chat(**t)).filter_map(|t| self.chats.state(*t).ok()).collect()
    }

    /// Sorts the hand-overs not answered yet by this member's records
    /// (X73): one the account gives another member was taken while this
    /// Mac slept, and comes back once idle there and untouched; one still
    /// this member's at the number it was handed over at is given, to send
    /// again; the rest is no longer noted. Gives the sessions taken, and
    /// those to send again.
    fn settle_moves(&self, me: &str) -> (Vec<String>, Vec<(String, u64)>) {
        let records = self.sessions.session_records();
        let known = |id: &str| records.get(id).map(crate::power::Known::of);
        let settled = crate::power::settle(&self.moves.pending(), &self.moves.withdrawn(), known, me);
        self.session_copies.add_returning(&settled.taken);
        self.moves.remove(settled.taken.iter().map(|(id, _)| id.as_str()).chain(settled.dropped.iter().map(String::as_str)));
        (settled.taken.into_iter().map(|(id, _)| id).collect(), settled.again)
    }

    /// Settles a hand-over for sleep that this daemon noted and never heard
    /// answered (X73), once linked and awake, by the central host's word
    /// then: after the daemon started again, or after one withdrawn with
    /// no answer. One it took comes back as any. One still this Mac's goes
    /// again only while something in it still waits, an ask open or a
    /// message queued; one whose turn the stop cut off is idle here now,
    /// and stays.
    async fn hand_over_left(self: &Arc<Self>) {
        if (self.moves.pending().is_empty() && self.moves.withdrawn().is_empty()) || self.asleep.lock().unwrap().sleeping {
            return;
        }
        let info = self.link.info();
        if info.central.is_none() || info.worker.cloud || !self.sessions.has_account() || !matches!(info.state, m::LinkState::Connected { .. }) {
            return;
        }
        // The wake settles it itself.
        let Ok(_one) = self.handing_over.try_lock() else { return };
        // Records from before the stop do not say whether it was taken.
        if !self.link.sync_now(std::time::Duration::from_secs(5), false).await {
            return;
        }
        let (_, again) = self.settle_moves(&info.worker.id);
        let sessions = self.sessions.list_sessions();
        let waits = |id: &str| sessions.iter().filter(|s| s.id == id).any(|s| crate::power::still_waits(&self.chat_states(s)));
        let (again, idle): (Vec<_>, Vec<_>) = again.into_iter().partition(|(id, _)| waits(id));
        self.moves.remove(idle.iter().map(|(id, _)| id.as_str()));
        if again.is_empty() {
            return;
        }
        // What cannot be sent now waits for the next look.
        let unsent = self.session_copies.send_now().await;
        let send: Vec<_> = again.into_iter().filter(|(id, _)| !unsent.contains(id)).collect();
        if let Some(taken) = self.yield_sessions(&send).await {
            tracing::info!("handed {taken:?} to the central host, a hand-over from before this daemon started");
        }
    }

    /// Asks the central host to pin session `session` to `pinned`, or to
    /// unpin it (X73).
    async fn pin_at_central(&self, session: &str, pinned: Option<String>) -> Result<(), RpcError> {
        let host = self.link.host().ok_or_else(|| RpcError::new("unreachable", "the central host is not connected"))?;
        host.request(m::SESSION_PIN, serde_json::to_value(m::SessionPin { session: session.to_string(), pinned }).map_err(internal)?)
            .await?;
        Ok(())
    }

    /// `session.move` on a member (X73): moves a session to this Mac or to
    /// the central host, and keeps it there (pinned). It moves at the end
    /// of a running turn (`busy` until then), or now, cutting it off.
    async fn move_session(self: &Arc<Self>, r: m::SessionMove) -> Result<m::SessionBrought, RpcError> {
        let here = |session| m::SessionBrought { session, kept_on: None };
        let me = self.link.info().worker.id;
        let central = self.link.account_info().account;
        let record = self
            .sessions
            .session_records()
            .remove(&r.session)
            .ok_or_else(|| RpcError::new("not_found", "no such session in the account"))?;
        let owner = record.get("owner").and_then(Value::as_str).unwrap_or_default().to_string();
        if r.to == me {
            if owner == me {
                self.pin_at_central(&r.session, Some(me.clone())).await?;
                return self.sessions.session(&r.session).map(here).map_err(internal);
            }
            return self
                .bring_as(m::SessionBring { session: r.session, now: r.now, message: None, terminal: None, images: Vec::new() }, true, false)
                .await;
        }
        if r.to == central && owner == me {
            let s = self.sessions.session(&r.session).map_err(internal)?;
            let chats: Vec<moonlet_proto::TerminalId> = s.terminals.iter().copied().filter(|t| self.chats.is_chat(*t)).collect();
            let running = chats
                .iter()
                .any(|t| self.chats.state(*t).is_ok_and(|st| matches!(st.status.as_str(), "working" | "blocked")));
            if running && !r.now {
                return Err(RpcError::new("busy", "a turn is running; it moves when the turn ends"));
            }
            // Cut off now: the agents here stop first, as for sleep, so none
            // runs a step after the central host goes on. They go on again
            // if the session stays here.
            let frozen: Vec<moonlet_proto::TerminalId> =
                if running { chats.iter().copied().filter(|t| self.chats.freeze(*t, true)).collect() } else { Vec::new() };
            let handed = async {
                // What is new goes first, so the central host continues from
                // it; one it would continue from an older copy stays here.
                if self.session_copies.send_now().await.contains(&r.session) {
                    return Err(RpcError::new("unsent", "what is new of it could not be sent to the central host; it stays here"));
                }
                let host = self.link.host().ok_or_else(|| RpcError::new("unreachable", "the central host is not connected"))?;
                let taken = host
                    .request(
                        m::SESSION_YIELD,
                        serde_json::to_value(m::SessionYield {
                            sessions: vec![r.session.clone()],
                            epochs: [(r.session.clone(), epoch_of(Some(&record)))].into(),
                            why: Some("moved".into()),
                            pin: true,
                        })
                            .map_err(internal)?,
                    )
                    .await?;
                // Moved only once the central host says it took it.
                let taken: Vec<String> = serde_json::from_value(taken).map_err(internal)?;
                if !taken.contains(&r.session) {
                    return Err(RpcError::new("not_taken", "the central host could not take it; it stays here"));
                }
                Ok(())
            }
            .await;
            if let Err(e) = handed {
                for t in frozen {
                    self.chats.freeze(t, false);
                }
                return Err(e);
            }
            let mut moved = s;
            moved.owner = Some(moonlet_proto::types::SessionOwner { worker: central, name: String::new(), reachable: true, unreachable_since: None, asleep: false });
            return Ok(here(moved));
        }
        if r.to == central && owner == central {
            // It runs there already: it is kept there now.
            self.pin_at_central(&r.session, Some(central)).await?;
            return self
                .member_sessions()
                .into_iter()
                .find(|s| s.id == r.session)
                .map(here)
                .ok_or_else(|| RpcError::new("not_found", "no such session in the account"));
        }
        Err(RpcError::new("unsupported", "a session moves to this Mac or to the central host"))
    }

    /// `session.take_anyway` on a member (X73): the central host runs the
    /// session and has been offline for 30 s or more. This Mac takes it from
    /// its live copy, with a new conversation (the transcript stayed on the
    /// central host), and sends the takeover once the central host is back,
    /// which keeps it only if nothing moved the session meanwhile.
    async fn take_anyway(self: &Arc<Self>, session: &str) -> Result<moonlet_proto::types::Session, RpcError> {
        let info = self.link.info();
        let down = info.unreachable_since.map(|t| moonlet_core::paths::now_ms().saturating_sub(t)).unwrap_or(0);
        // 30 s; tests set a shorter wait.
        let needed: u64 = std::env::var("MOONLET_TEST_UNREACHABLE_MS").ok().and_then(|v| v.parse().ok()).unwrap_or(30_000);
        if info.unreachable_since.is_none() || down < needed {
            return Err(RpcError::new("reachable", "the central host has not been offline for 30 s"));
        }
        let record = self
            .sessions
            .session_records()
            .remove(session)
            .ok_or_else(|| RpcError::new("not_found", "no such session in the account"))?;
        let text = |f: &str| record.get(f).and_then(Value::as_str).map(str::to_string);
        if text("owner").as_deref() == Some(info.worker.id.as_str()) {
            return Err(RpcError::new("invalid_params", "that session is this Mac's own"));
        }
        // Only what the offline central host runs: another member's agent
        // goes on, and the central host would refuse the takeover after.
        if text("owner") != Some(self.link.account_info().account) {
            return Err(RpcError::new("elsewhere", "that session runs on another member"));
        }
        let epoch = record.get("epoch").and_then(Value::as_u64).unwrap_or(1);
        let released = self.sync.let_go(self.sync.hold(session).await?)?;
        let path = released.path.clone();
        self.session_copies.set_forced(session, Some(epoch));
        let adopted = match self.adopt_brought(session, &record, &released.repo, &path).await {
            Ok(adopted) => {
                self.sync.hand_over(released).await;
                adopted
            }
            // Its copy stays a copy, and no takeover is sent for it.
            Err(e) => {
                self.session_copies.set_forced(session, None);
                self.sync.restore(released);
                return Err(e);
            }
        };
        self.sessions
            .continue_chat(&adopted, moonlet_proto::types::ChatState::default())
            .map_err(internal)?;
        self.sessions.session(session).map_err(internal)
    }

    /// Sends the takeovers made while the central host was offline, once
    /// it is back (X73). One it keeps makes this Mac the owner; one it
    /// refuses, because the session moved meanwhile, is let go of here,
    /// with what was done meanwhile kept.
    async fn send_forced(self: &Arc<Self>) {
        let forced = self.session_copies.forced();
        if forced.is_empty() || !matches!(self.link.info().state, m::LinkState::Connected { .. }) {
            return;
        }
        let Some(host) = self.link.host() else { return };
        let me = self.link.info().worker.id;
        let records = self.sessions.session_records();
        for (session, base) in forced {
            // Kept, and the account says so now: nothing more to send.
            if records.get(&session).and_then(|r| r.get("owner")).and_then(Value::as_str) == Some(me.as_str()) {
                self.session_copies.set_forced(&session, None);
                continue;
            }
            let asked = host
                .request(
                    m::SESSION_TAKE,
                    serde_json::to_value(m::SessionTake { session: session.clone(), epoch: base, now: true, pin: false, forced: true, returning: false, chats_apart: true })
                        .unwrap_or_default(),
                )
                .await;
            match asked {
                // Still this Mac's to keep until the account names it the
                // owner, so nothing lets go of it meanwhile.
                Ok(_) => {
                    tracing::info!(%session, "the central host kept the takeover made while it was offline");
                    continue;
                }
                Err(e) if e.code == "disconnected" => return,
                // A refusal is final; anything else, such as its worktree
                // held by a git of its own just then, is sent again later.
                Err(e) if matches!(e.code.as_str(), "not_found" | "elsewhere" | "stale" | "pinned" | "forbidden") => {
                    tracing::info!(%session, "the central host refused the takeover: {}", e.message)
                }
                Err(e) => {
                    tracing::info!(%session, "the central host could not take the takeover yet: {}", e.message);
                    continue;
                }
            }
            self.session_copies.set_forced(&session, None);
        }
        self.let_go_of_lost().await;
    }

    /// `session.forward` on the central host (X72): the request goes to the
    /// member that owns the session while it is linked. Otherwise reads are
    /// answered from this host's copy, and the rest with `owner_offline`.
    async fn forward(self: &Arc<Self>, conn: &Arc<Conn>, mut r: m::SessionForward) -> HandlerResult {
        use crate::session_copies::scope;
        // A phone's request gets a phone's rules here, and goes on marked
        // as that phone's so the owner gives it them too (X40, X72). The
        // mark is this host's to set, never the client's.
        r.phone = phone_caller(conn).then(|| conn.phone.clone().unwrap_or_default());
        if r.phone.is_some() && !PHONE_METHODS.contains(&r.method.as_str()) {
            return Err(RpcError::new("forbidden", PHONE_REFUSED));
        }
        let record = self
            .sessions
            .session_records()
            .remove(&r.session)
            .ok_or_else(|| RpcError::new("not_found", "no such session in the account"))?;
        let owner = record.get("owner").and_then(Value::as_str).unwrap_or_default().to_string();
        let me = self.link.info().worker.id;
        // Taken over here for a message (X73), and sent to again by a
        // client that has not heard of it yet: it goes on here.
        if owner == me && takes_over(&r.method) && self.took_chats.lock().unwrap().contains_key(&r.session) {
            return Box::pin(self.deliver_here(conn, r)).await;
        }
        if owner.is_empty() || owner == me {
            return Err(RpcError::new("invalid_params", "that session is this host's own"));
        }
        let name = || self.sessions.member_names().remove(&owner).unwrap_or(owner.clone());
        if let Some(member) = self.workers.conn(&owner) {
            // A message or an answer goes only to a member that answers
            // now. One whose link went silent never gets it, so the client
            // can send it again, once, without a minute's wait (X73).
            let writes = takes_over(&r.method);
            if writes && !self.workers.answers(&owner, &member).await {
                // One that said it is going to sleep is asleep now: the
                // session goes on here at once (X73).
                if self.workers.asleep(&owner) {
                    return Box::pin(self.continue_for(conn, r, true)).await;
                }
                return Err(RpcError::new("owner_not_responding", format!("{} is not responding", name())));
            }
            return match member
                .request(m::SESSION_FORWARD, serde_json::to_value(&r).map_err(internal)?, std::time::Duration::from_secs(60))
                .await
            {
                // Sent, and the link went before the answer came: whether
                // the member got it is not known, so it is not sent again.
                Err(e) if writes && matches!(e.code.as_str(), "disconnected" | "timeout") => {
                    Err(RpcError::new("owner_lost", format!("{} stopped answering before it said whether it got this", name())))
                }
                answer => answer,
            };
        }
        let offline = || RpcError::new("owner_offline", format!("{} is not reachable", name()));
        match r.method.as_str() {
            m::CHAT_STATE => {
                let id = r.params.get("id").and_then(Value::as_u64).ok_or_else(|| RpcError::new("invalid_params", "a chat's id"))?;
                let state = u32::try_from(id)
                    .ok()
                    .and_then(|id| self.session_copies.copy_chat(&r.session, id))
                    .ok_or_else(|| RpcError::new("not_found", "the copy has no such chat"))?;
                ok(state.newest_within(m::CHAT_STATE_BYTES))
            }
            m::CHAT_SUMMARIES => {
                let info = self.session_copies.copy_info(&r.session)?;
                // Without their items, as this host's own (X40).
                ok(info
                    .chats
                    .into_iter()
                    .map(|mut c| {
                        c.state.items.clear();
                        serde_json::json!({ "id": c.terminal, "state": c.state })
                    })
                    .collect::<Vec<_>>())
            }
            // The PR's status too, so the phone's PR tab is never left waiting.
            m::GIT_STATUS | m::GIT_DIFF | m::GIT_LOG | m::GH_PRS | m::GH_PR_STATUS => {
                let path = self.session_copies.copy_path(&r.session).ok_or_else(offline)?;
                let p = scope(&r.method, r.params, &r.session, &path, "", &[])?;
                Box::pin(self.handle(conn, &r.method, p)).await
            }
            // A message or an answer continues the session here first, as
            // Continue here does (X73).
            method if takes_over(method) => Box::pin(self.continue_for(conn, r, false)).await,
            _ => Err(offline()),
        }
    }

    /// A message or an answer `r` for a session whose member is away (X73):
    /// this host takes the session over as `session.continue_here` does,
    /// by the same rules (30 s away, never one kept on its member), and
    /// delivers it here. Answers `{continued_on}`, this host's name.
    /// `probed` when the member was just pinged for it, so it is not again.
    async fn continue_for(self: &Arc<Self>, conn: &Arc<Conn>, r: m::SessionForward, probed: bool) -> HandlerResult {
        let one = lock_of(&self.continuing, &r.session);
        let _one = one.lock().await;
        let me = self.link.info().worker;
        let ours = |d: &Self| {
            d.sessions.session_records().get(&r.session).and_then(|rec| rec.get("owner")).and_then(Value::as_str) == Some(me.id.as_str())
                && d.took_chats.lock().unwrap().contains_key(&r.session)
        };
        // The message before this one took it over meanwhile.
        if ours(self) {
            return Box::pin(self.deliver_here(conn, r)).await;
        }
        if !probed {
            self.hear_if_asleep(&r.session).await;
        }
        self.continuable(&r.session, true, false)?;
        // Only a chat of the session's, before anything moves.
        let chat = r.params.get("id").and_then(Value::as_u64);
        let info = self.session_copies.copy_info(&r.session)?;
        if !info.chats.iter().any(|c| Some(u64::from(c.terminal)) == chat) {
            return Err(RpcError::new("forbidden", "that chat is not the session's"));
        }
        if let Err(e) = self.continue_here(&r.session, "could not be reached", true).await {
            // Continued here meanwhile by Continue here.
            if !ours(self) {
                return Err(e);
            }
        }
        Box::pin(self.deliver_here(conn, r)).await?;
        ok(serde_json::json!({ "continued_on": me.name }))
    }

    /// Delivers message or answer `r`, sent for the chats of a session
    /// this host took in from a copy (X73), to those chats here. An answer
    /// to a tool's ask, which the agent here asks again as its turn goes
    /// on, is given when it does.
    async fn deliver_here(self: &Arc<Self>, conn: &Arc<Conn>, r: m::SessionForward) -> HandlerResult {
        let was = r.params.get("id").and_then(Value::as_u64).and_then(|i| u32::try_from(i).ok());
        let (chat, asked) = {
            let took = self.took_chats.lock().unwrap();
            let took = took.get(&r.session).ok_or_else(|| RpcError::new("not_found", "that session was not taken in here"))?;
            let ask = r.params.get("ask").and_then(Value::as_str).unwrap_or_default();
            let chat = was.and_then(|w| took.chats.get(&w).copied()).ok_or_else(|| RpcError::new("not_found", "that chat did not go on here"))?;
            // Only while the session still runs it here: one that left and
            // came back another way has chats of its own now.
            if !self.sessions.session(&r.session).is_ok_and(|s| s.terminals.contains(&chat)) {
                return Err(RpcError::new("not_found", "that chat did not go on here"));
            }
            let asked = took.asks.get(ask).filter(|(c, _)| Some(*c) == was).map(|(_, a)| a.clone());
            (chat, asked)
        };
        let mut params = r.params;
        params["id"] = serde_json::json!(chat);
        if r.method == m::CHAT_PERMISSION {
            let ask: m::ChatPermission = serde_json::from_value(params.clone()).map_err(|e| RpcError::new("invalid_params", e.to_string()))?;
            let open = self.chats.state(chat).is_ok_and(|st| st.pending.iter().any(|p| p.id == ask.ask));
            if !open {
                let asked = asked.ok_or_else(|| RpcError::new("not_found", "that ask is not open"))?;
                self.chats.answer_when_asked(chat, &asked, &ask.decision, ask.message.as_deref()).map_err(|e| RpcError::new("not_found", format!("{e:#}")))?;
                return ok(true);
            }
        }
        Box::pin(self.handle(conn, &r.method, params)).await
    }

    /// `session.relay` from the central host (X72): attaches to a terminal
    /// of one of this member's sessions for a client there, or detaches.
    pub async fn relayed(self: &Arc<Self>, r: m::SessionRelay) -> HandlerResult {
        if r.op == "detach" {
            self.session_copies.relay_detach(r.relay);
            return ok(true);
        }
        // One of this member's sign-ins, for the Mac that started it (X75):
        // the central host checked which Mac that is.
        if r.signin {
            let me = self.link.info().worker.id;
            if self.signins_here.by(&me, r.terminal, std::time::Instant::now()).is_none() {
                return Err(RpcError::new("forbidden", "no such sign-in runs here"));
            }
            return self.session_copies.relay_attach(r.relay, r.terminal, r.cols.zip(r.rows));
        }
        let s = self
            .sessions
            .list_sessions()
            .into_iter()
            .find(|s| s.id == r.session && s.owner.is_none() && !s.archived)
            .ok_or_else(|| RpcError::new("not_found", "no such session here"))?;
        if !s.terminals.contains(&r.terminal) {
            return Err(RpcError::new("forbidden", "that terminal is not one of the session's"));
        }
        self.session_copies.relay_attach(r.relay, r.terminal, r.cols.zip(r.rows))
    }

    /// A request the central host passes on for one of this member's
    /// sessions (X72): only what [`scope`] lets through, aimed at that
    /// session, handled as for a paired device, never as the Mac's app,
    /// and as for a phone when the central host says a phone sent it.
    pub async fn forwarded(self: &Arc<Self>, r: m::SessionForward) -> HandlerResult {
        use crate::session_copies::{only_terminals, scope};
        let s = self
            .sessions
            .list_sessions()
            .into_iter()
            .find(|s| s.id == r.session && s.owner.is_none() && !s.archived)
            .ok_or_else(|| RpcError::new("not_found", "no such session here"))?;
        let p = scope(&r.method, r.params, &s.id, &s.path, &s.branch, &s.terminals)?;
        // A file named in a forwarded call stays inside the worktree, links
        // resolved, so a link in the session can't reach the rest of the Mac.
        crate::session_copies::files_inside(&p, Path::new(&s.path))?;
        // From one of the central host's phones: a phone's rules here too,
        // on top of what reaches a session on another member, and the
        // caller named after that phone's device id there.
        let id = self.terminals.new_client_id();
        let conn = match &r.phone {
            Some(device) => Conn::detached_phone(id, "moonlet-forwarded", Some(format!("forwarded:{device}"))),
            None => Conn::detached(id, "moonlet-forwarded", Some("forwarded".to_string())),
        };
        let reply = Box::pin(self.handle(&conn, &r.method, p)).await?;
        Ok(only_terminals(&r.method, reply, &s.terminals))
    }

    /// Lets go of this member's sessions that the central host gave
    /// another member (X73). What this member did meanwhile that the
    /// central host never got is kept: files in a leftovers folder, the
    /// conversation as a fork. The session's agent and terminals end, and
    /// its worktree stays where it is as the live copy kept in sync from
    /// the central host (X60), so typing here can bring it back.
    async fn let_go_of_lost(self: &Arc<Self>) {
        if !self.let_go_once(false).await {
            return;
        }
        // One that could not be let go of yet, such as while a round holds
        // its worktree, is tried again a little later, and again, until it
        // is let go of: from 2 s apart up to 10 s.
        let d = Arc::downgrade(self);
        tokio::spawn(async move {
            let mut wait = 2;
            loop {
                tokio::time::sleep(std::time::Duration::from_secs(wait)).await;
                wait = (wait * 2).min(10);
                let Some(d) = d.upgrade() else { return };
                if !d.let_go_once(true).await {
                    return;
                }
            }
        });
    }

    /// One look of [`Self::let_go_of_lost`], `later` for one of its later
    /// tries. A later try gives whether a session must still be tried
    /// again; any other, whether later tries must start for one.
    async fn let_go_once(self: &Arc<Self>, later: bool) -> bool {
        let mut one = self.letting_go.lock().await;
        let again = self.let_go_each(&mut one).await;
        if later {
            one.later = again;
            again
        } else if again && !one.later {
            one.later = true;
            true
        } else {
            false
        }
    }

    /// Lets go of each session another member owns now; true when one
    /// must be tried again.
    async fn let_go_each(self: &Arc<Self>, one: &mut LettingGo) -> bool {
        let info = self.link.info();
        if info.central.is_none() || info.worker.cloud {
            return false;
        }
        let records = self.sessions.session_records();
        let mut again = false;
        for s in self.sessions.list_sessions().into_iter().filter(|s| s.owner.is_none() && !s.archived) {
            let Some(owner) = records.get(&s.id).and_then(|r| r.get("owner")).and_then(Value::as_str) else {
                continue;
            };
            // One this Mac runs whatever the record says stays: a takeover
            // not answered yet, or one brought here before the news came.
            if owner == info.worker.id || self.sessions.kept_listed().contains(&s.id) {
                continue;
            }
            let kept = if one.kept.contains(&s.id) {
                Ok(None)
            } else {
                self.session_copies.keep_gap(&s).await
            };
            match kept {
                Ok(Some(folder)) => tracing::info!(session = %s.id, "kept what was done here meanwhile in {}", folder.display()),
                Ok(None) => {}
                Err(e) => {
                    // Nothing is let go of until what it holds is kept.
                    tracing::warn!(session = %s.id, "cannot keep what was done here meanwhile: {e:#}");
                    again = true;
                    continue;
                }
            }
            one.kept.insert(s.id.clone());
            if let Err(e) = self.sessions.let_go_session(&s.id).await {
                tracing::warn!(session = %s.id, "cannot let go of a session another member owns: {e:#}");
                again = true;
                continue;
            }
            one.kept.remove(&s.id);
            self.session_copies.forget_sent(&s.id);
            tracing::info!(session = %s.id, %owner, "another member runs this session now; its worktree stays, as a copy of it");
            self.copies.kick();
            // Its worktree, where it is, becomes the live copy (X60): the
            // new owner's files replace the ones there, whose gap was kept;
            // one changed there from now on keeps its version.
            let made_from = crate::copied_files::snapshot(&self.sessions, Path::new(&s.path), moonlet_core::sync::MAX_FILE)
                .await
                .ok()
                .map(|t| t.tree);
            if let Err(e) = self.sync.start_in_place(&s, made_from) {
                tracing::warn!(session = %s.id, "cannot keep a copy of it: {}", e.message);
            }
        }
        again
    }

    /// Stops keeping a session listed as this Mac's own whatever its record
    /// says (X73) once the record names this Mac, unless it is a takeover
    /// the central host has not answered yet.
    fn settle_kept_listed(&self) {
        let me = self.link.info().worker.id;
        let records = self.sessions.session_records();
        let forced = self.session_copies.forced();
        for id in self.sessions.kept_listed() {
            let owner = records.get(&id).and_then(|r| r.get("owner")).and_then(Value::as_str);
            if owner == Some(me.as_str()) && !forced.contains_key(&id) {
                self.sessions.keep_listed(&id, false);
            }
        }
    }

    /// The lock one bring of session `session` holds (X73).
    fn bring_lock(&self, session: &str) -> Arc<tokio::sync::Mutex<()>> {
        lock_of(&self.bringing, session)
    }

    /// Settles each bring cut off half way (X73), by the central host's
    /// word: one the central host gave up and this Mac did not take in is
    /// handed back (`session.give_back`), so it goes on there with its
    /// chats as they were; one it did not give up is forgotten. Every
    /// other session the account names this Mac the owner of and that it
    /// does not run is handed back too, as one an older version left so,
    /// or one given after its take's note was forgotten. A hand-back the
    /// central host refuses, or that fails [`crate::takes::BACK_TRIES`]
    /// times, is not sent again until the daemon starts again.
    async fn settle_takes(self: &Arc<Self>) {
        let info = self.link.info();
        if info.central.is_none() || info.worker.cloud || !self.sessions.has_account() || !matches!(info.state, m::LinkState::Connected { .. }) {
            return;
        }
        if self.asleep.lock().unwrap().sleeping {
            return;
        }
        let Ok(_one) = self.settling_takes.try_lock() else { return };
        let me = info.worker.id;
        let given_up = |id: &str, epoch: u64| {
            self.backs_refused.lock().unwrap().get(&(id.to_string(), epoch)).is_some_and(|n| *n >= crate::takes::BACK_TRIES)
        };
        let ids = |records: &std::collections::BTreeMap<String, moonlet_core::account::Record>| -> std::collections::BTreeSet<String> {
            let forced = self.session_copies.forced();
            let mut ids: std::collections::BTreeSet<String> = self.takes.pending().into_keys().collect();
            ids.extend(
                records
                    .iter()
                    .filter(|(_, r)| r.get("owner").and_then(Value::as_str) == Some(me.as_str()))
                    .filter(|(_, r)| !r.get("archived").and_then(Value::as_bool).unwrap_or(false))
                    .filter(|(id, r)| !given_up(id, epoch_of(Some(r))))
                    .map(|(id, _)| id.clone())
                    .filter(|id| self.sessions.session(id).is_err() && !forced.contains_key(id)),
            );
            ids
        };
        // A take whose bring is still under way is that bring's: its own
        // requests end with the link, and a central host building a long
        // answer can be silent for seconds. Unless the link has carried
        // nothing for BRING_SILENCE: then it is checked as any, and a dead
        // one made again, which ends the bring.
        let silent = self.link.host().map_or(std::time::Duration::ZERO, |h| h.silent_for());
        let bringing = |id: &str| silent < BRING_SILENCE && self.bring_lock(id).try_lock().is_err();
        // Nothing to look at, by this Mac's records: no network.
        if ids(&self.sessions.session_records()).iter().all(|id| bringing(id)) {
            return;
        }
        // Records from before do not say what the central host did.
        if !self.link.sync_now(std::time::Duration::from_secs(5), false).await {
            return;
        }
        let Some(host) = self.link.host() else { return };
        let records = self.sessions.session_records();
        for id in ids(&records) {
            // A bring of it under way settles it itself.
            let one = self.bring_lock(&id);
            let Ok(_bringing) = one.try_lock() else { continue };
            if self.session_copies.forced().contains_key(&id) {
                continue;
            }
            let known = records.get(&id).map(crate::power::Known::of);
            let take = self.takes.pending().get(&id).copied();
            let held = self.sessions.session(&id).is_ok();
            let epoch = match crate::takes::settle(take.as_ref(), known.as_ref(), held, &me, moonlet_core::paths::now_ms()) {
                crate::takes::Settle::Done => {
                    self.takes.remove(&id);
                    continue;
                }
                crate::takes::Settle::Wait => continue,
                crate::takes::Settle::GiveBack(epoch) if given_up(&id, epoch) => {
                    self.takes.remove(&id);
                    continue;
                }
                crate::takes::Settle::GiveBack(epoch) => epoch,
            };
            let back = serde_json::json!(m::SessionGiveBack { session: id.clone(), epoch });
            match host.request(m::SESSION_GIVE_BACK, back).await {
                Ok(_) => {
                    tracing::info!(session = %id, epoch, "handed back a session given to this Mac that it never took in");
                    self.takes.remove(&id);
                }
                // Not heard: again at the next look.
                Err(e) if crate::takes::unheard(&e.code) => {
                    tracing::info!(session = %id, "cannot hand the session back yet: {}", e.message);
                    return;
                }
                Err(e) => {
                    let tries = {
                        let mut all = self.backs_refused.lock().unwrap();
                        let n = all.entry((id.clone(), epoch)).or_insert(0);
                        *n = if crate::takes::back_refused(&e.code) { crate::takes::BACK_TRIES } else { *n + 1 };
                        *n
                    };
                    if tries >= crate::takes::BACK_TRIES {
                        tracing::warn!(session = %id, epoch, "the central host does not take the session back: {}", e.message);
                        self.takes.remove(&id);
                    } else {
                        tracing::info!(session = %id, epoch, "the central host could not take the session back yet: {}", e.message);
                    }
                }
            }
        }
    }

    /// Brings back the sessions the central host took for this Mac's sleep
    /// (X73), each once it is idle there and nobody typed into it: the
    /// central host decides, and refuses one at work (`busy`, tried again
    /// later, up to [`BRING_BACK_TRIES`] times) or used there (`used`,
    /// left there). The first time, every session this Mac made that the
    /// central host runs is looked at too: an older version handed them
    /// all over at every sleep. Never while this Mac sleeps.
    async fn bring_back(self: &Arc<Self>) {
        let info = self.link.info();
        if info.central.is_none() || info.worker.cloud || !self.sessions.has_account() {
            return;
        }
        if !matches!(info.state, m::LinkState::Connected { .. }) {
            return;
        }
        let _one = self.bringing_back.lock().await;
        let me = info.worker.id;
        let waiting = self.session_copies.returning();
        let first = self.session_copies.first_look_due();
        let mut ids: std::collections::BTreeSet<String> = waiting.keys().cloned().collect();
        if first {
            ids.extend(self.sessions.sessions_made_here());
        }
        let records = self.sessions.session_records();
        let here: std::collections::HashSet<String> = self.sessions.list_sessions().into_iter().map(|s| s.id).collect();
        let stop = |id: &str| {
            self.session_copies.drop_returning(id);
            self.bring_tries.lock().unwrap().remove(id);
        };
        for id in ids {
            if self.asleep.lock().unwrap().sleeping {
                return;
            }
            let Some(r) = records.get(&id) else {
                stop(&id);
                continue;
            };
            let owner = r.get("owner").and_then(Value::as_str);
            let epoch = r.get("epoch").and_then(Value::as_u64).unwrap_or(1);
            let archived = r.get("archived").and_then(Value::as_bool).unwrap_or(false);
            let pinned = r.get("pinned").and_then(Value::as_str).is_some();
            if owner == Some(me.as_str()) {
                // The record from before the hand-over, its news not here
                // yet: it waits. A newer one here means it is back.
                let stale = waiting.get(&id).is_some_and(|handed| epoch <= *handed);
                if !stale && here.contains(&id) {
                    stop(&id);
                }
                continue;
            }
            if owner.is_none() || archived || pinned {
                stop(&id);
                continue;
            }
            let bring = m::SessionBring { session: id.clone(), now: false, message: None, terminal: None, images: Vec::new() };
            match self.bring_as(bring, false, true).await {
                Ok(_) => {
                    tracing::info!(session = %id, "brought back the session the central host ran while this Mac slept");
                    stop(&id);
                }
                Err(e) if e.code == "disconnected" || e.code == "unreachable" => return,
                // At work there, this Mac's copy not made yet, or a hitch:
                // later, a while.
                Err(e) if matches!(e.code.as_str(), "busy" | "no_copy" | "timeout" | "failed" | "internal") => {
                    let tries = {
                        let mut all = self.bring_tries.lock().unwrap();
                        let n = all.entry(id.clone()).or_insert(0);
                        *n += 1;
                        *n
                    };
                    if tries >= BRING_BACK_TRIES {
                        tracing::info!(session = %id, "leaves the session where it runs after {tries} tries: {}", e.message);
                        stop(&id);
                    } else if !waiting.contains_key(&id) {
                        self.session_copies.add_returning(&[(id.clone(), epoch)]);
                    }
                }
                Err(e) => {
                    tracing::info!(session = %id, "leaves the session where it runs: {}", e.message);
                    stop(&id);
                }
            }
        }
        if first {
            self.session_copies.mark_looked_back();
        }
    }

    /// Sends this member's sessions to the central host, and keeps the
    /// central host's copies to the sessions that are still live (X72).
    pub fn keep_session_copies(self: &Arc<Self>) {
        // A give the central host stopped in the middle of may have left a
        // worktree on the copy's branch (X73): on the session's own again.
        if self.sessions.has_account() && self.link.info().central.is_none() {
            let d = self.clone();
            tokio::spawn(async move {
                for s in d.sessions.list_sessions().into_iter().filter(|s| !s.archived) {
                    // Under the give's lock: a give_back from the member
                    // that took it can repair the same worktree meanwhile.
                    let one = lock_of(&d.giving, &s.id);
                    let _one = one.lock().await;
                    // Read again under the lock: a give may have moved it on
                    // since the list was made.
                    let Ok(s) = d.sessions.session(&s.id) else { continue };
                    if s.archived {
                        continue;
                    }
                    if let Err(e) = own_branch_back(&s).await {
                        tracing::warn!(session = %s.id, "{e}");
                    }
                }
            });
        }
        let copies = Arc::downgrade(&self.session_copies);
        self.sessions.on_account_applied(move |changes| {
            if let Some(c) = copies.upgrade()
                && changes.iter().any(|c| c.kind == "session")
            {
                tokio::spawn(async move { c.drop_ended().await });
            }
        });
        // Sessions the central host gave another member, now and as the
        // news comes (X73); and those brought here, once it names this Mac.
        let d = Arc::downgrade(self);
        self.sessions.on_account_applied(move |changes| {
            if let Some(d) = d.upgrade()
                && changes.iter().any(|c| c.kind == "session")
            {
                d.settle_kept_listed();
                tokio::spawn(async move { d.let_go_of_lost().await });
            }
        });
        let d = self.clone();
        tokio::spawn(async move { d.let_go_of_lost().await });
        // Sessions the central host took for this Mac's sleep come back
        // (X73): looked at each time the link comes up, and again while one
        // still waits for its turn there to end.
        let d = Arc::downgrade(self);
        tokio::spawn(async move {
            let mut looked: Option<u64> = None;
            loop {
                tokio::time::sleep(BRING_BACK_EVERY).await;
                let Some(d) = d.upgrade() else { return };
                let since = match d.link.info().state {
                    m::LinkState::Connected { since } => Some(since),
                    _ => None,
                };
                let waiting = !d.session_copies.returning().is_empty();
                if since.is_some() {
                    d.hand_over_left().await;
                    // A bring cut off half way, or a session the account
                    // gives this Mac that it does not run.
                    d.settle_takes().await;
                }
                if since.is_some() && (since != looked || waiting) {
                    d.bring_back().await;
                }
                looked = since;
            }
        });
        // Takeovers made while the central host was offline, once it is back.
        let d = Arc::downgrade(self);
        tokio::spawn(async move {
            loop {
                tokio::time::sleep(std::time::Duration::from_secs(2)).await;
                let Some(d) = d.upgrade() else { return };
                d.send_forced().await;
            }
        });
        let d = Arc::downgrade(self);
        self.link.set_forwarder(Arc::new(move |r| {
            let d = d.clone();
            Box::pin(async move {
                let d = d.upgrade().ok_or_else(|| RpcError::new("gone", "the daemon is stopping"))?;
                d.forwarded(r).await
            })
        }));
        let d = Arc::downgrade(self);
        self.link.set_files_fetcher(Arc::new(move |r| {
            let d = d.clone();
            Box::pin(async move {
                let d = d.upgrade().ok_or_else(|| RpcError::new("gone", "the daemon is stopping"))?;
                Ok(serde_json::to_value(d.files_fetched(r, true).await?).unwrap())
            })
        }));
        let d = Arc::downgrade(self);
        self.link.set_relayer(Arc::new(move |r| {
            let d = d.clone();
            Box::pin(async move {
                let d = d.upgrade().ok_or_else(|| RpcError::new("gone", "the daemon is stopping"))?;
                d.relayed(r).await
            })
        }));
        let d = Arc::downgrade(self);
        self.link.set_shower(Arc::new(move |show| {
            let Some(d) = d.upgrade() else { return false };
            // Kept for an app that is not connected: the central host hears
            // so.
            let shown = d.local_apps.load(std::sync::atomic::Ordering::SeqCst) > 0;
            tokio::spawn(async move { d.present(show).await });
            shown
        }));
        let d = Arc::downgrade(self);
        self.link.set_signer(Arc::new(move |r| {
            let d = d.clone();
            Box::pin(async move {
                let d = d.upgrade().ok_or_else(|| RpcError::new("gone", "the daemon is stopping"))?;
                d.sign_in_here(&r.op, &r.entry, r.terminal).await
            })
        }));
        let d = Arc::downgrade(self);
        self.link.set_tunneler(Arc::new(move |r| {
            let d = d.clone();
            Box::pin(async move {
                let d = d.upgrade().ok_or_else(|| RpcError::new("gone", "the daemon is stopping"))?;
                Ok(serde_json::to_value(d.tunnel_here(r).await?).unwrap_or_default())
            })
        }));
        let d = Arc::downgrade(self);
        crate::copied_files::on_kept(Arc::new(move |k| {
            if let Some(d) = d.upgrade() {
                d.terminals.emit(Message::event(m::EV_FILES_KEPT, k));
            }
        }));
        self.session_copies.spawn();
        self.keep_copied_files();
    }

    /// Shows this Mac's app `show` (X75). A sign-in that comes back to
    /// another member's port gets that port forwarded from here first; when
    /// it is taken here, the URL waits for Retry. Says whether the app got
    /// it, as [`Self::show_in_app`].
    async fn present(self: &Arc<Self>, mut show: m::BrowserShow) -> bool {
        let me = self.link.info().worker.id;
        // Only the port the sign-in itself comes back to, never a
        // privileged one, whatever a member said.
        if show.forward.is_some() && (show.forward != moonlet_core::browser::redirect_port(&show.url) || show.forward < Some(1024)) {
            show.forward = None;
        }
        if let (Some(port), Some(member)) = (show.forward, show.member.clone())
            && member != me
            && show.to.is_none()
        {
            let d = Arc::downgrade(self);
            let to = member.clone();
            // Only this Mac was given the callback's key.
            let key = show.forward_key.clone().unwrap_or_default();
            let pass: crate::signin::Pass = Arc::new(move |request: Vec<u8>| {
                let d = d.clone();
                let member = to.clone();
                let key = key.clone();
                Box::pin(async move {
                    let d = d.upgrade().ok_or_else(|| RpcError::new("gone", "the daemon is stopping"))?;
                    d.tunnel_to(&member, port, key, request).await
                })
            });
            // Tests run every member on one machine: a forward listens a few
            // ports along there.
            let offset: u16 = std::env::var("MOONLET_TEST_FORWARD_OFFSET").ok().and_then(|v| v.parse().ok()).unwrap_or(0);
            if let Err(e) = self.forwards.open(port.saturating_add(offset), &member, pass).await {
                tracing::info!(port, "cannot forward a sign-in's port: {e}");
                show.port_taken = true;
                self.taken.keep(show.clone(), std::time::Instant::now());
            } else {
                show.port_taken = false;
            }
        }
        self.show_in_app(show)
    }

    /// Passes a request the browser made to this Mac's forward on to member
    /// `member`'s port, with the callback's `key`: through the central host,
    /// or straight to the member when this is the central host.
    async fn tunnel_to(&self, member: &str, port: u16, key: String, request: Vec<u8>) -> Result<Vec<u8>, RpcError> {
        use base64::Engine;
        let b64 = base64::engine::general_purpose::STANDARD;
        let r = m::TunnelOpen { member: member.to_string(), port, data: b64.encode(&request), key };
        let params = serde_json::to_value(&r).map_err(internal)?;
        let answer = if self.link.info().central.is_none() {
            let conn = self.workers.conn(member).ok_or_else(|| RpcError::new("gone", "that member is away"))?;
            conn.request(m::TUNNEL_OPEN, params, std::time::Duration::from_secs(20)).await?
        } else {
            let host = self.link.host().ok_or_else(|| RpcError::new("unreachable", "the central host is not connected"))?;
            host.request(m::TUNNEL_OPEN, params).await?
        };
        let answer: m::TunnelAnswer = serde_json::from_value(answer).map_err(internal)?;
        b64.decode(answer.data).map_err(|e| RpcError::new("invalid_params", e.to_string()))
    }

    /// `tunnel.open` for one of this member's sign-ins: only a port with a
    /// callback still waiting, with the key it was shown with, and only its
    /// loopback address. Another member, which never got the key, never
    /// reaches it.
    async fn tunnel_here(&self, r: m::TunnelOpen) -> Result<m::TunnelAnswer, RpcError> {
        use base64::Engine;
        let b64 = base64::engine::general_purpose::STANDARD;
        if !self.callbacks.waiting(r.port, &r.key).await {
            return Err(RpcError::new("forbidden", "no sign-in waits on that port"));
        }
        let request = b64.decode(&r.data).map_err(|e| RpcError::new("invalid_params", e.to_string()))?;
        let answer = crate::signin::answer(r.port, &request).await.map_err(internal)?;
        Ok(m::TunnelAnswer { data: b64.encode(answer) })
    }

    /// Sign-in `id` as this member has it (X75).
    fn sign_in_entry(&self, id: &str) -> Result<moonlet_proto::types::SignIn, RpcError> {
        self.sessions.sign_ins().into_iter().find(|e| e.id == id).ok_or_else(|| RpcError::new("not_found", "no such sign-in"))
    }

    /// Checks or runs sign-in `entry` on this member, with its own copy of
    /// the entry and only once its user approved those commands here.
    /// `start` answers its terminal at once, and `wait` for that `terminal`
    /// answers how it ended; `run` does both.
    async fn sign_in_here(self: &Arc<Self>, op: &str, entry: &str, terminal: Option<moonlet_proto::TerminalId>) -> Result<Value, RpcError> {
        let me = self.link.info().worker;
        let e = self.sign_in_entry(entry)?;
        let approved = self.approvals.approved(&e);
        match op {
            "check" => {
                let state = if !approved {
                    "needs_approval"
                } else if crate::signin::signed_in(&e.check, self.terminals.base_env()).await {
                    "signed_in"
                } else {
                    "signed_out"
                };
                Ok(serde_json::json!([m::SignInState { member: me.id, name: me.name, state: state.into() }]))
            }
            "run" | "start" if !approved => Err(RpcError::new("not_approved", format!("approve {} on {} first", e.name, me.name))),
            "start" => {
                let t = self.start_sign_in(&e)?;
                Ok(serde_json::to_value(m::SignInStarted { terminal: t, relayed: false }).map_err(internal)?)
            }
            "wait" => {
                // Only a sign-in Sign in on every member started here.
                let t = terminal
                    .filter(|t| self.signins_here.by(&me.id, *t, std::time::Instant::now()).is_some())
                    .ok_or_else(|| RpcError::new("forbidden", "no such sign-in runs here"))?;
                let exit = self.sign_in_ended(t).await;
                Ok(serde_json::to_value(m::SignInEnded { exit }).map_err(internal)?)
            }
            "run" => {
                let t = self.start_sign_in(&e)?;
                self.sign_in_ended(t).await;
                Ok(serde_json::json!(true))
            }
            _ => Err(RpcError::new("invalid_params", "op is check, start, wait or run")),
        }
    }

    /// Starts sign-in `e` in a terminal of this member, which this
    /// member's app shows, for any question it asks. One still running
    /// when its wait is over is stopped, whether anyone waits for it or
    /// not.
    fn start_sign_in(self: &Arc<Self>, e: &moonlet_proto::types::SignIn) -> Result<moonlet_proto::TerminalId, RpcError> {
        let home = std::env::var("HOME").unwrap_or_else(|_| "/".into());
        let t = self
            .terminals
            .create(m::TerminalCreate {
                cwd: home,
                command: vec!["/bin/sh".into(), "-c".into(), e.login.clone()],
                title: Some(format!("Sign in: {}", e.name)),
                ..Default::default()
            })
            .map_err(internal)?;
        let me = self.link.info().worker.id;
        self.signins_here.start(&me, t.id, &me, std::time::Instant::now());
        self.terminals.emit(Message::event(
            m::EV_SIGNIN_RUNNING,
            m::SignInRunning { terminal: t.id, name: e.name.clone(), member: None, member_name: None, relayed: false, exit: None },
        ));
        let d = self.clone();
        tokio::spawn(async move {
            d.sign_in_ended(t.id).await;
        });
        Ok(t.id)
    }

    /// Waits for sign-in terminal `t` to end, so the next member's opens
    /// after it, and gives how it ended. One still running when the wait
    /// is over is stopped first, so it never overlaps the next.
    async fn sign_in_ended(&self, t: moonlet_proto::TerminalId) -> Option<moonlet_proto::types::ExitInfo> {
        let running = || self.terminals.get(t).is_some_and(|term| term.info().exit.is_none());
        let end = std::time::Instant::now() + crate::signin::run_wait();
        while std::time::Instant::now() < end && running() {
            tokio::time::sleep(std::time::Duration::from_millis(300)).await;
        }
        if running() {
            tracing::info!(terminal = t, "a sign-in still runs after its wait: stopping it");
            let _ = self.terminals.kill(t, false);
            let stop = std::time::Instant::now() + std::time::Duration::from_secs(10);
            while std::time::Instant::now() < stop && running() {
                tokio::time::sleep(std::time::Duration::from_millis(100)).await;
            }
        }
        self.terminals.get(t).and_then(|term| term.info().exit)
    }

    /// On the central host: `signins.here` from member `from`. A check
    /// without a member goes to every member but `from`, this host
    /// included; anything for one member goes to it.
    /// A sign-in `start`ed is `from`'s alone: only it follows the terminal
    /// and waits for its end.
    async fn sign_ins_relayed(self: &Arc<Self>, from: &str, r: m::SignInsHere) -> Result<Value, RpcError> {
        let me = self.link.info().worker.id;
        let Some(member) = r.member.clone() else {
            return match r.op.as_str() {
                "check" => Ok(serde_json::to_value(self.checked_on_members(&r.entry, Some(from)).await).map_err(internal)?),
                _ => Err(RpcError::new("invalid_params", "name the member to sign in on")),
            };
        };
        if r.op == "wait" {
            let started = r.terminal.and_then(|t| self.signins_relayed.by(&member, t, std::time::Instant::now()));
            if started.as_deref() != Some(from) {
                return Err(RpcError::new("forbidden", "only the Mac that started a sign-in waits for it"));
            }
        }
        let answer = if member == me {
            self.sign_in_here(&r.op, &r.entry, r.terminal).await?
        } else {
            let conn = self.workers.conn(&member).filter(|c| !c.cloud.load(std::sync::atomic::Ordering::Relaxed)).ok_or_else(|| RpcError::new("away", "that member is away"))?;
            let to = m::SignInsHere { member: None, ..r.clone() };
            conn.request(m::SIGNINS_HERE, serde_json::to_value(&to).map_err(internal)?, crate::signin::RELAY_WAIT).await?
        };
        match r.op.as_str() {
            "start" => {
                let mut started: m::SignInStarted = serde_json::from_value(answer).map_err(internal)?;
                self.signins_relayed.start(&member, started.terminal, from, std::time::Instant::now());
                // This host's own terminal the Mac reaches as it does any;
                // another member's, through the relay.
                started.relayed = member != me;
                Ok(serde_json::to_value(started).map_err(internal)?)
            }
            "wait" => {
                if let Some(t) = r.terminal {
                    self.signins_relayed.end(&member, t);
                }
                Ok(answer)
            }
            _ => Ok(answer),
        }
    }

    /// `signins.attach` on the central host (X75): `conn` follows sign-in
    /// `r.terminal` on member `r.member` through the relay, only when it
    /// is the app of the Mac that started it: this host's own, or a paired
    /// Mac's whose daemon links as that member.
    async fn follow_sign_in(self: &Arc<Self>, conn: &Arc<Conn>, r: m::SignInAttach) -> Result<Value, RpcError> {
        let refused = || RpcError::new("forbidden", "only the Mac that started a sign-in follows it");
        let by = self.signins_relayed.by(&r.member, r.terminal, std::time::Instant::now()).ok_or_else(refused)?;
        let me = self.link.info().worker.id;
        let theirs = match conn.phone.as_deref() {
            None => by == me,
            // The Mac whose daemon links as `by`: with the app's pairing,
            // or with the worker link that pairing asked for.
            Some(device) => self
                .workers
                .owner(&by)
                .is_some_and(|o| o == device || self.mobile.minted_by(&o).as_deref() == Some(device)),
        };
        if !theirs || r.member == me {
            return Err(refused());
        }
        let member = self.workers.conn(&r.member).filter(|c| !c.cloud.load(std::sync::atomic::Ordering::Relaxed)).ok_or_else(|| RpcError::new("away", "that member is away"))?;
        let attach = m::SessionAttach { session: String::new(), terminal: r.terminal, cols: r.cols, rows: r.rows };
        self.session_copies.attach(conn, &member, attach, true).await
    }

    /// On the central host: this host's check of `entry`, and each linked
    /// member's but `except`'s.
    async fn checked_on_members(self: &Arc<Self>, entry: &str, except: Option<&str>) -> Vec<m::SignInState> {
        let mut out: Vec<m::SignInState> = self
            .sign_in_here("check", entry, None)
            .await
            .ok()
            .and_then(|v| serde_json::from_value(v).ok())
            .unwrap_or_default();
        let names = self.sessions.member_names();
        for w in self.workers.list() {
            let id = w.worker.id.clone();
            if Some(id.as_str()) == except {
                continue;
            }
            let Some(conn) = self.workers.conn(&id).filter(|c| !c.cloud.load(std::sync::atomic::Ordering::Relaxed)) else { continue };
            let ask = m::SignInsHere { op: "check".into(), entry: entry.to_string(), member: None, terminal: None };
            let got: Option<Vec<m::SignInState>> = match conn.request(m::SIGNINS_HERE, serde_json::to_value(&ask).unwrap_or_default(), std::time::Duration::from_secs(15)).await {
                Ok(v) => serde_json::from_value(v).ok(),
                Err(_) => None,
            };
            let name = names.get(&id).cloned().unwrap_or_else(|| w.worker.name.clone());
            // Named as this host knows each member.
            match got.and_then(|g| g.into_iter().next()) {
                Some(s) => out.push(m::SignInState { member: id, name, state: s.state }),
                None => out.push(m::SignInState { member: id, name, state: "away".into() }),
            }
        }
        out
    }

    /// Whether each member is signed in with `entry`: this one, and the
    /// others through the central host.
    async fn sign_ins_checked(self: &Arc<Self>, entry: &str) -> Result<Vec<m::SignInState>, RpcError> {
        self.sign_in_entry(entry)?;
        if self.link.info().central.is_none() {
            return Ok(self.checked_on_members(entry, None).await);
        }
        let mut out: Vec<m::SignInState> = serde_json::from_value(self.sign_in_here("check", entry, None).await?).map_err(internal)?;
        if let Some(host) = self.link.host() {
            let ask = m::SignInsHere { op: "check".into(), entry: entry.to_string(), member: None, terminal: None };
            if let Ok(v) = host.request(m::SIGNINS_HERE, serde_json::to_value(&ask).map_err(internal)?).await
                && let Ok(more) = serde_json::from_value::<Vec<m::SignInState>>(v)
            {
                out.extend(more);
            }
        }
        Ok(out)
    }

    /// Signs in with `entry` on member `member`, until its sign-in ends.
    /// Another member's terminal shows in this Mac's app too, followed
    /// through the central host, so the user answers what it asks here;
    /// and its end, which that terminal's exit does not bring here.
    async fn sign_in_on(self: &Arc<Self>, member: &str, entry: &str) -> Result<(), RpcError> {
        let info = self.link.info();
        if member == info.worker.id {
            self.sign_in_here("run", entry, None).await?;
            return Ok(());
        }
        let name = self.sign_in_entry(entry)?.name;
        let ask = |op: &str, terminal: Option<moonlet_proto::TerminalId>| m::SignInsHere { op: op.into(), entry: entry.to_string(), member: Some(member.to_string()), terminal };
        let started: m::SignInStarted = serde_json::from_value(self.sign_in_via_central(ask("start", None)).await?).map_err(internal)?;
        let mut running = m::SignInRunning {
            terminal: started.terminal,
            name,
            member: Some(member.to_string()),
            member_name: self.sessions.member_names().remove(member),
            relayed: started.relayed,
            exit: None,
        };
        self.terminals.emit(Message::event(m::EV_SIGNIN_RUNNING, running.clone()));
        let ended: m::SignInEnded = serde_json::from_value(self.sign_in_via_central(ask("wait", Some(started.terminal))).await?).map_err(internal)?;
        if let Some(exit) = ended.exit {
            running.exit = Some(exit);
            self.terminals.emit(Message::event(m::EV_SIGNIN_RUNNING, running));
        }
        Ok(())
    }

    /// `signins.here` `ask`, through the central host, or on it when this
    /// is the central host.
    async fn sign_in_via_central(self: &Arc<Self>, ask: m::SignInsHere) -> Result<Value, RpcError> {
        let info = self.link.info();
        if info.central.is_none() {
            return self.sign_ins_relayed(&info.worker.id, ask).await;
        }
        let host = self.link.host().ok_or_else(|| RpcError::new("unreachable", "the central host is not connected"))?;
        host.request(m::SIGNINS_HERE, serde_json::to_value(&ask).map_err(internal)?).await
    }

    /// On the central host: the user touched member `member`'s app, so the
    /// sign-ins waiting for a Mac go to it (X75).
    fn hand_to_mac(self: &Arc<Self>, member: &str) {
        let waiting: Vec<(std::time::Instant, m::BrowserShow)> = {
            let mut list = self.for_next_mac.lock().unwrap();
            list.retain(|(until, _)| *until > std::time::Instant::now());
            std::mem::take(&mut *list)
        };
        if waiting.is_empty() {
            return;
        }
        let d = self.clone();
        let member = member.to_string();
        tokio::spawn(async move {
            let me = d.link.info().worker.id;
            for (until, show) in waiting {
                let sent = if member == me {
                    d.present(show.clone()).await;
                    true
                } else if let Some(conn) = d.workers.conn(&member) {
                    conn.request(m::EV_BROWSER_SHOW, serde_json::to_value(&show).unwrap_or_default(), std::time::Duration::from_secs(10)).await.is_ok()
                } else {
                    false
                };
                // That Mac went away meanwhile: it waits for the next one,
                // until it lapses.
                if !sent {
                    d.for_next_mac.lock().unwrap().push((until, show));
                }
            }
        });
    }

    /// The user is active in this Mac's app (X75): passed on to the central
    /// host at most every 30 s; on the central host, or without one, kept.
    fn app_active(self: &Arc<Self>, now: u64) {
        let info = self.link.info();
        let mut p = self.presence.lock().unwrap();
        p.app_at = Some(now);
        if info.central.is_none() {
            p.last = Some((moonlet_core::browser::Client::Member(info.worker.id.clone()), now));
            drop(p);
            self.hand_to_mac(&info.worker.id);
            return;
        }
        if now.saturating_sub(p.sent_at) < 30_000 {
            return;
        }
        p.sent_at = now;
        drop(p);
        if let Some(host) = self.link.host() {
            tokio::spawn(async move {
                if let Err(e) = host.request(m::PRESENCE_ACTIVE, serde_json::json!({})).await {
                    tracing::debug!("cannot say where the user is: {}", e.message);
                }
            });
        }
    }

    /// Shows `show` in this Mac's app (X75), and says whether it did.
    /// While no app is connected it is kept, waiting with **Open**, for the
    /// app to take with `browser.pending` when it connects; the user's
    /// next activity in the app then reaches the central host at once.
    fn show_in_app(&self, mut show: m::BrowserShow) -> bool {
        // The forward has the key; the app never needs it.
        show.forward_key = None;
        let mut waiting = self.waiting_shows.lock().unwrap();
        if self.local_apps.load(std::sync::atomic::Ordering::SeqCst) > 0 {
            drop(waiting);
            self.terminals.emit(Message::event(m::EV_BROWSER_SHOW, show));
            return true;
        }
        show.waiting = true;
        waiting.keep(show, wall_ms());
        drop(waiting);
        self.presence.lock().unwrap().sent_at = 0;
        false
    }

    /// On the central host: a URL for member `id`'s app was kept there, as
    /// the app is not connected (X75). That member stays the last one the
    /// user used, but not an active one, until its app says otherwise.
    fn not_active_at(&self, id: &str) {
        let mut p = self.presence.lock().unwrap();
        if let Some((moonlet_core::browser::Client::Member(m), at)) = &mut p.last
            && m == id
        {
            *at = 0;
        }
    }

    /// `token` when the caller is a process the agent of chat `terminal`
    /// started, and the empty secret otherwise: a teammate's secret sits in
    /// files and environments other agents of this user can read (X127).
    async fn chat_agents_token<'a>(&self, conn: &Conn, terminal: moonlet_proto::TerminalId, token: &'a str) -> &'a str {
        let agent = self.chats.agent_pid(terminal);
        let lineage = match conn.peer_pid {
            Some(pid) => crate::signin::lineage(pid, std::process::id()).await,
            None => Vec::new(),
        };
        if agent.is_some_and(|a| lineage.contains(&a)) { token } else { "" }
    }

    /// The chat or terminal of this daemon the calling process was started
    /// from (X127), found by following its parents: what a request says of
    /// its own terminal is the caller's word, this is not. None for the app
    /// and for a process no terminal of this daemon started. Refused for an
    /// agent being ended ([`Self::refuse_being_ended`]), whose chat no longer
    /// names it: it is never taken for one no terminal started. Refused too
    /// for a teammate's chat whose teammate is not known here.
    async fn calling_terminal(&self, conn: &Conn) -> Result<Option<moonlet_proto::TerminalId>, RpcError> {
        let found = self.terminal_it_runs_in(conn).await;
        // After the look for its chat: an agent whose end begins in between
        // is in one of the two.
        self.refuse_being_ended(conn)?;
        if unproven_local(conn) && found.is_some_and(|t| self.sessions.teammate_not_known(t)) {
            return Err(RpcError::new("forbidden", "this chat's teammate is not known here"));
        }
        Ok(found)
    }

    /// Refuses a local process that is one this daemon is ending, or that
    /// descends from one.
    fn refuse_being_ended(&self, conn: &Conn) -> Result<(), RpcError> {
        if unproven_local(conn) && conn.peer_pid.is_some_and(|pid| self.chats.being_ended(pid)) {
            return Err(RpcError::new("forbidden", "this agent is being ended"));
        }
        Ok(())
    }

    /// [`Self::calling_terminal`], refusing none: also none for an agent
    /// being ended.
    async fn terminal_it_runs_in(&self, conn: &Conn) -> Option<moonlet_proto::TerminalId> {
        let lineage = crate::signin::lineage(conn.peer_pid?, std::process::id()).await;
        self.chats.chat_of_process(&lineage).or_else(|| self.terminals.terminal_of_process(&lineage))
    }

    /// The teammate a local process works for (X127): its chat's, or its
    /// session's. None for the app and for any other caller; an agent being
    /// ended is refused, also when its teammate was the last, and so is a
    /// chat whose teammate is not known.
    async fn teammate_caller(&self, conn: &Conn) -> Result<Option<moonlet_proto::types::Teammate>, RpcError> {
        if !unproven_local(conn) {
            return Ok(None);
        }
        if self.sessions.list_team().is_empty() && self.chats.teammates_chats().is_empty() {
            self.refuse_being_ended(conn)?;
            return Ok(None);
        }
        Ok(self.calling_terminal(conn).await?.and_then(|t| self.sessions.teammate_behind(t)))
    }

    /// Refuses a teammate's process `method` on a session, chat or terminal
    /// outside the teammate's projects (X127). A terminal made outside every
    /// session is refused too.
    async fn check_teammate_reach(&self, conn: &Conn, method: &str, p: &Value) -> Result<(), RpcError> {
        let caller = match self.teammate_caller(conn).await {
            // The hook of an agent being ended still links the PR it made.
            Err(_) if method == m::SESSION_PR_CREATED => None,
            caller => caller?,
        };
        let Some(t) = caller else { return Ok(()) };
        let forbidden = |e: anyhow::Error| RpcError::new("forbidden", format!("{e:#}"));
        let session = |id: Option<&str>| -> Result<(), RpcError> {
            let Some(id) = id else {
                return Err(RpcError::new("forbidden", format!("{} reaches only its own chat and the sessions of its projects", t.name)));
            };
            let s = self.sessions.session(id).map_err(|e| RpcError::new("not_found", format!("{e:#}")))?;
            self.sessions.teammate_reaches_session(&t, &s).map_err(forbidden)
        };
        let text = |key: &str| p.get(key).and_then(Value::as_str);
        // Its own workspace; the shared library to read only.
        let workspace = |ws: &str| -> Result<(), RpcError> {
            if ws == t.workspace || (ws == LIBRARY && TEAMMATE_LIBRARY_READS.contains(&method)) {
                return Ok(());
            }
            Err(RpcError::new("forbidden", format!("{} works only in its own workspace", t.name)))
        };
        match method {
            m::TERMINAL_CREATE => session(text("session_id")),
            m::SESSION_PROCESSES | m::SESSION_KILL_PROCESSES | m::SESSION_ARCHIVE | m::SESSION_UNARCHIVE => session(text("id")),
            m::EXEC_RUN | m::EXEC_ROUTE | m::SESSION_PR_CREATED => session(text("session")),
            // A machine is named, not its project: the user's to stop.
            m::CLOUD_DOWN => Err(RpcError::new("forbidden", format!("{} does not stop cloud machines", t.name))),
            m::CLOUD_UP => {
                self.sessions.teammate_reaches_project(&t, text("project").unwrap_or_default()).map_err(forbidden)?;
                text("session").map_or(Ok(()), |s| session(Some(s)))
            }
            m::ARTIFACT_READ => {
                let id = text("id").unwrap_or_default();
                if let Some((home, _)) = moonlet_core::artifact::parse_id(id) {
                    return match moonlet_core::artifact::workspace_of_home(home) {
                        Some(ws) => workspace(ws),
                        None => session(Some(home)),
                    };
                }
                match design_ref_of(id)? {
                    m::DesignRef::Workspace { workspace: ws, .. } => workspace(&ws),
                    m::DesignRef::Session { session: s, .. } => session(Some(&s)),
                }
            }
            m::DESIGN_SYSTEMS
            | m::DESIGN_SYSTEM_CREATE
            | m::DESIGN_SYSTEM_SYNC
            | m::DESIGN_SYSTEM_SYNCED
            | m::DESIGN_SYSTEM_PROGRESS
            | m::DESIGN_SYSTEM_REMOVE
            | m::DESIGN_LIST
            | m::DESIGN_CREATE
            | m::DESIGN_OPEN
            | m::DESIGN_CHECK
            | m::DESIGN_SNAP
            | m::DESIGN_REMOVE
            | m::ARTIFACT_LIST
            | m::ARTIFACT_SEARCH => {
                // A call that names neither is refused by its own handler.
                if let Some(ws) = text("workspace") {
                    workspace(ws)?;
                }
                if let Some(s) = text("session") {
                    session(Some(s))?;
                }
                // `design.check` names its design in `design`.
                match p.get("design").filter(|d| !d.is_null()).map(|d| serde_json::from_value::<m::DesignRef>(d.clone())) {
                    Some(Ok(m::DesignRef::Workspace { workspace: ws, .. })) => workspace(&ws)?,
                    Some(Ok(m::DesignRef::Session { session: s, .. })) => session(Some(&s))?,
                    Some(Err(_)) => return Err(RpcError::new("invalid_params", "a design's workspace or session")),
                    None => {}
                }
                // A design system reads its sources' code: those it is made
                // from, and on a sync those it was made from.
                let mut projects: Vec<String> = p
                    .get("sources")
                    .and_then(Value::as_array)
                    .into_iter()
                    .flatten()
                    .map(|s| s.get("project").and_then(Value::as_str).unwrap_or_default().to_string())
                    .collect();
                if method == m::DESIGN_SYSTEM_SYNC {
                    let record = self.design.record(text("workspace").unwrap_or_default(), text("slug").unwrap_or_default()).map_err(internal)?;
                    projects.extend(record.sources.into_iter().map(|s| s.project));
                }
                for project in &projects {
                    self.sessions.teammate_reaches_project(&t, project).map_err(forbidden)?;
                }
                Ok(())
            }
            _ => {
                let id = p.get("id").and_then(Value::as_u64).and_then(|id| u32::try_from(id).ok());
                let id = id.ok_or_else(|| RpcError::new("invalid_params", "a terminal's id"))?;
                self.sessions.teammate_reaches_terminal(&t, id).map_err(forbidden)
            }
        }
    }

    /// Whether a connection on the local socket is this Mac's app (X75):
    /// its `hello` sent the app credential, and the process at the other
    /// end, as the kernel says, runs the app beside this daemon's
    /// executable, or runs this executable started at a login: over SSH, at
    /// the console or by root (`moonletd proxy`, which vouches for the app on
    /// an SSH host, or `pair` and `tailnet` on a host without the app).
    /// Anything it cannot tell is not the app.
    /// Refuses a message to a teammate's chat from a local process that is
    /// not the app (X127): the chat runs its allowed commands unasked, so
    /// whoever may message it may make it change tasks.
    fn only_the_user_messages_a_teammate(&self, conn: &Conn, chat: moonlet_proto::TerminalId) -> Result<(), RpcError> {
        match self.sessions.teammate_of(chat) {
            Some(t) if unproven_local(conn) => Err(RpcError::new("forbidden", format!("only you message {}", t.name))),
            _ => Ok(()),
        }
    }

    pub fn proves_app(&self, sent: Option<&str>, peer_pid: Option<u32>) -> bool {
        use moonlet_core::app_token::{self, Peer};
        let Some(sent) = sent else { return false };
        if self.app_token.is_empty() || !app_token::matches(&self.app_token, sent) {
            return false;
        }
        let (Some(pid), Ok(daemon)) = (peer_pid, std::env::current_exe()) else {
            return false;
        };
        let exe = moonlet_core::process::executable(pid);
        let peer = exe
            .as_deref()
            .map_or(Peer::Other, |exe| app_token::peer(exe, &daemon, self.test_app_exe.as_deref()));
        let app = match peer {
            Peer::App => true,
            Peer::Moonletd => {
                app_token::vouched(&app_token::ancestors(pid), std::process::id(), self.test_sshd_exe.as_deref())
            }
            Peer::Other => false,
        };
        if !app {
            tracing::warn!(?exe, ?peer, "a connection with the app credential is not the app");
        }
        app
    }

    /// Whether a local connection runs this daemon's own executable and
    /// sent this Mac's app credential (X113): the daemon a login starts,
    /// asking a daemon started at system start for its terminals. Unlike
    /// [`Self::proves_app`], no login need vouch for it: launchd started it.
    pub fn proves_own_daemon(&self, sent: &str, peer_pid: Option<u32>) -> bool {
        use moonlet_core::app_token::{self, Peer};
        if self.app_token.is_empty() || !app_token::matches(&self.app_token, sent) {
            return false;
        }
        let (Some(pid), Ok(daemon)) = (peer_pid, std::env::current_exe()) else {
            return false;
        };
        moonlet_core::process::executable(pid).is_some_and(|exe| app_token::peer(&exe, &daemon, None) == Peer::Moonletd)
    }

    /// This Mac's app connected, or (`false`) one of its connections
    /// closed (X75).
    pub fn app_connection(&self, open: bool) {
        use std::sync::atomic::Ordering::SeqCst;
        let _waiting = self.waiting_shows.lock().unwrap();
        if open {
            self.local_apps.fetch_add(1, SeqCst);
        } else {
            self.local_apps.fetch_sub(1, SeqCst);
        }
    }

    /// The paired phone `device` connected, with what waited for it, or
    /// (`false`) one of its connections closed (X75).
    pub fn phone_connection(&self, device: &str, open: bool) -> Vec<m::BrowserShow> {
        let mut phones = self.phone_shows.lock().unwrap();
        if open {
            *phones.open.entry(device.to_string()).or_default() += 1;
            return phones.waiting.remove(device).map(|mut w| w.take(wall_ms())).unwrap_or_default();
        }
        if let Some(n) = phones.open.get_mut(device) {
            *n -= 1;
            if *n == 0 {
                phones.open.remove(device);
            }
        }
        Vec::new()
    }

    /// A URL from one of this Mac's terminals or agents (X75). It opens
    /// here at once while the user is active in this Mac's app; else the
    /// central host finds where the user is. Without one, or while it is
    /// unreachable, it waits here with **Open**.
    async fn open_url(self: &Arc<Self>, r: m::BrowserOpen, caller: Option<u32>) -> Result<(), RpcError> {
        let session_name = r.session.as_deref().and_then(|s| self.sessions.session(s).ok()).map(|s| s.name);
        let info = self.link.info();
        // A sign-in that comes back to a port its own command listens on.
        let callback = self.callbacks.register(&r.url, caller).await;
        let (forward, forward_key) = match callback {
            Some((port, key)) => (Some(port), Some(key)),
            None => (None, None),
        };
        // A device sign-in's code, from what its terminal printed: the
        // output just written may still be on its way, so it looks twice.
        let mut code = None;
        if let Some(t) = r.terminal {
            for _ in 0..2 {
                code = self.terminals.read_text(t, Some(40)).ok().and_then(|read| moonlet_core::browser::one_time_code(&read.text));
                if code.is_some() {
                    break;
                }
                tokio::time::sleep(std::time::Duration::from_millis(200)).await;
            }
        }
        let mut show = m::BrowserShow {
            url: r.url,
            from: info.worker.name,
            session: r.session,
            session_name,
            forward,
            forward_key,
            to: None,
            device: None,
            waiting: false,
            member: Some(info.worker.id.clone()),
            port_taken: false,
            code,
        };
        let now = wall_ms();
        if info.central.is_none() {
            self.show_where_the_user_is(show).await;
            return Ok(());
        }
        let here = moonlet_core::browser::opens_here(self.presence.lock().unwrap().app_at, now);
        if here {
            self.present(show).await;
            return Ok(());
        }
        let routed = match self.link.host() {
            Some(host) => host
                .request(
                    m::BROWSER_ROUTE,
                    serde_json::to_value(m::BrowserRoute {
                        url: show.url.clone(),
                        session: show.session.clone(),
                        session_name: show.session_name.clone(),
                        forward: show.forward,
                        forward_key: show.forward_key.clone(),
                        code: show.code.clone(),
                    })
                    .map_err(internal)?,
                )
                .await
                .is_ok(),
            None => false,
        };
        if !routed {
            show.waiting = true;
            self.present(show).await;
        }
        Ok(())
    }

    /// On the central host, or a Mac without one: shows `show` on the client
    /// the user used last (X75). With none known, this Mac's app.
    async fn show_where_the_user_is(self: &Arc<Self>, mut show: m::BrowserShow) {
        use moonlet_core::browser::Client;
        let me = self.link.info().worker.id;
        let last = self.presence.lock().unwrap().last.clone();
        let Some((client, waiting)) = moonlet_core::browser::route(last.as_ref(), wall_ms()) else {
            self.present(show).await;
            return;
        };
        show.waiting = waiting;
        match client {
            Client::Phone(device) => {
                // One that comes back to a member's localhost finishes on a
                // Mac: the next one the user touches gets it too.
                if show.forward.is_some() {
                    self.for_next_mac.lock().unwrap().push((std::time::Instant::now() + crate::signin::LIFETIME, show.clone()));
                }
                show.to = Some("phone".into());
                show.device = Some(device.clone());
                // A phone opens no forward: it never gets the key.
                show.forward_key = None;
                let mut phones = self.phone_shows.lock().unwrap();
                if phones.open.get(&device).is_some_and(|n| *n > 0) {
                    drop(phones);
                    self.terminals.emit(Message::event(m::EV_BROWSER_SHOW, show));
                } else {
                    // That phone is away: it hears it when it connects.
                    show.waiting = true;
                    phones.waiting.entry(device).or_default().keep(show, wall_ms());
                }
            }
            Client::Member(id) if id == me => {
                if !self.present(show).await {
                    self.not_active_at(&id);
                }
            }
            Client::Member(id) => {
                let answer = match self.workers.conn(&id) {
                    Some(conn) => conn
                        .request(m::EV_BROWSER_SHOW, serde_json::to_value(&show).unwrap_or_default(), std::time::Duration::from_secs(10))
                        .await
                        .ok(),
                    None => None,
                };
                match answer {
                    // That member is away: here, waiting with Open.
                    None => {
                        show.waiting = true;
                        self.present(show).await;
                    }
                    // It kept the URL for its app, which is not connected.
                    Some(v) if v.get("kept") == Some(&Value::Bool(true)) => self.not_active_at(&id),
                    Some(_) => {}
                }
            }
        }
    }

    /// The patterns of the project `identity` names; the default without
    /// one (X74).
    fn copied_patterns(&self, identity: Option<&moonlet_proto::types::ProjectIdentity>) -> Vec<String> {
        match identity {
            Some(i) => self.sessions.copied_files(i).0,
            None => moonlet_core::copied_files::DEFAULT.iter().map(|s| s.to_string()).collect(),
        }
    }

    /// `session.files_fetch` on the central host (X74): the copied files of
    /// a session it runs, with the bytes a member's live copy lacks.
    async fn files_fetched(&self, r: m::SessionFilesFetch, cloud: bool) -> Result<m::SessionFilesFetched, RpcError> {
        let me = self.link.info().worker.id;
        let record = self
            .sessions
            .session_records()
            .remove(&r.session)
            .ok_or_else(|| RpcError::new("not_found", "no such session in the account"))?;
        if record.get("owner").and_then(Value::as_str) != Some(me.as_str()) {
            return Err(RpcError::new("elsewhere", "that session runs on another member"));
        }
        let s = self.sessions.session(&r.session).map_err(internal)?;
        let identity = self.sessions.list_projects().into_iter().find(|p| p.id == s.project_id).map(|p| p.identity);
        if cloud && !identity.as_ref().is_some_and(|i| self.sessions.copied_files(i).1) {
            // None, so the machine removes those it had before the switch
            // went off.
            return Ok(m::SessionFilesFetched::default());
        }
        let patterns = self.copied_patterns(identity.as_ref());
        let files = crate::copied_files::answer(Path::new(&s.path), &patterns, &r.have).await.map_err(internal)?;
        Ok(m::SessionFilesFetched { files, patterns })
    }

    /// Keeps the copied files of this Mac's live copies (X60) those of the
    /// sessions the central host runs, and its checkouts in step with the
    /// central host's (X74), every second.
    fn keep_copied_files(self: &Arc<Self>) {
        let d = Arc::downgrade(self);
        tokio::spawn(async move {
            loop {
                tokio::time::sleep(std::time::Duration::from_secs(1)).await;
                let Some(d) = d.upgrade() else { return };
                let info = d.link.info();
                if info.worker.cloud {
                    // A cloud machine's routed copies, when its central
                    // host lets them have the files.
                    let Some(host) = d.link.host() else { continue };
                    for (session, path, member) in d.sync.run_copies() {
                        // A member's session's files come from that member,
                        // through the central host (X89).
                        let peer = match member {
                            Some(m) => crate::peer::Peer::Relay(host.clone(), m),
                            None => crate::peer::Peer::Link(host.clone()),
                        };
                        if let Err(e) = d.fetch_copied_files(&peer, &session, &path, None).await {
                            tracing::debug!(%session, "no copied files: {e:#}");
                        }
                    }
                    continue;
                }
                if info.central.is_none() || !d.sessions.has_account() {
                    continue;
                }
                let Some(host) = d.link.host() else { continue };
                for (session, path, identity) in d.sync.live_copies() {
                    if let Err(e) = d.fetch_copied_files(&crate::peer::Peer::Link(host.clone()), &session, &path, identity.as_ref()).await {
                        tracing::debug!(%session, "cannot fetch the copied files: {e:#}");
                    }
                }
                // Each checkout in step with the central host's.
                let me = info.worker.id.clone();
                for p in d.sessions.list_projects() {
                    if p.identity.root.is_none() || !Path::new(&p.path).is_dir() {
                        continue;
                    }
                    let patterns = d.copied_patterns(Some(&p.identity));
                    if let Err(e) = d.checkouts.exchange(&host, &p.identity, &p.name, Path::new(&p.path), &patterns, &me).await {
                        tracing::debug!(project = %p.name, "cannot keep the checkout's copied files: {e:#}");
                    }
                }
            }
        });
    }

    async fn fetch_copied_files(&self, host: &crate::peer::Peer, session: &str, path: &Path, identity: Option<&moonlet_proto::types::ProjectIdentity>) -> anyhow::Result<()> {
        // A cloud machine has no account: it takes the central host's list.
        let cloud = self.link.info().worker.cloud;
        let patterns = match crate::copied_files::lists().lock().unwrap().get(session) {
            Some(known) if cloud => known.clone(),
            _ => self.copied_patterns(identity),
        };
        let have: std::collections::BTreeMap<String, String> = moonlet_core::copied_files::manifest(path, &patterns, |_, _| false, 0)
            .await?
            .into_iter()
            .map(|e| (e.path, e.sha))
            .collect();
        let fetched = host
            .request(
                m::SESSION_FILES_FETCH,
                serde_json::to_value(m::SessionFilesFetch { session: session.to_string(), have })?,
                std::time::Duration::from_secs(60),
            )
            .await
            .map_err(|e| anyhow::anyhow!("{}: {}", e.code, e.message))?;
        let fetched: m::SessionFilesFetched = serde_json::from_value(fetched)?;
        let patterns = if cloud {
            crate::copied_files::lists().lock().unwrap().insert(session.to_string(), fetched.patterns.clone());
            fetched.patterns
        } else {
            patterns
        };
        let manifest: Vec<_> = fetched.files.into_iter().map(crate::copied_files::from_wire).collect();
        let name = path.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_else(|| session.to_string());
        let label = crate::sync::segment(&name);
        crate::copied_files::take(&moonlet_core::paths::home(), &label, &format!("live:{session}"), path, &patterns, &manifest, cloud).await?;
        Ok(())
    }

    /// Keeps this member's design copies (X71): a round when the design
    /// folders change, when the link changes, and when another member's
    /// change to a design's record comes.
    pub fn keep_design_copies(self: &Arc<Self>) {
        let copies = Arc::downgrade(&self.copies);
        self.link.on_account_in_step({
            let copies = copies.clone();
            move || {
                if let Some(c) = copies.upgrade() {
                    c.kick();
                }
            }
        });
        self.sessions.on_account_applied(move |changes| {
            if let Some(c) = copies.upgrade()
                && changes.iter().any(|c| c.kind == "design")
            {
                c.kick();
            }
        });
        // Its record says while its agent works, so another member's Move
        // here can tell the owner looks busy.
        let d = Arc::downgrade(self);
        self.copies.on_busy(move |item| {
            let Some(d) = d.upgrade() else { return false };
            let agent = match item.kind {
                moonlet_core::design::replica::Kind::System => d.design.record(&item.workspace, &item.slug).ok().and_then(|r| r.agent),
                moonlet_core::design::replica::Kind::Design => d
                    .design
                    .workspace_design(&item.workspace, &item.slug)
                    .and_then(|at| d.design.design_record(&at))
                    .ok()
                    .and_then(|r| r.agent),
            };
            agent.is_some_and(|id| {
                d.terminals.list().iter().any(|t| {
                    t.id == id && matches!(t.agent_state, moonlet_proto::types::AgentState::Working | moonlet_proto::types::AgentState::Blocked)
                })
            })
        });
        // An item another member owns now: its agent here stops.
        let d = Arc::downgrade(self);
        self.copies.on_lost(move |item| {
            let Some(d) = d.upgrade() else { return };
            match item.kind {
                moonlet_core::design::replica::Kind::System => d.stop_sync_agent(&item.workspace, &item.slug),
                moonlet_core::design::replica::Kind::Design => {
                    let Ok(at) = d.design.workspace_design(&item.workspace, &item.slug) else { return };
                    if let Some(id) = d.design.design_record(&at).ok().and_then(|r| r.agent) {
                        let _ = d.terminals.kill(id, true);
                    }
                    // Its conversations go on on the member that owns it now:
                    // one kept here is never gone on from, should it come back.
                    if let Err(e) = d.design.forget_conversation(&at) {
                        tracing::warn!("design {}'s kept conversation stays after another member took it: {e:#}", item.slug);
                    }
                }
            }
        });
        let mut events = self.terminals.subscribe_events();
        let copies = self.copies.clone();
        tokio::spawn(async move {
            loop {
                use moonlet_core::design::replica::Item;
                match events.recv().await {
                    // The item whose folder changed is read again.
                    Ok(Message::Event { name, data }) if name == m::EV_DESIGN_CHANGED => {
                        let ws = data.get("workspace").and_then(Value::as_str).unwrap_or_default();
                        let text = |f: &str| data.get(f).and_then(Value::as_str);
                        match (text("system"), text("design")) {
                            (Some(slug), _) => copies.changed(Item::system(ws, slug)),
                            (None, Some(slug)) => copies.changed(Item::design(ws, slug)),
                            _ => {}
                        }
                        copies.kick();
                    }
                    Ok(Message::Event { name, .. }) if name == m::EV_LINK_CHANGED => {
                        copies.link_changed();
                        copies.kick();
                    }
                    // A design or sync agent starting or stopping: its
                    // record says so soon, for another member's Move here.
                    Ok(Message::Event { name, data }) if name == m::EV_TERMINAL_UPDATED => {
                        if data.get("design").is_some_and(|d| !d.is_null()) {
                            copies.kick();
                        }
                    }
                    Ok(_) | Err(tokio::sync::broadcast::error::RecvError::Lagged(_)) => {}
                    Err(_) => return,
                }
            }
        });
        self.copies.spawn();
    }

    /// A design's snapshots as its agent works (X65): a workspace design's
    /// agent's, and a session's agent's for that session's designs (entry
    /// 12). When the agent starts working, the edits by hand not kept yet
    /// are kept, if `chat.send` did not keep them already (see
    /// [`Self::keep_before_message`]), so the turn's snapshot holds only
    /// the agent's work; when its turn ends, done, stopped (idle) or
    /// failed (error), the turn's snapshot is taken. Each is
    /// taken in the order its event came, one after the other, without
    /// holding up the events. A turn that starts without `chat.send` keeps
    /// the edits only once the daemon hears the agent works, so its first
    /// writes could go with them; none does on a design with edits waiting
    /// (the first message comes as the design is made, and a queued one
    /// after the turn's snapshot). Runs for the daemon's life.
    pub fn snapshot_agent_turns(self: &Arc<Self>) {
        use moonlet_proto::types::{AgentState, TerminalInfo};
        let mut events = self.terminals.subscribe_events();
        let (steps, mut todo) = tokio::sync::mpsc::unbounded_channel::<(TurnOf, AgentStep)>();
        let d = self.clone();
        tokio::spawn(async move {
            while let Some((of, step)) = todo.recv().await {
                while d.turns_held.as_deref().is_some_and(Path::exists) {
                    tokio::time::sleep(std::time::Duration::from_millis(20)).await;
                }
                for at in d.designs_of_turn(&of).await {
                    d.agent_snapshot(&at, step).await;
                }
            }
        });
        // The agents in a turn: from working until done, idle (stopped) or
        // error; asking the user is still within it. One already at work or
        // asking as the watch starts, such as a question kept through a
        // restart, is in its turn, as is one first heard asking.
        let mut in_turn: std::collections::HashSet<_> = self
            .terminals
            .list()
            .into_iter()
            .filter(|t| turn_of(t).is_some() && matches!(t.agent_state, AgentState::Working | AgentState::Blocked))
            .map(|t| t.id)
            .collect();
        tokio::spawn(async move {
            loop {
                let message = match events.recv().await {
                    Ok(m) => m,
                    Err(tokio::sync::broadcast::error::RecvError::Lagged(_)) => continue,
                    Err(_) => return,
                };
                let Message::Event { name, data } = message else { continue };
                if name != m::EV_TERMINAL_UPDATED {
                    continue;
                }
                let Ok(t) = serde_json::from_value::<TerminalInfo>(data) else { continue };
                let Some(of) = turn_of(&t) else { continue };
                let step = match t.agent_state {
                    AgentState::Working if in_turn.insert(t.id) => AgentStep::Starts,
                    AgentState::Blocked => {
                        in_turn.insert(t.id);
                        continue;
                    }
                    AgentState::Done | AgentState::Idle | AgentState::Error if in_turn.remove(&t.id) => AgentStep::EndsTurn,
                    _ => continue,
                };
                if steps.send((of, step)).is_err() {
                    return;
                }
            }
        });
    }

    /// Keeps this Mac from idle sleep while any of its agents is in the
    /// middle of a turn (X73, [`crate::power::mid_turn`]): its chats by their
    /// `chat.state`, its agent tabs by `terminal.updated`, each let go of as
    /// it ends, exits or is removed. All of them are looked at again as the
    /// watch starts, after a restart or a live upgrade among it, and after
    /// it missed events. Runs for the daemon's life.
    pub fn keep_awake_for_turns(self: &Arc<Self>) {
        use crate::power::{Agent, mid_turn};
        use moonlet_proto::types::TerminalInfo;
        let mut events = self.terminals.subscribe_events();
        let d = self.clone();
        let now = move || -> std::collections::HashSet<moonlet_proto::TerminalId> {
            let chats = d.chats.summaries().into_iter().filter(|(_, st)| mid_turn(Agent::Chat(st))).map(|(id, _)| id);
            let tabs = d.terminals.list().into_iter().filter(|t| mid_turn(Agent::Tab(t))).map(|t| t.id);
            chats.chain(tabs).collect()
        };
        let d = self.clone();
        tokio::spawn(async move {
            let mut at_work = now();
            d.awake.turns(at_work.len());
            loop {
                match events.recv().await {
                    Ok(Message::Event { name, data }) => {
                        let changed = match name.as_str() {
                            m::EV_CHAT_STATE => match serde_json::from_value::<m::ChatStateEvent>(data) {
                                Ok(e) if mid_turn(Agent::Chat(&e.state)) => at_work.insert(e.id),
                                Ok(e) => at_work.remove(&e.id),
                                Err(_) => false,
                            },
                            // A chat's own terminal goes by its chat state.
                            m::EV_TERMINAL_UPDATED | m::EV_TERMINAL_EXITED => match serde_json::from_value::<TerminalInfo>(data) {
                                Ok(t) if t.chat => false,
                                Ok(t) if mid_turn(Agent::Tab(&t)) => at_work.insert(t.id),
                                Ok(t) => at_work.remove(&t.id),
                                Err(_) => false,
                            },
                            m::EV_TERMINAL_REMOVED => {
                                serde_json::from_value::<m::TerminalRef>(data).is_ok_and(|r| at_work.remove(&r.id))
                            }
                            _ => false,
                        };
                        if changed {
                            d.awake.turns(at_work.len());
                        }
                    }
                    Ok(_) => {}
                    Err(tokio::sync::broadcast::error::RecvError::Lagged(_)) => {
                        at_work = now();
                        d.awake.turns(at_work.len());
                    }
                    Err(_) => return,
                }
            }
        });
    }

    /// The designs a turn of an agent changes: a workspace design's agent's
    /// own design, or every session design of a session's agent's session.
    async fn designs_of_turn(&self, of: &TurnOf) -> Vec<DesignAt> {
        match of {
            TurnOf::Design { workspace, slug } => self.design.workspace_design(workspace, slug).into_iter().collect(),
            TurnOf::Session(session) => self.session_designs_at(session).await,
        }
    }

    /// The snapshot a step of a design's agent takes (X65), under the
    /// locks of the design's pages and history, so the edits by hand not
    /// kept yet are read and taken only under them: as it starts, they are
    /// kept on their own, those saved while it did not work, if there are
    /// any; as it ends a turn, everything since is kept, edits saved while
    /// it worked with it.
    async fn agent_snapshot(&self, at: &DesignAt, step: AgentStep) {
        let (pages, history) = (self.lock_of(at, DesignLock::Pages), self.lock_of(at, DesignLock::History));
        let _pages = pages.lock().await;
        let _history = history.lock().await;
        let take = match step {
            AgentStep::EndsTurn => {
                self.take_hand_edits(at);
                Take::AgentTurn
            }
            AgentStep::Starts => match self.take_hand_edits_before_turn(at) {
                Some(edits) => Take::EditsByHand(edits),
                None => return,
            },
        };
        self.snapshot(at, take).await;
    }

    /// Before a message reaches a design's agent that is not in a turn
    /// (X65), a workspace design's agent or a session's agent with session
    /// designs, its designs' edits by hand not kept yet are kept on their
    /// own: the agent can change the pages the moment it has the message,
    /// before the daemon hears that it works. One at work, or asking the
    /// user, is within its turn, its pages maybe half written: the edits go
    /// with that turn.
    async fn keep_before_message(&self, id: moonlet_proto::TerminalId) {
        use moonlet_proto::types::AgentState;
        let Some(info) = self.terminals.get(id).map(|t| t.info()) else { return };
        if matches!(info.agent_state, AgentState::Working | AgentState::Blocked) {
            return;
        }
        let Some(of) = turn_of(&info) else { return };
        for at in self.designs_of_turn(&of).await {
            self.agent_snapshot(&at, AgentStep::Starts).await;
        }
    }

    /// The session designs in a session's worktree (X65), found as the
    /// resolver finds them; none when they cannot be listed.
    async fn session_designs_at(&self, session: &str) -> Vec<DesignAt> {
        let Ok((_, shelves)) = self.design_session(session) else { return Vec::new() };
        let (store, id) = (self.design.clone(), session.to_string());
        blocking(move || store.session_design_ats_on(&id, &shelves)).await.unwrap_or_default()
    }

    /// The chat of a design system's sync agent, while it still is that system's.
    fn agent_of(&self, workspace: &str, slug: &str) -> Option<u32> {
        system_agent(&self.design, &self.terminals.list(), workspace, slug)
    }

    /// Stops a design system's sync agent, when it still is that system's.
    fn stop_sync_agent(&self, workspace: &str, slug: &str) {
        if let Some(id) = self.agent_of(workspace, slug) {
            let _ = self.terminals.kill(id, true);
        }
    }

    /// The sessions other members of the account own, from their records
    /// (X72), each with its owner and whether this host reaches it.
    fn member_sessions(&self) -> Vec<moonlet_proto::types::Session> {
        use moonlet_proto::types::{ProjectIdentity, Session, SessionOwner};
        let link = self.link.info();
        let me = link.worker.id.clone();
        let central = self.link.account_info().account;
        let central_up = matches!(link.state, m::LinkState::Connected { .. });
        let central_here = link.central.is_none();
        let names = self.sessions.member_names();
        let projects = self.sessions.list_projects();
        self.sessions
            .session_records()
            .into_iter()
            .filter_map(|(id, r)| {
                let owner = r.get("owner")?.as_str()?.to_string();
                if owner == me || r.get("archived").and_then(Value::as_bool).unwrap_or(false) {
                    return None;
                }
                let text = |f: &str| r.get(f).and_then(Value::as_str).map(str::to_string);
                let identity: Option<ProjectIdentity> =
                    r.get("project").and_then(|v| serde_json::from_value(v.clone()).ok());
                let project_id = identity
                    .and_then(|i| {
                        projects
                            .iter()
                            .find(|p| moonlet_core::identity::same_project(&p.identity, &i))
                    })
                    .map(|p| p.id.clone())
                    .unwrap_or_default();
                let path = self.session_copies.copy_path(&id).unwrap_or_default();
                Some(Session {
                    id,
                    project_id,
                    name: text("name").unwrap_or_default(),
                    branch: text("branch").unwrap_or_default(),
                    base: String::new(),
                    path,
                    agent: None,
                    archived: false,
                    created_at: r.get("created_at").and_then(Value::as_u64).unwrap_or(0),
                    workspace_id: text("workspace"),
                    model: None,
                    effort: None,
                    mode: None,
                    pr: None,
                    prs: moonlet_core::session::prs_of_record(r.get("prs")),
                    pr_unlinked: moonlet_core::session::unlinked_of_record(r.get("pr_unlinked")),
                    spawned_by: None,
                    teammate: None,
                    channel: None,
                    taken_from: None,
                    task: None,
                    task_unlinked: false,
                    cloud: false,
                    heavy_host: None,
                    terminals: Vec::new(),
                    layout: Value::Null,
                    restore: Vec::new(),
                    archived_at: None,
                    archived_restore: Vec::new(),
                    pinned: r.get("pinned").and_then(Value::as_str).map(str::to_string),
                    pinned_top: r.get("pinned_top").and_then(Value::as_bool).unwrap_or(false),
                    labels: moonlet_core::session::labels_of_record(r.get("labels")),
                    parent: text("parent"),
                auto_archive: None,
                auto_fix: None,
                    owner: Some({
                        // The central host is never linked here as a worker:
                        // this Mac's link to it says.
                        let (reachable, unreachable_since, asleep) = if owner == central {
                            (central_up, if central_up { None } else { link.unreachable_since }, false)
                        } else {
                            // A member that said it is going to sleep is
                            // asleep from then on, though its link may stay
                            // up, silent, for 30 s (X73). On a member, as
                            // the central host said last (X127).
                            let away = if central_here { self.workers.away_of(&owner) } else { self.link.member_away(&owner) };
                            (away.is_none(), away.map(|a| a.since), away.is_some_and(|a| a.asleep))
                        };
                        SessionOwner {
                            name: names.get(&owner).cloned().unwrap_or_else(|| owner.clone()),
                            reachable,
                            unreachable_since,
                            asleep,
                            worker: owner,
                        }
                    }),
                })
            })
            .collect()
    }

    /// Workspaces, projects, sessions, git and files.
    async fn handle_project(self: &Arc<Self>, conn: &Conn, method: &str, p: Value) -> HandlerResult {
        let w = &self.sessions;
        match method {
            m::PROFILE_LIST => ok(self.profile_infos()),
            m::PROFILE_CREATE => {
                let r: m::ProfileCreate = params(p)?;
                let profile = w.create_profile(&r.name, r.path.as_deref()).map_err(internal)?;
                // Without its hooks, agents in the profile report no state
                // (A2), so a profile they cannot go into is not kept.
                let installed = moonlet_cli_path().and_then(|bin| hooks::install(&profile_hooks(&profile.path), &bin, true, false));
                if let Err(e) = installed {
                    let _ = w.delete_profile(&profile.id);
                    return Err(internal(e));
                }
                self.emit_profiles();
                ok(profile)
            }
            m::PROFILE_UPDATE => {
                let r: m::ProfileUpdate = params(p)?;
                let profile = w.update_profile(&r.id, r.name.as_deref()).map_err(internal)?;
                self.emit_profiles();
                ok(profile)
            }
            m::PROFILE_DELETE => {
                let r: m::IdRef = params(p)?;
                w.delete_profile(&r.id).map_err(internal)?;
                self.accounts.lock().unwrap().remove(&Some(r.id));
                self.emit_profiles();
                ok(true)
            }
            m::PROFILE_STATUS => {
                let r: m::ProfileStatus = params(p)?;
                let dir = match &r.id {
                    Some(id) => Some(w.profile(id).map_err(internal)?.path),
                    None => None,
                };
                let account = moonlet_core::profiles::account(self.terminals.base_env(), dir.as_deref()).await.map_err(internal)?;
                if r.after_sign_in && account.logged_in {
                    self.chats.reload_connectors(&moonlet_core::profiles::claude_folder(dir.as_deref(), self.terminals.base_env()));
                }
                self.accounts.lock().unwrap().insert(r.id, account.clone());
                self.emit_profiles();
                ok(account)
            }
            m::CLAUDE_VERSION => {
                let version = moonlet_core::claude_update::installed(self.terminals.base_env()).await;
                let updating = self.claude_updating.load(Ordering::SeqCst);
                ok(moonlet_proto::types::ClaudeVersion { version, updating })
            }
            m::CLAUDE_UPDATE => {
                let Some(_running) = Flag::raise(&self.claude_updating) else {
                    return Err(RpcError::new("busy", "Claude Code is already updating"));
                };
                let run = moonlet_core::claude_update::update(self.terminals.base_env(), |line| {
                    let line = moonlet_proto::types::ClaudeUpdateLine { line: line.into() };
                    self.terminals.emit(Message::event(m::EV_CLAUDE_UPDATE_OUTPUT, line));
                })
                .await;
                let result = match run {
                    Ok((success, output)) => moonlet_proto::types::ClaudeUpdateResult { ok: success, output },
                    Err(e) => moonlet_proto::types::ClaudeUpdateResult { ok: false, output: format!("Error: {e:#}\n") },
                };
                self.terminals.emit(Message::event(m::EV_CLAUDE_UPDATE_DONE, &result));
                ok(result)
            }
            m::TEAM_LIST => ok(w.list_team()),
            m::TEAM_HIRE => ok(w.hire_teammate(params(p)?).map_err(internal)?),
            m::TEAM_UPDATE => {
                let bin = moonlet_cli_path().map_err(internal)?;
                ok(w.update_teammate(params(p)?, &bin).map_err(internal)?)
            }
            m::TEAM_LET_GO => {
                let r: m::TeamId = params(p)?;
                w.let_go_teammate(&r.id).map_err(internal)?;
                ok(serde_json::json!({}))
            }
            m::TEAM_CHAT => {
                let r: m::TeamId = params(p)?;
                let bin = moonlet_cli_path().map_err(internal)?;
                ok(m::TeamChat { chat: w.teammate_chat(&r.id, &bin).map_err(internal)? })
            }
            m::WORKSPACE_LIST => ok(w.list_workspaces()),
            m::WORKSPACE_CREATE => ok(w.create_workspace(params(p)?).map_err(internal)?),
            m::WORKSPACE_UPDATE => ok(w.update_workspace(params(p)?).map_err(internal)?),
            m::WORKSPACE_DELETE => {
                let r: m::IdRef = params(p)?;
                w.delete_workspace(&r.id).map_err(internal)?;
                // Done already: a board file left behind is pruned on the next read.
                if let Err(e) = self.forget_boards(&r.id) {
                    tracing::warn!("cannot remove the boards of workspace {}: {}", r.id, e.message);
                }
                ok(true)
            }
            m::WORKSPACE_MERGE => {
                let r: m::WorkspaceMerge = params(p)?;
                w.merge_workspace(&r.id, &r.into).map_err(internal)?;
                // Done already: a board file left behind is pruned on the next read.
                if let Err(e) = self.forget_boards(&r.id) {
                    tracing::warn!("cannot remove the boards of workspace {}: {}", r.id, e.message);
                }
                ok(true)
            }
            m::SECTION_LIST => ok(w.list_sections()),
            m::SECTION_CREATE => {
                let r: m::SectionCreate = params(p)?;
                ok(w.create_section(&r.workspace_id, &r.name).map_err(internal)?)
            }
            m::SECTION_UPDATE => ok(w.update_section(params(p)?).map_err(internal)?),
            m::SECTION_DELETE => {
                let r: m::IdRef = params(p)?;
                w.delete_section(&r.id).map_err(internal)?;
                ok(true)
            }
            m::SECTION_MOVE => {
                let r: m::SectionMove = params(p)?;
                w.move_section(&r.id, &r.workspace_id).map_err(internal)?;
                ok(true)
            }
            m::SECTION_ADD_PROJECT => {
                let r: m::SectionAddProject = params(p)?;
                let added = match &r.identity {
                    Some(want) => w.section_add_copy(&r.id, &r.path, want).await,
                    None => w.section_add_project(&r.id, &r.path).await,
                };
                ok(added.map_err(internal)?)
            }
            m::SECTION_REMOVE_PROJECT => {
                let r: m::SectionRemoveProject = params(p)?;
                w.section_remove_project(&r.id, &r.project_id)
                    .map_err(internal)?;
                ok(true)
            }
            m::SHELL_HISTORY => {
                let r: m::ShellHistory = params(p)?;
                let entries = tokio::task::spawn_blocking(move || {
                    moonlet_core::history::read(r.shell.as_deref())
                })
                .await
                .map_err(internal)?;
                ok(entries)
            }
            m::SHELL_COMMANDS => {
                let r: m::ShellCommands = params(p)?;
                // The terminal's own PATH when its shell reported one, which
                // includes what rc files added; else the login shell's.
                let path = r
                    .terminal
                    .and_then(|id| self.terminals.shell_path(id))
                    .or_else(|| self.terminals.base_env().get("PATH").cloned())
                    .unwrap_or_default();
                let shell = r.shell.unwrap_or_else(|| {
                    let login = moonlet_core::pty::user_shell();
                    login.rsplit('/').next().unwrap_or("zsh").to_string()
                });
                let names = tokio::task::spawn_blocking(move || moonlet_core::commands::list(&path, &shell))
                    .await
                    .map_err(internal)?;
                ok(names)
            }
            m::GH_WHOAMI => ok(git::gh_whoami().await.map_err(internal)?),
            m::GH_TASK_UPDATE => {
                let r: m::GhTaskUpdate = params(p)?;
                git::gh_task_update(&path(&r.path), r.number, r.assign_me, r.close, r.reopen).await.map_err(internal)?;
                ok(true)
            }
            m::GH_ISSUE_COMMENTS => {
                let r: m::GhIssueComments = params(p)?;
                ok(moonlet_core::gh_issues::gh_issue_comments(&path(&r.path), r.number).await.map_err(internal)?)
            }
            m::GH_ISSUE_COMMENT => {
                let r: m::GhIssueComment = params(p)?;
                moonlet_core::gh_issues::gh_issue_comment(&path(&r.path), r.number, &r.body).await.map_err(internal)?;
                ok(true)
            }
            m::GH_TASK => {
                let r: m::GhTaskGet = params(p)?;
                ok(git::gh_task(&path(&r.path), &r.repo, r.number).await.map_err(internal)?)
            }
            m::GH_SEARCH => {
                let r: m::GhSearch = params(p)?;
                ok(git::gh_search(&path(&r.path), &r.repo, &r.query, r.limit).await.map_err(internal)?)
            }
            m::GH_TASKS => {
                let r: m::GhTasks = params(p)?;
                ok(git::gh_tasks(&path(&r.path), r.mine).await.map_err(internal)?)
            }
            m::GH_PROJECTS => {
                let r: m::GhProjects = params(p)?;
                ok(moonlet_core::gh_projects::gh_projects(&r.owners)
                    .await
                    .map_err(internal)?)
            }
            m::GH_CREATE_OPTIONS => {
                let r: m::GhCreateOptions = params(p)?;
                ok(moonlet_core::gh_issues::gh_create_options(&r.repo)
                    .await
                    .map_err(internal)?)
            }
            m::GH_ISSUE_CREATE => {
                let r: m::GhIssueCreate = params(p)?;
                ok(moonlet_core::gh_issues::gh_issue_create(
                    &r.repo,
                    &r.title,
                    &r.body,
                    &r.assignee,
                    &r.labels,
                )
                .await
                .map_err(internal)?)
            }
            m::GH_PROJECT_ADD => {
                let r: m::GhProjectAdd = params(p)?;
                ok(moonlet_core::gh_projects::gh_project_add(&r.project, &r.content)
                    .await
                    .map_err(internal)?)
            }
            m::GH_PROJECT_MOVE => {
                let r: m::GhProjectMove = params(p)?;
                moonlet_core::gh_projects::gh_project_move(
                    &r.project,
                    &r.item,
                    &r.field,
                    r.option.as_deref(),
                )
                .await
                .map_err(internal)?;
                ok(true)
            }
            m::GH_SCOPES => ok(moonlet_core::gh_projects::gh_scopes()
                .await
                .map_err(internal)?),
            m::GH_PROJECT_ITEMS => {
                let r: m::GhProjectItems = params(p)?;
                ok(
                    moonlet_core::gh_projects::gh_project_items(&r.owner, r.number, r.mine)
                        .await
                        .map_err(internal)?,
                )
            }
            m::GH_PR_CONTEXT => {
                let r: m::GhPrContext = params(p)?;
                ok(git::gh_pr_context(&path(&r.path), r.number).await.map_err(internal)?)
            }
            m::GH_ISSUES | m::GH_PRS => {
                let r: m::GitPath = params(p)?;
                let kind = if method == m::GH_PRS { "pr" } else { "issue" };
                ok(git::gh_list(&path(&r.path), kind).await.map_err(internal)?)
            }
            m::PROJECT_ADD => {
                let r: m::ProjectAdd = params(p)?;
                ok(w.add_project(&r.path).await.map_err(internal)?)
            }
            m::PROJECT_LIST => {
                // A teammate's chat sees the projects it may work in (X127).
                // Callers from before teammates send no params; a terminal
                // that cannot be read is refused, not taken as no teammate.
                let r: m::ProjectList = if p.is_null() { m::ProjectList::default() } else { params(p)? };
                ok(w.projects_for(self.calling_terminal(conn).await?.or(r.terminal)))
            }
            m::PROJECT_IDENTITY => {
                let r: m::GitPath = params(p)?;
                ok(moonlet_core::identity::identity(&path(&r.path)).await)
            }
            m::PROJECT_REMOVE => {
                let r: m::IdRef = params(p)?;
                w.remove_project(&r.id).map_err(internal)?;
                // Its sessions are gone: so are their designs' watches.
                self.prune_session_watches();
                self.adopt_session_designs().await;
                ok(true)
            }
            m::PROJECT_CONFIG => {
                let r: m::IdRef = params(p)?;
                ok(w.project_config(&r.id).map_err(internal)?)
            }
            m::PROJECT_CONFIG_FILE => {
                let r: m::IdRef = params(p)?;
                ok(w.project_config_file(&r.id).await.map_err(internal)?)
            }
            m::PROJECT_SET_CONFIG => {
                let r: m::ProjectSetConfig = params(p)?;
                ok(w.set_project_config(&r.id, &r.version, &r.config).await.map_err(internal)?)
            }
            m::PROJECT_COPIED_FILES_GET => {
                let r: m::IdRef = params(p)?;
                let identity = w.project(&r.id).map_err(|e| RpcError::new("invalid_params", e.to_string()))?.identity;
                let (patterns, cloud, default) = w.copied_files(&identity);
                ok(m::CopiedFiles { patterns, cloud, default })
            }
            m::PROJECT_COPIED_FILES_SET => {
                // The list carries files to every member: only this Mac's
                // app widens it, never an agent (X74).
                app_only(conn, "copied files")?;
                let r: m::CopiedFilesSet = params(p)?;
                for pattern in &r.patterns {
                    moonlet_core::copied_files::check_pattern(pattern).map_err(|e| RpcError::new("invalid_params", e.to_string()))?;
                }
                let identity = w.project(&r.id).map_err(|e| RpcError::new("invalid_params", e.to_string()))?.identity;
                w.set_copied_files(&identity, &r.patterns, r.cloud).map_err(|e| RpcError::new("invalid_params", e.to_string()))?;
                ok(true)
            }
            m::PROJECT_WORKTREE_REMOVE => {
                let r: m::ProjectWorktree = params(p)?;
                w.remove_worktree(&r.id, &r.path).await.map_err(internal)?;
                ok(true)
            }
            m::PROJECT_WORKTREES => {
                let r: m::IdRef = params(p)?;
                // This Mac's copies of remote sessions are moonlet's own (X60).
                let real = |p: &std::path::Path| std::fs::canonicalize(p).ok();
                let copies: Vec<_> = self.sync.copy_paths().iter().filter_map(|p| real(p)).collect();
                let mut list = w.project_worktrees(&r.id).await.map_err(internal)?;
                list.retain(|t| real(std::path::Path::new(&t.path)).is_none_or(|p| !copies.contains(&p)));
                ok(list)
            }
            m::SESSION_CREATE => {
                let mut req: m::SessionCreate = params(p)?;
                // Who asks is the process's own chat or terminal, whatever
                // the request names (X127).
                if let Some(own) = self.calling_terminal(conn).await? {
                    req.spawned_by = Some(own);
                }
                let Some(pick) = req.design.clone() else {
                    // At a teammate's limit the request waits in its queue (X138).
                    return ok(w.create_session(req).await.map_err(|e| match e.downcast_ref::<moonlet_core::team::Queued>() {
                        Some(q) => RpcError::new("queued", q.to_string()),
                        None => internal(e),
                    })?);
                };
                // Build it (X65): the workspace design, its pages and the
                // session's workspace checked before any worktree is made…
                let from = self.locate(&m::DesignRef::Workspace { workspace: pick.workspace.clone(), slug: pick.slug.clone() }).await?;
                // A shared design (X95) is built in the workspace the user is
                // in, which the request names.
                let workspace = match (req.workspace_id.clone(), pick.workspace == LIBRARY) {
                    (None, true) => return Err(RpcError::new("invalid_params", "a session building a shared design names its workspace")),
                    (None, false) => pick.workspace.clone(),
                    (Some(ws), true) => ws,
                    (Some(ws), false) if ws == pick.workspace => ws,
                    (Some(_), false) => return Err(RpcError::new("invalid_params", "a session builds a design of its own workspace")),
                };
                if !self.workspace_projects(&workspace).iter().any(|p| p.id == req.project_id) {
                    return Err(RpcError::new("invalid_params", "the project is not in the design's workspace"));
                }
                req.workspace_id = Some(workspace);
                let (store, checked, pages) = (self.design.clone(), from.clone(), pick.pages.clone());
                blocking(move || store.has_pages(&checked, &pages)).await?;
                // …then copied into the worktree before its agent starts…
                let (store, copied) = (self.design.clone(), from.clone());
                // Into the session's own folder when its project keeps its
                // session designs in moonlet (X101), made before its agent
                // starts, which is given it.
                let in_moonlet = self
                    .sessions
                    .list_projects()
                    .into_iter()
                    .find(|p| p.id == req.project_id)
                    .is_some_and(|p| moonlet_core::design::session::keeps_in_moonlet(&moonlet_core::session::read_config(Path::new(&p.path))));
                let prepare = move |s: moonlet_proto::types::Session| async move {
                    let folder = moonlet_core::design::session::design_folder(&moonlet_core::session::read_config(Path::new(&s.path)))?;
                    blocking(move || {
                        if in_moonlet {
                            store.make_session_dir(&s.id, s.workspace_id.as_deref().unwrap_or_default())?;
                        }
                        let shelf = store.new_design_shelf(&s.id, Path::new(&s.path), &folder, in_moonlet)?;
                        store.copy_to_session(&copied, &pick.pages, &s.id, &shelf.root, &shelf.folder, now_ms())
                    })
                    .await?;
                    Ok(())
                };
                // …and recorded as built there once the session is saved,
                // before its terminals start: the design never names a session
                // that was not made, and names one whose agent then failed to
                // start. The session is made either way: what cannot be
                // recorded is logged.
                let store = self.design.clone();
                let saved = move |s: moonlet_proto::types::Session| async move {
                    if let Err(e) = blocking(move || store.record_build(&from, &s.id)).await {
                        tracing::warn!("cannot record a session in the design it builds: {}", e.message);
                    }
                };
                let made = w.create_session_prepared(req, prepare, saved).await;
                // The copy's own refusal as it said it; anything else failed.
                let made = made.map_err(|e| e.downcast::<RpcError>().unwrap_or_else(store_error))?;
                // Its design folder is there now: watch it.
                let _ = self.design_session(&made.id);
                ok(made)
            }
            m::SESSION_READY => ok(self.session_copies.readiness()),
            m::SESSION_COPY => {
                let r: m::SessionCopyReq = params(p)?;
                ok(self.session_copies.copy_info(&r.session)?)
            }
            m::SESSION_LIST => {
                let r: m::SessionList = serde_json::from_value(p).unwrap_or_default();
                // Without those another member runs now (X73): they are
                // listed from where they run.
                let mut list = w.listed_sessions();
                // Each kept with Move to… says where (X73).
                let records = self.sessions.session_records();
                for s in &mut list {
                    s.pinned = records.get(&s.id).and_then(|r| r.get("pinned")).and_then(Value::as_str).map(str::to_string);
                }
                if r.copies {
                    // By id alone: a session keeps its id on every member
                    // of the account (X72), so this is the same session.
                    let own: std::collections::HashSet<String> = list.iter().map(|s| s.id.clone()).collect();
                    list.extend(self.member_sessions().into_iter().filter(|s| !own.contains(&s.id)));
                }
                // A teammate's processes see its projects' sessions (X127).
                if let Some(t) = self.teammate_caller(conn).await? {
                    list.retain(|s| self.sessions.teammate_reaches_session(&t, s).is_ok());
                }
                ok(list)
            }
            m::SESSION_ARCHIVE => {
                let mut r: m::SessionArchive = params(p)?;
                if unproven_local(conn) {
                    r = self.agent_archive(conn, r.id).await?;
                }
                if r.delete_remote {
                    r.merged_head = self.sessions.merged_head(&r.id).or(r.merged_head);
                }
                ok(self.archive_session(r).await.map_err(internal)?)
            }
            m::SESSION_UNARCHIVE => {
                let r: m::IdRef = params(p)?;
                if unproven_local(conn) {
                    self.agent_may_unarchive(&r.id)?;
                }
                ok(w.unarchive(&r.id).await.map_err(internal)?)
            }
            m::SESSION_HISTORY => {
                let r: m::IdRef = params(p)?;
                ok(m::SessionHistory { chats: w.history(&r.id).map_err(internal)? }.within(m::CHAT_STATE_BYTES))
            }
            m::SESSION_UPDATE => ok(w.update(params(p)?).map_err(internal)?),
            m::SESSION_LINK_PR => {
                let r: m::LinkPr = params(p)?;
                ok(w.link_pr_by_hand(&r.id, &r.pr).await.map_err(internal)?)
            }
            m::SESSION_UNLINK_PR => {
                let r: m::UnlinkPr = params(p)?;
                w.unlink_pr(&r.id, r.number).map_err(internal)?;
                ok(true)
            }
            m::SESSION_PR_CREATED => {
                let r: m::PrCreated = params(p)?;
                // An agent's hook links PRs to its own session only: the
                // terminal its process was started from, when the daemon
                // can find it, else the one it names (as `team.roster`).
                let terminal = self.terminal_it_runs_in(conn).await.or(r.terminal);
                self.own_session_or_app(conn, terminal, &r.session, "an agent's PRs are linked to its own session only", "linking a created PR")?;
                let made = moonlet_core::pr_links::created_prs(&r.command, &r.stdout, &r.stderr);
                // The hook never waits for GitHub: the PRs are checked and
                // linked in the background.
                if !made.is_empty()
                    && let Ok(s) = w.session(&r.session)
                    && !s.archived
                {
                    let w = w.clone();
                    tokio::spawn(async move { w.link_created_prs(&s, &made).await });
                }
                ok(true)
            }
            m::SESSION_FORK => {
                let r: m::SessionFork = params(p)?;
                ok(w.fork_session(&r.id).await.map_err(internal)?)
            }
            m::SESSION_PROCESSES => {
                processes_manager(conn)?;
                let r: m::IdRef = params(p)?;
                let sessions = self.sessions.clone();
                // The whole process table is read: off the runtime's threads.
                ok(tokio::task::spawn_blocking(move || sessions.processes(&r.id)).await.map_err(internal)?.map_err(internal)?)
            }
            m::SESSION_KILL_PROCESSES => {
                processes_manager(conn)?;
                let r: m::SessionKillProcesses = params(p)?;
                ok(self.sessions.kill_processes(&r.id, r.pids).await.map_err(internal)?)
            }
            m::SESSION_RUN => {
                let r: m::SessionRun = params(p)?;
                ok(w.run_script(&r.id, &r.script, r.cols, r.rows)
                    .await
                    .map_err(internal)?)
            }
            m::GIT_STATUS => {
                let r: m::GitPath = params(p)?;
                ok(git::status(&path(&r.path), r.base.as_deref())
                    .await
                    .map_err(internal)?)
            }
            m::GIT_FILE_VERSIONS => {
                let r: m::GitFile = params(p)?;
                ok(
                    git::file_versions(&path(&r.path), &r.file, r.base.as_deref(), r.staged)
                        .await
                        .map_err(internal)?,
                )
            }
            m::GIT_DIFF => {
                let r: m::GitFile = params(p)?;
                ok(
                    git::diff(&path(&r.path), &r.file, r.base.as_deref(), r.staged)
                        .await
                        .map_err(internal)?,
                )
            }
            m::GIT_STAGE | m::GIT_UNSTAGE | m::GIT_REVERT => {
                let r: m::GitFiles = params(p)?;
                let root = path(&r.path);
                match method {
                    m::GIT_STAGE => git::stage(&root, &r.files).await,
                    m::GIT_UNSTAGE => git::unstage(&root, &r.files).await,
                    _ => git::revert(&root, &r.files).await,
                }
                .map_err(internal)?;
                ok(true)
            }
            m::GIT_APPLY_PATCH => {
                let r: m::GitApplyPatch = params(p)?;
                git::apply_patch(&path(&r.path), &r.patch, r.cached, r.reverse)
                    .await
                    .map_err(internal)?;
                ok(true)
            }
            m::GIT_COMMIT => {
                let r: m::GitCommit = params(p)?;
                ok(git::commit(&path(&r.path), &r.message, r.all)
                    .await
                    .map_err(internal)?)
            }
            m::GIT_LOG => {
                let r: m::GitPath = params(p)?;
                ok(git::log(&path(&r.path), r.base.as_deref())
                    .await
                    .map_err(internal)?)
            }
            m::GIT_BRANCHES => {
                let r: m::GitPath = params(p)?;
                ok(git::branches(&path(&r.path)).await.map_err(internal)?)
            }
            m::GIT_BASE_STATUS => {
                let r: m::GitBase = params(p)?;
                ok(git::base_status(&path(&r.path), &r.branch, r.fetch)
                    .await
                    .map_err(internal)?)
            }
            m::GIT_UNPUSHED => {
                let r: m::GitUnpushed = params(p)?;
                ok(git::unpushed(&path(&r.path), r.branch.as_deref(), r.merged_head.as_deref())
                    .await
                    .map_err(internal)?)
            }
            m::GIT_PUSH => {
                let r: m::GitUnpushed = params(p)?;
                git::push(&path(&r.path), r.branch.as_deref(), r.merged_head.as_deref()).await.map_err(internal)?;
                ok(true)
            }
            m::TASKS_APP => ok(m::TasksApp { open: !self.apps.lock().unwrap().is_empty() }),
            m::TASKS_SNAPSHOT => {
                let r: m::TasksSnapshotQuery = params(p)?;
                self.prune_boards();
                ok(self.task_snapshots.get(r.workspace.as_deref()))
            }
            m::TASKS_SET_SNAPSHOT if !self.is_app(conn) => Err(RpcError::new("forbidden", "only the moonlet app shares boards")),
            m::TASKS_ANSWER if !self.is_app(conn) => Err(RpcError::new("forbidden", "only the moonlet app answers task requests")),
            // The app acts as the user on the tracker: only for a paired phone,
            // never a local client, whatever name it gives (X76).
            m::TASKS_REQUEST if !conn.phone.as_deref().is_some_and(|d| self.is_phone(d)) => {
                Err(RpcError::new("forbidden", "only a paired phone asks the app to change tasks"))
            }
            m::TASKS_SET_SNAPSHOT => {
                let r: m::TasksSetSnapshot = params(p)?;
                if !self.sessions.list_workspaces().iter().any(|ws| ws.id == r.workspace) {
                    return Err(RpcError::new("not_found", format!("no workspace {}", r.workspace)));
                }
                let snapshot = r.snapshot.clone();
                let workspace = r.workspace.clone();
                let store = self.task_snapshots.clone();
                let before = self.task_snapshots.get(Some(&r.workspace)).into_iter().next().map(|s| s.snapshot);
                // Up to 4 MB written and synced: off the async workers.
                tokio::task::spawn_blocking(move || store.set(&workspace, snapshot))
                    .await
                    .map_err(internal)?
                    .map_err(internal)?;
                // Deleted while it was written: its boards go after all.
                if !self.sessions.list_workspaces().iter().any(|ws| ws.id == r.workspace) {
                    self.forget_boards(&r.workspace)?;
                    return Err(RpcError::new("not_found", format!("no workspace {}", r.workspace)));
                }
                self.terminals.emit(Message::event(m::EV_TASKS_CHANGED, &r));
                // The routines that wait for a task landing in a column (X132).
                if let Some(before) = before {
                    let now = now_ms();
                    w.run_task_routines(&r.workspace, &before, &r.snapshot, now, moonlet_core::team::local_offset_s(now));
                }
                ok(true)
            }
            m::TEAM_TASKS => {
                let r: m::TeamTerminal = params(p)?;
                let workspace = w.board_workspace(self.calling_terminal(conn).await?.unwrap_or(r.terminal)).map_err(internal)?;
                self.prune_boards();
                ok(self.task_snapshots.get(Some(&workspace)))
            }
            // The app acts as the user on the tracker for a teammate whose
            // Board changes the user turned on (X127).
            m::TEAM_TASK_REQUEST => {
                let r: m::TeamTaskRequest = params(p)?;
                let kind = r.action.get("kind").and_then(|k| k.as_str()).unwrap_or_default().to_string();
                let token = self.chat_agents_token(conn, r.terminal, &r.token).await;
                let (workspace, teammate, leave) = w.teammate_task_workspace(r.terminal, token, &kind).map_err(|e| RpcError::new("forbidden", e.to_string()))?;
                // Only what its kind needs goes on: the user allows what is
                // shown, and the app gets no field beside it.
                let action = moonlet_core::routines::board_action(&r.action).map_err(|e| RpcError::new("forbidden", e.to_string()))?;
                // Before the waits below: its chat may end meanwhile.
                let from = w.task_channel(r.terminal);
                // Until the user allows the teammate's Board changes, each
                // change waits for the user's answer (X132).
                if leave == moonlet_core::team::TaskLeave::AskFirst {
                    let shared = self.task_snapshots.get(Some(&workspace)).into_iter().next().map(|s| s.snapshot);
                    let board = action["board"].as_str().and_then(|id| moonlet_core::routines::board_name(shared.as_ref()?, id).map(str::to_string));
                    let (ask, answer) = w.board_asks().ask(&teammate.id, &action, board.as_deref(), now_ms());
                    w.note_team(&teammate.id, &format!("asked you: {}", ask.title));
                    w.emit_team();
                    let allowed = tokio::time::timeout(board_ask_wait(), answer).await;
                    if allowed.is_err() {
                        w.board_asks().forget(&ask.id);
                        w.emit_team();
                    }
                    match allowed {
                        Ok(Ok(true)) => {}
                        Ok(_) => return Err(RpcError::new("forbidden", "the user denied it")),
                        Err(_) => return Err(RpcError::new("forbidden", "the user did not answer; ask again later or go on with other work")),
                    }
                }
                let title = action["issue"]["title"].as_str().unwrap_or_default().to_string();
                let result = self.ask_app_for_task(workspace, action).await?;
                // What it waits for is the channel's to know, not the tracker's (X145).
                if let (Some(task), "create") = (result["task"].as_str(), kind.as_str()) {
                    let after: Vec<String> = r.action["after"].as_array().into_iter().flatten().filter_map(|a| Some(a.as_str()?.to_string())).collect();
                    if let Err(e) = w.channel_task_made(from, task, &title, &after) {
                        tracing::warn!("{task} did not join its channel: {e:#}");
                    }
                }
                Ok(result)
            }
            m::TEAM_MEMORY => {
                let r: m::TeamId = params(p)?;
                ok({ let w = self.sessions.clone(); blocking(move || w.team_memory(&r.id)).await? })
            }
            m::TEAM_MEMORY_READ => {
                let r: m::TeamMemoryPath = params(p)?;
                let w = self.sessions.clone();
                let text = blocking(move || w.team_memory_read(&r.id, &r.path)).await?;
                ok(serde_json::json!({ "text": text }))
            }
            m::TEAM_MEMORY_WRITE => {
                let r: m::TeamMemoryWrite = params(p)?;
                ok({ let w = self.sessions.clone(); blocking(move || w.team_memory_write(&r.id, &r.path, &r.text, r.base.as_deref())).await? })
            }
            m::TEAM_MEMORY_RESTORE => {
                let r: m::TeamMemoryNight = params(p)?;
                ok({ let w = self.sessions.clone(); blocking(move || w.team_memory_restore(&r.id, &r.day)).await? })
            }
            m::TEAM_MEMORY_SEARCH => {
                let r: m::TeamMemorySearch = params(p)?;
                ok({ let w = self.sessions.clone(); blocking(move || w.team_memory_search(&r.id, &r.query)).await? })
            }
            m::TEAM_WIKI => {
                let r: m::TeamWiki = params(p)?;
                let ws = r.workspace.clone();
                let mut list = { let w = self.sessions.clone(); blocking(move || w.team_wiki(&r.workspace)).await? };
                self.wiki_marks(&ws, &mut list).await;
                ok(list)
            }
            m::TEAM_WIKI_READ => {
                let r: m::TeamWikiPage = params(p)?;
                if !r.path.starts_with("conflicts/") {
                    return ok({ let w = self.sessions.clone(); blocking(move || w.team_wiki_read(&r.workspace, &r.path)).await? });
                }
                let (shared, projects) = self.sessions.wiki_shared(&r.workspace).map_err(store_error)?;
                let listed = self.listed_copies(&r.workspace, &projects);
                ok(blocking(move || moonlet_core::team_memory::wiki_read_copy(&shared, &r.path, &listed)).await?)
            }
            m::TEAM_WIKI_REMOVE_COPY => {
                self.app_or_paired_mac(conn, "a copy a purge left")?;
                let r: m::TeamWikiPage = params(p)?;
                self.remove_wiki_copy(&r.workspace, r.path).await?;
                // What is listed is read again at once.
                self.wiki_kick.notify_one();
                ok(true)
            }
            m::TEAM_WIKI_SEARCH => {
                let r: m::TeamWikiSearch = params(p)?;
                ok({ let w = self.sessions.clone(); blocking(move || w.team_wiki_search(&r.workspace, &r.query)).await? })
            }
            m::TEAM_SHOW | m::TEAM_ROUTINES | m::TEAM_SET | m::TEAM_HIRE_ASK => {
                // Only the caller's own processes say who it is: a terminal
                // a request names is the caller's word (X127).
                let Some(terminal) = self.calling_terminal(conn).await? else {
                    return Err(RpcError::new("forbidden", "run it from a session's agent or a teammate's chat"));
                };
                if method == m::TEAM_SHOW {
                    let r: m::TeamShow = params(p)?;
                    let token = self.chat_agents_token(conn, terminal, &r.token).await;
                    return ok(w.team_show(terminal, token, &r.teammate).map_err(|e| RpcError::new("forbidden", format!("{e:#}")))?);
                }
                if method == m::TEAM_ROUTINES {
                    let r: m::TeamRoutines = params(p)?;
                    let token = self.chat_agents_token(conn, terminal, &r.token).await;
                    return ok(w.team_routines(terminal, token, r.teammate.as_deref()).map_err(|e| RpcError::new("forbidden", format!("{e:#}")))?);
                }
                if method == m::TEAM_HIRE_ASK {
                    let mut r: m::TeamHireAsk = params(p)?;
                    r.token = self.chat_agents_token(conn, terminal, &r.token).await.to_string();
                    return ok(w.team_hire_ask(terminal, r).map_err(|e| RpcError::new("forbidden", format!("{e:#}")))?);
                }
                let mut r: m::TeamSet = params(p)?;
                r.token = self.chat_agents_token(conn, terminal, &r.token).await.to_string();
                let bin = moonlet_cli_path().map_err(internal)?;
                ok(w.team_set(terminal, r, &bin).map_err(|e| RpcError::new("forbidden", format!("{e:#}")))?)
            }
            m::TEAM_SETTINGS_ASKS => ok(w.settings_asks()),
            m::TEAM_SETTINGS_ANSWER => {
                let r: m::TeamSettingsAnswer = params(p)?;
                let bin = moonlet_cli_path().map_err(internal)?;
                ok(w.answer_settings_ask(&r.id, r.allow, &bin).map_err(|e| RpcError::new("failed", format!("{e:#}")))?)
            }
            m::TEAM_BOARD_ASKS => ok(w.board_asks().list()),
            m::TEAM_BOARD_ANSWER => {
                let r: m::TeamBoardAnswer = params(p)?;
                let bin = moonlet_cli_path().map_err(internal)?;
                w.answer_board_ask(&r.id, r.allow, r.always, &bin).map_err(|e| RpcError::new("failed", e.to_string()))?;
                ok(true)
            }
            m::TEAM_ROSTER => {
                let r: m::TeamTerminal = params(p)?;
                ok(match self.calling_terminal(conn).await? {
                    Some(t) => w.team_roster(t),
                    // The caller's word: a teammate's chat only, never a session (X148).
                    None => w.team_roster_of_chat(r.terminal),
                }
                .map_err(internal)?)
            }
            m::TEAM_ASK => {
                let r: m::TeamAskRequest = params(p)?;
                let token = self.chat_agents_token(conn, r.terminal, &r.token).await;
                let bin = moonlet_cli_path().map_err(internal)?;
                ok(w.team_ask(r.terminal, token, &r.to, &r.text, &bin).map_err(|e| RpcError::new("forbidden", e.to_string()))?)
            }
            m::TEAM_ANSWER => {
                let r: m::TeamAnswer = params(p)?;
                let token = self.chat_agents_token(conn, r.terminal, &r.token).await;
                let bin = moonlet_cli_path().map_err(internal)?;
                ok(w.team_answer(r.terminal, token, &r.id, &r.text, &bin).map_err(|e| RpcError::new("forbidden", e.to_string()))?)
            }
            m::TEAM_PERMISSION => {
                let r: m::TeamPermission = params(p)?;
                let token = self.chat_agents_token(conn, r.terminal, &r.token).await;
                w.team_permission(r.terminal, token, r.id, r.allow, r.message.as_deref()).map_err(|e| RpcError::new("forbidden", e.to_string()))?;
                ok(serde_json::json!({}))
            }
            m::TEAM_ASKS => ok(w.team_asks()),
            m::CHANNEL_LIST => {
                let r: m::ChannelList = params(p)?;
                ok(w.channel_list(r.workspace.as_deref()))
            }
            m::CHANNEL_CREATE => {
                let r: m::ChannelCreate = params(p)?;
                ok(w.channel_create(r).map_err(internal)?)
            }
            m::CHANNEL_READ => {
                let r: m::ChannelRead = params(p)?;
                ok(w.channel_read(r).map_err(internal)?)
            }
            m::CHANNEL_POST => {
                let r: m::ChannelSend = params(p)?;
                let bin = moonlet_cli_path().map_err(internal)?;
                ok(w.channel_send(r, &bin).map_err(internal)?)
            }
            m::CHANNEL_HISTORY => {
                let r: m::ChannelHistory = params(p)?;
                ok(m::SessionHistory { chats: w.channel_history(&r).map_err(internal)? }.within(m::CHAT_STATE_BYTES))
            }
            m::CHANNEL_ANSWER => {
                let r: m::ChannelAnswer = params(p)?;
                let bin = moonlet_cli_path().map_err(internal)?;
                ok(w.channel_answer(r, &bin).map_err(internal)?)
            }
            m::CHANNEL_DECIDE => {
                let r: m::ChannelDecide = params(p)?;
                let bin = moonlet_cli_path().map_err(internal)?;
                ok(w.channel_decide(r, &bin).map_err(internal)?)
            }
            m::CHANNEL_TEAMMATE_POST => {
                let r: m::ChannelTeammatePost = params(p)?;
                let token = self.chat_agents_token(conn, r.terminal, &r.token).await;
                let bin = moonlet_cli_path().map_err(internal)?;
                ok(w.channel_teammate_post(r.terminal, token, r.clone(), &bin).map_err(|e| RpcError::new("forbidden", e.to_string()))?)
            }
            m::CHANNEL_TEAMMATE_ANSWER => {
                let r: m::ChannelTeammateAnswer = params(p)?;
                let token = self.chat_agents_token(conn, r.terminal, &r.token).await;
                let bin = moonlet_cli_path().map_err(internal)?;
                ok(w.channel_teammate_answer(r.terminal, token, r.clone(), &bin).map_err(|e| RpcError::new("forbidden", e.to_string()))?)
            }
            m::CHANNEL_TEAMMATE_READ => {
                let r: m::ChannelTeammateRead = params(p)?;
                let token = self.chat_agents_token(conn, r.terminal, &r.token).await;
                ok(w.channel_teammate_read(r.terminal, token, r.clone()).map_err(|e| RpcError::new("forbidden", e.to_string()))?)
            }
            m::CHANNEL_TEAMMATE_CREATE => {
                let r: m::ChannelTeammateCreate = params(p)?;
                let token = self.chat_agents_token(conn, r.terminal, &r.token).await;
                ok(w.channel_teammate_create(r.terminal, token, r.clone()).map_err(|e| RpcError::new("forbidden", e.to_string()))?)
            }
            m::CHANNEL_TEAMMATE_UPLOAD_BEGIN => {
                let r: m::ChannelTeammateUpload = params(p)?;
                let token = self.chat_agents_token(conn, r.terminal, &r.token).await;
                ok(w.channel_teammate_upload_begin(r.terminal, token, r.clone()).map_err(|e| RpcError::new("forbidden", e.to_string()))?)
            }
            m::CHANNEL_TEAMMATE_UPLOAD_PART => {
                let r: m::ChannelTeammateUploadPart = params(p)?;
                let token = self.chat_agents_token(conn, r.terminal, &r.token).await;
                ok(serde_json::json!({ "received": w.channel_teammate_upload_part(r.terminal, token, r.clone()).map_err(|e| RpcError::new("forbidden", e.to_string()))? }))
            }
            m::CHANNEL_TEAMMATE_UPLOAD_FINISH => {
                let r: m::ChannelTeammateUploadId = params(p)?;
                let token = self.chat_agents_token(conn, r.terminal, &r.token).await;
                ok(w.channel_teammate_upload_finish(r.terminal, token, r.clone()).map_err(|e| RpcError::new("forbidden", e.to_string()))?)
            }
            m::CHANNEL_STOP => {
                let r: m::IdRef = params(p)?;
                ok(w.channel_stop(&r.id).map_err(internal)?)
            }
            m::CHANNEL_RESUME => {
                let r: m::IdRef = params(p)?;
                ok(w.channel_resume(&r.id).map_err(internal)?)
            }
            m::CHANNEL_DIGEST => {
                let r: m::ChannelDigestRequest = params(p)?;
                ok(w.channel_digest(&r.workspace).map_err(internal)?)
            }
            m::CHANNEL_SUMMARY => {
                let r: m::ChannelSummary = params(p)?;
                let c = w.channel(&r.id).map_err(internal)?;
                let boards = self.task_snapshots.get(Some(&c.workspace)).into_iter().next().map(|s| s.snapshot);
                ok(w.channel_summary(&r.id, r.rewrite_with.as_deref(), boards.as_ref()).await.map_err(internal)?)
            }
            m::CHANNEL_CLOSE => {
                let r: m::ChannelClose = params(p)?;
                ok(w.channel_close(r).map_err(internal)?)
            }
            m::CHANNEL_REOPEN => {
                let r: m::IdRef = params(p)?;
                ok(w.channel_reopen(&r.id).map_err(internal)?)
            }
            m::CHANNEL_UPDATE => {
                let r: m::ChannelUpdate = params(p)?;
                ok(w.channel_update(r).map_err(internal)?)
            }
            m::CHANNEL_PINNED => {
                let r: m::IdRef = params(p)?;
                let c = w.channel(&r.id).map_err(internal)?;
                let boards = self.task_snapshots.get(Some(&c.workspace)).into_iter().next().map(|s| s.snapshot);
                ok(w.channel_pinned(&r.id, &|name| moonlet_core::tasks::on_board(boards.as_ref()?, name)).map_err(internal)?)
            }
            m::CHANNEL_UPLOAD_BEGIN => {
                let r: m::ChannelUploadBegin = params(p)?;
                ok(w.channel_upload_begin(r).map_err(internal)?)
            }
            m::CHANNEL_UPLOAD_PART => {
                let r: m::ChannelUploadPart = params(p)?;
                ok(serde_json::json!({ "received": w.channel_upload_part(r).map_err(internal)? }))
            }
            m::CHANNEL_UPLOAD_FINISH => {
                let r: m::ChannelUploadId = params(p)?;
                ok(w.channel_upload_finish(&r.upload).map_err(internal)?)
            }
            m::CHANNEL_ATTACHMENT => {
                let r: m::ChannelAttachment = params(p)?;
                ok(w.channel_attachment(r).map_err(internal)?)
            }
            m::CHANNEL_MARK_READ => {
                let r: m::ChannelMarkRead = params(p)?;
                w.channel_mark_read(r).map_err(internal)?;
                ok(serde_json::json!({}))
            }
            m::TEAM_ACTIVITY => ok(w.team_activity()),
            m::TEAM_QUEUE_CANCEL => {
                let r: m::IdRef = params(p)?;
                w.cancel_queued(&r.id).map_err(internal)?;
                ok(serde_json::json!({}))
            }
            m::TEAM_TAKE_OVER => {
                let r: m::IdRef = params(p)?;
                ok(w.take_over_session(&r.id).map_err(internal)?)
            }
            m::TASKS_REQUEST => {
                let r: m::TasksRequest = params(p)?;
                self.ask_app_for_task(r.workspace, r.action).await
            }
            m::TASKS_ANSWER => {
                let r: m::TasksAnswer = params(p)?;
                match self.task_relay.answer(conn.id, r) {
                    Ok(()) => {}
                    Err(moonlet_core::tasks::AnswerRefused::NotWaiting) => return Err(RpcError::new("failed", "already answered")),
                    Err(moonlet_core::tasks::AnswerRefused::NotYours) => return Err(RpcError::new("forbidden", "another app was asked")),
                }
                ok(true)
            }
            m::GIT_SETTINGS => ok(self.git_settings()),
            m::GIT_SET_SETTINGS => {
                // The whole is checked first, so nothing is saved when any
                // of it is wrong.
                git_settings::patched(&self.git_settings(), &p).map_err(internal)?;
                let mut fields = p.as_object().cloned().unwrap_or_default();
                // What waits for the central host is the daemon's to say.
                fields.remove("asked");
                let (account, mut own): (serde_json::Map<_, _>, serde_json::Map<_, _>) =
                    fields.into_iter().partition(|(f, _)| moonlet_core::session::account_git_field(f));
                if !account.is_empty() {
                    // The account's, on every member or asked of the
                    // central host (X55): only this Mac's app sets them.
                    app_only(conn, "the account's Git settings")?;
                    self.sessions.set_git_account(&account).map_err(|e| RpcError::new("invalid_params", format!("{e:#}")))?;
                    // Its own once it is linked to a central host, too.
                    if self.link.info().central.is_none() {
                        own.extend(account);
                    }
                }
                git_settings::update(&git_settings::path(), serde_json::Value::Object(own)).map_err(internal)?;
                let saved = self.git_settings();
                // PRs first seen from now on are auto-fixed (X117).
                self.autofix.setting(saved.auto_fix_prs, now_ms());
                self.terminals.emit(Message::event(m::EV_GIT_SETTINGS_CHANGED, &saved));
                ok(saved)
            }
            m::CLAUDE_MODELS => {
                let r: m::ClaudeModels = params(p)?;
                ok(self.chats.claude_models(r.workspace.as_deref()).await)
            }
            m::CLAUDE_USAGE => {
                let r: m::ClaudeUsageAsk = params(p)?;
                ok(self.chats.claude_usage(r.workspace.as_deref(), r.refresh).await)
            }
            m::CLAUDE_COMMANDS => {
                let r: m::ClaudeCommands = params(p)?;
                let project = w.project(&r.project_id).map_err(|e| RpcError::new("invalid_params", e.to_string()))?;
                ok(self.chats.claude_commands(r.workspace.as_deref(), Path::new(&project.path)).await)
            }
            m::POWER_SETTINGS => ok(moonlet_core::power_settings::load(&moonlet_core::power_settings::path())),
            m::POWER_SET_SETTINGS => {
                // Saved and applied under one lock, so two quick changes
                // apply in the order they were saved.
                static SET: std::sync::Mutex<()> = std::sync::Mutex::new(());
                let saved = {
                    let _set = SET.lock().unwrap_or_else(|e| e.into_inner());
                    let saved = moonlet_core::power_settings::update(&moonlet_core::power_settings::path(), p).map_err(internal)?;
                    self.awake.set_on(saved.keep_awake);
                    saved
                };
                self.terminals.emit(Message::event(m::EV_POWER_SETTINGS_CHANGED, &saved));
                ok(saved)
            }
            m::CLAUDE_SETTINGS => ok(moonlet_core::claude_settings::load(&moonlet_core::claude_settings::path())),
            m::CLAUDE_SET_SETTINGS => {
                let saved = moonlet_core::claude_settings::update(&moonlet_core::claude_settings::path(), p).map_err(internal)?;
                self.terminals.emit(Message::event(m::EV_CLAUDE_SETTINGS_CHANGED, &saved));
                ok(saved)
            }
            m::CLAUDE_DEFAULTS => ok(self.sessions.claude_defaults()),
            m::CLAUDE_SET_DEFAULTS => {
                // They show in every member's forms: only this Mac's app sets them.
                app_only(conn, "the defaults of a new session")?;
                let r: moonlet_proto::types::ClaudeDefaults = params(p)?;
                let now = self.sessions.set_claude_defaults(&r).map_err(|e| RpcError::new("invalid_params", format!("{e:#}")))?;
                self.terminals.emit(Message::event(m::EV_CLAUDE_DEFAULTS_CHANGED, &now));
                ok(now)
            }
            m::GIT_ORIGIN_URL => {
                let r: m::GitPath = params(p)?;
                ok(git::origin_url(&path(&r.path)).await)
            }
            m::GIT_PULL_BASE => {
                let r: m::GitBase = params(p)?;
                let dir = path(&r.path);
                let pulled = git::pull_base(&dir, &r.branch).await.map_err(internal)?;
                // Every app on this host re-reads the branch: a pull another
                // host asked for would otherwise leave this app's chip behind.
                // Apps know the project by its top folder, however the
                // request spelt it.
                let top = git::toplevel(&dir).await.unwrap_or(dir);
                self.terminals.emit(Message::event(
                    m::EV_GIT_BASE_PULLED,
                    moonlet_proto::types::BasePulled {
                        path: top.to_string_lossy().into_owned(),
                        branch: r.branch,
                        pull: pulled.clone(),
                    },
                ));
                ok(pulled)
            }
            m::GH_PR_CREATE => {
                let r: m::PrCreate = params(p)?;
                let dir = path(&r.path);
                let pr = git::pr_create(&dir, &r.title, &r.body, r.base.as_deref(), r.draft)
                    .await
                    .map_err(internal)?;
                // The PR exists either way; a failed save only means it is
                // found again by the next `gh.pr_status`.
                if let Err(e) = w.link_pr(&dir, pr.number, &pr.url, moonlet_proto::types::PrLink::Created, true) {
                    tracing::warn!(pr = pr.number, "could not record the session's PR: {e:#}");
                }
                ok(pr)
            }
            m::GH_PR_STATUS => {
                let r: m::PrStatusParams = params(p)?;
                let pr = w.pr_status_asking(&path(&r.path), r.refresh).await.map_err(internal)?;
                // What the app's poll found archives at once (X116).
                if let Some(s) = w.list_sessions().into_iter().find(|s| !s.archived && Path::new(&s.path) == path(&r.path)) {
                    let d = self.clone();
                    let found = pr.clone();
                    tokio::spawn(async move {
                        d.check_auto_archive(s.clone(), found.clone()).await;
                        d.check_auto_fix(s, found).await;
                    });
                }
                ok(pr)
            }
            m::GH_PR_STACK => {
                let r: m::PrStackParams = params(p)?;
                ok(w.pr_stack(&path(&r.path), r.number, moonlet_core::pr_cache::StackAsk::from_flags(r.known, r.refresh))
                    .await
                    .map_err(internal)?)
            }
            m::GH_PR_KNOWN => ok(w.known_prs()),
            m::GH_SESSION_PRS => {
                let r: m::GitPath = params(p)?;
                ok(w.session_prs(&path(&r.path)).await.map_err(internal)?)
            }
            m::GH_AUTO_FIX => {
                let r: m::AutoFixSet = params(p)?;
                let s = w.session(&r.session).map_err(internal)?;
                let pr = w.pr_status(Path::new(&s.path)).await.map_err(internal)?;
                let Some(pr) = pr.filter(|pr| pr.state == "open") else {
                    return Err(RpcError::new("failed", "the session has no open pull request"));
                };
                let now = now_ms();
                let rec = self.autofix.update(&s.id, |rec| {
                    let r0 = match rec.take() {
                        Some(r0) if r0.pr == pr.number => r0,
                        _ => moonlet_core::autofix::Record::new(&pr, now),
                    };
                    let mut r0 = moonlet_core::autofix::Record { on: Some(r.on), ..r0 };
                    if r.on {
                        // Checked again: a new count.
                        r0.stopped = false;
                        r0.tries = 0;
                    }
                    *rec = Some(r0);
                });
                // Shown at once, even while a check of it is running.
                if let Some(rec) = rec {
                    let last = s.auto_fix.as_ref().filter(|a| a.pr == rec.pr).and_then(|a| a.last.clone());
                    let shown = moonlet_proto::types::AutoFix { pr: rec.pr, on: r.on, tries: rec.tries, stopped: rec.stopped, note: String::new(), last };
                    let _ = w.set_auto_fix(&s.id, Some(shown));
                }
                self.check_auto_fix(s.clone(), Some(pr)).await;
                ok(w.session(&s.id).map_err(internal)?.auto_fix)
            }
            m::FS_LIST => {
                let r: m::FsList = params(p)?;
                ok(blocking(move || fs::list(&r.path, r.show_ignored)).await?)
            }
            m::FS_FILES => {
                let r: m::FsFiles = params(p)?;
                let files = tokio::task::spawn_blocking(move || fs::files(&r.root, r.limit))
                    .await
                    .map_err(internal)?;
                ok(files.map_err(internal)?)
            }
            m::FS_READ => {
                let r: m::FsRead = params(p)?;
                ok(blocking(move || fs::read(&r.path, r.max_bytes)).await?)
            }
            m::FS_WRITE => {
                let r: m::FsWrite = params(p)?;
                blocking(move || fs::write(&r.path, &r.content)).await?;
                ok(true)
            }
            m::FS_WRITE_INSIDE => {
                let r: m::FsWriteInside = params(p)?;
                blocking(move || fs::write_inside(&r.root, &r.path, &r.content)).await?;
                ok(true)
            }
            m::FS_CREATE => {
                let r: m::FsCreate = params(p)?;
                blocking(move || file_actions::create(&r.root, &r.path, r.dir)).await?;
                ok(true)
            }
            m::FS_RENAME => {
                let r: m::FsRename = params(p)?;
                blocking(move || file_actions::rename(&r.root, &r.from, &r.to)).await?;
                ok(true)
            }
            m::FS_DUPLICATE => {
                let r: m::FsEntry = params(p)?;
                let path = blocking(move || file_actions::duplicate(&r.root, &r.path)).await?;
                ok(m::FsDuplicated { path })
            }
            m::FS_DELETE => {
                let r: m::FsEntry = params(p)?;
                let trash = file_actions::Trash::here();
                let trashed =
                    blocking(move || file_actions::delete(&r.root, &r.path, &trash)).await?;
                ok(m::FsDeleted { trashed })
            }
            m::FS_HAS_TRASH => ok(file_actions::Trash::here().keeps()),
            m::FS_WATCH => {
                let r: m::FsPath = params(p)?;
                self.watchers.watch(&r.path, conn.id).map_err(internal)?;
                ok(true)
            }
            m::FS_UNWATCH => {
                let r: m::FsPath = params(p)?;
                self.watchers.unwatch(&r.path, conn.id);
                ok(true)
            }
            other => Err(RpcError::new(
                "unknown_method",
                format!("unknown method {other}"),
            )),
        }
    }
}

/// Makes the wiki's folders in `shared` on every host whose team files are
/// on, a host where no teammate has worked included: without them its wiki
/// is unavailable. A folder that cannot be made is warned of, and the round
/// goes on.
async fn ensure_wiki_folders(shared: &std::path::Path) {
    let shared = shared.to_path_buf();
    match tokio::task::spawn_blocking(move || moonlet_core::team_memory::ensure_wiki_folders(&shared).map_err(|e| format!("the wiki's folders in {}: {e:#}", shared.display()))).await {
        Ok(Err(e)) => tracing::warn!("{e}"),
        Err(e) => tracing::warn!("the wiki's folders were not made: {e}"),
        Ok(Ok(())) => {}
    }
}

/// The `moonlet` CLI ships next to `moonletd` (app bundle `Contents/MacOS`,
/// `~/.moonlet/bin` on remote hosts, `target/*` in development).
fn moonlet_cli_path() -> anyhow::Result<PathBuf> {
    let exe = std::env::current_exe()?.canonicalize()?;
    let bin = exe.with_file_name("moonlet");
    anyhow::ensure!(
        bin.exists(),
        "moonlet CLI not found next to moonletd at {}",
        bin.display()
    );
    Ok(bin)
}

fn path(p: &str) -> PathBuf {
    moonlet_core::terminal::expand_home(p)
}

fn dirs_home() -> String {
    std::env::var("HOME").unwrap_or_default()
}

/// What an artifact's copy is made from (X114).
struct ArtifactSource {
    name: String,
    kind: &'static str,
    folder: String,
    from: ArtifactFrom,
    /// The version it is: a plan's `v<n>`, a design's last change.
    version: String,
}

enum ArtifactFrom {
    Plan(String),
    /// A design, for its locks, and its folder.
    Design(Box<DesignAt>, PathBuf),
}

