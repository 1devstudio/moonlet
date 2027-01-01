//! RPC method names and their parameter shapes. Results are the types in
//! [`crate::types`] unless noted.

use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

use crate::TerminalId;
use crate::types::{AgentState, ProjectConfig, StateSource, TerminalKind};

// Daemon
pub const DAEMON_INFO: &str = "daemon.info";
pub const DAEMON_SHUTDOWN: &str = "daemon.shutdown";
/// Hands every PTY to a freshly started daemon binary, then exits (S3).
pub const DAEMON_UPGRADE: &str = "daemon.upgrade";
/// Installs a newer moonlet release on this host, then upgrades into it (X69).
pub const DAEMON_UPDATE: &str = "daemon.update";
/// Hands every session to a fresh process of this daemon's own binary (X120).
pub const DAEMON_RESTART: &str = "daemon.restart";
/// Hands every PTY to the calling daemon, which receives them on the
/// returned socket, then exits; only a daemon started at system start
/// does, for the daemon its user's login starts (X113).
pub const DAEMON_HAND_OVER: &str = "daemon.hand_over";

/// `daemon.hand_over`'s parameters: this Mac's app credential (X75), which
/// the daemon a login starts reads as the app does.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct HandOverRequest {
    pub token: String,
}

/// `daemon.hand_over`'s reply: the private socket to take the terminals
/// from, and a one-time secret to send on it first.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct HandOver {
    pub path: String,
    pub secret: String,
}

// Sessions
pub const TERMINAL_CREATE: &str = "terminal.create";
pub const TERMINAL_LIST: &str = "terminal.list";
pub const TERMINAL_ATTACH: &str = "terminal.attach";
pub const TERMINAL_DETACH: &str = "terminal.detach";
pub const TERMINAL_RESIZE: &str = "terminal.resize";
pub const TERMINAL_KILL: &str = "terminal.kill";
pub const TERMINAL_WRITE: &str = "terminal.write";
pub const TERMINAL_SEARCH: &str = "terminal.search";
pub const TERMINAL_SET_CLASSIC: &str = "terminal.set_classic";
/// An agent reads a terminal of its own session, once the user allows (X31).
pub const TERMINAL_READ: &str = "terminal.read";
/// The terminals `terminal.read` may read for a caller: `TerminalRef`
/// of the caller, returns `[TerminalInfo]`.
pub const TERMINAL_READ_LIST: &str = "terminal.read_list";
pub const TERMINAL_READ_ANSWER: &str = "terminal.read_answer";
pub const TERMINAL_READ_REQUESTS: &str = "terminal.read_requests";
pub const TERMINAL_READ_GRANTS: &str = "terminal.read_grants";
pub const TERMINAL_READ_GRANT_CLEAR: &str = "terminal.read_grant_clear";
/// The board snapshots apps shared (X76): `{ workspace? }` → [`WorkspaceSnapshot`]s.
pub const TASKS_SNAPSHOT: &str = "tasks.snapshot";
/// The app shares a workspace's boards (X76): [`TasksSetSnapshot`] → `true`.
pub const TASKS_SET_SNAPSHOT: &str = "tasks.set_snapshot";
/// A phone asks the app to change tasks (X76): [`TasksRequest`] → the app's result.
pub const TASKS_REQUEST: &str = "tasks.request";
/// The app's answer to a [`TasksRequestEvent`] (X76): [`TasksAnswer`] → `true`.
pub const TASKS_ANSWER: &str = "tasks.answer";
/// Whether the moonlet app is open on this daemon (X76): `{}` → [`TasksApp`].
pub const TASKS_APP: &str = "tasks.app";

// Agents
pub const AGENT_REPORT: &str = "agent.report";

pub const HOOKS_STATUS: &str = "hooks.status";
pub const HOOKS_INSTALL: &str = "hooks.install";
pub const HOOKS_UNINSTALL: &str = "hooks.uninstall";

// Repos and workspaces
pub const PROJECT_ADD: &str = "project.add";
pub const PROJECT_LIST: &str = "project.list";
/// `{path}` → `ProjectIdentity` of any folder inside a repository (X41).
pub const PROJECT_IDENTITY: &str = "project.identity";
pub const PROJECT_REMOVE: &str = "project.remove";
pub const PROJECT_CONFIG: &str = "project.config";
pub const PROJECT_CONFIG_FILE: &str = "project.config_file";
pub const PROJECT_SET_CONFIG: &str = "project.set_config";
/// [`IdRef`] → [`CopiedFiles`]: the project's copied files (X74).
pub const PROJECT_COPIED_FILES_GET: &str = "project.copied_files.get";
/// [`CopiedFilesSet`] → `true`: sets the project's copied files, for every
/// member; from this Mac's app only (X74).
pub const PROJECT_COPIED_FILES_SET: &str = "project.copied_files.set";
/// `{id}` → the project's linked work trees (X45).
pub const PROJECT_WORKTREES: &str = "project.worktrees";
/// `{id, path}`: removes a linked worktree no session uses (X45 Clean up).
pub const PROJECT_WORKTREE_REMOVE: &str = "project.worktree_remove";
/// `{}` → `Teammate[]`: this host's teammates, in the order hired (X127).
pub const TEAM_LIST: &str = "team.list";
/// [`TeamHire`] → `Teammate`.
pub const TEAM_HIRE: &str = "team.hire";
/// [`TeamUpdate`] → `Teammate`: changes what is given.
pub const TEAM_UPDATE: &str = "team.update";
/// `{ id }` → `{}`: the sessions the teammate started stay.
pub const TEAM_LET_GO: &str = "team.let_go";
/// `{ id }` → `{ chat }`: the teammate's chat, started when it has none.
pub const TEAM_CHAT: &str = "team.chat";
/// [`TeamTerminal`] → [`WorkspaceSnapshot`]s: the boards of the workspace the
/// caller's terminal belongs to, a teammate's chat or a session's (X127).
pub const TEAM_TASKS: &str = "team.tasks";
/// [`TeamTaskRequest`] → the app's result: a teammate's chat asks the app
/// to move a task, comment on it or read its comments (X127).
pub const TEAM_TASK_REQUEST: &str = "team.task_request";
/// [`TeamTerminal`] → [`TeamMember`]s: the teammates of the workspace of
/// the teammate whose chat asks (X131), or of the session whose agent does
/// (X148).
pub const TEAM_ROSTER: &str = "team.roster";
/// [`TeamRoutines`] → [`TeammateRoutines`]s (X148): the routines of the
/// caller's workspace, for the callers of [`TEAM_SET`]; a teammate that may
/// not change profiles reads its own.
pub const TEAM_ROUTINES: &str = "team.routines";
/// [`TeamAskRequest`] → [`TeamAsk`]: a teammate's chat asks another
/// teammate of its workspace, whose chat gets the question (X131).
pub const TEAM_ASK: &str = "team.ask";
/// [`TeamAnswer`] → [`TeamAsk`]: the asked teammate's chat answers, and the
/// chat that asked gets the answer (X131).
pub const TEAM_ANSWER: &str = "team.answer";
/// `{ id }` → [`MemoryOverview`] of teammate `id` (X133).
pub const TEAM_MEMORY: &str = "team.memory";
/// [`TeamMemoryPath`] → `{ text }`: a file of the teammate's memory.
pub const TEAM_MEMORY_READ: &str = "team.memory_read";
/// [`TeamMemoryWrite`] → [`MemoryOverview`]: the user's edit of `MEMORY.md`
/// or of the team's `TEAM.md`.
pub const TEAM_MEMORY_WRITE: &str = "team.memory_write";
/// [`TeamMemoryNight`] → [`MemoryOverview`]: puts a night's `MEMORY.md` back.
pub const TEAM_MEMORY_RESTORE: &str = "team.memory_restore";
/// [`TeamMemorySearch`] → [`MemoryHit`]s.
pub const TEAM_MEMORY_SEARCH: &str = "team.memory_search";
/// [`TeamWiki`] → [`WikiList`](crate::types::WikiList): the team's wiki of a workspace (X142).
pub const TEAM_WIKI: &str = "team.wiki";
/// [`TeamSetFiles`] → `true`: turns a workspace's team files, its wiki
/// going between the account's Macs, on or off (X142 9b). The central
/// host's alone, from the moonlet app on it or a paired Mac's app.
pub const TEAM_SET_FILES: &str = "team.set_files";
/// [`TeamSetSync`] → `true`: turns team sync on or off for a workspace,
/// its team the same on every host of the account (X127, Step 2). The
/// central host's alone, from the moonlet app on it or a paired Mac's app.
pub const TEAM_SET_SYNC: &str = "team.set_sync";
/// [`TeamMoveHome`] → [`TeamMoved`]: moves a synced teammate's home to
/// another member Mac at the user's choice (X127, Step 2), from the home
/// number the user saw; a stale one is refused as `stale`. The central
/// host's alone, from the moonlet app on it or a paired Mac's app.
pub const TEAM_MOVE_HOME: &str = "team.move_home";
/// [`TeamConfirmHome`] → [`crate::types::Teammate`]: the user confirms, on
/// the Mac that is now a teammate's home, what it may reach there, so it
/// runs there (X127, Step 2). The moonlet app on that Mac alone, never a
/// paired Mac's app.
pub const TEAM_CONFIRM_HOME: &str = "team.confirm_home";
/// [`TeamPurgeFolder`] → `true`: removes a page of a workspace's wiki, or
/// the whole wiki, from moonlet's folders on every host for good (X142
/// 9b). The central host's alone, from the moonlet app on it or a paired
/// Mac's app.
pub const TEAM_PURGE_FOLDER: &str = "team.purge_folder";
/// [`TeamWikiPage`] → [`WikiText`](crate::types::WikiText): a page of it.
pub const TEAM_WIKI_READ: &str = "team.wiki_read";
/// [`TeamWikiSearch`] → [`WikiHits`](crate::types::WikiHits).
pub const TEAM_WIKI_SEARCH: &str = "team.wiki_search";
/// [`TeamWikiPage`] → `true`: removes this host's own copy of a page a
/// purge took from every host and this one held back (X142). Any other
/// page is refused.
pub const TEAM_WIKI_REMOVE_COPY: &str = "team.wiki_remove_copy";
/// `{}` → [`BoardAsk`]s: the task changes teammates wait for the user to
/// allow (X132).
pub const TEAM_BOARD_ASKS: &str = "team.board_asks";
/// [`TeamBoardAnswer`] → `true`.
pub const TEAM_BOARD_ANSWER: &str = "team.board_answer";
/// `{}` → [`TeamAsk`]s of this host, oldest first (X131).
pub const TEAM_ASKS: &str = "team.asks";
/// [`ChannelList`] → `ChannelRow[]`: the channels of a workspace, or of
/// every one, in the order made, as their rows show them (X145).
pub const CHANNEL_LIST: &str = "channel.list";
/// [`ChannelCreate`] → `Channel` (X145).
pub const CHANNEL_CREATE: &str = "channel.create";
/// [`ChannelRead`] → `Post[]`: a page of a channel's posts, oldest first.
pub const CHANNEL_READ: &str = "channel.read";
/// [`ChannelPost`] → `Post`: the user posts in a channel (X145).
pub const CHANNEL_POST: &str = "channel.post";
/// [`ChannelTeammatePost`] → `Post`: a teammate's chat posts in a channel
/// it is in (X145).
pub const CHANNEL_TEAMMATE_POST: &str = "channel.teammate_post";
/// [`ChannelTeammateRead`] → the posts as text: a teammate's chat reads a
/// channel it is in (X145).
pub const CHANNEL_TEAMMATE_READ: &str = "channel.teammate_read";
/// [`ChannelTeammateCreate`] → `Channel`: a teammate's chat creates a
/// channel in its workspace, with itself in it (X145).
pub const CHANNEL_TEAMMATE_CREATE: &str = "channel.teammate_create";
/// [`ChannelTeammateAnswer`] → `Post`: a teammate's chat answers an Ask or a
/// Blocker addressed to it (X145).
pub const CHANNEL_TEAMMATE_ANSWER: &str = "channel.teammate_answer";
/// [`ChannelTeammateUpload`] → [`ChannelUploadBegun`]: a teammate's chat
/// starts sending a file to attach to a post in a channel it is in (X145).
pub const CHANNEL_TEAMMATE_UPLOAD_BEGIN: &str = "channel.teammate_upload_begin";
/// [`ChannelTeammateUploadPart`] → `{received}`.
pub const CHANNEL_TEAMMATE_UPLOAD_PART: &str = "channel.teammate_upload_part";
/// [`ChannelTeammateUploadId`] → `ChannelFile`: checks the size and the hash.
pub const CHANNEL_TEAMMATE_UPLOAD_FINISH: &str = "channel.teammate_upload_finish";
/// [`ChannelAnswer`] → `Post`: the user answers an Ask or a Blocker (X145).
pub const CHANNEL_ANSWER: &str = "channel.answer";
/// [`ChannelDecide`] → `Post`: the user approves or rejects a teammate's
/// proposed Decision (X145).
pub const CHANNEL_DECIDE: &str = "channel.decide";
/// [`ChannelSummary`] → the summary closing a channel would save, as a
/// draft, or as a teammate of it rewrote it (X145).
pub const CHANNEL_SUMMARY: &str = "channel.summary";
/// [`ChannelClose`] → [`ChannelClosed`]: the user saves a channel's summary
/// to its projects' wikis and archives it (X145).
pub const CHANNEL_CLOSE: &str = "channel.close";
/// `{id}` → `Channel`: the user makes an archived channel active again (X145).
pub const CHANNEL_REOPEN: &str = "channel.reopen";
/// [`ChannelUpdate`] → `Channel`: the user renames a channel, which changes
/// its slug, or edits its goal, its teammates or when it pauses (X145).
pub const CHANNEL_UPDATE: &str = "channel.update";
/// `{id}` → `Channel`: the user stops a channel; it wakes nobody until the
/// user posts (X145).
pub const CHANNEL_STOP: &str = "channel.stop";
/// `{id}` → `Channel`: the user lets a channel's teammates continue after a
/// runaway pause (X145).
pub const CHANNEL_RESUME: &str = "channel.resume";
/// `{workspace}` → `ChannelDigest` or null: the workspace's latest daily
/// digest of its channels (X145).
pub const CHANNEL_DIGEST: &str = "channel.digest";
/// [`ChannelHistory`] → [`SessionHistory`]: the ended chats a teammate had
/// in a channel, oldest first (X145).
pub const CHANNEL_HISTORY: &str = "channel.history";
/// `{id}` → `ChannelPinned` (X145).
pub const CHANNEL_PINNED: &str = "channel.pinned";
/// [`ChannelMarkRead`] → `{}`: the user read a channel up to a post (X145).
pub const CHANNEL_MARK_READ: &str = "channel.mark_read";
/// [`ChannelUploadBegin`] → [`ChannelUploadBegun`]: starts sending a file
/// to attach, or says it is stored already (X145).
pub const CHANNEL_UPLOAD_BEGIN: &str = "channel.upload_begin";
/// [`ChannelUploadPart`] → `{received}`.
pub const CHANNEL_UPLOAD_PART: &str = "channel.upload_part";
/// [`ChannelUploadId`] → `ChannelFile`: checks the size and the hash.
pub const CHANNEL_UPLOAD_FINISH: &str = "channel.upload_finish";
/// [`ChannelAttachment`] → [`ChannelAttachmentPart`]: a part of a file one
/// of the channel's posts names (X145).
pub const CHANNEL_ATTACHMENT: &str = "channel.attachment";
/// A teammate's chat allows or refuses a permission request of one of its
/// sessions (X137): `TeamPermission` → `{}`. The teammate's own chat only.
pub const TEAM_PERMISSION: &str = "team.permission";
/// Drops a session that waits in a teammate's queue (X138): `{id}` → `{}`.
/// The app and a phone.
pub const TEAM_QUEUE_CANCEL: &str = "team.queue_cancel";
/// What teammates did, oldest first (X135): `{}` → `TeamEvent[]`. The app only.
pub const TEAM_ACTIVITY: &str = "team.activity";
/// `{ id }` → `Session`: the session a teammate started becomes the user's
/// own, out of the teammate's reach (X131). The id is the session's.
pub const TEAM_TAKE_OVER: &str = "team.take_over";
/// [`TeamSet`] → [`TeamSetDone`] (X141): a session's agent, or the chat of
/// a teammate that may change teammates' profiles, changes a teammate of
/// its workspace. What widens a teammate's reach waits for the user.
pub const TEAM_SET: &str = "team.set";
/// [`TeamShow`] → `Teammate` (X141): a teammate of the caller's workspace,
/// for the same callers as [`TEAM_SET`].
pub const TEAM_SHOW: &str = "team.show";
/// [`TeamHireAsk`] → [`SettingsAsk`] (X141): the same callers as
/// [`TEAM_SET`] ask the user to hire a teammate in their workspace.
pub const TEAM_HIRE_ASK: &str = "team.hire_ask";
/// `{}` → [`SettingsAsk`]s (X141): the profile changes waiting for the
/// user, oldest first. The app only.
pub const TEAM_SETTINGS_ASKS: &str = "team.settings_asks";
/// [`TeamSettingsAnswer`] → `Teammate` or null (X141): the user allows or
/// denies a profile change or a hire. The app only, never a phone.
pub const TEAM_SETTINGS_ANSWER: &str = "team.settings_answer";
pub const WORKSPACE_CREATE: &str = "workspace.create";
pub const WORKSPACE_LIST: &str = "workspace.list";
pub const WORKSPACE_UPDATE: &str = "workspace.update";
pub const WORKSPACE_DELETE: &str = "workspace.delete";
/// [`WorkspaceMerge`] → `true`: moves a workspace's sections and sessions
/// into another, and deletes it (X68).
pub const WORKSPACE_MERGE: &str = "workspace.merge";
pub const PROFILE_LIST: &str = "profile.list";
pub const PROFILE_CREATE: &str = "profile.create";
pub const PROFILE_UPDATE: &str = "profile.update";
pub const PROFILE_DELETE: &str = "profile.delete";
pub const PROFILE_STATUS: &str = "profile.status";
/// The installed Claude Code version, and `claude update` (X36).
pub const CLAUDE_VERSION: &str = "claude.version";
pub const CLAUDE_UPDATE: &str = "claude.update";
pub const SECTION_CREATE: &str = "section.create";
pub const SECTION_LIST: &str = "section.list";
pub const SECTION_UPDATE: &str = "section.update";
pub const SECTION_DELETE: &str = "section.delete";
pub const SECTION_ADD_PROJECT: &str = "section.add_project";
pub const SECTION_REMOVE_PROJECT: &str = "section.remove_project";
pub const SECTION_MOVE: &str = "section.move";
/// Adding a project from GitHub (X59): gh on the host, a repository's
/// details, the user's repositories, the folder a clone would go to, and
/// the clone itself, which answers at once and reports through events.
pub const REPO_GH_STATUS: &str = "repo.gh_status";
pub const REPO_LOOKUP: &str = "repo.lookup";
pub const REPO_LIST: &str = "repo.list";
pub const REPO_CLONE_TARGET: &str = "repo.clone_target";
pub const REPO_CLONE: &str = "repo.clone";
pub const REPO_CLONE_CANCEL: &str = "repo.clone_cancel";
pub const SESSION_CREATE: &str = "session.create";
pub const SESSION_LIST: &str = "session.list";
pub const SESSION_ARCHIVE: &str = "session.archive";
pub const SESSION_UNARCHIVE: &str = "session.unarchive";
/// An archived session's kept chats, with their transcripts (X86).
pub const SESSION_HISTORY: &str = "session.history";
pub const SESSION_UPDATE: &str = "session.update";
/// [`PrCreated`] → `true`: what a Bash call of a session's agent ran and
/// printed, from moonlet's `PostToolUse` hook. When it created pull
/// requests, the daemon checks each with gh and links it to the session in
/// the background (X140).
pub const SESSION_PR_CREATED: &str = "session.pr_created";
/// [`LinkPr`] → [`PullRequest`]: links a pull request, by number or URL, to
/// a session. The app only (X140).
pub const SESSION_LINK_PR: &str = "session.link_pr";
/// [`UnlinkPr`] → `true`: takes a PR out of a session's list. The app only
/// (X140).
pub const SESSION_UNLINK_PR: &str = "session.unlink_pr";
/// Fork a session (X112): params [`SessionFork`], result the new [`crate::types::Session`].
pub const SESSION_FORK: &str = "session.fork";
pub const SESSION_RUN: &str = "session.run";
/// The processes a session's terminals and agents run, and those left in its
/// worktree (X83).
pub const SESSION_PROCESSES: &str = "session.processes";
/// Stops some or all of a session's processes (X83).
pub const SESSION_KILL_PROCESSES: &str = "session.kill_processes";
/// A member opens its session's copy on the central host (X72).
pub const SESSION_OPEN: &str = "session.open";
/// A member sends its session's files and commit to the central host's
/// copy (X72).
pub const SESSION_OFFER: &str = "session.offer";
/// A member sends one of its session's chats to the central host (X72).
pub const SESSION_CHAT: &str = "session.chat";
/// A member sends a chat too long for one frame, as a pack (X72).
pub const SESSION_CHAT_PACK: &str = "session.chat_pack";
/// A member sends what was added to its agent's transcript (X72).
pub const SESSION_TRANSCRIPT: &str = "session.transcript";
/// A member says the copy's files and transcript agree up to here (X72).
pub const SESSION_CHECKPOINT: &str = "session.checkpoint";
/// What the central host holds of another member's session (X72).
pub const SESSION_COPY: &str = "session.copy";
/// A request for a session another member owns, through the central
/// host: passed on to that member, or answered from the copy (X72).
pub const SESSION_FORWARD: &str = "session.forward";
/// An event of a member's session, for the central host's clients (X72).
pub const SESSION_EVENT: &str = "session.event";
/// A client of the central host attaches to a terminal of a session
/// another member owns, through the central host (X72).
pub const SESSION_ATTACH: &str = "session.attach";
/// It stops following that terminal (X72).
pub const SESSION_DETACH: &str = "session.detach";
/// Central host → member (X72): attach to, or detach from, a terminal of
/// one of its sessions for a client of the central host. Never forwarded
/// from a client: only `session.attach` and `session.detach` make these.
pub const SESSION_RELAY: &str = "session.relay";
/// The central host continues a session whose member is unreachable,
/// from its copy (X73): the phone's **Continue on studio-mini**.
pub const SESSION_CONTINUE_HERE: &str = "session.continue_here";
/// A member takes a session the central host runs (X73).
pub const SESSION_TAKE: &str = "session.take";
/// A member whose bring of a session failed after the central host gave it
/// up hands it back, so it goes on there (X73).
pub const SESSION_GIVE_BACK: &str = "session.give_back";
/// A member fetches one of a session's transcript files from the central
/// host, once it owns the session (X73).
pub const SESSION_TRANSCRIPT_FETCH: &str = "session.transcript_fetch";
/// One chat of a session just taken, too long for `session.take`'s reply (X73).
pub const SESSION_CHAT_FETCH: &str = "session.chat_fetch";
/// The app brings a session another member runs to this Mac (X73).
pub const SESSION_BRING: &str = "session.bring";
/// A member going to sleep hands its sessions to the central host (X73).
pub const SESSION_YIELD: &str = "session.yield";
/// Moves a session to a member and keeps it there (X73): app → its own
/// daemon.
pub const SESSION_MOVE: &str = "session.move";
/// Lets a pinned session follow the user again (X73): app → its own daemon.
pub const SESSION_UNPIN: &str = "session.unpin";
/// Takes a session the central host runs while the central host is
/// offline (X73): app → its own daemon.
pub const SESSION_TAKE_ANYWAY: &str = "session.take_anyway";
/// Pins a session to a member, or unpins it (X73): member → central host.
pub const SESSION_PIN: &str = "session.pin";
/// [`SessionFiles`] → [`SessionFilesTaken`]: a session's copied files, from
/// the member that runs it to the central host's copy (X74).
pub const SESSION_FILES: &str = "session.files";
/// [`SessionFilesFetch`] → [`SessionFilesFetched`]: the copied files of a
/// session the central host runs, for a Mac's live copy of it (X74).
pub const SESSION_FILES_FETCH: &str = "session.files_fetch";
/// [`FilesCheckout`] → [`FilesCheckedOut`]: a member's checkout of a project
/// and the central host's, kept in step through it (X74).
pub const FILES_CHECKOUT: &str = "files.checkout";
/// [`SessionRef`]-like `{session}` → [`CopiedFilesStatus`]: the copied files
/// of this Mac's session, or of its live copy of one (X74).
pub const SESSION_COPIED_FILES: &str = "session.copied_files";
/// [`FilesKept`]: this side's version of a copied file went to leftovers,
/// as the other side's won (X74).
pub const EV_FILES_KEPT: &str = "files.kept";
/// Whether the central host could continue each copy it holds (X73).
pub const SESSION_READY: &str = "session.ready";
/// Tests only, with `MOONLET_TEST_POWER=1`: as if the Mac went to sleep
/// or woke (X73).
pub const POWER_SIMULATE: &str = "power.simulate";
/// The central host's clients hear another member's session events as
/// this, `{session, event}` (X72).
pub const EV_SESSION_EVENT: &str = "session.event";

