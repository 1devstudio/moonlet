//! Domain types shared by the daemon and its clients. TypeScript mirrors
//! live in `apps/desktop/src/lib/protocol.ts`; keep both in sync.

use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

use crate::TerminalId;

/// What the agent in a session is doing, as far as moonlet can tell.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AgentState {
    #[default]
    Idle,
    Working,
    Blocked,
    Done,
    Error,
}

/// Where an agent state came from. Higher-trust sources win over lower ones
/// for a short window, so a heuristic never overrides a fresh hook report.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum StateSource {
    Heuristic,
    Terminal,
    Process,
    Hook,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TerminalKind {
    Agent,
    #[default]
    Shell,
    Run,
    Setup,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ExitInfo {
    pub code: Option<i32>,
    pub signal: Option<i32>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct TerminalInfo {
    pub id: TerminalId,
    pub kind: TerminalKind,
    pub title: String,
    pub cwd: String,
    pub command: Vec<String>,
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        alias = "workspace_id"
    )]
    pub session_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub agent: Option<String>,
    pub agent_state: AgentState,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub agent_message: Option<String>,
    pub cols: u16,
    pub rows: u16,
    pub pid: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub exit: Option<ExitInfo>,
    /// Working directory reported by the shell via OSC 7.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reported_cwd: Option<String>,
    /// Shell is waiting at a prompt (OSC 133 `A`/`D` seen, no `C` since).
    /// `None` until the shell reports prompt marks at all.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub prompt: Option<bool>,
    /// Exit code of the last command the shell ran (OSC 133 `D`, X31).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last_exit: Option<i32>,
    /// A full-screen program (vim, htop, less) holds the alternate screen.
    #[serde(default)]
    pub alt_screen: bool,
    /// Structured agent (X6): no PTY, the UI shows the chat view.
    #[serde(default)]
    pub chat: bool,
    /// Shell shows its own prompt instead of the app's editor (T7).
    #[serde(default)]
    pub classic: bool,
    /// A design system's sync agent (X64) or a design's agent (X65): what it
    /// works on, so the app labels and opens it, and tells the two apart.
    #[serde(default, skip_serializing_if = "Option::is_none", deserialize_with = "design_tag")]
    pub design: Option<DesignAgent>,
    /// `node --version` of the `node` on the shell's PATH, reported by the
    /// prompt hook when that `node` changes (T8 context chips).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub node_version: Option<String>,
    /// Subagents of a chat terminal that are still running (X42).
    #[serde(default)]
    pub subagents: u32,
    pub created_at: u64,
    pub last_output_at: u64,
}

/// The agent of a design system or of a design (X64, X65), as its terminal
/// and its `agent.attention` carry it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DesignAgent {
    pub kind: DesignAgentKind,
    /// The workspace, and the design system's or the design's slug; empty for
    /// a sync agent saved before they were kept.
    #[serde(default)]
    pub workspace: String,
    #[serde(default)]
    pub slug: String,
    /// The design system's or the design's name, for `Design · <name>`.
    #[serde(default)]
    pub name: String,
}

impl DesignAgent {
    /// A sync agent saved as `design: true`, before its tag said more.
    fn saved_sync() -> Self {
        DesignAgent { kind: DesignAgentKind::Sync, workspace: String::new(), slug: String::new(), name: String::new() }
    }
}

/// A design tag, also as saved before X65: `true` is a sync agent, the only
/// one there was, and `false` none.
pub fn design_tag<'de, D: serde::Deserializer<'de>>(d: D) -> Result<Option<DesignAgent>, D::Error> {
    #[derive(Deserialize)]
    #[serde(untagged)]
    enum Tag {
        Saved(bool),
        Agent(DesignAgent),
    }
    Ok(match Option::<Tag>::deserialize(d)? {
        Some(Tag::Agent(a)) => Some(a),
        Some(Tag::Saved(true)) => Some(DesignAgent::saved_sync()),
        Some(Tag::Saved(false)) | None => None,
    })
}

/// Where a design lives (X65).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DesignKind {
    /// In `~/.moonlet/design/<workspace>/designs/`, with its own agent.
    Workspace,
    /// In a session's worktree, under the project's design folder; the
    /// session's agent writes it.
    Session,
    /// A session design merged into a project's base branch: read only.
    Project,
}

/// One page of a design: `pages/<name>.html` (X65).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DesignPage {
    pub name: String,
    /// Its label in `design.toml`, when it has one.
    pub label: Option<String>,
}

/// A comment pinned on an element of a design's page, as `comments.json`
/// keeps it (X65). Every field but the number has a default, so a pin
/// written before a field existed still loads.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DesignComment {
    /// Its number in the design, shown on its pin; never reused.
    pub n: u32,
    /// The page it is on (`index` for `pages/index.html`).
    #[serde(default)]
    pub page: String,
    /// The element's `data-mid`.
    #[serde(default)]
    pub mid: String,
    /// The element's tag, such as `nav`.
    #[serde(default)]
    pub tag: String,
    /// Up to 60 characters of the element's text.
    #[serde(default)]
    pub text: String,
    #[serde(default)]
    pub comment: String,
    /// When it was last sent to the chat, in ms; null while not sent.
    #[serde(default)]
    pub sent_at: Option<u64>,
    #[serde(default)]
    pub state: CommentState,
}

/// What `design.comment.put` does to a design's comments (X65): pins a new
/// comment, changes a pin's comment, or records that pins were sent.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CommentChange {
    /// A new pin on the element `mid` of `page`, numbered after the highest.
    New {
        page: String,
        mid: String,
        tag: String,
        #[serde(default)]
        text: String,
        comment: String,
    },
    /// Pin `n`'s comment; a changed comment is not sent any more.
    Edit { n: u32, comment: String },
    /// These pins were sent to the chat now, each with its comment as sent:
    /// a pin whose comment changed since is not marked sent.
    Sent { pins: Vec<SentComment> },
}

/// A pin as `design.comment.put`'s `sent` names it (X65): its number and
/// the comment the chat got.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SentComment {
    pub n: u32,
    pub comment: String,
}

/// Whether a comment still needs doing (X65).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CommentState {
    #[default]
    Open,
    Resolved,
}

/// What took a design's snapshot (X65): its agent's turn ending, edits by
/// hand stopping for a while, or a restore of an earlier one.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SnapshotKind {
    AgentTurn,
    EditsByHand,
    Restored,
}

/// The snapshot a **Restored snapshot** entry made current: its number and
/// when it was taken, in ms.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct SnapshotFrom {
    pub n: u32,
    pub time: u64,
}

/// A snapshot of a design's `pages/` and `assets/` (X65), as
/// `design.history` lists it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DesignSnapshot {
    /// Its number in the design, never given again.
    pub n: u32,
    /// When it was taken, in ms.
    pub time: u64,
    #[serde(rename = "type")]
    pub kind: SnapshotKind,
    /// What changed: "Wrote git-a.html and git-b.html · 3 pages", "Moved
    /// section m24, restyled h2 m25"; empty for a restore, which `from` says.
    pub summary: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub from: Option<SnapshotFrom>,
    /// Its pages (`index` for `pages/index.html`), `index` first, then by name.
    #[serde(default)]
    pub pages: Vec<String>,
}

/// What a design system's or a design's agent waits for from the user (X64, X65).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct NeedsYou {
    /// `question` or `approval`.
    pub kind: String,
    pub text: String,
}

/// One design of a workspace, as `design.list` gives it (X65).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DesignInfo {
    pub slug: String,
    pub name: String,
    pub kind: DesignKind,
    /// The design system's slug.
    pub system: String,
    /// The design's folder.
    pub path: String,
    /// What the user asked for when creating it.
    #[serde(default)]
    pub brief: String,
    /// The viewport last used, `WxH` in px.
    #[serde(default)]
    pub viewport: String,
    /// Its pages, `index` first, then by name.
    pub pages: Vec<DesignPage>,
    /// The newest change under `pages/`, in ms; its creation before any page.
    pub updated_at: u64,
    /// Comments still open in `comments.json`.
    pub open_comments: usize,
    /// The chat of its agent, while it is still the design's.
    pub agent: Option<u32>,
    /// That agent's state.
    pub agent_state: Option<AgentState>,
    /// What that agent waits for from the user.
    pub needs_you: Option<NeedsYou>,
    /// Why the design could not be read, when it could not.
    pub error: Option<String>,
    /// A session design's session.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub session: Option<String>,
    /// A session design's or a project design's project.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub project: Option<String>,
    /// A workspace design built in a session (Build it): that session.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub built_in: Option<DesignBuiltIn>,
    /// A session design whose design system was synced since it pinned its
    /// copy: **Update** brings the new one.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub system_updated: bool,
    /// A design shared with every workspace (X95): the library's, addressed
    /// as `{workspace: "library", slug}`.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub shared: bool,
    /// A session design's folder of its comments, history, built
    /// screenshots and its agent's copy of the design system (X101).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub side: Option<String>,
}

impl DesignInfo {
    /// A design of `kind` at `path` with nothing more known of it yet:
    /// named by its slug, with no pages, comments or agent.
    pub fn new(slug: impl Into<String>, kind: DesignKind, path: impl Into<String>) -> Self {
        let slug = slug.into();
        DesignInfo {
            name: slug.clone(),
            slug,
            kind,
            system: String::new(),
            path: path.into(),
            brief: String::new(),
            viewport: String::new(),
            pages: Vec::new(),
            updated_at: 0,
            open_comments: 0,
            agent: None,
            agent_state: None,
            needs_you: None,
            error: None,
            session: None,
            project: None,
            built_in: None,
            system_updated: false,
            shared: false,
            side: None,
        }
    }

    /// A design whose `design.toml` cannot be read, listed with why beside
    /// the others.
    pub fn unreadable(slug: impl Into<String>, kind: DesignKind, path: impl Into<String>, error: String) -> Self {
        DesignInfo { error: Some(error), ..DesignInfo::new(slug, kind, path) }
    }
}

/// The session a workspace design is built in (X65), and its project while
/// the session is there.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DesignBuiltIn {
    pub session: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub project: Option<String>,
}

/// `design.create`'s answer (X65): the design, and why its agent did not start.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DesignCreated {
    #[serde(flatten)]
    pub design: DesignInfo,
    pub agent_error: Option<String>,
}

/// `design.agent.start`'s answer (X65): the design, and whether an agent
/// started, not when the one running was given back.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DesignAgentStarted {
    #[serde(flatten)]
    pub design: DesignInfo,
    pub started: bool,
}

/// Which agent of Design mode a terminal is (X65).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DesignAgentKind {
    /// A design system's sync agent: Design mode notifies for it, never as
    /// a session's agent.
    Sync,
    /// A workspace design's agent: it notifies like a session's.
    Design,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Project {
    pub id: String,
    pub name: String,
    pub path: String,
    pub base_branch: String,
    /// Projects saved before X41 load with an empty identity, which the
    /// daemon fills in on start.
    #[serde(default)]
    pub identity: ProjectIdentity,
}

