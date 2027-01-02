//! Runs structured agents: one child process per chat terminal with piped
//! stdio, its adapter, persistence under `~/.moonlet/chats` and restore.

use crate::open_files::ChildLimit;
use std::collections::{BTreeMap, HashMap};
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::sync::{Arc, Mutex, Weak};
use std::time::{Duration, Instant};

use anyhow::{Context, Result, bail};
use moonlet_proto::methods::{self, ChatItemEvent, ChatStateEvent};
use moonlet_proto::types::{AgentState, ArchivedChat, AsideAnswer, ChatImage, ChatItem, ChatState, ClaudeModel, ClaudeUsage, PermissionAsk, StateSource, TerminalInfo, TerminalKind, ToolCall};
use moonlet_proto::{Message, TerminalId};
use serde::{Deserialize, Serialize};
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
use tokio::sync::mpsc;

use super::{Adapter, ChatConfig, Out, adapter_for, check_mode, item, upsert};
use crate::paths::now_ms;
use crate::terminal::TerminalManager;

/// How a chat terminal is started.
#[derive(Debug, Clone, Default)]
pub struct ChatCreate {
    pub cwd: String,
    pub agent: String,
    pub model: Option<String>,
    pub effort: Option<String>,
    pub mode: Option<String>,
    pub name: String,
    pub title: Option<String>,
    pub session_id: Option<String>,
    pub env: BTreeMap<String, String>,
    /// Extra directories the agent may work in from the start (X29).
    pub add_dirs: Vec<String>,
    /// Claude settings for this chat alone (X64), as JSON.
    pub settings: Option<String>,
    /// For a chat with no session, such as a design system's agent (X64):
    /// the workspace whose Claude profile it starts in.
    pub workspace: Option<String>,
    /// A design system's sync agent (X64) or a design's agent (X65), marked
    /// so on its terminal.
    pub design: Option<moonlet_proto::types::DesignAgent>,
}

/// What is persisted per chat.
#[derive(Serialize, Deserialize)]
struct Saved {
    info: TerminalInfo,
    cfg: ChatConfig,
    #[serde(default)]
    env: BTreeMap<String, String>,
    state: ChatState,
    /// The queued messages a moved chat holds, and the move's note kept
    /// for an ask's answer (X73), so a restart keeps them.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    held: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    preface: Option<String>,
    /// Lines the agent is told at the start of its next message (X114).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    told: Vec<String>,
}

struct Inner {
    info: TerminalInfo,
    cfg: ChatConfig,
    env: BTreeMap<String, String>,
    state: ChatState,
    adapter: Option<Box<dyn Adapter>>,
    stdin: Option<mpsc::UnboundedSender<String>>,
    pid: Option<u32>,
    /// What the agent process started, noted while it runs, so it can be
    /// stopped with the agent or after it exits (X79).
    family: crate::process::Family,
    /// Bumped on every spawn so a stale process's exit is ignored.
    generation: u64,
    /// Settings changed: restart (with resume) before the next message.
    restart: bool,
    /// Asks kept from before a daemon restart, or from the member a moved
    /// session ran on (X73); their answers go to the resumed agent as its
    /// next message.
    kept: Vec<String>,
    /// Messages queued for the agent on the member a moved session ran on
    /// (X73), by id: still in the state's queue, sent to this agent after
    /// the move's note or the kept ask's answer, in order.
    held: Vec<String>,
    /// The move's note to the agent, kept while an ask waits (X73): it goes
    /// before the next message, as one with the answer.
    preface: Option<String>,
    /// Lines the agent is told at the start of its next message: an
    /// artifact it refers to changed, or its plan was edited by hand (X114).
    told: Vec<String>,
    /// The user's answer to an ask of the member a moved session ran on,
    /// given for when the agent here asks the same again (X73).
    answer_again: Option<AnswerAgain>,
    stderr: Vec<String>,
    saved_at: Instant,
    /// Changed since the file was last written; a failed write leaves it so.
    dirty: bool,
    /// Why the last write failed, until one succeeds.
    unsaved: Option<String>,
    /// Archived (X86): the folder its file moves to once it is saved.
    keep_in: Option<PathBuf>,
    /// The file it was loaded from, to remove once it is saved in its own.
    came_from: Option<PathBuf>,
    /// Removed or archived: nothing writes its file again.
    gone: bool,
    /// When the chat last had a message, an answer or anything from its
    /// agent, in ms since the epoch: the agent rests once it is a day ago
    /// (X84). New settings, notes and other state the daemon changes itself
    /// do not count.
    active_at: u64,
    /// When the running agent started, in ms since the epoch: only an
    /// agent that started before its chat's login failed stops for it (X33).
    started_at: u64,
    /// Whether the agent is frozen (SIGSTOP) while the Mac sleeps or its
    /// session moves (X73): it does not rest until it thaws (X84).
    frozen: bool,
    /// The Claude profile folder the agent runs in, from its environment
    /// (`None` for the default one): whose models it lists (X105).
    profile: Option<String>,
    /// Its teammate waits for a home (X127, [`ChatManager::wait`]).
    waits: bool,
}

/// [`super::undeliver`] of a chat whose agent is gone, but for the messages
/// it holds (X73), all of them while its teammate waits for a home (X127):
/// those wait on.
fn undeliver(inner: &mut Inner) -> Vec<Out> {
    if inner.waits {
        inner.held = inner.state.queued.iter().map(|q| q.id.clone()).collect();
    }
    let (waiting, gone) = std::mem::take(&mut inner.state.queued).into_iter().partition(|q| inner.held.contains(&q.id));
    inner.state.queued = gone;
    let outs = super::undeliver(&mut inner.state);
    inner.state.queued = waiting;
    outs
}

/// An answer [`ChatManager::answer_when_asked`] keeps for an ask to come.
struct AnswerAgain {
    asked: PermissionAsk,
    decision: String,
    message: Option<String>,
}

struct Chat {
    id: TerminalId,
    inner: Mutex<Inner>,
}

/// What a session's agents start with, looked up at every start rather than
/// stored with the chat: the Claude profile (X33) can change.
#[derive(Debug, Clone, Default)]
pub struct SessionLaunch {
    pub env: BTreeMap<String, String>,
    /// The Claude profile's name; `None` for the default profile.
    pub profile: Option<String>,
}

pub type SessionEnv = Box<dyn Fn(&str) -> SessionLaunch + Send + Sync>;

/// What a teammate's chat is started with (X142): its mode, folders and
/// settings as its teammate has them now; `None` for a chat that is no
/// teammate's, an error when they cannot be built, and an error for any
/// chat once nobody can tell whose it is (the daemon stopping).
pub type ChatPolicy = Box<dyn Fn(TerminalId) -> Option<Result<crate::design::agent::Launch>> + Send + Sync>;

/// A [`ChatPolicy`]'s error when nobody can tell whose chat it is any more,
/// the daemon stopping: no chat starts, a teammate's or not.
#[derive(Debug)]
pub struct NoLongerKnown;

impl std::fmt::Display for NoLongerKnown {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("the daemon is stopping")
    }
}

impl std::error::Error for NoLongerKnown {}

/// How a chat with no session asks [`SessionEnv`] for its workspace's launch:
/// `workspace:<id>` instead of a session id.
pub const WORKSPACE_KEY: &str = "workspace:";

/// How often the processes each agent started are noted (X79).
const LOOK_EVERY: Duration = Duration::from_secs(2);

/// How often [`ChatManager::save_all`] tries a chat, and how long apart.
const SAVE_TRIES: u32 = 5;
const SAVE_AGAIN_AFTER: Duration = Duration::from_millis(100);

/// How long an agent stays idle before it rests (X84).
const REST_AFTER: Duration = Duration::from_secs(24 * 3600);

/// [`REST_AFTER`] in milliseconds, or `MOONLET_TEST_AGENT_REST_MS` in tests,
/// read once.
fn rest_after() -> u64 {
    static MS: std::sync::OnceLock<u64> = std::sync::OnceLock::new();
    *MS.get_or_init(|| std::env::var("MOONLET_TEST_AGENT_REST_MS").ok().and_then(|v| v.parse().ok()).unwrap_or(REST_AFTER.as_millis() as u64))
}

/// A chat's status while it waits for its user's login (X113).
pub const WAITING_FOR_LOGIN: &str = "waiting_for_login";
const WAITS_FOR_LOGIN: &str = "Claude starts once you log in on this Mac";
const WAITS_FOR_HOME: &str = "Claude starts once you choose where the teammate runs";

/// Marks a chat as waiting for login (X113), unless kept asks wait for
/// their answer: it stays blocked, and the answer, after login, sends what
/// it holds (X73).
fn mark_waiting(inner: &mut Inner) {
    if inner.kept.is_empty() {
        inner.state.status = WAITING_FOR_LOGIN.into();
    }
}

pub struct ChatManager {
    terms: Arc<TerminalManager>,
    chats: Mutex<HashMap<TerminalId, Arc<Chat>>>,
    dir: PathBuf,
    me: Weak<ChatManager>,
    session_env: std::sync::OnceLock<SessionEnv>,
    /// Asked at every agent start, so a teammate's chat never runs on the
    /// rules saved with it (X142).
    policy: std::sync::OnceLock<ChatPolicy>,
    /// While the Mac sleeps (X73): the chats whose agent started meanwhile,
    /// each frozen as it started.
    held: Mutex<Option<Vec<TerminalId>>>,
    /// Whether the task that notes each agent's processes runs (X79).
    watching: std::sync::atomic::AtomicBool,
    /// Stopped agents still being ended, for `shutdown` to wait for (X79).
    ending: Mutex<Vec<tokio::task::JoinHandle<()>>>,
    /// Set once `shutdown` starts: no agent starts after it (X79).
    stopping: std::sync::atomic::AtomicBool,
    /// The chats are saved for a new daemon, which may have changed them.
    handed_over: std::sync::atomic::AtomicBool,
    /// A daemon started at system start, outside any login session (X113):
    /// no agent starts, and chats hold their messages for the daemon a login
    /// starts.
    until_login: std::sync::atomic::AtomicBool,
    /// How long, in milliseconds, an agent stays idle before it rests (X84).
    rest_after: std::sync::atomic::AtomicU64,
    /// The models Claude Code offers, by Claude profile folder (`None` for
    /// the default one), as its last answer to `initialize` gave them (X105).
    models: Mutex<HashMap<Option<String>, Vec<ClaudeModel>>>,
    /// When asking each profile's Claude for its models last gave nothing,
    /// so a host that cannot answer is not asked on every open (X105).
    models_failed: Mutex<HashMap<Option<String>, Instant>>,
    /// The slash commands Claude Code offers outside any project, by Claude
    /// profile folder, with when it said so (X111).
    commands: Mutex<HashMap<Option<String>, HeldCommands>>,
    /// Where the plans sessions' chats propose are kept (X114).
    plans: std::sync::OnceLock<Arc<crate::artifact::Plans>>,
    /// One Claude at a time is started to ask for models or commands (X105).
    probing: tokio::sync::Mutex<()>,
    /// Each profile's usage limits, by Claude profile folder, as Claude
    /// Code last answered `get_usage`, with when (X115).
    usage: Mutex<HashMap<Option<String>, (Instant, Option<ClaudeUsage>)>>,
    /// One Claude at a time is started to ask for usage (X115).
    usage_probing: tokio::sync::Mutex<()>,
    /// Where to keep what agents and terminals run, for the next daemon to
    /// end after a crash, and what was written there last (X79).
    leftovers: Mutex<Option<(PathBuf, Option<crate::leftovers::Leftovers>)>>,
    /// Processes and terminal sessions being ended (a stopped agent's, or
    /// those a crashed daemon left), recorded until they are gone, so a crash
    /// meanwhile still leaves them to the next daemon (X79).
    dying: Mutex<crate::leftovers::Leftovers>,
}

/// A copy of `st` whose items are `pick(items)`. The items are taken out under
/// the lock and put back, so the rest of the state is cloned and they are not.
fn state_cloned_with(st: &mut ChatState, pick: impl FnOnce(&[ChatItem]) -> Vec<ChatItem>) -> ChatState {
    let items = std::mem::take(&mut st.items);
    let mut copy = st.clone();
    copy.items = pick(&items);
    st.items = items;
    copy
}

/// An added directory as the agent gets it: absolute and existing, so it
/// can never read as one of the agent's flags (X29).
fn check_dir(path: &str) -> Result<String> {
    let dir = crate::terminal::expand_home(path);
    if !dir.is_absolute() || !dir.is_dir() {
        bail!("not a directory: {path}");
    }
    Ok(dir.display().to_string())
}

fn agent_state(status: &str) -> AgentState {
    match status {
        "working" => AgentState::Working,
        "blocked" => AgentState::Blocked,
        "done" => AgentState::Done,
        "error" => AgentState::Error,
        _ => AgentState::Idle,
    }
}

/// A chat's state from another member, going on here (X73), with the
/// asks it keeps and the queued messages it holds, by id. What its agent
/// had running is over, as after a daemon restart: a turn that was running
/// goes on only with the next message. The main agent's questions and
/// plans stay open, as through a restart, and their answers go to the
/// resumed agent as a message; a tool's permission is asked again as the
/// turn goes on. The messages its agent had not read yet stay queued, to
/// go to the agent here.
fn continued_state(mut st: ChatState) -> (ChatState, Vec<String>, Vec<String>) {
    let mut kept = Vec::new();
    if super::busy(&st) {
        st.pending.retain(|p| p.agent.is_none() && KEPT_TOOLS.contains(&p.tool.as_str()));
        kept = st.pending.iter().map(|p| p.id.clone()).collect();
    } else {
        st.pending.clear();
    }
    st.status = if kept.is_empty() { "idle" } else { "blocked" }.into();
    st.turn_started_at = None;
    super::stop_subagents(&mut st);
    st.has_plan = super::has_plan(&st.items);
    let pending = st.pending.clone();
    for it in &mut st.items {
        it.partial = false;
        if let Some(t) = it.tool.as_mut().filter(|t| t.status == "running" && !pending.iter().any(|p| asks_for(p, t))) {
            t.status = "error".into();
        }
    }
    for q in &mut st.queued {
        q.sending = false;
    }
    let held = st.queued.iter().map(|q| q.id.clone()).collect();
    (st, kept, held)
}

/// Asks that wait through a daemon restart.
const KEPT_TOOLS: [&str; 2] = ["AskUserQuestion", "ExitPlanMode"];

/// How long an aside may take before moonlet gives up on it (X49).
const ASIDE_TIMEOUT: Duration = Duration::from_secs(120);

/// A profile's slash commands and when Claude gave them (X111).
type HeldCommands = (Instant, Vec<String>);

/// How long Claude may take to answer `initialize` (X105, X111).
const PROBE_TIMEOUT: Duration = Duration::from_secs(20);

/// How long after Claude gave no models, or no commands, it is not asked
/// again (X105, X111).
const PROBE_RETRY: Duration = Duration::from_secs(60);
/// How long a profile's slash commands are kept before Claude is asked
/// again, so a command or skill added since shows within minutes (X111).
const COMMANDS_FRESH: Duration = Duration::from_secs(5 * 60);
/// How long a profile's usage limits are reused, so every window and poll
/// starts at most one Claude a minute (X115); a refresh, 5 s.
const USAGE_FRESH: Duration = Duration::from_secs(60);
const USAGE_REFRESH: Duration = Duration::from_secs(5);

/// The tool call an ask is about: the same tool with the same input.
fn asks_for(ask: &PermissionAsk, tool: &ToolCall) -> bool {
    ask.tool == tool.name && ask.input == tool.input
}

/// Ends the running tool call a kept ask was about.
fn close_tool(st: &mut ChatState, ask: &PermissionAsk, status: &str) -> Option<Out> {
    let it = st.items.iter_mut().find(|i| i.tool.as_ref().is_some_and(|t| t.status == "running" && asks_for(ask, t)))?;
    it.tool.as_mut()?.status = status.into();
    Some(Out::Item(Box::new(it.clone())))
}

/// Answers to a question asked before a daemon restart, as a message, in
/// the order the agent asked them.
fn answers_text(ask: &PermissionAsk, answers: &BTreeMap<String, String>) -> String {
    let asked: Vec<&str> = ask.input["questions"].as_array().into_iter().flatten().filter_map(|q| q["question"].as_str()).collect();
    let rank = |q: &str| asked.iter().position(|a| *a == q).unwrap_or(asked.len());
    let mut pairs: Vec<(&String, &String)> = answers.iter().collect();
    pairs.sort_by_key(|(q, _)| rank(q));
    let lines: Vec<String> = pairs.iter().map(|(q, a)| format!("{q}\n{a}")).collect();
    format!("Answers to your questions:\n\n{}", lines.join("\n\n"))
}


impl ChatManager {
    pub fn new(terms: Arc<TerminalManager>, dir: PathBuf) -> Arc<Self> {
        let mgr = Arc::new_cyclic(|me| Self { terms: terms.clone(), chats: Mutex::new(HashMap::new()), dir, me: me.clone(), session_env: std::sync::OnceLock::new(), policy: std::sync::OnceLock::new(), held: Mutex::new(None), watching: Default::default(), ending: Mutex::new(Vec::new()), stopping: Default::default(), handed_over: Default::default(), until_login: Default::default(), rest_after: rest_after().into(), models: Default::default(), models_failed: Default::default(), commands: Default::default(), probing: Default::default(), usage: Default::default(), usage_probing: Default::default(), leftovers: Mutex::new(None), dying: Default::default(), plans: std::sync::OnceLock::new() });
        let weak = Arc::downgrade(&mgr);
        terms.set_chat_stop(Arc::new(move |id, remove| {
            if let Some(m) = weak.upgrade() {
                m.stop(id, remove);
            }
        }));
        mgr
    }

    fn get(&self, id: TerminalId) -> Result<Arc<Chat>> {
        self.chats.lock().unwrap().get(&id).cloned().context("no such chat")
    }

    pub fn is_chat(&self, id: TerminalId) -> bool {
        self.chats.lock().unwrap().contains_key(&id)
    }

    /// The chats started for a teammate (X127), each with the secret it was
    /// given: whose it is, as its id may have been another's before.
    pub fn teammates_chats(&self) -> BTreeMap<TerminalId, String> {
        let chats: Vec<Arc<Chat>> = self.chats.lock().unwrap().values().cloned().collect();
        chats.into_iter().filter_map(|c| Some((c.id, c.inner.lock().unwrap().env.get(crate::team::TOKEN_ENV)?.clone()))).collect()
    }

    /// The chat whose agent is one of `pids`: the chat a process was
    /// started from, given the process and its parents.
    pub fn chat_of_process(&self, pids: &[u32]) -> Option<TerminalId> {
        let chats: Vec<(TerminalId, Arc<Chat>)> = self.chats.lock().unwrap().iter().map(|(id, c)| (*id, c.clone())).collect();
        chats.into_iter().find(|(_, c)| c.inner.lock().unwrap().pid.is_some_and(|p| pids.contains(&p))).map(|(id, _)| id)
    }

    /// Whether process `pid` is one this daemon is ending, or descends from
    /// one: an agent told to stop, what it had started, and what the daemon
    /// before left to end. Each runs on until it is gone, a few seconds at
    /// most, while its chat no longer names it.
    pub fn being_ended(&self, pid: u32) -> bool {
        let ending = self.dying.lock().unwrap().processes.clone();
        !ending.is_empty() && crate::process::descends_from(pid, &ending)
    }

    /// The process of the agent `id` runs now, when it runs one.
    pub fn agent_pid(&self, id: TerminalId) -> Option<u32> {
        self.get(id).ok()?.inner.lock().unwrap().pid
    }

    pub fn create(&self, req: ChatCreate) -> Result<TerminalInfo> {
        self.create_from(req, None, false)
    }

    /// A chat that goes on from `history`, another member's chat of the same
    /// session (X73): its items stay, and its agent resumes the same
    /// conversation with the chat's next message. What it had running or
    /// asking is over: it starts idle.
    pub fn create_continuing(&self, req: ChatCreate, history: ChatState) -> Result<TerminalInfo> {
        self.create_from(req, Some(history), false)
    }

    /// [`Self::create_continuing`] for a fork of a session (X112): the
    /// agent's first start makes a new conversation from `history`'s, so the
    /// chat it came from goes on with its own.
    pub fn create_forking(&self, req: ChatCreate, history: ChatState) -> Result<TerminalInfo> {
        self.create_from(req, Some(history), true)
    }

    /// [`Self::create_continuing`] for a chat whose conversation was had in
    /// folder `from` (a design's, before it moved, X65), its Claude Code
    /// folder `claude` (its profile's then; this chat's when not known):
    /// its transcript is copied first to where Claude Code looks for this
    /// chat's folder, in this chat's profile, so its next message resumes
    /// it. A transcript not found there is not resumed: the chat keeps its
    /// messages and its next message starts a new conversation.
    pub fn create_moved(&self, req: ChatCreate, mut history: ChatState, from: &str, claude: Option<&Path>) -> Result<TerminalInfo> {
        let cwd = crate::terminal::expand_home(&req.cwd);
        if let Some(id) = history.agent_session.clone().filter(|_| req.agent == "claude") {
            let launch = self.launch_for(req.session_id.as_deref(), req.workspace.as_deref());
            let now = crate::profiles::claude_folder(launch.env.get(crate::profiles::CONFIG_DIR_VAR).map(String::as_str), self.terms.base_env());
            let then = claude.map(Path::to_path_buf).unwrap_or_else(|| now.clone());
            let here = then.join("projects").join(crate::transcript::project_folder(Path::new(from)));
            let there = now.join("projects").join(crate::transcript::project_folder(&cwd));
            if here != there {
                crate::transcript::copy_transcript(&here, &there, &id).context("cannot copy the conversation's transcript")?;
            }
            if !there.join(format!("{id}.jsonl")).is_file() {
                history.agent_session = None;
            }
        }
        self.create_from(req, Some(history), false)
    }

    /// The folder Claude Code keeps chat `id`'s conversation in: its
    /// profile's as its agent last started (X33), else the default one.
    pub fn claude_folder(&self, id: TerminalId) -> Result<PathBuf> {
        let chat = self.get(id)?;
        let inner = chat.inner.lock().unwrap();
        Ok(crate::profiles::claude_folder(inner.cfg.config_dir.as_deref(), self.terms.base_env()))
    }

    fn create_from(&self, req: ChatCreate, history: Option<ChatState>, fork: bool) -> Result<TerminalInfo> {
        let adapter = adapter_for(&req.agent).with_context(|| format!("{} has no structured mode", req.agent))?;
        check_mode(req.mode.as_deref())?;
        let cwd = crate::terminal::expand_home(&req.cwd);
        if !cwd.is_dir() {
            bail!("working directory does not exist: {}", cwd.display());
        }
        // Only Claude has a permission mode.
        let mode = req.mode.filter(|_| req.agent == "claude");
        let add_dirs = req.add_dirs.iter().map(|d| check_dir(d)).collect::<Result<Vec<_>>>()?;
        let continuing = history.is_some();
        let cfg = ChatConfig { agent: req.agent.clone(), model: req.model, effort: req.effort, mode, resume: None, name: req.name, cwd: cwd.display().to_string(), add_dirs: add_dirs.clone(), refer_dirs: Vec::new(), settings: req.settings, workspace: req.workspace, config_dir: None, chrome: self.host_wants_chrome(), fork_of: history.as_ref().filter(|_| fork).and_then(|h| h.agent_session.clone()) };
        let (program, args) = adapter.command(&cfg);
        let mut command = vec![program];
        command.extend(args);
        let now = now_ms();
        let (state, kept, held) = match history {
            Some(h) => continued_state(ChatState { add_dirs, fork_of: if fork { h.agent_session.clone() } else { h.fork_of.clone() }, ..h }),
            None => (ChatState { status: "idle".into(), add_dirs, ..Default::default() }, Vec::new(), Vec::new()),
        };
        let info = self.terms.register_chat(TerminalInfo {
            id: 0,
            kind: TerminalKind::Agent,
            title: req.title.unwrap_or_else(|| req.agent.clone()),
            cwd: cfg.cwd.clone(),
            command,
            session_id: req.session_id,
            agent: Some(req.agent),
            agent_state: agent_state(&state.status),
            agent_message: None,
            cols: 80,
            rows: 24,
            pid: None,
            exit: None,
            reported_cwd: None,
            node_version: None,
            prompt: None,
            last_exit: None,
            alt_screen: false,
            chat: true,
            classic: false,
            design: req.design,
            subagents: 0,
            created_at: now,
            last_output_at: now,
        });
        let chat = Arc::new(Chat {
            id: info.id,
            inner: Mutex::new(Inner {
                info: info.clone(),
                cfg,
                env: req.env,
                state,
                adapter: None,
                stdin: None,
                pid: None,
                family: Default::default(),
                generation: 0,
                restart: false,
                kept,
                held,
                preface: None,
                told: Vec::new(),
                answer_again: None,
                stderr: Vec::new(),
                saved_at: Instant::now(),
                dirty: true,
                unsaved: None,
                keep_in: None,
                came_from: None,
                gone: false,
                active_at: now_ms(),
                started_at: 0,
                frozen: false,
                profile: None,
                waits: false,
            }),
        });
        self.chats.lock().unwrap().insert(info.id, chat.clone());
        {
            let mut inner = chat.inner.lock().unwrap();
            if continuing {
                // A continued conversation was put in this host's profile
                // for the session (X73): its next message resumes it there,
                // not anew, as after a daemon start. Until then no agent
                // runs, so many sessions moving at once start none.
                inner.cfg.config_dir = self.launch(&inner).env.get(crate::profiles::CONFIG_DIR_VAR).cloned();
            } else if self.waiting_for_login() {
                // No agent before login (X113): its first message waits.
                mark_waiting(&mut inner);
            } else if let Err(e) = self.spawn(&chat, &mut inner) {
                // A new chat starts right away, so the agent is warm when
                // the first message comes.
                self.fail(&chat, &mut inner, &format!("{e:#}"));
            }
            self.save(&chat, &mut inner);
        }
        Ok(self.terms.get(info.id).map(|t| t.info()).unwrap_or(info))
    }

    pub fn state(&self, id: TerminalId) -> Result<ChatState> {
        Ok(self.get(id)?.inner.lock().unwrap().state.clone())
    }

    /// The chat's state with only the agent's last reply as items: the last
    /// item of kind `assistant`, if there is one. The other items are not copied.
    pub fn state_with_last_reply(&self, id: TerminalId) -> Result<ChatState> {
        let chat = self.get(id)?;
        let mut inner = chat.inner.lock().unwrap();
        Ok(state_cloned_with(&mut inner.state, |items| {
            items.iter().rev().find(|i| i.kind == "assistant").cloned().into_iter().collect()
        }))
    }

    /// The chat's last item, and when its turn started, without copying its
    /// items; none before it has an item.
    pub fn place(&self, id: TerminalId) -> Option<(String, Option<u64>)> {
        let chat = self.get(id).ok()?;
        let inner = chat.inner.lock().unwrap();
        Some((inner.state.items.last()?.id.clone(), inner.state.turn_started_at))
    }

    /// What the chat waits for from the user, without copying its items.
    pub fn pending(&self, id: TerminalId) -> Result<Vec<moonlet_proto::types::PermissionAsk>> {
        Ok(self.get(id)?.inner.lock().unwrap().state.pending.clone())
    }

    /// Every chat's state without its items: what the phone's Inbox needs (X40).
    pub fn summaries(&self) -> Vec<(TerminalId, ChatState)> {
        let chats: Vec<(TerminalId, Arc<Chat>)> = self.chats.lock().unwrap().iter().map(|(id, c)| (*id, c.clone())).collect();
        chats
            .into_iter()
            .map(|(id, c)| {
                let mut inner = c.inner.lock().unwrap();
                (id, state_cloned_with(&mut inner.state, |_| Vec::new()))
            })
            .collect()
    }

    pub fn send(&self, id: TerminalId, text: &str, images: &[ChatImage]) -> Result<()> {
        let chat = self.get(id)?;
        let mut inner = chat.inner.lock().unwrap();
        if self.waiting_for_login() || inner.waits {
            return self.hold_until_login(&chat, &mut inner, text, images);
        }
        self.deliver(&chat, &mut inner, text, images)
    }

    /// For a daemon started at system start (X113): no agent starts, and
    /// every chat's messages wait for the daemon a login starts.
    pub fn wait_for_login(&self) {
        self.until_login.store(true, std::sync::atomic::Ordering::SeqCst);
    }

    fn waiting_for_login(&self) -> bool {
        self.until_login.load(std::sync::atomic::Ordering::SeqCst)
    }

    /// The teammate whose chat `id` is `waits` for a home (X127), or no more:
    /// the turn it is in ends, then its agent stops, and what is sent to it
    /// stays in its queue until it waits no more.
    pub fn wait(&self, id: TerminalId, waits: bool) {
        let Ok(chat) = self.get(id) else { return };
        let mut inner = chat.inner.lock().unwrap();
        if std::mem::replace(&mut inner.waits, waits) == waits {
            return;
        }
        if waits {
            self.apply(&chat, &mut inner, vec![Out::State]);
        } else if let Err(e) = self.send_held(&chat, &mut inner) {
            tracing::warn!(chat = %id, "a chat that waited for a home cannot go on: {e:#}");
        }
    }

    /// Refuses what would start the agent of chat `id` before login (X113), or
    /// before its teammate has a home (X127), before anything changes, so an
    /// answer or a Send now is never lost to a start that cannot work.
    fn refuse_before_login(&self, id: TerminalId) -> Result<()> {
        if self.waiting_for_login() {
            bail!("{WAITS_FOR_LOGIN}");
        }
        let chat = self.get(id)?;
        let inner = chat.inner.lock().unwrap();
        if inner.waits && inner.stdin.is_none() {
            bail!("{WAITS_FOR_HOME}");
        }
        Ok(())
    }

    /// Keeps `text` as a queued message the chat holds, saved with it, as a
    /// moved chat holds its messages (X73), until the daemon a login starts
    /// sends it (X113).
    fn hold_until_login(&self, chat: &Arc<Chat>, inner: &mut Inner, text: &str, images: &[ChatImage]) -> Result<()> {
        if !images.is_empty() {
            bail!("{}: send the images once it does", if inner.waits { WAITS_FOR_HOME } else { WAITS_FOR_LOGIN });
        }
        let id = uuid::Uuid::new_v4().to_string();
        inner.state.queued.push(moonlet_proto::types::QueuedMessage { id: id.clone(), text: text.to_string(), sending: false });
        inner.held.push(id);
        if self.waiting_for_login() {
            mark_waiting(inner);
        }
        self.apply(chat, inner, vec![Out::State]);
        Ok(())
    }

    /// In the daemon a login started, after [`Self::restore`]: the chats
    /// that waited for login send what they held (X113).
    pub fn start_waiting(&self) {
        // Looked at off the list's lock: a save takes it with a chat held.
        let chats: Vec<(TerminalId, Arc<Chat>)> = self.chats.lock().unwrap().iter().map(|(id, c)| (*id, c.clone())).collect();
        let waiting: Vec<TerminalId> = chats.into_iter().filter(|(_, c)| c.inner.lock().unwrap().state.status == WAITING_FOR_LOGIN).map(|(id, _)| id).collect();
        for id in waiting {
            let gone_on = self.get(id).and_then(|chat| {
                let mut inner = chat.inner.lock().unwrap();
                if !inner.kept.is_empty() {
                    return Ok(());
                }
                // The note of a move that came before login goes first.
                self.go_on_held(&chat, &mut inner)?;
                // One that held nothing has nothing to wait for any more.
                if inner.state.status == WAITING_FOR_LOGIN {
                    inner.state.status = "idle".into();
                    self.apply(&chat, &mut inner, vec![Out::State]);
                }
                Ok(())
            });
            if let Err(e) = gone_on {
                tracing::warn!(chat = %id, "a chat that waited for login cannot go on: {e:#}");
            }
        }
    }