// Git
pub const GIT_STATUS: &str = "git.status";
pub const GIT_FILE_VERSIONS: &str = "git.file_versions";
pub const GIT_DIFF: &str = "git.diff";
pub const GIT_STAGE: &str = "git.stage";
pub const GIT_UNSTAGE: &str = "git.unstage";
pub const GIT_REVERT: &str = "git.revert";
pub const GIT_APPLY_PATCH: &str = "git.apply_patch";
pub const GIT_COMMIT: &str = "git.commit";
pub const GIT_LOG: &str = "git.log";
pub const GIT_BRANCHES: &str = "git.branches";
pub const GIT_BASE_STATUS: &str = "git.base_status";
pub const GIT_PULL_BASE: &str = "git.pull_base";
pub const GIT_ORIGIN_URL: &str = "git.origin_url";
/// The host's Git settings (X55): `{}` → `GitSettings`.
pub const GIT_SETTINGS: &str = "git.settings";
/// Changes some of the host's Git settings: a partial `GitSettings` → the
/// whole, as saved (X55).
pub const GIT_SET_SETTINGS: &str = "git.set_settings";
/// The host's Claude settings (X103): `{}` → `ClaudeSettings`.
pub const CLAUDE_SETTINGS: &str = "claude.settings";
/// Changes some of the host's Claude settings: a partial `ClaudeSettings` →
/// the whole, as saved (X103).
pub const CLAUDE_SET_SETTINGS: &str = "claude.set_settings";
/// What a new Claude session starts with, kept in the account (X122):
/// `{}` → [`ClaudeDefaults`](crate::types::ClaudeDefaults).
pub const CLAUDE_DEFAULTS: &str = "claude.defaults";
/// Sets some of them: a partial `ClaudeDefaults` → the whole (X122). This
/// Mac's app only.
pub const CLAUDE_SET_DEFAULTS: &str = "claude.set_defaults";
/// The host's power settings (X73): `{}` → `PowerSettings`.
pub const POWER_SETTINGS: &str = "power.settings";
/// Changes some of the host's power settings: a partial `PowerSettings` →
/// the whole, as saved (X73). It applies at once.
pub const POWER_SET_SETTINGS: &str = "power.set_settings";
/// The models Claude Code offers in a workspace's Claude profile (X105):
/// [`ClaudeModels`] → `Vec<ClaudeModel>`, empty when Claude cannot say.
pub const CLAUDE_MODELS: &str = "claude.models";
/// [`ClaudeUsageAsk`] → `Option<ClaudeUsage>`: the account's usage limits
/// in a workspace's Claude profile (X115), null when Claude cannot say.
pub const CLAUDE_USAGE: &str = "claude.usage";
/// [`ClaudeCommands`] → `Vec<String>`: the slash commands Claude Code offers
/// in a project's folder (X111), empty when Claude cannot say.
pub const CLAUDE_COMMANDS: &str = "claude.commands";
/// `GitUnpushed` → `UnpushedWork`: what in a session is only on its host (X55).
pub const GIT_UNPUSHED: &str = "git.unpushed";
/// `GitUnpushed`: `git push -u origin <branch>`, else HEAD (X55 "Push, then archive").
pub const GIT_PUSH: &str = "git.push";
pub const GH_PR_CREATE: &str = "gh.pr_create";
pub const GH_ISSUES: &str = "gh.issues";
pub const SHELL_HISTORY: &str = "shell.history";
pub const SHELL_COMMANDS: &str = "shell.commands";
/// `{id, last_reply?}` ([`ChatStateAsk`]) → the chat's `ChatState`. With
/// `last_reply`, the items are only the agent's last reply (the last item of
/// kind `assistant`), if it has one: the earlier items are left out. An
/// answer still over [`CHAT_STATE_BYTES`] leaves out its oldest items and
/// counts them in `left_out` (X81). What is not an item (requests, queued
/// messages) is never cut: should that alone pass a frame's limit, the
/// request fails with `too_large`.
pub const CHAT_STATE: &str = "chat.state";
/// How many bytes of JSON an answer to `chat.state` holds at most (X81): a
/// frame's limit less room for the rest of the message.
pub const CHAT_STATE_BYTES: usize = crate::MAX_FRAME_LEN - 64 * 1024;
pub const CHAT_SEND: &str = "chat.send";
/// Every chat's state without its items: `[{ id, state }]` (X40).
pub const CHAT_SUMMARIES: &str = "chat.summaries";
pub const CHAT_PERMISSION: &str = "chat.permission";
pub const CHAT_INTERRUPT: &str = "chat.interrupt";
/// Stops one running subagent: `{ id, agent }` (X42).
pub const CHAT_STOP_AGENT: &str = "chat.stop_agent";
/// Asks the agent to read a queued message now: `{ id, message? }` (X49).
pub const CHAT_SEND_NOW: &str = "chat.send_now";
/// Takes a message out of the agent's queue: `{ id, message }` (X49).
pub const CHAT_UNQUEUE: &str = "chat.unqueue";
/// Answers a side question from the conversation without touching it:
/// `{ id, text }` → `AsideAnswer` (X49).
pub const CHAT_ASIDE: &str = "chat.aside";
pub const CHAT_SETTINGS: &str = "chat.settings";
pub const CHAT_ADD_DIR: &str = "chat.add_dir";
pub const CHAT_MCP: &str = "chat.mcp";
pub const EV_CHAT_ITEM: &str = "chat.item";
pub const EV_CHAT_STATE: &str = "chat.state";
pub const GH_PRS: &str = "gh.prs";
/// `{path, number}` → what a picked PR's attachment sends in the new-session
/// composer (X54): its description, reviews and comments, as text.
pub const GH_PR_CONTEXT: &str = "gh.pr_context";
/// `{path, mine}` → the repository's 100 most recently updated issues, open
/// and closed, as `GhTask`s; `mine` keeps only those assigned to the user (X44).
pub const GH_TASKS: &str = "gh.tasks";
/// `{path, repo, query, limit}` → `GhTask[]`: Find a task (X93), a
/// repository's issues, open or closed, that gh's search finds for the text.
pub const GH_SEARCH: &str = "gh.search";
/// `{owners}`: the open GitHub Projects of the signed-in user and of
/// `owners` (X50 Add a board). Needs gh's `read:project` scope.
pub const GH_PROJECTS: &str = "gh.projects";
/// `{owner, number, mine?}`: a Project's items that are issues, with their
/// Status (X50 Sync); the user's own when `mine`.
pub const GH_PROJECT_ITEMS: &str = "gh.project_items";
/// `{project, item, field, option}`: sets a Project item's Status (X50), or
/// clears it with no `option` (No Status). Needs gh's `project` scope.
pub const GH_PROJECT_MOVE: &str = "gh.project_move";
/// `{ repo }` → the new-issue form's lists for a repository (X52): gh's
/// login, assignable people, labels, and whether they can be set.
pub const GH_CREATE_OPTIONS: &str = "gh.create_options";
/// `{ repo, title, body, assignee, labels }` → the issue created (X52), with
/// its node id; `assignee` is `me`, `none` or a login.
pub const GH_ISSUE_CREATE: &str = "gh.issue_create";
/// `{ project, content }` → the new item's id: the issue (`content`, its
/// node id) added to a Project (X52). Needs gh's `project` scope.
pub const GH_PROJECT_ADD: &str = "gh.project_add";
/// gh's token scopes for github.com, such as `read:project` (X50).
pub const GH_SCOPES: &str = "gh.scopes";
/// One issue of any repository by its number (X46: a pasted key or URL).
pub const GH_TASK: &str = "gh.task";
/// `{path, number, assign_me?, close?, reopen?}`: assigns a GitHub issue to
/// the user, closes it as completed or reopens it (X46 Keep in step).
pub const GH_TASK_UPDATE: &str = "gh.task_update";
/// A GitHub issue's comments (X66).
pub const GH_ISSUE_COMMENTS: &str = "gh.issue_comments";
/// Posts the user's comment on a GitHub issue (X66).
pub const GH_ISSUE_COMMENT: &str = "gh.issue_comment";
/// `{}` → the GitHub login `gh` is signed in as on this host (X44 GitHub connection).
pub const GH_WHOAMI: &str = "gh.whoami";
pub const GH_PR_STATUS: &str = "gh.pr_status";
pub const GH_PR_STACK: &str = "gh.pr_stack";
/// `{}` → `{ [session id]: { pr, checked_at } }`: each live session's PR as
/// the daemon last heard it from GitHub, without asking again (X108).
pub const GH_PR_KNOWN: &str = "gh.pr_known";
/// `{path}` → the session's linked PRs, newest first, as [`SessionPr`]s
/// (X140). The app only.
pub const GH_SESSION_PRS: &str = "gh.session_prs";
/// `{ session, on }` → the session's `AutoFix`: turns auto-fix of its PR
/// on or off (X117).
pub const GH_AUTO_FIX: &str = "gh.auto_fix";

// Files
pub const FS_LIST: &str = "fs.list";
pub const FS_FILES: &str = "fs.files";
pub const FS_READ: &str = "fs.read";
pub const FS_WRITE: &str = "fs.write";
/// Like `fs.write`, but the file stays inside a folder, never through a symlink (X38).
pub const FS_WRITE_INSIDE: &str = "fs.write_inside";
/// [`FsCreate`] → `true`: a new empty file or folder in the Files tab (X98).
pub const FS_CREATE: &str = "fs.create";
/// [`FsRename`] → `true`: renames or moves an entry, never over another (X98).
pub const FS_RENAME: &str = "fs.rename";
/// [`FsEntry`] → [`FsDuplicated`]: copies an entry next to it as `name copy.ext` (X98).
pub const FS_DUPLICATE: &str = "fs.duplicate";
/// [`FsEntry`] → [`FsDeleted`]: to the Trash on a Mac, for good elsewhere (X98).
pub const FS_DELETE: &str = "fs.delete";
/// `{}` → `true` when `fs.delete` moves to a Trash on this host (X98), so
/// the app asks the right question before deleting.
pub const FS_HAS_TRASH: &str = "fs.has_trash";
pub const FS_WATCH: &str = "fs.watch";
pub const FS_UNWATCH: &str = "fs.unwatch";

// Design systems (X64)
/// `{workspace}` → the workspace's design systems.
pub const DESIGN_SYSTEMS: &str = "design.systems";
/// [`DesignSystemCreate`] → `{slug, agent, agent_error}`: the new system,
/// and the chat of the sync agent it starts (or why it could not start). Takes an optional `mode`, the
/// agent's permission mode (the app's only; Accept edits without).
pub const DESIGN_SYSTEM_CREATE: &str = "design.system.create";
/// [`DesignSystemRef`] → `{agent}`: asks the system's sync agent to sync it
/// again, starting one when it has none. Takes an optional `mode`, the
/// agent's permission mode (the app's only; Accept edits without).
pub const DESIGN_SYSTEM_SYNC: &str = "design.system.sync";
/// [`DesignSystemRef`]: deletes a design system.
pub const DESIGN_SYSTEM_REMOVE: &str = "design.system.remove";
/// [`DesignProgress`]: what the sync agent reports as it goes.
pub const DESIGN_SYSTEM_PROGRESS: &str = "design.system.progress";
/// [`DesignSystemRef`]: the sync is done; records each source's `HEAD` and writes the anchor.
pub const DESIGN_SYSTEM_SYNCED: &str = "design.system.synced";
/// [`DesignCheck`] → every problem, after rewriting the generated files.
/// With `render`, `{problems, render: {total, bad, thin, variants_identical}}`
/// once the app has rendered every card (X64). With `design`, a workspace
/// design's pages: their `data-mid`s and stylesheets (X65).
pub const DESIGN_CHECK: &str = "design.check";
/// [`DesignSnap`] → `{path, blank}`: a card's screenshot, taken by the app,
/// saved in the system's `.cache/screenshots/` (X64).
pub const DESIGN_SNAP: &str = "design.snap";
/// `{}`: the Mac's moonlet app renders cards for this daemon (X64): the
/// render check and snapshots go to this connection. Only the app may say so.
pub const DESIGN_RENDER_READY: &str = "design.render.ready";
/// [`DesignRenderDone`]: the app's answer to an [`EV_DESIGN_RENDER`] (X64).
pub const DESIGN_RENDER_DONE: &str = "design.render.done";
/// How long the app has for one card, from when the daemon sends it (X64).
pub const RENDER_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(30);
/// [`DesignFile`] → `{path, content_type}` of a file under the workspace's design folder.
pub const DESIGN_FILE: &str = "design.file";
/// [`DesignFile`] of a workspace's or a session's design's page, a
/// snapshot's included → `{html, missing}`: the page as one file,
/// everything it loads from the design's folder inlined, and the addresses
/// it could not read (X99 Download).
pub const DESIGN_STANDALONE: &str = "design.standalone";
/// [`DesignDetect`] → what a folder's UI is built with, such as `["React", "Tailwind"]`.
pub const DESIGN_DETECT: &str = "design.detect";
/// [`DesignSettle`]: the user's choice for a card after a sync.
pub const DESIGN_SETTLE: &str = "design.settle";
/// [`DesignSystemRef`] → a design system's cards, each with its marker, check
/// problems and the sources changed since the last sync.
pub const DESIGN_CARDS: &str = "design.cards";

// Designs (X65)
/// `{workspace}` → the workspace's designs, each with its pages and its agent.
pub const DESIGN_LIST: &str = "design.list";
/// [`DesignCreate`] → the new workspace design, with `agent_error` (why its
/// agent did not start, or null): its folder made and its agent started. Takes an optional `mode`, the
/// agent's permission mode (the app's only; Accept edits without).
pub const DESIGN_CREATE: &str = "design.create";
/// [`DesignRef`]: stops a design's agent and deletes its folder.
pub const DESIGN_REMOVE: &str = "design.remove";
/// [`DesignRef`]: asks the app to show a design, as [`EV_DESIGN_OPEN`].
pub const DESIGN_OPEN: &str = "design.open";
/// [`DesignViewport`]: saves the viewport a design was last shown at in its
/// `design.toml` (X65 entry 7).
pub const DESIGN_VIEWPORT: &str = "design.viewport";
/// [`DesignRef`] → the design's comments, by number (X65 entry 8).
pub const DESIGN_COMMENTS: &str = "design.comments";
/// [`DesignCommentPut`] → the pins it changed: a new one numbered after the
/// highest, pin `n`'s comment (not sent any more when it changed), or the
/// pins sent now.
pub const DESIGN_COMMENT_PUT: &str = "design.comment.put";
/// [`DesignCommentRef`] → the pin, resolved.
pub const DESIGN_COMMENT_RESOLVE: &str = "design.comment.resolve";
/// [`DesignPageRef`] → [`DesignPageText`]: a design's page and its version,
/// for the visual editor (X65 entry 9), and its first parse error, for the
/// canvas's "did not load" bar (entry 13).
pub const DESIGN_PAGE: &str = "design.page";
/// [`DesignWritePage`] → [`DesignPageWritten`]: the page replaced with the
/// editor's text, only over `base_version`; else the error `stale`.
pub const DESIGN_WRITE_PAGE: &str = "design.write_page";
/// [`DesignRef`] → [`DesignKit`]: what the visual editor builds a design with
/// from its own design system, its tokens and the cards that hold snippets
/// (X65 entry 10).
pub const DESIGN_KIT: &str = "design.kit";
/// [`DesignRef`] → the design's snapshots, newest first:
/// [`crate::types::DesignSnapshot`]s (X65 entry 11).
pub const DESIGN_HISTORY: &str = "design.history";
/// [`DesignRef`] of a session design → [`DesignSystemUpdated`]: both
/// copies of its design system replaced by the system as it is now, its
/// anchor recorded, and the cards that changed (X65 entry 12).
pub const DESIGN_SYSTEM_UPDATE: &str = "design.system.update";
/// [`DesignCopy`] → [`crate::types::DesignCreated`]: a project design
/// copied into a new workspace design, whose agent starts (X65 entry 12). Takes an optional `mode`, the
/// agent's permission mode (the app's only; Accept edits without).
pub const DESIGN_COPY: &str = "design.copy";
/// [`DesignSnapshotRef`] → the **Restored snapshot** entry: snapshot `n`
/// made the design's `pages/` and `assets/`. Refused with `busy` while the
/// design's agent works.
pub const DESIGN_SNAPSHOT_RESTORE: &str = "design.snapshot.restore";
/// [`DesignOffer`] → `true` once the central host holds every object of
/// the offered tree: a member's snapshot of a design system or workspace
/// design it owns, sent before it names the tree in its record (X71).
/// Members' daemons only.
pub const DESIGN_OFFER: &str = "design.offer";
/// [`DesignFetch`] → [`DesignFetched`]: the objects of a tree a member's
/// copy needs, from the central host (X71). Members' daemons only.
pub const DESIGN_FETCH: &str = "design.fetch";
/// [`FolderOffer`] → `true` once the central host expects the offer's
/// pack: a member's synced folder (X142 6c), checked against the gate, the
/// workspace, its team files switch and the bundle's cap before any byte
/// of it arrives. Members' daemons only.
pub const FOLDER_OFFER: &str = "folder.offer";
/// [`FolderPut`] → `true`: the pack a [`FOLDER_OFFER`] declared, taken into
/// the central host's head (X142 6c). Members' daemons only.
pub const FOLDER_PUT: &str = "folder.put";
/// [`FolderFetch`] → [`FolderFetched`]: the central host's head of a
/// synced folder and the blobs the member lacks (X142 6c). Members'
/// daemons only.
pub const FOLDER_FETCH: &str = "folder.fetch";
/// [`FolderRef`] → [`FolderDays`]: the days the central host has a copy
/// of a synced folder for, each with its digest (X142 9a). Members'
/// daemons only.
pub const FOLDER_DAYS: &str = "folder.days";
/// [`FolderDayFetch`] → [`FolderFetched`]: one day's copy of a synced
/// folder on the central host, as a bundle (X142 9a). Members' daemons
/// only.
pub const FOLDER_DAY: &str = "folder.day";
/// [`DesignMove`] → `true`: this member becomes the owner of a design
/// system or workspace design it holds a copy of, so its agent runs here
/// (X71). Refused with `not_current` while the copy is older than the
/// owner's latest snapshot, and with `busy` while the owner's agent works,
/// unless `force`.
pub const DESIGN_MOVE: &str = "design.move";
/// Shares a workspace design with every workspace (X95): app only.
pub const DESIGN_SHARE: &str = "design.share";
/// Moves a shared design into one workspace (X95): app only.
pub const DESIGN_UNSHARE: &str = "design.unshare";
/// Makes a session design a workspace design of its session's workspace
/// and takes it out of the session (X104): app only. Its params are a
/// [`DesignRef`] naming the session; the answer is its slug there. Takes an optional `mode`, the
/// agent's permission mode (the app's only; Accept edits without).
pub const DESIGN_ADOPT: &str = "design.adopt";
/// [`DesignRef`] of a workspace design, plus an optional `mode` (as
/// `design.create`'s): starts its agent when none is running, told its pages
/// are written already when it has some; app only. The answer is the
/// design's [`DesignInfo`], its `agent` the one running.
pub const DESIGN_AGENT_START: &str = "design.agent.start";

// Artifacts (X114)
/// A workspace's artifacts, newest change first: [`ArtifactInfo`]s.
/// Params: [`ArtifactWorkspace`].
pub const ARTIFACT_LIST: &str = "artifact.list";
/// One artifact with a plan's text and versions: [`ArtifactText`].
/// Params: [`ArtifactRead`].
pub const ARTIFACT_READ: &str = "artifact.read";
/// The plans of a workspace whose name or latest text has the query:
/// [`ArtifactMatch`]es. Params: [`ArtifactSearch`]. Designs are searched
/// by the app, from the designs it lists.
pub const ARTIFACT_SEARCH: &str = "artifact.search";
/// Names a plan as the user does; `name: null` gives back its session's
/// name. App only. Params: [`ArtifactRename`].
pub const ARTIFACT_RENAME: &str = "artifact.rename";
/// Saves a plan's text edited by hand as a new version, and tells its
/// chat with its next message. App only. Params: [`ArtifactEdit`]; the
/// answer is the new version's number, or `null` when nothing changed.
pub const ARTIFACT_EDIT: &str = "artifact.edit";
/// Refers a session to an artifact, live and read only: its copy in the
/// session's reference folder, given to the session's agents. App only
/// (entry 7 lets an agent refer its own session). Params:
/// [`ArtifactAttach`]; the answer is `{folder, line}`, the line the
/// message sent with it carries. A chat with no session (a teammate's, a
/// design's) is referred to it by `chat`, in a reference folder of its own
/// that goes when the chat closes.
pub const ARTIFACT_ATTACH: &str = "artifact.attach";
/// Keeps `text` as a version of the plan `key` of a session, marked
/// `saved`: a plan its agent wrote (X129). The app may save for any
/// session; an agent's CLI only for its own, named by its terminal. Refused
/// for an archived session. Params: [`ArtifactSave`]; the answer is
/// `{id, version}`, `version` being `null` when the text was the latest.
pub const ARTIFACT_SAVE: &str = "artifact.save";
/// Copies an artifact into another workspace as that workspace's own: a
/// design with its pages, labels, brief, assets and comments, a plan with
/// its latest version. App only. Params: [`ArtifactTo`]; the answer is the
/// copy's id.
pub const ARTIFACT_COPY: &str = "artifact.copy";
/// Moves a workspace's own artifact into another workspace; the sessions
/// that refer to it follow it. A session's artifact can only be copied.
/// App only. Params: [`ArtifactTo`]; the answer is its id there.
pub const ARTIFACT_MOVE: &str = "artifact.move";
/// Every artifact this host's sessions refer to, each with those sessions:
/// `{id: [session]}`. Chats with no session are not listed.
pub const ARTIFACT_USED: &str = "artifact.used";

// Phones (X39)
/// Phone access, the Tailscale addresses and the paired phones: [`MobileStatus`].
pub const MOBILE_STATUS: &str = "mobile.status";
pub const MOBILE_SET_ENABLED: &str = "mobile.set_enabled";
/// A one-time pairing code and its link: [`MobilePairing`].
pub const MOBILE_PAIR_START: &str = "mobile.pair_start";
pub const MOBILE_PAIR_CANCEL: &str = "mobile.pair_cancel";
pub const MOBILE_REVOKE: &str = "mobile.revoke";
/// The SSH hosts a phone can reach through this daemon: [`MobileHost`]s.
pub const MOBILE_HOSTS: &str = "mobile.hosts";
/// A paired device removes itself (X57); only on its own tailnet connection.
pub const MOBILE_UNPAIR: &str = "mobile.unpair";
pub const EV_MOBILE_CHANGED: &str = "mobile.changed";
/// A phone paired with the current code: `{ device }`.
pub const EV_MOBILE_PAIRED: &str = "mobile.paired";
/// The current code stopped working without a pairing: `{ reason }`.
pub const EV_MOBILE_PAIR_ENDED: &str = "mobile.pair_ended";