/// What makes two folders, on any machines, the same project (X41): the
/// normalized origin (never its credentials) and the root commit.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProjectIdentity {
    pub origin: Option<String>,
    pub root: Option<String>,
}

/// A sign-in every member can run (X75): its name, the command that signs
/// in, and the one that exits 0 when signed in.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SignIn {
    pub id: String,
    pub name: String,
    pub login: String,
    pub check: String,
}

/// A host's Git settings (X55), kept by its daemon in `~/.moonlet/git.toml`.
/// Missing keys take their defaults.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct GitSettings {
    /// Put before the name of every branch a new session derives from its
    /// name; empty for none. A project's `branch_prefix` wins.
    pub branch_prefix: String,
    /// Where a new session's branch starts when not given.
    pub start_from: StartFrom,
    /// What archiving a session does with its worktree folder.
    pub archive_worktree: WorktreeOnArchive,
    /// What archiving a session does with its local branch.
    pub archive_branch: BranchOnArchive,
    /// Also delete a merged PR's branch on origin when it is deleted here.
    pub delete_remote_branch: bool,
    /// Before archiving, list uncommitted files and commits not on origin.
    pub warn_unpushed: bool,
    /// How the Commit dialog's "Stage all changes first" starts.
    pub stage_all: bool,
    /// How the Create pull request dialog's "Draft" starts.
    pub draft_prs: bool,
    /// How often projects fetch their base branch from origin; 0: only
    /// when asked.
    pub fetch_minutes: u32,
    /// Pull a base branch that is only behind origin without a click.
    pub fast_forward_base: bool,
    /// Archive a session by itself once its PR merges (X116).
    pub archive_on_merge: bool,
    /// With `archive_on_merge`, also once its PR is closed unmerged (X116).
    pub archive_on_close: bool,
    /// Send failed checks and reviews of PRs opened from now on to the
    /// session's Claude (X117).
    pub auto_fix_prs: bool,
    /// On a member, the account's archive fields its app asked of the
    /// central host that it has not made its own yet, with the value asked
    /// (X55, X127): the app shows them as waiting. Never kept in
    /// `git.toml`.
    #[serde(skip_serializing_if = "std::collections::BTreeMap::is_empty")]
    pub asked: std::collections::BTreeMap<String, serde_json::Value>,
}

impl Default for GitSettings {
    fn default() -> Self {
        Self {
            branch_prefix: "moonlet/".into(),
            start_from: StartFrom::Local,
            archive_worktree: WorktreeOnArchive::Remove,
            archive_branch: BranchOnArchive::Merged,
            delete_remote_branch: false,
            warn_unpushed: true,
            stage_all: true,
            draft_prs: false,
            fetch_minutes: 5,
            fast_forward_base: false,
            archive_on_merge: false,
            archive_on_close: false,
            auto_fix_prs: false,
            asked: Default::default(),
        }
    }
}

/// A host's Claude settings (X103), kept by its daemon in
/// `~/.moonlet/claude.toml`. Missing keys take their defaults.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct ClaudeSettings {
    /// Start every Claude with `--chrome`, for the Claude in Chrome
    /// extension.
    pub chrome: bool,
}

/// What a new Claude session starts with (X122), kept in the account and
/// so the same on every member and the phone. A field is absent until set.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct ClaudeDefaults {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub model: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub effort: Option<String>,
    /// One of `auto`, `manual`, `acceptEdits` and `plan`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub mode: Option<String>,
}

/// A host's power settings (X73), kept by its daemon in
/// `~/.moonlet/power.toml`. Missing keys take their defaults.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct PowerSettings {
    /// Keep this Mac from idle sleep while an agent is in the middle of a
    /// turn here. Heavy commands keep it awake either way.
    pub keep_awake: bool,
}

impl Default for PowerSettings {
    fn default() -> Self {
        PowerSettings { keep_awake: true }
    }
}

/// Where new session branches start (X55).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum StartFrom {
    /// The local base branch as it is.
    #[default]
    Local,
    /// `origin/<base>`, fetched first; the local base when the fetch fails.
    Origin,
}

/// What archiving does with a session's worktree folder (X55).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum WorktreeOnArchive {
    #[default]
    Remove,
    /// It stays on disk; unarchiving reuses it.
    Keep,
}

/// What archiving does with a session's local branch (X55). The app
/// decides from it and the session's PR, then asks `session.archive`.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum BranchOnArchive {
    /// The archive prompt's "Also delete the branch".
    Ask,
    Keep,
    /// Deleted when its PR merged, kept otherwise.
    #[default]
    Merged,
    Always,
}

/// Work in a session that is only on its host, read before archiving (X55).
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct UnpushedWork {
    /// Uncommitted files, with git's one-letter status (`M`, `A`, `D`, `R`, `?`).
    pub files: Vec<UnpushedFile>,
    /// Commits not on origin: ahead of the upstream, or on no other branch
    /// or remote when there is none.
    pub commits: u32,
    /// The branch's upstream, such as `origin/moonlet/fix`, if it has one.
    pub upstream: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct UnpushedFile {
    pub status: String,
    pub path: String,
}

/// `session.archive`'s result (X55).
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct SessionArchived {
    /// Why the branch could not be deleted on origin; the session is
    /// archived anyway.
    #[serde(default)]
    pub remote_error: Option<String>,
}

/// Per-repo settings, read from `<repo>/.moonlet/config.toml`.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct ProjectConfig {
    #[serde(default)]
    pub setup: Option<String>,
    /// The files `setup` reads (X60, X62): when one of them changed since
    /// the setup last ran in a copy, it runs there again before the next
    /// heavy command. Names or paths with `*` (see
    /// `moonlet_core::setup_inputs`); none means the default list, an
    /// empty list never runs it again. The file's own key: the app does not
    /// edit it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub setup_inputs: Option<Vec<String>>,
    #[serde(default)]
    pub run: Option<String>,
    #[serde(default)]
    pub archive: Option<String>,
    #[serde(default)]
    pub default_agent: Option<String>,
    #[serde(default)]
    pub base_branch: Option<String>,
    /// Put before new session branches here, over the host's (X55).
    #[serde(default)]
    pub branch_prefix: Option<String>,
    /// Extra agents, name to shell command.
    #[serde(default)]
    pub agents: BTreeMap<String, String>,
    /// The tracker projects, teams or lists this project's sessions start
    /// from, as `<connection>/<key>`: `jira:acme.atlassian.net/ABC` (X44).
    #[serde(default)]
    pub trackers: Vec<String>,
    /// Commands that may run on another machine, `[heavy]` (X62).
    #[serde(default)]
    pub heavy: HeavyConfig,
    /// Where the project's session designs live, `[design]` (X65).
    #[serde(default)]
    pub design: ProjectDesign,
}

/// A project's `[design]` table (X65).
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct ProjectDesign {
    /// The folder of its session designs in a worktree; `docs/design`
    /// when not set.
    #[serde(default)]
    pub dir: Option<String>,
    /// Where its session designs are made (X101): `"moonlet"` keeps them in
    /// `~/.moonlet/design/.sessions/<session>/`, out of the worktree; any
    /// other value, or none, in the worktree's design folder.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub store: Option<String>,
}

/// A project's heavy commands, the `[heavy]` table of its config (X62).
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct HeavyConfig {
    /// Command prefixes, one or more words each: `pnpm test`.
    #[serde(default)]
    pub commands: Vec<String>,
    /// The system a worker must run to take them.
    #[serde(default)]
    pub os: HeavyOs,
    /// Names of the variables passed through to the worker.
    #[serde(default)]
    pub env: Vec<String>,
    /// Ignored paths brought back after a run.
    #[serde(default)]
    pub outputs: Vec<String>,
    /// A script in the repository each new cloud machine runs as root
    /// (X63). Read-only in the app: `heavy.set` keeps it as it is.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub machine_setup: Option<String>,
    /// Command prefixes moonlet may run again on the session's host when
    /// the machine running one goes away mid-run. None by default: a run
    /// given up on may have run in part, so it is not run again. Read-only
    /// in the app, as `machine_setup`.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub rerun: Vec<String>,
}

/// Which workers may take a project's heavy commands (X62).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum HeavyOs {
    #[default]
    Any,
    Macos,
    Linux,
}

/// A project's `.moonlet/config.toml` as the Project settings dialog sees it (X8).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ProjectConfigFile {
    pub path: String,
    pub exists: bool,
    /// Hash of the file's bytes, `""` when it does not exist.
    pub version: String,
    /// The default when `error` is set.
    pub config: ProjectConfig,
    /// Why the file could not be read; such a file is never overwritten.
    #[serde(default)]
    pub error: Option<String>,
    /// The repo's default branch, used when `base_branch` is not set.
    pub default_branch: String,
}

/// One task: a git worktree on its own branch, with its terminals.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Session {
    pub id: String,
    #[serde(alias = "repo_id")]
    pub project_id: String,
    pub name: String,
    pub branch: String,
    pub base: String,
    pub path: String,
    pub agent: Option<String>,
    pub archived: bool,
    pub created_at: u64,
    /// The workspace the session belongs to (X32). Only absent while a
    /// state file from before X32 is being migrated.
    #[serde(default)]
    pub workspace_id: Option<String>,
    /// Last agent model and effort chosen for this session.
    #[serde(default)]
    pub model: Option<String>,
    #[serde(default)]
    pub effort: Option<String>,
    /// Claude permission mode chosen when the session was created (X7).
    #[serde(default)]
    pub mode: Option<String>,
    /// The session's pull request, kept by number because branch names get
    /// reused and an old PR may still head a branch of the same name.
    #[serde(default)]
    pub pr: Option<u64>,
    /// The pull requests the session opened, in the order they were linked
    /// (X140). `pr` is the current one of them.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub prs: Vec<LinkedPr>,
    /// Numbers of PRs the user took out of `prs`: neither the branch lookup
    /// nor the agent's `gh pr create` puts them back (X140).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub pr_unlinked: Vec<u64>,
    /// The session whose agent started this one (X22).
    #[serde(default)]
    pub spawned_by: Option<String>,
    /// The teammate whose chat started this one (X127).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub teammate: Option<String>,
    /// The channel whose channel chat started this one, or the session
    /// that did (X145).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub channel: Option<String>,
    /// The teammate the user took this session over from (X131): it is
    /// the user's own, and that teammate reaches it no more.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub taken_from: Option<String>,
    /// The tracker issue this session works on, when linked by hand or
    /// started from it (X46). Links found from the branch name or the PR are
    /// worked out by the app and not stored.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub task: Option<TaskRef>,
    /// The user unlinked the session's task: the app no longer links it
    /// from its branch name or PR either (X46).
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub task_unlinked: bool,
    /// Its heavy commands go to the project's cloud machine first (X63).
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub cloud: bool,
    /// The host its heavy commands go to first, by name or worker id, or
    /// `this` for its own (X144).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub heavy_host: Option<String>,
    #[serde(default, alias = "sessions")]
    pub terminals: Vec<TerminalId>,
    /// Opaque UI layout (tabs, splits), owned by the client.
    #[serde(default)]
    pub layout: serde_json::Value,
    /// Commands to restart after a daemon restart (S4).
    #[serde(default)]
    pub restore: Vec<RestoreEntry>,
    /// When it was archived (ms since the epoch, X86); none while it is
    /// not, and on sessions archived before X86.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub archived_at: Option<u64>,
    /// Its tabs when it was archived, restarted by Restore (X86).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub archived_restore: Vec<RestoreEntry>,
    /// The member that runs this session's agent, for a session another
    /// member owns (X72); none for this host's own.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub owner: Option<SessionOwner>,
    /// The member it is kept on, by worker id, when pinned with Move to…
    /// (X73).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pinned: Option<String>,
    /// Shown first in its group: Pin to top (X112).
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub pinned_top: bool,
    /// The session of its project it is nested under: Move under (X112).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub parent: Option<String>,
    /// The labels the user put on it, in the order given (X130).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub labels: Vec<SessionLabel>,
    /// What archiving it when its PR merged did, or why it waits (X116).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub auto_archive: Option<AutoArchive>,
    /// Whether auto-fix covers its PR, and how it goes (X117).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub auto_fix: Option<AutoFix>,
}