    /// Sends a user message, starting or restarting the agent first when
    /// needed. A moved chat's note and the messages it held go first (X73).
    fn deliver(&self, chat: &Arc<Chat>, inner: &mut Inner, text: &str, images: &[ChatImage]) -> Result<()> {
        self.go_on_held(chat, inner)?;
        // What the agent is told goes at the start of the message (X114).
        if inner.told.is_empty() {
            return self.write(chat, inner, text, images);
        }
        let told = std::mem::take(&mut inner.told);
        inner.dirty = true;
        self.write(chat, inner, &format!("{}\n\n{text}", told.join("\n")), images)
    }

    /// The agent goes on, with no answer to the asks kept: they are moot.
    /// A moved chat's note and the messages it held go to it first (X73).
    fn go_on_held(&self, chat: &Arc<Chat>, inner: &mut Inner) -> Result<()> {
        // A message: the agent is not idle (X84).
        inner.active_at = now_ms();
        let kept = inner.kept.clone();
        self.close_kept(chat, inner, &kept, "error", None);
        if let Some(note) = inner.preface.take() {
            self.write(chat, inner, &note, &[])?;
        }
        self.send_held(chat, inner)
    }

    /// Starts the agent, or starts it again for new settings or a new Claude
    /// profile, unless it runs already.
    fn ready_agent(&self, chat: &Arc<Chat>, inner: &mut Inner) -> Result<()> {
        if inner.restart || inner.stdin.is_none() || self.profile_changed(inner) {
            // A restart for new settings keeps what the agent left running (a
            // dev server it started): it ends with the new agent instead (X79).
            // Handed over first, so a failed start keeps them with the chat.
            self.end_agent_only(inner, &crate::process::table());
            self.settle(chat, inner, "Stopped to apply new settings");
            inner.restart = false;
            if let Err(e) = self.spawn(chat, inner) {
                self.fail(chat, inner, &format!("{e:#}"));
                return Err(e);
            }
        }
        Ok(())
    }

    /// Whether the running Claude should start again in its workspace's new
    /// profile (X33). Never while it is at work: that ends where it began.
    fn profile_changed(&self, inner: &Inner) -> bool {
        inner.cfg.agent == "claude" && !super::at_work(&inner.state) && self.launch(inner).env.get(crate::profiles::CONFIG_DIR_VAR) != inner.cfg.config_dir.as_ref()
    }

    /// Writes one message to the agent.
    fn write(&self, chat: &Arc<Chat>, inner: &mut Inner, text: &str, images: &[ChatImage]) -> Result<()> {
        self.ready_agent(chat, inner)?;
        let Inner { adapter, state, .. } = &mut *inner;
        let outs = adapter.as_mut().context("agent not running")?.send(text, images, state);
        self.apply(chat, inner, outs);
        Ok(())
    }

    /// Sends the messages a moved chat held to its agent here, in order,
    /// each as the same queued message (X73).
    fn send_held(&self, chat: &Arc<Chat>, inner: &mut Inner) -> Result<()> {
        while let Some(id) = inner.held.first().cloned() {
            self.ready_agent(chat, inner)?;
            inner.held.remove(0);
            let Some(at) = inner.state.queued.iter().position(|q| q.id == id) else { continue };
            let q = inner.state.queued.remove(at);
            let Inner { adapter, state, .. } = &mut *inner;
            let outs = adapter.as_mut().context("agent not running")?.resend(&q, state);
            self.apply(chat, inner, outs);
        }
        Ok(())
    }

    /// Goes on with a chat continued from another member (X73): `note`
    /// first, the move's note to the agent, then the messages it held.
    /// While an ask kept from there waits, all of it waits for the answer,
    /// the note to go with it; no agent starts until then.
    pub fn go_on(&self, id: TerminalId, note: Option<&str>) -> Result<()> {
        let chat = self.get(id)?;
        let mut inner = chat.inner.lock().unwrap();
        if self.waiting_for_login() {
            // No agent before login (X113): the note waits with the
            // messages the chat holds, for the daemon a login starts.
            if let Some(n) = note {
                inner.preface = Some(n.to_string());
            }
            mark_waiting(&mut inner);
            self.apply(&chat, &mut inner, vec![Out::State]);
            return Ok(());
        }
        if !inner.kept.is_empty() {
            if let Some(n) = note {
                inner.preface = Some(n.to_string());
            }
            return Ok(());
        }
        if let Some(n) = note {
            inner.active_at = now_ms();
            self.write(&chat, &mut inner, n, &[])?;
        }
        self.send_held(&chat, &mut inner)
    }

    /// Takes kept asks off the chat and ends their tool calls with
    /// `status`. Returns the asks it closed.
    fn close_kept(&self, chat: &Chat, inner: &mut Inner, ids: &[String], status: &str, note: Option<&str>) -> Vec<PermissionAsk> {
        if ids.is_empty() {
            return Vec::new();
        }
        inner.kept.retain(|k| !ids.contains(k));
        let (closed, rest): (Vec<_>, Vec<_>) = std::mem::take(&mut inner.state.pending).into_iter().partition(|p| ids.contains(&p.id));
        inner.state.pending = rest;
        let mut outs: Vec<Out> = closed.iter().filter_map(|p| close_tool(&mut inner.state, p, status)).collect();
        if inner.state.pending.is_empty() {
            inner.state.status = "idle".into();
        }
        if let Some(n) = note {
            outs.push(upsert(&mut inner.state, item(super::local_id("system"), "system", n)));
        }
        outs.push(Out::State);
        self.apply(chat, inner, outs);
        closed
    }

    /// Answers an ask kept from before a daemon restart. Its agent process
    /// is gone, so the answer reaches the resumed agent as a message.
    #[allow(clippy::too_many_arguments)]
    fn answer_kept(&self, chat: &Arc<Chat>, inner: &mut Inner, ask: &str, decision: &str, message: Option<&str>, answers: Option<&BTreeMap<String, String>>, mode: Option<&str>) -> Result<()> {
        let allowed = decision != "deny";
        let Some(asked) = self.close_kept(chat, inner, &[ask.to_string()], if allowed { "ok" } else { "denied" }, None).pop() else { return Ok(()) };
        let text = match asked.tool.as_str() {
            "AskUserQuestion" if allowed => answers.map(|a| answers_text(&asked, a)),
            // The agent starts in the mode the plan was approved into (X20):
            // "ask before edits" carries no mode and means manual.
            "ExitPlanMode" if allowed => {
                let m = mode.unwrap_or("manual").to_string();
                inner.cfg.mode = Some(m.clone());
                inner.state.mode = Some(m);
                inner.restart = true;
                Some("I approve your plan. Go ahead with it.".to_string())
            }
            // Skip, or "Keep planning" with the user's feedback.
            _ if !allowed => message.map(String::from),
            _ => None,
        };
        // The note of the move that kept the ask goes with its answer, and
        // the messages held go after it (X73).
        let text = match (inner.preface.take(), text) {
            (Some(p), Some(t)) => Some(format!("{p}\n\n{t}")),
            (Some(p), None) if !inner.held.is_empty() => Some(p),
            (p, t) => {
                inner.preface = p;
                t
            }
        };
        // What the agent is told goes at the start of the answer (X114).
        let text = match text {
            Some(t) if !inner.told.is_empty() => {
                let told = std::mem::take(&mut inner.told);
                inner.dirty = true;
                Some(format!("{}\n\n{t}", told.join("\n")))
            }
            t => t,
        };
        if text.is_none() && inner.held.is_empty() {
            return Ok(());
        }
        // Any other kept ask is moot once the agent goes on.
        inner.active_at = now_ms();
        let kept = inner.kept.clone();
        self.close_kept(chat, inner, &kept, "error", None);
        if let Some(t) = text {
            self.write(chat, inner, &t, &[])?;
        }
        self.send_held(chat, inner)
    }

    /// `mode` switches the agent's permission mode with an approval; only a
    /// plan approved into `auto` or `acceptEdits` uses it (X20, X24).
    pub fn permission(&self, id: TerminalId, ask: &str, decision: &str, message: Option<&str>, answers: Option<&BTreeMap<String, String>>, mode: Option<&str>) -> Result<()> {
        self.refuse_before_login(id)?;
        if let Some(m) = mode {
            if decision != "allow" {
                bail!("a mode needs decision allow");
            }
            if m != "auto" && m != "acceptEdits" {
                bail!("a plan can only be approved into auto or acceptEdits");
            }
        }
        let chat = self.get(id)?;
        let mut inner = chat.inner.lock().unwrap();
        // An answer: the agent is not idle (X84).
        inner.active_at = now_ms();
        // A session-wide mode change answers a plan, never a single tool call.
        if mode.is_some() && !inner.state.pending.iter().any(|p| p.id == ask && p.tool == "ExitPlanMode") {
            bail!("only a plan approval can switch the mode");
        }
        // The user's answer to a plan is its version's answer (X114).
        if let Some(p) = inner.state.pending.iter().find(|p| p.id == ask && p.tool == "ExitPlanMode").cloned() {
            self.answer_plan(&inner, &p.input, if decision == "deny" { "denied" } else { "approved" });
        }
        if inner.kept.iter().any(|c| c == ask) {
            return self.answer_kept(&chat, &mut inner, ask, decision, message, answers, mode);
        }
        let Inner { adapter, state, .. } = &mut *inner;
        let outs = adapter.as_mut().context("agent not running")?.permission(ask, decision, message, answers, mode, state);
        self.apply(&chat, &mut inner, outs);
        Ok(())
    }

    /// Answers `asked`, the ask the agent of a moved session was waiting on
    /// on the member it ran on (X73), with `decision` and `message`, once
    /// the agent here, whose turn goes on after the cut-off, asks the same
    /// again: the same tool with the same input. At once when it is asked
    /// already. It is dropped, and the agent's ask shown as any, when
    /// another ask comes first or the turn ends; an error when no turn
    /// runs.
    pub fn answer_when_asked(&self, id: TerminalId, asked: &PermissionAsk, decision: &str, message: Option<&str>) -> Result<()> {
        self.refuse_before_login(id)?;
        let chat = self.get(id)?;
        let mut inner = chat.inner.lock().unwrap();
        if !(inner.state.status == "working" || inner.state.pending.iter().any(|p| same_ask(p, asked))) {
            bail!("no turn runs to ask that again");
        }
        inner.active_at = now_ms();
        inner.answer_again = Some(AnswerAgain { asked: asked.clone(), decision: decision.to_string(), message: message.map(String::from) });
        self.answer_if_asked_again(&chat, &mut inner);
        Ok(())
    }

    /// Gives the answer kept for an ask to come once it is asked, or drops
    /// it once another ask came or the turn ended (X73).
    fn answer_if_asked_again(&self, chat: &Chat, inner: &mut Inner) {
        let Some(again) = inner.answer_again.take() else { return };
        let asked = inner.state.pending.iter().find(|p| same_ask(p, &again.asked)).map(|p| p.id.clone());
        match asked {
            Some(ask) => {
                let Inner { adapter, state, .. } = &mut *inner;
                let outs = adapter.as_mut().map(|a| a.permission(&ask, &again.decision, again.message.as_deref(), None, None, state)).unwrap_or_default();
                self.apply(chat, inner, outs);
            }
            None if inner.state.pending.is_empty() && inner.state.status == "working" => inner.answer_again = Some(again),
            None => {}
        }
    }

    /// Cuts the running turn off for a move (X73). An ask kept from an
    /// earlier move or a restart has no turn running here: it moves on
    /// open, with the messages held, and no agent starts for it.
    pub fn cut_off(&self, id: TerminalId) -> Result<()> {
        if !self.get(id)?.inner.lock().unwrap().kept.is_empty() {
            return Ok(());
        }
        self.interrupt(id)
    }

    pub fn interrupt(&self, id: TerminalId) -> Result<()> {
        let chat = self.get(id)?;
        let mut inner = chat.inner.lock().unwrap();
        // A kept ask's turn died with the old agent: nothing runs to stop.
        if !inner.kept.is_empty() {
            let kept = inner.kept.clone();
            self.close_kept(&chat, &mut inner, &kept, "error", Some("Interrupted"));
            // Queued messages run as the next turn once a stopped one ends
            // (X49), those a moved chat held too (X73).
            if !inner.held.is_empty() {
                self.go_on_held(&chat, &mut inner)?;
            }
            return Ok(());
        }
        let Inner { adapter, state, .. } = &mut *inner;
        let Some(a) = adapter.as_mut() else { return Ok(()) };
        let outs = a.interrupt(state);
        self.apply(&chat, &mut inner, outs);
        Ok(())
    }

    /// Asks the agent to read a queued message now, or every queued one
    /// without `message` (X49).
    pub fn send_now(&self, id: TerminalId, message: Option<&str>) -> Result<()> {
        self.refuse_before_login(id)?;
        {
            // Messages a moved chat holds go to its agent here now, in
            // place of a kept ask's answer (X73): all of them, as the ones
            // before a message go first.
            let chat = self.get(id)?;
            let mut inner = chat.inner.lock().unwrap();
            if message.map_or(!inner.held.is_empty(), |m| inner.held.iter().any(|h| h == m)) {
                return self.go_on_held(&chat, &mut inner);
            }
        }
        self.with_queued(id, message, |a, m, st| a.send_now(m, st))
    }

    /// Takes a queued message out of the agent's queue (X49).
    pub fn unqueue(&self, id: TerminalId, message: &str) -> Result<()> {
        {
            // One a moved chat holds never reached this agent (X73).
            let chat = self.get(id)?;
            let mut inner = chat.inner.lock().unwrap();
            if inner.held.iter().any(|h| h == message) {
                inner.held.retain(|h| h != message);
                inner.state.queued.retain(|q| q.id != message);
                self.apply(&chat, &mut inner, vec![Out::State]);
                return Ok(());
            }
        }
        self.with_queued(id, Some(message), |a, _, st| a.unqueue(message, st))
    }

    fn with_queued(&self, id: TerminalId, message: Option<&str>, f: impl FnOnce(&mut dyn Adapter, Option<&str>, &mut ChatState) -> Vec<Out>) -> Result<()> {
        let chat = self.get(id)?;
        let mut inner = chat.inner.lock().unwrap();
        match message {
            Some(m) if !inner.state.queued.iter().any(|q| q.id == m) => bail!("no queued message {m}"),
            None if inner.state.queued.is_empty() => bail!("no queued messages"),
            _ => {}
        }
        let Inner { adapter, state, .. } = &mut *inner;
        let outs = f(adapter.as_deref_mut().context("agent not running")?, message, state);
        self.apply(&chat, &mut inner, outs);
        Ok(())
    }

    /// Stops one running subagent (X42).
    pub fn stop_agent(&self, id: TerminalId, agent: &str) -> Result<()> {
        let chat = self.get(id)?;
        let mut inner = chat.inner.lock().unwrap();
        if !inner.state.subagents.iter().any(|a| a.id == agent && a.status == "running") {
            bail!("no running subagent {agent}");
        }
        let Inner { adapter, state, .. } = &mut *inner;
        let outs = adapter.as_mut().context("agent not running")?.stop_agent(agent, state);
        self.apply(&chat, &mut inner, outs);
        Ok(())
    }

    /// New model, effort or permission mode, used from the next message on.
    pub fn settings(&self, id: TerminalId, model: Option<String>, effort: Option<String>, mode: Option<String>) -> Result<ChatState> {
        check_mode(mode.as_deref())?;
        let chat = self.get(id)?;
        let mut inner = chat.inner.lock().unwrap();
        if model.is_some() {
            inner.cfg.model = model.clone();
            inner.state.model = model;
        }
        if effort.is_some() {
            inner.cfg.effort = effort.clone();
            inner.state.effort = effort;
        }
        // Only Claude has a permission mode.
        if mode.is_some() && inner.cfg.agent == "claude" {
            inner.cfg.mode = mode.clone();
            inner.state.mode = mode;
        }
        inner.restart = true;
        self.apply(&chat, &mut inner, vec![Out::State]);
        Ok(inner.state.clone())
    }

    /// Replaces what a chat was started with (X127): its mode, the
    /// directories it may work in and its own settings. It
    /// applies from the next message, which restarts the agent.
    pub fn relaunch(&self, id: TerminalId, launch: crate::design::agent::Launch) -> Result<ChatState> {
        check_mode(Some(&launch.mode))?;
        let chat = self.get(id)?;
        let mut inner = chat.inner.lock().unwrap();
        take_launch(&mut inner, launch)?;
        inner.restart = true;
        self.apply(&chat, &mut inner, vec![Out::State]);
        Ok(inner.state.clone())
    }

    /// A directory the agent may work in (X29). It applies from the next
    /// message, which restarts the agent with it; adding one twice does
    /// nothing.
    pub fn add_dir(&self, id: TerminalId, path: &str) -> Result<ChatState> {
        let dir = check_dir(path)?;
        let chat = self.get(id)?;
        let mut inner = chat.inner.lock().unwrap();
        if inner.cfg.add_dirs.contains(&dir) {
            return Ok(inner.state.clone());
        }
        inner.cfg.add_dirs.push(dir.clone());
        inner.state.add_dirs.push(dir.clone());
        inner.restart = true;
        let note = format!("Added directory {dir}. The agent can use it from the next message.");
        let o = upsert(&mut inner.state, item(super::local_id("system"), "system", note));
        self.apply(&chat, &mut inner, vec![o, Out::State]);
        Ok(inner.state.clone())
    }

    /// MCP servers (X29): `refresh` lists them, `reconnect` retries
    /// `server`, `auth` signs in to it, `cancel` gives that up. `reload`
    /// reconnects them all, `disconnect` and `connect` turn `server` off and
    /// on in the running agent (X143). A stopped agent is started to answer.
    pub fn mcp(&self, id: TerminalId, action: &str, server: Option<&str>) -> Result<()> {
        if !matches!(action, "refresh" | "reconnect" | "auth" | "cancel" | "reload" | "disconnect" | "connect") {
            bail!("unknown MCP action: {action}");
        }
        let chat = self.get(id)?;
        let mut inner = chat.inner.lock().unwrap();
        if inner.stdin.is_none() {
            inner.restart = false;
            if let Err(e) = self.spawn(&chat, &mut inner) {
                self.fail(&chat, &mut inner, &format!("{e:#}"));
                return Err(e);
            }
        }
        let Inner { adapter, state, .. } = &mut *inner;
        let outs = adapter.as_mut().context("agent not running")?.mcp(action, server, state);
        self.apply(&chat, &mut inner, outs);
        Ok(())
    }

    /// After a sign-in to the Claude profile kept in `folder`: every Claude
    /// agent running in it reads its account's claude.ai connectors again
    /// (X143). Agents not running load them when they start.
    pub fn reload_connectors(&self, folder: &Path) {
        let chats: Vec<Arc<Chat>> = self.chats.lock().unwrap().values().cloned().collect();
        for chat in chats {
            let mut inner = chat.inner.lock().unwrap();
            let running = inner.stdin.is_some() && inner.cfg.agent == "claude";
            if !running || crate::profiles::claude_folder(inner.profile.as_deref(), self.terms.base_env()) != folder {
                continue;
            }
            let Inner { adapter, state, .. } = &mut *inner;
            let Some(outs) = adapter.as_mut().map(|a| a.mcp("reload", None, state)) else { continue };
            self.apply(&chat, &mut inner, outs);
        }
    }

    /// Freezes (`true`) or thaws the agent process of chat `id`, its whole
    /// process group, as the Mac goes to sleep and wakes (X73). False when
    /// it runs no process.
    pub fn freeze(&self, id: TerminalId, frozen: bool) -> bool {
        let Ok(chat) = self.get(id) else { return false };
        let mut inner = chat.inner.lock().unwrap();
        let Some(pid) = inner.pid.and_then(|p| i32::try_from(p).ok()) else {
            return false;
        };
        let sig = if frozen { libc::SIGSTOP } else { libc::SIGCONT };
        // The agent runs in a process group of its own (`process_group(0)`).
        let sent = unsafe { libc::kill(-pid, sig) == 0 };
        if sent {
            inner.frozen = frozen;
        }
        sent
    }

    /// As the Mac goes to sleep (X73): every agent that starts from now on
    /// starts frozen, until [`Self::release`].
    pub fn hold(&self) {
        self.held.lock().unwrap().get_or_insert_with(Vec::new);
    }

    /// As the Mac wakes (X73): agents start as usual again. Gives the chats
    /// whose agent started frozen meanwhile, for the caller to thaw.
    pub fn release(&self) -> Vec<TerminalId> {
        self.held.lock().unwrap().take().unwrap_or_default()
    }

    /// Stops the agent process; `remove` also forgets the conversation.
    pub fn stop(&self, id: TerminalId, remove: bool) {
        let Ok(chat) = self.get(id) else { return };
        // Looked at before taking the chat's lock, which other calls wait on.
        let table = crate::process::table();
        {
            let mut inner = chat.inner.lock().unwrap();
            // Archived and not yet saved: its tab closing drops nothing.
            if inner.keep_in.is_some() {
                return;
            }
            if let Some(stopping) = Self::detach_agent(&mut inner, &table) {
                self.end_later(stopping);
            }
            if remove {
                self.drop_chat(id, &mut inner);
            } else {
                self.settle(&chat, &mut inner, "Stopped");
                self.save(&chat, &mut inner);
            }
        }
    }

    /// Forgets chat `id`, whose lock the caller holds, and its file.
    fn drop_chat(&self, id: TerminalId, inner: &mut Inner) {
        inner.gone = true;
        self.chats.lock().unwrap().remove(&id);
        let _ = std::fs::remove_file(self.file(id));
        if let Some(path) = inner.came_from.take() {
            let _ = std::fs::remove_file(path);
        }
    }

    /// [`Self::stop`] of chat `id`, removed, returning once its agent and
    /// what it started are gone (SIGTERM, then SIGKILL after
    /// [`crate::process::TERM_GRACE`]): for a caller that deletes the folder
    /// the agent ran in next.
    pub async fn stop_until_gone(&self, id: TerminalId) {
        let Ok(chat) = self.get(id) else { return };
        let table = crate::process::table();
        let ended = {
            let mut inner = chat.inner.lock().unwrap();
            // Ended as every stop is, so a shutdown waits for it too and a
            // caller that goes away mid-wait does not cut it short.
            let ended = Self::detach_agent(&mut inner, &table).map(|stopping| self.end_later(stopping));
            if inner.keep_in.is_none() {
                self.drop_chat(id, &mut inner);
            }
            ended
        };
        if let Some(ended) = ended {
            let _ = ended.await;
        }
    }

    /// Persists every chat (before a restart or upgrade), trying again those
    /// that fail; says which are still not saved.
    pub fn save_all(&self) -> Result<()> {
        let mut left: Vec<_> = self.chats.lock().unwrap().values().cloned().collect();
        for chat in &left {
            chat.inner.lock().unwrap().dirty = true;
        }
        for attempt in 1..=SAVE_TRIES {
            left.retain(|chat| !self.save(chat, &mut chat.inner.lock().unwrap()));
            if left.is_empty() {
                return Ok(());
            }
            if attempt < SAVE_TRIES {
                std::thread::sleep(SAVE_AGAIN_AFTER);
            }
        }
        left.sort_by_key(|c| c.id);
        let mut why = String::new();
        for chat in &left {
            why = chat.inner.lock().unwrap().unsaved.clone().unwrap_or_default();
            tracing::error!(chat = chat.id, "chat still not saved after {SAVE_TRIES} tries: {why}");
        }
        let ids: Vec<_> = left.iter().map(|c| c.id.to_string()).collect();
        bail!("cannot save chat {}: {why}", ids.join(", "))
    }

    /// Writes the chats whose last save is still due: nothing else saves one
    /// that has gone idle.
    fn save_due(&self) {
        let chats: Vec<_> = self.chats.lock().unwrap().values().cloned().collect();
        for chat in chats {
            let mut inner = chat.inner.lock().unwrap();
            // Stopping: the files may be the next daemon's by now.
            if self.stopping.load(std::sync::atomic::Ordering::SeqCst) {
                return;
            }
            self.save(&chat, &mut inner);
        }
    }

    /// Stops all agents (daemon shutdown); conversations stay on disk.
    /// The agents and what they started get SIGTERM, and those still running
    /// 3 s later SIGKILL, before this returns: the daemon exits next, and a
    /// timer would die with it (X79).
    pub async fn shutdown(&self) {
        // First, so an agent cannot start between the look and the wait.
        self.stopping.store(true, std::sync::atomic::Ordering::SeqCst);
        if self.handed_over.load(std::sync::atomic::Ordering::SeqCst) {
            // Only what changed since the handoff's save: writing the rest
            // again could replace what the new daemon has written since.
            self.save_changed();
        } else {
            // What cannot be saved is in the log; the daemon stops all the same.
            let _ = self.save_all();
        }
        self.end_agents().await;
    }

    /// [`Self::shutdown`] for a handoff to a new daemon, which reads the
    /// chats from disk: refused, with nothing stopped, while one cannot be
    /// saved.
    pub async fn shutdown_if_saved(&self) -> Result<()> {
        self.stopping.store(true, std::sync::atomic::Ordering::SeqCst);
        if let Err(e) = self.save_all() {
            self.resume();
            return Err(e);
        }
        self.handed_over.store(true, std::sync::atomic::Ordering::SeqCst);
        self.end_agents().await;
        Ok(())
    }

    fn save_changed(&self) {
        let chats: Vec<_> = self.chats.lock().unwrap().values().cloned().collect();
        for chat in chats {
            self.save(&chat, &mut chat.inner.lock().unwrap());
        }
    }

    async fn end_agents(&self) {
        let chats: Vec<_> = self.chats.lock().unwrap().values().cloned().collect();
        let table = crate::process::table();
        for c in chats {
            if let Some(stopping) = Self::detach_agent(&mut c.inner.lock().unwrap(), &table) {
                self.end_later(stopping);
            }
        }
        // Agents stopped or exited a moment ago are still being ended too.
        let ending = std::mem::take(&mut *self.ending.lock().unwrap());
        for e in ending {
            let _ = e.await;
        }
    }

    /// Undoes [`Self::shutdown`] for a daemon that goes on serving, as after
    /// a live upgrade that failed: agents start again (X79).
    pub fn resume(&self) {
        self.stopping.store(false, std::sync::atomic::Ordering::SeqCst);
        self.handed_over.store(false, std::sync::atomic::Ordering::SeqCst);
    }

    /// Brings back saved conversations after a daemon start. Agents are not
    /// started until the next message, which resumes them.
    pub fn restore(&self) -> usize {
        let Ok(entries) = std::fs::read_dir(&self.dir) else { return 0 };
        let mut n = 0;
        for e in entries.flatten() {
            let path = e.path();
            if path.extension().is_none_or(|x| x != "json") {
                continue;
            }
            if self.load(&path).is_some() {
                n += 1;
            }
        }
        n
    }

    /// Brings back the saved chat at `path`, under the chats' folder, and
    /// says its id: as after a daemon start, its agent starts with the next
    /// message.
    fn load(&self, path: &Path) -> Option<TerminalId> {
        let Some(saved) = std::fs::read(&path).ok().and_then(|b| serde_json::from_slice::<Saved>(&b).ok()) else {
            tracing::warn!("unreadable chat {}", path.display());
            return None;
        };
        let mut state = saved.state;
        // A daemon from before `has_plan` saved none.
        state.has_plan = super::has_plan(&state.items);
        let mut interrupted = false;
        let mut kept = Vec::new();
        if matches!(state.status.as_str(), "working" | "blocked") {
            // The main agent's questions and plans wait for their answer,
            // which the resumed agent gets as a message. Tool permissions
            // are asked again when the agent continues.
            state.pending.retain(|p| p.agent.is_none() && KEPT_TOOLS.contains(&p.tool.as_str()));
            kept = state.pending.iter().map(|p| p.id.clone()).collect();
            state.status = if kept.is_empty() { "idle" } else { "blocked" }.into();
            state.turn_started_at = None;
            interrupted = kept.is_empty();
        }
        super::stop_subagents(&mut state);
        let pending = state.pending.clone();
        for it in &mut state.items {
            it.partial = false;
            if let Some(t) = it.tool.as_mut()
                && t.status == "running"
                && !pending.iter().any(|p| asks_for(p, t))
            {
                t.status = "error".into();
            }
        }
        let held: Vec<String> = saved.held.into_iter().filter(|h| state.queued.iter().any(|q| q.id == *h)).collect();
        let mut info = saved.info;
        info.pid = None;
        info.agent_state = agent_state(&state.status);
        // Keeps its id unless a live terminal (e.g. adopted) took it.
        let info = self.terms.register_chat(info);
        let chat = Arc::new(Chat {
            id: info.id,
            inner: Mutex::new(Inner {
                info,
                cfg: saved.cfg,
                env: saved.env,
                state,
                adapter: None,
                stdin: None,
                pid: None,
                family: Default::default(),
                generation: 0,
                restart: false,
                kept,
                held,
                preface: saved.preface,
                told: saved.told,
                answer_again: None,
                stderr: Vec::new(),
                saved_at: Instant::now(),
                dirty: true,
                unsaved: None,
                keep_in: None,
                came_from: None,
                gone: false,
                active_at: now_ms(),
                started_at: 0,
                frozen: false,
                profile: None,
                waits: false,
            }),
        });
        self.chats.lock().unwrap().insert(chat.id, chat.clone());
        let mut inner = chat.inner.lock().unwrap();
        if interrupted {
            let id = super::local_id("system");
            upsert(&mut inner.state, item(id, "system", "Interrupted by a daemon restart"));
        }
        undeliver(&mut inner);
        // In a daemon started at system start, it waits for login (X113).
        if self.waiting_for_login() {
            mark_waiting(&mut inner);
        }
        // A file kept elsewhere (X86), or under an id another chat took
        // meanwhile, goes once the chat is saved under its id now.
        inner.came_from = (path != self.file(chat.id)).then(|| path.to_path_buf());
        self.save(&chat, &mut inner);
        Some(chat.id)
    }

    /// The folder of archived session `session`'s kept chats (X86); none
    /// for an id that could name another folder.
    fn archived_dir(&self, session: &str) -> Option<PathBuf> {
        let plain = !session.is_empty() && session.chars().all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_');
        plain.then(|| self.dir.join("archived").join(session))
    }

    /// The chats archived to the folder `to` that still wait to be saved.
    fn waiting_to_move(&self, to: &Path) -> Vec<Arc<Chat>> {
        let mut chats: Vec<Arc<Chat>> = self.chats.lock().unwrap().values().cloned().collect();
        chats.retain(|c| c.inner.lock().unwrap().keep_in.as_deref() == Some(to));
        chats
    }

    /// Keeps chat `id` of session `session`, which is being archived (X86):
    /// its agent stops and its transcript moves out of the live chats, so a
    /// daemon start does not bring it back. Closing its tab next leaves it.
    pub fn archive(&self, id: TerminalId, session: &str) {
        let (Ok(chat), Some(to)) = (self.get(id), self.archived_dir(session)) else { return };
        let table = crate::process::table();
        {
            let mut inner = chat.inner.lock().unwrap();
            if let Some(stopping) = Self::detach_agent(&mut inner, &table) {
                self.end_later(stopping);
            }
            self.settle(&chat, &mut inner, "Stopped");
            inner.dirty = true;
            // Moved once saved: now, or when a later save gets through.
            inner.keep_in = Some(to);
            self.save(&chat, &mut inner);
        }
    }