// Workers and their central host (X41)
/// This Mac's link to its central host, without the token: [`LinkInfo`].
pub const LINK_GET: &str = "link.get";
/// [`LinkSet`] → [`LinkInfo`].
pub const LINK_SET: &str = "link.set";
/// Retries a link that waits for the user (`needs_update`, `error`).
pub const LINK_RETRY: &str = "link.retry";
/// Pairs this machine with a central host using its pairing code, and
/// makes it the central host (X61): [`LinkPair`] → [`LinkInfo`].
pub const LINK_PAIR: &str = "link.pair";
/// A worker introduces itself to its central host: [`WorkerRegister`].
pub const WORKER_REGISTER: &str = "worker.register";
/// A paired Mac's daemon asks its central host for a credential that is
/// only a worker link, to link with instead of its paired token:
/// [`WorkerCredential`] → [`WorkerCredentialGiven`].
pub const WORKER_CREDENTIAL: &str = "worker.credential";
/// The central host's linked workers: [`WorkerInfo`]s.
pub const WORKER_LIST: &str = "worker.list";
/// Sent by the central host to a worker, every 10 s.
pub const WORKER_PING: &str = "worker.ping";
/// A member tells its central host it is going to sleep, or is awake again
/// (X73): [`WorkerSleep`] → `true`. While it sleeps, the phone continues its
/// sessions on the central host without the 30 s wait. A central host from
/// before refuses it, and waits the 30 s as before.
pub const WORKER_SLEEP: &str = "worker.sleep";
/// A routing call between two members, through their central host (X89):
/// [`PeerCall`] → the other member's answer. A member sends `to`; the
/// central host passes it on with `from`, the sender's worker id.
pub const PEER_CALL: &str = "peer.call";
/// The members a member may route a command to through its central host,
/// with their load and slots (X89): [`WorkerStatus`]s.
pub const WORKER_PEERS: &str = "worker.peers";
/// A member's command found no free machine (X89): the central host starts
/// a cloud machine of the project when its overflow is on. [`CloudOverflow`].
pub const CLOUD_OVERFLOW: &str = "cloud.overflow";
/// `{run}`, from the central host to a member: the member that ran run
/// `run` for it through the central host went away (X89).
pub const EV_EXEC_LOST: &str = "exec.lost";
/// A member asks its central host whether it takes the member's heavy
/// commands now (X89): [`WorkerStatus`].
pub const WORKER_STATUS: &str = "worker.status";
/// Every member's worker settings, as this member holds them (X89):
/// [`WorkerSettingsEntry`]s.
pub const WORKER_SETTINGS: &str = "worker.settings";
/// Changes a member's worker settings (X89): [`WorkerSettingsSet`] →
/// `true`. Only an app or a paired desktop.
pub const WORKER_SETTINGS_SET: &str = "worker.settings.set";
/// `{}`, when another member approved a project's heavy commands (X89).
pub const EV_HEAVY_APPROVAL_CHANGED: &str = "heavy.approval_changed";
/// [`WorkerSettingsEntry`]s, when any member's settings change (X89).
pub const EV_WORKER_SETTINGS_CHANGED: &str = "worker.settings_changed";
/// [`LinkInfo`], on every change of the link's settings or state.
pub const EV_LINK_CHANGED: &str = "link.changed";
/// [`WorkerInfo`]s, when a worker registers or goes away.
pub const EV_WORKERS_CHANGED: &str = "workers.changed";
/// X68: a member and its central host exchange the account's changes.
/// Only a linked Mac's daemon calls it.
pub const ACCOUNT_SYNC: &str = "account.sync";
/// X68: the central host passes on account changes to its members.
pub const EV_ACCOUNT_CHANGED: &str = "account.changed";
/// X127: the central host tells its members which members it does not
/// reach now, [`MembersAway`], each time that changes and as a member
/// links.
pub const EV_MEMBERS_AWAY: &str = "members.away";
/// X68: which account this host shares: [`AccountInfo`].
pub const ACCOUNT_GET: &str = "account.get";
/// X68: [`AccountInfo`], when the account this host shares changes.
pub const EV_ACCOUNT_INFO: &str = "account.info";

// Live copies of sessions on the central host (X60)
/// [`SyncStart`] → [`Copy`]: keep a session on the central host in sync
/// with this Mac. Asked of this Mac's own daemon.
pub const SYNC_START: &str = "sync.start";
/// This Mac's [`Copy`]s.
pub const SYNC_LIST: &str = "sync.list";
/// [`CopyRef`]: a paused copy tries again.
pub const SYNC_RETRY: &str = "sync.retry";
/// Worker to central host: [`SyncOpen`] → [`SyncOpened`].
pub const SYNC_OPEN: &str = "sync.open";
/// Worker to central host: [`SyncFetch`] → [`SyncFetched`], the session's
/// files and commits as they are now.
pub const SYNC_FETCH: &str = "sync.fetch";
/// Central host to worker: [`SyncUpdate`] → [`SyncUpdated`].
pub const SYNC_UPDATE: &str = "sync.update";
/// Worker to central host: [`SyncOffer`] → [`SyncOffered`], the copy's
/// changes, which the central host reconciles with its own.
pub const SYNC_OFFER: &str = "sync.offer";
/// [`SyncResolve`] → [`Copy`]: one side's version of a differing path goes
/// to both. Asked of this Mac's own daemon.
pub const SYNC_RESOLVE: &str = "sync.resolve";
/// [`CopyRef`]: a diverged copy's branch moves to the central host's
/// commit, and this Mac's commits stay on `<branch>-this-mac`. Returns the
/// [`Copy`].
pub const SYNC_USE_CENTRAL_BRANCH: &str = "sync.use_central_branch";
/// [`CopyRef`]: stops keeping a copy in sync and removes it from this Mac,
/// saving what would be lost first. Returns [`SyncStopped`].
pub const SYNC_STOP: &str = "sync.stop";
/// [`CopyRef`], worker to central host: the worker no longer keeps the copy.
pub const SYNC_CLOSE: &str = "sync.close";
/// [`SyncClosing`], central host to worker: the session is going away.
pub const SYNC_CLOSING: &str = "sync.closing";
/// [`SyncRunSetup`] → [`Copy`]: approves the copy's setup command and runs
/// it. Refused with `setup_changed`, whose message is the current command,
/// when the copy's setup is no longer `command`. Only the Mac's app asks.
pub const SYNC_RUN_SETUP: &str = "sync.run_setup";
/// [`CopyRef`] → [`Copy`]: the copy's setup is not run.
pub const SYNC_SKIP_SETUP: &str = "sync.skip_setup";
/// [`SyncProject`] → [`ProjectSync`]: this Mac's choices for a project on
/// the central host.
pub const SYNC_PROJECT_GET: &str = "sync.project_get";
/// [`SyncProjectSet`] → [`ProjectSync`]: keep the project's new sessions on
/// the central host in sync with this Mac, or stop doing so.
pub const SYNC_PROJECT_SET: &str = "sync.project_set";
/// [`SyncStart`] → `true`: the session gets no copy, even when its project
/// keeps new sessions in sync; the composer's unticked checkbox.
pub const SYNC_DECLINE: &str = "sync.decline";
/// [`HeavyGet`] → [`HeavyInfo`]: a project's heavy commands and what the
/// user approved of them (X62).
pub const HEAVY_GET: &str = "heavy.get";
/// [`HeavySet`] → [`HeavyInfo`]: writes `[heavy]` in the project's
/// `.moonlet/config.toml`. Never approves.
pub const HEAVY_SET: &str = "heavy.set";
/// [`HeavyApprove`] → [`HeavyInfo`]: approves exactly these commands and
/// `env` names, as the config has them now. The Mac's app or a paired Mac.
pub const HEAVY_APPROVE: &str = "heavy.approve";
/// [`ExecRoute`] → [`ExecRouted`]: whether an agent's Bash call may run on
/// another machine (X62).
pub const EXEC_ROUTE: &str = "exec.route";
/// [`ExecRun`] → [`ExecRunStarted`]: runs a heavy command for `moonlet
/// exec` (X62). Its output follows as [`crate::Frame::RunOutput`] frames,
/// then [`EV_EXEC_EXITED`], on the same connection.
pub const EXEC_RUN: &str = "exec.run";
/// [`ExecCancel`] → `true`: stops a run this connection started.
pub const EXEC_CANCEL: &str = "exec.cancel";
/// [`ExecExited`]: a run of this connection ended.
pub const EV_EXEC_EXITED: &str = "exec.exited";
/// Central host to worker, [`ExecPrepare`] → [`ExecPrepared`]: the
/// worker's routing copy of a session, made if it has none (X62).
pub const EXEC_PREPARE: &str = "exec.prepare";
/// Central host to worker, [`ExecStart`] → `true`: runs a command in a
/// routing copy that is at the fence's tree and commit. Its output comes
/// back as `RunOutput` frames, then [`EXEC_DONE`].
pub const EXEC_START: &str = "exec.start";
/// Worker to central host, [`ExecDone`] → [`ExecBrought`]: a run ended;
/// its changes travel in a pack.
pub const EXEC_DONE: &str = "exec.done";
/// `{}` → [`ExecStatus`]: this machine as a worker, the routed commands
/// going on and why workers were skipped, for the Workers page (X62).
pub const EXEC_STATUS: &str = "exec.status";
/// `{}` → [`CloudInfo`]: the central host's cloud workers settings, with
/// no secret in them (X63).
pub const CLOUD_GET: &str = "cloud.get";
/// [`CloudSet`] → [`CloudInfo`]: changes the settings; the app or a paired
/// desktop only.
pub const CLOUD_SET: &str = "cloud.set";
/// [`CloudTypes`] → `[MachineType]`: a provider's machine types at a location.
pub const CLOUD_TYPES: &str = "cloud.types";
/// [`CloudProvider`] → `[Location]`: where a provider makes machines.
pub const CLOUD_LOCATIONS: &str = "cloud.locations";
/// [`CloudProvider`] → `[Image]`: the images a provider makes machines from.
pub const CLOUD_IMAGES: &str = "cloud.images";
/// `{}` → [`CloudMachines`]: the central host's cloud machines, those
/// removed in the last hour and the month's usage.
pub const CLOUD_MACHINES: &str = "cloud.machines";
/// [`CloudUp`] → [`CloudMachine`]: starts a machine for a project.
pub const CLOUD_UP: &str = "cloud.up";
/// [`CloudDown`] → `true`: removes a machine once its commands end.
pub const CLOUD_DOWN: &str = "cloud.down";
/// `{}` → `true` once the OAuth client made a test key and revoked it; the
/// error says why it could not. App or paired desktop only.
pub const CLOUD_CHECK: &str = "cloud.check";
/// [`CloudMachines`]: a machine changed.
pub const EV_CLOUD_CHANGED: &str = "cloud.changed";
/// [`LinkJoin`] → [`LinkInfo`]: a cloud machine pairs with its central host
/// with a join code and takes heavy commands (`moonletd join`).
pub const LINK_JOIN: &str = "link.join";
/// Worker → central host, [`WorkerStep`]: a startup step of a cloud machine.
pub const WORKER_STEP: &str = "worker.step";
/// Central host → worker, `{}`: the machine is being removed; it leaves the
/// tailnet.
pub const WORKER_RETIRE: &str = "worker.retire";
/// [`ExecSetups`] → `[ExecSetup]`: this Mac's routing copies whose setup
/// waits for the user's approval, for an app that starts after it was
/// asked (X62). With `all`, also those whose setup failed here, and the
/// setups waiting or failed on the account's other members (X60).
pub const EXEC_SETUPS: &str = "exec.setups";
/// [`ExecSetup`]: a routing copy's setup waits for the user's approval.
pub const EV_EXEC_SETUP: &str = "exec.setup";
/// `{}`: what `exec.setups {all: true}` lists changed, on another member
/// or by a setup that failed here (X60).
pub const EV_EXEC_SETUPS_CHANGED: &str = "exec.setups_changed";
/// [`ExecAnswerSetup`] → `true`: the app's answer to a setup another
/// member of the account waits for, or that failed there (X60).
pub const EXEC_ANSWER_SETUP: &str = "exec.answer_setup";
/// [`BrowserOpen`] → `true`: `moonlet-open` hands a URL to its daemon (X75).
pub const BROWSER_OPEN: &str = "browser.open";
/// [`BrowserShow`]: a URL to open, for the app or the phone (X75). Also
/// the central host's request to the member whose app opens it.
pub const EV_BROWSER_SHOW: &str = "browser.show";
/// [`BrowserRoute`] → `true`: a member asks its central host to open a URL
/// where the user is (X75).
pub const BROWSER_ROUTE: &str = "browser.route";
/// `{}` → `[BrowserShow]`: the URLs that came for this Mac's app while it
/// was not connected, each handed over once (X75). Only the app asks.
pub const BROWSER_PENDING: &str = "browser.pending";
/// `{}` → `true`: the user is active in this app or phone (X75). A member
/// passes its app's on to its central host at most every 30 s.
pub const PRESENCE_ACTIVE: &str = "presence.active";
/// [`TunnelOpen`] → [`TunnelAnswer`]: a request the browser made to a Mac's
/// forwarded port, for the member whose command waits on that port (X75).
pub const TUNNEL_OPEN: &str = "tunnel.open";
/// [`BrowserRetry`] → `true`: the app tries a forward whose port was taken
/// again (X75).
pub const BROWSER_RETRY: &str = "browser.retry";
/// `{}` → `[SignIn]`: the account's sign-ins, in order (X75).
pub const SIGNINS_LIST: &str = "signins.list";
/// [`SignInsSet`] → `true`: the account's sign-ins; this Mac's app only.
pub const SIGNINS_SET: &str = "signins.set";
/// [`SignInApprove`] → `true`: this member may run the entry's commands,
/// exactly as the app showed them; this Mac's app only.
pub const SIGNINS_APPROVE: &str = "signins.approve";
/// [`SignInRef`] → `[SignInState]`: whether each member is signed in;
/// this Mac's app only.
pub const SIGNINS_CHECK: &str = "signins.check";
/// [`SignInsRun`] → `true`: signs in on each named member, one after the
/// other, in a terminal there; this Mac's app only.
pub const SIGNINS_RUN: &str = "signins.run";
/// [`SignInsHere`] → `[SignInState]`: between members, through the central
/// host: checks or signs in on a member, with that member's own entry.
pub const SIGNINS_HERE: &str = "signins.here";
/// [`SignInRunning`]: a sign-in runs in a terminal, for this Mac's app to
/// show (X75): one of this member's, or another member's that this Mac's
/// Sign in on every member started; and how the latter ended.
pub const EV_SIGNIN_RUNNING: &str = "signins.running";
/// [`SignInAttach`] → `terminal.attach`'s reply, under a relay id: on the
/// central host, the Mac that started a sign-in on another member follows
/// its terminal through the central host (X75), as `session.attach` does a
/// session's. No other client may.
pub const SIGNINS_ATTACH: &str = "signins.attach";
/// [`JobList`] → `[Job]`: a session's jobs, newest first (X62).
pub const JOB_LIST: &str = "job.list";
/// [`JobOutputGet`] → [`JobOutput`]: a job's stored output from a byte.
pub const JOB_OUTPUT: &str = "job.output";
/// [`JobRef`] → `true`: stops a running job; the agent gets exit 143.
pub const JOB_STOP: &str = "job.stop";
/// [`JobList`] → the number stopped: every running job of a session.
pub const JOB_STOP_ALL: &str = "job.stop_all";
/// [`JobRef`] → `true`: a job waiting for a cloud machine runs on the
/// central host now (X63); `not_waiting` otherwise.
pub const JOB_RUN_HERE: &str = "job.run_here";
/// A waiting job goes to this host (X144).
pub const JOB_RUN_ON: &str = "job.run_on";
/// The host a session's heavy commands go to first (X144).
pub const SESSION_SET_HEAVY_HOST: &str = "session.set_heavy_host";
/// [`JobList`] → `[JobStayed]`: lines with a heavy command that ran on the
/// session's host instead of through moonlet, newest first, and why (X62).
pub const JOB_STAYED: &str = "job.stayed";
/// [`JobStayed`]: a line with a heavy command stayed on the session's host.
pub const EV_JOB_STAYED: &str = "job.stayed";
/// [`Job`]: a job changed.
pub const EV_JOB_CHANGED: &str = "job.changed";
/// [`JobOutputEvent`]: a running job's new output.
pub const EV_JOB_OUTPUT: &str = "job.output";
/// A [`CopyChanged`], on every change of a copy's state.
pub const EV_SYNC_CHANGED: &str = "sync.changed";
/// `{workspace, system, design, paths}`: files changed in a design system,
/// in a workspace design (`design`, X65), or in a workspace's other design
/// files (both `null`) (X64).
pub const EV_DESIGN_CHANGED: &str = "design.changed";
/// `{id}`: an artifact changed: a plan's new version, answer or name (X114).
pub const EV_ARTIFACT_CHANGED: &str = "artifact.changed";
/// [`DesignRender`]: render a card, sent only to the connection of the app
/// that said [`DESIGN_RENDER_READY`] (X64).
pub const EV_DESIGN_RENDER: &str = "design.render";
/// [`DesignOpened`]: show this design (X65); from an agent's `design new`, a
/// toast that leaves the focus where it is.
pub const EV_DESIGN_OPEN: &str = "design.open";

// Events
pub const EV_TERMINAL_CREATED: &str = "terminal.created";
pub const EV_TERMINAL_UPDATED: &str = "terminal.updated";
pub const EV_TERMINAL_EXITED: &str = "terminal.exited";
pub const EV_TERMINAL_REMOVED: &str = "terminal.removed";
/// A [`ReadRequest`] waits for the user (X31).
pub const EV_TERMINAL_READ_REQUEST: &str = "terminal.read_request";
/// A read request was answered, withdrawn or timed out: [`ReadDone`].
pub const EV_TERMINAL_READ_DONE: &str = "terminal.read_done";
/// A session's standing permission to read changed: [`ReadGrant`].
pub const EV_TERMINAL_READ_GRANT: &str = "terminal.read_grant";
/// Sent to one client whose output queue overflowed: it was detached from
/// the terminal and must attach again for a fresh snapshot.
pub const EV_TERMINAL_RESYNC: &str = "terminal.resync";
pub const EV_AGENT_ATTENTION: &str = "agent.attention";
pub const EV_PROJECTS_CHANGED: &str = "projects.changed";
pub const EV_SESSIONS_CHANGED: &str = "sessions.changed";
/// A teammate was hired, changed or let go (X127).
pub const EV_TEAM_CHANGED: &str = "team.changed";
/// `{workspace, id}`: a channel was made or changed (X145).
pub const EV_CHANNEL_CHANGED: &str = "channel.changed";
/// `{post}`: a post was added to a channel, or answered or decided; a
/// client replaces the post with the same id (X145).
pub const EV_CHANNEL_POST: &str = "channel.post";
pub const EV_WORKSPACES_CHANGED: &str = "workspaces.changed";
pub const EV_SECTIONS_CHANGED: &str = "sections.changed";
pub const EV_PROFILES_CHANGED: &str = "profiles.changed";
/// A host's Git settings after a change: the whole `GitSettings` (X55).
pub const EV_GIT_SETTINGS_CHANGED: &str = "git.settings_changed";
/// A host's Claude settings after a change: the whole `ClaudeSettings` (X103).
pub const EV_CLAUDE_SETTINGS_CHANGED: &str = "claude.settings_changed";
/// The account's defaults for a new Claude session after a change, made
/// here or on another member: the whole `ClaudeDefaults` (X122).
pub const EV_CLAUDE_DEFAULTS_CHANGED: &str = "claude.defaults_changed";
/// A host's power settings after a change: the whole `PowerSettings` (X73).
pub const EV_POWER_SETTINGS_CHANGED: &str = "power.settings_changed";
/// A project's base branch was fast-forwarded by `git.pull_base`, by any
/// client: [`BasePulled`](crate::types::BasePulled) (X13). Another host's
/// pull reaches this host's app only through it.
pub const EV_GIT_BASE_PULLED: &str = "git.base_pulled";
/// A workspace's board snapshot after a change: [`WorkspaceSnapshot`] (X76).
pub const EV_TASKS_CHANGED: &str = "tasks.changed";
/// A phone's request for the app to answer: [`TasksRequestEvent`] (X76).
pub const EV_TASKS_REQUEST: &str = "tasks.request";
/// The moonlet app opened or closed on this daemon: [`TasksApp`] (X76).
pub const EV_TASKS_APP: &str = "tasks.app";
/// A line `claude update` printed (X36).
pub const EV_CLAUDE_UPDATE_OUTPUT: &str = "claude.update_output";
/// How a `claude update` ended, for every window (X36).
pub const EV_CLAUDE_UPDATE_DONE: &str = "claude.update_done";
/// How far a clone is: a `CloneProgress` (X59).
pub const EV_REPO_CLONE_PROGRESS: &str = "repo.clone_progress";
/// How a clone ended: a `CloneDone` (X59).
pub const EV_REPO_CLONE_DONE: &str = "repo.clone_done";
pub const EV_FS_CHANGED: &str = "fs.changed";

/// `daemon.update` (X69): the release to install.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DaemonUpdate {
    pub version: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TerminalCreate {
    pub cwd: String,
    /// argv; empty means the user's login shell.
    #[serde(default)]
    pub command: Vec<String>,
    #[serde(default)]
    pub env: BTreeMap<String, String>,
    #[serde(default = "default_cols")]
    pub cols: u16,
    #[serde(default = "default_rows")]
    pub rows: u16,
    #[serde(default)]
    pub kind: TerminalKind,
    #[serde(default)]
    pub title: Option<String>,
    #[serde(default, alias = "workspace_id")]
    pub session_id: Option<String>,
    #[serde(default)]
    pub agent: Option<String>,
    /// Run `agent` headless with the structured view (X6) instead of its TUI.
    #[serde(default)]
    pub chat: bool,
    /// Start a shell with its own prompt instead of Blocks mode (T7).
    #[serde(default)]
    pub classic: bool,
    /// Model and effort for a structured agent.
    #[serde(default)]
    pub model: Option<String>,
    #[serde(default)]
    pub effort: Option<String>,
    /// Claude permission mode (X7).
    #[serde(default)]
    pub mode: Option<String>,
    /// Extra directories a structured agent may work in (X29).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub add_dirs: Vec<String>,
}

impl Default for TerminalCreate {
    fn default() -> Self {
        Self {
            cwd: String::new(),
            command: Vec::new(),
            env: BTreeMap::new(),
            cols: default_cols(),
            rows: default_rows(),
            kind: TerminalKind::default(),
            title: None,
            session_id: None,
            agent: None,
            chat: false,
            classic: false,
            model: None,
            effort: None,
            mode: None,
            add_dirs: Vec::new(),
        }
    }
}

fn default_cols() -> u16 {
    80
}
fn default_rows() -> u16 {
    24
}

/// Params of `chat.state`. With `last_reply`, the items are only the agent's
/// last reply (the last item of kind `assistant`), if it has one: the
/// earlier items are left out.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ChatStateAsk {
    pub id: TerminalId,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub last_reply: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TerminalRef {
    pub id: TerminalId,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TerminalAttach {
    pub id: TerminalId,
    #[serde(default)]
    pub cols: Option<u16>,
    #[serde(default)]
    pub rows: Option<u16>,
}

/// Reply to `session.attach`. `snapshot` is an escape-sequence stream that
/// redraws scrollback, screen, cursor and modes on a freshly reset terminal.
/// Live output frames for the session follow the response on the same
/// connection, with nothing lost or duplicated in between.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AttachResult {
    pub info: crate::types::TerminalInfo,
    pub snapshot: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TerminalResize {
    pub id: TerminalId,
    pub cols: u16,
    pub rows: u16,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TerminalKill {
    pub id: TerminalId,
    /// When true the session record is removed after the process exits.
    #[serde(default)]
    pub remove: bool,
}

/// Text input over JSON, for scripts and the CLI (`moonlet pane run`).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TerminalWrite {
    pub id: TerminalId,
    pub data: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TerminalSearch {
    pub id: TerminalId,
    pub query: String,
    #[serde(default)]
    pub regex: bool,
    #[serde(default)]
    pub case_sensitive: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SearchHit {
    /// Line index counted from the oldest scrollback line.
    pub line: usize,
    pub text: String,
}

/// `terminal.read` (X31). `caller` is the reading terminal; the daemon
/// takes its session from it.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TerminalRead {
    pub caller: TerminalId,
    pub id: TerminalId,
    #[serde(default)]
    pub lines: Option<usize>,
}

/// What `terminal.read` returns: the text the user allowed.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ReadResult {
    pub terminal: TerminalId,
    pub title: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub command: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub exit: Option<i32>,
    pub running: bool,
    /// Earlier output was left out.
    pub truncated: bool,
    /// Lines of output in `text`, without the `$ <command>` line or a note
    /// about omitted lines.
    #[serde(default)]
    pub lines: usize,
    pub text: String,
}

/// A read waiting for the user's answer; the `text` is exactly what the
/// agent gets on Allow.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ReadRequest {
    pub request_id: u64,
    pub session_id: String,
    pub caller: TerminalId,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub agent: Option<String>,
    pub terminal_id: TerminalId,
    pub title: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub command: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub exit: Option<i32>,
    pub lines: usize,
    pub text: String,
    /// When the agent asked (ms), for "waiting 2m" (X40).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub asked_at: Option<u64>,
}

