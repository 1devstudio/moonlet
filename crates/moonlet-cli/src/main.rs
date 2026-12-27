//! `moonlet`: command-line companion to the moonlet app (A2, A6).
//!
//! Agent hooks call `moonlet hook claude|codex`; scripts use `moonlet notify`,
//! `moonlet ls`, `moonlet pane run` and `moonlet agent start`; agents open sessions
//! in other projects with `moonlet session new` (X22).

mod artifact;
mod design;
mod exec;
mod hook;
mod ps;
mod routine;
mod session;
mod task;
mod term;
mod worker;

use std::io::Read;
use std::path::PathBuf;
use std::time::Duration;

use anyhow::{Context, Result, bail};
use clap::{Parser, Subcommand, ValueEnum};
use moonlet_core::client::Client;
use moonlet_core::hooks::{self, HookPaths};
use moonlet_proto::TerminalId;
use moonlet_proto::methods::{
    self, AgentReport, ChatSend, ChatStateAsk, SessionCreate, TerminalCreate, TerminalRef, TerminalWrite,
};
use moonlet_proto::types::{
    AgentState, ChatState, Project, Session, StateSource, TerminalInfo, TerminalKind,
};

#[derive(Parser)]
#[command(
    name = "moonlet",
    version,
    about = "Control moonlet sessions and agents from the shell"
)]
struct Cli {
    /// Daemon socket (defaults to $MOONLET_SOCK or ~/.moonlet/run/moonletd.sock).
    #[arg(long, env = "MOONLET_SOCK", global = true)]
    socket: Option<PathBuf>,
    #[command(subcommand)]
    cmd: Cmd,
}

#[derive(Subcommand)]
enum Cmd {
    /// Report agent state for the current pane.
    Notify {
        #[arg(long, value_enum)]
        state: StateArg,
        #[arg(long, short)]
        message: Option<String>,
        /// Session id (defaults to $MOONLET_TERMINAL_ID).
        #[arg(long, env = "MOONLET_TERMINAL_ID")]
        session: Option<TerminalId>,
    },
    /// Entry point for agent hooks. Never fails, so a missing daemon cannot break an agent.
    Hook {
        #[arg(value_enum)]
        agent: HookAgent,
        /// Payload passed as an argument (Codex); Claude Code uses stdin.
        payload: Option<String>,
    },
    /// Run a heavy command (X62). The `PreToolUse` hook rewrites an agent's
    /// approved heavy commands to this; with no central host to route it,
    /// the command runs here.
    Exec {
        /// The Claude Code tool call it runs for, so its job is found (X62).
        #[arg(long)]
        tool_use: Option<String>,
        /// A variable for the command alone, `NAME=value`: a routed line's
        /// assignments, which never reach `moonlet exec` itself.
        #[arg(long = "env", value_name = "NAME=VALUE", value_parser = parse_assignment)]
        env: Vec<(String, String)>,
        /// The host to run it on, by name or worker id: a routed line's
        /// `MOONLET_HOST` (X144).
        #[arg(long, value_name = "HOST")]
        on: Option<String>,
        /// The command and its arguments, after `--`.
        #[arg(trailing_var_arg = true, allow_hyphen_values = true, required = true)]
        command: Vec<String>,
    },
    /// Open a URL where you are (X75): what `moonlet-open`, `$BROWSER`,
    /// runs. Only http and https URLs.
    #[command(hide = true)]
    OpenUrl { url: String },
    /// Install, inspect or remove agent hooks.
    Hooks {
        #[command(subcommand)]
        action: HooksAction,
    },
    /// List sessions.
    Ls {
        #[arg(long)]
        json: bool,
    },
    /// List what a session's terminals and agents run, and what was left
    /// working in its worktree (X83), by name, never with their arguments.
    Ps {
        /// Session id (defaults to $MOONLET_SESSION, the one you run in).
        #[arg(long, env = "MOONLET_SESSION")]
        session: Option<String>,
        #[arg(long)]
        json: bool,
    },
    /// Stop processes of a session (X83): SIGTERM, then SIGKILL after 3 s.
    Kill {
        /// Pids from `moonlet ps`: the session's processes or its leftovers.
        #[arg(required_unless_present = "all", conflicts_with = "all")]
        pids: Vec<u32>,
        /// Every process of the session but its tabs' own shells and agents;
        /// never what was left in the worktree.
        #[arg(long)]
        all: bool,
        /// Session id (defaults to $MOONLET_SESSION, the one you run in).
        #[arg(long, env = "MOONLET_SESSION")]
        session: Option<String>,
    },
    /// Interact with a pane.
    Pane {
        #[command(subcommand)]
        action: PaneAction,
    },
    /// Call any daemon method and print the JSON result (for scripts).
    Rpc {
        method: String,
        /// JSON params, e.g. '{"path": "~/code/app"}'.
        params: Option<String>,
    },
    /// Start agents.
    Agent {
        #[command(subcommand)]
        action: AgentAction,
    },
    /// List the projects moonlet knows.
    Project {
        #[command(subcommand)]
        action: ProjectAction,
    },
    /// Open sessions (a worktree and an agent) and follow them.
    Session {
        #[command(subcommand)]
        action: SessionAction,
    },
    /// The boards of this workspace: list tasks, and, from a teammate's
    /// chat, move one or comment on it (X127).
    Task {
        #[command(subcommand)]
        action: TaskAction,
    },
    /// From a teammate's chat: its team, a question to a teammate and an
    /// answer to one that asked (X131).
    Team {
        #[command(subcommand)]
        action: TeamAction,
    },
    /// From a teammate's chat: post in a channel it is in, and answer an
    /// Ask or a Blocker addressed to it (X145).
    Channel {
        #[command(subcommand)]
        action: ChannelAction,
    },
    /// Design systems built from a project's code (X64), and designs made on them (X65).
    Design {
        #[command(subcommand)]
        action: DesignAction,
    },
    /// The workspace's plans and designs (X114): list them, read one, and
    /// refer your session to one, live and read only.
    Artifact {
        #[command(subcommand)]
        action: ArtifactAction,
    },
    /// Read the terminals of your session, with the user's approval (X31).
    Term {
        #[command(subcommand)]
        action: TermAction,
    },
    /// Cloud machines for heavy commands (X63), within the limits the
    /// user set.
    Worker {
        #[command(subcommand)]
        action: WorkerAction,
    },
}

#[derive(Subcommand)]
enum ChannelAction {
    /// Post in a channel, by its name without the `#`. Only the teammates
    /// it @mentions or addresses with --to wake.
    Post {
        channel: String,
        /// ask, handoff, decision, blocker or done; none is a message, or
        /// side talk when addressed to a teammate.
        #[arg(long = "type")]
        kind: Option<String>,
        /// A teammate of the channel the post is addressed to, by name.
        #[arg(long)]
        to: Vec<String>,
        /// An option of an Ask, for a one-tap answer.
        #[arg(long)]
        option: Vec<String>,
        /// A file to attach, at most 25 MB; up to 10.
        #[arg(long)]
        file: Vec<std::path::PathBuf>,
        #[arg(required = true)]
        text: Vec<String>,
    },
    /// Answer an Ask or a Blocker addressed to you, by its post id, with
    /// one of its options (--option) or text.
    Answer {
        channel: String,
        post: String,
        #[arg(long)]
        option: Option<String>,
        text: Vec<String>,
    },
    /// Read a channel you are in: the last 50 posts, or those after --since.
    Read {
        channel: String,
        /// A post number; only the posts after it.
        #[arg(long)]
        since: Option<u64>,
    },
    /// Create a channel; you are its first teammate.
    Create {
        #[arg(long)]
        name: String,
        /// Projects of the workspace you may work in, comma separated; none without it.
        #[arg(long, value_delimiter = ',')]
        projects: Vec<String>,
        #[arg(long, default_value = "")]
        goal: String,
        /// Other teammates to invite, by name, comma separated.
        #[arg(long, value_delimiter = ',')]
        teammates: Vec<String>,
        /// The task this channel is for.
        #[arg(long)]
        task: Option<String>,
    },
}

#[derive(Subcommand)]
enum TeamAction {
    /// List the teammates of this workspace and who reports to whom.
    Ls {
        #[arg(long)]
        json: bool,
    },
    /// Ask a teammate by name. The answer arrives in this chat as a message.
    Ask {
        name: String,
        #[arg(required = true)]
        text: Vec<String>,
    },
    /// Answer an ask by its id, as the message that asked gave it.
    Answer {
        id: String,
        #[arg(required = true)]
        text: Vec<String>,
    },
    /// Print a teammate's profile as JSON (X141). From a session's agent,
    /// or the chat of a teammate that may change profiles.
    Show { name: String },
    /// Change a teammate's profile (X141). Its words, looks, routines and
    /// pause change at once; what widens where it works, what it may do
    /// unasked or spend waits for the user to allow it in moonlet, and so
    /// do its instructions, routines and resuming it when it already does
    /// much unasked.
    Set(TeamSetArgs),
    /// What a teammate does on its own (X148): at a time of day, when a task
    /// lands in a column, or when a pull request is ready or merges.
    Routine {
        #[command(subcommand)]
        action: routine::RoutineAction,
    },
    /// Ask the user to hire a teammate in this workspace (X141). Nothing is
    /// hired until the user allows it in moonlet; change the rest of its
    /// profile with `team set` after.
    Hire {
        name: String,
        #[arg(long)]
        role: String,
        #[arg(long)]
        instructions: Option<String>,
        /// clay, blue, green, amber, red, violet, …
        #[arg(long)]
        color: Option<String>,
        #[arg(long)]
        model: Option<String>,
        #[arg(long)]
        effort: Option<String>,
        /// The permission mode of its sessions.
        #[arg(long)]
        mode: Option<String>,
        /// The projects it may work in, comma separated; all without it.
        #[arg(long)]
        projects: Option<String>,
    },
    /// Allow a permission request of one of your sessions, by its number.
    Allow { request: u64 },
    /// Refuse a permission request of one of your sessions, and say why.
    Deny {
        request: u64,
        #[arg(required = true)]
        why: Vec<String>,
    },
    /// The hook of a teammate's chat (X142): reads Claude's `PreToolUse`
    /// call on stdin and prints Claude's decision for a write in the team's
    /// wiki: allow for a page, deny for any other file there. It needs no
    /// daemon.
    #[command(hide = true)]
    WikiCheck {
        #[arg(long)]
        wiki: std::path::PathBuf,
        /// A project whose pages may be written; once for each.
        #[arg(long = "project")]
        projects: Vec<String>,
        /// Check a Bash call instead: refused when its command names the
        /// wiki or runs in the team's `.shared` folder.
        #[arg(long)]
        bash: bool,
    },
}