/// Auto-fix of a session's PR (X117).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AutoFix {
    pub pr: u64,
    /// It sends this PR's failed checks and reviews to the session's Claude.
    pub on: bool,
    /// Failed-checks messages since its checks last all passed.
    pub tries: u32,
    /// Stopped after too many tries; turning it on again starts again.
    pub stopped: bool,
    /// Why it cannot run, such as no Claude chat in the session.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub note: String,
    /// What it last sent, and when.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last: Option<AutoFixSent>,
}

/// A message auto-fix sent (X117).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AutoFixSent {
    pub kind: AutoFixKind,
    /// When (ms).
    pub at: u64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AutoFixKind {
    /// The PR's failed checks.
    Checks,
    /// New reviews and comments.
    Review,
}

/// A session's archive when its PR merged or closed (X116).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AutoArchive {
    /// The PR it is about.
    pub pr: u64,
    pub state: AutoArchiveState,
    /// Why it waits, was refused or failed. Once archived, why its branch
    /// was not deleted on origin, else empty.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub reason: String,
    /// Merged, rather than closed without merging.
    pub merged: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AutoArchiveState {
    /// Something in the session still runs; tried again at the next check.
    Waiting,
    /// Archiving would lose work only on this host; checked again.
    Refused,
    /// The archive failed; not tried again for this PR.
    Failed,
    Archived,
    /// The user restored it: not archived again for this PR.
    Restored,
}

/// The member that owns a session another member lists (X72).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SessionOwner {
    /// Its worker id (X41).
    pub worker: String,
    /// Its name, as it calls itself.
    pub name: String,
    /// Whether its link to this host is up, so requests can reach it.
    pub reachable: bool,
    /// Since when its link has been down (ms since the epoch, X73); none
    /// while it is up. The central host continues its sessions only 30 s
    /// after this.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub unreachable_since: Option<u64>,
    /// Whether it told this host it is going to sleep and has not been
    /// back since (X73): its sessions continue here without the 30 s wait.
    /// Left out when false, as a host from before lists it.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub asleep: bool,
}

/// A named, coloured scope with its own sections, sessions and (X33) Claude
/// profile. The sidebar shows one workspace at a time (X32).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Workspace {
    pub id: String,
    pub name: String,
    pub color: WorkspaceColor,
    /// The workspace's sections, in sidebar order.
    #[serde(default)]
    pub section_ids: Vec<String>,
    /// The Claude profile its sessions use (X33); `None` is the default
    /// profile, `~/.claude`.
    #[serde(default)]
    pub claude_profile: Option<String>,
    pub created_at: u64,
    /// The member of the account that made it, by the name it gives
    /// itself (X68); `None` when not shared or not known.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub made_by: Option<String>,
}

/// A Claude Code config folder, passed to Claude as `CLAUDE_CONFIG_DIR` (X33).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ClaudeProfile {
    pub id: String,
    pub name: String,
    /// Absolute path of the folder.
    pub path: String,
    pub created_at: u64,
}

/// Who a profile is signed in as, from `claude auth status --json`.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct ProfileAccount {
    pub logged_in: bool,
    #[serde(default)]
    pub email: Option<String>,
    #[serde(default)]
    pub org_name: Option<String>,
}

/// What `claude.version` returns: `None` when `claude` is missing or its
/// output is not a version (X36).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ClaudeVersion {
    pub version: Option<String>,
    /// A `claude.update` is running, perhaps started by another window.
    #[serde(default)]
    pub updating: bool,
}

/// What `claude.update` returns once `claude update` exits, also sent to
/// every client as `claude.update_done` (X36).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ClaudeUpdateResult {
    /// It exited with 0. Some failures, such as another Claude holding the
    /// update lock, exit with 0 too: the output tells.
    pub ok: bool,
    pub output: String,
}

/// gh on a host (X59): whether it is installed, and the signed-in
/// github.com account.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct GhStatus {
    pub installed: bool,
    pub login: Option<String>,
}

/// A GitHub repository's details for the Add project card (X59). Found
/// through git rather than gh, only `repo` and `default_branch` are known.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct RepoInfo {
    pub repo: String,
    pub private: Option<bool>,
    pub description: Option<String>,
    pub default_branch: Option<String>,
    pub pushed_at: Option<String>,
    /// gh's `diskUsage`, in KB.
    pub disk_kb: Option<u64>,
    /// The address git reached a project's origin at (X70); none through gh.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub url: Option<String>,
}

/// A project that has a listed repository as `origin` (X59).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct RepoHeld {
    pub path: String,
    /// The ids of the sections that hold the project.
    pub sections: Vec<String>,
}

/// One of the user's repositories (X59).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct RepoSummary {
    pub repo: String,
    pub description: Option<String>,
    pub private: bool,
    pub pushed_at: Option<String>,
    /// A project on this host already has it as `origin`.
    pub added: bool,
    /// The projects that have it, each with the sections that hold it.
    #[serde(default)]
    pub projects: Vec<RepoHeld>,
}

/// The folder a clone would go to (X59).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct CloneTarget {
    pub path: String,
    pub exists: bool,
    /// The folder is a clone of the same repository.
    pub same_repo: bool,
    /// Its checked-out branch, when it is a git repository.
    pub branch: Option<String>,
    /// The first of `<name>`, `<name>-2`, `<name>-3`, … that does not exist.
    pub free_name: String,
}

/// A clone the daemon started (X59).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct CloneJob {
    pub id: String,
    pub repo: String,
    pub path: String,
}

/// A step of a clone, as git reports it (X59).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum CloneStep {
    Counting,
    Receiving,
    Resolving,
}

/// How far a clone is (X59).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct CloneProgress {
    #[serde(flatten)]
    pub job: CloneJob,
    pub step: CloneStep,
    pub current: u64,
    pub total: u64,
    /// Received so far, as git prints it: `21.40 MiB`.
    pub size: Option<String>,
    /// As git prints it: `6.20 MiB/s`.
    pub speed: Option<String>,
}

/// How a clone ended (X59).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct CloneDone {
    #[serde(flatten)]
    pub job: CloneJob,
    pub project: Option<Project>,
    pub error: Option<String>,
    pub cancelled: bool,
}

/// A line of `claude update`'s output, sent while it runs (X36).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ClaudeUpdateLine {
    pub line: String,
}

/// A profile as `profile.list` returns it.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ProfileInfo {
    #[serde(flatten)]
    pub profile: ClaudeProfile,
    /// Last known account; `None` until `profile.status` has run.
    #[serde(default)]
    pub account: Option<ProfileAccount>,
    /// moonlet's hooks and skill are in the folder (A2).
    #[serde(default)]
    pub hooks_installed: bool,
}

/// A long-lived agent of a workspace that answers in one chat and gets work
/// done by starting sessions in the projects it may work in (X127).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Teammate {
    pub id: String,
    pub workspace: String,
    pub name: String,
    pub role: String,
    /// The standing instructions its chat starts with.
    #[serde(default)]
    pub instructions: String,
    pub color: WorkspaceColor,
    #[serde(default)]
    pub model: Option<String>,
    #[serde(default)]
    pub effort: Option<String>,
    /// The permission mode of its chat, and the most its sessions may have.
    #[serde(default)]
    pub mode: Option<String>,
    /// The projects it may work in, when `all_projects` is off.
    #[serde(default)]
    pub project_ids: Vec<String>,
    /// It may work in every project of its workspace.
    #[serde(default)]
    pub all_projects: bool,
    #[serde(default)]
    pub paused: bool,
    /// It may move tasks and comment on them, as the user, through the app.
    #[serde(default)]
    pub board_changes: bool,
    /// Its chat answers the permission requests of the sessions it
    /// started, instead of the user (X137).
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub approves_sessions: bool,
    /// The permission mode of its own chat; none is Manual.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub chat_mode: Option<String>,
    /// Folders it may write files in, besides its own.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub write_dirs: Vec<String>,
    /// The connectors (MCP servers) whose tools its chat uses without asking.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub connectors: Vec<String>,
    /// The teammate it reports to (X131); none is the user.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reports_to: Option<String>,
    /// What it does on its own (X132): each runs as a message in its chat.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub routines: Vec<Routine>,
    /// The most sessions it runs at once (X132); none is no limit.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub max_sessions: Option<u32>,
    /// The most it spends a day, in dollars (X132); none is no limit.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub spend_per_day: Option<f64>,
    /// What it spent today, and the limit that counts today: the daily one
    /// or the one the user raised it to. Worked out when listed.
    #[serde(default)]
    pub spent_today: f64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub limit_today: Option<f64>,
    /// It reached today's limit: it starts no session, runs no routine and
    /// asks no teammate until tomorrow or a raised limit.
    #[serde(default)]
    pub at_limit: bool,
    /// Its chat may change its own and its teammates' profiles (X141);
    /// what widens a teammate's reach still waits for the user.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub edits_team: bool,
    /// The routines skipped today at the limit, by name.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub skipped_today: Vec<String>,
    /// The sessions it asked for at its sessions limit, which wait for
    /// room (X138), oldest first. Filled in when the team is listed.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub queue: Vec<QueuedSession>,
    /// Its chat's terminal, once started.
    #[serde(default)]
    pub chat: Option<u32>,
    pub hired_at: u64,
    /// With team sync on (X127): the worker id of the host that runs its
    /// chat, its routines and its nightly pass. None with team sync off,
    /// or when no host is its home.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub home: Option<String>,
    /// That host's name, as it calls itself.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub home_name: Option<String>,
    /// With team sync on: the id of another teammate of its workspace with
    /// the same name, hired on another host while apart (X127). The app
    /// asks the user to let one go; nothing renames them.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub same_name: Option<String>,
    /// Whether this host runs its chat, its routines and its nightly pass:
    /// with team sync on, only its home does (X127). True with team sync
    /// off, and from a daemon before it.
    #[serde(default = "runs_here")]
    pub runs_here: bool,
    /// With team sync on: its home's number, which only goes up (X127): 1
    /// for the first home the central host confirmed, more after each
    /// move. Absent with none.
    #[serde(default, skip_serializing_if = "is_zero")]
    pub home_epoch: u64,
    /// With team sync on: why it runs nowhere yet, or not on this host
    /// although it is its home (X127). None once it runs on its home, and
    /// on the other hosts of a teammate that has one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub home_wait: Option<HomeWait>,
    /// With team sync on: how many of its projects this host has no copy
    /// of, so it cannot reach them here (X127). Not in `project_ids`.
    #[serde(default, skip_serializing_if = "is_zero_u32")]
    pub projects_elsewhere: u32,
    /// With team sync on: its `MEMORY.md` on this host starts with the
    /// sync's marker line, so a version changed on another host at once is
    /// set aside for it to merge (X127).
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub memory_set_aside: bool,
}