/// Whether an app is connected to answer the phone's task requests (X76).
#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
pub struct TasksApp {
    pub open: bool,
}

/// `tasks.snapshot`'s params (X76): one workspace's, or every one.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct TasksSnapshotQuery {
    #[serde(default)]
    pub workspace: Option<String>,
}

/// A workspace's board snapshot (X76). The daemon keeps it whole and never
/// reads it: its shape is the apps' (`TaskSnapshot` in the desktop's lib).
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct WorkspaceSnapshot {
    pub workspace: String,
    pub snapshot: serde_json::Value,
}

/// `tasks.set_snapshot` (X76).
pub type TasksSetSnapshot = WorkspaceSnapshot;

/// `tasks.request` (X76): what a phone asks the app to do in a workspace.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TasksRequest {
    pub workspace: String,
    pub action: serde_json::Value,
}

/// The `tasks.request` event an app answers (X76).
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct TasksRequestEvent {
    pub request_id: u64,
    pub workspace: String,
    pub action: serde_json::Value,
}

/// `tasks.answer` (X76): the app's result, or why it refused.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TasksAnswer {
    pub request_id: u64,
    pub ok: bool,
    #[serde(default)]
    pub result: Option<serde_json::Value>,
    #[serde(default)]
    pub error: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ReadAnswer {
    pub request_id: u64,
    pub allow: bool,
    /// Allow every later read in the session without asking.
    #[serde(default)]
    pub remember: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ReadDone {
    pub request_id: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ReadGrantClear {
    pub session_id: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ReadGrant {
    pub session_id: String,
    pub granted: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AgentReport {
    pub terminal: TerminalId,
    pub state: AgentState,
    #[serde(default)]
    pub message: Option<String>,
    #[serde(default = "default_source")]
    pub source: StateSource,
    #[serde(default)]
    pub agent: Option<String>,
}

fn default_source() -> StateSource {
    StateSource::Hook
}

/// Emitted when a session needs the user (blocked, done or error).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Attention {
    pub terminal: TerminalId,
    #[serde(alias = "workspace_id")]
    pub session_id: Option<String>,
    pub state: AgentState,
    pub title: String,
    pub message: Option<String>,
    /// From a design system's sync agent (X64), which the app notifies for
    /// in Design mode, never as a session's agent, or a design's agent, which
    /// notifies like a session's (X65).
    #[serde(default, skip_serializing_if = "Option::is_none", deserialize_with = "crate::types::design_tag")]
    pub design: Option<crate::types::DesignAgent>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ProjectAdd {
    pub path: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct IdRef {
    pub id: String,
}

/// A project's copied files (X74): files git ignores that moonlet copies
/// between members.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct CopiedFiles {
    /// `.gitignore` lines, relative to the worktree's root.
    pub patterns: Vec<String>,
    /// Whether they also go to cloud machines.
    pub cloud: bool,
    /// Whether `patterns` is the default, none having been set.
    pub default: bool,
}

/// `project.copied_files.set` params.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct CopiedFilesSet {
    pub id: String,
    pub patterns: Vec<String>,
    #[serde(default)]
    pub cloud: bool,
}

/// Writes a project's `.moonlet/config.toml` (X8).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ProjectSetConfig {
    pub id: String,
    /// The `version` from `project.config_file`; a mismatch means the file
    /// changed on disk since, and nothing is written.
    pub version: String,
    pub config: ProjectConfig,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SessionCreate {
    pub project_id: String,
    /// Display name; derived from the prompt's first line when absent.
    #[serde(default)]
    pub name: Option<String>,
    /// New branch name; derived from `name` when absent.
    #[serde(default)]
    pub branch: Option<String>,
    /// Start point: a branch, tag or commit. Defaults to the repo base branch.
    #[serde(default)]
    pub from: Option<String>,
    /// Use an existing branch instead of creating one.
    #[serde(default)]
    pub existing_branch: bool,
    #[serde(default)]
    pub agent: Option<String>,
    /// First prompt passed to the agent.
    #[serde(default)]
    pub prompt: Option<String>,
    /// Images sent to a chat agent with the first message, after its text
    /// (X40 Attach images). A session with images and no prompt still
    /// gets them as its first message.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub images: Vec<crate::types::ChatImage>,
    /// Model alias for the agent (e.g. `sonnet`, `opus`).
    #[serde(default)]
    pub model: Option<String>,
    /// Effort level (`low` … `max`).
    #[serde(default)]
    pub effort: Option<String>,
    /// Claude permission mode (X7).
    #[serde(default)]
    pub mode: Option<String>,
    /// Start from this pull request's branch.
    #[serde(default)]
    pub pr: Option<u64>,
    /// Run the agent in its own terminal UI instead of the structured view
    /// (Claude Code and Codex default to the structured view, X6).
    #[serde(default)]
    pub tui: bool,
    /// Send its heavy commands to the project's cloud machine first (X63).
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub cloud: bool,
    /// The terminal of the agent asking for this session (X22). The new
    /// session records that terminal's session as its parent and starts in a
    /// permission mode no more permissive than the parent's.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub spawned_by: Option<TerminalId>,
    /// Extra directories the agent may work in from the start (X29).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub add_dirs: Vec<String>,
    /// The workspace to create the session in (X32). Absent: the spawning
    /// agent's workspace, else the first workspace holding the project.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub workspace_id: Option<String>,
    /// The tracker issue the session starts from (X46).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub task: Option<crate::types::TaskRef>,
    /// Adopt this existing work tree of the project, and its branch,
    /// instead of making a new one (X46).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub worktree: Option<String>,
    /// A workspace design to build (X65 Build it): copied into the new
    /// worktree as a session design before the agent starts.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub design: Option<SessionDesignPick>,
    #[serde(default = "default_cols")]
    pub cols: u16,
    #[serde(default = "default_rows")]
    pub rows: u16,
}

/// The workspace design a new session builds, and its pages kept (X65).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SessionDesignPick {
    pub workspace: String,
    pub slug: String,
    /// Its pages to copy (`index` for `pages/index.html`).
    pub pages: Vec<String>,
}

impl SessionCreate {
    /// A request for `project_id` with every option at its default.
    pub fn new(project_id: impl Into<String>) -> Self {
        Self {
            project_id: project_id.into(),
            name: None,
            branch: None,
            from: None,
            existing_branch: false,
            agent: None,
            prompt: None,
            images: Vec::new(),
            model: None,
            effort: None,
            mode: None,
            pr: None,
            tui: false,
            cloud: false,
            spawned_by: None,
            add_dirs: Vec::new(),
            workspace_id: None,
            task: None,
            worktree: None,
            design: None,
            cols: default_cols(),
            rows: default_rows(),
        }
    }
}

/// `session.open`, member → central host (X72): opens the copy of one of
/// the member's sessions, cloning its project there when needed.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SessionOpen {
    pub session: String,
    /// The session's worktree on the member: the copy takes the same path
    /// when X60's rule allows.
    pub path: String,
    /// The project's name on the member, for the copy's folder.
    pub project: String,
    /// The project's origin URL, without credentials, to clone it from.
    #[serde(default)]
    pub origin_url: Option<String>,
}

/// `session.open`'s reply: the commits the copy's repository has, which a
/// pack sent to it leaves out.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SessionOpened {
    pub have: Vec<String>,
}

/// `session.offer`, member → central host (X72): the session's files as a
/// tree, its commit and branch, with the objects the copy lacks.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SessionOffer {
    pub session: String,
    pub tree: String,
    pub head: String,
    pub branch: String,
    #[serde(default)]
    pub pack: Option<u32>,
}

/// `session.offer`'s reply: what the copy holds now.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SessionOffered {
    pub tree: String,
    pub head: String,
}

/// `session.chat`, member → central host (X72): one chat of a session, as
/// the app shows it. Sent when it changes.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SessionChat {
    pub session: String,
    pub terminal: crate::TerminalId,
    /// None when only `live` is news.
    #[serde(default)]
    pub state: Option<crate::types::ChatState>,
    /// The session's chats that are still open: the central host forgets
    /// the others.
    #[serde(default)]
    pub live: Option<Vec<crate::TerminalId>>,
}

/// `session.chat_pack`, member → central host (X72): a chat too long for
/// `session.chat`, whose state goes as a pack transfer.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SessionChatPack {
    pub session: String,
    pub terminal: crate::TerminalId,
    /// The pack with the chat's [`crate::types::ChatState`] as JSON. None
    /// only asks whether the central host takes this session's chats so: one
    /// from before would keep a pack nobody claims in memory.
    #[serde(default)]
    pub pack: Option<u32>,
}

/// `session.transcript`, member → central host (X72): bytes added to one
/// of the agent's transcript files, from byte `from`, carried as a pack
/// transfer. `file` is relative to Claude Code's project folder.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SessionTranscript {
    pub session: String,
    /// The agent's conversation id, a UUID.
    pub agent_session: String,
    pub file: String,
    pub from: u64,
    pub pack: u32,
}

/// `session.transcript`'s reply: how many bytes of the file the central
/// host holds. When it is not `from` plus what was sent, nothing was
/// written, and the member goes on from there.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SessionTranscribed {
    pub len: u64,
}

/// A point where a copy's files and transcript agree (X72): the files are
/// `tree` at commit `head`, and the transcript's first `len` bytes are
/// whole up to there. The central host continues a session from here
/// (X73).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SessionCheckpoint {
    pub session: String,
    pub terminal: crate::TerminalId,
    pub agent_session: String,
    pub tree: String,
    pub head: String,
    pub len: u64,
    /// When the member took it (ms).
    #[serde(default)]
    pub at: u64,
}

/// `session.copy {session}`: what the central host holds of a session
/// another member owns (X72).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SessionCopyReq {
    pub session: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SessionCopyInfo {
    /// The copy's worktree; empty until made.
    pub path: String,
    pub tree: String,
    pub head: String,
    pub chats: Vec<SessionCopyChat>,
    /// The latest checkpoint the central host holds in full, of any chat.
    pub checkpoint: Option<SessionCheckpoint>,
    /// The latest of each chat.
    #[serde(default)]
    pub checkpoints: Vec<SessionCheckpoint>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SessionCopyChat {
    pub terminal: crate::TerminalId,
    pub state: crate::types::ChatState,
}

/// `session.forward {session, method, params}` (X72): `method` with
/// `params`, for session `session`, on the member that owns it.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SessionForward {
    pub session: String,
    pub method: String,
    #[serde(default)]
    pub params: serde_json::Value,
    /// Set by the central host, never taken from its client: the request
    /// came from a paired phone, by its device id there (empty for a phone
    /// another Mac routes to it over SSH). The owner then gives it a
    /// phone's rules (X40, X72). A central host from before never sets it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub phone: Option<String>,
}

/// `session.event`, member → central host (X72): one of its session's
/// events, for the central host's clients.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SessionEvent {
    pub session: String,
    pub event: crate::Message,
}

/// `session.attach {session, terminal, cols?, rows?}` (X72). The reply is
/// `terminal.attach`'s, with the terminal under a relay id of the central
/// host's: its output comes as `Frame::Output` of that id, and input sent
/// to it reaches the terminal on its member.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SessionAttach {
    pub session: String,
    pub terminal: TerminalId,
    #[serde(default)]
    pub cols: Option<u16>,
    #[serde(default)]
    pub rows: Option<u16>,
}

/// `session.relay` (X72): `attach` to `terminal` of `session` as relay
/// `relay`, or `detach` relay `relay`. With `signin`, `terminal` is one of
/// the member's running sign-ins instead, and `session` is empty (X75).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SessionRelay {
    pub op: String,
    #[serde(default)]
    pub session: String,
    #[serde(default)]
    pub terminal: TerminalId,
    pub relay: TerminalId,
    #[serde(default)]
    pub cols: Option<u16>,
    #[serde(default)]
    pub rows: Option<u16>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub signin: bool,
}

/// `session.detach {relay}` (X72).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SessionDetach {
    pub relay: TerminalId,
}

/// `session.continue_here {session}` (X73).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SessionContinueHere {
    pub session: String,
}

/// `session.give_back {session, epoch}`, member → central host (X73): the
/// session the central host gave this member at ownership number `epoch`
/// goes on there again, as it was, because the member could not take it in.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SessionGiveBack {
    pub session: String,
    pub epoch: u64,
}

/// `session.take {session, epoch, now}`, member → central host (X73): at
/// ownership number `epoch`. Without `now`, a running turn answers `busy`.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SessionTake {
    pub session: String,
    pub epoch: u64,
    #[serde(default)]
    pub now: bool,
    /// Keep it on the member that takes it (Move to…).
    #[serde(default)]
    pub pin: bool,
    /// Taken while the central host was offline (Take over anyway): kept
    /// only if `epoch` is still the session's. The central host takes it so
    /// only from a member cut off from it since the session became its own;
    /// from any other, it is an ordinary take.
    #[serde(default)]
    pub forced: bool,
    /// The member brings back a session the central host took for its
    /// sleep (X73): only while it is idle there and nobody typed into it
    /// since; otherwise `busy` or `used`.
    #[serde(default)]
    pub returning: bool,
    /// The member can fetch the chats one by one (`session.chat_fetch`)
    /// when together they are too long for the reply. False from a member
    /// from before.
    #[serde(default)]
    pub chats_apart: bool,
}

/// `session.take`'s reply: the new ownership number, the session's chats
/// as they were, and its transcript files to fetch.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SessionTaken {
    pub epoch: u64,
    pub chats: Vec<SessionCopyChat>,
    pub transcripts: Vec<String>,
    /// The session's chats, in their order, when together they are too long
    /// for this reply: `chats` is then empty, and each is fetched with
    /// `session.chat_fetch`.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub apart: Vec<TerminalId>,
}

/// `session.chat_fetch {session, terminal}` → `{pack}` (X73): one chat of a
/// session the central host just gave the member, its state as JSON.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SessionChatFetch {
    pub session: String,
    pub terminal: TerminalId,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SessionChatFetched {
    pub pack: u32,
}

/// `session.transcript_fetch {session, file}` → `{pack}` (X73).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SessionTranscriptFetch {
    pub session: String,
    pub file: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SessionTranscriptFetched {
    #[serde(default)]
    pub pack: Option<u32>,
}

/// `session.bring {session, now, message?, terminal?, images}`, app → its
/// own daemon (X73). The message goes, with its images, to the chat that
/// goes on from `terminal`, the chat it was typed in where the session ran.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SessionBring {
    pub session: String,
    #[serde(default)]
    pub now: bool,
    #[serde(default)]
    pub message: Option<String>,
    #[serde(default)]
    pub terminal: Option<TerminalId>,
    #[serde(default)]
    pub images: Vec<crate::types::ChatImage>,
}

/// `session.bring`'s answer: the session, now this Mac's, and the branch
/// this Mac's own commits went on when each side had commits the other
/// lacked (X73), for the user to merge.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SessionBrought {
    #[serde(flatten)]
    pub session: crate::types::Session,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub kept_on: Option<String>,
}

/// `session.yield {sessions, epochs}`, member → central host (X73): the
/// member is going to sleep. Answers the sessions the central host took.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SessionYield {
    pub sessions: Vec<String>,
    /// The ownership number each session had as the member handed it
    /// over: the central host takes it only at that number. Beside the ids
    /// rather than in them, so a central host from before reads them as
    /// before; none from a member from before, which it takes as before.
    #[serde(default, skip_serializing_if = "std::collections::BTreeMap::is_empty")]
    pub epochs: std::collections::BTreeMap<String, u64>,
    /// Why, by name: `moved` (Move to…), else going to sleep. The central
    /// host words the note itself.
    #[serde(default)]
    pub why: Option<String>,
    /// Keep them on the central host (Move to…).
    #[serde(default)]
    pub pin: bool,
}

/// `power.simulate {event}`: `sleep` or `wake` (tests only).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PowerSimulate {
    pub event: String,
}

/// `session.move {session, to, now}` (X73): `to` is a member's worker id.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SessionMove {
    pub session: String,
    pub to: String,
    #[serde(default)]
    pub now: bool,
}

/// `browser.open`: a URL from a terminal or agent of this daemon (X75).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct BrowserOpen {
    pub url: String,
    /// The session of the terminal or agent that asked.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub session: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub terminal: Option<crate::TerminalId>,
}

/// `browser.show`: a URL for the app or the phone to open (X75): who asked,
/// and the localhost port forwarded for its sign-in to come back, if any.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct BrowserShow {
    pub url: String,
    /// The member that asked, by name.
    pub from: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub session: Option<String>,
    /// The session's name, for the toast.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub session_name: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub forward: Option<u16>,
    /// The secret the asking member made for the forward's callback: only
    /// the Mac it is shown on passes it in `tunnel.open`. Never sent to an
    /// app or a phone.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub forward_key: Option<String>,
    /// `phone` when it is for the phone, which the user used last; the
    /// app leaves it alone then.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub to: Option<String>,
    /// The phone's device, for `to: phone`: only that phone hears it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub device: Option<String>,
    /// The user was not active anywhere lately: the URL waits with
    /// **Open** instead of opening by itself.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub waiting: bool,
    /// The member that asked, by worker id, for the forward.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub member: Option<String>,
    /// The forward's port is taken on this Mac: the URL waits for Retry.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub port_taken: bool,
    /// The one-time code the command printed before opening the page, as
    /// `gh auth login --web` does.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub code: Option<String>,
}

/// `signins.set` params.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SignInsSet {
    pub entries: Vec<crate::types::SignIn>,
}

/// Names a sign-in by its id.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SignInRef {
    pub entry: String,
}

/// `signins.approve` params: the commands as the user saw them. They must
/// still be the entry's, or nothing is approved (`changed`).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SignInApprove {
    pub entry: String,
    pub login: String,
    pub check: String,
}

/// `signins.run` params: the members to sign in on, by worker id.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SignInsRun {
    pub entry: String,
    pub members: Vec<String>,
}

/// `signins.here` params: `check` on every member but the one asking, or
/// on `member`; `run` on `member`. `start` on `member` answers
/// [`SignInStarted`] at once; `wait` for its `terminal` answers
/// [`SignInEnded`] once the sign-in ends. Only the member that started a
/// sign-in waits for it.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SignInsHere {
    pub op: String,
    pub entry: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub member: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub terminal: Option<crate::TerminalId>,
}

/// `signins.here start`'s answer: the sign-in's terminal on its member.
/// `relayed`: followed through the central host's relay
/// (`signins.attach`); otherwise it is a terminal of the central host's
/// own.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SignInStarted {
    pub terminal: crate::TerminalId,
    #[serde(default)]
    pub relayed: bool,
}

/// `signins.here wait`'s answer: how the sign-in's command ended; none
/// when its terminal is gone.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SignInEnded {
    #[serde(default)]
    pub exit: Option<crate::types::ExitInfo>,
}

/// `signins.running`: the terminal a sign-in runs in, and its name. For
/// another member's sign-in, that member, by worker id and name, whether
/// its terminal is followed through the central host's relay (see
/// [`SignInStarted`]), and, in a second event once it ended, its `exit`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SignInRunning {
    pub terminal: crate::TerminalId,
    pub name: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub member: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub member_name: Option<String>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub relayed: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub exit: Option<crate::types::ExitInfo>,
}

/// `signins.attach {member, terminal, cols?, rows?}` (X75).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SignInAttach {
    pub member: String,
    pub terminal: crate::TerminalId,
    #[serde(default)]
    pub cols: Option<u16>,
    #[serde(default)]
    pub rows: Option<u16>,
}

/// Whether a member is signed in with an entry: `signed_in`, `signed_out`,
/// `needs_approval` (its commands were not approved on that member yet) or
/// `away`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SignInState {
    pub member: String,
    pub name: String,
    pub state: String,
}

/// `tunnel.open`: the bytes of one HTTP request, in base64, for `port` on
/// member `member`, with the key its callback was shown with.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct TunnelOpen {
    pub member: String,
    pub port: u16,
    pub data: String,
    #[serde(default)]
    pub key: String,
}

/// `tunnel.open`'s answer: what the command answered, in base64.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct TunnelAnswer {
    pub data: String,
}

/// `browser.retry`: the URL whose forward is tried again.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct BrowserRetry {
    pub url: String,
}

/// `browser.route`: a URL from one of a member's terminals or agents.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct BrowserRoute {
    pub url: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub code: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub session: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub session_name: Option<String>,
    /// The port a callback waits on, on the member that asks.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub forward: Option<u16>,
    /// The callback's key, for the Mac it is shown on.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub forward_key: Option<String>,
}

/// A copied file as its side has it (X74): its SHA-256, and its bytes in
/// base64 when they go along.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct CopiedFile {
    pub path: String,
    pub sha: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub content: Option<String>,
}

/// `session.copied_files` params.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SessionCopiedFiles {
    pub session: String,
}

/// What the list names in a worktree (X74): the files copied, and those
/// left out with why.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct CopiedFilesStatus {
    pub files: Vec<String>,
    pub skipped: Vec<SkippedFile>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SkippedFile {
    pub path: String,
    /// Such as "is over 1 MiB".
    pub reason: String,
}

/// `files.kept`: what was kept, and where.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct FilesKept {
    /// The session's or checkout's name.
    pub label: String,
    pub path: String,
    pub folder: String,
}

/// A checkout's copied file as a member last saw it change (X74): its
/// SHA-256, or none once deleted; when and by whom; and its bytes in base64
/// when they go along.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct CheckoutFile {
    pub path: String,
    pub sha: Option<String>,
    pub stamp: u64,
    pub by: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub content: Option<String>,
}

/// `files.checkout`: a member's copied files of its checkout of project
/// `identity`, with the bytes of those changed since it last sent them.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct FilesCheckout {
    pub identity: crate::types::ProjectIdentity,
    pub files: Vec<CheckoutFile>,
    /// The central host's versions this member would not take (tracked by
    /// its git, over its limits, or off its list): not answered again
    /// while the central host's version is the same.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub refused: Vec<RefusedFile>,
}

/// A path a member would not take at version `sha`, none for a deletion.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct RefusedFile {
    pub path: String,
    pub sha: Option<String>,
}

/// `files.checkout`'s answer: the central host's versions that won over
/// the member's, with their bytes, and paths whose bytes it still needs.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct FilesCheckedOut {
    pub files: Vec<CheckoutFile>,
    pub want: Vec<String>,
}

/// `session.files`: every copied file of the session's worktree on the
/// member that runs it, with the bytes of those that changed (X74).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SessionFiles {
    pub session: String,
    pub files: Vec<CopiedFile>,
}

/// `session.files`' answer: paths whose bytes the copy still needs.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct SessionFilesTaken {
    pub want: Vec<String>,
}

/// `session.files_fetch`: what a live copy has, by path and SHA-256.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SessionFilesFetch {
    pub session: String,
    pub have: BTreeMap<String, String>,
}

/// `session.files_fetch`'s answer: every copied file of the session, with
/// the bytes of those the copy lacks.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct SessionFilesFetched {
    pub files: Vec<CopiedFile>,
    /// The project's list on the central host, for a cloud machine, which
    /// keeps no account of its own.
    #[serde(default)]
    pub patterns: Vec<String>,
}

/// `session.pin {session, pinned}`, member → central host (X73).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SessionPin {
    pub session: String,
    #[serde(default)]
    pub pinned: Option<String>,
}

/// Names one session (X73).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SessionRef {
    pub session: String,
}

/// One copy in `session.ready`'s answer (X73).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SessionReady {
    pub session: String,
    pub ready: bool,
    /// Why it could not continue, in words for the user.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reason: Option<String>,
}

/// `session.list`'s request. With `copies`, the list also holds the
/// sessions other members of the account own, each with its `owner` (X72).
/// An older client sends nothing, and gets this host's own.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct SessionList {
    #[serde(default)]
    pub copies: bool,
}