/// What `moonlet team set` changes; each given setting replaces the old.
#[derive(clap::Args)]
struct TeamSetArgs {
    /// The teammate, by name.
    teammate: String,
    /// A new name.
    #[arg(long)]
    name: Option<String>,
    #[arg(long)]
    role: Option<String>,
    /// Its standing instructions, as a whole.
    #[arg(long)]
    instructions: Option<String>,
    /// clay, blue, green, amber, red, violet, …
    #[arg(long)]
    color: Option<String>,
    /// The model of its chat and sessions.
    #[arg(long)]
    model: Option<String>,
    #[arg(long)]
    effort: Option<String>,
    /// Who it reports to: a teammate's name, or `me` for the user.
    #[arg(long)]
    reports_to: Option<String>,
    /// Pause it: its chat stops and it starts nothing.
    #[arg(long, conflicts_with = "resume")]
    pause: bool,
    #[arg(long)]
    resume: bool,
    /// Its routines as a JSON array, as a whole (see `team show`).
    #[arg(long)]
    routines: Option<String>,
    /// The projects it may work in, comma separated, or `all`. Waits for the user.
    #[arg(long)]
    projects: Option<String>,
    /// The permission mode of its sessions. Waits for the user.
    #[arg(long)]
    mode: Option<String>,
    /// The mode of its own chat: manual, acceptEdits or auto. Waits for the user.
    #[arg(long)]
    chat_mode: Option<String>,
    /// Folders it may write to, comma separated, or `none`. Waits for the user.
    #[arg(long)]
    write_dirs: Option<String>,
    /// Connectors its chat uses unasked, comma separated, or `none`. Waits for the user.
    #[arg(long)]
    connectors: Option<String>,
    /// on or off: it moves tasks and comments unasked. Waits for the user.
    #[arg(long, value_parser = on_off)]
    board_changes: Option<bool>,
    /// on or off: its chat answers what its sessions ask. Waits for the user.
    #[arg(long, value_parser = on_off)]
    approves_sessions: Option<bool>,
    /// on or off: its chat may change teammates' profiles. Waits for the user.
    #[arg(long, value_parser = on_off)]
    edits_team: Option<bool>,
    /// The most sessions it runs at once; 0 is no limit. Waits for the user.
    #[arg(long)]
    max_sessions: Option<u32>,
    /// The most it spends a day, in dollars; 0 is no limit. Waits for the user.
    #[arg(long)]
    spend_per_day: Option<f64>,
    /// Today's limit only, in dollars. Waits for the user.
    #[arg(long)]
    raise_today: Option<f64>,
}

fn on_off(v: &str) -> Result<bool, String> {
    match v {
        "on" | "true" | "yes" => Ok(true),
        "off" | "false" | "no" => Ok(false),
        _ => Err("on or off".into()),
    }
}

/// The changes `moonlet team set` asks for, as `team.update` takes them.
fn team_changes(a: &TeamSetArgs) -> Result<methods::TeamUpdate> {
    let items = |v: &str| -> Vec<String> {
        if v.trim().eq_ignore_ascii_case("none") { vec![] } else { v.split(',').map(|i| i.trim().to_string()).filter(|i| !i.is_empty()).collect() }
    };
    let all = a.projects.as_deref().is_some_and(|p| p.trim().eq_ignore_ascii_case("all"));
    let mut c = serde_json::json!({
        "id": "",
        "name": a.name, "role": a.role, "instructions": a.instructions, "color": a.color,
        "model": a.model, "effort": a.effort, "mode": a.mode, "chat_mode": a.chat_mode,
        "reports_to": a.reports_to,
        "paused": if a.pause { Some(true) } else if a.resume { Some(false) } else { None },
        "board_changes": a.board_changes, "approves_sessions": a.approves_sessions, "edits_team": a.edits_team,
        "max_sessions": a.max_sessions, "spend_per_day": a.spend_per_day, "raise_today": a.raise_today,
        "write_dirs": a.write_dirs.as_deref().map(items),
        "connectors": a.connectors.as_deref().map(items),
    });
    if let Some(p) = &a.projects {
        c["all_projects"] = serde_json::json!(all);
        c["project_ids"] = serde_json::json!(if all { vec![] } else { items(p) });
    }
    if let Some(r) = &a.routines {
        c["routines"] = serde_json::from_str(r).context("--routines is a JSON array of routines")?;
    }
    serde_json::from_value(c).context("a setting has a value moonlet does not know")
}

#[derive(Subcommand)]
enum WorkerAction {
    /// Start a cloud machine and print its name.
    Up {
        /// The project, by name; your session's project by default.
        #[arg(long)]
        project: Option<String>,
    },
    /// List the cloud machines: name, state and project.
    Ls,
    /// Remove a cloud machine, once its running commands end; says which
    /// those are.
    Down { name: String },
}

/// An artifact's kind (X114).
#[derive(Clone, Copy, clap::ValueEnum)]
enum ArtifactKindArg {
    Plan,
    Design,
}

impl ArtifactKindArg {
    fn as_str(self) -> &'static str {
        match self {
            Self::Plan => "plan",
            Self::Design => "design",
        }
    }
}

#[derive(Subcommand)]
enum ArtifactAction {
    /// The workspace's artifacts as JSON, newest change first.
    Ls {
        /// Only plans or only designs; both without it.
        #[arg(long, value_enum)]
        kind: Option<ArtifactKindArg>,
        /// Only those whose name, or a plan's text, has this.
        #[arg(long)]
        search: Option<String>,
        /// The workspace; the session's without it.
        #[arg(long)]
        workspace: Option<String>,
    },
    /// One artifact: a plan's latest text; a design as JSON.
    Show {
        id: String,
        /// The design's workspace; the session's without it.
        #[arg(long)]
        workspace: Option<String>,
    },
    /// Refer this session to an artifact: prints the folder of its read-only
    /// copy, which always holds its latest version, and the line to read it by.
    Attach { id: String },
    /// Keep a plan you wrote as a plan artifact of this session (X129):
    /// prints its id and the new version's number (null when unchanged).
    /// Saving again under the same name adds a version.
    Save {
        /// The plan's markdown file, or `-` for stdin.
        file: String,
        /// The plan's name; the file's name without its extension by default.
        #[arg(long)]
        name: Option<String>,
    },
}

#[derive(Subcommand)]
enum DesignAction {
    /// Manage the workspace's design systems.
    System {
        #[command(subcommand)]
        action: SystemAction,
    },
    /// Check a design system: rewrites its generated files (foundations,
    /// manifest, README) and prints every problem as JSON. Exits 1 when there is one.
    /// In a design's folder, or given a design, checks its pages instead: each
    /// element's data-mid, and that they link only their design system's styles.css.
    Check {
        /// Design slug (defaults to the one the current folder is in, unless it is a design system's).
        design: Option<String>,
        /// Design system slug (defaults to the one the current folder is in).
        #[arg(long)]
        system: Option<String>,
        /// Workspace id (defaults to the current folder's, then your session's).
        #[arg(long)]
        workspace: Option<String>,
        /// Also have the moonlet app render each card and judge it: prints
        /// `{problems, render: {total, bad, thin, variants_identical}}`,
        /// writes `.cache/render-check.json`, and exits 1 on a bad card too.
        #[arg(long)]
        render: bool,
        /// With a design: first give each element without a data-mid, or with
        /// a repeated one, the next free id, and save the pages.
        #[arg(long)]
        fix: bool,
        /// The design is a session design of the session this agent works in.
        #[arg(long, requires = "design")]
        here: bool,
    },
    /// List the workspace's designs as JSON.
    Ls {
        #[arg(long)]
        workspace: Option<String>,
    },
    /// Create a design on a design system and start its agent with the
    /// brief. Prints the design as JSON. With --here, a session design in
    /// the session this agent works in, which you write yourself.
    New {
        /// The design system's slug (see `moonlet design system ls`); with
        /// --here, the one built from the session's project by default.
        #[arg(long, required_unless_present = "here")]
        system: Option<String>,
        /// Make it in this session's worktree, under its design folder.
        #[arg(long)]
        here: bool,
        /// Its name (defaults to the brief's first words).
        #[arg(long)]
        name: Option<String>,
        /// What to design, such as "A settings page with General and Git sections".
        brief: String,
        #[arg(long)]
        workspace: Option<String>,
    },
    /// Show a design in the moonlet app.
    Open {
        slug: String,
        #[arg(long)]
        workspace: Option<String>,
    },
    /// Delete a design and stop its agent.
    Rm {
        slug: String,
        #[arg(long)]
        workspace: Option<String>,
    },
    /// Save a screenshot of a card of the design system this folder is in,
    /// taken by the moonlet app, to `.cache/screenshots/`; prints its path.
    Snap {
        /// The card's file, from this folder.
        card: String,
        /// Show only this variant (a snippet's id, or its last part).
        #[arg(long)]
        variant: Option<String>,
        /// The size to render at, such as 900x700 (the card's own by default).
        #[arg(long, value_parser = design::parse_viewport)]
        viewport: Option<(u32, u32)>,
    },
}

#[derive(Subcommand)]
enum SystemAction {
    /// List the workspace's design systems as JSON.
    Ls {
        #[arg(long)]
        workspace: Option<String>,
    },
    /// Create a design system from projects' code and start its sync agent.
    /// Prints its slug.
    New {
        /// Its name, such as "moonlet desktop".
        name: String,
        /// Project id, path or name (see `moonlet project ls`); repeat for several.
        #[arg(long = "from", required = true)]
        from: Vec<String>,
        /// What to cover: core (the components that matter most), all, or none (floor cards only).
        #[arg(long, default_value = "core", value_parser = ["core", "all", "none"])]
        cover: String,
        #[arg(long)]
        workspace: Option<String>,
    },
    /// Ask the system's sync agent to sync it with its sources again.
    Sync {
        #[arg(long)]
        system: Option<String>,
        #[arg(long)]
        workspace: Option<String>,
    },
    /// Delete a design system.
    Rm {
        slug: String,
        #[arg(long)]
        workspace: Option<String>,
    },
    /// Report a sync step: inventory, tokens, cards or layouts. For the
    /// sync agent: runs in its design system's folder, and only for that system.
    Progress {
        step: String,
        /// A short result, such as "3 changed, 1 new".
        summary: Vec<String>,
    },
    /// Record a finished sync: each source's commit, and the anchor. For the
    /// sync agent: runs in its design system's folder, and only for that system.
    Synced,
}