    /// Moves chat `id`'s saved file to the archive folder `to`, and forgets
    /// the chat.
    fn move_to_archive(&self, id: TerminalId, to: &Path) {
        self.chats.lock().unwrap().remove(&id);
        // A folder kept over several daemons may have a chat of this id.
        let free = |to: &Path| (1..).map(|n| to.join(if n == 1 { format!("{id}.json") } else { format!("{id}-{n}.json") })).find(|p| !p.exists()).expect("a free name");
        let moved = crate::paths::ensure_private_dir(to).and_then(|_| Ok(std::fs::rename(self.file(id), free(to))?));
        if let Err(e) = moved {
            tracing::warn!(chat = id, "keeping an archived chat failed: {e:#}");
        }
    }

    /// The saved chats in `dir`, oldest tab first.
    fn saved_in(dir: &Path) -> Vec<(PathBuf, Saved)> {
        let Ok(entries) = std::fs::read_dir(dir) else { return Vec::new() };
        let mut all: Vec<_> = entries
            .flatten()
            .map(|e| e.path())
            .filter(|p| p.extension().is_some_and(|x| x == "json"))
            .filter_map(|p| Some((p.clone(), serde_json::from_slice::<Saved>(&std::fs::read(&p).ok()?).ok()?)))
            .collect();
        all.sort_by_key(|(_, s)| s.info.id);
        all
    }

    /// Archived session `session`'s kept chats, oldest tab first (X86).
    pub fn archived(&self, session: &str) -> Vec<ArchivedChat> {
        let Some(dir) = self.archived_dir(session) else { return Vec::new() };
        Self::saved_in(&dir)
            .into_iter()
            .map(|(_, s)| ArchivedChat { id: s.info.id, title: s.info.title, agent: s.cfg.agent, items: s.state.items, left_out: 0 })
            .collect()
    }

    /// The names under which chats are kept that start with `prefix`.
    pub fn archived_names(&self, prefix: &str) -> Vec<String> {
        let Ok(entries) = std::fs::read_dir(self.dir.join("archived")) else { return Vec::new() };
        let mut names: Vec<String> = entries.flatten().filter_map(|e| e.file_name().into_string().ok()).filter(|n| n.starts_with(prefix)).collect();
        names.sort();
        names
    }

    /// Brings back session `session`'s kept chats as it is restored (X86),
    /// and says their ids, oldest tab first.
    pub fn unarchive(&self, session: &str) -> Vec<TerminalId> {
        let Some(dir) = self.archived_dir(session) else { return Vec::new() };
        let mut back = Vec::new();
        // The kept files that are older copies of the chats not yet moved.
        let mut older = Vec::new();
        // One that still waits to be saved never left: it gets its tab back.
        for chat in self.waiting_to_move(&dir) {
            let mut inner = chat.inner.lock().unwrap();
            // Moved meanwhile: loaded below.
            if inner.keep_in.as_ref() != Some(&dir) {
                continue;
            }
            inner.keep_in = None;
            older.extend(inner.came_from.clone());
            inner.info.agent_state = agent_state(&inner.state.status);
            if self.terms.get(chat.id).is_none() {
                self.terms.register_chat(inner.info.clone());
            }
            back.push((chat.id, chat.id));
        }
        // Loaded where it was kept, never moved over a live chat's file:
        // its id may have been taken since, ids starting again with each
        // daemon.
        for (path, saved) in Self::saved_in(&dir) {
            if !older.contains(&path) {
                back.extend(self.load(&path).map(|id| (saved.info.id, id)));
            }
        }
        let _ = std::fs::remove_dir(&dir);
        back.sort_by_key(|(was, _)| *was);
        back.into_iter().map(|(_, id)| id).collect()
    }

    /// Deletes session `session`'s kept chats, as it is removed (X86).
    pub fn forget_archived(&self, session: &str) {
        let Some(dir) = self.archived_dir(session) else { return };
        // One still waiting to be saved would bring the folder back.
        for chat in self.waiting_to_move(&dir) {
            let mut inner = chat.inner.lock().unwrap();
            if inner.keep_in.as_ref() == Some(&dir) {
                self.drop_chat(chat.id, &mut inner);
            }
        }
        let _ = std::fs::remove_dir_all(dir);
    }

    fn file(&self, id: TerminalId) -> PathBuf {
        self.dir.join(format!("{id}.json"))
    }

    /// Writes `chat` to its file when it changed. True once nothing is left
    /// to write; a failed write stays due, for [`Self::save_due`] to try.
    fn save(&self, chat: &Chat, inner: &mut Inner) -> bool {
        if inner.gone || !inner.dirty {
            return true;
        }
        inner.saved_at = Instant::now();
        if let Some(t) = self.terms.get(chat.id) {
            inner.info = t.info();
        }
        let saved = Saved { info: inner.info.clone(), cfg: inner.cfg.clone(), env: inner.env.clone(), state: inner.state.clone(), held: inner.held.clone(), preface: inner.preface.clone(), told: inner.told.clone() };
        let write = || -> Result<()> {
            crate::paths::ensure_private_dir(&self.dir)?;
            let tmp = self.dir.join(format!(".{}.tmp", chat.id));
            std::fs::write(&tmp, serde_json::to_vec(&saved)?)?;
            std::fs::rename(&tmp, self.file(chat.id))?;
            Ok(())
        };
        if let Err(e) = write() {
            let why = format!("{e:#}");
            // Said once per failure, not at every try.
            if inner.unsaved.is_none() {
                tracing::warn!(chat = chat.id, "saving chat failed: {why}");
            }
            inner.unsaved = Some(why);
            return false;
        }
        inner.dirty = false;
        if let Some(path) = inner.came_from.take() {
            let _ = std::fs::remove_file(path);
        }
        if inner.unsaved.take().is_some() {
            tracing::info!(chat = chat.id, "saved the chat after all");
        }
        if let Some(to) = inner.keep_in.take() {
            inner.gone = true;
            self.move_to_archive(chat.id, &to);
        }
        true
    }

    /// Ends `stopping` in the background; `shutdown` waits for it. The
    /// receiver resolves once it has ended, for a caller that waits too.
    fn end_later(&self, stopping: crate::process::Stopping) -> tokio::sync::oneshot::Receiver<()> {
        self.dying.lock().unwrap().processes.extend(stopping.agent.into_iter().chain(stopping.family.members()));
        let (gone, when_gone) = tokio::sync::oneshot::channel();
        let mut ending = self.ending.lock().unwrap();
        ending.retain(|e| !e.is_finished());
        ending.push(tokio::spawn(async move {
            stopping.end().await;
            let _ = gone.send(());
        }));
        when_gone
    }

    /// Detaches the agent process from `inner`, with everything it started,
    /// including processes in a group of their own (X79), for the caller to
    /// end with [`crate::process::Stopping::end`]. With no agent running, what an earlier one
    /// left (kept through a restart that failed to start) is detached too.
    fn detach_agent(inner: &mut Inner, table: &crate::process::Table) -> Option<crate::process::Stopping> {
        inner.generation += 1;
        inner.stdin = None;
        inner.adapter = None;
        inner.frozen = false;
        let mut family = std::mem::take(&mut inner.family);
        let pid = inner.pid.take();
        // Children started since the last look count too.
        if let Some(pid) = pid {
            family.note(table, pid);
        }
        if pid.is_none() && family.is_empty() {
            return None;
        }
        // As `table` saw it: a pid freed since is never taken for the agent.
        let agent = pid.and_then(|p| table.get(p)).map(|p| p.started());
        Some(crate::process::Stopping { group: pid.and_then(crate::process::target), agent, family })
    }

    /// Ends the agent of `inner`, its process group, and keeps with the chat
    /// what it left running, for the next agent to take on: a restart for
    /// new settings (X79) and resting (X84). The agent stays recorded until
    /// it is gone, so a crash meanwhile leaves it to the next daemon.
    fn end_agent_only(&self, inner: &mut Inner, table: &crate::process::Table) {
        // As `table` saw it: a pid freed since is never taken for the agent.
        let agent = inner.pid.and_then(|pid| table.get(pid)).map(|p| p.started());
        if let Some(mut stopping) = Self::detach_agent(inner, table) {
            let left_running = std::mem::take(&mut stopping.family);
            self.dying.lock().unwrap().processes.extend(agent);
            self.end_later(stopping);
            inner.family.adopt(left_running);
        }
    }

    /// Whether the running agent of a chat may rest (X84): it has been idle
    /// long enough, is not frozen (X73), and nothing in the chat waits for
    /// it or for the user.
    fn may_rest(&self, inner: &Inner) -> bool {
        let st = &inner.state;
        !inner.frozen
            && !super::at_work(st)
            && inner.kept.is_empty()
            && now_ms().saturating_sub(inner.active_at) >= self.rest_after.load(std::sync::atomic::Ordering::SeqCst)
    }

    /// Whether the last turn of a chat failed on its login (X33) in the
    /// agent running now, and nothing waits for it. Claude keeps the login
    /// it read when it started, so a sign-in since cannot help it: it stops,
    /// and the next message starts one that reads the login as it is then.
    /// An agent started after the failure, such as for the MCP list (X143),
    /// runs on.
    fn login_failed(&self, inner: &Inner) -> bool {
        let st = &inner.state;
        !inner.frozen
            && !super::at_work(st)
            && inner.kept.is_empty()
            && st.items.iter().rev().find(|i| i.kind != "system").is_some_and(|i| i.kind == "error" && i.cause.as_deref() == Some("authentication_failed") && i.ts >= inner.started_at)
    }

    /// Stops the agent of a chat whose login failed: its conversation stays,
    /// for the next message to resume.
    fn end_after_failed_login(&self, chat: &Chat, inner: &mut Inner, table: &crate::process::Table) {
        self.end_agent_only(inner, table);
        self.terms.update_info(chat.id, |i| i.pid = None);
        self.save(chat, inner);
    }

    /// Agents rest once idle for `after` (X84): tests shorten the day.
    #[cfg(test)]
    pub(crate) fn set_rest_after(&self, after: Duration) {
        self.rest_after.store(after.as_millis() as u64, std::sync::atomic::Ordering::SeqCst);
    }

    /// Stops an idle agent (X84). Its conversation stays, for the next
    /// message to resume, and what it left running stays with the chat, as
    /// on a restart for new settings (X79).
    fn rest(&self, chat: &Chat, inner: &mut Inner, table: &crate::process::Table) {
        self.end_agent_only(inner, table);
        self.terms.update_info(chat.id, |i| i.pid = None);
        let o = upsert(&mut inner.state, item(super::local_id("system"), "system", "Resting after a day without messages; the next message wakes it"));
        self.apply(chat, inner, vec![o]);
        self.save(chat, inner);
    }

    /// Keeps in `path`, every few seconds while it changes, what agents and
    /// terminals run, for the next daemon to end if this one crashes (X79).
    /// `inherited` is what the daemon before recorded, being ended after a
    /// crash: it stays recorded until it is gone.
    pub fn record_leftovers(&self, path: PathBuf, inherited: crate::leftovers::Leftovers) {
        let mut dying = self.dying.lock().unwrap();
        dying.processes.extend(inherited.processes);
        dying.sessions.extend(inherited.sessions);
        drop(dying);
        *self.leftovers.lock().unwrap() = Some((path, None));
        self.watch_families();
    }

    /// Writes what runs now to the leftovers file, when recording and changed.
    fn record(&self, mut processes: Vec<crate::process::Started>) {
        let Some(path) = self.leftovers.lock().unwrap().as_ref().map(|(path, _)| path.clone()) else { return };
        // A shell that exited may leave jobs in its session: it stays, with
        // the start time it had, until its tab closes.
        let mut sessions = self.terms.session_leaders();
        {
            let mut dying = self.dying.lock().unwrap();
            dying.processes.retain(crate::process::Started::running);
            dying.sessions.retain(|s| crate::pty::session_has_members(s.pid));
            processes.extend(dying.processes.iter().copied());
            sessions.extend(dying.sessions.iter().copied());
        }
        processes.sort_unstable();
        processes.dedup();
        sessions.sort_unstable();
        sessions.dedup();
        let now = crate::leftovers::Leftovers::of(processes, sessions);
        if self.leftovers.lock().unwrap().as_ref().is_some_and(|(_, last)| last.as_ref() == Some(&now)) {
            return;
        }
        match crate::leftovers::save(&path, &now) {
            Ok(()) => {
                if let Some((_, last)) = self.leftovers.lock().unwrap().as_mut() {
                    *last = Some(now);
                }
            }
            Err(e) => tracing::warn!("cannot record running processes in {}: {e}", path.display()),
        }
    }

    /// The chat agents of session `session`, each with what it started,
    /// noted again from `table` (X83).
    pub fn session_agents(&self, session: &str, table: &crate::process::Table) -> Vec<crate::session_processes::Agent> {
        let mut chats: Vec<_> = self.chats.lock().unwrap().values().cloned().collect();
        chats.sort_by_key(|c| c.id);
        chats
            .iter()
            .filter_map(|c| {
                let mut inner = c.inner.lock().unwrap();
                if inner.info.session_id.as_deref() != Some(session) {
                    return None;
                }
                if let Some(pid) = inner.pid {
                    inner.family.note(table, pid);
                }
                Some(crate::session_processes::Agent { id: c.id, title: inner.info.title.clone(), pid: inner.pid, family: inner.family.members().collect() })
            })
            .collect()
    }

    /// Notes, every 2 s while any agent runs, the processes each one started:
    /// once an agent exits they belong to launchd (init on Linux), and nothing
    /// links them to it any more (X79). One look at the process table, off the
    /// runtime's threads, serves every agent.
    fn watch_families(&self) {
        use std::sync::atomic::Ordering;
        if self.watching.swap(true, Ordering::SeqCst) {
            return;
        }
        let me = self.me.clone();
        tokio::spawn(async move {
            loop {
                tokio::time::sleep(LOOK_EVERY).await;
                let Some(mgr) = me.upgrade() else { return };
                let chats: Vec<_> = mgr.chats.lock().unwrap().values().cloned().collect();
                let mut processes = Vec::new();
                if chats.iter().any(|c| c.inner.lock().unwrap().pid.is_some()) {
                    let Ok(table) = tokio::task::spawn_blocking(crate::process::table).await else { continue };
                    for c in &chats {
                        let mut inner = c.inner.lock().unwrap();
                        let Some(pid) = inner.pid else { continue };
                        inner.family.note(&table, pid);
                        if mgr.login_failed(&inner) {
                            mgr.end_after_failed_login(c, &mut inner, &table);
                            continue;
                        }
                        if mgr.may_rest(&inner) {
                            mgr.rest(c, &mut inner, &table);
                            continue;
                        }
                        processes.extend(table.get(pid).map(|p| p.started()));
                        processes.extend(inner.family.members());
                    }
                }
                // What a resting agent left running is the chat's until it
                // ends, and recorded as long (X84).
                for c in &chats {
                    let mut inner = c.inner.lock().unwrap();
                    if inner.pid.is_none() && inner.family.signal(None) {
                        processes.extend(inner.family.members());
                    }
                }
                mgr.record(processes);
                mgr.save_due();
            }
        });
    }

    /// After stopping the process ourselves: its exit handler is skipped
    /// (stale generation), so a running turn is closed here.
    fn settle(&self, chat: &Chat, inner: &mut Inner, note: &str) {
        if super::stop_subagents(&mut inner.state) {
            self.apply(chat, inner, vec![Out::State]);
        }
        if !matches!(inner.state.status.as_str(), "working" | "blocked") {
            return;
        }
        inner.state.status = "idle".into();
        inner.state.pending.clear();
        inner.kept.clear();
        inner.state.turn_started_at = None;
        let mut outs = Vec::new();
        for it in inner.state.items.iter_mut().filter(|i| i.partial || i.tool.as_ref().is_some_and(|t| t.status == "running")) {
            it.partial = false;
            if let Some(t) = it.tool.as_mut()
                && t.status == "running"
            {
                t.status = "error".into();
            }
            outs.push(Out::Item(Box::new(it.clone())));
        }
        outs.push(upsert(&mut inner.state, item(super::local_id("system"), "system", note)));
        outs.extend(undeliver(inner));
        outs.push(Out::State);
        self.apply(chat, inner, outs);
    }

    fn fail(&self, chat: &Chat, inner: &mut Inner, message: &str) {
        let id = super::local_id("error");
        let o = upsert(&mut inner.state, item(id, "error", message));
        inner.state.status = "error".into();
        inner.state.turn_started_at = None;
        inner.state.pending.clear();
        inner.kept.clear();
        self.apply(chat, inner, vec![o, Out::State]);
    }

    pub fn set_session_env(&self, f: SessionEnv) {
        let _ = self.session_env.set(f);
    }

    pub fn set_policy(&self, f: ChatPolicy) {
        let _ = self.policy.set(f);
    }

    /// The chat's agent starts again with its next message (X142).
    pub fn restart_next(&self, id: TerminalId) {
        if let Ok(chat) = self.get(id) {
            chat.inner.lock().unwrap().restart = true;
        }
    }

    /// How the session's agents start: its Claude profile and environment.
    fn launch(&self, inner: &Inner) -> SessionLaunch {
        self.launch_for(inner.info.session_id.as_deref(), inner.cfg.workspace.as_deref())
    }

    /// How a chat of `session`, or of no session in `workspace`'s profile, starts.
    fn launch_for(&self, session: Option<&str>, workspace: Option<&str>) -> SessionLaunch {
        match (session, workspace, self.session_env.get()) {
            (Some(s), _, Some(f)) => f(s),
            (None, Some(w), Some(f)) => f(&format!("{WORKSPACE_KEY}{w}")),
            _ => SessionLaunch::default(),
        }
    }

    /// The host's Claude in Chrome switch (X103), read from `claude.toml`
    /// beside the chats folder at each call.
    fn host_wants_chrome(&self) -> bool {
        self.dir.parent().is_some_and(crate::claude_settings::chrome_in)
    }

    /// The environment an agent of `chat` runs in.
    fn agent_env(&self, chat: TerminalId, inner: &Inner, launch: BTreeMap<String, String>) -> BTreeMap<String, String> {
        let mut env = self.terms.base_env().clone();
        env.insert("MOONLET_TERMINAL_ID".into(), chat.to_string());
        env.insert("MOONLET_SOCK".into(), self.terms.socket().display().to_string());
        if let Some(s) = &inner.info.session_id {
            env.insert("MOONLET_SESSION".into(), s.clone());
        }
        env.extend(inner.env.clone());
        env.extend(launch);
        // A teammate's chat (X142) loads no `CLAUDE.md` from the folders it
        // was given: every teammate writes its team's wiki, one of them.
        if env.contains_key(crate::team::TOKEN_ENV) {
            env.remove(crate::team::ADDED_DIRS_CLAUDE_MD);
        }
        env
    }

    /// The environment a chat in `workspace` gets, with its Claude
    /// profile folder (`None` for the default one).
    fn profile_env(&self, workspace: Option<&str>) -> (BTreeMap<String, String>, Option<String>) {
        let launch = match (workspace, self.session_env.get()) {
            (Some(w), Some(f)) => f(&format!("{WORKSPACE_KEY}{w}")),
            _ => SessionLaunch::default(),
        };
        let mut env = self.terms.base_env().clone();
        env.extend(launch.env);
        let profile = env.get(crate::profiles::CONFIG_DIR_VAR).cloned();
        (env, profile)
    }

    /// Starts a Claude in the profile's home folder only to answer
    /// `initialize`, and keeps both its models (X105) and its slash
    /// commands (X111) for the profile.
    async fn ask_profile(&self, env: &BTreeMap<String, String>, profile: Option<String>) {
        let reply = probe(env, &probe_home(env), serde_json::json!({"subtype": "initialize"})).await.ok();
        let models = reply.as_ref().map(super::claude::models).unwrap_or_default();
        let commands = reply.as_ref().map(super::claude::commands).unwrap_or_default();
        if models.is_empty() {
            self.models_failed.lock().unwrap().insert(profile.clone(), Instant::now());
        } else {
            self.models.lock().unwrap().insert(profile.clone(), models);
        }
        self.commands.lock().unwrap().insert(profile, (Instant::now(), commands));
    }

    /// The models Claude Code offers in `workspace`'s Claude profile (X105),
    /// as a chat in that profile last reported them, else from a Claude
    /// started only to answer `initialize`. Empty when it cannot say.
    pub async fn claude_models(&self, workspace: Option<&str>) -> Vec<ClaudeModel> {
        let (env, profile) = self.profile_env(workspace);
        let known = || -> Option<Vec<ClaudeModel>> {
            if let Some(m) = self.models.lock().unwrap().get(&profile) {
                return Some(m.clone());
            }
            let failed = self.models_failed.lock().unwrap().get(&profile).is_some_and(|at| at.elapsed() < PROBE_RETRY);
            failed.then(Vec::new)
        };
        if let Some(m) = known() {
            return m;
        }
        // An ask made while another Claude answers gets that answer.
        let _one = self.probing.lock().await;
        if known().is_none() {
            self.ask_profile(&env, profile.clone()).await;
        }
        known().unwrap_or_default()
    }

    /// The usage limits of `workspace`'s Claude profile (X115), from a
    /// Claude started only to answer `get_usage`; `None` when it cannot say.
    /// `refresh` asks again unless the answer held is seconds old.
    pub async fn claude_usage(&self, workspace: Option<&str>, refresh: bool) -> Option<ClaudeUsage> {
        let (env, profile) = self.profile_env(workspace);
        let fresh = if refresh { USAGE_REFRESH } else { USAGE_FRESH };
        let known = || {
            let held = self.usage.lock().unwrap();
            held.get(&profile).filter(|(at, _)| at.elapsed() < fresh).map(|(_, u)| u.clone())
        };
        if let Some(u) = known() {
            return u;
        }
        // An ask made while another Claude answers gets that answer.
        let _one = self.usage_probing.lock().await;
        if let Some(u) = known() {
            return u;
        }
        let reply = probe(&env, &probe_home(&env), serde_json::json!({"subtype": "get_usage"})).await.ok();
        let u = reply.and_then(|r| super::claude::usage(&r, crate::paths::now_ms()));
        self.usage.lock().unwrap().insert(profile, (Instant::now(), u.clone()));
        u
    }

    /// The slash commands Claude Code would offer in the project folder
    /// `root`, in `workspace`'s Claude profile (X111): the profile's, from
    /// a Claude started outside the project only to answer `initialize`,
    /// then the project's own, read from its folder, so nothing of the
    /// project (its hooks, its MCP servers) runs before a session does.
    pub async fn claude_commands(&self, workspace: Option<&str>, root: &Path) -> Vec<String> {
        let (env, profile) = self.profile_env(workspace);
        // An empty answer is asked again sooner, as for the models.
        let known = || {
            let held = self.commands.lock().unwrap();
            let (at, c) = held.get(&profile)?;
            (at.elapsed() < if c.is_empty() { PROBE_RETRY } else { COMMANDS_FRESH }).then(|| c.clone())
        };
        let mine = match known() {
            Some(c) => c,
            None => {
                let _one = self.probing.lock().await;
                if known().is_none() {
                    self.ask_profile(&env, profile.clone()).await;
                }
                known().unwrap_or_default()
            }
        };
        // The project's files are read off the async threads.
        let folder = root.to_path_buf();
        let own = tokio::task::spawn_blocking(move || super::claude::project_commands(&folder)).await.unwrap_or_default();
        let mut all = mine;
        all.extend(own.into_iter().filter(|c| !all.contains(c)).collect::<Vec<_>>());
        all
    }

    /// Answers a side question from the chat's conversation in a separate,
    /// tool-less Claude, leaving the chat as it is (X49).
    pub async fn aside(&self, id: TerminalId, question: &str) -> Result<AsideAnswer> {
        let chat = self.get(id)?;
        let (program, args, cwd, env) = {
            let inner = chat.inner.lock().unwrap();
            if inner.cfg.agent != "claude" {
                bail!("Ask aside works with Claude only");
            }
            let session = inner.state.agent_session.clone().context("Claude has no conversation to ask about yet")?;
            let running = inner.state.items.iter().rev().filter_map(|i| i.tool.as_ref()).find(|t| t.status == "running").map(|t| t.summary.clone());
            // A conversation kept in another profile's folder cannot be resumed
            // until the next message carries it over (X33). A chat at work
            // stays in its profile, and so does an aside about it.
            let mut launch = self.launch(&inner);
            if self.profile_changed(&inner) {
                let now = launch.profile.unwrap_or_else(|| "the default Claude profile".into());
                bail!("This conversation is in another Claude profile: send Claude a message to switch to {now}.");
            }
            match &inner.cfg.config_dir {
                Some(dir) => launch.env.insert(crate::profiles::CONFIG_DIR_VAR.into(), dir.clone()),
                None => launch.env.remove(crate::profiles::CONFIG_DIR_VAR),
            };
            let args = super::claude::aside_args(&inner.cfg, &session, question, running.as_deref());
            let env = self.agent_env(id, &inner, launch.env);
            ("claude".to_string(), args, inner.cfg.cwd.clone(), env)
        };
        require_folder(&cwd)?;
        let exe = crate::paths::find_program(&program, &env).with_context(|| format!("{program} not found on PATH"))?;
        let run = tokio::process::Command::new(&exe).original_open_files().args(&args).current_dir(&cwd).env_clear().envs(&env).stdin(Stdio::null()).kill_on_drop(true).output();
        let out = tokio::time::timeout(ASIDE_TIMEOUT, run).await.map_err(|_| anyhow::anyhow!("The aside took too long."))?.context("failed to start claude")?;
        super::claude::aside_answer(&String::from_utf8_lossy(&out.stdout), &String::from_utf8_lossy(&out.stderr))
    }

    /// Puts chat `id`'s conversation in the profile its session uses now,
    /// when a switch left it in another one (X33): for a session that moves
    /// before its next message would carry it over (X73).
    pub fn carry_to_current_profile(&self, id: TerminalId) {
        let Ok(chat) = self.get(id) else { return };
        let inner = chat.inner.lock().unwrap();
        let Some(conversation) = inner.state.agent_session.clone().filter(|_| inner.cfg.agent == "claude") else { return };
        let config_dir = self.launch(&inner).env.get(crate::profiles::CONFIG_DIR_VAR).cloned();
        if config_dir != inner.cfg.config_dir {
            self.carry_conversation(&inner, config_dir.as_deref(), &conversation);
        }
    }

    /// Copies conversation `id` from the profile folder the chat last ran in
    /// to `config_dir`, the one it starts in now (X33). False when there was
    /// none to copy: what an earlier switch left there is out of date. A
    /// link is not followed, as elsewhere transcripts are moved.
    fn carry_conversation(&self, inner: &Inner, config_dir: Option<&str>, id: &str) -> bool {
        let project = crate::transcript::project_folder(Path::new(&inner.cfg.cwd));
        let folder = |dir: Option<&str>| crate::profiles::claude_folder(dir, self.terms.base_env()).join("projects").join(&project);
        let (here, there) = (folder(inner.cfg.config_dir.as_deref()), folder(config_dir));
        let file = format!("{id}.jsonl");
        if !std::fs::symlink_metadata(here.join(&file)).is_ok_and(|m| m.is_file()) {
            return false;
        }
        if let Err(e) = crate::transcript::copy_transcript(&here, &there, id) {
            tracing::warn!("cannot copy a conversation to its new Claude profile: {e:#}");
            return false;
        }
        there.join(file).is_file()
    }