/// The result of `session.history` (X86).
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct SessionHistory {
    pub chats: Vec<crate::types::ArchivedChat>,
}

impl SessionHistory {
    /// The answer cut to `limit` bytes of JSON in all (X81). The chats keep
    /// their order and share the budget so that a small chat is never cut
    /// for a big one: from the smallest up, each gets the lesser of its own
    /// size and what is left shared by the chats not yet served, and keeps
    /// its newest items that fit in that. An answer that fits is unchanged.
    pub fn within(self, limit: usize) -> SessionHistory {
        use crate::types::json_len;
        let n = self.chats.len();
        // `{"chats":[` and `]}`, and a comma between the chats.
        let mut left = limit.saturating_sub(json_len(&SessionHistory { chats: Vec::new() }) + n.saturating_sub(1));
        let mut by_size: Vec<_> = self.chats.iter().enumerate().map(|(i, c)| (json_len(c), i)).collect();
        by_size.sort();
        let mut chats: Vec<_> = self.chats.into_iter().map(Some).collect();
        for (served, (size, i)) in by_size.into_iter().enumerate() {
            let share = left / (n - served);
            let chat = chats[i].take().expect("each chat is served once");
            let chat = if size > share { chat.newest_within(share) } else { chat };
            left = left.saturating_sub(json_len(&chat));
            chats[i] = Some(chat);
        }
        SessionHistory { chats: chats.into_iter().flatten().collect() }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SessionArchive {
    pub id: String,
    /// Remove the worktree directory (branch is kept).
    #[serde(default = "yes")]
    pub remove_worktree: bool,
    #[serde(default)]
    pub delete_branch: bool,
    /// With `delete_branch`, delete it on origin too (X55). A failure there
    /// is reported, not fatal.
    #[serde(default)]
    pub delete_remote: bool,
    /// The head commit of the branch's merged PR: `delete_remote` deletes
    /// the branch only while origin has it there. The daemon's own answer
    /// wins over the app's.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub merged_head: Option<String>,
}

fn yes() -> bool {
    true
}

/// One process of a session (X83), named by its executable's file name,
/// never by its arguments.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SessionProcess {
    pub pid: u32,
    pub name: String,
    pub origin: ProcessOrigin,
    /// The tab's own process: a terminal's shell, or a chat's agent. Closing
    /// the tab ends it; stopping all leaves it. On the wire as `tab`: it says
    /// whose the process is, not that it is a tab.
    #[serde(default)]
    pub tab: bool,
    /// When it started as the kernel keeps it: microseconds since the epoch
    /// on macOS, clock ticks since boot on Linux. Compared, never shown: a
    /// Stop names it, and no clock change moves it.
    pub start: u64,
    /// When it started, in milliseconds since the epoch: for showing only,
    /// as on Linux it moves when the clock is adjusted.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub started: Option<u64>,
    /// CPU time it used so far, user and system, in milliseconds.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cpu_ms: Option<u64>,
    /// Resident memory, in bytes.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub rss: Option<u64>,
}

/// What a session's process belongs to (X83).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum ProcessOrigin {
    /// In the session of a terminal tab's shell.
    Terminal { id: TerminalId, title: String },
    /// In the session of a Run tab's command: a script the session runs.
    Run { id: TerminalId, title: String },
    /// A chat's agent, or a process it started.
    Agent { id: TerminalId, title: String },
    /// Launchd's (init's), working in the session's worktree. `parent` names
    /// what it was left to on the host's system: "launchd" or "init".
    Leftover { parent: String },
}

/// `session.processes`' result (X83).
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct SessionProcesses {
    pub processes: Vec<SessionProcess>,
    /// Processes nothing in moonlet owns, working in the session's worktree.
    pub leftovers: Vec<SessionProcess>,
}

/// A process to stop (X83): a pid as typed, `4242`, or a pid with the
/// kernel's `start` `session.processes` listed it with, `{pid: 4242, start:
/// 171234}`, stopped only while that is still its start.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(untagged)]
pub enum ProcessRef {
    Pid(u32),
    Listed { pid: u32, start: u64 },
}

/// `session.kill_processes`' params (X83).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SessionKillProcesses {
    pub id: String,
    /// The processes to stop, of the session's processes or leftovers, a tab's
    /// own among them if named; empty: none. Absent: every process of the
    /// session but the tabs' own, never a leftover.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pids: Option<Vec<ProcessRef>>,
}

/// `session.kill_processes`' result (X83).
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProcessesKilled {
    /// Stopped, and no longer running.
    pub ended: Vec<u32>,
    /// Named, running, but neither the session's processes nor its leftovers.
    pub skipped: Vec<u32>,
    /// Named, but no longer running: ended already, or its pid is now
    /// another process's.
    #[serde(default)]
    pub gone: Vec<u32>,
    /// Signalled, but still running when the call returned: this user may not
    /// signal it, say.
    #[serde(default)]
    pub still_running: Vec<u32>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct SessionUpdate {
    pub id: String,
    #[serde(default)]
    pub name: Option<String>,
    #[serde(default)]
    pub layout: Option<serde_json::Value>,
    /// Absent: leave the task link alone. A task: link to it. `null`: unlink,
    /// and stop linking from the branch name or PR too (X46).
    #[serde(
        default,
        deserialize_with = "present",
        skip_serializing_if = "Option::is_none"
    )]
    pub task: Option<Option<crate::types::TaskRef>>,
    /// Moves the session to this workspace, one with a section holding its
    /// project (X106).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub workspace_id: Option<String>,
    /// Keeps the session first in its group, or not (X112).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pinned_top: Option<bool>,
    /// Replaces the session's labels (X130); absent leaves them.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub labels: Option<Vec<crate::types::SessionLabel>>,
    /// Absent: leave it where it is. A session id: nest it under that
    /// session of its project. `null`: back to the top level (X112).
    #[serde(
        default,
        deserialize_with = "present",
        skip_serializing_if = "Option::is_none"
    )]
    pub parent: Option<Option<String>>,
}