#[derive(Subcommand)]
enum TermAction {
    /// List the terminals of your session you may read.
    Ls {
        #[arg(long)]
        json: bool,
    },
    /// Print a terminal's output once the user allows it.
    Read {
        id: TerminalId,
        /// The last N lines (default 200, at most 2000).
        #[arg(long)]
        lines: Option<usize>,
        #[arg(long)]
        json: bool,
    },
}

#[derive(Subcommand)]
enum ProjectAction {
    /// List projects: name, base branch and path.
    Ls {
        #[arg(long)]
        json: bool,
    },
}

#[derive(Subcommand)]
enum TaskAction {
    /// List each board's columns and tasks, as moonlet last synced them.
    Ls {
        /// Only the board of this name.
        #[arg(long)]
        board: Option<String>,
        /// The whole snapshot as JSON.
        #[arg(long)]
        json: bool,
    },
    /// Move a task to a column of its board, by the column's name.
    Move { key: String, column: Vec<String> },
    /// Comment on a task.
    Comment { key: String, text: Vec<String> },
    /// Print a task's comments.
    Comments { key: String },
    /// Create a task on a board of the workspace, assigned to nobody. Made
    /// from a channel's chat, it joins the channel's tasks. Prints its id.
    Create {
        title: Vec<String>,
        /// The description, as Markdown.
        #[arg(long)]
        text: Option<String>,
        /// The board, by name; needed when the workspace has several.
        #[arg(long)]
        board: Option<String>,
        /// The column, by name. Defaults to the board's first.
        #[arg(long)]
        column: Option<String>,
        /// A task it waits for, by key; may be given more than once.
        #[arg(long)]
        after: Vec<String>,
        /// The Jira project or GitHub repository, for a board with several.
        #[arg(long)]
        place: Option<String>,
        /// Jira's issue type, by id.
        #[arg(long = "type")]
        kind: Option<String>,
    },
}

#[derive(Subcommand)]
enum SessionAction {
    /// Create a session in a project and start its agent with a prompt.
    /// Prints the session as JSON.
    New {
        /// Project id, path or name (see `moonlet project ls`).
        project: String,
        /// First message to the agent; also names the session.
        prompt: Vec<String>,
        /// Session name (defaults to the prompt's first line).
        #[arg(long)]
        name: Option<String>,
        /// New branch name, with no prefix added (`-2`… if taken). Defaults to
        /// the project's `branch_prefix`, else Settings › Git's, plus the
        /// session name as a slug (`Fix login` gives `moonlet/fix-login`).
        #[arg(long)]
        branch: Option<String>,
        /// Start point (defaults to the project's base branch).
        #[arg(long)]
        from: Option<String>,
        /// Agent to start; `none` for a shell. Defaults to the project's,
        /// then, inside a moonlet agent, that agent, then `claude`.
        #[arg(long)]
        agent: Option<String>,
        /// Model; inside a moonlet agent of the same kind, defaults to its own.
        #[arg(long)]
        model: Option<String>,
        /// Effort; inside a moonlet agent of the same kind, defaults to its own.
        #[arg(long)]
        effort: Option<String>,
        /// Permission mode; inside a moonlet agent, no more permissive than its own.
        #[arg(long)]
        mode: Option<String>,
    },
    /// List live sessions with their agent's status and parent.
    Ls {
        #[arg(long)]
        json: bool,
        /// List archived sessions instead, for `moonlet session restore`.
        #[arg(long)]
        archived: bool,
    },
    /// Wait until the session's agent stops working; prints its status.
    Wait {
        id: String,
        /// Give up after this many seconds.
        #[arg(long, default_value_t = 1800)]
        timeout: u64,
    },
    /// Print the agent's last reply and any approvals it waits for.
    Read { id: String },
    /// Send a message to the session's agent.
    Send { id: String, text: Vec<String> },
    /// Archive another session that is done, as the user's Git settings
    /// archive one; its branch is kept for Restore. Refused for your own
    /// session, one whose agent is working, and one with work that is only
    /// in its folder.
    Archive { id: String },
    /// Restore an archived session as Restore in moonlet does: its folder,
    /// branch and tabs come back and its agents continue.
    Restore { id: String },
}

#[derive(Subcommand)]
enum HooksAction {
    /// Add moonlet hooks to Claude Code and Codex settings.
    Install {
        #[arg(long)]
        no_claude: bool,
        #[arg(long)]
        no_codex: bool,
    },
    Status,
    Uninstall,
}

#[derive(Subcommand)]
enum PaneAction {
    /// Type a command into a pane and press Enter.
    Run {
        id: TerminalId,
        command: Vec<String>,
    },
}

#[derive(Subcommand)]
enum AgentAction {
    /// Start an agent in a directory.
    Start {
        #[arg(long, default_value = "claude")]
        agent: String,
        #[arg(long)]
        cwd: Option<PathBuf>,
        /// Initial prompt.
        prompt: Vec<String>,
    },
}

#[derive(Clone, Copy, ValueEnum)]
enum StateArg {
    Idle,
    Working,
    Blocked,
    Done,
    Error,
}

#[derive(Clone, Copy, ValueEnum)]
enum HookAgent {
    Claude,
    Codex,
}

impl From<StateArg> for AgentState {
    fn from(s: StateArg) -> Self {
        match s {
            StateArg::Idle => AgentState::Idle,
            StateArg::Working => AgentState::Working,
            StateArg::Blocked => AgentState::Blocked,
            StateArg::Done => AgentState::Done,
            StateArg::Error => AgentState::Error,
        }
    }
}

fn main() {
    // A release build ignores the test seams, whoever starts it with them.
    // SAFETY: no other thread exists yet.
    unsafe { moonlet_core::seams::drop_in_release() };
    let cli = Cli::parse();
    if let Cmd::Team { action: TeamAction::WikiCheck { wiki, projects, bash } } = &cli.cmd {
        wiki_check(wiki, projects, *bash);
    }
    moonlet_core::paths::migrate_legacy_home();
    let socket = cli
        .socket
        .clone()
        .unwrap_or_else(moonlet_core::paths::socket_path);
    let rt = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .expect("runtime");
    if let Cmd::Exec { command, tool_use, env, on } = &cli.cmd {
        // In a session, the session's daemon runs it (X62); anything it
        // refuses, or no daemon at all, runs here as without moonlet.
        if let Ok(session) = std::env::var("MOONLET_SESSION") {
            if let Some(status) = rt.block_on(exec::routed(&socket, &session, command, env, tool_use.clone(), on.clone())) {
                std::process::exit(status);
            }
        }
        exec_here(command, env);
    }
    if let Cmd::Hook { agent, payload } = cli.cmd {
        // Hooks run inside every agent session, moonlet or not: stay silent and fast.
        let _ = rt.block_on(async {
            tokio::time::timeout(Duration::from_secs(2), hook(&socket, agent, payload)).await
        });
        return;
    }
    if let Err(e) = rt.block_on(run(cli.cmd, socket)) {
        eprintln!("moonlet: {e:#}");
        std::process::exit(1);
    }
}

/// How long the team's wiki check may take: less than the 10 s Claude
/// waits for it (X142).
const WIKI_CHECK_MOST: Duration = Duration::from_secs(8);

/// [`WIKI_CHECK_MOST`], or the test seam `MOONLET_TEST_WIKI_CHECK_MOST_MS`:
/// tests of a check's decision set it long, so a test machine slow enough
/// to keep the check waiting 8 s does not turn the decision into "took too
/// long". A release build has dropped it ([`moonlet_core::seams`]).
fn wiki_check_most() -> Duration {
    let seam = std::env::var("MOONLET_TEST_WIKI_CHECK_MOST_MS").ok();
    seam.and_then(|ms| ms.parse().ok()).map_or(WIKI_CHECK_MOST, Duration::from_millis)
}

/// Claude's decision on the file tool call on stdin, for the team's wiki
/// `wiki`: allow for a page by its exact path, deny for another file in
/// the wiki, nothing for a path outside it. A path that reaches the wiki
/// another way, or a call it cannot read, exits 2 with the reason: Claude
/// then refuses the call. With `bash`, the call is a Bash one, refused
/// with exit 2 when its command names the wiki or runs in the team's
/// `.shared` folder, and otherwise let be.
fn wiki_check(wiki: &std::path::Path, projects: &[String], bash: bool) -> ! {
    use moonlet_core::team_memory::WikiWrite;
    // Past Claude's 10 s hook timeout the call would go on as with no
    // hook: a check that hangs refuses it first.
    let most = wiki_check_most();
    std::thread::spawn(move || {
        std::thread::sleep(most);
        eprintln!("moonlet: the team's wiki check took too long");
        std::process::exit(2)
    });
    let mut raw = String::new();
    let call = std::io::stdin().read_to_string(&mut raw).ok().and_then(|_| serde_json::from_str::<serde_json::Value>(&raw).ok());
    let decide = |decision: &str, why: &str| {
        let out = serde_json::json!({ "hookSpecificOutput": { "hookEventName": "PreToolUse", "permissionDecision": decision, "permissionDecisionReason": format!("moonlet: {why}") } });
        println!("{out}");
        std::process::exit(0)
    };
    if let (true, Some(call)) = (bash, &call) {
        let command = call["tool_input"]["command"].as_str().unwrap_or_default();
        // Where it runs is part of the check: a call that does not say is refused.
        let Some(cwd) = call["cwd"].as_str().map(std::path::Path::new) else {
            eprintln!("moonlet: the team's wiki check got no folder the command runs in");
            std::process::exit(2)
        };
        use moonlet_core::team_memory::BashInWiki;
        match moonlet_core::team_memory::bash_in_wiki(command, cwd, wiki) {
            None => std::process::exit(0),
            Some(BashInWiki::RunsInside) => eprintln!("moonlet: your shell is in the team's shared folder; ask the user to start a new chat"),
            Some(BashInWiki::Names) => eprintln!("moonlet: use Read on the team's wiki, by the paths index.md lists; never Bash"),
        }
        std::process::exit(2)
    }
    let why = match call.map(|call| moonlet_core::team_memory::wiki_write(&call, wiki, projects)) {
        Some(WikiWrite::Page) => decide("allow", "a page of the team's wiki"),
        Some(WikiWrite::Outside) => std::process::exit(0),
        Some(WikiWrite::NoPage(why)) => decide("deny", &why),
        Some(WikiWrite::Refused(why)) => why,
        None => "the team's wiki check could not read the tool call".to_string(),
    };
    eprintln!("moonlet: {why}");
    std::process::exit(2)
}