fn is_zero_u32(n: &u32) -> bool {
    *n == 0
}

fn runs_here() -> bool {
    true
}

impl Teammate {
    /// What the card on a new home says it may reach there (X127).
    pub fn home_access(&self) -> crate::methods::HomeAccess {
        crate::methods::HomeAccess {
            mode: self.mode.clone(),
            chat_mode: self.chat_mode.clone(),
            project_ids: self.project_ids.clone(),
            all_projects: self.all_projects,
            connectors: self.connectors.clone(),
            max_sessions: self.max_sessions,
            spend_per_day: self.spend_per_day,
        }
    }
}

/// Why a synced teammate does not run yet (X127).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum HomeWait {
    /// The host that hired it claimed to be its home; the central host has
    /// not confirmed it yet.
    Central,
    /// Two hosts claimed to be its first home and reached the central host
    /// together: it waits for the user to choose its home there.
    Claims,
    /// Another host became the central host since it had a home: it waits
    /// for the user to give it one. `home_name` is its last one, `unheard`
    /// when that host has not heard of the change yet. `by` is the host that
    /// took the role, `at` when (ms).
    Choose { unheard: bool, by: Option<String>, at: u64 },
    /// Its home moved to this host: it waits for the user to confirm, on
    /// this Mac, what it may reach here.
    Confirm,
    /// Its home is another member that the central host does not reach
    /// now: since when, and whether it said it is going to sleep. It runs
    /// nowhere until that member is back.
    Away { since: u64, asleep: bool },
}

/// A member of the account that the central host does not reach now
/// (X127, X73): since when (ms), and whether it said it is going to sleep.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Away {
    pub since: u64,
    #[serde(default)]
    pub asleep: bool,
}

/// A file of a teammate's memory (X133), by its path in the memory folder.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MemoryFile {
    pub path: String,
    pub chars: usize,
    /// The most characters it may hold, for the two given to every chat.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub limit: Option<usize>,
}

/// What a teammate's Memory tab lists (X133).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MemoryOverview {
    /// `MEMORY.md` and `TEAM.md`.
    pub files: Vec<MemoryFile>,
    /// The daily logs, newest first.
    pub logs: Vec<MemoryFile>,
    pub notes: Vec<MemoryFile>,
    /// The nights whose `MEMORY.md` is kept, newest first.
    pub nights: Vec<String>,
    /// `MEMORY.md` as it was before the last night.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last_night: Option<String>,
    /// With team sync on (X127), what the teammate's folder keeps on this
    /// host and does not sync, by its path in the folder; a folder ends in
    /// `/`.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub not_synced: Vec<String>,
}

/// A line of a teammate's memory that a search found (X133).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MemoryHit {
    pub path: String,
    pub line: usize,
    pub text: String,
}

/// The team's wiki of a workspace as the app lists it (X142).
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct WikiList {
    /// False when the wiki is given to no chat; `reason` says why.
    pub available: bool,
    /// `folders`: a wiki folder is missing or a link; `path`: its path
    /// holds characters no rule can name; `contents`: it holds something
    /// that is no page; `size`: it is past the walk's caps (over 5,000
    /// entries, or a folder three deep).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reason: Option<String>,
    /// `index.md` first, then `team/`, then each project by name.
    pub pages: Vec<WikiPage>,
    /// The wiki holds more than the 5,000 entries looked at, or than 4 MiB
    /// of pages.
    #[serde(default)]
    pub more: bool,
    /// Whether the workspace's team files are on, so its wiki goes between
    /// the account's hosts (X142 12): said when off too. None from a daemon
    /// before it, so not known.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub team_files: Option<bool>,
    /// Whether the workspace's team is the same on every host (X127): said
    /// when off too. None from a daemon before it, so not known.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub team_sync: Option<bool>,
    /// Whether team sync can be used on this host at all (X127). None from a
    /// daemon before it, so not known.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub team_sync_available: Option<bool>,
    /// On a member with team files on, while it is not in step with its
    /// central host: offline, or catching up (X142 10a). None once in step.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sync: Option<WikiSync>,
    /// On the central host with team files on, its paired Macs that are
    /// not linked now, by name (X142 11): what they change comes later.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub offline_hosts: Vec<WikiOffline>,
    /// The copies set aside of pages changed on two hosts, kept for 30
    /// days once cleared (X142 7a, U3): the app lists them in its history.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub set_aside: Vec<WikiSetAside>,
    /// Files in the wiki that are no page by its rule (a name with
    /// capitals, an unknown project's folder…), with team files on: no
    /// host sends them (X142 10a).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub bad_names: Vec<String>,
    /// The pages this host holds back from the sync, at most 100 (X142).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub held: Vec<WikiHeld>,
    /// Set while none of the wiki syncs, as it is past a cap on all of it:
    /// `content` (64 MiB) or `files` (5,000).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub past_cap: Option<String>,
}

/// A page held back from the sync (X142).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct WikiHeld {
    pub path: String,
    /// `size`: over 1 MB. `purged`: removed from every host, and this one
    /// still has its copy.
    pub reason: String,
}

/// How a member's wiki stands with its central host (X142 10a).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct WikiSync {
    /// `offline`: no link to the central host; `catching_up`: linked, its
    /// last round not done yet.
    pub state: String,
    /// When it was last in step, in ms; none if never since it started.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub since: Option<u64>,
    /// The central host's name (X142 11); empty from a build before.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub host: String,
}

/// A Mac that is not linked to its central host now (X142 11).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct WikiOffline {
    /// Its name as the account knows it.
    pub host: String,
    /// Since when, in ms; when the central host's daemon started, if it
    /// was away already.
    pub since: u64,
}

/// Who changed a page last, and when (X142 10a).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct WikiChange {
    /// The host's name as the account knows it.
    pub host: String,
    /// In ms.
    pub at: u64,
}

/// A copy set aside (X142 7a): `conflicts/<id>.md` in the wiki, of
/// `page`, the version `host` made at `at` that lost.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct WikiSetAside {
    pub id: String,
    pub page: String,
    pub host: String,
    pub at: u64,
    /// Its page's mark was cleared: kept 30 days from then.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub cleared: bool,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct WikiPage {
    /// In the wiki folder: `index.md`, `team/naming.md`, `projects/<p>/x.md`.
    pub path: String,
    /// `index`, `team` or `project`.
    pub group: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub project: Option<String>,
    /// Its first `# ` line in its first 4 KiB, one clean line of 120
    /// characters at most, else its file name without `.md`.
    pub title: String,
    /// When it last changed, in ms since the epoch.
    pub changed: u64,
    /// The newest day, `YYYY-MM-DD`, that starts a line of its History
    /// section (`## History` or the bold label `**History**`), in its first
    /// 64 KiB. The app counts stale from it (U5).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub history: Option<String>,
    /// Not read into the host's wiki index yet (5f): its title is its file
    /// name, it has no History day, and the app marks it stale or not only
    /// once it is read, within seconds.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub pending: bool,
    /// Its Current part has a `Permanent: yes` line in its first 64 KiB
    /// (5g): the app never marks it stale.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub permanent: bool,
    /// Changed on two hosts (X142 7a): the id of its copy set aside,
    /// `conflicts/<id>.md`, while its mark is not cleared.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub two_hosts: Option<String>,
    /// Who changed it last and when, with team files on (X142 10a).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub latest: Option<WikiChange>,
}

/// A wiki page's text, at most 1 MiB of it (X142).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct WikiText {
    pub text: String,
    pub changed: u64,
    /// The page is over 1 MiB and `text` is its first MiB.
    pub cut: bool,
}

/// What a search of the team's wiki found (X142).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct WikiHits {
    pub hits: Vec<WikiHit>,
    /// More lines hold the query than are listed.
    pub more: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct WikiHit {
    pub path: String,
    pub line: usize,
    /// Up to 200 characters of the line, around the match.
    pub text: String,
}

/// Something a teammate does on its own (X132).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Routine {
    /// Given by the daemon; empty for one being added.
    #[serde(default)]
    pub id: String,
    pub name: String,
    pub on: bool,
    pub when: RoutineWhen,
    /// The message its chat gets at each run.
    pub text: String,
    /// Only Monday to Friday.
    #[serde(default)]
    pub working_days: bool,
    /// When it was added or last changed: nothing from before counts.
    #[serde(default)]
    pub since: u64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last_ran: Option<u64>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum RoutineWhen {
    /// Every day at `at`, as `9:00` or `14:30`, in the host's time.
    Schedule { at: String },
    /// A task lands in `column` of the board called `board`.
    Task { board: String, column: String },
    /// A session the teammate started changes: `pr_ready` or `pr_merged`.
    Session { change: String },
}

/// A change to a task a teammate waits for the user to allow (X132).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct BoardAsk {
    pub id: String,
    pub teammate: String,
    /// "Move ACME-187 to Done?"
    pub title: String,
    /// The comment's text, or empty.
    #[serde(default)]
    pub detail: String,
    pub at: u64,
}

/// A change to a teammate's profile that widens its reach, or a teammate
/// to hire, asked for by an agent and waiting for the user to allow it (X141).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SettingsAsk {
    pub id: String,
    /// The teammate changed; empty for a teammate to hire.
    pub teammate: String,
    pub workspace: String,
    /// "Billing export asks to hire Rhea", "Mira asks to change Quinn's profile".
    pub title: String,
    /// Who asked: a session's name or a teammate's.
    pub by: String,
    /// Each change as "Mode of chat: Manual → Auto"; text over several
    /// lines, such as instructions, as "Instructions of Mira:\n<Markdown>".
    pub lines: Vec<String>,
    pub at: u64,
    /// With team sync on, the name of the host that runs the teammate
    /// changed, when that is another Mac (X127): what only its home or the
    /// central host may change is allowed there. Absent otherwise.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub home_name: Option<String>,
}