/// A new session that starts where session `id` is (X112).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SessionFork {
    pub id: String,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct ChannelList {
    #[serde(default)]
    pub workspace: Option<String>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct ChannelCreate {
    pub workspace: String,
    pub name: String,
    /// Project ids; a channel may have none.
    #[serde(default)]
    pub projects: Vec<String>,
    #[serde(default)]
    pub goal: String,
    /// Teammate ids.
    #[serde(default)]
    pub teammates: Vec<String>,
    #[serde(default)]
    pub task: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ChannelRead {
    pub id: String,
    /// Posts before this sequence number; none is from the newest.
    #[serde(default)]
    pub before: Option<u64>,
    /// Only these kinds; none is every kind.
    #[serde(default)]
    pub kinds: Vec<crate::types::PostKind>,
    /// Only what waits for the user, all of it: the other fields say nothing then.
    #[serde(default)]
    pub waiting: bool,
    #[serde(default)]
    pub limit: Option<usize>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ChannelPost {
    pub id: String,
    pub text: String,
    /// None is a message.
    #[serde(default)]
    pub kind: Option<crate::types::PostKind>,
    /// Teammate ids.
    #[serde(default)]
    pub to: Vec<String>,
    #[serde(default)]
    pub options: Vec<String>,
    /// Stored files, by hash, with the name the post shows.
    #[serde(default)]
    pub files: Vec<ChannelFileRef>,
}

/// `channel.post` params: the post, and how it reaches a teammate at work.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ChannelSend {
    #[serde(flatten)]
    pub post: ChannelPost,
    #[serde(default)]
    pub delivery: crate::types::PostDelivery,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ChannelHistory {
    /// The channel's id.
    pub id: String,
    /// The teammate's id.
    pub teammate: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ChannelFileRef {
    pub sha256: String,
    pub name: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ChannelUploadBegin {
    pub workspace: String,
    pub name: String,
    pub size: u64,
    pub sha256: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ChannelUploadBegun {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub upload: Option<String>,
    pub have: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ChannelUploadPart {
    pub upload: String,
    pub offset: u64,
    /// Base64, at most 4 MiB once decoded.
    pub data: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ChannelUploadId {
    pub upload: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ChannelAttachment {
    /// The channel's id.
    pub id: String,
    pub sha256: String,
    #[serde(default)]
    pub offset: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ChannelAttachmentPart {
    /// Base64, at most 4 MiB once decoded.
    pub data: String,
    pub size: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ChannelAnswer {
    /// The channel's id.
    pub id: String,
    /// The post's id.
    pub post: String,
    #[serde(default)]
    pub option: Option<String>,
    #[serde(default)]
    pub text: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ChannelMarkRead {
    pub id: String,
    pub seq: u64,
}

/// A teammate's chat posts in a channel (X145); `token` proves the chat.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ChannelTeammatePost {
    pub terminal: TerminalId,
    #[serde(default)]
    pub token: String,
    /// The channel's slug, without the `#`.
    pub channel: String,
    pub text: String,
    /// None is a message, or side talk when addressed to a teammate.
    #[serde(default)]
    pub kind: Option<crate::types::PostKind>,
    /// Teammates of the channel, by name.
    #[serde(default)]
    pub to: Vec<String>,
    #[serde(default)]
    pub options: Vec<String>,
    /// Files sent first with `channel.teammate_upload_*`, by hash.
    #[serde(default)]
    pub files: Vec<ChannelFileRef>,
}

/// A teammate's chat starts sending a file for a post in a channel (X145).
/// The teammate's process reads the file; the daemon never opens a path.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ChannelTeammateUpload {
    pub terminal: TerminalId,
    #[serde(default)]
    pub token: String,
    /// The channel's slug, with or without the `#`.
    pub channel: String,
    pub name: String,
    pub size: u64,
    pub sha256: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ChannelTeammateUploadPart {
    pub terminal: TerminalId,
    #[serde(default)]
    pub token: String,
    pub upload: String,
    pub offset: u64,
    /// Base64, at most 4 MiB once decoded.
    pub data: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ChannelTeammateUploadId {
    pub terminal: TerminalId,
    #[serde(default)]
    pub token: String,
    pub upload: String,
}

/// A teammate's chat reads a channel it is in (X145).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ChannelTeammateRead {
    pub terminal: TerminalId,
    #[serde(default)]
    pub token: String,
    /// The channel's slug, with or without the `#`.
    pub channel: String,
    /// Only the posts after this sequence number; the last 50 without it.
    #[serde(default)]
    pub since: Option<u64>,
}

/// A teammate's chat creates a channel (X145).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ChannelTeammateCreate {
    pub terminal: TerminalId,
    #[serde(default)]
    pub token: String,
    pub name: String,
    /// Projects of the workspace it may work in, by name; may be none.
    #[serde(default)]
    pub projects: Vec<String>,
    #[serde(default)]
    pub goal: String,
    /// Other teammates of the workspace, by name; the creator is added.
    #[serde(default)]
    pub teammates: Vec<String>,
    #[serde(default)]
    pub task: Option<String>,
}

/// A teammate's chat answers an Ask or a Blocker addressed to it (X145).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ChannelTeammateAnswer {
    pub terminal: TerminalId,
    #[serde(default)]
    pub token: String,
    /// The channel's slug, without the `#`.
    pub channel: String,
    /// The post's id.
    pub post: String,
    #[serde(default)]
    pub option: Option<String>,
    #[serde(default)]
    pub text: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ChannelDigestRequest {
    pub workspace: String,
}

/// What the user changes of a channel (X145); what is none stays.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ChannelUpdate {
    pub id: String,
    #[serde(default)]
    pub name: Option<String>,
    #[serde(default)]
    pub goal: Option<String>,
    /// Every teammate the channel has from now on, by id.
    #[serde(default)]
    pub teammates: Option<Vec<String>>,
    /// How many posts its teammates make in a row without the user before it
    /// pauses; 0 is no limit.
    #[serde(default)]
    pub pause_after: Option<u32>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ChannelSummary {
    pub id: String,
    /// A teammate of the channel, by id, whose chat in it rewrites the draft.
    #[serde(default)]
    pub rewrite_with: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ChannelClose {
    pub id: String,
    /// The summary as the user left it, Markdown.
    pub summary: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ChannelClosed {
    pub channel: crate::types::Channel,
    /// The wiki pages written, such as `projects/jaunt/board-search.md`.
    pub pages: Vec<String>,
    /// The channel's projects whose name cannot be a wiki folder's, so
    /// whose wiki got no page.
    pub skipped: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ChannelDecide {
    /// The channel's id.
    pub id: String,
    /// The post's id.
    pub post: String,
    pub approve: bool,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct TeamHire {
    pub workspace: String,
    pub name: String,
    pub role: String,
    #[serde(default)]
    pub instructions: String,
    #[serde(default)]
    pub color: Option<crate::types::WorkspaceColor>,
    #[serde(default)]
    pub model: Option<String>,
    #[serde(default)]
    pub effort: Option<String>,
    #[serde(default)]
    pub mode: Option<String>,
    #[serde(default)]
    pub project_ids: Vec<String>,
    /// Absent means every project, unless `project_ids` names some.
    #[serde(default)]
    pub all_projects: Option<bool>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct TeamUpdate {
    pub id: String,
    #[serde(default)]
    pub name: Option<String>,
    #[serde(default)]
    pub role: Option<String>,
    #[serde(default)]
    pub instructions: Option<String>,
    #[serde(default)]
    pub color: Option<crate::types::WorkspaceColor>,
    #[serde(default)]
    pub model: Option<String>,
    #[serde(default)]
    pub effort: Option<String>,
    #[serde(default)]
    pub mode: Option<String>,
    #[serde(default)]
    pub project_ids: Option<Vec<String>>,
    #[serde(default)]
    pub all_projects: Option<bool>,
    #[serde(default)]
    pub paused: Option<bool>,
    #[serde(default)]
    pub board_changes: Option<bool>,
    /// Whether its chat answers what its sessions ask (X137).
    #[serde(default)]
    pub approves_sessions: Option<bool>,
    /// The permission mode of the teammate's own chat.
    #[serde(default)]
    pub chat_mode: Option<String>,
    /// Replaces the folders it may write files in.
    #[serde(default)]
    pub write_dirs: Option<Vec<String>>,
    /// Replaces the connectors its chat uses without asking.
    #[serde(default)]
    pub connectors: Option<Vec<String>>,
    /// The id of the teammate it reports to; empty for the user (X131).
    #[serde(default)]
    pub reports_to: Option<String>,
    /// Its routines, as a whole (X132).
    #[serde(default)]
    pub routines: Option<Vec<crate::types::Routine>>,
    /// One routine added, with an empty id, or changed, by its id (X127):
    /// the others stay as the daemon holds them, so a routine made on
    /// another host after the app read the list is kept.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub routine: Option<crate::types::Routine>,
    /// One routine deleted, by its id (X127); the others stay.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub delete_routine: Option<String>,
    /// Its limits (X132): 0 is no limit.
    #[serde(default)]
    pub max_sessions: Option<u32>,
    #[serde(default)]
    pub spend_per_day: Option<f64>,
    /// Today's limit only, in dollars.
    #[serde(default)]
    pub raise_today: Option<f64>,
    /// Whether its chat may change its own and its teammates' profiles (X141).
    #[serde(default)]
    pub edits_team: Option<bool>,
}

/// `team.set` (X141): the changes to the teammate named `teammate`, as a
/// [`TeamUpdate`] without its `id`. `project_ids` names projects by name
/// or id, and `reports_to` a teammate by name, empty for the user.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TeamSet {
    pub terminal: TerminalId,
    #[serde(default)]
    pub token: String,
    pub teammate: String,
    pub changes: TeamUpdate,
}

/// `team.hire_ask` (X141): the hire, its `workspace` the caller's whatever
/// it says, and `project_ids` by name or id.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TeamHireAsk {
    pub terminal: TerminalId,
    #[serde(default)]
    pub token: String,
    pub hire: TeamHire,
}

/// What `team.set` did: the fields changed at once, by name, and the ask
/// the rest waits in for the user.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TeamSetDone {
    pub teammate: String,
    pub changed: Vec<String>,
    #[serde(default)]
    pub ask: Option<crate::types::SettingsAsk>,
}

/// `team.routines` (X148): those of the teammate named, or with none of
/// every teammate the caller may read.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TeamRoutines {
    pub terminal: TerminalId,
    #[serde(default)]
    pub token: String,
    #[serde(default)]
    pub teammate: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TeammateRoutines {
    pub teammate: String,
    pub routines: Vec<crate::types::Routine>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TeamShow {
    pub terminal: TerminalId,
    #[serde(default)]
    pub token: String,
    pub teammate: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TeamSettingsAnswer {
    pub id: String,
    pub allow: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TeamMemoryPath {
    pub id: String,
    pub path: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TeamMemoryWrite {
    pub id: String,
    /// `MEMORY.md` or `TEAM.md`.
    pub path: String,
    pub text: String,
    /// The text the editor started from: when the file now holds anything
    /// else, nothing is written and the answer is "stale". None from an
    /// older app, which saves over whatever is there.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub base: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TeamMemoryNight {
    pub id: String,
    pub day: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TeamMemorySearch {
    pub id: String,
    pub query: String,
}

/// A workspace by its exact id (X142).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TeamWiki {
    pub workspace: String,
}

/// `team.set_files`: the workspace, and whether its team files go round.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TeamSetFiles {
    pub workspace: String,
    pub enabled: bool,
}

/// `team.set_sync`: the workspace, and whether its team is the same on
/// every host (X127).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TeamSetSync {
    pub workspace: String,
    pub enabled: bool,
}

/// `team.move_home`: the teammate, the worker id of the member Mac that
/// becomes its home, and the home number the user saw (`home_epoch`, 0
/// with none).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TeamMoveHome {
    pub teammate: String,
    pub to: String,
    pub epoch: u64,
}

/// `team.move_home`'s answer: the teammate as the central host lists it
/// after the move, and, when its old home is offline, what that means.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct TeamMoved {
    pub teammate: crate::types::Teammate,
    /// "<old home> is offline: it may still run <name> until it next
    /// links." Absent while the old home is linked.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub note: Option<String>,
}

/// [`EV_MEMBERS_AWAY`]: the members the central host does not reach now,
/// by worker id. One missing is linked and awake.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct MembersAway {
    pub away: std::collections::BTreeMap<String, crate::types::Away>,
}

/// `team.confirm_home`: the teammate, the home number confirmed, and what
/// the card said it may reach.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct TeamConfirmHome {
    pub id: String,
    pub epoch: u64,
    pub access: HomeAccess,
}

/// What the card on a new home says the teammate may reach there (X127).
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct HomeAccess {
    pub mode: Option<String>,
    pub chat_mode: Option<String>,
    pub project_ids: Vec<String>,
    pub all_projects: bool,
    pub connectors: Vec<String>,
    pub max_sessions: Option<u32>,
    pub spend_per_day: Option<f64>,
}

/// `team.purge_folder`: the folder's kind, the workspace, and the file's
/// path in the folder: a page of its wiki (`team/naming.md`), none purging
/// the whole wiki; or with `kind: "team"` a file of its team folder
/// (`<teammate id>/memory/log/<day>.md`, X127), always named.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TeamPurgeFolder {
    /// `wiki` when none is given.
    #[serde(default)]
    pub kind: Option<String>,
    pub workspace: String,
    #[serde(default)]
    pub path: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TeamWikiPage {
    pub workspace: String,
    /// In the wiki folder, such as `team/naming.md`.
    pub path: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TeamWikiSearch {
    pub workspace: String,
    pub query: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TeamBoardAnswer {
    pub id: String,
    pub allow: bool,
    /// Also turn on the teammate's Board changes.
    #[serde(default)]
    pub always: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TeamTerminal {
    pub terminal: TerminalId,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TeamTaskRequest {
    pub terminal: TerminalId,
    /// The secret the teammate's chat carries in `MOONLET_TEAMMATE_TOKEN`.
    #[serde(default)]
    pub token: String,
    pub action: serde_json::Value,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TeamAskRequest {
    pub terminal: TerminalId,
    #[serde(default)]
    pub token: String,
    /// The name of the teammate asked.
    pub to: String,
    pub text: String,
}

/// `team.permission`: a teammate's chat answers a permission request of
/// one of its sessions (X137).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TeamPermission {
    pub terminal: TerminalId,
    #[serde(default)]
    pub token: String,
    /// The request's number, as the message that handed it over gave it.
    pub id: u64,
    pub allow: bool,
    /// Why it is refused, for the session's agent.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub message: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TeamAnswer {
    pub terminal: TerminalId,
    #[serde(default)]
    pub token: String,
    /// The id of the ask answered.
    pub id: String,
    pub text: String,
}

/// `project.list`'s params: all absent for every project.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct ProjectList {
    /// The caller's terminal: a teammate's chat is listed only the projects
    /// the teammate may work in (X127).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub terminal: Option<TerminalId>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TeamId {
    pub id: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TeamChat {
    pub chat: u32,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct WorkspaceCreate {
    pub name: String,
    pub color: crate::types::WorkspaceColor,
    /// Sections to move into the new workspace from the ones they are in.
    #[serde(default)]
    pub move_sections: Vec<String>,
    /// The Claude profile its sessions use (X33); absent for the default.
    #[serde(default)]
    pub claude_profile: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct WorkspaceMerge {
    pub id: String,
    pub into: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct WorkspaceUpdate {
    pub id: String,
    #[serde(default)]
    pub name: Option<String>,
    #[serde(default)]
    pub color: Option<crate::types::WorkspaceColor>,
    /// The workspace's sections in their new order. It must keep the
    /// workspace's own; sections of other workspaces listed here move in.
    #[serde(default)]
    pub section_ids: Option<Vec<String>>,
    /// Absent: unchanged; `null`: the default profile; else a profile id (X33).
    #[serde(default, deserialize_with = "present")]
    pub claude_profile: Option<Option<String>>,
}

/// Tells a field sent as `null` (`Some(None)`) from one left out (`None`).
fn present<'de, D: serde::Deserializer<'de>, T: Deserialize<'de>>(d: D) -> Result<Option<T>, D::Error> {
    T::deserialize(d).map(Some)
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ProfileCreate {
    pub name: String,
    /// An existing or new folder; `~/.claude-<name>` when absent.
    #[serde(default)]
    pub path: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ProfileUpdate {
    pub id: String,
    #[serde(default)]
    pub name: Option<String>,
}

/// `id` absent: the default profile.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ProfileStatus {
    #[serde(default)]
    pub id: Option<String>,
    /// Sent once the app's sign-in finished: the profile's running Claude
    /// agents then read their claude.ai connectors again (X143).
    #[serde(default)]
    pub after_sign_in: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SectionCreate {
    pub workspace_id: String,
    pub name: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SectionUpdate {
    pub id: String,
    #[serde(default)]
    pub name: Option<String>,
    #[serde(default)]
    pub project_ids: Option<Vec<String>>,
    #[serde(default)]
    pub view: Option<crate::types::SectionView>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SectionAddProject {
    pub id: String,
    pub path: String,
    /// The project the folder must be a copy of (X70): another member's,
    /// missing here.
    #[serde(default)]
    pub identity: Option<crate::types::ProjectIdentity>,
}

/// A GitHub repository as `owner/name`, and the SSH address the user
/// typed for it, if any (X59); or a project's origin, `host[:port]/path`,
/// in place of `repo` (X70).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RepoRef {
    #[serde(default)]
    pub repo: String,
    #[serde(default)]
    pub ssh: Option<String>,
    #[serde(default)]
    pub origin: Option<String>,
}

/// With `origin` and `root` in place of `repo`, a folder is the same
/// repository when it is a copy of that project (X70).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RepoCloneTarget {
    #[serde(default)]
    pub repo: String,
    #[serde(default)]
    pub origin: Option<String>,
    #[serde(default)]
    pub root: Option<String>,
    pub parent: String,
    pub name: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RepoClone {
    /// Chosen by the app, so it can tell the clone's events from the start.
    pub id: String,
    #[serde(default)]
    pub repo: String,
    #[serde(default)]
    pub ssh: Option<String>,
    /// A project another member has, in place of `repo` (X70): its origin,
    /// its root commit, which the clone must start with, and the address
    /// `repo.lookup` reached, or none for gh.
    #[serde(default)]
    pub origin: Option<String>,
    #[serde(default)]
    pub root: Option<String>,
    #[serde(default)]
    pub url: Option<String>,
    pub parent: String,
    pub name: String,
    /// The section the new project joins; none: the default section.
    #[serde(default)]
    pub section_id: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SectionRemoveProject {
    pub id: String,
    pub project_id: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SectionMove {
    pub id: String,
    pub workspace_id: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SessionRun {
    pub id: String,
    /// `run`, `setup` or `archive`.
    pub script: String,
    #[serde(default = "default_cols")]
    pub cols: u16,
    #[serde(default = "default_rows")]
    pub rows: u16,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct GhProjects {
    /// Users and organisations whose Projects to list besides the user's.
    #[serde(default)]
    pub owners: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct GhProjectItems {
    pub owner: String,
    pub number: u64,
    #[serde(default)]
    pub mine: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct GhCreateOptions {
    pub repo: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct GhIssueCreate {
    pub repo: String,
    pub title: String,
    #[serde(default)]
    pub body: String,
    pub assignee: String,
    #[serde(default)]
    pub labels: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct GhProjectAdd {
    pub project: String,
    pub content: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct GhProjectMove {
    pub project: String,
    pub item: String,
    pub field: String,
    /// The Status option; none clears the Status.
    #[serde(default)]
    pub option: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct GhTasks {
    /// Any directory inside the repository.
    pub path: String,
    #[serde(default)]
    pub mine: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct GhSearch {
    /// Any directory inside a repository, for `gh`'s host and sign-in.
    pub path: String,
    /// `owner/name`.
    pub repo: String,
    pub query: String,
    #[serde(default = "default_search_limit")]
    pub limit: u32,
}

fn default_search_limit() -> u32 {
    8
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct GhTaskGet {
    /// Any directory inside a repository, for `gh`'s host and sign-in.
    pub path: String,
    /// `owner/name`.
    pub repo: String,
    pub number: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ProjectWorktree {
    /// The project.
    pub id: String,
    pub path: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct GhPrContext {
    /// Any directory inside the repository.
    pub path: String,
    pub number: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct GhIssueComments {
    /// Any directory inside the repository.
    pub path: String,
    pub number: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct GhIssueComment {
    /// Any directory inside the repository.
    pub path: String,
    pub number: u64,
    /// Markdown; it reaches gh on stdin.
    pub body: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct GhTaskUpdate {
    /// Any directory inside the repository.
    pub path: String,
    pub number: u64,
    #[serde(default)]
    pub assign_me: bool,
    #[serde(default)]
    pub close: bool,
    #[serde(default)]
    pub reopen: bool,
}

/// `gh.auto_fix`'s parameters (X117).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AutoFixSet {
    pub session: String,
    pub on: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct GitPath {
    /// Any directory inside the work tree.
    pub path: String,
    /// Diff base: a ref, or absent for HEAD.
    #[serde(default)]
    pub base: Option<String>,
}

/// `git.unpushed` and `git.push` (X55).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct GitUnpushed {
    /// The session's worktree.
    pub path: String,
    /// The session's branch, which archiving deletes; absent for the
    /// checked-out one.
    #[serde(default)]
    pub branch: Option<String>,
    /// The head commit of the branch's merged PR, which GitHub keeps.
    #[serde(default)]
    pub merged_head: Option<String>,
}

/// `git.base_status` and `git.pull_base` (spec X13).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct GitBase {
    pub path: String,
    pub branch: String,
    /// `git.base_status` only: fetch `origin/<branch>` first.
    #[serde(default)]
    pub fetch: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct GitFile {
    pub path: String,
    pub file: String,
    #[serde(default)]
    pub base: Option<String>,
    /// For `git.diff`: index vs HEAD instead of working tree vs base.
    #[serde(default)]
    pub staged: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct GitFiles {
    pub path: String,
    pub files: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct GitApplyPatch {
    pub path: String,
    pub patch: String,
    /// Apply to the index (stage) instead of the work tree.
    #[serde(default)]
    pub cached: bool,
    #[serde(default)]
    pub reverse: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct GitCommit {
    pub path: String,
    pub message: String,
    /// Stage every change first (`git add -A`).
    #[serde(default)]
    pub all: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PrCreate {
    pub path: String,
    pub title: String,
    #[serde(default)]
    pub body: String,
    #[serde(default)]
    pub base: Option<String>,
    #[serde(default)]
    pub draft: bool,
}

/// `session.link_pr` params: `pr` is a number or the URL of the PR's page.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct LinkPr {
    pub id: String,
    pub pr: String,
}

/// `session.unlink_pr` params.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct UnlinkPr {
    pub id: String,
    pub number: u64,
}

/// `session.pr_created` params, from moonlet's `PostToolUse` hook (X140).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PrCreated {
    pub session: String,
    pub command: String,
    #[serde(default)]
    pub stdout: String,
    #[serde(default)]
    pub stderr: String,
    /// The agent's hook: its terminal, which must be the session's.
    #[serde(default)]
    pub terminal: Option<crate::TerminalId>,
}

/// `gh.pr_status`: the session at `path`'s PR. With `refresh`, as when the
/// session was just opened, a newer PR is looked for even when the saved
/// one is merged (X140).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PrStatusParams {
    pub path: String,
    #[serde(default)]
    pub refresh: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PrStackParams {
    pub path: String,
    pub number: u64,
    /// Answer only from the saved stack, without asking GitHub (X108).
    #[serde(default)]
    pub known: bool,
    /// Ask GitHub however fresh the saved stack is, as on opening a
    /// session (X108).
    #[serde(default)]
    pub refresh: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct FsList {
    pub path: String,
    #[serde(default)]
    pub show_ignored: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct FsFiles {
    pub root: String,
    #[serde(default = "default_file_limit")]
    pub limit: usize,
}

fn default_file_limit() -> usize {
    20_000
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct FsRead {
    pub path: String,
    #[serde(default)]
    pub max_bytes: Option<u64>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ArtifactWorkspace {
    pub workspace: String,
    /// The workspace's designs too, as the CLI lists them; the app lists
    /// designs itself.
    #[serde(default)]
    pub designs: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ArtifactSearch {
    pub workspace: String,
    pub query: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ArtifactRead {
    pub id: String,
    /// The version to read; the latest without one.
    #[serde(default)]
    pub version: Option<u32>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ArtifactTo {
    pub id: String,
    pub workspace: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ArtifactAttach {
    /// The session referred to it; `chat` names a chat with no session instead.
    #[serde(default)]
    pub session: Option<String>,
    /// A chat with no session, such as a teammate's, referred to it alone.
    #[serde(default)]
    pub chat: Option<crate::TerminalId>,
    pub id: String,
    /// The agent's CLI: its terminal, which must be the session's or the chat.
    #[serde(default)]
    pub terminal: Option<crate::TerminalId>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ArtifactSave {
    pub session: String,
    /// The plan's key, letters, digits, `_` and `-` only.
    pub key: String,
    pub text: String,
    /// The agent's CLI: its terminal, which must be the session's.
    #[serde(default)]
    pub terminal: Option<crate::TerminalId>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ArtifactRename {
    pub id: String,
    #[serde(default)]
    pub name: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ArtifactEdit {
    pub id: String,
    pub text: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DesignWorkspace {
    pub workspace: String,
}

/// One project a design system is built from, and the folder of it it covers.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DesignSourcePick {
    pub project: String,
    #[serde(default)]
    pub subdir: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DesignSystemCreate {
    pub workspace: String,
    pub name: String,
    pub sources: Vec<DesignSourcePick>,
    /// What to cover: `core` (the default), `all` or `none`.
    #[serde(default)]
    pub cover: Option<String>,
    /// Start the sync agent (the default).
    #[serde(default = "start_agent")]
    pub agent: bool,
}

fn start_agent() -> bool {
    true
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DesignSystemRef {
    pub workspace: String,
    pub slug: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DesignProgress {
    pub workspace: String,
    pub slug: String,
    pub step: String,
    #[serde(default)]
    pub summary: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DesignCheck {
    /// The design system's workspace; none when `design` names a design.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub workspace: Option<String>,
    /// The design system; empty when `design` names a design.
    #[serde(default)]
    pub slug: String,
    /// Also render each card in the app and judge it (`--render`).
    #[serde(default)]
    pub render: bool,
    /// A design to check instead of a design system (X65), a workspace's
    /// or a session's.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub design: Option<DesignRef>,
    /// With `design`: first give the missing and repeated `data-mid`s the
    /// next free numbers (`--fix`).
    #[serde(default)]
    pub fix: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DesignSnap {
    pub workspace: String,
    pub slug: String,
    /// The card's path in the system, such as `components/buttons/button/button.html`.
    pub path: String,
    /// Width and height; the card's own viewport when absent.
    #[serde(default)]
    pub viewport: Option<(u32, u32)>,
    /// Show only this variant: a snippet's id, or its last part.
    #[serde(default)]
    pub variant: Option<String>,
}

/// What the app is asked for a card (X64).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum RenderWant {
    /// The rubric's flags, from what the card measured of itself.
    Metrics,
    /// A screenshot.
    Png,
}

/// What the app is asked to render (event [`EV_DESIGN_RENDER`]).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct DesignRender {
    pub id: u64,
    pub workspace: String,
    /// The design system.
    pub slug: String,
    /// The card's path in the system, such as `components/buttons/button/button.html`.
    pub path: String,
    pub viewport: (u32, u32),
    /// The snippet shown alone, by its full id.
    pub variant: Option<String>,
    pub want: RenderWant,
}

/// The rubric's verdict on a rendered card.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct RenderMetrics {
    /// The flags it raised, such as `rootEmpty` and `bad`.
    pub flags: Vec<String>,
    /// Its page errors.
    #[serde(default)]
    pub errors: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DesignRenderDone {
    pub id: u64,
    #[serde(default)]
    pub metrics: Option<RenderMetrics>,
    /// The screenshot, a PNG.
    #[serde(default)]
    pub png_base64: Option<String>,
    /// Why the card could not be rendered.
    #[serde(default)]
    pub error: Option<String>,
}

impl DesignRenderDone {
    /// The rubric's verdict, or why the app has none.
    pub fn metrics(self) -> Result<RenderMetrics, String> {
        match (self.error, self.metrics) {
            (Some(e), _) => Err(e),
            (None, Some(m)) => Ok(m),
            (None, None) => Err("the app measured nothing".into()),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DesignFile {
    /// A file of this workspace's design folder; or, with `session`, of
    /// that session's worktree's design folder (X65).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub workspace: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub session: Option<String>,
    /// Alone: a file of that project's designs on its base branch, read
    /// from git's objects, given as its bytes (X65 entry 12c).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub project: Option<String>,
    /// Relative to the workspace's design folder, such as
    /// `systems/<slug>/styles.css`; or to the worktree's or the project's,
    /// such as `settings-page/pages/index.html`.
    pub path: String,
}

/// A new workspace design (X65).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DesignCreate {
    pub workspace: String,
    pub name: String,
    /// The design system's slug.
    pub system: String,
    #[serde(default)]
    pub brief: String,
    /// A session design in that session's worktree, which the session's
    /// agent writes: no agent of its own starts.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub session: Option<String>,
    /// The terminal of the agent that asked for it (X22): the app shows a
    /// toast instead of switching to it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub spawned_by: Option<TerminalId>,
}

/// A design (X65): a workspace design by its workspace and slug, a session
/// design by its session and slug. Written as the fields beside the others
/// of a call, so `{workspace, slug}` reads as it always did. Read once, by
/// [`DesignRef::try_from`]: a call naming both a workspace and a session, or
/// neither, is refused, so it can never pass as one and act on the other.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(untagged, try_from = "DesignFields")]
pub enum DesignRef {
    Session { session: String, slug: String },
    Workspace { workspace: String, slug: String },
}

/// The fields a design is named by, as a call gives them.
#[derive(Debug, Clone, Deserialize)]
pub struct DesignFields {
    #[serde(default)]
    pub workspace: Option<String>,
    #[serde(default)]
    pub session: Option<String>,
    pub slug: String,
}

impl TryFrom<DesignFields> for DesignRef {
    type Error = String;

    fn try_from(f: DesignFields) -> Result<Self, String> {
        match (f.workspace, f.session) {
            (Some(workspace), None) => Ok(DesignRef::Workspace { workspace, slug: f.slug }),
            (None, Some(session)) => Ok(DesignRef::Session { session, slug: f.slug }),
            (Some(_), Some(_)) => Err("name a design by its workspace or by its session, not both".into()),
            (None, None) => Err("name a design by its workspace or by its session".into()),
        }
    }
}

impl DesignRef {
    pub fn slug(&self) -> &str {
        match self {
            DesignRef::Session { slug, .. } | DesignRef::Workspace { slug, .. } => slug,
        }
    }
}

/// [`DESIGN_VIEWPORT`]'s params: the design and its viewport, `WxH` in px.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DesignViewport {
    #[serde(flatten)]
    pub design: DesignRef,
    pub viewport: String,
}

/// [`DESIGN_COMMENT_PUT`]'s params: the design, and what to change, as
/// `new`, `edit` or `sent` beside them (X65).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DesignCommentPut {
    #[serde(flatten)]
    pub design: DesignRef,
    #[serde(flatten)]
    pub change: crate::types::CommentChange,
}

/// A design's page (X65): `index` for `pages/index.html`.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DesignPageRef {
    #[serde(flatten)]
    pub design: DesignRef,
    pub page: String,
    /// [`DESIGN_PAGE`] only: read the page's parse error too, which the
    /// canvas asks for a page whose bridge was silent (X65 entry 13).
    #[serde(default)]
    pub parse: bool,
}

/// A design's page as the editor reads it: its text and version, the
/// SHA-256 of the text in hex.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct DesignPageText {
    pub html: String,
    pub version: String,
    /// Where the page's markup swallows the editor bridge, if it does,
    /// given only when asked with [`DesignPageRef::parse`]: what the canvas
    /// says of a page whose bridge was silent (X65 entry 13).
    #[serde(default)]
    pub parse_error: Option<DesignParseError>,
}

/// A page's first parse error: its line, 1-based, and what is wrong.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct DesignParseError {
    pub line: u32,
    pub message: String,
}

/// [`DESIGN_AGENT_START`]'s params: the workspace design, and whether its
/// agent starts a new conversation (New conversation) rather than go on from
/// its last one. Its `mode` is read as every agent start's.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DesignAgentStart {
    #[serde(flatten)]
    pub design: DesignRef,
    #[serde(default)]
    pub fresh: bool,
}

/// [`DESIGN_WRITE_PAGE`]'s params: the page's new text, and the version it
/// was edited from.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DesignWritePage {
    #[serde(flatten)]
    pub design: DesignRef,
    pub page: String,
    pub html: String,
    pub base_version: String,
    /// What each edit by hand this save carries did, such as `moved
    /// section m24`, for the summary of the snapshot taken once edits by
    /// hand stop (X65 entry 11); none from an older app.
    #[serde(default)]
    pub edits: Vec<String>,
}

/// [`DESIGN_SNAPSHOT_RESTORE`]'s params: a design's snapshot `n`.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DesignSnapshotRef {
    #[serde(flatten)]
    pub design: DesignRef,
    pub n: u32,
}

/// A page saved: its new version.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct DesignPageWritten {
    pub version: String,
}

/// What a design's visual editor builds with from its design system (X65):
/// the Inspector's tokens and the Palette's snippets.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct DesignKit {
    /// The design system's slug.
    pub system: String,
    /// Its tokens, as the X64 check reads them: in import order, each name
    /// once with its last value.
    pub tokens: Vec<DesignToken>,
    /// Its cards that hold snippets (`data-snippet`), by group then name.
    pub cards: Vec<DesignKitCard>,
}

/// A design system's token (X64): `--space-4: 16px`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct DesignToken {
    pub name: String,
    pub value: String,
    pub family: TokenFamily,
}

/// A design system token's family (X64), as design-sync's README groups
/// them: by its name first, then by what its value looks like.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TokenFamily {
    Color,
    Spacing,
    Typography,
    Radius,
    Shadow,
    Other,
}

/// A card of a design system with its HTML, whose snippets the palette inserts.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct DesignKitCard {
    /// Relative to the design system's folder.
    pub path: String,
    pub group: String,
    pub name: String,
    pub html: String,
}

/// A session design's copies of its design system replaced by the system
/// as it is now (X65): the anchor recorded, and the cards that changed since
/// the copy, for the chat.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DesignSystemUpdated {
    /// The design system's sync anchor now; none before its first sync.
    pub anchor: Option<String>,
    /// By path.
    pub cards: Vec<DesignCardChange>,
}

/// A card of a design system that changed since a session design copied
/// it (X65).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DesignCardChange {
    /// Relative to the design system's folder.
    pub path: String,
    pub change: CardChange,
}

/// How a card changed since a session design copied its design system (X65).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CardChange {
    New,
    Changed,
    Removed,
}

/// [`DESIGN_COPY`]'s params: the project design to start from, and the
/// new workspace design's name.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DesignCopy {
    pub workspace: String,
    pub from: ProjectDesignRef,
    pub name: String,
}

/// A project design: its project, and its folder in the repository, such as
/// `docs/design/settings-page`.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ProjectDesignRef {
    pub project: String,
    pub path: String,
}

/// One pin of a design (X65).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DesignCommentRef {
    #[serde(flatten)]
    pub design: DesignRef,
    pub n: u32,
}

/// The event [`EV_DESIGN_OPEN`] (X65).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct DesignOpened {
    pub workspace: String,
    pub slug: String,
    pub name: String,
    /// The agent's terminal that started the design, and its session.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub spawned_by: Option<TerminalId>,
    /// With `spawned_by`, the agent's session; for a session design, its
    /// session, whose Design tab shows it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub session: Option<String>,
    /// `session` for a session design; none for a workspace design.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub kind: Option<crate::types::DesignKind>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DesignDetect {
    pub workspace: String,
    pub path: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DesignSettle {
    pub workspace: String,
    pub slug: String,
    /// The card's path in the system.
    pub card: String,
    /// `mine`, `synced`, `remove` or `keep`.
    pub choice: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct FsWrite {
    pub path: String,
    pub content: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct FsWriteInside {
    /// The folder the file must stay in, such as a session's worktree.
    pub root: String,
    pub path: String,
    pub content: String,
}

/// An entry inside `root`, a session's folder, that a file action (X98) must stay in.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct FsEntry {
    pub root: String,
    pub path: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct FsCreate {
    pub root: String,
    pub path: String,
    /// A folder rather than a file.
    #[serde(default)]
    pub dir: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct FsRename {
    pub root: String,
    pub from: String,
    pub to: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct FsDuplicated {
    /// The copy's path.
    pub path: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct FsDeleted {
    /// Moved to the Trash rather than deleted for good.
    pub trashed: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct FsPath {
    pub path: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct FsChanged {
    pub root: String,
    pub paths: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct HooksInstall {
    #[serde(default = "yes")]
    pub claude: bool,
    #[serde(default = "yes")]
    pub codex: bool,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct ShellHistory {
    /// `zsh`, `bash` or `fish`; the login shell when absent.
    #[serde(default)]
    pub shell: Option<String>,
}

/// `shell.commands`: names the input editor colours as known commands (T8).
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct ShellCommands {
    /// `zsh`, `bash` or `fish`; the login shell when absent.
    #[serde(default)]
    pub shell: Option<String>,
    /// A shell terminal whose own PATH (as its prompt hook reported it) to
    /// use instead of the login shell's.
    #[serde(default)]
    pub terminal: Option<TerminalId>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TerminalSetClassic {
    pub id: TerminalId,
    pub classic: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ChatSend {
    pub id: TerminalId,
    pub text: String,
    /// Images sent with the message (X29).
    #[serde(default)]
    pub images: Vec<crate::types::ChatImage>,
}

/// Acts on a chat's MCP servers (X29): `refresh`, `reconnect`, `auth` or
/// `cancel`; `reload` reconnects them all, `disconnect` and `connect` turn
/// one off and on in the running agent (X143).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ChatMcp {
    pub id: TerminalId,
    pub action: String,
    #[serde(default)]
    pub server: Option<String>,
}

/// A directory the agent may work in from the next message on (X29).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ChatAddDir {
    pub id: TerminalId,
    pub path: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ChatPermission {
    pub id: TerminalId,
    pub ask: String,
    /// `allow`, `always` or `deny`.
    pub decision: String,
    #[serde(default)]
    pub message: Option<String>,
    /// Answers to Claude's `AskUserQuestion` (question text → answer).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub answers: Option<BTreeMap<String, String>>,
    /// Permission mode an approved plan switches to: `auto` or `acceptEdits` (X20, X24).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mode: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ChatStopAgent {
    pub id: TerminalId,
    /// The subagent's task id.
    pub agent: String,
}

/// `chat.send_now` (X49).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ChatSendNow {
    pub id: TerminalId,
    /// The queued message's id; without it every queued message is sent.
    #[serde(default)]
    pub message: Option<String>,
}

/// `chat.unqueue` (X49).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ChatUnqueue {
    pub id: TerminalId,
    /// The queued message's id.
    pub message: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ChatAside {
    pub id: TerminalId,
    pub text: String,
}

/// `claude.models` params (X105): the workspace whose Claude profile to ask
/// in; none for the default profile.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct ClaudeModels {
    #[serde(default)]
    pub workspace: Option<String>,
}

/// `claude.usage` params (X115): the workspace whose Claude profile to ask
/// in, none for the default one; `refresh` asks Claude again unless its
/// answer is only seconds old.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct ClaudeUsageAsk {
    #[serde(default)]
    pub workspace: Option<String>,
    #[serde(default)]
    pub refresh: bool,
}

/// `claude.commands` params (X111): the project whose folder Claude starts
/// in, and the workspace whose Claude profile it uses.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ClaudeCommands {
    pub project_id: String,
    #[serde(default)]
    pub workspace: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ChatSettings {
    pub id: TerminalId,
    #[serde(default)]
    pub model: Option<String>,
    #[serde(default)]
    pub effort: Option<String>,
    /// Claude permission mode, see `ChatState::mode`.
    #[serde(default)]
    pub mode: Option<String>,
}

/// `chat.item` event payload.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ChatItemEvent {
    pub id: TerminalId,
    pub item: crate::types::ChatItem,
}

/// `chat.state` event payload: everything except the items.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ChatStateEvent {
    pub id: TerminalId,
    pub state: crate::types::ChatState,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct MobileSetEnabled {
    pub enabled: bool,
}

/// What paired: a phone (X39) or another Mac's app (X57).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DeviceKind {
    #[default]
    Phone,
    Desktop,
    /// A cloud machine the central host made (X63): worker methods only.
    Cloud,
}

/// A paired device (X39, X57).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct MobileDevice {
    pub id: String,
    pub name: String,
    /// Devices paired before X57 are phones.
    #[serde(default)]
    pub kind: DeviceKind,
    pub created_at: u64,
    pub last_seen: Option<u64>,
    pub connected: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct MobileStatus {
    pub enabled: bool,
    pub port: u16,
    /// Tailscale runs and reports an address this machine's interfaces have.
    /// Also true while access is on and Tailscale has not been asked yet,
    /// with nothing listening, which Settings shows as "Starting…".
    pub tailscale: bool,
    /// No `tailscale` command was found to ask (X39): Settings says that
    /// instead of "not running".
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub tailscale_missing: bool,
    /// Its Tailscale addresses.
    pub addresses: Vec<String>,
    /// Where the listener is bound, `ip:port`; empty while off or without Tailscale.
    pub listening: Vec<String>,
    pub host: String,
    pub devices: Vec<MobileDevice>,
}

/// `mobile.pair_start` params: what the code pairs (a phone by default).
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct MobilePairStart {
    #[serde(default)]
    pub kind: DeviceKind,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct MobilePairing {
    pub code: String,
    /// `moonlet://pair?v=1&host=…&addr=…&code=…`, what the QR code holds.
    pub url: String,
    pub expires_at: u64,
    pub addresses: Vec<String>,
    pub host: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct MobileHost {
    pub id: String,
    pub label: String,
}

/// Where a worker's link goes (X41): the central host's label, its tailnet
/// listener's `ip:port` addresses, and the device token this Mac got when it
/// paired with it.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct LinkCentral {
    pub name: String,
    pub addrs: Vec<String>,
    pub token: String,
}

/// [`LinkCentral`] as `link.get` shows it: never the token.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct LinkCentralInfo {
    pub name: String,
    pub addrs: Vec<String>,
}

/// `link.pair` params: the central host to pair with, and a pairing code
/// from it. The token the pairing gives stays on this machine.
#[derive(Debug, Clone, Deserialize, Serialize)]
pub struct LinkPair {
    pub central: LinkCentralInfo,
    pub code: String,
}

/// This machine as a worker. `id` never changes once made.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct LinkWorker {
    pub id: String,
    pub name: String,
    pub enabled: bool,
    /// How many routed commands this machine runs at once (X62).
    #[serde(default = "default_slots")]
    pub slots: u32,
    /// A cloud machine that joined with `moonletd join` (X63).
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub cloud: bool,
}

/// A worker's slots unless set (X62).
pub fn default_slots() -> u32 {
    2
}

/// `link.set` params. An absent field stays as it is; `central: null`
/// clears the central host.
#[derive(Debug, Clone, Default, Deserialize, Serialize)]
pub struct LinkSet {
    #[serde(default, deserialize_with = "present", skip_serializing_if = "Option::is_none")]
    pub central: Option<Option<LinkCentral>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub worker: Option<LinkWorkerSet>,
}

/// `peer.call` (X89).
#[derive(Debug, Clone, PartialEq, Deserialize, Serialize)]
pub struct PeerCall {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub to: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub from: Option<String>,
    pub method: String,
    #[serde(default)]
    pub params: serde_json::Value,
}

/// `worker.status` (X89): a central host as a candidate for a member's
/// routed command.
#[derive(Debug, Clone, PartialEq, Deserialize, Serialize)]
pub struct WorkerStatus {
    pub id: String,
    pub name: String,
    /// It takes other hosts' heavy commands.
    pub heavy: bool,
    pub os: String,
    pub cores: u32,
    pub load: f64,
    pub slots: u32,
    /// Routed commands it runs now, for anyone.
    pub used: u32,
    /// The central host's round trip to it, for a member reached through
    /// it (`worker.peers`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub rtt_ms: Option<u64>,
    /// One of the project's cloud machines (X89, X63).
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub cloud: bool,
}

/// `worker.peers` (X89): with the project's identity, its ready cloud
/// machines are listed too.
#[derive(Debug, Clone, Default, PartialEq, Deserialize, Serialize)]
pub struct WorkerPeers {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub identity: Option<crate::types::ProjectIdentity>,
}

/// `cloud.overflow` (X89): a member found no free machine for a command
/// of the project with this identity.
#[derive(Debug, Clone, PartialEq, Deserialize, Serialize)]
pub struct CloudOverflow {
    pub identity: crate::types::ProjectIdentity,
    /// The member's session asked for the cloud: a machine starts whether
    /// the project's overflow is on or not, and the answer names it.
    #[serde(default)]
    pub asked: bool,
}

/// `worker.settings.set` (X89): a field left out stays as it is.
#[derive(Debug, Clone, Default, PartialEq, Deserialize, Serialize)]
pub struct WorkerSettingsSet {
    pub worker: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub heavy: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub slots: Option<u32>,
}

/// A member's worker settings (X89): whether it takes other hosts' heavy
/// commands, and how many routed commands it runs at once.
#[derive(Debug, Clone, PartialEq, Deserialize, Serialize)]
pub struct WorkerSettingsEntry {
    pub worker: String,
    pub name: String,
    pub heavy: bool,
    pub slots: u32,
}

#[derive(Debug, Clone, Default, Deserialize, Serialize)]
pub struct LinkWorkerSet {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub enabled: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    /// From 1 to 64 (X62).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub slots: Option<u32>,
}

/// The link's state: `off`, or one of the host statuses of `moonlet-link`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum LinkState {
    Off,
    Connecting,
    Connected { since: u64 },
    Reconnecting,
    NeedsUpdate { daemon_version: String },
    /// The central host no longer accepts this Mac: pair it again.
    Refused,
    Error { message: String },
}

/// `link.get`: the settings without the token, and the state.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct LinkInfo {
    pub central: Option<LinkCentralInfo>,
    pub worker: LinkWorker,
    pub state: LinkState,
    /// Since when the link to the central host has been down (ms), while
    /// it is (X73).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub unreachable_since: Option<u64>,
}

/// One of a worker's projects, as its central host sees it.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct WorkerProject {
    pub identity: crate::types::ProjectIdentity,
    pub path: String,
}

/// `account.sync` params (X68): what the member has seen, and changes it
/// believes the central host lacks.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct AccountSync {
    #[serde(default)]
    pub version: BTreeMap<String, u64>,
    #[serde(default)]
    pub changes: Vec<crate::types::Change>,
    /// The member's clock when it sent this, in ms, so the central host can
    /// say whose clock looks wrong. A member from before this field sends
    /// none.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub now_ms: Option<u64>,
    /// The member's own changes, made for its app, that it asks the central
    /// host to make its own: a change to a project's approved heavy
    /// commands or copied files counts on the other members only once the
    /// central host made it (X89, X74). A central host from before ignores
    /// them, and a member from before sends none.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub asks: Vec<crate::types::ChangeRef>,
}

/// `account.sync`'s reply: the changes the member lacks, and what the
/// central host has seen, so the member can send what it lacks.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct AccountSynced {
    pub changes: Vec<crate::types::Change>,
    pub version: BTreeMap<String, u64>,
    /// The account the central host shares, which its members share too.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub account: Option<String>,
    /// The central host's clock when it answered, in ms: a member says when
    /// the two clocks are far off, and while the central host's is more
    /// than a day ahead, asks only for what is new. A central host from
    /// before this field sends none.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub now_ms: Option<u64>,
    /// True when `changes` holds only part of what the member lacks, as
    /// all of it would not fit one frame: the member asks again from a
    /// version past them ([`ACCOUNT_PAGE_BYTES`]). A central host from
    /// before pages sends none, and a member from before them takes the
    /// part and gets the rest at its next exchanges.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub more: bool,
}

/// How many bytes of changes, as JSON, one `account.sync` request or reply
/// holds at most (X68): a frame's limit less room for the rest of the
/// message, so a log of any size still syncs, a part at a time.
pub const ACCOUNT_PAGE_BYTES: usize = crate::MAX_FRAME_LEN - 1024 * 1024;

/// `account.get` (X68): the account this host shares, named after the
/// worker id of the central host that holds it (this host's own when it has
/// none), and its central host's name.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct AccountInfo {
    pub account: String,
    pub central: Option<String>,
    /// Hosts of the account whose clock is a minute or more off from this
    /// host's, by their last `account.sync`: on a member, its central host;
    /// on a central host, its members. Absent when none is.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub clocks: Vec<ClockOff>,
    /// Why this member's account does not sync with its central host now,
    /// for the sidebar; absent while it does. `too_large`: what the central
    /// host would send does not fit one message, as from a central host
    /// from before pages with a log past 16 MiB, so the member asks again
    /// only on its next link.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub not_syncing: Option<String>,
}

/// A host whose clock is off from this host's (X68): changes stamped more
/// than a day past a member's clock are refused, so a clock that far off
/// keeps changes from reaching the others.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ClockOff {
    /// Its worker id.
    pub worker: String,
    /// Its name, as the account knows it.
    pub name: String,
    /// How far its clock is ahead of this host's, to the minute; negative
    /// when it is behind.
    pub ahead_ms: i64,
}

/// `account.changed` (X68).
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct AccountChanged {
    pub changes: Vec<crate::types::Change>,
}

/// `worker.credential` params.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct WorkerCredential {
    /// The token asking stops working once the new one is first used: it
    /// was the link's alone. False when this Mac's app holds it too.
    #[serde(default)]
    pub replace: bool,
    /// The asking Mac's worker id: the only one the link registers
    /// (X142 6c-register). None from a build before it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub worker: Option<String>,
}

/// `worker.credential` result: a token that only links a member.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct WorkerCredentialGiven {
    pub token: String,
}

/// `worker.sleep` params (X73): `asleep` at the sleep notice, before the
/// member sends anything else; not at the wake, before it asks who owns its
/// sessions.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct WorkerSleep {
    pub asleep: bool,
}

/// `worker.register` params, sent again on every link.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct WorkerRegister {
    pub id: String,
    pub name: String,
    /// `macos` or `linux`.
    pub os: String,
    /// `arm64` or `x86_64`.
    pub arch: String,
    pub cores: u32,
    pub version: String,
    pub projects: Vec<WorkerProject>,
    /// How many routed commands it runs at once (X62).
    #[serde(default = "default_slots")]
    pub slots: u32,
    /// It takes heavy commands: **Use this Mac for heavy commands** is on.
    /// A worker linked only for live copies does not (X62).
    #[serde(default)]
    pub heavy: bool,
    /// It runs other members' commands, and routes its own, through its
    /// central host (`peer.call`, X89). Absent from a member before X89.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub peer: bool,
    /// It keeps synced folders (`folder.*`, X142 6c): a member's Mac from
    /// 6c on, never a cloud machine. In the central host's reply to
    /// `worker.register`, the central host keeps them too.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub synced_folders: bool,
}

/// A linked worker in `worker.list`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct WorkerInfo {
    #[serde(flatten)]
    pub worker: WorkerRegister,
    pub connected_since: u64,
    /// The last `worker.ping` round trip; none before the first.
    pub rtt_ms: Option<u64>,
    /// The 1-minute load average from the last `worker.ping` answer (X62).
    #[serde(default)]
    pub load: Option<f64>,
    /// Routed commands it runs now, for any host, from the last
    /// `worker.ping` answer (X89).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub used: Option<u32>,
    /// What it runs for other hosts, from the last `worker.ping` (X89).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub running: Vec<Serving>,
}

/// `sync.start` params: the session's id on the central host.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SyncStart {
    pub session: String,
}

/// Names one of this Mac's copies.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct CopyRef {
    pub copy: String,
}

/// Where a copy is.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum CopyState {
    Copying,
    InSync,
    Syncing { files: u32 },
    /// The link is down; changes made here sync when it is back.
    Waiting,
    /// Waits for `sync.retry`: `reason` is shown after "Paused: ".
    Paused { reason: String },
}

/// The setup script in a copy (X60, "Setup in the copy").
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct CopySetup {
    pub state: SetupState,
    /// The command, exactly as the copy's `.moonlet/config.toml` has it
    /// now; the one running while it runs.
    pub command: String,
    /// Whether `command` was approved for this project on this central
    /// host, so **Run setup again** asks first when it was not.
    #[serde(default)]
    pub approved: bool,
}

/// Where a copy's setup is.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum SetupState {
    /// Waits for the user to approve this exact command.
    NeedsApproval,
    Running,
    Done,
    /// It exited with `exit`; -1 when a signal or a restart ended it.
    Failed { exit: i32 },
    Skipped,
}

/// Names a project on the central host by its identity (X41).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SyncProject {
    pub identity: crate::types::ProjectIdentity,
}

/// `sync.project_set` params.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SyncProjectSet {
    pub identity: crate::types::ProjectIdentity,
    pub keep_new: bool,
}

/// This Mac's choices for a project on the central host.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ProjectSync {
    /// New sessions in the project are kept in sync with this Mac.
    pub keep_new: bool,
}

/// `sync.run_setup` params: the command the user approved.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SyncRunSetup {
    pub copy: String,
    pub command: String,
}

/// Commits each side has that the other lacks.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Diverged {
    pub ahead: u32,
    pub behind: u32,
}

/// A live copy on this Mac of a session on its central host.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Copy {
    pub id: String,
    /// The central host's name, such as `studio-mini`.
    pub host: String,
    /// The session's id on the central host.
    pub session: String,
    /// Where the copy is on this Mac; empty until it is made.
    pub path: String,
    pub state: CopyState,
    pub setup: Option<CopySetup>,
    /// Paths that differ between the two sides, sorted.
    pub differs: Vec<String>,
    /// Files too big to sync, which stay on each machine.
    pub too_big: Vec<String>,
    pub diverged: Option<Diverged>,
}

/// `sync.open`: a worker starts a copy of `session`, under the id it chose.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SyncOpen {
    pub copy: String,
    pub session: String,
    /// A routing copy (X62) syncs only at a run's fences.
    #[serde(default)]
    pub kind: CopyKind,
}

/// A live copy the user keeps (X60), or a routing copy a worker runs heavy
/// commands in (X62).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CopyKind {
    #[default]
    Live,
    Run,
}

/// What a worker needs to make a copy.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SyncOpened {
    /// The session's worktree on the central host.
    pub path: String,
    pub branch: String,
    pub head: String,
    /// The session's name and its project's.
    pub name: String,
    pub project: String,
    pub identity: crate::types::ProjectIdentity,
    /// The project's origin URL without a password or token.
    pub origin_url: Option<String>,
}

/// `sync.fetch`: the objects the worker has, so they are left out. With
/// `again`, a made copy asks the central host to send its state as an
/// update instead, as after `sync.retry`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SyncFetch {
    pub copy: String,
    pub have: Vec<String>,
    #[serde(default)]
    pub again: bool,
}

/// `design.offer`: a snapshot's tree and, in `pack` (a transfer id), the
/// objects of it the central host lacks (X71).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct DesignOffer {
    pub tree: String,
    #[serde(default)]
    pub pack: Option<u32>,
}

/// A synced folder (X142 6c): its kind (`wiki`) and workspace id.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct FolderRef {
    pub kind: String,
    pub workspace: String,
}

/// `folder.offer`: the folder, and the size and transfer id of the pack
/// the member sends once the central host said yes.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct FolderOffer {
    #[serde(flatten)]
    pub folder: FolderRef,
    pub size: u64,
    pub transfer: u32,
}

/// `folder.put`: the folder, and the transfer its offer declared.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct FolderPut {
    #[serde(flatten)]
    pub folder: FolderRef,
    pub transfer: u32,
}

/// `folder.fetch`: the folder, and the blobs (hex SHA-256) the member
/// holds already.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct FolderFetch {
    #[serde(flatten)]
    pub folder: FolderRef,
    #[serde(default)]
    pub have: Vec<String>,
    /// The transfer the head comes under, one the member named from the
    /// ids a receiver names ([`crate::RECEIVER_NAMED`]), so it holds that
    /// pack to the size it expects from its first byte.
    pub transfer: u32,
}

/// The days the central host keeps copies of a folder for, newest first.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct FolderDays {
    pub days: Vec<FolderDay>,
}

/// One day's copy: its day (`YYYY-MM-DD`) and the digest of its pages.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct FolderDay {
    pub day: String,
    pub digest: String,
}

/// `folder.day`: the folder, the day, and the transfer the copy comes
/// under, one the member named ([`crate::RECEIVER_NAMED`]).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct FolderDayFetch {
    #[serde(flatten)]
    pub folder: FolderRef,
    pub day: String,
    pub transfer: u32,
}

/// The head a `folder.fetch` asked for, as a bundle in `pack` (a transfer
/// id).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct FolderFetched {
    pub pack: u32,
}

/// `design.move`: the item to own here.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct DesignMove {
    pub workspace: String,
    /// `system` or `design`.
    pub kind: String,
    pub slug: String,
    #[serde(default)]
    pub force: bool,
}

/// `design.share`: the workspace design to share with every workspace (X95).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct DesignShare {
    pub workspace: String,
    pub slug: String,
}