async fn connect(socket: &std::path::Path) -> Result<Client> {
    Client::connect(socket, "moonlet-cli")
        .await
        .context("is the moonlet daemon running? (moonletd start)")
}

/// `NAME=value`, for `moonlet exec --env`.
fn parse_assignment(s: &str) -> std::result::Result<(String, String), String> {
    let (name, value) = s.split_once('=').ok_or("expected NAME=value")?;
    let ok = name.starts_with(|c: char| c.is_ascii_alphabetic() || c == '_')
        && name.chars().all(|c| c.is_ascii_alphanumeric() || c == '_');
    if !ok {
        return Err(format!("`{name}` is not a variable name"));
    }
    Ok((name.to_string(), value.to_string()))
}

/// Runs `command`, with `env` added, in place of this process, as the
/// shell would have.
fn exec_here(command: &[String], env: &[(String, String)]) -> ! {
    use std::os::unix::process::CommandExt;
    let e = std::process::Command::new(&command[0])
        .args(&command[1..])
        .envs(env.iter().cloned())
        .exec();
    eprintln!("moonlet: cannot run {}: {e}", command[0]);
    std::process::exit(127);
}

async fn hook(socket: &std::path::Path, agent: HookAgent, payload: Option<String>) -> Result<()> {
    // Outside a moonlet session there is nothing to route or report, so
    // the payload is never read.
    if std::env::var_os("MOONLET_SESSION").is_none() && terminal_from_env().is_none() {
        return Ok(());
    }
    let raw = match payload {
        Some(p) => p,
        None => {
            let mut s = String::new();
            std::io::stdin().read_to_string(&mut s)?;
            s
        }
    };
    let value: serde_json::Value = serde_json::from_str(&raw).unwrap_or_default();
    // Routing comes first: Claude Code waits for this answer (X62).
    if matches!(agent, HookAgent::Claude) {
        let _ = route(socket, &value).await;
        let _ = pr_created(socket, &value).await;
    }
    let Some(session) = terminal_from_env() else {
        return Ok(());
    };
    let (mapped, name) = match agent {
        HookAgent::Claude => (hooks::map_claude_event(&value), "claude"),
        HookAgent::Codex => (hooks::map_codex_event(&value), "codex"),
    };
    let Some((state, message)) = mapped else {
        return Ok(());
    };
    let mut c = connect(socket).await?;
    let _: bool = c
        .request(
            methods::AGENT_REPORT,
            AgentReport {
                terminal: session,
                state,
                message,
                source: StateSource::Hook,
                agent: Some(name.into()),
            },
        )
        .await?;
    Ok(())
}

/// Tells the daemon about a PR the session's agent just created, so it
/// links it to the session (X140). The daemon answers at once and checks the
/// PR in the background.
async fn pr_created(socket: &std::path::Path, payload: &serde_json::Value) -> Result<()> {
    let Ok(session) = std::env::var("MOONLET_SESSION") else {
        return Ok(());
    };
    let Some(made) = hook::created(payload) else {
        return Ok(());
    };
    let mut c = connect(socket).await?;
    let _: bool = c
        .request(
            methods::SESSION_PR_CREATED,
            methods::PrCreated { session, command: made.command, stdout: made.stdout, stderr: made.stderr, terminal: terminal_from_env() },
        )
        .await?;
    Ok(())
}

/// Prints the answer that sends an approved heavy command of an agent in a
/// session through `moonlet exec`, or, once per session for each reason,
/// why a line with one stays here; prints nothing otherwise.
async fn route(socket: &std::path::Path, payload: &serde_json::Value) -> Result<()> {
    let Ok(session) = std::env::var("MOONLET_SESSION") else {
        return Ok(());
    };
    let Some(ask) = hook::asks(payload) else {
        return Ok(());
    };
    let mut c = connect(socket).await?;
    let routed: methods::ExecRouted = c
        .request(
            methods::EXEC_ROUTE,
            methods::ExecRoute {
                session,
                command: ask.command,
                cwd: ask.cwd,
                tool_use_id: ask.tool_use_id,
                lines: true,
            },
        )
        .await?;
    if routed.route {
        let moonlet = std::env::current_exe()?;
        let moonlet = moonlet.display().to_string();
        println!("{}", hook::rewrite(payload, &moonlet, routed.line.as_ref()));
    } else if let Some(note) = routed.note {
        println!("{}", hook::stays(&note));
    }
    Ok(())
}