/// A session a teammate asked for at its sessions limit (X138).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct QueuedSession {
    pub id: String,
    pub name: String,
    pub project_id: String,
    pub at: u64,
}

/// Something a teammate did (X135): `text` reads after its name, as in
/// "started Search in storefront".
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TeamEvent {
    pub at: u64,
    pub teammate: String,
    pub text: String,
}

/// What one teammate asked another (X131), and the answer once given.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TeamAsk {
    pub id: String,
    pub workspace: String,
    /// The ids of the teammate that asked and of the one asked.
    pub from: String,
    pub to: String,
    pub text: String,
    pub at: u64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub answer: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub answered_at: Option<u64>,
}

/// Who wrote a post or made a channel (X145).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Author {
    User,
    Teammate { id: String },
    /// moonlet itself, for system posts: shown as a notice, not as words.
    Moonlet,
}

/// Why a channel wakes nobody for now (X145).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ChannelPause {
    /// Its teammates traded [`Channel::pause_after`] replies without the user; **Let them
    /// continue** or a post by the user ends it.
    Runaway,
    /// The user pressed **Stop**; a post by the user ends it.
    Stopped,
}

/// Whether a channel still takes posts (X145).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "state", rename_all = "snake_case")]
pub enum ChannelState {
    Active,
    Archived { at: u64 },
}

/// A workspace-level conversation about one feature, between the user and
/// some of the workspace's teammates (X145).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Channel {
    pub id: String,
    pub workspace: String,
    pub name: String,
    /// What teammates write it as, without the `#`.
    pub slug: String,
    /// Project ids, one or more.
    pub projects: Vec<String>,
    pub goal: String,
    /// The channel's teammates, by id.
    pub teammates: Vec<String>,
    /// The linked task's key, such as `SAN-3`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub task: Option<String>,
    /// The tasks its teammates made from its chats, oldest first.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub tasks: Vec<ChannelTask>,
    /// The wiki pages its last close wrote its summary to: they stay where
    /// they are when it is renamed.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub summary_pages: Vec<String>,
    pub created_by: Author,
    pub created_at: u64,
    #[serde(flatten)]
    pub state: ChannelState,
    /// The sequence number of its last post; 0 with none.
    #[serde(default)]
    pub last_seq: u64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub paused: Option<ChannelPause>,
    /// The sequence number the runaway count starts after: the user's last
    /// post, answer or **Let them continue**.
    #[serde(default)]
    pub run_from: u64,
    /// How many posts its teammates make in a row without the user before
    /// it pauses; 0 is no limit.
    #[serde(default = "default_pause_after")]
    pub pause_after: u32,
    /// Whom the user last talked with here, by id: whom a post of the user's
    /// woke, whose Ask or Decision the user settled, or who posted
    /// to the user since.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub talking_with: Vec<String>,
}

/// What a channel's [`Channel::pause_after`] is until the user sets it.
pub const PAUSE_AFTER: u32 = 12;

fn default_pause_after() -> u32 {
    PAUSE_AFTER
}

/// A task a teammate made from its chat in a channel (X145).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ChannelTask {
    /// Its connection and key: `linear:acme SAN-15`.
    pub id: String,
    pub title: String,
    /// The teammate that made it.
    pub owner: String,
    /// The tasks it waits for, by id, as the teammate said. The tracker is
    /// not told, and not asked.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub after: Vec<String>,
}

/// Where the work on a channel's task is (X145), beside its board state.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum WorkState {
    /// A task it waits for is not done.
    Waiting,
    Ready,
    /// A session of the channel works on it.
    Claimed,
    /// That session waits for the user.
    Blocked,
    Completed,
    /// That session's agent ended with an error.
    Failed,
    Canceled,
}

/// A task as a channel's pinned state lists it (X145).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ChannelTaskRow {
    /// Its connection and key, or the key alone when no board has it.
    pub id: String,
    pub key: String,
    pub title: String,
    /// The teammate that works on it, else the one that made it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub owner: Option<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub after: Vec<String>,
    pub state: WorkState,
    /// The channel's session on it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub session: Option<String>,
}

/// What a post is (X145). A post without a type from a teammate to a
/// teammate is side talk.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PostKind {
    Message,
    Ask,
    Handoff,
    Decision,
    Blocker,
    Done,
    SideTalk,
    System,
}

/// A file attached to a post, stored once by its SHA-256 (X145).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ChannelFile {
    pub sha256: String,
    pub name: String,
    pub size: u64,
}

/// One entry in a channel's feed (X145). Never edited or deleted.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Post {
    pub id: String,
    pub channel: String,
    /// Its place in the channel, from 1.
    pub seq: u64,
    pub author: Author,
    pub kind: PostKind,
    pub text: String,
    /// The teammates it is addressed to, by id.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub to: Vec<String>,
    /// An Ask's choices.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub options: Vec<String>,
    /// The channel's teammates it @mentions, by id.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub mentions: Vec<String>,
    /// The task keys it names, such as `SAN-15`.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub task_keys: Vec<String>,
    /// An Ask's or a Blocker's answer, once given.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub answer: Option<Answer>,
    /// Where a Decision stands.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub decision: Option<DecisionState>,
    /// The files attached to it.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub files: Vec<ChannelFile>,
    /// The user asked it aside, or it answers such a message: the
    /// teammate's work went on.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub aside: bool,
    /// Where in its channel chat a teammate wrote it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub work: Option<PostWork>,
    pub at: u64,
}

/// The place in a teammate's channel chat a post was written at (X145).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PostWork {
    pub chat: TerminalId,
    /// The chat's last item then.
    pub item: String,
    /// When the turn it was written in started, ms.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub started_at: Option<u64>,
}

/// How the user's post reaches a teammate at work (X145).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PostDelivery {
    /// It waits until the teammate's running step ends.
    #[default]
    Queue,
    /// What runs is stopped for it.
    Now,
    /// It is answered from the conversation, and the work goes on.
    Aside,
}

/// A teammate's chat in a channel (X145), at work or at rest.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ChannelAgentChat {
    pub teammate: String,
    pub chat: TerminalId,
}

/// The word a channel's row shows (X145).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ChannelStateWord {
    /// One of its teammates' channel chats works.
    Active,
    /// An Ask or a Blocker waits for the user's answer, or a Decision for
    /// the user's approval.
    WaitingOnYou,
    /// It is archived.
    Done,
}

/// What a channel's session, or a teammate's chat in the channel, waits on
/// the user for (X145). Answered as any chat's request is, with `chat.permission`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ChannelPermission {
    /// Empty for a teammate's chat in the channel, whose `session_name` is the channel's `#slug`.
    pub session: String,
    pub session_name: String,
    /// The teammate that started the session; `None` once the user took it over.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub teammate: Option<String>,
    /// The key of the session's task.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub task: Option<String>,
    /// The chat that asks.
    pub terminal: TerminalId,
    pub ask: PermissionAsk,
}

/// A channel as its row in a sidebar shows it (X145).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ChannelRow {
    #[serde(flatten)]
    pub channel: Channel,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub state_word: Option<ChannelStateWord>,
    pub needs_you: bool,
    /// Teammates' posts after the user's read position.
    pub unread: u64,
    /// Whom the user's next message wakes when it names nobody, by id: whom
    /// the user last talked with.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub follow_up: Vec<String>,
    /// What its sessions wait for the user to allow, oldest first.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub permissions: Vec<ChannelPermission>,
    /// The channel chats that work or wait for the user, by teammate; one at
    /// rest is left out.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub chats: Vec<ChannelChatState>,
    /// Every teammate's chat in it, for the apps to show, at rest or not.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub agent_chats: Vec<ChannelAgentChat>,
    /// The teammates, by id, whose ended chats in it are kept: see
    /// `channel.history`.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub kept_chats: Vec<String>,
}

/// What a teammate's channel chat does now (X145): `working` or `blocked`.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub struct ChannelChatState {
    pub teammate: String,
    pub state: String,
}

/// A workspace's daily digest of its channels (X145), made at 8:00.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ChannelDigest {
    pub workspace: String,
    /// The day it was made for, as `2026-12-21`.
    pub day: String,
    pub at: u64,
    /// One per channel active, created or closed since the last digest.
    pub lines: Vec<ChannelDigestLine>,
    /// What its channels cost the day before, in dollars, and how many of
    /// them cost anything.
    #[serde(default)]
    pub spent: f64,
    #[serde(default)]
    pub spent_in: u64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ChannelDigestLine {
    pub channel: String,
    pub slug: String,
    /// Such as "2 tasks done, 1 decision waiting, 1 ask".
    pub text: String,
}

/// What a channel keeps pinned, worked out from its feed (X145). The linked
/// task's board state comes from the app's own task snapshot.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ChannelPinned {
    pub goal: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub task: Option<String>,
    /// Recorded Decisions, oldest first.
    pub decisions: Vec<Post>,
    /// Asks and Blockers not answered yet, to the user or to a teammate.
    pub open: Vec<Post>,
    /// What its chats and sessions cost today, in dollars: shown, never
    /// limited.
    #[serde(default)]
    pub spent_today: f64,
    /// The linked task, then those its teammates made or work on.
    #[serde(default)]
    pub tasks: Vec<ChannelTaskRow>,
}

/// How an Ask or a Blocker was answered (X145): one of its options, or text.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Answer {
    pub by: Author,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub option: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub text: Option<String>,
    pub at: u64,
}

/// A teammate's Decision is proposed until the user approves it, which
/// records it, or rejects it; the user's own is recorded at once (X145).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "state", rename_all = "snake_case")]
pub enum DecisionState {
    Proposed,
    Recorded { by: Author, at: u64 },
    Rejected { by: Author, at: u64 },
}

/// A teammate as another teammate sees it (X131).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TeamMember {
    pub name: String,
    pub role: String,
    pub paused: bool,
    /// The name of the teammate it reports to; none is the user.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reports_to: Option<String>,
    /// Whether this is the one that asked.
    pub you: bool,
}

/// The colours a workspace can have, as the design names them.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum WorkspaceColor {
    Clay,
    Blue,
    Violet,
    Sand,
    Grey,
}

/// How a pull request got into a session's list (X140).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PrLink {
    /// The session's agent or a terminal created it.
    Created,
    /// The branch lookup found it.
    Found,
    /// The user linked it.
    Manual,
}

/// A pull request the session opened (X140).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct LinkedPr {
    pub number: u64,
    pub url: String,
    pub how: PrLink,
    /// When it was linked, in milliseconds since the epoch.
    pub at: u64,
}

/// A pull request of a session's list with its state (X140).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SessionPr {
    #[serde(flatten)]
    pub pr: PullRequest,
    pub how: PrLink,
}

/// A label on a session (X130): a short name in one of the workspace
/// colours.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SessionLabel {
    pub name: String,
    pub color: WorkspaceColor,
}