/// `design.unshare`: the shared design (`workspace` is `library`) and the
/// workspace it moves into (X95).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct DesignUnshare {
    pub workspace: String,
    pub slug: String,
    pub into: String,
}

/// `design.fetch`: a tree, and the trees the member's copies hold already.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct DesignFetch {
    pub tree: String,
    #[serde(default)]
    pub have: Vec<String>,
}

/// The objects a `design.fetch` asked for, in `pack` (a transfer id), or
/// none when nothing is missing.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct DesignFetched {
    pub pack: Option<u32>,
}

/// The session's files (`tree`) and commit (`head`) now; their objects
/// come in `pack`, a transfer id, or none when nothing is missing.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SyncFetched {
    pub tree: String,
    pub head: String,
    pub too_big: Vec<String>,
    pub pack: Option<u32>,
    /// The pack holds `head` without its parents: a cloud machine gets no
    /// older history (X63).
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub shallow: bool,
}

/// `sync.update`: the central host's files and commit, against the base
/// it last agreed on with the worker. The worker reconciles against its
/// own base, which wins when a lost reply left the two apart.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SyncUpdate {
    pub copy: String,
    pub base: String,
    pub tree: String,
    pub head: String,
    pub too_big: Vec<String>,
    pub pack: Option<u32>,
    /// Set when the session is not on its branch: the branch it is on, or
    /// empty for a detached `HEAD`. The copy then pauses until an update
    /// without it, and `tree` and `head` are not applied.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub off_branch: Option<String>,
}

/// Whether the worker took an update. It takes one only when its files are
/// still the base; otherwise it keeps `tree`, its own files, and offers
/// them ([`SyncOffer`]) for the central host to reconcile.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SyncUpdated {
    pub applied: bool,
    /// The worker's files, when it could look: not while it was busy.
    pub tree: Option<String>,
}

/// Which side's version a differing path keeps.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Keep {
    Central,
    Worker,
}

/// `sync.resolve`: `path` of `copy` takes `keep`'s version on both sides.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SyncResolve {
    pub copy: String,
    pub path: String,
    pub keep: Keep,
}

/// One path resolved in a [`SyncOffer`].
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Resolution {
    pub path: String,
    pub keep: Keep,
}

/// `sync.offer`: the worker's files (`tree`) and commit (`head`) against
/// its base. Objects the base lacks come in `pack`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SyncOffer {
    pub copy: String,
    pub base: String,
    pub tree: String,
    pub head: String,
    pub too_big: Vec<String>,
    pub pack: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub resolve: Option<Resolution>,
}

/// The central host's reconcile of an offer: the worker goes from `from`,
/// the tree it offered, to `tree`, and both keep `base`. `differs` lists
/// the paths each side keeps its own version of; `pack` brings the
/// objects the worker lacks.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SyncOffered {
    pub from: String,
    pub tree: String,
    pub base: String,
    pub head: String,
    pub differs: Vec<String>,
    pub too_big: Vec<String>,
    pub pack: Option<u32>,
}

/// `sync.changed`: a copy, and the paths that started to differ with this
/// change, so the app notifies each once.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct CopyChanged {
    #[serde(flatten)]
    pub copy: Copy,
    #[serde(default)]
    pub newly_differing: Vec<String>,
    /// Set when the copy is gone from this Mac.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub removed: Option<CopyRemoved>,
}

/// Why a copy went, and what of it was saved.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct CopyRemoved {
    pub reason: CloseReason,
    #[serde(flatten)]
    pub saved: SyncStopped,
}

/// What `sync.stop` saved: files that differed or had not synced yet,
/// relative to `folder`, sorted. Empty when nothing would have been lost.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
pub struct SyncStopped {
    pub folder: String,
    pub leftovers: Vec<String>,
}

/// Why a copy went: `stopped` (`sync.stop`) or `archived` (its session
/// went away).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum CloseReason {
    Stopped,
    Archived,
}

/// The central host's session is going away.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SyncClosing {
    pub copy: String,
    pub reason: CloseReason,
}

/// `heavy.get` params.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct HeavyGet {
    pub project: String,
}

/// `heavy.set` params.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct HeavySet {
    pub project: String,
    pub heavy: crate::types::HeavyConfig,
}

/// `heavy.approve` params: `project` on the central host, the lists as the
/// user saw them.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct HeavyApprove {
    /// A project on this machine, the central host.
    #[serde(default)]
    pub project: Option<String>,
    /// A project of this machine's central host, approved for this worker.
    #[serde(default)]
    pub identity: Option<crate::types::ProjectIdentity>,
    pub commands: Vec<String>,
    pub env: Vec<String>,
}

/// What the user approved of a project's heavy commands: the exact
/// commands and `env` names, together.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct HeavyApproval {
    pub commands: Vec<String>,
    pub env: Vec<String>,
}

/// A project's heavy commands as its config has them, and the approval.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct HeavyInfo {
    pub config: crate::types::HeavyConfig,
    pub approved: Option<HeavyApproval>,
    /// Why `[heavy]` cannot be used as written; nothing is routed then.
    pub error: Option<String>,
    /// The approval is kept in the account, so it holds on every member
    /// (X89); false on a host that shares no account, or from before X89.
    #[serde(default)]
    pub account: bool,
}

/// `exec.route` params, from moonlet's `PreToolUse` hook.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ExecRoute {
    pub session: String,
    pub command: String,
    pub cwd: String,
    /// The tool call's id, so the app can match the call to its job.
    #[serde(default)]
    pub tool_use_id: Option<String>,
    /// The hook puts [`ExecRouted::line`] around `moonlet exec`. A hook
    /// from before sends false, and gets `route: true` only for a command
    /// alone, which it puts after `moonlet exec --` as it is.
    #[serde(default)]
    pub lines: bool,
}

/// `exec.route`'s answer. `reason` says why a call stays where it is:
/// `no_session`, `outside_worktree`, `invalid_config`, `not_heavy`,
/// `form` (a heavy command in a line moonlet does not route),
/// `not_approved`, `env_not_approved` or `claude_rule`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ExecRouted {
    pub route: bool,
    pub reason: Option<String>,
    /// For a routed line that is more than its command: what the agent's
    /// shell runs around `moonlet exec`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub line: Option<RoutedLine>,
    /// What to tell the agent about a line that stays here, the first time
    /// in the session for its reason.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub note: Option<String>,
}

/// A routed line: `before`, then `moonlet exec `, `args`, `-- `, then
/// `command`, then `after`. Every word in it is quoted for the shell.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct RoutedLine {
    pub before: String,
    /// `moonlet exec`'s options, such as `--env CI=1 `: the line's
    /// variables, for the command alone.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub args: String,
    pub command: String,
    pub after: String,
}

/// A line with a heavy command that ran on the session's host, not
/// through moonlet, and why.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct JobStayed {
    pub session: String,
    pub at: u64,
    pub command: String,
    pub why: String,
}

/// `exec.run` params, from `moonlet exec`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ExecRun {
    pub session: String,
    /// The words the shell gave `moonlet exec`.
    pub argv: Vec<String>,
    pub cwd: String,
    /// `moonlet exec`'s environment. Only the project's approved `env`
    /// names are taken from it.
    #[serde(default)]
    pub env: BTreeMap<String, String>,
    #[serde(default)]
    pub tool_use_id: Option<String>,
    /// The host the command names, by name or worker id, as written
    /// (X144). An older daemon ignores it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub on: Option<String>,
}

/// `exec.run`'s answer.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ExecRunStarted {
    pub run: u32,
    /// The machine the command runs on.
    pub host: String,
}

/// `job.run_on` params (X144).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct JobRunOn {
    pub job: String,
    /// By name or worker id, or `this` for the session's host.
    pub host: String,
}

/// `session.set_heavy_host` params (X144): `host` by name or worker id,
/// `this` for the session's own, `null` for none.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SessionSetHeavyHost {
    pub session: String,
    #[serde(default)]
    pub host: Option<String>,
}

/// `exec.cancel` params.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ExecCancel {
    pub run: u32,
}

/// `exec.exited` data. `status` is the command's exit status, 128 + N for
/// one ended by signal N.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ExecExited {
    pub run: u32,
    pub status: i32,
    /// The job's whole output as plain text, for an agent whose tool
    /// result was cut short (X90). None from a daemon before X90.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub log: Option<String>,
}

/// `exec.prepare` params.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ExecPrepare {
    pub session: String,
    /// The project's setup command, from the main checkout of the host
    /// that routes the command (X90, X89): a routing copy made from git
    /// may have no `.moonlet/config.toml` of its own. The runner still
    /// asks the user before it runs a command it was not approved for.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub setup: Option<String>,
    /// The session's project, by identity (X89): a central host passes a
    /// member's command on to a cloud machine of that project only.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub identity: Option<crate::types::ProjectIdentity>,
    /// The session's name, which a central host shows for a member's
    /// command it passes on to a cloud machine.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub session_name: Option<String>,
    /// The files the setup reads, from the same main checkout as `setup`:
    /// its `setup_inputs`, when it has the key.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub setup_inputs: Option<Vec<String>>,
    /// Asked again once the copy holds the fence's files (2026-11-19): the
    /// runner runs the setup again first when what it reads changed since
    /// it last ran there, and answers `setup_running` until it ends. A
    /// runner from before ignores it and answers as for the first ask.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub fence: Option<ExecFence>,
}