async fn run(cmd: Cmd, socket: PathBuf) -> Result<()> {
    match cmd {
        Cmd::Hook { .. } | Cmd::Exec { .. } => unreachable!(),
        Cmd::Notify {
            state,
            message,
            session,
        } => {
            let session = session.or_else(terminal_from_env);
            let Some(session) = session else {
                bail!("no session: run inside a moonlet pane or pass --session")
            };
            let mut c = connect(&socket).await?;
            let _: bool = c
                .request(
                    methods::AGENT_REPORT,
                    AgentReport {
                        terminal: session,
                        state: state.into(),
                        message,
                        source: StateSource::Hook,
                        agent: None,
                    },
                )
                .await?;
        }
        Cmd::OpenUrl { url } => {
            moonlet_core::browser::check_url(&url)?;
            let mut c = connect(&socket).await?;
            let _: bool = c
                .request(
                    methods::BROWSER_OPEN,
                    methods::BrowserOpen {
                        url,
                        session: std::env::var("MOONLET_SESSION").ok().filter(|s| !s.is_empty()),
                        terminal: terminal_from_env(),
                    },
                )
                .await?;
        }
        Cmd::Hooks { action } => {
            let paths = HookPaths::default_paths();
            let status = match action {
                HooksAction::Install {
                    no_claude,
                    no_codex,
                } => {
                    let bin = std::env::current_exe()?.canonicalize()?;
                    hooks::install(&paths, &bin, !no_claude, !no_codex)?
                }
                HooksAction::Status => hooks::status(&paths)?,
                HooksAction::Uninstall => hooks::uninstall(&paths)?,
            };
            println!("{}", serde_json::to_string_pretty(&status)?);
        }
        Cmd::Ls { json } => {
            let mut c = connect(&socket).await?;
            let list: Vec<TerminalInfo> = c.request(methods::TERMINAL_LIST, ()).await?;
            if json {
                println!("{}", serde_json::to_string_pretty(&list)?);
            } else {
                println!(
                    "{:>4}  {:<8} {:<9} {:<24} CWD",
                    "ID", "KIND", "STATE", "TITLE"
                );
                for s in list {
                    let state = if s.exit.is_some() {
                        "exited".to_string()
                    } else {
                        format!("{:?}", s.agent_state).to_lowercase()
                    };
                    println!(
                        "{:>4}  {:<8} {:<9} {:<24} {}",
                        s.id,
                        format!("{:?}", s.kind).to_lowercase(),
                        state,
                        s.title,
                        s.cwd
                    );
                }
            }
        }
        Cmd::Ps { session, json } => {
            let id = session.filter(|s| !s.is_empty()).context("no session: run inside a moonlet session or pass --session")?;
            let mut c = connect(&socket).await?;
            let list: methods::SessionProcesses = c.request(methods::SESSION_PROCESSES, methods::IdRef { id }).await.map_err(plain)?;
            if json {
                println!("{}", serde_json::to_string_pretty(&list)?);
            } else {
                let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH)?.as_millis() as u64;
                print!("{}", ps::table(&list, now));
            }
        }
        Cmd::Kill { pids, all, session } => {
            let id = session.filter(|s| !s.is_empty()).context("no session: run inside a moonlet session or pass --session")?;
            let mut c = connect(&socket).await?;
            let pids = pids.into_iter().map(methods::ProcessRef::Pid).collect();
            let req = methods::SessionKillProcesses { id, pids: (!all).then_some(pids) };
            let killed: methods::ProcessesKilled = c.request(methods::SESSION_KILL_PROCESSES, req).await.map_err(plain)?;
            print!("{}", ps::stopped(&killed));
            if let Some(why) = ps::not_stopped(&killed) {
                bail!("{why}");
            }
        }
        Cmd::Pane {
            action: PaneAction::Run { id, command },
        } => {
            let mut c = connect(&socket).await?;
            let _: bool = c
                .request(
                    methods::TERMINAL_WRITE,
                    TerminalWrite {
                        id,
                        data: format!("{}\r", command.join(" ")),
                    },
                )
                .await?;
        }
        Cmd::Term { action } => {
            let Some(caller) = terminal_from_env() else {
                bail!("term {} runs inside a moonlet terminal or agent", match action {
                    TermAction::Ls { .. } => "ls",
                    TermAction::Read { .. } => "read",
                });
            };
            let mut c = connect(&socket).await?;
            match action {
                TermAction::Ls { json } => {
                    let list: Vec<TerminalInfo> = c
                        .request(methods::TERMINAL_READ_LIST, TerminalRef { id: caller })
                        .await
                        .map_err(term::rpc_message)?;
                    if json {
                        println!("{}", serde_json::to_string_pretty(&list)?);
                    } else {
                        print!("{}", term::ls_table(&list));
                    }
                }
                TermAction::Read { id, lines, json } => {
                    // Waits for the user's answer in the app.
                    let read: methods::ReadResult = c
                        .request(methods::TERMINAL_READ, methods::TerminalRead { caller, id, lines })
                        .await
                        .map_err(term::rpc_message)?;
                    if json {
                        println!("{}", serde_json::to_string_pretty(&read)?);
                    } else if !read.text.is_empty() {
                        println!("{}", read.text);
                    }
                }
            }
        }
        Cmd::Rpc { method, params } => {
            let params: serde_json::Value = match params {
                Some(p) => serde_json::from_str(&p).context("params must be JSON")?,
                None => serde_json::json!({}),
            };
            let mut c = connect(&socket).await?;
            let out: serde_json::Value = c.request(&method, params).await?;
            println!("{}", serde_json::to_string_pretty(&out)?);
        }
        Cmd::Agent {
            action: AgentAction::Start { agent, cwd, prompt },
        } => {
            let cwd = cwd.map(Ok).unwrap_or_else(std::env::current_dir)?;
            let mut line = agent.clone();
            if !prompt.is_empty() {
                line.push(' ');
                line.push_str(&shell_quote(&prompt.join(" ")));
            }
            let shell = moonlet_core::pty::user_shell();
            let mut c = connect(&socket).await?;
            let info: TerminalInfo = c
                .request(
                    methods::TERMINAL_CREATE,
                    TerminalCreate {
                        cwd: cwd.display().to_string(),
                        command: vec![shell, "-lic".into(), line],
                        kind: TerminalKind::Agent,
                        agent: Some(agent),
                        cols: 120,
                        rows: 32,
                        ..Default::default()
                    },
                )
                .await?;
            println!("{}", info.id);
        }
        Cmd::Worker { action } => {
            let mut c = connect(&socket).await?;
            match action {
                WorkerAction::Up { project } => {
                    let projects: Vec<Project> = c.request(methods::PROJECT_LIST, ()).await?;
                    // In a session, the machine is made for it, with its
                    // worktree's machine setup.
                    let (id, session) = match project {
                        Some(name) => (
                            projects
                                .iter()
                                .find(|p| p.name == name)
                                .map(|p| p.id.clone())
                                .with_context(|| format!("no project {name}"))?,
                            None,
                        ),
                        None => {
                            let session = std::env::var("MOONLET_SESSION")
                                .context("give --project, or run it in a session")?;
                            let sessions: Vec<moonlet_proto::types::Session> =
                                c.request(methods::SESSION_LIST, ()).await?;
                            let project = sessions
                                .into_iter()
                                .find(|s| s.id == session)
                                .map(|s| s.project_id)
                                .context("this session is not on this host")?;
                            (project, Some(session))
                        }
                    };
                    let up = methods::CloudUp { project: id, session };
                    let m: methods::CloudMachine = c.request(methods::CLOUD_UP, up).await.map_err(plain)?;
                    println!("{}", m.name);
                }
                WorkerAction::Ls => {
                    let all: methods::CloudMachines = c.request(methods::CLOUD_MACHINES, ()).await?;
                    for m in all.machines {
                        println!("{} {} {}", m.name, m.state, m.project);
                    }
                }
                WorkerAction::Down { name } => {
                    // What it still runs, for whom: it goes once that ends.
                    let all: methods::CloudMachines = c.request(methods::CLOUD_MACHINES, ()).await?;
                    if let Some(note) = all
                        .machines
                        .iter()
                        .find(|m| m.id == name || m.name == name)
                        .and_then(worker::down_note)
                    {
                        print!("{note}");
                    }
                    let down = methods::CloudDown { machine: name };
                    let _: bool = c.request(methods::CLOUD_DOWN, down).await.map_err(plain)?;
                }
            }
        }
        Cmd::Design { action } => design_cmd(&socket, action).await?,
        Cmd::Artifact { action } => artifact_cmd(&socket, action).await?,
        Cmd::Task { action } => {
            let Some(terminal) = terminal_from_env() else {
                bail!("moonlet task runs inside a moonlet session or a teammate's chat");
            };
            let mut c = connect(&socket).await?;
            let shared: Vec<methods::WorkspaceSnapshot> = c.request(methods::TEAM_TASKS, methods::TeamTerminal { terminal }).await.map_err(plain)?;
            let Some(snapshot) = shared.into_iter().next().map(|s| s.snapshot) else {
                bail!("moonlet has shared no board of this workspace yet. Open Tasks in moonlet on the Mac.");
            };
            let ask = |kind: &str, key: &str, more: serde_json::Value| -> Result<methods::TeamTaskRequest> {
                let (board, id) = task::locate(&snapshot, key)?;
                let mut action = serde_json::json!({ "kind": kind, "board": board, "task": id });
                action.as_object_mut().unwrap().extend(more.as_object().cloned().unwrap_or_default());
                let token = std::env::var(moonlet_core::team::TOKEN_ENV).unwrap_or_default();
                Ok(methods::TeamTaskRequest { terminal, token, action })
            };
            let request = match action {
                TaskAction::Ls { json: true, .. } => {
                    println!("{}", serde_json::to_string_pretty(&snapshot)?);
                    return Ok(());
                }
                TaskAction::Ls { board, .. } => {
                    print!("{}", task::list(&snapshot, board.as_deref())?);
                    return Ok(());
                }
                TaskAction::Move { key, column } => {
                    let (board, _) = task::locate(&snapshot, &key)?;
                    let column = task::column(&snapshot, &board, &column.join(" "))?;
                    ask("move", &key, serde_json::json!({ "column": column }))?
                }
                TaskAction::Comment { key, text } => ask("comment", &key, serde_json::json!({ "body": text.join(" ") }))?,
                TaskAction::Comments { key } => ask("comments", &key, serde_json::json!({}))?,
                TaskAction::Create { title, text, board, column, after, place, kind } => {
                    let action = task::create(&snapshot, task::New { title: title.join(" "), text, board, column, place, kind, after })?;
                    methods::TeamTaskRequest { terminal, token: std::env::var(moonlet_core::team::TOKEN_ENV).unwrap_or_default(), action }
                }
            };
            let result: serde_json::Value = c.request(methods::TEAM_TASK_REQUEST, request).await.map_err(plain)?;
            println!("{}", serde_json::to_string_pretty(&result)?);
        }
        Cmd::Channel { action } => {
            let Some(terminal) = terminal_from_env() else {
                bail!("moonlet channel runs inside a teammate's chat");
            };
            let mut c = connect(&socket).await?;
            let token = std::env::var(moonlet_core::team::TOKEN_ENV).unwrap_or_default();
            match action {
                ChannelAction::Post { channel, kind, to, option, file, text } => {
                    let kind = kind.map(|k| serde_json::from_value::<moonlet_proto::types::PostKind>(serde_json::Value::String(k.trim().to_lowercase()))).transpose().map_err(|_| anyhow::anyhow!("--type is ask, handoff, decision, blocker or done"))?;
                    let req = methods::ChannelTeammatePost { terminal, token, channel, text: text.join(" "), kind, to, options: option, files: vec![] };
                    let req = methods::ChannelTeammatePost { files: send_files(&mut c, terminal, &req.token, &req.channel, &file).await?, ..req };
                    let post: moonlet_proto::types::Post = c.request(methods::CHANNEL_TEAMMATE_POST, req).await.map_err(plain)?;
                    println!("Posted (post {}, id {}).", post.seq, post.id);
                }
                ChannelAction::Answer { channel, post, option, text } => {
                    let text = Some(text.join(" ")).filter(|t| !t.trim().is_empty());
                    let req = methods::ChannelTeammateAnswer { terminal, token, channel, post, option, text };
                    let done: moonlet_proto::types::Post = c.request(methods::CHANNEL_TEAMMATE_ANSWER, req).await.map_err(plain)?;
                    println!("Answered post {}.", done.seq);
                }
                ChannelAction::Read { channel, since } => {
                    let req = methods::ChannelTeammateRead { terminal, token, channel, since };
                    let posts: Vec<String> = c.request(methods::CHANNEL_TEAMMATE_READ, req).await.map_err(plain)?;
                    if posts.is_empty() {
                        println!("No posts.");
                    } else {
                        println!("{}", posts.join("\n\n"));
                    }
                }
                ChannelAction::Create { name, projects, goal, teammates, task } => {
                    let projects = projects.into_iter().map(|p| p.trim().to_string()).filter(|p| !p.is_empty()).collect();
                    let teammates = teammates.into_iter().map(|t| t.trim().to_string()).filter(|t| !t.is_empty()).collect();
                    let req = methods::ChannelTeammateCreate { terminal, token, name, projects, goal, teammates, task };
                    let made: moonlet_proto::types::Channel = c.request(methods::CHANNEL_TEAMMATE_CREATE, req).await.map_err(plain)?;
                    println!("Created #{}.", made.slug);
                }
            }
        }
        Cmd::Team { action } => {
            let Some(terminal) = terminal_from_env() else {
                bail!("moonlet team runs inside a teammate's chat or a moonlet session");
            };
            let mut c = connect(&socket).await?;
            let token = std::env::var(moonlet_core::team::TOKEN_ENV).unwrap_or_default();
            match action {
                TeamAction::Ls { json } => {
                    let team: Vec<moonlet_proto::types::TeamMember> = c.request(methods::TEAM_ROSTER, methods::TeamTerminal { terminal }).await.map_err(plain)?;
                    if json {
                        println!("{}", serde_json::to_string_pretty(&team)?);
                    } else {
                        print!("{}", team_lines(&team));
                    }
                }
                TeamAction::Ask { name, text } => {
                    let ask = methods::TeamAskRequest { terminal, token, to: name, text: text.join(" ") };
                    let asked: moonlet_proto::types::TeamAsk = c.request(methods::TEAM_ASK, ask).await.map_err(plain)?;
                    println!("Asked (ask {}). The answer arrives here as a message; go on with other work or wait.", asked.id);
                }
                TeamAction::Answer { id, text } => {
                    let answer = methods::TeamAnswer { terminal, token, id, text: text.join(" ") };
                    let done: moonlet_proto::types::TeamAsk = c.request(methods::TEAM_ANSWER, answer).await.map_err(plain)?;
                    println!("Answered ask {}.", done.id);
                }
                TeamAction::Show { name } => {
                    let t: moonlet_proto::types::Teammate = c.request(methods::TEAM_SHOW, methods::TeamShow { terminal, token, teammate: name }).await.map_err(plain)?;
                    println!("{}", serde_json::to_string_pretty(&t)?);
                }
                TeamAction::Hire { name, role, instructions, color, model, effort, mode, projects } => {
                    let projects: Vec<String> = projects.as_deref().map(|p| p.split(',').map(|i| i.trim().to_string()).filter(|i| !i.is_empty()).collect()).unwrap_or_default();
                    let hire = serde_json::json!({
                        "workspace": "", "name": name, "role": role, "instructions": instructions.unwrap_or_default(),
                        "color": color, "model": model, "effort": effort, "mode": mode,
                        "all_projects": projects.is_empty(), "project_ids": projects,
                    });
                    let hire: methods::TeamHire = serde_json::from_value(hire).context("a setting has a value moonlet does not know")?;
                    let ask: moonlet_proto::types::SettingsAsk = c.request(methods::TEAM_HIRE_ASK, methods::TeamHireAsk { terminal, token, hire }).await.map_err(plain)?;
                    print!("{}", hire_ask_lines(&ask));
                }
                TeamAction::Set(args) => {
                    let changes = team_changes(&args)?;
                    let set = methods::TeamSet { terminal, token, teammate: args.teammate.clone(), changes };
                    let done: methods::TeamSetDone = c.request(methods::TEAM_SET, set).await.map_err(plain)?;
                    print!("{}", team_set_lines(&done));
                }
                TeamAction::Routine { action } => team_routine(&mut c, terminal, token, action).await?,
                TeamAction::Allow { request } => {
                    let allow = methods::TeamPermission { terminal, token, id: request, allow: true, message: None };
                    let _: serde_json::Value = c.request(methods::TEAM_PERMISSION, allow).await.map_err(plain)?;
                    println!("Allowed request {request}.");
                }
                TeamAction::Deny { request, why } => {
                    let deny = methods::TeamPermission { terminal, token, id: request, allow: false, message: Some(why.join(" ")) };
                    let _: serde_json::Value = c.request(methods::TEAM_PERMISSION, deny).await.map_err(plain)?;
                    println!("Refused request {request}.");
                }
                // Answered in `main`, before any daemon is reached.
                TeamAction::WikiCheck { .. } => unreachable!(),
            }
        }
        Cmd::Project {
            action: ProjectAction::Ls { json },
        } => {
            let mut c = connect(&socket).await?;
            let asks = methods::ProjectList { terminal: terminal_from_env() };
            let list: Vec<Project> = c.request(methods::PROJECT_LIST, asks).await?;
            if json {
                println!("{}", serde_json::to_string_pretty(&list)?);
            } else {
                println!("{:<20} {:<12} PATH", "NAME", "BASE");
                for p in list {
                    println!("{:<20} {:<12} {}", p.name, p.base_branch, p.path);
                }
            }
        }
        Cmd::Session {
            action:
                SessionAction::New {
                    project,
                    prompt,
                    name,
                    branch,
                    from,
                    agent,
                    model,
                    effort,
                    mode,
                },
        } => {
            let mut c = connect(&socket).await?;
            let projects: Vec<Project> = c.request(methods::PROJECT_LIST, methods::ProjectList { terminal: terminal_from_env() }).await?;
            let home = std::env::var("HOME").unwrap_or_default();
            let project = session::find_project(&projects, &project, &home)?;
            let prompt = prompt.join(" ");
            let created: Session = c
                .request(
                    methods::SESSION_CREATE,
                    SessionCreate {
                        project_id: project.id.clone(),
                        name,
                        branch,
                        from,
                        existing_branch: false,
                        agent,
                        prompt: Some(prompt).filter(|p| !p.trim().is_empty()),
                        images: vec![],
                        model,
                        effort,
                        mode,
                        pr: None,
                        tui: false,
                        cloud: false,
                        spawned_by: terminal_from_env(),
                        workspace_id: None,
                        add_dirs: vec![],
                        task: None,
                        worktree: None,
                        design: None,
                        cols: 120,
                        rows: 32,
                    },
                )
                .await?;
            println!("{}", serde_json::to_string_pretty(&created)?);
        }
        Cmd::Session {
            action: SessionAction::Ls { json, archived },
        } => {
            let mut c = connect(&socket).await?;
            let sessions: Vec<Session> = c.request(methods::SESSION_LIST, ()).await?;
            let projects: Vec<Project> = c.request(methods::PROJECT_LIST, ()).await?;
            let mut rows = Vec::new();
            for s in sessions.into_iter().filter(|s| s.archived == archived) {
                // A session whose state cannot be fetched has no status; the others are still listed.
                let status = match session_agent(&mut c, &s.id).await {
                    Ok(t) => chat_state(&mut c, t).await.ok().map(|st| st.status),
                    Err(_) => None,
                };
                rows.push((s, status));
            }
            if json {
                let out: Vec<_> = rows
                    .iter()
                    .map(|(s, status)| serde_json::json!({"session": s, "status": status}))
                    .collect();
                println!("{}", serde_json::to_string_pretty(&out)?);
            } else {
                println!("{:<13} {:<12} {:<9} {:<13} NAME", "ID", "PROJECT", "STATUS", "FROM");
                for (s, status) in rows {
                    let project = projects
                        .iter()
                        .find(|p| p.id == s.project_id)
                        .map_or("?", |p| p.name.as_str());
                    println!(
                        "{:<13} {:<12} {:<9} {:<13} {}",
                        s.id,
                        project,
                        status.as_deref().unwrap_or("-"),
                        s.spawned_by.as_deref().unwrap_or("-"),
                        // Names come from prompts an agent wrote.
                        moonlet_core::chat::strip_ansi(&s.name)
                    );
                }
            }
        }
        Cmd::Session {
            action: SessionAction::Wait { id, timeout },
        } => {
            let mut c = connect(&socket).await?;
            let agent = session_agent(&mut c, &id).await?;
            let deadline = tokio::time::Instant::now() + Duration::from_secs(timeout);
            loop {
                let st = chat_state(&mut c, agent).await?;
                if st.status != "working" {
                    println!("{}", st.status);
                    break;
                }
                if tokio::time::Instant::now() >= deadline {
                    bail!("timed out after {timeout}s; the agent is still working");
                }
                tokio::time::sleep(Duration::from_millis(300)).await;
            }
        }
        Cmd::Session {
            action: SessionAction::Read { id },
        } => {
            let mut c = connect(&socket).await?;
            let agent = session_agent(&mut c, &id).await?;
            print!("{}", session::reply(&chat_state(&mut c, agent).await?));
        }
        Cmd::Session {
            action: SessionAction::Archive { id },
        } => {
            let mut c = connect(&socket).await?;
            let _: serde_json::Value = c.request(methods::SESSION_ARCHIVE, serde_json::json!({ "id": id })).await?;
            println!("archived {id}");
        }
        Cmd::Session {
            action: SessionAction::Restore { id },
        } => {
            let mut c = connect(&socket).await?;
            let _: serde_json::Value = c.request(methods::SESSION_UNARCHIVE, serde_json::json!({ "id": id })).await?;
            println!("restored {id}");
        }
        Cmd::Session {
            action: SessionAction::Send { id, text },
        } => {
            let mut c = connect(&socket).await?;
            let agent = session_agent(&mut c, &id).await?;
            let _: bool = c
                .request(
                    methods::CHAT_SEND,
                    ChatSend {
                        id: agent,
                        text: text.join(" "),
                        images: vec![],
                    },
                )
                .await?;
        }
    }
    Ok(())
}