    fn spawn(&self, chat: &Arc<Chat>, inner: &mut Inner) -> Result<()> {
        if self.stopping.load(std::sync::atomic::Ordering::SeqCst) {
            bail!("the daemon is stopping");
        }
        if self.waiting_for_login() {
            bail!("{WAITS_FOR_LOGIN}");
        }
        if inner.waits {
            bail!("{WAITS_FOR_HOME}");
        }
        // A teammate's chat runs by its teammate's rules as they are now,
        // never by those saved with it; when they cannot be built, not at all.
        match self.policy.get().and_then(|p| p(chat.id)) {
            Some(Ok(launch)) => {
                check_mode(Some(&launch.mode))?;
                take_launch(inner, launch)?;
            }
            Some(Err(e)) if e.is::<NoLongerKnown>() => bail!("{e}"),
            Some(Err(e)) => {
                tracing::warn!(chat = %chat.id, "a teammate's chat cannot get its rules: {e:#}");
                bail!("this teammate's chat needs restarting");
            }
            None => {}
        }
        let adapter = adapter_for(&inner.cfg.agent).context("unknown agent")?;
        let launch = self.launch(inner);
        // A Claude conversation lives in its profile's folder (X33): after
        // the workspace switched profiles, it is copied to the new one, or a
        // new one starts when it cannot be. Other agents keep their history
        // elsewhere.
        let config_dir = launch.env.get(crate::profiles::CONFIG_DIR_VAR).cloned();
        if inner.cfg.agent == "claude"
            && inner.cfg.config_dir != config_dir
            && let Some(id) = inner.state.agent_session.clone()
        {
            let now = launch.profile.clone().unwrap_or_else(|| "the default Claude profile".into());
            let note = if self.carry_conversation(inner, config_dir.as_deref(), &id) {
                format!("This workspace now uses {now}: the conversation goes on there")
            } else {
                inner.state.agent_session = None;
                format!("Started a new conversation: this workspace now uses {now}")
            };
            let o = upsert(&mut inner.state, item(super::local_id("system"), "system", note));
            self.apply(chat, inner, vec![o]);
        }
        inner.cfg.config_dir = config_dir;
        inner.cfg.chrome = self.host_wants_chrome();
        let mut cfg = inner.cfg.clone();
        cfg.resume = inner.state.agent_session.clone();
        let (program, args) = adapter.command(&cfg);
        let env = self.agent_env(chat.id, inner, launch.env);
        inner.profile = env.get(crate::profiles::CONFIG_DIR_VAR).cloned();
        require_folder(&cfg.cwd)?;
        let exe = crate::paths::find_program(&program, &env).with_context(|| format!("{program} not found on PATH"))?;
        let mut child = tokio::process::Command::new(&exe)
            .original_open_files()
            .args(&args)
            .current_dir(&cfg.cwd)
            .env_clear()
            .envs(&env)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .process_group(0)
            .spawn()
            .with_context(|| format!("failed to start {program}"))?;
        inner.generation += 1;
        let generation = inner.generation;
        inner.pid = child.id();
        inner.active_at = now_ms();
        inner.started_at = inner.active_at;
        inner.frozen = false;
        let agent = inner.pid;
        self.watch_families();
        if let Some(held) = self.held.lock().unwrap().as_mut()
            && let Some(pid) = inner.pid.and_then(|p| i32::try_from(p).ok())
        {
            // While the Mac sleeps (X73): frozen before it reads a line.
            inner.frozen = unsafe { libc::kill(-pid, libc::SIGSTOP) == 0 };
            held.push(chat.id);
        }
        inner.stderr.clear();
        let (tx, mut rx) = mpsc::unbounded_channel::<String>();
        inner.stdin = Some(tx);

        let mut stdin = child.stdin.take().context("no stdin")?;
        tokio::spawn(async move {
            while let Some(line) = rx.recv().await {
                if stdin.write_all(line.as_bytes()).await.is_err() || stdin.write_all(b"\n").await.is_err() || stdin.flush().await.is_err() {
                    break;
                }
            }
        });
        let stdout = child.stdout.take().context("no stdout")?;
        let stderr = child.stderr.take().context("no stderr")?;
        let me = self.me.clone();
        let c = chat.clone();
        tokio::spawn(async move {
            let mut lines = BufReader::new(stderr).lines();
            while let Ok(Some(l)) = lines.next_line().await {
                let mut inner = c.inner.lock().unwrap();
                if inner.generation != generation {
                    return;
                }
                inner.stderr.push(super::strip_ansi(&l));
                if inner.stderr.len() > 20 {
                    inner.stderr.remove(0);
                }
            }
        });
        let c = chat.clone();
        tokio::spawn(async move {
            let mut lines = BufReader::with_capacity(1 << 16, stdout).lines();
            // Whether to keep reading: the manager and this agent are still current.
            let keep_reading = |line: String| -> bool {
                let Some(mgr) = me.upgrade() else { return false };
                let mut inner = c.inner.lock().unwrap();
                if inner.generation != generation {
                    return false;
                }
                let Inner { adapter, state, .. } = &mut *inner;
                let Some(a) = adapter.as_mut() else { return false };
                let outs = a.on_line(&line, state);
                // Anything the agent says: it is not idle (X84).
                inner.active_at = now_ms();
                mgr.apply(&c, &mut inner, outs);
                true
            };
            // Once the agent is reaped its pid is free: it no longer counts as
            // running, and what it left running ends with it (X79).
            let reaped = || {
                let Some(mgr) = me.upgrade() else { return };
                let mut inner = c.inner.lock().unwrap();
                if inner.generation != generation {
                    return;
                }
                inner.pid = None;
                let family = std::mem::take(&mut inner.family);
                // Its process group keeps the agent's id while members remain.
                let group = agent.and_then(crate::process::target);
                mgr.end_later(crate::process::Stopping { group, agent: None, family });
            };
            let status = loop {
                tokio::select! {
                    line = lines.next_line() => match line {
                        Ok(Some(line)) => {
                            // A turn's end: what the agent started during it is
                            // noted before the turn shows as done (X79).
                            if line.contains(r#""type":"result""#)
                                && let Some(pid) = agent
                                && let Ok(table) = tokio::task::spawn_blocking(crate::process::table).await
                            {
                                let mut inner = c.inner.lock().unwrap();
                                if inner.generation == generation {
                                    inner.family.note(&table, pid);
                                }
                            }
                            if !keep_reading(line) {
                                // Stopped by the daemon, which ends it: reap it.
                                let _ = child.wait().await;
                                return;
                            }
                        }
                        _ => {
                            let status = child.wait().await.ok();
                            reaped();
                            break status;
                        }
                    },
                    // A process the agent left running may hold its stdout
                    // open, so its end never comes: the exit counts (X79).
                    status = child.wait() => {
                        reaped();
                        // What the agent wrote before it exited is in the pipe
                        // or the reader's buffer already, and `timeout_at`
                        // takes a line that is ready before it looks at the
                        // deadline: all of it is read, however long that takes.
                        // Only waiting for more stops half a second after the
                        // exit, so a process left running cannot hold it back.
                        let deadline = tokio::time::Instant::now() + Duration::from_millis(500);
                        while let Ok(Ok(Some(line))) = tokio::time::timeout_at(deadline, lines.next_line()).await {
                            if !keep_reading(line) {
                                return;
                            }
                        }
                        break status.ok();
                    }
                }
            };
            let Some(mgr) = me.upgrade() else { return };
            let mut inner = c.inner.lock().unwrap();
            if inner.generation != generation {
                return;
            }
            inner.stdin = None;
            inner.adapter = None;
            // Subagents die with the agent process (X42).
            if super::stop_subagents(&mut inner.state) {
                mgr.apply(&c, &mut inner, vec![Out::State]);
            }
            let busy = matches!(inner.state.status.as_str(), "working" | "blocked");
            if busy || !status.is_some_and(|s| s.success()) {
                let tail = inner.stderr.iter().rev().take(5).rev().cloned().collect::<Vec<_>>().join("\n");
                let code = status.and_then(|s| s.code()).map(|c| format!(" (code {c})")).unwrap_or_default();
                let msg = if tail.is_empty() { format!("The agent exited{code}.") } else { format!("The agent exited{code}:\n{tail}") };
                mgr.fail(&c, &mut inner, &msg);
            }
            let mut outs = undeliver(&mut inner);
            if !outs.is_empty() {
                outs.push(Out::State);
                mgr.apply(&c, &mut inner, outs);
            }
            mgr.save(&c, &mut inner);
        });

        inner.adapter = Some(adapter);
        let Inner { adapter, state, .. } = &mut *inner;
        let outs = adapter.as_mut().unwrap().start(&cfg, state);
        self.apply(chat, inner, outs);
        self.terms.update_info(chat.id, |i| i.pid = inner.pid);
        Ok(())
    }

    /// Keeps every plan a session's chat proposes in `plans` (X114).
    pub fn keep_plans(&self, plans: Arc<crate::artifact::Plans>) {
        let _ = self.plans.set(plans);
    }

    /// Gives chat `id`'s Claude folder `path` to read but never change
    /// (X114): `--add-dir`, and `--settings` denying Edit and Write in it,
    /// from its next message.
    pub fn refer_dir(&self, id: TerminalId, path: &str) -> Result<()> {
        // By its real path: Claude matches its rules against that (X64).
        let real = std::fs::canonicalize(check_dir(path)?)?.display().to_string();
        let chat = self.get(id)?;
        let mut inner = chat.inner.lock().unwrap();
        if inner.cfg.add_dirs.contains(&real) {
            return Ok(());
        }
        give_read_only(&mut inner, &real)?;
        inner.cfg.refer_dirs.push(real);
        inner.restart = true;
        self.apply(&chat, &mut inner, vec![Out::State]);
        Ok(())
    }

    /// Tells every chat of `session` `line` before its next message (X114).
    /// Returns how many chats it went to.
    pub fn tell_session(&self, session: &str, line: &str) -> usize {
        let chats: Vec<Arc<Chat>> = self.chats.lock().unwrap().values().cloned().collect();
        let mut told = 0;
        for chat in chats {
            let mut inner = chat.inner.lock().unwrap();
            if inner.info.session_id.as_deref() == Some(session) {
                self.tell(&chat, &mut inner, line);
                told += 1;
            }
        }
        told
    }

    /// Tells chat `id` `line` before its next message, once (X114): a chat
    /// with no session hears of the artifacts it refers to by itself.
    pub fn tell_chat(&self, id: TerminalId, line: &str) -> Result<()> {
        let chat = self.get(id)?;
        let mut inner = chat.inner.lock().unwrap();
        self.tell(&chat, &mut inner, line);
        Ok(())
    }

    /// Adds `line` to what the chat is told before its next message, once.
    fn tell(&self, chat: &Chat, inner: &mut Inner, line: &str) {
        if inner.told.iter().any(|l| l == line) {
            return;
        }
        inner.told.push(line.to_string());
        inner.dirty = true;
        self.save(chat, inner);
    }

    /// Tells the chats of `session` whose plan artifact is `key` `line`,
    /// before their next message (X114). Returns how many were told.
    pub fn tell_plan(&self, session: &str, key: &str, line: &str) -> usize {
        let chats: Vec<Arc<Chat>> = self.chats.lock().unwrap().values().cloned().collect();
        let mut told = 0;
        for chat in chats {
            let mut inner = chat.inner.lock().unwrap();
            if inner.info.session_id.as_deref() != Some(session) {
                continue;
            }
            let conversation = inner.state.agent_session.clone();
            let proposed = inner.state.items.iter().filter_map(|i| i.tool.as_ref()).any(|t| {
                t.name == "ExitPlanMode" && crate::artifact::plan_key(t.input["planFilePath"].as_str(), conversation.as_deref()).as_deref() == Some(key)
            });
            if !proposed {
                continue;
            }
            // An older edit's line of the same plan gives way to this one.
            let dir = line.rfind('/').map_or(line, |i| &line[..=i]).to_string();
            inner.told.retain(|l| !l.starts_with(&dir));
            self.tell(&chat, &mut inner, line);
            told += 1;
        }
        told
    }

    /// Records `status` (`approved` or `denied`) as the answer to the plan
    /// in `input`, which the chat's running `ExitPlanMode` call proposed.
    fn answer_plan(&self, inner: &Inner, input: &serde_json::Value, status: &str) {
        let Some(item) = inner.state.items.iter().rev().find(|i| i.tool.as_ref().is_some_and(|t| t.name == "ExitPlanMode" && t.input["plan"] == input["plan"])) else {
            return;
        };
        let mut answered = item.clone();
        if let Some(t) = answered.tool.as_mut() {
            t.status = status.to_string();
        }
        self.keep_plan(inner, &answered);
    }

    /// Keeps `item` as a version of its chat's plan artifact, or its answer,
    /// when it is a plan a session's chat proposed (X114).
    fn keep_plan(&self, inner: &Inner, item: &moonlet_proto::types::ChatItem) {
        let Some(plans) = self.plans.get() else { return };
        let Some(tool) = item.tool.as_ref().filter(|t| t.name == "ExitPlanMode" && !item.partial) else { return };
        let (Some(text), Some(session)) = (tool.input["plan"].as_str(), inner.info.session_id.as_deref()) else { return };
        // Without a plan file or a conversation there is nothing to key it by.
        let Some(key) = crate::artifact::plan_key(tool.input["planFilePath"].as_str(), inner.state.agent_session.as_deref()) else { return };
        let proposal = crate::artifact::Proposal { session, key: &key, chat_title: &inner.info.title, item: &item.id, text, status: &tool.status, at: item.ts };
        match plans.record(&proposal) {
            Ok(Some(id)) => self.terms.emit(Message::event(methods::EV_ARTIFACT_CHANGED, serde_json::json!({ "id": id }))),
            Ok(None) => {}
            Err(e) => tracing::warn!(session, "keeping a plan failed: {e:#}"),
        }
    }

    /// Carries out an adapter's requests: stdin writes, client events,
    /// agent state and persistence.
    fn apply(&self, chat: &Chat, inner: &mut Inner, outs: Vec<Out>) {
        let mut state_changed = false;
        // What the chat shows is its activity, as a PTY's output is; a new
        // model or mode alone is not.
        if outs.iter().any(|o| matches!(o, Out::Item(_))) {
            self.terms.touch(chat.id);
        }
        for o in outs {
            match o {
                Out::Write(line) => {
                    if let Some(tx) = &inner.stdin {
                        let _ = tx.send(line);
                    }
                }
                Out::Item(item) => {
                    if !item.partial {
                        inner.dirty = true;
                    }
                    self.keep_plan(inner, &item);
                    // Items are never taken out, so a plan, once there, stays.
                    if !inner.state.has_plan && super::has_plan(std::slice::from_ref(&*item)) {
                        inner.state.has_plan = true;
                        state_changed = true;
                    }
                    self.terms.emit(Message::event(methods::EV_CHAT_ITEM, ChatItemEvent { id: chat.id, item: *item }));
                }
                Out::State => state_changed = true,
                // A chat's Claude refreshes its profile's models (X105).
                Out::Models if !inner.state.models.is_empty() => {
                    self.models.lock().unwrap().insert(inner.profile.clone(), inner.state.models.clone());
                }
                Out::Models => {}
            }
        }
        if state_changed {
            inner.dirty = true;
            // The mode Claude reports is the one the next start uses (X20).
            if inner.cfg.agent == "claude" && inner.state.mode.is_some() {
                inner.cfg.mode = inner.state.mode.clone();
            }
            // An ask is kept before anyone hears of it: a daemon stopped
            // right after the app was shown a question still has it when it
            // starts. Saved again below, with what the terminal reports.
            if inner.state.status == "blocked" {
                self.save(chat, inner);
                inner.dirty = true;
            }
            // Items travel as `chat.item`; the state event leaves them out.
            let items = std::mem::take(&mut inner.state.items);
            self.terms.emit(Message::event(methods::EV_CHAT_STATE, ChatStateEvent { id: chat.id, state: inner.state.clone() }));
            inner.state.items = items;
            let st = &inner.state;
            let message = match st.pending.first() {
                Some(a) => Some(format!("{} {}", a.tool, a.summary).trim().to_string()),
                None => st.items.iter().rev().find(|i| i.kind == "error").filter(|_| st.status == "error").map(|i| i.text.lines().next().unwrap_or("").to_string()),
            };
            let running = st.subagents.iter().filter(|a| a.status == "running").count() as u32;
            // The turn is not done while its background subagents run, so it alerts once at the end (X47).
            let state = agent_state(super::shown_status(st));
            let _ = self.terms.report(chat.id, state, StateSource::Hook, message, inner.cfg.agent.clone().into());
            // Tests: a pause once the app was told the agent asks, as a
            // daemon killed at that moment would leave it.
            if inner.state.status == "blocked"
                && let Some(ms) = std::env::var("MOONLET_TEST_CHAT_ASKED_PAUSE_MS").ok().and_then(|v| v.parse().ok())
            {
                std::thread::sleep(Duration::from_millis(ms));
            }
            if self.terms.get(chat.id).is_some_and(|t| t.info().subagents != running) {
                self.terms.update_info(chat.id, |i| i.subagents = running);
            }
        }
        // Its turn over, the agent of one that waits for a home stops (X127).
        if state_changed && inner.waits && inner.stdin.is_some() && !super::busy(&inner.state) && !inner.state.subagents.iter().any(|a| a.status == "running") {
            self.end_agent_only(inner, &crate::process::table());
            undeliver(inner);
            self.terms.update_info(chat.id, |i| i.pid = None);
        }
        if inner.dirty && (state_changed || inner.saved_at.elapsed() > Duration::from_secs(2)) {
            self.save(chat, inner);
        }
        if state_changed {
            self.answer_if_asked_again(chat, inner);
        }
    }
}

/// Whether `a` asks what `b` asked: the same tool with the same input.
fn same_ask(a: &PermissionAsk, b: &PermissionAsk) -> bool {
    a.agent.is_none() && a.tool == b.tool && a.input == b.input
}

/// The chats directory under a moonlet home.
pub fn chats_dir(home: &Path) -> PathBuf {
    home.join("chats")
}

/// An agent runs in its session's folder: a removed worktree is named as
/// such, not as an agent that failed to start.
fn require_folder(cwd: &str) -> Result<()> {
    if !Path::new(cwd).is_dir() {
        bail!("This session's folder no longer exists: {cwd}");
    }
    Ok(())
}

/// Where a probe Claude starts: the profile's home, else `/`, so no
/// project's files are read.
fn probe_home(env: &BTreeMap<String, String>) -> PathBuf {
    env.get("HOME").map(PathBuf::from).filter(|h| h.is_dir()).unwrap_or_else(|| PathBuf::from("/"))
}

/// Starts `claude` in `cwd` only to send it one control `request`, such as
/// `initialize` (X105, X111) or `get_usage` (X115), and gives its answer.
/// No message is sent, so no conversation is made.
async fn probe(env: &BTreeMap<String, String>, cwd: &Path, request: serde_json::Value) -> Result<serde_json::Value> {
    let exe = crate::paths::find_program("claude", env).context("claude not found on PATH")?;
    let mut child = tokio::process::Command::new(&exe)
        .original_open_files()
        .args(["-p", "--input-format", "stream-json", "--output-format", "stream-json", "--verbose"])
        .current_dir(cwd)
        .env_clear()
        .envs(env)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .process_group(0)
        .kill_on_drop(true)
        .spawn()
        .context("failed to start claude")?;
    // What it started too, such as MCP servers, ends with it, on every way out.
    struct Group(Option<i32>);
    impl Drop for Group {
        fn drop(&mut self) {
            if let Some(pid) = self.0 {
                unsafe { libc::kill(-pid, libc::SIGKILL) };
            }
        }
    }
    let group = Group(child.id().and_then(|p| i32::try_from(p).ok()));
    let ask = serde_json::json!({"type": "control_request", "request_id": "probe-1", "request": request});
    let mut stdin = child.stdin.take().context("no stdin")?;
    stdin.write_all(format!("{ask}\n").as_bytes()).await?;
    stdin.flush().await?;
    let mut lines = BufReader::new(child.stdout.take().context("no stdout")?).lines();
    let answer = async {
        while let Some(line) = lines.next_line().await? {
            let Ok(v) = serde_json::from_str::<serde_json::Value>(&line) else { continue };
            let r = &v["response"];
            if v["type"] == "control_response" && r["request_id"] == "probe-1" {
                return Ok(r["response"].clone());
            }
        }
        bail!("claude ended without answering")
    };
    let reply = tokio::time::timeout(PROBE_TIMEOUT, answer).await.unwrap_or_else(|_| Err(anyhow::anyhow!("claude did not answer in time")));
    drop(stdin);
    // The group goes before Claude is reaped, while its id is still the group's.
    drop(group);
    let _ = child.kill().await;
    reply
}


/// A chat's mode, folders and settings from `launch` (X127, X142).
fn take_launch(inner: &mut Inner, launch: crate::design::agent::Launch) -> Result<()> {
    inner.cfg.mode = Some(launch.mode.clone());
    inner.state.mode = Some(launch.mode);
    inner.cfg.add_dirs = launch.add_dirs.clone();
    inner.state.add_dirs = launch.add_dirs;
    inner.cfg.settings = Some(launch.settings);
    // The rules know nothing of the artifacts the chat refers to (X114).
    for dir in inner.cfg.refer_dirs.clone() {
        give_read_only(inner, &dir)?;
    }
    Ok(())
}

/// Gives a chat's Claude folder `real`, a real path, to read but never
/// change (X114): `--add-dir`, and settings denying Edit and Write in it.
/// The settings come first, so the folder is never given without them.
fn give_read_only(inner: &mut Inner, real: &str) -> Result<()> {
    let mut settings: serde_json::Value = inner.cfg.settings.as_deref().and_then(|s| serde_json::from_str(s).ok()).unwrap_or_else(|| serde_json::json!({}));
    let deny = settings
        .as_object_mut()
        .context("chat settings are not an object")?
        .entry("permissions")
        .or_insert_with(|| serde_json::json!({}))
        .as_object_mut()
        .context("chat permissions are not an object")?
        .entry("deny")
        .or_insert_with(|| serde_json::json!([]))
        .as_array_mut()
        .context("chat deny rules are not a list")?;
    for rule in [format!("Edit(/{real}/**)"), format!("Write(/{real}/**)")] {
        if !deny.iter().any(|r| r.as_str() == Some(&rule)) {
            deny.push(rule.into());
        }
    }
    inner.cfg.settings = Some(settings.to_string());
    for dirs in [&mut inner.cfg.add_dirs, &mut inner.state.add_dirs] {
        if !dirs.iter().any(|d| d == real) {
            dirs.push(real.to_string());
        }
    }
    Ok(())
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use std::os::unix::fs::PermissionsExt;

    /// A stand-in for `claude` that speaks just enough stream-json.
    /// Each start appends its arguments to `claude-args` in the working
    /// directory, and its `CLAUDE_CONFIG_DIR` (X33) to `claude-env`.
    const FAKE_CLAUDE: &str = r#"#!/bin/sh
echo "$*" >> claude-args
echo "${CLAUDE_CONFIG_DIR:-default}" >> claude-env
case "$*" in
  *--fork-session*'fail slowly'*) sleep 1; echo 'overloaded' >&2; exit 1 ;;
  *--fork-session*'answer slowly'*) sleep 1; echo '{"type":"result","subtype":"success","is_error":false,"result":"Port 4000.","duration_ms":1200,"total_cost_usd":0.0015}'; exit 0 ;;
  *--fork-session*) echo '{"type":"result","subtype":"success","is_error":false,"result":"Port 4000.","duration_ms":1200,"total_cost_usd":0.0015}'; exit 0 ;;
esac
while IFS= read -r line; do
  # Every message it is sent, in order (X73).
  case "$line" in *'"type":"user"'*) printf '%s\n' "$line" >> claude-user ;; esac
  case "$line" in
    *'"subtype":"initialize"'*) echo '{"type":"system","subtype":"init","session_id":"sess-1","model":"fake","slash_commands":["clear"]}' ;;
    *'"subtype":"mcp_status"'*)
      id=$(printf '%s' "$line" | sed 's/.*"request_id":"\([^"]*\)".*/\1/')
      echo '{"type":"control_response","response":{"subtype":"success","request_id":"'"$id"'","response":{"mcpServers":[{"name":"linear","status":"needs-auth","config":{"type":"http","url":"https://mcp.linear.app/mcp"},"scope":"user","tools":[]}]}}}' ;;
    *'"subtype":"cancel_async_message"'*)
      id=$(printf '%s' "$line" | sed 's/.*"message_uuid":"\([^"]*\)".*/\1/')
      echo '{"type":"command_lifecycle","command_uuid":"'"$id"'","state":"cancelled"}' ;;
    *'run a command'*)
      echo '{"type":"control_request","request_id":"b1","request":{"subtype":"can_use_tool","tool_name":"Bash","tool_use_id":"t1","input":{"command":"npm test"}}}' ;;
    *'propose a plan'*)
      echo '{"type":"assistant","message":{"id":"m2","content":[{"type":"tool_use","id":"t2","name":"ExitPlanMode","input":{"plan":"Add a theme"}}]}}'
      echo '{"type":"control_request","request_id":"p1","request":{"subtype":"can_use_tool","tool_name":"ExitPlanMode","tool_use_id":"t2","input":{"plan":"Add a theme"}}}' ;;
    *'propose it again'*)
      echo '{"type":"assistant","message":{"id":"m4","content":[{"type":"tool_use","id":"t4","name":"ExitPlanMode","input":{"plan":"Add a theme"}}]}}'
      echo '{"type":"control_request","request_id":"p2","request":{"subtype":"can_use_tool","tool_name":"ExitPlanMode","tool_use_id":"t4","input":{"plan":"Add a theme"}}}' ;;
    *'agent asks'*)
      echo '{"type":"system","subtype":"task_started","task_id":"a1","tool_use_id":"toolu_1","description":"Pick colours","subagent_type":"general-purpose","is_backgrounded":true,"prompt":"Ask for colours."}'
      echo '{"type":"control_request","request_id":"q2","request":{"subtype":"can_use_tool","tool_name":"AskUserQuestion","tool_use_id":"t5","agent_id":"a1","input":{"questions":[{"question":"Which colours?","header":"Colours","multiSelect":false,"options":[{"label":"GitHub","description":"Green and purple"}]}]}}}' ;;
    *'ask me'*)
      echo '{"type":"assistant","message":{"id":"m3","content":[{"type":"tool_use","id":"t3","name":"AskUserQuestion","input":{"questions":[{"question":"Which size?","header":"Size","multiSelect":false,"options":[{"label":"Large","description":"Roomy"},{"label":"Small","description":"Compact"}]},{"question":"Which colours?","header":"Colours","multiSelect":false,"options":[{"label":"GitHub","description":"Green and purple"},{"label":"Mono","description":"Greys"}]}]}}]}}'
      echo '{"type":"control_request","request_id":"q1","request":{"subtype":"can_use_tool","tool_name":"AskUserQuestion","tool_use_id":"t3","input":{"questions":[{"question":"Which size?","header":"Size","multiSelect":false,"options":[{"label":"Large","description":"Roomy"},{"label":"Small","description":"Compact"}]},{"question":"Which colours?","header":"Colours","multiSelect":false,"options":[{"label":"GitHub","description":"Green and purple"},{"label":"Mono","description":"Greys"}]}]}}}' ;;
    *'"mode":"auto"'*)
      echo '{"type":"system","subtype":"status","status":null,"permissionMode":"auto"}'
      echo '{"type":"result","subtype":"success","is_error":false,"usage":{}}' ;;
    *'run a long command'*)
      echo '{"type":"assistant","message":{"id":"m5","content":[{"type":"tool_use","id":"t6","name":"Bash","input":{"command":"pnpm stack:check"}}]}}' ;;
    *'queue this'*) ;;
    *'end the turn'*)
      echo '{"type":"result","subtype":"success","is_error":false,"usage":{}}' ;;
    *'ignore sigterm'*)
      # From now on only SIGKILL ends this agent, which outlives its stdin.
      trap '' TERM; stubborn=1
      echo '{"type":"result","subtype":"success","is_error":false,"usage":{}}' ;;
    *'crash now'*) exit 3 ;;
    *'sign me out'*)
      # Claude Code's answer when its login has expired (captured, 2.1.296).
      echo '{"type":"assistant","message":{"id":"cbeac51b-6451-489c-a86a-c94885f14004","model":"<synthetic>","role":"assistant","stop_reason":"stop_sequence","type":"message","content":[{"type":"text","text":"Not logged in · Please run /login"}]},"parent_tool_use_id":null,"session_id":"sess-1","error":"authentication_failed","is_api_error_message":true}'
      echo '{"type":"result","subtype":"success","is_error":true,"result":"Not logged in · Please run /login","stop_reason":"stop_sequence","terminal_reason":"api_error","total_cost_usd":0,"usage":{"input_tokens":0,"output_tokens":0}}' ;;
    *'write a long reply and exit'*)
      # A reply that takes a while to read, all written before the agent
      # exits: a long text, then many changes of mode, each saved with it.
      text=$(head -c 100000 /dev/zero | tr '\0' a)
      echo '{"type":"assistant","message":{"id":"m7","content":[{"type":"text","text":"'"$text"'"}]}}'
      i=0
      while [ $i -lt 500 ]; do
        echo '{"type":"system","subtype":"status","permissionMode":"plan"}'
        echo '{"type":"system","subtype":"status","permissionMode":"auto"}'
        i=$((i+1))
      done
      echo '{"type":"assistant","message":{"id":"m8","content":[{"type":"text","text":"The end."}]}}'
      echo '{"type":"result","subtype":"success","is_error":false,"usage":{}}'
      exit 0 ;;
    *'ignore stops'*)
      # The agent itself ignores SIGTERM and its input closing (X79).
      trap '' TERM; echo $$ > agent.pid
      echo '{"type":"result","subtype":"success","is_error":false,"usage":{}}'
      exec sleep 60 ;;
    *'start a server'*)
      # A background command in a process group of its own that ignores
      # SIGHUP and SIGTERM, like a dev server a Bash tool left running (X79).
      set -m; (trap '' HUP TERM; exec sleep 60) & echo $! > server.pid; set +m
      echo '{"type":"result","subtype":"success","is_error":false,"usage":{}}' ;;
    *'start a chatty server'*)
      # As above, but it keeps writing to the agent's output (X79).
      set -m; (trap '' HUP TERM; while :; do echo noise; sleep 0.05; done) & echo $! > server.pid; set +m
      echo '{"type":"result","subtype":"success","is_error":false,"usage":{}}' ;;
    *'"send_now":true'*)
      uuid=$(printf '%s' "$line" | sed 's/.*"message_uuid":"\([^"]*\)".*/\1/')
      echo '{"type":"result","subtype":"error_during_execution","is_error":true,"usage":{}}'
      echo '{"type":"command_lifecycle","command_uuid":"'"$uuid"'","state":"started"}'
      echo '{"type":"assistant","message":{"id":"m6","content":[{"type":"text","text":"Port 4000."}]}}'
      echo '{"type":"result","subtype":"success","is_error":false,"usage":{}}' ;;
    *'launch an agent'*)
      echo '{"type":"system","subtype":"task_started","task_id":"a1","tool_use_id":"toolu_1","description":"List files","subagent_type":"general-purpose","is_backgrounded":true,"prompt":"List the files."}'
      echo '{"type":"result","subtype":"success","is_error":false,"usage":{}}' ;;
    *'"subtype":"stop_task"'*)
      echo '{"type":"system","subtype":"task_updated","task_id":"a1","patch":{"status":"killed","end_time":1791970412270}}'
      echo '{"type":"system","subtype":"task_notification","task_id":"a1","tool_use_id":"toolu_1","status":"stopped","summary":"List files"}' ;;
    *'approve the plan'*)
      echo '{"type":"system","subtype":"status","status":null,"permissionMode":"acceptEdits"}'
      echo '{"type":"result","subtype":"success","is_error":false,"usage":{}}' ;;
    *'"type":"user"'*)
      echo '{"type":"stream_event","event":{"type":"message_start","message":{"id":"m1"}}}'
      echo '{"type":"stream_event","event":{"type":"content_block_start","index":0,"content_block":{"type":"text"}}}'
      echo '{"type":"stream_event","event":{"type":"content_block_delta","index":0,"delta":{"type":"text_delta","text":"hel"}}}'
      echo '{"type":"assistant","message":{"id":"m1","content":[{"type":"text","text":"hello"}]}}'
      echo '{"type":"result","subtype":"success","is_error":false,"total_cost_usd":0.01,"usage":{"input_tokens":3,"output_tokens":2}}' ;;
  esac