/// A named set of projects shown as one block in the sidebar (X5's
/// workspace, renamed in X32).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Section {
    pub id: String,
    pub name: String,
    #[serde(default)]
    pub project_ids: Vec<String>,
    #[serde(default)]
    pub view: SectionView,
    pub created_at: u64,
    /// Projects the section holds on other members of the account that
    /// this host has no project for (X68).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub missing: Vec<ProjectIdentity>,
}

/// Sidebar presentation of a section, persisted with it.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SectionView {
    /// `project` (default), `task` (X46), `status` or `none`.
    #[serde(default = "default_group")]
    pub group_by: String,
    /// `recent` (default), `created` or `name`.
    #[serde(default = "default_sort")]
    pub sort_by: String,
    /// Project ids to show; empty means all.
    #[serde(default)]
    pub filter: Vec<String>,
}

impl Default for SectionView {
    fn default() -> Self {
        Self {
            group_by: default_group(),
            sort_by: default_sort(),
            filter: Vec::new(),
        }
    }
}

fn default_group() -> String {
    "project".into()
}

fn default_sort() -> String {
    "recent".into()
}

/// A GitHub issue for Tasks mode (X44): a repository source's task.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct GhTask {
    /// `owner/repo`.
    pub repo: String,
    pub number: u64,
    pub title: String,
    #[serde(default)]
    pub body: String,
    pub url: String,
    pub closed: bool,
    /// `completed`, `not_planned`, `duplicate` or `reopened`; `None` when
    /// GitHub gives none.
    #[serde(default)]
    pub state_reason: Option<String>,
    /// Logins.
    #[serde(default)]
    pub assignees: Vec<String>,
    #[serde(default)]
    pub labels: Vec<String>,
    pub updated_ms: u64,
    /// Pull requests in the same repository that close the issue.
    #[serde(default)]
    pub closing_prs: Vec<u64>,
}

/// A GitHub issue's comment (X66).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct GhComment {
    pub id: String,
    /// `@login`; empty when GitHub gives none.
    pub author: String,
    /// Markdown.
    pub body: String,
    pub created_ms: u64,
}

/// An issue's comments (X66): oldest first, at most the newest 100, and
/// whether it has more.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct GhComments {
    pub comments: Vec<GhComment>,
    #[serde(default)]
    pub more: bool,
}

/// An open GitHub Project (X50 Add a board): its Status field's options are
/// the board's columns.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct GhProject {
    /// The project's node id, for moves.
    pub id: String,
    /// The user or organisation that owns it.
    pub owner: String,
    pub number: u64,
    pub title: String,
    /// The Status field's node id, for moves; `None` when it has none.
    #[serde(default)]
    pub status_field: Option<String>,
    #[serde(default)]
    pub options: Vec<GhOption>,
}

/// An option of a Project's Status field.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct GhOption {
    pub id: String,
    pub name: String,
}

/// A GitHub Project as a board reads it (X50 Sync): its Status options and
/// its items that are issues.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct GhProjectBoard {
    /// The project's node id, for moves.
    pub id: String,
    #[serde(default)]
    pub status_field: Option<String>,
    #[serde(default)]
    pub options: Vec<GhOption>,
    /// The name of its first number field, a card's estimate (X50 Cards show).
    #[serde(default)]
    pub number_field: Option<String>,
    pub items: Vec<GhProjectItem>,
}

/// A GitHub Project's item that is an issue (X50 Sync): drafts and pull
/// requests are left out.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct GhProjectItem {
    /// The item's node id, for moves.
    pub item: String,
    /// Its Status option's name; `None` when it has none.
    #[serde(default)]
    pub status: Option<String>,
    /// That option's id, which a board's columns match by (X50).
    #[serde(default)]
    pub option: Option<String>,
    /// Its value in the Project's first number field, when it has one.
    #[serde(default)]
    pub estimate: Option<f64>,
    pub task: GhTask,
}

/// A new issue from a board column (X52): the issue, and its node id for a GitHub Project.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct GhCreated {
    pub task: GhTask,
    pub node: String,
}

/// What the new-issue form offers for a repository (X52).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct GhCreateChoices {
    /// gh's login.
    pub me: String,
    /// The logins issues can be assigned to.
    pub people: Vec<String>,
    pub labels: Vec<String>,
    /// Whether gh's user can set assignees and labels (triage access or more).
    pub can_set: bool,
}

/// A linked git work tree of a project (X45).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Worktree {
    pub path: String,
    /// `None` when the work tree is on a detached HEAD.
    pub branch: Option<String>,
    pub last_commit_ms: u64,
}

/// A tracker issue a session is linked to (X46). `connection` is the app's
/// id for the tracker connection (X44); the daemon never talks to trackers.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct TaskRef {
    pub connection: String,
    pub key: String,
    pub url: String,
}

/// An issue or pull request a session can start from (composer source picker).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct IssueRef {
    pub number: u64,
    pub title: String,
    #[serde(default)]
    pub body: String,
    pub url: String,
    /// Set for pull requests.
    #[serde(default)]
    pub head_branch: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct RestoreEntry {
    pub kind: TerminalKind,
    pub title: String,
    pub cwd: String,
    pub command: Vec<String>,
    pub agent: Option<String>,
    /// Live terminal this entry describes; reassigned on restore.
    #[serde(default, alias = "session")]
    pub terminal: Option<TerminalId>,
    /// The Claude profile folder the agent ran in (X33); its conversation
    /// can only be continued there.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub config_dir: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct FileChange {
    pub path: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub old_path: Option<String>,
    /// One of `added`, `modified`, `deleted`, `renamed`, `untracked`, `conflicted`.
    pub status: String,
    pub staged: bool,
    pub unstaged: bool,
    pub additions: u32,
    pub deletions: u32,
    pub binary: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct GitStatus {
    pub branch: Option<String>,
    pub head: Option<String>,
    pub upstream: Option<String>,
    pub ahead: u32,
    pub behind: u32,
    /// Ref the diff is computed against: the workspace base (its merge base
    /// with HEAD), `origin/<base>`, HEAD, or the empty tree (X102).
    pub against: String,
    /// The requested base could not be resolved (typo, or not fetched), so
    /// the diff fell back to HEAD and committed work is not shown.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub base_missing: Option<String>,
    pub files: Vec<FileChange>,
    pub additions: u32,
    pub deletions: u32,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct FileVersions {
    pub original: Option<String>,
    pub modified: Option<String>,
    pub binary: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Commit {
    pub sha: String,
    pub subject: String,
    pub author: String,
    pub time: u64,
}

/// A project's base branch against `origin` (spec X13).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct BaseStatus {
    pub branch: String,
    /// `origin/<branch>`.
    pub upstream: String,
    /// Local commits that are not on the upstream.
    pub ahead: u32,
    /// Upstream commits that are not local.
    pub behind: u32,
    /// The incoming commits, newest first, at most 20.
    pub commits: Vec<Commit>,
    /// The work tree that has the branch checked out, if any.
    pub checkout: Option<String>,
    /// Why the fetch asked for failed; the counts then come from the refs
    /// already there.
    pub fetch_error: Option<String>,
}

/// What `git.pull_base` did.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct BasePull {
    pub pulled: u32,
    /// The branch's new head.
    pub head: String,
}

/// The `git.base_pulled` event: which project's base branch a pull moved,
/// and what the pull did.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct BasePulled {
    /// The repository's top folder, as `Project::path` holds it.
    pub path: String,
    pub branch: String,
    #[serde(flatten)]
    pub pull: BasePull,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct DirEntry {
    pub name: String,
    pub path: String,
    pub is_dir: bool,
    pub size: u64,
    pub ignored: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct FileContent {
    pub path: String,
    pub content: String,
    pub binary: bool,
    pub truncated: bool,
    pub size: u64,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PullRequest {
    pub number: u64,
    pub url: String,
    pub state: String,
    pub title: String,
    #[serde(default)]
    pub checks: Vec<CheckRun>,
    #[serde(default)]
    pub review_decision: Option<String>,
    /// A draft does not count as opened for Keep in step (X46).
    #[serde(default)]
    pub draft: bool,
    /// The PR branch's last commit (`headRefOid`). GitHub keeps it after a
    /// merge, so it is not unpushed work (X55).
    #[serde(default)]
    pub head_oid: Option<String>,
    /// When GitHub last changed it (`updatedAt`): new reviews and comments
    /// change it (X117).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub updated_at: Option<String>,
    /// When it was opened (`createdAt`), for auto-fix's "opened from now
    /// on" (X117).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub created_at: Option<String>,
}

/// A GitHub stack of dependent pull requests (spec X11).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PrStack {
    pub number: u64,
    pub base: String,
    /// 1-based position of the asked-for PR; 1 is closest to `base`.
    pub position: u64,
    pub size: u64,
    /// Bottom of the stack first.
    pub prs: Vec<StackPr>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct StackPr {
    pub number: u64,
    pub title: String,
    pub url: String,
    /// `open`, `merged` or `closed`, as in [`PullRequest::state`].
    pub state: String,
    pub draft: bool,
    pub branch: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct CheckRun {
    pub name: String,
    pub status: String,
    pub conclusion: Option<String>,
    pub url: Option<String>,
}

/// `daemon.update`'s answer (X69): this daemon's version and the one it
/// hands over to.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct DaemonUpdated {
    pub from: String,
    pub to: String,
}

/// `daemon.restart`'s answer (X120): the pid of the daemon that answered,
/// which a fresh one replaces.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct DaemonRestarted {
    pub pid: u32,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct DaemonInfo {
    pub version: String,
    pub protocol: u32,
    pub pid: u32,
    pub host: String,
    pub home: String,
    /// The daemon's data folder: `~/.moonlet`, or `$MOONLET_HOME` (X55
    /// shows its worktrees folder).
    #[serde(default)]
    pub data_dir: String,
    pub started_at: u64,
    #[serde(alias = "sessions")]
    pub terminals: usize,
    /// Started by the launch daemon at system start, outside any login
    /// session: it cannot read the Keychain, and a daemon started at login
    /// takes its terminals over (X113).
    #[serde(default)]
    pub started_at_boot: bool,
}

// ------------------------------------------------------------ chat (X6)

/// One entry in a structured agent conversation. Streaming updates replace
/// the item with the same `id`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ChatItem {
    pub id: String,
    /// `user`, `assistant`, `thinking`, `tool`, `system` or `error`.
    pub kind: String,
    #[serde(default)]
    pub text: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tool: Option<ToolCall>,
    pub ts: u64,
    /// Still streaming.
    #[serde(default)]
    pub partial: bool,
    /// On the final assistant message of a completed turn (X16).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub turn: Option<TurnTime>,
    /// On an `error` item: the agent's code for what went wrong, e.g.
    /// `authentication_failed` when its login is missing or expired.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cause: Option<String>,
}

/// When a turn started and ended, in milliseconds since the epoch.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct TurnTime {
    pub started_at: u64,
    pub ended_at: u64,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ToolCall {
    pub name: String,
    /// One line for the collapsed row, e.g. the command or file path.
    pub summary: String,
    #[serde(default)]
    pub input: serde_json::Value,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub output: Option<String>,
    /// `running`, `ok`, `error` or `denied`.
    pub status: String,
    /// Unified diff for edits, when known.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub diff: Option<String>,
}

/// The agent asks to use a tool and waits for the user.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PermissionAsk {
    pub id: String,
    pub tool: String,
    pub summary: String,
    #[serde(default)]
    pub input: serde_json::Value,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reason: Option<String>,
    /// "Always allow" is meaningful for this request.
    #[serde(default)]
    pub can_always: bool,
    /// Preview of a file change, when the request is an edit.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub diff: Option<String>,
    /// When the agent asked (ms), for "waiting 2m" (X40).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub asked_at: Option<u64>,
    /// The task id of the subagent that asks; `None` for the main agent (X42).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub agent: Option<String>,
}

/// A subagent the main agent launched with its `Agent` tool (X42).
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Subagent {
    /// Claude's task id.
    pub id: String,
    /// The `Agent` tool call that launched it.
    pub tool_use_id: String,
    pub description: String,
    /// The subagent type, e.g. `general-purpose`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub kind: Option<String>,
    /// The brief the main agent gave it.
    #[serde(default)]
    pub prompt: String,
    /// `running`, `done`, `failed` or `stopped`.
    pub status: String,
    pub started_at: u64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ended_at: Option<u64>,
    /// How long it ran by Claude's count, once it ended.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub duration_ms: Option<u64>,
    /// What it does now, e.g. "Running pnpm test".
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub activity: Option<String>,
    #[serde(default)]
    pub tokens: u64,
    #[serde(default)]
    pub tool_uses: u64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub model: Option<String>,
    /// Its final message, once done or failed.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub report: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
    /// Its latest tool calls, without their output.
    #[serde(default)]
    pub tools: Vec<SubagentTool>,
    /// The report it handed back with `SubagentHandback` during this run,
    /// which becomes `report` once it is done. The daemon's own; never sent.
    #[serde(skip)]
    pub handback: Option<String>,
}

/// One tool call of a subagent (X42).
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct SubagentTool {
    pub id: String,
    pub name: String,
    pub summary: String,
    /// `running`, `ok`, `error` or `denied`.
    pub status: String,
    /// Lines added and removed by an edit.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub added: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub removed: Option<u32>,
}

/// A chat an archived session had, kept with its transcript (X86).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ArchivedChat {
    pub id: TerminalId,
    pub title: String,
    pub agent: String,
    pub items: Vec<ChatItem>,
    /// How many of the oldest items this answer leaves out, because the
    /// session's chats are too long for one frame (X81). Set only in an
    /// answer to `session.history`, never in the stored chat.
    #[serde(default, skip_serializing_if = "is_zero")]
    pub left_out: u64,
}