/// The session's agent: its first structured agent terminal.
/// Sends files `paths` for a post in channel `channel` from a teammate's
/// chat (X145), in parts: this process reads them, never the daemon.
async fn send_files(c: &mut Client, terminal: TerminalId, token: &str, channel: &str, paths: &[PathBuf]) -> Result<Vec<methods::ChannelFileRef>> {
    use moonlet_core::channel_files::{FILE_MAX, send_parts};
    if paths.len() > moonlet_core::channels::FILES_PER_POST {
        bail!("a post has at most {} files", moonlet_core::channels::FILES_PER_POST);
    }
    let mut refs = Vec::new();
    for path in paths {
        let size = std::fs::metadata(path).with_context(|| format!("cannot read {}", path.display()))?.len();
        if size > FILE_MAX {
            bail!("{} is over 25 MB", path.display());
        }
        let bytes = std::fs::read(path).with_context(|| format!("cannot read {}", path.display()))?;
        let name = path.file_name().map(|n| n.to_string_lossy().into_owned()).with_context(|| format!("{} has no file name", path.display()))?;
        let sha256 = moonlet_core::hash::sha256_hex(&bytes);
        let token = token.to_string();
        let req = methods::ChannelTeammateUpload { terminal, token: token.clone(), channel: channel.to_string(), name: name.clone(), size: bytes.len() as u64, sha256: sha256.clone() };
        let begun: methods::ChannelUploadBegun = c.request(methods::CHANNEL_TEAMMATE_UPLOAD_BEGIN, req).await.map_err(plain)?;
        if let Some(upload) = begun.upload {
            for (offset, data) in send_parts(&bytes) {
                let part = methods::ChannelTeammateUploadPart { terminal, token: token.clone(), upload: upload.clone(), offset, data };
                let _: serde_json::Value = c.request(methods::CHANNEL_TEAMMATE_UPLOAD_PART, part).await.map_err(plain)?;
            }
            let done = methods::ChannelTeammateUploadId { terminal, token, upload };
            let _: moonlet_proto::types::ChannelFile = c.request(methods::CHANNEL_TEAMMATE_UPLOAD_FINISH, done).await.map_err(plain)?;
        }
        refs.push(methods::ChannelFileRef { sha256, name });
    }
    Ok(refs)
}

async fn session_agent(c: &mut Client, id: &str) -> Result<TerminalId> {
    let sessions: Vec<Session> = c.request(methods::SESSION_LIST, ()).await?;
    let s = sessions
        .iter()
        .find(|s| s.id == id)
        .with_context(|| format!("no session \"{id}\""))?;
    let terminals: Vec<TerminalInfo> = c.request(methods::TERMINAL_LIST, ()).await?;
    s.terminals
        .iter()
        .copied()
        .find(|t| {
            terminals
                .iter()
                .any(|i| i.id == *t && i.chat && i.kind == TerminalKind::Agent)
        })
        .with_context(|| format!("session \"{id}\" has no structured agent"))
}

async fn chat_state(c: &mut Client, id: TerminalId) -> Result<ChatState> {
    c.request(methods::CHAT_STATE, ChatStateAsk { id, last_reply: true }).await
}