done
[ -n "$stubborn" ] && exec sleep 60
"#;

    /// An environment whose PATH finds the fake `claude`, written under `dir`.
    pub(crate) fn fake_claude_env(dir: &Path) -> BTreeMap<String, String> {
        let bin = dir.join("bin");
        std::fs::create_dir_all(&bin).unwrap();
        let fake = bin.join("claude");
        std::fs::write(&fake, FAKE_CLAUDE).unwrap();
        std::fs::set_permissions(&fake, std::fs::Permissions::from_mode(0o755)).unwrap();
        BTreeMap::from([("PATH".to_string(), format!("{}:/usr/bin:/bin", bin.display()))])
    }

    async fn setup() -> (tempfile::TempDir, Arc<TerminalManager>, Arc<ChatManager>) {
        let dir = tempfile::tempdir().unwrap();
        let env = fake_claude_env(dir.path());
        let terms = TerminalManager::new(dir.path().join("sock"), env);
        let chats = ChatManager::new(terms.clone(), dir.path().join("chats"));
        (dir, terms, chats)
    }

    async fn wait_for(chats: &ChatManager, id: TerminalId, f: impl Fn(&ChatState) -> bool) -> ChatState {
        for _ in 0..200 {
            let st = chats.state(id).unwrap();
            if f(&st) {
                return st;
            }
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
        panic!("timed out: {:?}", chats.state(id).unwrap());
    }

    /// Makes chat `id`'s saves fail, as running out of descriptors would,
    /// and leaves what is on the disk; removing the folder lets them through.
    fn block_saves(dir: &Path, id: TerminalId) -> PathBuf {
        let tmp = dir.join("chats").join(format!(".{id}.tmp"));
        std::fs::create_dir(&tmp).unwrap();
        tmp
    }

    /// Whether the file at `path` comes to hold `needle` within 6 s.
    async fn comes_to_hold(path: &Path, needle: &str) -> bool {
        for _ in 0..300 {
            if std::fs::read_to_string(path).is_ok_and(|t| t.contains(needle)) {
                return true;
            }
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
        false
    }

    /// A chat that has answered "hello" while its saves fail, and what
    /// lets them through again.
    async fn answered_unsaved(dir: &Path, chats: &ChatManager) -> (TerminalId, PathBuf) {
        let id = chats.create(ChatCreate { cwd: dir.display().to_string(), agent: "claude".into(), ..Default::default() }).unwrap().id;
        wait_for(chats, id, |s| s.agent_session.is_some()).await;
        let blocked = block_saves(dir, id);
        chats.send(id, "hi", &[]).unwrap();
        wait_for(chats, id, |s| s.status == "done").await;
        (id, blocked)
    }

    #[tokio::test]
    async fn an_idle_chats_failed_save_is_tried_again_until_it_is_on_the_disk() {
        let (dir, _terms, chats) = setup().await;
        let (id, blocked) = answered_unsaved(dir.path(), &chats).await;
        let file = dir.path().join("chats").join(format!("{id}.json"));
        assert!(!std::fs::read_to_string(&file).unwrap().contains("hello"), "the save failed");
        std::fs::remove_dir(blocked).unwrap();
        assert!(comes_to_hold(&file, "hello").await, "nothing saved the idle chat again");
        chats.shutdown().await;
    }

    #[tokio::test]
    async fn archiving_a_chat_whose_save_fails_keeps_it_until_it_is_saved() {
        let (dir, terms, chats) = setup().await;
        let (id, blocked) = answered_unsaved(dir.path(), &chats).await;
        // As a session's archive does: the chat, then its tab.
        chats.archive(id, "s1");
        terms.kill(id, true).unwrap();
        let live = dir.path().join("chats").join(format!("{id}.json"));
        assert!(live.exists(), "the chat was dropped");
        assert!(chats.archived("s1").is_empty(), "a stale file was archived");

        std::fs::remove_dir(blocked).unwrap();
        let kept = dir.path().join("chats/archived/s1").join(format!("{id}.json"));
        assert!(comes_to_hold(&kept, "hello").await, "the chat was never archived");
        assert!(!live.exists());
        assert!(chats.archived("s1")[0].items.iter().any(|i| i.text == "hello"));
        chats.shutdown().await;
    }

    #[tokio::test]
    async fn restoring_a_session_brings_back_a_chat_still_waiting_to_be_saved() {
        let (dir, terms, chats) = setup().await;
        let (id, blocked) = answered_unsaved(dir.path(), &chats).await;
        chats.archive(id, "s1");
        terms.kill(id, true).unwrap();
        // A restore, or an archive that failed after its tabs had closed.
        assert_eq!(chats.unarchive("s1"), vec![id]);
        assert!(terms.get(id).is_some(), "its tab is not back");

        std::fs::remove_dir(blocked).unwrap();
        chats.save_all().unwrap();
        assert!(chats.state(id).is_ok_and(|s| s.items.iter().any(|i| i.text == "hello")), "the chat of a live session was archived");
        assert!(chats.archived("s1").is_empty());
        chats.shutdown().await;
    }

    #[tokio::test]
    async fn a_chat_restored_and_archived_again_while_unsaved_comes_back_once() {
        let (dir, terms, chats) = setup().await;
        let id = chats.create(ChatCreate { cwd: dir.path().display().to_string(), agent: "claude".into(), ..Default::default() }).unwrap().id;
        wait_for(&chats, id, |s| s.agent_session.is_some()).await;
        chats.archive(id, "s1");
        terms.kill(id, true).unwrap();
        let blocked = block_saves(dir.path(), id);
        assert_eq!(chats.unarchive("s1"), vec![id]);
        // Said since: the kept file, still there, is now the older copy.
        chats.send(id, "hi", &[]).unwrap();
        wait_for(&chats, id, |s| s.status == "done").await;
        chats.archive(id, "s1");
        terms.kill(id, true).unwrap();

        assert_eq!(chats.unarchive("s1"), vec![id]);
        assert_eq!(chats.summaries().len(), 1);
        assert!(chats.state(id).unwrap().items.iter().any(|i| i.text == "hello"), "the older copy replaced the chat");
        std::fs::remove_dir(blocked).unwrap();
        chats.save_all().unwrap();
        assert!(chats.archived("s1").is_empty(), "the older copy stayed behind");
        chats.shutdown().await;
    }

    #[tokio::test]
    async fn a_removed_sessions_unsaved_chat_is_never_written_again() {
        let (dir, terms, chats) = setup().await;
        let (id, blocked) = answered_unsaved(dir.path(), &chats).await;
        chats.archive(id, "s1");
        terms.kill(id, true).unwrap();
        chats.forget_archived("s1");

        std::fs::remove_dir(blocked).unwrap();
        chats.save_all().unwrap();
        assert!(chats.archived("s1").is_empty(), "the removed session's chat is on the disk again");
        assert!(!dir.path().join("chats").join(format!("{id}.json")).exists());
        chats.shutdown().await;
    }

    /// Saving takes the list of chats while it holds a chat, so nothing may
    /// wait for a chat while it holds the list.
    #[tokio::test]
    async fn a_busy_chat_does_not_hold_up_the_others_while_waiting_chats_go_on() {
        let (dir, _terms, chats) = setup().await;
        let new = || chats.create(ChatCreate { cwd: dir.path().display().to_string(), agent: "claude".into(), ..Default::default() }).unwrap().id;
        let (busy, other) = (new(), new());
        wait_for(&chats, busy, |s| s.agent_session.is_some()).await;
        wait_for(&chats, other, |s| s.agent_session.is_some()).await;
        let chat = chats.get(busy).unwrap();
        let held = chat.inner.lock().unwrap();
        let going_on = std::thread::spawn({
            let chats = chats.clone();
            move || chats.start_waiting()
        });
        std::thread::sleep(Duration::from_millis(200));
        let (tx, rx) = std::sync::mpsc::channel();
        std::thread::spawn({
            let chats = chats.clone();
            move || tx.send(chats.state(other).is_ok())
        });
        let read = rx.recv_timeout(Duration::from_secs(5));
        drop(held);
        going_on.join().unwrap();
        assert_eq!(read, Ok(true), "the other chat could not be read");
        chats.shutdown().await;
    }

    #[tokio::test]
    async fn bringing_back_a_chat_that_cannot_be_saved_keeps_its_only_file() {
        use std::os::unix::fs::PermissionsExt;
        let (dir, terms, chats) = setup().await;
        let id = chats.create(ChatCreate { cwd: dir.path().display().to_string(), agent: "claude".into(), ..Default::default() }).unwrap().id;
        wait_for(&chats, id, |s| s.agent_session.is_some()).await;
        chats.send(id, "hi", &[]).unwrap();
        wait_for(&chats, id, |s| s.status == "done").await;
        chats.archive(id, "s1");
        terms.kill(id, true).unwrap();
        let kept = dir.path().join("chats/archived/s1").join(format!("{id}.json"));
        assert!(kept.exists());

        let mode = |m| std::fs::set_permissions(dir.path().join("chats"), std::fs::Permissions::from_mode(m)).unwrap();
        mode(0o500);
        let back = chats.unarchive("s1");
        mode(0o700);
        assert!(kept.exists(), "the only copy was removed");
        // Once it is saved as a live chat, the kept file goes.
        let live = dir.path().join("chats").join(format!("{}.json", back[0]));
        assert!(comes_to_hold(&live, "hello").await);
        assert!(!kept.exists());
        chats.shutdown().await;
    }

    #[tokio::test]
    async fn a_leftovers_record_that_failed_is_written_at_a_later_look() {
        let (dir, _terms, chats) = setup().await;
        let path = dir.path().join("d.leftovers.json");
        // A folder where the record goes: it cannot be written.
        std::fs::create_dir(&path).unwrap();
        chats.record_leftovers(path.clone(), Default::default());
        let id = chats.create(ChatCreate { cwd: dir.path().display().to_string(), agent: "claude".into(), ..Default::default() }).unwrap().id;
        chats.send(id, "hi", &[]).unwrap();
        wait_for(&chats, id, |s| s.status == "done").await;
        // At least one look has failed by now.
        tokio::time::sleep(LOOK_EVERY + Duration::from_millis(500)).await;
        std::fs::remove_dir(&path).unwrap();
        assert!(comes_to_hold(&path, "processes").await, "the record was never written");
        chats.shutdown().await;
    }

    #[tokio::test]
    async fn the_old_daemons_last_save_after_a_handoff_leaves_the_newer_chat() {
        let (dir, terms, old) = setup().await;
        let id = old.create(ChatCreate { cwd: dir.path().display().to_string(), agent: "claude".into(), ..Default::default() }).unwrap().id;
        wait_for(&old, id, |s| s.agent_session.is_some()).await;
        old.send(id, "hi", &[]).unwrap();
        wait_for(&old, id, |s| s.status == "done").await;
        // The handoff: the old daemon saves, and the new one takes the chats.
        old.shutdown_if_saved().await.unwrap();
        let terms2 = TerminalManager::new(dir.path().join("sock2"), terms.base_env().clone());
        let new = ChatManager::new(terms2, dir.path().join("chats"));
        assert_eq!(new.restore(), 1);
        new.send(id, "again", &[]).unwrap();
        wait_for(&new, id, |s| s.status == "done" && s.items.iter().any(|i| i.text == "again")).await;
        let file = dir.path().join("chats").join(format!("{id}.json"));
        assert!(comes_to_hold(&file, "again").await);

        // What the old daemon does as it stops serving.
        old.shutdown().await;
        assert!(std::fs::read_to_string(&file).unwrap().contains("again"), "the old daemon's save replaced the newer chat");
        new.shutdown().await;
    }

    /// X105: a fake `claude` that answers `initialize` with one model named
    /// after who asked (a chat or the models probe) and its profile.
    const MODELS_CLAUDE: &str = r#"#!/bin/sh
case "$*" in *--permission-prompt-tool*) who=Chat ;; *) who=Probe ;; esac
while IFS= read -r line; do
  case "$line" in
    *'"subtype":"initialize"'*)
      id=$(printf '%s' "$line" | sed 's/.*"request_id":"\([^"]*\)".*/\1/')
      printf '{"type":"control_response","response":{"subtype":"success","request_id":"%s","response":{"commands":[],"models":[{"value":"opus","displayName":"%s %s"}]}}}\n' "$id" "$who" "${CLAUDE_CONFIG_DIR:-default}" ;;
  esac