impl ArchivedChat {
    /// The chat with its newest items that fit in `limit` bytes of JSON
    /// together with its id, title and agent, which are never cut; `left_out`
    /// counts the older ones. A chat that fits is unchanged.
    pub fn newest_within(mut self, limit: usize) -> ArchivedChat {
        let mut items = std::mem::take(&mut self.items);
        self.left_out = items.len() as u64;
        let cut = oldest_cut(&items, json_len(&self), limit);
        self.items = items.split_off(cut);
        self.left_out = cut as u64;
        self
    }
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct ChatState {
    #[serde(default)]
    pub items: Vec<ChatItem>,
    #[serde(default)]
    pub pending: Vec<PermissionAsk>,
    /// `idle`, `working`, `blocked`, `done` or `error`.
    #[serde(default)]
    pub status: String,
    #[serde(default)]
    pub model: Option<String>,
    #[serde(default)]
    pub effort: Option<String>,
    /// Claude permission mode (`auto`, `manual`, `acceptEdits`, `plan`, `bypassPermissions`); `None` means the agent default.
    #[serde(default)]
    pub mode: Option<String>,
    #[serde(default)]
    pub cost_usd: f64,
    #[serde(default)]
    pub input_tokens: u64,
    #[serde(default)]
    pub output_tokens: u64,
    /// When the running turn started (ms), for the elapsed timer.
    #[serde(default)]
    pub turn_started_at: Option<u64>,
    /// The agent's own conversation id (Claude session id, Codex thread id).
    #[serde(default)]
    pub agent_session: Option<String>,
    /// A forked session's chat (X112): the conversation it came from, which
    /// its agent's first start makes a new one from. Carried with the state
    /// so a chat that moves to another member (X73) before then still forks.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub fork_of: Option<String>,
    #[serde(default)]
    pub slash_commands: Vec<String>,
    /// The agent's subagents, for the `+` menu (X29).
    #[serde(default)]
    pub agents: Vec<NamedItem>,
    /// Directories added with `chat.add_dir` (X29).
    #[serde(default)]
    pub add_dirs: Vec<String>,
    /// The agent's MCP servers; `None` until the agent has answered (X29).
    #[serde(default)]
    pub mcp_servers: Option<Vec<McpServer>>,
    /// Messages sent while a turn was running that the agent has not read
    /// yet, oldest first (X49).
    #[serde(default)]
    pub queued: Vec<QueuedMessage>,
    /// How full the agent's context window is; `None` until it has said (X34).
    #[serde(default)]
    pub context: Option<ContextUsage>,
    /// Subagents the agent launched, oldest first (X42).
    #[serde(default)]
    pub subagents: Vec<Subagent>,
    /// The models the agent offers, from Claude Code's answer to
    /// `initialize`; empty until it has answered (X105).
    #[serde(default)]
    pub models: Vec<ClaudeModel>,
    /// The transcript has a plan, an `ExitPlanMode` call with one: the app
    /// shows the Plan tab by it while the items are not in memory (X24).
    #[serde(default)]
    pub has_plan: bool,
    /// How many of the oldest items this answer leaves out, because the chat
    /// is too long for one frame (X81). Set only in an answer to
    /// `chat.state`, never in the stored state.
    #[serde(default, skip_serializing_if = "is_zero")]
    pub left_out: u64,
}

fn is_zero(n: &u64) -> bool {
    *n == 0
}

impl ChatState {
    /// The chat with its newest items that fit in `limit` bytes of JSON
    /// together with everything else in it, which is never cut; `left_out`
    /// counts the older ones. A chat that fits is unchanged.
    pub fn newest_within(mut self, limit: usize) -> ChatState {
        let mut items = std::mem::take(&mut self.items);
        self.left_out = items.len() as u64;
        let cut = oldest_cut(&items, json_len(&self), limit);
        self.items = items.split_off(cut);
        self.left_out = cut as u64;
        self
    }
}

/// How many of `items`, the oldest, do not fit when the newest are kept
/// within `limit` bytes of JSON and `base` bytes are taken already.
fn oldest_cut(items: &[ChatItem], base: usize, limit: usize) -> usize {
    let mut size = base;
    let fit = items.iter().rev().take_while(|i| {
        size += json_len(i) + 1;
        size <= limit
    });
    items.len() - fit.count()
}

/// How many bytes `v` takes as JSON, counted without keeping them.
pub(crate) fn json_len(v: &impl Serialize) -> usize {
    struct Count(usize);
    impl std::io::Write for Count {
        fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
            self.0 += buf.len();
            Ok(buf.len())
        }
        fn flush(&mut self) -> std::io::Result<()> {
            Ok(())
        }
    }
    let mut n = Count(0);
    let _ = serde_json::to_writer(&mut n, v);
    n.0
}

/// A message waiting in the agent's queue (X49).
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
pub struct QueuedMessage {
    /// The uuid the message was sent to the agent with.
    pub id: String,
    pub text: String,
    /// Send now was asked for it, and the agent has not read it yet.
    #[serde(default)]
    pub sending: bool,
}

/// An aside's answer (X49): a side question answered from a chat's
/// conversation by a separate Claude, outside the chat.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
pub struct AsideAnswer {
    pub text: String,
    pub cost_usd: f64,
    pub duration_ms: u64,
}

/// The agent's context window, from Claude's `get_context_usage` (X34).
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
pub struct ContextUsage {
    /// Tokens in the context now.
    pub used: u64,
    /// The window size.
    pub max: u64,
    /// Where the agent compacts on its own; `None` when auto-compact is off.
    #[serde(default)]
    pub auto_compact_at: Option<u64>,
    /// What fills the context, in the agent's order.
    #[serde(default)]
    pub categories: Vec<ContextCategory>,
}

/// One part of the context, such as `System prompt` or `Messages` (X34).
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
pub struct ContextCategory {
    pub name: String,
    pub tokens: u64,
}

/// One of the agent's MCP servers (X29).
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
pub struct McpServer {
    pub name: String,
    /// `connected`, `needs-auth`, `authing`, `failed`, `pending` or `disabled`.
    pub status: String,
    /// `http`, `sse`, `stdio`, `ws`, `sdk` or `claude.ai`.
    pub transport: String,
    /// The URL, or the command and its arguments.
    #[serde(default)]
    pub endpoint: Option<String>,
    #[serde(default)]
    pub scope: Option<String>,
    #[serde(default)]
    pub error: Option<String>,
    #[serde(default)]
    pub tools: Vec<String>,
    /// The sign-in page while the server is `authing`.
    #[serde(default)]
    pub auth_url: Option<String>,
}

/// An image sent with a message (X29), base64-encoded.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
pub struct ChatImage {
    pub name: String,
    pub media_type: String,
    pub data: String,
}

/// A Claude account's usage limits, from Claude Code's answer to
/// `get_usage` (X115): what `/usage` shows.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct ClaudeUsage {
    /// The subscription, such as `pro`, `max` or `team`.
    pub plan: Option<String>,
    /// The limits, in Claude Code's order.
    pub limits: Vec<UsageLimit>,
    /// When Claude Code answered, in ms since the epoch.
    pub at: u64,
}

/// One usage limit (X115), such as the 5-hour session or a model's week.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct UsageLimit {
    /// Claude Code's kind: `session`, `weekly_all`, `weekly_scoped`.
    pub kind: String,
    /// Claude Code's group: `session` or `weekly`.
    pub group: String,
    /// The model a scoped limit counts, such as "Fable".
    pub model: Option<String>,
    /// How much of it is used, 0 to 100.
    pub percent: u32,
    /// Claude Code's `normal`, `warning` or `critical`.
    pub severity: String,
    /// When it resets, ISO 8601.
    pub resets_at: Option<String>,
}

/// A model Claude Code offers, from its answer to `initialize` (X105).
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct ClaudeModel {
    /// What `--model` takes: an alias such as `fable`, or a full id.
    pub value: String,
    /// Claude Code's name for it, such as "Fable 5.2".
    pub label: String,
    pub description: String,
    /// The model the value stands for, such as `claude-fable-5-2`.
    pub resolved: String,
    /// The `--effort` levels it supports; empty when it has none.
    pub efforts: Vec<String>,
}