/// The workspace (and design system) a `moonlet design` command means: the
/// flags, else the folder it runs in, else the session of the agent running it.
async fn design_target(c: &mut Client, workspace: Option<String>, system: Option<String>) -> Result<(String, Option<String>)> {
    let here = here();
    let system = system.or_else(|| here.as_ref().and_then(|h| h.system.clone()));
    if let Some(w) = workspace.or_else(|| here.map(|h| h.workspace)) {
        return Ok((w, system));
    }
    if let Some(t) = terminal_from_env() {
        let terminals: Vec<TerminalInfo> = c.request(methods::TERMINAL_LIST, ()).await?;
        let sessions: Vec<Session> = c.request(methods::SESSION_LIST, ()).await?;
        let terminals: Vec<_> = terminals.into_iter().map(|t| (t.id, t.session_id)).collect();
        let sessions: Vec<_> = sessions.into_iter().map(|s| (s.id, s.workspace_id)).collect();
        if let Some(w) = design::workspace_of_terminal(&terminals, &sessions, t) {
            return Ok((w, system));
        }
    }
    bail!("no workspace: run inside a design folder or a moonlet session, or pass --workspace")
}

/// The session the agent running the command works in, from its
/// terminal (X65 `--here`), and that terminal.
async fn here_session(c: &mut Client) -> Result<(Session, TerminalId)> {
    let t = terminal_from_env().context("--here runs in a moonlet session's terminal")?;
    let terminals: Vec<TerminalInfo> = c.request(methods::TERMINAL_LIST, ()).await?;
    let id = terminals
        .into_iter()
        .find(|i| i.id == t)
        .and_then(|i| i.session_id)
        .context("--here runs in a moonlet session's terminal: this one is in no session")?;
    let sessions: Vec<Session> = c.request(methods::SESSION_LIST, ()).await?;
    let session = sessions.into_iter().find(|s| s.id == id).context("the session is gone")?;
    Ok((session, t))
}

/// What the folder the command runs in belongs to under `~/.moonlet/design`.
fn here() -> Option<design::Located> {
    std::env::current_dir().ok().and_then(|cwd| design::locate(&cwd, &design_root()))
}

/// `~/.moonlet/design`, with its symlinks resolved: the working folder comes
/// back resolved (`/private/var` for `/var` on macOS), so it is compared
/// with this.
fn design_root() -> std::path::PathBuf {
    let root = moonlet_core::paths::home().join("design");
    std::fs::canonicalize(&root).unwrap_or(root)
}

/// The design system whose folder the command runs in, and its workspace:
/// the sync agent's commands act on its own system only, never one named.
fn own_system() -> Result<(String, String)> {
    match here() {
        Some(design::Located { workspace, system: Some(system), .. }) => Ok((workspace, system)),
        _ => bail!("no design system: run inside its folder"),
    }
}

async fn artifact_cmd(socket: &std::path::Path, action: ArtifactAction) -> Result<()> {
    let mut c = connect(socket).await?;
    match action {
        ArtifactAction::Ls { kind, search, workspace } => {
            let workspace = match workspace {
                Some(w) => w,
                None => here_session(&mut c).await.ok().and_then(|(s, _)| s.workspace_id).context("no workspace: run in a session's terminal or pass --workspace")?,
            };
            let list: Vec<moonlet_proto::types::ArtifactInfo> = c.request(methods::ARTIFACT_LIST, serde_json::json!({"workspace": workspace, "designs": true})).await?;
            let found: Option<Vec<String>> = match search.as_deref().map(str::trim).filter(|q| !q.is_empty()) {
                Some(q) => {
                    let plans: Vec<moonlet_proto::types::ArtifactMatch> = c.request(methods::ARTIFACT_SEARCH, serde_json::json!({"workspace": workspace, "query": q})).await?;
                    Some(plans.into_iter().map(|m| m.id).collect())
                }
                None => None,
            };
            let shown = artifact::shown(list, kind.map(ArtifactKindArg::as_str), search.as_deref(), found.as_deref());
            println!("{}", serde_json::to_string_pretty(&shown)?);
        }
        ArtifactAction::Show { id, workspace } => {
            if moonlet_core::artifact::parse_id(&id).is_some() {
                let read: moonlet_proto::types::ArtifactText = c.request(methods::ARTIFACT_READ, serde_json::json!({"id": id})).await?;
                print!("{}", read.text.unwrap_or_default());
            } else {
                let workspace = match workspace {
                    Some(w) => w,
                    None => {
                        let (session, _) = here_session(&mut c).await.map_err(|_| anyhow::anyhow!("no workspace: run in a session's terminal or pass --workspace"))?;
                        session.workspace_id.context("this session is in no workspace")?
                    }
                };
                let list: Vec<moonlet_proto::types::ArtifactInfo> = c.request(methods::ARTIFACT_LIST, serde_json::json!({"workspace": workspace, "designs": true})).await?;
                let found = list.into_iter().find(|a| a.id == id).with_context(|| format!("no artifact {id} in this workspace"))?;
                println!("{}", serde_json::to_string_pretty(&found)?);
            }
        }
        ArtifactAction::Attach { id } => {
            let (session, terminal) = here_session(&mut c).await.map_err(|_| anyhow::anyhow!("attach runs in a moonlet session's terminal"))?;
            let out: serde_json::Value = c.request(methods::ARTIFACT_ATTACH, serde_json::json!({"session": session.id, "id": id, "terminal": terminal})).await?;
            println!("{}", serde_json::to_string_pretty(&out)?);
        }
        ArtifactAction::Save { file, name } => {
            let key = moonlet_core::artifact::save_key(name.as_deref(), &file).context("name the plan with --name")?;
            let text = if file == "-" {
                let mut t = String::new();
                std::io::Read::read_to_string(&mut std::io::stdin(), &mut t).context("reading the plan from stdin")?;
                t
            } else {
                std::fs::read_to_string(&file).with_context(|| format!("reading {file}"))?
            };
            let (session, terminal) = here_session(&mut c).await.map_err(|_| anyhow::anyhow!("save runs in a moonlet session's terminal"))?;
            let out: serde_json::Value = c
                .request(methods::ARTIFACT_SAVE, serde_json::json!({"session": session.id, "key": key, "text": text, "terminal": terminal}))
                .await?;
            println!("{}", serde_json::to_string_pretty(&out)?);
        }
    }
    Ok(())
}

async fn design_cmd(socket: &std::path::Path, action: DesignAction) -> Result<()> {
    let mut c = connect(socket).await?;
    let need = |s: Option<String>| s.context("no design system: run inside its folder or pass --system");
    match action {
        DesignAction::Check { design: Some(slug), here: true, fix, .. } => {
            let (session, _) = here_session(&mut c).await?;
            let out: serde_json::Value = c
                .request(methods::DESIGN_CHECK, serde_json::json!({"design": {"session": session.id, "slug": slug}, "fix": fix}))
                .await?;
            println!("{}", serde_json::to_string_pretty(&out)?);
            if out.as_array().is_some_and(|p| !p.is_empty()) {
                std::process::exit(1);
            }
        }
        DesignAction::Check { design, system, workspace, render, fix, .. } => {
            let named_system = system.is_some();
            let (w, s) = design_target(&mut c, workspace, system).await?;
            // A design named, else the design whose folder this is, unless a
            // design system is named or this is its folder (X65).
            let design = design.or_else(|| if named_system || s.is_some() { None } else { here()?.design });
            if let Some(d) = design {
                let out: serde_json::Value = c
                    .request(methods::DESIGN_CHECK, serde_json::json!({"design": {"workspace": w, "slug": d}, "fix": fix, "render": render}))
                    .await?;
                println!("{}", serde_json::to_string_pretty(&out)?);
                if out.as_array().is_some_and(|p| !p.is_empty()) {
                    std::process::exit(1);
                }
                return Ok(());
            }
            if fix {
                bail!("--fix is for a design's pages: run it in the design's folder or name the design");
            }
            let out: serde_json::Value = c
                .request(methods::DESIGN_CHECK, serde_json::json!({"workspace": w, "slug": need(s)?, "render": render}))
                .await?;
            println!("{}", serde_json::to_string_pretty(&out)?);
            // The problems are printed; then why nothing rendered.
            if let Some(why) = out["render_error"].as_str() {
                bail!("{why}");
            }
            let problems = if render { &out["problems"] } else { &out };
            let bad = out["render"]["bad"].as_u64().unwrap_or(0);
            if problems.as_array().is_some_and(|p| !p.is_empty()) || bad > 0 {
                std::process::exit(1);
            }
        }
        DesignAction::Ls { workspace } => {
            let (w, _) = design_target(&mut c, workspace, None).await?;
            let list: serde_json::Value = c.request(methods::DESIGN_LIST, serde_json::json!({"workspace": w})).await?;
            println!("{}", serde_json::to_string_pretty(&list)?);
        }
        DesignAction::New { system, name, brief, here: true, .. } => {
            let (session, terminal) = here_session(&mut c).await?;
            let workspace = session.workspace_id.clone().context("this session is in no workspace")?;
            let projects: Vec<moonlet_proto::types::Project> = c.request(methods::PROJECT_LIST, ()).await?;
            let project = projects.iter().find(|p| p.id == session.project_id).context("the session's project is gone")?;
            let systems: Vec<serde_json::Value> = c.request(methods::DESIGN_SYSTEMS, serde_json::json!({"workspace": workspace})).await?;
            let systems: Vec<(String, Vec<String>)> = systems
                .iter()
                .map(|s| {
                    let sources = s["sources"].as_array().into_iter().flatten().filter_map(|p| p.as_str().map(String::from)).collect();
                    (s["slug"].as_str().unwrap_or_default().to_string(), sources)
                })
                .collect();
            let system = design::pick_system(&systems, &project.path, system.as_deref()).map_err(anyhow::Error::msg)?;
            let name = name.unwrap_or_else(|| design::name_from_brief(&brief));
            let made: serde_json::Value = c
                .request(
                    methods::DESIGN_CREATE,
                    serde_json::json!({"workspace": workspace, "session": session.id, "name": name, "system": system, "brief": brief, "spawned_by": terminal}),
                )
                .await?;
            println!("{}", serde_json::to_string_pretty(&made)?);
            // The app shows it in the session's Design tab.
            let _: bool = c
                .request(methods::DESIGN_OPEN, serde_json::json!({"session": session.id, "slug": made["slug"]}))
                .await?;
        }
        DesignAction::New { system, name, brief, workspace, .. } => {
            let system = system.context("--system names the design system")?;
            let (w, _) = design_target(&mut c, workspace, None).await?;
            let name = name.unwrap_or_else(|| design::name_from_brief(&brief));
            // From an agent, the app shows a toast and keeps the focus (X22).
            let made: serde_json::Value = c
                .request(
                    methods::DESIGN_CREATE,
                    serde_json::json!({"workspace": w, "name": name, "system": system, "brief": brief, "spawned_by": terminal_from_env()}),
                )
                .await?;
            println!("{}", serde_json::to_string_pretty(&made)?);
            if let Some(e) = made["agent_error"].as_str() {
                eprintln!("the design's agent did not start: {e}");
            }
        }
        DesignAction::Open { slug, workspace } => {
            let (w, _) = design_target(&mut c, workspace, None).await?;
            let _: bool = c.request(methods::DESIGN_OPEN, serde_json::json!({"workspace": w, "slug": slug})).await?;
        }
        DesignAction::Rm { slug, workspace } => {
            let (w, _) = design_target(&mut c, workspace, None).await?;
            let _: bool = c.request(methods::DESIGN_REMOVE, serde_json::json!({"workspace": w, "slug": slug})).await?;
        }
        DesignAction::Snap { card, variant, viewport } => {
            // A card of the system this folder is in, never another's.
            let (w, s) = own_system()?;
            let cwd = std::env::current_dir()?;
            let path = design::card_in_system(&cwd, &card, &design_root().join(&w).join("systems").join(&s))
                .with_context(|| format!("{card} is not in the design system {s}"))?;
            let shot: serde_json::Value = c
                .request(
                    methods::DESIGN_SNAP,
                    serde_json::json!({"workspace": w, "slug": s, "path": path, "variant": variant, "viewport": viewport}),
                )
                .await?;
            println!("{}", serde_json::to_string_pretty(&shot)?);
        }
        DesignAction::System { action } => match action {
            SystemAction::Ls { workspace } => {
                let (w, _) = design_target(&mut c, workspace, None).await?;
                let list: serde_json::Value = c.request(methods::DESIGN_SYSTEMS, serde_json::json!({"workspace": w})).await?;
                println!("{}", serde_json::to_string_pretty(&list)?);
            }
            SystemAction::New { name, from, cover, workspace } => {
                let (w, _) = design_target(&mut c, workspace, None).await?;
                let projects: Vec<Project> = c.request(methods::PROJECT_LIST, ()).await?;
                let home = std::env::var("HOME").unwrap_or_default();
                let mut sources = Vec::new();
                for q in &from {
                    sources.push(serde_json::json!({"project": session::find_project(&projects, q, &home)?.id}));
                }
                let created: serde_json::Value = c
                    .request(methods::DESIGN_SYSTEM_CREATE, serde_json::json!({"workspace": w, "name": name, "sources": sources, "cover": cover}))
                    .await?;
                println!("{}", created["slug"].as_str().unwrap_or_default());
                if let Some(e) = created["agent_error"].as_str() {
                    eprintln!("the sync agent did not start: {e}");
                }
            }
            SystemAction::Sync { system, workspace } => {
                let (w, s) = design_target(&mut c, workspace, system).await?;
                let r: serde_json::Value =
                    c.request(methods::DESIGN_SYSTEM_SYNC, serde_json::json!({"workspace": w, "slug": need(s)?})).await?;
                println!("{}", serde_json::to_string_pretty(&r)?);
            }
            SystemAction::Rm { slug, workspace } => {
                let (w, _) = design_target(&mut c, workspace, None).await?;
                let _: bool = c.request(methods::DESIGN_SYSTEM_REMOVE, serde_json::json!({"workspace": w, "slug": slug})).await?;
            }
            SystemAction::Progress { step, summary } => {
                let (w, s) = own_system()?;
                let summary = Some(summary.join(" ")).filter(|s| !s.trim().is_empty());
                let _: bool = c
                    .request(
                        methods::DESIGN_SYSTEM_PROGRESS,
                        serde_json::json!({"workspace": w, "slug": s, "step": step, "summary": summary}),
                    )
                    .await?;
            }
            SystemAction::Synced => {
                let (w, s) = own_system()?;
                let _: bool = c.request(methods::DESIGN_SYSTEM_SYNCED, serde_json::json!({"workspace": w, "slug": s})).await?;
            }
        },
    }
    Ok(())
}