done
"#;

    /// X105: a chat's Claude gives its profile the models it lists, under the
    /// profile it really runs in, so the Composer needs no probe.
    #[tokio::test]
    async fn a_chats_claude_gives_its_profile_the_models_it_lists() {
        let (dir, _terms, chats) = setup().await;
        std::fs::write(dir.path().join("bin/claude"), MODELS_CLAUDE).unwrap();
        let cwd = dir.path().display().to_string();
        let label = |m: Vec<ClaudeModel>| m.into_iter().map(|m| m.label).collect::<Vec<_>>();

        let plain = chats.create(ChatCreate { cwd: cwd.clone(), agent: "claude".into(), ..Default::default() }).unwrap();
        wait_for(&chats, plain.id, |s| !s.models.is_empty()).await;
        assert_eq!(label(chats.claude_models(None).await), ["Chat default"]);

        // A chat started in another profile through its own environment
        // leaves the default profile's list as it is.
        let work = dir.path().join("work").display().to_string();
        let env = BTreeMap::from([(crate::profiles::CONFIG_DIR_VAR.to_string(), work.clone())]);
        let other = chats.create(ChatCreate { cwd, agent: "claude".into(), env, ..Default::default() }).unwrap();
        let st = wait_for(&chats, other.id, |s| !s.models.is_empty()).await;
        assert_eq!(label(st.models), [format!("Chat {work}")]);
        assert_eq!(label(chats.claude_models(None).await), ["Chat default"]);
    }

    #[tokio::test]
    async fn runs_a_turn_persists_and_restores() {
        let (dir, terms, chats) = setup().await;
        let info = chats
            .create(ChatCreate { cwd: dir.path().display().to_string(), agent: "claude".into(), name: "t".into(), ..Default::default() })
            .unwrap();
        assert!(info.chat);
        assert!(terms.list().iter().any(|t| t.id == info.id && t.chat));
        wait_for(&chats, info.id, |s| s.agent_session.is_some()).await;
        chats.send(info.id, "hi", &[]).unwrap();
        let st = wait_for(&chats, info.id, |s| s.status == "done").await;
        assert_eq!(st.items.iter().find(|i| i.kind == "assistant").unwrap().text, "hello");
        assert_eq!(terms.get(info.id).unwrap().info().agent_state, AgentState::Done);
        chats.save_all().unwrap();

        // A new daemon: same id, transcript back, agent not yet started.
        let terms2 = TerminalManager::new(dir.path().join("sock2"), terms.base_env().clone());
        let chats2 = ChatManager::new(terms2.clone(), dir.path().join("chats"));
        assert_eq!(chats2.restore(), 1);
        let st2 = chats2.state(info.id).unwrap();
        assert_eq!(st2.items.len(), st.items.len());
        assert_eq!(st2.agent_session.as_deref(), Some("sess-1"));
        assert!(terms2.get(info.id).unwrap().info().chat);
        assert_eq!(terms2.get(info.id).unwrap().info().agent_state, AgentState::Done);

        // The next message resumes the agent and keeps earlier messages intact.
        chats2.send(info.id, "again", &[]).unwrap();
        let st3 = wait_for(&chats2, info.id, |s| s.status == "done" && s.items.len() > st2.items.len()).await;
        let users: Vec<_> = st3.items.iter().filter(|i| i.kind == "user").map(|i| i.text.as_str()).collect();
        assert_eq!(users, ["hi", "again"]);
        chats2.shutdown().await;

        // Closing the tab forgets the conversation.
        terms.kill(info.id, true).unwrap();
        assert!(!chats.is_chat(info.id));
        assert!(!dir.path().join("chats").join(format!("{}.json", info.id)).exists());
    }

    /// A chat restored after its session's folder was removed (a deleted
    /// worktree) says so, instead of a bare "failed to start claude".
    #[tokio::test]
    async fn a_chat_whose_folder_is_gone_says_so() {
        let (dir, terms, chats) = setup().await;
        let folder = dir.path().join("wt");
        std::fs::create_dir(&folder).unwrap();
        let info = chats.create(ChatCreate { cwd: folder.display().to_string(), agent: "claude".into(), name: "t".into(), ..Default::default() }).unwrap();
        wait_for(&chats, info.id, |s| s.agent_session.is_some()).await;
        chats.shutdown().await;
        std::fs::remove_dir_all(&folder).unwrap();

        let terms2 = TerminalManager::new(dir.path().join("sock2"), terms.base_env().clone());
        let chats2 = ChatManager::new(terms2, dir.path().join("chats"));
        assert_eq!(chats2.restore(), 1);
        let err = chats2.send(info.id, "hi", &[]).unwrap_err();
        let expected = format!("This session's folder no longer exists: {}", folder.display());
        assert_eq!(format!("{err:#}"), expected);
        let st = chats2.state(info.id).unwrap();
        assert_eq!(st.items.iter().rev().find(|i| i.kind == "error").unwrap().text, expected);
        // Ask aside runs Claude in the same folder (X49).
        let err = chats2.aside(info.id, "which port?").await.unwrap_err();
        assert_eq!(format!("{err:#}"), expected);
    }

    /// X86: an archived session's chat leaves the live chats, its transcript
    /// kept: listed by the session's history, not brought back by a daemon
    /// start, back with its items when the session is restored.
    #[tokio::test]
    async fn an_archived_chat_is_kept_listed_and_restored_with_its_session() {
        let (dir, terms, chats) = setup().await;
        let info = chats
            .create(ChatCreate { cwd: dir.path().display().to_string(), agent: "claude".into(), name: "t".into(), title: Some("Claude".into()), session_id: Some("s-1".into()), ..Default::default() })
            .unwrap();
        wait_for(&chats, info.id, |s| s.agent_session.is_some()).await;
        chats.send(info.id, "hi", &[]).unwrap();
        wait_for(&chats, info.id, |s| s.status == "done").await;

        chats.archive(info.id, "s-1");
        terms.kill(info.id, true).unwrap();
        assert!(!chats.is_chat(info.id));
        assert!(terms.get(info.id).is_none());
        let kept = chats.archived("s-1");
        assert_eq!(kept.len(), 1);
        assert_eq!((kept[0].title.as_str(), kept[0].agent.as_str()), ("Claude", "claude"));
        let said: Vec<_> = kept[0].items.iter().map(|i| (i.kind.as_str(), i.text.as_str())).collect();
        assert!(said.contains(&("user", "hi")) && said.contains(&("assistant", "hello")), "{said:?}");
        assert!(chats.archived("s-2").is_empty());

        // A new daemon does not bring it back while its session is archived.
        let terms2 = TerminalManager::new(dir.path().join("sock2"), terms.base_env().clone());
        let chats2 = ChatManager::new(terms2.clone(), dir.path().join("chats"));
        assert_eq!(chats2.restore(), 0);

        // Restoring the session does, with its transcript.
        let back = chats2.unarchive("s-1");
        assert_eq!(back.len(), 1);
        let st = chats2.state(back[0]).unwrap();
        assert_eq!(st.items.iter().filter(|i| i.kind == "user").map(|i| i.text.as_str()).collect::<Vec<_>>(), ["hi"]);
        assert!(terms2.get(back[0]).unwrap().info().chat);
        assert!(chats2.archived("s-1").is_empty());
    }

    /// X86: ids start again with each daemon, so a new chat can take a kept
    /// chat's id. Restoring the kept chat then gives it another, and both
    /// transcripts stay whole.
    #[tokio::test]
    async fn a_kept_chat_whose_id_was_taken_meanwhile_comes_back_beside_the_new_one() {
        let (dir, terms, chats) = setup().await;
        let old = chats.create(ChatCreate { cwd: dir.path().display().to_string(), agent: "claude".into(), session_id: Some("s-1".into()), ..Default::default() }).unwrap();
        wait_for(&chats, old.id, |s| s.agent_session.is_some()).await;
        chats.send(old.id, "first", &[]).unwrap();
        wait_for(&chats, old.id, |s| s.status == "done").await;
        chats.archive(old.id, "s-1");
        terms.kill(old.id, true).unwrap();
        chats.shutdown().await;

        let terms2 = TerminalManager::new(dir.path().join("sock2"), terms.base_env().clone());
        let chats2 = ChatManager::new(terms2.clone(), dir.path().join("chats"));
        assert_eq!(chats2.restore(), 0);
        let new = chats2.create(ChatCreate { cwd: dir.path().display().to_string(), agent: "claude".into(), session_id: Some("s-2".into()), ..Default::default() }).unwrap();
        assert_eq!(new.id, old.id, "the test needs the id taken again");
        wait_for(&chats2, new.id, |s| s.agent_session.is_some()).await;
        chats2.send(new.id, "second", &[]).unwrap();
        wait_for(&chats2, new.id, |s| s.status == "done").await;
        chats2.save_all().unwrap();

        let back = chats2.unarchive("s-1");
        assert_eq!(back.len(), 1);
        assert_ne!(back[0], new.id);
        let users = |id| chats2.state(id).unwrap().items.into_iter().filter(|i| i.kind == "user").map(|i| i.text).collect::<Vec<_>>();
        assert_eq!((users(back[0]), users(new.id)), (vec!["first".to_string()], vec!["second".to_string()]));

        // Both are on disk at once, as a daemon that stops now would find them.
        let terms3 = TerminalManager::new(dir.path().join("sock3"), terms.base_env().clone());
        let chats3 = ChatManager::new(terms3, dir.path().join("chats"));
        assert_eq!(chats3.restore(), 2);
        let mut found: Vec<_> = [back[0], new.id].iter().map(|&id| chats3.state(id).unwrap().items.into_iter().filter(|i| i.kind == "user").map(|i| i.text).collect::<Vec<_>>()).collect();
        found.sort();
        assert_eq!(found, [vec!["first".to_string()], vec!["second".to_string()]]);
        chats2.shutdown().await;
    }

    /// X86: forgetting an archived session's chats deletes them.
    #[tokio::test]
    async fn forgetting_an_archived_sessions_chats_deletes_them() {
        let (dir, terms, chats) = setup().await;
        let info = chats.create(ChatCreate { cwd: dir.path().display().to_string(), agent: "claude".into(), session_id: Some("s-1".into()), ..Default::default() }).unwrap();
        chats.archive(info.id, "s-1");
        terms.kill(info.id, true).unwrap();
        assert_eq!(chats.archived("s-1").len(), 1);
        chats.forget_archived("s-1");
        assert!(chats.archived("s-1").is_empty());
        assert!(chats.unarchive("s-1").is_empty());
    }

    /// A chat whose agent runs `pnpm stack:check` and holds "queue this" (X49).
    async fn holding_a_queued_message(chats: &ChatManager, cwd: &Path) -> TerminalId {
        let id = chats.create(ChatCreate { cwd: cwd.display().to_string(), agent: "claude".into(), ..Default::default() }).unwrap().id;
        wait_for(chats, id, |s| s.agent_session.is_some()).await;
        chats.send(id, "run a long command", &[]).unwrap();
        wait_for(chats, id, |s| s.items.iter().any(|i| i.tool.is_some())).await;
        chats.send(id, "queue this", &[]).unwrap();
        assert_eq!(chats.state(id).unwrap().queued.len(), 1);
        id
    }

    fn last_two(st: &ChatState) -> Vec<(&str, &str)> {
        st.items[st.items.len() - 2..].iter().map(|i| (i.kind.as_str(), i.text.as_str())).collect()
    }

    #[tokio::test]
    async fn a_message_still_queued_when_the_agent_stops_is_not_delivered() {
        let (dir, _terms, chats) = setup().await;
        let id = holding_a_queued_message(&chats, dir.path()).await;
        chats.stop(id, false);
        let st = chats.state(id).unwrap();
        assert!(st.queued.is_empty());
        assert_eq!(last_two(&st), [("user", "queue this"), ("system", "Not delivered: Claude stopped before reading this message.")]);
    }

    #[tokio::test]
    async fn send_now_delivers_a_queued_message_in_place_of_the_running_turn() {
        let (dir, _terms, chats) = setup().await;
        let id = holding_a_queued_message(&chats, dir.path()).await;
        let message = chats.state(id).unwrap().queued[0].id.clone();
        chats.send_now(id, Some(&message)).unwrap();
        let st = wait_for(&chats, id, |s| s.status == "done").await;
        let shown: Vec<(&str, &str)> = st.items.iter().filter(|i| i.tool.is_none()).map(|i| (i.kind.as_str(), i.text.as_str())).collect();
        assert_eq!(shown[shown.len() - 3..], [("system", "Interrupted"), ("user", "queue this"), ("assistant", "Port 4000.")]);
    }

    #[tokio::test]
    async fn only_a_queued_message_can_be_unqueued() {
        let (dir, _terms, chats) = setup().await;
        let id = holding_a_queued_message(&chats, dir.path()).await;
        let err = chats.unqueue(id, "not-a-queued-message").unwrap_err();
        assert_eq!(err.to_string(), "no queued message not-a-queued-message");
        let message = chats.state(id).unwrap().queued[0].id.clone();
        chats.unqueue(id, &message).unwrap();
    }

    #[tokio::test]
    async fn an_aside_answers_from_a_fork_and_leaves_the_running_turn_alone() {
        let (dir, _terms, chats) = setup().await;
        let id = holding_a_queued_message(&chats, dir.path()).await;
        let before = chats.state(id).unwrap();
        let answer = chats.aside(id, "which port is the api on?").await.unwrap();
        assert_eq!(answer, AsideAnswer { text: "Port 4000.".into(), cost_usd: 0.0015, duration_ms: 1200 });
        let args = std::fs::read_to_string(dir.path().join("claude-args")).unwrap();
        assert!(args.contains("-p --resume sess-1 --fork-session --no-session-persistence --tools  --output-format json"), "{args}");
        assert!(args.contains("Your tool call `pnpm stack:check` is still running in the main session"), "{args}");
        assert_eq!(chats.state(id).unwrap(), before);
    }

    #[tokio::test]
    async fn an_aside_needs_a_claude_conversation() {
        let (dir, _terms, chats) = setup().await;
        let codex = chats.create(ChatCreate { cwd: dir.path().display().to_string(), agent: "codex".into(), ..Default::default() }).unwrap().id;
        assert_eq!(chats.aside(codex, "hi").await.unwrap_err().to_string(), "Ask aside works with Claude only");
    }

    #[tokio::test]
    async fn an_aside_needs_a_conversation_to_ask_about() {
        let dir = tempfile::tempdir().unwrap();
        // No `claude` on PATH: the chat never gets a conversation.
        let terms = TerminalManager::new(dir.path().join("sock"), BTreeMap::from([("PATH".to_string(), "/nonexistent".to_string())]));
        let chats = ChatManager::new(terms, dir.path().join("chats"));
        let id = chats.create(ChatCreate { cwd: dir.path().display().to_string(), agent: "claude".into(), ..Default::default() }).unwrap().id;
        assert_eq!(chats.aside(id, "hi").await.unwrap_err().to_string(), "Claude has no conversation to ask about yet");
    }

    #[tokio::test]
    async fn an_aside_after_a_profile_switch_asks_for_a_message_first() {
        let (dir, _terms, chats) = setup().await;
        let profile = Arc::new(Mutex::new("/profiles/personal".to_string()));
        let current = profile.clone();
        chats.set_session_env(Box::new(move |_| SessionLaunch {
            env: BTreeMap::from([(crate::profiles::CONFIG_DIR_VAR.to_string(), current.lock().unwrap().clone())]),
            profile: Some("Work".into()),
        }));
        let id = chats.create(ChatCreate { cwd: dir.path().display().to_string(), agent: "claude".into(), session_id: Some("s1".into()), ..Default::default() }).unwrap().id;
        wait_for(&chats, id, |s| s.agent_session.is_some()).await;
        *profile.lock().unwrap() = "/profiles/work".into();
        let err = chats.aside(id, "which port?").await.unwrap_err();
        assert_eq!(err.to_string(), "This conversation is in another Claude profile: send Claude a message to switch to Work.");
    }

    /// X33: a running turn keeps its profile, so an aside during it is
    /// answered there, from the conversation it is about.
    #[tokio::test]
    async fn an_aside_during_a_turn_is_answered_in_the_profile_the_turn_runs_in() {
        let (dir, _terms, chats) = setup().await;
        let profile = Arc::new(Mutex::new("/profiles/personal".to_string()));
        let current = profile.clone();
        chats.set_session_env(Box::new(move |_| SessionLaunch {
            env: BTreeMap::from([(crate::profiles::CONFIG_DIR_VAR.to_string(), current.lock().unwrap().clone())]),
            profile: Some("Work".into()),
        }));
        let id = chats.create(ChatCreate { cwd: dir.path().display().to_string(), agent: "claude".into(), session_id: Some("s1".into()), ..Default::default() }).unwrap().id;
        wait_for(&chats, id, |s| s.agent_session.is_some()).await;
        chats.send(id, "run a long command", &[]).unwrap();
        wait_for(&chats, id, |s| s.items.iter().any(|i| i.tool.is_some())).await;
        *profile.lock().unwrap() = "/profiles/work".into();

        assert_eq!(chats.aside(id, "which port?").await.unwrap().text, "Port 4000.");
        let env = std::fs::read_to_string(dir.path().join("claude-env")).unwrap();
        assert_eq!(env.lines().collect::<Vec<_>>(), ["/profiles/personal", "/profiles/personal"]);
    }

    #[tokio::test]
    async fn a_message_queued_when_the_agent_crashes_is_not_delivered() {
        let (dir, _terms, chats) = setup().await;
        let id = chats.create(ChatCreate { cwd: dir.path().display().to_string(), agent: "claude".into(), ..Default::default() }).unwrap().id;
        wait_for(&chats, id, |s| s.agent_session.is_some()).await;
        chats.send(id, "run a long command", &[]).unwrap();
        wait_for(&chats, id, |s| s.items.iter().any(|i| i.tool.is_some())).await;
        chats.send(id, "crash now", &[]).unwrap();
        let st = wait_for(&chats, id, |s| s.status == "error").await;
        assert!(st.queued.is_empty());
        let shown: Vec<(&str, &str)> = st.items.iter().map(|i| (i.kind.as_str(), i.text.as_str())).collect();
        assert_eq!(shown[shown.len() - 3..], [("error", "The agent exited (code 3)."), ("user", "crash now"), ("system", "Not delivered: Claude stopped before reading this message.")]);
    }

    #[tokio::test]
    async fn a_message_still_queued_at_a_daemon_restart_is_not_delivered() {
        let (dir, terms, chats) = setup().await;
        let id = holding_a_queued_message(&chats, dir.path()).await;
        chats.save_all().unwrap();
        let terms2 = TerminalManager::new(dir.path().join("sock2"), terms.base_env().clone());
        let chats2 = ChatManager::new(terms2, dir.path().join("chats"));
        chats2.restore();
        let st = chats2.state(id).unwrap();
        assert!(st.queued.is_empty());
        assert_eq!(last_two(&st), [("user", "queue this"), ("system", "Not delivered: Claude stopped before reading this message.")]);
        chats.shutdown().await;
    }

    /// X40: the phone's Inbox reads every chat's pending asks at once,
    /// without loading every conversation.
    #[tokio::test]
    async fn summaries_carry_every_chats_asks_without_its_items() {
        let (dir, _terms, chats) = setup().await;
        let cwd = dir.path().display().to_string();
        let a = chats.create(ChatCreate { cwd: cwd.clone(), agent: "claude".into(), ..Default::default() }).unwrap();
        let b = chats.create(ChatCreate { cwd, agent: "claude".into(), ..Default::default() }).unwrap();
        wait_for(&chats, a.id, |s| s.agent_session.is_some()).await;
        let before = crate::paths::now_ms();
        chats.send(a.id, "run a command", &[]).unwrap();
        wait_for(&chats, a.id, |s| !s.pending.is_empty()).await;
        let after = crate::paths::now_ms();

        let mut sums = chats.summaries();
        sums.sort_by_key(|(id, _)| *id);
        assert_eq!(sums.iter().map(|(id, _)| *id).collect::<Vec<_>>(), [a.id, b.id]);
        let (_, sa) = &sums[0];
        assert!(sa.items.is_empty(), "items are left out");
        assert_eq!(sa.status, "blocked");
        assert_eq!(sa.pending.len(), 1);
        assert_eq!(sa.pending[0].tool, "Bash");
        let asked = sa.pending[0].asked_at.expect("the ask says when it was asked");
        assert!(before <= asked && asked <= after, "{before} <= {asked} <= {after}");
        assert!(sums[1].1.pending.is_empty());
        chats.shutdown().await;
    }

    /// X22: what `moonlet session ls`, `wait` and `read` ask for.
    #[tokio::test]
    async fn the_state_with_the_last_reply_has_only_that_item_and_the_stored_chat_keeps_all() {
        let (dir, _terms, chats) = setup().await;
        let cwd = dir.path().display().to_string();
        let shown = |st: &ChatState| st.items.iter().map(|i| i.kind.clone()).collect::<Vec<_>>();

        // No reply yet: a message and the tool call it started.
        let a = chats.create(ChatCreate { cwd: cwd.clone(), agent: "claude".into(), ..Default::default() }).unwrap().id;
        wait_for(&chats, a, |s| s.agent_session.is_some()).await;
        chats.send(a, "run a long command", &[]).unwrap();
        wait_for(&chats, a, |s| s.items.iter().any(|i| i.tool.is_some())).await;
        let st = chats.state_with_last_reply(a).unwrap();
        assert!(st.items.is_empty(), "{:?}", st.items);
        assert_eq!(st.status, "working");
        assert_eq!(shown(&chats.state(a).unwrap()), ["user", "tool"]);

        // Two replies: the last one, whole.
        let b = chats.create(ChatCreate { cwd, agent: "claude".into(), ..Default::default() }).unwrap().id;
        wait_for(&chats, b, |s| s.agent_session.is_some()).await;
        chats.send(b, "write a long reply and exit", &[]).unwrap();
        let before = wait_for(&chats, b, |s| s.items.iter().any(|i| i.text == "The end.")).await;
        let st = chats.state_with_last_reply(b).unwrap();
        assert_eq!(st.items.iter().map(|i| i.text.as_str()).collect::<Vec<_>>(), ["The end."]);
        let after = chats.state(b).unwrap();
        assert!(after.items.len() >= before.items.len());
        assert_eq!(shown(&after)[..3], ["user", "assistant", "assistant"]);
        chats.shutdown().await;
    }

    /// The Plan tab shows only for a chat with a plan, which the app knows
    /// without the chat's items once the plan is answered.
    #[tokio::test]
    async fn summaries_say_which_chats_have_a_plan_after_it_is_answered() {
        let (dir, _terms, chats) = setup().await;
        let cwd = dir.path().display().to_string();
        let a = chats.create(ChatCreate { cwd: cwd.clone(), agent: "claude".into(), mode: Some("plan".into()), ..Default::default() }).unwrap();
        let b = chats.create(ChatCreate { cwd, agent: "claude".into(), ..Default::default() }).unwrap();
        wait_for(&chats, a.id, |s| s.agent_session.is_some()).await;
        chats.send(a.id, "propose a plan", &[]).unwrap();
        wait_for(&chats, a.id, |s| s.status == "blocked").await;
        chats.permission(a.id, "p1", "allow", None, None, Some("auto")).unwrap();
        let st = wait_for(&chats, a.id, |s| s.status == "done" && s.pending.is_empty()).await;
        assert!(st.has_plan, "and so does the state that `chat.state` events carry");

        let mut sums = chats.summaries();
        sums.sort_by_key(|(id, _)| *id);
        assert_eq!(sums.iter().map(|(id, st)| (*id, st.has_plan)).collect::<Vec<_>>(), [(a.id, true), (b.id, false)]);
        assert!(sums[0].1.items.is_empty(), "items are left out");
        chats.shutdown().await;
    }

    #[tokio::test]
    async fn an_added_directory_restarts_the_agent_with_it() {
        let (dir, _terms, chats) = setup().await;
        let extra = dir.path().join("shared-lib");
        std::fs::create_dir(&extra).unwrap();
        let extra = extra.display().to_string();
        let info = chats.create(ChatCreate { cwd: dir.path().display().to_string(), agent: "claude".into(), ..Default::default() }).unwrap();
        wait_for(&chats, info.id, |s| s.agent_session.is_some()).await;

        assert!(chats.add_dir(info.id, "/no/such/dir").is_err());
        let st = chats.add_dir(info.id, &extra).unwrap();
        assert_eq!(st.add_dirs, [extra.clone()]);
        assert_eq!(st.items.last().unwrap().text, format!("Added directory {extra}. The agent can use it from the next message."));
        let again = chats.add_dir(info.id, &extra).unwrap();
        assert_eq!(again.add_dirs, [extra.clone()]);
        assert_eq!(again.items.len(), st.items.len(), "adding it twice changes nothing");

        chats.send(info.id, "hi", &[]).unwrap();
        wait_for(&chats, info.id, |s| s.status == "done").await;
        let starts = std::fs::read_to_string(dir.path().join("claude-args")).unwrap();
        let lines: Vec<&str> = starts.lines().collect();
        assert_eq!(lines.len(), 2, "{starts}");
        assert!(!lines[0].contains("--add-dir"));
        assert!(lines[1].contains(&format!("--add-dir {extra}")), "{}", lines[1]);
        chats.shutdown().await;
    }

    #[tokio::test]
    async fn listing_mcp_servers_starts_a_stopped_agent_and_reports_them() {
        let (dir, terms, chats) = setup().await;
        let info = chats.create(ChatCreate { cwd: dir.path().display().to_string(), agent: "claude".into(), ..Default::default() }).unwrap();
        wait_for(&chats, info.id, |s| s.agent_session.is_some()).await;
        chats.save_all().unwrap();
        chats.shutdown().await;

        // After a daemon restart the agent is not running until it is needed.
        let terms2 = TerminalManager::new(dir.path().join("sock2"), terms.base_env().clone());
        let chats2 = ChatManager::new(terms2, dir.path().join("chats"));
        chats2.restore();
        chats2.mcp(info.id, "refresh", None).unwrap();
        let st = wait_for(&chats2, info.id, |s| s.mcp_servers.is_some()).await;
        let servers = st.mcp_servers.unwrap();
        assert_eq!(servers.len(), 1);
        assert_eq!((servers[0].name.as_str(), servers[0].status.as_str(), servers[0].endpoint.as_deref()), ("linear", "needs-auth", Some("https://mcp.linear.app/mcp")));
        assert!(chats2.mcp(info.id, "explode", None).is_err());
        chats2.shutdown().await;
    }

    #[tokio::test]
    async fn added_directories_must_be_absolute_directories() {
        let (dir, _terms, chats) = setup().await;
        let cwd = dir.path().display().to_string();
        // Each would reach the agent's command line as a flag.
        for bad in ["--permission-mode=bypassPermissions", "-n", "relative/dir", "/no/such/dir"] {
            let r = chats.create(ChatCreate { cwd: cwd.clone(), agent: "claude".into(), add_dirs: vec![bad.into()], ..Default::default() });
            assert!(r.is_err(), "{bad} was accepted");
        }
        assert!(chats.add_dir(1, "--permission-mode=bypassPermissions").is_err());
    }

    #[tokio::test]
    async fn permission_mode_is_validated_stored_and_restored() {
        let (dir, _terms, chats) = setup().await;
        let info = chats.create(ChatCreate { cwd: dir.path().display().to_string(), agent: "claude".into(), ..Default::default() }).unwrap();
        assert!(chats.settings(info.id, None, None, Some("yolo".into())).is_err());
        assert_eq!(chats.state(info.id).unwrap().mode, None);
        let st = chats.settings(info.id, None, None, Some("plan".into())).unwrap();
        assert_eq!(st.mode.as_deref(), Some("plan"));
        let chat = chats.get(info.id).unwrap();
        assert_eq!(chat.inner.lock().unwrap().cfg.mode.as_deref(), Some("plan"));
        assert!(chat.inner.lock().unwrap().restart);
        chats.save_all().unwrap();
        let saved = std::fs::read_to_string(dir.path().join("chats").join(format!("{}.json", info.id))).unwrap();
        assert!(saved.contains("\"mode\":\"plan\""));
        chats.shutdown().await;
    }

    #[tokio::test]
    async fn the_agent_restarts_in_the_mode_claude_last_reported() {
        let (dir, terms, chats) = setup().await;
        let info = chats.create(ChatCreate { cwd: dir.path().display().to_string(), agent: "claude".into(), mode: Some("plan".into()), ..Default::default() }).unwrap();
        wait_for(&chats, info.id, |s| s.agent_session.is_some()).await;
        chats.send(info.id, "approve the plan", &[]).unwrap();
        wait_for(&chats, info.id, |s| s.status == "done" && s.mode.as_deref() == Some("acceptEdits")).await;
        let last_start = || std::fs::read_to_string(dir.path().join("claude-args")).unwrap().lines().last().unwrap().to_string();

        // A settings change restarts the agent before the next message.
        chats.settings(info.id, Some("opus".into()), None, None).unwrap();
        chats.send(info.id, "hi", &[]).unwrap();
        wait_for(&chats, info.id, |s| s.status == "done" && s.items.iter().filter(|i| i.kind == "user").count() == 2).await;
        assert!(last_start().contains("--permission-mode acceptEdits"), "{}", last_start());

        // So does a daemon restart.
        chats.save_all().unwrap();
        chats.shutdown().await;
        let terms2 = TerminalManager::new(dir.path().join("sock2"), terms.base_env().clone());
        let chats2 = ChatManager::new(terms2, dir.path().join("chats"));
        chats2.restore();
        assert_eq!(chats2.state(info.id).unwrap().mode.as_deref(), Some("acceptEdits"));
        chats2.send(info.id, "again", &[]).unwrap();
        wait_for(&chats2, info.id, |s| s.status == "done" && s.items.iter().filter(|i| i.kind == "user").count() == 3).await;
        assert!(last_start().contains("--permission-mode acceptEdits"), "{}", last_start());
        chats2.shutdown().await;
    }

    #[tokio::test]
    async fn a_sessions_proposed_plan_is_kept_as_a_plan_artifact_with_its_answer() {
        let (dir, _terms, chats) = setup().await;
        let plans = Arc::new(crate::artifact::Plans::new(&dir.path().join("home")));
        chats.keep_plans(plans.clone());
        let info = chats.create(ChatCreate { cwd: dir.path().display().to_string(), agent: "claude".into(), mode: Some("plan".into()), session_id: Some("a1b2c3d4e5f6".into()), ..Default::default() }).unwrap();
        wait_for(&chats, info.id, |s| s.agent_session.is_some()).await;
        chats.send(info.id, "propose a plan", &[]).unwrap();
        wait_for(&chats, info.id, |s| s.status == "blocked").await;

        // Kept while it waits: the plan file's name is unknown, so the key is Claude's conversation.
        let id = "plan:a1b2c3d4e5f6:sess-1";
        let waiting = plans.plan(id).unwrap().expect("the plan is kept as soon as it is proposed");
        assert_eq!(waiting.versions.iter().map(|v| v.state).collect::<Vec<_>>(), [crate::artifact::VersionState::Pending]);

        chats.permission(info.id, "p1", "allow", None, None, Some("auto")).unwrap();
        wait_for(&chats, info.id, |s| s.status == "done").await;
        let plan = plans.plan(id).unwrap().unwrap();
        assert_eq!(plan.versions.iter().map(|v| v.state).collect::<Vec<_>>(), [crate::artifact::VersionState::Approved]);
        assert_eq!(plans.text(id, 1).unwrap(), "Add a theme\n");
        chats.shutdown().await;
    }

    #[tokio::test]
    async fn two_edits_by_hand_before_a_message_tell_the_latest_once() {
        let (dir, _terms, chats) = setup().await;
        let info = chats.create(ChatCreate { cwd: dir.path().display().to_string(), agent: "claude".into(), mode: Some("plan".into()), session_id: Some("a1b2c3d4e5f6".into()), ..Default::default() }).unwrap();
        wait_for(&chats, info.id, |s| s.agent_session.is_some()).await;
        chats.send(info.id, "propose a plan", &[]).unwrap();
        wait_for(&chats, info.id, |s| s.status == "blocked").await;
        chats.permission(info.id, "p1", "deny", Some("Keep planning"), None, None).unwrap();
        wait_for(&chats, info.id, |s| s.status != "blocked").await;

        chats.tell_plan("a1b2c3d4e5f6", "sess-1", "The plan was edited by hand: /plans/a1b2c3d4e5f6/sess-1/v2.md");
        chats.tell_plan("a1b2c3d4e5f6", "sess-1", "The plan was edited by hand: /plans/a1b2c3d4e5f6/sess-1/v3.md");
        chats.send(info.id, "go on", &[]).unwrap();
        // Sent as messages to Claude: shown, or queued while it works.
        let sent = |s: &ChatState| -> Vec<String> { s.items.iter().filter(|i| i.kind == "user").map(|i| i.text.clone()).chain(s.queued.iter().map(|q| q.text.clone())).collect() };
        // One line, the latest edit's, at the start of the message (X114).
        let st = wait_for(&chats, info.id, |s| sent(s).iter().any(|t| t.ends_with("go on"))).await;
        assert_eq!(sent(&st).last().unwrap(), "The plan was edited by hand: /plans/a1b2c3d4e5f6/sess-1/v3.md\n\ngo on");
        chats.shutdown().await;
    }

    #[tokio::test]
    async fn a_folder_referred_to_is_given_to_claude_read_only_from_the_next_message() {
        let (dir, _terms, chats) = setup().await;
        let refs = dir.path().join("refs/s-api");
        std::fs::create_dir_all(&refs).unwrap();
        let real = std::fs::canonicalize(&refs).unwrap();
        let info = chats.create(ChatCreate { cwd: dir.path().display().to_string(), agent: "claude".into(), session_id: Some("s-api".into()), ..Default::default() }).unwrap();
        wait_for(&chats, info.id, |s| s.agent_session.is_some()).await;

        chats.refer_dir(info.id, &refs.display().to_string()).unwrap();
        chats.refer_dir(info.id, &refs.display().to_string()).unwrap();
        chats.send(info.id, "hi", &[]).unwrap();
        wait_for(&chats, info.id, |s| s.status == "done").await;

        let start = last_start(dir.path());
        assert!(start.contains(&format!("--add-dir {}", real.display())), "{start}");
        let r = real.display();
        assert!(start.contains(&format!(r#""deny":["Edit(/{r}/**)","Write(/{r}/**)"]"#)), "{start}");
        assert_eq!(start.matches("--add-dir").count(), 1, "{start}");
        chats.shutdown().await;
    }

    #[tokio::test]
    async fn a_teammates_chat_keeps_the_folder_it_refers_to_when_it_starts_by_its_rules_again() {
        let (dir, _terms, chats) = setup().await;
        let cwd = dir.path().display().to_string();
        let launch = move || crate::design::agent::Launch {
            cwd: cwd.clone(),
            add_dirs: Vec::new(),
            settings: r#"{"permissions":{"deny":["WebFetch"]}}"#.into(),
            title: "Mira".into(),
            mode: "manual".into(),
            prompt: String::new(),
        };
        let rules = launch.clone();
        chats.set_policy(Box::new(move |_| Some(Ok(rules()))));
        let refs = dir.path().join("refs/chat-1");
        std::fs::create_dir_all(&refs).unwrap();
        let r = std::fs::canonicalize(&refs).unwrap().display().to_string();
        let info = chats.create(ChatCreate { cwd: dir.path().display().to_string(), agent: "claude".into(), ..Default::default() }).unwrap();
        wait_for(&chats, info.id, |s| s.agent_session.is_some()).await;

        chats.refer_dir(info.id, &refs.display().to_string()).unwrap();
        for text in ["hi", "again"] {
            let _ = std::fs::remove_file(dir.path().join("claude-user"));
            chats.send(info.id, text, &[]).unwrap();
            wait_for(&chats, info.id, |s| s.status == "done" && s.items.iter().any(|i| i.kind == "user" && i.text == text)).await;
            let start = last_start(dir.path());
            assert_eq!(start.matches(&format!("--add-dir {r}")).count(), 1, "{start}");
            assert!(start.contains(&format!(r#""deny":["WebFetch","Edit(/{r}/**)","Write(/{r}/**)"]"#)), "{start}");
            // The teammate's profile changed: its next message starts it anew.
            chats.relaunch(info.id, launch()).unwrap();
        }
        chats.shutdown().await;
    }

    #[tokio::test]
    async fn a_line_told_to_a_session_comes_before_its_chats_next_message() {
        let (dir, _terms, chats) = setup().await;
        let info = chats.create(ChatCreate { cwd: dir.path().display().to_string(), agent: "claude".into(), session_id: Some("s-api".into()), ..Default::default() }).unwrap();
        let other = chats.create(ChatCreate { cwd: dir.path().display().to_string(), agent: "claude".into(), session_id: Some("s-other".into()), ..Default::default() }).unwrap();
        wait_for(&chats, info.id, |s| s.agent_session.is_some()).await;

        assert_eq!(chats.tell_session("s-api", "Settings page changed since you last read it: /refs/settings-page"), 1);
        chats.tell_session("s-api", "Settings page changed since you last read it: /refs/settings-page");
        chats.send(info.id, "go on", &[]).unwrap();
        let st = wait_for(&chats, info.id, |s| s.items.iter().any(|i| i.kind == "user") && s.status == "done").await;
        let users: Vec<_> = st.items.iter().filter(|i| i.kind == "user").map(|i| i.text.as_str()).collect();
        assert_eq!(users, ["Settings page changed since you last read it: /refs/settings-page\n\ngo on"]);
        assert!(chats.state(other.id).unwrap().items.iter().all(|i| i.kind != "user"));
        chats.shutdown().await;
    }

    #[tokio::test]
    async fn a_plan_outside_any_session_is_not_an_artifact() {
        let (dir, _terms, chats) = setup().await;
        let plans = Arc::new(crate::artifact::Plans::new(&dir.path().join("home")));
        chats.keep_plans(plans.clone());
        blocked_chat(dir.path(), &chats, Some("plan"), "propose a plan").await;
        assert!(plans.list(None).is_empty());
        chats.shutdown().await;
    }

    #[tokio::test]
    async fn approving_a_plan_can_switch_to_auto() {
        let (dir, _terms, chats) = setup().await;
        let info = chats.create(ChatCreate { cwd: dir.path().display().to_string(), agent: "claude".into(), mode: Some("plan".into()), ..Default::default() }).unwrap();
        wait_for(&chats, info.id, |s| s.agent_session.is_some()).await;
        chats.send(info.id, "propose a plan", &[]).unwrap();
        wait_for(&chats, info.id, |s| s.status == "blocked").await;
        chats.permission(info.id, "p1", "allow", None, None, Some("auto")).unwrap();
        wait_for(&chats, info.id, |s| s.status == "done" && s.mode.as_deref() == Some("auto")).await;

        // The next start keeps Auto.
        chats.settings(info.id, Some("opus".into()), None, None).unwrap();
        chats.send(info.id, "hi", &[]).unwrap();
        wait_for(&chats, info.id, |s| s.status == "done" && s.items.iter().filter(|i| i.kind == "user").count() == 2).await;
        let last_start = std::fs::read_to_string(dir.path().join("claude-args")).unwrap().lines().last().unwrap().to_string();
        assert!(last_start.contains("--permission-mode auto"), "{last_start}");
        chats.shutdown().await;
    }

    #[tokio::test]
    async fn a_plan_approval_only_switches_to_auto_or_accept_edits() {
        let (dir, _terms, chats) = setup().await;
        let info = chats.create(ChatCreate { cwd: dir.path().display().to_string(), agent: "claude".into(), mode: Some("plan".into()), ..Default::default() }).unwrap();
        wait_for(&chats, info.id, |s| s.agent_session.is_some()).await;
        for mode in ["bypassPermissions", "plan", "manual"] {
            let err = chats.permission(info.id, "ask-1", "allow", None, None, Some(mode)).unwrap_err();
            assert_eq!(err.to_string(), "a plan can only be approved into auto or acceptEdits");
        }
        let err = chats.permission(info.id, "ask-1", "deny", None, None, Some("acceptEdits")).unwrap_err();
        assert_eq!(err.to_string(), "a mode needs decision allow");

        // Any other ask is answered without a mode, or not at all.
        chats.send(info.id, "run a command", &[]).unwrap();
        wait_for(&chats, info.id, |s| s.status == "blocked").await;
        let err = chats.permission(info.id, "b1", "allow", None, None, Some("acceptEdits")).unwrap_err();
        assert_eq!(err.to_string(), "only a plan approval can switch the mode");
        let st = chats.state(info.id).unwrap();
        assert_eq!(st.pending.iter().map(|p| p.tool.as_str()).collect::<Vec<_>>(), ["Bash"]);
        assert_eq!(st.mode.as_deref(), Some("plan"));
        chats.shutdown().await;
    }

    #[tokio::test]
    async fn a_new_chat_starts_in_the_requested_mode() {
        let (dir, _terms, chats) = setup().await;
        let cwd = dir.path().display().to_string();
        let bad = chats.create(ChatCreate { cwd: cwd.clone(), agent: "claude".into(), mode: Some("yolo".into()), ..Default::default() });
        assert!(bad.is_err());
        let info = chats.create(ChatCreate { cwd, agent: "claude".into(), mode: Some("acceptEdits".into()), ..Default::default() }).unwrap();
        assert!(info.command.join(" ").contains("--permission-mode acceptEdits"), "{:?}", info.command);
        wait_for(&chats, info.id, |s| s.agent_session.is_some()).await;
        assert_eq!(chats.state(info.id).unwrap().mode.as_deref(), Some("acceptEdits"));
        chats.shutdown().await;
    }

    /// X22: the agent can reach the daemon with `moonlet`, whatever MOONLET_HOME is.
    #[tokio::test]
    async fn the_agent_gets_the_daemon_socket_and_its_terminal_id() {
        let (dir, _terms, chats) = setup().await;
        let out = dir.path().join("env.txt");
        std::fs::write(
            dir.path().join("bin/claude"),
            format!("#!/bin/sh\nprintf '%s\\n' \"$MOONLET_SOCK\" \"$MOONLET_TERMINAL_ID\" > '{}'\nexec cat >/dev/null\n", out.display()),
        )
        .unwrap();
        let info = chats.create(ChatCreate { cwd: dir.path().display().to_string(), agent: "claude".into(), ..Default::default() }).unwrap();
        for _ in 0..200 {
            if std::fs::read_to_string(&out).is_ok_and(|s| s.lines().count() == 2) {
                break;
            }
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
        let sock = dir.path().join("sock");
        assert_eq!(std::fs::read_to_string(&out).unwrap(), format!("{}\n{}\n", sock.display(), info.id));
        chats.shutdown().await;
    }

    /// X142: a teammate's Claude never loads a `CLAUDE.md` from its team's
    /// wiki, which every teammate writes; another chat keeps the setting.
    #[tokio::test]
    async fn a_teammates_agent_loads_no_claude_md_from_its_added_folders() {
        let dir = tempfile::tempdir().unwrap();
        let mut env = fake_claude_env(dir.path());
        env.insert("CLAUDE_CODE_ADDITIONAL_DIRECTORIES_CLAUDE_MD".into(), "1".into());
        let terms = TerminalManager::new(dir.path().join("sock"), env);
        let chats = ChatManager::new(terms.clone(), dir.path().join("chats"));
        let script = |out: &Path| format!("#!/bin/sh\nprintf '%s\\n' \"${{CLAUDE_CODE_ADDITIONAL_DIRECTORIES_CLAUDE_MD-unset}}\" > '{}'\nexec cat >/dev/null\n", out.display());
        let mut seen = Vec::new();
        for (name, extra) in [("teammate", vec![(crate::team::TOKEN_ENV.to_string(), "secret".to_string())]), ("session", vec![])] {
            let out = dir.path().join(format!("{name}.txt"));
            std::fs::write(dir.path().join("bin/claude"), script(&out)).unwrap();
            chats.create(ChatCreate { cwd: dir.path().display().to_string(), agent: "claude".into(), env: extra.into_iter().collect(), ..Default::default() }).unwrap();
            for _ in 0..200 {
                if std::fs::read_to_string(&out).is_ok_and(|s| s.ends_with('\n')) {
                    break;
                }
                tokio::time::sleep(Duration::from_millis(20)).await;
            }
            seen.push(std::fs::read_to_string(&out).unwrap());
        }
        assert_eq!(seen, ["unset\n", "1\n"]);
        chats.shutdown().await;
    }

    /// A structured agent has no PTY output: its turns are its activity, for
    /// the sidebar's recent activity sort.
    #[tokio::test]
    async fn a_turn_moves_the_agents_activity_time() {
        let (dir, terms, chats) = setup().await;
        let info = chats.create(ChatCreate { cwd: dir.path().display().to_string(), agent: "claude".into(), ..Default::default() }).unwrap();
        wait_for(&chats, info.id, |s| s.agent_session.is_some()).await;
        let started = terms.get(info.id).unwrap().info().last_output_at;
        tokio::time::sleep(Duration::from_millis(50)).await;
        chats.send(info.id, "hi", &[]).unwrap();
        wait_for(&chats, info.id, |s| s.status == "done").await;
        assert!(terms.get(info.id).unwrap().info().last_output_at >= started + 50);
        chats.shutdown().await;
    }

    /// A new model, effort or mode is the user's doing, not the agent's.
    #[tokio::test]
    async fn changing_a_chats_settings_leaves_its_activity_time() {
        let (dir, terms, chats) = setup().await;
        let info = chats.create(ChatCreate { cwd: dir.path().display().to_string(), agent: "claude".into(), ..Default::default() }).unwrap();
        wait_for(&chats, info.id, |s| s.agent_session.is_some()).await;
        let before = terms.get(info.id).unwrap().info().last_output_at;
        tokio::time::sleep(Duration::from_millis(50)).await;
        chats.settings(info.id, Some("opus".into()), Some("high".into()), Some("plan".into())).unwrap();
        assert_eq!(terms.get(info.id).unwrap().info().last_output_at, before);
        chats.shutdown().await;
    }

    #[tokio::test]
    async fn stopping_a_busy_agent_ends_its_turn() {
        let (dir, terms, chats) = setup().await;
        let info = chats.create(ChatCreate { cwd: dir.path().display().to_string(), agent: "claude".into(), ..Default::default() }).unwrap();
        chats.get(info.id).unwrap().inner.lock().unwrap().state.status = "working".into();
        terms.kill(info.id, false).unwrap();
        let st = chats.state(info.id).unwrap();
        assert_eq!(st.status, "idle");
        assert_eq!(st.items.last().unwrap().text, "Stopped");
        assert_eq!(terms.get(info.id).unwrap().info().agent_state, AgentState::Idle);
    }

    /// X42: one subagent stopped from the app; the terminal counts running ones.
    #[tokio::test]
    async fn a_running_subagent_can_be_stopped() {
        let (dir, terms, chats) = setup().await;
        let info = chats.create(ChatCreate { cwd: dir.path().display().to_string(), agent: "claude".into(), ..Default::default() }).unwrap();
        wait_for(&chats, info.id, |s| s.agent_session.is_some()).await;
        chats.send(info.id, "launch an agent", &[]).unwrap();
        wait_for(&chats, info.id, |s| s.status == "done" && s.subagents.first().is_some_and(|a| a.status == "running")).await;
        assert_eq!(terms.get(info.id).unwrap().info().subagents, 1);
        assert!(chats.stop_agent(info.id, "nope").is_err(), "an unknown agent");

        chats.stop_agent(info.id, "a1").unwrap();
        let st = wait_for(&chats, info.id, |s| s.subagents[0].status == "stopped").await;
        assert_eq!(st.subagents[0].ended_at, Some(1791970412270));
        assert_eq!(terms.get(info.id).unwrap().info().subagents, 0);
        assert!(chats.stop_agent(info.id, "a1").is_err(), "no longer running");
        chats.shutdown().await;
    }

    /// The agent states `agent.attention` raised for `id` since the last call.
    fn attention(events: &mut tokio::sync::broadcast::Receiver<Message>, id: TerminalId) -> Vec<AgentState> {
        let mut out = Vec::new();
        while let Ok(ev) = events.try_recv() {
            if let Message::Event { name, data } = ev
                && name == methods::EV_AGENT_ATTENTION
            {
                let a: methods::Attention = serde_json::from_value(data).unwrap();
                if a.terminal == id {
                    out.push(a.state);
                }
            }
        }
        out
    }

    #[tokio::test]
    async fn a_turn_is_not_done_while_its_subagents_run() {
        let (dir, terms, chats) = setup().await;
        let mut events = terms.subscribe_events();
        let info = chats.create(ChatCreate { cwd: dir.path().display().to_string(), agent: "claude".into(), ..Default::default() }).unwrap();
        wait_for(&chats, info.id, |s| s.agent_session.is_some()).await;
        chats.send(info.id, "launch an agent", &[]).unwrap();
        wait_for(&chats, info.id, |s| s.status == "done" && s.subagents.first().is_some_and(|a| a.status == "running")).await;
        assert_eq!(terms.get(info.id).unwrap().info().agent_state, AgentState::Working);
        assert_eq!(attention(&mut events, info.id), []);

        chats.stop_agent(info.id, "a1").unwrap();
        wait_for(&chats, info.id, |s| s.subagents[0].status == "stopped").await;
        assert_eq!(terms.get(info.id).unwrap().info().agent_state, AgentState::Done);
        assert_eq!(attention(&mut events, info.id), [AgentState::Done]);
        chats.shutdown().await;
    }

    #[tokio::test]
    async fn subagents_stop_with_their_agent_and_after_a_restart() {
        let (dir, terms, chats) = setup().await;
        let cwd = dir.path().display().to_string();
        let a = chats.create(ChatCreate { cwd: cwd.clone(), agent: "claude".into(), ..Default::default() }).unwrap();
        let b = chats.create(ChatCreate { cwd, agent: "claude".into(), ..Default::default() }).unwrap();
        for id in [a.id, b.id] {
            wait_for(&chats, id, |s| s.agent_session.is_some()).await;
            chats.send(id, "launch an agent", &[]).unwrap();
            wait_for(&chats, id, |s| s.subagents.first().is_some_and(|x| x.status == "running")).await;
        }
        // The agent process of `a` is stopped.
        terms.kill(a.id, false).unwrap();
        assert_eq!(chats.state(a.id).unwrap().subagents[0].status, "stopped");
        assert_eq!(terms.get(a.id).unwrap().info().subagents, 0);

        // The daemon restarts while `b`'s subagent runs.
        chats.save_all().unwrap();
        let terms2 = TerminalManager::new(dir.path().join("sock2"), terms.base_env().clone());
        let chats2 = ChatManager::new(terms2.clone(), dir.path().join("chats"));
        chats2.restore();
        assert_eq!(chats2.state(b.id).unwrap().subagents[0].status, "stopped");
        chats.shutdown().await;
    }

    /// A daemon on a fresh socket over the same chats directory, as after an update.
    fn restarted(dir: &Path, terms: &TerminalManager) -> Arc<ChatManager> {
        let terms2 = TerminalManager::new(dir.join("sock2"), terms.base_env().clone());
        let chats2 = ChatManager::new(terms2, dir.join("chats"));
        chats2.restore();
        chats2
    }

    /// A new Claude chat, blocked on what `text` makes the fake agent ask.
    async fn blocked_chat(dir: &Path, chats: &ChatManager, mode: Option<&str>, text: &str) -> TerminalId {
        let info = chats.create(ChatCreate { cwd: dir.display().to_string(), agent: "claude".into(), mode: mode.map(String::from), ..Default::default() }).unwrap();
        wait_for(chats, info.id, |s| s.agent_session.is_some()).await;
        chats.send(info.id, text, &[]).unwrap();
        wait_for(chats, info.id, |s| s.status == "blocked").await;
        info.id
    }

    /// The arguments of the fake agent's latest start.
    fn last_start(dir: &Path) -> String {
        std::fs::read_to_string(dir.join("claude-args")).unwrap().lines().last().unwrap().to_string()
    }

    fn last_user_text(st: &ChatState) -> &str {
        &st.items.iter().rev().find(|i| i.kind == "user").unwrap().text
    }

    fn tool_status(st: &ChatState, name: &str) -> String {
        st.items.iter().filter_map(|i| i.tool.as_ref()).find(|t| t.name == name).unwrap().status.clone()
    }

    #[tokio::test]
    async fn a_question_waits_through_a_daemon_restart_and_its_answer_resumes_claude() {
        let (dir, terms, chats) = setup().await;
        let id = blocked_chat(dir.path(), &chats, None, "ask me").await;
        chats.shutdown().await;

        let chats2 = restarted(dir.path(), &terms);
        let st = chats2.state(id).unwrap();
        assert_eq!(st.status, "blocked");
        assert_eq!(st.pending.iter().map(|p| (p.id.as_str(), p.summary.as_str())).collect::<Vec<_>>(), [("q1", "Which size?")]);
        assert_eq!(tool_status(&st, "AskUserQuestion"), "running");
        assert!(!st.items.iter().any(|i| i.text == "Interrupted by a daemon restart"));

        let answers = BTreeMap::from([("Which colours?".to_string(), "GitHub".to_string()), ("Which size?".to_string(), "Large".to_string())]);
        chats2.permission(id, "q1", "allow", None, Some(&answers), None).unwrap();
        let st = wait_for(&chats2, id, |s| s.status == "done").await;
        assert!(st.pending.is_empty());
        assert_eq!(tool_status(&st, "AskUserQuestion"), "ok");
        assert_eq!(last_user_text(&st), "Answers to your questions:\n\nWhich size?\nLarge\n\nWhich colours?\nGitHub");
        let start = last_start(dir.path());
        assert!(start.contains("--resume sess-1"), "{start}");
        chats2.shutdown().await;
    }

    #[tokio::test]
    async fn a_line_told_while_a_question_waits_goes_with_its_answer_after_a_restart() {
        let (dir, terms, chats) = setup().await;
        let info = chats.create(ChatCreate { cwd: dir.path().display().to_string(), agent: "claude".into(), session_id: Some("s-api".into()), ..Default::default() }).unwrap();
        wait_for(&chats, info.id, |s| s.agent_session.is_some()).await;
        chats.send(info.id, "ask me", &[]).unwrap();
        wait_for(&chats, info.id, |s| s.status == "blocked").await;
        chats.shutdown().await;

        let chats2 = restarted(dir.path(), &terms);
        chats2.tell_session("s-api", "Settings page changed since you last read it: /refs/settings-page");
        let answers = BTreeMap::from([("Which colours?".to_string(), "GitHub".to_string()), ("Which size?".to_string(), "Large".to_string())]);
        chats2.permission(info.id, "q1", "allow", None, Some(&answers), None).unwrap();
        let st = wait_for(&chats2, info.id, |s| s.status == "done").await;
        assert_eq!(last_user_text(&st), "Settings page changed since you last read it: /refs/settings-page\n\nAnswers to your questions:\n\nWhich size?\nLarge\n\nWhich colours?\nGitHub");
        chats2.shutdown().await;
    }

    #[tokio::test]
    async fn tool_permissions_and_subagent_asks_end_at_a_daemon_restart() {
        let (dir, terms, chats) = setup().await;
        let a = blocked_chat(dir.path(), &chats, None, "run a command").await;
        let b = blocked_chat(dir.path(), &chats, None, "agent asks").await;
        chats.shutdown().await;

        let chats2 = restarted(dir.path(), &terms);
        for id in [a, b] {
            let st = chats2.state(id).unwrap();
            assert_eq!(st.status, "idle");
            assert!(st.pending.is_empty(), "{:?}", st.pending);
            assert_eq!(st.items.last().unwrap().text, "Interrupted by a daemon restart");
        }
        chats2.shutdown().await;
    }

    #[tokio::test]
    async fn skipping_a_question_after_a_daemon_restart_tells_claude() {
        let (dir, terms, chats) = setup().await;
        let id = blocked_chat(dir.path(), &chats, None, "ask me").await;
        chats.shutdown().await;

        let chats2 = restarted(dir.path(), &terms);
        chats2.permission(id, "q1", "deny", Some("The user declined to answer the questions."), None, None).unwrap();
        let st = wait_for(&chats2, id, |s| s.status == "done").await;
        assert!(st.pending.is_empty());
        assert_eq!(tool_status(&st, "AskUserQuestion"), "denied");
        assert_eq!(last_user_text(&st), "The user declined to answer the questions.");
        let start = last_start(dir.path());
        assert!(start.contains("--resume sess-1"), "{start}");
        chats2.shutdown().await;
    }

    #[tokio::test]
    async fn stop_ends_a_question_kept_through_a_daemon_restart() {
        let (dir, terms, chats) = setup().await;
        let a = blocked_chat(dir.path(), &chats, None, "ask me").await;
        let b = blocked_chat(dir.path(), &chats, None, "ask me").await;
        chats.shutdown().await;

        let chats2 = restarted(dir.path(), &terms);
        // The + menu starts the agent of `b` while its question waits.
        chats2.mcp(b, "refresh", None).unwrap();
        wait_for(&chats2, b, |s| s.mcp_servers.is_some()).await;
        for id in [a, b] {
            chats2.interrupt(id).unwrap();
            let st = chats2.state(id).unwrap();
            assert_eq!(st.status, "idle");
            assert!(st.pending.is_empty());
            assert_eq!(tool_status(&st, "AskUserQuestion"), "error");
            assert_eq!(st.items.last().unwrap().text, "Interrupted");
        }
        chats2.shutdown().await;
    }

    /// A chat saved by a daemon from before `has_plan` still has its plan
    /// after a restart, in its state and its summary.
    #[tokio::test]
    async fn a_chat_saved_without_has_plan_has_its_plan_after_a_restart() {
        let (dir, terms, chats) = setup().await;
        let id = blocked_chat(dir.path(), &chats, Some("plan"), "propose a plan").await;
        chats.shutdown().await;
        let file = dir.path().join("chats").join(format!("{id}.json"));
        let mut saved: serde_json::Value = serde_json::from_slice(&std::fs::read(&file).unwrap()).unwrap();
        saved["state"].as_object_mut().unwrap().remove("has_plan");
        std::fs::write(&file, serde_json::to_vec(&saved).unwrap()).unwrap();

        let chats2 = restarted(dir.path(), &terms);
        assert!(chats2.state(id).unwrap().has_plan);
        assert_eq!(chats2.summaries().iter().map(|(i, st)| (*i, st.has_plan)).collect::<Vec<_>>(), [(id, true)]);
    }

    /// Another member's chat, from a daemon from before `has_plan`, goes
    /// on here with its plan (X73).
    #[tokio::test]
    async fn a_chat_continued_from_another_member_has_its_plan() {
        let (dir, _terms, chats) = setup().await;
        let history = ChatState {
            status: "done".into(),
            items: vec![crate::chat::tool_item("t2", "ExitPlanMode", serde_json::json!({ "plan": "Add a theme" }), "ok")],
            ..Default::default()
        };
        let info = chats.create_continuing(ChatCreate { cwd: dir.path().display().to_string(), agent: "claude".into(), ..Default::default() }, history).unwrap();
        assert!(chats.state(info.id).unwrap().has_plan);
        chats.shutdown().await;
    }

    /// Another member's chats, as a member that took the session over
    /// holds them (X73): same working folder, a manager of their own.
    fn elsewhere(dir: &Path, terms: &TerminalManager) -> Arc<ChatManager> {
        let terms2 = TerminalManager::new(dir.join("sock-elsewhere"), terms.base_env().clone());
        ChatManager::new(terms2, dir.join("chats-elsewhere"))
    }

    /// The texts of the messages the fake agent was sent, in order, after
    /// the first `skip`.
    fn sent_to_agent(dir: &Path, skip: usize) -> Vec<String> {
        let log = std::fs::read_to_string(dir.join("claude-user")).unwrap_or_default();
        log.lines()
            .skip(skip)
            .map(|l| {
                let v: serde_json::Value = serde_json::from_str(l).unwrap();
                v["message"]["content"][0]["text"].as_str().unwrap_or_default().to_string()
            })
            .collect()
    }

    async fn sent_within(dir: &Path, skip: usize, n: usize) -> Vec<String> {
        for _ in 0..200 {
            let sent = sent_to_agent(dir, skip);
            if sent.len() >= n {
                return sent;
            }
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
        panic!("the agent was sent {:?}", sent_to_agent(dir, skip));
    }

    const NOT_DELIVERED: &str = "Not delivered: Claude stopped before reading this message.";

    /// X73: a plan waiting for approval on the member it moved from waits
    /// here too, and no agent starts for it. Approving it resumes Claude in
    /// the mode chosen, with the move's note before the approval and the
    /// message queued meanwhile after it, still the same queued message.
    #[tokio::test]
    async fn a_plan_open_as_its_session_moves_waits_here_and_its_approval_goes_on_with_the_note_then_the_queued_message() {
        let (dir, terms, chats) = setup().await;
        let id = blocked_chat(dir.path(), &chats, Some("plan"), "propose a plan").await;
        chats.send(id, "queue this", &[]).unwrap();
        let moved = wait_for(&chats, id, |s| s.queued.len() == 1).await;
        let queued_id = moved.queued[0].id.clone();
        chats.shutdown().await;
        let before = sent_to_agent(dir.path(), 0).len();
        let starts = std::fs::read_to_string(dir.path().join("claude-args")).unwrap().lines().count();

        let here = elsewhere(dir.path(), &terms);
        let cwd = dir.path().display().to_string();
        let info = here.create_continuing(ChatCreate { cwd, agent: "claude".into(), mode: Some("plan".into()), ..Default::default() }, moved).unwrap();
        here.go_on(info.id, Some("This session moved.")).unwrap();
        let st = here.state(info.id).unwrap();
        assert_eq!(st.status, "blocked");
        assert_eq!(st.pending.iter().map(|p| (p.id.as_str(), p.tool.as_str())).collect::<Vec<_>>(), [("p1", "ExitPlanMode")]);
        assert_eq!(st.queued.iter().map(|q| q.text.as_str()).collect::<Vec<_>>(), ["queue this"]);
        assert!(!st.items.iter().any(|i| i.text == NOT_DELIVERED));
        assert_eq!(std::fs::read_to_string(dir.path().join("claude-args")).unwrap().lines().count(), starts, "an agent started before the answer");

        here.permission(info.id, "p1", "allow", None, None, Some("acceptEdits")).unwrap();
        assert_eq!(sent_within(dir.path(), before, 2).await, ["This session moved.\n\nI approve your plan. Go ahead with it.", "queue this"]);
        let start = last_start(dir.path());
        assert!(start.contains("--permission-mode acceptEdits --resume sess-1"), "{start}");
        let st = here.state(info.id).unwrap();
        assert_eq!(tool_status(&st, "ExitPlanMode"), "ok");
        assert_eq!(st.queued.iter().map(|q| q.id.as_str()).collect::<Vec<_>>(), [queued_id.as_str()]);
        here.shutdown().await;
    }

    /// X73: a question open as its session moves waits here, and its
    /// answers go to the resumed agent with the move's note before them.
    #[tokio::test]
    async fn a_question_open_as_its_session_moves_waits_here_and_its_answers_go_on_with_the_note() {
        let (dir, terms, chats) = setup().await;
        let id = blocked_chat(dir.path(), &chats, None, "ask me").await;
        let moved = chats.state(id).unwrap();
        chats.shutdown().await;
        let before = sent_to_agent(dir.path(), 0).len();

        let here = elsewhere(dir.path(), &terms);
        let cwd = dir.path().display().to_string();
        let id = here.create_continuing(ChatCreate { cwd, agent: "claude".into(), ..Default::default() }, moved).unwrap().id;
        here.go_on(id, Some("This session moved.")).unwrap();
        let st = here.state(id).unwrap();
        assert_eq!(st.status, "blocked");
        assert_eq!(st.pending.iter().map(|p| (p.id.as_str(), p.summary.as_str())).collect::<Vec<_>>(), [("q1", "Which size?")]);
        assert_eq!(tool_status(&st, "AskUserQuestion"), "running");
        assert_eq!(sent_to_agent(dir.path(), before), Vec::<String>::new());

        let answers = BTreeMap::from([("Which colours?".to_string(), "GitHub".to_string()), ("Which size?".to_string(), "Large".to_string())]);
        here.permission(id, "q1", "allow", None, Some(&answers), None).unwrap();
        assert_eq!(sent_within(dir.path(), before, 1).await, ["This session moved.\n\nAnswers to your questions:\n\nWhich size?\nLarge\n\nWhich colours?\nGitHub"]);
        let st = here.state(id).unwrap();
        assert!(st.pending.is_empty());
        assert_eq!(tool_status(&st, "AskUserQuestion"), "ok");
        assert!(last_start(dir.path()).contains("--resume sess-1"));
        here.shutdown().await;
    }

    /// X73: a tool's permission open as its session moves is not kept: the
    /// tool never ran, and the turn goes on with the move's note, so the
    /// agent asks for it again here. A subagent's ask ends with its
    /// subagent.
    #[tokio::test]
    async fn a_tool_permission_open_as_its_session_moves_is_asked_again_as_the_turn_goes_on() {
        let (dir, terms, chats) = setup().await;
        let a = blocked_chat(dir.path(), &chats, None, "run a command").await;
        let b = blocked_chat(dir.path(), &chats, None, "agent asks").await;
        let moved = [chats.state(a).unwrap(), chats.state(b).unwrap()];
        chats.shutdown().await;

        let here = elsewhere(dir.path(), &terms);
        for history in moved {
            let before = sent_to_agent(dir.path(), 0).len();
            let cwd = dir.path().display().to_string();
            let id = here.create_continuing(ChatCreate { cwd, agent: "claude".into(), ..Default::default() }, history).unwrap().id;
            let st = here.state(id).unwrap();
            assert_eq!(st.status, "idle");
            assert!(st.pending.is_empty(), "{:?}", st.pending);
            here.go_on(id, Some("This session moved.")).unwrap();
            assert_eq!(sent_within(dir.path(), before, 1).await, ["This session moved."]);
        }
        here.shutdown().await;
    }

    /// X73: messages queued during a turn its session's move cut off go to
    /// the agent here after the move's note, in order, each still queued
    /// as the same message: none is marked not delivered.
    #[tokio::test]
    async fn messages_queued_as_a_session_moves_go_to_the_agent_here_after_the_note_in_order() {
        let (dir, terms, chats) = setup().await;
        let info = chats.create(ChatCreate { cwd: dir.path().display().to_string(), agent: "claude".into(), ..Default::default() }).unwrap();
        wait_for(&chats, info.id, |s| s.agent_session.is_some()).await;
        chats.send(info.id, "run a long command", &[]).unwrap();
        chats.send(info.id, "queue this", &[]).unwrap();
        chats.send(info.id, "queue this too", &[]).unwrap();
        let moved = wait_for(&chats, info.id, |s| s.queued.len() == 2).await;
        assert_eq!(moved.status, "working");
        let ids: Vec<String> = moved.queued.iter().map(|q| q.id.clone()).collect();
        chats.shutdown().await;
        let before = sent_to_agent(dir.path(), 0).len();

        let here = elsewhere(dir.path(), &terms);
        let cwd = dir.path().display().to_string();
        let id = here.create_continuing(ChatCreate { cwd, agent: "claude".into(), ..Default::default() }, moved).unwrap().id;
        here.go_on(id, Some("This session moved.")).unwrap();
        assert_eq!(sent_within(dir.path(), before, 3).await, ["This session moved.", "queue this", "queue this too"]);
        let st = here.state(id).unwrap();
        assert_eq!(last_user_text(&st), "This session moved.");
        assert_eq!(st.queued.iter().map(|q| q.id.clone()).collect::<Vec<_>>(), ids);
        assert!(!st.items.iter().any(|i| i.text == NOT_DELIVERED));
        here.shutdown().await;
    }

    /// A chat continued here from another member's (X73), blocked on a
    /// plan with "queue this" and "queue this too" queued, after the move's
    /// note; and how many messages the fake agent was sent before.
    async fn moved_with_a_plan_and_two_queued(dir: &Path) -> (Arc<ChatManager>, TerminalId, usize) {
        let terms = TerminalManager::new(dir.join("sock"), fake_claude_env(dir));
        let there = ChatManager::new(terms.clone(), dir.join("chats"));
        let id = blocked_chat(dir, &there, Some("plan"), "propose a plan").await;
        there.send(id, "queue this", &[]).unwrap();
        there.send(id, "queue this too", &[]).unwrap();
        let moved = wait_for(&there, id, |s| s.queued.len() == 2).await;
        there.shutdown().await;
        let before = sent_to_agent(dir, 0).len();
        let here = elsewhere(dir, &terms);
        let cwd = dir.display().to_string();
        let id = here.create_continuing(ChatCreate { cwd, agent: "claude".into(), mode: Some("plan".into()), ..Default::default() }, moved).unwrap().id;
        here.go_on(id, Some("This session moved.")).unwrap();
        (here, id, before)
    }

    /// X73: Send now sends what a moved chat holds at once, after the
    /// move's note, in place of the plan's answer; a held message taken
    /// out of the queue never reaches the agent.
    #[tokio::test]
    async fn send_now_sends_what_a_moved_chat_holds_and_a_held_message_taken_out_never_goes() {
        let dir = tempfile::tempdir().unwrap();
        let (here, id, before) = moved_with_a_plan_and_two_queued(dir.path()).await;
        let second = here.state(id).unwrap().queued[1].id.clone();
        here.unqueue(id, &second).unwrap();
        assert_eq!(here.state(id).unwrap().queued.iter().map(|q| q.text.as_str()).collect::<Vec<_>>(), ["queue this"]);

        here.send_now(id, None).unwrap();
        assert_eq!(sent_within(dir.path(), before, 2).await, ["This session moved.", "queue this"]);
        let st = here.state(id).unwrap();
        assert!(st.pending.is_empty());
        assert_eq!(tool_status(&st, "ExitPlanMode"), "error");
        tokio::time::sleep(Duration::from_millis(200)).await;
        assert_eq!(sent_to_agent(dir.path(), before).len(), 2, "the message taken out went too");
        here.shutdown().await;
    }

    /// X73: Stop on a plan kept from the member it moved from ends it, and
    /// the messages held run as the next turn, after the move's note, as
    /// queued messages do after a stop (X49).
    #[tokio::test]
    async fn stop_on_a_moved_plan_ends_it_and_the_held_messages_run_next() {
        let dir = tempfile::tempdir().unwrap();
        let (here, id, before) = moved_with_a_plan_and_two_queued(dir.path()).await;
        here.interrupt(id).unwrap();
        assert_eq!(sent_within(dir.path(), before, 3).await, ["This session moved.", "queue this", "queue this too"]);
        let st = here.state(id).unwrap();
        assert!(st.pending.is_empty());
        assert!(st.items.iter().any(|i| i.text == "Interrupted"));
        here.shutdown().await;
    }

    /// X73: a message typed instead of the plan's answer drops the plan;
    /// the move's note and the held messages go before it.
    #[tokio::test]
    async fn a_message_typed_on_a_moved_plan_goes_after_the_note_and_the_held_messages() {
        let dir = tempfile::tempdir().unwrap();
        let (here, id, before) = moved_with_a_plan_and_two_queued(dir.path()).await;
        here.send(id, "do it differently", &[]).unwrap();
        assert_eq!(sent_within(dir.path(), before, 4).await, ["This session moved.", "queue this", "queue this too", "do it differently"]);
        assert!(here.state(id).unwrap().pending.is_empty());
        here.shutdown().await;
    }

    /// X73: a daemon restart on the member a session moved to keeps a plan
    /// kept from the move, its note and the messages held: the approval
    /// still goes with the note, then the held messages, none of them
    /// marked not delivered.
    #[tokio::test]
    async fn a_restart_after_a_move_keeps_the_plan_its_note_and_the_held_messages() {
        let dir = tempfile::tempdir().unwrap();
        let (here, id, before) = moved_with_a_plan_and_two_queued(dir.path()).await;
        here.shutdown().await;
        let terms = TerminalManager::new(dir.path().join("sock-again"), fake_claude_env(dir.path()));
        let again = ChatManager::new(terms, dir.path().join("chats-elsewhere"));
        again.restore();
        let st = again.state(id).unwrap();
        assert_eq!(st.status, "blocked");
        assert_eq!(st.pending.iter().map(|p| p.id.as_str()).collect::<Vec<_>>(), ["p1"]);
        assert_eq!(st.queued.iter().map(|q| q.text.as_str()).collect::<Vec<_>>(), ["queue this", "queue this too"]);
        assert!(!st.items.iter().any(|i| i.text == NOT_DELIVERED));

        again.permission(id, "p1", "allow", None, None, None).unwrap();
        assert_eq!(
            sent_within(dir.path(), before, 3).await,
            ["This session moved.\n\nI approve your plan. Go ahead with it.", "queue this", "queue this too"]
        );
        again.shutdown().await;
    }

    /// X73: Move now cuts a running turn off; a plan kept from an earlier
    /// move has no turn running, so it moves on still open, with its
    /// messages held, and no agent starts for it here.
    #[tokio::test]
    async fn move_now_leaves_a_plan_kept_from_a_move_open_to_move_on() {
        let dir = tempfile::tempdir().unwrap();
        let (here, id, before) = moved_with_a_plan_and_two_queued(dir.path()).await;
        let starts = std::fs::read_to_string(dir.path().join("claude-args")).unwrap().lines().count();
        here.cut_off(id).unwrap();
        let st = here.state(id).unwrap();
        assert_eq!(st.status, "blocked");
        assert_eq!(st.pending.iter().map(|p| p.id.as_str()).collect::<Vec<_>>(), ["p1"]);
        assert_eq!(st.queued.len(), 2);
        tokio::time::sleep(Duration::from_millis(200)).await;
        assert_eq!(sent_to_agent(dir.path(), before), Vec::<String>::new());
        assert_eq!(std::fs::read_to_string(dir.path().join("claude-args")).unwrap().lines().count(), starts);
        here.shutdown().await;
    }

    /// X73: a chat brought back with messages queued, and no note (typing
    /// or Move now brings it, no sleep cut it off), sends them first, in
    /// order, then the message typed.
    #[tokio::test]
    async fn a_brought_chat_sends_its_queued_messages_before_the_one_typed() {
        let (dir, terms, chats) = setup().await;
        let info = chats.create(ChatCreate { cwd: dir.path().display().to_string(), agent: "claude".into(), ..Default::default() }).unwrap();
        wait_for(&chats, info.id, |s| s.agent_session.is_some()).await;
        chats.send(info.id, "run a long command", &[]).unwrap();
        chats.send(info.id, "queue this", &[]).unwrap();
        chats.send(info.id, "queue this too", &[]).unwrap();
        let moved = wait_for(&chats, info.id, |s| s.queued.len() == 2).await;
        chats.shutdown().await;
        let before = sent_to_agent(dir.path(), 0).len();

        let here = elsewhere(dir.path(), &terms);
        let cwd = dir.path().display().to_string();
        let id = here.create_continuing(ChatCreate { cwd, agent: "claude".into(), ..Default::default() }, moved).unwrap().id;
        here.go_on(id, None).unwrap();
        here.send(id, "and the docs", &[]).unwrap();
        assert_eq!(sent_within(dir.path(), before, 3).await, ["queue this", "queue this too", "and the docs"]);
        assert!(!here.state(id).unwrap().items.iter().any(|i| i.text == NOT_DELIVERED));
        here.shutdown().await;
    }

    #[tokio::test]
    async fn a_plan_rejected_after_a_daemon_restart_is_kept_as_rejected() {
        let (dir, terms, chats) = setup().await;
        let plans = Arc::new(crate::artifact::Plans::new(&dir.path().join("home")));
        chats.keep_plans(plans.clone());
        let info = chats.create(ChatCreate { cwd: dir.path().display().to_string(), agent: "claude".into(), mode: Some("plan".into()), session_id: Some("a1b2c3d4e5f6".into()), ..Default::default() }).unwrap();
        wait_for(&chats, info.id, |s| s.agent_session.is_some()).await;
        chats.send(info.id, "propose a plan", &[]).unwrap();
        wait_for(&chats, info.id, |s| s.status == "blocked").await;
        chats.shutdown().await;

        let chats2 = restarted(dir.path(), &terms);
        chats2.keep_plans(plans.clone());
        chats2.permission(info.id, "p1", "deny", Some("Keep planning: smaller steps"), None, None).unwrap();
        wait_for(&chats2, info.id, |s| tool_status(s, "ExitPlanMode") == "denied").await;
        let plan = plans.plan("plan:a1b2c3d4e5f6:sess-1").unwrap().unwrap();
        assert_eq!(plan.versions.iter().map(|v| v.state).collect::<Vec<_>>(), [crate::artifact::VersionState::Rejected]);
        chats2.shutdown().await;
    }

    #[tokio::test]
    async fn a_plan_approved_after_a_daemon_restart_resumes_claude_in_the_chosen_mode() {
        let (dir, terms, chats) = setup().await;
        let id = blocked_chat(dir.path(), &chats, Some("plan"), "propose a plan").await;
        chats.shutdown().await;

        let chats2 = restarted(dir.path(), &terms);
        let st = chats2.state(id).unwrap();
        assert_eq!(st.status, "blocked");
        assert_eq!(st.pending.iter().map(|p| (p.id.as_str(), p.tool.as_str())).collect::<Vec<_>>(), [("p1", "ExitPlanMode")]);

        chats2.permission(id, "p1", "allow", None, None, Some("acceptEdits")).unwrap();
        let st = wait_for(&chats2, id, |s| s.status == "done").await;
        assert!(st.pending.is_empty());
        assert_eq!(st.mode.as_deref(), Some("acceptEdits"));
        assert_eq!(tool_status(&st, "ExitPlanMode"), "ok");
        assert_eq!(last_user_text(&st), "I approve your plan. Go ahead with it.");
        let start = last_start(dir.path());
        assert!(start.contains("--permission-mode acceptEdits --resume sess-1"), "{start}");
        chats2.shutdown().await;
    }

    #[tokio::test]
    async fn a_plan_approved_to_ask_before_edits_after_a_daemon_restart_resumes_claude_in_manual() {
        let (dir, terms, chats) = setup().await;
        let id = blocked_chat(dir.path(), &chats, Some("plan"), "propose a plan").await;
        chats.shutdown().await;

        let chats2 = restarted(dir.path(), &terms);
        chats2.permission(id, "p1", "allow", None, None, None).unwrap();
        let st = wait_for(&chats2, id, |s| s.status == "done").await;
        assert_eq!(st.mode.as_deref(), Some("manual"));
        let start = last_start(dir.path());
        assert!(start.contains("--permission-mode manual --resume sess-1"), "{start}");
        chats2.shutdown().await;
    }

    #[tokio::test]
    async fn approving_a_plan_proposed_again_after_a_daemon_restart_closes_the_new_call() {
        let (dir, terms, chats) = setup().await;
        let id = blocked_chat(dir.path(), &chats, Some("plan"), "propose a plan").await;
        chats.permission(id, "p1", "deny", Some("Think again"), None, None).unwrap();
        // The same plan comes back as a new call.
        chats.send(id, "propose it again", &[]).unwrap();
        wait_for(&chats, id, |s| s.status == "blocked").await;
        chats.shutdown().await;

        let chats2 = restarted(dir.path(), &terms);
        chats2.permission(id, "p2", "allow", None, None, Some("acceptEdits")).unwrap();
        let st = wait_for(&chats2, id, |s| s.status == "done").await;
        let status = |id: &str| st.items.iter().find(|i| i.id == id).and_then(|i| i.tool.as_ref()).unwrap().status.clone();
        assert_eq!((status("t2").as_str(), status("t4").as_str()), ("denied", "ok"));
        chats2.shutdown().await;
    }

    #[tokio::test]
    async fn plan_feedback_after_a_daemon_restart_reaches_claude_still_in_plan_mode() {
        let (dir, terms, chats) = setup().await;
        let id = blocked_chat(dir.path(), &chats, Some("plan"), "propose a plan").await;
        chats.shutdown().await;

        let chats2 = restarted(dir.path(), &terms);
        chats2.permission(id, "p1", "deny", Some("Use a feature flag instead"), None, None).unwrap();
        let st = wait_for(&chats2, id, |s| s.status == "done").await;
        assert_eq!(st.mode.as_deref(), Some("plan"));
        assert_eq!(tool_status(&st, "ExitPlanMode"), "denied");
        assert_eq!(last_user_text(&st), "Use a feature flag instead");
        let start = last_start(dir.path());
        assert!(start.contains("--permission-mode plan --resume sess-1"), "{start}");
        chats2.shutdown().await;
    }

    #[tokio::test]
    async fn a_new_message_instead_of_an_answer_after_a_daemon_restart_drops_the_question() {
        let (dir, terms, chats) = setup().await;
        let id = blocked_chat(dir.path(), &chats, None, "ask me").await;
        chats.shutdown().await;

        let chats2 = restarted(dir.path(), &terms);
        chats2.send(id, "never mind, use Mono", &[]).unwrap();
        let st = wait_for(&chats2, id, |s| s.status == "done").await;
        assert!(st.pending.is_empty());
        assert_eq!(tool_status(&st, "AskUserQuestion"), "error");
        let texts: Vec<&str> = st.items.iter().filter(|i| i.kind == "system").map(|i| i.text.as_str()).collect();
        assert!(texts.is_empty(), "{texts:?}");
        assert_eq!(last_user_text(&st), "never mind, use Mono");
        chats2.shutdown().await;
    }

    #[tokio::test]
    async fn a_missing_agent_shows_an_error() {
        let (dir, _terms, chats) = setup().await;
        let info = chats.create(ChatCreate { cwd: dir.path().display().to_string(), agent: "codex".into(), ..Default::default() }).unwrap();
        let st = chats.state(info.id).unwrap();
        assert_eq!(st.status, "error");
        assert!(st.items[0].text.contains("codex not found"));
    }

    /// A chat whose agent left a server running in a process group of its
    /// own, and that server's pid (X79).
    async fn agent_with_a_server(chats: &ChatManager, cwd: &Path) -> (TerminalId, nix::unistd::Pid) {
        agent_with(chats, cwd, "start a server").await
    }

    /// [`agent_with_a_server`], the agent asked with `ask`.
    async fn agent_with(chats: &ChatManager, cwd: &Path, ask: &str) -> (TerminalId, nix::unistd::Pid) {
        let id = chats.create(ChatCreate { cwd: cwd.display().to_string(), agent: "claude".into(), ..Default::default() }).unwrap().id;
        wait_for(chats, id, |s| s.agent_session.is_some()).await;
        chats.send(id, ask, &[]).unwrap();
        wait_for(chats, id, |s| s.status == "done").await;
        let pid = std::fs::read_to_string(cwd.join("server.pid")).unwrap().trim().parse().unwrap();
        (id, nix::unistd::Pid::from_raw(pid))
    }

    /// Waits up to `secs` for process `pid` to be gone.
    async fn gone_within(pid: nix::unistd::Pid, secs: u64) -> bool {
        let end = Instant::now() + Duration::from_secs(secs);
        while Instant::now() < end {
            if nix::sys::signal::kill(pid, None).is_err() {
                return true;
            }
            tokio::time::sleep(Duration::from_millis(100)).await;
        }
        let _ = nix::sys::signal::kill(pid, nix::sys::signal::Signal::SIGKILL);
        false
    }

    #[tokio::test]
    async fn stopping_a_chat_stops_what_its_agent_left_running() {
        let (dir, terms, chats) = setup().await;
        let (id, server) = agent_with_a_server(&chats, dir.path()).await;
        terms.kill(id, false).unwrap();
        assert!(gone_within(server, 8).await, "the agent's server is still running");
    }

    #[tokio::test]
    async fn an_agent_that_exits_leaves_nothing_running() {
        let (dir, _terms, chats) = setup().await;
        let (id, server) = agent_with_a_server(&chats, dir.path()).await;
        // The turn that started the server has ended: no wait for a periodic look.
        chats.send(id, "crash now", &[]).unwrap();
        assert!(gone_within(server, 8).await, "the agent's server outlived the agent");
    }

    #[tokio::test]
    async fn new_settings_restart_the_agent_but_keep_what_it_left_running() {
        let (dir, terms, chats) = setup().await;
        let (id, server) = agent_with_a_server(&chats, dir.path()).await;
        // A new model restarts the agent before the next message.
        chats.settings(id, Some("opus".into()), None, None).unwrap();
        chats.send(id, "hi", &[]).unwrap();
        wait_for(&chats, id, |s| s.items.iter().any(|i| i.kind == "assistant" && i.text == "hello")).await;
        // Past the old agent's SIGTERM grace and SIGKILL.
        tokio::time::sleep(Duration::from_millis(4500)).await;
        assert!(nix::sys::signal::kill(server, None).is_ok(), "the restart ended the agent's server");
        // It still belongs to the chat, and ends with it.
        terms.kill(id, false).unwrap();
        assert!(gone_within(server, 8).await, "the server outlived the restarted agent's chat");
    }

    /// On worker threads, as in the daemon: the agent's exit is seen while
    /// its reply is still being read.
    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    async fn a_long_reply_is_read_to_its_end_though_the_agent_exits_before_it_is() {
        let (dir, _terms, chats) = setup().await;
        let id = chats.create(ChatCreate { cwd: dir.path().display().to_string(), agent: "claude".into(), ..Default::default() }).unwrap().id;
        wait_for(&chats, id, |s| s.agent_session.is_some()).await;
        chats.send(id, "write a long reply and exit", &[]).unwrap();
        // Each of the reply's 1000 changes of mode saves the whole chat, its
        // 100 KB text too: about 15 s under build load, and over a minute
        // at load 47-61, where 3 runs in 108 were still reading at 60 s.
        let end = Instant::now() + Duration::from_secs(180);
        let st = loop {
            let st = chats.state(id).unwrap();
            if matches!(st.status.as_str(), "done" | "error") || Instant::now() > end {
                break st;
            }
            tokio::time::sleep(Duration::from_millis(50)).await;
        };
        let last = st.items.last().map(|i| (i.kind.as_str(), i.text.as_str()));
        assert_eq!((st.status.as_str(), last), ("done", Some(("assistant", "The end."))));
    }

    #[tokio::test]
    async fn what_an_agent_left_running_ends_with_its_chat_after_a_restart_that_failed() {
        let (dir, terms, chats) = setup().await;
        let (id, server) = agent_with_a_server(&chats, dir.path()).await;
        chats.settings(id, Some("opus".into()), None, None).unwrap();
        // The restarted agent cannot start: `claude` is gone from PATH.
        std::fs::remove_file(dir.path().join("bin/claude")).unwrap();
        assert!(chats.send(id, "hi", &[]).is_err(), "an agent started without claude");
        terms.kill(id, false).unwrap();
        assert!(gone_within(server, 8).await, "the server outlived its chat");
    }

    #[tokio::test]
    async fn an_agent_that_exits_leaves_nothing_running_though_its_server_keeps_writing() {
        let (dir, _terms, chats) = setup().await;
        let (id, server) = agent_with(&chats, dir.path(), "start a chatty server").await;
        chats.send(id, "crash now", &[]).unwrap();
        assert!(gone_within(server, 8).await, "the agent's server outlived the agent");
    }

    #[tokio::test]
    async fn the_daemon_stops_only_once_a_just_stopped_agents_server_is_gone() {
        let (dir, terms, chats) = setup().await;
        let (id, server) = agent_with_a_server(&chats, dir.path()).await;
        // Stopped a moment before the daemon stops: its SIGKILL is still to come.
        terms.kill(id, false).unwrap();
        chats.shutdown().await;
        assert!(gone_within(server, 1).await, "the stopped agent's server outlived the daemon");
    }

    /// The process chat `id`'s agent runs as.
    fn agent_pid(terms: &TerminalManager, id: TerminalId) -> nix::unistd::Pid {
        nix::unistd::Pid::from_raw(terms.get(id).unwrap().info().pid.expect("no agent runs") as i32)
    }

    /// Each start of the fake `claude` in `dir`, as its arguments.
    fn starts(dir: &Path) -> Vec<String> {
        std::fs::read_to_string(dir.join("claude-args")).unwrap().lines().map(String::from).collect()
    }

    /// X113: a daemon started at system start runs outside any login
    /// session, where Claude cannot read its sign-in from the Keychain.
    #[tokio::test]
    async fn a_chat_waiting_for_login_holds_its_message_and_starts_no_agent() {
        let (dir, _terms, chats) = setup().await;
        chats.wait_for_login();
        let id = chats.create(ChatCreate { cwd: dir.path().display().to_string(), agent: "claude".into(), ..Default::default() }).unwrap().id;
        // A new chat says so before its first message.
        assert_eq!(chats.state(id).unwrap().status, "waiting_for_login");
        chats.send(id, "hi", &[]).unwrap();
        let st = chats.state(id).unwrap();
        assert_eq!(st.status, "waiting_for_login");
        assert_eq!(st.queued.iter().map(|q| q.text.as_str()).collect::<Vec<_>>(), ["hi"]);
        tokio::time::sleep(Duration::from_millis(300)).await;
        assert!(!dir.path().join("claude-args").exists(), "no agent started");
    }

    /// X113: before login nothing may start Claude, and what the user did
    /// is never lost to a refused start: Send now is refused, the message
    /// stays held.
    #[tokio::test]
    async fn send_now_before_login_is_refused_and_the_message_stays_held() {
        let (dir, _terms, chats) = setup().await;
        chats.wait_for_login();
        let id = chats.create(ChatCreate { cwd: dir.path().display().to_string(), agent: "claude".into(), ..Default::default() }).unwrap().id;
        chats.send(id, "hi", &[]).unwrap();
        let held = chats.state(id).unwrap().queued[0].id.clone();
        let refused = chats.send_now(id, Some(&held)).unwrap_err().to_string();
        assert_eq!(refused, "Claude starts once you log in on this Mac");
        let st = chats.state(id).unwrap();
        assert_eq!(st.status, "waiting_for_login");
        assert_eq!(st.queued.iter().map(|q| q.text.as_str()).collect::<Vec<_>>(), ["hi"]);
        assert!(!dir.path().join("claude-args").exists(), "no agent started");
    }

    /// X113: a chat moved here before login keeps the move's note, which the
    /// daemon a login starts sends first.
    #[tokio::test]
    async fn a_moves_note_before_login_is_sent_after_login() {
        let (dir, _terms, chats) = setup().await;
        chats.wait_for_login();
        let id = chats.create(ChatCreate { cwd: dir.path().display().to_string(), agent: "claude".into(), ..Default::default() }).unwrap().id;
        chats.go_on(id, Some("You moved to studio-mini")).unwrap();
        assert_eq!(chats.state(id).unwrap().status, "waiting_for_login");
        chats.shutdown().await;

        let terms = TerminalManager::new(dir.path().join("sock-at-login"), fake_claude_env(dir.path()));
        let at_login = ChatManager::new(terms, dir.path().join("chats"));
        at_login.restore();
        at_login.start_waiting();
        let st = wait_for(&at_login, id, |s| s.status == "done").await;
        let users: Vec<_> = st.items.iter().filter(|i| i.kind == "user").map(|i| i.text.as_str()).collect();
        assert_eq!(users, ["You moved to studio-mini"]);
    }

    /// X113: a chat restored by a daemon started at system start waits for
    /// login too, and one that held nothing is idle again after login,
    /// with no agent started for it.
    #[tokio::test]
    async fn a_restored_chat_waits_for_login_and_is_idle_again_after_it() {
        let (dir, _terms, chats) = setup().await;
        chats.wait_for_login();
        let id = chats.create(ChatCreate { cwd: dir.path().display().to_string(), agent: "claude".into(), ..Default::default() }).unwrap().id;
        chats.shutdown().await;

        let terms = TerminalManager::new(dir.path().join("sock-at-boot"), fake_claude_env(dir.path()));
        let at_boot = ChatManager::new(terms, dir.path().join("chats"));
        at_boot.wait_for_login();
        at_boot.restore();
        assert_eq!(at_boot.state(id).unwrap().status, "waiting_for_login");
        at_boot.shutdown().await;

        let terms = TerminalManager::new(dir.path().join("sock-at-login"), fake_claude_env(dir.path()));
        let at_login = ChatManager::new(terms, dir.path().join("chats"));
        at_login.restore();
        at_login.start_waiting();
        assert_eq!(at_login.state(id).unwrap().status, "idle");
        tokio::time::sleep(Duration::from_millis(300)).await;
        assert!(!dir.path().join("claude-args").exists(), "no agent started");
    }

    /// X113: the daemon a login starts takes the chats over from disk, and
    /// a message that waited for login gets its answer.
    #[tokio::test]
    async fn a_chat_that_waited_for_login_is_answered_by_the_daemon_a_login_starts() {
        let (dir, _terms, chats) = setup().await;
        chats.wait_for_login();
        let id = chats.create(ChatCreate { cwd: dir.path().display().to_string(), agent: "claude".into(), ..Default::default() }).unwrap().id;
        chats.send(id, "hi", &[]).unwrap();
        chats.shutdown().await;

        let terms = TerminalManager::new(dir.path().join("sock-at-login"), fake_claude_env(dir.path()));
        let at_login = ChatManager::new(terms, dir.path().join("chats"));
        assert_eq!(at_login.restore(), 1);
        at_login.start_waiting();
        let st = wait_for(&at_login, id, |s| s.status == "done").await;
        let users: Vec<_> = st.items.iter().filter(|i| i.kind == "user").map(|i| i.text.as_str()).collect();
        assert_eq!(users, ["hi"]);
        assert!(st.items.iter().any(|i| i.kind == "assistant" && i.text == "hello"), "{:?}", st.items);
        assert!(st.queued.is_empty());
        assert_eq!(starts(dir.path()).len(), 1);
    }

    #[tokio::test]
    async fn an_idle_agent_rests_and_the_next_message_resumes_it() {
        let (dir, terms, chats) = setup().await;
        let id = chats.create(ChatCreate { cwd: dir.path().display().to_string(), agent: "claude".into(), ..Default::default() }).unwrap().id;
        wait_for(&chats, id, |s| s.agent_session.is_some()).await;
        chats.send(id, "hi", &[]).unwrap();
        wait_for(&chats, id, |s| s.status == "done").await;
        let agent = agent_pid(&terms, id);
        chats.set_rest_after(Duration::from_millis(300));
        assert!(gone_within(agent, 8).await, "the idle agent still runs");
        let st = chats.state(id).unwrap();
        let last = st.items.last().map(|i| (i.kind.as_str(), i.text.as_str()));
        assert_eq!(last, Some(("system", "Resting after a day without messages; the next message wakes it")));
        chats.send(id, "again", &[]).unwrap();
        // The fake `claude` answers every message as m1, so its answer
        // replaces the first one in place.
        let st = wait_for(&chats, id, |s| s.status == "done").await;
        let users: Vec<_> = st.items.iter().filter(|i| i.kind == "user").map(|i| i.text.as_str()).collect();
        assert_eq!(users, ["hi", "again"]);
        let starts = starts(dir.path());
        assert_eq!(starts.len(), 2, "{starts:?}");
        assert!(starts[1].contains("--resume sess-1"), "{}", starts[1]);
    }

    /// X33: an agent whose login failed stops, so the next message starts
    /// a new one that reads the profile's login as it is then: signing in
    /// in between is all it takes to go on.
    #[tokio::test]
    async fn an_agent_whose_login_failed_stops_and_the_next_message_starts_a_new_one() {
        let (dir, terms, chats) = setup().await;
        let id = chats.create(ChatCreate { cwd: dir.path().display().to_string(), agent: "claude".into(), ..Default::default() }).unwrap().id;
        wait_for(&chats, id, |s| s.agent_session.is_some()).await;
        chats.send(id, "sign me out", &[]).unwrap();
        let st = wait_for(&chats, id, |s| s.status == "error").await;
        let last = st.items.last().map(|i| (i.text.as_str(), i.cause.as_deref()));
        assert_eq!(last, Some(("Not logged in · Please run /login", Some("authentication_failed"))));
        let agent = agent_pid(&terms, id);
        assert!(gone_within(agent, 8).await, "the agent whose login failed still runs");
        chats.send(id, "continue", &[]).unwrap();
        let st = wait_for(&chats, id, |s| s.status == "done").await;
        assert_eq!(st.items.last().map(|i| i.text.as_str()), Some("hello"));
        let starts = starts(dir.path());
        assert_eq!(starts.len(), 2, "{starts:?}");
        assert!(starts[1].contains("--resume sess-1"), "{}", starts[1]);
    }

    /// X33: only the agent whose login failed stops. One started after it
    /// for another reason, such as the MCP list (X143), runs on.
    #[tokio::test]
    async fn an_agent_started_after_a_failed_login_is_not_stopped() {
        let (dir, terms, chats) = setup().await;
        let id = chats.create(ChatCreate { cwd: dir.path().display().to_string(), agent: "claude".into(), ..Default::default() }).unwrap().id;
        wait_for(&chats, id, |s| s.agent_session.is_some()).await;
        chats.send(id, "sign me out", &[]).unwrap();
        wait_for(&chats, id, |s| s.status == "error").await;
        assert!(gone_within(agent_pid(&terms, id), 8).await, "the agent whose login failed still runs");
        chats.mcp(id, "refresh", None).unwrap();
        let agent = agent_pid(&terms, id);
        tokio::time::sleep(Duration::from_millis(4500)).await;
        assert!(nix::sys::signal::kill(agent, None).is_ok(), "the agent started for the MCP list was stopped");
        assert_eq!(starts(dir.path()).len(), 2);
    }

    /// Asks a new chat's agent `ask` and waits until `ready`; then lets
    /// agents rest after 300 ms and gives the chat once two looks at it
    /// have passed, in which an idle agent would have rested.
    async fn asked_and_left(chats: &ChatManager, cwd: &Path, ask: &str, ready: impl Fn(&ChatState) -> bool) -> TerminalId {
        let id = chats.create(ChatCreate { cwd: cwd.display().to_string(), agent: "claude".into(), ..Default::default() }).unwrap().id;
        wait_for(chats, id, |s| s.agent_session.is_some()).await;
        chats.send(id, ask, &[]).unwrap();
        wait_for(chats, id, ready).await;
        chats.set_rest_after(Duration::from_millis(300));
        tokio::time::sleep(Duration::from_millis(4500)).await;
        id
    }

    #[tokio::test]
    async fn a_working_agent_does_not_rest() {
        let (dir, terms, chats) = setup().await;
        let id = asked_and_left(&chats, dir.path(), "run a long command", |s| s.items.iter().any(|i| i.tool.is_some())).await;
        assert!(nix::sys::signal::kill(agent_pid(&terms, id), None).is_ok(), "the working agent rested");
        assert_eq!(starts(dir.path()).len(), 1);
    }

    #[tokio::test]
    async fn an_agent_waiting_for_an_answer_does_not_rest() {
        let (dir, terms, chats) = setup().await;
        let id = asked_and_left(&chats, dir.path(), "run a command", |s| !s.pending.is_empty()).await;
        assert!(nix::sys::signal::kill(agent_pid(&terms, id), None).is_ok(), "the agent waiting for an answer rested");
        assert_eq!(starts(dir.path()).len(), 1);
    }

    #[tokio::test]
    async fn an_agent_with_a_running_subagent_does_not_rest() {
        let (dir, terms, chats) = setup().await;
        let id = asked_and_left(&chats, dir.path(), "launch an agent", |s| s.status == "done" && !s.subagents.is_empty()).await;
        assert!(nix::sys::signal::kill(agent_pid(&terms, id), None).is_ok(), "the agent with a running subagent rested");
        assert_eq!(starts(dir.path()).len(), 1);
    }

    #[tokio::test]
    async fn an_agent_with_a_queued_message_does_not_rest() {
        let (dir, terms, chats) = setup().await;
        let id = holding_a_queued_message(&chats, dir.path()).await;
        // The turn ends before Claude reads the messages queued during it.
        chats.send(id, "end the turn", &[]).unwrap();
        wait_for(&chats, id, |s| s.status == "done" && !s.queued.is_empty()).await;
        let agent = agent_pid(&terms, id);
        chats.set_rest_after(Duration::from_millis(300));
        tokio::time::sleep(Duration::from_millis(4500)).await;
        assert!(nix::sys::signal::kill(agent, None).is_ok(), "the agent with a queued message rested");
        assert_eq!(starts(dir.path()).len(), 1);
    }

    #[tokio::test]
    async fn an_agent_kept_busy_with_messages_does_not_rest() {
        let (dir, terms, chats) = setup().await;
        let id = chats.create(ChatCreate { cwd: dir.path().display().to_string(), agent: "claude".into(), ..Default::default() }).unwrap().id;
        wait_for(&chats, id, |s| s.agent_session.is_some()).await;
        let agent = agent_pid(&terms, id);
        chats.set_rest_after(Duration::from_millis(1500));
        // A message every 0.6 s for longer than two looks.
        for _ in 0..7 {
            chats.send(id, "hi", &[]).unwrap();
            wait_for(&chats, id, |s| s.status == "done").await;
            tokio::time::sleep(Duration::from_millis(600)).await;
        }
        assert!(nix::sys::signal::kill(agent, None).is_ok(), "the agent rested while written to");
        assert_eq!(starts(dir.path()).len(), 1);
        // Once the messages stop, it rests.
        assert!(gone_within(agent, 8).await, "the agent never rested");
    }

    #[tokio::test]
    async fn an_agent_frozen_while_the_mac_sleeps_rests_only_once_it_thaws() {
        let (dir, terms, chats) = setup().await;
        let id = chats.create(ChatCreate { cwd: dir.path().display().to_string(), agent: "claude".into(), ..Default::default() }).unwrap().id;
        wait_for(&chats, id, |s| s.agent_session.is_some()).await;
        chats.send(id, "hi", &[]).unwrap();
        wait_for(&chats, id, |s| s.status == "done").await;
        let agent = agent_pid(&terms, id);
        assert!(chats.freeze(id, true));
        chats.set_rest_after(Duration::from_millis(300));
        tokio::time::sleep(Duration::from_millis(4500)).await;
        assert_eq!(terms.get(id).unwrap().info().pid, Some(agent.as_raw() as u32), "the frozen agent rested");
        assert!(chats.freeze(id, false));
        assert!(gone_within(agent, 8).await, "the thawed agent never rested");
    }

    #[tokio::test]
    async fn new_settings_do_not_keep_an_idle_agent_awake() {
        let (dir, terms, chats) = setup().await;
        let id = chats.create(ChatCreate { cwd: dir.path().display().to_string(), agent: "claude".into(), ..Default::default() }).unwrap().id;
        wait_for(&chats, id, |s| s.agent_session.is_some()).await;
        chats.send(id, "hi", &[]).unwrap();
        wait_for(&chats, id, |s| s.status == "done").await;
        let agent = agent_pid(&terms, id);
        chats.set_rest_after(Duration::from_millis(300));
        // New settings every 0.1 s for longer than two looks: they apply
        // from the next message, and the agent is as idle as before.
        let end = Instant::now() + Duration::from_millis(4500);
        while Instant::now() < end {
            chats.settings(id, Some("opus".into()), None, None).unwrap();
            tokio::time::sleep(Duration::from_millis(100)).await;
        }
        assert!(gone_within(agent, 1).await, "new settings kept the idle agent awake");
    }

    #[tokio::test]
    async fn a_resting_agents_server_keeps_running_and_ends_when_the_chat_stops() {
        let (dir, terms, chats) = setup().await;
        let (id, server) = agent_with_a_server(&chats, dir.path()).await;
        let agent = agent_pid(&terms, id);
        chats.set_rest_after(Duration::from_millis(300));
        assert!(gone_within(agent, 8).await, "the idle agent still runs");
        // Past the agent's SIGTERM grace and SIGKILL.
        tokio::time::sleep(Duration::from_millis(4500)).await;
        assert!(nix::sys::signal::kill(server, None).is_ok(), "resting ended the agent's server");
        terms.kill(id, false).unwrap();
        assert!(gone_within(server, 8).await, "the server outlived the resting agent's chat");
    }

    #[tokio::test]
    async fn a_resting_agents_server_ends_with_the_agent_that_resumes() {
        let (dir, terms, chats) = setup().await;
        let (id, server) = agent_with_a_server(&chats, dir.path()).await;
        let agent = agent_pid(&terms, id);
        chats.set_rest_after(Duration::from_millis(300));
        assert!(gone_within(agent, 8).await, "the idle agent still runs");
        chats.set_rest_after(REST_AFTER);
        chats.send(id, "hi", &[]).unwrap();
        wait_for(&chats, id, |s| s.status == "done").await;
        assert!(nix::sys::signal::kill(server, None).is_ok(), "resuming ended the agent's server");
        chats.send(id, "crash now", &[]).unwrap();
        assert!(gone_within(server, 8).await, "the server outlived the agent that resumed");
    }

    #[tokio::test]
    async fn the_daemon_stops_only_once_a_resting_agents_server_is_gone() {
        let (dir, terms, chats) = setup().await;
        let (id, server) = agent_with_a_server(&chats, dir.path()).await;
        let agent = agent_pid(&terms, id);
        chats.set_rest_after(Duration::from_millis(300));
        assert!(gone_within(agent, 8).await, "the idle agent still runs");
        chats.shutdown().await;
        // Gone by then, but for the moment launchd takes to reap it.
        assert!(gone_within(server, 1).await, "the resting agent's server outlived the daemon");
    }

    #[tokio::test]
    async fn what_a_resting_agent_left_stays_recorded() {
        let (dir, terms, chats) = setup().await;
        let path = dir.path().join("d.leftovers.json");
        chats.record_leftovers(path.clone(), Default::default());
        let (id, server) = agent_with_a_server(&chats, dir.path()).await;
        let agent = agent_pid(&terms, id);
        chats.set_rest_after(Duration::from_millis(300));
        assert!(gone_within(agent, 8).await, "the idle agent still runs");
        // Looks after the resting agent itself is gone.
        tokio::time::sleep(Duration::from_millis(4500)).await;
        assert!(recorded(&path).contains(&server.as_raw()), "a crash now would leave the server running");
        terms.kill(id, false).unwrap();
        assert!(gone_within(server, 8).await);
    }

    /// The pids the leftovers file at `path` names among its processes.
    fn recorded(path: &Path) -> Vec<i32> {
        let left: crate::leftovers::Leftovers = std::fs::read(path).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default();
        left.processes.iter().map(|p| p.pid as i32).collect()
    }

    #[tokio::test]
    async fn what_a_stopped_agent_left_stays_recorded_until_it_is_gone() {
        let (dir, terms, chats) = setup().await;
        let path = dir.path().join("d.leftovers.json");
        chats.record_leftovers(path.clone(), Default::default());
        let (id, server) = agent_with_a_server(&chats, dir.path()).await;
        terms.kill(id, false).unwrap();
        // A look after the stop, within the server's SIGTERM grace.
        tokio::time::sleep(Duration::from_millis(2500)).await;
        assert!(nix::sys::signal::kill(server, None).is_ok(), "the server ended before its SIGKILL");
        assert!(recorded(&path).contains(&server.as_raw()), "a crash now would leave the server running");
        assert!(gone_within(server, 4).await);
    }

    /// A chat recording its leftovers in `<dir>/d.leftovers.json`, whose
    /// agent ignores SIGTERM; that file and the agent.
    async fn recorded_agent_that_ignores_sigterm(dir: &Path, terms: &TerminalManager, chats: &ChatManager) -> (PathBuf, TerminalId, nix::unistd::Pid) {
        let path = dir.join("d.leftovers.json");
        chats.record_leftovers(path.clone(), Default::default());
        let id = chats.create(ChatCreate { cwd: dir.display().to_string(), agent: "claude".into(), ..Default::default() }).unwrap().id;
        wait_for(chats, id, |s| s.agent_session.is_some()).await;
        chats.send(id, "ignore sigterm", &[]).unwrap();
        wait_for(chats, id, |s| s.status == "done").await;
        (path, id, agent_pid(terms, id))
    }

    #[tokio::test]
    async fn a_resting_agent_stays_recorded_until_it_is_gone() {
        let (dir, terms, chats) = setup().await;
        let (path, id, agent) = recorded_agent_that_ignores_sigterm(dir.path(), &terms, &chats).await;
        chats.set_rest_after(Duration::from_millis(300));
        // Rested: the tab has no process, though the agent waits for its SIGKILL.
        for _ in 0..100 {
            if terms.get(id).unwrap().info().pid.is_none() {
                break;
            }
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
        assert_eq!(terms.get(id).unwrap().info().pid, None, "the idle agent never rested");
        tokio::time::sleep(Duration::from_millis(500)).await;
        assert!(nix::sys::signal::kill(agent, None).is_ok(), "the agent ended before its SIGKILL");
        assert!(recorded(&path).contains(&agent.as_raw()), "a crash now would leave the resting agent running");
        assert!(gone_within(agent, 4).await);
    }

    #[tokio::test]
    async fn an_agent_restarted_for_new_settings_stays_recorded_until_it_is_gone() {
        let (dir, terms, chats) = setup().await;
        let (path, id, agent) = recorded_agent_that_ignores_sigterm(dir.path(), &terms, &chats).await;
        chats.settings(id, Some("opus".into()), None, None).unwrap();
        chats.send(id, "hi", &[]).unwrap();
        wait_for(&chats, id, |s| s.items.iter().any(|i| i.kind == "assistant" && i.text == "hello")).await;
        // A look after the restart, within the old agent's SIGTERM grace.
        tokio::time::sleep(Duration::from_millis(2500)).await;
        assert!(nix::sys::signal::kill(agent, None).is_ok(), "the old agent ended before its SIGKILL");
        assert!(recorded(&path).contains(&agent.as_raw()), "a crash now would leave the old agent running");
        assert!(gone_within(agent, 4).await);
    }

    #[tokio::test]
    async fn a_terminal_is_recorded_with_its_shells_start_though_the_shell_exited_first() {
        let (dir, terms, chats) = setup().await;
        let path = dir.path().join("d.leftovers.json");
        let go = dir.path().join("go");
        let job_file = dir.path().join("job.pid");
        // A shell that leaves a job ignoring SIGHUP, and exits when told.
        let script = format!(
            "set -m; (trap '' HUP; exec sleep 60) </dev/null >/dev/null 2>&1 & echo $! > '{}'; while [ ! -e '{}' ]; do sleep 0.05; done",
            job_file.display(),
            go.display()
        );
        let info = terms.create(moonlet_proto::methods::TerminalCreate { cwd: "/tmp".into(), command: vec!["/bin/sh".into(), "-c".into(), script], ..Default::default() }).unwrap();
        let shell = info.pid.unwrap();
        let started = crate::pty::process_start(shell).unwrap();
        std::fs::write(&go, "").unwrap();
        let end = Instant::now() + Duration::from_secs(10);
        while terms.get(info.id).is_some_and(|t| t.info().exit.is_none()) {
            assert!(Instant::now() < end, "the shell never exited");
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
        let job = nix::unistd::Pid::from_raw(std::fs::read_to_string(&job_file).unwrap().trim().parse().unwrap());
        // The first look comes after the shell is gone.
        chats.record_leftovers(path.clone(), Default::default());
        tokio::time::sleep(Duration::from_millis(2500)).await;
        let left: crate::leftovers::Leftovers = serde_json::from_slice(&std::fs::read(&path).unwrap()).unwrap();
        let _ = nix::sys::signal::kill(job, nix::sys::signal::Signal::SIGKILL);
        assert_eq!(left.sessions, vec![crate::process::Started { pid: shell, start: started }], "a crash now would leave the shell's job running");
    }

    #[tokio::test]
    async fn a_stopped_agent_stays_recorded_until_it_is_gone() {
        let (dir, terms, chats) = setup().await;
        let path = dir.path().join("d.leftovers.json");
        chats.record_leftovers(path.clone(), Default::default());
        let id = chats.create(ChatCreate { cwd: dir.path().display().to_string(), agent: "claude".into(), ..Default::default() }).unwrap().id;
        wait_for(&chats, id, |s| s.agent_session.is_some()).await;
        chats.send(id, "ignore stops", &[]).unwrap();
        wait_for(&chats, id, |s| s.status == "done").await;
        let agent = nix::unistd::Pid::from_raw(std::fs::read_to_string(dir.path().join("agent.pid")).unwrap().trim().parse().unwrap());
        terms.kill(id, false).unwrap();
        // A look after the stop, within the agent's SIGTERM grace.
        tokio::time::sleep(Duration::from_millis(2500)).await;
        assert!(nix::sys::signal::kill(agent, None).is_ok(), "the agent ended before its SIGKILL");
        assert!(recorded(&path).contains(&agent.as_raw()), "a crash now would leave the agent running");
        assert!(gone_within(agent, 4).await);
    }

    #[tokio::test]
    async fn what_a_crashed_daemon_left_stays_recorded_until_it_is_gone() {
        let (dir, _terms, chats) = setup().await;
        let path = dir.path().join("d.leftovers.json");
        let mut left = std::process::Command::new("/bin/sleep").arg("30").spawn().unwrap();
        let start = crate::pty::process_start(left.id()).unwrap();
        let inherited = crate::leftovers::Leftovers { processes: vec![crate::process::Started { pid: left.id(), start }], ..Default::default() };
        chats.record_leftovers(path.clone(), inherited);
        tokio::time::sleep(Duration::from_millis(2500)).await;
        assert!(recorded(&path).contains(&(left.id() as i32)), "a second crash now would leave it running");
        left.kill().unwrap();
        left.wait().unwrap();
        tokio::time::sleep(Duration::from_millis(2500)).await;
        assert!(!recorded(&path).contains(&(left.id() as i32)), "an ended process stays recorded");
    }

    /// X79, X127: what the daemon before was ending is being ended here
    /// too, with what descends from it, until it is gone; nothing else is.
    #[tokio::test]
    async fn what_the_daemon_before_was_ending_is_being_ended_with_its_descendants() {
        let (dir, _terms, chats) = setup().await;
        let child_file = dir.path().join("child.pid");
        let mut left = std::process::Command::new("/bin/sh").args(["-c", "sleep 30 & echo $! > \"$1\"; wait", "sh"]).arg(&child_file).spawn().unwrap();
        let mut other = std::process::Command::new("/bin/sleep").arg("30").spawn().unwrap();
        let end = Instant::now() + Duration::from_secs(10);
        let child = loop {
            if let Some(pid) = std::fs::read_to_string(&child_file).ok().and_then(|s| s.trim().parse::<u32>().ok()) {
                break pid;
            }
            assert!(Instant::now() < end, "the child never started");
            tokio::time::sleep(Duration::from_millis(20)).await;
        };
        assert!(!chats.being_ended(left.id()));

        let start = crate::pty::process_start(left.id()).unwrap();
        // A pid taken again since names another process.
        let gone = crate::process::Started { pid: other.id(), start: 1 };
        let inherited = crate::leftovers::Leftovers { processes: vec![crate::process::Started { pid: left.id(), start }, gone], ..Default::default() };
        chats.record_leftovers(dir.path().join("d.leftovers.json"), inherited);
        assert!(chats.being_ended(left.id()));
        assert!(chats.being_ended(child), "its child is not");
        assert!(!chats.being_ended(other.id()));
        assert!(!chats.being_ended(std::process::id()));
        let _ = nix::sys::signal::kill(nix::unistd::Pid::from_raw(child as i32), nix::sys::signal::Signal::SIGKILL);
        for p in [&mut left, &mut other] {
            let _ = p.kill();
            p.wait().unwrap();
        }
    }

    #[tokio::test]
    async fn no_agent_starts_once_the_daemon_is_stopping() {
        let (dir, _terms, chats) = setup().await;
        let id = chats.create(ChatCreate { cwd: dir.path().display().to_string(), agent: "claude".into(), ..Default::default() }).unwrap().id;
        wait_for(&chats, id, |s| s.agent_session.is_some()).await;
        chats.shutdown().await;
        // A message that came in over a connection still open.
        assert!(chats.send(id, "hi", &[]).is_err(), "an agent started after shutdown");
        // The fake `claude` notes each start: still only the first.
        assert_eq!(std::fs::read_to_string(dir.path().join("claude-args")).unwrap().lines().count(), 1);
    }

    #[tokio::test]
    async fn the_daemon_stops_only_once_what_agents_left_running_is_gone() {
        let (dir, _terms, chats) = setup().await;
        let (_id, server) = agent_with_a_server(&chats, dir.path()).await;
        chats.shutdown().await;
        // Gone by then, but for the moment launchd takes to reap it.
        assert!(gone_within(server, 1).await, "the agent's server outlived the daemon");
    }
}