/// A name with a one-line description, such as a subagent.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
pub struct NamedItem {
    pub name: String,
    #[serde(default)]
    pub description: String,
}

/// When an account change was made (X68): a hybrid logical clock and the
/// member that made it. Ordered by time, then counter, then member, so
/// every member orders changes the same way.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub struct Stamp {
    pub ms: u64,
    pub n: u32,
    pub member: String,
}

/// One change to the account state (X68): one field of one record set, or
/// the record deleted. `seq` counts the changes its member has made.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Change {
    pub stamp: Stamp,
    pub seq: u64,
    pub kind: String,
    pub id: String,
    pub op: ChangeOp,
}

/// A change by its log and number (X68): the one change log `member`
/// made under `seq`.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub struct ChangeRef {
    pub member: String,
    pub seq: u64,
}

/// What a [`Change`] does to its record (X68).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ChangeOp {
    /// Sets one field; the change with the latest stamp gives the field
    /// its value.
    Set { field: String, value: serde_json::Value },
    /// Deletes the record, for good: later changes to it are ignored.
    Delete,
}

#[cfg(test)]
mod tests {
    use super::*;

    /// X142 10a: a wiki list with nothing to say of the sync reads as an
    /// app from before 10a knows it.
    #[test]
    fn a_wiki_list_with_nothing_of_the_sync_has_only_the_older_fields() {
        let list = WikiList { available: true, ..WikiList::default() };
        assert_eq!(serde_json::to_string(&list).unwrap(), r#"{"available":true,"pages":[],"more":false}"#);
    }

    /// A chat terminal as the daemon saves it, with `design` as given.
    fn chat_info(design: &str) -> String {
        format!(
            r#"{{"id":4,"kind":"agent","title":"Design · storefront","cwd":"/d","command":["claude"],"agent":"claude","agent_state":"idle","cols":80,"rows":24,"pid":null,"chat":true{design},"created_at":1,"last_output_at":1}}"#
        )
    }

    /// X73: an owner that is not asleep is listed as a host from before
    /// lists it, and a list from before reads as not asleep.
    #[test]
    fn an_owner_said_to_be_asleep_is_marked_so_and_one_from_before_reads_as_awake() {
        let asleep = SessionOwner { worker: "w1".into(), name: "MacBook".into(), reachable: false, unreachable_since: Some(1_790_000_000_000), asleep: true };
        assert_eq!(
            serde_json::to_value(&asleep).unwrap(),
            serde_json::json!({ "worker": "w1", "name": "MacBook", "reachable": false, "unreachable_since": 1_790_000_000_000u64, "asleep": true })
        );
        let awake = SessionOwner { asleep: false, reachable: true, unreachable_since: None, ..asleep };
        assert_eq!(serde_json::to_value(&awake).unwrap(), serde_json::json!({ "worker": "w1", "name": "MacBook", "reachable": true }));
        let old: SessionOwner = serde_json::from_str(r#"{"worker":"w1","name":"MacBook","reachable":false,"unreachable_since":1790000000000}"#).unwrap();
        assert!(!old.asleep);
    }

    #[test]
    fn a_terminal_saved_as_design_true_reads_as_a_sync_agent() {
        let old: TerminalInfo = serde_json::from_str(&chat_info(r#","design":true"#)).unwrap();
        assert_eq!(
            old.design,
            Some(DesignAgent { kind: DesignAgentKind::Sync, workspace: String::new(), slug: String::new(), name: String::new() })
        );
        let plain: TerminalInfo = serde_json::from_str(&chat_info(r#","design":false"#)).unwrap();
        assert_eq!(plain.design, None);
        let none: TerminalInfo = serde_json::from_str(&chat_info("")).unwrap();
        assert_eq!(none.design, None);
    }

    #[test]
    fn a_design_agents_tag_names_its_kind_workspace_slug_and_name() {
        let tagged = r#","design":{"kind":"design","workspace":"w1","slug":"settings-page","name":"Settings page"}"#;
        let info: TerminalInfo = serde_json::from_str(&chat_info(tagged)).unwrap();
        assert_eq!(
            info.design,
            Some(DesignAgent {
                kind: DesignAgentKind::Design,
                workspace: "w1".into(),
                slug: "settings-page".into(),
                name: "Settings page".into()
            })
        );
        // Written back the same way; a terminal without one writes no key.
        assert!(serde_json::to_string(&info).unwrap().contains(tagged), "{}", serde_json::to_string(&info).unwrap());
        let none: TerminalInfo = serde_json::from_str(&chat_info("")).unwrap();
        assert!(!serde_json::to_string(&none).unwrap().contains("design"));
    }

    /// A chat of `texts`, each an assistant message `m1`, `m2`…, with a
    /// request that waits for the user.
    fn chat(texts: &[String]) -> ChatState {
        let items: Vec<_> = texts.iter().enumerate().map(|(i, t)| serde_json::json!({ "id": format!("m{}", i + 1), "kind": "assistant", "text": t, "ts": 1 })).collect();
        serde_json::from_value(serde_json::json!({
            "items": items,
            "status": "blocked",
            "pending": [{ "id": "p1", "tool": "Bash", "summary": "rm -rf build" }],
        }))
        .unwrap()
    }

    fn ids(st: &ChatState) -> Vec<&str> {
        st.items.iter().map(|i| i.id.as_str()).collect()
    }

    #[test]
    fn a_chat_that_fits_is_answered_whole_and_unchanged() {
        let whole = chat(&["a".repeat(100), "b".repeat(100)]);
        let answer = whole.clone().newest_within(10_000);
        assert_eq!(answer, whole);
        assert!(!serde_json::to_string(&answer).unwrap().contains("left_out"));
    }

    #[test]
    fn a_chat_too_long_keeps_its_newest_items_in_order_and_says_how_many_it_leaves_out() {
        // Five messages of about 1,000 bytes: three fit in 4,000 with the rest.
        let answer = chat(&["a", "b", "c", "d", "e"].map(|t| t.repeat(1000))).newest_within(4_000);
        assert_eq!(ids(&answer), ["m3", "m4", "m5"]);
        assert_eq!(answer.left_out, 2);
        assert_eq!(answer.pending[0].id, "p1");
        assert!(serde_json::to_vec(&answer).unwrap().len() <= 4_000);
    }

    #[test]
    fn items_are_measured_as_they_are_sent_not_by_their_characters() {
        // A control character takes six bytes in JSON: 1,000 of them 6,000.
        let answer = chat(&["\u{1}".repeat(1000), "b".repeat(1000)]).newest_within(4_000);
        assert_eq!(ids(&answer), ["m2"]);
        assert_eq!(answer.left_out, 1);
    }

    #[test]
    fn a_newest_item_too_large_alone_leaves_no_items_and_counts_them_all() {
        let answer = chat(&["a".repeat(10), "b".repeat(10), "c".repeat(5000)]).newest_within(4_000);
        assert!(answer.items.is_empty());
        assert_eq!(answer.left_out, 3);
        assert_eq!(answer.pending[0].id, "p1");
    }

    #[test]
    fn what_is_not_an_item_is_measured_too_and_never_cut() {
        let mut long = chat(&["a".repeat(10)]);
        long.queued = vec![QueuedMessage { id: "q1".into(), text: "q".repeat(5000), sending: false }];
        let answer = long.newest_within(4_000);
        assert!(answer.items.is_empty());
        assert_eq!(answer.left_out, 1);
        assert_eq!(answer.queued[0].text.len(), 5000);
        assert_eq!(answer.pending[0].id, "p1");
    }

    /// An archived chat of `texts`, each an assistant message `m1`, `m2`…
    fn archived(texts: &[String]) -> ArchivedChat {
        let items: Vec<_> = texts.iter().enumerate().map(|(i, t)| serde_json::json!({ "id": format!("m{}", i + 1), "kind": "assistant", "text": t, "ts": 1 })).collect();
        serde_json::from_value(serde_json::json!({ "id": 7, "title": "Fix the build", "agent": "claude", "items": items })).unwrap()
    }

    fn archived_ids(chat: &ArchivedChat) -> Vec<&str> {
        chat.items.iter().map(|i| i.id.as_str()).collect()
    }

    #[test]
    fn an_archived_chat_that_fits_is_answered_whole_and_unchanged() {
        let whole = archived(&["a".repeat(100), "b".repeat(100)]);
        let answer = whole.clone().newest_within(10_000);
        assert_eq!(answer, whole);
        assert!(!serde_json::to_string(&answer).unwrap().contains("left_out"));
    }

    #[test]
    fn an_archived_chat_too_long_keeps_its_newest_items_in_order_and_says_how_many_it_leaves_out() {
        // Five messages of about 1,000 bytes: three fit in 4,000 with the rest.
        let answer = archived(&["a", "b", "c", "d", "e"].map(|t| t.repeat(1000))).newest_within(4_000);
        assert_eq!(archived_ids(&answer), ["m3", "m4", "m5"]);
        assert_eq!(answer.left_out, 2);
        assert!(serde_json::to_vec(&answer).unwrap().len() <= 4_000);
    }

    #[test]
    fn an_archived_chats_id_title_and_agent_are_never_cut() {
        let answer = archived(&["a".repeat(10), "b".repeat(5000)]).newest_within(4_000);
        assert!(answer.items.is_empty());
        assert_eq!(answer.left_out, 2);
        assert_eq!((answer.id, answer.title.as_str(), answer.agent.as_str()), (7, "Fix the build", "claude"));
    }
}

/// Where an artifact changes (X114): a session, or a workspace.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct ArtifactHome {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub workspace: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub session: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub project: Option<String>,
    /// Its session is archived: it is read only.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub archived: bool,
}

/// One version of a plan artifact (X114).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ArtifactVersion {
    pub n: u32,
    /// `pending`, `approved`, `rejected` or `edited`.
    pub state: String,
    pub at: u64,
}

/// A plan or a design, as the Artifacts list shows it (X114).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ArtifactInfo {
    /// `plan:<session>:<key>` or `design:<id>`.
    pub id: String,
    /// `plan` or `design`.
    pub kind: String,
    pub name: String,
    pub home: ArtifactHome,
    pub updated_at: u64,
    /// A plan's latest version.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub version: Option<u32>,
    /// The sessions, other than its home, that refer to it.
    #[serde(default)]
    pub used_by: Vec<String>,
}

/// An artifact with a plan's text and versions (X114).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ArtifactText {
    pub info: ArtifactInfo,
    /// The text of the version read, for a plan.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub text: Option<String>,
    /// The version read.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub version: Option<u32>,
    #[serde(default)]
    pub versions: Vec<ArtifactVersion>,
}

/// An artifact a search found, and where (X114).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ArtifactMatch {
    pub id: String,
    /// `name` or `text`.
    pub field: String,
    /// The line the text was found on, cut around it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub snippet: Option<String>,
}