/// The terminal this command runs in. Terminals jaunt opened carry
/// `JAUNT_TERMINAL_ID` (X27), and those from before ADR 0005
/// `JAUNT_SESSION_ID`.
fn terminal_from_env() -> Option<TerminalId> {
    ["MOONLET_TERMINAL_ID", "JAUNT_TERMINAL_ID", "JAUNT_SESSION_ID"]
        .iter()
        .find_map(|k| std::env::var(k).ok().and_then(|v| v.parse().ok()))
}

/// A daemon's refusal as the user reads it: its message, without its code.
fn plain(e: anyhow::Error) -> anyhow::Error {
    match e.downcast_ref::<moonlet_proto::RpcError>() {
        Some(r) => anyhow::anyhow!(r.message.clone()),
        None => e,
    }
}

fn shell_quote(s: &str) -> String {
    format!("'{}'", s.replace('\'', "'\\''"))
}

/// `moonlet team set`: what changed, and what waits for the user (X141).
fn team_set_lines(done: &methods::TeamSetDone) -> String {
    let mut out = String::new();
    if !done.changed.is_empty() {
        out.push_str(&format!("Changed {}: {}.\n", done.teammate, done.changed.join(", ")));
    }
    if let Some(ask) = &done.ask {
        out.push_str(&format!(
            "Waiting for the user to allow it in moonlet, under {}'s chat (ask {}):\n",
            done.teammate, ask.id
        ));
        for line in &ask.lines {
            out.push_str(&format!("  {line}\n"));
        }
        out.push_str("Tell the user it waits for them; it is not changed until they allow it.\n");
    }
    out
}

/// `moonlet team routine …` (X148): one routine at a time, so one made in
/// the app after the list was read stays.
async fn team_routine(c: &mut Client, terminal: TerminalId, token: String, action: routine::RoutineAction) -> Result<()> {
    use routine::RoutineAction;
    let (teammate, verb) = match &action {
        RoutineAction::Ls { teammate, .. } => (teammate.clone(), ""),
        RoutineAction::Add { teammate, .. } => (Some(teammate.clone()), "Added"),
        RoutineAction::Set { teammate, .. } => (Some(teammate.clone()), "Changed"),
        RoutineAction::Rm { teammate, .. } => (Some(teammate.clone()), "Removed"),
    };
    let ask = methods::TeamRoutines { terminal, token: token.clone(), teammate };
    let read: Vec<methods::TeammateRoutines> = c.request(methods::TEAM_ROUTINES, ask.clone()).await.map_err(plain)?;
    if let RoutineAction::Ls { json, .. } = action {
        if json {
            println!("{}", serde_json::to_string_pretty(&read)?);
        } else {
            let now = moonlet_core::paths::now_ms();
            print!("{}", routine::lines(&read, |at| routine::ago(now.saturating_sub(at))));
        }
        return Ok(());
    }
    let of = read.into_iter().next().context("no such teammate")?;
    let mut unchecked = None;
    let (changes, name) = if let RoutineAction::Rm { routine, .. } = &action {
        let r = routine::find(&of, routine)?;
        (methods::TeamUpdate { delete_routine: Some(r.id.clone()), ..Default::default() }, r.name.clone())
    } else {
        let mut r = routine::made(&action, &of)?;
        let kept = of.routines.iter().find(|k| k.id == r.id);
        if matches!(r.when, moonlet_proto::types::RoutineWhen::Task { .. }) && kept.is_none_or(|k| k.when != r.when) {
            let shared: Vec<methods::WorkspaceSnapshot> = c.request(methods::TEAM_TASKS, methods::TeamTerminal { terminal }).await.map_err(plain)?;
            // A workspace whose boards were all removed keeps an empty snapshot.
            match shared.into_iter().find(|s| s.snapshot["boards"].as_array().is_some_and(|b| !b.is_empty())) {
                Some(s) => (r, unchecked) = routine::on_a_board(r, &s.snapshot)?,
                None => unchecked = Some("moonlet has shared no board of this workspace yet, so the board and the column are not checked.".to_string()),
            }
        }
        // As the daemon keeps it, to find it by once added.
        r = moonlet_core::team::as_shown(r, &of.routines);
        let name = r.name.clone();
        (methods::TeamUpdate { routine: Some(r), ..Default::default() }, name)
    };
    let id = changes.routine.as_ref().map(|r| r.id.clone());
    let set = methods::TeamSet { terminal, token, teammate: of.teammate.clone(), changes };
    let done: methods::TeamSetDone = c.request(methods::TEAM_SET, set).await.map_err(plain)?;
    if done.ask.is_some() {
        print!("{}", team_set_lines(&done));
    } else if let Some(id) = id {
        // As it was saved: with its id, and its time as moonlet writes it.
        let saved: Vec<methods::TeammateRoutines> = c.request(methods::TEAM_ROUTINES, ask).await.map_err(plain)?;
        let r = saved.iter().flat_map(|t| &t.routines).find(|r| if id.is_empty() { r.name == name } else { r.id == id }).context("the routine was removed meanwhile")?;
        let to = if id.is_empty() { "to" } else { "of" };
        println!("{verb} \"{}\" {to} {} ({}): {}.", r.name, done.teammate, r.id, routine::runs(r));
    } else {
        println!("{verb} \"{name}\" from {}.", done.teammate);
    }
    if let Some(note) = unchecked {
        println!("{note}");
    }
    Ok(())
}

/// `moonlet team hire`: the hire that waits for the user (X141).
fn hire_ask_lines(ask: &moonlet_proto::types::SettingsAsk) -> String {
    let mut out = format!("Waiting for the user to allow it in moonlet, on the team overview (ask {}):\n", ask.id);
    for line in &ask.lines {
        out.push_str(&format!("  {line}\n"));
    }
    out.push_str("Tell the user it waits for them; nobody is hired until they allow it.\n");
    out
}

/// `moonlet team ls`: one line a teammate.
fn team_lines(team: &[moonlet_proto::types::TeamMember]) -> String {
    team.iter()
        .map(|m| {
            format!(
                "{:<12} {:<20} reports to {}{}{}\n",
                m.name,
                m.role,
                m.reports_to.as_deref().unwrap_or("the user"),
                if m.paused { ", paused" } else { "" },
                if m.you { " (you)" } else { "" },
            )
        })
        .collect()
}