/// The session's files and commit a routing copy was just brought to.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ExecFence {
    pub tree: String,
    pub head: String,
}

/// A routing copy's setup the user is asked to approve, as for a live
/// copy (X60): `sync.run_setup` or `sync.skip_setup` answers it; one on
/// another member (`on`), `exec.answer_setup`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ExecSetup {
    /// The routing copy here, or the account's setup record of the
    /// member `on` names.
    pub copy: String,
    /// The session's host's name; empty for another member's setup.
    pub host: String,
    pub project: String,
    pub command: String,
    /// The member whose setup it is, by its name, when not this one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub on: Option<String>,
    /// How the setup failed, when it ran and failed, rather than waits for
    /// approval. Only with `exec.setups {all: true}`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub failed: Option<SetupFailed>,
    /// Another member's setup whose command is approved for the account by
    /// now: it runs there once that member hears of it, unasked.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub approved: bool,
}

/// How a setup failed: its exit status (-1 when a signal or a restart
/// ended it) and the first line of its output.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SetupFailed {
    pub exit: i32,
    #[serde(default)]
    pub line: String,
}

/// `exec.setups` params.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct ExecSetups {
    #[serde(default)]
    pub all: bool,
}

/// `exec.answer_setup` params: `run` approves `command`, which must be the
/// one setup record `id` holds, for every member, and runs a failed one
/// again; otherwise the setup is skipped there.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ExecAnswerSetup {
    pub id: String,
    pub command: String,
    pub run: bool,
}

/// The worker's routing copy of a session, and whether it can run.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ExecPrepared {
    pub copy: String,
    /// `ready`, `making`, `setup_pending`, `setup_failed` (with the
    /// failure as `reason`) or `failed`; to an ask with `fence`, also
    /// `setup_running`, with why it runs again as `reason`.
    pub state: String,
    #[serde(default)]
    pub reason: Option<String>,
    /// The routing copy's folder.
    #[serde(default)]
    pub path: Option<String>,
}

/// `exec.start` params.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ExecStart {
    pub run: u32,
    pub copy: String,
    pub argv: Vec<String>,
    /// The working directory, relative to the worktree.
    pub cwd: String,
    pub env: BTreeMap<String, String>,
    /// The fence: the session's files and commit the copy must hold.
    pub tree: String,
    pub head: String,
    /// The session's worktree on the central host, which the copy's path
    /// is replaced with in output.
    pub session_path: String,
    /// Ignored paths brought back after the run.
    #[serde(default)]
    pub outputs: Vec<String>,
    /// The session's name, for the runner's list of what it runs (X89).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub session_name: Option<String>,
}

/// A command a host runs for another host (X89): the host whose session
/// it is, the session's name, the command and when it started (ms).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Serving {
    pub host: String,
    pub session: String,
    pub command: String,
    pub started_at: u64,
}

/// `exec.done` params: `tree` and `head` are the copy's after the run.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ExecDone {
    pub run: u32,
    pub copy: String,
    pub status: i32,
    pub tree: String,
    pub head: String,
    pub pack: Option<u32>,
    /// A tree of the run's `outputs`, in the same pack.
    #[serde(default)]
    pub outputs: Option<String>,
}

/// What the central host took from a run.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct ExecBrought {
    /// Files that changed on the central host during the run as well; the
    /// run's versions are saved in `folder`.
    pub leftovers: Vec<String>,
    pub folder: Option<String>,
    /// Lines for the run's output, such as an `outputs` path not brought
    /// back.
    #[serde(default)]
    pub notes: Vec<String>,
    /// The files the run changed in the session.
    #[serde(default)]
    pub files: Vec<JobFile>,
    /// The `outputs` paths brought back.
    #[serde(default)]
    pub outputs: Vec<JobBytes>,
}

/// `job.list` and `job.stop_all` params.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct JobList {
    pub session: String,
}

/// A job by id.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct JobRef {
    pub job: String,
}

/// `job.output` params: the output from byte `from` of the stored file.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct JobOutputGet {
    pub job: String,
    #[serde(default)]
    pub from: u64,
}

/// Part of a job's output: `stream` 1 is stdout, 2 stderr.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct JobChunk {
    pub stream: u8,
    pub text: String,
}

/// `job.output`'s answer: `next` is where to ask from next; `more` says
/// the stored output goes on past it.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct JobOutput {
    pub chunks: Vec<JobChunk>,
    pub next: u64,
    pub more: bool,
}

/// `job.output` event data.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct JobOutputEvent {
    pub job: String,
    pub session: String,
    pub chunks: Vec<JobChunk>,
}

/// A routed command of a session (X62).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Job {
    pub id: String,
    pub session: String,
    /// The command as the agent wrote it.
    pub command: String,
    /// The Bash tool call it came from, so the chat can find its row.
    #[serde(default)]
    pub tool_use_id: Option<String>,
    pub state: JobState,
    pub started_at: u64,
    #[serde(default)]
    pub ended_at: Option<u64>,
    #[serde(default)]
    pub phases: Vec<JobPhase>,
    #[serde(default)]
    pub timeline: Vec<JobEvent>,
    /// Where it runs or ran, as the machine was at the start.
    #[serde(default)]
    pub worker: Option<JobWorker>,
    /// Files the run changed in the session, with lines added and removed.
    #[serde(default)]
    pub brought: Vec<JobFile>,
    /// `outputs` paths brought back, with their sizes.
    #[serde(default)]
    pub outputs: Vec<JobBytes>,
    /// Files that changed on the central host during the run as well.
    #[serde(default)]
    pub leftovers: Vec<String>,
    #[serde(default)]
    pub leftovers_folder: Option<String>,
    /// Names of the variables passed to the worker; never their values.
    #[serde(default)]
    pub env: Vec<String>,
    /// Test results or the first compiler error of the last run.
    #[serde(default)]
    pub summary: Option<String>,
    /// Bytes of output kept.
    #[serde(default)]
    pub output_bytes: u64,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum JobState {
    /// For a cloud machine to start (X63), or, with `slot`, for a free
    /// slot on any host it could run on (X62).
    Waiting {
        r#for: String,
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        slot: bool,
    },
    Running { worker: String },
    BringingBack,
    Done { exit: i32 },
    /// Stopped from the Jobs panel or `moonlet exec`'s signal.
    Stopped { exit: i32 },
    /// The central host's daemon stopped during it.
    Lost,
}

/// One step of a job, with how long it took once it is over.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct JobPhase {
    pub name: String,
    #[serde(default)]
    pub took_ms: Option<u64>,
}

/// Something that happened to a job.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct JobEvent {
    pub at: u64,
    pub text: String,
    #[serde(default)]
    pub detail: Option<String>,
}

/// The machine a job runs on: `kind` is `mac`, `host`, `central` or
/// `cloud`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct JobWorker {
    pub name: String,
    pub kind: String,
    pub load: f64,
    pub cores: u32,
    /// The slot it took, from 1, of `slots`.
    pub slot: u32,
    pub slots: u32,
    #[serde(default)]
    pub rtt_ms: Option<u64>,
    /// The routing copy's folder on that machine.
    #[serde(default)]
    pub copy: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct JobFile {
    pub path: String,
    pub added: u64,
    pub removed: u64,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct JobBytes {
    pub path: String,
    pub bytes: u64,
}

/// `exec.status`'s answer.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ExecStatus {
    /// This machine.
    pub host: ExecHost,
    /// Routed commands going on, wherever they run.
    pub running: Vec<ExecRunning>,
    /// Workers skipped for a project's commands in the last hour, and why.
    pub skips: Vec<ExecSkip>,
    /// Commands this machine runs for its central host.
    pub routed: u32,
    /// Commands this machine runs for other hosts, for whom (X89).
    #[serde(default)]
    pub serving: Vec<Serving>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ExecHost {
    pub name: String,
    pub os: String,
    pub cores: u32,
    pub load: Option<f64>,
    pub slots: u32,
    /// Its slots in use, by its own sessions' commands and other hosts'
    /// (X62, 2026-11-19; before, its own sessions' only).
    pub used: u32,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ExecRunning {
    pub job: String,
    pub session: String,
    pub command: String,
    /// The machine's name.
    pub worker: String,
    pub started_at: u64,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ExecSkip {
    /// The worker's id.
    pub worker: String,
    /// The project's name.
    pub project: String,
    /// `not_approved`, `missing_tool`, `setup_pending`, `busy`, `not_fenced`
    /// or another refusal.
    pub reason: String,
    /// The worker's words, such as `missing pnpm`.
    #[serde(default)]
    pub detail: Option<String>,
}

/// A project's cloud setting (X63), by its identity in `cloud.json`.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
pub struct ProjectCloud {
    /// Start a machine when every worker is busy.
    #[serde(default)]
    pub overflow: bool,
    pub provider: String,
    #[serde(rename = "type")]
    pub kind: String,
    pub location: String,
    pub image: String,
}

/// A settings field of a cloud provider, for the form the app builds.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct CloudField {
    pub name: String,
    pub label: String,
    pub secret: bool,
    pub help: String,
}

/// A cloud provider moonlet knows.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct CloudKind {
    pub id: String,
    pub label: String,
    pub fields: Vec<CloudField>,
    /// It bills every started this many seconds (3600: by the hour).
    #[serde(default)]
    pub billing_unit_secs: u64,
}

/// The Tailscale OAuth client, as `cloud.get` shows it.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
pub struct CloudTailscale {
    /// How machines get their key: from the OAuth client, or the pasted
    /// auth key.
    #[serde(default)]
    pub mode: TailscaleMode,
    pub client_id: String,
    pub has_client_secret: bool,
    #[serde(default)]
    pub has_auth_key: bool,
    pub tag: String,
}

/// How cloud machines get a Tailscale key (X63).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TailscaleMode {
    /// A one-off key for each machine, minted with the OAuth client.
    #[default]
    Oauth,
    /// One reusable key the user pasted.
    AuthKey,
}

/// `cloud.get`: the settings. A secret field `x` of a provider shows as
/// `has_x: true`, never its value.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct CloudInfo {
    pub host_id: String,
    pub providers: BTreeMap<String, BTreeMap<String, serde_json::Value>>,
    pub tailscale: CloudTailscale,
    pub idle_minutes: u32,
    pub max_machines: u32,
    pub max_hours_month: u32,
    pub projects: BTreeMap<String, ProjectCloud>,
    /// The providers on offer.
    pub kinds: Vec<CloudKind>,
    /// The central host's tailnet addresses, `ip:port`, where its machines
    /// pair; empty while it takes no tailnet connections.
    #[serde(default)]
    pub listening: Vec<String>,
    /// The port it listens on for the tailnet, also while that is off.
    #[serde(default)]
    pub port: u16,
}

/// The Tailscale part of `cloud.set`; a field left out keeps its value.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
pub struct CloudTailscaleSet {
    #[serde(default)]
    pub mode: Option<TailscaleMode>,
    #[serde(default)]
    pub auth_key: Option<String>,
    #[serde(default)]
    pub client_id: Option<String>,
    #[serde(default)]
    pub client_secret: Option<String>,
    #[serde(default)]
    pub tag: Option<String>,
}

/// `cloud.set`: what changes. A provider or project set to null is removed;
/// a provider's field set to null is removed.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
pub struct CloudSet {
    #[serde(default)]
    pub providers: Option<BTreeMap<String, Option<BTreeMap<String, Option<String>>>>>,
    #[serde(default)]
    pub tailscale: Option<CloudTailscaleSet>,
    #[serde(default)]
    pub idle_minutes: Option<u32>,
    #[serde(default)]
    pub max_machines: Option<u32>,
    #[serde(default)]
    pub max_hours_month: Option<u32>,
    #[serde(default)]
    pub projects: Option<BTreeMap<String, Option<ProjectCloud>>>,
}

/// `link.join`: what `moonletd join` was given (X63).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct LinkJoin {
    /// The central host's tailnet addresses.
    pub addrs: Vec<String>,
    pub code: String,
    /// The machine's name.
    pub name: String,
}

/// `worker.step`: a cloud machine's startup step, as the worker sees it.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct WorkerStep {
    /// `machine_setup` or `copy`.
    pub step: String,
    /// `running`, `done` or `failed`.
    pub state: String,
    #[serde(default)]
    pub took_ms: Option<u64>,
    #[serde(default)]
    pub error: Option<String>,
}

/// A startup step of a cloud machine.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct CloudStep {
    /// `created`, `tailnet`, `installed`, `paired`, `machine_setup` or `copy`.
    pub step: String,
    /// What the user reads: "Created at Hetzner".
    pub label: String,
    /// `pending`, `running`, `done` or `failed`.
    pub state: String,
    #[serde(default)]
    pub took_ms: Option<u64>,
    #[serde(default)]
    pub error: Option<String>,
}

/// A cloud machine (X63).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct CloudMachine {
    pub id: String,
    pub name: String,
    /// The project's name, and its key in `cloud.json`.
    pub project: String,
    pub project_key: String,
    pub provider: String,
    #[serde(rename = "type")]
    pub kind: String,
    pub location: String,
    /// `creating`, `starting`, `ready`, `removing`, `removed` or `failed`.
    pub state: String,
    /// When it entered its state, unix ms.
    pub since: u64,
    pub steps: Vec<CloudStep>,
    /// Removed if not ready by then.
    #[serde(default)]
    pub deadline: Option<u64>,
    /// When an idle machine is removed.
    #[serde(default)]
    pub idle_until: Option<u64>,
    /// The session it was made for.
    #[serde(default)]
    pub for_session: Option<String>,
    /// Its routed commands running now, or being prepared there, for
    /// any host's session.
    #[serde(default)]
    pub running: u32,
    /// Those commands: whose session each is for, and what it runs. Absent
    /// from a central host before it counted members' commands.
    #[serde(default)]
    pub runs: Vec<CloudRun>,
    #[serde(default)]
    pub error: Option<String>,
    #[serde(default)]
    pub error_since: Option<u64>,
    /// The last failed attempt.
    #[serde(default)]
    pub error_at: Option<u64>,
    /// Why it was removed: "removed after 15 min idle".
    #[serde(default)]
    pub reason: Option<String>,
    /// Its worker's id in `worker.list`, once it has registered. Only in
    /// `cloud.machines` and `cloud.changed`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub worker: Option<String>,
}

/// A routed command on a cloud machine, from when it was placed there:
/// its routing copy is prepared, then it runs.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct CloudRun {
    /// The session's name.
    pub session: String,
    /// The member whose session it is (X89); none for the central host's own.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub host: Option<String>,
    /// The command; none while its routing copy is being prepared.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub command: Option<String>,
    /// When it was placed there, unix ms.
    pub since: u64,
}

/// `cloud.machines` and `cloud.changed`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct CloudMachines {
    pub machines: Vec<CloudMachine>,
    /// Removed in the last hour.
    pub removed: Vec<CloudMachine>,
    pub hours_this_month: f64,
    pub max_hours_month: u32,
    pub max_machines: u32,
}

/// `cloud.up`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct CloudUp {
    /// The project's id on the central host.
    pub project: String,
    #[serde(default)]
    pub session: Option<String>,
}

/// `cloud.down`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct CloudDown {
    /// The machine's id or name.
    pub machine: String,
}

/// `cloud.locations` and `cloud.images`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct CloudProvider {
    pub provider: String,
}

/// `cloud.types`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct CloudTypes {
    pub provider: String,
    pub location: String,
}

#[cfg(test)]
mod tests {
    use super::*;

    /// An archived chat `id` of `n` assistant messages `m1`…, each of about
    /// 1,000 bytes of JSON.
    fn kept(id: TerminalId, n: usize) -> crate::types::ArchivedChat {
        let items: Vec<_> = (1..=n).map(|i| serde_json::json!({ "id": format!("m{i}"), "kind": "assistant", "text": "x".repeat(950), "ts": 1 })).collect();
        serde_json::from_value(serde_json::json!({ "id": id, "title": format!("Chat {id}"), "agent": "claude", "items": items })).unwrap()
    }

    fn shown(h: &SessionHistory) -> Vec<(TerminalId, usize, u64)> {
        h.chats.iter().map(|c| (c.id, c.items.len(), c.left_out)).collect()
    }

    #[test]
    fn a_session_history_that_fits_is_answered_whole_and_unchanged() {
        let whole = SessionHistory { chats: vec![kept(1, 2), kept(2, 3)] };
        let json = serde_json::to_string(&whole).unwrap();
        let answer = whole.within(100_000);
        assert_eq!(serde_json::to_string(&answer).unwrap(), json);
        assert!(!json.contains("left_out"));
    }

    #[test]
    fn a_session_historys_chats_share_one_budget_and_a_small_chat_is_never_cut_for_a_big_one() {
        // Two chats of 6 messages (about 6,400 bytes each) and a small one of
        // 1 (about 1,050), in this order. 10,000 bytes cannot hold them all.
        let whole = SessionHistory { chats: vec![kept(1, 6), kept(2, 1), kept(3, 6)] };
        let answer = whole.within(10_000);
        // The small chat whole; what is left, about 8,900, shared by the two big ones.
        assert_eq!(shown(&answer), [(1, 4, 2), (2, 1, 0), (3, 4, 2)]);
        assert_eq!(answer.chats[0].items[0].id, "m3");
        assert_eq!(answer.chats[2].items[3].id, "m6");
    }

    #[test]
    fn a_session_historys_whole_answer_stays_under_the_limit() {
        for limit in [3_000, 7_000, 10_000, 15_000] {
            let answer = SessionHistory { chats: vec![kept(1, 6), kept(2, 1), kept(3, 6), kept(4, 3)] }.within(limit);
            let len = serde_json::to_vec(&answer).unwrap().len();
            assert!(len <= limit, "{len} bytes in {limit}");
        }
    }

    #[test]
    fn a_session_history_with_no_chat_is_unchanged() {
        assert!(SessionHistory { chats: vec![] }.within(100).chats.is_empty());
    }

    /// X68: the clocks `account.sync` and `account.get` carry are optional
    /// both ways, so a host from before them reads what a newer one sends,
    /// and a newer one reads what an older one sends.
    #[test]
    fn account_messages_from_before_clocks_read_and_write_as_before() {
        let old_sync = r#"{"version":{"book.k3x9q2":3},"changes":[]}"#;
        let sync: AccountSync = serde_json::from_str(old_sync).unwrap();
        assert_eq!(sync.now_ms, None);
        assert_eq!(serde_json::to_string(&sync).unwrap(), old_sync);
        let old_reply = r#"{"changes":[],"version":{"mini.a1b2c3":4},"account":"acct-mini"}"#;
        let reply: AccountSynced = serde_json::from_str(old_reply).unwrap();
        assert_eq!(reply.now_ms, None);
        assert_eq!(serde_json::to_string(&reply).unwrap(), old_reply);
        let info: AccountInfo = serde_json::from_str(r#"{"account":"acct-mini","central":"studio-mini"}"#).unwrap();
        assert!(info.clocks.is_empty());
        assert_eq!(serde_json::to_string(&info).unwrap(), r#"{"account":"acct-mini","central":"studio-mini"}"#);
        // What an older host reads of a newer one's: the fields it knows.
        #[derive(Deserialize)]
        struct Older {
            version: BTreeMap<String, u64>,
            changes: Vec<crate::types::Change>,
        }
        let new_sync = serde_json::to_string(&AccountSync { now_ms: Some(1_794_823_200_000), ..sync }).unwrap();
        assert_eq!(new_sync, r#"{"version":{"book.k3x9q2":3},"changes":[],"now_ms":1794823200000}"#);
        let older: Older = serde_json::from_str(&new_sync).unwrap();
        assert_eq!((older.version.len(), older.changes.len()), (1, 0));
    }

    /// X68: `more` and `not_syncing` are optional both ways and left out
    /// when they say nothing, so a reply that holds everything reads and
    /// writes as before pages, and a host from before them reads a part as
    /// the changes it knows.
    #[test]
    fn account_messages_from_before_pages_read_and_write_as_before() {
        let old_reply = r#"{"changes":[],"version":{"mini.a1b2c3":4},"account":"acct-mini","now_ms":1794823200000}"#;
        let reply: AccountSynced = serde_json::from_str(old_reply).unwrap();
        assert!(!reply.more);
        assert_eq!(serde_json::to_string(&reply).unwrap(), old_reply);
        let part = serde_json::to_string(&AccountSynced { more: true, ..reply }).unwrap();
        assert_eq!(part, r#"{"changes":[],"version":{"mini.a1b2c3":4},"account":"acct-mini","now_ms":1794823200000,"more":true}"#);
        #[derive(Deserialize)]
        struct Older {
            changes: Vec<crate::types::Change>,
            version: BTreeMap<String, u64>,
        }
        let older: Older = serde_json::from_str(&part).unwrap();
        assert_eq!((older.changes.len(), older.version.len()), (0, 1));
        let info = AccountInfo { account: "acct-mini".into(), central: Some("studio-mini".into()), ..Default::default() };
        assert_eq!(serde_json::to_string(&info).unwrap(), r#"{"account":"acct-mini","central":"studio-mini"}"#);
        let stalled = AccountInfo { not_syncing: Some("too_large".into()), ..info };
        assert_eq!(serde_json::to_string(&stalled).unwrap(), r#"{"account":"acct-mini","central":"studio-mini","not_syncing":"too_large"}"#);
    }

    /// X73: a hand-over names each session's ownership number beside the
    /// ids, which stay a list of ids for a central host from before; a
    /// member from before sends ids alone.
    #[test]
    fn a_sleep_hand_over_names_each_sessions_epoch_beside_ids_a_central_host_from_before_reads() {
        let new = SessionYield {
            sessions: vec!["fix-cart".into()],
            epochs: [("fix-cart".to_string(), 3)].into(),
            why: None,
            pin: false,
        };
        assert_eq!(
            serde_json::to_value(&new).unwrap(),
            serde_json::json!({ "sessions": ["fix-cart"], "epochs": { "fix-cart": 3 }, "why": null, "pin": false })
        );
        let old: SessionYield = serde_json::from_str(r#"{"sessions":["fix-cart","docs"]}"#).unwrap();
        assert_eq!(old.sessions, vec!["fix-cart".to_string(), "docs".to_string()]);
        assert!(old.epochs.is_empty());
    }

    /// X65 entry 12: a design call names a workspace design as it always
    /// did, `{workspace, slug}`, or a session design as `{session, slug}`,
    /// beside its other fields.
    #[test]
    fn a_design_is_addressed_by_its_workspace_or_its_session_and_its_slug() {
        let page: DesignPageRef = serde_json::from_str(r#"{"workspace":"w1","slug":"settings-page","page":"index"}"#).unwrap();
        assert_eq!(page.design, DesignRef::Workspace { workspace: "w1".into(), slug: "settings-page".into() });
        let page: DesignPageRef = serde_json::from_str(r#"{"session":"s1","slug":"settings-page","page":"index"}"#).unwrap();
        assert_eq!(page.design, DesignRef::Session { session: "s1".into(), slug: "settings-page".into() });
        let put: DesignCommentPut =
            serde_json::from_str(r#"{"session":"s1","slug":"settings-page","edit":{"n":2,"comment":"Smaller"}}"#).unwrap();
        assert_eq!(
            (put.design, put.change),
            (
                DesignRef::Session { session: "s1".into(), slug: "settings-page".into() },
                crate::types::CommentChange::Edit { n: 2, comment: "Smaller".into() }
            )
        );
        let restore: DesignSnapshotRef = serde_json::from_str(r#"{"workspace":"w1","slug":"settings-page","n":3}"#).unwrap();
        assert_eq!((restore.design.slug(), restore.n), ("settings-page", 3));
        assert_eq!(
            serde_json::to_value(DesignPageRef { design: DesignRef::Workspace { workspace: "w1".into(), slug: "a".into() }, page: "index".into(), parse: true }).unwrap(),
            serde_json::json!({"workspace": "w1", "slug": "a", "page": "index", "parse": true})
        );
        // The editor's reads ask for no parse error.
        assert!(!serde_json::from_str::<DesignPageRef>(r#"{"workspace":"w1","slug":"a","page":"index"}"#).unwrap().parse);
        assert!(serde_json::from_str::<DesignPageRef>(r#"{"slug":"settings-page","page":"index"}"#).is_err());
    }
}
